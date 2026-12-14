'use strict';

// Required native Rust (`l2-napi` -> `l2-matchup-core`, using Lean-verified
// `l2-combat-verified` integer primitives `whole_pull` & `clamp_hit_chance_permille`)
// data-owning engine for `BotTargetMatchup` hot spot/entry evaluation:
//   - `spotMatchup`
//   - `speciesPulls`
//   - `spotShares`
//   - `soloSpotUpperBound`
//
// Static C4 NPC templates are registered lazily once per worker into a per-thread
// `NativeNpcCatalog`, and immutable `profiles` arrays are compiled once into a
// `NativeMatchupProfileSet` held via `WeakMap` (so verdicts die with the array).
// Pure worker-safe module: zero Database / World / BotManager / Network imports.

const NativeAddon = require('../../../NativeAddon');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const ColdCombatProfileNative = require('../Population/ColdCombatProfileNative');

const MAX_SPOT_HANDLES = 65536;
const EMPTY_ARR = Object.freeze([]);
const MAX_PROFILES_PER_SET = 64;
const MAX_SKILLS_PER_PROFILE = 256;
const MAX_SKILLS_PER_NPC = 128;
const MAX_TARGET_LEVEL_REJECT_ALL = 0xFFFFFFFF;
const UNKNOWN_NPC_SENTINEL = 0xFFFFFFFF;
const NPC_STATS_STRIDE = 23;
const PROFILE_I32_STRIDE = 4;
const PROFILE_F64_STRIDE = 62;
const BOT_SKILL_I32_STRIDE = 2;
const BOT_SKILL_F64_STRIDE = 9;
const NPC_SKILL_I32_STRIDE = 2;
const NPC_SKILL_F64_STRIDE = 6;
const CUSTOM_CHANNEL_F64_STRIDE = 6;
const NUM_VULNS = 9;
const NUM_BONUSES = 8;

const VITALS_FLAG_WHOLE_BAR = 1;
const VITALS_FLAG_CHECK_POTION = 2;
const VITALS_FLAG_DEDUCT_POTION = 4;
const VITALS_FLAG_HAS_OWNER_VITALS = 8;
const PET_MODE_COMPILED = 0;
const PET_MODE_NONE = 1;
const PET_MODE_OVERRIDE_FIRST = 2;

const EMPTY_I32 = new Int32Array(0);
const EMPTY_F64 = new Float64Array(0);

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

// Lazy module accessors (never invoked at require-time so worker stubs are installed first).
let modCache = null;
function mods() {
    if (modCache) return modCache;
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    modCache = {
        Rules,
        DAMAGE_TYPES: new Set([
            Rules.DAMAGE, Rules.DAMAGE_EFFECT, Rules.DRAIN,
            Rules.DEATH_LINK, Rules.FATAL, Rules.BLOW
        ]),
        Roles: invoke('GameServer/Bot/AI/BotRoles'),
        RestPolicy: invoke('GameServer/Bot/AI/RestPolicy'),
        PetTankRule: invoke('GameServer/Bot/AI/PetTankRule'),
        Pull: invoke('GameServer/Bot/AI/BotPullEstimate'),
        HitRules: invoke('GameServer/Combat/HitRules'),
        CombatantView: invoke('GameServer/Combat/CombatantView'),
        NpcSkills: invoke('GameServer/Npc/NpcSkills'),
        NpcCombatChoice: invoke('GameServer/Npc/NpcCombatChoice'),
        DataCache: invoke('GameServer/DataCache'),
        HuntingTargetPolicy: invoke('GameServer/Bot/AI/BotHuntingTargetPolicy'),
        ColdCombatProfile: invoke('GameServer/Bot/Population/ColdCombatProfile'),
        ColdMobAction: invoke('GameServer/Bot/Population/ColdMobAction'),
        BotClassPolicy: invoke('GameServer/Bot/AI/BotClassPolicy'),
        PotionStock: invoke('GameServer/Bot/AI/HealingPotionStock')
    };
    return modCache;
}

const number = (value, fallback = 1) => Number.isFinite(Number(value)) ? Number(value) : fallback;
const positive = value => Math.max(1, number(value));

const requireMatchupAddon = NativeAddon.createRequiredLoader([
    'NativeNpcCatalog',
    'NativeSpotCatalog',
    'NativeMatchupProfileSet'
]);

function loadNativeAddon() {
    return requireMatchupAddon();
}

// Per-thread reusable scratch buffers (guarded against synchronous re-entry inside try/finally).
let npcScratchBusy = false;
const npcStatsBuf = new Float64Array(NPC_STATS_STRIDE);
const npcVulnBuf = new Float64Array(NUM_VULNS);
const npcSkillI32Buf = new Int32Array(MAX_SKILLS_PER_NPC * NPC_SKILL_I32_STRIDE);
const npcSkillF64Buf = new Float64Array(MAX_SKILLS_PER_NPC * NPC_SKILL_F64_STRIDE);

let profScratchBusy = false;
const profI32Buf = new Int32Array(MAX_PROFILES_PER_SET * PROFILE_I32_STRIDE);
const profF64Buf = new Float64Array(MAX_PROFILES_PER_SET * PROFILE_F64_STRIDE);
const profCombatStatsNowBuf = new Float64Array(ColdCombatProfileNative.COMBAT_STATS_LEN);
const profCombatStats0Buf = new Float64Array(ColdCombatProfileNative.COMBAT_STATS_LEN);
let botSkillI32Buf = new Int32Array(128 * BOT_SKILL_I32_STRIDE);
let botSkillF64Buf = new Float64Array(128 * BOT_SKILL_F64_STRIDE);

let evalScratchBusy = false;
const spotOutF64 = new Float64Array(4);
const survivalOutF64 = new Float64Array(4);
const entryOutF64 = new Float64Array(2);
let customChCountsBuf = new Int32Array(8);
let customChFlagsBuf = new Int32Array(64);
let customChF64Buf = new Float64Array(64 * CUSTOM_CHANNEL_F64_STRIDE);
let spotEntrySelfIdsBuf = new Uint32Array(32);
let spotEntryWeightsBuf = new Float64Array(32);
let spotEntryPullStartsBuf = new Uint32Array(32);
let spotEntryPullLensBuf = new Uint32Array(32);
let spotPullSizesBuf = new Uint32Array(64);
let spotPullPartsBuf = new Float64Array(64);
let entryPullSizesBuf = new Uint32Array(16);
let entryPullPartsBuf = new Float64Array(16);
let entryOutAllowedBuf = new Uint32Array(16);

// Per-thread NPC & spot catalog state, invalidated whenever ItemTemplateIndex.lastIndex
// rebuilds its rows Map (array swap, length change, or ItemTemplateIndex.invalidate).
const npcTemplateObserver = function npcTemplateObserver() {};
let catalog = null;
let spotCatalog = null;
let lastNpcRowsMap = null;
let registeredNpcs = new Map(); // known DataCache selfId (u32) -> true
let catalogNpcStats = new Map(); // known DataCache selfId (u32) -> ColdCombatProfile.npcCombatStats(npc) or null
let spotHandles = new WeakMap(); // spot -> { handle, gen, entriesRef, entriesLen, selfIds, counts, pullsRefs, pullsLens, pullVals }
let nextSpotHandle = 0;
let compiledSets = new WeakMap(); // profiles -> { nativeSet, firstPetIdx, firstPet }
let spotMatchupCache = new WeakMap(); // profiles -> Map<optionsKey, WeakMap<spot, { gen, result }>>
const vitalsOverlays = new WeakMap(); // derived profiles array -> verified vitals overlay over baseProfiles
let catalogEpoch = 0;

function resetCatalogState() {
    catalogEpoch++;
    catalog = null;
    spotCatalog = null;
    lastNpcRowsMap = null;
    registeredNpcs = new Map();
    catalogNpcStats = new Map();
    spotHandles = new WeakMap();
    nextSpotHandle = 0;
    compiledSets = new WeakMap();
    spotMatchupCache = new WeakMap();
}

