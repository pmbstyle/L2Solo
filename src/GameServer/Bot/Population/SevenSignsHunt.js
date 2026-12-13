'use strict';

// The solo tables deliberately omit party-only ground. Compare *both*
// alternatives with the same party kit and admitted spawn mix instead.
const Rules = require('../../Events/SevenSigns/Rules');
const Ground = require('../../Events/SevenSigns/Ground');
const Rewards = require('../Economy/SpotRewardExpectation');
const Drops = require('./BackgroundDropResolver');
const Experience = require('../../Progression/MobExperience');
const Rates = require('../../ProgressionRates');
const Roles = require('../AI/BotRoles');
const Match = require('../AI/BotTargetMatchup');

const LEVELING = 'dungeon_leveling';

// Seek a level band, not a specific spawn or a solo earning spot. The
// rendezvous only advertises access. Pick a safe room with the actual kit.
function request(state, spots, timestamp) {
    if (!spots?.length || !Ground.trainingPrice([state])
        || state.level >= invoke('GameServer/Progression/ProgressionCap').effectiveLevelCap()) return null;
    const Progress = require('./PartyProgressComparison');
    if (Progress.partyLean(state) > 1 && !Roles.isHealer(state) && !Roles.canBuff(state)) return null;
    if (!require('./PartyStay').joins(state, { now: timestamp })) return null;
    const excluded = require('./SpotRiskPolicy').excludedSpotIdsForStates([state], timestamp);
    const near = require('./SpotProfiles').spotsNearLevel(spots, state.level);
    const spot = near.find(s => !s.raidBoss && Ground.sealFor(s) && !excluded.has(String(s.id))
        && Ground.verdict(Ground.sealFor(s), state) !== false
        && require('../AI/SpotService').isSuitable(s, state.level, { mode: 'party' }));
    if (!spot) return null;
    const width = require('./BackgroundPartyComposition').DEFAULT_LEVEL_RANGE + 1;
    return { priority: 'preferred', objectiveKey: 'dungeon:' + Math.floor(state.level / width),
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
    const level = Math.max(...members.map(member => member.level));
    const entries = new Map(spot.npcEntries.map(entry => [Number(entry.selfId), entry]));
    const owners = profiles.filter(p => !p.servitor);
    // HP spent per pull is approximated by fight time / time the side
    // survives. Price that fraction of a bar at the party's seated regen.
    const tick = invoke('GameServer/Formulas').REGEN_TICK_MS / 1000;
    const refill = owners.reduce((sum, profile, i) => {
        const regen = require('./ColdRest').coldRestRegenPerTick(members[i], { profile, timestamp });
        return sum + (regen.hp > 0 ? profile.maxHp * tick / regen.hp : 0);
    }, 0) / owners.length;
    const spoiler = members.find(member => require('../AI/BotRoles').isSpoiler(member));
    const skill = spoiler && Rewards.spoilSkillLevel(spoiler);
    let worstPull = 0;
    let total = 0, pulls = 0, fight = 0, recovery = 0, exp = 0, adena = 0, loot = 0, stones = 0, spoil = 0;
    for (const row of Rewards.huntEntries(spot, level)) {
        const entry = entries.get(row.npcId);
        if (!admitted.get(entry) || !row.target) continue;
        let weight = 0;
        for (const [size, part] of Match.speciesPulls(profiles, entry, { soloSafety: true }).allowed) {
            const trial = Match.pullVerdict(profiles, row.target, size);
            if (!(trial.fightSeconds > 0)) continue;
            worstPull = Math.max(worstPull, trial.fightSeconds / trial.seconds);
            const frequency = row.count * part;
            pulls += frequency;
            weight += frequency * size;
            fight += frequency * trial.fightSeconds;
            recovery += frequency * refill * trial.fightSeconds / trial.seconds;
        }
        if (!weight) continue;
        const base = Drops.progressionForFight({ spot, npcSelfId: row.npcId, rng: () => 0 });
        exp += weight * Experience.rewards(base.exp, base.sp, level, row.level).exp;
        total += weight;
        adena += weight * row.adena;
        loot += weight * (row.drop - row.stoneSale + row.stones * price.exchange);
        stones += weight * row.stones;
        if (skill) spoil += weight * row.spoil * invoke('GameServer/Formulas').spoilSuccessChance({
            skillId: 254, skillLevel: skill, attackerLevel: spoiler.level, targetLevel: row.level });
    }
    if (!total) return null;
    const density = Resolver.admittedDensity(spot, admitted);
    const walk = Math.min(...owners.map(p =>
        Resolver.soloWalkMs(density, p.runSpd || 120, spot.spawnArea || undefined, Cold.attackReach(p)))) / 1000;
    const cap = Resolver.soloShareMobs(spot, 3600000, 1, admitted);
    // Recovery overlaps fighting and walking. Use one clock for the pull.
    // An active healer restores HP during combat. As for ordinary party
    // forecasts, don't charge the group a second full bar of seated HP regen.
    const rest = members.some(m => Roles.isHealer(m)) ? 0
        : members.some(m => Roles.isHealingBuffer(m)) ? recovery / 2 : recovery;
    const kills = Math.min(cap ?? Infinity, 3600 * total / Math.max(walk * pulls + fight, rest));
    if (!(kills > 0)) return null;
    const perHour = kills / total;
    const shots = new Map(profiles.filter(p => p.shot).map(p => [p.characterId,
        fight * perHour * p.shot.perAction * 1000 / Math.max(1, Cold.normalAttackMs(p))]));
    return { kills, worstPull, exp: exp * Rates.profile().exp * perHour, adena: adena * perHour,
        loot: loot * perHour, spoil: spoil * perHour, stones: stones * perHour, shots };
}

// Relative gains keep XP and adena comparable at every rate preset. Give XP
// three parts to two for income. A clan seeking Strife can break a close tie
// in favour of points. That preference never credits the economic forecast.
function gain(candidate, field, price) {
    const delta = (a, b) => (a - b) / Math.max(1, a + b);
    const income = row => row.adena + row.loot + row.spoil;
    return 0.6 * delta(candidate.exp, field.exp) + 0.4 * delta(income(candidate), income(field))
        + (candidate.stones > 0 ? 0.05 * price.interest : 0);
}

// A party that already hunted this ground knows its pace including rests.
// Use only complete samples for this exact roster, in pre-bonus XP units.
function measured(spot, members, timestamp) {
    if (!spot) return null;
    const Progress = require('./PartyProgressComparison');
    const key = Progress.rosterKey(members);
    const samples = members.map(m => require('../AI/BotHuntEfficiency').sampledRows(m, timestamp, 'party')
        .find(r => r.spotId === spot.id && r.partyRoster === key));
    if (samples.some(s => !s)) return null;
    const sum = field => samples.reduce((n, s) => n + (s[field] || 0) * 3600000 / s.cycleMs, 0);
    const math = require('../../Actor/PartyRewardMath');
    return { exp: sum('exp') / math.partyBonus(math.validMemberIndexes(members.map(m => m.level)).length),
        adena: sum('adena'), loot: sum('loot'), spoil: 0 };
}

function choose(leader, field, spots, options, price = Ground.price(options.capacityStates)) {
    const { capacityStates: members, timestamp, excludedSpotIds } = options;
    if (!price || members.length < 2 || !spots?.length || field?.raidBoss) return null;
    const Routes = require('../AI/LevelingRoutes');
    const Service = require('../AI/SpotService');
    const level = Routes.targetLevelForState(leader, options);
    const candidates = require('./SpotProfiles').spotsNearLevel(spots, level)
        .filter(s => Ground.sealFor(s) && !excludedSpotIds?.has(String(s.id))
            && Service.isSuitable(s, level, options) && Routes.groundVerdict(s, leader, options).allowed
            && !require('../Situations').outleveledSpot(s.id, level));
    if (!candidates.length) return null;
    const profiles = Match.stateProfiles(leader, { ...options, buffed: true });
    const estimate = spot => forecast(spot, members, timestamp, price, profiles);
    const baseline = estimate(field);
    const lived = measured(field, members, timestamp);
    // A few quiet rounds (a crowded camp, or a rest) should not displace
    // a profitable field. Blend the observed and projected hourly rates.
    if (baseline && lived) {
        baseline.exp = (baseline.exp + lived.exp) / 2;
        baseline.adena = (baseline.adena + lived.adena) / 2;
        baseline.loot = (baseline.loot + lived.loot) / 2;
        baseline.spoil /= 2;
    }
    let best = null, score = 0, catacomb = null, catacombExp = 0;
    for (const spot of candidates) {
        const row = estimate(spot);
        if (!row) continue;
        // Without healing support, leave at least a quarter of the
        // party's endurance for aggro spikes on the hardest admitted pull.
        if (options.training && row.worstPull > 0.75 && !members.some(m => Roles.isPartyCasterSupport(m))) continue;
        const value = baseline ? gain(row, baseline, price) : row.exp;
        if (options.training && Ground.sealFor(spot) === Rules.GNOSIS
            && row.exp > catacombExp) { catacomb = spot; catacombExp = row.exp; }
        if (value > score) { best = spot; score = value; }
    }
    // Prefer catacombs at comparable XP. A clearly faster necropolis still wins.
    return catacomb && catacombExp >= score * 0.9 ? catacomb : best;
}

// Use the actual roster that answered the LFP. A solo reference partner
// has neither a faction nor the kit of the player who will join.
function formation(members, requested, spots, timestamp) {
    const training = requested?.reason === LEVELING;
    if (requested?.priority !== 'preferred'
        || !training && !['party_progress', 'no_solo_ground'].includes(requested.reason)) return null;
    // A second tank or buffer is no substitute for killing power.
    // A party without healing needs a full damage line for long pulls.
    if (training) {
        const attackers = members.filter(m => !Roles.isPartyCasterSupport(m) && !Roles.isTank(m));
        const front = members.some(m => Roles.isTank(m)
            || !Roles.isPartyCasterSupport(m) && !Roles.isRole(m, 'mage') && !Roles.isRole(m, 'archer'));
        if (!front && !members.some(m => Roles.isHealer(m))) return null;
        if (attackers.length < Math.min(2, members.length - 1)
            || members.length < 4 && !members.some(m => Roles.isHealer(m))) return null;
    }
    const price = training ? Ground.trainingPrice(members) : Ground.price(members);
    if (!price) return null;
    const leader = require('./BackgroundPartyComposition').chooseLeader(members);
    const field = training ? null : require('../AI/SpotIndex').spotById(spots, requested.spotId);
    if (!leader || !training && (!field || Ground.sealFor(field))) return null;
    return choose(leader, field, spots, { mode: 'party', training, timestamp, capacityStates: members,
        excludedSpotIds: require('./SpotRiskPolicy').excludedSpotIdsForStates(members, timestamp) }, price);
}

module.exports = { LEVELING, request, choose, forecast, gain, formation };
