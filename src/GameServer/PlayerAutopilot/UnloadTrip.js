const World = invoke('GameServer/World/World');
const Catalog = require('../Bot/Economy/TownServiceCatalog');
const Npcs = require('../World/NpcObjectIndex');
const Towns = require('../World/TownRespawn');
const GroundItems = require('../World/GroundItems');
const Inventory = require('../Inventory/InventoryMutationQueue');
const PickupCapacity = require('../Inventory/PickupCapacity');
const Navigation = require('../Bot/AI/CompanionNavigationRecovery');
const { bagMarks } = require('../Bot/Population/SurvivalFloor');
const Cargo = require('./Cargo');
const Buffs = require('./Buffs');

const roles = { warehouse: Catalog.ROLES.WAREHOUSE, merchant: Catalog.ROLES.GENERIC_MERCHANT };
const RADIUS = 140;
const STALL_MS = 30000;
const DETOUR_MS = 120000;

function loc(actor) {
    return { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
}

function distance(a, b) {
    return Math.hypot(a.locX - b.locX, a.locY - b.locY, a.locZ - b.locZ);
}

function begin(run, marks, required) {
    const { session } = run, actor = session.actor;
    if (session.activeTrade) return false;
    // Capacity failures get an immediate trip even during the ordinary loot review cooldown.
    if (!required) {
        if (run.goal.lootPolicy === 'bot') {
            const now = Date.now();
            if (run.nextLootReview > now || run.marketVisit || session.plan !== 'hunting' ||
                actor.state.fetchCombats() || actor.isBlocked()) return false;
            if (!marks.weight && run.wish?.activity !== 'selling') return false;
            run.nextLootReview = now + 30000;
        } else {
            const previous = run.lastUnload;
            if (marks.weight <= (previous?.weight || 0)) {
                if (previous) run.lastUnload = marks;
                return false;
            }
        }
    }
    const loads = Cargo.townLoads(run);
    const stops = Object.keys(roles).filter(role => loads[role].length);
    if (!stops.length) return false;
    const origin = loc(actor);
    const town = Towns.getClosestTown(origin.locX, origin.locY, origin.locZ).name;
    const queue = new Set((session.partyGroundPickupQueue || []).map(pickup => pickup.id));
    const pending = queue.size ? [...GroundItems.ownedBy(World.items, run.id)].filter(item => queue.has(item.fetchId())) : [];
    const queuedDrop = pending.find(item => item.fetchSelfId() === run.goal.itemId) || pending[0];
    run.trip = { town, stops, plan: session.plan, queuedDrop };
    if (session.spotRelocation) require('../Bot/AI/BotSpotTravel').cancel(session, actor, 'autopilot_unload');
    run.marketVisit = null;
    session.plan = 'shopping';
    invoke('GameServer/Bot/AI/PartyCompanionService').cancelGroundPickup(session);
    cancelWalk(session);
    session.currentTargetId = undefined;
    run.target = null;
    return true;
}

function service(trip, role, from) {
    for (const row of Catalog.candidates(roles[role], trip.town, { from })) {
        // The Arena Manager uses a warehouse template but offers only duels.
        if (role === 'warehouse' && row.npcSelfId === 8225) continue;
        const npc = Npcs.nearestOfTemplate(World, row.npcSelfId, row.locX, row.locY);
        if (!npc || Math.hypot(npc.fetchLocX() - row.locX, npc.fetchLocY() - row.locY) > 300) continue;
        if (role === 'warehouse' && trip.skippedWarehouses?.has(npc.fetchId())) continue;
        if (!npc.isDead() && !npc.siegeType && !npc.questSpawn?.ownerId && !npc.questSpawn?.questId) return npc;
    }
    return null;
}

function cancelWalk(session) {
    session.actor.automation.abortAll(session.actor);
    Navigation.clear(session);
    session.townRoutePlan = null;
}

function approach(run, target, radius, leg) {
    const { trip, session } = run, actor = session.actor;
    const from = loc(actor), to = loc(target), range = distance(from, to);
    if (range <= radius) return 'arrived';
    const now = Date.now();
    const walk = trip.walk ||= { from, movedAt: now, best: range, closerAt: now, retried: false };
    if (distance(walk.from, from) >= 20) {
        walk.from = from;
        walk.movedAt = now;
    }
    if (walk.best - range >= 20) {
        walk.best = range;
        walk.closerAt = now;
    }
    // Paths around town walls can initially lead away from the destination.
    // Give moving detours longer than a stationary actor, but bound either case.
    let problem;
    if (now - walk.movedAt >= STALL_MS || now - walk.closerAt >= DETOUR_MS) {
        if (walk.retried) problem = 'no route progress';
        else {
            cancelWalk(session);
            Object.assign(walk, { from, movedAt: now, best: range, closerAt: now, retried: true });
        }
    }
    if (!problem && !actor.isBlocked()) {
        const route = Navigation.move(session, actor, to, 'autopilot_' + leg, { targetActor: null, arrivalRadius: Math.floor(radius / 2) });
        if (route.status === 'exhausted') problem = route.diagnostic?.error || 'route exhausted';
    }
    if (problem) {
        utils.infoWarn('Autopilot', '%d skipped %s from (%d,%d,%d) to (%d,%d,%d): %s',
            run.id, leg, from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, problem);
        return 'unreachable';
    }
    return 'travelling';
}

function endWalk(run) {
    if (!run.trip.walk) return;
    cancelWalk(run.session);
    delete run.trip.walk;
}

function nextStop(run) {
    const { trip } = run;
    endWalk(run);
    trip.stops.shift();
    delete trip.npc;
}

async function tick(run) {
    const { session, trip } = run, actor = session.actor;
    const role = trip.stops[0];
    if (!role) {
        if (trip.plan === 'hunting' && Buffs.visitNewbieGuide(run)) {
            delete trip.walk;
            return;
        }
        // All farming goals can resume from town. Only an outstanding pickup
        // has a specific location worth walking back to.
        const owned = GroundItems.ownedBy(World.items, run.id);
        if (trip.pickup && !owned.has(trip.pickup)) {
            endWalk(run);
            trip.pickup = null;
        }
        const drop = trip.pickup ||= [run.refusedLoot, trip.queuedDrop].find(item => item && owned.has(item)
            && !PickupCapacity.check(actor, item.fetchSelfId(), item.fetchAmount(), item).reason);
        if (drop) {
            run.activity = 'Returning for dropped loot';
            const result = approach(run, drop, 40, 'pickup');
            if (result === 'travelling') return;
            if (result === 'arrived') session.lastGroundLootScanAt = 0;
        }
        endWalk(run);
        session.plan = trip.plan;
        run.trip = null;
        run.nextSearch = 0;
        if (run.goal.kind === 'progression') {
            require('../Bot/AI/SpotService').leaveSpot(session);
            session.initialSpawnCoord = loc(actor);
            run.wish = null;
            run.nextReview = 0;
        }
        if (run.goal.lootPolicy === 'bot') run.nextLootReview = Date.now() + 30000;
        run.lastUnload = bagMarks(actor);
        run.unloadResult = { problem: trip.problem };
        return;
    }
    const npc = trip.npc ||= service(trip, role, loc(actor));
    if (!npc) {
        trip.problem = role === 'warehouse' ? trip.warehouseFailure || 'Warehouse unavailable.' : 'Merchant unavailable.';
        nextStop(run);
        return;
    }
    run.activity = role === 'warehouse' ? 'Visiting the warehouse keeper' : 'Visiting the NPC merchant';
    const available = !npc.isDead() && Npcs.find(World, npc.fetchId()) === npc;
    const result = available ? approach(run, npc, RADIUS, role) : 'unavailable';
    if (result === 'travelling') return;
    if (result !== 'arrived') {
        if (role === 'warehouse') {
            (trip.skippedWarehouses ||= new Set()).add(npc.fetchId());
            if (result === 'unreachable') trip.warehouseFailure = 'Warehouse unreachable.';
            endWalk(run);
            delete trip.npc;
            return;
        }
        trip.problem = result === 'unreachable' ? 'Merchant unreachable.' : 'Merchant unavailable.';
    } else {
        const problem = await Inventory.run(actor.backpack, () => Cargo.unload(run, role, () => {
            if (run.reason || actor.isDead() || npc.isDead() || Npcs.find(World, npc.fetchId()) !== npc
                || distance(loc(actor), loc(npc)) > RADIUS) throw Error('Town visit interrupted');
        }));
        if (problem) trip.problem = problem;
    }
    nextStop(run);
}

module.exports = { begin, tick };
