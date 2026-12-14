'use strict';

// Required native Rust (`l2-napi` -> `l2-matchup-core::skill_selector`)
// combat skill selector & charge-plan engine shared live by Hot Mass Siege
// (`BotCombatUtility` -> `BotAI`, `BotPvpDefense`, `PartyArcherCombatPolicy`,
// `PartyPulling`) and Cold Combat (`ColdClassPolicy` -> `BackgroundResolver`).
//
// Worker-safe: zero eager Database / World / BotManager / Network / EffectStats imports.

const NativeAddon = require('../../../NativeAddon');
const { hasRequiredSkillItems } = require('../../Skills/SkillItemRequirements');
const Diagnostics = require('../Economy/EconomyDiagnostics');

const MAX_COMBAT_SKILLS = 256;
const SKILL_I32_STRIDE = 4;
const SKILL_F64_STRIDE = 9;
const CTX_I32_LEN = 12;
const CTX_F64_LEN = 20;
const OUT_I32_LEN = 28;
const OUT_F64_LEN = 9;
const NUM_VULNS = 9;

// Skill type codes matching crates/l2-matchup-core/src/skill_selector.rs.
const SKILL_TYPE_OTHER = 0;
const SKILL_TYPE_DAMAGE = 1;
const SKILL_TYPE_DAMAGE_EFFECT = 2;
const SKILL_TYPE_DEATH_LINK = 3;
const SKILL_TYPE_FATAL = 4;
const SKILL_TYPE_DRAIN = 5;
const SKILL_TYPE_BLOW = 6;
const SKILL_TYPE_EFFECT = 7;
const SKILL_TYPE_CHARGE = 8;

// Static skill flags.
const SFLAG_PASSIVE = 1 << 0;
const SFLAG_SPELL = 1 << 1;
const SFLAG_TARGET_ENEMY = 1 << 2;
const SFLAG_NOT_USED_IN_C4 = 1 << 3;
const SFLAG_UNDEAD_ONLY = 1 << 4;
const SFLAG_AREA_SOURCE = 1 << 5;
const SFLAG_IS_AURA = 1 << 6;
const SFLAG_HITS_AREA = 1 << 7;
const SFLAG_REQUIRES_REAR = 1 << 8;
const SFLAG_IS_DEBUFF = 1 << 9;
const SFLAG_SEMANTIC_DRAIN = 1 << 10;
const SFLAG_SEMANTIC_CHARGE = 1 << 11;
const SFLAG_HAS_HP_LIMIT = 1 << 12;
const SFLAG_HAS_ITEM_CONSUME = 1 << 13;

// Dynamic per-skill flags.
const DFLAG_BLOCKED_FEEDBACK = 1 << 0;
const DFLAG_REUSE_BLOCKED = 1 << 1;
const DFLAG_PREP_BLOCKED_FEEDBACK = 1 << 2;
const DFLAG_MISSING_ITEMS = 1 << 3;
const DFLAG_AURA_OUT_OF_AREA = 1 << 4;

// Role codes.
const ROLE_CODES = Object.freeze({
    mage: 1,
    archer: 2,
    dagger: 3,
    tank: 4,
    healer: 5,
    buffer: 6
});

// Mode flags.
const MODE_PVE = 1 << 0;
const MODE_PVP = 1 << 1;
const MODE_PARTY = 1 << 2;

// Stance codes.
const STANCE_CODES = Object.freeze({
    balanced: 0,
    aggressive: 1,
    defensive: 2,
    ranged: 3
});

// Turn flags.
const TFLAG_HAS_LOC = 1 << 0;
const TFLAG_IS_BEHIND_TARGET = 1 << 1;
const TFLAG_AVOID_AREA_DAMAGE = 1 << 2;
const TFLAG_TARGET_DEAD = 1 << 3;
const TFLAG_TARGET_UNDEAD = 1 << 4;
const TFLAG_SERVITOR_ACTIVE = 1 << 5;
const TFLAG_PRICE_ENABLED = 1 << 6;
const TFLAG_WANT_READY = 1 << 7;
const TFLAG_WANT_CHARGE = 1 << 8;
const TFLAG_COLLECT_REJECTED = 1 << 9;
const TFLAG_HAS_PRIORITIES = 1 << 10;
const TFLAG_IS_SINGLE_EVAL = 1 << 11;

// Winner reason bits.
const RBIT_IN_RANGE = 1 << 0;
const RBIT_MAGE_SPELL = 1 << 1;
const RBIT_RANGED_ATTACK = 1 << 2;
const RBIT_DAGGER_BLOW = 1 << 3;
const RBIT_TANK_CONTROL = 1 << 4;
const RBIT_POLICY_ADJ = 1 << 5;
const RBIT_DRAIN_RECOVERS = 1 << 6;
const RBIT_DRAIN_NO_MISSING = 1 << 7;
const RBIT_RESERVE_SERVITOR = 1 << 8;
const RBIT_TARGET_EFFICIENCY = 1 << 9;

const REJECT_REASONS = Object.freeze([
    '',
    'target_dead',
    'native_rejection_backoff',
    'reuse',
    'weapon',
    'rear_position_required',
    'charges',
    'missing_skill_items',
    'mp_budget',
    'out_of_range',
    'mp_price'
]);

const AREA_SOURCE_TARGETS = new Set(['area', 'front_area', 'aura']);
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
const ELEM_VULN_INDEX = Object.freeze({
    fire: 4,
    water: 5,
    wind: 6,
    earth: 7,
    holy: 8,
    dark: 9
});
const PHYS_TRAIT_BOW = 1;
const PHYS_TRAIT_DAGGER = 2;

const requireSelectorAddon = NativeAddon.createRequiredLoader([
    'NativeCombatSkillSet',
    'selectCombatSkillsEphemeral',
    'combatPolicyAdjustment',
    'combatManaPriceRate'
]);

