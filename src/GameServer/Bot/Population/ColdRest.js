'use strict';
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ColdCombatProfileNative = require('./ColdCombatProfileNative');
const WorldDataNative = require('../../WorldDataNative');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopRestMidpointBand', 'botPopRestSeconds', 'botPopRestEstimate'
])();

const midpointBand = (levelBand) => addon.botPopRestMidpointBand(levelBand ? String(levelBand) : '');

function treeProfile(classId, level) {
    const pairs = WorldDataNative.current().treePassives(classId, level);
    const skills = new Array(pairs.length / 2);
    for (let i = 0; i < pairs.length; i += 2) skills[i >> 1] = { selfId: pairs[i], level: pairs[i + 1], passive: true };
    return { skills, equipment: {}, effects: [] };
}

function resolveRestArgs(state, options) {
    const level = Math.max(1, Number(state.level || midpointBand(state.levelBand)) || 1);
    const classId = Number(state.stats?.classId ?? state.classId);
    const timestamp = options.timestamp ?? Date.now();
    const profile = options.profile || (state.characterId ? ColdCombatProfile.profileFor(state, timestamp) : null);
    const src = options.stats || (profile && profile.men && profile.con ? profile : null);
    const conOpt = src ? (Number(src.con) || 1) : NaN;
    const menOpt = src ? (Number(src.men) || 1) : NaN;
    return {
        classId,
        level,
        conOpt,
        menOpt,
        hpMul: Number(options.hpMultiplier) || 1,
        mpMul: Number(options.mpMultiplier) || 1,
        profile,
        timestamp
    };
}

function coldRestRegenPerTick(state, options = {}) {
    const a = resolveRestArgs(state, options);
    const posture = options.moving === true ? 2 : options.standing === true ? 1 : 0;
    return ColdCombatProfileNative.evalRestRegen(
        a.classId, a.level, a.conOpt, a.menOpt, posture, a.hpMul, a.mpMul, a.profile, a.timestamp
    );
}

function requiresManaRecovery(state, options = {}) {
    if (typeof options.requireMana === 'boolean') return options.requireMana;
    return RestPolicy.sitsForMana(state, options.party === true);
}

function restRegenPerTick(state, missingHp, missingMp, options = {}) {
    const a = resolveRestArgs(state, options);
    const d = ColdCombatProfileNative.evalRestDecision(
        a.classId, a.level, a.conOpt, a.menOpt, a.hpMul, a.mpMul,
        missingHp, missingMp, requiresManaRecovery(state, options), a.profile, a.timestamp
    );
    return d.isStanding ? { ...d.standing, standing: true } : d.seated;
}

function restMpPerTick(state, options = {}) {
    const a = resolveRestArgs(state, options);
    const d = ColdCombatProfileNative.evalRestDecision(
        a.classId, a.level, a.conOpt, a.menOpt, a.hpMul, a.mpMul, 0, 1, true, a.profile, a.timestamp
    );
    return Math.max(d.seated.mp, d.standing.mp);
}

function restSeconds(state, missingHp, missingMp, options = {}) {
    const requireMana = Boolean(requiresManaRecovery(state, options));
    if (options.regen) {
        return addon.botPopRestSeconds(Number(missingHp), Number(missingMp), Number(options.regen.hp), Number(options.regen.mp), requireMana);
    }
    const a = resolveRestArgs(state, options);
    return ColdCombatProfileNative.evalRestDecision(
        a.classId, a.level, a.conOpt, a.menOpt, a.hpMul, a.mpMul,
        missingHp, missingMp, requireMana, a.profile, a.timestamp
    ).restSeconds;
}

function estimateRestMs(state, vitals, options = {}) {
    const maxHp = Number(vitals.maxHp || vitals.hp || 1), maxMp = Number(vitals.maxMp || vitals.mp || 1);
    const line = options.line || { hp: 1, mp: 1 }, regen = options.regen, requireMana = Boolean(requiresManaRecovery(state, options));
    if (regen) return addon.botPopRestEstimate(
        Number(vitals.hp || 0), maxHp, Number(vitals.mp || 0), maxMp,
        Number(line.hp), Number(line.mp), true, Number(regen.hp), Number(regen.mp), requireMana
    ).estimateMs;
    const a = resolveRestArgs(state, options);
    return ColdCombatProfileNative.evalRestDecision(
        a.classId, a.level, a.conOpt, a.menOpt, a.hpMul, a.mpMul,
        line.hp * maxHp - Number(vitals.hp || 0), line.mp * maxMp - Number(vitals.mp || 0), requireMana, a.profile, a.timestamp
    ).estimateRestMs;
}

module.exports = { treeProfile, coldRestRegenPerTick, restRegenPerTick, restMpPerTick, requiresManaRecovery, restSeconds, estimateRestMs };
