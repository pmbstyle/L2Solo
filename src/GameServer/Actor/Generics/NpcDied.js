const World = invoke('GameServer/World/World');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const RaidBossMinionManager = invoke('GameServer/World/RaidBossMinionManager');
const PartyRewardMath = invoke('GameServer/Actor/PartyRewardMath');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const NpcObjectIndex = require('../../World/NpcObjectIndex');
const FailureLog = require('../../../FailureLog');
const { killEffect } = require('../../World/KillEffect');

const PARTY_REWARD_RADIUS = 2500;
const PendingSweep = invoke('GameServer/Bot/AI/PendingSweep');
const SpoilSweep = invoke('GameServer/Npc/SpoilSweep');
const SWEEP_RETRY_DELAY_MS = 250;
const SWEEP_RETRY_WINDOW_MS = 25000;

function distance2d(a, b) {
    const dx = a.fetchLocX() - b.fetchLocX();
    const dy = a.fetchLocY() - b.fetchLocY();
    return Math.sqrt(dx * dx + dy * dy);
}

function isAliveOnline(session) {
    const actor = session?.actor;
    return actor && actor.fetchIsOnline?.() === true && !actor.isDead();
}

function uniqueSessions(sessions) {
    const seen = new Set();
    return sessions.filter((memberSession) => {
        if (!memberSession || seen.has(memberSession)) return false;
        seen.add(memberSession);
        return true;
    });
}

function partyLeaderSession(killerSession) {
    if (killerSession?.hotBackgroundPartyId) return invoke('GameServer/Bot/AI/HotBackgroundParty').leader(killerSession);
    if (killerSession?.partyCompanion === true && killerSession.followPlayerSession) {
        return killerSession.followPlayerSession;
    }
    return killerSession;
}

function ownerSessionForSummon(actor) {
    if (actor?.fetchIsSummon?.() !== true) return null;
    const ownerId = actor.fetchOwnerId?.();
    if (!ownerId) return null;
    return (World.user?.sessions || []).find((session) => session.actor?.fetchId?.() === ownerId) || null;
}

// Who shares a kill's EXP and SP: the killer and its party, each of them a
// living body in the world within reward range of the corpse. A killer that is
// dead, gone or too far gets nothing (Lisvus L2Attackable.calculateRewards
// skips a damage dealer out of range or no longer knowing the monster).
function rewardParticipants(killerSession, npc) {
    const leaderSession = partyLeaderSession(killerSession);
    const members = [killerSession];
    if (leaderSession?.actor) {
        members.unshift(leaderSession);
        if (killerSession?.hotBackgroundPartyId) members.push(...invoke('GameServer/Bot/AI/HotBackgroundParty').roster(killerSession));
        World.user.sessions.forEach((candidate) => {
            if (
                candidate !== leaderSession &&
                candidate.partyCompanion === true &&
                candidate.followPlayerSession === leaderSession
            ) {
                members.push(candidate);
            }
        });
    }

    return uniqueSessions(members)
        .filter(isAliveOnline)
        .filter((memberSession) => distance2d(memberSession.actor, npc) <= PARTY_REWARD_RADIUS);
}

function levelOf(session) {
    return Math.max(1, Number(session?.actor?.fetchLevel?.() || 1));
}

function validPartyMembers(participants) {
    const indexes = PartyRewardMath.validMemberIndexes(participants.map(levelOf));
    return indexes.map((index) => participants[index]);
}

function partyRewardShares(participants, exp, sp) {
    return PartyRewardMath.sharesForLevels(participants.map(levelOf), exp, sp)
        .map((share) => ({ session: participants[share.index], exp: share.exp, sp: share.sp }));
}

function clearSweepRetry(spoilerSession, retries, npcId) {
    retries.delete(npcId);
    if (!retries.size && spoilerSession.sweepRetriesByNpcId === retries) {
        delete spoilerSession.sweepRetriesByNpcId;
    }
}

