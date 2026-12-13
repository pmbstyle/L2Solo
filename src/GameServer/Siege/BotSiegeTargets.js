'use strict';

const World = invoke('GameServer/World/World');
const Siege = require('./Runtime');
const Barriers = require('./Barriers');
const { profileFor } = require('./BotSiegeProfiles');
const { position, distance, contains, side, rivalHeadquarters, SIEGE_SUMMONS, SEAL } = require('./Rules');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
const Arena = invoke('GameServer/World/ArenaCombatRules');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const AttackRange = invoke('GameServer/Actor/AttackRange');
const Intent = invoke('GameServer/Bot/AI/BotSkillIntent');
const CombatUtility = invoke('GameServer/Bot/AI/BotCombatUtility');
const ClassPolicy = invoke('GameServer/Bot/AI/BotClassPolicy');
const Feedback = invoke('GameServer/Bot/AI/BotActionFeedback');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const { isDamageSkill, scopeFor, protectedControl } = invoke('GameServer/Bot/AI/HotPartyCastTracker');
const Party = invoke('GameServer/Bot/AI/PartyAwareness');
const RaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const monsterAssistRange = 1200;
const guardScanRange = 950;
const guardHitWindowMs = 10000;
const claimLifetimeMs = 4000;
const guardAttackers = 2;
const flagDefenseRange = 1050;
const targetPriority = { healer: 3, buffer: 2, mage: 1 };
const rivalPriority = actor => targetPriority[Roles.inferRole(actor)] || 0;
const wallPosts = new WeakMap();
const nearbyPosts = new WeakMap();
const online = actor => actor?.fetchIsOnline();
const alive = actor => online(actor) && !actor.state.fetchDead();
const sees = (from, to) => Geo.hasLineOfSight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ);

function guardAttackingParty(session, guard, members = Party.partySessions(session), at = Date.now()) {
    if (guard.siegeType !== 'guard' || guard.siegeCastleId !== session.botSiegeCastleId || guard.isDead()) return false;
    const here = position(session.actor);
    if (distance(here, position(guard)) > guardScanRange) return false;
    const victim = guard.state.fetchCombats() && guard.fetchCombatTarget();
    const id = guard.fetchId();
    return members.some(member => (member.actor === victim || member.incomingThreatId === id && at - member.incomingThreatAt < 4000)
        && alive(member.actor) && distance(here, position(member.actor)) <= guardScanRange);
}

function attackingMonster(session, members) {
    const bot = session.actor;
    const here = position(bot);
    const local = [session, ...members.filter(member => member !== session && alive(member.actor)
        && distance(here, position(member.actor)) <= monsterAssistRange)];
    const scope = scopeFor(session);
    const reachable = npc => npc?.fetchKind?.() === 'Monster' && !npc.siegeType && !npc.fetchIsSummon?.()
        && npc.fetchAttackable?.() && !npc.isDead() && !RaidSafety.isProtectedRaidEntity(npc)
        && Party.withinCombatHeight(bot, npc) && distance(here, position(npc)) <= monsterAssistRange
        && !(scope && protectedControl(scope, npc)) && sees(here, position(npc));

    for (const member of local) {
        const npc = Party.recentIncomingNpc(member, monsterAssistRange);
        if (reachable(npc)) return npc;
    }
    // One local scan also catches a monster closing on the party before its first hit.
    let best;
    let priority = Infinity;
    for (const npc of World.fetchNpcsInRadius(here.locX, here.locY, monsterAssistRange)) {
        if (!npc.state?.fetchCombats?.() || npc.siegeType) continue;
        const victim = local.find(member => member.actor.fetchId() === npc.fetchDestId?.());
        if (!victim || !Party.withinCombatHeight(victim.actor, npc)
            || distance(position(victim.actor), position(npc)) > monsterAssistRange) continue;
        const score = (victim === session ? 0 : monsterAssistRange + 1) + distance(here, position(npc));
        if (score < priority && reachable(npc)) {
            best = npc;
            priority = score;
        }
    }
    return best;
}

function firingPositions(siege, origin, radii, inside = contains(origin, siege.definition.castleGrounds)) {
    const points = [];
    for (const radius of radii) for (let i = 0; i < 8; i++) {
        const angle = i * Math.PI / 4;
        const floor = Geo.straightMoveEnd(origin.locX, origin.locY, origin.locZ,
            origin.locX + Math.round(radius * Math.cos(angle)), origin.locY + Math.round(radius * Math.sin(angle)), origin.locZ);
        if (floor.reached && Math.abs(floor.locZ - origin.locZ) <= 64 && contains(floor, siege.definition.battlefield)
            && contains(floor, siege.definition.castleGrounds) === inside) points.push(floor);
    }
    return points;
}

