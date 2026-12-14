const Situations = require('../Situations');
const requireAddon = require('../../../NativeAddon').createRequiredLoader([
    'botSpotRiskSpotMarks',
    'botSpotRiskWithSpotMark',
    'botSpotRiskIsMarked',
    'botSpotRiskForget',
    'botSpotRiskMarksInSteps',
    'botSpotRiskRecordResolve',
    'botSpotRiskDeathPressure',
    'botSpotRiskRecoveryFor',
    'botSpotRiskRecordRecovery',
    'botSpotRiskRecordHunt',
    'botSpotRiskActiveBackoffs',
    'botSpotRiskBackoffForStates',
    'botSpotRiskExcludedSpotIds',
    'botSpotRiskExclusionVersion',
    'botSpotRiskWithBackoff'
]);

const MIN_DEATHS_AT_SPOT = 2;
const MIN_DEATH_RATE = 0.2;
const RISK_WINDOW_VERSION = 2;
const RISK_WINDOW_FIGHTS = 12;
const MAX_LOW_WIN_RATE = 0.25;
const BACKOFF_STEPS = 60;
const MAX_BACKOFF_STEPS = 360;
const MAX_BACKOFFS = 8;
const MAX_FAILED_HUNTS = 3;
const FAILED_HUNT_RECOVERY_WINS = 3;
const MAX_SPOT_MARKS = 8;
const OUTING = Object.freeze(['arrived_town', 'arrived_town:own', 'died', 'gear_changed', 'grade_changed']);
const LIFETIME = Object.freeze({
    contest_lost: OUTING,
    spot_unreachable: OUTING,
    spot_dangerous: Object.freeze([...OUTING, 'party_left'])
});

const strOrEmpty = (v) => (v ? String(v) : '');
const packSpotMarks = (stats) => (Array.isArray(stats?.spotMarks) && stats.spotMarks.length
    ? stats.spotMarks.map((e) => ({ rawSpotId: strOrEmpty(e?.spotId), reason: strOrEmpty(e?.reason) }))
    : []);
const packRisk = (risk) => (risk ? {
    spotId: strOrEmpty(risk.spotId),
    version: Number(risk.version || 0),
    enteredAt: risk.enteredAt ? Number(risk.enteredAt) : 0,
    enteredAtTruthy: Boolean(risk.enteredAt),
    deathsAtEntry: Number(risk.deathsAtEntry || 0),
    fightsAtEntry: Number(risk.fightsAtEntry || 0),
    winsAtEntry: Number(risk.winsAtEntry || 0),
    windowFights: Number(risk.windowFights || 0),
    windowWins: Number(risk.windowWins || 0),
    windowDeaths: Number(risk.windowDeaths || 0),
    recoveryWins: Number(risk.recoveryWins || 0),
    unrecoveredDeaths: risk.unrecoveredDeaths != null ? Number(risk.unrecoveredDeaths) : undefined,
    failedHuntRecoveryWins: Number(risk.failedHuntRecoveryWins || 0),
    failedHunts: Number(risk.failedHunts || 0),
    itemHunt: risk.itemHunt === true
} : undefined);
const packPressureRisk = (risk) => (risk ? {
    spotId: strOrEmpty(risk.spotId),
    version: Number(risk.version || 0),
    deathsAtEntry: Number(risk.deathsAtEntry || 0),
    fightsAtEntry: Number(risk.fightsAtEntry || 0),
    windowFights: Number(risk.windowFights || 0),
    windowWins: Number(risk.windowWins || 0),
    windowDeaths: Number(risk.windowDeaths || 0),
    unrecoveredDeaths: risk.unrecoveredDeaths != null ? Number(risk.unrecoveredDeaths) : undefined,
    failedHunts: Number(risk.failedHunts || 0),
    itemHunt: risk.itemHunt === true
} : undefined);
const packRiskState = (state) => ({
    spotId: strOrEmpty(state?.spotId),
    statsDeaths: Number(state?.stats?.deaths || 0),
    statsFightsResolved: Number(state?.stats?.fightsResolved || 0),
    spotRisk: packPressureRisk(state?.stats?.spotRisk)
});
const packFullRiskState = (state) => ({
    spotId: strOrEmpty(state?.spotId),
    statsDeaths: Number(state?.stats?.deaths || 0),
    statsFightsResolved: Number(state?.stats?.fightsResolved || 0),
    spotRisk: packRisk(state?.stats?.spotRisk)
});
const packMinBackoffs = (backoffs) => (Array.isArray(backoffs) && backoffs.length
    ? backoffs.map((e) => ({ spotId: strOrEmpty(e?.spotId), untilStep: e ? Number(e.untilStep) : NaN }))
    : []);