let modCache = null;
function mods() {
    if (modCache) return modCache;
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    const skillTypeMap = new Map([
        [Rules.DAMAGE, SKILL_TYPE_DAMAGE],
        [Rules.DAMAGE_EFFECT, SKILL_TYPE_DAMAGE_EFFECT],
        [Rules.DEATH_LINK, SKILL_TYPE_DEATH_LINK],
        [Rules.FATAL, SKILL_TYPE_FATAL],
        [Rules.DRAIN, SKILL_TYPE_DRAIN],
        [Rules.BLOW, SKILL_TYPE_BLOW],
        [Rules.EFFECT, SKILL_TYPE_EFFECT],
        [Rules.CHARGE, SKILL_TYPE_CHARGE]
    ]);
    modCache = {
        Rules,
        skillTypeMap,
        WeaponMask: invoke('GameServer/Skills/WeaponMask'),
        ClassPolicy: invoke('GameServer/Bot/AI/BotClassPolicy'),
        Feedback: invoke('GameServer/Bot/AI/BotActionFeedback'),
        Roles: invoke('GameServer/Bot/AI/BotRoles'),
        BotRaidSafety: invoke('GameServer/Bot/AI/BotRaidSafety'),
        SkillModel: invoke('GameServer/Model/Skill')
    };
    return modCache;
}

let effectStatsMod = null;
function effectStats() {
    return effectStatsMod || (effectStatsMod = invoke('GameServer/Effects/EffectStats'));
}

// Reusable scratch buffers guarded against synchronous re-entry.
let scratchBusy = false;
const sSkillI32 = new Int32Array(MAX_COMBAT_SKILLS * SKILL_I32_STRIDE);
const sSkillF64 = new Float64Array(MAX_COMBAT_SKILLS * SKILL_F64_STRIDE);
const sCtxI32 = new Int32Array(CTX_I32_LEN);
const sCtxF64 = new Float64Array(CTX_F64_LEN);
const sTargetVulns = new Float64Array(NUM_VULNS);
const sDynFlags = new Uint8Array(MAX_COMBAT_SKILLS);
const sPriorityAdj = new Float64Array(MAX_COMBAT_SKILLS);
const sOutI32 = new Int32Array(OUT_I32_LEN);
const sOutF64 = new Float64Array(OUT_F64_LEN);
const sSoloScores = new Float64Array(MAX_COMBAT_SKILLS);
const EMPTY_PRIO = new Float64Array(0);

// WeakMap cache for real SkillModel arrays (validated by exact element identity).
const compiledArrayCache = new WeakMap();

function weaponVulnIdxOf(weaponKind) {
    if (weaponKind === 'Weapon.Bow') return 1;
    if (weaponKind === 'Weapon.Blunt' || weaponKind === 'Weapon.BigBlunt') return 2;
    if (weaponKind === 'Weapon.Knife') return 3;
    return 0;
}

function roleCodeOf(role) {
    return ROLE_CODES[role] || 0;
}

function modeFlagsOf(mode) {
    let flags = 0;
    const s = String(mode || '');
    if (s.endsWith('_pve')) flags |= MODE_PVE;
    if (s.endsWith('pvp')) flags |= MODE_PVP;
    if (s.startsWith('party')) flags |= MODE_PARTY;
    return flags;
}

function stanceCodeOf(stance) {
    return STANCE_CODES[stance] || 0;
}

function packSkillAt(m, skill, idx, i32Buf, f64Buf) {
    const iBase = idx * SKILL_I32_STRIDE;
    const fBase = idx * SKILL_F64_STRIDE;
    if (!skill) {
        i32Buf[iBase] = SFLAG_PASSIVE;
        i32Buf[iBase + 1] = 0;
        i32Buf[iBase + 2] = 0;
        i32Buf[iBase + 3] = 0;
        f64Buf[fBase] = NaN;
        for (let k = 1; k < SKILL_F64_STRIDE; k++) f64Buf[fBase + k] = 0;
        return;
    }

    const semantic = skill.fetchSemantic?.() || {};
    let flags = 0;
    if (skill.fetchPassive?.()) flags |= SFLAG_PASSIVE;
    if (skill.fetchSpell?.() === true) flags |= SFLAG_SPELL;
    if (skill.fetchTargetKind?.() === 'enemy') flags |= SFLAG_TARGET_ENEMY;
    if (semantic.notUsedInC4) flags |= SFLAG_NOT_USED_IN_C4;
    if (semantic.undeadOnly) flags |= SFLAG_UNDEAD_ONLY;
    const srcTarget = String(semantic.sourceTarget || '').toLowerCase();
    if (AREA_SOURCE_TARGETS.has(srcTarget)) flags |= SFLAG_AREA_SOURCE;
    if (semantic.sourceTarget === 'aura') flags |= SFLAG_IS_AURA;
    if (m.Rules.hitsArea(semantic)) flags |= SFLAG_HITS_AREA;
    if ((Number(semantic.requires?.condition) & 0x0008) !== 0) flags |= SFLAG_REQUIRES_REAR;
    if (semantic.effectType === 'debuff') flags |= SFLAG_IS_DEBUFF;
    if (semantic.skillType === 'drain') flags |= SFLAG_SEMANTIC_DRAIN;
    if (semantic.skillType === m.Rules.CHARGE) flags |= SFLAG_SEMANTIC_CHARGE;
    const hpLimit = semantic.condition?.actorHpPercentAtMost;
    if (hpLimit !== undefined) flags |= SFLAG_HAS_HP_LIMIT;
    const consumeId = Number(skill.fetchItemConsumeId?.()) || 0;
    const consumeCount = Number(skill.fetchItemConsumeCount?.()) || 0;
    if (consumeId && consumeCount > 0) flags |= SFLAG_HAS_ITEM_CONSUME;

    const skillType = m.skillTypeMap.get(skill.fetchSkillType?.()) || SKILL_TYPE_OTHER;
    const trait = semantic.trait;
    const elemVuln = ELEM_VULN_INDEX[trait] || 0;
    const physTrait = trait === 'bow' ? PHYS_TRAIT_BOW : trait === 'dagger' ? PHYS_TRAIT_DAGGER : 0;
    const allowedWeapons = (Number(semantic.requires?.weaponsAllowed) || 0) | 0;
    const reqCharges = Math.max(0, Number(semantic.requires?.charges) || 0) | 0;

    i32Buf[iBase] = flags | 0;
    i32Buf[iBase + 1] = (skillType | (elemVuln << 8) | (physTrait << 16)) | 0;
    i32Buf[iBase + 2] = allowedWeapons;
    i32Buf[iBase + 3] = reqCharges;

    f64Buf[fBase] = hpLimit !== undefined ? Number(hpLimit) : NaN;
    f64Buf[fBase + 1] = Math.max(0, Number(skill.fetchConsumedHp?.() || 0));
    f64Buf[fBase + 2] = Math.max(0, Number(skill.fetchConsumedMp?.() || 0));
    f64Buf[fBase + 3] = Number(skill.fetchDistance?.());
    f64Buf[fBase + 4] = Number(semantic.radius);
    f64Buf[fBase + 5] = Math.max(0, Number(skill.fetchPower?.() || 0));
    f64Buf[fBase + 6] = Number(skill.fetchHitTime?.()) || 0;
    f64Buf[fBase + 7] = Number(skill.fetchReuseTime?.()) || 0;
    f64Buf[fBase + 8] = Math.max(0, Number(semantic.maxCharges ?? skill.fetchPower?.()) || 0);
}

