const { speech: botText, formatNumber } = require('./BotSpeechLanguage');
const ActorQueries = require('../../World/ActorSpatialQueries');
const posture = invoke('GameServer/Actor/Generics/Posture');
const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const BotPkLock = require('./BotPkLock');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const BotBuffs = invoke('GameServer/Bot/AI/BotBuffs');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotSkillCapabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities');
const BotSupportPlanner = invoke('GameServer/Bot/AI/BotSupportPlanner');
const BotToolRegistry = invoke('GameServer/Bot/AI/BotToolRegistry');
const BotCombatUtility = invoke('GameServer/Bot/AI/BotCombatUtility');
const BotEquipmentUpgrade = invoke('GameServer/Bot/AI/BotEquipmentUpgrade');
const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');
const HotBotPolicyOverlay = invoke('GameServer/Bot/AI/HotBotPolicyOverlay');
const Attack = invoke('GameServer/Actor/Attack');
const BotTradeService = invoke('GameServer/Bot/BotTradeService');
const BotNegotiationService = invoke('GameServer/Bot/Economy/BotNegotiationService');
const BotAvailability = invoke('GameServer/Bot/AI/BotAvailability');

const ACTIONS = [
    'none',
    'say',
    'follow_player',
    'regroup_party',
    'stay_party',
    'stay_here',
    'hunt',
    'rest',
    'shop',
    'fetch_resources',
    'move_to_spot',
    'buff_target',
    'set_buff_policy',
    'heal_target',
    'set_pull_policy',
    'stop_pulling_and_return',
    'assign_puller',
    'unassign_puller',
    'set_skill_priority',
    'clear_skill_priority',
    'set_combat_stance',
    'list_safe_loadouts',
    'equip_candidate',
    'optimize_equipment',
    'list_party_candidates',
    'request_player_join_party',
    'propose_trade',
    'give_resources',
    'offer_resources',
    'update_trade_offer',
    'cancel_trade',
    'quote_item',
    'counter_offer',
    'accept_price',
    'decline_price',
    'open_negotiated_trade'
];
const NON_MUTATING_ACTIONS = new Set(['none', 'say', 'list_safe_loadouts', 'list_party_candidates']);

const PK_LOCKED_ACTIONS = new Set([
    'follow_player', 'regroup_party', 'stay_party', 'stay_here', 'hunt', 'rest', 'shop', 'fetch_resources', 'move_to_spot',
    'set_pull_policy', 'assign_puller', 'unassign_puller',
    'stop_pulling_and_return',
    'set_skill_priority', 'clear_skill_priority', 'set_combat_stance',
    'list_safe_loadouts', 'equip_candidate', 'optimize_equipment', 'list_party_candidates', 'request_player_join_party',
    'propose_trade', 'give_resources', 'offer_resources', 'update_trade_offer', 'cancel_trade',
    'quote_item', 'counter_offer', 'accept_price', 'decline_price', 'open_negotiated_trade'
]);

function clean(text) {
    const BotChatText = invoke('GameServer/Bot/AI/BotChatText');
    return BotChatText.normalize(text).slice(0, BotChatText.DEFAULT_LINE_LIMIT * BotChatText.DEFAULT_MAX_LINES);
}

function isRealPlayer(session) {
    return session &&
        session.actor &&
        session.actor.fetchIsOnline() &&
        session.accountId &&
        !session.accountId.startsWith('bot_');
}

function findVisiblePlayerByName(name, visiblePlayers) {
    if (!name) return null;

    const lookup = String(name).toLowerCase();
    const visible = visiblePlayers.find((player) => player.name.toLowerCase() === lookup);
    if (!visible) return null;

    const World = invoke('GameServer/World/World');
    const session = ActorQueries.byId(World, visible.id);
    return session && isRealPlayer(session) && session.actor.fetchId() === visible.id ? session : null;
}

function responseTargetSession(decision, visiblePlayers) {
    return findVisiblePlayerByName(decision?.targetPlayerName, visiblePlayers) ||
        findVisiblePlayerByName(visiblePlayers[0]?.name, visiblePlayers);
}

function say(session, text, targetSession = null, requestContext = null) {
    const line = clean(text);
    if (!line) return false;

    const BotAI = invoke('GameServer/Bot/BotAI');
    if (targetSession) {
        BotAI.tell(session, targetSession, line, { channel: requestContext?.channel });
    } else {
        BotAI.say(session, line);
    }
    return true;
}

function replyOutcome(session, text, targetSession = null, requestContext = null) {
    const line = clean(text);
    if (requestContext?.deferReply) return { replyDelivered: false, playerVisibleReply: null };
    const replyDelivered = line ? say(session, line, targetSession, requestContext) : false;
    return {
        replyDelivered,
        playerVisibleReply: replyDelivered ? line : null
    };
}

function applyMoveToSpot(session, bot, spotId, player = null) {
    if (session.partyCompanion === true && session.followPlayerSession) {
        return false;
    }

    const spot = SpotService.findById(spotId);
    if (!spot) return false;

    const assignedSpot = SpotService.assignSpot(session, spot);
    const targetLoc = SpotService.randomPointNear(spot);
    session.initialSpawnCoord = { ...assignedSpot.center };
    session.noTargetTicks = 0;
    // The player named the spot: it is the held earning answer (a
    // player_command; no search), so the spot held before no longer pulls the bot
    // back. Raised after the move's own post, whose moved_by_world it answers. by: the
    // player who gave it, told if a stronger arrival displaces the bot there.
    invoke('GameServer/Bot/AI/DecisionEvents').raiseDecision(session, 'player_command',
        { payload: { spotId: String(spot.id), at: Date.now(), by: Number(player?.actor?.fetchId?.()) || 0 } });

    bot.moveTo({
        from: { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() },
        to: targetLoc
    });

    return true;
}

function isPartyCompanionOf(session, targetSession) {
    return session.partyCompanion === true && session.followPlayerSession === targetSession;
}

function approachPlayer(session, bot, targetSession) {
    const player = targetSession?.actor;
    if (!player) return false;

    const dx = player.fetchLocX() - bot.fetchLocX();
    const dy = player.fetchLocY() - bot.fetchLocY();
    const dist = Math.sqrt(dx * dx + dy * dy);
    if (dist <= 350) return true;

    bot.moveTo({
        from: { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() },
        to: {
            locX: player.fetchLocX() + utils.oneFromSpan(-80, 80),
            locY: player.fetchLocY() + utils.oneFromSpan(-80, 80),
            locZ: player.fetchLocZ()
        }
    });

    return true;
}

