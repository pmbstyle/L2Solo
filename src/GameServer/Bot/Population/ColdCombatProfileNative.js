'use strict';

// Required native Rust (`l2-napi` -> `l2-stat-core`, calling Lean-4-verified
// `l2-stat-verified` integer clamps and bitmask requirement checks) engine
// for unified hot (`EffectStats`) and cold (`ColdCombatProfile`) stat
// accumulation and `numbersPass`:
//   - `numbersPass` (returns `{ profile, terms }` in one Rust pass)
//   - `profileNumbers`
//   - `evalProfileCombatStats` (used by `BotTargetMatchupNative.getCompiledSet`)
//   - `evalColdProfileStats` (used by `ColdCombatProfile`, `ColdRest`, `RaidCombatAssessment`)
//   - `evalHotActorStats` (used by `EffectStats` across `Attack`, `CalculateStats`, `Npc`, `Automation`)
//
// C4 class vitals (`class-vitals.json`) and resolved passive skills
// (`C4SkillRules.resolveCached`) are registered lazily once per thread into a
// per-thread `NativeStatCatalog` owned by Rust. Pure worker-safe module: zero
// Database / World / BotManager / Network / EffectStore imports.

const NativeAddon = require('../../../NativeAddon');
const WorldDataNative = require('../../WorldDataNative');

const MAX_DYNAMIC_STATS = 2048;
const MAX_PASSIVES_PER_CALL = 1024;
const MAX_EFFECT_BLOCKS_PER_CALL = 1024;
const MAX_SITUATIONAL_BLOCKS_PER_CALL = 1024;
const MAX_DELTAS_PER_BLOCK = 128;
const NUMBERS_PASS_OUT_LEN = 20;
const NUMBERS_PASS_TERMS_LEN = 31;
const NUMBERS_PASS_FULL_LEN = NUMBERS_PASS_OUT_LEN + NUMBERS_PASS_TERMS_LEN;
const COMBAT_STATS_LEN = 24;
const FORMULA_POWER_TERMS_LEN = 29;
const FORMULA_POWER_OUT_LEN = 12;
const REST_DECISION_OUT_LEN = 7;
const REGEN_TICK_SECONDS = 3;
const UNKNOWN_CLASS_SENTINEL = 0xFFFFFFFF;
const GUARD_U32_STRIDE = 8;
const BLOCK_U32_STRIDE = 10;
const SIT_BLOCK_U32_STRIDE = 11;
const MAX_CANONICAL_SEMANTIC_HANDLES = 32768;

const COND_ALWAYS_FALSE = 1;
const COND_REQ_SEATED_TRUE = 2;
const COND_REQ_SEATED_FALSE = 4;
const COND_REQ_NIGHT_TRUE = 8;
const COND_REQ_NIGHT_FALSE = 16;
const COND_REQ_MOVING_TRUE = 32;
const COND_REQ_MOVING_FALSE = 64;
const COND_REQ_WALKING_TRUE = 128;
const COND_REQ_WALKING_FALSE = 256;
const COND_REQ_HP_PCT_AT_MOST = 512;

const WATCH_SEATED = 1;
const WATCH_NIGHT = 2;
const WATCH_MOVING = 4;
const WATCH_WALKING = 8;
const WATCH_HP = 16;
const WATCH_ALL_COND = WATCH_SEATED | WATCH_NIGHT | WATCH_MOVING | WATCH_WALKING | WATCH_HP;

const POS_FRONT = 1;
const POS_SIDE = 2;
const POS_BEHIND = 3;

const NATIVE_STAT_SNAPSHOT = Symbol('native_stat_snapshot');

// Exact fixed stat ID mapping matching `crates/l2-stat-core/src/lib.rs` (0..68).
// Null-prototype object avoids matching `Object.prototype` keys (`toString`, `valueOf`, `constructor`).
const FIXED_STAT_ID = Object.freeze(Object.assign(Object.create(null), {
    STR: 0,
    DEX: 1,
    CON: 2,
    INT: 3,
    WIT: 4,
    MEN: 5,
    STRMul: 6,
    DEXMul: 7,
    CONMul: 8,
    INTMul: 9,
    WITMul: 10,
    MENMul: 11,
    pAtkMul: 12,
    pAtkAdd: 13,
    mAtkMul: 14,
    mAtkAdd: 15,
    pDefMul: 16,
    pDefAdd: 17,
    mDefMul: 18,
    mDefAdd: 19,
    maxHpMul: 20,
    maxHpAdd: 21,
    maxMpMul: 22,
    maxMpAdd: 23,
    maxCpMul: 24,
    maxCpAdd: 25,
    regCp: 26,
    pAtkSpdMul: 27,
    castSpdMul: 28,
    pAccuracyCombatAdd: 29,
    pEvasionRateAdd: 30,
    pEvasionMul: 31,
    pCritRateMul: 32,
    pCritRateAdd: 33,
    mCritRateMul: 34,
    mCritRateAdd: 35,
    maxLoadMul: 36,
    maxLoad: 37,
    runSpdAdd: 38,
    runSpdMul: 39,
    // Combat stats 40..64 (returned by `evalCombatStats` at indices 0..24)
    pCritDamageMul: 40,
    pCritDamageAdd: 41,
    sDefMul: 42,
    sDefAdd: 43,
    rShldMul: 44,
    reflectDam: 45,
    blowRateMul: 46,
    pAtkUndeadMul: 47,
    'pAtk-animals': 48,
    'pAtk-monsters': 49,
    'pAtk-mcreatures': 50,
    'pAtk-dragons': 51,
    'pAtk-giants': 52,
    'pAtk-insects': 53,
    'pAtk-plants': 54,
    bowWpnVuln: 55,
    bluntWpnVuln: 56,
    daggerWpnVuln: 57,
    fireVuln: 58,
    waterVuln: 59,
    windVuln: 60,
    earthVuln: 61,
    holyVuln: 62,
    darkVuln: 63,
    // Cold & hot HP/MP regeneration terms 64..68
    regHp: 64,
    regHpAdd: 65,
    regMp: 66,
    regMpAdd: 67
}));

const PASSIVE_UNSUPPORTED = Symbol('passive_unsupported');
const PASSIVE_EMPTY = Symbol('passive_empty');
const EMPTY_OPTS = Object.freeze({});
const EMPTY_F64 = new Float64Array(0);
const EMPTY_U8 = new Uint8Array(0);
const EMPTY_U16 = new Uint16Array(0);
const EMPTY_U32 = new Uint32Array(0);
const HAS_OWN = Object.prototype.hasOwnProperty;

const number = (value, fallback = 0) => {
    const resolved = Number(value);
    return Number.isFinite(resolved) ? resolved : fallback;
};
const toClassId = (value) => {
    if (value === null || value === undefined || value === '') return UNKNOWN_CLASS_SENTINEL;
    const n = Number(value);
    return Number.isInteger(n) && n >= 0 && n < 0xFFFFFFFF ? n >>> 0 : UNKNOWN_CLASS_SENTINEL;
};

let modCache = null;
function mods() {
    if (modCache) return modCache;
    modCache = {
        C4SkillRules: invoke('GameServer/Skills/C4SkillRules'),
        SkillRequirements: invoke('GameServer/Skills/SkillRequirements'),
        WeaponMask: invoke('GameServer/Skills/WeaponMask'),
        GameTime: invoke('GameServer/World/GameTime'),
        BuffCatalog: invoke('GameServer/Effects/BuffCatalog')
    };
    return modCache;
}

const requireStatAddon = NativeAddon.createRequiredLoader(['NativeStatCatalog']);

function loadNativeAddon() {
    return requireStatAddon();
}

function createStatNameTable() {
    return Object.assign(Object.create(null), FIXED_STAT_ID);
}

// Per-thread catalog state backed zero-copy by process-shared `StaticWorldData`.
let currentCatalogEpoch = 0;
let catalog = null;
let lastWorldEpoch = -1;
let lastWorldState = null;
let statNameToId = createStatNameTable();
let nextDynamicStatId = 68;
let registeredPassives = new Map(); // (selfId * 65536 + level) -> { status, semantic, watchedCondMask, watchedGearMask }
let registeredCanonicalSemantics = new WeakMap(); // semantic -> { status, handle, level, watchedCondMask, watchedGearMask }
let nextCanonicalSemanticHandle = 1;
const CANONICAL_HANDLE_RESET_THRESHOLD = MAX_CANONICAL_SEMANTIC_HANDLES - MAX_PASSIVES_PER_CALL;
let lastSkillResolveFn = null;
let lastSkillResolveCachedFn = null;
let weaponKindBits = new Map();
let armorKindBits = new Map();
let setKindBits = new Map();

function resetLocalCatalog() {
    currentCatalogEpoch += 1;
    catalog = null;
    lastWorldEpoch = -1;
    lastWorldState = null;
    statNameToId = createStatNameTable();
    nextDynamicStatId = 68;
    registeredPassives = new Map();
    registeredCanonicalSemantics = new WeakMap();
    nextCanonicalSemanticHandle = 1;
    lastSkillResolveFn = null;
    lastSkillResolveCachedFn = null;
    weaponKindBits = new Map();
    armorKindBits = new Map();
    setKindBits = new Map();
}

function syncSkillRulePatchEpoch(m) {
    const rules = m.C4SkillRules;
    const resolveFn = rules.resolve;
    const resolveCachedFn = rules.resolveCached;
    if (lastSkillResolveFn !== resolveFn || lastSkillResolveCachedFn !== resolveCachedFn) {
        if (lastSkillResolveFn !== null || lastSkillResolveCachedFn !== null) {
            resetLocalCatalog();
        }
        lastSkillResolveFn = resolveFn;
        lastSkillResolveCachedFn = resolveCachedFn;
    }
}

function catalogEpoch() {
    if (modCache) syncSkillRulePatchEpoch(modCache);
    return currentCatalogEpoch;
}

function resetCatalogState() {
    resetLocalCatalog();
    WorldDataNative.resetState();
}

function internStatId(name) {
    const existing = statNameToId[name];
    if (existing !== undefined) return existing;
    if (nextDynamicStatId >= MAX_DYNAMIC_STATS) return -1;
    const id = nextDynamicStatId;
    nextDynamicStatId += 1;
    statNameToId[name] = id;
    return id;
}

function lookupStatId(name) {
    const id = statNameToId[name];
    return id === undefined ? -1 : id;
}

function kindBit(map, kind, allocate) {
    const existing = map.get(kind);
    if (existing !== undefined) return existing;
    if (!allocate) return 0;
    if (map.size >= 32) return -1;
    const bit = (1 << map.size) >>> 0;
    map.set(kind, bit);
    return bit;
}

