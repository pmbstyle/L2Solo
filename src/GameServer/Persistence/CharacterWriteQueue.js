'use strict';

// Hot character write coalescing + non-blocking Rust `l2-persist-core` O_APPEND WAL.
// Rust (`NativeHotCharacterJournal`) owns pending/in-flight coalescing, failure merge,
// LSN watermark tracking, and background `fdatasync` WAL durability; this module only
// schedules timers and coordinates SQLite CQRS projection batches.

const Database = invoke('Database');
const FailureLog = invoke('FailureLog');
const PersistNative = require('../../PersistNative');

const WAL_COMMIT_INTERVAL_MS = 50;
const SQLITE_FLUSH_INTERVAL_MS = 2500;

const journal = PersistNative.createHotCharacterJournal();
// Live handles to snapshots/watermarks currently waiting inside Database's SQLite queue
// so `applyInJob` and `drainSyncInTransaction` clear both fields and watermarks in place.
const inQueueStates = new Map();
let walTimer = null;
let flushTimer = null;
let flushing = Promise.resolve();

function schedule() {
    if (!walTimer && journal.isWalAttached()) {
        walTimer = setTimeout(() => {
            walTimer = null;
            commitWal(false);
            if (journal.walDirtyCount() > 0 && journal.isWalAttached() && !journal.isWalFaulted()) {
                schedule();
            }
        }, WAL_COMMIT_INTERVAL_MS);
        walTimer.unref?.();
    }
    if (!flushTimer) {
        flushTimer = setTimeout(() => {
            flushTimer = null;
            flushAll().catch((error) => { if (!error.failed) FailureLog.note('db.buffered_character_flush', error); });
        }, SQLITE_FLUSH_INTERVAL_MS);
        flushTimer.unref?.();
    }
}

function commitWal(waitDurable = false) {
    if (!journal.isWalAttached() || journal.isWalFaulted()) return 0;
    try {
        return journal.commitWal(!!waitDurable);
    } catch (error) {
        FailureLog.note('db.hot_wal_commit', error);
        return 0;
    }
}

function valueFault(error) {
    return error instanceof TypeError || (Number(error?.errcode) & 0xff) === 19; // SQLITE_CONSTRAINT
}

function classifyFailures(failed) {
    const retryIds = [];
    for (const [id, error] of failed) {
        if (valueFault(error)) {
            FailureLog.note('db.buffered_character_dropped', error);
            continue;
        }
        FailureLog.note('db.buffered_character_retry', error);
        retryIds.push(id);
    }
    return retryIds;
}

function clearLiveHandle(handle) {
    if (!handle) return;
    handle.state.character = {};
    handle.state.items = {};
    handle.env.lastWalSeq = 0;
    handle.env.firstWalSeq = 0;
    if (handle.walSeqs) handle.walSeqs[handle.index] = 0;
    if (handle.singleMeta) handle.singleMeta.walSeq = 0;
}

function clearAllQueuedStates() {
    for (const liveByChar of inQueueStates.values()) {
        for (const handle of liveByChar.values()) clearLiveHandle(handle);
    }
    inQueueStates.clear();
}

function runFlush(flushId, execute) {
    const result = flushing.then(() => {
        const envelopes = journal.snapshotFlush(flushId);
        if (!envelopes.length) {
            journal.finishFlush(flushId, []);
            return [];
        }
        const walSeqs = envelopes.map((env) => env.lastWalSeq);
        const liveByChar = new Map();
        envelopes.forEach((env, index) => {
            liveByChar.set(env.characterId, { state: env.state, env, walSeqs, index, singleMeta: null });
        });
        inQueueStates.set(flushId, liveByChar);
        let committedGlobalSeq = 0;
        const resolveSafeGlobalSeq = () => {
            committedGlobalSeq = journal.safeGlobalSeqForFlush(flushId);
            return committedGlobalSeq;
        };
        const resetCommittedGlobalSeq = () => {
            committedGlobalSeq = 0;
        };
        return Promise.resolve(execute(envelopes, walSeqs, liveByChar, resolveSafeGlobalSeq, resetCommittedGlobalSeq)).then((value) => {
            inQueueStates.delete(flushId);
            journal.finishFlush(flushId, []);
            if (committedGlobalSeq > 0 && journal.isWalAttached() && !journal.isWalFaulted()) {
                try { journal.compactWal(committedGlobalSeq, false); } catch (_) { /* next flush retries */ }
            }
            return value;
        }, (error) => {
            inQueueStates.delete(flushId);
            const failed = error.failed || envelopes.map((env) => [env.characterId, error]);
            const retryIds = classifyFailures(failed);
            if (journal.finishFlush(flushId, retryIds)) schedule();
            throw error;
        });
    });
    flushing = result.catch(() => null);
    return result;
}

function isEmptyState(state) {
    return !state || (Object.keys(state.character || {}).length === 0 && Object.keys(state.items || {}).length === 0);
}

function applyOne(env, handle = null) {
    if (isEmptyState(env.state)) {
        return Promise.resolve({ characterId: env.characterId, fields: 0, items: 0 });
    }
    if (env.lastWalSeq > 0) {
        const meta = { walSeq: env.lastWalSeq };
        if (handle) handle.singleMeta = meta;
        return Database.applyBufferedCharacterState(env.characterId, env.state, meta);
    }
    return Database.applyBufferedCharacterState(env.characterId, env.state);
}