function nearbyFiringPositions(siege, session, from, at) {
    let cached = nearbyPosts.get(session);
    const inside = contains(from, siege.definition.castleGrounds);
    const mask = Barriers.closedMask(siege.definition.id);
    if (cached?.siege !== siege || cached.inside !== inside || cached.mask !== mask
        || at >= cached.until || distance(from, cached.origin) > 220) {
        cached = { siege, inside, mask, origin: from, until: at + 4000, points: firingPositions(siege, from, [160, 320], inside) };
        nearbyPosts.set(session, cached);
    }
    return cached.points;
}

function rangedReach(bot, { target, damageOnly = false, readyAt } = {}) {
    if (!Roles.isRanged(bot)) return 0;
    const weaponRange = AttackRange.weaponKind(bot) === 'Weapon.Bow' ? AttackRange.fetchNormalAttackRange(bot) : 0;
    return (bot.skillset?.skills || []).reduce((range, skill) => {
        const reach = Number(skill.fetchDistance?.()) || 0;
        return reach > range && skill.fetchTargetKind?.() === 'enemy' && (!damageOnly || isDamageSkill(skill))
            && Intent.usable(bot, skill, 0, readyAt) && (!target || Siege.canHarm(bot, target, skill)) ? reach : range;
    }, weaponRange);
}

function canFireFrom(point, target, range) {
    return range > 0 && Math.hypot(point.locX - target.locX, point.locY - target.locY) <= range && sees(point, target);
}

function wallGuards(siege, route) {
    if (!route?.outside || !siege.guards.size) return [];
    const mask = Barriers.closedMask(siege.definition.id);
    let cache = wallPosts.get(siege.definition);
    if (cache?.mask !== mask) {
        cache = { mask, routes: new Map() };
        wallPosts.set(siege.definition, cache);
    }
    let slots = cache.routes.get(route.door);
    if (!slots) {
        const origin = route.outside;
        const posts = [...(route.counterfire || []), ...(route.firingPoints || []), origin];
        for (const zone of route.defenses || []) posts.push(...[zone.muster, zone.rally, zone.point, ...(zone.flanks || [])].filter(Boolean));
        // Sample the same walkable floor as the assault approach. This also
        // finds firing angles for castle layouts without authored archer posts.
        posts.push(...firingPositions(siege, origin, [240, 480]));
        slots = new Map();
        for (const [key, , locX, locY, locZ] of siege.definition.guards) {
            const origin = { locX, locY, locZ };
            const visible = posts.filter(post => locZ - post.locZ >= 96
                && Math.hypot(locX - post.locX, locY - post.locY) <= 850 && sees(post, origin));
            if (visible.length) slots.set(key, visible);
        }
        cache.routes.set(route.door, slots);
    }
    return [...slots].flatMap(([key, points]) => {
        const guard = siege.guards.get(key);
        return guard && !guard.isDead() ? [{ guard, points }] : [];
    });
}

// A clear order owns defenders by their original post, even after a pull.
// A guard's current position determines how the party can engage it.
function clearTargets(siege, route) {
    if (!route?.outside) return [];
    const targets = wallGuards(siege, route);
    const included = new Set(targets.map(entry => entry.guard));
    const outside = route.outside;
    const grounds = siege.definition.castleGrounds;
    const inside = contains(outside, grounds);
    for (const guard of siege.guards.values()) {
        if (guard.isDead() || included.has(guard)) continue;
        const zone = route.defenses?.find(zone => contains(guard.spawnOrigin, zone));
        if (!zone) {
            const post = guard.spawnOrigin;
            if (distance(outside, post) > 550) continue;
            // A corner can require a worker path even on the same approach.
            // Preserve straight approaches that straddle a castle-zone edge.
            if (Barriers.blocks(outside.locX, outside.locY, outside.locZ, post.locX, post.locY, post.locZ)) continue;
            const sameFloor = Math.abs(outside.locZ - post.locZ) < 96 && contains(post, grounds) === inside;
            if (!sameFloor && !require('./BotSiegeMovement').allowsStep(outside, post)) continue;
        }
        const points = zone ? [zone.point, ...(zone.flanks || []), zone.rally, route.outside].filter(Boolean) : [route.outside];
        targets.push({ guard, points, ground: true });
    }
    return targets;
}