function guardWatchedCond(condFlags) {
    let mask = 0;
    if ((condFlags & (COND_REQ_SEATED_TRUE | COND_REQ_SEATED_FALSE)) !== 0) mask |= WATCH_SEATED;
    if ((condFlags & (COND_REQ_NIGHT_TRUE | COND_REQ_NIGHT_FALSE)) !== 0) mask |= WATCH_NIGHT;
    if ((condFlags & (COND_REQ_MOVING_TRUE | COND_REQ_MOVING_FALSE)) !== 0) mask |= WATCH_MOVING;
    if ((condFlags & (COND_REQ_WALKING_TRUE | COND_REQ_WALKING_FALSE)) !== 0) mask |= WATCH_WALKING;
    if ((condFlags & COND_REQ_HP_PCT_AT_MOST) !== 0) mask |= WATCH_HP;
    return mask;
}

function encodeGuardInto(buf, off, hpBuf, hpIdx, requires, condition) {
    let condFlags = 0;
    let hpPct = 0;
    if (condition) {
        if (condition.actorHpPercentAtMost !== undefined) {
            condFlags |= COND_REQ_HP_PCT_AT_MOST;
            hpPct = Number(condition.actorHpPercentAtMost);
        }
        if (condition.moving !== undefined) {
            if (condition.moving === true) condFlags |= COND_REQ_MOVING_TRUE;
            else if (condition.moving === false) condFlags |= COND_REQ_MOVING_FALSE;
            else condFlags |= COND_ALWAYS_FALSE;
        }
        if (condition.walking !== undefined) {
            if (condition.walking === true) condFlags |= COND_REQ_WALKING_TRUE;
            else if (condition.walking === false) condFlags |= COND_REQ_WALKING_FALSE;
            else condFlags |= COND_ALWAYS_FALSE;
        }
        if (condition.seated !== undefined) {
            if (condition.seated === true) condFlags |= COND_REQ_SEATED_TRUE;
            else if (condition.seated === false) condFlags |= COND_REQ_SEATED_FALSE;
            else condFlags |= COND_ALWAYS_FALSE;
        }
        if (condition.night !== undefined) {
            if (condition.night === true) condFlags |= COND_REQ_NIGHT_TRUE;
            else if (condition.night === false) condFlags |= COND_REQ_NIGHT_FALSE;
            else condFlags |= COND_ALWAYS_FALSE;
        }
    }

    let reqFlags = 0;
    let reqWeapon = 0;
    let reqArmorAll = 0;
    let reqArmorAny = 0;
    let exclArmor = 0;
    let reqSet = 0;
    let exclSet = 0;

    if (requires) {
        if (requires.weaponKinds) {
            if (!Array.isArray(requires.weaponKinds)) return false;
            reqFlags |= 1;
            for (let i = 0; i < requires.weaponKinds.length; i++) {
                const b = kindBit(weaponKindBits, requires.weaponKinds[i], true);
                if (b < 0) return false;
                reqWeapon = (reqWeapon | b) >>> 0;
            }
        }
        if (requires.armorKind) {
            reqFlags |= 2;
            const b = kindBit(armorKindBits, requires.armorKind, true);
            if (b < 0) return false;
            reqArmorAll = (reqArmorAll | b) >>> 0;
        }
        if (requires.armorKinds) {
            if (!Array.isArray(requires.armorKinds)) return false;
            reqFlags |= 4;
            for (let i = 0; i < requires.armorKinds.length; i++) {
                const b = kindBit(armorKindBits, requires.armorKinds[i], true);
                if (b < 0) return false;
                reqArmorAny = (reqArmorAny | b) >>> 0;
            }
        }
        if (requires.excludedArmorKinds) {
            if (!Array.isArray(requires.excludedArmorKinds)) return false;
            reqFlags |= 8;
            for (let i = 0; i < requires.excludedArmorKinds.length; i++) {
                const b = kindBit(armorKindBits, requires.excludedArmorKinds[i], true);
                if (b < 0) return false;
                exclArmor = (exclArmor | b) >>> 0;
            }
        }
        if (requires.armorSetKind) {
            reqFlags |= 16;
            const b = kindBit(setKindBits, requires.armorSetKind, true);
            if (b < 0) return false;
            reqSet = (reqSet | b) >>> 0;
        }
        if (requires.excludedArmorSetKinds) {
            if (!Array.isArray(requires.excludedArmorSetKinds)) return false;
            reqFlags |= 32;
            for (let i = 0; i < requires.excludedArmorSetKinds.length; i++) {
                const b = kindBit(setKindBits, requires.excludedArmorSetKinds[i], true);
                if (b < 0) return false;
                exclSet = (exclSet | b) >>> 0;
            }
        }
        if (requires.shield) {
            reqFlags |= 64;
        }
    }

    buf[off] = condFlags;
    buf[off + 1] = reqFlags;
    buf[off + 2] = reqWeapon;
    buf[off + 3] = reqArmorAll;
    buf[off + 4] = reqArmorAny;
    buf[off + 5] = exclArmor;
    buf[off + 6] = reqSet;
    buf[off + 7] = exclSet;
    if (hpBuf) hpBuf[hpIdx] = hpPct;
    return true;
}

function ensureCatalog(m) {
    syncSkillRulePatchEpoch(m);
    const worldState = WorldDataNative.current();
    if (!catalog || worldState.epoch !== lastWorldEpoch) {
        if (catalog) resetLocalCatalog();
        const mod = requireStatAddon();
        catalog = mod.NativeStatCatalog.fromWorldData(worldState.world);
        lastWorldEpoch = worldState.epoch;
        lastSkillResolveFn = m.C4SkillRules.resolve;
        lastSkillResolveCachedFn = m.C4SkillRules.resolveCached;
    }
    lastWorldState = worldState;
    return catalog;
}

// Reusable scratch buffers for passive registration and eval calls (guarded by busy flags).
let regScratchBusy = false;
const regTopGuardBuf = new Uint32Array(GUARD_U32_STRIDE);
const regTopHpBuf = new Float64Array(1);
const regTmpGuardBuf = new Uint32Array(GUARD_U32_STRIDE);
const regTmpHpBuf = new Float64Array(1);
let regCondBlocksBuf = new Uint32Array(16 * BLOCK_U32_STRIDE);
let regCondHpBuf = new Float64Array(16);
let regDeltaIdsBuf = new Uint16Array(64);
let regDeltaValsBuf = new Float64Array(64);

let evalScratchBusy = false;
const evalGearBuf = new Uint32Array(3);
const evalTmpGuardBuf = new Uint32Array(GUARD_U32_STRIDE);
const evalTmpHpBuf = new Float64Array(1);
const evalBaseBuf = new Float64Array(6);
const evalRawBuf = new Float64Array(10);
const evalNumbersOutBuf = new Float64Array(NUMBERS_PASS_OUT_LEN);
const evalNumbersFullOutBuf = new Float64Array(NUMBERS_PASS_FULL_LEN);
const evalPowerStatsBuf = new Float64Array(6);
const evalPowerEquipBuf = new Float64Array(8);
const evalPowerTermsBuf = new Float64Array(FORMULA_POWER_TERMS_LEN);
const evalPowerOutBuf = new Float64Array(FORMULA_POWER_OUT_LEN);
const evalRestOutBuf = new Float64Array(REST_DECISION_OUT_LEN);
const evalPassiveIdsBuf = new Uint32Array(MAX_PASSIVES_PER_CALL);
const evalPassiveLevelsBuf = new Uint32Array(MAX_PASSIVES_PER_CALL);
let evalEffBlocksBuf = new Uint32Array(32 * BLOCK_U32_STRIDE);
let evalEffHpBuf = new Float64Array(32);
let evalEffDeltaIdsBuf = new Uint16Array(128);
let evalEffDeltaValsBuf = new Float64Array(128);
let evalSitBlocksBuf = new Uint32Array(8 * SIT_BLOCK_U32_STRIDE);
let evalSitDeltaIdsBuf = new Uint16Array(32);
let evalSitDeltaValsBuf = new Float64Array(32);
let evalOutStatIdsBuf = new Uint16Array(256);
let evalOutAddsBuf = new Float64Array(256);
let evalOutMulsBuf = new Float64Array(256);
let evalOutSitPosBuf = new Uint8Array(64);
let evalOutSitIdsBuf = new Uint16Array(64);
let evalOutSitMulsBuf = new Float64Array(64);
const evalOutMetaBuf = new Uint32Array(4);

function appendStatsDeltas(stats, deltaIds, deltaVals, count, grow, fixedOnly) {
    if (!stats || typeof stats !== 'object') return { count, ids: deltaIds, vals: deltaVals, overflow: false };
    for (const k in stats) {
        if (!HAS_OWN.call(stats, k)) continue;
        const raw = stats[k];
        if (raw === undefined) continue;
        const val = Number(raw);
        if (!Number.isFinite(val)) continue;
        const sid = fixedOnly ? FIXED_STAT_ID[k] : internStatId(k);
        if (typeof sid !== 'number' || sid < 0) {
            if (!fixedOnly) return { count, ids: deltaIds, vals: deltaVals, overflow: true };
            continue;
        }
        if (count >= deltaIds.length) {
            const next = grow(count + 1);
            deltaIds = next.ids;
            deltaVals = next.vals;
        }
        deltaIds[count] = sid;
        deltaVals[count] = val;
        count++;
    }
    return { count, ids: deltaIds, vals: deltaVals, overflow: false };
}

