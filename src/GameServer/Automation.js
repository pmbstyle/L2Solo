const ServerResponse = invoke('GameServer/Network/Response');
const SelectedModel  = invoke('GameServer/Model/Selected');
const Timer          = invoke('GameServer/Timer');
const SpeckMath      = invoke('GameServer/SpeckMath');
const EffectStats    = invoke('GameServer/Effects/EffectStats');
const AttackRange    = invoke('GameServer/Actor/AttackRange');
const Formulas       = invoke('GameServer/Formulas');
const Siege = require('./Siege/Runtime');

function moveCreature(actor, coords) {
    if (!Siege.admitMovement(actor, coords)) return false;
    actor.setLocXYZ(coords);
    return true;
}

function stationarySiegeFire(session, src, dst) {
    if (session?.actor !== src) return false;
    const focus = session.siegePvpFocus;
    if (session.botSiegeParty && focus?.counterfire && focus.id === dst.fetchId()) return Siege.enemies(src, dst);
    const post = session.siegeDefensePost;
    return post?.kind === 'wall'
        && Math.abs(src.fetchLocZ() - post.point.locZ) <= 32
        && Math.hypot(src.fetchLocX() - post.point.locX, src.fetchLocY() - post.point.locY) <= 32
        && Siege.participant(src) === 'defender' && Siege.enemies(src, dst);
}

class Automation extends SelectedModel {
    static needsGeodataApproach(session, src, dst, attackRange = null, rangedSkillRange = null) {
        const bot = session?.actor === src && (session.constructor?.name === 'BotSession'
            || session.accountId?.startsWith?.('bot_'));
        if (!bot || src === dst) return false;
        const geo = invoke('GameServer/Geodata/GeodataEngine');
        const fromX = src.fetchLocX(), fromY = src.fetchLocY(), fromZ = src.fetchLocZ();
        const toX = dst.fetchLocX(), toY = dst.fetchLocY(), toZ = dst.fetchLocZ();
        // A closed leaf and an archer on a wall can be hit from sight without
        // a walkable path to the target's position.
        const rangedSiegeTarget = dst.siegeType === 'guard'
            || (attackRange !== null || rangedSkillRange !== null) && stationarySiegeFire(session, src, dst);
        const canReachWithWeapon = attackRange !== null && (dst.siegeType === 'door'
            || rangedSiegeTarget && AttackRange.weaponKind(src) === 'Weapon.Bow')
            && AttackRange.isWithinRange(src, dst, attackRange);
        const canReachWithSkill = rangedSiegeTarget && rangedSkillRange !== null && AttackRange.distance2d(src, dst) <= rangedSkillRange;
        if (canReachWithWeapon || canReachWithSkill) {
            return !geo.hasLineOfSight(fromX, fromY, fromZ, toX, toY, toZ);
        }
        return !geo.canWalkStraight(fromX, fromY, fromZ, toX, toY, toZ);
    }

    constructor() {
        // Parent inheritance
        super();

        this.timer = { // TODO: Move this into actual GameServer timer
            replenish : undefined,
            action    : Timer.init(),
            pickup    : Timer.init(),
        };

        this.ticksPerSecond = 10;
        this.pendingSkillId = null;
    }

    destructor(creature) {
        this.stopReplenish();
        this.abortAll(creature);
    }

    // Set

    setPendingSkillId(skillId) {
        const numeric = Number(skillId);
        this.pendingSkillId = Number.isFinite(numeric) && numeric > 0 ? numeric : null;
    }

    clearPendingSkillId() {
        this.pendingSkillId = null;
    }

    setRevHp(data) {
        this.revHp = data;
    }

    setRevMp(data) {
        this.revMp = data;
    }

    // Get

    fetchPendingSkillId() {
        return this.pendingSkillId;
    }

    fetchRevHp() {
        return this.revHp;
    }

    fetchRevMp() {
        return this.revMp;
    }

    // Abstract

    replenishVitals(creature) {
        if (this.timer.replenish) {
            return;
        }

        this.stopReplenish();
        this.timer.replenish = setInterval(() => {
            this.replenishVitalsTick(creature);
        }, Formulas.REGEN_TICK_MS);
    }

