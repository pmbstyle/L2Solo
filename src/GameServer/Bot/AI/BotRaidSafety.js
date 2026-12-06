const RAID_MINION_TEMPLATE_IDS = new Set(
    [...require('../../../../data/Npcs/Minions/c4_raid_bosses.json'),
        ...require('../../RaidBoss/GrandBossRules').data.minions]
        .map((entry) => Number(entry.minionId))
        .filter((id) => Number.isInteger(id) && id > 0)
);
const posture = invoke('GameServer/Actor/Generics/Posture');
const RaidEntityIndex = invoke('GameServer/World/RaidEntityIndex');

const DEFAULT_RETREAT_DISTANCE = 1100;
const RAID_DISENGAGE_GRACE_MS = 15000;
const RAID_REJOIN_WINDOW_MS = 30000;
const RAID_TANK_OPENING_GRACE_MS = 6000;
const RAID_OPENER_MIN_HP_RATIO = 0.55;
const RAID_PULL_RADIUS = 900;
const RAID_RETREAT_SAFE_DISTANCE = 1800;

function world() {
    return invoke('GameServer/World/World');
}

function objectId(actor) {
    const id = Number(actor?.fetchId?.() || 0);
    return Number.isInteger(id) && id > 0 ? id : null;
}

function templateId(target) {
    const value = target?.fetchSelfId?.()
        ?? target?.fetchTemplateId?.()
        ?? target?.selfId
        ?? target?.model?.selfId;
    const id = Number(value);
    return Number.isInteger(id) && id > 0 ? id : null;
}

function isRaidBoss(target) {
    return target?.fetchIsRaidBoss?.() === true
        || target?.model?.raidBoss === true
        || target?.template?.raidBoss === true
        || String(target?.fetchKind?.() || '').toLowerCase() === 'boss'
        || String(target?.template?.kind || '').toLowerCase() === 'boss'
        || String(target?.model?.template?.kind || '').toLowerCase() === 'boss';
}

function isRaidMinion(target) {
    return Number(target?.minionBossObjectId || 0) > 0
        || Number(target?.minionBossTemplateId || 0) > 0
        || RAID_MINION_TEMPLATE_IDS.has(templateId(target));
}

function isProtectedRaidEntity(target) {
    return isRaidBoss(target) || isRaidMinion(target);
}

function botClanRaidObjective(session) {
    if (!session?.hotBackgroundPartyId || session.partyCompanion === true) return null;
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState')
        .find(session.hotBackgroundPartyId);
    const objective = party?.stats?.objective;
    return party?.status === 'hot' && party?.stats?.raidEncounter?.status !== 'failed'
        && objective?.sourceKind === 'raid'
        && Number(objective.raidBossTemplateId || objective.npcId) > 0
        ? objective : null;
}

function canEngageBotClanRaid(session, target) {
    const objective = botClanRaidObjective(session);
    if (!objective || !isProtectedRaidEntity(target)) return false;
    const boss = raidBossFor(target);
    return Number(templateId(boss)) === Number(objective.raidBossTemplateId || objective.npcId);
}

function raidBossFor(target) {
    if (!target) return null;
    if (isRaidBoss(target)) return target;
    return RaidEntityIndex.bossFor(world(), target);
}

function raidBossByObjectId(id) {
    return RaidEntityIndex.bossByObjectId(world(), id);
}

function raidEntityByObjectId(id) {
    return RaidEntityIndex.raidEntityByObjectId(world(), id);
}

function belongsToRaid(target, raid) {
    if (!target || !raid || !isProtectedRaidEntity(target)) return false;
    const boss = raidBossFor(target);
    return !!boss && (
        objectId(boss) === Number(raid.bossId || 0)
    );
}

function isOnlineCompanion(session, leaderSession) {
    return !!session?.actor && session.partyCompanion === true &&
        session.followPlayerSession === leaderSession &&
        session.actor.fetchIsOnline?.() === true &&
        !session.actor.isDead?.() && !session.actor.state?.fetchDead?.();
}