function distance2d(a, b) {
    const dx = a.fetchLocX() - b.fetchLocX();
    const dy = a.fetchLocY() - b.fetchLocY();
    return Math.sqrt(dx * dx + dy * dy);
}

function applyBuffTarget(session, bot, decision, targetSession) {
    const offer = invoke('GameServer/Bot/Economy/BuffService').quote(targetSession, session);
    return { applied: offer.ok === true, reason: offer.ok ? 'buff_quote' : 'buff_unavailable' };
}

function clearChatArrival(session, reason) {
    try { invoke('GameServer/Bot/AI/ChatArrivalState').clear(session, reason); } catch (_) { /* optional movement overlay */ }
}

function applyHealTarget(session, bot, decision, targetSession) {
    const target = targetSession?.actor;
    if (!target) return { applied: false, reason: 'invalid_heal_target' };
    if (!BotRoles.isHealer(bot)) return { applied: false, reason: 'bot_cannot_heal' };
    const skill = BotSkillCapabilities.healSkill(bot);
    if (!skill) return { applied: false, reason: 'heal_not_learned' };
    if (bot.fetchMp() < skill.fetchConsumedMp()) return { applied: false, reason: 'low_mp_for_heal' };
    if (distance2d(bot, target) > 900) return { applied: false, reason: 'target_too_far' };

    const BotPartyChat = invoke('GameServer/Bot/AI/BotPartyChat');
    BotPartyChat.expectSkillResult(session, {
        target,
        targetSession,
        skill,
        kind: 'heal'
    });
    invoke(path.actor).skillExec(session, bot, { id: target.fetchId(), selfId: skill.fetchSelfId(), ctrl: false });

    return { applied: true, reason: 'heal_requested' };
}

function executeLegacy(session, decision, visiblePlayers, requestContext = null) {
    const bot = session.actor;
    if (!bot || !decision || Number(decision.confidence || 0) < 0.45) {
        return { applied: false, reason: 'low_confidence_or_missing_context' };
    }

    const action = decision.action;
    const targetSession = decision.action === 'say' && requestContext?.playerSession?.actor
        ? requestContext.playerSession : responseTargetSession(decision, visiblePlayers);

    // A chaotic character remains autonomous.  Chat may make it talk, but may
    // never turn it into a callable companion or redirect its hunting route.
    if (BotPkLock.isPkLocked(session, action, PK_LOCKED_ACTIONS)) {
        return { applied: false, reason: 'pk_hunting_autonomous' };
    }

    if (action === 'none') {
        return { applied: true, reason: 'none' };
    }
    if (action === 'say') {
        const reply = replyOutcome(session, decision.reply, targetSession, requestContext);
        return { applied: reply.replyDelivered, reason: 'say', ...reply };
    }
    if (action === 'follow_player') {
        if (!targetSession) return { applied: false, reason: 'missing_target_player' };
        posture(session, bot, false);
        if (isPartyCompanionOf(session, targetSession)) {
            clearChatArrival(session, 'party_follow');
            session.plan = 'following';
            session.botStay = false;
            const reply = replyOutcome(session, decision.reply || `Following you, ${targetSession.actor.fetchName()}!`, targetSession, requestContext);
            return { applied: true, reason: 'follow_player', outcome: 'pending', effect: 'approach_requested', ...reply };
        } else {
            const ChatArrivalState = invoke('GameServer/Bot/AI/ChatArrivalState');
            ChatArrivalState.start(session, targetSession, {
                reason: 'player_chat_follow',
                persistent: true,
                stopOnArrival: true
            });
            approachPlayer(session, bot, targetSession);
            const reply = replyOutcome(session, decision.reply || `Coming closer. Invite me if you want party follow.`, targetSession, requestContext);
            return { applied: true, reason: 'follow_player', outcome: 'pending', effect: 'approach_requested', ...reply };
        }
    }
    if (action === 'stay_here') {
        clearChatArrival(session, 'stay_here');
        session.botStay = true;
        session.stayLocation = {
            locX: bot.fetchLocX(),
            locY: bot.fetchLocY(),
            locZ: bot.fetchLocZ()
        };
        if (session.followPlayerSession && session.partyCompanion === true) {
            session.plan = 'following';
        }
        const reply = replyOutcome(session, decision.reply || 'Holding this position.', targetSession, requestContext);
        return { applied: true, reason: 'stay_here', ...reply };
    }
    if (action === 'hunt') {
        clearChatArrival(session, 'hunt');
        posture(session, bot, false);
        if (session.partyCompanion === true && session.followPlayerSession) {
            session.plan = 'hunting';
            session.botStay = false;
            const reply = replyOutcome(session, decision.reply || 'Hunting with the party.', targetSession, requestContext);
            return { applied: true, reason: 'party_hunt', ...reply };
        }

        session.plan = 'hunting';
        session.followPlayerSession = null;
        session.partyCompanion = false;
        session.botStay = false;
        refreshPartyMemberships([session], invoke);
        const reply = replyOutcome(session, decision.reply, targetSession, requestContext);
        return { applied: true, reason: 'hunt', ...reply };
    }
    if (action === 'rest') {
        clearChatArrival(session, 'rest');
        const hpRatio = bot.fetchHp() / Math.max(1, bot.fetchMaxHp());
        const mpRatio = bot.fetchMp() / Math.max(1, bot.fetchMaxMp());
        const partyReady = session.partyCompanion === true && session.followPlayerSession &&
            !BotRoles.shouldRestForMana(bot);
        if (hpRatio >= 0.95 && (partyReady || mpRatio >= 0.95)) {
            delete session.explicitRestOrder;
            posture(session, bot, false);
            session.currentTargetId = undefined;
            if (session.partyCompanion === true && session.followPlayerSession) {
                session.plan = 'following';
            } else {
                session.plan = 'hunting';
            }
            const reply = replyOutcome(session, decision.reply || botText("I'm already recovered."), targetSession, requestContext);
            return { applied: true, reason: 'already_recovered', ...reply };
        }

        session.plan = 'resting';
        session.explicitRestOrder = true;
        session.currentTargetId = undefined;
        bot.unselect();
        posture(session, bot, true);
        const reply = replyOutcome(session, decision.reply, targetSession, requestContext);
        return { applied: true, reason: 'rest', ...reply };
    }
    if (action === 'shop') {
        if (session.partyCompanion === true && session.followPlayerSession) {
            return { applied: false, reason: 'party_companion_cannot_shop_now' };
        }
        clearChatArrival(session, 'shop');
        const travelMode = invoke('GameServer/Bot/AI/BotTownTravel').request(
            session, bot, invoke('GameServer/Bot/BotAI'), 'player_chat_restock', { announce: false, forced: true });
        if (!['escape', 'walk', 'deferred'].includes(travelMode)) return { applied: false, reason: 'restock_unavailable' };
        const reply = replyOutcome(session, decision.reply, targetSession, requestContext);
        return { applied: true, reason: travelMode === 'deferred' ? 'shop_after_combat' : 'shop',
            outcome: 'pending', effect: 'restock_requested', travelMode, ...reply };
    }
    if (action === 'move_to_spot') {
        if (session.partyCompanion === true && session.followPlayerSession) {
            return { applied: false, reason: 'party_companion_stays_with_party' };
        }
        clearChatArrival(session, 'move_to_spot');

        const applied = applyMoveToSpot(session, bot, decision.spotId, requestContext?.playerSession || targetSession);
        const reply = applied ? replyOutcome(session, decision.reply, targetSession, requestContext) : { replyDelivered: false, playerVisibleReply: null };
        return { applied, reason: applied ? 'move_to_spot' : 'invalid_spot',
            ...(applied ? { outcome: 'pending', effect: 'travel_requested' } : {}), ...reply };
    }
    if (action === 'buff_target') {
        return applyBuffTarget(session, bot, decision, targetSession);
    }
    if (action === 'heal_target') {
        return applyHealTarget(session, bot, decision, targetSession);
    }

    return { applied: false, reason: `unknown_action:${action}` };
}

