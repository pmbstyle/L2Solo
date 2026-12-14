const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyPullResolvePuller', 'botPartyPullPauseEval', 'botPartyPullAttackRange',
    'botPartyPullActorCanEngage', 'botPartyPullTargetDelivered', 'botPartyPullTravellingAway',
    'botPartyPullPartyReferenceLevel', 'botPartyPullSocialRadius', 'botPartyPullScoreTarget',
    'botPartyPullRankCandidates', 'botPartyPullRankByDistance', 'botPartyPullShouldAbandon',
    'botPartyPullKeepMove', 'botPartyPullIsUnreachable', 'botPartyPullEvalPhaseStep',
    'botPartyPullEvalCurrent'
])();

const { speech: botText } = require('./BotSpeechLanguage');
const World = invoke('GameServer/World/World');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotCombatUtility = invoke('GameServer/Bot/AI/BotCombatUtility');
const BotSupportPlanner = invoke('GameServer/Bot/AI/BotSupportPlanner');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const PartyCombatState = invoke('GameServer/Bot/AI/PartyCombatState');
const BotPartyChat = invoke('GameServer/Bot/AI/BotPartyChat');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const HuntingVisibility = invoke('GameServer/Bot/AI/BotHuntingVisibility');
const NpcObjectIndex = require('../../World/NpcObjectIndex');
const NpcAggro = invoke('GameServer/Npc/NpcAggro');
const SpotService = invoke('GameServer/Bot/AI/SpotService');

const PULL_SEARCH_RADIUS = 2200;
const PULL_AGGRO_TIMEOUT_MS = 8000;
const PULL_UNREACHABLE_RETRY_MS = 30000;
const PULL_ROUTE_SEARCH_BATCH = 5;
const PULL_ROUTE_SEARCH_COOLDOWN_MS = 5000;

const point = (actor) => ({ locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });
const pt3 = (actor) => ({ locX: Number(actor.fetchLocX()), locY: Number(actor.fetchLocY()), locZ: Number(actor.fetchLocZ() || 0) });
const xOf = (a) => Number(a.fetchLocX());
const yOf = (a) => Number(a.fetchLocY());
const zOf = (a) => Number(a.fetchLocZ() || 0);
const devDiag = () => invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true;

function enabled(settings) {
    return settings?.pullMode === 'bot' || settings?.pullMode === 'leader';
}

function resolvePuller(leaderSession, settings) {
    if (!enabled(settings) || !leaderSession?.actor) return null;
    if (settings.pullMode === 'leader') return { session: leaderSession, actor: leaderSession.actor, kind: 'leader' };
    const companions = PartyAwareness.partySessions(leaderSession).filter((m) => m !== leaderSession);
    if (!companions.length) return null;
    const res = addon.botPartyPullResolvePuller('bot', true, Number(settings.pullerId || 0),
        companions.map((m) => ({ role: String(BotRoles.inferRole(m.actor) || ''), actorId: Number(m.actor.fetchId()) })));
    if (res.kind !== 'bot' || res.companionIndex === undefined) return null;
    const selected = companions[res.companionIndex];
    return { session: selected, actor: selected.actor, kind: 'bot' };
}

function pullState(leaderSession) {
    return leaderSession.partyPullState || (leaderSession.partyPullState = {});
}

function traceEncounter(leaderSession, event, details = {}) {
    if (!devDiag()) return;
    const state = pullState(leaderSession);
    const fields = Object.entries({
        leader: leaderSession?.actor?.fetchName?.() || leaderSession?.actor?.fetchId?.(),
        encounter: state.encounterId, event, phase: state.phase, target: state.targetId, ...details
    }).filter(([, v]) => v !== null && v !== undefined)
        .map(([k, v]) => `${k}=${Array.isArray(v) ? v.join(',') : v}`).join(' ');
    console.info('PartyEncounter :: %s', fields);
}

const npcById = (id) => (id ? NpcObjectIndex.find(World, Number(id)) : null);

