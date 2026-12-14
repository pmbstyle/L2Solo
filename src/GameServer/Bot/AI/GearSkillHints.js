'use strict';

const NativeAddon = require('../../../NativeAddon');

const loadAddon = NativeAddon.createRequiredLoader([
    'botGearHintsTable',
    'botGearHintsGradeForLevel',
    'botGearHintsForCharacter'
]);

let cachedHints = null;

function actorValue(value, key, fallback = null) {
    const fetcher = `fetch${key[0].toUpperCase()}${key.slice(1)}`;
    if (value && typeof value[fetcher] === 'function') return value[fetcher]();
    return value?.[key] ?? fallback;
}

function characterState(character = {}) {
    const BotRoles = typeof invoke === 'function' ? invoke('GameServer/Bot/AI/BotRoles') : require('./BotRoles');
    const classId = Number(actorValue(character, 'classId', character?.stats?.classId || 0)) || null;
    const level = Number(actorValue(character, 'level', character?.level || 1)) || 1;
    const role = BotRoles.inferRole(BotRoles.kitClassId(character) ?? { classId, level });
    return { classId, level, role };
}

function gradeForLevel(level) {
    return loadAddon().botGearHintsGradeForLevel(Number(level || 1));
}

function forCharacter(character = {}, options = {}) {
    const state = characterState(character);
    const rawRole = options?.role || state.role || 'dps';
    const out = loadAddon().botGearHintsForCharacter(state.classId, state.level, String(rawRole));
    return {
        ...out,
        role: rawRole,
        classId: out.classId ?? null,
        classFamily: out.classFamily ?? null,
        playstyle: out.playstyle ?? null
    };
}

module.exports = {
    get HINTS() {
        if (!cachedHints) cachedHints = loadAddon().botGearHintsTable();
        return cachedHints;
    },
    gradeForLevel,
    forCharacter
};
