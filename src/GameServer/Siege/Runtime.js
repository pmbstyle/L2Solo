const Rules = require('./Rules');
const Barriers = require('./Barriers');
const { CastleSiege, clanIdOf, isPlayer } = require('./CastleSiege');
const { CASTLES, GLUDIO, position, contains, distance } = Rules;
const GUARD_LEASH = 1800;
const sieges = new Map();
let world;
let timer;

function castleAt(coords, zone = 'battlefield') {
    for (const siege of sieges.values()) {
        if (siege.active() && contains(coords, siege.definition[zone])) return siege;
    }
    return null;
}

function actorSiege(actor) {
    return sieges.size && isPlayer(actor) ? castleAt(position(actor)) : null;
}

function npcSiege(npc) {
    const siege = sieges.get(npc?.siegeCastleId);
    return siege?.objects.has(npc) ? siege : null;
}

function start(nextWorld, store = invoke('Database'), config = global.options?.default?.Sieges, clock = Date.now) {
    stop();
    if (!Rules.settings(config).enabled) return;
    world = nextWorld;
    const services = { syncRelation, castleFor, isCurrent: siege => sieges.get(siege.definition.id) === siege };
    try {
        for (const castle of CASTLES) {
            sieges.set(castle.id, new CastleSiege(castle, world, store, Rules.settings(config, castle), clock, services));
        }
        for (const siege of sieges.values()) siege.start();
    } catch (error) {
        stop();
        throw error;
    }
    timer = setInterval(tick, 1000);
    timer.unref?.();
}

function stop(targetWorld) {
    if (!world || targetWorld && world !== targetWorld) return;
    clearInterval(timer);
    for (const siege of sieges.values()) siege.stop();
    sieges.clear();
    world = null;
}

function tick() {
    for (const siege of sieges.values()) {
        try { siege.tick(); } catch (error) {
            utils.infoWarn('Siege', '%s tick: %s', siege.definition.name, error.message);
        }
    }
}

function active(castleId = GLUDIO.id) {
    return sieges.get(castleId)?.active() ?? false;
}

function status(castleId = GLUDIO.id) {
    return sieges.get(castleId)?.status();
}

function apply(actor, action, targetId = 0, castleId = GLUDIO.id) {
    return sieges.get(castleId)?.apply(actor, action, targetId) ?? 'Castle sieges are unavailable.';
}

function syncDoors(session, actor, force = false) {
    for (const siege of sieges.values()) siege.syncDoors(session, actor, force);
}

function siegeActor(actor) {
    const ownerId = Number(actor?.fetchOwnerId?.() || 0);
    if (!ownerId) return actor;
    const owner = actor.ownerSession?.actor || invoke('GameServer/Bot/AI/BotPvpThreats').character(actor);
    return owner?.fetchId?.() === ownerId ? owner : null;
}

function participant(actor) {
    return actorSiege(actor)?.participant(actor) || false;
}

function entryDestination(actor) {
    if (!sieges.size || !isPlayer(actor)) return null;
    const siege = castleAt(position(actor), 'castleGrounds');
    return siege && !siege.canEnterInterior(actor) ? Rules.exitRestart(siege.definition) : null;
}

function admitMovement(actor, to) {
    if (!sieges.size || !isPlayer(actor) || !actor.fetchIsOnline?.()) return true;
    const from = position(actor);
    const segment = [from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ];
    if (Barriers.blocks(...segment)) return false;
    const siege = castleAt(to, 'castleGrounds');
    return !siege || contains(from, siege.definition.castleGrounds) || siege.admitEntry(actor, from, segment);
}

function enemySiege(first, second) {
    first = siegeActor(first);
    second = siegeActor(second);
    const siege = actorSiege(first);
    if (!siege || actorSiege(second) !== siege || clanIdOf(first) === clanIdOf(second)) return null;
    const ownSide = siege.participant(first), otherSide = siege.participant(second);
    return ownSide && otherSide && (ownSide === 'attacker' || otherSide === 'attacker') ? siege : null;
}

function enemies(first, second) {
    return !!enemySiege(first, second);
}

