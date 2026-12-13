'use strict';

const Event = require('./index');
const R = require('./Rules');
const C = require('./Catalog');
const Policy = require('./BotPolicy');
const Index = require('../../World/NpcObjectIndex');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const { isBotAccount } = require('../../AfkTrade/BoardRules');
const priests = Object.keys(C.locations).map(Number).filter(C.priest);
const ai = name => invoke('GameServer/Bot/AI/' + name);

function order(session, state, cfg, now) {
    const actor = session.actor;
    if (state.period === R.VALIDATE && (!state.winner || state.players[actor.fetchId()]?.side !== state.winner)) return;
    const items = actor.backpack.fetchItems();
    const stock = new Map();
    for (const item of items) {
        if (item.fetchEquipped() || item.fetchPetLocked?.()) continue;
        const id = item.fetchSelfId();
        stock.set(id, (stock.get(id) || 0) + item.fetchAmount());
    }
    return Policy.order(state, cfg, { account: session.accountId, id: actor.fetchId(), classId: actor.fetchClassId(),
        clanId: actor.fetchClanId?.(), leader: session.followPlayerSession?.actor?.fetchId(),
        slots: items.length, capacity: InventoryLimits.forActor(actor),
        count: id => stock.get(id) || 0 }, now);
}

function eligible(session, bot) {
    return isBotAccount(session.accountId) && !session.playerAutopilot && session.persistenceMode !== 'ephemeral'
        && session.actor === bot && !session.characterLeaving && !session.botSiegeParty && !session.pendingTownTrip
        && !session.spotRelocation && !session.hotBackgroundPartyId
        && !session.activeTrade && !session.botTrade && !session.activeEnchantItem && !session.coldLifeState?.stats?.tradeMeeting
        && !bot.fetchPrivateStoreType?.() && !bot.fetchKarma?.() && !bot.isDead() && !bot.state.fetchCasts?.()
        && !ai('BotTownTravel').hasCombatThreat(session, bot);
}

async function exchange(session, npc) {
    const previous = session.activeNpcTalk;
    const talk = session.activeNpcTalk = { objectId: npc.fetchId(), selfId: npc.fetchSelfId() };
    try {
        await Event.interact(session, npc, (state, cfg, now) => {
            if (session.plan !== 'shopping' || !eligible(session, session.actor)) return {};
            const offer = order(session, state, cfg, now);
            if (!offer || !(offer.market ? talk.selfId === 8092 : offer.side === C.priest(talk.selfId))) return {};
            if (offer.participant) state.players[session.actor.fetchId()] = offer.participant;
            return offer;
        });
    } finally {
        if (session.activeNpcTalk === talk) session.activeNpcTalk = previous;
    }
}

function end(session, visit, backoff = 5000, now = Date.now()) {
    if (session.signsVisit !== visit) return false;
    delete session.signsVisit;
    ai('TownNpcApproach').reset(session);
    ai('CompanionNavigationRecovery').clear(session);
    if (session.plan === 'shopping') session.plan = visit.resume;
    session.signsCheckAt = now + backoff;
    return false;
}

function tick(session, bot, now = Date.now()) {
    const run = Event.current();
    let visit = session.signsVisit;
    if (!visit) {
        if (!run?.cfg.botParticipation || !run.state || session.signsCheckAt > now
            || run.state.period !== R.COMPETE && run.state.period !== R.VALIDATE
            || !['hunting', 'resting', 'following'].includes(session.plan) || !eligible(session, bot)
            || bot.fetchLevel() < 20) return false;
        session.signsCheckAt = now + 5000;
        const offer = order(session, run.state, run.cfg, now);
        if (!offer) return false;
        const transit = ai('TownTransitPolicy');
        const town = transit.townAt(bot);
        if (!town) return false;
        const respawn = invoke('GameServer/World/TownRespawn');
        let closest, distance = 8500;
        for (const id of offer.market ? [8092] : priests.filter(id => C.priest(id) === offer.side)) {
            for (const npc of Index.ofTemplate(run.world, id)) {
                const d = Event.distance(bot, Event.position(npc));
                if (d >= distance) continue;
                const npcTown = transit.townAt(npc)
                    || respawn.getClosestTown(npc.fetchLocX(), npc.fetchLocY(), npc.fetchLocZ())?.name;
                if (npcTown !== town) continue;
                closest = npc;
                distance = d;
            }
        }
        if (!closest || session.partyCompanion && distance > 500) return false;
        const visitTimeoutMs = Math.max(45000, Math.min(120000, Math.ceil(distance * 15)));
        visit = session.signsVisit = { npc: closest, resume: session.plan, expires: now + visitTimeoutMs,
            target: { ...transit.pointOf(closest), town, actorId: closest.fetchId(),
                npcSelfId: closest.fetchSelfId(), head: closest.fetchHead?.() } };
        session.plan = 'shopping';
    }
    if (visit.pending) return true;
    if (!run || session.plan !== 'shopping' || !eligible(session, bot)
        || Index.find(run.world, visit.target.actorId) !== visit.npc || visit.npc.isDead?.()
        || session.partyCompanion && ai('TownTransitPolicy').townAt(session.followPlayerSession?.actor) !== visit.target.town)
        return end(session, visit, 5000, now);
    if (now >= visit.expires) return end(session, visit, 60000, now);
    const plan = ai('TownNpcApproach').planOpen(session, bot, visit.target, 'seven_signs',
        { bodiesNear: ai('TownNpcBodies').seenBy(bot) });
    if (plan.ready) {
        if (bot.state.fetchCombats?.()) return true;
        bot.automation?.abortAll?.(bot);
        let retryMs = 5000;
        visit.pending = exchange(session, visit.npc).catch(error => {
            if (/^(Your inventory|Your load)/.test(error.message)) retryMs = 60000;
            else if (!/^Speak to the NPC/.test(error.message))
                require('../../../FailureLog').note('seven_signs.bot_visit', error);
        }).finally(() => end(session, visit, retryMs));
        return true;
    }
    const route = ai('CompanionNavigationRecovery').move(session, bot, plan.destination, 'seven_signs',
        { targetActor: null, arrivalRadius: plan.arrivalRadius });
    return route.status === 'exhausted' ? end(session, visit, 60000, now) : true;
}

module.exports = { tick, exchange };
