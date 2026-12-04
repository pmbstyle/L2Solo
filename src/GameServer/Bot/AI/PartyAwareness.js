const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const NpcObjectIndex = require('../../World/NpcObjectIndex');
const ActorQueries = require('../../World/ActorSpatialQueries');
const { MAX_VERTICAL_GAP } = require('./BotTargetScorer');

const RECENT_INCOMING_THREAT_MS = 5000;
// Hot companions are dispatched serially, but several services inside one
// decision ask the same party-wide question. Share that projection briefly
// across the party instead of repeating one spatial query per member for
// every caller. Damage invalidates the projection before the urgent wakeup,
// so this does not add hit-response latency.
const THREAT_PROJECTION_MAX_AGE_MS = 150;
// NPC combat remains active until the target is 1500 units away.  Threat
// discovery must cover that full envelope: a ranged/social add at 1401-1499
// can still be hitting the puller and therefore must wake the camp.
const NPC_THREAT_RADIUS = 1500;
const PARTY_DEFENSE_RADIUS = 2500;
const threatProjections = new WeakMap();

// World loads bot controls as part of its own initialization. Resolving it at
// module scope here can therefore retain Node's empty circular-dependency
// export forever. Read the completed singleton when a decision is made.
function world() {
    return invoke('GameServer/World/World');
}

function isOnlineActor(actor) {
    return !!actor && actor.fetchIsOnline && actor.fetchIsOnline() && !actor.state?.fetchDead?.();
}

function isPartySession(session, leaderSession) {
    if (leaderSession?.botSiegeParty) return session?.botSiegeParty === leaderSession.botSiegeParty;
    if (leaderSession?.hotBackgroundPartyId) {
        return invoke('GameServer/Bot/AI/HotBackgroundParty').partyRoster(leaderSession).includes(session);
    }
    return session === leaderSession || (
        session &&
        session.followPlayerSession === leaderSession &&
        session.partyCompanion === true
    );
}

// The one reader of a near party's members. A background party reads its
// roster; any other party reads the world's party index group keyed by the
// leader session (PvpPartyMembershipKeys), in registration order. A leader that
// is not in its own group (a companion leading, or not registered yet) goes
// first. Default keeps online, living members; includeDead keeps all of them.
function partySessions(leaderSession, { includeDead = false } = {}) {
    if (!leaderSession) return [];
    const siegeParty = leaderSession.botSiegeParty;
    if (siegeParty) {
        const members = siegeParty.map(id => world().registeredActorById(id)?.session)
            .filter(session => session?.botSiegeParty === siegeParty);
        return includeDead ? members : members.filter(session => isOnlineActor(session.actor));
    }
    const group = leaderSession.clanCommandParty;
    if (group?.active) {
        const roster = invoke('GameServer/Bot/AI/ClanCommandParty').roster(group);
        return includeDead ? roster : roster.filter(s => isOnlineActor(s.actor));
    }
    if (leaderSession.hotBackgroundPartyId && !leaderSession.partyCompanion) {
        // lazy: cycle HotBackgroundParty loads PartyAwareness through its AI modules
        const roster = invoke('GameServer/Bot/AI/HotBackgroundParty').partyRoster(leaderSession);
        return includeDead ? roster : roster.filter(session => isOnlineActor(session.actor));
    }
    const members = world().pvpPartySessionsForKey(leaderSession);
    if (!members.includes(leaderSession)) members.unshift(leaderSession);
    return members.filter((session) => (
        session &&
        isPartySession(session, leaderSession) &&
        (includeDead || isOnlineActor(session.actor))
    ));
}

function combatSessions(leaderSession, options = {}) {
    return invoke('GameServer/Bot/AI/ClanCommandParty').combatSessions(leaderSession, options);
}

function combatActors(leaderSession) { return combatSessions(leaderSession).map(s => s.actor); }

function partyActors(leaderSession) {
    return partySessions(leaderSession).map((session) => session.actor);
}

