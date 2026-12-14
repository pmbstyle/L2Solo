'use strict';

// Cold monster combat core backed by Rust `l2-cold-world-core` over shared
// `Arc<StaticWorldData>` (zero per-worker `SkillModel` caches).
const Formulas = invoke('GameServer/Formulas');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const NpcCombatChoice = invoke('GameServer/Npc/NpcCombatChoice');
const HitRules = invoke('GameServer/Combat/HitRules');
const CombatantView = invoke('GameServer/Combat/CombatantView');
const Pull = invoke('GameServer/Bot/AI/BotPullEstimate');
const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const WorldDataNative = invoke('GameServer/WorldDataNative');
const Diagnostics = require('../Economy/EconomyDiagnostics');

const { VULN_STAT_LIST, VULN_INDEX, CHOICE_AI_CODE, RESIST_STAT_CODE } = WorldDataNative;
const AI_NAMES = Object.freeze(['fighter', 'mage', 'balanced', 'archer']);
const KIND_NAMES = Object.freeze(['hard_control', 'sleep', 'root', 'mute', 'debuff', 'damage', 'buff']);
const BUFF_MUL = Object.freeze([['pAtkMul', 'pAtk'], ['pDefMul', 'pDef'], ['mAtkMul', 'mAtk'],
    ['mDefMul', 'mDef'], ['pAtkSpdMul', 'atkSpd'], ['castSpdMul', 'castSpd'], ['mCritRateMul', 'mCritRate']]);
const BUFF_ADD = Object.freeze([['pEvasionRateAdd', 'evasion'], ['pAccuracyCombatAdd', 'accur'], ['reflectDam', 'reflectDam']]);

let scratchBusy = false;
const mixParams = new Float64Array(34), mixFlags = new Uint32Array(4), mixOut = new Float64Array(8);
const actParams = new Float64Array(41), actFlags = new Uint32Array(5), vulnsBuf = new Float64Array(9);
const ctrlParams = new Float64Array(10), ctrlFlags = new Uint32Array(2), resistOut = [0, 1, NaN];
const EMPTY_U32 = new Uint32Array(0), EMPTY_F64 = new Float64Array(0), EMPTY_STR = Object.freeze([]);
const NATIVE_MATH_RANDOM = Math.random;
const customRng = rng => (typeof rng === 'function' && rng !== NATIVE_MATH_RANDOM ? rng : null);
const knownNum = v => (v !== null && v !== undefined && Number.isFinite(Number(v)) ? Number(v) : NaN);

function writeView(buf, off, v) {
    buf[off] = v.pAtk; buf[off + 1] = v.pAtkRnd; buf[off + 2] = v.mAtk; buf[off + 3] = v.pDef;
    buf[off + 4] = v.mDef; buf[off + 5] = v.critRate; buf[off + 6] = v.critDamageMul;
    buf[off + 7] = v.critDamageAdd; buf[off + 8] = v.mCritRate; buf[off + 9] = v.dex;
    buf[off + 10] = v.shieldPDef; buf[off + 11] = v.shieldRate;
}

function packCommonMob(p, v, mob, attacker, target, at, hasSkills, bow, wpnIdx) {
    const profile = target.profile;
    writeView(p, 0, attacker);
    writeView(p, 12, Profile.defenderView(profile, at, target));
    const sources = Profile.hitSources(target, at);
    if (!hasSkills) {
        v.fill(1);
        if (wpnIdx > 0) v[wpnIdx - 1] = Profile.statMultiplier(profile, VULN_STAT_LIST[wpnIdx - 1], at, sources);
    } else {
        for (let i = 0; i < 9; i++) v[i] = Profile.statMultiplier(profile, VULN_STAT_LIST[i], at, sources);
    }
    p[24] = knownNum(mob.accur); p[25] = knownNum(profile.evasion);
    p[26] = Number(profile.maxHp) || 0; p[27] = Number(profile.level) || 1;
    p[28] = bow ? 0 : Profile.hitStatAdd(target, 'reflectDam', at);
    p[29] = Number(mob.level) || 1; p[30] = Pull.packOf(mob);
    p[31] = Number(mob.atkSpd) || 0; p[32] = Number(mob.castSpd) || 0;
    return sources;
}