function compileSkillSet(skills) {
    const n = skills.length;
    if (n > MAX_COMBAT_SKILLS) {
        throw new RangeError(`Combat skill count (${n}) exceeds native bound (${MAX_COMBAT_SKILLS})`);
    }
    const m = mods();
    const mod = requireSelectorAddon();
    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    try {
        const iBuf = useLocal ? new Int32Array(Math.max(1, n) * SKILL_I32_STRIDE) : sSkillI32;
        const fBuf = useLocal ? new Float64Array(Math.max(1, n) * SKILL_F64_STRIDE) : sSkillF64;
        for (let i = 0; i < n; i++) packSkillAt(m, skills[i], i, iBuf, fBuf);
        return new mod.NativeCombatSkillSet(iBuf, fBuf, n);
    } finally {
        if (!useLocal) scratchBusy = false;
    }
}

function isPlainSkillModel(sk, SkillModel) {
    if (!(sk instanceof SkillModel) || Object.getPrototypeOf(sk) !== SkillModel.prototype) return false;
    const names = Object.getOwnPropertyNames(sk);
    for (let i = 0; i < names.length; i++) {
        const name = names[i];
        if (name !== 'model' && name !== 'semantic' && name !== 'coldRecord') return false;
    }
    return true;
}

function captureSkillSnap(sk) {
    const md = sk.model;
    return {
        ref: sk,
        model: md,
        semantic: sk.semantic,
        passive: md?.passive,
        spell: md?.spell,
        distance: md?.distance,
        hp: md?.hp,
        mp: md?.mp,
        hitTime: md?.hitTime,
        reuse: md?.reuse,
        power: md?.power,
        itemId: md?.itemId,
        itemCount: md?.itemCount
    };
}

function matchesSkillSnap(sk, snap) {
    if (sk !== snap.ref || sk.model !== snap.model || sk.semantic !== snap.semantic) return false;
    const md = sk.model;
    return md?.passive === snap.passive
        && md?.spell === snap.spell
        && md?.distance === snap.distance
        && md?.hp === snap.hp
        && md?.mp === snap.mp
        && md?.hitTime === snap.hitTime
        && md?.reuse === snap.reuse
        && md?.power === snap.power
        && md?.itemId === snap.itemId
        && md?.itemCount === snap.itemCount;
}

function getOrCompileSkillModelArray(m, skills) {
    const n = skills.length;
    if (n === 0 || n > MAX_COMBAT_SKILLS) return null;
    const SkillModel = m.SkillModel;
    const cached = compiledArrayCache.get(skills);
    if (cached && cached.snaps.length === n) {
        let same = true;
        for (let i = 0; i < n; i++) {
            const sk = skills[i];
            if (!matchesSkillSnap(sk, cached.snaps[i]) || !isPlainSkillModel(sk, SkillModel)) {
                same = false;
                break;
            }
        }
        if (same) return cached;
    }
    for (let i = 0; i < n; i++) {
        if (!isPlainSkillModel(skills[i], SkillModel)) return null;
    }
    const nativeSet = compileSkillSet(skills);
    const snaps = new Array(n);
    for (let i = 0; i < n; i++) snaps[i] = captureSkillSnap(skills[i]);
    const entry = {
        nativeSet,
        snaps,
        hasChargePrep: nativeSet.hasChargePrep,
        hasRearRequired: nativeSet.hasRearRequired,
        hasItemConsume: nativeSet.hasItemConsume,
        hasAura: nativeSet.hasAura
    };
    compiledArrayCache.set(skills, entry);
    return entry;
}

