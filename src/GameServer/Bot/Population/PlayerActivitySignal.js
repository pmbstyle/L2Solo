'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopPlayerSigHasClient',
    'botPopPlayerSigIsReal',
    'botPopPlayerSigIsPotential',
    'botPopPlayerSigObserve'
])();

let lastRealPlayerAt = 0;

function packSession(s, followIdx = -1) {
    return {
        present: Boolean(s),
        playerAutopilot: Boolean(s?.playerAutopilot),
        isSimPlayer: s?.isSimPlayer === true || s?.simPlayer === true,
        ctorName: String(s?.constructor?.name || ''),
        accountId: s?.accountId ? String(s.accountId) : '',
        hasActor: Boolean(s?.actor),
        actorOnline: s?.actor?.fetchIsOnline?.() !== false,
        partyCompanion: s?.partyCompanion === true,
        followIdx
    };
}

const hasPlayerClient = (session) => (session ? addon.botPopPlayerSigHasClient(packSession(session)) : false);
const isRealPlayerSession = (session) => (session ? addon.botPopPlayerSigIsReal(packSession(session)) : false);
const isPotentialRealPlayerSession = (session) => (session ? addon.botPopPlayerSigIsPotential(packSession(session)) : false);

function observe(options = {}) {
    const sessions = Array.isArray(options.sessions) ? options.sessions : [];
    const customReal = Array.isArray(options.realPlayers) ? options.realPlayers : undefined;
    const idxMap = new Map((customReal || sessions).map((s, i) => [s, i]));
    const packed = sessions.map((s) => packSession(s, s?.followPlayerSession ? (idxMap.get(s.followPlayerSession) ?? -1) : -1));
    const res = addon.botPopPlayerSigObserve(
        lastRealPlayerAt, Number(options.now ?? Date.now()), Number(options.graceMs),
        packed, customReal ? customReal.map((s) => packSession(s)) : undefined
    );
    lastRealPlayerAt = res.nextLastRealPlayerAt;
    return { ...res.signal, lastRealPlayerAt: res.signal.lastRealPlayerAt ?? null, protectedUntil: res.signal.protectedUntil ?? null };
}

function reset() { lastRealPlayerAt = 0; }

module.exports = { hasPlayerClient, isRealPlayerSession, isPotentialRealPlayerSession, observe, reset };