function pvpContext(actor, target) {
    const siege = enemySiege(actor, target);
    return siege ? { castleId: siege.definition.id, startsAt: siege.state.startsAt, takeover: siege.state.battle.takeover || 0 } : null;
}

function allowsPvpImpact(context, actor, target) {
    if (!context) return true;
    const siege = enemySiege(actor, target);
    return !!siege && (context.castleId ?? GLUDIO.id) === siege.definition.id && context.startsAt === siege.state.startsAt &&
        context.takeover === (siege.state.battle.takeover || 0);
}

function relation(actor, viewer) {
    const siege = actorSiege(actor);
    const faction = siege?.participant(actor);
    if (!faction) return 0;
    let bits = 0x200 | (faction === 'attacker' ? 0x400 : 0);
    if (viewer && actorSiege(viewer) === siege && siege.participant(viewer)) bits |= enemies(actor, viewer) ? 0x1000 : 0x800;
    return bits;
}

function syncRelation(session, actor) {
    if (!isPlayer(actor)) return;
    const siege = actorSiege(actor);
    const next = siege?.participant(actor);
    const key = next ? `${siege.definition.id}:${next}` : null;
    if ((session.siegeFaction || null) === key) return;
    session.siegeFaction = key;
    // Door permissions can change while the player stands still, including
    // when their clan captures a different castle.
    syncDoors(session, actor);
    const packets = invoke('GameServer/Network/Response');
    session.dataSendToMe(packets.userInfo(actor));
    session.dataSendToOthers?.(packets.relationChanged(actor), actor);
    for (const reference of session.knownCharacterActors?.values() || []) {
        const other = reference.deref();
        if (other !== actor && participant(other)) session.dataSendToMe(packets.relationChanged(other, actor));
    }
}

function canGuardAttack(guard, actor) {
    const siege = npcSiege(guard);
    return !!siege && siege.participant(actor) === 'attacker' && distance(guard.spawnOrigin, position(actor)) <= GUARD_LEASH;
}

function guardHealTarget(guard, skill) {
    const siege = npcSiege(guard);
    if (!siege?.active()) return null;
    const from = position(guard);
    const range = skill.fetchDistance();
    let chosen = null;
    let lowest = 0.6;
    for (const ally of siege.world.fetchNpcsInRadius(from.locX, from.locY, range)) {
        if (ally.siegeType !== 'guard' || ally.siegeCastleId !== siege.definition.id || ally.isDead() || !ally.state.fetchCombats()) continue;
        const health = ally.fetchHp() / ally.fetchMaxHp();
        if (health >= lowest || distance(from, position(ally)) > range || !guard.hasCombatLineOfSight(ally)) continue;
        chosen = ally;
        lowest = health;
    }
    return chosen;
}

function canHarm(actor, target, skill) {
    const siegeWeapon = Rules.SIEGE_SUMMONS.includes(Number(actor?.fetchSummonSkillId?.()));
    const siegeWeaponSkill = Rules.SIEGE_WEAPON_SKILLS.includes(Number(skill?.fetchSelfId?.()));
    if (siegeWeaponSkill && (target?.siegeType !== 'door' || !siegeWeapon ||
        distance(position(actor), position(target)) > Number(skill.fetchDistance?.() || 600) ||
        !invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(),
            target.fetchLocX(), target.fetchLocY(), target.fetchLocZ()))) return false;
    if (actor?.siegeType === 'guard') return canGuardAttack(actor, siegeActor(target));
    if (!target?.siegeType) return true;
    const siege = npcSiege(target);
    const player = siegeActor(actor);
    const faction = siege?.participant(player);
    if (!faction || target.isDead?.()) return false;
    if (siegeWeapon && sieges.get(actor.siegeCastleId) !== siege) return false;
    if (skill && target.siegeType !== 'guard' && skill.fetchSkillType?.() !== 'damage') return false;
    if (target.siegeType === 'flag') return clanIdOf(player) !== target.siegeKey &&
        !(faction === 'defender' && Rules.side(siege.state, target.siegeKey) === 'defender');
    if (faction !== 'attacker') return false;
    if (target.siegeType !== 'door') return ['guard', 'tower'].includes(target.siegeType);
    if (target.siegeDoor.invulnerable || target.siegeOpen) return false;
    return target.siegeDoor.group === 'wall' ? siegeWeapon : !actor.fetchKind || siegeWeapon;
}

