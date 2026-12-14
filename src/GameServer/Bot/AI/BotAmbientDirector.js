const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAmbientConstants', 'botAmbientClean', 'botAmbientDeriveMood', 'botAmbientEligible'
])();
const BotConversation = invoke('GameServer/Bot/AI/BotConversation');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const BotPersona = invoke('GameServer/Bot/AI/BotPersona');

const CONSTS = addon.botAmbientConstants();
const MOODS = Object.freeze(CONSTS.moods);
const DEFAULT_SCENE_COOLDOWN_MS = CONSTS.defaultSceneCooldownMs;
const DEFAULT_PAIR_COOLDOWN_MS = CONSTS.defaultPairCooldownMs;
const DEFAULT_SCENE_TTL_MS = CONSTS.defaultSceneTtlMs;
const DEFAULT_STATE_TTL_MS = CONSTS.defaultStateTtlMs;
const activeScenes = new Map();
const pairLastSceneAt = new Map();

const numOrNan = (v) => (v === undefined ? Number.NaN : (Number.isFinite(Number(v)) ? Number(v) : Number.NaN));
const numOr = (v, fb) => { const n = Number(v); return Number.isFinite(n) ? n : fb; };
const cfgBool = (v) => (v === undefined || v === null || v === '' ? true : typeof v === 'boolean' ? v : ['1', 'true', 'yes', 'on'].includes(String(v).toLowerCase()));
const config = () => options.default?.BotPopulation || {};
const resolvedConfig = () => {
    const c = config();
    return {
        enabled: cfgBool(c.ambientScenesEnabled),
        sceneCooldownMs: Math.max(30000, numOr(c.ambientSceneCooldownMs, DEFAULT_SCENE_COOLDOWN_MS)),
        pairCooldownMs: Math.max(30000, numOr(c.ambientPairCooldownMs, DEFAULT_PAIR_COOLDOWN_MS)),
        sceneTtlMs: Math.max(2500, numOr(c.ambientSceneTtlMs, DEFAULT_SCENE_TTL_MS)),
        stateTtlMs: Math.max(1000, numOr(c.ambientStateTtlMs, DEFAULT_STATE_TTL_MS))
    };
};
const enabled = () => resolvedConfig().enabled;
const actorId = (session) => { const n = Number(session?.actor?.fetchId?.()); return Number.isFinite(n) ? n : 0; };
const actorName = (session) => session?.actor?.fetchName?.() || session?.name || `bot-${actorId(session) || 'unknown'}`;
const isOnline = (session) => Boolean(session?.actor) && (typeof session.actor.fetchIsOnline !== 'function' || session.actor.fetchIsOnline() !== false);
const isBotSession = (session) => Boolean(session?.actor) && (session.accountId ? String(session.accountId).startsWith('bot_') : session.constructor?.name === 'BotSession' || session.botSession === true);
const personaFor = (session) => BotPersona.of(session?.persona ? session : actorId(session));
const pairKey = (first, second) => { const a = actorId(first), b = actorId(second); return a <= b ? `${a}:${b}` : `${b}:${a}`; };

function deriveMood(session) {
    const actor = session?.actor;
    const persona = actor ? personaFor(session) : null;
    return addon.botAmbientDeriveMood({
        hasActor: Boolean(actor), dead: Boolean(actor?.state?.fetchDead?.()),
        plan: session?.plan ? String(session.plan) : undefined,
        hp: numOrNan(actor?.fetchHp?.()), maxHp: numOrNan(actor?.fetchMaxHp?.()),
        mp: numOrNan(actor?.fetchMp?.()), maxMp: numOrNan(actor?.fetchMaxMp?.()),
        commerceActive: Boolean(session?.activeTrade || session?.activeNegotiation),
        partyDuty: session?.partyCompanion === true,
        lastSocialEvent: session?.lastSocialEvent?.event ? String(session.lastSocialEvent.event) : undefined,
        primaryDrive: persona?.primaryDrive ? String(persona.primaryDrive) : undefined,
        sociability: numOrNan(persona?.traits?.sociability),
        restlessness: numOrNan(persona?.traits?.restlessness),
        noTargetTicks: Number(session?.noTargetTicks || 0)
    });
}

