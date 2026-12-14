'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopAffinityScore', 'botPopAffinityRecordRun'
])();

const HISTORY_LIMIT = 16;
const STRONG_HISTORY_LIMIT = Math.ceil(HISTORY_LIMIT / 2);

const rawHistoryEntries = (state) => (
    state?.stats?.partyHistory && typeof state.stats.partyHistory === 'object'
        ? Object.entries(state.stats.partyHistory)
        : []
);
const packHistory = (raw) => raw.map(([peerId, v]) => ({
    peerId, runs: Number(v?.runs || 0), lastGroupedAt: Number(v?.lastGroupedAt || 0)
}));

function affinity(state, peers = []) {
    const raw = peers?.length ? rawHistoryEntries(state) : [];
    return raw.length ? addon.botPopAffinityScore(packHistory(raw), peers.map((p) => String(Number(p?.characterId)))) : 0;
}

function recordRun(state, members, timestamp = Date.now()) {
    const raw = rawHistoryEntries(state);
    const out = addon.botPopAffinityRecordRun(
        packHistory(raw), Number(state?.characterId || 0),
        (members || []).map((p) => Number(p?.characterId || 0)), Number(timestamp)
    );
    return Object.fromEntries(out.map((e) => [e.peerId, e.origIdx != null ? raw[e.origIdx][1] : { runs: e.runs, lastGroupedAt: e.lastGroupedAt }]));
}

module.exports = { HISTORY_LIMIT, STRONG_HISTORY_LIMIT, affinity, recordRun };
