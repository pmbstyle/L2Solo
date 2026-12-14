'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiSpotIsSoloMode',
    'botAiSpotExplicitClanRaidSpot',
    'botAiSpotRankSelect',
    'botAiSpotBandFallback',
    'botAiSpotEasierFallback',
    'botAiSpotBestLevelingFallback'
])();
const SpotIndex = invoke('GameServer/Bot/AI/SpotIndex');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const TendencyRoll = invoke('GameServer/Bot/AI/TendencyRoll');
const Diagnostics = require('../Economy/EconomyDiagnostics');

const HABIT_BAND = 0.12;
const EASIER_CHECKS = 128;
const EASIER_LINEAR_CHECKS = 48;

const noteHabit = () => invoke('GameServer/Bot/Situations').note('spot:habit:other');
const noteRepelled = () => invoke('GameServer/Bot/Situations').note('spot:repelled');
const noteCapped = () => invoke('GameServer/Bot/Situations').note('spot:search:capped');
const solo = (state, mode) => addon.botAiSpotIsSoloMode(LevelingRoutes.modeForState(state, { mode }));
const spotOfCandidate = (candidate) => candidate.spot;
const spotIdOf = (spot) => spot.id;

function spotGroupIds(entries, idOf) {
    const groups = new Uint32Array(entries.length), ids = new Map();
    for (let i = 0; i < entries.length; i++) {
        const key = idOf(entries[i].spot);
        let group = ids.get(key);
        if (group === undefined) ids.set(key, group = ids.size);
        groups[i] = group;
    }
    return groups;
}

function rank(state, goal, { excluded = null, repelled = null, allowed = null, maxChecks = Infinity, verdicts = new Map(),
    habit = undefined, mode = undefined, count = false, countCapped = count, preferred = null } = {}) {
    const spotOf = goal.spot || spotOfCandidate, idOf = goal.id || spotIdOf;
    const hasExcluded = Boolean(excluded && (excluded.size === undefined || excluded.size > 0));
    const fits = goal.fits, sorted = !!goal.sorted, valueFn = goal.value, allowRaid = !!goal.raid;
    const entries = [];
    for (const candidate of goal.candidates || []) {
        const spot = spotOf(candidate);
        if (!spot || (spot.raidBoss === true && !allowRaid)) continue;
        if (hasExcluded) {
            const spotId = idOf(spot);
            if (excluded.has(String(spotId)) || excluded.has(spotId)) continue;
        }
        if (fits && !fits(candidate, spot)) continue;
        if (repelled && repelled(idOf(spot))) { noteRepelled(); continue; }
        let value = NaN;
        if (!sorted) {
            value = Number(valueFn(candidate, spot));
            if (!(value > 0)) continue;
        }
        entries.push({ candidate, spot, value });
    }
    if (!sorted && entries.length > 1) {
        const tie = goal.tie;
        entries.sort(tie ? (a, b) => (b.value - a.value) || tie(a.candidate, b.candidate) : (a, b) => b.value - a.value);
    }
    const ranked = entries.map((e) => e.candidate);
    let spotsMap = null, valuesMap = null, checkedSpots = null;
    const ensureSpots = () => (spotsMap ||= new Map(entries.map((e) => [e.candidate, e.spot])));
    const ask = (candidate, spot) => {
        let passed = verdicts.get(candidate);
        if (passed === undefined) verdicts.set(candidate, passed = !allowed || !!allowed(candidate, spot));
        return passed;
    };
    const sel = addon.botAiSpotRankSelect(
        spotGroupIds(entries, idOf), Float64Array.from(entries, (e) => e.value), sorted, Number(maxChecks),
        Boolean(habit ?? solo(state, mode)), Boolean(preferred),
        (i) => ask(entries[i].candidate, entries[i].spot),
        (i) => verdicts.get(entries[i].candidate) === false,
        sorted ? (i) => Number(valueFn(entries[i].candidate, entries[i].spot)) : null,
        (i) => Number(TendencyRoll.roll('spot_habit', state?.characterId, idOf(entries[i].spot))),
        preferred ? (i) => Boolean(preferred(entries[i].spot)) : null
    );
    if (sel.capped && countCapped) noteCapped();
    if (sel.usedHabit && count) noteHabit();
    return {
        pick: sel.pickIdx == null ? null : entries[sel.pickIdx].candidate,
        best: sel.bestIdx == null ? null : entries[sel.bestIdx].candidate,
        ranked, verdict: (c) => ask(c, ensureSpots().get(c)), capped: sel.capped, idOf,
        get checkedSpots() {
            if (!checkedSpots) {
                checkedSpots = new Set();
                for (let i = 0; i < sel.checkedLimit; i++) checkedSpots.add(idOf(entries[i].spot));
            }
            return checkedSpots;
        },
        get spots() { return ensureSpots(); },
        get values() { return (valuesMap ||= sorted ? new Map() : new Map(entries.map((e) => [e.candidate, e.value]))); }
    };
}