function partyLeaderFor(session) {
    return session?.partyCompanion === true && session.followPlayerSession
        ? session.followPlayerSession
        : null;
}

function isAuthorizedPartyLeader(context) {
    const session = context?.session;
    const player = context?.requestContext?.playerSession;
    const leader = partyLeaderFor(session);
    if (!leader?.actor || !player?.actor || !player.actor.fetchIsOnline?.()) return false;
    if (String(player.accountId || '').startsWith('bot_')) return false;
    return Number(player.actor.fetchId?.()) === Number(leader.actor.fetchId?.());
}

function isAuthorizedPartyJoinRequester(context) {
    const player = context?.requestContext?.playerSession;
    return !!context?.session?.hotBackgroundPartyId && !!player?.actor
        && player.actor.fetchIsOnline?.() !== false
        && !String(player.accountId || '').startsWith('bot_');
}

function requestPlayerJoinParty(context) {
    const playerSession = context?.requestContext?.playerSession;
    return invoke('GameServer/Bot/AI/PlayerPartyTakeover').request({
        playerSession,
        target: context.session,
        source: context?.requestContext?.source || 'hot_chat'
    }).then((result) => ({
        ...result,
        playerVisibleReply: result.reply || null
    }));
}

function controllerContext(context, policyContext = {}) {
    const player = context?.requestContext?.playerSession;
    return {
        ownerId: player?.actor?.fetchId?.() || null,
        ownerName: player?.actor?.fetchName?.() || null,
        ownerSession: player || null,
        reason: context?.decision?.reason || 'player_policy_request',
        ttlMs: context?.decision?.policyTtlMs,
        ...policyContext
    };
}

function policyActionResult(session, patch, context, reason, policyContext = {}) {
    const policy = HotBotPolicyOverlay.set(session, patch, controllerContext(context, policyContext));
    return { applied: true, reason, policy: HotBotPolicyOverlay.status(session) || policy };
}

function inheritedPullRestore(session, current) {
    const existing = HotBotPolicyOverlay.get(session);
    const applied = existing?.pullApplied;
    if (!existing || !applied) return null;
    if (String(current?.pullMode || 'auto') !== String(applied.mode || 'auto') ||
        Number(current?.pullerId || 0) !== Number(applied.pullerId || 0)) {
        return null;
    }
    return existing.pullRestore || null;
}

function applyPullPolicy(context) {
    const session = context.session;
    const leader = partyLeaderFor(session);
    if (!leader) return { applied: false, reason: 'not_a_party_companion' };

    const current = PartyCompanionService.getSettings(leader);
    const inheritedRestore = inheritedPullRestore(session, current);
    const requestedPermission = String(context.decision.pullPermission || '').toLowerCase();
    const requestedMode = String(context.decision.pullMode || '').toLowerCase();
    const permission = ['allow', 'deny'].includes(requestedPermission)
        ? requestedPermission
        : requestedMode === 'off' ? 'deny' : 'allow';
    const mode = permission === 'deny'
        ? 'off'
        : ['auto', 'leader', 'bot'].includes(requestedMode) ? requestedMode : (current.pullMode || 'auto');
    if (mode === 'bot' && !session.actor) return { applied: false, reason: 'puller_not_available' };

    const pullerId = mode === 'bot' ? Number(session.actor.fetchId()) : null;
    PartyCompanionService.updateSettings(leader, { pullMode: mode, pullerId });
    PartyCompanionService.refreshPanel(leader);
    return policyActionResult(session, {
        pull: { permission, mode, pullerId }
    }, context, `pull_policy:${permission}:${mode}`, {
        pullRestore: inheritedRestore || {
            pullMode: current.pullMode || 'auto',
            pullerId: current.pullerId
        }
    });
}

function assignPuller(context) {
    const session = context.session;
    const leader = partyLeaderFor(session);
    if (!leader || !session.actor) return { applied: false, reason: 'not_a_party_companion' };
    const requestedId = Number(context.decision.pullerId || 0);
    if (requestedId && requestedId !== Number(session.actor.fetchId())) return { applied: false, reason: 'puller_must_be_target' };

    const current = PartyCompanionService.getSettings(leader);
    const inheritedRestore = inheritedPullRestore(session, current);
    PartyCompanionService.updateSettings(leader, {
        pullMode: 'bot',
        pullerId: session.actor.fetchId()
    });
    PartyCompanionService.refreshPanel(leader);
    return policyActionResult(session, {
        pull: { permission: 'allow', mode: 'bot', pullerId: session.actor.fetchId() }
    }, context, 'puller_assigned', {
        pullRestore: inheritedRestore || {
            pullMode: current.pullMode || 'auto',
            pullerId: current.pullerId
        }
    });
}