    replenishVitalsTick(creature) {
        if (creature.canReplenishVitals && !creature.canReplenishVitals()) {
            this.stopReplenish();
            return;
        }
        const maxHp = creature.fetchMaxHp();
        const maxMp = creature.fetchMaxMp();
        const hasCp = typeof creature.fetchCp === 'function'
            && typeof creature.fetchMaxCp === 'function'
            && typeof creature.setCp === 'function';
        const maxCp = hasCp ? creature.fetchMaxCp() : 0;
        const hall = require('./ClanHall/Runtime');
        const castle = require('./Siege/CastleServices');
        const hpRate = hall.regen(creature, 'hp') + castle.recovery(creature, 'hp') / 100;
        const mpRate = hall.regen(creature, 'mp') + castle.recovery(creature, 'mp') / 100;
        const minHp = Math.min(creature.fetchHp() + this.fetchRevHpAmount(creature) * hpRate, maxHp);
        const minMp = Math.min(creature.fetchMp() + this.fetchRevMpAmount(creature) * mpRate, maxMp);
        const minCp = hasCp
            ? Math.min(creature.fetchCp() + this.fetchRevCpAmount(creature), maxCp)
            : 0;

        creature.setHp(minHp);
        creature.setMp(minMp);
        if (hasCp) creature.setCp(minCp);

        if (creature.fetchKind === undefined) {
            creature.statusUpdateVitals(creature);
        }
        else {
            creature.broadcastVitals();
        }

        if (minHp >= maxHp && minMp >= maxMp && (!hasCp || minCp >= maxCp)) {
            this.stopReplenish();
        }

        return { hp: minHp, mp: minMp, ...(hasCp ? { cp: minCp } : {}) };
    }

    // options.seated / options.standing: as fetchRevMpAmount's (a bot's solo self-heal, SoloSelfHeal).
    fetchRevHpAmount(creature, options = {}) {
        const base = this.fetchPlayerRegenBase(creature, 'CON');
        const posture = this.fetchRegenPosture(options);
        return Math.max(0, (
            (base * EffectStats.multiplier(creature, 'regHp', 1, posture))
            + EffectStats.add(creature, 'regHpAdd', 0, posture)
        ) * this.fetchRegenStateMultiplier(creature, options));
    }

    // options.seated / options.standing: the amount a seated or standing
    // creature would regain, its posture's passives included (a bot's rest
    // posture and MP price, RestPolicy.sitsToRest, BotCombatUtility), whatever
    // its current state.
    fetchRevMpAmount(creature, options = {}) {
        const base = this.fetchPlayerRegenBase(creature, 'MEN');
        const posture = this.fetchRegenPosture(options);
        return Math.max(0, (
            (base * EffectStats.multiplier(creature, 'regMp', 1, posture))
            + EffectStats.add(creature, 'regMpAdd', 0, posture)
        ) * this.fetchRegenStateMultiplier(creature, options));
    }

    fetchRegenPosture({ seated = false, standing = false } = {}) {
        return seated ? { seated: true } : standing ? { seated: false } : undefined;
    }

    fetchRevCpAmount(creature) {
        // C4 derives CP regeneration from the same level-adjusted base HP
        // regeneration value as HP, then applies CON, movement, and regCp
        // modifiers. CP has no separate base regeneration table.
        const base = this.fetchPlayerRegenBase(creature, 'CON');
        return Math.max(0, (
            base * EffectStats.multiplier(creature, 'regCp')
        ) * this.fetchRegenStateMultiplier(creature));
    }

    fetchPlayerRegenBase(creature, stat) {
        const base = Number(stat === 'CON' ? this.fetchRevHp() : this.fetchRevMp()) || 0;

        // L2J C4 applies the level and CON/MEN modifiers to the template's
        // level-adjusted regeneration value. NPCs keep their explicit
        // template regeneration values.
        if (typeof creature?.fetchClassId !== 'function') return base;

        const adjustedStat = EffectStats.baseStat(creature, stat);
        const level = Number(creature.fetchLevel?.()) || 1;
        const statModifier = invoke('GameServer/Formulas').calcBaseMod[stat](adjustedStat);
        return base * invoke('GameServer/Formulas').calcLevelMod(level) * statModifier;
    }

    fetchRegenStateMultiplier(creature, { seated = false, standing = false } = {}) {
        if (typeof creature?.fetchClassId !== 'function') return 1;

        const state = creature.state;
        const still = standing && !seated;
        return Formulas.regenStateMultiplier({ seated: !still && (seated || state?.fetchSeated?.() === true),
            moving: !still && state?.inMotion?.() === true });
    }

    stopReplenish() {
        clearInterval(this.timer.replenish);
        this.timer.replenish = undefined;
    }

