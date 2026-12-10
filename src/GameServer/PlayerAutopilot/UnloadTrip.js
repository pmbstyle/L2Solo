const World = invoke('GameServer/World/World');
const Catalog = require('../Bot/Economy/TownServiceCatalog');
const Npcs = require('../World/NpcObjectIndex');
const Towns = require('../World/TownRespawn');
const GroundItems = require('../World/GroundItems');
const Inventory = require('../Inventory/InventoryMutationQueue');
const PickupCapacity = require('../Inventory/PickupCapacity');
const Navigation = require('../Bot/AI/CompanionNavigationRecovery');
const Counter = require('../Bot/AI/TownNpcApproach');
const WarehouseLimits = require('../Warehouse/PersonalWarehouseLimits');
const { bagMarks } = require('../Bot/Population/SurvivalFloor');
const Cargo = require('./Cargo');
const Buffs = require('./Buffs');
const Detour = require('./UnloadDetour');
const Payment = require('../Bot/Travel/TripPayment');
const escapeSkill = require('../Items/C4ItemSkills').resolve(Payment.SCROLL_OF_ESCAPE);
const Transit = require('../Bot/AI/TownTransitPolicy');
const Market = require('./Market');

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

function loadSignature(lines) {
    return lines.map(({ id, amount }) => `${id}:${amount}`).sort().join(',');
}

function begin(run, marks, required) {
    const { session } = run, actor = session.actor;
    if (session.activeTrade) return false;
    const previous = run.lastUnload;
    // Capacity failures get an immediate trip even during the ordinary loot review cooldown.
    if (!required) {
        if (run.goal.lootPolicy === 'bot') {
            const now = Date.now();
            if (run.nextLootReview > now || run.marketVisit || session.plan !== 'hunting' ||
                actor.state.fetchCombats() || actor.isBlocked()) return false;
            if (!marks.weight && run.wish?.activity !== 'selling') return false;
            run.nextLootReview = now + 30000;
        } else {
            if (marks.weight <= (previous?.weight || 0)) {
                if (previous) run.lastUnload = marks;
                return false;
            }
        }
    }
    const loads = Cargo.townLoads(run);
    const origin = loc(actor);
    const town = Towns.getClosestTown(origin.locX, origin.locY, origin.locZ).name;
    const failures = run.unloadFailures?.get(town);
    const failedLoads = { ...failures?.failedLoads };
    const unreachableNpcs = new Set(failures?.unreachableNpcs);
    const trip = { town, required, failedLoads, unreachableNpcs, plan: session.plan };
    // Route failures are tied to the NPC. A fresh load can retry a failed transfer.
    const stops = Object.keys(roles).filter(role => loads[role].length &&
        (required || (failedLoads[role] !== loadSignature(loads[role]) && service(trip, role, origin))));
    if (!stops.length) return false;
    const queue = new Set((session.partyGroundPickupQueue || []).map(pickup => pickup.id));
    const pending = queue.size ? [...GroundItems.ownedBy(World.items, run.id)].filter(item => queue.has(item.fetchId())) : [];
    const queuedDrop = pending.find(item => item.fetchSelfId() === run.goal.itemId) || pending[0];
    run.trip = { ...trip, stops, queuedDrop };
    if (session.spotRelocation) require('../Bot/AI/BotSpotTravel').cancel(session, actor, 'autopilot_unload');
    run.marketVisit = null;
    session.plan = 'shopping';
    invoke('GameServer/Bot/AI/PartyCompanionService').cancelGroundPickup(session);
    cancelWalk(session);
    if (actor.state.fetchSeated()) invoke('GameServer/Actor/Generics/Posture')(session, actor, false);
    session.currentTargetId = undefined;
    run.target = null;
    return true;
}

function* services(trip, role, from) {
    for (const row of Catalog.candidates(roles[role], trip.town, { from })) {
        // The Arena Manager uses a warehouse template but offers only duels.
        if (role === 'warehouse' && row.npcSelfId === 8225) continue;
        const npc = Npcs.nearestOfTemplate(World, row.npcSelfId, row.locX, row.locY);
        if (!npc || Math.hypot(npc.fetchLocX() - row.locX, npc.fetchLocY() - row.locY) > 300) continue;
        if (trip.skippedNpcs?.has(npc.fetchId())) continue;
        if (!trip.required && trip.unreachableNpcs.has(npc.fetchId()) && distance(from, loc(npc)) > RADIUS) continue;
        if (!npc.isDead() && !npc.siegeType && !npc.questSpawn?.ownerId && !npc.questSpawn?.questId) yield npc;
    }
}

