'use strict';

// Live Rust spot evaluation engine (`l2-spot-eval-core` via `SpotEvalNative` +
// `l2-matchup-core` via `BotTargetMatchup`). Computes exact C4 solo hunting
// throughput, cycle timings, consumption, and Poisson inventory stack growth
// on demand from DataCache and the compact 1,574-spot composition catalog
// (`data/Bots/spot-reward-npcs.json`), replacing the 20 MB baked `spot-table.json`
// and 34 MB SharedArrayBuffer.
//
// Worker-safe: zero Database / World / BotManager / Network imports; all
// runtime domain modules are lazy-loaded on first use to preserve clean module
// initialization order across main and worker threads.

const fs = require('fs');
const path = require('path');
const SpotEvalNative = require('./SpotEvalNative');
const BotTargetMatchupNative = require('./BotTargetMatchupNative');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');

const REWARD_CATALOG_FILE = path.resolve(__dirname, '../../../../data/Bots/spot-reward-npcs.json');
const SPOT_CELL_SIZE = 6000;
const MAX_LEVEL = 78;
const REF_GAP = 6;
const BAND_LEVELS = 2;
const MIN_EVAL_GAP = -4;
const START_TS = 1_750_000_000_000;
const MAX_BOT_BUNDLES = 2048;
const MAX_COMBAT_CACHE = 4096;
const MAX_SPOT_DROP_STREAMS = 512;
const STACK_HORIZON_HOURS = 2;
const MAX_REWARD_CACHE = 4096;
const UNKNOWN_NPC_SENTINEL = 0xFFFFFFFF;
const POTION_COOLDOWN_S = 14;
const LESSER_HEAL_POTION_ID = 1060;
const LESSER_HEAL_POTION_HEAL = 112;
const HEAL_POTION_ID = 1061;
const HEAL_POTION_HEAL = 336;

const ROLE_LINES = Object.freeze({
    dps: '2',
    mage: '12',
    tank: '5',
    dagger: '8',
    archer: '24',
    healer: '16',
    buffer: '17',
    spoiler: '55',
    summoner: '14',
    chanter: '52'
});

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

const SOLO_EXCLUDED_ID_RE = /:(?:catacomb_|necropolis_)/i;
const EMPTY_F64 = new Float64Array(0);
const EMPTY_ARR = Object.freeze([]);

let cachedMods = null;
function mods() {
    if (cachedMods) return cachedMods;
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    cachedMods = {
        Rules,
        DAMAGE_TYPES: new Set([
            Rules.DAMAGE, Rules.DAMAGE_EFFECT, Rules.DRAIN,
            Rules.DEATH_LINK, Rules.FATAL, Rules.BLOW
        ]),
        DataCache: invoke('GameServer/DataCache'),
        ClassProgression: invoke('GameServer/ClassProgression'),
        BotRoles: invoke('GameServer/Bot/AI/BotRoles'),
        HuntCycle: invoke('GameServer/Bot/AI/HuntCycle'),
        ColdCombatProfile: invoke('GameServer/Bot/Population/ColdCombatProfile'),
        ColdRest: invoke('GameServer/Bot/Population/ColdRest'),
        ColdMobAction: invoke('GameServer/Bot/Population/ColdMobAction'),
        ColdClassPolicy: invoke('GameServer/Bot/Population/ColdClassPolicy'),
        PartyBuffLoadout: invoke('GameServer/Bot/AI/PartyBuffLoadout'),
        EffectStore: invoke('GameServer/Effects/EffectStore'),
        SoloSelfHeal: invoke('GameServer/Bot/AI/SoloSelfHeal'),
        ShotStock: invoke('GameServer/Inventory/ShotStock'),
        Potions: invoke('GameServer/Bot/AI/HealingPotionStock'),
        RestPolicy: invoke('GameServer/Bot/AI/RestPolicy'),
        TargetMatchup: invoke('GameServer/Bot/AI/BotTargetMatchup'),
        Pull: invoke('GameServer/Bot/AI/BotPullEstimate'),
        PetTankRule: invoke('GameServer/Bot/AI/PetTankRule'),
        HitRules: invoke('GameServer/Combat/HitRules'),
        NpcSkills: invoke('GameServer/Npc/NpcSkills'),
        NpcCombatChoice: invoke('GameServer/Npc/NpcCombatChoice'),
        HuntingTargetPolicy: invoke('GameServer/Bot/AI/BotHuntingTargetPolicy'),
        RaidSafety: invoke('GameServer/Bot/AI/BotRaidSafety'),
        MobExperience: invoke('GameServer/Progression/MobExperience'),
        ProgressionRates: invoke('GameServer/ProgressionRates'),
        Rewards: require('../Economy/SpotRewardExpectation')
    };
    return cachedMods;
}

let cachedRoleClasses = null;
let cachedRoles = null;
function roleClasses() {
    if (cachedRoleClasses) return cachedRoleClasses;
    const { ClassProgression } = mods();
    const out = {};
    for (const seconds of Object.values(ClassProgression.secondProfMap)) {
        for (const second of seconds) {
            out[String(second)] = ClassProgression.lineage(second);
        }
    }
    cachedRoleClasses = out;
    cachedRoles = Object.keys(out).sort((a, b) => Number(a) - Number(b));
    return cachedRoleClasses;
}

function roles() {
    if (!cachedRoles) roleClasses();
    return cachedRoles;
}

function resolveLine(role) {
    const key = typeof role === 'string' ? role : `${role}`;
    const classes = roleClasses();
    if (classes[key]) return key;
    const mapped = ROLE_LINES[key];
    return mapped && classes[mapped] ? mapped : null;
}

function lineClasses(role) {
    const line = resolveLine(role);
    return line ? roleClasses()[line] : null;
}

function roleClass(role, level) {
    const classes = lineClasses(role);
    return classes ? classes[level < 20 ? 0 : level < 40 ? 1 : 2] : null;
}

function lineClass(role) {
    const classes = lineClasses(role);
    return classes ? classes[2] : null;
}

function roleFor(state = {}) {
    const { BotRoles } = mods();
    const role = BotRoles.tableRoleFor(state);
    const classId = state.stats?.classId ?? state.classId ?? null;
    const future = BotRoles.kitClassId({ classId, characterId: state.characterId });
    const target = future ?? BotRoles.roleClassId(classId);
    const classes = roleClasses();
    if (!Number.isInteger(target)) return role;
    if (classes[target]) return String(target);
    const own = ROLE_LINES[role];
    if (own && classes[own]?.includes(target)) return own;
    return roles().find((line) => classes[line]?.includes(target)) || role;
}

function soloWalkMs(density, runSpd, area = SPOT_CELL_SIZE * SPOT_CELL_SIZE, reach = 0) {
    const effectiveArea = Number(area) > 0 ? Number(area) : SPOT_CELL_SIZE * SPOT_CELL_SIZE;
    const spacing = Math.max(
        0,
        Math.sqrt(effectiveArea) / (2 * Math.sqrt(Math.max(1, Number(density) || 1)))
            - Math.max(0, Number(reach) || 0)
    );
    return Math.round(spacing / Math.max(1, Number(runSpd) || 1) * 1000);
}

// Per-thread engine and caches, invalidated when DataCache tables rotate.
let evalEngine = null;
let dataSignatureNpcs = null;
let dataSignatureNpcsLen = -1;
let dataSignatureRewards = null;
let dataSignatureRewardsLen = -1;
let dataSignatureItems = null;
let dataSignatureItemsLen = -1;
let dataSignatureSkills = null;
let dataSignatureSkillsLen = -1;
let lastMatchupEpoch = -1;

let catalogData = null;
const kitKeyCache = new Map();
const bundleKeyToId = new Map();
let nextKitId = 1;
const botBundles = new Map();
const combatCache = new Map();
let combatCacheCatVer = -1;
const mobSpecs = new Map();
const npcDropStreams = new Map();
const rewardCache = new Map();
let rewardCacheRev = -1;
let liveSpotMeta = new WeakMap();
let nextLiveSpotId = 1;

let evalScratchBusy = false;
const combatOutF64 = new Float64Array(15);
let combatMixOutF64 = new Float64Array(128);

function normalizeLevel(level, maxLevel = MAX_LEVEL) {
    const num = Number(level);
    if (!Number.isFinite(num) || num < 1) return null;
    return Math.min(maxLevel, Math.max(1, Math.round(num)));
}

function bundleIdFor(bundleKey) {
    let id = bundleKeyToId.get(bundleKey);
    if (id === undefined) {
        if (nextKitId > 1_000_000) {
            engineEpoch++;
            bundleKeyToId.clear();
            kitKeyCache.clear();
            botBundles.clear();
            combatCache.clear();
            mobSpecs.clear();
            nextKitId = 1;
            if (evalEngine) evalEngine.clearCache();
        }
        id = nextKitId++;
        bundleKeyToId.set(bundleKey, id);
    }
    return id;
}

let engineEpoch = 1;
function cacheEpoch() {
    syncDataCache();
    return engineEpoch;
}
function getEngine() {
    if (!evalEngine) evalEngine = SpotEvalNative.createSpotEvalEngine(32768);
    return evalEngine;
}

function clearCaches() {
    engineEpoch++;
    kitKeyCache.clear();
    bundleKeyToId.clear();
    nextKitId = 1;
    botBundles.clear();
    combatCache.clear();
    combatCacheCatVer = -1;
    mobSpecs.clear();
    npcDropStreams.clear();
    rewardCache.clear();
    rewardCacheRev = -1;
    liveSpotMeta = new WeakMap();
    nextLiveSpotId = 1;
    if (evalEngine) evalEngine.clearCache();
}

