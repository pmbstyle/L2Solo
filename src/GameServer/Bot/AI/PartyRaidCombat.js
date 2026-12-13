const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const posture = invoke('GameServer/Actor/Generics/Posture');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const Tactics = invoke('GameServer/Bot/AI/BotPvpTactics');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const ClassTactics = invoke('GameServer/Bot/AI/PartyClassTactics');
const SkillCapabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities');
const Support = invoke('GameServer/Bot/AI/BotSupportPlanner');
const Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const Feedback = invoke('GameServer/Bot/AI/BotActionFeedback');
const PartyHeal = invoke('GameServer/Bot/AI/PartyHealPolicy');
const RaidHealQueue = invoke('GameServer/Bot/AI/RaidHealQueue');
const Automation = invoke('GameServer/Automation');
const Geodata = invoke('GameServer/Geodata/GeodataEngine');
const Formulas = invoke('GameServer/Formulas');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const SkillRules = invoke('GameServer/Skills/C4SkillRules');
const { castPosition, CAST_RANGE_MARGIN } = invoke('GameServer/Bot/AI/PartySupportMovement');

const RAID_ACTION_RETRY_MS = 8000;
const RAID_AGGRESSION_RETRY_MS = 5000;
const RAID_RECOVERY_BUFF_WAIT_MS = 8000;
const RAID_RECHARGE_APPROACH_RETRY_MS = 3000;
const RAID_HEALER_HOLD_RANGE = 700;
const RAID_HEALER_BUFF_MIN_MP = 0.5;
const RAID_RECHARGE_MP_RESERVE = 0.35;
const ratio = (value, max) => Number(value || 0) / Math.max(1, Number(max || 1));
const point = actor => ({ locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });
const distance = (a, b) => Math.hypot(a.locX - b.locX, a.locY - b.locY, a.locZ - b.locZ);

function mainRaidTank(members, party) {
    members = members.filter(member => !require('../../Clan/ClanRaidExpedition').helper(party, member));
    return members.find((member) => (
        Number(member.actor.fetchId?.() || 0) === Number(party?.leaderId || 0)
        && Roles.inferRole(member.actor) === 'tank'
    )) || members.find((member) => Roles.inferRole(member.actor) === 'tank') || null;
}

function raidActionKey(target, skill) {
    const effect = String(skill?.fetchSemantic?.()?.effect || '').toLowerCase();
    return `${Number(target?.fetchId?.() || 0)}:${effect || Number(skill?.fetchSelfId?.() || 0)}`;
}

function raidClaimMap(owner) {
    return owner.backgroundRaidActionClaims || (owner.backgroundRaidActionClaims = new Map());
}

function canAttemptRaidAction(owner, target, skill, now) {
    const claims = raidClaimMap(owner);
    for (const [key, until] of claims) if (Number(until) <= now) claims.delete(key);
    return Number(claims.get(raidActionKey(target, skill)) || 0) <= now;
}

function rememberRaidAction(owner, target, skill, now, retryMs = RAID_ACTION_RETRY_MS) {
    raidClaimMap(owner).set(raidActionKey(target, skill), now + retryMs);
}

