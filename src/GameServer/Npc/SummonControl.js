const ServerResponse = invoke('GameServer/Network/Response');
const World = invoke('GameServer/World/World');
const Formulas = invoke('GameServer/Formulas');
const NpcSkills = invoke('GameServer/Npc/NpcSkills');

const SummonSkillActions = new Map([
    [0x20, { skillId: 4230, target: 'selected', approach: true }], // Wild Hog Cannon - Mode Change
    [0x29, { skillId: 4230, target: 'selected', approach: true }], // Wild Hog Cannon - Attack
    [0x24, { skillId: 4259, target: 'selected', approach: true }], // Soulless - Toxic Smoke
    [0x27, { skillId: 4138, target: 'corpse', approach: true }],   // Soulless - Parasite Burst
    [0x2a, { skillId: 4378, target: 'self' }],     // Kai the Cat - Self Damage Shield
    [0x2b, { skillId: 4137, target: 'selected', approach: true }], // Unicorn Merrow - Hydro Screw
    [0x2c, { skillId: 4139, target: 'self' }],     // Big Boom - Boom Attack
    [0x2d, { skillId: 4025, target: 'owner', approach: true }],    // Unicorn Boxer - Master Recharge
    [0x2e, { skillId: 4261, target: 'selected', approach: true }], // Mew the Cat - Mega Storm Strike
    [0x2f, { skillId: 4260, target: 'selected', approach: true }], // Silhouette - Steal Blood
    [0x30, { skillId: 4068, target: 'selected', approach: true }], // Mechanic Golem - Mech. Cannon
    [1000, { skillId: 4079, target: 'selected', approach: true }], // Siege Golem - Siege Hammer
    [1003, { skillId: 4710, target: 'selected', approach: true }], // Wind Hatchling/Strider - Wild Stun
    [1004, { skillId: 4711, target: 'self' }],     // Wind Hatchling/Strider - Wild Defense
    [1005, { skillId: 4712, target: 'selected', approach: true }], // Star Hatchling/Strider - Bright Burst
    [1006, { skillId: 4713, target: 'self' }],    // Star Hatchling/Strider - Bright Heal
    [1007, { skillId: 4699, target: 'owner', approach: true }],
    [1008, { skillId: 4700, target: 'owner', approach: true }],
    [1009, { skillId: 4701, target: 'owner', approach: true }],
    [1010, { skillId: 4702, target: 'owner', approach: true }],
    [1011, { skillId: 4703, target: 'owner', approach: true }],
    [1012, { skillId: 4704, target: 'owner', approach: true }],
    [1013, { skillId: 4705, target: 'selected', approach: true }], // Nightshade - Curse of Shade
    [1014, { skillId: 4706, target: 'self' }],                     // Nightshade - Mass Curse of Shade
    [1015, { skillId: 4707, target: 'partyMember', approach: true }], // Nightshade - Shade Sacrifice
    [1016, { skillId: 4709, target: 'selected', approach: true }],
    [1017, { skillId: 4708, target: 'selected', approach: true }]
]);

const FollowDistance = 80;
const FollowTickMs = 500;
const InteractionDistance = 150;

function isBotSummonSession(session) {
    return session?.botSession === true || session?.constructor?.name === 'BotSession';
}

function activeSummon(actor) {
    if (actor.fetchMounted?.() === true || actor.mounted === true) return null;
    return [actor.summon, actor.pet].find((summon) => (
        summon && summon.state?.fetchDead?.() !== true && summon.isDead?.() !== true
    )) || null;
}

function distance2d(src, dst) {
    const dx = (Number(src?.fetchLocX?.()) || 0) - (Number(dst?.fetchLocX?.()) || 0);
    const dy = (Number(src?.fetchLocY?.()) || 0) - (Number(dst?.fetchLocY?.()) || 0);
    return Math.sqrt(dx * dx + dy * dy);
}

function ensureTimerBag(summon) {
    if (!summon.timer) summon.timer = {};
}

function clearFollowTimer(summon) {
    if (!summon) return;
    clearInterval(summon.timer?.followOwner);
    if (summon.timer) summon.timer.followOwner = undefined;
}

function clearResumeTimer(summon) {
    if (!summon) return;
    clearTimeout(summon.timer?.summonResume);
    if (summon.timer) summon.timer.summonResume = undefined;
}