    ticksToMove(srcX, srcY, srcZ, dstX, dstY, dstZ, radius, speed, { horizontal = false } = {}) {
        const stopRadius = Math.max(0, Number(radius) || 0);
        const moveDistance = Math.max(0, new SpeckMath.Point3D(srcX, srcY, srcZ).distance(
            new SpeckMath.Point3D(dstX, dstY, horizontal ? srcZ : dstZ)
        ) - stopRadius);
        const duration = 1 + ((this.ticksPerSecond * moveDistance) / speed);
        return (1000 / this.ticksPerSecond) * duration;
    }

    actionStopCoords(src, dst, radius, { horizontal = false } = {}) {
        const srcCoords = {
            locX: src.fetchLocX(),
            locY: src.fetchLocY(),
            locZ: src.fetchLocZ(),
        };
        const dstCoords = {
            locX: dst.fetchLocX(),
            locY: dst.fetchLocY(),
            locZ: horizontal ? srcCoords.locZ : dst.fetchLocZ(),
        };
        const stopRadius = Math.max(0, Number(radius) || 0);

        if (stopRadius <= 0) {
            return dstCoords;
        }

        const dx = dstCoords.locX - srcCoords.locX;
        const dy = dstCoords.locY - srcCoords.locY;
        const dz = dstCoords.locZ - srcCoords.locZ;
        const distance = Math.sqrt((dx ** 2) + (dy ** 2) + (dz ** 2));

        if (distance <= stopRadius || distance === 0) {
            return srcCoords;
        }

        const ratio = (distance - stopRadius) / distance;
        return {
            locX: Math.round(srcCoords.locX + dx * ratio),
            locY: Math.round(srcCoords.locY + dy * ratio),
            locZ: Math.round(srcCoords.locZ + dz * ratio),
        };
    }

    updateMovePosition() {
        const move = this.moveInterpolation;
        if (!move) return;
        let ratio;
        if (move.followTarget) {
            // MoveToPawn follows the live pawn on the client. Summons must
            // follow that same pawn on the server, including turns and a
            // target running towards the owner during the first attack.
            move.from = { locX: move.actor.fetchLocX(), locY: move.actor.fetchLocY(), locZ: move.actor.fetchLocZ() };
            move.to = this.actionStopCoords(move.actor, move.followTarget, move.followRadius);
            const distance = Math.hypot(move.to.locX - move.from.locX,
                move.to.locY - move.from.locY, move.to.locZ - move.from.locZ);
            const speed = move.session && move.actor.state.fetchWalkin?.()
                ? move.actor.fetchCollectiveWalkSpd() : move.actor.fetchCollectiveRunSpd();
            const now = Date.now();
            const elapsed = Math.max(0, now - move.updatedAt);
            if (move.session?.playerSiegeCastle && elapsed >= 750) {
                require('./Siege/MovementReport').record(move.session, 'lateChaseMs', elapsed,
                    { from: move.from, to: move.to, target: move.followTarget.fetchId(), speed });
            }
            const step = elapsed * speed / 1000;
            ratio = distance > 0 ? Math.min(1, step / distance) : 1;
            move.updatedAt = now;
        } else {
            ratio = Math.min(1, Math.max(0, (Date.now() - move.startedAt) / move.duration));
        }
        const advanced = moveCreature(move.actor, {
            locX: Math.round(move.from.locX + (move.to.locX - move.from.locX) * ratio),
            locY: Math.round(move.from.locY + (move.to.locY - move.from.locY) * ratio),
            locZ: move.horizontal ? move.actor.fetchLocZ()
                : Math.round(move.from.locZ + (move.to.locZ - move.from.locZ) * ratio)
        });
        move.onPosition?.();
        return advanced;
    }

    stopMoveInterpolation({ updatePosition = true } = {}) {
        const move = this.moveInterpolation;
        if (!move) return;
        if (updatePosition) this.updateMovePosition();
        clearTimeout(move.timer);
        if (move.session?.moveTimer === move.timer) move.session.moveTimer = null;
        this.moveInterpolation = null;
    }

