'use strict';

// Process-shared immutable static C4 world data bridge (`l2-world-data` via `l2-napi`).
//
// Owns ONE process-wide `Arc<StaticWorldData>` shared zero-copy across `main` and all
// worker threads (`ColdSimulationWorker`, `ClanPlanningWorker`, `BotTableWorker`),
// with automatic thread-local isolation whenever tests mutate `DataCache.*` or patch
// `C4SkillRules`. Pure worker-safe module: zero Database / World / BotManager / Network imports.

const NativeAddon = require('../NativeAddon');
const ItemTemplateIndex = require('./Item/ItemTemplateIndex');

const NUM_VULNS = 9;
const MAX_SKILLS_PER_NPC = 128;
const NPC_STATS_STRIDE = 23;
const NPC_SKILL_I32_STRIDE = 2;
const NPC_SKILL_F64_STRIDE = 6;
const ITEM_U32_STRIDE = 4;
const ITEM_F64_STRIDE = 16;
const SPOT_UPPER_OUT_LEN = 10;

const VULN_STAT_LIST = Object.freeze([
    'bowWpnVuln',
    'bluntWpnVuln',
    'daggerWpnVuln',
    'fireVuln',
    'waterVuln',
    'windVuln',
    'earthVuln',
    'holyVuln',
    'darkVuln'
]);

const VULN_INDEX = Object.freeze({
    bowWpnVuln: 1,
    bluntWpnVuln: 2,
    daggerWpnVuln: 3,
    fireVuln: 4,
    waterVuln: 5,
    windVuln: 6,
    earthVuln: 7,
    holyVuln: 8,
    darkVuln: 9
});

const RACE_INDEX = Object.freeze({
    animal: 1,
    beast: 2,
    construct: 3,
    dragon: 4,
    giant: 5,
    insect: 6,
    plant: 7
});

const AI_TYPE_CODE = Object.freeze({
    fighter: 0,
    mage: 1,
    mystic: 2,
    priest: 3,
    healer: 4
});

const ITEM_RANK_CODE = Object.freeze({
    none: 0,
    d: 1,
    c: 2,
    b: 3,
    a: 4,
    s: 5
});

const EMPTY_ARR = Object.freeze([]);

const requireWorldAddon = NativeAddon.createRequiredLoader([
    'NativeWorldData',
    'NativeNpcCatalog',
    'tryAttachSharedWorldData'
]);

let modCache = null;
function mods() {
    if (modCache) return modCache;
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    modCache = {
        Rules,
        DataCache: invoke('GameServer/DataCache'),
        HitRules: invoke('GameServer/Combat/HitRules'),
        NpcSkills: invoke('GameServer/Npc/NpcSkills'),
        NpcCombatChoice: invoke('GameServer/Npc/NpcCombatChoice'),
        HuntingTargetPolicy: invoke('GameServer/Bot/AI/BotHuntingTargetPolicy'),
        RaidSafety: invoke('GameServer/Bot/AI/BotRaidSafety'),
        ColdCombatProfile: invoke('GameServer/Bot/Population/ColdCombatProfile'),
        ColdMobAction: invoke('GameServer/Bot/Population/ColdMobAction')
    };
    return modCache;
}

const number = (value, fallback = 1) => Number.isFinite(Number(value)) ? Number(value) : fallback;
const positive = value => Math.max(1, number(value));

// Per-thread reusable scratch buffers (guarded against synchronous re-entry inside try/finally).
let npcScratchBusy = false;
const npcStatsBuf = new Float64Array(NPC_STATS_STRIDE);
const npcVulnBuf = new Float64Array(NUM_VULNS);
const npcSpotExtraBuf = new Float64Array(3);
const npcSkillI32Buf = new Int32Array(MAX_SKILLS_PER_NPC * NPC_SKILL_I32_STRIDE);
const npcSkillF64Buf = new Float64Array(MAX_SKILLS_PER_NPC * NPC_SKILL_F64_STRIDE);
const npcSkillRawHitBuf = new Float64Array(MAX_SKILLS_PER_NPC);
const spotUpperOutBuf = new Float64Array(SPOT_UPPER_OUT_LEN);