function raidMinionPickup(owner, members, raidPlan, mainTank, now, playerLeader, party) {
    const Effects = invoke('GameServer/Effects/EffectStore');
    // Capability, not the inferred party role: music fighters can also have
    // Aggression. A holder remains valid while its skill is on reuse, so two
    // rescuers do not continually pull the same add away from one another.
    const holders = members.filter(member => member === mainTank
        || !require('../../Clan/ClanRaidExpedition').helper(party, member) && SkillCapabilities.aggressionSkill(member.actor));
    const holderIds = new Set(holders.map(member => member.actor.fetchId()));
    const providers = holders.filter(member => member !== mainTank && member !== playerLeader
        && !member.actor.state.fetchCasts?.()
        && Restrictions.canUseBasicAction(member.actor)
        && ClassTactics.usable(member.actor, SkillCapabilities.aggressionSkill(member.actor), 0.08));
    const targets = raidPlan.minions.filter(target => {
        if (target === raidPlan.boss || !Threats.alive(target)) return false;
        const victimId = Number(target.fetchDestId?.() || 0);
        if (holderIds.has(victimId) || !members.some(member => member.actor.fetchId() === victimId)) return false;
        const effects = Effects.impairments(target);
        // Leave safely controlled adds alone and do not pull unengaged adds.
        return !effects.disabled && !effects.rooted;
    });
    const priority = target => {
        const victim = members.find(member => member.actor.fetchId() === Number(target.fetchDestId?.()));
        const role = Roles.inferRole(victim.actor);
        return ['healer', 'buffer'].includes(role) && !Roles.isPartyMusicFighter(victim.actor) ? 0
            : ['archer', 'mage'].includes(role) ? 1 : 2;
    };
    targets.sort((a, b) => priority(a) - priority(b)
        || Number(b === raidPlan.focusMinion) - Number(a === raidPlan.focusMinion)
        || a.fetchId() - b.fetchId());
    for (const target of targets) {
        const candidates = providers.filter(member => {
            const skill = SkillCapabilities.aggressionSkill(member.actor);
            const distance = Threats.distance(member.actor, target);
            return distance <= 1800
                && (Restrictions.canMove(member.actor) || distance <= Number(skill.fetchDistance?.() || 0))
                && canAttemptRaidAction(owner, target, skill, now);
        });
        candidates.sort((a, b) => Threats.distance(a.actor, target) - Threats.distance(b.actor, target)
            || a.actor.fetchId() - b.actor.fetchId());
        if (candidates.length) return { provider: candidates[0], target,
            skill: SkillCapabilities.aggressionSkill(candidates[0].actor) };
    }
    return null;
}

function castRaidSkill(session, bot, target, skill, Generics) {
    posture(session, bot, false);
    Tactics.stop(session, bot);
    session.currentTargetId = target.fetchId();
    bot.select({ id: target.fetchId() });
    Generics.skillExec(session, bot, { id: target.fetchId(), selfId: skill.fetchSelfId(), ctrl: true });
}

function anchorCoveredForSupport(anchor, members, session, anchorHealBelow, now) {
    if (!anchor) return true;
    if (!Intent.alive(anchor)) return false;
    const hpRatio = ratio(anchor.fetchHp(), anchor.fetchMaxHp());
    if (hpRatio >= anchorHealBelow) return true;
    return hpRatio > PartyHeal.RAID_TANK_RESCUE_AT
        && RaidHealQueue.incoming(members.filter(member => member !== session), anchor, now).length > 0;
}

function isRegularRaidBuffer(actor) {
    const role = Roles.inferRole(actor);
    return role === 'healer' || (role === 'buffer' && !Roles.isPartyMusicFighter(actor));
}

function hasPendingSupportCast(member, now) {
    const pending = member.pendingSupportCast;
    if (!pending) return false;
    if (pending.expiresAt !== undefined && Number(pending.expiresAt) <= now) {
        if (!member.actor.state.fetchCasts?.()) member.pendingSupportCast = undefined;
        return false;
    }
    return true;
}

function inSupportCastRange(provider, target, skill) {
    const semantic = skill?.fetchSemantic?.() || {};
    const targetKind = skill?.fetchTargetKind?.() || semantic.target;
    if (targetKind === 'party') return Support.partyAuraCanReach(provider, target, skill);
    if (targetKind === 'ally') {
        const radius = Math.max(0, Number(semantic.radius) || 0);
        if (radius <= 0 || !provider?.fetchLocX || !target?.fetchLocX) return true;
        return Math.hypot(provider.fetchLocX() - target.fetchLocX(), provider.fetchLocY() - target.fetchLocY()) <= radius;
    }
    return Intent.inRange(provider, target, skill);
}

