'use strict';

const { GLUDIO, position, distance, contains } = require('./Rules');
const { GATEKEEPER_TOWNS, townKey, landingTown } = require('../Bot/Travel/TravelRoutes');
const Town = require('../World/TownRespawn');
const { towns } = Town;
const teleports = require('../World/C4GatekeeperTeleports');
const payment = require('../Bot/Travel/TripPayment');
const TownWays = require('../Bot/Travel/TownWays');
const posture = require('../Actor/Generics/Posture');
const Siege = require('./Runtime');
const { profileFor } = require('./BotSiegeProfiles');
const gludioRoutes = require('../../../data/World/gludio_siege_routes.json');
const otherRoutes = require('../../../data/World/castle_siege_roads.json');
const gateByTown = new Map(Object.entries(GATEKEEPER_TOWNS).map(([id, town]) => [town, Number(id)]));
const townApproachRange = 6000;
const rallyRadius = 1400;
const rallyRings = Array.from({ length: 24 }, (_, index) => 64 + 56 * index);
const rallyStallMs = 90000;
const rallyTravelLimitMs = 10 * 60000;
const point = ([locX, locY, locZ]) => ({ locX, locY, locZ });
const gludio = profileFor(GLUDIO.id);
const floranToDion = walkingRoad(otherRoutes.floran_to_dion.map(point));
const gludioRoads = new Map(Object.entries(gludioRoutes).filter(([key]) => key !== 'west_approach').map(([key, rows]) => {
    const west = ['gludin_village', 'abandoned_camp'].includes(key) ? gludioRoutes.west_approach : [];
    const waypoints = [...rows, ...west].map(point).concat(gludio.camp);
    return [key, walkingRoad(waypoints)];
}));
const castleRoads = new Map([[gludio.id, gludioRoads]]);

function walkingRoad(waypoints) {
    const length = waypoints.slice(1).reduce((sum, to, index) => sum + distance(waypoints[index], to), 0);
    return { waypoints, length };
}

function roadsFor(profile) {
    if (castleRoads.has(profile.id)) return castleRoads.get(profile.id);
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const anchors = [towns[profile.town], ...(profile.townWaypoints || []), profile.camp];
    const waypoints = [anchors[0]];
    // Each remote road starts at a town or a C4 gatekeeper landing and has
    // been checked against geodata with the castle gates closed.
    const roads = new Map(Object.entries(otherRoutes[profile.id] || {})
        .map(([key, rows]) => [key, walkingRoad(rows.map(point))]));
    for (let i = 1; i < anchors.length; i++) {
        const from = anchors[i - 1];
        const to = anchors[i];
        if (geo.canWalkStraight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ)) {
            waypoints.push(to);
            continue;
        }
        const leg = geo.findPath(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, 200000);
        if (!leg?.length || distance(leg.at(-1), to) > 24) break;
        waypoints.push(...leg.slice(1));
    }
    if (distance(waypoints.at(-1), profile.camp) <= 24) roads.set(profile.town, walkingRoad(waypoints));
    castleRoads.set(profile.id, roads);
    return roads;
}

function landingRoad(roads, point) {
    return [...roads.values()].find(road => distance(point, road.waypoints[0]) < 180);
}

function walkingDistance(from, camp, road) {
    if (!road) return Infinity;
    const points = road.waypoints;
    return distance(from, points[0]) + road.length + distance(points.at(-1), camp);
}

