const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanPartyTakeoverIsJoinRequest',
    'botAiPlanPartyTakeoverRejectionReply',
    'botAiPlanPartyTakeoverActiveCompetition',
    'botAiPlanPartyTakeoverEvalPrechecks',
    'botAiPlanPartyTakeoverRestorationTarget'
])();
const { speech: botText, intentText } = require('./BotSpeechLanguage');
const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const PartyRewardMath = invoke('GameServer/Actor/PartyRewardMath');

const pending = new Map();
const isJoinRequest = (text) => addon.botAiPlanPartyTakeoverIsJoinRequest(String(intentText(text) || ''));
const actorId = (subject) => Number(subject?.actor?.fetchId?.() || subject?.characterId || subject?.id || 0);
const partyIdFor = (target) => String(target?.hotBackgroundPartyId || target?.party?.partyId || target?.coldLifeState?.party?.partyId || '');

function playerLocation(playerSession) {
    const actor = playerSession?.actor;
    return actor ? { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() } : null;
}

function rejection(reason, extra = {}) {
    return {
        ok: false,
        applied: false,
        reason,
        reply: botText(addon.botAiPlanPartyTakeoverRejectionReply(String(reason || ''))),
        ...extra
    };
}

function sameClanParty(playerSession, memberIds) {
    const clanId = Number(playerSession?.actor?.fetchClanId?.() || 0);
    if (!clanId) return false;
    const clan = invoke('GameServer/Clan/ClanService').findById(clanId);
    const clanMembers = new Set((clan?.members || []).map((member) => Number(member.id)));
    return memberIds.every((id) => clanMembers.has(Number(id)));
}

function activeCompetition(stats, timestamp = Date.now()) {
    const wait = stats?.coldCompetition?.wait;
    return addon.botAiPlanPartyTakeoverActiveCompetition(
        Boolean(wait),
        wait?.until != null ? Number(wait.until) : undefined,
        Number(timestamp)
    );
}

function toPrecheckInput(playerSession, party, states, existingCompanions) {
    const actor = playerSession?.actor;
    const stats = party?.stats || {};
    const objective = stats.objective || {};
    return {
        now: Date.now(),
        playerHasActor: Boolean(actor),
        playerOnline: actor?.fetchIsOnline?.() !== false,
        playerDead: Boolean(actor?.isDead?.()),
        playerExistingCompanions: existingCompanions,
        partyId: party?.partyId != null ? String(party.partyId) : undefined,
        partyStatus: party?.status != null ? String(party.status) : undefined,
        partyMemberIds: Array.isArray(party?.memberIds) ? party.memberIds.map(Number) : [],
        partyTravel: Boolean(stats.travel),
        partyPvpEncounter: Boolean(stats.pvpEncounter),
        partyHasCompetitionWait: Boolean(stats.coldCompetition?.wait),
        partyCompetitionWaitUntil: stats.coldCompetition?.wait?.until != null ? Number(stats.coldCompetition.wait.until) : undefined,
        partyRaidEncounter: Boolean(stats.raidEncounter),
        partyClanOperation: Boolean(stats.clanOperation),
        objectiveSourceKind: objective.sourceKind != null ? String(objective.sourceKind) : undefined,
        objectiveHasRaidBoss: Boolean(objective.raidBossTemplateId),
        objectiveKind: objective.kind != null ? String(objective.kind) : undefined,
        states: (Array.isArray(states) ? states : []).map((state) => ({
            valid: Boolean(state),
            characterId: Number(state?.characterId || 0),
            partyId: state?.party?.partyId != null ? String(state.party.partyId) : undefined,
            hp: Number(state?.vitals?.hp || 0),
            travel: Boolean(state?.stats?.travel),
            pvpEncounter: Boolean(state?.stats?.pvpEncounter),
            hasCompetitionWait: Boolean(state?.stats?.coldCompetition?.wait),
            competitionWaitUntil: state?.stats?.coldCompetition?.wait?.until != null ? Number(state.stats.coldCompetition.wait.until) : undefined,
            supplyErrand: Boolean(state?.stats?.supplyErrand),
            warehouseWorkflow: Boolean(state?.stats?.warehouseWorkflow),
            craftShop: Boolean(state?.stats?.craftShop),
            activity: state?.activity != null ? String(state.activity) : undefined
        }))
    };
}