function refresh(session, now = Date.now()) {
    if (!session) return null;
    const mood = deriveMood(session);
    const previous = session.ambientState;
    session.ambientState = { ...mood, updatedAt: now };
    if (previous?.mood && previous.mood !== mood.mood && actorId(session)) {
        BotEventJournal.record({
            botId: actorId(session), eventType: 'ambient_mood',
            summary: `${actorName(session)} mood=${mood.mood} intent=${mood.intent}`,
            dedupeKey: `mood:${mood.mood}`, meta: { mood: mood.mood, intent: mood.intent, reason: mood.reason }
        });
    }
    return session.ambientState;
}

function snapshot(session, now = Date.now()) {
    const cfg = resolvedConfig();
    const previous = session?.ambientState;
    const current = !previous || now - Number(previous.updatedAt || 0) >= cfg.stateTtlMs ? refresh(session, now) : previous;
    const scene = session?.ambientScene;
    return {
        mood: MOODS.includes(current?.mood) ? current.mood : 'calm',
        intent: current?.intent || 'keep_ready',
        reason: current?.reason || 'stable_state',
        updatedAt: Number(current?.updatedAt || now),
        cooldownRemainingMs: Math.max(0, Number(session?.ambientLastSceneAt || 0) + cfg.sceneCooldownMs - now),
        scene: scene ? { id: scene.id, topic: scene.topic, participants: [...scene.participants], startedAt: scene.startedAt, expiresAt: scene.expiresAt } : null
    };
}

function prunePairHistory(now, pairCooldownMs) {
    for (const [key, at] of pairLastSceneAt.entries()) {
        if (now - at >= pairCooldownMs) pairLastSceneAt.delete(key);
    }
}

function expireSceneIfNeeded(session, now) {
    const scene = session?.ambientScene;
    if (scene && Number(scene.expiresAt || 0) <= now) finish(scene, 'ttl_expired', now);
}

const packCandidate = (s) => {
    const a = s?.actor;
    const hasLoc = Boolean(a && typeof a.fetchLocX === 'function');
    return {
        isBot: isBotSession(s), online: isOnline(s), partyCompanion: Boolean(s?.partyCompanion),
        plan: s?.plan ? String(s.plan) : undefined, inConversation: Boolean(s?.inConversation),
        hasAmbientScene: Boolean(s?.ambientScene), commerceActive: Boolean(s?.activeTrade || s?.activeNegotiation),
        hasLoc, locX: hasLoc ? numOrNan(a.fetchLocX()) : 0, locY: hasLoc ? numOrNan(a.fetchLocY()) : 0,
        lastSceneAt: Number(s?.ambientLastSceneAt || 0)
    };
};

function eligible(initiator, responder, now = Date.now()) {
    const cfg = resolvedConfig();
    if (!cfg.enabled) return { ok: false, reason: 'ambient_disabled' };
    prunePairHistory(now, cfg.pairCooldownMs);
    expireSceneIfNeeded(initiator, now);
    expireSceneIfNeeded(responder, now);
    if (!isBotSession(initiator) || !isBotSession(responder)) return { ok: false, reason: 'bot_only_scene' };
    if (!isOnline(initiator) || !isOnline(responder)) return { ok: false, reason: 'offline' };
    if (initiator === responder) return { ok: false, reason: 'same_session' };
    if (initiator.partyCompanion || responder.partyCompanion) return { ok: false, reason: 'player_companion' };
    if (initiator.plan !== 'resting' || responder.plan !== 'resting') return { ok: false, reason: 'not_resting' };
    if (initiator.inConversation || responder.inConversation || initiator.ambientScene || responder.ambientScene) {
        return { ok: false, reason: 'scene_active' };
    }
    if (initiator.activeTrade || responder.activeTrade || initiator.activeNegotiation || responder.activeNegotiation) {
        return { ok: false, reason: 'commerce_active' };
    }
    const res = addon.botAmbientEligible({
        enabled: true, sameSession: false,
        initiator: packCandidate(initiator), responder: packCandidate(responder),
        conversationRange: BotConversation.CONVERSATION_RANGE,
        pairLastSceneAt: pairLastSceneAt.get(pairKey(initiator, responder)) || 0,
        pairCooldownMs: cfg.pairCooldownMs, sceneCooldownMs: cfg.sceneCooldownMs, now: Number(now)
    });
    if (res.ok) return { ok: true, distance: res.distance ?? null };
    const out = { ok: false, reason: res.reason };
    if (res.distance !== undefined) out.distance = res.distance;
    if (res.retryAfterMs !== undefined) out.retryAfterMs = res.retryAfterMs;
    return out;
}

