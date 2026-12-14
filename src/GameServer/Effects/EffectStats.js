'use strict';

// Unified hot combat & actor stat engine backed by pure-safe Rust `l2-stat-core`
// (via `ColdCombatProfileNative.evalHotActorStats`, sharing Lean-4-verified
// `l2-stat-verified::requirements_bitmask_holds` with cold `ColdCombatProfile`).
//
// Evaluates ALL active effects, conditional blocks, situational positional blocks,
// and passive skills in ONE coarse-grained Rust pass per actor state revision,
// with a strictly validated per-actor snapshot cache (zero per-stat FFI hops).

const EffectStore = invoke('GameServer/Effects/EffectStore');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const GameTime = invoke('GameServer/World/GameTime');
const SkillRequirements = invoke('GameServer/Skills/SkillRequirements');
const WeaponMask = invoke('GameServer/Skills/WeaponMask');
const SkillModel = invoke('GameServer/Model/Skill');
const StatNative = require('../Bot/Population/ColdCombatProfileNative');

const DEFAULT_EFFECT_LIST = EffectStore.list;
const EMPTY_ARR = Object.freeze([]);
const HAS_OWN = Object.prototype.hasOwnProperty;

const WATCH_SEATED = StatNative.WATCH_SEATED;
const WATCH_NIGHT = StatNative.WATCH_NIGHT;
const WATCH_MOVING = StatNative.WATCH_MOVING;
const WATCH_WALKING = StatNative.WATCH_WALKING;
const WATCH_HP = StatNative.WATCH_HP;

// Per-actor cached Rust snapshots keyed by posture slot (`live`, `seated`, `standing`).
const actorCache = new WeakMap();

// Reusable scratch array for collecting active effects without per-call array allocs.
let scratchEffectsBusy = false;
const scratchEffects = [];

function readActorGear(actor) {
    const backpack = actor?.backpack;
    const armors = backpack?.fetchEquippedArmors?.() || EMPTY_ARR;
    const len = armors.length;
    const armorKinds = len > 0 ? new Array(len) : EMPTY_ARR;
    let fullBodyKind;
    let chestKind;
    let legsKind;
    let seen15 = false;
    let seen10 = false;
    let seen11 = false;
    for (let i = 0; i < len; i++) {
        const item = armors[i];
        const kind = item?.fetchKind?.();
        armorKinds[i] = kind;
        const slot = Number(item?.fetchSlot?.());
        if (slot === 15 && !seen15) { seen15 = true; fullBodyKind = kind; }
        else if (slot === 10 && !seen10) { seen10 = true; chestKind = kind; }
        else if (slot === 11 && !seen11) { seen11 = true; legsKind = kind; }
    }
    const weaponKind = WeaponMask.weaponType(
        backpack?.fetchTotalWeaponKind?.() || '',
        backpack?.fetchEquippedWeapon?.()?.fetchSlot?.()
    );
    const setKind = SkillRequirements.wornSetKind(fullBodyKind, chestKind, legsKind);
    const shield = Number(backpack?.fetchTotalShieldPDef?.()) > 0;
    return { weaponKind, armorKinds, setKind, shield };
}

function readActorNight(actor) {
    const clock = actor?.gameTime || actor?.world?.gameTime;
    if (typeof clock?.isNight === 'function') return !!clock.isNight();
    if (typeof actor?.isNight === 'function') return !!actor.isNight();
    return GameTime.isNight();
}

function readActorSituation(actor, posture, watchMask) {
    const state = actor?.state;
    return {
        hp: (watchMask & WATCH_HP) !== 0 ? (Number(actor?.fetchHp?.()) || 0) : 0,
        maxHp: (watchMask & WATCH_HP) !== 0 ? (Number(actor?.fetchMaxHp?.()) || 0) : 0,
        moving: (watchMask & WATCH_MOVING) !== 0 ? (posture ? false : !!state?.inMotion?.()) : false,
        walking: (watchMask & WATCH_WALKING) !== 0 ? (posture ? false : !!state?.fetchWalkin?.()) : false,
        seated: (watchMask & WATCH_SEATED) !== 0
            ? (posture ? posture.seated === true : !!state?.fetchSeated?.())
            : false,
        night: (watchMask & WATCH_NIGHT) !== 0 ? readActorNight(actor) : false
    };
}

