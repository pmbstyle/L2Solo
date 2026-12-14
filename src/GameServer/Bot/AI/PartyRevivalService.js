const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyRevivalConstants',
    'botPartyRevivalDistance3D',
    'botPartyRevivalWithinApproach',
    'botPartyRevivalInCastRange',
    'botPartyRevivalFailureStillValid',
    'botPartyRevivalNoteCompanionDeath',
    'botPartyRevivalIsResurrectionSkill',
    'botPartyRevivalIsScrollItem',
    'botPartyRevivalPickResurrectionSkill',
    'botPartyRevivalCombatResurrectionAllowed',
    'botPartyRevivalSafeCombatProvider',
    'botPartyRevivalEvalPreserveCast',
    'botPartyRevivalEvalAttemptProgress',
    'botPartyRevivalPickTarget',
    'botPartyRevivalPickProvider',
    'botPartyRevivalEvalTownRespawn'
])();
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const posture = invoke('GameServer/Actor/Generics/Posture');
const SkillRankIndex = require('../../Skills/SkillRankIndex');
const DataCache = invoke('GameServer/DataCache');
const SkillModel = invoke('GameServer/Model/Skill');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const PartyCombatState = invoke('GameServer/Bot/AI/PartyCombatState');

const C = addon.botPartyRevivalConstants();
const {
    timeoutMs: PARTY_REVIVE_TIMEOUT_MS,
    approachDistance: PARTY_REVIVE_APPROACH_DISTANCE,
    approachRetryMs: APPROACH_RETRY_MS,
    attemptWaitGraceMs: ATTEMPT_WAIT_GRACE_MS,
    deathFrustrationWindowMs: PARTY_DEATH_FRUSTRATION_WINDOW_MS,
    deathWarningCount: PARTY_DEATH_WARNING_COUNT,
    scrollSkillId: RESURRECTION_SCROLL_SKILL_ID
} = C;
const failedApproaches = new WeakMap();

const pos = (actor) => ({ locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });
const dist3d = (a, b) => addon.botPartyRevivalDistance3D(
    Number(a.locX), Number(a.locY), Number(a.locZ), Number(b.locX), Number(b.locY), Number(b.locZ)
);
const approachKey = (provider, target) => `${provider.actor.fetchId()}:${target.actor.fetchId()}`;

function recentlyFailed(leaderSession, provider, target, now) {
    const failures = failedApproaches.get(leaderSession);
    const key = approachKey(provider, target);
    const f = failures?.get(key);
    if (!f) return false;
    const valid = addon.botPartyRevivalFailureStillValid(
        Number(now), Number(f.until), f.provider === provider.actor && f.target === target.actor,
        f.deathStartedAt === target.deathTimerStart,
        Number(provider.actor.fetchLocX()), Number(provider.actor.fetchLocY()), Number(provider.actor.fetchLocZ()),
        Number(f.from.locX), Number(f.from.locY), Number(f.from.locZ),
        Number(target.actor.fetchLocX()), Number(target.actor.fetchLocY()), Number(target.actor.fetchLocZ()),
        Number(f.to.locX), Number(f.to.locY), Number(f.to.locZ)
    );
    if (!valid) failures.delete(key);
    return valid;
}

function noteFailedApproach(leaderSession, provider, target, now) {
    let failures = failedApproaches.get(leaderSession);
    if (!failures) failedApproaches.set(leaderSession, failures = new Map());
    for (const [key, failure] of failures) if (failure.until <= now) failures.delete(key);
    failures.set(approachKey(provider, target), {
        provider: provider.actor, target: target.actor,
        from: pos(provider.actor), to: pos(target.actor),
        deathStartedAt: target.deathTimerStart, until: now + APPROACH_RETRY_MS
    });
    if (failures.size > 81) failures.delete(failures.keys().next().value);
}

function castingResurrection(provider, attempt) {
    if (!provider?.actor.state?.fetchCasts?.()) return false;
    const cast = provider.actor.attack?.activeCast;
    return !!cast && Number(cast.target?.fetchId?.()) === Number(attempt.targetId)
        && cast.skill?.fetchTargetKind?.() === 'corpse_player';
}

