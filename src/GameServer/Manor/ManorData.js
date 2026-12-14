'use strict';

const NativeAddon = require('../../NativeAddon');

const requireSiegeAddon = NativeAddon.createRequiredLoader([
    'siegeManorSeedById',
    'siegeManorAllSeeds',
    'siegeManorHarvestItems'
]);

let seedsCache;
function getSeeds() {
    if (!seedsCache) {
        seedsCache = Object.fromEntries(
            requireSiegeAddon().siegeManorAllSeeds().map((s) => [
                s.seedId,
                { level: s.level, cropId: s.cropId, alternative: s.alternative }
            ])
        );
    }
    return seedsCache;
}

function seedById(seedId) {
    const s = requireSiegeAddon().siegeManorSeedById(Math.trunc(Number(seedId) || 0));
    return s ? { level: s.level, cropId: s.cropId, alternative: s.alternative } : null;
}

function sowSuccessChance(seedId, playerLevel, targetLevel) {
    const seed = seedById(seedId);
    if (!seed) return 0;
    let chance = seed.alternative ? 20 : 90;
    if (targetLevel < seed.level - 5) chance -= 5;
    if (targetLevel > seed.level + 5) chance -= 5;
    const diff = Math.abs((Math.trunc(Number(playerLevel) || 1)) - (Math.trunc(Number(targetLevel) || 1)));
    if (diff > 5) chance -= 5 * (diff - 5);
    return Math.max(1, chance);
}

function harvestSuccessChance(playerLevel, targetLevel) {
    const diff = Math.abs((Math.trunc(Number(playerLevel) || 1)) - (Math.trunc(Number(targetLevel) || 1)));
    const penalty = diff > 5 ? (diff - 5) * 5 : 0;
    return Math.max(1, 100 - penalty);
}

function harvestItems(seedId, targetLevel, npc) {
    const skills = npc?.model?.skills || npc?.model?.template?.skills || {};
    const skillIds = Array.isArray(skills)
        ? skills.map((entry) => Math.trunc(Number(entry.id ?? entry.selfId ?? entry) || 0))
        : Object.keys(skills).map((k) => Math.trunc(Number(k) || 0));
    return requireSiegeAddon().siegeManorHarvestItems(
        Math.trunc(Number(seedId) || 0),
        Math.trunc(Number(targetLevel) || 1),
        skillIds
    );
}

module.exports = {
    seedById,
    sowSuccessChance,
    harvestSuccessChance,
    harvestItems,
    get seeds() {
        return getSeeds();
    }
};
