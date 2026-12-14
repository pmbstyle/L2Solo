'use strict';

// Deterministic cold-boot and worker heap regression gate:
// 1. Guards populated-world FirstPrice(3948) startup against SpotValueNativeEvaluator
//    bundle-cache LRU thrash via deterministic ColdCombatProfile.profileFor build count.
// 2. Guards cold PriceAnchor.warmup() (with disk cache disabled) across the full
//    1,574-spot catalog (preserving spawnArea and multi-pull tuples) for bounded
//    profile builds, valid anchors, and deterministic post-GC retained heap.
// 3. Boots a real ColdSimulationWorker under a strict 256 MB V8 old-generation cap
//    with disk cache disabled, full 1,574-spot catalog_page rows, and no main-thread
//    PriceAnchor snapshot, verifying cold warmup executes inside the worker without
//    faults or ERR_WORKER_OUT_OF_MEMORY.

process.env.L2NODE_DISABLE_PRICE_ANCHOR_CACHE = '1';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const v8 = require('node:v8');
const vm = require('node:vm');
const { Worker } = require('node:worker_threads');

v8.setFlagsFromString('--expose-gc');
const collectGc = vm.runInNewContext('gc');

require('../src/Global');
const DataCache = invoke('GameServer/DataCache');
DataCache.init({ validate: false });

const { useRate } = require('./helpers/progressionRate');
useRate('x1');

const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const FirstPrice = invoke('GameServer/Bot/Economy/FirstPrice');
const PriceAnchor = invoke('GameServer/Bot/Economy/PriceAnchor');
const Protocol = invoke('GameServer/Bot/Population/ColdSimulationProtocol');
const SpotValueTable = invoke('GameServer/Bot/AI/SpotValueTable');
const SpotValueNativeEvaluator = require('../src/GameServer/Bot/AI/SpotValueNativeEvaluator');

const REWARD_CATALOG_PATH = path.resolve(__dirname, '../data/Bots/spot-reward-npcs.json');
const COLD_WORKER_PATH = path.resolve(__dirname, '../src/GameServer/Bot/Population/ColdSimulationWorker.js');
const REF_TIMESTAMP = 1_750_000_000_000;
const HANG_CEILING_MS = 60_000;
const MAX_FIRST_PRICE_BUILDS = 2500;
const MIN_WARMUP_BUILDS = 1000;
const MAX_WARMUP_BUILDS = 3500;
const MAX_POST_GC_HEAP_MB = 200;
const WORKER_HEAP_CAP_MB = 256;
const CATALOG_PAGE_BYTES = 128 * 1024;

const rewardCatalog = JSON.parse(fs.readFileSync(REWARD_CATALOG_PATH, 'utf8'));
const catalogSpots = rewardCatalog.rows.map(([id, entries, adenaMin, adenaMax, spawnArea]) => ({
    id,
    spawnArea,
    npcEntries: entries.map(([selfId, count, pulls]) => (pulls ? { selfId, count, pulls } : { selfId, count })),
    rewards: { adenaMin, adenaMax }
}));
assert.ok(catalogSpots.length >= 1000, `expected full spot catalog, got ${catalogSpots.length}`);
SpotValueTable.useSpots(() => catalogSpots);

function measureProfileBuilds(fn) {
    let builds = 0;
    const orig = ColdCombatProfile.profileFor;
    ColdCombatProfile.profileFor = function countedProfileFor(...args) {
        builds += 1;
        return orig.apply(this, args);
    };
    const t0 = performance.now();
    try {
        const result = fn();
        return { result, builds, elapsedMs: performance.now() - t0 };
    } finally {
        ColdCombatProfile.profileFor = orig;
    }
}

function postGcHeapMb() {
    collectGc();
    return process.memoryUsage().heapUsed / (1024 * 1024);
}

const WORKER_HARNESS = `
'use strict';
const v8 = require('node:v8');
const vm = require('node:vm');
const { workerData, parentPort } = require('node:worker_threads');
v8.setFlagsFromString('--expose-gc');
const workerGc = vm.runInNewContext('gc');

require(workerData.workerPath);

const ColdProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Anchor = invoke('GameServer/Bot/Economy/PriceAnchor');
const origProfileFor = ColdProfile.profileFor;
let workerProfileBuilds = 0;
ColdProfile.profileFor = function countedWorkerProfileFor(...args) {
    workerProfileBuilds += 1;
    return origProfileFor.apply(this, args);
};

const origPostMessage = parentPort.postMessage.bind(parentPort);
parentPort.postMessage = function wrappedPostMessage(message, ...rest) {
    const out = origPostMessage(message, ...rest);
    if (message && message.type === 'ready' && message.payload && message.payload.phase === 'running') {
        workerGc();
        origPostMessage({
            type: 'budget_probe',
            payload: {
                profileBuilds: workerProfileBuilds,
                postGcHeapMb: process.memoryUsage().heapUsed / (1024 * 1024),
                shot1463: Anchor.shotAnchor(1463),
                kitC: Anchor.kitPrice('c')
            }
        });
    }
    return out;
};
`;

