const Rules = require('./Rules');
const Barriers = require('./Barriers');
const { CastleSiege, clanIdOf, isCharacter, isPlayer, isBot } = require('./CastleSiege');
const { CASTLES, GLUDIO, position, contains, distance } = Rules;
const GUARD_LEASH = 1800;
const sieges = new Map();
let world;
let timer;
const botSieges = new Map();
let supplySweep;
let nextSupplySweepAt = 0;

function botAttackFor(clanId) {
    return [...sieges.values()].find(siege => siege.state.botAttacks?.[clanId]);
}

function commandBattles(clanId) {
    return [...sieges.values()].filter(siege => siege.active() && siege.commandSide(clanId));
}

function castleAt(coords, zone = 'battlefield') {
    for (const siege of sieges.values()) {
        if (siege.active() && contains(coords, siege.definition[zone])) return siege;
    }
    return null;
}

function actorSiege(actor) {
    const siege = sieges.size && isCharacter(actor) ? castleAt(position(actor)) : null;
    return siege?.admitsCharacter(actor) ? siege : null;
}

function admitsBot(actor) {
    return isCharacter(actor) && !isPlayer(actor) && [...sieges.values()].some(siege => siege.admitsCharacter(actor));
}

function npcSiege(npc) {
    const siege = sieges.get(npc?.siegeCastleId);
    return siege?.objects.has(npc) ? siege : null;
}

