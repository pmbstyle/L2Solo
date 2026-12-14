const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPartyRaidCombatMainTank', 'botPartyRaidCombatActionKey', 'botPartyRaidCombatMinionPickup',
    'botPartyRaidCombatAnchorCovered', 'botPartyRaidCombatInAllyRange', 'botPartyRaidCombatEvalBuffs',
    'botPartyRaidCombatHealingRange', 'botPartyRaidCombatRankRecharge', 'botPartyRaidCombatRechargeApproachGoals',
    'botPartyRaidCombatRechargeRouteGuard', 'botPartyRaidCombatTickPhase', 'botPartyRaidCombatTickHealer'
])();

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
const { CAST_RANGE_MARGIN } = invoke('GameServer/Bot/AI/PartySupportMovement');

const RAID_ACTION_RETRY_MS = 8000;
const RAID_AGGRESSION_RETRY_MS = 5000;
const RAID_RECHARGE_APPROACH_RETRY_MS = 3000;
const RAID_HEALER_HOLD_RANGE = 700;
const RAID_RECHARGE_MP_RESERVE = 0.35;

const ratio = (value, max) => Number(value || 0) / Math.max(1, Number(max || 1));
const num = (v) => { const n = Number(v); return Number.isFinite(n) ? n : 0; };
const pt3 = (p) => ({ locX: num(p?.fetchLocX?.() ?? p?.locX), locY: num(p?.fetchLocY?.() ?? p?.locY), locZ: num(p?.fetchLocZ?.() ?? p?.locZ) });

function mainRaidTank(members, party) {
    const Expedition = require('../../Clan/ClanRaidExpedition');
    const idx = addon.botPartyRaidCombatMainTank(Number(party?.leaderId || 0), members.map((m) => ({
        actorId: Number(m.actor.fetchId?.() || 0), role: String(Roles.inferRole(m.actor) || ''), isHelper: Boolean(Expedition.helper(party, m))
    })));
    return idx != null ? members[idx] : null;
}

const raidActionKey = (target, skill) => addon.botPartyRaidCombatActionKey(
    Number(target?.fetchId?.() || 0), String(skill?.fetchSemantic?.()?.effect || ''), Number(skill?.fetchSelfId?.() || 0));

const raidClaimMap = (owner) => owner.backgroundRaidActionClaims || (owner.backgroundRaidActionClaims = new Map());
const pruneClaims = (claims, now) => { for (const [key, until] of claims) if (Number(until) <= now) claims.delete(key); };

function canAttemptRaidAction(owner, target, skill, now) {
    const claims = raidClaimMap(owner);
    pruneClaims(claims, now);
    return Number(claims.get(raidActionKey(target, skill)) || 0) <= now;
}

const rememberRaidAction = (owner, target, skill, now, retryMs = RAID_ACTION_RETRY_MS) =>
    raidClaimMap(owner).set(raidActionKey(target, skill), now + retryMs);

