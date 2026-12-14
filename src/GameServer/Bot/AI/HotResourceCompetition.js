const Policy = require('../../Social/ResourceCompetitionPolicy');
const Visible = require('../../Social/VisibleStrength');
const { hotStanding } = require('../../Social/PvpAggression');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelCompValidateSide',
    'botAiPlanTravelCompEvalAvailable',
    'botAiPlanTravelCompEvalTick',
    'botAiPlanTravelCompBlockedTarget',
    'botAiPlanTravelCompResolveAction'
]);

const WAIT_MS = 15000, COOLDOWN_MS = 120000;
const report = { decisions: {}, yields: 0, avoids: 0, parties: 0, recruits: 0, rejected: 0, recent: [] };
const id = (s) => Number(s?.actor?.fetchId?.() || 0);
const loc = (a) => ({ locX: a.fetchLocX(), locY: a.fetchLocY(), locZ: a.fetchLocZ() });
const autonomous = (s) => !!s?.actor && String(s.accountId || '').startsWith('bot_') && !s.partyCompanion && !s.followPlayerSession && !s.staticService && !s.arenaEphemeral;
const memory = () => invoke('GameServer/Social/InteractionMemoryRuntime');
const threats = () => invoke('GameServer/Bot/AI/BotPvpThreats');
const incoming = (unit) => {
    const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    return unit.sessions.some((s) => s.pvpDefense || s.pvpRevenge || s.pendingPvpProvocation || threats().context(s).threats.length || Awareness.npcThreateningActor(s));
};
const clear = (hold) => { for (const s of hold.unit.sessions) if (s.hotCompetitionHold === hold) s.hotCompetitionHold = null; };

function side(session) {
    if (!autonomous(session)) return null;
    const party = session.hotBackgroundPartyId ? invoke('GameServer/Bot/Population/BackgroundPartyState').find(session.hotBackgroundPartyId) : null;
    const sessions = party ? invoke('GameServer/Bot/AI/HotBackgroundParty').roster(session).filter((m) => !m.playerAutopilot) : [session];
    const res = loadAddon().botAiPlanTravelCompValidateSide({
        autonomous: true, hasBgPartyId: !!session.hotBackgroundPartyId, partyId: party?.partyId != null ? String(party.partyId) : undefined,
        partyStatus: String(party?.status || ''), partyMemberCount: Number(party?.memberIds?.length || 0),
        partyLeaderId: Number(party?.leaderId || 0), partyUpdatedAt: Number(party?.updatedAt || 0),
        hasColdParty: !!session.coldLifeState?.party?.partyId, memberIds: sessions.map(id)
    });
    return res.valid ? { party, sessions, owner: sessions[res.ownerIdx] || session, principal: session, signature: res.signature } : null;
}

function available(s) {
    return !!s?.actor && loadAddon().botAiPlanTravelCompEvalAvailable({
        autonomous: autonomous(s), aiActive: s.aiActive !== false, staging: !!s.populationStaging, hunting: s.plan === 'hunting',
        alive: !!threats().alive(s.actor), hpPos: s.actor.fetchHp() > 0,
        noBusyFlags: !s.pvpDefense && !s.pvpRevenge && !s.pendingPvpProvocation && !s.pvpEncounter && !s.trade && !s.activeTrade && !s.activeNegotiation && !s.pendingPartyInvite && !s.clanAllianceQuest && !s.spotRelocation && !s.supplyErrandPhase,
        noThreats: !threats().context(s).threats.length, notArena: !invoke('GameServer/World/ArenaCombatRules').isArenaParticipant(s.actor),
        canBasic: !!invoke('GameServer/Effects/EffectRestrictions').canUseBasicAction(s.actor)
    });
}

function hold(unit, mob, action, now, peer, destinations = null) {
    const command = { unit, mob, action, peerId: id(peer), until: now + (action === 'coexist' ? 1000 : WAIT_MS), destinations, nextMove: new Map() };
    for (const s of unit.sessions) {
        invoke('GameServer/Bot/AI/BotPvpTactics').stop(s, s.actor);
        s.currentTargetId = undefined; s.actor.unselect?.(); s.hotCompetitionHold = command;
        s.lastDecision = { action: `competition_${action}`, targetId: mob.fetchId(), peerId: id(peer), at: now };
    }
    unit.owner.backgroundHuntTarget = null;
    return command;
}

