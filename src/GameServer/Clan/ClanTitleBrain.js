const NativeAddon = require('../../NativeAddon');
const loadNative = typeof NativeAddon?.createRequiredLoader === 'function' ? NativeAddon.createRequiredLoader([
    'botPopCbTitleBrainSystemPrompt', 'botPopCbTitleBrainCompletionTokenLimit', 'BotPopCbTitleBrainStore'
]) : null;
let cachedNative = null, cachedStore = null;
const requireNative = () => { if (!loadNative) throw new Error('NativeAddon.createRequiredLoader is required'); return (cachedNative ||= loadNative()); };
const getStore = () => (cachedStore ||= new (requireNative().BotPopCbTitleBrainStore)());
const DiagnosticConfig = require('../Bot/Population/PopulationConfig');
const Config = invoke('GameServer/Clan/ClanSimulationConfig');
const ContextAssembler = invoke('GameServer/Clan/ClanContextAssembler');
const OpenRouterGateway = invoke('GameServer/Bot/AI/OpenRouterGateway');
const BotInferenceBudget = invoke('GameServer/Bot/AI/BotInferenceBudget');

const MAX_COMPLETION_TOKENS = 400;
const REQUEST_TIMEOUT_MS = 30 * 1000;
const entries = new Map();

const number = (value, fallback = 0) => { const p = Number(value); return Number.isFinite(p) ? p : fallback; };
const systemPrompt = () => requireNative().botPopCbTitleBrainSystemPrompt();
const completionTokenLimit = (memberCount) => requireNative().botPopCbTitleBrainCompletionTokenLimit(number(memberCount));

function responseSchema(memberIds = []) {
    return {
        type: 'object',
        properties: {
            assignments: {
                type: 'array',
                minItems: memberIds.length,
                maxItems: memberIds.length,
                items: {
                    type: 'object',
                    properties: {
                        characterId: { type: 'integer', enum: memberIds },
                        title: { type: 'string', minLength: 2, maxLength: 32 }
                    },
                    required: ['characterId', 'title'],
                    additionalProperties: false
                }
            }
        },
        required: ['assignments'],
        additionalProperties: false
    };
}

function configured() {
    const cfg = OpenRouterGateway.config({ maxTokens: MAX_COMPLETION_TOKENS, timeoutMs: REQUEST_TIMEOUT_MS, reasoningEffort: 'off' });
    return Config.llmTitleManagementEnabled !== false && OpenRouterGateway.isConfigured(cfg) ? cfg : null;
}

async function resolveDecision(key, clan, snapshot, cfg) {
    const diag = Boolean(DiagnosticConfig.developerDiagnostics);
    const startedAt = diag ? Date.now() : 0;
    let reservation = null;
    let settledUsage = null;
    try {
        const memberIds = snapshot.missingMemberIds;
        const maxCompletionTokens = completionTokenLimit(memberIds.length);
        const estimatedPromptTokens = ContextAssembler.estimateTokens({ messages: [systemPrompt(), snapshot.context], schema: responseSchema(memberIds) });
        getStore().recordEstimatedTokens(diag, number(estimatedPromptTokens));
        const admission = BotInferenceBudget.reserveForBotId(clan.leaderId, {
            estimatedPromptTokens, maxCompletionTokens, maxRequests: 2,
            promptBudget: 3500, completionBudget: 1500, event: 'clan_titles', priority: 'background'
        });
        if (!admission.ok) {
            getStore().recordBudgetDenied(key, Date.now(), diag, diag ? Date.now() - startedAt : 0);
            return { ok: false, retryable: true, code: admission.reason, inferenceDenied: true };
        }
        reservation = admission.reservation;
        BotInferenceBudget.markStarted(reservation);
        const result = await OpenRouterGateway.request({
            config: { ...cfg, maxTokens: maxCompletionTokens }, circuitKey: 'clan-titles',
            requestId: `clan-titles-${number(clan.id)}-${Date.now()}`, sessionId: `autonomous-clan:${number(clan.id)}`,
            source: 'clan_title_brain', botId: number(clan.leaderId),
            messages: [{ role: 'system', content: systemPrompt() }, { role: 'user', content: JSON.stringify(snapshot.context) }],
            responseSchema: { name: 'clan_title_assignments', schema: responseSchema(memberIds) },
            repairSchema: true
        });
        settledUsage = result.usage || null;
        const usage = result.usage || result.telemetry?.usage || {};
        const latency = diag ? Date.now() - startedAt : 0;
        const failCode = result.ok ? undefined : String(result.reason || result.telemetry?.outcome || 'llm_failed');
        getStore().commitResolution(
            key, Date.now(), diag, Boolean(result.ok), failCode,
            number(usage.promptTokens), number(usage.completionTokens), number(usage.cost), latency
        );
        if (!result.ok) return { ok: false, retryable: true, code: failCode };
        return {
            ok: true, source: 'llm', assignments: result.data?.assignments || [],
            usage: result.usage || null, telemetry: result.telemetry || null, estimatedPromptTokens
        };
    } catch (error) {
        getStore().commitResolution(key, Date.now(), diag, false, 'clan_title_brain_exception', 0, 0, 0, diag ? Date.now() - startedAt : 0);
        return { ok: false, retryable: true, code: 'clan_title_brain_exception', error: error.message };
    } finally {
        BotInferenceBudget.settle(reservation, settledUsage);
    }
}

function choose(clan, snapshot, options = {}) {
    const diag = Boolean(DiagnosticConfig.developerDiagnostics);
    const cfg = options.config || configured();
    const pre = getStore().choosePreflight(String(snapshot.key || ''), Date.now(), diag, Boolean(cfg));
    for (const evicted of pre.evictedKeys) entries.delete(evicted);
    if (pre.action === 'reuse') return entries.get(pre.key)?.result;
    if (pre.action === 'pending') return { pending: true, key: pre.key, code: 'clan_title_llm_pending' };
    if (pre.action === 'disabled') return { pending: false, ok: false, retryable: false, code: 'llm_titles_not_configured' };

    const entry = { result: null, promise: null };
    entries.set(pre.key, entry);
    entry.promise = resolveDecision(pre.key, clan, snapshot, cfg).then((res) => {
        entry.result = res;
        return res;
    });
    return { pending: true, key: pre.key, code: 'clan_title_llm_pending' };
}

module.exports = {
    MAX_COMPLETION_TOKENS,
    completionTokenLimit,
    systemPrompt,
    responseSchema,
    configured,
    choose,
    async waitFor(key) {
        const entry = entries.get(key);
        if (!entry) return null;
        return entry.promise || entry.result;
    },
    forget(key) {
        const k = String(key || '');
        entries.delete(k);
        getStore().forget(k);
    },
    metrics() {
        return DiagnosticConfig.developerDiagnostics ? getStore().metrics() : { enabled: false };
    },
    reset() {
        entries.clear();
        getStore().reset();
    }
};