function unassignPuller(context) {
    const session = context.session;
    const leader = partyLeaderFor(session);
    if (!leader || !session.actor) return { applied: false, reason: 'not_a_party_companion' };
    const settings = PartyCompanionService.getSettings(leader);
    if (settings.pullMode !== 'bot' || Number(settings.pullerId || 0) !== Number(session.actor.fetchId())) {
        return { applied: true, reason: 'puller_not_assigned' };
    }

    // Unassigning one member returns to the existing automatic policy. It
    // never turns pull off globally and never silently assigns another bot.
    const inheritedRestore = inheritedPullRestore(session, settings);
    PartyCompanionService.updateSettings(leader, { pullMode: 'auto', pullerId: null });
    PartyCompanionService.refreshPanel(leader);
    return policyActionResult(session, {
        pull: { permission: 'allow', mode: 'auto', pullerId: null }
    }, context, 'puller_unassigned', {
        pullRestore: inheritedRestore || {
            pullMode: settings.pullMode || 'auto',
            pullerId: settings.pullerId
        }
    });
}

function stopPullingAndReturn(context) {
    const session = context.session;
    const leader = partyLeaderFor(session);
    if (!leader) return { applied: false, reason: 'not_a_party_companion' };

    const policy = applyPullPolicy({
        ...context,
        decision: {
            ...context.decision,
            pullPermission: 'deny',
            pullMode: 'off'
        }
    });
    if (!policy.applied) return policy;

    clearChatArrival(session, 'leader_requested_stop_pulling_and_return');
    session.botStay = false;
    session.plan = 'following';
    const approached = approachPlayer(session, session.actor, leader);
    return {
        ...policy,
        reason: 'pulling_stopped_returning',
        effect: approached ? 'pull_disabled_and_return_started' : 'pull_disabled_return_pending'
    };
}

function regroupParty(context) {
    const leader = partyLeaderFor(context.session);
    if (!leader) return { applied: false, reason: 'not_a_party_companion' };
    const result = PartyCompanionService.beginRegroup(leader, {
        radius: context.decision.regroupRadius,
        requestedBy: context.requestContext?.playerSession?.actor?.fetchId?.()
    });
    if (!result.ok) return { applied: false, reason: result.reason };
    return {
        applied: true,
        reason: 'party_regroup_started',
        effect: 'pull_paused_and_party_approaching_compact_formation',
        radius: result.radius,
        affected: result.affected,
        playerVisibleReply: botText("Regrouping all {0} companions around you.", result.affected)
    };
}

function stayParty(context) {
    const leader = partyLeaderFor(context.session);
    if (!leader) return { applied: false, reason: 'not_a_party_companion' };
    const result = PartyCompanionService.holdParty(leader);
    if (!result.ok) return { applied: false, reason: result.reason };
    return {
        applied: true,
        reason: 'party_hold_started',
        effect: 'pull_paused_and_party_holding_current_positions',
        affected: result.affected,
        playerVisibleReply: botText("Holding all {0} companions here.", result.affected)
    };
}

function learnedSkill(session, skillId) {
    const actor = session?.actor;
    const skill = actor?.skillset?.fetchSkill?.(Number(skillId)) ||
        (actor?.skillset?.skills || []).find((candidate) => Number(candidate.fetchSelfId?.()) === Number(skillId));
    if (!skill || skill.fetchPassive?.()) return { skill: null, reason: 'skill_not_learned' };
    const semantic = skill.fetchSemantic?.() || {};
    if (semantic.notUsedInC4 || skill.fetchTargetKind?.() !== 'enemy' || !BotCombatUtility.OFFENSIVE_TYPES.has(skill.fetchSkillType?.())) {
        return { skill: null, reason: 'skill_not_combat_eligible' };
    }
    const allowedWeapons = Number(semantic.requires?.weaponsAllowed || 0);
    if (allowedWeapons && (allowedWeapons & Attack.weaponMaskFor(session.actor)) === 0) {
        return { skill: null, reason: 'skill_incompatible' };
    }
    return { skill, reason: null };
}

function setSkillPriority(context) {
    const session = context.session;
    const skillId = Number(context.decision.skillId || 0);
    const resolved = learnedSkill(session, skillId);
    if (resolved.reason) return { applied: false, reason: resolved.reason };

    const current = HotBotPolicyOverlay.get(session)?.skillPriorities || {};
    const weight = Number(context.decision.skillPriority ?? context.decision.weight);
    if (!Number.isFinite(weight) || weight < -50 || weight > 50) return { applied: false, reason: 'invalid_skill_priority' };
    const priorities = { ...current };
    if (weight === 0) delete priorities[String(skillId)];
    else priorities[String(skillId)] = weight;
    return policyActionResult(session, { skillPriorities: priorities }, context, `skill_priority:${skillId}:${Math.round(weight)}`);
}

function clearSkillPriority(context) {
    const session = context.session;
    const skillId = Number(context.decision.skillId || 0);
    if (!skillId) return { applied: false, reason: 'invalid_skill_id' };
    const current = { ...(HotBotPolicyOverlay.get(session)?.skillPriorities || {}) };
    delete current[String(skillId)];
    return policyActionResult(session, { skillPriorities: current }, context, `skill_priority_cleared:${skillId}`);
}

function setCombatStance(context) {
    const stance = String(context.decision.combatStance || '').toLowerCase();
    if (!HotBotPolicyOverlay.STANCES.includes(stance)) return { applied: false, reason: 'invalid_combat_stance' };
    return policyActionResult(context.session, { combatStance: stance }, context, `combat_stance:${stance}`);
}

function setBuffPolicy(context) {
    const session = context.session;
    const requested = String(context.decision.buffPolicyType || '').trim().toLowerCase().replace(/\s+/g, '_');
    const mode = String(context.decision.buffPolicyMode || '').trim().toLowerCase();
    const capability = BotSkillCapabilities.supportBuffs(session.actor)
        .find((entry) => entry.type === requested || entry.key === requested || entry.name.toLowerCase() === String(context.decision.buffPolicyType || '').trim().toLowerCase());
    if (!capability) return { applied: false, reason: 'buff_policy_unknown' };
    if (!['allow', 'deny', 'clear'].includes(mode)) return { applied: false, reason: 'invalid_buff_policy' };

    const current = HotBotPolicyOverlay.get(session)?.buffPolicy || { excluded: [], allowed: [] };
    const excluded = new Set(current.excluded || []);
    excluded.delete(capability.type);
    if (mode === 'deny') excluded.add(capability.type);
    // "allow" is an explicit removal from the deny list, not an exclusive
    // allow-list. A player asking to re-enable Might must not silently disable
    // every other useful party buff.
    return policyActionResult(session, {
        buffPolicy: { excluded: [...excluded], allowed: [] }
    }, context, `buff_policy:${mode}:${capability.type}`);
}

