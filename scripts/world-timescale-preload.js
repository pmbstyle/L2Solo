'use strict';

// Pure-JS Virtual World Clock preload for L2Solo.
// Loaded via NODE_OPTIONS="--require ./scripts/world-timescale-preload.js"
// Shares a lock-free seqlock SharedArrayBuffer across main thread and all worker_threads
// via worker_threads.setEnvironmentData / getEnvironmentData.

const path = require('node:path');
const wt = require('node:worker_threads');
const { performance } = require('node:perf_hooks');

const entryScript = path.basename(process.argv[1] || '');
if (wt.isMainThread && (entryScript === 'run-server.js' || entryScript === 'InferenceProcess.js')) {
    // Do not patch launcher wrapper or ONNX crest inference subprocess;
    // child game server inherits NODE_OPTIONS automatically.
    return;
}

function envNumber(name, fallback) {
    const raw = process.env[name];
    if (raw === undefined || raw === '') return fallback;
    const parsed = Number(raw);
    return Number.isFinite(parsed) ? parsed : fallback;
}

const MAX_SUPPORTED_SCALE = 100;
const MAX_NODE_TIMEOUT_MS = 2147483647;
const rawScale = Math.max(1, Math.min(MAX_SUPPORTED_SCALE, envNumber('L2DEV_TIMESCALE', 1)));
const mode = String(process.env.L2DEV_TIMESCALE_MODE || 'fixed').toLowerCase(); // 'fixed' | 'adaptive'
const maxScale = Math.max(1, Math.min(MAX_SUPPORTED_SCALE, envNumber('L2DEV_TIMESCALE_MAX', rawScale)));
const minScale = Math.max(1, Math.min(maxScale, envNumber('L2DEV_TIMESCALE_MIN', 1)));
const hotScaleCap = Math.max(1, Math.min(maxScale, envNumber('L2DEV_TIMESCALE_HOT_CAP', 4)));
const bootGraceMs = Math.max(0, envNumber('L2DEV_TIMESCALE_BOOT_GRACE_MS', 8000));
const immediateEngage = String(process.env.L2DEV_TIMESCALE_IMMEDIATE || '') === '1';
const minIntervalFloorMs = Math.max(4, envNumber('L2DEV_TIMESCALE_MIN_INTERVAL_MS', 12));

if (!(rawScale > 1) && mode !== 'adaptive') {
    return;
}

// Capture authentic real-time primitives BEFORE patching anything.
const RealDate = globalThis.Date;
const RealDateNow = RealDate.now.bind(RealDate);
const RealSetTimeout = globalThis.setTimeout.bind(globalThis);
const RealClearTimeout = globalThis.clearTimeout.bind(globalThis);
const RealSetInterval = globalThis.setInterval.bind(globalThis);
const RealClearInterval = globalThis.clearInterval.bind(globalThis);

// SharedArrayBuffer layout (64 bytes):
// Int32 indices:
//   [0] = seqlock (odd = writer active, even = stable)
//   [1] = scaleMilli (current scale * 1000, e.g. 10000 = 10.0x)
//   [2] = activeFlag (0 = boot grace 1x, 1 = accelerated)
//   [3] = scaleEpoch (incremented whenever scale increases so timers re-arm)
// BigInt64 indices (starting at byte 16 -> index 2..5):
//   [2] = baseVirtualMs (virtual ms at last anchor)
//   [3] = baseRealMs (real ms at last anchor)
//   [4] = bootVirtualMs (initial virtual ms at boot)
//   [5] = bootRealMs (initial real ms at boot)
const SAB_KEY = 'L2_WORLD_CLOCK_SAB';
let sab;
if (wt.isMainThread) {
    sab = new SharedArrayBuffer(64);
    const i32 = new Int32Array(sab);
    const i64 = new BigInt64Array(sab);
    const nowReal = RealDateNow();
    Atomics.store(i32, 0, 0);
    Atomics.store(i32, 1, 1000); // always start at 1.0x until pacemaker confirms readiness + boot grace
    Atomics.store(i32, 2, 0);
    Atomics.store(i32, 3, 0);
    Atomics.store(i64, 2, BigInt(nowReal));
    Atomics.store(i64, 3, BigInt(nowReal));
    Atomics.store(i64, 4, BigInt(nowReal));
    Atomics.store(i64, 5, BigInt(nowReal));
    wt.setEnvironmentData(SAB_KEY, sab);
} else {
    sab = wt.getEnvironmentData(SAB_KEY);
    if (!sab) return;
}

