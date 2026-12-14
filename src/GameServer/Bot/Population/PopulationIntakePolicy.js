'use strict';

const Types = require('../AI/BotPersonaTypes');
const Config = require('./PopulationConfig');
const FailureLog = require('../../../FailureLog');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopIntakeParseMix', 'botPopIntakeRaceShares', 'botPopIntakePickClass'
])();

const CLASS_NAMES = Object.freeze({ humanFighter: 0, humanMystic: 10, elfFighter: 18, elfMystic: 25,
    darkFighter: 31, darkMystic: 38, orcFighter: 44, orcMystic: 49, dwarf: 53 });
const DEFAULT_MIX = 'humanFighter:18,humanMystic:4,elfFighter:16,elfMystic:6,darkFighter:17,darkMystic:6,orcFighter:16,orcMystic:5,dwarf:12';

const parseMix = text => new Map(addon.botPopIntakeParseMix(String(text || '')).map(e => [e.classId, e.weight]));
const packWeights = weights => [...weights.entries()].map(([classId, weight]) => ({ classId: Number(classId) >>> 0, weight: Number(weight) }));

let mixText = null, mix = null;
function classWeights(text = Config.classMix) {
    if (text === mixText) return mix;
    try { mix = parseMix(text); } catch (error) { FailureLog.note('population.class_mix', error); mix = parseMix(DEFAULT_MIX); }
    mixText = text;
    return mix;
}

function raceShares(weights = classWeights()) {
    return addon.botPopIntakeRaceShares(packWeights(weights));
}

function choose(pool, seed, { typeCounts = {}, classCounts = {}, total = 1, classTotal = total, weights = classWeights() } = {}) {
    if (!pool?.length) throw new Error('empty_intake_class_pool');
    const idx = addon.botPopIntakePickClass(
        Uint32Array.from(pool, p => Number(p.classId) >>> 0),
        Float64Array.from(pool, p => Number(classCounts[p.classId] || 0)),
        `${seed}`, Number(classTotal), packWeights(weights)
    );
    const profile = pool[idx];
    return { ...profile, archetype: Types.chooseType(profile.classId, seed, typeCounts, total, { salt: 'intake-type' }) };
}

function classCounts(states, progression) {
    const roots = new Set(Object.keys(progression.firstProfMap).map(Number));
    const counts = {};
    for (const state of states || []) {
        if (String(state.accountName || '').startsWith('bot_craft_') || state.stats?.craftService === true) continue;
        const id = Number(state.stats?.classId ?? state.classId);
        if (!Number.isInteger(id)) continue;
        const base = progression.lineage(id).find((entry) => roots.has(entry));
        if (base !== undefined) counts[base] = (counts[base] || 0) + 1;
    }
    return counts;
}

module.exports = { choose, classCounts, classWeights, raceShares, CLASS_NAMES, DEFAULT_MIX };
