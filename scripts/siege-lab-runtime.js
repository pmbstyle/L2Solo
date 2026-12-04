'use strict';

// This preload is used only by siege-lab.js. The ordinary server never loads it.
if (!require('node:worker_threads').isMainThread) return;

const fs = require('node:fs');
const path = require('node:path');
const run = process.env.L2NODE_SIEGE_LAB;
const lab = path.resolve(__dirname, '../tmp/siege-lab');
if (!run || path.dirname(run) !== lab || !path.basename(run).startsWith('run-') ||
    process.env.L2NODE_CONFIG_FILE !== path.join(run, 'world.ini') || process.env.L2NODE_SHARED_CONFIG_FILE) {
    throw new Error('The siege lab preload needs its own world configuration');
}

require('../src/Global');
const config = global.options.default;
if (['AuthServer', 'GameServer', 'WorldObserver'].some(section => config[section].hostname !== '127.0.0.1') ||
    config.Database.path !== path.join(run, 'world.sqlite') ||
    config.Database.historyPath !== path.join(run, 'history.sqlite')) {
    throw new Error('The siege lab must use loopback and its own databases');
}

const runtime = require('../src/GameServer/Siege/Runtime');
const { CastleSiege } = require('../src/GameServer/Siege/CastleSiege');
const { position, contains } = require('../src/GameServer/Siege/Rules');
const Npc = invoke('GameServer/Npc/Npc');
const geo = invoke('GameServer/Geodata/GeodataEngine');
const population = invoke('GameServer/Bot/Population/PopulationService');
const life = invoke('GameServer/Bot/Population/BotLifeState');
const clans = invoke('GameServer/Clan/ClanService');
const { siegeMaterials, supplyList } = require('../src/GameServer/Siege/BotAttackPlan');
const roster = JSON.parse(fs.readFileSync(path.join(run, 'roster.json'), 'utf8'));
const rosters = [roster, ...(roster.rivals || [])];
// Native startup also creates static vendor bots. Keep the lab to its seeded clans and witness.
invoke('GameServer/Bot/BotManager').provisionAndSpawn = () => {};

const activations = new Map();
const requestActivation = population.requestActivation;
population.requestActivation = async function (member, reason, options) {
    const result = await requestActivation.call(this, member, reason, options);
    if (reason === 'castle_siege') {
        activations.set(member.characterId, { at: Date.now(), ok: result?.ok, reason: result?.reason });
    }
    return result;
};

function isWitness(actor) {
    const session = actor?.ownerSession || actor?.session;
    return session?.accountId === 'siegewatch' && session.characterName === 'SiegeWitness';
}

function witnessCanEnter(siege, actor) {
    return siege.definition.id === roster.castleId && siege.active() && siege.outerBreached() && isWitness(actor);
}

const admitEntry = CastleSiege.prototype.admitEntry;
CastleSiege.prototype.admitEntry = function (actor, from, segment) {
    if (witnessCanEnter(this, actor)) {
        return contains(from, this.definition.battlefield) && geo.canWalkStraight(...segment);
    }
    return admitEntry.call(this, actor, from, segment);
};
const canEnterInterior = CastleSiege.prototype.canEnterInterior;
CastleSiege.prototype.canEnterInterior = function (actor) {
    return witnessCanEnter(this, actor) || canEnterInterior.call(this, actor);
};
const isValidAggroTarget = Npc.prototype.isValidAggroTarget;
Npc.prototype.isValidAggroTarget = function (actor) {
    return !isWitness(actor) && isValidAggroTarget.call(this, actor);
};
const canHarm = runtime.canHarm;
runtime.canHarm = (actor, target, skill) => !isWitness(actor) && !isWitness(target) && canHarm(actor, target, skill);

function observe(siege, member) {
    const live = siege.world.registeredActorById(member.characterId);
    const actor = live?.actor;
    if (!actor) {
        const cold = life.cachedState(member.characterId);
        const order = cold?.stats?.siegeSupplyPreparation;
        const supplies = roster.procurement && cold && [roster.members[0].characterId, ...roster.engineers].includes(member.characterId)
            ? siegeMaterials(cold, roster.members[0].characterId, roster.engineers)
                .map(({ id, count }) => ({ id, count, onHand: cold.inventory?.[id]?.amount || 0 })) : undefined;
        return { ...member, online: false, location: cold?.loc, activity: cold?.activity, supplyOrder: order, supplies,
            activation: activations.get(member.characterId) };
    }
    const { session } = live;
    const location = position(actor);
    const route = session.lastPathfinding;
    const cast = actor.attack?.activeCast;
    return { ...member, online: true, location, inBattlefield: contains(location, siege.definition.battlefield),
        hp: actor.fetchHp(), mp: actor.fetchMp(), party: session.botSiegeParty,
        order: session.lastDecision?.action, target: session.siegePvpFocus?.id || session.siegeFocusId,
        seated: actor.state.fetchSeated(), moving: Boolean(actor.state.fetchTowards()), swinging: Boolean(actor.state.fetchHits()),
        cast: cast && { skillId: cast.skill.fetchSelfId(), targetId: cast.target?.fetchId(), landsAt: cast.landsAt },
        combat: session.lastCombatDecision, route: route && { routeUsable: route.routeUsable, movementRejected: route.movementRejected } };
}

function npcStatus(npc) {
    return { id: npc.fetchId(), type: npc.siegeType, key: npc.siegeKey, hp: npc.fetchHp(), location: position(npc) };
}