function matchesActorGear(cachedGear, actor) {
    const backpack = actor?.backpack;
    const shield = Number(backpack?.fetchTotalShieldPDef?.()) > 0;
    if (shield !== cachedGear.shield) return false;
    const weaponKind = WeaponMask.weaponType(
        backpack?.fetchTotalWeaponKind?.() || '',
        backpack?.fetchEquippedWeapon?.()?.fetchSlot?.()
    );
    if (weaponKind !== cachedGear.weaponKind) return false;
    const armors = backpack?.fetchEquippedArmors?.() || EMPTY_ARR;
    const expectedKinds = cachedGear.armorKinds;
    const len = armors.length;
    if (len !== expectedKinds.length) return false;
    let fullBodyKind;
    let chestKind;
    let legsKind;
    let seen15 = false;
    let seen10 = false;
    let seen11 = false;
    for (let i = 0; i < len; i++) {
        const item = armors[i];
        const kind = item?.fetchKind?.();
        if (kind !== expectedKinds[i]) return false;
        const slot = Number(item?.fetchSlot?.());
        if (slot === 15 && !seen15) { seen15 = true; fullBodyKind = kind; }
        else if (slot === 10 && !seen10) { seen10 = true; chestKind = kind; }
        else if (slot === 11 && !seen11) { seen11 = true; legsKind = kind; }
    }
    return SkillRequirements.wornSetKind(fullBodyKind, chestKind, legsKind) === cachedGear.setKind;
}

function sameSituation(entry, actor, posture) {
    const mask = entry.watchedCondMask;
    if (mask === 0) return true;
    const state = actor?.state;
    if ((mask & WATCH_SEATED) !== 0) {
        const seated = posture ? posture.seated === true : !!state?.fetchSeated?.();
        if (seated !== entry.seated) return false;
    }
    if ((mask & WATCH_NIGHT) !== 0) {
        if (readActorNight(actor) !== entry.night) return false;
    }
    if ((mask & WATCH_MOVING) !== 0) {
        const moving = posture ? false : !!state?.inMotion?.();
        if (moving !== entry.moving) return false;
    }
    if ((mask & WATCH_WALKING) !== 0) {
        const walking = posture ? false : !!state?.fetchWalkin?.();
        if (walking !== entry.walking) return false;
    }
    if ((mask & WATCH_HP) !== 0) {
        const hp = Number(actor?.fetchHp?.()) || 0;
        const maxHp = Number(actor?.fetchMaxHp?.()) || 0;
        if (!Object.is(hp, entry.hp) || !Object.is(maxHp, entry.maxHp)) return false;
    }
    return true;
}

function captureStatObjChecks(effects, effectCount) {
    const checks = [];
    for (let i = 0; i < effectCount; i++) {
        const stats = effects[i]?.stats;
        if (!stats || typeof stats !== 'object') continue;
        const keys = Object.keys(stats);
        const vals = new Array(keys.length);
        for (let j = 0; j < keys.length; j++) vals[j] = stats[keys[j]];
        checks.push({ obj: stats, keys, vals });
    }
    return checks;
}

function matchesStatObjChecks(checks) {
    for (let i = 0; i < checks.length; i++) {
        const c = checks[i];
        const obj = c.obj;
        const keys = c.keys;
        const vals = c.vals;
        let count = 0;
        for (const k in obj) {
            if (!HAS_OWN.call(obj, k)) continue;
            if (count >= keys.length || keys[count] !== k || !Object.is(obj[k], vals[count])) return false;
            count++;
        }
        if (count !== keys.length) return false;
    }
    return true;
}

