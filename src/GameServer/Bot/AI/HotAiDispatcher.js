'use strict';
const DiagnosticConfig = require('../Population/PopulationConfig');
const { performance } = require('perf_hooks');
const addon = require('../../../NativeAddon').createRequiredLoader(['botAiDialogueDispatcherCreate'])();

const engine = addon.botAiDialogueDispatcherCreate();
const keyIds = new Map(), tasks = new Map();
let nextId = 1, drainTimer = null;

function scheduleDrain() { if (!drainTimer && engine.hasPending()) drainTimer = setTimeout(drain, 0); }

function drain() {
    drainTimer = null;
    const diag = Boolean(DiagnosticConfig.developerDiagnostics);
    const id = engine.popNext(diag ? performance.now() : undefined, diag);
    if (id == null) return;
    const entry = tasks.get(id);
    if (!entry) return;
    tasks.delete(id);
    keyIds.delete(entry.key);
    const startedAt = diag ? performance.now() : 0;
    let ok = true;
    try { entry.task(); } catch (error) {
        ok = false;
        if (typeof entry.onError === 'function') entry.onError(error);
        else console.error('Hot AI dispatch error:', error);
    } finally { if (engine.finishTask(ok, diag ? performance.now() - startedAt : undefined, diag)) scheduleDrain(); }
}

function enqueue(key, task, options = {}) {
    if (!key || typeof task !== 'function') return false;
    const diag = Boolean(DiagnosticConfig.developerDiagnostics);
    let id = keyIds.get(key);
    if (id === undefined) {
        while (tasks.has(nextId)) nextId = nextId >= 0x7fffffff ? 1 : nextId + 1;
        id = nextId;
        nextId = nextId >= 0x7fffffff ? 1 : nextId + 1;
        keyIds.set(key, id);
        tasks.set(id, { key, task, onError: options.onError });
    }
    const added = engine.enqueue(id, options.urgent === true, diag ? performance.now() : undefined, diag);
    if (added) scheduleDrain();
    return added;
}

function cancel(key) {
    const id = keyIds.get(key);
    if (id === undefined) return false;
    keyIds.delete(key);
    tasks.delete(id);
    return engine.cancel(id, Boolean(DiagnosticConfig.developerDiagnostics));
}

function resetForTest() {
    if (drainTimer) clearTimeout(drainTimer);
    drainTimer = null; keyIds.clear(); tasks.clear(); engine.reset();
}

module.exports = {
    enqueue, cancel, resetForTest,
    snapshot: () => (DiagnosticConfig.developerDiagnostics ? engine.snapshot(true) : { enabled: false })
};
