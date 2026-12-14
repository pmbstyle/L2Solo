const NativeAddon = require('../../NativeAddon');
const loadNative = typeof NativeAddon?.createRequiredLoader === 'function'
    ? NativeAddon.createRequiredLoader(['coldResCsHistoryFromEvents', 'coldResCsLearnedConstraints', 'coldResCsAssembleContextBase'])
    : null;
let cachedAddon = null;
const requireNative = () => { if (!loadNative) throw new Error('NativeAddon.createRequiredLoader is required'); return (cachedAddon ||= loadNative()); };

const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const Database = invoke('Database');
const ClanPolicy = invoke('GameServer/Clan/ClanSimulationPolicy');

const DEFAULT_TOKEN_BUDGET = 2200;
const HARD_MAX_TOKENS = 2500;
const MAX_CANDIDATES = 8;
const MAX_HISTORY_GOALS = 5;
const MAX_RECENT_EVENTS = 6;

const metrics = { builds: 0, buildMs: 0, buildMaxMs: 0, estimatedTokens: 0, truncated: 0 };

function number(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function estimateTokens(value) {
    try {
        return Math.max(1, Math.ceil(JSON.stringify(value).length / 4));
    } catch {
        return 1;
    }
}

const optStr = (v) => (v ? String(v) : undefined);

function packGoal(goal) {
    if (!goal || typeof goal !== 'object') return undefined;
    const reasons = Array.isArray(goal.reasonCodes) ? goal.reasonCodes : null;
    return {
        goalKey: optStr(goal.goalKey),
        orderId: number(goal.orderId),
        goalType: optStr(goal.type),
        status: optStr(goal.status),
        target: goal.target ? {
            memberId: number(goal.target.memberId),
            memberName: optStr(goal.target.memberName),
            itemId: number(goal.target.itemId),
            itemName: optStr(goal.target.itemName),
            level: number(goal.target.level)
        } : undefined,
        itemId: number(goal.itemId),
        itemName: optStr(goal.itemName),
        progress: number(goal.progress),
        required: number(goal.required),
        planKind: optStr(goal.plan?.kind),
        planReasonCode: optStr(goal.plan?.reasonCode),
        lastReasonCode: reasons && reasons.length ? optStr(reasons[reasons.length - 1]) : undefined,
        catastrophicFailures: number(goal.catastrophicFailures),
        createdAt: number(goal.createdAt),
        updatedAt: number(goal.updatedAt)
    };
}

function packEvent(event) {
    return {
        eventType: optStr(event?.eventType),
        goalType: optStr(event?.goalType),
        orderId: number(event?.orderId),
        plan: optStr(event?.plan),
        reasonCode: optStr(event?.reasonCode),
        occurredAt: number(event?.occurredAt),
        payloadJson: typeof event?.payloadJson === 'string' ? event.payloadJson : undefined,
        payloadGoal: event?.payloadJson && typeof event.payloadJson === 'object' ? packGoal(event.payloadJson) : undefined
    };
}

const mapTarget = (t) => (t ? {
    memberId: t.memberId ?? null,
    memberName: t.memberName ?? null,
    itemId: t.itemId ?? null,
    itemName: t.itemName ?? null,
    level: t.level ?? null
} : null);

const mapGoal = (g) => (g ? {
    id: g.id, type: g.type, status: g.status, target: mapTarget(g.target),
    progress: g.progress, required: g.required, plan: g.plan, reason: g.reason,
    failures: g.failures, createdAt: g.createdAt ?? null, updatedAt: g.updatedAt ?? null
} : null);

const mapEpisode = (ep) => ({
    id: ep.id, type: ep.type, target: mapTarget(ep.target),
    startedAt: ep.startedAt, updatedAt: ep.updatedAt, progress: ep.progress,
    required: ep.required, plans: ep.plans, reasons: ep.reasons, outcome: ep.outcome
});

const mapHistory = (h) => ({
    currentEpisode: h.currentEpisode ? mapEpisode(h.currentEpisode) : null,
    previousGoals: h.previousGoals.map(mapEpisode)
});

function historyFromEvents(events = [], currentGoal = null) {
    return mapHistory(requireNative().coldResCsHistoryFromEvents(events.map(packEvent), packGoal(currentGoal)));
}

function learnedConstraints(events = []) {
    return requireNative().coldResCsLearnedConstraints(events.map(packEvent));
}

async function meaningfulEvents(clanId, limit = 120) {
    const safeLimit = Math.max(20, Math.min(200, Math.floor(number(limit, 120))));
    return Database.readHistory([`
        SELECT id, clanId, eventType, goalType, plan, reasonCode, payloadJson, occurredAt
        FROM clan_goal_events
        WHERE clanId = ? AND eventType != 'action_succeeded'
        ORDER BY occurredAt DESC, id DESC
        LIMIT ${safeLimit}
    `, [number(clanId)]], 'clan-brain:history');
}

function compactCandidate(candidate) {
    return {
        id: candidate.id, beneficiary: candidate.beneficiary, item: candidate.item,
        priority: candidate.assessment.priority, serverRank: candidate.assessment.serverRank,
        current: candidate.assessment.current, route: candidate.route, blockers: candidate.blockers
    };
}

function fitContext(context, budget, hardMax) {
    let truncated = false;
    const result = JSON.parse(JSON.stringify(context));
    const trimOne = () => {
        if (result.history.recentMeaningfulEvents.length > 2) return result.history.recentMeaningfulEvents.pop();
        if (result.history.learnedConstraints.length > 2) return result.history.learnedConstraints.pop();
        if (result.history.previousGoals.length > 2) return result.history.previousGoals.pop();
        if (result.candidates.length > 2) return result.candidates.pop();
        return null;
    };
    while (estimateTokens(result) > budget && trimOne()) truncated = true;
    while (estimateTokens(result) > hardMax && trimOne()) truncated = true;
    return { context: result, truncated, estimatedTokens: Math.min(hardMax, estimateTokens(result)) };
}

async function assemble(clan, candidateSnapshot, options = {}) {
    const startedAt = DiagnosticConfig.developerDiagnostics ? Date.now() : 0;
    const events = await meaningfulEvents(clan.id, options.eventLimit);
    const members = clan.members || [];
    const warehouseRows = candidateSnapshot.planning?.warehouseRows || [];
    const baseRes = requireNative().coldResCsAssembleContextBase(
        events.map(packEvent), packGoal(clan.state?.goal || null),
        Float64Array.from(members, (m) => number(m.level)),
        members.map((m) => m.phase === 'cold' && !m.partyId),
        Float64Array.from(warehouseRows, (r) => number(r.selfId)),
        Float64Array.from(warehouseRows, (r) => number(r.amount))
    );
    const base = {
        decisionReason: candidateSnapshot.decisionReason,
        stall: candidateSnapshot.stall?.stalled ? candidateSnapshot.stall : null,
        clan: {
            id: number(clan.id), level: number(clan.level), revision: number(clan.state?.updatedAt),
            members: members.length, available: baseRes.clanAvailable, roles: ClanPolicy.roleCounts(members),
            levels: baseRes.clanLevels ?? null, warehouse: baseRes.warehouse
        },
        currentGoal: mapGoal(baseRes.currentGoal),
        history: {
            ...mapHistory(baseRes.history),
            learnedConstraints: baseRes.learnedConstraints,
            recentMeaningfulEvents: baseRes.recentMeaningfulEvents
        },
        candidates: candidateSnapshot.candidates.slice(0, MAX_CANDIDATES).map(compactCandidate),
        deterministicFallbackId: candidateSnapshot.deterministicCandidateId
    };
    const fitted = fitContext(
        base,
        Math.max(800, number(options.tokenBudget, DEFAULT_TOKEN_BUDGET)),
        Math.max(DEFAULT_TOKEN_BUDGET, number(options.hardMaxTokens, HARD_MAX_TOKENS))
    );
    const durationMs = DiagnosticConfig.developerDiagnostics ? Date.now() - startedAt : null;
    if (DiagnosticConfig.developerDiagnostics) {
        metrics.builds += 1;
        metrics.buildMs += durationMs;
        metrics.buildMaxMs = Math.max(metrics.buildMaxMs, durationMs);
        metrics.estimatedTokens += fitted.estimatedTokens;
        if (fitted.truncated) metrics.truncated += 1;
    }
    return { ...fitted, buildMs: durationMs, historyEventCount: events.length };
}

module.exports = {
    DEFAULT_TOKEN_BUDGET, HARD_MAX_TOKENS, MAX_CANDIDATES, MAX_HISTORY_GOALS, MAX_RECENT_EVENTS,
    estimateTokens, historyFromEvents, learnedConstraints, assemble,
    metrics() {
        if (!DiagnosticConfig.developerDiagnostics) return { enabled: false };
        return {
            ...metrics,
            buildAvgMs: metrics.builds ? metrics.buildMs / metrics.builds : 0,
            tokenAvg: metrics.builds ? metrics.estimatedTokens / metrics.builds : 0
        };
    },
    resetMetrics() {
        Object.keys(metrics).forEach((key) => { metrics[key] = 0; });
    }
};
