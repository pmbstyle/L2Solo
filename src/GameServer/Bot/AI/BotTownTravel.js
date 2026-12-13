const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const FailureLog = require('../../../FailureLog');
const Speech = invoke('GameServer/Bot/AI/BotSpeechTemplates');
const ServerResponse = invoke('GameServer/Network/Response');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const TownChatter = invoke('GameServer/Bot/AI/TownChatter');
const TownTransitPolicy = invoke('GameServer/Bot/AI/TownTransitPolicy');
const Karma = invoke('GameServer/Karma');
const TripPayment = invoke('GameServer/Bot/Travel/TripPayment');
const BotLifeState = invoke('GameServer/Bot/Population/BotLifeState');
const TradeMeetings = invoke('GameServer/AfkTrade/TradeMeetingService');

const SOE_SKILL_ID = 2013;
const SOE_CAST_MS = TripPayment.SCROLL_CAST_MS;
const SOE_DISTANCE = 2500;
const MEETING_STALL_RETRY_MS = 5000;
const MEETING_STALL_MAX_RETRY_MS = 30000;
// A supply errand's return whose hot write failed writes again after this, this many writes in all
// (returnSupplyHot).
const SUPPLY_RETURN_RETRY_MS = 5000;
const SUPPLY_RETURN_ATTEMPTS = 4;
const supplyReturnTimers = new Map();

function standUp(session, bot) {
    if (!bot?.state?.fetchSeated?.()
        || bot.isDead?.()
        || typeof session?.dataSendToMeAndOthers !== 'function'
        || !invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(bot)) {
        return false;
    }
    return invoke('GameServer/Actor/Generics/Posture')(session, bot, false);
}

function distance2d(bot, target) {
    const dx = bot.fetchLocX() - target.x;
    const dy = bot.fetchLocY() - target.y;
    return Math.sqrt(dx * dx + dy * dy);
}

function hasCombatThreat(session, bot) {
    const recentIncoming = !!session.incomingThreatId &&
        Date.now() - Number(session.incomingThreatAt || 0) <= 5000;
    return !!session.pvpDefense || !!session.currentTargetId || recentIncoming || !!bot.state.fetchHits?.()
        || !!(session.partyCompanion === true && session.followPlayerSession
            && invoke('GameServer/Bot/AI/BotRaidSafety').syncPlayerPartyRaid(session.followPlayerSession));
}

function inCombat(session, bot) {
    return hasCombatThreat(session, bot) || !!bot.state.fetchCasts?.();
}