function listSafeLoadouts(context) {
    const loadouts = BotEquipmentUpgrade.listSafeLoadouts(context.session);
    return { applied: true, reason: 'safe_loadouts', loadouts };
}

function equipCandidate(context) {
    const result = BotEquipmentUpgrade.applyCandidate(context.session, context.decision.itemId);
    if (!result.applied) return result;
    return { ...result, policy: HotBotPolicyOverlay.status(context.session) };
}

function optimizeEquipment(context) {
    const upgrades = BotEquipmentUpgrade.applyBestUpgrades(context.session);
    if (!upgrades.length) return { applied: false, reason: 'no_safe_upgrade' };
    return {
        applied: true,
        reason: 'equipment_optimized',
        upgrades: upgrades.map(({ item, slot, score }) => ({
            itemId: item.fetchId(),
            name: item.fetchName(),
            slot,
            score
        }))
    };
}

function proposeTrade(context) {
    const player = context?.requestContext?.playerSession;
    const result = BotTradeService.startBotTrade(context.session, player);
    if (!result.ok) return { applied: false, reason: result.reason };
    return {
        applied: true,
        reason: 'trade_proposed',
        trade: BotTradeService.activeTradeSummary(context.session)
    };
}

function giveResources(context) {
    const player = context?.requestContext?.playerSession;
    const itemId = context.decision.tradeItemId || context.decision.itemId;
    const amount = context.decision.tradeAmount || context.decision.amount;
    const result = BotTradeService.startBotTradeWithOffer(context.session, player, itemId, amount);
    if (!result.ok) return { applied: false, reason: result.reason };
    const line = { objectId: result.line.objectId, selfId: result.line.selfId, name: result.line.name, count: result.line.count };
    return {
        applied: true,
        outcome: 'pending',
        reason: 'resources_offered_pending_confirmation',
        effect: 'native_trade_open_and_offer_displayed',
        trade: BotTradeService.activeTradeSummary(context.session),
        line,
        count: result.count,
        playerVisibleReply: botText("I put {0} {1} in the trade window. Please confirm the trade when you are ready.", result.count, line.name)
    };
}

function fetchResources(context) {
    const player = context?.requestContext?.playerSession;
    const requestedName = context.decision.supplyItemName;
    const resolved = !context.decision.supplyItemId && requestedName
        ? invoke('GameServer/Bot/Economy/MarketOpportunity').resolveSupplyItem(requestedName)
        : null;
    const result = invoke('GameServer/Bot/AI/BotSupplyErrand').request(
        context.session,
        player,
        context.decision.supplyItemId || resolved?.selfId,
        context.decision.supplyAmount
    );
    if (!result.ok) return { applied: false, reason: result.reason, ...result };
    return {
        applied: true,
        outcome: 'pending',
        reason: result.reason,
        effect: 'travel_purchase_return_and_native_trade_pending',
        itemSelfId: result.itemSelfId,
        itemName: result.itemName,
        amount: result.amount,
        cost: result.cost,
        town: result.town,
        playerVisibleReply: botText("I will buy {0} new {1} in {2}, return, and open trade with exactly that amount.", result.amount, result.itemName, result.town)
    };
}

function offerResources(context) {
    const itemId = context.decision.tradeItemId || context.decision.itemId;
    const amount = context.decision.tradeAmount || context.decision.amount;
    const result = BotTradeService.offerBotItem(context.session, itemId, amount, { batchScrolls: true });
    if (!result.ok) return { applied: false, reason: result.reason };
    return {
        applied: true,
        reason: 'resources_offered',
        trade: BotTradeService.activeTradeSummary(context.session),
        count: result.count,
        line: { objectId: result.line.objectId, selfId: result.line.selfId, name: result.line.name, count: result.line.count }
    };
}

function updateTradeOffer(context) {
    const itemId = context.decision.tradeItemId || context.decision.itemId;
    const amount = context.decision.tradeAmount || context.decision.amount;
    const result = BotTradeService.updateOffer(context.session, itemId, amount);
    if (!result.ok) return { applied: false, reason: result.reason };
    return {
        applied: true,
        reason: 'trade_offer_updated',
        trade: BotTradeService.activeTradeSummary(context.session),
        line: { objectId: result.line.objectId, selfId: result.line.selfId, name: result.line.name, count: result.line.count }
    };
}

function cancelBotTrade(context) {
    if (!context.session?.activeTrade) return { applied: true, reason: 'trade_not_active' };
    BotTradeService.cancel(context.session, 'bot_requested', true);
    return { applied: true, reason: 'trade_cancelled' };
}

function negotiationPlayer(context) {
    return context?.requestContext?.playerSession || null;
}

function negotiationItemId(decision) {
    return decision.negotiationItemId || decision.tradeItemId || decision.itemId;
}

function negotiationPrice(decision) {
    return decision.negotiationPrice ?? decision.price;
}

function quoteItem(context) {
    const result = BotNegotiationService.quoteItem(
        context.session,
        negotiationPlayer(context),
        negotiationItemId(context.decision),
        context.decision.negotiationAmount || context.decision.tradeAmount || context.decision.amount,
        negotiationPrice(context.decision)
    );
    if (!result.ok) return { applied: false, reason: result.reason, negotiation: result.negotiation };
    return { applied: true, reason: 'price_quoted', negotiation: result.negotiation };
}

function counterOffer(context) {
    const result = BotNegotiationService.counterOffer(
        context.session,
        negotiationPlayer(context),
        negotiationPrice(context.decision)
    );
    if (!result.ok) return { applied: false, reason: result.reason, negotiation: result.negotiation };
    return { applied: true, reason: 'price_countered', negotiation: result.negotiation };
}

function acceptPrice(context) {
    const decision = context.decision;
    const totalPrice = Object.prototype.hasOwnProperty.call(decision, 'negotiationPrice') || Object.prototype.hasOwnProperty.call(decision, 'price')
        ? negotiationPrice(decision)
        : null;
    const result = BotNegotiationService.acceptPrice(
        context.session,
        negotiationPlayer(context),
        totalPrice,
        negotiationItemId(decision),
        decision.negotiationAmount || decision.tradeAmount || decision.amount
    );
    const format = (resolved) => {
        if (!resolved.ok) return { applied: false, reason: resolved.reason, negotiation: resolved.negotiation };
        return {
            applied: true,
            reason: resolved.reason || 'price_accepted',
            negotiation: resolved.negotiation,
            store: resolved.store || null
        };
    };
    return result && typeof result.then === 'function' ? result.then(format) : format(result);
}

