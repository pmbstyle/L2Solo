'use strict';
const { randomUUID } = require('crypto');
const Protocol = require('./ColdSimulationProtocol');

const addon = require('../../../NativeAddon').createRequiredLoader(['botColdSafetyValidateConfig', 'BotColdSafetyState'])();
const refused = (reason) => ({ ok: false, results: [], reason });
const str = (v) => (typeof v === 'string' ? v : undefined);
const num = (v) => (typeof v === 'number' ? v : NaN);
const cpNum = (v) => (v === undefined || v === null ? 0 : (typeof v !== 'number' && (typeof v !== 'string' || !v.trim())) ? NaN : Number(v));

function packCheckpoint(raw) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
    const n = raw.simulation !== undefined;
    return {
        characterId: cpNum(raw.characterId), phase: str(raw.phase), activity: str(raw.activity),
        simulationRevision: cpNum(n ? raw.simulation?.revision : raw.simulationRevision),
        activityStartedAt: cpNum(n ? raw.timing?.activityStartedAt : raw.activityStartedAt),
        nextResolveAt: cpNum(n ? raw.timing?.nextResolveAt : raw.nextResolveAt),
        lastResolvedAt: cpNum(n ? raw.timing?.lastResolvedAt : raw.lastResolvedAt),
        lastHotAt: cpNum(n ? raw.timing?.lastHotAt : raw.lastHotAt),
        updatedAt: cpNum(raw.updatedAt)
    };
}

class ColdSafetyTransport {
    constructor({ worker, epoch, post, isCurrent, onTotals, now, timeoutMs } = {}) {
        if (!worker || typeof worker.on !== 'function' || (typeof worker.off !== 'function' && typeof worker.removeListener !== 'function')) {
            throw new TypeError('invalid_safety_worker');
        }
        const cfgErr = addon.botColdSafetyValidateConfig(typeof epoch === 'string', str(epoch) || '', num(timeoutMs));
        if (cfgErr === 'invalid_safety_epoch') throw new TypeError(cfgErr);
        for (const provider of [post, isCurrent, onTotals, now]) {
            if (typeof provider !== 'function') throw new TypeError('invalid_safety_provider');
        }
        if (cfgErr) throw new TypeError(cfgErr);
        this.worker = worker; this.epoch = epoch; this.post = post;
        this.isCurrent = isCurrent; this.onTotals = onTotals; this.now = now; this.timeoutMs = timeoutMs;
        this.state = new addon.BotColdSafetyState(epoch, `safety:${randomUUID()}`, timeoutMs);
        this.pending = null; this.disposed = false;
        this.listener = (message) => this.accept(message);
        this.removeListener = (worker.off || worker.removeListener).bind(worker);
        worker.on('message', this.listener);
    }

    current() {
        if (this.disposed) return false;
        try { return this.isCurrent(this.worker, this.epoch) === true; } catch { return false; }
    }

    finish(pending, result) {
        if (this.pending !== pending) return false;
        this.pending = null; pending.resolve(result); return true;
    }

    readNow() {
        try { const ts = this.now(); return [typeof ts === 'number', ts]; } catch { return [false, NaN]; }
    }

    request(kind, rows) {
        const prep = this.state.prepareRequest(str(kind) || '', Array.isArray(rows), Array.isArray(rows) ? rows.length : 0, this.current());
        if (prep.stalePending && this.pending) this.finish(this.pending, refused('stale'));
        if (!prep.ok) return Promise.resolve(refused(prep.reason));

        const message = Protocol.envelope(prep.wireType, this.epoch, { rows }, prep.msgId);
        const valid = Protocol.validateEnvelope(message, 'main', { workerEpoch: this.epoch });
        if (!valid.ok) return Promise.resolve(refused(valid.reason));

        const packedRows = rows.map((row) => {
            const cp = kind === 'presence' ? row : row?.checkpoint;
            return { rawCharacterId: num(cp?.characterId), checkpoint: packCheckpoint(cp), edgeId: str(row?.edgeId), repairKind: str(row?.kind) };
        });
        const [nowOk, ts] = this.readNow();
        const err = this.state.commitRequest(prep.msgId, kind, packedRows, nowOk, nowOk ? ts : NaN);
        if (err) return Promise.resolve(refused(err));

        return new Promise((resolve) => {
            const pending = { msgId: prep.msgId, resolve };
            this.pending = pending;
            try {
                const posted = this.post(message.type, message.payload, prep.msgId);
                if (posted !== prep.msgId && posted !== true && this.state.checkPost(prep.msgId, false)) this.finish(pending, refused('post_failed'));
            } catch {
                if (this.state.checkPost(prep.msgId, false)) this.finish(pending, refused('post_failed'));
            }
        });
    }

    accept(message) {
        const pending = this.pending;
        if (!pending) return;
        const hdr = this.state.onMessageHeader(str(message?.type), str(message?.workerEpoch), str(message?.msgId), str(message?.payload?.msgId), this.current());
        if (hdr.action === 'ignore') return;
        if (hdr.action === 'refuse') { this.finish(pending, refused(hdr.reason)); return; }

        const [nowOk, ts] = this.readNow();
        if (!nowOk || !Number.isFinite(ts)) {
            this.state.failPending(pending.msgId);
            this.finish(pending, refused('invalid_clock'));
            return;
        }
        const timedOut = this.state.pulse(ts, true);
        if (timedOut) {
            this.finish(pending, refused(timedOut));
            return;
        }
        try {
            const valid = Protocol.validateEnvelope(message, 'worker', { workerEpoch: this.epoch });
            const raw = message?.payload?.results, totals = message?.payload?.safety;
            const packedResults = Array.isArray(raw) ? raw.map((r) => ({
                characterId: num(r?.characterId), workerVersion: num(r?.workerVersion), checkpoint: packCheckpoint(r?.checkpoint),
                observedIsNull: r?.observedCheckpoint === null, observedCheckpoint: packCheckpoint(r?.observedCheckpoint),
                normalStatus: str(r?.normal?.status), normalReasonIsString: typeof r?.normal?.reason === 'string',
                edgeId: str(r?.edgeId), repairKind: str(r?.kind), status: str(r?.status), reasonIsString: typeof r?.reason === 'string'
            })) : [];
            const status = this.state.verifyAck(pending.msgId, nowOk, ts, valid.ok, Array.isArray(raw), packedResults,
                Boolean(totals && typeof totals === 'object' && !Array.isArray(totals)),
                { stateRepairs: num(totals?.stateRepairs), coverageRepairs: num(totals?.coverageRepairs), orphanRepairs: num(totals?.orphanRepairs) });
            if (status !== 'ok') { if (status !== 'none') this.finish(pending, refused(status)); return; }
            this.onTotals(this.epoch, totals);
        } catch {
            this.state.failPending(pending.msgId); this.finish(pending, refused('invalid_ack')); return;
        }
        if (this.state.completePending(pending.msgId)) this.finish(pending, { ok: true, results: message.payload.results });
    }

    pulse(timestamp) {
        if (!this.pending) return false;
        const reason = this.state.pulse(num(timestamp), this.current());
        return reason ? this.finish(this.pending, refused(reason)) : false;
    }

    dispose() {
        if (this.disposed) return;
        this.disposed = true;
        if (this.state.dispose() && this.pending) this.finish(this.pending, refused('disposed'));
        this.removeListener('message', this.listener);
    }
}

module.exports = ColdSafetyTransport;
