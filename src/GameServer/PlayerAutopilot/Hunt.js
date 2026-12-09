const World = invoke('GameServer/World/World');
const Sources = require('../Knowledge/SourceCatalog');
const Npcs = require('../World/NpcObjectIndex');
const Targets = require('../Bot/AI/BotHuntingTargetPolicy');
const Visibility = require('../Bot/AI/BotHuntingVisibility');
const PendingSweep = require('../Bot/AI/PendingSweep');
const SpoilSweep = invoke('GameServer/Npc/SpoilSweep');
const Loot = invoke('GameServer/Bot/AI/PartyCompanionService');
const Inventory = require('../Inventory/InventoryMutationQueue');
const PickupCapacity = require('../Inventory/PickupCapacity');
const { bagMarks } = require('../Bot/Population/SurvivalFloor');
const GroundItems = require('../World/GroundItems');
const { canDeposit } = require('../Warehouse/WarehouseItemRules');
const Cargo = require('./Cargo');
const UnloadTrip = require('./UnloadTrip');
const Buffs = require('./Buffs');
const Progression = require('./Progression');
const Party = require('./Party');
const Revival = require('../Bot/AI/PartyRevivalService');

function recoverFromDeath(run) {
    const { session } = run, actor = session.actor;
    const now = Date.now();
    if (!actor.isDead()) invoke(path.actor).die(session, actor);
    if (!run.deathStartedAt) {
        run.deathStartedAt = now;
        // A town restart invalidates the route, but its unsold cargo and goal still belong to this run.
        run.trip = null;
        run.unloadResult = null;
        run.unloadRetry = null;
        run.unloadEscapeUsed = false;
        run.marketVisit = null;
        run.bufferVisit = null;
        run.target = null;
        run.nextSearch = 0;
        run.nextReview = 0;
        run.lastUnload = null;
        Loot.cancelGroundPickup(session);
        require('../Bot/AI/BotSpotTravel').cancel(session, actor, 'death');
        session.currentTargetId = undefined;
        session.plan = 'hunting';
    }
    run.activity = 'Waiting to restart in town';
    // A skill resurrection restores HP before the stand-up animation clears the dead flag.
    if (actor.fetchHp() > 0) {
        run.standingUpSince ??= now;
        if (now - run.standingUpSince < 5000) return;
    }
    // Let the native AI clean up combat/trade and give the party time for a resurrection.
    // Its combat pause can last indefinitely. The pilot owns an independent wall-clock deadline.
    const deadline = session.hotBackgroundPartyId ? Revival.PARTY_REVIVE_TIMEOUT_MS + 30000 : 12000;
    if (now - Math.min(run.deathStartedAt, session.deathTimerStart ?? now) < deadline)
        invoke('GameServer/Bot/BotAI').tick(session);
    else invoke('GameServer/Network/Request/RestartPoint').consume(session, { location: 0 });
}

function sources(itemId, canSpoil) {
    const templates = invoke('GameServer/DataCache').npcs;
    const index = require('../Item/ItemTemplateIndex');
    const rows = Sources.rawSourcesForItem(itemId, 'drops') || [];
    const sources = canSpoil ? [...rows, ...(Sources.rawSourcesForItem(itemId, 'spoils') || [])] : rows;
    return new Set(sources.map(row => row.npcId).filter(id => {
        const npc = index.find(templates, id);
        return npc?.template?.kind === 'Monster' && Targets.canHunt(npc);
    }));
}

