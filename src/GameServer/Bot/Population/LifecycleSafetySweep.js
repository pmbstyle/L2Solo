const DiagnosticConfig = require('./PopulationConfig');
const { performance } = require('perf_hooks');
const { randomUUID } = require('crypto');
const Protocol = require('./ColdSimulationProtocol');
const { PAGE_BYTES } = require('./ColdMessagePages');
const addon = require('../../../NativeAddon').createRequiredLoader(['BotPopAoSafetySweep'])();
const INTERVAL_MS = 30 * 60000;

class LifecycleSafetySweep {
    constructor(options = {}) {
        for (const key of ['readPage', 'readCurrent', 'cachedState', 'active', 'admit', 'complete', 'onError', 'now']) {
            if (typeof options[key] !== 'function') throw new TypeError(`lifecycle safety requires ${key}`);
        }
        for (const key of ['current', 'excluded', 'canRepair', 'projection', 'request', 'poll', 'cancel']) {
            if (typeof options.cold?.[key] !== 'function') throw new TypeError(`lifecycle safety requires cold.${key}`);
        }
        Object.assign(this, options);
        this.retryMs = Math.max(50, Number(options.retryMs) || 1000);
        this.budgetMs = Math.max(1, Number(options.budgetMs) || 12);
        this._native = new addon.BotPopAoSafetySweep(this.retryMs, this.budgetMs, PAGE_BYTES, randomUUID());
        this.inFlight = null;
        this._running = false; this._hasCycle = false; this._waiting = false; this._nextAt = 0; this._retryAt = 0;
        this._page = null; this._coldRows = null; this._edges = null; this._repairIndex = 0; this._worker = null;
    }

    get running() { return this._running; }
    get nextAt() { return this._nextAt; }
    get cycle() {
        if (!this._hasCycle) return null;
        const s = this._native.snapshot();
        return s.phase == null ? null : { cursor: s.cursor ?? null, phase: s.phase, waiting: s.waiting };
    }
    get metrics() { return this._native.metrics(); }
    _active() { return Boolean(this.active()); }
    _reg() { return Boolean(this.registry?.started); }

    start(registry) {
        if (this._running) return false;
        if (!registry?.started || typeof registry.subscribeTicks !== 'function' || !this.active()) return false;
        this.registry = registry;
        const now = Number(this.now());
        this._native.start(now);
        this._running = true; this._nextAt = now + INTERVAL_MS;
        try { this.unsubscribe = registry.subscribeTicks(timestamp => this.pulse(timestamp)); }
        catch (error) { this._native.rollbackStart(); this._running = false; throw error; }
        return true;
    }

    stop() {
        if (!this._running || !this._native.stop()) return false;
        this._running = false; this._hasCycle = false; this._waiting = false; this._retryAt = 0;
        this.unsubscribe?.(); this.unsubscribe = null;
        this.cold.cancel();
        this._page = null; this._coldRows = null; this._edges = null; this._worker = null;
        return true;
    }

    current(cycleGen) { return this._native.isCurrent(cycleGen, this._active(), this._reg()); }

    workerCurrent(expected) {
        const actual = this.cold.current();
        return !!expected && actual?.ready === true && actual.worker === expected.worker && actual.epoch === expected.epoch;
    }

    eligible(row) {
        const checkpoint = Protocol.safetyCheckpoint(row);
        if (!checkpoint || !['cold', 'hot'].includes(checkpoint.phase)) return null;
        const state = this.cachedState(checkpoint.characterId);
        if (!state || !Protocol.sameSafetyCheckpoint(checkpoint, Protocol.safetyCheckpoint(state))) return null;
        if (checkpoint.phase === 'cold' && this.cold.excluded(checkpoint.characterId)) return null;
        return checkpoint;
    }