// The paid route token covers only one physical leg. Accepted custody keeps
// ordinary AI paused through subsequent walks and the wait for settlement.
// Preserve the plan so an existing shopping continuation can still resume it.
function holdMeeting(session, bot, interrupted = false) {
    const id = Number(bot.fetchId());
    const current = BotLifeState.cachedState?.(id);
    const state = current || (session.coldLifeState?.characterId === id ? session.coldLifeState : null);
    const marker = session.tradeMeetingPresence;
    const meetingId = (marker?.actorId === id && marker.id) || state?.stats?.tradeMeeting?.[0];
    if (!meetingId || interrupted || hasCombatThreat(session, bot)) {
        session.meetingAiHold = undefined;
        if (meetingId && session.meetingTravel?.id === meetingId) session.meetingTravel = undefined;
        return false;
    }
    standUp(session, bot);
    const now = Date.now();
    const locX = bot.fetchLocX(), locY = bot.fetchLocY(), locZ = bot.fetchLocZ();
    const held = session.meetingAiHold;
    if (held?.actor !== bot || held.id !== meetingId) {
        session.meetingAiHold = {
            actor: bot,
            id: meetingId,
            lastWakeAt: now,
            stalledSince: now,
            retryMs: MEETING_STALL_RETRY_MS,
            lastX: locX,
            lastY: locY,
            lastZ: locZ
        };
        // Wake once on acquisition/recovery, never poll the native queue on
        // waiting ticks. Physical arrivals continue through presenceChanged.
        TradeMeetings.wake(id);
        return true;
    }
    const moved = locX !== held.lastX || locY !== held.lastY || locZ !== held.lastZ;
    held.lastX = locX;
    held.lastY = locY;
    held.lastZ = locZ;
    const hasAnchor = marker?.actorId === id && marker.id === meetingId
        && Number.isFinite(marker.locX) && Number.isFinite(marker.locY) && Number.isFinite(marker.locZ);
    const atAnchor = hasAnchor
        && Math.hypot(locX - marker.locX, locY - marker.locY, locZ - marker.locZ) <= 200;
    const busy = moved
        || !!session.meetingTravel
        || !!session.pendingActorTeleport
        || !!session.townEscape
        || !!bot.state?.fetchTowards?.()
        || !!bot.state?.fetchAnimated?.()
        || !!bot.state?.fetchCasts?.()
        || !!bot.state?.fetchPickinUp?.();
    const progressed = atAnchor
        || moved
        || !!session.pendingActorTeleport
        || !!session.townEscape;
    if (progressed) {
        held.retryMs = MEETING_STALL_RETRY_MS;
    }
    if (atAnchor || busy) {
        held.stalledSince = 0;
        return true;
    }
    if (!held.stalledSince) held.stalledSince = now;
    const retryMs = Number(held.retryMs || MEETING_STALL_RETRY_MS);
    if (now - held.stalledSince >= retryMs && now - held.lastWakeAt >= retryMs) {
        held.lastWakeAt = now;
        held.stalledSince = now;
        held.retryMs = Math.min(MEETING_STALL_MAX_RETRY_MS, retryMs * 2);
        TradeMeetings.wake(id);
    }
    return true;
}

function clearCombatTrip(session) {
    session.pendingTownTrip = undefined;
    session.townEscape = undefined;
}

function revealSupplyErrand(session, bot, options = {}) {
    if (session?.supplyErrandHidden !== true) return;
    session.supplyErrandHidden = false;
    session.dataSendToOthers?.(ServerResponse.charInfo(bot), bot);
    session.dataSendToOthers?.(ServerResponse.relationChanged(bot), bot);
    // Do not leave a half-started errand blocking the next player request.
    // The combat state remains authoritative; the player can ask again once
    // the party is safe.
    if (options.clearErrand === true && session.companionShopping?.kind === 'player_resource_purchase') {
        session.companionShopping = undefined;
        session.shoppingTarget = undefined;
        session.resumeAfterShopping = undefined;
        session.preShopLocation = undefined;
    }
}

function revealInterruptedSupplyErrand(session, bot) {
    revealSupplyErrand(session, bot, { clearErrand: true });
}

// A supply errand's end: the parked bot's row turns hot before `resume` runs its AI again, so the
// bot is not hot in memory while its row is cold (two owners). A failed write (LifeState.markHot
// counts it) keeps the bot parked, its AI stopped, and writes again from the latest cached row
// (a conflict means the row moved) every SUPPLY_RETURN_RETRY_MS, up to SUPPLY_RETURN_ATTEMPTS
// writes; then it resumes with the row left cold, as before this rule, counted as
// population.supply_return_cold. Only a return still in its 'returning' phase writes or resumes:
// another owner (a const party, a cooldown) that took the bot meanwhile keeps it. With the
// population off markHot writes nothing (null) and the errand resumes at once.
function returnSupplyHot(session, reason, resume, attempt = 1) {
    const actor = session.actor, returning = session.supplyErrandPhase === 'returning';
    const current = () => session.actor === actor && (!returning || session.supplyErrandPhase === 'returning');
    if (invoke('GameServer/Bot/Population/PopulationConfig').enabled === false) return Promise.resolve(resume());
    const PopulationService = invoke('GameServer/Bot/Population/PopulationService');
    return Promise.resolve().then(() => PopulationService.markHot(session, reason))
        .catch(error => FailureLog.note('population.mark_hot', error))
        .then((saved) => {
            if (!actor || !current()) return null;
            // A bot that was not parked cold was hot all along: nothing to wait for.
            if (saved || !returning) return resume();
            if (attempt >= SUPPLY_RETURN_ATTEMPTS) {
                FailureLog.note('population.supply_return_cold', Error(`supply errand of ${actor.fetchId?.()} resumed with its row cold after ${attempt} hot writes failed`));
                return resume();
            }
            return new Promise((resolve) => {
                const timer = setTimeout(() => { supplyReturnTimers.delete(timer); resolve(true); }, SUPPLY_RETURN_RETRY_MS);
                timer.unref?.();
                supplyReturnTimers.set(timer, resolve);
            }).then((due) => {
                if (!due || !current()) return null;
                const latest = BotLifeState.cachedState?.(Number(actor.fetchId?.()));
                if (latest) session.coldLifeState = latest;
                return returnSupplyHot(session, reason, resume, attempt + 1);
            });
        });
}