function syncDataCache() {
    const { DataCache } = mods();
    const npcs = DataCache.npcs;
    const npcsLen = npcs ? npcs.length : -1;
    const rewards = DataCache.npcRewards;
    const rewardsLen = rewards ? rewards.length : -1;
    const items = DataCache.items;
    const itemsLen = items ? items.length : -1;
    const skills = DataCache.skills;
    const skillsLen = skills ? skills.length : -1;
    const matchupEpoch = BotTargetMatchupNative.getMatchupCatalogState().epoch;
    if (npcs !== dataSignatureNpcs || npcsLen !== dataSignatureNpcsLen
        || rewards !== dataSignatureRewards || rewardsLen !== dataSignatureRewardsLen
        || items !== dataSignatureItems || itemsLen !== dataSignatureItemsLen
        || skills !== dataSignatureSkills || skillsLen !== dataSignatureSkillsLen
        || matchupEpoch !== lastMatchupEpoch) {
        dataSignatureNpcs = npcs;
        dataSignatureNpcsLen = npcsLen;
        dataSignatureRewards = rewards;
        dataSignatureRewardsLen = rewardsLen;
        dataSignatureItems = items;
        dataSignatureItemsLen = itemsLen;
        dataSignatureSkills = skills;
        dataSignatureSkillsLen = skillsLen;
        lastMatchupEpoch = matchupEpoch;
        catalogData = null;
        clearCaches();
    }
}

function loadCatalog() {
    syncDataCache();
    if (catalogData) return catalogData;
    const { DataCache } = mods();
    const parsed = JSON.parse(fs.readFileSync(REWARD_CATALOG_FILE, 'utf8'));
    const rawRows = Array.isArray(parsed.rows) ? parsed.rows : [];
    const spots = [];
    const byId = new Map();
    const spotLevels = new Float64Array(rawRows.length);

    for (let i = 0; i < rawRows.length; i++) {
        const row = rawRows[i];
        const id = String(row[0]);
        const rawEntries = Array.isArray(row[1]) ? row[1] : [];
        const adenaMin = Number(row[2]) || 0;
        const adenaMax = Number(row[3]) || 0;
        const spawnArea = Number(row[4]) || 0;
        const soloExcluded = row[5] === 1 || SOLO_EXCLUDED_ID_RE.test(id);

        let sumLvl = 0;
        let density = 0;
        const npcEntries = new Array(rawEntries.length);
        for (let j = 0; j < rawEntries.length; j++) {
            const rawEntry = rawEntries[j];
            const selfId = Number(rawEntry[0]);
            const count = Math.max(1, Number(rawEntry[1]) || 1);
            const pulls = Array.isArray(rawEntry[2]) && rawEntry[2].length ? rawEntry[2] : undefined;
            const npc = ItemTemplateIndex.find(DataCache.npcs, selfId);
            const lvl = Number(npc?.template?.level || 1);
            sumLvl += lvl * count;
            density += count;
            npcEntries[j] = pulls ? { selfId, count, pulls } : { selfId, count };
        }
        const avgLevel = density > 0
            ? Math.max(1, Math.round(Math.round((sumLvl / density) * 10) / 10))
            : 1;
        const rec = {
            index: i,
            id,
            avgLevel,
            density,
            spawnArea,
            soloExcluded,
            npcEntries,
            packedEntries: null,
            rewards: { adenaMin, adenaMax },
            mobAccur: null,
            mobEvasion: null,
            maxMobExp: -1,
            maxMobLevel: 0,
            minMobHp: 1,
            minMobPDef: 1,
            minMobMDef: 1,
            maxPull: 1
        };
        spots.push(rec);
        byId.set(id, rec);
        spotLevels[i] = avgLevel;
    }

    catalogData = {
        geodata: parsed.geodata ?? null,
        spots,
        byId,
        spotLevels
    };
    return catalogData;
}

function ensureSpotMobStats(spotRec) {
    if (spotRec.mobAccur !== null) return;
    const { DataCache, ColdCombatProfile, HuntingTargetPolicy, RaidSafety } = mods();
    const rows = [];
    for (let i = 0; i < spotRec.npcEntries.length; i++) {
        const entry = spotRec.npcEntries[i];
        const npc = ItemTemplateIndex.find(DataCache.npcs, entry.selfId);
        if (!npc || !HuntingTargetPolicy.canHunt(npc) || RaidSafety.isProtectedRaidEntity(npc)) continue;
        rows.push({ selfId: entry.selfId, count: entry.count, npc });
    }
    let share = 0;
    let accur = 0;
    let evasion = 0;
    for (const { entry, chance } of ColdCombatProfile.killChances(ColdCombatProfile.killDraw(rows, rows))) {
        const mob = ColdCombatProfile.npcCombatStats(entry.npc);
        if (!mob || !(chance > 0)) continue;
        share += chance;
        accur += chance * mob.accur;
        evasion += chance * mob.evasion;
    }
    spotRec.mobAccur = share > 0 ? Number((accur / share).toPrecision(4)) : 0;
    spotRec.mobEvasion = share > 0 ? Number((evasion / share).toPrecision(4)) : 0;
}

function getMobSpec(selfId) {
    const id = Number(selfId);
    const held = mobSpecs.get(id);
    if (held !== undefined) return held;
    const {
        DataCache, ColdCombatProfile, ColdMobAction,
        NpcSkills, NpcCombatChoice, HuntingTargetPolicy, RaidSafety
    } = mods();
    const npc = ItemTemplateIndex.find(DataCache.npcs, id);
    if (!npc || !HuntingTargetPolicy.canHunt(npc) || RaidSafety.isProtectedRaidEntity(npc)) {
        mobSpecs.set(id, null);
        return null;
    }
    const st = ColdCombatProfile.npcCombatStats(npc);
    if (!st || !(st.maxHp > 0)) {
        mobSpecs.set(id, null);
        return null;
    }

    const vuln = new Array(9);
    for (let i = 0; i < 9; i++) {
        vuln[i] = ColdCombatProfile.npcVulnerability(st, VULN_STAT_LIST[i]);
    }

    const rawSkills = NpcSkills.combatSkillsFor({ fetchSelfId: () => id });
    const aiType = rawSkills.length ? NpcCombatChoice.aiTypeFor(st.aiType, rawSkills, st.atkRadius) : 'fighter';
    let bestSpell = null;
    for (let i = 0; i < rawSkills.length; i++) {
        const sk = rawSkills[i];
        if (sk.fetchTargetKind?.() !== 'enemy' || NpcCombatChoice.category(sk) !== 'damage') continue;
        if (sk.fetchSpell?.() !== true) continue;
        const power = Number(sk.fetchPower?.() || 0);
        if (power > 0 && (!bestSpell || power > bestSpell.power)) {
            bestSpell = {
                power,
                castMs: Math.max(250, Number(sk.fetchHitTime?.() || 1500)),
                magicLevel: Number(sk.fetchSemantic?.()?.magicLevel || st.level),
                levelDepend: Number(sk.fetchSemantic?.()?.levelDepend || 0)
            };
        }
    }
    let spellShare = 0;
    if (bestSpell) {
        if (aiType === 'mage' || aiType === 'mystic') spellShare = 0.75;
        else if (aiType === 'priest' || aiType === 'healer') spellShare = 0.35;
        else spellShare = 0.15;
    }

    const view = {
        pAtk: st.pAtk,
        pAtkRnd: st.pAtkRnd || 10,
        mAtk: st.mAtk,
        critRate: st.critical,
        critDamageMul: 1,
        critDamageAdd: 0,
        mCritRate: st.mCritRate,
        pDef: st.pDef,
        mDef: st.mDef,
        shieldPDef: st.shieldPDef,
        shieldRate: st.shieldRate,
        dex: st.dex
    };
    const meleeMs = ColdMobAction.mobAttackMs(st);
    const isBow = st.weaponKind === 'Weapon.Bow';
    const maxHpMultiplier = NpcSkills.templateMaxHpMultiplierFor(npc);
    const rewardExp = Math.max(0, Number(st.rewardExp || 0) * maxHpMultiplier);
    const rewardSp = Math.max(0, Number(st.rewardSp || 0) * maxHpMultiplier);
    const runSpd = Number(st.runSpd) || 0;
    const atkRadius = Number(st.atkRadius) || 40;
    const meleeOnly = ColdMobAction.meleeOnly(st);
    const baseSpec = {
        attacker: view,
        defender: view,
        vuln,
        npcId: id,
        level: st.level,
        maxHp: st.maxHp,
        accuracy: st.accur,
        evasion: st.evasion,
        meleeMs,
        isBow,
        undead: Boolean(st.undead),
        meleeOnly,
        atkRadius,
        runSpd,
        spellShare,
        spellPower: bestSpell ? bestSpell.power : 0,
        spellCastMs: bestSpell ? bestSpell.castMs : 2000,
        spellMagicLevel: bestSpell ? bestSpell.magicLevel : st.level,
        spellLevelDepend: bestSpell ? bestSpell.levelDepend : 0,
        exp: rewardExp,
        sp: rewardSp,
        adenaAvg: 0,
        lootAvg: 0,
        spawnCapKph: 0,
        pullSize: 1
    };

    let maxVuln = 1;
    for (let i = 0; i < vuln.length; i++) {
        if (vuln[i] > maxVuln) maxVuln = vuln[i];
    }
    const baseBuf = SpotEvalNative.packMobSpec(baseSpec);
    getEngine().registerMob(id, baseBuf, rewardExp, rewardSp);

    const record = {
        selfId: id,
        level: st.level,
        maxHp: st.maxHp,
        pDef: Math.max(1, Number(st.pDef) || 1),
        mDef: Math.max(1, Number(st.mDef) || 1),
        maxVuln,
        runSpd,
        atkRadius,
        meleeOnly,
        exp: rewardExp,
        sp: rewardSp
    };
    mobSpecs.set(id, record);
    return record;
}

