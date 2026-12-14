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

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelSpotParsePoint',
    'botAiPlanTravelSpotCancelEval',
    'botAiPlanTravelSpotArrivalSummary',
    'botAiPlanTravelSpotEvalScrollComplete',
    'botAiPlanTravelSpotEvalRecovery',
    'botAiPlanTravelSpotEvalTick',
    'botAiPlanTravelSpotStartPrecheck'
]);

const SOE_SKILL_ID = 2013;
const SOE_CAST_MS = 20000;
const TELEPORT_SETTLE_MS = 1200;
const GATEKEEPER_INTERACTION_RADIUS = 300;
const coordOrNaN = (v) => (v !== null && v !== undefined && String(v).trim() !== '' ? Number(v) : NaN);
const parsePoint = (pt) => pt ? loadAddon().botAiPlanTravelSpotParsePoint(coordOrNaN(pt.locX), coordOrNaN(pt.locY), coordOrNaN(pt.locZ)) : null;
const active = (session) => !!session?.spotRelocation;
const botLocation = (bot) => ({ locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() });

function partyReturnInCombat(session) {
    const dest = session?.backgroundPartyReturn;
    if (!dest || dest.partyId !== session.hotBackgroundPartyId || dest.spotId !== session.spotRelocation?.spotId) return false;
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(session.hotBackgroundPartyId);
    const awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    if (require('../../Clan/ClanRaidExpedition').helper(party, session)) return !!awareness.npcThreateningActor(session);
    const leader = invoke('GameServer/Bot/AI/HotBackgroundParty').partyLeader(session);
    const revival = invoke('GameServer/Bot/AI/PartyRevivalService');
    awareness.invalidateThreatProjection(leader);
    if (revival.partyCombatInProgress(leader)) return true;
    if (leader === session) return false;
    awareness.invalidateThreatProjection(session);
    return revival.partyCombatInProgress(session);
}

function cancel(session, bot, reason = 'cancelled') {
    const ev = loadAddon().botAiPlanTravelSpotCancelEval(!!session?.spotRelocation, !!session?.spotRelocation?.arrivalPending, String(reason));
    if (!ev.ok) return false;
    const relocation = session.spotRelocation;
    if (ev.clearRecovery) delete session.townTravelRecovery;
    session.spotRelocation = undefined;
    bot?.state?.setCasts?.(false);
    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
    session.lastSpotRelocation = { spotId: relocation.spotId, method: relocation.method, preserveSpot: relocation.preserveSpot === true, reason, at: Date.now() };
    return true;
}

function completeTeleport(session, bot, spot, relocation, method) {
    delete session.townTravelRecovery;
    invoke('GameServer/Actor/Generics/TeleportTo')(session, bot, relocation.destination);
    const arrivedSpot = SpotService.findById(spot.id) || spot;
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
        session.lastSpotRelocation = { spotId: arrivedSpot.id, method, ...(relocation.recoveryReason ? { recoveryReason: relocation.recoveryReason } : {}), at: Date.now() };
    }, TELEPORT_SETTLE_MS);
    const summary = loadAddon().botAiPlanTravelSpotArrivalSummary(method, String(bot.fetchName?.() || ''), String(arrivedSpot.name || ''), String(relocation.gatekeeper?.town || ''), String(relocation.gatekeeper?.name || ''));
    BotEventJournal.record({ botId: bot.fetchId(), eventType: 'travel_complete', summary, weight: 2, dedupeKey: `spot-travel:${bot.fetchId()}:${arrivedSpot.id}`, coalesceWindowMs: 30000, meta: { spotId: arrivedSpot.id, method, ...(relocation.recoveryReason ? { recoveryReason: relocation.recoveryReason } : {}) } });
}

function startFromClanHall(session, bot, spot, destination) {
    const hall = require('../../ClanHall/Runtime').forActor(bot);
    const services = require('../../ClanHall/Services');
    const pt = parsePoint(destination);
    if (!hall || !services.near(bot, services.manager(hall)) || session.spotRelocation || bot.isDead?.() || BotTownTravel.hasCombatThreat(session, bot) || !spot || !pt) return false;
    completeTeleport(session, bot, spot, { token: Symbol('clan-hall-departure'), spotId: spot.id, destination: pt, method: 'clan_hall' }, 'clan_hall');
    return true;
}

