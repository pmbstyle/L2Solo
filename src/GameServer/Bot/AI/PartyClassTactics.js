const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyClassTacticsHasEquippedShield', 'botPartyClassTacticsSelfActionCandidates',
    'botPartyClassTacticsIsEffectActive', 'botPartyClassTacticsInRadiusCount',
    'botPartyClassTacticsShouldTankStun', 'botPartyClassTacticsPickNearest',
    'botPartyClassTacticsRaidCcPlan', 'botPartyClassTacticsSortRaidAdds',
    'botPartyClassTacticsNonRaidCcPlan', 'botPartyClassTacticsRaidDebuffPlan'
])();
const EffectStore = invoke('GameServer/Effects/EffectStore');
const AttackRange = invoke('GameServer/Actor/AttackRange');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const SkillRules = invoke('GameServer/Skills/C4SkillRules');

const learned = (actor, id) => actor?.skillset?.fetchSkill?.(id) || null;
const crowdControlled = (target) => EffectStore.impairments(target).disabled;
const hasEquippedShield = (actor) => addon.botPartyClassTacticsHasEquippedShield(
    (actor?.backpack?.fetchEquippedArmors?.() || []).map((item) => String(item?.fetchKind?.() || ''))
);
const usable = (actor, skill, reserveRatio = 0.10) => Intent.usable(actor, skill, reserveRatio)
    && !invoke('GameServer/Bot/AI/BotActionFeedback').blocked(actor, actor, skill);

const mapEffects = (list) => list.map((e) => ({
    id: Number(e.id || 0), key: String(e.key || ''), stackFamily: String(e.stackFamily || '')
}));

function active(actor, skill) {
    if (!skill) return false;
    if (Intent.equivalentActive(actor, skill)) return true;
    const semantic = skill.fetchSemantic?.() || {};
    return addon.botPartyClassTacticsIsEffectActive(
        Number(skill.fetchSelfId?.() || 0),
        String(semantic.effect || ''),
        semantic.stackFamily ? String(semantic.stackFamily) : undefined,
        semantic.stackFamily === 'OrcBuff' ? mapEffects(EffectStore.list(actor)) : [],
        mapEffects(EffectStore.list(actor, { includeDebuffs: false }))
    );
}

function nearest(actor, targets) {
    if (!targets.length) return null;
    const idx = addon.botPartyClassTacticsPickNearest(
        Number(actor.fetchLocX?.() || 0),
        Number(actor.fetchLocY?.() || 0),
        targets.map((t, index) => ({ index, x: Number(t.fetchLocX?.() || 0), y: Number(t.fetchLocY?.() || 0) }))
    );
    return idx == null ? null : targets[idx];
}

function mapSkills(actor) {
    const raw = actor?.skillset?.fetchSkills?.() || actor?.skillset?.skills || [];
    const mapped = raw.map((skill, index) => {
        const sem = skill.fetchSemantic?.() || {};
        return {
            index,
            targetKind: String(skill.fetchTargetKind?.() || ''),
            skillType: String(skill.fetchSkillType?.() || ''),
            effect: String(sem.effect || ''),
            effectType: String(sem.effectType || ''),
            sourceTarget: String(sem.sourceTarget || ''),
            requiresItemKind: String(sem.requires?.itemKind || ''),
            notUsedInC4: Boolean(sem.notUsedInC4)
        };
    });
    return { raw, mapped };
}

function selfAction(actor, { role = BotRoles.inferRole(actor), activeMobs = 0, target = null, raidBoss = false } = {}) {
    if (role !== 'tank' && role !== 'dps' && !raidBoss) return null;
    const hasUd = Boolean(learned(actor, 110));
    const isTank = role === 'tank' || (raidBoss && hasUd);
    if (!isTank && role !== 'dps') return null;
    const anchored = !target || (isTank
        ? AttackRange.isWithinRange(actor, target, AttackRange.fetchNormalAttackRange(actor))
        : false);
    const candidates = addon.botPartyClassTacticsSelfActionCandidates(
        String(role || ''), Number(actor?.fetchClassId?.()), Number(actor?.fetchHp?.() || 0),
        Number(actor?.fetchMaxHp?.() || 1), Math.max(0, Number(activeMobs) || 0), Boolean(raidBoss), hasUd, anchored
    );
    for (const c of candidates) {
        const skill = learned(actor, c.skillId);
        if (usable(actor, skill, c.reserveRatio) && !active(actor, skill)) return { skill, target: actor, reason: c.reason };
    }
    return null;
}

