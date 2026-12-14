const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRaidSafetyConstants', 'botRaidSafetyIsRaidBoss', 'botRaidSafetyIsRaidMinion',
    'botRaidSafetyIsValidClanRaidObjective', 'botRaidSafetyIsPlayerLeader',
    'botRaidSafetyBelongsToRaid', 'botRaidSafetyIsOpenerReady', 'botRaidSafetySelectOpener',
    'botRaidSafetyCheckRecentHit', 'botRaidSafetyPartyActivity',
    'botRaidSafetyCanStartPullGeometry', 'botRaidSafetyShouldClearDisengaged',
    'botRaidSafetySyncTank', 'botRaidSafetyStepPhasePreTank',
    'botRaidSafetyStepPhasePostTank', 'botRaidSafetyCanEngagePlayerRaid',
    'botRaidSafetyPlanClanCombat', 'botRaidSafetyRetreatResumePlan',
    'botRaidSafetyRetreatDistance'
])();
const RAID_MINION_TEMPLATE_IDS = new Set(
    [...require('../../../../data/Npcs/Minions/c4_raid_bosses.json'),
        ...require('../../RaidBoss/GrandBossRules').data.minions]
        .map((entry) => Number(entry.minionId)).filter((id) => Number.isInteger(id) && id > 0)
);
const posture = invoke('GameServer/Actor/Generics/Posture');
const RaidEntityIndex = invoke('GameServer/World/RaidEntityIndex');
const C = addon.botRaidSafetyConstants();

const world = () => invoke('GameServer/World/World');
const objectId = (actor) => { const id = Number(actor?.fetchId?.() || 0); return Number.isInteger(id) && id > 0 ? id : null; };
const templateId = (target) => {
    const id = Number(target?.fetchSelfId?.() ?? target?.fetchTemplateId?.() ?? target?.selfId ?? target?.model?.selfId);
    return Number.isInteger(id) && id > 0 ? id : null;
};

function isRaidBoss(target) {
    return addon.botRaidSafetyIsRaidBoss(
        target?.fetchIsRaidBoss?.() === true, target?.model?.raidBoss === true, target?.template?.raidBoss === true,
        String(target?.fetchKind?.() || ''), String(target?.template?.kind || ''), String(target?.model?.template?.kind || '')
    );
}

function isRaidMinion(target) {
    return addon.botRaidSafetyIsRaidMinion(
        Number(target?.minionBossObjectId || 0), Number(target?.minionBossTemplateId || 0),
        RAID_MINION_TEMPLATE_IDS.has(templateId(target))
    );
}

const isProtectedRaidEntity = (target) => isRaidBoss(target) || isRaidMinion(target);

function botClanRaidObjective(session) {
    if (!session?.hotBackgroundPartyId || session.partyCompanion === true) return null;
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(session.hotBackgroundPartyId);
    const obj = party?.stats?.objective;
    return addon.botRaidSafetyIsValidClanRaidObjective(
        String(party?.status || ''), String(party?.stats?.raidEncounter?.status || ''),
        String(obj?.sourceKind || ''), Number(obj?.raidBossTemplateId || 0), Number(obj?.npcId || 0)
    ) ? obj : null;
}

const raidBossFor = (target) => (!target ? null : (isRaidBoss(target) ? target : RaidEntityIndex.bossFor(world(), target)));
const raidBossByObjectId = (id) => RaidEntityIndex.bossByObjectId(world(), id);
const raidEntityByObjectId = (id) => RaidEntityIndex.raidEntityByObjectId(world(), id);
const raidEntities = (raid) => RaidEntityIndex.entitiesForRaid(world(), raid);

function canEngageBotClanRaid(session, target) {
    const objective = botClanRaidObjective(session);
    if (!objective || !isProtectedRaidEntity(target)) return false;
    return Number(templateId(raidBossFor(target))) === Number(objective.raidBossTemplateId || objective.npcId);
}

function belongsToRaid(target, raid) {
    if (!target || !raid || !isProtectedRaidEntity(target)) return false;
    return addon.botRaidSafetyBelongsToRaid(true, objectId(raidBossFor(target)) ?? undefined, Number(raid.bossId || 0));
}

function isOnlineCompanion(session, leaderSession) {
    return !!session?.actor && session.partyCompanion === true && session.followPlayerSession === leaderSession
        && session.actor.fetchIsOnline?.() === true && !session.actor.isDead?.() && !session.actor.state?.fetchDead?.();
}

