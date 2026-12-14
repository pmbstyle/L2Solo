const BotPartyChat = invoke('GameServer/Bot/AI/BotPartyChat');
const ChatterBudget = invoke('GameServer/Bot/AI/BotChatterBudget');
const Reactions = invoke('GameServer/Bot/AI/BotChatReactions');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialogueTownCleanTemplates', 'botAiDialogueTownChoose', 'botAiDialogueTownEventKind'
])();

const DEFAULT_DEDUPE_MS = 30000, MAX_RECENT_LINES = 8;
const stateFor = (s) => {
    const owner = s?.partyCompanion === true && s.followPlayerSession ? s.followPlayerSession : s;
    return owner ? (owner.townChatter ??= { cursors: {}, recent: [] }) : null;
};
const clean = (t) => addon.botAiDialogueTownCleanTemplates((Array.isArray(t) ? t : [t]).map((v) => String(v || '')));

function choose(session, key, templates) {
    const state = stateFor(session);
    const cur = state && Number.isFinite(Number(state.cursors[key])) ? Number(state.cursors[key]) : undefined;
    const out = addon.botAiDialogueTownChoose(Number(session?.actor?.fetchId?.() || 0), Boolean(state), cur, state ? state.recent : [], clean(templates));
    if (state && out.nextCursor !== undefined) { state.cursors[key] = out.nextCursor; state.recent = out.nextRecent; }
    return out.selected;
}

function say(session, BotAI, key, templates, options = {}) {
    const lines = clean(templates), kind = addon.botAiDialogueTownEventKind(String(key), Boolean(options.priority));
    if (!session || !lines.length || kind === 0) return false;
    if (session.actor && session.partyCompanion === true && session.followPlayerSession && invoke('GameServer/Bot/BotManager').partyChatRecipients(session).length > 0) {
        return BotPartyChat.announce(session, {
            priority: options.priority || 'informational',
            dedupeMs: Number.isFinite(Number(options.dedupeMs)) ? Math.max(0, Number(options.dedupeMs)) : DEFAULT_DEDUPE_MS,
            key: `town-chatter:${session.actor.fetchId?.() || 0}:${key}`, templates: lines,
            ...(Number.isFinite(Number(options.now)) ? { now: Number(options.now) } : {})
        });
    }
    if (kind !== 1) return false;
    const now = Number(options.now ?? Date.now());
    if (session.inConversation || Reactions.isBusy(session, now) || !ChatterBudget.canSend(session, key, now)) return false;
    const line = (options.values && invoke('GameServer/Bot/AI/BotChatVoice').line(key === 'shots-too-expensive' ? 'town.price' : 'town.gear', session, options.values)) || choose(session, key, lines);
    if (!line || BotAI.say(session, line) === false) return false;
    ChatterBudget.record(session, key, now);
    Reactions.openLocal(session, key, now);
    return true;
}

module.exports = { DEFAULT_DEDUPE_MS, MAX_RECENT_LINES, choose, say };
