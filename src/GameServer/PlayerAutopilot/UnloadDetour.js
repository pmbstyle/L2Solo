const TownWays = require('../Bot/Travel/TownWays');
const Navigation = require('../Bot/AI/CompanionNavigationRecovery');
const Geo = require('../Geodata/GeodataEngine');
const Counter = require('../Bot/AI/TownNpcApproach');

const MAX_JOIN_ATTEMPTS = 16;
const STEP = 3600;
const BEARINGS = [0, 0.45, -0.45, 0.9, -0.9];
const STALL_MS = 30000;

function start(trip, from, counter) {
    const points = TownWays.serviceRoute(trip.town, from, counter);
    if (!points?.length) return null;
    return { points, index: 0, bearing: -1, lastPosition: from, movedAt: Date.now() };
}

function shortStep(from, entry, offset) {
    const dx = entry.locX - from.locX, dy = entry.locY - from.locY;
    const distance = Math.min(STEP, Math.hypot(dx, dy) * 0.6);
    if (distance < 100) return null;
    const angle = Math.atan2(dy, dx) + offset;
    const locX = Math.round(from.locX + distance * Math.cos(angle));
    const locY = Math.round(from.locY + distance * Math.sin(angle));
    return { locX, locY, locZ: Geo.getHeight(locX, locY, from.locZ) };
}

function reached(from, point, radius) {
    return Math.hypot(from.locX - point.locX, from.locY - point.locY) <= radius
        && Math.abs(from.locZ - point.locZ) <= 64;
}

// MoveTo validates each leg on the pathfinding worker and owns the actual walk.
// A short step only earns a fresh attempt at the entry once the actor gets there.
function tick(run, counter) {
    const { trip, session } = run, actor = session.actor, detour = trip.detour;
    const from = Counter.pointOf(actor), now = Date.now();
    if (Counter.canInteract(from, counter)) return 'arrived';
    if (!reached(from, detour.lastPosition, 20)) {
        detour.lastPosition = from;
        detour.movedAt = now;
    }
    if (now - detour.movedAt >= STALL_MS) return 'unreachable';
    if (session.pendingPathRequest || session.moveTimer || actor.state.inMotion() || actor.isBlocked()) return 'travelling';

    if (detour.target) {
        const short = detour.bearing >= 0;
        if (reached(from, detour.target, short ? 72 : 24)) {
            if (!short) detour.index++;
            detour.bearing = -1;
        } else if (detour.index === 0) {
            if (++detour.bearing >= BEARINGS.length) return 'unreachable';
        } else return 'unreachable';
        detour.target = null;
    }
    while (detour.index < detour.points.length && reached(from, detour.points[detour.index], 24)) {
        detour.index++;
        detour.bearing = -1;
    }
    // From the end of the spur, let the usual counter approach handle the last few steps.
    if (detour.index === detour.points.length) return 'at counter';
    const joining = detour.index === 0;
    if (joining && trip.joinAttempts >= MAX_JOIN_ATTEMPTS) return 'unreachable';
    const entry = detour.points[detour.index];
    const short = detour.bearing >= 0;
    detour.target = short ? shortStep(from, entry, BEARINGS[detour.bearing]) : entry;
    if (!detour.target) return 'unreachable';
    if (joining) trip.joinAttempts = (trip.joinAttempts || 0) + 1;
    actor.moveTo({ from, to: { ...detour.target }, autopilotWaypoint: true, forceRepath: true,
        arrivalRadius: short ? 64 : 0, pathMaxNodes: joining && !short
            ? Navigation.RECOVERY_ERRAND_PATH_MAX_NODES : Navigation.INITIAL_ERRAND_PATH_MAX_NODES });
    return 'travelling';
}

module.exports = { start, tick };
