'use strict';

// Optional native Rust (`l2-napi` -> `l2-stat-core`, calling Lean-4-verified
// `l2-stat-verified` integer clamps and bitmask requirement checks) accelerator
// for `ColdCombatProfile` hot stat accumulation and `numbersPass`:
//   - `profileNumbers`
//   - `fightProfile`
//   - `heldFightProfile`
//   - `evalProfileCombatStats` (used by `BotTargetMatchupNative.getCompiledSet`)
//
// C4 class vitals (`class-vitals.json`) and resolved passive skills
// (`C4SkillRules.resolveCached`) are registered lazily once per worker into a
// per-thread `NativeStatCatalog` owned by Rust. Pure worker-safe module: zero
// Database / World / BotManager / Network imports, 100% transparent pure-JS
// fallback when disabled (`L2NODE_DISABLE_NATIVE=1`), unavailable, or
// encountering unsupported edge inputs.

const fs = require('node:fs');
const path = require('node:path');

const EXPECTED_ABI = 6;
const MAX_PASSIVES_PER_CALL = 512;
const MAX_EFFECT_BLOCKS_PER_CALL = 256;
const NUMBERS_PASS_OUT_LEN = 20;
const COMBAT_STATS_LEN = 24;
const GUARD_U32_STRIDE = 8;
const BLOCK_U32_STRIDE = 10;

// Exact stat ID mapping matching `crates/l2-stat-core/src/lib.rs` (0..64).
// Null-prototype object avoids matching `Object.prototype` keys (`toString`, `valueOf`, `constructor`).
const STAT_ID = Object.freeze(Object.assign(Object.create(null), {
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
    darkVuln: 63
}));

const PASSIVE_UNSUPPORTED = Symbol('passive_unsupported');
const EMPTY_OPTS = Object.freeze({});

const number = (value, fallback = 0) => {
    const resolved = Number(value);
    return Number.isFinite(resolved) ? resolved : fallback;
};

let modCache = null;
function mods() {
    if (modCache) return modCache;
    modCache = {
        ClassProgression: invoke('GameServer/ClassProgression'),
        DataCache: invoke('GameServer/DataCache'),
        C4SkillRules: invoke('GameServer/Skills/C4SkillRules'),
        SkillRequirements: invoke('GameServer/Skills/SkillRequirements'),
        WeaponMask: invoke('GameServer/Skills/WeaponMask'),
        GameTime: invoke('GameServer/World/GameTime'),
        C4ArmorSets: invoke('GameServer/Items/C4ArmorSets'),
        BuffCatalog: invoke('GameServer/Effects/BuffCatalog'),
        CLASS_VITALS: require('../../../../data/Templates/class-vitals.json').classes
    };
    return modCache;
}

let addonLoadAttempted = false;
let addon = null;
let envLocked = false;
let envDisabled = false;

function loadAddon() {
    if (addonLoadAttempted) return addon;
    addonLoadAttempted = true;
    const baseDir = path.resolve(__dirname, '../../../../crates/l2-napi');
    const candidates = [
        path.join(baseDir, `l2_napi.${process.platform}-${process.arch}.node`),
        path.join(baseDir, 'l2_napi.node')
    ];
    for (const binaryPath of candidates) {
        if (!fs.existsSync(binaryPath)) continue;
        try {
            const loaded = require(binaryPath);
            if (typeof loaded?.nativeAbiVersion === 'function'
                && loaded.nativeAbiVersion() === EXPECTED_ABI
                && typeof loaded.NativeStatCatalog === 'function') {
                addon = loaded;
                return addon;
            }
        } catch {
            // Try next candidate or fall back cleanly to pure JS.
        }
    }
    return null;
}

function isEnabled() {
    if (envLocked ? envDisabled : process.env.L2NODE_DISABLE_NATIVE === '1') return false;
    return loadAddon() !== null;
}

// Per-thread catalog state.
let catalog = null;
let lastRevitalizeHp = null;
let lastRevitalizeLen = -1;
let lastClassTemplates = null;
let lastClassTemplatesLen = -1;
let classRunSpdMap = new Map();
let registeredPassives = new Map(); // (selfId * 65536 + level) -> true | PASSIVE_UNSUPPORTED
let weaponKindBits = new Map();
let armorKindBits = new Map();
let setKindBits = new Map();

