const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAmbientConstants', 'botAmbientConfig', 'botAmbientClean', 'botAmbientPairKey',
    'botAmbientDeriveMood', 'botAmbientSnapshotMeta', 'botAmbientEligible',
    'botAmbientSceneExpired', 'botAmbientExpiredPairIndices'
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
const config = () => options.default?.BotPopulation || {};
const resolvedConfig = () => {
    const c = config();
    return addon.botAmbientConfig({
        ambientScenesEnabledRaw: c.ambientScenesEnabled === undefined || c.ambientScenesEnabled === null || c.ambientScenesEnabled === '' ? undefined : String(c.ambientScenesEnabled),
        ambientSceneCooldownMs: numOrNan(c.ambientSceneCooldownMs),
        ambientPairCooldownMs: numOrNan(c.ambientPairCooldownMs),
        ambientSceneTtlMs: numOrNan(c.ambientSceneTtlMs),
        ambientStateTtlMs: numOrNan(c.ambientStateTtlMs)
    });
};
const enabled = () => resolvedConfig().enabled;
const actorId = (session) => { const n = Number(session?.actor?.fetchId?.()); return Number.isFinite(n) ? n : 0; };
const actorName = (session) => session?.actor?.fetchName?.() || session?.name || `bot-${actorId(session) || 'unknown'}`;
const isOnline = (session) => Boolean(session?.actor) && (typeof session.actor.fetchIsOnline !== 'function' || session.actor.fetchIsOnline() !== false);
const isBotSession = (session) => Boolean(session?.actor) && (session.accountId ? String(session.accountId).startsWith('bot_') : session.constructor?.name === 'BotSession' || session.botSession === true);
const personaFor = (session) => BotPersona.of(session?.persona ? session : actorId(session));
const pairKey = (first, second) => addon.botAmbientPairKey(actorId(first), actorId(second));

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
    const meta = addon.botAmbientSnapshotMeta({
        mood: current?.mood ? String(current.mood) : undefined,
        intent: current?.intent ? String(current.intent) : undefined,
        reason: current?.reason ? String(current.reason) : undefined,
        updatedAt: Number(current?.updatedAt || 0), lastSceneAt: Number(session?.ambientLastSceneAt || 0),
        now: Number(now), sceneCooldownMs: cfg.sceneCooldownMs
    });
    return {
        ...meta,
        scene: scene ? { id: scene.id, topic: scene.topic, participants: [...scene.participants], startedAt: scene.startedAt, expiresAt: scene.expiresAt } : null
    };
}

function prunePairHistory(now, pairCooldownMs) {
    if (pairLastSceneAt.size === 0) return;
    const keys = [...pairLastSceneAt.keys()];
    const times = [...pairLastSceneAt.values()];
    for (const idx of addon.botAmbientExpiredPairIndices(times, Number(now), pairCooldownMs)) pairLastSceneAt.delete(keys[idx]);
}

function expireSceneIfNeeded(session, now) {
    const scene = session?.ambientScene;
    if (scene && addon.botAmbientSceneExpired(Number(scene.expiresAt || 0), Number(now))) finish(scene, 'ttl_expired', now);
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
    const res = addon.botAmbientEligible({
        enabled: cfg.enabled, sameSession: initiator === responder,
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
