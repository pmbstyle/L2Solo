const { speech: botText, formatAlternatives } = require('./BotSpeechLanguage');
const ClanService = invoke('GameServer/Clan/ClanService');
const PartyDialogueRouter = invoke('GameServer/Bot/AI/PartyDialogueRouter');
const PartyLLMRouter = invoke('GameServer/Bot/AI/PartyLLMRouter');
const Gateway = invoke('GameServer/Bot/AI/OpenRouterGateway');
const Budget = invoke('GameServer/Bot/AI/BotInferenceBudget');
const Persona = invoke('GameServer/Bot/AI/BotPersona');
const Identity = invoke('GameServer/Bot/AI/BotServiceIdentity');
const ChatText = invoke('GameServer/Bot/AI/BotChatText');
const DialogueStyle = require('./BotDialogueStyle');
const Protocol = require('./BotDialogueProtocol');
const Knowledge = require('./BotDialogueKnowledge');
const Runner = require('./BotDialogueRunner');
const PublicHistory = require('./BotClanConversationStore');
const Conversations = require('./BotConversationService');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPvpClanSystemPrompt', 'botAiPvpClanRoundActionEnum',
    'botAiPvpClanJoinMeta', 'botAiPvpClanSelectRoute', 'botAiPvpClanEvictConversations'
])();

let turnSequence = 0;
const MAX_PENDING = 12;
const MAX_TURNS = 12;
const HISTORY_TTL_MS = 30 * 60000;
const conversations = new Map();
const isPlayerJoinRequest = (text) => invoke('GameServer/Bot/AI/PlayerPartyTakeover').isJoinRequest(text);

function isPlayer(session, clanId) {
    return !!session?.accountId && !String(session.accountId).startsWith('bot_') &&
        session.actor?.fetchIsOnline?.() === true && Number(session.actor.fetchClanId?.()) === clanId &&
        !!ClanService.findById(clanId)?.members?.some((m) => Number(m.id) === Number(session.actor.fetchId?.()));
}

function candidatesFor(clanId, playerSession) {
    const clan = ClanService.findById(clanId), BotManager = invoke('GameServer/Bot/BotManager');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState'), Roles = invoke('GameServer/Bot/AI/BotRoles');
    return (clan?.members || []).flatMap((member) => {
        const id = Number(member.id), hot = BotManager.findSessionById(id), source = hot || LifeState.cachedState(id);
        if (!source || Identity.isStaticService(source)) return [];
        if (hot && (!String(hot.accountId || '').startsWith('bot_') || hot.actor?.fetchIsOnline?.() !== true || Number(hot.actor.fetchClanId?.()) !== clanId)) return [];
        if (!hot && source.phase !== 'cold') return [];
        const role = hot ? (hot.partyRole || hot.role || Roles.inferRole(hot.actor))
            : (source.party?.role || source.stats?.role || Roles.inferRole({ fetchClassId: () => source.classId || member.classId }));
        return [{ id, name: hot?.actor.fetchName() || source.name || member.name, role, source,
            selected: Number(playerSession.actor.fetchDestId?.()) === id, puller: hot?.partyPuller === true || role === 'puller',
            companion: false, pendingInteraction: false }];
    });
}

async function append(state, turn) {
    const entry = { ...turn, turnId: turn.turnId || `clan:${state.clanId}:${Date.now()}:${++turnSequence}`, channel: 'clan_chat', at: Date.now() };
    state.recentTurns = [...state.recentTurns, entry].slice(-MAX_TURNS);
    await PublicHistory.append(state.clanId, entry);
}

function deliver(clanId, candidate, text) {
    const packet = invoke('GameServer/Network/Response').speak({ fetchId: () => candidate.id, fetchName: () => candidate.name }, { kind: 4, text });
    let recipients = 0;
    for (const member of ClanService.onlineSessions({ id: clanId })) {
        if (!isPlayer(member, clanId)) continue;
        try { member.dataSendToMe(packet); recipients += 1; } catch (error) { utils.infoWarn('ClanDialogue', 'delivery failed: %s', error.message); }
    }
    return recipients;
}