function registerSemanticPassive(cat, slotSelfId, slotLevel, semantic) {
    if (!semantic || typeof semantic !== 'object') {
        return { status: PASSIVE_EMPTY, semantic, watchedCondMask: 0, watchedGearMask: 0 };
    }

    const useLocal = regScratchBusy;
    if (!useLocal) regScratchBusy = true;
    try {
        const topBuf = useLocal ? new Uint32Array(GUARD_U32_STRIDE) : regTopGuardBuf;
        const topHp = useLocal ? new Float64Array(1) : regTopHpBuf;
        if (!encodeGuardInto(topBuf, 0, topHp, 0, semantic.requires, semantic.condition)) {
            return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
        }
        let watchedCondMask = guardWatchedCond(topBuf[0]);
        let watchedGearMask = topBuf[1];

        const condList = Array.isArray(semantic.conditionalStats) ? semantic.conditionalStats : [];
        const hasTopGuard = Boolean(semantic.requires || semantic.condition);
        if (hasTopGuard) {
            for (let i = 0; i < condList.length; i++) {
                if (condList[i]?.condition && condList[i].condition.actorHpPercentAtMost !== undefined) {
                    return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
                }
            }
        }
        let condBuf = useLocal ? new Uint32Array(Math.max(1, condList.length) * BLOCK_U32_STRIDE) : regCondBlocksBuf;
        let condHp = useLocal ? new Float64Array(Math.max(1, condList.length)) : regCondHpBuf;
        const growCond = (need) => {
            const cap = Math.max(need, (condBuf.length / BLOCK_U32_STRIDE) * 2, 16);
            const nb = new Uint32Array(cap * BLOCK_U32_STRIDE);
            const nh = new Float64Array(cap);
            nb.set(condBuf);
            nh.set(condHp);
            condBuf = nb;
            condHp = nh;
            if (!useLocal) {
                regCondBlocksBuf = nb;
                regCondHpBuf = nh;
            }
        };

        let dIds = useLocal ? new Uint16Array(64) : regDeltaIdsBuf;
        let dVals = useLocal ? new Float64Array(64) : regDeltaValsBuf;
        const grow = (need) => {
            const cap = Math.max(need, dIds.length * 2);
            const ni = new Uint16Array(cap);
            const nv = new Float64Array(cap);
            ni.set(dIds);
            nv.set(dVals);
            dIds = ni;
            dVals = nv;
            if (!useLocal) {
                regDeltaIdsBuf = ni;
                regDeltaValsBuf = nv;
            }
            return { ids: ni, vals: nv };
        };

        let dCount = 0;
        let nCond = 0;

        if (semantic.stats) {
            const r = appendStatsDeltas(semantic.stats, dIds, dVals, dCount, grow, false);
            if (r.overflow) {
                return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
            }
            dCount = r.count;
            dIds = r.ids;
            dVals = r.vals;
        }
        // If base stats exceed MAX_DELTAS_PER_BLOCK, spill extra chunks into unconditional conditionalBlocks.
        const nBase = Math.min(dCount, MAX_DELTAS_PER_BLOCK);
        for (let spill = nBase; spill < dCount; spill += MAX_DELTAS_PER_BLOCK) {
            const chunkLen = Math.min(MAX_DELTAS_PER_BLOCK, dCount - spill);
            if (nCond >= MAX_EFFECT_BLOCKS_PER_CALL) {
                return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
            }
            if ((nCond + 1) * BLOCK_U32_STRIDE > condBuf.length) growCond(nCond + 1);
            const off = nCond * BLOCK_U32_STRIDE;
            condBuf.fill(0, off, off + GUARD_U32_STRIDE);
            condHp[nCond] = 0;
            condBuf[off + 8] = spill;
            condBuf[off + 9] = chunkLen;
            nCond++;
        }

        const tmpGuard = useLocal ? new Uint32Array(GUARD_U32_STRIDE) : regTmpGuardBuf;
        const tmpHp = useLocal ? new Float64Array(1) : regTmpHpBuf;
        for (let b = 0; b < condList.length; b++) {
            const entry = condList[b];
            if (!encodeGuardInto(tmpGuard, 0, tmpHp, 0, entry?.requires, entry?.condition)) {
                return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
            }
            watchedCondMask |= guardWatchedCond(tmpGuard[0]);
            watchedGearMask |= tmpGuard[1];
            const start = dCount;
            if (entry?.stats) {
                const r = appendStatsDeltas(entry.stats, dIds, dVals, dCount, grow, false);
                if (r.overflow) {
                    return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
                }
                dCount = r.count;
                dIds = r.ids;
                dVals = r.vals;
            }
            const totalLen = dCount - start;
            if (totalLen === 0) {
                // Still record an empty conditional block if guard watches conditions/gear,
                // so standalone Rust callers report exact watched masks.
                if (tmpGuard[0] !== 0 || tmpGuard[1] !== 0) {
                    if (nCond >= MAX_EFFECT_BLOCKS_PER_CALL) {
                        return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
                    }
                    if ((nCond + 1) * BLOCK_U32_STRIDE > condBuf.length) growCond(nCond + 1);
                    const off = nCond * BLOCK_U32_STRIDE;
                    condBuf.set(tmpGuard, off);
                    condHp[nCond] = tmpHp[0];
                    condBuf[off + 8] = start;
                    condBuf[off + 9] = 0;
                    nCond++;
                }
                continue;
            }
            for (let pos = start; pos < dCount; pos += MAX_DELTAS_PER_BLOCK) {
                const chunkLen = Math.min(MAX_DELTAS_PER_BLOCK, dCount - pos);
                if (nCond >= MAX_EFFECT_BLOCKS_PER_CALL) {
                    return { status: PASSIVE_UNSUPPORTED, semantic, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
                }
                if ((nCond + 1) * BLOCK_U32_STRIDE > condBuf.length) growCond(nCond + 1);
                const off = nCond * BLOCK_U32_STRIDE;
                condBuf.set(tmpGuard, off);
                condHp[nCond] = tmpHp[0];
                condBuf[off + 8] = pos;
                condBuf[off + 9] = chunkLen;
                nCond++;
            }
        }

        if (nBase === 0 && nCond === 0 && watchedCondMask === 0 && watchedGearMask === 0) {
            return { status: PASSIVE_EMPTY, semantic, watchedCondMask: 0, watchedGearMask: 0 };
        }

        cat.registerPassive(slotSelfId, slotLevel, topBuf, topHp[0], nBase, nCond, condBuf, condHp, dIds, dVals);
        return { status: true, semantic, watchedCondMask, watchedGearMask };
    } finally {
        if (!useLocal) regScratchBusy = false;
    }
}

function ensurePassiveRegistered(m, cat, selfId, level) {
    const key = selfId * 65536 + level;
    const held = registeredPassives.get(key);
    if (held !== undefined) return held;

    const semantic = m.C4SkillRules.resolveCached({ selfId, level });
    const entry = registerSemanticPassive(cat, selfId, level, semantic);
    registeredPassives.set(key, entry);
    return entry;
}

function ensureCanonicalSemanticRegistered(cat, semantic) {
    const held = registeredCanonicalSemantics.get(semantic);
    if (held !== undefined) return held;
    if (nextCanonicalSemanticHandle >= MAX_CANONICAL_SEMANTIC_HANDLES) {
        return { status: PASSIVE_UNSUPPORTED, handle: 0, watchedCondMask: WATCH_ALL_COND, watchedGearMask: 127 };
    }
    const handle = nextCanonicalSemanticHandle;
    const slotSelfId = (0x80000000 | handle) >>> 0;
    const entry = registerSemanticPassive(cat, slotSelfId, 0, semantic);
    const wrapped = {
        status: entry.status,
        handle: entry.status === true ? slotSelfId : 0,
        level: 0,
        watchedCondMask: entry.watchedCondMask,
        watchedGearMask: entry.watchedGearMask
    };
    if (entry.status === true) nextCanonicalSemanticHandle += 1;
    registeredCanonicalSemantics.set(semantic, wrapped);
    return wrapped;
}

function resolveEffectStats(m, effect) {
    const structured = effect.stats;
    if (structured && typeof structured === 'object') {
        for (const k in structured) {
            if (HAS_OWN.call(structured, k)) return structured;
        }
    }
    const legacy = m.BuffCatalog.byTypeOrKey(effect.key)
        || Object.values(m.BuffCatalog.ALL_BUFFS || {}).find((buff) => Number(buff.id) === Number(effect.id));
    return legacy?.stats || structured || null;
}

function encodeGear(equipment, gearBuf) {
    const wKind = equipment.weaponKind || '';
    const sKind = equipment.setKind || '';
    let armorMask = 0;
    const armorKinds = equipment.armorKinds;
    if (Array.isArray(armorKinds)) {
        for (let i = 0; i < armorKinds.length; i++) {
            armorMask = (armorMask | kindBit(armorKindBits, armorKinds[i], false)) >>> 0;
        }
    }
    gearBuf[0] = kindBit(weaponKindBits, wKind, false);
    gearBuf[1] = armorMask;
    gearBuf[2] = kindBit(setKindBits, sKind, false);
}

function pushChunkedBlocks(blkBuf, hpBuf, nBlocks, growBlocks, guardBuf, hpPct, start, end) {
    for (let pos = start; pos < end; pos += MAX_DELTAS_PER_BLOCK) {
        if (nBlocks >= MAX_EFFECT_BLOCKS_PER_CALL) return -1;
        if ((nBlocks + 1) * BLOCK_U32_STRIDE > blkBuf.length) {
            const grown = growBlocks(nBlocks + 1);
            blkBuf = grown.blkBuf;
            hpBuf = grown.hpBuf;
        }
        const off = nBlocks * BLOCK_U32_STRIDE;
        if (guardBuf) {
            blkBuf.set(guardBuf, off);
        } else {
            blkBuf.fill(0, off, off + GUARD_U32_STRIDE);
        }
        hpBuf[nBlocks] = hpPct;
        blkBuf[off + 8] = pos;
        blkBuf[off + 9] = Math.min(MAX_DELTAS_PER_BLOCK, end - pos);
        nBlocks++;
    }
    return { nBlocks, blkBuf, hpBuf };
}

function createEvalScratch(useLocal, withSit) {
    const s = {
        blkBuf: useLocal ? new Uint32Array(32 * BLOCK_U32_STRIDE) : evalEffBlocksBuf,
        hpBuf: useLocal ? new Float64Array(32) : evalEffHpBuf,
        dIds: useLocal ? new Uint16Array(128) : evalEffDeltaIdsBuf,
        dVals: useLocal ? new Float64Array(128) : evalEffDeltaValsBuf,
        sitBuf: withSit ? (useLocal ? new Uint32Array(8 * SIT_BLOCK_U32_STRIDE) : evalSitBlocksBuf) : null,
        sitDIds: withSit ? (useLocal ? new Uint16Array(32) : evalSitDeltaIdsBuf) : null,
        sitDVals: withSit ? (useLocal ? new Float64Array(32) : evalSitDeltaValsBuf) : null,
        nBlocks: 0,
        dCount: 0,
        nSitBlocks: 0,
        sitDCount: 0
    };
    const growBlocks = (need) => {
        const cap = Math.max(need, (s.blkBuf.length / BLOCK_U32_STRIDE) * 2, 32);
        const nb = new Uint32Array(cap * BLOCK_U32_STRIDE), nh = new Float64Array(cap);
        nb.set(s.blkBuf); nh.set(s.hpBuf);
        s.blkBuf = nb; s.hpBuf = nh;
        if (!useLocal) { evalEffBlocksBuf = nb; evalEffHpBuf = nh; }
        return { blkBuf: nb, hpBuf: nh };
    };
    const growDeltas = (need) => {
        const cap = Math.max(need, s.dIds.length * 2, 128);
        const ni = new Uint16Array(cap), nv = new Float64Array(cap);
        ni.set(s.dIds); nv.set(s.dVals);
        s.dIds = ni; s.dVals = nv;
        if (!useLocal) { evalEffDeltaIdsBuf = ni; evalEffDeltaValsBuf = nv; }
        return { ids: ni, vals: nv };
    };
    const growSitDeltas = (need) => {
        const cap = Math.max(need, s.sitDIds.length * 2, 32);
        const ni = new Uint16Array(cap), nv = new Float64Array(cap);
        ni.set(s.sitDIds); nv.set(s.sitDVals);
        s.sitDIds = ni; s.sitDVals = nv;
        if (!useLocal) { evalSitDeltaIdsBuf = ni; evalSitDeltaValsBuf = nv; }
        return { ids: ni, vals: nv };
    };
    s.pushEffect = (stats, guardBuf, hpPct, fixedOnly, throwOnErr) => {
        const start = s.dCount;
        const r = appendStatsDeltas(stats, s.dIds, s.dVals, s.dCount, growDeltas, fixedOnly);
        if (r.overflow) {
            if (throwOnErr) throw new RangeError('ColdCombatProfileNative: dynamic stat limit exceeded');
            return false;
        }
        s.dCount = r.count; s.dIds = r.ids; s.dVals = r.vals;
        if (s.dCount > start) {
            const pushed = pushChunkedBlocks(s.blkBuf, s.hpBuf, s.nBlocks, growBlocks, guardBuf, hpPct, start, s.dCount);
            if (pushed === -1) {
                if (throwOnErr) throw new RangeError('ColdCombatProfileNative: effect block limit exceeded');
                return false;
            }
            s.nBlocks = pushed.nBlocks; s.blkBuf = pushed.blkBuf; s.hpBuf = pushed.hpBuf;
        }
        return true;
    };
    s.pushSit = (posCode, stats, guardBuf) => {
        const start = s.sitDCount;
        const r = appendStatsDeltas(stats, s.sitDIds, s.sitDVals, s.sitDCount, growSitDeltas, false);
        if (r.overflow) throw new RangeError('ColdCombatProfileNative: dynamic stat limit exceeded');
        s.sitDCount = r.count; s.sitDIds = r.ids; s.sitDVals = r.vals;
        for (let pos = start; pos < s.sitDCount; pos += MAX_DELTAS_PER_BLOCK) {
            if (s.nSitBlocks >= MAX_SITUATIONAL_BLOCKS_PER_CALL) {
                throw new RangeError('ColdCombatProfileNative: situational block limit exceeded');
            }
            if ((s.nSitBlocks + 1) * SIT_BLOCK_U32_STRIDE > s.sitBuf.length) {
                const cap = Math.max(s.nSitBlocks + 1, (s.sitBuf.length / SIT_BLOCK_U32_STRIDE) * 2, 8);
                const nb = new Uint32Array(cap * SIT_BLOCK_U32_STRIDE);
                nb.set(s.sitBuf);
                s.sitBuf = nb;
                if (!useLocal) evalSitBlocksBuf = nb;
            }
            const off = s.nSitBlocks * SIT_BLOCK_U32_STRIDE;
            s.sitBuf[off] = posCode;
            if (guardBuf) s.sitBuf.set(guardBuf, off + 1);
            else s.sitBuf.fill(0, off + 1, off + 1 + GUARD_U32_STRIDE);
            s.sitBuf[off + 9] = pos;
            s.sitBuf[off + 10] = Math.min(MAX_DELTAS_PER_BLOCK, s.sitDCount - pos);
            s.nSitBlocks++;
        }
    };
    return s;
}

function packColdEffectsAndPassives(
    m, cat, equipment, effects, skills, timestamp, seated, isNight,
    useLocal, pIds, pLevels, fixedOnly
) {
    // 1. Pack & register passives first (so any new weapon/armor/set kinds get bits BEFORE gear encoding).
    let nPassives = 0;
    let extraPassiveBlocks = null;
    if (Array.isArray(skills)) {
        for (let i = 0; i < skills.length; i++) {
            const sk = skills[i];
            if (!sk || !sk.passive) continue;
            const sid = Number(sk.selfId);
            const lv = Number(sk.level);
            if (!Number.isInteger(sid) || sid < 0 || sid > 0x7FFFFFFF
                || !Number.isInteger(lv) || lv < 0 || lv > 0xFFFF) {
                const semantic = m.C4SkillRules.resolveCached({ selfId: sk.selfId, level: sk.level });
                if (semantic && typeof semantic === 'object') {
                    if (!extraPassiveBlocks) extraPassiveBlocks = [];
                    extraPassiveBlocks.push(semantic);
                }
                continue;
            }
            const entry = ensurePassiveRegistered(m, cat, sid, lv);
            if (entry.status === PASSIVE_EMPTY) continue;
            if (entry.status === PASSIVE_UNSUPPORTED) {
                const semantic = m.C4SkillRules.resolveCached({ selfId: sid, level: lv });
                if (semantic && typeof semantic === 'object') {
                    if (!extraPassiveBlocks) extraPassiveBlocks = [];
                    extraPassiveBlocks.push(semantic);
                }
                continue;
            }
            if (nPassives >= MAX_PASSIVES_PER_CALL) return null;
            pIds[nPassives] = sid;
            pLevels[nPassives] = lv;
            nPassives++;
        }
    }

    // 2. Pack active effects (in exact `ColdCombatProfile.statSources` order).
    const sc = createEvalScratch(useLocal, false);
    let lazyGear = null;
    let lazySituation = null;
    const ensureLazy = () => {
        if (!lazyGear) {
            lazyGear = {
                weaponKind: equipment.weaponKind || '',
                armorKinds: equipment.armorKinds || [],
                setKind: equipment.setKind || '',
                shield: number(equipment.shieldPDef) > 0
            };
            lazySituation = { hp: 1, maxHp: 1, moving: false, walking: false, seated, night: isNight };
        }
    };
    const tmpGuard = useLocal ? new Uint32Array(GUARD_U32_STRIDE) : evalTmpGuardBuf;
    const tmpHp = useLocal ? new Float64Array(1) : evalTmpHpBuf;

    if (Array.isArray(effects)) {
        for (let i = 0; i < effects.length; i++) {
            const effect = effects[i];
            if (!effect || effect.type === 'debuff' || effect.toggle === true) continue;
            if (effect.expiresAt && !(number(effect.expiresAt) > timestamp)) continue;

            if (effect.conditionalStats?.length) {
                if (effect.condition || effect.requires) {
                    ensureLazy();
                    if (!m.SkillRequirements.conditionMet(effect.condition, lazySituation)
                        || !m.SkillRequirements.requirementsMet(effect.requires, lazyGear)) {
                        continue;
                    }
                }
                if (effect.stats && !sc.pushEffect(effect.stats, null, 0, fixedOnly, false)) return null;
                const cList = effect.conditionalStats;
                for (let b = 0; b < cList.length; b++) {
                    const entry = cList[b];
                    if (!entry?.stats) continue;
                    let useGuard = tmpGuard;
                    let useHp = 0;
                    if (!encodeGuardInto(tmpGuard, 0, tmpHp, 0, entry.requires, entry.condition)) {
                        ensureLazy();
                        if (!m.SkillRequirements.conditionMet(entry.condition, lazySituation)
                            || !m.SkillRequirements.requirementsMet(entry.requires, lazyGear)) {
                            continue;
                        }
                        useGuard = null;
                    } else {
                        useHp = tmpHp[0];
                    }
                    if (!sc.pushEffect(entry.stats, useGuard, useHp, fixedOnly, false)) return null;
                }
            } else {
                const stats = resolveEffectStats(m, effect);
                if (stats && !sc.pushEffect(stats, null, 0, fixedOnly, false)) return null;
            }
        }
    }

    if (extraPassiveBlocks) {
        ensureLazy();
        for (let i = 0; i < extraPassiveBlocks.length; i++) {
            const statList = m.SkillRequirements.passiveStats(extraPassiveBlocks[i], lazyGear, lazySituation);
            for (let j = 0; j < statList.length; j++) {
                if (!sc.pushEffect(statList[j], null, 0, fixedOnly, false)) return null;
            }
        }
    }

    return { nPassives, nBlocks: sc.nBlocks, blkBuf: sc.blkBuf, hpBuf: sc.hpBuf, dIds: sc.dIds, dVals: sc.dVals, jsPostureEvaluated: lazyGear !== null };
}

class NativeStatSnapshot {
    constructor(count, ids, adds, muls, sitCount, sitPos, sitIds, sitMuls) {
        this[NATIVE_STAT_SNAPSHOT] = true;
        this.statIdsByName = statNameToId;
        this.count = count;
        this.ids = ids;
        this.adds = adds;
        this.muls = muls;
        this.slotById = null;
        if (count > 24) {
            const map = new Map();
            for (let i = 0; i < count; i++) map.set(ids[i], i);
            this.slotById = map;
        }
        this.sitCount = sitCount;
        this.sitPos = sitPos;
        this.sitIds = sitIds;
        this.sitMuls = sitMuls;
    }

    slotOf(statName) {
        if (this.count === 0) return -1;
        const sid = this.statIdsByName[statName];
        if (sid === undefined) return -1;
        if (this.slotById !== null) {
            const idx = this.slotById.get(sid);
            return idx === undefined ? -1 : idx;
        }
        const ids = this.ids;
        for (let i = 0; i < this.count; i++) {
            if (ids[i] === sid) return i;
        }
        return -1;
    }

    add(statName, fallback = 0) {
        const slot = this.slotOf(statName);
        if (slot < 0) return fallback;
        return fallback + this.adds[slot];
    }

    multiplier(statName, fallback = 1) {
        const slot = this.slotOf(statName);
        if (slot < 0) return fallback;
        return fallback * this.muls[slot];
    }

    situationalMultiplier(statName, posCode, fallback = 1) {
        const n = this.sitCount;
        if (n === 0) return fallback;
        const sid = this.statIdsByName[statName];
        if (sid === undefined) return fallback;
        const sPos = this.sitPos;
        const sIds = this.sitIds;
        for (let i = 0; i < n; i++) {
            if (sPos[i] === posCode && sIds[i] === sid) {
                return fallback * this.sitMuls[i];
            }
        }
        return fallback;
    }
}

const EMPTY_SNAPSHOT = Object.freeze(new NativeStatSnapshot(0, EMPTY_U16, EMPTY_F64, EMPTY_F64, 0, EMPTY_U8, EMPTY_U16, EMPTY_F64));

function isNativeStatSnapshot(value) {
    return Boolean(value && value[NATIVE_STAT_SNAPSHOT] === true);
}

function runActorStatsCall(
    cat, flags, hp, maxHp, gearBuf,
    nBlocks, blkBuf, hpBuf, dIds, dVals,
    nSitBlocks, sitBuf, sitDIds, sitDVals,
    nPassives, pIds, pLevels,
    useLocal
) {
    let outIds = useLocal ? new Uint16Array(256) : evalOutStatIdsBuf;
    let outAdds = useLocal ? new Float64Array(256) : evalOutAddsBuf;
    let outMuls = useLocal ? new Float64Array(256) : evalOutMulsBuf;
    let outSPos = useLocal ? new Uint8Array(64) : evalOutSitPosBuf;
    let outSIds = useLocal ? new Uint16Array(64) : evalOutSitIdsBuf;
    let outSMuls = useLocal ? new Float64Array(64) : evalOutSitMulsBuf;
    const outMeta = useLocal ? new Uint32Array(4) : evalOutMetaBuf;

    for (let attempt = 0; attempt < 3; attempt++) {
        const rc = cat.evalActorStats(
            flags, hp, maxHp, gearBuf,
            nBlocks, blkBuf, hpBuf, dIds, dVals,
            nSitBlocks, sitBuf, sitDIds, sitDVals,
            nPassives, pIds, pLevels,
            outIds, outAdds, outMuls,
            outSPos, outSIds, outSMuls,
            outMeta
        );
        if (rc === 0) {
            const count = outMeta[0];
            const sitCount = outMeta[1];
            const snap = count === 0 && sitCount === 0
                ? EMPTY_SNAPSHOT
                : new NativeStatSnapshot(
                    count,
                    count > 0 ? outIds.slice(0, count) : EMPTY_U16,
                    count > 0 ? outAdds.slice(0, count) : EMPTY_F64,
                    count > 0 ? outMuls.slice(0, count) : EMPTY_F64,
                    sitCount,
                    sitCount > 0 ? outSPos.slice(0, sitCount) : EMPTY_U8,
                    sitCount > 0 ? outSIds.slice(0, sitCount) : EMPTY_U16,
                    sitCount > 0 ? outSMuls.slice(0, sitCount) : EMPTY_F64
                );
            return {
                snap,
                watchedCondMask: outMeta[2],
                watchedGearMask: outMeta[3]
            };
        }
        if (rc === -1) {
            const need = Math.max(outMeta[0], outIds.length * 2);
            outIds = new Uint16Array(need);
            outAdds = new Float64Array(need);
            outMuls = new Float64Array(need);
            if (!useLocal) {
                evalOutStatIdsBuf = outIds;
                evalOutAddsBuf = outAdds;
                evalOutMulsBuf = outMuls;
            }
        } else if (rc === -2) {
            const need = Math.max(outMeta[1], outSPos.length * 2);
            outSPos = new Uint8Array(need);
            outSIds = new Uint16Array(need);
            outSMuls = new Float64Array(need);
            if (!useLocal) {
                evalOutSitPosBuf = outSPos;
                evalOutSitIdsBuf = outSIds;
                evalOutSitMulsBuf = outSMuls;
            }
        } else {
            throw new Error(`ColdCombatProfileNative: unexpected evalActorStats return code ${rc}`);
        }
    }
    throw new RangeError('ColdCombatProfileNative: evalActorStats output buffer retry exhausted');
}

const coldSnapCache = new WeakMap();

function captureColdGearSnap(equipment) {
    const ak = Array.isArray(equipment.armorKinds) ? equipment.armorKinds.slice() : EMPTY_ARR_FROZEN;
    return {
        weaponKind: equipment.weaponKind || '',
        setKind: equipment.setKind || '',
        hasShield: number(equipment.shieldPDef) > 0,
        armorKinds: ak
    };
}

function matchesColdGearSnap(snap, equipment) {
    if ((equipment.weaponKind || '') !== snap.weaponKind
        || (equipment.setKind || '') !== snap.setKind
        || (number(equipment.shieldPDef) > 0) !== snap.hasShield) {
        return false;
    }
    const ak = Array.isArray(equipment.armorKinds) ? equipment.armorKinds : EMPTY_ARR_FROZEN;
    if (ak.length !== snap.armorKinds.length) return false;
    for (let i = 0; i < ak.length; i++) {
        if (ak[i] !== snap.armorKinds[i]) return false;
    }
    return true;
}

const EMPTY_ARR_FROZEN = Object.freeze([]);

function captureColdSkillsSnap(skills) {
    if (!Array.isArray(skills) || skills.length === 0) {
        return { len: 0, refs: EMPTY_ARR_FROZEN, ids: EMPTY_ARR_FROZEN, levels: EMPTY_ARR_FROZEN, flags: EMPTY_U8 };
    }
    const len = skills.length;
    const refs = new Array(len);
    const ids = new Array(len);
    const levels = new Array(len);
    const flags = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
        const sk = skills[i];
        refs[i] = sk;
        const p = Boolean(sk && sk.passive);
        flags[i] = p ? 1 : 0;
        if (p) {
            ids[i] = sk.selfId;
            levels[i] = sk.level;
        }
    }
    return { len, refs, ids, levels, flags };
}

