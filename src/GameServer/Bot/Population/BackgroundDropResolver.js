'use strict';

// Cold drop, spoil, and fight progression resolver backed by Rust
// `l2-cold-world-core` over process-shared `Arc<StaticWorldData>`.
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const WorldDataNative = invoke('GameServer/WorldDataNative');
const SourceCatalog = require('../../Knowledge/SourceCatalog');

const defaultRewardGroupRoll = ProgressionRates.rewardGroupRoll;
const NATIVE_MATH_RANDOM = Math.random;
const ratesBuf = new Float64Array(6);
const EMPTY_U32 = new Uint32Array(0);
const EMPTY_F64 = new Float64Array(0);
const EMPTY_STR = Object.freeze([]);

const customRng = rng => (typeof rng === 'function' && rng !== NATIVE_MATH_RANDOM ? rng : null);
const toPosU32 = v => { const n = Number(v); return Number.isInteger(n) && n > 0 && n < 0xFFFFFFFF ? n >>> 0 : 0; };
const toEntryU32 = v => { const n = Number(v); return Number.isInteger(n) && n > 0 && n < 0xFFFFFFFF ? n >>> 0 : 0xFFFFFFFF; };

function packRates(p = ProgressionRates.profile()) {
    ratesBuf[0] = p.exp; ratesBuf[1] = p.sp; ratesBuf[2] = p.adena;
    ratesBuf[3] = p.drop; ratesBuf[4] = p.epicDrop; ratesBuf[5] = p.spoil;
    return ratesBuf;
}

function packSpot(spot) {
    if (!spot || typeof spot !== 'object') return { ids: EMPTY_U32, counts: EMPTY_F64, names: EMPTY_STR };
    const re = spot.npcEntries, rs = spot.npcSelfIds, rn = spot.npcNames;
    const eL = Array.isArray(re) ? re.length : 0, sL = Array.isArray(rs) ? rs.length : 0, nL = Array.isArray(rn) ? rn.length : 0;
    const ids = eL ? new Uint32Array(eL) : sL ? new Uint32Array(sL) : EMPTY_U32;
    const counts = eL ? new Float64Array(eL) : sL ? new Float64Array(sL) : EMPTY_F64;
    for (let i = 0; i < (eL || sL); i++) {
        ids[i] = toEntryU32(eL ? re[i]?.selfId : rs[i]);
        counts[i] = eL ? Math.max(1, Number(re[i]?.count || 1)) : 1;
    }
    const names = [];
    for (let i = 0; i < nL; i++) { const s = String(rn[i] || '').trim().toLowerCase(); if (s) names.push(s); }
    return { ids, counts, names };
}

const npcLevel = (spot, npcSelfId) => WorldDataNative.current().world.npcLevel(toPosU32(npcSelfId), Number(spot?.avgLevel || 0));

function resolveRewardOrdinal(spot, rng = Math.random, npcSelfId = 0) {
    const { ids, counts, names } = packSpot(spot);
    const ord = WorldDataNative.current().coldWorld.resolveRewardOrdinal(ids, counts, names, toPosU32(npcSelfId), customRng(rng));
    return ord === null || ord === undefined ? null : ord;
}

function rewardDataForSpot(spot, rng = Math.random, npcSelfId = 0) {
    const ord = resolveRewardOrdinal(spot, rng, npcSelfId);
    return ord !== null ? DataCache.npcRewards[ord] || null : null;
}

function progressionForFight({ spot, npcSelfId = 0, rng = Math.random } = {}) {
    const ws = WorldDataNative.current(), { ids, counts, names } = packSpot(spot), fn = customRng(rng);
    let effId = toPosU32(npcSelfId);
    if (effId === 0) {
        const ord = ws.coldWorld.resolveRewardOrdinal(ids, counts, names, 0, fn);
        if (ord !== null && ord !== undefined) effId = toPosU32(DataCache.npcRewards[ord]?.selfId);
    }
    if (effId > 0) ws.ensureNpcCold(effId);
    return ws.coldWorld.progressionForFight(Number(spot?.avgLevel || 0), Number(spot?.rewards?.exp || 0),
        Number(spot?.rewards?.sp || 0), ids, counts, names, effId, null);
}

