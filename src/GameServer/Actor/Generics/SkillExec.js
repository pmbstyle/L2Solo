'use strict';

const World = invoke('GameServer/World/World');
const ArenaCombatRules = invoke('GameServer/World/ArenaCombatRules');
const SummonPvp = require('../SummonPvp');

function releaseRaidHeal(session, data) {
    if (data?.raidHealRequestId) {
        invoke('GameServer/Bot/AI/RaidHealQueue').cancelRequest(session, data.raidHealRequestId);
    }
}

function cancelFailedSupportTarget(session, actor, data, skill) {
    const target = { fetchId: () => Number(data?.id || 0) };
    releaseRaidHeal(session, data);
    invoke('GameServer/Bot/AI/BotActionFeedback').record(session, actor, target, skill, 'rejected', 'missing_target');
    invoke('GameServer/Bot/AI/BotSupportPlanner').cancelPendingSupportCast(session, actor, target, skill, 'missing_target');
    invoke('GameServer/Bot/AI/BotPartyChat').cancelExpectedSkillResult(session, actor, target, skill);
    session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
}

function canStartSkill(session, actor, data) {
    if (actor.isDead?.()) {
        releaseRaidHeal(session, data);
        return false;
    }
    const restrictions = invoke('GameServer/Effects/EffectRestrictions');
    if (!restrictions.canCast(actor)) {
        releaseRaidHeal(session, data);
        restrictions.reject(session);
        return false;
    }
    if (actor.isBlocked?.()) {
        const queued = data && typeof data === 'object' && !data.fromSelection && data.id !== undefined
            ? { ...data, explicitTarget: true }
            : data;
        invoke(path.actor).queueRequest(session, actor, 'skill', queued);
        return false;
    }
    return true;
}

function summonOwner(npc) {
    if (npc?.ownerSession?.actor) return npc.ownerSession.actor;
    const ownerId = Number(npc?.fetchOwnerId?.()) || 0;
    if (ownerId <= 0) return null;
    const registered = World.registeredActorById?.(ownerId)?.actor;
    if (registered) return registered;
    return (World.user?.sessions || []).find((s) => Number(s?.actor?.fetchId?.()) === ownerId)?.actor || null;
}

function isFriendlySummonTarget(actor, npc) {
    if (!SummonPvp.isSummon(npc) || npc.isDead?.() === true || npc.state?.fetchDead?.() === true) return false;
    const ownerId = Number(npc.fetchOwnerId?.()) || 0;
    if (ownerId > 0 && ownerId === Number(actor?.fetchId?.())) return true;
    if (actor?.summon === npc || actor?.pet === npc) return true;

    const owner = summonOwner(npc);
    if (!owner) return false;
    if (owner === actor) return true;
    if (ArenaCombatRules.suppressConsequences(actor, npc)) return false;
    if (ArenaCombatRules.isArenaParticipant(actor) || ArenaCombatRules.isArenaParticipant(npc)) return false;
    if (require('../../Siege/Runtime').enemies(actor, owner)) return false;
    const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
    if (Risk.sameParty(actor?.session, owner.session) || Risk.sameClan(actor, owner)) return true;
    if (owner.fetchPvpFlag?.() > 0 || owner.fetchKarma?.() > 0) return false;
    if (invoke('GameServer/Clan/ClanWarRuntime').between(actor, owner).mutual) return false;
    return true;
}