function noteCastStarted(session, actor, target) {
    const owner = session?.partyCompanion ? session.followPlayerSession
        : session?.hotBackgroundPartyId ? invoke('GameServer/Bot/AI/HotBackgroundParty').partyLeader(session) : null;
    const attempt = owner?.partyRevivalAttempt;
    if (attempt?.providerId !== actor.fetchId() || attempt.targetId !== target.fetchId()) return;
    attempt.casting = true;
    attempt.castFinishedAt = null;
}

function preserveCast(provider, attempt, now) {
    const res = addon.botPartyRevivalEvalPreserveCast(
        castingResurrection(provider, attempt),
        Boolean(attempt.casting),
        attempt.castFinishedAt == null ? undefined : Number(attempt.castFinishedAt),
        Number(now)
    );
    if (res.casting) {
        attempt.casting = true;
        attempt.castFinishedAt = res.castFinishedAt ?? null;
    }
    return res.keep;
}

function readyToCast(provider, target, skill) {
    const from = pos(provider.actor), to = pos(target.actor);
    if (!addon.botPartyRevivalInCastRange(
        Number(from.locX), Number(from.locY), Number(to.locX), Number(to.locY), Number(skill.fetchDistance?.() || 0)
    )) return false;
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    return geo.canWalkStraight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ)
        && geo.hasLineOfSight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ);
}

function withinReviveApproach(provider, target) {
    return addon.botPartyRevivalWithinApproach(
        Number(provider.fetchLocX()), Number(provider.fetchLocY()), Number(provider.fetchLocZ()),
        Number(target.fetchLocX()), Number(target.fetchLocY()), Number(target.fetchLocZ())
    );
}

const isCompanionOf = (session, leaderSession) => !!(session?.actor && session.followPlayerSession === leaderSession && session.partyCompanion === true);
const partySessions = (leaderSession) => (!leaderSession?.actor ? [] : PartyAwareness.partySessions(leaderSession, { includeDead: true }));
const isRescueMember = (session, leaderSession) => (leaderSession?.hotBackgroundPartyId && !leaderSession.partyCompanion
    ? partySessions(leaderSession).includes(session) : isCompanionOf(session, leaderSession));
const isAlive = (session) => !!session?.actor && session.actor.fetchIsOnline?.() === true && !session.actor.isDead?.();
const deadMembers = (leaderSession) => partySessions(leaderSession).filter((s) => s?.actor?.fetchIsOnline?.() === true && s.actor.isDead?.());

function noteCompanionDeath(leaderSession, deadSession, now = Date.now()) {
    if (!isCompanionOf(deadSession, leaderSession)) return { count: 0, warning: false };
    const leaderId = Number(leaderSession.actor?.fetchId?.() || 0);
    const prev = deadSession.partyDeathFrustration;
    const sameLeader = Number(prev?.leaderId || 0) === leaderId;
    const res = addon.botPartyRevivalNoteCompanionDeath(sameLeader, sameLeader ? (prev?.deaths || []).map(Number) : [], Number(now));
    deadSession.partyDeathFrustration = { leaderId, deaths: res.deaths };
    return { count: res.count, warning: res.warning };
}

function partyCombatInProgress(leaderSession, observer) {
    if (leaderSession?.hotBackgroundPartyId && !leaderSession.partyCompanion) {
        const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
        if (partySessions(leaderSession).filter(isAlive).some((s) => Threats.context(s).threats.length > 0)) return true;
        return PartyCombatState.isActive(leaderSession, { ignoreLeaderSelection: true });
    }
    return PartyCombatState.isActive(leaderSession, { observer });
}

function learnedResurrectionSkills(actor) {
    return (actor?.skillset?.skills || []).filter((skill) => skill && addon.botPartyRevivalIsResurrectionSkill(
        Boolean(skill.fetchPassive?.()),
        skill.fetchSkillType?.() ? String(skill.fetchSkillType()) : undefined,
        skill.fetchTargetKind?.() ? String(skill.fetchTargetKind()) : undefined
    ));
}

function resurrectionSkill(actor) {
    const skills = learnedResurrectionSkills(actor);
    if (!skills.length) return null;
    const idx = addon.botPartyRevivalPickResurrectionSkill(
        Number(actor.fetchMp?.() || 0),
        skills.map((s) => ({ canUse: actor.canUseSkill?.(s) !== false, consumedMp: Number(s.fetchConsumedMp?.() || 0), power: Number(s.fetchPower?.() || 0) }))
    );
    return idx !== undefined && idx !== null ? skills[idx] : null;
}

