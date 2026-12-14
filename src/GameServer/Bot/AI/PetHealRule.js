'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatPetHealWants', 'botAiCombatPetHealIsSkill', 'botAiCombatPetHealChooseIndex',
    'botAiCombatPetHealRestView', 'botAiCombatPetHealBestRecordIndex', 'botAiCombatPetHealLifetime'
])();
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules'), EffectStore = invoke('GameServer/Effects/EffectStore');
const Formulas = invoke('GameServer/Formulas'), { HEAL_BELOW } = invoke('GameServer/Bot/AI/PartyHealPolicy');

const PET_HEAL_BELOW = HEAL_BELOW;
const wantsHeal = (hp, maxHp) => addon.botAiCombatPetHealWants(Number(hp), Number(maxHp));

function isPetHeal(skill) {
    if (!skill || skill.passive === true || skill.fetchPassive?.() === true) return false;
    const semantic = skill.fetchSemantic?.() || C4SkillRules.resolveCached(skill);
    return addon.botAiCombatPetHealIsSkill(false, String(semantic.skillType || ''), String(semantic.target || ''));
}

function castBlocked(actor) { const i = EffectStore.impairments(actor); return i.disabled || i.silenced || i.magicMuted; }

function choose(actor, options = {}) {
    if (castBlocked(actor)) return null;
    const skills = actor?.skillset?.skills || actor?.skillset?.fetchSkills?.() || [];
    if (!skills.length) return null;
    const anyReuse = options.anyReuse === true;
    const idx = addon.botAiCombatPetHealChooseIndex(skills.map(isPetHeal), Float64Array.from(skills, (s) => Number(s.fetchLevel?.() || 0)),
        Float64Array.from(skills, (s) => Number(s.fetchConsumedMp?.() || 0)), skills.map((s) => anyReuse || actor.canUseSkill?.(s) !== false), anyReuse, Number(actor.fetchMp?.() || 0));
    return idx == null ? null : skills[idx];
}

const restView = (actor, hp, maxHp) => addon.botAiCombatPetHealRestView(castBlocked(actor), !!choose(actor, { anyReuse: true }), Number(hp), Number(maxHp));
const amount = (record, shot = null) => Math.max(0, Formulas.calcHealAmount(record.power, shot?.spiritshot ? shot : {}));

function sustainOf(records, castMsOf) {
    const list = records || [], idx = addon.botAiCombatPetHealBestRecordIndex(list.map(isPetHeal), Float64Array.from(list, (r) => Number(r.level)));
    const best = idx == null ? null : list[idx];
    return best ? { amount: Math.max(1, amount(best)), mp: Number(best.mp) || 0, castMs: Math.max(1, Number(castMsOf(best)) || 0), reuseMs: Math.max(1, Number(best.reuse) || 0) } : null;
}

const healedLifetime = (hp, incoming, sustain, ownerMp) => addon.botAiCombatPetHealLifetime(Number(hp), Number(incoming), Boolean(sustain),
    Number(sustain?.amount || 0), Number(sustain?.mp || 0), Number(sustain?.castMs || 0), Number(sustain?.reuseMs || 0), Number(ownerMp || 0));

module.exports = { PET_HEAL_BELOW, wantsHeal, isPetHeal, castBlocked, choose, restView, amount, sustainOf, healedLifetime };
