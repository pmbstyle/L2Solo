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
const CLASS_TEMPLATE_F64_STRIDE = 14;
const SPOT_UPPER_OUT_LEN = 10;
const UNKNOWN_CLASS_SENTINEL = 0xFFFFFFFF;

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

const CHOICE_AI_CODE = Object.freeze({ fighter: 0, mage: 1, balanced: 2, archer: 3 });
const SKILL_CAT_CODE = Object.freeze({ hard_control: 0, sleep: 1, root: 2, mute: 3, debuff: 4, damage: 5 });
const RESIST_STAT_CODE = Object.freeze({ CON: 1, MEN: 2, WIT: 3 });
const MOB_BUFF_MUL_KEYS = Object.freeze(['pAtkMul', 'pDefMul', 'mAtkMul', 'mDefMul', 'pAtkSpdMul', 'castSpdMul', 'mCritRateMul']);
const MOB_BUFF_ADD_KEYS = Object.freeze(['pEvasionRateAdd', 'pAccuracyCombatAdd', 'reflectDam']);

const EMPTY_ARR = Object.freeze([]);

const requireWorldAddon = NativeAddon.createRequiredLoader([
    'NativeWorldData',
    'NativeNpcCatalog',
    'NativeColdWorld',
    'NativeColdBotSkills',
    'runSoloFight',
    'runColdFlee',
    'tryAttachSharedWorldData'
]);

