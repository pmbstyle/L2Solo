'use strict';

const { siegeMaterials, supplyList, formPartyPlan } = require('./BotAttackPlan');
const { defensePost } = require('./BotDefense');
const { planRoster } = require('./BotSiegeReadiness');
const Social = require('../Clan/ClanSocialPolicy');
const Assault = require('./BotAssault');
const Travel = require('./BotSiegeTravel');
const { profileFor } = require('./BotSiegeProfiles');
const Errands = require('../Bot/Population/CombinedErrandPolicy');
const Supply = require('../Bot/Population/RaidSupplyPolicy');
const Payment = require('../Bot/Travel/TripPayment');
const { MIN_CLAN_LEVEL, contains, position, isSiegeBotMember } = require('./Rules');
const minute = 60000;
const preparationLead = 120 * minute;
const leaderArrivalGrace = 10 * minute;
const transientBuyReasons = new Set([
    'offer_changed',
    'trade_meeting_preparation_busy',
    'trade_meeting_backpressure',
    'trade_meeting_purchase_price_changed'
]);

function enlistmentOpen(siege, at) {
    const remaining = siege.state.startsAt - siege.config.applicationLead - at;
    return !siege.state.battle && remaining > 0 && remaining <= 24 * 60 * minute;
}

function attackerCount(registrations) {
    let count = 0;
    for (const side of Object.values(registrations || {})) {
        if (side === 'attacker') count++;
    }
    return count;
}

function rankedTargets(sieges, clan, clans, at) {
    const choices = [];
    let diplomacy;
    for (const siege of sieges) {
        const { owner, registrations = {} } = siege.state;
        if (owner === clan.id || registrations[clan.id] || !enlistmentOpen(siege, at)) continue;
        let priority = 4; // An unclaimed castle is always the first choice.
        if (owner) {
            const lord = clans.findById(owner);
            if (!lord || clan.allyId > 0 && clan.allyId === lord.allyId) continue;
            diplomacy ??= siege.store.castleSiegeDiplomacy(clan.id);
            const row = diplomacy.relations.find(r => r.kind === 'clan' && r.targetId === owner);
            const stance = Social.stance(row, at);
            const war = diplomacy.enemies.has(owner);
            if (!war && stance === 'friendly') continue;
            priority = war ? 3 : stance === 'hostile' ? 2 : stance === 'wary' ? 1 : 0;
        }
        choices.push({ siege, priority, attackers: attackerCount(registrations) });
    }
    return choices
        .sort((a, b) => b.priority - a.priority || a.attackers - b.attackers)
        .map(choice => choice.siege);
}

function supplyTerms(request, money) {
    // An admitted siege's exact supply deficit takes priority over ordinary
    // wishes. The finite rank survives travel and the native debit recheck.
    return { purpose: request.purpose, money, r: Number.MAX_SAFE_INTEGER, currentFunding: true, backedOnly: true };
}

function equipmentRequest(member) {
    const gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const target = member.stats?.equipmentPlan?.target?.selfId;
    const plan = (target && gear.fundedMarketPlanForTarget(member, target)) || gear.npcEquipmentBridgePlan(member);
    const id = plan?.target?.selfId;
    if (!id || !plan.market?.price || member.inventory?.[id]?.amount > 0) return null;
    return { id, count: 1, maxPrice: plan.market.price, purpose: 'siege_supply' };
}

class BotSiege {
    constructor(siege, clanId = 0) {
        this.siege = siege;
        this.clanId = clanId;
        this.sessions = new Set();
        this.progress = {};
        this.active = true;
        this.nextAt = 0;
        this.cursor = 0;
        this.retryAt = new Map();
        this.rallies = new Map();
    }

    get attack() {
        return this.siege.state.botAttacks?.[this.clanId];
    }