// Per-thread DataCache observers & active state.
const npcsObserver = function worldDataNpcsObserver() {};
const rewardsObserver = function worldDataRewardsObserver() {};
const itemsObserver = function worldDataItemsObserver() {};
const skillsObserver = function worldDataSkillsObserver() {};

let defaultResolveFn = null;
let defaultResolveCachedFn = null;
let everInitialized = false;
let worldEpoch = 0;
let lastNpcsMap = null;
let lastRewardsMap = null;
let lastItemsMap = null;
let lastSkillsMap = null;
let lastExpRef = null;
let lastExpLen = -1;
let lastResolveFn = null;
let lastResolveCachedFn = null;
let currentState = null;

function mixHash(h, v) {
    return Math.imul((h ^ (v >>> 0)) >>> 0, 16777619) >>> 0;
}

function computeFingerprint(items, rewards, npcs, skills, experience) {
    let lo = 2166136261 >>> 0;
    let hi = 0x9E3779B9 >>> 0;

    lo = mixHash(lo, items.length);
    hi = mixHash(hi, rewards.length);
    lo = mixHash(lo, npcs.length);
    hi = mixHash(hi, skills.length);
    lo = mixHash(lo, experience.length);

    for (let i = 0; i < items.length; i++) {
        const it = items[i];
        const sid = Number(it?.selfId) | 0;
        const price = Number(it?.template?.price) | 0;
        const st = it?.etc?.stackable !== false ? 1 : 0;
        lo = mixHash(lo, sid ^ (st << 24));
        hi = mixHash(hi, price ^ (Number(it?.etc?.cristals) | 0));
    }
    for (let i = 0; i < rewards.length; i++) {
        const r = rewards[i];
        const sid = Number(r?.selfId) | 0;
        const rc = Array.isArray(r?.rewards) ? r.rewards.length : 0;
        const sc = Array.isArray(r?.spoils) ? r.spoils.length : 0;
        const firstId = Number(r?.rewards?.[0]?.items?.[0]?.selfId) | 0;
        lo = mixHash(lo, sid ^ (rc << 16) ^ (sc << 24));
        hi = mixHash(hi, firstId);
    }
    for (let i = 0; i < npcs.length; i++) {
        const n = npcs[i];
        const sid = Number(n?.selfId) | 0;
        const lvl = Number(n?.template?.level) | 0;
        const hp = Number(n?.vitals?.maxHp) | 0;
        const patk = Number(n?.stats?.pAtk) | 0;
        const pdef = Number(n?.stats?.pDef) | 0;
        const exp = Number(n?.rewards?.exp) | 0;
        lo = mixHash(lo, sid ^ (lvl << 20) ^ hp);
        hi = mixHash(hi, patk ^ (pdef << 12) ^ exp);
    }
    for (let i = 0; i < skills.length; i++) {
        const s = skills[i];
        lo = mixHash(lo, Number(s?.selfId) | 0);
        hi = mixHash(hi, Array.isArray(s?.levels) ? s.levels.length : 0);
    }
    if (experience.length > 0) {
        const last = Number(experience[experience.length - 1]) || 0;
        lo = mixHash(lo, last >>> 0);
        hi = mixHash(hi, Math.floor(last / 4294967296) >>> 0);
    }
    return { lo, hi };
}