function playerPartySessions(leaderSession) {
    if (!leaderSession || leaderSession.partyCompanion === true || String(leaderSession.accountId || '').startsWith('bot_')) {
        return [];
    }
    return invoke('GameServer/Bot/AI/PartyAwareness').partySessions(leaderSession, { includeDead: true }).filter((session) => (
        session === leaderSession || isOnlineCompanion(session, leaderSession)
    ));
}

function hasHeavyArmor(actor) {
    return (actor?.backpack?.fetchEquippedArmors?.() || [])
        .some((item) => item?.fetchKind?.() === 'Armor.Chain');
}

function isRaidOpenerReady(actor) {
    const hp = Number(actor?.fetchHp?.() || 0);
    const maxHp = Math.max(1, Number(actor?.fetchMaxHp?.() || hp || 1));
    return hp / maxHp >= RAID_OPENER_MIN_HP_RATIO;
}

function raidOpenerScore(session) {
    const actor = session.actor;
    const role = invoke('GameServer/Bot/AI/BotRoles').inferRole(actor);
    const hp = Number(actor.fetchHp?.() || 0);
    const maxHp = Math.max(1, Number(actor.fetchMaxHp?.() || hp || 1));
    return [
        role === 'tank' ? 1 : 0,
        hasHeavyArmor(actor) ? 1 : 0,
        isRaidOpenerReady(actor) ? 1 : 0,
        Number(actor.fetchPDef?.() || 0),
        hp / maxHp,
        -Number(actor.fetchId?.() || 0)
    ];
}

function compareScores(a, b) {
    const aScore = raidOpenerScore(a);
    const bScore = raidOpenerScore(b);
    for (let index = 0; index < aScore.length; index++) {
        if (aScore[index] !== bScore[index]) return bScore[index] - aScore[index];
    }
    return 0;
}

function selectRaidOpener(leaderSession, boss = null) {
    const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    return playerPartySessions(leaderSession)
        .filter(session => session !== leaderSession && !Awareness.isDistantQuestCourier(session, leaderSession))
        .filter(session => !boss || !invoke('GameServer/RaidBoss/RaidCurse').isAboveRaidThreshold(session.actor, boss))
        .sort(compareScores)[0] || null;
}

function leaderDesignatedRaidTarget(leaderSession) {
    const leader = leaderSession?.actor;
    if (!leader || leader.fetchIsOnline?.() !== true || leader.isDead?.() || leader.state?.fetchDead?.()) return null;
    return liveRaidTarget(leader.fetchDestId?.());
}

function liveRaidTarget(targetId) {
    if (!targetId) return null;
    const target = raidEntityByObjectId(targetId);
    if (!target || target.fetchAttackable?.() !== true || target.isDead?.()) return null;

    const boss = raidBossFor(target);
    return boss && boss.fetchAttackable?.() === true && !boss.isDead?.()
        ? { target, boss }
        : null;
}

function leaderDesignatedRaidBoss(leaderSession) {
    return leaderDesignatedRaidTarget(leaderSession)?.boss || null;
}

function raidEntities(raid) {
    return RaidEntityIndex.entitiesForRaid(world(), raid);
}

function currentCombatTargetId(actor) {
    const actionTargetId = actor?.automation?.fetchDestId?.();
    if (actionTargetId !== undefined && actionTargetId !== null) return Number(actionTargetId);
    if (actor?.state?.fetchCombats?.() !== true) return null;
    const selectedTargetId = actor?.fetchDestId?.();
    return selectedTargetId === undefined || selectedTargetId === null
        ? null
        : Number(selectedTargetId);
}

function recordPlayerRaidHit(session, target, now = Date.now()) {
    if (!session?.actor || session.partyCompanion || String(session.accountId || '').startsWith('bot_')) return;
    if (!isProtectedRaidEntity(target)) return;
    const boss = raidBossFor(target);
    if (boss) session.playerRaidHit = { bossId: objectId(boss), targetId: objectId(target), at: now };
}

function recentPlayerRaidHit(leaderSession, now) {
    const hit = leaderSession.playerRaidHit;
    if (!hit || now - hit.at > RAID_DISENGAGE_GRACE_MS) return null;
    const target = liveRaidTarget(hit.targetId);
    const raidTarget = target && objectId(target.boss) === hit.bossId ? target : liveRaidTarget(hit.bossId);
    return raidTarget && { ...raidTarget, at: hit.at, hitBoss: hit.targetId === hit.bossId };
}