function isCombatAlly(leaderSession, target, targetSession = target?.session) {
    if (!leaderSession || !target) return false;
    if (target.fetchKind) {
        if (!target.fetchOwnerId?.()) return false;
        target = invoke('GameServer/Bot/AI/BotPvpThreats').character(target);
        if (!target) return false;
        targetSession = target.session;
    }
    const owner = leaderSession.partyCompanion ? leaderSession.followPlayerSession : leaderSession;
    if (owner?.actor === target || leaderSession.actor === target) return true;
    const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
    if (Risk.sameClan(owner?.actor, target) || Risk.sameParty(leaderSession, targetSession)) return true;
    if (!targetSession) return false;
    const otherOwner = targetSession.partyCompanion ? targetSession.followPlayerSession : targetSession;
    const Commands = invoke('GameServer/Bot/AI/ClanCommandParty');
    return !!owner && Commands.commanderFor(owner) === Commands.commanderFor(otherOwner);
}

function withinPartyDefenseRange(leaderSession, actor, observer) {
    const center = observer?.actor || invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(leaderSession)?.actor;
    return !!center && !!actor && (actor === center || distance2d(actorLoc(actor), actorLoc(center)) <= PARTY_DEFENSE_RADIUS
        && (!observer || withinCombatHeight(center, actor)));
}

function defenseMembers(leaderSession, observer) {
    const roster = observer ? partySessions(observer.clanCommandParty?.active ? observer : leaderSession) : combatSessions(leaderSession);
    return roster.filter(member => withinPartyDefenseRange(leaderSession, member.actor, observer));
}

function isDistantQuestCourier(session, leaderSession) {
    return !!session?.clanAllianceQuest && !withinPartyDefenseRange(leaderSession, session.actor);
}

function partyActorIds(leaderSession) {
    return new Set(partyActors(leaderSession).map(actorId).filter((id) => id !== null));
}

function actorId(actor) {
    return actor && typeof actor.fetchId === 'function' ? actor.fetchId() : null;
}

function actorLoc(actor) {
    return {
        locX: actor.fetchLocX(),
        locY: actor.fetchLocY()
    };
}

function distance2d(a, b) {
    const dx = Number(a.locX || 0) - Number(b.locX || 0);
    const dy = Number(a.locY || 0) - Number(b.locY || 0);
    return Math.sqrt((dx * dx) + (dy * dy));
}

// Retained hate and target ids must obey the same height limit as hunting
// candidates. A dungeon mob below a field cannot pin its surface hunter in
// self-defense forever or keep the party's ground loot locked behind combat.
function withinCombatHeight(actor, target) {
    return Math.abs(Number(actor?.fetchLocZ?.() || 0) - Number(target?.fetchLocZ?.() || 0)) <= MAX_VERTICAL_GAP;
}

// The NPCs within radius of a member whose target is a member: the only ones a
// party threat can be (both threat kinds below require it), kept while the
// scans are walked instead of collecting every NPC around each member.
function npcsTargetingMembers(actors, radius, memberIds) {
    const seen = new Set();
    const npcs = [];
    const membersById = new Map(actors.map(actor => [Number(actorId(actor)), actor]));

    actors.forEach((actor) => {
        world().fetchNpcsInRadius(actor.fetchLocX(), actor.fetchLocY(), radius).forEach((npc) => {
            if (!memberIds.has(Number(npc.fetchDestId?.()))) return;
            if (!withinCombatHeight(membersById.get(Number(npc.fetchDestId())), npc)) return;
            const id = actorId(npc);
            if (seen.has(id)) return;
            seen.add(id);
            npcs.push(npc);
        });
    });

    return npcs;
}

function hostilePlayer(actor) {
    return actor.fetchKarma?.() > 0 || actor.fetchPvpFlag?.() > 0;
}

// The first registered session (the world's session order) whose online
// actor, not a member, targets a member, is attackable (karma or flag) and
// stands within radius of a member. One spatial query around the leader covers
// every member's circle; each candidate is then held to a member's radius.
function playerTargetingMembers(members, memberIds, radius, leaderSession) {
    const center = members[0];
    let reach = 0;
    for (const member of members) {
        const away = distance2d(actorLoc(member), actorLoc(center));
        if (Number.isFinite(away)) reach = Math.max(reach, away);
    }
    return ActorQueries.near(world(), center, reach + radius, (session) => {
        const actor = session?.actor;
        const id = actorId(actor);
        if (!isOnlineActor(actor) || memberIds.has(id) || isCombatAlly(leaderSession, actor, session)) return false;
        if (!memberIds.has(actor.fetchDestId && actor.fetchDestId()) || !hostilePlayer(actor)) return false;
        const actorPoint = actorLoc(actor);
        return members.some((member) => distance2d(actorPoint, actorLoc(member)) <= radius);
    })[0] || null;
}