const i32 = new Int32Array(sab);
const i64 = new BigInt64Array(sab);
let threadLastVirtual = 0;
let shuttingDown = false;

function readClockSnapshot() {
    for (;;) {
        const s1 = Atomics.load(i32, 0);
        if ((s1 & 1) !== 0) continue;
        const scaleMilli = Atomics.load(i32, 1);
        const baseVirtual = Number(Atomics.load(i64, 2));
        const baseReal = Number(Atomics.load(i64, 3));
        const realNow = RealDateNow();
        const s2 = Atomics.load(i32, 0);
        if (s1 === s2) {
            return { scale: Math.max(1, scaleMilli / 1000), baseVirtual, baseReal, realNow };
        }
    }
}

function virtualNow() {
    const snap = readClockSnapshot();
    const realDelta = Math.max(0, snap.realNow - snap.baseReal);
    let v = snap.baseVirtual + Math.floor(realDelta * snap.scale);
    if (v < threadLastVirtual) v = threadLastVirtual;
    threadLastVirtual = v;
    return v;
}

function currentScale() {
    return Math.max(1, Atomics.load(i32, 1) / 1000);
}

function setScale(nextScale) {
    if (!wt.isMainThread) return;
    const requested = shuttingDown ? 1 : (Number(nextScale) || 1);
    const clamped = Math.max(1, Math.min(MAX_SUPPORTED_SCALE, requested));
    const nextMilli = Math.round(clamped * 1000);
    const prevMilli = Atomics.load(i32, 1);
    if (nextMilli === prevMilli) return;
    const realNow = RealDateNow();
    const snap = readClockSnapshot();
    const curVirtual = Math.max(threadLastVirtual, snap.baseVirtual + Math.floor(Math.max(0, realNow - snap.baseReal) * snap.scale));
    threadLastVirtual = curVirtual;

    const seq = Atomics.load(i32, 0);
    Atomics.store(i32, 0, seq + 1); // odd: writer active
    Atomics.store(i64, 2, BigInt(curVirtual));
    Atomics.store(i64, 3, BigInt(realNow));
    Atomics.store(i32, 1, nextMilli);
    Atomics.store(i32, 0, seq + 2); // even: stable

    if (nextMilli > prevMilli) {
        Atomics.add(i32, 3, 1);
        rearmActiveTimers();
    }
}

function getState() {
    const snap = readClockSnapshot();
    const realNow = RealDateNow();
    const bootReal = Number(Atomics.load(i64, 5));
    const bootVirtual = Number(Atomics.load(i64, 4));
    const vNow = virtualNow();
    const realElapsedMs = Math.max(1, realNow - bootReal);
    const virtualElapsedMs = Math.max(0, vNow - bootVirtual);
    return {
        mode,
        scale: snap.scale,
        targetMaxScale: maxScale,
        active: Atomics.load(i32, 2) === 1,
        realNow,
        virtualNow: vNow,
        realElapsedMs,
        virtualElapsedMs,
        effectiveAvgScale: Number((virtualElapsedMs / realElapsedMs).toFixed(2))
    };
}