function ensureCatalogCurrent(m) {
    const rowsMap = ItemTemplateIndex.lastIndex(m.DataCache.npcs, npcTemplateObserver, true);
    if (!catalog || !spotCatalog || rowsMap !== lastNpcRowsMap) {
        const mod = requireMatchupAddon();
        catalogEpoch++;
        catalog = new mod.NativeNpcCatalog();
        spotCatalog = new mod.NativeSpotCatalog();
        lastNpcRowsMap = rowsMap;
        registeredNpcs = new Map();
        catalogNpcStats = new Map();
        spotHandles = new WeakMap();
        nextSpotHandle = 0;
        compiledSets = new WeakMap();
        spotMatchupCache = new WeakMap();
    }
    return { cat: catalog, spotCat: spotCatalog, rowsMap };
}

function packNpcStatsIntoBufs(m, stats, selfId, sBuf, vBuf, skI, skF) {
    const { HitRules, ColdCombatProfile, ColdMobAction, NpcSkills, NpcCombatChoice } = m;
    const rawSkills = selfId ? NpcSkills.combatSkillsFor({ fetchSelfId: () => selfId }) : [];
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

    for (let i = 0; i < dmgSkills.length; i++) {
        const sk = dmgSkills[i];
        const semantic = sk.fetchSemantic?.() || {};
        const spell = sk.fetchSpell?.() === true;
        const blow = !spell && semantic.skillType === m.Rules.BLOW;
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
    }

    const flags = (meleeOnly ? 1 : 0) | (isBow ? 2 : 0) | (stats.undead === true ? 4 : 0);
    return { flags, raceIdx, mobWpnVulnIdx, nSkills: dmgSkills.length };
}

function ensureNpcRegistered(m, cat, rowsMap, selfId) {
    if (registeredNpcs.get(selfId) === true) return true;

    const npc = rowsMap.get(selfId);
    if (!npc) {
        // Unknown IDs do not need storage in NativeNpcCatalog (missing => known: false),
        // keeping catalog and registeredNpcs strictly bounded by DataCache.npcs.
        return true;
    }
    if (!m.HuntingTargetPolicy.canHunt(npc)) {
        cat.registerUnhuntable(selfId);
        registeredNpcs.set(selfId, true);
        catalogNpcStats.set(selfId, null);
        return true;
    }

    const stats = m.ColdCombatProfile.npcCombatStats(npc);
    if (!stats) {
        cat.registerUnhuntable(selfId);
        registeredNpcs.set(selfId, true);
        catalogNpcStats.set(selfId, null);
        return true;
    }

    const useLocal = npcScratchBusy;
    if (!useLocal) npcScratchBusy = true;
    try {
        const sBuf = useLocal ? new Float64Array(NPC_STATS_STRIDE) : npcStatsBuf;
        const vBuf = useLocal ? new Float64Array(NUM_VULNS) : npcVulnBuf;
        const skI = useLocal ? new Int32Array(MAX_SKILLS_PER_NPC * NPC_SKILL_I32_STRIDE) : npcSkillI32Buf;
        const skF = useLocal ? new Float64Array(MAX_SKILLS_PER_NPC * NPC_SKILL_F64_STRIDE) : npcSkillF64Buf;
        const packed = packNpcStatsIntoBufs(m, stats, selfId, sBuf, vBuf, skI, skF);
        cat.registerNpc(selfId, packed.flags, packed.raceIdx, packed.mobWpnVulnIdx, sBuf, vBuf, packed.nSkills, skI, skF);
        registeredNpcs.set(selfId, true);
        catalogNpcStats.set(selfId, stats);
        return true;
    } finally {
        if (!useLocal) npcScratchBusy = false;
    }
}

function writeCombatView(buf, off, view) {
    buf[off] = Number(view.pAtk);
    buf[off + 1] = Number(view.pAtkRnd);
    buf[off + 2] = Number(view.mAtk);
    buf[off + 3] = Number(view.critRate);
    buf[off + 4] = Number(view.critDamageMul);
    buf[off + 5] = Number(view.critDamageAdd);
    buf[off + 6] = Number(view.mCritRate);
    buf[off + 7] = Number(view.pDef);
    buf[off + 8] = Number(view.mDef);
    buf[off + 9] = Number(view.shieldPDef);
    buf[off + 10] = Number(view.shieldRate);
    buf[off + 11] = Number(view.dex);
}

const mpReserves = new WeakMap();
function computeMpReserve(m, profile, role) {
    if (profile.servitor === true) return 0;
    let reserve = mpReserves.get(profile);
    if (reserve === undefined) {
        const Policy = m.BotClassPolicy;
        reserve = Policy.offensiveMpReserve(Policy.profileFor(profile, { mode: 'solo_pve' }), role);
        mpReserves.set(profile, reserve);
    }
    return reserve;
}

const potionLines = new WeakMap();
function computePotionLine(m, owner) {
    let line = potionLines.get(owner);
    if (line === undefined) {
        line = m.PotionStock.useThreshold(owner);
        potionLines.set(owner, line);
    }
    return line;
}

function captureProfilesSnap(profiles) {
    const n = profiles.length;
    const refs = new Array(n);
    const maxHps = new Array(n);
    const mps = new Array(n);
    const hps = new Array(n);
    const pDefs = new Array(n);
    const mDefs = new Array(n);
    const ownerMps = new Array(n);
    const summonCastMss = new Array(n);
    for (let i = 0; i < n; i++) {
        const el = profiles[i];
        refs[i] = el;
        maxHps[i] = el?.maxHp;
        mps[i] = el?.mp;
        hps[i] = el?.hp;
        pDefs[i] = el?.pDef;
        mDefs[i] = el?.mDef;
        ownerMps[i] = el?.ownerMp;
        summonCastMss[i] = el?.summonCastMs;
    }
    return { len: n, refs, maxHps, mps, hps, pDefs, mDefs, ownerMps, summonCastMss };
}

function matchesProfilesSnap(profiles, snap) {
    if (!snap || profiles.length !== snap.len) return false;
    for (let i = 0; i < snap.len; i++) {
        const el = profiles[i];
        if (el !== snap.refs[i]
            || !Object.is(el?.maxHp, snap.maxHps[i])
            || !Object.is(el?.mp, snap.mps[i])
            || !Object.is(el?.hp, snap.hps[i])
            || !Object.is(el?.pDef, snap.pDefs[i])
            || !Object.is(el?.mDef, snap.mDefs[i])
            || !Object.is(el?.ownerMp, snap.ownerMps[i])
            || !Object.is(el?.summonCastMs, snap.summonCastMss[i])) {
            return false;
        }
    }
    return true;
}

