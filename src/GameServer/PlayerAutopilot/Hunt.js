const World = invoke('GameServer/World/World');
const Sources = require('../Knowledge/SourceCatalog');
const Npcs = require('../World/NpcObjectIndex');
const Targets = require('../Bot/AI/BotHuntingTargetPolicy');
const Visibility = require('../Bot/AI/BotHuntingVisibility');
const Loot = invoke('GameServer/Bot/AI/PartyCompanionService');
const Inventory = require('../Inventory/InventoryMutationQueue');
const PickupCapacity = require('../Inventory/PickupCapacity');
const GroundItems = require('../World/GroundItems');
const { canDeposit } = require('../Warehouse/WarehouseItemRules');
const Cargo = require('./Cargo');
const UnloadTrip = require('./UnloadTrip');
const Buffs = require('./Buffs');
const Progression = require('./Progression');

function sources(itemId) {
    const templates = invoke('GameServer/DataCache').npcs;
    const index = require('../Item/ItemTemplateIndex');
    return new Set((Sources.rawSourcesForItem(itemId, 'drops') || []).map(row => row.npcId).filter(id => {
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
    if (actor.isDead() || actor.fetchHp() <= 0)
        return run.goal.kind === 'progression' ? Progression.tick(run) : 'Character died';
    if (session.pendingActorTeleport || session.spotRelocation?.arrivalPending || run.buffPurchase || run.marketTrade) return;
    if (run.trip) return UnloadTrip.tick(run);
    const unloaded = run.unloadResult;
    if (Inventory.hasPending(run.id)) return;
    run.unloadResult = null;
    if (run.refusedLoot) {
        // A concurrent deposit may free up the last slot. Check the actual bag
        // after outstanding awards settle, before committing to another kill.
        const item = run.refusedLoot;
        if (GroundItems.ownedBy(World.items, run.id).has(item)) {
            const { reason } = PickupCapacity.check(actor, item.fetchSelfId(), item.fetchAmount(), item);
            if (reason === 'slots' || reason === 'weight') {
                if (!unloaded && run.cargo && UnloadTrip.begin(run, true)) return;
                const message = reason === 'slots' ? 'Inventory full.' : 'Weight limit reached.';
                if (run.goal.lootPolicy !== 'bot')
                    return [unloaded, message, 'The drop is on the ground.'].filter(Boolean).join(' ');
            } else {
                delete item.partyLootRefusedBags;
                session.lastGroundLootScanAt = 0;
            }
        }
        run.refusedLoot = null;
    }
    if (!unloaded && run.cargo?.size && UnloadTrip.begin(run, false)) return;
    Loot.reconcileGroundLoot(session);
    if (Loot.collectingGroundLoot(session)) { run.activity = 'Collecting loot'; return; }
    if (run.goal.kind === 'level' && actor.fetchLevel() >= run.goal.amount ||
        run.goal.kind === 'item' && run.collected >= run.goal.amount) return 'Goal reached';
    if (Buffs.tick(run)) return;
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

// Called inside the same backpack mutation as the successful ground pickup.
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
