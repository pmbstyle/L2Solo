const assert = require('assert');
const fs = require('fs');
const path = require('path');
const root = path.resolve(__dirname, '..');
const directory = path.join(require('node:os').tmpdir(), `l2solo-hot-authority-${require('node:crypto').randomUUID()}`);
fs.mkdirSync(directory);
const config = path.join(directory, 'fixture.ini');
const source = fs.readFileSync(path.join(root, 'config/default.ini'), 'utf8');
const sections = source.indexOf('[AuthServer]');
assert(sections > 0);
fs.writeFileSync(config, `[Database]\npath = ${path.join(directory, 'world.sqlite')}\n`
    + `historyPath = ${path.join(directory, 'history.sqlite')}\n\n${source.slice(sections)}`);
process.env.L2NODE_CONFIG_FILE = config;
delete process.env.L2NODE_SHARED_CONFIG_FILE;
require(path.join(root, 'src/Global'));
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const World = invoke('GameServer/World/World');
const ActorModel = invoke('GameServer/Model/Actor');
const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
const BotMarket = invoke('GameServer/Bot/Economy/BotAfkMarketService');
const WriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
let releaseFlush;
let releaseLocation;
let transition;
let review;
const originalLocation = Database.updateCharacterLocation;
const clone = value => JSON.parse(JSON.stringify(value));
async function run() {
    assert.strictEqual(options.default.Database.path, path.join(directory, 'world.sqlite'));
    assert.strictEqual(options.default.Database.historyPath, path.join(directory, 'history.sqlite'));
    assert(path.isAbsolute(options.default.Database.path) && path.isAbsolute(options.default.Database.historyPath));
    console.log('Isolated native paths:', options.default.Database.path, options.default.Database.historyPath);
    Database.init();
    DataCache.init();
    World.user = { sessions: [], revision: 0 };
    await LifeState.init();
    await Database.createAccount('bot_hot_durable_control', 'pw');
    const id = Number((await Database.createCharacter('bot_hot_durable_control', {
        name: 'HotDurableControl', race: 0, classId: 0, sex: 0, face: 0, hair: 0, hairColor: 0,
        maxHp: 100, maxMp: 100, locX: 83000, locY: 148000, locZ: -3400 })).insertId);
    await Database.setItem(id, { selfId: 57, name: 'Adena', amount: 1000, equipped: false, enchant: 0, slot: 0 });
    await Database.setItem(id, { selfId: 1864, name: 'Stem', amount: 20, equipped: false, enchant: 0, slot: 0 });
    const rows = await Database.fetchItems(id);
    const now = Date.now();
    assert(await LifeState.upsertState({ characterId: id, accountName: 'bot_hot_durable_control', name: 'HotDurableControl',
        phase: 'hot', activity: 'hunting', level: 40, exp: 0, sp: 0, adena: 1000,
        inventory: LifeState.inventorySummaryFromItems(rows), currentRegion: 'Giran',
        loc: { locX: 83000, locY: 148000, locZ: -3400 }, vitals: { hp: 85, maxHp: 100, mp: 70, maxMp: 100 },
        timing: { lastResolvedAt: now, nextResolveAt: null }, stats: { generatedCold: true, classId: 0 } }, 'hot_durable_seed'));
    const source = rows.find(row => Number(row.selfId) === 1864);
    const pricing = { price: 100, seenCounter: 0, seenItem: 0, rival: 90, worth: 0, seenFills: 0 };
    const shop = (await Database.createAfkTradeShop(id, { kind: 'sell_ad', storeType: AfkTrade.SELL, town: 'Giran',
        lines: [{ objectId: source.id, selfId: 1864, name: 'Stem', count: 5, price: 100, stackable: true, pricing }] })).shop;
    AfkTrade.refreshRecord(shop);
    const actor = new ActorModel({ id, isOnline: true, locX: 83000, locY: 148000, locZ: -3400 });
    const session = { actor, accountId: 'bot_hot_durable_control', fetchAccountId() { return this.accountId; } };
    actor.session = session;
    World.insertUser(session);
    const expected = clone(LifeState.cachedState(id).simulation);
    const cacheOnly = () => {
        const row = LifeState.cachedState(id);
        return session.actor === actor && actor.fetchIsOnline() && row.phase === 'hot'
            && JSON.stringify(row.simulation) === JSON.stringify(expected);
    };
    assert(cacheOnly(), 'prototype actual cache/current actor hot guard initially accepts');

    const hotAuthority = { revision: Number(expected.revision || 0) };
    const proposal = (cursor) => {
        const current = AfkTrade.ownerRecords(id).find(record => Number(record.id) === Number(shop.id));
        const line = current.lines[0];
        return { reprices: [], withdrawals: [], updates: [{ recordId: current.id, lineId: line.id,
            expectedRevision: current.revision, previousPricing: clone(line.pricing),
            pricing: { ...clone(line.pricing), seenCounter: cursor, seenItem: cursor } }] };
    };
    assert.deepStrictEqual(await BotMarket.applyReview(id, proposal(1), { hotAuthority, canCommitReview: cacheOnly }),
        { changed: 0, updated: 1 }, 'same native hot authority accepts a metadata-only observation');
    await assert.rejects(BotMarket.applyReview(id, proposal(2), { hotAuthority: { revision: hotAuthority.revision + 1 },
        canCommitReview: cacheOnly }), /stale_market_review/, 'a moved durable hot revision refuses before writing');

    // Regression: acceptNewerLifecycleRow advances hot revision/updatedAt without clobbering hot runtime fields,
    // while rejecting cross-phase (cold) or older hot rows.
    {
        const beforeHot = LifeState.cachedState(id);
        const beforeRev = Number(beforeHot.simulation.revision || 0);
        const beforeUpdated = Number(beforeHot.updatedAt || 0);
        assert.strictEqual(LifeState.acceptNewerLifecycleRow({ characterId: id, phase: 'cold',
            simulationRevision: beforeRev + 5, updatedAt: beforeUpdated + 5000 }), null,
        'cross-phase cold row must not overwrite a hot cached state');
        assert.strictEqual(LifeState.cachedState(id).phase, 'hot');
        assert.strictEqual(LifeState.cachedState(id).simulation.revision, beforeRev);

        const bumpedAt = beforeUpdated + 1500;
        await Database.execute(['UPDATE bot_life_state SET simulationRevision = simulationRevision + 1, updatedAt = ? WHERE characterId = ?',
            [bumpedAt, id]]);
        const [bumpedRow] = await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]);
        const synced = LifeState.acceptNewerLifecycleRow(bumpedRow);
        assert(synced && synced.phase === 'hot', 'newer hot row must sync in place');
        assert.strictEqual(synced.simulation.revision, beforeRev + 1);
        assert.strictEqual(synced.updatedAt, bumpedAt);
        assert.strictEqual(synced.activity, beforeHot.activity, 'hot runtime fields stay intact');
        assert.strictEqual(LifeState.acceptNewerLifecycleRow({ characterId: id, phase: 'hot',
            simulationRevision: beforeRev, updatedAt: bumpedAt + 5000 }), null,
        'older hot revision must be rejected');
        assert.strictEqual(LifeState.cachedState(id).simulation.revision, beforeRev + 1);
        hotAuthority.revision = synced.simulation.revision;
        expected.revision = synced.simulation.revision;
        assert.deepStrictEqual(await BotMarket.applyReview(id, proposal(2), { hotAuthority, canCommitReview: cacheOnly }),
            { changed: 0, updated: 1 }, 'hot review succeeds after acceptNewerLifecycleRow syncs revision');
    }

    // Regression: ColdSimulationCoordinator reloads hot revision on stale_market_review instead of spinning,
    // and bounds/backs off consecutive unrecoverable stale_market_review errors.
    {
        const Protocol = require('../src/GameServer/Bot/Population/ColdSimulationProtocol');
        const { ColdSimulationCoordinator } = require('../src/GameServer/Bot/Population/ColdSimulationCoordinator');
        const Decisions = invoke('GameServer/Bot/Population/ColdEconomyDecision');
        const Events = invoke('GameServer/Bot/AI/DecisionEvents');
        const coordinator = new ColdSimulationCoordinator();
        coordinator.worker = { postMessage: () => {} };
        coordinator.workerEpoch = 'hot-stale-loop-test';
        const raises = [];
        const origRaiseOn = Events.raiseOn;
        const origWakeup = invoke('GameServer/Bot/BotAI').wakeup;
        Events.raiseOn = (charId, reason) => { raises.push([Number(charId), reason]); };
        invoke('GameServer/Bot/BotAI').wakeup = () => {};
        const makeNearMsg = (nearSeq, cursor) => Protocol.envelope('ready', 'hot-stale-loop-test', {
            phase: 'economy_decided', characterId: id,
            economyDecision: Decisions.capture({ network: { activity: { activity: 'hunting', spotId: 's1' }, decisionSeq: nearSeq, activityLeaf: 0 } }, LifeState.cachedState(id)),
            near: { statsPacket: { decisionSeq: nearSeq, activityLeaf: 0, money: [1000, .001, 0, 0] }, nearSeq, raiseSeq: 0, market: proposal(cursor) }
        });
        try {
            // Positive control: SQLite revision bumped out-of-band (hot cache lags by 1).
            const driftedAt = Number(LifeState.cachedState(id).updatedAt || 0) + 2000;
            await Database.execute(['UPDATE bot_life_state SET simulationRevision = simulationRevision + 1, updatedAt = ? WHERE characterId = ?',
                [driftedAt, id]]);
            const expectedDbRev = Number((await Database.execute(['SELECT simulationRevision FROM bot_life_state WHERE characterId = ?', [id]]))[0].simulationRevision);
            await coordinator.onMessage(makeNearMsg(1, 3));
            for (let i = 0; i < 20 && raises.length === 0; i++) await new Promise(r => setTimeout(r, 15));
            assert.strictEqual(coordinator.nearDecisions.linesStale, 1, 'stale_market_review counted once');
            assert.strictEqual(LifeState.cachedState(id).simulation.revision, expectedDbRev, 'hot cache revision reloaded from SQLite');
            assert.deepStrictEqual(raises, [[id, 'goal_failed:line']], 'reloaded hot row triggers one relookOwnLines');

            // Next near decision now carries synced revision and commits cleanly.
            raises.length = 0;
            await coordinator.onMessage(makeNearMsg(2, 4));
            for (let i = 0; i < 20 && coordinator.hotLineStaleRetries.has(id); i++) await new Promise(r => setTimeout(r, 15));
            assert.strictEqual(coordinator.nearDecisions.linesStale, 1, 'synced retry commits without incrementing linesStale');
            assert.strictEqual(coordinator.hotLineStaleRetries.has(id), false, 'successful applyReview clears retry state');
            assert.strictEqual(raises.length, 0, 'no further relookOwnLines after recovery');
            hotAuthority.revision = expectedDbRev;
            expected.revision = expectedDbRev;

            // Negative control: unrecoverable stale_market_review (no revision advance) backs off, caps
            // retries strictly without scheduling extra timers after the cap, uses a fixed windowAt,
            // and clears state when leaving hot.
            const origApplyReview = BotMarket.applyReview;
            BotMarket.applyReview = () => Promise.reject(new Error('stale_market_review'));
            try {
                for (let seq = 3; seq <= 8; seq++) await coordinator.onMessage(makeNearMsg(seq, 5));
                await new Promise(r => setTimeout(r, 40));
                assert.strictEqual(raises.length, 0, 'non-advancing stale_market_review must not synchronously re-raise at 38 Hz');
                const tracked = coordinator.hotLineStaleRetries.get(id);
                assert(tracked && tracked.count >= 4, 'consecutive stale retries are tracked');
                assert.strictEqual(coordinator.hotLineStaleTimers.size, 1, 'at most one backoff timer is scheduled per bot');
                const firstWindowAt = tracked.windowAt;
                // Clear pending timer and send another capped attempt: must schedule 0 timers, perform 0 raises, and keep windowAt fixed.
                const pendingTimer = coordinator.hotLineStaleTimers.get(id);
                clearTimeout(pendingTimer);
                coordinator.hotLineStaleTimers.delete(id);
                raises.length = 0;
                await coordinator.onMessage(makeNearMsg(9, 5));
                await new Promise(r => setTimeout(r, 40));
                assert.strictEqual(coordinator.hotLineStaleTimers.size, 0, 'capped attempt schedules 0 timers');
                assert.strictEqual(raises.length, 0, 'capped attempt performs 0 raises');
                assert.strictEqual(coordinator.hotLineStaleRetries.get(id)?.windowAt, firstWindowAt, 'capped drops do not slide windowAt');
                // Window expiration resets retry count and allows reload/retry again.
                coordinator.hotLineStaleRetries.set(id, { count: 10, windowAt: firstWindowAt - 15000 });
                await coordinator.onMessage(makeNearMsg(10, 5));
                await new Promise(r => setTimeout(r, 40));
                assert.strictEqual(coordinator.hotLineStaleRetries.get(id)?.count, 1, 'expired window resets stale retry count');
                assert.strictEqual(coordinator.hotLineStaleTimers.size, 1, 'expired window resumes backoff retry');
                // Hot->cold transition clears retry state and timer.
                const dbRow = (await Database.execute(['SELECT * FROM bot_life_state WHERE characterId = ?', [id]]))[0];
                LifeState.acceptLifecycleRow({ ...dbRow, phase: 'cold' });
                assert.strictEqual(coordinator.hotLineStaleRetries.has(id), false, 'hot->cold clears stale retry count');
                assert.strictEqual(coordinator.hotLineStaleTimers.size, 0, 'hot->cold clears pending stale retry timer');
                LifeState.acceptLifecycleRow({ ...dbRow, phase: 'hot' });
            } finally {
                BotMarket.applyReview = origApplyReview;
                await coordinator.stop();
                assert.strictEqual(coordinator.hotLineStaleTimers.size, 0, 'stop clears stale retry timers');
            }
        } finally {
            Events.raiseOn = origRaiseOn;
            invoke('GameServer/Bot/BotAI').wakeup = origWakeup;
        }
    }
    const before = (await Database.execute(['SELECT * FROM afk_trade_lines WHERE shopId = ?', [shop.id]]));

    let flushEntered;
    const flushReady = new Promise(resolve => { flushEntered = resolve; });
    const flushGate = new Promise(resolve => { releaseFlush = resolve; });
    let held = false;
    Database.registerCharacterWriteFlush(characterId => {
        if (Number(characterId) !== id || held) return WriteQueue.flushCharacter(characterId);
        held = true;
        flushEntered();
        return flushGate.then(() => WriteQueue.flushCharacter(characterId));
    });
    const line = AfkTrade.ownerRecords(id).find(record => Number(record.id) === Number(shop.id)).lines[0];
    review = BotMarket.applyReview(id, { reprices: [], withdrawals: [], updates: [{
        recordId: shop.id, lineId: line.id, expectedRevision: shop.revision, previousPricing: clone(line.pricing),
        pricing: { ...clone(line.pricing), seenCounter: 2, seenItem: 2 } }] }, { hotAuthority, canCommitReview: cacheOnly });
    await flushReady;
    let locationEntered;
    const locationReady = new Promise(resolve => { locationEntered = resolve; });
    const locationGate = new Promise(resolve => { releaseLocation = resolve; });
    Database.updateCharacterLocation = function(characterId, loc) {
        return originalLocation.call(this, characterId, loc).then(result => {
            if (Number(characterId) !== id) return result;
            locationEntered();
            return locationGate.then(() => result);
        });
    };
    // Same actual producer as Cooldown.transitionToColdState: native phase save
    // completes before the subsequent awaited location/experience/vitals/cache.
    transition = LifeState.upsertState({ ...LifeState.snapshot(id), phase: 'cold' }, 'hot_durable_handoff', { releaseHot: true });
    await locationReady;
    const durable = (await Database.execute(['SELECT phase, simulationRevision FROM bot_life_state WHERE characterId = ?', [id]]))[0];
    assert.equal(durable.phase, 'cold');
    assert.equal(LifeState.cachedState(id).phase, 'hot', 'real producer cache publication remains behind awaited location');
    assert(cacheOnly(), 'cache-only prototype guard still permits the retired durable authority');
    releaseFlush();
    await assert.rejects(review, /stale_market_review/,
        'durable hot handoff refuses despite a cache-only runtime guard still permitting');
    const after = await Database.execute(['SELECT * FROM afk_trade_lines WHERE shopId = ?', [shop.id]]);
    assert.deepStrictEqual(after, before, 'rejected hot review preserves quote, metadata, fills and escrowed stock');
    console.log('Hot native market authority: valid control, exact tuple and durable-before-cache handoff PASS');
}
run().catch(error => { console.error(error); process.exitCode = 1; }).finally(async () => {
    releaseFlush?.();
    releaseLocation?.();
    Database.updateCharacterLocation = originalLocation;
    Database.registerCharacterWriteFlush(WriteQueue.flushCharacter);
    await transition;
    if (review) await review.catch(() => {});
    await WriteQueue.flushAll();
    AfkTrade._resetForTests();
    await Database.close();
    fs.rmSync(directory, { recursive: true, force: true });
});
