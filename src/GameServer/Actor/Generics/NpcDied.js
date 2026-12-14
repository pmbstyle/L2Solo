const World = invoke('GameServer/World/World');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const RaidBossMinionManager = invoke('GameServer/World/RaidBossMinionManager');
const PartyRewardMath = invoke('GameServer/Actor/PartyRewardMath');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const NpcObjectIndex = require('../../World/NpcObjectIndex');
const FailureLog = require('../../../FailureLog');
const { killEffect } = require('../../World/KillEffect');

const PARTY_REWARD_RADIUS = 2500;
const PARTY_QUEST_MAX_HEIGHT_DIFFERENCE = 400;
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

function withinQuestHeight(actor, npc) {
    if (typeof actor?.fetchLocZ !== 'function' || typeof npc?.fetchLocZ !== 'function') return false;
    return Math.abs(actor.fetchLocZ() - npc.fetchLocZ()) <= PARTY_QUEST_MAX_HEIGHT_DIFFERENCE;
}

function questRecipient(killerSession, participants, npc) {
    const ownerId = Number(npc.questSpawn?.ownerId) || 0;
    if (!ownerId) return killerSession;
    const owner = participants.find((memberSession) => (
        Number(memberSession.actor?.fetchId?.()) === ownerId
        && !memberSession.characterLeaving
        && withinQuestHeight(memberSession.actor, npc)
    ));
    if (owner) return owner;
    return Number(killerSession?.actor?.fetchId?.()) === ownerId
        && !killerSession.actor.isDead?.()
        && !killerSession.characterLeaving
        ? killerSession : null;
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

function corpseStillInWorld(world, npc) {
    if (!npc || SpoilSweep.corpseExpired(npc)) return false;
    const npcId = Number(npc.fetchId?.() || 0);
    if (!npcId) return false;
    if (NpcObjectIndex.isIndexed(world) || (world?.npc?.spawns?.length || 0) > 0) {
        return NpcObjectIndex.find(world, npcId) === npc;
    }
    return true;
}

function normalizeNpcIds(npcIdOrSet) {
    if (npcIdOrSet instanceof Set) {
        return npcIdOrSet.size ? npcIdOrSet : null;
    }
    const id = Number(npcIdOrSet || 0);
    return id ? id : null;
}

function clearSweepRetriesForNpc(world, npcIdOrSet, extraSessions = []) {
    const target = normalizeNpcIds(npcIdOrSet);
    if (!target) return;
    const isSet = target instanceof Set;
    const hasExtras = Array.isArray(extraSessions) && extraSessions.length > 0;
    const seen = hasExtras ? new Set() : null;

    const cleanSession = (candidate) => {
        if (!candidate) return;
        if (seen) {
            if (seen.has(candidate)) return;
            seen.add(candidate);
        }
        if (candidate.sweepRetriesByNpcId instanceof Map) {
            const retries = candidate.sweepRetriesByNpcId;
            if (!isSet) {
                const retry = retries.get(target);
                if (retry?.timer) clearTimeout(retry.timer);
                clearSweepRetry(candidate, retries, target);
            } else if (retries.size <= target.size) {
                for (const [entryId, retry] of [...retries.entries()]) {
                    if (!target.has(entryId)) continue;
                    if (retry?.timer) clearTimeout(retry.timer);
                    clearSweepRetry(candidate, retries, entryId);
                }
            } else {
                for (const entryId of target) {
                    const retry = retries.get(entryId);
                    if (!retry) continue;
                    if (retry.timer) clearTimeout(retry.timer);
                    clearSweepRetry(candidate, retries, entryId);
                }
            }
        }
        if (candidate.pendingSweeps instanceof Map) {
            const pending = candidate.pendingSweeps;
            if (!isSet) {
                pending.delete(target);
            } else if (pending.size <= target.size) {
                for (const entryId of [...pending.keys()]) {
                    if (target.has(entryId)) pending.delete(entryId);
                }
            } else {
                for (const entryId of target) pending.delete(entryId);
            }
            if (!pending.size) delete candidate.pendingSweeps;
        }
    };

    const sessions = world?.user?.sessions;
    if (Array.isArray(sessions)) {
        for (let i = 0; i < sessions.length; i += 1) cleanSession(sessions[i]);
    }
    if (hasExtras) {
        for (let i = 0; i < extraSessions.length; i += 1) cleanSession(extraSessions[i]);
    }
}

function isSelfCenteredQueuedSkill(actor, data) {
    const skill = actor?.skillset?.fetchSkill?.(data?.selfId);
    if (!skill) return false;
    const kind = skill.fetchTargetKind?.();
    return ['self', 'party', 'ally', 'corpse_ally', 'pet'].includes(kind)
        || skill.fetchSemantic?.()?.sourceTarget === 'aura';
}

function clearRemovedNpcTarget(world, npcIdOrSet, extraActors = []) {
    const target = normalizeNpcIds(npcIdOrSet);
    if (!target) return;
    const matches = target instanceof Set ? (value) => target.has(value) : (value) => value === target;
    const hasExtras = Array.isArray(extraActors) && extraActors.length > 0;
    const seen = hasExtras ? new Set() : null;

    const cleanActor = (candidateSession, candidateActor) => {
        if (!candidateActor) return;
        if (seen) {
            if (seen.has(candidateActor)) return;
            seen.add(candidateActor);
        }
        const currentDestId = Number(candidateActor.fetchDestId?.() || 0);
        const queue = candidateActor.attack?.queue;
        if (queue?.name === 'attack' && matches(Number(queue.data?.id ?? currentDestId))) {
            candidateActor.attack.resetQueuedEvent?.();
        }
        else if (queue?.name === 'skill') {
            const queuedId = queue.data?.fromSelection
                ? currentDestId
                : (queue.data?.id !== undefined ? Number(queue.data.id) : currentDestId);
            if (matches(queuedId) && !isSelfCenteredQueuedSkill(candidateActor, queue.data)) {
                if (queue.data?.raidHealRequestId && candidateSession) {
                    invoke('GameServer/Bot/AI/RaidHealQueue').cancelRequest(candidateSession, queue.data.raidHealRequestId);
                }
                candidateActor.attack.resetQueuedEvent?.();
            }
        }
        if (matches(currentDestId)) {
            candidateActor.setDestId?.(undefined);
        }
    };

    const sessions = world?.user?.sessions;
    if (Array.isArray(sessions)) {
        for (let i = 0; i < sessions.length; i += 1) {
            const candidate = sessions[i];
            cleanActor(candidate, candidate?.actor);
        }
    }
    if (hasExtras) {
        for (let i = 0; i < extraActors.length; i += 1) {
            const extraActor = extraActors[i];
            cleanActor(extraActor?.session, extraActor);
        }
    }
}

function autoSweepSpoiledCorpse(npc, Generics) {
    const spoilerId = SpoilSweep.spoilerId(npc);
    if (!SpoilSweep.isSweepable(npc) || !spoilerId || !corpseStillInWorld(World, npc)) return false;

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
        clearRemovedNpcTarget(World, npc.fetchId(), [actor, summonOwner?.actor]);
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
    let participants = [];
    let rewards = [];
    killEffect('kill.rewards', () => {
        const rewardActor = ownerSession?.actor || actor;
        participants = rewardParticipants(session, npc);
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

    // Deliver a single quest callback: personal questSpawn kills go to the
    // eligible nearby owner on the same floor; ordinary kills pass nearby party
    // participants and EXP/SP-rewarded members to QuestService so party players
    // receive quest credit without double-crediting opted-in partyKillCredit quests.
    const quests = invoke('GameServer/Quest/QuestService');
    const recipient = questRecipient(session, participants, npc);
    const rewarded = new Set(rewards.filter(({ exp, sp }) => exp > 0 || sp > 0).map(({ session: member }) => member));
    if (recipient) {
        killEffect('kill.quest', () => {
            quests.onKill(recipient, npc, actor, { participants, rewarded })
                ?.catch?.((error) => FailureLog.note('kill.quest', error));
        });
    }

    // Each member's share is its own consequence: one that fails does not cost the others theirs.
    const C4RulesNative = require('../../C4RulesNative');
    rewards.forEach(({ session: memberSession, exp, sp }) => killEffect('kill.rewards', () => {
        const pet = memberSession.actor.pet;
        const share = pet?.petData?.version === 1 && !pet.state.fetchDead() && !memberSession.actor.mounted
            ? invoke('GameServer/Pets/PetRules').typeForNpc(pet.fetchSelfId())?.ownerShare || 0 : 0;
        if (share) PetRuntime.award(pet, exp * share, sp * share);
        const summon = memberSession.actor.summon;
        const servitorPenalty = summon && !(summon.isDead?.() || summon.state?.fetchDead?.())
            ? C4RulesNative.servitorExpPenaltyPct(summon.fetchSummonSkillId?.()) / 100 : 0;
        Generics.experienceReward(memberSession, memberSession.actor, exp * (1 - share) * (1 - servitorPenalty), sp * (1 - share));
    }));
    const recordedHotParties = new Set();
    for (const reward of rewards) if (reward.session?.accountId?.startsWith('bot_')) killEffect('kill.progress', () => {
        const saved = reward.session.coldLifeState;
        if (!saved) return;
        const timestamp = Date.now();
        // The progress clock and counts are the body's row (stats.economyClock, playedHours,
        // frustration, lifelongKills; timing): a kill takes no loss, so no persona trait.
        const learning = invoke('GameServer/Bot/AI/KnowledgeLearning');
        const life = invoke('GameServer/Bot/Economy/EconomicValuation').progressStats(saved, {
            timestamp, startedAt: invoke('GameServer/Bot/AI/BotHuntEfficiency').SERVER_STARTED_AT,
            kills: 1, knowledgeEnabled: learning.knowledgeEnabled() });
        // Its kill counts as a far round's won fight: resolved and won (GearStall's kill count,
        // stats.fightsWon; the readers that take wins as a share of resolved fights), and a win
        // in its spot's risk window and its recovery.
        const recorded = invoke('GameServer/Bot/Population/BotLifeState').recordNearFight(reward.session, saved, { won: true, timestamp });
        reward.session.coldLifeState = { ...recorded, stats: { ...recorded.stats, ...life } };
        const hotPartyId = reward.session.hotBackgroundPartyId;
        if (!raidBoss && hotPartyId && !recordedHotParties.has(hotPartyId)) {
            const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
            const party = Parties.find?.(hotPartyId);
            if (party?.status === 'hot' && party.spotId) {
                const rewardActor = reward.session.actor;
                const loc = rewardActor && { locX: rewardActor.fetchLocX?.(), locY: rewardActor.fetchLocY?.(), locZ: rewardActor.fetchLocZ?.() };
                const inTown = !!loc && Number.isFinite(Number(loc.locX)) && Number.isFinite(Number(loc.locY))
                    && typeof globalThis.utils?.isInTownZone === 'function'
                    && globalThis.utils.isInTownZone(loc.locX, loc.locY);
                const SpotService = invoke('GameServer/Bot/AI/SpotService');
                const SpotProfiles = invoke('GameServer/Bot/Population/SpotProfiles');
                const partySpot = SpotService.findById(party.spotId) || SpotProfiles.findById(party.spotId);
                const onSpot = !inTown && !!partySpot
                    && (SpotService.arrivedAt(partySpot, loc) || SpotService.containsLocation(partySpot, loc));
                if (onSpot) {
                    recordedHotParties.add(hotPartyId);
                    Parties.recordHotFight?.(hotPartyId, { spotId: party.spotId, fights: 1, wins: 1, deaths: 0, timestamp });
                }
            }
        }
    });
    killEffect('kill.shared_memory', () => invoke('GameServer/Social/SharedHuntMemory').recordHot(rewards, npc));
}

module.exports = npcDied;
module.exports.PARTY_EXP_SP_BONUS = PartyRewardMath.PARTY_EXP_SP_BONUS;
module.exports.partyRewardShares = partyRewardShares;
module.exports.validPartyMembers = validPartyMembers;
module.exports.autoSweepSpoiledCorpse = autoSweepSpoiledCorpse;
module.exports.clearSweepRetriesForNpc = clearSweepRetriesForNpc;
module.exports.clearRemovedNpcTarget = clearRemovedNpcTarget;