function autoSweepSpoiledCorpse(npc, Generics) {
    const spoilerId = SpoilSweep.spoilerId(npc);
    if (!SpoilSweep.isSweepable(npc) || !spoilerId) return false;

    const spoilerSession = (World.user?.sessions || []).find((candidate) => (
        (candidate?.playerAutopilot || String(candidate?.accountId || '').startsWith('bot_'))
        && !candidate.characterLeaving
        && Number(candidate.actor?.fetchId?.() || 0) === spoilerId
    ));
    const spoiler = spoilerSession?.actor;
    if (!spoiler || !(spoilerSession.playerAutopilot ? spoiler.skillset?.fetchSkill?.(42) : BotRoles.isSpoiler(spoiler))) return false;

    const npcId = Number(npc.fetchId?.() || 0);
    if (!npcId) return false;
    PendingSweep.enqueue(spoilerSession, npc);
    if (!(spoilerSession.sweepRetriesByNpcId instanceof Map)) {
        spoilerSession.sweepRetriesByNpcId = new Map();
    }
    const retries = spoilerSession.sweepRetriesByNpcId;

    if (spoiler.state?.fetchCasts?.()) {
        const timestamp = Date.now();
        let retry = retries.get(npcId);
        if (!retry) {
            retry = { deadlineAt: timestamp + SWEEP_RETRY_WINDOW_MS, timer: null };
            retries.set(npcId, retry);
        }
        if (timestamp >= retry.deadlineAt) {
            clearSweepRetry(spoilerSession, retries, npcId);
        } else if (!retry.timer) {
            const retryTimer = setTimeout(() => {
                const current = retries.get(npcId);
                if (!current || current.timer !== retryTimer) return;
                current.timer = null;
                autoSweepSpoiledCorpse(npc, Generics);
                if (retries.get(npcId) === current && !current.timer) {
                    clearSweepRetry(spoilerSession, retries, npcId);
                }
            }, SWEEP_RETRY_DELAY_MS);
            retryTimer.unref?.();
            retry.timer = retryTimer;
        }
        return false;
    }

    const retry = retries.get(npcId);
    if (retry?.timer) clearTimeout(retry.timer);
    clearSweepRetry(spoilerSession, retries, npcId);
    if (!PendingSweep.canStart(spoilerSession, spoiler)) return false;
    return invoke('GameServer/Bot/BotAI').trySweep(spoilerSession, spoiler, npc, Generics);
}

