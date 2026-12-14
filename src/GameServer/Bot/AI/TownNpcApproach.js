const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botNpcApproachNormalizedHeading', 'botNpcApproachProjectedPoint', 'botNpcApproachTargetKey',
    'botNpcApproachPointCacheKey', 'botNpcApproachCounterCandidates', 'botNpcApproachFrontCandidates',
    'botNpcApproachReachableCells', 'botNpcApproachLosSamples', 'botNpcApproachOpenCandidates',
    'botNpcApproachOpenStart', 'botNpcApproachFreePointIndex', 'botNpcApproachYieldsPoint',
    'botNpcApproachStandingFrontIndex', 'botNpcApproachWithinReach'
]);
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const InteractionGeometry = invoke('GameServer/Geodata/NpcInteractionGeometry');
const addon = loadNative();

const STAGING_DISTANCE = 240, INTERACTION_DISTANCE = 72;
const STAGING_ARRIVAL_RADIUS = 64, INTERACTION_ARRIVAL_RADIUS = 16;
const STAGING_READY_RADIUS = 80, INTERACTION_READY_RADIUS = 48;
const OPEN_INTERACTION_READY_RADIUS = 144, OPEN_ARRIVAL_CHECK_RADIUS = 32;
const MAX_INTERACTION_DISTANCE = 300, TALK_POINT_GAP_Z = 64, POINT_CACHE_LIMIT = 256;
const pointCache = new Map();

const optHead = (t) => (t?.head === null || t?.head === undefined ? undefined : Number(t.head));
const dist2d = (a, b) => Math.hypot(Number(a?.locX || 0) - Number(b?.locX || 0), Number(a?.locY || 0) - Number(b?.locY || 0));
const withinReach = (a, b, maxDist, maxZ) => dist2d(a, b) <= maxDist && (maxZ === undefined || Math.abs(Number(a?.locZ) - Number(b?.locZ)) <= maxZ);
const packLoc = (p) => ({ locX: Number(p?.locX), locY: Number(p?.locY), locZ: Number(p?.locZ) });
const packLoc0 = (p) => ({ locX: Number(p?.locX || 0), locY: Number(p?.locY || 0), locZ: Number(p?.locZ || 0) });
const packBodies = (bodies) => (bodies || []).map(b => ({ ...packLoc0(b), actorId: Number(b?.actorId) }));
const pointOf = (actor) => ({ locX: Number(actor?.fetchLocX?.() ?? actor?.locX ?? 0), locY: Number(actor?.fetchLocY?.() ?? actor?.locY ?? 0), locZ: Number(actor?.fetchLocZ?.() ?? actor?.locZ ?? 0) });
const npcTarget = (npc) => ({ ...pointOf(npc), npcSelfId: Number(npc?.fetchSelfId?.() || 0), head: npc?.fetchHead?.() });
const normalizedHeading = (target) => addon.botNpcApproachNormalizedHeading(optHead(target)) ?? null;
const projectedPoint = (target, distance, angleOffset = 0) => addon.botNpcApproachProjectedPoint(packLoc(target), optHead(target), Number(distance), Number(angleOffset)) ?? null;
const rotateSlots = (slots, idx) => [...slots.slice(idx), ...slots.slice(0, idx)];
const clearNavState = (session) => { if (session) { session.townRoutePlan = null; delete session.companionNavigationRecovery; } };
const approachResult = (ready, phase, dest, target, arrivalRadius, points) => ({
    ready, phase, arrivalRadius, points,
    destination: { ...dest, actorId: null, npcSelfId: Number(target.npcSelfId || 0), name: target.name, town: target.town }
});

function onNpcFloor(point, target) {
    const z = GeodataEngine.getHeight(point.locX, point.locY, Number(target.locZ));
    return Math.abs(z - Number(target.locZ)) > TALK_POINT_GAP_Z ? null : { ...point, locZ: z };
}

function hasLineOfSight(from, to) {
    return !!from && !!to && GeodataEngine.canWalkStraight(Number(from.locX), Number(from.locY), Number(from.locZ), Number(to.locX), Number(to.locY), Number(to.locZ));
}

function hasInteractionLineOfSight(from, to) {
    if (hasLineOfSight(from, to)) return true;
    if (!from || !to) return false;
    const samples = loadNative().botNpcApproachLosSamples(packLoc(from), packLoc(to));
    if (!samples || !GeodataEngine.hasGeo(from.locX, from.locY) || !GeodataEngine.hasGeo(to.locX, to.locY)) return false;
    for (const s of samples) {
        if (GeodataEngine.checkVirtualObstacles(s.x, s.y, s.region)) return false;
        const floor = GeodataEngine.getCellData(s.x, s.y, s.z).z;
        if (floor >= s.z + 48 || floor < s.z - TALK_POINT_GAP_Z) return false;
    }
    return InteractionGeometry.canSee(from, to);
}