// Adaptive backpressure controller:
// - Deduplicates worker heartbeats by snapshot object identity so a single stale
//   lastWorkerSnapshot cannot compound scale cuts across multiple 500ms pacemaker ticks.
// - Coalesces sub-second worker heartbeats (e.g. virtual-time spot-contest outbox beats
//   at high scale) over a >=900ms real-time evaluation window so worker step cadence stays
//   bounded at <=1 Hz without dropping severe spikes.
// - Absorbs isolated 1-window moderate GC/planner blips while cutting immediately on
//   severe overload, main/DB saturation, or a stalled worker heartbeat.
function createAdaptiveController() {
    let lastWorkerSnapRef = null;
    let lastWorkerSnapRealMs = 0;
    let coordFirstSeenRealMs = 0;
    let consecutiveWorkerPressure = 0;
    let lastWorkerStepRealMs = 0;
    let lastMainBackoffRealMs = 0;
    let lastStaleBackoffRealMs = 0;
    let lastNoCoordStepRealMs = 0;
    let pendingWorkerBeats = 0;
    let pendingMaxElu = 0;
    let pendingMaxLag = 0;
    let pendingMaxInFlight = 0;
    let pendingOverdue = false;
    let pendingOverdueAgeMs = 0;

    const resetPendingWindow = () => {
        pendingWorkerBeats = 0;
        pendingMaxElu = 0;
        pendingMaxLag = 0;
        pendingMaxInFlight = 0;
        pendingOverdue = false;
        pendingOverdueAgeMs = 0;
    };

    const recordFreshBeat = (realNow, bp) => {
        lastWorkerSnapRef = bp.workerSnapRef;
        lastWorkerSnapRealMs = realNow;
        pendingWorkerBeats += 1;
        if (bp.workerElu > pendingMaxElu) pendingMaxElu = bp.workerElu;
        if (bp.workerLag > pendingMaxLag) pendingMaxLag = bp.workerLag;
        if (bp.inFlight > pendingMaxInFlight) pendingMaxInFlight = bp.inFlight;
        if (bp.queueHeadOverdue) {
            pendingOverdue = true;
            if (bp.queueHeadAgeMs > pendingOverdueAgeMs) pendingOverdueAgeMs = bp.queueHeadAgeMs;
        }
    };

    const backoff = (cur, factor, effectiveMin) => {
        const scaled = Number((cur * factor).toFixed(2));
        // Never jump scale upward during overload if cur is temporarily below effectiveMin,
        // while keeping returned scale >= 1.
        return cur < effectiveMin ? Math.max(1, Math.min(cur, scaled)) : Math.max(effectiveMin, scaled);
    };

    return {
        onEngage(realNow, bp) {
            coordFirstSeenRealMs = bp && bp.hasCoordinator ? realNow : 0;
            lastWorkerSnapRef = bp && bp.workerSnapRef ? bp.workerSnapRef : null;
            lastWorkerSnapRealMs = lastWorkerSnapRef ? realNow : 0;
            consecutiveWorkerPressure = 0;
            lastWorkerStepRealMs = 0;
            lastMainBackoffRealMs = 0;
            lastStaleBackoffRealMs = 0;
            lastNoCoordStepRealMs = realNow;
            resetPendingWindow();
        },
        onRealPlayers(realNow, bp) {
            consecutiveWorkerPressure = 0;
            resetPendingWindow();
            if (bp && bp.hasCoordinator && coordFirstSeenRealMs === 0) coordFirstSeenRealMs = realNow;
            if (bp && bp.workerSnapRef && bp.workerSnapRef !== lastWorkerSnapRef) {
                lastWorkerSnapRef = bp.workerSnapRef;
            }
            lastWorkerSnapRealMs = realNow;
        },
        step({ cur, effectiveMin, effectiveMax, realNow, bp }) {
            if (bp.hasCoordinator && coordFirstSeenRealMs === 0) {
                coordFirstSeenRealMs = realNow;
            }
            const workerSnapFresh = Boolean(bp.workerSnapRef && bp.workerSnapRef !== lastWorkerSnapRef);
            if (workerSnapFresh) {
                recordFreshBeat(realNow, bp);
            }

            if (cur > effectiveMax) {
                return effectiveMax;
            }

            const mainOverloaded = bp.mainElu > 0.72 || bp.dbPending > 16;
            if (mainOverloaded) {
                if (pendingWorkerBeats > 0 && (lastWorkerStepRealMs === 0 || (realNow - lastWorkerStepRealMs) >= 900)) {
                    const moderateOrSevere = pendingMaxElu > 0.76 || pendingMaxLag > 120
                        || pendingMaxInFlight >= 26 || (pendingOverdue && pendingOverdueAgeMs > 15000);
                    consecutiveWorkerPressure = moderateOrSevere ? Math.min(2, consecutiveWorkerPressure + 1) : 0;
                    lastWorkerStepRealMs = realNow;
                    resetPendingWindow();
                }
                if (lastMainBackoffRealMs === 0 || (realNow - lastMainBackoffRealMs) >= 1000) {
                    lastMainBackoffRealMs = realNow;
                    return backoff(cur, 0.85, effectiveMin);
                }
                return cur;
            }

            if (bp.hasCoordinator) {
                if (pendingWorkerBeats > 0 && (lastWorkerStepRealMs === 0 || (realNow - lastWorkerStepRealMs) >= 900)) {
                    const maxElu = pendingMaxElu;
                    const maxLag = pendingMaxLag;
                    const maxInFlight = pendingMaxInFlight;
                    const overdue = pendingOverdue;
                    const overdueAgeMs = pendingOverdueAgeMs;
                    lastWorkerStepRealMs = realNow;
                    resetPendingWindow();

                    const severeWorker = maxElu > 0.85 || maxLag > 250
                        || maxInFlight >= 26 || (overdue && overdueAgeMs > 15000);
                    const moderateWorker = maxElu > 0.76 || maxLag > 120;
                    if (severeWorker) {
                        consecutiveWorkerPressure = 0;
                        return backoff(cur, 0.82, effectiveMin);
                    }
                    if (moderateWorker) {
                        consecutiveWorkerPressure += 1;
                        if (consecutiveWorkerPressure >= 2) {
                            consecutiveWorkerPressure = 1;
                            return backoff(cur, 0.88, effectiveMin);
                        }
                        return cur;
                    }
                    consecutiveWorkerPressure = 0;
                    const headroom = !overdue && maxElu < 0.66 && bp.mainElu < 0.58
                        && bp.dbPending < 6 && maxLag < 80 && maxInFlight < 20;
                    if (headroom) {
                        const grown = Math.max(effectiveMin, Number((cur * 1.15).toFixed(2)));
                        return Math.min(effectiveMax, grown);
                    }
                    return cur;
                }
                const refReal = lastWorkerSnapRealMs > 0 ? lastWorkerSnapRealMs : coordFirstSeenRealMs;
                if (pendingWorkerBeats === 0 && refReal > 0 && (realNow - refReal) >= 4000
                    && (lastStaleBackoffRealMs === 0 || (realNow - lastStaleBackoffRealMs) >= 2000)) {
                    lastStaleBackoffRealMs = realNow;
                    consecutiveWorkerPressure = 0;
                    return backoff(cur, 0.80, effectiveMin);
                }
                return cur;
            }

            if (lastNoCoordStepRealMs === 0 || (realNow - lastNoCoordStepRealMs) >= 1000) {
                lastNoCoordStepRealMs = realNow;
                if (bp.mainElu < 0.58 && bp.dbPending < 6) {
                    const grown = Math.max(effectiveMin, Number((cur * 1.15).toFixed(2)));
                    return Math.min(effectiveMax, grown);
                }
            }
            return cur;
        }
    };
}