const packBackoffs = (backoffs) => (Array.isArray(backoffs) && backoffs.length
    ? backoffs.map((e) => ({
        spotId: strOrEmpty(e?.spotId),
        untilStep: e ? Number(e.untilStep) : NaN,
        startedAt: Number(e?.startedAt || 0),
        attempts: Number(e?.attempts || 1)
    }))
    : []);
const packPressureHolder = (state) => ({
    riskState: packRiskState(state),
    stepCountRaw: Number(state?.stats?.stepCount),
    backoffs: packMinBackoffs(state?.stats?.spotBackoffs)
});
const packHolderState = (state) => ({
    riskState: packRiskState(state),
    stepCountRaw: Number(state?.stats?.stepCount),
    backoffs: packMinBackoffs(state?.stats?.spotBackoffs),
    spotMarks: packSpotMarks(state?.stats)
});
const packRecoveryState = (state, full = false) => {
    const rec = state?.stats?.huntingRecovery;
    return {
        inParty: Boolean(state?.party?.partyId || state?.partyId),
        exp: Number(state?.exp || 0),
        expBeforeDeath: Number(state?.stats?.deathExperience?.expBeforeDeath || 0),
        hasHuntingRecovery: Boolean(rec),
        existingLevelPenalty: Number(rec?.levelPenalty || 0),
        existingCleanWins: Number(rec?.cleanWins || 0),
        existingResumeExp: Number(rec?.resumeExp || 0),
        riskState: full ? packFullRiskState(state) : packRiskState(state)
    };
};
const unpackSpotRisk = (w) => ({
    version: w.version,
    spotId: w.spotId ?? null,
    enteredAt: w.enteredAt,
    deathsAtEntry: w.deathsAtEntry,
    fightsAtEntry: w.fightsAtEntry,
    winsAtEntry: w.winsAtEntry,
    windowFights: w.windowFights,
    windowWins: w.windowWins,
    windowDeaths: w.windowDeaths,
    recoveryWins: w.recoveryWins,
    unrecoveredDeaths: w.unrecoveredDeaths,
    failedHuntRecoveryWins: w.failedHuntRecoveryWins,
    ...(w.itemHunt === true ? { itemHunt: true } : {}),
    failedHunts: w.failedHunts
});
const unpackRecovery = (state, mode, rec) => {
    if (mode === 'null') return null;
    if (mode === 'existing') return state.stats.huntingRecovery;
    if (mode === 'update_existing') return { ...state.stats.huntingRecovery, ...rec };
    return rec ?? null;
};

const stepCount = (state = {}) => Math.max(0, Number(state?.stats?.stepCount) || 0);
const markActive = (entry, state = {}) => Number(entry?.untilStep) > stepCount(state);

function recordResolve(previous = {}, sample = {}) {
    const prev = previous || {};
    const smp = sample || {};
    const res = requireAddon().botSpotRiskRecordResolve(packRisk(prev), {
        spotId: strOrEmpty(smp.spotId),
        timestamp: Number(smp.timestamp || Date.now()),
        totalDeaths: Number(smp.totalDeaths || 0),
        totalFights: Number(smp.totalFights || 0),
        totalWins: Number(smp.totalWins || 0),
        fights: Number(smp.fights || 0),
        wins: Number(smp.wins || 0),
        deaths: Number(smp.deaths || 0),
        failedHunts: Number(smp.failedHunts || 0),
        failedHuntsTruthy: Boolean(smp.failedHunts),
        itemHunt: smp.itemHunt === true
    });
    return res.frozen ? { ...prev } : unpackSpotRisk(res.window);
}

const deathPressure = (state = {}, spotId = state.spotId) => {
    if (!state?.stats?.spotRisk && Number(state?.stats?.deaths || 0) < MIN_DEATHS_AT_SPOT) return null;
    return requireAddon().botSpotRiskDeathPressure(packRiskState(state), strOrEmpty(spotId)) ?? null;
};

function recoveryFor(state = {}) {
    const res = requireAddon().botSpotRiskRecoveryFor(packRecoveryState(state));
    return res.useExisting ? state.stats.huntingRecovery : (res.recovery ?? null);
}