function declinePrice(context) {
    const result = BotNegotiationService.declinePrice(context.session, negotiationPlayer(context), 'bot_declined');
    if (!result.ok) return { applied: false, reason: result.reason };
    return { applied: true, reason: 'price_declined', negotiation: result.negotiation };
}

function openNegotiatedTrade(context) {
    const result = BotNegotiationService.openNegotiatedTrade(context.session, negotiationPlayer(context));
    if (!result.ok) return { applied: false, reason: result.reason, negotiation: result.negotiation };
    return { applied: true, reason: 'native_trade_open', trade: result.trade, negotiation: result.negotiation };
}

function partyCandidates(playerSession, currentSession = null) {
    if (!playerSession?.actor) return [];
    const World = invoke('GameServer/World/World');
    const sessions = (World.user?.sessions || [])
        .filter((candidate) => candidate && candidate !== currentSession &&
            candidate.accountId && String(candidate.accountId).startsWith('bot_') && candidate.actor);
    return BotAvailability.listForPlayer(playerSession, sessions)
        .slice(0, 5)
        .map(({ bot, availability }) => ({
            id: Number(bot.fetchId?.() || 0),
            name: bot.fetchName?.() || 'unknown',
            level: Number(bot.fetchLevel?.() || 0),
            distance: availability.distance === null ? null : Math.round(availability.distance),
            available: availability.available === true,
            reason: availability.reason || null,
            reasonText: availability.reasonText || null
        }));
}

function listPartyCandidates(context) {
    const candidates = partyCandidates(context?.requestContext?.playerSession, context.session);
    const reply = candidates.length
        ? botText("I can see {0}.", candidates.map((candidate) => {
            const distance = candidate.distance === null ? botText("unknown distance") : botText("{0} away", candidate.distance);
            return botText("{0} (level {1}, {2}, {3})", candidate.name, candidate.level, candidate.available ? botText("available") : candidate.reasonText || botText('busy'), distance);
        }).join('; '))
        : botText("I do not see another bot available for your party right now.");
    return {
        applied: true,
        reason: 'party_candidates_listed',
        candidates,
        playerVisibleReply: reply
    };
}

function isAuthorizedNegotiationParticipant(context) {
    const session = context?.session;
    const player = negotiationPlayer(context);
    if (!player?.actor || String(player.accountId || '').startsWith('bot_') || player.actor.fetchIsOnline?.() === false) return false;
    if (session?.activeNegotiation && session.activeNegotiation.playerSession !== player) return false;
    if (session?.partyCompanion === true) return session.followPlayerSession === player;
    return session?.plan === 'merchant' || session?.plan === 'following';
}

function economyActionAvailable(session, name) {
    const active = !!BotNegotiationService.activeSummary(session);
    if (session.plan === 'merchant') {
        if (!BotNegotiationService.canNegotiateStore(session)) return false;
        if (name === 'open_negotiated_trade') return false;
        if (name === 'quote_item') return !active;
        if (name === 'accept_price') return true;
        return active;
    }
    if (name === 'quote_item') return !active;
    return active;
}

