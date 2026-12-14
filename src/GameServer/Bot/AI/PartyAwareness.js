const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyAwarePlayerScanReach', 'botPartyAwarePlayerInMemberRadius',
    'botPartyAwarePickRaidThreat', 'botPartyAwarePickNpcThreat',
    'botPartyAwareLeaderNpcTargetValid', 'botPartyAwareLeaderPlayerTargetValid'
])();

const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const NpcObjectIndex = require('../../World/NpcObjectIndex');
const ActorQueries = require('../../World/ActorSpatialQueries');

const THREAT_PROJECTION_MAX_AGE_MS = 150;
const NPC_THREAT_RADIUS = 1500;
const threatProjections = new WeakMap();

const world = () => invoke('GameServer/World/World');
const actorId = (actor) => (actor && typeof actor.fetchId === 'function' ? actor.fetchId() : null);
const loc2 = (actor) => ({ locX: Number(actor.fetchLocX() || 0), locY: Number(actor.fetchLocY() || 0) });
const num = (v) => (typeof v === 'number' ? v : Number(v));
const xOf = (a) => num(a?.fetchLocX?.());
const yOf = (a) => num(a?.fetchLocY?.());
const zOf = (a) => num(a?.fetchLocZ?.());

const isOnlineActor = (actor) => !!actor && actor.fetchIsOnline && actor.fetchIsOnline() && !actor.state?.fetchDead?.();

function isPartySession(session, leaderSession) {
    if (leaderSession?.botSiegeParty) return session?.botSiegeParty === leaderSession.botSiegeParty;
    if (leaderSession?.hotBackgroundPartyId) return invoke('GameServer/Bot/AI/HotBackgroundParty').partyRoster(leaderSession).includes(session);
    return session === leaderSession || (session && session.followPlayerSession === leaderSession && session.partyCompanion === true);
}

function partySessions(leaderSession, { includeDead = false } = {}) {
    if (!leaderSession) return [];
    const siegeParty = leaderSession.botSiegeParty;
    if (siegeParty) {
        const members = siegeParty.map((id) => world().registeredActorById(id)?.session).filter((s) => s?.botSiegeParty === siegeParty);
        return includeDead ? members : members.filter((s) => isOnlineActor(s.actor));
    }
    const group = leaderSession.clanCommandParty;
    if (group?.active) {
        const roster = invoke('GameServer/Bot/AI/ClanCommandParty').roster(group);
        return includeDead ? roster : roster.filter((s) => isOnlineActor(s.actor));
    }
    if (leaderSession.hotBackgroundPartyId && !leaderSession.partyCompanion) {
        const roster = invoke('GameServer/Bot/AI/HotBackgroundParty').partyRoster(leaderSession);
        return includeDead ? roster : roster.filter((s) => isOnlineActor(s.actor));
    }
    const members = world().pvpPartySessionsForKey(leaderSession);
    if (!members.includes(leaderSession)) members.unshift(leaderSession);
    return members.filter((s) => s && isPartySession(s, leaderSession) && (includeDead || isOnlineActor(s.actor)));
}

const combatSessions = (leaderSession, options = {}) => invoke('GameServer/Bot/AI/ClanCommandParty').combatSessions(leaderSession, options);
const combatActors = (leaderSession) => combatSessions(leaderSession).map((s) => s.actor);
const partyActors = (leaderSession) => partySessions(leaderSession).map((s) => s.actor);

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

const withinCombatHeight = (actor, target) => Math.abs(Number(actor?.fetchLocZ?.() || 0) - Number(target?.fetchLocZ?.() || 0)) <= 1200;

function withinPartyDefenseRange(leaderSession, actor, observer) {
    const center = observer?.actor || invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(leaderSession)?.actor;
    if (!center || !actor) return false;
    if (actor === center) return true;
    const dx = Number(actor.fetchLocX?.() || 0) - Number(center.fetchLocX?.() || 0);
    const dy = Number(actor.fetchLocY?.() || 0) - Number(center.fetchLocY?.() || 0);
    return Math.hypot(dx, dy) <= 2500 && (!observer || withinCombatHeight(center, actor));
}

function defenseMembers(leaderSession, observer) {
    const roster = observer ? partySessions(observer.clanCommandParty?.active ? observer : leaderSession) : combatSessions(leaderSession);
    return roster.filter((member) => withinPartyDefenseRange(leaderSession, member.actor, observer));
}

