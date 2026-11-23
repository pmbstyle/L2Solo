'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('castle-siege');
require('../src/Global');
fixture.assertConfigured(options.default);

const Data = invoke('GameServer/DataCache');
const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const ClanService = invoke('GameServer/Clan/ClanService');
const Actor = invoke('GameServer/Actor/Actor');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Siege = require('../src/GameServer/Siege/Runtime');
const { CASTLES, GLUDIO, position, exitRestart, contains } = require('../src/GameServer/Siege/Rules');
const Barriers = require('../src/GameServer/Siege/Barriers');
const Shared = invoke('GameServer/Network/Shared');
const charSelected = invoke('GameServer/Network/Request/CharSelected');
const validatePosition = invoke('GameServer/Network/Request/ValidatePosition');

const NOOP = () => {};
const START = Date.parse('2026-01-04T20:00:00Z');
const config = { firstStartAt: new Date(START).toISOString(), registrationLeadMinutes: 1 };
let now = START - 120000;

function player(id, clanId, coords, accountId = 'player_' + id, items = []) {
    const session = { accountId, dataSendToMe: NOOP, dataSendToOthers: NOOP, dataSendToMeAndOthers: NOOP };
    const template = Data.classTemplates.find(row => row.classId === 57);
    session.setActor = properties => {
        session.actor = new Actor(session, { ...utils.crushOb(template), ...properties,
            paperdoll: utils.tupleAlloc(16, {}) });
    };
    session.setActor({ id, classId: 57, clanId, level: 66, name: accountId, title: '', ...coords, items });
    session.actor.setMp(2000);
    session.actor.setHp(2000);
    return session;
}

function object(type, key) {
    return World.npc.spawns.find(npc => npc.siegeType === type && (key === undefined || npc.siegeKey === key));
}

async function selectInside(session, inside) {
    const saved = { ...session.actor.model, ...inside, items: [] };
    const { fetchCharacters, fetchClassInformation } = Shared;
    session.actor = null;
    Shared.fetchCharacters = async () => [saved];
    Shared.fetchClassInformation = async () => ({});
    try {
        await charSelected(session, Buffer.alloc(5));
        return session.actor;
    } finally {
        Object.assign(Shared, { fetchCharacters, fetchClassInformation });
    }
}

async function verifyPvpBoundary(leader, rival, pending) {
    const y = GLUDIO.battlefield[4];
    const inside = { locX: -18100, locY: y - 10, locZ: -3000 };
    const outside = { ...inside, locY: y + 5 };
    const actor = leader.actor;
    const victim = rival.actor;
    const oldRandom = Math.random;
    const oldPrepare = actor.attack.prepareMeleeHit;
    World.user.sessions = [leader, rival];
    actor.automation.scheduleAction = (_session, _actor, _target, _range, callback) => callback();
    actor.attack.prepareMeleeHit = () => ({ damage: 100, flags: 0 });
    try {
        Math.random = () => 0;
        actor.setLocXYZH(inside);
        victim.setLocXYZH(inside);
        victim.setCp(0);
        const hp = victim.fetchHp();
        const pk = actor.fetchPk();
        assert(Siege.enemies(actor, victim));
        invoke(path.actor).attackRequest(leader, actor, { id: victim.fetchId(), ctrl: false });
        await new Promise(setImmediate);
        assert.equal(pending.length, 2, 'siege enemies can attack without Ctrl');
        victim.setLocXYZH(outside);
        pending.shift()();
        pending.shift()();
        assert.equal(pending.length, 0, 'the automatic swing stops at the battlefield boundary');
        assert.equal(victim.fetchHp(), hp);
        assert.equal(actor.fetchPk(), pk);
        assert.equal(actor.fetchPvpFlag(), 0);

        victim.setLocXYZH(inside);
        invoke(path.actor).attackRequest(leader, actor, { id: victim.fetchId(), ctrl: false });
        await new Promise(setImmediate);
        pending.shift()();
        assert.equal(victim.fetchHp(), hp - 100, 'a swing that stays on the battlefield still hits');
        victim.setLocXYZH(outside);
        pending.shift()();
        assert.equal(pending.length, 0);

        victim.setLocXYZH(inside);
        actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
        actor.setDestId(victim.fetchId());
        actor.skillRequest({ selfId: 1177, ctrl: false });
        await new Promise(setImmediate);
        assert.equal(actor.attack.activeCast?.skill.fetchSelfId(), 1177);
        // The animation can launch while both are inside. The hit needs its
        // own validation after the enemy steps out.
        assert.equal(pending.length, 2);
        pending.shift()();
        victim.setLocXYZH(outside);
        const mp = actor.fetchMp();
        pending.shift()();
        assert.equal(victim.fetchHp(), hp - 100);
        assert.equal(actor.fetchMp(), mp);
        assert.equal(actor.state.fetchCasts(), false);
        assert.equal(actor.fetchPvpFlag(), 0);

        victim.setLocXYZH(inside);
        actor.skillset.populateSnapshot([{ selfId: 1168, level: 1 }]);
        const poison = actor.skillset.fetchSkill(1168);
        const realSetInterval = global.setInterval;
        let tick;
        try {
            global.setInterval = (callback, ms) => {
                if (ms === 3000) tick = callback;
                return realSetInterval(callback, ms);
            };
            const result = invoke('GameServer/Skills/C4SkillEffects').execute(leader, actor, victim, poison);
            assert(result.effect?.dot.siegeContext);
        } finally {
            global.setInterval = realSetInterval;
        }
        victim.setCp(0);
        const beforePoison = victim.fetchHp();
        tick();
        const poisonedHp = victim.fetchHp();
        assert(poisonedHp < beforePoison, 'an applied poison keeps ticking on the battlefield');
        victim.setLocXYZH(outside);
        tick();
        assert.equal(victim.fetchHp(), poisonedHp, 'a periodic effect admitted by siege PvP stops at the boundary');
    } finally {
        World.user.sessions = [];
        Math.random = oldRandom;
        actor.attack.prepareMeleeHit = oldPrepare;
        actor.setLocXYZH(GLUDIO.herald.position);
    }
}