// Shutdown (PopulationService.stop): a waiting return writes nothing more.
function stopSupplyReturns() {
    for (const [timer, resolve] of supplyReturnTimers) { clearTimeout(timer); resolve(false); }
    supplyReturnTimers.clear();
}

function restoreSupplyHot(session, bot, reason = 'supply_errand_interrupted') {
    if (session?.supplyErrandPhase !== 'cold') {
        revealInterruptedSupplyErrand(session, bot);
        return Promise.resolve({ ok: true, reason: 'not_parked_cold' });
    }

    session.supplyErrandPhase = 'returning';
    revealInterruptedSupplyErrand(session, bot);
    if (session.coldLifeState) {
        session.coldLifeState = { ...session.coldLifeState, activity: session.plan || 'hunting' };
        refreshPartyMemberships([session], invoke);
    }
    const BotAI = invoke('GameServer/Bot/BotAI');
    BotAI.stop?.(session);
    return returnSupplyHot(session, reason, () => {
        session.supplyErrandPhase = undefined;
        BotAI.init?.(session);
        return { ok: true, reason };
    }).then(done => done || { ok: false, reason: 'session_gone' });
}

function interruptEscape(session, bot) {
    if (!session.townEscape) return false;
    session.townEscape = undefined;
    session.meetingTravel = undefined;
    session.pendingTownTrip = session.pendingTownTrip || { reason: 'Finishing the fight before going to town.', requestedAt: Date.now(),
        forced: session.townTripForced === true };
    session.plan = session.partyCompanion === true && session.followPlayerSession ? 'following' : 'hunting';
    bot.state.setCasts(false);
    restoreSupplyHot(session, bot, 'supply_errand_interrupted');
    return true;
}

function beginEscape(session, bot, town, options = {}) {
    const token = Symbol('bot_town_escape');
    const skill = {
        fetchSelfId: () => SOE_SKILL_ID,
        fetchCalculatedHitTime: () => SOE_CAST_MS,
        fetchReuseTime: () => 0
    };

    session.townEscape = { token, town: town.name, startedAt: Date.now(), completesAt: Date.now() + SOE_CAST_MS };
    if (session.supplyErrandHidden !== true) standUp(session, bot);
    bot.state.setCasts(true);
    if (session.supplyErrandHidden !== true) {
        session.dataSendToMeAndOthers?.(ServerResponse.skillStarted(bot, bot.fetchId(), skill), bot);
    }

    setTimeout(() => {
        if (session.townEscape?.token !== token) return;
        if (bot.isDead() || hasCombatThreat(session, bot) || !bot.state.fetchCasts() || options.canDepart?.() === false) {
            bot.state.setCasts(false);
            session.townEscape = undefined;
            session.meetingTravel = undefined;
            session.plan = session.partyCompanion === true && session.followPlayerSession ? 'following' : 'hunting';
            restoreSupplyHot(session, bot, 'supply_errand_interrupted');
            return;
        }

        bot.state.setCasts(false);
        session.townEscape = undefined;
        const destination = { locX: town.x, locY: town.y, locZ: town.z };
        if (session.supplyErrandHidden === true) {
            // A companion supply run is a parked cold operation. The player
            // sees the request and the eventual return, never a bot walking
            // across the world or teleporting through intermediate locations.
            bot.setLocXYZ?.(destination);
        } else {
            const TeleportTo = invoke('GameServer/Actor/Generics/TeleportTo');
            TeleportTo(session, bot, destination, { onArrival: options.onPhysicalArrival });
        }
        if (typeof options.onArrival === 'function') {
            Promise.resolve(options.onArrival(destination)).catch((error) => {
                utils.infoWarn('BotTownTravel', 'arrival callback failed for %s: %s', bot.fetchName?.() || bot.fetchId?.(), error.message || error);
            });
        }
        BotEventJournal.record({
            botId: bot.fetchId(),
            eventType: 'travel_complete',
            summary: `${bot.fetchName?.() || 'Bot'} arrived in ${town.name}.`,
            weight: 3,
            dedupeKey: `travel:${bot.fetchId()}:${town.name}`,
            coalesceWindowMs: 30000,
            meta: { town: town.name, mode: 'scroll_of_escape' }
        });
    }, SOE_CAST_MS);
}