function registerTools() {
    const descriptions = {
        none: 'Do nothing when no useful response is needed.',
        say: 'Send a short in-character reply to the target visible player.',
        follow_player: 'Persistently approach a visible player until arrival. Real party follow still requires an invite.',
        regroup_party: 'Make every current companion approach compact distinct slots around the human leader and pause new pulls until regrouped.',
        stay_party: 'Hold every current companion at its current position and pause new pulls until the leader asks the party to follow again.',
        stay_here: 'Hold the current position.',
        hunt: 'Return to independent hunting.',
        rest: 'Sit and recover.',
        shop: 'Go to town for normal restock behavior.',
        fetch_resources: 'For a party leader request, buy an exact new quantity of an item from the server-owned city shop catalog, return beside the leader, and offer that purchased quantity in native trade.',
        move_to_spot: 'Move to one of the provided candidate spot ids.',
        buff_target: 'Quote this buffer\'s useful learned buffs to a visible player and open a payment trade. Clanmates pay nothing.',
        set_buff_policy: 'Temporarily allow, deny, or clear one learned friendly buff in the support rotation.',
        heal_target: 'Heal a visible player if class, MP, and range allow it.',
        set_pull_policy: 'Set the party pull permission and mode for this companion, with a bounded hot-session expiry.',
        stop_pulling_and_return: 'Disable this companion pull and start returning to the current party leader as one bounded workflow.',
        assign_puller: 'Assign this party companion as the dedicated puller without issuing combat commands.',
        unassign_puller: 'Release this companion from dedicated pulling and return to the existing automatic policy.',
        set_skill_priority: 'Adjust one learned offensive skill preference within a bounded combat score range.',
        clear_skill_priority: 'Clear one temporary offensive skill preference.',
        set_combat_stance: 'Set a bounded offensive combat stance; safety and support priorities remain authoritative.',
        list_safe_loadouts: 'List inventory equipment candidates that are compatible and strictly improve a slot.',
        equip_candidate: 'Equip one validated inventory upgrade through the native backpack persistence path.',
        optimize_equipment: 'Equip all currently safe inventory upgrades through the native backpack path.',
        list_party_candidates: 'List up to five real bot candidates with server-owned availability, level, and distance.',
        request_player_join_party: 'Ask this autonomous bot party to accept the requesting player and transfer the full roster to that player as leader. The server validates roster, level eligibility, clan membership, relationships, and current activity.',
        propose_trade: 'Open a native trade window with the authorized party leader before offering any resources.',
        give_resources: 'Open native trade and display the validated resource offer. The player must confirm it.',
        offer_resources: 'Reserve and display safe bot inventory resources in the open native trade window.',
        update_trade_offer: 'Change one reserved bot trade line after revalidating inventory truth.',
        cancel_trade: 'Cancel the open native trade and release every reservation.',
        quote_item: 'Quote or answer an offer for one exact listed merchant item using server-owned price bounds.',
        counter_offer: 'Set a bounded counter price within the active negotiation range.',
        accept_price: 'Accept a server-bounded price. A merchant republishes the agreed quantity in its public store; a companion keeps the accepted native-trade price.',
        decline_price: 'Decline the active negotiation and release its stock reservation.',
        open_negotiated_trade: 'For companions only, open native trade after the bounded price has been accepted.'
    };

    const controlActions = new Set([
        'regroup_party',
        'stay_party', 'set_buff_policy',
        'set_pull_policy', 'stop_pulling_and_return', 'assign_puller', 'unassign_puller',
        'set_skill_priority', 'clear_skill_priority', 'set_combat_stance',
        'list_safe_loadouts', 'equip_candidate', 'optimize_equipment',
        'propose_trade', 'give_resources', 'fetch_resources', 'offer_resources', 'update_trade_offer', 'cancel_trade'
    ]);
    const economyActions = new Set([
        'quote_item', 'counter_offer', 'accept_price', 'decline_price', 'open_negotiated_trade'
    ]);
    const partyJoinActions = new Set(['request_player_join_party']);
    const executors = {
        regroup_party: regroupParty,
        stay_party: stayParty,
        set_pull_policy: applyPullPolicy,
        stop_pulling_and_return: stopPullingAndReturn,
        assign_puller: assignPuller,
        unassign_puller: unassignPuller,
        set_skill_priority: setSkillPriority,
        clear_skill_priority: clearSkillPriority,
        set_combat_stance: setCombatStance,
        set_buff_policy: setBuffPolicy,
        list_safe_loadouts: listSafeLoadouts,
        equip_candidate: equipCandidate,
        optimize_equipment: optimizeEquipment,
        list_party_candidates: listPartyCandidates,
        request_player_join_party: requestPlayerJoinParty,
        propose_trade: proposeTrade,
        give_resources: giveResources,
        fetch_resources: fetchResources,
        offer_resources: offerResources,
        update_trade_offer: updateTradeOffer,
        cancel_trade: cancelBotTrade,
        quote_item: quoteItem,
        counter_offer: counterOffer,
        accept_price: acceptPrice,
        decline_price: declinePrice,
        open_negotiated_trade: openNegotiatedTrade
    };

    ACTIONS.forEach((name) => {
        BotToolRegistry.register({
            name,
            description: descriptions[name],
            kind: ['list_safe_loadouts', 'list_party_candidates'].includes(name)
                ? 'read'
                : controlActions.has(name) || partyJoinActions.has(name) ? 'mutation' : 'intent',
            risk: controlActions.has(name) || partyJoinActions.has(name) ? 'medium' : 'low',
            mutating: !['none', 'say', 'list_safe_loadouts', 'list_party_candidates'].includes(name),
            available(session) {
                if (!session) return true;
                if (session.plan === 'merchant') {
                    return ['none', 'say'].includes(name) || economyActions.has(name) && economyActionAvailable(session, name);
                }
                if (session.plan === 'getting_buffed') {
                    return ['none', 'say'].includes(name);
                }
                if (BotPkLock.isPkLocked(session, name, PK_LOCKED_ACTIONS)) return false;
                if (name === 'shop' && session.partyCompanion === true && session.followPlayerSession) return false;
                if (partyJoinActions.has(name) && !session.hotBackgroundPartyId) return false;
                if (controlActions.has(name) && !(session.partyCompanion === true && session.followPlayerSession)) return false;
                if (economyActions.has(name) && !economyActionAvailable(session, name)) return false;
                if (name === 'propose_trade' && session.activeTrade) return false;
                if (name === 'give_resources' && session.activeTrade) return false;
                if (['offer_resources', 'update_trade_offer', 'cancel_trade'].includes(name) && !session.activeTrade) return false;
                if (name === 'buff_target') {
                    try { if (BotSkillCapabilities.supportBuffs(session.actor).length === 0) return false; } catch (_) { return true; }
                }
                if (name === 'heal_target') {
                    try { if (!BotRoles.isHealer(session.actor)) return false; } catch (_) { return true; }
                }
                return true;
            },
            authorize: controlActions.has(name)
                ? isAuthorizedPartyLeader
                : economyActions.has(name) ? isAuthorizedNegotiationParticipant
                    : partyJoinActions.has(name) ? isAuthorizedPartyJoinRequester : undefined,
            execute(context) {
                if (executors[name]) return executors[name](context);
                return executeLegacy(context.session, context.decision, context.visiblePlayers || [], context.requestContext);
            }
        });
    });
}

registerTools();

function execute(session, decision, visiblePlayers, requestContext = null) {
    const outcome = BotToolRegistry.execute({
        session,
        decision,
        visiblePlayers,
        requestContext,
        expectedWorldRevision: requestContext?.preparedWorldRevision || requestContext?.worldRevision
    });
    const format = (resolved) => {
        const { idempotent, ...publicOutcome } = resolved;
        // Keep a direct rest order when a later command is rejected. Only a
        // successfully applied mutation has enough authority to supersede it.
        if (resolved.applied && decision.action !== 'rest' && !NON_MUTATING_ACTIONS.has(decision.action)) {
            delete session.explicitRestOrder;
        }
        return { ...publicOutcome, applied: resolved.applied, reason: resolved.reason };
    };
    return outcome && typeof outcome.then === 'function' ? outcome.then(format) : format(outcome);
}

function toolDescriptions(session = null) {
    return BotToolRegistry.descriptors(session);
}

function availableActions(session = null) {
    return BotToolRegistry.availableNames(session);
}

function worldRevision(session) {
    return BotToolRegistry.worldRevision(session);
}

