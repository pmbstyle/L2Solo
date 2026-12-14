const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botTownPathTowns', 'botTownPathFindTownIndex', 'botTownPathRouteFast',
    'botTownPathRouteWithGate', 'botTownPathStickyValid', 'botTownPathFinalizeSegment'
]);
const TownGateCatalog = invoke('GameServer/Bot/AI/TownGateCatalog');
const TownWays = invoke('GameServer/Bot/Travel/TownWays');
const addon = loadNative();

const GATE_WAYPOINT_ARRIVAL_RADIUS = 48;
const WAYPOINT_AREA_ARRIVAL_RADIUS = 96;
const TOWN_WAY_ARRIVAL_RADIUS = 0;

let cachedTowns = null;
const getTowns = () => (cachedTowns ??= addon.botTownPathTowns());
const cloneLoc = (loc) => ({ locX: loc.locX, locY: loc.locY, locZ: loc.locZ });
const sameLoc = (a, b) => !!a && !!b && a.locX === b.locX && a.locY === b.locY && a.locZ === b.locZ;
const packLoc = (loc) => (loc ? { locX: Number(loc.locX), locY: Number(loc.locY), locZ: Number(loc.locZ) } : {});
const packGate = (g) => (g ? { inside: packLoc(g.inside), passage: packLoc(g.passage), outside: packLoc(g.outside) } : undefined);
const locLabel = (loc) => (loc ? `${loc.locX},${loc.locY},${loc.locZ}` : 'none');

function createDiagnostics(from, to, routedTo, fromTown, toTown, routePlan, reason) {
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics !== true) {
        return { changedTarget: !sameLoc(routedTo, to) };
    }
    return {
        from: cloneLoc(from), to: cloneLoc(to), routedTo: cloneLoc(routedTo),
        fromTown: fromTown ? fromTown.name : null, toTown: toTown ? toTown.name : null,
        changedTarget: !sameLoc(routedTo, to),
        plan: routePlan ? {
            townName: routePlan.townName, finalTarget: cloneLoc(routePlan.finalTarget), waypoint: cloneLoc(routePlan.waypoint),
            ...(routePlan.baseWaypoint ? { baseWaypoint: cloneLoc(routePlan.baseWaypoint) } : {}),
            ...(routePlan.waypointAreaRadius ? { waypointAreaRadius: routePlan.waypointAreaRadius } : {}),
            ...(routePlan.progressive ? { progressive: true } : {}),
            createdAt: routePlan.createdAt, updatedAt: routePlan.updatedAt, reason: routePlan.reason
        } : null,
        reason
    };
}

function townWayPoint(session, from, to) {
    const spotId = session?.spotRelocation?.spotId ?? session?.currentSpot?.id;
    const way = spotId == null ? null : TownWays.way(spotId);
    if (!way) return null;
    // lazy: cycle, TownTransitPolicy requires this module
    const townAt = (point) => invoke('GameServer/Bot/AI/TownTransitPolicy').townAt(point);
    let point = null;
    if (TownWays.atStart(way, to)) point = TownWays.wayPoint(way, from, false, townAt(from) === way.townName);
    else if ((to?.town || townAt(to)) === way.townName) {
        const into = TownWays.wayInto(way, to);
        if ((into !== way.out || TownWays.leadsCloser(way, to, from))
            && (TownWays.reachedOn(into, from) >= 0 || townAt(from) !== way.townName)) {
            point = TownWays.wayPoint(way, from, true, false, to);
        }
    }
    return point ? { point, way } : null;
}