function buildNativeWorldData(mod, fp, publish, items, rewards, experience) {
    const nItems = items.length;
    const itemIds = new Uint32Array(nItems);
    const itemU32 = new Uint32Array(nItems * ITEM_U32_STRIDE);
    const itemF64 = new Float64Array(nItems * ITEM_F64_STRIDE);

    for (let i = 0; i < nItems; i++) {
        const it = items[i] || {};
        const tmpl = it.template || {};
        const st = it.stats || {};
        const etc = it.etc || {};
        const sid = Number(it.selfId);
        itemIds[i] = Number.isInteger(sid) && sid >= 0 ? sid >>> 0 : 0;

        const iu = i * ITEM_U32_STRIDE;
        const rankCode = ITEM_RANK_CODE[String(etc.rank || 'none').toLowerCase()] || 0;
        const soulshots = Math.max(0, Math.min(255, Number(etc.soulshot) || 0));
        const spiritshots = Math.max(0, Math.min(255, Number(etc.spiritshot) || 0));
        const flags = (etc.stackable !== false ? 1 : 0)
            | (etc.consumable === true ? 2 : 0)
            | (tmpl.kind === 'Other.Quest' ? 4 : 0);
        itemU32[iu] = Math.max(0, Number(etc.cristals) || 0) >>> 0;
        itemU32[iu + 1] = Math.max(0, Number(etc.slot) || 0) >>> 0;
        itemU32[iu + 2] = (rankCode & 0xFF) | ((soulshots & 0xFF) << 8) | ((spiritshots & 0xFF) << 16);
        itemU32[iu + 3] = flags;

        const if64 = i * ITEM_F64_STRIDE;
        itemF64[if64] = Number(tmpl.price) || 0;
        itemF64[if64 + 1] = Number(tmpl.mass) || 0;
        itemF64[if64 + 2] = Number(st.pAtk) || 0;
        itemF64[if64 + 3] = Number(st.pAtkRnd) || 0;
        itemF64[if64 + 4] = Number(st.mAtk) || 0;
        itemF64[if64 + 5] = Number(st.pDef) || 0;
        itemF64[if64 + 6] = Number(st.mDef) || 0;
        itemF64[if64 + 7] = Number(st.crit) || 0;
        itemF64[if64 + 8] = Number(st.atkSpd) || 0;
        itemF64[if64 + 9] = Number(st.accur) || 0;
        itemF64[if64 + 10] = Number(st.evasion) || 0;
        itemF64[if64 + 11] = Number(st.attackRange) || 0;
        itemF64[if64 + 12] = Number(st.reuseDelay) || 0;
        itemF64[if64 + 13] = Number(st.shieldRate) || 0;
        itemF64[if64 + 14] = Number(st.maxMp) || 0;
        itemF64[if64 + 15] = Number(etc.mp) || 0;
    }

    const nRewards = rewards.length;
    let totalGroups = 0;
    let totalDrops = 0;
    for (let i = 0; i < nRewards; i++) {
        const row = rewards[i];
        const drops = Array.isArray(row?.rewards) ? row.rewards : EMPTY_ARR;
        const spoils = Array.isArray(row?.spoils) ? row.spoils : EMPTY_ARR;
        totalGroups += drops.length + spoils.length;
        for (let g = 0; g < drops.length; g++) {
            const gItems = drops[g]?.items;
            if (Array.isArray(gItems)) totalDrops += gItems.length;
        }
        for (let g = 0; g < spoils.length; g++) {
            const gItems = spoils[g]?.items;
            if (Array.isArray(gItems)) totalDrops += gItems.length;
        }
    }

    const rewardNpcIds = new Uint32Array(nRewards);
    const rewardGroupCounts = new Uint32Array(nRewards);
    const spoilGroupCounts = new Uint32Array(nRewards);
    const groupOverallF64 = new Float64Array(totalGroups);
    const groupFlagsU8 = new Uint8Array(totalGroups);
    const groupItemLens = new Uint32Array(totalGroups);
    const dropItemIds = new Uint32Array(totalDrops);
    const dropMinMaxU32 = new Uint32Array(totalDrops * 2);
    const dropChanceF64 = new Float64Array(totalDrops);

    let gCursor = 0;
    let dCursor = 0;
    for (let i = 0; i < nRewards; i++) {
        const row = rewards[i];
        const sid = Number(row?.selfId);
        rewardNpcIds[i] = Number.isInteger(sid) && sid >= 0 ? sid >>> 0 : 0;
        const drops = Array.isArray(row?.rewards) ? row.rewards : EMPTY_ARR;
        const spoils = Array.isArray(row?.spoils) ? row.spoils : EMPTY_ARR;
        rewardGroupCounts[i] = drops.length;
        spoilGroupCounts[i] = spoils.length;

        for (let pass = 0; pass < 2; pass++) {
            const groups = pass === 0 ? drops : spoils;
            for (let g = 0; g < groups.length; g++) {
                const group = groups[g] || {};
                const rawOverall = group.overall ?? group.chance ?? 100;
                groupOverallF64[gCursor] = Number(rawOverall);
                groupFlagsU8[gCursor] = group.epic === true ? 1 : 0;
                const gItems = Array.isArray(group.items) ? group.items : EMPTY_ARR;
                groupItemLens[gCursor] = gItems.length;
                gCursor++;
                for (let k = 0; k < gItems.length; k++) {
                    const entry = gItems[k] || {};
                    const itemId = Number(entry.selfId);
                    dropItemIds[dCursor] = Number.isInteger(itemId) && itemId >= 0 ? itemId >>> 0 : 0;
                    dropMinMaxU32[dCursor * 2] = Math.max(0, Number(entry.min) || 0) >>> 0;
                    dropMinMaxU32[dCursor * 2 + 1] = Math.max(0, Number(entry.max) || 0) >>> 0;
                    dropChanceF64[dCursor] = Number(entry.chance) || 0;
                    dCursor++;
                }
            }
        }
    }

    const expF64 = new Float64Array(experience.length);
    for (let i = 0; i < experience.length; i++) {
        expF64[i] = Number(experience[i]) || 0;
    }

    return mod.NativeWorldData.build(
        fp.lo,
        fp.hi,
        publish,
        itemIds,
        itemU32,
        itemF64,
        rewardNpcIds,
        rewardGroupCounts,
        spoilGroupCounts,
        groupOverallF64,
        groupFlagsU8,
        groupItemLens,
        dropItemIds,
        dropMinMaxU32,
        dropChanceF64,
        expF64
    );
}

