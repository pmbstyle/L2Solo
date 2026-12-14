'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const { mock } = require('node:test');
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
const { CASTLES, GLUDIO, distance, position, exitRestart, contains, territoryCastleId } = require('../src/GameServer/Siege/Rules');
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

async function withBugbearAt(actor, check) {
    const spawns = invoke('GameServer/World/Generics/SpawnNpcs');
    const mob = spawns.spawnChildNpc(World, Data.npcRow(249), position(actor));
    try { await check(mob); }
    finally { spawns.despawnQuestNpc(World, mob); }
}

async function verifyPlayerOrders(store, clans) {
    const commands = require('../src/GameServer/Siege/PlayerSiege');
    const panel = invoke('GameServer/World/Generics/NpcBypasses/SiegeTactics');
    const party = invoke('GameServer/Bot/AI/PartyCompanionService');
    const manager = invoke('GameServer/Bot/BotManager');
    const { registerSessions } = require('./helpers/worldSessions');
    const start = now + 120000;
    const atBridge = { locX: -18408, locY: 114024, locZ: -2768 };
    const leader = player(2000210, 41, atBridge);
    const main = player(2000211, 41, atBridge, 'bot_siege_main');
    const p2 = player(2000212, 41, atBridge, 'bot_siege_p2');
    const p3 = player(2000213, 41, atBridge, 'bot_siege_p3');
    const guest = player(2000214, 42, atBridge, 'bot_siege_guest');
    const other = player(2000215, 41, atBridge);
    const wing = player(2000216, 41, atBridge, 'bot_siege_wing');
    p2.actor.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
    const oldUsers = World.user;
    const savedNow = now;
    const oldBots = manager.sessions;
    const sessions = [leader, main, p2, p3, guest, other, wing];
    const packets = [];
    leader.dataSendToMe = packet => packets.push(packet);
    clans.set(41, { id: 41, level: 4, leaderId: leader.actor.fetchId(), members: [] });
    const setupGroup = (number, session) => {
        const group = { number, active: true, leaderAssigned: true, commander: leader, commanderActor: leader.actor,
            owner: session, members: new Set([session]) };
        session.clanCommandParty = group;
        session.partyCompanion = true;
        session.followPlayerSession = session;
        return group;
    };
    leader.commandParties = new Map([[2, setupGroup(2, p2)], [3, setupGroup(3, p3)]]);
    for (const member of [main, guest]) {
        member.partyCompanion = true;
        member.followPlayerSession = leader;
    }
    manager.sessions = [main, p2, p3, guest, wing];
    for (const session of sessions) session.actor.setIsOnline(true);
    registerSessions(sessions);
    store.saveCastleSiege(1, { startsAt: start, endsAt: start + 120000, owner: 0, registrations: { 41: 'attacker' }, battle: null });
    const read = () => store.loadCastleSiege(1).playerPlans?.[41];
    const update = link => invoke('GameServer/World/Generics/NpcTalkResponse')(leader, {
        link: `siege-tactics ${leader.nativeSiegeRevision} ${link}`
    });
    const html = () => packets.findLast(packet => packet[0] === 0x0f).subarray(5).toString('utf16le');
    try {
        Siege.start(World, store, config, () => now);
        invoke('GameServer/Network/Request/Speak').consume(leader, { kind: 0, text: '.siege gludio' });
        assert.match(html(), /Gludio Siege Tactics/);
        assert.match(html(), /bot_siege_guest/);
        const waiting = commands.snapshot(Siege.battlefield(1), leader);
        assert.equal(waiting.defending, false);
        assert.deepEqual(waiting.targets.map(target => target.key), [
            ...GLUDIO.doors.filter(door => door.group !== 'service').map(door => `door-${door.id}`),
            'tower-101', 'tower-102', 'tower-1', 'tower-2', 'tower-3', 'artifact-7250'
        ]);
        assert.deepEqual(GLUDIO.lifeTowers.map(tower => tower.id), [1, 2, 3],
            'Gludio lifeTowers must include only the 3 Life Control Towers and exclude Flame Control Towers');
        assert.deepEqual(
            GLUDIO.towers.filter(tower => tower.npcId === 12342).map(tower => tower.id),
            [101, 102],
            'Gludio must include both C4 Flame Control Towers (12342)'
        );
        for (const castle of CASTLES) {
            assert.equal(castle.towers.length, 5, `${castle.name} must define all 5 C4 control towers`);
            assert.equal(castle.lifeTowers.length, 3, `${castle.name} must define 3 Life Control Towers`);
            assert.equal(castle.towers.filter(tower => tower.npcId === 12342).length, 2,
                `${castle.name} must define 2 Flame Control Towers`);
        }
        const gateMarkers = new Set(waiting.targets.filter(target => target.key.startsWith('door-') && !target.wall)
            .map(target => target.passageId || target.key));
        assert.equal(gateMarkers.size, 2, 'only the outer and inner gates have assault gate markers');
        assert(!waiting.targets.some(target => target.passageOpen || /^(yard|guards)-/.test(target.key)),
            'peacetime gate positions must not add clearance targets or dim the assault map');
        update('now attack tower-1 p2');
        assert.match(html(), /once the siege starts/);
        assert.equal(read(), undefined, 'orders cannot be issued early');
        assert.equal(p2.botSiegeParty, undefined);

        const outsideField = { locX: -23242, locY: 114974, locZ: -2778 };
        main.actor.setLocXYZH(outsideField);
        let cancelled = false;
        p2.pendingPathRequest = { cancel() { cancelled = true; } };
        p2.plan = 'shopping';
        p2.shoppingTarget = { name: 'Town merchant' };
        p2.townEscape = { token: Symbol('depart') };
        Siege.tick();
        assert(cancelled, 'joining assembly cancels a pending personal route');
        assert.equal(p2.plan, 'following');
        assert(!p2.shoppingTarget && !p2.townEscape, 'the personal errand cannot resume from a town callback');
        assert(!main.botSiegeParty, 'a companion still in transit keeps its ordinary follow behaviour');
        assert(!guest.botSiegeParty, 'assembly only admits the registered clan');
        assert.equal(Siege.participant(p2.actor), false, 'assembly does not start the battle');
        const waitMove = mock.method(p2.actor, 'moveTo', () => {});
        try {
            assert(require('../src/GameServer/Siege/BotAssault').tick(p2, p2.actor, {}, now));
            assert.equal(p2.lastDecision.action, 'siege_field_duty', 'shopping cannot take over a gathered companion');
            const move = waitMove.mock.calls[0]?.arguments[0];
            assert(move && contains(move.to, GLUDIO.battlefield) && !move.routeGuard([outsideField, move.to]));
        } finally { waitMove.mock.restore(); }
        main.actor.setLocXYZH(atBridge);
        leader.actor.setLocXYZH(outsideField);
        Siege.tick();
        assert(!p2.botSiegeParty, 'leaving assembly releases the party before battle');
        leader.actor.setLocXYZH(atBridge);
        Siege.tick();
        assert(p2.botSiegeParty);

        p2.actor.setLocXYZH(outsideField);
        const rallyMove = mock.method(p2.actor, 'moveTo', () => {});
        try {
            Siege.tick();
            assert(p2.botSiegeParty && p2.siegeEnteredField, 'a fighter crossing back out remains on the assembly roster');
            const ai = require('../src/GameServer/Siege/BotAssault');
            assert(ai.tick(p2, p2.actor, {}, now));
            const route = rallyMove.mock.calls[0]?.arguments[0];
            assert(route && distance(route.to, atBridge) === 0 && route.exactRouteLeg, 'the fighter walks back to its assembly point');
            now = start;
            Siege.tick();
            assert(ai.tick(p2, p2.actor, {}, now));
            assert.equal(p2.lastDecision.action, 'siege_returning_to_assembly', 'battle start preserves the return without an order');
            const path = Geo.findPath(outsideField.locX, outsideField.locY, outsideField.locZ,
                route.to.locX, route.to.locY, route.to.locZ, route.pathMaxNodes);
            assert(path?.length && contains(path.at(-1), GLUDIO.battlefield), 'the assigned return route reaches the battlefield');
            p2.actor.setLocXYZH(path.at(-1));
            assert(ai.tick(p2, p2.actor, {}, now));
            assert(!p2.siegeAssemblyPoint, 're-entry hands the fighter back to battle orders');
        } finally { rallyMove.mock.restore(); }
        const siege = Siege.battlefield(1);
        assert.equal(Siege.participant(p2.actor), 'attacker');
        assert.equal(Siege.participant(guest.actor), false);
        assert(p2.botSiegeParty, 'registered player parties enter field duty automatically');
        assert(!Siege.canHarm(p2.actor, object('door', 19210001)), 'field duty does not authorize castle damage');
        panel.open(other, 'gludio');
        panel(other, ['siege-tactics', String(other.nativeSiegeRevision), 'now', 'attack', 'tower-1', 'p2']);
        assert.equal(read(), undefined, 'ordinary clan members cannot issue an order');

        panel.open(leader, 'gludio', true);
        assert.doesNotMatch(html(), /^target\tcamp\t/m, 'the rally point is not a headquarters marker');
        assert.doesNotMatch(html(), /^target\tdoor-1921000[789]\t/m);
        update('now attack door-19210007 p2');
        assert.equal(read()?.active?.length || 0, 0, 'an old client cannot assign a service door as an assault target');
        const ownFlag = { position: { locX: -14870, locY: 114756, locZ: -2964 }, hp: 1000 };
        siege.revise(next => { next.battle.flags[41] = ownFlag; });
        siege.spawnFlag(41, ownFlag);
        update('refresh');
        assert.match(html(), /^target\tcamp\tOwn headquarters\t-14870\t114756\t-2964\t/m);

        const stale = leader.nativeSiegeRevision;
        update('now attack tower-1 p2');
        const tower = read().active[0].id;
        update(`reinforce ${tower} p3`);
        assert.deepEqual(read().active[0].groups, ['p2', 'p3']);
        assert.equal(read().active.length, 1);
        const p3Run = siege.playerSieges.get(41).sessions.get(p3).run;
        panel(leader, ['siege-tactics', String(stale), 'release', 'p3']);
        assert.deepEqual(read().active[0].groups, ['p2', 'p3'], 'stale client clicks cannot change orders');
        update('now hold camp p2');
        assert.deepEqual(read().active.map(order => [order.target, order.groups]), [['tower-1', ['p3']], ['camp', ['p2']]]);
        assert.equal(siege.playerSieges.get(41).sessions.get(p3).run, p3Run, 'the reinforcing party keeps its original assignment');
        assert(Siege.canHarm(p3.actor, object('tower', 1)));
        assert(!Siege.canHarm(p2.actor, object('tower', 1)));
        const assault = require('../src/GameServer/Siege/BotAssault');
        assert.equal(assault.tick(p3, p3.actor, {}, now), true);
        assert.equal(p3.lastDecision.action, 'siege_waiting_for_breach', 'the live AI waits for a way into the castle');
        const rightLeaf = object('door', 19210002);
        siege.hitStructure(rightLeaf, rightLeaf.fetchHp());
        assert.equal(require('../src/GameServer/Siege/PlayerSiege').entrance(siege)?.door, 19210002,
            'breaching only the second leaf opens a route to the ordered tower');
        const leftObjective = commands.resolve(siege, 'door-19210001', 41);
        assert.equal(leftObjective.label, 'Outer gate · Side 1');
        assert.equal(leftObjective.done, false, 'the intact leaf remains a valid target');
        assert.equal(leftObjective.passageOpen, true, 'both leaves report the open passage');
        const rightObjective = commands.resolve(siege, 'door-19210002', 41);
        assert.equal(rightObjective.passageOpen, true);
        const breachedGuards = commands.resolve(siege, 'guards-19210002', 41);
        assert(breachedGuards?.holdOnly && !breachedGuards.done, 'the destroyed leaf has a separate selectable guard objective');
        assert(leftObjective.passageId > 0 && leftObjective.passageId === rightObjective.passageId);
        const innerObjective = commands.resolve(siege, 'door-19210005', 41);
        assert.equal(innerObjective.passageOpen, false);
        assert.notEqual(innerObjective.passageId, leftObjective.passageId);
        const goddard = Siege.battlefield(7);
        assert.equal(commands.resolve(goddard, 'door-24160011', 41).passageId, 0, 'distinct Goddard entrances remain separate');

        const towerTarget = object('tower', 1);
        const towerPost = commands.resolve(siege, 'tower-1', 41).towerPost;
        const belowTower = { locX: -18665, locY: 112671, locZ: -2757 };
        const geodata = coords => [coords.locX, coords.locY, coords.locZ];
        assert(Geo.findPath(...geodata(belowTower), ...geodata(towerPost), 18000)?.length);
        const towerMove = p3.actor.moveTo;
        const npcsInRadius = World.fetchNpcsInRadius;
        const lineOfSight = Geo.hasLineOfSight;
        const attackTower = invoke(path.actor).attackExec;
        let destination;
        let attackedTower;
        try {
            World.fetchNpcsInRadius = () => [];
            p3.actor.moveTo = ({ to }) => { destination = to; };
            invoke(path.actor).attackExec = (session, actor, { id }) => { attackedTower = id; };
            p3.actor.setLocXYZH(belowTower);
            assault.tick(p3, p3.actor, {}, now);
            assert.deepEqual(destination, towerPost, 'a manual tower order approaches the fighting platform');
            assert.equal(attackedTower, undefined);
            const blockedGuard = {
                siegeType: 'guard', siegeCastleId: 1, isDead: () => false, fetchId: () => 8000100,
                state: { fetchCombats: () => false },
                fetchLocX: () => towerPost.locX + 8, fetchLocY: () => towerPost.locY, fetchLocZ: () => towerPost.locZ,
                fetchLocH: () => 0, fetchCombatTarget: () => null,
            };
            p2.siegeGuardClaim = { id: blockedGuard.fetchId(), until: now + 4000 };
            World.fetchNpcsInRadius = () => [blockedGuard];
            Geo.hasLineOfSight = (...coords) => coords[3] !== blockedGuard.fetchLocX() && lineOfSight(...coords);
            delete p3.siegeDestination;
            destination = undefined;
            assault.tick(p3, p3.actor, {}, now);
            assert.deepEqual(destination, towerPost, 'allies approach the fighting platform while another member clears a blocked guard');
            assert.equal(attackedTower, undefined, 'moving up to help with clearance does not attack the tower early');
            World.fetchNpcsInRadius = () => [];
            destination = undefined;
            p3.actor.setLocXYZH(towerPost);
            assault.tick(p3, p3.actor, {}, now);
            assert.equal(attackedTower, towerTarget.fetchId());
            p3.actor.setLocXYZH({ ...towerPost, locX: towerPost.locX - 84 });
            assault.tick(p3, p3.actor, {}, now);
            assert.equal(destination, undefined, 'movement from the platform towards the tower is preserved');
            Geo.hasLineOfSight = lineOfSight;
            const rearTower = commands.resolve(siege, 'tower-2', 41);
            assert.equal(rearTower.label, 'Tower 2');
            const hallTower = commands.resolve(siege, 'tower-3', 41);
            assert.equal(hallTower.label, 'Tower 3 · Near seal artifact');
            assert.deepEqual(rearTower.towerPost, GLUDIO.towers.find(tower => tower.id === 2).position);
            update('now attack tower-2 p3');
            const fromHall = { locX: -18126, locY: 108065, locZ: -2448 };
            const climb = Geo.findPath(...geodata(fromHall), ...geodata(hallTower.towerPost), 18000,
                { preserveTurns: true, arrivalRadius: 32 });
            const movement = require('../src/GameServer/Siege/BotSiegeMovement');
            assert(climb?.length && climb.every((to, i) => movement.allowsStep(i ? climb[i - 1] : fromHall, to)),
                'the upper tower platform can be reached from the seal hall');
            p3.actor.setLocXYZH(fromHall);
            const requests = [];
            p3.actor.moveTo = request => requests.push(request);
            assault.tick(p3, p3.actor, {}, now);
            assert.equal(requests.length, 1);
            assert.deepEqual(requests[0].to, rearTower.towerPost);
            p3.lastPathfinding = { requestedTo: requests[0].to, routeUsable: false, maxNodes: requests[0].pathMaxNodes, at: Date.now() };
            p3.siegeMoveAgainAt = 0;
            assault.tick(p3, p3.actor, {}, now);
            assert(requests[1].exactRouteLeg && requests[1].pathMaxNodes > requests[0].pathMaxNodes);
            p3.lastPathfinding.maxNodes = requests[1].pathMaxNodes;
            p3.siegeMoveAgainAt = 0;
            assault.tick(p3, p3.actor, {}, now);
            assert.equal(requests.length, 2, 'an expensive failed search is not restarted every AI tick');
            delete p3.lastPathfinding;
            update('now attack tower-1 p3');
        } finally {
            World.fetchNpcsInRadius = npcsInRadius;
            Geo.hasLineOfSight = lineOfSight;
            delete p2.siegeGuardClaim;
            p3.actor.moveTo = towerMove;
            invoke(path.actor).attackExec = attackTower;
        }

        siege.hitStructure(towerTarget, 5000);
        Siege.tick();
        assert.deepEqual(read().active.map(order => [order.target, order.groups]), [['camp', ['p2']]]);
        assert.equal(siege.playerSieges.get(41).sessions.get(p3).run, undefined, 'a completed order returns only its parties to field duty');
        assert.equal(p3.clanCommandParty, leader.commandParties.get(3));
        panel(leader, ['siege-tactics', 'open', '1', 'gludio']);
        assert.match(html(), /^L2SOLO_SIEGE_TACTICS_V1\nstate\t/);
        assert.match(html(), /member\tp3\t2000213\tbot_siege_p3/);
        assert.match(html(), /active\t\d+\thold\tcamp\tp2/);
        const leftLeaf = html().split('\n').find(line => line.startsWith('target\tdoor-19210001\t')).split('\t');
        assert(Number(leftLeaf[6]) & 32, 'native target advertises that a sibling leaf opened the passage');
        assert.equal(Number(leftLeaf[6]) >> 6, leftObjective.passageId, 'native targets share the same gate identifier');
        assert.doesNotMatch(html(), /^draft\t/m);
        const guard = [...siege.guards.values()].find(npc => distance(position(npc), atBridge) < 900);
        assert(guard, 'the approach has a living guard');
        let guardCombat;
        try {
            World.fetchNpcsInRadius = () => [guard];
            p3.actor.setLocXYZH(position(guard));
            assault.tick(p3, p3.actor, { executeCombat(_session, _actor, target) { guardCombat = target; } }, now);
            assert.equal(guardCombat, guard, 'field duty engages nearby guards without an order or previous aggro');
            assert.equal(p3.lastDecision.action, 'siege_field_combat');
            World.fetchNpcsInRadius = () => [];
            assert.equal(assault.tick(p3, p3.actor, {}, now), true, 'after clearing enemies field duty still owns the action');
            assert.equal(p3.lastDecision.action, 'siege_field_duty');
        } finally {
            World.fetchNpcsInRadius = npcsInRadius;
        }

        const support = invoke('GameServer/Bot/AI/BotSupportPlanner');
        const skillExec = invoke(path.actor).skillExec;
        const supportMove = main.actor.moveTo;
        {
            const savedClass = main.actor.fetchClassId();
            try {
                main.actor.setClassId(17);
                main.actor.setLocXYZH(position(guard));
                leader.actor.setLocXYZH(position(guard));
                update('now hold camp main');
                guard.state.setCombats(true);
                assert(guard.switchCombatTarget(leader.actor));
                World.fetchNpcsInRadius = () => [guard];
                let response;
                assault.tick(main, main.actor, { executeCombat(_session, _actor, enemy) { response = enemy; } }, now);
                assert.equal(response, guard, 'a hold order still lets a party member intercept the guard attacking an ally');
            } finally {
                guard.abortCombatState(main);
                update('release main');
                World.fetchNpcsInRadius = npcsInRadius;
                main.actor.setClassId(savedClass);
            }
        }
        {
            const healer = main.actor;
            const move = healer.moveTo;
            const from = { ...atBridge, locY: atBridge.locY + 660 };
            let next;
            const impacts = [];
            const timer = mock.method(healer.attack, 'queueTimer', callback => impacts.push(callback));
            try {
                healer.setClassId(16);
                healer.skillset.populateSnapshot([{ selfId: 1011, level: 1 }]);
                healer.setMp(healer.fetchMaxMp());
                healer.setLocXYZH(from);
                healer.moveTo = request => { next = request.to; };
                leader.actor.setLocXYZH(atBridge);
                leader.actor.setHp(leader.actor.fetchMaxHp() * 0.25);
                assault.tick(main, healer, {}, now);
                assert(next && distance(next, atBridge) < 600, 'a healer closes the gap to a wounded commander');
                const failedGoal = next;
                main.lastPathfinding = { at: Date.now(), routeUsable: false, requestedTo: failedGoal };
                const healableHP = healer.fetchMaxHp() * 0.50;
                healer.setHp(healableHP);
                healer.moveTo = ({ to }) => assert(distance(to, failedGoal) > 24, 'the healer retried the same failed approach');
                assault.tick(main, healer, {}, now);
                assert.equal(healer.attack.activeCast?.target, healer, 'a reachable wounded ally is healed after a route failure');
                for (const impact of impacts.splice(0)) await impact();
                assert(healer.fetchHp() > healableHP);
                healer.setHp(healer.fetchMaxHp());
                healer.skillReuseUntil.delete(1011);
                delete main.lastPathfinding;
                assault.tick(main, healer, {}, now);
                assert(!healer.attack.activeCast, 'the failed destination stays on cooldown after the path report changes');
                healer.setLocXYZH(next);
                assault.tick(main, healer, {}, now);
                assert.equal(healer.attack.activeCast?.target, leader.actor);
                assert.equal(healer.attack.activeCast?.skill.fetchSelfId(), 1011);
                const hp = leader.actor.fetchHp();
                for (const impact of impacts) await impact();
                assert(leader.actor.fetchHp() > hp, 'the native heal restores the commander’s HP');
                const oldState = siege.state;
                siege.state = { ...oldState, owner: 41, botGarrison: { clanId: 41, until: now + 60000 } };
                try {
                    healer.skillReuseUntil.delete(1011);
                    leader.actor.setHp(hp);
                    assault.tick(main, healer, {}, now);
                    assert.equal(healer.attack.activeCast?.target, leader.actor, 'the defending garrison heals its ally after capture');
                } finally { siege.state = oldState; }
            } finally {
                timer.mock.restore();
                healer.attack.abortCast(main, healer);
                healer.moveTo = move;
                healer.skillset.populateSnapshot([]);
                healer.setClassId(57);
                leader.actor.setHp(leader.actor.fetchMaxHp());
            }
        }
        try {
            World.fetchNpcsInRadius = () => [guard];
            leader.actor.setLocXYZH(position(guard));
            main.actor.setLocXYZH(position(guard));
            main.actor.setClassId(17);
            main.actor.skillset.populateSnapshot([{ selfId: 1040, level: 1 }]);
            main.actor.setMp(2000);
            main.actor.setLocXYZH({ ...atBridge, locY: atBridge.locY + 660 });
            leader.actor.setLocXYZH(atBridge);
            let buffPost;
            main.actor.moveTo = ({ to }) => { buffPost = to; main.actor.state.setTowards('move'); };
            World.fetchNpcsInRadius = () => [];
            assault.tick(main, main.actor, {}, now);
            assert(main.siegeBuffApproach && buffPost, 'the buffer approaches a commander missing Shield');
            assault.tick(main, main.actor, {}, now + 500);
            assert(main.siegeBuffApproach, 'the approach survives the next AI tick while moving');
            main.actor.setLocXYZH(buffPost);
            World.fetchNpcsInRadius = () => [guard];
            main.actor.state.setHits(true);
            let buff;
            invoke(path.actor).skillExec = (provider, _actor, cast) => { buff = [provider, cast]; };
            assert.equal(assault.tick(main, main.actor, {}, now), true);
            assert.deepEqual(buff, [main, { id: leader.actor.fetchId(), selfId: 1040, ctrl: false }],
                'a regular Shield buff can interrupt the buffer’s attack while guards are present');
            assert.equal(main.lastDecision.action, 'raid_rebuff');
            assert(!main.actor.state.fetchHits());
        } finally {
            World.fetchNpcsInRadius = npcsInRadius;
            main.actor.moveTo = supportMove;
            invoke(path.actor).skillExec = skillExec;
            support.cancelSupportCast(main, main.actor);
            main.actor.skillset.populateSnapshot([]);
            main.actor.setClassId(57);
            leader.actor.setLocXYZH(atBridge);
        }

        const profile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(1);
        const innerLeaf = object('door', 19210006);
        try {
            World.fetchNpcsInRadius = () => [];
            p3.actor.moveTo = ({ to }) => { destination = to; };
            update('now hold artifact-7250 p3');
            p3.actor.setLocXYZH(profile.inner.outside);
            destination = undefined;
            assault.tick(p3, p3.actor, {}, now);
            assert.equal(p3.lastDecision.action, 'siege_waiting_for_breach');
            assert.equal(destination, undefined, 'the party waits at the inner approach while both sides are closed');
            siege.hitStructure(innerLeaf, innerLeaf.fetchHp());
            const innerHold = commands.resolve(siege, 'door-19210005', 41);
            assert(innerHold.holdPoint.locY < innerHold.point.locY, 'hold uses the interior side of the breached passage');
            const sealTarget = commands.resolve(siege, 'artifact-7250', 41);
            assert.deepEqual(sealTarget.point, profile.hall, 'hold at the seal uses the grounded hall assembly point');
            assert.deepEqual(sealTarget.mapPoint, GLUDIO.artifact.position, 'the seal marker stays at the artifact');
            assert.equal(sealTarget.openPassage.door, 19210006, 'hall orders route through the open sibling');
            assault.tick(p3, p3.actor, {}, now);
            assert.deepEqual(destination, sealTarget.openPassage.inside, 'the same order proceeds through the first opening');
            const hallEntrance = { locX: -18038, locY: 108478, locZ: -2576 };
            assert(Geo.findPath(...geodata(hallEntrance), ...geodata(sealTarget.point), 18000)?.length,
                'a bot on the previous blocked approach can reach the hall position');
            p3.actor.setLocXYZH(hallEntrance);
            destination = undefined;
            assault.tick(p3, p3.actor, {}, now);
            assert.deepEqual(destination, profile.hall, 'hold runs through the live AI to the ground position');
            update('release p3');
        } finally {
            p3.actor.moveTo = towerMove;
            World.fetchNpcsInRadius = npcsInRadius;
        }

        const liveRevision = leader.nativeSiegeRevision;
        update('refresh');
        assert.equal(leader.nativeSiegeRevision, liveRevision, 'telemetry refresh does not invalidate a simultaneous order');
        update('now golem door-19210001 p2 2000212');
        assert.match(html(), /needs 300 .*\(has 0\)/, 'the commander sees the missing cast materials immediately');
        const stock = new Map([[1459, 300], [2131, 69]]);
        const supplies = mock.method(p2.actor.backpack, 'fetchItemFromSelfId', id => ({ fetchAmount: () => stock.get(id) || 0 }));
        try {
            update('refresh');
            assert.match(html(), /needs 70 .*\(has 69\) for upkeep/, 'the panel warns before a golem with insufficient upkeep is summoned');
            stock.set(2131, 70);
            update('refresh');
            assert.doesNotMatch(html(), /for upkeep/);
        } finally { supplies.mock.restore(); }
        p2.actor.attack.activeCast = { target: p2.actor, skill: p2.actor.skillset.skills.find(skill => skill.fetchSelfId() === 13),
            landsAt: Date.now() + 95000 };
        const summoning = p2.actor.attack.activeCast;
        update('now golem door-19210001 p2 2000212');
        assert.equal(p2.actor.attack.activeCast, summoning, 'repeating the same golem order preserves the cast');
        assert.match(html(), /needs 70 .*for upkeep/, 'the upkeep warning survives the start of the cast');
        update('refresh');
        assert.match(html(), /member\tp2\t2000212[^\n]*\tsiege_summon:9\d{4}(?:\n|$)/);
        update('now hold camp p2');
        assert(!p2.actor.attack.activeCast, 'reassigning the engineer aborts the cast');
        assert.doesNotMatch(html(), /siege_summon:/);

        const gate = object('door', 19210001);
        const route = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(1).approaches[0];
        const actor = p3.actor;
        const generics = invoke(path.actor);
        const nativeAttack = generics.attackExec;
        const remoteHit = actor.attack.remoteHit;
        const equipped = actor.backpack.fetchEquippedWeapon;
        const nearby = World.fetchNpcsInRadius;
        const guards = siege.guards;
        const move = actor.moveTo;
        let attacked = null;
        let castOn = null;
        try {
            siege.guards = guards;
            World.fetchNpcsInRadius = () => [];
            update('now attack door-19210001 p3');
            actor.setLocXYZH(route.outside);
            actor.moveTo = () => assert.fail('a ranged fighter with a clear shot should stay at range');
            generics.attackExec = (session, source, { id }) => { attacked = id; };
            actor.attack.remoteHit = (session, target, skill) => { castOn = [target.fetchId(), skill.fetchSelfId()]; };
            assert(distance(position(actor), position(gate)) > 180);

            actor.setClassId(9);
            actor.backpack.fetchEquippedWeapon = () => ({ fetchKind: () => 'Weapon.Bow' });
            assault.tick(p3, actor, {}, now);
            assert.equal(attacked, gate.fetchId(), 'an archer obeys the explicit gate order with the bow');

            attacked = null;
            actor.backpack.fetchEquippedWeapon = equipped;
            actor.setClassId(12);
            actor.skillset.populateSnapshot([{ selfId: 1292, level: 1 }, { selfId: 1177, level: 1 }]);
            actor.setMp(2000);
            assert(actor.attack.skillUseConditionFailure(p3, actor, actor.skillset.fetchSkill(1292)),
                'Elemental Assault requires elemental seeds the siege mage does not have');
            assault.tick(p3, actor, {}, now);
            assert.deepEqual(castOn, [gate.fetchId(), 1177], 'a siege mage chooses a damaging spell it can actually cast');
            assert.equal(attacked, null, 'a mage does not fall back to melee at a gate');
        } finally {
            actor.moveTo = move;
            actor.backpack.fetchEquippedWeapon = equipped;
            actor.attack.remoteHit = remoteHit;
            generics.attackExec = nativeAttack;
            World.fetchNpcsInRadius = nearby;
            siege.guards = guards;
        }
        const east = profile.approaches.find(approach => approach.door === 19210004);
        const oldWallPosition = { locX: -16248, locY: 111336, locZ: -2784 };
        const item = p2.actor.backpack.fetchItemFromSelfId;
        const engineerMove = p2.actor.moveTo;
        const queueTimer = p2.actor.attack.queueTimer;
        const { wallGuards } = require('../src/GameServer/Siege/BotSiegeTargets');
        try {
            p2.actor.backpack.fetchItemFromSelfId = () => ({ fetchAmount: () => 1000 });
            p2.actor.moveTo = ({ to }) => { destination = to; };
            p2.actor.attack.queueTimer = NOOP;
            p2.actor.setLocXYZH(oldWallPosition);
            update('now golem door-19210004 p2 2000212');
            destination = undefined;
            assault.tick(p2, p2.actor, {}, now);
            assert.deepEqual(destination, east.golemDeploy, 'the engineer walks back from the wall before casting');
            assert.equal(p2.actor.attack.activeCast, null);
            assert(Geo.canWalkStraight(...geodata(east.golemDeploy), ...geodata(east.outside)), 'the golem can reach its firing position from deployment');
            const postedArchers = wallGuards(siege, east).map(({ guard }) => guard).filter(guard => guard.fetchAtkRadius() > 300);
            assert(postedArchers.length && postedArchers.every(guard =>
                distance(position(guard), east.golemDeploy) > guard.fetchAtkRadius() + 100), 'deployment is outside the wall archers’ attack range');
            p2.actor.setLocXYZH(east.golemDeploy);
            assault.tick(p2, p2.actor, {}, now);
            assert.equal(p2.actor.attack.activeCast?.skill.fetchSelfId(), 13, 'the engineer casts at the stand-off position');
            update('release p2');

            p2.actor.skillReuseUntil.delete(13);
            p2.actor.setLocXYZH(route.golemDeploy);
            update('now golem door-19210001 p2 2000212');
            assault.tick(p2, p2.actor, {}, now);
            assert.equal(p2.actor.attack.activeCast?.skill.fetchSelfId(), 13,
                'the engineer can summon at the front deployment post while the gate defenders are alive');
            update('release p2');

            const stuck = { locX: -16579, locY: 112420, locZ: -2856 };
            const bypass = route.bridgeBypass[0].point;
            actor.setLocXYZH(stuck);
            actor.moveTo = ({ to }) => { destination = to; };
            update('now attack door-19210001 p3');
            assault.tick(p3, actor, {}, now);
            assert.deepEqual(destination, bypass, 'a party coming from the east wall first follows the outside bank');
            assert(Geo.canWalkStraight(...geodata(stuck), ...geodata(bypass)) && Siege.admitMovement(actor, bypass));
            actor.setLocXYZH(bypass);
            assault.tick(p3, actor, {}, now);
            assert.deepEqual(destination, route.bridgeEntry, 'the bypass leads back to the bridge entrance');
            assert(Geo.canWalkStraight(...geodata(bypass), ...geodata(route.bridgeEntry)));

            const spellRange = actor.skillset.fetchSkill(1177).fetchDistance();
            const withinSpellRange = (guard, point) => Math.hypot(
                guard.fetchLocX() - point.locX, guard.fetchLocY() - point.locY) <= spellRange;
            for (const approach of [route, east]) {
                siege.guards = guards;
                const ranger = wallGuards(siege, approach).find(({ guard, points }) =>
                    points.some(point => withinSpellRange(guard, point)));
                assert(ranger, 'the approach has a visible battlement defender');
                siege.guards = new Map([[ranger.guard.siegeKey, ranger.guard]]);
                const notices = () => packets.filter(packet => packet[0] === 0x4a && packet.readInt32LE(5) === 4
                    && packet.subarray(9).toString('utf16le').includes('need ranged support')).length;
                const before = notices();
                const ground = approach === route && guards.get(1);
                if (ground) {
                    siege.guards.set(ground.siegeKey, ground);
                    p2.actor.setLocXYZH(route.outside);
                }
                update(`now clear door-${approach.door} p2`);
                const clear = read().active.find(order => order.kind === 'clear' && order.groups.includes('p2'));
                assert(clear, 'a melee-only party can take a clear order');
                if (ground) {
                    let fought;
                    siege.state.battle.flags[42] = { hp: 1000, position: ownFlag.position };
                    assault.tick(p2, p2.actor, { executeCombat(_s, _a, guard) { fought = guard; } }, now);
                    assert.equal(fought, ground, 'Clear stays at the gate while a rival headquarters is standing');
                    const defender = player(2000907, 42, ownFlag.position);
                    defender.actor.setIsOnline(true);
                    siege.state.registrations[42] = 'attacker';
                    siege.state.battle.flags[42].hp = 0;
                    const occupants = mock.method(World, 'actorSessionsNear', (point, radius) =>
                        point === ownFlag.position && radius === 550 ? [defender] : []);
                    try {
                        fought = null;
                        assault.tick(p2, p2.actor, { executeCombat(_s, _a, guard) { fought = guard; } }, now);
                        assert.equal(fought, ground, 'survivors at a fallen flag cannot take over a gate clearance order');
                    } finally {
                        occupants.mock.restore();
                        delete siege.state.registrations[42];
                        defender.actor.destructor();
                    }
                    delete siege.state.battle.flags[42];
                    assert.equal(fought, ground, 'melee attacks the reachable ground guard while wall defenders live');
                    assert.equal(notices(), before);
                    siege.guards.delete(ground.siegeKey);
                    commands.tick(siege);
                }
                const notified = notices();
                assert.equal(notified, before + 1);
                commands.tick(siege);
                update('refresh');
                assert.match(html(), /siege_waiting_for_ranged/);
                assert.equal(notices(), notified, 'one clan call per order');
                const shortSpell = mock.method(actor.skillset.fetchSkill(1177), 'fetchDistance', () => 50);
                try {
                    update(`reinforce ${clear.id} p3`);
                    assert.match(html(), /siege_waiting_for_ranged/);
                } finally { shortSpell.mock.restore(); }
                commands.tick(siege);
                update('refresh');
                assert.doesNotMatch(html(), /siege_waiting_for_ranged/);
                assert(read().active.some(order => order.kind === 'clear'), 'clear stays active with only a battlement defender left');
                if (approach === east) {
                    actor.setLocXYZH(east.golemDeploy);
                    destination = undefined;
                    assault.tick(p3, actor, {}, now);
                    assert(destination && ranger.points.some(point => distance(point, destination) === 0),
                        'ranged bots move from cover to a firing point with a clear shot above');
                    assert(!actor.attack.activeCast, 'a ranged bot first reaches its firing point');
                    actor.setLocXYZH(destination);
                    const hp = ranger.guard.fetchHp();
                    const impacts = [];
                    const timers = mock.method(actor.attack, 'queueTimer', callback => impacts.push(callback));
                    try {
                        assault.tick(p3, actor, {}, now);
                        assert.equal(actor.attack.activeCast?.target, ranger.guard);
                        // Avoid the 1% C4 magic-level fail floor while keeping real spell damage.
                        const roll = mock.method(Math, 'random', () => 0.5);
                        try {
                            for (const impact of impacts) await impact();
                        } finally { roll.mock.restore(); }
                        assert(ranger.guard.fetchHp() < hp, 'the spell from the firing post damages the battlement defender');
                    } finally { timers.mock.restore(); }
                }
                siege.guards.clear();
                commands.tick(siege);
                assert(!read().active.some(order => order.kind === 'clear'), 'clear finishes after the approach defenders are gone');
            }
            actor.setClassId(9);
            actor.skillset.populateSnapshot([{ selfId: 19, level: 1 }]); // Double Shot
            actor.setMp(actor.fetchMaxMp());
            const bow = mock.method(actor.backpack, 'fetchTotalWeaponKind', () => 'Weapon.Bow');
            const impacts = [];
            const timers = mock.method(actor.attack, 'queueTimer', callback => impacts.push(callback));
            try {
                siege.guards = guards;
                const wall = guards.get(265);
                const approach = profile.approaches.find(entry => wallGuards(siege, entry).some(({ guard }) => guard === wall));
                const { points } = wallGuards(siege, approach).find(({ guard }) => guard === wall);
                siege.guards = new Map([[wall.siegeKey, wall]]);
                const post = points.find(point => Math.hypot(point.locX - wall.fetchLocX(), point.locY - wall.fetchLocY()) > 800);
                actor.setLocXYZH(post);
                actor.setHp(actor.fetchMaxHp());
                const hp = wall.fetchHp();
                update(`now clear door-${approach.door} p3`);
                assert(invoke('GameServer/Bot/AI/PartyArcherCombatPolicy').conserveSkills(p3, actor, wall));
                assault.tick(p3, actor, {}, now);
                assert.equal(actor.attack.activeCast?.skill.fetchSelfId(), 19);
                for (const impact of impacts) await impact();
                assert(wall.fetchHp() < hp, 'Double Shot hits beyond normal bow range even in a healthy party');
                p3.incomingThreatId = wall.fetchId();
                p3.incomingThreatAt = now;
                actor.skillReuseUntil.delete(19);
                actor.setMp(2000);
                assault.tick(p3, actor, {}, now);
                assert.equal(actor.attack.activeCast?.skill.fetchSelfId(), 19, 'return fire uses the same shot as the order');
                actor.attack.abortCast(p3, actor);
                update(`now attack door-${approach.door} p3`);
                p3.incomingThreatId = wall.fetchId();
                p3.incomingThreatAt = now;
                actor.skillReuseUntil.delete(19);
                actor.setMp(2000);
                const beforeReply = wall.fetchHp();
                impacts.length = 0;
                assault.tick(p3, actor, {}, now);
                assert.equal(actor.attack.activeCast?.skill.fetchSelfId(), 19, 'a guard firing from above can also be hit without Clear');
                for (const impact of impacts) await impact();
                assert(wall.fetchHp() < beforeReply, 'ordinary siege retaliation lands from the same position');

                const { clearOptions } = require('../src/GameServer/Siege/BotSiegeTargets');
                const guard = guards.get(1);
                actor.setClassId(17);
                actor.skillset.populateSnapshot([]);
                actor.setLocXYZH(position(guard));
                const ground = [{ guard, ground: true, points: [position(actor)] }];
                assert.equal(clearOptions(actor, ground, []).length, 0, 'a Prophet cannot hold Clear open with a staff versus a healthy guard');
                guard.setHp(1);
                try {
                    assert.equal(clearOptions(actor, ground, []).length, 1, 'the same caster can still finish a wounded guard');
                } finally { guard.setHp(guard.fetchMaxHp()); }
                update('release p3');
            } finally {
                delete p3.incomingThreatId;
                delete p3.incomingThreatAt;
                timers.mock.restore();
                bow.mock.restore();
                actor.setClassId(12);
                actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
            }
        } finally {
            siege.guards = guards;
            p2.actor.backpack.fetchItemFromSelfId = item;
            p2.actor.moveTo = engineerMove;
            p2.actor.attack.queueTimer = queueTimer;
            actor.moveTo = move;
        }
        const rivalFlag = { position: { locX: -16240, locY: 116360, locZ: -3144 }, hp: 1000 };
        siege.revise(next => {
            next.registrations[42] = 'attacker';
            next.battle.flags[42] = rivalFlag;
        });
        siege.spawnFlag(42, rivalFlag);
        update('refresh');
        assert.match(html(), /^target\tflag-42\tRival headquarters 42\t-16240\t116360\t-3144\t/m);
        wing.partyCompanion = true;
        wing.followPlayerSession = p2;
        wing.clanCommandParty = leader.commandParties.get(2);
        wing.clanCommandParty.members.add(wing);
        World.refreshPartyMemberships([wing]);
        Siege.tick();
        const wingMove = wing.actor.moveTo;
        try {
            World.fetchNpcsInRadius = () => [];
            p2.actor.setLocXYZH(ownFlag.position);
            wing.actor.setLocXYZH(ownFlag.position);
            await withBugbearAt(p2.actor, async mob => {
                World.fetchNpcsInRadius = npcsInRadius;
                const select = require('../src/GameServer/Siege/BotSiegeTargets').attackingMonster;
                const members = [p2, wing];
                assert.equal(select(wing, members), undefined, 'a passive mob at the flag is left alone');
                mob.state.setCombats(true);
                assert(mob.switchCombatTarget(p2.actor));
                p2.actor.setLocXYZH(atBridge);
                assert.equal(select(wing, members), undefined, 'a distant party member cannot pull the group away');
                p2.actor.setLocXYZH(ownFlag.position);
                const group = wing.clanCommandParty;
                group.movement = 'regroup';
                group.regroupUntil = Date.now() + 20000;
                const ai = invoke('GameServer/Bot/BotAI');
                const impacts = [];
                const timers = mock.method(wing.actor.attack, 'queueTimer', callback => impacts.push(callback));
                const hitRoll = mock.method(invoke('GameServer/Formulas'), 'calcHitChance', () => true);
                try {
                    assert(assault.tick(wing, wing.actor, ai, now));
                    await new Promise(resolve => setImmediate(resolve));
                    assert.equal(wing.lastDecision.action, 'siege_defend_party');
                    assert.equal(wing.lastDecision.targetId, mob.fetchId());
                    assert(wing.actor.state.fetchHits() && impacts.length, 'the helper starts a native swing during regroup');
                    const hp = mob.fetchHp();
                    await impacts[0]();
                    assert(mob.fetchHp() < hp, 'the helper damages the attacker while the regroup order is pending');
                    assert.equal(group.movement, 'regroup');
                    invoke('GameServer/Bot/AI/BotPvpTactics').stop(wing, wing.actor);
                    World.fetchNpcsInRadius = () => [guard];
                    p2.actor.setLocXYZH(position(guard));
                    wing.actor.setLocXYZH(position(guard));
                    const commands = invoke('GameServer/Bot/AI/ClanCommandParty');
                    assert(!commands.canAttack(wing, guard), 'regroup still blocks an idle guard');
                    guard.state.setCombats(true);
                    assert(guard.switchCombatTarget(p2.actor));
                    impacts.length = 0;
                    assault.tick(wing, wing.actor, ai, now);
                    await new Promise(resolve => setImmediate(resolve));
                    assert.equal(wing.lastDecision.targetId, guard.fetchId());
                    const guardHp = guard.fetchHp();
                    assert(impacts.length, 'the helper starts a native swing against the guard attacking its ally');
                    await impacts[0]();
                    assert(guard.fetchHp() < guardHp);
                    assert.equal(group.movement, 'regroup');
                } finally {
                    guard.abortCombatState(wing);
                    invoke('GameServer/Bot/AI/BotPvpTactics').stop(wing, wing.actor);
                    p2.actor.setLocXYZH(ownFlag.position);
                    wing.actor.setLocXYZH(ownFlag.position);
                    hitRoll.mock.restore();
                    timers.mock.restore();
                    delete group.movement;
                    delete group.regroupUntil;
                }
            });
            World.fetchNpcsInRadius = () => [];
            let destination;
            wing.actor.moveTo = ({ to }) => { destination = to; };
            assert.equal(assault.tick(wing, wing.actor, {}, now), true);
            assert.equal(wing.lastDecision.action, 'siege_field_duty', 'an enemy flag does not give an unassigned party orders');
            assert(distance(destination, party.formationTargetFor(wing)) <= 56, 'the wing keeps its side of the formation on walkable ground');
            assert(distance(destination, position(leader.actor)) < 550 && distance(destination, position(p2.actor)) > 1000,
                'an additional party member forms up at the human commander while its party leader is farther away');
        } finally {
            wing.actor.moveTo = wingMove;
            World.fetchNpcsInRadius = npcsInRadius;
        }
        update('now hold camp p2');
        update('now attack flag-42 p3');
        assert.deepEqual(read().active.map(order => order.target), ['camp', 'flag-42']);
        siege.hitStructure(object('flag', 41), ownFlag.hp);
        update('refresh');
        assert.doesNotMatch(html(), /^target\tcamp\t/m, 'the own flag marker disappears as soon as the flag falls');
        assert.match(html(), /^target\tflag-42\t/m, 'the surviving rival flag stays visible');
        siege.hitStructure(object('flag', 42), rivalFlag.hp);
        Siege.tick();
        update('refresh');
        assert.doesNotMatch(html(), /^target\tflag-42\t/m, 'the destroyed rival flag is no longer displayed');
        assert.deepEqual(read().active, [], 'orders at fallen headquarters return their parties to field duty');

        update('now attack door-19210001 p2');
        wing.actor.setLocXYZH(route.outside);
        p2.actor.setLocXYZH(route.outside);
        wing.actor.setClassId(16);
        wing.actor.skillset.populateSnapshot([{ selfId: 1016, level: 1 }]);
        wing.actor.setMp(2000);
        p2.actor.state.setDead(true);
        try {
            p2.incomingThreatId = guards.get(1).fetchId();
            p2.incomingThreatAt = Date.now();
            assault.tick(wing, wing.actor, {}, now);
            assert(!wing.actor.attack.activeCast, 'recent hostile fire still delays resurrection');
            delete p2.incomingThreatAt;
            delete p2.incomingThreatId;
            wing.actor.setLocXYZH(route.outside);
            await withBugbearAt(p2.actor, async mob => {
                mob.setDestId(p2.actor.fetchId());
                mob.state.setCombats(true);
                mob.setStateAttack(true);
                assault.tick(wing, wing.actor, {}, now);
                assert.notEqual(wing.actor.attack.activeCast?.skill.fetchSelfId(), 1016, 'a mob still attacking the corpse blocks field resurrection');
            });
            wing.actor.setLocXYZH(route.outside);
            assault.tick(wing, wing.actor, {}, now);
            assert.equal(wing.actor.attack.activeCast?.target.fetchId(), p2.actor.fetchId(), 'a gate order permits field resurrection when the party is safe');
            assert.equal(wing.actor.attack.activeCast.skill.fetchSelfId(), 1016);
        } finally {
            delete p2.incomingThreatAt;
            delete p2.incomingThreatId;
            wing.actor.attack.abortCast(wing, wing.actor);
            p2.actor.state.setDead(false);
            wing.actor.setClassId(57);
            wing.actor.skillset.populateSnapshot([]);
            update('release p2');
        }

        const mainMove = main.actor.moveTo;
        const journal = invoke('GameServer/Bot/AI/BotEventJournal');
        const record = journal.record;
        try {
            World.fetchNpcsInRadius = () => [];
            main.actor.setLocXYZH(ownFlag.position);
            main.plan = 'hunting';
            main.actor.state.setTowards('move');
            let move;
            main.actor.moveTo = coords => { move = coords; };
            assert.equal(assault.tick(main, main.actor, {}, now), true, 'a former hunting plan cannot resume after the flag falls');
            assert.equal(main.lastDecision.action, 'siege_field_duty');
            assert(contains(move.to, GLUDIO.battlefield), 'the main party forms up on the siege field');
            const outside = { locX: -23242, locY: 114974, locZ: -2778 };
            assert(!contains(outside, GLUDIO.battlefield));
            assert(!move.routeGuard([outside, move.to]), 'formation movement rejects a route that leaves the field');

            const command = invoke('GameServer/Bot/AI/ClanCommandParty');
            journal.record = async () => {};
            assert(command.handleCommand(leader, '.main regroup'));
            assert(party.regroupActive(leader), 'regroup is active while the main party is spread out');
            move = null;
            assert.equal(assault.tick(main, main.actor, {}, now), true);
            const regroupSlot = party.formationTargetFor(main);
            assert(move && distance(move.to, regroupSlot) <= 56, 'regroup still moves the party to its compact slot');

            delete leader.partyRegroupDirective;
            move = null;
            main.actor.state.setTowards('move');
            leader.actor.setLocXYZH(outside);
            assert.equal(assault.tick(main, main.actor, {}, now), true);
            assert.equal(move, null, 'a living bot stays on the field when the commander leaves it');
            assert(!main.actor.state.fetchTowards(), 'an old movement is cancelled');
            leader.actor.setLocXYZH(atBridge);
        } finally {
            World.fetchNpcsInRadius = npcsInRadius;
            main.actor.moveTo = mainMove;
            journal.record = record;
        }

        const movement = require('../src/GameServer/Siege/BotSiegeMovement');
        const teleport = invoke(path.actor).teleportTo;
        const recoveryCases = [
            ['outer bridge', { locX: -18592, locY: 113790, locZ: -2768 }, route.bridgeEntry],
            ['inner ramp', { locX: -18225, locY: 111168, locZ: -2568 }, profile.inner.outside],
            ['seal approach', { locX: -18540, locY: 108627, locZ: -2352 }, profile.hall],
        ];
        const teleports = [];
        try {
            invoke(path.actor).teleportTo = (session, actor, to, options) => {
                assert(options.immediate);
                teleports.push([session, to]);
                actor.setLocXYZH(to);
                return true;
            };
            update('now hold artifact-7250 p3');
            const orderId = read().active[0].id;
            for (const [label, blocked, anchor] of recoveryCases) {
                movement.reset(p3);
                p3.actor.setLocXYZH(anchor);
                assert(!movement.grounded(blocked), label);
                assert(!Siege.admitMovement(p3.actor, blocked), `${label} does not admit a move into the blocked cell`);
                p3.actor.setLocXYZH(blocked);
                const previous = teleports.length;
                assert.equal(assault.tick(p3, p3.actor, {}, now), true);
                assert.equal(p3.lastDecision.action, 'siege_recovering_position');
                assert.equal(teleports.length, previous + 1);
                const landed = position(p3.actor);
                assert(distance(landed, blocked) <= 128 && movement.grounded(landed), label);
                assert(Geo.findPath(...geodata(landed), ...geodata(anchor), 18000)?.length, `${label} rejoins its route`);
                assert.equal(read().active[0].id, orderId, 'recovering does not cancel the current order');
            }

            movement.reset(main);
            main.actor.setLocXYZH(route.bridgeEntry);
            let localMove;
            main.actor.moveTo = ({ to }) => { localMove = to; };
            for (let i = 0; i < 3; i++) {
                main.lastPathfinding = { routeUsable: false, requestedTo: route.defenses[0].muster, at: now };
                assert.equal(movement.recover(siege, main, main.actor, [leader, main], 18000, now + i * 500), i === 2);
            }
            assert(localMove && movement.allowsStep(route.bridgeEntry, localMove),
                'a walkable fighter tries a nearby approach before teleporting');

            movement.reset(main);
            main.actor.setLocXYZH(route.outside);
            leader.actor.setLocXYZH(route.inside);
            const failure = () => ({ routeUsable: false, requestedTo: profile.seal, at: now });
            const stamp = i => now + i * 500;
            const standard = teleports.length;
            Barriers.setClosed(1, new Set([19210001, 19210002, 19210003, 19210004]));
            for (let i = 0; i < 3; i++) {
                main.lastPathfinding = failure();
                movement.recover(siege, main, main.actor, [leader, main], 18000, stamp(i));
            }
            assert(!Siege.admitMovement(main.actor, route.inside), 'the closed gate still blocks an attempted step');
            assert.equal(teleports.length, standard, 'a recovery cannot bypass the closed outer defenses');

            Barriers.setClosed(1, new Set([19210002, 19210003, 19210004]));
            movement.reset(main);
            for (let i = 0; i < 3; i++) {
                main.lastPathfinding = { ...failure(), at: stamp(11 + i) };
                assert.equal(movement.recover(siege, main, main.actor, [leader, main], 18000, stamp(11 + i)), i === 2);
            }
            assert.equal(teleports.length, standard, 'a grounded fighter rejoins the leader on foot');
            assert(distance(position(leader.actor), localMove) <= 128);
            assert.equal(distance(position(main.actor), route.outside), 0);
            const steps = Geo.findPath(...geodata(route.outside), ...geodata(localMove), 18000);
            assert(steps?.length);
            for (const step of steps) {
                assert(Siege.admitMovement(main.actor, step));
                main.actor.setLocXYZH(step);
            }
            assert(siege.canEnterInterior(main.actor), 'the actual crossing registers entry through the breach');
        } finally {
            main.actor.moveTo = mainMove;
            invoke(path.actor).teleportTo = teleport;
            siege.updateBarriers();
        }
        const goddardSiege = Siege.battlefield(7);
        goddardSiege.revise(next => {
            next.startsAt = start;
            next.endsAt = start + 120000;
            next.owner = 0;
            next.battle = null;
            next.registrations = { 41: 'attacker' };
        });
        goddardSiege.tick();
        p2.actor.setLocXYZH(goddardSiege.definition.artifacts[0].position);
        Siege.tick();
        assert.equal(p2.playerSiegeCastle, 7, 'a party on a second battlefield enters field duty there');
        const issue = (battle, group) => commands.execute(battle, leader, 'now', ['hold', 'artifact-' + battle.definition.artifacts[0].npcId, group]);
        assert.equal(issue(siege, 'p2'), 'Order issued.');
        await store.execute(["CREATE TEMP TRIGGER fail_order BEFORE UPDATE ON castle_sieges WHEN NEW.castleId = 7 BEGIN SELECT RAISE(ABORT,'order transfer rollback'); END"]);
        try {
            assert.throws(() => issue(goddardSiege, 'p2'), /order transfer rollback/);
            assert(read().active.some(order => order.groups.includes('p2')));
            assert.equal(p2.playerSiegeCastle, 1);
        } finally { await store.execute(['DROP TRIGGER fail_order']); }
        assert.equal(issue(goddardSiege, 'p2'), 'Order issued.');
        assert.equal(p2.playerSiegeCastle, 7);
        assert(!read().active.some(order => order.groups.includes('p2')), 'old castle releases the transferred party');
        assert.equal(p3.playerSiegeCastle, 1, 'other parties keep their orders at Gludio');
        Siege.tick();
        assert.equal(p2.playerSiegeCastle, 7);
        const savedOrder = goddardSiege.state.playerPlans[41].active[0].run;
        // Older saves could put the same party into an active order in both castles.
        const addLegacyClaim = battle => battle.revise(next => {
            next.playerPlans[41].active.find(order => order.groups.includes('p3')).groups.push('p2');
        });
        addLegacyClaim(siege);
        Siege.stop(World);
        const savedParty = leader.commandParties.get(2);
        leader.commandParties.delete(2);
        leader.actor.setLocXYZH(GLUDIO.artifacts[0].position);
        Siege.start(World, store, config, () => now);
        const lost = Siege.battlefield(1);
        const restored = Siege.battlefield(7);
        const hasP2Order = battle => store.loadCastleSiege(battle.definition.id).playerPlans[41].active
            .some(order => order.groups.includes('p2'));
        commands.snapshot(lost, leader);
        Siege.tick();
        assert(hasP2Order(lost) && hasP2Order(restored), 'both saved claims survive until the additional party returns');
        assert(!restored.playerSieges.get(41).sessions.has(p2));
        leader.commandParties.set(2, savedParty);
        Siege.tick();
        assert.equal(p2.playerSiegeCastle, 7);
        assert.equal(restored.playerSieges.get(41).sessions.get(p2).run, savedOrder);
        assert.deepEqual(read().active.find(order => order.groups.includes('p3')).groups, ['p3'],
            'the losing castle persists only the groups it still commands');
        assert.equal(commands.execute(restored, leader, 'release', ['p2']), 'Party back on field duty.');
        Siege.tick();
        assert.equal(restored.playerSieges.get(41).sessions.get(p2).run, undefined);
        assert(!commands.snapshot(lost, leader).plan.active.some(order => order.groups.includes('p2')));
        assert.equal(issue(restored, 'p2'), 'Order issued.');
        addLegacyClaim(lost);
        const stopId = restored.state.playerPlans[41].active.find(order => order.groups.includes('p2')).id;
        assert.equal(commands.execute(restored, leader, 'stop', [String(stopId)]), 'Order stopped.');
        assert(!read().active.some(order => order.groups.includes('p2')), 'a stop before the first tick also discards the duplicate');
        for (const finished of [lost, restored]) {
            assert.equal(issue(lost, 'p3'), 'Order issued.');
            assert.equal(issue(restored, 'p2'), 'Order issued.');
            addLegacyClaim(lost);
            leader.commandParties.delete(2);
            const order = finished.state.playerPlans[41].active.find(entry => entry.groups.includes('p2'));
            if (finished === lost) {
                assert.equal(commands.execute(lost, leader, 'stop', [String(order.id)]), 'Order stopped.');
            } else {
                finished.revise(next => { next.playerPlans[41].active.find(entry => entry.id === order.id).target = 'camp'; });
                Siege.tick(); // Goddard has no headquarters left to defend.
            }
            assert(!hasP2Order(finished));
            assert(hasP2Order(finished === lost ? restored : lost));
            leader.commandParties.set(2, savedParty);
            Siege.tick();
            assert(!hasP2Order(lost));
            assert.equal(hasP2Order(restored), finished !== restored,
                'only the outcome at the actual party leader’s castle determines whether its order survives');
            assert.equal(p2.playerSiegeCastle, 7);
        }
        for (const originalDefender of [false, true]) {
            lost.revise(next => {
                next.owner = 2;
                next.battle.captured = true;
                next.battle.originalOwner = originalDefender ? 43 : 41;
                next.battle.formerOwners = [next.battle.originalOwner];
                next.registrations = originalDefender ? { 41: 'defender' } : {};
            });
            assert.equal(issue(lost, 'p3'), 'Order issued.');
            Siege.tick();
            assert(lost.playerSieges.get(41).sessions.get(p3).run, 'the counterattack retains its order on the next tick');
        }
        // Take the castle while a player party still holds an assault objective.
        panel.open(leader, 'Gludio', true);
        assert(lost.capture(leader.actor, [...lost.artifacts][0]));
        assert.equal(lost.state.owner, 41);
        assert.equal(read(), undefined, 'conquest retires the former role’s orders');
        update('now hold door-19210001 p2');
        assert.equal(read(), undefined, 'a click from the old attack panel cannot assign a defense post');
        assert.match(html(), /Castle ownership changed/);
        Siege.tick();
        const front = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(1).approaches[0];
        p2.actor.setLocXYZH(front.inside);
        assert.equal(Siege.participant(p2.actor), 'defender');
        panel.open(leader, undefined, true);
        assert.match(html(), /Castle defense/);
        assert.match(html(), /^target\tteleport-\d+\tTeleport approach/m);
        assert.doesNotMatch(html(), /^target\t(camp|yard-|guards-)/m);
        assert(commands.snapshot(lost, leader).targets.every(target => !target.golem && !target.clear && target.holdOnly));
        for (const kind of ['attack', 'golem', 'clear']) {
            update(`now ${kind} door-19210001 p2`);
            assert.equal(read(), undefined);
        }
        panel.open(leader, 'Gludio');
        update('party p2');
        update('target door-19210001');
        assert.match(html(), /Defend position/);
        assert.doesNotMatch(html(), /Deploy golem/);
        update('now hold door-19210001 p2');
        assert.equal(read().side, 'defender');
        update(`reinforce ${read().active[0].id} p3`);
        assert.deepEqual(read().active[0].groups, ['p2', 'p3']);
        const defend = () => assault.tick(p2, p2.actor, invoke('GameServer/Bot/BotAI'), now);
        p2.actor.setLocXYZH(require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(1).hall);
        const walkLeg = mock.method(p2.actor, 'moveTo', ({ to, pathMaxNodes }) => {
            const here = position(p2.actor);
            const steps = Geo.findPath(here.locX, here.locY, here.locZ, to.locX, to.locY, to.locZ, pathMaxNodes);
            assert(steps?.length && distance(steps.at(-1), to) < 32);
            p2.actor.setLocXYZH(to);
        });
        try {
            assert(defend());
            const passage = p2.siegeDefensePost;
            assert.equal(passage.kind, 'teleporter');
            const npc = [...lost.objects].find(unit => unit.fetchId() === passage.npcId);
            assert(npc?.castleRoutes.some(row => row[0] === passage.routeId));
            assert(distance(position(p2.actor), position(npc)) <= 40);
            assert(defend());
            assert(distance(position(p2.actor), passage.exit) < 1);
            assert(!lost.doors.get(19210005).siegeOpen, 'the commanded defenders use the NPC while the inner gate stays closed');
        } finally { walkLeg.mock.restore(); }
        assert(defend());
        assert.deepEqual(p2.siegeDefensePost, { kind: 'gate', point: front.inside });
        const archer = { stats: { classId: 12 }, fetchId: () => 999, fetchClanId: () => 41 };
        const orderedPost = require('../src/GameServer/Siege/BotDefense').orderedPost;
        assert.equal(orderedPost(lost, commands.resolve(lost, 'door-19210001', 41), archer).kind, 'wall');
        const leaf = lost.doors.get(19210002);
        lost.hitStructure(leaf, leaf.fetchHp());
        assert(defend());
        assert.equal(p2.siegeDefensePost.kind, 'breach', 'a breached sibling turns the gate order into defense of the opening');
        update('release p3');
        update('now hold tower-1 p2');
        const crystal = commands.resolve(lost, 'tower-1', 41);
        p2.actor.setLocXYZH(crystal.point);
        assert(defend());
        assert.equal(p2.siegeDefensePost.kind, 'crystal');
        assert(!Siege.canHarm(p2.actor, crystal.target));
        lost.hitStructure(crystal.target, crystal.target.fetchHp());
        Siege.tick();
        assert.equal(read().active.length, 0, 'losing the crystal releases its defenders');
        assert(!p2.siegeDefensePost);
        lost.revise(next => { delete next.battle.doors[19210002]; });
        lost.replaceDoors();
        assert(!lost.outerBreached());
        const enemyCamp = { position: { locX: -13720, locY: 116600, locZ: -3216 }, hp: 1000 };
        lost.revise(next => { next.battle.flags[2] = enemyCamp; });
        lost.spawnFlag(2, enemyCamp);
        const enemyFlag = commands.resolve(lost, 'flag-2', 41).target;
        const walkToFlag = mock.method(p2.actor, 'moveTo', ({ to, pathMaxNodes }) => {
            const from = position(p2.actor);
            const path = Geo.findPath(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, pathMaxNodes);
            assert(path?.length && distance(path.at(-1), to) < 48);
            p2.actor.setLocXYZH(to);
        });
        try {
            for (const start of [front.inside, crystal.point]) {
                p2.actor.setLocXYZH(start);
                update('now attack flag-2 p2');
                const teleport = p2.actor.teleportSequence;
                for (const point of require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(1).rearExit) {
                    assert(defend());
                    assert.equal(p2.siegeDefensePost.kind, 'rear_exit');
                    assert(distance(position(p2.actor), point) < 12);
                }
                assert(!contains(position(p2.actor), lost.definition.castleGrounds));
                assert(defend());
                assert(distance(position(p2.actor), enemyCamp.position) < 48);
                assert(!lost.outerBreached());
                assert.equal(p2.actor.teleportSequence, teleport, 'the ordered sortie walks through the rear exit');
                if (start === front.inside) update('release p2');
            }
            update('release p2');
            p2.actor.setLocXYZH(crystal.point);
            update('now attack flag-2 p2');
            const rear = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(1).rearExit;
            const walkTo = (kind, point) => {
                assert(defend());
                assert.equal(p2.siegeDefensePost.kind, kind);
                assert(distance(position(p2.actor), point) < 12);
            };
            walkTo('rear_exit', rear[0]);
            assert(lost.changeDoors(leader.actor, [leaf.siegeKey], true));
            const gate = commands.entrance(lost, 'outer');
            assert.equal(gate.door, leaf.siegeKey, 'use the open half of the passage');
            walkTo('outer_gate', gate.inside);
            assert(lost.changeDoors(leader.actor, [leaf.siegeKey], false));
            walkTo('rear_exit', rear[0]);
            assert(lost.changeDoors(leader.actor, [leaf.siegeKey], true));
            walkTo('outer_gate', gate.inside);
            walkTo('outer_gate', gate.outside);
            assert(lost.changeDoors(leader.actor, [leaf.siegeKey], false));
            walkTo('outer_gate', gate.bridgeEntry);
            walkTo('flag', enemyCamp.position);
        } finally { walkToFlag.mock.restore(); }
        const impacts = [];
        const impactTimer = mock.method(p2.actor.attack, 'queueTimer', callback => impacts.push(callback));
        const hitChance = mock.method(invoke('GameServer/Formulas'), 'calcHitChance', () => true);
        const armedAttack = mock.method(p2.actor, 'fetchCollectivePAtk', () => 450);
        const startHp = enemyFlag.fetchHp();
        p2.botStay = true;
        p2.stayLocation = crystal.point;
        try {
            assert(defend());
            assert.equal(p2.lastDecision.action, 'siege_enemy_flag');
            assert.equal(p2.lastDecision.targetId, enemyFlag.fetchId());
            await new Promise(resolve => setImmediate(resolve));
            assert(impacts.length, 'the bot starts its attack on the ordered headquarters');
            await impacts[0]();
            assert(enemyFlag.fetchHp() < startHp, 'the ordered swing damages the headquarters');
        } finally {
            delete p2.botStay;
            delete p2.stayLocation;
            armedAttack.mock.restore();
            hitChance.mock.restore();
            impactTimer.mock.restore();
        }
        lost.hitStructure(enemyFlag, enemyFlag.fetchHp());
        Siege.tick();
        assert.equal(read().active.length, 0, 'destroying the ordered flag ends the sortie');
        assert.equal(commands.execute(lost, leader, 'now', ['attack', 'field-2', 'p2']), 'Order issued.');
        assert.equal(issue(lost, 'p3'), 'Order issued.');
        // An opposing human remains on the battlefield after losing their headquarters.
        const opponent = player(2000218, 2, { ...enemyCamp.position, locY: enemyCamp.position.locY + 72 });
        opponent.actor.setIsOnline(true);
        registerSessions([...sessions, opponent]);
        try {
            assert(defend());
            assert.equal(p2.lastDecision.targetId, opponent.actor.fetchId(), 'the assigned party pursues the surviving attacker');
            assert.equal(lost.playerSieges.get(41).groups.get('p3').order.kind, 'hold');
            await new Promise(resolve => setImmediate(resolve));
        } finally {
            registerSessions(sessions);
            opponent.actor.destructor();
        }
        lost.revise(next => { next.battle.flags[2] = enemyCamp; });
        Siege.tick();
        assert(!commands.resolve(lost, 'field-2', 41));
        assert(!read().active.some(entry => entry.groups.includes('p2')), 'a new enemy flag ends the pursuit order');
        lost.revise(next => {
            next.owner = next.battle.originalOwner = 2;
            next.battle.formerOwners = [];
            next.registrations[41] = 'pending';
        });
        assert(!commands.snapshot(lost, leader).registered);
        lost.revise(next => { next.registrations[41] = 'defender'; });
        assert(commands.snapshot(lost, leader).defending);
        assert.equal(issue(lost, 'p2'), 'Order issued.', 'an approved allied clan commands its own defenders');
        leader.characterLeaving = true;
        Siege.tick();
        assert.equal(p2.botSiegeParty, undefined, 'the live control session releases when the commander leaves');
        console.log('Player siege: assault and defense orders, takeover, garrison routes, flag counterattack and field pursuit passed');
    } finally {
        Siege.stop(World);
        manager.sessions = oldBots;
        World.user = oldUsers;
        now = savedNow;
        clans.delete(41);
        for (const session of sessions) session.actor.destructor();
    }
}

async function verifySiegePurchase(Director, supplyList) {
    const life = invoke('GameServer/Bot/Population/BotLifeState');
    const funding = invoke('GameServer/Bot/Economy/PurchaseFunding');
    const native = require('./helpers/nativeMarketFixture');
    const characterId = 2000300, adena = 2000000;
    const loc = require('../src/GameServer/World/TownRespawn').towns.giran_town;
    const member = { characterId, name: 'CastleQuartermaster', accountName: 'bot_castle_quartermaster', level: 65, classId: 6,
        loc, currentRegion: 'Giran', phase: 'cold', activity: 'shopping', adena, inventory: { 57: { selfId: 57, amount: adena } },
        stats: { classId: 6, money: [77000, 1.3e-5, 15000, 0, 4e-5, 20000, 1463] } };
    for (const item of supplyList(member, characterId, [])) {
        if (item.id !== 2131) member.inventory[item.id] = { selfId: item.id, amount: item.count };
    }
    await native.character(Database, characterId, member.name, member.accountName, loc);
    await Database.syncInventorySummary(characterId, member.inventory, 'siege_supply_fixture');
    assert(await life.upsertState(member, 'siege_supply_fixture'));
    const buyer = life.cachedState(characterId);
    assert.equal(funding.spendable(buyer, 0, { itemId: 2131 }), 0, 'the normal money packet does not fund Gemstone C');
    const attack = { clanId: 3, leaderId: characterId, engineers: [] };
    const director = new Director({ definition: GLUDIO, state: { startsAt: Date.now() + 60000,
        botAttacks: { [attack.clanId]: attack } } }, attack.clanId);
    const routes = require('../src/GameServer/Siege/BotSiegeTravel');
    const routeGuard = mock.method(routes, 'transportNeeds', () => assert.fail('shopping does not need a siege route'));
    try {
        assert.equal(await director.prepare(buyer, attack, life), 'acted', 'prepare returns acted after buying Gemstone C');
    } finally {
        routeGuard.mock.restore();
    }
    const after = await Database.fetchItems(characterId);
    assert.equal(native.amount(after, 2131), 300, 'registered siege buys the entire stack through the native NPC writer');
    assert.equal(native.amount(after, 57), adena - 300 * 3300);
    const stocked = life.cachedState(characterId);
    const reservation = require('../src/GameServer/Bot/Population/RaidSupplyPolicy').siege(stocked);
    assert(reservation, 'native purchase keeps siege ownership on the inventory row');
    const ordinarySale = invoke('GameServer/Bot/Economy/ItemDisposition');
    assert.deepEqual(ordinarySale.saleCandidates(stocked), [], 'the ordinary sale leaves reserved supplies alone');
    const market = invoke('GameServer/Bot/Economy/ColdMarketService');
    const ordinaryPurchase = await market.acquire(buyer, 1061, 1, { purpose: 'potions' });
    assert.equal(ordinaryPurchase.reason, 'siege_supply_reserved', 'an ordinary planner holding the old row cannot start a competing purchase');
    const activation = await invoke('GameServer/Bot/Population/HotActivation').activate(buyer, 'near_player');
    assert.equal(activation.reason, 'siege_supply_reserved');
    assert.equal(await director.prepare(life.cachedState(characterId), attack, life), 'acted',
        'prepare returns acted after buying weapon');
    const equipped = await Database.fetchItems(characterId);
    assert.equal(native.amount(equipped, 123), 1, 'siege shopping buys the class-compatible Saber for the unarmed leader');
    assert(equipped.find(item => item.selfId === 123).equipped, 'the purchased weapon is ready before activation');
    assert.equal(native.amount(equipped, 57), adena - 300 * 3300 - 449900);
    const preparedSnapshot = life.cachedState(characterId);
    assert.equal(await director.prepare({ ...preparedSnapshot, activity: 'dead' }, attack, life, { criticalOnly: true }),
        'deferred', 'prepare returns deferred for an ineligible activity');
    try {
        for (const poorAdena of [0, 100000]) {
            await life.upsertState({
                ...preparedSnapshot,
                adena: poorAdena,
                inventory: poorAdena > 0 ? { 57: { selfId: 57, amount: poorAdena } } : {},
                stats: { ...preparedSnapshot.stats, siegeSupplyPreparation: null }
            }, 'siege_supply_unaffordable_fixture');
            assert.equal(await director.prepare(life.cachedState(characterId), attack, life, { criticalOnly: true }),
                'unavailable', `prepare returns unavailable when Gemstone C is unaffordable (adena=${poorAdena})`);
        }
        // Transient board seller/meeting races in buyHere return 'deferred', while non-transient refusal returns 'unavailable'.
        await life.upsertState({
            ...preparedSnapshot,
            adena,
            inventory: { 57: { selfId: 57, amount: adena } },
            stats: { ...preparedSnapshot.stats, siegeSupplyPreparation: null }
        }, 'siege_supply_board_race_fixture');
        const boardQuote = {
            selfId: 2131, amount: 300, units: 300, town: 'Giran', landed: 990000, npcPrice: 0, money: adena,
            lines: [{ line: { recordId: 9901, lineId: 1 }, price: 3300, count: 300 }]
        };
        const planStub = mock.method(market, 'planPurchase', () => boardQuote);
        const afkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
        const offerStub = mock.method(afkTrade, 'offerOf', () => null);
        try {
            assert.equal(await director.prepare(life.cachedState(characterId), attack, life, { criticalOnly: true }),
                'deferred', 'real buyHere offer_changed board miss returns deferred instead of permanent unavailable');
        } finally {
            offerStub.mock.restore();
            planStub.mock.restore();
        }
        const planStub2 = mock.method(market, 'planPurchase', () => boardQuote);
        let buyHereStub = mock.method(market, 'buyHere', async (state) => ({
            state, units: 0, spent: 0, hot: false, reason: 'trade_meeting_preparation_busy'
        }));
        try {
            assert.equal(await director.prepare(life.cachedState(characterId), attack, life, { criticalOnly: true }),
                'deferred', 'trade_meeting_preparation_busy returns deferred');
            buyHereStub.mock.restore();
            buyHereStub = mock.method(market, 'buyHere', async (state) => ({
                state, units: 0, spent: 0, hot: false
            }));
            assert.equal(await director.prepare(life.cachedState(characterId), attack, life, { criticalOnly: true }),
                'unavailable', 'non-transient zero-unit buyHere failure returns unavailable');
        } finally {
            buyHereStub.mock.restore();
            planStub2.mock.restore();
        }
    } finally {
        await life.upsertState(preparedSnapshot, 'siege_supply_restore_fixture');
    }
    await Director.releaseStaleSupplies(life, (id, order) => id === characterId && order === reservation.id);
    assert.equal(life.cachedState(characterId).stats.siegeSupplyPreparation.id, reservation.id, 'a live order retains its reservation');
    director.stop();
    await Siege.reconcileBotSupplies();
    const released = life.cachedState(characterId);
    assert(!released.stats.siegeSupplyPreparation, 'a cancelled order releases its reservation before expiry');
    assert(released.timing.nextResolveAt <= Date.now(), 'the ordinary scheduler may resume immediately');

    const arrivalAt = Date.now() + 30000;
    const activeTrip = { arrivalAt, townName: 'Giran', arrivalActivity: 'shopping', to: loc };
    await life.upsertState({ ...released, activity: 'traveling', stats: { ...released.stats, travel: activeTrip,
        siegeSupplyPreparation: reservation }, timing: { ...released.timing, nextResolveAt: arrivalAt } }, 'siege_supply_trip_fixture');
    await Siege.reconcileBotSupplies();
    const traveler = life.cachedState(characterId);
    assert(!traveler.stats.siegeSupplyPreparation);
    assert.equal(traveler.activity, 'traveling', 'cancellation preserves an existing trip');
    assert.equal(traveler.timing.nextResolveAt, arrivalAt);
    assert.equal(traveler.stats.travel.townName, 'Giran');
}

function verifySiegeTravel(Travel, gludio, actor) {
    const towns = require('../src/GameServer/World/TownRespawn').towns;
    const mayTeleport = (point, id) => !Siege.townTeleportBlocked(actor, point, id);
    const fromGludin = Travel.nextHop(gludio, 'gludin_village', towns.gludin_village, gludio.camp, mayTeleport, 125, 100000);
    assert.deepEqual(fromGludin?.point, require('../src/GameServer/World/C4GatekeeperTeleports').destination(7320, 90));
    const fromGiran = Travel.nextHop(gludio, 'giran_town', towns.giran_town, gludio.camp, mayTeleport, 125, 100000);
    assert(fromGiran && mayTeleport(fromGiran.point, fromGiran.npcId));
    const fromRune = Travel.nextHop(gludio, 'rune_town', towns.rune_town, gludio.camp, mayTeleport, 125, 100000);
    assert.deepEqual(fromRune?.point, require('../src/GameServer/World/C4GatekeeperTeleports').destination(8320, 127));
    assert.equal(Travel.nextHop(gludio, 'gludin_village', towns.gludin_village, gludio.camp, mayTeleport, 125, 0), null);
    assert.deepEqual(Travel.transportNeeds(GLUDIO, { loc: towns.ti_village }), { fee: 18000, scroll: false });
    assert.equal(Travel.nextHop(gludio, 'ti_village', towns.ti_village, gludio.camp, mayTeleport, 125, 17999), null);
    assert.equal(Travel.nextHop(gludio, 'ti_village', towns.ti_village, gludio.camp, mayTeleport, 125, 18000)?.point.price, 18000);

    const xyz = coord => [coord.locX, coord.locY, coord.locZ];
    const orenOutskirts = { locX: 81608, locY: 56424, locZ: -1544 };
    const transit = Travel.transportNeeds(GLUDIO, { loc: orenOutskirts });
    assert(transit?.fee > 0, 'the outskirts of Oren have a route via the town gatekeeper');
    assert.equal(transit.scroll, false, 'the outer leg to town can be walked without a scroll');
    const walkerSession = {};
    let step;
    const walker = { fetchLocX: () => orenOutskirts.locX, fetchLocY: () => orenOutskirts.locY,
        fetchLocZ: () => orenOutskirts.locZ, state: { fetchCombats: () => false, fetchTowards: () => false, fetchSeated: () => false },
        backpack: { fetchItemFromSelfId: id => id === 57 ? { fetchAmount: () => 100000 } : null },
        moveTo({ to }) { step = to; } };
    assert(Travel.returnToCamp(walkerSession, walker, gludio.camp, {}, gludio));
    assert(walkerSession.siegeMarch.transit && step);
    assert.deepEqual(xyz(walkerSession.siegeMarch.road.waypoints.at(-1)), xyz(towns.oren_town));

    // Goddard exitRestart lands in Rune upper plaza (6011.89u 3D from rune_town); walkers must reach Rune GK without SoE.
    const goddard = CASTLES.find(castle => castle.id === 7);
    const goddardProfile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(goddard.id);
    const goddardExit = exitRestart(goddard);
    assert(distance(goddardExit, towns.rune_town) > 6000 && distance(goddardExit, towns.rune_town) <= 6500);
    const goddardExitTransit = Travel.transportNeeds(goddard, { loc: goddardExit });
    assert(goddardExitTransit?.fee > 0, 'Goddard exitRestart has a Rune gatekeeper route');
    assert.equal(goddardExitTransit.scroll, false, 'Goddard exitRestart walks to Rune gatekeeper without a scroll');
    const goddardExitSession = {};
    let goddardStep;
    const goddardExitWalker = { ...walker, fetchLocX: () => goddardExit.locX, fetchLocY: () => goddardExit.locY,
        fetchLocZ: () => goddardExit.locZ, moveTo({ to }) { goddardStep = to; } };
    assert(Travel.returnToCamp(goddardExitSession, goddardExitWalker, goddardProfile.camp, {}, goddardProfile));
    assert(goddardExitSession.siegeMarch?.transit && goddardStep, 'Goddard exitRestart starts transit march without a scroll');
    const goddardWaypoints = goddardExitSession.siegeMarch.road.waypoints;
    assert.deepEqual(xyz(goddardWaypoints.at(-1)), xyz(towns.rune_town));
    for (let i = 1; i < goddardWaypoints.length; i++) {
        assert(Geo.canWalkStraight(...xyz(goddardWaypoints[i - 1]), ...xyz(goddardWaypoints[i])),
            `Goddard exitRestart -> Rune leg ${i} is directly walkable`);
    }
    // Control beyond townApproachRange still requires a Scroll of Escape when no spot townWay applies.
    const farBeyondRune = { ...goddardExit, locX: goddardExit.locX - 600 };
    assert(distance(farBeyondRune, towns.rune_town) > 6500);
    const farBeyondTransit = Travel.transportNeeds(goddard, { loc: farBeyondRune });
    assert.equal(farBeyondTransit?.scroll, true, 'origin beyond townApproachRange still requires a Scroll of Escape');

    const goddardField = { locX: 156179, locY: -57434, locZ: -3144 };
    const spotId = '26_-10';
    const fieldTransit = Travel.transportNeeds(GLUDIO, { loc: goddardField, spotId });
    assert(fieldTransit?.fee > 0);
    assert.equal(fieldTransit.scroll, false, 'the hunting spot has a native route without a scroll');
    const fieldSession = { currentSpot: { id: spotId } };
    const townPathfinder = invoke('GameServer/Bot/AI/TownPathfinder');
    const fieldBot = { ...walker, fetchLocX: () => goddardField.locX, fetchLocY: () => goddardField.locY,
        fetchLocZ: () => goddardField.locZ, moveTo({ from, to, exactRouteLeg }) {
            assert.equal(exactRouteLeg, undefined, 'use the native segmented route to town');
            assert.deepEqual(xyz(to), xyz(towns.goddard_town));
            step = townPathfinder.routeWithSession(fieldSession, null, from, to);
        } };
    assert(Travel.returnToCamp(fieldSession, fieldBot, gludio.camp, {}, gludio));
    assert.equal(step.diagnostics.townWay, spotId);
    assert.notDeepEqual(xyz(step.to), xyz(towns.goddard_town), 'the first leg goes around the terrain on the way to town');

    for (const origin of [towns.gludin_village, fromGludin.point, fromGiran.point, fromRune.point]) {
        let from = { ...origin };
        const session = {};
        const bot = { fetchLocX: () => from.locX, fetchLocY: () => from.locY, fetchLocZ: () => from.locZ,
            state: { fetchCombats: () => false, fetchTowards: () => false, fetchSeated: () => false },
            moveTo({ to, exactRouteLeg }) {
                assert.equal(exactRouteLeg, true);
                assert(Geo.canWalkStraight(...xyz(from), ...xyz(to)) || Geo.findPath(...xyz(from), ...xyz(to), 18000),
                    `a walking leg reaches ${xyz(to)} from ${xyz(from)}`);
                for (let n = 0; n <= 1; n += 0.002) {
                    const loc = Object.fromEntries(['locX', 'locY', 'locZ'].map(key => [key, from[key] + (to[key] - from[key]) * n]));
                    assert.equal(contains(loc, GLUDIO.castleGrounds), false, 'the return path stays outside the castle walls');
                }
                from = to;
            } };
        let remaining = 60;
        while (Travel.returnToCamp(session, bot, gludio.camp, {}, gludio)) {
            assert(--remaining > 0, 'the march advances instead of retrying the same unreachable point');
            session.siegeMarch.retryAt = 0;
        }
        assert.deepEqual(xyz(from), xyz(gludio.camp));
    }
}

async function verifySeatedSiegeLanding(Travel, gludio, clanId) {
    const { towns } = require('../src/GameServer/World/TownRespawn');
    const teleports = require('../src/GameServer/World/C4GatekeeperTeleports');
    const landing = teleports.destination(8320, 127);
    const session = player(2000022, clanId, towns.rune_town, 'bot_siege_resting_traveller');
    const bot = session.actor;
    session.botSiegeParty = [bot.fetchId()];
    session.botSiegeCastleId = GLUDIO.id;
    bot.setIsOnline(true);
    bot.state.setSeated(true);
    try {
        await new Promise(resolve => {
            assert(invoke(path.actor).teleportTo(session, bot, landing, { onArrival: resolve }));
        });
        assert.equal(distance(position(bot), landing), 0);
        assert.equal(bot.state.fetchSeated(), true, 'the gatekeeper preserves the bot’s resting posture on landing');
        assert(Travel.returnToCamp(session, bot, gludio.camp, {}, gludio));
        assert.equal(session.siegeMarch.index, 1);
        assert.equal(bot.state.fetchSeated(), false, 'the march stands the bot up before requesting movement');
        assert.equal(bot.attack.queue.name, 'move', 'the march waits through the stand-up animation');
        assert.equal(distance(position(bot), landing), 0);
        await new Promise(resolve => setTimeout(resolve, 2900));
        assert.equal(session.lastPathfinding?.routeUsable, true);
        assert(bot.state.fetchTowards() && session.activeMoveSegment, 'the native first leg starts after standing');
        assert(distance(position(bot), landing) > 0, 'the fighter actually walks away from the landing');
    } finally {
        bot.automation.abortAll(bot);
        bot.destructor();
    }
}

async function verifySiegeActivation(Director, member, clan, siege) {
    const placement = invoke('GameServer/Bot/Population/ActivationPlacement');
    const blocked = { locX: 20223, locY: 153389, locZ: -3120 };
    assert.equal(placement.resolve({ loc: blocked }, { preferAnchor: true, placementRadius: 0 }), null);
    const recovered = placement.recoverSiegeLocation(blocked)?.loc;
    assert(recovered && distance(blocked, recovered) <= 128, 'Dion cold spawn recovers on nearby ground');
    assert(placement.resolve({ loc: recovered }, { preferAnchor: true, placementRadius: 0 }));
    assert.equal(placement.recoverSiegeLocation({ ...blocked, locZ: 5000 }), null);

    const population = invoke('GameServer/Bot/Population/PopulationService');
    const life = invoke('GameServer/Bot/Population/BotLifeState');
    const Travel = require('../src/GameServer/Siege/BotSiegeTravel');
    const attack = { clanId: clan.id, leaderId: member.characterId, memberIds: [member.characterId],
        parties: [[member.characterId]], engineers: [] };
    const startsAt = 1000000;
    const fixture = { definition: siege.definition, world: { registeredActorById: () => null },
        state: { startsAt, botAttacks: { [clan.id]: attack }, registrations: { [clan.id]: 'attacker' } },
        withdrawBots(id) { delete this.state.botAttacks[id]; } };
    const director = new Director(fixture, clan.id);
    const old = { started: population.started, request: population.requestActivation, cached: life.cachedState };
    const stocked = { ...member, loc: require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(GLUDIO.id).camp,
        name: 'Lantern', phase: 'cold', inventory: { ...member.inventory } };
    for (const { id, count } of require('../src/GameServer/Siege/BotAttackPlan').supplyList(stocked, member.characterId, [])) {
        stocked.inventory[id] = { selfId: id, amount: count };
    }
    const previousMembers = clan.members;
    try {
        clan.members = [{ id: member.characterId }];
        population.started = true;
        life.cachedState = () => stocked;
        const activationOptions = [];
        population.requestActivation = async (_bot, reason, options) => {
            assert.equal(reason, 'castle_siege');
            activationOptions.push(options);
            return { ok: false, reason: 'no_safe_activation_placement' };
        };
        await director.advance(startsAt - 10 * 60000);
        await director.advance(startsAt);
        await director.advance(startsAt + 4 * 60000);
        assert(fixture.state.botAttacks[clan.id], 'the clan stays registered during placement retries');
        await director.advance(startsAt + 5 * 60000);
        assert(fixture.state.botAttacks[clan.id], 'an activation refusal keeps the clan registered');
        assert.equal(activationOptions.length, 4);
        assert(!activationOptions[0].forceSiegeRally, 'a bot at camp takes the normal activation path');
        const landing = activationOptions[0].siegeRallyPlacement().loc;
        assert(contains(landing, siege.definition.battlefield));
        assert(!contains(landing, siege.definition.castleGrounds));

        const returning = new Director(fixture, clan.id);
        const stranded = { ...stocked, loc: null, adena: 0, inventory: {} };
        life.cachedState = () => stranded;
        activationOptions.length = 0;
        await returning.advance(startsAt - 10 * 60000);
        stranded.loc = require('../src/GameServer/World/TownRespawn').towns.ti_village;
        await returning.advance(startsAt + 4 * 60000);
        assert.equal(activationOptions.length, 2);
        assert(activationOptions.every(options => options.forceSiegeRally),
            'missing location and unaffordable travel both activate at the camp');
        assert(fixture.state.botAttacks[clan.id]);
        const hot = player(2000031, clan.id, stranded.loc, 'bot_siege_rally_recovery');
        hot.siegeRally = {};
        const at = startsAt - 10 * 60000;
        try {
            assert.equal(Travel.gather(fixture, hot, hot.actor, stocked.loc, at), false, 'normal travel gets the first attempt');
            assert.equal(Travel.gather(fixture, hot, hot.actor, stocked.loc, at + 80000), false);
            const combat = mock.method(hot.actor.state, 'fetchCombats', () => true);
            try {
                assert.equal(Travel.gather(fixture, hot, hot.actor, stocked.loc, at + 90000), false,
                    'assembly cannot teleport a fighter out of combat');
            } finally {
                combat.mock.restore();
            }
            assert.equal(Travel.gather(fixture, hot, hot.actor, stocked.loc, at + 90000), true);
            assert(distance(position(hot.actor), stocked.loc) <= 500);
            assert(hot.siegeRally.arrived);
            hot.actor.setLocXYZ(stranded.loc);
            assert.equal(Travel.gather(fixture, hot, hot.actor, stocked.loc, at + 900000), false,
                'a fighter never gets another assembly teleport after arriving');
        } finally {
            hot.actor.destructor();
        }
        returning.stop();
        fixture.state.battle = { flags: {}, formerOwners: [] };
        await director.advance(startsAt + 10 * 60000);
        assert(!fixture.state.botAttacks[clan.id], 'a clan whose leader never arrives is withdrawn at the deadline');
        fixture.state.botAttacks[clan.id] = attack;
        fixture.active = () => false;
        const leader = player(member.characterId, clan.id, stranded.loc, 'bot_siege_returning_leader');
        try {
            fixture.world.registeredActorById = () => ({ session: leader, actor: leader.actor });
            life.cachedState = () => ({ ...stranded, phase: 'hot' });
            director.rallies.set(member.characterId, { startedAt: startsAt + 3000 });
            await director.advance(startsAt + 10 * 60000);
            assert(fixture.state.botAttacks[clan.id], 'the returning leader gets time for the rally fallback');
            await director.advance(startsAt + 12 * 60000);
            assert(!fixture.state.botAttacks[clan.id], 'a failed rally still has a bounded withdrawal deadline');
        } finally {
            director.stop();
            leader.actor.destructor();
        }
    } finally {
        clan.members = previousMembers;
        population.started = old.started;
        population.requestActivation = old.request;
        life.cachedState = old.cached;
        director.stop();
    }
}

function verifyRemoteSiegeTravel(Travel, actor) {
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    const towns = require('../src/GameServer/World/TownRespawn').towns;
    const teleports = require('../src/GameServer/World/C4GatekeeperTeleports');
    const xyz = point => [point.locX, point.locY, point.locZ];
    const point = ([locX, locY, locZ]) => ({ locX, locY, locZ });
    const dion = profileFor(2);
    const directTeleport = teleports.destination(7080, 25);
    assert(Siege.battlefield(2).active());
    assert(Siege.townTeleportBlocked(actor, directTeleport, 7080), 'Giran cannot teleport straight to Dion in a siege');
    assert.equal(Geo.findPath(...xyz(towns.giran_town), ...xyz(dion.camp), 18000), null);

    const mayTeleport = (point, id) => !Siege.townTeleportBlocked(actor, point, id);
    const hop = Travel.nextHop(dion, 'oren_town', towns.oren_town, dion.camp, mayTeleport, 125, 100000);
    assert.deepEqual(hop, { npcId: 7177, point: teleports.destination(7177, 47) },
        'a clan farther away can take a legal teleport to the start of a walking road');

    for (const castle of CASTLES.filter(castle => Travel.staticRoads(castle.id).length)) {
        const profile = profileFor(castle.id);
        Barriers.setClosed(castle.id, new Set(castle.doors.map(door => door.id)));
        try {
            const origins = Travel.staticRoads(castle.id).map(r => [r.key, r.waypoints]);
            const dionWaypoints = origins.find(([k]) => k === 'dion_town')?.[1] || [];
            if (castle.id === 3) origins.push(['floran_village', [...Travel.floranToDion.waypoints, ...dionWaypoints]]);
            for (const [key, waypoints] of origins) {
                let from = towns[key] || waypoints[0];
                const session = castle.id === 2 && key === 'giran_town'
                    ? { siegeTravel: { hop: { npcId: 7080, point: directTeleport }, gate: {}, until: Infinity } } : {};
                const traveller = { session: actor.session, fetchClanId: () => actor.fetchClanId(), fetchId: () => actor.fetchId(),
                    fetchLocX: () => from.locX, fetchLocY: () => from.locY, fetchLocZ: () => from.locZ,
                    state: { fetchCombats: () => false, fetchTowards: () => false, fetchSeated: () => false },
                    moveTo({ to, exactRouteLeg }) {
                        assert.equal(exactRouteLeg, true);
                        const path = Geo.canWalkStraight(...xyz(from), ...xyz(to)) ? [from, to]
                            : Geo.findPath(...xyz(from), ...xyz(to), 18000);
                        assert(path && distance(path.at(-1), to) < 24,
                            `${castle.name} from ${key}: can walk ${xyz(from)} to ${xyz(to)}`);
                        for (let i = 1; i < path.length; i++) {
                            const start = path[i - 1], end = path[i];
                            const segments = Math.max(1, Math.ceil(distance(start, end) / 50));
                            for (let step = 0; step <= segments; step++) {
                                const current = point(xyz(start).map((value, dim) =>
                                    value + (xyz(end)[dim] - value) * step / segments));
                                assert(!contains(current, castle.castleGrounds), 'the road stays outside the besieged castle');
                            }
                        }
                        from = to;
                    } };
                let remaining = waypoints.length + 3;
                while (Travel.returnToCamp(session, traveller, profile.camp, {}, profile)) {
                    assert(--remaining > 0 && session.siegeMarch, 'the march uses a walking road with a reachable next leg');
                    session.siegeMarch.retryAt = 0;
                }
                assert(distance(from, profile.camp) <= 24, `${castle.name} reaches camp from ${key}`);
            }
        } finally {
            // Dion was already active for the Giran closure regression.
            if (castle.id !== 2) Barriers.setClosed(castle.id, new Set());
        }
    }
}

function verifySealHallFormation(castle, center, from = center) {
    const movement = require('../src/GameServer/Siege/BotSiegeMovement');
    const siege = { definition: castle };
    const wanted = { locX: center.locX + 240, locY: center.locY, locZ: center.locZ };
    const formation = {};
    const members = Array.from({ length: 35 }, () => ({}));
    const posts = members.map(member => movement.fieldPost(formation, member, center, wanted, siege));
    for (const [index, post] of posts.entries()) {
        assert(post && distance(post, center) >= 48 && contains(post, siege.definition.battlefield));
        assert(posts.slice(0, index).every(other => distance(post, other) >= 48));
        assert.equal(movement.fieldPost(formation, members[index], center, wanted, siege), post, 'an idle fighter keeps its post');
        const xyz = p => [p.locX, p.locY, p.locZ];
        assert(Geo.findPath(...xyz(from), ...xyz(post), 18000)?.length, castle.name + ' has a route from the dais to each post');
    }
}

function verifyBotProfiles() {
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    const { allowsStep, gateLane } = require('../src/GameServer/Siege/BotSiegeMovement');
    const { nearbyFiringPositions } = require('../src/GameServer/Siege/BotSiegeTargets');
    const party = { botSiegeParty: Array.from({ length: 9 }, (_, index) => index + 1) };
    const xyz = point => [point.locX, point.locY, point.locZ];
    for (const castle of CASTLES) {
        const profile = profileFor(castle.id);
        assert(profile, `${castle.name} has a bot assault profile`);
        assert(contains(profile.camp, castle.battlefield) && !contains(profile.camp, castle.noHeadquarters || castle.castleGrounds));
        try {
            for (const approach of profile.approaches) {
                assert(castle.doors.some(door => door.id === approach.door && !door.interior && !door.invulnerable));
                const closed = new Set(castle.doors.map(door => door.id));
                Barriers.setClosed(castle.id, closed);
                let from = profile.camp;
                const leg = to => {
                    if (!to) return;
                    assert(Geo.canWalkStraight(...xyz(from), ...xyz(to)) ||
                        Geo.findPath(...xyz(from), ...xyz(to), profile.pathMaxNodes || 18000),
                    `${castle.name} route from ${xyz(from)} to ${xyz(to)}`);
                    from = to;
                };
                for (const waypoint of approach.via || []) {
                    assert(!contains(waypoint, castle.castleGrounds), `${castle.name} approach stays outside the castle`);
                    leg(waypoint);
                }
                if (approach.golem && approach.golemDeploy) {
                    // Geodata alone may accept a diagonal through the closed courtyard.
                    let before = profile.camp;
                    for (const next of [...(approach.via || []), approach.golemDeploy]) {
                        const path = Geo.findPath(...xyz(before), ...xyz(next), 18000);
                        assert(path?.length && distance(path.at(-1), next) < 32, `${castle.name} side approach reaches deployment`);
                        for (const point of path) {
                            const count = Math.ceil(distance(before, point) / 16);
                            for (let i = 1; i <= count; i++) {
                                const cell = Object.fromEntries(['locX', 'locY', 'locZ'].map(axis =>
                                    [axis, before[axis] + (point[axis] - before[axis]) * i / count]));
                                assert(!contains(cell, castle.castleGrounds), `${castle.name} side approach crosses closed grounds`);
                            }
                            before = point;
                        }
                    }
                }
                leg(approach.bridgeEntry);
                leg(approach.outside);
                leg(approach.strike);
                closed.delete(approach.door);
                Barriers.setClosed(castle.id, closed);
                if (allowsStep(approach.outside, approach.inside)) {
                    for (const id of party.botSiegeParty) {
                        const lane = gateLane(party, { fetchId: () => id }, approach, profile.heading);
                        assert(allowsStep(lane.outside, lane.inside), `${castle.name} slot ${id} keeps a direct crossing through the breach`);
                    }
                }
                if (castle.id === 1 && approach === profile.approaches[0]) {
                    const siege = { definition: castle };
                    const outside = { locX: -18416, locY: 113075, locZ: -2768 };
                    const inside = { ...outside, locY: 113052 };
                    const posts = nearbyFiringPositions(siege, party, outside, now);
                    assert(posts.length && posts.every(point => !contains(point, castle.castleGrounds)));
                    assert.equal(nearbyFiringPositions(siege, party, outside, now + 1), posts);
                    const courtyard = nearbyFiringPositions(siege, party, inside, now + 2);
                    assert(courtyard.length && courtyard.every(point => contains(point, castle.castleGrounds)),
                        'crossing the gate refreshes firing positions even within one geodata search radius');
                    Barriers.setClosed(castle.id, new Set([...closed, approach.door]));
                    assert.notEqual(nearbyFiringPositions(siege, party, inside, now + 3), courtyard,
                        'a barrier change invalidates firing positions while the shooter stands still');
                    Barriers.setClosed(castle.id, closed);
                }
                leg(approach.inside);
                const steps = approach.steps || profile.steps;
                const seals = [];
                for (const step of steps) {
                    leg(step.entry);
                    leg(step.zone?.point || step.tower?.point || step.gate?.strike || step.gate?.outside || step.seal);
                    if (step.gate) {
                        assert(closed.delete(step.gate.door));
                        Barriers.setClosed(castle.id, closed);
                        leg(step.gate.inside);
                    }
                    if (step.seal) {
                        const artifact = castle.artifacts.find(a => a.npcId === (step.artifact || castle.artifacts[0].npcId));
                        assert(artifact && distance(step.seal, artifact.position) <= 120);
                        assert(Geo.hasLineOfSight(...xyz(step.seal), ...xyz(artifact.position)), `${castle.name} seal is castable`);
                        seals.push(artifact.npcId);
                    }
                }
                assert.deepEqual(seals.sort(), castle.artifacts.map(artifact => artifact.npcId).sort());
            }
        } finally {
            Barriers.setClosed(castle.id, new Set());
        }
    }
}

function siegeRoster(leaderId, accountName, grades, level = 65) {
    const classes = [5, 57, 57, 30, 17, 21, 34, 46, 33, 43, 9, 9, 12, 12, 40, 40, 17, 9,
        33, 16, 2, 46, 5, 2, 34, 17, 46, 5, 30, 17, 9, 12, 21, 33, 2, 46, 43, 12, 9, 17];
    const kits = { b: [79, 2376, 2379, 2415, 5714, 5730], c: [135, 356, 2414, 2462, 2438] };
    const { skillsFor } = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const loc = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(GLUDIO.id).camp;
    return grades.map((grade, index) => {
        const classId = classes[index];
        const characterId = index ? 2000100 + index : leaderId;
        const inventory = Object.fromEntries(kits[grade].map(selfId => {
            const item = Data.items.find(row => row.selfId === selfId);
            return [selfId, { selfId, amount: 1, equipped: true, slot: item.etc.slot }];
        }));
        return { characterId, classId, level, accountName, inventory, loc,
            stats: { classId, coldCombat: { skills: skillsFor({ classId, level }) } } };
    });
}

function verifySiegeReadiness(leaderId, accountName) {
    const { planRoster, requiredStrength, memberStrength } = require('../src/GameServer/Siege/BotSiegeReadiness');
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    const [, dion, giran, , aden] = CASTLES;
    const mixed = [...Array(12).fill('b'), ...Array(15).fill('c')];
    const clan = siegeRoster(leaderId, accountName, mixed);
    const fullB = siegeRoster(leaderId, accountName, Array(27).fill('b'));
    const fullMixed = siegeRoster(leaderId, accountName, [...mixed, ...Array(6).fill('b'), ...Array(7).fill('c')]);
    const veterans = siegeRoster(leaderId, accountName, mixed, 74);
    assert(planRoster(GLUDIO, clan, leaderId), 'the measured mixed level-65 clan qualifies for Gludio');
    assert(planRoster(GLUDIO, siegeRoster(leaderId, accountName, mixed, 64), leaderId),
        'a clan close to the measured strength can register and prepare');
    assert.equal(planRoster(dion, clan, leaderId), null, 'the slow and costly level-65 mixed Dion assault is below the enrollment margin');
    assert(planRoster(dion, fullB, leaderId), 'three full B parties qualify for Dion at level 65');
    assert(planRoster(dion, fullMixed, leaderId), 'a full mixed clan qualifies for Dion at level 65');
    assert(planRoster(dion, veterans, leaderId), 'the same equipment qualifies for Dion at level 74');
    assert.equal(planRoster(GLUDIO, siegeRoster(leaderId, accountName, mixed, 61), leaderId), null);
    assert(memberStrength({ ...fullB[0], level: 64 }) > memberStrength(clan.at(-1)), '65 is a reference, not a per-fighter cutoff');
    const recruit = { ...clan.at(-1), level: 64 };
    const otherRecruit = { ...recruit, characterId: 2000301 };
    const withRecruits = planRoster(GLUDIO, [...clan.slice(0, -1), recruit, otherRecruit], leaderId);
    assert(withRecruits?.parties.flat().includes(otherRecruit.characterId));
    assert.equal(withRecruits.reinforcements.length, 0, 'recruits whose strength is needed must be supplied');
    const naked = fullB.map(member => ({ ...member, inventory: {} }));
    assert.equal(planRoster(GLUDIO, naked, leaderId), null, 'headcount and level cannot substitute for equipment');

    const templateSkills = invoke('GameServer/Bot/Population/ColdCombatProfile').skillsFor;
    const classes = [5, 43, 43, 43, 17, 17, 17, ...Array(10).fill(9), ...Array(10).fill(12)];
    const manual = fullB.map((member, i) => {
        const classId = classes[i];
        return { ...member, classId, stats: { classId, coldCombat: { skills: templateSkills({ classId, level: member.level }) } } };
    });
    assert.equal(planRoster(dion, manual, leaderId), null, 'one melee cannot hand-breach the outer gate before the siege ends');
    assert.equal(planRoster(dion, manual, leaderId, 180 * 60000), null, 'the estimate also includes the inner gate and the seal');
    assert(planRoster(dion, manual, leaderId, 270 * 60000), 'the same roster fits the longer configured window');

    const readyForAden = siegeRoster(leaderId, accountName, Array(27).fill('b'), 74);
    assert(planRoster(aden, readyForAden, leaderId));
    for (const member of readyForAden) {
        member.stats.coldCombat.skills = member.stats.coldCombat.skills.filter(skill => ![13, 299].includes(skill.selfId));
    }
    assert.equal(planRoster(aden, readyForAden, leaderId), null, 'the mandatory Aden wall requires a siege engineer');
    assert(CASTLES.every(castle => Number.isFinite(requiredStrength(castle)) && requiredStrength(castle) > 0));
    assert(requiredStrength(aden) > requiredStrength(dion), 'higher-level guards near the route increase the estimate');
    const point = profileFor(giran.id).approaches[0].outside;
    const guard = [1000000, giran.guards[0][1], point.locX, point.locY, point.locZ];
    assert(requiredStrength({ ...giran, guards: [...giran.guards, guard] }) > requiredStrength(giran));
    guard[2] += 10000;
    assert.equal(requiredStrength({ ...giran, guards: [...giran.guards, guard] }), requiredStrength(giran),
        'a guard away from the approach and seal does not change the estimate');
}

async function verifySiegeDiplomacy(store, clans) {
    const { CastleSiege } = require('../src/GameServer/Siege/CastleSiege');
    const Director = require('../src/GameServer/Siege/BotSiege');
    const rules = require('../src/GameServer/Siege/Rules');
    const social = require('../src/GameServer/Clan/ClanSocialPolicy');
    const clan = { id: 81, name: 'Diplomacy', leaderId: 2000100, level: 4, allyId: 19 };
    const strong = siegeRoster(clan.leaderId, 'bot_pop_diplomacy', Array(36).fill('b'));
    const small = siegeRoster(clan.leaderId, 'bot_pop_diplomacy', [...Array(12).fill('b'), ...Array(15).fill('c')]);
    const enemy = 82, neutral = 83, friend = 84;
    for (const id of [clan.id, enemy, neutral, friend]) {
        const entry = id === clan.id ? clan : { id, name: 'Lord' + id, leaderId: id, members: [] };
        clans.set(id, entry);
        await Database.execute(['INSERT INTO clans(id, name, leaderId, level) VALUES (?, ?, ?, 4)', [id, entry.name, entry.leaderId]]);
    }
    await Database.execute(["INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt) VALUES (?,'autonomous',0,0)", [clan.id]]);
    const snapshot = social.empty(clan.id);
    for (const [id, trust, hostility] of [[enemy, 0, 40], [friend, 20, 0]]) {
        snapshot.relations.push({ kind: 'clan', targetId: id, trust, hostility, fear: 0, familiarity: 1,
            at: now, halfLife: social.DAY * 7, evidence: [], reasons: [] });
    }
    await Database.execute(['INSERT INTO clan_social_memory VALUES (?, ?, ?)', [clan.id, JSON.stringify(snapshot), now]]);
    const castles = [];
    const services = { castleFor: () => 0, botSiegeTargets: () => castles,
        botAttackFor: id => castles.find(s => s.state.botAttacks?.[id]) };
    const startsAt = now + 120000;
    for (const definition of CASTLES.slice(0, 2)) {
        store.saveCastleSiege(definition.id, { startsAt, endsAt: startsAt + 7200000, owner: 0, battle: null, registrations: {} });
        castles.push(new CastleSiege(definition, World, store, rules.settings(config, definition), () => now, services));
    }
    const [gludio, dion] = castles;
    const director = new Director(gludio);
    async function choose(owners, roster, expected) {
        clan.members = roster.map(s => ({ id: s.characterId }));
        castles.forEach((s, i) => s.revise(next => { next.owner = owners[i]; next.registrations = {}; next.botAttacks = {}; }));
        await director.select(now, { cachedState: id => roster.find(m => m.characterId === id) });
        assert.deepEqual(castles.filter(s => s.state.registrations[clan.id] === 'attacker').map(s => s.definition.id),
            expected ? [expected.definition.id] : []);
    }
    await choose([enemy, 0], strong, dion);
    await choose([enemy, 0], small, gludio);
    await choose([neutral, enemy], strong, dion);
    await choose([friend, neutral], strong, dion);
    await choose([friend, friend], strong, null);
    await Database.execute(['INSERT INTO clan_war_declarations VALUES (?, ?, 1, 1, ?, ?)', [neutral, clan.id, now, now]]);
    await choose([enemy, neutral], strong, dion);
    clans.get(neutral).allyId = clan.allyId;
    await choose([friend, neutral], strong, null);
    await choose([enemy, friend], strong, gludio);
    const relation = (from, to) => store.castleSiegeDiplomacy(from).relations.find(r => r.targetId === to);
    assert.equal(relation(enemy, clan.id), undefined, 'registering alone causes no grievance');
    gludio.revise(next => { next.battle = rules.freshBattle(enemy); });
    let hp = 100;
    const tower = { siegeType: 'tower', siegeKey: 1, fetchHp: () => hp, setHp: value => { hp = value; }, broadcastVitals: NOOP };
    gludio.hitStructure(tower, 1, clan.id);
    assert.equal(relation(enemy, clan.id).hostility, 24);
    assert.equal(relation(clan.id, enemy).hostility, 52);
    const restarted = new CastleSiege(gludio.definition, World, store, gludio.config, () => now, services);
    restarted.hitStructure(tower, 1, clan.id);
    assert.equal(relation(enemy, clan.id).hostility, 24, 'a second hit after reload remains the same assault');
    assert.equal(relation(clan.id, enemy).hostility, 52);
    restarted.revise(next => { next.owner = clan.id; next.battle.formerOwners.push(enemy); });
    restarted.hitStructure(tower, 1, enemy);
    assert.equal(relation(clan.id, enemy).hostility, 76, 'a counterattack is against the new owner');
    assert.equal(relation(enemy, clan.id).hostility, 36);
    for (const id of [clan.id, enemy, neutral, friend]) clans.delete(id);
    console.log('Bot siege diplomacy, castle selection and persisted assault hostility passed');
}

async function verifySiegeTargetSpreading(store, clans) {
    const { CastleSiege } = require('../src/GameServer/Siege/CastleSiege');
    const Director = require('../src/GameServer/Siege/BotSiege');
    const rules = require('../src/GameServer/Siege/Rules');
    const makeMembers = (baseId, grades, level = 68) => siegeRoster(baseId, `bot_headless_${baseId}`, grades, level)
        .map((member, index) => ({ ...member, characterId: baseId + index }));
    const strongGrades = Array(36).fill('b');
    const gludioOnlyGrades = [...Array(12).fill('b'), ...Array(15).fill('c')];
    const clanSpecs = [
        { id: 9101, name: 'headless-clan-1', baseId: 2101000, grades: strongGrades, level: 68 },
        { id: 9102, name: 'headless-clan-2', baseId: 2102000, grades: strongGrades, level: 68 },
        { id: 9103, name: 'headless-clan-3', baseId: 2103000, grades: strongGrades, level: 68 },
        { id: 9104, name: 'headless-clan-4', baseId: 2104000, grades: strongGrades, level: 68 },
        { id: 9105, name: 'headless-clan-weak', baseId: 2105000, grades: gludioOnlyGrades, level: 65 }
    ];
    const enemyA = 9111;
    const enemyB = 9112;
    const allIds = [...clanSpecs.map(spec => spec.id), enemyA, enemyB];
    const states = new Map();
    const createdClans = new Map();
    for (const spec of clanSpecs) {
        const members = makeMembers(spec.baseId, spec.grades, spec.level);
        for (const member of members) states.set(member.characterId, member);
        const clan = { id: spec.id, name: spec.name, leaderId: spec.baseId, level: 4, allyId: 0,
            dissolvingExpiryTime: 0, members: members.map(member => ({ id: member.characterId })) };
        createdClans.set(spec.id, clan);
    }
    const castles = [];
    const services = { castleFor: () => 0, botSiegeTargets: () => castles,
        botAttackFor: id => castles.find(s => s.state.botAttacks?.[id]) };
    const startsAt = now + 120000;
    for (const definition of CASTLES.slice(0, 2)) {
        store.saveCastleSiege(definition.id, { startsAt, endsAt: startsAt + 7200000, owner: 0, battle: null, registrations: {} });
        castles.push(new CastleSiege(definition, World, store, rules.settings(config, definition), () => now, services));
    }
    const [gludio, dion] = castles;
    const director = new Director(gludio);
    const life = { cachedState: id => states.get(id) };
    const setActiveClans = (ids) => {
        for (const spec of clanSpecs) clans.delete(spec.id);
        for (const id of ids) clans.set(id, createdClans.get(id));
    };
    try {
        for (const id of allIds) {
            const entry = createdClans.get(id) || { id, name: `headless-lord-${id}`, leaderId: id, level: 4, allyId: 0, members: [] };
            if (!createdClans.has(id)) clans.set(id, entry);
            await Database.execute(['INSERT INTO clans(id, name, leaderId, level) VALUES (?, ?, ?, 4)', [id, entry.name, entry.leaderId]]);
        }
        for (const spec of clanSpecs) {
            await Database.execute(["INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt) VALUES (?,'autonomous',0,0)", [spec.id]]);
        }

        // Positive control + spread across unclaimed castles: 4 equally strong clans distribute 2/2 across Gludio and Dion.
        setActiveClans([9101, 9102, 9103, 9104]);
        await director.select(now, life);
        assert.equal(gludio.state.registrations[9101], 'attacker', 'first ready clan enlists on unclaimed Gludio');
        assert.equal(dion.state.registrations[9101], undefined);

        await director.select(now, life);
        assert.equal(dion.state.registrations[9102], 'attacker', 'second ready clan spreads to uncontested unclaimed Dion');
        assert.equal(gludio.state.registrations[9102], undefined);

        await director.select(now, life);
        await director.select(now, life);
        assert.equal(gludio.state.registrations[9103], 'attacker', 'third ready clan takes Gludio once both castles have 1 attacker');
        assert.equal(dion.state.registrations[9104], 'attacker', 'fourth ready clan balances Dion to 2 attackers');

        // Strength fallback: a clan eligible only for Gludio still enlists on contested Gludio when uncontested Dion is too strong.
        gludio.revise(next => { next.owner = 0; next.registrations = { 9101: 'attacker' }; next.botAttacks = {}; });
        dion.revise(next => { next.owner = 0; next.registrations = {}; next.botAttacks = {}; });
        setActiveClans([9105]);
        await director.select(now, life);
        assert.equal(gludio.state.registrations[9105], 'attacker', 'weaker clan falls back to already-contested Gludio when Dion is out of reach');
        assert.equal(dion.state.registrations[9105], undefined);

        // Diplomacy priority dominates attacker count: unclaimed Gludio with 2 attackers still outranks 0-attacker war castle Dion.
        await Database.execute(['INSERT INTO clan_war_declarations VALUES (?, ?, 1, 1, ?, ?)', [enemyA, 9101, now, now]]);
        await Database.execute(['INSERT INTO clan_war_declarations VALUES (?, ?, 1, 1, ?, ?)', [enemyB, 9101, now, now]]);
        gludio.revise(next => { next.owner = 0; next.registrations = { 9102: 'attacker', 9103: 'attacker' }; next.botAttacks = {}; });
        dion.revise(next => { next.owner = enemyA; next.registrations = {}; next.botAttacks = {}; });
        setActiveClans([9101]);
        await director.select(now, life);
        assert.equal(gludio.state.registrations[9101], 'attacker', 'unclaimed castle outranks an owned war target even with more existing attackers');
        assert.equal(dion.state.registrations[9101], undefined);

        // Same diplomacy tier tie-breaker ignores defender and pending entries when counting attackers.
        gludio.revise(next => { next.owner = enemyA; next.registrations = { 9102: 'attacker' }; next.botAttacks = {}; });
        dion.revise(next => {
            next.owner = enemyB;
            next.registrations = { 9103: 'defender', 9104: 'defender', 9105: 'pending' };
            next.botAttacks = {};
        });
        await director.select(now, life);
        assert.equal(dion.state.registrations[9101], 'attacker', 'within the same diplomacy tier, fewest attackers wins and defenders/pending are excluded');
        assert.equal(gludio.state.registrations[9101], undefined);
        console.log('Bot siege target spreading across castles and diplomacy tie-breaker passed');
    } finally {
        for (const id of allIds) clans.delete(id);
        await Database.execute(['DELETE FROM clan_war_declarations WHERE fromClanId IN (?, ?)', [enemyA, enemyB]]);
        await Database.execute(['DELETE FROM clan_simulation_clans WHERE clanId IN (?, ?, ?, ?, ?)', clanSpecs.map(s => s.id)]);
        await Database.execute(['DELETE FROM clans WHERE id IN (?, ?, ?, ?, ?, ?, ?)', allIds]);
    }
}

function verifyPostRestartOverwhelmedProtection() {
    const Assault = require('../src/GameServer/Siege/BotAssault');
    const Travel = require('../src/GameServer/Siege/BotSiegeTravel');
    const insideLoc = { locX: -13692, locY: 116611, locZ: -3216 };
    const outsideLoc = { locX: -46932, locY: 140883, locZ: -2936 };
    const makeActor = (id, loc) => ({
        fetchId: () => id,
        fetchLocX: () => loc.locX,
        fetchLocY: () => loc.locY,
        fetchLocZ: () => loc.locZ,
        isDead: () => false
    });
    const makeSiege = (clanId, memberIds, flagHp) => {
        const withdrawn = [];
        const siege = {
            definition: GLUDIO,
            flagReinforcements: new Set(),
            doors: new Map(),
            guards: new Map(),
            objects: new Set(),
            artifacts: new Set(),
            summons: new Set(),
            active: () => true,
            state: {
                owner: 0,
                registrations: { [clanId]: 'attacker' },
                battle: {
                    flags: { [clanId]: { position: insideLoc, hp: flagHp } },
                    doors: {},
                    towers: {},
                    seals: {}
                },
                botAttacks: {
                    [clanId]: {
                        clanId,
                        leaderId: memberIds[0],
                        memberIds,
                        parties: [memberIds],
                        engineers: [],
                        reserve: []
                    }
                }
            },
            withdrawBots(id) { withdrawn.push(id); },
            dismissBotSiegeSummons() {}
        };
        return { siege, withdrawn };
    };

    const clanId = 920001;
    const nineIds = Array.from({ length: 9 }, (_, i) => 920101 + i);
    const twentySixIds = Array.from({ length: 26 }, (_, i) => 920201 + i);
    const origRegistered = World.registeredActorById;
    try {
        // Positive control: live hot roster wiped outside battlefield with 0 flag HP withdraws after 60s.
        const hotOutside = new Map(nineIds.map(id => [id, {
            actor: makeActor(id, outsideLoc),
            session: { botSiegeParty: nineIds, siegeRally: { startedAt: 1_000_000, arrived: true } }
        }]));
        World.registeredActorById = id => hotOutside.get(id) || null;
        const ctrl = makeSiege(clanId, nineIds, 0);
        const ctrlProgress = { assemblyStartedAt: 1_000_000 };
        Assault.stage(ctrl.siege, 1_500_000, ctrlProgress, clanId);
        assert.deepEqual(ctrl.withdrawn, [], 'positive control: does not withdraw before 60s elapse');
        Assault.stage(ctrl.siege, 1_560_000, ctrlProgress, clanId);
        assert.deepEqual(ctrl.withdrawn, [clanId], 'positive control: live hot roster wiped outside battlefield for 60s withdraws');

        // Post-restart all-cold roster: must NOT withdraw 60s after restart while bots re-activate.
        World.registeredActorById = () => null;
        const cold = makeSiege(clanId, nineIds, 0);
        const coldProgress = { assemblyStartedAt: 2_000_000 };
        Assault.stage(cold.siege, 2_001_000, coldProgress, clanId);
        Assault.stage(cold.siege, 2_062_000, coldProgress, clanId);
        Assault.stage(cold.siege, 2_000_000 + Travel.rallyTravelLimitMs - 1000, coldProgress, clanId);
        assert.deepEqual(cold.withdrawn, [], 'cold/re-activating roster is protected throughout post-restart grace');
        assert.equal(coldProgress.overwhelmedAt, null);

        // Bounded expiry: permanently cold roster still withdraws once post-restart grace + 60s elapse.
        Assault.stage(cold.siege, 2_000_000 + Travel.rallyTravelLimitMs, coldProgress, clanId);
        assert.deepEqual(cold.withdrawn, [], 'expiry starts the 60s overwhelmed timer rather than withdrawing immediately');
        Assault.stage(cold.siege, 2_000_000 + Travel.rallyTravelLimitMs + 60_000, coldProgress, clanId);
        assert.deepEqual(cold.withdrawn, [clanId], 'permanently cold roster withdraws after grace plus 60s');

        // Mixed hot+cold roster: 1 early member in town while 25 remain cold must NOT withdraw.
        const earlyTown = new Map([[twentySixIds[0], {
            actor: makeActor(twentySixIds[0], outsideLoc),
            session: { botSiegeParty: twentySixIds }
        }]]);
        World.registeredActorById = id => earlyTown.get(id) || null;
        const mixed = makeSiege(clanId, twentySixIds, 0);
        const mixedProgress = { assemblyStartedAt: 2_000_000 };
        Assault.stage(mixed.siege, 2_001_000, mixedProgress, clanId);
        Assault.stage(mixed.siege, 2_062_000, mixedProgress, clanId);
        assert.deepEqual(mixed.withdrawn, [], 'single early town-activated member does not trigger withdrawal while 25 remain cold');

        // Hot-in-background-party awaiting siege recall after restart is also protected during grace.
        const bgRecall = new Map(nineIds.map(id => [id, {
            actor: makeActor(id, outsideLoc),
            session: { hotBackgroundPartyId: 42 }
        }]));
        World.registeredActorById = id => bgRecall.get(id) || null;
        const recall = makeSiege(clanId, nineIds, 0);
        const recallProgress = { assemblyStartedAt: 2_000_000 };
        Assault.stage(recall.siege, 2_001_000, recallProgress, clanId);
        Assault.stage(recall.siege, 2_062_000, recallProgress, clanId);
        assert.deepEqual(recall.withdrawn, [], 'background-party members awaiting siege recall are protected during grace');

        // Rallying hot roster after restart: protected while rallying, then withdraws normally once arrived and wiped.
        const rallies = new Map(nineIds.map(id => [id, { startedAt: 2_005_000 }]));
        const rallying = new Map(nineIds.map(id => [id, {
            actor: makeActor(id, outsideLoc),
            session: { botSiegeParty: nineIds, siegeRally: rallies.get(id) }
        }]));
        World.registeredActorById = id => rallying.get(id) || null;
        const activeRally = makeSiege(clanId, nineIds, 0);
        const rallyProgress = { assemblyStartedAt: 2_000_000 };
        Assault.stage(activeRally.siege, 2_006_000, rallyProgress, clanId);
        Assault.stage(activeRally.siege, 2_067_000, rallyProgress, clanId);
        assert.deepEqual(activeRally.withdrawn, [], 'post-restart rallying roster is not withdrawn before arriving');

        for (const rally of rallies.values()) rally.arrived = true;
        Assault.stage(activeRally.siege, 2_120_000, rallyProgress, clanId);
        assert.deepEqual(activeRally.withdrawn, [], 'wipe after rally arrival starts 60s timer');
        Assault.stage(activeRally.siege, 2_180_000, rallyProgress, clanId);
        assert.deepEqual(activeRally.withdrawn, [clanId], 'once arrived and wiped outside battlefield, clan withdraws after 60s');

        // Stalled rallying roster that never arrives still withdraws after rallyTravelLimitMs + 60s.
        for (const rally of rallies.values()) delete rally.arrived;
        const stalled = makeSiege(clanId, nineIds, 0);
        const stalledProgress = { assemblyStartedAt: 2_000_000 };
        Assault.stage(stalled.siege, 2_005_000 + Travel.rallyTravelLimitMs, stalledProgress, clanId);
        assert.deepEqual(stalled.withdrawn, [], 'stalled rally begins 60s withdrawal countdown at rallyTravelLimitMs');
        Assault.stage(stalled.siege, 2_005_000 + Travel.rallyTravelLimitMs + 60_000, stalledProgress, clanId);
        assert.deepEqual(stalled.withdrawn, [clanId], 'stalled rallying roster withdraws after rallyTravelLimitMs plus 60s');

        // Negative control: intact flag (hp > 0) never withdraws even past grace.
        const intact = makeSiege(clanId, nineIds, 5000);
        const intactProgress = { assemblyStartedAt: 2_000_000 };
        Assault.stage(intact.siege, 2_000_000 + Travel.rallyTravelLimitMs, intactProgress, clanId);
        Assault.stage(intact.siege, 2_000_000 + Travel.rallyTravelLimitMs + 60_000, intactProgress, clanId);
        assert.deepEqual(intact.withdrawn, [], 'intact HQ flag never triggers overwhelmed withdrawal');
        console.log('Bot siege post-restart cold/rallying roster withdrawal protection passed');
    } finally {
        World.registeredActorById = origRegistered;
    }
}

async function verifyBotAttack(store, clans) {
    const { overwhelmed, supplyList, selectApproach, formPartyPlan } = require('../src/GameServer/Siege/BotAttackPlan');
    const gludio = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(GLUDIO.id);
    const Assault = require('../src/GameServer/Siege/BotAssault');
    const Director = require('../src/GameServer/Siege/BotSiege');
    const Travel = require('../src/GameServer/Siege/BotSiegeTravel');
    const Skills = require('../src/GameServer/Siege/Skills');
    const Effects = invoke('GameServer/Skills/C4SkillEffects');
    const writes = invoke('GameServer/Persistence/CharacterWriteQueue');
    await verifySiegePurchase(Director, supplyList);
    const account = 'bot_pop_siege_captain';
    await Database.createAccount(account, 'fixture');
    const { insertId: captainId } = await Database.createCharacter(account, {
        name: 'SiegeCaptain', race: 4, classId: 57, maxHp: 2000, maxMp: 2000, sex: 0, face: 0, hair: 0, hairColor: 0,
        ...gludio.camp
    });
    for (const [selfId, amount] of [[2131, 440], [1459, 300]]) {
        await Database.execute(['INSERT INTO items(characterId,selfId,name,amount) VALUES (?,?,?,?)',
            [captainId, selfId, 'Siege supply', amount]]);
    }
    const start = now + 120000;
    store.saveCastleSiege(1, { startsAt: start, endsAt: start + 7200000, owner: 0, registrations: {}, battle: null });
    store.saveCastleSiege(2, { startsAt: start, endsAt: start + 7200000, owner: 0, registrations: {}, battle: null });
    Siege.start(World, store, config, () => now);
    const captain = player(captainId, 3, gludio.camp, account, await Database.fetchItems(captainId));
    const other = player(2000020, 3, gludio.camp, 'bot_siege_not_enlisted');
    const engineer = player(2000021, 3, gludio.camp, 'bot_siege_reserve');
    captain.botSiegeCastleId = engineer.botSiegeCastleId = GLUDIO.id;
    const leader = captain.actor;
    const party = [captainId];
    const clan = { id: 3, leaderId: captainId, level: 4, name: 'Expedition', members: [{ id: captainId }] };
    clans.set(clan.id, clan);
    const siege = Siege.battlefield(1);
    const oldRegistered = World.registeredActorById;
    World.registeredActorById = id => {
        const session = [captain, engineer].find(candidate => candidate.actor.fetchId() === id);
        return session ? { session, actor: session.actor } : null;
    };
    try {
        assert.equal(Skills.find(leader, 247), undefined);
        const director = new Director(siege, clan.id);
        verifySiegeReadiness(captainId, account);
        const templateSkills = invoke('GameServer/Bot/Population/ColdCombatProfile').skillsFor;
        const roster = siegeRoster(captainId, account, [...Array(12).fill('b'), ...Array(15).fill('c')]).map((member, index) => {
            if (index < 3) return member;
            const classId = index < 6 ? 43 : 46;
            return { ...member, classId, stats: { classId, coldCombat: { skills: templateSkills({ classId, level: member.level }) } } };
        });
        for (const member of roster) {
            for (const { id, count } of supplyList(member, captainId, [2000101, 2000102])) {
                member.inventory[id] = { selfId: id, amount: count };
            }
        }
        const reinforcements = Array.from({ length: 13 }, (_, i) => {
            const characterId = 2000200 + i;
            return { characterId, classId: 0, level: 20, accountName: account, inventory: {}, loc: gludio.camp };
        });
        clan.members = roster.map(member => ({ id: member.characterId }));
        await Database.execute(['INSERT INTO clans(id, name, leaderId, level) VALUES (3, ?, ?, 4)', [clan.name, captainId]]);
        await Database.execute(['UPDATE characters SET clanId = 3 WHERE id = ?', [captainId]]);
        await Database.execute(["INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt) VALUES (3,'autonomous',0,0)"]);
        await verifySiegeActivation(Director, roster[0], clan, siege);
        const rangedRoster = [9, 9, 9, 12, 12, 12, 12, 17, 43].map((classId, index) => ({
            ...roster[index], classId, stats: { classId, coldCombat: { skills: templateSkills({ classId, level: 74 }) } }
        }));
        assert.equal(formPartyPlan(rangedRoster, captainId).parties.length, 1, 'the ranged roster has valid party support');
        clan.members = rangedRoster.map(member => ({ id: member.characterId }));
        await director.select(now, { cachedState: id => rangedRoster.find(member => member.characterId === id) });
        assert.equal(siege.state.botAttacks?.[clan.id], undefined, 'a ranged-only clan without a golem cannot register');
        const entireClan = [...roster, ...reinforcements];
        const weakerSupport = entireClan.map((member, index) => {
            if (![4, 5].includes(index)) return member;
            const level = 57;
            const { classId } = member;
            return { ...member, level, stats: { classId, coldCombat: { skills: templateSkills({ classId, level }) } } };
        });
        const supported = formPartyPlan(weakerSupport, captainId, [2000101, 2000102],
            [2000104, 2000105, ...reinforcements.map(member => member.characterId)]);
        assert.deepEqual(supported.parties.map(group => group.length), [9, 9, 9, 9, 4],
            'available support spells remain useful on weaker recruits');
        const planRoster = require('../src/GameServer/Siege/BotSiegeReadiness').planRoster;
        for (const level of [58, 59]) {
            const improved = reinforcements.map(member => ({ ...roster[7], characterId: member.characterId,
                classId: 46, level, stats: { classId: 46, coldCombat: { skills: templateSkills({ classId: 46, level }) } } }));
            const plan = planRoster(GLUDIO, [...roster, ...improved], captainId);
            assert.equal(new Set(plan?.parties.flat()).size, 40, 'leveling up the extra fighters preserves enrollment and their party slots');
            assert.deepEqual(new Set(plan.reinforcements), new Set(improved.map(member => member.characterId)),
                'the stronger overflow still joins with whatever combat supplies it has');
        }
        clan.members = entireClan.map(member => ({ id: member.characterId }));
        const towns = require('../src/GameServer/World/TownRespawn').towns;
        const remote = reinforcements[0];
        remote.loc = towns.ti_village;
        const gearBuyer = entireClan[0];
        const inventory = gearBuyer.inventory;
        gearBuyer.inventory = { ...inventory };
        delete gearBuyer.inventory[2131];
        const available = { cachedState: id => entireClan.find(member => member.characterId === id) };
        const market = invoke('GameServer/Bot/Economy/ColdMarketService');
        const routeGuard = mock.method(Travel, 'transportNeeds', () => assert.fail('registration must not plan routes'));
        const supplyGuard = mock.method(market, 'planPurchase', () => assert.fail('registration must not quote supplies'));
        try {
            await director.select(now, available);
        } finally {
            routeGuard.mock.restore();
            supplyGuard.mock.restore();
            gearBuyer.inventory = inventory;
        }
        assert.equal(siege.state.registrations[clan.id], 'attacker');
        assert.deepEqual(siege.state.botAttacks[clan.id].camp, gludio.camp, 'the default field camp permits enrollment');
        const rivalClan = { id: 6900001, leaderId: 2100001, level: 4 };
        const noAlternativeCamp = mock.method(siege, 'findBotCamp', () => null);
        try {
            assert.equal(siege.enlistBots(rivalClan, [rivalClan.leaderId], [[rivalClan.leaderId]], []), false);
            assert.equal(siege.state.registrations[rivalClan.id], undefined, 'no rival can share the first clan camp');
        } finally {
            noAlternativeCamp.mock.restore();
        }
        assert.equal(Siege.battlefield(2).enlistBots(clan, party, [party], party), false,
            'an autonomous clan cannot be recruited by two castle directors');
        const [main] = siege.state.botAttacks[clan.id].parties;
        assert.equal(main[0], captainId);
        assert(main.includes(2000101), 'both siege engineers belong to the escort');
        assert(main.includes(2000102));
        assert.deepEqual(siege.state.botAttacks[clan.id].parties.map(group => group.length), [9, 9, 9, 9, 4]);
        assert.equal(new Set(siege.state.botAttacks[clan.id].parties.flat()).size, 40);
        assert.deepEqual(siege.state.botAttacks[clan.id].memberIds, entireClan.map(member => member.characterId));
        assert.deepEqual(siege.state.botAttacks[clan.id].reinforcements, reinforcements.map(member => member.characterId));
        assert.deepEqual(siege.state.botAttacks[clan.id].engineers, [2000101, 2000102]);
        assert.equal(siege.state.botAttacks[clan.id].reserve.length, 2);
        const population = invoke('GameServer/Bot/Population/PopulationService');
        const life = invoke('GameServer/Bot/Population/BotLifeState');
        const { started, requestActivation } = population;
        const cachedState = life.cachedState;
        const recruit = { ...reinforcements[1], phase: 'cold' };
        const stranded = { ...remote, phase: 'cold', adena: 0, inventory: {} };
        const newcomer = { ...recruit, characterId: 2000901, inventory: {} };
        const arrival = player(newcomer.characterId, clan.id, gludio.camp, 'bot_siege_newcomer');
        const registeredActor = World.registeredActorById;
        const activated = [];
        try {
            population.started = true;
            const states = new Map([recruit, stranded, newcomer].map(member => [member.characterId, member]));
            life.cachedState = id => states.get(id) || null;
            population.requestActivation = async (member, reason, options) => {
                assert.equal(reason, 'castle_siege');
                if (member === stranded) assert(options.forceSiegeRally, 'a reinforcement without fare is rallied');
                activated.push(member.characterId);
                return { ok: true };
            };
            await director.advance(now);
            assert.deepEqual(activated, [stranded.characterId], 'a bot without fare still activates');
            clan.members.push({ id: newcomer.characterId });
            const expedition = { ...director.attack, fixedRoster: true };
            assert.equal(director.refreshRoster(clan, expedition, life), expedition,
                'a fixed expedition leaves the new clan member at home');
            await director.advance(now + 10000);
            assert.equal(siege.state.registrations[clan.id], 'attacker', 'recruitment does not cancel the registration');
            const actual = store.loadCastleSiege(siege.definition.id).botAttacks[clan.id];
            assert(actual.memberIds.includes(newcomer.characterId));
            assert(actual.parties.at(-1).includes(newcomer.characterId));
            assert.deepEqual(activated, [stranded.characterId, recruit.characterId], 'a reinforcement with an empty backpack still joins');
            await director.advance(now + 20000);
            assert.deepEqual(activated, [stranded.characterId, recruit.characterId, newcomer.characterId], 'a recruit also activates');

            arrival.actor.setIsOnline(true);
            World.registeredActorById = id => id === newcomer.characterId
                ? { actor: arrival.actor, session: arrival } : registeredActor(id);
            newcomer.phase = 'hot';
            await director.advance(now + 20001);
            assert.equal(arrival.botSiegeCastleId, siege.definition.id, 'missing stock does not block hot squad attachment');
            clan.members = clan.members.filter(({ id }) => id !== newcomer.characterId);
            await director.advance(now + 20002);
            assert.equal(arrival.botSiegeParty, undefined, 'a departing member is detached from the assault');
            assert.equal(siege.state.registrations[clan.id], 'attacker');
        } finally {
            World.registeredActorById = registeredActor;
            arrival.actor.destructor();
            Object.assign(population, { started, requestActivation });
            life.cachedState = cachedState;
        }
        siege.withdrawBots(clan.id);
        director.stop();
        clan.members = [{ id: captainId }];

        assert(siege.enlistBots(clan, party, [party], party));
        captain.botSiegeParty = party;
        captain.botSiegeCastleId = GLUDIO.id;
        await withBugbearAt(leader, async mob => {
            captain.incomingThreatId = mob.fetchId();
            captain.incomingThreatAt = Date.now();
            let routeCancelled = false;
            captain.pendingPathRequest = { cancel() { routeCancelled = true; } };
            let attacked;
            try {
                Assault.tick(captain, leader, { executeCombat(_session, _actor, npc) { attacked = npc; } }, now);
                assert.equal(attacked, mob, 'before siege start the assembling bot retaliates against a fresh hit');
                assert(routeCancelled, 'a pending route to the assembly point cannot take over during the fight');
            } finally {
                delete captain.incomingThreatId;
                delete captain.incomingThreatAt;
            }
        });
        Siege.battlefield(2).revise(next => { next.registrations[1] = 'attacker'; });
        now = start;
        Siege.tick();
        assert.equal(Siege.participant(leader), 'attacker');
        assert.equal(Siege.participant(other.actor), false);
        assert(Skills.find(leader, 247));
        assert(Skills.find(leader, 246));
        verifySiegeTravel(Travel, gludio, leader);
        await verifySeatedSiegeLanding(Travel, gludio, clan.id);
        verifyRemoteSiegeTravel(Travel, leader);
        assert(contains(gludio.camp, GLUDIO.battlefield));
        assert(!contains(gludio.camp, GLUDIO.castleGrounds));
        assert(Math.min(...GLUDIO.guards.map(([, , x, y]) => Math.hypot(gludio.camp.locX - x, gludio.camp.locY - y))) > 3000);
        const hq = Skills.find(leader, 247);
        assert.equal(Siege.castFailure(leader, leader, hq), null, 'the selected camp is allowed by the C4 headquarters polygons');
        leader.setLocXYZH(gludio.approaches[0].outside);
        assert(Siege.castFailure(leader, leader, hq), 'C4 forbids a headquarters near the defended bridge');
        leader.setLocXYZH({ ...gludio.camp, locY: 117400 });
        assert(Siege.castFailure(leader, leader, hq), 'being in the general combat area does not extend the C4 headquarters polygon');

        for (const { door, strike } of [gludio.approaches[0], gludio.inner]) {
            const gate = object('door', door);
            leader.setLocXYZH(strike);
            assert(Barriers.blocks(strike.locX, strike.locY, strike.locZ, gate.fetchLocX(), gate.fetchLocY(), gate.fetchLocZ()),
                'a closed leaf still blocks movement to its anchor');
            let reached = false;
            leader.automation.scheduleAction(captain, leader, gate, 40, () => { reached = true; }, { collisionAware: true, action: 'attack' });
            assert(reached, 'a bot in range with line of sight attacks the closed leaf without walking to its anchor');
        }
        leader.setLocXYZH(gludio.camp);
        assert.equal(selectApproach(siege, [], 0), undefined, 'the planner never sends ranged-only parties to hit a gate');
        assert.equal(selectApproach(siege, [leader], 0)?.golem, true);
        assert.equal(selectApproach(siege, [], 1)?.door, gludio.approaches[0].door);

        const pending = [];
        leader.attack.queueTimer = callback => pending.push(callback);
        const tactics = { executeCombat() { throw Error('fixture entered unexpected combat'); } };
        const findHeadquartersItem = leader.backpack.fetchItemFromSelfId;
        const frontline = gludio.approaches[0].door;
        siege.setBotApproach(clan.id, frontline, false);
        try {
            leader.backpack.fetchItemFromSelfId = function (id) {
                return Number(id) === 2131 ? undefined : findHeadquartersItem.call(this, id);
            };
            const withoutFlag = {};
            Assault.stage(siege, now, withoutFlag, clan.id);
            assert(withoutFlag.approachChecked, 'missing headquarters gemstones do not hold the attack at camp');
        } finally {
            leader.backpack.fetchItemFromSelfId = findHeadquartersItem;
        }
        const west = gludio.approaches.find(entry => entry.golem);
        siege.setBotApproach(clan.id, west.door);
        const progress = {};
        Assault.stage(siege, now, progress, clan.id);
        Assault.stage(siege, now + 9 * 60000, progress, clan.id);
        assert.equal(siege.state.botAttacks[clan.id].door, west.door, 'staging does not start the breach timeout');
        siege.revise(next => { next.botAttacks[clan.id].memberIds.push(2000901); });
        Assault.tick(captain, leader, tactics, now);
        assert.equal(leader.attack.activeCast?.skill.fetchSelfId(), 247, 'an absent recruit does not delay the headquarters');
        await pending.shift()();
        await writes.flushCharacter(captainId);
        siege.revise(next => { next.botAttacks[clan.id].memberIds.pop(); });
        const flag = object('flag', clan.id);
        assert(flag);
        assert.equal(Siege.restartOptions(leader).headquarters.locX, leader.fetchLocX());
        assert.equal(Siege.restartOptions(leader).headquarters.locZ, gludio.camp.locZ);
        assert.equal(flag.fetchLocZ(), gludio.camp.locZ + 50, 'C4 headquarters uses the visual spawn offset');
        const flagInfo = invoke('GameServer/Network/Response').npcInfo(flag);
        const collisionOffset = 1 + 18 * 4 + 2 * 8;
        assert.equal(flagInfo.readInt32LE(21), gludio.camp.locZ + 50);
        assert.equal(flagInfo.readDoubleLE(collisionOffset), 15);
        assert.equal(flagInfo.readDoubleLE(collisionOffset + 8), 82, 'C4 client receives the flag model’s collision height');
        const unstarted = {};
        Assault.stage(siege, now, unstarted, clan.id);
        Assault.stage(siege, now + 8 * 60000 - 1, unstarted, clan.id);
        assert.equal(siege.state.botAttacks[clan.id].door, west.door);
        Assault.stage(siege, now + 8 * 60000, unstarted, clan.id);
        assert.equal(siege.state.botAttacks[clan.id].door, gludio.approaches[0].door, 'the timeout works even if a golem never casts');
        assert.equal(siege.state.botAttacks[clan.id].useGolem, false);
        siege.setBotApproach(clan.id, west.door);
        const noFallback = Object.create(siege);
        noFallback.state = { ...siege.state, botAttacks: { [clan.id]: { ...siege.state.botAttacks[clan.id], partyRoles: ['ranged'] } } };
        noFallback.withdrawBots = () => { delete noFallback.state.botAttacks[clan.id]; };
        const stalled = {};
        Assault.stage(noFallback, now, stalled, clan.id);
        Assault.stage(noFallback, now + 8 * 60000, stalled, clan.id);
        assert.equal(noFallback.state.botAttacks[clan.id], undefined, 'a golem-only assault withdraws if it cannot breach');
        siege.revise(next => { next.botAttacks[clan.id].reserve = [captainId]; });
        leader.state.setSeated(true);
        mock.timers.enable({ apis: ['setTimeout'] });
        try {
            Assault.tick(captain, leader, tactics, now);
            assert.equal(leader.state.fetchSeated(), false, 'the headquarters reserve stands guard even with no enemy in reach');
            mock.timers.tick(2500);
        } finally {
            mock.timers.reset();
        }
        siege.revise(next => { next.botAttacks[clan.id].reserve = []; });
        leader.setLocXYZH(gludio.approaches[0].outside);
        leader.state.setDead(true);
        leader.setHp(0);
        Assault.tick(captain, leader, tactics, now);
        Assault.tick(captain, leader, tactics, now + 12000);
        assert(captain.pendingActorTeleport);
        await new Promise(resolve => setTimeout(resolve, 1100));
        assert.equal(leader.isDead(), false);
        assert.equal(leader.fetchLocY(), flag.fetchLocY(), 'a casualty rejoins at its own headquarters');
        assert.equal(captain.botSiegeParty, party);

        leader.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
        const summon = leader.skillset.fetchSkill(13);
        leader.setLocXYZH(west.golemDeploy);
        assert.equal(Effects.validateSummonUse(other.actor, other.actor, summon, other), 'Not enough required items.');
        const reserveId = engineer.actor.fetchId();
        const siegeParty = [captainId, reserveId];
        siege.revise(next => {
            Object.assign(next.botAttacks[clan.id], { memberIds: siegeParty, parties: [siegeParty], engineers: siegeParty });
        });
        engineer.botSiegeParty = captain.botSiegeParty = siegeParty;
        engineer.actor.setLocXYZH(west.golemDeploy);
        engineer.actor.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
        const findItem = engineer.actor.backpack.fetchItemFromSelfId.bind(engineer.actor.backpack);
        engineer.actor.backpack.fetchItemFromSelfId = id => id === 1459 ? { fetchAmount: () => 300 } : findItem(id);
        engineer.actor.attack.queueTimer = NOOP;
        Assault.stage(siege, now + 10 * 60000, progress, clan.id);
        assert.equal(siege.state.botAttacks[clan.id].door, west.door, 'the first active observation starts the breach timer');
        Assault.tick(captain, leader, tactics, now);
        assert.equal(leader.attack.activeCast?.skill.fetchSelfId(), 13);
        Assault.tick(engineer, engineer.actor, tactics, now);
        assert(!engineer.actor.attack.activeCast, 'the reserve waits while the primary is casting');
        Assault.stage(siege, now + 11 * 60000, progress, clan.id);
        Assault.stage(siege, now + 20 * 60000, progress, clan.id);
        assert.equal(siege.state.botAttacks[clan.id].door, west.door, 'a pending golem cast keeps the breach alive');
        leader.attack.abortCast(captain, leader);
        pending.length = 0;
        Assault.tick(engineer, engineer.actor, tactics, now);
        assert.equal(engineer.actor.attack.activeCast?.skill.fetchSelfId(), 13, 'the reserve takes over after an interrupted cast');
        engineer.actor.attack.abortCast(engineer, engineer.actor);
        Assault.stage(siege, now + 28 * 60000, progress, clan.id);
        assert.equal(siege.state.botAttacks[clan.id].door, gludio.approaches[0].door, 'a stalled attempted breach falls back to the gate');
        const front = gludio.approaches[0];
        const gate = object('door', front.door);
        siege.setBotApproach(clan.id, front.door, true);
        leader.skillReuseUntil.clear();
        leader.setLocXYZH(front.outside);
        const moveTo = leader.moveTo;
        let deployment;
        try {
            leader.moveTo = coords => { deployment = coords.to; };
            Assault.tick(captain, leader, tactics, now);
            assert.deepEqual(deployment, front.golemDeploy);
            assert(!leader.attack.activeCast, 'the dwarf leaves the gate before starting the cast');
        } finally {
            leader.moveTo = moveTo;
        }
        assert(Math.min(...GLUDIO.guards.map(([, , locX, locY, locZ]) => Math.hypot(
            locX - front.golemDeploy.locX, locY - front.golemDeploy.locY, locZ - front.golemDeploy.locZ))) > 1300);
        leader.setLocXYZH(front.golemDeploy);
        Assault.tick(captain, leader, tactics, now);
        assert.equal(leader.attack.activeCast?.skill.fetchSelfId(), 13);
        {
            const reinforcements = [5, 30, 17, 21, 34, 46, 33].map((classId, i) => {
                const member = player(2000900 + i, clan.id, front.outside, 'bot_bridge_' + i);
                member.actor.setClassId(classId);
                return member;
            });
            const [tank, healer] = reinforcements;
            const squad = [tank, captain, engineer, healer, ...reinforcements.slice(2)];
            const ids = squad.map(member => member.actor.fetchId());
            const registered = World.registeredActorById;
            const hitAt = flag.siegeLastHitAt;
            const hp = flag.fetchHp();
            const summonCast = leader.attack.activeCast;
            try {
                World.registeredActorById = id => {
                    const session = squad.find(member => member.actor.fetchId() === id);
                    return session ? { session, actor: session.actor } : registered(id);
                };
                for (const member of squad) {
                    member.botSiegeCastleId = GLUDIO.id;
                    member.botSiegeParty = ids;
                }
                siege.revise(next => Object.assign(next.botAttacks[clan.id], { parties: [ids], memberIds: ids }));
                siege.hitStructure(flag, 1);
                for (const member of squad) {
                    const move = member.actor.moveTo;
                    let destination;
                    member.actor.moveTo = ({ to }) => { destination = to; };
                    try {
                        assert(Assault.tick(member, member.actor, tactics, now));
                        if (member === captain) {
                            assert.equal(leader.attack.activeCast, summonCast);
                        } else if (member === tank || member === healer) {
                            assert.equal(member.lastDecision.action, 'siege_guard_engineer');
                            assert(distance(destination, position(leader)) < 160, 'escort returns to the casting dwarf');
                        } else {
                            assert.equal(member.lastDecision.action, 'siege_defend_flag');
                            assert(distance(destination, position(flag)) < 200, 'the rest of the squad returns to the damaged flag');
                        }
                        if (member === tank || member === reinforcements[2]) {
                            const from = position(member.actor);
                            const path = Geo.findPath(from.locX, from.locY, from.locZ,
                                destination.locX, destination.locY, destination.locZ, 18000);
                            assert(path?.length && distance(path.at(-1), destination) < 32,
                                'the assigned post has a complete route from the bridge');
                        }
                    } finally { member.actor.moveTo = move; }
                }
            } finally {
                World.registeredActorById = registered;
                captain.botSiegeParty = engineer.botSiegeParty = siegeParty;
                siege.revise(next => {
                    Object.assign(next.botAttacks[clan.id], { parties: [siegeParty], memberIds: siegeParty });
                    next.battle.flags[clan.id].hp = hp;
                });
                flag.setHp(hp);
                flag.siegeLastHitAt = hitAt;
                for (const member of reinforcements) member.actor.destructor();
            }
        }
        pending.shift()();
        const golem = leader.summon;
        assert(golem);
        assert.equal(leader.backpack.fetchItemFromSelfId(1459), undefined, 'siege golems debit bot inventory');
        assert.equal(golem.summonItemConsumeId, 2131);
        assert.equal(golem.summonItemConsumeCount, 70);
        golem.summonTimeRemaining = golem.summonNextItemConsumeTime + 500;
        invoke('GameServer/Npc/SummonControl').tickLifetime(captain, leader, golem);
        assert.equal(leader.backpack.fetchItemFromSelfId(2131).fetchAmount(), 70);

        const gatePlan = selectApproach(siege, siegeParty, 18);
        assert.equal(gatePlan.door, front.door);
        assert.equal(gatePlan.golem, true, 'the stocked Gludio roster can choose a golem at the gate');
        siege.setBotApproach(clan.id, front.door, false);
        const underBridge = { locX: -18118, locY: 113438, locZ: -2888 };
        const bridgeMoves = [];
        try {
            leader.moveTo = coords => bridgeMoves.push(coords);
            const starts = [gludio.camp, underBridge, { locX: -18456, locY: 113720, locZ: -2824 }];
            for (const [index, from] of starts.entries()) {
                leader.setLocXYZH(from);
                captain.siegeMoveAgainAt = 0;
                Assault.tick(captain, leader, tactics, now);
                assert.deepEqual(bridgeMoves[index]?.to, front.bridgeEntry, 'the assault routes back to the bridge entrance');
                assert.equal(bridgeMoves[index].exactRouteLeg, true);
                const legs = Geo.findPath(...Object.values(from), ...Object.values(front.bridgeEntry), 18000);
                assert(legs?.length > 1, 'the bridge entrance is reachable from the camp and both lower positions');
                const end = legs.at(-1);
                assert.equal(end.locZ, front.bridgeEntry.locZ);
                assert(Geo.canWalkStraight(end.locX, end.locY, end.locZ, ...Object.values(front.outside)));
            }
            for (const to of [front.outside, front.strike, ...front.firingPoints]) {
                assert(Geo.canWalkStraight(...Object.values(front.bridgeEntry), ...Object.values(to)));
            }
        } finally {
            leader.moveTo = moveTo;
        }
        siege.setBotApproach(clan.id, front.door, true);
        leader.setLocXYZH(front.golemDeploy);
        Assault.tick(captain, leader, tactics, now);
        assert(!golem.state.inMotion(), 'the golem waits on the bank while the bridge is defended');
        const supply = mock.method(leader.backpack, 'fetchItemFromSelfId', () => null);
        try {
            assert.match(require('../src/GameServer/Siege/Skills').summonMaterialShortage(leader), /needs 70 .*for upkeep/,
                'the active golem reports the next payment even after its cast materials were consumed');
        } finally { supply.mock.restore(); }
        const bridgeDefense = front.defenses[0];
        const Formation = invoke('GameServer/Bot/AI/PartyCompanionService');
        const followers = [9, 9, 9, 12, 12, 40, 40, 17].map((classId, index) => ({
            actor: { fetchId: () => 3000000 + index, fetchClassId: () => classId }
        }));
        const slots = followers.map(member => Formation.formationPosition(bridgeDefense.rally,
            Formation.roleFormationSlot(member, followers, { distinct: true }).offset, 49152, 0.45));
        assert.equal(new Set(slots.map(point => JSON.stringify(point))).size, slots.length, 'the ranged party spreads out even with repeated classes');
        assert(slots.every(slot => Geo.canWalkStraight(...Object.values(bridgeDefense.rally), ...Object.values(slot))),
            'the formation slots are reachable on the bridge deck');
        siege.revise(next => {
            next.botAttacks[clan.id].engineers = [captainId];
            next.botAttacks[clan.id].parties = [siegeParty, [other.actor.fetchId()]];
            next.botAttacks[clan.id].memberIds = [...siegeParty, other.actor.fetchId()];
        });
        engineer.actor.setClassId(33);
        engineer.actor.skillset.populateSnapshot([{ selfId: 28, level: 1 }]);
        engineer.actor.setLocXYZH(bridgeDefense.point);
        try {
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(engineer.actor.attack.activeCast?.skill.fetchSelfId(), 28, 'the only tank leaves the golem escort to pull with Aggression');
            assert(contains(engineer.actor.attack.activeCast.target.spawnOrigin, bridgeDefense));
        } finally {
            engineer.actor.attack.abortCast(engineer, engineer.actor);
            engineer.actor.setClassId(57);
            engineer.actor.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
            siege.revise(next => {
                next.botAttacks[clan.id].engineers = siegeParty;
                next.botAttacks[clan.id].parties = [siegeParty];
                next.botAttacks[clan.id].memberIds = siegeParty;
            });
        }
        for (const guard of siege.guards.values()) {
            if (contains(guard.spawnOrigin, bridgeDefense)) guard.setHp(0);
        }
        const golemSpeed = golem.fetchCollectiveRunSpd;
        try {
            golem.fetchCollectiveRunSpd = () => 100000;
            for (const point of [front.bridgeEntry, front.outside]) {
                Assault.tick(captain, leader, tactics, Date.now());
                assert.equal(golem.followOwner, false);
                assert(golem.state.inMotion());
                await new Promise(resolve => setTimeout(resolve, 150));
                const { locX, locY, locZ } = position(golem);
                const { locX: dx, locY: dy, locZ: dz } = position(leader);
                assert.deepEqual({ locX, locY, locZ }, point, 'the golem marches to the gate via the bridge entrance');
                assert.deepEqual({ locX: dx, locY: dy, locZ: dz }, front.golemDeploy);
            }
        } finally {
            golem.fetchCollectiveRunSpd = golemSpeed;
        }
        golem.attack.queueTimer = callback => pending.push(callback);
        Assault.tick(captain, leader, tactics, Date.now());
        await new Promise(setImmediate);
        assert.equal(golem.attack.activeCast?.target, gate, 'the assault orders a native hammer strike against the gate');
        siege.revise(next => {
            next.botAttacks[clan.id].parties = [[captainId], [reserveId]];
            next.botAttacks[clan.id].partyRoles = ['siege', 'assault'];
        });
        [captain.botSiegeParty, engineer.botSiegeParty] = siege.state.botAttacks[clan.id].parties;
        engineer.actor.setLocXYZH(bridgeDefense.rally);
        const moveEngineer = engineer.actor.moveTo;
        try {
            let order;
            engineer.actor.moveTo = coords => { order = coords.to; };
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(order, undefined, 'melee holds the bridge rally until the hammer lands');
            leader.summon = null;
            try {
                Assault.tick(engineer, engineer.actor, tactics, now);
                assert.deepEqual(order, front.strike, 'melee advances from the cleared bridge if the golem is lost');
            } finally {
                leader.summon = golem;
                engineer.siegeMoveAgainAt = 0;
                order = undefined;
            }
            pending.shift()();
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.deepEqual(order, front.strike, 'melee moves onto the same leaf after the first hammer hit');
        } finally {
            engineer.actor.moveTo = moveEngineer;
        }
        assert(gate.fetchHp() < gate.fetchMaxHp());

        const wallBow = object('guard', 286);
        const nearbyGuards = World.fetchNpcsInRadius;
        siege.revise(next => { next.botAttacks[clan.id].partyRoles = ['siege', 'ranged']; });
        engineer.actor.setClassId(12);
        engineer.actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
        engineer.actor.setLocXYZH(front.firingPoints[1]);
        engineer.actor.setIsOnline(true);
        World.fetchNpcsInRadius = () => [wallBow];
        const combatTarget = wallBow.fetchCombatTarget;
        try {
            wallBow.fetchCombatTarget = () => engineer.actor;
            wallBow.state.setCombats(true);
            assert.equal(wallBow.siegeLastHit, undefined);
            const counterFire = { executeCombat(session, caster, target, generics) {
                assert.equal(target, wallBow);
                generics.skillExec(session, caster, { selfId: 1177, id: target.fetchId(), ctrl: true });
            } };
            Assault.tick(engineer, engineer.actor, counterFire, now);
            await new Promise(setImmediate);
            assert.equal(engineer.actor.attack.activeCast?.target, wallBow, 'counter-fire starts before the visible archer hits');
            engineer.actor.attack.abortCast(engineer, engineer.actor);
            wallBow.state.setCombats(false);
            engineer.actor.setLocXYZH(front.strike);
            assert(invoke('GameServer/Automation').needsGeodataApproach(engineer, engineer.actor, wallBow, null, 900),
                'a ranged skill does not bypass the blind spot by the closed leaf');
            engineer.actor.setLocXYZH(bridgeDefense.rally);
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.notEqual(engineer.siegeFocusId, gate.fetchId(), 'ranged holds its firing position while the golem works');
            await new Promise(setImmediate);
        } finally {
            wallBow.fetchCombatTarget = combatTarget;
            wallBow.state.setCombats(false);
            World.fetchNpcsInRadius = nearbyGuards;
            siege.setBotApproach(clan.id, west.door);
        }

        const savedParties = [captain.botSiegeParty, engineer.botSiegeParty];
        const captainHp = leader.fetchHp();
        try {
            captain.botSiegeParty = engineer.botSiegeParty = siegeParty;
            siege.revise(next => { next.botAttacks[clan.id].reserve = [reserveId]; });
            leader.setLocXYZH(gludio.camp);
            engineer.actor.setLocXYZH(gludio.camp);
            leader.setHp(0);
            leader.state.setDead(true);
            engineer.actor.skillset.populateSnapshot([{ selfId: 1016, level: 1 }]);
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(engineer.actor.attack.activeCast?.skill.fetchSelfId(), 1016, 'the camp healer raises a fallen party member before the breach');
        } finally {
            engineer.actor.attack.abortCast(engineer, engineer.actor);
            engineer.actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
            [captain.botSiegeParty, engineer.botSiegeParty] = savedParties;
            leader.state.setDead(false);
            leader.setHp(captainHp);
            siege.revise(next => { next.botAttacks[clan.id].reserve = []; });
        }
        const wall = object('door', west.door);
        golem.setLocXYZH(west.outside);
        golem.skillReuseUntil.delete(4079);
        golem.attack.queueTimer = callback => pending.push(callback);
        invoke('GameServer/Npc/SummonControl').useSkillAction(captain, leader, golem, 1000, wall);
        await new Promise(setImmediate);
        assert.equal(golem.attack.activeCast?.skill.fetchSelfId(), 4079);
        pending.shift()();
        assert(wall.fetchHp() < wall.fetchMaxHp());
        const hammer = invoke('GameServer/Npc/NpcSkills').forNpc(golem).find(skill => skill.fetchSelfId() === 4079);
        golem.attack.hit({ ...captain, actor: golem }, golem, wall, wall.fetchHp() - 1, { skill: hammer });
        golem.skillReuseUntil.delete(4079);
        invoke('GameServer/Npc/SummonControl').useSkillAction(captain, leader, golem, 1000, wall);
        await new Promise(setImmediate);
        assert.equal(golem.attack.activeCast?.target, wall);
        pending.shift()();
        assert(wall.isDead());
        assert.equal(leader.summon, null, 'the first breach dismisses the assault golem');
        assert(!siege.summons.has(golem) && !World.npc.spawns.includes(golem));
        assert.equal(golem.timer.summonLifetime, undefined);
        golem.summonTimeRemaining = golem.summonNextItemConsumeTime + 500;
        invoke('GameServer/Npc/SummonControl').tickLifetime(captain, leader, golem);
        assert.equal(leader.backpack.fetchItemFromSelfId(2131).fetchAmount(), 70, 'a queued fuel tick cannot charge a dismissed golem');
        assert.equal(object('door', 19210002).siegeOpen, false, 'the second leaf stays closed after establishing a breach');
        const lateGolem = Effects.placeSummon(captain, leader, summon, Effects.fetchSummonNpcData(summon), west.outside);
        Assault.stage(siege, now, progress, clan.id);
        assert.equal(leader.summon, null, 'a summon that finishes just after the breach is also dismissed');
        assert(!siege.summons.has(lateGolem));
        assert(Geo.canWalkStraight(...Object.values(west.outside), ...Object.values(west.inside)));
        const hasRoute = (from, to) => Boolean(Geo.findPath(...Object.values(from), ...Object.values(to), 18000));
        const yard = gludio.approaches[0].inside;
        assert(hasRoute(west.inside, yard) && hasRoute(yard, gludio.outerTower.point),
            'bots can physically reach the tower from a wall breach via the courtyard');

        siege.revise(next => { delete next.botAttacks[clan.id].partyRoles; });
        const yardGuard = object('guard', 28);
        const yardTower = object('tower', 1);
        siege.revise(next => { next.botAttacks[clan.id].reserve = [captainId, reserveId]; });
        engineer.actor.setLocXYZH(gludio.camp);
        try {
            const marches = [];
            leader.moveTo = engineer.actor.moveTo = coords => { marches.push(coords.to); };
            World.fetchNpcsInRadius = () => [yardGuard];
            Assault.tick(captain, leader, tactics, now);
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.deepEqual(marches, [west.outside, west.outside], 'all reserve members march even when a guard is near the flag');
        } finally {
            leader.moveTo = moveTo;
            engineer.actor.moveTo = moveEngineer;
            World.fetchNpcsInRadius = nearbyGuards;
            siege.revise(next => { next.botAttacks[clan.id].reserve = []; });
        }
        leader.setLocXYZH(gludio.courtyard.point);
        captain.siegeYardReached = true;
        let courtyardTarget;
        Assault.tick(captain, leader, { executeCombat(_session, _bot, target) { courtyardTarget = target; } }, now);
        assert.equal(courtyardTarget?.siegeType, 'guard', 'the assault clears the courtyard even without preset roles');
        assert(contains(yardGuard.spawnOrigin, gludio.courtyard));
        assert(contains(courtyardTarget.spawnOrigin, gludio.courtyard));
        assert.equal(yardTower.fetchHp(), yardTower.fetchMaxHp());

        const { claimGuard } = require('../src/GameServer/Siege/BotSiegeTargets');
        const canSee = Geo.hasLineOfSight;
        const forward = gludio.inner.defenses[0].muster;
        const reachedYard = engineer.siegeYardReached;
        const previousParties = [captain.botSiegeParty, engineer.botSiegeParty];
        try {
            let destination;
            Geo.hasLineOfSight = () => false;
            leader.setLocXYZH(forward);
            engineer.actor.setLocXYZH(yard);
            captain.botSiegeParty = engineer.botSiegeParty = siegeParty;
            engineer.siegeYardReached = true;
            engineer.actor.moveTo = coords => { destination = coords.to; };
            claimGuard(captain, yardGuard, now);
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert(destination && distance(destination, forward) < 260,
                'a follower without a viable target catches up to their fighting party leader');
        } finally {
            Geo.hasLineOfSight = canSee;
            engineer.actor.moveTo = moveEngineer;
            engineer.siegeYardReached = reachedYard;
            [captain.botSiegeParty, engineer.botSiegeParty] = previousParties;
            claimGuard(captain, null, now);
            leader.setLocXYZH(gludio.courtyard.point);
        }

        for (const guard of siege.guards.values()) {
            if (contains(guard.spawnOrigin, gludio.courtyard)) guard.setHp(0);
        }

        const yardGuardPosition = position(yardGuard);
        try {
            yardGuard.fillupHp();
            yardGuard.setLocXYZH(gludio.camp);
            World.fetchNpcsInRadius = () => [];
            let nextObjective;
            leader.moveTo = coords => { nextObjective = coords.to; };
            Assault.tick(captain, leader, tactics, now);
            assert.deepEqual(nextObjective, gludio.outerTower.point, 'a guard far from its post does not block the cleared route');
        } finally {
            yardGuard.setHp(0);
            yardGuard.setLocXYZH(yardGuardPosition);
            World.fetchNpcsInRadius = nearbyGuards;
            leader.moveTo = moveTo;
        }

        const pathGuard = object('guard', 361);
        const pursuing = object('guard', 362);
        const pathGuardSpawn = position(pathGuard), pursuingSpawn = position(pursuing);
        const liveCombatTarget = pursuing.fetchCombatTarget;
        const registered = World.registeredActorById;
        const secondAttackerId = roster[2].characterId;
        const secondAttacker = { botSiegeParty: engineer.botSiegeParty, actor: { isDead: () => false } };
        try {
            const { locX, locY, locZ } = gludio.courtyard.point;
            pathGuard.setLocXYZH({ locX: locX + 40, locY: locY + 8, locZ });
            pursuing.setLocXYZH({ locX: locX + 80, locY: locY - 35, locZ });
            pursuing.state.setCombats(true);
            pursuing.fetchCombatTarget = () => engineer.actor;
            World.fetchNpcsInRadius = () => [pathGuard, pursuing];
            World.registeredActorById = id => id === secondAttackerId ? { session: secondAttacker } : registered(id);
            siege.revise(next => { next.botAttacks[clan.id].memberIds.push(secondAttackerId); });

            const targets = [];
            const combatAI = { executeCombat(_session, _actor, target) { targets.push(target); } };
            captain.activeMoveSegment = { to: { locX: locX + 120, locY, locZ } };
            leader.state.setTowards('path');
            Assault.tick(captain, leader, combatAI, now);
            assert.equal(targets.at(-1), pursuing, 'an attacker of another party takes priority during the march to a tower');
            assert.equal(leader.state.fetchTowards(), false, 'engaging the guard interrupts travel to the tower');

            claimGuard(engineer, pursuing, now);
            claimGuard(secondAttacker, pursuing, now);
            Assault.tick(captain, leader, combatAI, now);
            assert.equal(targets.at(-1), pathGuard, 'a third attacker clears the other guard on the route');
            pathGuard.setHp(0);
            Assault.tick(captain, leader, combatAI, now);
            assert.equal(targets.at(-1), pursuing, 'bots finish the last viable guard even when it already has two attackers');
            assert.equal(yardTower.fetchHp(), yardTower.fetchMaxHp());
        } finally {
            delete captain.activeMoveSegment;
            claimGuard(captain, null, now);
            claimGuard(engineer, null, now);
            pathGuard.fillupHp();
            pathGuard.setLocXYZH(pathGuardSpawn);
            pursuing.setLocXYZH(pursuingSpawn);
            pursuing.fetchCombatTarget = liveCombatTarget;
            pursuing.state.setCombats(false);
            World.fetchNpcsInRadius = nearbyGuards;
            World.registeredActorById = registered;
            siege.revise(next => { next.botAttacks[clan.id].memberIds = siegeParty; });
        }

        leader.attack.hit(captain, leader, yardTower, yardTower.fetchHp());
        const innerDoor = object('door', gludio.inner.door);
        const innerDefense = gludio.inner.defenses[0];
        const trappedTank = { locX: -18736, locY: 112277, locZ: -2755 };
        const reachableTank = { locX: -18216, locY: 111832, locZ: -2712 };
        const pullPoints = [innerDefense.point, ...innerDefense.flanks];
        assert(pullPoints.every(point => !hasRoute(trappedTank, point)));
        assert(pullPoints.some(point => hasRoute(reachableTank, point)));
        const previousEngineers = siege.state.botAttacks[clan.id].engineers;
        try {
            siege.revise(next => { next.botAttacks[clan.id].engineers = []; });
            leader.setClassId(33);
            leader.skillset.populateSnapshot([{ selfId: 28, level: 1 }]);
            leader.setLocXYZH(trappedTank);
            engineer.actor.setClassId(5);
            engineer.actor.skillset.populateSnapshot([{ selfId: 28, level: 1 }]);
            engineer.actor.skillReuseUntil.clear();
            engineer.actor.setLocXYZH(reachableTank);
            let march;
            engineer.actor.moveTo = coords => { march = coords; };
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert(march?.exactRouteLeg && pullPoints.some(point => distance(point, march.to) === 0),
                'the second tank takes over the approach when the first tank cannot reach any pull point');
            engineer.actor.setLocXYZH(march.to);
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(engineer.actor.attack.activeCast?.skill.fetchSelfId(), 28, 'the reachable tank pulls with Aggression');
            assert(contains(engineer.actor.attack.activeCast.target.spawnOrigin, innerDefense));
        } finally {
            leader.setClassId(57);
            leader.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
            leader.setLocXYZH(gludio.courtyard.point);
            engineer.actor.attack.abortCast(engineer, engineer.actor);
            engineer.actor.setClassId(12);
            engineer.actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
            engineer.actor.moveTo = moveEngineer;
            siege.revise(next => { next.botAttacks[clan.id].engineers = previousEngineers; });
        }
        engineer.actor.skillReuseUntil.clear();
        for (const defense of gludio.inner.defenses) {
            engineer.actor.setLocXYZH(defense.rally);
            let target;
            Assault.tick(engineer, engineer.actor, { executeCombat(_session, _bot, guard) { target = guard; } }, now);
            assert(target && contains(target.spawnOrigin, defense), 'ranged clears each guard line before hitting the inner gate');
            assert.notEqual(engineer.siegeFocusId, innerDoor.fetchId());
            assert.equal(innerDoor.fetchHp(), innerDoor.fetchMaxHp());
            for (const guard of siege.guards.values()) {
                if (contains(guard.spawnOrigin, defense)) guard.setHp(0);
            }
        }
        engineer.actor.setLocXYZH(gludio.inner.outside);
        leader.attack.hit(captain, leader, innerDoor, innerDoor.fetchHp() - 40000);
        engineer.actor.setClassId(57);
        engineer.actor.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
        engineer.actor.skillReuseUntil.clear();
        try {
            World.fetchNpcsInRadius = () => [];
            siege.revise(next => { next.botAttacks[clan.id].partyRoles = ['ranged', 'assault']; });
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(engineer.actor.attack.activeCast?.skill.fetchSelfId(), 13, 'the dwarf summons when only one melee attacker can hit');
            engineer.actor.attack.abortCast(engineer, engineer.actor);
            engineer.actor.skillReuseUntil.clear();
            siege.revise(next => { delete next.botAttacks[clan.id].partyRoles; });
            let march;
            engineer.actor.moveTo = coords => { march = coords.to; };
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert(!engineer.actor.attack.activeCast, 'the extra melee attacker makes hand damage preferable');
            assert.deepEqual(march, gludio.inner.strike);
        } finally {
            engineer.actor.moveTo = moveEngineer;
            engineer.actor.attack.abortCast(engineer, engineer.actor);
            engineer.actor.setClassId(12);
            engineer.actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
            World.fetchNpcsInRadius = nearbyGuards;
        }
        leader.attack.hit(captain, leader, innerDoor, innerDoor.fetchHp());
        assert(innerDoor.isDead());
        const artifact = object('artifact');
        const innerTower = object('tower', 3);
        const offRouteTower = object('tower', 2);
        const seal = Skills.find(leader, 246);
        leader.setLocXYZH(gludio.seal);
        assert.equal(Siege.castFailure(leader, artifact, seal), 'Destroy the life towers along the assault route first.');
        siege.revise(next => { delete next.battle.towers[yardTower.siegeKey]; });
        try {
            leader.setLocXYZH(gludio.outerTower.point);
            World.fetchNpcsInRadius = () => [];
            Assault.tick(captain, leader, tactics, now);
            assert.equal(captain.lastDecision?.action, 'siege_outer_tower', 'an open inner gate cannot skip the required outer tower');
        } finally {
            World.fetchNpcsInRadius = nearbyGuards;
            siege.revise(next => { next.battle.towers[yardTower.siegeKey] = 0; });
        }
        for (const zone of [gludio.innerYard, gludio.sealHall]) {
            leader.setLocXYZH(zone.point);
            let target;
            Assault.tick(captain, leader, { executeCombat(_session, _bot, guard) { target = guard; } }, now);
            assert.equal(target?.siegeType, 'guard', `the party clears ${zone.point.locY} before continuing (${JSON.stringify(captain.lastDecision)})`);
            assert(contains(target.spawnOrigin, zone));
            assert(!leader.attack.activeCast, 'the leader does not start the seal while the room is guarded');
            for (const guard of siege.guards.values()) {
                if (contains(guard.spawnOrigin, zone)) guard.setHp(0);
            }
            if (zone === gludio.innerYard) {
                assert.equal(innerTower.fetchHp(), innerTower.fetchMaxHp());
                leader.attack.hit(captain, leader, innerTower, innerTower.fetchHp());
                assert(innerTower.isDead());
                leader.setLocXYZH(gludio.seal);
                Assault.tick(captain, leader, tactics, now);
                assert.equal(captain.lastDecision?.action, 'siege_clear_crystal');
                assert.equal(captain.lastDecision.targetId, offRouteTower.fetchId());
                assert(!leader.attack.activeCast, 'the autonomous leader waits for the off-route life crystal');
                const { locX, locY, locZ } = position(offRouteTower);
                assert(Geo.findPath(...Object.values(gludio.innerTower.point), locX, locY, locZ, 54000),
                    'the larger tower route search reaches the third crystal from the second');
                assert(Geo.findPath(gludio.seal.locX, gludio.seal.locY, gludio.seal.locZ, locX, locY, locZ, 54000),
                    'the 54k-node tower search reaches Gludio Tower 2 from the seal landing');
                const savedFlags = { ...siege.state.battle.flags };
                const gemStack = leader.backpack.fetchItemFromSelfId(2131);
                const savedGemAmount = gemStack.fetchAmount();
                const savedLeaderMove = leader.moveTo;
                const savedEngineerMove = engineer.actor.moveTo;
                const savedEngineerPos = position(engineer.actor);
                const savedRegistered = World.registeredActorById;
                const clearMoveState = (s) => {
                    s.actor.automation.abortMovement(s.actor);
                    delete s.pendingPathRequest;
                    delete s.lastDecision;
                    delete s.siegeSealRole;
                    delete s.siegeCrystalReturn;
                    delete s.siegeTowerApproach;
                    delete s.siegeDestination;
                    delete s.siegeMoveAgainAt;
                    delete s.lastPathfinding;
                    delete s.siegeMarch;
                };
                try {
                    siege.revise(next => { next.battle.flags = {}; });
                    World.fetchNpcsInRadius = () => [];
                    const moves = [];
                    leader.moveTo = coords => { moves.push(coords); };

                    // Positive control: unflagged leader WITH 300 Gemstone C prepares HQ instead of entering coverSeal.
                    gemStack.setAmount(300);
                    leader.setLocXYZH(gludio.seal);
                    clearMoveState(captain);
                    Assault.tick(captain, leader, tactics, now);
                    assert.notEqual(captain.lastDecision?.action, 'siege_clear_crystal',
                        'leader who can still place HQ does not enter coverSeal before placing camp flag');
                    assert.equal(captain.siegeCrystalReturn, undefined);
                    assert(moves.some(entry => distance(entry.to, gludio.camp) <= 10),
                        'leader with 300 Gemstone C heads to camp to build HQ');

                    // Unflagged leader with 0 Gemstone C on battlefield enters coverSeal and escalates approachTower to 54k nodes.
                    gemStack.setAmount(0);
                    leader.setLocXYZH(gludio.seal);
                    clearMoveState(captain);
                    moves.length = 0;
                    Assault.tick(captain, leader, tactics, now);
                    assert.equal(captain.lastDecision?.action, 'siege_clear_crystal',
                        'unflagged on-field leader unable to place HQ enters coverSeal for clear_crystal');
                    assert.equal(captain.lastDecision.targetId, offRouteTower.fetchId());
                    assert.deepEqual(captain.siegeCrystalReturn, gludio.hall,
                        'unflagged coverSeal records the hall anchor for post-crystal return');
                    assert.equal(moves.length, 1);
                    assert.equal(moves[0].pathMaxNodes, 18000, 'initial approachTower search uses standard budget');
                    captain.lastPathfinding = { at: Date.now(), routeUsable: false, maxNodes: 18000, requestedTo: position(offRouteTower) };
                    captain.siegeMoveAgainAt = 0;
                    delete captain.siegeDestination;
                    moves.length = 0;
                    Assault.tick(captain, leader, tactics, now);
                    assert.equal(moves.length, 1);
                    assert.equal(moves[0].pathMaxNodes, 54000,
                        'failed 18k path to Tower 2 escalates approachTower to 54,000 nodes');

                    // Positive control: unflagged bot outside battlefield skips coverSeal and returns toward camp.
                    const gludin = require('../src/GameServer/World/TownRespawn').towns.gludin_village;
                    leader.setLocXYZH(gludin);
                    clearMoveState(captain);
                    moves.length = 0;
                    Assault.tick(captain, leader, tactics, now);
                    assert.notEqual(captain.lastDecision?.action, 'siege_clear_crystal',
                        'unflagged bot outside battlefield skips coverSeal');
                    assert.equal(captain.siegeCrystalReturn, undefined);

                    // Flagged (hp > 0 and hp === 0), traveling/rallying, and engraving off-field attackers must all skip coverSeal.
                    for (const [label, hp] of [['flagged hp > 0', savedFlags[clan.id].hp], ['destroyed flag hp === 0', 0]]) {
                        siege.revise(next => { next.battle.flags = { [clan.id]: { ...savedFlags[clan.id], hp } }; });
                        leader.setLocXYZH(gludin);
                        clearMoveState(captain);
                        delete captain.siegeSealRole;
                        delete captain.siegeTravel;
                        moves.length = 0;
                        Assault.tick(captain, leader, tactics, now);
                        assert.equal(captain.siegeSealRole, undefined, `${label} off-field bot skips coverSeal`);
                        assert.notEqual(captain.lastDecision?.action, 'siege_clear_crystal');
                        assert(captain.siegeMarch, `${label} off-field bot routes via Travel.returnToCamp instead of coverSeal`);

                        // Positive control: same bot on battlefield enters coverSeal.
                        leader.setLocXYZH(gludio.seal);
                        clearMoveState(captain);
                        delete captain.siegeSealRole;
                        delete captain.siegeTravel;
                        Assault.tick(captain, leader, tactics, now);
                        assert.equal(captain.lastDecision?.action, 'siege_clear_crystal',
                            `${label} on-field bot enters coverSeal`);
                    }
                    // On-field flagged bot still skips coverSeal while siegeMarch or unarrived siegeRally is active.
                    siege.revise(next => { next.battle.flags = savedFlags; });
                    leader.setLocXYZH(gludio.seal);
                    clearMoveState(captain);
                    delete captain.siegeSealRole;
                    captain.siegeMarch = { road: { waypoints: [gludio.camp] }, index: 0, retryAt: 0 };
                    Assault.tick(captain, leader, tactics, now);
                    assert.equal(captain.siegeSealRole, undefined, 'flagged bot with active siegeMarch skips coverSeal');
                    clearMoveState(captain);
                    captain.siegeRally = { arrived: false };
                    Assault.tick(captain, leader, tactics, now);
                    assert.equal(captain.siegeSealRole, undefined, 'flagged bot with unarrived siegeRally skips coverSeal');
                    captain.siegeRally.arrived = true;
                    Assault.tick(captain, leader, tactics, now);
                    assert.equal(captain.lastDecision?.action, 'siege_clear_crystal',
                        'positive control: flagged bot enters coverSeal once march and rally are complete');
                    delete captain.siegeRally;

                    // Engraving phase: off-field attacker skips coverSeal and uses Travel.returnToCamp; on-field positive control enters coverSeal.
                    const savedCast = leader.attack.activeCast;
                    const savedEngMove = engineer.actor.moveTo;
                    try {
                        leader.setLocXYZH(gludio.seal);
                        leader.attack.activeCast = { skill: seal, target: artifact };
                        engineer.actor.moveTo = () => {};
                        engineer.actor.setLocXYZH(gludin);
                        clearMoveState(engineer);
                        delete engineer.siegeSealRole;
                        delete engineer.siegeTravel;
                        Assault.tick(engineer, engineer.actor, tactics, now);
                        assert.equal(engineer.siegeSealRole, undefined,
                            'off-field attacker skips coverSeal even while leader is engraving');
                        assert(engineer.siegeMarch, 'off-field attacker routes via Travel.returnToCamp during engraving');

                        engineer.actor.setLocXYZH(gludio.seal);
                        clearMoveState(engineer);
                        delete engineer.siegeSealRole;
                        delete engineer.siegeTravel;
                        Assault.tick(engineer, engineer.actor, tactics, now);
                        assert(engineer.siegeSealRole,
                            'positive control: on-field attacker enters coverSeal while leader is engraving');
                    } finally {
                        leader.attack.activeCast = savedCast;
                        engineer.actor.moveTo = savedEngMove;
                        clearMoveState(engineer);
                        delete engineer.siegeSealRole;
                        delete engineer.siegeTravel;
                        siege.revise(next => { next.battle.flags = {}; });
                    }

                    // Command-party healer inside castle while leader is alive off-field (Gludin) must NOT enter coverSeal
                    // or chase leader to Gludin; positive control enters siege_cover_healer once leader is on battlefield.
                    const savedParties = siege.state.botAttacks[clan.id].parties;
                    const savedCaptainParty = captain.botSiegeParty;
                    const savedEngineerParty = engineer.botSiegeParty;
                    const savedEngineerClass = engineer.actor.fetchClassId();
                    try {
                        const cmdParty = [captainId, engineer.actor.fetchId()];
                        siege.revise(next => { next.battle.flags = {}; next.botAttacks[clan.id].parties = [cmdParty]; });
                        captain.botSiegeParty = engineer.botSiegeParty = cmdParty;
                        engineer.actor.setClassId(16);
                        engineer.actor.setLocXYZH(gludio.seal);
                        const healerMoves = [];
                        engineer.actor.moveTo = coords => { healerMoves.push(coords); };

                        leader.setLocXYZH(gludin);
                        clearMoveState(engineer);
                        Assault.tick(engineer, engineer.actor, tactics, now);
                        assert.notEqual(engineer.lastDecision?.action, 'siege_cover_healer',
                            'unflagged command-party healer does not enter coverSeal while leader is off-field in Gludin');
                        assert.equal(healerMoves.some(entry => distance(entry.to, gludin) < 200), false,
                            'healer never pathfinds toward off-field leader in Gludin');

                        // Defense-in-depth: even with a clan flag up, coverSeal escort guard refuses off-field leader.
                        siege.revise(next => { next.battle.flags = savedFlags; });
                        clearMoveState(engineer);
                        healerMoves.length = 0;
                        Assault.tick(engineer, engineer.actor, tactics, now);
                        assert.notEqual(engineer.lastDecision?.action, 'siege_cover_healer',
                            'flagged command-party healer does not chase off-field leader to Gludin');
                        assert.equal(healerMoves.some(entry => distance(entry.to, gludin) < 200), false);

                        // Positive control: once unflagged leader is back on battlefield, command-party healer enters siege_cover_healer.
                        siege.revise(next => { next.battle.flags = {}; });
                        leader.setLocXYZH(gludio.hall);
                        clearMoveState(engineer);
                        healerMoves.length = 0;
                        Assault.tick(engineer, engineer.actor, tactics, now);
                        assert.equal(engineer.lastDecision?.action, 'siege_cover_healer',
                            'command-party healer enters coverSeal once unflagged leader is on battlefield');
                        assert(healerMoves.some(entry => distance(entry.to, gludio.hall) < 20),
                            'healer closes on on-field leader');
                    } finally {
                        siege.revise(next => { next.battle.flags = {}; next.botAttacks[clan.id].parties = savedParties; });
                        captain.botSiegeParty = savedCaptainParty;
                        engineer.botSiegeParty = savedEngineerParty;
                        engineer.actor.setClassId(savedEngineerClass);
                        engineer.actor.moveTo = savedEngineerMove;
                    }

                    // Defense-in-depth fallback: when coverSeal is skipped (leader offline), tower target still uses approachTower + siegeCrystalReturn.
                    const engMoves = [];
                    engineer.actor.moveTo = coords => { engMoves.push(coords); };
                    engineer.actor.setLocXYZH(gludio.seal);
                    clearMoveState(engineer);
                    World.registeredActorById = id => id === engineer.actor.fetchId() ? { session: engineer, actor: engineer.actor } : null;
                    Assault.tick(engineer, engineer.actor, tactics, now);
                    assert.deepEqual(engineer.siegeCrystalReturn, gludio.hall,
                        'fallback clear_crystal records siegeCrystalReturn before approachTower');
                    assert.equal(engMoves.length, 1);
                    assert.equal(engMoves[0].pathMaxNodes, 18000);
                    engineer.lastPathfinding = { at: Date.now(), routeUsable: false, maxNodes: 18000, requestedTo: position(offRouteTower) };
                    engineer.siegeMoveAgainAt = 0;
                    delete engineer.siegeDestination;
                    engMoves.length = 0;
                    Assault.tick(engineer, engineer.actor, tactics, now);
                    assert.equal(engMoves.length, 1);
                    assert.equal(engMoves[0].pathMaxNodes, 54000,
                        'fallback tower path escalates approachTower to 54,000 nodes');

                    // Fallback post-crystal return uses 120,000-node budget back to hall anchor.
                    siege.revise(next => { next.battle.towers[offRouteTower.siegeKey] = 0; });
                    engineer.actor.setLocXYZH(position(offRouteTower));
                    engineer.siegeMoveAgainAt = 0;
                    delete engineer.siegeDestination;
                    engMoves.length = 0;
                    Assault.tick(engineer, engineer.actor, tactics, now);
                    assert.equal(engMoves.length, 1);
                    assert.equal(engMoves[0].pathMaxNodes, 120000,
                        'fallback siegeCrystalReturn routes back to hall anchor with 120,000 nodes');
                    assert.equal(distance(engMoves[0].to, gludio.hall), 0);
                } finally {
                    siege.revise(next => {
                        next.battle.flags = savedFlags;
                        delete next.battle.towers[offRouteTower.siegeKey];
                    });
                    gemStack.setAmount(savedGemAmount);
                    leader.moveTo = savedLeaderMove;
                    engineer.actor.moveTo = savedEngineerMove;
                    engineer.actor.setLocXYZH(savedEngineerPos);
                    World.registeredActorById = savedRegistered;
                    World.fetchNpcsInRadius = nearbyGuards;
                    clearMoveState(captain);
                    clearMoveState(engineer);
                }
                leader.setLocXYZH(position(offRouteTower));
                leader.attack.hit(captain, leader, offRouteTower, offRouteTower.fetchHp());
                assert.equal(require('../src/GameServer/Siege/CastleServices').massDelay(siege), 480000);
            }
        }
        assert(hasRoute(gludio.inner.inside, gludio.hall));
        assert(hasRoute(gludio.hall, gludio.seal));
        const pocket = { locX: -18216, locY: 110585, locZ: -2560 };
        leader.setLocXYZH(pocket);
        captain.lastPathfinding = { at: now, routeUsable: false, requestedTo: gludio.seal };
        assert(require('../src/GameServer/Siege/BotSiegeMovement').recoverGateFloor(captain, leader, now),
            'the leader can recover from the isolated lower layer of the breached inner gate');
        assert.equal(leader.fetchLocZ(), -2512);
        assert(hasRoute({ ...pocket, locZ: leader.fetchLocZ() }, gludio.seal), 'the recovered leader can walk to the artifact');
        leader.setLocXYZH(gludio.seal);
        // The fixture placed the leader directly at the altar after the crystal hit.
        delete captain.siegeCrystalReturn;
        assert(offRouteTower.isDead());
        assert.equal(Siege.castFailure(leader, artifact, seal), null);
        const nearby = World.fetchNpcsInRadius;
        const campHp = siege.state.battle.flags[clan.id].hp;
        World.fetchNpcsInRadius = () => [];
        try {
            siege.revise(next => { next.battle.flags[clan.id].hp = 0; });
            const { sealRoomThreats } = require('../src/GameServer/Siege/BotSiegeTargets');
            // Surviving seal-hall attackers must still see seal-room threats and clear them when the leader is off-field or offline.
            const baselineThreats = sealRoomThreats(siege, leader, gludio.seal, gludio.sealHall);
            assert(baselineThreats.length > 0, 'positive control: on-field leader detects seal-room guards');
            const gludinTown = require('../src/GameServer/World/TownRespawn').towns.gludin_village;
            const savedReg = World.registeredActorById;
            try {
                leader.setLocXYZH(gludinTown);
                const offFieldThreats = sealRoomThreats(siege, leader, gludio.seal, gludio.sealHall);
                assert.deepEqual(offFieldThreats.map(t => t.fetchId()), baselineThreats.map(t => t.fetchId()),
                    'off-field leader still detects seal-room threats');
                engineer.actor.setLocXYZH(gludio.seal);
                let wingFocus;
                Assault.tick(engineer, engineer.actor, { executeCombat(_session, _bot, target) { wingFocus = target; } }, now);
                assert.equal(engineer.lastDecision.action, 'siege_clear_seal_room',
                    'surviving wing attacker clears seal room while leader is respawned in town');
                assert.equal(wingFocus, baselineThreats[0]);

                const offlineThreats = sealRoomThreats(siege, null, gludio.seal, gludio.sealHall, clan.id);
                assert.deepEqual(offlineThreats.map(t => t.fetchId()), baselineThreats.map(t => t.fetchId()),
                    'offline/null leader still detects seal-room threats via attacking clanId');
                World.registeredActorById = id => id === captainId ? null : savedReg.call(World, id);
                wingFocus = null;
                Assault.tick(engineer, engineer.actor, { executeCombat(_session, _bot, target) { wingFocus = target; } }, now);
                assert.equal(engineer.lastDecision.action, 'siege_clear_seal_room',
                    'surviving wing attacker clears seal room while leader is offline');
                assert.equal(wingFocus, baselineThreats[0]);

                // Negative controls: no leader/clanId or unregistered clan returns [].
                assert.deepEqual(sealRoomThreats(siege, null, gludio.seal, gludio.sealHall), []);
                assert.deepEqual(sealRoomThreats(siege, null, gludio.seal, gludio.sealHall, 999999), []);
            } finally {
                World.registeredActorById = savedReg;
                leader.setLocXYZH(gludio.seal);
            }
            let threats;
            let cleared = 0;
            while ((threats = sealRoomThreats(siege, leader, gludio.seal, gludio.sealHall)).length) {
                const guard = threats[0];
                let focus;
                Assault.tick(captain, leader, { executeCombat(_session, _bot, target) { focus = target; } }, now);
                if (threats.length <= 2) {
                    if (threats.length === 1) {
                        // With <= 2 threats, an alive off-field leader and off-field command escort must NOT assign
                        // teleportParty and pull the surviving seal-hall wing off siege_clear_seal_room.
                        const savedSealParties = siege.state.botAttacks[clan.id].parties;
                        const savedEngParty = engineer.botSiegeParty;
                        const savedRegFn = World.registeredActorById;
                        const savedEngMoveFn = engineer.actor.moveTo;
                        const escortId = 2000998;
                        let escortPos = gludinTown;
                        const escortActor = {
                            fetchId: () => escortId,
                            fetchClassId: () => 2,
                            fetchIsOnline: () => true,
                            isDead: () => false,
                            fetchLocX: () => escortPos.locX,
                            fetchLocY: () => escortPos.locY,
                            fetchLocZ: () => escortPos.locZ,
                            state: { fetchDead: () => false },
                            skillset: { fetchSkills: () => [], skills: [] }
                        };
                        try {
                            const wingParty = [engineer.actor.fetchId()];
                            siege.revise(next => { next.botAttacks[clan.id].parties = [[captainId, escortId], wingParty]; });
                            engineer.botSiegeParty = wingParty;
                            engineer.actor.moveTo = () => {};
                            World.registeredActorById = id => id === escortId ? { session: {}, actor: escortActor } : savedRegFn.call(World, id);
                            leader.setLocXYZH(gludinTown);
                            engineer.actor.setLocXYZH(gludio.seal);
                            let offFieldFocus = null;
                            Assault.tick(engineer, engineer.actor, { executeCombat(_session, _bot, target) { offFieldFocus = target; } }, now);
                            assert.equal(engineer.lastDecision.action, 'siege_clear_seal_room',
                                'off-field leader and command escort do not assign teleportParty while threats remain');
                            assert.equal(offFieldFocus, guard);

                            // Positive control: once leader and command escort are on-field, wing party takes siege_hold_teleport.
                            leader.setLocXYZH(gludio.seal);
                            escortPos = gludio.seal;
                            Assault.tick(engineer, engineer.actor, tactics, now);
                            assert.equal(engineer.lastDecision.action, 'siege_hold_teleport',
                                'positive control: on-field leader and command escort assign wing to siege_hold_teleport');
                        } finally {
                            World.registeredActorById = savedRegFn;
                            leader.setLocXYZH(gludio.seal);
                            siege.revise(next => { next.botAttacks[clan.id].parties = savedSealParties; });
                            engineer.botSiegeParty = savedEngParty;
                            engineer.actor.moveTo = savedEngMoveFn;
                            delete engineer.siegeSealRole;
                        }
                    }
                    assert.equal(captain.lastDecision.action, 'siege_prepare_seal');
                    assert.equal(invoke('GameServer/Bot/BotAI').calculateNextTickDelay(captain), 1000,
                        'a staged leader checks the hall again before an ambient tick would fire');
                    engineer.actor.setLocXYZH(gludio.seal);
                    Assault.tick(engineer, engineer.actor, { executeCombat(_session, _bot, target) { focus = target; } }, now);
                    assert.equal(engineer.lastDecision.action, 'siege_clear_seal_room', 'a lone wing stays to finish the last threat');
                } else {
                    assert.equal(captain.lastDecision.action, 'siege_clear_seal_room');
                }
                assert.equal(focus, guard);
                assert(!leader.attack.activeCast);
                guard.setHp(0);
                cleared++;
            }
            assert(cleared > 0, 'guards who can hit the altar from outside the hall zone must also be cleared');
            // Unflagged attacker returning from dead Tower 2 uses 120k-node siegeCrystalReturn and casts SEAL.
            const savedSealFlags = { ...siege.state.battle.flags };
            const sealGemStack = leader.backpack.fetchItemFromSelfId(2131);
            const savedSealGems = sealGemStack.fetchAmount();
            const savedSealMove = leader.moveTo;
            try {
                const tower2Pos = position(offRouteTower);
                assert(Geo.findPath(tower2Pos.locX, tower2Pos.locY, tower2Pos.locZ,
                    gludio.hall.locX, gludio.hall.locY, gludio.hall.locZ, 120000),
                    '120k-node return route from Gludio Tower 2 reaches the hall anchor');
                siege.revise(next => { next.battle.flags = {}; });
                sealGemStack.setAmount(0);
                const returnMoves = [];
                leader.moveTo = coords => { returnMoves.push(coords); };
                leader.setLocXYZH(tower2Pos);
                leader.automation.abortMovement(leader);
                delete captain.pendingPathRequest;
                captain.siegeCrystalReturn = gludio.hall;
                delete captain.siegeSealRole;
                delete captain.siegeDestination;
                captain.siegeMoveAgainAt = 0;

                // Dying at Tower 2 preserves siegeCrystalReturn during deathWaitMs so in-place resurrection still returns at 120k.
                leader.setHp(0);
                leader.state.setDead(true);
                assert.equal(leader.isDead(), true);
                Assault.tick(captain, leader, tactics, now);
                assert.equal(captain.siegeDeadAt, now, 'dead tick records siegeDeadAt inside deathWaitMs');
                assert.deepEqual(captain.siegeCrystalReturn, gludio.hall,
                    'dead bot at Tower 2 preserves siegeCrystalReturn during resurrection wait window');
                leader.state.setDead(false);
                leader.fillupHp();
                Assault.tick(captain, leader, tactics, now + 1000);
                assert.equal(captain.lastDecision?.action, 'siege_seal',
                    'unflagged leader enters coverSeal after in-place resurrection at dead Tower 2');
                assert.equal(returnMoves.length, 1);
                assert.equal(returnMoves[0].pathMaxNodes, 120000,
                    'unflagged coverSeal returns from Tower 2 with 120,000-node budget');
                assert.equal(distance(returnMoves[0].to, gludio.hall), 0);

                // RestartPoint after deathWaitMs clears siegeCrystalReturn.
                const restartPoint = require('../src/GameServer/Network/Request/RestartPoint');
                const restartStub = mock.method(restartPoint, 'consume', () => {});
                try {
                    captain.siegeCrystalReturn = gludio.hall;
                    captain.siegeDeadAt = now - 15000;
                    leader.setHp(0);
                    leader.state.setDead(true);
                    Assault.tick(captain, leader, tactics, now);
                    assert.equal(restartStub.mock.calls.length, 1, 'RestartPoint fires after deathWaitMs');
                    assert.equal(captain.siegeCrystalReturn, undefined,
                        'RestartPoint clears stale siegeCrystalReturn');
                } finally {
                    restartStub.mock.restore();
                    leader.state.setDead(false);
                    leader.fillupHp();
                    captain.siegeDeadAt = null;
                }

                // Exiting castleGrounds without dying clears stale siegeCrystalReturn so gate approach runs instead.
                leader.setLocXYZH(gludio.camp);
                captain.siegeCrystalReturn = gludio.hall;
                delete captain.siegeDestination;
                captain.siegeMoveAgainAt = 0;
                returnMoves.length = 0;
                Assault.tick(captain, leader, tactics, now);
                assert.equal(captain.siegeCrystalReturn, undefined,
                    'leaving castleGrounds clears stale siegeCrystalReturn');
                assert.equal(returnMoves.length, 1);
                assert.notEqual(returnMoves[0].pathMaxNodes, 120000,
                    'outside castleGrounds uses normal gate approach instead of 120k crystal return');

                leader.setLocXYZH(gludio.hall);
                captain.siegeCrystalReturn = gludio.hall;
                delete captain.siegeDestination;
                captain.siegeMoveAgainAt = 0;
                returnMoves.length = 0;
                Assault.tick(captain, leader, tactics, now);
                assert.equal(captain.siegeCrystalReturn, undefined,
                    'reaching hall anchor clears siegeCrystalReturn');
                assert.equal(returnMoves.length, 1);
                assert.equal(distance(returnMoves[0].to, gludio.seal), 0,
                    'unflagged leader advances from hall anchor to the seal landing');

                leader.setLocXYZH(gludio.seal);
                delete captain.siegeDestination;
                captain.siegeMoveAgainAt = 0;
                Assault.tick(captain, leader, tactics, now);
                assert.equal(leader.attack.activeCast?.skill.fetchSelfId(), 246,
                    'unflagged leader casts SEAL after returning from Tower 2');
            } finally {
                leader.attack.abortCast(captain, leader);
                leader.skillReuseUntil.clear();
                pending.length = 0;
                siege.revise(next => { next.battle.flags = savedSealFlags; });
                sealGemStack.setAmount(savedSealGems);
                leader.moveTo = savedSealMove;
                leader.setLocXYZH(gludio.seal);
                delete captain.siegeSealRole;
                delete captain.siegeCrystalReturn;
                delete captain.siegeDestination;
                captain.siegeMoveAgainAt = 0;
            }
            Assault.tick(captain, leader, tactics, now);
        } finally {
            siege.revise(next => { next.battle.flags[clan.id].hp = campHp; });
            World.fetchNpcsInRadius = nearby;
        }
        assert.equal(leader.attack.activeCast?.skill.fetchSelfId(), 246, 'AI starts the seal from the reachable landing');
        const originalGroups = siege.state.botAttacks[clan.id].parties;
        const moveCover = engineer.actor.moveTo;
        const originalParty = captain.botSiegeParty;
        const originalEngineerParty = engineer.botSiegeParty;
        const originalClass = engineer.actor.fetchClassId();
        try {
            const escort = [captainId, engineer.actor.fetchId()];
            siege.revise(next => { next.botAttacks[clan.id].parties = [escort]; });
            engineer.botSiegeParty = captain.botSiegeParty = escort;
            engineer.actor.setClassId(16);
            engineer.actor.setLocXYZH(gludio.hall);
            let destination;
            engineer.actor.moveTo = ({ to }) => { destination = to; };
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(engineer.lastDecision.action, 'siege_cover_healer');
            assert(distance(destination, position(leader)) < 10, 'the healer closes on the engraving leader');

            const wing = [engineer.actor.fetchId()];
            siege.revise(next => { next.botAttacks[clan.id].parties = [[captainId], wing]; });
            engineer.botSiegeParty = wing;
            engineer.actor.setLocXYZH(gludio.seal);
            Assault.tick(engineer, engineer.actor, tactics, now);
            assert.equal(engineer.lastDecision.action, 'siege_hold_teleport');
            assert.deepEqual(destination, gludio.teleportApproach, 'the same approach stays covered during engraving');
        } finally {
            engineer.actor.moveTo = moveCover;
            engineer.actor.setClassId(originalClass);
            engineer.botSiegeParty = originalEngineerParty;
            captain.botSiegeParty = originalParty;
            siege.revise(next => { next.botAttacks[clan.id].parties = originalGroups; });
        }
        pending.shift()();
        assert.equal(Siege.castleFor(clan.id), 1);
        assert.equal(Siege.active(), false);
        assert.equal(siege.state.botGarrison.clanId, clan.id);
        siege.tick();
        assert.equal(store.loadCastleSiege(GLUDIO.id).residence.tax, 15, 'the bot owner sets the tax after winning the siege');
        assert.equal(overwhelmed(25, 20, { hp: 0 }), false);
        assert.equal(overwhelmed(25, 21, { hp: 0 }), true);
        assert.equal(overwhelmed(25, 25, { hp: 1 }), false);
        assert.equal(overwhelmed(25, 25, undefined), false);

        Siege.stop(World);
        const nextStart = now + 120000;
        store.saveCastleSiege(1, { startsAt: nextStart, endsAt: nextStart + 7200000, owner: 0, registrations: {}, battle: null });
        Siege.start(World, store, config, () => now);
        const lost = Siege.battlefield(1);
        assert(lost.enlistBots(clan, party, [party], party));
        now = nextStart;
        Siege.tick();
        const guard = lost.guards.values().next().value;
        const coords = position(guard);
        lost.revise(next => { next.battle.flags[clan.id] = { position: coords, hp: 100 }; });
        lost.spawnFlag(clan.id, lost.state.battle.flags[clan.id]);
        const vulnerable = object('flag', clan.id);
        assert(Siege.canGuardAttack(guard, vulnerable));
        guard.hit(captain, vulnerable, 100);
        assert.equal(lost.state.battle.flags[clan.id].hp, 0);
        leader.setLocXYZH(exitRestart());
        const retreat = {};
        Assault.stage(lost, now, retreat, clan.id);
        assert.equal(lost.active(), true);
        Assault.stage(lost, now + 60000, retreat, clan.id);
        assert.equal(lost.active(), false, 'flag loss plus roster dispersal ends the siege after regroup time');
        console.log('Bot siege native headquarters, golem upkeep, seal and defeat passed');
    } finally {
        World.registeredActorById = oldRegistered;
        Siege.stop(World);
        leader.destructor();
        other.actor.destructor();
        engineer.actor.destructor();
        clans.delete(clan.id);
    }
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

async function verifyGiranApproach(siege, bot, rival, route) {
    const Assault = require('../src/GameServer/Siege/BotAssault');
    const { selectRival } = require('../src/GameServer/Siege/BotSiegeTargets');
    const xyz = p => [p.locX, p.locY, p.locZ];
    const bridge = { locX: 111806, locY: 144773, locZ: -2824 };
    const wall = { locX: 112581, locY: 145139, locZ: -2448 };
    const start = position(bot.actor);
    const enemyStart = position(rival.actor);
    const skills = bot.actor.skillset.skills;
    const moves = mock.method(bot.actor, 'moveTo', NOOP);
    // Isolate the clan defender from the NPC garrison of this unowned castle.
    const guards = mock.method(World, 'fetchNpcsInRadius', () => []);
    const arrow = mock.method(bot.actor.attack, 'meleeHit', NOOP);
    let reach = 900;
    const bow = mock.method(bot.actor.backpack, 'fetchEquippedWeapon', () => reach
        ? { fetchKind: () => 'Weapon.Bow', fetchAttackRange: () => reach } : null);
    bot.botSiegeCastleId = siege.definition.id;
    bot.botSiegeParty = [bot.actor.fetchId()];
    try {
        rival.actor.setLocXYZH(wall);
        bot.actor.setLocXYZH(bridge);
        assert(Geo.hasLineOfSight(...xyz(bridge), ...xyz(wall)));
        assert(!Geo.canWalkStraight(...xyz(bridge), ...xyz(wall)));
        bot.actor.setClassId(9);
        const Automation = invoke('GameServer/Automation');
        const combat = invoke('GameServer/Bot/BotAI');
        assert(Assault.tick(bot, bot.actor, combat, now));
        await new Promise(setImmediate);
        assert.equal(moves.mock.callCount(), 0, 'a native bow attack must not request a path onto the wall');
        assert.equal(arrow.mock.calls[0]?.arguments[1], rival.actor, 'the shot reaches the attack handler');
        assert(!Automation.needsGeodataApproach(bot, bot.actor, rival.actor, reach));
        assert(Automation.needsGeodataApproach(bot, bot.actor, rival.actor), 'other actions still require a walkable route');
        assert.equal(bot.actor.automation.scheduleAction(bot, bot.actor, rival.actor, 700,
            () => assert.fail('out-of-range arrow'), { action: 'attack', collisionAware: true }), false);
        assert.equal(moves.mock.callCount(), 0, 'a repeat shot beyond bow range cannot start a chase');
        bot.actor.setClassId(12);
        reach = 0;
        bot.actor.skillset.populateSnapshot([{ selfId: 1230, level: 1 }]);
        assert(Assault.tick(bot, bot.actor, combat, now));
        await new Promise(setImmediate);
        assert.equal(bot.actor.attack.activeCast?.target, rival.actor, 'a mage casts from the bridge onto the wall');
        bot.actor.attack.abortCast(bot, bot.actor);
        bot.actor.skillset.skills = skills;
        bot.actor.setClassId(9);
        reach = 900;
        let shot;
        const ai = { executePvPCombat(_session, _actor, target, _generics, options) {
            shot = { target, options };
            return false;
        } };
        assert(Assault.tick(bot, bot.actor, ai, now));
        assert.equal(shot?.target, rival.actor);
        assert(shot.options.inRangeOnly && shot.options.holdPosition, 'shoot uphill without chasing a defender onto the wall');
        assert.deepEqual(moves.mock.calls.at(-1)?.arguments[0].to, route.bridgeEntry,
            'if combat rejects the shot, keep advancing');
        bot.siegeMoveAgainAt = 0;
        reach = 700;
        assert.equal(selectRival(siege, bot, bot.actor, now), undefined, 'a short bow cannot reach the wall yet');
        reach = 0;
        bot.actor.setClassId(57);
        assert.equal(selectRival(siege, bot, bot.actor, now), undefined, 'a melee fighter ignores the visible wall post');
        const step = () => {
            const before = moves.mock.callCount();
            assert(Assault.tick(bot, bot.actor, ai, now));
            assert.equal(moves.mock.callCount(), before + 1);
            const { from, to, pathMaxNodes } = moves.mock.calls.at(-1).arguments[0];
            assert.equal(pathMaxNodes, 18000);
            const path = Geo.findPath(...xyz(from), ...xyz(to), pathMaxNodes);
            assert(path?.length && distance(path.at(-1), to) <= 18, 'each Giran approach leg reaches its waypoint');
            bot.actor.setLocXYZH(to);
            return to;
        };
        assert.deepEqual(step(), route.bridgeEntry, 'losing the wall shot releases the fighter to the bridge');
        assert(!bot.siegePvpFocus);
        for (const camp of [{ locX: 111538, locY: 148090, locZ: -3208 }, { locX: 111760, locY: 140659, locZ: -3344 }]) {
            bot.actor.setLocXYZH(camp);
            step();
            assert.deepEqual(step(), route.bridgeEntry);
        }
        const profile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(siege.definition.id);
        bot.actor.setLocXYZH(profile.hall);
        rival.actor.setLocXYZH(profile.seal);
        assert(!Geo.canWalkStraight(...xyz(profile.hall), ...xyz(profile.seal)));
        assert(Geo.findPath(...xyz(profile.hall), ...xyz(profile.seal), 18000)?.length);
        assert.equal(selectRival(siege, bot, bot.actor, now), rival.actor,
            'a melee fighter can follow the stairs to a visible opponent in the seal hall');
    } finally {
        bot.actor.skillset.skills = skills;
        arrow.mock.restore();
        guards.mock.restore();
        moves.mock.restore();
        bow.mock.restore();
        bot.actor.setClassId(57);
        bot.actor.setLocXYZH(start);
        rival.actor.setLocXYZH(enemyStart);
        delete bot.botSiegeCastleId;
        delete bot.botSiegeParty;
        delete bot.siegeDestination;
        delete bot.siegeMoveAgainAt;
        delete bot.siegePvpFocus;
    }
}

async function verifyRivalClan(store, clans, castle, mode) {
    const Director = require('../src/GameServer/Siege/BotSiege');
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    const { selectRival, flagRaidOrder } = require('../src/GameServer/Siege/BotSiegeTargets');
    const autonomous = mode === 'bot';
    const registered = mode !== 'guest';
    const population = invoke('GameServer/Bot/Population/PopulationService');
    const profile = profileFor(castle.id);
    const route = profile.approaches.find(approach => !approach.golem);
    const camp = profile.camp;
    const suffix = `${castle.name}${mode}`;
    async function createSession(account, name, clanId, coords) {
        await store.createAccount(account, 'fixture');
        const { insertId } = await store.createCharacter(account, {
            name, race: 4, classId: 57, maxHp: 2000, maxMp: 2000, sex: 0, face: 0, hair: 0, hairColor: 0, ...coords
        });
        const session = player(insertId, clanId, coords, account);
        session.fetchAccountId = () => account;
        return session;
    }
    const bot = await createSession(`bot_siege_${suffix}`, `Bot${suffix}`, 3, camp);
    const rival = await createSession(`${autonomous ? 'bot' : 'player'}_rival_${suffix}`, `Rival${suffix}`, 4, camp);
    const botId = bot.actor.fetchId();
    const rivalId = rival.actor.fetchId();
    const clan = { id: 3, level: 4, name: 'Assault', leaderId: botId, members: [{ id: botId }] };
    const challenger = { id: 4, level: 4, name: 'Challenger', leaderId: rivalId, members: [{ id: rivalId }] };
    clans.set(clan.id, clan);
    clans.set(challenger.id, challenger);

    const startsAt = now + 120000;
    store.saveCastleSiege(castle.id, { startsAt, endsAt: startsAt + 7200000, owner: 0, registrations: {}, battle: null });
    const oldRandom = Math.random;
    const populationWasStarted = population.started;
    const additionalSessions = [];
    let director;
    let rivalDirector;
    try {
        Siege.start(World, store, config, () => now);
        const siege = Siege.battlefield(castle.id);
        const enlist = () => siege.enlistBots(clan, [botId], [[botId]], [], [], { door: route.door, useGolem: false });
        const rivalApply = action => Siege.apply(rival.actor, action, 0, castle.id);

        if (mode === 'player') assert.equal(rivalApply('attack'), 'Registered as an attacker.');
        assert.equal(enlist(), true);
        if (autonomous) {
            assert(siege.enlistBots(challenger, [rivalId], [[rivalId]], [], [], { door: route.door, useGolem: false }));
            assert(distance(siege.state.botAttacks[clan.id].camp, siege.state.botAttacks[challenger.id].camp) >= 2400);
            assert.deepEqual(Object.keys(store.loadCastleSiege(castle.id).botAttacks), [String(clan.id), String(challenger.id)]);
        }

        for (const session of [bot, rival]) {
            session.actor.setIsOnline(true);
            World.insertUser(session);
        }
        now = startsAt;
        Siege.tick();
        assert.equal(Siege.participant(bot.actor), 'attacker');
        assert.equal(Siege.participant(rival.actor), registered ? 'attacker' : false);
        assert.equal(Siege.enemies(rival.actor, bot.actor), registered);
        const gate = siege.doors.get(route.door);
        assert.equal(Siege.canHarm(rival.actor, gate), registered);
        const headquarters = { position: camp, hp: 1000 };
        siege.revise(next => { next.battle.flags[clan.id] = headquarters; });
        siege.spawnFlag(clan.id, headquarters);
        assert.equal(Siege.canHarm(rival.actor, object('flag', clan.id)), registered);
        if (castle.name === 'Giran' && mode === 'player') await verifyGiranApproach(siege, bot, rival, route);
        if (autonomous) {
            const rivalFlag = { position: siege.state.botAttacks[challenger.id].camp, hp: 1000 };
            siege.revise(next => { next.battle.flags[challenger.id] = rivalFlag; });
            siege.spawnFlag(challenger.id, rivalFlag);

            const party = [botId];
            const assault = siege.state.botAttacks[clan.id];
            const extra = player(2000802, challenger.id, camp);
            const reserve = player(2000803, clan.id, rivalFlag.position, 'bot_siege_flag_reserve');
            for (const session of [extra, reserve]) {
                session.fetchAccountId = () => session.accountId;
                session.actor.setIsOnline(true);
                World.insertUser(session);
                additionalSessions.push(session);
            }
            rival.actor.setClassId(5);
            for (const classId of [12, 17, 16]) {
                extra.actor.setClassId(classId);
                assert.equal(selectRival(siege, bot, bot.actor, now), extra.actor, 'PvP targets an exposed caster ahead of a tank');
            }
            rival.actor.setClassId(12);
            bot.siegePvpFocus = { id: rivalId, until: now + 4000 };
            for (const classId of [17, 16]) {
                extra.actor.setClassId(classId);
                assert.equal(selectRival(siege, bot, bot.actor, now, { fromWall: true }), extra.actor,
                    'wall fire switches from a damage mage to an exposed support');
            }
            rival.actor.setClassId(17);
            assert.equal(selectRival(siege, bot, bot.actor, now), extra.actor, 'a healer takes priority over a buffer');
            rival.actor.attack.activeCast = { target: bot.actor, skill: { fetchSelfId: () => 1 } };
            assert.equal(selectRival(siege, bot, bot.actor, now, { protect: bot.actor }), rival.actor,
                'an escort intercepts a spell aimed at the protected caster ahead of an idle healer');
            rival.actor.attack.activeCast = null;
            delete bot.siegePvpFocus;
            rival.actor.setClassId(57);

            const reserveId = reserve.actor.fetchId();
            const plan = { ...assault, memberIds: [botId, reserveId], parties: [party, [reserveId]],
                engineers: [reserveId], reserve: [reserveId] };
            const flag = object('flag', challenger.id);
            const raid = { clanId: challenger.id, target: flag, destination: rivalFlag.position };
            for (const group of plan.parties) assert.deepEqual(flagRaidOrder(siege, plan, group, now), raid,
                'every party gets the same objective from the other camp');

            const Assault = require('../src/GameServer/Siege/BotAssault');
            const moveTo = bot.actor.moveTo;
            const generics = invoke(path.actor);
            const attackExec = generics.attackExec;
            const golem = { fetchSelfId: () => 13 };
            const seal = { fetchSelfId: () => 246 };
            try {
                let march;
                bot.actor.moveTo = ({ to }) => { march = to; };
                bot.botSiegeCastleId = castle.id;
                bot.botSiegeParty = party;
                bot.siegeDestination = route.outside;
                bot.siegeFocusId = gate.fetchId();
                siege.revise(next => { next.botAttacks[clan.id] = plan; });
                const progress = { breach: { door: gate, hp: gate.fetchHp(), since: now - 9 * 60000 } };
                Assault.stage(siege, now, progress, clan.id);
                assert.equal(progress.breach, null, 'the gate breach timer pauses during the flag assault');
                assert.equal(Siege.canHarm(bot.actor, gate), false, 'a queued hit cannot advance the gate breach');
                assert.match(Siege.castFailure(bot.actor, bot.actor, golem), /headquarters/i);
                assert.match(Siege.castFailure(bot.actor, [...siege.artifacts][0], seal), /headquarters/i);

                rival.actor.setLocXYZH(rivalFlag.position);
                extra.actor.setLocXYZH(rivalFlag.position);
                assert(Assault.tick(bot, bot.actor, {}, now));
                assert.equal(bot.lastDecision.action, 'siege_enemy_flag');
                assert.equal(bot.lastDecision.targetId, flag.fetchId());
                assert(march && distance(march, rivalFlag.position) <= 350,
                    'the assault leader switches from the gate to the flag or its flank');

                rival.actor.setLocXYZH(camp);
                let opponent;
                const ai = { executePvPCombat(_session, _bot, target) { opponent = target; } };
                assert(Assault.tick(bot, bot.actor, ai, now));
                assert.equal(opponent, rival.actor, 'the fighters still engage an enemy blocking the way');
                rival.actor.setLocXYZH(rivalFlag.position);
                bot.siegeMoveAgainAt = 0;
                march = null;
                assert(Assault.tick(bot, bot.actor, {}, now));
                assert(march && distance(march, rivalFlag.position) <= 350,
                    'the party resumes the march once the path is clear');

                bot.actor.setLocXYZH(rivalFlag.position);
                let structureId;
                generics.attackExec = (_session, _actor, data) => { structureId = data.id; };
                bot.actor.setClassId(5);
                opponent = null;
                assert(Assault.tick(bot, bot.actor, ai, now));
                assert.equal(opponent?.fetchClanId(), challenger.id, 'a tank holds the defenders at the flag');
                bot.actor.setClassId(57);
                assert(Assault.tick(bot, bot.actor, ai, now));
                assert.equal(structureId, flag.fetchId(), 'a fighter with a shot hits the flag even while opponents respawn');
            } finally {
                generics.attackExec = attackExec;
                siege.revise(next => { next.botAttacks[clan.id] = assault; });
                bot.actor.moveTo = moveTo;
                delete bot.botSiegeCastleId;
                delete bot.botSiegeParty;
                delete bot.siegeRivalFlagClan;
                delete bot.siegePvpFocus;
                bot.actor.setLocXYZH(camp);
                rival.actor.setLocXYZH(camp);
            }
            bot.actor.attack.hit(bot, bot.actor, flag, 100);
            assert.equal(flag.fetchHp(), 900, 'the rival flag takes native damage');
            rival.actor.attack.hit(rival, rival.actor, object('flag', clan.id), 100);
            assert.deepEqual(flagRaidOrder(siege, plan, party, now), raid, 'damage to our camp does not divert the flag assault');
            const { creditKill } = require('../src/GameServer/Actor/Generics/ReceivedHit');
            assert.equal(creditKill(bot, bot.actor, rival.actor), null, 'a siege kill carries no ordinary PvP credit');
            const secondRival = 5;
            siege.revise(next => {
                next.battle.flags[challenger.id].hp = 0;
                next.registrations[secondRival] = 'attacker';
                next.battle.flags[secondRival] = { ...rivalFlag, hp: 1000 };
            });
            assert.equal(flagRaidOrder(siege, assault, party, now)?.clanId, secondRival,
                'a second surviving flag still takes priority over the castle');
            assert.equal(Siege.canHarm(bot.actor, gate), false);
            siege.revise(next => {
                delete next.registrations[secondRival];
                delete next.battle.flags[secondRival];
            });
            assert.deepEqual(flagRaidOrder(siege, assault, party, now),
                { clanId: challenger.id, destination: rivalFlag.position, sweep: true },
                'the clan clears the surviving defenders near the destroyed flag');
            extra.actor.setIsOnline(false);
            assert.equal(flagRaidOrder(siege, assault, party, now), null, 'the last destroyed flag releases the attack toward the castle');
            // A small clan responds to a hit on its flag even if no one hit a party member.
            bot.botSiegeParty = party;
            bot.botSiegeCastleId = castle.id;
            let intercepted;
            try {
                assert(Assault.tick(bot, bot.actor, { executePvPCombat(_session, _actor, enemy) { intercepted = enemy; } }, now));
                assert.equal(intercepted, rival.actor);
                assert.equal(bot.siegeGuardDuty, 'flag');
                assert.equal(flagRaidOrder(siege, assault, party, now + 21000, true), null,
                    'after fire stops the squad is released to resume the breach');
            } finally {
                delete bot.botSiegeParty;
                delete bot.botSiegeCastleId;
                delete bot.siegeGuardDuty;
                delete bot.siegePvpFocus;
            }
            assert.equal(Siege.canHarm(bot.actor, gate), true);
            assert.equal(Siege.castFailure(bot.actor, bot.actor, golem), null);
            siege.revise(next => { next.battle.flags[challenger.id].hp = 900; });
        }

        const pending = [];
        const attacker = rival.actor;
        const target = bot.actor;
        Math.random = () => 0;
        attacker.attack.prepareMeleeHit = () => ({ damage: 100, flags: 0 });
        attacker.attack.queueTimer = callback => pending.push(callback);
        attacker.automation.scheduleAction = (_session, _actor, _target, _range, callback) => callback();
        target.setCp(0);
        const hp = target.fetchHp();
        const request = ctrl => invoke(path.actor).attackRequest(rival, attacker, { id: botId, ctrl });
        const breachPolicy = { reactOnly: true, reach: 420, contact: 220 };
        if (registered) {
            assert.equal(selectRival(siege, bot, target, Date.now(), breachPolicy), attacker,
                'opposing breach parties fight on contact even before a hit');
            const castPoint = [[320, 0], [0, 320], [-320, 0], [0, -320]].map(([dx, dy]) => ({
                locX: camp.locX + dx, locY: camp.locY + dy, locZ: camp.locZ
            })).find(p => contains(p, castle.battlefield) && !utils.isInPeaceZone(p.locX, p.locY)
                && Geo.hasLineOfSight(camp.locX, camp.locY, camp.locZ, p.locX, p.locY, p.locZ));
            assert(castPoint, `${castle.name}: visible test point outside melee contact`);
            attacker.setLocXYZH(castPoint);
            assert.equal(selectRival(siege, bot, target, Date.now(), breachPolicy), undefined);
            attacker.attack.activeCast = { skill: { fetchSelfId: () => 13 } };
            assert.equal(selectRival(siege, bot, target, Date.now(), breachPolicy), attacker,
                'a rival summoning a golem is a target beyond contact range without prior aggression');
            attacker.attack.activeCast = null;
            attacker.setLocXYZH(camp);
        }
        if (!registered) {
            assert.equal(selectRival(siege, bot, target, Date.now(), breachPolicy), undefined,
                'a neutral visitor does not become a target by entering the battlefield');
            request(false);
            await new Promise(setImmediate);
            assert.equal(pending.length, 0, 'an unregistered visitor uses normal PvP initiation');
        }
        request(!registered);
        await new Promise(setImmediate);
        assert.equal(pending.length, 2);
        pending.shift()();
        assert.equal(target.fetchHp(), hp - 100);
        assert.equal(attacker.fetchPvpFlag(), registered ? 0 : 1);
        assert(bot.pvpAggressors?.has(rivalId), 'the hit is recorded for the siege AI');

        director = new Director(siege, clan.id);
        population.started = true;
        await director.advance(now);
        assert.equal(siege.state.registrations[clan.id], 'attacker');
        assert(object('flag', clan.id));
        assert.deepEqual(bot.botSiegeParty, [botId]);
        const riposte = [];
        target.attack.prepareMeleeHit = () => ({ damage: 75, flags: 0 });
        target.attack.queueTimer = callback => riposte.push(callback);
        target.automation.scheduleAction = (_session, _actor, _target, _range, callback) => callback();
        attacker.setCp(0);
        const rivalHp = attacker.fetchHp();
        invoke('GameServer/Bot/BotAI').tick(bot);
        assert.equal(bot.lastDecision?.action, 'siege_pvp');
        assert.equal(bot.lastDecision.targetId, rivalId);
        await new Promise(setImmediate);
        assert.equal(riposte.length, 2, 'the siege AI executes a native attack');
        riposte.shift()();
        assert.equal(attacker.fetchHp(), rivalHp - 75);
        if (autonomous) {
            rivalDirector = new Director(siege, challenger.id);
            await rivalDirector.advance(now);
            assert.deepEqual(rival.botSiegeParty, [rivalId]);
            if (castle.id === GLUDIO.id) verifyDefensivePosts(siege);
            const artifact = [...siege.artifacts][0];
            assert(siege.capture(target, artifact));
            assert.equal(siege.state.owner, clan.id);
            assert.equal(siege.state.botGarrison.clanId, clan.id);
            assert.equal(Siege.participant(rival.actor), 'attacker');
            assert.equal(Siege.participant(bot.actor), 'defender');
            if (castle.id === GLUDIO.id) {
                verifyGarrisonPassage(siege, bot, rival, profile);
                await verifyWallFire(bot, rival, profile);
                const escort = additionalSessions[0].actor;
                const participants = [bot.actor, rival.actor, escort];
                const previous = participants.map(position);
                escort.setIsOnline(true);
                for (const actor of participants) actor.setLocXYZH(profile.hall);
                const { sortieFocus, sealThreat, sealRoomThreats } = require('../src/GameServer/Siege/BotSiegeTargets');
                assert(sealRoomThreats(siege, bot.actor, profile.seal, profile.sealHall).length, 'a living hostile inside the hall blocks engraving');
                const offFieldTown = require('../src/GameServer/World/TownRespawn').towns.gludin_village;
                rival.actor.setLocXYZH(offFieldTown);
                const offFieldAttackerThreats = sealRoomThreats(siege, rival.actor, profile.seal, profile.sealHall);
                assert(offFieldAttackerThreats.includes(bot.actor),
                    'off-field attacking leader still detects hostile defenders inside the seal hall');
                rival.actor.setLocXYZH(profile.hall);
                bot.actor.setLocXYZH(offFieldTown);
                const offFieldDefenderThreats = sealRoomThreats(siege, bot.actor, profile.seal, profile.sealHall);
                assert(offFieldDefenderThreats.includes(rival.actor),
                    'off-field defender still detects hostile attackers in the seal hall');
                assert.equal(offFieldDefenderThreats.some(entry => entry.siegeType === 'guard'), false,
                    'off-field defender never treats castle guards as seal-room threats');
                // Allied defending clan is never hostile to an off-field owner defender, while hostile to an off-field attacker;
                // an attacking clan owning another castle is excluded from sealRoomThreats.
                const allyClanId = 999001;
                const allyDefender = player(2000999, allyClanId, profile.hall);
                const savedOrigOwner = siege.state.battle.originalOwner;
                const savedOwnsOther = siege.ownsAnotherCastle;
                try {
                    allyDefender.actor.setIsOnline(true);
                    require('./helpers/worldSessions').insertSession(allyDefender);
                    siege.revise(next => {
                        next.battle.originalOwner = clan.id;
                        next.registrations[allyClanId] = 'defender';
                    });
                    assert.equal(siege.participant(allyDefender.actor), 'defender',
                        'positive control: allied defending clan member is an active defender participant');
                    const defenderWithAllyThreats = sealRoomThreats(siege, bot.actor, profile.seal, profile.sealHall);
                    assert(defenderWithAllyThreats.includes(rival.actor));
                    assert.equal(defenderWithAllyThreats.includes(allyDefender.actor), false,
                        'off-field defender does not treat allied defending clan as a seal-room threat');
                    rival.actor.setLocXYZH(offFieldTown);
                    assert(sealRoomThreats(siege, rival.actor, profile.seal, profile.sealHall).includes(allyDefender.actor),
                        'positive control: off-field attacker treats allied defender as a seal-room threat');

                    siege.ownsAnotherCastle = id => id === challenger.id;
                    assert.deepEqual(sealRoomThreats(siege, rival.actor, profile.seal, profile.sealHall), [],
                        'attacking clan that owns another castle receives no seal-room threats');
                    assert.deepEqual(sealRoomThreats(siege, null, profile.seal, profile.sealHall, challenger.id), [],
                        'clanId fallback respects ownsAnotherCastle disqualification');
                } finally {
                    siege.ownsAnotherCastle = savedOwnsOther;
                    siege.revise(next => {
                        next.battle.originalOwner = savedOrigOwner;
                        delete next.registrations[allyClanId];
                    });
                    World.removeUser(allyDefender);
                    allyDefender.actor.destructor();
                    rival.actor.setLocXYZH(profile.hall);
                }
                bot.actor.setLocXYZH(profile.hall);
                rival.actor.attack.activeCast = { target: bot.actor };
                assert.equal(sealThreat(siege, bot.actor, now), rival.actor, 'the escort focuses an enemy casting on the leader');
                rival.actor.attack.activeCast = null;
                for (const classId of [16, 17]) {
                    escort.setClassId(classId);
                    assert.equal(sortieFocus(siege, [bot], now, rival.actor), escort, 'the shared sortie assist switches to exposed healers and buffers');
                }
                escort.state.setDead(true);
                assert.equal(sortieFocus(siege, [bot], now, escort), rival.actor, 'the party replaces a fallen assist target');
                escort.state.setDead(false);
                escort.attack.activeCast = { skill: { fetchSelfId: () => 13 } };
                rival.actor.attack.activeCast = { skill: { fetchSelfId: () => 246 } };
                assert.equal(selectRival(siege, bot, bot.actor, now, { post: profile.hall, defendSeal: true }), rival.actor,
                    'an engraving leader takes priority over an engineer at the artifact');
                escort.attack.activeCast = null;
                rival.actor.attack.activeCast = null;
                participants.forEach((actor, index) => actor.setLocXYZH(previous[index]));
                escort.setIsOnline(false);
            }
            assert.equal(siege.state.battle.flags[challenger.id].hp, 900);
            const displaced = siege.state.botGarrison.parties.flat();
            siege.revise(next => { delete next.botAttacks[clan.id]; delete next.registrations[clan.id]; });
            assert(siege.admitsCharacter(bot.actor), 'the original owner is admitted from its garrison alone');
            const castleServices = require('../src/GameServer/Siege/CastleServices');
            if (castle.id === GLUDIO.id) {
                bot.actor.setLocXYZH({ locX: -16504, locY: 109376, locZ: -1792 });
                // Positive control: with all life towers down, old owner's mass request schedules 8-minute delay.
                siege.revise(next => { for (const tower of castle.lifeTowers) next.battle.towers[tower.id] = 0; });
                siege.massAt = 0;
                castleServices.requestMass(siege, bot.actor);
                assert.equal(siege.massAt, now + 480000, 'destroyed life towers schedule an 8-minute mass teleport');
            }
            assert(siege.capture(rival.actor, [...siege.artifacts][0]));
            if (castle.id === GLUDIO.id) {
                assert.equal(siege.massAt, 0, 'mid-siege capture resets stale mass teleport deadline');
                assert(!contains(position(bot.actor), castle.residence.mass.bounds),
                    'the displaced garrison leaves the raised defender teleport platform on capture');
                const rivalBeforeMass = position(rival.actor);
                rival.actor.setLocXYZH({ locX: -16504, locY: 109376, locZ: -1792 });
                castleServices.requestMass(siege, rival.actor);
                assert.equal(siege.massAt, now + 30000, 'new owner receives 30-second mass teleport with restored life towers');
                siege.massAt = 0;
                rival.actor.setLocXYZH(rivalBeforeMass);
                bot.actor.setLocXYZH(camp);
            }
            assert.equal(siege.state.owner, challenger.id);
            assert.equal(siege.state.botGarrison.clanId, challenger.id);
            assert.equal(Siege.participant(bot.actor), 'attacker');
            assert.deepEqual(siege.state.botAttacks[clan.id].memberIds, displaced);
            assert.equal(siege.state.botAttacks[clan.id].leaderId, botId);
            await director.advance(now);
            assert(bot.botSiegeParty.includes(botId), 'the former owner receives an assault party after capture');
            siege.withdrawBots(clan.id);
            assert.equal(siege.active(), false);
            assert.equal(siege.state.owner, challenger.id);
            assert.equal(siege.state.botGarrison.clanId, challenger.id);
        }
        console.log(`${castle.name} ${mode} contender: native PvP, assault retaliation and registration checks passed`);
    } finally {
        director?.stop();
        rivalDirector?.stop();
        population.started = populationWasStarted;
        Math.random = oldRandom;
        for (const session of [bot, rival, ...additionalSessions]) {
            clearTimeout(session.pvpFlagTimer);
            World.removeUser(session);
        }
        Siege.stop(World);
        bot.actor.destructor();
        rival.actor.destructor();
        for (const session of additionalSessions) session.actor.destructor();
        clans.delete(clan.id);
        clans.delete(challenger.id);
    }
}

async function verifyRivals(store, clans) {
    await verifyRivalClan(store, clans, CASTLES.find(castle => castle.name === 'Giran'), 'player');
    for (const castle of CASTLES.filter(castle => castle.name === 'Gludio' || castle.name === 'Dion')) {
        for (const mode of ['player', 'bot', 'guest']) await verifyRivalClan(store, clans, castle, mode);
    }
}

function verifyGarrisonPassage(siege, defender, attacker, profile) {
    const { garrisonPost } = require('../src/GameServer/Siege/BotDefense');
    const assault = require('../src/GameServer/Siege/BotAssault');
    const bot = defender.actor;
    const home = position(bot);
    const oldClass = bot.fetchClassId();
    const order = siege.state.botGarrison;
    const originalParties = order.parties;
    const gate = siege.doors.get(profile.inner.door);
    const mask = Barriers.closedMask(siege.definition.id);
    const walk = mock.method(bot, 'moveTo', ({ to, pathMaxNodes }) => {
        const from = position(bot);
        const route = Geo.findPath(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, pathMaxNodes);
        assert(route?.length && distance(route.at(-1), to) < 32, 'each walking leg obeys the ordinary closed gates');
        bot.setLocXYZH(to);
    });
    try {
        for (const [kind, classId, group] of [['gate', 57, 0], ['wall', 9, 0], ['crystal', 57, 1]]) {
            order.parties = [[2000811], [2000812], [2000813]];
            order.parties[group] = [bot.fetchId()];
            bot.setLocXYZH(profile.hall);
            bot.setClassId(classId);
            delete defender.siegeDestination;
            const tick = () => assault.tick(defender, bot, invoke('GameServer/Bot/BotAI'), now);
            tick();
            const passage = defender.siegeDefensePost;
            assert.equal(passage?.kind, 'teleporter', kind + ' approaches a live castle teleporter');
            const npc = [...siege.objects].find(unit => unit.fetchId() === passage.npcId);
            assert(npc && distance(position(bot), position(npc)) <= 40);
            assert(npc.castleRoutes.some(([id]) => id === passage.routeId));
            const b = passage.exit;
            const besideNpc = position(bot);
            bot.setLocXYZH({ ...besideNpc, locX: npc.fetchLocX() + 400 });
            const services = require('../src/GameServer/Siege/CastleServices');
            assert.equal(services.useTeleporter(siege, defender, npc, passage.routeId), false,
                'knowing the route cannot teleport a defender outside NPC interaction range');
            bot.setLocXYZH(besideNpc);
            assert.notEqual(garrisonPost(siege, profile, attacker.actor, { kind, point: profile.hall }).kind,
                'teleporter', 'the opponent has no access to defender transport');
            tick();
            assert(distance(position(bot), b) < 1);
            tick();
            assert.equal(defender.siegeDefensePost.kind, kind);
            assert(distance(position(bot), defender.siegeDefensePost.point) <= 72, 'the defender reaches its assigned post');
            assert.equal(Barriers.closedMask(siege.definition.id), mask);
            assert(!gate.siegeOpen && !gate.isDead());
        }

        // Autonomous off-field defender during active siege must route via Travel.returnToCamp instead of cross-continent go().
        const towns = require('../src/GameServer/World/TownRespawn').towns;
        const ai = invoke('GameServer/Bot/BotAI');
        const oldCombats = bot.state.fetchCombats();
        try {
            order.parties = [[bot.fetchId()]];
            bot.state.setCombats(false);
            bot.setLocXYZH(towns.gludin_village);
            delete defender.siegeDefensePost;
            delete defender.siegeDestination;
            defender.siegeMarch = null;
            defender.siegeTravel = null;
            assault.tick(defender, bot, ai, now);
            assert.equal(defender.lastDecision?.action, 'siege_returning',
                'off-field autonomous defender routes back via Travel.returnToCamp');
            assert(defender.siegeMarch, 'off-field autonomous defender begins siege road march');
            assert.equal(defender.siegeDefensePost, undefined);

            // Unroutable off-field autonomous defender waits for route without cross-continent moveTo calls.
            const savedFetchItem = bot.backpack.fetchItemFromSelfId;
            try {
                bot.backpack.fetchItemFromSelfId = () => null;
                bot.setLocXYZH(towns.ti_village);
                defender.siegeMarch = null;
                defender.siegeTravel = null;
                delete defender.siegeDefensePost;
                delete defender.siegeDestination;
                walk.mock.resetCalls();
                assault.tick(defender, bot, ai, now);
                assert.equal(defender.lastDecision?.action, 'siege_waiting_for_route',
                    'unroutable off-field autonomous defender waits instead of cross-continent pathfinding');
                assert.equal(walk.mock.callCount(), 0, 'no doomed cross-continent moveTo fired');
            } finally {
                bot.backpack.fetchItemFromSelfId = savedFetchItem;
            }

            // Positive control: once the defender finishes its march on the battlefield, it immediately resumes defense.
            bot.setLocXYZH(profile.camp);
            defender.siegeMarch = { road: { waypoints: [profile.camp] }, index: 0, retryAt: 0 };
            defender.siegeTravel = null;
            delete defender.siegeDefensePost;
            delete defender.siegeDestination;
            assault.tick(defender, bot, ai, now);
            assert.equal(defender.siegeMarch, null, 'arrival at battlefield clears siegeMarch');
            assert(defender.siegeDefensePost, 'positive control: on-field defender immediately resumes castle defense');
            assert.notEqual(defender.lastDecision?.action, 'siege_waiting_for_route');

            // Death, mass-room entry, and respawn/teleport inside castleGrounds must clear stale siegeMarch and siegeTravel.
            const staleMarch = () => ({ road: { waypoints: [towns.gludin_village, profile.camp] }, index: 0, retryAt: 0 });
            const staleTravel = () => ({ until: Date.now() + 20000 });
            const savedMassAt = siege.massAt;
            try {
                bot.setLocXYZH(profile.camp);
                defender.siegeMarch = staleMarch();
                defender.siegeTravel = staleTravel();
                bot.state.setDead(true);
                assert.equal(assault.tick(defender, bot, ai, now), true);
                assert.equal(defender.lastDecision?.action, 'siege_defense_fallen');
                assert.equal(defender.siegeMarch, null, 'on-field death mid-march clears stale siegeMarch');
                assert.equal(defender.siegeTravel, null, 'on-field death mid-march clears stale siegeTravel');

                bot.setLocXYZH(towns.gludin_village);
                defender.siegeMarch = staleMarch();
                defender.siegeTravel = staleTravel();
                assert.equal(assault.tick(defender, bot, ai, now), false, 'off-field death hands off to ordinary respawn');
                assert.equal(defender.siegeMarch, null, 'off-field death mid-march still clears stale siegeMarch');
                assert.equal(defender.siegeTravel, null, 'off-field death mid-march still clears stale siegeTravel');
                bot.state.setDead(false);
                delete defender.siegeDeadAt;

                const massNpc = [...siege.objects].find(unit => unit.siegeKey === 'mass' && !unit.siegeRemoved);
                bot.setLocXYZH(position(massNpc));
                defender.siegeMarch = staleMarch();
                defender.siegeTravel = staleTravel();
                assault.tick(defender, bot, ai, now);
                assert.equal(defender.lastDecision?.action, 'siege_defense_regroup');
                assert.equal(defender.siegeMarch, null, 'mass platform clears stale siegeMarch');
                assert.equal(defender.siegeTravel, null, 'mass platform clears stale siegeTravel');

                const [mx1, my1, mx2, my2, mz] = siege.definition.residence.mass.arrival;
                const massArrival = { locX: Math.floor((mx1 + mx2) / 2), locY: Math.floor((my1 + my2) / 2), locZ: mz };
                assert(contains(massArrival, siege.definition.castleGrounds));
                bot.setLocXYZH(massArrival);
                defender.siegeMarch = staleMarch();
                defender.siegeTravel = staleTravel();
                delete defender.siegeDefensePost;
                delete defender.siegeDestination;
                assault.tick(defender, bot, ai, now);
                assert.equal(defender.siegeMarch, null, 'respawn at mass arrival inside castleGrounds clears stale siegeMarch');
                assert.equal(defender.siegeTravel, null, 'respawn at mass arrival inside castleGrounds clears stale siegeTravel');
                assert.notEqual(defender.lastDecision?.action, 'siege_returning');
                assert.notEqual(defender.lastDecision?.action, 'siege_waiting_for_route');
                assert(defender.siegeDefensePost, 'defender inside closed castleGrounds resumes defense instead of outside march');
            } finally {
                bot.state.setDead(false);
                delete defender.siegeDeadAt;
                siege.massAt = savedMassAt;
            }

            // Combat fallthrough while marching inside battlefield clears stale siegeMarch/siegeTravel and preserves defense post.
            bot.setLocXYZH(profile.camp);
            bot.state.setCombats(true);
            defender.siegeMarch = staleMarch();
            defender.siegeTravel = staleTravel();
            delete defender.siegeDefensePost;
            delete defender.siegeDestination;
            assault.tick(defender, bot, ai, now);
            assert.equal(defender.siegeMarch, null, 'combat fallthrough on battlefield clears stale siegeMarch');
            assert.equal(defender.siegeTravel, null, 'combat fallthrough on battlefield clears stale siegeTravel');
            assert.equal(defender.siegeDefensePost?.kind, 'gate', 'combat fallthrough on battlefield assigns reachable defense post');
            const preservedPost = defender.siegeDefensePost;
            const sentinelRoute = { until: 0 };
            defender.siegeSortieRoute = sentinelRoute;
            bot.state.setCombats(false);
            assault.tick(defender, bot, ai, now);
            assert.equal(defender.siegeMarch, null, 'cleared march does not return after combat ends');
            assert.notEqual(defender.lastDecision?.action, 'siege_returning');
            assert.equal(defender.siegeSortieRoute, sentinelRoute, 'subsequent tick does not wipe defense sortie state');
            assert.equal(defender.siegeDefensePost?.kind, preservedPost.kind);
            delete defender.siegeSortieRoute;

            // Positive control: combat pause OFF-FIELD still waits for route and preserves siegeMarch until combat ends.
            bot.setLocXYZH(towns.gludin_village);
            bot.state.setCombats(true);
            const offFieldMarch = staleMarch();
            defender.siegeMarch = offFieldMarch;
            defender.siegeTravel = null;
            assault.tick(defender, bot, ai, now);
            assert.equal(defender.lastDecision?.action, 'siege_waiting_for_route',
                'positive control: off-field defender in combat waits for route');
            assert.equal(defender.siegeMarch, offFieldMarch,
                'positive control: off-field combat pause preserves siegeMarch for resumption');
        } finally {
            bot.state.setCombats(oldCombats);
        }
    } finally {
        walk.mock.restore();
        order.parties = originalParties;
        bot.setClassId(oldClass);
        bot.setLocXYZH(home);
        defender.siegeMarch = null;
        defender.siegeTravel = null;
        delete defender.siegeDefensePost;
        delete defender.siegeDestination;
    }
}

async function verifyWallFire(defender, attacker, profile) {
    const Automation = invoke('GameServer/Automation');
    const actor = defender.actor;
    const target = attacker.actor;
    const original = [position(actor), position(target)];
    const equipped = actor.backpack.fetchEquippedWeapon;
    const skills = actor.skillset.skills;
    const attackerSkills = target.skillset.skills;
    const schedule = actor.automation.scheduleAction;
    const queueTimer = actor.attack.queueTimer;
    let golem;
    const point = { locX: -18071, locY: 113326, locZ: -2376 };
    try {
        actor.setLocXYZH(point);
        target.setLocXYZH(profile.approaches[0].firingPoints[0]);
        actor.backpack.fetchEquippedWeapon = () => ({ fetchKind: () => 'Weapon.Bow' });
        assert(Automation.needsGeodataApproach(defender, actor, target, 700), 'the bridge is on a different floor');
        defender.siegeDefensePost = { kind: 'wall', point };
        assert.equal(Automation.needsGeodataApproach(defender, actor, target, 700), false, 'the wall bow can fire across the gap');
        assert(Automation.needsGeodataApproach(defender, actor, target), 'non-attack actions still need a route');
        actor.automation.scheduleAction = Automation.prototype.scheduleAction;
        target.setLocXYZH(profile.approaches[0].golemDeploy);
        assert.equal(actor.automation.scheduleAction(defender, actor, target, 700,
            () => assert.fail('out-of-range arrow'), { action: 'attack', collisionAware: true }), false);
        assert.equal(Boolean(actor.state.fetchTowards()), false, 'the wall bow does not pursue an out-of-range target');
        actor.backpack.fetchEquippedWeapon = equipped;
        target.setLocXYZH(profile.approaches[0].firingPoints[0]);
        actor.skillset.populateSnapshot([{ selfId: 1177, level: 1 }]);
        actor.state.setHits(false);
        invoke(path.actor).skillExec(defender, actor, { selfId: 1177, id: target.fetchId(), ctrl: true });
        await new Promise(setImmediate);
        assert.equal(actor.attack.activeCast?.target, target, 'an offensive spell starts on the wall against a bridge attacker');
        actor.attack.abortCast(defender, actor);
        const effects = invoke('GameServer/Skills/C4SkillEffects');
        target.skillset.populateSnapshot([{ selfId: 13, level: 1 }]);
        const summon = target.skillset.fetchSkill(13);
        golem = effects.placeSummon(attacker, target, summon, effects.fetchSummonNpcData(summon), position(target));
        actor.skillReuseUntil.clear();
        const pending = [];
        actor.attack.queueTimer = callback => pending.push(callback);
        const hp = golem.fetchHp();
        invoke(path.actor).skillExec(defender, actor, { selfId: 1177, id: golem.fetchId(), ctrl: true });
        await new Promise(setImmediate);
        assert.equal(actor.attack.activeCast?.target, golem, 'a hostile siege golem is a legal wall target');
        const roll = mock.method(Math, 'random', () => 0.5);
        try {
            for (const callback of pending.splice(0)) callback();
        } finally { roll.mock.restore(); }
        assert(golem.fetchHp() < hp, 'a spell from the wall damages the golem on the bridge');
    } finally {
        if (golem) invoke('GameServer/Npc/SummonControl').unsummon(attacker, target, golem);
        delete defender.siegeDefensePost;
        actor.automation.scheduleAction = schedule;
        actor.attack.queueTimer = queueTimer;
        target.skillset.skills = attackerSkills;
        actor.skillset.skills = skills;
        actor.backpack.fetchEquippedWeapon = equipped;
        actor.setLocXYZH(original[0]);
        target.setLocXYZH(original[1]);
    }
}

function verifyFlankWarning(siege, profile) {
    const { defensePost } = require('../src/GameServer/Siege/BotDefense');
    const [front, west, east] = profile.approaches;
    const field = Object.create(siege);
    let at = now;
    field.clock = () => at;
    field.guards = new Map();
    field.summons = new Set();
    const people = new Map();
    field.world = {
        registeredActorById: id => people.get(id),
        actorSessionsNear: (point, radius) => [...people.values()].filter(s => distance(position(s.actor), point) <= radius)
    };
    field.participant = actor => ({ 6: 'defender', 3: 'attacker' })[actor.fetchClanId()];
    function join(clan, point, classId) {
        const id = 2000900 + people.size;
        const session = player(id, clan, point);
        people.set(id, session);
        session.actor.setClassId(classId);
        session.actor.setIsOnline(true);
        return session.actor;
    }
    try {
        const mobile = join(6, front.inside, 5);
        const archers = Array.from({ length: 4 }, () => join(6, front.inside, 9));
        const parties = [[mobile, ...archers].map(actor => actor.fetchId()), [11], [12], [13]];
        const order = { clanId: 6, parties, until: field.state.endsAt };
        const post = actor => defensePost(field, profile, order, 0, actor);
        const step = () => { at += 2000; return post(mobile).point; };
        for (const [i, actor] of archers.slice(0, 3).entries()) {
            const assigned = post(actor);
            assert.equal(assigned.kind, 'wall');
            assert(distance(assigned.point, profile.approaches[i].outside) < 850);
            actor.setLocXYZH(assigned.point);
        }
        const party = Array.from({ length: 5 }, () => join(3, west.golemDeploy, 5));
        // No sight through a closed wall, even with five registered enemies nearby.
        const lookout = archers[1];
        const station = post(lookout).point;
        lookout.setLocXYZH(west.inside);
        assert.deepEqual(step(), front.inside);
        assert.deepEqual(step(), front.inside);
        lookout.setLocXYZH(station);
        for (const actor of party.slice(1)) actor.setIsOnline(false);
        join(0, west.golemDeploy, 5);
        join(0, west.golemDeploy, 5);
        assert.deepEqual(step(), front.inside);
        assert.deepEqual(step(), front.inside, 'one attacker and a visitor do not move the line');
        for (const actor of party.slice(1)) actor.setIsOnline(true);
        assert.deepEqual(step(), front.inside);
        assert.deepEqual(step(), west.inside, 'the ground party reinforces the visible attack before the first hit');
        assert(distance(post(archers[3]).point, west.outside) < 850, 'mobile archers cover the same side');
        assert(distance(post(archers[0]).point, front.outside) < 850, 'the main gate retains a lookout');
        const wall = field.doors.get(west.door);
        assert.equal(wall.fetchHp(), wall.fetchMaxHp());
        const diversion = Array.from({ length: 6 }, () => join(3, east.golemDeploy, 5));
        step();
        assert.deepEqual(step(), west.inside, 'a one-fighter difference between active fronts holds the current order');
        for (const actor of diversion) actor.setIsOnline(false);
        for (const actor of party.slice(0, 3)) actor.setLocXYZH(east.golemDeploy);
        assert.deepEqual(step(), west.inside, 'a single sighting does not reverse the order');
        for (const actor of party.slice(3)) actor.setLocXYZH(east.golemDeploy);
        assert.deepEqual(step(), east.inside, 'continued sightings on the other side redirect the mobile party');
        assert.deepEqual(post(lookout).point, station, 'the west lookout stays in place');
        assert.equal(defensePost(field, profile, order, 2, mobile).kind, 'crystal');
        assert.deepEqual(defensePost(field, profile, order, 3, mobile), { kind: 'gate', point: east.inside },
            'the reserve reinforces the threatened flank while the inner gate is intact');
        for (const actor of party) actor.setIsOnline(false);
        assert.deepEqual(step(), east.inside);
        party[0].setIsOnline(true);
        party[0].attack.activeCast = { skill: { fetchSelfId: () => 13 } };
        at += 30000;
        assert.deepEqual(step(), east.inside, 'a visible engineer still casting holds the line after the escort leaves sight');
        party[0].attack.activeCast = null;
        party[0].setIsOnline(false);
        at += 10000;
        assert.deepEqual(step(), front.inside, 'the garrison returns after losing contact');
        // A siege engine can be seen even with its crew outside the wall party's sight.
        const engine = party[0];
        engine.ownerSession = { actor: party[1] };
        party[1].setLocXYZH(profile.camp);
        party[1].setIsOnline(true);
        field.summons.add(engine);
        step();
        assert.deepEqual(step(), east.inside, 'a visible siege engine warrants a warning on its own');
        field.summons.clear();
        at += 10000;
        // Native door hits remain a signal even if the lookout cannot see the attacker.
        field.doors = new Map(siege.doors);
        field.doors.set(west.door, Object.assign(Object.create(wall), { siegeLastHitAt: at }));
        step();
        assert.deepEqual(step(), west.inside);
        at += 22000;
        assert.deepEqual(step(), front.inside, 'old damage does not pin defenders to a quiet wall');
    } finally {
        for (const { actor } of people.values()) actor.destructor();
    }
}

function verifyDefensivePosts(siege) {
    const { defensePost, reachablePost, sortie, fieldPursuit } = require('../src/GameServer/Siege/BotDefense');
    const profile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(siege.definition.id);
    verifyFlankWarning(siege, profile);
    const parties = [[1], [2], [3], [4]];
    const order = { clanId: 6, parties, until: siege.state.endsAt };
    const post = (group, classId = 5) => defensePost(siege, profile, order, group, { characterId: group + 1, stats: { classId } });
    assert.equal(post(0).kind, 'gate');
    assert.equal(post(0, 9).kind, 'wall');
    assert(post(0, 9).point.locZ > post(0).point.locZ + 96);
    const wall = [1, 8, 9, 10, 11, 12].map(characterId =>
        defensePost(siege, profile, order, 0, { characterId, stats: { classId: 12 } }).point);
    assert(wall.every((point, i) => wall.slice(0, i).every(other => distance(point, other) >= 32)),
        'the wall party occupies six distinct firing positions');
    assert.equal(post(2).kind, 'crystal');
    assert.deepEqual(post(3), post(0), 'the last party joins the perimeter before a breach');
    const home = profile.approaches[0];
    const flag = [...siege.objects].find(npc => npc.siegeType === 'flag' && npc.siegeKey === 3);
    const altar = [...siege.artifacts][0];
    const sentry = player(2000810, order.clanId, position(altar)).actor;
    const squad = [2000811, 2000812, 2000813].map(id => player(id, order.clanId, home.inside));
    for (const member of squad) member.actor.setHp(member.actor.fetchMaxHp());
    let threat;
    const field = Object.create(siege);
    field.objects = new Set([flag]);
    field.world = {
        registeredActorById: () => ({ actor: sentry }),
        actorSessionsNear: () => (Array.isArray(threat) ? threat : threat ? [threat] : []).map(actor => ({ actor }))
    };
    field.participant = actor => actor.fetchClanId() === order.clanId ? 'defender' : 'attacker';
    assert.equal(sortie(field, profile, order, 1, squad, now), undefined, 'closed walls block a sortie without a return path');
    const withTeleporters = Object.create(field);
    withTeleporters.objects = new Set([flag, ...[...siege.objects].filter(npc => npc.siegeKey === 'teleporter')]);
    sentry.setLocXYZH(home.inside);
    for (const { actor } of squad) actor.setLocXYZH(profile.hall);
    const viaNpc = sortie(withTeleporters, profile, order, 1, squad, now);
    assert.equal(viaNpc?.target, flag, 'a defended castle can sortie via a real NPC with the gate closed');
    assert([...viaNpc.routes.values()].every(route => route.viaTeleporter));
    for (const { actor } of squad) actor.setLocXYZH(home.inside);
    sentry.setLocXYZH(position(altar));
    const sideWall = profile.approaches[1];
    const breach = siege.doors.get(sideWall.door);
    siege.hitStructure(breach, 1);
    assert.equal(breach.siegeLastHitAt, siege.clock(), 'the native wall hit timestamps the flank warning');
    siege.hitStructure(breach, breach.fetchHp());
    assert.deepEqual(post(0, 9), { kind: 'breach', point: sideWall.inside });
    assert.deepEqual(post(1), { kind: 'inner_gate', point: profile.inner.outside });
    assert.deepEqual(post(3), post(1));
    const loneParty = () => defensePost(siege, profile, { ...order, parties: [[1]] }, 0, squad[0].actor);
    assert.deepEqual(loneParty(), { kind: 'inner_gate', point: profile.inner.inside });
    const from = profile.approaches[0].inside;
    const to = post(1).point;
    const route = Geo.findPath(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, 18000);
    assert(route?.length && distance(route.at(-1), to) < 32, 'the reserve can reach the inner line with its gate closed');
    const outer = siege.doors.get(home.door);
    siege.hitStructure(outer, outer.fetchHp());
    assert.equal(sortie(field, profile, order, 1, squad, now + 200), undefined, 'the reserve waits for the inner gate to be manned');
    sentry.setLocXYZH(profile.inner.outside);
    const rearFloor = { locX: -17840, locY: 109235, locZ: -2496 };
    squad[0].actor.setLocXYZH(rearFloor);
    assert.equal(sortie(field, profile, order, 1, squad, now + 1800), undefined,
        'a casualty behind the closed inner gate cannot make up the third marcher');
    const trapped = player(2000815, order.clanId, rearFloor);
    trapped.actor.setHp(trapped.actor.fetchMaxHp());
    squad.push(trapped);
    squad[0].actor.setLocXYZH(profile.inner.outside);
    const raid = sortie(field, profile, order, 1, squad, now + 3500);
    assert.equal(raid?.target, flag, 'the reserve raids an exposed flag through an open gate');
    assert.equal(raid.routes.size, 3);
    assert(!raid.routes.has(trapped.actor.fetchId()));
    assert.deepEqual(raid.destination, siege.state.battle.flags[flag.siegeKey].position, 'marchers approach the ground beneath the flag');
    threat = player(2000814, 3, position(altar)).actor;
    assert.equal(sortie(field, profile, order, 1, squad, now + 5100), undefined, 'contact at the altar recalls the sortie');
    threat.setLocXYZH(profile.inner.outside);
    assert.equal(sortie(field, profile, order, 1, squad, now + 6000), undefined, 'the reserve stays when attackers reach the inner gate');
    threat.setLocXYZH(profile.camp);
    assert.equal(sortie(field, profile, order, 1, squad, now + 8000)?.target, flag, 'the reserve is released once the inner approach clears');
    const previousThreat = threat;
    const pickets = [2000816, 2000817, 2000818].map(id => player(id, 3, position(flag)).actor);
    threat = pickets;
    assert.equal(sortie(field, profile, order, 1, squad, now + 10000), undefined, 'three guards rule out an opportunistic raid');
    threat = pickets.slice(0, 2);
    assert.equal(sortie(field, profile, order, 1, squad, now + 12000)?.target, flag, 'two guards leave a window for three reachable defenders');
    threat = previousThreat;
    for (const picket of pickets) picket.destructor();
    siege.hitStructure(flag, flag.fetchHp());
    field.objects.delete(flag);
    assert(sortie(field, profile, order, 1, squad, now + 12100)?.sweep, 'the party continues after the native flag disappears');
    assert.equal(sortie(field, profile, order, 1, squad, now + 110000), undefined, 'the follow-up has a bounded recall time');
    assert.equal(siege.state.battle.lastFallenFlag, flag.siegeKey);
    field.state = structuredClone(siege.state);
    const battle = field.state.battle;
    const fieldAttack = (actor, after = 0) => fieldPursuit(field, profile, order, actor, now + 111000 + after);
    const fallen = battle.flags[flag.siegeKey];
    battle.flags = {};
    assert.equal(fieldAttack(sentry), undefined, 'the garrison stays home before any flag is planted');
    battle.flags[flag.siegeKey] = fallen;
    const secondClan = 9876;
    field.state.registrations[secondClan] = 'attacker';
    battle.flags[secondClan] = { position: profile.camp, hp: 1 };
    assert.equal(fieldAttack(sentry), undefined, 'even a one-HP second headquarters keeps the garrison at its posts');
    battle.flags[secondClan].hp = 0;
    battle.lastFallenFlag = secondClan;
    for (const defender of [sentry, ...squad.slice(0, 3).map(s => s.actor)]) {
        const pursuit = fieldAttack(defender);
        assert(pursuit?.routes.has(defender.fetchId()), 'each reachable defender gets a route to the field');
        assert.equal(pursuit.contact, threat);
    }
    assert.equal(fieldAttack(trapped.actor), undefined, 'the order respects a closed inner gate');
    threat.setLocXYZH(rearFloor);
    assert.deepEqual(fieldAttack(trapped.actor, 1600)?.routes.get(trapped.actor.fetchId())?.points, [],
        'a defender can pursue an enemy in the same hall without a route through the closed inner gate');
    threat.setLocXYZH(profile.camp);
    assert.equal(fieldAttack(trapped.actor, 3200), undefined, 'moving back to the field requires a reachable exit again');
    battle.flags[secondClan].hp = 100;
    assert.equal(fieldAttack(sentry, 1), undefined, 'a live headquarters immediately cancels the general advance');
    battle.flags[secondClan].hp = 0;
    threat = null;
    assert.equal(fieldAttack(sentry, 2), undefined, 'the garrison returns once the field is clear');
    threat = previousThreat;
    delete field.state;
    const member = squad[0].actor;
    const breachPost = post(0);
    assert.equal(reachablePost(siege, profile, member, breachPost), breachPost, 'the courtyard party still holds the breach');
    const protectedTower = { kind: 'crystal', point: profile.innerTower.point };
    assert.deepEqual(reachablePost(siege, profile, member, protectedTower), { kind: 'inner_gate', point: profile.inner.outside },
        'a courtyard defender holds the approach when the next crystal is behind the closed gate');
    member.setLocXYZH({ locX: -17971, locY: 109138, locZ: -2496 });
    assert.deepEqual(reachablePost(siege, profile, member, breachPost), { kind: 'inner_gate', point: profile.inner.inside },
        'after mass teleport the defender can hold the inner face');
    assert.equal(reachablePost(siege, profile, member, protectedTower), protectedTower, 'the rear crystal remains accessible');
    const gate = siege.doors.get(profile.inner.door);
    const leaf = [...siege.doors.values()].find(door => door !== gate && door.siegeDoor.group === 'inner');
    siege.hitStructure(leaf, leaf.fetchHp() - 1);
    assert.equal(post(3).kind, 'inner_gate', 'the inner gate still holds at one HP');
    siege.hitStructure(leaf, 1);
    assert.deepEqual(post(3), { kind: 'artifact', point: profile.sealHall.point });
    assert.deepEqual(loneParty(), post(3), 'either leaf opens the artifact phase for small and large garrisons');
    siege.hitStructure(gate, gate.fetchHp());
    assert.equal(reachablePost(siege, profile, member, breachPost), breachPost, 'opening the gate releases the fallback post');
    for (const actor of [sentry, threat, ...squad.map(member => member.actor)]) actor.destructor();
    assert.deepEqual(post(0), post(3));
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
            const profile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(castle.id);
            const front = profile.approaches[0];
            const assaultDoors = new Set([
                ...profile.approaches.map(route => route.door),
                ...profile.steps.flatMap(step => step.gate ? [step.gate.door] : []),
                ...castle.artifacts.flatMap(artifact => artifact.requiredDoors || [])
            ]);
            const tactics = require('../src/GameServer/Siege/PlayerSiege').snapshot(Siege.battlefield(castle.id), contender);
            assert.deepEqual(tactics.targets.filter(target => target.key.startsWith('door-')).map(target => target.key),
                castle.doors.filter(door => !door.invulnerable && (door.group !== 'service' || assaultDoors.has(door.id)))
                    .map(door => `door-${door.id}`), name + ' assault map doors');
            const battlements = require('../src/GameServer/Siege/BotSiegeTargets').wallGuards(Siege.battlefield(castle.id), front);
            if (name === 'Giran') {
                const siege = Siege.battlefield(castle.id);
                const site = siege.findBotCamp();
                assert(site, 'there is a separate dry camp for the rival clan');
                const hq = actor.skillset.fetchSkill(247);
                const prior = position(actor);
                const botSession = mock.method(siege, 'admitsCharacter', () => true);
                const accountId = contender.accountId;
                try {
                    contender.accountId = 'bot_test_camp';
                    actor.setLocXYZH({ locX: 111336, locY: 148792, locZ: -3656 });
                    assert.match(siege.castFailure(actor, actor, hq), /dry, level ground/);
                    actor.setLocXYZH({ locX: 111480, locY: 148950, locZ: -3900 });
                    assert.match(siege.castFailure(actor, actor, hq), /dry ground/);
                    actor.setLocXYZH(site);
                    assert.equal(siege.castFailure(actor, actor, hq), null);
                } finally {
                    botSession.mock.restore();
                    contender.accountId = accountId;
                    actor.setLocXYZH(prior);
                }
                const pocket = { locX: 115288, locY: 145016, locZ: -2632 };
                const stuck = player(2099203, actor.fetchClanId(), pocket, 'bot_giran_gate_follow');
                const movement = require('../src/GameServer/Siege/BotSiegeMovement');
                const inner = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(castle.id).inner;
                const failed = () => ({ routeUsable: false, at: now, requestedTo: inner.inside });
                try {
                    // P2 was already back on ordinary follow when this was observed.
                    stuck.partyCompanion = true;
                    stuck.lastPathfinding = failed();
                    assert(movement.recoverGateFloor(stuck, stuck.actor, now), 'a released follower leaves the isolated lower gate layer');
                    const surface = position(stuck.actor);
                    assert.deepEqual([surface.locX, surface.locY, surface.locZ], [pocket.locX, pocket.locY, -2584]);
                    assert(movement.allowsStep(surface, inner.outside), 'the corrected floor leads to the outer side even with the leaf closed');
                    stuck.lastPathfinding = { ...failed(), at: now + 5000 };
                    assert(!movement.recoverGateFloor(stuck, stuck.actor, now + 5000), 'a closed gate never moves a correctly grounded follower');
                } finally { stuck.actor.destructor(); }
            }
            if (name === 'Goddard') {
                const siege = Siege.battlefield(castle.id);
                const { route } = require('../src/GameServer/Siege/PlayerSiege').resolve(siege, 'door-24160013', actor.fetchClanId());
                const guard = siege.guards.get(2169);
                const { clearTargets, clearOptions } = require('../src/GameServer/Siege/BotSiegeTargets');
                const entry = clearTargets(siege, route).find(candidate => candidate.guard === guard);
                assert(entry?.ground, 'Clear keeps a nearby Goddard guard around the corner');
                actor.setLocXYZH(route.outside);
                assert(clearOptions(actor, [entry], [])[0]?.needsPath, 'the movement worker gets the winding approach');
                const coords = point => [point.locX, point.locY, point.locZ];
                for (const [id, doorId] of [[1, 24160018], [2, 24160017]]) {
                    const tower = castle.lifeTowers.find(t => t.id === id);
                    const post = profile.crystalRooms[id].post;
                    const door = siege.doors.get(doorId);
                    assert(distance(post, position(door)) < 100);
                    assert(!Geo.canWalkStraight(...coords(post), ...coords(tower.position)));
                    const wasOpen = door.siegeOpen;
                    try {
                        door.siegeOpen = true;
                        siege.updateBarriers();
                        assert(Geo.canWalkStraight(...coords(tower.position), ...coords(post)),
                            'a defender inside the chamber can walk to the post when its service door opens');
                    } finally {
                        door.siegeOpen = wasOpen;
                        siege.updateBarriers();
                    }
                }
                const path = Geo.findPath(...coords(route.outside), ...coords(position(guard)), 12000);
                assert(path?.length && distance(path.at(-1), position(guard)) <= 1);
                const { allowsStep } = require('../src/GameServer/Siege/BotSiegeMovement');
                assert(path.every((point, i) => allowsStep(i ? path[i - 1] : route.outside, point)));
            }
            assert(battlements.length > 0, name + ' has firing positions for its elevated defenders');
            assert(battlements.every(({ guard, points }) => points.some(point =>
                Geo.hasLineOfSight(point.locX, point.locY, point.locZ, guard.fetchLocX(), guard.fetchLocY(), guard.fetchLocZ()))));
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

            if (name === 'Giran') {
                const siege = Siege.battlefield(castle.id);
                const commands = require('../src/GameServer/Siege/PlayerSiege');
                const yard = commands.resolve(siege, 'yard-0', actor.fetchClanId());
                assert.equal(yard.label, 'Courtyard guards');
                const defenders = require('../src/GameServer/Siege/BotSiegeTargets').clearTargets(siege, yard.route);
                assert(defenders.some(entry => entry.ground) && defenders.some(entry => !entry.ground),
                    'the breached courtyard has ground defenders and firing positions for its battlements');
                const tower = commands.resolve(siege, 'tower-1', actor.fetchClanId());
                const fighter = player(2099103, actor.fetchClanId(), front.inside, 'bot_giran_gate_tower');
                const bot = fighter.actor;
                const ids = [bot.fetchId()];
                fighter.botSiegeCastleId = fighter.playerSiegeCastle = castle.id;
                fighter.botSiegeParty = ids;
                bot.setIsOnline(true);
                const assignment = { kind: 'attack', target: 'tower-1', run: 1, groups: ['main'] };
                const previous = siege.playerSieges.get(actor.fetchClanId());
                siege.playerSieges.set(actor.fetchClanId(), { commander: contender, side: 'attacker',
                    attack: { clanId: actor.fetchClanId(), memberIds: ids, parties: [ids], engineers: [] },
                    groups: new Map([['main', { order: assignment, ids }]]), sessions: new Map([[fighter, { key: 'main', run: 1 }]]) });
                const walked = [];
                const walk = destination => {
                    const xyz = p => [p.locX, p.locY, p.locZ];
                    const route = Geo.findPath(...xyz(position(bot)), ...xyz(destination), 18000, { preserveTurns: true });
                    assert(route?.length, 'the gate tower has a route up to its fighting floor');
                    for (const point of route) {
                        assert(require('../src/GameServer/Siege/BotSiegeMovement').allowsStep(position(bot), point));
                        bot.setLocXYZH(point);
                    }
                    walked.push(destination);
                };
                bot.moveTo = ({ to }) => walk(to);
                bot.automation.scheduleAction = (_session, _actor, target, _range, arrived) => {
                    walk(position(target));
                    arrived();
                };
                const impacts = [];
                bot.attack.queueTimer = callback => impacts.push(callback);
                const hit = mock.method(invoke('GameServer/Formulas'), 'calcHitChance', () => true);
                try {
                    const assault = require('../src/GameServer/Siege/BotAssault');
                    const hp = tower.target.fetchHp();
                    for (let i = 0; i < 5 && !impacts.length; i++) {
                        assault.tick(fighter, bot, invoke('GameServer/Bot/BotAI'), now);
                        await new Promise(resolve => setImmediate(resolve));
                    }
                    assert(walked.some(point => distance(point, tower.towerPost) < 1),
                        'the tower order took the fighter to the upper platform: ' + JSON.stringify({ walked, decision: fighter.lastDecision }));
                    assert(impacts.length, 'the ordered fighter reached weapon range');
                    await impacts[0]();
                    assert(tower.target.fetchHp() < hp, 'the ordered fighter damages the crystal with a native swing');
                } finally {
                    hit.mock.restore();
                    if (previous) siege.playerSieges.set(actor.fetchClanId(), previous);
                    else siege.playerSieges.delete(actor.fetchClanId());
                    bot.destructor();
                }
            }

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
            const field = Siege.battlefield(castle.id);
            const guardPost = group => require('../src/GameServer/Siege/BotDefense').defensePost(field, profile,
                { clanId: 6, parties: [[1], [2]], until: field.state.endsAt }, group, actor);
            assert.equal(guardPost(1).kind, 'inner_gate', 'the reserve covers a Goddard gate while both halls are protected');
            for (const altar of castle.artifacts) {
                const door = byCastle(castle, 'door', altar.requiredDoors[0]);
                actor.setLocXYZH(position(door));
                actor.attack.hit(contender, actor, door, door.fetchHp());
                if (altar === castle.artifacts[0]) {
                    const hall = profile.steps.find(step => step.phase === 'seal_hall' && step.artifact === altar.npcId);
                    for (const group of [0, 1]) assert.deepEqual(guardPost(group), { kind: 'artifact', point: hall.zone.point },
                        'only the hall behind the breached wing needs defenders');
                }
            }
            actor.setLocXYZH(position(artifact));
            // Both wings are breached. With the courtyard clear the two side rooms
            // affect the next objective only while their individual doors are open.
            const attack = { clanId: actor.fetchClanId(), leaderId: actor.fetchId(), parties: [[actor.fetchId()]] };
            const assault = require('../src/GameServer/Siege/BotAssault');
            const plan = () => assault.operation({ ...field, guards: new Map() }, attack, profile);
            for (const step of profile.steps.filter(step => step.gate)) {
                const door = field.doors.get(step.gate.door);
                assert.equal(plan().target?.fetchId(), door.fetchId());
                field.hitStructure(door, door.fetchHp());
            }
            const central = byCastle(castle, 'tower', 3);
            assert.equal(plan().target?.fetchId(), central.fetchId());
            field.hitStructure(central, central.fetchHp());
            const firstSeal = profile.steps.find(step => step.seal).artifact;
            assert.equal(plan().phase, 'seal');
            assert.equal(plan().target?.siegeKey, firstSeal);
            for (const [id, doorId] of [[1, 24160018], [2, 24160017]]) {
                const door = field.doors.get(doorId);
                door.siegeOpen = true;
                field.updateBarriers();
                assert.equal(plan().phase, 'clear_crystal');
                assert.equal(plan().target?.siegeKey, id);
                door.siegeOpen = false;
                field.updateBarriers();
                assert.equal(plan().target?.siegeKey, firstSeal);
            }
            assert.equal(effects.execute(contender, actor, artifact, seal).applied, true);
            assert.equal(store.loadCastleSiege(castle.id).battle.seals[artifact.siegeKey], actor.fetchClanId());
            const remaining = profile.steps.find(step => step.phase === 'seal_hall' && step.artifact !== artifact.siegeKey);
            assert.deepEqual(guardPost(0), { kind: 'artifact', point: remaining.zone.point });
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

function verifyCastleServiceData() {
    const [aden, goddard] = [CASTLES.find(castle => castle.id === 5), CASTLES.find(castle => castle.id === 7)];
    const routes = aden.residence.npcs.find(([, id]) => id === 12339)[6];
    assert.deepEqual(routes.find(([id]) => id === 402).slice(2), [147499, 2544, -473, 0]);
    const innadril = CASTLES.find(castle => castle.name === 'Innadril');
    const keepers = innadril.residence.npcs.filter(([role]) => role === 'teleporter');
    const hallKeeper = keepers.find(row =>
        distance({ locX: row[2], locY: row[3], locZ: row[4] }, innadril.artifacts[0].position) < 500);
    assert.deepEqual(hallKeeper?.[6], [[421, 'To the inner court of the castle', 116949, 246605, -1049, 0]]);
    assert.deepEqual(goddard.residence.gates[12791].filter(([, , label]) => label.endsWith('West Terrace Gate')),
        [[true, [24160016], 'Open the West Terrace Gate'], [false, [24160016], 'Close the West Terrace Gate']]);

    const namedTeleporters = CASTLES.flatMap(castle => castle.residence.npcs
        .filter(([role, id]) => role === 'teleporter' && id >= 12325 && id <= 12341)
        .map(([, id]) => [castle.residence.npcNames[id], [`${castle.name} Default Teleporter`, '']]));
    assert.equal(namedTeleporters.length, 16);
    for (const [actual, expected] of namedTeleporters) assert.deepEqual(actual, expected);

    const { towns } = require('../src/GameServer/World/TownRespawn');
    for (const town of [towns.gludio_town, towns.gludin_village, towns.ti_village]) assert.equal(territoryCastleId(town), 1);
    for (const town of [towns.oren_town, towns.elven_village, towns.de_village]) assert.equal(territoryCastleId(town), 4);
    assert.equal(territoryCastleId({ locX: -16384, locY: 81920 }), undefined, 'the DMZ respawns at Gludio without owing taxes');

    const tickets = require('../src/GameServer/Items/C4MercTickets');
    for (const castle of CASTLES) {
        assert.equal(castle.residence.mercenaries.length, 10);
        for (const [id] of castle.residence.mercenaries) {
            const ticket = tickets.resolve(id);
            assert.equal(ticket.castleId, castle.id);
            assert.equal(tickets.itemIdForGuard(castle.id, ticket.npcId), id);
            assert(Data.npcRow(ticket.npcId, false));
        }
    }
}

async function verifyRegalia(session, newLeaderId) {
    const actor = session.actor;
    const clanId = actor.fetchClanId();
    const crown = actor.backpack.fetchItemFromSelfId(6841);
    const circlet = actor.backpack.fetchItemFromSelfId(6838);
    const originalFind = ClanService.findById;
    const originalFetch = Database.fetchClans;
    const oldUsers = World.user;
    const clan = { ...ClanService.findById(clanId) };
    Database.fetchClans = async () => [clan];
    ClanService.findById = id => ClanService.all().find(entry => entry.id === id);
    try {
        require('./helpers/worldSessions').registerSessions([session]);
        await ClanService.reload();
        actor.backpack.useItem(session, crown.fetchId());
        assert.equal(crown.fetchEquipped(), true);
        clan.leaderId = newLeaderId;
        await ClanService.reload();
        assert.equal(crown.fetchEquipped(), false, 'the former clan leader stops wearing the crown');
        actor.backpack.useItem(session, crown.fetchId());
        assert.equal(crown.fetchEquipped(), false);
        actor.backpack.useItem(session, circlet.fetchId());
        assert.equal(circlet.fetchEquipped(), true, 'the former leader can still wear the clan circlet');
        actor.state.setDead(true);
        ClanService.applyDisciplineRemoval({ clanId, characterId: actor.fetchId(), banUntil: 0 });
        assert.equal(actor.fetchClanId(), 0);
        assert.equal(circlet.fetchEquipped(), false, 'clan departure also removes a circlet from a dead actor');
        const saved = (await Database.fetchItems(actor.fetchId())).filter(item => [6838, 6841].includes(item.selfId));
        assert.equal(saved.length, 2);
        assert(saved.every(item => !item.equipped));
    } finally {
        actor.state.setDead(false);
        actor.setClanId(clanId);
        Database.fetchClans = originalFetch;
        ClanService.findById = originalFind;
        World.user = oldUsers;
        await ClanService.reload();
    }
}

async function waitForCastleService(session) {
    const deadline = Date.now() + 5000;
    while (session.castleServicePending && Date.now() < deadline) await new Promise(setImmediate);
    assert.equal(session.castleServicePending, false);
}

async function verifyMercenaryPosting(leader, member, castle, hire, sent) {
    const actor = leader.actor;
    const pos = position(actor);
    const wall = { locX: -18074, locY: 113335, locZ: -2381, head: 26740 };
    assert(!contains(wall, castle.definition.castleGrounds));
    assert(contains(wall, castle.definition.residence.mercenaryZone));
    const online = [actor.fetchIsOnline(), member.actor.fetchIsOnline()];
    const oldUsers = World.user;
    const send = leader.dataSendToMe;
    const visibility = require('../src/GameServer/World/GroundItemVisibility');
    leader.dataSendToMe = packet => {
        visibility.trackPacket(leader, packet);
        send(packet);
    };
    const native = invoke('GameServer/Network/Opcodes').table;
    const use = async id => {
        const packet = Buffer.alloc(5);
        packet.writeInt32LE(actor.backpack.fetchItemFromSelfId(id).fetchId(), 1);
        native[0x14](leader, packet);
        await waitForCastleService(leader);
    };
    const findMarker = id => World.items.spawns.find(item => item.castleMercenary && item.fetchSelfId() === id);
    try {
        actor.setIsOnline(true);
        member.actor.setIsOnline(true);
        member.actor.setLocXYZH(wall);
        require('./helpers/worldSessions').registerSessions([leader, member]);

        await hire('3960');
        await hire('3965');
        actor.setLocXYZH(wall);
        await use(3960);
        const fixed = findMarker(3960);
        assert(fixed, 'using the native ticket leaves a visible ground object');
        assert(sent.some(packet => packet[0] === 0x0b && packet.readInt32LE(1) === fixed.fetchId()));
        assert.deepEqual(position(fixed), { ...wall, head: 0 });
        assert.equal(actor.backpack.fetchItemFromSelfId(3960), undefined);
        assert.equal(object('mercenary-preview').fetchSelfId(), 12301);
        assert(castle.state.residence.mercenaries.some(guard => guard.npcId === 12301));

        await use(3965);
        assert.equal(actor.backpack.fetchItemFromSelfId(3965).fetchAmount(), 1, 'too close keeps the ticket');
        assert(!findMarker(3965));
        const nearby = { ...wall, locX: wall.locX + 60 };
        actor.setLocXYZH(nearby);
        await use(3965);
        assert(findMarker(3965));
        assert.equal(actor.backpack.fetchItemFromSelfId(3965), undefined);

        World.pickupItem(member, member.actor, fixed);
        assert.equal(findMarker(3960), fixed, 'another clan member cannot claim the lord’s ticket');
        actor.setLocXYZH(wall);
        World.pickupItem(leader, actor, fixed);
        await waitForCastleService(leader);
        assert.equal(actor.backpack.fetchItemFromSelfId(3960).fetchAmount(), 1);
        assert(!findMarker(3960));
        assert(sent.some(packet => packet[0] === 0x12 && packet.readInt32LE(1) === fixed.fetchId()));
        assert.equal(castle.state.residence.mercenaries.length, 1);
        await use(3960);
        assert(findMarker(3960));

        const existing = structuredClone(castle.state.residence.mercenaries);
        castle.revise(next => {
            for (let i = 0; i < 9; i++) next.residence.mercenaries.push({ ...pos, locY: pos.locY + 80 * (i + 1), npcId: 12301 });
        });
        try {
            actor.setLocXYZH(pos);
            await hire('3960');
            actor.setLocXYZH({ ...pos, locX: pos.locX - 60 });
            await use(3960);
            assert.equal(actor.backpack.fetchItemFromSelfId(3960).fetchAmount(), 1, 'the 11th Gludio sword ticket is rejected');
            assert.equal(castle.state.residence.mercenaries.length, 11);
        } finally {
            castle.revise(next => { next.residence.mercenaries = existing; });
        }
        castle.revise(next => {
            for (let i = 0; i < 48; i++) next.residence.mercenaries.push({ ...pos, locY: pos.locY + 80 * (i + 1), npcId: 12302 + i % 8 });
        });
        try {
            await use(3960);
            assert.equal(actor.backpack.fetchItemFromSelfId(3960).fetchAmount(), 1, 'the 51st Gludio ticket is rejected');
            assert.equal(castle.state.residence.mercenaries.length, 50);
        } finally {
            castle.revise(next => { next.residence.mercenaries = existing; });
        }
        actor.setLocXYZH(require('../src/GameServer/World/TownRespawn').towns.gludio_town);
        await use(3960);
        assert.equal(actor.backpack.fetchItemFromSelfId(3960).fetchAmount(), 1, 'outside the siege zone the ticket stays in the bag');
    } finally {
        World.user = oldUsers;
        leader.dataSendToMe = send;
        actor.setIsOnline(online[0]);
        member.actor.setIsOnline(online[1]);
    }
}

function verifyMercenaryDeployment(store, config, leader) {
    const time = now;
    const state = store.loadCastleSiege(1);
    const posted = state.residence.mercenaries;
    assert.equal(posted.length, 2);
    Siege.stop(World);
    assert(!World.items.spawns.some(item => item.castleMercenary));
    Siege.start(World, store, config, () => now);
    assert.deepEqual(World.items.spawns.filter(item => item.castleMercenary).map(item => item.fetchSelfId()).sort(), [3960, 3965]);
    const castle = Siege.battlefield(1);
    try {
        castle.revise(next => { next.startsAt = now + 1000; next.endsAt = now + 60000; next.registrations[2] = 'attacker'; });
        now += 1000;
        castle.tick();
        assert(castle.active());
        const spare = leader.actor.backpack.fetchItemFromSelfId(3960);
        assert.throws(() => require('../src/GameServer/Siege/CastleServices').placeMercenary(leader, spare), /during a siege/);
        assert.equal(spare.fetchAmount(), 1);
        assert(!World.items.spawns.some(item => item.castleMercenary), 'tickets disappear as siege guards spawn');
        for (const { npcId, ...coords } of posted) {
            const guard = [...castle.guards.values()].find(npc => npc.fetchSelfId() === npcId);
            assert(guard);
            assert.deepEqual(position(guard), coords);
            assert.equal(guard.siegeStationary, npcId === 12301);
        }
        now = castle.state.endsAt;
        castle.tick();
        assert.equal(castle.state.residence.mercenaries, undefined, 'the next siege uses up both postings');
    } finally {
        Siege.stop(World);
        store.saveCastleSiege(1, state);
        now = time;
        Siege.start(World, store, config, () => now);
    }
}

async function verifyCastleResidence(leader, member, rival, phase) {
    const active = phase === 'capture';
    const actor = leader.actor;
    const original = position(actor);
    const originalMember = position(member.actor);
    const originalRival = position(rival.actor);
    const sent = [];
    const previous = [leader.dataSendToMe, leader.dataSendToMeAndOthers];
    const native = invoke('GameServer/Network/Opcodes').table;
    const services = require('../src/GameServer/Siege/CastleNpc');
    const warehouse = require('../src/GameServer/Warehouse/PersonalWarehouse');
    const seat = require('../src/GameServer/Siege/Thrones');
    const switchAction = require('../src/GameServer/Actor/Generics/BasicAction');
    const chamberlain = object('service', 'chamberlain');
    const castle = Siege.battlefield(GLUDIO.id);
    const talk = (session, npc) => {
        session.actor.setLocXYZH(position(npc));
        sent.length = 0;
        World.npcTalk(session, npc);
        return sent.find(packet => packet[0] === 0x0f)?.subarray(5).toString('utf16le') || '';
    };
    const act = (...args) => services.handle(leader, ['castle-service', ...args]);
    [leader.dataSendToMe, leader.dataSendToMeAndOthers] = [packet => sent.push(packet), packet => sent.push(packet)];
    try {
        assert.equal(Siege.active(), active);
        for (const role of ['chamberlain', 'warehouse', 'blacksmith', 'mercenary', 'wyvern']) {
            assert(object('service', role), role + ' is spawned');
            const html = talk(leader, object('service', role));
            assert(html, role + ' has an NPC dialog');
            assert.equal(html.includes('reserved for'), false, role + ' checks the siege phase');
        }
        assert.equal(talk(leader, chamberlain).includes('Dismiss outsiders'), !active);
        if (active) {
            const evictions = mock.method(castle, 'evictInside', NOOP);
            try {
                await act('banish-confirm');
                assert.doesNotMatch(sent.at(-2).subarray(5).toString('utf16le'), /Dismiss all visitors now/);
                await act('banish');
                assert.equal(evictions.mock.callCount(), 0);
            } finally { evictions.mock.restore(); }
        }
        const hallTeleporter = [...castle.objects].find(npc => npc.siegeKey === 'teleporter' && npc.fetchSelfId() === 12327);
        assert.match(talk(leader, hallTeleporter), /Out of the castle/);
        if (active) {
            await act('teleport', '388');
            assert.deepEqual(position(actor), { locX: -18484, locY: 113897, locZ: -2772, head: 0 });
            assert.equal(object('door', 19210001).siegeOpen, false);
            talk(rival, hallTeleporter);
            const before = position(rival.actor);
            await services.handle(rival, ['castle-service', 'teleport', '388']);
            assert.deepEqual(position(rival.actor), before);
        }
        talk(leader, object('service', 'warehouse'));
        assert.equal(warehouse.isWarehouseNpc(leader), true);
        talk(rival, object('service', 'warehouse'));
        assert.equal(warehouse.isWarehouseNpc(rival), false, 'members of another clan cannot use the castle warehouse');
        assert.match(talk(leader, object('service', 'mass')), /Start mass teleport/);
        const [id, locX, locY, locZ] = GLUDIO.residence.throne;
        actor.setLocXYZH({ locX, locY, locZ, head: 0 });
        actor.state.setSeated(false);
        actor.state.setAnimated(false);
        sent.length = 0;
        seat.sync(leader, actor, true);
        const binding = sent.find(packet => packet[0] === 0x99);
        assert.equal(binding.readInt32LE(1), id);
        const select = Buffer.alloc(18);
        select.writeInt32LE(binding.readInt32LE(5), 1);
        native[0x04](leader, select);
        assert.equal(actor.fetchDestId(), binding.readInt32LE(5));
        const sit = Buffer.alloc(5);
        native[0x1d](leader, sit);
        assert.equal(actor.state.fetchSeated(), true);
        assert.equal(sent.find(packet => packet[0] === 0xe1).readInt32LE(5), id);
        actor.state.setAnimated(false);
        switchAction(leader, actor, { actionId: 0 });
        assert.equal(actor.state.fetchSeated(), false);
        actor.state.setAnimated(false);
        assert.equal(actor.castleChair, null);

        if (phase === 'uncontested') {
            assert.match(talk(leader, chamberlain), /Taxes and treasury/);
            console.log('Castle residence unlocked immediately when an uncontested capture finished the siege');
            return;
        }

        talk(leader, chamberlain);
        await act('service-doors', '1');
        for (const id of [19210007, 19210008, 19210009]) assert.equal(object('door', id).siegeOpen, true);
        const station = position(object('door', 19210008));
        assert.equal(Barriers.blocks(station.locX - 30, station.locY, station.locZ,
            station.locX + 30, station.locY, station.locZ), false, 'the station gate blocks movement only while closed');
        if (!active) {
            await act('deposit', '50000');
            assert.equal(Siege.status().residence.treasury, 50000);
        }
        if (active) {
            await act('service-doors', '0');
            assert.equal(object('door', 19210008).siegeOpen, false);
            assert(Barriers.blocks(station.locX - 30, station.locY, station.locZ, station.locX + 30, station.locY, station.locZ));
            const doorman = object('doorman', 'outer');
            talk(leader, doorman);
            await act('default-gate', '1');
            assert.equal(object('door', 19210001).siegeOpen, true);
            talk(rival, doorman);
            await services.handle(rival, ['castle-service', 'default-gate', '0']);
            assert.equal(object('door', 19210001).siegeOpen, true, 'a rival cannot close the owner’s gate');
            castle.replaceDoors();
            assert.equal(object('door', 19210001).siegeOpen, true);
            await act('default-gate', '0');
            assert.equal(object('door', 19210001).siegeOpen, false);
            const mass = object('service', 'mass');
            talk(leader, mass);
            assert.deepEqual(Siege.castleDestination(actor), position(mass));
            assert.deepEqual(Siege.restartOptions(actor).castle, position(mass));
            await act('mass');
            assert.equal(castle.massAt, now + 30000);
            const oldUsers = World.user;
            const manager = invoke('GameServer/Bot/BotManager');
            const oldBots = manager.sessions;
            const defender = player(2000050, actor.fetchClanId(), position(mass));
            const companion = player(2000051, rival.actor.fetchClanId(), position(mass), 'bot_siege_mass');
            companion.partyCompanion = true;
            companion.followPlayerSession = leader;
            companion.actor.state.setDead(true);
            const remote = player(2000052, actor.fetchClanId(), GLUDIO.herald.position, 'bot_siege_remote');
            remote.partyCompanion = true;
            remote.followPlayerSession = leader;
            const users = [leader, defender, companion, remote];
            const online = users.map(session => session.actor.fetchIsOnline());
            try {
                manager.sessions = [companion, remote];
                users.forEach(session => session.actor.setIsOnline(true));
                require('./helpers/worldSessions').registerSessions(users);
                now += 30000;
                Siege.tick();
            } finally {
                World.user = oldUsers;
                manager.sessions = oldBots;
                users.forEach((session, index) => session.actor.setIsOnline(online[index]));
            }
            assert.equal(actor.fetchLocZ(), GLUDIO.residence.mass.arrival[4]);
            assert.equal(defender.actor.fetchLocZ(), GLUDIO.residence.mass.arrival[4]);
            assert.equal(companion.actor.isDead(), true, 'mass teleport cannot revive an enemy companion');
            assert.equal(companion.actor.teleportSequence, undefined);
            assert.equal(remote.actor.teleportSequence, undefined, 'a companion outside the platform cannot follow the leader');
            console.log('Castle residence immediately after a contested capture passed');
            return;
        }

        assert.equal(actor.backpack.fetchTotalAdena(), 450000);
        await act('withdraw', '10000');
        assert.equal(Siege.status().residence.treasury, 40000);
        assert.equal(actor.backpack.fetchTotalAdena(), 460000);
        await act('tax', '10');
        assert.equal(Siege.status().residence.tax, 10);
        const merchant = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(World,
            Data.npcRow(7256), require('../src/GameServer/World/TownRespawn').towns.gludin_village);
        talk(leader, merchant);
        const economy = require('../src/GameServer/Siege/CastleServices');
        const castleTax = economy.shopTaxes(leader, [{ selfId: 1835, price: 7 }, { selfId: 1, price: 99 }]);
        assert.equal(castleTax.siege, castle, 'Gludin merchants pay Gludio');
        const shop = { itemIds: new Set([1835, 1]), castleTax };
        leader.activeNpcShop = shop;
        await economy.purchaseTaxedShop(leader, shop, [{ selfId: 1835, amount: 2 }, { selfId: 1, amount: 2 }]);
        assert.equal(Siege.status().residence.treasury, 40021, 'tax is rounded once on the 212 Adena basket');
        assert.equal(Siege.taxIncome24h(now).find(row => row.castleId === castle.definition.id).amount, 21);
        assert.equal(actor.backpack.fetchTotalAdena(), 460000 - 233);
        assert.equal(actor.backpack.fetchItemFromSelfId(1835).fetchAmount(), 2);
        assert.deepEqual(actor.backpack.fetchItems().filter(item => item.fetchSelfId() === 1).map(item => item.fetchAmount()), [1, 1]);
        const itemsBefore = await Database.fetchItems(actor.fetchId());
        await assert.rejects(economy.purchaseTaxedShop(leader, shop, [{ selfId: 1, amount: 4000 }]), /inventory is full/);
        assert.equal(Siege.status().residence.treasury, 40021);
        assert.equal(actor.backpack.fetchTotalAdena(), 460000 - 233);
        assert.deepEqual(await Database.fetchItems(actor.fetchId()), itemsBefore);
        invoke('GameServer/World/Generics/SpawnNpcs').despawnQuestNpc(World, merchant, leader);
        talk(leader, chamberlain);
        await act('set-function', 'support', '1');
        assert.equal(Siege.status().residence.functions.support.level, 1);
        await act('buff', '1204');
        assert(invoke('GameServer/Effects/EffectStore').list(actor).some(effect => effect.id === 1204),
            'the chamberlain casts the mapped C4 support spell');
        await act('crown');
        await act('crown');
        assert.equal(actor.backpack.fetchItems().filter(item => item.fetchSelfId() === 6841).length, 1);
        talk(leader, object('service', 'blacksmith'));
        await act('recipe', '1', '0');
        assert.equal(actor.backpack.fetchItemFromSelfId(5098), undefined);
        assert.equal(actor.backpack.fetchItemFromSelfId(5859).fetchAmount(), 1);
        talk(leader, chamberlain);
        await act('manor-seed', '5017', '20', '10');
        const nextPeriod = castle.state.residence.manor.pending.seeds[5017].starts;
        assert.equal(castle.state.residence.manor.seeds?.[5017], undefined);
        const clockBeforeManor = now;
        try {
            now = nextPeriod;
            castle.tick();
            const manor = object('service', 'manor');
            talk(leader, manor);
            await require('../src/GameServer/Siege/CastleManor').handle(leader, ['castle-manor', 'buy', '5017', '2']);
            assert.equal(actor.backpack.fetchItemFromSelfId(5017).fetchAmount(), 2);
            assert.equal(castle.state.residence.manor.seeds[5017].left, 18);
        } finally {
            now = clockBeforeManor;
        }
        const doorman = object('doorman', 'outer');
        talk(member, doorman);
        await services.handle(member, ['castle-service', 'gate', '1']);
        assert.equal(object('door', 19210001).siegeOpen, false, 'a member can use a Lisvus doorman');

        const mercenary = object('service', 'mercenary');
        talk(leader, mercenary);
        await verifyMercenaryPosting(leader, member, castle, id => act('hire', id), sent);

        const wyvern = object('service', 'wyvern');
        talk(leader, wyvern);
        const pet = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(World,
            { ...Data.npcRow(7256), selfId: 12526 }, position(actor));
        pet.petData = {};
        pet.fetchLevel = () => 55;
        actor.pet = pet;
        const mount = require('../src/GameServer/Pets/PetMount');
        const stats = require('../src/GameServer/Pets/PetRules').stats(12621, actor.fetchLevel());
        const gauge = () => sent.findLast(packet => packet[0] === 0x6d && packet.readInt32LE(1) === 3);
        const food = actor.backpack.fetchItemFromSelfId(6316);
        mock.timers.enable({ apis: ['setInterval'] });
        try {
            await act('wyvern');
            assert.equal(actor.isFlying(), true);
            assert.equal(actor.pet, null);
            assert.equal(actor.backpack.fetchItemFromSelfId(1460), undefined);
            const ride = sent.find(packet => packet[0] === 0x86);
            assert.equal(ride.readInt32LE(9), 2, 'native Ride has the wyvern mount type');
            assert.equal(ride.readInt32LE(13), 1012621);
            assert.equal(gauge().readInt32LE(5), Math.floor(stats.maxFeed * 10000 / stats.feedNormal));
            actor.backpack.useItem(leader, food.fetchId());
            assert.equal(food.fetchAmount(), 2, 'feeding a full wyvern leaves the food in the bag');
            mock.timers.tick(10000);
            assert.equal(gauge().readInt32LE(9) - gauge().readInt32LE(5), 10000);
            actor.state.setHits(true);
            mock.timers.tick(110000);
            assert.equal(gauge().readInt32LE(5), Math.floor((stats.maxFeed - stats.feedNormal - 11 * stats.feedBattle) * 10000 / stats.feedBattle));
            actor.backpack.useItem(leader, food.fetchId());
            assert.equal(food.fetchAmount(), 1);
            assert.equal(actor.wyvernFeed.current, stats.maxFeed - stats.feedNormal - 11 * stats.feedBattle + 450);
            mock.timers.tick(600000);
            assert.equal(actor.backpack.fetchItemFromSelfId(6316), undefined, 'a hungry wyvern takes food from its rider');
            assert.equal(actor.isFlying(), true);
            mock.timers.tick(1500000);
            assert.equal(actor.isFlying(), false, 'an unfed wyvern dismounts its rider');
            assert.equal(actor.wyvernFeed, undefined);
            assert.equal(gauge().readInt32LE(5), 0);
            assert(sent.some(packet => packet[0] === 0x64 && packet.readInt32LE(1) === 1248));
        } finally {
            actor.state.setHits(false);
            if (actor.isFlying()) mount.dismount(leader, actor, true);
            mock.timers.reset();
        }
        await verifyRegalia(leader, member.actor.fetchId());
        assert.deepEqual(Database.loadCastleSiege(1).residence, Siege.status().residence);
        console.log('Castle residence after the siege timer passed');
    } finally {
        actor.setLocXYZH(original);
        member.actor.setLocXYZH(originalMember);
        rival.actor.setLocXYZH(originalRival);
        [leader.dataSendToMe, leader.dataSendToMeAndOthers] = previous;
    }
}

function walkFlagRoute(session, to, budget) {
    const { allowsStep } = require('../src/GameServer/Siege/BotSiegeMovement');
    const bot = session.actor;
    const from = position(bot);
    for (const preserveTurns of [false, true]) {
        const path = Geo.findPath(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ, budget, { preserveTurns });
        if (!path?.length || distance(path.at(-1), to) > 48) continue;
        let previous = from;
        if (path.every(point => {
            const allowed = allowsStep(previous, point);
            previous = point;
            return allowed;
        })) {
            bot.setLocXYZH(path.at(-1));
            return;
        }
    }
    throw Error('blocked ' + session.siegeDefensePost?.kind + ' from ' + JSON.stringify(from) + ' to ' + JSON.stringify(to));
}

function simulateFlagOrder(siege, flag, name, start, time) {
    const Assault = require('../src/GameServer/Siege/BotAssault');
    const Defense = require('../src/GameServer/Siege/BotDefense');
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    const ranges = invoke('GameServer/Actor/AttackRange');
    const profile = profileFor(siege.definition.id);
    const auto = name === 'auto';
    const members = (auto ? [57, 9, 5] : [57]).map((classId, index) => {
        const session = player(2098500 + index, 1, start, 'bot_route_' + index);
        session.actor.setIsOnline(true);
        session.actor.setClassId(classId);
        session.actor.setHp(session.actor.fetchMaxHp());
        session.botSiegeCastleId = siege.definition.id;
        return session;
    });
    const party = members.map(s => s.actor.fetchId());
    for (const session of members) session.botSiegeParty = party;
    const sentries = auto ? [0, 2, 3].map(group => {
        const guard = player(2098510 + group, 1, start, 'bot_route_guard_' + group);
        guard.actor.setIsOnline(true);
        guard.botSiegeParty = [guard.actor.fetchId()];
        return guard;
    }) : [];
    const parties = auto ? [sentries[0].botSiegeParty, party, sentries[1].botSiegeParty, sentries[2].botSiegeParty] : [party];
    const order = { clanId: 1, parties, until: siege.state.endsAt };
    const all = [...members, ...sentries];
    const registry = mock.method(World, 'registeredActorById', id => {
        const session = all.find(s => s.actor.fetchId() === id);
        return session && { session, actor: session.actor };
    });
    if (auto) {
        siege.state.botGarrison = order;
        for (const s of all) {
            const group = parties.indexOf(s.botSiegeParty);
            s.actor.setLocXYZH(Defense.defensePost(siege, profile, order, group, s.actor).point);
        }
    } else {
        const session = members[0];
        session.playerSiegeCastle = siege.definition.id;
        const group = { order: { kind: 'attack', target: 'flag-2' } };
        siege.playerSieges.set(1, { side: 'defender', attack: order, sessions: new Map([[session, { key: 'p1' }]]),
            groups: new Map([['p1', group]]) });
    }
    const arrived = new Set(), legs = new Set();
    const attack = mock.method(invoke(path.actor), 'attackExec', (_session, source, { id }) => {
        assert.equal(id, flag.fetchId());
        if (ranges.isWithinRange(source, flag, ranges.fetchNormalAttackRange(source))
            && Geo.hasLineOfSight(source.fetchLocX(), source.fetchLocY(), source.fetchLocZ(), flag.fetchLocX(), flag.fetchLocY(), flag.fetchLocZ()))
            arrived.add(source);
    });
    try {
        for (const session of members) session.actor.moveTo = ({ to, pathMaxNodes }) => {
            legs.add(session.siegeDefensePost?.kind || 'travel');
            walkFlagRoute(session, to, pathMaxNodes);
        };
        for (let tick = 0; tick < 24 && arrived.size < members.length; tick++) {
            for (const session of members) {
                if (arrived.has(session.actor)) continue;
                const before = session.actor.teleportSequence;
                session.siegeMoveAgainAt = 0;
                Assault.tick(session, session.actor, {}, time + tick * 2000);
                if (session.actor.teleportSequence !== before) assert.equal(session.lastDecision?.action, 'siege_visit_teleporter');
            }
        }
        assert.equal(arrived.size, members.length, 'reached attack range ' + arrived.size + '/' + members.length +
            ', orders ' + members.map(s => s.lastDecision?.action || 'none').join(','));
        return [...legs].join('/');
    } finally {
        delete siege.state.botGarrison;
        siege.playerSieges.delete(1);
        registry.mock.restore();
        attack.mock.restore();
        for (const { actor } of all) actor.destructor();
    }
}

async function verifyFlagRoutes(store) {
    const Defense = require('../src/GameServer/Siege/BotDefense');
    const Commands = require('../src/GameServer/Siege/PlayerSiege');
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    for (const { id } of CASTLES) store.saveCastleSiege(id, { startsAt: START, endsAt: START + 7200000,
        owner: 1, registrations: {}, battle: null });
    Siege.start(World, store, config, () => now);
    const primary = new Map();
    for (const { id } of CASTLES) {
        const siege = Siege.battlefield(id);
        primary.set(id, siege.findBotCamp());
        siege.revise(next => { next.registrations[2] = 'attacker'; });
    }
    now = START;
    Siege.tick();
    const failures = [];
    let sequence = 0;
    for (const castle of CASTLES) {
        const siege = Siege.battlefield(castle.id);
        const profile = profileFor(castle.id);
        const gate = profile.approaches[0];
        const posts = new Map([['gate', gate.inside]]);
        const scout = player(2098520, 1, gate.inside);
        scout.actor.setClassId(9);
        const wall = Defense.orderedPost(siege, Commands.resolve(siege, 'door-' + gate.door, 1), scout.actor);
        if (wall.kind === 'wall') posts.set('wall', wall.point);
        scout.actor.destructor();
        for (const tower of castle.lifeTowers) posts.set('crystal-' + tower.id, Commands.resolve(siege, 'tower-' + tower.id, 1).point);
        for (const step of profile.steps.filter(step => step.seal)) posts.set('hall-' + (step.artifact || castle.artifacts[0].npcId), step.anchor);
        posts.set('auto', gate.inside);
        for (const [site, camp] of [['main', primary.get(castle.id)], ['alternate', siege.findBotCamp()]]) {
            assert(camp, castle.name + ' needs a legal ' + site + ' flag site');
            const headquarters = { position: camp, hp: 158000 };
            siege.revise(next => { next.battle.flags[2] = headquarters; });
            siege.spawnFlag(2, headquarters);
            const flag = Commands.resolve(siege, 'flag-2', 1).target;
            for (const open of [false, true]) {
                for (const leaf of siege.doors.values()) if (leaf.siegeDoor.group === 'outer') leaf.siegeOpen = open;
                siege.updateBarriers();
                for (const [name, start] of posts) {
                    const label = [castle.name, site, open ? 'open' : 'closed', name].join(' ');
                    try {
                        const steps = simulateFlagOrder(siege, flag, name, start, now + 20000 * sequence++);
                        console.log('FLAG ROUTE PASS', label, steps);
                    } catch (error) {
                        console.log('FLAG ROUTE FAIL', label, error.message);
                        failures.push(label);
                    }
                }
            }
            siege.discard(flag);
        }
    }
    assert.equal(failures.length, 0, failures.join('\n'));
}

async function verifyCastleExchangeSafety(store) {
    const CastleServices = require('../src/GameServer/Siege/CastleServices');
    const InventoryQueue = require('../src/GameServer/Inventory/InventoryMutationQueue');
    await Database.createAccount('headless_1', 'fixture');
    const { insertId: rawCharId } = await Database.createCharacter('headless_1', {
        name: 'headless-char-1', race: 0, classId: 0, maxHp: 500, maxMp: 500,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    });
    const charId = Number(rawCharId);
    const [ch] = await Database.fetchCharacters('headless_1');
    const tpl = Data.classTemplates.find(r => r.classId === ch.classId);
    const talk = { objectId: 5001, selfId: 7001 };
    const npc = {
        fetchId: () => 5001,
        fetchSelfId: () => 7001,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        isDead: () => false
    };
    const siege = {
        definition: { id: 99 },
        store,
        state: { owner: 10, residence: { tax: 10, treasury: 0 }, manor: { seeds: {}, crops: {} } },
        active: () => false,
        clock: Date.now,
        tick: () => {},
        save: () => {}
    };
    const origBattlefield = Siege.battlefield;
    Siege.battlefield = id => (id === 99 ? siege : origBattlefield(id));
    const session = {
        accountId: 'headless_1',
        activeNpcTalk: talk,
        packets: [],
        dataSendToMe(p) { this.packets.push(p); },
        dataSendToOthers() {},
        dataSendToMeAndOthers(p) { this.packets.push(p); }
    };
    const actor = session.actor = new Actor(session, {
        ...utils.crushOb(tpl),
        ...ch,
        hp: 500,
        mp: 500,
        maxLoad: 100,
        isOnline: true,
        items: [],
        paperdoll: {}
    });
    try {
        const adenaRow = await Database.setItem(charId, { selfId: 57, amount: 100000, name: 'Adena', slot: 0, equipped: false });
        actor.backpack.insertItem(Number(adenaRow.insertId), 57, { amount: 100000, equipped: false });
        const keepRow = await Database.setItem(charId, { selfId: 1061, amount: 3, name: 'Healing Potion', slot: 0, equipped: false });
        actor.backpack.insertItem(Number(keepRow.insertId), 1061, { amount: 3, equipped: false });
        const keepItem = actor.backpack.fetchItemRaw(Number(keepRow.insertId));

        const lightItem = Data.items.find(i => i.etc?.stackable && i.template?.mass > 0 && i.template.mass <= 20);
        const heavyItem = Data.items.find(i => i.etc?.stackable && i.template?.mass >= 150);
        assert.ok(lightItem && heavyItem, 'found light and heavy stackable items');

        const shopContext = {
            itemIds: new Set([lightItem.selfId, heavyItem.selfId]),
            castleTax: {
                siege,
                npc,
                talk,
                owner: 10,
                rate: 10,
                basePrices: new Map([[lightItem.selfId, 100], [heavyItem.selfId, 100]])
            }
        };
        session.activeNpcShop = shopContext;

        // Positive control: light taxed purchase within maxLoad succeeds.
        await CastleServices.purchaseTaxedShop(session, shopContext, [{ selfId: lightItem.selfId, amount: 1 }]);
        assert.equal(actor.backpack.fetchItemFromSelfId(lightItem.selfId)?.fetchAmount(), 1, 'light taxed purchase succeeds');

        // Heavy taxed purchase exceeding maxLoad (100) must be rejected without charging Adena.
        const adenaBeforeHeavy = actor.backpack.fetchTotalAdena();
        await assert.rejects(
            () => CastleServices.purchaseTaxedShop(session, shopContext, [{ selfId: heavyItem.selfId, amount: 5 }]),
            /weight|load|heavy/i,
            'purchaseTaxedShop must reject purchases exceeding maxLoad'
        );
        assert.equal(actor.backpack.fetchTotalAdena(), adenaBeforeHeavy);

        // InventoryMutationQueue lock must be held while CastleServices.exchange executes, and tx-time trade guard must reject.
        let pendingDuringExchange = false;
        await CastleServices.exchange(session, siege, () => {
            pendingDuringExchange = InventoryQueue.hasPending(actor);
        }, () => ({ take: [], give: [] }));
        assert.equal(pendingDuringExchange, true, 'CastleServices.exchange must run under InventoryMutationQueue');

        let releaseBlocker;
        const blocker = new Promise(resolve => { releaseBlocker = resolve; });
        const holding = InventoryQueue.run(InventoryQueue.target(actor), () => blocker);
        const queuedExchange = CastleServices.exchange(session, siege, () => {}, () => ({ take: [[57, 10]], give: [] }));
        session.activeTrade = { id: 'trade-opened-while-queued' };
        releaseBlocker();
        await holding;
        await assert.rejects(queuedExchange, /other transaction/i, 'CastleServices.exchange must re-check trade guard at tx-time');
        delete session.activeTrade;

        // Mismatched in-memory vs SQLite stack amount must be rejected by usable().
        const adenaItem = actor.backpack.fetchItemFromSelfId(57);
        const realAdena = adenaItem.fetchAmount();
        adenaItem.model.amount = realAdena - 1;
        await assert.rejects(
            () => CastleServices.exchange(session, siege, () => {}, () => ({ take: [[57, 10]], give: [] })),
            /required items/i,
            'CastleServices.exchange usable() must reject stack whose in-memory amount diverges from SQLite'
        );
        adenaItem.model.amount = realAdena;

        // Deleting a lower-id stack alongside updating a higher-id stack must fire onInventoryChange for both and keep bindings intact.
        assert.ok(adenaItem.fetchId() < keepItem.fetchId(), 'adena stack has lower row id than potion stack');
        const notified = [];
        const prevOnChange = actor.backpack.onInventoryChange;
        actor.backpack.onInventoryChange = selfId => {
            notified.push(selfId);
            prevOnChange?.(selfId);
        };
        try {
            await CastleServices.exchange(session, siege, () => {}, () => ({
                take: [[57, realAdena], [1061, 1]],
                give: []
            }));
        } finally {
            actor.backpack.onInventoryChange = prevOnChange;
        }
        assert.ok(notified.includes(57), 'onInventoryChange must fire for depleted lower-id stack (57)');
        assert.ok(notified.includes(1061), 'onInventoryChange must fire for updated higher-id stack (1061) in the same exchange');
        assert.equal(keepItem.fetchAmount(), 2);
        const revBefore = actor.backpack.inventoryRevision;
        keepItem.setAmount(3);
        assert.ok(
            actor.backpack.inventoryRevision > revBefore,
            'remaining ItemModel must stay bound to backpack after stack deletion in CastleServices.exchange'
        );
    } finally {
        Siege.battlefield = origBattlefield;
        actor.destructor();
        await Database.execute(['DELETE FROM castle_sieges WHERE castleId = ?', [99]]);
        await Database.execute(['DELETE FROM castle_tax_income WHERE castleId = ?', [99]]);
        await Database.execute(['DELETE FROM items WHERE characterId = ?', [charId]]);
        await Database.execute(['DELETE FROM characters WHERE id = ?', [charId]]);
        await Database.execute(['DELETE FROM accounts WHERE username = ?', ['headless_1']]);
    }
}

function verifyStrifeMercenarySkills() {
    const Npc = invoke('GameServer/Npc/Npc');
    const NpcSkills = invoke('GameServer/Npc/NpcSkills');
    const Catalog = require('../src/GameServer/Events/SevenSigns/Catalog');
    const makeMerc = (baseId, targetId) => {
        const tpl = structuredClone(Data.npcRow(baseId));
        if (targetId !== baseId) {
            const [name, level, maxHp, maxMp, pAtk, pDef, mAtk, mDef, atkSpd, castSpd] = Catalog.mercenaries[targetId];
            tpl.selfId = targetId;
            Object.assign(tpl.template, { name, level });
            Object.assign(tpl.vitals, { maxHp, maxMp });
            Object.assign(tpl.stats, { pAtk, pDef, mAtk, mDef, atkSpd, castSpd });
        }
        return new Npc(990000 + targetId, { ...utils.crushOb(tpl), locX: 0, locY: 0, locZ: 0 });
    };

    // Positive control: base Cleric (12304, 12309) and Wizard (12305, 12310) carry siege Heal 4027 and Magic Attack 4026.
    for (const id of [12304, 12309]) {
        assert.ok(NpcSkills.forNpc(makeMerc(id, id)).some(s => s.fetchSelfId() === 4027), `base Cleric ${id} has Heal 4027`);
    }
    for (const id of [12305, 12310]) {
        assert.ok(NpcSkills.forNpc(makeMerc(id, id)).some(s => s.fetchSelfId() === 4026), `base Wizard ${id} has Magic Attack 4026`);
    }

    // Dawn (12722..12731) and Dusk (12752..12761) Seal of Strife variants must preserve Cleric (4027) and Wizard (4026) skills.
    for (const [baseId, strifeId, expectedSkill] of [
        [12304, 12725, 4027],
        [12309, 12730, 4027],
        [12304, 12755, 4027],
        [12309, 12760, 4027],
        [12305, 12726, 4026],
        [12310, 12731, 4026],
        [12305, 12756, 4026],
        [12310, 12761, 4026]
    ]) {
        const merc = makeMerc(baseId, strifeId);
        const ids = NpcSkills.forNpc(merc).map(s => s.fetchSelfId());
        assert.ok(ids.includes(expectedSkill), `Strife mercenary ${strifeId} must retain skill ${expectedSkill} (got ${ids})`);
        if (expectedSkill === 4026) {
            assert.ok(merc.fetchSiegeGuardSpells().some(s => s.fetchSelfId() === 4026),
                `Strife wizard ${strifeId} must expose spell 4026 to siege guard combat`);
        }
    }

    // Non-caster Strife mercenaries (Sword/Pole/Bow) remain skill-less like their base templates.
    for (const [baseId, strifeId] of [[12301, 12722], [12303, 12724], [12301, 12752], [12308, 12759]]) {
        assert.deepEqual(NpcSkills.forNpc(makeMerc(baseId, strifeId)), []);
    }
}

async function main() {
    Data.init();
    verifyCastleServiceData();
    Database.init();
    const store = Database;
    World.user = { sessions: [], revision: 0 };
    World.npc = { spawns: [], grid: {}, nextId: 1000000, gridKeys: new WeakMap() };
    World.items = { spawns: [], nextId: 5000000, byLeader: new Map() };
    await Database.createAccount('player_siege', 'fixture');
    const { insertId: leaderId } = await Database.createCharacter('player_siege', {
        name: 'SiegeLeader', race: 4, classId: 57, maxHp: 2000, maxMp: 2000, sex: 0, face: 0, hair: 0, hairColor: 0,
        ...GLUDIO.herald.position
    });
    for (const [selfId, amount] of [[2131, 370], [1459, 300], [57, 500000], [5098, 3000], [1460, 10], [6316, 2], [6838, 1]]) {
        await Database.execute(['INSERT INTO items(characterId,selfId,name,amount) VALUES (?,?,?,?)',
            [leaderId, selfId, 'Siege material', amount]]);
    }
    const gems = async () => (await Database.fetchItems(leaderId)).find(item => item.selfId === 2131)?.amount || 0;
    const leader = player(leaderId, 1, GLUDIO.herald.position, 'player_siege', await Database.fetchItems(leaderId));
    const member = player(2000002, 1, GLUDIO.herald.position);
    const rival = player(2000003, 2, GLUDIO.herald.position);
    const outsider = player(2000004, 0, GLUDIO.herald.position);
    const rules = require('../src/GameServer/Siege/Rules');
    const daily = rules.settings({ intervalDays: 1, durationMinutes: 120, registrationLeadMinutes: 1440 });
    const first = rules.firstState(START, daily);
    const after = rules.nextState(first, first.endsAt, daily);
    assert(after.startsAt - daily.applicationLead > first.endsAt, 'legacy daily schedules reopen registration');
    const bot = player(2000005, 1, GLUDIO.herald.position, 'bot_siege_test');
    const straggler = player(2000006, 1, GLUDIO.artifact.position);
    const clans = new Map([
        [1, { id: 1, leaderId: leader.actor.fetchId(), level: 4, name: 'First', members: [] }],
        [2, { id: 2, leaderId: rival.actor.fetchId(), level: 4, name: 'Rival', members: [] }]
    ]);
    const originalFind = ClanService.findById;
    ClanService.findById = id => clans.get(id);
    try {
        if (process.argv.includes('--flag-routes')) {
            await verifyFlagRoutes(store);
            return;
        }
        if (process.argv.includes('--rivals-only')) {
            await verifyRivals(store, clans);
            return;
        }
        await verifyCastleExchangeSafety(store);
        verifyStrifeMercenarySkills();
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

        const wallArcher = object('guard', 286);
        const NpcAggro = invoke('GameServer/Npc/NpcAggro');
        const bridge = { locX: -18275, locY: 113681, locZ: -2768, head: 0 };
        leader.actor.setLocXYZH(bridge);
        outsider.actor.setLocXYZH(bridge);
        assert.equal(invoke('GameServer/Npc/TownGuard').isTownGuard(wallArcher), false);
        assert.equal(NpcAggro.aggroRadius(wallArcher), 1100);
        assert.equal(NpcAggro.canEngage(wallArcher, outsider.actor, wallArcher.aggroEligibleAt), false);
        assert.equal(NpcAggro.canEngage(wallArcher, leader.actor, wallArcher.aggroEligibleAt - 1), false);
        assert.equal(NpcAggro.canEngage(wallArcher, leader.actor, wallArcher.aggroEligibleAt), true,
            'a Gludio archer on the wall acquires an attacker on the lower approach without taking damage first');
        const wasOnline = leader.actor.fetchIsOnline();
        leader.actor.setIsOnline(true);
        try {
            assert.deepEqual(NpcAggro.engageNearby(leader, leader.actor, { npcs: [wallArcher], now: wallArcher.aggroEligibleAt }),
                [wallArcher]);
            assert.equal(wallArcher.fetchCombatTarget(), leader.actor);
        } finally {
            wallArcher.abortCombatState(leader);
            leader.actor.setIsOnline(wasOnline);
        }
        const wizard = object('guard', 352);
        leader.actor.setLocXYZH({ locX: -18212, locY: 110650, locZ: -2520 });
        assert(wizard.hasCombatLineOfSight(leader.actor));
        assert(!wizard.isTargetInAttackRange(leader.actor));
        assert.equal(wizard.selectCombatSkill(leader.actor, () => 0.99)?.fetchSelfId(), 4026,
            'a siege wizard uses a ready spell at range even when a normal monster would choose melee');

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
        assert.equal(store.loadCastleSiege(1).battle.flags[1].hp, 158000, 'ordinary C4 headquarters start at full template HP');
        assert.equal(object('flag', 1).fetchMaxHp(), 158000);
        assert.equal(object('flag', 1).fetchHp(), 158000);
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
        // A cleared party marker is a valid state for a player's session.
        member.botSiegeParty = false;
        assert.equal(validatePosition(member, validation), true, 'C4 accepts a movement report through an open breach');
        delete member.botSiegeParty;
        assert.equal(store.loadCastleSiege(1).battle.interiorEntrants[member.actor.fetchId()], 1);

        const gludioBattlefield = Siege.battlefield(1);
        const siegeBot = bot.actor;
        siegeBot.setIsOnline(true);
        siegeBot.setLocXYZH(before);
        try {
            assert.equal(Siege.admitMovement(siegeBot, after), false, 'clan membership alone does not admit a bot through the breach');
            bot.plan = 'hunting';
            siegeBot.moveTo({ from: before, to: after });
            assert(!contains(position(siegeBot), GLUDIO.castleGrounds), 'the catch-up warp obeys siege entry');
            assert.equal(bot.lastPathfinding?.movementRejected, true);
            bot.plan = 'pk_hunting';
            const march = async () => {
                siegeBot.moveTo({ from: position(siegeBot), to: after });
                const until = Date.now() + 4000;
                while (siegeBot.state.fetchTowards() && Date.now() < until) {
                    await new Promise(resolve => setTimeout(resolve, 25));
                }
                assert(!siegeBot.state.fetchTowards(), 'the movement request is resolved');
            };
            await march();
            assert(!contains(position(siegeBot), GLUDIO.castleGrounds), 'server-driven walking also checks membership at the breach');
            assert.equal(bot.lastPathfinding?.movementRejected, true);

            siegeBot.setLocXYZH(before);
            const actorId = siegeBot.fetchId();
            gludioBattlefield.revise(next => { next.botAttacks = { 1: { clanId: 1, memberIds: [actorId] } }; });
            await march();
            assert(contains(position(siegeBot), GLUDIO.castleGrounds), 'a member of the assault roster can walk through the breach');
            assert.equal(store.loadCastleSiege(1).battle.interiorEntrants[actorId], 1);
        } finally {
            siegeBot.automation.abortAll(siegeBot);
            siegeBot.setIsOnline(false);
            gludioBattlefield.revise(next => { delete next.botAttacks; });
        }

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
        await verifyCastleResidence(leader, member, rival, 'capture');
        // Siege end must clear a pending 8-minute massAt deadline that still extends past endsAt.
        const gludioSiege = Siege.battlefield(GLUDIO.id);
        const massService = object('service', 'mass');
        const leaderBeforeEnd = position(leader.actor);
        now = gludioSiege.state.endsAt - 60000;
        gludioSiege.revise(next => { for (const tower of GLUDIO.lifeTowers) next.battle.towers[tower.id] = 0; });
        leader.actor.setLocXYZH(position(massService));
        require('../src/GameServer/Siege/CastleServices').requestMass(gludioSiege, leader.actor);
        assert.equal(gludioSiege.massAt, gludioSiege.state.endsAt + 420000,
            'positive control: pre-end mass teleport with dead towers schedules past endsAt');
        leader.actor.setLocXYZH(leaderBeforeEnd);
        rival.actor.setLocXYZH(GLUDIO.artifact.position);
        const oldUsers = World.user;
        const rivalOnline = rival.actor.fetchIsOnline();
        try {
            rival.actor.setIsOnline(true);
            require('./helpers/worldSessions').registerSessions([rival]);
            now = START + 120 * 60000;
            Siege.tick();
            const exit = exitRestart();
            assert.equal(distance(position(rival.actor), exit), 0, 'the siege timer removes non-owners still inside');
        } finally {
            World.user = oldUsers;
            rival.actor.setIsOnline(rivalOnline);
        }
        assert.equal(gludioSiege.massAt, 0, 'siege end clears pending massAt deadline');
        assert.equal(Siege.active(), false);
        assert.equal(object('artifact'), undefined);
        assert(Siege.castleDestination(leader.actor));
        assert(Siege.changeGates(leader.actor, 'outer', true));
        assert.equal(object('door', 19210001).siegeOpen, true);
        assert.equal(store.loadCastleSiege(1).owner, 1);
        assert.deepEqual(Siege.status().registrations, {});
        await verifyCastleResidence(leader, member, rival, 'finished');
        verifyMercenaryDeployment(store, config, leader);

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
        await verifyCastleResidence(leader, member, rival, 'uncontested');
        Siege.stop(World);
        await verifyOtherCastles(store, clans, config);
        verifyOverlappingSieges(store, clans, config);
        await verifyBotAttack(store, clans);
        await verifyRivals(store, clans);
        verifyBotProfiles();
        for (const castle of CASTLES) {
            const profile = require('../src/GameServer/Siege/BotSiegeProfiles').profileFor(castle.id);
            for (const step of profile.steps) if (step.seal) verifySealHallFormation(castle, step.seal);
        }
        verifySealHallFormation(CASTLES.find(castle => castle.name === 'Giran'),
            { locX: 117859, locY: 145102, locZ: -2517 }, { locX: 117816, locY: 145080, locZ: -2512 });
        await verifyPlayerOrders(store, clans);
        await verifySiegeDiplomacy(store, clans);
        await verifySiegeTargetSpreading(store, clans);
        verifyPostRestartOverwhelmedProtection();
        verifyActiveBattlefieldPkImmunity();
        console.log('Gludio siege lifecycle, native casts, geometry and persistence checks passed');
        console.log('All other C4 castles: independent registration, geometry, guards, capture and restart checks passed');
    } finally {
        Siege.stop(World);
        for (const session of [leader, member, rival, outsider, bot, straggler]) session.actor?.destructor();
        await invoke('GameServer/Geodata/PathfindingWorkerPool').shutdown();
        ClanService.findById = originalFind;
        await invoke('GameServer/Social/InteractionMemoryRuntime').events.drain();
        await invoke('GameServer/Persistence/CharacterWriteQueue').flushAll();
        await Database.close();
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
}

function verifyActiveBattlefieldPkImmunity() {
    const ReceivedHit = invoke('GameServer/Actor/Generics/ReceivedHit');
    const ServerResponse = invoke('GameServer/Network/Response');
    const PvpJournal = invoke('PvpJournal');
    const BotPvpMemory = invoke('GameServer/Bot/AI/BotPvpMemory');
    const State = invoke('GameServer/Model/State');

    const saved = {
        hotKillJournal: PvpJournal.hotKill,
        hotKillMemory: BotPvpMemory.hotKill,
        updatePvpPk: Database.updateCharacterPvpPkKarma,
        saveChar: Database.saveCharacter,
        isBot: World.isBotSession,
        users: World.user,
        userInfo: ServerResponse.userInfo,
        charInfo: ServerResponse.charInfo,
        relationChanged: ServerResponse.relationChanged
    };
    try {
        PvpJournal.hotKill = () => {};
        BotPvpMemory.hotKill = () => Promise.resolve();
        Database.updateCharacterPvpPkKarma = () => Promise.resolve();
        Database.saveCharacter = () => Promise.resolve();
        World.isBotSession = () => false;
        ServerResponse.userInfo = () => Buffer.alloc(0);
        ServerResponse.charInfo = () => Buffer.alloc(0);
        ServerResponse.relationChanged = () => Buffer.alloc(0);

        const mockStore = {
            loadCastleSiege: () => null,
            saveCastleSiege: () => {},
            fetchClanById: () => null
        };
        Siege.start(World, mockStore, { enabled: 'true', botSieges: 'false' });
        const siege = Siege.battlefield(GLUDIO.id);
        assert.ok(siege, 'Gludio siege runtime exists');

        const [minX, minY, , maxX, maxY] = GLUDIO.battlefield;
        const fieldPt = {
            locX: Math.round((minX + maxX) / 2),
            locY: Math.round((minY + maxY) / 2),
            locZ: -2500
        };
        const outsidePt = { locX: maxX + 5000, locY: maxY + 5000, locZ: -2500 };
        assert.equal(contains(fieldPt, GLUDIO.battlefield), true, 'fieldPt lies inside Gludio battlefield');
        assert.equal(contains(outsidePt, GLUDIO.battlefield), false, 'outsidePt lies outside Gludio battlefield');

        siege.state.owner = 6000099;
        siege.state.registrations = { '6000098': 'attacker' };
        siege.state.endsAt = Date.now() + 3600000;
        siege.state.battle = { startedAt: Date.now() - 1000, takeover: 0 };
        assert.equal(siege.active(), true, 'Gludio siege is active');

        const makeChar = (id, clanId, pt, { pvpFlag = 0 } = {}) => {
            const actor = {
                hp: 100, maxHp: 100, cp: 0, maxCp: 0,
                pk: 0, pvp: 0, karma: 0, pvpFlag,
                effects: {},
                state: new State(),
                loc: { ...pt },
                fetchId: () => id,
                fetchName: () => `headless-char-${id}`,
                fetchClanId: () => clanId,
                fetchLevel: () => 60,
                fetchLocX() { return this.loc.locX; },
                fetchLocY() { return this.loc.locY; },
                fetchLocZ() { return this.loc.locZ; },
                fetchHp() { return this.hp; },
                fetchMaxHp() { return this.maxHp; },
                setHp(v) { this.hp = v; },
                fetchCp() { return this.cp; },
                fetchMaxCp() { return this.maxCp; },
                setCp(v) { this.cp = v; },
                fetchPk() { return this.pk; },
                setPk(v) { this.pk = v; },
                fetchPvp() { return this.pvp; },
                setPvp(v) { this.pvp = v; },
                fetchKarma() { return this.karma; },
                setKarma(v) { this.karma = v; },
                fetchPvpFlag() { return this.pvpFlag; },
                setPvpFlag(v) { this.pvpFlag = v; },
                isDead() { return this.hp <= 0; },
                statusUpdateVitals() {},
                destructor() {},
                automation: { replenishVitals() {}, abortAll() {} },
                attack: {}
            };
            actor.session = {
                actor,
                accountId: `headless_${id}`,
                dataSendToMe() {},
                dataSendToOthers() {},
                dataSendToMeAndOthers() {}
            };
            return actor;
        }

        // Positive control: outside the active siege battlefield, an unregistered player killing an unflagged actor gets PK + Karma.
        const outKiller = makeChar(1, 0, outsidePt);
        const outVictim = makeChar(2, 6000098, outsidePt);
        ReceivedHit(outKiller.session, outVictim, 200, { source: outKiller });
        assert.strictEqual(outKiller.pk, 1, 'positive control: kill outside siege battlefield grants 1 PK');
        assert.ok(outKiller.karma > 0, 'positive control: kill outside siege battlefield grants positive karma');

        // Inside the active siege battlefield, an unregistered visitor killing a participant MUST NOT receive PK or Karma.
        const inKiller = makeChar(3, 0, fieldPt);
        const inVictim = makeChar(4, 6000098, fieldPt);
        ReceivedHit(inKiller.session, inVictim, 200, { source: inKiller });
        assert.strictEqual(
            inKiller.pk,
            0,
            `Killing inside an active Castle Siege battlefield must not grant PK to an unregistered visitor, got pk=${inKiller.pk}`
        );
        assert.strictEqual(
            inKiller.karma,
            0,
            `Killing inside an active Castle Siege battlefield must not grant Karma to an unregistered visitor, got karma=${inKiller.karma}`
        );

        // Summon/pet kill inside active siege battlefield must also suppress Karma.
        const petKiller = makeChar(5, 0, fieldPt);
        const petOwner = makeChar(6, 6000098, fieldPt);
        const pet = {
            fetchId: () => 1000006,
            fetchKind: () => 'Summon',
            fetchIsSummon: () => true,
            fetchOwnerId: () => petOwner.fetchId(),
            ownerSession: petOwner.session
        };
        World.user = { sessions: [petKiller.session, petOwner.session] };
        ReceivedHit.creditKill(petKiller.session, petKiller, pet);
        assert.strictEqual(petKiller.pk, 0, 'summon kill inside active siege battlefield grants 0 PK');
        assert.strictEqual(petKiller.karma, 0, 'summon kill inside active siege battlefield grants 0 Karma');

        // Boundary snipe: one combatant inside and one outside keeps normal PK + Karma rules.
        const borderKiller = makeChar(7, 0, fieldPt);
        const borderVictim = makeChar(8, 6000098, outsidePt);
        ReceivedHit(borderKiller.session, borderVictim, 200, { source: borderKiller });
        assert.strictEqual(borderKiller.pk, 1, 'cross-boundary kill still grants 1 PK');
        assert.ok(borderKiller.karma > 0, 'cross-boundary kill still grants positive karma');

        // Killing a PvP-flagged unregistered visitor inside active siege battlefield awards PvP (not PK/Karma) and clears flag.
        const defKiller = makeChar(9, 6000099, fieldPt);
        const flaggedVisitor = makeChar(10, 0, fieldPt, { pvpFlag: 1 });
        ReceivedHit(defKiller.session, flaggedVisitor, 200, { source: defKiller });
        assert.strictEqual(defKiller.pvp, 1, 'killing a flagged visitor inside active siege battlefield grants 1 PvP');
        assert.strictEqual(defKiller.pk, 0, 'killing a flagged visitor inside active siege battlefield grants 0 PK');
        assert.strictEqual(defKiller.karma, 0, 'killing a flagged visitor inside active siege battlefield grants 0 Karma');
        assert.strictEqual(flaggedVisitor.pvpFlag, 0, 'dead visitor PvP flag is cleared');

        // Two simultaneously active castles: combatants on different active battlefields (Gludio vs Dion) keep normal PK + Karma rules.
        const dion = CASTLES.find(castle => castle.name === 'Dion');
        const dionSiege = Siege.battlefield(dion.id);
        assert.ok(dionSiege, 'Dion siege runtime exists');
        dionSiege.state.endsAt = Date.now() + 3600000;
        dionSiege.state.battle = { startedAt: Date.now() - 1000, takeover: 0 };
        assert.equal(dionSiege.active(), true, 'Dion siege is active');
        assert.equal(contains(dion.defenderRestart, dion.battlefield), true, 'Dion test point lies inside Dion battlefield');
        const gludioKiller = makeChar(13, 0, fieldPt);
        const dionVictim = makeChar(14, 6000098, dion.defenderRestart);
        assert.strictEqual(Siege.inActiveBattlefield(gludioKiller, dionVictim), false, 'different active battlefields must not match');
        ReceivedHit(gludioKiller.session, dionVictim, 200, { source: gludioKiller });
        assert.strictEqual(gludioKiller.pk, 1, 'cross-castle active siege kill grants 1 PK');
        assert.ok(gludioKiller.karma > 0, 'cross-castle active siege kill grants positive karma');
        dionSiege.state.battle = null;

        // Inactive siege: both combatants inside battlefield coordinates when battle is null keep normal PK + Karma rules.
        siege.state.battle = null;
        assert.equal(siege.active(), false, 'Gludio siege is inactive');
        const peaceKiller = makeChar(11, 0, fieldPt);
        const peaceVictim = makeChar(12, 6000098, fieldPt);
        ReceivedHit(peaceKiller.session, peaceVictim, 200, { source: peaceKiller });
        assert.strictEqual(peaceKiller.pk, 1, 'kill on battlefield coordinates when siege is inactive grants 1 PK');
        assert.ok(peaceKiller.karma > 0, 'kill on battlefield coordinates when siege is inactive grants positive karma');
    } finally {
        Siege.stop();
        PvpJournal.hotKill = saved.hotKillJournal;
        BotPvpMemory.hotKill = saved.hotKillMemory;
        Database.updateCharacterPvpPkKarma = saved.updatePvpPk;
        Database.saveCharacter = saved.saveChar;
        World.isBotSession = saved.isBot;
        World.user = saved.users;
        ServerResponse.userInfo = saved.userInfo;
        ServerResponse.charInfo = saved.charInfo;
        ServerResponse.relationChanged = saved.relationChanged;
    }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