function resetCatalogState() {
    catalog = null;
    lastRevitalizeHp = null;
    lastRevitalizeLen = -1;
    lastClassTemplates = null;
    lastClassTemplatesLen = -1;
    classRunSpdMap = new Map();
    registeredPassives = new Map();
    weaponKindBits = new Map();
    armorKindBits = new Map();
    setKindBits = new Map();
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

function encodeGuardInto(buf, off, requires, condition) {
    let condFlags = 0;
    if (condition) {
        if (condition.actorHpPercentAtMost !== undefined && 1 > Number(condition.actorHpPercentAtMost) / 100) {
            condFlags |= 1;
        }
        if (condition.moving !== undefined && condition.moving !== false) condFlags |= 1;
        if (condition.walking !== undefined && condition.walking !== false) condFlags |= 1;
        if (condition.seated !== undefined) {
            if (condition.seated === true) condFlags |= 2;
            else if (condition.seated === false) condFlags |= 4;
            else condFlags |= 1;
        }
        if (condition.night !== undefined) {
            if (condition.night === true) condFlags |= 8;
            else if (condition.night === false) condFlags |= 16;
            else condFlags |= 1;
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
    return true;
}

function ensureCatalog(m) {
    if (!catalog) {
        const mod = loadAddon();
        if (!mod) return null;
        const cat = new mod.NativeStatCatalog();
        const vitals = m.CLASS_VITALS || {};
        for (const [key, row] of Object.entries(vitals)) {
            const cid = Number(key);
            if (!Number.isInteger(cid) || cid < 0 || cid > 0xFFFFFFFF) continue;
            if (!Array.isArray(row?.hp) || !row.hp.length
                || !Array.isArray(row?.mp) || !row.mp.length
                || !Array.isArray(row?.cp) || !row.cp.length) continue;
            cat.registerClass(cid, Float64Array.from(row.hp), Float64Array.from(row.mp), Float64Array.from(row.cp));
        }
        catalog = cat;
        lastRevitalizeHp = null;
        lastRevitalizeLen = -1;
        registeredPassives = new Map();
    }
    const revHp = m.DataCache.revitalize?.hp;
    const revLen = Array.isArray(revHp) ? revHp.length : -1;
    if (revHp !== lastRevitalizeHp || revLen !== lastRevitalizeLen) {
        if (Array.isArray(revHp)) {
            const arr = new Float64Array(revHp.length);
            for (let i = 0; i < revHp.length; i++) arr[i] = number(revHp[i], 0);
            catalog.setRevitalizeHp(arr);
        } else if (revHp && typeof revHp === 'object') {
            // Rare synthetic object map in tests: fall back to JS by signaling null.
            return null;
        } else {
            catalog.setRevitalizeHp(new Float64Array(0));
        }
        lastRevitalizeHp = revHp;
        lastRevitalizeLen = revLen;
    }
    return catalog;
}

function classRunSpeed(m, classId) {
    const templates = m.DataCache.classTemplates || null;
    const len = Array.isArray(templates) ? templates.length : -1;
    if (templates !== lastClassTemplates || len !== lastClassTemplatesLen) {
        classRunSpdMap = new Map();
        lastClassTemplates = templates;
        lastClassTemplatesLen = len;
    }
    let spd = classRunSpdMap.get(classId);
    if (spd === undefined) {
        const tpl = m.ClassProgression.firstClassRow(templates || [], classId) || {};
        spd = number(tpl.speed?.run, 0);
        classRunSpdMap.set(classId, spd);
    }
    return spd;
}

// Reusable scratch buffers for passive registration and eval calls (guarded by busy flags).
let regScratchBusy = false;
const regTopGuardBuf = new Uint32Array(GUARD_U32_STRIDE);
let regCondBlocksBuf = new Uint32Array(16 * BLOCK_U32_STRIDE);
let regDeltaIdsBuf = new Uint8Array(64);
let regDeltaValsBuf = new Float64Array(64);

let evalScratchBusy = false;
const evalGearBuf = new Uint32Array(3);
const evalBaseBuf = new Float64Array(6);
const evalRawBuf = new Float64Array(10);
const evalNumbersOutBuf = new Float64Array(NUMBERS_PASS_OUT_LEN);
const evalPassiveIdsBuf = new Uint32Array(MAX_PASSIVES_PER_CALL);
const evalPassiveLevelsBuf = new Uint32Array(MAX_PASSIVES_PER_CALL);
let evalEffBlocksBuf = new Uint32Array(32 * BLOCK_U32_STRIDE);
let evalEffDeltaIdsBuf = new Uint8Array(128);
let evalEffDeltaValsBuf = new Float64Array(128);

function appendStatsDeltas(stats, deltaIds, deltaVals, count, grow) {
    if (!stats || typeof stats !== 'object') return { count, ids: deltaIds, vals: deltaVals };
    const keys = Object.keys(stats);
    for (let i = 0; i < keys.length; i++) {
        const k = keys[i];
        const sid = STAT_ID[k];
        if (typeof sid !== 'number') continue;
        const raw = stats[k];
        if (raw === undefined) continue;
        const val = Number(raw);
        if (!Number.isFinite(val)) continue;
        if (count >= deltaIds.length) {
            const next = grow(count + 1);
            deltaIds = next.ids;
            deltaVals = next.vals;
        }
        deltaIds[count] = sid;
        deltaVals[count] = val;
        count++;
    }
    return { count, ids: deltaIds, vals: deltaVals };
}

function ensurePassiveRegistered(m, cat, selfId, level) {
    const key = selfId * 65536 + level;
    const held = registeredPassives.get(key);
    if (held === true) return true;
    if (held === PASSIVE_UNSUPPORTED) return false;

    const semantic = m.C4SkillRules.resolveCached({ selfId, level });
    if (!semantic || typeof semantic !== 'object') {
        registeredPassives.set(key, PASSIVE_UNSUPPORTED);
        return false;
    }

    const useLocal = regScratchBusy;
    if (!useLocal) regScratchBusy = true;
    try {
        const topBuf = useLocal ? new Uint32Array(GUARD_U32_STRIDE) : regTopGuardBuf;
        if (!encodeGuardInto(topBuf, 0, semantic.requires, semantic.condition)) {
            registeredPassives.set(key, PASSIVE_UNSUPPORTED);
            return false;
        }
        const condList = Array.isArray(semantic.conditionalStats) ? semantic.conditionalStats : [];
        const nCond = condList.length;
        let condBuf;
        if (useLocal) {
            condBuf = new Uint32Array(Math.max(1, nCond) * BLOCK_U32_STRIDE);
        } else {
            if (regCondBlocksBuf.length < nCond * BLOCK_U32_STRIDE) {
                regCondBlocksBuf = new Uint32Array(Math.max(nCond, 16) * BLOCK_U32_STRIDE);
            }
            condBuf = regCondBlocksBuf;
        }
        let dIds = useLocal ? new Uint8Array(64) : regDeltaIdsBuf;
        let dVals = useLocal ? new Float64Array(64) : regDeltaValsBuf;
        const grow = (need) => {
            const cap = Math.max(need, dIds.length * 2);
            const ni = new Uint8Array(cap);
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
        if (semantic.stats) {
            const r = appendStatsDeltas(semantic.stats, dIds, dVals, dCount, grow);
            dCount = r.count;
            dIds = r.ids;
            dVals = r.vals;
        }
        const nBase = dCount;

        for (let b = 0; b < nCond; b++) {
            const entry = condList[b];
            const off = b * BLOCK_U32_STRIDE;
            if (!encodeGuardInto(condBuf, off, entry?.requires, entry?.condition)) {
                registeredPassives.set(key, PASSIVE_UNSUPPORTED);
                return false;
            }
            const start = dCount;
            if (entry?.stats) {
                const r = appendStatsDeltas(entry.stats, dIds, dVals, dCount, grow);
                dCount = r.count;
                dIds = r.ids;
                dVals = r.vals;
            }
            condBuf[off + 8] = start;
            condBuf[off + 9] = dCount - start;
        }

        cat.registerPassive(selfId, level, topBuf, nBase, nCond, condBuf, dIds, dVals);
        registeredPassives.set(key, true);
        return true;
    } finally {
        if (!useLocal) regScratchBusy = false;
    }
}

function resolveEffectStats(m, effect) {
    const structured = effect.stats;
    if (structured && typeof structured === 'object' && Object.keys(structured).length > 0) {
        return structured;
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

function packEffectsAndPassives(
    m, cat, equipment, effects, skills, timestamp, seated, isNight,
    useLocal, pIds, pLevels
) {
    // 1. Pack & register passives first (so any new weapon/armor/set kinds get bits BEFORE gear encoding!).
    let nPassives = 0;
    if (Array.isArray(skills)) {
        for (let i = 0; i < skills.length; i++) {
            const sk = skills[i];
            if (!sk || !sk.passive) continue;
            if (nPassives >= MAX_PASSIVES_PER_CALL) return null;
            const sid = Number(sk.selfId);
            const lv = Number(sk.level);
            if (!Number.isInteger(sid) || sid < 0 || sid > 0xFFFFFFFF
                || !Number.isInteger(lv) || lv < 0 || lv > 0xFFFF) {
                return null;
            }
            if (!ensurePassiveRegistered(m, cat, sid, lv)) return null;
            pIds[nPassives] = sid;
            pLevels[nPassives] = lv;
            nPassives++;
        }
    }

    // 2. Pack active effects (in exact `ColdCombatProfile.statSources` order).
    let blkBuf = useLocal ? new Uint32Array(32 * BLOCK_U32_STRIDE) : evalEffBlocksBuf;
    let dIds = useLocal ? new Uint8Array(128) : evalEffDeltaIdsBuf;
    let dVals = useLocal ? new Float64Array(128) : evalEffDeltaValsBuf;
    const growBlocks = (need) => {
        const cap = Math.max(need, (blkBuf.length / BLOCK_U32_STRIDE) * 2);
        const nb = new Uint32Array(cap * BLOCK_U32_STRIDE);
        nb.set(blkBuf);
        if (!useLocal) evalEffBlocksBuf = nb;
        blkBuf = nb;
    };
    const growDeltas = (need) => {
        const cap = Math.max(need, dIds.length * 2);
        const ni = new Uint8Array(cap);
        const nv = new Float64Array(cap);
        ni.set(dIds);
        nv.set(dVals);
        dIds = ni;
        dVals = nv;
        if (!useLocal) {
            evalEffDeltaIdsBuf = ni;
            evalEffDeltaValsBuf = nv;
        }
        return { ids: ni, vals: nv };
    };

    let nBlocks = 0;
    let dCount = 0;
    let lazyGear = null;
    let lazySituation = null;

    if (Array.isArray(effects)) {
        for (let i = 0; i < effects.length; i++) {
            const effect = effects[i];
            if (!effect || effect.type === 'debuff' || effect.toggle === true) continue;
            if (effect.expiresAt && !(number(effect.expiresAt) > timestamp)) continue;

            if (effect.conditionalStats?.length) {
                // Match `SkillRequirements.passiveStats(effect, gear, situation)`:
                // top-level `effect.condition` and `effect.requires` gate both `effect.stats`
                // and every `conditionalStats` entry.
                if (effect.condition || effect.requires) {
                    if (!lazyGear) {
                        lazyGear = {
                            weaponKind: equipment.weaponKind || '',
                            armorKinds: equipment.armorKinds || [],
                            setKind: equipment.setKind || '',
                            shield: number(equipment.shieldPDef) > 0
                        };
                        lazySituation = { hp: 1, maxHp: 1, moving: false, walking: false, seated, night: isNight };
                    }
                    if (!m.SkillRequirements.conditionMet(effect.condition, lazySituation)
                        || !m.SkillRequirements.requirementsMet(effect.requires, lazyGear)) {
                        continue;
                    }
                }
                if (effect.stats) {
                    const start = dCount;
                    const r = appendStatsDeltas(effect.stats, dIds, dVals, dCount, growDeltas);
                    dCount = r.count;
                    dIds = r.ids;
                    dVals = r.vals;
                    if (dCount > start) {
                        if (nBlocks >= MAX_EFFECT_BLOCKS_PER_CALL) return null;
                        if ((nBlocks + 1) * BLOCK_U32_STRIDE > blkBuf.length) growBlocks(nBlocks + 1);
                        const off = nBlocks * BLOCK_U32_STRIDE;
                        blkBuf.fill(0, off, off + GUARD_U32_STRIDE);
                        blkBuf[off + 8] = start;
                        blkBuf[off + 9] = dCount - start;
                        nBlocks++;
                    }
                }
                const cList = effect.conditionalStats;
                for (let b = 0; b < cList.length; b++) {
                    const entry = cList[b];
                    if (!entry?.stats) continue;
                    const start = dCount;
                    const r = appendStatsDeltas(entry.stats, dIds, dVals, dCount, growDeltas);
                    dCount = r.count;
                    dIds = r.ids;
                    dVals = r.vals;
                    if (dCount === start) continue;
                    if (nBlocks >= MAX_EFFECT_BLOCKS_PER_CALL) return null;
                    if ((nBlocks + 1) * BLOCK_U32_STRIDE > blkBuf.length) growBlocks(nBlocks + 1);
                    const off = nBlocks * BLOCK_U32_STRIDE;
                    if (!encodeGuardInto(blkBuf, off, entry.requires, entry.condition)) return null;
                    blkBuf[off + 8] = start;
                    blkBuf[off + 9] = dCount - start;
                    nBlocks++;
                }
            } else {
                const stats = resolveEffectStats(m, effect);
                if (!stats) continue;
                const start = dCount;
                const r = appendStatsDeltas(stats, dIds, dVals, dCount, growDeltas);
                dCount = r.count;
                dIds = r.ids;
                dVals = r.vals;
                if (dCount > start) {
                    if (nBlocks >= MAX_EFFECT_BLOCKS_PER_CALL) return null;
                    if ((nBlocks + 1) * BLOCK_U32_STRIDE > blkBuf.length) growBlocks(nBlocks + 1);
                    const off = nBlocks * BLOCK_U32_STRIDE;
                    blkBuf.fill(0, off, off + GUARD_U32_STRIDE);
                    blkBuf[off + 8] = start;
                    blkBuf[off + 9] = dCount - start;
                    nBlocks++;
                }
            }
        }
    }

    return { nPassives, nBlocks, blkBuf, dIds, dVals };
}

/**
 * Evaluates the 24 hit/shield/matchup/vuln stats (`STAT_ID 40..64`) for `profile` at
 * `timestamp` in a single Rust pass, writing them into `out24[0..24]`.
 * Returns `true` on native success, or `false` if caller should fall back to pure JS.
 */
function evalProfileCombatStats(profile, timestamp, out24, options = EMPTY_OPTS) {
    if (!isEnabled() || !profile || typeof profile !== 'object' || !out24 || out24.length < COMBAT_STATS_LEN) {
        return false;
    }
    const optNight = options?.night;
    if (optNight !== undefined && optNight !== null && typeof optNight !== 'boolean') return false;
    const m = mods();
    const cat = ensureCatalog(m);
    if (!cat) return false;

    const ts = timestamp === undefined ? Date.now() : timestamp;
    const equipment = profile.equipment || EMPTY_OPTS;
    const seated = options?.seated === true;
    const isNight = optNight ?? !!m.GameTime.isNight(ts);
    const hasShield = number(equipment.shieldPDef) > 0;

    const useLocal = evalScratchBusy;
    if (!useLocal) evalScratchBusy = true;
    try {
        const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
        const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
        const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;
        const packed = packEffectsAndPassives(
            m, cat, equipment, profile.effects, profile.skills, ts, seated, isNight,
            useLocal, pIds, pLevels
        );
        if (!packed) return false;
        encodeGear(equipment, gearBuf);
        const flags = (equipment.weaponKind ? 1 : 0) | (hasShield ? 2 : 0) | (seated ? 4 : 0) | (isNight ? 8 : 0);
        cat.evalCombatStats(
            flags, gearBuf, packed.nBlocks, packed.blkBuf, packed.dIds, packed.dVals,
            packed.nPassives, pIds, pLevels, out24
        );
        return true;
    } catch {
        return false;
    } finally {
        if (!useLocal) evalScratchBusy = false;
    }
}

function install(ColdCombatProfile, installOptions = EMPTY_OPTS) {
    if (!ColdCombatProfile || typeof ColdCombatProfile !== 'object') return false;
    if (installOptions?.lockEnv) {
        envLocked = true;
        envDisabled = process.env.L2NODE_DISABLE_NATIVE === '1';
    }
    if (ColdCombatProfile.__nativeInstalled) return true;
    if (!isEnabled()) return false;

    const origProfileNumbers = ColdCombatProfile.profileNumbers;
    const origFightProfile = ColdCombatProfile.fightProfile;
    const origHeldFightProfile = ColdCombatProfile.heldFightProfile;
    const origProfileFor = ColdCombatProfile.profileFor;
    const origCurrentCp = ColdCombatProfile.currentCp;

    function nativeProfileNumbers(kitPart, effects, timestamp, sourceOptions) {
        if (!isEnabled() || !kitPart || typeof kitPart !== 'object') {
            return origProfileNumbers(kitPart, effects, timestamp, sourceOptions);
        }
        const optNight = sourceOptions?.night;
        if (optNight !== undefined && optNight !== null && typeof optNight !== 'boolean') {
            return origProfileNumbers(kitPart, effects, timestamp, sourceOptions);
        }
        const level = kitPart.level;
        if (typeof level !== 'number' || !Number.isFinite(level) || !kitPart.equipment || typeof kitPart.equipment !== 'object') {
            return origProfileNumbers(kitPart, effects, timestamp, sourceOptions);
        }
        const m = mods();
        const cat = ensureCatalog(m);
        if (!cat) return origProfileNumbers(kitPart, effects, timestamp, sourceOptions);

        const ts = timestamp === undefined ? Date.now() : timestamp;
        const classId = kitPart.classId;
        const cidNum = Number(classId);
        const rustClassId = (Number.isInteger(cidNum) && cidNum >= 0 && cidNum <= 0xFFFFFFFF) ? cidNum : 0;
        const equipment = kitPart.equipment;
        const base = kitPart.base || EMPTY_OPTS;
        const seated = sourceOptions?.seated === true;
        const isNight = optNight ?? !!m.GameTime.isNight(ts);
        const hasWeapon = !!equipment.weaponKind;
        const hasShield = number(equipment.shieldPDef) > 0;

        const useLocal = evalScratchBusy;
        if (!useLocal) evalScratchBusy = true;
        try {
            const gearBuf = useLocal ? new Uint32Array(3) : evalGearBuf;
            const baseBuf = useLocal ? new Float64Array(6) : evalBaseBuf;
            const rawBuf = useLocal ? new Float64Array(10) : evalRawBuf;
            const outBuf = useLocal ? new Float64Array(NUMBERS_PASS_OUT_LEN) : evalNumbersOutBuf;
            const pIds = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveIdsBuf;
            const pLevels = useLocal ? new Uint32Array(MAX_PASSIVES_PER_CALL) : evalPassiveLevelsBuf;

            const packed = packEffectsAndPassives(
                m, cat, equipment, effects, kitPart.skills, ts, seated, isNight,
                useLocal, pIds, pLevels
            );
            if (!packed) return origProfileNumbers(kitPart, effects, timestamp, sourceOptions);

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
            rawBuf[9] = classRunSpeed(m, classId);

            const flags = (hasWeapon ? 1 : 0) | (hasShield ? 2 : 0) | (seated ? 4 : 0) | (isNight ? 8 : 0);
            cat.evalNumbersPass(
                rustClassId, level, flags, gearBuf, baseBuf, rawBuf,
                packed.nBlocks, packed.blkBuf, packed.dIds, packed.dVals,
                packed.nPassives, pIds, pLevels, outBuf
            );

            return {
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
        } catch {
            return origProfileNumbers(kitPart, effects, timestamp, sourceOptions);
        } finally {
            if (!useLocal) evalScratchBusy = false;
        }
    }

    function nativeFightProfile(state = {}, timestamp = Date.now(), options = {}) {
        if (!isEnabled()) return origFightProfile(state, timestamp, options);
        const m = mods();
        const kitProfile = origProfileFor(state, timestamp, options);
        const savedEffects = state?.stats?.coldCombat?.effects;
        const armorSetCat = m.C4ArmorSets.CATEGORY;
        const kitEffects = kitProfile.effects || [];
        let effects;
        if (Array.isArray(savedEffects) && savedEffects.length > 0) {
            effects = [];
            for (let i = 0; i < savedEffects.length; i++) {
                const eff = savedEffects[i];
                if (eff.category !== 'equipment_item_skill' && eff.category !== armorSetCat) {
                    effects.push(eff);
                }
            }
            for (let i = 0; i < kitEffects.length; i++) effects.push(kitEffects[i]);
        } else {
            effects = kitEffects.slice();
        }
        const profile = nativeProfileNumbers(kitProfile, effects, timestamp, EMPTY_OPTS);
        profile.cp = origCurrentCp(state, profile, timestamp);
        return profile;
    }

    function nativeHeldFightProfile(state, timestamp, held = null, build = ColdCombatProfile.fightProfile) {
        return origHeldFightProfile(state, timestamp, held, build);
    }

    ColdCombatProfile.profileNumbers = nativeProfileNumbers;
    ColdCombatProfile.fightProfile = nativeFightProfile;
    ColdCombatProfile.heldFightProfile = nativeHeldFightProfile;
    ColdCombatProfile.__nativeInstalled = true;
    ColdCombatProfile.__uninstallNative = () => {
        ColdCombatProfile.profileNumbers = origProfileNumbers;
        ColdCombatProfile.fightProfile = origFightProfile;
        ColdCombatProfile.heldFightProfile = origHeldFightProfile;
        delete ColdCombatProfile.__nativeInstalled;
        delete ColdCombatProfile.__uninstallNative;
        envLocked = false;
        envDisabled = false;
    };
    return true;
}

module.exports = {
    install,
    isEnabled,
    resetCatalogState,
    evalProfileCombatStats,
    COMBAT_STATS_LEN
};
