'use strict';

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPartyDialogueNewState',
    'botPartyDialogueBeginRequest',
    'botPartyDialogueClearInFlight',
    'botPartyDialogueBeginRouter',
    'botPartyDialogueClearRouter',
    'botPartyDialogueRecordDeliveredReply',
    'botPartyDialogueSnapshot'
]);
const addon = loadNative();

const MAX_RECENT_TURNS = 8;

const actorId = (session) => session?.actor?.fetchId?.() || session?.accountId || null;
const optNum = (v) => (v === undefined ? undefined : Number(v));
const packId = (id) => (id == null ? undefined : (typeof id === 'number' ? { num: id } : { text: String(id) }));
const unpackId = (p) => (!p ? null : (p.num !== undefined ? p.num : (p.text ?? null)));

const packTurn = (t) => ({
    role: t?.role === undefined ? undefined : String(t.role),
    botId: packId(t?.botId),
    text: String(t?.text ?? ''),
    channel: t?.channel === undefined ? undefined : String(t.channel),
    at: optNum(t?.at)
});

const unpackTurn = (t) => ({
    role: t.role,
    botId: unpackId(t.botId),
    text: t.text,
    channel: t.channel,
    at: t.at
});

const packState = (s) => ({
    version: s.version === undefined ? undefined : Number(s.version),
    activeBotId: packId(s.activeBotId),
    activeSince: optNum(s.activeSince),
    inFlightBotId: packId(s.inFlightBotId),
    inFlightSince: optNum(s.inFlightSince),
    lastExplicitBotId: packId(s.lastExplicitBotId),
    lastExplicitAt: optNum(s.lastExplicitAt),
    lastDeliveredBotId: packId(s.lastDeliveredBotId),
    lastDeliveredAt: optNum(s.lastDeliveredAt),
    lastDeliveredTurnId: s.lastDeliveredTurnId == null ? undefined : String(s.lastDeliveredTurnId),
    spokespersonId: packId(s.spokespersonId),
    routerInFlightAt: optNum(s.routerInFlightAt),
    recentTurns: Array.isArray(s.recentTurns) ? s.recentTurns.map(packTurn) : []
});

const unpackState = (o, includeTurnId = true) => ({
    version: o.version,
    activeBotId: unpackId(o.activeBotId),
    activeSince: o.activeSince,
    inFlightBotId: unpackId(o.inFlightBotId),
    inFlightSince: o.inFlightSince,
    lastExplicitBotId: unpackId(o.lastExplicitBotId),
    lastExplicitAt: o.lastExplicitAt,
    lastDeliveredBotId: unpackId(o.lastDeliveredBotId),
    lastDeliveredAt: o.lastDeliveredAt,
    ...(includeTurnId ? { lastDeliveredTurnId: o.lastDeliveredTurnId ?? null } : {}),
    spokespersonId: unpackId(o.spokespersonId),
    routerInFlightAt: o.routerInFlightAt,
    recentTurns: o.recentTurns.map(unpackTurn)
});

function ensure(playerSession) {
    if (!playerSession) return null;
    if (!playerSession.partyDialogueState || typeof playerSession.partyDialogueState !== 'object') {
        playerSession.partyDialogueState = unpackState(addon.botPartyDialogueNewState());
    }
    return playerSession.partyDialogueState;
}

function applyTransition(playerSession, state, out) {
    Object.assign(state, unpackState(out.state));
    if (out.responderAt !== undefined) {
        playerSession.botDialogueResponderId = unpackId(out.responderId);
        playerSession.botDialogueResponderAt = out.responderAt;
    }
    return state;
}

function beginRequest(playerSession, botSession, details = {}) {
    const state = ensure(playerSession);
    if (!state) return null;
    const out = addon.botPartyDialogueBeginRequest(
        packState(state), packId(actorId(botSession)), String(details?.reason || ''),
        String(details?.text || ''), String(details?.channel || 'party_chat'),
        packId(details?.spokespersonId), Number(details?.at || Date.now())
    );
    return applyTransition(playerSession, state, out);
}

function clearInFlight(playerSession, botSession = null) {
    const state = ensure(playerSession);
    if (!state) return null;
    const next = addon.botPartyDialogueClearInFlight(packState(state), packId(botSession ? actorId(botSession) : null));
    return Object.assign(state, unpackState(next));
}

function beginRouter(playerSession, at = Date.now()) {
    const state = ensure(playerSession);
    if (!state) return false;
    const out = addon.botPartyDialogueBeginRouter(packState(state), Number(at || Date.now()));
    if (!out.started) return false;
    Object.assign(state, unpackState(out.state));
    return true;
}

function clearRouter(playerSession) {
    const state = ensure(playerSession);
    if (!state) return null;
    return Object.assign(state, unpackState(addon.botPartyDialogueClearRouter(packState(state))));
}

function recordDeliveredReply(playerSession, botSession, text, details = {}) {
    const state = ensure(playerSession);
    if (!state) return null;
    const out = addon.botPartyDialogueRecordDeliveredReply(
        packState(state), packId(actorId(botSession)), String(text || ''),
        details?.turnId ? String(details.turnId) : undefined,
        String(details?.channel || 'party_chat'), Number(details?.at || Date.now())
    );
    return applyTransition(playerSession, state, out);
}

function snapshot(playerSession) {
    const state = playerSession?.partyDialogueState;
    return state ? unpackState(addon.botPartyDialogueSnapshot(packState(state)), false) : null;
}

function reset(playerSession) {
    if (!playerSession) return;
    delete playerSession.partyDialogueState;
    delete playerSession.botDialogueResponderId;
    delete playerSession.botDialogueResponderAt;
}

module.exports = {
    MAX_RECENT_TURNS,
    beginRequest,
    beginRouter,
    clearInFlight,
    clearRouter,
    ensure,
    recordDeliveredReply,
    reset,
    snapshot
};