function clearFinishedTarget(leaderSession) {
    const state = pullState(leaderSession);
    if (!state.targetId) return null;
    const npc = npcById(state.targetId);
    if (!npc || addon.botPartyPullShouldAbandon(true, Boolean(npc.isDead?.()), Boolean(BotRaidSafety.isProtectedRaidEntity(npc)),
        xOf(leaderSession.actor), yOf(leaderSession.actor), zOf(leaderSession.actor), xOf(npc), yOf(npc), zOf(npc))) {
        leaderSession.partyPullState = {};
        return null;
    }
    return npc;
}

function beginTarget(leaderSession, puller, target, source, selection = null) {
    const state = pullState(leaderSession);
    if (Number(state.targetId) === Number(target.fetchId())) return state;
    leaderSession.partyPullState = {
        targetId: target.fetchId(), pullerId: puller?.actor?.fetchId?.() || null, source,
        phase: source === 'bot' ? 'approach' : 'return', startedAt: Date.now(), announced: false,
        encounterId: `${leaderSession.actor.fetchId()}:${target.fetchId()}:${Date.now()}`,
        selectionScore: selection?.score ?? null, selectionReasons: selection?.reasons || []
    };
    if (devDiag()) traceEncounter(leaderSession, selection?.event || 'selected', { source, score: selection?.score, reasons: selection?.reasons || [] });
    return leaderSession.partyPullState;
}

function beginRaid(leaderSession, raid) {
    if (leaderSession.partyPullState?.raidBossId === raid.bossId) {
        leaderSession.partyPullState.phase = raid.phase;
        leaderSession.partyPullState.pullerId = raid.mainTankId;
        return;
    }
    cancel(leaderSession);
    leaderSession.partyPullState = {
        raidBossId: raid.bossId, targetId: raid.bossId, pullerId: raid.mainTankId,
        type: 'raid', phase: raid.phase, origin: raid.pullOrigin, startedAt: raid.selectedAt
    };
    if (devDiag()) traceEncounter(leaderSession, 'raid_pull');
}

function observeLeaderTarget(leaderSession, settings, targetId) {
    if (leaderSession?.clanCommandParty?.active) return null;
    const puller = resolvePuller(leaderSession, settings);
    if (!puller || puller.kind !== 'leader' || !targetId) return null;
    const target = npcById(targetId);
    if (!target || BotRaidSafety.isProtectedRaidEntity(target) || !target.fetchAttackable?.() || target.isDead?.()) return null;
    beginTarget(leaderSession, puller, target, 'leader');
    return target;
}

function supportMembers(leaderSession, puller) {
    return PartyAwareness.partySessions(leaderSession).map((m) => ({
        actor: m.actor, leader: m === leaderSession, puller: m.actor === puller?.actor
    }));
}

function supportProviders(leaderSession) {
    return PartyAwareness.partySessions(leaderSession).filter((m) => m !== leaderSession).map((m) => m.actor).filter(Boolean);
}

function pauseReason(leaderSession, puller) {
    const state = pullState(leaderSession);
    const hasRegroup = invoke('GameServer/Bot/AI/PartyCompanionService').regroupActive(leaderSession);
    const leaderDead = Boolean(leaderSession?.actor?.isDead?.());
    const recovery = leaderSession?.partyRecoveryCast;
    const now = Date.now();
    const skipRest = hasRegroup || leaderDead || Number(recovery?.expiresAt || 0) > now;
    const combatActive = !skipRest && PartyCombatState.combatState(leaderSession, {
        ignoreTravellingPuller: true, ignoreTargetIds: state.targetId ? [state.targetId] : []
    }).active;
    const members = !skipRest && !combatActive ? PartyAwareness.partySessions(leaderSession) : [];
    const seatedCount = members.filter((m) => m.actor?.state?.fetchSeated?.() === true).length;
    const prePause = addon.botPartyPullPauseEval(hasRegroup, leaderDead, Boolean(recovery),
        Number(recovery?.expiresAt || 0), now, combatActive, puller?.actor?.state?.fetchSeated?.() === true,
        seatedCount, members.length, false);
    if (prePause.clearRecovery) delete leaderSession.partyRecoveryCast;
    if (prePause.reason !== undefined) return prePause.reason;
    return BotSupportPlanner.hasPendingAction(supportMembers(leaderSession, puller), supportProviders(leaderSession))
        ? 'party_buffing' : null;
}

