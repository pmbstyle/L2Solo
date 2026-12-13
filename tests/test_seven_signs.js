'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
require('../src/Global');
const R = require('../src/GameServer/Events/SevenSigns/Rules');
const Event = require('../src/GameServer/Events/SevenSigns');
const C = require('../src/GameServer/Events/SevenSigns/Catalog');
const Festival = require('../src/GameServer/Events/SevenSigns/Festival');
const Dialog = require('../src/GameServer/Events/SevenSigns/Dialog');
const Mammon = require('../src/GameServer/Events/SevenSigns/Mammon');
const Database = invoke('Database');
const Data = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Actor = invoke('GameServer/Actor/Actor');
const talk = invoke('GameServer/World/Generics/NpcTalk');

function rules() {
    const cfg = R.settings({});
    const start = new Date(2026, 2, 2, 18).getTime();
    const state = R.initial(start, cfg);
    assert.equal(state.period, 0);
    R.advance(state, start + 15 * R.MIN, cfg);
    assert.equal(state.period, 1);
    assert.equal(state.next, +new Date(2026, 2, 9, 18), 'Monday local time survives DST');
    const join = (id, side, seal, extra) => R.join(state, cfg, id, side, seal, { rank: 2, ...extra });
    assert.throws(() => join(1, 2, 1, { rank: 0 }));
    assert.throws(() => join(1, 1, 1, { castle: true }));
    assert.deepEqual(join(1, 2, 1).take, [[57, 50000]]);
    assert.throws(() => join(1, 1, 1));
    assert.deepEqual(join(2, 2, 1, { certificate: true }).take, [[6388, 1]]);
    for (let id = 3; id <= 20; id++) join(id, 2, id <= 7 ? 1 : id <= 18 ? 2 : 3);
    join(21, 1, 2);
    assert.equal(R.accessible(state, 22, 1), false);
    assert.equal(R.accessible(state, 21, 2), true);
    state.owners = [0, 0, 1, 2];
    R.exchange(state, cfg, 1, 2, 'contribute', 6362, 7);
    R.exchange(state, cfg, 21, 1, 'contribute', 6360, 10);
    assert.throws(() => R.exchange(state, cfg, 1, 2, 'contribute', 6361, 200000));
    assert.throws(() => R.exchange(state, cfg, 1, 2, 'contribute', 6361, -1));
    assert.equal(R.standings(state).teams[2].stones, 350);
    state.runs['2-4'] = { side: 2, index: 4, score: 3, members: [1], names: ['Test'], end: state.next };
    state.pots[4] = 18000;
    Festival.finish(state, state.next);
    assert.equal(R.standings(state).teams[2].total, 500);
    R.advance(state, state.next, cfg);
    assert.equal(state.period, 2);
    assert.deepEqual(state.owners, [0, 2, 2, 2]);
    R.advance(state, state.next, cfg);
    assert.equal(state.period, 3);
    assert.equal(R.accessible(state, 21, 1), false);
    assert.equal(R.accessible(state, 1, 1), true);
    assert.deepEqual(R.exchange(state, cfg, 1, 2, 'claim').give, [[5575, 18070]]);
    assert.throws(() => R.exchange(state, cfg, 1, 2, 'claim'));
    assert.throws(() => R.exchange(state, cfg, 21, 1, 'claim'));
    R.advance(state, state.next + 15 * R.MIN, cfg);
    assert.equal(state.cycle, 2);
    assert.equal(state.players[21].credit, 30);
    assert.equal(state.players[21].side, undefined);
    join(21, 1, 3);
    R.advance(state, state.next + 15 * R.MIN, cfg);
    assert.equal(state.winner, 0);
    assert(R.accessible(state, 21, 1));
    R.advance(state, +new Date(2026, 5, 8, 19), cfg);
    assert.equal(state.period, R.COMPETE);
    assert.equal(state.cycle, 8);

    // Positive control: previous owner (Dawn) winning again with >= 10% Strife votes retains Strife.
    const winRetainState = R.initial(start, cfg);
    winRetainState.period = R.COMPETE;
    winRetainState.owners = [0, 0, 0, R.DAWN];
    for (let id = 1; id <= 10; id++) {
        R.join(winRetainState, cfg, id, R.DAWN, id === 1 ? R.STRIFE : R.AVARICE, { rank: 1 });
    }
    R.exchange(winRetainState, cfg, 1, R.DAWN, 'contribute', 6362, 10);
    const retainResult = R.standings(winRetainState);
    assert.equal(retainResult.winner, R.DAWN, 'winning Dawn stays overall winner');
    assert.equal(retainResult.owners[R.STRIFE], R.DAWN, 'winning Dawn retains Strife at 10%');

    // Losing cabal must not retain ownership of a seal even with >= 10% votes.
    const duskWinState = R.initial(start, cfg);
    duskWinState.period = R.COMPETE;
    duskWinState.owners = [0, 0, 0, R.DAWN];
    R.join(duskWinState, cfg, 1, R.DUSK, R.AVARICE, { rank: 1 });
    R.exchange(duskWinState, cfg, 1, R.DUSK, 'contribute', 6362, 100);
    R.join(duskWinState, cfg, 2, R.DAWN, R.STRIFE, { rank: 1 });
    const duskWin = R.standings(duskWinState);
    assert.equal(duskWin.winner, R.DUSK);
    assert.equal(duskWin.owners[R.STRIFE], R.NONE, 'losing Dawn must not retain Seal of Strife during Dusk victory');

    // Draw (winner === NONE) must not retain any previously owned seal.
    const drawState = R.initial(start, cfg);
    drawState.period = R.COMPETE;
    drawState.owners = [0, 0, 0, R.DAWN];
    R.join(drawState, cfg, 1, R.DAWN, R.STRIFE, { rank: 1 });
    R.join(drawState, cfg, 2, R.DUSK, R.AVARICE, { rank: 1 });
    const drawResult = R.standings(drawState);
    assert.equal(drawResult.winner, R.NONE);
    assert.equal(drawResult.owners[R.STRIFE], R.NONE, 'draw must not retain previous Seal of Strife owner');

    // Status Page 4 seal acquisition/retention/loss messages across COMPETE, RESULTS, and VALIDATE.
    const Status = require('../src/GameServer/Events/SevenSigns/Status');
    const page4Msgs = buf => [buf.readUInt16LE(7), buf.readUInt16LE(13), buf.readUInt16LE(19)];

    const acqState = R.initial(start, cfg);
    R.advance(acqState, start + 15 * R.MIN, cfg);
    R.join(acqState, cfg, 1, R.DAWN, R.AVARICE, { rank: 1 });
    R.exchange(acqState, cfg, 1, R.DAWN, 'contribute', 6362, 100);
    // Positive control: during COMPETE, newly projected Avarice emits 1290 (acquired) and unacquired seals emit 1292.
    assert.deepEqual(page4Msgs(Status(acqState, 1, 4)), [1290, 1292, 1292], 'COMPETE newly acquired seal emits 1290');
    R.advance(acqState, acqState.next, cfg);
    assert.equal(acqState.period, R.RESULTS);
    assert.deepEqual(page4Msgs(Status(acqState, 1, 4)), [1290, 1292, 1292], 'RESULTS newly acquired seal still emits 1290');
    R.advance(acqState, acqState.next, cfg);
    assert.equal(acqState.period, R.VALIDATE);
    assert.deepEqual(page4Msgs(Status(acqState, 1, 4)), [1290, 1292, 1292], 'VALIDATE newly acquired seal still emits 1290');

    // Cycle 2: Dawn entered owning Avarice & Gnosis; retains Avarice (10% -> 1289), loses Gnosis (0% -> 1291), acquires Strife (90% -> 1290).
    const mixedState = R.initial(start, cfg);
    R.advance(mixedState, start + 15 * R.MIN, cfg);
    mixedState.owners = [0, R.DAWN, R.DAWN, R.NONE];
    for (let id = 1; id <= 10; id++) {
        R.join(mixedState, cfg, id, R.DAWN, id === 1 ? R.AVARICE : R.STRIFE, { rank: 1 });
    }
    R.exchange(mixedState, cfg, 1, R.DAWN, 'contribute', 6362, 100);
    assert.deepEqual(page4Msgs(Status(mixedState, 1, 4)), [1289, 1291, 1290], 'COMPETE mixed retain/lose/acquire messages');
    R.advance(mixedState, mixedState.next, cfg);
    assert.deepEqual(page4Msgs(Status(mixedState, 1, 4)), [1289, 1291, 1290], 'RESULTS mixed retain/lose/acquire messages');
    R.advance(mixedState, mixedState.next, cfg);
    assert.deepEqual(page4Msgs(Status(mixedState, 1, 4)), [1289, 1291, 1290], 'VALIDATE mixed retain/lose/acquire messages');
}

