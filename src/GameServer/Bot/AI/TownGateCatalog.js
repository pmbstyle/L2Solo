'use strict';

// Thin JS facade over `l2-bot-travel-core::travel_ways` (C4 physical town gates).
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botTownGateCatalog',
    'botTownGateBestIdx',
    'botTownGateIsGatePoint'
])();

const freezePoint = (p) => Object.freeze({ locX: p.locX, locY: p.locY, locZ: p.locZ });
const GATES = Object.freeze(Object.fromEntries(addon.botTownGateCatalog().map((group) => [
    group.townName,
    Object.freeze(group.gates.map((g) => Object.freeze({
        id: g.id, inside: freezePoint(g.inside), passage: freezePoint(g.passage), outside: freezePoint(g.outside)
    })))
])));

const gatesFor = (townName) => GATES[String(townName || '').trim()] || [];

function isGatePoint(loc) {
    return !!loc
        && typeof loc.locX === 'number'
        && typeof loc.locY === 'number'
        && typeof loc.locZ === 'number'
        && addon.botTownGateIsGatePoint(loc.locX, loc.locY, loc.locZ);
}

function best(townName, from, to, entering) {
    const idx = addon.botTownGateBestIdx(
        String(townName || ''),
        Number(from?.locX || 0), Number(from?.locY || 0),
        Number(to?.locX || 0), Number(to?.locY || 0),
        entering
    );
    return idx >= 0 ? gatesFor(townName)[idx] || null : null;
}

module.exports = {
    GATES,
    bestEntry: (townName, from, to) => best(townName, from, to, true),
    bestExit: (townName, from, to) => best(townName, from, to, false),
    gatesFor,
    isGatePoint
};