    startMoveInterpolation(session, actor, to, duration, onPosition, {
        horizontal = false, followTarget = null, followRadius = 0, arrivalRange = followRadius, onArrival, onBlocked
    } = {}) {
        this.stopMoveInterpolation();
        // NPCs and summons borrow a recipient's session to broadcast. Keep
        // their movement on their own automation, never on that recipient.
        const ownSession = session?.actor === actor ? session : null;
        if (ownSession?.moveTimer) {
            clearInterval(ownSession.moveTimer);
            ownSession.moveTimer = null;
        }
        const move = this.moveInterpolation = {
            actor, session: ownSession, to: { ...to },
            from: { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() },
            startedAt: Date.now(), duration: Math.max(1, duration), timer: null, onPosition, horizontal,
            followTarget, followRadius, updatedAt: Date.now()
        };
        const advance = () => {
            if (this.moveInterpolation !== move) return;
            if (onBlocked && (followTarget.isDead() || followTarget.siegeRemoved)) {
                onBlocked();
                return;
            }
            const advanced = this.updateMovePosition();
            if (!advanced && onBlocked) {
                onBlocked();
                return;
            }
            if (followTarget) {
                if (AttackRange.distance2d(actor, followTarget) <= arrivalRange) {
                    onArrival();
                    return;
                }
                move.timer = setTimeout(advance, 100);
                if (ownSession) ownSession.moveTimer = move.timer;
                return;
            }
            const remaining = move.duration - (Date.now() - move.startedAt);
            if (remaining <= 0) return;
            move.timer = setTimeout(advance, Math.min(100, remaining));
            if (ownSession) ownSession.moveTimer = move.timer;
        };
        move.timer = setTimeout(advance, Math.min(100, move.duration));
        if (ownSession) ownSession.moveTimer = move.timer;
    }

