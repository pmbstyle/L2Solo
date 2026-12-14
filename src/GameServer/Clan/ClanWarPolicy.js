'use strict';
const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanWarThreshold', 'clanWarGrievance', 'clanWarAccepts', 'clanWarCeasefires',
    'clanWarCanDeclare', 'clanWarLossResponse', 'clanWarOperationOutcome', 'clanWarSelectRoster'
]);

const optNum = (v) => (v === undefined || v === null ? undefined : Number(v));
const numUndef = (v) => (v === undefined ? undefined : Number(v));
const packEntries = (plan) => Object.entries(plan?.ceasefires || {}).map(([clanId, value]) => ({
    clanId: String(clanId), until: Number(value?.until), withdrawnAt: numUndef(value?.withdrawnAt), incomingRevision: optNum(value?.incomingRevision)
}));
const packLast = (last) => last ? { accepted: Boolean(last.accepted), action: String(last.action || ''), targetClanId: String(last.targetClanId ?? ''), at: numUndef(last.at) } : undefined;
const packTraits = (t) => t ? { assertiveness: optNum(t.assertiveness), commitment: optNum(t.commitment), ambition: optNum(t.ambition), caution: optNum(t.caution) } : undefined;
const packGrievanceRow = (r) => r ? {
    at: numUndef(r.at), halfLife: numUndef(r.halfLife), trust: numUndef(r.trust), hostility: numUndef(r.hostility),
    evidence: Array.isArray(r.evidence) ? r.evidence.map((e) => ({
        episode: String(e?.episode ?? ''), category: String(e?.category ?? ''), at: numUndef(e?.at), weight: numUndef(e?.weight)
    })) : undefined
} : undefined;

function threshold(traits = {}, base = 25) { return loadNative().clanWarThreshold(packTraits(traits), Number(base)); }
function grievance(row, traits, at, config) {
    return loadNative().clanWarGrievance(packGrievanceRow(row), packTraits(traits), Number(at), {
        hostilityThreshold: numUndef(config?.hostilityThreshold), minHarmEpisodes: numUndef(config?.minHarmEpisodes)
    });
}
function accepts({ traits = {}, ownMembers, enemyMembers = 0, hostility = 0 } = {}) {
    return loadNative().clanWarAccepts({ traits: packTraits(traits), ownMembers: numUndef(ownMembers), enemyMembers: Number(enemyMembers), hostility: Number(hostility) });
}

function ceasefires(plan, at) {
    const active = loadNative().clanWarCeasefires(packEntries(plan), numUndef(plan?.ceasefireUntil), packLast(plan?.lastDecision), Number(at));
    const source = plan?.ceasefires || {};
    return Object.fromEntries(active.map((row) => [row.clanId, source[row.clanId]
        ? { ...source[row.clanId], until: row.until }
        : { until: row.until, ...(row.withdrawnAt !== undefined ? { withdrawnAt: row.withdrawnAt } : {}) }]));
}

function canDeclare(plan, enemyClanId, at, incoming = null) {
    return loadNative().clanWarCanDeclare(
        packEntries(plan), numUndef(plan?.ceasefireUntil), packLast(plan?.lastDecision),
        String(enemyClanId), Number(at), incoming ? { declaredAt: numUndef(incoming.declaredAt), revision: numUndef(incoming.revision) } : undefined
    );
}

function lossResponse({ pressure, traits = {}, members, readyMembers, mutual } = {}) {
    return loadNative().clanWarLossResponse({
        pressure: pressure ? { losses: numUndef(pressure.losses), kills: numUndef(pressure.kills), victims: numUndef(pressure.victims) } : undefined,
        traits: packTraits(traits), members: numUndef(members), readyMembers: numUndef(readyMembers), mutual: Boolean(mutual)
    }) ?? null;
}

function available(state, at, { allowHot = false } = {}) {
    const s = state?.stats || {};
    return (state?.phase === 'cold' || allowHot && state?.phase === 'hot') && String(state.accountName || '').startsWith('bot_')
        && ['hunting', 'grouped', 'resting', 'party_wait'].includes(state.activity)
        && state.vitals?.hp >= Math.max(1, Number(state.vitals.maxHp) * 0.7)
        && state.vitals?.mp >= Math.max(0, Number(state.vitals.maxMp) * 0.35)
        && !s.travel && !s.pvpEncounter && !s.tradeMeeting && !s.supplyErrand && !s.warehouseWorkflow
        && !s.warehouseErrand && !s.raidSupplyPreparation && !require('../Bot/Population/RaidSupplyPolicy').siege(state, at)
        && !s.playerPartyTakeover && !s.clanPartyObjective && !s.partyMarketReturn
        && !s.craftShop && !s.pkProfile && !(s.karma > 0) && !(s.coldCompetition?.wait?.until > at);
}

function operationOutcome(operation, members, war, at) {
    if (!war?.mutual) return 'war_ended';
    return loadNative().clanWarOperationOutcome(
        true, Number(operation.clanId), members.map(Boolean),
        Float64Array.from(members, (s) => Number(s?.stats?.clanId ?? s?.clanId)),
        Float64Array.from(members, (s) => Number(s?.vitals?.hp)),
        Number(operation.expiresAt), Number(at)
    ) ?? null;
}

function roster(candidates, role, min = 3, max = 9) {
    const roles = Uint8Array.from(candidates, (s) => ({ healer: 0, buffer: 1, tank: 2 }[role(s)] ?? 3));
    const levels = Float64Array.from(candidates, (s) => Number(s.level));
    return Array.from(loadNative().clanWarSelectRoster(roles, levels, min >>> 0, max >>> 0), (i) => candidates[i]);
}

module.exports = { threshold, grievance, accepts, ceasefires, canDeclare, lossResponse, available, operationOutcome, roster };
