'use strict';
const DiagnosticConfig = require('./GameServer/Bot/Population/PopulationConfig');

const path = require('path');
const FailureLog = require('./FailureLog');
const RealClock = require('./RealClock');
const { Worker } = require('worker_threads');

const DEFAULT_INTERVAL_MS = 5000;
const DEFAULT_MIN_WAL_BYTES = 4 * 1024 * 1024;
const SAMPLE_LIMIT = 256;

let worker = null;
let timer = null;
let restartTimer = null;
let databasePath = null;
let stopping = false;
let ready = false;
let sequence = 0;
let generation = 0;
let stopPromise = null;
let activeRequest = null;
const pending = new Map();
const durations = [];

const counters = {
    starts: 0,
    restarts: 0,
    requests: 0,
    completed: 0,
    skipped: 0,
    busy: 0,
    errors: 0,
    coalesced: 0,
    frames: 0,
    resetRequests: 0,
    resets: 0,
    resetBusy: 0,
    resetErrors: 0
};
let last = null;
// lastReset: the last reset that emptied the WAL (the truncate's growth baseline);
// lastResetAttempt: the last reset tried, failed or busy included.
let lastReset = null;
let lastResetAttempt = null;
// Told each finished checkpoint, after it is recorded and no longer in flight
// (onResult): the WAL truncate decides on a fresh passive result there.
const resultListeners = new Set();
// The worker's heap as of its last answer (WorkerHeapTelemetry.heapRecord).
let workerHeap = null;

function resetState() {
    for (const key of Object.keys(counters)) counters[key] = 0;
    durations.length = 0;
    last = null;
    lastReset = null;
    lastResetAttempt = null;
}

function percentile(values, fraction) {
    if (!values.length) return 0;
    const sorted = [...values].sort((left, right) => left - right);
    return Number(sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * fraction) - 1)].toFixed(2));
}

function rejectPending(error) {
    const entries = [...pending.values()];
    pending.clear();
    activeRequest = null;
    for (const entry of entries) entry.reject(error);
}

function clearStoppedState(expectedGeneration) {
    if (generation !== expectedGeneration) return;
    ready = false;
    databasePath = null;
    activeRequest = null;
}

function scheduleRestart() {
    if (stopping || !databasePath || restartTimer) return;
    DiagnosticConfig.developerDiagnostics && (counters.restarts += 1);
    restartTimer = RealClock.setTimeout(() => {
        restartTimer = null;
        spawn();
    }, 250);
    restartTimer.unref?.();
}

function record(result = {}) {
    const normalized = {
        ...result,
        ...(DiagnosticConfig.developerDiagnostics ? { durationMs: Math.max(0, Number(result.durationMs || 0)) } : {}),
        at: RealClock.now()
    };
    last = normalized;
    const reset = normalized.mode === 'restart' || normalized.mode === 'truncate';
    if (!normalized.ok) DiagnosticConfig.developerDiagnostics && (counters.errors += 1);
    else if (normalized.skipped) DiagnosticConfig.developerDiagnostics && (counters.skipped += 1);
    else {
        DiagnosticConfig.developerDiagnostics && (counters.completed += 1);
        DiagnosticConfig.developerDiagnostics && (counters.busy += Math.max(0, Number(normalized.busy || 0)));
        DiagnosticConfig.developerDiagnostics && (counters.frames += Math.max(0, Number(normalized.checkpointedFrames || 0)));
        if (DiagnosticConfig.developerDiagnostics) durations.push(normalized.durationMs);
        if (durations.length > SAMPLE_LIMIT) durations.shift();
    }
    if (reset) {
        lastResetAttempt = normalized;
        if (!normalized.ok) DiagnosticConfig.developerDiagnostics && (counters.resetErrors += 1);
        else if (Number(normalized.busy || 0) > 0) DiagnosticConfig.developerDiagnostics && (counters.resetBusy += 1);
        else {
            DiagnosticConfig.developerDiagnostics && (counters.resets += 1);
            lastReset = { ...normalized };
        }
    }
    return normalized;
}

function spawn() {
    if (!databasePath || stopping || worker) return;
    ready = false;
    const instance = new Worker(path.join(__dirname, 'DatabaseCheckpointWorker.js'), {
        workerData: { databasePath, developerDiagnostics: DiagnosticConfig.developerDiagnostics === true }
    });
    worker = instance;
    workerHeap = null;
    DiagnosticConfig.developerDiagnostics && (counters.starts += 1);
    instance.on('message', (message = {}) => {
        if (instance !== worker) return;
        if (message.type === 'ready') {
            ready = true;
            return;
        }
        if (message.type !== 'result') return;
        if (message.v8Heap && DiagnosticConfig.developerDiagnostics) workerHeap = message.v8Heap;
        const entry = pending.get(Number(message.id));
        if (!entry) return;
        pending.delete(Number(message.id));
        const result = record({
            mode: entry.mode,
            ...(message.result || { ok: false, error: 'missing_checkpoint_result' })
        });
        if (activeRequest?.id === Number(message.id)) activeRequest = null;
        entry.resolve(result);
        for (const listener of resultListeners) {
            try { listener(result); } catch (error) { FailureLog.note('db.checkpoint_listener', error); } // the loop goes on
        }
    });
    instance.on('error', (error) => {
        if (instance !== worker) return;
        DiagnosticConfig.developerDiagnostics && (counters.errors += 1);
        last = { ok: false, error: error?.message || String(error), at: RealClock.now() };
    });
    instance.on('exit', (code) => {
        if (instance !== worker) return;
        worker = null;
        ready = false;
        activeRequest = null;
        if (stopping) databasePath = null;
        if (pending.size) rejectPending(new Error(`checkpoint worker exited code=${code}`));
        if (!stopping) scheduleRestart();
    });
    // Registering a MessagePort listener refs the worker again. Keep this
    // after every listener so an idle checkpoint worker cannot keep short
    // lived tools or test processes alive on its own.
    instance.unref?.();
}