function clearSkills(bot, role, bow) {
    // Keep the firing post through the short reuse between two shots.
    const readyAt = Date.now() + 4000;
    const reserve = ClassPolicy.offensiveMpReserve(ClassPolicy.profileFor(bot, { party: true }), role);
    return (bot.skillset?.skills || []).filter(skill => {
        if (skill.fetchTargetKind() !== 'enemy' || !isDamageSkill(skill)) return false;
        if (bow ? skill.fetchDistance() < 400 : !skill.fetchSpell() || skill.fetchDistance() <= 0) return false;
        if (['area', 'front_area', 'aura'].includes(skill.fetchSemantic()?.sourceTarget)) return false;
        return Intent.usable(bot, skill, reserve, readyAt) && !bot.attack.skillUseConditionFailure(bot, skill);
    }).sort((a, b) => b.fetchDistance() - a.fetchDistance());
}

function clearOptions(bot, targets, blocked, rangedOnly = false) {
    if (!targets.length) return [];
    const from = position(bot);
    const role = Roles.combatRoleFor(bot);
    const caster = Roles.usesCasterWeaponCombat(bot);
    const canAttack = Restrictions.canAttack(bot);
    const meleeRole = !rangedOnly && canAttack && !Roles.isRanged(bot);
    const bow = canAttack && role === 'archer' && AttackRange.weaponKind(bot) === 'Weapon.Bow';
    const skills = bow || caster ? clearSkills(bot, role, bow) : [];
    const weaponRange = bow ? AttackRange.fetchNormalAttackRange(bot) : 0;
    const movement = require('./BotSiegeMovement');
    const choices = [];
    for (const entry of targets) {
        const { guard, points, ground } = entry;
        const to = position(guard);
        const bowRange = bow ? AttackRange.effectiveRange(bot, guard, weaponRange) : 0;
        const shots = skills.filter(skill => skill.fetchDistance() > bowRange
            && bot.attack.isValidSkillTarget(guard, skill, bot) && !Feedback.blocked(bot, guard, skill));
        const range = shots[0]?.fetchDistance() || bowRange;
        const melee = meleeRole && (!caster || CombatUtility.mageMeleeFinishOpportunity(bot, guard));
        if (!range && !melee) continue;
        const canMelee = point => distance(point, to) <= 550 && movement.allowsStep(point, to);
        const canShoot = point => canFireFrom(point, to, range);
        const viable = point => canShoot(point) || melee && canMelee(point);
        const available = point => !blocked.some(failed => distance(failed, point) <= 16);
        let post;
        if (viable(from)) post = from;
        else {
            // This target list lives for one command tick. Fighters with
            // equal reach share the fixed post checks against this guard.
            const cache = entry.postsByReach ||= new Map();
            const key = melee ? `melee:${range}` : range;
            if (!cache.has(key)) cache.set(key, points.filter(viable));
            for (const point of cache.get(key)) {
                if (available(point) && (!post || distance(from, point) < distance(from, post))) post = point;
            }
        }
        // Let the ordinary movement worker try winding ground approaches. A
        // failed destination is set aside so another guard can be engaged.
        const needsPath = !post && ground && (melee || range > 0) && available(to);
        if (needsPath) post = to;
        if (post) choices.push({ guard, post: post === from ? null : post, distance: distance(from, to),
            needsPath, firingRange: canShoot(post) ? range : 0, shots, bowRange });
    }
    return choices;
}

function threatensAssault(guard, attack, protectedActors, at) {
    const victim = guard.state.fetchCombats() ? guard.fetchCombatTarget() : null;
    if (victim && (attack.memberIds.includes(victim.fetchId()) || protectedActors.includes(victim))) return true;
    const hit = guard.siegeLastHit;
    return Boolean(hit && at - hit.at <= guardHitWindowMs && attack.memberIds.includes(hit.memberId));
}

function claimGuard(session, guard, at) {
    if (guard?.siegeType === 'guard') session.siegeGuardClaim = { id: guard.fetchId(), until: at + claimLifetimeMs };
    else delete session.siegeGuardClaim;
}