function sendSpotCatalogPages(send, epoch, spots) {
    const baseBytes = Protocol.byteLength(Protocol.envelope('catalog_page', epoch, {
        catalog: 'spots', rows: [], done: false
    })) + 256;
    let page = [];
    let pageBytes = baseBytes;
    let pageIdx = 0;
    const flush = (done) => {
        if (!page.length && !done) return;
        send('catalog_page', `catalog_spots_${pageIdx++}`, { catalog: 'spots', rows: page, done });
        page = [];
        pageBytes = baseBytes;
    };
    for (const spot of spots) {
        const rowBytes = Protocol.byteLength([spot]) - 2;
        if (page.length && pageBytes + rowBytes + 1 > CATALOG_PAGE_BYTES) flush(false);
        pageBytes += rowBytes + (page.length ? 1 : 0);
        page.push(spot);
        if (page.length >= Protocol.MAX_BATCH) flush(false);
    }
    flush(true);
}

async function verifyColdWorkerUnder256Mb() {
    const epoch = 'cold-boot-budget';
    const worker = new Worker(WORKER_HARNESS, {
        eval: true,
        workerData: { workerEpoch: epoch, workerPath: COLD_WORKER_PATH },
        env: { ...process.env, L2NODE_DISABLE_PRICE_ANCHOR_CACHE: '1' },
        resourceLimits: { maxOldGenerationSizeMb: WORKER_HEAP_CAP_MB }
    });
    const messages = [];
    const faults = [];
    let workerError = null;
    let exitedCode = null;
    worker.on('message', (entry) => {
        messages.push(entry);
        if (entry && entry.type === 'fault') faults.push(entry);
    });
    worker.on('error', (err) => { workerError = err; });
    worker.on('exit', (code) => { exitedCode = code; });

    const send = (type, msgId, payload = {}) => {
        worker.postMessage({ version: 1, type, msgId, workerEpoch: epoch, sentAt: Date.now(), payload });
    };
    const assertHealthy = () => {
        if (workerError) throw workerError;
        if (faults.length) {
            throw new Error(`worker fault: ${JSON.stringify(faults[0].payload || faults[0])}`);
        }
    };
    const waitFor = async (predicate, label) => {
        const deadline = Date.now() + HANG_CEILING_MS;
        while (!predicate()) {
            assertHealthy();
            if (exitedCode !== null) throw new Error(`worker exited early (${exitedCode}) before ${label}`);
            if (Date.now() > deadline) throw new Error(`cold_boot_worker_timeout:${label}`);
            await new Promise((resolve) => setTimeout(resolve, 25));
        }
        assertHealthy();
    };

    const t0 = performance.now();
    try {
        await waitFor(
            () => messages.some((m) => m.type === 'ready' && m.payload?.phase === 'loaded'),
            'ready:loaded'
        );
        const loaded = messages.find((m) => m.type === 'ready' && m.payload?.phase === 'loaded');
        assert.strictEqual(
            loaded.payload.forbiddenDependencies,
            0,
            'cold worker must load zero forbidden main-thread modules'
        );

        sendSpotCatalogPages(send, epoch, catalogSpots);
        send('init', 'init', { config: { heartbeatMs: 100, loopIntervalMs: 10, pvpAggression: 0 } });
        await waitFor(
            () => messages.some((m) => m.type === 'ready' && m.payload?.phase === 'running')
                && messages.some((m) => m.type === 'budget_probe'),
            'ready:running'
        );
        const running = messages.find((m) => m.type === 'ready' && m.payload?.phase === 'running');
        assert.ok(running.payload?.data?.items > 0, 'worker must load items catalog');
        assert.ok(running.payload?.data?.npcs > 0, 'worker must load npcs catalog');
        assert.ok(running.payload?.data?.rewards > 0, 'worker must load npcRewards catalog');

        const probe = messages.find((m) => m.type === 'budget_probe').payload;
        assert.ok(
            probe.profileBuilds >= MIN_WARMUP_BUILDS,
            `positive control: expected worker cold PriceAnchor.warmup() >= ${MIN_WARMUP_BUILDS} builds, got ${probe.profileBuilds}`
        );
        assert.ok(
            probe.profileBuilds <= MAX_WARMUP_BUILDS,
            `worker PriceAnchor.warmup() built ${probe.profileBuilds} profiles (limit ${MAX_WARMUP_BUILDS})`
        );
        assert.ok(
            probe.postGcHeapMb < MAX_POST_GC_HEAP_MB,
            `worker post-GC heapUsed ${probe.postGcHeapMb.toFixed(1)} MB exceeded ${MAX_POST_GC_HEAP_MB} MB`
        );
        assert.ok(
            Number.isFinite(probe.shot1463) && probe.shot1463 > 0,
            `positive control: expected worker shotAnchor(1463) > 0, got ${probe.shot1463}`
        );
        assert.ok(
            Number.isFinite(probe.kitC) && probe.kitC > 0,
            `positive control: expected worker kitPrice('c') > 0, got ${probe.kitC}`
        );

        send('shutdown', 'shutdown');
        await waitFor(
            () => messages.some((m) => m.type === 'drained'),
            'drained'
        );
        assertHealthy();
        return { elapsedMs: performance.now() - t0, probe };
    } finally {
        await worker.terminate().catch(() => null);
    }
}