function karmaTown() {
    const town = Object.values(invoke('GameServer/World/TownRespawn').towns).find((candidate) => candidate.name === Karma.TOWN_NAME);
    return { name: town.name, x: town.locX, y: town.locY, z: town.locZ };
}

// A walk to town that found no way (ShoppingState: the visit's route exhausted on a
// field). The body walks to town again only from other ground (its declared spot), by
// scroll, or once it stands in it. The hold is on the ground, not on a town: the trip
// owner and the merchant's town may name different towns, and a body that found no way
// out of here finds none to another town either. Our choice: C4 has no server walk; a
// player who cannot walk to town hunts on until he reads a scroll, moves or dies.
function walkFailed(session) {
    session.townWalkFailed = { spotId: session.currentSpot?.id ?? null };
}
const walkHeld = (session, alreadyInTown) => !alreadyInTown && !!session.townWalkFailed
    && session.townWalkFailed.spotId === (session.currentSpot?.id ?? null);

// options.forced: a trip the held leaf did not order (a bag cleanup, a flight from unsafe
// ground, a player's ask), kept through a deferral; its arrival wakes the build (ShoppingState.arrive).
function request(session, bot, BotAI, reason, options = {}) {
    if (session.partyCompanion === true && session.followPlayerSession && options.allowCompanion !== true) return 'companion';
    const pending = session.pendingTownTrip || {};
    const forced = options.forced === true || pending.forced === true;
    session.pendingTownTrip = { reason: reason || pending.reason || null, requestedAt: pending.requestedAt || Date.now(), forced };
    if (Number(session.townTravelRetryAt || 0) > Date.now()) return 'deferred';
    if (inCombat(session, bot)) return 'deferred';
    // A physical teleport already submitted must settle first. Otherwise a
    // farm route must release movement before the selected town errand owns it.
    if (session.spotRelocation?.arrivalPending) return 'deferred';
    // A bot with karma walks to Floran, the town where a PK trades (design
    // 5.8): no scroll, no gatekeeper.
    const red = Karma.closesTowns(bot.fetchKarma?.());
    if (red && options.forceScrollOfEscape === true) return 'unpaid';
    const town = red ? karmaTown() : options.destinationTown || BotAI.getClosestTown(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ());
    const alreadyInTown = TownTransitPolicy.townAt(bot) === town.name;
    const wantsScroll = !red && !alreadyInTown && (options.forceScrollOfEscape === true || distance2d(bot, town) > SOE_DISTANCE);
    // The scroll is spent and the gatekeeper paid into another town, as for a
    // player (TripPayment). Without a scroll the bot walks; a trip that must
    // be made by scroll (a hidden supply errand) is refused instead.
    const fare = { scroll: true, fee: options.destinationTown
        ? TripPayment.fee({ locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() },
            { locX: town.x, locY: town.y, locZ: town.z }) ?? 0
        : 0 };
    const affordable = wantsScroll && TripPayment.hasActorScroll(bot) && !TripPayment.fareShort(
        options.forceScrollOfEscape === true ? 'hot_errand' : 'hot', fare.fee, TripPayment.actorAdena(bot));
    if (wantsScroll && !affordable && options.forceScrollOfEscape === true) return 'unpaid';
    const usesScroll = wantsScroll && affordable;
    if (!usesScroll && walkHeld(session, alreadyInTown)) return 'deferred';
    if (session.spotRelocation) {
        invoke('GameServer/Bot/AI/BotSpotTravel').cancel(session, bot, 'town_trip');
        bot.automation?.abortAll?.(bot);
    }
    session.preShopLocation = { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() };
    session.plan = 'shopping';
    session.shopTimer = Date.now();
    session.townTripForced = forced;
    session.shoppingRestock = undefined;
    if (options.preserveShoppingTarget !== true) session.shoppingTarget = undefined;
    if (options.announce !== false) {
        TownChatter.say(session, BotAI, 'town-trip-start', Speech.lines('town.town-trip-start', { town: town.name }));
    }
    session.pendingTownTrip = undefined;

    if (usesScroll) {
        TripPayment.payActor(session, bot, fare);
        beginEscape(session, bot, town, options);
        return 'escape';
    }

    standUp(session, bot);
    bot.moveTo({
        from: { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() },
        to: { locX: town.x, locY: town.y, locZ: town.z }
    });
    return 'walk';
}