function getNpcDropStreams(selfId) {
    const id = Number(selfId);
    const held = npcDropStreams.get(id);
    if (held !== undefined) return held;
    const { DataCache } = mods();
    const reward = ItemTemplateIndex.find(DataCache.npcRewards, id);
    if (!reward) {
        npcDropStreams.set(id, EMPTY_ARR);
        return EMPTY_ARR;
    }
    const streams = [];
    for (const kind of ['drop', 'spoil']) {
        const isSpoil = kind === 'spoil';
        const groups = reward[isSpoil ? 'spoils' : 'rewards'] || [];
        for (let g = 0; g < groups.length; g++) {
            const group = groups[g];
            const items = group?.items || [];
            if (!items.length) continue;
            const rawOverall = group.overall ?? group.chance ?? 100;
            const groupChance = Math.min(1, Math.max(0, Number(rawOverall)) / 100);
            if (!(groupChance > 0)) continue;
            if (isSpoil) {
                for (let k = 0; k < items.length; k++) {
                    const item = items[k];
                    const itemId = Number(item.selfId);
                    if (itemId === 57) continue;
                    const itemChance = Math.min(1, Math.max(0, Number(item.chance || 0)) / 100);
                    const p = groupChance * itemChance;
                    if (!(p > 0)) continue;
                    const tmpl = ItemTemplateIndex.find(DataCache.items, itemId);
                    streams.push({
                        itemId,
                        groupChance: p,
                        itemShare: 1,
                        stackable: tmpl?.etc?.stackable !== false,
                        isSpoil: true
                    });
                }
            } else {
                let totalWeight = 0;
                for (let k = 0; k < items.length; k++) {
                    totalWeight += Math.max(0, Number(items[k].chance || 0));
                }
                if (!(totalWeight > 0)) continue;
                for (let k = 0; k < items.length; k++) {
                    const item = items[k];
                    const itemId = Number(item.selfId);
                    if (itemId === 57) continue;
                    const weight = Math.max(0, Number(item.chance || 0));
                    const itemShare = weight / totalWeight;
                    if (!(itemShare > 0)) continue;
                    const tmpl = ItemTemplateIndex.find(DataCache.items, itemId);
                    streams.push({
                        itemId,
                        groupChance,
                        itemShare,
                        stackable: tmpl?.etc?.stackable !== false,
                        isSpoil: false
                    });
                }
            }
        }
    }
    npcDropStreams.set(id, streams);
    return streams;
}

function applySoloSelfBuffs(state, baseProf) {
    const { Rules, PartyBuffLoadout, EffectStore, ColdCombatProfile } = mods();
    const weaponMask = Number(baseProf.weaponMask) || 0;
    const weaponKind = String(baseProf.equipment?.weaponKind || '');
    const weapon = weaponKind ? {
        fetchKind: () => weaponKind,
        fetchName: () => '',
        fetchPAtk: () => Number(baseProf.equipment?.pAtk || 0),
        fetchMAtk: () => Number(baseProf.equipment?.mAtk || 0)
    } : null;
    const actor = {
        inventory: state.inventory,
        classId: baseProf.classId,
        level: baseProf.level,
        fetchId: () => Number(state.characterId || 0),
        fetchClassId: () => Number(baseProf.classId || 0),
        fetchLevel: () => Number(baseProf.level || 1),
        fetchHp: () => Number(baseProf.maxHp || 1),
        fetchMaxHp: () => Number(baseProf.maxHp || 1),
        isDead: () => false,
        backpack: {
            fetchItems: () => [],
            fetchEquippedWeapon: () => weapon,
            fetchTotalWeaponKind: () => weaponKind
        }
    };
    const candidates = [];
    for (const sk of baseProf.skills || []) {
        if (!sk || sk.passive === true) continue;
        const sem = Rules.resolveCached(sk);
        const st = String(sem.skillType || '');
        const durMs = Math.max(0, Number(sem.durationMs ?? sk.buffTime) || 0);
        const reuseMs = Math.max(0, Number(sk.reuse) || 0);
        if (sem.effectType !== 'buff'
            || !(['friendly', 'ally', 'party'].includes(sem.target) || (sem.target === 'self' && !sem.condition))
            || sem.isDance === true
            || st === 'hot' || st === 'healHot' || st === 'manaHot'
            || String(sem.effect || '').toLowerCase() === 'kiss_of_eva'
            || durMs < 60000
            || reuseMs > durMs) {
            continue;
        }
        const req = Number(sem.requires?.weaponsAllowed) || 0;
        if (req && (req & weaponMask) === 0) continue;
        const adapter = {
            coldRecord: sk,
            fetchSelfId: () => Number(sk.selfId || 0),
            fetchLevel: () => Number(sk.level || 1),
            fetchPassive: () => false,
            fetchConsumedMp: () => Math.max(0, Number(sk.mp || 0)),
            fetchBuffTime: () => durMs,
            fetchSemantic: () => sem,
            fetchSkillType: () => st,
            fetchTargetKind: () => sem.target
        };
        if (PartyBuffLoadout.useful(actor, adapter, {})) candidates.push(adapter);
    }
    if (!candidates.length) return null;

    const chosen = PartyBuffLoadout.build([{ actor }], [actor], {}, {
        skills: () => candidates,
        recipients: (_members, provider, skill) => {
            const target = skill.fetchSemantic().target;
            return target === 'self' || target === 'party' || target === 'ally' ? [provider] : [];
        },
        isAura: (skill) => ['party', 'ally', 'self'].includes(skill.fetchSemantic().target),
        effects: () => [],
        activeSummon: () => null,
        useful: (a, skill, _provider, context) => PartyBuffLoadout.useful(a, skill, context)
    }).chosen;
    if (!chosen.length) return null;

    const maxMp = Math.max(0, Number(baseProf.maxMp) || 0);
    let effects = [];
    let mpSpent = 0;
    let castTimeMs = 0;
    let sumDurMs = 0;
    let durCount = 0;
    for (const entry of chosen) {
        const skill = entry.skill;
        const record = skill.coldRecord || {};
        const sem = skill.fetchSemantic();
        const mpCost = skill.fetchConsumedMp();
        if (maxMp > 0 && mpSpent + mpCost > maxMp) continue;
        const skillId = Number(skill.fetchSelfId() || 0);
        const durationMs = Math.max(60000, Number(sem.durationMs ?? record.buffTime) || 1200000);
        const nextEffect = {
            key: PartyBuffLoadout.normalize(sem.effect || `skill_${skillId}`),
            id: skillId,
            name: sem.effect || `Skill ${skillId}`,
            level: Number(skill.fetchLevel() || 1),
            type: 'buff',
            durationMs,
            expiresAt: START_TS + durationMs,
            stackFamily: sem.stackFamily || null,
            stackOrder: sem.stackOrder ?? null,
            stats: { ...(sem.stats || {}) }
        };
        const displaced = EffectStore.displacedBy(effects, nextEffect);
        if (!displaced) continue;
        effects = [...effects.filter((e) => !displaced.includes(e) && e?.key !== nextEffect.key), nextEffect];
        mpSpent += mpCost;
        castTimeMs += ColdCombatProfile.actionDelayMs(baseProf, record, false);
        sumDurMs += durationMs;
        durCount += 1;
    }
    if (!effects.length) return null;
    state.stats.coldCombat = { ...state.stats.coldCombat, effects };
    const prof = ColdCombatProfile.fightProfile(state, START_TS, { store: false });
    const absorbDam = Math.max(0, Number(ColdCombatProfile.hitStatAdd({ profile: prof }, 'absorbDam', START_TS)) || 0);
    const avgDurMs = durCount > 0 ? Math.max(180_000, sumDurMs / durCount) : 1_200_000;
    const recastsPerHour = Math.min(20, 3_600_000 / avgDurMs);
    return {
        prof,
        absorbDam,
        buffMpPerHour: mpSpent * recastsPerHour,
        buffTimeSPerHour: (castTimeMs / 1000) * recastsPerHour
    };
}

