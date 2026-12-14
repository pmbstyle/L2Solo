'use strict';

const Routes = require('../Travel/TravelRoutes');
const Towns = require('../../World/TownRespawn');
const Karma = require('../../Karma');
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botEconTripRegionalTown', 'botEconTripRunMs', 'botEconTripForwardDuration', 'botEconTripReturnScan',
    'botEconTripReturnFromCached', 'botEconTripFinalizeDetails', 'botEconTripFrame', 'botEconTripRouteInputs',
    'botEconTripKey', 'botEconTripResolveContext'
]);
const addon = loadNative();

const townByName = new Map(Object.values(Towns.towns).map((town) => [town.name, town]));
const townKeys = new Map(Object.entries(Towns.towns).map(([key, town]) => [town, key]));
const townOrdinal = new Map([...townByName.keys()].map((name, index) => [name, index]));
const towns = Object.freeze([...townByName.keys()]);
const preparedTables = new Map(), regions = new Map(), returnTeleCache = new Map(), readers = new WeakMap();
let returnTelePoints = null, cachedTpX = null, cachedTpY = null, cachedTpHops = null;
const unknown = () => ({ known: false, hours: NaN, fees: NaN }), str = (v) => (v == null ? undefined : String(v));
const rawPt = (loc) => (loc ? { locX: Number(loc.locX), locY: Number(loc.locY), locZ: Number(loc.locZ) } : undefined);
const packPoint = (loc) => (loc ? { locX: Number(loc.locX || 0), locY: Number(loc.locY || 0), locZ: Number(loc.locZ || 0) } : undefined);

function* regionalTown(loc) {
    const res = loadNative().botEconTripRegionalTown(Number(loc?.locX || 0), Number(loc?.locY || 0), Number(loc?.locZ));
    for (let i = 0; i < res.edges; i++) yield 'edge';
    return Towns.towns[res.key];
}
function* region(loc) {
    const id = `${Number(loc?.locX || 0)}|${Number(loc?.locY || 0)}|${Number(loc?.locZ)}`;
    if (regions.has(id)) { yield 'edge'; return regions.get(id); }
    const value = yield* regionalTown(loc);
    if (regions.size >= 1024) regions.delete(regions.keys().next().value);
    regions.set(id, value);
    return value;
}
function hopsArrayFor(startKey) {
    const teleports = Routes.teleportPoints();
    if (returnTelePoints !== teleports) {
        returnTelePoints = teleports; returnTeleCache.clear();
        cachedTpX = Float64Array.from(teleports, (t) => Number(t.locX));
        cachedTpY = Float64Array.from(teleports, (t) => Number(t.locY));
        cachedTpHops = new Map();
    }
    return cachedTpHops.get(startKey) || cachedTpHops.set(startKey,
        Int32Array.from(teleports, (t) => (t.hops[startKey] === undefined ? -1 : Number(t.hops[startKey])))).get(startKey);
}

function* forwardTrip(closesTowns, hasScroll, from, to) {
    const native = loadNative();
    if (closesTowns) return to.name === Karma.TOWN_NAME ? { route: { fee: 0, hops: 0 }, durationMs: native.botEconTripRunMs(from.locX, from.locY, to.locX, to.locY) } : null;
    const origin = yield* region(from), start = Towns.towns[origin?.respawnTown] || origin;
    const destination = yield* region(to), destinationKey = townKeys.get(destination);
    const gateKey = destinationKey === 'floran_village' ? 'dion_town' : destinationKey;
    const gate = Towns.towns[gateKey], route = Routes.route(townKeys.get(start), gateKey);
    if (!route || !start || !gate) return null;
    const durationMs = native.botEconTripForwardDuration(from.locX, from.locY, start.locX, start.locY,
        gate.locX, gate.locY, to.locX, to.locY, Number(route.hops), hasScroll);
    yield 'trip';
    return { route, durationMs };
}

function* returnMs(closesTowns, from, to) {
    const native = loadNative(), fromX = Number(from.locX || 0), fromY = Number(from.locY || 0), toX = Number(to.locX || 0), toY = Number(to.locY || 0);
    if (closesTowns) return native.botEconTripRunMs(fromX, fromY, toX, toY);
    const regional = yield* region(from), start = Towns.towns[regional?.respawnTown] || regional;
    if (!start) return NaN;
    const startKey = townKeys.get(start), hops = hopsArrayFor(startKey), cacheKey = `${startKey}|${toX}|${toY}`, cached = returnTeleCache.get(cacheKey);
    if (cached !== undefined) { yield 'edge'; return native.botEconTripReturnFromCached(fromX, fromY, start.locX, start.locY, toX, toY, cached); }
    const scan = native.botEconTripReturnScan(fromX, fromY, start.locX, start.locY, toX, toY, cachedTpX, cachedTpY, hops);
    for (let i = 0; i < scan.edges; i++) yield 'edge';
    if (returnTeleCache.size >= 4096) returnTeleCache.delete(returnTeleCache.keys().next().value);
    returnTeleCache.set(cacheKey, scan.minTele);
    return scan.bestMs;
}