function start(nextDatabasePath, options = {}) {
    const resolved = path.resolve(String(nextDatabasePath || ''));
    if (databasePath === resolved && (worker || timer || restartTimer) && !stopping) return snapshot();
    if (worker || timer || restartTimer) throw new Error('checkpoint coordinator already started for another database');
    generation += 1;
    stopPromise = null;
    resetState();
    databasePath = resolved;
    stopping = false;
    try {
        spawn();
    } catch (error) {
        databasePath = null;
        throw error;
    }
    const intervalMs = Math.max(1000, Number(options.intervalMs) || DEFAULT_INTERVAL_MS);
    const minWalBytes = Math.max(0, Number(options.minWalBytes) || DEFAULT_MIN_WAL_BYTES);
    timer = setInterval(() => {
        request({ minWalBytes }).catch(() => {});
    }, intervalMs);
    timer.unref?.();
    return snapshot();
}

function request(options = {}) {
    if (stopping || !worker) return Promise.reject(new Error('checkpoint worker is not available'));
    if (activeRequest) {
        DiagnosticConfig.developerDiagnostics && (counters.coalesced += 1);
        if (options.force === true) {
            return activeRequest.promise.then(() => request(options));
        }
        return activeRequest.promise;
    }
    const id = ++sequence;
    DiagnosticConfig.developerDiagnostics && (counters.requests += 1);
    const mode = options.mode === 'restart'
        ? 'restart'
        : options.mode === 'truncate' ? 'truncate' : 'passive';
    if (mode === 'restart') DiagnosticConfig.developerDiagnostics && (counters.resetRequests += 1);
    let resolveRequest;
    let rejectRequest;
    const promise = new Promise((resolve, reject) => {
        resolveRequest = resolve;
        rejectRequest = reject;
    });
    activeRequest = { id, promise };
    pending.set(id, { resolve: resolveRequest, reject: rejectRequest, mode });
    try {
        worker.postMessage({
            type: 'checkpoint',
            id,
            force: options.force === true,
            mode,
            minWalBytes: Math.max(0, Number(options.minWalBytes || 0)),
            busyTimeoutMs: Math.max(0, Math.min(250, Number(options.busyTimeoutMs) || 0))
        });
    } catch (error) {
        pending.delete(id);
        if (activeRequest?.id === id) activeRequest = null;
        return Promise.reject(error);
    }
    return promise;
}

function stop(options = {}) {
    if (stopPromise) return stopPromise;
    if (timer) clearInterval(timer);
    timer = null;
    if (restartTimer) RealClock.clearTimeout(restartTimer);
    restartTimer = null;
    stopping = true;
    const stopGeneration = generation;
    const instance = worker;
    if (!instance) {
        clearStoppedState(stopGeneration);
        return Promise.resolve({ stopped: true, final: null });
    }
    let run;
    run = (async () => {
        if (activeRequest) {
            try { await activeRequest.promise; } catch { /* final checkpoint still gets a chance */ }
        }
        if (generation !== stopGeneration) return { stopped: true, final: null };
        if (worker !== instance) {
            clearStoppedState(stopGeneration);
            return { stopped: true, final: null };
        }
        const id = ++sequence;
        const final = new Promise((resolve) => pending.set(id, {
            resolve,
            reject: (error) => resolve({ ok: false, error: error?.message || String(error) })
        }));
        let result;
        // The timeout is cleared once the final checkpoint answers: a pending timer kept
        // the process (and every test) alive 3 s after shutdown.
        let timeout = null;
        try {
            instance.postMessage({ type: 'shutdown', id, final: options.final !== false });
            result = await Promise.race([
                final,
                new Promise((resolve) => {
                    timeout = RealClock.setTimeout(() => resolve({ ok: false, error: 'checkpoint_shutdown_timeout' }), 3000);
                })
            ]).finally(() => RealClock.clearTimeout(timeout));
        } catch (error) {
            RealClock.clearTimeout(timeout);
            result = { ok: false, error: error?.message || String(error) };
        }
        pending.delete(id);
        if (generation === stopGeneration && worker === instance) {
            await instance.terminate().catch(() => {});
            if (generation === stopGeneration && worker === instance) worker = null;
        }
        clearStoppedState(stopGeneration);
        return { stopped: true, final: result };
    })().finally(() => {
        if (stopPromise === run) stopPromise = null;
    });
    stopPromise = run;
    return run;
}

function snapshot() {
    return {
        started: !!worker,
        ready,
        inFlight: !!activeRequest,
        databasePath,
        ...(DiagnosticConfig.developerDiagnostics ? { ...counters,
        p50Ms: percentile(durations, 0.5),
        p95Ms: percentile(durations, 0.95),
        maxMs: durations.length ? Number(Math.max(...durations).toFixed(2)) : 0,
        v8Heap: workerHeap,
        } : { diagnosticsEnabled: false }),
        last: last ? { ...last } : null,
        lastReset: lastReset ? { ...lastReset } : null,
        lastResetAttempt: lastResetAttempt ? { ...lastResetAttempt } : null
    };
}

function onResult(listener) {
    resultListeners.add(listener);
    return () => resultListeners.delete(listener);
}

async function terminateForTest() {
    if (!worker) return false;
    await worker.terminate();
    return true;
}

module.exports = { start, request, stop, snapshot, onResult, terminateForTest };