function loc(actor) {
    return { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
}

function distance(actor, npc) {
    return Math.hypot(actor.fetchLocX() - npc.fetchLocX(), actor.fetchLocY() - npc.fetchLocY(),
        actor.fetchLocZ() - npc.fetchLocZ());
}

function eligible(run, npc) {
    const actor = run.session.actor;
    return npc?.fetchKind() === 'Monster' && !npc.isDead() && Targets.canHunt(npc)
        && !npc.fetchIsSummon() && !npc.siegeType && !npc.questSpawn?.ownerId && !npc.questSpawn?.questId
        && (run.sources ? run.sources.has(npc.fetchSelfId()) :
            npc.fetchLevel() <= actor.fetchLevel() + 2 && npc.fetchLevel() >= actor.fetchLevel() - 8)
        && (run.avoid.get(npc.fetchId()) || 0) <= Date.now();
}

function nearest(run, list) {
    let best = null, bestScore = Infinity;
    const actor = run.session.actor;
    for (const npc of list) {
        if (!eligible(run, npc)) continue;
        const score = distance(actor, npc) + 65 * Math.abs(actor.fetchLevel() - npc.fetchLevel());
        if (score < bestScore) { best = npc; bestScore = score; }
    }
    return best;
}

function findTarget(run) {
    const actor = run.session.actor;
    const nearby = nearest(run, World.fetchNpcsInRadius(actor.fetchLocX(), actor.fetchLocY(), 3500));
    if (nearby) return nearby;
    if (Date.now() < run.nextSearch) return null;
    run.nextSearch = Date.now() + 15000;
    if (!run.sources || run.sources.size > 100) return nearest(run, World.npc.spawns);
    return nearest(run, Array.from(run.sources).flatMap(id => [...Npcs.ofTemplate(World, id)]));
}

function tick(run) {
    const session = run.session, actor = session.actor;
    if (session.hotBackgroundPartyId) Party.validate(run);
    if (actor.isDead() || actor.fetchHp() <= 0)
        return recoverFromDeath(run);
    if (session.pendingActorTeleport || session.spotRelocation?.arrivalPending || run.buffPurchase || run.marketTrade) return;
    if (run.deathStartedAt) {
        run.deathStartedAt = null;
        run.standingUpSince = null;
        session.initialSpawnCoord = loc(actor);
        if (!session.hotBackgroundPartyId) require('../Bot/AI/SpotService').leaveSpot(session);
    }
    if (run.trip) return UnloadTrip.tick(run);
    const unloadResult = run.unloadResult;
    if (Inventory.hasPending(run.id)) return;
    run.unloadResult = null;
    let refusalReason;
    let capacityReason;
    if (run.refusedLoot) {
        // A concurrent deposit may free up the last slot. Check the actual bag
        // after outstanding awards settle, before committing to another kill.
        const item = run.refusedLoot;
        // The drop keeps its party owner when the character leaves to unload.
        if (GroundItems.ownedBy(World.items, GroundItems.ownerOf(item)).has(item)) {
            const { reason } = PickupCapacity.check(actor, item.fetchSelfId(), item.fetchAmount(), item);
            if (reason === 'slots' || reason === 'weight') {
                refusalReason = 'The drop is on the ground.';
                capacityReason = reason;
            } else {
                delete item.partyLootRefusedBags;
                session.lastGroundLootScanAt = 0;
            }
        }
        if (!refusalReason) run.refusedLoot = null;
    }
    if (!refusalReason && run.refusedSweep) {
        const { npc, item } = run.refusedSweep;
        if (Npcs.find(World, npc.fetchId()) === npc && SpoilSweep.isUnswept(npc) && !SpoilSweep.corpseExpired(npc)) {
            const { reason } = PickupCapacity.check(actor, item.selfId, item.amount, item);
            if (reason === 'slots' || reason === 'weight') {
                refusalReason = 'The spoil is on the corpse.';
                capacityReason = reason;
            }
        }
        if (!refusalReason) run.refusedSweep = null;
    }
    const marks = run.cargo ? bagMarks(actor) : null;
    const full = marks?.full;
    const goalReached = run.goal.kind === 'level' && actor.fetchLevel() >= run.goal.amount ||
        run.goal.kind === 'item' && run.collected >= run.goal.amount;
    if (full || refusalReason) {
        if (goalReached) return 'Goal reached';
        const retry = run.unloadRetry;
        if (retry && !unloadResult) {
            run.activity = retry.activity;
            if (!retry.ready) {
                if (Date.now() >= retry.at) return UnloadTrip.checkRetry(run, retry);
                return;
            }
            if (session.activeTrade) return;
            retry.ready = false;
        }
    } else {
        run.unloadRetry = null;
        run.unloadEscapeUsed = false;
    }
    if (!unloadResult && run.cargo?.size && UnloadTrip.begin(run, marks, !!(refusalReason || full))) {
        Party.leave(run);
        return;
    }
    if (refusalReason || full) {
        const bagMessage = capacityReason === 'weight' ? 'Weight limit reached.' : 'Inventory full.';
        const message = [unloadResult?.problem, bagMessage, refusalReason].filter(Boolean).join(' ');
        if (unloadResult && run.cargo?.size && Object.values(Cargo.townLoads(run)).some(lines => lines.length)) {
            const conditions = run.unloadRetry?.conditions;
            run.activity = message + (conditions ? ' Waiting for unloading conditions to change.' : ' Waiting to retry unloading.');
            run.unloadRetry = { at: Date.now() + 60000, activity: run.activity, from: loc(actor), conditions };
            return;
        }
        return message;
    }
    if (run.goal.kind !== 'progression' && session.pendingSweeps &&
        PendingSweep.tick(session, actor, invoke(path.actor), invoke('GameServer/Bot/BotAI'))) {
        run.activity = 'Sweeping spoiled loot';
        return;
    }
    if (!session.hotBackgroundPartyId) {
        Loot.reconcileGroundLoot(session);
        if (Loot.collectingGroundLoot(session)) { run.activity = 'Collecting loot'; return; }
    }
    if (goalReached) return 'Goal reached';
    if (!session.hotBackgroundPartyId && Buffs.tick(run)) return;
    if (run.goal.kind === 'progression') return Progression.tick(run);
    if (actor.isBlocked() || session.pendingPathRequest || session.moveTimer || actor.state.inMotion()) return;
    if (!eligible(run, run.target)) run.target = null;
    const target = run.target || findTarget(run);
    if (!target) { run.activity = 'Waiting for a suitable monster'; return; }
    const range = distance(actor, target);
    // Rotate away from unreachable spawns or an attack which cannot do damage.
    const now = Date.now();
    const hp = target.fetchHp();
    if (target !== run.target || range + 24 < run.lastDistance || hp !== run.lastHp) {
        run.lastProgress = now;
        run.lastDistance = range;
        run.lastHp = hp;
    } else if (now - run.lastProgress > 18000) {
        run.avoid.set(target.fetchId(), now + 90000);
        for (const [id, until] of run.avoid) if (until <= now) run.avoid.delete(id);
        run.target = null;
        return;
    }
    run.target = target;
    if (range > 850 || !Visibility.canSee(actor, target)) {
        run.activity = 'Travelling to ' + target.fetchName();
        actor.moveTo({ from: loc(actor), to: loc(target), arrivalRadius: 40, pathMaxNodes: 16000 });
        return;
    }
    run.activity = 'Hunting ' + target.fetchName();
    actor.setDestId(target.fetchId());
    invoke('GameServer/Bot/BotAI').executeCombat(session, actor, target, invoke(path.actor));
}

// Called inside the same backpack mutation as the successful loot award.
// Only its credited amount can be deposited, including when it joined an older stack.
async function collect(run, selfId, awards) {
    if (run.goal.kind === 'item' && run.goal.itemId === selfId)
        run.collected += awards.reduce((sum, award) => sum + award.amount, 0);
    if (run.cargo) return Cargo.record(run, awards);
    if (!run.goal.warehouse) return;
    const backpack = run.session.actor.backpack;
    const lines = [];
    for (const award of awards) {
        const item = backpack.fetchItems().find(item => item.fetchId() === award.id);
        if (item && canDeposit(item)) lines.push({ ...award, selfId, stackable: item.fetchStackable() === true });
    }
    if (!lines.length) return;
    await Cargo.deposit(run, lines);
}

module.exports = { sources, loc, tick, collect };