async function requestMeeting(session, bot, meeting, side) {
    if (hasCombatThreat(session, bot) || bot.isDead() || session.meetingTravel || session.pendingActorTeleport) return;
    const Database = invoke('Database');
    const Routes = require('../Travel/TravelRoutes'), suffix = side ? 'B' : 'A';
    const route = JSON.parse(meeting[`route${suffix}`]);
    const token = session.meetingTravel = { id: meeting.id };
    const point = { locX: meeting.locX, locY: meeting.locY, locZ: meeting.locZ };
    const position = () => ({ locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() });
    const permitted = () => Karma.meetingRouteAllowed(bot.fetchKarma?.(), meeting.town, route);
    const valid = () => session.meetingTravel === token && !bot.isDead() && !hasCombatThreat(session, bot) && permitted();
    const cancelRoute = async reason => {
        session.meetingTravel = undefined;
        TradeMeetings.acceptRows(await Database.cancelTradeMeeting(meeting.id, reason));
        TradeMeetings.wake(bot.fetchId());
    };
    const pay = async (legId, fee, scroll) => {
        const latest = await Database.fetchTradeMeeting(meeting.id);
        if (!valid() || latest?.state !== 'accepted') return null;
        const saved = JSON.parse(latest[`leg${suffix}`] || 'null');
        const sequence = saved?.legId === legId ? saved.sequence : latest[`nextLeg${suffix}`];
        const result = await Database.payTradeMeetingLeg(meeting.id, side, sequence, legId, fee, scroll);
        TradeMeetings.acceptRows(result);
        if (result?.pending === false) { TradeMeetings.wake(bot.fetchId()); return null; }
        await invoke('GameServer/AfkTrade/AfkTradeService').syncOnlineInventory(bot.fetchId(), await Database.fetchItems(bot.fetchId(), 'town_travel_meeting'));
        return sequence;
    };
    const finish = () => {
        if (!valid()) { session.meetingTravel = undefined; return; }
        session.meetingTravel = undefined;
        standUp(session, bot);
        bot.moveTo({ from: position(), to: point });
    };
    const hop = async () => {
        if (!valid()) { session.meetingTravel = undefined; return; }
        if (route.method === 'walk' || Karma.closesTowns(bot.fetchKarma?.())) { finish(); return; }
        const native = Routes.between(position(), point), step = native.route?.steps?.[0];
        if (!native.route) { await cancelRoute('route_unavailable'); return; }
        if (!step) { finish(); return; }
        const latest = await Database.fetchTradeMeeting(meeting.id);
        const held = JSON.parse(latest?.[`leg${suffix}`] || 'null');
        if (native.route.fee > Number(latest?.[`routeReserve${suffix}`]) && !held?.legId?.startsWith('gk:')) {
            await cancelRoute('route_unfunded'); return;
        }
        const gatekeeper = require('../../World/NpcObjectIndex').nearTemplate(invoke('GameServer/World/World'),
            step.npcId, native.start.locX, native.start.locY, 1200);
        if (!gatekeeper) throw Error('trade_meeting_gatekeeper_unavailable');
        const gate = { locX: gatekeeper.fetchLocX(), locY: gatekeeper.fetchLocY(), locZ: gatekeeper.fetchLocZ() };
        if (Math.hypot(bot.fetchLocX() - gate.locX, bot.fetchLocY() - gate.locY) > 200) {
            session.meetingTravel = undefined;
            if (session.tradeMeetingPresence) { session.tradeMeetingPresence.waypoint = gate; session.tradeMeetingPresence.atWaypoint = false; }
            standUp(session, bot);
            bot.moveTo({ from: position(), to: gate });
            return;
        }
        if (session.tradeMeetingPresence) delete session.tradeMeetingPresence.waypoint;
        const legId = `gk:${step.locX}:${step.locY}:${step.locZ}`;
        const sequence = await pay(legId, step.fee, false);
        if (sequence === null || !valid()) { session.meetingTravel = undefined; return; }
        standUp(session, bot);
        if (!invoke('GameServer/Actor/Generics/TeleportTo')(session, bot, step, {
            onArrival: async () => {
                try {
                    await Database.acknowledgeTradeMeetingLeg(meeting.id, side, sequence);
                    await hop();
                } catch (error) { session.meetingTravel = undefined; utils.infoWarn('AfkTrade', 'meeting hop: %s', error.message); }
            }
        })) session.meetingTravel = undefined;
    };
    try {
        if (!permitted()) { await cancelRoute('karma_blocks_route'); return; }
        const saved = JSON.parse(meeting[`leg${suffix}`] || 'null');
        // An interrupted recall spent its scroll. Continue on foot; never
        // cast again using an old receipt as another physical scroll.
        if (saved?.legId?.split(':')[0] === 'soe') await Database.acknowledgeTradeMeetingLeg(meeting.id, side, saved.sequence);
        if (saved?.legId?.startsWith('walk:') || saved?.legId === 'outbound')
            await Database.acknowledgeTradeMeetingLeg(meeting.id, side, saved.sequence);
        if (saved?.legId?.startsWith('gk:')) {
            const coords = saved.legId.slice(3).split(':').map(Number);
            if (coords.length === 3 && coords.every(Number.isFinite)
                && Math.hypot(bot.fetchLocX() - coords[0], bot.fetchLocY() - coords[1], bot.fetchLocZ() - coords[2]) <= 200)
                await Database.acknowledgeTradeMeetingLeg(meeting.id, side, saved.sequence);
        }
        if (route.scroll && meeting[`nextLeg${suffix}`] === 1) {
            const sequence = await pay('soe', 0, true), native = Routes.between(position(), point);
            if (sequence === null || !valid()) { session.meetingTravel = undefined; return; }
            beginEscape(session, bot, { name: native.start.name, x: native.start.locX, y: native.start.locY, z: native.start.locZ },
                { canDepart: valid, onPhysicalArrival: async destination => {
                    if (!valid() || Math.hypot(bot.fetchLocX() - destination.locX,
                        bot.fetchLocY() - destination.locY, bot.fetchLocZ() - destination.locZ) > 200) {
                        session.meetingTravel = undefined;
                        return;
                    }
                    await Database.acknowledgeTradeMeetingLeg(meeting.id, side, sequence);
                    await hop();
                } });
        } else await hop();
    } catch (error) {
        session.meetingTravel = undefined;
        if (error.message === 'trade_meeting_gatekeeper_unavailable') {
            await cancelRoute('route_unavailable');
            return;
        }
        throw error;
    }
}

module.exports = {
    SOE_CAST_MS,
    SOE_DISTANCE,
    walkFailed,
    clearCombatTrip,
    hasCombatThreat,
    inCombat,
    holdMeeting,
    interruptEscape,
    request,
    requestMeeting,
    revealSupplyErrand,
    restoreSupplyHot,
    returnSupplyHot,
    stopSupplyReturns
};
