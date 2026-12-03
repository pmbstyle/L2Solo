const FailureLog = require('../../FailureLog');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const EffectTicker = invoke('GameServer/Effects/EffectTicker');
const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');

const RAID_LEVEL_MAX_DIFFERENCE = 8;
const RAID_CURSE_SKILL_ID = 4215;
const PETRIFICATION_SKILL_ID = 4515;
const RAID_CURSE_DURATION_MS = 60 * 60 * 1000;
const PETRIFICATION_DURATION_MS = 120 * 1000;

function actorId(actor) {
    return Number(actor?.fetchId?.() || 0);
}

function combatLevel(actor) {
    const ownLevel = Number(actor?.fetchLevel?.() || 0);
    if (!actor?.fetchIsSummon?.()) return ownLevel;

    const ownerId = Number(actor?.fetchOwnerId?.() || 0);
    if (!ownerId) return ownLevel;

    try {
        const World = invoke('GameServer/World/World');
        const owner = (World.user?.sessions || [])
            .map((session) => session?.actor)
            .find((candidate) => actorId(candidate) === ownerId);
        return Math.max(ownLevel, Number(owner?.fetchLevel?.() || 0));
    } catch (error) {
        FailureLog.note('raid.curse_lookup', error);
        return ownLevel;
    }
}

function isRaidBoss(target) {
    return target?.fetchIsRaidBoss?.() === true || target?.model?.raidBoss === true;
}

function isAboveRaidThreshold(actor, boss) {
    return !require('./GrandBossRules').isGrandBoss(boss)
        && combatLevel(actor) > Number(boss?.fetchLevel?.() || 0) + RAID_LEVEL_MAX_DIFFERENCE;
}

function currentCombatTargetId(target) {
    const automationTarget = target?.automation?.fetchDestId?.();
    if (automationTarget !== undefined && automationTarget !== null) return Number(automationTarget);

    const selectedTarget = target?.fetchDestId?.();
    if (target?.state?.fetchCombats?.() === true && selectedTarget !== undefined && selectedTarget !== null) {
        return Number(selectedTarget);
    }

    return null;
}

function raidBossAttackedBy(target) {
    const targetId = actorId(target);
    const bossId = currentCombatTargetId(target);
    if (!targetId || !bossId) return null;

    try {
        const World = invoke('GameServer/World/World');
        const boss = require('../World/RaidEntityIndex').bossByObjectId(World, bossId);
        if (!isRaidBoss(boss)) return null;
        const attackers = boss.model?.raidAttackers;
        const attacked = attackers instanceof Set ? attackers.has(targetId) : Array.isArray(attackers) && attackers.includes(targetId);
        return attacked ? boss : null;
    } catch (error) {
        FailureLog.note('raid.curse_lookup', error);
        return null;
    }
}

function applyEffect(session, target, effect) {
    if (!target || !effect) return null;
    const applied = EffectStore.apply(target, effect);
    if (!applied) return null;

    EffectTicker.scheduleExpiry(session, target, applied);
    EffectRestrictions.interruptOnApply(target?.session || session, target, applied, effect.source);
    const displacedSilentMoving = applied.removedEffects.find((removed) => removed.stats?.silentMoving);
    if (displacedSilentMoving) invoke('GameServer/Skills/ToggleSkills').cleanupState(target?.session || session, target, displacedSilentMoving);
    if (Object.keys(applied.stats || {}).length > 0 || applied.removedEffects.some((removed) => Object.keys(removed.stats || {}).length > 0)) {
        try {
            invoke('GameServer/Actor/Generics/CalculateStats')(target?.session || session, target);
        } catch (error) { FailureLog.note('combat.recalc_stats', error); }
    }
    EffectTicker.refreshEffects(session, target);
    return applied;
}

function applyRaidCurse(session, actor, boss) {
    return applyEffect(session, actor, {
        key: 'raid_curse',
        id: RAID_CURSE_SKILL_ID,
        level: 1,
        name: 'Raid Curse',
        type: 'debuff',
        category: 'silence',
        dispellable: false,
        stats: { physicalMute: true, magicMute: true },
        durationMs: RAID_CURSE_DURATION_MS,
        source: boss
    });
}

function applyPetrification(session, actor, boss) {
    return applyEffect(session, actor, {
        key: 'raid_petrification',
        id: PETRIFICATION_SKILL_ID,
        level: 1,
        name: 'Petrification',
        type: 'debuff',
        category: 'paralyze',
        dispellable: false,
        durationMs: PETRIFICATION_DURATION_MS,
        source: boss
    });
}

function normalAttackBlocked(session, actor, target) {
    if (!isRaidBoss(target) || !isAboveRaidThreshold(actor, target)) return false;
    applyPetrification(session, actor, target);
    return true;
}

function skillBlocked(session, actor, targets, skill) {
    const semantic = skill?.fetchSemantic?.() || {};
    const directBoss = (targets || []).find((target) => isRaidBoss(target) && isAboveRaidThreshold(actor, target));
    if (directBoss) {
        applyRaidCurse(session, actor, directBoss);
        return true;
    }

    // C4 also curses a high-level support caster when the selected ally has
    // already attacked a raid boss. This is the native callSkill guard for
    // non-offensive skills; offensive skills are handled by the direct check.
    const offensiveTargets = new Set(['enemy', 'unlockable', 'corpse_mob']);
    const offensive = offensiveTargets.has(semantic.target) && semantic.effectType !== 'buff';
    if (!offensive) {
        for (const target of targets || []) {
            const boss = raidBossAttackedBy(target);
            if (boss && isAboveRaidThreshold(actor, boss)) {
                applyRaidCurse(session, actor, boss);
                return true;
            }
        }
    }

    return false;
}

module.exports = {
    RAID_LEVEL_MAX_DIFFERENCE,
    RAID_CURSE_SKILL_ID,
    PETRIFICATION_SKILL_ID,
    combatLevel,
    isRaidBoss,
    isAboveRaidThreshold,
    normalAttackBlocked,
    skillBlocked
};
