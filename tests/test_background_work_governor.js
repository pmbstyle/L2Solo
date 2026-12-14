process.env.BOT_DEVELOPER_DIAGNOSTICS = 'true'; // This fixture inspects optional developer metrics.
const assert = require('assert');
const path = require('node:path');
const { Worker } = require('node:worker_threads');

require('../src/Global');

const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Governor = invoke('GameServer/Bot/Population/BackgroundWorkGovernor');

function main() {
    const original = {
        backgroundGovernorEnabled: Config.backgroundGovernorEnabled,
        backgroundGovernorWindowMs: Config.backgroundGovernorWindowMs,
        backgroundGovernorIdleBudgetMs: Config.backgroundGovernorIdleBudgetMs,
        backgroundGovernorPlayerBudgetMs: Config.backgroundGovernorPlayerBudgetMs,
        backgroundGovernorIdleDbQueueMax: Config.backgroundGovernorIdleDbQueueMax,
        backgroundGovernorPlayerDbQueueMax: Config.backgroundGovernorPlayerDbQueueMax,
        backgroundGovernorLagAbortMs: Config.backgroundGovernorLagAbortMs
    };

    try {
        Object.assign(Config, {
            backgroundGovernorEnabled: true,
            backgroundGovernorWindowMs: 1000,
            backgroundGovernorIdleBudgetMs: 100,
            backgroundGovernorPlayerBudgetMs: 30,
            backgroundGovernorIdleDbQueueMax: 4,
            backgroundGovernorPlayerDbQueueMax: 0,
            backgroundGovernorLagAbortMs: 120
        });
        Governor.reset();

        const action = Governor.admit({
            job: 'clan_actions', resource: 'sqlite-heavy', requestedBudgetMs: 80,
            minimumBudgetMs: 10, timestamp: 1000, lagMs: 0, dbPending: 0
        });
        assert.strictEqual(action.ok, true);
        assert.strictEqual(action.budgetMs, 80);

        const resourceBusy = Governor.admit({
            job: 'goal_metadata', resource: 'sqlite-heavy', requestedBudgetMs: 50,
            minimumBudgetMs: 25, timestamp: 1001, lagMs: 0, dbPending: 0
        });
        assert.strictEqual(resourceBusy.reason, 'resource_busy');

        Governor.complete(action.lease, { timestamp: 1040, durationMs: 40 });
        const goal = Governor.admit({
            job: 'goal_metadata', resource: 'sqlite-heavy', requestedBudgetMs: 50,
            minimumBudgetMs: 25, timestamp: 1041, lagMs: 0, dbPending: 0
        });
        assert.strictEqual(goal.ok, true, 'unused reservation must return to the shared window');
        assert.strictEqual(goal.budgetMs, 50);
        Governor.complete(goal.lease, { timestamp: 1091, durationMs: 50 });

        const playerExhausted = Governor.admit({
            job: 'clan_founders', resource: 'sqlite-heavy', requestedBudgetMs: 10,
            minimumBudgetMs: 5, playerProtected: true, timestamp: 1092, lagMs: 0, dbPending: 0
        });
        assert.strictEqual(playerExhausted.reason, 'budget_exhausted', 'mode switch must not erase idle work used in the same window');

        const playerAction = Governor.admit({
            job: 'clan_actions', resource: 'sqlite-heavy', requestedBudgetMs: 20,
            minimumBudgetMs: 10, playerProtected: true, timestamp: 2001, lagMs: 0, dbPending: 0
        });
        assert.strictEqual(playerAction.budgetMs, 20);
        Governor.complete(playerAction.lease, { timestamp: 2026, durationMs: 25 });
        assert.strictEqual(Governor.snapshot(2026).overruns, 1);

        const databasePressure = Governor.admit({
            job: 'goal_metadata', requestedBudgetMs: 25, minimumBudgetMs: 25,
            playerProtected: true, timestamp: 3002, lagMs: 0, dbPending: 1
        });
        assert.strictEqual(databasePressure.reason, 'database_queue');

        const lagPressure = Governor.admit({
            job: 'clan_founders', requestedBudgetMs: 5, minimumBudgetMs: 5,
            timestamp: 4003, lagMs: 120, dbPending: 0
        });
        assert.strictEqual(lagPressure.reason, 'event_loop_lag');

        const snapshot = Governor.snapshot(4003);
        assert.strictEqual(snapshot.admitted, 3);
        assert.strictEqual(snapshot.completed, 3);
        assert.strictEqual(snapshot.deferred, 4);
        assert.strictEqual(snapshot.deferralReasons.resource_busy, 1);
        assert.strictEqual(snapshot.deferralReasons.budget_exhausted, 1);
        assert.strictEqual(snapshot.deferralReasons.database_queue, 1);
        assert.strictEqual(snapshot.deferralReasons.event_loop_lag, 1);
        assert.strictEqual(snapshot.jobs.clan_actions.overruns, 1);
        const metrics = invoke('GameServer/Bot/Population/PopulationMetrics');
        const scheduler = metrics.schedulerState;
        try {
            metrics.schedulerState = { ...scheduler, playerSiege: true };
            const siegeJob = Governor.admit({ job: 'clan_actions', requestedBudgetMs: 30, minimumBudgetMs: 10,
                playerProtected: true, timestamp: 5004, lagMs: 0, dbPending: 0 });
            assert.equal(siegeJob.budgetMs, 22);
            Governor.complete(siegeJob.lease, { durationMs: 22, timestamp: 5026 });
            assert.equal(Governor.snapshot(5026).availableMs, 0);
            metrics.schedulerState = scheduler;
            assert.equal(Governor.snapshot(5027).availableMs, 8);
        } finally { metrics.schedulerState = scheduler; }
        console.log('Background work governor checks passed');
    } finally {
        Object.assign(Config, original);
        Governor.reset();
    }
}