const anyLivingThreat = (leaderSession) => {
    const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
    return partySessions(leaderSession).filter(isAlive).some((s) => Threats.context(s).threats.length > 0);
};

function combatResurrectionAllowed(leaderSession) {
    const group = leaderSession?.clanCommandParty;
    if (group?.active) {
        const raid = invoke('GameServer/Bot/AI/BotRaidSafety').syncPlayerPartyRaid(group.commander);
        const tank = raid && partySessions(group.commander).find((s) => Number(s.actor.fetchId()) === Number(raid.mainTankId));
        return addon.botPartyRevivalCombatResurrectionAllowed(
            true, false, false, raid?.phase ? String(raid.phase) : undefined, isAlive(tank),
            raid?.phase === 'combat' && isAlive(tank) ? anyLivingThreat(leaderSession) : false, false, false, false
        );
    }
    if (!leaderSession?.hotBackgroundPartyId) {
        const raid = leaderSession?.partyRaidEngagement;
        const tank = raid?.phase === 'combat' && partySessions(leaderSession).find((s) => Number(s.actor.fetchId()) === Number(raid.mainTankId));
        return addon.botPartyRevivalCombatResurrectionAllowed(
            false, false, false, raid?.phase ? String(raid.phase) : undefined, isAlive(tank),
            raid?.phase === 'combat' && isAlive(tank) ? anyLivingThreat(leaderSession) : false, false, false, false
        );
    }
    if (leaderSession.partyCompanion) return false;
    const party = invoke('GameServer/Bot/Population/BackgroundPartyState').find(leaderSession.hotBackgroundPartyId);
    const obj = party?.stats?.objective;
    const eligible = party?.status === 'hot' && party.stats?.raidEncounter?.status !== 'failed'
        && (obj?.sourceKind === 'raid' || obj?.raidBoss === true);
    return addon.botPartyRevivalCombatResurrectionAllowed(
        false, true, false, undefined, false, eligible ? anyLivingThreat(leaderSession) : false,
        party?.status === 'hot', party?.stats?.raidEncounter?.status === 'failed', obj?.sourceKind === 'raid' || obj?.raidBoss === true
    );
}

function safeCombatProvider(session, leaderSession, skill) {
    const actor = session.actor;
    const role = String(invoke('GameServer/Bot/AI/BotRoles').inferRole(actor) || '');
    const underAttack = Boolean(invoke('GameServer/Bot/AI/PartyAwareness').underDirectNpcAttack(session));
    const lowHp = role === 'healer'
        ? partySessions(leaderSession).filter(isAlive).some((s) => s.actor.fetchHp() / Math.max(1, s.actor.fetchMaxHp()) < 0.7)
        : false;
    return addon.botPartyRevivalSafeCombatProvider(
        role, Number(actor.fetchHp()), Number(actor.fetchMaxHp()),
        Number(actor.fetchMp()), Number(actor.fetchMaxMp()), Number(skill.fetchConsumedMp?.() || 0),
        underAttack, lowHp
    );
}

function resurrectionScrollSkill() {
    const source = ItemTemplateIndex.findNumericRowRequired(DataCache.skills || [], RESURRECTION_SCROLL_SKILL_ID);
    if (!source) {
        return new SkillModel({
            selfId: RESURRECTION_SCROLL_SKILL_ID, name: 'Scroll of resurrection', passive: false, spell: false,
            distance: 400, hitTime: 15000, reuse: 0, power: 1, mp: 0, hp: 0, itemId: 0, itemCount: 0, level: 1
        });
    }
    const level = Number(source.levels?.[0]?.level) || 1;
    return new SkillModel({ ...utils.crushOb(source), ...(SkillRankIndex.find(source.levels ?? [], level) || {}), level });
}

function playerCanResurrect(leaderSession) {
    const player = leaderSession?.actor;
    if (!isAlive(leaderSession)) return false;
    if (learnedResurrectionSkills(player).length > 0) return true;
    return (player.backpack?.fetchItems?.() || []).some((item) => addon.botPartyRevivalIsScrollItem(Number(item.fetchSelfId?.()), Number(item.fetchAmount?.() || 0)));
}