function recentIncomingNpc(session, npcRadius = 2500) {
    const threatId = session?.incomingThreatId;
    const threatAt = Number(session?.incomingThreatAt || 0);
    if (!threatId || Date.now() - threatAt > RECENT_INCOMING_THREAT_MS || !session?.actor) return null;

    const npc = NpcObjectIndex.find(world(), threatId);
    if (!npc || !npc.fetchAttackable?.() || npc.isDead?.()) return null;
    if (!withinCombatHeight(session.actor, npc)) return null;
    if (distance2d(actorLoc(npc), actorLoc(session.actor)) > npcRadius) return null;

    return npc;
}

// A live attackable NPC: the one filter of every "who is on this actor" question.
function liveAttackableNpc(npc) {
    return npc.fetchAttackable?.() === true && npc.isDead?.() !== true && npc.state?.fetchDead?.() !== true;
}

// An NPC hitting the actor directly (its target is the actor).
function directlyAttacking(npc, actor) {
    return liveAttackableNpc(npc) && Number(npc.fetchDestId?.() || 0) === Number(actorId(actor))
        && withinCombatHeight(actor, npc);
}

// The NPCs hitting the actor directly within radius. `near` is a world scan
// around the actor at a radius at least this large, reused instead of a new one.
function npcsAttackingActor(actor, radius, near = null) {
    const id = Number(actorId(actor) || 0);
    if (!actor || !id) return [];
    const locX = actor.fetchLocX(), locY = actor.fetchLocY();
    const list = near ? near.filter(npc => Math.sqrt((npc.fetchLocX() - locX) ** 2 + (npc.fetchLocY() - locY) ** 2) <= radius)
        : (world().fetchNpcsInRadius?.(locX, locY, radius) || []);
    return list.filter(npc => directlyAttacking(npc, actor));
}

// `scan`, when given, receives the world scan it made (scan.near), so the
// caller can read the actor's attackers from it without another query.
function npcThreateningActor(session, npcRadius = 2500, scan = null) {
    const actor = session?.actor;
    if (!actor) return null;

    // A fresh hit is authoritative even when a lightweight NPC fixture or an
    // in-flight retarget has not exposed fetchDestId yet.
    const recent = recentIncomingNpc(session, npcRadius);
    if (recent) return recent;

    const id = Number(actorId(actor) || 0);
    if (!id) return null;
    const near = world().fetchNpcsInRadius?.(
        actor.fetchLocX(),
        actor.fetchLocY(),
        npcRadius
    ) || [];
    if (scan) scan.near = near;
    return near.find((npc) => liveAttackableNpc(npc) && withinCombatHeight(actor, npc) &&
        (Number(npc.fetchDestId?.() || 0) === id || Number(npc.getHating?.(actor) || 0) > 0)) || null;
}

// Healing adds hate even when a tank securely holds the mob. Recovery and
// resurrection need direct pressure, not mere membership in its hate list.
function underDirectNpcAttack(session, npcRadius = 2500) {
    if (!session?.actor) return false;
    if (recentIncomingNpc(session, npcRadius)) return true;
    const actor = session.actor;
    return (world().fetchNpcsInRadius?.(actor.fetchLocX(), actor.fetchLocY(), npcRadius) || [])
        .some(npc => directlyAttacking(npc, actor));
}

function recentIncomingNpcThreat(leaderSession, memberSessions, npcRadius, observer) {
    for (const memberSession of memberSessions) {
        const npc = recentIncomingNpc(memberSession, npcRadius);
        if (!npc || !withinPartyDefenseRange(leaderSession, npc, observer)) continue;
        if (isControlledRaidMinion(leaderSession, npc)) continue;

        return {
            type: BotRaidSafety.isProtectedRaidEntity(npc) && !BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc)
                ? 'raid'
                : 'npc',
            actor: npc,
            targetId: actorId(memberSession.actor),
            source: 'recent_incoming_hit'
        };
    }

    return null;
}