function combatRaidBuffs(session, owner, members, Generics, now, {
    regularProviders,
    anchor,
    anchorHealBelow,
    underAttack = false,
    underAttackIds = null,
    playerLeader = null
} = {}) {
    const raidAnchor = anchor === undefined
        ? (members.find(s => Roles.inferRole(s.actor) === 'tank')?.actor || owner?.actor || null)
        : anchor;
    const healBelow = anchorHealBelow ?? (raidAnchor && Roles.inferRole(raidAnchor) === 'tank'
        ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW);
    const isUnderAttack = s => underAttackIds
        ? underAttackIds.has(Number(s.actor.fetchId?.() || 0))
        : (s === session && underAttack);
    const eligibleHealer = s => ratio(s.actor.fetchMp(), s.actor.fetchMaxMp()) >= RAID_HEALER_BUFF_MIN_MP
        && !isUnderAttack(s)
        && anchorCoveredForSupport(raidAnchor, members, s, healBelow, now);
    const recoverySupportMembers = regularProviders ?? members.filter(s => {
        if (s === playerLeader) return false;
        const role = Roles.inferRole(s.actor);
        if (role === 'tank') return false;
        if (role === 'healer') return ratio(s.actor.fetchMp(), s.actor.fetchMaxMp()) >= RAID_HEALER_BUFF_MIN_MP;
        return true;
    });
    const supportMembers = regularProviders ?? recoverySupportMembers.filter(s =>
        Roles.inferRole(s.actor) !== 'healer' || eligibleHealer(s));
    const recoveryOptions = { raidRecovery: true, allowAttackInterrupt: true, castInPlace: Boolean(regularProviders) };
    for (const member of members.filter(s => s.hotRaidNeedsRebuff)) {
        member.hotRaidRebuffUntil ||= now + RAID_RECOVERY_BUFF_WAIT_MS;
        if (now >= member.hotRaidRebuffUntil || !Support.hasPendingAction(
            [{ actor: member.actor }], recoverySupportMembers.map(s => s.actor), recoveryOptions)) {
            member.hotRaidNeedsRebuff = false;
            member.hotRaidRebuffUntil = undefined;
        }
    }
    const recovering = members.filter(s => s.hotRaidNeedsRebuff);
    const readyProviders = list => list.filter(s => !s.actor.state.fetchCasts?.() && !hasPendingSupportCast(s, now)
        && Restrictions.canCast(s.actor)).map(s => s.actor);
    const providers = readyProviders(supportMembers);
    const recipient = member => ({ actor: member.actor, leader: member === owner });
    let action = recovering.length && Support.nextPartyAction(recovering.map(recipient), providers, recoveryOptions);
    if (!action && (regularProviders || !recovering.length)) {
        if (regularProviders) {
            action = Support.nextPartyAction(members.map(recipient), providers,
                { preferGroupBuffs: true, allowAttackInterrupt: true, castInPlace: true });
        } else if (isRegularRaidBuffer(session.actor)) {
            const regularReady = readyProviders(supportMembers.filter(s => isRegularRaidBuffer(s.actor)));
            if (regularReady.includes(session.actor)) {
                action = Support.nextPartyAction(members.map(recipient), regularReady,
                    { preferGroupBuffs: true, allowAttackInterrupt: true, castInPlace: true });
            }
        } else {
            const musicProviders = readyProviders(supportMembers.filter(s => Roles.inferRole(s.actor) !== 'healer'));
            action = Support.nextPartyAction(members.map(recipient), musicProviders,
                { musicOnly: true, allowAttackInterrupt: true });
        }
    }
    if (!action || action.provider !== session.actor) return false;
    // Battle rebuffs never drag a provider through the encounter to reach an
    // outlying recipient. Other members keep their native attack cycles.
    if (!inSupportCastRange(session.actor, action.target, action.skill)) return false;
    if (session.actor.state.fetchSeated?.() || session.actor.state.fetchAnimated?.()) {
        posture(session, session.actor, false);
        return true;
    }
    Tactics.stop(session, session.actor);
    posture(session, session.actor, false);
    Support.queueSupportCast(session, action);
    Generics.skillExec(session, session.actor, { id: action.target.fetchId(), selfId: action.skill.fetchSelfId(), ctrl: false });
    session.lastDecision = { action: 'raid_rebuff', skillId: action.skill.fetchSelfId(), targetId: action.target.fetchId(), at: now };
    return true;
}