function giranSpawns() {
    const spawn = invoke('GameServer/World/Generics/SpawnNpcs');
    const all = Data.npcSpawns;
    const settings = options.default.SevenSigns;
    try {
        Data.npcSpawns = all.filter(group => ['giran_mammon', 'giran_crystallization_station'].includes(group.selfId))
            .concat(all.map(group => ({ ...group, spawns: group.spawns.filter(n => n.selfId === 8092) })).filter(g => g.spawns.length));
        for (const enabled of [false, true]) {
            options.default.SevenSigns = { enabled, freeMammon: true };
            const world = { npc: { spawns: [], nextId: 1 } };
            spawn.call(world);
            assert.equal(world.npc.definitions.length, 3, 'preserve catalogue indices');
            assert.equal(world.npc.spawns.some(npc => npc.fetchSelfId() === 8092), !enabled);
            assert.equal(world.npc.spawns.some(npc => npc.fetchSelfId() === 8126), !enabled);
            assert.deepEqual(Mammon.snapshot(world).npcs.map(n => n.place), enabled ? [] : ['Giran']);
            assert(world.npc.spawns.some(npc => npc.fetchSelfId() === 90001));
        }
    } finally {
        Data.npcSpawns = all;
        options.default.SevenSigns = settings;
    }
}