    scheduleAction(session, src, dst, radius, callback, options = {}) {
        const weaponAttack = options.action === 'attack';
        const skillCast = options.action === 'skill';
        const interact = options.action === 'interact';
        const approachRange = weaponAttack ? radius : null;
        const rangedSkillRange = options.rangedSiegeSkill ? radius : null;
        // MoveToPawn interpolates a straight line. Bot actions must not use
        // it to cross a wall, even when the target is already in hit range.
        // The AI retries the action after the ordinary geodata route ends.
        const needsApproach = Automation.needsGeodataApproach(session, src, dst, approachRange, rangedSkillRange);
        // A repeated attack can outlive its firing window as the target moves.
        if ((weaponAttack || options.wallSkill) && stationarySiegeFire(session, src, dst)) {
            const inRange = weaponAttack ? AttackRange.isWithinRange(src, dst, radius) : AttackRange.distance2d(src, dst) <= radius;
            if (needsApproach || !inRange) return false;
        }
        if (needsApproach) {
            if (invoke('GameServer/Effects/EffectRestrictions').canMove(src)) {
                // moveTo owns cancellation and deduplicates an active route.
                // Aborting first would restart that route on every AI retry.
                src.moveTo({
                    from: { locX: src.fetchLocX(), locY: src.fetchLocY(), locZ: src.fetchLocZ() },
                    to: { locX: dst.fetchLocX(), locY: dst.fetchLocY(), locZ: dst.fetchLocZ() },
                    targetActor: dst,
                    allowDeadTarget: options.allowDeadTarget === true
                });
            } else this.abortAll(src);
            return false;
        }
        this.clearPlayerAttackApproach();
        this.clearPendingSkillId();
        this.stopMoveInterpolation();
        const actionRange = options.collisionAware
            ? AttackRange.effectiveRange(src, dst, radius)
            : Math.max(0, Number(radius) || 0);
        const movingSelf = session?.actor === src;
        const movingBot = movingSelf && (
            session.constructor.name === 'BotSession'
            || session.accountId?.startsWith('bot_')
        );
        const siegeChase = movingBot && session.botSiegeParty && dst.siegeType === 'guard';
        const followingPawn = siegeChase || !movingSelf && (src.fetchIsSummon?.() === true || src.fetchIsPet?.() === true);
        if (AttackRange.distance2d(src, dst) <= actionRange) {
            this.abortAll(src);
            callback();
            return true;
        }
        // Stop inside the legal hit range. Integer client coordinates must
        // not strand a stationary target just outside the exact boundary.
        const playerReactiveApproach = movingSelf && !movingBot && (weaponAttack || skillCast || interact);
        const movementRadius = (weaponAttack || ((skillCast || interact) && movingSelf && !movingBot))
            ? Math.max(0, actionRange - Math.min(10, Math.max(1, actionRange / 4)))
            : followingPawn ? Math.max(0, actionRange - 1) : actionRange;
        if (!invoke('GameServer/Effects/EffectRestrictions').canMove(src)) {
            if (weaponAttack && movingSelf && !movingBot) {
                // Keep the player's attack intention while rooted. A target
                // may return to range, or root may expire, without a new click.
                const approach = this.playerAttackApproach = {
                    session, src, dst, radius, callback, options, actionRange, stationary: true,
                    finish: () => { this.clearPlayerAttackApproach(); callback(); }
                };
                this.watchPlayerAttackRange(approach);
            }
            invoke('GameServer/Effects/EffectRestrictions').reject(session);
            return false;
        }
        // NPCs and summons also send movement through another actor's session.
        // Only the moving actor may replace that session's active route.
        // Player movement follows the client floor. Match the horizontal
        // attack range instead of timing a climb toward the target's Z.
        const movementOptions = { horizontal: movingSelf && !movingBot };
        if (movingSelf) session.activeMoveGoal = null;
        // Execute each time, or else creature is stuck
        this.setDestId(dst.fetchId());
        this.setPendingSkillId(skillCast ? options.skillId : null);
        session.dataSendToMeAndOthers(ServerResponse.moveToPawn(src, dst, movementRadius), src);
        const stopCoords = this.actionStopCoords(src, dst, movementRadius, movementOptions);

        // Calculate duration
        src.state.setTowards(weaponAttack || radius === 0 ? 'melee' : 'remote');
        const ticks = this.ticksToMove(
            src.fetchLocX(), src.fetchLocY(), src.fetchLocZ(), dst.fetchLocX(), dst.fetchLocY(), dst.fetchLocZ(),
            movementRadius, src.fetchCollectiveRunSpd(), movementOptions
        );

        // C4 may send no further position report before a root or a new
        // action interrupts MoveToPawn. Track the player's progress too,
        // keeping its accepted floor instead of interpolating to the NPC Z.
        if (!followingPawn && (!movingSelf || movingBot || weaponAttack || skillCast || interact)) {
            this.startMoveInterpolation(session, src, stopCoords, ticks, undefined, movementOptions);
        }

        // Players report position intermittently. Keep the fallback arrival,
        // but allow an accepted position update to shorten its stale estimate.
        // Keep skill and interact approaches off playerAttackApproach so
        // EffectRestrictions' rooted weapon-attack continuity hook does not
        // re-dispatch them.
        const approach = playerReactiveApproach ? {
            session, src, dst, movementRadius, actionRange, dueAt: Date.now() + ticks,
            stopCoords, finish: null, timerRevision: 0, radius, callback, options
        } : null;
        this.playerAttackApproach = weaponAttack ? approach : null;
        this.playerSkillApproach = (skillCast || interact) ? approach : null;
        // Arrived
        const arrive = () => {
            if (approach && this.activePlayerApproach() !== approach) return;
            this.clearPlayerAttackApproach();
            if (approach) Timer.clear(this.timer.action);
            this.stopMoveInterpolation({ updatePosition: !approach });
            src.state.setTowards(false);
            this.clearDestId();
            this.clearPendingSkillId();
            // C4 need not acknowledge the final MoveToPawn point, so complete
            // the horizontal approach. A target's Z may belong to another
            // floor: borrowing it makes the next player report look like a
            // fall. Keep the player's latest accepted height at arrival.
            const arrivalCoords = approach ? approach.stopCoords : stopCoords;
            if (!followingPawn) {
                moveCreature(src, movingSelf && !movingBot
                    ? { ...arrivalCoords, locZ: src.fetchLocZ() }
                    : arrivalCoords);
            }
            if (movingSelf) {
                if (session.moveTimer) {
                    clearInterval(session.moveTimer);
                    session.moveTimer = null;
                }
            }
            if (Automation.needsGeodataApproach(session, src, dst, approachRange, rangedSkillRange)) {
                this.scheduleAction(session, src, dst, radius, callback, options);
                return;
            }
            callback();

        };
        if (followingPawn) {
            Timer.clear(this.timer.action);
            this.startMoveInterpolation(session, src, stopCoords, ticks, undefined, {
                followTarget: dst, followRadius: movementRadius, arrivalRange: actionRange, onArrival: arrive,
                onBlocked: siegeChase ? () => {
                    this.stopMoveInterpolation({ updatePosition: false });
                    this.abortMovement(src);
                    if (session.aiActive) invoke('GameServer/Bot/BotAI').wakeup(session);
                } : null
            });
        } else if (approach) {
            approach.finish = arrive;
            this.schedulePlayerAttackArrival(approach, ticks);
            this.watchPlayerAttackRange(approach);
        } else {
            Timer.start(this.timer.action, arrive, ticks);
        }
    }

    activePlayerApproach() {
        return this.playerAttackApproach || this.playerSkillApproach || null;
    }