function raidMinionPickup(owner, members, raidPlan, mainTank, now, playerLeader, party) {
    if (!raidPlan.minions.length) return null;
    const Effects = invoke('GameServer/Effects/EffectStore');
    const Expedition = require('../../Clan/ClanRaidExpedition');
    const claims = raidClaimMap(owner);
    const res = addon.botPartyRaidCombatMinionPickup(now, members.map((m) => {
        const isHelper = Boolean(Expedition.helper(party, m));
        const agg = m === mainTank || isHelper ? null : SkillCapabilities.aggressionSkill(m.actor);
        return {
            actorId: Number(m.actor.fetchId()), role: String(Roles.inferRole(m.actor) || ''),
            isMusicFighter: Boolean(Roles.isPartyMusicFighter(m.actor)), isMainTank: m === mainTank,
            isPlayerLeader: m === playerLeader, isHelper, casts: Boolean(m.actor.state.fetchCasts?.()),
            canUseBasicAction: Boolean(Restrictions.canUseBasicAction(m.actor)), canMove: Boolean(Restrictions.canMove(m.actor)),
            hasAggression: Boolean(agg), aggressionUsable: Boolean(agg && ClassTactics.usable(m.actor, agg, 0.08)),
            aggressionDistance: Number(agg?.fetchDistance?.() || 0), aggressionEffect: String(agg?.fetchSemantic?.()?.effect || ''),
            aggressionSkillId: Number(agg?.fetchSelfId?.() || 0), ...pt3(m.actor)
        };
    }), raidPlan.minions.map((t) => {
        const alive = Boolean(Threats.alive(t));
        const eff = alive ? Effects.impairments(t) : {};
        return {
            id: Number(t.fetchId()), isBoss: t === raidPlan.boss, alive, destId: Number(t.fetchDestId?.() || 0),
            disabled: Boolean(eff.disabled), rooted: Boolean(eff.rooted), isFocusMinion: t === raidPlan.focusMinion, ...pt3(t)
        };
    }), Array.from(claims, ([key, until]) => ({ key: String(key), until: Number(until) })));
    if (res.pruneClaims) pruneClaims(claims, now);
    if (res.memberIndex === undefined || res.targetIndex === undefined) return null;
    const provider = members[res.memberIndex];
    return { provider, target: raidPlan.minions[res.targetIndex], skill: SkillCapabilities.aggressionSkill(provider.actor) };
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
    const alive = Boolean(Intent.alive(anchor));
    const hp = alive ? Number(anchor.fetchHp()) : 0, maxHp = alive ? Number(anchor.fetchMaxHp()) : 1;
    const hpRatio = ratio(hp, maxHp);
    const hasIncoming = alive && hpRatio < anchorHealBelow && hpRatio > PartyHeal.RAID_TANK_RESCUE_AT
        && RaidHealQueue.incoming(members.filter((m) => m !== session), anchor, now).length > 0;
    return addon.botPartyRaidCombatAnchorCovered(true, alive, hp, maxHp, anchorHealBelow, PartyHeal.RAID_TANK_RESCUE_AT, Boolean(hasIncoming));
}

const isRegularRaidBuffer = (actor) => { const r = Roles.inferRole(actor); return r === 'healer' || (r === 'buffer' && !Roles.isPartyMusicFighter(actor)); };

function inSupportCastRange(provider, target, skill) {
    const semantic = skill?.fetchSemantic?.() || {};
    const targetKind = skill?.fetchTargetKind?.() || semantic.target;
    if (targetKind === 'party') return Support.partyAuraCanReach(provider, target, skill);
    if (targetKind === 'ally') {
        const hasLocs = Boolean(provider?.fetchLocX && target?.fetchLocX);
        return addon.botPartyRaidCombatInAllyRange(Number(semantic.radius || 0), hasLocs,
            hasLocs ? Number(provider.fetchLocX()) : 0, hasLocs ? Number(provider.fetchLocY()) : 0,
            hasLocs ? Number(target.fetchLocX()) : 0, hasLocs ? Number(target.fetchLocY()) : 0);
    }
    return Intent.inRange(provider, target, skill);
}

