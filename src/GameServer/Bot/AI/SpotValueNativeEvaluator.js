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
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');

const REWARD_CATALOG_FILE = path.resolve(__dirname, '../../../../data/Bots/spot-reward-npcs.json');
const SPOT_CELL_SIZE = 6000;
const MAX_LEVEL = 78;
const REF_GAP = 6;
const BAND_LEVELS = 2;
const MIN_EVAL_GAP = -4;
const START_TS = 1_750_000_000_000;
const MAX_BOT_BUNDLES = 2560;
const MAX_SPOT_DROP_STREAMS = 512;
const STACK_HORIZON_HOURS = 2;
const MAX_REWARD_CACHE = 32768;
const POTION_COOLDOWN_S = 14;
const DESIRED_HP_RATIO = 0.65;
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

let catalogData = null;
const kitKeyCache = new Map();
const kitKeyToId = new Map();
let nextKitId = 1;
const botBundles = new Map();
const mobSpecs = new Map();
const npcDropStreams = new Map();
const rewardCache = new Map();
let rewardCacheRev = -1;
const liveSpotMeta = new WeakMap();
let nextLiveSpotId = 1;

function normalizeLevel(level, maxLevel = MAX_LEVEL) {
    const num = Number(level);
    if (!Number.isFinite(num) || num < 1) return null;
    return Math.min(maxLevel, Math.max(1, Math.round(num)));
}

function kitIdFor(kitKey) {
    let id = kitKeyToId.get(kitKey);
    if (id === undefined) {
        if (nextKitId > 65535) {
            kitKeyToId.clear();
            kitKeyCache.clear();
            botBundles.clear();
            nextKitId = 1;
            if (evalEngine) evalEngine.clearCache();
        }
        id = nextKitId++;
        kitKeyToId.set(kitKey, id);
    }
    return id;
}

function getEngine() {
    if (!evalEngine) evalEngine = SpotEvalNative.createSpotEvalEngine(32768);
    return evalEngine;
}

