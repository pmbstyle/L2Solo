const addon = require('../../../NativeAddon').createRequiredLoader([
    'botCompanionNavConstants', 'botCompanionNavSameTarget',
    'botCompanionNavTargetKey', 'botCompanionNavNormalizeHead',
    'botCompanionNavPlanMove'
])();
const ActorQueries = require('../../World/ActorSpatialQueries');
const NpcObjectIndex = require('../../World/NpcObjectIndex');

const C = addon.botCompanionNavConstants();
const targetActorCache = new WeakMap();

const rawPoint = (p) => ({ locX: Number(p?.locX), locY: Number(p?.locY), locZ: Number(p?.locZ) });
const pointOf = (actor) => ({
    locX: Number(actor?.fetchLocX?.() ?? actor?.locX ?? 0),
    locY: Number(actor?.fetchLocY?.() ?? actor?.locY ?? 0),
    locZ: Number(actor?.fetchLocZ?.() ?? actor?.locZ ?? 0)
});

function sameTarget(first, second, tolerance = C.targetTolerance) {
    if (!first || !second) return false;
    return addon.botCompanionNavSameTarget(
        Number(first.locX), Number(first.locY), Number(first.locZ),
        Number(second.locX), Number(second.locY), Number(second.locZ), Number(tolerance)
    );
}

function targetKey(kind, target) {
    return addon.botCompanionNavTargetKey(
        kind ? String(kind) : 'companion', Number(target?.actorId || 0),
        Number(target?.locX || 0), Number(target?.locY || 0), Number(target?.locZ || 0)
    );
}

function clear(session) {
    if (session) delete session.companionNavigationRecovery;
}

function resolveTargetActor(target) {
    const actorId = Number(target?.actorId || 0);
    if (!actorId) return null;
    const World = invoke('GameServer/World/World');
    const cached = targetActorCache.get(target);
    if (Number(cached?.fetchId?.() || 0) === actorId
        && (!ActorQueries.native(World) || cached.fetchKind
            || World.registeredActorById(actorId)?.actor === cached)
        && cached.fetchIsOnline?.() !== false && cached.isDead?.() !== true) return cached;
    targetActorCache.delete(target);
    const actor = ActorQueries.byId(World, actorId)?.actor || NpcObjectIndex.find(World, actorId);
    if (actor) targetActorCache.set(target, actor);
    return actor;
}

function refreshTarget(target, targetActor = resolveTargetActor(target)) {
    if (!targetActor) return target;
    target.locX = Number(targetActor.fetchLocX());
    target.locY = Number(targetActor.fetchLocY());
    target.locZ = Number(targetActor.fetchLocZ());
    const head = addon.botCompanionNavNormalizeHead(Number(targetActor.fetchHead?.()));
    if (head != null) target.head = head;
    return target;
}

function move(session, bot, target, kind, options = {}) {
    const targetActor = options.targetActor === undefined ? resolveTargetActor(target) : options.targetActor;
    refreshTarget(target, targetActor);
    const prev = session.companionNavigationRecovery;
    const diag = session?.lastPathfinding;
    const pending = session.pendingPathRequest?.requestedTo;
    const plan = addon.botCompanionNavPlanMove({
        kind: kind ? String(kind) : 'companion',
        targetActorId: Number(target?.actorId || 0),
        target: rawPoint(target),
        prevKey: prev?.key !== undefined ? String(prev.key) : undefined,
        prevFailures: Math.max(0, Math.trunc(Number(prev?.failures || 0))) || 0,
        prevLastFailureAt: Number(prev?.lastFailureAt || 0),
        prevRetryAt: Number(prev?.retryAt || 0),
        prevLastAttemptAt: Number(prev?.lastAttemptAt || 0),
        now: Date.now(),
        botId: Number(bot?.fetchId?.() || 0),
        diagRouteUsable: typeof diag?.routeUsable === 'boolean' ? diag.routeUsable : undefined,
        diagAt: Number(diag?.at || 0),
        diagRequestedTo: diag?.requestedTo && target ? rawPoint(diag.requestedTo) : undefined,
        diagError: diag?.error !== undefined && diag?.error !== null ? String(diag.error) : '',
        pendingRequestedTo: pending && target ? rawPoint(pending) : undefined,
        hasMoveTimer: Boolean(session.moveTimer),
        botInMotion: Boolean(bot.state?.inMotion?.()),
        botTowards: Boolean(bot.state?.fetchTowards?.()),
        rawArrivalRadius: Number(options.arrivalRadius ?? C.defaultArrivalRadius)
    });
    session.companionNavigationRecovery = {
        key: plan.key, failures: plan.failures, lastFailureAt: plan.lastFailureAt,
        retryAt: plan.retryAt, lastAttemptAt: plan.lastAttemptAt
    };
    if (plan.clearTownRoutePlan) session.townRoutePlan = null;
    if (plan.status === 'waiting') {
        return plan.reason
            ? { status: 'waiting', failures: plan.failures, retryAt: plan.retryAt, reason: plan.reason }
            : { status: 'waiting', failures: plan.failures, retryAt: plan.retryAt };
    }
    if (plan.status === 'exhausted') {
        return { status: 'exhausted', failures: plan.failures, diagnostic: (plan.usedCurrentFailureAsDiagnostic ? diag : session.lastPathfinding) || null };
    }
    if (plan.status === 'moving') return { status: 'moving', failures: plan.failures };
    bot.moveTo({
        from: pointOf(bot), to: { ...target }, arrivalRadius: plan.arrivalRadius, pathMaxNodes: plan.pathMaxNodes,
        targetActor, ...(plan.forceRepath ? { forceRepath: true } : {})
    });
    return { status: 'started', failures: plan.failures, forceRepath: plan.forceRepath };
}

module.exports = {
    BASE_RETRY_DELAY_MS: C.baseRetryDelayMs, MAX_RETRY_DELAY_MS: C.maxRetryDelayMs,
    MAX_ROUTE_FAILURES: C.maxRouteFailures, DEFAULT_ARRIVAL_RADIUS: C.defaultArrivalRadius,
    INITIAL_ERRAND_PATH_MAX_NODES: C.initialErrandPathMaxNodes, RECOVERY_ERRAND_PATH_MAX_NODES: C.recoveryErrandPathMaxNodes,
    TARGET_TOLERANCE: C.targetTolerance, clear, move, refreshTarget, resolveTargetActor, sameTarget, targetKey
};