async function evaluate(playerSession, party, states) {
    const Companion = invoke('GameServer/Bot/AI/PartyCompanionService');
    const precheckReason = addon.botAiPlanPartyTakeoverEvalPrechecks(
        toPrecheckInput(playerSession, party, states, Companion.membersForLeader(playerSession).length)
    );
    if (precheckReason) return rejection(precheckReason);

    const ids = (party?.memberIds || []).map(Number);
    const clanmate = sameClanParty(playerSession, ids);
    if (!clanmate) {
        const playerLevel = Number(playerSession.actor.fetchLevel?.() || 1);
        const levels = [...states.map((state) => Number(state.level || 1)), playerLevel];
        if (PartyRewardMath.validMemberIndexes(levels).length !== levels.length) {
            return rejection('level_mismatch', { levels });
        }
        const InteractionMemory = invoke('GameServer/Social/InteractionMemoryRuntime');
        const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
        const BotAvailability = invoke('GameServer/Bot/AI/BotAvailability');
        await InteractionMemory.ensureMany(ids);
        await Promise.all(states.map((state) => BotSocialMemory.load(playerSession, state)));
        for (const state of states) {
            const hotSession = invoke('GameServer/Bot/BotManager').findSessionById(Number(state.characterId));
            const availability = hotSession?.actor
                ? BotAvailability.evaluate(playerSession, hotSession, { loadMemory: false })
                : BotAvailability.evaluateState(playerSession, state, { loadMemory: false });
            const refusal = availability.relationshipReason === 'relationship_hostile' ? 'relationship_hostile'
                : BotAvailability.socialRefusal(availability.memory, Date.now());
            if (refusal) return rejection(refusal, { refusingMemberId: state.characterId });
        }
    }
    return { ok: true, reason: clanmate ? 'same_clan' : 'party_accepts', clanmate };
}

function sessionsForParty(party) {
    const Manager = invoke('GameServer/Bot/BotManager');
    return party.memberIds.map((memberId) => Manager.findSessionById(Number(memberId)));
}

async function loadStates(party) {
    if (!party?.memberIds?.length) return [];
    return invoke('GameServer/Bot/Population/BotLifeState').statesByIds(party.memberIds);
}

async function perform(playerSession, target, source) {
    const partyId = partyIdFor(target);
    if (!partyId) return rejection('target_not_in_autonomous_party');
    const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Companion = invoke('GameServer/Bot/AI/PartyCompanionService');
    let party = Parties.find(partyId);
    let states = await loadStates(party);
    let policy = await evaluate(playerSession, party, states);
    if (!policy.ok) return policy;

    if (party.status === 'active') {
        const activation = await invoke('GameServer/Bot/Population/HotPartyLifecycle').activate(
            partyId, 'player_party_takeover',
            { playerLoc: playerLocation(playerSession), forceNearPlayer: true, raidFanout: false }
        );
        if (!activation?.ok) return rejection('activation_failed', { detail: activation?.reason || null });
    }

    await Life.settleWrites(party.memberIds);
    party = Parties.find(partyId);
    states = await loadStates(party);
    policy = await evaluate(playerSession, party, states);
    if (!policy.ok) return policy;
    if (party.status !== 'hot') return rejection('party_changed');

    const sessions = sessionsForParty(party);
    const runtimeValidation = Companion.canAttachRoster(playerSession, sessions, { expectedBackgroundPartyId: partyId });
    if (!runtimeValidation.ok) return rejection(runtimeValidation.reason);

    const persisted = await invoke('Database').takeOverBackgroundParty({
        partyId, expectedPartyRevision: party.revision, playerId: actorId(playerSession), source,
        members: states.map((state) => ({
            characterId: state.characterId,
            expectedRevision: Number(state.simulation?.revision || 0),
            expectedUpdatedAt: state.updatedAt
        }))
    });
    if (!persisted?.ok) return rejection(persisted?.reason || 'persistence_failed');

    const acceptedParty = Parties.acceptRow(persisted.party);
    const acceptedStates = persisted.rows.map((row) => Life.acceptLifecycleRow(row));
    const attached = Companion.attachRoster(playerSession, sessions, {
        expectedBackgroundPartyId: partyId,
        lifeStates: acceptedStates,
        distribution: Companion.distributionForLeader(playerSession)
    });
    if (!attached.ok) {
        utils.infoWarn('BotParty', 'persisted party takeover could not attach runtime roster party=%s reason=%s', partyId, attached.reason);
        return rejection('persistence_failed');
    }

    const Social = invoke('GameServer/Bot/AI/BotSocialMemory');
    sessions.forEach((session) => Social.recordEvent(playerSession, session, 'party_formed', source));
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
        console.info('BotParty :: player %s took over party %s members=%d source=%s',
            playerSession.actor.fetchName?.() || actorId(playerSession), partyId, sessions.length, source);
    }
    return {
        ok: true, applied: true,
        reason: policy.clanmate ? 'same_clan_party_taken_over' : 'party_taken_over',
        reply: policy.clanmate
            ? botText("Of course. Clan comes first—you are leading now.")
            : botText("All right. You are leading now; let us keep moving."),
        partyId: acceptedParty.partyId, count: sessions.length, clanmate: policy.clanmate
    };
}

