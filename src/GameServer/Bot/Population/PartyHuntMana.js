'use strict';

const loadNative = require('../../../NativeAddon').createRequiredLoader(['botPopHuntManaMusic']);
const addon = loadNative();
const Roles = require('../AI/BotRoles');
const Rules = require('../../Skills/C4SkillRules');
const Formulas = require('../../Formulas');
const Cold = require('./ColdCombatProfile');
const ClassPolicy = require('./ColdClassPolicy');

// The ordinary hunting rotation only. An Elder heals first, then lends
// spare MP to one drained party member. Keep 60% after the cast for heals.
function recharge(caster, allies, at, inRange) {
    if (!Roles.isHealer(caster.profile) || caster.vitals.mp <= caster.vitals.maxMp * 0.6) return null;
    const actor = ClassPolicy.actorFor(caster.profile, { ...caster.vitals, cooldowns: caster.cooldowns, time: at });
    const model = actor.skillset.fetchSkill(1013);
    if (!model || !actor.canUseSkill(model)) return null;
    const skill = model.coldRecord;
    if (skill.passive || caster.vitals.mp - skill.mp < caster.vitals.maxMp * 0.6) return null;
    const semantic = model.fetchSemantic();
    if (semantic.skillType !== Rules.MANA_RECHARGE || semantic.target !== 'friendly') return null;
    let best = null;
    for (const target of allies) {
        if (target === caster || target.vitals.hp <= 0) continue;
        const { mp, maxMp } = target.vitals;
        const fraction = mp / maxMp;
        const healer = Roles.isHealer(target.profile);
        if (!(fraction < (healer ? 0.3 : 0.45)) || !Roles.needsPartyManaRecovery(target.profile)
            || !inRange(caster, target, { radius: model.fetchDistance() })) continue;
        const amount = Math.min(maxMp - mp, Formulas.calcManaRechargeAmount({
            power: semantic.manaPower ?? skill.power, gainMp: Cold.statAdd(target.profile, 'gainMp', at),
            casterLevel: caster.profile.level, targetLevel: target.profile.level
        }));
        const priority = (healer ? 2 : 1) - fraction;
        if (amount > 0 && (!best || priority > best.priority)) best = { skill, amount, target, priority };
    }
    return best;
}

// Keep a stable pair of songs per musician. Score the full repertoire
// before checking active effects so the next turn cannot add every runner-up.
function music(skills, targets, mob) {
    if (!skills?.length) return skills;
    let physical = 0, casters = 0, mages = 0;
    for (const target of targets) {
        if (target.vitals.hp <= 0) continue;
        if (Roles.usesCasterWeaponCombat(target.profile)) casters++;
        else physical++;
        if (Roles.isRole(target.profile, 'mage')) mages++;
    }
    if (!physical && !casters) return [];
    const picked = addon.botPopHuntManaMusic(
        skills.map((skill) => String(Rules.resolveCached(skill)?.effect || '')),
        skills.map((skill) => Number(skill?.selfId)),
        physical, casters, mages, Boolean(mob?.undead)
    );
    return picked.map((index) => skills[index]);
}

module.exports = { recharge, music };