function buildBotBundle(role, botLevel, shotMode) {
    const line = resolveLine(role);
    if (!line) return null;
    const {
        Rules, DAMAGE_TYPES, BotRoles, HuntCycle, ColdCombatProfile, ColdRest,
        ColdClassPolicy, SoloSelfHeal,
        ShotStock, Potions, RestPolicy, TargetMatchup, PetTankRule, HitRules
    } = mods();

    const classId = roleClass(line, botLevel);
    if (classId === null) return null;
    const lineSecond = lineClass(line);
    const refCharId = HuntCycle.referenceId(classId, lineSecond);
    const future = BotRoles.kitClassId({ classId, characterId: refCharId });
    const kitKey = future !== null && future !== undefined ? `${classId}>${future}` : `${classId}`;
    const bundleKey = `${kitKey}|${botLevel}|${shotMode}`;
    const existing = botBundles.get(bundleKey);
    if (existing !== undefined) {
        if (!existing.unsupported && existing.matchupEpoch !== BotTargetMatchupNative.getMatchupCatalogState().epoch) {
            botBundles.delete(bundleKey);
        } else {
            botBundles.delete(bundleKey);
            botBundles.set(bundleKey, existing);
            return existing;
        }
    }

    const state = HuntCycle.referenceState(classId, botLevel, { line: lineSecond });
    let plan = null;
    if (shotMode > 0) {
        // Explicit boolean `blessed` avoids recursive ShotStock.decidedKind -> SpotValueTable.best.
        plan = ShotStock.planForState(state, { blessed: shotMode === 2 });
        if (shotMode === 2 && !plan) {
            const unsupported = { unsupported: true };
            storeBotBundle(bundleKey, unsupported);
            return unsupported;
        }
    }

    let shotSupply = null;
    let shotsPerHit = 0;
    if (plan?.selfId && plan.perAction > 0) {
        shotsPerHit = Number(plan.perAction);
        const key = String(plan.selfId);
        state.inventory[key] = { selfId: Number(plan.selfId), amount: 1e9 };
        shotSupply = {
            key,
            timestamp: START_TS,
            perAction: shotsPerHit,
            left: 1e9,
            soulshot: plan.kind === 'soulshot',
            spiritshot: plan.kind !== 'soulshot',
            blessedSpiritshot: plan.kind === 'blessedSpiritshot'
        };
    }

    // Resolve static C4 potion tier without calling Potions.purchasePotionFor()
    // (which quotes StaticMerchantPricing -> PriceAnchor -> SpotValueTable.best).
    const potionSelfId = botLevel <= 19 ? LESSER_HEAL_POTION_ID : HEAL_POTION_ID;
    const potionHeal = botLevel <= 19 ? LESSER_HEAL_POTION_HEAL : HEAL_POTION_HEAL;
    state.inventory[String(potionSelfId)] = { selfId: potionSelfId, amount: 1e9 };

    const baseProf = ColdCombatProfile.profileFor(state, START_TS, { store: false });
    state.vitals = { hp: baseProf.maxHp, maxHp: baseProf.maxHp, mp: baseProf.maxMp, maxMp: baseProf.maxMp };

    // Apply C4 solo self-buffs (Warcryer chants, Paladin/Knight/Archer/Buffer self buffs)
    // once per reference bundle using worker-pure PartyBuffLoadout + EffectStore.
    let prof = baseProf;
    let absorbDam = 0;
    let buffMpPerHour = 0;
    let buffTimeSPerHour = 0;
    const buffed = applySoloSelfBuffs(state, baseProf);
    if (buffed) {
        prof = buffed.prof;
        absorbDam = buffed.absorbDam;
        buffMpPerHour = buffed.buffMpPerHour;
        buffTimeSPerHour = buffed.buffTimeSPerHour;
        state.vitals = { hp: prof.maxHp, maxHp: prof.maxHp, mp: prof.maxMp, maxMp: prof.maxMp };
    }

    // RestPolicy rests solo bots back to 95% HP and drinks potions only at the
    // real C4 survival threshold (Potions.useThreshold: 0.35 / 0.25).
    const potionThresholdRatio = Math.max(0.1, Math.min(0.60, Number(Potions.useThreshold(prof)) || 0.35));
    const mProfiles = TargetMatchup.buildReferenceProfiles(prof, state, START_TS, { shot: shotSupply });

    const seatedRegen = ColdRest.coldRestRegenPerTick(state, { profile: prof, timestamp: START_TS });
    const standingRegen = ColdRest.coldRestRegenPerTick(state, { profile: prof, standing: true, timestamp: START_TS });
    const movingRegen = ColdRest.coldRestRegenPerTick(state, { profile: prof, moving: true, timestamp: START_TS });
    const hpRegenSitPerS = Math.max(0, Number(seatedRegen.hp || 0), Number(standingRegen.hp || 0)) / 3;
    const mpRegenSitPerS = Math.max(0, Number(seatedRegen.mp || 0), Number(standingRegen.mp || 0)) / 3;
    const hpRegenStandPerS = Math.max(0, Number(standingRegen.hp || 0)) / 3;
    const mpRegenStandPerS = Math.max(0, Number(standingRegen.mp || 0)) / 3;
    const hpRegenMovePerS = Math.max(0, Number(movingRegen.hp || 0)) / 3;
    const mpRegenMovePerS = Math.max(0, Number(movingRegen.mp || 0)) / 3;

    const weaponKind = String(prof.equipment?.weaponKind || '');
    const isBow = weaponKind === 'Weapon.Bow';
    const isMage = BotRoles.usesCasterWeaponCombat(prof);
    const sitsForMana = RestPolicy.sitsForMana(prof);
    const weaponVuln = HitRules.weaponVulnStat(weaponKind, '', true);

    // Best between-fight self-heal when net healing HP beats seated HP regen
    // (mirrors SoloSelfHeal.betweenFights while excluding HP-draining skills like
    // Paladin Sacrifice and long-reuse emergency cooldowns like Battle Roar).
    let selfHeal = null;
    if (!isMage) {
        const healActor = ColdClassPolicy.actorFor(prof, {
            hp: 1,
            maxHp: prof.maxHp,
            mp: prof.maxMp,
            maxMp: prof.maxMp,
            cooldowns: {},
            time: START_TS
        }, { fixedProfile: true });
        const picked = SoloSelfHeal.betweenFights(healActor);
        if (picked?.skill) {
            const pickedId = Number(picked.skill.fetchSelfId?.() || 0);
            const rawSkill = (prof.skills || []).find((s) => Number(s.selfId) === pickedId);
            const reuseS = Math.max(0, Number(rawSkill?.reuse) || 0) / 1000;
            const sem = picked.skill.fetchSemantic?.() || {};
            const rawAmount = SoloSelfHeal.healAmount(healActor, picked.skill, sem, true);
            const hpCost = Math.max(0, Number(picked.skill.fetchConsumedHp?.() ?? rawSkill?.hp) || 0);
            const netAmount = rawAmount - hpCost;
            const mp = Math.max(0, Number(picked.skill.fetchConsumedMp?.()) || 0);
            const castMs = ColdCombatProfile.actionDelayMs(prof, {
                hitTime: picked.skill.fetchHitTime?.(),
                spell: picked.skill.fetchSpell?.()
            }, false);
            const castS = Math.max(0.25, castMs / 1000);
            const isHot = sem.skillType === 'hot' || sem.skillType === 'healHot';
            const hotDurationS = isHot ? Math.max(0, Number(sem.durationMs ?? rawSkill?.buffTime) || 0) / 1000 : 0;
            if (netAmount > 0 && reuseS <= 30) {
                selfHeal = { amount: netAmount, mp, castS, reuseS, hotDurationS };
            }
        }
    }

    const atkView = ColdCombatProfile.attackerView(prof, START_TS);
    const defView = ColdCombatProfile.defenderView(prof, START_TS);
    const reflectDam = Math.max(0, Number(ColdCombatProfile.hitStatAdd({ profile: prof }, 'reflectDam', START_TS)) || 0);
    const blowRateMul = Math.max(0, Number(ColdCombatProfile.statMultiplier(prof, 'blowRateMul', START_TS)) || 1);
    const useSoulshot = Boolean(shotSupply?.soulshot);
    const useSpiritshot = Boolean(shotSupply?.spiritshot && !shotSupply?.blessedSpiritshot);
    const useBlessed = Boolean(shotSupply?.blessedSpiritshot);
    const useAnySpirit = useSpiritshot || useBlessed;

    const skills = [];
    // Solo archers and melee healers that sit for MP farm with weapon hits
    // (matching BotTargetMatchup.soloChannels), keeping offensive casts for
    // casters and non-mana-sitting fighters.
    if (isMage || !sitsForMana) {
        for (const sk of prof.skills || []) {
            if (sk.passive) continue;
            const sem = sk.semantic || Rules.resolveCached(sk);
            if (!sem || !DAMAGE_TYPES.has(sem.skillType) || sem.target !== 'enemy' || sem.notUsedInC4) continue;
            if (sem.requires?.weaponsAllowed && !(sem.requires.weaponsAllowed & prof.weaponMask)) continue;
            // Charge-gated skills (Sonic/Force) require prior charge-up casts and cannot fire at t=0.
            if (Number(sem.requires?.charges) > 0) continue;
            const magic = sk.spell === true;
            if (isMage && !magic) continue;
            const power = Math.max(0, HitRules.skillPower(sem, Number(sk.power ?? sem.power ?? 0), 1, 1));
            if (!(power > 0)) continue;
            const blow = !magic && sem.skillType === Rules.BLOW;
            const vStat = magic
                ? HitRules.elementVulnStat(sem.trait)
                : HitRules.weaponVulnStat(weaponKind, sem.trait, true);
            const skillCritRate = magic
                ? (prof.mCritRate || 0)
                : HitRules.physicalSkillCritRate(sem, prof.str);
            const blowLandChance = blow
                ? HitRules.blowLandChance(sem, { dex: prof.dex, front: true, rateMul: blowRateMul }) / 100
                : 1;
            const magicLevel = Number.isFinite(Number(sem.magicLevel)) ? Number(sem.magicLevel) : botLevel;
            const levelDepend = Number.isFinite(Number(sem.levelDepend)) ? Number(sem.levelDepend) : 0;
            const castMs = ColdCombatProfile.actionDelayMs(prof, sk, useAnySpirit);
            // In C4 (BackgroundResolver.js), skill reuse starts when the cast begins,
            // while spot_eval adds step_dt + reuse_s; pass the remaining post-cast reuse.
            const reuseMs = Math.max(0, Number(sk.reuse || 0) - castMs);
            skills.push({
                magic,
                blow,
                area: Boolean(Rules.hitsArea(sem)),
                undeadOnly: Boolean(sem.undeadOnly),
                rollsMagicLevel: magic && HitRules.rollsMagicLevel(sem, true),
                vulnIdx: VULN_INDEX[vStat] || 0,
                power,
                mpCost: Number(sk.mp || 0),
                castMs,
                reuseMs,
                skillCritRate,
                blowLandChance,
                magicLevel,
                levelDepend,
                drainRatio: sem.skillType === Rules.DRAIN ? Number(sem.absorbPart || sem.drainRatio || 0.2) : 0,
                shotsPerCast: (magic ? useAnySpirit : useSoulshot) ? shotsPerHit : 0
            });
            if (skills.length >= 32) break;
        }
    }

    let petBuf = EMPTY_F64;
    let petPhysNumPerS = 0;
    if (mProfiles.length > 1) {
        const servitor = mProfiles[1];
        const petAtk = typeof ColdCombatProfile.attackerView === 'function'
            ? ColdCombatProfile.attackerView(servitor, START_TS)
            : {
                pAtk: servitor.pAtk, pAtkRnd: 10, mAtk: servitor.mAtk, critRate: servitor.critical,
                critDamageMul: 1, critDamageAdd: 0, mCritRate: servitor.mCritRate || 0,
                pDef: servitor.pDef, mDef: servitor.mDef, shieldPDef: 0, shieldRate: 0, dex: servitor.dex || 30
            };
        const petDef = typeof ColdCombatProfile.defenderView === 'function'
            ? ColdCombatProfile.defenderView(servitor, START_TS)
            : petAtk;
        const sustain = servitor.petSustain || null;
        const petSwingMs = ColdCombatProfile.summonAttackMs(servitor);
        const sCrit = Math.min(1, Math.max(0, (Number(petAtk.critRate) || 0) / 1000));
        const sCritMul = Math.max(1, Number(petAtk.critDamageMul) || 1);
        const sCritAdd = Math.max(0, Number(petAtk.critDamageAdd) || 0);
        const sPAtk = Math.max(0, Number(petAtk.pAtk) || 0);
        const sSwingS = Math.max(0.1, petSwingMs / 1000);
        petPhysNumPerS = (70 * ((1 - sCrit) * sPAtk + sCrit * (2 * sCritMul * sPAtk + sCritAdd))) / sSwingS;
        petBuf = SpotEvalNative.packPetSpec({
            attacker: petAtk,
            defender: petDef,
            maxHp: servitor.maxHp,
            accuracy: servitor.accur,
            evasion: servitor.evasion,
            swingMs: petSwingMs,
            healAmount: sustain ? sustain.amount : 0,
            healMp: sustain ? sustain.mp : 0,
            healCastMs: sustain ? sustain.castMs : 1500,
            healReuseMs: sustain ? sustain.reuseMs : 3000,
            tanksPull: PetTankRule.binds(prof)
        });
    }

    const normalSwingMs = ColdCombatProfile.normalAttackMs(prof, START_TS);
    const reach = Number(ColdCombatProfile.attackReach(prof)) || 40;
    const botBuf = SpotEvalNative.packBotSpec({
        attacker: atkView,
        defender: defView,
        level: botLevel,
        maxHp: prof.maxHp,
        maxMp: Number(prof.maxMp) || 0,
        accuracy: prof.accur,
        evasion: prof.evasion,
        normalSwingMs,
        normalMpPerSwing: isBow ? Number(prof.equipment?.bowMp || 0) : 0,
        hpRegenStandPerS,
        mpRegenStandPerS,
        hpRegenSitPerS,
        mpRegenSitPerS,
        sitsForMana,
        isBow,
        isMage,
        shotMode,
        useSoulshot,
        useSpiritshot,
        useBlessed,
        shotsPerHit,
        weaponVulnIdx: VULN_INDEX[weaponVuln] || 0,
        reflectDam,
        reach,
        absorbDam: (!isMage && !isBow) ? absorbDam : 0,
        undeadDamageMul: 1,
        potionHeal,
        potionThresholdRatio,
        potionCooldownS: POTION_COOLDOWN_S,
        buffMpPerHour,
        buffTimeSPerHour
    });

    const buffOverheadS = buffTimeSPerHour + (sitsForMana && mpRegenSitPerS > 0 ? buffMpPerHour / mpRegenSitPerS : 0);
    const uptimeShare = Math.min(1, Math.max(0.2, (3600 - buffOverheadS) / 3600));

    let minActionS = Math.max(0.1, normalSwingMs / 1000);
    // Exact expected-DPS upper-bound numerators mirroring eval_fight's damage
    // formulas (no phantom over-multipliers) for tight, provably sound pruning.
    const shotPhysMul = useSoulshot ? 2 : 1;
    const shotMagMul = useBlessed ? 4 : useSpiritshot ? 2 : 1;
    const critMulBound = Math.max(1, Number(atkView.critDamageMul) || 1);
    const critAddBound = Math.max(0, Number(atkView.critDamageAdd) || 0);
    const critRate = Math.min(1, Math.max(0, (Number(atkView.critRate) || 0) / 1000));
    const pAtkVal = Math.max(0, Number(atkView.pAtk) || 0);
    const mAtkVal = Math.max(0, Number(atkView.mAtk) || 0);
    const pAtkRndVal = Math.max(0, Number(atkView.pAtkRnd) || 0);
    const mCritRate = Math.min(1, Math.max(0, (Number(atkView.mCritRate) || 0) / 1000));
    const meleeSwingS = Math.max(0.1, normalSwingMs / 1000);
    const meleeHitNum = 70 * (
        (1 - critRate) * (pAtkVal * shotPhysMul)
        + critRate * (2 * critMulBound * pAtkVal * shotPhysMul + critAddBound)
    );
    let stPhysNumPerS = meleeHitNum / meleeSwingS;
    let stBlowFlatPerS = 0;
    let aoePhysNumPerS = 0;
    let aoeBlowFlatPerS = 0;
    let stMagNumPerS = 0;
    let aoeMagNumPerS = 0;
    for (let i = 0; i < skills.length; i++) {
        const sk = skills[i];
        const cs = Math.max(0.1, (Number(sk.castMs) || 1000) / 1000);
        if (cs < minActionS) minActionS = cs;
        if (sk.magic) {
            const magNum = ((1 + 3 * mCritRate) * 91 * Math.sqrt(mAtkVal * shotMagMul) * sk.power) / cs;
            if (sk.area) {
                if (magNum > aoeMagNumPerS) aoeMagNumPerS = magNum;
            } else if (magNum > stMagNumPerS) {
                stMagNumPerS = magNum;
            }
        } else {
            const sCrit = Math.min(1, Math.max(0, (Number(sk.skillCritRate) || 0) / 1000));
            if (sk.blow) {
                const land = Math.min(1, Math.max(0, Number(sk.blowLandChance) || 0));
                const num = (70 * (critMulBound * (pAtkVal * shotPhysMul + sk.power) + critAddBound * 6.5) * (1 + sCrit) * land) / cs;
                const flat = (pAtkRndVal * 0.5 * (1 + sCrit) * land) / cs;
                if (sk.area) {
                    if (num > aoePhysNumPerS) aoePhysNumPerS = num;
                    if (flat > aoeBlowFlatPerS) aoeBlowFlatPerS = flat;
                } else {
                    if (num > stPhysNumPerS) stPhysNumPerS = num;
                    if (flat > stBlowFlatPerS) stBlowFlatPerS = flat;
                }
            } else {
                const num = (70 * (pAtkVal * shotPhysMul + sk.power) * (1 + sCrit)) / cs;
                if (sk.area) {
                    if (num > aoePhysNumPerS) aoePhysNumPerS = num;
                } else if (num > stPhysNumPerS) {
                    stPhysNumPerS = num;
                }
            }
        }
    }
    const hasAoe = aoePhysNumPerS > 0 || aoeMagNumPerS > 0 || aoeBlowFlatPerS > 0;

    const matchupState = BotTargetMatchupNative.getMatchupCatalogState();
    const compiledSet = matchupState.compileProfiles(mProfiles);
    if (!compiledSet) {
        const unsupported = { unsupported: true };
        storeBotBundle(bundleKey, unsupported);
        return unsupported;
    }
    const runSpd = Number(prof.runSpd) || 125;
    const kitId = bundleIdFor(bundleKey);
    const skillsBuf = SpotEvalNative.packSkills(skills);
    const extraBuf = new Float64Array([
        uptimeShare,
        runSpd,
        hpRegenMovePerS,
        mpRegenMovePerS,
        selfHeal ? selfHeal.amount : 0,
        selfHeal ? selfHeal.mp : 0,
        selfHeal ? selfHeal.castS : 0,
        selfHeal ? selfHeal.reuseS : 0,
        selfHeal ? selfHeal.hotDurationS : 0
    ]);
    getEngine().registerBotKit(kitId, botBuf, skillsBuf, petBuf, extraBuf);

    // Compact JS handle: botBuf/skillsBuf/petBuf/extraBuf are already copied into
    // Rust NativeSpotEvalEngine and intentionally not retained in V8 heap.
    const bundle = {
        unsupported: false,
        bundleKey,
        line,
        classId,
        kitKey,
        kitId,
        level: botLevel,
        shotMode,
        uptimeShare,
        minActionS,
        stPhysNumPerS,
        stBlowFlatPerS,
        aoePhysNumPerS,
        aoeBlowFlatPerS,
        stMagNumPerS,
        aoeMagNumPerS,
        petPhysNumPerS,
        hasAoe,
        compiledSet,
        matchupEpoch: matchupState.epoch,
        runSpd,
        reach
    };
    storeBotBundle(bundleKey, bundle);
    return bundle;
}

