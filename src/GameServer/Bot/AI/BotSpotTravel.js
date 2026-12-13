const ServerResponse = invoke('GameServer/Network/Response');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const BotTownTravel = invoke('GameServer/Bot/AI/BotTownTravel');
const TownGatekeeperCatalog = invoke('GameServer/Bot/AI/TownGatekeeperCatalog');
const TownNpcApproach = invoke('GameServer/Bot/AI/TownNpcApproach');
const TownNpcBodies = invoke('GameServer/Bot/AI/TownNpcBodies');
const CompanionNavigationRecovery = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
const Trace = invoke('GameServer/Bot/DecisionTrace');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');

const SOE_SKILL_ID = 2013;
const SOE_CAST_MS = 20000;
const TELEPORT_SETTLE_MS = 1200;
const GATEKEEPER_INTERACTION_RADIUS = 300;
const MOVE_RETRY_MS = 1000;

function hasFiniteCoordinate(value) {
    return value !== null
        && value !== undefined
        && String(value).trim() !== ''
        && Number.isFinite(Number(value));
}

function active(session) {
    return !!session?.spotRelocation;
}

function partyReturnInCombat(session) {
    const destination = session?.backgroundPartyReturn;
    if (!destination || destination.partyId !== session.hotBackgroundPartyId
        || destination.spotId !== session.spotRelocation?.spotId) return false;
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(session.hotBackgroundPartyId);
    if (require('../../Clan/ClanRaidExpedition').helper(party, session)) {
        // A helper's return is independent of siblings still fighting. Native
        // travel also checks this actor's PvP, swings and recent incoming hits.
        return !!invoke('GameServer/Bot/AI/PartyAwareness').npcThreateningActor(session);
    }
    // Damage invalidates the victim's projection; autonomous siblings have
    // their own cached views. Cast completion needs the current party threat.
    const leader = invoke('GameServer/Bot/AI/HotBackgroundParty').partyLeader(session);
    const awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    const revival = invoke('GameServer/Bot/AI/PartyRevivalService');
    awareness.invalidateThreatProjection(leader);
    if (revival.partyCombatInProgress(leader)) return true;
    if (leader === session) return false;
    awareness.invalidateThreatProjection(session);
    return revival.partyCombatInProgress(session);
}

function cancel(session, bot, reason = 'cancelled') {
    if (!session?.spotRelocation) return false;
    if (session.spotRelocation.arrivalPending) return false;
    const relocation = session.spotRelocation;
    if (!['gatekeeper_route_unreachable', 'gatekeeper_route_timeout'].includes(reason)) delete session.townTravelRecovery;
    session.spotRelocation = undefined;
    bot?.state?.setCasts?.(false);
    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
    session.lastSpotRelocation = {
        spotId: relocation.spotId,
        method: relocation.method,
        preserveSpot: relocation.preserveSpot === true,
        reason,
        at: Date.now()
    };
    return true;
}

function botLocation(bot) {
    return { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() };
}

function recordArrival(bot, spot, method, summary, recoveryReason = null) {
    BotEventJournal.record({
        botId: bot.fetchId(),
        eventType: 'travel_complete',
        summary,
        weight: 2,
        dedupeKey: `spot-travel:${bot.fetchId()}:${spot.id}`,
        coalesceWindowMs: 30000,
        meta: { spotId: spot.id, method, ...(recoveryReason ? { recoveryReason } : {}) }
    });
}