function getCompiledEntry(m, profiles) {
    if (!Array.isArray(profiles) || profiles.length === 0) return null;
    const cached = compiledSets.get(profiles);
    if (cached && matchesProfilesSnap(profiles, cached.snap)) return cached;

    if (profiles.length > MAX_PROFILES_PER_SET) {
        throw new RangeError(`BotTargetMatchup profile count (${profiles.length}) exceeds native bound (${MAX_PROFILES_PER_SET})`);
    }
    const mod = requireMatchupAddon();

    const { Rules, DAMAGE_TYPES, Roles, RestPolicy, PetTankRule, HitRules, CombatantView, ColdCombatProfile } = m;
    const nProfiles = profiles.length;
    const owners = [];
    let firstOwnerIdx = -1;
    let firstPetIdx = -1;
    let servitorCount = 0;
    for (let i = 0; i < nProfiles; i++) {
        const p = profiles[i];
        if (!p || typeof p !== 'object') {
            throw new TypeError('BotTargetMatchup profiles must contain objects');
        }
        if (p.servitor === true) {
            if (firstPetIdx < 0) firstPetIdx = i;
            servitorCount++;
        } else {
            if (firstOwnerIdx < 0) firstOwnerIdx = i;
            owners.push(p);
        }
    }

    let pairOwner = -1;
    let pairPet = -1;
    if (owners.length === 1 && servitorCount >= 1 && PetTankRule.binds(owners[0])) {
        pairOwner = firstOwnerIdx;
        pairPet = firstPetIdx;
    }

    const now = Date.now();
    const compiledSkills = [];
    const skillRanges = new Array(nProfiles);
    const profileMeta = new Array(nProfiles);

    const useLocal = profScratchBusy;
    if (!useLocal) profScratchBusy = true;

    try {
        const csNowBuf = useLocal ? new Float64Array(ColdCombatProfileNative.COMBAT_STATS_LEN) : profCombatStatsNowBuf;
        const cs0Buf = useLocal ? new Float64Array(ColdCombatProfileNative.COMBAT_STATS_LEN) : profCombatStats0Buf;

        for (let i = 0; i < nProfiles; i++) {
            const p = profiles[i];
            const role = p.role || Roles.combatRoleFor(p);
            const isMage = role === 'mage';
            const kind = p.equipment?.weaponKind || '';
            const isBow = kind === 'Weapon.Bow';
            const maxMp = number(p.maxMp, 0);
            const mpReserve = maxMp > 0 && p.servitor !== true ? computeMpReserve(m, p, role) * maxMp : 0;
            const defaultSpendable = maxMp > 0
                ? Math.max(0, Math.min(maxMp, number(p.mp, maxMp)) - mpReserve)
                : 0;
            const maxBarSpendable = maxMp > 0 ? Math.max(0, maxMp - mpReserve) : 0;

            ColdCombatProfileNative.evalProfileCombatStats(p, now, csNowBuf);
            ColdCombatProfileNative.evalProfileCombatStats(p, 0, cs0Buf);
            const nativeStatsNow = Float64Array.from(csNowBuf);
            const nativeStats0 = Float64Array.from(cs0Buf);
            const blowRateMul = nativeStatsNow[6];

            const start = compiledSkills.length;
            const rawSkills = p.skills || [];
            let count = 0;
            for (let s = 0; s < rawSkills.length; s++) {
                const skill = rawSkills[s];
                const semantic = skill.semantic || Rules.resolve(skill);
                if (skill.passive || !DAMAGE_TYPES.has(semantic.skillType) || semantic.target !== 'enemy'
                    || semantic.notUsedInC4 || (isMage && skill.spell !== true)
                    || (maxMp > 0 && number(skill.mp, 0) > maxBarSpendable)
                    || (semantic.requires?.weaponsAllowed && !(semantic.requires.weaponsAllowed & p.weaponMask))
                    || (isBow && number(semantic.castRange ?? skill.distance, 0) < 400)) continue;

                const power = Math.max(0, HitRules.skillPower(semantic, number(skill.power ?? semantic.power, 0), 1, 1));
                if (!power) continue;

                count++;
                if (count > MAX_SKILLS_PER_PROFILE) {
                    throw new RangeError(`BotTargetMatchup profile skill count (${count}) exceeds native bound (${MAX_SKILLS_PER_PROFILE})`);
                }

                const magic = skill.spell === true;
                const blow = semantic.skillType === Rules.BLOW;
                const shot = ColdCombatProfile.actionShot(p.shot, skill);
                const spiritshot = shot?.spiritshot === true;
                const blessedSpiritshot = shot?.blessedSpiritshot === true;
                const soulshot = shot?.soulshot === true;
                const rollsMagic = magic && HitRules.rollsMagicLevel(semantic, true);
                const statName = magic
                    ? HitRules.elementVulnStat(semantic.trait)
                    : HitRules.weaponVulnStat(kind, semantic.trait, true);
                const vulnIdx = statName ? (VULN_INDEX[statName] || 0) : 0;
                const skillCritRate = magic ? 0 : HitRules.physicalSkillCritRate(semantic, p.str);
                const blowLand = !magic && blow
                    ? HitRules.blowLandChance(semantic, { dex: p.dex, front: true, rateMul: blowRateMul }) / 100
                    : 1;
                const delayMs = ColdCombatProfile.actionDelayMs(p, skill, spiritshot);
                const reuseSec = Math.max(0.25, number(skill.reuse, 0) / 1000);
                const mpCost = number(skill.mp, 0);
                const rawSoloScore = p.soloAttackScores?.[skill.selfId];
                const soloScore = Number.isFinite(rawSoloScore) ? rawSoloScore : NaN;

                compiledSkills.push({
                    flags: (magic ? 1 : 0) | (blow ? 2 : 0) | (Rules.hitsArea(semantic) ? 4 : 0)
                        | (semantic.undeadOnly ? 8 : 0) | (soulshot ? 16 : 0) | (spiritshot ? 32 : 0)
                        | (blessedSpiritshot ? 64 : 0) | (rollsMagic ? 128 : 0),
                    vulnIdx,
                    power,
                    skillCritRate,
                    blowLand,
                    magicLevel: Number.isFinite(Number(semantic.magicLevel)) ? Number(semantic.magicLevel) : 0,
                    levelDepend: Number.isFinite(Number(semantic.levelDepend)) ? Number(semantic.levelDepend) : 0,
                    delayMs,
                    reuseSec,
                    mpCost,
                    soloScore
                });
            }
            skillRanges[i] = [start, count];
            profileMeta[i] = { isMage, kind, isBow, maxMp, mpReserve, defaultSpendable, nativeStatsNow, nativeStats0 };
        }

        const totalSkills = compiledSkills.length;
        const pI = useLocal ? new Int32Array(nProfiles * PROFILE_I32_STRIDE) : profI32Buf;
        const pF = useLocal ? new Float64Array(nProfiles * PROFILE_F64_STRIDE) : profF64Buf;
        let skI, skF;
        if (useLocal) {
            skI = new Int32Array(Math.max(1, totalSkills) * BOT_SKILL_I32_STRIDE);
            skF = new Float64Array(Math.max(1, totalSkills) * BOT_SKILL_F64_STRIDE);
        } else {
            if (botSkillI32Buf.length < totalSkills * BOT_SKILL_I32_STRIDE) {
                const cap = Math.max(totalSkills, 128);
                botSkillI32Buf = new Int32Array(cap * BOT_SKILL_I32_STRIDE);
                botSkillF64Buf = new Float64Array(cap * BOT_SKILL_F64_STRIDE);
            }
            skI = botSkillI32Buf;
            skF = botSkillF64Buf;
        }

        for (let i = 0; i < nProfiles; i++) {
            const p = profiles[i];
            const { isMage, kind, isBow, maxMp, mpReserve, defaultSpendable, nativeStatsNow, nativeStats0 } = profileMeta[i];
            const bi = i * PROFILE_I32_STRIDE;
            const bf = i * PROFILE_F64_STRIDE;

            const attacker = p.equipment
                ? CombatantView.view({
                    pAtk: p.pAtk,
                    pAtkRnd: p.equipment.pAtkRnd,
                    mAtk: p.mAtk,
                    critRate: p.critical,
                    mCritRate: p.mCritRate,
                    str: p.str,
                    critDamageMul: nativeStatsNow[0],
                    critDamageAdd: nativeStatsNow[1]
                })
                : CombatantView.view({
                    pAtk: p.pAtk,
                    mAtk: p.mAtk,
                    critRate: p.critical,
                    mCritRate: p.mCritRate
                });
            let defender;
            if (p.equipment) {
                const baseShieldPDef = Number(p.equipment.shieldPDef || 0);
                defender = CombatantView.view({
                    pDef: p.pDef,
                    mDef: p.mDef,
                    dex: p.dex,
                    shieldPDef: baseShieldPDef * nativeStats0[2] + (baseShieldPDef > 0 ? nativeStats0[3] : 0),
                    shieldRate: Number(p.equipment.shieldRate || 0) * nativeStats0[4]
                });
            } else {
                defender = CombatantView.view({
                    pDef: p.pDef,
                    mDef: p.mDef,
                    dex: p.dex,
                    shieldPDef: p.shieldPDef,
                    shieldRate: p.shieldRate
                });
            }
            const reflectDam = nativeStats0[5];

            const normalShot = ColdCombatProfile.actionShot(p.shot, null);
            const normalSoulshot = normalShot?.soulshot === true;
            const normalSwingMs = p.servitor
                ? ColdCombatProfile.summonAttackMs(p)
                : ColdCombatProfile.normalAttackMs(p, now);
            const wpnStat = HitRules.weaponVulnStat(kind, '', false);
            const weaponVulnIdx = wpnStat ? (VULN_INDEX[wpnStat] || 0) : 0;
            const sitsForManaNormalOnly = !Roles.usesCasterWeaponCombat(p) && RestPolicy.sitsForMana(p);
            const hasSoloAttackScores = !!p.soloAttackScores;
            const sustain = p.petSustain || null;
            // `BotEncounterReadiness.atWholeBar` keeps only the first servitor for a lone owner.
            const excludedFromWholeBar = owners.length === 1 && p.servitor === true && i !== firstPetIdx;

            const pflags = (normalSoulshot ? 1 : 0)
                | (isBow ? 2 : 0)
                | (isMage ? 4 : 0)
                | (p.servitor === true ? 8 : 0)
                | (p.soloDamageReceiver !== false ? 16 : 0)
                | (p.survivalKnown !== false ? 32 : 0)
                | (sitsForManaNormalOnly ? 64 : 0)
                | (hasSoloAttackScores ? 128 : 0)
                | (sustain ? 256 : 0)
                | (excludedFromWholeBar ? 512 : 0);

            pI[bi] = pflags;
            pI[bi + 1] = weaponVulnIdx;
            pI[bi + 2] = skillRanges[i][0];
            pI[bi + 3] = skillRanges[i][1];

            const maxHpNum = Number(p.maxHp);
            const hpEff = Math.min(maxHpNum, number(p.hp, maxHpNum));
            const potionLineHp = p.servitor !== true && p.soloDamageReceiver !== false && maxHpNum > 0 && Number.isFinite(maxHpNum)
                ? computePotionLine(m, p) * maxHpNum
                : 0;
            const wholeBarHp = (p.servitor !== true && owners.length === 1 && p.soloDamageReceiver !== false && maxHpNum > 0 && Number.isFinite(maxHpNum))
                ? maxHpNum - potionLineHp
                : maxHpNum;

            pF[bf] = Number(p.level) || 0;
            pF[bf + 1] = maxHpNum;
            pF[bf + 2] = wholeBarHp;
            pF[bf + 3] = hpEff;
            pF[bf + 4] = Number(p.pDef);
            pF[bf + 5] = Number(p.mDef);
            pF[bf + 6] = p.accur !== null && p.accur !== undefined && Number.isFinite(Number(p.accur))
                ? Number(p.accur) : NaN;
            pF[bf + 7] = p.evasion !== null && p.evasion !== undefined && Number.isFinite(Number(p.evasion))
                ? Number(p.evasion) : NaN;

            writeCombatView(pF, bf + 8, attacker);
            writeCombatView(pF, bf + 20, defender);

            pF[bf + 32] = normalSwingMs;
            pF[bf + 33] = ColdCombatProfile.attackReach(p);
            pF[bf + 34] = Math.max(0, number(p.summonCastMs, 0)) / 1000;
            pF[bf + 35] = reflectDam;

            if (sustain) {
                pF[bf + 36] = Number(sustain.amount) || 0;
                pF[bf + 37] = Number(sustain.mp) || 0;
                pF[bf + 38] = Number(sustain.castMs) || 0;
                pF[bf + 39] = Number(sustain.reuseMs) || 0;
                pF[bf + 40] = Math.max(0, Number(p.ownerMp) || 0);
            } else {
                pF[bf + 36] = 0;
                pF[bf + 37] = 0;
                pF[bf + 38] = 0;
                pF[bf + 39] = 0;
                pF[bf + 40] = 0;
            }

            for (let b = 0; b < NUM_BONUSES; b++) pF[bf + 41 + b] = nativeStatsNow[7 + b];
            for (let v = 0; v < NUM_VULNS; v++) pF[bf + 49 + v] = nativeStats0[15 + v];
            pF[bf + 58] = maxMp;
            pF[bf + 59] = mpReserve;
            pF[bf + 60] = defaultSpendable;
            pF[bf + 61] = potionLineHp;
        }

        for (let s = 0; s < totalSkills; s++) {
            const sk = compiledSkills[s];
            const sbi = s * BOT_SKILL_I32_STRIDE;
            const sbf = s * BOT_SKILL_F64_STRIDE;
            skI[sbi] = sk.flags;
            skI[sbi + 1] = sk.vulnIdx;
            skF[sbf] = sk.power;
            skF[sbf + 1] = sk.skillCritRate;
            skF[sbf + 2] = sk.blowLand;
            skF[sbf + 3] = sk.magicLevel;
            skF[sbf + 4] = sk.levelDepend;
            skF[sbf + 5] = sk.delayMs;
            skF[sbf + 6] = sk.reuseSec;
            skF[sbf + 7] = sk.mpCost;
            skF[sbf + 8] = sk.soloScore;
        }

        const nativeSet = new mod.NativeMatchupProfileSet(
            nProfiles, pairOwner, pairPet, pI, pF, totalSkills, skI, skF
        );
        const entry = {
            nativeSet,
            ownersCount: owners.length,
            firstPetIdx,
            firstPet: firstPetIdx >= 0 ? profiles[firstPetIdx] : null,
            snap: captureProfilesSnap(profiles)
        };
        if (!vitalsOverlays.has(profiles)) {
            compiledSets.set(profiles, entry);
        }
        return entry;
    } finally {
        if (!useLocal) profScratchBusy = false;
    }
}