function service(trip, role, from) {
    return services(trip, role, from).next().value;
}

function canRecall(run) {
    const actor = run.session.actor;
    if (run.goal.lootPolicy !== 'bot' || run.unloadEscapeUsed || !Payment.hasActorScroll(actor) ||
        actor.state.fetchCasts() || actor.state.fetchCombats() || actor.isBlocked() ||
        invoke('GameServer/Karma').closesTowns(actor.fetchKarma()) || Transit.townAt(actor)) return false;
    const skill = actor.backpack.buildItemSkill(escapeSkill);
    return !!skill && actor.canUseSkill(skill);
}

// Probe from where the last trip ended. Walking between two failed counters
// must not itself count as a change that starts another round.
async function checkRetry(run, retry) {
    const actor = run.session.actor, from = loc(actor);
    const town = Towns.getClosestTown(from.locX, from.locY, from.locZ).name;
    const loads = Cargo.townLoads(run);
    const merchants = loads.merchant.length ? [...services({ town, required: true }, 'merchant', from)] : [];
    const keepers = [...services({ town, required: true }, 'warehouse', from)];
    const stations = [...merchants, ...keepers].map(npc =>
        [npc.fetchId(), npc.fetchLocX(), npc.fetchLocY(), npc.fetchLocZ()].join(':')).sort();
    let deposits = [];
    if (keepers.length) {
        const rows = await invoke('Database').fetchPlayerWarehouseItems(run.id, run.account);
        const freeSlot = rows.length < WarehouseLimits.playerCapacity();
        deposits = [...loads.warehouse, ...loads.merchant].filter(line => freeSlot || line.stackable && !line.item.fetchPetData()
            && rows.some(row => row.selfId === line.selfId && !row.petData && row.enchant === line.item.fetchEnchantLevel()));
    }
    const canSell = merchants.length > 0 && Cargo.hasRoomForPayout(actor, loads.merchant);
    const conditions = JSON.stringify([town, stations, canSell, loadSignature(loads.merchant), loadSignature(loads.warehouse),
        loadSignature(deposits), canRecall(run), invoke('GameServer/Geodata/GeodataEngine').navigationRevision]);
    retry.ready = conditions !== retry.conditions || distance(from, retry.from) > RADIUS;
    retry.conditions = conditions;
    retry.at = Date.now() + 60000;
}

function cancelWalk(session) {
    session.actor.automation.abortAll(session.actor);
    Navigation.clear(session);
    Counter.reset(session);
}

function approach(run, target, radius, leg, counter = null) {
    const { trip, session } = run, actor = session.actor;
    const from = loc(actor), to = loc(target), range = distance(from, to);
    if (range <= radius && (!counter || Counter.canInteract(from, counter))) return 'arrived';
    const plan = counter && Counter.plan(session, actor, counter, 'autopilot_' + leg);
    if (plan?.ready) return 'arrived';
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
        const route = Navigation.move(session, actor, plan?.destination || to, 'autopilot_' + leg,
            { targetActor: null, arrivalRadius: plan?.arrivalRadius ?? Math.floor(radius / 2) });
        if (route.status === 'exhausted') problem = route.diagnostic?.error || 'route exhausted';
    }
    if (problem) {
        utils.infoWarn('Autopilot', '%d could not reach %s from (%d,%d,%d) to (%d,%d,%d): %s',
            run.id, leg, from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, problem);
        return 'unreachable';
    }
    return 'travelling';
}

function endWalk(run) {
    if (!run.trip.walk && !run.trip.detour) return;
    cancelWalk(run.session);
    delete run.trip.walk;
    delete run.trip.detour;
}

function nextStop(run, problem, routeFailed = false) {
    const { trip } = run;
    endWalk(run);
    const role = trip.stops.shift();
    if (problem) trip.problem = problem;
    if (routeFailed && trip.unreachable) trip.walkFailed = true;
    if (problem && !routeFailed) {
        trip.failedLoads[role] = loadSignature(Cargo.townLoads(run)[role]);
    } else delete trip.failedLoads[role];
    delete trip.npc;
    delete trip.triedDetour;
    delete trip.skippedNpcs;
    delete trip.unreachable;
    if (role === 'merchant' && trip.required && problem && Cargo.townLoads(run).merchant.length
        && service(trip, 'warehouse', loc(run.session.actor))) {
        // An unsold lot can still free up its slot through a physical warehouse deposit.
        trip.storeSaleLots = true;
        trip.stops.push('warehouse');
    }
}