let ready = false;
let armed = false;
let lastJournal = 0;
let previous = '';
let previousError = '';
let hotLeader;
const request = path.join(run, 'arm.json');
const resumed = fs.existsSync(path.join(run, 'ready.pid'));
const snapshot = path.join(run, 'state.json');
const log = path.join(run, 'siege.jsonl');
const instance = process.env.L2NODE_SIEGE_LAB_INSTANCE;
const stopRequest = instance && path.join(run, `stop-${instance}`);
const timer = setInterval(() => {
    try {
        if (stopRequest && fs.existsSync(stopRequest)) {
            clearInterval(timer);
            process.once('exit', () => fs.writeFileSync(path.join(run, `stopped-${instance}`), ''));
            process.kill(process.pid, 'SIGTERM');
            return;
        }
        const siege = runtime.battlefield(roster.castleId);
        if (!siege || !population.started) return;
        // Resuming a run must preserve withdrawals, owner and intact flags.
        if (!ready && !resumed) for (const order of rosters) {
            if (siege.state.botAttacks?.[order.clanId] || siege.state.owner === order.clanId) continue;
            if (order.playerLed) {
                if (siege.state.registrations[order.clanId] !== 'attacker') {
                    siege.revise(next => { next.registrations[order.clanId] = 'attacker'; });
                }
                continue;
            }
            const clan = clans.findById(order.clanId);
            const members = order.members.map(member => life.cachedState(member.characterId));
            const ids = order.members.map(member => member.characterId);
            if (!clan || clan.members.length !== ids.length || !clan.members.every(member => ids.includes(member.id))
                || members.some(member => !member || !roster.procurement && supplyList(member, clan.leaderId, order.engineers).length)) {
                throw new Error('The live siege roster or supplies do not match the fixture');
            }
            if (!siege.enlistBots(clan, ids, order.parties, order.engineers, order.reserve, order.plan)) {
                throw new Error(`Could not register ${clan.name} for ${siege.definition.name}`);
            }
        }
        if (!ready && !resumed && roster.procurement) {
            hotLeader ||= population.requestActivation(life.cachedState(roster.members[0].characterId), 'manual', { readyOnActivation: true })
                .then(result => {
                    if (!result?.ok) throw Error(`Could not activate the procurement fixture leader: ${result?.reason}`);
                    fs.writeFileSync(path.join(run, 'leader-hot.json'), JSON.stringify({ at: Date.now(), id: roster.members[0].characterId }));
                }).catch(error => console.error('[SiegeLab]', error.stack));
        }
        if (!armed && fs.existsSync(request)) {
            const { at } = JSON.parse(fs.readFileSync(request, 'utf8'));
            if (siege.state.startsAt !== at && siege.state.owner !== roster.clanId) {
                if (!Number.isSafeInteger(at) || at < Date.now() + 65000 || siege.active()
                    || rosters.some(order => order.playerLed ? siege.state.registrations[order.clanId] !== 'attacker'
                        : !siege.state.botAttacks?.[order.clanId]) || siege.state.owner) {
                    throw new Error('A new siege requires the prepared clan and at least 65 seconds to assemble');
                }
                siege.revise(next => { next.startsAt = at; next.endsAt = at + siege.config.duration; });
            }
            armed = true;
        }
        const { startsAt, endsAt, owner, registrations, botAttacks, botGarrison, playerPlans, battle } = siege.state;
        const botAttack = botAttacks?.[roster.clanId];
        const now = Date.now();
        const bots = rosters.flatMap(order => order.members.map(member => observe(siege, { ...member, clanId: order.clanId })));
        const doors = [...siege.doors].map(([id, door]) => ({ id, objectId: door.fetchId(), hp: door.fetchHp(), open: door.siegeOpen }));
        const flags = [...siege.objects].filter(npc => npc.siegeType === 'flag').map(npcStatus);
        const towers = [...siege.objects].filter(npc => npc.siegeType === 'tower').map(npcStatus);
        const summons = [...siege.summons].filter(npc => npc.fetchHp() > 0).map(npcStatus);
        const online = bots.filter(bot => bot.online).length;
        const inBattlefield = bots.filter(bot => bot.inBattlefield).length;
        const witness = siege.world.user.sessions.find(session => isWitness(session.actor))?.actor;
        const guardLocations = [...siege.guards.values()].map(npcStatus);
        const state = { castle: siege.definition.name, time: new Date(now).toISOString(), instance, armed, active: siege.active(), startsAt, endsAt, owner,
            registrations, botAttack, botAttacks, botGarrison, playerPlans, battle, online, inBattlefield, doors, flags, towers, summons,
            guards: siege.guards.size, guardLocations, witness: witness ? position(witness) : null, bots };
        fs.writeFileSync(`${snapshot}.tmp`, JSON.stringify(state, null, 2));
        fs.renameSync(`${snapshot}.tmp`, snapshot);
        const approaches = Object.values(botAttacks || {}).map(({ clanId, door, useGolem }) => [clanId, door, useGolem]);
        const milestone = JSON.stringify([armed, state.active, owner, online, inBattlefield, approaches,
            flags.length, towers.length, summons.length, state.guards, doors.filter(door => door.hp <= 0)]);
        if (previous !== milestone || now - lastJournal >= 10000) {
            fs.appendFileSync(log, `${JSON.stringify(state)}\n`);
            previous = milestone;
            lastJournal = now;
        }
        if (!ready) {
            fs.writeFileSync(path.join(run, 'ready.pid'), String(process.pid));
            ready = true;
        }
    } catch (error) {
        if (previousError !== error.message) console.error('[SiegeLab]', error.stack);
        previousError = error.message;
    }
}, 1000);
timer.unref();
