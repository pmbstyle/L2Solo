'use strict';

const Barriers = require('./Barriers');
const { CASTLES, contains, distance, position } = require('./Rules');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const { recoverSiegeLocation } = invoke('GameServer/Bot/Population/ActivationPlacement');

const recovery = new WeakMap();
const gateChecks = new WeakMap();
const retryMs = 4000;
const failureWindowMs = 8000;
const localRadius = 128;
const xyz = ({ locX, locY, locZ }) => [locX, locY, locZ];
const line = (from, to) => Geo.canWalkStraight(...xyz(from), ...xyz(to));

function grounded(point) {
    const cell = Geo.getCellData(...xyz(point));
    return cell.nswe !== 0 && Math.abs(cell.z - point.locZ) <= 64;
}

// A narrow lower layer under a gate ramp can have valid NSWE edges but no
// exit to the surface. A budget-limited or failed long route is not proof.
function recoverGateFloor(session, bot, at) {
    const failure = session.lastPathfinding;
    if (failure?.routeUsable !== false || !failure.requestedTo || at - failure.at > failureWindowMs
        || bot.isDead() || session.pendingActorTeleport || bot.state.fetchCasts() || bot.state.fetchHits()
        || session.pendingPathRequest || bot.state.fetchTowards() || !Restrictions.canMove(bot)) return false;
    const checked = gateChecks.get(session);
    if (checked?.failure === failure || at < (checked?.retryAt || 0)) return false;
    gateChecks.set(session, { failure, retryAt: at + retryMs });
    const here = position(bot);
    const castle = CASTLES.find(c => contains(here, c.battlefield));
    const gate = castle?.doors.find(door => ['inner', 'outer'].includes(door.group) && distance(here, door.position) < 192);
    if (!gate) return false;
    const upper = Geo.getCellData(here.locX, here.locY, gate.position.locZ);
    const rise = upper.z - here.locZ;
    if (!upper.nswe || rise < 24 || rise > 64) return false;
    const surface = { ...here, locZ: upper.z };
    const profile = require('./BotSiegeProfiles').profileFor(castle.id);
    const routes = [...profile.approaches, ...profile.steps.filter(step => step.gate).map(step => step.gate)];
    if (!routes.some(route => [route.outside, route.inside].some(point =>
        point && distance(surface, point) <= 350 && line(surface, point)))) return false;
    const searchStats = {};
    // Gludio's lower inner-gate layer spans more than 1024 search nodes.
    // Only a completely exhausted search proves that this layer has no exit.
    Geo.findPath(...xyz(here), ...xyz(surface), 2048, { searchStats, debug: false });
    if (!searchStats.exhausted) return false;
    delete session.lastPathfinding;
    delete session.siegeDestination;
    delete session.siegeFocusId;
    Tactics.stop(session, bot);
    return invoke(path.actor).teleportTo(session, bot, surface,
        { immediate: true, followCompanions: false, siegeReason: 'isolated gate floor' });
}

function allowsStep(from, to) {
    return grounded(to) && line(from, to);
}

// Explore neighbouring posts from the commander's floor. A dais or a corner
// may have only one exit even when there is room for several parties nearby.
function* nearbyFieldPosts(center, field, step) {
    const posts = [center];
    const seen = new Set([`${center.locX},${center.locY}`]);
    for (const from of posts) {
        for (const [dx, dy] of [[step, 0], [-step, 0], [0, step], [0, -step]]) {
            const locX = from.locX + dx, locY = from.locY + dy;
            const key = `${locX},${locY}`;
            if (seen.has(key) || Math.hypot(locX - center.locX, locY - center.locY) > 448) continue;
            const point = { locX, locY, locZ: Geo.getHeight(locX, locY, from.locZ) };
            if (Math.abs(point.locZ - from.locZ) > 64 || Math.abs(point.locZ - center.locZ) > 192
                || !contains(point, field) || !allowsStep(from, point) || !line(point, from)) continue;
            seen.add(key);
            posts.push(point);
            if (step >= 48 || (locX - center.locX) % 48 === 0 && (locY - center.locY) % 48 === 0) yield point;
        }
    }
}

function fieldPost(formation, session, center, preferred, siege) {
    const field = siege.definition.battlefield;
    const doors = Barriers.closedMask(siege.definition.id);
    if (!formation.center || distance(center, formation.center) > 24 || formation.doors !== doors) {
        Object.assign(formation, { center, doors, posts: new Map(), nearby: null, fine: null });
    }
    const wanted = preferred || center;
    const last = formation.posts.get(session);
    if (last && (last.point || Date.now() < last.retryAt) && distance(last.wanted, wanted) <= 16) return last.point;
    formation.posts.delete(session);
    const occupied = [center, ...Array.from(formation.posts.values(), entry => entry.point).filter(Boolean)];
    const vacant = point => occupied.every(other => distance(point, other) >= 48);
    let point;
    if (preferred) {
        const floor = { ...preferred, locZ: Geo.getHeight(preferred.locX, preferred.locY, preferred.locZ) };
        if (Math.abs(floor.locZ - center.locZ) <= 64 && contains(floor, field) && vacant(floor)
            && allowsStep(center, floor) && line(floor, center)) point = floor;
    }
    if (!point) {
        formation.nearby ??= [...nearbyFieldPosts(formation.center, field, 56)];
        let best = Infinity;
        for (const candidate of formation.nearby) {
            const score = distance(candidate, wanted);
            if (score < best && vacant(candidate)) {
                best = score;
                point = candidate;
            }
        }
        // A one-cell stair entrance can fall between coarse samples. Walk the
        // native grid only as far as the next free post, shared by the clan.
        if (!point) {
            formation.fine ??= nearbyFieldPosts(formation.center, field, 16);
            let next;
            while (!(next = formation.fine.next()).done) {
                formation.nearby.push(next.value);
                if (vacant(next.value)) { point = next.value; break; }
            }
        }
    }
    formation.posts.set(session, { wanted, point, retryAt: point ? 0 : Date.now() + retryMs });
    return point;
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

module.exports = { allowsStep, grounded, fieldPost, spreadPoint, gateLane, recover, recoverGateFloor, reset: session => recovery.delete(session) };
