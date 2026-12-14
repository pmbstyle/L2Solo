const DiagnosticConfig = require('./PopulationConfig');
const addon = require('../../../NativeAddon').createRequiredLoader(['BotPopPsJobRegistry'])();
let activeRegistry = null;
const STOPPED_BEFORE_START = Symbol('stopped_before_start');
const finiteNumber = (v, fb = 0) => { const n = Number(v); return Number.isFinite(n) ? n : fb; };

class Registry {
    constructor(options = {}) {
        this._core = new addon.BotPopPsJobRegistry(finiteNumber(options.tickMs, 250));
        this.tickMs = this._core.tickMs();
        this.now = typeof options.now === 'function' ? options.now : Date.now;
        this.setInterval = typeof options.setInterval === 'function' ? options.setInterval : global.setInterval;
        this.clearInterval = typeof options.clearInterval === 'function' ? options.clearInterval : global.clearInterval;
        this.onError = typeof options.onError === 'function' ? options.onError : () => {};
        this.jobs = new Map();
        this.tickSubscribers = new Set();
        this.deadlineTokens = new Map();
        this.deadlineById = new Map();
        this.timer = null;
        this.started = false;
        this.startedAt = 0;
    }

    get metrics() {
        const s = this._core.snapshot();
        return { ticks: s.ticks, due: s.due, started: s.started, completed: s.completed, skipped: s.skipped, deferred: s.deferred, coalesced: s.coalesced, errors: s.errors };
    }

    register(options = {}) {
        const name = String(options.name || '').trim();
        if (typeof options.run !== 'function') {
            if (this.started) throw new Error('background job registry is already started');
            if (!name) throw new Error('background job name is required');
            if (this.jobs.has(name)) throw new Error(`background job already registered: ${name}`);
            throw new Error(`background job run callback is required: ${name}`);
        }
        const intervalMs = Math.max(this.tickMs, Math.floor(finiteNumber(options.intervalMs, this.tickMs)));
        const offsetMs = Math.max(0, Math.floor(finiteNumber(options.offsetMs, 0)));
        this._core.register(name, intervalMs, offsetMs);
        this.jobs.set(name, { name, intervalMs, offsetMs, nextDueAt: 0, run: options.run, inFlight: false, completed: 0, promise: null });
        return this;
    }

    start(startedAt = this.now()) {
        if (!this._core.start(finiteNumber(startedAt, this.now()))) return this;
        this.started = true;
        this.startedAt = this._core.startedAt();
        for (const job of this.jobs.values()) job.nextDueAt = this.startedAt + job.offsetMs;
        this.tick(this.startedAt);
        if (!this.started) return this;
        this.timer = this.setInterval(() => this.tick(), this.tickMs);
        if (typeof this.timer?.unref === 'function') this.timer.unref();
        return this;
    }

    stop() {
        if (this.timer) this.clearInterval(this.timer);
        this.timer = null;
        this.started = false;
        this.deadlineTokens.clear();
        this.deadlineById.clear();
        this._core.stop();
    }

    armDeadline(key, dueAt, callback) {
        if (!Number.isSafeInteger(dueAt) || dueAt < 0 || typeof callback !== 'function') {
            throw new TypeError('invalid_background_deadline');
        }
        this.cancelDeadline(key);
        const tokenId = this._core.armDeadline(dueAt);
        const token = { key, dueAt, callback, tokenId };
        this.deadlineTokens.set(key, token);
        this.deadlineById.set(tokenId, token);
        return token;
    }

    cancelDeadline(key, expected = null) {
        const token = this.deadlineTokens.get(key);
        if (!token || expected && token !== expected) return false;
        this.deadlineTokens.delete(key);
        this.deadlineById.delete(token.tokenId);
        this._core.cancelDeadline(token.tokenId);
        return true;
    }

    subscribeTicks(listener) {
        if (typeof listener !== 'function') throw new TypeError('background tick listener is required');
        this.tickSubscribers.add(listener);
        return () => this.tickSubscribers.delete(listener);
    }

    tick(timestamp = this.now()) {
        if (!this.started) return;
        const now = Math.floor(finiteNumber(timestamp, this.now()));
        const diag = Boolean(DiagnosticConfig.developerDiagnostics);
        if (this._core.beginTick(now, diag)) {
            for (let inspected = 0; inspected < 64 && this.started; inspected++) {
                const tokenId = this._core.popDueDeadline(now);
                if (tokenId == null) break;
                const token = this.deadlineById.get(tokenId);
                if (!token) continue;
                this.deadlineTokens.delete(token.key);
                this.deadlineById.delete(tokenId);
                try { token.callback(now); }
                catch (error) { this._core.recordError(diag); this.onError('deadline', error); }
            }
        }
        for (const job of this.jobs.values()) {
            if (now >= job.nextDueAt) job.nextDueAt += (Math.floor((now - job.nextDueAt) / job.intervalMs) + 1) * job.intervalMs;
        }
        for (const name of this._core.collectDueJobs(now, diag)) {
            const job = this.jobs.get(name);
            job.inFlight = true;
            job.promise = Promise.resolve()
                .then(() => (this.started ? job.run() : STOPPED_BEFORE_START))
                .then((result) => {
                    if (result === STOPPED_BEFORE_START) {
                        this._core.finishJob(name, 0, false, this.now(), Boolean(DiagnosticConfig.developerDiagnostics));
                        return null;
                    }
                    const d = Boolean(DiagnosticConfig.developerDiagnostics);
                    if (d) job.completed += 1;
                    this._core.finishJob(name, 1, result?.skipped === true, this.now(), d);
                    return result;
                })
                .catch((error) => {
                    try { this.onError(name, error); }
                    finally { this._core.finishJob(name, 2, false, this.now(), Boolean(DiagnosticConfig.developerDiagnostics)); }
                    return null;
                })
                .finally(() => { job.inFlight = false; job.promise = null; });
        }
        for (const listener of [...this.tickSubscribers]) {
            if (!this.started) break;
            if (!this.tickSubscribers.has(listener)) continue;
            try { listener(now); } catch (error) {
                this._core.recordError(Boolean(DiagnosticConfig.developerDiagnostics));
                this.onError('tick_subscriber', error);
            }
        }
    }

    snapshot() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        const snap = this._core.snapshot();
        const jobs = Object.fromEntries(snap.jobs.map(({ name, ...rest }) => [name, rest]));
        return { ...snap, jobs };
    }
}

function create(options = {}) {
    activeRegistry = new Registry(options);
    return activeRegistry;
}

function snapshot() {
    return activeRegistry?.snapshot() || {
        running: false, startedAt: 0, tickMs: 0, registered: 0, inFlight: 0,
        ticks: 0, due: 0, started: 0, completed: 0, skipped: 0,
        deferred: 0, coalesced: 0, errors: 0, jobs: {}
    };
}

module.exports = { create, snapshot };
