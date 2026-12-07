const assert = require('node:assert/strict');
require('./helpers/databaseIsolation');
require('../src/Global');

const Geodata = invoke('GameServer/Geodata/GeodataEngine');
const Corridor = invoke('GameServer/Geodata/TownPathCorridor');
const MoveTo = invoke('GameServer/Actor/Generics/MoveTo');
const Recovery = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
const Hunting = invoke('GameServer/Bot/AI/States/HuntingState');
const Automation = invoke('GameServer/Automation');
const World = invoke('GameServer/World/World');
const Towns = invoke('GameServer/Bot/AI/TownPathfinder');
const Respawn = invoke('GameServer/World/TownRespawn');
const Listings = invoke('GameServer/Bot/Economy/ColdMarketListingService');
const ShopPlaces = invoke('GameServer/Bot/Economy/ShopPlaces');

invoke('GameServer/Geodata/VirtualObstacles/index').init();
assert(Geodata.loadRegion(19, 21), 'the observed Gludio routes require real geodata');

for (const town of Object.values(Respawn.towns)) {
    const { locX, locY, locZ } = Listings.townCenter(town.name);
    const cell = Geodata.getCellData(locX, locY, locZ);
    assert(Geodata.hasGeo(locX, locY) && cell.nswe && Math.abs(cell.z - locZ) <= 200,
        `${town.name} needs a walkable floor within meeting range`);
}
const floran = Listings.townCenter('Floran Village');
const village = Respawn.towns.floran_village;
assert(ShopPlaces.isOnSquare(village.name, floran), 'the Floran meeting belongs on the trading square');
assert(Corridor.visible(village, floran), 'the Floran meeting is reachable from the village centre');

let now = Date.now(), serial = 0, searches = 0;
const timers = new Map();
const original = { now: Date.now, setTimeout, clearTimeout, clearInterval, users: World.user };
// Only the movement clock is accelerated. A* and the shared route delivery
// use real map data; no server, world database or player is modified.
const pool = {
    request(r) {
        searches++;
        const path = Geodata.findPath(r.startX, r.startY, r.startZ, r.endX, r.endY, r.endZ, r.maxNodes,
            { debug: false, goalRadius: r.goalRadius, goalZTolerance: r.goalZTolerance });
        if (path) for (let i = 1; i < path.length; i++) {
            assert(Corridor.visible(path[i - 1], path[i]), 'a town route must not cross blocked geometry');
        }
        return Promise.resolve(Corridor.build(path));
    },
    cancel() {}
};

function fixture(id, start) {
    const loc = { ...start };
    const session = { accountId: `bot_trade_route_${id}`, plan: 'hunting',
        pendingFarmDepartureAnnouncement: true, pathfindingWorkerPool: pool, dataSendToMeAndOthers() {} };
    const bot = {
        session, effects: {}, automation: new Automation(),
        state: { towards: false, setTowards(v) { this.towards = v; },
            fetchTowards() { return this.towards; }, inMotion() { return this.towards; }, fetchCasts: () => false },
        fetchId: () => id, fetchClassId: () => 1, fetchLevel: () => 24,
        fetchLocX: () => loc.locX, fetchLocY: () => loc.locY, fetchLocZ: () => loc.locZ,
        fetchHp: () => 100, fetchMaxHp: () => 100, fetchMp: () => 100, fetchMaxMp: () => 100,
        fetchIsOnline: () => true, isDead: () => false, isBlocked: () => false,
        fetchHead: () => 0, fetchCollectiveRunSpd: () => 140,
        setLocXYZ(point) { Object.assign(loc, point); },
        moveTo(command) { return MoveTo(session, bot, command); }
    };
    session.actor = bot;
    // Keep the entire route visible so the low-detail warp cannot mask a stall.
    World.user = { sessions: [{ accountId: 'route_observer', actor: {
        fetchIsOnline: () => true, fetchLocX: () => loc.locX, fetchLocY: () => loc.locY
    } }] };
    return { bot, session, loc };
}

async function advance(f, tick, arrived, seconds = 90) {
    for (let step = 0; step < seconds * 10; step++) {
        if (arrived()) return;
        if (step % 10 === 0) await tick();
        if (f.session.pendingPathRequest) await f.session.pendingPathRequest.promise;
        now += 100;
        for (const [id, timer] of [...timers]) {
            if (timer.at <= now && timers.delete(id)) timer.fn();
        }
    }
    assert(arrived(), `route stalled at ${JSON.stringify({ loc: f.loc, path: f.session.lastPathfinding })}`);
}

