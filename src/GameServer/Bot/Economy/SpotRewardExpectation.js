'use strict';

// Analytical expected per-kill drop/spoil/adena/load valuations backed by Rust
// `l2-cold-world-core` over process-shared `Arc<StaticWorldData>` (zero JS slab/map heap).
const Data = invoke('GameServer/DataCache');
const Rates = invoke('GameServer/ProgressionRates');
const Index = require('../../Item/ItemTemplateIndex');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const Drops = require('../Population/BackgroundDropResolver');
const WorldDataNative = invoke('GameServer/WorldDataNative');

const MAX_NPC_VALUES = 16384;
const MAX_SPOT_VALUES = 32768;
const SPOIL_SKILL_ID = 254;
const NO_REWARD_ORDINAL = 0xFFFFFFFF;
let revision = [];
let revisionId = 0;
let compositions = new WeakMap();
const npcOut = new Float64Array(7);
const spotOut = new Float64Array(4);

function refresh(rates = Rates.profile()) {
    const ws = WorldDataNative.current();
    const current = [rates, ws.epoch, Data.npcs, Data.npcs?.length, Data.npcRewards,
        Data.npcRewards?.length, Data.items, Data.items?.length, Data.skills, Data.skills?.length];
    if (current.some((value, index) => value !== revision[index])) {
        revision = current;
        revisionId++;
        compositions = new WeakMap();
    }
    return ws;
}

function composition(spot) {
    let held = compositions.get(spot);
    if (held) return held;
    const Policy = invoke('GameServer/Bot/AI/BotHuntingTargetPolicy');
    const RaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
    const entries = spot.npcEntries?.length ? spot.npcEntries
        : (spot.npcSelfIds || []).map(selfId => ({ selfId, count: 1 }));
    const nativeSpot = spot.npcNames?.length ? spot : {
        ...spot, npcNames: entries.map(e => Index.find(Data.npcs, e.selfId)?.template?.name).filter(Boolean)
    };
    const rows = [], ordList = [];
    for (const entry of entries) {
        const npc = Index.find(Data.npcs, entry.selfId);
        if (!npc || !Policy.canHunt(npc) || RaidSafety.isProtectedRaidEntity(npc)) continue;
        const ord = Drops._resolveRewardOrdinal(nativeSpot, () => 0, entry.selfId);
        ordList.push(ord === null ? NO_REWARD_ORDINAL : ord >>> 0);
        rows.push({
            npcId: Number(entry.selfId), level: Number(npc.template?.level || 1),
            count: Math.max(1, Number(entry.count) || 1),
            reward: ord !== null ? Data.npcRewards[ord] || null : null
        });
    }
    const n = rows.length;
    const rOrds = Uint32Array.from(ordList), levels = new Float64Array(n), counts = new Float64Array(n);
    for (let i = 0; i < n; i++) { levels[i] = rows[i].level; counts[i] = rows[i].count; }
    held = { rows, rOrds, levels, counts };
    compositions.set(spot, held);
    return held;
}

function spoilMagicLevel(skillLevel) {
    const sem = C4SkillRules.resolveCached({ selfId: SPOIL_SKILL_ID, level: Number(skillLevel) || 1 });
    return Number(sem?.magicLevel) || 0;
}

function value(spot, killerLevel, { spoilSkillLevel = 0, spoilerLevel = killerLevel, rates = Rates.profile() } = {}) {
    if (!spot || typeof spot !== 'object') return null;
    const ws = refresh(rates);
    const comp = composition(spot);
    if (!comp.rows.length) return null;
    const hasSpoil = spoilSkillLevel > 0;
    const magicLv = hasSpoil ? spoilMagicLevel(spoilSkillLevel) : 0;
    const fallbackAvg = (Number(spot.rewards?.adenaMin || 0) + Number(spot.rewards?.adenaMax || 0)) / 2;
    const ok = ws.coldWorld.expectedSpotValue(
        comp.rOrds, comp.levels, comp.counts, fallbackAvg, Number(killerLevel) || 0,
        hasSpoil, magicLv, Number(spoilerLevel) || 0, Drops._packRates(rates), spotOut
    );
    return ok ? { adena: spotOut[0], drop: spotOut[1], spoil: spotOut[2], load: spotOut[3] } : null;
}

function mixSpot(base, mix, mask = ~0) {
    const present = new Set((base.npcEntries || []).map(entry => Number(entry.selfId)));
    const npcEntries = [];
    for (let at = 0; at < mix.length; at += 2) {
        if (!(mask & (1 << (at / 2))) || !present.has(Number(mix[at]))) continue;
        npcEntries.push({ selfId: mix[at], count: Math.max(1, Math.round(mix[at + 1] * 1000)) });
    }
    return npcEntries.length ? { ...base, npcEntries, npcSelfIds: undefined } : base;
}

function spoilSkillLevel(state) {
    return Number(invoke('GameServer/Bot/Population/ColdCombatProfile').skillsFor(state)
        .find(skill => Number(skill.selfId) === SPOIL_SKILL_ID)?.level || 0);
}

function huntEntries(spot, level) {
    const rates = Rates.profile();
    const ws = refresh(rates);
    const comp = composition(spot);
    const ratesBuf = new Float64Array([rates.exp, rates.sp, rates.adena, rates.drop, rates.epicDrop, rates.spoil]);
    const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    return comp.rows.map((entry, i) => {
        ws.coldWorld.expectedNpcReward(comp.rOrds[i], entry.level, Number(level) || 0, ratesBuf, npcOut);
        const adena = npcOut[0], drop = npcOut[1], spoil = npcOut[2], load = npcOut[3];
        const spoilLoad = npcOut[4], stones = npcOut[5], stoneSale = npcOut[6];
        return {
            ...entry, adena, drop, spoil, load, spoilLoad, stones, stoneSale,
            target: Profile.npcCombatStats(Index.find(Data.npcs, entry.npcId))
        };
    });
}

module.exports = {
    huntEntries, value, mixSpot, spoilSkillLevel,
    revision(rates) { refresh(rates); return revisionId; },
    MAX_NPC_VALUES, MAX_SPOT_VALUES
};