function blocksSkill(actor, target, skill) {
    const kind = skill.fetchTargetKind?.();
    if (kind === 'holy') return target?.siegeType !== 'artifact';
    if (kind === 'enemy') return !canHarm(actor, target, skill);
    return !!target?.siegeType && !(actor?.siegeType === 'guard' && target.siegeType === 'guard' &&
        actor.siegeCastleId === target.siegeCastleId);
}

function hitStructure(actor, target, damage, skill) {
    if (!['door', 'tower', 'flag'].includes(target?.siegeType)) return false;
    if (damage > 0 && canHarm(actor, target, skill)) npcSiege(target).hitStructure(target, damage);
    return true;
}

function guardDied(npc, session) {
    return npc.siegeType === 'guard' && (npcSiege(npc)?.guardDied(npc, session) || npc.siegeRemoved === true);
}

function castFailure(actor, target, skill) {
    const id = Number(skill.fetchSelfId?.());
    if (![Rules.SEAL, Rules.HEADQUARTERS, ...Rules.SIEGE_SUMMONS].includes(id)) return null;
    const siege = actorSiege(actor);
    return siege ? siege.castFailure(actor, target, skill) :
        'Only registered attackers on an active siege battlefield may use this skill.';
}

function buildHeadquarters(session, actor, skill, admit, onPlaced) {
    const siege = actorSiege(actor);
    if (!siege) return 'The headquarters cast was interrupted.';
    return siege.buildHeadquarters(session, actor, skill, admit, onPlaced);
}

function capture(actor, target) {
    const siege = npcSiege(target);
    return !!siege && siege.capture(actor, target);
}

function castleFor(clanId) {
    if (!clanId) return 0;
    for (const siege of sieges.values()) {
        if (siege.state.owner === Number(clanId)) return siege.definition.id;
    }
    return 0;
}

function castleDestination(actor) {
    if (!isPlayer(actor)) return null;
    const siege = sieges.get(castleFor(clanIdOf(actor)));
    return siege && !siege.active() ? siege.definition.defenderRestart : null;
}

function changeGates(actor, group, open, castleId = GLUDIO.id) {
    return sieges.get(castleId)?.changeGates(actor, group, open) ?? false;
}

function restartOptions(actor) {
    const siege = actorSiege(actor);
    const faction = siege?.participant(actor);
    if (!faction) return null;
    const flag = siege.state.battle.flags[clanIdOf(actor)];
    return { town: Rules.exitRestart(siege.definition), castle: faction === 'defender' ? siege.definition.defenderRestart : null,
        headquarters: faction === 'attacker' && flag?.hp > 0 ? flag.position : null };
}

function townTeleportBlocked(actor, destination, npcId) {
    if (!isPlayer(actor)) return false;
    const towns = require('../World/TownRespawn').towns;
    for (const siege of sieges.values()) {
        if (!siege.active()) continue;
        const castle = siege.definition;
        if (castle.gatekeeperIds.includes(Number(npcId)) || contains(destination, castle.battlefield) ||
            distance(destination, towns[castle.town]) < 3000) return true;
    }
    return false;
}

function trackSummon(summon, session) {
    const siege = actorSiege(session.actor);
    if (!siege) return;
    summon.ownerSession = session;
    summon.siegeCastleId = siege.definition.id;
    siege.summons.add(summon);
}

module.exports = { start, stop, tick, status, apply, active, participant, castleFor, castleDestination, restartOptions,
    syncDoors, syncRelation, relation, enemies, canGuardAttack, guardHealTarget, canHarm, blocksSkill, hitStructure,
    pvpContext, allowsPvpImpact, entryDestination, admitMovement, guardDied, castFailure, buildHeadquarters, capture,
    changeGates, townTeleportBlocked, trackSummon, enabled: () => sieges.size > 0,
    dialogCastle: npc => ['herald', 'doorman'].includes(npc?.siegeType) ? npcSiege(npc)?.definition : null };