const packState = (state, pt = packPoint) => {
    const t = state?.stats?.travel;
    return { activity: str(state?.activity), currentRegion: str(state?.currentRegion), loc: pt(state?.loc),
        scrollAmount: Math.max(0, Number(state?.inventory?.[736]?.amount || 0)), karma: Number(state?.stats?.karma || 0),
        marketReturnLoc: pt(state?.stats?.marketReturn?.loc), hasTravel: Boolean(t), travelTownName: str(t?.townName),
        travelSpotId: str(t?.spotId), travelArrivalActivity: str(t?.arrivalActivity), travelTo: pt(t?.to) };
};
function* details(state, town, { origin = null } = {}) {
    const to = townByName.get(town), native = loadNative();
    const ctx = native.botEconTripResolveContext(Boolean(state), Boolean(to), String(town), packState(state, rawPt), rawPt(origin));
    if (ctx.status === 'unknown') return unknown();
    if (ctx.status === 'here') return { known: true, hours: 0, fees: 0 };
    const plan = yield* forwardTrip(ctx.closesTowns, ctx.hasScroll, ctx.from, to);
    if (!plan) return unknown();
    const back = ctx.returning ? yield* returnMs(ctx.closesTowns, to, ctx.returning) : 0;
    const baseline = ctx.continuingVisit && ctx.returning ? yield* returnMs(ctx.closesTowns, ctx.from, ctx.returning) : 0;
    return native.botEconTripFinalizeDetails(plan.durationMs, back, baseline, Number(plan.route.fee || 0));
}
function drain(iterator) { let step; do { step = iterator.next(); } while (!step.done); return step.value; }
const read = (state, town, options) => drain(details(state, town, options));
const unpackState = (o, withSpot) => ({
    activity: o.activity, currentRegion: o.currentRegion ?? null, loc: o.loc ?? null, inventory: { 736: { amount: o.scrollAmount } },
    stats: { karma: o.karma, marketReturn: o.marketReturnLoc ? { loc: o.marketReturnLoc } : null,
        travel: o.travel ? { townName: o.travel.townName ?? null, ...(withSpot ? { spotId: o.travel.spotId ?? null } : {}),
            arrivalActivity: withSpot ? (o.travel.arrivalActivity ?? null) : o.travel.arrivalActivity, to: o.travel.to ?? null } : null }
});
const frame = (state) => unpackState(addon.botEconTripFrame(packState(state)), true);
const routeInputs = (state) => unpackState(addon.botEconTripRouteInputs(packState(state)), false);
function key(state) {
    const loc = state?.loc, mr = state?.stats?.marketReturn?.loc, t = state?.stats?.travel, tto = t?.to;
    return addon.botEconTripKey(
        str(state?.activity), str(state?.currentRegion),
        Boolean(loc), Number(loc?.locX || 0), Number(loc?.locY || 0), Number(loc?.locZ || 0),
        Math.max(0, Number(state?.inventory?.[736]?.amount || 0)), Number(state?.stats?.karma || 0),
        Boolean(mr), Number(mr?.locX || 0), Number(mr?.locY || 0), Number(mr?.locZ || 0),
        Boolean(t), str(t?.townName), str(t?.arrivalActivity),
        Boolean(tto), Number(tto?.locX || 0), Number(tto?.locY || 0), Number(tto?.locZ || 0)
    );
}
function* prepare(state) {
    const r = addon.botEconTripRouteInputs(packState(state)), previous = preparedTables.get(r.key);
    if (previous) { preparedTables.delete(r.key); preparedTables.set(r.key, previous); return previous; }
    const captured = unpackState(r, false), rows = [];
    for (const town of towns) { const v = yield* details(captured, town); rows.push(Object.freeze(v.known ? [true, v.hours, v.fees] : [false, null, null])); yield 'trip'; }
    Object.freeze(rows); preparedTables.set(r.key, rows);
    if (preparedTables.size > 64) preparedTables.delete(preparedTables.keys().next().value);
    return rows;
}
const prepared = (state) => drain(prepare(state));
const budgetCost = (row, hourAdena) => {
    const validRate = Number.isFinite(hourAdena) && hourAdena >= 0;
    const cost = (town) => {
        const v = row(town);
        return v.known && validRate ? Math.round(v.hours * hourAdena) + v.fees : Infinity;
    };
    cost.details = row; return cost;
};
function preparedReader(rows, { hourAdena } = {}) {
    const cost = budgetCost((town) => {
        const index = townOrdinal.get(town), value = index === undefined ? null : rows?.[index];
        return value?.[0] === true && Number.isFinite(value[1]) && value[1] >= 0
            && Number.isFinite(value[2]) && value[2] >= 0
            ? { known: true, hours: value[1], fees: value[2] } : unknown();
    }, hourAdena);
    cost.rows = rows; return cost;
}
function reader(state, { hourAdena, origin = null } = {}) {
    const pt = (loc) => [loc?.locX, loc?.locY, loc?.locZ];
    const cacheKey = JSON.stringify([hourAdena, state?.activity, state?.currentRegion, Karma.closesTowns(state?.stats?.karma),
        state?.inventory?.[736]?.amount, pt(state?.loc), pt(origin), pt(state?.stats?.marketReturn?.loc),
        state?.stats?.travel?.townName, state?.stats?.travel?.arrivalActivity, pt(state?.stats?.travel?.to)]);
    if (state && readers.get(state)?.key === cacheKey) return readers.get(state).cost;
    const rows = new Float64Array(townOrdinal.size * 3), ready = new Uint8Array(townOrdinal.size);
    const cost = budgetCost((town) => {
        const index = townOrdinal.get(town); if (index === undefined) return unknown();
        const at = index * 3;
        if (!ready[index]) { const v = read(state, town, { origin }); rows[at] = v.known ? 1 : 0; rows[at + 1] = v.hours; rows[at + 2] = v.fees; ready[index] = 1; }
        return { known: rows[at] === 1, hours: rows[at + 1], fees: rows[at + 2] };
    }, hourAdena);
    if (state && typeof state === 'object') readers.set(state, { key: cacheKey, cost });
    return cost;
}

module.exports = { details, read, reader, regionalTown, towns, frame, routeInputs, key, prepare, prepared, preparedReader };