    shouldAbortPlayerApproach(approach, { checkLostFromView = false } = {}) {
        const restrictions = invoke('GameServer/Effects/EffectRestrictions');
        const isSkill = approach.options?.action === 'skill';
        const isInteract = approach.options?.action === 'interact';
        const allowDeadTarget = approach.options?.allowDeadTarget === true
            || approach.options?.corpseTarget === true;
        return !!(
            approach.src.state?.fetchDead?.()
            || (!allowDeadTarget && approach.dst.state?.fetchDead?.())
            || ((approach.stationary || isInteract) && Number(approach.src.fetchDestId?.()) !== Number(approach.dst.fetchId()))
            || (isInteract
                ? (!restrictions.canUseBasicAction(approach.src) || approach.src.state?.fetchSeated?.())
                : isSkill ? !restrictions.canCast(approach.src) : !restrictions.canAttack(approach.src))
            || (checkLostFromView && AttackRange.lostFromView(approach.src, approach.dst))
        );
    }

    schedulePlayerAttackArrival(approach, delay) {
        const revision = ++approach.timerRevision;
        Timer.start(this.timer.action, () => {
            if (this.activePlayerApproach() !== approach || approach.timerRevision !== revision) return;
            if (this.finishPlayerAttackInRange(approach)) return;
            // The target may have moved farther away since this deadline
            // was set. Complete only the distance actually travelled; the
            // attack callback can start a new chase from this position.
            const advanced = this.updateMovePosition();
            if ((approach.options?.action === 'skill' || approach.options?.action === 'interact')
                && AttackRange.distance2d(approach.src, approach.dst) > approach.actionRange) {
                const restrictions = invoke('GameServer/Effects/EffectRestrictions');
                if (advanced === false
                    || !restrictions.canMove(approach.src)
                    || this.shouldAbortPlayerApproach(approach, { checkLostFromView: true })) {
                    this.abortAll(approach.src);
                    return;
                }
                this.scheduleAction(approach.session, approach.src, approach.dst,
                    approach.radius, approach.callback, approach.options);
                return;
            }
            approach.stopCoords = {
                locX: approach.src.fetchLocX(),
                locY: approach.src.fetchLocY(),
                locZ: approach.src.fetchLocZ()
            };
            approach.finish();
        }, delay);
    }

    cancelPlayerInteractApproach(creature) {
        if (this.playerSkillApproach?.options?.action !== 'interact') return false;
        this.abortMovement(creature);
        return true;
    }

    clearPlayerAttackApproach() {
        clearTimeout(this.playerAttackApproach?.rangeTimer);
        clearTimeout(this.playerSkillApproach?.rangeTimer);
        this.playerAttackApproach = null;
        this.playerSkillApproach = null;
    }

    finishPlayerAttackInRange(approach) {
        if (this.activePlayerApproach() !== approach) return false;
        if (AttackRange.distance2d(approach.src, approach.dst) > approach.actionRange) return false;
        approach.stopCoords = {
            locX: approach.src.fetchLocX(),
            locY: approach.src.fetchLocY(),
            locZ: approach.src.fetchLocZ()
        };
        approach.finish();
        return true;
    }

    watchPlayerAttackRange(approach) {
        approach.rangeTimer = setTimeout(() => {
            if (this.activePlayerApproach() !== approach) return;
            const restrictions = invoke('GameServer/Effects/EffectRestrictions');
            if (this.shouldAbortPlayerApproach(approach)) {
                this.abortAll(approach.src);
                return;
            }
            if (approach.stationary && restrictions.canMove(approach.src)) {
                this.scheduleAction(approach.session, approach.src, approach.dst,
                    approach.radius, approach.callback, approach.options);
                return;
            }
            // A moving target can enter melee range without another player
            // ValidatePosition. Do not wait for the old travel deadline or
            // move the player back to the target's former stopping point.
            if (this.finishPlayerAttackInRange(approach)) return;
            this.watchPlayerAttackRange(approach);
        }, 100);
        approach.rangeTimer.unref?.();
    }

