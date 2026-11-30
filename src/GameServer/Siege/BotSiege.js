'use strict';

const { supplyList } = require('./BotAttackPlan');
const { planRoster } = require('./BotSiegeReadiness');
const Assault = require('./BotAssault');
const Travel = require('./BotSiegeTravel');
const Payment = require('../Bot/Travel/TripPayment');
const { MIN_CLAN_LEVEL, contains } = require('./Rules');
const minute = 60000;

function supplyTerms(request, money) {
    // An admitted siege's exact supply deficit takes priority over ordinary
    // wishes. The finite rank survives travel and the native debit recheck.
    return { purpose: request.purpose, money, r: Number.MAX_SAFE_INTEGER, currentFunding: true };
}

function missingTravelItems(member, travel) {
    return travel.scroll && !Payment.hasColdScroll(member)
        ? [{ id: Payment.SCROLL_OF_ESCAPE, count: 1, purpose: 'siege_supply' }] : [];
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
        this.stagingFailures = new Map();
    }

    get attack() {
        return this.siege.state.botAttacks?.[this.clanId];
    }

    detach(session) {
        if (session.botSiegeCastleId !== this.siege.definition.id) return;
        require('./BotSiegeMovement').reset(session);
        delete session.botSiegeParty;
        delete session.botSiegeCastleId;
        delete session.siegeDestination;
        delete session.siegeMoveAgainAt;
        delete session.siegeFocusId;
        delete session.siegePvpFocus;
        delete session.siegeRivalFlagClan;
        delete session.siegeGuardClaim;
        delete session.siegeYardReached;
        delete session.siegeDeadAt;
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
        const registerBy = startsAt - siege.config.applicationLead;
        if (owner || at >= registerBy || registerBy - at > 24 * 60 * minute) return;
        const rows = await invoke('Database').execute(["SELECT clanId FROM clan_simulation_clans WHERE mode='autonomous'"]);
        if (!this.active || siege.state.startsAt !== startsAt) return;
        const clans = invoke('GameServer/Clan/ClanService');
        for (const { clanId } of rows.sort((a, b) => a.clanId - b.clanId)) {
            const clan = clans.findById(clanId);
            if (!clan || clan.level < MIN_CLAN_LEVEL || clan.dissolvingExpiryTime > 0 || clan.members.length < 9
                || siege.runtime.castleFor(clan.id) || siege.runtime.botAttackFor?.(clan.id)) continue;
            const members = clan.members.map(member => life.cachedState(member.id));
            if (!members.every(member => member?.accountName?.startsWith('bot_'))) continue;
            const plan = planRoster(siege.definition, members, clan.leaderId, siege.state.endsAt - startsAt);
            if (!plan) continue;
            const { parties, engineers, reserve, reinforcements } = plan;
            const travel = new Map();
            if (!members.every(member => {
                const trip = Travel.transportNeeds(siege.definition, member);
                if (!trip || trip.fee > Payment.coldAdena(member)) return false;
                travel.set(member.characterId, trip);
                return !reinforcements.includes(member.characterId) || this.canFund(member, missingTravelItems(member, trip), trip.fee);
            })) continue;
            const supplied = members.filter(member => !reinforcements.includes(member.characterId));
            if (!this.canSupply(supplied, clan.leaderId, engineers, travel)) continue;
            if (siege.enlistBots(clan, members.map(member => member.characterId), parties, engineers, reserve, { reinforcements })) break;
        }
    }

    canSupply(members, leaderId, engineers, travel) {
        return members.every(member => this.canFund(member, supplyList(member, leaderId, engineers),
            travel?.get(member.characterId)?.fee || 0));
    }

    canFund(member, requests, fee) {
        if (fee > Payment.coldAdena(member)) return false;
        if (!requests.length) return true;
        const market = invoke('GameServer/Bot/Economy/ColdMarketService');
        const money = invoke('GameServer/Bot/Population/RaidSupplyPolicy').cash;
        let budget = money(member) - fee;
        if (budget < 0) return false;
        return requests.every(item => {
            const missing = item.count - (member.inventory?.[item.id]?.amount || 0);
            const quote = market.planPurchase(member, item.id, missing, supplyTerms(item, budget));
            if (!(quote?.units >= missing)) return false;
            budget -= quote.landed ?? quote.cost;
            return budget >= 0;
        });
    }

    async prepare(member, attack, life) {
        if (member.phase !== 'cold' || member.stats?.travel || member.stats?.raidSupplyPreparation
            || ['dead', 'merchant', 'traveling', 'crafting'].includes(member.activity)) return;
        const coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
        const release = invoke('GameServer/Bot/Population/HotActivation').holdForPlayerInvite([member.characterId]);
        if (!release) return;
        try {
            const fence = await coordinator.fenceBot(member.characterId);
            if (!this.active || !this.attack || !fence.ok) return;
            const current = life.cachedState(member.characterId);
            if (!current || current.phase !== 'cold' || current.stats?.travel) return;
            const trip = Travel.transportNeeds(this.siege.definition, current);
            if (!trip) return;
            const market = invoke('GameServer/Bot/Economy/ColdMarketService');
            const cash = invoke('GameServer/Bot/Population/RaidSupplyPolicy').cash(current) - trip.fee;
            if (cash <= 0) return;
            for (const request of supplyList(current, attack.leaderId, attack.engineers)) {
                const missing = request.count - (current.inventory?.[request.id]?.amount || 0);
                const terms = supplyTerms(request, cash);
                const quote = market.planPurchase(current, request.id, missing, terms);
                if (!(quote?.units >= missing) || !Number.isFinite(quote.landed) || quote.landed > cash) continue;
                const maxPrice = require('../Bot/Economy/OfferQuery').topPrice(quote);
                await market.acquire(current, request.id, missing, { ...terms, sourcePlan: quote, towns: [quote.town], maxPrice });
                break;
            }
        } finally {
            coordinator.releaseFence(member.characterId);
            release();
        }
    }

    refreshRoster(clan, attack, life) {
        const members = new Set(clan.members.map(member => member.id));
        const registered = new Set(attack.memberIds);
        const retained = attack.memberIds.filter(id => members.has(id));
        const recruits = clan.members.map(member => member.id).filter(id =>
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

    syncParties(order) {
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
            }
        }
        for (const session of this.sessions) if (!active.has(session)) this.detach(session);
        this.sessions = active;
    }

    stagingFailed(member, at, reason) {
        const id = member.characterId;
        const since = this.stagingFailures.get(id) ?? Math.max(at, this.siege.state.startsAt);
        this.stagingFailures.set(id, since);
        if (at - since < 5 * minute) return false;
        utils.infoWarn('BotSiege', '%s: %s for %s', this.siege.definition.name, reason, member.name);
        this.siege.withdrawBots(this.clanId);
        this.syncParties(null);
        return true;
    }

    async advance(at) {
        const siege = this.siege;
        const population = invoke('GameServer/Bot/Population/PopulationService');
        if (!population.started) return;
        const life = invoke('GameServer/Bot/Population/BotLifeState');
        if (!this.clanId) {
            if (at >= this.nextAt) {
                this.nextAt = at + minute;
                await this.select(at, life);
            }
            return;
        }

        let attack = this.attack;
        const garrison = siege.state.botGarrison;
        if (!attack || this.clanId === siege.state.owner) {
            this.syncParties(garrison?.clanId === this.clanId && at < garrison.until ? garrison : null);
            return;
        }

        if (this.progress.startsAt !== siege.state.startsAt || this.progress.takeover !== siege.state.battle?.takeover) {
            if (this.progress.startsAt != null && this.progress.takeover !== siege.state.battle?.takeover) this.syncParties(null);
            this.progress = { startsAt: siege.state.startsAt, takeover: siege.state.battle?.takeover };
            this.retryAt.clear();
            this.stagingFailures.clear();
        }
        const clan = invoke('GameServer/Clan/ClanService').findById(attack.clanId);
        if (!clan || clan.leaderId !== attack.leaderId || clan.level < MIN_CLAN_LEVEL
            || siege.ownsAnotherCastle?.(attack.clanId)) {
            siege.withdrawBots(attack.clanId);
            this.syncParties(null);
            return;
        }
        attack = this.refreshRoster(clan, attack, life);
        const staging = siege.state.startsAt - at <= 20 * minute;
        this.syncParties(staging ? attack : null);
        Assault.stage(siege, at, this.progress, attack.clanId);
        if (!this.attack) { this.syncParties(null); return; }

        const cursor = this.cursor;
        for (let offset = 0; offset < attack.memberIds.length; offset++) {
            if (!this.active) return;
            const index = (cursor + offset) % attack.memberIds.length;
            const id = attack.memberIds[index];
            const member = life.cachedState(id);
            if (!member || at < (this.retryAt.get(id) || 0)) continue;
            if (staging && member.phase === 'hot') {
                const session = siege.world.registeredActorById(id)?.session;
                if (this.sessions.has(session)) this.stagingFailures.delete(id);
                else if (session?.actor && !session.actor.state.fetchCombats()) {
                    this.retryAt.set(id, at + minute);
                    await population.cooldownSession(session, 'castle_siege');
                    return;
                }
                continue;
            }
            if (member.phase !== 'cold') continue;
            this.cursor = (index + 1) % attack.memberIds.length;
            if (!staging) {
                if (!supplyList(member, attack.leaderId, attack.engineers).length) continue;
                this.retryAt.set(id, at + 30000);
                await this.prepare(member, attack, life);
                return;
            }
            if (!siege.state.battle?.flags[attack.clanId]
                && (!member.loc || !contains(member.loc, siege.definition.battlefield))) {
                const trip = Travel.transportNeeds(siege.definition, member);
                if (!trip || trip.fee > Payment.coldAdena(member)) {
                    this.retryAt.set(id, at + 10000);
                    if (id === attack.leaderId && this.stagingFailed(member, at,
                        trip ? 'cannot afford siege travel' : 'no reachable siege route')) return;
                    continue;
                }
            }
            // A missing consumable can reduce combat effectiveness or make
            // the march longer. It does not cancel the call to the field.
            this.retryAt.set(id, at + 10000);
            const result = await population.requestActivation(member, 'castle_siege', { interruptBackgroundActivity: true });
            if (!this.active || !this.attack) return;
            if (result?.reason === 'no_safe_activation_placement' && id === attack.leaderId && !siege.state.battle?.flags[attack.clanId]) {
                this.stagingFailed(member, at, 'no safe activation placement');
            } else {
                this.stagingFailures.delete(id);
            }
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