function tick(session, now = Date.now()) {
    const cmd = session.hotCompetitionHold, to = cmd?.destinations?.get(id(session)), bot = session.actor;
    const ev = loadAddon().botAiPlanTravelCompEvalTick({
        now, hasCmd: !!cmd, hasCommit: !!session.hotCompetitionCommit, incomingSelf: !cmd && !!session.hotCompetitionCommit && incoming({ sessions: [session] }),
        cmdUntil: Number(cmd?.until || 0), sigMatches: !!cmd && side(session)?.signature === cmd.unit.signature,
        incomingUnit: !!cmd && incoming(cmd.unit), allAvailable: !!cmd && cmd.unit.sessions.every(available),
        hasDest: !!to, casts: !!bot?.state?.fetchCasts?.(), hits: !!bot?.state?.fetchHits?.(),
        pendingPath: !!session.pendingPathRequest, towards: !!bot?.state?.fetchTowards?.(),
        distTo: to && bot ? Math.hypot(bot.fetchLocX() - to.locX, bot.fetchLocY() - to.locY) : 0,
        nextMoveAt: cmd ? Number(cmd.nextMove.get(id(session)) || 0) : 0
    });
    if (ev.action === 'clear') { clear(cmd); return false; }
    if (ev.action === 'move') { cmd.nextMove.set(id(session), ev.nextMoveAt); bot.moveTo({ from: loc(bot), to }); }
    return ev.result;
}

function blockedTarget(session, mob, now = Date.now()) {
    const decision = session?.hotCompetitionDecision, avoid = session?.hotCompetitionAvoid;
    const ev = loadAddon().botAiPlanTravelCompBlockedTarget({
        autonomous: autonomous(session), decisionMatches: !!decision && decision.mob === mob,
        decisionAction: String(decision?.action || ''), decisionUntil: Number(decision?.until || 0),
        claimantMatches: !!decision && invoke('GameServer/Bot/AI/BotMobCompetition').owner(mob, now) === decision.claimant,
        hasAvoid: !!avoid, avoidUntil: Number(avoid?.until || 0),
        mobX: Number(mob?.fetchLocX?.() || 0), mobY: Number(mob?.fetchLocY?.() || 0), mobZ: Number(mob?.fetchLocZ?.() || 0),
        avoidX: Number(avoid?.loc?.locX || 0), avoidY: Number(avoid?.loc?.locY || 0), avoidZ: Number(avoid?.loc?.locZ || 0), now
    });
    if (ev.clearAvoid) session.hotCompetitionAvoid = null;
    return ev.blocked;
}

