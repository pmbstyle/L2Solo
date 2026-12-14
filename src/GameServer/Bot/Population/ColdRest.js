'use strict';
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ColdCombatProfileNative = require('./ColdCombatProfileNative');
const WorldDataNative = require('../../WorldDataNative');

const REGEN_TICK_SECONDS = 3;

function midpointBand(levelBand) {
    if (!levelBand) return 1;
    const parts = String(levelBand).split('-').map((value) => Number(value));
    if (parts.length < 2 || !Number.isFinite(parts[0]) || !Number.isFinite(parts[1])) return Number(parts[0]) || 1;
    return Math.round((parts[0] + parts[1]) / 2);
}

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
    const requireMana = requiresManaRecovery(state, options);
    if (options.regen) {
        const hpSec = Math.max(0, missingHp) / Math.max(0.01, options.regen.hp / REGEN_TICK_SECONDS);
        const mpSec = requireMana ? Math.max(0, missingMp) / Math.max(0.01, options.regen.mp / REGEN_TICK_SECONDS) : 0;
        return Math.max(hpSec, mpSec);
    }
    const a = resolveRestArgs(state, options);
    return ColdCombatProfileNative.evalRestDecision(
        a.classId, a.level, a.conOpt, a.menOpt, a.hpMul, a.mpMul,
        missingHp, missingMp, requireMana, a.profile, a.timestamp
    ).restSeconds;
}

function estimateRestMs(state, vitals, options = {}) {
    const maxHp = Number(vitals.maxHp || vitals.hp || 1);
    const maxMp = Number(vitals.maxMp || vitals.mp || 1);
    const line = options.line || { hp: 1, mp: 1 };
    const missingHp = line.hp * maxHp - Number(vitals.hp || 0);
    const missingMp = line.mp * maxMp - Number(vitals.mp || 0);
    if (options.regen) return Math.ceil(Math.max(restSeconds(state, missingHp, missingMp, options), 8) * 1000);
    const a = resolveRestArgs(state, options);
    return ColdCombatProfileNative.evalRestDecision(
        a.classId, a.level, a.conOpt, a.menOpt, a.hpMul, a.mpMul,
        missingHp, missingMp, requiresManaRecovery(state, options), a.profile, a.timestamp
    ).estimateRestMs;
}

module.exports = { treeProfile, coldRestRegenPerTick, restRegenPerTick, restMpPerTick, requiresManaRecovery, restSeconds, estimateRestMs };
