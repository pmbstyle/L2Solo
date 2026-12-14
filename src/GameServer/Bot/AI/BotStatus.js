const addon = require('../../../NativeAddon').createRequiredLoader([
    'botStatusRatio', 'botStatusDistanceXy', 'botStatusDecisionSummary', 'botStatusClassify', 'botStatusSummarize'
])();
const ActorQueries = require('../../World/ActorSpatialQueries');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
const BotBuffs = invoke('GameServer/Bot/AI/BotBuffs');
const TownPathfinder = invoke('GameServer/Bot/AI/TownPathfinder');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');
const PartyPulling = invoke('GameServer/Bot/AI/PartyPulling');
const PartyCombatState = invoke('GameServer/Bot/AI/PartyCombatState');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const GearSkillHints = invoke('GameServer/Bot/AI/GearSkillHints');
const HotBotPolicyOverlay = invoke('GameServer/Bot/AI/HotBotPolicyOverlay');
const BotAmbientDirector = invoke('GameServer/Bot/AI/BotAmbientDirector');
const BotInferenceBudget = invoke('GameServer/Bot/AI/BotInferenceBudget');
const LangfuseTracing = invoke('GameServer/Bot/AI/LangfuseTracing');
const BotTargetScorer = invoke('GameServer/Bot/AI/BotTargetScorer');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const NpcObjectIndex = require('../../World/NpcObjectIndex');

const ratio = (value, max) => addon.botStatusRatio(Number(value), Number(max));
const distance2d = (a, b) => (!a || !b ? null : addon.botStatusDistanceXy(Number(a.locX), Number(a.locY), Number(b.locX), Number(b.locY)));
const actorLocation = (actor) => (!actor ? null : { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });

function actorSummary(actor, fromActor) {
    if (!actor) return null;
    const loc = actorLocation(actor);
    return {
        id: actor.fetchId(), name: actor.fetchName(), level: actor.fetchLevel(), loc,
        distance: fromActor ? distance2d(loc, actorLocation(fromActor)) : null,
        dead: actor.state ? actor.state.fetchDead() : actor.isDead(),
        karma: typeof actor.fetchKarma === 'function' ? actor.fetchKarma() : 0
    };
}

function decisionSummary(decision, kind = 'decision') {
    if (!decision) return 'none';
    return addon.botStatusDecisionSummary({
        scoreText: decision.score !== undefined && Number.isFinite(Number(decision.score)) ? String(decision.score) : undefined,
        reasons: Array.isArray(decision.reasons) && decision.reasons.length > 0 ? decision.reasons.slice(0, 3).map((r) => (r == null ? '' : String(r))) : [],
        reason: decision.reason ? String(decision.reason) : undefined,
        targetName: decision.targetName ? String(decision.targetName) : undefined,
        targetId: decision.targetId ? String(decision.targetId) : undefined,
        skillName: decision.skillName ? String(decision.skillName) : undefined,
        skillId: decision.skillId ? String(decision.skillId) : undefined,
        action: decision.action ? String(decision.action) : undefined,
        threatName: decision.threatName ? String(decision.threatName) : undefined,
        threatId: decision.threatId ? String(decision.threatId) : undefined
    }, kind === undefined ? 'decision' : String(kind));
}

function partyMemberSummary(memberSession, leaderSession, bot) {
    const actor = memberSession?.actor;
    const summary = actorSummary(actor, bot);
    if (!summary) return null;
    return {
        ...summary, role: BotRoles.inferRole(actor), leader: memberSession === leaderSession, self: actor === bot,
        hpPct: ratio(actor.fetchHp(), actor.fetchMaxHp()), mpPct: ratio(actor.fetchMp(), actor.fetchMaxMp()),
        stance: memberSession.botStay ? 'stay' : 'follow'
    };
}

function partyThreatSummary(leaderSession, bot) {
    const threat = PartyAwareness.findThreatTargetingPartyProjected(leaderSession);
    if (!threat?.actor) return null;
    return { type: threat.type, source: threat.source || null, targetId: threat.targetId || null, actor: actorSummary(threat.actor, bot) };
}