const isDistantQuestCourier = (session, leaderSession) => !!session?.clanAllianceQuest && !withinPartyDefenseRange(leaderSession, session.actor);
const partyActorIds = (leaderSession) => new Set(partyActors(leaderSession).map(actorId).filter((id) => id !== null));

function npcsTargetingMembers(actors, radius, memberIds) {
    const seen = new Set(), npcs = [], membersById = new Map(actors.map((a) => [Number(actorId(a)), a]));
    actors.forEach((actor) => {
        world().fetchNpcsInRadius(actor.fetchLocX(), actor.fetchLocY(), radius).forEach((npc) => {
            if (!memberIds.has(Number(npc.fetchDestId?.())) || !withinCombatHeight(membersById.get(Number(npc.fetchDestId())), npc)) return;
            const id = actorId(npc);
            if (!seen.has(id)) { seen.add(id); npcs.push(npc); }
        });
    });
    return npcs;
}

const hostilePlayer = (actor) => actor.fetchKarma?.() > 0 || actor.fetchPvpFlag?.() > 0;

function playerTargetingMembers(members, memberIds, radius, leaderSession) {
    const center = members[0], memberPts = members.map(loc2);
    const reach = addon.botPartyAwarePlayerScanReach(xOf(center), yOf(center), memberPts);
    return ActorQueries.near(world(), center, reach + radius, (session) => {
        const actor = session?.actor;
        if (!isOnlineActor(actor) || memberIds.has(actorId(actor)) || isCombatAlly(leaderSession, actor, session)) return false;
        if (!memberIds.has(actor.fetchDestId && actor.fetchDestId()) || !hostilePlayer(actor)) return false;
        return addon.botPartyAwarePlayerInMemberRadius(xOf(actor), yOf(actor), radius, memberPts);
    })[0] || null;
}

const liveAttackableNpc = (npc) => npc.fetchAttackable?.() === true && npc.isDead?.() !== true && npc.state?.fetchDead?.() !== true;
const directlyAttacking = (npc, actor, id = Number(actorId(actor) || 0)) =>
    liveAttackableNpc(npc) && Number(npc.fetchDestId?.() || 0) === id && withinCombatHeight(actor, npc);

function recentIncomingNpc(session, npcRadius = 2500) {
    const threatId = session?.incomingThreatId, threatAt = Number(session?.incomingThreatAt || 0);
    if (!threatId || Date.now() - threatAt > 5000 || !session?.actor) return null;
    const npc = NpcObjectIndex.find(world(), threatId);
    if (!npc || !npc.fetchAttackable?.() || npc.isDead?.() || !withinCombatHeight(session.actor, npc)) return null;
    const dx = Number(npc.fetchLocX?.() || 0) - Number(session.actor.fetchLocX?.() || 0);
    const dy = Number(npc.fetchLocY?.() || 0) - Number(session.actor.fetchLocY?.() || 0);
    return Math.hypot(dx, dy) <= npcRadius ? npc : null;
}

function npcsAttackingActor(actor, radius, near = null) {
    const id = Number(actorId(actor) || 0);
    if (!actor || !id) return [];
    const locX = actor.fetchLocX(), locY = actor.fetchLocY();
    const list = near ? near.filter((npc) => Math.hypot(xOf(npc) - locX, yOf(npc) - locY) <= radius)
        : (world().fetchNpcsInRadius?.(locX, locY, radius) || []);
    return list.filter((npc) => directlyAttacking(npc, actor, id));
}

function npcThreateningActor(session, npcRadius = 2500, scan = null) {
    const actor = session?.actor;
    if (!actor) return null;
    const recent = recentIncomingNpc(session, npcRadius);
    if (recent) return recent;
    const id = Number(actorId(actor) || 0);
    if (!id) return null;
    const near = world().fetchNpcsInRadius?.(actor.fetchLocX(), actor.fetchLocY(), npcRadius) || [];
    if (scan) scan.near = near;
    return near.find((npc) => liveAttackableNpc(npc) && withinCombatHeight(actor, npc)
        && (Number(npc.fetchDestId?.() || 0) === id || Number(npc.getHating?.(actor) || 0) > 0)) || null;
}

