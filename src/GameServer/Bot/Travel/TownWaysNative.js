'use strict';

// Worker-safe thin facade over the Rust `l2-spot-eval-core` town waypoint engine.
// Zero Database / World / BotManager / Network / Global dependencies.

const NativeAddon = require('../../../NativeAddon');

const REQUIRED_EXPORTS = Object.freeze([
    'NativeTownWayEngine',
    'townWayReachedOnFlat',
    'townWayNextOnFlat'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

function createTownWayEngine() {
    const Addon = loadAddon();
    return new Addon.NativeTownWayEngine();
}

function flattenPoints(points) {
    if (!Array.isArray(points) || points.length === 0) return new Float64Array(0);
    const out = new Float64Array(points.length * 3);
    for (let i = 0; i < points.length; i++) {
        const pt = points[i];
        const o = i * 3;
        out[o] = Number(pt.locX);
        out[o + 1] = Number(pt.locY);
        out[o + 2] = Number(pt.locZ);
    }
    return out;
}

function reachedOn(points, from, firstReach = 250) {
    if (!Array.isArray(points) || points.length === 0 || !from) return -1;
    const Addon = loadAddon();
    return Addon.townWayReachedOnFlat(
        flattenPoints(points),
        Number(from.locX),
        Number(from.locY),
        Number(from.locZ),
        Number(firstReach)
    );
}

function nextPoint(points, from) {
    if (!Array.isArray(points) || points.length === 0 || !from) return null;
    const Addon = loadAddon();
    const res = Addon.townWayNextOnFlat(
        flattenPoints(points),
        Number(from.locX),
        Number(from.locY),
        Number(from.locZ)
    );
    return res ? { locX: res[0], locY: res[1], locZ: res[2] } : null;
}

module.exports = {
    createTownWayEngine,
    flattenPoints,
    reachedOn,
    nextPoint
};