function findTarget(session, bot) {
    if (!session.currentTargetId) return null;
    const World = invoke('GameServer/World/World');
    const candidate = World.registeredActorById(session.currentTargetId)?.session;
    const userSession = candidate?.actor && candidate.actor.fetchId() === session.currentTargetId ? candidate : null;
    if (userSession?.actor) return { type: 'user', ...actorSummary(userSession.actor, bot) };
    const npc = NpcObjectIndex.find(World, session.currentTargetId);
    if (npc) {
        if (BotRaidSafety.isProtectedRaidEntity(npc)) return null;
        return { type: 'npc', ...actorSummary(npc, bot), attackable: npc.fetchAttackable() };
    }
    return { type: 'unknown', id: session.currentTargetId };
}

function nearbySnapshot(bot, session) {
    const World = invoke('GameServer/World/World');
    const loc = actorLocation(bot);
    let realPlayers = 0, friendlyBots = 0, hostilePlayers = 0, attackableNpcs = 0, eligibleAttackableNpcs = 0;
    const attackableNames = new Map();

    ActorQueries.near(World, bot, 1500).forEach((s) => {
        const actor = s.actor;
        if (!actor || actor === bot || !actor.fetchIsOnline()) return;
        if (distance2d(actorLocation(actor), loc) > 1500) return;
        if (s.accountId && s.accountId.startsWith('bot_')) friendlyBots++;
        else realPlayers++;
        if (typeof actor.fetchKarma === 'function' && actor.fetchKarma() > 0) hostilePlayers++;
    });

    World.fetchNpcsInRadius(bot.fetchLocX(), bot.fetchLocY(), 1500).forEach((npc) => {
        if (!BotRaidSafety.isProtectedRaidEntity(npc) && npc.fetchAttackable() && !npc.isDead()) {
            attackableNpcs++;
            const name = String(npc.fetchName?.() || 'Unknown NPC');
            attackableNames.set(name, Number(attackableNames.get(name) || 0) + 1);
            const levelGap = Number(npc.fetchLevel?.() || bot.fetchLevel()) - Number(bot.fetchLevel() || 1);
            if (levelGap >= BotTargetScorer.MIN_LEVEL_GAP && levelGap <= BotTargetScorer.MAX_LEVEL_ADVANTAGE) eligibleAttackableNpcs++;
        }
    });

    const attackableNpcNames = [...attackableNames.entries()]
        .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
        .slice(0, 3)
        .map(([name, count]) => ({ name, count }));
    const scan = session?.huntingTargetScan;
    if (session?.plan === 'hunting' && scan && Date.now() - scan.at < 10000 && distance2d(loc, scan.loc) <= 128) {
        attackableNpcs = scan.attackableNpcs;
        eligibleAttackableNpcs = scan.eligibleAttackableNpcs;
    }
    const engaged = session?.plan === 'hunting' && NpcObjectIndex.find(World, session.currentTargetId);
    if (engaged && engaged.fetchAttackable?.() && !engaged.isDead?.() && !BotRaidSafety.isProtectedRaidEntity(engaged)) {
        attackableNpcs = Math.max(1, attackableNpcs);
        eligibleAttackableNpcs = Math.max(1, eligibleAttackableNpcs);
    }
    return { realPlayers, friendlyBots, hostilePlayers, attackableNpcs, eligibleAttackableNpcs, attackableNpcNames };
}

function tradeSnapshot(session, bot) {
    const store = bot.fetchPrivateStore && bot.fetchPrivateStore();
    const loot = session.lastLootRequest || null;
    const active = invoke('GameServer/Bot/BotTradeService').activeTradeSummary(session);
    const negotiation = invoke('GameServer/Bot/Economy/BotNegotiationService').activeSummary(session);
    return {
        active, negotiation,
        store: store ? { type: store.storeType === 3 ? 'buy' : 'sell', title: store.title || '', town: store.town || null, items: store.items ? store.items.length : 0 } : null,
        shoppingTarget: session.shoppingTarget || null, last: session.lastTradeSummary || null,
        lootRequest: loot ? { playerName: loot.playerName, itemName: loot.itemName, amount: loot.amount, reason: loot.reason || null, demandScore: loot.demandScore || null, expiresAt: loot.expiresAt } : null
    };
}