function captureSkillCheck(skillsetList, passiveList) {
    const n1 = skillsetList ? skillsetList.length : 0;
    const n2 = passiveList ? passiveList.length : 0;
    const total = n1 + n2;
    const refs = new Array(total);
    const passiveFlags = new Uint8Array(total);
    const immutableModels = new Uint8Array(total);
    const ids = new Array(total);
    const levels = new Array(total);
    const names = new Array(total);
    const sems = new Array(total);
    let hasCustomSemantic = false;
    let allImmutable = true;
    let idx = 0;
    for (let listIdx = 0; listIdx < 2; listIdx++) {
        const list = listIdx === 0 ? skillsetList : passiveList;
        const len = listIdx === 0 ? n1 : n2;
        for (let i = 0; i < len; i++) {
            const sk = list[i];
            refs[idx] = sk;
            const isModel = sk instanceof SkillModel
                && sk.fetchPassive === SkillModel.prototype.fetchPassive
                && sk.fetchSemantic === SkillModel.prototype.fetchSemantic;
            const isPassive = sk?.fetchPassive?.() === true;
            passiveFlags[idx] = isPassive ? 1 : 0;
            if (isPassive) {
                const sem = sk.fetchSemantic?.();
                const sid = sk.fetchSelfId?.();
                const lv = sk.fetchLevel?.();
                const name = sk.fetchName?.();
                ids[idx] = sid;
                levels[idx] = lv;
                names[idx] = name;
                sems[idx] = sem;
                if (sem) {
                    const canonical = sk.model
                        ? sem === C4SkillRules.resolveCached(sk.model)
                        : (sem === C4SkillRules.resolveCached({ selfId: sid, level: lv })
                            || sem === C4SkillRules.resolveCached({ selfId: sid, name, level: lv }));
                    if (!canonical) hasCustomSemantic = true;
                }
            }
            const fastModel = isModel && (!isPassive || Boolean(sems[idx]));
            immutableModels[idx] = fastModel ? 1 : 0;
            if (!fastModel) allImmutable = false;
            idx++;
        }
    }
    return {
        skillsetLen: n1,
        passiveListLen: n2,
        refs,
        passiveFlags,
        immutableModels,
        allImmutable,
        ids,
        levels,
        names,
        sems,
        hasCustomSemantic
    };
}

function matchesSkillCheck(check, skillsetList, passiveList) {
    const n1 = skillsetList ? skillsetList.length : 0;
    const n2 = passiveList ? passiveList.length : 0;
    if (n1 !== check.skillsetLen || n2 !== check.passiveListLen) return false;
    if (n1 === 0 && n2 === 0) return true;
    const refs = check.refs;
    const passiveFlags = check.passiveFlags;
    const sems = check.sems;
    if (check.allImmutable) {
        let idx = 0;
        for (let i = 0; i < n1; i++) {
            const sk = skillsetList[i];
            if (sk !== refs[idx]
                || (sk.model?.passive === true ? 1 : 0) !== passiveFlags[idx]
                || (passiveFlags[idx] === 1 && sk.semantic !== sems[idx])) {
                return false;
            }
            idx++;
        }
        for (let i = 0; i < n2; i++) {
            const sk = passiveList[i];
            if (sk !== refs[idx]
                || (sk.model?.passive === true ? 1 : 0) !== passiveFlags[idx]
                || (passiveFlags[idx] === 1 && sk.semantic !== sems[idx])) {
                return false;
            }
            idx++;
        }
        return true;
    }
    const immutableModels = check.immutableModels;
    const ids = check.ids;
    const levels = check.levels;
    const names = check.names;
    let idx = 0;
    for (let listIdx = 0; listIdx < 2; listIdx++) {
        const list = listIdx === 0 ? skillsetList : passiveList;
        const len = listIdx === 0 ? n1 : n2;
        for (let i = 0; i < len; i++) {
            const sk = list[i];
            if (sk !== refs[idx]) return false;
            if (immutableModels[idx] === 1) {
                if ((sk.model?.passive === true ? 1 : 0) !== passiveFlags[idx]
                    || (passiveFlags[idx] === 1 && sk.semantic !== sems[idx])) {
                    return false;
                }
                idx++;
                continue;
            }
            const isPassive = sk?.fetchPassive?.() === true;
            if ((isPassive ? 1 : 0) !== passiveFlags[idx]) return false;
            if (isPassive) {
                if (sk.fetchSelfId?.() !== ids[idx]
                    || sk.fetchLevel?.() !== levels[idx]
                    || sk.fetchName?.() !== names[idx]
                    || sk.fetchSemantic?.() !== sems[idx]) {
                    return false;
                }
            }
            idx++;
        }
    }
    return true;
}