function underDirectNpcAttack(session, npcRadius = 2500) {
    if (!session?.actor) return false;
    if (recentIncomingNpc(session, npcRadius)) return true;
    const actor = session.actor, id = Number(actorId(actor) || 0);
    return (world().fetchNpcsInRadius?.(actor.fetchLocX(), actor.fetchLocY(), npcRadius) || [])
        .some((npc) => directlyAttacking(npc, actor, id));
}

const isControlledRaidMinion = (leaderSession, npc) => !BotRaidSafety.isRaidBoss(npc)
    && BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc) && EffectStore.impairments(npc).disabled;

function recentIncomingNpcThreat(leaderSession, memberSessions, npcRadius, observer) {
    for (const memberSession of memberSessions) {
        const npc = recentIncomingNpc(memberSession, npcRadius);
        if (!npc || !withinPartyDefenseRange(leaderSession, npc, observer) || isControlledRaidMinion(leaderSession, npc)) continue;
        return {
            type: BotRaidSafety.isProtectedRaidEntity(npc) && !BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc) ? 'raid' : 'npc',
            actor: npc, targetId: actorId(memberSession.actor), source: 'recent_incoming_hit'
        };
    }
    return null;
}

function findThreatTargetingParty(leaderSession, options = {}) {
    leaderSession = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(leaderSession);
    const memberSessions = defenseMembers(leaderSession, options.observer);
    const members = memberSessions.map((s) => s.actor);
    if (members.length === 0) return null;

    const memberIds = new Set(members.map(actorId).filter((id) => id !== null));
    const npcRadius = options.npcRadius || NPC_THREAT_RADIUS, playerRadius = options.playerRadius || 1800;
    const nearbyNpcs = npcsTargetingMembers(members, npcRadius, memberIds)
        .filter((npc) => withinPartyDefenseRange(leaderSession, npc, options.observer));
    let packedNpcs;
    if (nearbyNpcs.length) {
        BotRaidSafety.syncPlayerPartyRaid(leaderSession);
        packedNpcs = nearbyNpcs.map((npc) => {
            const protectedRaid = Boolean(BotRaidSafety.isProtectedRaidEntity(npc));
            const engagedRaid = Boolean(BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc));
            const isRaidBoss = Boolean(BotRaidSafety.isRaidBoss(npc));
            return {
                id: Number(actorId(npc) || 0), destId: Number(npc.fetchDestId?.() || 0), protectedRaid, engagedRaid, isRaidBoss,
                disabled: engagedRaid && !isRaidBoss ? Boolean(EffectStore.impairments(npc).disabled) : false,
                attackable: npc.fetchAttackable?.() === true, dead: Boolean(npc.isDead?.())
            };
        });
        const raidIdx = addon.botPartyAwarePickRaidThreat(packedNpcs);
        if (raidIdx != null) {
            const raidThreat = nearbyNpcs[raidIdx];
            return { type: 'raid', actor: raidThreat, targetId: raidThreat.fetchDestId?.(), source: 'raid_entity_targeting_party' };
        }
    }
    const recentThreat = recentIncomingNpcThreat(leaderSession, memberSessions, npcRadius, options.observer);
    if (recentThreat) return recentThreat;
    if (nearbyNpcs.length) {
        const npcIdx = addon.botPartyAwarePickNpcThreat(Number(leaderSession?.partyPullState?.pullerId || 0),
            memberSessions.map((s) => ({ actorId: Number(actorId(s.actor) || 0), role: String(BotRoles.inferRole(s.actor) || ''), isLeader: s === leaderSession })),
            packedNpcs);
        if (npcIdx != null) return { type: 'npc', actor: nearbyNpcs[npcIdx], targetId: nearbyNpcs[npcIdx].fetchDestId() };
    }

    const playerThreatSession = playerTargetingMembers(members, memberIds, playerRadius, leaderSession);
    return playerThreatSession?.actor
        ? { type: 'player', actor: playerThreatSession.actor, targetId: playerThreatSession.actor.fetchDestId() } : null;
}

function projectionLeader(session) {
    const commander = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(session);
    if (commander !== session) return commander;
    return session?.partyCompanion === true && session.followPlayerSession ? session.followPlayerSession : session;
}

function recordProjectionSubsystem(name, durationMs, items = 0) {
    try { invoke('GameServer/Bot/AI/HotActorLodPolicy').recordSubsystem(name, durationMs, items); } catch { /* optional telemetry */ }
}