    pulse(timestamp = this.now()) {
        if (!this._running) return;
        const active = this._active(), reg = this._reg();
        if (!active || !reg) { this.stop(); return; }
        this.cold.poll(timestamp);
        if (this.inFlight || this._waiting || timestamp < this._retryAt) return;
        if (!this._hasCycle && timestamp < this._nextAt) return;
        const gate = this._native.pulseBegin(Number(timestamp), active, reg, false, this.repairTotals?.() || [0, 0, 0]);
        if (gate.action !== 'admit') {
            if (gate.action === 'stop') { this._running = false; this._hasCycle = false; this._waiting = false; this._retryAt = 0; }
            return;
        }
        this._hasCycle = true;
        const lease = this.admit();
        if (!lease) return;
        const cycleGen = gate.generation, started = performance.now(), token = {};
        this.inFlight = token;
        Promise.resolve().then(() => this.step(cycleGen, started + gate.budgetMs)).catch(error => {
            const now = Number(this.now());
            if (this._native.onStepError(cycleGen, this._active(), this._reg(), now, Boolean(DiagnosticConfig.developerDiagnostics))) {
                this._retryAt = now + this.retryMs;
                this.onError(error);
            }
        }).finally(() => {
            this.complete(lease, { durationMs: performance.now() - started });
            if (this.inFlight === token) this.inFlight = null;
        });
    }

    async step(cycleGen, deadline) {
        const active = this._active(), reg = this._reg(), diag = Boolean(DiagnosticConfig.developerDiagnostics);
        const phase = this._native.stepPhase(cycleGen, active, reg);
        if (phase == null) return;
        if (phase === 'read') {
            const cursor = this._native.readCursor(cycleGen, active, reg);
            const page = await this.readPage({ ...cursor, limit: 64 });
            if (!this.current(cycleGen)) return;
            if (!Array.isArray(page?.rows) || page.rows.length > 64 || !page.cursor || typeof page.done !== 'boolean') {
                throw new Error('invalid lifecycle safety page');
            }
            this._page = page;
            this._native.onPageRead(cycleGen, this._active(), this._reg(), page.rows.length, Number(page.cursor.afterId),
                page.cursor.highWaterId != null ? Number(page.cursor.highWaterId) : undefined, page.done, diag);
            return;
        }
        if (phase === 'probe') {
            const rows = []; let deferred = 0;
            for (const native of this._page.rows) {
                const cp = this.eligible(native);
                if (!cp) deferred++;
                else if (cp.phase === 'cold') rows.push(cp);
            }
            this._coldRows = rows;
            this._native.onProbe(cycleGen, active, reg, deferred, diag);
            return;
        }
        if (phase === 'presence') {
            const worker = this.cold.current();
            if (!this._coldRows.length || worker?.ready !== true) { this.finishPage(cycleGen); return; }
            this.request(cycleGen, 'presence', this._coldRows, worker, reply => {
                const baseBytes = Protocol.byteLength(Protocol.envelope('worker_repair_request', worker.epoch, { rows: [] })) + 256;
                const receipts = [];
                for (const r of reply.results || []) {
                    const cp = Protocol.safetyCheckpoint(r?.checkpoint);
                    if (!cp || !Number.isSafeInteger(r.workerVersion) || r.workerVersion < 0) continue;
                    receipts.push({
                        characterId: Number(r.characterId), checkpoint: cp, workerVersion: r.workerVersion,
                        uncoveredReason: r.normal?.status === 'uncovered' && typeof r.normal.reason === 'string' ? r.normal.reason : undefined
                    });
                }
                this._edges = []; this._repairIndex = 0;
                this._native.onPresenceReply(cycleGen, this._active(), this._reg(), String(worker.epoch), baseBytes, receipts);
            });
            return;
        }
        if (phase === 'review') {
            if (!this.workerCurrent(this._worker)) { this._native.resetToProbe(cycleGen, active, reg); return; }
            if (performance.now() >= deadline) return;
            const startIdx = this._native.reviewIndex(cycleGen, active, reg), candidates = [];
            let scanEnd = startIdx;
            for (; scanEnd < this._page.rows.length && performance.now() < deadline; scanEnd++) {
                const cp = this.eligible(this._page.rows[scanEnd]);
                if (cp && cp.phase === 'cold') candidates.push({ rowIndex: scanEnd, checkpoint: cp });
            }
            const actions = candidates.length ? (this._native.reviewBatch(cycleGen, active, reg, candidates) || []) : [];
            let nextIdx = scanEnd;
            for (let i = 0; i < actions.length; i++) {
                const act = actions[i];
                if (performance.now() >= deadline) { nextIdx = act.rowIndex; break; }
                let edge = { kind: act.kind, checkpoint: act.checkpoint, expectedWorkerVersion: act.expectedWorkerVersion };
                if (act.kind === 'state') {
                    if (!this.cold.canRepair(act.checkpoint)) { this._native.recordDeferred(cycleGen, this._active(), this._reg(), diag); continue; }
                    const projected = this.cold.projection(act.checkpoint.characterId, act.checkpoint);
                    if (!projected?.entry) { this._native.recordDeferred(cycleGen, this._active(), this._reg(), diag); continue; }
                    edge = { ...edge, entry: projected.entry };
                }
                const edgeId = this._native.commitReviewEdge(
                    cycleGen, this._active(), this._reg(), act.kind, act.checkpoint,
                    act.expectedWorkerVersion, Number(Protocol.byteLength([edge]) - 2), diag
                );
                if (edgeId != null) this._edges.push({ edgeId, ...edge });
            }
            this._native.endReviewSlice(cycleGen, this._active(), this._reg(), nextIdx);
            return;
        }
        if (phase === 'repair') {
            if (!this.workerCurrent(this._worker)) { this._native.resetToProbe(cycleGen, active, reg); return; }
            const edge = this._edges[this._repairIndex];
            if (!edge) { this.finishPage(cycleGen); return; }
            if (!this.edgeCurrent(edge)) { this._repairIndex++; return; }
            const native = await this.readCurrent(edge.checkpoint);
            if (!this.current(cycleGen) || !this.workerCurrent(this._worker)) return;
            if (!Protocol.sameSafetyCheckpoint(edge.checkpoint, Protocol.safetyCheckpoint(native)) || !this.edgeCurrent(edge)) {
                this._native.recordDeferred(cycleGen, this._active(), this._reg(), diag);
                this._repairIndex++;
                return;
            }
            if (edge.kind === 'state') this._native.recordStateRepairAttempt(cycleGen, this._active(), this._reg(), diag);
            this.request(cycleGen, 'repair', [edge], this._worker, () => { this._repairIndex++; });
        }
    }

