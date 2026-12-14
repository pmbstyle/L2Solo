process.env.BOT_DEVELOPER_DIAGNOSTICS = 'true'; // This fixture inspects optional developer metrics.
const assert = require('assert');
const path = require('path');
const { Worker } = require('worker_threads');
require('../src/Global');
const { TownNavigation, POINT_LIMIT, CACHE_LIMIT } = invoke('GameServer/Bot/AI/TownNavigation');
const Corridor = invoke('GameServer/Geodata/TownPathCorridor');
const Geodata = invoke('GameServer/Geodata/GeodataEngine');

async function run() {
    invoke('GameServer/Geodata/VirtualObstacles/index').init();
    assert(Geodata.loadRegion(22, 22), 'town navigation requires real Giran geodata');
    const request = { town: 'Giran', startX: 83128, startY: 150280, startZ: -3512,
        endX: 83384, endY: 149256, endZ: -3400, maxNodes: 30000, goalRadius: 96, goalZTolerance: 64 };
    const base = Geodata.findPath(request.startX, request.startY, request.startZ,
        request.endX, request.endY, request.endZ, request.maxNodes, { debug: false, goalRadius: 96, goalZTolerance: 64 });
    const corridor = Corridor.build(base);
    assert(new Set(corridor.lanes.map((p) => JSON.stringify(p))).size >= 6,
        'the observed Giran train route must have several actual trajectories, not merely different final targets');
    for (const lane of corridor.lanes) for (let i = 1; i < lane.length; i++) {
        assert(Corridor.visible(lane[i - 1], lane[i]), 'every generated segment must remain on reachable geodata layers');
    }
    let requests = 0;
    const nav = new TownNavigation({ request: () => { requests++; return Promise.resolve(corridor); }, cancel() {} });
    const paths = await Promise.all(Array.from({ length: 250 }, (_, i) => nav.request(request, { key: `bot:${2002900 + i}`, priority: 50 })));
    assert.strictEqual(requests, 1, '250 concurrent town requests must share one expensive path calculation');
    assert(paths.every((p) => p?.length > 1));
    assert(new Set(paths.map((p) => JSON.stringify(p))).size >= 6);
    paths[0][1].locX = 0;
    assert(paths.slice(1).every((p) => p[1].locX !== 0), 'each executor must own its mutable path');
    assert((await nav.request(request, { key: 'bot:2002900', priority: 50 }))[1].locX !== 0,
        'movement must not mutate shared cached geometry');
    assert.strictEqual(requests, 1);
    assert.strictEqual(nav.stats().consumers, 0);

    let resolvePending, cancellations = 0;
    const pendingNav = new TownNavigation({
        request: () => new Promise((resolve) => { resolvePending = resolve; }),
        cancel() { cancellations++; }
    });
    const first = pendingNav.request(request, { key: 'bot:1' }).catch((e) => e.code);
    const second = pendingNav.request(request, { key: 'bot:2' });
    pendingNav.cancel('bot:1');
    assert.strictEqual(await first, 'STALE_PATH');
    assert.strictEqual(cancellations, 0, 'one cancelled passenger must not cancel everyone sharing its corridor');
    resolvePending(corridor);
    assert((await second).length > 1);
    const cached = pendingNav.request(request, { key: 'bot:2' }).catch((e) => e.code);
    pendingNav.cancel('bot:2');
    assert.strictEqual(await cached, 'STALE_PATH', 'cached deliveries must also respect cancellation');
    const orphan = pendingNav.request({ ...request, endY: request.endY + 512 }, { key: 'bot:3' }).catch((e) => e.code);
    pendingNav.cancel('bot:3');
    assert.strictEqual(await orphan, 'STALE_PATH');
    assert.strictEqual(cancellations, 1, 'no remaining passengers must cancel the worker search');
    resolvePending(null);

    const revisionNav = new TownNavigation({
        request: () => new Promise((resolve) => { resolvePending = resolve; }), cancel() {}
    });
    const oldGeometry = revisionNav.request(request, { key: 'bot:revision' }).catch((e) => e.code);
    Geodata.navigationRevision = Number(Geodata.navigationRevision || 0) + 1;
    resolvePending(corridor);
    assert.strictEqual(await oldGeometry, 'STALE_PATH', 'geometry reload must reject paths already in flight');
    assert.strictEqual(revisionNav.stats().pending, 0);
    assert.strictEqual(revisionNav.stats().consumers, 0);

    await nav.request(request, { key: 'bot:revision-cache' });
    const oldCachedGeometry = nav.request(request, { key: 'bot:revision-cache' }).catch((e) => e.code);
    Geodata.navigationRevision++;
    assert.strictEqual(await oldCachedGeometry, 'STALE_PATH', 'queued cache deliveries must also reject old geometry');

    const originalVisible = Corridor.visible;
    try {
        Corridor.visible = () => true;
        let calls = 0;
        const layerNav = new TownNavigation({ request(r) {
            calls++;
            return Promise.resolve({ path: [
                { locX: r.startX, locY: r.startY, locZ: r.startZ },
                { locX: r.endX, locY: r.endY, locZ: r.endZ }
            ], lanes: [] });
        }, cancel() {} });
        await layerNav.request(request, { key: 'bot:1' });
        await layerNav.request({ ...request, startZ: request.startZ + 128, endZ: request.endZ + 128 }, { key: 'bot:2' });
        assert.strictEqual(calls, 2, 'different floors must not share cached routes');
        Geodata.navigationRevision = Number(Geodata.navigationRevision || 0) + 1;
        await layerNav.request(request, { key: 'bot:3' });
        assert.strictEqual(calls, 3, 'geometry revisions must invalidate old cache keys');

        const blockedNav = new TownNavigation({ request(r) {
            return Promise.resolve(r.startX === request.startX ? null : { path: [
                { locX: r.startX, locY: r.startY, locZ: r.startZ },
                { locX: r.endX, locY: r.endY, locZ: r.endZ }
            ], lanes: [] });
        }, cancel() {} });
        const blocked = blockedNav.request(request, { key: 'bot:10' });
        const adjacent = blockedNav.request({ ...request, startX: request.startX + 1 }, { key: 'bot:11' });
        assert.strictEqual(await blocked, null);
        assert((await adjacent)?.length, 'a failed point must not poison a different start in the same tile');
    } finally { Corridor.visible = originalVisible; }

    for (let i = 0; i < 1000; i++) nav.store(`memory:${i}`, corridor);
    assert(nav.stats().points <= POINT_LIMIT && nav.stats().entries <= CACHE_LIMIT, 'shared caches must remain bounded');

    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('assert');
            const path = require('path');
            const { parentPort, workerData } = require('worker_threads');
            const root = workerData.root;
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();
            const TownGateCatalog = require(path.join(root, 'src/GameServer/Bot/AI/TownGateCatalog'));
            const ColdSafety = require(path.join(root, 'src/GameServer/Bot/Population/ColdSafetyTransport'));
            const PersonaTypes = require(path.join(root, 'src/GameServer/Bot/AI/BotPersonaTypes'));
            const PartyAddr = require(path.join(root, 'src/GameServer/Bot/AI/PartyAddressResolver'));
            const PartyDlgState = require(path.join(root, 'src/GameServer/Bot/AI/PartyDialogueState'));
            const SpotContest = require(path.join(root, 'src/GameServer/Bot/Population/SpotContest'));
            const SpotOcc = require(path.join(root, 'src/GameServer/Bot/Population/SpotOccupancyIndex'));
            const HuntingGround = require(path.join(root, 'src/GameServer/Bot/AI/BotHuntingGroundPolicy'));
            const GearMarks = require(path.join(root, 'src/GameServer/Bot/AI/GearMarks'));

            // Positive and negative controls across all 6 l2-bot-travel-core submodules inside a clean worker thread.
            assert.ok(TownGateCatalog.gatesFor('Giran').length > 0);
            assert.deepEqual(TownGateCatalog.gatesFor('Nowhere'), []);
            assert.equal(addon.botTravelRoutesRoute('dion_town', 'giran_town').fee, 8100);
            assert.equal(addon.botTravelRoutesRoute('dion_town', 'floran_village'), null);
            assert.equal(addon.botColdTripRunMs(0, 0, 1000, 0) > 0, true);
            assert.equal(addon.botColdTripRunMs(0, 0, 0, 0), 0);
            assert.equal(ColdSafety.name, 'ColdSafetyTransport');
            assert.equal(addon.botColdSafetyValidateConfig(true, 'epoch-1', 5000), null);
            assert.equal(typeof addon.botColdSafetyValidateConfig(false, '', 5000), 'string');
            assert.ok(PersonaTypes.TYPE_IDS.length > 0);
            assert.equal(PersonaTypes.hash('headless-char-1', 'salt'), addon.botPersonaHash('headless-char-1', 'salt'));
            assert.equal(PartyAddr.editDistanceAtMostOne('tank', 'tanks'), true);
            assert.equal(PartyAddr.editDistanceAtMostOne('tank', 'healer'), false);
            assert.equal(PartyAddr.resolve('Luna heal', [{ id: 1, name: 'Luna' }]).status, 'matched');
            assert.equal(PartyAddr.resolve('Unknown heal', [{ id: 1, name: 'Luna' }]).status, 'none');
            const dlgSession = {};
            assert.equal(PartyDlgState.ensure(dlgSession).recentTurns.length, 0);
            assert.equal(SpotContest.grievance({ victim: 1, by: 2, step: 3, at: 1000 }).targetId, 2);
            assert.equal(SpotContest.targetPressure({ npcEntries: [] }, 20001, 2, 0, () => 4).pressure, 0);
            assert.equal(HuntingGround.isDangerousSoloGround({ tags: ['catacomb'] }), true);
            assert.equal(HuntingGround.isDangerousSoloGround({ tags: ['field'], name: 'Talking Island' }), false);
            assert.equal(GearMarks.marked({}, 101), false);
            // Regression: SpotOccupancyIndex preserves exact JS insertion order across member updates and removals.
            const occ = new SpotOcc.SpotOccupancyIndex();
            occ.update({ characterId: 101, activity: 'hunting', spotId: 'room' });
            occ.update({ characterId: 102, activity: 'hunting', spotId: 'room' });
            occ.update({ characterId: 103, activity: 'hunting', spotId: 'room' });
            assert.deepEqual([...occ.members('room', 'physical')].map(([k]) => k), ['101', '102', '103']);
            occ.remove('102');
            occ.update({ characterId: 104, activity: 'hunting', spotId: 'room' });
            assert.deepEqual([...occ.members('room', 'physical')].map(([k]) => k), ['101', '103', '104']);

            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe bot-travel modules must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`BotTravel worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log('Shared town corridor, diversity, cancellation, layer and memory checks passed');
}
run().catch((error) => { console.error(error); process.exitCode = 1; });
