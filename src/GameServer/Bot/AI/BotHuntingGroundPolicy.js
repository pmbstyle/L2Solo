'use strict';

const Signs = require('../../Events/SevenSigns/Ground');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botHuntingGroundDangerousSoloTags',
    'botHuntingGroundNameFacts',
    'botHuntingGroundIsDangerous',
    'botHuntingGroundIsParty',
    'botHuntingGroundHasExceptionalSoloReadiness',
    'botHuntingGroundEvaluate'
])();

const DANGEROUS_SOLO_TAGS = new Set(addon.botHuntingGroundDangerousSoloTags());
const nameFactsBySpot = new WeakMap();

const optFinite = (value) => {
    if (value === null || value === undefined) return undefined;
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : undefined;
};
const strOpt = (value) => (value === null || value === undefined ? undefined : String(value));
const finiteNum = (value, fallback = 0) => {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
};

function tagsFor(spot = {}, options = {}) {
    if (Array.isArray(options.tags)) return options.tags.map(String);
    return Array.isArray(spot.tags) ? spot.tags.map(String) : [];
}

function nameFacts(spot = {}) {
    let facts = nameFactsBySpot.get(spot);
    if (facts) return facts;
    const identity = [spot.id, spot.name, spot.area?.id, spot.area?.name].filter(Boolean).join(' ');
    facts = { identity, seal: Signs.sealFor(spot), ...addon.botHuntingGroundNameFacts(identity) };
    nameFactsBySpot.set(spot, facts);
    return facts;
}

function equippedItems(state = {}, options = {}) {
    let rows;
    if (Array.isArray(options.equipment)) rows = options.equipment;
    else if (Array.isArray(state.stats?.equipment)) rows = state.stats.equipment.map((item) => ({ equipped: true, ...item }));
    else if (Array.isArray(state.equipment)) rows = state.equipment;
    else {
        const inventory = state.inventory;
        rows = Array.isArray(inventory) ? inventory : Object.values(inventory || {});
    }
    const out = [];
    for (const row of rows) {
        const item = row || {};
        const equipped = typeof item.fetchEquipped === 'function'
            ? item.fetchEquipped() === true
            : item.equipped === true || finiteNum(item.equippedCount) > 0 || (item.equippedSlots || []).length > 0;
        if (!equipped) continue;
        const kind = typeof item.fetchKind === 'function' ? item.fetchKind() : item.kind || item.template?.kind || '';
        const rank = typeof item.fetchRank === 'function' ? item.fetchRank() : item.rank || item.etc?.rank || 'none';
        const slot = typeof item.fetchSlot === 'function' ? item.fetchSlot() : item.slot || item.etc?.slot || 0;
        out.push({ kind: String(kind || ''), rank: String(rank || 'none'), slot: finiteNum(slot) });
    }
    return out;
}

function hasExceptionalSoloReadiness(spot = {}, state = {}, options = {}) {
    return addon.botHuntingGroundHasExceptionalSoloReadiness(
        optFinite(spot.minLevel),
        optFinite(spot.avgLevel),
        optFinite(spot.maxLevel),
        optFinite(options.level ?? state.level),
        tagsFor(spot, options),
        nameFacts(spot).identity,
        equippedItems(state, options)
    );
}

function isDangerousSoloGround(spot = {}, options = {}) {
    return addon.botHuntingGroundIsDangerous(tagsFor(spot, options), nameFacts(spot).identity);
}

function isParty(state = {}, options = {}) {
    return addon.botHuntingGroundIsParty(
        strOpt(options.mode || state.stats?.routeMode || ''),
        options.party === true,
        Boolean(state.party?.partyId || state.partyId),
        strOpt(state.activity)
    );
}

function evaluate(spot = {}, state = {}, options = {}) {
    const requiresParty = isDangerousSoloGround(spot, options);
    const grouped = isParty(state, options);
    const exceptionalSoloReady = requiresParty && !grouped
        ? hasExceptionalSoloReadiness(spot, state, options)
        : false;
    const admission = Signs.verdict(nameFacts(spot).seal, state, options.capacityStates);
    return addon.botHuntingGroundEvaluate(requiresParty, grouped, exceptionalSoloReady, admission === false);
}

module.exports = { DANGEROUS_SOLO_TAGS, evaluate, hasExceptionalSoloReadiness, isDangerousSoloGround, isParty };