function cancel(leaderSession) {
    if (!leaderSession?.partyPullState || Object.keys(leaderSession.partyPullState).length === 0) return false;
    leaderSession.partyPullState = {};
    return true;
}

const cancelForRevival = (leaderSession) => cancel(leaderSession);

function attackRange(actor, target) {
    const role = BotRoles.inferRole(actor);
    return addon.botPartyPullAttackRange(String(role || ''), Number(BotCombatUtility.select(actor, target, role, { priceMana: false })?.range));
}

function actorCanEngage(actor, target) {
    if (!actor || !target || BotRaidSafety.isProtectedRaidEntity(target)) return false;
    const role = BotRoles.inferRole(actor);
    return addon.botPartyPullActorCanEngage(true, true, false, xOf(actor), yOf(actor), xOf(target), yOf(target),
        String(role || ''), Number(BotCombatUtility.select(actor, target, role, { priceMana: false })?.range));
}

const canDeliverPull = (actor, target) => actorCanEngage(actor, target);

function targetIsEngageable(leaderSession, target, puller, { includePuller = false } = {}) {
    if (!target) return false;
    return PartyAwareness.partyActors(leaderSession)
        .filter((actor) => actor !== leaderSession.actor && (includePuller || actor !== puller?.actor))
        .some((actor) => canDeliverPull(actor, target));
}

function targetDeliveredToCamp(leaderSession, target) {
    return Boolean(leaderSession?.actor && target)
        && addon.botPartyPullTargetDelivered(true, true, xOf(leaderSession.actor), yOf(leaderSession.actor), xOf(target), yOf(target));
}

function travellingPullerAwayFromCamp(leaderSession, pulling) {
    return Boolean(pulling?.puller?.actor && leaderSession?.actor)
        && addon.botPartyPullTravellingAway(pulling?.enabled === true, pulling.puller?.kind === 'bot',
            String(pulling.phase || ''), true, xOf(pulling.puller.actor), yOf(pulling.puller.actor),
            xOf(leaderSession.actor), yOf(leaderSession.actor));
}

function hasDeadPartyMember(leaderSession) {
    return PartyAwareness.partySessions(leaderSession, { includeDead: true }).some((m) => m.actor?.isDead?.() === true);
}

const rejectedTargetUntil = (leaderSession, targetId) => Number(leaderSession.partyPullRejectedTargets?.[targetId] || 0);

function rejectTarget(leaderSession, target) {
    const now = Date.now();
    const rejected = leaderSession.partyPullRejectedTargets || {};
    Object.keys(rejected).forEach((id) => { if (Number(rejected[id]) <= now) delete rejected[id]; });
    rejected[target.fetchId()] = now + PULL_UNREACHABLE_RETRY_MS;
    leaderSession.partyPullRejectedTargets = rejected;
    leaderSession.partyPullState = {};
}

function partyReferenceLevel(leaderSession) {
    return addon.botPartyPullPartyReferenceLevel(
        PartyAwareness.partyActors(leaderSession).map((a) => Number(a.fetchLevel?.() || 0)),
        Number(leaderSession?.actor?.fetchLevel?.() || 0)
    );
}

function scorePullTarget(bot, leaderSession, npc) {
    const referenceLevel = partyReferenceLevel(leaderSession);
    const radius = addon.botPartyPullSocialRadius(Number(npc.fetchClanHelpRadius?.() || 0), Number(NpcAggro.MAX_AGGRO_RADIUS));
    const pack = SpotService.idlePack(World.fetchNpcsInRadius(npc.fetchLocX(), npc.fetchLocY(), radius));
    const res = addon.botPartyPullScoreTarget(
        referenceLevel, Number(npc.fetchLevel?.() || 0), Number(SpotService.livePull(npc, pack) - 1),
        Number(npc.fetchId?.() || 0), xOf(npc), yOf(npc), xOf(leaderSession.actor), yOf(leaderSession.actor),
        xOf(bot), yOf(bot), pack.records.map((r) => ({ id: Number(r.id || 0), x: Number(r.x), y: Number(r.y) }))
    );
    return { target: npc, score: res.score, reasons: res.reasons };
}

