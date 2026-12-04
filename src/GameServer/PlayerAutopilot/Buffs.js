const Buffs = require('../Bot/AI/BotBuffs');
const Loadout = require('../Bot/AI/PartyBuffLoadout');
const Support = require('../Bot/AI/BotSupportPlanner');
const Intent = require('../Bot/AI/BotSkillIntent');
const { hasRequiredSkillItems } = require('../Skills/SkillItemRequirements');
const Effects = require('../Effects/EffectStore');
const Npcs = require('../World/NpcObjectIndex');

function ownBuff(actor) {
    const personal = actor.skillset.fetchSkills().filter(skill => {
        const rule = skill.fetchSemantic();
        return rule.target === 'self' && rule.effectType === 'buff' && !rule.condition && !skill.fetchPassive()
            && !['hot', 'healHot', 'manaHot'].includes(rule.skillType);
    });
    const skills = Support.supportSkills(actor).concat(personal).filter(skill => skill.fetchBuffTime() >= 60000
        && !skill.fetchSemantic().isDance && Intent.usable(actor, skill) && hasRequiredSkillItems(actor, skill));
    if (!skills.some(skill => Support.needsSkill(actor, skill))) return null;
    const effects = Effects.list(actor);
    const plan = Loadout.build([{ actor }], [actor], {}, {
        skills: () => skills, effects: () => effects, isAura: () => false,
        recipients: () => [], useful: (recipient, skill) => Loadout.useful(recipient, skill)
    });
    return plan.chosen.find(({ skill }) => Support.needsSkill(actor, skill))?.skill;
}

function visitNewbieGuide(run, now = Date.now()) {
    const { session } = run, actor = session.actor;
    if (session.plan === 'getting_buffed') {
        // Death, combat or a level-up can interrupt the walk before the blessing.
        const guide = session.resumeAfterBuff?.newbieGuide;
        if (!guide || actor.state.fetchCombats() || !Buffs.isNewbieEligible(actor) || !liveGuide(guide)) {
            require('../Bot/AI/States/GettingBuffedState').endCompanionVisit(session, actor);
            return false;
        }
        run.activity = 'Visiting the Newbie Guide in ' + guide.name;
        require('../Bot/AI/States/GettingBuffedState').tick(session, actor, invoke(path.actor), invoke('GameServer/Bot/BotAI'));
        return true;
    }
    if (!Buffs.isNewbieEligible(actor) || run.nextGuideCheck > now || session.newbieGuideRetryAt > now ||
        session.activeTrade || session.pendingActorTeleport || actor.state.fetchCombats() || actor.isBlocked()) return false;
    const relocation = session.spotRelocation;
    if (relocation && (relocation.arrivalPending || !['walk', 'town_gatekeeper'].includes(relocation.method))) return false;
    const guide = Buffs.closestGuide(actor);
    if (!Buffs.guideInReach(actor, guide)) return false;
    run.nextGuideCheck = now + 15000;
    if (!Buffs.needsNewbieRefresh(actor, 0) || !liveGuide(guide)) return false;

    // Replan the interrupted errand after the blessing, from the guide's location.
    if (relocation) require('../Bot/AI/BotSpotTravel').cancel(session, actor, 'newbie_guide');
    run.marketVisit = null;
    actor.automation.abortAll(actor);
    actor.unselect();
    session.currentTargetId = undefined;
    session.preBuffPlan = session.plan;
    session.resumeAfterBuff = { newbieGuide: guide, conditionalNewbieBuff: true };
    session.plan = 'getting_buffed';
    run.target = null;
    run.activity = 'Visiting the Newbie Guide in ' + guide.name;
    return true;
}

function tick(run) {
    const { session } = run, actor = session.actor, now = Date.now();
    if (run.buffPurchase) return true;
    if ((session.plan === 'hunting' || session.plan === 'getting_buffed') && visitNewbieGuide(run, now)) return true;
    if (run.bufferVisit) {
        const { provider, until } = run.bufferVisit, target = provider.actor;
        if (target && target.fetchIsOnline() && !target.isDead() && !target.state.fetchCombats()
            && !actor.state.fetchCombats() && now < until && session.plan === 'hunting') {
            const range = Math.hypot(actor.fetchLocX() - target.fetchLocX(), actor.fetchLocY() - target.fetchLocY(),
                actor.fetchLocZ() - target.fetchLocZ());
            if (range > 80 && range < 3500) {
                run.activity = 'Visiting buffer ' + target.fetchName();
                const status = require('../Bot/AI/CompanionNavigationRecovery').move(session, actor,
                    { actorId: target.fetchId() }, 'autopilot_buffer', { targetActor: target, arrivalRadius: 60 }).status;
                if (status !== 'exhausted') return true;
            }
            if (range <= 80) run.nextServiceCheck = 0;
        }
        require('../Bot/AI/CompanionNavigationRecovery').clear(session);
        run.bufferVisit = null;
    }
    if (session.plan !== 'hunting' || session.spotRelocation || run.marketVisit || session.activeTrade || session.pendingActorTeleport ||
        session.pendingPathRequest || session.activeMoveGoal || actor.state.inMotion() || actor.state.fetchCombats() || actor.isBlocked()) return false;
    if (!(run.nextSelfBuff > now)) {
        const skill = ownBuff(actor);
        run.nextSelfBuff = now + (skill ? 2000 : 10000);
        if (skill) {
            run.activity = 'Casting ' + skill.fetchName();
            invoke(path.actor).skillExec(session, actor, { id: actor.fetchId(), selfId: skill.fetchSelfId(), ctrl: false });
            return true;
        }
    }
    if (Buffs.isNewbieEligible(actor) || run.nextServiceCheck > now) return false;
    run.nextServiceCheck = now + 15000;
    const service = require('../Bot/Economy/BuffService');
    const purchase = service.buyNearby(session, { signal: run.controller.signal });
    if (!purchase) {
        const provider = service.nearbyProvider(session);
        if (!provider) return false;
        run.bufferVisit = { provider, until: now + 45000 };
        return true;
    }
    run.activity = 'Buying buffs from a nearby buffer';
    run.buffPurchase = purchase.catch(error => utils.infoWarn('Autopilot', 'buff purchase for %d: %s', run.id, error.message))
        .finally(() => { run.buffPurchase = null; });
    return true;
}

function liveGuide(guide) {
    const npc = Npcs.nearTemplate(invoke('GameServer/World/World'), guide.npcSelfId, guide.locX, guide.locY, 300);
    return npc && !npc.isDead();
}

module.exports = { tick, visitNewbieGuide };