function partyRaidActivity(leaderSession, raid) {
    const sessions = invoke('GameServer/Bot/AI/ClanCommandParty').combatSessions(leaderSession, { includeDead: true })
        .filter(session => session.actor.fetchIsOnline?.() === true
        && !session.actor.isDead?.() && !session.actor.state?.fetchDead?.());
    const memberIds = new Set(sessions.map((session) => objectId(session.actor)).filter(Boolean));
    if (memberIds.size === 0) return { active: false, bossVictimId: null };

    const entities = raidEntities(raid).filter(npc => !npc.isDead?.() && !npc.state?.fetchDead?.());
    const boss = entities.find(npc => objectId(npc) === Number(raid.bossId));
    const victimId = Number(boss?.fetchDestId?.());
    const bossVictimId = memberIds.has(victimId) ? victimId : null;
    if (bossVictimId || entities.some(npc => memberIds.has(Number(npc.fetchDestId?.())))) {
        return { active: true, bossVictimId };
    }
    const entityIds = new Set(entities.map(objectId).filter(Boolean));
    const active = sessions.some((session) => (session === leaderSession || session.actor.state?.fetchHits?.()
        || session.actor.state?.fetchCasts?.() || session.actor.state?.fetchCombats?.())
        && entityIds.has(currentCombatTargetId(session.actor)));
    return { active, bossVictimId };
}

function raidHasPartyCombat(leaderSession, raid) {
    return partyRaidActivity(leaderSession, raid).active;
}

function clearPlayerPartyRaid(leaderSession) {
    leaderSession.partyRaidEngagement = undefined;
    leaderSession.partyRaidDisengaged = undefined;
    for (const group of leaderSession.commandParties?.values() || []) delete group.raidReadyFor;
}

function startPlayerPartyRaid(leaderSession, boss, target, now) {
    clearPlayerPartyRaid(leaderSession);
    const opener = selectRaidOpener(leaderSession, boss);
    const mainTank = invoke('GameServer/Bot/AI/BotRoles').inferRole(leaderSession.actor) === 'tank'
        ? leaderSession : opener;
    leaderSession.backgroundRaidTactics = undefined;
    leaderSession.backgroundRaidActionClaims = undefined;
    leaderSession.raidOpenedBossId = undefined;
    const raid = {
        bossId: objectId(boss),
        bossTemplateId: templateId(boss),
        targetId: objectId(target || boss),
        targetTemplateId: templateId(target || boss),
        openerId: objectId(opener?.actor),
        mainTankId: objectId(mainTank?.actor),
        pullOrigin: { locX: leaderSession.actor.fetchLocX(), locY: leaderSession.actor.fetchLocY(),
            locZ: leaderSession.actor.fetchLocZ() },
        phase: 'opening',
        selectedAt: now,
        lastActiveAt: now
    };
    leaderSession.partyRaidEngagement = raid;
    return raid;
}

function canStartPlayerRaidPull(leaderSession, boss) {
    if (leaderSession.partyCompanionSettings?.pullMode === 'off') return false;
    if (leaderSession.partyRaidPullBlockedBossId === objectId(boss)) return false;
    if (leaderSession.partyPullState?.targetId && leaderSession.partyPullState?.type !== 'raid') return false;
    const origin = leaderSession.actor;
    if (Math.hypot(origin.fetchLocX() - boss.fetchLocX(), origin.fetchLocY() - boss.fetchLocY()) > RAID_PULL_RADIUS
        || Math.abs(origin.fetchLocZ() - boss.fetchLocZ()) > 400) return false;
    return invoke('GameServer/Bot/AI/BotHuntingVisibility').canSee(origin, boss);
}

