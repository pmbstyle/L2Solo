'use strict';

const Barriers = require('./Barriers');
const { contains, distance, position } = require('./Rules');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const { recoverSiegeLocation } = invoke('GameServer/Bot/Population/ActivationPlacement');

const recovery = new WeakMap();
const retryMs = 4000;
const failureWindowMs = 8000;
const localRadius = 128;
const xyz = ({ locX, locY, locZ }) => [locX, locY, locZ];
const line = (from, to) => Geo.canWalkStraight(...xyz(from), ...xyz(to));

function grounded(point) {
    const cell = Geo.getCellData(...xyz(point));
    return cell.nswe !== 0 && Math.abs(cell.z - point.locZ) <= 64;
}

function allowsStep(from, to) {
    return grounded(to) && line(from, to);
}

function spreadPoint(session, bot, anchor, heading, accept = () => true) {
    const index = session.botSiegeParty?.indexOf(bot.fetchId()) ?? -1;
    if (index <= 0) return anchor;
    // Stable lanes within a party. Narrow passages shrink a lane or fall
    // back to the shared waypoint when a side step would leave its floor.
    const lane = Math.ceil(index / 2);
    const side = (index % 2 ? -1 : 1) * lane;
    for (const width of [36, 18]) {
        const to = invoke('GameServer/Bot/AI/PartyCompanionService').formationPosition(anchor, { locX: 0, locY: side * width }, heading);
        const floor = Geo.straightMoveEnd(anchor.locX, anchor.locY, anchor.locZ, to.locX, to.locY, to.locZ);
        if (floor.reached && Math.abs(floor.locZ - anchor.locZ) <= 32 && grounded(floor) && accept(floor)) {
            return { ...to, locZ: floor.locZ };
        }
    }
    return anchor;
}

function gateLane(session, bot, route, heading) {
    const inside = spreadPoint(session, bot, route.inside, heading);
    const outside = spreadPoint(session, bot, route.outside, heading, point => allowsStep(point, inside));
    // A shifted outside point already passed the crossing check. The shared
    // outside waypoint is the fallback and may not connect to a shifted exit.
    if (outside === route.outside && inside !== route.inside && !allowsStep(outside, inside)) return route;
    return { inside, outside };
}

function localCandidate(siege, from, to) {
    const { battlefield, castleGrounds } = siege.definition;
    return contains(to, battlefield) && contains(from, castleGrounds) === contains(to, castleGrounds)
        && !Barriers.blocks(...xyz(from), ...xyz(to));
}

function failedRoute(state, route, here, at) {
    const previous = state.lastFailure;
    if (route?.routeUsable === true || previous && (at - previous.at > failureWindowMs
        || distance(state.failedAt, here) > 24
        || route?.requestedTo && distance(previous.requestedTo, route.requestedTo) > localRadius)) {
        state.failures = 0;
        state.failedAt = null;
        state.lastFailure = null;
    }
    if (route?.routeUsable !== false || !route.requestedTo || !Number.isFinite(route.at)
        || at - route.at > failureWindowMs) return false;
    if (route !== state.lastFailure) {
        state.lastFailure = route;
        state.failedAt = here;
        state.failures++;
    }
    return state.failures >= 3;
}

function besideLeader(siege, bot, members, from) {
    const leader = members[0]?.actor;
    if (!leader || leader === bot || leader.isDead() || !leader.fetchIsOnline()) return null;
    const lead = position(leader);
    if (!contains(lead, siege.definition.battlefield) || !grounded(lead) || distance(from, lead) <= localRadius) return null;
    if (contains(lead, siege.definition.castleGrounds) && !siege.canEnterInterior(bot) && !siege.outerBreached()) return null;
    return recoverSiegeLocation(lead, { accept: point => localCandidate(siege, lead, point) })?.loc || lead;
}

function recover(siege, session, bot, members, pathMaxNodes, at) {
    const here = position(bot);
    if (!contains(here, siege.definition.battlefield)) return false;
    let state = recovery.get(session);
    if (state?.siege !== siege || state.actor !== bot) {
        state = { siege, actor: bot, failures: 0 };
        recovery.set(session, state);
    }
    const walkable = grounded(here);
    if (walkable) state.lastGround = here;
    if (session.pendingActorTeleport || bot.state.fetchCasts() || !Restrictions.canMove(bot)) return false;
    const moving = Boolean(session.pendingPathRequest || bot.state.fetchTowards());
    if (state.walking && moving && walkable && !bot.state.fetchCombats()) return true;
    state.walking = false;
    if (walkable && (moving || !failedRoute(state, session.lastPathfinding, here, at))) return false;
    if (state.retryAt > at) return false;
    state.retryAt = at + retryMs;

    const goal = session.lastPathfinding?.requestedTo;
    const local = recoverSiegeLocation(here, { accept: point => localCandidate(siege, here, point)
        && (!walkable || goal && distance(point, goal) <= 512 && line(point, goal)) })?.loc;
    const anchor = state.lastGround;
    const canUseAnchor = anchor && distance(anchor, here) <= 2 * localRadius && localCandidate(siege, here, anchor);
    const to = local || (walkable ? besideLeader(siege, bot, members, here) : canUseAnchor && anchor);
    if (!to) return false;

    state.failures = 0;
    state.failedAt = null;
    state.lastFailure = null;
    delete session.siegeDestination;
    delete session.siegeMoveAgainAt;
    delete session.siegeFocusId;
    delete session.siegePvpFocus;
    delete session.siegeGuardClaim;
    delete session.lastPathfinding;
    Tactics.stop(session, bot);
    session.lastDecision = { action: 'siege_recovering_position', at };
    if (walkable) {
        state.walking = true;
        bot.moveTo({ from: here, to, exactRouteLeg: true, pathMaxNodes,
            routeGuard: route => route.every(point => contains(point, siege.definition.battlefield)) });
    } else {
        invoke(path.actor).teleportTo(session, bot, { ...to, head: here.head }, { immediate: true, siegeReason: 'invalid floor' });
    }
    return true;
}

module.exports = { allowsStep, grounded, spreadPoint, gateLane, recover, reset: session => recovery.delete(session) };
