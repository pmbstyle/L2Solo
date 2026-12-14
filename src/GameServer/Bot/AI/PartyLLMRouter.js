const OpenRouterGateway = invoke('GameServer/Bot/AI/OpenRouterGateway');
const LangfuseTracing = invoke('GameServer/Bot/AI/LangfuseTracing');
const Budget = require('./BotInferenceBudget');
const addon = require('../../../NativeAddon').createRequiredLoader(['botAiDialogueRouterBuildPrompt', 'botAiDialogueRouterNormalize'])();

const ROUTER_MAX_TOKENS = 512;
const ROUTER_SCHEMA = {
    name: 'party_chat_route',
    schema: {
        type: 'object',
        properties: {
            route: { type: 'string', enum: ['bot', 'party', 'clarify', 'none'] },
            botId: { type: ['number', 'null'] }, intent: { type: 'string' },
            confidence: { type: 'number', minimum: 0, maximum: 1 }, reason: { type: 'string' }
        },
        required: ['route', 'botId', 'intent', 'confidence', 'reason'], additionalProperties: false
    }
};
const config = () => { const gw = OpenRouterGateway.config(); return { ...gw, model: String(gw.partyRouterModel || '').trim() }; };
const enabled = () => OpenRouterGateway.isConfigured(config());

function normalizeData(data, candidates, group = 'party') {
    const botIdNum = data?.botId === null || data?.botId === undefined ? undefined : Number(data.botId);
    const out = addon.botAiDialogueRouterNormalize(
        data?.route == null ? undefined : String(data.route), botIdNum, data?.intent == null ? undefined : String(data.intent),
        data?.confidence == null ? undefined : Number(data.confidence), data?.reason == null ? undefined : String(data.reason),
        group, candidates.map((c) => Number(c?.id))
    );
    const candidate = out.candidateIndex != null ? candidates[out.candidateIndex] || null : null;
    const diag = invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true;
    const base = { ok: out.ok, route: out.route, candidate, intent: out.intent, confidence: out.confidence, reason: out.reason, data };
    base.traceOutput = diag ? (out.ok ? { ok: true, route: out.route, candidateId: candidate?.id ?? null, intent: out.intent, confidence: out.confidence, reason: out.reason, data } : { ...base, candidate: null }) : null;
    return base;
}

async function route(input = {}) {
    const cfg = config();
    if (!OpenRouterGateway.isConfigured(cfg)) return { ok: false, route: 'none', candidate: null, reason: 'disabled', telemetry: null };
    const candidates = Array.isArray(input.candidates) ? input.candidates : [];
    if (!candidates.length) return { ok: false, route: 'none', candidate: null, reason: 'no_candidates', telemetry: null };

    const built = addon.botAiDialogueRouterBuildPrompt(
        String(input.text || ''), input.channel == null ? undefined : String(input.channel),
        (input.dialogueState?.recentTurns || []).map((t) => ({ role: String(t.role || ''), botId: t.botId == null ? undefined : String(t.botId), name: t.name ? String(t.name) : undefined, text: String(t.text || ''), channel: String(t.channel || '') })),
        candidates.map((c) => ({ idNum: typeof c?.id === 'number' ? c.id : undefined, idStr: c?.id == null ? undefined : String(c.id), name: String(c?.name || ''), role: String(c?.role || 'dps'), companion: c?.companion === true }))
    );
    const { group, channel } = built, botId = input.playerSession?.actor?.fetchId?.() || null;
    const userPayload = {
        message: built.message, channel, ...(channel === 'clan_chat' ? { player: { id: botId, name: input.playerSession?.actor?.fetchName?.() || '' } } : {}),
        selectedBotId: input.selectedBotId ?? null, inFlightBotId: input.dialogueState?.inFlightBotId ?? null, lastDeliveredBotId: input.dialogueState?.lastDeliveredBotId ?? null,
        [channel === 'clan_chat' ? 'recentClanTurns' : 'recentPartyTurns']: built.recentTurns.map((t) => ({ role: t.role, botId: t.botId ?? undefined, ...(t.name ? { name: t.name } : {}), text: t.text })),
        candidates: built.cards.map((c, i) => ({ id: candidates[i]?.id ?? null, name: c.name, role: c.role, companion: c.companion, lastSpoke: c.lastSpoke ?? null }))
    };
    const responseSchema = group === 'clan' ? { name: 'clan_chat_route', schema: { ...ROUTER_SCHEMA.schema, properties: { ...ROUTER_SCHEMA.schema.properties, route: { type: 'string', enum: ['bot', 'clan', 'clarify', 'none'] } } } } : ROUTER_SCHEMA;
    const metadata = invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true
        ? { event: `${group}_chat_route`, source: `${group}_router`, channel, playerId: botId, candidateCount: candidates.length, model: cfg.model, sessionId: `${group}-chat:${botId || 'unknown'}` } : null;

    return LangfuseTracing.withObservation(`${group}.router.generation`, userPayload, metadata, async () => {
        const admission = Budget.reserveForBotId(candidates[0].id, {
            event: `${group}_router`, bypass: true, priority: 'interactive',
            estimatedPromptTokens: Math.ceil(JSON.stringify(userPayload).length / 4), maxCompletionTokens: ROUTER_MAX_TOKENS
        });
        const granted = admission.ready ? await admission.ready : admission;
        if (!granted?.ok) return { ok: false, route: 'none', reason: granted?.reason || 'budget_denied' };
        let result;
        try {
            Budget.markStarted(granted.reservation);
            result = await OpenRouterGateway.request({
                config: { ...cfg, model: cfg.model, maxTokens: ROUTER_MAX_TOKENS, timeoutMs: group === 'clan' ? 60000 : 0 },
                requestId: `${group}-router:${botId || 'unknown'}:${Date.now()}`, sessionId: `${group}-router:${botId || 'unknown'}`,
                circuitKey: `${group}-router`, source: `${group}_router`, playerId: botId, interactive: false,
                messages: [{ role: 'system', content: built.systemPrompt }, { role: 'user', content: JSON.stringify(userPayload) }],
                responseSchema, repairSchema: true
            });
        } finally { Budget.settle(granted.reservation, result?.usage); }
        if (!result?.ok) return { ok: false, route: 'none', candidate: null, reason: result?.reason || 'router_provider_error', telemetry: result?.telemetry || null };
        return { ...normalizeData(result.data, candidates, group), telemetry: result.telemetry || null, usage: result.usage || null };
    }, 'chain');
}

module.exports = { ROUTER_MAX_TOKENS, ROUTER_SCHEMA, config, enabled, route };
