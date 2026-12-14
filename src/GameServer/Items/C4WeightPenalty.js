'use strict';

const EffectStore = invoke('GameServer/Effects/EffectStore');
const ServerResponse = invoke('GameServer/Network/Response');
const C4RulesNative = require('../C4RulesNative');

const WEIGHT_PENALTY_SKILL_ID = 4270;

function penalty(actor) {
    if (!actor || typeof actor.fetchMaxLoad !== 'function') return 0;
    const maxLoad = Number(actor.fetchMaxLoad()) || 0;
    if (!(maxLoad > 0)) return 0;
    const load = Number(actor.fetchLoad?.() ?? actor.backpack?.fetchTotalLoad?.() ?? 0) || 0;
    return C4RulesNative.weightPenaltyGrade(load, maxLoad);
}

function effect(grade, { isBot = false } = {}) {
    const level = Math.max(1, Math.min(4, Math.trunc(Number(grade) || 1)));
    let stats;
    if (level === 1) {
        stats = { regHp: 0.5, regMp: 0.5, regCp: 0.5 };
    } else if (level === 2) {
        stats = { runSpdMul: 0.5, regHp: 0.5, regMp: 0.5, regCp: 0.5 };
    } else if (level === 3) {
        stats = { runSpdMul: 0.5, regHp: 0.1, regMp: 0.1, regCp: 0.1, physicalMute: true, magicMute: true };
    } else {
        stats = {
            runSpdMul: 0.5,
            regHp: 0.1,
            regMp: 0.1,
            regCp: 0.1,
            physicalMute: true,
            magicMute: true,
            ...(isBot ? {} : { immobile: true })
        };
    }
    return {
        key: 'weight_penalty',
        id: WEIGHT_PENALTY_SKILL_ID,
        level,
        name: 'Weight Penalty',
        type: 'debuff',
        dispellable: false,
        stats
    };
}

function isBotActor(actor) {
    return actor?.session?.botSession === true || actor?.isBot === true;
}

function sync(actor) {
    if (!actor || typeof actor.fetchMaxLoad !== 'function') return false;
    const next = penalty(actor);
    const previous = Number(actor.fetchWeightPenalty?.()) || 0;
    const isBot = isBotActor(actor);
    const existing = actor.effects?.weight_penalty;

    if (next === 0) {
        if (existing) EffectStore.remove(actor, 'weight_penalty');
    } else {
        const wantImmobile = next === 4 && !isBot;
        if (!existing || Number(existing.level) !== next || Boolean(existing.stats?.immobile) !== wantImmobile) {
            if (existing) EffectStore.remove(actor, 'weight_penalty');
            EffectStore.apply(actor, effect(next, { isBot }));
        }
    }

    if (previous === next) return false;
    actor.setWeightPenalty?.(next);
    actor.session?.dataSendToMe?.(ServerResponse.etcStatusUpdate(actor));
    return true;
}

module.exports = { WEIGHT_PENALTY_SKILL_ID, sync, penalty, effect };