function personaSnapshot(session) {
    const persona = invoke('GameServer/Bot/AI/BotPersona').of(session);
    if (!persona?.primaryDrive || !persona?.archetype || !persona?.traits) return null;
    return { primaryDrive: persona.primaryDrive, archetype: persona.archetype, traits: { ...persona.traits }, textCard: persona.textCard || '', dialogueVoice: persona.dialogueVoice || '' };
}

const INTENT_SHORTCUT_PLANS = new Set(['resting', 'shopping', 'getting_buffed', 'fleeing', 'pk_fleeing', 'merchant', 'following', 'pk_hunting']);

const BotStatus = {
    getStatus(session) {
        const bot = session.actor;
        if (!bot) return { available: false, reason: 'missing_actor' };

        const hp = bot.fetchHp(), maxHp = bot.fetchMaxHp(), mp = bot.fetchMp(), maxMp = bot.fetchMaxMp();
        const hpPct = ratio(hp, maxHp), mpPct = ratio(mp, maxMp);
        const role = BotRoles.inferRole(bot);
        const dead = bot.state.fetchDead();
        const ambient = BotAmbientDirector.snapshot(session);
        const target = findTarget(session, bot);
        const leaderSession = session.followPlayerSession && session.partyCompanion === true ? session.followPlayerSession : null;
        const partySettings = leaderSession ? PartyCompanionService.getSettings(leaderSession) : null;
        const pull = leaderSession ? PartyPulling.current(leaderSession, partySettings) : null;
        const combat = leaderSession ? PartyCombatState.combatState(leaderSession) : null;
        const isAssignedPuller = partySettings?.pullMode === 'bot' && Number(partySettings.pullerId || 0) === Number(bot.fetchId());
        let party = leaderSession ? {
            leader: actorSummary(leaderSession.actor, bot), role, settings: partySettings,
            stance: isAssignedPuller ? 'pulling' : (session.botStay ? 'stay' : 'follow'),
            roleStance: BotRoles.partyRoleStance(role), autoTaunt: session.autoTaunt !== false,
            pull: pull?.enabled ? {
                mode: partySettings.pullMode, pullerId: pull.puller?.actor?.fetchId?.() || null, targetId: pull.target?.fetchId?.() || null,
                phase: pull.phase, paused: pull.paused || null, selectionScore: pull.selectionScore ?? null, selectionReasons: pull.selectionReasons || []
            } : null,
            decision: session.roleDecision || null,
            members: PartyAwareness.partySessions(leaderSession).map((m) => partyMemberSummary(m, leaderSession, bot)).filter(Boolean),
            threat: partyThreatSummary(leaderSession, bot),
            combat: combat?.active ? { reason: combat.reason, targetId: combat.target?.fetchId?.() || null, targetName: combat.target?.fetchName?.() || null } : null,
            recovery: leaderSession.partyRecoveryCast && Number(leaderSession.partyRecoveryCast.expiresAt || 0) > Date.now()
                ? { kind: 'recharge', providerId: leaderSession.partyRecoveryCast.providerId, targetId: leaderSession.partyRecoveryCast.targetId, expiresAt: leaderSession.partyRecoveryCast.expiresAt }
                : null,
            revival: leaderSession.partyRevivalAttempt
                ? { providerId: leaderSession.partyRevivalAttempt.providerId, targetId: leaderSession.partyRevivalAttempt.targetId, source: leaderSession.partyRevivalAttempt.source, startedAt: leaderSession.partyRevivalAttempt.startedAt }
                : null
        } : null;

        if (!party && session.hotBackgroundPartyId) {
            const background = invoke('GameServer/Bot/AI/HotBackgroundParty');
            const leader = background.leader(session);
            party = {
                id: session.hotBackgroundPartyId, leader: actorSummary(leader.actor, bot),
                role: session.coldLifeState?.party?.role || role, stance: 'shared_hunt',
                members: background.roster(session).map((member) => partyMemberSummary(member, leader, bot)),
                decision: session.lastDecision || null
            };
        }

        const rawDebuffs = EffectStore.activeDebuffs(bot);
        const needsRestBoth = !session.pvpDefense && !dead && !session.clanHallVisit && !INTENT_SHORTCUT_PLANS.has(session.plan)
            ? Boolean(RestPolicy.needsRest(bot, hpPct, mpPct))
            : false;
        const classified = addon.botStatusClassify({
            hp: Number(hp), maxHp: Number(maxHp), mp: Number(mp), maxMp: Number(maxMp),
            baseRunSpd: Number(bot.fetchRunSpd?.()) || 0, collectiveRunSpd: Number(bot.fetchCollectiveRunSpd?.()) || 0,
            dead: Boolean(dead), hasPvpDefense: Boolean(session.pvpDefense),
            pvpDefenseAction: session.pvpDefense?.action !== undefined ? String(session.pvpDefense.action) : undefined,
            hasClanHallVisit: Boolean(session.clanHallVisit),
            plan: session.plan ? String(session.plan) : undefined,
            resumeAfterBuffReason: session.resumeAfterBuff?.reason ? String(session.resumeAfterBuff.reason) : undefined,
            hasTarget: Boolean(target), botStay: Boolean(session.botStay),
            needsRestBoth, needsRestHp: Boolean(RestPolicy.needsRest(bot, hpPct, 1)), needsRestMp: Boolean(RestPolicy.needsRest(bot, 1, mpPct)),
            stuckTicks: Number(session.stuckTicks || 0),
            leaderDistance: party?.leader && typeof party.leader.distance === 'number' ? party.leader.distance : Number.NaN,
            noTargetTicks: Number(session.noTargetTicks || 0),
            debuffRemainingMs: rawDebuffs.map((effect) => Number(EffectStore.remainingMs(bot, effect.key)))
        });
        const devDiag = invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true;

        return {
            available: true, id: bot.fetchId(), name: bot.fetchName(), level: bot.fetchLevel(), classId: bot.fetchClassId(),
            mode: classified.mode, intent: classified.intent, role,
            roleDecision: dead ? null : session.roleDecision || null,
            decisions: {
                role: dead ? null : session.roleDecision || null, hunt: dead ? null : session.lastDecision || null,
                target: dead ? null : session.lastTargetEvaluation || null, combat: dead ? null : session.lastCombatDecision || null,
                pvp: dead ? null : session.lastPvpDecision || null
            },
            home: { region: session.homeRegion || null, visitor: !!session.visitor },
            loc: actorLocation(bot),
            vitals: { hp, maxHp, hpPct: classified.hpPct, mp, maxMp, mpPct: classified.mpPct },
            target, party, spot: session.currentSpot || null,
            build: GearSkillHints.forCharacter(bot, { role }),
            movement: {
                moving: !!session.moveTimer || !!bot.state.fetchTowards(),
                towards: bot.state.fetchTowards() || false,
                speed: {
                    baseRun: Number(bot.fetchRunSpd?.()) || 0, collectiveRun: Number(bot.fetchCollectiveRunSpd?.()) || 0,
                    baseWalk: Number(bot.fetchWalkSpd?.()) || 0, collectiveWalk: Number(bot.fetchCollectiveWalkSpd?.()) || 0,
                    multiplier: classified.speedMultiplier, walking: bot.state.fetchWalkin?.() === true
                },
                trace: devDiag && Array.isArray(session.movementTrace) ? session.movementTrace.slice(-24) : null,
                stuckTicks: session.stuckTicks || 0, followTarget: session.lastFollowMoveTarget || null,
                followHeldAt: session.lastFollowMoveHeldAt || null, townRoute: session.townRoutePlan || null,
                pathfinding: session.lastPathfinding || null,
                pathSummary: devDiag ? TownPathfinder.describeDiagnostics(session.lastPathfinding?.townRoute) : null,
                retreat: session.lastRetreatPlan ? {
                    threatId: session.lastRetreatPlan.threatId, to: session.lastRetreatPlan.to,
                    selectedAngle: session.lastRetreatPlan.selectedAngle, movesAway: session.lastRetreatPlan.movesAway,
                    emergencyFallback: session.lastRetreatPlan.emergencyFallback, safe: session.lastRetreatPlan.safe,
                    routeUsable: session.lastRetreatPlan.routeUsable, hazardCount: session.lastRetreatPlan.hazardCount,
                    newAggroCount: session.lastRetreatPlan.newAggroCount, endpointAggroCount: session.lastRetreatPlan.endpointAggroCount,
                    at: session.lastRetreatPlan.at
                } : null
            },
            buffs: BotBuffs.snapshot(bot),
            debuffs: rawDebuffs.map((effect, i) => ({ key: effect.key, name: effect.name, remainingSec: classified.debuffRemainingSecs[i] })),
            timers: { deathStartedAt: session.deathTimerStart || null, fleeStartedAt: session.fleeStart || null, shopStartedAt: session.shopTimer || null },
            nearby: nearbySnapshot(bot, session), trade: tradeSnapshot(session, bot), ambient,
            inference: BotInferenceBudget.snapshot(session),
            llm: devDiag ? { last: session.lastBrainTelemetry || null, context: session.lastBrainContextTelemetry || null, langfuse: LangfuseTracing.status() } : { enabled: false },
            persona: personaSnapshot(session), policy: HotBotPolicyOverlay.status(session),
            social: session.socialSummary || null, lastSocialEvent: session.lastSocialEvent || null,
            blockers: classified.blockers
        };
    },

    summarize(status) {
        if (!status || !status.available) return 'Bot status unavailable.';
        return addon.botStatusSummarize({
            name: String(status.name), mode: String(status.mode), intent: String(status.intent), role: String(status.role),
            hpPct: Number(status.vitals.hpPct), mpPct: Number(status.vitals.mpPct),
            targetName: status.target?.name ? String(status.target.name) : undefined,
            spotName: status.spot?.name ? String(status.spot.name) : undefined,
            homeRegion: status.home?.region ? String(status.home.region) : undefined,
            homeVisitor: Boolean(status.home?.visitor),
            social: status.social ? { playerName: String(status.social.playerName), relationship: String(status.social.relationship), trust: String(status.social.trust) } : undefined,
            ambient: status.ambient ? { mood: String(status.ambient.mood), intent: String(status.ambient.intent) } : undefined,
            inference: status.inference ? { requests: String(status.inference.requests), maxRequests: String(status.inference.maxRequests) } : undefined,
            roleDecision: status.roleDecision ? { action: String(status.roleDecision.action), reason: String(status.roleDecision.reason) } : undefined,
            targetScore: status.decisions?.target ? String(status.decisions.target.score) : undefined,
            combat: status.decisions?.combat ? {
                head: String(status.decisions.combat.skillId || status.decisions.combat.action),
                score: status.decisions.combat.score !== null && status.decisions.combat.score !== undefined ? String(status.decisions.combat.score) : 'na'
            } : undefined,
            pvp: status.decisions?.pvp ? {
                head: String(status.decisions.pvp.action),
                score: status.decisions.pvp.score !== null && status.decisions.pvp.score !== undefined ? String(status.decisions.pvp.score) : 'na'
            } : undefined,
            build: status.build ? { grade: String(status.build.grade), weapon: String(status.build.weapon), armor: String(status.build.armor) } : undefined,
            pathTown: Boolean(status.movement?.pathfinding?.townRoute?.changedTarget),
            buffsRefresh: Boolean(status.buffs?.needsRefresh),
            blockers: status.blockers.map(String)
        });
    }
};

BotStatus.ROLE_CLASSES = BotRoles.ROLE_CLASSES;
BotStatus.decisionSummary = decisionSummary;

module.exports = BotStatus;