function cachedThreatUsable(entry, now, maxAgeMs, currentWorld, optionsKey) {
    if (!entry || now - entry.createdAt > maxAgeMs || entry.optionsKey !== optionsKey) return false;
    if (entry.npcRegistry !== currentWorld.npc || entry.npcRadiusReader !== currentWorld.fetchNpcsInRadius) return false;
    if (entry.npcThreatRevision !== Number(currentWorld.npc?.threatRevision || 0)
        || entry.userRevision !== Number(currentWorld.user?.revision || 0)) return false;
    const actor = entry.threat?.actor;
    if (!actor) return true;
    if (actor.isDead?.() === true || actor.state?.fetchDead?.() === true) return false;
    return entry.threat.source === 'recent_incoming_hit'
        || Number(entry.threat.targetId || 0) === Number(actor.fetchDestId?.() || 0);
}

function findThreatTargetingPartyProjected(leaderSession, options = {}) {
    const leader = projectionLeader(leaderSession);
    if (!leader || typeof leader !== 'object') return null;

    const maxAgeMs = Math.max(0, Number(options.maxAgeMs ?? THREAT_PROJECTION_MAX_AGE_MS) || 0);
    const now = Date.now(), currentWorld = world();
    const optionsKey = `${Number(options.npcRadius || NPC_THREAT_RADIUS)}:${Number(options.playerRadius || 1800)}`;
    const cached = threatProjections.get(leader);
    if (maxAgeMs > 0 && cachedThreatUsable(cached, now, maxAgeMs, currentWorld, optionsKey)) {
        recordProjectionSubsystem('partyThreatCacheHit', 0, 1);
        return cached.threat;
    }

    const awarenessOptions = { ...options };
    delete awarenessOptions.maxAgeMs;
    const startedAt = Date.now();
    const threat = findThreatTargetingParty(leader, awarenessOptions);
    threatProjections.set(leader, {
        createdAt: now, threat, optionsKey, npcRegistry: currentWorld.npc, npcRadiusReader: currentWorld.fetchNpcsInRadius,
        npcThreatRevision: Number(currentWorld.npc?.threatRevision || 0), userRevision: Number(currentWorld.user?.revision || 0)
    });
    recordProjectionSubsystem('partyThreatScan', Date.now() - startedAt, 1);
    return threat;
}

function invalidateThreatProjection(session) {
    const leader = projectionLeader(session);
    return Boolean(leader && typeof leader === 'object') && threatProjections.delete(leader);
}

function leaderCombatTargetId(leaderSession, options = {}) {
    leaderSession = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(leaderSession);
    const leader = leaderSession?.actor;
    if (!isOnlineActor(leader)) return null;
    const targetId = leader.fetchDestId?.();
    if (!targetId || partyActorIds(leaderSession).has(targetId)) return null;

    const npc = NpcObjectIndex.find(world(), targetId);
    if (npc) {
        return addon.botPartyAwareLeaderNpcTargetValid(Boolean(BotRaidSafety.isProtectedRaidEntity(npc)),
            options.allowPlayerRaid === true ? Boolean(BotRaidSafety.isEngagedPlayerPartyRaidTarget(leaderSession, npc)) : false,
            options.allowPlayerRaid === true, Boolean(npc.fetchAttackable?.()), Boolean(npc.isDead?.()),
            zOf(leader), zOf(npc)) ? targetId : null;
    }
    const targetSession = ActorQueries.byId(world(), targetId), target = targetSession?.actor;
    if (!target) return null;
    const online = isOnlineActor(target);
    return addon.botPartyAwareLeaderPlayerTargetValid(Boolean(online),
        online ? Boolean(isCombatAlly(leaderSession, target, targetSession)) : false,
        Number(target.fetchKarma?.() || 0), Number(target.fetchPvpFlag?.() || 0)) ? targetId : null;
}

module.exports = {
    isCombatAlly, combatSessions, combatActors, withinCombatHeight, withinPartyDefenseRange, defenseMembers,
    underDirectNpcAttack, npcsAttackingActor, isDistantQuestCourier, findThreatTargetingParty,
    findThreatTargetingPartyProjected, invalidateThreatProjection, isPartySession, leaderCombatTargetId,
    npcThreateningActor, partyActors, partySessions, recentIncomingNpc, THREAT_PROJECTION_MAX_AGE_MS
};