function verifyAlive(playerSession, actor, clanId, candidateId) {
    if (playerSession.actor !== actor) return { error: { ok: false, reason: 'actor_changed' } };
    if (!isPlayer(playerSession, clanId)) return { error: { ok: false, reason: 'membership_changed' } };
    const candidate = candidatesFor(clanId, playerSession).find((entry) => entry.id === candidateId);
    return candidate ? { candidate } : { error: { ok: false, reason: 'speaker_unavailable' } };
}

async function runTakeover(playerSession, candidate) {
    const res = await invoke('GameServer/Bot/AI/PlayerPartyTakeover').request({ playerSession, target: candidate.source, source: 'clan_chat' });
    const m = addon.botAiPvpClanJoinMeta(res.applied === true, res.reason || undefined, res.outcome || undefined, res.effect || undefined);
    return { response: res.reply, raw: res, actionMeta: { action: m.action, serverApplied: m.serverApplied,
        actionResult: { ok: m.ok, reason: m.reason ?? undefined, outcome: m.outcome ?? undefined, effect: m.effect ?? undefined } } };
}

function buildSchema(round, readActions) {
    return {
        name: 'clan_chat_reply',
        schema: {
            type: 'object',
            properties: {
                action: { type: 'string', enum: addon.botAiPvpClanRoundActionEnum(round.final === true, Number(round.round || 0), round.canRead === true, readActions) },
                reply: round.final ? { type: 'string', minLength: 1 } : { type: 'string' },
                ...(!round.final ? { topic: { type: 'string', enum: ['', ...Knowledge.TOPICS] }, query: { type: 'string' },
                    entityId: { type: 'integer', minimum: 0 }, page: { type: 'integer', minimum: 1, maximum: 1000 } } : {})
            },
            required: ['action', 'reply'], additionalProperties: false
        }
    };
}