function townRoute(profile, start, from, camp, canUse, speed, adena, byFare = false) {
    const roads = roadsFor(profile);
    const queue = [{ town: start, fee: 0, seconds: 0, first: null }];
    const compare = byFare ? (a, b) => a.fee - b.fee || a.seconds - b.seconds
        : (a, b) => a.seconds - b.seconds || a.fee - b.fee;
    const visited = new Map();
    const walk = walkingDistance(from, camp, landingRoad(roads, from) || roads.get(start));
    let best = Number.isFinite(walk) ? { seconds: walk / speed, fee: 0, first: null } : null;
    while (queue.length) {
        queue.sort(compare);
        const stop = queue.shift();
        const previous = visited.get(stop.town) || [];
        if (best && compare(stop, best) >= 0 || previous.some(fee => fee <= stop.fee)) continue;
        visited.set(stop.town, [...previous, stop.fee]);
        const npcId = gateByTown.get(stop.town);
        for (const [destinationId] of teleports.lists[npcId] || []) {
            const point = teleports.destination(npcId, destinationId);
            if (!point || !canUse(point, npcId)) continue;
            const fee = stop.fee + point.price;
            if (fee > adena) continue;
            const seconds = stop.seconds + 30;
            const first = stop.first || { npcId, point };
            const town = Object.keys(towns).find(key => distance(towns[key], point) < 1800);
            const run = seconds + walkingDistance(point, camp, landingRoad(roads, point) || roads.get(town)) / speed;
            const route = { seconds: run, fee, first };
            if (Number.isFinite(run) && (!best || compare(route, best) < 0)) best = route;
            if (town && gateByTown.has(town)) queue.push({ town, fee, seconds, first });
        }
    }
    return best;
}

function nextHop(profile, start, from, camp, canUse, speed, adena) {
    return townRoute(profile, start, from, camp, canUse, speed, adena)?.first || null;
}

function walkSegment(session, bot, from, to, options) {
    // A bot activated while resting can still be seated after teleporting.
    posture(session, bot, false);
    bot.moveTo({ from, to: { ...to }, pathMaxNodes: 18000, ...options });
}

function march(session, bot, from, road, transit = false) {
    if (!session.siegeMarch && road) session.siegeMarch = { road, index: 0, retryAt: 0, transit };
    const order = session.siegeMarch;
    if (!order) return false;
    const { waypoints } = order.road;
    while (order.index < waypoints.length && distance(from, waypoints[order.index]) < 24) order.index++;
    const to = waypoints[order.index];
    if (!to) {
        session.siegeMarch = null;
        return false;
    }
    const now = Date.now();
    if (!session.pendingPathRequest && !bot.state.fetchTowards() && now >= order.retryAt) {
        order.retryAt = now + 1200;
        walkSegment(session, bot, from, to, { exactRouteLeg: true });
    }
    return true;
}

function resumeRoad(roads, from) {
    const Geo = invoke('GameServer/Geodata/GeodataEngine');
    for (const road of roads) {
        const points = road.waypoints;
        for (let i = 1; i < points.length; i++) {
            const a = points[i - 1], b = points[i];
            const dx = b.locX - a.locX, dy = b.locY - a.locY;
            const projection = ((from.locX - a.locX) * dx + (from.locY - a.locY) * dy) / (dx * dx + dy * dy);
            if (!(projection >= 0 && projection <= 1)) continue;
            const x = a.locX + dx * projection, y = a.locY + dy * projection;
            if (Math.hypot(from.locX - x, from.locY - y) > 48 ||
                !Geo.canWalkStraight(from.locX, from.locY, from.locZ, b.locX, b.locY, b.locZ)) continue;
            return { road, index: i, retryAt: 0 };
        }
    }
    return null;
}

function escapeLanding(from, camp) {
    return distance(from, camp) > 8000 ? landingTown(from) : null;
}

function approachTown(profile, from, town) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const coords = [from.locX, from.locY, from.locZ, town.locX, town.locY, town.locZ];
    if (geo.canWalkStraight(...coords)) return walkingRoad([from, town]);
    const path = geo.findPath(...coords, profile.pathMaxNodes || 18000);
    return path?.length && distance(path.at(-1), town) <= 24 ? walkingRoad(path) : null;
}

function spotTown(from, spotId) {
    const way = spotId == null ? null : TownWays.way(spotId);
    const town = towns[way?.townKey];
    return town && TownWays.leadsCloser(way, town, from)
        && TownWays.wayPoint(way, from, true, false, town) ? town : null;
}