function matchesColdSkillsSnap(snap, skills) {
    const len = Array.isArray(skills) ? skills.length : 0;
    if (len !== snap.len) return false;
    if (len === 0) return true;
    const refs = snap.refs;
    const flags = snap.flags;
    const ids = snap.ids;
    const levels = snap.levels;
    for (let i = 0; i < len; i++) {
        const sk = skills[i];
        if (sk !== refs[i]) return false;
        const p = Boolean(sk && sk.passive);
        if ((p ? 1 : 0) !== flags[i]) return false;
        if (p && (sk.selfId !== ids[i] || sk.level !== levels[i])) return false;
    }
    return true;
}

function captureColdEffectsSnap(effects, ts) {
    if (Number.isNaN(ts)) return { cacheable: false };
    if (!Array.isArray(effects) || effects.length === 0) {
        return {
            cacheable: true,
            len: 0,
            from: -Infinity,
            until: Infinity,
            refs: EMPTY_ARR_FROZEN,
            types: EMPTY_ARR_FROZEN,
            toggles: EMPTY_U8,
            expires: EMPTY_F64,
            statsRefs: EMPTY_ARR_FROZEN,
            keys: EMPTY_ARR_FROZEN,
            ids: EMPTY_ARR_FROZEN,
            statChecks: EMPTY_ARR_FROZEN
        };
    }
    const len = effects.length;
    let from = -Infinity;
    let until = Infinity;
    const refs = new Array(len);
    const types = new Array(len);
    const toggles = new Uint8Array(len);
    const expires = new Float64Array(len);
    const statsRefs = new Array(len);
    const keys = new Array(len);
    const ids = new Array(len);
    const statChecks = [];
    for (let i = 0; i < len; i++) {
        const eff = effects[i];
        refs[i] = eff;
        if (!eff) continue;
        if (eff.conditionalStats?.length > 0) return { cacheable: false };
        types[i] = eff.type;
        toggles[i] = eff.toggle === true ? 1 : 0;
        const exp = eff.expiresAt ? number(eff.expiresAt) : NaN;
        expires[i] = exp;
        if (eff.expiresAt) {
            if (exp > ts) {
                if (exp < until) until = exp;
            } else if (exp > from) {
                from = exp;
            }
        }
        const st = eff.stats;
        statsRefs[i] = st;
        keys[i] = eff.key;
        ids[i] = eff.id;
        if (st && typeof st === 'object') {
            const ks = Object.keys(st);
            const vs = new Array(ks.length);
            for (let j = 0; j < ks.length; j++) vs[j] = st[ks[j]];
            statChecks.push({ obj: st, ks, vs });
        }
    }
    return { cacheable: true, len, from, until, refs, types, toggles, expires, statsRefs, keys, ids, statChecks };
}

