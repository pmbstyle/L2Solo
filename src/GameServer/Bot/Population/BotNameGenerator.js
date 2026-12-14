'use strict';

// Thin worker-safe facade over the Rust (`l2-bot-policy-core::name_gen`) generator.
const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botNameFor',
    'botNamePoolKeyFor',
    'botNameResolveCategory'
]);

function normalizeBase(base) {
    if (!base) return null;
    return {
        classId: Number(base.classId),
        raceIsDwarf: base.race === 4,
        roleLower: String(base.role || '').toLowerCase(),
        serviceCrafter: Boolean(base.serviceCrafter)
    };
}

function nameFor(index, base = null) {
    return loadAddon().botNameFor(Number(index) || 0, normalizeBase(base));
}

function poolKeyFor(index, base = null) {
    return loadAddon().botNamePoolKeyFor(Number(index) || 0, normalizeBase(base));
}

function resolveCategory(base, seed = 0) {
    if (!base) return null;
    return loadAddon().botNameResolveCategory(normalizeBase(base), Number(seed) || 0) ?? null;
}

module.exports = { nameFor, poolKeyFor, resolveCategory };