function getCompiledSet(m, profiles) {
    return getCompiledEntry(m, profiles)?.nativeSet || null;
}

function normalizeMaxTargetLevel(value) {
    if (!value) return 0;
    const n = Number(value);
    if (!Number.isFinite(n)) return n === -Infinity ? MAX_TARGET_LEVEL_REJECT_ALL : 0;
    if (n < 1) return MAX_TARGET_LEVEL_REJECT_ALL;
    if (n > 0xFFFF) return 0;
    return Math.floor(n);
}

function spotCacheFor(profiles, optionsKey) {
    let byOpt = spotMatchupCache.get(profiles);
    if (!byOpt) spotMatchupCache.set(profiles, byOpt = new Map());
    let bySpot = byOpt.get(optionsKey);
    if (!bySpot) byOpt.set(optionsKey, bySpot = new WeakMap());
    return bySpot;
}

function ensureSpotEntryBufs(nEntries) {
    if (spotEntrySelfIdsBuf.length < nEntries) {
        const cap = Math.max(nEntries, spotEntrySelfIdsBuf.length * 2);
        spotEntrySelfIdsBuf = new Uint32Array(cap);
        spotEntryWeightsBuf = new Float64Array(cap);
        spotEntryPullStartsBuf = new Uint32Array(cap);
        spotEntryPullLensBuf = new Uint32Array(cap);
    }
}

function ensureSpotPullBufs(nPulls) {
    if (spotPullSizesBuf.length < nPulls) {
        const cap = Math.max(nPulls, spotPullSizesBuf.length * 2);
        const nextSizes = new Uint32Array(cap);
        const nextParts = new Float64Array(cap);
        nextSizes.set(spotPullSizesBuf);
        nextParts.set(spotPullPartsBuf);
        spotPullSizesBuf = nextSizes;
        spotPullPartsBuf = nextParts;
    }
}

