const addon = require('../../../NativeAddon').createRequiredLoader([
    'botSeedPlanStarterRegions', 'botSeedPlanIsPlaying', 'botSeedPlanWaveLevelThreshold',
    'botSeedPlanNextWave', 'botSeedPlanBatchSize', 'botSeedPlanSnapshot',
    'botSeedPlanEligibleSpots', 'botSeedPlanStarterSlots', 'botSeedPlanCompute'
])();
const ProgressionRates = invoke('GameServer/ProgressionRates');
const Intake = require('./PopulationIntakePolicy');

const STARTER_REGIONS = addon.botSeedPlanStarterRegions();
const countsObj = (arr) => Object.fromEntries(arr.map((e) => [e.name, e.count]));

function buildLocaleRanks(profiles) {
    if (profiles.length <= 1) return [0];
    const order = profiles.map((p, i) => [String(p?.id), i]).sort((a, b) => a[0].localeCompare(b[0]));
    const ranks = new Array(profiles.length);
    let r = 0;
    for (let i = 0; i < order.length; i++) {
        if (i > 0 && order[i][0].localeCompare(order[i - 1][0]) !== 0) r++;
        ranks[order[i][1]] = r;
    }
    return ranks;
}

function encodeSpots(profiles = []) {
    const ranks = buildLocaleRanks(profiles);
    return profiles.map((spot, i) => ({
        origIdx: i,
        id: String(spot?.id),
        idLocaleRank: ranks[i],
        minLevel: Number(spot?.minLevel),
        avgLevel: Number(spot?.avgLevel),
        raidBoss: spot?.raidBoss === true,
        locX: Number(spot?.center?.locX),
        locY: Number(spot?.center?.locY)
    }));
}

function encodeStates(states = []) {
    return states.map((s) => ({
        activity: typeof s?.activity === 'string' ? s.activity : undefined,
        accountName: String(s?.accountName || ''),
        level: Number(s?.level),
        spotId: s?.spotId ? String(s.spotId) : '',
        populationWave: Number(s?.stats?.populationWave || 0),
        starterRegion: String(s?.stats?.starterRegion || '')
    }));
}

function formatSnapshot(raw) {
    return {
        playing: raw.playing,
        playingPopulation: raw.playingPopulation,
        averageLevel: raw.averageLevel,
        population: raw.population,
        latestWave: raw.latestWave,
        latestCohortAverageLevel: raw.latestCohortAverageLevel,
        populationByStarterRegion: countsObj(raw.populationByStarterRegion),
        hasRegionalPopulation: raw.hasRegionalPopulation,
        spots: countsObj(raw.spots),
        hasPopulationSeed: raw.hasPopulationSeed
    };
}

const isPlaying = (state = {}) => addon.botSeedPlanIsPlaying(typeof state.activity === 'string' ? state.activity : null);
const snapshot = (states = []) => formatSnapshot(addon.botSeedPlanSnapshot(encodeStates(states)));
const waveLevelThreshold = (multiplier = ProgressionRates.profile().multiplier) => addon.botSeedPlanWaveLevelThreshold(Number(multiplier));
const nextWave = (snap = {}, levelThreshold = waveLevelThreshold()) => addon.botSeedPlanNextWave(
    Boolean(snap.hasPopulationSeed), Number(snap.latestWave || 0),
    Number(snap.latestCohortAverageLevel || 0), Number(levelThreshold)
);
const eligibleSpots = (profiles = [], maxMobLevel = 1) =>
    addon.botSeedPlanEligibleSpots(encodeSpots(profiles), Number(maxMobLevel)).map((idx) => profiles[idx]);
const starterSlots = (spots = [], botsPerRace = 30, waves = 1) =>
    addon.botSeedPlanStarterSlots(encodeSpots(spots), Number(botsPerRace), Number(waves), Intake.raceShares())
        .map((s) => ({ ...spots[s.origIdx], starterRegion: s.starterRegion }));
const seedBatchSize = (planObj = {}, configuredBatch = 1) => addon.botSeedPlanBatchSize(
    Number(planObj.newBotsNeeded || 0), Number(planObj.missing?.length || 0), Number(configuredBatch)
);

function plan(profiles = [], states = [], maxPopulation = 1700, botsPerRace = 30, options = {}) {
    const mult = options.progressionMultiplier === undefined
        ? ProgressionRates.profile().multiplier
        : options.progressionMultiplier;
    const out = addon.botSeedPlanCompute(
        encodeSpots(profiles), encodeStates(states),
        Number(maxPopulation), Number(botsPerRace), Number(mult), Intake.raceShares()
    );
    return {
        ...formatSnapshot(out.snapshot),
        maxPopulation: out.maxPopulation,
        levelThreshold: out.levelThreshold,
        wave: out.wave,
        targetPopulation: out.targetPopulation,
        newBotsNeeded: out.newBotsNeeded,
        regionalTargets: countsObj(out.regionalTargets),
        regionalMissing: countsObj(out.regionalMissing),
        eligible: out.eligibleIndices.map((idx) => profiles[idx]),
        plannedSlots: out.plannedSlots.map((s) => ({ ...profiles[s.origIdx], starterRegion: s.starterRegion })),
        missing: out.missingSlots.map((s) => ({ ...profiles[s.origIdx], starterRegion: s.starterRegion }))
    };
}

module.exports = {
    isPlaying, snapshot, STARTER_REGIONS, waveLevelThreshold,
    nextWave, eligibleSpots, starterSlots, seedBatchSize, plan
};
