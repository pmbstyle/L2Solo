const BotToolAudit = invoke('GameServer/Bot/AI/BotToolAudit');
const HotBotPolicyOverlay = invoke('GameServer/Bot/AI/HotBotPolicyOverlay');
const LangfuseTracing = invoke('GameServer/Bot/AI/LangfuseTracing');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPvpToolText', 'botAiPvpToolWorldRevision', 'botAiPvpToolNormalizeDefinition',
    'botAiPvpToolPrepareExecution', 'botAiPvpToolNormalizeResult'
])();

const definitions = new Map();
const text = (value, max = 160) => addon.botAiPvpToolText(value ? String(value) : undefined, max);
const actorId = (session) => Number(session?.actor?.fetchId?.() || 0);
const playerId = (ctx) => Number(ctx?.requestContext?.playerSession?.actor?.fetchId?.() || ctx?.requestContext?.playerId || 0) || null;
const turnId = (ctx) => text(ctx?.requestContext?.conversationTurn?.turnId || ctx?.requestContext?.requestId || ctx?.decision?.turnId, 128) || null;
const isAvailable = (def, session) => typeof def.available !== 'function' || def.available(session) !== false;
const readLoc = (read) => { try { return Number(read?.() || 0); } catch { return 0; } };

function worldRevision(session) {
    const actor = session?.actor;
    if (!actor) return 'missing';
    const leader = session.partyCompanion === true ? session.followPlayerSession : null;
    const ps = leader?.partyCompanionSettings || {};
    const store = actor.fetchPrivateStore?.();
    return addon.botAiPvpToolWorldRevision({
        hasActor: true, actorId: actorId(session), plan: String(session.plan || ''),
        locX: readLoc(actor.fetchLocX), locY: readLoc(actor.fetchLocY), locZ: readLoc(actor.fetchLocZ),
        destOrTargetId: Number(actor.fetchDestId?.() || session.currentTargetId || 0),
        isDead: Boolean(actor.isDead?.()), partyCompanion: session.partyCompanion === true, botStay: session.botStay === true,
        inventoryLen: (actor.backpack?.fetchItems?.() || []).length,
        overlayUpdatedAt: Number(HotBotPolicyOverlay.get(session)?.updatedAt || 0),
        pullMode: String(ps.pullMode || ''), pullerId: Number(ps.pullerId || 0),
        activeTradeId: String(session.activeTrade?.id || ''),
        activeTradeBotItems: Number(session.activeTrade?.botItems?.size || 0),
        activeTradePlayerItems: Number(session.activeTrade?.playerItems?.size || 0),
        activeNegId: String(session.activeNegotiation?.id || ''), activeNegState: String(session.activeNegotiation?.state || ''),
        activeNegRound: Number(session.activeNegotiation?.round || 0),
        activeNegPrice: Number(session.activeNegotiation?.currentUnitPrice || 0),
        storeRevision: Number(store?.revision || 0), storeRepricing: store?.repricing === true,
        storeLines: Array.isArray(store?.items) ? store.items.map((l) => ({ selfId: Number(l.selfId), count: Number(l.count), price: Number(l.price) })) : []
    });
}

function register(definition) {
    if (!definition?.name) throw new Error('tool name is required');
    const norm = addon.botAiPvpToolNormalizeDefinition(
        String(definition.name), definition.mutating,
        definition.description == null ? undefined : String(definition.description),
        definition.kind == null ? undefined : String(definition.kind),
        definition.risk == null ? undefined : String(definition.risk)
    );
    const entry = { ...definition, ...norm, parameters: definition.parameters ?? null };
    definitions.set(norm.name, entry);
    return entry;
}

const descriptors = (session = null) => [...definitions.values()].filter((d) => isAvailable(d, session))
    .map((d) => ({ action: d.name, description: d.description, kind: d.kind, risk: d.risk, parameters: d.parameters || null }));
const availableNames = (session = null) => descriptors(session).map((d) => d.action);

function audit(context, outcome, reason, meta = {}) {
    const args = { ...(context.decision || {}) };
    delete args.usage;
    delete args.llmTelemetry;
    const diag = invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true;
    const observation = LangfuseTracing.startObservation(
        `bot.tool.${text(context.decision?.action || 'unknown', 64)}`,
        diag ? { action: context.decision?.action || null, arguments: args, expectedWorldRevision: context.expectedWorldRevision || null } : null,
        diag ? { botId: actorId(context.session), playerId: playerId(context), turnId: turnId(context), workflowId: meta.workflowId || null, outcome, reason, phase: outcome === 'requested' ? 'request' : 'result' } : null,
        'tool'
    );
    const status = outcome === 'rejected' ? LangfuseTracing.observationStatus({ applied: false, reason }) : {};
    observation?.end({ outcome, reason, phase: outcome === 'requested' ? 'request' : 'result', ...meta }, status);
    BotToolAudit.record({
        playerId: playerId(context), botId: actorId(context.session), turnId: turnId(context),
        toolName: context.decision?.action, outcome, reason,
        worldRevision: context.expectedWorldRevision || worldRevision(context.session), meta
    }).catch(() => {});
}