    detach(session) {
        if (session.botSiegeCastleId !== this.siege.definition.id) return;
        require('./BotSiegeMovement').reset(session);
        delete session.botSiegeParty;
        delete session.siegeDefensePost;
        delete session.siegeSortieRoute;
        delete session.siegeSealRole;
        delete session.siegeSealWaitSince;
        delete session.botSiegeCastleId;
        delete session.siegeDestination;
        delete session.siegeMoveAgainAt;
        delete session.siegeFocusId;
        delete session.siegeMonsterId;
        delete session.siegeBuffApproach;
        delete session.siegeSupportFailures;
        delete session.siegePvpFocus;
        delete session.siegeRivalFlagClan;
        delete session.siegeGuardDuty;
        delete session.siegeGuardClaim;
        delete session.siegeRally;
        delete session.siegeYardReached;
        delete session.siegeDeadAt;
        delete session.siegeCrystalReturn;
        delete session.siegeTravel;
        delete session.siegeMarch;
        delete session.siegeApproach;
        delete session.siegeRecall;
        delete session.hotRaidNeedsRebuff;
        delete session.hotRaidRebuffUntil;
        if (!session.actor || session.characterLeaving) return;
        invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, session.actor);
    }

    stop() {
        this.active = false;
        for (const session of this.sessions) this.detach(session);
        this.sessions.clear();
    }

    async select(at, life) {
        const siege = this.siege;
        const { startsAt, owner } = siege.state;
        const assemble = owner && siege.state.botGarrison?.until !== siege.state.endsAt
            && startsAt - at <= siege.config.botAssemblyLead && siege.hasAttackers(siege.state);
        if (!assemble && !enlistmentOpen(siege, at)) return;
        const rows = await invoke('Database').execute(["SELECT clanId FROM clan_simulation_clans WHERE mode='autonomous'"]);
        if (!this.active || siege.state.startsAt !== startsAt || siege.state.owner !== owner) return;
        const clans = invoke('GameServer/Clan/ClanService');
        if (assemble && rows.some(row => row.clanId === owner)) this.musterDefense(clans.findById(owner), life);
        if (!enlistmentOpen(siege, at)) return;
        const alternatives = (siege.runtime.botSiegeTargets?.() || []).filter(other => other !== siege);
        for (const { clanId } of rows.sort((a, b) => a.clanId - b.clanId)) {
            const clan = clans.findById(clanId);
            if (!clan || clan.level < MIN_CLAN_LEVEL || clan.dissolvingExpiryTime > 0 || clan.members.length < 9
                || siege.runtime.castleFor(clan.id) || siege.runtime.botAttackFor?.(clan.id)) continue;
            const members = clan.members.map(member => life.cachedState(member.id));
            if (!members.every(member => member && isSiegeBotMember(member.accountName, member.stats?.generatedCold))) continue;
            for (const target of rankedTargets([siege, ...alternatives], clan, clans, at)) {
                const plan = planRoster(target.definition, members, clan.leaderId, target.state.endsAt - target.state.startsAt);
                if (!plan) continue;
                const { parties, engineers, reserve, reinforcements } = plan;
                if (target.enlistBots(clan, members.map(member => member.characterId), parties, engineers, reserve, { reinforcements })) return;
            }
        }
    }

    musterDefense(clan, life) {
        const members = clan?.members.map(member => life.cachedState(member.id));
        if (!members?.length || !members.every(member => member && isSiegeBotMember(member.accountName, member.stats?.generatedCold))) return;
        let parties = formPartyPlan(members, clan.leaderId)?.parties;
        if (!parties) {
            // Even a clan without full support coverage can defend its residence.
            parties = [];
            for (let i = 0; i < members.length; i += 9) parties.push(members.slice(i, i + 9).map(member => member.characterId));
        }
        this.siege.revise(next => { next.botGarrison = { clanId: clan.id, parties, until: next.endsAt }; });
    }

    async prepare(member, attack, life, { criticalOnly = false } = {}) {
        if (member.phase !== 'cold' || ['dead', 'merchant', 'crafting'].includes(member.activity)) return 'deferred';
        const { startsAt } = this.siege.state;
        const id = `${this.siege.definition.id}:${startsAt}:${attack.clanId}`;
        const expiresAt = Math.min(startsAt, Date.now() + 10 * minute);
        const currentOrder = () => this.active && this.attack && this.siege.state.startsAt === startsAt
            && expiresAt > Date.now() && (!this.attack.memberIds || this.attack.memberIds.includes(member.characterId));
        if (Supply.siege(member)?.id === id && member.stats?.travel
            && member.stats.siegeSupplyPreparation.expiresAt > Date.now() + 2 * minute) return 'acted';
        const coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
        const release = invoke('GameServer/Bot/Population/HotActivation').holdForPlayerInvite([member.characterId]);
        if (!release) return 'deferred';
        let fence = null;
        try {
            fence = await coordinator.fenceBot(member.characterId);
            if (!currentOrder() || !fence?.ok) return 'deferred';
            let current = life.cachedState(member.characterId);
            if (!current || current.phase !== 'cold' || ['dead', 'merchant', 'crafting'].includes(current.activity)
                || Supply.held(current) || current.stats?.supplyErrand || current.stats?.tradeMeeting
                || current.stats?.partyMarketReturn
                || invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(current.characterId)) return 'deferred';
            let assignment = Supply.siege(current);
            if (assignment && assignment.id !== id) return 'deferred';
            if (current.party?.partyId) {
                current = await invoke('GameServer/Bot/Population/PopulationService').releaseForSiegeSupply(current);
                if (!current || current.party?.partyId || !currentOrder()) return 'deferred';
            }
            if (!assignment || assignment.expiresAt < expiresAt - 8 * minute) {
                assignment = { ...assignment, id, expiresAt };
                const errands = Errands.pending(current).filter(errand => errand.purpose !== 'siege_supply'
                    && !(errand.purpose === 'raid_supply' && !errand.raidPreparationId));
                const reserved = Errands.withPending(current, errands);
                // An in-flight personal trip arrives normally. The reservation
                // prevents a new occupation from taking over after arrival.
                current = await life.upsertState({ ...reserved,
                    activity: current.stats?.travel || current.activity === 'shopping' ? current.activity : 'party_wait',
                    stats: { ...reserved.stats, siegeSupplyPreparation: assignment,
                        ...(!current.stats?.travel && { eventWait: 'siege_supply_preparing' }) },
                    timing: { ...current.timing, nextResolveAt: current.stats?.travel?.arrivalAt || expiresAt } }, 'siege_supply_reserved');
            }
            if (!current || !currentOrder()) return 'deferred';
            if (current.stats?.travel) return 'acted';
            const market = invoke('GameServer/Bot/Economy/ColdMarketService');
            const requests = criticalOnly ? siegeMaterials(current, attack.leaderId, attack.engineers)
                : supplyList(current, attack.leaderId, attack.engineers);
            const cash = Supply.cash(current);
            if (cash <= 0) {
                const hasMissing = requests.some(request => request.count > (current.inventory?.[request.id]?.amount || 0));
                return hasMissing ? 'unavailable' : 'acted';
            }
            const equipment = !criticalOnly && equipmentRequest(current);
            if (equipment) requests.push(equipment);
            const travel = invoke('GameServer/Bot/Goals/GoalExecutor');
            let hadMissing = false;
            let transientBoardMiss = false;
            for (const request of requests) {
                if (!currentOrder()) return 'deferred';
                const missing = request.count - (current.inventory?.[request.id]?.amount || 0);
                if (missing <= 0) continue;
                hadMissing = true;
                const terms = { ...supplyTerms(request, cash), maxPrice: request.maxPrice ?? Infinity };
                // After reaching the selected town, honor the trip and re-read its live offers.
                const atDestination = assignment.itemId === request.id && assignment.town === current.currentRegion;
                const local = atDestination && market.planPurchase(current, request.id, missing,
                    { ...terms, towns: [assignment.town] });
                const quote = local?.units >= missing ? local : market.planPurchase(current, request.id, missing, terms);
                if (!(quote?.units >= missing) || !Number.isFinite(quote.landed) || quote.landed > cash) continue;
                const visit = travel.visitHere(current, quote.town, current.stats?.marketReturn, Date.now(), 'siege_supply');
                if (visit) {
                    const result = await market.buyHere(visit, quote, { autoEquip: request === equipment });
                    if (result.units || result.pending) return 'acted';
                    if (result.hot) return 'deferred';
                    if (result.priceRefused || transientBuyReasons.has(result.reason)) transientBoardMiss = true;
                    current = result.state || current;
                    continue;
                }
                const departing = { ...current, activity: 'party_wait' };
                const trip = travel.beginMarketTravel(departing, market.errandGoal({ selfId: request.id,
                    amount: missing, town: quote.town, purpose: 'siege_supply' }));
                if (!trip) continue;
                const stats = { ...trip.stats, siegeSupplyPreparation: { ...assignment, itemId: request.id, town: quote.town } };
                if (stats.eventWait === 'siege_supply_preparing') delete stats.eventWait;
                await life.upsertState({ ...trip, stats }, 'siege_supply_travel');
                return 'acted';
            }
            if (!hadMissing) return 'acted';
            return transientBoardMiss ? 'deferred' : 'unavailable';
        } finally {
            if (fence?.ok) coordinator.releaseFence(member.characterId, undefined, fence);
            release();
        }
    }

    static async releaseStaleSupplies(life, isCurrent) {
        const coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
        const activation = invoke('GameServer/Bot/Population/HotActivation');
        for (const state of life.populationSeedStates()) {
            const { characterId } = state;
            const orderId = state.stats?.siegeSupplyPreparation?.id;
            if (state.phase !== 'cold' || !orderId || isCurrent(characterId, orderId)) continue;
            const release = activation.holdForPlayerInvite([characterId]);
            if (!release) continue;
            let fence = null;
            try {
                fence = await coordinator.fenceBot(characterId);
                if (!fence?.ok) continue;
                const current = life.cachedState(characterId);
                if (current?.phase !== 'cold' || current.stats?.siegeSupplyPreparation?.id !== orderId
                    || isCurrent(characterId, orderId)) continue;
                await life.upsertState({ ...current,
                    activity: current.activity === 'party_wait' && !current.stats?.travel ? 'hunting' : current.activity,
                    stats: { ...current.stats, siegeSupplyPreparation: null },
                    timing: { ...current.timing, nextResolveAt: current.stats?.travel?.arrivalAt || Date.now() }
                }, 'siege_supply_released');
            } finally {
                if (fence?.ok) coordinator.releaseFence(characterId, undefined, fence);
                release();
            }
        }
    }

    refreshRoster(clan, attack, life) {
        const members = new Set(clan.members.map(member => member.id));
        const registered = new Set(attack.memberIds);
        const retained = attack.memberIds.filter(id => members.has(id));
        // A preselected expedition keeps its own roster if the director restarts.
        const recruits = attack.fixedRoster ? [] : clan.members.map(member => member.id).filter(id =>
            !registered.has(id) && life.cachedState(id)?.accountName?.startsWith('bot_'));
        if (retained.length === registered.size && !recruits.length) return attack;

        const groups = attack.parties.map((party, index) => ({
            ids: party.filter(id => members.has(id)), role: attack.partyRoles?.[index]
        })).filter(group => group.ids.length);
        for (const id of recruits) {
            const group = groups.find(({ ids }) => ids.length < 9);
            if (group) group.ids.push(id);
            else groups.push({ ids: [id] });
        }
        this.siege.revise(next => {
            const order = next.botAttacks[clan.id];
            order.memberIds = retained.concat(recruits);
            order.parties = groups.map(group => group.ids);
            if (order.partyRoles) order.partyRoles = groups.map(group => group.role ?? null);
            order.engineers = order.engineers.filter(id => members.has(id));
            order.reserve = (order.reserve || []).filter(id => members.has(id));
            if (order.reinforcements) order.reinforcements = order.reinforcements.filter(id => members.has(id));
        });
        return this.attack;
    }

    syncParties(order, staging = false, excludeIds = null) {
        const active = new Set();
        const castleId = this.siege.definition.id;
        for (const party of order?.parties || []) {
            for (const id of party) {
                const session = this.siege.world.registeredActorById(id)?.session;
                if (!session?.actor || session.characterLeaving || session.partyCompanion || session.clanCommandParty
                    || session.clanAllianceQuest || session.clanHallVisit || session.hotBackgroundPartyId
                    || excludeIds?.has(id)
                    || session.actor.fetchClanId() !== order.clanId
                    || session.botSiegeCastleId && session.botSiegeCastleId !== castleId) continue;
                active.add(session);
                if (!this.sessions.has(session)) {
                    invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, session.actor);
                    invoke('GameServer/Bot/AI/ClanAmbitionQuestAI').release(session);
                    session.currentTargetId = undefined;
                }
                session.botSiegeParty = party;
                session.botSiegeCastleId = castleId;
                delete session.siegeSupply;
                delete session.siegeRecall;
                if (staging) {
                    if (!this.rallies.has(id)) this.rallies.set(id, {});
                    session.siegeRally = this.rallies.get(id);
                } else delete session.siegeRally;
            }
        }
        for (const session of this.sessions) if (!active.has(session)) this.detach(session);
        this.sessions = active;
    }

    clearRecallHolds(sessions, orderId, requesterId) {
        for (const s of sessions) {
            if (!s) continue;
            if (s.siegeRecall && (!orderId || (s.siegeRecall.id === orderId && Number(s.siegeRecall.requesterId) === Number(requesterId)))) {
                delete s.siegeRecall;
            }
            if (s.siegeSupply && (!orderId || s.siegeSupply.id === orderId)) {
                delete s.siegeSupply;
            }
        }
    }

    async recallHotMember(session, { id, orderId, reason, at, deadlineAt, ttlMs = 30000, retryMs = 10000, life, population }) {
        const hasPvpEncounter = (s) => Boolean(s?.pvpEncounter || s?.coldLifeState?.stats?.pvpEncounter
            || life.cachedState(s?.actor?.fetchId?.())?.stats?.pvpEncounter);
        const resolvePartySessions = (hotPartyId) => {
            if (!hotPartyId) return { party: null, resolved: [] };
            const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
            const party = Parties.find(hotPartyId);
            const Manager = invoke('GameServer/Bot/BotManager');
            const resolved = (party?.memberIds || []).map(memberId => (
                this.siege.world.registeredActorById(memberId)?.session
                || Manager.sessions.find(s => Number(s?.actor?.fetchId?.()) === Number(memberId))
            ));
            return { party, resolved };
        };
        const skip = (sessionsToClear = null) => {
            let targets = sessionsToClear;
            if (!targets) {
                const { resolved } = resolvePartySessions(session?.hotBackgroundPartyId);
                targets = resolved.filter(Boolean);
                if (session && !targets.includes(session)) targets.push(session);
            }
            this.clearRecallHolds(targets, orderId, id);
            this.retryAt.set(id, at + retryMs);
            return { ok: false, skipped: true };
        };
        if (!session?.actor || session.characterLeaving) return skip();
        if (Number(session.actor.fetchClanId?.()) !== Number(this.clanId)) return skip();
        if (session.clanCommandParty || session.clanHallVisit || hasPvpEncounter(session)
            || (session.botSiegeCastleId && session.botSiegeCastleId !== this.siege.definition.id)) {
            return skip();
        }
        const Cooldown = invoke('GameServer/Bot/Population/Cooldown');
        const cooldownOptions = { pauseClanAmbition: true, ignoreCooldownGrace: true };
        if (!Cooldown.canCooldown(session, cooldownOptions).ok) return skip();

        let partySessions = [session];
        const hotPartyId = session.hotBackgroundPartyId;
        if (hotPartyId) {
            const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
            const { party, resolved } = resolvePartySessions(hotPartyId);
            const clearTargets = resolved.filter(Boolean);
            if (!clearTargets.includes(session)) clearTargets.push(session);
            if (!party || party.status !== 'hot') return skip(clearTargets);
            if (Parties.raidBossKey(party) || party.stats?.objective?.raidBoss === true
                || party.stats?.warOperation
                || (reason === 'siege_supply' && party.stats?.objective?.clanGoalKey)
                || party.stats?.pvpEncounter
                || require('../Bot/Population/GrandBossRaidLifecycle').keepHot(party)) {
                return skip(clearTargets);
            }
            if (require('../Bot/Population/HotPartyGuests').members(party).length) {
                return skip(clearTargets);
            }
            const players = typeof population.realPlayerSessions === 'function' ? population.realPlayerSessions() : [];
            const keepHotRadius = invoke('GameServer/Bot/Population/PopulationConfig').keepHotRadius?.() || 0;
            if (!resolved.length || resolved.some(s => !s?.actor || s.populationStaging
                || s.clanCommandParty || s.clanHallVisit || hasPvpEncounter(s)
                || (s.botSiegeCastleId && s.botSiegeCastleId !== this.siege.definition.id)
                || !Cooldown.canCooldown(s, cooldownOptions).ok
                || players.some(p => p?.actor && Math.hypot(
                    p.actor.fetchLocX() - s.actor.fetchLocX(),
                    p.actor.fetchLocY() - s.actor.fetchLocY()
                ) <= keepHotRadius))) {
                return skip(clearTargets);
            }
            partySessions = resolved;
        }

        const remainingMs = deadlineAt != null ? Math.max(0, deadlineAt - at) : ttlMs;
        const holdExpiresAt = Date.now() + Math.min(ttlMs, remainingMs);
        const hold = { id: orderId, requesterId: id, expiresAt: holdExpiresAt };
        session.siegeRecall = hold;
        if (reason === 'siege_supply') session.siegeSupply = hold;
        else delete session.siegeSupply;
        for (const memberSession of partySessions) {
            if (memberSession !== session) {
                memberSession.siegeRecall = { ...hold, partyId: hotPartyId };
            }
        }

        const AmbitionAI = invoke('GameServer/Bot/AI/ClanAmbitionQuestAI');
        const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
        // Match HotPartyLifecycle.cooldown eligibility: wait on active swings/casts/threats/pending quest,
        // not post-kill 15s CombatStance (fetchCombats).
        const busy = partySessions.some(s => s.clanAmbitionPending
            || s.actor?.state?.fetchHits?.()
            || s.actor?.state?.fetchCasts?.()
            || Awareness.npcThreateningActor(s));
        for (const memberSession of partySessions) {
            if (!memberSession.clanAmbitionPending) AmbitionAI.release(memberSession);
        }
        if (busy) {
            this.retryAt.set(id, at + Math.min(retryMs, 5000));
            return { ok: false, waiting: true };
        }

        const cooled = await population.cooldownSession(session, reason, cooldownOptions);
        if (cooled?.ok) {
            this.clearRecallHolds(partySessions, orderId, id);
            const cooledState = cooled.state
                || cooled.states?.find(st => Number(st?.characterId) === Number(id))
                || life.cachedState(id);
            return { ok: true, state: cooledState, cooled };
        }
        this.clearRecallHolds(partySessions, orderId, id);
        this.retryAt.set(id, at + retryMs);
        return { ok: false, reason: cooled?.reason || 'cooldown_failed' };
    }

    async assembleDefenders(order, life, population, at) {
        const siege = this.siege;
        const profile = profileFor(siege.definition.id);
        const clan = invoke('GameServer/Clan/ClanService').findById(order.clanId);
        const clanMembers = clan?.members ? new Set(clan.members.map(m => Number(m.id ?? m.characterId))) : null;
        const roster = order.parties.flat();
        for (let offset = 0; offset < roster.length; offset++) {
            const index = (this.cursor + offset) % roster.length;
            const id = roster[index];
            const member = life.cachedState(id);
            if (!member || at < (this.retryAt.get(id) || 0)) continue;
            if ((clanMembers && !clanMembers.has(Number(id)))
                || (member.stats?.clanId != null && Number(member.stats.clanId) !== Number(order.clanId))) {
                continue;
            }
            if (member.phase === 'hot') {
                const session = siege.world.registeredActorById(id)?.session;
                const attached = session && this.sessions.has(session);
                const needsRecall = session?.actor && (!attached
                    || !contains(position(session.actor), siege.definition.battlefield));
                if (needsRecall) {
                    const res = await this.recallHotMember(session, {
                        id,
                        orderId: `defend:${siege.definition.id}:${order.until}:${order.clanId}`,
                        reason: 'castle_siege',
                        at,
                        deadlineAt: order.until,
                        ttlMs: 30000,
                        retryMs: 10000,
                        life,
                        population
                    });
                    if (res.skipped || res.waiting) continue;
                    if (!this.active) return;
                    this.cursor = (index + 1) % roster.length;
                    if (res.ok) {
                        if (attached) {
                            this.detach(session);
                            this.sessions.delete(session);
                        }
                        this.retryAt.delete(id);
                    }
                    return;
                }
            }
            if (member.phase !== 'cold') continue;
            this.cursor = (index + 1) % roster.length;
            this.retryAt.set(id, at + 10000);
            const group = order.parties.findIndex(party => party.includes(id));
            const post = defensePost(siege, profile, order, group, member);
            await population.requestActivation(member, 'castle_siege', {
                interruptBackgroundActivity: true, forceSiegeRally: true,
                siegeRallyPlacement: () => {
                    if (!this.active || siege.state.owner !== this.clanId || siege.state.botGarrison?.until !== order.until
                        || siege.clock() >= order.until || !siege.state.botGarrison.parties.some(party => party.includes(id))) return null;
                    const placement = invoke('GameServer/Bot/Population/ActivationPlacement');
                    return placement.recoverSiegeLocation(post.point, {
                        radii: [16, 48, 80, 128, 176, 240, 320], directions: 24, bodyGap: 48,
                        accept: loc => contains(loc, siege.definition.battlefield) && Math.abs(loc.locZ - post.point.locZ) < 64
                    });
                }
            });
            return;
        }
    }

    async advance(at) {
        const siege = this.siege;
        const population = invoke('GameServer/Bot/Population/PopulationService');
        if (!population.started) return;
        const life = invoke('GameServer/Bot/Population/BotLifeState');
        if (!this.clanId) {
            if (at >= this.nextAt || this.progress.startsAt !== siege.state.startsAt || this.progress.owner !== siege.state.owner) {
                this.progress = { startsAt: siege.state.startsAt, owner: siege.state.owner };
                this.nextAt = at + minute;
                await this.select(at, life);
            }
            return;
        }

        let attack = this.attack;
        const garrison = siege.state.botGarrison;
        if (this.lastOwner !== undefined && this.lastOwner !== siege.state.owner) {
            this.syncParties(null);
            this.rallies.clear();
            this.retryAt.clear();
        }
        this.lastOwner = siege.state.owner;
        if (!attack || this.clanId === siege.state.owner) {
            const order = garrison?.clanId === this.clanId && at < garrison.until ? garrison : null;
            this.syncParties(order);
            if (order?.until === siege.state.endsAt) await this.assembleDefenders(order, life, population, at);
            return;
        }

        if (this.progress.startsAt !== siege.state.startsAt || this.progress.takeover !== siege.state.battle?.takeover) {
            if (this.progress.startsAt !== siege.state.startsAt) this.rallies.clear();
            if (this.progress.startsAt != null && this.progress.takeover !== siege.state.battle?.takeover) this.syncParties(null);
            this.progress = { startsAt: siege.state.startsAt, takeover: siege.state.battle?.takeover };
            this.retryAt.clear();
        }
        const clan = invoke('GameServer/Clan/ClanService').findById(attack.clanId);
        if (!clan || clan.leaderId !== attack.leaderId || clan.level < MIN_CLAN_LEVEL
            || siege.ownsAnotherCastle?.(attack.clanId)) {
            siege.withdrawBots(attack.clanId);
            this.syncParties(null);
            return;
        }
        attack = this.refreshRoster(clan, attack, life);
        const timeLeft = siege.state.startsAt - at;
        if (timeLeft > preparationLead) return;
        const staging = timeLeft <= (siege.config?.botAssemblyLead ?? 20 * minute);
        const criticalHotIds = new Set();
        if (staging && !siege.active?.() && timeLeft > 3 * minute) {
            const Cooldown = invoke('GameServer/Bot/Population/Cooldown');
            const cooldownOptions = { pauseClanAmbition: true, ignoreCooldownGrace: true };
            const candidates = [];
            for (const id of new Set([attack.leaderId, ...(attack.engineers || [])])) {
                if (!id || !attack.memberIds.includes(id) || this.progress.criticalSupplyFailed?.has(id)) continue;
                const member = life.cachedState(id);
                const session = siege.world.registeredActorById(id)?.session;
                const backpack = session?.actor?.backpack;
                if (member?.phase !== 'hot' || !backpack || !(backpack.fetchTotalAdena?.() > 0)) continue;
                const hasPvp = Boolean(session.pvpEncounter || session.coldLifeState?.stats?.pvpEncounter
                    || member.stats?.pvpEncounter);
                const recallHeld = Boolean(session.siegeRecall && session.siegeRecall.expiresAt > Date.now());
                const due = at >= (this.retryAt.get(id) || 0);
                if (hasPvp || (!recallHeld && !due) || !Cooldown.canCooldown(session, cooldownOptions).ok) continue;
                const missing = siegeMaterials(member, attack.leaderId, attack.engineers).some(item =>
                    (backpack.fetchItemFromSelfId?.(item.id)?.fetchAmount?.() || 0) < item.count);
                if (missing) candidates.push({ id, recallHeld, due });
            }
            let readySlotTaken = false;
            for (const candidate of candidates) {
                if (!candidate.recallHeld) continue;
                criticalHotIds.add(candidate.id);
                if (candidate.due) readySlotTaken = true;
            }
            if (!readySlotTaken) {
                const next = candidates.find(candidate => !candidate.recallHeld);
                if (next) criticalHotIds.add(next.id);
            }
        }
        this.syncParties(staging ? attack : null, staging, criticalHotIds);
        if (staging) {
            // Allow a fresh director to rally the leader after a restart too.
            const assemblyStartedAt = this.progress.assemblyStartedAt ??= at;
            const leader = siege.world.registeredActorById(attack.leaderId)?.session;
            if (this.sessions.has(leader) && contains(position(leader.actor), siege.definition.battlefield)) {
                this.progress.leaderLastSeenAt = at;
            }
            const battle = siege.state.battle;
            const lastSeenAt = Math.max(siege.state.startsAt, assemblyStartedAt, this.progress.leaderLastSeenAt || 0);
            const rally = this.sessions.has(leader) && leader.siegeRally;
            // Let a live leader finish the timed rally and its next AI tick before withdrawing.
            const travelDeadline = !rally?.arrived && rally?.startedAt != null
                ? rally.startedAt + Travel.rallyTravelLimitMs + minute : 0;
            if (battle && !battle.flags[attack.clanId] && at >= Math.max(lastSeenAt + leaderArrivalGrace, travelDeadline)) {
                utils.infoWarn('BotSiege', '%s: the leader of %s did not reach the battlefield', siege.definition.name, clan.name);
                siege.withdrawBots(attack.clanId);
                this.syncParties(null);
                return;
            }
        }
        Assault.stage(siege, at, this.progress, attack.clanId);
        if (!this.attack) { this.syncParties(null); return; }

        const cursor = this.cursor;
        const memberCount = attack.memberIds.length;
        const order = [];
        if (criticalHotIds.size) {
            for (let index = 0; index < memberCount; index++) {
                if (criticalHotIds.has(attack.memberIds[index])) order.push(index);
            }
        }
        for (let offset = 0; offset < memberCount; offset++) {
            const index = (cursor + offset) % memberCount;
            if (!criticalHotIds.has(attack.memberIds[index])) order.push(index);
        }
        for (const index of order) {
            if (!this.active) return;
            const id = attack.memberIds[index];
            const member = life.cachedState(id);
            if (!member || at < (this.retryAt.get(id) || 0)) continue;
            const keyMember = id === attack.leaderId || attack.engineers.includes(id);
            const criticalOnly = staging && timeLeft > 3 * minute && keyMember && member.phase === 'cold'
                && !this.progress.criticalSupplyFailed?.has(id)
                && member.loc && Supply.cash(member) > 0
                && siegeMaterials(member, attack.leaderId, attack.engineers).some(item =>
                    (member.inventory?.[item.id]?.amount || 0) < item.count);
            if (!staging && member.phase === 'hot') {
                const session = siege.world.registeredActorById(id)?.session;
                const res = await this.recallHotMember(session, {
                    id,
                    orderId: `${siege.definition.id}:${siege.state.startsAt}:${attack.clanId}`,
                    reason: 'siege_supply',
                    at,
                    deadlineAt: siege.state.startsAt,
                    ttlMs: minute,
                    retryMs: 10000,
                    life,
                    population
                });
                if (res.skipped || res.waiting) continue;
                if (!this.active) return;
                this.cursor = (index + 1) % attack.memberIds.length;
                if (res.ok && res.state) {
                    this.retryAt.set(id, at + 10000);
                    await this.prepare(res.state, attack, life);
                }
                return;
            }
            if (staging && member.phase === 'hot') {
                const session = siege.world.registeredActorById(id)?.session;
                if (!this.sessions.has(session) && session?.actor) {
                    const res = await this.recallHotMember(session, {
                        id,
                        orderId: `${siege.definition.id}:${siege.state.startsAt}:${attack.clanId}`,
                        reason: 'castle_siege',
                        at,
                        deadlineAt: siege.state.endsAt,
                        ttlMs: 30000,
                        retryMs: keyMember ? 5000 : 10000,
                        life,
                        population
                    });
                    if (res.skipped || res.waiting) continue;
                    if (!this.active) return;
                    this.cursor = (index + 1) % attack.memberIds.length;
                    if (res.ok && criticalHotIds.has(id)) {
                        this.rallies.delete(id);
                        if (res.state) {
                            this.retryAt.set(id, at + 10000);
                            const outcome = await this.prepare(res.state, attack, life, { criticalOnly: true });
                            if (outcome === 'unavailable') (this.progress.criticalSupplyFailed ??= new Set()).add(id);
                        } else {
                            this.retryAt.delete(id);
                        }
                    } else if (res.ok) {
                        this.retryAt.delete(id);
                    }
                    return;
                }
                continue;
            }
            if (member.phase !== 'cold') continue;
            this.cursor = (index + 1) % attack.memberIds.length;
            if (!staging || criticalOnly) {
                if (criticalOnly) this.rallies.delete(id);
                this.retryAt.set(id, at + (keyMember ? 10000 : minute));
                const outcome = await this.prepare(member, attack, life, { criticalOnly });
                if (criticalOnly && outcome === 'unavailable') (this.progress.criticalSupplyFailed ??= new Set()).add(id);
                return;
            }
            const options = { interruptBackgroundActivity: true };
            const camp = attack.camp || profileFor(siege.definition.id).camp;
            const offField = Boolean(siege.definition?.battlefield
                && (!member.loc || !contains(member.loc, siege.definition.battlefield)));
            if (!siege.active?.() && offField && this.rallies.get(id)?.arrived) this.rallies.delete(id);
            if (!this.rallies.get(id)?.arrived) {
                const startsAt = siege.state.startsAt;
                options.siegeRallyPlacement = () => {
                    if (!this.active || siege.state.startsAt !== startsAt || siege.state.owner === this.clanId
                        || !this.attack?.memberIds.includes(id)) return null;
                    return Travel.campPlacement(siege.definition, camp);
                };
            }
            if (options.siegeRallyPlacement && (!member.loc || !contains(member.loc, siege.definition.battlefield))) {
                const trip = Travel.transportNeeds(siege.definition, member, camp);
                options.forceSiegeRally = (keyMember && timeLeft <= 3 * minute) || !trip || trip.fee > Payment.coldAdena(member)
                    || trip.scroll && !Payment.hasColdScroll(member);
            }
            this.retryAt.set(id, at + 10000);
            await population.requestActivation(member, 'castle_siege', options);
            return;
        }
    }

    tick(at) {
        if (this.running || !this.active) return;
        this.running = this.advance(at).catch(error => {
            utils.infoWarn('BotSiege', '%s: %s', this.siege.definition.name, error.message);
        }).finally(() => { this.running = null; });
    }
}

module.exports = BotSiege;