    edgeCurrent(edge) {
        return !!this.eligible(edge.checkpoint) && this.cold.canRepair(edge.checkpoint)
            && (edge.kind !== 'state'
                || this.cold.projection(edge.checkpoint.characterId, edge.checkpoint)?.entry?.state === edge.entry.state);
    }

    request(cycleGen, kind, rows, worker, accepted) {
        this._worker = worker;
        if (this._native.beginRequest(cycleGen, this._active(), this._reg(), String(worker.epoch))) this._waiting = true;
        let requested;
        try {
            requested = this.current(cycleGen) && this.workerCurrent(worker)
                ? this.cold.request(kind, rows, worker) : { ok: false, results: [] };
        } catch (error) { requested = Promise.reject(error); }
        Promise.resolve(requested).then(reply => {
            const workerMatches = this.workerCurrent(worker), replyOk = Boolean(reply?.ok);
            const retryNow = (!workerMatches || !replyOk) ? Number(this.now()) : 0;
            const out = this._native.onRequestOk(cycleGen, this._active(), this._reg(), workerMatches, replyOk, retryNow);
            if (out === 'accepted') accepted(reply);
            else if (out === 'retry') this._retryAt = retryNow + this.retryMs;
        }).catch(error => {
            const retryNow = Number(this.now());
            if (this._native.onRequestError(cycleGen, this._active(), this._reg(), retryNow, Boolean(DiagnosticConfig.developerDiagnostics))) {
                this._retryAt = retryNow + this.retryMs;
                this.onError(error);
            }
        }).finally(() => { if (this._native.endRequest(cycleGen, this._active(), this._reg())) this._waiting = false; });
    }

    finishPage(cycleGen) {
        const res = this._native.finishPage(cycleGen, this._active(), this._reg(), this.repairTotals?.() || [0, 0, 0], Boolean(DiagnosticConfig.developerDiagnostics));
        if (res == null) return;
        if (res.done) {
            this._hasCycle = false; this._waiting = false; this._retryAt = 0;
            if (res.nextAt != null) this._nextAt = res.nextAt;
            this.onFinished?.(res.deltas);
            this._page = null; this._coldRows = null; this._edges = null;
        } else {
            this._page = null; this._edges = null;
        }
    }

    snapshot() {
        const s = this._native.snapshot();
        return {
            running: s.running, nextAt: s.nextAt, cursor: s.cursor ?? null, phase: s.phase ?? null, waiting: s.waiting,
            ...(DiagnosticConfig.developerDiagnostics ? s.metrics : { diagnosticsEnabled: false })
        };
    }
}

module.exports = { LifecycleSafetySweep, INTERVAL_MS };