function playerPartySessions(leaderSession) {
    if (!addon.botRaidSafetyIsPlayerLeader(Boolean(leaderSession), leaderSession?.partyCompanion === true, String(leaderSession?.accountId || ''))) {
        return [];
    }
    return invoke('GameServer/Bot/AI/PartyAwareness').partySessions(leaderSession, { includeDead: true })
        .filter((s) => s === leaderSession || isOnlineCompanion(s, leaderSession));
}

const hasHeavyArmor = (actor) => (actor?.backpack?.fetchEquippedArmors?.() || []).some((i) => i?.fetchKind?.() === 'Armor.Chain');
const isRaidOpenerReady = (actor) => addon.botRaidSafetyIsOpenerReady(Number(actor?.fetchHp?.() || 0), Number(actor?.fetchMaxHp?.() || 0));

function selectRaidOpener(leaderSession, boss = null) {
    const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    const Roles = invoke('GameServer/Bot/AI/BotRoles');
    const RaidCurse = invoke('GameServer/RaidBoss/RaidCurse');
    const candidates = playerPartySessions(leaderSession)
        .filter((s) => s !== leaderSession && !Awareness.isDistantQuestCourier(s, leaderSession))
        .filter((s) => !boss || !RaidCurse.isAboveRaidThreshold(s.actor, boss));
    if (!candidates.length) return null;
    const idx = addon.botRaidSafetySelectOpener(candidates.map((s) => ({
        isTank: Roles.inferRole(s.actor) === 'tank', hasHeavyArmor: hasHeavyArmor(s.actor),
        hp: Number(s.actor.fetchHp?.() || 0), maxHp: Number(s.actor.fetchMaxHp?.() || 0),
        pDef: Number(s.actor.fetchPDef?.() || 0), id: Number(s.actor.fetchId?.() || 0)
    })));
    return idx != null ? candidates[idx] : null;
}

function liveRaidTarget(targetId) {
    if (!targetId) return null;
    const target = raidEntityByObjectId(targetId);
    if (!target || target.fetchAttackable?.() !== true || target.isDead?.()) return null;
    const boss = raidBossFor(target);
    return boss && boss.fetchAttackable?.() === true && !boss.isDead?.() ? { target, boss } : null;
}

function leaderDesignatedRaidTarget(leaderSession) {
    const leader = leaderSession?.actor;
    if (!leader || leader.fetchIsOnline?.() !== true || leader.isDead?.() || leader.state?.fetchDead?.()) return null;
    return liveRaidTarget(leader.fetchDestId?.());
}

const leaderDesignatedRaidBoss = (leaderSession) => leaderDesignatedRaidTarget(leaderSession)?.boss || null;

function currentCombatTargetId(actor) {
    const actionTargetId = actor?.automation?.fetchDestId?.();
    if (actionTargetId !== undefined && actionTargetId !== null) return Number(actionTargetId);
    if (actor?.state?.fetchCombats?.() !== true) return null;
    const selectedTargetId = actor?.fetchDestId?.();
    return selectedTargetId === undefined || selectedTargetId === null ? null : Number(selectedTargetId);
}

function recordPlayerRaidHit(session, target, now = Date.now()) {
    if (!addon.botRaidSafetyIsPlayerLeader(Boolean(session?.actor), session?.partyCompanion === true, String(session?.accountId || ''))) return;
    if (!isProtectedRaidEntity(target)) return;
    const boss = raidBossFor(target);
    if (boss) session.playerRaidHit = { bossId: objectId(boss), targetId: objectId(target), at: now };
}

function recentPlayerRaidHit(leaderSession, now) {
    const hit = leaderSession.playerRaidHit;
    if (!hit) return null;
    const check = addon.botRaidSafetyCheckRecentHit(true, Number(hit.at), Number(hit.targetId), Number(hit.bossId), Number(now));
    if (!check.valid) return null;
    const target = liveRaidTarget(hit.targetId);
    const raidTarget = target && objectId(target.boss) === hit.bossId ? target : liveRaidTarget(hit.bossId);
    return raidTarget && { ...raidTarget, at: hit.at, hitBoss: check.hitBoss };
}