function completeTeleport(session, bot, spot, relocation, method) {
    delete session.townTravelRecovery;
    const TeleportTo = invoke('GameServer/Actor/Generics/TeleportTo');
    TeleportTo(session, bot, relocation.destination);
    const arrivedSpot = SpotService.findById(spot.id) || spot;
    // Quest/NPC destinations are transport waypoints, not hunting profiles.
    // Assigning one as a spot throws after teleport dispatch and leaves the
    // gatekeeper trip active, sending the courier back toward the old town.
    if (relocation.preserveSpot !== true) {
        SpotService.assignSpot(session, arrivedSpot);
        session.initialSpawnCoord = { ...arrivedSpot.center };
    }
    session.townRoutePlan = null;
    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
    session.spotRelocation = { ...relocation, arrivalPending: true };
    setTimeout(() => {
        if (session.spotRelocation?.token !== relocation.token) return;
        session.spotRelocation = undefined;
        session.lastSpotRelocation = {
            spotId: arrivedSpot.id,
            method,
            ...(relocation.recoveryReason ? { recoveryReason: relocation.recoveryReason } : {}),
            at: Date.now()
        };
    }, TELEPORT_SETTLE_MS);
    recordArrival(
        bot,
        arrivedSpot,
        method,
        method === 'clan_hall'
            ? `${bot.fetchName?.() || 'Bot'} teleported from the clan hall to ${arrivedSpot.name || 'a hunting ground'}.`
            : method === 'town_gatekeeper'
            ? `${bot.fetchName?.() || 'Bot'} left ${relocation.gatekeeper?.town || 'town'} through ${relocation.gatekeeper?.name || 'the gatekeeper'} and reached ${arrivedSpot.name || 'a hunting ground'}.`
            : `${bot.fetchName?.() || 'Bot'} reached ${arrivedSpot.name || 'a hunting ground'} via SoE and gatekeeper.`,
        relocation.recoveryReason
    );
}

function startFromClanHall(session, bot, spot, destination) {
    const hall = require('../../ClanHall/Runtime').forActor(bot);
    const services = require('../../ClanHall/Services');
    if (!hall || !services.near(bot, services.manager(hall)) || session.spotRelocation
        || bot.isDead?.() || BotTownTravel.hasCombatThreat(session, bot)
        || !spot || !destination
        || !['locX', 'locY', 'locZ'].every(key => hasFiniteCoordinate(destination[key]))) return false;
    completeTeleport(session, bot, spot, {
        token: Symbol('clan-hall-departure'), spotId: spot.id, destination: { ...destination }, method: 'clan_hall'
    }, 'clan_hall');
    return true;
}

function start(session, bot, spot, targetLoc = null) {
    if (!session || !bot || !spot) return false;
    if (session.spotRelocation) return session.spotRelocation.spotId === spot.id;
    if (Number(session.townTravelRetryAt || 0) > Date.now()) return false;
    const destination = targetLoc || spot.center;
    if (!destination || !['locX', 'locY', 'locZ'].every((key) => hasFiniteCoordinate(destination[key]))) return false;
    const townName = TownTransitPolicy.townAt(bot);
    if (townName) {
        const started = startViaTownGatekeeper(session, bot, spot, targetLoc, { townName });
        if (!started) {
            // A settlement with no catalogued gatekeeper must not trap its
            // residents forever either. Each cooldown is a fresh recovery cycle.
            const escape = !bot.isDead?.() && !BotTownTravel.hasCombatThreat(session, bot)
                && TownTransitPolicy.escapeAfterFailure(session, bot, `${townName}:missing_gatekeeper`, Symbol('missing-gatekeeper'));
            TownTransitPolicy.defer(session, bot, 'town_gatekeeper_unavailable');
            if (escape) return startEmergencyScroll(session, bot, spot, destination);
        }
        return started;
    }

    return startScroll(session, bot, spot, targetLoc);
}

function startViaEscape(session, bot, spot, targetLoc = null) {
    if (!session || !bot || !spot) return false;
    if (session.spotRelocation) return session.spotRelocation.spotId === spot.id;
    if (bot.isDead?.() || BotTownTravel.hasCombatThreat(session, bot) || bot.state.fetchCasts?.()) return false;
    const townName = TownTransitPolicy.townAt(bot);
    if (townName) return startViaTownGatekeeper(session, bot, spot, targetLoc, { townName, preserveSpot: true });
    const town = invoke('GameServer/Bot/BotAI').getClosestTown(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ());
    return startScroll(session, bot, spot, targetLoc, null, town);
}

