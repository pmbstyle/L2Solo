const Plan = require('./PartySupportPlan');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const BuffCatalog = invoke('GameServer/Effects/BuffCatalog');

const FRIENDLY_HEAL_TYPES = new Set([
    C4SkillRules.HEAL,
    C4SkillRules.HEAL_PERCENT,
    C4SkillRules.HEAL_STATIC,
    C4SkillRules.HEAL_HOT,
    C4SkillRules.HOT,
    C4SkillRules.HEAL_CLEANSE
]);
const FRIENDLY_MANA_TYPES = new Set([
    C4SkillRules.MANA_RECHARGE,
    C4SkillRules.MANA_HEAL
]);

function activeSkills(actor) {
    return (actor?.skillset?.skills || []).filter((skill) => skill && !skill.fetchPassive?.());
}

function learnedSkill(actor, selfId) {
    return actor?.skillset?.fetchSkill?.(selfId) || null;
}

function isHealSkill(skill) {
    return FRIENDLY_HEAL_TYPES.has(skill?.fetchSkillType?.())
        && ['friendly', 'party', 'ally'].includes(skill.fetchTargetKind?.());
}

function healSkills(actor) {
    return activeSkills(actor).filter(isHealSkill);
}

function healName(skill) {
    return String(skill?.fetchName?.() || skill?.model?.name || '').toLowerCase();
}

// Paagrio support reaches clan and alliance members within the native radius.
function allied(actor, target) {
    if (target === actor) return true;
    const clanId = Number(actor.fetchClanId?.()) || 0;
    const helpers = invoke('GameServer/Network/Response/PledgeHelpers');
    const allyId = helpers.allyId(actor);
    return (clanId > 0 && Number(target.fetchClanId?.()) === clanId)
        || (allyId > 0 && helpers.allyId(target) === allyId);
}

function selectHealSkill(actor, { emergency = false, group = false, target = null, fallbackGroup = false, readyOnly = false, manualOnly = false } = {}) {
    const usable = healSkills(actor).filter((skill) => {
        if (readyOnly && !invoke('GameServer/Bot/AI/BotSkillIntent').usable(actor, skill)) return false;
        if (!target) return true;
        const setting = Plan.preference(actor, target, skill);
        if (setting === false || (manualOnly && !setting)) return false;
        const semantic = skill.fetchSemantic?.() || {};
        if (semantic.hot && invoke('GameServer/Bot/AI/BotSkillIntent').equivalentActive(target, skill, { emergency })) return false;
        return skill.fetchTargetKind?.() !== 'ally' || allied(actor, target);
    });
    const single = usable.filter((skill) => skill.fetchTargetKind?.() === 'friendly');
    const area = usable.filter((skill) => ['party', 'ally'].includes(skill.fetchTargetKind?.()));
    const pinned = target ? usable.filter(skill => Plan.preference(actor, target, skill)) : [];
    const pool = group ? area : pinned.length ? pinned : single.length ? single : fallbackGroup ? area : [];
    if (pool.length === 0) return null;
    // A heal over time ranks by its heal per tick, as PartyHealPolicy.score
    // reads it (its power column is 1).
    const power = (skill) => {
        const semantic = skill.fetchSemantic?.() || {};
        return semantic.skillType === C4SkillRules.HOT ? Number(semantic.hot?.heal || 0) : Number(skill.fetchPower?.() || 0);
    };
    return pool.sort((a, b) => {
        const aBattle = /battle heal/.test(healName(a)) ? 1 : 0;
        const bBattle = /battle heal/.test(healName(b)) ? 1 : 0;
        const urgency = emergency ? bBattle - aBattle : aBattle - bBattle;
        return Number(Plan.preference(actor, target, b) === true) - Number(Plan.preference(actor, target, a) === true) ||
            urgency ||
            power(b) - power(a) ||
            Number(a.fetchConsumedMp?.() || 0) - Number(b.fetchConsumedMp?.() || 0);
    })[0] || null;
}

function healSkill(actor) {
    return selectHealSkill(actor);
}

function buffSkill(actor, buffType) {
    const requested = String(buffType || '').trim().toLowerCase().replace(/\s+/g, '_');
    const buff = BuffCatalog.byTypeOrKey(requested);
    const direct = buff ? learnedSkill(actor, buff.id) : null;
    if (direct) return direct;
    return supportBuffs(actor).find((entry) => entry.type === requested || entry.key === requested || entry.name.toLowerCase() === String(buffType || '').trim().toLowerCase())?.skill || null;
}

function supportBuffs(actor) {
    return activeSkills(actor)
        .map((skill) => ({ skill, semantic: skill.fetchSemantic?.() || {} }))
        .filter(({ skill, semantic }) => semantic.effectType === 'buff' && ['friendly', 'ally', 'party'].includes(semantic.target || skill.fetchTargetKind?.()))
        .map(({ skill, semantic }) => ({
            type: String(semantic.effect || '').toLowerCase(),
            key: String(semantic.effect || '').toLowerCase(),
            name: skill.model?.name || semantic.effect || `Skill ${skill.fetchSelfId?.()}`,
            skill
        }))
        .filter((entry) => entry.type);
}

function manaSkills(actor) {
    return activeSkills(actor)
        .filter((skill) => FRIENDLY_MANA_TYPES.has(skill.fetchSkillType?.()))
        .filter((skill) => ['friendly', 'party'].includes(skill.fetchTargetKind?.()));
}

function manaRechargeSkill(actor, target = null) {
    return manaSkills(actor)
        .filter(skill => !target || Plan.preference(actor, target, skill) !== false)
        .filter((skill) => actor.canUseSkill?.(skill) !== false)
        .filter((skill) => Number(actor.fetchMp?.() || 0) >= Number(skill.fetchConsumedMp?.() || 0))
        .sort((a, b) => Number(Plan.preference(actor, target, b) === true) - Number(Plan.preference(actor, target, a) === true)
            || Number(b.fetchPower?.() || 0) - Number(a.fetchPower?.() || 0))[0] || null;
}

module.exports = {
    aggressionSkill: (actor) => learnedSkill(actor, 28),
    buffSkill,
    supportBuffs,
    allied,
    isHealSkill,
    healSkills,
    selectHealSkill,
    healSkill,
    manaSkills,
    manaRechargeSkill,
    learnedSkill
};
