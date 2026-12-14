'use strict';

// Worker-safe thin JS facade over `l2-bot-travel-core::travel_ways` (C4 gatekeeper route table).
const TownRespawn = require('../../World/TownRespawn');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botTravelRoutesGatekeeperTowns',
    'botTravelRoutesRoute',
    'botTravelRoutesTeleportPoints',
    'botTravelRoutesLandingTownKey',
    'botTravelRoutesBetween'
])();

const GATEKEEPER_TOWNS = Object.freeze(addon.botTravelRoutesGatekeeperTowns());
const routeCache = new Map();
const ROUTE_CACHE_LIMIT = 512;
let cachedTeleportPoints = null;

function route(fromKey, toKey) {
    if (!fromKey || !toKey) return null;
    const from = String(fromKey), to = String(toKey), cacheKey = `${from}\0${to}`;
    if (routeCache.has(cacheKey)) return routeCache.get(cacheKey);
    const raw = addon.botTravelRoutesRoute(from, to);
    const built = raw
        ? Object.defineProperty({ fee: raw.fee, hops: raw.hops }, 'steps', {
            value: Object.freeze(raw.steps.map((s) => Object.freeze({ ...s })))
        })
        : null;
    if (built || (Object.hasOwn(TownRespawn.towns, from) && Object.hasOwn(TownRespawn.towns, to))) {
        if (routeCache.size >= ROUTE_CACHE_LIMIT) routeCache.delete(routeCache.keys().next().value);
        routeCache.set(cacheKey, built);
    }
    return built;
}

function teleportPoints() {
    if (!cachedTeleportPoints) {
        cachedTeleportPoints = Object.freeze(addon.botTravelRoutesTeleportPoints().map((p) => Object.freeze({
            locX: p.locX, locY: p.locY, locZ: p.locZ, hops: Object.freeze(p.hops)
        })));
    }
    return cachedTeleportPoints;
}

function townKey(town) {
    if (!town) return null;
    return Object.keys(TownRespawn.towns).find((key) => TownRespawn.towns[key] === town) || null;
}

function landingTown(loc) {
    return TownRespawn.towns[addon.botTravelRoutesLandingTownKey(
        Number(loc?.locX || 0), Number(loc?.locY || 0), Number(loc?.locZ || 0)
    )];
}

function between(from, to) {
    const plan = addon.botTravelRoutesBetween(
        Number(from?.locX || 0), Number(from?.locY || 0), Number(from?.locZ || 0),
        Number(to?.locX || 0), Number(to?.locY || 0), Number(to?.locZ || 0)
    );
    return {
        start: TownRespawn.towns[plan.startKey],
        destination: TownRespawn.towns[plan.destinationKey],
        gate: TownRespawn.towns[plan.gateKey],
        route: route(plan.startKey, plan.gateKey)
    };
}

module.exports = { GATEKEEPER_TOWNS, route, teleportPoints, townKey, landingTown, between };