(async () => {
    main();
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('node:assert/strict');
            const path = require('node:path');
            const { parentPort, workerData } = require('node:worker_threads');
            const root = workerData.root;
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();

            // Positive and negative controls across all 5 l2-cold-resolver-core submodules in a clean worker thread.
            assert.equal(addon.coldResBgBuffDueAny({
                id: 1, dead: false, clanId: 0, weaponMask: 0, classId: 0, role: 'dps',
                isPartyCasterSupport: false, isCaster: false, hasShield: false, weaponKind: '', effects: []
            }, [], 100, 1000), false);
            const heap = new addon.ColdResSkDueHeap();
            assert.equal(heap.len(), 0);
            heap.push(2000, 101, false, false, false);
            heap.push(1000, 102, false, false, false);
            assert.equal(heap.len(), 2);
            assert.equal(heap.peekDueAt(), 1000);
            const gov = new addon.ColdResSgGovernor();
            gov.reset();
            assert.ok([0, 1].includes(addon.coldResSgSexForIndex('seed-1')));
            assert.ok(addon.coldResSgRegionPool(undefined).length > 0);
            const dir = new addon.ColdResHrRaidDirector();
            assert.equal(dir.draining, false);
            assert.equal(addon.coldResHrRoomAvailable(40, new Float64Array([40, 42]), new Float64Array([1, 2]), new Float64Array([1, 2]), new Float64Array([]), 0.5), true);
            assert.equal(addon.coldResHrRoomAvailable(40, new Float64Array([40]), new Float64Array([1]), new Float64Array([1]), new Float64Array([]), 0.5), false);
            assert.equal(addon.coldResCsValidateBmpHeader(Buffer.alloc(10), 'clan').ok, false);

            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe cold-resolver addon must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`ColdResolver worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log('PASS l2-cold-resolver-core 5-submodule worker purity and positive/negative controls');
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
