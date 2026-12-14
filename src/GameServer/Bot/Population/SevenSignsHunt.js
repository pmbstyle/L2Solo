'use strict';

const Rules = require('../../Events/SevenSigns/Rules');
const Ground = require('../../Events/SevenSigns/Ground');
const Rewards = require('../Economy/SpotRewardExpectation');
const Drops = require('./BackgroundDropResolver');
const Experience = require('../../Progression/MobExperience');
const Rates = require('../../ProgressionRates');
const Roles = require('../AI/BotRoles');
const Match = require('../AI/BotTargetMatchup');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botSevenSignsHuntObjectiveKey',
    'botSevenSignsHuntForecast',
    'botSevenSignsHuntGain',
    'botSevenSignsHuntMeasured',
    'botSevenSignsHuntChoose',
    'botSevenSignsHuntFormationGate'
])();

const LEVELING = 'dungeon_leveling';
const numOrNaN = (v) => (v === undefined ? Number.NaN : Number(v));
const toSummaryRow = (r) => ({
    exp: numOrNaN(r?.exp), adena: numOrNaN(r?.adena), loot: numOrNaN(r?.loot),
    spoil: numOrNaN(r?.spoil), stones: numOrNaN(r?.stones), worstPull: Number(r?.worstPull || 0)
});

function request(state, spots, timestamp) {
    if (!spots?.length || !Ground.trainingPrice([state])
        || state.level >= invoke('GameServer/Progression/ProgressionCap').effectiveLevelCap()) return null;
    const Progress = require('./PartyProgressComparison');
    if (Progress.partyLean(state) > 1 && !Roles.isHealer(state) && !Roles.canBuff(state)) return null;
    if (!require('./PartyStay').joins(state, { now: timestamp })) return null;
    const excluded = require('./SpotRiskPolicy').excludedSpotIdsForStates([state], timestamp);
    const near = require('./SpotProfiles').spotsNearLevel(spots, state.level);
    const spot = near.find((s) => !s.raidBoss && Ground.sealFor(s) && !excluded.has(String(s.id))
        && Ground.verdict(Ground.sealFor(s), state) !== false
        && require('../AI/SpotService').isSuitable(s, state.level, { mode: 'party' }));
    if (!spot) return null;
    const widthRange = require('./BackgroundPartyComposition').DEFAULT_LEVEL_RANGE;
    return { priority: 'preferred', objectiveKey: addon.botSevenSignsHuntObjectiveKey(Number(state.level), Number(widthRange)),
        reason: LEVELING, spotId: spot.id, npcId: null, itemId: null, targetId: null };
}

function forecast(spot, members, timestamp, price, profiles) {
    if (!spot?.npcEntries?.length || spot.raidBoss || !price || members.length < 2) return null;
    profiles ||= Match.stateProfiles(members[0], { capacityStates: members, mode: 'party', buffed: true, timestamp });
    if (!profiles.length || !Match.spotMatchup(spot, profiles, { soloSafety: true }).eligible) return null;
    const admitted = Match.spotShares(profiles, spot, { soloSafety: true });
    if (!admitted) return null;
    const Resolver = require('./BackgroundResolver');
    const Cold = require('./ColdCombatProfile');
    const ColdRest = require('./ColdRest');
    const Formulas = invoke('GameServer/Formulas');
    const level = Math.max(...members.map((member) => member.level));
    const entries = new Map(spot.npcEntries.map((entry) => [Number(entry.selfId), entry]));
    const owners = profiles.filter((p) => !p.servitor);
    const spoiler = members.find((member) => Roles.isSpoiler(member));
    const skill = spoiler && Rewards.spoilSkillLevel(spoiler);
    const rows = [];
    for (const row of Rewards.huntEntries(spot, level)) {
        const entry = entries.get(row.npcId);
        if (!admitted.get(entry) || !row.target) continue;
        const pulls = [];
        let weight = 0;
        for (const [size, part] of Match.speciesPulls(profiles, entry, { soloSafety: true }).allowed) {
            const trial = Match.pullVerdict(profiles, row.target, size);
            if (!(trial.fightSeconds > 0)) continue;
            weight += row.count * part * size;
            pulls.push({ size: Number(size), part: Number(part), fightSeconds: Number(trial.fightSeconds), seconds: Number(trial.seconds) });
        }
        if (!weight) continue;
        const base = Drops.progressionForFight({ spot, npcSelfId: row.npcId, rng: () => 0 });
        rows.push({
            count: Number(row.count), pulls, expReward: Number(Experience.rewards(base.exp, base.sp, level, row.level).exp),
            adena: Number(row.adena), dropValue: Number(row.drop), stoneSale: Number(row.stoneSale), stones: Number(row.stones),
            spoilValue: skill ? Number(row.spoil) : 0,
            spoilChance: skill ? Number(Formulas.spoilSuccessChance({ skillId: 254, skillLevel: skill, attackerLevel: spoiler.level, targetLevel: row.level })) : 0
        });
    }
    if (!rows.length) return null;
    const density = Resolver.admittedDensity(spot, admitted);
    const walkSeconds = Math.min(...owners.map((p) => Resolver.soloWalkMs(density, p.runSpd || 120, spot.spawnArea || undefined, Cold.attackReach(p)))) / 1000;
    const cap = Resolver.soloShareMobs(spot, 3600000, 1, admitted);
    const healerMode = members.some((m) => Roles.isHealer(m)) ? 0 : members.some((m) => Roles.isHealingBuffer(m)) ? 1 : 2;
    const out = addon.botSevenSignsHuntForecast({
        owners: owners.map((p, i) => ({ maxHp: Number(p.maxHp), regenHp: Number(ColdRest.coldRestRegenPerTick(members[i], { profile: p, timestamp }).hp) })),
        rows, shots: profiles.filter((p) => p.shot).map((p) => ({
            characterId: Number(p.characterId), perAction: Number(p.shot.perAction), normalAttackMs: Number(Cold.normalAttackMs(p))
        })),
        tickSeconds: Formulas.REGEN_TICK_MS / 1000, priceExchange: numOrNaN(price.exchange), walkSeconds,
        cap: cap === null || cap === undefined ? undefined : Number(cap), healerMode, rateExp: Number(Rates.profile().exp)
    });
    if (!out) return null;
    return { kills: out.kills, worstPull: out.worstPull, exp: out.exp, adena: out.adena, loot: out.loot,
        spoil: out.spoil, stones: out.stones, shots: new Map(out.shots.map((s) => [s.characterId, s.perHour])) };
}