// Expose authentic unpatched clock for v2 RealClock / diagnostics.
globalThis.__L2_REAL_CLOCK = Object.freeze({
    now: RealDateNow,
    Date: RealDate,
    setTimeout: RealSetTimeout,
    clearTimeout: RealClearTimeout,
    setInterval: RealSetInterval,
    clearInterval: RealClearInterval,
    virtualNow,
    currentScale,
    setScale,
    getState,
    createAdaptiveController
});

// Patch Date via transparent Proxy so instanceof, prototype, structuredClone match native Date.
const VirtualDate = new Proxy(RealDate, {
    apply() {
        return new RealDate(virtualNow()).toString();
    },
    construct(target, args, newTarget) {
        if (args.length === 0) return Reflect.construct(target, [virtualNow()], newTarget === VirtualDate ? RealDate : newTarget);
        return Reflect.construct(target, args, newTarget === VirtualDate ? RealDate : newTarget);
    },
    get(target, prop, receiver) {
        if (prop === 'now') return virtualNow;
        return Reflect.get(target, prop, receiver);
    }
});
globalThis.Date = VirtualDate;

// Virtual timer handle supporting .ref(), .unref(), .hasRef(), .refresh(), clearTimeout/clearInterval.
// Start IDs in a disjoint high range so numeric native Node Timeout IDs never collide with activeTimers.
let nextTimerId = 1_000_000_000;
const activeTimers = new Map();
const traceEnabled = process.env.L2DEV_TIMESCALE_TRACE === '1';
let traceFires = 0;
let traceRearms = 0;
let traceCreated = 0;