// Keep the original unloading errand through the cast. Spending the last scroll
// frees a slot, but the surplus still needs to reach a counter after landing.
function recallForUnload(run) {
    const { session, trip } = run, actor = session.actor;
    if (trip.castingEscape) {
        if (actor.state.fetchCasts() || session.pendingActorTeleport) return true;
        trip.castingEscape = false;
        if (actor.teleportSequence !== trip.beforeRecall) {
            const loads = Cargo.townLoads(run);
            trip.town = Towns.getClosestTown(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ()).name;
            trip.stops = Object.keys(roles).filter(role => loads[role].length);
            trip.unreachableNpcs.clear();
            trip.failedLoads = {};
            trip.problem = null;
            trip.storeSaleLots = false;
            trip.joinAttempts = 0;
            run.unloadRetry = null;
            return true;
        }
    }
    if (!trip.required || !trip.walkFailed || !canRecall(run) ||
        !(bagMarks(actor).full || run.refusedLoot || run.refusedSweep) ||
        !Object.values(Cargo.townLoads(run)).some(lines => lines.length)) return false;
    trip.beforeRecall = actor.teleportSequence;
    actor.backpack.useItem(session, actor.backpack.fetchItemFromSelfId(Payment.SCROLL_OF_ESCAPE).fetchId());
    trip.castingEscape = actor.state.fetchCasts();
    if (trip.castingEscape) {
        run.unloadEscapeUsed = true;
        run.activity = 'Using a Scroll of Escape to unload';
    }
    return trip.castingEscape;
}

async function tick(run) {
    const { session, trip } = run, actor = session.actor;
    const role = trip.stops[0];
    if (!role) {
        if (recallForUnload(run)) return;
        if (run.goal.lootPolicy === 'bot' && Market.stockScroll(run)) return;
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
        const { town, failedLoads, unreachableNpcs } = trip;
        if (unreachableNpcs?.size || Object.keys(failedLoads || {}).length) {
            (run.unloadFailures ||= new Map()).set(town, { failedLoads, unreachableNpcs });
        } else run.unloadFailures?.delete(town);
        run.unloadResult = { problem: trip.problem };
        return;
    }
    const npc = trip.npc ||= service(trip, role, loc(actor));
    if (!npc) {
        const serviceName = role === 'warehouse' ? 'Warehouse' : 'Merchant';
        nextStop(run, serviceName + (trip.unreachable ? ' unreachable.' : ' unavailable.'), true);
        return;
    }
    run.activity = role === 'warehouse' ? 'Visiting the warehouse keeper' : 'Visiting the NPC merchant';
    const available = !npc.isDead() && Npcs.find(World, npc.fetchId()) === npc;
    const counter = Counter.npcTarget(npc);
    let result = 'unavailable';
    if (available) {
        if (trip.detour) {
            run.activity = 'Following a town route to ' + npc.fetchName();
            result = Detour.tick(run, counter);
            if (result === 'arrived' || result === 'at counter') endWalk(run);
            if (result === 'at counter') result = approach(run, npc, RADIUS, role, counter);
        } else result = approach(run, npc, RADIUS, role, counter);
        if (result === 'unreachable' && !trip.triedDetour) {
            endWalk(run);
            trip.triedDetour = true;
            trip.detour = Detour.start(trip, loc(actor), counter);
            if (trip.detour) return;
        }
    }
    if (result === 'travelling') return;
    if (result !== 'arrived') {
        (trip.skippedNpcs ||= new Set()).add(npc.fetchId());
        if (result === 'unreachable') {
            trip.unreachable = true;
            trip.unreachableNpcs.add(npc.fetchId());
        }
        endWalk(run);
        delete trip.npc;
        delete trip.triedDetour;
        return;
    }
    trip.unreachableNpcs.delete(npc.fetchId());
    const problem = await Inventory.run(actor.backpack, () => Cargo.unload(run, role, () => {
        if (run.reason || actor.isDead() || npc.isDead() || Npcs.find(World, npc.fetchId()) !== npc
            || !Counter.canInteract(loc(actor), Counter.npcTarget(npc))) throw Error('Town visit interrupted');
    }, trip.storeSaleLots)).catch(error => {
        if (error.message !== 'Town visit interrupted') throw error;
        return 'Town visit interrupted.';
    });
    if (run.reason || actor.isDead()) return;
    if (!problem) run.nextScrollCheck = 0;
    nextStop(run, problem);
}

module.exports = { begin, tick, checkRetry };