function clearExpiredAttempt(leaderSession, dead, now) {
    const attempt = leaderSession?.partyRevivalAttempt;
    if (!attempt) return;
    const provider = partySessions(leaderSession).find((s) => s.actor.fetchId() === attempt.providerId);
    const target = dead.find((s) => s.actor.fetchId() === attempt.targetId);
    if (!isAlive(provider)) { leaderSession.partyRevivalAttempt = null; return; }
    if (castingResurrection(provider, attempt)) { preserveCast(provider, attempt, now); return; }
    if (!target) { cancelAttempt(leaderSession); return; }
    if (preserveCast(provider, attempt, now)) return;
    if (!withinReviveApproach(provider.actor, target.actor)) { cancelAttempt(leaderSession); return; }
    const current = pos(provider.actor);
    const path = provider.lastPathfinding;
    const rejectedPath = Boolean(path?.at >= attempt.startedAt && path.routeUsable === false
        && !provider.pendingPathRequest && !provider.actor.state?.inMotion?.());
    const prog = addon.botPartyRevivalEvalAttemptProgress(
        Number(attempt.startedAt),
        attempt.lastProgressAt == null ? undefined : Number(attempt.lastProgressAt),
        Number(current.locX), Number(current.locY), Number(current.locZ),
        attempt.position ? Number(attempt.position.locX) : undefined,
        attempt.position ? Number(attempt.position.locY) : undefined,
        attempt.position ? Number(attempt.position.locZ) : undefined,
        Boolean(attempt.casting), rejectedPath, Number(now)
    );
    attempt.lastProgressAt = prog.lastProgressAt;
    attempt.position = { locX: prog.posX, locY: prog.posY, locZ: prog.posZ };
    if (prog.stalled) {
        noteFailedApproach(leaderSession, provider, target, now);
        cancelAttempt(leaderSession);
    }
}

function castScroll(session, actor, target, skill) {
    actor.select?.({ id: target.fetchId() });
    session.currentTargetId = target.fetchId();
    invoke('GameServer/Bot/AI/BotPartyChat').expectSkillResult(session, { target, skill, kind: 'resurrection' });
    actor.automation.scheduleAction(session, actor, target, skill.fetchDistance(), () => {
        actor.attack.remoteHit(session, target, skill);
    }, { allowDeadTarget: true });
}

function cancelAttempt(leaderSession) {
    const attempt = leaderSession.partyRevivalAttempt;
    if (!attempt) return;
    const provider = partySessions(leaderSession).find((s) => s.actor.fetchId() === attempt.providerId);
    if (provider?.actor) {
        const matches = (req) => Number(req?.id) === Number(attempt.targetId) && Number(req?.selfId) === Number(attempt.skillId);
        if (provider.actor.attack?.queue?.name === 'skill' && matches(provider.actor.attack.queue.data)) provider.actor.attack.resetQueuedEvent();
        if (matches(provider.actor.storedSpell)) provider.actor.storedSpell = undefined;
        if (provider.pendingPartyChatResult?.kind === 'resurrection' && Number(provider.pendingPartyChatResult.targetId) === Number(attempt.targetId)) {
            provider.pendingPartyChatResult = undefined;
        }
    }
    if (provider?.actor && !(provider.actor.state?.fetchCasts?.() && provider.actor.attack?.activeCast)) {
        invoke('GameServer/Bot/AI/BotPvpTactics').stop(provider, provider.actor);
        if (provider.currentTargetId === attempt.targetId) {
            provider.currentTargetId = undefined;
            provider.actor.unselect?.();
        }
    }
    leaderSession.partyRevivalAttempt = null;
}