function postureSlot(posture) {
    if (!posture) return 'live';
    return posture.seated === true ? 'seated' : 'standing';
}

function collectActiveEffects(actor, outBuf) {
    const customList = EffectStore.list !== DEFAULT_EFFECT_LIST;
    if (customList) {
        const list = EffectStore.list(actor) || EMPTY_ARR;
        return { customList: true, effects: list, count: list.length, minExpiresAt: 0, hasComplex: true, now: 0 };
    }
    const store = actor.effects;
    if (!store || typeof store !== 'object') {
        return { customList: false, effects: EMPTY_ARR, count: 0, minExpiresAt: Infinity, hasComplex: false, now: 0 };
    }
    let now = 0;
    let count = 0;
    let minExpiresAt = Infinity;
    let hasComplex = false;
    let needsPrune = false;
    for (const k in store) {
        if (!HAS_OWN.call(store, k)) continue;
        const eff = store[k];
        if (eff?.expiresAt) {
            if (now === 0) now = Date.now();
            if (eff.expiresAt <= now) {
                needsPrune = true;
                break;
            }
            if (eff.expiresAt < minExpiresAt) minExpiresAt = eff.expiresAt;
        }
        outBuf[count++] = eff;
        if (eff?.conditionalStats?.length > 0 || eff?.situationalStats?.length > 0) hasComplex = true;
    }
    if (needsPrune) {
        const activeStore = EffectStore.prune(actor);
        count = 0;
        minExpiresAt = Infinity;
        hasComplex = false;
        for (const k in activeStore) {
            if (!HAS_OWN.call(activeStore, k)) continue;
            const eff = activeStore[k];
            outBuf[count++] = eff;
            if (eff?.expiresAt && eff.expiresAt < minExpiresAt) minExpiresAt = eff.expiresAt;
            if (eff?.conditionalStats?.length > 0 || eff?.situationalStats?.length > 0) hasComplex = true;
        }
    }
    return { customList: false, effects: outBuf, count, minExpiresAt, hasComplex, now };
}

