const { speech: botText } = require('../AI/BotSpeechLanguage');
const ActorQueries = require('../../World/ActorSpatialQueries');
const Speech = invoke('GameServer/Bot/AI/BotSpeechTemplates');
const Voice = invoke('GameServer/Bot/AI/BotChatVoice');
const Reactions = invoke('GameServer/Bot/AI/BotChatReactions');
const Budget = invoke('GameServer/Bot/AI/BotChatterBudget');
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const ServerResponse = invoke('GameServer/Network/Response');
const addon = require('../../../NativeAddon').createRequiredLoader(['BotPopPsGlobalChatStore'])();

const TOPIC_INTERVAL_MS = 15 * 60 * 1000;
const SPEAKER_INTERVAL_MS = 10 * 60 * 1000;
const store = new addon.BotPopPsGlobalChatStore();
let cooldownUntil = null;

function realPlayerSessions() {
    const World = invoke('GameServer/World/World');
    return ActorQueries.humans(World).filter((session) => (
        session.socket && typeof session.socket.write === 'function' &&
        session.accountId && !String(session.accountId).startsWith('bot_')
    ));
}

function available(id, topic, now) {
    if (cooldownUntil !== null && now < cooldownUntil) return false;
    if (Reactions.snapshot(now).global || !Budget.canReply(id, now)) return false;
    return store.available(Number(id), String(topic), Number(now), false, true, Number(Config.globalChatTopicIntervalMs));
}

const speakerAvailable = (id, now) =>
    Budget.canReply(id, now) && store.speakerAvailable(Number(id), Number(now), true);

function deliverReaction(source, text, topic, now) {
    if (Config.globalChatEnabled === false) return false;
    const players = realPlayerSessions();
    if (!players.length) return false;
    const actor = source.actor || { fetchId: () => Number(source.characterId), fetchName: () => source.name };
    const packet = ServerResponse.speak(actor, { kind: 1, text: text.slice(0, 120) });
    players.forEach(session => session.dataSendToMe(packet));
    Budget.recordSpeaker(actor.fetchId(), now);
    const next = store.recordReply(Number(actor.fetchId()), String(topic), Number(now), Number(Config.globalChatMinIntervalMs));
    if (cooldownUntil !== null) cooldownUntil = next;
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BotGlobalChat :: %s replied to %s: %s', actor.fetchName(), topic, text);
    return true;
}

function offerReply(source, now = Date.now()) {
    return Config.globalChatEnabled !== false && Reactions.offerGlobal(source, deliverReaction, speakerAvailable, now);
}

function send(actor, topic, templates, now, source) {
    const id = Number(actor.fetchId());
    if (cooldownUntil !== null && now < cooldownUntil) return false;
    if (Reactions.snapshot(now).global || !Budget.canReply(id, now)) return false;
    const check = store.beginSend(id, String(topic), Number(now), false, true, Number(Config.globalChatTopicIntervalMs));
    if (!check.ok) return false;
    const players = realPlayerSessions();
    if (!players.length) return false;
    const voiceLine = Voice.line(`global.${topic}`, source, {}, [check.lastText ?? undefined]);
    const out = store.commitSend(id, String(topic), templates.map(String), voiceLine || undefined,
        Number(now), Number(Config.globalChatMinIntervalMs), voiceLine ? 0 : Math.random(), Math.random());
    cooldownUntil = out.nextGlobalAt;
    const packet = ServerResponse.speak(actor, { kind: 1, text: out.text });
    players.forEach((session) => session.dataSendToMe(packet));
    Budget.recordSpeaker(id, now);
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BotGlobalChat :: %s announced %s: %s', actor.fetchName(), topic, out.text);
    Reactions.openGlobal(source, topic, now);
    return true;
}

function maybeAnnounce(state, events = [], now = Date.now()) {
    invoke('GameServer/Bot/AI/BotClanChat').onResolved(state, events, now);
    invoke('GameServer/Bot/Economy/BotTradeChat').flush(now);
    if (Config.globalChatEnabled === false || !state) return false;
    if (offerReply(state, now)) return true;
    if (Reactions.isBusy(state, now)) return false;
    const event = events.find((candidate) => candidate.type === 'death');
    if (!event) return ambient(state, now);
    if (!available(Number(state.characterId || 0), 'death', now)) return false;
    if (Math.random() >= Config.globalChatImportantChance * Voice.initiation(state)) return false;
    return send({
        fetchId: () => Number(state.characterId || 0),
        fetchName: () => state.name || 'Bot'
    }, 'death', Speech.lines('global.death'), now, state);
}

const maybeAmbient = (session, now = Date.now()) => offerReply(session, now) || ambient(session, now);

function ambient(session, now) {
    if (Config.globalChatEnabled === false || !session) return false;
    const id = Number(session.actor?.fetchId() || session.characterId || 0);
    if (cooldownUntil !== null && now < cooldownUntil) return false;
    if (Reactions.snapshot(now).global || !Budget.canReply(id, now)) return false;
    if (!session.actor) {
        if (!Reactions.canParticipate(session) || Reactions.isBusy(session, now) ||
            Math.random() >= Config.globalChatChance * Voice.initiation(session)) return false;
    } else if (session.partyCompanion ||
        session.inConversation || session.actor.isDead?.() || session.actor.state?.fetchDead?.() ||
        !['resting', 'hunting'].includes(session.plan) || Reactions.isBusy(session, now)) return false;
    if (session.actor && Math.random() >= Math.min(1, 0.65 * Voice.initiation(session))) return false;
    const openNames = store.filterAmbientTopics(id, ['break', 'roads', 'patience', 'company'],
        Number(now), false, true, Number(Config.globalChatTopicIntervalMs));
    if (!openNames.length) return false;
    const byTopic = {
        break: () => Speech.lines('global.break'),
        roads: () => Speech.lines('global.roads'),
        patience: () => Speech.lines('global.patience'),
        company: () => Speech.lines('global.company')
    };
    const topics = openNames.map(topic => [topic, byTopic[topic]()]);
    const [topic, lines] = Voice.pick(topics, ([topic]) => Voice.topicWeight(session, topic));
    return send(session.actor || { fetchId: () => id, fetchName: () => session.name }, topic, lines, now, session);
}

module.exports = {
    announceAttack(session, attacker, now = Date.now()) {
        if (Config.globalChatEnabled === false || !session?.actor || !attacker) return false;
        const name = String(attacker.fetchName?.() || 'Someone').replace(/\s+/g, ' ').slice(0, 24);
        return send(session.actor, 'pvp_attack', [
            botText("{0} just jumped me while I was minding my own business.", name),
            botText("Watch out for {0}. Attacking people who are just trying to hunt.", name),
            botText("{0} attacked us out of nowhere. Can't even hunt in peace.", name)
        ], now, session);
    },
    maybeAnnounce, maybeAmbient, offerReply, TOPIC_INTERVAL_MS, SPEAKER_INTERVAL_MS,
    reset() { cooldownUntil = null; store.reset(); Reactions.reset(); Voice.reset(); }
};