function partyRaidActivity(leaderSession, raid) {
    const sessions = invoke('GameServer/Bot/AI/ClanCommandParty').combatSessions(leaderSession, { includeDead: true })
        .filter((s) => s.actor.fetchIsOnline?.() === true && !s.actor.isDead?.() && !s.actor.state?.fetchDead?.());
    if (!sessions.length) return { active: false, bossVictimId: null };
    const entities = raidEntities(raid).filter((npc) => !npc.isDead?.() && !npc.state?.fetchDead?.());
    const out = addon.botRaidSafetyPartyActivity(
        Number(raid.bossId),
        sessions.map((s) => ({
            actorId: objectId(s.actor) ?? 0, isLeader: s === leaderSession,
            hits: Boolean(s.actor.state?.fetchHits?.()), casts: Boolean(s.actor.state?.fetchCasts?.()),
            combats: Boolean(s.actor.state?.fetchCombats?.()),
            combatTargetId: currentCombatTargetId(s.actor) ?? undefined
        })),
        entities.map((npc) => ({ id: objectId(npc) ?? 0, destId: Number(npc.fetchDestId?.()) }))
    );
    return { active: out.active, bossVictimId: out.bossVictimId ?? null };
}

const raidHasPartyCombat = (leaderSession, raid) => partyRaidActivity(leaderSession, raid).active;

function clearPlayerPartyRaid(leaderSession) {
    leaderSession.partyRaidEngagement = undefined;
    leaderSession.partyRaidDisengaged = undefined;
    for (const group of leaderSession.commandParties?.values() || []) delete group.raidReadyFor;
}

function startPlayerPartyRaid(leaderSession, boss, target, now) {
    clearPlayerPartyRaid(leaderSession);
    const opener = selectRaidOpener(leaderSession, boss);
    const mainTank = invoke('GameServer/Bot/AI/BotRoles').inferRole(leaderSession.actor) === 'tank' ? leaderSession : opener;
    leaderSession.backgroundRaidTactics = undefined;
    leaderSession.backgroundRaidActionClaims = undefined;
    leaderSession.raidOpenedBossId = undefined;
    const raid = {
        bossId: objectId(boss), bossTemplateId: templateId(boss),
        targetId: objectId(target || boss), targetTemplateId: templateId(target || boss),
        openerId: objectId(opener?.actor), mainTankId: objectId(mainTank?.actor),
        pullOrigin: { locX: leaderSession.actor.fetchLocX(), locY: leaderSession.actor.fetchLocY(), locZ: leaderSession.actor.fetchLocZ() },
        phase: 'opening', selectedAt: now, lastActiveAt: now
    };
    leaderSession.partyRaidEngagement = raid;
    return raid;
}

