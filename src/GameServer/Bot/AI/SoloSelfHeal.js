'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botSoloSelfHealAmount',
    'botSoloSelfHealPace',
    'botSoloSelfHealPickInFight',
    'botSoloSelfHealPickBetweenFights'
])();
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const Utility = invoke('GameServer/Bot/AI/BotCombatUtility');
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
const PetHealRule = invoke('GameServer/Bot/AI/PetHealRule');

const INSTANT = new Set([C4SkillRules.HEAL, C4SkillRules.HEAL_PERCENT, C4SkillRules.HEAL_STATIC, C4SkillRules.HEAL_HOT]);
const PERIODIC = new Set([C4SkillRules.HOT, C4SkillRules.HEAL_HOT]);
const ON_SELF = new Set(['self', 'friendly', 'party', 'ally']);
const lists = new WeakMap();

function selfHeal(semantic, targetKind, periodic) {
    const type = semantic?.skillType;
    return (INSTANT.has(type) || (Boolean(periodic) && PERIODIC.has(type)))
        && ON_SELF.has(semantic?.target || targetKind);
}

function healAmount(actor, skill, semantic, periodic) {
    const type = semantic?.skillType ? String(semantic.skillType) : undefined;
    const receivedMultiplier = (type === 'heal' || type === 'healHot')
        ? Number(actor.fetchHealReceivedMultiplier?.() ?? EffectStats.multiplier(actor, 'gainHpMul'))
        : 1;
    const rawPower = semantic?.healPower ?? skill?.fetchPower?.();
    return addon.botSoloSelfHealAmount(
        type,
        Number(actor.fetchMaxHp?.()),
        rawPower === undefined || rawPower === null ? 0 : Number(rawPower),
        receivedMultiplier,
        Boolean(periodic),
        Number(semantic?.hot?.heal),
        Number(semantic?.hot?.count)
    );
}

function candidates(actor, periodic) {
    const fixed = actor.fixedProfile === true;
    let held = fixed ? lists.get(actor) : null;
    if (!held) {
        held = {};
        if (fixed) lists.set(actor, held);
    }
    const key = periodic ? 'periodic' : 'instant';
    if (held[key]) return held[key];
    const speed = { castSpd: Math.max(1, Utility.statOf(actor, 'CastSpd')), atkSpd: Math.max(1, Utility.statOf(actor, 'AtkSpd')) };
    const list = [];
    for (const skill of actor.skillset?.skills || []) {
        if (!skill || skill.fetchPassive?.()) continue;
        const semantic = skill.fetchSemantic?.() || {};
        if (!selfHeal(semantic, skill.fetchTargetKind?.(), periodic)) continue;
        const amount = healAmount(actor, skill, semantic, periodic);
        if (amount > 0) {
            const rawLimit = semantic.condition?.actorHpPercentAtMost;
            list.push({
                skill,
                limit: rawLimit !== undefined && rawLimit !== null ? Number(rawLimit) : undefined,
                amount,
                mp: Number(skill.fetchConsumedMp?.()) || 0,
                castMs: Math.max(1, Utility.skillHitMs(speed, skill))
            });
        }
    }
    return (held[key] = list);
}

function mapHeals(actor, list, wait) {
    return list.map((h) => ({
        limit: h.limit,
        amount: h.amount,
        mp: h.mp,
        castMs: h.castMs,
        canUse: wait || actor.canUseSkill?.(h.skill) !== false,
        readyInMs: wait ? Number(actor.skillReadyInMs?.(h.skill)) : 0
    }));
}

function inFight(actor, { mobHp, dealtPerMs, takenPerMs }) {
    const hp = Number(actor.fetchHp?.()) || 0;
    if (!(takenPerMs > 0) || !(mobHp > 0)) return null;
    const untilDeadMs = dealtPerMs > 0 ? mobHp / dealtPerMs : Infinity;
    if (takenPerMs * untilDeadMs < hp) return null;
    const list = candidates(actor, false);
    if (!list.length || PetHealRule.castBlocked(actor)) return null;
    const idx = addon.botSoloSelfHealPickInFight(
        hp, Number(actor.fetchMaxHp?.()), Number(actor.fetchMp?.()),
        Number(mobHp), Number(dealtPerMs), Number(takenPerMs),
        false, mapHeals(actor, list, false)
    );
    return idx != null ? list[idx].skill : null;
}

function betweenFights(actor, { wait = false } = {}) {
    const hp = Number(actor.fetchHp?.()) || 0;
    const maxHp = Number(actor.fetchMaxHp?.());
    if (!(maxHp - hp > 0)) return null;
    const list = candidates(actor, true);
    if (!list.length || PetHealRule.castBlocked(actor)) return null;
    const pick = addon.botSoloSelfHealPickBetweenFights(
        hp, maxHp, Number(actor.fetchMp?.()), Number(actor.fetchMaxMp?.()),
        Number(Utility.seatedHpPerMs(actor)), Number(Utility.restMsPerMp(actor)),
        Number(RestPolicy.THRESHOLDS.solo.mp), Boolean(RestPolicy.sitsForMana(actor)),
        Boolean(wait), false, mapHeals(actor, list, wait)
    );
    return pick ? { skill: list[pick.index].skill, waitMs: pick.waitMs } : null;
}

function pace(start, { at, hp, mobHp }) {
    return addon.botSoloSelfHealPace(
        Number(start.at), Number(start.hp), Number(start.mobHp), Number(start.healed),
        Number(at), Number(hp), Number(mobHp)
    );
}

function castOnSelf(session, bot, skill, Generics, reason) {
    const semantic = skill.fetchSemantic?.() || {};
    if (session.selfHealPace) session.selfHealPace.healed += healAmount(bot, skill, semantic, false);
    session.lastCombatDecision = { action: 'cast_skill', reason, skillId: skill.fetchSelfId(), at: Date.now() };
    Generics.skillExec(session, bot, { id: bot.fetchId(), selfId: skill.fetchSelfId(), ctrl: false });
    return true;
}

function tryInFight(session, bot, npc, Generics) {
    if (bot.state?.fetchCasts?.()) return false;
    const now = Date.now(), targetId = Number(npc?.fetchId?.()) || 0;
    if (session.selfHealPace?.targetId !== targetId) {
        session.selfHealPace = { targetId, at: now, hp: Number(bot.fetchHp()), mobHp: Number(npc.fetchHp()), healed: 0 };
        return false;
    }
    const skill = inFight(bot, {
        mobHp: Number(npc.fetchHp()),
        ...pace(session.selfHealPace, { at: now, hp: Number(bot.fetchHp()), mobHp: Number(npc.fetchHp()) })
    });
    return skill ? castOnSelf(session, bot, skill, Generics, 'solo_self_heal_in_fight') : false;
}

function tryBetweenFights(session, bot, Generics) {
    if (bot.state?.fetchCasts?.()) return false;
    const pick = betweenFights(bot);
    return pick ? castOnSelf(session, bot, pick.skill, Generics, 'solo_self_heal_between_fights') : false;
}

function healsInsteadOfRest(session, bot) {
    const pick = betweenFights(bot, { wait: true });
    if (!pick) return false;
    session.lastCombatDecision = {
        action: 'wait_heal', reason: 'solo_self_heal_instead_of_rest',
        skillId: pick.skill.fetchSelfId(), waitMs: pick.waitMs, at: Date.now()
    };
    return true;
}

module.exports = { selfHeal, inFight, betweenFights, pace, healAmount, tryInFight, tryBetweenFights, healsInsteadOfRest };