function preserveControlledAdds(session, bot, raidPlan) {
    if (raidPlan.minions.length <= 1) return;
    const Effects = invoke('GameServer/Effects/EffectStore');
    if ([bot.summon, bot.pet].some(pet => pet && raidPlan.minions.some(add =>
        Number(pet.attackTargetId) === Number(add.fetchId()) && Effects.impairments(add).disabled))) {
        Tactics.followSummon(session, bot);
    }
}

function raidHealingRange(bot) {
    return Math.min(RAID_HEALER_HOLD_RANGE, SkillCapabilities.healSkill(bot)?.fetchDistance() || RAID_HEALER_HOLD_RANGE);
}

function rechargeParty(session, bot, Generics, { owner, members, anchor, anchorHealBelow = PartyHeal.HEAL_BELOW,
    partyId = null, underAttack, combat = true }, now) {
    const skill = SkillCapabilities.manaRechargeSkill(bot);
    if (!skill || skill.fetchTargetKind() !== 'friendly' || !Intent.usable(bot, skill, RAID_RECHARGE_MP_RESERVE)) return false;
    const anchorReady = () => Intent.alive(anchor) && ratio(anchor.fetchHp(), anchor.fetchMaxHp()) >= anchorHealBelow;
    if (combat && anchor && !anchorCoveredForSupport(anchor, members, session, anchorHealBelow, now)) return false;

    const skillId = skill.fetchSelfId();
    const semantic = skill.fetchSemantic();
    const restoresMana = actor => semantic.skillType !== SkillRules.MANA_RECHARGE || Formulas.calcManaRechargeAmount({
        power: semantic.manaPower ?? skill.fetchPower(), gainMp: EffectStats.add(actor, 'gainMp'),
        casterLevel: bot.fetchLevel?.(), targetLevel: actor.fetchLevel?.()
    }) > 0;
    const pending = new Set(members.filter(member => member.actor.state?.fetchCasts?.())
        .map(member => member.actor.attack?.activeCast)
        .filter(cast => cast?.skill?.fetchSelfId() === skillId).map(cast => cast.target));
    const candidates = members.map(member => member.actor)
        .filter(actor => actor !== bot && Intent.alive(actor) && !pending.has(actor) && !Feedback.blocked(bot, actor, skill))
        .map(actor => ({ actor, role: Roles.inferRole(actor), mp: ratio(actor.fetchMp(), actor.fetchMaxMp()) }))
        .filter(({ role, mp }) => role === 'healer' ? mp < 0.2 : combat && Roles.isRanged(role) && mp < 0.5)
        .filter(({ actor }) => restoresMana(actor))
        .sort((a, b) => Number(b.role === 'healer') - Number(a.role === 'healer') || a.mp - b.mp
            || a.actor.fetchId() - b.actor.fetchId());

    const canCastHere = actor => Intent.inRange(bot, actor, skill) && !Automation.needsGeodataApproach(session, bot, actor);
    const inRange = candidates.find(({ actor }) => canAttemptRaidAction(owner, actor, skill, now) && canCastHere(actor));
    if (inRange) {
        if (bot.state.fetchSeated?.() || bot.state.fetchAnimated?.()) {
            posture(session, bot, false);
            return true;
        }
        const targetId = inRange.actor.fetchId();
        Tactics.stop(session, bot);
        posture(session, bot, false);
        // Cover the asynchronous target lookup until the native cast becomes active.
        rememberRaidAction(owner, inRange.actor, skill, now, 1000);
        Generics.skillExec(session, bot, { id: targetId, selfId: skillId, ctrl: false });
        session.lastDecision = { action: 'raid_recharge', targetId, skillId, partyId, at: now };
        return true;
    }

    if (!combat || !candidates.length || !anchorReady() || underAttack || !Restrictions.canMove(bot)
        || invoke('GameServer/Bot/AI/PartyAwareness').underDirectNpcAttack(session)) return false;
    if (session.pendingPathRequest || bot.state.fetchTowards?.()) return session.lastDecision?.action === 'raid_recharge_approach';
    if (now - (session.lastRaidRechargeApproachAt ?? -Infinity) < RAID_RECHARGE_APPROACH_RETRY_MS) return false;

    const from = point(bot), anchorPoint = point(anchor);
    const range = Math.max(0, Number(skill.fetchDistance()) - CAST_RANGE_MARGIN);
    const healRange = raidHealingRange(bot);
    for (const { actor } of candidates) {
        if (canCastHere(actor)) continue;
        const target = point(actor);
        // Reach the casting edge without giving up healing range of the main tank or local party anchor.
        const to = [castPosition(from, target, range), castPosition(anchorPoint, target, range), target]
            .find(goal => distance(goal, anchorPoint) <= healRange && distance(goal, from) > 0
                && Geodata.canWalkStraight(goal.locX, goal.locY, goal.locZ, target.locX, target.locY, target.locZ));
        if (!to) continue;
        const routeGuard = (route, { complete }) => {
            if (!anchorReady()) return false;
            const center = point(anchor);
            const limit = Math.max(healRange, distance(point(bot), center));
            return (!complete || route.length > 0 && distance(route.at(-1), center) <= healRange)
                && route.every(waypoint => distance(waypoint, center) <= limit);
        };
        Tactics.stop(session, bot);
        posture(session, bot, false);
        bot.moveTo({ from, to, routeGuard });
        session.lastRaidRechargeApproachAt = now;
        session.lastDecision = { action: 'raid_recharge_approach', targetId: actor.fetchId(), skillId, partyId, at: now };
        return true;
    }
    return false;
}

