const BotConversationStore = invoke('GameServer/Bot/AI/BotConversationStore');
const BotConversationSummarizer = invoke('GameServer/Bot/AI/BotConversationSummarizer');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialogueConvValidPair', 'botAiDialogueConvResetSequence',
    'botAiDialogueConvPrepareBeginTurn', 'botAiDialogueConvPrepareReply'
])();

const DEFAULT_RECENT_TURNS = BotConversationStore.DEFAULT_RECENT_TURNS;
const actorId = (s) => Number(s?.actor?.fetchId?.() || s?.characterId || 0);
const actorName = (s) => s?.actor?.fetchName?.() || s?.name || null;
const sessionIn = (s) => ({
    hasSession: Boolean(s), hasActor: Boolean(s?.actor),
    accountId: s?.accountId == null ? undefined : String(s.accountId),
    accountName: s?.accountName == null ? undefined : String(s.accountName),
    actorId: actorId(s), actorName: actorName(s) == null ? undefined : String(actorName(s))
});

function capturePair(input) {
    const idFn = (s) => {
        const id = actorId(s), name = actorName(s);
        return { accountId: s?.accountId, accountName: s?.accountName, characterId: id, name, actor: s?.actor ? { fetchId: () => id, fetchName: () => name } : null };
    };
    return { ...input, playerSession: idFn(input.playerSession), botSession: idFn(input.botSession) };
}

function conversationMeta(meta) {
    if (!meta || typeof meta !== 'object') return null;
    const compact = {};
    for (const key of ['action', 'reason', 'providerOutcome']) if (meta[key]) compact[key] = meta[key];
    if (meta.serverApplied === true) compact.serverApplied = true;
    if (meta.actionResult && typeof meta.actionResult === 'object') {
        const r = meta.actionResult;
        compact.actionResult = { ok: r.ok === true, reason: r.reason || null, outcome: r.outcome || null, effect: r.effect || null };
    }
    return Object.keys(compact).length ? compact : null;
}

const contextView = (context) => ({
    summary: context?.summary || null, version: Number(context?.version || 0),
    recentTurns: (context?.recentTurns || []).map((t) => {
        const meta = conversationMeta(t.meta);
        return { turnId: t.turnId, role: t.role, channel: t.channel, text: t.text, createdAt: t.createdAt, ...(meta ? { meta } : {}) };
    })
});
const validPair = (player, bot) => addon.botAiDialogueConvValidPair(sessionIn(player), sessionIn(bot));

function beginTurn(input = {}) {
    const inp = input || {};
    const prep = addon.botAiDialogueConvPrepareBeginTurn(
        sessionIn(inp.playerSession), sessionIn(inp.botSession), inp.channel ? String(inp.channel) : undefined,
        inp.turnId ? String(inp.turnId) : undefined, inp.text ? String(inp.text) : undefined, BotConversationStore.MAX_TEXT_CHARS, Date.now()
    );
    if (!prep.ok) return Promise.reject(new Error(prep.err));
    const { playerId, botId, channel, turnId, playerText } = prep;
    return BotConversationStore.appendTurn({
        playerId, botId, turnId, role: 'player', channel, text: playerText, requestId: inp.requestId,
        meta: { source: inp.source || channel, playerName: inp.playerSession.actor.fetchName?.() || null, botName: actorName(inp.botSession) }
    }).then((stored) => BotConversationStore.context(playerId, botId, { limit: inp.recentTurns || DEFAULT_RECENT_TURNS })
        .then((context) => ({ playerId, botId, turnId, channel, playerText, inserted: stored.inserted, conversation: context.conversation, context: contextView(context) })));
}

function recordBotReply(input = {}) {
    const inp = input || {};
    const prep = addon.botAiDialogueConvPrepareReply(
        sessionIn(inp.playerSession), sessionIn(inp.botSession), inp.channel ? String(inp.channel) : undefined,
        inp.turnId ? String(inp.turnId) : undefined, inp.text ? String(inp.text) : undefined, BotConversationStore.MAX_TEXT_CHARS
    );
    if (!prep) return Promise.resolve(false);
    const { playerId, botId, channel, text } = prep;
    return BotConversationStore.appendTurn({
        playerId, botId, turnId: inp.turnId, role: 'bot', channel, text, requestId: inp.requestId, delivered: inp.delivered !== false, meta: inp.meta || null
    }).then(() => { BotConversationSummarizer.summarize({ playerId, botId, requestId: inp.requestId }).catch(() => {}); return true; }).catch(() => false);
}

module.exports = {
    DEFAULT_RECENT_TURNS, validPair, capturePair, beginTurn, recordBotReply,
    recordFallback: (input = {}) => recordBotReply({ ...input, meta: { ...(input.meta || {}), fallback: true, reason: input.reason || 'fallback' } }),
    contextFor: (p, b, options = {}) => validPair(p, b) ? BotConversationStore.context(actorId(p), actorId(b), options).then(contextView) : Promise.reject(new Error('invalid hot dialogue pair')),
    maybeSummarize: (i = {}) => validPair(i.playerSession, i.botSession)
        ? BotConversationSummarizer.summarize({ playerId: actorId(i.playerSession), botId: actorId(i.botSession), requestId: i.requestId, threshold: i.threshold, limit: i.limit })
        : Promise.resolve({ ok: false, reason: 'invalid_hot_dialogue_pair' }),
    resetSequence: () => addon.botAiDialogueConvResetSequence()
};