function combatRaidBuffs(session, owner, members, Generics, now, {
    regularProviders, anchor, anchorHealBelow, underAttack = false, underAttackIds = null, playerLeader = null
} = {}) {
    const raidAnchor = anchor === undefined ? (members.find((s) => Roles.inferRole(s.actor) === 'tank')?.actor || owner?.actor || null) : anchor;
    const anchorRole = raidAnchor ? String(Roles.inferRole(raidAnchor) || '') : '';
    const anchorAlive = Boolean(raidAnchor && Intent.alive(raidAnchor));
    const anchorHp = anchorAlive ? Number(raidAnchor.fetchHp()) : 0;
    const anchorMaxHp = anchorAlive ? Number(raidAnchor.fetchMaxHp()) : 1;
    const healBelowGuess = anchorHealBelow ?? (raidAnchor && anchorRole === 'tank' ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW);
    const needsRescue = !regularProviders && anchorAlive && ratio(anchorHp, anchorMaxHp) < healBelowGuess && ratio(anchorHp, anchorMaxHp) > PartyHeal.RAID_TANK_RESCUE_AT;
    const list = regularProviders ?? members;
    const sessionIdx = list.indexOf(session);
    const plan = addon.botPartyRaidCombatEvalBuffs(now, Boolean(regularProviders), Boolean(raidAnchor), anchorRole, anchorAlive,
        anchorHp, anchorMaxHp, anchorHealBelow ?? undefined, PartyHeal.RAID_TANK_HEAL_BELOW, PartyHeal.HEAL_BELOW,
        PartyHeal.RAID_TANK_RESCUE_AT, sessionIdx >= 0 ? sessionIdx : undefined, Boolean(underAttack), Boolean(underAttackIds),
        list.map((s) => {
            const role = String(Roles.inferRole(s.actor) || '');
            const mp = Number(s.actor.fetchMp()), maxMp = Number(s.actor.fetchMaxMp());
            const underAtk = underAttackIds ? underAttackIds.has(Number(s.actor.fetchId?.() || 0)) : (s === session && underAttack);
            const p = s.pendingSupportCast;
            return {
                role, isMusicFighter: Boolean(Roles.isPartyMusicFighter(s.actor)),
                isPlayerLeader: s === playerLeader, mp, maxMp, casts: Boolean(s.actor.state.fetchCasts?.()),
                hasPendingSupport: Boolean(p), pendingHasExpiresAt: p?.expiresAt !== undefined, pendingExpiresAt: Number(p?.expiresAt || 0),
                canCast: Boolean(Restrictions.canCast(s.actor)), underAttackById: Boolean(underAtk),
                anchorHasIncomingHeal: needsRescue && role === 'healer' && !underAtk && ratio(mp, maxMp) >= 0.5
                    ? RaidHealQueue.incoming(members.filter((m) => m !== s), raidAnchor, now).length > 0 : false
            };
        }));

    for (const i of plan.clearPendingIndices) list[i].pendingSupportCast = undefined;
    const recoverySupportActors = plan.recoverySupportIndices.map((i) => list[i].actor);
    const recoveryOptions = { raidRecovery: true, allowAttackInterrupt: true, castInPlace: Boolean(regularProviders) };
    for (const member of members.filter((s) => s.hotRaidNeedsRebuff)) {
        member.hotRaidRebuffUntil ||= now + 8000;
        if (now >= member.hotRaidRebuffUntil || !Support.hasPendingAction([{ actor: member.actor }], recoverySupportActors, recoveryOptions)) {
            member.hotRaidNeedsRebuff = false;
            member.hotRaidRebuffUntil = undefined;
        }
    }

    const recovering = members.filter((s) => s.hotRaidNeedsRebuff);
    const providers = plan.readyProviderIndices.map((i) => list[i].actor);
    const recipient = (member) => ({ actor: member.actor, leader: member === owner });
    let action = recovering.length && Support.nextPartyAction(recovering.map(recipient), providers, recoveryOptions);
    if (!action && (regularProviders || !recovering.length)) {
        if (regularProviders) {
            action = Support.nextPartyAction(members.map(recipient), providers, { preferGroupBuffs: true, allowAttackInterrupt: true, castInPlace: true });
        } else if (isRegularRaidBuffer(session.actor)) {
            const regularReady = plan.regularReadyIndices.map((i) => list[i].actor);
            if (regularReady.includes(session.actor)) {
                action = Support.nextPartyAction(members.map(recipient), regularReady, { preferGroupBuffs: true, allowAttackInterrupt: true, castInPlace: true });
            }
        } else {
            action = Support.nextPartyAction(members.map(recipient), plan.musicReadyIndices.map((i) => list[i].actor),
                { musicOnly: true, allowAttackInterrupt: true });
        }
    }
    if (!action || action.provider !== session.actor || !inSupportCastRange(session.actor, action.target, action.skill)) return false;
    if (session.actor.state.fetchSeated?.() || session.actor.state.fetchAnimated?.()) { posture(session, session.actor, false); return true; }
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
    if ([bot.summon, bot.pet].some((pet) => pet && raidPlan.minions.some((add) =>
        Number(pet.attackTargetId) === Number(add.fetchId()) && Effects.impairments(add).disabled))) {
        Tactics.followSummon(session, bot);
    }
}

const raidHealingRange = (bot) => addon.botPartyRaidCombatHealingRange(Number(SkillCapabilities.healSkill(bot)?.fetchDistance() || 0));