if (traceEnabled) {
    const label = wt.isMainThread ? 'MAIN' : `W${wt.threadId}`;
    const traceIv = RealSetInterval(() => {
        if (traceFires > 0 || activeTimers.size > 0) {
            console.info(`WorldClockTrace[${label}] :: scale=${currentScale().toFixed(1)}x active=${activeTimers.size} created=${traceCreated} fires=${traceFires} rearms=${traceRearms}`);
            traceFires = 0;
            traceRearms = 0;
            traceCreated = 0;
        }
    }, 10000);
    if (typeof traceIv.unref === 'function') traceIv.unref();
}

class VirtualTimerHandle {
    constructor(kind, fn, delayMs, args) {
        this._id = nextTimerId++;
        this._kind = kind; // 'timeout' | 'interval'
        this._fn = fn;
        const parsedDelay = Number(delayMs);
        this._delayMs = Number.isFinite(parsedDelay) ? Math.max(0, parsedDelay) : 0;
        this._args = args;
        this._cleared = false;
        this._reffed = true;
        this._native = null;
        this._scheduleSeq = 0;
        this._targetVirtual = virtualNow() + this._delayMs;
        activeTimers.set(this._id, this);
        if (traceEnabled) traceCreated += 1;
        this._schedule();
    }

    _schedule() {
        if (this._cleared) return;
        if (this._native) {
            RealClearTimeout(this._native);
            this._native = null;
        }
        this._scheduleSeq += 1;
        const remainingVirtual = this._targetVirtual - virtualNow();
        let realDelay;
        if (remainingVirtual <= 0) {
            realDelay = 0;
        } else if (this._delayMs <= 10 && this._kind === 'timeout') {
            // Keep sub-10ms micro-yields unscaled.
            realDelay = Math.min(MAX_NODE_TIMEOUT_MS, remainingVirtual);
        } else {
            const s = currentScale();
            const floor = this._kind === 'interval' ? minIntervalFloorMs : 1;
            realDelay = Math.min(MAX_NODE_TIMEOUT_MS, Math.max(floor, Math.ceil(remainingVirtual / s)));
        }
        this._native = RealSetTimeout(() => this._onFire(), realDelay);
        if (!this._reffed && typeof this._native.unref === 'function') {
            this._native.unref();
        }
    }

