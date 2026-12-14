const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatSkillIsHeal', 'botAiCombatSkillSelectHealIndex', 'botAiCombatSkillSelectManaRechargeIndex',
    'botAiCombatSkillNormalizeBuffKey', 'botAiCombatSkillSupportBuffs'
])();
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules'), BuffCatalog = invoke('GameServer/Effects/BuffCatalog');

const activeSkills = (actor) => (actor?.skillset?.skills || []).filter((skill) => skill && !skill.fetchPassive?.());
const learnedSkill = (actor, selfId) => actor?.skillset?.fetchSkill?.(selfId) || null;
const isHealSkill = (skill) => addon.botAiCombatSkillIsHeal(String(skill?.fetchSkillType?.() || ''), String(skill?.fetchTargetKind?.() || ''));
const healSkills = (actor) => activeSkills(actor).filter(isHealSkill);

function selectHealSkill(actor, { emergency = false, group = false, target = null, fallbackGroup = false, readyOnly = false } = {}) {
    const Intent = readyOnly || target ? invoke('GameServer/Bot/AI/BotSkillIntent') : null;
    const usable = healSkills(actor).filter((skill) => {
        if (readyOnly && !Intent.usable(actor, skill)) return false;
        if (!target) return true;
        const semantic = skill.fetchSemantic?.() || {};
        if (semantic.hot && Intent.equivalentActive(target, skill, { emergency })) return false;
        if (skill.fetchTargetKind?.() !== 'ally' || target === actor) return true;
        const clanId = Number(actor.fetchClanId?.()) || 0, PledgeHelpers = invoke('GameServer/Network/Response/PledgeHelpers'), allyId = PledgeHelpers.allyId(actor);
        return (clanId > 0 && Number(target.fetchClanId?.()) === clanId) || (allyId > 0 && PledgeHelpers.allyId(target) === allyId);
    });
    if (!usable.length) return null;
    const candidates = usable.map((skill) => {
        const s = skill.fetchSemantic?.() || {};
        return { targetKind: String(skill.fetchTargetKind?.() || ''), isBattleHeal: /battle heal/.test(String(skill?.fetchName?.() || skill?.model?.name || '').toLowerCase()),
            power: s.skillType === C4SkillRules.HOT ? Number(s.hot?.heal || 0) : Number(skill.fetchPower?.() || 0), consumedMp: Number(skill.fetchConsumedMp?.() || 0) };
    });
    const idx = addon.botAiCombatSkillSelectHealIndex(candidates, Boolean(group), Boolean(fallbackGroup), Boolean(emergency));
    return idx == null ? null : usable[idx];
}

function supportBuffs(actor) {
    const skills = activeSkills(actor);
    const cands = skills.map((skill) => {
        const s = skill.fetchSemantic?.() || {};
        return { effectType: String(s.effectType || ''), targetKind: String(s.target || skill.fetchTargetKind?.() || ''),
            effect: String(s.effect || ''), name: String(skill.model?.name || ''), selfId: Number(skill.fetchSelfId?.() || 0) };
    });
    return addon.botAiCombatSkillSupportBuffs(cands).map((e) => ({ type: e.buffType, key: e.buffType, name: e.name, skill: skills[e.index] }));
}

function buffSkill(actor, buffType) {
    const requested = addon.botAiCombatSkillNormalizeBuffKey(String(buffType || ''));
    const buff = BuffCatalog.byTypeOrKey(requested), direct = buff ? learnedSkill(actor, buff.id) : null;
    if (direct) return direct;
    const rawLower = String(buffType || '').trim().toLowerCase();
    return supportBuffs(actor).find((e) => e.type === requested || e.key === requested || e.name.toLowerCase() === rawLower)?.skill || null;
}

function manaRechargeSkill(actor) {
    const skills = activeSkills(actor), candidates = skills.map((skill) => ({
        skillType: String(skill.fetchSkillType?.() || ''), targetKind: String(skill.fetchTargetKind?.() || ''),
        canUse: actor.canUseSkill?.(skill) !== false, consumedMp: Number(skill.fetchConsumedMp?.() || 0), power: Number(skill.fetchPower?.() || 0)
    }));
    const idx = addon.botAiCombatSkillSelectManaRechargeIndex(candidates, Number(actor.fetchMp?.() || 0));
    return idx == null ? null : skills[idx];
}

module.exports = { aggressionSkill: (actor) => learnedSkill(actor, 28), buffSkill, supportBuffs, isHealSkill, healSkills, selectHealSkill, healSkill: (actor) => selectHealSkill(actor), manaRechargeSkill, learnedSkill };