function fillTargetView(target, explicitView, neededVulnsMask, outVulns, outDefRatios) {
    for (let i = 0; i < NUM_VULNS; i++) outVulns[i] = 1;
    let physDefRatio = 1;
    let magDefRatio = 1;

    const view = explicitView || (target && typeof target.fetchHp === 'function' ? target.matchupTarget : target);
    if (view) {
        const vulns = view.vulnerabilities;
        if (vulns && neededVulnsMask) {
            for (let i = 0; i < NUM_VULNS; i++) {
                if ((neededVulnsMask & (1 << i)) === 0) continue;
                const raw = Number(vulns[VULN_STAT_LIST[i]]);
                outVulns[i] = Number.isFinite(raw) ? Math.max(0, raw) : 1;
            }
        }
        const baseP = Number(view.basePDef);
        const curP = Number(view.pDef);
        if (Number.isFinite(baseP) && baseP > 0 && Number.isFinite(curP) && curP > 0) {
            physDefRatio = baseP / curP;
        }
        const baseM = Number(view.baseMDef);
        const curM = Number(view.mDef);
        if (Number.isFinite(baseM) && baseM > 0 && Number.isFinite(curM) && curM > 0) {
            magDefRatio = baseM / curM;
        }
    } else if (target && typeof target.fetchHp === 'function') {
        if (neededVulnsMask) {
            const ES = effectStats();
            for (let i = 0; i < NUM_VULNS; i++) {
                if ((neededVulnsMask & (1 << i)) === 0) continue;
                const raw = Number(ES.multiplier(target, VULN_STAT_LIST[i], 1));
                outVulns[i] = Number.isFinite(raw) ? Math.max(0, raw) : 1;
            }
        }
        const pDef = Number(target.fetchCollectivePDef?.() ?? target.fetchPDef?.());
        const basePDef = Number(target.fetchPDef?.() ?? pDef);
        if (Number.isFinite(basePDef) && basePDef > 0 && Number.isFinite(pDef) && pDef > 0) {
            physDefRatio = basePDef / pDef;
        }
        const mDef = Number(target.fetchCollectiveMDef?.() ?? target.fetchMDef?.());
        const baseMDef = Number(target.fetchMDef?.() ?? mDef);
        if (Number.isFinite(baseMDef) && baseMDef > 0 && Number.isFinite(mDef) && mDef > 0) {
            magDefRatio = baseMDef / mDef;
        }
    }

    outDefRatios[0] = physDefRatio;
    outDefRatios[1] = magDefRatio;
}

function buildReasons(reasonBits, policyAdj, classProfile, effectiveness) {
    const reasons = [];
    reasons.push((reasonBits & RBIT_IN_RANGE) !== 0 ? 'in_range' : 'close_distance');
    if ((reasonBits & RBIT_MAGE_SPELL) !== 0) reasons.push('mage_spell');
    if ((reasonBits & RBIT_RANGED_ATTACK) !== 0) reasons.push('ranged_attack');
    if ((reasonBits & RBIT_DAGGER_BLOW) !== 0) reasons.push('dagger_blow');
    if ((reasonBits & RBIT_TANK_CONTROL) !== 0) reasons.push('tank_control');
    if ((reasonBits & RBIT_POLICY_ADJ) !== 0 && policyAdj !== 0) {
        reasons.push(`policy_${policyAdj > 0 ? 'up' : 'down'}:${policyAdj}`);
    }
    reasons.push(`class_mode:${classProfile.mode}`, `class_purpose:${classProfile.purpose}`);
    if ((reasonBits & RBIT_DRAIN_RECOVERS) !== 0) reasons.push('drain_recovers_hp');
    else if ((reasonBits & RBIT_DRAIN_NO_MISSING) !== 0) reasons.push('drain_no_missing_hp');
    if ((reasonBits & RBIT_RESERVE_SERVITOR) !== 0) reasons.push('reserve_for_servitor');
    if ((reasonBits & RBIT_TARGET_EFFICIENCY) !== 0) {
        reasons.push(`target_efficiency:${effectiveness.toFixed(2)}`);
    }
    return reasons;
}

function distance2d(a, b) {
    if (!a?.fetchLocX || !b?.fetchLocX) return 0;
    const dx = a.fetchLocX() - b.fetchLocX();
    const dy = a.fetchLocY() - b.fetchLocY();
    return Math.sqrt((dx * dx) + (dy * dy));
}