function clearLifetimeTimer(summon) {
    if (!summon) return;
    clearInterval(summon.timer?.summonLifetime);
    if (summon.timer) summon.timer.summonLifetime = undefined;
}

function clearPetFeedTimer(pet) {
    if (!pet) return;
    clearInterval(pet.timer?.petFeed);
    if (pet.timer) pet.timer.petFeed = undefined;
}

function tickPetFeed(session, actor, pet) {
    if (!pet?.fetchIsPet?.() || actor.pet !== pet || pet.state?.fetchDead?.() === true) {
        clearPetFeedTimer(pet);
        return;
    }

    if (pet.ownerSession && pet.petData?.version === 1) {
        invoke('GameServer/Pets/PetRuntime').feedTick(pet).catch(error => utils.infoWarn('Pet', 'feed tick: %s', error.message));
        return;
    }
    const active = pet.controlMode === 'attack' || pet.state?.fetchHits?.() === true;
    const consume = Number(active ? pet.petData?.feedBattle : pet.petData?.feedNormal) || 0;
    if (consume <= 0) return;

    pet.setCurrentFeed?.(Math.max(0, (Number(pet.fetchCurrentFeed?.()) || 0) - consume));
    const currentFeed = Number(pet.fetchCurrentFeed?.()) || 0;
    const maxFeed = Number(pet.fetchMaxFeed?.()) || 0;
    const hungry = maxFeed > 0 && currentFeed < maxFeed * 0.55;
    if (pet.fetchStateRun?.() !== !hungry) {
        pet.setStateRun?.(!hungry);
        session.dataSendToMeAndOthers?.(ServerResponse.walkAndRun(pet.fetchId(), hungry ? 0 : 1), pet);
    }
    invoke('GameServer/Npc/Generics/BroadcastVitals')(pet);
}

function startPetFeed(session, actor, pet) {
    if (!pet?.fetchIsPet?.() || !pet.fetchCurrentFeed || !pet.setCurrentFeed) return;
    ensureTimerBag(pet);
    clearPetFeedTimer(pet);
    pet.timer.petFeed = setInterval(() => tickPetFeed(session, actor, pet), 10000);
    pet.timer.petFeed.unref?.();
}

function sendStopMove(session, summon) {
    session?.dataSendToMeAndOthers?.(ServerResponse.stopMove(summon.fetchId(), {
        locX: summon.fetchLocX(),
        locY: summon.fetchLocY(),
        locZ: summon.fetchLocZ(),
        head: summon.fetchHead()
    }), summon);
}

function stop(session, summon) {
    delete summon.attackTargetId;
    summon.skillCastGeneration = (Number(summon.skillCastGeneration) || 0) + 1;
    summon.controlMode = 'idle';
    summon.followOwner = false;
    clearFollowTimer(summon);
    clearResumeTimer(summon);
    summon.attack?.clearTimers?.();
    summon.automation.abortAll(summon);
    summon.state.setHits(false);
    summon.state.setCasts(false);
    sendStopMove(session, summon);
}

// Lifetime a servitor loses per second while idle (C4 data, 1 s when unset).
function timeLostIdle(skill) {
    return Number(skill.fetchSummonTimeLostIdle?.()) || 1000;
}

function startLifetime(session, actor, summon, skill) {
    const total = Number(skill.fetchSummonTotalLifeTime?.()) || 0;
    if (total <= 0) return;

    ensureTimerBag(summon);
    clearLifetimeTimer(summon);
    summon.summonTimeRemaining = total;
    summon.summonTotalLifeTime = total;
    summon.summonTimeLostIdle = timeLostIdle(skill);
    summon.summonTimeLostActive = Number(skill.fetchSummonTimeLostActive?.()) || summon.summonTimeLostIdle;
    const botOwned = isBotSummonSession(session)
        && !require('../Siege/Rules').SIEGE_SUMMONS.includes(Number(skill.fetchSelfId?.()));
    summon.summonItemConsumeId = botOwned ? 0 : Number(skill.fetchOngoingItemConsumeId?.()) || 0;
    summon.summonItemConsumeCount = botOwned ? 0 : Number(skill.fetchOngoingItemConsumeCount?.()) || 0;
    summon.summonItemConsumeSteps = botOwned ? 0 : Number(skill.fetchOngoingItemConsumeSteps?.()) || 0;
    summon.summonNextItemConsumeTime = summon.summonItemConsumeId && summon.summonItemConsumeSteps > 0
        ? total - total / (summon.summonItemConsumeSteps + 1)
        : -1;

    summon.timer.summonLifetime = setInterval(() => tickLifetime(session, actor, summon), 1000);
    summon.timer.summonLifetime.unref?.();
}