function rechargeParty(session, bot, Generics, { owner, members, anchor, anchorHealBelow = PartyHeal.HEAL_BELOW,
    partyId = null, underAttack, combat = true }, now) {
    const skill = SkillCapabilities.manaRechargeSkill(bot);
    if (!skill || skill.fetchTargetKind() !== 'friendly' || !Intent.usable(bot, skill, RAID_RECHARGE_MP_RESERVE)) return false;
    const anchorReady = () => Intent.alive(anchor) && ratio(anchor.fetchHp(), anchor.fetchMaxHp()) >= anchorHealBelow;
    if (combat && anchor && !anchorCoveredForSupport(anchor, members, session, anchorHealBelow, now)) return false;

    const skillId = skill.fetchSelfId(), semantic = skill.fetchSemantic();
    const restoresMana = (actor) => semantic.skillType !== SkillRules.MANA_RECHARGE || Formulas.calcManaRechargeAmount({
        power: semantic.manaPower ?? skill.fetchPower(), gainMp: EffectStats.add(actor, 'gainMp'),
        casterLevel: bot.fetchLevel?.(), targetLevel: actor.fetchLevel?.()
    }) > 0;
    const pending = new Set(members.filter((m) => m.actor.state?.fetchCasts?.()).map((m) => m.actor.attack?.activeCast)
        .filter((cast) => cast?.skill?.fetchSelfId() === skillId).map((cast) => cast.target));
    const actors = members.map((m) => m.actor);
    const candidates = addon.botPartyRaidCombatRankRecharge(Boolean(combat), actors.map((actor) => {
        const role = Roles.inferRole(actor);
        return {
            actorId: Number(actor.fetchId()), role: String(role || ''), isRanged: Boolean(Roles.isRanged(role)),
            mp: Number(actor.fetchMp()), maxMp: Number(actor.fetchMaxMp()),
            excluded: actor === bot || !Intent.alive(actor) || pending.has(actor) || Boolean(Feedback.blocked(bot, actor, skill))
        };
    })).map((i) => ({ actor: actors[i] })).filter(({ actor }) => restoresMana(actor));
    const canCastHere = (actor) => Intent.inRange(bot, actor, skill) && !Automation.needsGeodataApproach(session, bot, actor);
    const inRange = candidates.find(({ actor }) => canAttemptRaidAction(owner, actor, skill, now) && canCastHere(actor));
    if (inRange) {
        if (bot.state.fetchSeated?.() || bot.state.fetchAnimated?.()) { posture(session, bot, false); return true; }
        const targetId = inRange.actor.fetchId();
        Tactics.stop(session, bot);
        posture(session, bot, false);
        rememberRaidAction(owner, inRange.actor, skill, now, 1000);
        Generics.skillExec(session, bot, { id: targetId, selfId: skillId, ctrl: false });
        session.lastDecision = { action: 'raid_recharge', targetId, skillId, partyId, at: now };
        return true;
    }
    if (!combat || !candidates.length || !anchorReady() || underAttack || !Restrictions.canMove(bot)
        || invoke('GameServer/Bot/AI/PartyAwareness').underDirectNpcAttack(session)) return false;
    if (session.pendingPathRequest || bot.state.fetchTowards?.()) return session.lastDecision?.action === 'raid_recharge_approach';
    if (now - (session.lastRaidRechargeApproachAt ?? -Infinity) < RAID_RECHARGE_APPROACH_RETRY_MS) return false;

    const from = pt3(bot), anchorPoint = pt3(anchor), healRange = raidHealingRange(bot);
    for (const { actor } of candidates) {
        if (canCastHere(actor)) continue;
        const target = pt3(actor);
        const to = addon.botPartyRaidCombatRechargeApproachGoals(from, anchorPoint, target, Number(skill.fetchDistance()), healRange, CAST_RANGE_MARGIN)
            .find((g) => Geodata.canWalkStraight(g.locX, g.locY, g.locZ, target.locX, target.locY, target.locZ));
        if (!to) continue;
        Tactics.stop(session, bot);
        posture(session, bot, false);
        bot.moveTo({ from, to, routeGuard: (route, { complete }) =>
            addon.botPartyRaidCombatRechargeRouteGuard(anchorReady(), pt3(anchor), pt3(bot), healRange, Boolean(complete),
                (Array.isArray(route) ? route : []).map(pt3)) });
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
    const role = Roles.inferRole(bot), isRaidTank = session === raidTank;
    const phase = addon.botPartyRaidCombatTickPhase(isRaidTank, Boolean(raidTank && Threats.alive(raidTank.actor)),
        Number(raidPlan.boss.fetchDestId?.() || 0), raidTank ? Number(raidTank.actor.fetchId()) : NaN, Number(bot.fetchId()),
        Number(owner.raidOpenedBossId || 0), Number(raidPlan.boss.fetchId()), Boolean(raidPlan.focusMinion),
        false, false, false);
    if (phase.bossHeldByTank) owner.raidOpenedBossId = raidPlan.boss.fetchId();

    const liveRaidNpcs = [raidPlan.boss, ...raidPlan.minions].filter(Threats.alive);
    const underAttackIds = new Set(liveRaidNpcs.map((npc) => Number(npc.fetchDestId?.() || 0)).filter(Boolean));
    const attackers = liveRaidNpcs.filter((npc) => Number(npc.fetchDestId?.()) === Number(bot.fetchId()));
    const defense = attackers.length ? ClassTactics.selfAction(bot, { role, activeMobs: attackers.length, raidBoss: true, target: attackers[0] }) : null;
    if (defense) {
        castRaidSkill(session, bot, bot, defense.skill, Generics);
        session.lastDecision = { action: 'raid_defense', skillId: defense.skill.fetchSelfId(), targetId: bot.fetchId(), partyId, at: now };
        return true;
    }
    if (!isRaidTank) {
        const pickup = raidMinionPickup(owner, members, raidPlan, raidTank, now, playerLeader, party);
        if (pickup?.provider === session) {
            rememberRaidAction(owner, pickup.target, pickup.skill, now, RAID_AGGRESSION_RETRY_MS);
            castRaidSkill(session, bot, pickup.target, pickup.skill, Generics);
            session.lastDecision = { action: 'raid_taunt_add', targetId: pickup.target.fetchId(), skillId: pickup.skill.fetchSelfId(), partyId, at: now };
            return true;
        }
    }
    if (phase.waitForTank) {
        if (!playerLeader && !attackers.length && rechargeParty(session, bot, Generics, { owner: supportOwner, members: supportMembers, partyId, combat: false }, now)) return true;
        Tactics.stop(session, bot);
        Tactics.followSummon(session, bot);
        session.currentTargetId = undefined;
        bot.unselect?.();
        session.lastDecision = { action: 'raid_wait_tank', targetId: raidPlan.boss.fetchId(), partyId, at: now };
        return true;
    }

    const buffAnchor = supportMembers.includes(supportAnchor) ? supportAnchor : supportOwner;
    let anchor = null;
    if (!isRaidTank) {
        anchor = buffAnchor;
        if (anchor === session) anchor = supportMembers.find((m) => m !== session && Intent.alive(m.actor) && Threats.distance(bot, m.actor) <= RAID_HEALER_HOLD_RANGE);
    }
    if (!isRaidTank && combatBuffs?.(session, supportOwner, near, Generics, now, {
        anchor: buffAnchor?.actor || null, anchorHealBelow: buffAnchor === raidTank ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW,
        underAttack: attackers.length > 0, underAttackIds, playerLeader
    })) return true;
    if (!isRaidTank && session.hotRaidNeedsRebuff) {
        Tactics.stop(session, bot);
        session.currentTargetId = undefined;
        bot.unselect?.();
        session.lastDecision = { action: 'raid_wait_minimal_rebuff', until: session.hotRaidRebuffUntil, partyId, at: now };
        return true;
    }
    if (!isRaidTank && rechargeParty(session, bot, Generics, {
        owner: supportOwner, members: supportMembers, partyId, anchor: anchor?.actor,
        anchorHealBelow: anchor === raidTank && SkillCapabilities.healSkills(bot).length ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW,
        underAttack: attackers.length > 0
    }, now)) return true;

    const combatTarget = phase.combatTargetIsBoss ? raidPlan.boss : raidPlan.focusMinion;
    if (isRaidTank && Number(raidPlan.boss.fetchDestId?.() || 0) !== Number(bot.fetchId())) {
        const aggression = SkillCapabilities.aggressionSkill(bot);
        if (aggression && ClassTactics.usable(bot, aggression, 0.08) && canAttemptRaidAction(owner, raidPlan.boss, aggression, now)) {
            rememberRaidAction(owner, raidPlan.boss, aggression, now, RAID_AGGRESSION_RETRY_MS);
            castRaidSkill(session, bot, raidPlan.boss, aggression, Generics);
            session.lastDecision = { action: 'raid_taunt_boss', targetId: raidPlan.boss.fetchId(), skillId: aggression.fetchSelfId(), partyId, at: now };
            return true;
        }
    }
    const canAttempt = (raidTarget, skill) => canAttemptRaidAction(owner, raidTarget, skill, now)
        && (role !== 'healer' || Threats.distance(bot, raidTarget) <= Number(skill.fetchDistance?.() || 0));
    if (!isRaidTank && Restrictions.canCast(bot)) {
        const control = ClassTactics.supportCrowdControl(bot, raidPlan.minions, { raid: true, primaryTargetId: raidPlan.focusMinion?.fetchId?.() || null, canAttempt });
        if (control) {
            rememberRaidAction(owner, control.target, control.skill, now);
            castRaidSkill(session, bot, control.target, control.skill, Generics);
            session.lastDecision = { action: 'raid_control_add', targetId: control.target.fetchId(), skillId: control.skill.fetchSelfId(), partyId, at: now };
            return true;
        }
        const debuff = ClassTactics.raidDebuffAction(bot, [raidPlan.boss, raidPlan.focusMinion].filter(Boolean), { primaryTargetId: raidPlan.boss.fetchId(), canAttempt });
        if (debuff) {
            rememberRaidAction(owner, debuff.target, debuff.skill, now);
            castRaidSkill(session, bot, debuff.target, debuff.skill, Generics);
            session.lastDecision = { action: 'raid_debuff', targetId: debuff.target.fetchId(), skillId: debuff.skill.fetchSelfId(), partyId, at: now };
            return true;
        }
    }
    if (role === 'healer') {
        if (bot.state.fetchHits?.()) Tactics.stop(session, bot);
        if (session.currentTargetId || bot.fetchDestId?.()) bot.unselect?.();
        session.currentTargetId = undefined;
        Tactics.followSummon(session, bot);
        const anchorIn = Boolean(supportAnchor && supportMembers.includes(supportAnchor));
        const anchorHp = supportAnchor ? Number(supportAnchor.actor.fetchHp()) : 0;
        const anchorMaxHp = supportAnchor ? Number(supportAnchor.actor.fetchMaxHp()) : 1;
        const wounded = anchorIn && ratio(anchorHp, anchorMaxHp) < (supportAnchor === raidTank ? PartyHeal.RAID_TANK_HEAL_BELOW : PartyHeal.HEAL_BELOW);
        const needsRoute = Boolean(wounded && SkillCapabilities.healSkills(bot).some((s) => s.fetchTargetKind() === 'friendly' && Tactics.usable(bot, s))
            && Automation.needsGeodataApproach(session, bot, supportAnchor.actor));
        const distToAnchor = supportAnchor ? Threats.distance(bot, supportAnchor.actor) : 0;
        const holdRange = wounded ? raidHealingRange(bot) : RAID_HEALER_HOLD_RANGE;
        const canMove = Boolean(Restrictions.canMove(bot)), towards = Boolean(bot.state.fetchTowards?.());
        const approaching = Boolean(supportAnchor && (distToAnchor > holdRange || needsRoute) && canMove);
        const seated = Boolean(bot.state.fetchSeated()), mp = Number(bot.fetchMp()), maxMp = Number(bot.fetchMaxMp());
        const checkRec = !approaching && !wounded && !attackers.length && !towards && ratio(mp, maxMp) < (seated ? 0.98 : 0.9);
        const nearOk = checkRec && near.every((s) => Threats.distance(bot, s.actor) <= 900);
        const healer = addon.botPartyRaidCombatTickHealer(Boolean(supportAnchor), anchorIn, supportAnchor === raidTank,
            anchorHp, anchorMaxHp, PartyHeal.RAID_TANK_HEAL_BELOW, PartyHeal.HEAL_BELOW, holdRange,
            distToAnchor, needsRoute, canMove, towards, attackers.length > 0,
            nearOk ? Boolean(Awareness.underDirectNpcAttack(session)) : false, nearOk, mp, maxMp, seated);
        if (healer.mode === 'approach') {
            posture(session, bot, false);
            if (!towards) { Tactics.stop(session, bot); bot.moveTo({ from: pt3(bot), to: pt3(supportAnchor.actor), targetActor: supportAnchor.actor }); }
            session.lastDecision = { action: 'raid_heal_approach', targetId: supportAnchor.actor.fetchId(), partyId, at: now };
            return true;
        }
        if (healer.mode === 'recovery') {
            if (healer.shouldSit) { Tactics.stop(session, bot); posture(session, bot, true); }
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
    session.lastDecision = { action: phase.decisionAction, targetId: combatTarget.fetchId(), partyId, at: now };
    if (bot.state.fetchTowards?.() || bot.state.fetchHits?.() || bot.state.fetchCasts?.()) return true;
    AI.executeCombat(session, bot, combatTarget, Generics, { party: true, playerPartyRaidLeaderSession: playerLeader, autonomousClanRaid: !playerLeader });
    return true;
}

module.exports = { mainRaidTank, combatRaidBuffs, preserveControlledAdds, rechargeParty, tick };
