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
        backgroundGovernorLagAbortMs: Config.backgroundGovernorLagAbortMs,
        schedulerLagAbortMs: Config.schedulerLagAbortMs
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
        Config.backgroundGovernorLagAbortMs = undefined;
        Config.schedulerLagAbortMs = '25';
        const stringLagAbort = Governor.admit({
            job: 'clan_founders', requestedBudgetMs: 5, minimumBudgetMs: 5,
            timestamp: 5028, lagMs: 25, dbPending: 0
        });
        assert.strictEqual(stringLagAbort.reason, 'event_loop_lag');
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
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([
                'coldResBgBuffDueAny',
                'ColdResSkDueHeap',
                'ColdResSgGovernor',
                'ColdResHrRaidDirector',
                'coldResCsValidateBmpHeader'
            ])();

            // Positive and negative controls across all 5 l2-cold-resolver-core submodules in a clean worker thread.
            const buffActor = {
                id: 1, dead: false, clanId: 0, weaponMask: 0, classId: 0, role: 'dps',
                isPartyCasterSupport: false, isCaster: false, hasShield: false, weaponKind: '', effects: []
            };
            const mightSkill = {
                providerIdx: 0, skillIdx: 0, selfId: 1068, level: 1, mp: 10, buffTime: 1200000,
                effect: 'might', target: 'friendly', isDance: false, skillType: 'buff',
                hasCondition: false, weaponsAllowed: 0, passive: false, effectType: 'buff', cooldownUntil: 0
            };
            assert.equal(addon.coldResBgBuffDueAny(buffActor, [mightSkill], 100, 1000), true);
            assert.equal(addon.coldResBgBuffDueAny(buffActor, [], 100, 1000), false);
            assert.equal(addon.coldResBgBuffDueAny({
                ...buffActor,
                effects: [{
                    key: 'might', id: 1068, level: 1, effectType: 'buff', toggle: false,
                    dispellable: true, expiresAt: 1000000, stackFamily: 'might', stackOrder: 1,
                    regHp: 0, runSpdAdd: 0, pAtkMul: 1.08, pDefMul: 1, pAtkSpdMul: 1, castSpdMul: 1, mAtkMul: 1
                }]
            }, [mightSkill], 100, 1000), false);

            const heap = new addon.ColdResSkDueHeap();
            assert.equal(heap.len(), 0);
            assert.equal(heap.peekDueAt(), null);
            assert.equal(heap.pop(), null);
            const lateSlot = heap.push(2000, 101, false, false, false);
            const earlySlot = heap.push(1000, 102, false, false, false);
            assert.equal(heap.len(), 2);
            assert.equal(heap.peekDueAt(), 1000);
            assert.equal(heap.pop(), earlySlot);
            assert.equal(heap.peekDueAt(), 2000);
            assert.equal(heap.pop(), lateSlot);
            assert.equal(heap.len(), 0);
            assert.equal(heap.peekDueAt(), null);

            const gov = new addon.ColdResSgGovernor();
            gov.reset();
            const govCfg = {
                enabled: true, windowMs: 1000, playerBudgetMs: 30, idleBudgetMs: 100,
                playerSiege: false, lagAbortMs: 120, playerDbQueueMax: 0, idleDbQueueMax: 4,
                developerDiagnostics: false
            };
            const admitted = gov.admit({
                job: 'clan_actions', resource: 'sqlite-heavy', requestedBudgetMs: 50,
                minimumBudgetMs: 10, maxLagMs: 120, force: false, timestamp: 1000,
                playerProtected: false, realPlayers: 0, lagMs: 0, dbPending: 0
            }, govCfg);
            assert.equal(admitted.ok, true);
            assert.equal(admitted.budgetMs, 50);
            const busy = gov.admit({
                job: 'goal_metadata', resource: 'sqlite-heavy', requestedBudgetMs: 20,
                minimumBudgetMs: 10, maxLagMs: 120, force: false, timestamp: 1001,
                playerProtected: false, realPlayers: 0, lagMs: 0, dbPending: 0
            }, govCfg);
            assert.equal(busy.ok, false);
            assert.equal(busy.reason, 'resource_busy');

            const dir = new addon.ColdResHrRaidDirector();
            assert.equal(dir.draining, false);
            dir.draining = true;
            assert.equal(dir.draining, true);
            dir.stop();
            assert.equal(dir.draining, false);
            assert.deepEqual(dir.rankAndRotateBossChoices('k', [
                { index: 0, templateId: 100, avgLevel: 40, score: 10 },
                { index: 1, templateId: 101, avgLevel: 40, score: 5 }
            ]).orderedIndices, [1, 0]);
            assert.deepEqual(dir.rankAndRotateBossChoices('k', []).orderedIndices, []);

            const validClanBmp = Buffer.alloc(54);
            validClanBmp.write('BM', 0, 'ascii');
            validClanBmp.writeInt32LE(16, 18);
            validClanBmp.writeInt32LE(12, 22);
            validClanBmp.writeUInt16LE(8, 28);
            const validHeader = addon.coldResCsValidateBmpHeader(validClanBmp, 'clan');
            assert.equal(validHeader.ok, true);
            assert.equal(validHeader.width, 16);
            assert.equal(validHeader.height, 12);
            assert.equal(validHeader.bitsPerPixel, 8);
            const truncatedHeader = addon.coldResCsValidateBmpHeader(Buffer.alloc(10), 'clan');
            assert.equal(truncatedHeader.ok, false);
            assert.equal(truncatedHeader.code, 'invalid_bmp');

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