const gain = (candidate, field, price) => addon.botSevenSignsHuntGain(toSummaryRow(candidate), toSummaryRow(field), numOrNaN(price?.interest));

function measured(spot, members, timestamp) {
    if (!spot) return null;
    const key = require('./PartyProgressComparison').rosterKey(members);
    const samples = members.map((m) => require('../AI/BotHuntEfficiency').sampledRows(m, timestamp, 'party')
        .find((r) => r.spotId === spot.id && r.partyRoster === key));
    if (samples.some((s) => !s)) return null;
    const math = require('../../Actor/PartyRewardMath');
    return addon.botSevenSignsHuntMeasured(
        samples.map((s) => ({ exp: Number(s.exp || 0), adena: Number(s.adena || 0), loot: Number(s.loot || 0), cycleMs: Number(s.cycleMs) })),
        Number(math.partyBonus(math.validMemberIndexes(members.map((m) => m.level)).length))
    );
}

function choose(leader, field, spots, options, price = Ground.price(options.capacityStates)) {
    const { capacityStates: members, timestamp, excludedSpotIds } = options;
    if (!price || members.length < 2 || !spots?.length || field?.raidBoss) return null;
    const Routes = require('../AI/LevelingRoutes');
    const Service = require('../AI/SpotService');
    const level = Routes.targetLevelForState(leader, options);
    const candidates = require('./SpotProfiles').spotsNearLevel(spots, level)
        .filter((s) => Ground.sealFor(s) && !excludedSpotIds?.has(String(s.id))
            && Service.isSuitable(s, level, options) && Routes.groundVerdict(s, leader, options).allowed
            && !require('../Situations').outleveledSpot(s.id, level));
    if (!candidates.length) return null;
    const profiles = Match.stateProfiles(leader, { ...options, buffed: true });
    const estimate = (spot) => forecast(spot, members, timestamp, price, profiles);
    const baseline = estimate(field);
    const lived = measured(field, members, timestamp);
    const valid = [];
    const candRows = [];
    for (const spot of candidates) {
        const row = estimate(spot);
        if (!row) continue;
        candRows.push({ index: valid.length, isGnosis: Ground.sealFor(spot) === Rules.GNOSIS, forecast: toSummaryRow(row) });
        valid.push(spot);
    }
    const idx = addon.botSevenSignsHuntChoose({
        baseline: baseline ? toSummaryRow(baseline) : undefined,
        lived: lived ? toSummaryRow(lived) : undefined,
        candidates: candRows, training: Boolean(options.training),
        hasCasterSupport: members.some((m) => Roles.isPartyCasterSupport(m)), priceInterest: numOrNaN(price.interest)
    });
    return idx === undefined || idx === null ? null : valid[idx];
}

function formation(members, requested, spots, timestamp) {
    const training = requested?.reason === LEVELING;
    if (requested?.priority !== 'preferred'
        || (!training && !['party_progress', 'no_solo_ground'].includes(requested.reason))) return null;
    if (training && !addon.botSevenSignsHuntFormationGate(requested.priority, requested.reason, members.map((m) => ({
        isPartyCasterSupport: Roles.isPartyCasterSupport(m), isTank: Roles.isTank(m),
        isMage: Roles.isRole(m, 'mage'), isArcher: Roles.isRole(m, 'archer'), isHealer: Roles.isHealer(m)
    })))) return null;
    const price = training ? Ground.trainingPrice(members) : Ground.price(members);
    if (!price) return null;
    const leader = require('./BackgroundPartyComposition').chooseLeader(members);
    const field = training ? null : require('../AI/SpotIndex').spotById(spots, requested.spotId);
    if (!leader || (!training && (!field || Ground.sealFor(field)))) return null;
    return choose(leader, field, spots, { mode: 'party', training, timestamp, capacityStates: members,
        excludedSpotIds: require('./SpotRiskPolicy').excludedSpotIdsForStates(members, timestamp) }, price);
}

module.exports = { LEVELING, request, choose, forecast, gain, formation };