    _onFire() {
        this._native = null;
        if (this._cleared) return;
        const nowV = virtualNow();
        if (nowV < this._targetVirtual) {
            // Scale slowed mid-flight or delay exceeded 2^31-1 cap: re-arm for remaining virtual ms.
            if (traceEnabled) traceRearms += 1;
            this._schedule();
            return;
        }
        if (traceEnabled) traceFires += 1;
        if (this._kind === 'timeout') {
            this._cleared = true;
            activeTimers.delete(this._id);
            this._fn(...this._args);
            return;
        }
        // Interval: advance virtual target cleanly (avoid burst storm if lagged).
        const step = Math.max(1, this._delayMs);
        this._targetVirtual = Math.max(nowV + 1, this._targetVirtual + step);
        const seqBefore = this._scheduleSeq;
        try {
            this._fn(...this._args);
        } finally {
            // Only re-schedule if callback did not clear or refresh() the timer.
            if (!this._cleared && this._scheduleSeq === seqBefore) this._schedule();
        }
    }

    unref() {
        this._reffed = false;
        if (this._native && typeof this._native.unref === 'function') this._native.unref();
        return this;
    }

    ref() {
        this._reffed = true;
        if (this._native && typeof this._native.ref === 'function') this._native.ref();
        return this;
    }

    hasRef() {
        return this._reffed;
    }

    refresh() {
        if (this._cleared) {
            this._cleared = false;
            activeTimers.set(this._id, this);
        }
        if (this._native) {
            RealClearTimeout(this._native);
            this._native = null;
        }
        this._targetVirtual = virtualNow() + this._delayMs;
        this._schedule();
        return this;
    }

    _rearm() {
        if (this._cleared || !this._native) return;
        RealClearTimeout(this._native);
        this._native = null;
        this._schedule();
    }

    _cancel() {
        if (this._cleared) return;
        this._cleared = true;
        activeTimers.delete(this._id);
        if (this._native) {
            RealClearTimeout(this._native);
            this._native = null;
        }
    }

    [Symbol.toPrimitive]() {
        return this._id;
    }
}

function rearmActiveTimers() {
    for (const handle of activeTimers.values()) {
        if (!handle._cleared && handle._native && handle._delayMs > 10) {
            handle._rearm();
        }
    }
}

if (!wt.isMainThread) {
    let seenScaleEpoch = Atomics.load(i32, 3);
    const epochWatcher = RealSetInterval(() => {
        const curEpoch = Atomics.load(i32, 3);
        if (curEpoch !== seenScaleEpoch) {
            seenScaleEpoch = curEpoch;
            rearmActiveTimers();
        }
    }, 250);
    if (typeof epochWatcher.unref === 'function') epochWatcher.unref();
}

globalThis.setTimeout = function virtualSetTimeout(fn, delay, ...args) {
    if (typeof fn !== 'function') return RealSetTimeout(fn, delay, ...args);
    return new VirtualTimerHandle('timeout', fn, delay, args);
};

globalThis.clearTimeout = function virtualClearTimeout(handle) {
    if (!handle) return;
    if (handle instanceof VirtualTimerHandle) return handle._cancel();
    if (typeof handle === 'number' && activeTimers.has(handle)) return activeTimers.get(handle)._cancel();
    return RealClearTimeout(handle);
};

globalThis.setInterval = function virtualSetInterval(fn, delay, ...args) {
    if (typeof fn !== 'function') return RealSetInterval(fn, delay, ...args);
    return new VirtualTimerHandle('interval', fn, Math.max(1, Number(delay) || 1), args);
};

globalThis.clearInterval = function virtualClearInterval(handle) {
    if (!handle) return;
    if (handle instanceof VirtualTimerHandle) return handle._cancel();
    if (typeof handle === 'number' && activeTimers.has(handle)) return activeTimers.get(handle)._cancel();
    return RealClearInterval(handle);
};

// Also scale node:timers/promises setTimeout (used in TradeMeetingService & BuffService).
try {
    const timersPromises = require('node:timers/promises');
    const realPromiseSetTimeout = timersPromises.setTimeout;
    timersPromises.setTimeout = function virtualPromiseSetTimeout(delay = 1, value, options) {
        const d = Math.max(0, Number(delay) || 0);
        const scaled = d <= 10 ? d : Math.max(1, Math.ceil(d / currentScale()));
        return realPromiseSetTimeout(scaled, value, options);
    };
} catch (_) { /* ignore */ }

