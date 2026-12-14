const DiagnosticConfig = require('../Population/PopulationConfig');
const BotBrainContext = invoke('GameServer/Bot/AI/BotBrainContext');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const Protocol = require('./BotDialogueProtocol');
const Knowledge = require('./BotDialogueKnowledge');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPvpContextEstimateTokens', 'botAiPvpContextTrimText',
    'botAiPvpContextClassifyIntent', 'botAiPvpContextPrepareJournal'
])();

const DEFAULT_BUDGET = 1200;
const HARD_MAX_TOKENS = 1800;
const trimText = (value, max) => addon.botAiPvpContextTrimText(value ? String(value) : undefined, max);

function estimateTokens(value) {
    if (value === null || value === undefined) return 0;
    const serialized = typeof value === 'string' ? value : JSON.stringify(value);
    return addon.botAiPvpContextEstimateTokens(String(serialized || '').length);
}

function compactTurnMeta(meta = {}) {
    const result = {};
    for (const key of ['action', 'reason', 'providerOutcome', 'serverApplied']) {
        if (meta[key] !== undefined && meta[key] !== null) result[key] = meta[key];
    }
    if (meta.actionResult && typeof meta.actionResult === 'object') {
        result.actionResult = { ok: meta.actionResult.ok === true, reason: meta.actionResult.reason || null,
            outcome: meta.actionResult.outcome || null, effect: meta.actionResult.effect || null };
    }
    return Object.keys(result).length ? result : null;
}

const compactRecentTurns = (turns, max = 8) => (turns || []).slice(-max).map((turn) => {
    const meta = compactTurnMeta(turn.meta);
    return meta ? { role: turn.role, channel: turn.channel, text: trimText(turn.text, 240), createdAt: turn.createdAt, meta }
        : { role: turn.role, channel: turn.channel, text: trimText(turn.text, 240), createdAt: turn.createdAt };
});

async function assemble(input = {}) {
    const { session, status, text = '', requestContext = {} } = input;
    const budget = Math.max(240, Number(input.budget || DEFAULT_BUDGET));
    const hardMaxTokens = Math.max(budget, Number(input.hardMaxTokens || HARD_MAX_TOKENS));
    const conversation = requestContext.conversation || null;
    const recentTurns = conversation?.recentTurns || [];
    const merchantSlice = session?.plan === 'merchant';
    const { itemFollowup, itemIntent, skillIntent } = addon.botAiPvpContextClassifyIntent({
        text: String(text || ''), merchantSlice,
        textRequestsInventory: BotBrainContext.textRequestsInventory(text),
        recentHasInventoryRequest: recentTurns.slice(-4).some((t) => BotBrainContext.textRequestsInventory(t?.text)),
        learnedSkillNames: (session?.actor?.skillset?.fetchSkills?.() || []).map((s) => String(s.model?.name || ''))
    });

    let bot;
    try {
        bot = merchantSlice
            ? BotBrainContext.compactMerchantStatus(session, status, requestContext.playerSession)
            : BotBrainContext.compactStatus(session, status, text, { includeInventory: itemIntent, includeSkills: skillIntent, includeEquipment: itemIntent || skillIntent });
    } catch {
        bot = merchantSlice && status?.available
            ? { available: true, name: status.name || session?.actor?.fetchName?.() || 'merchant', level: status.level || null,
                mode: status.mode || 'merchant', market: null, persona: status.persona || null, social: status.social || null }
            : status || { available: false };
    }

    const rawJournal = session?.actor?.fetchId ? await BotEventJournal.search({
        playerId: requestContext.playerSession?.actor?.fetchId?.() || requestContext.playerId,
        botId: session.actor.fetchId(), includeCombat: false, limit: input.journalLimit || 10
    }) : [];
    const jPrep = addon.botAiPvpContextPrepareJournal(rawJournal.map((e) => ({
        eventType: String(e.eventType || ''), summary: String(e.summary || ''), count: Number(e.count || 1), weight: Number(e.weight || 1)
    })), merchantSlice, input.journalLimit || 10);
    const journal = jPrep.keptIndices.map((idx) => rawJournal[idx]);

    if (requestContext.playerSession && session) bot = { ...bot, social: await Knowledge.relationship(requestContext.playerSession, session) };
    if (session) bot = { ...bot, ...await Knowledge.selfContext(session, text, conversation || {}) };

    const fragments = [{ id: 'authoritative_events', value: jPrep.compacted.map((c) => ({
        type: c.eventType, summary: c.summary, count: c.count, weight: c.weight, updatedAt: rawJournal[c.origIdx].updatedAt
    })) }];
    const bounded = Protocol.fitContext({
        bot, contextFragments: fragments,
        conversation: { summary: conversation?.summary ? trimText(conversation.summary, 1200) : null, recentTurns: compactRecentTurns(recentTurns, input.recentTurns || 8) }
    }, hardMaxTokens);
    const selected = bounded.contextFragments || [], estimatedTokens = estimateTokens(bounded);

    return {
        bot: bounded.bot, conversation: bounded.conversation, fragments: selected, omitted: bounded.omitted,
        journal, estimatedTokens, budget, hardMaxTokens,
        telemetry: DiagnosticConfig.developerDiagnostics ? {
            fragmentCount: selected.length, included: selected.map((f) => f.id), itemIntent, itemFollowup, skillIntent,
            contextSlice: merchantSlice ? 'merchant' : 'general', journalCount: journal.length, estimatedTokens
        } : { enabled: false }
    };
}

module.exports = { DEFAULT_BUDGET, HARD_MAX_TOKENS, estimateTokens, assemble };