async function verifyTowerEntry(castle, contender) {
    const towerIds = { Aden: [101, 102], Goddard: [1, 2] }[castle.name];
    if (!towerIds) return;
    const entrant = player(2000200 + castle.id, contender.actor.fetchClanId(), castle.herald.position);
    try {
        for (const id of towerIds) {
            const coords = { ...castle.towers.find(tower => tower.id === id).position };
            coords.locZ = Geo.getHeight(coords.locX, coords.locY, coords.locZ);
            const actor = await selectInside(entrant, coords);
            assert.deepEqual(position(actor), exitRestart(castle), castle.name + ' offline attacker is displaced from tower ' + id);

            const leader = contender.actor;
            leader.setLocXYZH(coords);
            const hq = leader.skillset.fetchSkill(247);
            assert.match(Siege.castFailure(leader, leader, hq), /outside the castle walls/);
            const belowPlatform = { ...coords, locZ: coords.locZ - 512 };
            leader.setLocXYZH(belowPlatform);
            assert.equal(Siege.entryDestination(leader), null, castle.name + ' only the tower floor is part of the added area');

            actor.setIsOnline(true);
            actor.setLocXYZH(belowPlatform);
            assert.equal(Siege.admitMovement(actor, coords), false, 'movement into the tower area still needs a breach');
        }
    } finally {
        entrant.actor?.destructor();
    }
}

