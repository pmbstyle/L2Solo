'use strict';

const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');
const Database = invoke('Database');
const RealClock = require('../../../RealClock');

const loadNative = require('../../../NativeAddon').createRequiredLoader(['ColdResSgGovernor']);
let engine = null;
const gov = () => (engine || (engine = new (loadNative().ColdResSgGovernor)()));

function num(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function config() {
    return {
        enabled: Config.backgroundGovernorEnabled !== false,
        windowMs: num(Config.backgroundGovernorWindowMs, Number.NaN),
        playerBudgetMs: num(Config.backgroundGovernorPlayerBudgetMs, Number.NaN),
        idleBudgetMs: num(Config.backgroundGovernorIdleBudgetMs, Number.NaN),
        playerSiege: Boolean(Metrics.schedulerState?.playerSiege),
        lagAbortMs: num(Config.backgroundGovernorLagAbortMs, num(Config.schedulerLagAbortMs, 120)),
        playerDbQueueMax: num(Config.backgroundGovernorPlayerDbQueueMax, Number.NaN),
        idleDbQueueMax: num(Config.backgroundGovernorIdleDbQueueMax, Number.NaN),
        developerDiagnostics: Boolean(Config.developerDiagnostics)
    };
}

function budgetMs(playerProtected) {
    return gov().budgetMs(
        Boolean(playerProtected),
        num(Config.backgroundGovernorPlayerBudgetMs, Number.NaN),
        num(Config.backgroundGovernorIdleBudgetMs, Number.NaN),
        Boolean(Metrics.schedulerState?.playerSiege)
    );
}

function pressureSnapshot(options = {}) {
    let lagMs = num(options.lagMs, Number.NaN);
    if (!Number.isFinite(lagMs)) {
        try { lagMs = Math.max(0, num(Metrics.currentEventLoopLag())); } catch { lagMs = 0; }
    }
    let dbPending = num(options.dbPending, Number.NaN);
    if (!Number.isFinite(dbPending)) {
        try { dbPending = Math.max(0, num(Database.pending())); } catch { dbPending = 0; }
    }
    return {
        playerProtected: Boolean(options.playerProtected),
        realPlayers: Math.max(0, Math.floor(num(options.realPlayers))),
        lagMs: Math.max(0, lagMs),
        dbPending: Math.max(0, Math.floor(dbPending))
    };
}

function admit(options = {}) {
    const p = pressureSnapshot(options);
    const out = gov().admit({
        job: String(options.job || 'unknown'),
        resource: options.resource ? String(options.resource) : '',
        requestedBudgetMs: num(options.requestedBudgetMs, Number.NaN),
        minimumBudgetMs: num(options.minimumBudgetMs, Number.NaN),
        maxLagMs: num(options.maxLagMs, Infinity),
        force: options.force === true,
        timestamp: num(options.timestamp, RealClock.now()),
        playerProtected: p.playerProtected,
        realPlayers: p.realPlayers,
        lagMs: p.lagMs,
        dbPending: p.dbPending
    }, config());
    if (!out.ok) {
        return { ok: false, job: out.job, reason: out.reason ?? null, pressure: out.pressure, timestamp: out.timestamp };
    }
    const l = out.lease;
    const lease = l.bypassed
        ? { id: 0, job: l.job, resource: l.resource, budgetMs: l.budgetMs, startedAt: l.startedAt, generation: l.generation, bypassed: true }
        : l.forced
            ? { id: l.id, job: l.job, resource: '', budgetMs: l.budgetMs, startedAt: l.startedAt, generation: l.generation, playerProtected: l.playerProtected, forced: true }
            : { id: l.id, job: l.job, resource: l.resource, budgetMs: l.budgetMs, startedAt: l.startedAt, generation: l.generation, playerProtected: l.playerProtected };
    return { ok: true, budgetMs: out.budgetMs, pressure: out.pressure, lease };
}

function complete(lease, options = {}) {
    if (!lease || lease.bypassed) return null;
    const durationMs = num(options.durationMs, Number.NaN);
    return gov().complete({
        leaseId: num(lease.id),
        leaseJob: String(lease.job || 'unknown'),
        leaseResource: lease.resource ? String(lease.resource) : '',
        leaseBudgetMs: num(lease.budgetMs),
        leaseStartedAt: num(lease.startedAt, Number.NaN),
        leaseGeneration: num(lease.generation, Number.NaN),
        leaseBypassed: Boolean(lease.bypassed),
        timestamp: num(options.timestamp, RealClock.now()),
        durationMs: Number.isFinite(durationMs) ? durationMs : undefined,
        developerDiagnostics: Boolean(Config.developerDiagnostics)
    }) ?? null;
}

const toObj = (entries) => Object.fromEntries(entries.map(({ key, value }) => [key, value]));

function snapshot(timestamp = RealClock.now()) {
    const s = gov().snapshot(num(timestamp, RealClock.now()), config());
    const base = {
        enabled: s.enabled,
        mode: s.mode,
        windowMs: s.windowMs,
        windowAgeMs: s.windowAgeMs,
        usedMs: s.usedMs,
        availableMs: s.availableMs,
        capMs: s.capMs,
        resources: toObj(s.resources)
    };
    if (!s.developerDiagnostics) return { ...base, diagnosticsEnabled: false };
    return {
        ...base,
        admitted: s.admitted,
        deferred: s.deferred,
        completed: s.completed,
        overruns: s.overruns,
        grantedMs: s.grantedMs,
        actualMs: s.actualMs,
        deferralReasons: toObj(s.deferralReasons),
        jobs: Object.fromEntries(s.jobs.map((j) => [j.key, {
            admitted: j.admitted,
            deferred: j.deferred,
            completed: j.completed,
            overruns: j.overruns,
            grantedMs: j.grantedMs,
            actualMs: j.actualMs,
            reasons: toObj(j.reasons)
        }]))
    };
}

function reset() {
    gov().reset();
}

module.exports = { admit, complete, budgetMs, pressureSnapshot, snapshot, reset };
