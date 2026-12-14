const addon = require('../../../NativeAddon').createRequiredLoader([
    'botDecisionSvcOccupationKey', 'botDecisionSvcWaitingCheck', 'botDecisionSvcOffGroundVerdict',
    'botDecisionSvcReadyLook', 'botDecisionSvcGroundLookPre', 'botDecisionSvcGroundLookPost',
    'botDecisionSvcSuggestPreamble', 'botDecisionSvcHuntingBranch', 'botDecisionSvcGroundLookDecision'
])();
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const DecisionSections = invoke('GameServer/Bot/Economy/DecisionSections');
const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
let route = null;
const Route = () => (route ||= invoke('GameServer/Bot/Population/BotRoute'));
let levelingRoutes = null;
const LevelingRoutes = () => (levelingRoutes ||= invoke('GameServer/Bot/AI/LevelingRoutes'));

function groundAllowed(session, status, spot) {
    if (!spot) return false;
    const actor = session?.actor;
    const characterId = Number(actor?.fetchId?.() || session?.coldLifeState?.characterId || 0);
    const level = Number(status?.level ?? actor?.fetchLevel?.() ?? session?.coldLifeState?.level ?? 1);
    const equipment = actor?.backpack?.fetchItems?.();
    const state = Array.isArray(equipment) ? { characterId, level } : { ...(session?.coldLifeState || {}), characterId, level };
    return LevelingRoutes().groundVerdict(spot, state, { mode: 'solo', ...(Array.isArray(equipment) ? { equipment } : {}) }).allowed;
}

const occupationKey = (leaf) => addon.botDecisionSvcOccupationKey(leaf);

function readyLook(actor) {
    const Tactics = invoke('GameServer/Bot/AI/SummonerTactics');
    const pet = Tactics.petRestView(actor);
    const skills = pet ? [] : Tactics.summonSkills(actor);
    return addon.botDecisionSvcReadyLook({
        hasPet: Boolean(pet),
        petRested: pet ? Boolean(RestPolicy.petRested(pet)) : false,
        petHealWaits: pet ? Boolean(Tactics.petHealWaits(actor)) : false,
        summonSkillMpCosts: skills.map((s) => Number(s.fetchConsumedMp?.() || 0)),
        hasCastableSummon: !pet && skills.length > 0 ? Boolean(Tactics.summonSkill(actor)) : false,
        mp: Number(actor.fetchMp?.() || 0),
        maxMp: Number(actor.fetchMaxMp?.() || 0),
        restWaitsForMana: !pet && skills.length > 0 ? Boolean(RestPolicy.restWaitsForMana(actor)) : false
    });
}

function groundLook(session, spot) {
    const stats = DecisionEvents.statsFor(session);
    const noTargetTicks = Number(session.noTargetTicks || 0);
    if (noTargetTicks < 3) {
        session.groundLookedAt = null;
        if (stats.emptyGround != null) DecisionEvents.replaceStats(session, { ...stats, emptyGround: null });
        return '';
    }
    const pre = addon.botDecisionSvcGroundLookPre({
        noTargetTicks,
        hasEmptyGround: stats.emptyGround != null,
        spotId: spot?.id ? String(spot.id) : undefined,
        hasActor: Boolean(session.actor),
        hasHotBgParty: Boolean(session.hotBackgroundPartyId),
        hasFollowPlayer: Boolean(session.followPlayerSession),
        partyCompanion: session.partyCompanion === true,
        huntTargetScanPending: Boolean(session.huntTargetScanPending),
        groundLookedAt: session.groundLookedAt !== undefined && session.groundLookedAt !== null ? String(session.groundLookedAt) : undefined,
        emptyGround: stats.emptyGround != null ? String(stats.emptyGround) : undefined
    });
    if (pre === 'skip' || pre === 'reset_skip') return '';
    session.groundLookedAt = spot.id;
    const Matchup = invoke('GameServer/Bot/AI/BotTargetMatchup'), actor = session.actor, options = { soloSafety: true };
    if (!Matchup.admitsNone(Matchup.spotShares(Matchup.actorProfiles([actor]), spot, options))) {
        session.groundReadying = null;
        return '';
    }
    const readyAdmits = !Matchup.admitsNone(Matchup.spotShares(Matchup.actorReadyProfiles(actor), spot, options));
    const look = readyAdmits ? readyLook(actor) : '';
    const post = addon.botDecisionSvcGroundLookPost({
        readyAdmits, look, spotId: String(spot.id),
        triedSpotId: session.groundReadying?.spotId !== undefined && session.groundReadying?.spotId !== null ? String(session.groundReadying.spotId) : undefined,
        triedLook: session.groundReadying?.look ? String(session.groundReadying.look) : undefined
    });
    if (post.clearReadying) session.groundReadying = null;
    else if (post.setReadying) session.groundReadying = { spotId: spot.id, look, at: Date.now() };
    if (post.resetLookState) {
        session.groundLookedAt = null;
        session.noTargetTicks = 0;
    }
    if (post.raiseEmpty) {
        DecisionEvents.replaceStats(session, { ...stats, emptyGround: String(spot.id) });
        DecisionEvents.raiseDecision(session, 'spot_empty');
    }
    return post.outcome;
}