function resolveSnapshot(actor, posture) {
    if (!actor || typeof actor !== 'object') return StatNative.EMPTY_SNAPSHOT;

    const useLocal = scratchEffectsBusy;
    if (!useLocal) scratchEffectsBusy = true;
    const effBuf = useLocal ? [] : scratchEffects;
    try {
        const effInfo = collectActiveEffects(actor, effBuf);
        const skillsetList = actor.skillset?.fetchSkills?.() || null;
        const passiveList = actor.fetchPassiveSkills?.() || null;

        const slotName = postureSlot(posture);
        const canCache = !effInfo.customList && !effInfo.hasComplex;
        const epoch = StatNative.catalogEpoch();
        const perActor = canCache ? actorCache.get(actor) : null;
        const cached = perActor ? perActor[slotName] : null;

        if (cached && cached.epoch === epoch && effInfo.now < cached.minExpiresAt && cached.effectCount === effInfo.count) {
            let effectsMatch = true;
            if (effInfo.count > 0) {
                const effs = effInfo.effects;
                const refs = cached.effRefs;
                const seqs = cached.effSeqs;
                const statsRefs = cached.effStatsRefs;
                for (let i = 0; i < effInfo.count; i++) {
                    const e = effs[i];
                    if (e !== refs[i] || e?.sequence !== seqs[i] || e?.stats !== statsRefs[i]) {
                        effectsMatch = false;
                        break;
                    }
                }
                if (effectsMatch && !matchesStatObjChecks(cached.statObjChecks)) {
                    effectsMatch = false;
                }
            }
            if (effectsMatch
                && matchesSkillCheck(cached.skillCheck, skillsetList, passiveList)
                && (cached.watchedGearMask === 0 || matchesActorGear(cached.gear, actor))
                && sameSituation(cached, actor, posture)) {
                return cached.snap;
            }
        }

        const evalResult = StatNative.evalHotActorStats(
            effInfo.effects,
            effInfo.count,
            skillsetList,
            passiveList,
            () => readActorGear(actor),
            (watchMask) => readActorSituation(actor, posture, watchMask),
            {
                gear: () => new GearContext(actor),
                situation: () => new SituationContext(actor, actor?.state, posture)
            }
        );

        if (canCache && evalResult.cacheable) {
            const skillCheck = captureSkillCheck(skillsetList, passiveList);
            if (!skillCheck.hasCustomSemantic) {
                const nEff = effInfo.count;
                let effRefs = EMPTY_ARR;
                let effSeqs = EMPTY_ARR;
                let effStatsRefs = EMPTY_ARR;
                let statObjChecks = EMPTY_ARR;
                if (nEff > 0) {
                    effRefs = new Array(nEff);
                    effSeqs = new Array(nEff);
                    effStatsRefs = new Array(nEff);
                    for (let i = 0; i < nEff; i++) {
                        const e = effInfo.effects[i];
                        effRefs[i] = e;
                        effSeqs[i] = e?.sequence;
                        effStatsRefs[i] = e?.stats;
                    }
                    statObjChecks = captureStatObjChecks(effInfo.effects, nEff);
                }
                const sit = evalResult.sitState;
                const entry = {
                    epoch: StatNative.catalogEpoch(),
                    snap: evalResult.snap,
                    minExpiresAt: effInfo.minExpiresAt,
                    effectCount: nEff,
                    effRefs,
                    effSeqs,
                    effStatsRefs,
                    statObjChecks,
                    skillCheck,
                    watchedCondMask: evalResult.watchedCondMask,
                    watchedGearMask: evalResult.watchedGearMask,
                    gear: evalResult.watchedGearMask !== 0 ? (evalResult.gearState || readActorGear(actor)) : null,
                    seated: sit ? sit.seated : false,
                    night: sit ? sit.night : false,
                    moving: sit ? sit.moving : false,
                    walking: sit ? sit.walking : false,
                    hp: sit ? sit.hp : 0,
                    maxHp: sit ? sit.maxHp : 0
                };
                let bucket = perActor;
                if (!bucket) {
                    bucket = { live: null, seated: null, standing: null };
                    actorCache.set(actor, bucket);
                }
                bucket[slotName] = entry;
            }
        }

        return evalResult.snap;
    } finally {
        if (!useLocal) {
            scratchEffects.length = 0;
            scratchEffectsBusy = false;
        }
    }
}

// posture: { seated } as if the actor sat or stood (a rest's choice,
// Automation's regen amounts); unset, its own state.
function multiplier(actor, stat, fallback = 1, posture = undefined) {
    return resolveSnapshot(actor, posture).multiplier(stat, fallback);
}

function add(actor, stat, fallback = 0, posture = undefined) {
    return resolveSnapshot(actor, posture).add(stat, fallback);
}

// Lisvus applies henna and additive skill modifiers before multipliers.
function baseStat(actor, stat, fallback = 0) {
    const getter = `fetch${stat[0]}${stat.slice(1).toLowerCase()}`;
    const base = Number(actor?.[getter]?.()) || fallback;
    const henna = Number(actor?.hennaStats?.[stat]) || 0;
    const snap = resolveSnapshot(actor, undefined);
    return Math.max(1, Math.round((base + henna + snap.add(stat, 0)) * snap.multiplier(`${stat}Mul`, 1)));
}

