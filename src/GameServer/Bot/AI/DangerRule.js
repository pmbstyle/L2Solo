'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatDangerConstants', 'botAiCombatDangerLoseChance', 'botAiCombatDangerDecide',
    'botAiCombatDangerOutruns', 'botAiCombatDangerChaseMs', 'botAiCombatDangerReachMs', 'botAiCombatDangerFinishes'
])();
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup'), TendencyRoll = invoke('GameServer/Bot/AI/TendencyRoll');
const ColdRest = invoke('GameServer/Bot/Population/ColdRest'), Valuation = invoke('GameServer/Bot/Economy/EconomicValuation');
const C = addon.botAiCombatDangerConstants();
const loseChance = (survivalRatio) => addon.botAiCombatDangerLoseChance(survivalRatio === undefined ? NaN : Number(survivalRatio), TargetMatchup.SOLO_GATE_MARGIN);

function decide({ hp, maxHp, survivalRatio, attacked = true, canEscape = true, potion = null, restHours = 0, fightHours = 0, deathHours, moneyPrice, riskWeight, roll = 0.5 } = {}) {
    const res = addon.botAiCombatDangerDecide(hp == null ? NaN : Number(hp), maxHp == null ? NaN : Number(maxHp),
        typeof survivalRatio === 'number' ? survivalRatio : NaN, Boolean(attacked), Boolean(canEscape), Boolean(potion),
        Number(potion?.heal) || 0, Number(potion?.price) || 0, restHours === undefined ? 0 : Number(restHours), fightHours === undefined ? 0 : Number(fightHours),
        deathHours === undefined ? NaN : Number(deathHours), typeof moneyPrice === 'number' ? moneyPrice : NaN,
        riskWeight === undefined ? NaN : Number(riskWeight), Number(roll), TargetMatchup.SOLO_GATE_MARGIN);
    if (!res) return null;
    const hours = { fight: res.fightHours };
    if (res.drinkHours !== undefined) hours.drink = res.drinkHours;
    if (res.fleeHours !== undefined) hours.flee = res.fleeHours;
    if (res.sitHours !== undefined) hours.sit = res.sitHours;
    return { action: res.action, loseChance: res.loseChance, hours };
}

function moment({ profiles, enemy, hp, maxHp, mp, maxMp, level, classId, attacked = true, canEscape, potion = null, deathHours, moneyPrice, riskWeight, botId, targetId }) {
    const survival = TargetMatchup.soloSurvival(profiles, enemy), damageRate = TargetMatchup.damageRate(profiles, enemy);
    return decide({ hp, maxHp, survivalRatio: survival.survivalRatio, attacked, canEscape, potion,
        restHours: ColdRest.estimateRestMs({ level, stats: { classId } }, { hp, maxHp, mp, maxMp }) / 3600000,
        fightHours: damageRate > 0 ? enemy.maxHp / damageRate / 3600 : 0, deathHours: Valuation.liveDeathHours(deathHours),
        moneyPrice, riskWeight, roll: TendencyRoll.roll('danger', botId, targetId) });
}

module.exports = {
    LOSE_SLOPE: C.loseSlope, FLEE_EXPOSURE: C.fleeExposure, ROLL_SPREAD: C.rollSpread, CHASE_BREAK_DISTANCE: C.chaseBreakDistance,
    EMERGENCY_RETREAT_DISTANCE: C.emergencyRetreatDistance, RETREAT_PROGRESS_MS: C.retreatProgressMs, MIN_RETREAT_DISTANCE_GAIN: C.minRetreatDistanceGain,
    FINISH_DAMAGE_MARGIN: C.finishDamageMargin, FINISH_HITS: C.finishHits, FINISH_MS: C.finishMs, loseChance, decide, moment,
    outruns: (botSpeed, threatSpeed) => addon.botAiCombatDangerOutruns(Number(botSpeed), Number(threatSpeed)),
    chaseMs: (botSpeed, threatSpeed = 0) => addon.botAiCombatDangerChaseMs(Number(botSpeed), Number(threatSpeed)),
    reachMs: (reach, botSpeed, threatSpeed = 0) => addon.botAiCombatDangerReachMs(Number(reach), Number(botSpeed), Number(threatSpeed)),
    finishes: (targetHp, hit, actionMs) => addon.botAiCombatDangerFinishes(Number(targetHp), Number(hit), Number(actionMs))
};
