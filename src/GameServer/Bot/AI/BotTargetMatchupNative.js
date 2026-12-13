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
const PROFILE_F64_STRIDE = 58;
const BOT_SKILL_I32_STRIDE = 2;
const BOT_SKILL_F64_STRIDE = 9;
const NPC_SKILL_I32_STRIDE = 2;
const NPC_SKILL_F64_STRIDE = 6;
const NUM_VULNS = 9;
const NUM_BONUSES = 8;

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
        EncounterReadiness: invoke('GameServer/Bot/AI/BotEncounterReadiness')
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
const entryOutF64 = new Float64Array(2);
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
let spotHandles = new WeakMap(); // spot -> { handle, gen, entriesRef, entriesLen, selfIds, counts, pullsRefs, pullsLens, pullVals }
let nextSpotHandle = 0;
let compiledSets = new WeakMap(); // profiles -> NativeMatchupProfileSet
let spotMatchupCache = new WeakMap(); // profiles -> Map<optionsKey, WeakMap<spot, { gen, result }>>
let catalogEpoch = 0;

function resetCatalogState() {
    catalogEpoch++;
    catalog = null;
    spotCatalog = null;
    lastNpcRowsMap = null;
    registeredNpcs = new Map();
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
        spotHandles = new WeakMap();
        nextSpotHandle = 0;
        compiledSets = new WeakMap();
        spotMatchupCache = new WeakMap();
    }
    return { cat: catalog, spotCat: spotCatalog, rowsMap };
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
        return true;
    }

    const stats = m.ColdCombatProfile.npcCombatStats(npc);
    if (!stats) {
        cat.registerUnhuntable(selfId);
        registeredNpcs.set(selfId, true);
        return true;
    }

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

    const useLocal = npcScratchBusy;
    if (!useLocal) npcScratchBusy = true;
    try {
        const sBuf = useLocal ? new Float64Array(NPC_STATS_STRIDE) : npcStatsBuf;
        const vBuf = useLocal ? new Float64Array(NUM_VULNS) : npcVulnBuf;
        const skI = useLocal ? new Int32Array(Math.max(1, dmgSkills.length) * NPC_SKILL_I32_STRIDE) : npcSkillI32Buf;
        const skF = useLocal ? new Float64Array(Math.max(1, dmgSkills.length) * NPC_SKILL_F64_STRIDE) : npcSkillF64Buf;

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
        cat.registerNpc(selfId, flags, raceIdx, mobWpnVulnIdx, sBuf, vBuf, dmgSkills.length, skI, skF);
        registeredNpcs.set(selfId, true);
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
function computeSpendableMp(m, profile, role) {
    const maxMp = number(profile.maxMp, 0);
    if (!(maxMp > 0)) return 0;
    const mp = Math.min(maxMp, number(profile.mp, maxMp));
    if (profile.servitor === true) return mp;
    let reserve = mpReserves.get(profile);
    if (reserve === undefined) {
        const Policy = m.BotClassPolicy;
        reserve = Policy.offensiveMpReserve(Policy.profileFor(profile, { mode: 'solo_pve' }), role);
        mpReserves.set(profile, reserve);
    }
    return Math.max(0, mp - reserve * maxMp);
}

function getCompiledSet(m, profiles) {
    const cached = compiledSets.get(profiles);
    if (cached) return cached;

    if (!Array.isArray(profiles) || profiles.length === 0) return null;
    if (profiles.length > MAX_PROFILES_PER_SET) {
        throw new RangeError(`BotTargetMatchup profile count (${profiles.length}) exceeds native bound (${MAX_PROFILES_PER_SET})`);
    }
    const mod = requireMatchupAddon();

    const { Rules, DAMAGE_TYPES, Roles, RestPolicy, PetTankRule, HitRules, CombatantView, ColdCombatProfile, EncounterReadiness } = m;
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

    let remainingOwnerHp = NaN;
    if (owners.length === 1) {
        const rem = EncounterReadiness.atWholeBar(profiles);
        remainingOwnerHp = Number(rem[0]?.maxHp);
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
            const spendable = computeSpendableMp(m, p, role);
            const maxMp = number(p.maxMp, 0);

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
                    || (maxMp > 0 && number(skill.mp, 0) > spendable)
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
                const mpCasts = mpCost > 0 ? Math.floor(spendable / skill.mp) : Infinity;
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
                    mpCasts,
                    soloScore
                });
            }
            skillRanges[i] = [start, count];
            profileMeta[i] = { isMage, kind, isBow, nativeStatsNow, nativeStats0 };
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
            const { isMage, kind, isBow, nativeStatsNow, nativeStats0 } = profileMeta[i];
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
            const wholeBarHp = (p.servitor !== true && owners.length === 1) ? remainingOwnerHp : maxHpNum;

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
            skF[sbf + 7] = sk.mpCasts;
            skF[sbf + 8] = sk.soloScore;
        }

        const nativeSet = new mod.NativeMatchupProfileSet(
            nProfiles, pairOwner, pairPet, pI, pF, totalSkills, skI, skF
        );
        compiledSets.set(profiles, nativeSet);
        return nativeSet;
    } finally {
        if (!useLocal) profScratchBusy = false;
    }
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

module.exports = {
    loadNativeAddon,
    spotMatchup,
    speciesPulls,
    spotShares,
    soloSpotUpperBound,
    resetCatalogState,
    getMatchupCatalogState
};