function mammonRotationClamp() {
    const SSWorld = require('../src/GameServer/Events/SevenSigns/World');
    const now = 1_700_000_000_000;
    const cfg = R.settings({ enabled: true, phaseMinutes: 10, mammonMinutes: 30 });
    const makeRun = startAt => ({
        world: {
            npc: { spawns: [], grid: {}, nextId: 1000000, raidBossRespawnTimers: new Map() },
            user: { sessions: [] },
            addNpcToGrid: () => {},
            removeNpcFromGrid: () => {}
        },
        cfg,
        objects: new Map(),
        waves: new Map(),
        state: {
            cycle: 1,
            period: R.VALIDATE,
            start: startAt,
            next: startAt + cfg.accelerated,
            winner: R.DAWN,
            owners: [0, R.DAWN, R.DAWN, 0],
            players: {},
            records: {},
            pots: {},
            certificates: {},
            runs: {}
        }
    });

    // Positive control: when now >= state.start, World.sync spawns Merchant (8113) & Blacksmith (8126) cleanly.
    const okRun = makeRun(now);
    SSWorld.sync(okRun, now + 1000);
    assert.equal(okRun.world.npc.spawns.some(n => n.fetchSelfId() === 8113), true, 'Merchant of Mammon spawns when now >= state.start');
    assert.equal(okRun.world.npc.spawns.some(n => n.fetchSelfId() === 8126), true, 'Blacksmith of Mammon spawns when now >= state.start');

    // When state.start is slightly ahead of now (e.g. schedule switch or clock skew), rotation must clamp to 0 instead of indexing locations[-1].
    const skewedRun = makeRun(now + 5);
    assert.doesNotThrow(
        () => SSWorld.sync(skewedRun, now),
        'World.sync must clamp negative rotation index when now < state.start'
    );
    const merchant = skewedRun.world.npc.spawns.find(n => n.fetchSelfId() === 8113);
    const smith = skewedRun.world.npc.spawns.find(n => n.fetchSelfId() === 8126);
    assert(merchant, 'Merchant of Mammon spawns at index 0 under clock skew');
    assert(smith, 'Blacksmith of Mammon spawns at index 0 under clock skew');
    assert.equal(Event.distance(merchant, C.locations[8113][0]), 0);
    assert.equal(Event.distance(smith, C.locations[8126][0]), 0);

    // Missing/corrupted state.start must also default to rotation index 0 instead of NaN.
    const missingStartRun = makeRun(undefined);
    assert.doesNotThrow(() => SSWorld.sync(missingStartRun, now), 'World.sync must guard NaN rotation when state.start is missing');
    assert.equal(Event.distance(missingStartRun.world.npc.spawns.find(n => n.fetchSelfId() === 8113), C.locations[8113][0]), 0);
}

function catalogData() {
    // Priest hunting teleport routes use C4 nearest-town Ancient Adena prices (not flat 10,000 AA).
    const expectedTravel = [
        ["Patriot's Necropolis", 740],
        ['Necropolis of Sacrifice', 1100],
        ["Pilgrim's Necropolis", 520],
        ["Worshipper's Necropolis", 740],
        ['Ascetics Necropolis', 970],
        ["Martyr's Necropolis", 570],
        ["Saint's Necropolis", 550],
        ['Disciples Necropolis', 800],
        ['Heretics Catacomb', 340],
        ['Catacomb of the Branded', 590],
        ['Catacomb of the Apostate', 400],
        ['Catacomb of the Witch', 330],
        ['Catacomb of Dark Omens', 1700],
        ['Catacomb of the Forbidden Path', 160]
    ];
    assert.equal(C.travel.length, expectedTravel.length, 'all 14 Seven Signs hunting teleport destinations present');
    expectedTravel.forEach(([place, price], i) => {
        const [label, x, y, z, aaPrice] = C.travel[i];
        assert.equal(aaPrice, price, `${place} Priest teleport price matches C4 (${price} AA)`);
        assert.equal(label, `${place} - ${price} Ancient Adena`, `${place} menu label matches numeric AA price`);
        assert.notEqual(aaPrice, 10000, `${place} must not use legacy flat 10000 AA placeholder`);
        assert.ok(Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z), `${place} has finite coordinates`);
    });

    // Festival monster names contain clean apostrophes with zero literal backslash escapes.
    const monsterEntries = Object.entries(C.monsters);
    assert.ok(monsterEntries.length >= 60, 'positive control: Festival monster catalog loaded');
    for (const [id, row] of monsterEntries) {
        assert.equal(row[0].includes('\\'), false, `Festival monster ${id} (${row[0]}) must not contain escaped backslash`);
    }
    assert.equal(C.template(12632).template.name, "Apostate's Offering Elder");
    assert.equal(C.template(12641).template.name, "Apostate's Offering Saint");
    assert.equal(C.template(12642).template.name, "Witch's Offering Elder");
    assert.equal(C.template(12651).template.name, "Witch's Offering Saint");
}