async function verifyOtherCastles(store, clans, config) {
    const effects = invoke('GameServer/Skills/C4SkillEffects');
    const herald = require('../src/GameServer/Siege/Herald');
    const byCastle = (castle, type, key) => World.npc.spawns.find(npc => npc.siegeCastleId === castle.id &&
        npc.siegeType === type && (key === undefined || npc.siegeKey === key));
    const otherCastles = CASTLES.filter(castle => castle.id !== GLUDIO.id);
    const start = now + 120000;
    const contenders = new Map();
    for (const castle of otherCastles) {
        const clanId = castle.id + 10;
        const contender = player(2000100 + castle.id, clanId, castle.herald.position);
        contenders.set(castle.id, contender);
        clans.set(clanId, { id: clanId, leaderId: contender.actor.fetchId(), level: 4, name: castle.name, members: [] });
        store.saveCastleSiege(castle.id, { startsAt: start, endsAt: start + 120000, owner: 0, registrations: {}, battle: null });
    }
    Siege.start(World, store, config, () => now);
    try {
        for (const castle of otherCastles) {
            const contender = contenders.get(castle.id);
            World.npcTalk(contender, byCastle(castle, 'herald'));
            await herald.handle(contender, ['castle-siege', 'attack']);
            const registrations = Siege.status(castle.id).registrations;
            assert.deepEqual(registrations, { [contender.actor.fetchClanId()]: 'attacker' });
            assert(contains(castle.defenderRestart, castle.battlefield), castle.name + ' defender restart');
        }

        now = start;
        Siege.tick();
        for (const castle of otherCastles) {
            const contender = contenders.get(castle.id);
            const actor = contender.actor;
            const { name } = castle;
            assert(Siege.active(castle.id), name);
            assert.equal(World.npc.spawns.filter(npc => npc.siegeCastleId === castle.id && npc.siegeType === 'guard').length,
                castle.guards.length, name + ' native guards');
            await verifyTowerEntry(castle, contender);
            const gate = byCastle(castle, 'door', castle.doors.find(door => door.group === 'outer').id);
            const { locX: x, locY: y, locZ: z } = position(gate);
            const longX = gate.siegeDoor.bounds[3] - gate.siegeDoor.bounds[0] > gate.siegeDoor.bounds[4] - gate.siegeDoor.bounds[1];
            const approach = longX ? [x, y - 64] : [x - 64, y];
            const departure = longX ? [x, y + 64] : [x + 64, y];
            const entry = [...approach, Geo.getHeight(...approach, z), ...departure, Geo.getHeight(...departure, z)];
            assert.equal(Geo.canWalkStraight(...entry), false, name + ' closed outer gate');
            const artifact = byCastle(castle, 'artifact');
            actor.setLocXYZH(position(artifact));
            const seal = actor.skillset.fetchSkill(246);
            assert.match(Siege.castFailure(actor, artifact, seal), /outer defenses/, name);
            actor.setLocXYZH(position(gate));
            const remoteCastle = otherCastles[(otherCastles.indexOf(castle) + 1) % otherCastles.length];
            const remoteGate = byCastle(remoteCastle, 'door');
            assert.equal(Siege.canHarm(actor, remoteGate), false, 'damage belongs to the local siege');
            assert.equal(Siege.enemies(actor, contenders.get(remoteCastle.id).actor), false);
            assert.equal(Siege.townTeleportBlocked(actor, { locX: 0, locY: 0, locZ: 0 }, castle.gatekeeperIds[0]), true);
            actor.attack.hit(contender, actor, gate, gate.fetchHp());
            assert.equal(gate.fetchHp(), 0, name + ' outer gate HP');
            assert.equal(store.loadCastleSiege(castle.id).battle.doors[gate.siegeKey], 0);
            assert.equal(Geo.canWalkStraight(...entry), true, name + ' destroyed outer gate');

            if (castle.artifacts.length === 1) {
                const door = byCastle(castle, 'door', castle.doors.find(door => door.group === 'inner').id);
                actor.setLocXYZH(position(door));
                actor.attack.hit(contender, actor, door, door.fetchHp());
                actor.setLocXYZH(position(artifact));
                assert.equal(effects.execute(contender, actor, artifact, seal).applied, true, name + ' capture');
                assert.equal(Siege.castleFor(actor.fetchClanId()), castle.id);
                assert.deepEqual(Siege.castleDestination(actor), castle.defenderRestart);
                assert.equal(Siege.active(castle.id), false);
                const serviceDoor = byCastle(castle, 'door', castle.doors.find(door => door.group === 'service').id);
                assert.equal(serviceDoor.siegeOpen, false);
                assert(Siege.changeGates(actor, 'inner', true, castle.id));
                assert.equal(serviceDoor.siegeOpen, true, name + ' owner can operate the auxiliary doors');
                continue;
            }

            const rear = byCastle(castle, 'door', castle.doors.find(door => door.invulnerable).id);
            actor.setLocXYZH(position(rear));
            assert.equal(Siege.canHarm(actor, rear), false);
            const back = position(rear);
            const rearEntry = [back.locX, back.locY - 64, back.locZ, back.locX, back.locY + 64, back.locZ];
            assert.equal(Barriers.blocks(...rearEntry), true);
            for (const altar of castle.artifacts) {
                const door = byCastle(castle, 'door', altar.requiredDoors[0]);
                actor.setLocXYZH(position(door));
                actor.attack.hit(contender, actor, door, door.fetchHp());
            }
            actor.setLocXYZH(position(artifact));
            assert.equal(effects.execute(contender, actor, artifact, seal).applied, true);
            assert.equal(store.loadCastleSiege(castle.id).battle.seals[artifact.siegeKey], actor.fetchClanId());
            assert.equal(Siege.castleFor(actor.fetchClanId()), 0, 'Goddard requires both altars');
            assert.match(Siege.castFailure(actor, artifact, seal), /already sealed/);
            Siege.stop(World);
            Siege.start(World, store, config, () => now);
            const second = byCastle(castle, 'artifact', castle.artifacts[1].npcId);
            actor.setLocXYZH(position(second));
            assert.equal(effects.execute(contender, actor, second, seal).applied, true);
            assert.equal(Siege.castleFor(actor.fetchClanId()), castle.id);
            assert.equal(store.loadCastleSiege(castle.id).owner, actor.fetchClanId());
            assert.equal(byCastle(castle, 'door', rear.siegeKey).siegeOpen, true);
            assert.equal(Barriers.blocks(...rearEntry), false);
        }
        assert.equal(store.loadCastleSiege(GLUDIO.id).owner, 1, 'expansion keeps old Gludio state');
    } finally {
        for (const contender of contenders.values()) contender.actor.destructor();
    }
}