function storeBotBundle(key, bundle) {
    if (botBundles.size >= MAX_BOT_BUNDLES) {
        const oldest = botBundles.keys().next().value;
        if (oldest !== undefined) botBundles.delete(oldest);
    }
    botBundles.set(key, bundle);
}

function isSpotSoloExcluded(spotRec, liveSpot) {
    if (spotRec.soloExcluded) return true;
    if (liveSpot?.raidBoss === true) return true;
    if (Array.isArray(liveSpot?.tags)
        && (liveSpot.tags.includes('catacomb') || liveSpot.tags.includes('party_required'))) {
        return true;
    }
    return false;
}

function packEntries(entries) {
    const { Pull } = mods();
    const n = entries.length;
    const selfIds = new Uint32Array(n);
    const counts = new Float64Array(n);
    const productions = new Float64Array(n);
    const pullStarts = new Uint32Array(n);
    const pullLens = new Uint32Array(n);
    const pullLists = new Array(n);
    let totalPulls = 0;
    for (let i = 0; i < n; i++) {
        const e = entries[i];
        const sid = Number(e?.selfId);
        selfIds[i] = Number.isInteger(sid) && sid >= 0 && sid < UNKNOWN_NPC_SENTINEL
            ? sid
            : UNKNOWN_NPC_SENTINEL;
        counts[i] = Math.max(1, Number(e?.count) || 1);
        productions[i] = Number.isFinite(e?.production) ? e.production : NaN;
        const pulls = Pull.pullsOf(e);
        pullLists[i] = pulls;
        pullStarts[i] = totalPulls;
        pullLens[i] = pulls.length;
        totalPulls += pulls.length;
    }
    const pullSizes = new Uint32Array(totalPulls);
    const pullParts = new Float64Array(totalPulls);
    let off = 0;
    for (let i = 0; i < n; i++) {
        const pulls = pullLists[i];
        for (let p = 0; p < pulls.length; p++) {
            pullSizes[off] = Math.max(1, Math.min(32, Math.round(Number(pulls[p][0]) || 1)));
            pullParts[off] = Number(pulls[p][1]);
            off++;
        }
    }
    return { selfIds, counts, productions, pullStarts, pullLens, pullSizes, pullParts };
}

