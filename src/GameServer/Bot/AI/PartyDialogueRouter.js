'use strict';

const DiagnosticConfig = require('../Population/PopulationConfig');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPartyDialogueIsGroupAddress',
    'botPartyDialogueIsContinuationMessage',
    'botPartyDialogueRoleAddressMatches',
    'botPartyDialogueEvalCandidates',
    'botPartyDialogueSelectRoute',
    'botPartyDialogueRecordMetric'
]);
const addon = loadNative();

const PARTY_CHANNEL_KIND = 3;
const ACTIVE_RESPONDER_TTL_MS = 5 * 60 * 1000;
const HEARING_RADIUS = 1500;
const ZERO_METRICS = Object.freeze({
    messages: 0,
    deterministicRoutes: 0,
    routerInvocations: 0,
    routerBotRoutes: 0,
    clarified: 0,
    unresolved: 0,
    dispatches: 0,
    multiDispatchViolations: 0
});
let routeMetrics = { ...ZERO_METRICS };

const actorId = (actor) => (actor && typeof actor.fetchId === 'function' ? actor.fetchId() : null);
const actorName = (actor) => (actor && typeof actor.fetchName === 'function' ? actor.fetchName() : '');
const isOnline = (session) => {
    const actor = session?.actor;
    if (!actor) return false;
    if (typeof actor.fetchIsOnline === 'function' && !actor.fetchIsOnline()) return false;
    if (typeof actor.isDead === 'function' && actor.isDead()) return false;
    return true;
};
const roleFor = (session, actor) => String(
    session?.partyRole ||
    session?.role ||
    session?.botStatus?.role ||
    session?.roleDecision?.role ||
    actor?.partyRole ||
    actor?.role ||
    BotRoles.inferRole(actor)
).toLowerCase();

const isGroupAddress = (text) => addon.botPartyDialogueIsGroupAddress(String(text || ''));
const isContinuationMessage = (text) => addon.botPartyDialogueIsContinuationMessage(String(text || ''));

function roleAddressMatches(text, candidates = []) {
    const list = Array.isArray(candidates) ? candidates : [];
    const out = addon.botPartyDialogueRoleAddressMatches(
        String(text || ''),
        list.map((c) => ({ role: String(c?.role || ''), puller: Boolean(c?.puller) }))
    );
    const result = { status: out.status, matches: out.matchIndices.map((idx) => list[idx]) };
    if (out.role !== undefined) result.role = out.role;
    return result;
}

function recordMetric(result, options = {}) {
    if (!DiagnosticConfig.developerDiagnostics) return;
    routeMetrics = addon.botPartyDialogueRecordMetric(
        routeMetrics,
        String(options?.source || 'deterministic'),
        Number(options?.dispatchCount || 0),
        Boolean(result?.candidate),
        String(result?.route || ''),
        String(result?.status || ''),
        String(result?.reason || '')
    );
}

const metrics = () => (DiagnosticConfig.developerDiagnostics ? { ...routeMetrics } : { enabled: false });
const resetMetrics = () => { routeMetrics = { ...ZERO_METRICS }; };

function buildCandidates({ sessions = [], playerSession, partyChannel = false, hearingRadius = HEARING_RADIUS } = {}) {
    const player = playerSession?.actor;
    const configuredPullerId = Number(playerSession?.partyCompanionSettings?.pullerId || 0);
    const online = sessions.filter(isOnline);
    const meta = online.map((session) => {
        const actor = session.actor;
        const id = actorId(actor);
        const companion = session?.partyCompanion === true && session.followPlayerSession === playerSession;
        const roleLower = roleFor(session, actor);
        return {
            session,
            actor,
            id,
            name: actorName(actor),
            companion,
            raw: {
                ax: Number(actor.fetchLocX?.() || 0),
                ay: Number(actor.fetchLocY?.() || 0),
                az: Number(actor.fetchLocZ?.() || 0),
                companion,
                roleLower,
                partyPullerFlag: session?.partyPuller === true ||
                    session?.isPuller === true ||
                    session?.roleDecision?.decision === 'party_pull',
                idNum: Number(id)
            }
        };
    });
    const evaluated = addon.botPartyDialogueEvalCandidates(
        Boolean(player),
        Number(player?.fetchLocX?.() || 0),
        Number(player?.fetchLocY?.() || 0),
        Number(player?.fetchLocZ?.() || 0),
        Boolean(partyChannel),
        Number(hearingRadius),
        configuredPullerId,
        meta.map((m) => m.raw)
    );
    return evaluated.map((ev) => {
        const entry = meta[ev.origIndex];
        return {
            session: entry.session,
            actor: entry.actor,
            id: entry.id,
            name: entry.name,
            companion: entry.companion,
            selected: typeof player?.fetchDestId === 'function' && player.fetchDestId() === entry.id,
            distance: ev.distance,
            role: ev.role,
            puller: ev.puller,
            pendingInteraction: !!(
                entry.session.activeTrade?.playerSession === playerSession ||
                entry.session.activeNegotiation?.playerSession === playerSession
            ),
            eligible: true
        };
    });
}