const TownPathfinder = {
    get towns() { return getTowns(); },
    isInsideTown(loc) { return !!loc && addon.botTownPathFindTownIndex(Number(loc.locX), Number(loc.locY)) != null; },
    getTown(loc) {
        if (!loc) return null;
        const idx = addon.botTownPathFindTownIndex(Number(loc.locX), Number(loc.locY));
        return idx == null ? null : getTowns()[idx];
    },

    routeWithSession(session, actor, from, to) {
        const now = Date.now();
        const existing = session ? session.townRoutePlan : null;
        if (existing) {
            if (loadNative().botTownPathStickyValid(packLoc(from), packLoc(to), packLoc(existing.finalTarget), packLoc(existing.waypoint), Number(existing.createdAt), now)) {
                existing.updatedAt = now;
                return {
                    to: cloneLoc(existing.waypoint),
                    arrivalRadius: existing.arrivalRadius ?? null,
                    diagnostics: {
                        ...createDiagnostics(from, to, existing.waypoint, this.getTown(from), this.getTown(to), existing, 'sticky_waypoint'),
                        ...(existing.townWay != null ? { townWay: existing.townWay } : {})
                    }
                };
            }
            if (session) session.townRoutePlan = null;
        }

        const fromTown = this.getTown(from);
        const toTown = this.getTown(to);
        const onWay = townWayPoint(session, from, to);
        if (onWay) {
            const routePlan = session ? {
                townName: onWay.way.townName, finalTarget: cloneLoc(to), waypoint: cloneLoc(onWay.point),
                arrivalRadius: TOWN_WAY_ARRIVAL_RADIUS, createdAt: now, updatedAt: now, reason: 'town_way', townWay: onWay.way.spotId
            } : null;
            if (session) session.townRoutePlan = routePlan;
            return {
                to: cloneLoc(onWay.point), arrivalRadius: TOWN_WAY_ARRIVAL_RADIUS,
                diagnostics: { ...createDiagnostics(from, to, onWay.point, fromTown, toTown, routePlan, 'town_way'), townWay: onWay.way.spotId }
            };
        }

        const baseRoutedTo = this.route(actor, from, to);
        const exactGateWaypoint = TownGateCatalog.isGatePoint(baseRoutedTo);
        const seg = loadNative().botTownPathFinalizeSegment(
            packLoc(from), packLoc(baseRoutedTo), packLoc(to), exactGateWaypoint,
            fromTown ? fromTown.name : null, toTown ? toTown.name : null,
            Number(actor?.fetchId?.() ?? actor?.actorId ?? 0), Number(session?.companionNavigationRecovery?.failures || 0)
        );
        const routedTo = (seg.usesWaypointArea || seg.usesProgressiveSegment) ? seg.routedTo : baseRoutedTo;
        const arrivalRadius = seg.arrivalRadius ?? null;
        const routePlan = (session && seg.usesTownRoute) ? (session.townRoutePlan = {
            townName: (fromTown || toTown)?.name || null, finalTarget: cloneLoc(to), waypoint: cloneLoc(routedTo),
            ...(seg.usesWaypointArea ? {
                baseWaypoint: cloneLoc(seg.baseWaypoint), waypointAreaRadius: WAYPOINT_AREA_ARRIVAL_RADIUS,
                ...(seg.usesProgressiveSegment ? { progressive: true } : {})
            } : {}),
            arrivalRadius, createdAt: now, updatedAt: now, reason: seg.reason
        }) : null;
        return { to: routedTo, arrivalRadius, diagnostics: createDiagnostics(from, to, routedTo, fromTown, toTown, routePlan, seg.reason) };
    },

    traceWayFailure(bot, diagnostic) {
        const spotId = diagnostic?.townRoute?.townWay;
        const Trace = invoke('GameServer/Bot/DecisionTrace');
        if (spotId == null || !Trace.on()) return;
        Trace.record({ kind: 'note', bot: Number(bot?.fetchId?.()), name: 'walk_failed', reason: 'town_way', spot: String(spotId) });
    },

    describeDiagnostics(diagnostics) {
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics !== true) return null;
        if (!diagnostics) return 'no path diagnostics';
        const route = `${locLabel(diagnostics.from)} -> ${locLabel(diagnostics.to)}`;
        const town = `${diagnostics.fromTown || 'field'} -> ${diagnostics.toTown || 'field'}`;
        const routed = diagnostics.changedTarget ? ` via ${locLabel(diagnostics.routedTo)}` : '';
        const plan = diagnostics.plan ? ` plan=${diagnostics.plan.townName || 'town'}/${diagnostics.reason}` : ` reason=${diagnostics.reason}`;
        return `${town}: ${route}${routed}${plan}`;
    },

    route(actor, from, to) {
        const fx = Number(from?.locX), fy = Number(from?.locY), fz = Number(from?.locZ);
        const tx = Number(to?.locX), ty = Number(to?.locY), tz = Number(to?.locZ);
        const fast = addon.botTownPathRouteFast(fx, fy, fz, tx, ty, tz);
        if (fast.kind === 'target') return to;
        if (fast.kind === 'loc') return fast.loc;
        const isExit = fast.kind === 'need_exit_gate';
        const gate = isExit
            ? TownGateCatalog.bestExit(fast.townName, from, to)
            : TownGateCatalog.bestEntry(fast.townName, from, to);
        const step = addon.botTownPathRouteWithGate(
            fx, fy, fz, tx, ty, tz,
            isExit ? fast.townIdx : undefined,
            isExit ? undefined : fast.townIdx,
            packGate(gate)
        );
        if (step.kind === 'gate_inside') return gate.inside;
        if (step.kind === 'gate_passage') return gate.passage;
        if (step.kind === 'gate_outside') return gate.outside;
        return step.kind === 'loc' ? step.loc : to;
    }
};

TownPathfinder.GATE_WAYPOINT_ARRIVAL_RADIUS = GATE_WAYPOINT_ARRIVAL_RADIUS;
TownPathfinder.WAYPOINT_AREA_ARRIVAL_RADIUS = WAYPOINT_AREA_ARRIVAL_RADIUS;
module.exports = TownPathfinder;