function skillExec(session, actor, data) {
    const skill = actor.skillset.fetchSkill(data.selfId);
    if (!skill) {
        releaseRaidHeal(session, data);
        return;
    }
    if (!canStartSkill(session, actor, data)) return;
    const SpoilSweep = invoke('GameServer/Npc/SpoilSweep');

    function startCast(target) {
        if (data.raidHealRequestId && !invoke('GameServer/Bot/AI/RaidHealQueue').beginRequest(session, data.raidHealRequestId)) return;
        actor.attack.remoteHit(session, target, skill);
    }

    function scheduleCast(target, callback, options) {
        // Target lookups and approaches outlive the request's initial action
        // check. A different request may have started casting or swinging.
        if (!canStartSkill(session, actor, data)) return;
        if (!actor.attack.validateSkillTarget(session, actor, target, skill)) {
            releaseRaidHeal(session, data);
            return;
        }
        const range = skill.fetchDistance();
        const offensive = skill.fetchTargetKind() === 'enemy';
        const focus = session.siegePvpFocus;
        const wallSkill = offensive && (session.siegeDefensePost?.kind === 'wall'
            || focus?.counterfire && focus.id === target.fetchId());
        const rangedSiegeSkill = offensive && range > 70 && (target.siegeType === 'guard' || wallSkill);
        const corpseTarget = SpoilSweep.isSweepSkill(data.selfId)
            || ['corpse_mob', 'corpse_player', 'corpse_pet', 'corpse_ally'].includes(skill.fetchTargetKind());
        const scheduleOptions = {
            ...options,
            action: 'skill',
            skillId: Number(data.selfId),
            ...(corpseTarget ? { corpseTarget: true } : {}),
            ...(rangedSiegeSkill || wallSkill ? { rangedSiegeSkill, wallSkill } : {})
        };
        actor.automation.scheduleAction(session, actor, target, range, () => {
            if (canStartSkill(session, actor, data)) callback();
        }, scheduleOptions);
    }

    if (skill.fetchTargetKind() === 'self') {
        startCast(actor);
        return;
    }

    if (skill.fetchTargetKind() === 'pet') {
        const summon = invoke('GameServer/Npc/SummonControl').activeSummon(actor);
        if (!summon || Number(data.id) !== Number(summon.fetchId())) {
            cancelFailedSupportTarget(session, actor, data, skill);
            return;
        }
        scheduleCast(summon, () => {
            actor.attack.remoteHit(session, summon, skill);
        });
        return;
    }

    // TARGET_PARTY, TARGET_ALLY and TARGET_CORPSE_ALLY are caster-centred in
    // Lisvus. Attack.resolveSkillTargets expands them to the eligible party,
    // clan/alliance or dead-clan members inside the sourced radius.
    if (['party', 'ally', 'corpse_ally'].includes(skill.fetchTargetKind())) {
        startCast(actor);
        return;
    }

    // Hate Aura and similar C4 TARGET_AURA enemy skills are centred on the
    // caster as well. Attack.resolveSkillTargets will fan the native effect
    // out only to valid enemies inside the sourced radius.
    if (skill.fetchTargetKind() === 'enemy' && skill.fetchSemantic?.().sourceTarget === 'aura') {
        actor.attack.remoteHit(session, actor, skill);
        return;
    }

    const handleNpc = (npc) => {
        try {
            const targetKind = skill.fetchTargetKind();
            const enemySummon = targetKind === 'enemy' && SummonPvp.isSummon(npc);
            if (enemySummon && !SummonPvp.allowRequest(session, actor, npc, data.ctrl)) return;
            const friendlySummon = targetKind === 'friendly' && SummonPvp.isSummon(npc);
            if (friendlySummon && !isFriendlySummonTarget(actor, npc)) {
                cancelFailedSupportTarget(session, actor, data, skill);
                return;
            }

            scheduleCast(npc, () => {
                if (enemySummon && !SummonPvp.allowRequest(session, actor, npc, data.ctrl)) return;
                if (friendlySummon && !isFriendlySummonTarget(actor, npc)) {
                    cancelFailedSupportTarget(session, actor, data, skill);
                    return;
                }

                if (SpoilSweep.isSpoilSkill(data.selfId)) {
                    SpoilSweep.castSpoil(session, actor, npc, skill);
                    return;
                }

                if (SpoilSweep.isSpoilFestivalSkill(data.selfId)) {
                    const radius = Math.max(0, Number(skill.fetchSemantic?.().radius) || 0);
                    const nearby = radius > 0
                        ? actor.attack.fetchSkillTargetsInRadius(actor, npc.fetchLocX(), npc.fetchLocY(), radius)
                        : [];
                    SpoilSweep.castSpoilTargets(session, actor, [npc, ...nearby], skill);
                    return;
                }

                if (SpoilSweep.isSweepSkill(data.selfId)) {
                    SpoilSweep.castSweep(session, actor, npc, skill);
                    return;
                }

                if (targetKind === 'holy') {
                    actor.attack.remoteHit(session, npc, skill);
                }
                else if (friendlySummon) {
                    startCast(npc);
                }
                else if (targetKind === 'corpse_mob' && npc.fetchAttackable?.() && npc.isDead?.()) {
                    actor.attack.remoteHit(session, npc, skill);
                }
                else if (targetKind === 'enemy' && (enemySummon || npc.fetchAttackable?.() === true || data.ctrl === true)) {
                    actor.attack.remoteHit(session, npc, skill);
                }
            }, { allowDeadTarget: SpoilSweep.isSweepSkill(data.selfId)
                && (session.playerAutopilot || String(session?.accountId || '').startsWith('bot_')) });
        }
        catch (err) {
            cancelFailedSupportTarget(session, actor, data, skill);
            utils.infoWarn('GameServer', 'Skill -> ' + err);
        }
    };

    const handleUser = (user) => {
        try {
            scheduleCast(user, () => {
                if (skill.fetchTargetKind() !== 'enemy') {
                    startCast(user);
                }
                else if (data.ctrl || user.fetchPvpFlag?.() > 0 || user.fetchKarma?.() > 0
                    || require('../../Siege/Runtime').enemies(actor, user)) {
                    if (!ArenaCombatRules.canInteract(actor, user)) return;
                    if (utils.isInPeaceZone(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ?.())
                        || utils.isInPeaceZone(user.fetchLocX(), user.fetchLocY(), user.fetchLocZ?.())) {
                        const ServerResponse = invoke('GameServer/Network/Response');
                        session.dataSendToMe(ServerResponse.speak(actor, { kind: 0, text: "You cannot attack players in a peace zone." }));
                        return;
                    }
                    actor.attack.remoteHit(session, user, skill);
                }
            }, { allowDeadTarget: skill.fetchTargetKind() === 'corpse_player' });
        }
        catch (err) {
            cancelFailedSupportTarget(session, actor, data, skill);
            utils.infoWarn('GameServer', 'Skill -> ' + err);
        }
    };

    World.fetchNpc(data.id).then(handleNpc).catch(() => {
        World.fetchUser(data.id).then(handleUser).catch((err) => {
            cancelFailedSupportTarget(session, actor, data, skill);
            if (err && err.message !== 'user_not_found') {
                utils.infoWarn('GameServer', 'Skill -> ' + err);
            }
        });
    });
}

module.exports = skillExec;
module.exports.cancelFailedSupportTarget = cancelFailedSupportTarget;