function tankMassAggroAction(actor, threats) {
    const others = threats.filter((t) => Number(t.fetchDestId?.()) !== Number(actor.fetchId?.()));
    const hateAura = learned(actor, 18);
    if (others.length < 2 || !usable(actor, hateAura, 0.08)) return null;
    const radius = Number((hateAura.fetchSemantic?.() || {}).radius) || 0;
    const count = addon.botPartyClassTacticsInRadiusCount(
        Number(actor.fetchLocX?.() || 0), Number(actor.fetchLocY?.() || 0), radius,
        others.map((t, index) => ({ index, x: Number(t.fetchLocX?.() || 0), y: Number(t.fetchLocY?.() || 0) }))
    );
    return count >= 2 ? { skill: hateAura, target: actor, reason: 'recover_multiple_targets' } : null;
}

function tankStunAction(actor, threats, { protectedRole = null } = {}) {
    const others = threats.filter((t) => Number(t.fetchDestId?.()) !== Number(actor.fetchId?.()));
    const shieldStun = learned(actor, 92);
    if (!addon.botPartyClassTacticsShouldTankStun(threats.length, protectedRole ? String(protectedRole) : undefined)) return null;
    const stunTarget = nearest(actor, others.filter((t) => !crowdControlled(t)));
    return (stunTarget && hasEquippedShield(actor) && usable(actor, shieldStun, 0.10))
        ? { skill: shieldStun, target: stunTarget, reason: 'control_dangerous_add' }
        : null;
}

const tankControlAction = (actor, threats, options = {}) => tankMassAggroAction(actor, threats) || tankStunAction(actor, threats, options);

function supportCrowdControl(actor, threats, { primaryTargetId = null, selfDefense = false, raid = false, canAttempt = null } = {}) {
    const role = BotRoles.inferRole(actor);
    if (raid) {
        const eligibleAdds = threats.filter((t) => Intent.alive(t) && !crowdControlled(t) && !EffectStore.impairments(t).rooted);
        if (!eligibleAdds.length) return null;
        const { raw, mapped } = mapSkills(actor);
        const plan = addon.botPartyClassTacticsRaidCcPlan(String(role || ''), hasEquippedShield(actor), String(SkillRules.EFFECT), mapped);
        const skills = plan.skillIndices.map((i) => raw[i]).filter((s) => usable(actor, s, plan.reserveRatio));
        if (!skills.length) return null;
        const order = addon.botPartyClassTacticsSortRaidAdds(
            primaryTargetId === null || primaryTargetId === undefined ? undefined : Number(primaryTargetId),
            eligibleAdds.map((t) => Number(t.fetchId()))
        );
        for (const i of order) {
            const add = eligibleAdds[i];
            for (const skill of skills) {
                if (!Intent.debuffUseful(actor, add, skill, { primary: add.fetchId() === primaryTargetId })) continue;
                if (canAttempt && !canAttempt(add, skill)) continue;
                return { skill, target: add, reason: 'immobilize_raid_add' };
            }
        }
        return null;
    }
    if (!['mage', 'healer', 'buffer'].includes(role) || threats.length < (selfDefense ? 1 : 2)) return null;
    const plan = addon.botPartyClassTacticsNonRaidCcPlan(
        String(role || ''), threats.length, Boolean(selfDefense), Number(actor.fetchMp?.() || 0), Number(actor.fetchMaxMp?.() || 1)
    );
    if (!plan) return null;
    const add = nearest(actor, threats.filter((t) => Intent.alive(t)
        && (selfDefense || Number(t.fetchId?.()) !== Number(primaryTargetId || 0)) && !crowdControlled(t)));
    if (!add) return null;
    const skill = plan.preferenceIds.map((id) => learned(actor, id)).find((c) => usable(actor, c, plan.reserveRatio)
        && Intent.debuffUseful(actor, add, c, { fleeing: selfDefense }) && (!canAttempt || canAttempt(add, c)));
    return skill ? { skill, target: add, reason: plan.reason } : null;
}

function raidDebuffAction(actor, targets, { primaryTargetId = null, canAttempt = null } = {}) {
    const aliveTargets = targets.filter(Intent.alive);
    if (!aliveTargets.length) return null;
    const role = BotRoles.inferRole(actor);
    const { raw, mapped } = mapSkills(actor);
    const plan = addon.botPartyClassTacticsRaidDebuffPlan(
        String(role || ''), String(SkillRules.EFFECT), String(SkillRules.CANCEL), String(SkillRules.BANE), mapped
    );
    const skills = plan.skillIndices.map((i) => raw[i]).filter((s) => usable(actor, s, plan.reserveRatio));
    for (const target of aliveTargets) {
        for (const skill of skills) {
            if (!Intent.debuffUseful(actor, target, skill, { primary: Number(target.fetchId?.()) === Number(primaryTargetId || 0) })) continue;
            if (canAttempt && !canAttempt(target, skill)) continue;
            return { skill, target, reason: 'weaken_raid_target' };
        }
    }
    return null;
}

module.exports = { usable, hasEquippedShield, selfAction, tankMassAggroAction, tankStunAction, tankControlAction, supportCrowdControl, raidDebuffAction };