function selectTurn(bot, target, role, policy, options, priceHelpers) {
    const m = mods();
    const isSingle = options.isSingle === true;
    if (isSingle && (!options.singleSkill || options.singleSkill.fetchPassive?.())) {
        return null;
    }
    const skills = isSingle ? [options.singleSkill] : (bot?.skillset?.skills || []);
    const n = skills.length;
    if (n === 0) {
        return options.wantCharge && options.wantReady ? { ready: null, charge: null } : null;
    }
    if (n > MAX_COMBAT_SKILLS) {
        throw new RangeError(`Combat skill count (${n}) exceeds native bound (${MAX_COMBAT_SKILLS})`);
    }

    const classProfile = policy.classProfile || m.ClassPolicy.profileFor(bot, policy);
    const weaponMask = m.WeaponMask.weaponMaskFor(bot);
    const weaponKind = bot?.backpack?.fetchTotalWeaponKind?.() || '';
    const weaponVulnIdx = weaponVulnIdxOf(weaponKind);
    const stance = policy.stance || policy.combatStance || 'balanced';
    const priorities = policy.skillPriorities;
    const hasPriorities = !!priorities && Object.keys(priorities).length > 0;

    const cachedSet = isSingle ? null : getOrCompileSkillModelArray(m, skills);
    const mod = cachedSet ? null : requireSelectorAddon();

    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    try {
        const ctxI32 = useLocal ? new Int32Array(CTX_I32_LEN) : sCtxI32;
        const ctxF64 = useLocal ? new Float64Array(CTX_F64_LEN) : sCtxF64;
        const targetVulns = useLocal ? new Float64Array(NUM_VULNS) : sTargetVulns;
        const dynFlags = useLocal ? new Uint8Array(n) : sDynFlags;
        const prioBuf = hasPriorities ? (useLocal ? new Float64Array(n) : sPriorityAdj) : EMPTY_PRIO;
        const outI32 = useLocal ? new Int32Array(OUT_I32_LEN) : sOutI32;
        const outF64 = useLocal ? new Float64Array(OUT_F64_LEN) : sOutF64;
        let epSkillI32 = null;
        let epSkillF64 = null;

        let neededVulnsMask = 0;
        let needRearCheck = false;
        let needItemCheck = false;
        let needAuraCheck = false;
        if (cachedSet) {
            neededVulnsMask = cachedSet.nativeSet.neededVulnsMask(weaponVulnIdx);
            needRearCheck = cachedSet.hasRearRequired;
            needItemCheck = cachedSet.hasItemConsume;
            needAuraCheck = cachedSet.hasAura;
        } else {
            epSkillI32 = useLocal ? new Int32Array(n * SKILL_I32_STRIDE) : sSkillI32;
            epSkillF64 = useLocal ? new Float64Array(n * SKILL_F64_STRIDE) : sSkillF64;
            neededVulnsMask = 0x1FF;
            for (let i = 0; i < n; i++) {
                packSkillAt(m, skills[i], i, epSkillI32, epSkillF64);
                const fl = epSkillI32[i * SKILL_I32_STRIDE];
                if ((fl & SFLAG_REQUIRES_REAR) !== 0) needRearCheck = true;
                if ((fl & SFLAG_HAS_ITEM_CONSUME) !== 0) needItemCheck = true;
                if ((fl & SFLAG_IS_AURA) !== 0) needAuraCheck = true;
            }
        }

        const hasLoc = Boolean(bot?.fetchLocX && target?.fetchLocX);
        const hasFeedback = m.Feedback.hasFailures(bot);
        const hasCanUse = typeof bot?.canUseSkill === 'function';
        const hasBackpackItemLookup = needItemCheck && typeof bot?.backpack?.fetchItemFromSelfId === 'function';
        const hasAreaCheck = needAuraCheck && hasLoc && role === 'mage' && typeof bot?.attack?.isWithinSkillArea === 'function';

        let anyLiveCandidate = false;
        for (let i = 0; i < n; i++) {
            const sk = skills[i];
            if (!sk || sk.fetchPassive?.()) {
                dynFlags[i] = 0;
                if (hasPriorities) prioBuf[i] = 0;
                continue;
            }
            let df = 0;
            if (hasFeedback) {
                if (m.Feedback.blocked(bot, target, sk)) df |= DFLAG_BLOCKED_FEEDBACK;
                if (options.wantCharge && m.Feedback.blocked(bot, bot, sk)) df |= DFLAG_PREP_BLOCKED_FEEDBACK;
            }
            if (hasCanUse && bot.canUseSkill(sk) === false) df |= DFLAG_REUSE_BLOCKED;
            if (hasBackpackItemLookup && !hasRequiredSkillItems(bot, sk)) df |= DFLAG_MISSING_ITEMS;
            if (hasAreaCheck && sk.fetchSpell?.() === true) {
                const sem = sk.fetchSemantic?.();
                if (sem?.sourceTarget === 'aura') {
                    const r = Number(sem.radius);
                    if (Number.isFinite(r) && r >= 0 && bot.attack.isWithinSkillArea(bot, target, r) === false) {
                        df |= DFLAG_AURA_OUT_OF_AREA;
                    }
                }
            }
            dynFlags[i] = df;
            if ((df & (DFLAG_BLOCKED_FEEDBACK | DFLAG_REUSE_BLOCKED | DFLAG_MISSING_ITEMS)) === 0) {
                anyLiveCandidate = true;
            }
            if (hasPriorities) {
                const id = String(sk.fetchSelfId?.() || '');
                prioBuf[i] = Number(priorities[id] || 0);
            }
        }

        // Determine mana pricing eligibility only when at least one skill is usable (matches BotCombatUtility.select).
        let priceCtx = null;
        if (!isSingle && anyLiveCandidate) {
            const shouldPrice = policy.pvp !== true
                && !String(classProfile.mode || '').endsWith('pvp')
                && policy.raid !== true
                && !m.BotRaidSafety.isProtectedRaidEntity(target)
                && policy.priceMana !== false
                && stance === 'balanced'
                && !hasPriorities;
            if (shouldPrice) {
                priceCtx = priceHelpers.priceContext(bot, target, { ...policy, classProfile });
            }
        }

        const defRatios = [1, 1];
        const explicitView = (isSingle || !options.wantReady) ? (policy.matchupTarget || null) : null;
        fillTargetView(target, explicitView, neededVulnsMask, targetVulns, defRatios);

        const targetDead = target?.isDead?.() === true || target?.state?.fetchDead?.() === true || target?.fetchHp?.() <= 0;
        const targetUndead = target?.fetchUndead?.() === true;
        const servitorActive = classProfile.purpose === 'servitor' && Boolean(bot?.summon && !bot.summon.isDead?.());
        const collectRejected = Array.isArray(policy.rejectedAlternatives);

        let turnFlags = 0;
        if (hasLoc) turnFlags |= TFLAG_HAS_LOC;
        if (needRearCheck && bot?.attack?.isBehindTarget?.(bot, target) === true) turnFlags |= TFLAG_IS_BEHIND_TARGET;
        if (policy.avoidAreaDamage === true) turnFlags |= TFLAG_AVOID_AREA_DAMAGE;
        if (targetDead) turnFlags |= TFLAG_TARGET_DEAD;
        if (targetUndead) turnFlags |= TFLAG_TARGET_UNDEAD;
        if (servitorActive) turnFlags |= TFLAG_SERVITOR_ACTIVE;
        if (priceCtx) turnFlags |= TFLAG_PRICE_ENABLED;
        if (options.wantReady) turnFlags |= TFLAG_WANT_READY;
        if (options.wantCharge) turnFlags |= TFLAG_WANT_CHARGE;
        if (collectRejected) turnFlags |= TFLAG_COLLECT_REJECTED;
        if (hasPriorities) turnFlags |= TFLAG_HAS_PRIORITIES;
        if (isSingle) turnFlags |= TFLAG_IS_SINGLE_EVAL;

        ctxI32[0] = roleCodeOf(role);
        ctxI32[1] = modeFlagsOf(classProfile.mode);
        ctxI32[2] = stanceCodeOf(stance);
        ctxI32[3] = weaponMask | 0;
        ctxI32[4] = weaponVulnIdx;
        ctxI32[5] = turnFlags;
        ctxI32[6] = isSingle ? 0 : -1;
        ctxI32[7] = collectRejected ? policy.rejectedAlternatives.length : 0;

        ctxF64[0] = Number(bot?.fetchHp?.());
        ctxF64[1] = Number(bot?.fetchMaxHp?.());
        ctxF64[2] = Number(bot?.fetchMp?.() || 0);
        ctxF64[3] = Number(bot?.fetchMaxMp?.() || 0);
        ctxF64[4] = Math.max(0, Number(bot?.fetchCharges?.() ?? bot?.charges ?? 0) || 0);
        ctxF64[5] = hasLoc ? distance2d(bot, target) : 0;
        ctxF64[6] = m.ClassPolicy.offensiveMpReserve(classProfile, role, !!policy.pvp);
        ctxF64[7] = m.ClassPolicy.reserveRatio(role);
        ctxF64[8] = defRatios[0];
        ctxF64[9] = defRatios[1];

        if (priceCtx) {
            ctxF64[10] = priceCtx.pAtk;
            ctxF64[11] = priceCtx.pDef;
            ctxF64[12] = priceCtx.mAtk;
            ctxF64[13] = priceCtx.mDef;
            ctxF64[14] = priceCtx.targetHp;
            ctxF64[15] = priceCtx.attackRate;
            ctxF64[16] = priceCtx.atkSpd;
            ctxF64[17] = priceCtx.castSpd;
            ctxF64[18] = Number(priceCtx.huntTargets) || 0;
            ctxF64[19] = priceCtx.restMsPerMp;
        } else {
            ctxF64[10] = 0;
            ctxF64[11] = 0;
            ctxF64[12] = 0;
            ctxF64[13] = 0;
            ctxF64[14] = 0;
            ctxF64[15] = 0;
            ctxF64[16] = 300;
            ctxF64[17] = 333;
            ctxF64[18] = 0;
            ctxF64[19] = 0;
        }

        if (cachedSet) {
            cachedSet.nativeSet.selectTurn(ctxI32, ctxF64, targetVulns, dynFlags, prioBuf, outI32, outF64);
        } else {
            mod.selectCombatSkillsEphemeral(epSkillI32, epSkillF64, n, ctxI32, ctxF64, targetVulns, dynFlags, prioBuf, outI32, outF64);
        }

        // Propagate Diagnostics mana_price counts and rejectedAlternatives in exact order.
        const mpRejCount = outI32[10];
        if (mpRejCount > 0 && Diagnostics.active()) {
            const diagRole = classProfile.role || 'unknown';
            for (let k = 0; k < mpRejCount; k++) Diagnostics.count('mana_price', 'rejected', diagRole);
        }
        if (collectRejected) {
            const rejCount = outI32[9];
            for (let k = 0; k < rejCount; k++) {
                const sIdx = outI32[12 + k];
                const rCode = outI32[20 + k];
                policy.rejectedAlternatives.push({
                    skillId: skills[sIdx]?.fetchSelfId?.(),
                    reason: REJECT_REASONS[rCode] || 'unknown'
                });
            }
        }

        let ready = null;
        const readyIdx = outI32[0];
        if (readyIdx >= 0) {
            const reasonBits = outI32[3] >>> 0;
            const policyAdj = outI32[1];
            const effectiveness = outF64[5];
            ready = {
                skill: skills[readyIdx],
                score: outF64[0],
                reasons: buildReasons(reasonBits, policyAdj, classProfile, effectiveness),
                cost: outF64[1],
                range: outF64[2],
                approachDistance: outF64[3],
                power: outF64[4],
                effectiveness,
                intent: outI32[4] === 1 ? 'damage_and_sustain' : 'damage',
                policyAdjustment: policyAdj,
                classAdjustment: outF64[8],
                classMode: classProfile.mode
            };
        }

        if (!options.wantCharge) return ready;

        let charge = null;
        const prepIdx = outI32[5];
        if (prepIdx >= 0) {
            const spenderIdx = outI32[6];
            charge = {
                skill: skills[prepIdx],
                spender: skills[spenderIdx],
                requiredCharges: outI32[7],
                castsRemaining: outI32[8],
                totalMp: outF64[6],
                score: outF64[7],
                reason: 'prepare_available_attack'
            };
        }
        return options.wantReady ? { ready, charge } : charge;
    } finally {
        if (!useLocal) scratchBusy = false;
    }
}