function cancelPlayerRaidOpening(leaderSession, raid) {
    const ids = new Set(raidEntities(raid).map(objectId));
    for (const member of playerPartySessions(leaderSession)) {
        if (member === leaderSession || !ids.has(Number(member.currentTargetId || currentCombatTargetId(member.actor)))) continue;
        invoke('GameServer/Bot/AI/BotPvpTactics').stop(member, member.actor);
        invoke('GameServer/Bot/AI/BotPvpTactics').followSummon(member, member.actor);
        member.currentTargetId = undefined;
        member.actor.unselect?.();
    }
    clearPlayerPartyRaid(leaderSession);
    if (leaderSession.partyPullState?.type === 'raid') leaderSession.partyPullState = {};
}

function endPlayerPartyRaid(leaderSession) {
    if (!leaderSession) return false;
    const activeRaid = leaderSession.partyRaidEngagement || leaderSession.partyPullState?.type === 'raid';
    delete leaderSession.playerRaidHit;
    if (!activeRaid) {
        clearPlayerPartyRaid(leaderSession);
        return false;
    }
    clearPlayerPartyRaid(leaderSession);
    const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
    const AI = invoke('GameServer/Bot/BotAI');
    // Include fallen companions: a town teleport revives them, and their old
    // retreat/support orders must not survive that native recovery.
    const companions = invoke('GameServer/Bot/AI/PartyCompanionService').membersForLeader(leaderSession);
    Tactics.stop(leaderSession, leaderSession.actor);
    leaderSession.currentTargetId = undefined;
    leaderSession.actor.unselect?.();
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    for (const member of companions) {
        // The raid ends on the leader's teleport; a companion on a hidden
        // supply errand stays with its errand (TeleportTo skips it too).
        if (SupplyErrand.ownsCompanion(member)) continue;
        AI.cancelScheduledTick(member);
        Tactics.stop(member, member.actor);
        Tactics.followSummon(member, member.actor);
        for (const key of ['currentTargetId', 'incomingThreatId', 'incomingThreatAt', 'fleeStart',
            'fleeDestination', 'raidSafetyResumePlan', 'playerRaidRetreatAt', 'pendingSupportApproach',
            'pendingPartyChatResult', 'lastFollowMoveTarget', 'playerRaidResurrectionRecovery']) delete member[key];
        member.actor.unselect?.();
        member.plan = 'following';
    }
    for (const key of ['partyRaidPullBlockedBossId', 'partyRevivalAttempt',
        'backgroundRaidTactics', 'backgroundRaidActionClaims', 'raidOpenedBossId', 'playerRaidChatter',
        'playerRaidChatterCheckAt', 'pvpHealClaims', 'pvpControlClaims']) delete leaderSession[key];
    if (leaderSession.partyPullState?.type === 'raid') leaderSession.partyPullState = {};
    return true;
}

function syncRaidTank(leaderSession, raid, boss) {
    const Roles = invoke('GameServer/Bot/AI/BotRoles');
    const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    const living = playerPartySessions(leaderSession).filter(member => member.actor.fetchIsOnline?.() === true
        && !member.actor.isDead?.() && !member.actor.state?.fetchDead?.()
        && !Awareness.isDistantQuestCourier(member, leaderSession));
    const tank = living.find(member => objectId(member.actor) === Number(raid.mainTankId));
    if (tank && Roles.inferRole(tank.actor) === 'tank') return;

    const victimId = Number(boss.fetchDestId?.());
    const replacement = living.find(member => member !== leaderSession && objectId(member.actor) === victimId
        && Roles.inferRole(member.actor) === 'tank'
        && !invoke('GameServer/RaidBoss/RaidCurse').isAboveRaidThreshold(member.actor, boss));
    if (replacement) raid.mainTankId = objectId(replacement.actor);
    else if (!tank) raid.phase = 'retreat';
}

function resumeDisengagedRaid(leaderSession, now) {
    const raid = leaderSession.partyRaidDisengaged;
    if (!raid) return null;
    const boss = raidBossByObjectId(raid.bossId);
    const leader = leaderSession.actor;
    if (now - raid.lastActiveAt > RAID_REJOIN_WINDOW_MS || leaderSession.partyCompanionSettings?.pullMode === 'off'
        || !boss || boss.isDead?.() || leader.fetchIsOnline?.() !== true
        || Math.hypot(leader.fetchLocX() - boss.fetchLocX(), leader.fetchLocY() - boss.fetchLocY(),
            leader.fetchLocZ() - boss.fetchLocZ()) > RAID_RETREAT_SAFE_DISTANCE) {
        leaderSession.partyRaidDisengaged = undefined;
        return null;
    }
    if (!raidHasPartyCombat(leaderSession, raid)) return null;
    leaderSession.partyRaidDisengaged = undefined;
    leaderSession.partyRaidEngagement = raid;
    return raid;
}