function npcThreatPriority(leaderSession, memberSessions, npc) {
    const targetId = Number(npc.fetchDestId?.() || 0);
    const targetSession = memberSessions.find((session) => Number(actorId(session.actor)) === targetId);
    if (!targetSession) return Number.MAX_SAFE_INTEGER;

    const pullerId = Number(leaderSession?.partyPullState?.pullerId || 0);
    if (targetId === pullerId) return 0;
    const role = BotRoles.inferRole(targetSession.actor);
    if (role === 'healer') return 1;
    if (role === 'buffer') return 2;
    if (targetSession === leaderSession) return 3;
    return 4;
}

function combatTargetPriority(leaderSession, memberSessions, npc) {
    const raidEntity = BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc);
    const impairments = EffectStore.impairments(npc);
    const controlled = impairments.disabled;
    const raidPriority = raidEntity
        ? (BotRaidSafety.isRaidBoss(npc) ? 0 : (controlled ? 200 : 100))
        : 50;
    return raidPriority + npcThreatPriority(leaderSession, memberSessions, npc);
}

function isControlledRaidMinion(leaderSession, npc) {
    if (BotRaidSafety.isRaidBoss(npc) || !BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc)) return false;
    const impairments = EffectStore.impairments(npc);
    return impairments.disabled;
}

function findThreatTargetingParty(leaderSession, options = {}) {
    leaderSession = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(leaderSession);
    const memberSessions = defenseMembers(leaderSession, options.observer);
    const members = memberSessions.map((session) => session.actor);
    if (members.length === 0) return null;

    const memberIds = new Set(members.map(actorId).filter((id) => id !== null));
    const npcRadius = options.npcRadius || NPC_THREAT_RADIUS;
    const playerRadius = options.playerRadius || 1800;

    const nearbyNpcs = npcsTargetingMembers(members, npcRadius, memberIds)
        .filter(npc => withinPartyDefenseRange(leaderSession, npc, options.observer));
    BotRaidSafety.syncPlayerPartyRaid(leaderSession);
    const raidThreat = nearbyNpcs
        .filter((npc) => (
            BotRaidSafety.isProtectedRaidEntity(npc) &&
            !BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc) &&
            npc.fetchAttackable?.() === true &&
            !npc.isDead?.()
        ))
        .sort((a, b) => actorId(a) - actorId(b))[0];
    if (raidThreat) {
        return {
            type: 'raid',
            actor: raidThreat,
            targetId: raidThreat.fetchDestId?.(),
            source: 'raid_entity_targeting_party'
        };
    }

    const recentThreat = recentIncomingNpcThreat(leaderSession, memberSessions, npcRadius, options.observer);
    if (recentThreat) return recentThreat;

    const npcThreat = nearbyNpcs
        .filter((npc) => (
            (!BotRaidSafety.isProtectedRaidEntity(npc) || BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc)) &&
            !isControlledRaidMinion(leaderSession, npc) &&
            npc.fetchAttackable &&
            npc.fetchAttackable() &&
            !npc.isDead()
        ))
        .sort((a, b) => (
            combatTargetPriority(leaderSession, memberSessions, a) - combatTargetPriority(leaderSession, memberSessions, b) ||
            actorId(a) - actorId(b)
        ))[0];
    if (npcThreat) {
        return {
            type: 'npc',
            actor: npcThreat,
            targetId: npcThreat.fetchDestId()
        };
    }

    const playerThreatSession = playerTargetingMembers(members, memberIds, playerRadius, leaderSession);

    if (playerThreatSession?.actor) {
        return {
            type: 'player',
            actor: playerThreatSession.actor,
            targetId: playerThreatSession.actor.fetchDestId()
        };
    }

    return null;
}

function projectionLeader(session) {
    const commander = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(session);
    if (commander !== session) return commander;
    if (session?.partyCompanion === true && session.followPlayerSession) {
        return session.followPlayerSession;
    }
    return session;
}

function recordProjectionSubsystem(name, durationMs, items = 0) {
    try {
        invoke('GameServer/Bot/AI/HotActorLodPolicy').recordSubsystem(name, durationMs, items);
    } catch (_) {
        // Party awareness is also used by lightweight tests and startup paths
        // that do not initialize the full hot-runtime telemetry graph.
    }
}

function awarenessOptionsKey(options = {}) {
    return `${Number(options.npcRadius || NPC_THREAT_RADIUS)}:${Number(options.playerRadius || 1800)}`;
}