let modCache = null;
function mods() {
    if (modCache) return modCache;
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    modCache = {
        Rules,
        DataCache: invoke('GameServer/DataCache'),
        ClassProgression: invoke('GameServer/ClassProgression'),
        SkillRankIndex: require('./Skills/SkillRankIndex'),
        CLASS_VITALS: require('../../data/Templates/class-vitals.json').classes,
        HitRules: invoke('GameServer/Combat/HitRules'),
        NpcSkills: invoke('GameServer/Npc/NpcSkills'),
        NpcCombatChoice: invoke('GameServer/Npc/NpcCombatChoice'),
        HuntingTargetPolicy: invoke('GameServer/Bot/AI/BotHuntingTargetPolicy'),
        RaidSafety: invoke('GameServer/Bot/AI/BotRaidSafety'),
        ColdCombatProfile: invoke('GameServer/Bot/Population/ColdCombatProfile'),
        Formulas: invoke('GameServer/Formulas')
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
const spotUpperOutBuf = new Float64Array(SPOT_UPPER_OUT_LEN);
const fpF64 = new Float64Array(1);
const fpU32 = new Uint32Array(fpF64.buffer);

// Per-thread DataCache observers & active state.
const npcsObserver = function worldDataNpcsObserver() {};
const rewardsObserver = function worldDataRewardsObserver() {};
const itemsObserver = function worldDataItemsObserver() {};
const skillsObserver = function worldDataSkillsObserver() {};

let everInitialized = false;
let worldEpoch = 0;
let dep = null;
let currentState = null;

function toStrictU32(value) {
    if (value === null || value === undefined || value === '') return UNKNOWN_CLASS_SENTINEL;
    const n = Number(value);
    return Number.isInteger(n) && n >= 0 && n < 0xFFFFFFFF ? n >>> 0 : UNKNOWN_CLASS_SENTINEL;
}

function toTreeClassId(value) {
    if (value === null || value === undefined || value === '') return 0;
    const n = Number(value);
    if (Number.isNaN(n)) return 0;
    return Number.isInteger(n) && n >= 0 && n < 0xFFFFFFFF ? n >>> 0 : UNKNOWN_CLASS_SENTINEL;
}

function revObjSig(raw) {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return '';
    return Object.keys(raw).map(k => `${k}:${raw[k]}`).join(',');
}

function packRevCurve(raw) {
    if (Array.isArray(raw)) return Float64Array.from(raw, v => number(v, 0));
    if (!raw || typeof raw !== 'object') return new Float64Array(0);
    const keys = Object.keys(raw);
    let maxKey = -1;
    for (let i = 0; i < keys.length; i++) {
        const idx = Number(keys[i]);
        if (Number.isInteger(idx) && idx >= 0 && idx < 1024 && idx > maxKey) maxKey = idx;
    }
    const arr = new Float64Array(maxKey + 1);
    for (let i = 0; i < keys.length; i++) {
        const idx = Number(keys[i]);
        if (Number.isInteger(idx) && idx >= 0 && idx <= maxKey) arr[idx] = number(raw[keys[i]], 0);
    }
    return arr;
}

function toU32Id(value) {
    const n = Number(value);
    return Number.isInteger(n) && n >= 0 && n <= 0xFFFFFFFF ? n >>> 0 : 0;
}

function clampU32(value) {
    const n = Math.floor(Number(value) || 0);
    if (!Number.isFinite(n) || n <= 0) return 0;
    return n >= 0xFFFFFFFF ? 0xFFFFFFFF : n >>> 0;
}

function createHasher() {
    let lo = 2166136261 >>> 0;
    let hi = 0x9E3779B9 >>> 0;
    const u32 = (v) => {
        lo = Math.imul((lo ^ (v >>> 0)) >>> 0, 16777619) >>> 0;
        hi = Math.imul((hi ^ ((v >>> 0) + 0x9E3779B9)) >>> 0, 2246822519) >>> 0;
    };
    const f64 = (v) => {
        const n = Number(v);
        fpF64[0] = Number.isNaN(n) ? NaN : (n === 0 ? 0 : n);
        u32(fpU32[0]);
        u32(fpU32[1]);
    };
    const str = (s) => {
        if (!s) {
            u32(0);
            return;
        }
        const text = String(s);
        u32(text.length);
        for (let i = 0; i < text.length; i++) u32(text.charCodeAt(i));
    };
    return { u32, f64, str, finish: () => ({ lo, hi }) };
}

function computeFingerprint(
    items, rewards, npcs, skills, experience,
    classVitals, revHp, revMp, classTemplates, skillTree, hooks
) {
    const h = createHasher();
    h.u32(items.length);
    h.u32(rewards.length);
    h.u32(npcs.length);
    h.u32(skills.length);
    h.u32(experience.length);
    h.u32(revHp.length);
    h.u32(revMp.length);
    h.u32(classTemplates.length);
    h.u32(skillTree.length);

    for (let i = 0; i < items.length; i++) {
        const it = items[i] || {};
        const tmpl = it.template || {};
        const st = it.stats || {};
        const etc = it.etc || {};
        h.u32(toU32Id(it.selfId));
        h.str(tmpl.name);
        h.str(tmpl.kind);
        h.f64(tmpl.price || 0);
        h.f64(tmpl.mass || 0);
        h.f64(st.pAtk || 0);
        h.f64(st.pAtkRnd || 0);
        h.f64(st.mAtk || 0);
        h.f64(st.pDef || 0);
        h.f64(st.mDef || 0);
        h.f64(st.crit || 0);
        h.f64(st.atkSpd || 0);
        h.f64(st.accur || 0);
        h.f64(st.evasion || 0);
        h.f64(st.attackRange || 0);
        h.f64(st.reuseDelay || 0);
        h.f64(st.shieldRate || 0);
        h.f64(st.maxMp || 0);
        h.f64(etc.mp || 0);
        h.u32(clampU32(etc.cristals));
        h.u32(clampU32(etc.slot));
        h.str(etc.rank);
        h.u32(clampU32(etc.soulshot));
        h.u32(clampU32(etc.spiritshot));
        h.u32((etc.stackable !== false ? 1 : 0) | (etc.consumable === true ? 2 : 0) | (etc.stackable === true ? 4 : 0));
    }

    for (let i = 0; i < rewards.length; i++) {
        const r = rewards[i] || {};
        h.u32(toU32Id(r.selfId));
        h.str(r.template?.name);
        const drops = Array.isArray(r.rewards) ? r.rewards : EMPTY_ARR;
        const spoils = Array.isArray(r.spoils) ? r.spoils : EMPTY_ARR;
        h.u32(drops.length);
        h.u32(spoils.length);
        for (let pass = 0; pass < 2; pass++) {
            const groups = pass === 0 ? drops : spoils;
            for (let g = 0; g < groups.length; g++) {
                const grp = groups[g] || {};
                h.f64(Number(grp.overall) || 0);
                h.f64(Number(grp.overall ?? grp.chance ?? 100));
                h.u32(grp.epic === true ? 1 : 0);
                const gItems = Array.isArray(grp.items) ? grp.items : EMPTY_ARR;
                h.u32(gItems.length);
                for (let k = 0; k < gItems.length; k++) {
                    const entry = gItems[k] || {};
                    h.u32(toU32Id(entry.selfId));
                    h.str(entry.name);
                    h.u32(clampU32(entry.min));
                    h.u32(clampU32(entry.max));
                    h.f64(Number(entry.chance) || 0);
                }
            }
        }
    }

    for (let i = 0; i < npcs.length; i++) {
        const n = npcs[i] || {};
        const tmpl = n.template || {};
        const vit = n.vitals || {};
        const st = n.stats || {};
        const base = n.base || {};
        const eq = n.equipment || {};
        const rew = n.rewards || {};
        const tr = n.traits || {};
        h.u32(toU32Id(n.selfId));
        h.str(tmpl.name);
        h.f64(tmpl.level || 0);
        h.str(tmpl.kind);
        h.str(tmpl.ai);
        h.u32((tmpl.raidBoss === true ? 1 : 0) | (tmpl.grandBoss === true ? 2 : 0) | (tr.undead === true ? 4 : 0));
        h.str(tr.race);
        h.f64(vit.maxHp || 0);
        h.f64(vit.maxMp || 0);
        h.f64(vit.revMp || 0);
        h.f64(st.pAtk || 0);
        h.f64(st.pAtkRnd || 0);
        h.f64(st.mAtk || 0);
        h.f64(st.pDef || 0);
        h.f64(st.mDef || 0);
        h.f64(st.atkSpd || 0);
        h.f64(st.castSpd || 0);
        h.f64(st.accur || 0);
        h.f64(st.evasion || 0);
        h.f64(st.crit || 0);
        h.f64(st.atkRadius || 0);
        h.f64(base.dex || 0);
        h.f64(base.wit || 0);
        h.f64(n.speed?.run || 0);
        h.u32(toU32Id(eq.weapon));
        h.u32(toU32Id(eq.shield));
        h.f64(rew.exp || 0);
        h.f64(rew.sp || 0);
        h.u32((Number.isFinite(Number(rew.exp)) && Number.isFinite(Number(rew.sp))) ? 1 : 0);
    }

    for (let i = 0; i < skills.length; i++) {
        const s = skills[i] || {};
        const tmpl = s.template || {};
        const tm = s.time || {};
        const levels = Array.isArray(s.levels) ? s.levels : EMPTY_ARR;
        h.u32(toU32Id(s.selfId));
        h.u32((tmpl.passive === true ? 1 : 0) | (tmpl.spell === true ? 2 : 0));
        h.f64(tmpl.distance || 0);
        h.f64(tm.hitTime || 0);
        h.f64(tm.reuse || 0);
        h.f64(tm.buff || 0);
        h.u32(levels.length);
        for (let k = 0; k < levels.length; k++) {
            const lv = levels[k] || {};
            h.f64(lv.level || 0);
            h.f64(lv.power || 0);
            h.f64(lv.mp || 0);
            h.f64(lv.hp || 0);
            h.f64(lv.reuse || 0);
        }
    }

    for (let i = 0; i < experience.length; i++) h.f64(experience[i] || 0);
    for (let i = 0; i < revHp.length; i++) h.f64(revHp[i]);
    for (let i = 0; i < revMp.length; i++) h.f64(revMp[i]);
    for (const [key, row] of Object.entries(classVitals || {})) {
        h.u32(toU32Id(key));
        for (const curve of [row?.hp, row?.mp, row?.cp]) {
            const arr = Array.isArray(curve) ? curve : EMPTY_ARR;
            h.u32(arr.length);
            for (let k = 0; k < arr.length; k++) h.f64(arr[k]);
        }
    }
    for (let i = 0; i < classTemplates.length; i++) {
        const ct = classTemplates[i] || {};
        const b = ct.base || {};
        const s = ct.stats || {};
        h.u32(toStrictU32(ct.classId)); h.u32(toU32Id(ct.template?.race));
        h.f64(b.str || 0); h.f64(b.dex || 0); h.f64(b.con || 0); h.f64(b.int || 0); h.f64(b.wit || 0); h.f64(b.men || 0);
        h.f64(s.pAtk || 0); h.f64(s.mAtk || 0); h.f64(s.pDef || 0); h.f64(s.mDef || 0);
        h.f64(s.crit || 0); h.f64(s.atkSpd || 0); h.f64(s.castSpd || 0); h.f64(ct.speed?.run || 0);
    }
    for (let i = 0; i < skillTree.length; i++) {
        const st = skillTree[i] || {};
        const list = Array.isArray(st.skills) ? st.skills : EMPTY_ARR;
        h.u32(toStrictU32(st.classId)); h.u32(list.length);
        for (let j = 0; j < list.length; j++) {
            const lvs = Array.isArray(list[j]?.levels) ? list[j].levels : EMPTY_ARR;
            h.u32(toU32Id(list[j]?.selfId)); h.u32(lvs.length);
            for (let k = 0; k < lvs.length; k++) { h.f64(lvs[k]?.pLevel || 0); h.f64(lvs[k]?.level); }
        }
    }
    for (let i = 0; i < hooks.length; i++) {
        h.str(typeof hooks[i] === 'function' ? Function.prototype.toString.call(hooks[i]) : '');
    }
    return h.finish();
}

function packCharacterTables(m, classVitals, revHp, revMp, classTemplates, skillTree, skills) {
    const validVitals = Object.entries(classVitals || {}).reduce((acc, [key, row]) => {
        const cid = toStrictU32(key);
        if (cid !== UNKNOWN_CLASS_SENTINEL && row?.hp?.length && row?.mp?.length && row?.cp?.length) {
            acc.push({ cid, hp: row.hp, mp: row.mp, cp: row.cp });
        }
        return acc;
    }, []);
    const classVitalIds = new Uint32Array(validVitals.length);
    const classVitalLens = new Uint32Array(validVitals.length * 3);
    const classVitalF64 = new Float64Array(validVitals.reduce((n, v) => n + v.hp.length + v.mp.length + v.cp.length, 0));
    let vc = 0;
    for (let i = 0; i < validVitals.length; i++) {
        const v = validVitals[i];
        classVitalIds[i] = v.cid;
        classVitalLens[i * 3] = v.hp.length; classVitalLens[i * 3 + 1] = v.mp.length; classVitalLens[i * 3 + 2] = v.cp.length;
        for (const curve of [v.hp, v.mp, v.cp]) for (let k = 0; k < curve.length; k++) classVitalF64[vc++] = number(curve[k], 0);
    }

    const validTemplates = [];
    for (let i = 0; i < classTemplates.length; i++) {
        const ct = classTemplates[i];
        const cid = toStrictU32(ct?.classId);
        if (cid !== UNKNOWN_CLASS_SENTINEL) validTemplates.push({ cid, ct });
    }
    const classTemplateIds = new Uint32Array(validTemplates.length);
    const classTemplateRaces = new Uint32Array(validTemplates.length);
    const classTemplateF64 = new Float64Array(validTemplates.length * CLASS_TEMPLATE_F64_STRIDE);
    for (let i = 0; i < validTemplates.length; i++) {
        const { cid, ct } = validTemplates[i];
        const b = ct.base || {}, s = ct.stats || {}, o = i * CLASS_TEMPLATE_F64_STRIDE;
        classTemplateIds[i] = cid; classTemplateRaces[i] = toU32Id(ct.template?.race);
        classTemplateF64.set([number(b.str, 0), number(b.dex, 0), number(b.con, 0), number(b.int, 0), number(b.wit, 0), number(b.men, 0),
            number(s.pAtk, 0), number(s.mAtk, 0), number(s.pDef, 0), number(s.mDef, 0), number(s.crit, 0), number(s.atkSpd, 0), number(s.castSpd, 0), number(ct.speed?.run, 0)], o);
    }

    const treeClassIdsList = [...new Set([...classTemplates, ...skillTree]
        .map(r => toStrictU32(r?.classId)).filter(cid => cid !== UNKNOWN_CLASS_SENTINEL))];
    const mergedTrees = treeClassIdsList.map(cid => ({
        cid, entries: m.ClassProgression.mergedSkillTrees(skillTree, m.ClassProgression.coldLineage(cid), 'cold')
    }));
    let totalEntries = 0, totalRows = 0;
    for (const t of mergedTrees) {
        totalEntries += t.entries.length;
        for (const e of t.entries) if (Array.isArray(e?.levels)) totalRows += e.levels.length;
    }
    const treeClassIds = new Uint32Array(mergedTrees.length);
    const treeEntryCounts = new Uint32Array(mergedTrees.length);
    const treeSkillIds = new Uint32Array(totalEntries);
    const treeRowCounts = new Uint32Array(totalEntries);
    const treeRowPLevels = new Float64Array(totalRows);
    const treeRowSkillLevels = new Uint32Array(totalRows);
    const treeRowPassiveFlags = new Uint8Array(totalRows);
    let ec = 0, rc = 0;
    for (let i = 0; i < mergedTrees.length; i++) {
        const { cid, entries } = mergedTrees[i];
        treeClassIds[i] = cid; treeEntryCounts[i] = entries.length;
        for (const entry of entries) {
            const sid = toU32Id(entry?.selfId), lvs = Array.isArray(entry?.levels) ? entry.levels : EMPTY_ARR;
            const skRow = ItemTemplateIndex.findRequired(skills, sid);
            const isPassive = skRow?.template?.passive === true;
            treeSkillIds[ec] = sid; treeRowCounts[ec++] = lvs.length;
            for (const row of lvs) {
                const rawLv = Number(row?.level);
                const levelFinite = Number.isFinite(rawLv);
                const passiveValid = isPassive && Boolean(m.SkillRankIndex.findFiniteOrLastEligible(skRow.levels || EMPTY_ARR, row?.level));
                treeRowPLevels[rc] = number(row?.pLevel, 0);
                treeRowSkillLevels[rc] = levelFinite ? clampU32(rawLv) : 0;
                treeRowPassiveFlags[rc++] = (passiveValid ? 1 : 0) | (levelFinite ? 0 : 2);
            }
        }
    }
    return {
        classVitalIds, classVitalLens, classVitalF64, revitalizeHp: revHp, revitalizeMp: revMp,
        classTemplateIds, classTemplateRaces, classTemplateF64,
        treeClassIds, treeEntryCounts, treeSkillIds, treeRowCounts, treeRowPLevels, treeRowSkillLevels, treeRowPassiveFlags
    };
}

function buildNativeWorldData(mod, fp, publish, items, rewards, npcs, experience, characterTables) {
    const nItems = items.length;
    const itemIds = new Uint32Array(nItems);
    const itemU32 = new Uint32Array(nItems * ITEM_U32_STRIDE);
    const itemF64 = new Float64Array(nItems * ITEM_F64_STRIDE);
    const itemNames = new Array(nItems);
    const itemKinds = new Array(nItems);
    const itemRanks = new Array(nItems);
    const itemNameById = new Map();

    for (let i = 0; i < nItems; i++) {
        const it = items[i] || {};
        const tmpl = it.template || {};
        const st = it.stats || {};
        const etc = it.etc || {};
        const sid = toU32Id(it.selfId);
        itemIds[i] = sid;
        const tName = typeof tmpl.name === 'string' ? tmpl.name : '';
        itemNames[i] = tName;
        itemKinds[i] = typeof tmpl.kind === 'string' ? tmpl.kind : '';
        itemRanks[i] = typeof etc.rank === 'string' ? etc.rank : '';
        if (!itemNameById.has(sid)) itemNameById.set(sid, tName);

        const iu = i * ITEM_U32_STRIDE;
        const rankCode = ITEM_RANK_CODE[String(etc.rank || 'none').toLowerCase()] || 0;
        const soulshots = Math.max(0, Math.min(255, Number(etc.soulshot) || 0));
        const spiritshots = Math.max(0, Math.min(255, Number(etc.spiritshot) || 0));
        const flags = (etc.stackable !== false ? 1 : 0)
            | (etc.consumable === true ? 2 : 0)
            | (tmpl.kind === 'Other.Quest' ? 4 : 0)
            | (etc.stackable === true ? 8 : 0);
        itemU32[iu] = clampU32(etc.cristals);
        itemU32[iu + 1] = clampU32(etc.slot);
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
    const groupStreamOverallF64 = new Float64Array(totalGroups);
    const groupFlagsU8 = new Uint8Array(totalGroups);
    const groupItemLens = new Uint32Array(totalGroups);
    const dropItemIds = new Uint32Array(totalDrops);
    const dropMinMaxU32 = new Uint32Array(totalDrops * 2);
    const dropChanceF64 = new Float64Array(totalDrops);

    const rewardNames = new Array(nRewards);
    const ovOrdinals = [];
    const ovSlots = [];
    const ovNames = [];
    let gCursor = 0;
    let dCursor = 0;
    for (let i = 0; i < nRewards; i++) {
        const row = rewards[i];
        const rNpcId = toU32Id(row?.selfId);
        rewardNpcIds[i] = rNpcId;
        rewardNames[i] = String(row?.template?.name || '').trim().toLowerCase();
        const drops = Array.isArray(row?.rewards) ? row.rewards : EMPTY_ARR;
        const spoils = Array.isArray(row?.spoils) ? row.spoils : EMPTY_ARR;
        rewardGroupCounts[i] = drops.length;
        spoilGroupCounts[i] = spoils.length;

        for (let pass = 0; pass < 2; pass++) {
            const groups = pass === 0 ? drops : spoils;
            for (let g = 0; g < groups.length; g++) {
                const group = groups[g] || {};
                groupOverallF64[gCursor] = Number(group.overall) || 0;
                groupStreamOverallF64[gCursor] = Number(group.overall ?? group.chance ?? 100);
                groupFlagsU8[gCursor] = group.epic === true ? 1 : 0;
                const gItems = Array.isArray(group.items) ? group.items : EMPTY_ARR;
                groupItemLens[gCursor] = gItems.length;
                gCursor++;
                for (let k = 0; k < gItems.length; k++) {
                    const entry = gItems[k] || {};
                    const eId = toU32Id(entry.selfId);
                    dropItemIds[dCursor] = eId;
                    dropMinMaxU32[dCursor * 2] = clampU32(entry.min);
                    dropMinMaxU32[dCursor * 2 + 1] = clampU32(entry.max);
                    dropChanceF64[dCursor] = Number(entry.chance) || 0;
                    if (entry.name && entry.name !== itemNameById.get(eId) && g <= 0x0FFF && k <= 0x07FF) {
                        ovOrdinals.push(i >>> 0);
                        ovSlots.push(((pass & 1) << 23) | ((g & 0x0FFF) << 11) | (k & 0x07FF));
                        ovNames.push(String(entry.name));
                    }
                    dCursor++;
                }
            }
        }
    }

    const nNpcs = npcs.length;
    const npcBaseIds = new Uint32Array(nNpcs);
    const npcBaseFlags = new Uint8Array(nNpcs);
    const npcBaseF64 = new Float64Array(nNpcs * 3);
    const npcBaseNames = new Array(nNpcs);
    for (let i = 0; i < nNpcs; i++) {
        const n = npcs[i] || {};
        const expMod = Number(n.rewards?.exp);
        const spVal = Number(n.rewards?.sp);
        npcBaseIds[i] = toU32Id(n.selfId);
        npcBaseFlags[i] = (Number.isFinite(expMod) && Number.isFinite(spVal)) ? 1 : 0;
        npcBaseF64[i * 3] = Number(n.template?.level) || 0;
        npcBaseF64[i * 3 + 1] = Number.isFinite(expMod) ? expMod : 0;
        npcBaseF64[i * 3 + 2] = Number.isFinite(spVal) ? spVal : 0;
        npcBaseNames[i] = String(n.template?.name || '').trim().toLowerCase();
    }

    const expF64 = new Float64Array(experience.length);
    for (let i = 0; i < experience.length; i++) {
        expF64[i] = Number(experience[i]) || 0;
    }

    const coldTables = {
        itemNames, itemKinds, itemRanks, rewardNames,
        overrideOrdinals: Uint32Array.from(ovOrdinals),
        overrideSlots: Uint32Array.from(ovSlots),
        overrideNames: ovNames,
        npcBaseIds, npcBaseFlags, npcBaseF64, npcBaseNames
    };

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
        groupStreamOverallF64,
        groupFlagsU8,
        groupItemLens,
        dropItemIds,
        dropMinMaxU32,
        dropChanceF64,
        expF64,
        characterTables,
        coldTables
    );
}

function writeNpcBaseBufs(m, stats, sBuf, vBuf) {
    let maxVuln = 1;
    for (let i = 0; i < NUM_VULNS; i++) {
        const v = m.ColdCombatProfile.npcVulnerability(stats, VULN_STAT_LIST[i]);
        vBuf[i] = v;
        if (v > maxVuln) maxVuln = v;
    }
    const basePDef = number(stats.basePDef, 0), pDef = number(stats.pDef, 0);
    const baseMDef = number(stats.baseMDef, 0), mDef = number(stats.mDef, 0);
    sBuf[0] = Number(stats.level); sBuf[1] = Number(stats.maxHp);
    sBuf[2] = Number(stats.pAtk); sBuf[3] = Number(stats.mAtk);
    sBuf[4] = Number(stats.pDef); sBuf[5] = Number(stats.basePDef);
    sBuf[6] = Number(stats.mDef); sBuf[7] = Number(stats.baseMDef);
    sBuf[8] = positive(stats.basePDef || stats.pDef);
    sBuf[9] = positive(stats.baseMDef || stats.mDef);
    sBuf[10] = basePDef > 0 && pDef > 0 ? basePDef / pDef : 1;
    sBuf[11] = baseMDef > 0 && mDef > 0 ? baseMDef / mDef : 1;
    sBuf[12] = stats.accur != null && Number.isFinite(Number(stats.accur)) ? Number(stats.accur) : NaN;
    sBuf[13] = stats.evasion != null && Number.isFinite(Number(stats.evasion)) ? Number(stats.evasion) : NaN;
    sBuf[14] = Math.max(0, Number(stats.critical) || 0);
    sBuf[15] = Math.max(0, Number(stats.mCritRate) || 0);
    sBuf[16] = Number(stats.dex) || 0;
    sBuf[17] = Math.max(0, Number(stats.shieldPDef) || 0);
    sBuf[18] = Math.max(0, Number(stats.shieldRate) || 0);
    sBuf[19] = number(stats.atkRadius, 0);
    sBuf[20] = number(stats.runSpd, 0);
    sBuf[22] = maxVuln;
    const wpnKind = String(stats.weaponKind || '');
    const mobWpnStat = m.HitRules.weaponVulnStat(wpnKind, '', false);
    return {
        wpnKind,
        isBow: wpnKind === 'Weapon.Bow',
        mobWpnVulnIdx: mobWpnStat ? (VULN_INDEX[mobWpnStat] || 0) : 0,
        raceIdx: RACE_INDEX[String(stats.race || '').toLowerCase()] || 0
    };
}

function packNpcIntoBufs(m, stats, selfId, sBuf, vBuf, skI, skF) {
    const { HitRules, NpcSkills, NpcCombatChoice, Rules, Formulas } = m;
    const base = writeNpcBaseBufs(m, stats, sBuf, vBuf);
    const rawSkills = selfId ? NpcSkills.combatSkillsFor({ fetchSelfId: () => selfId }) : EMPTY_ARR;
    const aiType = rawSkills.length ? NpcCombatChoice.aiTypeFor(stats.aiType, rawSkills, stats.atkRadius) : 'fighter';
    const meleeOnly = Number(stats.atkRadius) < 200 && aiType === 'fighter';
    sBuf[21] = Math.max(250, Formulas.normalAttackMs(stats.atkSpd, { bow: base.isBow }));
    const dmgSkills = rawSkills.filter(sk => sk.fetchTargetKind?.() === 'enemy' && NpcCombatChoice.category(sk) === 'damage');
    if (dmgSkills.length > MAX_SKILLS_PER_NPC) {
        throw new RangeError(`NPC ${selfId} damage skill count (${dmgSkills.length}) exceeds native bound (${MAX_SKILLS_PER_NPC})`);
    }
    for (let i = 0; i < dmgSkills.length; i++) {
        const sk = dmgSkills[i], semantic = sk.fetchSemantic?.() || {};
        const spell = sk.fetchSpell?.() === true, blow = !spell && semantic.skillType === Rules.BLOW;
        const rollsMagic = spell && HitRules.rollsMagicLevel(semantic, true);
        const statName = spell ? HitRules.elementVulnStat(semantic.trait) : HitRules.weaponVulnStat(base.wpnKind, semantic.trait, true);
        const bi = i * NPC_SKILL_I32_STRIDE, bf = i * NPC_SKILL_F64_STRIDE;
        skI[bi] = (spell ? 1 : 0) | (blow ? 2 : 0) | (rollsMagic ? 4 : 0);
        skI[bi + 1] = statName ? (VULN_INDEX[statName] || 0) : 0;
        skF[bf] = Number(sk.fetchPower?.()) || 0;
        skF[bf + 1] = Math.max(250, Formulas.calcSkillHitTime(Number(sk.fetchHitTime?.()) || (spell ? 1000 : 600),
            spell ? stats.castSpd : stats.atkSpd, { magic: spell }));
        skF[bf + 2] = NpcCombatChoice.reuseMs(sk);
        skF[bf + 3] = NpcCombatChoice.chance(sk, 'damage', aiType);
        skF[bf + 4] = Number.isFinite(Number(semantic.magicLevel)) ? Number(semantic.magicLevel) : 0;
        skF[bf + 5] = Number.isFinite(Number(semantic.levelDepend)) ? Number(semantic.levelDepend) : 0;
    }
    const aiTypeCode = AI_TYPE_CODE[aiType] !== undefined ? AI_TYPE_CODE[aiType] : 5;
    const flags = (meleeOnly ? 1 : 0) | (base.isBow ? 2 : 0) | (stats.undead === true ? 4 : 0);
    return { flags, raceIdx: base.raceIdx, mobWpnVulnIdx: base.mobWpnVulnIdx, aiTypeCode, nSkills: dmgSkills.length };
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
    return packNpcIntoBufs(mods(), stats, selfId, sBuf, vBuf, skI, skF);
}

function registerNpcInState(state, m, selfId) {
    const world = state.world;
    if (world.hasNpc(selfId)) return;
    const npc = state.npcRowsMap.get(selfId);
    if (!npc) return;
    if (!m.HuntingTargetPolicy.canHunt(npc)) { world.registerUnhuntable(selfId); return; }
    const stats = m.ColdCombatProfile.npcCombatStats(npc);
    if (!stats) { world.registerUnhuntable(selfId); return; }
    ensureNpcCold(state, selfId);

    const useLocal = npcScratchBusy;
    if (!useLocal) npcScratchBusy = true;
    try {
        const sBuf = useLocal ? new Float64Array(NPC_STATS_STRIDE) : npcStatsBuf;
        const vBuf = useLocal ? new Float64Array(NUM_VULNS) : npcVulnBuf;
        const extraBuf = useLocal ? new Float64Array(3) : npcSpotExtraBuf;
        const base = writeNpcBaseBufs(m, stats, sBuf, vBuf);
        const explicitChoice = CHOICE_AI_CODE[stats.aiType] ?? 255;
        const choiceAi = state.coldWorld.mobAiType(selfId, sBuf[19], explicitChoice);
        const aiTypeCode = choiceAi === 0 ? 0 : choiceAi === 1 ? 1 : 5;
        const protectedRaid = m.RaidSafety.isProtectedRaidEntity(npc);
        const flags = (base.isBow ? 2 : 0) | (stats.undead === true ? 4 : 0)
            | (protectedRaid ? 8 : 0) | (stats.boss === true ? 16 : 0);
        extraBuf[0] = Number(stats.pAtkRnd) || 10;
        extraBuf[1] = Number(stats.rewardExp || 0);
        extraBuf[2] = Number(stats.rewardSp || 0);
        world.registerNpcFromCold(
            selfId, flags, base.raceIdx, base.mobWpnVulnIdx, aiTypeCode, explicitChoice,
            Number(stats.atkSpd) || 0, Number(stats.castSpd) || 0, sBuf, vBuf, extraBuf
        );
    } finally {
        if (!useLocal) npcScratchBusy = false;
    }
}

function ensureNpcCold(state, rawId) {
    const id = toStrictU32(rawId);
    if (!state || id === UNKNOWN_CLASS_SENTINEL || id === 0) return 0;
    if (state.world.hasNpcCold(id)) return id;
    const m = mods();
    const { HitRules, NpcSkills, NpcCombatChoice, Rules } = m;
    const npc = state.npcRowsMap.get(id);
    const maxHpMul = npc ? NpcSkills.templateMaxHpMultiplierFor(npc) : 1;
    const rawSkills = NpcSkills.combatSkillsFor({ fetchSelfId: () => id });
    const n = Math.min(rawSkills.length, MAX_SKILLS_PER_NPC);
    const u32 = new Uint32Array(n * 5);
    const f64 = new Float64Array(n * 13);
    const strs = new Array(n * 3);
    const buff = new Float64Array(n * 10);
    for (let i = 0; i < n; i++) {
        const sk = rawSkills[i];
        const sem = sk.fetchSemantic?.() || {};
        const spell = sk.fetchSpell?.() === true;
        const target = sk.fetchTargetKind?.();
        const tKind = target === 'self' ? 1 : target === 'enemy' ? 2 : 0;
        const cat = SKILL_CAT_CODE[NpcCombatChoice.category(sk)] ?? 5;
        const dot = HitRules.dotOf(sem, sk.fetchLevel?.(), sk.fetchPower?.());
        const flags = (spell ? 1 : 0) | (sk.fetchSkillType?.() === 'hot' ? 2 : 0)
            | (sem.skillType === Rules.BLOW ? 4 : 0)
            | (HitRules.rollsMagicLevel(sem, spell) ? 8 : 0)
            | (sem.effect ? 16 : 0)
            | (sem.effectType === 'buff' && sem.effect ? 32 : 0)
            | (dot ? 64 : 0);
        const vulnStat = spell ? HitRules.elementVulnStat(sem.trait) : HitRules.weaponVulnStat('', sem.trait, true);
        const vulnIdx = vulnStat ? (VULN_INDEX[vulnStat] || 0) : 0;
        const resistStat = HitRules.debuffResistStat(sem);
        const resCode = resistStat ? (RESIST_STAT_CODE[resistStat] || 0) : 0;
        const effTrait = sem.effectTrait || sem.trait;
        const family = HitRules.resistStats(effTrait);
        const uo = i * 5, fo = i * 13, bo = i * 10;
        u32[uo] = toU32Id(sk.fetchSelfId?.());
        u32[uo + 1] = toU32Id(sk.fetchLevel?.());
        u32[uo + 2] = tKind | (cat << 8) | (flags << 16);
        u32[uo + 3] = vulnIdx | (resCode << 8);
        u32[uo + 4] = dot ? clampU32(dot.count) : 0;
        f64[fo] = Number(sk.fetchConsumedMp?.()) || 0;
        f64[fo + 1] = Number(sk.fetchPower?.()) || 0;
        f64[fo + 2] = Number(sk.fetchHitTime?.()) || 0;
        f64[fo + 3] = NpcCombatChoice.reuseMs(sk);
        f64[fo + 4] = NpcCombatChoice.skillDistance(sk);
        f64[fo + 5] = Number(sk.fetchDistance?.()) || 0;
        f64[fo + 6] = Number(sem.durationMs) || 0;
        f64[fo + 7] = Number(sem.magicLevel) || 0;
        f64[fo + 8] = Number(sem.levelDepend) || 0;
        f64[fo + 9] = sem.levelDepend || (sem.effect === 'paralyze' || sem.effect === 'fear' || effTrait === 'paralyze' || effTrait === 'fear' ? 1 : 2);
        f64[fo + 10] = sem.baseLandRate === undefined ? 80 : (Number(sem.baseLandRate) || 0);
        f64[fo + 11] = dot ? Math.max(1, Number(dot.intervalMs) || 3000) : 0;
        f64[fo + 12] = dot ? Math.max(0, Number(dot.damage) || 0) : 0;
        strs[i * 3] = String(sem.effect || '');
        strs[i * 3 + 1] = String(family.resist || '');
        strs[i * 3 + 2] = String(family.vulnerability || '');
        const st = sem.stats || {};
        for (let k = 0; k < 7; k++) buff[bo + k] = Object.hasOwn(st, MOB_BUFF_MUL_KEYS[k]) ? Number(st[MOB_BUFF_MUL_KEYS[k]]) : 1;
        for (let k = 0; k < 3; k++) buff[bo + 7 + k] = Object.hasOwn(st, MOB_BUFF_ADD_KEYS[k]) ? Number(st[MOB_BUFF_ADD_KEYS[k]]) : 0;
    }
    state.world.registerNpcCold(id, maxHpMul, n, u32, f64, strs, buff);
    return id;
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
    dep = null;
}

function current() {
    const m = mods();
    const {
        DataCache, ClassProgression, Rules, HuntingTargetPolicy, RaidSafety,
        NpcSkills, NpcCombatChoice, ColdCombatProfile, CLASS_VITALS
    } = m;
    const npcs = Array.isArray(DataCache.npcs) ? DataCache.npcs : EMPTY_ARR;
    const rewards = Array.isArray(DataCache.npcRewards) ? DataCache.npcRewards : EMPTY_ARR;
    const items = Array.isArray(DataCache.items) ? DataCache.items : EMPTY_ARR;
    const skills = Array.isArray(DataCache.skills) ? DataCache.skills : EMPTY_ARR;
    const experience = Array.isArray(DataCache.experience) ? DataCache.experience : EMPTY_ARR;
    const classTemplates = Array.isArray(DataCache.classTemplates) ? DataCache.classTemplates : EMPTY_ARR;
    const skillTree = Array.isArray(DataCache.skillTree) ? DataCache.skillTree : EMPTY_ARR;
    const rawRevHp = DataCache.revitalize?.hp;
    const rawRevMp = DataCache.revitalize?.mp;
    const revHpLen = Array.isArray(rawRevHp) ? rawRevHp.length : -1;
    const revMpLen = Array.isArray(rawRevMp) ? rawRevMp.length : -1;
    const revHpSig = revHpLen < 0 ? revObjSig(rawRevHp) : '';
    const revMpSig = revMpLen < 0 ? revObjSig(rawRevMp) : '';
    const npcsMap = ItemTemplateIndex.lastIndex(npcs, npcsObserver, true);
    const rewardsMap = ItemTemplateIndex.lastIndex(rewards, rewardsObserver, true);
    const itemsMap = ItemTemplateIndex.lastIndex(items, itemsObserver, true);
    const skillsMap = ItemTemplateIndex.lastIndex(skills, skillsObserver, true);
    const d = dep;
    if (currentState && d
        && d.npcs === npcs && d.npcsLen === npcs.length && d.rewards === rewards && d.rewardsLen === rewards.length
        && d.items === items && d.itemsLen === items.length && d.skills === skills && d.skillsLen === skills.length
        && d.npcsMap === npcsMap && d.rewardsMap === rewardsMap && d.itemsMap === itemsMap && d.skillsMap === skillsMap
        && d.exp === experience && d.expLen === experience.length
        && Object.is(d.rawRevHp, rawRevHp) && d.revHpLen === revHpLen && d.revHpSig === revHpSig
        && Object.is(d.rawRevMp, rawRevMp) && d.revMpLen === revMpLen && d.revMpSig === revMpSig
        && d.ct === classTemplates && d.ctLen === classTemplates.length
        && d.st === skillTree && d.stLen === skillTree.length
        && d.h0 === Rules.resolve && d.h1 === Rules.resolveCached
        && d.h2 === HuntingTargetPolicy.canHunt && d.h3 === RaidSafety.isProtectedRaidEntity
        && d.h4 === NpcSkills.combatSkillsFor && d.h5 === NpcSkills.templateMaxHpMultiplierFor
        && d.h6 === NpcCombatChoice.aiTypeFor && d.h7 === ColdCombatProfile.npcCombatStats
        && d.h8 === ClassProgression.coldLineage && d.h9 === ClassProgression.mergedSkillTrees) {
        return currentState;
    }

    const mod = requireWorldAddon();
    const revHp = packRevCurve(rawRevHp);
    const revMp = packRevCurve(rawRevMp);
    const hooks = [
        Rules.resolve, Rules.resolveCached, HuntingTargetPolicy.canHunt, RaidSafety.isProtectedRaidEntity,
        NpcSkills.combatSkillsFor, NpcSkills.templateMaxHpMultiplierFor, NpcCombatChoice.aiTypeFor,
        ColdCombatProfile.npcCombatStats, ClassProgression.coldLineage, ClassProgression.mergedSkillTrees
    ];
    const fp = computeFingerprint(
        items, rewards, npcs, skills, experience,
        CLASS_VITALS, revHp, revMp, classTemplates, skillTree, hooks
    );
    const hasWorldData = items.length > 0 || npcs.length > 0 || classTemplates.length > 0;
    const isUnmodifiedBoot = !everInitialized && hasWorldData;

    let world = isUnmodifiedBoot ? mod.tryAttachSharedWorldData(fp.lo, fp.hi) : null;
    if (!world) {
        const characterTables = packCharacterTables(
            m, CLASS_VITALS, revHp, revMp, classTemplates, skillTree, skills
        );
        world = buildNativeWorldData(mod, fp, isUnmodifiedBoot, items, rewards, npcs, experience, characterTables);
    }

    if (hasWorldData) everInitialized = true;
    worldEpoch++;
    dep = {
        npcs, npcsLen: npcs.length, rewards, rewardsLen: rewards.length,
        items, itemsLen: items.length, skills, skillsLen: skills.length,
        npcsMap, rewardsMap, itemsMap, skillsMap, exp: experience, expLen: experience.length,
        rawRevHp, revHpLen, revHpSig, rawRevMp, revMpLen, revMpSig,
        ct: classTemplates, ctLen: classTemplates.length, st: skillTree, stLen: skillTree.length,
        h0: hooks[0], h1: hooks[1], h2: hooks[2], h3: hooks[3], h4: hooks[4],
        h5: hooks[5], h6: hooks[6], h7: hooks[7], h8: hooks[8], h9: hooks[9]
    };

    const npcCatalog = mod.NativeNpcCatalog.fromWorldData(world);
    const coldWorld = new mod.NativeColdWorld(world);
    const state = {
        world,
        npcCatalog,
        coldWorld,
        NativeColdBotSkills: mod.NativeColdBotSkills,
        runSoloFight: mod.runSoloFight,
        runColdFlee: mod.runColdFlee,
        npcRowsMap: npcsMap,
        epoch: worldEpoch,
        instanceId: world.instanceId(),
        ensureNpc: sid => ensureNpc(state, sid),
        ensureNpcs: sids => ensureNpcs(state, sids),
        ensureNpcCold: sid => ensureNpcCold(state, sid),
        computeSpotUpperStats: packed => computeSpotUpperStats(state, packed),
        treePassives: (classId, level) => world.treePassives(toTreeClassId(classId), Number(level) || 0),
        treeSkillLevel: (classId, level, skillId) => world.treeSkillLevel(toTreeClassId(classId), Number(level) || 0, toStrictU32(skillId))
    };
    currentState = state;
    return state;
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
    CHOICE_AI_CODE,
    RESIST_STAT_CODE,
    current,
    getEpoch,
    resetState,
    ensureNpc,
    ensureNpcs,
    ensureNpcCold,
    withNpcScratch,
    packNpcView,
    packNpcIntoBufs,
    computeSpotUpperStats
};