function mobHitModifier(mob, target, at, { magic = false, skill = false, trait = '' } = {}) {
    return HitRules.targetModifier({ magic, skill, trait, weaponKind: String(mob?.weaponKind || '') },
        stat => Profile.statMultiplier(target.profile, stat, at, Profile.hitSources(target, at)), () => 1);
}

function coldMobFight(mob, saved = null) {
    const ws = WorldDataNative.current(), npcId = ws.ensureNpcCold(mob?.selfId);
    const hasSkills = npcId > 0 && ws.world.npcColdSkillCount(npcId) > 0;
    const aiCode = hasSkills ? ws.coldWorld.mobAiType(npcId, Number(mob?.atkRadius) || 0, CHOICE_AI_CODE[mob?.aiType] ?? 255) : 0;
    return {
        npcId, hasSkills,
        get skills() { return npcId > 0 ? invoke('GameServer/Npc/NpcSkills').combatSkillsFor({ fetchSelfId: () => npcId }) : []; },
        mp: saved ? Number(saved.mp ?? mob.maxMp) || 0 : Number(mob.maxMp) || 0, mpAt: 0,
        maxMp: Number(mob.maxMp) || 0, revMp: Number(mob.revMp) || 0,
        heldUntil: Number(saved?.heldFor) || 0, dots: (saved?.dots || []).map(dot => ({ ...dot })),
        cooldowns: { ...(saved?.cooldowns || {}) }, buffs: new Set(saved?.buffs || []),
        lastDebuffAt: Number.isFinite(saved?.debuffAgo) ? -saved.debuffAgo : -Infinity,
        held: { disabled: { ...(saved?.held?.disabled || {}) }, rooted: { ...(saved?.held?.rooted || {}) }, silenced: { ...(saved?.held?.silenced || {}) } },
        aiType: AI_NAMES[aiCode] || 'fighter', aiCode
    };
}

function coldMobFightSave(fight, time) {
    if (fight.hasSkills) {
        if (time > fight.mpAt && fight.mp < fight.maxMp) fight.mp = Math.min(fight.maxMp, fight.mp + fight.revMp * (time - fight.mpAt) / Formulas.REGEN_TICK_MS);
        fight.mpAt = Math.max(fight.mpAt, time);
    }
    const dots = (fight.dots || []).map(dot => ({ ...dot, next: dot.next - time }));
    const heldFor = Math.max(0, (Number(fight.heldUntil) || 0) - time);
    if (!fight.hasSkills && !dots.length && !heldFor) return null;
    const after = map => Object.fromEntries(Object.entries(map).filter(([, until]) => until > time).map(([k, u]) => [k, u - time]));
    const effects = { ...(dots.length ? { dots } : {}), ...(heldFor ? { heldFor } : {}) };
    if (!fight.hasSkills) return effects;
    return {
        mp: fight.mp, cooldowns: after(fight.cooldowns), buffs: [...fight.buffs],
        held: { disabled: after(fight.held.disabled), rooted: after(fight.held.rooted), silenced: after(fight.held.silenced) },
        debuffAgo: Number.isFinite(fight.lastDebuffAt) ? time - fight.lastDebuffAt : null, ...effects
    };
}

function addDot(holder, key, dot, landedAt, by = null) {
    const count = Math.max(0, Number(dot.count) || 0), damage = Math.max(0, Number(dot.damage) || 0);
    if (!count || !damage) return;
    const intervalMs = Math.max(1, Number(dot.intervalMs) || 3000);
    holder.dots = (holder.dots || []).filter(held => held.key !== String(key || ''));
    holder.dots.push({ key: String(key || ''), next: landedAt + intervalMs, left: count, damage, intervalMs, ...(by !== null ? { by } : {}) });
}