function freeMonsters(bot) {
    const raw = World.fetchNpcsInRadius(bot.fetchLocX(), bot.fetchLocY(), PULL_SEARCH_RADIUS)
        .filter((npc) => !BotRaidSafety.isProtectedRaidEntity(npc) && npc.fetchAttackable?.() && !npc.isDead?.() && !npc.fetchDestId?.());
    return raw.length <= 1 ? raw
        : addon.botPartyPullRankByDistance(xOf(bot), yOf(bot), zOf(bot), raw.map(pt3), undefined).map((i) => raw[i]);
}

function nearestFreeMonster(bot, leaderSession) {
    const now = Date.now();
    const candidates = freeMonsters(bot).filter((npc) => rejectedTargetUntil(leaderSession, npc.fetchId()) <= now)
        .map((npc) => scorePullTarget(bot, leaderSession, npc));
    const ranked = addon.botPartyPullRankCandidates(xOf(bot), yOf(bot), zOf(bot),
        candidates.map((c) => ({ score: Number(c.score), ...pt3(c.target) }))).map((i) => candidates[i]);
    return HuntingVisibility.select(leaderSession, 'pull', bot, ranked, (c) => c.target).candidate;
}

function incomingMobOnPuller(bot) {
    const botId = Number(bot.fetchId());
    const candidates = (World.npc?.spawns || []).filter((npc) =>
        !BotRaidSafety.isProtectedRaidEntity(npc) && npc.fetchAttackable?.() && !npc.isDead?.() && Number(npc.fetchDestId?.()) === botId);
    if (!candidates.length) return null;
    const indices = addon.botPartyPullRankByDistance(xOf(bot), yOf(bot), zOf(bot), candidates.map(pt3), 5000);
    return indices.length ? candidates[indices[0]] : null;
}

function moveTo(session, bot, state, phase, target) {
    const km = addon.botPartyPullKeepMove(Boolean(state?.moveTarget), state?.movePhase ? String(state.movePhase) : undefined,
        String(phase || ''), Boolean(session.moveTimer || bot.state?.fetchTowards?.()), Boolean(session.stuckTicks),
        Number(state?.moveTarget?.locX || 0), Number(state?.moveTarget?.locY || 0), Number(state?.moveTarget?.locZ || 0),
        xOf(target), yOf(target), zOf(target));
    if (km.resetStuck) {
        session.stuckTicks = 0;
        session.lastStuckSampleAt = Date.now();
    }
    if (km.keep) return { started: false, unreachable: false };
    state.movePhase = phase;
    state.moveTarget = point(target);
    const prevDiag = session.lastPathfinding;
    if (phase === 'approach') bot.moveTo({ from: point(bot), to: point(target), previewOnly: true });
    const diag = session.lastPathfinding;
    const unreachable = addon.botPartyPullIsUnreachable(String(phase || ''), xOf(bot), yOf(bot), zOf(bot),
        xOf(target), yOf(target), zOf(target), Boolean(diag && diag !== prevDiag), diag?.lowLodWarp === true, diag?.routeUsable === false);
    if (!unreachable) bot.moveTo({ from: point(bot), to: point(target) });
    return { started: true, unreachable };
}

const clearPullMove = (state) => { delete state.movePhase; delete state.moveTarget; };
const aggroActionInFlight = (bot) => !!(bot.state?.fetchTowards?.() || bot.state?.fetchHits?.() || bot.state?.fetchCasts?.());

function abortOpeningCast(session, bot) {
    bot.attack?.abortCast?.(session, bot);
    bot.attack?.clearTimers?.();
    bot.state?.setHits?.(false);
    bot.state?.setCasts?.(false);
    bot.automation?.abortAll?.(bot);
}

