const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRetreatPlanConstants', 'botRetreatPlanDistanceToSegment',
    'botRetreatPlanPrepare', 'botRetreatPlanEvalCandidate',
    'botRetreatPlanSortCandidates'
])();
const World = invoke('GameServer/World/World');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const NpcAggro = invoke('GameServer/Npc/NpcAggro');
const FailureLog = invoke('FailureLog');

const C = addon.botRetreatPlanConstants();
const actorId = (actor) => actor?.fetchId?.() ?? actor?.id ?? null;
const point = (actor) => ({
    locX: Number(actor?.fetchLocX?.() ?? actor?.locX ?? 0),
    locY: Number(actor?.fetchLocY?.() ?? actor?.locY ?? 0),
    locZ: Number(actor?.fetchLocZ?.() ?? actor?.locZ ?? 0)
});

function distanceToSegment(target, from, to) {
    return addon.botRetreatPlanDistanceToSegment(
        Number(target.locX), Number(target.locY), Number(from.locX), Number(from.locY), Number(to.locX), Number(to.locY)
    );
}

function isPotentialAggro(npc, threatId) {
    return actorId(npc) !== threatId && npc?.fetchHostile?.() === true
        && npc?.isDead?.() !== true && npc?.state?.fetchDead?.() !== true;
}

function directRouteUsable(geodata, from, to) {
    try { return geodata.canWalkStraight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ) === true; }
    catch (error) { FailureLog.note('ai.retreat_walk_check', error); return false; }
}

function groundHeight(geodata, to, fallbackZ) {
    try { return geodata.getHeight(to.locX, to.locY, fallbackZ); }
    catch (error) { FailureLog.note('ai.retreat_height', error); return fallbackZ; }
}

function routeCandidateOnce(options, geodata, from, requestedTo) {
    if (typeof options.previewRoute === 'function') {
        try {
            const diagnostics = options.previewRoute(from, requestedTo);
            if (diagnostics) {
                const routedTo = point(diagnostics.routedTo || requestedTo);
                return {
                    requestedTo, to: routedTo,
                    route: Array.isArray(diagnostics.route) ? diagnostics.route.map(point) : [routedTo],
                    routeUsable: diagnostics.routeUsable === true, lowLodWarp: diagnostics.lowLodWarp === true,
                    routeStrategy: diagnostics.strategy ? String(diagnostics.strategy) : undefined
                };
            }
        } catch (error) { FailureLog.note('ai.retreat_route_preview', error); }
    }
    return {
        requestedTo, to: requestedTo, route: [from, requestedTo],
        routeUsable: directRouteUsable(geodata, from, requestedTo), lowLodWarp: false, routeStrategy: 'direct_los_fallback'
    };
}

function routeCandidate(options, geodata, from, requestedTo) {
    const candidate = routeCandidateOnce(options, geodata, from, requestedTo);
    if (candidate.routeUsable || Math.abs(Number(requestedTo.locZ) - Number(from.locZ)) <= C.sameFloorZDelta) return candidate;
    const sameFloor = routeCandidateOnce(options, geodata, from, { ...requestedTo, locZ: from.locZ });
    if (!sameFloor.routeUsable) return candidate;
    return { ...sameFloor, routeStrategy: [sameFloor.routeStrategy, 'same_floor_fallback'].filter(Boolean).join('_') };
}