// Fast zero-closure cold combat selector for ColdClassPolicy.select.
function selectCold(cached, opts) {
    const n = cached.skillSelfIds.length;
    if (n === 0) return null;
    if (opts.prepare && !cached.hasChargePrep) return null;

    const modeKey = `${opts.party ? 'party' : 'solo'}_${opts.pvp ? 'pvp' : 'pve'}`;
    let mp = cached.modeData.get(modeKey);
    if (!mp) {
        const m = mods();
        const classProfile = m.ClassPolicy.profileFor(cached.actor, { mode: modeKey });
        const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
        mp = {
            modeKey,
            modeFlags: modeFlagsOf(modeKey),
            classProfile,
            reserveRatio: m.ClassPolicy.offensiveMpReserve(classProfile, cached.role, opts.pvp === true),
            defensiveReserveRatio: m.ClassPolicy.reserveRatio(cached.role),
            sitsForMana: RestPolicy.sitsForMana(cached.actor, opts.party === true),
            isServitor: classProfile.purpose === 'servitor'
        };
        cached.modeData.set(modeKey, mp);
    }

    const mob = opts.mob;
    const isRaid = mob?.raidBossMaxHp != null;
    const shouldPrice = opts.pvp !== true && !isRaid;
    const targetHp = mob ? Number(opts.mobHp ?? mob.maxHp) : NaN;
    const pDef = mob ? Number(mob.pDef) : NaN;
    const mDef = mob ? Number(mob.mDef) : NaN;
    const pAtk = cached.pAtk;
    const hasPrice = shouldPrice && pAtk > 0 && pDef > 0 && mDef > 0 && targetHp > 0;

    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    try {
        const ctxI32 = useLocal ? new Int32Array(CTX_I32_LEN) : sCtxI32;
        const ctxF64 = useLocal ? new Float64Array(CTX_F64_LEN) : sCtxF64;
        const targetVulns = useLocal ? new Float64Array(NUM_VULNS) : sTargetVulns;
        const dynFlags = useLocal ? new Uint8Array(n) : sDynFlags;
        const outI32 = useLocal ? new Int32Array(OUT_I32_LEN) : sOutI32;
        const outF64 = useLocal ? new Float64Array(OUT_F64_LEN) : sOutF64;

        const cooldowns = opts.cooldowns;
        const time = opts.time;
        const selfIds = cached.skillSelfIds;
        if (cooldowns) {
            for (let i = 0; i < n; i++) {
                const readyAt = Number(cooldowns[selfIds[i]] || 0);
                dynFlags[i] = !(readyAt <= time) ? DFLAG_REUSE_BLOCKED : 0;
            }
        } else {
            dynFlags.fill(0, 0, n);
        }

        const vulnsMask = cached.neededVulnsMask;
        for (let i = 0; i < NUM_VULNS; i++) targetVulns[i] = 1;
        let physDefRatio = 1;
        let magDefRatio = 1;
        if (mob) {
            const mv = mob.vulnerabilities;
            if (mv && vulnsMask) {
                for (let i = 0; i < NUM_VULNS; i++) {
                    if ((vulnsMask & (1 << i)) === 0) continue;
                    const raw = Number(mv[VULN_STAT_LIST[i]]);
                    targetVulns[i] = Number.isFinite(raw) ? Math.max(0, raw) : 1;
                }
            }
            const baseP = Number(mob.basePDef);
            if (Number.isFinite(baseP) && baseP > 0 && pDef > 0) physDefRatio = baseP / pDef;
            const baseM = Number(mob.baseMDef);
            if (Number.isFinite(baseM) && baseM > 0 && mDef > 0) magDefRatio = baseM / mDef;
        }

        const targetDead = Boolean(mob && targetHp <= 0);
        const servitorActive = mp.isServitor && Boolean(opts.summon?.active && !(Number(opts.summon.hp) <= 0));
        let turnFlags = opts.prepare ? TFLAG_WANT_CHARGE : TFLAG_WANT_READY;
        if (targetDead) turnFlags |= TFLAG_TARGET_DEAD;
        if (mob?.undead === true) turnFlags |= TFLAG_TARGET_UNDEAD;
        if (servitorActive) turnFlags |= TFLAG_SERVITOR_ACTIVE;
        if (hasPrice) turnFlags |= TFLAG_PRICE_ENABLED;

        ctxI32[0] = cached.roleCode;
        ctxI32[1] = mp.modeFlags;
        ctxI32[2] = 0; // balanced
        ctxI32[3] = cached.weaponMask;
        ctxI32[4] = cached.weaponVulnIdx;
        ctxI32[5] = turnFlags;
        ctxI32[6] = -1;
        ctxI32[7] = 0;

        ctxF64[0] = Number(opts.hp);
        ctxF64[1] = cached.maxHp;
        ctxF64[2] = Number(opts.mp || 0);
        ctxF64[3] = cached.maxMp;
        ctxF64[4] = Math.max(0, Number(opts.charges || 0) || 0);
        ctxF64[5] = 0;
        ctxF64[6] = mp.reserveRatio;
        ctxF64[7] = mp.defensiveReserveRatio;
        ctxF64[8] = physDefRatio;
        ctxF64[9] = magDefRatio;

        if (hasPrice) {
            const huntTargets = opts.hunt && opts.party && !opts.pvp && !isRaid && cached.roleCode === 1
                ? Math.max(1, Number(mob?.pull) || 1)
                : 0;
            const basicHit = Math.max(0, Math.round(70 * pAtk / pDef));
            const attackRate = cached.usesCasterWeapon ? 0
                : Math.min(targetHp, basicHit) / cached.normalAttackMs;
            let restMsPerMp = 0;
            if (mp.sitsForMana) {
                const seated = cached.seatedMpPerMs();
                if (seated > 0) {
                    const spent = Math.max(0, Math.min(1, 1 - ((Number(opts.mp) || 0) / Math.max(1, cached.maxMp || 1))));
                    restMsPerMp = (huntTargets ? (1 + spent) / 2 : spent) / seated;
                }
            }
            ctxF64[10] = pAtk;
            ctxF64[11] = pDef;
            ctxF64[12] = cached.mAtk;
            ctxF64[13] = mDef;
            ctxF64[14] = targetHp;
            ctxF64[15] = attackRate;
            ctxF64[16] = cached.atkSpd;
            ctxF64[17] = cached.castSpd;
            ctxF64[18] = huntTargets;
            ctxF64[19] = restMsPerMp;
        } else {
            ctxF64[10] = 0;
            ctxF64[11] = 0;
            ctxF64[12] = 0;
            ctxF64[13] = 0;
            ctxF64[14] = 0;
            ctxF64[15] = 0;
            ctxF64[16] = 300;
            ctxF64[17] = 333;
            ctxF64[18] = 0;
            ctxF64[19] = 0;
        }

        cached.nativeSet.selectTurn(ctxI32, ctxF64, targetVulns, dynFlags, EMPTY_PRIO, outI32, outF64);

        const mpRejCount = outI32[10];
        if (mpRejCount > 0 && Diagnostics.active()) {
            const diagRole = mp.classProfile.role || 'unknown';
            for (let k = 0; k < mpRejCount; k++) Diagnostics.count('mana_price', 'rejected', diagRole);
        }

        if (opts.prepare) {
            const prepIdx = outI32[5];
            return prepIdx >= 0 ? cached.coldRecords[prepIdx] : null;
        }
        const readyIdx = outI32[0];
        if (readyIdx < 0) return null;
        return {
            skill: cached.coldRecords[readyIdx],
            magic: cached.skillIsSpell[readyIdx] === 1,
            reasons: buildReasons(outI32[3] >>> 0, outI32[1], mp.classProfile, outF64[5]),
            score: outF64[0]
        };
    } finally {
        if (!useLocal) scratchBusy = false;
    }
}

