'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopPlayerSigHasClient',
    'botPopPlayerSigIsReal',
    'botPopPlayerSigIsPotential',
    'botPopPlayerSigObserve'
])();

let lastRealPlayerAt = 0;

const isSimulated = (s) => !s || Boolean(s.playerAutopilot) || s.isSimPlayer === true || s.simPlayer === true
    || s.constructor?.name === 'BotSession' || s.constructor?.name === 'SimPlayer';
const isClient = (s) => Boolean(s?.accountId) && !s.playerAutopilot && !String(s.accountId).startsWith('bot_');

function packSession(s, followIdx = -1, checkActor = true) {
    const partyCompanion = s?.partyCompanion === true;
    const needActor = checkActor && Boolean(s) && ((!isSimulated(s) && isClient(s)) || (partyCompanion && followIdx >= 0));
    const hasActor = needActor && Boolean(s.actor);
    return {
        present: Boolean(s),
        playerAutopilot: Boolean(s?.playerAutopilot),
        isSimPlayer: s?.isSimPlayer === true || s?.simPlayer === true,
        ctorName: String(s?.constructor?.name || ''),
        accountId: s?.accountId ? String(s.accountId) : '',
        hasActor,
        actorOnline: needActor && (hasActor || partyCompanion) ? s.actor?.fetchIsOnline?.() !== false : true,
        partyCompanion,
        followIdx
    };
}

const hasPlayerClient = (session) => (session ? addon.botPopPlayerSigHasClient(packSession(session, -1, false)) : false);
const isRealPlayerSession = (session) => (session ? addon.botPopPlayerSigIsReal(packSession(session, -1, true)) : false);
const isPotentialRealPlayerSession = (session) => (session ? addon.botPopPlayerSigIsPotential(packSession(session, -1, false)) : false);

function observe(options = {}) {
    const sessions = Array.isArray(options.sessions) ? options.sessions : [];
    const customReal = Array.isArray(options.realPlayers) ? options.realPlayers : undefined;
    const idxMap = new Map((customReal || sessions).map((s, i) => [s, i]));
    const packed = sessions.map((s) => packSession(s, s?.followPlayerSession ? (idxMap.get(s.followPlayerSession) ?? -1) : -1, true));
    const res = addon.botPopPlayerSigObserve(
        lastRealPlayerAt, Number(options.now ?? Date.now()), Number(options.graceMs),
        packed, customReal ? customReal.map((s) => packSession(s, -1, true)) : undefined
    );
    lastRealPlayerAt = res.nextLastRealPlayerAt;
    return { ...res.signal, lastRealPlayerAt: res.signal.lastRealPlayerAt ?? null, protectedUntil: res.signal.protectedUntil ?? null };
}

function reset() { lastRealPlayerAt = 0; }

module.exports = { hasPlayerClient, isRealPlayerSession, isPotentialRealPlayerSession, observe, reset };