function reachableCounterSlot(staging, interaction) {
    for (const point of loadNative().botNpcApproachReachableCells(packLoc(interaction))) {
        point.locZ = GeodataEngine.getHeight(point.locX, point.locY, point.locZ);
        if (Math.abs(point.locZ - interaction.locZ) <= TALK_POINT_GAP_Z && hasLineOfSight(staging, point)) return true;
    }
    return false;
}

function frontFor(target, staging, interaction) {
    const front = [interaction];
    for (const raw of addon.botNpcApproachFrontCandidates(packLoc(target), packLoc(interaction))) {
        const point = onNpcFloor(raw, target);
        if (point && withinReach(point, target, MAX_INTERACTION_DISTANCE)
            && hasInteractionLineOfSight(point, target) && hasLineOfSight(interaction, point)
            && reachableCounterSlot(staging, point)) front.push(Object.freeze(point));
    }
    return Object.freeze(front);
}

function cachePoints(key, points) {
    if (pointCache.size >= POINT_CACHE_LIMIT) pointCache.delete(pointCache.keys().next().value);
    pointCache.set(key, points);
    return points;
}

function pointsFor(target) {
    if (!target?.npcSelfId || normalizedHeading(target) === null) return null;
    const native = loadNative();
    const key = native.botNpcApproachPointCacheKey(
        Number(GeodataEngine.navigationRevision || 0), Number(target?.npcSelfId || 0),
        Number(target?.locX || 0), Number(target?.locY || 0), Number(target?.locZ || 0), optHead(target)
    );
    const cached = pointCache.get(key);
    if (cached) return cached;
    const candidates = native.botNpcApproachCounterCandidates(packLoc(target), optHead(target));
    let visibleFallback = null;
    for (const pair of candidates.pairs) {
        const interaction = onNpcFloor(pair.interaction, target);
        if (!interaction || !hasInteractionLineOfSight(interaction, target)) continue;
        const staging = pair.staging;
        visibleFallback ||= { staging: Object.freeze({ ...staging }), interaction: Object.freeze({ ...interaction }), front: Object.freeze([Object.freeze({ ...interaction })]) };
        const stagingZ = GeodataEngine.getHeight(staging.locX, staging.locY, staging.locZ);
        if (Math.abs(stagingZ - staging.locZ) > TALK_POINT_GAP_Z) continue;
        staging.locZ = stagingZ;
        if (!reachableCounterSlot(staging, interaction)) continue;
        return cachePoints(key, Object.freeze({ staging: Object.freeze(staging), interaction: Object.freeze(interaction), front: frontFor(target, staging, interaction) }));
    }
    if (visibleFallback) {
        utils.infoWarn('TownNpcApproach', 'npc %d at %d,%d: no reachable counter slot, visible fallback', Number(target.npcSelfId), Math.round(Number(target.locX)), Math.round(Number(target.locY)));
        return cachePoints(key, Object.freeze(visibleFallback));
    }
    const raw = Object.freeze(candidates.fallbackInteraction);
    return cachePoints(key, Object.freeze({ staging: Object.freeze(candidates.fallbackStaging), interaction: raw, front: Object.freeze([raw]) }));
}

function canInteract(from, target, points = null) {
    if (!from || !target || !withinReach(from, target, MAX_INTERACTION_DISTANCE, TALK_POINT_GAP_Z)) return false;
    if (hasInteractionLineOfSight(from, target)) return true;
    const places = points ? [points.interaction] : (pointsFor(target)?.front || []);
    return places.some(place => !!place && withinReach(from, place, INTERACTION_ARRIVAL_RADIUS) && hasInteractionLineOfSight(place, target));
}

function freePoint(points, startIndex, occupied = []) {
    if (!points?.length) return null;
    const idx = loadNative().botNpcApproachFreePointIndex(points.map(packLoc0), Number(startIndex) || 0, (occupied || []).map(packLoc0));
    return idx == null ? null : points[idx];
}

const talkPointFor = (target, actorId, occupied = []) => freePoint(pointsFor(target)?.front, actorId, occupied);
const targetKey = (kind, target) => loadNative().botNpcApproachTargetKey(
    String(kind || 'town_npc'), Number(target?.actorId || 0), Number(target?.npcSelfId || 0),
    Number(target?.locX || 0), Number(target?.locY || 0), Number(target?.locZ || 0), optHead(target)
);

function pickOpenPoint(candidates, target) {
    for (const candidate of candidates.preferred) {
        const interaction = onNpcFloor(candidate, target);
        if (interaction && hasLineOfSight(interaction, target)) return interaction;
    }
    return candidates.fallback;
}

const openPointFor = (target, bot) => pickOpenPoint(loadNative().botNpcApproachOpenCandidates(packLoc(target), optHead(target), pointOf(bot), Number(bot?.fetchId?.() ?? bot?.actorId ?? 0)), target);

function reset(session) {
    if (!session) return;
    delete session.townNpcApproach;
    session.townRoutePlan = null;
}

function skipStaging(session) {
    if (session?.townNpcApproach?.phase !== 'staging') return false;
    session.townNpcApproach.phase = 'interaction';
    clearNavState(session);
    session.lastPathfinding = null;
    return true;
}