function soloAttackScoresCold(cached, summonActive) {
    const n = cached.skillSelfIds.length;
    if (n === 0) return {};
    const pAtk = cached.pAtk;
    if (!(pAtk > 0)) return {};

    let mp = cached.modeData.get('solo_pve');
    if (!mp) {
        const m = mods();
        const classProfile = m.ClassPolicy.profileFor(cached.actor, { mode: 'solo_pve' });
        const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
        mp = {
            modeKey: 'solo_pve',
            modeFlags: MODE_PVE,
            classProfile,
            reserveRatio: m.ClassPolicy.offensiveMpReserve(classProfile, cached.role, false),
            defensiveReserveRatio: m.ClassPolicy.reserveRatio(cached.role),
            sitsForMana: RestPolicy.sitsForMana(cached.actor, false),
            isServitor: classProfile.purpose === 'servitor'
        };
        cached.modeData.set('solo_pve', mp);
    }

    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    try {
        const ctxI32 = useLocal ? new Int32Array(CTX_I32_LEN) : sCtxI32;
        const ctxF64 = useLocal ? new Float64Array(CTX_F64_LEN) : sCtxF64;
        const outScores = useLocal ? new Float64Array(n) : sSoloScores;

        let turnFlags = TFLAG_TARGET_UNDEAD | TFLAG_PRICE_ENABLED;
        if (mp.isServitor && summonActive) turnFlags |= TFLAG_SERVITOR_ACTIVE;

        ctxI32[0] = cached.roleCode;
        ctxI32[1] = MODE_PVE;
        ctxI32[2] = 0;
        ctxI32[3] = cached.weaponMask;
        ctxI32[4] = cached.weaponVulnIdx;
        ctxI32[5] = turnFlags;
        ctxI32[6] = -1;
        ctxI32[7] = 0;

        ctxF64[0] = cached.maxHp;
        ctxF64[1] = cached.maxHp;
        ctxF64[2] = cached.maxMp;
        ctxF64[3] = cached.maxMp;
        ctxF64[4] = 0;
        ctxF64[5] = 0;
        ctxF64[6] = mp.reserveRatio;
        ctxF64[7] = mp.defensiveReserveRatio;
        ctxF64[8] = 1;
        ctxF64[9] = 1;

        const targetHp = 1e12;
        const pDef = 1000;
        const mDef = 1000;
        const basicHit = Math.max(0, Math.round(70 * pAtk / pDef));
        const attackRate = cached.usesCasterWeapon ? 0
            : Math.min(targetHp, basicHit) / cached.normalAttackMs;

        ctxF64[10] = pAtk;
        ctxF64[11] = pDef;
        ctxF64[12] = cached.mAtk;
        ctxF64[13] = mDef;
        ctxF64[14] = targetHp;
        ctxF64[15] = attackRate;
        ctxF64[16] = cached.atkSpd;
        ctxF64[17] = cached.castSpd;
        ctxF64[18] = 0;
        ctxF64[19] = 0; // full MP -> restShare(maxMp, maxMp) === 0

        cached.nativeSet.soloAttackScores(ctxI32, ctxF64, outScores);

        const out = {};
        const selfIds = cached.skillSelfIds;
        for (let i = 0; i < n; i++) {
            const v = outScores[i];
            if (Number.isFinite(v)) out[selfIds[i]] = v;
        }
        return out;
    } finally {
        if (!useLocal) scratchBusy = false;
    }
}