function rollRewardsForFight({ spot, killerLevel, npcSelfId = 0, rng = Math.random, maxItems = Number.POSITIVE_INFINITY } = {}) {
    if (ProgressionRates.rewardGroupRoll !== defaultRewardGroupRoll) {
        const rewardData = rewardDataForSpot(spot, rng, npcSelfId);
        if (!rewardData) return null;
        const lv = npcLevel(spot, npcSelfId || rewardData.selfId), result = { adena: 0, items: [] };
        for (const group of rewardData.rewards || []) {
            const gr = ProgressionRates.rewardGroupRoll(group, 'drop', { npcLevel: lv, killerLevel: Number(killerLevel || 0) }, rng);
            if (!gr.hit) continue;
            const item = ProgressionRates.selectDropItem(group, gr.itemRate, rng);
            if (!item) continue;
            const amount = ProgressionRates.rollDropAmount(group, item, gr.itemRate, rng);
            if (Number(item.selfId) === 57) result.adena += amount;
            else if (result.items.length < maxItems) {
                const t = ItemTemplateIndex.find(DataCache.items, item.selfId);
                if (t && t.template?.kind !== 'Other.Quest') result.items.push({
                    selfId: Number(item.selfId), name: item.name || t.template?.name || `Item ${item.selfId}`, amount,
                    kind: t.template?.kind || '', stackable: t.etc?.stackable === true, rank: t.etc?.rank || 'none',
                    sourceMobLevel: Math.max(0, Number(lv) || 0)
                });
            }
        }
        return result;
    }
    const { ids, counts, names } = packSpot(spot);
    return WorldDataNative.current().coldWorld.rollRewardsForFight(Number(spot?.avgLevel || 0), ids, counts, names,
        Number(killerLevel || 0), toPosU32(npcSelfId), Number(maxItems), packRates(), customRng(rng));
}

const rollAdenaForFight = (options = {}) => { const r = rollRewardsForFight(options); return r === null ? null : r.adena; };
const rollForFight = (options = {}) => rollRewardsForFight(options)?.items || [];

function rollSpoilForFight({ spot, killerLevel, npcSelfId = 0, rng = Math.random, maxItems = Number.POSITIVE_INFINITY } = {}) {
    const { ids, counts, names } = packSpot(spot);
    return WorldDataNative.current().coldWorld.rollSpoilForFight(Number(spot?.avgLevel || 0), ids, counts, names,
        Number(killerLevel || 0), toPosU32(npcSelfId), Number(maxItems), packRates(), customRng(rng));
}

function ensureSpotColdNpcs(ws, packed, killNpcIds) {
    let anyZero = false;
    for (let i = 0; i < killNpcIds.length; i++) { if (killNpcIds[i] > 0) ws.ensureNpcCold(killNpcIds[i]); else anyZero = true; }
    if (!anyZero) return;
    for (let i = 0; i < packed.ids.length; i++) ws.ensureNpcCold(packed.ids[i]);
    for (let i = 0; i < packed.names.length; i++) for (const row of SourceCatalog.rewardRowsForName(packed.names[i])) ws.ensureNpcCold(row.reward.selfId);
}

const exported = {
    npcLevel, rewardDataForSpot, progressionForFight, rollRewardsForFight, rollAdenaForFight, rollForFight, rollSpoilForFight,
    _packSpot: packSpot, _packRates: packRates, _customRng: customRng, _toPosU32: toPosU32,
    _ensureSpotColdNpcs: ensureSpotColdNpcs, _resolveRewardOrdinal: resolveRewardOrdinal,
    _isUnpatched: () => ProgressionRates.rewardGroupRoll === defaultRewardGroupRoll
        && exported.rollRewardsForFight === rollRewardsForFight
        && exported.rollSpoilForFight === rollSpoilForFight
        && exported.progressionForFight === progressionForFight
};
module.exports = exported;