function bandFallback(state, first, { allowed = null, budget = 32, habit = undefined, mode = undefined, count = false, preferred = null } = {}) {
    const idOf = first.idOf || spotIdOf, spotOf = (c) => first.spots?.get(c) || c.spot;
    const valueOf = (c) => (first.values?.has(c) ? first.values.get(c) : Number(c.score ?? c.value ?? 0));
    const seen = new Set(first.checkedSpots || []), unchecked = [];
    for (const candidate of first.ranked || []) {
        const spot = spotOf(candidate);
        if (!spot) continue;
        const key = idOf(spot);
        if (!seen.has(key)) { seen.add(key); unchecked.push({ candidate, spot, value: valueOf(candidate) }); }
    }
    if (!unchecked.length) return { pick: null, best: null, capped: false };
    const sel = addon.botAiSpotBandFallback(
        Float64Array.from(unchecked, (u) => Number(u.spot.avgLevel || u.spot.minLevel) || 0),
        Float64Array.from(unchecked, (u) => u.value),
        Number(budget), Boolean(habit ?? solo(state, mode)), Boolean(preferred),
        (i) => !allowed || !!allowed(unchecked[i].candidate, unchecked[i].spot),
        (i) => Number(TendencyRoll.roll('spot_habit', state?.characterId, idOf(unchecked[i].spot))),
        preferred ? (i) => Boolean(preferred(unchecked[i].spot)) : null
    );
    if (sel.usedHabit && count) noteHabit();
    return { pick: sel.pickIdx == null ? null : unchecked[sel.pickIdx].candidate,
        best: sel.bestIdx == null ? null : unchecked[sel.bestIdx].candidate, capped: sel.capped };
}

const explicitClanRaidSpot = (state = {}, profile = null) => profile?.raidBoss === true && addon.botAiSpotExplicitClanRaidSpot(
    String(profile.id || ''), state.stats?.clanPartyObjective?.sourceKind, state.stats?.clanPartyObjective?.clanOperation,
    String(state.stats?.clanPartyObjective?.spotId || ''), state.stats?.equipmentPlan?.next?.sourceKind,
    String(state.stats?.equipmentPlan?.next?.spotId || ''),
    () => invoke('GameServer/Bot/AI/GearAcquisitionPlanner').isClanOwnedPlan(state.stats?.equipmentPlan)
);

function easierGround(state, { profiles, targetLevel, excluded, survives, accept = null, value = null, allowed, mode, count = false, countCapped = count, onCapped = null }) {
    const Spots = invoke('GameServer/Bot/Population/SpotProfiles');
    const lower = Spots.lowerSpots(profiles, targetLevel)
        .filter((spot) => survives(spot) && !excluded.has(String(spot.id)) && (!accept || accept(spot)))
        .map((spot) => ({ spot, value: value?.(spot)?.valueHours ?? -Infinity }))
        .sort((a, b) => b.value - a.value || Math.abs(a.spot.avgLevel - targetLevel) - Math.abs(b.spot.avgLevel - targetLevel)
            || b.spot.density - a.spot.density || String(a.spot.id).localeCompare(String(b.spot.id)));
    const verdicts = new Map(), first = rank(state, { candidates: lower, sorted: true, value: (c) => c.value },
        { excluded, allowed: (_c, spot) => allowed(spot), maxChecks: EASIER_LINEAR_CHECKS, verdicts, mode, count: false });
    if (first.pick) { if (count && first.pick !== first.best) noteHabit(); return first.pick; }
    if (first.ranked.length <= EASIER_LINEAR_CHECKS) return null;
    const rest = first.ranked.slice(EASIER_LINEAR_CHECKS);
    const sel = addon.botAiSpotEasierFallback(
        Float64Array.from(rest, (e) => Math.floor(Number(e.spot.avgLevel) || 0)), Float64Array.from(rest, (e) => e.value),
        EASIER_CHECKS - Math.min(EASIER_LINEAR_CHECKS, first.ranked.length), solo(state, mode),
        (i) => { const e = rest[i]; let p = verdicts.get(e); if (p === undefined) verdicts.set(e, p = !!allowed(e.spot)); return p; },
        (i) => verdicts.get(rest[i]) === false,
        (i) => Number(TendencyRoll.roll('spot_habit', state?.characterId, rest[i].spot.id))
    );
    if (sel.capped) { if (countCapped) noteCapped(); else onCapped?.(); }
    if (sel.usedHabit && count) noteHabit();
    return sel.pickIdx == null ? null : rest[sel.pickIdx];
}