function recordRecovery(state, { deaths = 0, wins = 0, exp, expBeforeDeath, pressure } = {}) {
    const res = requireAddon().botSpotRiskRecordRecovery(packRecoveryState(state), {
        deathsTruthy: Boolean(deaths),
        wins: Number(wins ?? 0),
        exp: Number(exp),
        expOrBeforeDeath: Number(expBeforeDeath ?? state?.exp ?? 0),
        pressureTruthy: Boolean(pressure)
    });
    return unpackRecovery(state, res.mode, res.recovery);
}

function recordHunt(state = {}, sample = {}) {
    const stats = state.stats || {};
    if (state.party?.partyId || state.partyId) return { spotRisk: stats.spotRisk };
    const smp = sample || {};
    const res = requireAddon().botSpotRiskRecordHunt({
        recoveryState: packRecoveryState(state, true),
        stepCountRaw: Number(stats.stepCount),
        backoffs: packBackoffs(stats.spotBackoffs),
        statsFightsWon: Number(stats.fightsWon || 0)
    }, {
        spotId: strOrEmpty(smp.spotId),
        itemHunt: smp.itemHunt === true,
        timestamp: Number(smp.timestamp || Date.now()),
        fights: Number(smp.fights || 0),
        wins: Number(smp.wins || 0),
        deaths: Number(smp.deaths || 0),
        exp: Number(smp.exp),
        expBeforeDeathOrStateExp: Number(smp.expBeforeDeath ?? state.exp ?? 0)
    });
    const spotRisk = res.spotRiskFrozen ? { ...stats.spotRisk } : unpackSpotRisk(res.spotRisk);
    let spotBackoffs;
    if (res.backoffUpdate) {
        const upd = res.backoffUpdate;
        const next = {
            ...(res.newBackoffPressure || {}),
            spotId: upd.nextSpotId,
            reason: upd.nextReason,
            attempts: upd.nextAttempts,
            startedAt: upd.nextStartedAt,
            untilStep: upd.nextUntilStep
        };
        const rawBackoffs = Array.isArray(stats.spotBackoffs) ? stats.spotBackoffs : [];
        spotBackoffs = upd.ordered.map((item) => (item.isNew
            ? next
            : { ...rawBackoffs[item.origIdx], spotId: item.spotId, untilStep: item.untilStep }));
    }
    return {
        spotRisk,
        ...(spotBackoffs ? { spotBackoffs } : {}),
        huntingRecovery: unpackRecovery(state, res.recoveryMode, res.recovery)
    };
}

function marksInSteps(stats, now = Date.now(), counter = stepCount({ stats })) {
    if (!stats || typeof stats !== 'object') return stats;
    const addon = requireAddon();
    const numNow = Number(now), numCounter = Number(counter);
    for (const key of ['spotBackoffs', 'clanHuntBackoffs']) {
        const list = stats[key];
        if (!Array.isArray(list) || !list.length) continue;
        const res = addon.botSpotRiskMarksInSteps(list.map((entry) => ({
            isTruthy: Boolean(entry),
            hasUntil: Boolean(entry && entry.until !== undefined),
            hasUntilStep: Boolean(entry && entry.untilStep !== undefined),
            until: entry && entry.until !== undefined ? Number(entry.until) : NaN
        })), numNow, numCounter);
        if (res.changed) {
            stats[key] = res.items.map((item) => {
                const entry = list[item.origIdx];
                if (item.newUntilStep == null) return entry;
                const next = { ...entry, untilStep: item.newUntilStep };
                delete next.until;
                return next;
            });
        }
    }
    return stats;
}

function activeBackoffs(state = {}) {
    const raw = Array.isArray(state?.stats?.spotBackoffs) ? state.stats.spotBackoffs : [];
    if (!raw.length) return [];
    return requireAddon().botSpotRiskActiveBackoffs(Number(state.stats?.stepCount), packMinBackoffs(raw))
        .map((ref) => ({ ...raw[ref.origIdx], spotId: ref.spotId, untilStep: ref.untilStep }));
}