function tick(session, leaderSession, Generics) {
    if (!isRescueMember(session, leaderSession) || !isAlive(session)) return { handled: false };
    const background = !!leaderSession.hotBackgroundPartyId && !leaderSession.partyCompanion;
    const now = Date.now();
    const dead = deadMembers(leaderSession);
    clearExpiredAttempt(leaderSession, dead, now);
    const activeAttempt = leaderSession.partyRevivalAttempt;
    if (activeAttempt && preserveCast(partySessions(leaderSession).find((s) => s.actor.fetchId() === activeAttempt.providerId), activeAttempt, now)) {
        return { handled: activeAttempt.providerId === session.actor.fetchId(), waiting: true, targetId: activeAttempt.targetId };
    }
    if (dead.length === 0) { failedApproaches.delete(leaderSession); return { handled: false, dead }; }
    const combat = background ? { active: partyCombatInProgress(leaderSession), reason: 'party_combat' } : PartyCombatState.combatState(leaderSession, { observer: session });
    if (combat.active && !combatResurrectionAllowed(leaderSession)) {
        cancelAttempt(leaderSession);
        return { handled: false, dead, blockedBy: combat.reason, threat: combat.target };
    }
    const rescueTargets = combat.active && background ? dead.filter((s) => s.hotRaidCasualtyAt) : dead;
    const attempt = leaderSession.partyRevivalAttempt;
    if (attempt) {
        const provider = partySessions(leaderSession).find((s) => s.actor.fetchId() === attempt.providerId);
        if (combat.active && provider && !safeCombatProvider(provider, leaderSession, resurrectionSkill(provider.actor) || resurrectionScrollSkill())) {
            cancelAttempt(leaderSession);
        } else {
            if (provider === session && !provider.actor.state?.inMotion?.() && !provider.pendingPathRequest
                && !provider.actor.state?.fetchCasts?.() && !provider.actor.isBlocked?.()
                && provider.lastPathfinding?.at >= attempt.startedAt && provider.lastPathfinding.routeUsable === true
                && now - Number(attempt.lastRequestedAt || attempt.startedAt) >= 1000) {
                const target = dead.find((s) => s.actor.fetchId() === attempt.targetId);
                const skill = target && (attempt.source === 'skill' ? resurrectionSkill(provider.actor) : resurrectionScrollSkill());
                if (skill) requestResurrection(provider, target.actor, skill, attempt, Generics, now);
            }
            return { handled: attempt.providerId === session.actor.fetchId(), waiting: true, targetId: attempt.targetId };
        }
    }

    const raidBoss = leaderSession.partyRaidEngagement && invoke('GameServer/Bot/AI/BotRaidSafety').raidBossByObjectId(leaderSession.partyRaidEngagement.bossId);
    const eligibleProviders = partySessions(leaderSession).filter(isAlive)
        .filter((s) => background || s !== leaderSession)
        .filter((s) => !invoke('GameServer/Bot/AI/ClanAllianceSupportAI').leaderFor(s))
        .filter((s) => !background || learnedResurrectionSkills(s.actor).length > 0)
        .filter((s) => !raidBoss || !invoke('GameServer/RaidBoss/RaidCurse').isAboveRaidThreshold(s.actor, raidBoss));
    const eligibleTargets = rescueTargets.filter((t) => eligibleProviders.some((p) => withinReviveApproach(p.actor, t.actor) && !recentlyFailed(leaderSession, p, t, now)));
    const targetIdx = addon.botPartyRevivalPickTarget(eligibleTargets.map((t) => ({ isLeader: t === leaderSession, actorId: Number(t.actor.fetchId()) })));
    if (targetIdx === undefined || targetIdx === null) return { handled: false, dead };
    const targetSession = eligibleTargets[targetIdx];

    const providers = eligibleProviders
        .filter((s) => withinReviveApproach(s.actor, targetSession.actor) && !recentlyFailed(leaderSession, s, targetSession, now))
        .filter((s) => !s.actor.state?.fetchCasts?.() && invoke('GameServer/Effects/EffectRestrictions').canCast(s.actor))
        .filter((s) => !combat.active || safeCombatProvider(s, leaderSession, resurrectionSkill(s.actor) || resurrectionScrollSkill()));
    if (!providers.length) return { handled: false, dead };

    const Roles = invoke('GameServer/Bot/AI/BotRoles');
    const targetPos = pos(targetSession.actor);
    const providerEntries = providers.map((s) => {
        const sk = resurrectionSkill(s.actor);
        const skillValid = !!sk && (!combat.active || safeCombatProvider(s, leaderSession, sk));
        return { session: s, skill: skillValid ? sk : null };
    });
    const pick = addon.botPartyRevivalPickProvider(providerEntries.map((e) => ({
        hasSkill: Boolean(e.skill),
        readyToCast: e.skill ? readyToCast(e.session, targetSession, e.skill) : false,
        isHealer: Roles.inferRole(e.session.actor) === 'healer',
        distance: dist3d(pos(e.session.actor), targetPos),
        actorId: Number(e.session.actor.fetchId())
    })), !background);
    if (!pick || providers[pick.index] !== session) return { handled: false, dead };

    const skill = pick.isSkill ? providerEntries[pick.index].skill : resurrectionScrollSkill();
    if (!skill) return { handled: false, dead };
    if (background || combat.active) {
        invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, session.actor);
        if (session.actor.state.fetchSeated?.()) posture(session, session.actor, false);
    }
    const newAttempt = leaderSession.partyRevivalAttempt = {
        providerId: session.actor.fetchId(), targetId: targetSession.actor.fetchId(),
        source: pick.isSkill ? 'skill' : 'scroll', startedAt: now, lastProgressAt: now, position: pos(session.actor)
    };
    requestResurrection(session, targetSession.actor, skill, newAttempt, Generics, now);
    return { handled: true, target: targetSession.actor, source: newAttempt.source };
}