function leveling(state, options = {}) {
    const Spots = invoke('GameServer/Bot/Population/SpotProfiles');
    const profiles = options.profiles || [], excluded = options.excludedSpotIds || new Set(), current = options.currentSpot || null;
    const targetLevel = LevelingRoutes.targetLevelForState(state, options), soloSearch = solo(state, options.mode);
    const starter = Spots.isProtectedStarterCohort(state), currentMatch = current ? LevelingRoutes.scoreSpot(current, state, options) : null;
    const homeAllowed = LevelingRoutes.spotAllowedReaderFor(state, options);
    const foreign = (p) => LevelingRoutes.localityPenaltyForSpot(p, state, { level: targetLevel }, LevelingRoutes.tagsForSpot(p)) > 0;
    const suitable = (p) => SpotService.isSuitable(p, targetLevel, options);
    const localityRelocate = current && currentMatch.localityPenalty > 0
        && Spots.spotsNearLevel(profiles, targetLevel).some((p) => p.id !== current.id && !excluded.has(String(p.id)) && !foreign(p) && homeAllowed(p));
    const mustRelocate = !!current && (localityRelocate || (current.raidBoss === true && !explicitClanRaidSpot(state, current))
        || currentMatch.targetMatchup?.eligible === false || currentMatch.huntingGround?.allowed === false || excluded.has(String(current.id)));
    const kept = () => LevelingRoutes.decorateSpot(current, currentMatch), isCurrent = (spot) => !!current && spot?.id === current.id;
    if (current && !mustRelocate && (starter || suitable(current))) return kept();
    const withRoute = (spot) => LevelingRoutes.decorateSpot(spot, LevelingRoutes.routeMatchFor(spot, state, options));
    const list = options.list || invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').spotList(state);
    const verdicts = new Map(), allowed = (spot) => {
        let passed = verdicts.get(spot);
        if (passed === undefined) verdicts.set(spot, passed = homeAllowed(spot));
        return passed;
    };
    const ctx = { excluded, repelled: options.repelled || null, allowed: (_c, spot) => allowed(spot), habit: soloSearch,
        mode: options.mode, count: options.countHabit === true, preferred: soloSearch && require('../Economy/BotSoulCrystal').spotPreference(state) };
    for (const shots of [true, false]) {
        const candidates = list.values(shots, targetLevel).map((row) => ({ spot: SpotIndex.spotById(profiles, row.spotId), value: row.value }));
        const goal = (fits) => ({ candidates, sorted: true, value: (c) => c.value,
            fits: (_c, spot) => !foreign(spot) && !(mustRelocate && isCurrent(spot)) && fits(spot) });
        const fitting = rank(state, goal(suitable), ctx).pick;
        if (fitting) { Diagnostics.count('spot_list', 'pick', 'suitable'); return withRoute(fitting.spot); }
        const listed = rank(state, goal(() => true), { ...ctx, count: false }), any = listed.pick;
        if (!any) continue;
        if (soloSearch && current && !mustRelocate && !foreign(current) && candidates.some((c) => isCurrent(c.spot)) && allowed(current)) {
            Diagnostics.count('spot_list', 'pick', 'current');
            return kept();
        }
        Diagnostics.count('spot_list', 'pick', 'allowed');
        if (ctx.count && any !== listed.best) noteHabit();
        return withRoute(any.spot);
    }
    const candidates = Spots.spotsNearLevel(profiles, targetLevel).filter((p) => !excluded.has(String(p.id)) && allowed(p));
    const relocation = mustRelocate ? candidates.filter((p) => p.id !== current.id) : candidates;
    let routeCandidates = relocation.length ? relocation : candidates, fitting = routeCandidates.filter(suitable);
    if (soloSearch && !fitting.length && current && !mustRelocate && routeCandidates.some((p) => p.id === current.id)) {
        Diagnostics.count('spot_list', 'pick', 'current');
        return kept();
    }
    if (!routeCandidates.length && soloSearch) {
        const recoveryAllowed = LevelingRoutes.spotAllowedReaderFor({ ...state, stats: { ...state.stats, equipmentPlan: null } }, options);
        const easier = easierGround(state, { profiles, targetLevel, excluded, mode: options.mode, count: ctx.count,
            survives: invoke('GameServer/Bot/AI/BotTargetMatchup').soloSpotUpperBound(options.matchupProfiles),
            value: options.spotEconomics, allowed: recoveryAllowed });
        routeCandidates = easier ? [easier.spot] : [];
        fitting = [];
        Diagnostics.count('spot_list', 'pick', routeCandidates.length ? 'recovery' : 'none');
    } else {
        Diagnostics.count('spot_list', 'pick', routeCandidates.length ? 'near_level' : 'none');
    }
    const pool = fitting.length ? fitting : routeCandidates;
    const bestIdx = addon.botAiSpotBestLevelingFallback(
        pool.map((p) => foreign(p)), Float64Array.from(pool, (p) => Number(p.avgLevel)),
        Float64Array.from(pool, (p) => Number(p.density)), Number(targetLevel)
    );
    return bestIdx == null ? null : withRoute(pool[bestIdx]);
}

module.exports = { rank, bandFallback, leveling, easierGround, explicitClanRaidSpot, HABIT_BAND };