function dotDamage(holder, time, hp) {
    if (!holder.dots?.length) return 0;
    let damage = 0, ended = false, lastAt = -Infinity;
    for (const dot of holder.dots) {
        while (dot.left > 0 && dot.next <= time) {
            damage += dot.damage;
            if (dot.next >= lastAt) { lastAt = dot.next; holder.dotBy = dot.by ?? null; }
            dot.left -= 1; dot.next += dot.intervalMs;
        }
        if (dot.left <= 0) ended = true;
    }
    if (ended) holder.dots = holder.dots.filter(dot => dot.left > 0);
    return HitRules.dotTickDamage(hp, damage);
}

function controlLandChance(mob, semantic, magic, caster) {
    const ws = WorldDataNative.current(), effTrait = semantic.effectTrait || semantic.trait;
    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    try {
        const p = useLocal ? new Float64Array(10) : ctrlParams, f = useLocal ? new Uint32Array(2) : ctrlFlags;
        p[0] = semantic.baseLandRate === undefined ? 80 : (Number(semantic.baseLandRate) || 0);
        p[1] = Number(caster?.mAtk) || 0; p[2] = Number(mob?.mDef) || 1;
        p[3] = Number(caster?.level) || 1; p[4] = Number(mob?.level) || 1;
        p[5] = Number(semantic.magicLevel) || 0;
        p[6] = semantic.levelDepend || (semantic.effect === 'paralyze' || semantic.effect === 'fear' || effTrait === 'paralyze' || effTrait === 'fear' ? 1 : 2);
        p[7] = 0; p[8] = Profile.npcTraitResist(mob, effTrait); p[9] = NaN;
        f[0] = (magic ? 1 : 0) | (caster?.soulshot ? 2 : 0) | (caster?.spiritshot ? 4 : 0) | (caster?.blessedSpiritshot ? 8 : 0);
        f[1] = RESIST_STAT_CODE[HitRules.debuffResistStat(semantic)] || 0;
        return ws.coldWorld.controlLandChance(p, f);
    } finally { if (!useLocal) scratchBusy = false; }
}

function landOnMob(mob, fight, skill, caster, time, rng, struck = 1) {
    const semantic = C4SkillRules.resolveCached(skill);
    if (!semantic.effect || semantic.effectType !== 'debuff') return false;
    const durationMs = Number(semantic.durationMs ?? skill.buffTime) || 0;
    const hold = durationMs > 0 && struck >= Math.max(1, Number(mob.pull) || 1)
        && NpcCombatChoice.category({ fetchSemantic: () => semantic }) === 'hard_control';
    const dot = HitRules.dotOf(semantic, skill.level, skill.power);
    if (!hold && !dot) return false;
    if (!(controlLandChance(mob, semantic, skill.spell === true, caster) >= rng() * 100)) return false;
    if (hold) fight.heldUntil = Math.max(Number(fight.heldUntil) || 0, time + durationMs);
    if (dot) addDot(fight, semantic.effect, dot, time, caster.characterId ?? null);
    return true;
}

function buffColdMob(mob, semantic) {
    const stats = semantic.stats || {};
    for (const [k, field] of BUFF_MUL) if (Object.hasOwn(stats, k)) mob[field] = Number(mob[field] || 0) * Number(stats[k]);
    for (const [k, field] of BUFF_ADD) if (Object.hasOwn(stats, k)) mob[field] = Number(mob[field] || 0) + Number(stats[k]);
    Profile.forgetViews(mob);
}

const mobAttackMs = mob => WorldDataNative.current().coldWorld.mobAttackMs(Number(mob?.atkSpd) || 0, mob?.weaponKind === 'Weapon.Bow');
const mobSkillCastMs = (mob, skill) => {
    const spell = skill.fetchSpell?.() === true;
    return Math.max(250, Formulas.calcSkillHitTime(Number(skill.fetchHitTime?.()) || (spell ? 1000 : 600), spell ? mob.castSpd : mob.atkSpd, { magic: spell }));
};