function tickLifetime(session, actor, summon) {
    // Session teardown clears session.actor after actor.destructor(). A timer
    // already queued by the event loop must become inert instead of touching
    // Backpack.deleteItem with a disconnected session.
    if (!session?.actor || session.actor !== actor || !summon || (actor.summon !== summon && actor.pet !== summon)) {
        clearLifetimeTimer(summon);
        return;
    }

    const oldRemaining = Number(summon.summonTimeRemaining) || 0;
    const active = summon.controlMode === 'attack' || summon.state?.fetchHits?.() === true;
    const loss = active ? summon.summonTimeLostActive : summon.summonTimeLostIdle;
    summon.summonTimeRemaining = oldRemaining - Math.max(0, Number(loss) || 0);

    if (summon.summonTimeRemaining < 0) {
        unsummon(session, actor, summon);
        return;
    }

    if (
        summon.summonNextItemConsumeTime >= 0 &&
        summon.summonTimeRemaining <= summon.summonNextItemConsumeTime &&
        oldRemaining > summon.summonNextItemConsumeTime
    ) {
        const step = (Number(summon.summonTotalLifeTime) || oldRemaining) / (summon.summonItemConsumeSteps + 1);
        summon.summonNextItemConsumeTime -= step;
        const item = actor.backpack?.fetchItemFromSelfId?.(summon.summonItemConsumeId);
        if (!item || Number(item.fetchAmount?.()) < summon.summonItemConsumeCount) {
            unsummon(session, actor, summon);
            return;
        }
        actor.backpack.deleteItem(session, item.fetchId(), summon.summonItemConsumeCount, () => {});
    }
}

function scheduleFollowStep(session, actor, summon) {
    if (summon.controlMode !== 'follow' || summon.followOwner !== true) return;
    if (actor.state?.fetchDead?.() === true || actor.isDead?.() === true) {
        stop(session, summon);
        return;
    }
    if (summon.state.fetchCasts?.() || summon.state.fetchHits?.() || summon.state.inMotion?.()) return;
    if (distance2d(summon, actor) <= FollowDistance + Math.max(0, Number(actor.fetchRadius?.()) || 0)) return;

    summon.automation.scheduleAction(session, summon, actor, FollowDistance, () => {
        if (summon.controlMode !== 'follow' || summon.followOwner !== true) return;
        summon.setLocXYZ(summon.automation.actionStopCoords(summon, actor, FollowDistance));
        summon.state.setHits(false);
    });
}

function startFollowOwner(session, actor, summon) {
    ensureTimerBag(summon);
    // Replace an active chase immediately; its old arrival must not stop a
    // later follow command or leave the client running towards the old mob.
    stop(session, summon);
    if (summon.fetchStateRun?.() !== true) {
        summon.setStateRun?.(true);
        session?.dataSendToMeAndOthers?.(ServerResponse.walkAndRun(summon.fetchId(), 1), summon);
    }
    summon.controlMode = 'follow';
    summon.followOwner = true;

    const tick = () => {
        // An interrupt can cancel a cast approach before its arrival callback.
        if (summon.controlMode === 'cast' && !summon.state.fetchCasts?.() &&
            !summon.state.inMotion?.() && !summon.timer.summonResume) summon.controlMode = 'follow';
        scheduleFollowStep(session, actor, summon);
    };
    tick();
    summon.timer.followOwner = setInterval(tick, FollowTickMs);
    summon.timer.followOwner.unref?.();
}

function toggleFollowOwner(session, actor, summon) {
    if (summon.followOwner === true && summon.controlMode === 'follow') {
        stop(session, summon);
        return;
    }

    startFollowOwner(session, actor, summon);
}

function selectedTarget(actor) {
    const targetId = actor.fetchDestId?.();
    if (targetId === undefined || targetId === null) return Promise.resolve(null);
    return World.fetchNpc(targetId).catch(() => World.fetchUser(targetId).catch(() => null));
}

