'use strict';
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotFloorVisibilityCache', 'botFloorActivationQuantizedKey',
    'botFloorActivationCacheGet', 'botFloorActivationCachePut'
])();
const visibilityCache = new addon.BotFloorVisibilityCache();
const coord = (loc, key) => (loc && loc[key] !== undefined ? Number(loc[key]) : NaN);

function toDecision(res) {
    if (res.cached) return { accepted: res.accepted, reason: res.reason, deltaZ: res.deltaZ, distance: res.distance, cached: true };
    return res.deltaZ !== undefined
        ? { accepted: res.accepted, reason: res.reason, deltaZ: res.deltaZ, distance: res.distance }
        : { accepted: res.accepted, reason: res.reason };
}

function evaluateCandidate(state, context = {}, scan = {}) {
    if (context.explicit === true || context.companion === true || context.combat === true
        || Boolean(context.reason && context.reason !== 'near_player')) {
        return { accepted: true, reason: 'gameplay_exception' };
    }
    const playerLoc = context.playerLoc;
    const candidateLoc = context.candidateLoc || state?.stats?.craftShop?.loc || state?.loc || null;
    const px = coord(playerLoc, 'locX'), py = coord(playerLoc, 'locY'), pz = coord(playerLoc, 'locZ');
    const cx = coord(candidateLoc, 'locX'), cy = coord(candidateLoc, 'locY'), cz = coord(candidateLoc, 'locZ');
    if (!Number.isFinite(px) || !Number.isFinite(py) || !Number.isFinite(pz)
        || !Number.isFinite(cx) || !Number.isFinite(cy) || !Number.isFinite(cz)) {
        return { accepted: true, reason: 'missing_location' };
    }
    const deltaZ = Math.abs(cz - pz);
    const distance = Math.hypot(cx - px, cy - py);
    const directZ = Math.max(0, Number(context.directZ ?? Config.activationFloorDirectZ) || 1200);
    if (deltaZ <= directZ) {
        return { accepted: true, reason: 'near_height', deltaZ, distance };
    }

    const geodata = context.geodata || GeodataEngine;
    if (geodata.hasGeo?.(candidateLoc.locX, candidateLoc.locY) !== true || geodata.hasGeo?.(playerLoc.locX, playerLoc.locY) !== true) {
        return { accepted: true, reason: 'missing_geodata', deltaZ, distance };
    }

    const timestamp = Number(context.now) || Date.now();
    const customCache = context.cache;
    let customKey = null;
    if (!customCache) {
        const hit = addon.botFloorActivationCacheGet(visibilityCache, px, py, pz, cx, cy, cz, timestamp);
        if (hit) { if (Config.developerDiagnostics) scan.cacheHits = Number(scan.cacheHits || 0) + 1; return toDecision(hit); }
    } else {
        customKey = addon.botFloorActivationQuantizedKey(px, py, pz, cx, cy, cz);
        const cached = customCache.get(customKey);
        if (cached && cached.expiresAt > timestamp) { if (Config.developerDiagnostics) scan.cacheHits = Number(scan.cacheHits || 0) + 1; return { ...cached.result, cached: true }; }
    }

    const checkLimit = Math.max(0, Number(context.geoCheckLimit ?? Config.activationFloorGeoChecksPerScan) || 0);
    if (Number(scan.geoChecks || 0) >= checkLimit) {
        if (Config.developerDiagnostics) scan.budgetDeferred = Number(scan.budgetDeferred || 0) + 1;
        return { accepted: false, reason: 'geodata_budget', deltaZ, distance };
    }

    scan.geoChecks = Number(scan.geoChecks || 0) + 1;
    const visible = geodata.canWalkStraight(playerLoc.locX, playerLoc.locY, playerLoc.locZ, candidateLoc.locX, candidateLoc.locY, candidateLoc.locZ) === true;
    const rawCacheMs = Number(context.cacheMs ?? Config.activationFloorCacheMs);
    const rawCacheLimit = Number(context.cacheLimit ?? Config.activationFloorCacheLimit);
    if (!customCache) {
        return toDecision(addon.botFloorActivationCachePut(visibilityCache, px, py, pz, cx, cy, cz, visible, deltaZ, distance, timestamp, rawCacheMs, rawCacheLimit));
    }
    const result = { accepted: visible, reason: visible ? 'visible_slope' : 'blocked_or_floor', deltaZ, distance };
    customCache.set(customKey, { expiresAt: timestamp + Math.max(0, rawCacheMs || 0), result });
    if (customCache.size > Math.max(1, rawCacheLimit || 2048)) customCache.delete(customCache.keys().next().value);
    return result;
}

function filterCandidates(states = [], context = {}) {
    const startedAt = Config.developerDiagnostics ? Date.now() : 0;
    const scan = { geoChecks: 0, cacheHits: 0, budgetDeferred: 0 };
    const accepted = [], decisions = Config.developerDiagnostics ? [] : null;
    for (const state of states || []) {
        const result = evaluateCandidate(state, context, scan);
        if (result.accepted) accepted.push(state);
        if (decisions) decisions.push({ state, ...result });
    }
    if (Config.developerDiagnostics) Metrics.recordActivationFloorScan({
        candidates: decisions.length, accepted: accepted.length, rejected: decisions.length - accepted.length,
        geoChecks: scan.geoChecks, cacheHits: scan.cacheHits, budgetDeferred: scan.budgetDeferred, durationMs: Date.now() - startedAt,
        reasons: decisions.reduce((counts, d) => { counts[d.reason] = Number(counts[d.reason] || 0) + 1; return counts; }, {})
    });
    return { accepted, decisions, scan };
}

module.exports = { evaluateCandidate, filterCandidates, resetCache() { visibilityCache.clear(); } };
