'use strict';

// Worker-safe thin facade over the Rust `l2-spatial-core` crate.
// Zero Database / World / BotManager / Network dependencies.

const NativeAddon = require('../../NativeAddon');

const FF_NORTH = 1 << 0;
const FF_SOUTH = 1 << 1;
const FF_EAST = 1 << 2;
const FF_WEST = 1 << 3;
const FF_RAMP_UP = 1 << 4;
const FF_RAMP_DOWN = 1 << 5;

const REQUIRED_EXPORTS = Object.freeze([
    'NativeSpatialGrid',
    'NativeAdaptiveSpatialIndex',
    'NativeFlowField25D'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

function createSpatialGrid(cellSize) {
    const Addon = loadAddon();
    return new Addon.NativeSpatialGrid(Number(cellSize));
}

function createAdaptiveSpatialIndex() {
    const Addon = loadAddon();
    return new Addon.NativeAdaptiveSpatialIndex();
}

function createFlowField25D(width, height, layers, nswe) {
    const Addon = loadAddon();
    const bytes = nswe instanceof Uint8Array ? nswe : new Uint8Array(nswe);
    return new Addon.NativeFlowField25D(width >>> 0, height >>> 0, layers >>> 0, bytes);
}

module.exports = {
    FF_NORTH,
    FF_SOUTH,
    FF_EAST,
    FF_WEST,
    FF_RAMP_UP,
    FF_RAMP_DOWN,
    createSpatialGrid,
    createAdaptiveSpatialIndex,
    createFlowField25D
};