function transportNeeds(castle, member, camp = profileFor(castle.id)?.camp) {
    const profile = profileFor(castle.id);
    const from = member.loc;
    if (!profile || !from || ![from.locX, from.locY, from.locZ].every(Number.isFinite)) return null;
    const onFoot = { fee: 0, scroll: false };
    if (distance(from, camp) <= 38) return onFoot;
    const Geo = invoke('GameServer/Geodata/GeodataEngine');
    const closest = Town.getClosestTown(from.locX, from.locY, from.locZ);
    const start = distance(from, closest) < 2200 ? townKey(closest) : null;
    const roads = roadsFor(profile);
    if (!(Number(member.stats?.karma) > 0)) {
        if (landingRoad(roads, from) || resumeRoad(roads.values(), from)) return onFoot;
        const viaFloran = !roads.has('floran_village') && (start === 'floran_village' || resumeRoad([floranToDion], from));
        const canUse = (point, id) => !Siege.siegeTeleportBlocked(point, id, castle);
        const landing = !start && !viaFloran && escapeLanding(from, camp);
        const departure = viaFloran ? towns.dion_town : closest;
        const walk = (viaFloran || distance(from, departure) <= townApproachRange)
            && townRoute(profile, townKey(departure), departure, camp, canUse, 120, Infinity, true);
        if (walk && (start || viaFloran || approachTown(profile, from, departure))) return { fee: walk.fee, scroll: false };
        const spotTransit = spotTown(from, member.spotId);
        const spotRoute = spotTransit && townRoute(profile, townKey(spotTransit), spotTransit, camp, canUse, 120, Infinity, true);
        if (spotRoute) return { fee: spotRoute.fee, scroll: false };
        const route = landing && townRoute(profile, townKey(landing), landing, camp, canUse, 120, Infinity, true);
        if (route) return { fee: route.fee, scroll: Boolean(landing) };
    }
    const coords = [from.locX, from.locY, from.locZ, camp.locX, camp.locY, camp.locZ];
    if (Geo.canWalkStraight(...coords)) return onFoot;
    const path = Geo.findPath(...coords, profile.pathMaxNodes || 18000);
    if (path?.length && distance(path.at(-1), camp) <= 24) return onFoot;
    return null;
}

function inRallyArea(castle, camp, loc) {
    return distance(loc, camp) <= rallyRadius && contains(loc, castle.battlefield) && !contains(loc, castle.castleGrounds);
}

function campPlacement(castle, camp) {
    const placement = invoke('GameServer/Bot/Population/ActivationPlacement');
    return placement.recoverSiegeLocation(camp, {
        accept: loc => inRallyArea(castle, camp, loc),
        radii: rallyRings,
        directions: 32,
        bodyGap: 48
    });
}

function gather(siege, session, bot, camp, at) {
    const rally = session.siegeRally;
    if (!rally || rally.arrived) return false;
    const here = position(bot);
    if (inRallyArea(siege.definition, camp, here)) {
        rally.arrived = true;
        return false;
    }
    rally.startedAt ??= at;
    if (!rally.lastPosition || distance(here, rally.lastPosition) >= 64) {
        rally.lastPosition = here;
        rally.lastMovedAt = at;
    }
    const late = at - rally.startedAt >= rallyTravelLimitMs;
    if ((!late && at - rally.lastMovedAt < rallyStallMs) || at < (rally.retryAt || 0)
        || session.pendingActorTeleport || bot.state.fetchCombats()) return false;
    const travel = invoke('GameServer/Bot/AI/BotTownTravel');
    if (travel.inCombat(session, bot) || !invoke('GameServer/Effects/EffectRestrictions').canMove(bot)) return false;
    rally.retryAt = at + 10000;
    const landing = campPlacement(siege.definition, camp);
    if (!landing) return false;
    session.siegeMarch = null;
    session.siegeTravel = null;
    delete session.siegeDestination;
    travel.clearCombatTrip(session);
    if (!invoke(path.actor).teleportTo(session, bot, landing.loc, { immediate: true })) return false;
    rally.arrived = true;
    session.lastDecision = { action: 'siege_rally_teleport', at };
    return true;
}