function syncPlayerPartyRaid(leaderSession, now = Date.now()) {
    const group = leaderSession?.clanCommandParty;
    if (group?.active) return syncPlayerPartyRaid(group.commander, now);
    if (leaderSession?.pendingActorTeleport) return null;
    if (!leaderSession?.actor || leaderSession.partyCompanion === true || String(leaderSession.accountId || '').startsWith('bot_')) {
        return null;
    }

    const selectedRaidTarget = leaderDesignatedRaidTarget(leaderSession);
    const selectedBoss = selectedRaidTarget?.boss || null;
    const selectedTarget = selectedRaidTarget?.target || null;
    let raid = leaderSession.partyRaidEngagement || resumeDisengagedRaid(leaderSession, now);
    const blockedBossId = leaderSession.partyRaidPullBlockedBossId;
    if (objectId(selectedBoss) !== blockedBossId) leaderSession.partyRaidPullBlockedBossId = undefined;
    const existingBoss = raid
        ? RaidEntityIndex.bossByObjectId(world(), raid.bossId)
        : null;
    if (raid && (!existingBoss || existingBoss.isDead?.() || leaderSession.actor.fetchIsOnline?.() !== true)) {
        clearPlayerPartyRaid(leaderSession);
        raid = null;
    }
    const leader = leaderSession.actor;
    const canOpen = leader.fetchIsOnline?.() === true && !leader.isDead?.() && !leader.state?.fetchDead?.();
    const lastHit = canOpen ? recentPlayerRaidHit(leaderSession, now) : null;
    const action = canOpen ? liveRaidTarget(leader.automation?.fetchDestId?.()) : null;
    const confirmed = action || lastHit;
    const selectedId = objectId(selectedBoss);
    const switching = selectedBoss && selectedId !== raid?.bossId;
    const selectedInCombat = switching && raidHasPartyCombat(leaderSession, {
        bossId: selectedId, bossTemplateId: templateId(selectedBoss)
    });
    if (selectedInCombat) {
        raid = startPlayerPartyRaid(leaderSession, selectedBoss, selectedTarget, now);
    } else if ((!raid || raid.phase === 'opening') && confirmed && objectId(confirmed.boss) !== blockedBossId
        && objectId(confirmed.boss) !== raid?.bossId) {
        raid = startPlayerPartyRaid(leaderSession, confirmed.boss, confirmed.target, now);
    } else if (switching && (!raid || raid.phase === 'opening') && canStartPlayerRaidPull(leaderSession, selectedBoss)) {
        raid = startPlayerPartyRaid(leaderSession, selectedBoss, selectedTarget, now);
    }

    if (!raid) return null;
    if (selectedTarget && belongsToRaid(selectedTarget, raid)) {
        raid.targetId = objectId(selectedTarget);
        raid.targetTemplateId = templateId(selectedTarget);
    }
    const selectedMatches = selectedBoss && objectId(selectedBoss) === Number(raid.bossId || 0);
    const activity = partyRaidActivity(leaderSession, raid);
    const lastHitAt = lastHit && objectId(lastHit.boss) === raid.bossId ? lastHit.at : null;
    const activeAt = activity.active ? now : lastHitAt;
    const activeCombat = activeAt !== null;
    if (raid.phase === 'opening') {
        if (!activeCombat && (!selectedMatches || leaderSession.partyCompanionSettings?.pullMode === 'off')) {
            cancelPlayerRaidOpening(leaderSession, raid);
            return null;
        }
        const openerStillAvailable = playerPartySessions(leaderSession)
            .some((session) => objectId(session.actor) === Number(raid.openerId || 0) && isOnlineCompanion(session, leaderSession));
        if (!openerStillAvailable && !activeCombat) {
            const replacement = selectRaidOpener(leaderSession, existingBoss || selectedBoss);
            if (Number(raid.mainTankId) === Number(raid.openerId)) raid.mainTankId = objectId(replacement?.actor);
            raid.openerId = objectId(replacement?.actor);
        }
    }

    if (raid.phase === 'retreat') return raid;
    if (!raid.mainTankId) raid.mainTankId = invoke('GameServer/Bot/AI/BotRoles').inferRole(leaderSession.actor) === 'tank'
        ? objectId(leaderSession.actor) : raid.openerId;
    if (raid.phase === 'combat' || activeCombat) {
        syncRaidTank(leaderSession, raid, raidBossByObjectId(raid.bossId));
        if (raid.phase === 'retreat') return raid;
    }
    if (activeCombat) {
        raid.lastActiveAt = raid.phase === 'combat' ? Math.max(raid.lastActiveAt || 0, activeAt) : activeAt;
        raid.phase = 'combat';
        // An already active fight can start with someone other than the
        // assigned tank holding the boss. The tank still tries to take aggro.
        if (activity.bossVictimId === raid.mainTankId) {
            leaderSession.raidOpenedBossId = raid.bossId;
        } else if (leaderSession.raidOpenedBossId !== raid.bossId) {
            if (activity.bossVictimId || (lastHitAt !== null && lastHit.hitBoss)) raid.tankOpeningSince ??= now;
            if (raid.tankOpeningSince != null && now - raid.tankOpeningSince >= RAID_TANK_OPENING_GRACE_MS) {
                leaderSession.raidOpenedBossId = raid.bossId;
            }
        }
    } else if (selectedMatches && raid.phase === 'opening') {
        raid.lastActiveAt = now;
    } else if (raid.phase === 'combat' && now - Number(raid.lastActiveAt || 0) > RAID_DISENGAGE_GRACE_MS) {
        clearPlayerPartyRaid(leaderSession);
        leaderSession.partyRaidDisengaged = raid;
        return null;
    }

    return raid;
}

