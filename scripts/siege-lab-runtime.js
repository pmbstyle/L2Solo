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
const playerDefense = roster.playerLed && roster.defendingClanId === roster.clanId;
// Native startup also creates static vendor bots. Keep the lab to its seeded clans and witness.
invoke('GameServer/Bot/BotManager').provisionAndSpawn = () => {};

const activations = new Map();
const retakingMembers = new Set(roster.retakeDelayMs ? roster.rivals[0].members.map(member => member.characterId) : []);
if (roster.retakeDelayMs) {
    const commit = CastleSiege.prototype.commit;
    CastleSiege.prototype.commit = function (next, ...args) {
        if (this.definition.id === roster.castleId && this.state?.owner === roster.defendingClanId
            && next.owner === roster.clanId && next.battle?.captured) {
            const attack = next.botAttacks?.[roster.defendingClanId];
            if (!attack) throw Error('Missing former owner retake party');
            next.battle.labRetake = { at: this.clock() + roster.retakeDelayMs, attack };
            delete next.botAttacks[roster.defendingClanId];
        }
        return commit.call(this, next, ...args);
    };
}
const requestActivation = population.requestActivation;
population.requestActivation = async function (member, reason, options) {
    if (retakingMembers.has(member?.characterId)) {
        const battle = runtime.battlefield(roster.castleId)?.state.battle;
        if (!battle?.captured || battle.labRetake) return { ok: false, reason: 'waiting_for_lab_retake' };
    }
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

const defenseHits = new Map();
// A repeatable window for a counterattack: the main column stages on the
// eastern field, leaving a healer and a tank at the actual, full-health HQ.
// Combat on contact, all defender decisions and all damage are native.
if (roster.sortie) {
    const assault = require('../src/GameServer/Siege/BotAssault');
    const nativeTick = assault.tick;
    const sentries = new Set(roster.members.filter(m => ['Mender', 'Shield'].includes(m.name)).map(m => m.characterId));
    assault.tick = function (session, bot, ai, at) {
        const siege = runtime.battlefield(roster.castleId);
        const flag = siege?.state.battle?.flags[roster.clanId];
        if (bot.fetchClanId() !== roster.clanId || !flag?.hp || bot.isDead() || bot.state.fetchCasts()
            || siege.world.actorSessionsNear(position(bot), 800).some(s => !s.actor.isDead() && runtime.enemies(bot, s.actor))) {
            return nativeTick(session, bot, ai, at);
        }
        const guard = sentries.has(bot.fetchId());
        if (require('../src/GameServer/Actor/Generics/Posture')(session, bot, false) || bot.state.fetchAnimated()) return true;
        const locX = flag.position.locX + (guard ? 64 : 1950) + (bot.fetchId() % 5) * 32;
        const locY = flag.position.locY + (bot.fetchId() % 7) * 32;
        const point = { locX, locY, locZ: geo.getHeight(locX, locY, flag.position.locZ) };
        if (Math.hypot(bot.fetchLocX() - locX, bot.fetchLocY() - locY) > 72 && !session.pendingPathRequest
            && !bot.state.fetchTowards()) bot.moveTo({ from: position(bot), to: point, exactRouteLeg: true, pathMaxNodes: 18000 });
        session.lastDecision = { action: guard ? 'lab_guard_flag' : 'lab_muster', at };
        return true;
    };
}
if (roster.defendingClanId) {
    const Attack = require('../src/GameServer/Actor/Attack');
    const { SEAL, distance } = require('../src/GameServer/Siege/Rules');
    const casts = new WeakMap();
    const controls = new WeakMap();
    let resolvingSkill;
    const castLog = path.join(run, 'seal-casts.jsonl');
    function describe(actor) {
        return { id: actor.fetchId(), name: actor.fetchName?.(), clan: actor.fetchClanId?.(), type: actor.siegeType };
    }
    function logCast(record, event, details = {}) {
        const time = Date.now();
        fs.appendFileSync(castLog, JSON.stringify({ ...record, event, time, elapsedMs: time - record.started, ...details }) + '\n');
    }
    function logCancellation(attack, record, fallback) {
        const cause = controls.get(attack) || resolvingSkill;
        if (cause?.source && cause.source.fetchId() !== record.caster.id)
            logCast(record, cause.effect ? 'control' : 'skill', { source: describe(cause.source), skill: cause.skill, effect: cause.effect });
        else logCast(record, fallback, { trace: new Error().stack.split('\n').slice(3, 7) });
    }
    const restrictions = invoke('GameServer/Effects/EffectRestrictions');
    const interrupt = restrictions.interruptOnApply;
    restrictions.interruptOnApply = function (session, actor, effect, source = session?.actor) {
        if (!casts.has(actor?.attack)) return interrupt.call(this, session, actor, effect, source);
        controls.set(actor.attack, { source, effect: effect?.key, skill: effect?.skillId ?? resolvingSkill?.skill });
        try { return interrupt.call(this, session, actor, effect, source); }
        finally { controls.delete(actor.attack); }
    };
    const begin = Attack.prototype.beginRemoteCast;
    Attack.prototype.beginRemoteCast = function (session, actor, target, skill) {
        const result = begin.call(this, session, actor, target, skill);
        if (skill.fetchSelfId() !== SEAL || !this.activeCast) return result;
        const siege = runtime.battlefield(roster.castleId);
        const record = { caster: describe(actor), artifact: target.siegeKey, started: Date.now(), startsAt: siege.state.startsAt };
        const allies = siege.world.actorSessionsNear(position(actor), 650).filter(s => s.actor !== actor
            && !s.actor.isDead() && s.actor.fetchClanId() === actor.fetchClanId());
        casts.set(this, record);
        logCast(record, 'start', { durationMs: skill.fetchCalculatedHitTime(), allies: allies.map(s => ({
            name: s.actor.fetchName(), distance: Math.round(distance(position(actor), position(s.actor))),
            order: s.lastDecision?.action, target: s.siegePvpFocus?.id || s.lastDecision?.targetId })) });
        return result;
    };
    const abort = Attack.prototype.abortCast;
    Attack.prototype.abortCast = function (session, actor, options) {
        const record = casts.get(this);
        if (record && actor.state.fetchCasts()) {
            casts.delete(this);
            const source = options?.interruptedBy;
            if (source) logCast(record, 'hit', { source: describe(source), damage: options.damage });
            else logCancellation(this, record, 'aborted');
        }
        return abort.call(this, session, actor, options);
    };
    const clear = Attack.prototype.clearTimers;
    Attack.prototype.clearTimers = function () {
        const record = casts.get(this);
        if (record) { casts.delete(this); logCancellation(this, record, 'cancelled'); }
        return clear.call(this);
    };
    const land = Attack.prototype.landRemoteCast;
    Attack.prototype.landRemoteCast = function (session, actor, target, skill, cast) {
        const record = casts.get(this);
        if (record && skill.fetchSelfId() === SEAL) casts.delete(this);
        const previousSkill = resolvingSkill;
        resolvingSkill = { source: actor, skill: skill.fetchSelfId() };
        let result;
        try { result = land.call(this, session, actor, target, skill, cast); }
        finally { resolvingSkill = previousSkill; }
        if (record && skill.fetchSelfId() === SEAL) {
            const { owner, battle } = runtime.battlefield(roster.castleId).state;
            logCast(record, owner === record.caster.clan || battle?.seals?.[record.artifact] === record.caster.clan ? 'sealed' : 'failed');
        }
        return result;
    };
    const nativeHit = Attack.prototype.hit;
    Attack.prototype.hit = function (session, actor, target, amount, context = {}) {
        const post = session?.siegeDefensePost;
        if (!post || session.actor !== actor || Math.abs(actor.fetchLocZ() - post.point.locZ) > 96
            || Math.hypot(actor.fetchLocX() - post.point.locX, actor.fetchLocY() - post.point.locY) > 750
            || !(runtime.enemies(actor, target) || post.kind === 'flag' && target?.siegeType === 'flag' && runtime.canHarm(actor, target))) {
            return nativeHit.call(this, session, actor, target, amount, context);
        }
        const vitals = () => target.fetchHp() + (target.fetchCp?.() || 0);
        const before = vitals();
        const result = nativeHit.call(this, session, actor, target, amount, context);
        const loss = Math.max(0, before - vitals());
        const id = actor.fetchId();
        if (!defenseHits.has(id)) defenseHits.set(id, {});
        const byPost = defenseHits.get(id);
        const stats = byPost[post.kind] ??= { attempts: 0, hits: 0, damage: 0, summonHits: 0 };
        stats.attempts++;
        if (loss > 0) {
            stats.hits++;
            stats.damage += loss;
            if (target.fetchOwnerId?.()) stats.summonHits++;
            if (post.kind === 'pursuit') {
                const victim = (stats.victims ??= {})[target.fetchId()] ??= { damage: 0, kills: 0 };
                victim.damage += loss;
                if (target.isDead()) {
                    victim.kills++;
                    stats.kills = (stats.kills || 0) + 1;
                }
            }
        }
        return result;
    };
}

function observe(siege, member) {
    const live = siege.world.registeredActorById(member.characterId);
    const actor = live?.actor;
    const hits = defenseHits.get(member.characterId);
    if (!actor) {
        const cold = life.cachedState(member.characterId);
        const order = cold?.stats?.siegeSupplyPreparation;
        const supplies = roster.procurement && cold && [roster.members[0].characterId, ...roster.engineers].includes(member.characterId)
            ? siegeMaterials(cold, roster.members[0].characterId, roster.engineers)
                .map(({ id, count }) => ({ id, count, onHand: cold.inventory?.[id]?.amount || 0 })) : undefined;
        return { ...member, online: false, location: cold?.loc, activity: cold?.activity, supplyOrder: order, supplies, wallHits: hits?.wall, defenseHits: hits,
            activation: activations.get(member.characterId) };
    }
    const { session } = live;
    const location = position(actor);
    const route = session.lastPathfinding;
    const cast = actor.attack?.activeCast;
    return { ...member, online: true, location, inBattlefield: contains(location, siege.definition.battlefield),
        hp: actor.fetchHp(), mp: actor.fetchMp(), party: session.botSiegeParty,
        order: session.lastDecision?.action, defensePost: session.siegeDefensePost, wallHits: hits?.wall, defenseHits: hits,
        target: session.siegePvpFocus?.id || session.siegeFocusId || session.lastDecision?.targetId,
        seated: actor.state.fetchSeated(), moving: Boolean(actor.state.fetchTowards()), swinging: Boolean(actor.state.fetchHits()),
        cast: cast && { skillId: cast.skill.fetchSelfId(), targetId: cast.target?.fetchId(), landsAt: cast.landsAt },
        combat: session.lastCombatDecision, route: route && { routeUsable: route.routeUsable, movementRejected: route.movementRejected } };
}

function npcStatus(npc) {
    return { id: npc.fetchId(), type: npc.siegeType, key: npc.siegeKey, hp: npc.fetchHp(), location: position(npc) };
}

let ready = false;
let lastJournal = 0;
let previous = '';
let previousError = '';
let hotLeader;
const request = path.join(run, 'arm.json');
const resumed = fs.existsSync(path.join(run, 'ready.pid'));
const snapshot = path.join(run, 'state.json');
let armed = resumed && fs.existsSync(snapshot) && Boolean(JSON.parse(fs.readFileSync(snapshot, 'utf8')).armed);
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
        if (!ready && !resumed && roster.defendingClanId && !siege.state.owner) {
            siege.revise(next => { next.owner = roster.defendingClanId; });
            if (playerDefense) siege.replaceDoors();
        }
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
        if ((roster.retakeDelayMs || playerDefense) && !armed && !fs.existsSync(request)
            && siege.world.registeredActorById(roster.members[0].characterId)?.session.nativeSiegeTactics?.castleId === roster.castleId) {
            fs.writeFileSync(request, JSON.stringify({ at: Date.now() + 120000 }), { flag: 'wx' });
        }
        if (!armed && fs.existsSync(request)) {
            const { at } = JSON.parse(fs.readFileSync(request, 'utf8'));
            if (siege.state.startsAt !== at && (playerDefense || siege.state.owner !== roster.clanId)) {
                if (!Number.isSafeInteger(at) || at < Date.now() + 65000 || siege.active()
                    || rosters.filter(order => order.clanId !== roster.defendingClanId).some(order =>
                        order.playerLed ? siege.state.registrations[order.clanId] !== 'attacker' : !siege.state.botAttacks?.[order.clanId])
                    || siege.state.owner !== (roster.defendingClanId || 0)) {
                    throw new Error('A new siege requires the prepared clan and at least 65 seconds to assemble');
                }
                siege.revise(next => {
                    next.startsAt = at;
                    next.endsAt = at + siege.config.duration;
                    if (roster.retakeDelayMs) next.botGarrison = {
                        clanId: roster.defendingClanId, parties: roster.rivals[0].parties, until: next.endsAt
                    };
                });
            }
            armed = true;
        }
        const wave = siege.state.battle?.labRetake;
        if (wave && siege.active() && siege.state.owner === roster.clanId && siege.clock() >= wave.at) {
            siege.revise(next => {
                next.botAttacks[roster.defendingClanId] = wave.attack;
                delete next.battle.labRetake;
            });
        }
        if (roster.startBreached && siege.active() && !siege.state.battle.captured && !siege.outerBreached()) {
            const profile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(roster.castleId);
            const gate = siege.doors.get(profile.approaches[0].door);
            siege.hitStructure(gate, gate.fetchHp());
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