function moveToTarget(session, actor, summon) {
    summon.skillCastGeneration = (Number(summon.skillCastGeneration) || 0) + 1;
    selectedTarget(actor).then((target) => {
        if (!target || target === summon) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        clearFollowTimer(summon);
        clearResumeTimer(summon);
        summon.skillCastGeneration = (Number(summon.skillCastGeneration) || 0) + 1;
        summon.controlMode = 'move';
        summon.followOwner = false;
        summon.attack?.clearTimers?.();
        summon.automation.scheduleAction(session, summon, target, 0, () => {
            summon.setLocXYZ(summon.automation.actionStopCoords(summon, target, 0));
        });
    });
}

function attack(session, actor, summon) {
    if (Number(summon.fetchSummonSkillId?.()) === 301) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    summon.skillCastGeneration = (Number(summon.skillCastGeneration) || 0) + 1;
    selectedTarget(actor).then((target) => {
        if (!target || target === summon) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        if (!isValidEnemyTarget(actor, target)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        clearFollowTimer(summon);
        clearResumeTimer(summon);
        summon.skillCastGeneration = (Number(summon.skillCastGeneration) || 0) + 1;
        summon.controlMode = 'attack';
        summon.attackTargetId = target.fetchId();
        summon.followOwner = false;
        summon.attack?.clearTimers?.();

        const attackRange = Math.max(
            0,
            Number(summon.fetchAtkRadius?.()) || 0,
            Number(target.fetchRadius?.()) || 0
        );

        summon.automation.scheduleAction(session, summon, target, attackRange, () => {
            attackTick(session, summon, target);
        }, { collisionAware: true, action: 'attack' });
    });
}

// Whether the pet can land a hit on target (its attack order is the caller's;
// ordered: it was given this tick and has not started): not a pet that never
// attacks (attack), not a stopped one: stunned, asleep, rooted out of reach, or
// short of the mob with no swing or run going.
function canTake(summon, target, ordered = false) {
    if (Number(summon.fetchSummonSkillId?.()) === 301) return false;
    const Restrictions = invoke('GameServer/Effects/EffectRestrictions'); // lazy: as in attackTick, a summon's actor modules load after this one.
    if (!Restrictions.canAttack(summon)) return false;
    const AttackRange = invoke('GameServer/Actor/AttackRange'); // lazy: as EffectRestrictions above.
    if (AttackRange.isWithinRange(summon, target, Math.max(0, Number(summon.fetchAtkRadius?.()) || 40))) return true;
    if (!Restrictions.canMove(summon)) return false;
    return ordered || summon.state?.fetchHits?.() === true || summon.state?.inMotion?.() === true;
}

function attackTick(session, summon, target) {
    if (!target || summon.controlMode !== 'attack' || summon.isDead?.()) {
        stop(session, summon);
        return;
    }

    if (target.isDead?.() || target.state?.fetchDead?.() === true) {
        const owner = session?.actor;
        if (owner && (owner.summon === summon || owner.pet === summon)) {
            startFollowOwner(session, owner, summon);
        } else {
            stop(session, summon);
        }
        return;
    }

    const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
    if (!isValidEnemyTarget(session.actor, target) || !Restrictions.canAttack(summon)) {
        stop(session, summon);
        return;
    }
    const range = Math.max(0, Number(summon.fetchAtkRadius?.()) || 40);
    const AttackRange = invoke('GameServer/Actor/AttackRange');
    if (!AttackRange.isWithinRange(summon, target, range)) {
        summon.state.setHits(false);
        if (!Restrictions.canMove(summon)) { stop(session, summon); return; }
        summon.automation.scheduleAction(session, summon, target, range,
            () => attackTick(session, summon, target), { collisionAware: true, action: 'attack' });
        return;
    }

    const Attack = invoke('GameServer/Actor/Attack');
    const attackHelper = new Attack();
    const speed = Formulas.calcMeleeAtkTime(summon.fetchCollectiveAtkSpd());
    const hitLanded = Formulas.calcHitChance(summon, target, Math.random, attackHelper.positionContext(summon, target));
    const hit = attackHelper.prepareNpcMeleeHit(summon, target, hitLanded);

    invoke('GameServer/Bot/AI/BotMobCompetition').record(summon, target);
    session.dataSendToMeAndOthers(ServerResponse.attack(summon, target.fetchId(), hit), summon);
    invoke('GameServer/Actor/CombatStance').scheduleIdleStop(session, summon);
    summon.state.setHits(true);
    invoke('GameServer/Actor/PvpFlag').attack(session, summon, target);

    summon.attack.queueTimer(() => {
        if (summon.controlMode !== 'attack' || summon.isDead?.()
            || target.isDead?.() || target.state?.fetchDead?.() === true) return;
        if (!isValidEnemyTarget(session.actor, target) || !Restrictions.canAttack(summon) ||
            AttackRange.lostFromView(summon, target)) return;
        if (hitLanded) {
            const { damage, reflected } = attackHelper.meleeDamage(summon, target, hit.damage);
            attackHelper.tryBreakCast(target, damage);
            if (target.fetchKind) invoke(path.npc).receivedHit(session, summon, target, damage);
            else invoke(path.actor).receivedHit(session, target, damage, { source: summon });
            attackHelper.applyReflectedDamage(session, summon, target, reflected);
            attackHelper.applyDamageAbsorb(session, summon, damage);
        } else if (!target.fetchKind) invoke('GameServer/Bot/AI/BotPvpThreats').record(target, summon);
    }, speed * 0.644);

    summon.attack.queueTimer(() => {
        summon.state.setHits(false);
        if (summon.controlMode !== 'attack' || summon.isDead?.()) return;
        attackTick(session, summon, target);
    }, speed);
}

// A bot coming back near the player keeps the servitor it had away from the
// player (ColdCombatProfile.capture -> BackgroundResolver.persistedSummon):
// the same skill, HP and remaining life, without a new cast.
function restoreFromCold(session, actor, saved, now = Date.now()) {
    if (!saved?.active || activeSummon(actor)) return null;
    const remaining = Number(saved.expiresAt) - now;
    if (!(remaining > 0)) return null;
    const skill = actor.skillset?.fetchSkill?.(Number(saved.skillId));
    if (!skill) return null;
    const Effects = invoke('GameServer/Skills/C4SkillEffects');
    const npcData = Effects.fetchSummonNpcData(skill);
    if (!npcData) return null;
    return Effects.placeSummon(session, actor, skill, npcData, Effects.fetchSummonCoords(actor, null, skill),
        { hp: saved.hp, remainingLife: remaining * timeLostIdle(skill) / 1000 });
}

function unsummon(session, actor, summon) {
    if (actor.pet === summon && (actor.fetchMounted?.() || actor.mounted)) invoke('GameServer/Pets/PetMount').set(actor,false);
    stop(session, summon);
    clearLifetimeTimer(summon);
    clearPetFeedTimer(summon);
    invoke('GameServer/Actor/CombatStance').clear(summon);
    summon.destructor?.(session);
    clearTimeout(summon.timer?.petCorpse);
    if (summon.ownerSession && summon.petData?.version === 1) {
        const item = actor.backpack?.fetchItemRaw(summon.fetchPetControlItemObjectId());
        const saved = Promise.resolve(summon.inventoryTail).then(() => invoke('GameServer/Pets/PetRuntime').persist(summon, actor));
        summon.teardownTail = saved.then(() => { if (item) item.petInUse = false; }).catch(() => {});
        summon.persistTail = summon.teardownTail;
    } else if (summon.fetchPetControlItemObjectId?.()) {
        const controlItem = actor.backpack?.fetchItemRaw?.(summon.fetchPetControlItemObjectId());
        const petData = {
            ...(summon.petData || controlItem?.fetchPetData?.() || {}),
            hp: summon.fetchHp?.(),
            mp: summon.fetchMp?.(),
            level: summon.fetchLevel?.(),
            currentFeed: summon.fetchCurrentFeed?.() ?? 0
        };
        controlItem?.setPetData?.(petData);
        invoke('Database').updateItemPetData?.(actor.fetchId(), controlItem?.fetchId?.(), petData).catch?.((err) => {
            utils.infoWarn('Pet', 'failed to persist pet state: %s', err.message);
        });
    }
    World.removeNpcFromGrid?.(summon);
    const spawnIndex = World.npc.spawns.indexOf(summon);
    if (spawnIndex >= 0) World.npc.spawns.splice(spawnIndex, 1);
    if (!World.removeNpcFromGrid) World.indexSpawnsInGrid?.();
    if (actor.summon === summon) actor.summon = null;
    if (actor.pet === summon) actor.pet = null;
    if (session.summon === summon) session.summon = null;
    if (session.pet === summon) session.pet = null;
    session.dataSendToMeAndOthers(ServerResponse.deleteOb(summon.fetchId()), summon);
}

function revivePet(session, pet, recovery = 0) {
    if (!pet?.fetchIsPet?.() || pet.state?.fetchDead?.() !== true) {
        return false;
    }

    if (pet.petData?.version === 1 && !invoke('GameServer/Pets/PetRuntime').revive(pet, recovery)) return false;
    const ownerSession = (World.user?.sessions || []).find((candidate) => Number(candidate.actor?.fetchId?.()) === Number(pet.fetchOwnerId?.()));
    const owner = ownerSession?.actor;
    pet.state.setDead(false);
    pet.setHp(pet.fetchMaxHp());
    pet.setMp(pet.fetchMaxMp());
    session.dataSendToMeAndOthers(ServerResponse.revive(pet.fetchId()), pet);
    invoke('GameServer/Npc/Generics/BroadcastVitals')(pet);

    if (owner && ownerSession) {
        startFollowOwner(ownerSession, owner, pet);
        startPetFeed(ownerSession, owner, pet);
    }
    return true;
}

function showStatusWindow(session, actor, summon) {
    session.dataSendToMe(ServerResponse.moveToPawn(actor, summon, InteractionDistance));
    session.dataSendToMe(ServerResponse.petInfo(summon, actor));
    session.dataSendToMe(ServerResponse.petStatusUpdate(summon));
    if (summon.petData?.version === 1) invoke('GameServer/Pets/PetInventory').publish(summon);
    session.dataSendToMe(ServerResponse.petStatusShow(summon.fetchIsPet?.() ? 2 : 1));
    session.dataSendToMe(ServerResponse.actionFailed());
}

function findSummonSkill(summon, skillId) {
    return NpcSkills.forNpc(summon).find((skill) => Number(skill.fetchSelfId()) === Number(skillId)) || null;
}

function canUseActionSkill(summon, skill) {
    const restrictions = invoke('GameServer/Effects/EffectRestrictions');
    return !summon.state?.fetchCasts?.() && summon.canUseSkill?.(skill) !== false &&
        (skill.fetchSpell() ? restrictions.canCast(summon) : restrictions.canAttack(summon));
}

function canSeeSkillTarget(summon, target) {
    return summon === target || invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight(
        summon.fetchLocX(), summon.fetchLocY(), summon.fetchLocZ(),
        target.fetchLocX(), target.fetchLocY(), target.fetchLocZ()
    );
}

function isValidEnemyTarget(actor, target) {
    const ArenaDuelService = invoke('GameServer/World/ArenaDuelService');
    const duel = ArenaDuelService.duelForActor?.(actor) || ArenaDuelService.duelForActor?.(target);
    const arenaOpponent = duel?.state === 'FIGHTING'
        && invoke('GameServer/World/ArenaCombatRules').canInteract(actor, target);
    if (!actor || !target || target === actor || target.state?.fetchDead?.() || target.isDead?.()) return false;
    if (target.fetchAttackable?.() === true) return true;
    if (arenaOpponent) return true;
    if (target.fetchKind) return false;
    const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
    const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
    return invoke('GameServer/World/ArenaCombatRules').canInteract(actor, target) &&
        !Threats.inPeace(actor) && !Threats.inPeace(target) &&
        !Risk.sameParty(actor.session, target.session) && !Risk.sameClan(actor, target) &&
        !(actor.session?.pvpDefense && Threats.protectedTarget(actor.session, target)) &&
        (target.fetchPvpFlag?.() > 0 || target.fetchKarma?.() > 0 || require('../Siege/Runtime').enemies(actor, target) ||
            invoke('GameServer/Bot/AI/BotRevenge').allows(actor.session, target));
}

function isPartySkillTarget(session, actor, summon, target) {
    if (!target || target.isDead?.() || target.state?.fetchDead?.()) return false;
    if (target === actor || target === summon) return true;
    const leader = session.partyCompanion === true ? session.followPlayerSession : session;
    const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
    return PartyAwareness.partyActors(leader).some(member => member === target || activeSummon(member) === target);
}

function resolveSkillTarget(session, actor, summon, config, explicitTarget) {
    if (config.target === 'owner') return Promise.resolve(actor);
    if (config.target === 'self') return Promise.resolve(summon);
    return (explicitTarget ? Promise.resolve(explicitTarget) : selectedTarget(actor)).then((target) => {
        if (config.target === 'partyMember') {
            return isPartySkillTarget(session, actor, summon, target) ? target : null;
        }
        if (config.target === 'corpse') {
            return target?.fetchAttackable?.() === true && (target.state?.fetchDead?.() === true || target.isDead?.() === true)
                ? target
                : null;
        }
        return isValidEnemyTarget(actor, target) ? target : null;
    });
}

function useSkillAction(session, actor, summon, actionId, explicitTarget = null) {
    const config = SummonSkillActions.get(Number(actionId));
    if (!config) return false;

    const skill = findSummonSkill(summon, config.skillId);
    if (!skill) {
        session.dataSendToMe(ServerResponse.actionFailed());
        utils.infoWarn(
            'SummonControl',
            'summon %s/%d has no npc skill %d for action %d',
            summon.fetchName?.() || 'unknown',
            summon.fetchSelfId?.() || 0,
            config.skillId,
            actionId
        );
        return true;
    }

    if (!canUseActionSkill(summon, skill)) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return true;
    }

    const castGeneration = (Number(summon.skillCastGeneration) || 0) + 1;
    summon.skillCastGeneration = castGeneration;

    resolveSkillTarget(session, actor, summon, config, explicitTarget).then((target) => {
        if (summon.skillCastGeneration !== castGeneration) return;
        const castRange = Math.max(0, Number(skill.fetchDistance?.()) || 0);
        const needsApproach = config.approach === true && target !== summon && castRange > 0;
        if (!target || activeSummon(actor) !== summon || !canUseActionSkill(summon, skill) ||
            (needsApproach && !canSeeSkillTarget(summon, target))) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        const resumeFollow = summon.followOwner === true;
        clearResumeTimer(summon);
        summon.attack?.clearTimers?.();
        summon.automation.abortAll(summon);
        summon.controlMode = 'cast';

        const castSession = {
            actor: summon,
            dataSendToMe: (packet) => session.dataSendToMe(packet),
            dataSendToMeAndOthers: (packet) => session.dataSendToMeAndOthers(packet, summon)
        };
        const restoreFollow = () => {
            if (resumeFollow && activeSummon(actor) === summon) startFollowOwner(session, actor, summon);
            else if (summon.controlMode === 'cast') summon.controlMode = 'idle';
        };
        const isTargetStillValid = () => {
            if (config.target === 'partyMember') return isPartySkillTarget(session, actor, summon, target);
            if (config.target === 'corpse') {
                return target?.fetchAttackable?.() === true
                    && (target.state?.fetchDead?.() === true || target.isDead?.() === true)
                    && target.corpseDecayState !== 'removed';
            }
            if (config.target === 'selected') return isValidEnemyTarget(actor, target);
            if (config.target === 'owner') {
                return target === actor && target.state?.fetchDead?.() !== true && target.isDead?.() !== true;
            }
            return true;
        };
        const cast = () => {
            if (summon.controlMode !== 'cast' || summon.skillCastGeneration !== castGeneration || activeSummon(actor) !== summon) return;
            if (!canUseActionSkill(summon, skill)
                || (needsApproach && (distance2d(summon, target) > castRange || !canSeeSkillTarget(summon, target)))
                || !isTargetStillValid()) {
                session.dataSendToMe(ServerResponse.actionFailed());
                restoreFollow();
                return;
            }
            summon.attack.remoteHit(castSession, target, skill);
            if (resumeFollow) {
                ensureTimerBag(summon);
                summon.timer.summonResume = setTimeout(() => {
                    summon.timer.summonResume = undefined;
                    restoreFollow();
                }, Math.max(100, Number(skill.fetchCalculatedHitTime?.()) || 0) + 50);
                summon.timer.summonResume.unref?.();
            }
        };
        if (needsApproach && distance2d(summon, target) > castRange) {
            if (summon.automation.scheduleAction(session, summon, target, castRange, cast) === false) restoreFollow();
        } else cast();
    });

    return true;
}

module.exports = {
    restoreFromCold,
    activeSummon,
    attack,
    moveToTarget,
    showStatusWindow,
    startFollowOwner,
    startLifetime,
    attackTick,
    canTake,
    isValidEnemyTarget,
    startPetFeed,
    stop,
    tickLifetime,
    tickPetFeed,
    toggleFollowOwner,
    unsummon,
    revivePet,
    useSkillAction
};