function tickBotPuller(session, bot, leaderSession, settings, Generics, BotAI, searchAttempts = 0) {
    const puller = resolvePuller(leaderSession, settings);
    if (!puller || puller.session !== session) return { handled: false, puller };

    let target = clearFinishedTarget(leaderSession);
    let state = pullState(leaderSession);
    const incoming = ['approach', 'aggro'].includes(state.phase) ? incomingMobOnPuller(bot) : null;
    if (incoming) {
        if (Number(incoming.fetchId()) !== Number(target?.fetchId?.())) {
            beginTarget(leaderSession, puller, incoming, 'bot', { event: 'adopted_incoming_add', reasons: ['already_targeting_puller'] });
            state = pullState(leaderSession);
            target = incoming;
        }
        abortOpeningCast(session, bot);
        clearPullMove(state);
        state.phase = 'return';
        if (!state.announced) {
            state.announced = true;
            BotPartyChat.announce(session, { priority: 'coordination', key: `pull-aggro:${incoming.fetchId()}`, templates: [
                botText("{0} is on me. Bringing it back.", incoming.fetchName()),
                botText("Got aggro from {0} — returning to camp.", incoming.fetchName())
            ] });
        }
    }
    if (state.phase === 'aggro' && target && Number(target.fetchDestId?.()) === Number(bot.fetchId())) {
        bot.attack?.clearTimers?.();
        bot.state?.setHits?.(false);
        clearPullMove(state);
        state.phase = 'return';
        if (devDiag()) traceEncounter(leaderSession, 'aggro_confirmed');
    }

    const pause = state.phase === 'return' ? null : pauseReason(leaderSession, puller);
    if (pause) {
        if (state.phase === 'approach') { bot.automation?.abortAll?.(bot); clearPullMove(state); }
        if (state.phase === 'aggro' && Number(npcById(state.targetId)?.fetchDestId?.()) !== Number(bot.fetchId())) {
            abortOpeningCast(session, bot);
            state.phase = 'approach';
            state.aggroRequestedAt = undefined;
        }
        return { handled: true, puller, paused: pause };
    }

    if (target && state.phase === 'approach' && !HuntingVisibility.canSee(bot, target)) {
        bot.automation?.abortAll?.(bot);
        clearPullMove(state);
        rejectTarget(leaderSession, target);
        target = null;
        state = pullState(leaderSession);
    }

    if (!target) {
        if (hasDeadPartyMember(leaderSession)) return { handled: true, puller, action: 'party_revival' };
        if (Number(leaderSession.partyPullSearchRetryAt || 0) > Date.now()) return { handled: true, puller, action: 'route_search_cooldown' };
        const selection = nearestFreeMonster(bot, leaderSession);
        target = selection?.target || null;
        if (!target) {
            if (freeMonsters(bot).some((npc) => rejectedTargetUntil(leaderSession, npc.fetchId()) > Date.now())) {
                leaderSession.partyPullSearchRetryAt = Date.now() + PULL_ROUTE_SEARCH_COOLDOWN_MS;
                BotPartyChat.announce(session, { priority: 'coordination', dedupeMs: 30000, key: `pull-no-route:${session.actor.fetchId()}`, templates: [
                    botText("I can't find a safe route to the nearby mobs. Holding here."),
                    botText("No reachable pull target from here. Waiting for a better route.")
                ] });
                return { handled: true, puller, action: 'no_reachable_targets' };
            }
            return { handled: true, puller, idle: true };
        }
        leaderSession.partyPullSearchRetryAt = undefined;
        beginTarget(leaderSession, puller, target, 'bot', selection);
        state = pullState(leaderSession);
    }

    const step = addon.botPartyPullEvalPhaseStep(String(state.phase || ''), xOf(bot), yOf(bot), zOf(bot),
        xOf(target), yOf(target), zOf(target), xOf(leaderSession.actor), yOf(leaderSession.actor), zOf(leaderSession.actor),
        Number(target.fetchDestId?.()) === Number(bot.fetchId()), aggroActionInFlight(bot),
        Number(state.aggroRequestedAt || 0), Date.now());

    if (step.outcome === 'approach_move') {
        if (moveTo(session, bot, state, 'approach', target).unreachable) {
            bot.automation?.abortAll?.(bot);
            rejectTarget(leaderSession, target);
            if (searchAttempts + 1 < PULL_ROUTE_SEARCH_BATCH) {
                return tickBotPuller(session, bot, leaderSession, settings, Generics, BotAI, searchAttempts + 1);
            }
            return { handled: true, puller, action: 'searching_reachable_target', target };
        }
        return { handled: true, puller, action: 'approach', target };
    }
    if (step.outcome === 'approach_attack') {
        bot.automation?.abortAll?.(bot);
        clearPullMove(state);
        bot.select({ id: target.fetchId() });
        BotAI.executeCombat(session, bot, target, Generics, { basicAttackOnly: true });
        state.phase = step.nextPhase;
        state.aggroRequestedAt = Date.now();
        if (devDiag()) traceEncounter(leaderSession, 'aggro_requested');
        if (!state.announced) {
            state.announced = true;
            BotPartyChat.announce(session, { priority: 'coordination', key: `pull:${target.fetchId()}`, templates: [
                botText("Pulling {0} to camp.", target.fetchName()),
                botText("Bringing {0} back — hold camp.", target.fetchName())
            ] });
        }
        return { handled: true, puller, action: 'aggro', target };
    }
    if (step.outcome === 'aggro_wait') return { handled: true, puller, action: 'wait_for_aggro', target };
    if (step.outcome === 'aggro_retry') { state.phase = step.nextPhase; clearPullMove(state); return { handled: true, puller, action: 'retry_aggro', target }; }
    if (step.outcome === 'aggro_confirmed_return_move' || step.outcome === 'aggro_confirmed_deliver') {
        state.phase = 'return';
        if (devDiag()) traceEncounter(leaderSession, 'aggro_confirmed');
    }
    if (step.outcome === 'aggro_confirmed_return_move' || step.outcome === 'return_move') {
        moveTo(session, bot, state, 'return', leaderSession.actor);
        return { handled: true, puller, action: 'return', target };
    }
    if (step.outcome === 'aggro_confirmed_deliver' || step.outcome === 'return_deliver') {
        clearPullMove(state);
        state.phase = step.nextPhase;
        if (devDiag()) traceEncounter(leaderSession, 'delivered', { durationMs: Date.now() - Number(state.startedAt || Date.now()) });
        return { handled: false, puller, target };
    }
    return step.outcome === 'engage' ? { handled: false, puller, target } : { handled: true, puller, action: 'wait_for_mob', target };
}