function guardAssignments(attack, at, session) {
    const counts = new Map();
    for (const id of attack.memberIds) {
        const ally = World.registeredActorById(id)?.session;
        if (!ally?.actor || ally === session || !ally.botSiegeParty || ally.actor.isDead()) continue;
        const cast = ally.actor.attack?.activeCast;
        const claim = ally.siegeGuardClaim;
        const guardId = cast ? (cast.target?.siegeType === 'guard' ? cast.target.fetchId() : null)
            : claim?.until >= at ? claim.id : null;
        if (guardId) counts.set(guardId, (counts.get(guardId) || 0) + 1);
    }
    return counts;
}

function selectGuard(session, attack, candidates, at) {
    if (candidates.length < 2) return candidates[0];
    const counts = guardAssignments(attack, at, session);
    const focusId = session.siegeGuardClaim?.id || session.siegeFocusId;
    const rank = candidates.map(candidate => {
        const id = candidate.guard.fetchId();
        const attackers = counts.get(id) || 0;
        return { candidate, id, attackers, busy: attackers >= guardAttackers, focused: id === focusId };
    });
    rank.sort((a, b) => Number(a.busy) - Number(b.busy)
        || Number(b.candidate.threatening) - Number(a.candidate.threatening)
        || (a.busy && b.busy ? a.attackers - b.attackers : 0)
        || Number(b.focused) - Number(a.focused)
        || a.candidate.distance - b.candidate.distance || a.id - b.id);
    return rank[0].candidate;
}

function onRoute(from, waypoint, target, width = 220) {
    const dx = waypoint.locX - from.locX, dy = waypoint.locY - from.locY;
    const lengthSquared = dx * dx + dy * dy;
    if (!lengthSquared) return distance(from, target) <= width;
    const portion = Math.max(0, Math.min(1, ((target.locX - from.locX) * dx + (target.locY - from.locY) * dy) / lengthSquared));
    return distance(target, { locX: from.locX + portion * dx, locY: from.locY + portion * dy,
        locZ: from.locZ + portion * (waypoint.locZ - from.locZ) }) <= width;
}

// Restrict uphill shots to the perimeter covered by the wall posts.
// Inside, a winding stair can connect floors without a straight walk.
function requiresCounterfire(siege, from, to) {
    return to.locZ - from.locZ >= 96 && !contains(from, siege.definition.castleGrounds)
        && profileFor(siege.definition.id).approaches.some(({ outside }) => to.locZ - outside.locZ >= 96
            && Math.hypot(to.locX - outside.locX, to.locY - outside.locY) <= guardScanRange)
        && !Geo.canWalkStraight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ);
}