async function reply(playerSession, clanId, text, state) {
    const actor = playerSession.actor;
    if (!isPlayer(playerSession, clanId)) return { ok: false, reason: 'unavailable' };
    const joinRequest = isPlayerJoinRequest(text);
    if (!joinRequest && !Gateway.isConfigured(Gateway.config())) return { ok: false, reason: 'unavailable' };
    const playerId = Number(playerSession.actor.fetchId()), candidates = candidatesFor(clanId, playerSession);
    if (!candidates.length) return { ok: false, reason: 'no_candidates' };

    const dialogueState = { recentTurns: state.recentTurns, lastDeliveredBotId: state.lastPlayerId === playerId ? state.lastDeliveredBotId : null,
        lastDeliveredAt: state.lastDeliveredAt, spokespersonId: state.spokespersonId };
    const routerEnabled = PartyLLMRouter.enabled();
    const selection = PartyDialogueRouter.select({ text, playerSession, kind: 4, candidates, dialogueState, allowSpokespersonFallback: !routerEnabled });
    const routed = !selection.candidate && routerEnabled ? await PartyLLMRouter.route({
        text, playerSession, candidates, dialogueState, channel: 'clan_chat', selectedBotId: playerSession.actor.fetchDestId?.() || null
    }) : null;
    const route = addon.botAiPvpClanSelectRoute({
        selectionCandidateId: selection.candidate?.id ?? undefined, selectionStatus: selection.status ?? undefined, selectionReason: selection.reason ?? undefined,
        routedCalled: !!routed, routedOk: !!routed?.ok, routedRoute: routed?.route ?? undefined, routedCandidateId: routed?.candidate?.id ?? undefined,
        spokespersonId: state.spokespersonId ?? undefined, candidateIds: candidates.map((c) => c.id)
    });
    if (route.earlyNone) {
        await append(state, { role: 'player', playerId, name: playerSession.actor.fetchName(), text });
        return { ok: true, delivered: false, reason: 'no_response_needed' };
    }

    let check = verifyAlive(playerSession, actor, clanId, route.candidateId);
    if (check.error) return check.error;
    let candidate = check.candidate;
    const pairTurn = await Conversations.beginTurn({ playerSession, botSession: candidate.source, channel: 'clan_chat', text, source: 'clan_chat' }).catch(() => null);
    if (playerSession.actor !== actor) return { ok: false, reason: 'actor_changed' };
    await append(state, { role: 'player', playerId, name: playerSession.actor.fetchName(), text, turnId: pairTurn?.turnId });
    check = verifyAlive(playerSession, actor, clanId, candidate.id);
    if (check.error) return check.error;
    candidate = check.candidate;

    let response, actionMeta = { action: 'say', serverApplied: false };
    if (route.clarify) {
        const names = selection.matches?.map((e) => e.name) || [];
        response = names.length > 1 ? botText('Which one do you mean: {0}?', formatAlternatives(names)) : botText('Which clan member do you mean?');
    } else if (joinRequest) {
        const tk = await runTakeover(playerSession, candidate);
        ({ response, actionMeta } = tk);
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
            console.info('BotParty :: clan join request player=%s speaker=%s party=%s result=%s applied=%s',
                playerSession.actor.fetchName?.() || 'unknown', candidate.name,
                candidate.source?.hotBackgroundPartyId || candidate.source?.party?.partyId || tk.raw.partyId || 'none',
                tk.raw.reason || 'unknown', tk.raw.applied === true);
        }
    } else {
        const clan = ClanService.findById(clanId), readActions = Knowledge.actionsFor(candidate.source);
        const src = candidate.source, botActor = src.actor, persona = src.persona || Persona.of(candidate.id);
        const payload = {
            channel: 'clan_chat', message: text, player: { id: playerId, name: playerSession.actor.fetchName() },
            clan: { id: clanId, name: clan.name, level: clan.level, leaderId: clan.leaderId },
            bot: { id: candidate.id, name: candidate.name, role: candidate.role,
                level: botActor?.fetchLevel?.() || src.level, classId: botActor?.fetchClassId?.() || src.classId,
                phase: botActor ? 'hot' : 'cold', activity: botActor?.isDead?.() ? 'dead' : src.activity || src.plan,
                persona: Knowledge.persona(src) || (persona ? { textCard: persona.textCard, dialogueVoice: persona.dialogueVoice } : null) },
            members: candidatesFor(clanId, playerSession).map((e) => ({ id: e.id, name: e.name, role: e.role })),
            recentClanTurns: state.recentTurns
        };
        const messages = Protocol.messages(addon.botAiPvpClanSystemPrompt(DialogueStyle(), readActions.includes('look_around')), payload, { publicTurns: state.recentTurns });
        const admission = Budget.reserveForBotId(candidate.id, { event: 'clan_chat', bypass: true, priority: 'interactive',
            estimatedPromptTokens: Math.ceil(JSON.stringify(messages).length / 4), maxCompletionTokens: 512 });
        const granted = admission.ready ? await admission.ready : admission;
        const reservation = granted?.reservation || admission.reservation;
        let result;
        try {
            if (!granted?.ok) return { ok: false, reason: granted?.reason || 'budget_denied' };
            if (!isPlayer(playerSession, clanId) || !candidatesFor(clanId, playerSession).some((e) => e.id === candidate.id)) {
                return { ok: false, reason: 'membership_changed' };
            }
            Budget.markStarted(reservation);
            result = await Runner.run({
                messages, initialRead: Knowledge.readForQuestion(text),
                alive: () => playerSession.actor === actor && isPlayer(playerSession, clanId) && candidatesFor(clanId, playerSession).some((e) => e.id === candidate.id),
                isRead: (action) => Knowledge.ACTIONS.includes(action),
                read: (decision) => Knowledge.execute(decision, { session: candidate.source, playerSession, publicChat: true, clanId, playerMessage: text }),
                generate: async (round) => {
                    const responseSchema = buildSchema(round, readActions);
                    const effectiveSchema = Gateway.responseSchemaForConfig(responseSchema, Gateway.config());
                    const bounded = Protocol.fitMessages(round.messages, effectiveSchema, round.maxPromptTokens);
                    if (!bounded) return { ok: false, reason: 'dialogue_prompt_budget' };
                    const value = await Gateway.request({
                        config: Gateway.config({ timeoutMs: 60000, maxTokens: 512 }),
                        requestId: `clan-chat:${clanId}:${playerId}:${Date.now()}`, sessionId: `clan-chat:${clanId}`, circuitKey: `clan-chat:${clanId}`,
                        source: 'clan_chat', playerId, botId: candidate.id, interactive: true,
                        maxCompletionTokens: round.maxCompletionTokens, maxTotalCompletionTokens: round.maxTotalCompletionTokens,
                        maxPromptTokens: round.maxPromptTokens, maxTotalPromptTokens: round.maxTotalPromptTokens,
                        messages: bounded, responseSchema, repairSchema: true
                    });
                    return value.ok ? { ...value.data, usage: value.usage, accountedPromptTokens: value.accountedPromptTokens,
                        llmTelemetry: value.telemetry, promptEstimate: Protocol.requestSize(bounded, effectiveSchema) } : value;
                }
            });
        } finally { Budget.settle(reservation, result?.usage || result?.telemetry?.usage); }
        check = verifyAlive(playerSession, actor, clanId, candidate.id);
        if (check.error) return check.error;
        if (!result || result.ok === false) return { ok: false, reason: result?.reason || 'provider_error' };
        const action = isPlayerJoinRequest(text) ? 'request_player_join_party' : result.action;
        if (action === 'request_player_join_party') ({ response, actionMeta } = await runTakeover(playerSession, candidate));
        else if (action === 'say') response = result.reply;
        else return { ok: true, delivered: false, reason: 'no_response_needed' };
    }

    check = verifyAlive(playerSession, actor, clanId, candidate.id);
    if (check.error) return check.error;
    candidate = check.candidate;
    const line = ChatText.normalize(response).slice(0, 240);
    if (!line) return { ok: true, delivered: false, reason: 'empty_reply' };
    const recipients = deliver(clanId, candidate, line);
    if (recipients) {
        await append(state, { role: 'bot', botId: candidate.id, name: candidate.name, text: line, turnId: pairTurn?.turnId });
        if (pairTurn && playerSession.actor === actor) {
            await Conversations.recordBotReply({ playerSession, botSession: candidate.source, turnId: pairTurn.turnId,
                channel: 'clan_chat', text: line, meta: { ...actionMeta, audience: 'clan', clanId } });
        }
        Object.assign(state, { lastPlayerId: playerId, lastDeliveredBotId: candidate.id, lastDeliveredAt: Date.now(), spokespersonId: candidate.id });
    }
    return { ok: true, delivered: recipients > 0, recipients, botId: candidate.id, reply: line, clarification: route.clarify };
}