function packNpcIntoBufs(m, stats, selfId, sBuf, vBuf, skI, skF, skRawHit = null) {
    const { HitRules, ColdCombatProfile, ColdMobAction, NpcSkills, NpcCombatChoice, Rules } = m;
    const rawSkills = selfId ? NpcSkills.combatSkillsFor({ fetchSelfId: () => selfId }) : EMPTY_ARR;
    const aiType = rawSkills.length ? NpcCombatChoice.aiTypeFor(stats.aiType, rawSkills, stats.atkRadius) : 'fighter';
    const meleeOnly = Number(stats.atkRadius) < 200 && aiType === 'fighter';
    const isBow = stats.weaponKind === 'Weapon.Bow';
    const meleeMs = ColdMobAction.mobAttackMs(stats);

    const dmgSkills = [];
    for (let i = 0; i < rawSkills.length; i++) {
        const sk = rawSkills[i];
        if (sk.fetchTargetKind?.() !== 'enemy' || NpcCombatChoice.category(sk) !== 'damage') continue;
        dmgSkills.push(sk);
    }
    if (dmgSkills.length > MAX_SKILLS_PER_NPC) {
        throw new RangeError(`NPC ${selfId} damage skill count (${dmgSkills.length}) exceeds native bound (${MAX_SKILLS_PER_NPC})`);
    }

    let maxVuln = 1;
    for (let i = 0; i < NUM_VULNS; i++) {
        const v = ColdCombatProfile.npcVulnerability(stats, VULN_STAT_LIST[i]);
        vBuf[i] = v;
        if (v > maxVuln) maxVuln = v;
    }

    const basePDef = number(stats.basePDef, 0);
    const pDef = number(stats.pDef, 0);
    const baseMDef = number(stats.baseMDef, 0);
    const mDef = number(stats.mDef, 0);
    const pDefRatio = basePDef > 0 && pDef > 0 ? basePDef / pDef : 1;
    const mDefRatio = baseMDef > 0 && mDef > 0 ? baseMDef / mDef : 1;

    sBuf[0] = Number(stats.level);
    sBuf[1] = Number(stats.maxHp);
    sBuf[2] = Number(stats.pAtk);
    sBuf[3] = Number(stats.mAtk);
    sBuf[4] = Number(stats.pDef);
    sBuf[5] = Number(stats.basePDef);
    sBuf[6] = Number(stats.mDef);
    sBuf[7] = Number(stats.baseMDef);
    sBuf[8] = positive(stats.basePDef || stats.pDef);
    sBuf[9] = positive(stats.baseMDef || stats.mDef);
    sBuf[10] = pDefRatio;
    sBuf[11] = mDefRatio;
    sBuf[12] = stats.accur !== null && stats.accur !== undefined && Number.isFinite(Number(stats.accur))
        ? Number(stats.accur) : NaN;
    sBuf[13] = stats.evasion !== null && stats.evasion !== undefined && Number.isFinite(Number(stats.evasion))
        ? Number(stats.evasion) : NaN;
    sBuf[14] = Math.max(0, Number(stats.critical) || 0);
    sBuf[15] = Math.max(0, Number(stats.mCritRate) || 0);
    sBuf[16] = Number(stats.dex) || 0;
    sBuf[17] = Math.max(0, Number(stats.shieldPDef) || 0);
    sBuf[18] = Math.max(0, Number(stats.shieldRate) || 0);
    sBuf[19] = number(stats.atkRadius, 0);
    sBuf[20] = number(stats.runSpd, 0);
    sBuf[21] = meleeMs;
    sBuf[22] = maxVuln;

    const wpnKind = String(stats.weaponKind || '');
    const mobWpnStat = HitRules.weaponVulnStat(wpnKind, '', false);
    const mobWpnVulnIdx = mobWpnStat ? (VULN_INDEX[mobWpnStat] || 0) : 0;
    const raceIdx = RACE_INDEX[String(stats.race || '').toLowerCase()] || 0;
    const aiTypeCode = AI_TYPE_CODE[aiType] !== undefined ? AI_TYPE_CODE[aiType] : 5;

    for (let i = 0; i < dmgSkills.length; i++) {
        const sk = dmgSkills[i];
        const semantic = sk.fetchSemantic?.() || {};
        const spell = sk.fetchSpell?.() === true;
        const blow = !spell && semantic.skillType === Rules.BLOW;
        const rollsMagic = spell && HitRules.rollsMagicLevel(semantic, true);
        const statName = spell
            ? HitRules.elementVulnStat(semantic.trait)
            : HitRules.weaponVulnStat(wpnKind, semantic.trait, true);
        const vulnIdx = statName ? (VULN_INDEX[statName] || 0) : 0;

        const bi = i * NPC_SKILL_I32_STRIDE;
        const bf = i * NPC_SKILL_F64_STRIDE;
        skI[bi] = (spell ? 1 : 0) | (blow ? 2 : 0) | (rollsMagic ? 4 : 0);
        skI[bi + 1] = vulnIdx;
        skF[bf] = Number(sk.fetchPower?.()) || 0;
        skF[bf + 1] = ColdMobAction.mobSkillCastMs(stats, sk);
        skF[bf + 2] = NpcCombatChoice.reuseMs(sk);
        skF[bf + 3] = NpcCombatChoice.chance(sk, 'damage', aiType);
        skF[bf + 4] = Number.isFinite(Number(semantic.magicLevel)) ? Number(semantic.magicLevel) : 0;
        skF[bf + 5] = Number.isFinite(Number(semantic.levelDepend)) ? Number(semantic.levelDepend) : 0;
        if (skRawHit) skRawHit[i] = Number(sk.fetchHitTime?.() || 0);
    }

    const flags = (meleeOnly ? 1 : 0) | (isBow ? 2 : 0) | (stats.undead === true ? 4 : 0);
    return { flags, raceIdx, mobWpnVulnIdx, aiTypeCode, nSkills: dmgSkills.length };
}

