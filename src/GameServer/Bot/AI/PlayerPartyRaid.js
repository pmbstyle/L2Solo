const Safety = invoke('GameServer/Bot/AI/BotRaidSafety');
const posture = invoke('GameServer/Actor/Generics/Posture');
const Combat = invoke('GameServer/Bot/AI/PartyRaidCombat');
const State = invoke('GameServer/Bot/AI/PartyCombatState');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
const Revival = invoke('GameServer/Bot/AI/PartyRevivalService');
const RaidHealQueue = invoke('GameServer/Bot/AI/RaidHealQueue');
const PartyHeal = invoke('GameServer/Bot/AI/PartyHealPolicy');

const ratio = actor => Number(actor.fetchHp()) / Math.max(1, Number(actor.fetchMaxHp()));
const location = actor => ({ locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });

function decision(session, action, target, now) {
    session.lastDecision = { action, targetId: target?.fetchId?.() || null, at: now };
    session.roleDecision = { role: Roles.inferRole(session.actor), ...session.lastDecision, reason: action };
}

function hold(session, bot, action, target, now) {
    if (!bot.state.fetchCasts?.()) Tactics.stop(session, bot);
    Tactics.followSummon(session, bot);
    session.currentTargetId = undefined;
    bot.unselect?.();
    decision(session, action, target, now);
    return true;
}

function levelAllowed(actor, boss) {
    return !invoke('GameServer/RaidBoss/RaidCurse').isAboveRaidThreshold(actor, boss);
}

function retreat(session, bot, commander, raid, boss, now) {
    invoke('GameServer/Bot/AI/PartyPulling').cancel(commander);
    // Wait outside the encounter; keeping the boss selected cannot silently
    // start a second pull after the tank's death. No shared world HP is reset.
    const entities = Safety.raidEntities(raid).filter(Threats.alive);
    const living = invoke('GameServer/Bot/AI/ClanCommandParty').combatSessions(commander)
        .filter(member => Threats.alive(member.actor) && !Awareness.isDistantQuestCourier(member, commander));
    const safe = living.every(member => entities.every(npc =>
        Threats.distance(member.actor, npc) >= Safety.RAID_RETREAT_SAFE_DISTANCE));
    if (safe && !Safety.raidHasPartyCombat(commander, raid)) {
        commander.partyRaidPullBlockedBossId = raid.bossId;
        commander.playerRaidHit = undefined;
        Safety.clearPlayerPartyRaid(commander);
        commander.partyRevivalAttempt = null;
        for (const group of commander.commandParties?.values() || []) group.owner.partyRevivalAttempt = null;
        for (const member of living) {
            if (member === session || member.lastDecision?.action !== 'raid_retreat_tank_lost') continue;
            resumeFollowing(member, member.actor);
            decision(member, 'raid_retreat_complete', boss, now);
        }
        resumeFollowing(session, bot);
        return hold(session, bot, 'raid_retreat_complete', boss, now);
    }
    const distance = 2200;
    const threat = Threats.distance(bot, boss) < distance ? boss
        : entities.find(npc => Threats.distance(bot, npc) < distance);
    if (session.plan !== 'fleeing' || (threat && !bot.state.fetchTowards?.()
        && now - Number(session.playerRaidRetreatAt || 0) >= 1500)) {
        // The generic escape helper clears only its threat. A damage dealer
        // may still have an add selected, which is no longer a combat order.
        session.currentTargetId = undefined;
        bot.unselect?.();
        Safety.retreat(session, bot, threat || boss, { distance });
        session.playerRaidRetreatAt = now;
    }
    decision(session, 'raid_retreat_tank_lost', boss, now);
    return true;
}

function resumeFollowing(session, bot) {
    if (session.plan === 'fleeing') Tactics.stop(session, bot);
    session.plan = 'following';
    session.raidSafetyResumePlan = undefined;
    session.fleeStart = undefined;
    session.playerRaidRetreatAt = undefined;
}