function beforeAttack(session, mob, now = Date.now(), rng = Math.random) {
    if (session?.botSiegeParty || !autonomous(session) || mob?.fetchKind?.() !== 'Monster' || !threats().alive(mob) || !(mob.fetchHp() > 0) || invoke('GameServer/Bot/AI/BotRaidSafety').isProtectedRaidEntity(mob)) return false;
    const claimant = invoke('GameServer/Bot/AI/BotMobCompetition').owner(mob, now);
    if (!claimant || !autonomous(claimant.session) || claimant === session.actor || invoke('GameServer/Bot/AI/BotPvpRisk').sameParty(session, claimant.session)) return false;
    const a = side(session), b = side(claimant.session);
    if (!a || !b || a.sessions.some((s) => b.sessions.includes(s))) return false;
    if (incoming(a) || a.sessions.some((s) => s.actor.state.fetchHits?.() || s.actor.state.fetchCasts?.())) return false;
    if (tick(session, now)) return true;
    const all = [...a.sessions, ...b.sessions];
    const ready = () => all.every((s) => available(s) && threats().distance(s.actor, session.actor) <= 1800) && side(session)?.signature === a.signature && side(claimant.session)?.signature === b.signature;
    if (!ready() || all.some((s) => s.hotCompetitionCommit)) return true;
    const prev = a.owner.hotCompetitionDecision;
    if (prev?.mob === mob && prev.claimant === claimant && prev.signature === a.signature && prev.peerSignature === b.signature && now < prev.until) return prev.action !== 'contest';
    if (now < Math.max(Number(a.owner.nextHotCompetitionAt || 0), Number(b.owner.nextHotCompetitionAt || 0))) { hold(a, mob, 'yield', now, claimant.session); return true; }
    const ab = memory().assess({ id: id(session) }, { id: id(claimant.session) }, {}, now), ba = memory().assess({ id: id(claimant.session) }, { id: id(session) }, {}, now);
    if (!ab.ready || !ba.ready) { hold(a, mob, 'yield', now, claimant.session); return true; }
    const npcId = Number(mob.fetchSelfId());
    const supply = Math.max(1, invoke('GameServer/World/World').fetchNpcsInRadius(session.actor.fetchLocX(), session.actor.fetchLocY(), 1800).filter((n) => n.fetchKind?.() === 'Monster' && n.fetchSelfId() === npcId && threats().alive(n) && n.fetchHp() > 0 && Math.abs(n.fetchLocZ() - session.actor.fetchLocZ()) < 500).length);
    const unit = (s) => { const seen = Visible.actorSide(s.sessions.map((m) => m.actor)); return { partyId: s.party?.partyId, size: s.sessions.length, level: s.sessions.reduce((sum, m) => sum + m.actor.fetchLevel(), 0) / s.sessions.length, own: { look: seen.look, people: seen.people }, seen, ...hotStanding(s.principal.actor) }; };
    const Voice = invoke('GameServer/Bot/AI/BotChatVoice'), actorPersona = Voice.profile(session), peerPersona = Voice.profile(claimant.session);
    const key = `hot_competition:${id(session)}:${id(claimant.session)}:${mob.fetchId()}:${now}`;
    const outcome = Policy.decide({ pressure: all.length / supply, actor: unit(a), peer: unit(b), towardPeer: ab, towardActor: ba, actorPersona, peerPersona, rng, key, actorKnowledge: actorPersona ? { source: session, persona: actorPersona, key: `${key}:0` } : null, peerKnowledge: peerPersona ? { source: claimant.session, persona: peerPersona, key: `${key}:1` } : null });
    all.forEach((s) => { s.nextHotCompetitionAt = now + COOLDOWN_MS; });
    a.owner.hotCompetitionDecision = { mob, claimant, signature: a.signature, peerSignature: b.signature, action: outcome.action, until: now + COOLDOWN_MS };
    a.sessions.forEach((s) => { s.hotCompetitionDecision = a.owner.hotCompetitionDecision; });
    report.decisions[outcome.action] = (report.decisions[outcome.action] || 0) + 1;
    const event = { at: now, actorId: id(session), peerId: id(claimant.session), action: outcome.action, reason: outcome.reason };
    report.recent = [...report.recent, event].slice(-12);
    if (outcome.action === 'contest') return false;
    if (outcome.action === 'offer_party' && outcome.accepted) {
        const revisions = all.map((s) => memory().snapshot(id(s))?.revision);
        const valid = () => ready() && !incoming(a) && all.every((s, i) => revisions[i] !== undefined && memory().snapshot(id(s))?.revision === revisions[i]);
        const relationships = () => a.sessions.every((x) => b.sessions.every((y) => [[x, y], [y, x]].every(([s, t]) => { const r = memory().assess({ id: id(s) }, { id: id(t) }); return r.ready && r.disposition !== 'hostile' && !r.diplomaticEnemy; })));
        hold(a, mob, 'offer_party', now, claimant.session);
        const spot = invoke('GameServer/Bot/AI/SpotService').findCurrentSpot(loc(session.actor));
        const pending = spot?.id && relationships() ? require('./HotCompetitionParty').form([a, b], { at: now, spotId: spot.id, npcId, mob }, () => valid() && relationships()) : Promise.resolve({ ok: false, reason: 'party_context_unavailable' });
        a.owner.hotCompetitionPending = pending.then((result) => { Object.assign(event, result); if (result.ok) report[result.recruited ? 'recruits' : 'parties']++; else report.rejected++; }).catch((error) => { Object.assign(event, { ok: false, reason: 'party_error', error: error.message }); report.rejected++; });
        return true;
    }
    const plans = outcome.action === 'avoid' ? a.sessions.map((s) => invoke('GameServer/Bot/AI/BotRetreatPlanner').plan(s.actor, claimant, { distance: 1400 })) : [];
    const avoidOk = plans.length > 0 && plans.every((p) => p.safe && p.movesAway && p.routeUsable);
    const destinations = avoidOk ? new Map(a.sessions.map((s, i) => [id(s), plans[i].requestedTo])) : null;
    const resolved = loadAddon().botAiPlanTravelCompResolveAction(String(outcome.action), avoidOk);
    if (resolved.isAvoid) { a.sessions.forEach((s) => { s.hotCompetitionAvoid = { loc: loc(mob), until: now + COOLDOWN_MS }; }); report.avoids++; }
    if (resolved.isYield) report.yields++;
    Object.assign(event, { ok: true, executed: resolved.executed, affectedIds: a.sessions.map(id) });
    hold(a, mob, resolved.executed, now, claimant.session, destinations);
    a.sessions.forEach((s) => tick(s, now));
    return true;
}

module.exports = { beforeAttack, tick, blockedTarget, side, report, WAIT_MS, COOLDOWN_MS };