function startScroll(session, bot, spot, targetLoc = null, recoveryReason = null, transitTown = null, preserveSpot = !!transitTown) {
    const token = Symbol('spot-relocation');
    const destination = { ...(targetLoc || spot.center) };
    if (!['locX', 'locY', 'locZ'].every((key) => hasFiniteCoordinate(destination[key]))) return false;
    destination.locX = Number(destination.locX);
    destination.locY = Number(destination.locY);
    destination.locZ = Number(destination.locZ);
    bot.automation?.abortAll?.(bot);
    session.spotRelocation = {
        token,
        spotId: spot.id,
        destination,
        startedAt: Date.now(),
        completesAt: Date.now() + SOE_CAST_MS,
        method: 'soe_gatekeeper',
        preserveSpot,
        ...(recoveryReason ? { recoveryReason } : {}),
        ...((recoveryReason || transitTown) ? { castOrigin: botLocation(bot) } : {})
    };
    bot.state.setCasts(true);
    const skill = {
        fetchSelfId: () => SOE_SKILL_ID,
        fetchCalculatedHitTime: () => SOE_CAST_MS,
        fetchReuseTime: () => 0
    };
    session.dataSendToMeAndOthers?.(ServerResponse.skillStarted(bot, bot.fetchId(), skill), bot);

    setTimeout(() => {
        const relocation = session.spotRelocation;
        if (!relocation || relocation.token !== token) return;
        if (bot.isDead?.()) {
            cancel(session, bot, 'death');
            return;
        }
        if (!bot.state.fetchCasts?.()) {
            cancel(session, bot, 'cast_interrupted');
            return;
        }
        if (BotTownTravel.hasCombatThreat(session, bot) || partyReturnInCombat(session)) {
            cancel(session, bot, 'combat_interrupt');
            return;
        }
        if (relocation.castOrigin && (Math.hypot(bot.fetchLocX() - relocation.castOrigin.locX,
            bot.fetchLocY() - relocation.castOrigin.locY) > 16 || Math.abs(bot.fetchLocZ() - relocation.castOrigin.locZ) > 32)) {
            cancel(session, bot, 'cast_moved');
            return;
        }

        bot.state.setCasts(false);
        if (transitTown) {
            invoke('GameServer/Actor/Generics/TeleportTo')(session, bot, {
                locX: transitTown.x, locY: transitTown.y, locZ: transitTown.z
            });
            session.spotRelocation = { ...relocation, arrivalPending: true };
            session.townRoutePlan = null;
            TownNpcApproach.reset(session);
            CompanionNavigationRecovery.clear(session);
            setTimeout(() => {
                if (session.spotRelocation?.token !== token) return;
                session.spotRelocation = undefined;
            }, TELEPORT_SETTLE_MS);
            return;
        }
        completeTeleport(session, bot, spot, relocation, 'soe_gatekeeper');
    }, SOE_CAST_MS);
    return true;
}

// One recovery per way out of a town (its gatekeeper): a bot that cannot reach it is stuck
// in the town whichever spot it is bound for, so a new spot keeps the failures counted.
function recoveryKey(relocation) {
    return `${relocation.gatekeeper.town}:${relocation.gatekeeper.npcSelfId}`;
}

function startEmergencyScroll(session, bot, spot, destination, preserveSpot = false) {
    session.townEmergencyEscapeAt = Date.now();
    delete session.townTravelRecovery;
    const started = startScroll(session, bot, spot, destination, 'town_stuck_after_recovery', null, preserveSpot);
    if (started) Metrics.recordTownStuckEscape();
    return started;
}

function recoverOrDefer(session, bot, reason = 'gatekeeper_route_timeout') {
    const relocation = session?.spotRelocation;
    if (!relocation || relocation.method !== 'town_gatekeeper' || relocation.arrivalPending) return false;
    const approach = TownNpcApproach.planOpen(session, bot, relocation.gatekeeper, 'town_gatekeeper', { bodiesNear: TownNpcBodies.seenBy(bot) });
    if (approach?.ready && !bot.isDead?.() && !BotTownTravel.hasCombatThreat(session, bot)) {
        relocation.startedAt = Date.now();
        return tick(session, bot);
    }
    const diagnostic = session.lastPathfinding;
    // A timeout while queued is not evidence of impassable geometry. A
    // completed usable path without physical progress can be a stuck executor.
    const confirmed = !session.pendingPathRequest && !diagnostic?.error && (reason === 'gatekeeper_route_unreachable'
        || (diagnostic?.routeUsable === true && !diagnostic.error
            && diagnostic.at >= relocation.startedAt && !session.pendingPathRequest));
    if (!confirmed) TownTransitPolicy.observeRecovery(session, bot, recoveryKey(relocation), true);
    const safe = !bot.isDead?.() && !BotTownTravel.hasCombatThreat(session, bot);
    const escape = safe && confirmed && TownTransitPolicy.escapeAfterFailure(
        session, bot, recoveryKey(relocation), relocation.token);
    cancel(session, bot, reason);
    TownTransitPolicy.defer(session, bot, reason);
    Metrics.recordTownDepartureRouteFailure();
    // The way to the gatekeeper is the town's, not the spot's: a failure marks no spot
    // (another spot leaves by the same gatekeeper). It is retried after the cooldown, and
    // a confirmed failure repeated while the body stays put ends in the Scroll of Escape.
    if (Trace.on()) Trace.record({ kind: 'note', bot: Number(bot.fetchId?.()), name: 'town_departure_failed', reason,
        town: String(relocation.gatekeeper.town), spot: String(relocation.spotId), outcome: escape ? 'escape' : 'retry' });
    if (!escape) return false;
    const spot = SpotService.findById(relocation.spotId) || { id: relocation.spotId, center: relocation.destination };
    return startEmergencyScroll(session, bot, spot, relocation.destination, relocation.preserveSpot);
}