function withNpcScratch(fn) {
    const useLocal = npcScratchBusy;
    if (!useLocal) npcScratchBusy = true;
    try {
        const sBuf = useLocal ? new Float64Array(NPC_STATS_STRIDE) : npcStatsBuf;
        const vBuf = useLocal ? new Float64Array(NUM_VULNS) : npcVulnBuf;
        const skI = useLocal ? new Int32Array(MAX_SKILLS_PER_NPC * NPC_SKILL_I32_STRIDE) : npcSkillI32Buf;
        const skF = useLocal ? new Float64Array(MAX_SKILLS_PER_NPC * NPC_SKILL_F64_STRIDE) : npcSkillF64Buf;
        return fn(sBuf, vBuf, skI, skF);
    } finally {
        if (!useLocal) npcScratchBusy = false;
    }
}

function packNpcView(stats, selfId, sBuf, vBuf, skI, skF) {
    return packNpcIntoBufs(mods(), stats, selfId, sBuf, vBuf, skI, skF, null);
}

function registerNpcInState(state, m, selfId) {
    const world = state.world;
    if (world.hasNpc(selfId)) return;
    const npc = state.npcRowsMap.get(selfId);
    if (!npc) return;
    if (!m.HuntingTargetPolicy.canHunt(npc)) {
        world.registerUnhuntable(selfId);
        return;
    }
    const stats = m.ColdCombatProfile.npcCombatStats(npc);
    if (!stats) {
        world.registerUnhuntable(selfId);
        return;
    }

    const useLocal = npcScratchBusy;
    if (!useLocal) npcScratchBusy = true;
    try {
        const sBuf = useLocal ? new Float64Array(NPC_STATS_STRIDE) : npcStatsBuf;
        const vBuf = useLocal ? new Float64Array(NUM_VULNS) : npcVulnBuf;
        const extraBuf = useLocal ? new Float64Array(3) : npcSpotExtraBuf;
        const skI = useLocal ? new Int32Array(MAX_SKILLS_PER_NPC * NPC_SKILL_I32_STRIDE) : npcSkillI32Buf;
        const skF = useLocal ? new Float64Array(MAX_SKILLS_PER_NPC * NPC_SKILL_F64_STRIDE) : npcSkillF64Buf;
        const skRawHit = useLocal ? new Float64Array(MAX_SKILLS_PER_NPC) : npcSkillRawHitBuf;

        const packed = packNpcIntoBufs(m, stats, selfId, sBuf, vBuf, skI, skF, skRawHit);
        const protectedRaid = m.RaidSafety.isProtectedRaidEntity(npc);
        const flags = packed.flags | (protectedRaid ? 8 : 0) | (stats.boss === true ? 16 : 0);
        const maxHpMultiplier = m.NpcSkills.templateMaxHpMultiplierFor(npc);
        extraBuf[0] = Number(stats.pAtkRnd) || 10;
        extraBuf[1] = Math.max(0, Number(stats.rewardExp || 0) * maxHpMultiplier);
        extraBuf[2] = Math.max(0, Number(stats.rewardSp || 0) * maxHpMultiplier);

        world.registerNpc(
            selfId,
            flags,
            packed.raceIdx,
            packed.mobWpnVulnIdx,
            packed.aiTypeCode,
            sBuf,
            vBuf,
            extraBuf,
            packed.nSkills,
            skI,
            skF,
            skRawHit
        );
    } finally {
        if (!useLocal) npcScratchBusy = false;
    }
}