function canStartPlayerRaidPull(leaderSession, boss) {
    const origin = leaderSession.actor;
    return addon.botRaidSafetyCanStartPullGeometry(
        String(leaderSession.partyCompanionSettings?.pullMode || ''),
        leaderSession.partyRaidPullBlockedBossId ?? undefined, objectId(boss) ?? undefined,
        Boolean(leaderSession.partyPullState?.targetId), String(leaderSession.partyPullState?.type || ''),
        Number(origin.fetchLocX()), Number(origin.fetchLocY()), Number(origin.fetchLocZ()),
        Number(boss.fetchLocX()), Number(boss.fetchLocY()), Number(boss.fetchLocZ())
    ) && invoke('GameServer/Bot/AI/BotHuntingVisibility').canSee(origin, boss);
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
    if (!activeRaid) { clearPlayerPartyRaid(leaderSession); return false; }
    clearPlayerPartyRaid(leaderSession);
    const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
    const AI = invoke('GameServer/Bot/BotAI');
    const companions = invoke('GameServer/Bot/AI/PartyCompanionService').membersForLeader(leaderSession);
    Tactics.stop(leaderSession, leaderSession.actor);
    leaderSession.currentTargetId = undefined;
    leaderSession.actor.unselect?.();
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    for (const member of companions) {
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
    const RaidCurse = invoke('GameServer/RaidBoss/RaidCurse');
    const living = playerPartySessions(leaderSession).filter((m) => m.actor.fetchIsOnline?.() === true
        && !m.actor.isDead?.() && !m.actor.state?.fetchDead?.() && !Awareness.isDistantQuestCourier(m, leaderSession));
    const victimId = Number(boss?.fetchDestId?.());
    const out = addon.botRaidSafetySyncTank(
        Number(raid.mainTankId), victimId,
        living.map((m) => {
            const id = objectId(m.actor) ?? 0;
            const isTank = Roles.inferRole(m.actor) === 'tank';
            return {
                id, isLeader: m === leaderSession, isTank,
                aboveRaidThreshold: (m !== leaderSession && id === victimId && isTank)
                    ? Boolean(RaidCurse.isAboveRaidThreshold(m.actor, boss)) : false
            };
        })
    );
    if (out.newMainTankId !== undefined) raid.mainTankId = out.newMainTankId;
    else if (out.setRetreat) raid.phase = 'retreat';
}

function resumeDisengagedRaid(leaderSession, now) {
    const raid = leaderSession.partyRaidDisengaged;
    if (!raid) return null;
    const boss = raidBossByObjectId(raid.bossId), leader = leaderSession.actor;
    if (addon.botRaidSafetyShouldClearDisengaged(
        now, Number(raid.lastActiveAt || 0), String(leaderSession.partyCompanionSettings?.pullMode || ''),
        Boolean(boss && !boss.isDead?.()), leader.fetchIsOnline?.() === true,
        Number(leader.fetchLocX()), Number(leader.fetchLocY()), Number(leader.fetchLocZ()),
        Number(boss?.fetchLocX?.() || 0), Number(boss?.fetchLocY?.() || 0), Number(boss?.fetchLocZ?.() || 0)
    )) {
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
    if (!addon.botRaidSafetyIsPlayerLeader(Boolean(leaderSession?.actor), leaderSession?.partyCompanion === true, String(leaderSession?.accountId || ''))) {
        return null;
    }

    const selectedRaidTarget = leaderDesignatedRaidTarget(leaderSession);
    const selectedBoss = selectedRaidTarget?.boss || null, selectedTarget = selectedRaidTarget?.target || null;
    let raid = leaderSession.partyRaidEngagement || resumeDisengagedRaid(leaderSession, now);
    const blockedBossId = leaderSession.partyRaidPullBlockedBossId;
    if (objectId(selectedBoss) !== blockedBossId) leaderSession.partyRaidPullBlockedBossId = undefined;
    const existingBoss = raid ? RaidEntityIndex.bossByObjectId(world(), raid.bossId) : null;
    if (raid && (!existingBoss || existingBoss.isDead?.() || leaderSession.actor.fetchIsOnline?.() !== true)) {
        clearPlayerPartyRaid(leaderSession);
        raid = null;
    }
    const leader = leaderSession.actor;
    const canOpen = leader.fetchIsOnline?.() === true && !leader.isDead?.() && !leader.state?.fetchDead?.();
    const lastHit = canOpen ? recentPlayerRaidHit(leaderSession, now) : null;
    const confirmed = (canOpen ? liveRaidTarget(leader.automation?.fetchDestId?.()) : null) || lastHit;
    const selectedId = objectId(selectedBoss), switching = selectedBoss && selectedId !== raid?.bossId;
    if (switching && raidHasPartyCombat(leaderSession, { bossId: selectedId, bossTemplateId: templateId(selectedBoss) })) {
        raid = startPlayerPartyRaid(leaderSession, selectedBoss, selectedTarget, now);
    } else if ((!raid || raid.phase === 'opening') && confirmed && objectId(confirmed.boss) !== blockedBossId && objectId(confirmed.boss) !== raid?.bossId) {
        raid = startPlayerPartyRaid(leaderSession, confirmed.boss, confirmed.target, now);
    } else if (switching && (!raid || raid.phase === 'opening') && canStartPlayerRaidPull(leaderSession, selectedBoss)) {
        raid = startPlayerPartyRaid(leaderSession, selectedBoss, selectedTarget, now);
    }
    if (!raid) return null;
    if (selectedTarget && belongsToRaid(selectedTarget, raid)) {
        raid.targetId = objectId(selectedTarget);
        raid.targetTemplateId = templateId(selectedTarget);
    }

    const selectedMatches = Boolean(selectedBoss && objectId(selectedBoss) === Number(raid.bossId || 0));
    const activity = partyRaidActivity(leaderSession, raid);
    const lastHitAt = lastHit && objectId(lastHit.boss) === raid.bossId ? lastHit.at : undefined;
    const activeAt = activity.active ? now : lastHitAt;
    const activeCombat = activeAt != null;
    const Roles = invoke('GameServer/Bot/AI/BotRoles');
    const openerStillAvailable = raid.phase === 'opening' && !activeCombat
        ? playerPartySessions(leaderSession).some((s) => objectId(s.actor) === Number(raid.openerId || 0) && isOnlineCompanion(s, leaderSession))
        : true;
    const leaderIsTank = Roles.inferRole(leader) === 'tank';
    const phaseIn = {
        phase: String(raid.phase || ''), raidBossId: Number(raid.bossId || 0),
        openerId: raid.openerId ?? undefined, mainTankId: raid.mainTankId ?? undefined,
        lastActiveAt: Number(raid.lastActiveAt || 0), tankOpeningSince: raid.tankOpeningSince ?? undefined,
        raidOpenedBossId: leaderSession.raidOpenedBossId ?? undefined, now, selectedMatches,
        pullMode: String(leaderSession.partyCompanionSettings?.pullMode || ''),
        activeCombat, activeAt, bossVictimId: activity.bossVictimId ?? undefined,
        lastHitIsBoss: Boolean(lastHit?.hitBoss), lastHitAt, openerStillAvailable,
        leaderIsTank, leaderId: objectId(leader) ?? undefined
    };
    const pre = addon.botRaidSafetyStepPhasePreTank(phaseIn);
    if (pre.action === 'cancel_opening') { cancelPlayerRaidOpening(leaderSession, raid); return null; }
    if (pre.needReplaceOpener) {
        const replacement = selectRaidOpener(leaderSession, existingBoss || selectedBoss);
        if (Number(raid.mainTankId) === Number(raid.openerId)) raid.mainTankId = objectId(replacement?.actor);
        raid.openerId = objectId(replacement?.actor);
        if (raid.phase !== 'retreat' && !raid.mainTankId) raid.mainTankId = leaderIsTank ? objectId(leader) : raid.openerId;
    } else if (pre.mainTankId !== undefined) raid.mainTankId = pre.mainTankId;

    if (raid.phase === 'retreat') return raid;
    if (pre.needSyncTank) {
        syncRaidTank(leaderSession, raid, raidBossByObjectId(raid.bossId));
        if (raid.phase === 'retreat') return raid;
    }
    const post = addon.botRaidSafetyStepPhasePostTank({ ...phaseIn, phase: String(raid.phase || ''), openerId: raid.openerId ?? undefined, mainTankId: raid.mainTankId ?? undefined });
    if (post.action === 'disengage') { clearPlayerPartyRaid(leaderSession); leaderSession.partyRaidDisengaged = raid; return null; }
    raid.phase = post.phase;
    raid.lastActiveAt = post.lastActiveAt;
    if (post.tankOpeningSince !== undefined) raid.tankOpeningSince = post.tankOpeningSince;
    if (post.raidOpenedBossId !== undefined) leaderSession.raidOpenedBossId = post.raidOpenedBossId;
    return raid;
}

function canEngagePlayerPartyRaid(session, target, leaderSession = session?.followPlayerSession) {
    const group = session?.clanCommandParty;
    if (group?.active) {
        const raid = syncPlayerPartyRaid(group.commander);
        return addon.botRaidSafetyCanEngagePlayerRaid(true, false, Boolean(raid && belongsToRaid(target, raid)), String(raid?.phase || ''));
    }
    if (!isOnlineCompanion(session, leaderSession)) return false;
    const raid = syncPlayerPartyRaid(leaderSession);
    if (!raid || !belongsToRaid(target, raid)) return false;
    return addon.botRaidSafetyCanEngagePlayerRaid(
        false, true, true, String(raid.phase || ''), objectId(session.actor) ?? undefined,
        raid.mainTankId ?? undefined, raid.openerId ?? undefined, objectId(target) ?? undefined, raid.bossId ?? undefined
    );
}

function isEngagedPlayerPartyRaidTarget(leaderSession, target) {
    const raid = syncPlayerPartyRaid(leaderSession);
    return raid?.phase === 'combat' && belongsToRaid(target, raid);
}

function hasControlledRaidMinion(target) {
    const boss = raidBossFor(target);
    if (!boss) return false;
    const EffectStore = invoke('GameServer/Effects/EffectStore');
    const minions = raidEntities({ bossId: objectId(boss), bossTemplateId: templateId(boss) }).filter((npc) => isRaidMinion(npc) && !npc.isDead?.());
    return minions.length > 1 && minions.some((npc) => EffectStore.impairments(npc).disabled);
}

function botClanRaidCombatPlan(ownerSession, target) {
    const boss = raidBossFor(target);
    if (!boss || boss.isDead?.()) {
        if (ownerSession) ownerSession.backgroundRaidTactics = undefined;
        return null;
    }
    const raid = { bossId: objectId(boss), bossTemplateId: templateId(boss) };
    const GrandBossRules = require('../../RaidBoss/GrandBossRules');
    const Priority = require('./RaidMinionPriority');
    const rawMinions = raidEntities(raid).filter((npc) => isRaidMinion(npc) && !npc.isDead?.() && !GrandBossRules.isPassive(npc));
    const prev = ownerSession?.backgroundRaidTactics;
    const plan = addon.botRaidSafetyPlanClanCombat(
        raid.bossId ?? undefined, prev?.bossId ?? undefined, prev?.focusMinionId ?? undefined,
        rawMinions.map((npc) => ({ id: objectId(npc) ?? 0, heals: Boolean(Priority.heals(npc)), sleeping: Boolean(Priority.sleeping(npc)) }))
    );
    const minions = plan.orderedIndices.map((i) => rawMinions[i]);
    const focusMinion = plan.focusIndex !== undefined ? rawMinions[plan.focusIndex] : null;
    const state = { bossId: raid.bossId, focusMinionId: plan.focusMinionId ?? null };
    if (ownerSession) ownerSession.backgroundRaidTactics = state;
    return { boss, minions, focusMinion, controlTargets: plan.controlIndices.map((i) => rawMinions[i]), raid };
}

function clearTarget(session, bot, target) {
    const targetId = Number(target?.fetchId?.() || 0);
    if (!targetId || Number(session?.currentTargetId || 0) === targetId) {
        if (session) session.currentTargetId = undefined;
        bot?.unselect?.();
    }
}

function retreat(session, bot, threat, options = {}) {
    if (!session || !bot || !isProtectedRaidEntity(threat) || canEngageBotClanRaid(session, threat)) return false;
    const wasSeated = bot.state?.fetchSeated?.() === true;
    clearTarget(session, bot, threat);
    bot.attack?.abortCast?.(session, bot);
    bot.attack?.clearTimers?.();
    bot.state?.setHits?.(false);
    bot.state?.setCasts?.(false);
    bot.automation?.abortAll?.(bot);
    invoke('GameServer/Bot/AI/BotPvpTactics').followSummon(session, bot);
    if (wasSeated) posture(session, bot, false);
    const resume = addon.botRaidSafetyRetreatResumePlan(String(session.plan || ''), session.partyCompanion === true, Boolean(session.followPlayerSession));
    if (resume != null) session.raidSafetyResumePlan = resume;
    session.plan = 'fleeing';
    session.fleeStart = Date.now();
    session.incomingThreatId = undefined;
    session.incomingThreatAt = undefined;
    session.lastDecision = {
        action: 'retreat', reason: 'raid_entity_protected',
        targetId: Number(threat.fetchId?.() || 0) || null, targetName: threat.fetchName?.() || null, at: Date.now()
    };
    invoke('GameServer/Bot/AI/BotRetreatPlanner').retreat(session, bot, threat, {
        distance: addon.botRaidSafetyRetreatDistance(Number(options.distance || 0))
    });
    return true;
}

module.exports = {
    RAID_PULL_RADIUS: C.raidPullRadius, RAID_RETREAT_SAFE_DISTANCE: C.raidRetreatSafeDistance, RAID_MINION_TEMPLATE_IDS,
    isRaidBoss, isRaidMinion, isProtectedRaidEntity, botClanRaidObjective, canEngageBotClanRaid,
    raidBossFor, raidBossByObjectId, raidEntityByObjectId, raidEntities, belongsToRaid,
    playerPartySessions, raidHasPartyCombat, recordPlayerRaidHit, clearPlayerPartyRaid,
    hasHeavyArmor, isRaidOpenerReady, selectRaidOpener, leaderDesignatedRaidBoss, leaderDesignatedRaidTarget,
    syncPlayerPartyRaid, endPlayerPartyRaid, canEngagePlayerPartyRaid, isEngagedPlayerPartyRaidTarget,
    hasControlledRaidMinion, botClanRaidCombatPlan, clearTarget, retreat
};
