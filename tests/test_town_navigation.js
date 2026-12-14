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
            global.invoke = (m) => require(path.join(root, 'src', m));

            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();
            const TownWays = require(path.join(root, 'src/GameServer/Bot/Travel/TownWays'));
            const TravelRoutes = require(path.join(root, 'src/GameServer/Bot/Travel/TravelRoutes'));
            const TownGateCatalog = require(path.join(root, 'src/GameServer/Bot/AI/TownGateCatalog'));
            const ColdTrip = require(path.join(root, 'src/GameServer/Bot/Population/ColdTrip'));
            const ColdSafetyTransport = require(path.join(root, 'src/GameServer/Bot/Population/ColdSafetyTransport'));
            const ColdClock = require(path.join(root, 'src/GameServer/Bot/Population/ColdClock'));
            const BotPersonaTypes = require(path.join(root, 'src/GameServer/Bot/AI/BotPersonaTypes'));
            const PartyAddressResolver = require(path.join(root, 'src/GameServer/Bot/AI/PartyAddressResolver'));
            const PartyDialogueState = require(path.join(root, 'src/GameServer/Bot/AI/PartyDialogueState'));
            const SpotContest = require(path.join(root, 'src/GameServer/Bot/Population/SpotContest'));
            const ColdPartyConflict = require(path.join(root, 'src/GameServer/Bot/Population/ColdPartyConflict'));
            const ColdCompetitionActions = require(path.join(root, 'src/GameServer/Bot/Population/ColdCompetitionActions'));
            const EnemyMet = require(path.join(root, 'src/GameServer/Bot/Population/EnemyMet'));
            const SpotOccupancyIndex = require(path.join(root, 'src/GameServer/Bot/Population/SpotOccupancyIndex'));
            const SpotIndex = require(path.join(root, 'src/GameServer/Bot/AI/SpotIndex'));
            const BotHuntingGroundPolicy = require(path.join(root, 'src/GameServer/Bot/AI/BotHuntingGroundPolicy'));
            const GearMarks = require(path.join(root, 'src/GameServer/Bot/AI/GearMarks'));
            const Config = require(path.join(root, 'src/GameServer/Bot/Population/PopulationConfig'));
            const TendencyRoll = require(path.join(root, 'src/GameServer/Bot/AI/TendencyRoll'));

            (async () => {
                // Positive and negative controls across all worker-safe bot-travel modules inside a clean worker thread.
                assert.equal(TownWays.ARRIVAL > 0, true);
                assert.ok(Object.keys(TravelRoutes.GATEKEEPER_TOWNS).length > 0);
                assert.ok(TownGateCatalog.gatesFor('Giran').length > 0);
                assert.deepEqual(TownGateCatalog.gatesFor('Nowhere'), []);
                assert.equal(addon.botTravelRoutesRoute('dion_town', 'giran_town').fee, 8100);
                assert.equal(addon.botTravelRoutesRoute('dion_town', 'floran_village'), null);
                assert.equal(addon.botColdTripRunMs(0, 0, 1000, 0) > 0, true);
                assert.equal(addon.botColdTripRunMs(0, 0, 0, 0), 0);
                assert.equal(ColdSafetyTransport.name, 'ColdSafetyTransport');
                assert.equal(addon.botColdSafetyValidateConfig(true, 'epoch-1', 5000), null);
                assert.equal(typeof addon.botColdSafetyValidateConfig(false, '', 5000), 'string');
                assert.equal(typeof ColdCompetitionActions.ColdCompetitionActions, 'function');
                assert.ok(BotPersonaTypes.TYPE_IDS.length > 0);
                assert.equal(BotPersonaTypes.hash('headless-char-1', 'salt'), addon.botPersonaHash('headless-char-1', 'salt'));
                assert.equal(PartyAddressResolver.editDistanceAtMostOne('tank', 'tanks'), true);
                assert.equal(PartyAddressResolver.editDistanceAtMostOne('tank', 'healer'), false);
                assert.equal(PartyAddressResolver.resolve('Luna heal', [{ id: 1, name: 'Luna' }]).status, 'matched');
                assert.equal(PartyAddressResolver.resolve('Unknown heal', [{ id: 1, name: 'Luna' }]).status, 'none');
                assert.equal(PartyDialogueState.ensure({}).recentTurns.length, 0);
                assert.equal(SpotContest.grievance({ victim: 1, by: 2, step: 3, at: 1000 }).targetId, 2);
                assert.equal(SpotContest.targetPressure({ npcEntries: [] }, 20001, 2, 0, () => 4).pressure, 0);
                assert.equal(BotHuntingGroundPolicy.isDangerousSoloGround({ tags: ['catacomb'] }), true);
                assert.equal(BotHuntingGroundPolicy.isDangerousSoloGround({ tags: ['field'], name: 'Talking Island' }), false);
                assert.equal(GearMarks.marked({}, 101), false);

                // Phase-2 multi-displacement SpotContest event.pressure tracks remaining demand while res.pressure keeps initial pressure.
                const origRoll = TendencyRoll.roll;
                const origAgg = Config.pvpAggression;
                const origKnow = Config.knowledgeErrorsEnabled;
                try {
                    Config.knowledgeErrorsEnabled = false;
                    const mkContestUnit = (key, id, hunters, level, role) => ({
                        key, id, name: key, size: 1, level, hunters, npcId: 20001, hot: false,
                        state: { characterId: id, role, stats: { karma: 0 }, simulation: { revision: 1 } },
                        members: [{ characterId: id, level, activity: 'hunting', spotId: 's1', vitals: { hp: 1000, maxHp: 1000 } }]
                    });
                    const contestSpot = { id: 's1', npcEntries: [{ selfId: 20001, count: 1 }] };
                    const arriving = mkContestUnit('arr', 1, 2, 40, 'arr');
                    const p1 = mkContestUnit('p1', 2, 1, 10, 'retreat');
                    const p2 = mkContestUnit('p2', 3, 1, 25, 'fight');
                    const contestMemory = { assess: () => ({ ready: true, disposition: 'neutral', personal: { affinity: -30, trust: -30, hostility: 40, fear: 0 } }) };
                    const contestPersona = (s) => (s.role === 'retreat'
                        ? { traits: { caution: 1, assertiveness: 0, ambition: 0, resilience: 0, empathy: 1, sociability: 0, commitment: 0 } }
                        : { traits: { caution: 0, assertiveness: 1, ambition: 1, resilience: 1, empathy: 0, sociability: 0, commitment: 1 } });
                    const ownSide = (members) => ({ look: { weapon: members[0].level >= 40 ? 4 : 1, glow: 0, body: 1 }, people: 1, strength: members[0].level });
                    TendencyRoll.roll = (kind, key, i) => (kind === 'spot_contest_decision' && String(key).endsWith(':p2') && i === 0 ? 0.99 : 0.01);
                    Config.pvpAggression = '   ';
                    const contestRes = SpotContest.contest({
                        spot: contestSpot, npcId: 20001, arriving, standing: [p1, p2], at: 1000, step: 1,
                        memory: contestMemory, personaFor: contestPersona, ownSide, capacityForSpot: () => 2, pvp: true
                    });
                    assert.equal(contestRes.action, 'stay');
                    assert.equal(contestRes.reason, 'pvp');
                    assert.deepEqual(contestRes.displaced, [2]);
                    assert.equal(contestRes.pressure, 2);
                    assert.equal(contestRes.event.pressure, 1.5);

                    // Blank/whitespace pvpAggression normalizes to 0.5 rather than zeroing out escalation.
                    Config.pvpAggression = 0;
                    const zeroAggRes = SpotContest.contest({
                        spot: contestSpot, npcId: 20001, arriving, standing: [p1, p2], at: 1000, step: 1,
                        memory: contestMemory, personaFor: contestPersona, ownSide, capacityForSpot: () => 2, pvp: true
                    });
                    assert.notEqual(zeroAggRes.reason, 'pvp');
                } finally {
                    TendencyRoll.roll = origRoll;
                    Config.pvpAggression = origAgg;
                    Config.knowledgeErrorsEnabled = origKnow;
                }

                // SpotIndex preserves undefined cell when floor omits cell and never matches magic sentinels.
                const floorWithCell = { id: '7_18', floor: { cell: '7_18', low: -1000, high: 0 } };
                assert.equal(SpotIndex.piecesOf(floorWithCell)[0].cell, '7_18');
                assert.equal(SpotIndex.covers(floorWithCell, '7_18', -500), true);
                const floorWithoutCell = { id: '7_18', floor: { low: -1000, high: 0 } };
                assert.strictEqual(SpotIndex.piecesOf(floorWithoutCell)[0].cell, undefined);
                assert.equal(SpotIndex.covers(floorWithoutCell, '\\0__none__', -500), false);
                assert.strictEqual(SpotIndex.spotAt([floorWithoutCell], '\\0__none__', -500), null);

                // EnemyMet.meet detects mutual clan wars via clanWars.between even when hasMutual is absent.
                const mkMetBot = (id, clanId) => ({
                    characterId: id, name: 'headless-char-' + id, phase: 'cold', activity: 'hunting',
                    vitals: { hp: 1000, maxHp: 1000 }, spotId: 's1', stats: { clanId, karma: 0 }, simulation: { revision: 1 }
                });
                const warMemory = (mutual) => ({
                    clanWars: { between: () => ({ mutual }) },
                    views: new Map(),
                    assess: () => ({ ready: true, affiliation: 'stranger', war: { mutual }, personal: { affinity: 0, trust: 0, hostility: 0, fear: 0 } })
                });
                const origWarRoll = TendencyRoll.roll;
                try {
                    TendencyRoll.roll = () => 0;
                    const warMeet = EnemyMet.meet({
                        arriving: [mkMetBot(1, 10)], standing: [mkMetBot(2, 20)], spotId: 's1', at: 1000, step: 1,
                        memory: warMemory(true), personaFor: () => ({ traits: {} })
                    });
                    assert.equal(warMeet?.meeting?.reason, 'clan_war');
                    assert.strictEqual(EnemyMet.meet({
                        arriving: [mkMetBot(1, 10)], standing: [mkMetBot(2, 20)], spotId: 's1', at: 1000, step: 1,
                        memory: warMemory(false), personaFor: () => ({ traits: {} })
                    }), null);
                } finally {
                    TendencyRoll.roll = origWarRoll;
                }

                // PartyDialogueState.snapshot preserves negative version, null activeSince, and null turn role.
                const dlgSnap = PartyDialogueState.snapshot({
                    partyDialogueState: {
                        version: -1, activeBotId: 1, activeSince: null, inFlightBotId: null, inFlightSince: null,
                        lastExplicitBotId: null, lastExplicitAt: null, lastDeliveredBotId: null, lastDeliveredAt: null,
                        lastDeliveredTurnId: 't1', spokespersonId: null, routerInFlightAt: null,
                        recentTurns: [{ role: null, botId: 1, text: 'hello', channel: 'party_chat', at: 100 }]
                    }
                });
                assert.equal(dlgSnap.version, -1);
                assert.strictEqual(dlgSnap.activeSince, null);
                assert.strictEqual(dlgSnap.recentTurns[0].role, null);
                assert.strictEqual(PartyDialogueState.snapshot({}), null);

                // ColdClock.end handles undefined bound by returning NaN without throwing.
                assert.equal(ColdClock.end({ at: 1000 }, 1500), 1500);
                assert.ok(Number.isNaN(ColdClock.end({ at: 1000 }, undefined)));

                // ColdPartyConflict accepts numeric-string traits without throwing.
                const relMem = (ready) => ({ assess: () => ({ ready, affiliation: 'own', personal: { affinity: 10, trust: 10, hostility: 0 } }) });
                const strState = { characterId: 1, canParticipate: true, traits: { sociability: '0.5', commitment: '0.5', caution: '0.5', ambition: '0.5', assertiveness: '0.5', empathy: '0.5', resilience: '0.5' } };
                const roleRes = ColdPartyConflict.reaction(strState, { characterId: 2 }, { characterId: 3 }, relMem(true), (s) => ({ traits: s.traits }), () => 0.5, 1000);
                assert.ok(['deescalate', 'support', 'stand_aside'].includes(roleRes));
                assert.equal(ColdPartyConflict.reaction(strState, { characterId: 2 }, { characterId: 3 }, relMem(false), (s) => ({ traits: s.traits }), () => 0.5, 1000), 'stand_aside');

                // ColdTrip.positionAt before run.startAt returns state.loc even when run.from/run.to are missing.
                const tripLoc = { locX: 83000, locY: 148000, locZ: -3400 };
                const destLoc = { locX: 84000, locY: 149000, locZ: -3400 };
                assert.deepEqual(ColdTrip.positionAt({ loc: tripLoc, stats: { travel: { arrivalAt: 5000, run: { startAt: 2000, endAt: 5000 } } } }, 1500), tripLoc);
                assert.deepEqual(ColdTrip.positionAt({ loc: tripLoc, stats: { travel: { to: destLoc, arrivalAt: 5000 } } }, 5000), destLoc);
                assert.deepEqual(ColdTrip.positionAt({ loc: tripLoc, stats: { travel: { to: destLoc, arrivalAt: 5000, run: { from: tripLoc, to: destLoc, startAt: 2000, endAt: 5000 } } } }, 3500), { locX: 83500, locY: 148500, locZ: -3400 });

                // ColdSafetyTransport accepts 81-char Cyrillic epochs and prioritizes invalid_clock/timeout before invalid_ack.
                const cyrillicEpoch = 'э'.repeat(81);
                const dummyWorker = { on() {}, off() {} };
                assert.throws(() => new ColdSafetyTransport({
                    worker: dummyWorker, epoch: 'э'.repeat(161), post: () => true, isCurrent: () => true, onTotals: () => {}, now: () => 1000, timeoutMs: 5000
                }), /invalid_safety_epoch/);
                for (const [badTs, expectedReason] of [[NaN, 'invalid_clock'], [7000, 'timeout']]) {
                    let clockCalls = 0;
                    let capturedMsgId = null;
                    let listener = null;
                    const mockWorker = { on(ev, fn) { if (ev === 'message') listener = fn; }, off() {}, removeListener() {} };
                    const transport = new ColdSafetyTransport({
                        worker: mockWorker, epoch: cyrillicEpoch,
                        post: (_t, _p, msgId) => { capturedMsgId = msgId; return true; },
                        isCurrent: () => true, onTotals: () => {},
                        now: () => (clockCalls++ === 0 ? 1000 : badTs), timeoutMs: 5000
                    });
                    const reqPromise = transport.request('presence', [{
                        characterId: 1, phase: 'cold', activity: 'hunting', simulationRevision: 1,
                        activityStartedAt: 0, nextResolveAt: 0, lastResolvedAt: 0, lastHotAt: 0, updatedAt: 0
                    }]);
                    listener({ type: 'worker_presence_ack', protocolVersion: 1, workerEpoch: cyrillicEpoch, msgId: capturedMsgId, payload: { msgId: capturedMsgId, results: 'bad' } });
                    const ackRes = await reqPromise;
                    assert.equal(ackRes.ok, false);
                    assert.equal(ackRes.reason, expectedReason);
                    transport.dispose();
                }

                // SpotOccupancyIndex preserves insertion order and enforces strict string excludeKey matching.
                const occ = new SpotOccupancyIndex.SpotOccupancyIndex();
                occ.update({ characterId: 101, activity: 'hunting', spotId: 'room' });
                occ.update({ characterId: 102, activity: 'hunting', spotId: 'room' });
                occ.update({ characterId: 103, activity: 'hunting', spotId: 'room' });
                assert.deepEqual([...occ.members('room', 'physical')].map(([k]) => k), ['101', '102', '103']);
                assert.equal(occ.physicalCount('room', { excludeKey: 101 }), 3);
                assert.equal(occ.physicalCount('room', { excludeKey: '101' }), 2);
                assert.equal(occ.physicalSize('room', 101), 3);
                assert.equal(occ.physicalSize('room', '101'), 2);
                occ.remove('102');
                occ.update({ characterId: 104, activity: 'hunting', spotId: 'room' });
                assert.deepEqual([...occ.members('room', 'physical')].map(([k]) => k), ['101', '103', '104']);

                // GearMarks rejects town: null instead of coercing it into a "null" town quote.
                assert.strictEqual(GearMarks.quoteOf({ town: null, price: 100 }), null);
                assert.strictEqual(GearMarks.withMark({}, 1, null, { town: null, price: 100 }), undefined);
                assert.deepEqual(GearMarks.quotes({ gearMarks: [{ key: 1, town: null, price: 100 }] }), []);
                assert.deepEqual(GearMarks.quotes(GearMarks.withMark({}, 1, null, GearMarks.quoteOf({ town: 'Giran', price: 100 }))), [[1, 'Giran', 100]]);

                // BotPersonaTypes.chooseType returns undefined when no candidate matches.
                assert.equal(typeof BotPersonaTypes.chooseType(0, 'seed-1', {}, 1), 'string');
                assert.strictEqual(BotPersonaTypes.chooseType(0, 'seed-1', {}, 1, { drive: 'nonexistent_drive' }), undefined);

                const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
                assert.deepEqual(forbidden, [], 'worker-safe bot-travel modules must load zero forbidden modules');
                parentPort.postMessage({ ok: true });
            })().catch((err) => {
                process.nextTick(() => { throw err; });
            });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`BotTravel worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log('Shared town corridor, diversity, cancellation, layer and memory checks passed');
}
run().catch((error) => { console.error(error); process.exitCode = 1; });