function matchesColdEffectsSnap(snap, effects, ts) {
    if (!(ts >= snap.from && ts < snap.until)) return false;
    const len = Array.isArray(effects) ? effects.length : 0;
    if (len !== snap.len) return false;
    if (len === 0) return true;
    const refs = snap.refs;
    const types = snap.types;
    const toggles = snap.toggles;
    const expires = snap.expires;
    const statsRefs = snap.statsRefs;
    const keys = snap.keys;
    const ids = snap.ids;
    for (let i = 0; i < len; i++) {
        const eff = effects[i];
        if (eff !== refs[i]) return false;
        if (!eff) continue;
        if (eff.type !== types[i]
            || (eff.toggle === true ? 1 : 0) !== toggles[i]
            || !Object.is(eff.expiresAt ? number(eff.expiresAt) : NaN, expires[i])
            || eff.stats !== statsRefs[i]
            || eff.key !== keys[i]
            || eff.id !== ids[i]
            || eff.conditionalStats?.length > 0) {
            return false;
        }
    }
    const checks = snap.statChecks;
    for (let i = 0; i < checks.length; i++) {
        const c = checks[i];
        const obj = c.obj;
        const ks = c.ks;
        const vs = c.vs;
        let count = 0;
        for (const k in obj) {
            if (!HAS_OWN.call(obj, k)) continue;
            if (count >= ks.length || ks[count] !== k || !Object.is(obj[k], vs[count])) return false;
            count++;
        }
        if (count !== ks.length) return false;
    }
    return true;
}

/**
 * Evaluates ALL active effects and passives for a cold `profile` at `timestamp`
 * in ONE coarse-grained Rust pass, returning a `NativeStatSnapshot`.
 */