function verifyOverlappingSieges(store, clans, config) {
    const [dion, giran, oren] = [2, 3, 4].map(id => CASTLES.find(castle => castle.id === id));
    const start = now + 120000;
    const attacker = player(2000301, 31, dion.herald.position);
    const observer = player(2000302, 31, oren.doormen[0].position);
    clans.set(31, { id: 31, leaderId: attacker.actor.fetchId(), level: 4, name: 'Shared attacker', members: [] });
    clans.set(32, { id: 32, leaderId: 2000303, level: 4, name: 'Oren attacker', members: [] });
    const doorOrArtifact = (castle, type, key) => World.npc.spawns.find(npc => npc.siegeCastleId === castle.id &&
        npc.siegeType === type && (key === undefined || npc.siegeKey === key));
    const outbox = [];
    observer.dataSendToMe = packet => outbox.push(packet);
    const doorAttackable = door => outbox.find(packet => packet[0] === 0x4d && packet.readInt32LE(1) === door.fetchId())?.readInt32LE(13);

    Siege.stop(World);
    for (const castle of [dion, giran, oren]) {
        const registrations = castle === oren ? { 31: 'attacker', 32: 'attacker' } : { 31: 'attacker' };
        store.saveCastleSiege(castle.id, { startsAt: start, endsAt: start + 120000, owner: 0, registrations, battle: null });
    }
    Siege.start(World, store, config, () => now);
    World.user.sessions = [observer];
    try {
        now = start;
        Siege.tick();
        const orenGate = doorOrArtifact(oren, 'door', oren.doors.find(door => door.group === 'outer').id);
        const giranGate = doorOrArtifact(giran, 'door', giran.doors.find(door => door.group === 'outer').id);
        const outside = { locX: 0, locY: 0, locZ: 0 };
        assert.equal(doorAttackable(orenGate), 1);
        assert.equal(giranGate.siegeOpen, false);
        assert.equal(Siege.townTeleportBlocked(attacker.actor, outside, giran.gatekeeperIds[0]), true);
        outbox.length = 0;

        for (const group of ['outer', 'inner']) {
            const gate = doorOrArtifact(dion, 'door', dion.doors.find(door => door.group === group).id);
            attacker.actor.setLocXYZH(position(gate));
            attacker.actor.attack.hit(attacker, attacker.actor, gate, gate.fetchHp());
        }
        const artifact = doorOrArtifact(dion, 'artifact');
        attacker.actor.setLocXYZH(position(artifact));
        const seal = attacker.actor.skillset.fetchSkill(246);
        assert(invoke('GameServer/Skills/C4SkillEffects').execute(attacker, attacker.actor, artifact, seal).applied);
        assert.equal(Siege.castleFor(31), dion.id);
        assert.equal(Siege.canHarm(observer.actor, orenGate), false);
        assert.equal(doorAttackable(orenGate), 0, 'capturing elsewhere refreshes stationary clients when another siege continues');

        now += 1000;
        Siege.tick();
        assert.equal(Siege.active(giran.id), false, 'finish a siege after its only attacker becomes ineligible');
        assert.equal(giranGate.siegeOpen, true);
        assert.equal(Siege.townTeleportBlocked(attacker.actor, outside, giran.gatekeeperIds[0]), false);
        assert.equal(doorOrArtifact(giran, 'artifact'), undefined);
        const persisted = store.loadCastleSiege(giran.id);
        assert.equal(persisted.battle, null);
        assert.equal(persisted.owner, 0);
        assert.deepEqual(persisted.registrations, {});
        assert(persisted.startsAt > start);
        assert.equal(Siege.active(oren.id), true, 'another eligible attacker keeps the siege running');
    } finally {
        World.user.sessions = [];
        attacker.actor.destructor();
        observer.actor.destructor();
    }
}

