// Hot skill execution for actors, NPCs, cubics and weapon effects. Skill
// semantics come from C4SkillRules; NPC retaliation uses the shared hate owner.
const FailureLog = require('../../FailureLog');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const { hasRequiredSkillItems } = require('./SkillItemRequirements');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const NpcAttacked = invoke('GameServer/Npc/Attacked');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const BuffCatalog = invoke('GameServer/Effects/BuffCatalog');
const EffectTicker = invoke('GameServer/Effects/EffectTicker');
const EffectRestrictions = invoke('GameServer/Effects/EffectRestrictions');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const ToggleSkills = invoke('GameServer/Skills/ToggleSkills');
const ChargeLifecycle = invoke('GameServer/Skills/ChargeLifecycle');
const Formulas = invoke('GameServer/Formulas');
const HitRules = invoke('GameServer/Combat/HitRules');
const ServerResponse = invoke('GameServer/Network/Response');
const ConsoleText = invoke('GameServer/ConsoleText');


function isBotSummonActor(session, actor) {
    const candidate = session || actor?.session;
    return candidate?.botSession === true
        || candidate?.constructor?.name === 'BotSession'
        || actor?.isBot === true;
}

function summonRequiresItems(session, actor, skill) {
    return require('../Siege/Rules').SIEGE_SUMMONS.includes(Number(skill.fetchSelfId?.()))
        || !isBotSummonActor(session, actor);
}

