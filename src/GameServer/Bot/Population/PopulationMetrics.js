const { DiagnosticMetricMap } = require('./DiagnosticMetricMap');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Diagnostics = invoke('GameServer/Bot/Economy/EconomyDiagnostics');
const { monitorEventLoopDelay } = require('perf_hooks');
const WorkerHeapTelemetry = require('./WorkerHeapTelemetry');
const RealClock = require('../../../RealClock');
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopMaEmptyCounters',
    'botPopMaMetricsSnapshot',
    'botPopMaBeginColdSafetyEpoch',
    'botPopMaClearColdSafetyEpoch',
    'botPopMaRecordColdSafetyTotals'
]);

const DELAY_RESOLUTION_MS = 5;
const LAG_WINDOW = 3;
const native = loadNative();

function now() {
    return RealClock.now();
}

function emptyInterval() {
    return {
        resolveDurationsMs: [],
        partyFormationDurationsMs: [],
        partyFormationStageDurationsMs: new DiagnosticMetricMap(),
        actorPathDurationsMs: [],
        companionPathDurationsMs: [],
        activationFloorDurationsMs: [],
        activationFloorReasons: new DiagnosticMetricMap(),
        activationDurationsMs: [],
        cooldownDurationsMs: [],
        skippedResolveReasons: new DiagnosticMetricMap(),
        activationRefusalReasons: new DiagnosticMetricMap(),
        coldOwnerCommitDurationsMs: [],
        coldOwnerLegacyReasons: new DiagnosticMetricMap(),
        coldOwnerRejectReasons: new DiagnosticMetricMap(),
        stateRetentionDurationsMs: [],
        stateRetentionPolicyRows: new DiagnosticMetricMap()
    };
}

function pushSample(list, ms) {
    list.push(Math.max(0, Number(ms) || 0));
    if (list.length > Config.resolveSampleLimit) list.shift();
}

function incReason(map, reason, delta = 1) {
    const key = String(reason || 'unknown');
    map.set(key, Number(map.get(key) || 0) + delta);
}

function numObj(obj) {
    if (!obj || typeof obj !== 'object') return {};
    const out = {};
    for (const key of Object.keys(obj)) {
        const v = obj[key];
        if (v != null) out[key] = Number(v);
    }
    return out;
}

