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

function requirePositiveU32(value, name) {
    if (!Number.isInteger(value) || value <= 0 || value > 0xFFFFFFFF) {
        throw new RangeError(`${name} must be a positive 32-bit integer`);
    }
    return value;
}

function createFlowField25D(width, height, layers, nswe) {
    const Addon = loadAddon();
    const w = requirePositiveU32(width, 'width');
    const h = requirePositiveU32(height, 'height');
    const l = requirePositiveU32(layers, 'layers');
    if (!(nswe instanceof Uint8Array || Array.isArray(nswe))) {
        throw new TypeError('nswe must be a Uint8Array or Array');
    }
    const bytes = nswe instanceof Uint8Array ? nswe : Uint8Array.from(nswe);
    return new Addon.NativeFlowField25D(w, h, l, bytes);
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