function canEngagePlayerPartyRaid(session, target, leaderSession = session?.followPlayerSession) {
    const group = session?.clanCommandParty;
    if (group?.active) {
        const raid = syncPlayerPartyRaid(group.commander);
        return !!raid && raid.phase === 'combat' && belongsToRaid(target, raid);
    }
    if (!isOnlineCompanion(session, leaderSession)) return false;
    const raid = syncPlayerPartyRaid(leaderSession);
    if (!raid || !belongsToRaid(target, raid)) return false;
    if (raid.phase === 'combat') return true;
    return raid.phase === 'opening' &&
        objectId(session.actor) === Number(raid.mainTankId || raid.openerId || 0) &&
        objectId(target) === Number(raid.bossId || 0);
}

function isEngagedPlayerPartyRaidTarget(leaderSession, target) {
    const raid = syncPlayerPartyRaid(leaderSession);
    return raid?.phase === 'combat' && belongsToRaid(target, raid);
}

function hasControlledRaidMinion(target) {
    const boss = raidBossFor(target);
    if (!boss) return false;
    const raid = { bossId: objectId(boss), bossTemplateId: templateId(boss) };
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const minions = raidEntities(raid).filter(npc => isRaidMinion(npc) && !npc.isDead?.());
    return minions.length > 1 && minions.some((npc) => {
        const impairments = EffectStore.impairments(npc);
        return impairments.disabled;
    });
}

