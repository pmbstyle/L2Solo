const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSocialReactionConstants', 'botAiPlanSocialReactionEligibleMask', 'botAiPlanSocialReactionNearby',
    'botAiPlanSocialReactionIsBusy', 'botAiPlanSocialReactionOpenScene', 'botAiPlanSocialReactionPeekGlobal',
    'botAiPlanSocialReactionClearGlobal', 'botAiPlanSocialReactionCommitGlobalReply', 'botAiPlanSocialReactionListLocal',
    'botAiPlanSocialReactionRemoveLocal', 'botAiPlanSocialReactionCommitLocalReply', 'botAiPlanSocialReactionCancel',
    'botAiPlanSocialReactionSnapshot', 'botAiPlanSocialReactionReset'
])();
const ActorQueries = require('../../World/ActorSpatialQueries');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const Budget = invoke('GameServer/Bot/AI/BotChatterBudget');

const { responseWindowMs: RESPONSE_WINDOW_MS, maxLocalScenes: MAX_LOCAL_SCENES, localRange: LOCAL_RANGE } = addon.botAiPlanSocialReactionConstants();
const sceneRefs = new Map();
const id = (s) => Number(s?.actor?.fetchId?.() || s?.characterId || 0);
const name = (s) => String(s?.actor?.fetchName?.() || s?.name || '');
const enabled = () => Config.chatReactionsEnabled !== false;
const dropRefs = (ids) => { for (const sid of ids) sceneRefs.delete(sid); };

function eligible(source) {
    const a = source?.actor;
    const mask = (a ? 1 : 0) | (source?.stats?.travel ? 2 : 0) | (source?.botSession === true ? 4 : 0)
        | (source?.aiActive !== false ? 8 : 0) | (a?.fetchIsOnline?.() !== false ? 16 : 0)
        | (source?.partyCompanion ? 32 : 0) | (source?.followPlayerSession ? 64 : 0) | (source?.inConversation ? 128 : 0)
        | (source?.chatArrivalActive ? 256 : 0) | (source?.activeTrade ? 512 : 0) | (source?.activeNegotiation ? 1024 : 0)
        | (a?.isDead?.() ? 2048 : 0) | (a?.state?.fetchDead?.() ? 4096 : 0) | (a?.state?.fetchHits?.() ? 8192 : 0) | (a?.state?.fetchCasts?.() ? 16384 : 0);
    return addon.botAiPlanSocialReactionEligibleMask(id(source), !!name(source), String(source?.phase || ''), String(source?.activity || ''), Number(source?.vitals?.hp || 0), mask, String(source?.accountId || ''), String(source?.plan || ''));
}

function isBusy(source, now = Date.now(), exceptSceneId = undefined) {
    const res = addon.botAiPlanSocialReactionIsBusy(id(source), now, enabled(), exceptSceneId ?? undefined);
    dropRefs(res.removedSceneIds);
    return res.busy;
}

function exchange(scene, ref, candidate) {
    const base = `reaction.${scene.channel}.${scene.topic}`;
    const values = { name: scene.openerName, responder: name(candidate) };
    return [Voice.line(`${base}.reply`, candidate, values), Voice.line(`${base}.close`, ref.openerVoice, values)];
}

function openGlobal(source, topic, now = Date.now()) {
    const res = addon.botAiPlanSocialReactionOpenScene({ channel: 'global', topicOrKey: String(topic || ''), openerId: id(source), openerName: name(source), hasSourceActor: Boolean(source?.actor), now, enabled: enabled(), chance: Number(Config.chatReactionChance ?? 0), rngChance: Math.random(), rngDelay: Math.random() });
    dropRefs(res.removedSceneIds);
    if (res.sceneId == null) return false;
    sceneRefs.set(res.sceneId, { source: source.actor ? source : null, responder: null, openerVoice: { persona: Voice.profile(source) } });
    return true;
}

function offerGlobal(candidate, deliver, speakerAvailable, now = Date.now()) {
    const peek = addon.botAiPlanSocialReactionPeekGlobal(now, enabled());
    dropRefs(peek.removedSceneIds);
    const scene = peek.scene;
    if (!scene) return false;
    const ref = sceneRefs.get(scene.sceneId);
    const clear = () => { const sid = addon.botAiPlanSocialReactionClearGlobal(); if (sid != null) sceneRefs.delete(sid); return false; };
    if ((ref?.source && !eligible(ref.source)) || (ref?.responder && !eligible(ref.responder)) || (scene.responderId === id(candidate) && !eligible(candidate))) return clear();
    if (now < scene.dueAt || !eligible(candidate) || isBusy(candidate, now, scene.sceneId)) return false;
    if (scene.responderId != null) return id(candidate) === scene.openerId && (clear(), deliver(candidate, scene.closeText, scene.topic, now) !== false);
    if (id(candidate) === scene.openerId || !speakerAvailable(id(candidate), now) || !Voice.willingToReply(candidate, scene)) return false;
    const [reply, close] = exchange(scene, ref, candidate);
    if (!reply || !close || deliver(candidate, reply, scene.topic, now) === false) return false;
    const keepOpen = Math.random() < Voice.closeChance(ref.openerVoice);
    const closed = addon.botAiPlanSocialReactionCommitGlobalReply(scene.sceneId, id(candidate), Boolean(candidate.actor), close, now, keepOpen, Math.random());
    if (keepOpen && ref) ref.responder = candidate.actor ? candidate : null;
    if (closed != null) sceneRefs.delete(closed);
    return true;
}

