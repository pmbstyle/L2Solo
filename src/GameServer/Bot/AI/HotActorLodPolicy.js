const addon = require('../../../NativeAddon').createRequiredLoader([
    'botHotLodConstants', 'botHotLodPromoteState', 'botHotLodMatchPlayerContext',
    'botHotLodEvaluateTier', 'botHotLodTelemetryCreate'
])();
const Config = require('../Population/PopulationConfig');
const { hasPlayerClient } = require('../Population/PlayerActivitySignal');
const { CLIENT_VISIBILITY_RADIUS, inClientView } = invoke('GameServer/World/WorldConstants');
const ActorQueries = require('../../World/ActorSpatialQueries');

const C = addon.botHotLodConstants();
const {
    fullEnterRadius: FULL_ENTER_RADIUS, fullExitRadius: FULL_EXIT_RADIUS,
    promotionHoldMs: PROMOTION_HOLD_MS, playerThreatHoldMs: PLAYER_THREAT_HOLD_MS,
    fullAmbientTickMs: FULL_AMBIENT_TICK_MS, farVisibleTickMs: FAR_VISIBLE_TICK_MS,
    preloadTickMs: PRELOAD_TICK_MS, farVisibleStatusMs: FAR_VISIBLE_STATUS_MS,
    fullStatusMs: FULL_STATUS_MS, farVisibleTickBudgetMs: FAR_VISIBLE_TICK_BUDGET_MS
} = C;
const telemetry = addon.botHotLodTelemetryCreate();

const isRealPlayerSession = (session) => !!(session?.actor?.fetchIsOnline?.() === true && hasPlayerClient(session));
const actorId = (actor) => Number(actor?.fetchId?.() || 0);

function distance2d(first, second) {
    if (!first || !second) return Infinity;
    const dx = Number(first.fetchLocX?.()) - Number(second.fetchLocX?.());
    const dy = Number(first.fetchLocY?.()) - Number(second.fetchLocY?.());
    return Number.isFinite(dx) && Number.isFinite(dy) ? Math.hypot(dx, dy) : Infinity;
}

function stateFor(session) {
    return (session.hotActorLod ||= {
        tier: 'preload', reason: 'initial', promotedUntil: 0, lastPromotionReason: null, lastStatusAt: 0
    });
}

function promote(session, reason = 'player_interaction', now = Date.now()) {
    if (!session) return false;
    const state = stateFor(session);
    const res = addon.botHotLodPromoteState(
        Number(state.promotedUntil || 0),
        state.lastPromotionReason != null ? String(state.lastPromotionReason) : undefined,
        reason != null ? String(reason) : undefined,
        Number(now)
    );
    state.promotedUntil = res.promotedUntil;
    state.lastPromotionReason = reason;
    state.reason = reason;
    if (res.countIncrement && Config.developerDiagnostics) telemetry.recordPromotion();
    return true;
}

function playerContext(session, realPlayers, now, World = null) {
    const bot = session?.actor;
    if (!bot) return null;
    if (session.clanAllianceQuest) return 'player_clan_quest';
    if (session.clanAmbitionActive) return 'clan_ambition';
    if (session.partyCompanion === true && session.followPlayerSession) return 'player_party';
    if (session.hotBackgroundPartyId) {
        const group = invoke('GameServer/Bot/AI/HotBackgroundParty').roster(session);
        if (group.some((m) => m.playerAutopilot)) return 'autopilot_party';
        if (group.some((m) => m.actor?.state?.fetchHits?.() || m.actor?.state?.fetchCasts?.()
            || now - Number(m.incomingThreatAt || 0) < PLAYER_THREAT_HOLD_MS
            || (World ? ActorQueries.near(World, m.actor, CLIENT_VISIBILITY_RADIUS, isRealPlayerSession).length > 0
                : realPlayers.some((p) => inClientView(m.actor?.fetchLocX?.(), m.actor?.fetchLocY?.(),
                    p.actor?.fetchLocX?.(), p.actor?.fetchLocY?.()))))) return 'hot_party';
    }
    if (session.chatArrivalActive || session.inConversation || session.activeTrade || session.pendingPartyInvite) {
        return 'player_interaction';
    }
    const botId = actorId(bot);
    const currentTargetId = Number(session.currentTargetId || bot.fetchDestId?.() || 0);
    const incomingThreatId = Number(session.incomingThreatId || 0);
    const incomingRecent = now - Number(session.incomingThreatAt || 0) <= PLAYER_THREAT_HOLD_MS;
    if (World) {
        const candidates = new Set(World.actorPresenceSessions('onlineHuman', botId));
        for (const id of [currentTargetId, incomingRecent ? incomingThreatId : 0]) {
            const c = ActorQueries.byId(World, id);
            if (c && isRealPlayerSession(c)) candidates.add(c);
        }
        realPlayers = [...candidates].sort((a, b) => World.registeredActorById(actorId(a.actor)).order
            - World.registeredActorById(actorId(b.actor)).order);
    }
    if (!realPlayers.length) return null;
    return addon.botHotLodMatchPlayerContext(
        botId,
        currentTargetId,
        incomingThreatId,
        incomingRecent,
        realPlayers.map((p) => ({ playerId: actorId(p.actor), destId: Number(p.actor?.fetchDestId?.() || 0) }))
    ) ?? null;
}

