'use strict';
const Karma = require('../../Karma');
const TravelRoutes = require('../Travel/TravelRoutes');
const TripPayment = require('../Travel/TripPayment');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotColdTeleportTable', 'botColdTripRunMs', 'botColdTripArrivalAt', 'botColdTripTownPlan',
    'botColdTripSpotPlan', 'botColdTripToSpotTiming', 'botColdTripResumeRunTiming', 'botColdTripPositionAt'
])();

const FALLBACK_TRIP_MS = 25000, RUN_SPEED = 120, TOWN_RADIUS = 6000, HOP_MS = 5000;
const n0 = (v) => Number(v || 0);
let cachedPoints = null, cachedTable = null;

function teleportTable() {
    const points = TravelRoutes.teleportPoints();
    if (points === cachedPoints && cachedTable) return cachedTable;
    const coords = new Float64Array(points.length * 2), townKeys = [], townIdx = new Map(), edges = [];
    for (let i = 0; i < points.length; i++) {
        coords[i * 2] = n0(points[i].locX);
        coords[i * 2 + 1] = n0(points[i].locY);
        for (const [k, hops] of Object.entries(points[i].hops || {})) {
            if (hops === undefined) continue;
            let idx = townIdx.get(k);
            if (idx === undefined) { idx = townKeys.length; townKeys.push(k); townIdx.set(k, idx); }
            edges.push(idx, i, hops);
        }
    }
    cachedPoints = points;
    return (cachedTable = new addon.BotColdTeleportTable(coords, townKeys, Int32Array.from(edges)));
}

const runMs = (from, to) => addon.botColdTripRunMs(n0(from?.locX), n0(from?.locY), n0(to?.locX), n0(to?.locY));
const point = (town) => ({ locX: town.locX, locY: town.locY, locZ: town.locZ });

function begin(state, travel, timestamp, durationMs, extraStats = {}) {
    const arrivalAt = addon.botColdTripArrivalAt(Number(timestamp), Number(durationMs));
    return {
        ...state, activity: 'traveling',
        stats: { ...(state.stats || {}), ...extraStats, travel: { from: { ...(state.loc || {}) }, ...travel, startedAt: timestamp, arrivalAt } },
        timing: { ...(state.timing || {}), activityStartedAt: timestamp, nextResolveAt: arrivalAt }
    };
}

function townPlan(state, to) {
    const from = state.loc || {};
    const { start, destination, gate, route } = TravelRoutes.between(from, to);
    const res = addon.botColdTripTownPlan(
        n0(from.locX), n0(from.locY), n0(to?.locX), n0(to?.locY),
        Boolean(start), n0(start?.locX), n0(start?.locY),
        Boolean(destination), TravelRoutes.townKey(start) === TravelRoutes.townKey(destination),
        destination?.name === Karma.TOWN_NAME, n0(gate?.locX), n0(gate?.locY),
        Boolean(route), n0(route?.hops), Karma.closesTowns(state.stats?.karma),
        TripPayment.hasColdScroll(state), TripPayment.SCROLL_CAST_MS
    );
    if (!res) return null;
    return { route: res.karmaWalk ? { fee: 0, hops: 0 } : route, scroll: res.scroll, method: res.method, durationMs: res.durationMs, here: res.here };
}

function meetingTownPlan(state, to) {
    const destination = state.activity === 'traveling' ? state.stats?.travel?.to : null;
    return townPlan(destination ? { ...state, loc: destination } : state, to);
}

function toTown(state, travel, timestamp = Date.now(), extraStats = {}) {
    const plan = townPlan(state, travel.to);
    if (!plan) return null;
    const paid = TripPayment.payCold(state, { scroll: plan.scroll, fee: plan.route.fee });
    if (!paid) return null;
    const payment = plan.scroll || plan.route.fee > 0
        ? { paid: { ...(plan.scroll ? { scroll: TripPayment.SCROLL_OF_ESCAPE } : {}), fee: plan.route.fee } } : {};
    return begin(paid, { ...travel, method: plan.method, ...payment }, timestamp, plan.durationMs, extraStats);
}

function spotPlan(state, to) {
    const from = state.loc || {};
    if (Karma.closesTowns(state.stats?.karma)) {
        return { method: 'walk', durationMs: runMs(from, to), run: { from, startMs: 0 } };
    }
    const start = TravelRoutes.landingTown(from), points = TravelRoutes.teleportPoints();
    const res = addon.botColdTripSpotPlan(
        teleportTable(), n0(from.locX), n0(from.locY), n0(to?.locX), n0(to?.locY),
        false, n0(start?.locX), n0(start?.locY),
        TravelRoutes.townKey(start) ?? undefined, TripPayment.SCROLL_CAST_MS
    );
    return { method: res.method, durationMs: res.durationMs, run: { from: res.teleportIndex >= 0 ? points[res.teleportIndex] : from, startMs: res.startMs } };
}

function toSpot(state, travel, timestamp = Date.now(), { sharedMs = 0, extraStats = {} } = {}) {
    travel = { arrivalEvent: 'arrived_hunting_ground', ...travel };
    if (sharedMs > 0) {
        return begin(state, { ...travel, method: Karma.closesTowns(state.stats?.karma) ? 'walk' : 'gatekeeper_spot' }, timestamp, sharedMs, extraStats);
    }
    const plan = spotPlan(state, travel.to);
    const t = addon.botColdTripToSpotTiming(Number(timestamp), plan.durationMs, plan.run.startMs);
    const run = { from: point(plan.run.from), to: { ...travel.to }, startAt: t.runStartAt, endAt: t.runEndAt };
    return begin(state, { ...travel, method: plan.method, run }, timestamp, t.durationMs, extraStats);
}

function resumeRun(state, travel, timestamp = Date.now()) {
    const t = addon.botColdTripResumeRunTiming(n0(state.loc?.locX), n0(state.loc?.locY), n0(travel.run.to?.locX), n0(travel.run.to?.locY), Number(timestamp));
    const run = { from: point(state.loc), to: { ...travel.run.to }, startAt: timestamp, endAt: t.arrivalAt };
    return begin(state, { ...travel, from: point(state.loc), method: 'walk', run }, timestamp, t.durationMs);
}

function positionAt(state, timestamp = Date.now()) {
    const travel = state?.stats?.travel;
    if (!travel) return state?.loc || null;
    const r = travel.run;
    if (!r || timestamp < r.startAt) {
        return timestamp >= Number(travel.arrivalAt) ? travel.to : travel.from || state.loc;
    }
    const p = addon.botColdTripPositionAt(
        true, Number(r.startAt), Number(r.endAt), Number(travel.arrivalAt),
        Number(r.from?.locX), Number(r.from?.locY), Number(r.from?.locZ),
        Number(r.to?.locX), Number(r.to?.locY), Number(r.to?.locZ), Number(timestamp)
    );
    return p.mode === 0 ? travel.to : p.mode === 1 ? (travel.from || state.loc) : { locX: p.locX, locY: p.locY, locZ: p.locZ };
}

module.exports = {
    FALLBACK_TRIP_MS, RUN_SPEED, TOWN_RADIUS, HOP_MS,
    runMs, point, townPlan, meetingTownPlan, toTown, toSpot, spotPlan, resumeRun, positionAt
};