function npcDied(session, actor, npc) {
    const Generics = invoke(path.actor);

    if (npc.minionBossObjectId) {
        killEffect('kill.minion', () => RaidBossMinionManager.onMinionDeath(World, npc));
    }

    if (npc.fetchIsPet?.() === true && npc.petData?.version === 1) {
        invoke('GameServer/Pets/PetRuntime').die(npc);
        return;
    }

    if (npc.fetchIsSummon?.() === true) {
        const summonOwner = npc.ownerSession || ownerSessionForSummon(npc);
        invoke('GameServer/Quest/QuestService').onSummonDeath(summonOwner, npc)
            .catch(error => FailureLog.note('kill.quest', error));
        NpcObjectIndex.remove(World, npc);
        World.npc.spawns = World.npc.spawns.filter((spawn) => spawn.fetchId() !== npc.fetchId());
        session.dataSendToMeAndOthers?.(invoke('GameServer/Network/Response').deleteOb(npc.fetchId()), npc);
        if (actor?.fetchIsSummon?.() === true) actor.attack?.clearTimers?.();
        return;
    }

    const ownerSession = ownerSessionForSummon(actor);
    if (ownerSession) {
        session = ownerSession;
    }

    World.removeNpc(session, npc);
    if (typeof actor?.fetchKind === 'function' && actor.fetchIsSummon?.() !== true) {
        // ConfuseMob's killer is an NPC, not the player whose session relayed
        // its packets. Preserve corpse/respawn handling without player credit.
        killEffect('kill.attack_end', () => actor.abortCombatState(session));
        return;
    }
    // End the completed attack/chase, but retain the player's combat stance
    // until its last-event timeout, as Lisvus clientStopAutoAttack does.
    killEffect('kill.attack_end', () => actor.automation.abortAll(actor));

    if (actor.isDead()) return;

    // Death is the authoritative end of the encounter. Let the bot that
    // successfully marked this corpse queue exactly one Sweeper cast, whether
    // it was a solo hunter or a party companion.
    killEffect('kill.sweep', () => autoSweepSpoiledCorpse(npc, Generics));

    const raidBoss = npc.fetchIsRaidBoss?.() === true || require('../../RaidBoss/GrandBossRules').isGrandBoss(npc);
    if (!raidBoss && session?.accountId?.startsWith?.('bot_')) {
        killEffect('kill.journal', () => BotEventJournal.record({
            botId: session.actor?.fetchId?.(),
            eventType: 'kill',
            summary: `${session.actor?.fetchName?.() || 'Bot'} defeated ${npc.fetchName?.() || 'a monster'}.`,
            weight: 1,
            dedupeKey: `kill:${session.actor?.fetchId?.()}:${npc.fetchTemplateId?.() || npc.fetchId?.()}`,
            coalesceWindowMs: 30000,
            meta: { npcId: npc.fetchId?.(), npcName: npc.fetchName?.() || null }
        }));
    }
    const PetRuntime = invoke('GameServer/Pets/PetRuntime');
    let rewards = [];
    killEffect('kill.rewards', () => {
        const rewardActor = ownerSession?.actor || actor;
        const participants = rewardParticipants(session, npc);
        const rewardLevel = Math.max(...participants.map(levelOf), Number(rewardActor.fetchLevel?.() || 1));
        const base = invoke('GameServer/Progression/MobExperience').rewards(npc.fetchAcquiredExp(), npc.fetchRewardSp(),
            rewardLevel, npc.fetchLevel?.());
        const overhit = invoke('GameServer/Progression/OverhitReward').consume(npc, actor, base.exp);
        if (overhit.eligible) session.dataSendToMe?.(invoke('GameServer/Network/Response').systemMessage(361));
        const remainingShare = PetRuntime.rewardDamage(npc, overhit.adjustedExp, base.sp);
        rewards = partyRewardShares(participants, overhit.adjustedExp * remainingShare, base.sp * remainingShare);
    });

    if (raidBoss) {
        killEffect('kill.raid_memory', () => require('../../Bot/AI/BotRaidMemory')
            .recordHotVictory(npc, session, rewards)
            .catch(error => FailureLog.note('kill.raid_memory', error)));
    }

    // Ordinary quests still route through the killer. Opted-in quests also
    // credit other party members who earned a share of this kill.
    const quests = invoke('GameServer/Quest/QuestService');
    quests.onKill(session, npc, actor).catch(error => FailureLog.note('kill.quest', error));
    for (const { session: member, exp, sp } of rewards) {
        if (member === session || !(exp > 0 || sp > 0)) continue;
        quests.onPartyKill(member, npc, actor).catch(error => FailureLog.note('kill.quest', error));
    }

    // Each member's share is its own consequence: one that fails does not cost the others theirs.
    rewards.forEach(({ session: memberSession, exp, sp }) => killEffect('kill.rewards', () => {
        const pet = memberSession.actor.pet;
        const share = pet?.petData?.version === 1 && !pet.state.fetchDead() && !memberSession.actor.mounted
            ? invoke('GameServer/Pets/PetRules').typeForNpc(pet.fetchSelfId())?.ownerShare || 0 : 0;
        if (share) PetRuntime.award(pet, exp * share, sp * share);
        Generics.experienceReward(memberSession, memberSession.actor, exp * (1 - share), sp * (1 - share));
    }));
    for (const reward of rewards) if (reward.session?.accountId?.startsWith('bot_')) killEffect('kill.progress', () => {
        const saved = reward.session.coldLifeState;
        if (!saved) return;
        // The progress clock and counts are the body's row (stats.economyClock, playedHours,
        // frustration, lifelongKills; timing): a kill takes no loss, so no persona trait.
        const learning = invoke('GameServer/Bot/AI/KnowledgeLearning');
        const life = invoke('GameServer/Bot/Economy/EconomicValuation').progressStats(saved, {
            timestamp: Date.now(), startedAt: invoke('GameServer/Bot/AI/BotHuntEfficiency').SERVER_STARTED_AT,
            kills: 1, knowledgeEnabled: learning.knowledgeEnabled() });
        // Its kill counts as a far round's won fight: resolved and won (GearStall's kill count,
        // stats.fightsWon; the readers that take wins as a share of resolved fights), and a win
        // in its spot's risk window and its recovery.
        const recorded = invoke('GameServer/Bot/Population/BotLifeState').recordNearFight(reward.session, saved, { won: true });
        reward.session.coldLifeState = { ...recorded, stats: { ...recorded.stats, ...life } };
    });
    killEffect('kill.shared_memory', () => invoke('GameServer/Social/SharedHuntMemory').recordHot(rewards, npc));
}

module.exports = npcDied;
module.exports.PARTY_EXP_SP_BONUS = PartyRewardMath.PARTY_EXP_SP_BONUS;
module.exports.partyRewardShares = partyRewardShares;
module.exports.validPartyMembers = validPartyMembers;
module.exports.autoSweepSpoiledCorpse = autoSweepSpoiledCorpse;