async function main() {
    Data.init();
    Database.init();
    const store = Database;
    World.user = { sessions: [], revision: 0 };
    World.npc = { spawns: [], grid: {}, nextId: 1000000, gridKeys: new WeakMap() };
    await Database.createAccount('player_siege', 'fixture');
    const { insertId: leaderId } = await Database.createCharacter('player_siege', {
        name: 'SiegeLeader', race: 4, classId: 57, maxHp: 2000, maxMp: 2000, sex: 0, face: 0, hair: 0, hairColor: 0,
        ...GLUDIO.herald.position
    });
    for (const [selfId, amount] of [[2131, 370], [1459, 300]]) {
        await Database.execute(['INSERT INTO items(characterId,selfId,name,amount) VALUES (?,?,?,?)',
            [leaderId, selfId, 'Siege material', amount]]);
    }
    const gems = async () => (await Database.fetchItems(leaderId)).find(item => item.selfId === 2131)?.amount || 0;
    const leader = player(leaderId, 1, GLUDIO.herald.position, 'player_siege', await Database.fetchItems(leaderId));
    const member = player(2000002, 1, GLUDIO.herald.position);
    const rival = player(2000003, 2, GLUDIO.herald.position);
    const outsider = player(2000004, 0, GLUDIO.herald.position);
    const bot = player(2000005, 1, GLUDIO.herald.position, 'bot_siege_test');
    const straggler = player(2000006, 1, GLUDIO.artifact.position);
    const clans = new Map([
        [1, { id: 1, leaderId: leader.actor.fetchId(), level: 4, name: 'First', members: [] }],
        [2, { id: 2, leaderId: rival.actor.fetchId(), level: 4, name: 'Rival', members: [] }]
    ]);
    const originalFind = ClanService.findById;
    ClanService.findById = id => clans.get(id);
    try {
        Siege.start(World, store, config, () => now);
        assert.equal(Siege.status().startsAt, START);
        assert.equal(Siege.active(), false);
        assert.equal(Siege.apply(member.actor, 'attack'), 'A clan leader of level 4 or higher is required.');
        const herald = object('herald');
        World.npcTalk(leader, herald);
        await require('../src/GameServer/Siege/Herald').handle(leader, ['castle-siege', 'attack']);
        assert.equal(Siege.status().registrations[1], 'attacker', 'register through the normal herald bypass');
        assert.equal(Siege.apply(rival.actor, 'attack'), 'Registered as an attacker.');
        assert.equal(store.loadCastleSiege(1).registrations[1], 'attacker');

        now = START - 60000;
        assert.equal(Siege.apply(leader.actor, 'cancel'), 'Registration is closed.');
        now = START;
        straggler.actor.setIsOnline(true);
        straggler.actor.state.setDead(true);
        World.user.sessions = [straggler];
        Siege.tick();
        World.user.sessions = [];
        assert.equal(Siege.active(), true);
        assert.equal(straggler.actor.fetchLocX(), exitRestart().locX);
        assert.equal(straggler.actor.isDead(), true, 'siege start displaces a corpse without reviving it');
        assert.equal(World.npc.spawns.filter(n => n.siegeType === 'guard').length, 384);
        assert.equal(Siege.participant(bot.actor), false);
        const guard = object('guard');
        const nearGuard = position(guard);
        for (const session of [leader, outsider, bot]) session.actor.setLocXYZH(nearGuard);
        assert.equal(Siege.canGuardAttack(guard, leader.actor), true);
        assert.equal(Siege.canGuardAttack(guard, outsider.actor), false);
        assert.equal(Siege.canGuardAttack(guard, bot.actor), false);

        const inside = position(object('artifact'));
        const unentered = await selectInside(member, inside);
        const neutral = await selectInside(outsider, inside);
        assert.equal(unentered.fetchLocX(), exitRestart().locX, 'an offline attacker must start outside');
        assert.equal(neutral.fetchLocX(), exitRestart().locX, 'a neutral login cannot appear in the castle');

        leader.actor.setLocXYZH(GLUDIO.herald.position);
        assert.equal(Siege.townTeleportBlocked(leader.actor, { locX: -12736, locY: 122816, locZ: -3112 }, 7320), true);
        assert.equal(Siege.townTeleportBlocked(leader.actor, { locX: 0, locY: 0, locZ: 0 }, 7320), false);

        const hq = leader.actor.skillset.fetchSkill(247);
        assert(hq);
        assert.equal(member.actor.skillset.fetchSkill(247), undefined);
        assert.equal(Siege.castFailure(leader.actor, leader.actor, hq), null);
        const gemStack = leader.actor.backpack.fetchItemFromSelfId(2131);
        const writes = invoke('GameServer/Persistence/CharacterWriteQueue');
        leader.actor.backpack.deleteItem(leader, gemStack.fetchId(), 10);
        assert.equal(gemStack.fetchAmount(), 360);
        const pending = [];
        leader.actor.attack.queueTimer = callback => pending.push(callback);
        await verifyPvpBoundary(leader, rival, pending);
        leader.actor.skillRequest({ selfId: 247 });
        const interruptedHq = pending.shift()();
        leader.actor.attack.abortCast(leader, leader.actor);
        await interruptedHq;
        assert.equal(await gems(), 360, 'an interruption before transaction admission has no cost');
        assert.equal(object('flag', 1), undefined);
        leader.actor.skillReuseUntil.clear();
        leader.actor.skillReuseDetails.clear();
        await Database.execute([`CREATE TRIGGER fail_hq BEFORE UPDATE ON castle_sieges
            WHEN json_extract(NEW.state, '$.battle.flags."1".hp') > 0
            BEGIN SELECT RAISE(ABORT, 'fixture: headquarters save failed'); END`]);
        leader.actor.skillRequest({ selfId: 247 });
        assert.equal(leader.actor.attack.activeCast?.skill, hq, 'native request starts the headquarters cast');
        await pending.shift()();
        assert.equal(await gems(), 360, 'failed siege write rolls back the HQ debit while preserving earlier bag changes');
        assert.equal(gemStack.fetchAmount(), 360);
        assert.equal(leader.actor.state.fetchCasts(), false);
        assert.equal(object('flag', 1), undefined);
        assert.equal(store.loadCastleSiege(1).battle.flags[1], undefined);
        await Database.execute(['DROP TRIGGER fail_hq']);
        leader.actor.skillReuseUntil.clear();
        leader.actor.skillReuseDetails.clear();
        leader.actor.skillRequest({ selfId: 247 });
        assert.equal(leader.actor.attack.activeCast?.skill, hq);
        await pending.shift()();
        assert.equal(gemStack.fetchAmount(), 60);
        assert.equal(await gems(), 60);
        assert(store.loadCastleSiege(1).battle.flags[1]);
        assert(Siege.restartOptions(leader.actor).headquarters);
        assert(Siege.castFailure(leader.actor, leader.actor, hq));

        const door = object('door', 19210001);
        const before = position(door), after = position(door);
        before.locY += 70;
        after.locY -= 70;
        const outerSeam = [-18351, 113130, -2768, -18350, 113000, -2768];
        const innerSeam = [-18114, 110585, -2512, -18112, 110455, -2512];
        assert.equal(Geo.canWalkStraight(...outerSeam), false, 'closed outer leaves cover their seam');
        assert.equal(Geo.canWalkStraight(...innerSeam), false, 'closed inner leaves cover their seam');
        assert.equal(Geo.canWalkStraight(-18351, 113065, -2768, -18350, 113000, -2768), false,
            'standing on the center plane cannot bypass a closed leaf');
        assert.equal(Geo.canWalkStraight(before.locX, before.locY, before.locZ, after.locX, after.locY, after.locZ), false);
        const validation = Buffer.alloc(21);
        const clientDestination = outerSeam.slice(3);
        clientDestination.forEach((value, index) => validation.writeInt32LE(value, 1 + index * 4));
        member.actor.setIsOnline(true);
        member.actor.setLocXYZH({ locX: outerSeam[0], locY: outerSeam[1], locZ: outerSeam[2] });
        assert.equal(validatePosition(member, validation), false, 'a client location report cannot cross a closed gate');
        leader.actor.setLocXYZH(before);
        assert.equal(Siege.canHarm(leader.actor, door), true);
        assert.equal(Siege.canHarm(leader.actor, object('door', 19210003)), false, 'only siege engines can breach a wall');
        assert.equal(Siege.canHarm(outsider.actor, door), false);
        leader.actor.attack.hit(leader, leader.actor, door, door.fetchHp());
        assert.equal(door.fetchHp(), 0);
        assert.equal(Geo.canWalkStraight(before.locX, before.locY, before.locZ, after.locX, after.locY, after.locZ), true);
        member.actor.setLocXYZH(before);
        [after.locX, after.locY, after.locZ].forEach((value, index) => validation.writeInt32LE(value, 1 + index * 4));
        assert.equal(validatePosition(member, validation), true, 'C4 accepts a movement report through an open breach');
        assert.equal(store.loadCastleSiege(1).battle.interiorEntrants[member.actor.fetchId()], 1);

        const wall = object('door', 19210003);
        const outsideWall = { ...position(wall), locX: wall.fetchLocX() - 110 };
        leader.actor.setLocXYZH(outsideWall);
        leader.actor.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
        leader.actor.skillRequest({ selfId: 13 });
        assert.equal(leader.actor.attack.activeCast?.skill.fetchSelfId(), 13);
        pending.shift()();
        assert.equal(leader.actor.backpack.fetchItemFromSelfId(1459), undefined);
        await writes.flushCharacter(leaderId);
        const golem = leader.actor.summon;
        assert(golem);
        golem.setLocXYZH(outsideWall);
        const hammer = invoke('GameServer/Npc/NpcSkills').forNpc(golem).find(skill => skill.fetchSelfId() === 4079);
        assert(hammer, 'the siege golem exposes its hammer');
        assert(Geo.hasLineOfSight(outsideWall.locX, outsideWall.locY, outsideWall.locZ,
            wall.fetchLocX(), wall.fetchLocY(), wall.fetchLocZ()), 'the hammer can target the closed wall from its side');
        assert.equal(Siege.canHarm(golem, wall, hammer), true, 'the golem has permission to damage the siege wall');
        golem.attack.queueTimer = callback => pending.push(callback);
        leader.actor.setDestId(wall.fetchId());
        invoke(path.actor).basicAction(leader, leader.actor, { actionId: 1000 });
        await new Promise(setImmediate);
        assert.equal(golem.attack.activeCast?.skill.fetchSelfId(), 4079);
        pending.shift()();
        assert(wall.fetchHp() < wall.fetchMaxHp(), 'native Siege Hammer damages the wall');

        const tower = object('tower', 1);
        const slot = GLUDIO.guards.find(row => row[6] === 60);
        const returning = object('guard', slot[0]);
        leader.actor.attack.hit(leader, leader.actor, tower, tower.fetchHp());
        leader.actor.attack.hit(leader, leader.actor, returning, returning.fetchHp());
        assert.equal(object('guard', slot[0]), undefined);
        now += 61000;
        Siege.tick();
        assert.equal(object('guard', slot[0]), undefined, 'a destroyed life tower stops its guard respawns');

        Siege.stop(World);
        Siege.start(World, store, config, () => now);
        assert.equal(object('tower', 1), undefined);
        assert.equal(object('door', 19210001).fetchHp(), 0);
        assert.equal(object('guard', slot[0]), undefined);
        assert(Siege.restartOptions(leader.actor).headquarters);
        assert.deepEqual(position(await selectInside(member, inside)), inside, 'an attacker who entered can reconnect after a restart');
        rival.actor.setIsOnline(true);
        rival.actor.setLocXYZH(before);
        assert.equal(validatePosition(rival, validation), true);
        assert.equal(Siege.entryDestination(rival.actor), null);

        let artifact = object('artifact');
        leader.actor.setLocXYZH(position(artifact));
        const seal = leader.actor.skillset.fetchSkill(246);
        assert.match(Siege.castFailure(leader.actor, artifact, seal), /inner gate/);
        const inner = object('door', 19210005);
        leader.actor.setLocXYZH(position(inner));
        leader.actor.attack.hit(leader, leader.actor, inner, inner.fetchHp());
        const { locX: innerX, locY: innerY, locZ: innerZ } = position(inner);
        assert.equal(Geo.canWalkStraight(innerX, innerY + 70, innerZ, innerX, innerY - 70, innerZ), true,
            'the route through a destroyed inner leaf remains open');
        artifact = object('artifact');
        leader.actor.setLocXYZH(position(artifact));
        leader.actor.setDestId(artifact.fetchId());
        leader.actor.automation.scheduleAction = (_session, _actor, _target, _range, callback) => callback();
        leader.actor.skillRequest({ selfId: 246 });
        await new Promise(setImmediate);
        assert.equal(leader.actor.attack.activeCast?.skill, seal, 'native skill request can target the castle artifact');
        pending.shift()();
        assert.equal(Siege.castleFor(1), 1);
        assert.equal(Siege.participant(leader.actor), 'defender');
        assert.equal(Siege.participant(rival.actor), 'attacker');
        assert.equal(Siege.enemies(leader.actor, rival.actor), true);
        assert.equal(object('flag', 1), undefined);
        assert.equal(object('door', 19210001).fetchHp(), GLUDIO.doors[0].hp / 2);
        assert.equal(Siege.entryDestination(member.actor), null, 'the new owner can reconnect inside');
        assert.equal(Siege.entryDestination(rival.actor)?.locX, exitRestart().locX, 'takeover revokes the former assault entry');
        rival.actor.setLocXYZH(GLUDIO.herald.position);

        now = START + 120 * 60000;
        Siege.tick();
        assert.equal(Siege.active(), false);
        assert.equal(object('artifact'), undefined);
        assert(Siege.castleDestination(leader.actor));
        assert(Siege.changeGates(leader.actor, 'outer', true));
        assert.equal(object('door', 19210001).siegeOpen, true);
        assert.equal(store.loadCastleSiege(1).owner, 1);
        assert.deepEqual(Siege.status().registrations, {});

        Siege.stop(World);
        store.saveCastleSiege(1, { startsAt: now - 1000, endsAt: now + 60000, owner: 0,
            registrations: { 1: 'attacker' }, battle: null });
        Siege.start(World, store, config, () => now);
        leader.actor.setLocXYZH(position(object('door', 19210001)));
        for (const id of [19210001, 19210005]) {
            const gate = object('door', id);
            leader.actor.attack.hit(leader, leader.actor, gate, gate.fetchHp());
        }
        const lastArtifact = object('artifact');
        leader.actor.setLocXYZH(position(lastArtifact));
        const effects = invoke('GameServer/Skills/C4SkillEffects');
        assert.equal(effects.execute(leader, leader.actor, lastArtifact, seal).applied, true);
        assert.equal(Siege.castleFor(1), 1);
        assert.equal(Siege.active(), false, 'an uncontested NPC castle finishes on a successful seal');
        Siege.stop(World);
        await verifyOtherCastles(store, clans, config);
        verifyOverlappingSieges(store, clans, config);
        console.log('Gludio siege lifecycle, native casts, geometry and persistence checks passed');
        console.log('All other C4 castles: independent registration, geometry, guards, capture and restart checks passed');
    } finally {
        Siege.stop(World);
        for (const session of [leader, member, rival, outsider, bot, straggler]) session.actor?.destructor();
        ClanService.findById = originalFind;
        await invoke('GameServer/Persistence/CharacterWriteQueue').flushAll();
        await Database.close();
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