async function integration() {
    const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-signs-'));
    const dbPath = path.join(directory, 'test.sqlite');
    options.default.Database.path = dbPath;
    options.default.SevenSigns = { enabled: true, festivalMinPlayers: 1 };
    Data.init({ validate: false });
    giranSpawns();
    mammonRotationClamp();
    const seed = new DatabaseSync(dbPath);
    seed.exec(fs.readFileSync(path.resolve(__dirname, '../database/sql/sqlite.sql'), 'utf8'));
    const [x, y, z] = C.locations[8078][0];
    seed.exec(`INSERT INTO accounts(username, password) VALUES ('signs', 'test');
        INSERT INTO characters(id, username, name, classId, race, level, maxHp, maxMp, sex, face, hair, hairColor, locX, locY, locZ)
        VALUES (1, 'signs', 'SignsTest', 2, 0, 40, 100, 100, 0, 0, 0, 0, ${x}, ${y}, ${z});`);
    seed.close();
    Database.init();
    const session = { accountId: 'signs', packets: [], knownNpcIds: new Set(), dataSendToOthers() {},
        dataSendToMe(packet) { this.packets.push(packet); }, dataSendToMeAndOthers(packet) { this.dataSendToMe(packet); } };
    const [character] = await Database.fetchCharacters(session.accountId);
    const template = Data.classTemplates.find(row => row.classId === character.classId);
    const actor = session.actor = new Actor(session, { ...utils.crushOb(template), ...character,
        hp: 100, mp: 100, maxLoad: 50000, isOnline: true, items: [], paperdoll: {} });
    const add = async (selfId, amount) => {
        const t = Event.item(selfId);
        const row = await Database.setItem(1, { selfId, amount, name: t.template.name, slot: t.etc.slot ?? 0, equipped: false });
        actor.backpack.insertItem(Number(row.insertId), selfId, { amount, equipped: false });
    };
    const count = async id => (await Database.fetchItems(1)).find(i => i.selfId === id)?.amount || 0;
    const reset = async () => {
        World.npc = { spawns: [], grid: {}, nextId: 1000000, raidBossRespawnTimers: new Map() };
        World.user = { sessions: [] };
        await Event.start(World);
        clearInterval(Event.current().timer);
        World.user.sessions.push(session);
    };
    const find = id => World.npc.spawns.find(npc => npc.fetchSelfId() === id);
    const move = point => actor.setLocXYZ(C.coords(point));
    const dialog = npc => {
        assert(npc);
        move(Event.position(npc));
        session.packets.length = 0;
        talk(session, npc);
        assert.equal(session.packets[0]?.[0], 0x0f, 'missing HTML for ' + npc.fetchSelfId());
        assert.equal(session.packets.at(-1)[0], 0x25);
        return session.packets[0].toString('utf16le', 9);
    };
    const click = (html, command) => {
        assert(html.includes('action="bypass -h ' + command + '"'), command);
        invoke('GameServer/World/Generics/NpcTalkResponse')(session, { link: command });
    };
    try {
        await reset();
        const run = Event.current();
        await Event.transact(run, state => { state.period = 1; state.next = Date.now() + 86400000; });
        await Event.tick(run);
        assert(!find(8092));
        assert.throws(() => Dialog.action(session, { fetchSelfId: () => 8092 }, ['cash', '1'], run.state, run.cfg));
        await Event.transact(run, state => { state.start = Date.now() - 16 * R.MIN; });
        const ids = Object.keys(C.locations).map(Number);
        for (const id of ids) {
            if (C.priest(id)) {
                const html = dialog(find(id));
                for (const seal of [1, 2, 3]) assert(html.includes('seven-signs join ' + seal));
                assert.match(html, /seven-signs record/);
            } else if (C.guide(id)) {
                const html = dialog(find(id));
                for (const stone of R.stones) assert(html.includes('seven-signs enter ' + stone));
                assert.match(html, /seven-signs return/);
            }
        }
        const priest = find(8078);
        move(Event.position(priest));
        assert(priest && find(8085) && find(8127) && !find(8113));
        talk(session, priest);
        assert.match(session.packets.at(-2).toString('utf16le', 9), /Join Dawn/);
        const perform = (...parts) => Event.interact(session, priest, (...args) => Dialog.action(session, priest, parts, ...args));
        await assert.rejects(perform('join', '1'), /required items/);
        assert(!run.state.players[1]);
        await add(57, 50500);
        await add(6361, 10);
        await Dialog.bypass(session, ['seven-signs', 'join', '1']);
        assert.equal(run.state.players[1]?.side, 2);
        assert.equal(await count(57), 500);
        await perform('record');
        assert.equal(await count(5707), 1);
        await assert.rejects(perform('contribute', '6361', '11'), /required items/);
        assert.equal(run.state.players[1].contribution, 0);
        await perform('contribute', '6361', '10');
        assert.equal(await count(6361), 0);
        assert.equal(run.state.players[1].credit, 50);
        for (let page = 1; page <= 4; page++) {
            const packet = Event.status(actor, page);
            assert.deepEqual([...packet.subarray(0, 3)], [245, page, 1]);
            const request = invoke('GameServer/Network/Request/RequestSSQStatus');
            request(session, Buffer.from([0xc7, page]));
            assert.deepEqual(session.packets.at(-1), packet);
            request(session, Buffer.from([0xc7]));
        }
        const runtime = require('../src/GameServer/Siege/Runtime');
        const clans = invoke('GameServer/Clan/ClanService');
        const chamberlain = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(World,
            C.template(12252), C.coords([-18184, 108816, -2480]), { siegeType: 'service', siegeKey: 'chamberlain', siegeCastleId: 1 });
        const siege = { definition: { id: 1 }, objects: new Set([chamberlain]), state: { owner: 42 },
            active: () => false, clock: Date.now };
        const { battlefield } = runtime, { findById } = clans, { fetchClanId } = actor;
        try {
            runtime.battlefield = id => id === 1 ? siege : battlefield(id);
            clans.findById = id => id === 42 ? { leaderId: 1 } : findById(id);
            assert.doesNotMatch(dialog(chamberlain), /seven-signs certificates/);
            actor.fetchClanId = () => 42;
            assert.match(dialog(chamberlain), /seven-signs certificates/);
            await add(57, 10000);
            await Dialog.bypass(session, ['seven-signs', 'certificates']);
            assert.equal(await count(6388), 10);
            assert.equal(await count(57), 0);
            assert.equal(run.state.certificates[1], 10);
            siege.active = () => true;
            siege.admitsCharacter = () => true;
            assert.doesNotMatch(dialog(chamberlain), /seven-signs certificates/);
        } finally {
            runtime.battlefield = battlefield;
            clans.findById = findById;
            actor.fetchClanId = fetchClanId;
        }
        const guide = find(8128);
        move(C.locations[8128][0]);
        talk(session, guide);
        await add(6362, 450);
        await Event.transact(run, state => { state.start = Date.now() - 16 * R.MIN; });
        await Event.interact(session, guide, (...args) => Dialog.action(session, guide, ['enter', '6362'], ...args));
        assert.equal(await count(6362), 0);
        assert.equal(run.state.pots[1], 4500);
        await Event.transact(run, state => {
            const now = Date.now();
            Object.assign(state.runs['2-1'], { start: now - 3 * R.MIN, end: now + 15 * R.MIN });
        });
        const pending = structuredClone(run.state);
        const booking = pending.runs['2-1'];
        booking.members.push(2, 3, 4, 5);
        booking.names.push('Absent', 'Offline', 'Away', 'Left');
        const tooFew = structuredClone(pending);
        Festival.admit(tooFew, { minimum: 5 }, Date.now(), World);
        assert(!tooFew.runs['2-1'], 'a leader alone cannot start a five-person round');
        Festival.admit(pending, run.cfg, Date.now(), World);
        assert.deepEqual(booking.members, [1]);
        assert.equal(booking.names.length, 1);
        await Event.tick(run);
        assert(run.state.runs['2-1'].admitted);
        assert(Event.distance(actor, Festival.room(2, 1)) < 5);
        const target = World.npc.spawns.find(n => n.festivalRun);
        assert(target && target.fetchLevel() > 0 && target.fetchMaxHp() > 0);
        const rewards = invoke('GameServer/World/Generics/NpcRewards');
        await rewards(session, target);
        await rewards(session, target);
        await Event.transact(run);
        assert.equal(run.state.runs['2-1'].score, 1);
        const start = run.state.runs['2-1'].start;
        Festival.sync(run, start + 15 * R.MIN);
        const archers = World.npc.spawns.filter(n => n.festivalRun?.offerings === 2);
        const chests = World.npc.spawns.filter(n => n.festivalRun?.offerings === 5);
        assert(archers.length && chests.length);
        await rewards(session, archers[0]);
        await rewards(session, chests[0]);
        move(C.locations[8078][0]);
        await Event.transact(run, state => { state.runs['2-1'].end = Date.now() - 1; });
        await Event.tick(run);
        assert.equal(run.state.records[1].score, 8);
        assert(!World.npc.spawns.some(n => n.festivalRun));
        await Event.transact(run, state => {
            state.next = Date.now() - 1000;
        });
        await Event.tick(run);
        assert.equal(run.state.period, R.RESULTS);
        assert(find(8092), 'marketeers are available during results');
        await Event.transact(run, state => { state.next = Date.now() - 1000; });
        await Event.tick(run);
        assert.equal(run.state.period, 3);
        assert(find(8113) && find(10283) && !find(10286));
        assert.deepEqual(Mammon.snapshot(World).npcs.map(n => n.id), [8113]);
        assert(!Event.mayEnter(actor, 2));
        assert(Event.mayEnter(actor, 1));
        const waveMob = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(
            World, C.template(8092), C.coords(Festival.room(2, 1)), { festivalRun: { key: '2-1', start: Date.now() } }
        );
        run.waves.set('2-1', { start: Date.now(), entered: new Set(), monsters: new Map([['Primary0', waveMob]]) });
        assert(World.npc.spawns.filter(n => n.sevenSigns).length > 0, 'Seven Signs NPCs spawned before stop');
        assert.equal(World.npc.spawns.filter(n => n.festivalRun).length, 1, 'festival wave monster spawned before stop');
        Event.stop(World);
        assert.equal(World.npc.spawns.filter(n => n.sevenSigns).length, 0, 'Event.stop despawns all Seven Signs NPCs');
        assert.equal(World.npc.spawns.filter(n => n.festivalRun).length, 0, 'Event.stop despawns all festival wave monsters');
        await Event.start(World);
        clearInterval(Event.current().timer);
        assert.equal(World.npc.spawns.filter(n => n.fetchSelfId() === 8113).length, 1, 'restarting on the same World does not duplicate Mammon');
        Event.stop(World);
        assert.equal(World.npc.spawns.filter(n => n.sevenSigns).length, 0, 'second Event.stop leaves no Seven Signs NPCs');
        await Database.close();
        Database.init();
        await reset();
        const reopened = Event.current();
        assert.equal(reopened.state.players[1].credit, 50);
        assert.equal(Event.status(actor).readInt32LE(21), 4550, 'status includes the festival payout');
        const zones = require('../src/GameServer/Events/SevenSigns/World');
        assert(!zones.blockedDungeon(actor, C.coords(C.locations[8112][0])));
        talk(session, find(8078));
        await Dialog.bypass(session, ['seven-signs', 'claim']);
        await Dialog.bypass(session, ['seven-signs', 'claim']);
        assert.equal(await count(5575), 4550);
        const merchant = find(8113);
        move(Event.position(merchant));
        talk(session, merchant);
        const shop = invoke('GameServer/Items/LuxuryShopService');
        click(session.packets.at(-2).toString('utf16le', 9), 'exchange-shop npc');
        assert.equal(session.activeMultiSell.listId, 8113);
        const entry = C.merchant.findIndex(row => row.result.selfId === 2133);
        await assert.rejects(shop.exchange(session, 8113, (entry + 1) * 100000, 1), /missing_materials/);
        assert.equal(await count(5575), 4550);
        await add(5575, 30000);
        await shop.exchange(session, 8113, (entry + 1) * 100000, 1);
        assert.equal(await count(2133), 1);
        assert.equal(await count(5575), 4550);
        await Event.transact(reopened, state => {
            state.owners[2] = state.owners[3] = 2;
        });
        reopened.population = null;
        await Event.tick(reopened);
        const priestBeforeRotation = find(8078);
        const firstSmith = find(8126);
        const firstOrator = find(8094);
        const { sync } = require('../src/GameServer/Events/SevenSigns/World');
        const announcements = packets => packets.filter(p => p[0] === 0x4a && p.readInt32LE(5) === 10)
            .map(p => p.toString('utf16le', 9).split('\0')[1]);
        assert.deepEqual(announcements(session.packets), [], 'no move on initial population');
        const before = Mammon.snapshot(World);
        assert.deepEqual(before.npcs.map(n => n.id), [8113, 8126]);
        const bot = { ...session, botSession: true, packets: [] };
        World.user.sessions.push(bot);
        const nextRotation = Date.now() + reopened.cfg.rotation;
        sync(reopened, nextRotation);
        sync(reopened, nextRotation + 1);
        World.user.sessions.pop();
        const after = Mammon.snapshot(World);
        assert.notEqual(after.revision, before.revision);
        assert.deepEqual(announcements(bot.packets), []);
        assert.deepEqual(announcements(session.packets), after.npcs.map(n => n.name + ' has moved to ' + n.place + '.'));
        for (const marker of after.npcs) {
            assert.equal(marker.objectId, find(marker.id).fetchId());
            assert.match(marker.place, marker.id === 8113 ? /^Necropolis/ : /^Catacomb/);
            assert.equal(marker.loc.locZ, find(marker.id).fetchLocZ());
            const dungeon = invoke('GameServer/World/C4SevenSignsDungeonTeleports').DUNGEONS.find(d => d.name === marker.place);
            assert.deepEqual(Object.values(marker.anchor), dungeon.outside.spawn.slice(0, 3));
        }
        assert.equal(find(8078), priestBeforeRotation);
        assert.equal(find(8094), firstOrator);
        assert.notEqual(firstSmith, find(8126));
        const priestMenu = dialog(priestBeforeRotation);
        click(priestMenu, 'seven-signs shop');
        assert.match(session.packets.at(-2).toString('utf16le', 9), /seven-signs buy 0/);
        await Dialog.bypass(session, ['seven-signs', 'buy', '0', '1']);
        assert.equal(await count(1539), 1);
        assert.equal(await count(5575), 3470);
        click(priestMenu, 'seven-signs travel');
        const travelHtml = session.packets.at(-2).toString('utf16le', 9);
        assert.equal(travelHtml.match(/seven-signs port /g).length, C.travel.length);
        assert.ok(travelHtml.includes('Catacomb of the Forbidden Path - 160 Ancient Adena'), 'travel menu renders C4 AA price');
        assert.ok(!travelHtml.includes('10000 Ancient Adena'), 'travel menu does not render legacy 10000 AA price');
        const portOrder = Dialog.action(session, priestBeforeRotation, ['port', '13'], reopened.state, reopened.cfg);
        assert.deepEqual(portOrder.take, [[5575, 160]], 'Priest port action charges C4 AA price for Forbidden Path');
        const actions = {
            8092: 'seven-signs cash $n', 8093: 'seven-signs home', 8094: 'seven-signs home',
            8111: 'seven-signs spirit', 8112: 'seven-signs spirit',
            8113: 'exchange-shop npc', 8126: 'weapon-sa menu install'
        };
        for (const id of ids.filter(id => !C.priest(id) && !C.guide(id))) {
            const html = dialog(find(id));
            assert(html.includes('bypass -h ' + actions[id] + '"'), 'missing action for ' + id);
            if (id === 8093 || id === 8094) {
                click(html, actions[id]);
                assert.match(session.packets.at(-2).toString('utf16le', 9), /20 minutes/);
            }
            if (id === 8126 || id === 8092) {
                click(html, 'weapon-sa menu remove');
                assert.match(session.packets.at(-2).toString('utf16le', 9), /Remove a special ability/);
            }
        }
        for (const [id, destination] of [[8111, 8112], [8112, 8111]]) {
            const spirit = find(id);
            dialog(spirit);
            const original = Event.teleport;
            let arrival;
            try {
                Event.teleport = (s, point) => { assert.equal(s, session); arrival = point; };
                await Dialog.bypass(session, ['seven-signs', 'spirit']);
                assert.deepEqual(arrival, C.locations[destination][0]);
            } finally {
                Event.teleport = original;
            }
        }
        dialog(find(8092));
        await Dialog.bypass(session, ['seven-signs', 'cash', '10']);
        assert.equal(await count(5575), 3460);
        assert.equal(await count(57), 10);
        const smith = find(8126);
        assert(smith);
        move(Event.position(smith));
        const [product, source, , , price] = C.unseal[0];
        await add(source, 1);
        const equipment = actor.backpack.fetchItems().find(i => i.fetchSelfId() === source);
        talk(session, smith);
        assert.match(session.packets.at(-2).toString('utf16le', 9), /seven-signs smith/);
        await assert.rejects(Event.interact(session, smith, (...args) =>
            Dialog.action(session, smith, ['smith', '0', String(equipment.fetchId())], ...args)), /required items/);
        assert.equal(await count(source), 1);
        await add(5575, price);
        await Dialog.bypass(session, ['seven-signs', 'smith', '0', String(equipment.fetchId())]);
        assert.equal(await count(product), 1);
        assert.equal(equipment.fetchSelfId(), product);

        // Exchanging Knuckle Duster (4233, explicit attackRange: 40) to Bow (282) or Polearm (94) must not retain stale attackRange: 40.
        const AttackRange = invoke('GameServer/Actor/AttackRange');
        const weaponRange = item => AttackRange.fetchNormalAttackRange({
            effects: {},
            backpack: {
                fetchEquippedWeapon: () => item,
                fetchTotalWeaponKind: () => item.fetchKind?.() || item.model?.kind || ''
            }
        });
        await add(282, 1);
        const freshBow = actor.backpack.fetchItems().find(i => i.fetchSelfId() === 282);
        assert.ok(weaponRange(freshBow) >= 500, 'positive control: fresh Elemental Bow has bow range >= 500');
        const smithRows = [...C.unseal, ...C.upgrade];
        for (const [targetId, minRange, label] of [[282, 500, 'Elemental Bow'], [94, 66, 'Bec de Corbin']]) {
            const rowIdx = smithRows.findIndex(([to, from]) => from === 4233 && to === targetId);
            assert.ok(rowIdx >= C.unseal.length, `found 4233 -> ${targetId} Mammon upgrade row`);
            const exchangePrice = smithRows[rowIdx][4] || 0;
            if (exchangePrice > 0) await add(5575, exchangePrice);
            await add(4233, 1);
            const kd = actor.backpack.fetchItems().findLast(i => i.fetchSelfId() === 4233);
            talk(session, smith);
            await Dialog.bypass(session, ['seven-signs', 'smith', String(rowIdx), String(kd.fetchId())]);
            assert.equal(kd.fetchSelfId(), targetId, `Knuckle Duster transformed into ${label}`);
            assert.ok(
                weaponRange(kd) >= minRange,
                `exchanged ${label} (${targetId}) must have attack range >= ${minRange} (got ${weaponRange(kd)})`
            );
        }
        assert.equal(Event.taxLimit(), 25);

        // All twelve C4 trainers offer B-grade conversion without exposing Mammon recipes.
        const unseal = invoke('GameServer/Items/C4Unseal');
        const service = invoke('GameServer/Items/MammonUnsealService');
        assert.equal(unseal.recipes.filter(r => unseal.townSource(r.sourceId)).length, 24);
        await add(612, 1);
        await add(source, 1);
        const glove = actor.backpack.fetchItemFromSelfId(612);
        const armor = actor.backpack.fetchItemFromSelfId(source);
        const trainers = Data.npcSpawns.flatMap(g => g.spawns).filter(s => unseal.townSmith(s.selfId));
        assert.equal(trainers.length, 12);
        for (const trainer of trainers) {
            const npc = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(World,
                Data.npcRow(trainer.selfId), trainer.coords[0]);
            click(dialog(npc), 'mammon-unseal');
            const menu = session.packets.at(-2).toString('utf16le', 9);
            assert(menu.includes('mammon-unseal exchange ' + glove.fetchId() + ' 5710'));
            assert(!menu.includes('mammon-unseal exchange ' + armor.fetchId() + ' '));
        }
        await assert.rejects(service.exchange(session, armor.fetchId(), product), /invalid_unseal_item/);
        await service.exchange(session, glove.fetchId(), 5710);
        assert.equal(await count(5710), 1);
        assert.equal(await count(source), 1);
        dialog(smith);
        await assert.rejects(service.exchange(session, armor.fetchId(), product), /Seal access denied/);
        await Event.transact(reopened, state => {
            state.winner = 1;
            state.owners = [0, 1, 1, 1];
        });
        reopened.population = null;
        await Event.tick(reopened);
        assert(!find(10283) && find(10286));
        for (const id of [8111, 8113, 8126]) assert.match(dialog(find(id)), /does not control/);
        assert.match(dialog(find(8112)), /Leave the chamber/);
        dialog(find(8113));
        assert.throws(() => shop.open(session), /Seal access denied/);
        assert(!session.activeMultiSell);
        assert(!Event.mayEnter(actor, 1));
        for (const point of [C.locations[8112][0], [184410, -10111, -5488], [185000, -13000, -5488]]) {
            assert.equal(zones.blockedDungeon(actor, C.coords(point))?.name, 'Necropolis of the Disciples');
        }
        assert.equal(Event.taxLimit(), 5);
        const template = { selfId: 12301, template: {}, stats: {}, vitals: {} };
        Event.mercenary(template);
        assert.equal(template.template.name, 'Recruit');
        assert.equal(template.selfId, 12752);

        // Persisted losing/draw Seal of Strife owner must not activate strife() or alter taxLimit() / mercenaries.
        await Event.transact(reopened, state => {
            state.winner = R.DUSK;
            state.owners = [0, R.DUSK, 0, R.DAWN];
        });
        assert.equal(Event.strife(), R.NONE, 'strife() ignores losing Seal of Strife owner');
        assert.equal(Event.taxLimit(), 15, 'taxLimit() stays neutral when losing cabal is listed on Strife');
        const neutralTemplate = { selfId: 12301, template: {}, stats: {}, vitals: {} };
        Event.mercenary(neutralTemplate);
        assert.equal(neutralTemplate.selfId, 12301, 'mercenary() does not swap when Strife is not controlled by winner');
        await Event.transact(reopened, state => {
            state.winner = R.NONE;
            state.owners = [0, 0, 0, R.DAWN];
        });
        assert.equal(Event.strife(), R.NONE, 'strife() returns NONE on draw even if Strife owner is set');
        assert.equal(Event.taxLimit(), 15, 'taxLimit() stays neutral on draw');
        await Event.transact(reopened, state => {
            state.winner = R.DUSK;
            state.owners = [0, 1, 1, 1];
        });
        move(C.locations[8112][0]);
        reopened.scanAt = 0;
        await Event.transact(reopened, state => { state.next = Date.now() - 1000; });
        await Event.tick(reopened);
        assert(!find(8092) && !find(8112));
        assert(Event.distance(actor, C.locations[8112][0]) > 2000);
        assert(!find(8113) && !find(10283));
        assert.deepEqual(Mammon.snapshot(World).npcs, []);
    } finally {
        Event.stop(World);
        await Database.close();
        for (const file of fs.readdirSync(directory)) fs.unlinkSync(path.join(directory, file));
        fs.rmdirSync(directory);
    }
}

rules();
catalogData();
integration().then(() => console.log('PASS Seven Signs cycle, voting, festival, SQLite rollback and restart, packets and faction NPCs'))
    .catch(err => { console.error(err); process.exitCode = 1; });