    refreshPlayerAttackApproach(session, actor) {
        const approach = this.activePlayerApproach();
        if (!approach || approach.session !== session || approach.src !== actor) return;
        if (approach.stationary) return;
        if (actor.isDead?.() || !invoke('GameServer/Effects/EffectRestrictions').canMove(actor)) return;
        if (AttackRange.distance2d(actor, approach.dst) <= approach.actionRange) {
            approach.stopCoords = { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
            approach.finish();
            return;
        }
        const ticks = this.ticksToMove(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(),
            approach.dst.fetchLocX(), approach.dst.fetchLocY(), approach.dst.fetchLocZ(),
            approach.movementRadius, actor.fetchCollectiveRunSpd(), { horizontal: true });
        const dueAt = Date.now() + ticks;
        // UpdatePosition has already accepted these coordinates. Rebase the
        // estimate without writing the previous interpolation over them.
        const move = this.moveInterpolation;
        if (move?.actor === actor) {
            move.from = { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
            move.startedAt = Date.now();
            // The old fallback may fire earlier, but it cannot increase
            // movement speed to reach a fleeing target by that deadline.
            move.duration = Math.max(1, ticks);
            move.to = this.actionStopCoords(actor, approach.dst, approach.movementRadius, { horizontal: true });
        }
        // Duplicated or older reports must not extend the original deadline.
        if (!Number.isFinite(dueAt) || dueAt >= approach.dueAt) return;
        approach.dueAt = dueAt;
        approach.stopCoords = this.actionStopCoords(actor, approach.dst, approach.movementRadius, { horizontal: true });
        this.schedulePlayerAttackArrival(approach, ticks);
    }

    scheduleMoveToCoords(session, src, to, callback = () => {}, options = {}) {
        this.clearPlayerAttackApproach();
        const from = {
            locX: src.fetchLocX(),
            locY: src.fetchLocY(),
            locZ: src.fetchLocZ(),
        };
        const destination = {
            locX: Number(to.locX),
            locY: Number(to.locY),
            locZ: Number(to.locZ),
        };

        if (!Object.values(destination).every(Number.isFinite)) {
            return false;
        }
        const speed = options.speed ?? src.fetchCollectiveRunSpd();
        if (!Number.isFinite(speed) || speed <= 0) return false;
        this.stopMoveInterpolation();
        Object.assign(from, { locX: src.fetchLocX(), locY: src.fetchLocY(), locZ: src.fetchLocZ() });

        if (session?.actor === src) session.activeMoveGoal = null;

        // Coordinate movement is currently used by NPC path waypoints, but
        // keep it safe for a session moving its own actor too. An older
        // interpolator must not keep writing stale coordinates after the new
        // route has been announced.
        if (session?.actor === src && session.moveTimer) {
            clearInterval(session.moveTimer);
            session.moveTimer = null;
        }

        this.clearDestId();
        this.clearPendingSkillId();
        session.dataSendToMeAndOthers(
            ServerResponse.moveToLocation(src.fetchId(), { from, to: destination }),
            src
        );
        src.state.setTowards(options.towards || 'path');

        const ticks = this.ticksToMove(
            from.locX, from.locY, from.locZ,
            destination.locX, destination.locY, destination.locZ,
            0,
            speed
        );

        this.startMoveInterpolation(session, src, destination, ticks, options.onPosition);

        Timer.start(this.timer.action, () => {
            this.stopMoveInterpolation();
            src.state.setTowards(false);
            moveCreature(src, destination);
            options.onPosition?.();
            callback(destination);
        }, ticks);
        return true;
    }

    fetchDistanceRatio() {
        if (Timer.exists(this.timer.action)) {
            return Timer.completeness(this.timer.action);
        }
        return false;
    }

    // The run a body makes to pick an item up from where it stands: where it
    // ends (`to`; null when the item is taken without a step) and whether the
    // item can be taken there. C4 (Lisvus): thinkPickUp takes within 36 + the
    // collision radius; onIntentionPickUp runs to 20 short of the item;
    // L2Character.moveToLocation ends the run where a straight walk ends
    // (GeoData.moveCheck). Our choice: no route, so an item behind an obstacle
    // is out of reach from here for a bot and for a player's click alike
    // (Lisvus looks for a path for a player). Asked by schedulePickup and by
    // the party's choice of a collector.
    static pickupRun(src, dst) {
        const from = { locX: src.fetchLocX(), locY: src.fetchLocY(), locZ: src.fetchLocZ() };
        const dx = dst.fetchLocX() - from.locX;
        const dy = dst.fetchLocY() - from.locY;
        const distance = Math.hypot(dx, dy);
        const reach = 36 + Math.max(0, Number(src.fetchRadius?.()) || 0);
        if (distance <= reach) return { from, to: null, inReach: true };
        const ratio = Math.max(0, distance - 20) / distance;
        const end = invoke('GameServer/Geodata/GeodataEngine').straightMoveEnd(from.locX, from.locY, from.locZ,
            Math.round(from.locX + dx * ratio), Math.round(from.locY + dy * ratio), dst.fetchLocZ());
        return {
            from, to: { locX: end.locX, locY: end.locY, locZ: end.locZ },
            inReach: end.reached || Math.hypot(dst.fetchLocX() - end.locX, dst.fetchLocY() - end.locY) <= reach
        };
    }

    schedulePickup(session, src, dst, callback) {
        const restrictions = invoke('GameServer/Effects/EffectRestrictions');
        if (!restrictions.canUseBasicAction(src)) return false;
        this.clearPendingSkillId();
        this.stopMoveInterpolation();
        if (session) session.activeMoveGoal = null;
        const { from, to, inReach } = Automation.pickupRun(src, dst);
        if (!to) {
            src.state.setTowards(false);
            callback();
            return true;
        }
        if (!inReach || !restrictions.canMove(src)) return false;
        const speed = src.state.fetchWalkin?.()
            ? src.fetchCollectiveWalkSpd() : src.fetchCollectiveRunSpd();
        if (!Number.isFinite(speed) || speed <= 0) return false;
        // Do not add the generic movement timer's extra tick to every item in
        // a loot pile.
        const ticks = 1000 * Math.hypot(to.locX - from.locX, to.locY - from.locY) / speed;
        session.dataSendToMeAndOthers(ServerResponse.moveToLocation(src.fetchId(), { from, to }), src);
        this.pickupTargetId = dst.fetchId();
        src.state.setTowards('pickup');
        this.startMoveInterpolation(session, src, to, ticks);
        Timer.start(this.timer.pickup, () => {
            Timer.clear(this.timer.pickup);
            this.stopMoveInterpolation();
            moveCreature(src, to);
            this.pickupTargetId = null;
            src.state.setTowards(false);
            callback();
        }, ticks);
        return true;
    }

    abortMovement(creature, { notifyClient = true } = {}) {
        this.clearPlayerAttackApproach();
        this.clearPendingSkillId();
        this.stopMoveInterpolation();
        const wasMoving = !!creature?.state?.inMotion?.() && !creature?.session?.pendingPathRequest;
        this.clearDestId();
        creature.state?.setTowards?.(false);
        Timer.clear(this.timer.action);
        // A dropped pickup is over for whoever requested it: PickupExec and
        // the ground loot queue read the generation.
        this.pickupGeneration = Number(this.pickupGeneration || 0) + 1;
        this.pickupTargetId = null;
        Timer.clear(this.timer.pickup);

        const session = creature.session;
        if (session) {
            if (session.activeMoveGoal?.town) invoke('GameServer/Bot/AI/TownTraffic').remove(Number(creature.fetchId()));
            session.activeMoveGoal = null;
            session.activeMoveSegment = null;
            session.moveRouteGeneration = Number(session.moveRouteGeneration || 0) + 1;
            if (session.pendingPathRequest?.cancel) {
                session.pendingPathRequest.cancel();
            }
            session.pendingPathRequest = null;
        }
        if (session && session.moveTimer) {
            clearInterval(session.moveTimer);
            session.moveTimer = null;
        }
        const botSession = session && (
            session.constructor?.name === 'BotSession' ||
            session.accountId?.startsWith?.('bot_')
        );

        // The server owns bot movement timers.  If one is cancelled without
        // a StopMove, C4 keeps animating the old route until a later combat
        // packet or CharInfo forces an obvious position correction.
        if (wasMoving && notifyClient && botSession && session.dataSendToMeAndOthers && creature?.fetchId) {
            invoke('GameServer/Actor/Generics/MoveTo').recordMovementTrace(session, {
                event: 'stop',
                at: Date.now(),
                loc: {
                    locX: creature.fetchLocX?.() || 0,
                    locY: creature.fetchLocY?.() || 0,
                    locZ: creature.fetchLocZ?.() || 0
                },
                towards: creature.state?.fetchTowards?.() || false
            });
            session.dataSendToMeAndOthers(
                ServerResponse.stopMove(creature.fetchId(), {
                    locX: creature.fetchLocX?.() || 0,
                    locY: creature.fetchLocY?.() || 0,
                    locZ: creature.fetchLocZ?.() || 0,
                    head: creature.fetchHead?.() || 0
                }),
                creature
            );
        }
    }

    abortAll(creature, { notifyClient = true } = {}) {
        this.abortMovement(creature, { notifyClient });
    }
}

module.exports = Automation;