function policyAdjustment(skill, role, range, cost, maxMp, policy = {}) {
    const m = mods();
    const mod = requireSelectorAddon();
    const skillId = String(skill?.fetchSelfId?.() || '');
    const priorities = policy.skillPriorities || {};
    const priority = Number(priorities[skillId] || 0);
    const stance = policy.stance || policy.combatStance || 'balanced';
    return mod.combatPolicyAdjustment(
        Math.max(0, Number(skill?.fetchPower?.() || 0)),
        Number(range) || 0,
        Number(cost) || 0,
        Number(maxMp) || 0,
        priority,
        stanceCodeOf(stance),
        m.ClassPolicy.reserveRatio(role)
    );
}

function manaPrice(context, decision, totalMp = decision.cost, extraMs = 0) {
    if (!context) return null;
    const m = mods();
    const mod = requireSelectorAddon();
    const skill = decision.skill;
    const spell = skill.fetchSpell?.() === true;
    const isBlow = skill.fetchSkillType?.() === m.Rules.BLOW;
    const hitsArea = m.Rules.hitsArea(skill.fetchSemantic?.());
    const pDefRaw = Number(context.pDef);
    const mDefRaw = Number(context.mDef);
    const rate = mod.combatManaPriceRate(
        spell,
        isBlow,
        hitsArea,
        Number(skill.fetchHitTime?.()) || 0,
        Number(decision.power) || 0,
        Number(decision.effectiveness) || 0,
        Number(totalMp) || 0,
        Number(extraMs) || 0,
        Number(context.pAtk) || 0,
        Number.isFinite(pDefRaw) ? pDefRaw : 1,
        Number(context.mAtk) || 0,
        Number.isFinite(mDefRaw) ? mDefRaw : 1,
        Number(context.targetHp) || 0,
        Number(context.atkSpd) || 1,
        Number(context.castSpd) || 1,
        Number(context.huntTargets) || 0,
        Number(context.restMsPerMp) || 0
    );
    const attackRate = Number(context.attackRate);
    return { rate, attackRate: context.attackRate, pays: rate > attackRate };
}

module.exports = {
    compileSkillSet,
    selectTurn,
    selectCold,
    soloAttackScoresCold,
    policyAdjustment,
    manaPrice,
    roleCodeOf,
    weaponVulnIdxOf
};