const packOptId = (id) => (id === undefined || id === null || id === '' ? undefined : String(id));

function addrIdKey(candidate) {
    const actor = candidate?.session?.actor || candidate?.actor;
    const id = candidate?.id !== undefined && candidate?.id !== null
        ? candidate.id
        : (typeof actor?.fetchId === 'function' ? actor.fetchId() : (candidate?.name || actor?.fetchName?.() || ''));
    return id === null ? 'null' : id === undefined ? 'undef' : `${typeof id}:${String(id)}`;
}

function candidateName(candidate) {
    if (candidate?.name) return String(candidate.name);
    const actor = candidate?.session?.actor || candidate?.actor;
    return typeof actor?.fetchName === 'function' ? String(actor.fetchName() || '') : '';
}

function select({
    text,
    playerSession,
    sessions,
    kind,
    now = Date.now(),
    dialogueState = null,
    activeResponderId,
    activeResponderAt,
    allowSpokespersonFallback = true,
    hearingRadius = HEARING_RADIUS,
    candidates: suppliedCandidates = null
} = {}) {
    const kindNum = Number(kind);
    const clanChannel = kindNum === 4;
    const partyChannel = kindNum === PARTY_CHANNEL_KIND || clanChannel;
    // Clan callers supply an authoritative roster; never fall back to nearby/party bots.
    const candidates = suppliedCandidates || (clanChannel ? [] : buildCandidates({ sessions, playerSession, partyChannel, hearingRadius }));
    const state = dialogueState || {};
    const previousId = state.lastDeliveredBotId ?? state.activeBotId ?? activeResponderId;
    const previousAt = Number(state.lastDeliveredAt || state.activeSince || activeResponderAt);
    const packedCandidates = candidates.map((c) => ({
        addrIdKey: addrIdKey(c),
        idStr: String(c?.id),
        idNum: Number(c?.id),
        name: candidateName(c),
        role: String(c?.role || ''),
        puller: Boolean(c?.puller),
        companion: Boolean(c?.companion),
        selected: Boolean(c?.selected),
        pendingInteraction: Boolean(c?.pendingInteraction),
        hasPartyMembership: !!(
            c?.session?.hotBackgroundPartyId ||
            c?.source?.hotBackgroundPartyId ||
            c?.source?.party?.partyId ||
            c?.source?.coldLifeState?.party?.partyId
        ),
        distance: Number(c?.distance ?? Infinity)
    }));
    const routeInput = {
        text: String(text || ''),
        kind: kindNum,
        now: Number(now),
        allowSpokespersonFallback: allowSpokespersonFallback !== false,
        isJoinRequest: false,
        spokespersonId: packOptId(state.spokespersonId),
        inFlightBotId: packOptId(state.inFlightBotId),
        previousId: packOptId(previousId),
        previousAt,
        candidates: packedCandidates
    };
    let out = addon.botPartyDialogueSelectRoute(routeInput);
    const hasPartyMember = packedCandidates.some((c) => c.hasPartyMembership);
    const deterministicNameOrRole = out.reason.startsWith('explicit_')
        || out.reason === 'party_spokesperson_ambiguous'
        || out.reason.startsWith('role_');
    if (hasPartyMember && !deterministicNameOrRole
        && invoke('GameServer/Bot/AI/PlayerPartyTakeover').isJoinRequest(text)) {
        out = addon.botPartyDialogueSelectRoute({ ...routeInput, isJoinRequest: true });
    }
    const res = {
        candidate: out.candidateIndex !== undefined ? candidates[out.candidateIndex] : null,
        candidates,
        status: out.status,
        reason: out.reason,
        matchType: out.matchType ?? null
    };
    if (out.matchIndices !== undefined) res.matches = out.matchIndices.map((idx) => candidates[idx]);
    return res;
}

module.exports = {
    ACTIVE_RESPONDER_TTL_MS,
    HEARING_RADIUS,
    PARTY_CHANNEL_KIND,
    buildCandidates,
    isGroupAddress,
    isContinuationMessage,
    metrics,
    recordMetric,
    resetMetrics,
    roleAddressMatches,
    select
};