async function checkUnloadDetour(role, row, blocked = null) {
    const Trip = invoke('GameServer/PlayerAutopilot/UnloadTrip');
    const Cargo = invoke('GameServer/PlayerAutopilot/Cargo');
    const unload = Cargo.unload, worldNpcs = World.npc;
    const f = fixture(2003585, { locX: -74361, locY: 124028, locZ: -3936 });
    // Exercise the ordinary worker dispatch and movement timers from the reported field location.
    delete f.session.pathfindingWorkerPool;
    f.session.playerAutopilot = true;
    f.bot.backpack = { fetchItems: () => [] };
    const npc = { fetchId: () => 555, fetchSelfId: () => row.npcSelfId, fetchName: () => row.name,
        fetchLocX: () => row.locX, fetchLocY: () => row.locY, fetchLocZ: () => row.locZ, fetchHead: () => row.head,
        isDead: () => false };
    World.npc = { spawns: [npc] };
    const trip = { town: 'Gludin', stops: [role], failedLoads: {}, unreachableNpcs: new Set(), required: true };
    const run = { id: f.bot.fetchId(), session: f.session, trip, cargo: new Map() };
    const requests = [];
    const move = f.bot.moveTo;
    f.bot.moveTo = command => {
        if (command.autopilotWaypoint) {
            requests.push(command);
            // An impassable entry and all side approaches fail without moving the body.
            if (blocked === 'all' || (blocked === 'entry' && command.arrivalRadius === 0)) return;
        }
        return move(command);
    };
    let transferred = false;
    Cargo.unload = (current, station, validate) => {
        assert.equal(current, run);
        assert.equal(station, role);
        validate();
        transferred = true;
    };
    try {
        await advance(f, () => Trip.tick(run), () => trip.stops.length === 0, 900);
        assert(requests.length > 1, 'the direct route must fail and start the walking detour');
        assert(trip.joinAttempts <= 16);
        assert.equal(transferred, !blocked);
        if (blocked) {
            const expected = blocked === 'all' ? 6 : 16;
            assert.equal(requests.length, expected, 'failed approaches must stop at the appropriate limit');
            assert.match(trip.problem, /unreachable/);
        } else {
            assert(requests.some(command => command.arrivalRadius === 64), 'walked a short approach');
            assert(requests.length > trip.joinAttempts, 'followed the stored route after joining it');
            assert.equal(f.session.lastPathfinding.lowLodWarp, false);
        }
        console.log(`Gludin ${row.name}: ${trip.joinAttempts} entry attempts, ${requests.length} waypoint requests, transferred=${transferred}`);
    } finally {
        f.bot.automation.abortAll(f.bot);
        Cargo.unload = unload;
        World.npc = worldNpcs;
    }
}

async function run() {
    try {
        Date.now = () => now;
        global.setTimeout = (fn, ms) => { const id = ++serial; timers.set(id, { fn, at: now + ms }); return id; };
        global.clearTimeout = global.clearInterval = id => timers.delete(id);
        const center = Towns.getTown({ locX: -12736, locY: 122816, locZ: -3114 }).center;
        const street = { locX: -13976, locY: 123512, locZ: -3112 };

        // Cover every identity-based departure offset, including Marksman's
        // original point (-12736,122976), whose only map floor is at -2928.
        assert(Math.abs(Geodata.getHeight(-12736, 122976, -3114) - street.locZ) > 64);
        for (let index = 0; index < 16; index++) {
            const f = fixture(2003056 + index, street);
            assert(Hunting.leaveShop(f.session, f.bot));
            const destination = f.session.lastPathfinding.requestedTo;
            assert(Math.abs(destination.locZ - street.locZ) <= 64,
                'the exit target must remain on the public square floor');
            assert(Corridor.visible(center, destination) && Corridor.visible(destination, center),
                'an identity offset must stay connected to the public square');
            await advance(f, () => Hunting.leaveShop(f.session, f.bot),
                () => Corridor.distance(f.loc, center) <= 900);
            assert.equal(Hunting.leaveShop(f.session, f.bot), false,
                'clearing the shop must release normal hunting decisions');
            assert.equal(f.session.lastPathfinding.lowLodWarp, false);
            f.bot.automation.abortAll(f.bot);
        }

        // The observed f1STm4st3R journey must continue after its first
        // intermediate waypoint rather than mistaking the old goal for motion.
        const shopper = fixture(2003119, center);
        const seller = { locX: -14590, locY: 123360, locZ: -3112, town: 'Gludio' };
        const walkToSeller = () => Recovery.move(shopper.session, shopper.bot, seller, 'shopping',
            { targetActor: null, arrivalRadius: 240 });
        walkToSeller();
        await advance(shopper, walkToSeller, () => Corridor.distance(shopper.loc, seller) <= 240);
        shopper.bot.automation.abortAll(shopper.bot);
        await advance(shopper, () => Hunting.leaveShop(shopper.session, shopper.bot),
            () => Corridor.distance(shopper.loc, center) <= 900);
        shopper.bot.automation.abortAll(shopper.bot);

        // An optional exit must never block the actual farming trip forever,
        // including repeated route failures.
        const f = fixture(2003060, street);
        let moves = 0;
        f.bot.moveTo = command => { moves++; f.session.lastPathfinding = {
            requestedTo: command.to, routeUsable: false, error: undefined, at: now
        }; };
        let released = false;
        for (let attempt = 0; attempt < 15; attempt++) {
            if (!Hunting.leaveShop(f.session, f.bot)) { released = true; break; }
            now += 6000;
        }
        assert(released, 'failed optional shop exit must yield to farm/gatekeeper selection');
        const walked = moves;
        now += 120000;
        assert.equal(Hunting.leaveShop(f.session, f.bot), false,
            'the ended departure keeps farming decisions available, no retry');
        assert.equal(moves, walked, 'nor walks for the exit again');
        console.log(`Gludio shop, merchant and departure recovery checks passed: 16 exit variants, ${searches} searches`);
        invoke('GameServer/DataCache').init({ validate: false });
        const catalog = invoke('GameServer/Bot/Economy/TownServiceCatalog');
        const asha = catalog.rowsForTown('Gludin', catalog.ROLES.GENERIC_MERCHANT).find(row => row.name === 'Asha');
        const raut = catalog.rowsForTown('Gludin', catalog.ROLES.WAREHOUSE).find(row => row.name === 'Raut');
        await checkUnloadDetour('merchant', asha);
        await checkUnloadDetour('warehouse', raut);
        await checkUnloadDetour('merchant', asha, 'all');
        await checkUnloadDetour('warehouse', raut, 'entry');
    } finally {
        Date.now = original.now;
        global.setTimeout = original.setTimeout;
        global.clearTimeout = original.clearTimeout;
        global.clearInterval = original.clearInterval;
        World.user = original.users;
        await invoke('GameServer/Geodata/PathfindingWorkerPool').shutdown();
    }
}
run().catch(error => { console.error(error); process.exitCode = 1; });
