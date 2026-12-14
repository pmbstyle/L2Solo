const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatIntentInRange', 'botAiCombatIntentEquivalentIn', 'botAiCombatIntentUsableCheck',
    'botAiCombatIntentDebuffCancelUseful', 'botAiCombatIntentDebuffCompat'
])();
const Rules = invoke('GameServer/Skills/C4SkillRules'), Effects = invoke('GameServer/Effects/EffectStore');
const Roles = invoke('GameServer/Bot/AI/BotRoles'), Attack = invoke('GameServer/Skills/WeaponMask');
const { hasRequiredSkillItems } = require('../../Skills/SkillItemRequirements');

const alive = (actor) => !!actor && actor.isDead?.() !== true && actor.state?.fetchDead?.() !== true && !(actor.fetchHp?.() <= 0);

function usable(actor, skill, reserve = 0, readyAt) {
    if (!skill || skill.fetchPassive?.() || !alive(actor) || !invoke('GameServer/Effects/EffectRestrictions').canCast(actor) || actor.canUseSkill?.(skill, readyAt) === false) return false;
    const s = skill.fetchSemantic?.() || {};
    if (s.notUsedInC4) return false;
    const limit = s.condition?.actorHpPercentAtMost, req = Number(s.requires?.weaponsAllowed) || 0;
    return addon.botAiCombatIntentUsableCheck(Number(actor.fetchMp?.() || 0), Number(actor.fetchMaxMp?.() || 0), Number(actor.fetchHp?.() || 0),
        Number(actor.fetchMaxHp?.() || 0), Number(skill.fetchConsumedMp?.() || 0), Number(skill.fetchConsumedHp?.() || 0), Number(reserve),
        limit != null, Number(limit), req >>> 0, req ? Attack.weaponMaskFor(actor) >>> 0 : 0) && hasRequiredSkillItems(actor, skill);
}

const inRange = (actor, target, skill) => addon.botAiCombatIntentInRange(skill.fetchDistance?.() === undefined ? NaN : Number(skill.fetchDistance()),
    Boolean(actor?.fetchLocX && target?.fetchLocX), Number(actor?.fetchLocX?.()), Number(actor?.fetchLocY?.()), Number(target?.fetchLocX?.()), Number(target?.fetchLocY?.()));
const packEffects = (effects) => effects.map((e) => ({ id: e.id === undefined ? NaN : Number(e.id), key: String(e.key || ''), level: Number(e.level || 1),
    stackFamily: String(e.stackFamily || ''), stackOrder: Number(e.stackOrder ?? 0), effectType: String(e.type || ''), dispellable: e.dispellable !== false }));
const equivalentIn = (effects, semantic, selfId, level, emergency = false) => addon.botAiCombatIntentEquivalentIn(packEffects(effects),
    selfId === undefined ? NaN : Number(selfId), String(semantic?.effect || ''), Number(level || 1), Boolean(semantic?.hot), String(semantic?.stackFamily || ''), Number(semantic?.stackOrder ?? 0), Boolean(emergency));
const equivalentActive = (target, skill, { emergency = false } = {}) => equivalentIn(Effects.list(target), skill.fetchSemantic?.() || {}, skill.fetchSelfId?.(), skill.fetchLevel?.(), emergency);

function debuffUseful(actor, target, skill, { primary = false, fleeing = false } = {}) {
    if ((actor.session && !invoke('GameServer/Bot/AI/HotPartyCastTracker').mayCast(actor.session, target, skill))
        || !alive(target) || !inRange(actor, target, skill) || invoke('GameServer/Bot/AI/BotActionFeedback').blocked(actor, target, skill)) return false;
    const s = skill.fetchSemantic?.() || {};
    if ((s.undeadOnly && target.fetchUndead?.() !== true) || (s.mobOnly && target.fetchAttackable?.() !== true)) return false;
    if (s.skillType === Rules.CANCEL || s.skillType === Rules.BANE) {
        return addon.botAiCombatIntentDebuffCancelUseful(packEffects(Effects.list(target)), Boolean(s.baneStackFamilies), s.baneStackFamilies || []);
    }
    if (equivalentActive(target, skill)) return false;
    const classId = Roles.classIdOf(target);
    return addon.botAiCombatIntentDebuffCompat(String(s.effect || ''), Boolean(primary), Boolean(fleeing), classId != null, classId != null ? Roles.inferRole(target) : '');
}

module.exports = { alive, usable, inRange, equivalentIn, equivalentActive, debuffUseful };