function ensureNpc(state, selfId) {
    if (!state) return false;
    if (state.world.hasNpc(selfId)) return true;
    registerNpcInState(state, mods(), selfId);
    return true;
}

function ensureNpcs(state, selfIds) {
    if (!state || !selfIds || selfIds.length === 0) return;
    const missing = state.world.missingNpcIds(selfIds);
    if (missing.length === 0) return;
    const m = mods();
    for (let i = 0; i < missing.length; i++) {
        registerNpcInState(state, m, missing[i]);
    }
}

function computeSpotUpperStats(state, packed) {
    ensureNpcs(state, packed.selfIds);
    state.world.computeSpotUpperStats(
        packed.selfIds,
        packed.counts,
        packed.productions,
        packed.pullStarts,
        packed.pullLens,
        packed.pullSizes,
        packed.pullParts,
        spotUpperOutBuf
    );
    return {
        maxMobExp: spotUpperOutBuf[0],
        maxMobLevel: spotUpperOutBuf[1],
        minMobHp: spotUpperOutBuf[2],
        minMobPDef: spotUpperOutBuf[3],
        minMobMDef: spotUpperOutBuf[4],
        maxPull: spotUpperOutBuf[5],
        maxMobVuln: spotUpperOutBuf[6],
        hasAllProduction: spotUpperOutBuf[7] !== 0,
        sumProduction: spotUpperOutBuf[8],
        maxDensityMul: spotUpperOutBuf[9]
    };
}