function tick(session, bot, Generics, AI, now = Date.now()) {
    const owner = session?.followPlayerSession;
    const Commands = invoke('GameServer/Bot/AI/ClanCommandParty');
    const group = Commands.groupFor(session);
    const commander = group?.commander || owner;
    if (!owner?.actor || !session.partyCompanion || bot.isDead?.() || !owner.actor.fetchIsOnline?.()) return false;
    const raid = Safety.syncPlayerPartyRaid(commander, now);
    if (!raid) return false;
    const boss = Safety.raidBossByObjectId(raid.bossId);
    if (!boss || boss.isDead?.()) return false;
    if (raid.phase === 'retreat') return retreat(session, bot, commander, raid, boss, now);
    const eligible = levelAllowed(bot, boss);
    if (session.plan === 'fleeing') {
        const threat = Safety.raidEntityByObjectId(session.lastRetreatPlan?.threatId);
        if (!eligible || raid.phase !== 'combat' || !Safety.belongsToRaid(threat, raid)) return false;
        resumeFollowing(session, bot);
    }
    const allMembers = State.partySessions(owner, { includeDead: true })
        .filter(member => !Awareness.isDistantQuestCourier(member, owner));
    const combatMembers = group ? State.partySessions(commander, { includeDead: true }) : allMembers;
    const mainTank = combatMembers.find(member => Number(member.actor.fetchId()) === Number(raid.mainTankId));
    const members = allMembers.filter(member => Threats.alive(member.actor)
        && (member === owner || levelAllowed(member.actor, boss)));
    if (!eligible) {
        Tactics.stop(session, bot);
        return hold(session, bot, 'raid_level_ineligible', boss, now);
    }
    const assignedTank = group ? mainTank : members.find(member => Number(member.actor.fetchId()) === Number(raid.mainTankId));
    if (!assignedTank) return hold(session, bot, 'raid_wait_tank', boss, now);

    const plan = Safety.botClanRaidCombatPlan(commander, boss);
    Combat.preserveControlledAdds(session, bot, plan);
    if (!group) invoke('GameServer/Bot/AI/PartyPulling').beginRaid(owner, raid);
    if (!Restrictions.canUseBasicAction(bot)) return true;
    if (bot.state.fetchCasts?.() && !Restrictions.canCast(bot)) bot.attack?.abortCast?.(session, bot);
    if (bot.state.fetchCasts?.() && owner.partyRevivalAttempt?.providerId === bot.fetchId()) {
        Revival.tick(session, owner, Generics);
    }
    if (bot.state.fetchCasts?.()) return true;
    // Foreign raids preserve the existing escape rule. Field monsters already
    // attacking us are handled locally without starting a fresh farm pull.
    const incoming = Awareness.npcThreateningActor(session);
    if (incoming && Safety.isProtectedRaidEntity(incoming) && !Safety.belongsToRaid(incoming, raid)) {
        Safety.retreat(session, bot, incoming);
        return true;
    }
    const near = members.filter(member => Threats.distance(bot, member.actor) <= 1800);
    const raidTank = raid.phase === 'combat' && members.includes(assignedTank) ? assignedTank.actor : null;
    if (session.playerRaidResurrectionRecovery && ratio(bot) >= 0.65) session.playerRaidResurrectionRecovery = false;
    if (Tactics.support(session, bot, { owner, members: near, castMembers: members, threats: [], raid: true, raidTank }, Generics, now)) {
        decision(session, 'raid_support', null, now);
        return true;
    }
    // The common support selector casts only in range. Approach a wounded
    // member through native movement instead of leaving a low-HP opener stuck.
    if (Roles.inferRole(bot) === 'healer' && !Awareness.underDirectNpcAttack(session) && Restrictions.canMove(bot)) {
        const [wounded] = RaidHealQueue.targets(near, raidTank);
        const rescue = wounded && wounded === raidTank && ratio(wounded) <= PartyHeal.RAID_TANK_RESCUE_AT;
        const emergency = wounded && (rescue || PartyHeal.emergency(wounded.fetchMaxHp() - wounded.fetchHp(), wounded.fetchMaxHp()));
        const heal = wounded && invoke('GameServer/Bot/AI/BotSkillCapabilities').healSkills(bot)
            .filter(skill => Tactics.usable(bot, skill))
            .filter(skill => skill.fetchTargetKind() !== 'ally' || Tactics.alliedForHeal(bot, wounded))
            .filter(skill => !skill.fetchSemantic?.()?.hot || (rescue && RaidHealQueue.direct(skill))
                || !invoke('GameServer/Bot/AI/BotSkillIntent').equivalentActive(wounded, skill, { emergency }))
            .sort((a, b) => (rescue ? Number(RaidHealQueue.direct(b)) - Number(RaidHealQueue.direct(a))
                || RaidHealQueue.castMs(bot, a) - RaidHealQueue.castMs(bot, b) : 0)
                || Number(b.fetchPower?.() || 0) - Number(a.fetchPower?.() || 0))[0];
        const healRange = heal && (heal.fetchTargetKind() === 'friendly' ? Number(heal.fetchDistance())
            : Number(heal.fetchSemantic?.()?.radius || heal.fetchDistance() || 900));
        const approach = heal && (Threats.distance(bot, wounded) > healRange || heal.fetchTargetKind() === 'friendly'
            && invoke('GameServer/Automation').needsGeodataApproach(session, bot, wounded));
        if (approach) {
            if (bot.state.fetchTowards?.() && session.lastDecision?.action === 'raid_heal_approach'
                && session.lastDecision.targetId === wounded.fetchId()) return true;
            Tactics.stop(session, bot);
            posture(session, bot, false);
            bot.moveTo({ from: location(bot), to: location(wounded), targetActor: wounded });
            decision(session, 'raid_heal_approach', wounded, now);
            return true;
        }
    }
    if (session.playerRaidResurrectionRecovery) {
        bot.automation.replenishVitals(bot);
        return hold(session, bot, 'raid_resurrection_recovery', boss, now);
    }
    const revival = Revival.tick(session, owner, Generics);
    if (revival.handled) {
        decision(session, 'raid_resurrect', revival.target || Safety.raidEntityByObjectId(revival.targetId), now);
        return true;
    }
    if (group && Commands.handleMovement(session, bot)) return true;
    if (raid.phase === 'opening' && Combat.rechargeParty(session, bot, Generics, {
        owner, members: near, combat: false
    }, now)) {
        session.roleDecision = { role: Roles.inferRole(bot), ...session.lastDecision, reason: 'raid_recharge' };
        return true;
    }
    if (group && Commands.prepareRaid(group, session, Generics, raid.bossId, { combat: raid.phase === 'combat' })) {
        decision(session, 'raid_party_preparing', boss, now);
        return true;
    }
    if (group && raid.phase !== 'combat') return hold(session, bot, 'raid_wait_main_party', boss, now);
    if (!group && raid.phase === 'opening') {
        if (Revival.deadMembers(owner).length) return hold(session, bot, 'raid_wait_resurrection', boss, now);
        if (!Safety.isRaidOpenerReady(assignedTank.actor)) return hold(session, bot, 'raid_wait_tank_recovery', boss, now);
        if (assignedTank === owner || Roles.inferRole(assignedTank.actor) !== 'tank') {
            return hold(session, bot, 'raid_wait_player_opening', boss, now);
        }
        if (session === assignedTank && bot.state.fetchSeated?.()) {
            posture(session, bot, false);
            return hold(session, bot, 'raid_stand_before_opening', boss, now);
        }
        const origin = raid.pullOrigin;
        if (origin && members.some(member => Math.hypot(member.actor.fetchLocX() - origin.locX,
            member.actor.fetchLocY() - origin.locY) > Safety.RAID_PULL_RADIUS)) {
            if (Math.hypot(bot.fetchLocX() - origin.locX, bot.fetchLocY() - origin.locY) > Safety.RAID_PULL_RADIUS
                && !bot.state.fetchTowards?.() && Restrictions.canMove(bot)) {
                Tactics.stop(session, bot);
                posture(session, bot, false);
                bot.moveTo({ from: location(bot), to: origin });
                decision(session, 'raid_prepare_regroup', boss, now);
                return true;
            }
            if (bot.state.fetchTowards?.()) return true;
            return hold(session, bot, 'raid_wait_regroup', boss, now);
        }
        if (session === assignedTank && !bot.state.fetchTowards?.() && !bot.state.fetchHits?.()) {
            const previous = session.lastPathfinding;
            bot.moveTo?.({ from: location(bot), to: location(boss), previewOnly: true });
            if (session.lastPathfinding !== previous && session.lastPathfinding?.routeUsable === false) {
                owner.partyRaidPullBlockedBossId = raid.bossId;
                Safety.clearPlayerPartyRaid(owner);
                invoke('GameServer/Bot/AI/PartyPulling').cancel(owner);
                return hold(session, bot, 'raid_unreachable', boss, now);
            }
        }
    }
    if (incoming && !Safety.isProtectedRaidEntity(incoming) && session !== assignedTank) {
        if (!bot.state.fetchTowards?.() && !bot.state.fetchHits?.()) AI.executeCombat(session, bot, incoming, Generics, { party: true });
        return true;
    }
    Combat.tick(session, bot, Generics, AI, { owner: commander, supportOwner: owner, members, near, raidPlan: plan,
        supportAnchor: group ? members.find(s => Threats.distance(s.actor, commander.actor) <= 1800) || members[0] : undefined,
        raidTank: assignedTank, playerLeader: commander, combatBuffs: Combat.combatRaidBuffs }, now);
    session.roleDecision = { role: Roles.inferRole(bot), ...session.lastDecision, reason: session.lastDecision?.action };
    return true;
}

module.exports = { tick, levelAllowed };