function execute(context = {}) {
    const session = context.session, decision = context.decision || {};
    const rawAction = text(decision.action, 64), definition = definitions.get(rawAction);
    const currentRevision = worldRevision(session);
    const expectedRevision = context.expectedWorldRevision || decision.worldRevision || null;
    const currentTurn = turnId(context), pId = playerId(context);
    const mutationStore = session && (session.botToolExecutions ||= new Map());
    const mKey = currentTurn && rawAction ? `${currentTurn}:${pId || 'none'}:${rawAction}` : null;
    const prep = addon.botAiPvpToolPrepareExecution({
        rawAction: decision.action ? String(decision.action) : undefined,
        hasDefinition: !!definition, defMutating: !!definition?.mutating,
        sessionPlan: session?.plan == null ? undefined : String(session.plan),
        currentTurn: currentTurn ?? undefined, playerId: pId ?? undefined,
        expectedRevision: expectedRevision ? String(expectedRevision) : undefined, currentRevision,
        confidence: decision.confidence ? Number(decision.confidence) : 0,
        hasExistingMutation: !!(definition?.mutating && mutationStore && mKey && mutationStore.has(mKey)),
        hasPriorTurnMutation: !!(definition?.mutating && mutationStore && currentTurn && [...mutationStore.keys()].some((k) => k.startsWith(`${currentTurn}:`)))
    });
    const ctx = { ...context, decision: { ...decision, action: prep.action } };
    const norm = (applied, reason, extra = {}) => {
        const r = addon.botAiPvpToolNormalizeResult(!!applied, reason ? String(reason) : undefined, extra?.outcome ? String(extra.outcome) : undefined);
        return { ...extra, applied: r.applied, reason: r.reason, _auditOutcome: r.auditOutcome };
    };
    const reject = (reason, meta) => {
        const { _auditOutcome, ...out } = norm(false, reason);
        audit(ctx, _auditOutcome, out.reason, meta);
        return out;
    };

    audit(ctx, 'requested', 'requested', { expectedRevision, currentRevision, freshness: prep.freshness });
    if (prep.earlyRejectReason) return reject(prep.earlyRejectReason);
    if (prep.isReplay) {
        const prev = mutationStore.get(prep.mutationKey);
        const replay = (res) => {
            audit(ctx, norm(res?.applied, res?.reason, res || {})._auditOutcome, 'idempotent_replay');
            return { ...res, idempotent: true };
        };
        return prev && typeof prev.then === 'function' ? prev.then(replay) : replay(prev);
    }
    if (!isAvailable(definition, session)) return reject('tool_unavailable');
    if (prep.postAvailRejectReason) {
        return reject(prep.postAvailRejectReason, prep.postAvailRejectReason === 'stale_world_state' ? { expectedRevision, currentRevision, freshness: 'strict' } : undefined);
    }
    if (typeof definition.authorize === 'function' && definition.authorize(context) === false) return reject('not_authorized');
    if (typeof definition.validate === 'function') {
        const v = definition.validate(context);
        if (v !== true && v !== undefined) return reject(v || 'invalid_arguments');
    }

    const finalize = (outcome) => {
        const { _auditOutcome, ...normalized } = norm(outcome?.applied, outcome?.reason, outcome || {});
        if (definition.mutating && mutationStore && prep.mutationKey) mutationStore.set(prep.mutationKey, normalized);
        audit(ctx, _auditOutcome, normalized.reason, { idempotent: false, currentRevision: worldRevision(session), workflowId: normalized.workflowId || normalized.workflow?.id || null });
        return normalized;
    };
    let outcome;
    try { outcome = definition.execute(context); } catch (error) { outcome = { applied: false, reason: `tool_error:${text(error.message, 120)}` }; }
    if (outcome && typeof outcome.then === 'function') {
        const pending = outcome.then(finalize).catch((error) => finalize({ applied: false, reason: `tool_error:${text(error.message, 120)}` }));
        if (definition.mutating && mutationStore && prep.mutationKey) mutationStore.set(prep.mutationKey, pending);
        return pending;
    }
    return finalize(outcome);
}

module.exports = { register, execute, descriptors, availableNames, worldRevision, reset() { definitions.clear(); } };