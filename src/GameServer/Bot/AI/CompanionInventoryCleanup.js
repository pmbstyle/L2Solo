'use strict';
const { speech: botText } = require('./BotSpeechLanguage');

const Floor = require('../Population/SurvivalFloor');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const RETRY_MS = 5 * 60 * 1000;
const NPC_UNLOAD_ERRANDS = new Set(['sell_unused_arrows', 'sell_skill_books']);
const LOCAL_ERRANDS = new Set(['unload_inventory', ...NPC_UNLOAD_ERRANDS, 'sell_resources', 'sell_junk', 'restock_shots']);
const isNpcUnload = kind => NPC_UNLOAD_ERRANDS.has(kind);

function playerLeader(session) {
    const leader = session.partyCompanion === true ? session.followPlayerSession : null;
    return leader?.actor && !invoke('GameServer/World/World').isBotSession(leader) ? leader : null;
}

function sharedTown(actor, leader) {
    const transit = invoke('GameServer/Bot/AI/TownTransitPolicy');
    const town = transit.townAt(actor);
    return town && transit.townAt(leader.actor) === town ? town : null;
}

function canContinue(session, actor, kind, target) {
    if (!LOCAL_ERRANDS.has(kind)) return true;
    const leader = playerLeader(session);
    if (!leader) return true;
    const town = sharedTown(actor, leader);
    return !!town && (!target || (
        (!target.town || target.town === town) && invoke('GameServer/Bot/AI/TownTransitPolicy').townAt(target) === town
    ));
}

function announceCapacity(session, actor) {
    const leader = playerLeader(session);
    const backpack = actor.backpack;
    if (!leader || !backpack) return;
    const maxLoad = actor.fetchMaxLoad?.();
    const load = backpack.fetchTotalLoad?.() || 0;
    const slots = backpack.fetchItems?.()?.length || 0;
    const weight = maxLoad > 0 ? load * 100 / maxLoad : 0;
    const occupied = slots * 100 / InventoryLimits.forActor(actor);
    const percent = Math.min(100, Math.max(weight, occupied));
    if (percent <= 60) {
        delete session.inventoryCapacityWarning;
        return;
    }

    const threshold = Math.floor(percent / 10) * 10;
    const leaderId = leader.actor.fetchId?.();
    const previous = session.inventoryCapacityWarning;
    if (previous && previous.leaderId === leaderId && previous.threshold >= threshold) return;
    if (invoke('GameServer/Bot/AI/TownTransitPolicy').townAt(leader.actor)) return;
    const capacity = weight >= occupied ? botText("my carry weight limit") : botText("my inventory slots");
    if (invoke('GameServer/Bot/AI/BotPartyChat').announce(session, {
        priority: 'coordination',
        key: `inventory-capacity:${actor.fetchId()}:${threshold}`,
        text: botText("I've used {0}% of {1}. Can we head to town so I can unload?", Math.floor(percent), capacity)
    })) session.inventoryCapacityWarning = { leaderId, threshold };
}

function errand(session, actor, BotAI) {
    if (!(actor?.fetchMaxLoad?.() > 0) || Number(session.companionUnloadRetryAt || 0) > Date.now()
        || session.activeTrade || session.trade || session.activeNegotiation
        || session.coldLifeState?.stats?.tradeMeeting || session.pendingSupportCast || session.pendingSupportApproach) return null;
    const marks = Floor.bagMarks(actor);
    if (!marks.weight && !marks.full) return null;
    const leader = playerLeader(session);
    const townName = leader && sharedTown(actor, leader);
    if (leader && !townName) return null;
    const Disposition = invoke('GameServer/Bot/Economy/ItemDisposition');
    const state = invoke('GameServer/Bot/Economy/MarketListingPolicy').actorState(session);
    const kind = Disposition.unusedArrowCandidates(state).length ? 'sell_unused_arrows'
        : Disposition.skillBookSaleCandidates(state).length ? 'sell_skill_books' : 'unload_inventory';
    if (kind === 'unload_inventory' && !invoke('GameServer/Bot/Economy/BotWarehouseService')
        .hasActorDepositCandidates(actor, session.coldLifeState, null, { unload: true })) {
        session.companionUnloadRetryAt = Date.now() + RETRY_MS;
        return null;
    }
    const town = leader ? { name: townName } : BotAI.getClosestTown(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ());
    const Catalog = invoke('GameServer/Bot/Economy/TownServiceCatalog');
    const target = Catalog.targetFor(isNpcUnload(kind) ? Catalog.ROLES.GENERIC_MERCHANT : Catalog.ROLES.WAREHOUSE, town?.name, { from: {
        locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ()
    } });
    if (!target || invoke('GameServer/Bot/AI/PartyCompanionService').staysOutOfTown(actor, target)) {
        session.companionUnloadRetryAt = Date.now() + RETRY_MS;
        return null;
    }
    return { kind, target, town };
}

module.exports = { RETRY_MS, announceCapacity, canContinue, errand, isNpcUnload, playerLeader };