function plan(session, bot, target, kind = 'town_npc', options = {}) {
    const points = pointsFor(target);
    if (!points) return null;
    const botPoint = pointOf(bot), actorId = Number(bot?.fetchId?.() || 0), key = targetKey(kind, target);
    let state = session?.townNpcApproach;
    if (state?.key !== key) {
        const standIdx = addon.botNpcApproachStandingFrontIndex(botPoint, packLoc(target), points.front);
        const standing = standIdx == null ? null : points.front[standIdx];
        state = { key, phase: standing ? 'interaction' : 'staging', ...(standing && { talkPoint: standing }) };
        if (session) { session.townNpcApproach = state; clearNavState(session); }
    }
    if (state.phase === 'staging' && withinReach(botPoint, points.staging, STAGING_READY_RADIUS)) {
        state.phase = 'interaction';
        clearNavState(session);
    }
    if (state.phase === 'interaction' && !state.talkPoint) {
        state.talkPoint = talkPointFor(target, actorId, options.bodiesNear?.(target) || []) || points.interaction;
    }
    if (state.phase === 'interaction' && state.talkPoint && state.checkedPoint !== state.talkPoint
        && withinReach(botPoint, state.talkPoint, INTERACTION_READY_RADIUS)) {
        state.checkedPoint = state.talkPoint;
        const bodies = options.bodiesNear?.(target) || [];
        if (addon.botNpcApproachYieldsPoint(packBodies(bodies), state.talkPoint, actorId)) state.talkPoint = talkPointFor(target, actorId, bodies) || state.talkPoint;
    }
    const own = state.talkPoint || points.interaction;
    const ready = state.phase === 'interaction' && withinReach(botPoint, own, INTERACTION_READY_RADIUS, TALK_POINT_GAP_Z) && canInteract(botPoint, target, { interaction: own });
    return approachResult(ready, state.phase, state.phase === 'staging' ? points.staging : own, target, state.phase === 'staging' ? STAGING_ARRIVAL_RADIUS : INTERACTION_ARRIVAL_RADIUS, { staging: points.staging, interaction: own });
}

function planOpen(session, bot, target, kind = 'town_npc', options = {}) {
    if (!target || !Number.isFinite(Number(target.locX)) || !Number.isFinite(Number(target.locY))) return null;
    const botPoint = pointOf(bot), actorId = Number(bot?.fetchId?.() ?? bot?.actorId ?? 0);
    const key = `${targetKey(kind, target)}:open:${actorId}`;
    let state = session?.townNpcApproach;
    if (state?.key !== key) {
        const candidates = addon.botNpcApproachOpenCandidates(packLoc(target), optHead(target), botPoint, actorId);
        const preferred = pickOpenPoint(candidates, target);
        const ring = candidates.ringSlots.map(s => onNpcFloor(s, target)).filter(p => p && hasLineOfSight(p, target));
        const slots = ring.length ? ring : [preferred];
        const destination = freePoint(rotateSlots(slots, addon.botNpcApproachOpenStart(slots, preferred)), 0, options.bodiesNear?.(target) || []);
        state = { key, phase: 'interaction', slots, destination, readyOnEntry: withinReach(botPoint, target, OPEN_INTERACTION_READY_RADIUS, TALK_POINT_GAP_Z) && hasLineOfSight(botPoint, target) };
        if (session) { session.townNpcApproach = state; clearNavState(session); }
    }
    if (state.slots && !state.checked && withinReach(botPoint, state.destination, OPEN_ARRIVAL_CHECK_RADIUS)) {
        state.checked = true;
        const bodies = options.bodiesNear?.(target) || [];
        if (addon.botNpcApproachYieldsPoint(packBodies(bodies), state.destination, actorId)) {
            const next = freePoint(rotateSlots(state.slots, state.slots.indexOf(state.destination)), 0, bodies);
            if (next !== state.destination) { state.destination = next; state.checked = false; }
        }
    }
    const ready = withinReach(botPoint, target, OPEN_INTERACTION_READY_RADIUS, TALK_POINT_GAP_Z) && (state.readyOnEntry || withinReach(botPoint, state.destination, OPEN_ARRIVAL_CHECK_RADIUS)) && hasLineOfSight(botPoint, target);
    return approachResult(ready, 'interaction', state.destination, target, INTERACTION_ARRIVAL_RADIUS, { interaction: state.destination });
}

module.exports = {
    INTERACTION_ARRIVAL_RADIUS, INTERACTION_DISTANCE, INTERACTION_READY_RADIUS, MAX_INTERACTION_DISTANCE,
    OPEN_INTERACTION_READY_RADIUS, STAGING_ARRIVAL_RADIUS, STAGING_DISTANCE, STAGING_READY_RADIUS,
    normalizedHeading, hasLineOfSight, hasInteractionLineOfSight, canInteract, freePoint,
    npcTarget, pointOf, plan, planOpen, openPointFor, pointsFor, projectedPoint,
    reset, skipStaging, talkPointFor, targetKey
};
