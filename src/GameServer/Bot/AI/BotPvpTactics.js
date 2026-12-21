const Capabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities');
const posture = invoke('GameServer/Actor/Generics/Posture');
const ClassTactics = invoke('GameServer/Bot/AI/PartyClassTactics');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const Effects = invoke('GameServer/Effects/EffectStore');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const SkillRules = invoke('GameServer/Skills/C4SkillRules');
const Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const PartyHeal = invoke('GameServer/Bot/AI/PartyHealPolicy');
const RaidHealQueue = invoke('GameServer/Bot/AI/RaidHealQueue');

const ratio = actor => Number(actor.fetchHp?.() || 0) / Math.max(1, Number(actor.fetchMaxHp?.() || 1));

function stop(session, actor) {
    RaidHealQueue.cancelRequest(session);
    actor.attack?.abortCast?.(session, actor);
    actor.attack?.clearTimers?.();
    actor.attack?.resetQueuedEvent?.();
    actor.state?.setHits?.(false);
    actor.state?.setCasts?.(false);
    actor.storedAttack = undefined;
    actor.storedSpell = undefined;
    actor.automation?.abortAll?.(actor);
}

function followSummon(session, actor) {
    for (const pet of [actor?.summon, actor?.pet]) {
        if (pet && pet.controlMode !== 'follow' && Threats.alive(pet) && pet.automation?.scheduleAction &&
            Number(pet.fetchOwnerId?.()) === Number(actor?.fetchId?.())) {
            const Control = invoke('GameServer/Npc/SummonControl');
            // Follow refuses to move while an old hit/cast/chase is active.
            Control.stop(session, pet);
            Control.startFollowOwner(session, actor, pet);
        }
    }
}

function usable(actor, skill) {
    if (!Intent.usable(actor,skill)) return false;
    if (Number(skill.fetchConsumedMp?.() || 0) > Number(actor.fetchMp?.() || 0)) return false;
    const selfHp = skill.fetchSemantic?.()?.condition?.actorHpPercentAtMost;
    if (selfHp !== undefined && ratio(actor) * 100 > selfHp) return false;
    const requires = skill.fetchSemantic?.()?.requires || {};
    if (requires.itemKind === 'shield' && !ClassTactics.hasEquippedShield(actor)) return false;
    if (requires.weaponsAllowed && !(Number(requires.weaponsAllowed) & invoke('GameServer/Actor/Attack').weaponMaskFor(actor))) return false;
    return true;
}

function cast(session, actor, target, skill, Generics, reason, hostile = false, raidHeal = null) {
    if (!usable(actor, skill) || invoke('GameServer/Bot/AI/BotActionFeedback').blocked(actor,target,skill)) return false;
    // Cancel the old auto-attack before a control or heal; otherwise the next
    // queued swing can break Sleep or replace a friendly target mid-cast.
    stop(session, actor);
    if (actor.state?.fetchSeated?.()) {
        posture(session, actor, false);
    }
    session.lastCombatDecision = { action: hostile ? 'pvp_control' : 'pvp_support', reason,
        skillId: skill.fetchSelfId(), targetId: target.fetchId(), at: Date.now() };
    const data = { id: target.fetchId(), selfId: skill.fetchSelfId(), ctrl: hostile };
    if (raidHeal) data.raidHealRequestId = RaidHealQueue.reserveRequest(session, target, { ...raidHeal, skill }, raidHeal.now);
    Generics.skillExec(session, actor, data);
    return true;
}

function alliedForHeal(provider, target) {
    if (provider === target) return true;
    const clanId = Number(provider.fetchClanId?.());
    if (clanId > 0 && clanId === Number(target.fetchClanId?.())) return true;
    const Pledge = invoke('GameServer/Network/Response/PledgeHelpers');
    const allyId = Number(Pledge.allyId(provider));
    return allyId > 0 && allyId === Number(Pledge.allyId(target));
}