function recordSceneEvent(session, scene, eventType, reason = '') {
    const id = actorId(session);
    if (!id) return;
    BotEventJournal.record({
        botId: id, eventType,
        summary: `${actorName(session)} ambient ${scene.topic}${reason ? ` (${reason})` : ''}`,
        dedupeKey: `${eventType}:${scene.id}`,
        meta: { sceneId: scene.id, topic: scene.topic, participants: scene.participants, reason: addon.botAmbientClean(String(reason || ''), 80) }
    });
}

function start(initiator, responder, now = Date.now()) {
    const check = eligible(initiator, responder, now);
    if (!check.ok) return check;
    const conversation = BotConversation.start(initiator, responder, now);
    if (!conversation) return { ok: false, reason: 'conversation_unavailable' };
    const scene = {
        id: `ambient-${actorId(initiator)}-${actorId(responder)}-${now}`, topic: conversation.topic,
        participants: [actorName(initiator), actorName(responder)], startedAt: now,
        expiresAt: now + resolvedConfig().sceneTtlMs, conversation, finished: false
    };
    initiator.ambientScene = scene;
    responder.ambientScene = scene;
    initiator.ambientLastSceneAt = now;
    responder.ambientLastSceneAt = now;
    pairLastSceneAt.set(pairKey(initiator, responder), now);
    activeScenes.set(scene.id, scene);
    refresh(initiator, now);
    refresh(responder, now);
    recordSceneEvent(initiator, scene, 'ambient_scene_started');
    recordSceneEvent(responder, scene, 'ambient_scene_started');
    return { ok: true, scene, conversation };
}

function finish(sceneOrSession, reason = 'completed', now = Date.now()) {
    const scene = sceneOrSession?.conversation ? sceneOrSession : sceneOrSession?.ambientScene;
    if (!scene || scene.finished) return false;
    scene.finished = true;
    BotConversation.finish(scene.conversation || scene);
    activeScenes.delete(scene.id);
    [scene.conversation?.lines?.[0]?.speaker, scene.conversation?.lines?.[1]?.speaker].filter(Boolean).forEach((session) => {
        if (session.ambientScene === scene) session.ambientScene = null;
        session.ambientLastSceneAt = Number(session.ambientLastSceneAt || scene.startedAt || now);
        recordSceneEvent(session, scene, 'ambient_scene_finished', reason);
        refresh(session, now);
    });
    return true;
}

function cleanup(session, reason = 'lifecycle') {
    const scene = session?.ambientScene;
    if (!scene) return false;
    scene.cancelled = true;
    return finish(scene, reason);
}

module.exports = {
    MOODS, DEFAULT_SCENE_COOLDOWN_MS, DEFAULT_PAIR_COOLDOWN_MS, DEFAULT_SCENE_TTL_MS, DEFAULT_STATE_TTL_MS,
    enabled, deriveMood, refresh, snapshot, eligible, start, finish, cleanup,
    sceneFor: (session) => session?.ambientScene || null,
    activeScenes: () => [...activeScenes.values()].map((scene) => ({ ...scene, conversation: undefined })),
    reset: () => { activeScenes.clear(); pairLastSceneAt.clear(); }
};
