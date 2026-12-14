const loadNative = require('../../../NativeAddon').createRequiredLoader(['BotInferenceBudgetNative']);
const OpenRouterGateway = invoke('GameServer/Bot/AI/OpenRouterGateway');

const WINDOW_MS = 60 * 1000;
const RESERVATION_TTL_MS = WINDOW_MS;
const GLOBAL_WAITER_TTL_MS = 5 * 60 * 1000;
const MAX_GLOBAL_WAITERS = 256;
let engine = null;
const activeReservations = new Map();
const activeWaiters = new Map();

const native = () => (engine || (engine = new (loadNative().BotInferenceBudgetNative)()));
const actorId = (s) => { const id = Number(s?.actor?.fetchId?.() || s?.characterId || 0); return Number.isInteger(id) && id > 0 ? id : null; };
const numOrUndef = (v) => (v === undefined ? undefined : (Number.isFinite(Number(v)) ? Number(v) : undefined));
const globalCfg = (cfg = OpenRouterGateway.config()) => ({ maxConcurrentRequests: numOrUndef(cfg?.maxConcurrentRequests), maxTokens: numOrUndef(cfg?.maxTokens) });
const usageValue = (u, k) => (!u || typeof u !== 'object' ? undefined : (Number.isFinite(Number(u[k])) && Number(u[k]) >= 0 ? Number(u[k]) : undefined));
const clearTimer = (obj) => { if (obj?._timer) clearTimeout(obj._timer); if (obj) obj._timer = null; };
const formatGlobalStatus = (g) => ({ ...g, nextResetAt: g.nextResetAt ?? null, lastDeniedReason: g.lastDeniedReason ?? null, lastDeniedAt: g.lastDeniedAt ?? null });
const formatStatus = (s) => {
    const { hasLastDeniedAt, ...rest } = s;
    const out = { ...rest, nextResetAt: s.nextResetAt ?? null, lastDeniedReason: s.lastDeniedReason ?? null, global: formatGlobalStatus(s.global) };
    if (hasLastDeniedAt) out.lastDeniedAt = s.lastDeniedAt ?? null; else delete out.lastDeniedAt;
    return out;
};

function completeWaiter(waiterId, result) {
    const waiter = activeWaiters.get(waiterId);
    if (!waiter) return false;
    activeWaiters.delete(waiterId);
    if (waiter.timer) clearTimeout(waiter.timer);
    waiter.resolve(result);
    return true;
}

function createReservationHandle(r) {
    const handle = { ...r };
    const timer = setTimeout(() => applyEffects(native().expireReservation(r.seqId, Date.now(), globalCfg()).effects), RESERVATION_TTL_MS);
    timer.unref?.();
    handle._timer = timer;
    activeReservations.set(r.seqId, handle);
    return handle;
}

function formatReserveOutcome(o) {
    if (!o.ok) return o.reason === 'missing_bot' ? { ok: false, reason: 'missing_bot' } : { ok: false, reason: o.reason, retryAfterMs: o.retryAfterMs ?? 0, status: null };
    if (o.queued) {
        let resolveReady;
        const ready = new Promise((resolve) => { resolveReady = resolve; });
        const timer = setTimeout(() => {
            if (!activeWaiters.has(o.waiterId)) return;
            native().cancelWaiter(o.waiterId);
            completeWaiter(o.waiterId, { ok: false, reason: 'inference_budget_queue_timeout', retryAfterMs: 0, status: null });
        }, GLOBAL_WAITER_TTL_MS);
        timer.unref?.();
        activeWaiters.set(o.waiterId, { resolve: resolveReady, timer });
        return { ok: true, bypassed: true, queued: true, reservation: null, ready, status: formatStatus(o.status) };
    }
    return { ok: true, bypassed: o.bypassed, reservation: createReservationHandle(o.reservation), status: formatStatus(o.status) };
}