function selectRival(siege, session, bot, at, { reactOnly = false, reach = 950, contact = 0, interruptGolem = true, post, postRadius = flagDefenseRange, defendSeal = false, protect, toward, fromWall = false } = {}) {
    const from = position(bot);
    if (!siege.participant(bot) || Threats.inPeace(bot)) return null;
    const nearby = World.actorSessionsNear(from, reach);
    const clanId = bot.fetchClanId();
    const allies = nearby.filter(other => other.actor?.fetchClanId() === clanId
        && other.botSiegeCastleId === siege.definition.id && alive(other.actor));
    const counts = new Map();
    for (const ally of allies) {
        const claim = ally.siegePvpFocus;
        if (ally !== session && claim?.until >= at) counts.set(claim.id, (counts.get(claim.id) || 0) + 1);
    }
    const defenders = [session, ...allies.filter(ally => ally !== session
        && (!reactOnly || ally.botSiegeParty === session.botSiegeParty))];
    let counterfireRange;
    const candidates = [];
    for (const other of nearby) {
        const actor = other.actor;
        if (!alive(actor) || actor.fetchClanId() === clanId) continue;
        const id = actor.fetchId();
        const attacked = defenders.some(ally => {
            const hit = ally.pvpAggressors?.get(id);
            return hit && at - hit.at <= Threats.MEMORY_MS;
        });
        const opponent = Siege.enemies(bot, actor);
        if (fromWall && !opponent) continue;
        if (!opponent && !(attacked && (actor.fetchPvpFlag() > 0 || actor.fetchKarma() > 0
            || Threats.canDefendWhileChaotic(session, actor, at)))) continue;
        const to = position(actor);
        const range = fromWall ? AttackRange.distance2d(bot, actor) : distance(from, to);
        const summoning = interruptGolem && opponent && SIEGE_SUMMONS.includes(actor.attack?.activeCast?.skill?.fetchSelfId());
        const busy = (counts.get(id) || 0) >= 4;
        if (toward && (busy || range > contact && (distance(to, toward) >= distance(from, toward)
            || !onRoute(from, toward, to, 300)))) continue;
        if (reactOnly && !attacked && !summoning && !(opponent && contact > 0 && range <= contact)) continue;
        if (Risk.sameParty(session, other) || Threats.inPeace(actor) || !Arena.canInteract(bot, actor)
            || Threats.protectedTarget(session, actor, at)) continue;
        if (range > reach || post && distance(to, post) > postRadius
            || !contains(to, siege.definition.battlefield) || !sees(from, to)) continue;
        if (!fromWall && requiresCounterfire(siege, from, to)) {
            if (!opponent) continue;
            counterfireRange ??= rangedReach(bot, { damageOnly: true });
            if (!counterfireRange || AttackRange.distance2d(bot, actor) > counterfireRange) continue;
        }
        const sealing = defendSeal && opponent && actor.attack?.activeCast?.skill?.fetchSelfId() === SEAL;
        const recentHit = protect?.session?.pvpAggressors?.get(id);
        const threatening = Boolean(protect && (actor.attack?.activeCast?.target === protect
            || actor.attack?.repeatTarget?.target === protect || actor.fetchCombatTarget?.() === protect
            || recentHit && at - recentHit.at <= 4000));
        candidates.push({ actor, attacked, summoning, sealing: Boolean(sealing), threatening, range, busy,
            priority: rivalPriority(actor), hpAndCp: actor.fetchHp() + (actor.fetchCp() || 0),
            focused: session.siegePvpFocus?.id === id });
    }
    candidates.sort((a, b) => Number(b.sealing) - Number(a.sealing) || Number(b.summoning) - Number(a.summoning)
        || Number(b.threatening) - Number(a.threatening) || b.priority - a.priority || Number(a.busy) - Number(b.busy) || Number(b.attacked) - Number(a.attacked)
        || Number(b.focused) - Number(a.focused) || a.hpAndCp - b.hpAndCp || a.range - b.range || a.actor.fetchId() - b.actor.fetchId());
    return candidates[0]?.actor;
}

// Rank threats from the caster's position so every escort assists the same
// opponent, regardless of who is closest to an individual escort.
function sealThreat(siege, leader, at) {
    const origin = position(leader), id = leader.fetchId();
    const candidates = [];
    function consider(actor, session) {
        if (actor.isDead() || Threats.protectedTarget(leader.session, actor, at)) return;
        const point = position(actor), range = distance(origin, point);
        if (range > 1000 || !sees(origin, point)) return;
        const target = actor.attack?.activeCast?.target;
        const focused = session?.siegePvpFocus;
        const aimed = actor.attack?.repeatTarget?.target === leader || actor.fetchCombatTarget?.() === leader
            || focused?.id === id && focused.until >= at;
        const recent = leader.session?.pvpAggressors?.get(actor.fetchId());
        const priority = target === leader ? 0 : aimed ? 1 : recent && at - recent.at < 4000 ? 2 : 3;
        if (priority < 3 || range <= 320) candidates.push({ actor, priority, range });
    }
    for (const other of siege.world.actorSessionsNear(origin, 1000)) {
        if (Siege.enemies(leader, other.actor) && !Threats.inPeace(other.actor) && Arena.canInteract(leader, other.actor))
            consider(other.actor, other);
    }
    for (const guard of siege.guards.values()) if (Siege.canHarm(leader, guard)) consider(guard);
    for (const summon of siege.summons) if (Siege.enemies(leader, summon)) consider(summon);
    return candidates.sort((a, b) => a.priority - b.priority || a.range - b.range
        || a.actor.fetchId() - b.actor.fetchId())[0]?.actor;
}