function botClanRaidCombatPlan(ownerSession, target) {
    const boss = raidBossFor(target);
    if (!boss || boss.isDead?.()) {
        if (ownerSession) ownerSession.backgroundRaidTactics = undefined;
        return null;
    }
    const raid = { bossId: objectId(boss), bossTemplateId: templateId(boss) };
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const minions = raidEntities(raid)
        .filter((npc) => isRaidMinion(npc) && !npc.isDead?.()
            && !require('../../RaidBoss/GrandBossRules').isPassive(npc))
        .sort((left, right) => Number(objectId(left) || 0) - Number(objectId(right) || 0));
    let state = ownerSession?.backgroundRaidTactics;
    if (!state || Number(state.bossId || 0) !== Number(raid.bossId || 0)) {
        state = { bossId: raid.bossId, focusMinionId: null };
    }
    const Priority = require('./RaidMinionPriority');
    const hardControlled = Priority.sleeping;
    let focusMinion = minions.find(npc => Priority.heals(npc) && !hardControlled(npc)) || minions.find((npc) => (
        Number(objectId(npc)) === Number(state.focusMinionId || 0) && !hardControlled(npc)
    ));
    if (!focusMinion) focusMinion = minions.find((npc) => !hardControlled(npc))
        || (minions.length === 1 ? minions[0] : null);
    state.focusMinionId = objectId(focusMinion);
    if (ownerSession) ownerSession.backgroundRaidTactics = state;
    return {
        boss,
        minions,
        focusMinion,
        controlTargets: minions.filter((npc) => npc !== focusMinion),
        raid
    };
}

function clearTarget(session, bot, target) {
    const targetId = Number(target?.fetchId?.() || 0);
    if (!targetId || Number(session?.currentTargetId || 0) === targetId) {
        if (session) session.currentTargetId = undefined;
        bot?.unselect?.();
    }
}

function retreat(session, bot, threat, options = {}) {
    if (!session || !bot || !isProtectedRaidEntity(threat)) return false;
    // The generic hunting/resting safety net also sees recent raid hits.  An
    // autonomous clan member must not reinterpret its own authorized boss or
    // minion as an accidental raid pull and run away a tick after the main
    // tank opens.  Failed raids no longer pass canEngageBotClanRaid, so their
    // coordinated retreat still uses this function normally.
    if (canEngageBotClanRaid(session, threat)) return false;

    const wasSeated = bot.state?.fetchSeated?.() === true;
    clearTarget(session, bot, threat);
    bot.attack?.abortCast?.(session, bot);
    bot.attack?.clearTimers?.();
    bot.state?.setHits?.(false);
    bot.state?.setCasts?.(false);
    bot.automation?.abortAll?.(bot);
    invoke('GameServer/Bot/AI/BotPvpTactics').followSummon(session, bot);

    if (wasSeated) posture(session, bot, false);

    if (session.plan !== 'fleeing') {
        session.raidSafetyResumePlan = session.partyCompanion === true && session.followPlayerSession
            ? 'following'
            : (session.plan === 'resting' ? 'resting' : 'hunting');
    }
    session.plan = 'fleeing';
    session.fleeStart = Date.now();
    session.incomingThreatId = undefined;
    session.incomingThreatAt = undefined;
    session.lastDecision = {
        action: 'retreat',
        reason: 'raid_entity_protected',
        targetId: Number(threat.fetchId?.() || 0) || null,
        targetName: threat.fetchName?.() || null,
        at: Date.now()
    };

    const BotRetreatPlanner = invoke('GameServer/Bot/AI/BotRetreatPlanner');
    BotRetreatPlanner.retreat(session, bot, threat, {
        distance: Math.max(100, Number(options.distance || DEFAULT_RETREAT_DISTANCE))
    });
    return true;
}

module.exports = {
    RAID_PULL_RADIUS,
    RAID_RETREAT_SAFE_DISTANCE,
    RAID_MINION_TEMPLATE_IDS,
    isRaidBoss,
    isRaidMinion,
    isProtectedRaidEntity,
    botClanRaidObjective,
    canEngageBotClanRaid,
    raidBossFor,
    raidBossByObjectId,
    raidEntityByObjectId,
    raidEntities,
    belongsToRaid,
    playerPartySessions,
    raidHasPartyCombat,
    recordPlayerRaidHit,
    clearPlayerPartyRaid,
    hasHeavyArmor,
    isRaidOpenerReady,
    selectRaidOpener,
    leaderDesignatedRaidBoss,
    leaderDesignatedRaidTarget,
    syncPlayerPartyRaid,
    endPlayerPartyRaid,
    canEngagePlayerPartyRaid,
    isEngagedPlayerPartyRaidTarget,
    hasControlledRaidMinion,
    botClanRaidCombatPlan,
    clearTarget,
    retreat
};