function plan(bot, threatActor, options = {}) {
    const world = options.world || World;
    const geodata = options.geodata || GeodataEngine;
    const from = point(bot), threat = point(threatActor), threatId = actorId(threatActor);
    const preferredPoint = options.preferredPoint ? point(options.preferredPoint) : undefined;
    const partyAnchor = options.partyAnchor ? point(options.partyAnchor) : undefined;
    const prep = addon.botRetreatPlanPrepare({
        from, threat, preferredPoint, partyAnchor,
        rawDistance: Number(options.distance || C.defaultRetreatDistance),
        rawPartyRadius: Number(options.partyRadius || 450),
        rawAggroRadius: Number(options.aggroRadius),
        maxAggroRadius: Number(NpcAggro.MAX_AGGRO_RADIUS)
    });
    const hazards = [
        ...(world.fetchNpcsInRadius?.(from.locX, from.locY, prep.searchRadius) || []).filter((npc) => isPotentialAggro(npc, threatId)),
        ...(options.threats || []).filter((actor) => actorId(actor) !== threatId && !actor.state?.fetchDead?.())
    ].map((npc) => {
        const p = point(npc);
        return { locX: p.locX, locY: p.locY, aggroRadius: prep.fixedRadius ?? Number(NpcAggro.aggroRadius(npc)) };
    });

    const evaluated = [];
    for (const dest of prep.candidates) {
        const destination = { locX: dest.locX, locY: dest.locY, locZ: groundHeight(geodata, dest, from.locZ) };
        const routed = routeCandidate(options, geodata, from, destination);
        const candidate = addon.botRetreatPlanEvalCandidate({
            angle: dest.angle, angleRank: dest.angleRank, from, threat,
            requestedTo: routed.requestedTo, to: routed.to, route: routed.route,
            routeUsable: routed.routeUsable, lowLodWarp: routed.lowLodWarp,
            routeStrategy: routed.routeStrategy, partyAnchor, partyRadius: prep.partyRadius
        }, hazards);
        evaluated.push(candidate);
        if (candidate.safe) break;
    }

    const candidates = addon.botRetreatPlanSortCandidates(evaluated, Boolean(partyAnchor));
    const selected = candidates[0];
    return {
        from, to: selected.to, requestedTo: selected.requestedTo, threatId,
        ...(partyAnchor ? { partyAnchor, partyRadius: prep.partyRadius, partyMovementAllowed: selected.partyMovementAllowed } : {}),
        distance: prep.distance, selectedAngle: selected.angle ?? null,
        movesAway: selected.movesAway, emergencyFallback: !selected.movesAway,
        routeUsable: selected.routeUsable, routeStrategy: selected.routeStrategy ?? null,
        safe: selected.safe, hazardCount: hazards.length,
        newAggroCount: selected.newAggroCount, endpointAggroCount: selected.endpointAggroCount,
        bufferIntrusionCount: selected.bufferIntrusionCount,
        minimumEndpointClearance: selected.minimumEndpointClearanceRounded ?? null,
        candidates: candidates.map((c) => ({
            angle: c.angle ?? null, routeUsable: c.routeUsable, movesAway: c.movesAway, safe: c.safe,
            newAggroCount: c.newAggroCount, endpointAggroCount: c.endpointAggroCount,
            bufferIntrusionCount: c.bufferIntrusionCount, minimumEndpointClearance: c.minimumEndpointClearanceRounded ?? null
        }))
    };
}

function retreat(session, bot, threat, options = {}) {
    const planOptions = { ...options };
    if (!planOptions.previewRoute && bot.session === session) {
        planOptions.previewRoute = (from, to) => {
            const prevPath = session.lastPathfinding, prevTown = session.townRoutePlan;
            try { return bot.moveTo({ from: { ...from }, to: { ...to }, previewOnly: true }); }
            finally { session.lastPathfinding = prevPath; session.townRoutePlan = prevTown; }
        };
    }
    const result = plan(bot, threat, planOptions);
    session.lastRetreatPlan = {
        ...result, from: { ...result.from }, to: { ...result.to },
        candidates: result.candidates.map((candidate) => ({ ...candidate })), at: Date.now()
    };
    if (result.partyMovementAllowed !== false && (planOptions.requireSafe !== true || result.safe === true)) {
        bot.moveTo({ from: result.from, to: { ...result.requestedTo } });
    }
    return result;
}

module.exports = {
    AGGRO_BUFFER: C.aggroBuffer, CANDIDATE_ANGLES: C.candidateAngles,
    DEFAULT_RETREAT_DISTANCE: C.defaultRetreatDistance, RETREAT_PATH_TOLERANCE: C.retreatPathTolerance,
    SAME_FLOOR_Z_DELTA: C.sameFloorZDelta, distanceToSegment, plan, retreat
};