function actionMix(mob, target, at = 0, fight = null) {
    const ws = WorldDataNative.current();
    const npcId = fight?.hasSkills === false ? 0
        : (fight?.npcId !== undefined ? ws.ensureNpcCold(fight.npcId) : ws.ensureNpcCold(mob?.selfId));
    const hasSkills = npcId > 0 && ws.world.npcColdSkillCount(npcId) > 0;
    const bow = mob.weaponKind === 'Weapon.Bow', wpnIdx = VULN_INDEX[HitRules.weaponVulnStat(String(mob?.weaponKind || ''), '', false)] || 0;
    const explicitAi = fight
        ? (fight.aiCode ?? CHOICE_AI_CODE[fight.aiType] ?? CHOICE_AI_CODE[mob?.aiType] ?? 255)
        : (CHOICE_AI_CODE[mob?.aiType] ?? 255);
    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    try {
        const p = useLocal ? new Float64Array(34) : mixParams, f = useLocal ? new Uint32Array(4) : mixFlags;
        const v = useLocal ? new Float64Array(9) : vulnsBuf, out = useLocal ? new Float64Array(8) : mixOut;
        packCommonMob(p, v, mob, Profile.attackerView(mob), target, at, hasSkills, bow, wpnIdx);
        p[33] = Number(mob.atkRadius);
        f[0] = bow ? 1 : 0; f[1] = wpnIdx; f[2] = explicitAi; f[3] = Number(target.profile?.mDef) > 0 ? 1 : 0;
        ws.coldWorld.actionMix(npcId, p, f, v, out);
        return { perAction: out[0], squarePerAction: out[1], actionMs: out[2], perSecond: out[3],
            actionsPerSecond: out[4], spellShare: out[5], spellPerAction: out[6], spellSquarePerAction: out[7] };
    } finally { if (!useLocal) scratchBusy = false; }
}

const holders = new WeakMap();
function incomingPerSecond(mob, profile, at = 0) {
    let holder = holders.get(profile);
    if (!holder) holders.set(profile, holder = { profile });
    return actionMix(mob, holder, at).perSecond;
}

const meleeOnly = mob => { const ws = WorldDataNative.current(); return ws.coldWorld.meleeOnly(ws.ensureNpcCold(mob?.selfId), Number(mob?.atkRadius), CHOICE_AI_CODE[mob?.aiType] ?? 255); };
const reachOf = (mob, fight) => {
    const ws = WorldDataNative.current();
    const npcId = fight?.hasSkills === false ? 0 : (fight?.npcId !== undefined ? ws.ensureNpcCold(fight.npcId) : ws.ensureNpcCold(mob?.selfId));
    return ws.coldWorld.reachOf(npcId, Number(mob?.atkRadius), CHOICE_AI_CODE[mob?.aiType] ?? 255);
};