function request({ playerSession, target, source = 'player_request' } = {}) {
    const partyId = partyIdFor(target);
    if (!partyId) return Promise.resolve(rejection('target_not_in_autonomous_party'));
    const current = pending.get(partyId) || Promise.resolve();
    const run = current.catch(() => {}).then(() => perform(playerSession, target, source))
        .catch((error) => {
            utils.infoWarn('BotParty', 'party takeover failed party=%s: %s', partyId, error.message || error);
            return rejection('persistence_failed');
        });
    pending.set(partyId, run);
    return run.finally(() => { if (pending.get(partyId) === run) pending.delete(partyId); });
}

function restorationTarget(playerSession, companionSessions = []) {
    const playerId = actorId(playerSession);
    const partyId = addon.botAiPlanPartyTakeoverRestorationTarget(
        playerId,
        companionSessions.map((session) => {
            const rec = session?.coldLifeState?.stats?.playerPartyTakeover;
            return {
                partyId: rec?.partyId != null ? String(rec.partyId) : undefined,
                playerId: rec?.playerId != null ? Number(rec.playerId) : undefined
            };
        })
    );
    return partyId ? { partyId, playerId } : null;
}

async function restoreAutonomousParty({ partyId, playerId, companionSessions = [], source = 'player_party_released' } = {}) {
    const ids = companionSessions.map((session) => actorId(session)).filter(Boolean);
    if (ids.length) await invoke('GameServer/Bot/Population/BotLifeState').settleWrites(ids);
    const restored = await invoke('Database').restoreTakenOverBackgroundParty({ partyId, playerId, source });
    if (!restored?.ok) return restored || { ok: false, reason: 'party_restore_failed' };

    const Parties = invoke('GameServer/Bot/Population/BackgroundPartyState');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const party = Parties.acceptRow(restored.party);
    const states = restored.rows.map((row) => Life.acceptLifecycleRow(row));
    const Coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
    states.filter((state) => state.phase === 'cold').forEach((state) => {
        Coordinator.markDirty?.(state, { reason: 'player_party_restored', critical: true });
    });
    const statesById = new Map(states.map((state) => [Number(state.characterId), state]));
    const changedSessions = [];
    companionSessions.forEach((session) => {
        const state = statesById.get(actorId(session));
        if (!state) return;
        session.coldLifeState = state;
        session.hotBackgroundPartyId = state.phase === 'hot' ? party.partyId : null;
        session.plan = state.phase === 'hot' ? 'hunting' : session.plan;
        session.backgroundPartyReturn = state.phase === 'hot' && party.spotId
            ? { partyId: party.partyId, spotId: party.spotId }
            : undefined;
        changedSessions.push(session);
    });
    refreshPartyMemberships(changedSessions, invoke);
    changedSessions.forEach((session) => {
        const state = statesById.get(actorId(session));
        if (state.phase === 'hot' && session.actor) invoke('GameServer/Bot/BotAI').wakeup(session, { urgent: true });
    });
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
        console.info('BotParty :: restored autonomous party %s members=%d source=%s', party.partyId, party.memberIds.length, source);
    }
    return { ok: true, reason: 'autonomous_party_restored', party, states };
}

module.exports = {
    request, evaluate, isJoinRequest, partyIdFor, activeCompetition, restorationTarget, restoreAutonomousParty, pending
};
