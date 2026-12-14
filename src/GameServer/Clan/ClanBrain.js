const NativeAddon = require('../../NativeAddon');
const loadNative = typeof NativeAddon?.createRequiredLoader === 'function' ? NativeAddon.createRequiredLoader([
    'botPopCbClanBrainSystemPrompt', 'botPopCbClanBrainReasonCodes',
    'botPopCbClanBrainDecisionKey', 'BotPopCbClanBrainStore'
]) : null;
let cachedNative = null, cachedStore = null;
const requireNative = () => { if (!loadNative) throw new Error('NativeAddon.createRequiredLoader is required'); return (cachedNative ||= loadNative()); };
const getStore = () => (cachedStore ||= new (requireNative().BotPopCbClanBrainStore)());
const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');
const ContextAssembler = invoke('GameServer/Clan/ClanContextAssembler');
const OpenRouterGateway = invoke('GameServer/Bot/AI/OpenRouterGateway');
const BotInferenceBudget = invoke('GameServer/Bot/AI/BotInferenceBudget');

const MAX_COMPLETION_TOKENS = 120;
const REASON_CODES = Object.freeze(loadNative ? requireNative().botPopCbClanBrainReasonCodes() : [
    'mandatory_progression', 'goal_fulfilled', 'goal_blocked', 'better_clan_readiness',
    'better_value', 'fair_distribution', 'keep_current', 'deterministic_fallback'
]);
const entries = new Map();

const number = (value, fallback = 0) => { const p = Number(value); return Number.isFinite(p) ? p : fallback; };
const systemPrompt = () => requireNative().botPopCbClanBrainSystemPrompt();
const decisionKey = (candidateSnapshot, options = {}) => requireNative().botPopCbClanBrainDecisionKey(String(candidateSnapshot?.key || ''), number(options.actionId));
const candidateStubs = (candidates = []) => candidates.map((c) => ({ id: String(c.id || ''), routeKind: String(c.route?.kind || '') }));
const findCandidate = (candidates = [], id) => (id != null ? candidates.find((c) => c.id === id) || null : null);

function responseSchema(candidates = []) {
    const candidateIds = candidates.map((candidate) => candidate.id);
    const routes = [...new Set(candidates.map((candidate) => candidate.route?.kind).filter(Boolean))];
    return {
        type: 'object',
        properties: {
            candidateId: { type: 'string', enum: candidateIds },
            route: { type: 'string', enum: routes.length ? routes : ['prepare'] },
            reasonCode: { type: 'string', enum: REASON_CODES }
        },
        required: ['candidateId', 'route', 'reasonCode'],
        additionalProperties: false
    };
}

function configured() {
    const cfg = OpenRouterGateway.config({ maxTokens: MAX_COMPLETION_TOKENS, timeoutMs: 10000, reasoningEffort: 'off' });
    return Config.llmGoalManagementEnabled !== false && OpenRouterGateway.isConfigured(cfg) ? cfg : null;
}

function contextTelemetry(assembled = {}) {
    return {
        estimatedTokens: number(assembled.estimatedTokens),
        buildMs: number(assembled.buildMs),
        truncated: assembled.truncated === true,
        historyEventCount: number(assembled.historyEventCount)
    };
}

function buildResult(candidates, commit, extra = {}) {
    const candidate = findCandidate(candidates, commit.candidateId);
    return {
        pending: false,
        source: commit.source,
        candidate,
        candidateId: candidate?.id ?? commit.candidateId ?? null,
        route: candidate?.route?.kind ?? commit.route ?? null,
        reasonCode: commit.reasonCode,
        ...extra
    };
}

