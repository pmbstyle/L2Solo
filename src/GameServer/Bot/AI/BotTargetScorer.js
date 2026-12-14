'use strict';
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botTargetScorerPowerRatio',
    'botTargetScorerScore'
])();

const MAX_LEVEL_ADVANTAGE = 8;
const MIN_LEVEL_GAP = -7;
const MAX_VERTICAL_GAP = 1200;
const MIN_SOLO_POWER_RATIO = 0.72;

const roleCode = (r) => (!r ? 0 : r === 'mage' ? 1 : 2);
const number = (value, fallback = 0) => {
    const result = Number(value);
    return Number.isFinite(result) ? result : fallback;
};

function powerRatio(context = {}) {
    return addon.botTargetScorerPowerRatio(
        roleCode(context.botRole),
        Number(context.botPAtk), Number(context.botMAtk), Number(context.botPDef), Number(context.botMaxHp),
        Number(context.npcPAtk), Number(context.npcPDef), Number(context.npcMDef), Number(context.npcMaxHp),
        Number(context.botOffenseRatio)
    ) ?? null;
}

function score(context = {}) {
    if (context.dead || !context.attackable) {
        return { eligible: false, score: -Infinity, reason: 'not_attackable', reasons: ['not_attackable'] };
    }
    if (context.raidEntity) {
        return { eligible: false, score: -Infinity, reason: 'raid_entity_protected', reasons: ['raid_entity_protected'] };
    }
    if (context.retryCooldown) {
        return { eligible: false, score: -Infinity, reason: 'retry_cooldown', reasons: ['retry_cooldown'] };
    }
    const tm = context.targetMatchup;
    if (!context.incomingThreat && tm?.eligible === false) {
        const reason = tm.reason || 'target_resistance';
        return { eligible: false, score: -Infinity, reason, reasons: [reason] };
    }
    const botLevel = Math.max(1, number(context.botLevel, 1));
    const npcLevel = Math.max(1, number(context.npcLevel, botLevel));
    const levelGap = npcLevel - botLevel;
    const verticalGap = Math.max(0, number(context.verticalGap, 0));
    const survivalKnown = Boolean(tm && Number.isFinite(tm.survivalRatio));
    if (!context.incomingThreat && levelGap > MAX_LEVEL_ADVANTAGE) {
        return { eligible: false, score: -Infinity, reason: 'level_too_high', reasons: ['level_too_high'] };
    }
    const minLevelGap = context.allowTrivialTargets && survivalKnown ? 1 - botLevel
        : Math.max(-15, number(context.minLevelGap, MIN_LEVEL_GAP));
    if (!context.incomingThreat && levelGap < minLevelGap) {
        return { eligible: false, score: -Infinity, reason: 'level_too_low', reasons: ['level_too_low'] };
    }
    if (verticalGap > MAX_VERTICAL_GAP) {
        return { eligible: false, score: -Infinity, reason: 'vertical_gap', reasons: ['vertical_gap'] };
    }
    const flags = (context.incomingThreat ? 16 : 0)
        | (tm ? 32 : 0)
        | (tm?.eligible !== false ? 64 : 0)
        | (context.allowTrivialTargets ? 128 : 0)
        | (context.solo === true ? 256 : 0)
        | (context.claimed ? 512 : 0)
        | (context.attackable ? 2 : 0);
    const res = addon.botTargetScorerScore(
        flags,
        tm?.reason ? String(tm.reason) : undefined,
        tm ? Number(tm.penalty) : 0,
        tm ? Number(tm.efficiency) : 0,
        typeof tm?.survivalRatio === 'number' ? tm.survivalRatio : NaN,
        botLevel,
        npcLevel,
        Number(context.distance),
        verticalGap,
        Number(context.minLevelGap),
        context.currentSpotId && context.npcSpotId ? (context.currentSpotId === context.npcSpotId ? 1 : -1) : 0,
        Number(context.socialAllies),
        context.directPath === true ? 1 : context.directPath === false ? -1 : 0,
        roleCode(context.botRole),
        Number(context.botPAtk), Number(context.botMAtk), Number(context.botPDef), Number(context.botMaxHp),
        Number(context.npcPAtk), Number(context.npcPDef), Number(context.npcMDef), Number(context.npcMaxHp),
        Number(context.botOffenseRatio)
    );
    if (!res.hasMetrics) return { eligible: false, score: -Infinity, reason: res.reason, reasons: res.reasons };
    if (!res.eligible) {
        return {
            eligible: false, score: -Infinity, reason: res.reason, reasons: res.reasons,
            powerRatio: res.powerRatio ?? null, levelGap: res.levelGap, distance: res.distance, verticalGap: res.verticalGap
        };
    }
    return {
        eligible: true, score: res.score, reason: res.reason, reasons: res.reasons,
        levelGap: res.levelGap, distance: res.distance, verticalGap: res.verticalGap, powerRatio: res.powerRatio ?? null
    };
}

function rank(candidates) {
    return (candidates || [])
        .filter((candidate) => candidate?.evaluation?.eligible && candidate.evaluation.score > 0)
        .sort((a, b) => b.evaluation.score - a.evaluation.score);
}

module.exports = { MAX_LEVEL_ADVANTAGE, MIN_LEVEL_GAP, MAX_VERTICAL_GAP, MIN_SOLO_POWER_RATIO, powerRatio, rank, score };
