function releaseRaidHeal(session, data) {
    if (data?.raidHealRequestId) {
        invoke('GameServer/Bot/AI/RaidHealQueue').cancelRequest(session, data.raidHealRequestId);
    }
}

function skillRequest(session, actor, data) {
    const Generics = invoke(path.actor);
    const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
    const ToggleSkills = invoke('GameServer/Skills/ToggleSkills');
    const skill = actor.skillset.fetchSkill(data.selfId);

    if (actor.isDead()) {
        releaseRaidHeal(session, data);
        return;
    }

    if (!skill) {
        releaseRaidHeal(session, data);
        return;
    }

    // A disabled toggle (notably Fake Death) must remain possible to switch
    // off even though its own state blocks ordinary skill use.
    if (ToggleSkills.isActive(actor, skill)) {
        ToggleSkills.handleRequest(session, actor, skill);
        return;
    }

    if (!EffectRestrictions.canCast(actor)) {
        releaseRaidHeal(session, data);
        EffectRestrictions.reject(session);
        return;
    }

    if (ToggleSkills.handleRequest(session, actor, skill)) {
        return;
    }

    // C4 TARGET_PARTY skills are caster-centered auras. The client does not
    // need to keep an explicit target selected in order to sing or dance.
    if (skill.fetchTargetKind() === 'pet') {
        const summon = invoke('GameServer/Npc/SummonControl').activeSummon(actor);
        if (!summon) {
            releaseRaidHeal(session, data);
            return;
        }
        data.id = summon.fetchId();
    }
    else if (
        skill.fetchTargetKind() === 'self' ||
        skill.fetchTargetKind() === 'party' ||
        skill.fetchTargetKind() === 'ally' ||
        skill.fetchTargetKind() === 'corpse_ally' ||
        skill.fetchSemantic?.().sourceTarget === 'aura'
    ) {
        data.id = actor.fetchId();
    }
    else if (data.explicitTarget && data.id !== undefined) {
        // Keep an explicit target passed through SkillExec when replayed from queue.
    }
    else {
        data.fromSelection = true;
        data.id = actor.fetchDestId();
        // Lisvus TARGET_ONE explicitly permits SEED on the caster. With no
        // selected target, preserve that native self-seeding route.
        if (data.id === undefined && skill.fetchSkillType?.() === 'seed') {
            data.id = actor.fetchId();
        }
        else if (data.id === undefined) {
            releaseRaidHeal(session, data);
            return;
        }
    }

    if (!actor.canUseSkill(skill)) {
        releaseRaidHeal(session, data);
        EffectRestrictions.reject(session);
        return;
    }

    if (actor.isBlocked()) {
        Generics.queueRequest(session, actor, 'skill', data);
        return;
    }

    const pendingSkillId = actor.automation.fetchPendingSkillId?.();
    if (actor.state.fetchTowards() === 'remote'
        && Number(data.id) === Number(actor.automation.fetchDestId())
        && pendingSkillId != null
        && Number(data.selfId) === Number(pendingSkillId)) {
        releaseRaidHeal(session, data);
        return;
    }

    // As with normal attacks, StopMove does not guarantee a subsequent
    // ValidatePosition. Dispatch now; SkillExec still owns range and movement.
    Generics.clearStoredActions(session, actor);
    if (EffectRestrictions.canMove(actor)) Generics.stopAutomation(session, actor);
    else actor.automation.abortAll(actor, { notifyClient: false });
    Generics.skillExec(session, actor, data);
}

module.exports = skillRequest;