async function resolveDecision(key, clan, candidateSnapshot, cfg, options = {}) {
    const diag = Boolean(DiagnosticConfig.developerDiagnostics);
    const startedAt = diag ? Date.now() : 0;
    const candidates = candidateSnapshot.candidates;
    const stubs = candidateStubs(candidates);
    const detId = candidateSnapshot.deterministicCandidateId ?? undefined;
    let reservation = null;
    let settledUsage = null;
    try {
        const assembled = await (options.assemble || ContextAssembler.assemble)(clan, candidateSnapshot);
        const payload = assembled.context;
        const estimatedPromptTokens = ContextAssembler.estimateTokens({
            messages: [systemPrompt(), payload],
            schema: responseSchema(candidates)
        });
        const admission = BotInferenceBudget.reserveForBotId(clan.leaderId, {
            estimatedPromptTokens, maxCompletionTokens: MAX_COMPLETION_TOKENS,
            maxRequests: 2, promptBudget: 5000, completionBudget: 300, event: 'clan_goal', priority: 'background'
        });
        if (!admission.ok) {
            const commit = getStore().recordBudgetDenied(key, diag, stubs, detId, String(admission.reason || 'budget_denied'), diag ? Date.now() - startedAt : 0);
            return buildResult(candidates, commit, { contextTelemetry: contextTelemetry(assembled), inferenceDenied: true });
        }
        reservation = admission.reservation;
        const result = await OpenRouterGateway.request({
            config: cfg, circuitKey: 'clan-goal',
            requestId: `clan-goal-${number(clan.id)}-${Date.now()}`, sessionId: `autonomous-clan:${number(clan.id)}`,
            source: 'clan_goal_brain', botId: number(clan.leaderId),
            messages: [{ role: 'system', content: systemPrompt() }, { role: 'user', content: JSON.stringify(payload) }],
            responseSchema: { name: 'clan_goal_decision', schema: responseSchema(candidates) },
            repairSchema: true
        });
        settledUsage = result.usage || null;
        const usage = result.usage || result.telemetry?.usage || {};
        const latency = diag ? Date.now() - startedAt : 0;
        getStore().recordUsage(diag, number(estimatedPromptTokens), number(usage.promptTokens), number(usage.completionTokens), number(usage.cost), latency);
        const commit = getStore().commitResolution(
            key, diag, Boolean(result.ok),
            result.data?.candidateId != null ? String(result.data.candidateId) : undefined,
            result.data?.route != null ? String(result.data.route) : undefined,
            result.data?.reasonCode != null ? String(result.data.reasonCode) : undefined,
            stubs, detId, String(result.reason || result.telemetry?.outcome || 'llm_failed'), latency
        );
        return buildResult(candidates, commit, {
            ...(commit.source === 'llm' ? { usage: result.usage || null } : {}),
            llmTelemetry: result.telemetry || null,
            contextTelemetry: contextTelemetry(assembled)
        });
    } catch (error) {
        const commit = getStore().commitResolution(key, diag, false, undefined, undefined, undefined, stubs, detId, 'clan_brain_exception', diag ? Date.now() - startedAt : 0);
        return buildResult(candidates, commit, { error: error.message });
    } finally {
        BotInferenceBudget.settle(reservation, settledUsage);
    }
}

function choose(clan, candidateSnapshot, options = {}) {
    const now = Date.now();
    const diag = Boolean(DiagnosticConfig.developerDiagnostics);
    const candidates = candidateSnapshot?.candidates || [];
    const cfg = options.config || configured();
    const pre = getStore().choosePreflight(
        now, diag, String(candidateSnapshot?.key || ''), number(options.actionId),
        candidateStubs(candidates), candidateSnapshot?.deterministicCandidateId ?? undefined,
        Boolean(candidateSnapshot?.decisionNeeded), Boolean(cfg)
    );
    for (const evicted of pre.evictedKeys) entries.delete(evicted);
    if (pre.action === 'reuse_raw') return entries.get(pre.key)?.result || buildResult(candidates, pre);
    if (pre.action === 'reuse_llm') return { ...entries.get(pre.key)?.result, candidate: findCandidate(candidates, pre.candidateId) };
    if (pre.action === 'fallback') {
        return buildResult(candidates, pre, pre.reusedDecisionKey != null ? { reusedDecisionKey: pre.reusedDecisionKey } : {});
    }
    if (pre.action === 'pending') return { pending: true, key: pre.key, reasonCode: 'clan_llm_pending' };

    const entry = { result: null, promise: null };
    entries.set(pre.key, entry);
    entry.promise = resolveDecision(pre.key, clan, candidateSnapshot, cfg, options).then((res) => {
        entry.result = res;
        return res;
    });
    return { pending: true, key: pre.key, reasonCode: 'clan_llm_pending' };
}

module.exports = {
    MAX_COMPLETION_TOKENS,
    REASON_CODES,
    systemPrompt,
    responseSchema,
    decisionKey,
    configured,
    choose,
    async waitFor(key) {
        const entry = entries.get(key);
        if (!entry) return null;
        return entry.promise ? entry.promise : entry.result;
    },
    metrics() {
        return DiagnosticConfig.developerDiagnostics ? getStore().metrics() : { enabled: false };
    },
    reset() {
        entries.clear();
        getStore().reset();
    }
};