function evalColdProfileStats(profile, timestamp, options = EMPTY_OPTS) {
    if (!profile || typeof profile !== 'object') return EMPTY_SNAPSHOT;
    const m = mods();
    const cat = ensureCatalog(m);
    const ts = timestamp === undefined ? Date.now() : timestamp;
    const equipment = profile.equipment || EMPTY_OPTS;
    const seated = options?.seated === true;
    const isNight = Boolean(options?.night ?? m.GameTime.isNight(ts));
    const effects = profile.effects;
    const cacheSlot = (seated ? 2 : 0) | (isNight ? 1 : 0);

    const bucket = coldSnapCache.get(profile);
    const cached = bucket ? bucket[cacheSlot] : null;
    if (cached && cached.epoch === currentCatalogEpoch
        && matchesColdEffectsSnap(cached.effectsSnap, effects, ts)
        && matchesColdGearSnap(cached.gearSnap, equipment)
        && matchesColdSkillsSnap(cached.skillsSnap, profile.skills)) {
        return cached.snap;
    }

    const hasShield = number(equipment.shieldPDef) > 0;
    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
        const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;
        const packed = packColdEffectsAndPassives(
            m, cat, equipment, effects, profile.skills, ts, seated, isNight,
            useLocal, pIds, pLevels, false
        );
        if (!packed) {
            throw new RangeError('ColdCombatProfileNative: passive or effect block limits exceeded');
        }
        let snap;
        if (packed.nBlocks === 0 && packed.nPassives === 0) {
            snap = EMPTY_SNAPSHOT;
        } else {
            encodeGear(equipment, gearBuf);
            const flags = (equipment.weaponKind ? 1 : 0) | (hasShield ? 2 : 0) | (seated ? 4 : 0) | (isNight ? 8 : 0);
            const result = runActorStatsCall(
                cat, flags, 1.0, 1.0, gearBuf,
                packed.nBlocks, packed.blkBuf, packed.hpBuf, packed.dIds, packed.dVals,
                0, EMPTY_U32, EMPTY_U16, EMPTY_F64,
                packed.nPassives, pIds, pLevels,
                useLocal
            );
            snap = result.snap;
        }
        const effectsSnap = captureColdEffectsSnap(effects, ts);
        if (effectsSnap.cacheable) {
            let store = bucket;
            if (!store) {
                store = [null, null, null, null];
                coldSnapCache.set(profile, store);
            }
            store[cacheSlot] = {
                epoch: currentCatalogEpoch,
                effectsSnap,
                gearSnap: captureColdGearSnap(equipment),
                skillsSnap: captureColdSkillsSnap(profile.skills),
                snap
            };
        }
        return snap;
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function posCodeOf(position) {
    if (position === 'front') return POS_FRONT;
    if (position === 'side') return POS_SIDE;
    if (position === 'behind') return POS_BEHIND;
    return 0;
}

function conditionWatchMask(condition) {
    if (!condition) return 0;
    let mask = 0;
    if (condition.actorHpPercentAtMost !== undefined) mask |= WATCH_HP;
    if (condition.moving !== undefined) mask |= WATCH_MOVING;
    if (condition.walking !== undefined) mask |= WATCH_WALKING;
    if (condition.seated !== undefined) mask |= WATCH_SEATED;
    if (condition.night !== undefined) mask |= WATCH_NIGHT;
    return mask;
}

/**
 * Evaluates ALL hot `EffectStats` (effects, conditionalStats, situationalStats,
 * and passive skills) for a live actor in ONE coarse-grained Rust pass.
 *
 * Lazily queries `readGear()` and `readSituation(watchedCondMask)` ONLY for
 * fields actually referenced by at least one effect or passive guard.
 */
function evalHotActorStats(effects, effectCount, skillsetList, passiveList, readGear, readSituation, lazyContexts = null) {
    const m = mods();
    if (!evalScratchBusy && nextCanonicalSemanticHandle >= CANONICAL_HANDLE_RESET_THRESHOLD) {
        resetLocalCatalog();
    }
    const cat = ensureCatalog(m);

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
        const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;
        const sc = createEvalScratch(useLocal, true);

        let watchedCondMask = 0;
        let watchedGearMask = 0;
        let rustWatchedCondMask = 0;
        let rustWatchedGearMask = 0;
        let nPassives = 0;
        let extraPassives = null;

        // 1. Register / collect passives from both skillset and passiveSkills lists.
        for (let listIdx = 0; listIdx < 2; listIdx++) {
            const list = listIdx === 0 ? skillsetList : passiveList;
            if (!list || !list.length) continue;
            for (let i = 0; i < list.length; i++) {
                const skill = list[i];
                if (skill?.fetchPassive?.() !== true) continue;
                const inlineSem = skill.fetchSemantic?.();
                const sidRaw = skill.fetchSelfId?.();
                const lvRaw = skill.fetchLevel?.();
                const sid = Number(sidRaw);
                const lv = Number(lvRaw);
                const validPair = Number.isInteger(sid) && sid >= 0 && sid <= 0x7FFFFFFF
                    && Number.isInteger(lv) && lv >= 0 && lv <= 0xFFFF;
                let semantic = inlineSem;
                if (!semantic) {
                    semantic = m.C4SkillRules.resolveCached({
                        selfId: sidRaw,
                        name: skill.fetchName?.(),
                        level: lvRaw
                    });
                }
                if (!semantic || typeof semantic !== 'object') continue;

                // Fast O(1) hit for any previously registered canonical semantic object (including SkillModel).
                const cachedCanon = registeredCanonicalSemantics.get(semantic);
                if (cachedCanon !== undefined) {
                    if (cachedCanon.status === PASSIVE_EMPTY) continue;
                    if (cachedCanon.status === true) {
                        watchedCondMask |= cachedCanon.watchedCondMask;
                        watchedGearMask |= cachedCanon.watchedGearMask;
                        rustWatchedCondMask |= cachedCanon.watchedCondMask;
                        rustWatchedGearMask |= cachedCanon.watchedGearMask;
                        if (nPassives >= MAX_PASSIVES_PER_CALL) {
                            throw new RangeError('ColdCombatProfileNative: passive count exceeds limit');
                        }
                        pIds[nPassives] = cachedCanon.handle;
                        pLevels[nPassives] = cachedCanon.level;
                        nPassives++;
                        continue;
                    }
                } else if (skill.model) {
                    // SkillModel resolves `this.model` (with name/power/buff/distance/spell): verify directly
                    // against `resolveCached(skill.model)` without polluting `C4SkillRules.resolved` with `{selfId, level}`.
                    if (!inlineSem || semantic === m.C4SkillRules.resolveCached(skill.model)) {
                        const entry = ensureCanonicalSemanticRegistered(cat, semantic);
                        if (entry.status === PASSIVE_EMPTY) continue;
                        if (entry.status === true) {
                            watchedCondMask |= entry.watchedCondMask;
                            watchedGearMask |= entry.watchedGearMask;
                            rustWatchedCondMask |= entry.watchedCondMask;
                            rustWatchedGearMask |= entry.watchedGearMask;
                            if (nPassives >= MAX_PASSIVES_PER_CALL) {
                                throw new RangeError('ColdCombatProfileNative: passive count exceeds limit');
                            }
                            pIds[nPassives] = entry.handle;
                            pLevels[nPassives] = 0;
                            nPassives++;
                            continue;
                        }
                    }
                } else {
                    let registered = null;
                    if (validPair) {
                        const canonical = m.C4SkillRules.resolveCached({ selfId: sid, level: lv });
                        if (semantic === canonical) {
                            const entry = ensurePassiveRegistered(m, cat, sid, lv);
                            registeredCanonicalSemantics.set(semantic, {
                                status: entry.status,
                                handle: sid,
                                level: lv,
                                watchedCondMask: entry.watchedCondMask,
                                watchedGearMask: entry.watchedGearMask
                            });
                            if (entry.status === PASSIVE_EMPTY) continue;
                            if (entry.status === true) {
                                watchedCondMask |= entry.watchedCondMask;
                                watchedGearMask |= entry.watchedGearMask;
                                rustWatchedCondMask |= entry.watchedCondMask;
                                rustWatchedGearMask |= entry.watchedGearMask;
                                if (nPassives >= MAX_PASSIVES_PER_CALL) {
                                    throw new RangeError('ColdCombatProfileNative: passive count exceeds limit');
                                }
                                pIds[nPassives] = sid;
                                pLevels[nPassives] = lv;
                                nPassives++;
                                continue;
                            }
                            registered = PASSIVE_UNSUPPORTED;
                        }
                    }
                    if (registered === null) {
                        const isCanonical = !inlineSem
                            || semantic === m.C4SkillRules.resolveCached({
                                selfId: sidRaw,
                                name: skill.fetchName?.(),
                                level: lvRaw
                            });
                        if (isCanonical) {
                            const entry = ensureCanonicalSemanticRegistered(cat, semantic);
                            if (entry.status === PASSIVE_EMPTY) continue;
                            if (entry.status === true) {
                                watchedCondMask |= entry.watchedCondMask;
                                watchedGearMask |= entry.watchedGearMask;
                                rustWatchedCondMask |= entry.watchedCondMask;
                                rustWatchedGearMask |= entry.watchedGearMask;
                                if (nPassives >= MAX_PASSIVES_PER_CALL) {
                                    throw new RangeError('ColdCombatProfileNative: passive count exceeds limit');
                                }
                                pIds[nPassives] = entry.handle;
                                pLevels[nPassives] = 0;
                                nPassives++;
                                continue;
                            }
                        }
                    }
                }
                // Custom inline semantic (e.g. test mock) or short-circuit-sensitive passive: evaluate lazily
                // via SkillRequirements using lazy GearContext/SituationContext (never eagerly read here).
                watchedCondMask |= conditionWatchMask(semantic.condition);
                if (semantic.requires) watchedGearMask |= 127;
                if (Array.isArray(semantic.conditionalStats)) {
                    for (let c = 0; c < semantic.conditionalStats.length; c++) {
                        watchedCondMask |= conditionWatchMask(semantic.conditionalStats[c]?.condition);
                        if (semantic.conditionalStats[c]?.requires) watchedGearMask |= 127;
                    }
                }
                if (!extraPassives) extraPassives = [];
                extraPassives.push(semantic);
            }
        }

        // 2. Pack hot effects in EXACT `EffectStats.js` order:
        //    Pass 2a: base `effect.stats` for every effect (unconditional).
        //    Pass 2b: `effect.conditionalStats` for every effect (guarded).
        //    Pass 2c: `effect.situationalStats` for every effect (position + requires).
        let extraCondBlocks = null;
        let extraSitBlocks = null;
        const tmpGuard = useLocal ? new Uint32Array(GUARD_U32_STRIDE) : evalTmpGuardBuf;
        const tmpHp = useLocal ? new Float64Array(1) : evalTmpHpBuf;

        for (let i = 0; i < effectCount; i++) {
            const effect = effects[i];
            if (effect && effect.stats) sc.pushEffect(effect.stats, null, 0, false, true);
        }

        for (let i = 0; i < effectCount; i++) {
            const cList = effects[i]?.conditionalStats;
            if (!cList || !cList.length) continue;
            for (let b = 0; b < cList.length; b++) {
                const entry = cList[b];
                if (!entry) continue;
                if (encodeGuardInto(tmpGuard, 0, tmpHp, 0, entry.requires, entry.condition)) {
                    const cw = guardWatchedCond(tmpGuard[0]);
                    watchedCondMask |= cw; watchedGearMask |= tmpGuard[1];
                    rustWatchedCondMask |= cw; rustWatchedGearMask |= tmpGuard[1];
                    if (entry.stats) sc.pushEffect(entry.stats, tmpGuard, tmpHp[0], false, true);
                } else {
                    if (entry.condition) watchedCondMask |= conditionWatchMask(entry.condition);
                    if (entry.requires) watchedGearMask |= 127;
                    if (entry.stats) (extraCondBlocks ||= []).push(entry);
                }
            }
        }

        for (let i = 0; i < effectCount; i++) {
            const sList = effects[i]?.situationalStats;
            if (!sList || !sList.length) continue;
            for (let b = 0; b < sList.length; b++) {
                const entry = sList[b];
                const posCode = entry ? posCodeOf(entry.position) : 0;
                if (posCode === 0) continue;
                if (encodeGuardInto(tmpGuard, 0, tmpHp, 0, entry.requires, null)) {
                    watchedGearMask |= tmpGuard[1];
                    rustWatchedGearMask |= tmpGuard[1];
                    if (entry.stats) sc.pushSit(posCode, entry.stats, tmpGuard);
                } else {
                    if (entry.requires) watchedGearMask |= 127;
                    if (entry.stats) (extraSitBlocks ||= []).push({ posCode, entry });
                }
            }
        }

        // 3. Read ONLY the gear & situation fields required by Rust-encoded guards!
        //    JS-evaluated `extraPassives` / `extraCondBlocks` / `extraSitBlocks` use lazy contexts
        //    so short-circuited guards never touch unused actor getters (e.g. `fetchMaxHp` / `backpack`).
        let gearState = null;
        let sitState = null;
        if (rustWatchedGearMask !== 0) {
            gearState = readGear();
            encodeGear(gearState, gearBuf);
        } else {
            gearBuf[0] = 0;
            gearBuf[1] = 0;
            gearBuf[2] = 0;
        }
        if (rustWatchedCondMask !== 0) sitState = readSituation(rustWatchedCondMask);

        // Resolve any unsupported/custom-inline blocks before invoking Rust.
        if (extraCondBlocks || extraSitBlocks || extraPassives) {
            const gObj = gearState || (lazyContexts ? lazyContexts.gear() : readGear());
            const sObj = lazyContexts ? lazyContexts.situation() : (sitState || readSituation(watchedCondMask));
            if (extraCondBlocks) {
                for (let i = 0; i < extraCondBlocks.length; i++) {
                    const entry = extraCondBlocks[i];
                    if (m.SkillRequirements.conditionMet(entry.condition, sObj)
                        && m.SkillRequirements.requirementsMet(entry.requires, gObj)) {
                        sc.pushEffect(entry.stats, null, 0, false, true);
                    }
                }
            }
            if (extraSitBlocks) {
                for (let i = 0; i < extraSitBlocks.length; i++) {
                    const { posCode, entry } = extraSitBlocks[i];
                    if (m.SkillRequirements.requirementsMet(entry.requires, gObj)) sc.pushSit(posCode, entry.stats, null);
                }
            }
            if (extraPassives) {
                for (let i = 0; i < extraPassives.length; i++) {
                    const statList = m.SkillRequirements.passiveStats(extraPassives[i], gObj, sObj);
                    for (let j = 0; j < statList.length; j++) sc.pushEffect(statList[j], null, 0, false, true);
                }
            }
        }

        const cacheable = !extraPassives && !extraCondBlocks && !extraSitBlocks;
        if (sc.nBlocks === 0 && sc.nSitBlocks === 0 && nPassives === 0) {
            return { snap: EMPTY_SNAPSHOT, watchedCondMask, watchedGearMask, gearState, sitState, cacheable };
        }

        const flags = (gearState?.shield ? 2 : 0)
            | (sitState?.seated ? 4 : 0) | (sitState?.night ? 8 : 0)
            | (sitState?.moving ? 16 : 0) | (sitState?.walking ? 32 : 0);

        const result = runActorStatsCall(
            cat, flags, sitState ? Number(sitState.hp) : 0, sitState ? Number(sitState.maxHp) : 0, gearBuf,
            sc.nBlocks, sc.blkBuf, sc.hpBuf, sc.dIds, sc.dVals,
            sc.nSitBlocks, sc.sitBuf, sc.sitDIds, sc.sitDVals,
            nPassives, pIds, pLevels, useLocal
        );

        return {
            snap: result.snap,
            watchedCondMask: watchedCondMask | result.watchedCondMask,
            watchedGearMask: watchedGearMask | result.watchedGearMask,
            gearState,
            sitState,
            cacheable
        };
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

/**
 * Evaluates ONLY `situationalStats` blocks matching `posCode` for active hot effects
 * in Rust without scanning passives, base stats, conditionalStats, or actor situation.
 */
function evalHotSituationalMultiplier(effects, effectCount, stat, posCode, fallback, readGear, lazyGear = null) {
    const m = mods();
    const cat = ensureCatalog(m);
    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const sc = createEvalScratch(useLocal, true);
        const tmpGuard = useLocal ? new Uint32Array(GUARD_U32_STRIDE) : evalTmpGuardBuf;
        const tmpHp = useLocal ? new Float64Array(1) : evalTmpHpBuf;
        let rustWatchedGearMask = 0;
        let extraSitBlocks = null;

        for (let i = 0; i < effectCount; i++) {
            const sList = effects[i]?.situationalStats;
            if (!sList || !sList.length) continue;
            for (let b = 0; b < sList.length; b++) {
                const entry = sList[b];
                if (!entry || posCodeOf(entry.position) !== posCode) continue;
                if (encodeGuardInto(tmpGuard, 0, tmpHp, 0, entry.requires, null)) {
                    rustWatchedGearMask |= tmpGuard[1];
                    if (entry.stats) sc.pushSit(posCode, entry.stats, tmpGuard);
                } else if (entry.stats) {
                    (extraSitBlocks ||= []).push(entry);
                }
            }
        }
        if (sc.nSitBlocks === 0 && !extraSitBlocks) return fallback;

        let gearState = null;
        if (rustWatchedGearMask !== 0) {
            gearState = readGear();
            encodeGear(gearState, gearBuf);
        } else {
            gearBuf[0] = 0; gearBuf[1] = 0; gearBuf[2] = 0;
        }
        if (extraSitBlocks) {
            const gObj = gearState || (lazyGear ? lazyGear() : readGear());
            for (let i = 0; i < extraSitBlocks.length; i++) {
                const entry = extraSitBlocks[i];
                if (m.SkillRequirements.requirementsMet(entry.requires, gObj)) sc.pushSit(posCode, entry.stats, null);
            }
        }
        if (sc.nSitBlocks === 0) return fallback;
        const result = runActorStatsCall(
            cat, gearState?.shield ? 2 : 0, 0, 0, gearBuf,
            0, EMPTY_U32, EMPTY_F64, EMPTY_U16, EMPTY_F64,
            sc.nSitBlocks, sc.sitBuf, sc.sitDIds, sc.sitDVals,
            0, EMPTY_U32, EMPTY_U32, useLocal
        );
        return result.snap.situationalMultiplier(stat, posCode, fallback);
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

/**
 * Evaluates the 24 hit/shield/matchup/vuln stats (`STAT_ID 40..64`) for `profile` at
 * `timestamp` in a single Rust pass, writing them into `out24[0..24]`.
 */
function evalProfileCombatStats(profile, timestamp, out24, options = EMPTY_OPTS) {
    if (!profile || typeof profile !== 'object' || !out24 || out24.length < COMBAT_STATS_LEN) {
        throw new TypeError('evalProfileCombatStats requires a profile object and Float64Array(24)');
    }
    const m = mods();
    const cat = ensureCatalog(m);
    const ts = timestamp === undefined ? Date.now() : timestamp;
    const equipment = profile.equipment || EMPTY_OPTS;
    const seated = options?.seated === true;
    const isNight = Boolean(options?.night ?? m.GameTime.isNight(ts));
    const hasShield = number(equipment.shieldPDef) > 0;

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
        const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;
        const packed = packColdEffectsAndPassives(
            m, cat, equipment, profile.effects, profile.skills, ts, seated, isNight,
            useLocal, pIds, pLevels, true
        );
        if (!packed) {
            throw new RangeError('ColdCombatProfileNative: passive or effect block limits exceeded');
        }
        encodeGear(equipment, gearBuf);
        const flags = (equipment.weaponKind ? 1 : 0) | (hasShield ? 2 : 0) | (seated ? 4 : 0) | (isNight ? 8 : 0);
        cat.evalCombatStats(
            flags, gearBuf, packed.nBlocks, packed.blkBuf, packed.hpBuf, packed.dIds, packed.dVals,
            packed.nPassives, pIds, pLevels, out24
        );
        return true;
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function evalNumbersPass(kitPart, effects, timestamp, sourceOptions, withTerms) {
    if (!kitPart || typeof kitPart !== 'object') {
        throw new TypeError('ColdCombatProfile.numbersPass requires a kitPart object');
    }
    const m = mods();
    const cat = ensureCatalog(m);
    const ts = timestamp === undefined ? Date.now() : timestamp;
    const classId = kitPart.classId;
    const level = number(kitPart.level, 1);
    const rustClassId = toClassId(classId);
    const equipment = kitPart.equipment || EMPTY_OPTS;
    const base = kitPart.base || EMPTY_OPTS;
    const seated = sourceOptions?.seated === true;
    const isNight = Boolean(sourceOptions?.night ?? m.GameTime.isNight(ts));
    const hasWeapon = !!equipment.weaponKind;
    const hasShield = number(equipment.shieldPDef) > 0;

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const baseBuf = useLocal ? new Float64Array(6) : evalBaseBuf;
        const rawBuf = useLocal ? new Float64Array(10) : evalRawBuf;
        const outBuf = withTerms
            ? (useLocal ? new Float64Array(NUMBERS_PASS_FULL_LEN) : evalNumbersFullOutBuf)
            : (useLocal ? new Float64Array(NUMBERS_PASS_OUT_LEN) : evalNumbersOutBuf);
        const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
        const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;

        const packed = packColdEffectsAndPassives(
            m, cat, equipment, effects, kitPart.skills, ts, seated, isNight,
            useLocal, pIds, pLevels, true
        );
        if (!packed) {
            throw new RangeError('ColdCombatProfileNative: passive or effect block limits exceeded');
        }

        encodeGear(equipment, gearBuf);
        baseBuf[0] = number(base.str, 1);
        baseBuf[1] = number(base.dex, 1);
        baseBuf[2] = number(base.con, 1);
        baseBuf[3] = number(base.int, 1);
        baseBuf[4] = number(base.wit, 1);
        baseBuf[5] = number(base.men, 1);

        rawBuf[0] = number(equipment.pAtk, number(base.pAtk));
        rawBuf[1] = number(equipment.mAtk, number(base.mAtk));
        rawBuf[2] = number(equipment.pDef, number(base.pDef));
        rawBuf[3] = number(equipment.mDef, number(base.mDef));
        rawBuf[4] = number(equipment.atkSpd, number(base.atkSpd));
        rawBuf[5] = number(equipment.accur, number(base.accur));
        rawBuf[6] = number(equipment.evasion, number(base.evasion));
        rawBuf[7] = number(equipment.critical, number(base.critical));
        rawBuf[8] = number(equipment.bonusMp);
        rawBuf[9] = NaN;

        const flags = (hasWeapon ? 1 : 0) | (hasShield ? 2 : 0) | (seated ? 4 : 0) | (isNight ? 8 : 0);
        cat.evalNumbersPass(
            rustClassId, level, flags, gearBuf, baseBuf, rawBuf,
            packed.nBlocks, packed.blkBuf, packed.hpBuf, packed.dIds, packed.dVals,
            packed.nPassives, pIds, pLevels, outBuf
        );

        const profile = {
            version: kitPart.version,
            capturedAt: kitPart.capturedAt,
            classId,
            characterId: kitPart.characterId,
            base: kitPart.base,
            equipment: kitPart.equipment,
            effects,
            skills: kitPart.skills,
            level,
            race: kitPart.race,
            maxLoad: outBuf[0],
            maxCp: outBuf[1],
            cpRegen: outBuf[2],
            maxHp: outBuf[3],
            maxMp: outBuf[4],
            pAtk: outBuf[5],
            mAtk: outBuf[6],
            pDef: outBuf[7],
            mDef: outBuf[8],
            accur: outBuf[9],
            evasion: outBuf[10],
            critical: outBuf[11],
            mCritRate: outBuf[12],
            atkSpd: outBuf[13],
            castSpd: outBuf[14],
            con: outBuf[15],
            men: outBuf[16],
            str: outBuf[17],
            dex: outBuf[18],
            runSpd: outBuf[19],
            weaponMask: (m.WeaponMask.MASK_BY_KIND[equipment.weaponKind] || 0) | (hasShield ? 1048576 : 0)
        };
        if (!withTerms) return profile;
        const terms = {
            level,
            classId,
            nativeBuf: Float64Array.from(outBuf.subarray(20, 49)),
            baseAdd: {
                STR: outBuf[20],
                DEX: outBuf[21],
                CON: outBuf[22],
                INT: outBuf[23],
                WIT: outBuf[24],
                MEN: outBuf[25]
            },
            baseMul: {
                STR: outBuf[26],
                DEX: outBuf[27],
                CON: outBuf[28],
                INT: outBuf[29],
                WIT: outBuf[30],
                MEN: outBuf[31]
            },
            pAtkMul: outBuf[32],
            pAtkAdd: outBuf[33],
            mAtkMul: outBuf[34],
            mAtkAdd: outBuf[35],
            pDefMul: outBuf[36],
            pDefAdd: outBuf[37],
            mDefMul: outBuf[38],
            mDefAdd: outBuf[39],
            maxHpMul: outBuf[40],
            maxHpAdd: outBuf[41],
            pAtkSpdMul: outBuf[42],
            castSpdMul: outBuf[43],
            accurAdd: outBuf[44],
            evasionAdd: outBuf[45],
            evasionMul: outBuf[46],
            critMul: outBuf[47],
            critAdd: outBuf[48],
            stats: {
                str: outBuf[17],
                dex: outBuf[18],
                con: outBuf[15],
                int: outBuf[49],
                wit: outBuf[50],
                men: outBuf[16]
            }
        };
        return { profile, terms };
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function profileNumbers(kitPart, effects, timestamp, sourceOptions) {
    return evalNumbersPass(kitPart, effects, timestamp, sourceOptions, false);
}

function numbersPass(kitPart, effects, timestamp, sourceOptions) {
    return evalNumbersPass(kitPart, effects, timestamp, sourceOptions, true);
}

function evalFormulaPower(terms, equipment, base, stats, computeEffectiveStats = false) {
    const m = mods();
    const cat = ensureCatalog(m);
    const rustClassId = toClassId(terms.classId);
    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const sBuf = useLocal ? new Float64Array(6) : evalPowerStatsBuf;
        const eBuf = useLocal ? new Float64Array(8) : evalPowerEquipBuf;
        const out = useLocal ? new Float64Array(FORMULA_POWER_OUT_LEN) : evalPowerOutBuf;
        const src = computeEffectiveStats ? (base || EMPTY_OPTS) : (stats || EMPTY_OPTS);
        sBuf[0] = number(src.str, 1); sBuf[1] = number(src.dex, 1); sBuf[2] = number(src.con, 1);
        sBuf[3] = number(src.int, 1); sBuf[4] = number(src.wit, 1); sBuf[5] = number(src.men, 1);
        const eq = equipment || EMPTY_OPTS, bs = base || EMPTY_OPTS;
        eBuf[0] = number(eq.pAtk, number(bs.pAtk)); eBuf[1] = number(eq.mAtk, number(bs.mAtk));
        eBuf[2] = number(eq.pDef, number(bs.pDef)); eBuf[3] = number(eq.mDef, number(bs.mDef));
        eBuf[4] = number(eq.atkSpd, number(bs.atkSpd)); eBuf[5] = number(eq.accur, number(bs.accur));
        eBuf[6] = number(eq.evasion, number(bs.evasion)); eBuf[7] = number(eq.critical, number(bs.critical));
        let tBuf = terms.nativeBuf;
        if (!(tBuf instanceof Float64Array) || tBuf.length < FORMULA_POWER_TERMS_LEN) {
            tBuf = useLocal ? new Float64Array(FORMULA_POWER_TERMS_LEN) : evalPowerTermsBuf;
            const ba = terms.baseAdd || EMPTY_OPTS, bm = terms.baseMul || EMPTY_OPTS;
            tBuf.set([
                number(ba.STR), number(ba.DEX), number(ba.CON), number(ba.INT), number(ba.WIT), number(ba.MEN),
                number(bm.STR, 1), number(bm.DEX, 1), number(bm.CON, 1), number(bm.INT, 1), number(bm.WIT, 1), number(bm.MEN, 1),
                number(terms.pAtkMul, 1), number(terms.pAtkAdd), number(terms.mAtkMul, 1), number(terms.mAtkAdd),
                number(terms.pDefMul, 1), number(terms.pDefAdd), number(terms.mDefMul, 1), number(terms.mDefAdd),
                number(terms.maxHpMul, 1), number(terms.maxHpAdd), number(terms.pAtkSpdMul, 1), number(terms.castSpdMul, 1),
                number(terms.accurAdd), number(terms.evasionAdd), number(terms.evasionMul, 1), number(terms.critMul, 1), number(terms.critAdd)
            ]);
        }
        cat.evalFormulaPower(rustClassId, number(terms.level, 1), computeEffectiveStats, sBuf, eBuf, tBuf, out);
        return {
            maxHp: out[0], pAtk: out[1], mAtk: out[2], pDef: out[3], mDef: out[4],
            atkSpd: out[5], castSpd: out[6], accur: out[7], evasion: out[8], critical: out[9],
            con: out[10], men: out[11]
        };
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function packTreeOrProfileForRest(m, cat, worldState, rawClassId, level, profile, ts, seated, isNight, useLocal, pIds, pLevels) {
    if (profile) {
        const equipment = profile.equipment || EMPTY_OPTS;
        const packed = packColdEffectsAndPassives(m, cat, equipment, profile.effects, profile.skills, ts, seated, isNight, useLocal, pIds, pLevels, true);
        if (!packed) throw new RangeError('ColdCombatProfileNative: rest passive or effect block limits exceeded');
        return { equipment, packed };
    }
    const pairs = worldState.treePassives(rawClassId, level);
    let nPassives = 0;
    let needsFallback = false;
    for (let i = 0; i < pairs.length; i += 2) {
        const sid = pairs[i], lv = pairs[i + 1];
        if (sid > 0x7FFFFFFF || lv > 0xFFFF) {
            needsFallback = true;
            continue;
        }
        const entry = ensurePassiveRegistered(m, cat, sid, lv);
        if (entry.status === PASSIVE_EMPTY) continue;
        if (entry.status === PASSIVE_UNSUPPORTED) {
            needsFallback = true;
            continue;
        }
        if (nPassives >= MAX_PASSIVES_PER_CALL) throw new RangeError('ColdCombatProfileNative: rest passive count exceeds limit');
        pIds[nPassives] = sid;
        pLevels[nPassives] = lv;
        nPassives++;
    }
    if (!needsFallback) {
        return {
            equipment: EMPTY_OPTS,
            packed: { nPassives, nBlocks: 0, blkBuf: EMPTY_U32, hpBuf: EMPTY_F64, dIds: EMPTY_U16, dVals: EMPTY_F64, jsPostureEvaluated: false }
        };
    }
    const allSkills = [];
    for (let i = 0; i < pairs.length; i += 2) allSkills.push({ selfId: pairs[i], level: pairs[i + 1], passive: true });
    const packed = packColdEffectsAndPassives(m, cat, EMPTY_OPTS, null, allSkills, ts, seated, isNight, useLocal, pIds, pLevels, true);
    if (!packed) throw new RangeError('ColdCombatProfileNative: rest passive or effect block limits exceeded');
    return { equipment: EMPTY_OPTS, packed };
}

function evalRestRegen(classId, level, conOpt, menOpt, posture, hpMul, mpMul, profile, timestamp) {
    return runRestEval(false, classId, level, conOpt, menOpt, posture, hpMul, mpMul, 0, 0, false, profile, timestamp);
}

function evalRestDecision(classId, level, conOpt, menOpt, hpMul, mpMul, missingHp, missingMp, requireMana, profile, timestamp) {
    return runRestEval(true, classId, level, conOpt, menOpt, 0, hpMul, mpMul, missingHp, missingMp, requireMana, profile, timestamp);
}

function runRestEval(isDecision, classId, level, conOpt, menOpt, posture, hpMul, mpMul, missingHp, missingMp, requireMana, profile, timestamp) {
    const m = mods();
    const cat = ensureCatalog(m);
    const worldState = lastWorldState;
    const rustClassId = toClassId(classId);
    const lvNum = Number(level);
    const conNum = Number(conOpt);
    const menNum = Number(menOpt);
    const hmNum = Number(hpMul);
    const mmNum = Number(mpMul);
    const mHpNum = Number(missingHp);
    const mMpNum = Number(missingMp);
    const reqMana = Boolean(requireMana);
    const ts = timestamp === undefined ? Date.now() : timestamp;
    const isNight = Boolean(m.GameTime.isNight(ts));
    const seated = isDecision ? true : posture === 0;
    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    let fallbackPosture = false;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
        const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;
        const out = useLocal ? new Float64Array(REST_DECISION_OUT_LEN) : evalRestOutBuf;
        const { equipment, packed } = packTreeOrProfileForRest(
            m, cat, worldState, classId, lvNum, profile, ts, seated, isNight, useLocal, pIds, pLevels
        );
        if (isDecision && packed.jsPostureEvaluated) {
            fallbackPosture = true;
        } else {
            encodeGear(equipment, gearBuf);
            const flags = (equipment.weaponKind ? 1 : 0) | (number(equipment.shieldPDef) > 0 ? 2 : 0)
                | (!isDecision && seated ? 4 : 0) | (isNight ? 8 : 0);
            if (!isDecision) {
                cat.evalRestRegen(rustClassId, lvNum, conNum, menNum, posture >>> 0, hmNum, mmNum, flags, gearBuf,
                    packed.nBlocks, packed.blkBuf, packed.hpBuf, packed.dIds, packed.dVals, packed.nPassives, pIds, pLevels, out);
                return { hp: out[0], mp: out[1] };
            }
            cat.evalRestDecision(rustClassId, lvNum, conNum, menNum, hmNum, mmNum, mHpNum, mMpNum, reqMana, flags, gearBuf,
                packed.nBlocks, packed.blkBuf, packed.hpBuf, packed.dIds, packed.dVals, packed.nPassives, pIds, pLevels, out);
            return { seated: { hp: out[0], mp: out[1] }, standing: { hp: out[2], mp: out[3] }, isStanding: out[4] !== 0, restSeconds: out[5], estimateRestMs: out[6] };
        }
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
    if (fallbackPosture) {
        const seatedTick = evalRestRegen(classId, lvNum, conNum, menNum, 0, hmNum, mmNum, profile, ts);
        const standingTick = evalRestRegen(classId, lvNum, conNum, menNum, 1, hmNum, mmNum, profile, ts);
        const mHp = Math.max(0, mHpNum), mMp = Math.max(0, mMpNum);
        const ticks = r => Math.max(mHp / Math.max(0.01, Number(r.hp) || 0), reqMana ? mMp / Math.max(0.01, Number(r.mp) || 0) : 0);
        const isStanding = !(ticks(seatedTick) <= ticks(standingTick));
        const chosen = isStanding ? standingTick : seatedTick;
        const restSeconds = Math.max(mHp / Math.max(0.01, chosen.hp / REGEN_TICK_SECONDS),
            reqMana ? mMp / Math.max(0.01, chosen.mp / REGEN_TICK_SECONDS) : 0);
        return { seated: seatedTick, standing: standingTick, isStanding, restSeconds, estimateRestMs: Math.ceil(Math.max(restSeconds, 8) * 1000) };
    }
}

module.exports = {
    loadNativeAddon,
    resetCatalogState,
    catalogEpoch,
    internStatId,
    lookupStatId,
    isNativeStatSnapshot,
    evalProfileCombatStats,
    evalColdProfileStats,
    evalHotActorStats,
    evalHotSituationalMultiplier,
    evalFormulaPower,
    evalRestRegen,
    evalRestDecision,
    profileNumbers,
    numbersPass,
    EMPTY_SNAPSHOT,
    COMBAT_STATS_LEN,
    WATCH_SEATED,
    WATCH_NIGHT,
    WATCH_MOVING,
    WATCH_WALKING,
    WATCH_HP,
    POS_FRONT,
    POS_SIDE,
    POS_BEHIND
};