function startViaTownGatekeeper(session, bot, spot, targetLoc = null, options = {}) {
    if (!session || !bot || !spot) return false;
    if (session.spotRelocation) return session.spotRelocation.spotId === spot.id;
    if (Number(session.townTravelRetryAt || 0) > Date.now()) return false;

    const destination = { ...(targetLoc || spot.center) };
    if (!['locX', 'locY', 'locZ'].every((key) => hasFiniteCoordinate(destination[key]))) return false;
    const from = botLocation(bot);
    const gatekeeper = options.townName
        ? TownGatekeeperCatalog.targetForTown(options.townName, { from })
        : TownGatekeeperCatalog.targetNear(from);
    if (!gatekeeper) return false;

    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
    session.spotRelocation = {
        token: Symbol('town-gatekeeper-relocation'),
        spotId: spot.id,
        destination: {
            locX: Number(destination.locX),
            locY: Number(destination.locY),
            locZ: Number(destination.locZ)
        },
        gatekeeper,
        startedAt: Date.now(),
        lastCommandAt: 0,
        method: 'town_gatekeeper',
        preserveSpot: options.preserveSpot === true
    };
    tick(session, bot);
    return true;
}

function tick(session, bot) {
    const relocation = session?.spotRelocation;
    if (!relocation || relocation.method !== 'town_gatekeeper') return false;
    if (relocation.arrivalPending) return true;
    if (bot.isDead?.()) {
        cancel(session, bot, 'death');
        return false;
    }
    if (BotTownTravel.hasCombatThreat(session, bot)) {
        cancel(session, bot, 'combat_interrupt');
        return false;
    }

    TownTransitPolicy.observeRecovery(session, bot, recoveryKey(relocation));

    const approach = TownNpcApproach.planOpen(session, bot, relocation.gatekeeper, 'town_gatekeeper', { bodiesNear: TownNpcBodies.seenBy(bot) });
    const interacted = TownTransitPolicy.interact(relocation, bot, approach?.ready === true);
    if (approach?.ready && !interacted) return true;
    if (interacted) {
        const spot = SpotService.findById(relocation.spotId) || {
            id: relocation.spotId,
            name: 'a hunting ground',
            center: relocation.destination
        };
        completeTeleport(session, bot, spot, relocation, 'town_gatekeeper');
        return true;
    }

    if (Date.now() - Number(relocation.lastCommandAt || 0) < MOVE_RETRY_MS) return true;
    relocation.lastCommandAt = Date.now();
    const navigation = CompanionNavigationRecovery.move(
        session,
        bot,
        approach?.destination || relocation.gatekeeper,
        'town_gatekeeper_departure',
        {
            targetActor: null,
            arrivalRadius: approach?.arrivalRadius || GATEKEEPER_INTERACTION_RADIUS
        }
    );
    if (navigation.reason === 'budget_deferred') TownTransitPolicy.observeRecovery(session, bot, recoveryKey(relocation), true);
    if (navigation.status === 'exhausted') {
        return recoverOrDefer(session, bot, 'gatekeeper_route_unreachable');
    }
    return true;
}

module.exports = {
    GATEKEEPER_INTERACTION_RADIUS,
    SOE_CAST_MS,
    TELEPORT_SETTLE_MS,
    active,
    partyReturnInCombat,
    cancel,
    recoverOrDefer,
    start,
    startViaEscape,
    startViaTownGatekeeper,
    startFromClanHall,
    tick
};
