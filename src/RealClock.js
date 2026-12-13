'use strict';

// Authentic unscaled wall-clock and timer primitives for real-CPU budgets,
// IPC timeouts, worker watchdogs, and event-loop lag monitors.
// At 1x (default), delegates directly to standard Date.now and Node timers so
// existing tests and production runs have zero behavioral change.
// Under virtual world-time acceleration (world-timescale-preload.js), reads
// globalThis.__L2_REAL_CLOCK so CPU slices and watchdogs stay on wall-clock time
// while simulation logic runs on the accelerated virtual clock.

function realClock() {
    return globalThis.__L2_REAL_CLOCK || null;
}

module.exports = {
    isAccelerated() {
        return Boolean(realClock());
    },
    scale() {
        const rc = realClock();
        return rc ? Math.max(1, Number(rc.currentScale?.()) || 1) : 1;
    },
    now() {
        const rc = realClock();
        return rc ? rc.now() : Date.now();
    },
    setTimeout(fn, delay, ...args) {
        const rc = realClock();
        return rc ? rc.setTimeout(fn, delay, ...args) : globalThis.setTimeout(fn, delay, ...args);
    },
    clearTimeout(handle) {
        const rc = realClock();
        return rc ? rc.clearTimeout(handle) : globalThis.clearTimeout(handle);
    },
    setInterval(fn, delay, ...args) {
        const rc = realClock();
        return rc ? rc.setInterval(fn, delay, ...args) : globalThis.setInterval(fn, delay, ...args);
    },
    clearInterval(handle) {
        const rc = realClock();
        return rc ? rc.clearInterval(handle) : globalThis.clearInterval(handle);
    }
};