(async () => {
    // Phase 1: Cold FirstPrice(3948) (Blessed Spiritshot: D-grade) anti-thrash gate.
    SpotValueNativeEvaluator.clearCaches();
    const fpRun = measureProfileBuilds(() => FirstPrice.firstPrice(3948, {
        spots: catalogSpots,
        timestamp: REF_TIMESTAMP
    }));
    assert.ok(
        fpRun.result && fpRun.result.source === 'craft'
            && Number.isFinite(fpRun.result.price) && fpRun.result.price > 0,
        `positive control: expected valid crafted FirstPrice(3948), got ${JSON.stringify(fpRun.result)}`
    );
    assert.ok(
        fpRun.builds > 0,
        `positive control: expected cold FirstPrice(3948) to build profiles, got ${fpRun.builds}`
    );
    assert.ok(
        fpRun.builds <= MAX_FIRST_PRICE_BUILDS,
        `FirstPrice(3948) built ${fpRun.builds} profiles (limit ${MAX_FIRST_PRICE_BUILDS}; bundle-cache thrash)`
    );
    assert.ok(
        fpRun.elapsedMs < HANG_CEILING_MS,
        `FirstPrice(3948) took ${Math.round(fpRun.elapsedMs)}ms (ceiling ${HANG_CEILING_MS}ms)`
    );

    // Phase 2: Cold PriceAnchor.warmup() with disk cache disabled and fresh evaluator caches.
    SpotValueNativeEvaluator.clearCaches();
    const warmupRun = measureProfileBuilds(() => {
        PriceAnchor.warmup();
    });
    const heapUsedMb = postGcHeapMb();
    assert.ok(
        warmupRun.builds >= MIN_WARMUP_BUILDS,
        `positive control: expected cold PriceAnchor.warmup() >= ${MIN_WARMUP_BUILDS} builds, got ${warmupRun.builds}`
    );
    assert.ok(
        warmupRun.builds <= MAX_WARMUP_BUILDS,
        `PriceAnchor.warmup() built ${warmupRun.builds} profiles (limit ${MAX_WARMUP_BUILDS})`
    );
    assert.ok(
        warmupRun.elapsedMs < HANG_CEILING_MS,
        `PriceAnchor.warmup() took ${Math.round(warmupRun.elapsedMs)}ms (ceiling ${HANG_CEILING_MS}ms)`
    );
    assert.ok(
        heapUsedMb < MAX_POST_GC_HEAP_MB,
        `PriceAnchor.warmup() retained ${heapUsedMb.toFixed(1)} MB post-GC heap (limit ${MAX_POST_GC_HEAP_MB} MB)`
    );
    for (const shotId of [1463, 1464, 1465, 1466, 1467]) {
        const anchor = PriceAnchor.shotAnchor(shotId);
        assert.ok(
            Number.isFinite(anchor) && anchor > 0,
            `positive control: expected positive PriceAnchor.shotAnchor(${shotId}), got ${anchor}`
        );
    }
    for (const grade of ['c', 'b', 'a', 's']) {
        const kit = PriceAnchor.kitPrice(grade);
        assert.ok(
            Number.isFinite(kit) && kit > 0,
            `positive control: expected positive PriceAnchor.kitPrice('${grade}'), got ${kit}`
        );
    }

    // Phase 3: Real ColdSimulationWorker cold boot under strict 256 MB V8 heap cap.
    const workerRun = await verifyColdWorkerUnder256Mb();

    console.log(
        `Cold boot budget checks passed: firstPriceBuilds=${fpRun.builds} (${Math.round(fpRun.elapsedMs)}ms), `
        + `warmupBuilds=${warmupRun.builds} (${Math.round(warmupRun.elapsedMs)}ms, postGcHeap=${heapUsedMb.toFixed(1)}MB), `
        + `coldWorker256MB=${Math.round(workerRun.elapsedMs)}ms (builds=${workerRun.probe.profileBuilds}, `
        + `postGcHeap=${workerRun.probe.postGcHeapMb.toFixed(1)}MB)`
    );
})().catch((err) => {
    console.error(err);
    process.exitCode = 1;
});