const PopulationMetrics = {
    startedAt: null,
    counters: native.botPopMaEmptyCounters(),
    lastSummaryCounters: native.botPopMaEmptyCounters(),
    eventLoop: { lagMs: 0, maxLagMs: 0, samples: 0, slowSamples: 0 },
    lagHistory: [],
    schedulerState: { mode: 'unknown', lagMs: 0 },
    interval: emptyInterval(),
    timer: null,
    coldSafetySource: null,
    delayHistogram: null,
    heapObserver: null,
    delayWindowStartedAt: 0,

    init() {
        if (Config.developerDiagnostics && !this.startedAt) this.startedAt = now();
    },

    beginColdSafetyEpoch(epoch) {
        if (!Config.developerDiagnostics || typeof epoch !== 'string') return false;
        const curEpoch = this.coldSafetySource && typeof this.coldSafetySource === 'object'
            && typeof this.coldSafetySource.epoch === 'string' ? this.coldSafetySource.epoch : undefined;
        const res = native.botPopMaBeginColdSafetyEpoch(curEpoch, epoch);
        if (!res.ok) return false;
        if (res.source) this.coldSafetySource = res.source;
        return true;
    },

    clearColdSafetyEpoch(epoch) {
        if (typeof epoch !== 'string' || !this.coldSafetySource || typeof this.coldSafetySource !== 'object'
            || typeof this.coldSafetySource.epoch !== 'string') return false;
        if (!native.botPopMaClearColdSafetyEpoch(this.coldSafetySource.epoch, epoch)) return false;
        this.coldSafetySource = null;
        return true;
    },

    recordColdSafetyTotals(epoch, totals) {
        const source = this.coldSafetySource;
        if (!Config.developerDiagnostics || !source || typeof source !== 'object' || typeof source.epoch !== 'string'
            || typeof epoch !== 'string' || !totals || typeof totals !== 'object' || Array.isArray(totals)) return 0;
        const num = (v) => (typeof v === 'number' ? v : Number.NaN);
        const out = native.botPopMaRecordColdSafetyTotals(
            {
                epoch: source.epoch,
                stateRepairs: num(source.stateRepairs),
                coverageRepairs: num(source.coverageRepairs),
                orphanRepairs: num(source.orphanRepairs)
            },
            epoch,
            num(totals.stateRepairs),
            num(totals.coverageRepairs),
            num(totals.orphanRepairs),
            num(this.counters.missedEventsRecovered),
            num(this.counters.coldSafetyStateRepairs),
            num(this.counters.coldSafetyQueueRepairs),
            num(this.counters.coldSafetyOrphanRepairs)
        );
        if (out.recovered > 0) {
            source.stateRepairs += out.deltaState;
            source.coverageRepairs += out.deltaQueue;
            source.orphanRepairs += out.deltaOrphan;
            this.counters.coldSafetyStateRepairs += out.deltaState;
            this.counters.coldSafetyQueueRepairs += out.deltaQueue;
            this.counters.coldSafetyOrphanRepairs += out.deltaOrphan;
            this.counters.missedEventsRecovered += out.recovered;
        }
        return out.recovered;
    },

    startEventLoopMonitor() {
        if (this.timer || Config.enabled === false) return;
        this.lagHistory.length = 0;
        if (Config.developerDiagnostics) {
            this.delayHistogram = monitorEventLoopDelay({ resolution: DELAY_RESOLUTION_MS });
            this.delayHistogram.enable();
            this.delayWindowStartedAt = now();
            this.heapObserver = WorkerHeapTelemetry.observe();
        }
        let expectedAt = now() + Config.eventLoopSampleMs;
        this.timer = RealClock.setInterval(() => {
            const measuredAt = now();
            const lag = Math.max(0, measuredAt - expectedAt);
            this.eventLoop.lagMs = lag;
            this.recordLagReading(lag);
            if (Config.developerDiagnostics) {
                this.eventLoop.maxLagMs = Math.max(this.eventLoop.maxLagMs, lag);
                this.eventLoop.samples += 1;
                if (lag >= Config.slowEventLoopLagMs) this.eventLoop.slowSamples += 1;
            }
            expectedAt = measuredAt + Config.eventLoopSampleMs;
        }, Config.eventLoopSampleMs);
        if (typeof this.timer.unref === 'function') this.timer.unref();
    },

    stopEventLoopMonitor() {
        this.delayHistogram?.disable();
        this.delayHistogram = null;
        this.heapObserver?.close();
        this.heapObserver = null;
        if (!this.timer) return;
        RealClock.clearInterval(this.timer);
        this.timer = null;
    },

    recordHotTick() { if (Config.developerDiagnostics) this.counters.hotTicks += 1; },
    recordBackgroundResolve() { if (Config.developerDiagnostics) this.counters.backgroundResolves += 1; },
    recordPartyResolve() { if (Config.developerDiagnostics) this.counters.partyResolves += 1; },

    recordCombat(debug = {}) {
        if (!Config.developerDiagnostics) return;
        const pos = v => Math.max(0, Number(v) || 0);
        const shareCut = pos(debug.shareCut);
        this.counters.combatActions += pos(debug.combatActions);
        this.counters.skillUses += pos(debug.skillUses);
        this.counters.heals += pos(debug.heals);
        this.counters.partyRecharges += pos(debug.recharges);
        this.counters.partyBuffCasts += pos(debug.partyBuffCasts);
        this.counters.coldPulls += pos(debug.pulls);
        this.counters.coldPullMobs += pos(debug.pullMobs);
        this.counters.coldAreaPullHits += pos(debug.areaPullHits);
        if (shareCut > 0) this.counters.coldShareBoundResolves += 1;
        this.counters.coldShareCutFights += shareCut;
        for (const [reason, amount] of [['party_buff_casts', debug.partyBuffCasts], ['party_recharges', debug.recharges],
            ['music_casts', debug.musicUses], ['pulls', debug.pulls], ['pull_mobs', debug.pullMobs],
            ['area_pull_hits', debug.areaPullHits], ['share_cut_fights', shareCut], ['share_bound_resolves', shareCut > 0 ? 1 : 0]]) {
            const n = Math.trunc(Number(amount) || 0);
            if (n > 0) Diagnostics.count('cold', 'combat', reason, n);
        }
    },

    recordSkippedResolve(reason = 'unknown') {
        if (!Config.developerDiagnostics) return;
        this.counters.skippedResolves += 1;
        incReason(this.interval.skippedResolveReasons, reason);
    },

    recordActivation(durationMs) {
        if (!Config.developerDiagnostics) return;
        this.counters.activations += 1;
        this.pushTransition('activationDurationsMs', durationMs);
    },

    recordActivationRefusal(reason = 'unknown') {
        this.counters.activationRefusals += 1;
        incReason(this.interval.activationRefusalReasons, reason);
    },

    recordLateInViewActivation(kind = null) {
        this.counters.lateInViewActivations += 1;
        if (kind === 'walker') this.counters.lateInViewWalkers += 1;
    },

    recordWalkerRoadStepBack() { this.counters.walkerRoadStepBacks += 1; },
    recordSpotPlaceRecovery() { this.counters.spotPlaceRecoveries += 1; },
    recordWalkerStartTownPlacement() { this.counters.walkerStartTownPlacements += 1; },
    recordTownDepartureRouteFailure() { this.counters.townDepartureRouteFailures += 1; },
    recordTownStuckEscape() { this.counters.townStuckEscapes += 1; },

    recordCooldown(durationMs) {
        if (!Config.developerDiagnostics) return;
        this.counters.cooldowns += 1;
        this.pushTransition('cooldownDurationsMs', durationMs);
    },

    pushTransition(key, durationMs) {
        if (Number.isFinite(durationMs)) pushSample(this.interval[key], durationMs);
    },

    recordPartySafetyRepair() {
        if (!Config.developerDiagnostics) return;
        this.counters.partySafetyRepairs += 1;
        this.counters.missedEventsRecovered += 1;
    },

    recordPartyFormation() { if (Config.developerDiagnostics) this.counters.partyFormations += 1; },
    recordPartyRecruit(count = 1) { if (Config.developerDiagnostics) this.counters.partyRecruits += Math.max(1, Number(count) || 1); },
    recordPartyDissolution() { if (Config.developerDiagnostics) this.counters.partyDissolutions += 1; },
    recordDbFlush() { if (Config.developerDiagnostics) this.counters.dbFlushes += 1; },

    recordResolveDuration(ms) {
        if (!Config.developerDiagnostics) return;
        const value = Math.max(0, Number(ms) || 0);
        pushSample(this.interval.resolveDurationsMs, value);
        if (value >= Config.resolveSlowMs) this.counters.slowResolves += 1;
    },

    recordBackgroundDeferral() { if (Config.developerDiagnostics) this.counters.backgroundDeferrals += 1; },

    recordColdOwnerCommit(result = {}, durationMs = 0) {
        if (!Config.developerDiagnostics) return;
        pushSample(this.interval.coldOwnerCommitDurationsMs, durationMs);
        if (result.ok) this.counters.coldOwnerCommitted += 1;
        else this.recordColdOwnerRejected(result.reason);
    },

    recordColdOwnerRejected(reason = 'unknown') {
        if (!Config.developerDiagnostics) return;
        this.counters.coldOwnerRejected += 1;
        incReason(this.interval.coldOwnerRejectReasons, reason);
    },

    recordColdOwnerError(error = null) {
        if (!Config.developerDiagnostics) return;
        this.counters.coldOwnerErrors += 1;
        if (/SQLITE_BUSY|database is locked/i.test(String(error?.message || error || ''))) this.counters.coldOwnerDbBusy += 1;
    },

    recordColdOwnerLegacyDeferred(reason = 'unknown') {
        if (!Config.developerDiagnostics) return;
        this.counters.coldOwnerLegacyDeferred += 1;
        incReason(this.interval.coldOwnerLegacyReasons, reason);
    },

    recordColdOwnerHandoff(result = {}) {
        if (!Config.developerDiagnostics) return;
        if (result.ok && result.reason === 'hot_handoff') this.counters.coldOwnerHandoffs += 1;
        else if (!result.ok) this.recordColdOwnerRejected(result.reason);
    },

    recordLegacyOwnershipConflict() { if (Config.developerDiagnostics) this.counters.legacyOwnershipConflicts += 1; },

    recordStateRetention(result = {}, durationMs = 0, overBudget = false) {
        if (!Config.developerDiagnostics) return;
        const rows = Math.max(0, Number(result.rowsRemoved || 0));
        const policy = String(result.policy || 'unknown');
        this.counters.stateRetentionRuns += 1;
        this.counters.stateRetentionRows += rows;
        this.counters.stateRetentionErrors += Math.max(0, Number(result.errors || 0));
        if (overBudget) this.counters.stateRetentionOverruns += 1;
        this.schedulerState = {
            ...this.schedulerState,
            stateRetentionPolicy: policy,
            stateRetentionNextPolicy: String(result.nextPolicy || 'unknown')
        };
        pushSample(this.interval.stateRetentionDurationsMs, durationMs);
        if (rows > 0) incReason(this.interval.stateRetentionPolicyRows, policy, rows);
    },

    recordActivationFloorScan(scan = {}) {
        if (!Config.developerDiagnostics) return;
        this.counters.activationFloorCandidates += Math.max(0, Number(scan.candidates) || 0);
        this.counters.activationFloorAccepted += Math.max(0, Number(scan.accepted) || 0);
        this.counters.activationFloorRejected += Math.max(0, Number(scan.rejected) || 0);
        this.counters.activationFloorGeoChecks += Math.max(0, Number(scan.geoChecks) || 0);
        this.counters.activationFloorCacheHits += Math.max(0, Number(scan.cacheHits) || 0);
        this.counters.activationFloorBudgetDeferred += Math.max(0, Number(scan.budgetDeferred) || 0);
        pushSample(this.interval.activationFloorDurationsMs, scan.durationMs);
        Object.entries(scan.reasons || {}).forEach(([reason, count]) => {
            incReason(this.interval.activationFloorReasons, reason, Math.max(0, Number(count) || 0));
        });
    },

    recordPartyFormationDeferral() { if (Config.developerDiagnostics) this.counters.partyFormationDeferrals += 1; },

    recordSchedulerProfile(profile = {}) {
        this.schedulerState = {
            ...this.schedulerState,
            mode: profile.idle ? 'idle' : 'player',
            lagMs: Math.max(0, Number(profile.lagMs) || 0),
            playerMode: profile.activity?.mode || 'idle',
            playerSiege: Boolean(profile.activity?.playerSiege),
            realPlayers: Math.max(0, Number(profile.activity?.realPlayers) || 0),
            connectingPlayers: Math.max(0, Number(profile.activity?.connectingPlayers) || 0),
            companions: Math.max(0, Number(profile.activity?.companionCount) || 0)
        };
    },

    recordPartyFormationBudgetStop() { if (Config.developerDiagnostics) this.counters.partyFormationBudgetStops += 1; },

    recordPartyFormationDuration(ms) {
        if (Config.developerDiagnostics) pushSample(this.interval.partyFormationDurationsMs, ms);
    },

    recordPartyFormationStage(stage, ms) {
        if (!Config.developerDiagnostics) return;
        const key = String(stage || 'unknown');
        const values = this.interval.partyFormationStageDurationsMs.get(key) || [];
        pushSample(values, ms);
        this.interval.partyFormationStageDurationsMs.set(key, values);
    },

    recordPathfindingDuration(kind, ms) {
        if (!Config.developerDiagnostics) return;
        pushSample(this.interval[kind === 'companion' ? 'companionPathDurationsMs' : 'actorPathDurationsMs'], ms);
    },

    currentEventLoopLag() { return Number(this.eventLoop.lagMs || 0); },

    recordLagReading(lag) {
        this.lagHistory.push(Math.max(0, Number(lag) || 0));
        if (this.lagHistory.length > LAG_WINDOW) this.lagHistory.splice(0, this.lagHistory.length - LAG_WINDOW);
    },

    sustainedEventLoopLag() {
        if (!this.lagHistory.length) return 0;
        const sorted = [...this.lagHistory].sort((a, b) => a - b);
        return sorted[Math.floor((sorted.length - 1) / 2)];
    },

    snapshot() {
        if (!Config.developerDiagnostics) return { enabled: false };
        const elapsedMs = Math.max(1, now() - (this.startedAt || now()));
        const histogram = this.delayHistogram;
        const delay = {
            resolutionMs: DELAY_RESOLUTION_MS,
            windowMs: histogram ? Math.max(0, now() - this.delayWindowStartedAt) : 0,
            ...WorkerHeapTelemetry.loopDelay(histogram, DELAY_RESOLUTION_MS)
        };
        histogram?.reset();
        this.delayWindowStartedAt = now();

        const agg = native.botPopMaMetricsSnapshot({
            counters: numObj(this.counters),
            lastSummaryCounters: numObj(this.lastSummaryCounters),
            resolveDurationsMs: this.interval.resolveDurationsMs,
            partyFormationDurationsMs: this.interval.partyFormationDurationsMs,
            actorPathDurationsMs: this.interval.actorPathDurationsMs,
            companionPathDurationsMs: this.interval.companionPathDurationsMs,
            activationFloorDurationsMs: this.interval.activationFloorDurationsMs,
            activationDurationsMs: this.interval.activationDurationsMs,
            cooldownDurationsMs: this.interval.cooldownDurationsMs,
            coldOwnerCommitDurationsMs: this.interval.coldOwnerCommitDurationsMs,
            stateRetentionDurationsMs: this.interval.stateRetentionDurationsMs,
            partyFormationStages: Array.from(this.interval.partyFormationStageDurationsMs.entries(),
                ([stage, values]) => ({ stage, values }))
        });
        this.lastSummaryCounters = { ...this.counters };

        const skippedResolveReasons = Object.fromEntries(this.interval.skippedResolveReasons.entries());
        const activationRefusalReasons = Object.fromEntries(this.interval.activationRefusalReasons.entries());
        const activationFloorReasons = Object.fromEntries(this.interval.activationFloorReasons.entries());
        const coldOwnerLegacyReasons = Object.fromEntries(this.interval.coldOwnerLegacyReasons.entries());
        const coldOwnerRejectReasons = Object.fromEntries(this.interval.coldOwnerRejectReasons.entries());
        const stateRetentionPolicyRows = Object.fromEntries(this.interval.stateRetentionPolicyRows.entries());
        const partyFormationStages = Object.fromEntries(agg.partyFormationStages.map(s => [s.stage, s.stats]));
        this.interval = emptyInterval();

        return {
            uptimeMs: elapsedMs,
            counters: { ...this.counters },
            delta: agg.delta,
            eventLoop: { ...this.eventLoop, delay },
            resolve: agg.resolve,
            scheduler: { ...this.schedulerState },
            partyFormation: agg.partyFormation,
            pathfinding: { actor: agg.actorPath, companion: agg.companionPath },
            activationFloor: { ...agg.activationFloor, reasons: activationFloorReasons },
            transitions: { activation: agg.activation, cooldown: agg.cooldown },
            coldOwner: {
                commit: agg.coldOwnerCommit,
                legacyReasons: coldOwnerLegacyReasons,
                rejectReasons: coldOwnerRejectReasons
            },
            stateRetention: {
                ...agg.stateRetention,
                policy: this.schedulerState.stateRetentionPolicy || 'none',
                nextPolicy: this.schedulerState.stateRetentionNextPolicy || 'none',
                policyRows: stateRetentionPolicyRows
            },
            partyFormationStages,
            skippedResolveReasons,
            activationRefusalReasons,
            memory: process.memoryUsage ? process.memoryUsage() : null
        };
    }
};

module.exports = PopulationMetrics;