function ensureSpotHandle(m, cat, spotCat, rowsMap, spot) {
    const entries = spot.npcEntries || EMPTY_ARR;
    const nEntries = entries.length;
    const rec = spotHandles.get(spot);
    if (rec && rec.entriesRef === entries && rec.entriesLen === nEntries) {
        let fresh = true;
        for (let i = 0; i < nEntries; i++) {
            const e = entries[i];
            const rawSid = Number(e?.selfId);
            const normSid = (Number.isInteger(rawSid) && rawSid >= 0 && rawSid < UNKNOWN_NPC_SENTINEL)
                ? rawSid : UNKNOWN_NPC_SENTINEL;
            const pulls = e?.pulls;
            const pullsLen = Array.isArray(pulls) ? pulls.length : -1;
            if (normSid !== rec.selfIds[i]
                || !Object.is(e?.count, rec.counts[i])
                || pulls !== rec.pullsRefs[i]
                || pullsLen !== rec.pullsLens[i]
                || !Object.is(e?.pull, rec.pullVals[i])) {
                fresh = false;
                break;
            }
            if (pullsLen > 0) {
                const start = rec.pullStarts[i];
                for (let p = 0; p < pullsLen; p++) {
                    const pair = pulls[p];
                    const sz = Math.min(0xFFFFFFFF, Math.max(1, Math.round(Number(pair?.[0]) || 1)));
                    const pt = Number(pair?.[1]);
                    if (sz !== rec.pullSizes[start + p] || !Object.is(pt, rec.pullParts[start + p])) {
                        fresh = false;
                        break;
                    }
                }
                if (!fresh) break;
            }
        }
        if (fresh) return rec;
    }

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        let eIds, eWeights, eStarts, eLens, pSizes, pParts;
        if (useLocal) {
            eIds = new Uint32Array(nEntries);
            eWeights = new Float64Array(nEntries);
            eStarts = new Uint32Array(nEntries);
            eLens = new Uint32Array(nEntries);
            pSizes = new Uint32Array(Math.max(16, nEntries * 2));
            pParts = new Float64Array(Math.max(16, nEntries * 2));
        } else {
            ensureSpotEntryBufs(nEntries);
            eIds = spotEntrySelfIdsBuf;
            eWeights = spotEntryWeightsBuf;
            eStarts = spotEntryPullStartsBuf;
            eLens = spotEntryPullLensBuf;
            pSizes = spotPullSizesBuf;
            pParts = spotPullPartsBuf;
        }

        const snapSelfIds = new Uint32Array(nEntries);
        const snapCounts = new Array(nEntries);
        const snapPullsRefs = new Array(nEntries);
        const snapPullsLens = new Int32Array(nEntries);
        const snapPullVals = new Array(nEntries);

        let nPulls = 0;
        for (let i = 0; i < nEntries; i++) {
            const entry = entries[i];
            const rawSid = Number(entry?.selfId);
            const validSid = Number.isInteger(rawSid) && rawSid >= 0 && rawSid < UNKNOWN_NPC_SENTINEL;
            const sid = validSid ? rawSid : UNKNOWN_NPC_SENTINEL;
            if (validSid) ensureNpcRegistered(m, cat, rowsMap, sid);

            snapSelfIds[i] = sid;
            snapCounts[i] = entry?.count;
            snapPullsRefs[i] = entry?.pulls;
            snapPullsLens[i] = Array.isArray(entry?.pulls) ? entry.pulls.length : -1;
            snapPullVals[i] = entry?.pull;

            eIds[i] = sid;
            eWeights[i] = Math.max(1, number(entry?.count));
            eStarts[i] = nPulls;
            const pulls = m.Pull.pullsOf(entry);
            const len = pulls.length;
            if (nPulls + len > pSizes.length) {
                if (useLocal) {
                    const cap = Math.max(nPulls + len, pSizes.length * 2);
                    const ns = new Uint32Array(cap);
                    const np = new Float64Array(cap);
                    ns.set(pSizes);
                    np.set(pParts);
                    pSizes = ns;
                    pParts = np;
                } else {
                    ensureSpotPullBufs(nPulls + len);
                    pSizes = spotPullSizesBuf;
                    pParts = spotPullPartsBuf;
                }
            }
            for (let p = 0; p < len; p++) {
                const size = Math.min(0xFFFFFFFF, Math.max(1, Math.round(Number(pulls[p][0]) || 1)));
                pSizes[nPulls] = size;
                pParts[nPulls] = Number(pulls[p][1]);
                nPulls++;
            }
            eLens[i] = len;
        }

        let handle;
        let gen;
        if (rec) {
            handle = rec.handle;
            gen = rec.gen + 1;
        } else {
            if (nextSpotHandle >= MAX_SPOT_HANDLES) {
                catalogEpoch++;
                spotCat.clear();
                spotHandles = new WeakMap();
                nextSpotHandle = 0;
                spotMatchupCache = new WeakMap();
            }
            handle = nextSpotHandle++;
            gen = 1;
        }
        spotCat.setSpot(handle, nEntries, nPulls, eIds, eWeights, eStarts, eLens, pSizes, pParts);
        const nextRec = {
            handle,
            gen,
            entriesRef: entries,
            entriesLen: nEntries,
            selfIds: snapSelfIds,
            counts: snapCounts,
            pullsRefs: snapPullsRefs,
            pullsLens: snapPullsLens,
            pullVals: snapPullVals,
            pullStarts: eStarts.slice(0, nEntries),
            pullSizes: pSizes.slice(0, nPulls),
            pullParts: pParts.slice(0, nPulls)
        };
        spotHandles.set(spot, nextRec);
        return nextRec;
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

const EMPTY_SPOT_MATCHUP = Object.freeze({ efficiency: 1, eligible: true, penalty: 0, reason: 'target_efficiency' });
const DEFAULT_SPOT_MATCHUP = Object.freeze({ efficiency: 1, safeFraction: 1, eligible: true, penalty: 0 });

function spotMatchup(spot, profiles, options = {}) {
    if (!profiles?.length) return { ...EMPTY_SPOT_MATCHUP };
    if (!spot || typeof spot !== 'object') return DEFAULT_SPOT_MATCHUP;
    const maxLv = normalizeMaxTargetLevel(options.maxTargetLevel);
    const soloSafety = !!options.soloSafety;
    const optionsKey = `${soloSafety ? 1 : 0}:${maxLv}`;
    const m = mods();
    const { cat, spotCat, rowsMap } = ensureCatalogCurrent(m);
    const spotRec = ensureSpotHandle(m, cat, spotCat, rowsMap, spot);

    const bySpot = spotCacheFor(profiles, optionsKey);
    const hit = bySpot.get(spot);
    if (hit && hit.gen === spotRec.gen) return hit.result;

    const nativeSet = getCompiledSet(m, profiles);
    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const out = useLocal ? new Float64Array(4) : spotOutF64;
        const ok = nativeSet.evalSpotMatchupByHandle(
            cat, spotCat, spotRec.handle, soloSafety, maxLv, out
        );
        if (!ok) {
            throw new Error(`BotTargetMatchupNative: missing spot handle ${spotRec.handle}`);
        }
        const result = Object.freeze({
            efficiency: out[0],
            safeFraction: out[1],
            eligible: out[2] !== 0,
            penalty: out[3]
        });
        bySpot.set(spot, { gen: spotRec.gen, result });
        return result;
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function speciesPulls(profiles, entry, options = {}) {
    if (!entry) return null;
    const m = mods();
    const { cat, rowsMap } = ensureCatalogCurrent(m);
    const rawSid = Number(entry.selfId);
    if (!Number.isInteger(rawSid) || rawSid < 0 || rawSid >= UNKNOWN_NPC_SENTINEL) return null;
    const pulls = m.Pull.pullsOf(entry);
    const nPulls = pulls.length;
    if (nPulls === 0) return null;

    const maxLv = normalizeMaxTargetLevel(options.maxTargetLevel);
    if (!profiles?.length) {
        const npc = rowsMap.get(rawSid);
        if (!npc || !m.HuntingTargetPolicy.canHunt(npc)) return null;
        const npcLevel = Number(npc.template?.level || 0);
        const withinRecovery = maxLv === 0 || (maxLv !== MAX_TARGET_LEVEL_REJECT_ALL && npcLevel <= maxLv);
        const allowed = [];
        let efficiency = 0;
        let share = 0;
        for (let i = 0; i < nPulls; i++) {
            const part = Number(pulls[i][1]);
            efficiency += part;
            if (withinRecovery) {
                allowed.push([pulls[i][0], pulls[i][1]]);
                share += part;
            }
        }
        return { efficiency, canHunt: share > 0, share, allowed };
    }

    ensureNpcRegistered(m, cat, rowsMap, rawSid);
    const nativeSet = getCompiledSet(m, profiles);

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        let sizesBuf, partsBuf, allowedBuf, outF;
        if (useLocal) {
            sizesBuf = new Uint32Array(nPulls);
            partsBuf = new Float64Array(nPulls);
            allowedBuf = new Uint32Array(nPulls);
            outF = new Float64Array(2);
        } else {
            if (entryPullSizesBuf.length < nPulls) {
                const cap = Math.max(nPulls, 16);
                entryPullSizesBuf = new Uint32Array(cap);
                entryPullPartsBuf = new Float64Array(cap);
                entryOutAllowedBuf = new Uint32Array(cap);
            }
            sizesBuf = entryPullSizesBuf;
            partsBuf = entryPullPartsBuf;
            allowedBuf = entryOutAllowedBuf;
            outF = entryOutF64;
        }

        for (let i = 0; i < nPulls; i++) {
            sizesBuf[i] = Math.min(0xFFFFFFFF, Math.max(1, Math.round(Number(pulls[i][0]) || 1)));
            partsBuf[i] = Number(pulls[i][1]);
        }
        const known = nativeSet.evalEntryVerdict(
            cat, rawSid, !!options.soloSafety, maxLv, nPulls,
            sizesBuf, partsBuf, allowedBuf, outF
        );
        if (!known) return null;
        const allowed = [];
        for (let i = 0; i < nPulls; i++) {
            if (allowedBuf[i] !== 0) allowed.push([pulls[i][0], pulls[i][1]]);
        }
        const share = outF[1];
        return { efficiency: outF[0], canHunt: share > 0, share, allowed };
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function spotShares(profiles, spot, options = {}) {
    if (!spot?.npcEntries?.length) return null;
    let known = false;
    const shares = new Map(spot.npcEntries.map(entry => {
        const verdict = speciesPulls(profiles, entry, options);
        known ||= !!verdict;
        return [entry, verdict?.share ?? 0];
    }));
    return known ? shares : null;
}

function soloSpotUpperBound(profiles) {
    if (!profiles?.length) return () => true;
    const m = mods();
    let boundCat = ensureCatalogCurrent(m).cat;
    let nativeSet = getCompiledSet(m, profiles);

    return spot => {
        if (!spot || typeof spot !== 'object') return true;
        const { cat, spotCat, rowsMap } = ensureCatalogCurrent(m);
        if (cat !== boundCat) {
            boundCat = cat;
            nativeSet = getCompiledSet(m, profiles);
        }
        const spotRec = ensureSpotHandle(m, cat, spotCat, rowsMap, spot);
        const res = nativeSet.evalSoloSpotUpperBoundByHandle(cat, spotCat, spotRec.handle);
        if (res < 0) {
            throw new Error(`BotTargetMatchupNative: missing spot handle ${spotRec.handle}`);
        }
        return res !== 0;
    };
}

function getMatchupCatalogState() {
    const m = mods();
    const state = ensureCatalogCurrent(m);
    return {
        cat: state.cat,
        spotCat: state.spotCat,
        rowsMap: state.rowsMap,
        get epoch() { return catalogEpoch; },
        ensureSpot: spot => ensureSpotHandle(m, state.cat, state.spotCat, state.rowsMap, spot),
        ensureNpc: sid => ensureNpcRegistered(m, state.cat, state.rowsMap, sid),
        compileProfiles: profiles => getCompiledSet(m, profiles),
        normalizeMaxTargetLevel
    };
}

function registerVitalsOverlay(derived, baseProfiles, hp, mp, deductPotionLine, petMode, pet = null) {
    if (!Array.isArray(derived) || !Array.isArray(baseProfiles) || !baseProfiles.length) return derived;
    vitalsOverlays.set(derived, {
        baseProfiles,
        hp: Number(hp),
        mp: Number(mp),
        deductPotionLine: !!deductPotionLine,
        petMode,
        pet: pet || null,
        snap: captureProfilesSnap(derived)
    });
    return derived;
}

function resolveVitalsOverlay(profiles) {
    const ov = vitalsOverlays.get(profiles);
    if (!ov || !matchesProfilesSnap(profiles, ov.snap)) return null;
    return ov;
}

function sameVulns(a, b) {
    if (a === b) return true;
    for (let i = 0; i < NUM_VULNS; i++) {
        const k = VULN_STAT_LIST[i];
        const va = a && Number.isFinite(Number(a[k])) ? Number(a[k]) : 1;
        const vb = b && Number.isFinite(Number(b[k])) ? Number(b[k]) : 1;
        if (va !== vb) return false;
    }
    return true;
}

function samePetSustain(a, b) {
    if (a === b) return true;
    if (!a || !b) return false;
    return Number(a.amount) === Number(b.amount)
        && Number(a.mp) === Number(b.mp)
        && Number(a.castMs) === Number(b.castMs)
        && Number(a.reuseMs) === Number(b.reuseMs);
}

function sameOptionalEmpty(a, b) {
    return a === b || (!a?.length && !b?.length);
}

function petMatchesCompiled(pet, compiledPet) {
    if (!pet || !compiledPet) return false;
    if (pet === compiledPet) return true;
    return pet.servitor === true
        && Object.is(pet.level, compiledPet.level)
        && Object.is(pet.maxHp, compiledPet.maxHp)
        && Object.is(pet.pDef, compiledPet.pDef)
        && Object.is(pet.mDef, compiledPet.mDef)
        && Object.is(pet.pAtk, compiledPet.pAtk)
        && Object.is(pet.mAtk, compiledPet.mAtk)
        && Object.is(pet.atkSpd, compiledPet.atkSpd)
        && Object.is(pet.castSpd, compiledPet.castSpd)
        && Object.is(pet.accur, compiledPet.accur)
        && Object.is(pet.evasion, compiledPet.evasion)
        && Object.is(pet.critical, compiledPet.critical)
        && Object.is(pet.mCritRate, compiledPet.mCritRate)
        && Object.is(pet.dex, compiledPet.dex)
        && Object.is(pet.str, compiledPet.str)
        && Object.is(pet.maxMp, compiledPet.maxMp)
        && Object.is(pet.mp, compiledPet.mp)
        && Object.is(pet.weaponMask, compiledPet.weaponMask)
        && Object.is(pet.atkRadius, compiledPet.atkRadius)
        && Object.is(pet.shieldPDef, compiledPet.shieldPDef)
        && Object.is(pet.shieldRate, compiledPet.shieldRate)
        && Object.is(pet.classId, compiledPet.classId)
        && pet.race === compiledPet.race
        && pet.subClass === compiledPet.subClass
        && pet.weaponKind === compiledPet.weaponKind
        && pet.equipment === compiledPet.equipment
        && pet.shot === compiledPet.shot
        && pet.soloDamageReceiver === compiledPet.soloDamageReceiver
        && pet.survivalKnown === compiledPet.survivalKnown
        && pet.role === compiledPet.role
        && pet.soloAttackScores === compiledPet.soloAttackScores
        && pet.stats === compiledPet.stats
        && sameOptionalEmpty(pet.skills, compiledPet.skills)
        && sameOptionalEmpty(pet.effects, compiledPet.effects)
        && sameOptionalEmpty(pet.passives, compiledPet.passives)
        && sameOptionalEmpty(pet.buffs, compiledPet.buffs)
        && samePetSustain(pet.petSustain, compiledPet.petSustain);
}

function isUnmodifiedCatalogTarget(m, target, catStats, explicitPull) {
    if (!catStats || !target) return false;
    const rawPack = Number(target.pack);
    if (explicitPull !== null) {
        if (target.pAtk !== catStats.pAtk) return false;
        if (!(explicitPull > 1) && rawPack > 0 && rawPack !== 1) return false;
    } else {
        const pull = Number(target.pull) > 1 ? Number(target.pull) : 1;
        if (pull > 1) {
            if (!Number.isFinite(pull)
                || target.unitPAtk === null
                || !Number.isFinite(Number(target.unitPAtk))
                || target.unitPAtk !== catStats.pAtk
                || target.pack !== m.Pull.packFactor(pull, 0)
                || target.pAtk !== catStats.pAtk * target.pack) {
                return false;
            }
        } else {
            if (target.pAtk !== catStats.pAtk) return false;
            if (rawPack > 0 && rawPack !== 1) return false;
        }
    }
    return target.level === catStats.level
        && Object.is(target.mAtk, catStats.mAtk)
        && Object.is(target.pDef, catStats.pDef)
        && Object.is(target.mDef, catStats.mDef)
        && Object.is(target.basePDef, catStats.basePDef)
        && Object.is(target.baseMDef, catStats.baseMDef)
        && Object.is(target.accur, catStats.accur)
        && Object.is(target.evasion, catStats.evasion)
        && Object.is(target.critical, catStats.critical)
        && Object.is(target.mCritRate, catStats.mCritRate)
        && Object.is(target.atkSpd, catStats.atkSpd)
        && Object.is(target.castSpd, catStats.castSpd)
        && Object.is(target.runSpd, catStats.runSpd)
        && Object.is(target.atkRadius, catStats.atkRadius)
        && Object.is(target.shieldRate, catStats.shieldRate)
        && Object.is(target.shieldPDef, catStats.shieldPDef)
        && Object.is(target.dex, catStats.dex)
        && target.weaponKind === catStats.weaponKind
        && target.aiType === catStats.aiType
        && (target.undead === true) === (catStats.undead === true)
        && (target.race === catStats.race
            || String(target.race || '').toLowerCase() === String(catStats.race || '').toLowerCase())
        && sameVulns(target.vulnerabilities, catStats.vulnerabilities);
}

function decodeSurvivalResult(mask, out) {
    if (mask & 2) {
        const survival = { eligible: false, survivalRatio: 0, areaShare: 0, reason: 'potion_line' };
        return { ready: false, reason: 'no_reserve', survival };
    }
    if (mask & 4) {
        const survival = { eligible: true, survivalRatio: null };
        return { ready: true, reason: 'ready', survival };
    }
    const eligible = (mask & 8) !== 0;
    const ready = (mask & 16) !== 0;
    const survival = {
        eligible,
        survivalRatio: out[0],
        areaShare: out[1],
        seconds: out[2],
        fightSeconds: out[3],
        reason: eligible ? 'solo_survival_ready' : 'insufficient_survival_margin'
    };
    return { ready, reason: ready ? 'ready' : 'no_reserve', survival };
}

function isProfileActiveForEval(compiledEntry, profile, idx, vitalsFlags, petMode) {
    if (profile.servitor !== true) return true;
    if (petMode === PET_MODE_NONE) return false;
    if (petMode === PET_MODE_OVERRIDE_FIRST) return idx === compiledEntry.firstPetIdx;
    if ((vitalsFlags & VITALS_FLAG_WHOLE_BAR) !== 0 && compiledEntry.ownersCount === 1) {
        return idx === compiledEntry.firstPetIdx;
    }
    return true;
}

function evalSurvivalCore(m, compiledEntry, sourceProfiles, target, {
    explicitPull = null,
    minimum = 1.0,
    vitalsFlags = 0,
    ownerHp = Infinity,
    ownerMp = Infinity,
    petMode = PET_MODE_COMPILED,
    petHp = NaN,
    petOwnerMp = NaN,
    petSummonCastSec = NaN,
    attacksOf = null
}) {
    const { cat, rowsMap } = ensureCatalogCurrent(m);
    const engaged = target?.engaged === true;
    const pullSize = explicitPull !== null
        ? (Number(explicitPull) > 1 ? Number(explicitPull) : 1)
        : (Number(target?.pull) > 1 ? Number(target.pull) : 1);

    // Catalog fast path when target matches a registered C4 NPC (modulo finite damaged maxHp / pull / engaged)
    // and caller uses default channels.
    if (!attacksOf && target && typeof target === 'object'
        && Number.isFinite(Number(target.maxHp))
        && Number.isFinite(pullSize)) {
        const rawSid = Number(target.selfId);
        if (Number.isInteger(rawSid) && rawSid > 0 && rawSid < UNKNOWN_NPC_SENTINEL) {
            ensureNpcRegistered(m, cat, rowsMap, rawSid);
            const catStats = catalogNpcStats.get(rawSid);
            if (catStats && isUnmodifiedCatalogTarget(m, target, catStats, explicitPull)) {
                let targetMaxHpOverride = NaN;
                if (explicitPull !== null) {
                    if (target.maxHp !== catStats.maxHp) {
                        targetMaxHpOverride = Number(target.maxHp) * pullSize;
                    }
                } else {
                    const expectedHp = pullSize > 1 ? catStats.maxHp * pullSize : catStats.maxHp;
                    if (target.maxHp !== expectedHp) {
                        targetMaxHpOverride = Number(target.maxHp);
                    }
                }
                const useLocal = evalScratchBusy;
                if (!useLocal) evalScratchBusy = true;
                try {
                    const out = useLocal ? new Float64Array(4) : survivalOutF64;
                    const mask = compiledEntry.nativeSet.evalSoloSurvivalCatalog(
                        cat, rawSid, pullSize, targetMaxHpOverride, engaged, Number(minimum),
                        vitalsFlags, ownerHp, ownerMp, petMode, petHp, petOwnerMp, petSummonCastSec,
                        out
                    );
                    if (mask >= 0) return decodeSurvivalResult(mask, out);
                } finally {
                    if (!useLocal) evalScratchBusy = false;
                }
            }
        }
    }

    // General ad-hoc path (buffed live mobs, raid bosses, synthetic targets, non-finite maxHp, or custom attacksOf).
    const view = explicitPull !== null
        ? m.Pull.pullView({ ...target, pull: 1 }, pullSize)
        : (target || {});
    const effPull = Number(view.pull) > 1 ? Number(view.pull) : 1;
    const initPack = m.Pull.packOf(view);
    const hasUnitPAtk = effPull > 1 && Number.isFinite(Number(view.unitPAtk));
    const unitPAtk = hasUnitPAtk ? Number(view.unitPAtk) : Number(view.pAtk);
    const targetMaxHp = Number(view.maxHp);
    const rawSid = Number(view.selfId);
    const selfId = Number.isInteger(rawSid) && rawSid > 0 && rawSid < UNKNOWN_NPC_SENTINEL ? rawSid : 0;

    const useLocalNpc = npcScratchBusy;
    if (!useLocalNpc) npcScratchBusy = true;
    const useLocalEval = evalScratchBusy;
    if (!useLocalEval) evalScratchBusy = true;
    try {
        const sBuf = useLocalNpc ? new Float64Array(NPC_STATS_STRIDE) : npcStatsBuf;
        const vBuf = useLocalNpc ? new Float64Array(NUM_VULNS) : npcVulnBuf;
        const skI = useLocalNpc ? new Int32Array(MAX_SKILLS_PER_NPC * NPC_SKILL_I32_STRIDE) : npcSkillI32Buf;
        const skF = useLocalNpc ? new Float64Array(MAX_SKILLS_PER_NPC * NPC_SKILL_F64_STRIDE) : npcSkillF64Buf;
        const packed = packNpcStatsIntoBufs(m, view, selfId, sBuf, vBuf, skI, skF);

        let chCounts = EMPTY_I32;
        let chFlags = EMPTY_I32;
        let chF64 = EMPTY_F64;
        if (attacksOf) {
            const nProf = sourceProfiles.length;
            const lists = new Array(nProf);
            let totalCh = 0;
            for (let i = 0; i < nProf; i++) {
                if (!isProfileActiveForEval(compiledEntry, sourceProfiles[i], i, vitalsFlags, petMode)) {
                    lists[i] = EMPTY_ARR;
                    continue;
                }
                const list = attacksOf(sourceProfiles[i], view) || EMPTY_ARR;
                if (list.length > MAX_SKILLS_PER_PROFILE + 1) {
                    throw new RangeError(`custom attack channel count (${list.length}) exceeds bound`);
                }
                lists[i] = list;
                totalCh += list.length;
            }
            if (useLocalEval) {
                chCounts = new Int32Array(nProf);
                chFlags = new Int32Array(totalCh);
                chF64 = new Float64Array(totalCh * CUSTOM_CHANNEL_F64_STRIDE);
            } else {
                if (customChCountsBuf.length < nProf) customChCountsBuf = new Int32Array(Math.max(nProf, 8));
                if (customChFlagsBuf.length < totalCh) {
                    const cap = Math.max(totalCh, 64);
                    customChFlagsBuf = new Int32Array(cap);
                    customChF64Buf = new Float64Array(cap * CUSTOM_CHANNEL_F64_STRIDE);
                }
                chCounts = customChCountsBuf.subarray(0, nProf);
                chFlags = customChFlagsBuf;
                chF64 = customChF64Buf;
            }
            let off = 0;
            for (let i = 0; i < nProf; i++) {
                const list = lists[i];
                chCounts[i] = list.length;
                for (let j = 0; j < list.length; j++) {
                    const a = list[j];
                    chFlags[off] = (a.normal === true ? 1 : 0) | (a.area === true ? 2 : 0) | (a.magic === true ? 4 : 0);
                    const fb = off * CUSTOM_CHANNEL_F64_STRIDE;
                    chF64[fb] = Number(a.survivalWeight ?? a.weight);
                    chF64[fb + 1] = Number(a.modifier);
                    chF64[fb + 2] = a.damageBudget === undefined || a.damageBudget === null ? Infinity : Number(a.damageBudget);
                    chF64[fb + 3] = number(a.hit, 0);
                    chF64[fb + 4] = number(a.struck, 1);
                    chF64[fb + 5] = Number.isFinite(a.soloScore) ? a.soloScore : NaN;
                    off++;
                }
            }
        }

        const out = useLocalEval ? new Float64Array(4) : survivalOutF64;
        const mask = compiledEntry.nativeSet.evalSoloSurvivalAdhoc(
            packed.flags, packed.raceIdx, packed.mobWpnVulnIdx,
            sBuf, vBuf, packed.nSkills, skI, skF,
            effPull, initPack, unitPAtk, hasUnitPAtk, targetMaxHp, engaged, Number(minimum),
            vitalsFlags, ownerHp, ownerMp, petMode, petHp, petOwnerMp, petSummonCastSec,
            chCounts, chFlags, chF64, out
        );
        return decodeSurvivalResult(mask, out);
    } finally {
        if (!useLocalEval) evalScratchBusy = false;
        if (!useLocalNpc) npcScratchBusy = false;
    }
}

function evalWithOptionalOverlay(m, profiles, target, {
    minimum = 1.0,
    checkPotionLine = false,
    attacksOf = null
}) {
    if (!Array.isArray(profiles) || !profiles.length) {
        return { ready: true, reason: 'ready', survival: { eligible: true, survivalRatio: null } };
    }
    const baseFlags = checkPotionLine ? VITALS_FLAG_CHECK_POTION : 0;
    const ov = !attacksOf ? resolveVitalsOverlay(profiles) : null;
    if (ov) {
        const baseEntry = getCompiledEntry(m, ov.baseProfiles);
        if (baseEntry) {
            let petMode = ov.petMode;
            let petHp = NaN;
            let petOwnerMp = NaN;
            let petSummonCastSec = NaN;
            let canReuseBase = true;
            if (ov.petMode === PET_MODE_OVERRIDE_FIRST) {
                if (!ov.pet) {
                    petMode = PET_MODE_NONE;
                } else if (baseEntry.firstPet && petMatchesCompiled(ov.pet, baseEntry.firstPet)) {
                    petHp = number(ov.pet.hp, ov.pet.maxHp);
                    petOwnerMp = Math.max(0, Number(ov.pet.ownerMp) || 0);
                    petSummonCastSec = Math.max(0, number(ov.pet.summonCastMs, 0)) / 1000;
                } else {
                    canReuseBase = false;
                }
            }
            if (canReuseBase) {
                const flags = baseFlags | VITALS_FLAG_HAS_OWNER_VITALS
                    | (ov.deductPotionLine ? VITALS_FLAG_DEDUCT_POTION : 0);
                return evalSurvivalCore(m, baseEntry, ov.baseProfiles, target, {
                    minimum,
                    vitalsFlags: flags,
                    ownerHp: ov.hp,
                    ownerMp: ov.mp,
                    petMode,
                    petHp,
                    petOwnerMp,
                    petSummonCastSec
                });
            }
        }
    }
    const entry = getCompiledEntry(m, profiles);
    return evalSurvivalCore(m, entry, profiles, target, {
        minimum,
        vitalsFlags: baseFlags,
        attacksOf
    });
}

function soloSurvival(profiles, target, minimum = 1.0, attacksOf = null) {
    const m = mods();
    return evalWithOptionalOverlay(m, profiles, target, {
        minimum,
        checkPotionLine: false,
        attacksOf
    }).survival;
}

function evaluateReadiness(remaining, target, attacksOf = null) {
    const m = mods();
    return evalWithOptionalOverlay(m, remaining, target, {
        minimum: 1.0,
        checkPotionLine: true,
        attacksOf
    });
}

function evaluateReadinessAtVitals(profiles, hp, mp, pet, target, pullSize = 1) {
    if (!Array.isArray(profiles) || !profiles.length) {
        return { ready: true, reason: 'ready', survival: { eligible: true, survivalRatio: null } };
    }
    const m = mods();
    const baseEntry = getCompiledEntry(m, profiles);
    const normHp = Number(hp);
    const normMp = Number(mp);
    const flags = VITALS_FLAG_CHECK_POTION | VITALS_FLAG_DEDUCT_POTION | VITALS_FLAG_HAS_OWNER_VITALS;
    if (!pet) {
        return evalSurvivalCore(m, baseEntry, profiles, target, {
            explicitPull: pullSize,
            minimum: 1.0,
            vitalsFlags: flags,
            ownerHp: normHp,
            ownerMp: normMp,
            petMode: PET_MODE_NONE
        });
    }
    if (baseEntry.firstPet && petMatchesCompiled(pet, baseEntry.firstPet)) {
        return evalSurvivalCore(m, baseEntry, profiles, target, {
            explicitPull: pullSize,
            minimum: 1.0,
            vitalsFlags: flags,
            ownerHp: normHp,
            ownerMp: normMp,
            petMode: PET_MODE_OVERRIDE_FIRST,
            petHp: number(pet.hp, pet.maxHp),
            petOwnerMp: Math.max(0, Number(pet.ownerMp) || 0),
            petSummonCastSec: Math.max(0, number(pet.summonCastMs, 0)) / 1000
        });
    }
    // Pet changed tier/stats or was not in base profiles: evaluate with exact derived profiles.
    const owners = profiles.filter(profile => profile.servitor !== true);
    const derived = owners.map(profile => {
        if (profile.soloDamageReceiver === false) return profile;
        const bar = Number(profile.maxHp);
        let nextHp = Math.min(profile.maxHp, normHp);
        if (bar > 0 && Number.isFinite(nextHp)) nextHp -= computePotionLine(m, profile) * bar;
        return { ...profile, maxHp: nextHp, mp: Math.min(profile.maxMp, normMp) };
    });
    derived.push(pet);
    const entry = getCompiledEntry(m, derived);
    return evalSurvivalCore(m, entry, derived, target, {
        explicitPull: pullSize,
        minimum: 1.0,
        vitalsFlags: VITALS_FLAG_CHECK_POTION
    });
}

function soloCanHunt(profiles, target, { maxTargetLevel, npcLevel, attacksOf = null } = {}, evaluateFallback = null) {
    if (!Array.isArray(profiles) || !profiles.length) {
        const res = { eligible: true, survivalRatio: null };
        if (maxTargetLevel && Number(npcLevel || 0) > maxTargetLevel) {
            return { ...res, eligible: false, reason: 'recovery_level' };
        }
        return evaluateFallback ? { ...evaluateFallback(profiles, target), survivalRatio: null } : res;
    }
    const m = mods();
    const entry = getCompiledEntry(m, profiles);
    let survival;
    if (entry.ownersCount === 1) {
        const readiness = evalSurvivalCore(m, entry, profiles, target, {
            minimum: 1.0,
            vitalsFlags: VITALS_FLAG_WHOLE_BAR | VITALS_FLAG_CHECK_POTION,
            attacksOf
        });
        survival = {
            ...readiness.survival,
            eligible: readiness.ready,
            reason: readiness.ready ? readiness.survival?.reason : 'insufficient_survival_margin'
        };
    } else {
        survival = evalSurvivalCore(m, entry, profiles, target, {
            minimum: 1.0,
            vitalsFlags: 0,
            attacksOf
        }).survival;
    }
    if (maxTargetLevel && Number(npcLevel || 0) > maxTargetLevel) {
        return { ...survival, eligible: false, reason: 'recovery_level' };
    }
    if (survival.survivalRatio === null && evaluateFallback) {
        return { ...evaluateFallback(profiles, target), survivalRatio: null };
    }
    return survival;
}

module.exports = {
    loadNativeAddon,
    spotMatchup,
    speciesPulls,
    spotShares,
    soloSpotUpperBound,
    registerVitalsOverlay,
    soloSurvival,
    evaluateReadiness,
    evaluateReadinessAtVitals,
    soloCanHunt,
    PET_MODE_COMPILED,
    PET_MODE_NONE,
    PET_MODE_OVERRIDE_FIRST,
    resetCatalogState,
    getMatchupCatalogState
};
