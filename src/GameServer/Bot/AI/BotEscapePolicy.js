const addon = require('../../../NativeAddon').createRequiredLoader(['botAiCombatEscapeMovementSpeed', 'botAiCombatEscapeAssess'])();
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness'), DangerRule = invoke('GameServer/Bot/AI/DangerRule');
const CHASE_BREAK_DISTANCE = DangerRule.CHASE_BREAK_DISTANCE;

function movementSpeed(actor) {
    const v = actor.state?.fetchWalkin?.() === true ? actor.fetchCollectiveWalkSpd?.() ?? actor.fetchWalkSpd?.() : actor.fetchCollectiveRunSpd?.() ?? actor.fetchRunSpd?.();
    return addon.botAiCombatEscapeMovementSpeed(v === null || v === undefined ? undefined : Number(v)) ?? null;
}

const threatsFor = (bot, target, near = null) => {
    const others = PartyAwareness.npcsAttackingActor(bot, CHASE_BREAK_DISTANCE, near);
    return target ? [target, ...others.filter((n) => n.fetchId() !== target.fetchId())] : others;
};

function assess(session, bot, threats) {
    const botSpeed = movementSpeed(bot), failed = session.retreatFailure;
    const packed = threats.map((t) => (t.isDead?.() || t.state?.fetchDead?.()) ? { dead: true, id: 0, speed: undefined, destId: 0 }
        : { dead: false, id: Number(t.fetchId?.()), speed: movementSpeed(t) ?? undefined, destId: Number(t.fetchDestId?.()) });
    const res = addon.botAiCombatEscapeAssess(Number(bot.fetchId?.()), botSpeed ?? undefined, Boolean(failed),
        failed ? Number(failed.threatId) : NaN, String(failed?.reason || ''), failed?.botSpeed ?? undefined, failed?.threatSpeed ?? undefined, packed);
    if (res.clearFailure) session.retreatFailure = undefined;
    return res.possible ? { possible: true } : { possible: false, reason: res.reason, threat: threats[res.threatIndex], botSpeed: res.botSpeed ?? null, threatSpeed: res.threatSpeed ?? null };
}

const canRetreatFrom = (session, bot, target, near = null) => assess(session, bot, threatsFor(bot, target, near)).possible;
const rememberFailure = (session, bot, threat, reason) => { session.retreatFailure = { threatId: threat.fetchId(), reason, botSpeed: movementSpeed(bot), threatSpeed: movementSpeed(threat) }; };

module.exports = { CHASE_BREAK_DISTANCE, movementSpeed, threatsFor, assess, canRetreatFrom, rememberFailure };