function packedEntriesFor(spotRec, liveSpot) {
    if (liveSpot && Array.isArray(liveSpot.npcEntries) && liveSpot.npcEntries.length) {
        const meta = liveMetaFor(liveSpot);
        if (!meta.packedEntries) meta.packedEntries = packEntries(liveSpot.npcEntries);
        return meta.packedEntries;
    }
    if (!spotRec.packedEntries) spotRec.packedEntries = packEntries(spotRec.npcEntries);
    return spotRec.packedEntries;
}

function ensurePackedMobsRegistered(packed, matchupState, engine) {
    if (packed.registeredEpoch === matchupState.epoch && packed.registeredEngineEpoch === engineEpoch) {
        return;
    }
    const selfIds = packed.selfIds;
    for (let i = 0; i < selfIds.length; i++) {
        const sid = selfIds[i];
        if (sid === UNKNOWN_NPC_SENTINEL) continue;
        matchupState.ensureNpc(sid);
        const held = mobSpecs.get(sid);
        if (held === undefined || (held !== null && !engine.hasMob(sid))) {
            mobSpecs.delete(sid);
            getMobSpec(sid);
        }
    }
    packed.registeredEpoch = matchupState.epoch;
    packed.registeredEngineEpoch = engineEpoch;
}

function ensureKitInEngine(bundle, engine) {
    if (engine.hasBotKit(bundle.kitId)) return bundle;
    botBundles.delete(bundle.bundleKey);
    return buildBotBundle(bundle.line, bundle.level, bundle.shotMode);
}

function computeSpotCombatUncached(spotRec, liveSpot, bundle, botLevel, shotMode) {
    const packed = packedEntriesFor(spotRec, liveSpot);
    if (!packed.selfIds.length) return null;

    const matchupState = BotTargetMatchupNative.getMatchupCatalogState();
    const engine = getEngine();
    bundle = ensureKitInEngine(bundle, engine);
    if (!bundle || bundle.unsupported) return null;
    ensurePackedMobsRegistered(packed, matchupState, engine);

    const density = Number(liveSpot?.density) || spotRec.density || 1;
    const spawnArea = Number(liveSpot?.spawnArea) || spotRec.spawnArea || (SPOT_CELL_SIZE * SPOT_CELL_SIZE);

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const outF64 = useLocal ? new Float64Array(15) : combatOutF64;
        let mixBuf = useLocal ? new Float64Array(Math.max(16, packed.selfIds.length * 2)) : combatMixOutF64;
        let pairCount = engine.evalSpotCombat(
            matchupState.cat, bundle.compiledSet,
            bundle.kitId, botLevel, shotMode,
            density, spawnArea,
            packed.selfIds, packed.counts, packed.productions,
            packed.pullStarts, packed.pullLens, packed.pullSizes, packed.pullParts,
            outF64, mixBuf
        );
        if (pairCount < 0) {
            const needed = Math.max(mixBuf.length * 2, Math.ceil(outF64[0]) || 16);
            mixBuf = new Float64Array(needed);
            if (!useLocal) combatMixOutF64 = mixBuf;
            pairCount = engine.evalSpotCombat(
                matchupState.cat, bundle.compiledSet,
                bundle.kitId, botLevel, shotMode,
                density, spawnArea,
                packed.selfIds, packed.counts, packed.productions,
                packed.pullStarts, packed.pullLens, packed.pullSizes, packed.pullParts,
                outF64, mixBuf
            );
        }
        if (pairCount <= 0) return null;

        const mixLen = pairCount * 2;
        const killMix = new Float64Array(mixLen);
        let mixSig = '';
        for (let i = 0; i < mixLen; i += 2) {
            const sid = mixBuf[i];
            const share = mixBuf[i + 1];
            killMix[i] = sid;
            killMix[i + 1] = share;
            mixSig += (i ? ',' : '') + sid + ':' + Math.round(share * 1e4);
        }

        return {
            spotId: spotRec.id,
            kills: outF64[0],
            expPerKill: outF64[1],
            spPerKill: outF64[2],
            deathsPerKill: outF64[3],
            shotsPerKill: outF64[4],
            potionsPerKill: outF64[5],
            fight: outF64[6],
            rest: outF64[7],
            takenPerKill: outF64[8],
            spellTakenPerKill: outF64[9],
            hpLostPerKill: outF64[10],
            mpLostPerKill: outF64[11],
            cap: outF64[12],
            busyShare: outF64[13],
            production: Number.isFinite(outF64[14]) ? outF64[14] : null,
            killMix,
            mixSig,
            dropStreamsRateKey: '',
            dropStreamsBuf: null
        };
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function buildCombinedDropStreams(killMix, dropRate, spoilRate, dbFactor) {
    // Merge all stackable drop and spoil streams per itemId (deduplicating items
    // that are both dropped and spoiled on the same spot) and cap each C4 drop
    // group's overall roll probability at 100% before multiplying by item share.
    const stackableByItem = new Map();
    const nonStackable = [];
    for (let i = 0; i + 1 < killMix.length; i += 2) {
        const selfId = killMix[i];
        const share = killMix[i + 1];
        if (!(share > 0)) continue;
        const streams = getNpcDropStreams(selfId);
        for (let j = 0; j < streams.length; j++) {
            const s = streams[j];
            const rate = s.isSpoil ? spoilRate : dropRate;
            if (!(rate > 0)) continue;
            const cappedGroup = Math.min(1, s.groupChance * rate * dbFactor);
            const effChance = cappedGroup * s.itemShare * share;
            if (!(effChance > 0)) continue;
            if (s.stackable) {
                const prev = stackableByItem.get(s.itemId) || 0;
                const combinedP = 1 - (1 - prev) * (1 - Math.min(1, effChance));
                stackableByItem.set(s.itemId, combinedP);
            } else if (nonStackable.length < MAX_SPOT_DROP_STREAMS) {
                nonStackable.push({
                    chancePerKill: effChance,
                    stackable: false,
                    isSpoil: false
                });
            }
        }
    }
    const combined = [];
    for (const p of stackableByItem.values()) {
        if (combined.length >= MAX_SPOT_DROP_STREAMS) break;
        combined.push({ chancePerKill: p, stackable: true, isSpoil: false });
    }
    for (let i = 0; i < nonStackable.length && combined.length < MAX_SPOT_DROP_STREAMS; i++) {
        combined.push(nonStackable[i]);
    }
    return SpotEvalNative.packDropStreams(combined);
}

function kitKeyFor(role, level) {
    const line = resolveLine(role);
    if (!line) return null;
    const botLevel = normalizeLevel(level);
    if (botLevel === null) return null;
    const ck = `${line}|${botLevel}`;
    let cached = kitKeyCache.get(ck);
    if (cached !== undefined) return cached;
    const { BotRoles, HuntCycle } = mods();
    const classId = roleClass(line, botLevel);
    if (classId === null) {
        kitKeyCache.set(ck, null);
        return null;
    }
    const refCharId = HuntCycle.referenceId(classId, lineClass(line));
    const future = BotRoles.kitClassId({ classId, characterId: refCharId });
    cached = future !== null && future !== undefined ? `${classId}>${future}` : `${classId}`;
    kitKeyCache.set(ck, cached);
    return cached;
}

function computeUpperStats(entries) {
    const { Pull } = mods();
    let maxExp = 0;
    let maxLvl = 1;
    let minHp = Infinity;
    let minPDef = Infinity;
    let minMDef = Infinity;
    let maxPull = 1;
    let maxVuln = 1;
    let hasAllProduction = entries.length > 0;
    let sumProduction = 0;
    let totalEntryCount = 0;
    let maxAdmittedCount = 0;
    for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        const count = Number.isFinite(entry?.count) && entry.count > 1 ? entry.count : 1;
        totalEntryCount += count;
        const pulls = Pull.pullsOf(entry);
        let pullPartSum = 0;
        let entryMaxPull = 1;
        for (let p = 0; p < pulls.length; p++) {
            const sz = Math.max(1, Math.min(32, Math.round(Number(pulls[p][0]) || 1)));
            if (sz > entryMaxPull) entryMaxPull = sz;
            const part = Number(pulls[p][1]);
            if (Number.isFinite(part) && part > 0) pullPartSum += part;
        }
        // Match Rust spot_eval.rs: rounded pull shares can sum slightly above 1.0 (e.g. 1.003).
        const maxShare = Math.max(1, pullPartSum);
        maxAdmittedCount += count * maxShare;
        if (Number.isFinite(entry?.production) && entry.production > 0) {
            sumProduction += entry.production * maxShare;
        } else {
            hasAllProduction = false;
        }
        const mobRec = getMobSpec(entry.selfId);
        if (!mobRec) continue;
        if (entryMaxPull > maxPull) maxPull = entryMaxPull;
        if (mobRec.exp > maxExp) maxExp = mobRec.exp;
        if (mobRec.level > maxLvl) maxLvl = mobRec.level;
        if (mobRec.maxHp < minHp) minHp = mobRec.maxHp;
        if (mobRec.pDef < minPDef) minPDef = mobRec.pDef;
        if (mobRec.mDef < minMDef) minMDef = mobRec.mDef;
        if (mobRec.maxVuln > maxVuln) maxVuln = mobRec.maxVuln;
    }
    const maxDensityMul = totalEntryCount > 0 ? Math.max(1, maxAdmittedCount / totalEntryCount) : 1;
    return {
        maxMobExp: maxExp,
        maxMobLevel: maxLvl,
        minMobHp: Number.isFinite(minHp) && minHp > 0 ? minHp : 1,
        minMobPDef: Number.isFinite(minPDef) && minPDef > 0 ? minPDef : 1,
        minMobMDef: Number.isFinite(minMDef) && minMDef > 0 ? minMDef : 1,
        maxPull,
        maxMobVuln: maxVuln,
        hasAllProduction,
        sumProduction,
        maxDensityMul
    };
}

