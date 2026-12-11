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

function enlistmentOpen(siege, at) {
    const remaining = siege.state.startsAt - siege.config.applicationLead - at;
    return !siege.state.battle && remaining > 0 && remaining <= 24 * 60 * minute;
}

function rankedTargets(sieges, clan, clans, at) {
    const choices = [];
    let diplomacy;
    for (const siege of sieges) {
        const { owner, registrations } = siege.state;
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
        choices.push({ siege, priority });
    }
    return choices.sort((a, b) => b.priority - a.priority).map(choice => choice.siege);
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
        if (member.phase !== 'cold' || ['dead', 'merchant', 'crafting'].includes(member.activity)) return;
        const { startsAt } = this.siege.state;
        const id = `${this.siege.definition.id}:${startsAt}:${attack.clanId}`;
        const expiresAt = Math.min(startsAt, Date.now() + 10 * minute);
        const currentOrder = () => this.active && this.attack && this.siege.state.startsAt === startsAt
            && expiresAt > Date.now() && (!this.attack.memberIds || this.attack.memberIds.includes(member.characterId));
        if (Supply.siege(member)?.id === id && member.stats?.travel
            && member.stats.siegeSupplyPreparation.expiresAt > Date.now() + 2 * minute) return;
        const coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
        const release = invoke('GameServer/Bot/Population/HotActivation').holdForPlayerInvite([member.characterId]);
        if (!release) return;
        let fence = null;
        try {
            fence = await coordinator.fenceBot(member.characterId);
            if (!currentOrder() || !fence?.ok) return;
            let current = life.cachedState(member.characterId);
            if (!current || current.phase !== 'cold' || ['dead', 'merchant', 'crafting'].includes(current.activity)
                || Supply.held(current) || current.stats?.supplyErrand || current.stats?.tradeMeeting
                || current.stats?.partyMarketReturn
                || invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(current.characterId)) return;
            let assignment = Supply.siege(current);
            if (assignment && assignment.id !== id) return;
            if (current.party?.partyId) {
                current = await invoke('GameServer/Bot/Population/PopulationService').releaseForSiegeSupply(current);
                if (!current || current.party?.partyId || !currentOrder()) return;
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
            if (!current || current.stats?.travel || !currentOrder()) return;
            const market = invoke('GameServer/Bot/Economy/ColdMarketService');
            const cash = Supply.cash(current);
            if (cash <= 0) return;
            const requests = criticalOnly ? siegeMaterials(current, attack.leaderId, attack.engineers)
                : supplyList(current, attack.leaderId, attack.engineers);
            const equipment = !criticalOnly && equipmentRequest(current);
            if (equipment) requests.push(equipment);
            const travel = invoke('GameServer/Bot/Goals/GoalExecutor');
            for (const request of requests) {
                if (!currentOrder()) return;
                const missing = request.count - (current.inventory?.[request.id]?.amount || 0);
                if (missing <= 0) continue;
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
                    if (result.units || result.pending || result.hot) return;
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
                return;
            }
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

    syncParties(order, staging = false) {
        const active = new Set();
        const castleId = this.siege.definition.id;
        for (const party of order?.parties || []) {
            for (const id of party) {
                const session = this.siege.world.registeredActorById(id)?.session;
                if (!session?.actor || session.characterLeaving || session.partyCompanion || session.clanCommandParty
                    || session.clanAllianceQuest || session.clanHallVisit || session.hotBackgroundPartyId
                    || session.actor.fetchClanId() !== order.clanId
                    || session.botSiegeCastleId && session.botSiegeCastleId !== castleId) continue;
                active.add(session);
                if (!this.sessions.has(session)) {
                    invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, session.actor);
                    session.currentTargetId = undefined;
                }
                session.botSiegeParty = party;
                session.botSiegeCastleId = castleId;
                delete session.siegeSupply;
                if (staging) {
                    if (!this.rallies.has(id)) this.rallies.set(id, {});
                    session.siegeRally = this.rallies.get(id);
                } else delete session.siegeRally;
            }
        }
        for (const session of this.sessions) if (!active.has(session)) this.detach(session);
        this.sessions = active;
    }

    async assembleDefenders(order, life, population, at) {
        const siege = this.siege;
        const profile = profileFor(siege.definition.id);
        const roster = order.parties.flat();
        for (let offset = 0; offset < roster.length; offset++) {
            const index = (this.cursor + offset) % roster.length;
            const id = roster[index];
            const member = life.cachedState(id);
            if (!member || at < (this.retryAt.get(id) || 0)) continue;
            if (member.phase === 'hot' && !siege.active()) {
                // Let a distant defender assemble through the normal activation path.
                const session = siege.world.registeredActorById(id)?.session;
                if (session && this.sessions.has(session) && !contains(position(session.actor), siege.definition.battlefield)
                    && !session.actor.state.fetchCombats()) {
                    this.retryAt.set(id, at + 10000);
                    await population.cooldownSession(session, 'castle_siege');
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
        this.syncParties(staging ? attack : null, staging);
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
        for (let offset = 0; offset < attack.memberIds.length; offset++) {
            if (!this.active) return;
            const index = (cursor + offset) % attack.memberIds.length;
            const id = attack.memberIds[index];
            const member = life.cachedState(id);
            if (!member || at < (this.retryAt.get(id) || 0)) continue;
            const keyMember = id === attack.leaderId || attack.engineers.includes(id);
            const criticalOnly = staging && timeLeft > 3 * minute && keyMember && member.phase === 'cold'
                && member.loc && Supply.cash(member) > 0
                && siegeMaterials(member, attack.leaderId, attack.engineers).some(item =>
                    (member.inventory?.[item.id]?.amount || 0) < item.count);
            if (!staging && member.phase === 'hot') {
                const session = siege.world.registeredActorById(id)?.session;
                const cooldown = invoke('GameServer/Bot/Population/Cooldown');
                if (!cooldown.canCooldown(session, { pauseClanAmbition: true }).ok) continue;
                if (session.clanCommandParty?.active || session.clanHallVisit || session.botSiegeCastleId) continue;
                if (session.hotBackgroundPartyId) {
                    const parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
                    if (parties.raidBossKey(parties.find(session.hotBackgroundPartyId))) continue;
                }
                session.siegeSupply = { id: `${siege.definition.id}:${siege.state.startsAt}:${attack.clanId}`,
                    expiresAt: Math.min(siege.state.startsAt, at + minute) };
                if (session.clanAmbitionPending || session.actor.state.fetchCombats()) continue;
                invoke('GameServer/Bot/AI/ClanAmbitionQuestAI').release(session);
                this.cursor = (index + 1) % attack.memberIds.length;
                this.retryAt.set(id, at + 10000);
                const cooled = await population.cooldownSession(session, 'siege_supply');
                if (cooled?.ok && cooled.state) await this.prepare(cooled.state, attack, life);
                return;
            }
            if (staging && member.phase === 'hot') {
                const session = siege.world.registeredActorById(id)?.session;
                if (!this.sessions.has(session) && session?.actor && !session.actor.state.fetchCombats()) {
                    this.retryAt.set(id, at + minute);
                    await population.cooldownSession(session, 'castle_siege');
                    return;
                }
                continue;
            }
            if (member.phase !== 'cold') continue;
            this.cursor = (index + 1) % attack.memberIds.length;
            if (!staging || criticalOnly) {
                this.retryAt.set(id, at + (keyMember ? 10000 : minute));
                await this.prepare(member, attack, life, { criticalOnly });
                return;
            }
            const options = { interruptBackgroundActivity: true };
            const camp = attack.camp || profileFor(siege.definition.id).camp;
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