// Main-thread pacemaker: boot grace + optional adaptive backpressure controller + periodic telemetry.
if (wt.isMainThread) {
    let pacemaker = null;
    // Always restore 1.0x immediately on shutdown signals and stop pacemaker so it cannot re-accelerate during drain.
    const snapToRealForShutdown = () => {
        shuttingDown = true;
        if (pacemaker) {
            RealClearInterval(pacemaker);
            pacemaker = null;
        }
        setScale(1);
    };
    const handleSignal = (sig, selfHandler) => {
        snapToRealForShutdown();
        // Do not swallow Node's default termination if no application handler is registered yet.
        if (process.listenerCount(sig) <= 1) {
            process.removeListener(sig, selfHandler);
            process.kill(process.pid, sig);
        }
    };
    const onSigTerm = () => handleSignal('SIGTERM', onSigTerm);
    const onSigInt = () => handleSignal('SIGINT', onSigInt);
    process.prependListener('SIGTERM', onSigTerm);
    process.prependListener('SIGINT', onSigInt);
    process.prependListener('disconnect', snapToRealForShutdown);
    process.prependListener('message', (msg) => {
        if (msg?.type === 'shutdown') snapToRealForShutdown();
    });

    let prevMainElu = performance.eventLoopUtilization();
    let lastLogReal = RealDateNow();
    const bootReal = RealDateNow();
    const adaptive = createAdaptiveController();

    const inspectBackpressure = () => {
        const curElu = performance.eventLoopUtilization();
        const deltaElu = performance.eventLoopUtilization(curElu, prevMainElu);
        prevMainElu = curElu;
        const mainElu = Number(deltaElu.utilization || 0);

        let hasCoordinator = false;
        let workerSnapRef = null;
        let workerElu = 0;
        let workerLag = 0;
        let queueHeadOverdue = false;
        let queueHeadAgeMs = 0;
        let inFlight = 0;
        let dbPending = 0;
        let realPlayers = 0;
        let activeSieges = 0;
        let ready = false;
        try {
            if (typeof globalThis.invoke === 'function') {
                const coord = globalThis.invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
                if (coord) {
                    hasCoordinator = true;
                    ready = Boolean(coord.ready && coord.snapshotsLoaded);
                    const rawSnap = coord.lastWorkerSnapshot;
                    if (rawSnap && typeof rawSnap === 'object'
                        && Number.isFinite(rawSnap.eventLoopUtilization)
                        && Number.isFinite(rawSnap.eventLoopLagMaxMs)) {
                        workerSnapRef = rawSnap;
                    }
                    const snap = workerSnapRef || {};
                    workerElu = Number(snap.eventLoopUtilization || 0);
                    workerLag = Number(snap.eventLoopLagMaxMs || 0);
                    queueHeadOverdue = Boolean(snap.queueHead?.overdue);
                    queueHeadAgeMs = Number(snap.queueHead?.ageMs || 0);
                    inFlight = Number(snap.inFlight || 0);
                }
                const db = globalThis.invoke('Database');
                if (db && typeof db.pending === 'function') dbPending = Number(db.pending() || 0);
                const pop = globalThis.invoke('GameServer/Bot/Population/PopulationService');
                if (pop && typeof pop.playerActivityProfile === 'function') {
                    realPlayers = Number(pop.playerActivityProfile()?.realPlayers || 0);
                }
                const siegeRt = globalThis.invoke('GameServer/Siege/Runtime');
                if (siegeRt && typeof siegeRt.enabled === 'function' && siegeRt.enabled()) {
                    const vNow = virtualNow();
                    for (let id = 1; id <= 9; id += 1) {
                        if (siegeRt.active(id)) {
                            activeSieges += 1;
                            continue;
                        }
                        const bf = typeof siegeRt.battlefield === 'function' ? siegeRt.battlefield(id) : null;
                        if (bf?.state) {
                            const hasCombatants = Object.keys(bf.state.botAttacks || {}).length > 0
                                || Object.keys(bf.state.registrations || {}).length > 0;
                            const assemblyLead = Number(bf.config?.botAssemblyLead) || (15 * 60000);
                            const remaining = Number(bf.state.startsAt || 0) - vNow;
                            if (hasCombatants && remaining >= 0 && remaining <= assemblyLead) {
                                activeSieges += 1;
                            }
                        }
                    }
                }
            }
        } catch (_) { /* modules not loaded yet */ }

        return { hasCoordinator, workerSnapRef, mainElu, workerElu, workerLag, queueHeadOverdue, queueHeadAgeMs, inFlight, dbPending, realPlayers, activeSieges, ready };
    };

    pacemaker = RealSetInterval(() => {
        if (shuttingDown) return;
        const realNow = RealDateNow();
        const bp = inspectBackpressure();
        const pastGrace = (realNow - bootReal) >= bootGraceMs;
        const isActive = Atomics.load(i32, 2) === 1;

        const effectiveMax = bp.activeSieges > 0 ? Math.min(maxScale, hotScaleCap) : maxScale;
        const effectiveMin = Math.min(minScale, effectiveMax);

        if (!isActive) {
            if ((bp.ready || immediateEngage) && pastGrace) {
                Atomics.store(i32, 2, 1);
                const startScale = bp.realPlayers > 0
                    ? 1
                    : mode === 'adaptive'
                        ? Math.min(effectiveMax, Math.max(effectiveMin, Math.min(rawScale || 4, 4)))
                        : Math.min(rawScale, effectiveMax);
                setScale(startScale);
                adaptive.onEngage(realNow, bp);
                console.info(`WorldClock :: engaged mode=${mode} scale=${startScale.toFixed(1)}x (max=${maxScale}x hotCap=${hotScaleCap}x) after ${realNow - bootReal}ms real boot`);
            }
            return;
        }

        if (bp.realPlayers > 0) {
            adaptive.onRealPlayers(realNow, bp);
            if (currentScale() > 1) {
                setScale(1);
                console.info(`WorldClock :: snapped to 1.0x (realPlayers=${bp.realPlayers})`);
            }
        } else if (mode === 'fixed') {
            const targetFixed = Math.min(rawScale, effectiveMax);
            if (Math.abs(currentScale() - targetFixed) >= 0.1) {
                setScale(targetFixed);
                console.info(`WorldClock :: set fixed scale=${targetFixed.toFixed(1)}x (realPlayers=0 activeSieges=${bp.activeSieges})`);
            }
        } else if (mode === 'adaptive') {
            const cur = currentScale();
            const next = adaptive.step({ cur, effectiveMin, effectiveMax, realNow, bp });
            if (next !== cur && (Math.abs(next - cur) >= 0.05 || cur > effectiveMax || next === effectiveMax || next === effectiveMin || next === 1)) {
                setScale(next);
            }
        }

        if (realNow - lastLogReal >= 15000) {
            lastLogReal = realNow;
            const st = getState();
            console.info(
                `WorldClock :: mode=${mode} scale=${st.scale.toFixed(1)}x avg=${st.effectiveAvgScale.toFixed(1)}x ` +
                `vUp=${(st.virtualElapsedMs / 60000).toFixed(1)}m rUp=${(st.realElapsedMs / 60000).toFixed(2)}m ` +
                `workerElu=${bp.workerElu.toFixed(2)} mainElu=${bp.mainElu.toFixed(2)} lag=${Math.round(bp.workerLag)}ms ` +
                `inFlight=${bp.inFlight} headAge=${Math.round(bp.queueHeadAgeMs / 1000)}s dbQ=${bp.dbPending} activeSieges=${bp.activeSieges}`
            );
        }
    }, 500);
    if (typeof pacemaker.unref === 'function') pacemaker.unref();
}