function current(leaderSession, settings) {
    const group = leaderSession?.clanCommandParty;
    if (group?.active) return current(group.commander, invoke('GameServer/Bot/AI/PartyCompanionService').getSettings(group.commander));
    if (leaderSession?.partyPullState?.type === 'raid'
        && Number(leaderSession.partyRaidEngagement?.bossId) === Number(leaderSession.partyPullState.raidBossId)) {
        return { enabled: false, puller: null, target: null, paused: null };
    }
    const puller = resolvePuller(leaderSession, settings);
    if (!puller) return { enabled: false, puller: null, target: null, paused: null };
    const target = clearFinishedTarget(leaderSession);
    const state = pullState(leaderSession);
    const engageable = addon.botPartyPullEvalCurrent(Boolean(puller.actor), Boolean(leaderSession?.actor),
        puller.actor ? xOf(puller.actor) : 0, puller.actor ? yOf(puller.actor) : 0,
        leaderSession?.actor ? xOf(leaderSession.actor) : 0, leaderSession?.actor ? yOf(leaderSession.actor) : 0,
        Boolean(target), target ? xOf(target) : 0, target ? yOf(target) : 0,
        String(state.source || ''), String(state.phase || ''),
        state.source === 'bot' ? false : targetIsEngageable(leaderSession, target, puller));
    return {
        enabled: true, puller, target, paused: pauseReason(leaderSession, puller), engageable,
        phase: state.phase || null, selectionScore: state.selectionScore ?? null, selectionReasons: state.selectionReasons || []
    };
}

module.exports = {
    beginRaid, enabled, resolvePuller, supportMembers, supportProviders, observeLeaderTarget,
    tickBotPuller, current, targetIsEngageable, targetDeliveredToCamp, travellingPullerAwayFromCamp,
    actorCanEngage, canDeliverPull, hasDeadPartyMember, attackRange, scorePullTarget,
    cancelForRevival, cancel, PULL_AGGRO_TIMEOUT_MS
};