function liveMetaFor(liveSpot) {
    const entries = Array.isArray(liveSpot.npcEntries) ? liveSpot.npcEntries : null;
    const len = entries ? entries.length : 0;
    let meta = liveSpotMeta.get(liveSpot);
    if (!meta || meta.entriesRef !== entries || meta.entriesLen !== len) {
        meta = {
            id: nextLiveSpotId++,
            entriesRef: entries,
            entriesLen: len,
            upper: null,
            upperEpoch: -1,
            packedEntries: null
        };
        liveSpotMeta.set(liveSpot, meta);
    }
    return meta;
}

function upperStatsFor(spotRec, liveSpot) {
    if (liveSpot && Array.isArray(liveSpot.npcEntries) && liveSpot.npcEntries.length) {
        const meta = liveMetaFor(liveSpot);
        if (!meta.upper || meta.upperEpoch !== engineEpoch) {
            meta.upper = computeUpperStats(liveSpot.npcEntries);
            meta.upperEpoch = engineEpoch;
        }
        return meta.upper;
    }
    if (!spotRec.upperStats || spotRec.upperStatsEpoch !== engineEpoch) {
        spotRec.upperStats = computeUpperStats(spotRec.npcEntries);
        spotRec.upperStatsEpoch = engineEpoch;
    }
    return spotRec.upperStats;
}

function expUpperBoundFromBundle(spotRec, liveSpot, bundle, botLevel, expRate, room = 0) {
    if (!spotRec || isSpotSoloExcluded(spotRec, liveSpot)) return 0;
    const upper = upperStatsFor(spotRec, liveSpot);
    if (!(upper.maxMobExp > 0)) return 0;
    const { MobExperience } = mods();
    const maxGapFac = MobExperience.gapFactor(botLevel - upper.maxMobLevel);
    if (!(maxGapFac > 0)) return 0;
    const density = Number(liveSpot?.density) || spotRec.density || 1;
    const spawnArea = Number(liveSpot?.spawnArea) || spotRec.spawnArea || (SPOT_CELL_SIZE * SPOT_CELL_SIZE);
    const walkMs = soloWalkMs(density * upper.maxDensityMul, bundle.runSpd, spawnArea, bundle.reach);
    const walkPerKillS = (walkMs / 1000) / upper.maxPull;

    const petDps = bundle.petPhysNumPerS / upper.minMobPDef;
    const stDps = (
        Math.max(
            bundle.stPhysNumPerS / upper.minMobPDef + bundle.stBlowFlatPerS,
            bundle.stMagNumPerS / upper.minMobMDef
        ) + petDps
    ) * upper.maxMobVuln;
    const aoeDps = bundle.hasAoe
        ? (
            Math.max(
                bundle.aoePhysNumPerS / upper.minMobPDef + bundle.aoeBlowFlatPerS,
                bundle.aoeMagNumPerS / upper.minMobMDef
            ) * upper.maxPull + petDps
        ) * upper.maxMobVuln
        : 0;
    const maxDps = Math.max(stDps, aoeDps) * 1.02;
    const minKillS = Math.max(bundle.minActionS / upper.maxPull, upper.minMobHp / Math.max(1, maxDps)) + walkPerKillS;
    let maxKills = (3600 / Math.max(0.1, minKillS)) * bundle.uptimeShare;
    if (upper.hasAllProduction && upper.sumProduction > 0) {
        const prodCap = room > 1 ? upper.sumProduction / room : upper.sumProduction;
        if (prodCap < maxKills) maxKills = prodCap;
    }
    // Small IEEE-754 rounding cushion so strict `< bestHeld` pruning never drops
    // production-capped or one-shot spots due to floating-point re-association.
    return maxKills * upper.maxMobExp * maxGapFac * expRate * (1 + 1e-9);
}

function expUpperBound(spotRec, liveSpot, role, level, shots, expRate, room = 0) {
    if (!spotRec || isSpotSoloExcluded(spotRec, liveSpot)) return 0;
    const line = resolveLine(role);
    if (!line) return 0;
    const botLevel = normalizeLevel(level);
    if (botLevel === null) return 0;
    const shotMode = shots === 2 ? 2 : shots ? 1 : 0;
    const bundle = buildBotBundle(line, botLevel, shotMode);
    if (!bundle || bundle.unsupported) return 0;
    return expUpperBoundFromBundle(spotRec, liveSpot, bundle, botLevel, expRate, room);
}

function prepareBestScan(role, level, shots, catalogVersion) {
    syncDataCache();
    const line = resolveLine(role);
    if (!line) return null;
    const botLevel = normalizeLevel(level);
    if (botLevel === null) return null;
    const shotMode = shots === 2 ? 2 : shots ? 1 : 0;
    let bundle = buildBotBundle(line, botLevel, shotMode);
    if (!bundle || bundle.unsupported) return null;
    const matchupState = BotTargetMatchupNative.getMatchupCatalogState();
    const engine = getEngine();
    bundle = ensureKitInEngine(bundle, engine);
    if (!bundle || bundle.unsupported) return null;
    if (combatCacheCatVer !== catalogVersion) {
        combatCache.clear();
        combatCacheCatVer = catalogVersion;
    }
    return { line, botLevel, shotMode, bundle, matchupState, engine, catalogVersion };
}