function execute(session, actor, target, skill, context = {}) {
    const semantic = skill.fetchSemantic();
    const magicSkill = context.magicSkill ?? skill.fetchSpell();
    const rng = context.rng || Math.random;
    const result = {
        skillType: semantic.skillType,
        damage: 0,
        heal: 0,
        effect: null,
        missed: false,
        resisted: false,
        halfResisted: false,
        effectResisted: false,
        lethal: false,
        mpRestore: 0,
        cpRestore: 0,
        cpDamage: 0,
        createdItems: [],
        spReward: 0,
        charges: null,
        aggroDamage: 0,
        npcAttacked: false, // The subsequent HP hit reuses this cast's group notification.
        aggroPointsApplied: 0,
        aggroReduced: false,
        aggroReduction: 0,
        aggroRemoved: false,
        selfEffect: null,
        forceLethalVitals: false,
        cancelled: [],
        spoiled: false,
        spoilOnHit: false
    };

    const beforeHelp = { hp: Number(target?.fetchHp?.() || 0), maxHp: Number(target?.fetchMaxHp?.() || 0),
        combat: target?.state?.fetchCombats?.() === true };
    const finish = () => {
        if (result.heal > 0 || result.resurrected) invoke('GameServer/Social/CombatHelpMemory').record(actor, target, result, beforeHelp);
        // Caster failure (158) also covers a resisted secondary effect on a
        // damaging skill; target-side resisted magic (159) is a separate packet.
        if (!actor.fetchKind && session?.dataSendToMe && (result.resisted || result.effectResisted || result.halfResisted)) {
            if (result.halfResisted && semantic.skillType === C4SkillRules.DRAIN) {
                session.dataSendToMe(ServerResponse.systemMessage(156));
            } else {
                ConsoleText.transmit(session, ConsoleText.caption.attackFailed);
            }
        }
        result.aggroPointsApplied = applyAggroPoints(session, actor, target, skill, semantic);
        return result;
    };

    if (semantic.skillType === C4SkillRules.TAKE_CASTLE) {
        const siege = require('../Siege/Runtime');
        result.applied = !siege.castFailure(actor, target, skill) && siege.capture(actor, target);
        return finish();
    }

    if (context.selfEffectOnly === true && semantic.selfEffect) {
        result.selfEffect = applyEffect(session, actor, skill, {
            ...semantic,
            ...semantic.selfEffect,
            stats: semantic.selfEffect.stats || {}
        }, actor);
        return finish();
    }

    if (C4SkillRules.provokesNpc(semantic) && actor && target !== actor
        && target?.fetchAttackable?.() === true && target.isDead?.() !== true
        && target.state?.fetchDead?.() !== true) {
        result.npcAttacked = NpcAttacked(session, actor, target);
    }

    if (semantic.skillType === C4SkillRules.SUMMON) {
        result.summon = applySummon(session, actor, target, skill, semantic, magicSkill, context.attack);
        result.rejected = !result.summon;
        return finish();
    }

    if (semantic.skillType === C4SkillRules.GET_PLAYER) {
        result.pulled = applyGetPlayer(actor, target, rng);
        result.rejected = !result.pulled;
        return finish();
    }

    if (semantic.skillType === C4SkillRules.SOULSHOT || semantic.skillType === C4SkillRules.SPIRITSHOT) {
        result.shotLoaded = applyShot(actor, semantic);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.RESURRECT) {
        const skillId = Number(skill.fetchSelfId?.()) || 0;
        const baseRecovery = Number(skill.fetchPower?.()) || 0;
        const recovery = (skillId === 1016 || skillId === 1254)
            ? Formulas.calcResurrectRestorePercent(baseRecovery, EffectStats.baseStat(actor, 'WIT', 20))
            : baseRecovery;
        result.resurrected = applyResurrection(session, target, recovery, actor);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.RECALL) {
        result.recalled = applyRecall(session, target, semantic);
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.HEAL) {
        result.heal = applyHeal(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.HEAL_PERCENT) {
        // Battle Roar and Spirit of Ogre raise maximum HP before their percentage heal.
        const effectBeforeHeal = [109, 121].includes(Number(skill.fetchSelfId?.()));
        if (effectBeforeHeal && semantic.effect) {
            result.effect = applyEffect(session, target, skill, semantic, actor);
        }
        result.heal = applyHealPercent(session, actor, target, skill, semantic, magicSkill, context.attack);
        if (semantic.manaHealPercent) {
            result.mpRestore = applyManaHealPercent(session, actor, target, skill, semantic, magicSkill, context.attack);
        }
        if (semantic.effect && !effectBeforeHeal) {
            result.effect = applyEffect(session, target, skill, semantic, actor);
        }
        return finish();
    }

    if (semantic.skillType === C4SkillRules.HEAL_STATIC) {
        result.heal = applyHeal(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.HEAL_HOT) {
        result.heal = applyHeal(session, actor, target, skill, semantic, magicSkill, context.attack);
        result.effect = applyEffect(session, target, skill, semantic, actor);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.HOT) {
        result.effect = applyEffect(session, target, skill, semantic, actor);
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.MANA_HOT) {
        result.effect = applyEffect(session, target, skill, semantic, actor);
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.CLEANSE) {
        result.cleansed = applyCleanse(session, target, semantic);
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.HEAL_CLEANSE) {
        result.heal = applyHeal(session, actor, target, skill, semantic, magicSkill, context.attack);
        result.cleansed = applyCleanse(session, target, semantic);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.MANA_RECHARGE) {
        result.mpRestore = applyManaRecharge(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.MANA_HEAL) {
        result.mpRestore = applyManaHeal(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.COMBAT_POINT_HEAL) {
        result.cpRestore = applyCombatPointHeal(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.BALANCE_LIFE) {
        result.heal = applyBalanceLife(session, actor);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.COMBAT_POINT_DAMAGE) {
        result.cpDamage = applyCombatPointDamage(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.CREATE_ITEM) {
        result.createdItems = applyCreateItem(session, actor, semantic);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.GIVE_SP) {
        result.spReward = applyGiveSp(session, actor, target, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.CHARGE) {
        result.charges = applyCharge(session, actor, skill, semantic, magicSkill, context.attack);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.DRAIN_SOUL) {
        result.absorbedSoul = applyDrainSoul(actor, target, context.soulCrystalItemId);
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.SEED) {
        result.effect = applySeed(session, actor, target, skill, semantic);
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.BLOW) {
        if (semantic.selfEffect) {
            result.selfEffect = applyEffect(session, actor, skill, {
                ...semantic,
                ...semantic.selfEffect,
                stats: semantic.selfEffect.stats || {}
            }, actor);
        }
        if (!rollBlow(actor, target, semantic, context.attack, rng)) {
            clearLoadedShot(context.attack, actor, magicSkill);
            result.missed = true;
            return finish();
        }

        result.damage = context.attack.prepareSkillDamage(actor, target, skill, magicSkill, rng);
        result.lethal = applyLethal(actor, target, skill, semantic, rng, result);
        return finish();
    }

    let magicDamageScale = 1;
    if (HitRules.rollsMagicLevel(semantic, magicSkill)) {
        const outcome = HitRules.magicLevelOutcome(semantic, actor.fetchLevel?.(), target.fetchLevel?.(), rng);
        if (outcome === 'resisted') {
            clearLoadedShot(context.attack, actor, magicSkill);
            result.resisted = true;
            return finish();
        }
        if (outcome === 'half') {
            result.halfResisted = true;
            magicDamageScale = 0.5;
        }
    }

    if (semantic.mobOnly && !isAttackableNpc(target)) {
        clearLoadedShot(context.attack, actor, magicSkill);
        result.effectResisted = true;
        return finish();
    }

    if (semantic.undeadOnly && !isUndead(target)) {
        clearLoadedShot(context.attack, actor, magicSkill);
        result.effectResisted = true;
        return finish();
    }

    if (semantic.skillType === C4SkillRules.AGGRO_REMOVE) {
        if (resistEffect(actor, target, skill, semantic, magicSkill, rng)) {
            result.effectResisted = true;
        } else {
            result.aggroRemoved = true;
            clearNpcAggro(session, target);
        }
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.AGGRO_DAMAGE) {
        if (semantic.effectType === 'debuff') {
            if (resistEffect(actor, target, skill, semantic, magicSkill, rng)) {
                result.effectResisted = true;
            } else {
                const victim = reflectsSkill(actor, target, magicSkill, rng) ? actor : target;
                result.reflected = victim === actor && target !== actor;
                if (isAttackableNpc(victim)) {
                    result.aggroDamage = Math.max(0, Number(skill.fetchPower()) || 0);
                    victim.addDamageHate?.(session, actor, 0, result.aggroDamage);
                } else if (victim !== actor) {
                    victim.setDestId?.(actor.fetchId());
                    victim.session?.dataSendToMe?.(ServerResponse.destSelected(actor.fetchId()));
                }
                result.effect = applyEffect(session, victim, skill, semantic, actor);
            }
        } else {
            result.aggroDamage = calcAggroDamage(skill, target);
            if (typeof target?.addDamageHate === 'function') {
                target.addDamageHate(session, actor, 0, result.aggroDamage);
            } else {
                target?.enterCombatState?.(session, actor);
            }
        }
        if (semantic.selfEffect && !EffectStore.list(actor).some((effect) => (
            Number(effect.id) === Number(skill.fetchSelfId()) && effect.key === semantic.selfEffect.effect
        ))) {
            result.selfEffect = applyEffect(session, actor, skill, {
                ...semantic,
                ...semantic.selfEffect,
                stats: semantic.selfEffect.stats || {}
            }, actor);
        }
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.AGGRO_REDUCE) {
        result.aggroReduced = true;
        result.aggroReduction = Math.max(0, Number(skill.fetchPower?.()) || 0);
        if (typeof target?.reduceAggro === 'function') {
            const reduction = result.aggroReduction || target.getHating?.(actor) || 0;
            target.reduceAggro(session, actor, reduction);
        }
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.AGGRO_REDUCE_CHAR) {
        if (resistEffect(actor, target, skill, semantic, magicSkill, rng)) {
            result.effectResisted = true;
        } else {
            result.aggroReduced = true;
            if (typeof target?.removeAggroTarget === 'function') {
                target.removeAggroTarget(session, actor);
            }
            else {
                clearNpcAggro(session, target, actor);
            }
            if (semantic.effect) result.effect = applyEffect(session, target, skill, semantic, actor);
            if (semantic.turnBack && typeof target?.fetchHead === 'function' && typeof target?.setHead === 'function') {
                const oldHeading = Number(target.fetchHead()) & 0xffff;
                const heading = Number(actor?.fetchHead?.()) & 0xffff;
                target.setHead(heading);
                // C4 Bluff rotates the visible target as well as its server heading.
                session.dataSendToMeAndOthers?.(ServerResponse.beginRotation(target.fetchId(), oldHeading), target);
                session.dataSendToMeAndOthers?.(ServerResponse.stopRotation(target.fetchId(), heading), target);
            }
        }
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.CANCEL) {
        if (resistEffect(actor, target, skill, semantic, magicSkill, rng)) {
            result.effectResisted = true;
        } else {
            const effectTarget = semantic.effect && isOffensive(semantic) && reflectsSkill(actor, target, magicSkill, rng)
                ? actor
                : target;
            result.reflected = effectTarget === actor && target !== actor;
            result.cancelled = semantic.negateStats
                ? applyNegate(session, effectTarget, semantic)
                : applyCancel(session, effectTarget, semantic, rng);
            if (semantic.effect) result.effect = applyEffect(session, effectTarget, skill, semantic, actor);
        }
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.DRAIN) {
        const effectResisted = semantic.effect
            && resistEffect(actor, target, skill, semantic, magicSkill, rng);
        const drain = applyDrain(session, actor, target, skill, semantic, magicSkill, context.attack, rng, context.cubicMAtk, magicDamageScale);
        result.damage = drain.damage;
        result.heal = drain.heal;
        if (semantic.effect) {
            result.effectResisted = effectResisted;
            if (!effectResisted) result.effect = applyEffect(session, target, skill, semantic, actor);
        }
        return finish();
    }

    if (semantic.skillType === C4SkillRules.BANE) {
        if (resistEffect(actor, target, skill, semantic, magicSkill, rng)) {
            result.effectResisted = true;
        } else {
            result.cancelled = applyBane(session, target, semantic, rng);
        }
        clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        return finish();
    }

    if (semantic.skillType === C4SkillRules.DAMAGE || semantic.skillType === C4SkillRules.DAMAGE_EFFECT || semantic.skillType === C4SkillRules.DEATH_LINK || semantic.skillType === C4SkillRules.FATAL) {
        result.damage = context.attack.prepareSkillDamage(actor, target, skill, magicSkill, rng);
        if (magicDamageScale !== 1 && result.damage > 0) {
            result.damage = Math.max(1, Math.round(result.damage * magicDamageScale));
        }
        const requiredCharges = Math.max(0, Number(semantic.requires?.charges) || 0);
        if (requiredCharges > 0) {
            const chargeCount = Math.max(requiredCharges, Number(context.chargeCount) || requiredCharges);
            result.damage = Math.round(result.damage * (0.8 + (0.201 * chargeCount)));
        }
        if (Number(semantic.chargeOnUse) > 0) {
            result.charges = increaseCharges(session, actor, semantic.chargeOnUse, semantic.maxCharges);
        }
        if (semantic.lethal) result.lethal = applyLethal(actor, target, skill, semantic, rng, result);
        if (result.damage > 0 && semantic.skillType === C4SkillRules.DAMAGE && semantic.removeTarget === true) {
            clearTargetState(target?.session || session, target);
        }
        result.spoilOnHit = semantic.spoilOnHit === true;
    }

    if (semantic.skillType === C4SkillRules.EFFECT || semantic.skillType === C4SkillRules.DAMAGE_EFFECT) {
        const resisted = isOffensive(semantic) && resistEffect(actor, target, skill, semantic, magicSkill, rng);
        if (resisted) {
            result.effectResisted = true;
        } else {
            const effectTarget = isOffensive(semantic) && reflectsSkill(actor, target, magicSkill, rng)
                ? actor
                : target;
            result.reflected = effectTarget === actor && target !== actor;
            result.effect = applyEffect(session, effectTarget, skill, semantic, actor);
            if (semantic.removeTarget === true) clearTargetState(effectTarget?.session || session, effectTarget);
        }
        if (semantic.skillType === C4SkillRules.EFFECT) {
            clearLoadedShot(context.attack || actor.attack, actor, magicSkill);
        }
    }

    if (semantic.selfEffect) {
        result.selfEffect = applyEffect(session, actor, skill, {
            ...semantic,
            ...semantic.selfEffect,
            stats: semantic.selfEffect.stats || {}
        }, actor);
    }

    return finish();
}

function applyAggroPoints(session, actor, target, skill, semantic) {
    const aggroPoints = Math.max(0, Number(semantic?.aggroPoints) || 0);
    if (aggroPoints <= 0 || !actor || !target) return 0;

    const World = invoke('GameServer/World/World');
    const fetchNpcsInRadius = World?.fetchNpcsInRadius;
    if (typeof fetchNpcsInRadius !== 'function' || !World?.npc?.grid) return 0;

    const actorX = Number(actor.fetchLocX?.());
    const actorY = Number(actor.fetchLocY?.());
    if (!Number.isFinite(actorX) || !Number.isFinite(actorY)) return 0;

    const targetId = Number(target.fetchId?.());
    let npcs;
    try {
        npcs = fetchNpcsInRadius.call(World, actorX, actorY, 1000) || [];
    }
    catch (error) {
        FailureLog.note('combat.npcs_in_radius', error);
        return 0;
    }
    let applied = 0;

    npcs.forEach((npc) => {
        if (npc?.fetchAttackable?.() !== true || npc.state?.fetchCombats?.() !== true) return;

        const currentTargetId = Number(npc.fetchDestId?.());
        const isCurrentTarget = npc === target
            || (targetId > 0 && currentTargetId === targetId);
        if (!isCurrentTarget || typeof npc.addDamageHate !== 'function') return;

        const level = Math.max(1, Number(npc.fetchLevel?.()) || 1);
        const hate = Math.floor((150 * aggroPoints) / (level + 7));
        if (hate <= 0 || !npc.addDamageHate(session, actor, 0, hate, { attacked: npc === target })) return;
        applied += hate;
    });

    return applied;
}

function applyHeal(session, actor, target, skill, semantic, magicSkill, attack) {
    const usedSpiritshot = !!actor.spiritshotLoaded;
    const usedBlessedSpiritshot = usedSpiritshot && !!actor.blessedSpiritshotLoaded;
    const shotBoostsHeal = magicSkill && C4SkillRules.shotBoostsHeal(semantic.skillType);
    const receivedMultiplier = semantic.skillType === C4SkillRules.HEAL_STATIC ? 1 : EffectStats.multiplier(target, 'gainHpMul');
    const amount = Math.round(Formulas.calcHealAmount(
        semantic.healPower ?? skill.fetchPower(),
        {
            spiritshot: usedSpiritshot && shotBoostsHeal,
            blessedSpiritshot: usedBlessedSpiritshot && shotBoostsHeal
        }
    ) * receivedMultiplier);

    const maxHp = Number(target.fetchMaxHp?.()) || 0;
    const currentHp = Number(target.fetchHp?.()) || 0;
    const nextHp = maxHp > 0 ? Math.min(maxHp, currentHp + amount) : currentHp + amount;
    target.setHp(nextHp);
    refreshVitals(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return Math.max(0, nextHp - currentHp);
}

function applyShot(actor, semantic) {
    if (semantic.skillType === C4SkillRules.SOULSHOT) {
        actor.soulshotLoaded = true;
        return 'soulshot';
    }

    actor.spiritshotLoaded = true;
    actor.blessedSpiritshotLoaded = !!semantic.blessedSpiritshot;
    return actor.blessedSpiritshotLoaded ? 'blessedSpiritshot' : 'spiritshot';
}

function applyHealPercent(session, actor, target, skill, semantic, magicSkill, attack) {
    const power = Number(semantic.healPower ?? skill.fetchPower()) || 0;
    const maxHp = Number(target.fetchMaxHp?.()) || 0;
    const currentHp = Number(target.fetchHp?.()) || 0;
    const amount = Math.round(maxHp * power / 100);
    const nextHp = maxHp > 0 ? Math.min(maxHp, currentHp + amount) : currentHp + amount;
    target.setHp(nextHp);
    refreshVitals(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return Math.max(0, nextHp - currentHp);
}

function applyManaRecharge(session, actor, target, skill, semantic, magicSkill, attack) {
    const amount = Formulas.calcManaRechargeAmount({
        power: semantic.manaPower ?? skill.fetchPower(),
        gainMp: EffectStats.add(target, 'gainMp'),
        casterLevel: actor.fetchLevel?.(),
        targetLevel: target.fetchLevel?.()
    });
    const maxMp = Number(target.fetchMaxMp?.()) || 0;
    const currentMp = Number(target.fetchMp?.()) || 0;
    const nextMp = maxMp > 0 ? Math.min(maxMp, currentMp + amount) : currentMp + amount;
    target.setMp(nextMp);
    refreshVitals(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return Math.max(0, nextMp - currentMp);
}

function applyManaHeal(session, actor, target, skill, semantic, magicSkill, attack) {
    const amount = Math.round(Number(semantic.manaPower ?? skill.fetchPower()) || 0);
    const maxMp = Number(target.fetchMaxMp?.()) || 0;
    const currentMp = Number(target.fetchMp?.()) || 0;
    const nextMp = maxMp > 0 ? Math.min(maxMp, currentMp + amount) : currentMp + amount;
    target.setMp(nextMp);
    refreshVitals(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return Math.max(0, nextMp - currentMp);
}

function applyManaHealPercent(session, actor, target, skill, semantic, magicSkill, attack) {
    const power = Number(semantic.manaHealPercent) || 0;
    const maxMp = Number(target.fetchMaxMp?.()) || 0;
    const currentMp = Number(target.fetchMp?.()) || 0;
    const amount = Math.round(maxMp * power / 100);
    const nextMp = maxMp > 0 ? Math.min(maxMp, currentMp + amount) : currentMp + amount;
    target.setMp(nextMp);
    refreshVitals(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return Math.max(0, nextMp - currentMp);
}

function applyCombatPointHeal(session, actor, target, skill, semantic, magicSkill, attack) {
    const amount = Math.round(Number(skill.fetchPower?.()) || 0);
    const maxCp = Number(target.fetchMaxCp?.()) || 0;
    const currentCp = Number(target.fetchCp?.()) || 0;
    const nextCp = maxCp > 0 ? Math.min(maxCp, currentCp + amount) : currentCp + amount;
    if (typeof target.setCp === 'function') {
        target.setCp(nextCp);
    }
    refreshCp(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return Math.max(0, nextCp - currentCp);
}

// A recall always moves the target, as in C4 (MapRegionTable.getTeleToLocation):
// a Clan Hall escape to the clan's own hall, a Castle escape to the clan's own
// castle when reachable, otherwise to the town by the
// region rule, which sends a character with karma to the region's PK point.
function applyRecall(session, target, semantic) {
    const targetSession = target?.session || (session?.actor === target ? session : null);
    if (
        !targetSession ||
        (semantic.teleportWhereType && !['Town', 'ClanHall', 'Castle'].includes(semantic.teleportWhereType)) ||
        target?.isDead?.() ||
        target?.state?.fetchDead?.() ||
        Number(target?.fetchPrivateStoreType?.() || 0) > 0 ||
        target?.isInOlympiadMode?.()
    ) return false;

    const hall = semantic.teleportWhereType === 'ClanHall'
        ? require('../ClanHall/Runtime').destination(target)
        : null;
    const castle = semantic.teleportWhereType === 'Castle' ? require('../Siege/Runtime').castleDestination(target) : null;
    const coords = hall || castle || invoke('GameServer/World/TownRespawn').restartCoords(target);
    invoke('GameServer/Actor/Generics/TeleportTo')(targetSession, target, coords, { followCompanions: !castle });
    return true;
}

function applyGetPlayer(actor, target, rng = Math.random, updatePosition = null) {
    const targetSession = target?.session;
    if (!actor || !targetSession || target?.isDead?.() || target?.state?.fetchDead?.()) return false;

    const randomOffset = () => Math.floor(Math.max(0, Math.min(0.999999, Number(rng()) || 0)) * 21) - 10;
    const coords = {
        locX: Number(actor.fetchLocX?.()) + randomOffset(),
        locY: Number(actor.fetchLocY?.()) + randomOffset(),
        locZ: Number(actor.fetchLocZ?.())
    };
    if (!Object.values(coords).every(Number.isFinite)) return false;

    target.clearDestId?.();
    target.automation?.abortAll?.(target);
    // A pulled character's cast ends with the move (Lisvus teleToLocation
    // aborts the cast): its timer is cleared too, so it cannot land later.
    target.attack?.abortCast?.(targetSession, target);
    target.unselect?.();
    targetSession.currentTargetId = undefined;
    targetSession.dataSendToMeAndOthers?.(
        ServerResponse.teleportToLocation(target.fetchId(), coords),
        target
    );
    const placeTarget = updatePosition || invoke(path.actor).updatePosition;
    placeTarget(targetSession, target, coords, {
        immediateNpcInfo: true,
        forceRefresh: true
    });
    return true;
}

function applyResurrection(session, target, recovery = 0, helper = session?.actor) {
    if (target?.fetchIsPet?.()) return invoke('GameServer/Npc/SummonControl').revivePet(session, target, recovery);
    if (!target?.state?.fetchDead?.()) return false;
    const targetSession = target.session;
    if (!targetSession) return false;
    invoke(path.actor).revive(targetSession, target, { helper, restoreExpPercent: recovery });
    return true;
}

function applyCombatPointDamage(session, actor, target, skill, semantic, magicSkill, attack) {
    const percent = Math.max(0, Number(semantic.cpDamagePercent ?? skill.fetchPower?.()) || 0);
    const currentCp = Math.max(0, Number(target.fetchCp?.()) || 0);
    const maxCp = Math.max(0, Number(target.fetchMaxCp?.()) || 0);
    const damage = Math.min(currentCp, Math.round(maxCp * percent / 100));
    if (typeof target.setCp === 'function') target.setCp(currentCp - damage);
    refreshCp(session, actor, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return damage;
}

function applyCreateItem(session, actor, semantic) {
    const itemId = Number(semantic.itemConsumeId) || 0;
    const itemCount = Math.max(1, Number(semantic.itemConsumeCount) || 1);
    const createdId = Number(semantic.createItemId) || 0;
    const createdCount = Math.max(0, Number(semantic.createItemCount) || 0);
    const source = actor?.backpack?.fetchItems?.().find((item) => Number(item.fetchSelfId?.()) === itemId && Number(item.fetchAmount?.()) >= itemCount);
    if (!source || !createdId || !createdCount) return [];

    actor.backpack.deleteItem(session, source.fetchId(), itemCount, () => {
        invoke('GameServer/World/World').purchaseItem(session, createdId, createdCount);
    });
    return [{ selfId: createdId, amount: createdCount }];
}

function applyGiveSp(session, actor, target, skill, semantic, magicSkill, attack) {
    const amount = Math.round(Number(skill.fetchPower?.()) || 0);
    const currentSp = Number(target.fetchSp?.()) || 0;
    if (typeof target.setSp === 'function') {
        target.setSp(currentSp + amount);
    }
    EffectTicker.sendUserInfo(session, target);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return amount;
}

function applyCharge(session, actor, skill, semantic, magicSkill, attack) {
    const maxCharges = Math.max(0, Number(semantic.maxCharges ?? skill.fetchPower?.()) || 0);
    const next = increaseCharges(session, actor, 1, maxCharges);
    clearLoadedShot(attack || actor.attack, actor, magicSkill);
    return next;
}

function increaseCharges(session, actor, amount, maxCharges) {
    return ChargeLifecycle.increase(session, actor, amount, maxCharges);
}

function applyDrainSoul(actor, target, crystalItemId) {
    if (target?.fetchAttackable?.() !== true) return false;
    if (target?.isDead?.() || target?.state?.fetchDead?.() === true) return false;

    if (typeof target.addAbsorber === 'function') {
        target.addAbsorber(actor, crystalItemId);
        return true;
    }

    return false;
}

function applySummon(session, actor, target, skill, semantic, magicSkill, attack) {
    const failure = validateSummonUse(actor, target, skill, session);
    if (failure) {
        clearLoadedShot(attack || actor.attack, actor, magicSkill);
        return null;
    }

    if (skill.fetchSummonIsCubic?.()) {
        return consumeSkillItems(session, actor, skill, () => {
            const CubicControl = invoke('GameServer/Skills/CubicControl');
            return cubicRecipients(session, actor, target, skill)
                .map((recipient) => CubicControl.summon(recipient.session || session, recipient, skill, actor))
                .filter(Boolean);
        });
    }

    return consumeSkillItems(session, actor, skill, () => {
        const npcData = fetchSummonNpcData(skill);
        if (!npcData) return null;

        const World = invoke('GameServer/World/World');
        const coords = fetchSummonCoords(actor, target, skill);
        if (skill.fetchTargetKind?.() === 'corpse_mob') {
            World.removeNpcFromGrid(target);
            World.npc.spawns = World.npc.spawns.filter((spawn) => spawn.fetchId?.() !== target?.fetchId?.());
        }

        const npc = placeSummon(session, actor, skill, npcData, coords);
        clearLoadedShot(attack || actor.attack, actor, magicSkill);
        return npc;
    });
}

// Puts a servitor next to its owner: a cast, or a bot coming back near the
// player with the servitor it kept away from the player (hp, remainingLife).
function placeSummon(session, actor, skill, npcData, coords, { hp = null, remainingLife = null } = {}) {
    const Npc = invoke('GameServer/Npc/Npc');
    const World = invoke('GameServer/World/World');
    const npc = new Npc(World.npc.nextId++, {
        ...utils.crushOb(npcData),
        ...coords,
        title: actor.fetchName?.() || '',
        ownerId: actor.fetchId?.() || 0,
        ownerName: actor.fetchName?.() || '',
        summonSkillId: skill.fetchSelfId?.() || 0,
        summonLifeTime: skill.fetchSummonTotalLifeTime?.() || 0,
        isSummon: true
    });
    if (Number(hp) > 0) npc.setHp(Math.min(Number(hp), npc.fetchMaxHp()));

    World.npc.spawns.push(npc);
    World.addNpcToGrid(npc);

    actor.summon = npc;
    session.summon = npc;
    if (require('../Siege/Rules').SIEGE_SUMMONS.includes(Number(skill.fetchSelfId()))) {
        require('../Siege/Runtime').trackSummon(npc, session);
    }

    session.dataSendToMeAndOthers?.(ServerResponse.npcInfo(npc), npc);
    const SummonControl = invoke('GameServer/Npc/SummonControl');
    SummonControl.startFollowOwner(session, actor, npc);
    SummonControl.startLifetime(session, actor, npc, skill);
    if (Number(remainingLife) > 0 && Number.isFinite(npc.summonTimeRemaining)) {
        npc.summonTimeRemaining = Math.min(npc.summonTimeRemaining, Number(remainingLife));
    }
    return npc;
}

function cubicRecipients(session, actor, target, skill) {
    if (skill.fetchTargetKind?.() !== 'party') return [target || actor];

    const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
    const leaderSession = session?.partyCompanion === true && session.followPlayerSession
        ? session.followPlayerSession
        : session;
    const recipients = PartyAwareness.partyActors(leaderSession);
    return recipients.length > 0 ? recipients : [actor];
}

function validateSummonUse(actor, target, skill, session) {
    if (skill.fetchSkillType?.() !== C4SkillRules.SUMMON) {
        return null;
    }

    if (skill.fetchSummonIsCubic?.()) return null;

    const npcId = Number(skill.fetchSummonNpcId?.()) || 0;
    if (!npcId || !fetchSummonNpcData(skill)) {
        return 'Summon template is missing.';
    }

    const activeSummon = actor?.summon || actor?.pet;
    if (activeSummon && activeSummon.state?.fetchDead?.() !== true && activeSummon.isDead?.() !== true) {
        return 'You already have a servitor.';
    }

    if (summonRequiresItems(session, actor, skill) && !hasRequiredSkillItems(actor, skill)) {
        return 'Not enough required items.';
    }

    return null;
}

function fetchSummonNpcData(skill) {
    const npcId = Number(skill.fetchSummonNpcId?.()) || 0;
    if (!npcId) return null;

    const DataCache = invoke('GameServer/DataCache');
    const npcData = ItemTemplateIndex.find(DataCache.npcs, npcId);
    if (npcData) {
        return structuredClone(npcData);
    }

    const fallback = fetchSummonNpcFallback(DataCache, skill);
    if (!fallback) {
        return null;
    }

    const cloned = structuredClone(fallback);
    cloned.selfId = npcId;
    cloned.template.name = summonDisplayName(skill, cloned.template.name);
    return cloned;
}

function fetchSummonNpcFallback(DataCache, skill) {
    const skillData = DataCache.skills == null ? undefined : ItemTemplateIndex.findRequired(DataCache.skills, skill.fetchSelfId?.());
    const currentLevel = Number(skill.fetchLevel?.()) || 1;
    const levelCandidates = (skillData?.levels || [])
        .map((level) => ({
            level: Number(level.level) || 0,
            npc: ItemTemplateIndex.find(DataCache.npcs, level.npcId)
        }))
        .filter((entry) => entry.npc)
        .sort((a, b) => Math.abs(a.level - currentLevel) - Math.abs(b.level - currentLevel));

    if (levelCandidates.length > 0) {
        return levelCandidates[0].npc;
    }

    const name = String(skill.fetchName?.() || '').toLowerCase();
    const fallbackIds = summonFamilyFallbackIds(name);
    return fallbackIds
        .map((id) => ItemTemplateIndex.find(DataCache.npcs, id))
        .find(Boolean) || null;
}

function summonFamilyFallbackIds(name) {
    if (name.includes('panther')) return [12184, 12183, 12182, 12181];
    if (name.includes('unicorn') || name.includes('seraphim')) return [12064, 12357, 12065, 12358];
    if (name.includes('shadow') || name.includes('silhouette')) return [12070, 12366, 12071, 12367];
    if (name.includes('soulless') || name.includes('reanimated') || name.includes('corrupted') || name.includes('cursed man')) return [12070, 12366, 12071, 12367];
    if (name.includes('cat') || name.includes('mew') || name.includes('kat')) return [12006, 12348, 12007, 12349];
    if (name.includes('golem') || name.includes('hog cannon') || name.includes('big boom')) return [12187, 12188, 12189, 12021, 22421];
    return [];
}

function summonDisplayName(skill, fallbackName) {
    const skillName = String(skill.fetchName?.() || '').replace(/^Summon\s+/i, '').trim();
    return skillName || fallbackName;
}

function consumeSkillItems(session, actor, skill, callback) {
    if (!summonRequiresItems(session, actor, skill)) return callback();

    const itemId = Number(skill.fetchItemConsumeId?.()) || 0;
    const count = Number(skill.fetchItemConsumeCount?.()) || 0;
    if (!itemId || count <= 0) {
        return callback();
    }

    const item = actor?.backpack?.fetchItemFromSelfId?.(itemId);
    if (!item || (Number(item.fetchAmount?.()) || 0) < count) {
        return null;
    }

    let result = null;
    actor.backpack.deleteItem(session, item.fetchId(), count, () => {
        result = callback();
    });
    return result;
}

function fetchSummonCoords(actor, target, skill) {
    const anchor = skill.fetchTargetKind?.() === 'corpse_mob' && target ? target : actor;
    const head = Number(actor.fetchHead?.()) || 0;
    const angle = (head / 65535) * Math.PI * 2;
    const distance = Math.max(40, Number(actor.fetchRadius?.()) || 0);

    return {
        locX: Math.round((Number(anchor.fetchLocX?.()) || 0) + Math.cos(angle) * distance),
        locY: Math.round((Number(anchor.fetchLocY?.()) || 0) + Math.sin(angle) * distance),
        locZ: Number(anchor.fetchLocZ?.()) || 0,
        head
    };
}

function applyDrain(session, actor, target, skill, semantic, magicSkill, attack, rng, cubicMAtk = null, damageScale = 1) {
    let damage = 0;

    if (semantic.target === 'corpse_mob') {
        clearLoadedShot(attack || actor.attack, actor, magicSkill);
    } else {
        damage = attack.prepareSkillDamage(actor, target, skill, magicSkill, rng, cubicMAtk);
        if (damageScale !== 1 && damage > 0) {
            damage = Math.max(1, Math.round(damage * damageScale));
        }
    }

    const amount = Formulas.calcDrainHeal({
        damage,
        targetHp: target.fetchHp?.(),
        absorbPart: semantic.absorbPart,
        absorbAbs: semantic.absorbAbs
    });
    const maxHp = Number(actor.fetchMaxHp?.()) || 0;
    const currentHp = Number(actor.fetchHp?.()) || 0;
    const nextHp = maxHp > 0 ? Math.min(maxHp, currentHp + amount) : currentHp + amount;
    actor.setHp(nextHp);
    refreshVitals(session, actor, actor);
    return { damage, heal: Math.max(0, nextHp - currentHp) };
}

function applyEffect(session, target, skill, semantic, source = session?.actor) {
    const durationMs = Number(semantic.durationMs ?? skill.fetchBuffTime()) || 0;
    if (!durationMs || !semantic.effect) return null;

    const dot = dotFromSkill(skill, semantic);
    if (dot) {
        const siegeContext = require('../Siege/Runtime').pvpContext(source, target);
        if (siegeContext) dot.siegeContext = siegeContext;
    }
    const effect = EffectStore.apply(target, {
        key: semantic.effect,
        id: skill.fetchSelfId(),
        level: skill.fetchLevel(),
        name: skill.fetchName(),
        type: semantic.effectType || 'buff',
        negateType: negateTypeFor(semantic),
        magicLevel: semantic.magicLevel,
        category: semantic.effectTrait || semantic.trait || semantic.effect,
        stackFamily: semantic.stackFamily,
        stackOrder: semantic.stackOrder,
        dispellable: semantic.dispellable,
        stats: semantic.stats || {},
        conditionalStats: semantic.conditionalStats || [],
        situationalStats: semantic.situationalStats || [],
        dot,
        manaDot: manaDotFromSkill(skill, semantic),
        manaHot: manaHotFromSkill(skill, semantic),
        hot: hotFromSkill(skill, semantic),
        confusionMobOnly: semantic.confusionMobOnly,
        durationMs
    });

    // A stronger effect already occupies this C4 stack slot. The rejected cast
    // must not restart its DoT/HoT ticker, refresh its icon, or interrupt the
    // target as though the weaker effect had landed.
    if (!effect) return null;

    const buff = BuffCatalog.byTypeOrKey(semantic.effect);
    if (buff && semantic.effectType === 'buff') {
        if (!target.activeBuffs) target.activeBuffs = {};
        target.activeBuffs[buff.key] = Date.now() + durationMs;
    }

    if (effect?.dot) {
        EffectTicker.applyDot(session, effect.dot.siegeContext ? source : session?.actor, target, effect);
    }

    if (effect?.manaDot) {
        EffectTicker.applyManaDot(session, session?.actor, target, effect);
    }

    if (effect?.manaHot) {
        EffectTicker.applyManaHot(session, session?.actor, target, effect);
    }

    if (effect?.hot) {
        EffectTicker.applyHot(session, source, target, effect);
    }

    EffectTicker.scheduleExpiry(session, target, effect);
    EffectRestrictions.interruptOnApply(target?.session || session, target, effect, source);
    if (effect.stats?.immobile === true) {
        // Ultimate Defense, Vengeance, Snipe, and similar stationary stances
        // cancel only locomotion. They must not tear down the actor's attack
        // target or native hit cycle while the actor remains in range.
        target.automation?.abortMovement?.(target, { notifyClient: false });
        EffectRestrictions.stopMovement(target?.session || session, target);
    }
    // A displaced Silent Move source leaves actor.silentMoving stale (NpcAggro
    // reads it first); recompute it from the store, then refresh as before.
    const displacedSilentMoving = effect.removedEffects.find((removed) => removed.stats?.silentMoving);
    if (displacedSilentMoving) invoke('GameServer/Skills/ToggleSkills').cleanupState(target?.session || session, target, displacedSilentMoving);
    if (hasStats(effect) || effect.removedEffects.some(hasStats)) {
        refreshStats(target?.session || session, target);
    }
    refreshEffects(session, target);
    return effect;
}

function applySeed(session, actor, target, skill, semantic) {
    if (!target || !semantic.effect) return null;
    const durationMs = Math.max(1, Number(semantic.seedDurationMs) || 5000);
    const allSeeds = EffectStore.list(target).filter((effect) => effect.category === 'element_seed');
    allSeeds.forEach((effect) => {
        effect.expiresAt = Date.now() + durationMs;
        EffectTicker.scheduleExpiry(session, target, effect);
    });

    const existing = allSeeds.find((effect) => Number(effect.id) === Number(skill.fetchSelfId()));
    if (existing) {
        existing.stats.seedPower = Math.max(1, Number(existing.stats?.seedPower) || 1) + 1;
        existing.expiresAt = Date.now() + durationMs;
        EffectTicker.scheduleExpiry(session, target, existing);
        EffectTicker.refreshEffects(session, target);
        return existing;
    }

    const effect = EffectStore.apply(target, {
        key: semantic.effect,
        id: skill.fetchSelfId(),
        level: skill.fetchLevel(),
        name: skill.fetchName(),
        type: semantic.effectType || 'debuff',
        category: 'element_seed',
        dispellable: true,
        stats: { seedPower: 1 },
        durationMs
    });
    EffectTicker.scheduleExpiry(session, target, effect);
    EffectTicker.refreshEffects(session, target);
    return effect;
}

function seedPower(target, skillId) {
    return Math.max(0, Number(EffectStore.list(target)
        .find((effect) => Number(effect.id) === Number(skillId))?.stats?.seedPower) || 0);
}

function applyCleanse(session, target, semantic) {
    const removed = [];
    (semantic.cleanse || []).forEach((entry) => {
        if (entry.skillId) {
            removed.push(...EffectStore.removeBySkillId(target, entry.skillId, entry.maxLevel ?? Infinity));
            return;
        }
        removed.push(...EffectStore.removeByCategory(target, entry.category, entry.maxLevel ?? Infinity));
    });
    if (removed.length) {
        cleanupRemovedState(session, target, removed);
        if (removed.some(hasStats)) {
            refreshStats(target?.session || session, target);
        }
        refreshEffects(session, target);
    }
    return removed;
}

// Dispel paths remove toggles too: clear their actor flags (Silent Move,
// Fake Death) the same way a manual toggle-off does.
function cleanupRemovedState(session, target, removed) {
    removed.forEach((effect) => ToggleSkills.cleanupState(target?.session || session, target, effect));
}

function applyCancel(session, target, semantic, rng) {
    const removed = [];
    const maxToRemove = Number(semantic.maxCancelled) || 0;
    EffectStore.list(target, { includeBuffs: true, includeDebuffs: false }).forEach((effect) => {
        if (effect.dispellable === false) return;
        if (maxToRemove > 0 && removed.length >= maxToRemove) return;

        const rate = Math.max(25, Math.min(75, 150 / (1 + (Number(effect.level) || 1))));
        if (rng() * 100 < rate && EffectStore.remove(target, effect.key)) {
            removed.push(effect);
        }
    });
    if (removed.length) {
        cleanupRemovedState(session, target, removed);
        if (removed.some(hasStats)) {
            refreshStats(target?.session || session, target);
        }
        refreshEffects(session, target);
    }
    return removed;
}

function dotFromSkill(skill, semantic) {
    return HitRules.dotOf(semantic, skill.fetchLevel(), skill.fetchPower());
}

function hotFromSkill(skill, semantic) {
    if (!semantic.hot) return null;
    return {
        count: semantic.hot.count,
        intervalMs: semantic.hot.intervalMs,
        heal: semantic.hot.heal ?? skill.fetchPower()
    };
}

function manaDotFromSkill(skill, semantic) {
    if (!semantic.manaDot) return null;
    return {
        count: semantic.manaDot.count,
        intervalMs: semantic.manaDot.intervalMs,
        damage: semantic.manaDot.damage ?? damageByLevel(skill, semantic.manaDot) ?? skill.fetchPower()
    };
}

function manaHotFromSkill(skill, semantic) {
    if (!semantic.manaHot) return null;
    return {
        count: semantic.manaHot.count,
        intervalMs: semantic.manaHot.intervalMs,
        heal: semantic.manaHot.heal ?? skill.fetchPower()
    };
}

function damageByLevel(skill, dot) {
    if (!dot.damageByLevel) return null;
    const values = dot.damageByLevel;
    const index = Math.max(0, Math.min(values.length - 1, (Number(skill.fetchLevel()) || 1) - 1));
    return values[index];
}

function calcAggroDamage(skill, target) {
    const power = Math.max(0, Number(skill.fetchPower?.()) || 0);
    const level = Math.max(1, Number(target.fetchLevel?.()) || 1);
    return Math.floor((150 * power) / (level + 7));
}

function rollBlow(actor, target, semantic, attack, rng) {
    const behind = attack?.isBehindTarget?.(actor, target) === true;
    // The position alone (HitRules.blowLandChance): at no rate a blow that
    // needs no critical is whole (it lands, no roll); at the base rate a
    // failed position is none (no roll). Only a critical's roll reads the
    // facing, DEX and rates.
    if (HitRules.blowLandChance(semantic, { behind, rateMul: 0 }) >= 100) return true;
    if (!(HitRules.blowLandChance(semantic, { behind }) > 0)) return false;
    const front = !behind && attack?.isFacing?.(target, actor, 120) === true;
    return HitRules.blowLands(semantic, { dex: EffectStats.baseStat(actor, 'DEX', 20), behind, front,
        rateMul: EffectStats.multiplier(actor, 'blowRateMul')
            * EffectStats.situationalMultiplier(actor, 'blowRateMul', { behind, front }) }, rng);
}

function applyNegate(session, target, semantic) {
    const negateStats = new Set((semantic.negateStats || []).map((stat) => String(stat).toUpperCase()));
    const negatePower = Math.max(0, Number(semantic.negatePower) || 0);
    const removed = [];
    const matches = (effect) => {
        const category = String(effect.category || effect.key || '').toUpperCase();
        const negateType = String(effect.negateType || inferNegateType(effect, category)).toUpperCase();
        const typeMatches = negateStats.has(negateType)
            || negateStats.has(category)
            || (negateStats.has('STUN') && category === 'SHOCK')
            || (negateStats.has('MUTE') && (category === 'PHYSICAL_MUTE' || category === 'MAGIC_MUTE'));
        if (!typeMatches) return false;
        return negatePower <= 0 || !effect.magicLevel || (effect.magicLevel / 10) <= negatePower;
    };

    EffectStore.list(target).forEach((effect) => {
        if (effect.dispellable === false || !matches(effect)) return;
        if (EffectStore.remove(target, effect.key)) removed.push(effect);
    });
    if (removed.length) {
        cleanupRemovedState(session, target, removed);
        if (removed.some(hasStats)) refreshStats(target?.session || session, target);
        refreshEffects(session, target);
    }
    return removed;
}

function applyBane(session, target, semantic, rng) {
    const removed = [];
    const baneStackFamilies = new Set(semantic.baneStackFamilies || []);

    EffectStore.list(target, { includeBuffs: true, includeDebuffs: false }).forEach((effect) => {
        if (effect.dispellable === false || !baneStackFamilies.has(effect.stackFamily)) return;
        const rate = Math.max(40, Math.min(95, 180 / (1 + (Number(effect.level) || 1))));
        if (rng() * 100 < rate && EffectStore.remove(target, effect.key)) removed.push(effect);
    });

    if (removed.length) {
        cleanupRemovedState(session, target, removed);
        if (removed.some(hasStats)) refreshStats(target?.session || session, target);
        refreshEffects(session, target);
    }
    return removed;
}

function negateTypeFor(semantic) {
    if (semantic.operateType === 'toggle') return 'CONT';
    if (semantic.skillType === C4SkillRules.HOT) return 'HOT';
    if (semantic.skillType === C4SkillRules.MANA_HOT) return 'MPHOT';
    if (semantic.skillType === C4SkillRules.HEAL_HOT) return 'HOT';
    if (semantic.effectType === 'buff') return 'BUFF';
    return inferNegateType({ type: semantic.effectType }, semantic.effectTrait || semantic.trait || semantic.effect);
}

function inferNegateType(effect, rawCategory = effect?.category || effect?.key) {
    const category = String(rawCategory || '').toUpperCase();
    if (category === 'SHOCK') return 'STUN';
    if (category === 'PHYSICAL_MUTE' || category === 'MAGIC_MUTE' || category === 'SILENCE') return 'MUTE';
    if (['STUN', 'SLEEP', 'ROOT', 'PARALYZE', 'FEAR', 'CONFUSION', 'POISON', 'BLEED', 'WEAKNESS'].includes(category)) {
        return category;
    }
    return effect?.type === 'buff' ? 'BUFF' : 'DEBUFF';
}

function reflectsSkill(actor, target, magicSkill, rng) {
    if (!actor || !target || actor === target || actor.fetchIsRaidBoss?.() === true) return false;
    const stat = magicSkill ? 'reflectSkillMagic' : 'reflectSkillPhysic';
    return EffectStats.add(target, stat) > rng() * 100;
}

function clearTargetState(session, target) {
    target.clearDestId?.();
    target.automation?.abortAll?.(target, { notifyClient: false });
    target.attack?.clearTimers?.();
    target.attack?.resetQueuedEvent?.();
    target.state?.setHits?.(false);
    target.state?.setCasts?.(false);
    target.state?.setCombats?.(false);
    if (typeof target.abortCombatState === 'function') {
        const safeSession = session?.dataSendToMeAndOthers ? session : { dataSendToMeAndOthers() {} };
        target.abortCombatState(safeSession);
    }
}

function clearNpcAggro(session, target, actor) {
    if (typeof target?.abortCombatState !== 'function') return false;
    if (actor && typeof target.fetchDestId === 'function' && Number(target.fetchDestId()) !== Number(actor.fetchId?.())) return false;
    target.clearAggroList?.();
    target.abortCombatState(session);
    return true;
}


function optionalBaseStat(target, stat) {
    const getter = `fetch${stat[0]}${stat.slice(1).toLowerCase()}`;
    if (typeof target?.[getter] !== 'function') return undefined;
    const raw = Number(target[getter]());
    if (!Number.isFinite(raw) || raw <= 0) return undefined;
    return EffectStats.baseStat(target, stat, raw);
}

function resistEffect(actor, target, skill, semantic, magicSkill, rng) {
    const chance = HitRules.effectLandChance(semantic, magicSkill, {
        level: actor.fetchLevel?.(), mAtk: actor.fetchCollectiveMAtk?.(), soulshot: !!actor.soulshotLoaded,
        spiritshot: !!actor.spiritshotLoaded, blessedSpiritshot: !!actor.blessedSpiritshotLoaded
    }, {
        level: target.fetchLevel?.(),
        mDef: target.fetchCollectiveMDef?.(),
        con: optionalBaseStat(target, 'CON'),
        men: optionalBaseStat(target, 'MEN'),
        wit: optionalBaseStat(target, 'WIT')
    },
    traitResistModifier(target, semantic.effectTrait || semantic.trait));
    return !(chance >= rng() * 100);
}

function traitResistModifier(target, trait) {
    const family = HitRules.resistStats(trait);
    return HitRules.traitResistModifier(EffectStats.add(target, family.resist), EffectStats.multiplier(target, family.vulnerability, 1));
}

function applyLethal(actor, target, skill, semantic, rng, result) {
    const kind = target.fetchKind?.();
    const strike = HitRules.lethalStrike(semantic, { level: actor.fetchLevel?.() }, {
        level: target.fetchLevel?.(), hp: target.fetchHp?.(), maxHp: target.fetchMaxHp?.(),
        guarded: target.fetchIsRaidBoss?.() === true || kind === 'Boss' || kind === 'Door' || kind === 'SiegeFlag'
    }, skill.fetchLevel?.(), rng);
    if (!strike) return false;
    // A lethal strike leaves the target at 1 HP and 1 CP after the hit (Attack.applyRemoteCastEffect).
    if (strike.kind === 'lethal') result.forceLethalVitals = true;
    else result.damage = Math.max(result.damage, (Number(target.fetchHp?.()) || 0) - strike.hp);
    return true;
}

function isOffensive(semantic) {
    return semantic.target !== 'self' && semantic.effectType !== 'buff';
}


function isAttackableNpc(target) {
    return target?.fetchAttackable?.() === true;
}

function isUndead(target) {
    return target?.fetchUndead?.() === true;
}

function clearLoadedShot(attack, actor, magicSkill) {
    if (attack?.clearLoadedShot) attack.clearLoadedShot(actor, magicSkill);
    else if (magicSkill) {
        actor.spiritshotLoaded = false;
        actor.blessedSpiritshotLoaded = false;
    }
    else actor.soulshotLoaded = false;
}

function refreshVitals(session, actor, target) {
    if (target?.statusUpdateVitals) {
        target.statusUpdateVitals(target);
    } else if (actor?.statusUpdateVitals) {
        actor.statusUpdateVitals(target);
    }

    if (target?.session && target.session !== session && target.session.actor?.statusUpdateVitals) {
        target.session.actor.statusUpdateVitals(target);
    }
}

function refreshCp(session, actor, target) {
    const packet = ServerResponse.statusUpdate(target.fetchId(), [
        { id: 0x21, value: Math.round(Number(target.fetchCp?.()) || 0) }
    ]);
    if (target?.session?.dataSendToMe) {
        target.session.dataSendToMe(packet);
    } else if (target === session?.actor && session?.dataSendToMe) {
        session.dataSendToMe(packet);
    } else if (actor?.statusUpdateVitals) {
        actor.statusUpdateVitals(target);
    }
}

function refreshEffects(session, target) {
    // One refresh for skills and expiry: EffectTicker also skips NpcInfo for dead/removed NPCs.
    EffectTicker.refreshEffects(session, target);
}

// One stat refresh for skills and expiry.
function refreshStats(session, target) {
    EffectTicker.refreshStats(session, target);
}

function hasStats(effect) {
    return Object.keys(effect?.stats || {}).length > 0 || effect?.conditionalStats?.length > 0;
}

function applyBalanceLife(session) {
    const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
    // A companion can cast this skill too; PartyAwareness is rooted at the leader.
    const leaderSession = session?.followPlayerSession || session;
    const members = PartyAwareness.partyActors(leaderSession).filter((member) => !member.isDead?.());
    if (!members.length) return 0;
    const fraction = members.reduce((total, member) => total + (member.fetchHp() / member.fetchMaxHp()), 0) / members.length;
    members.forEach((member) => { member.setHp(Math.floor(member.fetchMaxHp() * fraction)); member.statusUpdateVitals?.(member); });
    return fraction;
}

module.exports = {
    execute,
    placeSummon,
    fetchSummonNpcData,
    fetchSummonCoords,
    applyGetPlayer,
    seedPower,
    validateSummonUse,
    hasRequiredSkillItems
};
