'use strict';

// PKs are encounter actors, not part of the background farming population.
// Each profile is anchored to a hunting ground and only becomes eligible while
// an appropriately levelled player or ordinary bot is using that ground.
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPkProfileCatalog',
    'botPkProfileFallbackAnchors',
    'botPkProfileEncounterFor',
    'botPkProfileFor',
    'botPkProfileAsBotData',
    'botPkProfileMaterializeBots'
]);
const addon = loadNative();
const catalog = addon.botPkProfileCatalog();
const ENCOUNTERS = catalog.encounters;
const PK_BOTS = catalog.pkBots;

const encounterFor = (id) => (typeof id === 'string' ? addon.botPkProfileEncounterFor(id) ?? null : null);

function profileFor(bot, anchor = null) {
    if (!bot || typeof bot.encounterId !== 'string') return null;
    return addon.botPkProfileFor(
        bot.encounterId,
        Number(bot.level || 1),
        Boolean(anchor),
        Number(anchor?.locX),
        Number(anchor?.locY),
        Number(anchor?.locZ)
    ) ?? null;
}

function starterAnchorPool() {
    const DataCache = invoke('GameServer/DataCache');
    const spawns = (DataCache.newbieSpawns || []).flatMap((entry) => entry.spawns || []);
    return spawns.length > 0 ? spawns : addon.botPkProfileFallbackAnchors();
}

function asBotData(bot, anchor = null) {
    if (!bot || typeof bot.encounterId !== 'string') return null;
    const encounter = encounterFor(bot.encounterId);
    if (!encounter) return null;
    const chosen = anchor || encounter.anchor || starterAnchorPool()[0];
    const patch = addon.botPkProfileAsBotData(
        bot.encounterId,
        Number(bot.level || 1),
        Number(chosen.locX),
        Number(chosen.locY),
        Number(chosen.locZ)
    );
    return patch ? { ...bot, ...patch } : null;
}

function materializeBots(random = Math.random) {
    const pool = starterAnchorPool();
    const flat = new Float64Array(pool.length * 3);
    for (let i = 0; i < pool.length; i++) {
        flat[i * 3] = Number(pool[i].locX);
        flat[i * 3 + 1] = Number(pool[i].locY);
        flat[i * 3 + 2] = Number(pool[i].locZ);
    }
    const draws = new Float64Array(Math.max(0, pool.length - 1));
    for (let i = 0; i < draws.length; i++) draws[i] = Number(random());
    return addon.botPkProfileMaterializeBots(flat, draws);
}

module.exports = {
    ENCOUNTERS,
    PK_BOTS,
    encounterFor,
    profileFor,
    asBotData,
    materializeBots
};