function physicalLocation(status, session) {
    const actor = session.actor;
    const loc = { locX: Number(actor?.fetchLocX?.()), locY: Number(actor?.fetchLocY?.()), locZ: Number(actor?.fetchLocZ?.()) };
    return Object.values(loc).every(Number.isFinite) ? loc : status.loc;
}

const BotDecisionService = {
    occupationKey,
    waitingForHuntingSpot(session, now = Date.now()) {
        const wait = session?.noHuntingSpotWait;
        if (!wait || session.followPlayerSession || session.partyCompanion === true || session.hotBackgroundPartyId) return false;
        if (session.pendingTownTrip || session.currentSpot || session.spotRelocation) return false;
        if (require('../../Siege/Runtime').hasActiveSiegeRecall(session, now)) return false;
        if (DecisionEvents.commandPending(session)) return false;
        const retryAt = Number(session.spotAsk?.retryAt || 0);
        if (retryAt > 0 && now >= retryAt) return false;
        const stats = DecisionEvents.statsFor(session);
        if (stats.bagClear || stats.cleanupDue) return false;
        if (invoke('GameServer/Bot/AI/Rebuff').pending(stats, 'guide')) return false;
        const economy = DecisionEvents.held(session);
        const leaf = economy?.network?.activity;
        const decisionSeq = economy?.network?.decisionSeq ?? null;
        const leafKey = leaf?.activity && leaf.activity !== 'hunting' ? occupationKey(leaf) : undefined;
        if (!addon.botDecisionSvcWaitingCheck(
            retryAt, Number(now), leaf?.activity ? String(leaf.activity) : undefined, leafKey,
            wait.activityKey != null ? String(wait.activityKey) : undefined, decisionSeq, wait.decisionSeq, false
        )) return false;
        const heldId = DecisionEvents.heldSpotId(session);
        const heldSpot = heldId && heldId !== 'pending' ? SpotService.findById(heldId) : null;
        return !(heldSpot && groundAllowed(session, null, heldSpot));
    },

    offGroundSpot(session, ground, accept = () => true) {
        const heldId = DecisionEvents.heldSpotId(session);
        const isPending = heldId === 'pending';
        const held = !isPending && heldId != null ? SpotService.findById(heldId) : null;
        const accepted = Boolean(held && accept(held));
        const verdict = addon.botDecisionSvcOffGroundVerdict(
            isPending, accepted,
            held?.id !== undefined && held?.id !== null ? String(held.id) : undefined,
            ground?.id !== undefined && ground?.id !== null ? String(ground.id) : undefined
        );
        if (verdict === 'pending') return { pending: true };
        if (verdict === 'here' || verdict === 'spot') {
            DecisionEvents.spotHeld(session);
            return verdict === 'here' ? { here: true } : { spot: held };
        }
        return { ask: DecisionEvents.needSpot(session) };
    },

    suggest(status, session) {
        const pre = addon.botDecisionSvcSuggestPreamble({
            available: Boolean(status && status.available),
            blockers: Array.isArray(status?.blockers) ? status.blockers.map(String) : [],
            mode: status?.mode ? String(status.mode) : '',
            partyStance: status?.party?.stance ? String(status.party.stance) : undefined,
            hasTarget: Boolean(status?.target),
            targetDeadIsFalse: status?.target?.dead === false
        });
        if (pre.resolved) {
            return {
                action: pre.action, reason: pre.reason,
                ...(pre.includeLeader ? { leader: status.party?.leader || null } : {}),
                ...(pre.includeTarget ? { target: status.target } : {})
            };
        }

        const economy = DecisionEvents.held(session);
        const leaf = economy?.network.activity;
        const stats = DecisionEvents.statsFor(session);
        if (DecisionEvents.commandPending(session)) return { action: 'search_locally', reason: 'awaiting_command_answer' };
        const loc = physicalLocation(status, session);
        const physical = Route().physicalSpot(loc);
        const occupied = !!leaf?.activity && leaf.activity !== 'hunting';
        const standing = occupied ? Route().standingSpot({ spotId: session.currentSpot?.id, loc }) : null;
        const holds = () => {
            const emptyGround = DecisionEvents.statsFor(session).emptyGround;
            const outleveled = Route().isOutleveledGround(standing, status.level ?? session.actor?.fetchLevel?.());
            const heldThere = (String(emptyGround ?? '') === String(standing.id) || outleveled) ? DecisionEvents.heldSpotId(session) : null;
            return Route().occupationHolds(leaf, standing, DecisionEvents.excludedSpotIds(session),
                { emptyGround, heldSpotId: heldThere === 'pending' ? null : heldThere, outleveled });
        };
        if (standing && holds()) {
            const look = session.deferredOccupation === occupationKey(leaf) && session.huntingTargetScan ? groundLook(session, standing) : '';
            if (look === 'rest') return { action: 'rest', reason: 'ground_needs_rest' };
            if (look === 'summon') return { action: 'summon', reason: 'ground_needs_pet' };
            if (look !== 'raised' || holds()) return { action: 'continue_occupation', reason: 'selected_occupation', activity: leaf.activity };
        }
        const plannedOn = (spotId) => DecisionSections.occupationPlanned({ activity: 'hunting', spotId, stats }, leaf);
        const completedVisit = occupied || !leaf && economy?.decided === true && (session.pendingFarmDepartureAnnouncement || TownTransitPolicy.townAt(loc));
        const hunt = leaf?.activity === 'hunting';
        const heldId = hunt || completedVisit ? DecisionEvents.heldSpotId(session) : null;
        if (heldId === 'pending') return { action: 'search_locally', reason: 'awaiting_hunt_answer' };
        const rawSpot = heldId ? SpotService.findById(heldId) : null;
        const forbiddenSpot = !!rawSpot && !groundAllowed(session, status, rawSpot);
        const spot = forbiddenSpot ? null : rawSpot;
        if (spot) DecisionEvents.spotHeld(session);
        const displaced = !spot && !!physical && (Route().noHuntHere(physical, DecisionEvents.excludedSpotIds(session),
            DecisionEvents.statsFor(session).emptyGround) || Route().isOutleveledGround(physical, status.level ?? session.actor?.fetchLevel?.()));
        const arrived = spot && Route().arrivedAt(spot, loc) ? spot : null;
        const branch = addon.botDecisionSvcHuntingBranch({
            hunt, forbiddenSpot, arrived: Boolean(arrived), hasSpot: Boolean(spot),
            samePhysicalAsSpot: spot ? String(physical?.id ?? '') === String(spot.id) : false,
            displaced, plannedOn: hunt && !forbiddenSpot && !arrived && !spot && !displaced ? Boolean(plannedOn(physical?.id ?? null)) : false,
            completedVisit: Boolean(completedVisit), economyDecidedFalse: economy?.decided === false
        });
        if (branch === 'arrived') return addon.botDecisionSvcGroundLookDecision(groundLook(session, arrived || physical), 'selected_hunting_ground', 'ground_unhuntable');
        if (branch === 'displaced') {
            const off = BotDecisionService.offGroundSpot(session, physical, (held) => groundAllowed(session, status, held));
            if (off.pending) return { action: 'search_locally', reason: 'awaiting_hunt_answer' };
            if (off.spot) return { action: 'move_to_spot', reason: 'selected_hunting_ground', spot: off.spot, ...(occupied ? { deferredOccupation: occupationKey(leaf) } : {}) };
            if ((off.ask === 'ask' || off.ask === 'wait') && String(DecisionEvents.statsFor(session).emptyGround ?? '') === String(physical.id)) {
                return { action: 'search_locally', reason: 'no_hunting_route' };
            }
            const reason = off.here ? 'selected_hunting_ground' : 'no_hunting_route';
            return addon.botDecisionSvcGroundLookDecision(groundLook(session, physical), reason, reason);
        }
        if (branch === 'need_spot') {
            const none = DecisionEvents.needSpot(session) === 'none';
            return none && (completedVisit || !session.currentSpot)
                ? { action: 'rest', reason: 'no_hunting_spot', wait: { activityKey: leaf ? occupationKey(leaf) : null, decisionSeq: economy?.network?.decisionSeq ?? null } }
                : { action: 'search_locally', reason: 'no_hunting_route' };
        }
        if (branch === 'no_spot_await') return { action: 'search_locally', reason: 'awaiting_occupation_decision' };
        if (branch === 'no_spot_selected') return { action: 'search_locally', reason: 'selected_hunting_ground' };
        return { action: 'move_to_spot', reason: completedVisit ? 'return_to_hunting' : 'selected_hunting_ground', spot, ...(occupied ? { deferredOccupation: occupationKey(leaf) } : {}) };
    }
};

module.exports = BotDecisionService;