async function applyEach(envelopes, liveByChar) {
    const results = await Promise.allSettled(envelopes.map((env) => applyOne(env, liveByChar?.get(env.characterId))));
    const failed = [];
    results.forEach((res, idx) => {
        if (res.status === 'rejected') failed.push([envelopes[idx].characterId, res.reason]);
    });
    if (!failed.length) return results.map((res) => res.value);
    const first = failed[0][1];
    throw Object.assign(new Error(`buffered write failed for ${failed.length} of ${envelopes.length} characters: ${first?.message || first}`), { failed });
}

function flushCharacter(characterId) {
    if (!Database.isReady()) {
        schedule();
        return flushing;
    }
    const id = Number(characterId || 0);
    const flushId = journal.takeCharacter(id);
    if (flushId === null) return journal.hasInFlight(id) ? flushing.then(() => flushCharacter(id)) : flushing;
    return runFlush(flushId, ([env], _walSeqs, liveByChar) => applyOne(env, liveByChar.get(env.characterId)));
}

function flushAll() {
    if (!Database.isReady()) {
        schedule();
        return flushing;
    }
    const flushId = journal.takeAll();
    if (flushId === null) return flushing;
    return runFlush(flushId, (envelopes, walSeqs, liveByChar, getSafeGlobalWalSeq, resetCommittedGlobalSeq) => {
        const entries = envelopes.map((env) => [env.characterId, env.state]);
        const hasWal = walSeqs.some((seq) => seq > 0);
        const batchCall = hasWal
            ? Database.applyBufferedCharacterStates(entries, { getSafeGlobalWalSeq, walSeqs })
            : Database.applyBufferedCharacterStates(entries);
        return batchCall.catch(() => {
            resetCommittedGlobalSeq();
            return applyEach(envelopes, liveByChar);
        });
    });
}

function applyInJob(characterId, apply) {
    const id = Number(characterId || 0);
    const env = journal.takeForJob(id);
    if (!env) return;
    for (const liveByChar of inQueueStates.values()) {
        clearLiveHandle(liveByChar.get(id));
    }
    try {
        apply(env.state, env.lastWalSeq);
    } catch (error) {
        const retryIds = classifyFailures([[id, error]]);
        if (retryIds.length && journal.restoreJobDelta(id, env.state, env.firstWalSeq, env.lastWalSeq)) schedule();
        throw error;
    }
}

function drainSyncInTransaction(applyBatch, applySingle) {
    if (walTimer) { clearTimeout(walTimer); walTimer = null; }
    if (flushTimer) { clearTimeout(flushTimer); flushTimer = null; }
    clearAllQueuedStates();
    const { deltas, maxWalSeq } = journal.drainAllForClose();
    if (!deltas.length) return 0;
    try {
        applyBatch(deltas, maxWalSeq);
        return maxWalSeq;
    } catch (_) {
        const failed = [];
        for (const env of deltas) {
            try {
                applySingle(env);
            } catch (error) {
                failed.push([env.characterId, error]);
            }
        }
        if (failed.length) classifyFailures(failed);
        return 0;
    }
}

function attachWal(dir, worldToken, startSeq = 0) {
    journal.attachWal(dir, worldToken, startSeq);
    if (journal.walDirtyCount() > 0) schedule();
}

function detachWal(compactThroughSeq = null, clearState = true) {
    if (walTimer) { clearTimeout(walTimer); walTimer = null; }
    if (flushTimer) { clearTimeout(flushTimer); flushTimer = null; }
    if (clearState) {
        clearAllQueuedStates();
        journal.clearPending();
    }
    journal.detachWal(compactThroughSeq === null || compactThroughSeq === undefined ? undefined : compactThroughSeq);
}

Database.registerCharacterWriteFlush?.(flushCharacter, applyInJob, {
    attachWal,
    detachWal,
    drainSyncInTransaction,
    hasUnsavedWork: () => journal.pendingCount() > 0 || journal.inFlightCount() > 0,
    pendingCount: () => journal.pendingCount()
});

module.exports = {
    itemAmount(characterId, id, amount) {
        if (!Number(characterId) || !Number(id)) return;
        const normalized = (amount === null || amount === undefined || amount === '') ? null : Number(amount);
        journal.recordItemAmount(Number(characterId), Number(id), normalized);
        schedule();
    },
    experience(characterId, level, exp, sp) {
        if (!Number(characterId)) return;
        journal.recordExperience(Number(characterId), level, exp, sp);
        schedule();
    },
    location(characterId, coords = {}) {
        if (!Number(characterId)) return;
        journal.recordLocation(Number(characterId), coords.locX, coords.locY, coords.locZ, coords.head ?? -1);
        schedule();
    },
    vitals(characterId, hp, maxHp, mp, maxMp) {
        if (!Number(characterId)) return;
        journal.recordVitals(Number(characterId), hp, maxHp, mp, maxMp);
        schedule();
    },
    karma(characterId, pvp, pk, karma) {
        if (!Number(characterId)) return;
        journal.recordKarma(Number(characterId), pvp, pk, karma);
        schedule();
    },
    commitWal,
    attachWal,
    detachWal,
    walStatus() {
        return {
            attached: journal.isWalAttached(),
            faulted: journal.isWalFaulted(),
            durableSeq: journal.durableSeq(),
            nextSeq: journal.nextWalSeq(),
            pending: journal.pendingCount(),
            inFlight: journal.inFlightCount(),
            walDirty: journal.walDirtyCount()
        };
    },
    flushCharacter,
    flushAll,
    pendingCount: () => journal.pendingCount()
};