function resetState() {
    everInitialized = true;
    worldEpoch++;
    currentState = null;
    lastNpcsMap = null;
    lastRewardsMap = null;
    lastItemsMap = null;
    lastSkillsMap = null;
    lastExpRef = null;
    lastExpLen = -1;
    lastResolveFn = null;
    lastResolveCachedFn = null;
}

function current() {
    const m = mods();
    const { DataCache, Rules } = m;
    const npcs = Array.isArray(DataCache.npcs) ? DataCache.npcs : EMPTY_ARR;
    const rewards = Array.isArray(DataCache.npcRewards) ? DataCache.npcRewards : EMPTY_ARR;
    const items = Array.isArray(DataCache.items) ? DataCache.items : EMPTY_ARR;
    const skills = Array.isArray(DataCache.skills) ? DataCache.skills : EMPTY_ARR;
    const experience = Array.isArray(DataCache.experience) ? DataCache.experience : EMPTY_ARR;

    const npcsMap = ItemTemplateIndex.lastIndex(npcs, npcsObserver, true);
    const rewardsMap = ItemTemplateIndex.lastIndex(rewards, rewardsObserver, true);
    const itemsMap = ItemTemplateIndex.lastIndex(items, itemsObserver, true);
    const skillsMap = ItemTemplateIndex.lastIndex(skills, skillsObserver, true);
    const resolveFn = Rules.resolve;
    const resolveCachedFn = Rules.resolveCached;

    if (currentState
        && npcsMap === lastNpcsMap
        && rewardsMap === lastRewardsMap
        && itemsMap === lastItemsMap
        && skillsMap === lastSkillsMap
        && experience === lastExpRef
        && experience.length === lastExpLen
        && resolveFn === lastResolveFn
        && resolveCachedFn === lastResolveCachedFn) {
        return currentState;
    }

    if (defaultResolveFn === null) {
        defaultResolveFn = resolveFn;
        defaultResolveCachedFn = resolveCachedFn;
    }

    const mod = requireWorldAddon();
    const fp = computeFingerprint(items, rewards, npcs, skills, experience);
    const isUnmodifiedBoot = !everInitialized
        && resolveFn === defaultResolveFn
        && resolveCachedFn === defaultResolveCachedFn;

    let world = isUnmodifiedBoot ? mod.tryAttachSharedWorldData(fp.lo, fp.hi) : null;
    if (!world) {
        world = buildNativeWorldData(mod, fp, isUnmodifiedBoot, items, rewards, experience);
    }

    everInitialized = true;
    worldEpoch++;
    lastNpcsMap = npcsMap;
    lastRewardsMap = rewardsMap;
    lastItemsMap = itemsMap;
    lastSkillsMap = skillsMap;
    lastExpRef = experience;
    lastExpLen = experience.length;
    lastResolveFn = resolveFn;
    lastResolveCachedFn = resolveCachedFn;

    const npcCatalog = mod.NativeNpcCatalog.fromWorldData(world);
    currentState = {
        world,
        npcCatalog,
        npcRowsMap: npcsMap,
        epoch: worldEpoch,
        instanceId: world.instanceId(),
        ensureNpc: sid => ensureNpc(currentState, sid),
        ensureNpcs: sids => ensureNpcs(currentState, sids),
        computeSpotUpperStats: packed => computeSpotUpperStats(currentState, packed)
    };
    return currentState;
}

function getEpoch() {
    return current().epoch;
}

module.exports = {
    NUM_VULNS,
    MAX_SKILLS_PER_NPC,
    NPC_STATS_STRIDE,
    NPC_SKILL_I32_STRIDE,
    NPC_SKILL_F64_STRIDE,
    VULN_STAT_LIST,
    VULN_INDEX,
    RACE_INDEX,
    current,
    getEpoch,
    resetState,
    ensureNpc,
    ensureNpcs,
    withNpcScratch,
    packNpcView,
    packNpcIntoBufs,
    computeSpotUpperStats
};