function support(session, bot, context, Generics, now) {
    if (bot.state?.fetchCasts?.()) return false;
    if (context.raid && RaidHealQueue.pending(session, now)) return true;
    const wounded = context.raid ? RaidHealQueue.targets(context.members, context.raidTank) : context.members.map(member => member.actor)
        .filter(actor => Intent.alive(actor) && ratio(actor) < PartyHeal.HEAL_BELOW)
        .sort((a, b) => ratio(a) - ratio(b));
    const available = wounded.length ? Capabilities.healSkills(bot).filter(skill => usable(bot, skill)) : [];
    const nativeParty = !!session.hotBackgroundPartyId || session.partyCompanion === true
        || context.members.some(member => member.followPlayerSession === session);
    const castMembers = context.castMembers || context.members;
    for (const target of wounded) {
        if (!available.length) break;
        const maxHp = target.fetchMaxHp();
        const missingHp = maxHp - target.fetchHp();
        const rescue = context.raid && target === context.raidTank && ratio(target) <= PartyHeal.RAID_TANK_RESCUE_AT;
        const emergency = rescue || PartyHeal.emergency(missingHp, maxHp);
        let canReachFriendly;
        const recipientsFor = skill => {
            const plan = require('./PartySupportPlan');
            if (plan.preference(bot, target, skill) === false) return [];
            const kind = skill.fetchTargetKind();
            if (kind === 'friendly') {
                if (!Intent.inRange(bot, target, skill)) return [];
                canReachFriendly ??= !context.raid || !invoke('GameServer/Automation').needsGeodataApproach(session, bot, target);
                return canReachFriendly ? [target] : [];
            }
            if (kind === 'party' && !nativeParty) return [];
            const radius = Number(skill.fetchSemantic?.()?.radius || skill.fetchDistance?.() || 900);
            return wounded.filter(actor => plan.preference(bot, actor, skill) !== false && Threats.distance(bot, actor) <= radius
                && (kind !== 'ally' || alliedForHeal(bot, actor)));
        };
        const incoming = context.raid ? RaidHealQueue.incoming(castMembers, target, now) : [];
        const chosen = available
            .filter(skill => !skill.fetchSemantic?.()?.hot || (rescue && RaidHealQueue.direct(skill))
                || !Intent.equivalentActive(target, skill, { emergency }))
            .map(skill => ({
                skill, recipients: recipientsFor(skill),
                castMs: context.raid ? RaidHealQueue.castMs(bot, skill) : Number(skill.fetchHitTime?.() || 0)
            }))
            .filter(({ skill, recipients, castMs }) => recipients.includes(target)
                && (!context.raid || RaidHealQueue.mayQueue(incoming, rescue, skill, now + castMs)
                    && !invoke('GameServer/Bot/AI/BotActionFeedback').blocked(bot, target, skill)))
            .map(action => {
                const { skill, recipients, castMs } = action;
                const semantic = skill.fetchSemantic?.() || {};
                const power = semantic.skillType === SkillRules.HEAL_PERCENT
                    ? maxHp * Number(skill.fetchPower?.() || 0) / 100
                    : Number(semantic.hot?.heal ?? semantic.healPower ?? skill.fetchPower?.() ?? 0);
                const score = PartyHeal.score({ missingHp, maxHp, power, castMs,
                    cost: Number(skill.fetchConsumedMp?.() || 0), periodic: !!semantic.hot,
                    ticks: semantic.hot?.count, recipients: recipients.length });
                return { ...action, score };
            })
            .sort((a, b) => (rescue ? Number(RaidHealQueue.direct(b.skill)) - Number(RaidHealQueue.direct(a.skill))
                || a.castMs - b.castMs : 0) || b.score - a.score)[0];
        if (context.raid) {
            if (!chosen) continue;
            // Reevaluate after the native stand-up animation. A seated healer
            // cannot promise an impact while a standing healer is ready to cast.
            if (bot.state?.fetchSeated?.() || bot.state?.fetchAnimated?.()) {
                posture(session, bot, false);
                return true;
            }
            if (cast(session, bot, target, chosen.skill, Generics, rescue ? 'raid_tank_rescue' : 'wounded_party_member',
                false, { ...chosen, members: castMembers, raidTank: context.raidTank, now })) return true;
            continue;
        }
        const claims = context.owner.pvpHealClaims || (context.owner.pvpHealClaims = new Map());
        for (const [key, expiry] of claims) if (expiry <= now) claims.delete(key);
        if (chosen && !claims.has(target.fetchId()) && cast(session, bot, target, chosen.skill, Generics, 'wounded_party_member')) {
            // HoT upkeep must not reserve the target away from emergency heals.
            const duration = chosen.skill.fetchSemantic?.()?.hot ? 250 : Math.max(1500, chosen.castMs);
            for (const recipient of chosen.recipients) claims.set(recipient.fetchId(), now + duration);
            return true;
        }
    }
    if (!context.raid) {
        const recharge = Capabilities.manaRechargeSkill(bot);
        const drained = recharge && context.members.map(member => member.actor).filter(actor =>
            actor !== bot && Intent.alive(actor) && Roles.shouldRestForMana(actor) &&
            actor.fetchMp() / Math.max(1, actor.fetchMaxMp()) < 0.2 && Intent.inRange(bot, actor, recharge))
            .sort((a, b) => Number(Roles.inferRole(b) === 'healer') - Number(Roles.inferRole(a) === 'healer'))[0];
        if (drained && (bot.fetchMp() - Number(recharge.fetchConsumedMp?.() || 0)) / Math.max(1, bot.fetchMaxMp()) > 0.35 &&
            cast(session, bot, drained, recharge, Generics, 'party_mana')) return true;
    }
    const self = ClassTactics.selfAction(bot, { role: Roles.inferRole(bot), activeMobs: context.threats.length });
    return !!self && cast(session, bot, bot, self.skill, Generics, self.reason);
}