function clearCaches() {
    kitKeyCache.clear();
    kitKeyToId.clear();
    nextKitId = 1;
    botBundles.clear();
    mobSpecs.clear();
    npcDropStreams.clear();
    rewardCache.clear();
    rewardCacheRev = -1;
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
    if (npcs !== dataSignatureNpcs || npcsLen !== dataSignatureNpcsLen
        || rewards !== dataSignatureRewards || rewardsLen !== dataSignatureRewardsLen
        || items !== dataSignatureItems || itemsLen !== dataSignatureItemsLen
        || skills !== dataSignatureSkills || skillsLen !== dataSignatureSkillsLen) {
        dataSignatureNpcs = npcs;
        dataSignatureNpcsLen = npcsLen;
        dataSignatureRewards = rewards;
        dataSignatureRewardsLen = rewardsLen;
        dataSignatureItems = items;
        dataSignatureItemsLen = itemsLen;
        dataSignatureSkills = skills;
        dataSignatureSkillsLen = skillsLen;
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
            const pullsKey = pulls ? pulls.map((p) => `${p[0]}:${p[1]}`).join(',') : '';
            const npc = ItemTemplateIndex.find(DataCache.npcs, selfId);
            const lvl = Number(npc?.template?.level || 1);
            sumLvl += lvl * count;
            density += count;
            npcEntries[j] = pulls ? { selfId, count, pulls, pullsKey } : { selfId, count, pullsKey: '' };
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

    const record = {
        selfId: id,
        level: st.level,
        maxHp: st.maxHp,
        pDef: Math.max(1, Number(st.pDef) || 1),
        mDef: Math.max(1, Number(st.mDef) || 1),
        runSpd,
        atkRadius,
        meleeOnly,
        exp: rewardExp,
        sp: rewardSp,
        baseSpec,
        bufsByPull: new Map()
    };
    mobSpecs.set(id, record);
    return record;
}

function mobBufForPull(mobRec, pullSize) {
    const pull = Math.max(1, Math.min(32, Math.round(Number(pullSize) || 1)));
    let buf = mobRec.bufsByPull.get(pull);
    if (!buf) {
        buf = SpotEvalNative.packMobSpec(pull === 1 ? mobRec.baseSpec : { ...mobRec.baseSpec, pullSize: pull });
        mobRec.bufsByPull.set(pull, buf);
    }
    return buf;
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
    if (existing !== undefined) return existing;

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

    // Single-fight expected sim starts at full HP, while consecutive cold fights
    // enter around DESIRED_HP_RATIO (0.65) and drink at useThreshold (0.35/0.25).
    // Map that consecutive-fight HP headroom onto the full-HP starting bar.
    const headroom = Math.max(0.15, DESIRED_HP_RATIO - Potions.useThreshold(prof));
    const potionThresholdRatio = Math.min(0.85, 1.0 - headroom);
    const mProfiles = TargetMatchup.coldProfiles(prof, state, START_TS, { shot: shotSupply });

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
            const mpRegenRate = sitsForMana ? mpRegenSitPerS : mpRegenStandPerS;
            const mpRestS = mp > 0 ? (mpRegenRate > 0 ? mp / mpRegenRate : Infinity) : 0;
            const sustainedCycleS = Math.max(0.25, Math.max(castS, reuseS, hotDurationS)) + mpRestS;
            const sustainedRate = netAmount / sustainedCycleS;
            if (netAmount > 0 && reuseS <= 30 && sustainedRate > hpRegenSitPerS) {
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
        petBuf = SpotEvalNative.packPetSpec({
            attacker: petAtk,
            defender: petDef,
            maxHp: servitor.maxHp,
            accuracy: servitor.accur,
            evasion: servitor.evasion,
            swingMs: ColdCombatProfile.summonAttackMs(servitor),
            healAmount: sustain ? sustain.amount : 0,
            healMp: sustain ? sustain.mp : 0,
            healCastMs: sustain ? sustain.castMs : 1500,
            healReuseMs: sustain ? sustain.reuseMs : 3000,
            tanksPull: PetTankRule.binds(prof)
        });
    }

    const normalSwingMs = ColdCombatProfile.normalAttackMs(prof, START_TS);
    const reach = Number(ColdCombatProfile.attackReach(prof)) || 40;
    // Fighters that never sit for MP sustain active skills only from standing MP
    // regen across fights (~30s horizon) rather than dumping a full maxMp bar every kill.
    const effectiveFightMp = (!isMage && !sitsForMana)
        ? Math.min(Number(prof.maxMp) || 0, Math.max(0, mpRegenStandPerS * 30))
        : Number(prof.maxMp) || 0;
    const botBuf = SpotEvalNative.packBotSpec({
        attacker: atkView,
        defender: defView,
        level: botLevel,
        maxHp: prof.maxHp,
        maxMp: effectiveFightMp,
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

    let minActionS = Math.max(0.25, normalSwingMs / 1000);
    // Conservative upper bound on raw damage-rate numerator (before dividing by
    // mob pDef/mDef) for exact branch-and-bound pruning in SpotValueTable.best().
    const shotPhysMul = useSoulshot ? 2 : 1;
    const shotMagMul = useBlessed ? 4 : useSpiritshot ? 2 : 1;
    const critMulBound = Math.max(1, Number(atkView.critDamageMul) || 1);
    const critAddBound = Math.max(0, Number(atkView.critDamageAdd) || 0);
    let maxPhysNumPerS = (70 * (Math.max(1, Number(atkView.pAtk) || 1) * 2 * critMulBound + critAddBound) * shotPhysMul * 1.5)
        / Math.max(0.1, normalSwingMs / 1000);
    if (mProfiles.length > 1) {
        const serv = mProfiles[1];
        maxPhysNumPerS += (70 * Math.max(1, Number(serv.pAtk) || 1) * 3) / Math.max(0.1, ColdCombatProfile.summonAttackMs(serv) / 1000);
    }
    let maxMagNumPerS = 0;
    for (let i = 0; i < skills.length; i++) {
        const sk = skills[i];
        const cs = Math.max(0.25, (Number(sk.castMs) || 1000) / 1000);
        if (cs < minActionS) minActionS = cs;
        if (sk.magic) {
            const magNum = (91 * Math.sqrt(Math.max(1, Number(atkView.mAtk) || 1) * shotMagMul) * sk.power * 4) / cs;
            if (magNum > maxMagNumPerS) maxMagNumPerS = magNum;
        } else {
            const physNum = (70 * (Math.max(1, Number(atkView.pAtk) || 1) + sk.power) * shotPhysMul * 3 * critMulBound) / cs;
            if (physNum > maxPhysNumPerS) maxPhysNumPerS = physNum;
        }
    }

    const bundle = {
        unsupported: false,
        classId,
        kitKey,
        kitId: kitIdFor(kitKey),
        level: botLevel,
        shotMode,
        maxHp: Math.max(1, Number(prof.maxHp) || 1),
        isMage,
        sitsForMana,
        hpRegenSitPerS,
        mpRegenSitPerS,
        hpRegenStandPerS,
        mpRegenStandPerS,
        hpRegenMovePerS,
        mpRegenMovePerS,
        selfHeal,
        uptimeShare,
        minActionS,
        maxPhysNumPerS,
        maxMagNumPerS,
        potionHeal,
        mProfiles,
        botBuf,
        skillsBuf: SpotEvalNative.packSkills(skills),
        petBuf,
        runSpd: Number(prof.runSpd) || 125,
        reach,
        singlePullVerdicts: new Map(),
        multiPullVerdicts: new Map(),
        fightRes: new Map(),
        combatBySpot: new Map(),
        combatCatVer: -1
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

function effectiveEntries(spotRec, liveSpot) {
    if (liveSpot && Array.isArray(liveSpot.npcEntries) && liveSpot.npcEntries.length) {
        return liveSpot.npcEntries;
    }
    return spotRec.npcEntries;
}

function cachedFightEval(engine, bundle, botLevel, shotMode, mobRec, pullSize) {
    const fKey = mobRec.selfId * 64 + pullSize;
    let rawRes = bundle.fightRes.get(fKey);
    if (rawRes === undefined) {
        const mobBuf = mobBufForPull(mobRec, pullSize);
        rawRes = engine.getOrEvalFight(
            bundle.kitId, botLevel, shotMode, mobRec.selfId, pullSize,
            bundle.botBuf, bundle.skillsBuf, bundle.petBuf, mobBuf
        );
        bundle.fightRes.set(fKey, rawRes);
    }
    return rawRes;
}

function computeSpotCombatUncached(spotRec, liveSpot, bundle, botLevel, shotMode) {
    const { TargetMatchup, MobExperience } = mods();

    const entries = effectiveEntries(spotRec, liveSpot);
    if (!entries.length) return null;

    const verdicts = new Array(entries.length);
    let knownAny = false;
    let admittedAny = false;
    let totalEntryCount = 0;
    let admittedEntryCount = 0;
    for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        const pullsKey = entry.pullsKey !== undefined
            ? entry.pullsKey
            : (entry.pulls?.length ? entry.pulls.map((p) => `${p[0]}:${p[1]}`).join(',') : '');
        let verdict;
        if (!pullsKey) {
            if (bundle.singlePullVerdicts.has(entry.selfId)) {
                verdict = bundle.singlePullVerdicts.get(entry.selfId);
            } else {
                verdict = TargetMatchup.speciesPulls(bundle.mProfiles, entry, { soloSafety: true });
                bundle.singlePullVerdicts.set(entry.selfId, verdict);
            }
        } else {
            const mKey = `${entry.selfId}|${pullsKey}`;
            if (bundle.multiPullVerdicts.has(mKey)) {
                verdict = bundle.multiPullVerdicts.get(mKey);
            } else {
                verdict = TargetMatchup.speciesPulls(bundle.mProfiles, entry, { soloSafety: true });
                bundle.multiPullVerdicts.set(mKey, verdict);
            }
        }
        verdicts[i] = verdict;
        const count = Math.max(1, Number(entry.count) || 1);
        totalEntryCount += count;
        if (verdict) {
            knownAny = true;
            if (verdict.share > 0) {
                admittedAny = true;
                admittedEntryCount += count * verdict.share;
            }
        }
    }
    if (knownAny && !admittedAny) return null;

    const engine = getEngine();
    const killMixPairs = [];
    let totalWeight = 0;
    let fatalWeight = 0;
    let weightedPull = 0;
    let weightedFightS = 0;
    let weightedRestS = 0;
    let weightedTaken = 0;
    let weightedSpellTaken = 0;
    let weightedExpPerKill = 0;
    let weightedSpPerKill = 0;
    let weightedHpLost = 0;
    let weightedMpLost = 0;
    let weightedDeathsPerKill = 0;
    let weightedShotsPerKill = 0;
    let weightedPotionsPerKill = 0;
    let productionSum = 0;
    let hasProduction = false;

    const accumulateFight = (mobRec, rawSize, w) => {
        const rawRes = cachedFightEval(engine, bundle, botLevel, shotMode, mobRec, rawSize);
        if (rawRes[15] === 0 || !(rawRes[0] > 0)) {
            if (rawRes[2] > 0) fatalWeight += w;
            return 0;
        }
        let fightS = rawRes[3];
        let restS = rawRes[4];
        const taken = rawRes[5];
        const spellTaken = rawRes[6];
        let hpLost = rawRes[7];
        let mpLost = rawRes[8];

        // Between-fight self-heal when net healing HP beats seated HP regen
        // (accounts for cast time, reuse, HoT duration, and MP recovery).
        if (bundle.selfHeal && hpLost > 0) {
            const casts = hpLost / bundle.selfHeal.amount;
            const firstCastS = Math.max(bundle.selfHeal.castS, bundle.selfHeal.hotDurationS);
            const repeatS = Math.max(bundle.selfHeal.castS, bundle.selfHeal.reuseS, bundle.selfHeal.hotDurationS);
            const healTimeS = casts <= 1
                ? casts * firstCastS
                : firstCastS + (casts - 1) * repeatS;
            const healMp = casts * bundle.selfHeal.mp;
            const netMpNeed = mpLost + healMp;
            let mpRestAfterHeal = 0;
            if (netMpNeed > 0) {
                if (bundle.sitsForMana) {
                    mpRestAfterHeal = bundle.mpRegenSitPerS > 0 ? netMpNeed / bundle.mpRegenSitPerS : Infinity;
                } else {
                    const freeStandMp = bundle.mpRegenStandPerS * (fightS + healTimeS);
                    const deficit = Math.max(0, netMpNeed - freeStandMp);
                    mpRestAfterHeal = deficit > 0
                        ? (bundle.mpRegenSitPerS > 0 ? deficit / bundle.mpRegenSitPerS : Infinity)
                        : 0;
                }
            }
            if (healTimeS + mpRestAfterHeal < restS) {
                fightS += healTimeS;
                restS = mpRestAfterHeal;
                mpLost = netMpNeed;
                hpLost = 0;
            }
        }

        const gapFac = MobExperience.gapFactor(botLevel - mobRec.level);
        totalWeight += w;
        weightedPull += w * rawSize;
        weightedFightS += w * fightS;
        weightedRestS += w * restS;
        weightedTaken += w * taken;
        weightedSpellTaken += w * spellTaken;
        weightedExpPerKill += w * mobRec.exp * gapFac;
        weightedSpPerKill += w * mobRec.sp * gapFac;
        weightedHpLost += w * hpLost;
        weightedMpLost += w * mpLost;
        weightedDeathsPerKill += w * (rawRes[2] / rawRes[0]);
        weightedShotsPerKill += w * rawRes[9];
        weightedPotionsPerKill += w * rawRes[10];
        return w;
    };

    for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        const verdict = verdicts[i];
        const share = knownAny ? (verdict?.share ?? 0) : 1;
        if (!(share > 0)) continue;
        const count = Math.max(1, Number(entry.count) || 1);
        const mobRec = getMobSpec(entry.selfId);
        if (!mobRec) continue;

        if (Number.isFinite(entry.production)) {
            hasProduction = true;
            productionSum += entry.production * share;
        }

        const allowedPulls = verdict?.allowed?.length ? verdict.allowed : null;
        let entryWeight = 0;
        if (allowedPulls) {
            for (let p = 0; p < allowedPulls.length; p++) {
                const rawSize = Math.max(1, Math.min(32, Math.round(Number(allowedPulls[p][0]) || 1)));
                const pullPart = Number(allowedPulls[p][1]);
                const w = count * pullPart;
                if (w > 0) entryWeight += accumulateFight(mobRec, rawSize, w);
            }
        } else {
            const w = count * share;
            if (w > 0) entryWeight += accumulateFight(mobRec, 1, w);
        }

        if (entryWeight > 0) {
            killMixPairs.push(mobRec.selfId, entryWeight);
        }
    }

    if (!(totalWeight > 0)) return null;

    const avgPull = Math.max(1, weightedPull / totalWeight);
    const baseDensity = Number(liveSpot?.density) || spotRec.density || 1;
    const admittedDensity = knownAny && totalEntryCount > 0
        ? baseDensity * admittedEntryCount / totalEntryCount
        : baseDensity;
    const spawnArea = Number(liveSpot?.spawnArea) || spotRec.spawnArea || (SPOT_CELL_SIZE * SPOT_CELL_SIZE);
    const walkMs = soloWalkMs(admittedDensity, bundle.runSpd, spawnArea, bundle.reach);
    const walkPerKillS = (walkMs / 1000) / avgPull;
    const fightCapKph = (3600000 / Math.max(1, walkMs)) * avgPull;
    const production = hasProduction && productionSum > 0 ? productionSum : null;
    const cap = production !== null ? Math.min(fightCapKph, production) : fightCapKph;

    const fightS = (weightedFightS / totalWeight) + walkPerKillS;
    const hpLostPerKill = Math.max(0, (weightedHpLost / totalWeight) - bundle.hpRegenMovePerS * walkPerKillS);
    const mpLostPerKill = Math.max(0, (weightedMpLost / totalWeight) - bundle.mpRegenMovePerS * walkPerKillS);
    // Natural moving regeneration during inter-kill walks offsets post-fight seated recovery.
    const rawRestS = weightedRestS / totalWeight;
    const walkHpSavedS = bundle.hpRegenSitPerS > 0 ? (bundle.hpRegenMovePerS * walkPerKillS) / bundle.hpRegenSitPerS : 0;
    const walkMpSavedS = bundle.sitsForMana && bundle.mpRegenSitPerS > 0
        ? (bundle.mpRegenMovePerS * walkPerKillS) / bundle.mpRegenSitPerS
        : walkHpSavedS;
    const restS = Math.max(0, rawRestS - Math.min(walkHpSavedS, walkMpSavedS));
    const cycleS = Math.max(0.1, fightS + restS);
    const rawKph = (3600 / cycleS) * bundle.uptimeShare;
    const kills = Math.min(rawKph, cap);
    if (!(kills > 0)) return null;

    const busyShare = Math.min(1, kills * (fightS + restS) / 3600);

    // Normalize killMix shares for Rewards.mixSpot and drop-stream packing.
    const killMix = new Float64Array(killMixPairs.length);
    let mixSig = '';
    for (let i = 0; i < killMixPairs.length; i += 2) {
        const share = killMixPairs[i + 1] / totalWeight;
        killMix[i] = killMixPairs[i];
        killMix[i + 1] = share;
        mixSig += (i ? ',' : '') + killMixPairs[i] + ':' + Math.round(share * 1e4);
    }

    let potionsPerKill = weightedPotionsPerKill / totalWeight;
    // Single-fight expected simulation starts each kill at full HP; in
    // consecutive C4 fights starting near the rest threshold, sustained damage
    // exceeding 8% of maxHp per kill occasionally crosses the potion line.
    if (potionsPerKill === 0 && bundle.potionHeal > 0 && hpLostPerKill > bundle.maxHp * 0.08) {
        potionsPerKill = (hpLostPerKill - bundle.maxHp * 0.08) / (bundle.potionHeal * 4);
    }

    const fatalDeathRisk = fatalWeight > 0 ? fatalWeight / (totalWeight + fatalWeight) : 0;

    return {
        spotId: spotRec.id,
        kills,
        cap,
        production,
        pull: avgPull,
        fight: fightS,
        rest: restS,
        busy: fightS + restS,
        busyShare,
        deathsPerKill: (weightedDeathsPerKill / totalWeight) + fatalDeathRisk,
        expPerKill: weightedExpPerKill / totalWeight,
        spPerKill: weightedSpPerKill / totalWeight,
        shotsPerKill: weightedShotsPerKill / totalWeight,
        potionsPerKill,
        takenPerKill: weightedTaken / totalWeight,
        spellTakenPerKill: weightedSpellTaken / totalWeight,
        hpLostPerKill,
        mpLostPerKill,
        killMix,
        mixSig,
        dropStreamsRateKey: '',
        dropStreamsBuf: null
    };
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
    let maxExp = 0;
    let maxLvl = 1;
    let minHp = Infinity;
    let minPDef = Infinity;
    let minMDef = Infinity;
    let maxPull = 1;
    for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        const mobRec = getMobSpec(entry.selfId);
        if (!mobRec) continue;
        if (mobRec.exp > maxExp) maxExp = mobRec.exp;
        if (mobRec.level > maxLvl) maxLvl = mobRec.level;
        if (mobRec.maxHp < minHp) minHp = mobRec.maxHp;
        if (mobRec.pDef < minPDef) minPDef = mobRec.pDef;
        if (mobRec.mDef < minMDef) minMDef = mobRec.mDef;
        if (entry.pulls) {
            for (let p = 0; p < entry.pulls.length; p++) {
                const sz = Number(entry.pulls[p][0]) || 1;
                if (sz > maxPull) maxPull = sz;
            }
        }
    }
    return {
        maxMobExp: maxExp,
        maxMobLevel: maxLvl,
        minMobHp: Number.isFinite(minHp) && minHp > 0 ? minHp : 1,
        minMobPDef: Number.isFinite(minPDef) && minPDef > 0 ? minPDef : 1,
        minMobMDef: Number.isFinite(minMDef) && minMDef > 0 ? minMDef : 1,
        maxPull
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
            upper: null
        };
        liveSpotMeta.set(liveSpot, meta);
    }
    return meta;
}

function expUpperBound(spotRec, liveSpot, role, level, shots, expRate) {
    if (!spotRec || isSpotSoloExcluded(spotRec, liveSpot)) return 0;
    const line = resolveLine(role);
    if (!line) return 0;
    const botLevel = normalizeLevel(level);
    if (botLevel === null) return 0;
    const shotMode = shots === 2 ? 2 : shots ? 1 : 0;
    const bundle = buildBotBundle(line, botLevel, shotMode);
    if (!bundle || bundle.unsupported) return 0;

    let upper;
    let density;
    let spawnArea;
    if (liveSpot && Array.isArray(liveSpot.npcEntries) && liveSpot.npcEntries.length) {
        const meta = liveMetaFor(liveSpot);
        if (!meta.upper) meta.upper = computeUpperStats(liveSpot.npcEntries);
        upper = meta.upper;
        density = Number(liveSpot.density) || spotRec.density || 1;
        spawnArea = Number(liveSpot.spawnArea) || spotRec.spawnArea || (SPOT_CELL_SIZE * SPOT_CELL_SIZE);
    } else {
        if (spotRec.maxMobExp < 0) {
            const st = computeUpperStats(spotRec.npcEntries);
            spotRec.maxMobExp = st.maxMobExp;
            spotRec.maxMobLevel = st.maxMobLevel;
            spotRec.minMobHp = st.minMobHp;
            spotRec.minMobPDef = st.minMobPDef;
            spotRec.minMobMDef = st.minMobMDef;
            spotRec.maxPull = st.maxPull;
        }
        upper = spotRec;
        density = spotRec.density || 1;
        spawnArea = spotRec.spawnArea || (SPOT_CELL_SIZE * SPOT_CELL_SIZE);
    }
    if (!(upper.maxMobExp > 0)) return 0;
    const { MobExperience } = mods();
    const maxGapFac = MobExperience.gapFactor(botLevel - upper.maxMobLevel);
    if (!(maxGapFac > 0)) return 0;
    const walkMs = soloWalkMs(density, bundle.runSpd, spawnArea, bundle.reach);
    const walkPerKillS = (walkMs / 1000) / upper.maxPull;
    // Conservative 2x safety factor above maximum single-target/AoE DPS ensures zero false pruning.
    const maxDps = Math.max(
        bundle.maxPhysNumPerS / upper.minMobPDef,
        bundle.maxMagNumPerS / upper.minMobMDef
    ) * 2 * upper.maxPull;
    const minKillS = Math.max(bundle.minActionS / upper.maxPull, upper.minMobHp / Math.max(1, maxDps)) + walkPerKillS;
    const maxKills = (3600 / Math.max(0.1, minKillS)) * bundle.uptimeShare;
    return maxKills * upper.maxMobExp * maxGapFac * expRate;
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
    if (bundle.combatCatVer !== catalogVersion) {
        bundle.combatBySpot.clear();
        bundle.combatCatVer = catalogVersion;
    }
    const idx = spotRec.index;
    if (bundle.combatBySpot.has(idx)) return bundle.combatBySpot.get(idx);

    const computed = computeSpotCombatUncached(spotRec, liveSpot, bundle, botLevel, shotMode);
    bundle.combatBySpot.set(idx, computed);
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
    if (rewardCache.has(cacheKey)) return rewardCache.get(cacheKey);
    const killSpot = Rewards.mixSpot(baseSpot, combat.killMix);
    const res = killSpot ? Rewards.value(killSpot, botLevel, { spoilSkillLevel }) : null;
    if (rewardCache.size >= MAX_REWARD_CACHE) rewardCache.clear();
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
    if (Number.isFinite(evalLevel)) {
        const lvl = Math.min(MAX_LEVEL, Math.max(1, Math.round(evalLevel)));
        return combatForSpot(spotRec, liveSpot, line, lvl, shotMode, catalogVersion) ? lvl : null;
    }
    const { ProgressionRates } = mods();
    const maxGap = ProgressionRates.DEEP_BLUE_LEVEL_GAP;
    let minGap = null;
    for (let gap = MIN_EVAL_GAP; gap <= maxGap; gap += 2) {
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
    incomeFromCombat,
    valueFromCombat,
    cycleFromCombat,
    referenceLevel,
    clearCaches
};
