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

function besideLeader(siege, bot, members, from, pathMaxNodes) {
    const leader = members[0]?.actor;
    if (!leader || leader === bot || leader.isDead() || !leader.fetchIsOnline()) return null;
    const lead = position(leader);
    if (!contains(lead, siege.definition.battlefield) || !grounded(lead) || distance(from, lead) <= localRadius) return null;
    const to = recoverSiegeLocation(lead, { accept: point => localCandidate(siege, lead, point) })?.loc || lead;
    const route = line(from, to) ? [from, to] : Geo.findPath(...xyz(from), ...xyz(to), pathMaxNodes);
    if (!(route?.length > 1) || distance(route.at(-1), to) > 16
        || !route.every(point => contains(point, siege.definition.battlefield))) return null;
    const { castleGrounds } = siege.definition;
    if (contains(to, castleGrounds) && !siege.canEnterInterior(bot)) {
        // Use the normal entry check on the actual leg through the breach.
        const steps = [from, ...route];
        const entry = steps.findIndex(point => contains(point, castleGrounds));
        const outside = steps[entry - 1];
        if (!outside || !siege.admitEntry(bot, outside, [...xyz(outside), ...xyz(steps[entry])])) return null;
    }
    return to;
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
    if (state.localMoveUntil > at && moving && walkable) return true;
    if (walkable && (moving || !failedRoute(state, session.lastPathfinding, here, at))) return false;
    if (state.retryAt > at) return false;
    state.retryAt = at + retryMs;

    const goal = session.lastPathfinding?.requestedTo;
    const local = recoverSiegeLocation(here, { accept: point => localCandidate(siege, here, point)
        && (!walkable || goal && distance(point, goal) <= 512 && line(point, goal)) })?.loc;
    const anchor = state.lastGround;
    const canUseAnchor = anchor && distance(anchor, here) <= 2 * localRadius && localCandidate(siege, here, anchor);
    const to = local || (canUseAnchor && besideLeader(siege, bot, members, anchor, pathMaxNodes));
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
    if (local && walkable) {
        state.localMoveUntil = at + 2000;
        bot.moveTo({ from: here, to, exactRouteLeg: true, pathMaxNodes });
    } else {
        invoke(path.actor).teleportTo(session, bot, { ...to, head: here.head }, { immediate: true });
    }
    return true;
}

module.exports = { allowsStep, grounded, recover, reset: session => recovery.delete(session) };