function coldMobAction(mob, fight, target, { time, at, rng, mobHp = mob.maxHp, pAtk = null }) {
    const ws = WorldDataNative.current(), npcId = fight.npcId || 0, profile = target.profile, id = target.state?.characterId;
    const bow = mob.weaponKind === 'Weapon.Bow', wpnIdx = VULN_INDEX[HitRules.weaponVulnStat(String(mob?.weaponKind || ''), '', false)] || 0;
    const attacker = pAtk === null || pAtk === mob.pAtk ? Profile.attackerView(mob) : CombatantView.view({ ...Profile.attackerView(mob), pAtk });
    const cdKeys = fight.hasSkills ? Object.keys(fight.cooldowns) : EMPTY_STR;
    let cdIds = EMPTY_U32, cdUntils = EMPTY_F64;
    if (cdKeys.length) {
        cdIds = new Uint32Array(cdKeys.length); cdUntils = new Float64Array(cdKeys.length);
        for (let i = 0; i < cdKeys.length; i++) { cdIds[i] = Number(cdKeys[i]) >>> 0; cdUntils[i] = Number(fight.cooldowns[cdKeys[i]]) || 0; }
    }
    const heldBuffs = fight.hasSkills && fight.buffs.size > 0 ? [...fight.buffs] : EMPTY_STR;
    const useLocal = scratchBusy;
    if (!useLocal) scratchBusy = true;
    let out;
    try {
        const p = useLocal ? new Float64Array(41) : actParams, f = useLocal ? new Uint32Array(5) : actFlags, v = useLocal ? new Float64Array(9) : vulnsBuf;
        const sources = packCommonMob(p, v, mob, attacker, target, at, fight.hasSkills, bow, wpnIdx);
        p[33] = Number(mobHp) || 0; p[34] = Number(mob.maxHp) || 0; p[35] = Number(fight.mp) || 0; p[36] = Number(fight.mpAt) || 0;
        p[37] = Number(fight.maxMp) || 0; p[38] = Number(fight.revMp) || 0; p[39] = Number(fight.lastDebuffAt); p[40] = Number(time) || 0;
        f[0] = bow ? 1 : 0; f[1] = wpnIdx; f[2] = fight.aiCode ?? (CHOICE_AI_CODE[fight.aiType] || 0); f[3] = target.vitals ? 1 : 0;
        f[4] = (fight.held.disabled[id] > time ? 1 : 0) | (fight.held.rooted[id] > time ? 2 : 0) | (fight.held.silenced[id] > time ? 4 : 0);
        const resBuf = useLocal ? [0, 1, NaN] : resistOut;
        const resistCb = fight.hasSkills ? (resStat, vulnStat) => {
            resBuf[0] = Profile.statAdd(profile, resStat, at, sources);
            resBuf[1] = Profile.statMultiplier(profile, vulnStat, at, sources);
            resBuf[2] = NaN; return resBuf;
        } : null;
        out = ws.coldWorld.coldMobAction(npcId, p, f, v, cdIds, cdUntils, heldBuffs, resistCb, customRng(rng));
    } finally { if (!useLocal) scratchBusy = false; }

    fight.mp = out.newMp; fight.mpAt = out.newMpAt; fight.lastDebuffAt = out.newLastDebuffAt;
    if (out.skillKindCode === 255) return { damage: out.damage, reflected: out.reflected, delayMs: out.delayMs };
    const kindName = KIND_NAMES[out.skillKindCode] || 'damage';
    if (Diagnostics.active()) Diagnostics.count('cold_mob', 'skill', kindName);
    fight.cooldowns[out.usedSkillId] = out.usedSkillReuseUntil;
    if (out.buffApplied) {
        fight.buffs.add(out.buffEffectName);
        for (let k = 0; k < 7; k++) if (out.buffMuls[k] !== 1) mob[BUFF_MUL[k][1]] = Number(mob[BUFF_MUL[k][1]] || 0) * out.buffMuls[k];
        for (let k = 0; k < 3; k++) if (out.buffAdds[k] !== 0) mob[BUFF_ADD[k][1]] = Number(mob[BUFF_ADD[k][1]] || 0) + out.buffAdds[k];
        Profile.forgetViews(mob);
    } else if (out.effectLanded) {
        if (Diagnostics.active()) Diagnostics.count('cold_mob', 'landed', kindName);
        if (out.impairmentKind === 1) { fight.held.disabled[id] = out.impairmentUntil; target.readyAt = Math.max(Number(target.readyAt) || 0, out.impairmentUntil); }
        else if (out.impairmentKind === 2) fight.held.rooted[id] = out.impairmentUntil;
        else if (out.impairmentKind === 3) fight.held.silenced[id] = out.impairmentUntil;
        if (out.dotApplied) addDot(target, out.dotEffectName, { count: out.dotCount, intervalMs: out.dotIntervalMs, damage: out.dotDamage }, out.dotLandedAt);
    }
    return { damage: out.damage, delayMs: out.delayMs, spell: out.spell };
}

module.exports = {
    mobHitModifier, coldMobFight, coldMobFightSave, buffColdMob, mobAttackMs,
    mobSkillCastMs, coldMobAction, actionMix, incomingPerSecond, meleeOnly, reachOf,
    addDot, dotDamage, landOnMob, controlLandChance,
    KIND_NAMES, EMPTY_U32, EMPTY_F64, EMPTY_STR, customRng, knownNum
};