function control(session, bot, context, primary, Generics, now, fleeing = false) {
    if (bot.state?.fetchCasts?.() || !Restrictions.canCast(bot)) return false;
    const owner = invoke('GameServer/Bot/AI/ClanCommandParty').commanderFor(context.owner);
    const claims = owner.pvpControlClaims || (owner.pvpControlClaims = new Map());
    for (const [key, expiry] of claims) if (expiry <= now) claims.delete(key);
    const skills = (bot.skillset?.fetchSkills?.() || bot.skillset?.skills || []).filter(skill => {
        const semantic = skill.fetchSemantic?.() || {};
        return (skill.fetchSkillType?.() === SkillRules.EFFECT && semantic.effectType === 'debuff'
            || [SkillRules.CANCEL,SkillRules.BANE].includes(skill.fetchSkillType?.())) && skill.fetchTargetKind?.() === 'enemy' &&
            !semantic.notUsedInC4 && !semantic.undeadOnly &&
            !['aura', 'area', 'front_area'].includes(semantic.sourceTarget) && usable(bot, skill);
    });
    // Control off-target aggressors before weakening the shared focus target.
    const others = context.threats.map(entry => entry.actor).filter(actor => actor !== primary);
    const targets = fleeing ? [primary, ...others] : [...others, primary];
    for (const target of targets) {
        if (Effects.impairments(target).disabled) continue;
        for (const skill of skills) {
            const semantic = skill.fetchSemantic();
            const effect = String(semantic.effect || '').toLowerCase();
            if (!Intent.debuffUseful(bot,target,skill,{primary:target===primary,fleeing})) continue;
            if (fleeing && !/sleep|fear|root|stun|slow/.test(effect)) continue;
            if (!effect && ![SkillRules.CANCEL,SkillRules.BANE].includes(skill.fetchSkillType?.())) continue;
            if (Threats.distance(bot, target) > Math.max(0, Number(skill.fetchDistance?.() || 0))) continue;
            if (Effects.list(target).some(entry => entry.key === effect || Number(entry.id) === Number(skill.fetchSelfId()))) continue;
            const key = `${target.fetchId()}:${effect || skill.fetchSelfId()}`;
            if (claims.has(key)) continue;
            if (cast(session, bot, target, skill, Generics, 'disable_aggressor', true)) {
                claims.set(key, now + 8000);
                return true;
            }
        }
    }
    return false;
}

module.exports = { usable, support, control, stop, followSummon, alliedForHeal };