function evaluate(session, sessions = [], now = Date.now()) {
    const bot = session?.actor;
    const state = stateFor(session);
    const World = ActorQueries.native(sessions) ? sessions : null;
    const realPlayers = World ? [] : (Array.isArray(sessions) ? sessions : []).filter(isRealPlayerSession);
    const nearest = World ? ActorQueries.nearestPlayer(World, bot) : null;
    const nearestDistance = nearest ? nearest.distance : realPlayers.reduce(
        (best, p) => Math.min(best, distance2d(bot, p.actor)), Infinity
    );
    const context = playerContext(session, realPlayers, now, World);
    if (context) promote(session, context, now);
    const combat = !!(bot?.state?.fetchHits?.() || bot?.state?.fetchCasts?.() || bot?.state?.fetchCombats?.());
    const out = addon.botHotLodEvaluateTier({
        combat,
        autopilotPermissions: Boolean(session.autopilotPermissions),
        promotedUntil: Number(state.promotedUntil || 0),
        lastPromotionReason: state.lastPromotionReason != null ? String(state.lastPromotionReason) : undefined,
        prevTier: String(state.tier || 'preload'),
        nearestDistance,
        clientVisibilityRadius: CLIENT_VISIBILITY_RADIUS,
        keepHotRadius: Number(Config.keepHotRadius()),
        hasRealPlayers: Boolean(nearest ? nearest.count : realPlayers.length),
        now: Number(now)
    });
    state.tier = out.tier;
    state.reason = out.reason;
    state.nearestPlayerDistance = out.roundedDistance ?? null;
    state.evaluatedAt = now;
    return {
        tier: out.tier,
        reason: out.reason,
        nearestPlayerDistance: nearestDistance,
        playerVisible: out.playerVisible,
        promotedUntil: Number(state.promotedUntil || 0),
        highRisk: out.highRisk
    };
}

function nextTickDelay(session, context, random = Math.random) {
    if (!context || context.tier === 'preload') return PRELOAD_TICK_MS;
    if (context.tier === 'visible') return FAR_VISIBLE_TICK_MS;
    if (context.highRisk || context.nearestPlayerDistance <= 1200) return 1000 + random() * 200;
    return FULL_AMBIENT_TICK_MS;
}

function shouldRefreshStatus(session, context, now = Date.now()) {
    if (!session || context?.tier === 'preload') return false;
    const interval = context?.tier === 'visible' ? FAR_VISIBLE_STATUS_MS : FULL_STATUS_MS;
    return !session.botStatus || now - Number(stateFor(session).lastStatusAt || 0) >= interval;
}

function recordStatusRefresh(session, durationMs, now = Date.now()) {
    stateFor(session).lastStatusAt = now;
    if (Config.developerDiagnostics) telemetry.recordStatusRefresh(Number(durationMs) || 0);
}

function budgetExceeded(context, tickStartedAt, now = Date.now()) {
    return context?.tier === 'visible' && now - tickStartedAt >= FAR_VISIBLE_TICK_BUDGET_MS;
}

function recordDeferral() {
    if (!Config.developerDiagnostics) return { enabled: false };
    telemetry.recordDeferral();
}

function recordTick(tier, durationMs) {
    if (!Config.developerDiagnostics) return { enabled: false };
    telemetry.recordTick(String(tier || ''), Number(durationMs) || 0);
}

function recordPacketBroadcast(recipients, bytes) {
    if (!Config.developerDiagnostics) return { enabled: false };
    telemetry.recordPacketBroadcast(Number(recipients) || 0, Number(bytes) || 0);
}

function recordSubsystem(name, durationMs, items = 0) {
    if (!Config.developerDiagnostics) return { enabled: false };
    telemetry.recordSubsystem(String(name || 'unknown'), Number(durationMs) || 0, Number(items) || 0);
}

function snapshot(sessions = []) {
    if (!Config.developerDiagnostics) return { enabled: false };
    const population = { full: 0, visible: 0, preload: 0 };
    (Array.isArray(sessions) ? sessions : []).forEach((s) => {
        if (!String(s?.accountId || '').startsWith('bot_') || !s.actor) return;
        const tier = s.hotActorLod?.tier || 'preload';
        population[tier] = Number(population[tier] || 0) + 1;
    });
    const snap = telemetry.snapshot();
    const subsystems = Object.fromEntries(snap.subsystems.map(({ name, ...rest }) => [name, rest]));
    return {
        constants: {
            visibilityRadius: CLIENT_VISIBILITY_RADIUS,
            fullEnterRadius: FULL_ENTER_RADIUS,
            fullExitRadius: FULL_EXIT_RADIUS,
            promotionHoldMs: PROMOTION_HOLD_MS,
            fullAmbientTickMs: FULL_AMBIENT_TICK_MS,
            farVisibleTickMs: FAR_VISIBLE_TICK_MS,
            preloadTickMs: PRELOAD_TICK_MS,
            farVisibleTickBudgetMs: FAR_VISIBLE_TICK_BUDGET_MS
        },
        population,
        ...snap,
        subsystems
    };
}

module.exports = {
    VISIBILITY_RADIUS: CLIENT_VISIBILITY_RADIUS,
    FULL_ENTER_RADIUS,
    FULL_EXIT_RADIUS,
    PROMOTION_HOLD_MS,
    FAR_VISIBLE_TICK_MS,
    PRELOAD_TICK_MS,
    evaluate,
    nextTickDelay,
    promote,
    shouldRefreshStatus,
    recordStatusRefresh,
    budgetExceeded,
    recordDeferral,
    recordTick,
    recordPacketBroadcast,
    recordSubsystem,
    snapshot,
    isRealPlayerSession
};
