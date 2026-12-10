const { speech: botText } = require('./BotSpeechLanguage');
const BotConversationService = invoke('GameServer/Bot/AI/BotConversationService');
const BotContextAssembler = invoke('GameServer/Bot/AI/BotContextAssembler');
const BotAgentTools = invoke('GameServer/Bot/AI/BotAgentTools');
const LangfuseTracing = invoke('GameServer/Bot/AI/LangfuseTracing');
const PartyDialogueState = invoke('GameServer/Bot/AI/PartyDialogueState');

function recordDeliveredReply(input, turn, reply) {
    if (!reply || !input?.playerSession || !input?.botSession) return;
    PartyDialogueState.recordDeliveredReply(input.playerSession, input.botSession, reply, {
        turnId: turn?.turnId || input.turnId || input.requestId || null,
        channel: turn?.channel || input.channel || input.source || 'hot_dialogue'
    });
}

function fallbackText(botSession, reason) {
    const plan = botSession?.plan || 'hunting';
    if (reason === 'timeout') return botText("Give me a moment. I am still sorting things out.");
    if (reason === 'no_visible_real_players') return botText("I cannot hear you clearly from here. I am {0} right now.", botText(plan));
    return botText("I hear you. I am {0} right now.", botText(plan));
}

function deliverFallback(input, turn, reason) {
    const playerActor = input.playerSession?.actor, botActor = input.botSession?.actor;
    const alive = () => input.playerSession?.actor === playerActor && input.botSession?.actor === botActor;
    const pair = BotConversationService.capturePair(input);
    const BotManager = invoke('GameServer/Bot/BotManager');
    const reply = fallbackText(input.botSession, reason);
    const botId = input.botSession?.actor?.fetchId?.() || input.botSession?.accountId || null;
    const playerId = input.playerSession?.actor?.fetchId?.() || null;
    const turnId = turn?.turnId || input.turnId || input.requestId || null;
    const channel = turn?.channel || input.channel || input.source || 'hot_dialogue';
    const metadata = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? ({
        event: 'player_chat',
        source: input.source || channel,
        channel,
        botId,
        playerId,
        turnId,
        requestId: input.requestId || turnId,
        sessionId: `hot-bot:${botId || 'unknown'}:player:${playerId || 'unknown'}`,
        providerOutcome: reason || 'fallback',
        preProviderFallback: true
    }) : null;
    let delivered = false;
    let persisted = false;
    const fallbackResult = (traceError = null) => ({
        ok: delivered,
        started: false,
        applied: false,
        reason: reason || 'fallback',
        reply,
        delivered,
        persisted,
        traceOutput: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? ({
            providerOutcome: reason || 'fallback',
            requestedAction: null,
            toolOutcome: null,
            applied: false,
            playerVisibleReply: delivered ? reply : null,
            replyDelivered: delivered,
            traceError: traceError?.message || null
        }) : null
    });

    return LangfuseTracing.withRootObservation(
        'hot-bot.dialogue',
        (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? ({
            event: 'player_chat',
            playerMessage: turn?.playerText || input.text || '',
            conversation: turn?.context || null
        }) : null,
        metadata,
        async () => {
            const delivery = await LangfuseTracing.withObservation(
                'bot.reply.deliver',
                (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? ({ action: 'fallback', reply, reason: reason || 'fallback' }) : null,
                metadata,
                async () => {
                    if (!alive()) return { ok: false, delivered: false };
                    BotManager.botTell(input.botSession, input.playerSession, reply, { channel });
                    delivered = true;
                    recordDeliveredReply(input, turn, reply);
                    return { ok: true, reply, delivered: true };
                },
                'chain'
            );
            persisted = turnId && delivered
                ? await LangfuseTracing.withObservation(
                    'bot.conversation.persist',
                    (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? ({ botId, playerId, turnId, fallback: true }) : null,
                    metadata,
                    () => BotConversationService.recordFallback({
                        ...pair,
                        turnId,
                        channel,
                        text: reply,
                        reason
                    }),
                    'chain'
                )
                : false;
            delivered = delivery?.delivered === true;
            persisted = persisted === true;
            return fallbackResult();
        },
        'agent'
    ).catch(async (traceError) => {
        utils.infoWarn('Langfuse', 'fallback trace failed for %s: %s', input.botSession?.actor?.fetchName?.() || 'bot', traceError.message);
        if (!delivered && alive()) {
            try {
                BotManager.botTell(input.botSession, input.playerSession, reply, { channel });
                delivered = true;
                recordDeliveredReply(input, turn, reply);
            } catch (_) {
                delivered = false;
            }
        }
        if (turnId && delivered && !persisted) {
            persisted = await BotConversationService.recordFallback({
                ...pair,
                turnId,
                channel,
                text: reply,
                reason
            }).catch(() => false);
        }
        return fallbackResult(traceError);
    });
}

async function executePartyJoin(input, turn) {
    const playerActor = input.playerSession.actor, botActor = input.botSession.actor;
    const Takeover = invoke('GameServer/Bot/AI/PlayerPartyTakeover');
    const BotManager = invoke('GameServer/Bot/BotManager');
    const result = await Takeover.request({
        playerSession: input.playerSession,
        target: input.botSession,
        source: input.source || input.channel || 'hot_dialogue'
    });
    if (input.playerSession.actor !== playerActor || input.botSession.actor !== botActor) return { ok: false, reason: 'actor_changed' };
    const reply = result.reply || botText("We cannot change the party right now.");
    BotManager.botTell(input.botSession, input.playerSession, reply, { channel: turn.channel });
    recordDeliveredReply(input, turn, reply);
    await BotConversationService.recordBotReply({
        playerSession: input.playerSession,
        botSession: input.botSession,
        turnId: turn.turnId,
        channel: turn.channel,
        text: reply,
        requestId: input.requestId,
        meta: {
            deterministic: true,
            action: 'request_player_join_party',
            reason: result.reason || null,
            applied: result.applied === true
        }
    });
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
        'BotParty :: chat join request player=%s speaker=%s party=%s result=%s applied=%s',
        input.playerSession.actor.fetchName?.() || 'unknown',
        input.botSession.actor.fetchName?.() || 'unknown',
        input.botSession.hotBackgroundPartyId || result.partyId || 'none',
        result.reason || 'unknown',
        result.applied === true
    );
    return {
        ok: result.ok === true,
        started: false,
        applied: result.applied === true,
        reason: result.reason,
        reply,
        delivered: true,
        actionResult: result
    };
}

function route(input = {}) {
    if (!BotConversationService.validPair(input.playerSession, input.botSession)) {
        return Promise.resolve({ ok: false, reason: 'invalid_hot_pair' });
    }

    const playerActor = input.playerSession.actor;
    const botActor = input.botSession.actor;
    let turnForFallback = null;
    return BotConversationService.beginTurn(input).then((turn) => {
        turnForFallback = turn;
        if (input.playerSession.actor !== playerActor || input.botSession.actor !== botActor) return { ok: false, reason: 'actor_changed' };
        const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
        Promise.resolve(BotSocialMemory.recordEvent(
            input.playerSession,
            input.botSession,
            'chat',
            input.channel || input.source || 'hot_dialogue'
        )).catch(() => {});

        const Takeover = invoke('GameServer/Bot/AI/PlayerPartyTakeover');
        if (input.botSession.hotBackgroundPartyId && Takeover.isJoinRequest(turn.playerText)) {
            return executePartyJoin(input, turn);
        }

        const BotBrain = invoke('GameServer/Bot/AI/BotBrain');
        const BotAI = invoke('GameServer/Bot/BotAI');
        const status = BotAI.getStatus(input.botSession);
        const requestContext = {
            playerSession: input.playerSession,
            playerActor,
            source: input.source || input.channel || 'hot_dialogue',
            channel: turn.channel,
            requestId: input.requestId,
            conversation: turn.context,
            conversationTurn: turn,
            worldRevision: BotAgentTools.worldRevision(input.botSession),
            allowFallback: input.allowFallback !== false,
            queued: input.queued === true
        };

        return BotContextAssembler.assemble({
            session: input.botSession,
            status,
            text: turn.playerText,
            requestContext
        }).then((assembledContext) => {
            if (input.playerSession.actor !== playerActor || input.botSession.actor !== botActor) return { ok: false, reason: 'actor_changed' };
            const started = BotBrain.maybeThink(
                input.botSession,
                'player_chat',
                status,
                turn.playerText,
                { ...requestContext, assembledContext }
            );

            if (!started && input.allowFallback !== false) {
                return deliverFallback(input, turn, 'not_started');
            }
            return { ok: true, started, queued: input.queued === true, turn, assembledContext };
        });
    }).catch((error) => {
        if (input.playerSession.actor !== playerActor || input.botSession.actor !== botActor) return { ok: false, reason: 'actor_changed' };
        if (input.allowFallback === false || !input.playerSession?.actor || !input.botSession?.actor) {
            return { ok: false, reason: 'conversation_error' };
        }
        if (turnForFallback) {
            return deliverFallback(input, turnForFallback, 'conversation_error').then((result) => ({
                ...result,
                error: error.message
            }));
        }
        return deliverFallback(input, {
            turnId: input.turnId || input.requestId || null,
            channel: input.channel || input.source || 'hot_dialogue',
            playerText: input.text || '',
            context: null
        }, 'conversation_error').then((result) => ({
            ...result,
            error: error.message
        }));
    });
}

module.exports = {
    route,
    fallbackText
};