function start(session, bot, spot, targetLoc = null) {
    if (!session || !bot || !spot) return false;
    const dest = parsePoint(targetLoc || spot.center);
    const townName = dest ? TownTransitPolicy.townAt(bot) : null;
    const check = loadAddon().botAiPlanTravelSpotStartPrecheck(!!session.spotRelocation, session.spotRelocation?.spotId === spot.id, Number(session.townTravelRetryAt || 0), Date.now(), !!dest, !!townName);
    if (check === 'true') return true;
    if (check === 'false') return false;
    if (check === 'town') {
        const started = startViaTownGatekeeper(session, bot, spot, targetLoc, { townName });
        if (!started) {
            const escape = !bot.isDead?.() && !BotTownTravel.hasCombatThreat(session, bot) && TownTransitPolicy.escapeAfterFailure(session, bot, `${townName}:missing_gatekeeper`, Symbol('missing-gatekeeper'));
            TownTransitPolicy.defer(session, bot, 'town_gatekeeper_unavailable');
            if (escape) return startEmergencyScroll(session, bot, spot, dest);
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
    return startScroll(session, bot, spot, targetLoc, null, invoke('GameServer/Bot/BotAI').getClosestTown(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ()));
}

function startScroll(session, bot, spot, targetLoc = null, recoveryReason = null, transitTown = null, preserveSpot = !!transitTown) {
    const token = Symbol('spot-relocation');
    const destination = parsePoint(targetLoc || spot.center);
    if (!destination) return false;
    bot.automation?.abortAll?.(bot);
    session.spotRelocation = { token, spotId: spot.id, destination, startedAt: Date.now(), completesAt: Date.now() + SOE_CAST_MS, method: 'soe_gatekeeper', preserveSpot, ...(recoveryReason ? { recoveryReason } : {}), ...((recoveryReason || transitTown) ? { castOrigin: botLocation(bot) } : {}) };
    bot.state.setCasts(true);
    session.dataSendToMeAndOthers?.(ServerResponse.skillStarted(bot, bot.fetchId(), { fetchSelfId: () => SOE_SKILL_ID, fetchCalculatedHitTime: () => SOE_CAST_MS, fetchReuseTime: () => 0 }), bot);
    setTimeout(() => {
        const relocation = session.spotRelocation;
        if (!relocation || relocation.token !== token) return;
        const ev = loadAddon().botAiPlanTravelSpotEvalScrollComplete({ dead: !!bot.isDead?.(), casts: !!bot.state.fetchCasts?.(), combatThreat: !!BotTownTravel.hasCombatThreat(session, bot), partyReturnCombat: partyReturnInCombat(session), hasOrigin: !!relocation.castOrigin, ox: Number(relocation.castOrigin?.locX || 0), oy: Number(relocation.castOrigin?.locY || 0), oz: Number(relocation.castOrigin?.locZ || 0), cx: Number(bot.fetchLocX()), cy: Number(bot.fetchLocY()), cz: Number(bot.fetchLocZ()), hasTransitTown: !!transitTown });
        if (ev.action === 'cancel') { cancel(session, bot, ev.reason); return; }
        bot.state.setCasts(false);
        if (ev.action === 'transit') {
            invoke('GameServer/Actor/Generics/TeleportTo')(session, bot, { locX: transitTown.x, locY: transitTown.y, locZ: transitTown.z });
            session.spotRelocation = { ...relocation, arrivalPending: true };
            session.townRoutePlan = null;
            TownNpcApproach.reset(session);
            CompanionNavigationRecovery.clear(session);
            setTimeout(() => { if (session.spotRelocation?.token === token) session.spotRelocation = undefined; }, TELEPORT_SETTLE_MS);
            return;
        }
        completeTeleport(session, bot, spot, relocation, 'soe_gatekeeper');
    }, SOE_CAST_MS);
    return true;
}

function startEmergencyScroll(session, bot, spot, destination, preserveSpot = false) {
    session.townEmergencyEscapeAt = Date.now();
    delete session.townTravelRecovery;
    const started = startScroll(session, bot, spot, destination, 'town_stuck_after_recovery', null, preserveSpot);
    if (started) Metrics.recordTownStuckEscape();
    return started;
}

function recoverOrDefer(session, bot, reason = 'gatekeeper_route_timeout') {
    const reloc = session?.spotRelocation;
    const approach = reloc?.method === 'town_gatekeeper' && !reloc.arrivalPending ? TownNpcApproach.planOpen(session, bot, reloc.gatekeeper, 'town_gatekeeper', { bodiesNear: TownNpcBodies.seenBy(bot) }) : null;
    const safe = !bot.isDead?.() && !BotTownTravel.hasCombatThreat(session, bot);
    const diag = session.lastPathfinding;
    const ev = loadAddon().botAiPlanTravelSpotEvalRecovery({ relocActive: !!reloc, isGatekeeper: reloc?.method === 'town_gatekeeper', arrivalPending: !!reloc?.arrivalPending, approachReady: !!approach?.ready, safe, pendingPathRequest: !!session.pendingPathRequest, diagError: !!diag?.error, diagRouteUsable: diag?.routeUsable === true, diagAt: diag?.at != null ? Number(diag.at) : NaN, startedAt: Number(reloc?.startedAt || 0), reason: String(reason), town: String(reloc?.gatekeeper?.town || ''), npcSelfId: String(reloc?.gatekeeper?.npcSelfId ?? '') });
    if (ev.mode === 'none') return false;
    if (ev.mode === 'resume') { reloc.startedAt = Date.now(); return tick(session, bot); }
    if (ev.observeSuspended) TownTransitPolicy.observeRecovery(session, bot, ev.recoveryKey, true);
    const escape = safe && ev.confirmed && TownTransitPolicy.escapeAfterFailure(session, bot, ev.recoveryKey, reloc.token);
    cancel(session, bot, reason);
    TownTransitPolicy.defer(session, bot, reason);
    Metrics.recordTownDepartureRouteFailure();
    if (Trace.on()) Trace.record({ kind: 'note', bot: Number(bot.fetchId?.()), name: 'town_departure_failed', reason, town: String(reloc.gatekeeper.town), spot: String(reloc.spotId), outcome: escape ? 'escape' : 'retry' });
    if (!escape) return false;
    return startEmergencyScroll(session, bot, SpotService.findById(reloc.spotId) || { id: reloc.spotId, center: reloc.destination }, reloc.destination, reloc.preserveSpot);
}

function startViaTownGatekeeper(session, bot, spot, targetLoc = null, options = {}) {
    if (!session || !bot || !spot) return false;
    const destination = parsePoint(targetLoc || spot.center);
    const pre = loadAddon().botAiPlanTravelSpotStartPrecheck(!!session.spotRelocation, session.spotRelocation?.spotId === spot.id, Number(session.townTravelRetryAt || 0), Date.now(), !!destination, true);
    if (pre === 'true') return true;
    if (pre === 'false') return false;
    const from = botLocation(bot);
    const gatekeeper = options.townName ? TownGatekeeperCatalog.targetForTown(options.townName, { from }) : TownGatekeeperCatalog.targetNear(from);
    if (!gatekeeper) return false;
    TownNpcApproach.reset(session);
    CompanionNavigationRecovery.clear(session);
    session.spotRelocation = { token: Symbol('town-gatekeeper-relocation'), spotId: spot.id, destination, gatekeeper, startedAt: Date.now(), lastCommandAt: 0, method: 'town_gatekeeper', preserveSpot: options.preserveSpot === true };
    tick(session, bot);
    return true;
}

function tick(session, bot) {
    const reloc = session?.spotRelocation;
    const addon = loadAddon();
    const pre = addon.botAiPlanTravelSpotEvalTick({ hasReloc: !!reloc, isGatekeeper: reloc?.method === 'town_gatekeeper', arrivalPending: !!reloc?.arrivalPending, dead: !!bot.isDead?.(), combatThreat: !!BotTownTravel.hasCombatThreat(session, bot), approachReady: false, interacted: false, now: 0, lastCommandAt: 0 });
    if (pre === 'none') return false;
    if (pre === 'pending') return true;
    if (pre === 'cancel_death') { cancel(session, bot, 'death'); return false; }
    if (pre === 'cancel_combat') { cancel(session, bot, 'combat_interrupt'); return false; }
    const key = `${reloc.gatekeeper.town}:${reloc.gatekeeper.npcSelfId}`;
    TownTransitPolicy.observeRecovery(session, bot, key);
    const approach = TownNpcApproach.planOpen(session, bot, reloc.gatekeeper, 'town_gatekeeper', { bodiesNear: TownNpcBodies.seenBy(bot) });
    const interacted = TownTransitPolicy.interact(reloc, bot, approach?.ready === true);
    const step = addon.botAiPlanTravelSpotEvalTick({ hasReloc: true, isGatekeeper: true, arrivalPending: false, dead: false, combatThreat: false, approachReady: approach?.ready === true, interacted: !!interacted, now: Date.now(), lastCommandAt: Number(reloc.lastCommandAt || 0) });
    if (step === 'wait_interact' || step === 'wait_retry') return true;
    if (step === 'complete') { completeTeleport(session, bot, SpotService.findById(reloc.spotId) || { id: reloc.spotId, name: 'a hunting ground', center: reloc.destination }, reloc, 'town_gatekeeper'); return true; }
    reloc.lastCommandAt = Date.now();
    const navigation = CompanionNavigationRecovery.move(session, bot, approach?.destination || reloc.gatekeeper, 'town_gatekeeper_departure', { targetActor: null, arrivalRadius: approach?.arrivalRadius || GATEKEEPER_INTERACTION_RADIUS });
    if (navigation.reason === 'budget_deferred') TownTransitPolicy.observeRecovery(session, bot, key, true);
    if (navigation.status === 'exhausted') return recoverOrDefer(session, bot, 'gatekeeper_route_unreachable');
    return true;
}

module.exports = { GATEKEEPER_INTERACTION_RADIUS, SOE_CAST_MS, TELEPORT_SETTLE_MS, active, partyReturnInCombat, cancel, recoverOrDefer, start, startViaEscape, startViaTownGatekeeper, startFromClanHall, tick };
