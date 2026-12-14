const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRaidFailureHpRatio', 'clanRaidFailureDecision', 'clanRaidFailureLatestIndices', 'clanRaidFailureBlockedSpots'
]);
const MAX_REMAINING_HP_RATIO = 0.30;
const MAX_CONSECUTIVE_FAILURES = 2;

const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };
const bossTemplateId = (v = {}) => num(v.bossTemplateId || v.raidBossTemplateId || v.npcId);
const encHp = (e = {}) => {
    const exp = e.remainingHpRatio === undefined ? undefined : Number(e.remainingHpRatio);
    const hp = Math.max(0, num(e.hp));
    return [exp, hp, num(e.maxHp || e.encounter?.mob?.maxHp, hp || 1)];
};

const remainingHpRatio = (encounter = {}) => loadNative().clanRaidFailureHpRatio(...encHp(encounter));
const decision = (previous = null, encounter = {}) => loadNative().clanRaidFailureDecision(
    bossTemplateId(previous || {}), num(previous?.consecutiveFailures), bossTemplateId(encounter), ...encHp(encounter)
);

function collect(state, goals) {
    const rows = [];
    for (const goal of [state?.goal, state?.productionGoal, ...goals]) if (goal?.raidFailure) rows.push(goal.raidFailure);
    for (const failure of Object.values(state?.raidFailures || {})) if (failure) rows.push(failure);
    return rows;
}

function memory(state = {}, ...goals) {
    const rows = collect(state, goals);
    const out = {};
    for (const { bossId, index } of loadNative().clanRaidFailureLatestIndices(
        Float64Array.from(rows, (f) => bossTemplateId(f)), Float64Array.from(rows, (f) => num(f.failedAt))
    )) out[bossId] = { ...rows[index] };
    return out;
}

function blockedSpotIds(goal = {}, state = {}) {
    const rows = collect(state, [goal]);
    return new Set(loadNative().clanRaidFailureBlockedSpots(
        Float64Array.from(rows, (f) => bossTemplateId(f)),
        Float64Array.from(rows, (f) => num(f.failedAt)),
        rows.map((f) => f.retryAllowed !== false)
    ));
}

const carriedFailure = (previousGoal = null, ...rest) =>
    rest[1] && previousGoal?.raidFailure ? { ...previousGoal.raidFailure } : null;

module.exports = { MAX_REMAINING_HP_RATIO, MAX_CONSECUTIVE_FAILURES, bossTemplateId, remainingHpRatio, decision, memory, blockedSpotIds, carriedFailure };