function rejectionReply(result = {}) {
    switch (result.reason) {
        case 'stale_world_state': return botText("The situation changed, so I did not make that move.");
        case 'one_mutation_per_turn': return botText("I can only change one thing at a time.");
        case 'low_confidence': return botText("I am not certain enough to change that safely.");
        case 'not_authorized': return botText("I cannot change that under the current party authority.");
        case 'pk_hunting_autonomous': return botText("I am staying focused on my current fight.");
        case 'tool_unavailable': return botText("That action is not available to me right now.");
        case 'not_a_party_companion': return botText("I can only change hot party policy while I am your companion.");
        case 'party_companion_cannot_shop_now': return botText("I need to stay with the party; I cannot leave for town right now.");
        case 'target_not_in_autonomous_party': return botText("I am not in an autonomous party you can join.");
        case 'player_party_not_empty': return botText("You already have a bot party. Make room before taking over ours.");
        case 'invalid_party_roster':
        case 'party_roster_changed':
        case 'party_membership_changed':
        case 'party_changed':
        case 'member_changed': return botText("Our roster changed while we were deciding. Ask again.");
        case 'party_member_unavailable': return botText("One of us is unavailable, so we cannot hand over the party safely.");
        case 'party_special_operation':
        case 'party_busy': return botText("We are committed to a special operation and cannot change leaders now.");
        case 'level_mismatch': return botText("The level spread is too wide for everyone to share experience, so we will pass.");
        case 'relationship_hostile': return botText("Someone in the party does not trust you enough to accept.");
        case 'recently_abandoned': return botText("Someone in the party remembers being abandoned. Not this time.");
        case 'activation_failed': return botText("We agreed, but the whole party could not reach you safely.");
        case 'persistence_failed': return botText("We could not transfer party ownership safely. Ask again in a moment.");
        case 'unsupported_supply_item': return botText("I cannot identify that item in the server shop catalog.");
        case 'invalid_supply_amount': return botText("Tell me a supply amount between 1 and 5,000.");
        case 'non_stackable_supply_amount': return botText("That item is not stackable; request one at a time.");
        case 'supply_errand_active': return botText("I already have a shopping or delivery errand in progress.");
        case 'supply_not_available': return botText("I cannot find a city shop that sells that item right now.");
        case 'supply_destination_missing': return botText("I found the item, but not a valid city destination for it.");
        case 'configured_store_unavailable':
        case 'configured_store_stock_changed': return botText("That configured shop no longer has enough of the requested item.");
        case 'configured_store_price_changed': return botText("That shop changed its price before I could buy the item.");
        case 'purchase_quantity_mismatch': return botText("The shop could not provide the exact requested amount.");
        case 'supply_price_invalid': return botText("The shop returned an invalid price for that item.");
        case 'not_enough_adena': {
            const cost = Number(result.cost || 0);
            const adena = Number(result.adena || 0);
            const format = (value) => Number.isFinite(value) && value > 0 ? formatNumber(value) : null;
            const item = result.itemName ? botText(" for {0}", result.itemName) : '';
            const amount = format(cost);
            const have = format(adena);
            return amount && have
                ? botText("I need {0} Adena{1}, but I only have {2}. Transfer Adena to me and I will retry.", amount, item, have)
                : botText("I need more Adena{0}. Transfer it to me and I will retry.", item);
        }
        case 'buff_policy_unknown': return botText("I have not learned that buff, so I cannot change its rotation.");
        case 'invalid_buff_policy': return botText("Choose allow, deny, or clear for the buff policy.");
        case 'party_companion_stays_with_party': return botText("I need to stay with the party instead of leaving for another spot.");
        case 'incompatible_item':
        case 'not_an_upgrade':
        case 'no_safe_upgrade': return botText("I could not find a safe equipment upgrade for this situation.");
        case 'reserved_exchange_material': return botText("I am keeping that item as material for an equipment exchange.");
        case 'unsafe_combat_state': return botText("I am in combat. I will finish this fight before starting that request.");
        case 'skill_not_learned':
        case 'skill_not_combat_eligible':
        case 'skill_incompatible': return botText("That skill cannot be used as a combat preference.");
        case 'invalid_skill_priority':
        case 'invalid_combat_stance': return botText("That preference is outside my safe combat settings.");
        case 'not_authorized_relationship': return botText("I only open a resource trade with my current party leader.");
        case 'item_not_tradable':
        case 'retain_minimum':
        case 'reservation_lost': return botText("I cannot safely offer that inventory item.");
        case 'gift_budget_exceeded': return botText("I need to keep my resource gifts within a safe budget.");
        case 'trade_line_limit': return botText("The trade already has the maximum number of item lines.");
        case 'no_active_trade': return botText("There is no open trade to change.");
        case 'database_failed': return botText("The trade was not committed because persistence failed.");
        case 'bot_not_trading': return botText("I am not offering a negotiated market trade in this state.");
        case 'merchant_store_unavailable': return botText("My public store is not available to reprice right now.");
        case 'item_not_listed': return botText("That item is not listed in my public store.");
        case 'insufficient_listed_stock': return botText("I do not have that much listed in my public store.");
        case 'item_not_negotiable':
        case 'stock_reserved':
        case 'insufficient_stock': return botText("I cannot safely quote that stock item.");
        case 'negotiation_active': return botText("There is already an active price discussion.");
        case 'no_active_negotiation': return botText("There is no active price discussion to change.");
        case 'price_out_of_bounds':
        case 'price_must_be_whole_unit':
        case 'price_mismatch': return botText("That price is outside my server-approved negotiation range.");
        case 'round_limit': return botText("We have reached the maximum number of counter-offers.");
        case 'price_not_accepted':
        case 'negotiation_not_ready': return botText("The price must be accepted before I open native trade.");
        case 'trade_active': return botText("I will finish the current native trade before opening another one.");
        case 'negotiated_item_mismatch':
        case 'negotiated_price_mismatch': return botText("The native trade does not match our accepted price.");
        case 'stock_changed':
        case 'listed_stock_changed':
        case 'store_changed':
        case 'store_repricing': return botText("My public listing changed before we could finish the agreement.");
        case 'store_busy': return botText("Someone is buying from my store right now. Ask me again in a moment.");
        case 'store_persist_failed': return botText("I could not safely reopen my public store at that price.");
        case 'merchant_uses_store': return botText("I sell this through my public store, not a private trade window.");
        case 'insufficient_funds': return botText("You need enough Adena for the agreed price while keeping a safe reserve.");
        default: return botText("I cannot do that safely right now.");
    }
}

function pendingReply(result = {}) {
    if (result.effect === 'approach_requested') return botText("I am heading over.");
    if (result.effect === 'travel_requested') return botText("I am on my way.");
    if (result.effect === 'restock_requested') return botText("I am going to restock.");
    if (result.reason === 'resources_offered_pending_confirmation') {
        const line = result.line || {};
        const count = Number(line.count || 0);
        const name = String(line.name || botText("the requested resources"));
        return botText("I put {0}{1} in the trade window. Please confirm the trade when you are ready.", count > 0 ? `${count} ` : '', name);
    }
    return botText("I have started that request, but it still needs your confirmation.");
}

module.exports = {
    ACTIONS,
    availableActions,
    execute,
    pendingReply,
    rejectionReply,
    toolDescriptions,
    worldRevision,
    partyCandidates
};