function cachedThreatIsUsable(entry, now, maxAgeMs, currentWorld, optionsKey) {
    if (!entry || now - entry.createdAt > maxAgeMs) return false;
    if (entry.optionsKey !== optionsKey) return false;
    if (entry.npcRegistry !== currentWorld.npc) return false;
    if (entry.npcRadiusReader !== currentWorld.fetchNpcsInRadius) return false;
    if (entry.npcThreatRevision !== Number(currentWorld.npc?.threatRevision || 0)) return false;
    if (entry.userRevision !== Number(currentWorld.user?.revision || 0)) return false;
    const actor = entry.threat?.actor;
    if (!actor) return true;
    if (actor.isDead?.() === true || actor.state?.fetchDead?.() === true) return false;
    if (entry.threat.source !== 'recent_incoming_hit') {
        const projectedTargetId = Number(entry.threat.targetId || 0);
        const currentTargetId = Number(actor.fetchDestId?.() || 0);
        if (projectedTargetId !== currentTargetId) return false;
    }
    return true;
}

function findThreatTargetingPartyProjected(leaderSession, options = {}) {
    const leader = projectionLeader(leaderSession);
    if (!leader || typeof leader !== 'object') return null;

    const maxAgeMs = Math.max(0, Number(options.maxAgeMs ?? THREAT_PROJECTION_MAX_AGE_MS) || 0);
    const now = Date.now();
    const currentWorld = world();
    const optionsKey = awarenessOptionsKey(options);
    const cached = threatProjections.get(leader);
    if (maxAgeMs > 0 && cachedThreatIsUsable(cached, now, maxAgeMs, currentWorld, optionsKey)) {
        recordProjectionSubsystem('partyThreatCacheHit', 0, 1);
        return cached.threat;
    }

    const awarenessOptions = { ...options };
    delete awarenessOptions.maxAgeMs;
    const startedAt = Date.now();
    const threat = findThreatTargetingParty(leader, awarenessOptions);
    threatProjections.set(leader, {
        createdAt: now,
        threat,
        optionsKey,
        npcRegistry: currentWorld.npc,
        npcRadiusReader: currentWorld.fetchNpcsInRadius,
        npcThreatRevision: Number(currentWorld.npc?.threatRevision || 0),
        userRevision: Number(currentWorld.user?.revision || 0)
    });
    recordProjectionSubsystem('partyThreatScan', Date.now() - startedAt, 1);
    return threat;
}

function invalidateThreatProjection(session) {
    const leader = projectionLeader(session);
    if (!leader || typeof leader !== 'object') return false;
    return threatProjections.delete(leader);
}

function leaderCombatTargetId(leaderSession, options = {}) {
    leaderSession = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(leaderSession);
    const leader = leaderSession?.actor;
    if (!isOnlineActor(leader)) return null;

    const targetId = leader.fetchDestId?.();
    if (!targetId) return null;
    if (partyActorIds(leaderSession).has(targetId)) return null;

    const npc = NpcObjectIndex.find(world(), targetId);
    if (npc) {
        const protectedRaidTarget = BotRaidSafety.isProtectedRaidEntity(npc);
        const allowedRaidTarget = options.allowPlayerRaid === true &&
            BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc);
        return (!protectedRaidTarget || allowedRaidTarget) && npc.fetchAttackable?.() && !npc.isDead?.()
            && withinCombatHeight(leader, npc)
            ? targetId
            : null;
    }

    const targetSession = ActorQueries.byId(world(), targetId);
    const target = targetSession?.actor;
    if (target) {
        if (!isOnlineActor(target)) return null;
        if (isCombatAlly(leaderSession, target, targetSession)) return null;
        return target.fetchKarma?.() > 0 || target.fetchPvpFlag?.() > 0 ? targetId : null;
    }

    return null;
}

module.exports = {
    isCombatAlly,
    combatSessions, combatActors,
    withinCombatHeight,
    withinPartyDefenseRange, defenseMembers,
    underDirectNpcAttack,
    npcsAttackingActor,
    isDistantQuestCourier,
    findThreatTargetingParty,
    findThreatTargetingPartyProjected,
    invalidateThreatProjection,
    isPartySession,
    leaderCombatTargetId,
    npcThreateningActor,
    partyActors,
    partySessions,
    recentIncomingNpc,
    THREAT_PROJECTION_MAX_AGE_MS
};