// A defender already in the room can interrupt from the altar steps or from
// casting range. The castle teleport room and floors without sight are safe.
function sealRoomThreats(siege, leader, seal, hall, clanId = leader?.fetchClanId?.()) {
    if (!siege?.active?.()) return [];
    const onFieldLeader = leader && siege.participant(leader) ? leader : null;
    const actingClanId = Number(onFieldLeader ? onFieldLeader.fetchClanId?.() : clanId) || 0;
    let ownSide = onFieldLeader ? siege.participant(onFieldLeader) : null;
    if (!ownSide) {
        if (!actingClanId) return [];
        if (leader && siege.admitsCharacter && !siege.admitsCharacter(leader)) return [];
        const role = side(siege.state, actingClanId);
        ownSide = role === 'attacker' && siege.ownsAnotherCastle?.(actingClanId) ? null : role;
        if (!ownSide) return [];
    }
    const hostileActor = target => {
        if (onFieldLeader) return Siege.enemies(onFieldLeader, target);
        const ownerId = Number(target?.fetchOwnerId?.() || 0);
        const actor = ownerId ? (target.ownerSession?.actor || Threats.character(target)) : target;
        if (!actor || (ownerId && actor.fetchId?.() !== ownerId)) return false;
        if (Number(actor.fetchClanId?.() || 0) === actingClanId) return false;
        const otherSide = siege.participant(actor);
        return Boolean(otherSide && (ownSide === 'attacker' || otherSide === 'attacker'));
    };
    const candidates = [];
    function consider(actor) {
        if (actor.isDead()) return;
        const point = position(actor), range = distance(seal, point);
        const hallGuard = hall && actor.siegeType === 'guard' && contains(actor.spawnOrigin, hall)
            && (contains(point, hall) || distance(point, hall.point) <= guardScanRange);
        if (contains(point, siege.definition.residence.mass.bounds) || !hallGuard &&
            (range > 950 || !(hall && contains(point, hall)) && !sees(seal, point))) return;
        candidates.push({ actor, range, hp: actor.fetchHp() + (actor.fetchCp?.() || 0) });
    }
    for (const { actor } of siege.world.actorSessionsNear(seal, 950)) {
        const canInteract = onFieldLeader ? Arena.canInteract(onFieldLeader, actor) : !Arena.isArenaParticipant(actor);
        if (hostileActor(actor) && !Threats.inPeace(actor) && canInteract) consider(actor);
    }
    for (const guard of siege.guards.values()) {
        const hostileGuard = onFieldLeader
            ? Siege.canHarm(onFieldLeader, guard)
            : ownSide === 'attacker' && guard.siegeType === 'guard'
                && (guard.siegeCastleId == null || guard.siegeCastleId === siege.definition.id)
                && !guard.isDead?.();
        if (hostileGuard) consider(guard);
    }
    for (const summon of siege.summons) if (hostileActor(summon)) consider(summon);
    return candidates.sort((a, b) => a.hp - b.hp || a.range - b.range || a.actor.fetchId() - b.actor.fetchId()).map(c => c.actor);
}

function movableParties(attack) {
    return attack.parties.filter(group => !group.includes(attack.leaderId) && !group.some(id => attack.engineers.includes(id)));
}

// A sortie shares one assist target, including when more than four fighters
// can hit it. Use the party's actual contacts and the usual PvP protections.
function sortieFocus(siege, squad, at, current) {
    const rivals = new Map();
    for (const session of squad) {
        const bot = session.actor;
        const here = position(bot);
        for (const { actor } of siege.world.actorSessionsNear(here, 1200)) {
            if (!alive(actor) || !Siege.enemies(bot, actor) || Threats.inPeace(actor)
                || Risk.sameParty(session, actor.session) || !Arena.canInteract(bot, actor)
                || Threats.protectedTarget(session, actor, at)) continue;
            const point = position(actor);
            if (distance(here, point) > 1200 || !sees(here, point)) continue;
            rivals.set(actor.fetchId(), actor);
        }
    }
    const vitals = actor => actor.fetchHp() + actor.fetchCp();
    return [...rivals.values()].sort((a, b) => rivalPriority(b) - rivalPriority(a)
        || Number(b === current) - Number(a === current) || vitals(a) - vitals(b) || a.fetchId() - b.fetchId())[0];
}

function raidingParty(attack) {
    if (attack.parties.length < 3) return null;
    const reserve = new Set(attack.reserve);
    return movableParties(attack)
        .sort((a, b) => Number(b.every(id => reserve.has(id))) - Number(a.every(id => reserve.has(id))) || b.length - a.length)[0];
}