function start(nextWorld, store = invoke('Database'), config = global.options?.default?.Sieges, clock = Date.now) {
    stop();
    if (!Rules.settings(config).enabled) return;
    world = nextWorld;
    const services = { syncRelation, castleFor, botAttackFor, commandBattles,
        botSiegeTargets: () => [...botSieges.keys()].map(id => sieges.get(id)),
        isCurrent: siege => sieges.get(siege.definition.id) === siege };
    try {
        for (const castle of CASTLES) {
            sieges.set(castle.id, new CastleSiege(castle, world, store, Rules.settings(config, castle), clock, services));
        }
        for (const siege of sieges.values()) siege.start();
        const enabled = String(config?.botSieges).toLowerCase() === 'true';
        const { profileFor } = require('./BotSiegeProfiles');
        for (const siege of sieges.values()) {
            if (enabled && profileFor(siege.definition.id)) {
                const BotSiege = require('./BotSiege');
                botSieges.set(siege.definition.id, { selector: new BotSiege(siege), clans: new Map() });
            } else for (const attack of Object.values(siege.state.botAttacks || {})) siege.withdrawBots(attack.clanId);
        }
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
    for (const { selector, clans } of botSieges.values()) {
        selector.stop();
        for (const director of clans.values()) director.stop();
    }
    botSieges.clear();
    for (const siege of sieges.values()) siege.stop();
    sieges.clear();
    world = null;
}

function tick() {
    const ready = [];
    for (const siege of sieges.values()) {
        try {
            siege.tick();
            ready.push(siege);
        } catch (error) {
            utils.infoWarn('Siege', '%s tick: %s', siege.definition.name, error.message);
        }
    }
    // Every battlefield must have entered its current phase before allocating parties.
    for (const siege of ready) {
        try {
            require('./PlayerSiege').tick(siege);
        } catch (error) {
            utils.infoWarn('Siege', '%s player orders: %s', siege.definition.name, error.message);
        }
    }
    for (const [id, { selector, clans }] of botSieges) {
        const siege = sieges.get(id);
        const at = siege.clock();
        const activeClans = new Set(Object.values(siege.state.botAttacks || {}).map(attack => attack.clanId));
        const garrison = siege.state.botGarrison;
        if (garrison?.clanId === siege.state.owner && at < garrison.until) activeClans.add(garrison.clanId);
        for (const [clanId, director] of clans) {
            if (activeClans.has(clanId)) continue;
            director.stop();
            clans.delete(clanId);
        }
        for (const clanId of activeClans) {
            if (!clans.has(clanId)) clans.set(clanId, new (require('./BotSiege'))(siege, clanId));
            clans.get(clanId).tick(at);
        }
        selector.tick(at);
    }
    if (Date.now() >= nextSupplySweepAt && invoke('GameServer/Bot/Population/PopulationService').started) {
        nextSupplySweepAt = Date.now() + 5000;
        reconcileBotSupplies().catch(error => utils.infoWarn('BotSiege', 'supply release: %s', error.message));
    }
}

function reconcileBotSupplies() {
    if (supplySweep) return supplySweep;
    const life = invoke('GameServer/Bot/Population/BotLifeState');
    supplySweep = require('./BotSiege').releaseStaleSupplies(life, isBotSupplyOrderCurrent).finally(() => { supplySweep = null; });
    return supplySweep;
}

function isBotSupplyOrderCurrent(characterId, orderId) {
    const id = Number(characterId);
    if (!Number.isFinite(id) || id <= 0 || typeof orderId !== 'string') return false;
    const [castleId, startsAt, clanId] = orderId.split(':').map(Number);
    if (!botSieges.has(castleId)) return false;
    const siege = sieges.get(castleId);
    const { state } = siege;
    return state.startsAt === startsAt && siege.clock() < state.endsAt && state.owner !== clanId
        && Boolean(state.botAttacks?.[clanId]?.memberIds?.includes(id));
}

function isBotSiegeRecallCurrent(requesterId, orderId) {
    const id = Number(requesterId);
    if (!Number.isFinite(id) || id <= 0 || typeof orderId !== 'string') return false;
    if (orderId.startsWith('defend:')) {
        const [, castleId, until, clanId] = orderId.split(':').map(Number);
        if (!botSieges.has(castleId)) return false;
        const siege = sieges.get(castleId);
        const { state } = siege;
        return state.owner === clanId && state.botGarrison?.clanId === clanId
            && state.botGarrison?.until === until && siege.clock() < state.botGarrison.until
            && Boolean(state.botGarrison.parties?.some(party => party.includes(id)));
    }
    return isBotSupplyOrderCurrent(id, orderId);
}

function isBotSiegeRecallActive(characterId) {
    const id = Number(characterId);
    if (!Number.isFinite(id) || id <= 0) return false;
    for (const castleId of botSieges.keys()) {
        const siege = sieges.get(castleId);
        if (!siege) continue;
        const at = siege.clock();
        const { state } = siege;
        if (state.owner && state.botGarrison?.clanId === state.owner && at < state.botGarrison.until
            && state.botGarrison.parties?.some(party => party.includes(id))) {
            return true;
        }
        if (state.startsAt - at <= 120 * 60000 && at < state.endsAt) {
            for (const [clanId, attack] of Object.entries(state.botAttacks || {})) {
                if (Number(clanId) !== Number(state.owner) && attack?.memberIds?.includes(id)) {
                    return true;
                }
            }
        }
    }
    return false;
}

function hasActiveSiegeRecall(session, now = Date.now()) {
    if (!session) return false;
    const hold = session.siegeRecall || session.siegeSupply;
    if (!hold) return false;
    const requesterId = hold.requesterId ?? session.actor?.fetchId?.();
    const valid = Number(hold.expiresAt) > now
        && (!hold.partyId || session.hotBackgroundPartyId === hold.partyId)
        && isBotSiegeRecallCurrent(requesterId, hold.id);
    if (!valid) {
        delete session.siegeRecall;
        delete session.siegeSupply;
        return false;
    }
    return true;
}

function active(castleId = GLUDIO.id) {
    return sieges.get(castleId)?.active() ?? false;
}

function status(castleId = GLUDIO.id) {
    return sieges.get(castleId)?.status();
}

function taxIncome24h(now) {
    return sieges.get(GLUDIO.id)?.store.castleTaxIncome24h?.(now) || [];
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
    if (!sieges.size || !isCharacter(actor)) return null;
    const siege = castleAt(position(actor), 'castleGrounds');
    return siege && !siege.canEnterInterior(actor) ? Rules.exitRestart(siege.definition) : null;
}

function admitMovement(actor, to) {
    if (!sieges.size || !isCharacter(actor) || !actor.fetchIsOnline?.()) return true;
    const from = position(actor);
    const segment = [from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ];
    if (Barriers.blocks(...segment)) return false;
    const assault = actor.session?.botSiegeParty && isBot(actor) && sieges.get(actor.session.botSiegeCastleId);
    if (assault && assault.active() && contains(to, assault.definition.battlefield)
        && !require('./BotSiegeMovement').allowsStep(from, to)) return false;
    const siege = castleAt(to, 'castleGrounds');
    return !siege || contains(from, siege.definition.castleGrounds) || siege.admitEntry(actor, from, segment);
}

function enemySiege(first, second) {
    first = siegeActor(first);
    second = siegeActor(second);
    if (!isCharacter(first) || !isCharacter(second)) return null;
    const siege = actorSiege(first);
    if (!siege || actorSiege(second) !== siege || clanIdOf(first) === clanIdOf(second)) return null;
    const ownSide = siege.participant(first), otherSide = siege.participant(second);
    return ownSide && otherSide && (ownSide === 'attacker' || otherSide === 'attacker') ? siege : null;
}

function inActiveBattlefield(first, second) {
    first = siegeActor(first);
    second = siegeActor(second);
    if (!sieges.size || !isCharacter(first) || !isCharacter(second)) return false;
    const siege = castleAt(position(first));
    return !!siege && castleAt(position(second)) === siege;
}

function enemies(first, second) {
    return !!enemySiege(first, second);
}

function recordFieldDefeat(killer, victim) {
    return enemies(killer, victim);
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
    if (!isCharacter(actor)) return;
    const siege = actorSiege(actor);
    const next = siege?.participant(actor);
    const key = next ? `${siege.definition.id}:${next}` : null;
    if ((session.siegeFaction || null) === key) return;
    session.siegeFaction = key;
    const packets = invoke('GameServer/Network/Response');
    session.dataSendToOthers?.(packets.relationChanged(actor), actor);
    if (!isPlayer(actor)) return;
    // Door permissions can change while the player stands still, including
    // when their clan captures a different castle.
    syncDoors(session, actor);
    session.dataSendToMe(packets.userInfo(actor));
    for (const reference of session.knownCharacterActors?.values() || []) {
        const other = reference.deref();
        if (other !== actor && participant(other)) session.dataSendToMe(packets.relationChanged(other, actor));
    }
}

function canGuardAttack(guard, actor) {
    const siege = npcSiege(guard);
    if (!siege?.active() || !actor || distance(guard.spawnOrigin, position(actor)) > GUARD_LEASH) return false;
    if (actor.siegeType === 'flag') {
        return npcSiege(actor) === siege && (siege.playerSieges.has(actor.siegeKey) || Boolean(siege.state.botAttacks?.[actor.siegeKey])) && !actor.isDead();
    }
    return siege.participant(actor) === 'attacker';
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
    if ((target.siegeType === 'door' || target.siegeType === 'tower') && isBot(player)) {
        const clanId = clanIdOf(player);
        const commanded = siege.playerSieges.get(clanId);
        if ((commanded || siege.state.botAttacks?.[clanId]) && Rules.rivalHeadquarters(siege.state, clanId).length) return false;
        if (commanded && !require('./PlayerSiege').canAttackStructure(commanded, player, target)) return false;
    }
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
    if (damage > 0 && canHarm(actor, target, skill)) {
        npcSiege(target).hitStructure(target, damage, clanIdOf(siegeActor(actor)));
        if (target.siegeType === 'door' && Rules.SIEGE_WEAPON_SKILLS.includes(Number(skill?.fetchSelfId?.()))) {
            actor.siegeLastDoorHit = target.fetchId();
        }
    }
    return true;
}

function guardDied(npc, session, actor) {
    return npc.siegeType === 'guard' && (npcSiege(npc)?.guardDied(npc, session, clanIdOf(siegeActor(actor))) || npc.siegeRemoved === true);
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
    return siege ? defenderDestination(siege) : null;
}

function defenderDestination(siege) {
    if (!siege.active()) return siege.definition.defenderRestart;
    const [, , locX, locY, locZ, head] = siege.definition.residence.npcs.find(([role]) => role === 'mass');
    return { locX, locY, locZ, head };
}

function changeGates(actor, group, open, castleId = GLUDIO.id) {
    return sieges.get(castleId)?.changeGates(actor, group, open) ?? false;
}

function restartOptions(actor) {
    const siege = actorSiege(actor);
    const faction = siege?.participant(actor);
    if (!faction) return null;
    const flag = siege.state.battle.flags[clanIdOf(actor)];
    return { town: Rules.exitRestart(siege.definition), castle: faction === 'defender' ? defenderDestination(siege) : null,
        headquarters: faction === 'attacker' && flag?.hp > 0 ? flag.position : null };
}

function siegeTeleportBlocked(destination, npcId, upcomingCastle) {
    const towns = require('../World/TownRespawn').towns;
    const closes = castle => castle.gatekeeperIds.includes(Number(npcId)) || contains(destination, castle.battlefield)
        || distance(destination, towns[castle.town]) < 3000;
    return Boolean(upcomingCastle && closes(upcomingCastle))
        || [...sieges.values()].some(siege => siege.active() && closes(siege.definition));
}

function townTeleportBlocked(actor, destination, npcId) {
    return (isPlayer(actor) || admitsBot(actor)) && siegeTeleportBlocked(destination, npcId);
}

function trackSummon(summon, session) {
    const siege = actorSiege(session.actor);
    if (!siege) return;
    summon.ownerSession = session;
    summon.siegeCastleId = siege.definition.id;
    siege.summons.add(summon);
}

module.exports = { start, stop, tick, reconcileBotSupplies, isBotSupplyOrderCurrent, isBotSiegeRecallCurrent, isBotSiegeRecallActive, hasActiveSiegeRecall, status, taxIncome24h, apply, active, participant, castleFor, castleDestination, restartOptions,
    syncDoors, syncRelation, relation, enemies, inActiveBattlefield, recordFieldDefeat, canGuardAttack, guardHealTarget, canHarm, blocksSkill, hitStructure,
    pvpContext, allowsPvpImpact, entryDestination, admitMovement, guardDied, castFailure, buildHeadquarters, capture,
    changeGates, townTeleportBlocked, siegeTeleportBlocked, trackSummon, admitsBot, enabled: () => sieges.size > 0,
    battlefield: castleId => sieges.get(castleId),
    dialogCastle: npc => ['herald', 'doorman'].includes(npc?.siegeType) ? npcSiege(npc)?.definition : null };