function requestResurrection(session, target, skill, attempt, Generics, now) {
    attempt.lastRequestedAt = now;
    attempt.skillId = skill.fetchSelfId();
    if (attempt.source === 'skill') {
        session.currentTargetId = target.fetchId();
        session.actor.select?.({ id: target.fetchId() });
        invoke('GameServer/Bot/AI/BotPartyChat').expectSkillResult(session, { target, skill, kind: 'resurrection' });
        Generics.skillExec(session, session.actor, { id: target.fetchId(), selfId: skill.fetchSelfId(), ctrl: false });
    } else {
        castScroll(session, session.actor, target, skill);
    }
}

function shouldTownRespawn(leaderSession, deadSession, now = Date.now()) {
    if (!isRescueMember(deadSession, leaderSession) || !leaderSession?.actor?.fetchIsOnline?.()) return true;
    const attempt = leaderSession.partyRevivalAttempt;
    const members = partySessions(leaderSession);
    if (attempt?.targetId === deadSession.actor.fetchId()) {
        const provider = members.find((s) => s.actor.fetchId() === attempt.providerId);
        if (isAlive(provider) && preserveCast(provider, attempt, now)) return false;
    }
    if (!members.some((s) => isAlive(s) && withinReviveApproach(s.actor, deadSession.actor))) return true;
    const background = !!leaderSession.hotBackgroundPartyId && !leaderSession.partyCompanion;
    if (background && !members.some((s) => isAlive(s) && withinReviveApproach(s.actor, deadSession.actor) && learnedResurrectionSkills(s.actor).length > 0)) return true;

    const inCombatHold = partyCombatInProgress(leaderSession, deadSession) && !combatResurrectionAllowed(leaderSession);
    const living = inCombatHold ? [] : members.filter(isAlive);
    const singleLivingCant = !inCombatHold && !background && living.length === 1 && living[0] === leaderSession && !playerCanResurrect(leaderSession);
    const attemptGrace = !inCombatHold && Boolean(
        attempt?.targetId === deadSession.actor.fetchId()
        && now - Number(attempt.startedAt || 0) < ATTEMPT_WAIT_GRACE_MS
        && living.some((s) => s.actor.fetchId() === attempt.providerId && withinReviveApproach(s.actor, deadSession.actor))
    );
    const res = addon.botPartyRevivalEvalTownRespawn(
        inCombatHold,
        deadSession.partyReviveCombatPauseStartedAt == null ? undefined : Number(deadSession.partyReviveCombatPauseStartedAt),
        Number(deadSession.partyReviveCombatPausedMs || 0),
        deadSession.deathTimerStart == null ? undefined : Number(deadSession.deathTimerStart),
        living.length > 0,
        singleLivingCant,
        attemptGrace,
        Number(now)
    );
    if (res.pauseStartedAt !== undefined) deadSession.partyReviveCombatPauseStartedAt = res.pauseStartedAt;
    else if (deadSession.partyReviveCombatPauseStartedAt) {
        deadSession.partyReviveCombatPausedMs = res.pausedMs;
        deadSession.partyReviveCombatPauseStartedAt = undefined;
    }
    return res.respawn;
}

module.exports = {
    PARTY_REVIVE_APPROACH_DISTANCE, PARTY_REVIVE_TIMEOUT_MS,
    PARTY_DEATH_FRUSTRATION_WINDOW_MS, PARTY_DEATH_WARNING_COUNT,
    partySessions, deadMembers, partyCombatInProgress, combatResurrectionAllowed,
    learnedResurrectionSkills, resurrectionSkill, noteCastStarted, playerCanResurrect,
    tick, noteCompanionDeath, shouldTownRespawn
};