const audience = (s) => (invoke('GameServer/World/World').user?.sessions ? invoke('GameServer/World/World').fetchVisibleRealPlayers(s, s.actor) : []);
function nearby(a, b) {
    const fa = a?.actor, fb = b?.actor;
    const c = [fa?.fetchLocX?.(), fa?.fetchLocY?.(), fa?.fetchLocZ?.(), fb?.fetchLocX?.(), fb?.fetchLocY?.(), fb?.fetchLocZ?.()];
    return c.every(Number.isFinite) && addon.botAiPlanSocialReactionNearby(c[0], c[1], c[2], c[3], c[4], c[5]);
}

function openLocal(source, key, now = Date.now()) {
    if (!eligible(source)) return false;
    const res = addon.botAiPlanSocialReactionOpenScene({ channel: 'local', topicOrKey: String(key || ''), openerId: id(source), openerName: name(source), hasSourceActor: true, now, enabled: enabled(), chance: Number(Config.chatReactionChance ?? 0), rngChance: Math.random(), rngDelay: Math.random() });
    dropRefs(res.removedSceneIds);
    if (res.sceneId == null) return false;
    const abort = () => { addon.botAiPlanSocialReactionRemoveLocal(res.sceneId); return false; };
    const witnesses = audience(source);
    if (!witnesses.length) return abort();
    const listeners = new Set(), World = invoke('GameServer/World/World');
    const candidates = ActorQueries.native(World) ? ActorQueries.near(World, source.actor, LOCAL_RANGE) : invoke('GameServer/Bot/BotManager').sessions || [];
    for (const c of candidates) { if (c !== source && eligible(c) && nearby(source, c)) listeners.add(c); if (listeners.size >= 32) break; }
    if (!listeners.size) return abort();
    sceneRefs.set(res.sceneId, { source, responder: null, openerVoice: { persona: Voice.profile(source) }, listeners, witnesses: new Set(witnesses) });
    return true;
}

function heardTogether(ref, candidate) {
    if (!nearby(ref.source, candidate)) return false;
    const listeners = new Set(audience(ref.source).filter((p) => ref.witnesses.has(p)));
    return audience(candidate).some((p) => listeners.has(p));
}

function offerLocal(candidate, now = Date.now()) {
    const list = addon.botAiPlanSocialReactionListLocal(now, enabled());
    dropRefs(list.removedSceneIds);
    if (!list.scenes.length || !eligible(candidate)) return false;
    for (const scene of list.scenes) {
        const ref = sceneRefs.get(scene.sceneId);
        if (!ref || !eligible(ref.source) || (ref.responder && !eligible(ref.responder))) { addon.botAiPlanSocialReactionRemoveLocal(scene.sceneId); sceneRefs.delete(scene.sceneId); continue; }
        if (now < scene.dueAt || isBusy(candidate, now, scene.sceneId)) continue;
        if (scene.responderId != null) {
            if (id(candidate) !== scene.openerId) continue;
            addon.botAiPlanSocialReactionRemoveLocal(scene.sceneId); sceneRefs.delete(scene.sceneId);
            if (!heardTogether(ref, ref.responder)) return false;
            invoke('GameServer/Bot/BotManager').botSay(candidate, scene.closeText);
            Budget.record(candidate, 'conversation', now, true);
            return true;
        }
        if (id(candidate) === scene.openerId || !ref.listeners.has(candidate) || !Budget.canReply(candidate, now) || !heardTogether(ref, candidate) || !Voice.willingToReply(candidate, scene)) continue;
        const [reply, close] = exchange(scene, ref, candidate);
        if (!reply || !close) continue;
        invoke('GameServer/Bot/BotManager').botSay(candidate, reply);
        Budget.record(candidate, 'conversation', now, true);
        const keepOpen = Math.random() < Voice.closeChance(ref.openerVoice);
        if (addon.botAiPlanSocialReactionCommitLocalReply(scene.sceneId, id(candidate), close, now, keepOpen, Math.random())) sceneRefs.delete(scene.sceneId);
        else if (keepOpen) ref.responder = candidate;
        return true;
    }
    return false;
}

module.exports = {
    canParticipate: eligible, openGlobal, offerGlobal, openLocal, offerLocal, isBusy, RESPONSE_WINDOW_MS, MAX_LOCAL_SCENES, LOCAL_RANGE,
    cancel(source) { dropRefs(addon.botAiPlanSocialReactionCancel(id(source))); },
    snapshot(now = Date.now()) { const s = addon.botAiPlanSocialReactionSnapshot(now, enabled()); dropRefs(s.removedSceneIds); return { global: s.global, local: s.local }; },
    reset() { addon.botAiPlanSocialReactionReset(); sceneRefs.clear(); }
};