function flagAssaultObjective(siege, attack) {
    const home = siege.state.battle?.flags[attack.clanId];
    const camp = home?.position || attack.camp;
    const [rival] = rivalHeadquarters(siege.state, attack.clanId).sort((a, b) =>
        (camp ? distance(camp, a.destination) - distance(camp, b.destination) : 0) || a.clanId - b.clanId);
    if (rival) return rival;
    for (const [id, flag] of Object.entries(siege.state.battle?.flags || {})) {
        const clanId = Number(id);
        if (clanId === attack.clanId || flag.hp !== 0) continue;
        if (World.actorSessionsNear(flag.position, 550).some(({ actor }) => alive(actor)
            && actor.fetchClanId() === clanId && siege.participant(actor) && !Threats.inPeace(actor)
            && distance(position(actor), flag.position) <= 550)) {
            return { clanId, destination: flag.position, sweep: true };
        }
    }
    return null;
}

function flagRaidOrder(siege, attack, party, at, smallClanResponder = false) {
    const rival = flagAssaultObjective(siege, attack);
    if (rival?.sweep) return rival;
    if (rival) {
        for (const target of siege.objects) {
            if (target.siegeType === 'flag' && target.siegeKey === rival.clanId) return { ...rival, target };
        }
        return rival;
    }
    const home = siege.state.battle?.flags[attack.clanId];
    if (!home) return null;
    const own = [...siege.objects].find(flag => flag.siegeType === 'flag' && flag.siegeKey === attack.clanId);
    const raiders = party && !siege.outerBreached() && party === raidingParty(attack);
    const reinforced = party && siege.flagReinforcements.get(attack.clanId)?.partyId === party[0];
    const underFire = own?.siegeLastHitAt != null && at - own.siegeLastHitAt <= 20000;
    if (home.hp > 0 && (reinforced || (raiders || smallClanResponder) && underFire)) return { destination: home.position };

    return null;
}

function updateFlagReinforcements(siege, attack, at) {
    const orders = siege.flagReinforcements;
    const home = siege.state.battle.flags[attack.clanId];
    if (!home?.hp || attack.parties.length < 3) {
        orders.delete(attack.clanId);
        return;
    }
    const nearby = World.actorSessionsNear(home.position, flagDefenseRange)
        .filter(({ actor }) => online(actor) && distance(position(actor), home.position) <= flagDefenseRange);
    const defenders = nearby.filter(({ actor }) => actor.fetchClanId() === attack.clanId && attack.memberIds.includes(actor.fetchId()));
    const enemies = nearby.filter(({ actor }) => alive(actor) && actor.fetchClanId() !== attack.clanId
        && (siege.participant(actor) || defenders.some(session => {
            const hit = session.pvpAggressors?.get(actor.fetchId());
            return hit && at - hit.at <= Threats.MEMORY_MS;
        })));
    const losses = defenders.filter(({ actor }) => actor.state.fetchDead()).length;
    const ready = defenders.filter(({ actor }) => alive(actor) && actor.fetchHp() >= actor.fetchMaxHp() * 0.35).length;
    const flag = [...siege.objects].find(npc => npc.siegeType === 'flag' && npc.siegeKey === attack.clanId);
    const underFire = flag?.siegeLastHitAt != null && at - flag.siegeLastHitAt <= 12000;
    const order = orders.get(attack.clanId);
    if (enemies.length < 2 || enemies.length < ready || !(underFire || losses >= 2)) {
        if (order && at >= order.until) orders.delete(attack.clanId);
        return;
    }
    const raiders = raidingParty(attack);
    const candidates = movableParties(attack).filter(party => party !== raiders).map(party => {
        const living = party.map(id => World.registeredActorById(id)?.actor).filter(alive);
        const travel = Math.min(...living.map(actor => distance(position(actor), home.position)));
        return { partyId: party[0], living: living.length, travel };
    }).filter(candidate => candidate.living > 0);
    const assigned = candidates.find(candidate => candidate.partyId === order?.partyId);
    const available = candidates.filter(candidate => candidate.travel > 500).sort((a, b) => b.living - a.living || a.travel - b.travel);
    const partyId = assigned?.partyId ?? available[0]?.partyId;
    if (partyId) orders.set(attack.clanId, { partyId, until: at + 30000 });
    else orders.delete(attack.clanId);
}

module.exports = { guardScanRange, guardAttackingParty, attackingMonster, threatensAssault, claimGuard, guardAssignments, selectGuard, onRoute, selectRival, requiresCounterfire, rangedReach, canFireFrom, wallGuards, nearbyFiringPositions, clearTargets, clearOptions,
    flagAssaultObjective, flagRaidOrder, updateFlagReinforcements, sortieFocus, sealThreat, sealRoomThreats };