function applyEffects(effects) {
    if (!effects) return;
    for (const seqId of effects.expiredSeqIds) {
        const handle = activeReservations.get(seqId);
        if (!handle) continue;
        activeReservations.delete(seqId);
        clearTimer(handle);
        handle.expired = true;
        handle.settled = true;
    }
    for (const waiterId of effects.cancelledWaiterIds) completeWaiter(waiterId, { ok: false, reason: 'inference_budget_reset' });
    for (const pumped of effects.pumpedWaiters) completeWaiter(pumped.waiterId, formatReserveOutcome(pumped.outcome));
}

function reserve(session, input = {}) {
    const id = actorId(session);
    if (!id) return { ok: false, reason: 'missing_bot' };
    const cfg = OpenRouterGateway.config();
    const out = native().reserve(id, {
        now: Number(input?.now || Date.now()), pumpNow: Date.now(), bypass: input?.bypass === true,
        maxRequests: numOrUndef(input?.maxRequests), promptBudget: numOrUndef(input?.promptBudget),
        completionBudget: numOrUndef(input?.completionBudget), estimatedPromptTokens: numOrUndef(input?.estimatedPromptTokens),
        maxCompletionTokens: Math.max(0, numOrUndef(input?.maxCompletionTokens ?? cfg?.maxTokens) ?? 0),
        event: String(input?.event || 'hot_decision'), priority: String(input?.priority || 'normal')
    }, globalCfg(cfg));
    applyEffects(out.effects);
    return formatReserveOutcome(out.outcome);
}

const reserveForBotId = (botId, input = {}) => reserve({ characterId: Number(botId) }, input);

function markStarted(reservation) {
    if (!reservation || reservation.settled || !Number.isInteger(reservation.seqId) || !native().markStarted(reservation.seqId)) return false;
    reservation.active = true;
    clearTimer(reservation);
    return true;
}

function settle(reservation, usage = null) {
    if (!reservation || reservation.settled || !Number.isInteger(reservation.seqId)) return false;
    const cost = usage?.cost != null && Number.isFinite(Number(usage.cost)) ? Number(usage.cost) : undefined;
    const out = native().settle(reservation.seqId, {
        promptTokens: usageValue(usage, 'promptTokens'), completionTokens: usageValue(usage, 'completionTokens'), cost
    }, Date.now(), globalCfg());
    if (!out.settled) return false;
    clearTimer(reservation);
    activeReservations.delete(reservation.seqId);
    Object.assign(reservation, {
        promptTokens: out.promptTokens, completionTokens: out.completionTokens, totalTokens: out.totalTokens, cost: out.cost ?? null, settled: true
    });
    applyEffects(out.effects);
    return true;
}

function globalStatus(now = Date.now()) {
    const out = native().globalStatus(now === undefined ? Date.now() : Number(now), Date.now(), globalCfg());
    applyEffects(out.effects);
    return formatGlobalStatus(out.status);
}

function status(session, now = Date.now()) {
    const out = native().status(actorId(session) ?? undefined, now === undefined ? Date.now() : Number(now), Date.now(), globalCfg());
    applyEffects(out.effects);
    return formatStatus(out.status);
}

function reset(session = null) {
    if (session) {
        const id = actorId(session);
        applyEffects(native().resetBot(id ?? undefined, Date.now(), globalCfg()));
        if (id) for (const [seqId, h] of activeReservations) if (h.botId === id) { clearTimer(h); h.settled = true; h.expired = true; activeReservations.delete(seqId); }
        return;
    }
    native().resetAll();
    for (const h of activeReservations.values()) { clearTimer(h); h.settled = true; h.expired = true; }
    activeReservations.clear();
    for (const waiterId of [...activeWaiters.keys()]) completeWaiter(waiterId, { ok: false, reason: 'inference_budget_reset' });
}

module.exports = {
    WINDOW_MS, RESERVATION_TTL_MS, GLOBAL_WAITER_TTL_MS, MAX_GLOBAL_WAITERS,
    reserve, reserveForBotId, markStarted, settle, status, snapshot: status, globalStatus, reset,
    bucketCount() { return native().bucketCount(); }
};