// Fast scalar-only spot exp evaluation for SpotValueTable.best() scans:
// reuses hoisted bundle/matchupState/engine and skips killMix/mixSig/cache churn
// on losing spots. Returns false if spot is unhuntable, else writes [kills, expPerKill, production] into out3.
function evalSpotExpFast(scan, spotRec, liveSpot, out3) {
    if (!spotRec || isSpotSoloExcluded(spotRec, liveSpot)) return false;
    const packed = packedEntriesFor(spotRec, liveSpot);
    if (!packed.selfIds.length) return false;
    const { bundle, matchupState, engine, botLevel, shotMode } = scan;
    ensurePackedMobsRegistered(packed, matchupState, engine);

    const density = Number(liveSpot?.density) || spotRec.density || 1;
    const spawnArea = Number(liveSpot?.spawnArea) || spotRec.spawnArea || (SPOT_CELL_SIZE * SPOT_CELL_SIZE);
    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const outF64 = useLocal ? new Float64Array(15) : combatOutF64;
        let mixBuf = useLocal ? new Float64Array(Math.max(16, packed.selfIds.length * 2)) : combatMixOutF64;
        let pairCount = engine.evalSpotCombat(
            matchupState.cat, bundle.compiledSet,
            bundle.kitId, botLevel, shotMode,
            density, spawnArea,
            packed.selfIds, packed.counts, packed.productions,
            packed.pullStarts, packed.pullLens, packed.pullSizes, packed.pullParts,
            outF64, mixBuf
        );
        if (pairCount < 0) {
            const needed = Math.max(mixBuf.length * 2, Math.ceil(outF64[0]) || 16);
            mixBuf = new Float64Array(needed);
            if (!useLocal) combatMixOutF64 = mixBuf;
            pairCount = engine.evalSpotCombat(
                matchupState.cat, bundle.compiledSet,
                bundle.kitId, botLevel, shotMode,
                density, spawnArea,
                packed.selfIds, packed.counts, packed.productions,
                packed.pullStarts, packed.pullLens, packed.pullSizes, packed.pullParts,
                outF64, mixBuf
            );
        }
        if (pairCount <= 0) return false;
        out3[0] = outF64[0]; // kills
        out3[1] = outF64[1]; // expPerKill
        out3[2] = Number.isFinite(outF64[14]) ? outF64[14] : 0; // production
        return true;
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function combatForSpot(spotRec, liveSpot, role, level, shots, catalogVersion) {
    syncDataCache();
    const line = resolveLine(role);
    if (!line || !spotRec) return null;
    const botLevel = normalizeLevel(level);
    if (botLevel === null) return null;
    const shotMode = shots === 2 ? 2 : shots ? 1 : 0;
    const { ProgressionRates } = mods();
    const gap = botLevel - spotRec.avgLevel;
    if (isSpotSoloExcluded(spotRec, liveSpot) || gap > ProgressionRates.DEEP_BLUE_LEVEL_GAP || gap < MIN_EVAL_GAP) {
        return null;
    }
    const bundle = buildBotBundle(line, botLevel, shotMode);
    if (!bundle || bundle.unsupported) return null;
    if (combatCacheCatVer !== catalogVersion) {
        combatCache.clear();
        combatCacheCatVer = catalogVersion;
    }
    const liveId = liveSpot ? liveMetaFor(liveSpot).id : 0;
    const cKey = `${liveId}|${spotRec.index}|${bundle.kitId}`;
    if (combatCache.has(cKey)) {
        const hit = combatCache.get(cKey);
        combatCache.delete(cKey);
        combatCache.set(cKey, hit);
        return hit;
    }

    const computed = computeSpotCombatUncached(spotRec, liveSpot, bundle, botLevel, shotMode);
    if (combatCache.size >= MAX_COMBAT_CACHE) {
        const oldest = combatCache.keys().next().value;
        if (oldest !== undefined) combatCache.delete(oldest);
    }
    combatCache.set(cKey, computed);
    return computed;
}

function rewardsForCombat(combat, spotRec, liveSpot, botLevel, rates, spoilSkillLevel) {
    const { Rewards } = mods();
    const baseSpot = liveSpot || spotRec;
    if (!baseSpot) return null;
    const rev = Rewards.revision(rates);
    if (rev !== rewardCacheRev) {
        rewardCache.clear();
        rewardCacheRev = rev;
    }
    const liveId = liveSpot ? liveMetaFor(liveSpot).id : 0;
    const cacheKey = `${liveId}|${spotRec.index}|${combat.mixSig}|${botLevel}|${spoilSkillLevel}`;
    if (rewardCache.has(cacheKey)) {
        const hit = rewardCache.get(cacheKey);
        rewardCache.delete(cacheKey);
        rewardCache.set(cacheKey, hit);
        return hit;
    }
    const killSpot = Rewards.mixSpot(baseSpot, combat.killMix);
    const res = killSpot ? Rewards.value(killSpot, botLevel, { spoilSkillLevel }) : null;
    if (rewardCache.size >= MAX_REWARD_CACHE) {
        const oldest = rewardCache.keys().next().value;
        if (oldest !== undefined) rewardCache.delete(oldest);
    }
    rewardCache.set(cacheKey, res);
    return res;
}

function incomeFromCombat(combat, spotRec, liveSpot, botLevel, rates, spoilSkillLevel, overrides) {
    if (!combat) return null;
    const rewards = rewardsForCombat(combat, spotRec, liveSpot, botLevel, rates, spoilSkillLevel);
    const kills = combat.kills;
    const potionsPerKill = overrides && Number.isFinite(overrides.potionsPerKill)
        ? overrides.potionsPerKill
        : combat.potionsPerKill;
    return {
        kills,
        money: kills * ((rewards?.adena || 0) + (rewards?.drop || 0) + (rewards?.spoil || 0)),
        shots: kills * combat.shotsPerKill,
        potions: kills * potionsPerKill
    };
}

function valueFromCombat(combat, spotRec, liveSpot, botLevel, rates, spoilSkillLevel, overrides) {
    if (!combat) return null;
    const { ProgressionRates } = mods();
    const rewards = rewardsForCombat(combat, spotRec, liveSpot, botLevel, rates, spoilSkillLevel);
    const kills = combat.kills;

    let stacks = 0;
    if (rewards) {
        const dbRule = ProgressionRates.deepBlueRule({ npcLevel: spotRec.avgLevel, killerLevel: botLevel });
        const dbFactor = dbRule?.active ? Math.max(0, 1 - (Number(dbRule.penaltyPercent) || 0) / 100) : 1;
        const spoilRate = spoilSkillLevel > 0 ? rates.spoil : 0;
        const rateKey = `${rates.drop}|${spoilRate}|${dbFactor}`;
        if (combat.dropStreamsBuf === null || combat.dropStreamsRateKey !== rateKey) {
            combat.dropStreamsBuf = buildCombinedDropStreams(combat.killMix, rates.drop, spoilRate, dbFactor);
            combat.dropStreamsRateKey = rateKey;
        }
        if (combat.dropStreamsBuf.length > 0) {
            stacks = getEngine().expectedStacksPerHour(
                kills, combat.dropStreamsBuf, 1, 1, 1, STACK_HORIZON_HOURS
            ) / STACK_HORIZON_HOURS;
        }
    }

    const potionsPerKill = overrides && Number.isFinite(overrides.potionsPerKill)
        ? overrides.potionsPerKill
        : combat.potionsPerKill;

    return {
        kills,
        deaths: kills * combat.deathsPerKill,
        exp: kills * combat.expPerKill * rates.exp,
        sp: kills * combat.spPerKill * rates.sp,
        adena: kills * (rewards?.adena || 0),
        dropLoot: kills * (rewards?.drop || 0),
        spoilLoot: kills * (rewards?.spoil || 0),
        loot: kills * ((rewards?.drop || 0) + (rewards?.spoil || 0)),
        rewardSource: rewards ? 'npc_rewards' : 'unavailable',
        shots: kills * combat.shotsPerKill,
        potions: kills * potionsPerKill,
        stacks,
        load: kills * (rewards?.load || 0),
        busyShare: combat.busyShare,
        production: combat.production
    };
}

function cycleFromCombat(combat, val, spotRec) {
    if (!combat || !val) return null;
    ensureSpotMobStats(spotRec);
    const kph = val.kills;
    return {
        spotId: spotRec.id,
        kph,
        cap: combat.cap,
        pull: 1,
        fight: combat.fight,
        rest: combat.rest,
        taken: combat.takenPerKill,
        spellTaken: combat.spellTakenPerKill,
        hpLost: combat.hpLostPerKill,
        mpLost: combat.mpLostPerKill,
        deaths: kph > 0 ? val.deaths / kph : 0,
        money: kph > 0 ? (val.adena + val.loot) / kph : 0,
        shots: kph > 0 ? val.shots / kph : 0,
        potions: kph > 0 ? val.potions / kph : 0,
        mobAccur: spotRec.mobAccur || 0,
        mobEvasion: spotRec.mobEvasion || 0
    };
}

function referenceLevel(spotRec, liveSpot, role, shots, catalogVersion, evalLevel = null) {
    syncDataCache();
    const line = resolveLine(role);
    if (!line || !spotRec || isSpotSoloExcluded(spotRec, liveSpot)) return null;
    const shotMode = shots === 2 ? 2 : shots ? 1 : 0;
    if (evalLevel !== null && evalLevel !== undefined) {
        const lvl = normalizeLevel(evalLevel);
        if (lvl === null) return null;
        return combatForSpot(spotRec, liveSpot, line, lvl, shotMode, catalogVersion) ? lvl : null;
    }
    const { ProgressionRates } = mods();
    const maxGap = ProgressionRates.DEEP_BLUE_LEVEL_GAP;
    // Exact fast path: REF_GAP (6) is in {-4, -2, 0, 2, 4, 6, ...}. If gap = REF_GAP
    // survives, then minGap <= REF_GAP is guaranteed and Math.max(REF_GAP, minGap) === REF_GAP,
    // warming combatCache for the exact level FirstPrice.huntFor immediately queries via kills().
    let checkedRef = false;
    const refLvl = spotRec.avgLevel + REF_GAP;
    if (REF_GAP <= maxGap && refLvl >= 1 && refLvl <= MAX_LEVEL) {
        checkedRef = true;
        if (combatForSpot(spotRec, liveSpot, line, refLvl, shotMode, catalogVersion)) {
            return refLvl;
        }
    }
    let minGap = null;
    for (let gap = MIN_EVAL_GAP; gap <= maxGap; gap += 2) {
        if (checkedRef && gap === REF_GAP) continue;
        const lvl = spotRec.avgLevel + gap;
        if (lvl < 1) continue;
        if (lvl > MAX_LEVEL) break;
        const c = combatForSpot(spotRec, liveSpot, line, lvl, shotMode, catalogVersion);
        if (c) {
            minGap = gap;
            break;
        }
    }
    if (minGap === null) return null;
    return Math.min(MAX_LEVEL, spotRec.avgLevel + Math.max(REF_GAP, minGap));
}

module.exports = {
    REWARD_CATALOG_FILE,
    ROLE_LINES,
    MAX_LEVEL,
    REF_GAP,
    BAND_LEVELS,
    roleClasses,
    roles,
    resolveLine,
    normalizeLevel,
    lineClasses,
    roleClass,
    lineClass,
    roleFor,
    kitKeyFor,
    loadCatalog,
    ensureSpotMobStats,
    combatForSpot,
    expUpperBound,
    expUpperBoundFromBundle,
    prepareBestScan,
    evalSpotExpFast,
    incomeFromCombat,
    valueFromCombat,
    cycleFromCombat,
    referenceLevel,
    cacheEpoch,
    clearCaches
};