function backoffForStates(states = [], spotId, timestamp = Date.now()) {
    if (!states?.length || !spotId) return null;
    const list = states || [];
    const res = requireAddon().botSpotRiskBackoffForStates(list.map(packPressureHolder), strOrEmpty(spotId));
    if (res.kind === 'stored') {
        return { ...list[res.stateIdx].stats.spotBackoffs[res.entryIdx], spotId: res.spotId, untilStep: res.untilStep };
    }
    if (res.kind === 'pressure') {
        return { ...res.pressure, reason: res.pressure.reason || 'death_pressure', startedAt: timestamp, steps: BACKOFF_STEPS };
    }
    return null;
}

function spotMarks(stats) {
    if (!Array.isArray(stats?.spotMarks) || !stats.spotMarks.length) return [];
    return requireAddon().botSpotRiskSpotMarks(packSpotMarks(stats)).map((idx) => stats.spotMarks[idx]);
}

function withSpotMark(stats, spotId, reason = 'excluded', dropped = null) {
    const raw = Array.isArray(stats?.spotMarks) ? stats.spotMarks : [];
    const res = requireAddon().botSpotRiskWithSpotMark(packSpotMarks(stats), strOrEmpty(spotId), reason ? String(reason) : 'excluded');
    if (res.dropped) dropped?.();
    const out = res.keptIndices.map((idx) => raw[idx]);
    if (res.appended) out.push(res.appended);
    return out;
}

function isMarked(stats, spotId) {
    if (!Array.isArray(stats?.spotMarks) || !stats.spotMarks.length) return false;
    return requireAddon().botSpotRiskIsMarked(packSpotMarks(stats), String(spotId));
}

function forget(stats, name) {
    if (!Array.isArray(stats?.spotMarks) || !stats.spotMarks.length) return null;
    const kept = requireAddon().botSpotRiskForget(packSpotMarks(stats), String(name));
    return kept ? kept.map((idx) => stats.spotMarks[idx]) : null;
}

Situations.forgets('spot', [...new Set(Object.values(LIFETIME).flat())], (stats, name) => {
    const kept = forget(stats, name);
    return kept ? { spotMarks: kept, forgot: spotMarks(stats).length - kept.length } : {};
});

const excludedSpotIdsForStates = (states = []) => (
    !states?.length ? new Set() : new Set(requireAddon().botSpotRiskExcludedSpotIds(states.map(packHolderState)))
);
const exclusionVersion = (state = {}) => {
    const s = state?.stats;
    if (!s?.spotBackoffs?.length && !s?.spotMarks?.length && !s?.spotRisk && Number(s?.deaths || 0) < MIN_DEATHS_AT_SPOT) {
        return { revision: '', untilStep: Infinity };
    }
    return requireAddon().botSpotRiskExclusionVersion(packHolderState(state));
};

function withBackoff(state = {}, backoff = null, timestamp = Date.now()) {
    if (!backoff) return state;
    const raw = Array.isArray(state.stats?.spotBackoffs) ? state.stats.spotBackoffs : [];
    const res = requireAddon().botSpotRiskWithBackoff(
        Number(state.stats?.stepCount),
        packBackoffs(raw),
        strOrEmpty(backoff.spotId),
        backoff.startedAt ? Number(backoff.startedAt) : undefined,
        backoff.reason ? String(backoff.reason) : '',
        Number(timestamp)
    );
    if (!res) return state;
    const next = {
        ...backoff,
        spotId: res.nextSpotId,
        reason: res.nextReason,
        attempts: res.nextAttempts,
        startedAt: res.nextStartedAt,
        untilStep: res.nextUntilStep
    };
    delete next.until;
    delete next.steps;
    const spotBackoffs = res.ordered.map((item) => (item.isNew
        ? next
        : { ...raw[item.origIdx], spotId: item.spotId, untilStep: item.untilStep }));
    return { ...state, stats: { ...(state.stats || {}), spotBackoffs } };
}

module.exports = {
    MIN_DEATHS_AT_SPOT, MIN_DEATH_RATE, RISK_WINDOW_VERSION, RISK_WINDOW_FIGHTS,
    MAX_LOW_WIN_RATE, BACKOFF_STEPS, MAX_BACKOFF_STEPS, MAX_BACKOFFS, MAX_SPOT_MARKS,
    LIFETIME, spotMarks, forget, withSpotMark, isMarked, marksInSteps,
    MAX_FAILED_HUNTS, FAILED_HUNT_RECOVERY_WINS,
    recordResolve, recoveryFor, recordRecovery, recordHunt, deathPressure,
    activeBackoffs, backoffForStates, excludedSpotIdsForStates, exclusionVersion,
    stepCount, markActive, withBackoff
};