function handlePlayerSpeak(playerSession, data) {
    const clanId = Number(playerSession?.actor?.fetchClanId?.() || 0), text = String(data?.text || '').trim().slice(0, 500);
    if (Number(data?.kind) !== 4 || !text || !clanId || !isPlayer(playerSession, clanId) ||
        (!isPlayerJoinRequest(text) && !Gateway.isConfigured(Gateway.config()))) return Promise.resolve({ ok: false, reason: 'unavailable' });
    const now = Date.now();
    const evict = addon.botAiPvpClanEvictConversations(
        [...conversations.values()].map((s) => ({ clanId: s.clanId, pending: s.pending, updatedAt: s.updatedAt })),
        conversations.has(clanId), conversations.get(clanId)?.pending || 0, now
    );
    for (const id of evict.expiredClanIds) conversations.delete(id);
    if (evict.evictIdleClanId != null) conversations.delete(evict.evictIdleClanId);
    if (evict.busy) return Promise.resolve({ ok: false, reason: 'busy' });

    let state = conversations.get(clanId);
    if (!state) {
        state = { clanId, recentTurns: [], pending: 0, tail: Promise.resolve(), updatedAt: now };
        const fresh = state;
        state.ready = PublicHistory.recent(clanId, { since: now - HISTORY_TTL_MS, limit: MAX_TURNS }).then((turns) => { fresh.recentTurns = turns; });
        conversations.set(clanId, state);
    }
    state.pending += 1;
    state.updatedAt = now;
    const actor = playerSession.actor;
    const run = state.tail.then(async () => {
        await state.ready;
        return playerSession.actor === actor ? reply(playerSession, clanId, text, state) : { ok: false, reason: 'actor_changed' };
    }).catch((error) => { utils.infoWarn('ClanDialogue', 'chat failed: %s', error.message); return { ok: false, reason: 'chat_error' }; })
        .finally(() => { state.pending -= 1; state.updatedAt = Date.now(); });
    state.tail = run;
    return run;
}

module.exports = { handlePlayerSpeak, candidatesFor, MAX_PENDING, MAX_TURNS };