function situationalMultiplier(actor, stat, context = {}, fallback = 1) {
    if (!actor || typeof actor !== 'object') return fallback;
    const posCode = context?.behind
        ? StatNative.POS_BEHIND
        : context?.front
            ? StatNative.POS_FRONT
            : StatNative.POS_SIDE;
    // Fast path: 99%+ of actors have no active situational effects.
    if (EffectStore.list === DEFAULT_EFFECT_LIST) {
        const store = actor.effects;
        if (!store || typeof store !== 'object') return fallback;
        let hasSit = false;
        for (const k in store) {
            if (!HAS_OWN.call(store, k)) continue;
            if (store[k]?.situationalStats?.length > 0) {
                hasSit = true;
                break;
            }
        }
        if (!hasSit) return fallback;
    }
    const useLocal = scratchEffectsBusy;
    if (!useLocal) scratchEffectsBusy = true;
    const effBuf = useLocal ? [] : scratchEffects;
    try {
        const effInfo = collectActiveEffects(actor, effBuf);
        if (effInfo.count === 0) return fallback;
        return StatNative.evalHotSituationalMultiplier(
            effInfo.effects,
            effInfo.count,
            stat,
            posCode,
            fallback,
            () => readActorGear(actor),
            () => new GearContext(actor)
        );
    } finally {
        if (!useLocal) {
            scratchEffects.length = 0;
            scratchEffectsBusy = false;
        }
    }
}

// What stat evaluation reads apart from the gear, as one string: each stored effect
// (its sequence, renewed when it is replaced; an item passive by its key, as
// every stats rebuild recreates it from the gear), each passive skill and
// whether each of their conditions holds now. Equal keys and equal gear give
// equal values for every stat (CalculateStats.refresh).
function inputKey(actor) {
    const situation = new SituationContext(actor, actor?.state, undefined);
    let key = '';
    const conditions = (entries) => {
        for (const entry of entries || []) key += SkillRequirements.conditionMet(entry.condition, situation) ? '+' : '-';
    };
    for (const effect of Object.values(EffectStore.prune(actor))) {
        key += effect.type === 'item_passive' ? effect.key : effect.sequence;
        conditions(effect.conditionalStats);
        key += ',';
    }
    key += '|';
    for (const list of [actor?.skillset?.fetchSkills?.(), actor?.fetchPassiveSkills?.()]) {
        for (const skill of list || []) {
            if (skill?.fetchPassive?.() !== true) continue;
            const semantic = skill.fetchSemantic?.() || C4SkillRules.resolveCached({
                selfId: skill.fetchSelfId?.(),
                name: skill.fetchName?.(),
                level: skill.fetchLevel?.()
            });
            key += `${skill.fetchSelfId?.()}:${skill.fetchLevel?.()}`;
            conditions([semantic]);
            conditions(semantic.conditionalStats);
            key += ',';
        }
    }
    return key;
}

class GearContext {
    constructor(actor) {
        this.actor = actor;
        this.resolved = null;
    }

    load() {
        if (!this.resolved) this.resolved = readActorGear(this.actor);
        return this.resolved;
    }

    get weaponKind() { return this.load().weaponKind; }
    get armorKinds() { return this.load().armorKinds; }
    get setKind() { return this.load().setKind; }
    get shield() { return this.load().shield; }
}

class SituationContext {
    constructor(actor, state, posture = undefined) {
        this.actor = actor;
        this.state = state;
        this.posture = posture;
    }

    get hp() { return Number(this.actor?.fetchHp?.()) || 0; }
    get maxHp() { return Number(this.actor?.fetchMaxHp?.()) || 0; }
    get moving() { return this.posture ? false : !!this.state?.inMotion?.(); }
    get walking() { return this.posture ? false : !!this.state?.fetchWalkin?.(); }
    get seated() { return this.posture ? this.posture.seated === true : !!this.state?.fetchSeated?.(); }
    get night() { return readActorNight(this.actor); }
}

module.exports = {
    multiplier,
    add,
    baseStat,
    situationalMultiplier,
    inputKey
};