function returnToCamp(session, bot, camp, ai, profile) {
    const from = position(bot);
    const World = invoke('GameServer/World/World');
    const now = Date.now();
    if (bot.state.fetchCombats() || bot.fetchKarma?.() > 0) return false;
    if (session.siegeMarch) {
        const transit = session.siegeMarch.transit || session.siegeMarch.road === floranToDion;
        if (march(session, bot, from)) return true;
        if (!transit) return false;
        session.siegeTravel = null;
    }
    const roads = roadsFor(profile);
    if (session.siegeTravel?.walk && distance(from, session.siegeTravel.walk) < 2200) session.siegeTravel = null;
    if (!session.siegeTravel || now >= session.siegeTravel.until || session.siegeTravel.hop
        && Siege.townTeleportBlocked(bot, session.siegeTravel.hop.point, session.siegeTravel.hop.npcId)) {
        const closest = Town.getClosestTown(from.locX, from.locY, from.locZ);
        const start = closest && distance(from, closest) < 2200 ? townKey(closest) : null;
        const canUse = (point, id) => !Siege.townTeleportBlocked(bot, point, id);
        const speed = Math.max(80, bot.fetchCollectiveRunSpd?.() || 120);
        const adena = payment.actorAdena(bot);
        const hop = start && nextHop(profile, start, from, camp, canUse, speed, adena);
        const gate = hop && require('../World/NpcObjectIndex').nearTemplate(World, hop.npcId, from.locX, from.locY, 3000);
        session.siegeTravel = { hop, gate, until: now + 20000 };
        if (!gate) {
            // Floran has no gatekeeper. Continue planning from Dion after
            // walking there unless the besieged castle already has a Floran road.
            const road = landingRoad(roads, from) || roads.get(start) || (start === 'floran_village' ? floranToDion : null);
            if (road) return march(session, bot, from, road);
            session.siegeMarch = resumeRoad(roads.values(), from)
                || (roads.has('floran_village') ? null : resumeRoad([floranToDion], from));
            if (session.siegeMarch) return march(session, bot, from);
            // A reachable gatekeeper can be useful even when the town itself
            // is farther from the castle than the fighter's current position.
            if (!start && closest && distance(from, closest) <= townApproachRange
                && townRoute(profile, townKey(closest), closest, camp, canUse, speed, adena)) {
                const townRoad = approachTown(profile, from, closest);
                if (townRoad) return march(session, bot, from, townRoad, true);
            }
        }
        const spotId = session.spotRelocation?.spotId ?? session.currentSpot?.id;
        const walk = !start && spotTown(from, spotId);
        if (walk && townRoute(profile, townKey(walk), walk, camp, canUse, speed, adena)) {
            session.siegeTravel.walk = walk;
        }
        const landing = !session.siegeTravel.walk && !start && payment.hasActorScroll(bot) && escapeLanding(from, camp);
        if (landing && townRoute(profile, townKey(landing), landing, camp, canUse, speed, adena)) {
            const result = invoke('GameServer/Bot/AI/BotTownTravel').request(session, bot, ai, 'castle_siege', {
                forceScrollOfEscape: true, announce: false,
                destinationTown: { name: landing.name, x: landing.locX, y: landing.locY, z: landing.locZ },
                canDepart: () => Boolean(session.botSiegeParty) && Siege.admitsBot(bot),
                onPhysicalArrival: () => { session.siegeTravel = null; }
            });
            if (result === 'escape') return true;
        }
    }
    const { hop, gate, walk } = session.siegeTravel;
    if (walk) {
        // MoveTo uses the hunting spot's geodata-checked town way for each
        // segment, including the path around terrain that blocks the direct leg.
        if (!session.pendingPathRequest && !bot.state.fetchTowards() && now >= (session.siegeTravel.retryAt || 0)) {
            session.siegeTravel.retryAt = now + 1200;
            walkSegment(session, bot, from, walk, { arrivalRadius: 100 });
        }
        return true;
    }
    if (!gate || !hop || Siege.townTeleportBlocked(bot, hop.point, hop.npcId)) return false;
    if (distance(from, position(gate)) > 150) {
        walkSegment(session, bot, from, position(gate), { arrivalRadius: 70 });
        return true;
    }
    if (!payment.payActor(session, bot, { fee: hop.point.price })) return false;
    session.siegeTravel = null;
    const road = landingRoad(roads, hop.point);
    if (road) session.siegeMarch = { road, index: 0, retryAt: 0 };
    invoke(path.actor).teleportTo(session, bot, hop.point);
    return true;
}

module.exports = { nextHop, transportNeeds, returnToCamp, campPlacement, gather, rallyTravelLimitMs };
