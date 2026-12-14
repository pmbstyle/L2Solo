const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatArcherConstants', 'botAiCombatArcherDistance', 'botAiCombatArcherIsAutonomous', 'botAiCombatArcherRepositionStep'
])();
const BotRoles = invoke('GameServer/Bot/AI/BotRoles'), BotRetreatPlanner = invoke('GameServer/Bot/AI/BotRetreatPlanner'), C = addon.botAiCombatArcherConstants();

const distance2d = (a, b) => addon.botAiCombatArcherDistance(Number(a?.fetchLocX?.() || 0), Number(a?.fetchLocY?.() || 0), Number(b?.fetchLocX?.() || 0), Number(b?.fetchLocY?.() || 0));
const isAutonomousArcher = (session, bot, target, role = BotRoles.inferRole(bot)) => addon.botAiCombatArcherIsAutonomous(
    String(role || ''), String(bot?.backpack?.fetchTotalWeaponKind?.() || ''), session?.partyCompanion === true,
    Boolean(session?.followPlayerSession), target?.fetchAttackable?.() === true, target?.isDead?.() === true);
const record = (session, target, action, reason, distance, extra = {}) => {
    session.lastCombatDecision = { action, role: 'archer', reason, targetId: target.fetchId(), distance: Math.round(distance), ...extra, at: Date.now() };
};

function reposition(session, bot, target, options = {}) {
    const autonomous = isAutonomousArcher(session, bot, target, options.role || BotRoles.inferRole(bot));
    const targetId = autonomous ? Number(target.fetchId()) : 0, now = Date.now();
    const step = addon.botAiCombatArcherRepositionStep(autonomous, Number(bot?.fetchLocX?.() || 0), Number(bot?.fetchLocY?.() || 0),
        Number(target?.fetchLocX?.() || 0), Number(target?.fetchLocY?.() || 0), Boolean(bot?.state?.fetchTowards?.()), Boolean(bot?.state?.fetchCasts?.()),
        targetId, session?.archerKiteFailureTargetId === undefined ? NaN : Number(session.archerKiteFailureTargetId),
        Number(session?.archerKiteFailureAt || 0), Number(session?.nextArcherKiteAt || 0), now);
    if (step.kind === 0) return false;
    if (step.kind === 1) return (record(session, target, 'hold_range', 'kite_in_progress', step.distance), true);
    if (step.kind === 2) return (record(session, target, 'kite_failed', 'retreat_unusable', step.distance, { routeUsable: false, retryAt: step.retryAt }), false);
    if (step.kind === 3) return (record(session, target, 'hold_range', 'kite_cooldown', step.distance, { retryAt: step.retryAt }), true);
    session.nextArcherKiteAt = now + C.cooldownMs;
    const retreat = BotRetreatPlanner.retreat(session, bot, target, { distance: C.retreatDistance, requireSafe: true });
    if (retreat?.safe !== true) {
        session.archerKiteFailureTargetId = targetId; session.archerKiteFailureAt = now; session.nextArcherKiteAt = undefined;
        record(session, target, 'kite_failed', retreat?.routeUsable === true ? 'retreat_unsafe' : 'retreat_unusable', step.distance, {
            retreatDistance: C.retreatDistance, routeSafe: retreat?.safe === true, routeUsable: retreat?.routeUsable === true, retryAt: now + C.failureRetryMs });
        return false;
    }
    session.archerKiteFailureTargetId = undefined; session.archerKiteFailureAt = undefined;
    record(session, target, 'kite', 'target_too_close', step.distance, { retreatDistance: C.retreatDistance, routeSafe: retreat.safe, routeUsable: retreat.routeUsable });
    return true;
}

module.exports = {
    ARCHER_KITE_TRIGGER_DISTANCE: C.triggerDistance, ARCHER_KITE_RETREAT_DISTANCE: C.retreatDistance,
    ARCHER_KITE_COOLDOWN_MS: C.cooldownMs, ARCHER_KITE_FAILURE_RETRY_MS: C.failureRetryMs, distance2d, isAutonomousArcher, reposition
};