function tick(session, bot, Generics, AI, context, now = Date.now()) {
    const { owner, supportOwner = owner, members, near = members, supportMembers = near, raidPlan, raidTank,
        partyId = null, playerLeader = null, combatBuffs, party, supportAnchor = raidTank } = context;
    const Awareness = invoke('GameServer/Bot/AI/PartyAwareness');
    preserveControlledAdds(session, bot, raidPlan);
    if (!Restrictions.canUseBasicAction(bot)) return true;
    if (bot.state.fetchCasts?.() && !Restrictions.canCast(bot)) bot.attack?.abortCast?.(session, bot);
    if (bot.state.fetchCasts?.()) return true;
    const role = Roles.inferRole(bot);
    let combatTarget = raidPlan.boss;
    const isRaidTank = session === raidTank;
    const bossHeldByTank = !!raidTank && Threats.alive(raidTank.actor) && Number(raidPlan.boss.fetchDestId?.()) === Number(raidTank.actor.fetchId());
    if (bossHeldByTank) owner.raidOpenedBossId = raidPlan.boss.fetchId();
    const liveRaidNpcs = [raidPlan.boss, ...raidPlan.minions].filter(Threats.alive);
    const underAttackIds = new Set(liveRaidNpcs.map(npc => Number(npc.fetchDestId?.() || 0)).filter(Boolean));
    const attackers = liveRaidNpcs.filter(npc => Number(npc.fetchDestId?.()) === Number(bot.fetchId()));
    const defense = attackers.length ? ClassTactics.selfAction(bot, {
        role, activeMobs: attackers.length, raidBoss: true, target: attackers[0]
    }) : null;
    if (defense) {
        castRaidSkill(session, bot, bot, defense.skill, Generics);
        session.lastDecision = { action: 'raid_defense', skillId: defense.skill.fetchSelfId(),
            targetId: bot.fetchId(), partyId, at: now };
        return true;
    }
    if (!isRaidTank) {
        const pickup = raidMinionPickup(owner, members, raidPlan, raidTank, now, playerLeader, party);
        if (pickup?.provider === session) {
            rememberRaidAction(owner, pickup.target, pickup.skill, now, RAID_AGGRESSION_RETRY_MS);
            castRaidSkill(session, bot, pickup.target, pickup.skill, Generics);
            session.lastDecision = { action: 'raid_taunt_add', targetId: pickup.target.fetchId(),
                skillId: pickup.skill.fetchSelfId(), partyId, at: now };
            return true;
        }
    }
    if (!isRaidTank && !bossHeldByTank && (owner.raidOpenedBossId !== raidPlan.boss.fetchId()
        || Number(raidPlan.boss.fetchDestId?.()) === Number(bot.fetchId()))) {
        if (!playerLeader && !attackers.length && rechargeParty(session, bot, Generics, {
            owner: supportOwner, members: supportMembers, partyId, combat: false
        }, now)) return true;
        Tactics.stop(session, bot);
        Tactics.followSummon(session, bot);
        session.currentTargetId = undefined;
        bot.unselect?.();
        session.lastDecision = { action: 'raid_wait_tank', targetId: raidPlan.boss.fetchId(),
            partyId, at: now };
        return true;
    }

    const buffAnchor = supportMembers.includes(supportAnchor) ? supportAnchor : supportOwner;
    let anchor = null;
    if (!isRaidTank) {
        anchor = buffAnchor;
        if (anchor === session) {
            anchor = supportMembers.find(member => member !== session && Intent.alive(member.actor)
                && Threats.distance(bot, member.actor) <= RAID_HEALER_HOLD_RANGE);
        }
    }
    if (!isRaidTank && combatBuffs?.(session, supportOwner, near, Generics, now, {
        anchor: buffAnchor?.actor || null,
        anchorHealBelow: buffAnchor === raidTank ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW,
        underAttack: attackers.length > 0,
        underAttackIds,
        playerLeader
    })) return true;
    if (!isRaidTank && session.hotRaidNeedsRebuff) {
        Tactics.stop(session, bot);
        session.currentTargetId = undefined;
        bot.unselect?.();
        session.lastDecision = { action: 'raid_wait_minimal_rebuff', until: session.hotRaidRebuffUntil,
            partyId, at: now };
        return true;
    }
    if (!isRaidTank) {
        if (rechargeParty(session, bot, Generics, {
            owner: supportOwner, members: supportMembers, partyId, anchor: anchor?.actor,
            anchorHealBelow: anchor === raidTank && SkillCapabilities.healSkills(bot).length
                ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW,
            underAttack: attackers.length > 0
        }, now)) return true;
    }
    combatTarget = isRaidTank
        ? raidPlan.boss
        : (raidPlan.focusMinion || raidPlan.boss);

    if (isRaidTank && Number(raidPlan.boss.fetchDestId?.() || 0) !== Number(bot.fetchId())) {
        const aggression = SkillCapabilities.aggressionSkill(bot);
        if (aggression && ClassTactics.usable(bot, aggression, 0.08)
            && canAttemptRaidAction(owner, raidPlan.boss, aggression, now)) {
            rememberRaidAction(owner, raidPlan.boss, aggression, now, RAID_AGGRESSION_RETRY_MS);
            castRaidSkill(session, bot, raidPlan.boss, aggression, Generics);
            session.lastDecision = { action: 'raid_taunt_boss', targetId: raidPlan.boss.fetchId(),
                skillId: aggression.fetchSelfId(), partyId, at: now };
            return true;
        }
    }

    const canAttempt = (raidTarget, skill) => canAttemptRaidAction(owner, raidTarget, skill, now)
        && (role !== 'healer' || Threats.distance(bot, raidTarget) <= Number(skill.fetchDistance?.() || 0));
    // Silence/magic mute must not strand melee support classes in a loop
    // of rejected control and debuff casts. Sword Singers and Bladedancers
    // are physical fighters after their party music is applied, so when
    // casting is unavailable they must fall through to executeCombat and
    // use their weapon normally.
    if (!isRaidTank && Restrictions.canCast(bot)) {
        const control = ClassTactics.supportCrowdControl(bot, raidPlan.minions, {
            raid: true,
            primaryTargetId: raidPlan.focusMinion?.fetchId?.() || null,
            canAttempt
        });
        if (control) {
            rememberRaidAction(owner, control.target, control.skill, now);
            castRaidSkill(session, bot, control.target, control.skill, Generics);
            session.lastDecision = { action: 'raid_control_add', targetId: control.target.fetchId(),
                skillId: control.skill.fetchSelfId(), partyId, at: now };
            return true;
        }
        const debuff = ClassTactics.raidDebuffAction(bot,
            [raidPlan.boss, raidPlan.focusMinion].filter(Boolean), {
                primaryTargetId: raidPlan.boss.fetchId(),
                canAttempt
            });
        if (debuff) {
            rememberRaidAction(owner, debuff.target, debuff.skill, now);
            castRaidSkill(session, bot, debuff.target, debuff.skill, Generics);
            session.lastDecision = { action: 'raid_debuff', targetId: debuff.target.fetchId(),
                skillId: debuff.skill.fetchSelfId(), partyId, at: now };
            return true;
        }
    }
    // Support adapters already attempted healing/resurrection. Full MP or an
    // unsafe sitting position must never turn the healer into a damage slot.
    if (role === 'healer') {
        if (bot.state.fetchHits?.()) Tactics.stop(session, bot);
        if (session.currentTargetId || bot.fetchDestId?.()) bot.unselect?.();
        session.currentTargetId = undefined;
        Tactics.followSummon(session, bot);
        const anchorHealBelow = supportAnchor === raidTank ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW;
        const woundedAnchor = supportAnchor && supportMembers.includes(supportAnchor)
            && ratio(supportAnchor.actor.fetchHp(), supportAnchor.actor.fetchMaxHp()) < anchorHealBelow;
        const holdRange = woundedAnchor ? raidHealingRange(bot) : RAID_HEALER_HOLD_RANGE;
        const needsHealRoute = woundedAnchor && SkillCapabilities.healSkills(bot)
            .some(skill => skill.fetchTargetKind() === 'friendly' && Tactics.usable(bot, skill))
            && Automation.needsGeodataApproach(session, bot, supportAnchor.actor);
        if (supportAnchor && (Threats.distance(bot, supportAnchor.actor) > holdRange || needsHealRoute) && Restrictions.canMove(bot)) {
            posture(session, bot, false);
            if (!bot.state.fetchTowards?.()) {
                Tactics.stop(session, bot);
                bot.moveTo({ from: point(bot), to: point(supportAnchor.actor), targetActor: supportAnchor.actor });
            }
            session.lastDecision = { action: 'raid_heal_approach', targetId: supportAnchor.actor.fetchId(), partyId, at: now };
            return true;
        }
        // Regenerate seated only in a safe support position. Hysteresis avoids
        // repeated stand/sit packets near full MP; preserve an active heal route.
        if (!woundedAnchor && !attackers.length && !Awareness.underDirectNpcAttack(session)
            && !bot.state.fetchTowards?.() && near.every(s => Threats.distance(bot, s.actor) <= 900)
            && ratio(bot.fetchMp(), bot.fetchMaxMp()) < (bot.state.fetchSeated() ? 0.98 : 0.9)) {
            if (!bot.state.fetchSeated()) {
                Tactics.stop(session, bot);
                posture(session, bot, true);
            }
            bot.automation.replenishVitals(bot);
            session.lastDecision = { action: 'raid_healer_recovery', partyId, at: now };
        } else {
            posture(session, bot, false);
            session.lastDecision = { action: 'raid_healer_ready', partyId, at: now };
        }
        return true;
    }
    posture(session, bot, false);
    if (session.currentTargetId !== combatTarget.fetchId()) {
        Tactics.stop(session, bot);
        session.currentTargetId = combatTarget.fetchId();
        bot.select({ id: combatTarget.fetchId() });
    }
    session.lastDecision = { action: session === raidTank ? 'raid_hold_boss'
        : combatTarget === raidPlan.boss ? 'raid_damage_boss' : 'raid_focus_add',
        targetId: combatTarget.fetchId(), partyId, at: now };
    // Attack.meleeHit owns the whole native weapon cycle and repeats it when
    // the cycle completes. Re-dispatching attackExec from every bot AI tick
    // stacks parallel hit timers and floods nearby clients with shot-charge
    // and attack packets. Movement and casts likewise already own their
    // completion callbacks; wait for that action slot before choosing another
    // ordinary combat action.
    if (bot.state.fetchTowards?.() || bot.state.fetchHits?.() || bot.state.fetchCasts?.()) {
        return true;
    }
    AI.executeCombat(session, bot, combatTarget, Generics, {
        party: true,
        playerPartyRaidLeaderSession: playerLeader,
        autonomousClanRaid: !playerLeader
    });
    return true;
}

module.exports = { mainRaidTank, combatRaidBuffs, preserveControlledAdds, rechargeParty, tick };
