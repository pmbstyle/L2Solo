'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
require('../src/Global');
const R = require('../src/GameServer/Events/SevenSigns/Rules');
const Event = require('../src/GameServer/Events/SevenSigns');
const Policy = require('../src/GameServer/Events/SevenSigns/BotPolicy');
const Visit = require('../src/GameServer/Events/SevenSigns/BotVisit');
const Bots = require('../src/GameServer/Events/SevenSigns/Bots');
const Ground = require('../src/GameServer/Events/SevenSigns/Ground');
const Data = invoke('GameServer/DataCache');
const Database = invoke('Database');
const World = invoke('GameServer/World/World');
const Life = invoke('GameServer/Bot/Population/BotLifeState');
const worker = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const Routes = invoke('GameServer/Bot/AI/LevelingRoutes');
const Actor = invoke('GameServer/Actor/Actor');

function policy() {
    const cfg = R.settings({});
    assert(cfg.enabled && cfg.botParticipation);
    assert(!R.settings({ enabled: 'false' }).enabled);
    const now = Date.now();
    const state = { ...R.initial(now, cfg), period: R.COMPETE, next: now + 5000000 };
    const bot = { id: 42, account: 'bot_test', classId: 2, count: i => i === 6362 ? 1000000 : 0 };
    const drops = invoke('GameServer/Bot/Population/BackgroundDropResolver').rollRewardsForFight({
        spot: { npcSelfIds: [1173] }, npcSelfId: 1173, killerLevel: 40, rng: () => 0.01
    });
    const green = drops.items.find(item => item.selfId === 6361);
    assert(green?.amount > 0);
    assert.equal(invoke('GameServer/Bot/Economy/ItemDisposition').saleFreeAmount({ accountName: bot.account }, green), 0);
    const order = Policy.order(state, cfg, bot, now);
    assert.equal(order.side, R.DUSK);
    assert.deepEqual(order.take, [[6362, 100000]]);
    assert.equal(order.participant.credit, cfg.limit);
    assert(!state.players[42]);
    assert(!Policy.order(state, cfg, { ...bot, account: 'human' }, now));
    assert(!Policy.order(state, cfg, { ...bot, classId: 0 }, now));
    assert(!Policy.order(state, { ...cfg, botParticipation: false }, bot, now));
    assert.deepEqual(Policy.order(state, cfg, { ...bot, count: id => Number(id === 6388) }, now).take, [[6388, 1]]);
    state.players[1] = { side: 2 };
    const paid = Policy.order(state, cfg, { ...bot, leader: 1, count: id => id === 57 ? 200000 : 0 }, now);
    assert.equal(paid.side, R.DAWN);
    assert.deepEqual(paid.take, [[57, cfg.fee]]);
    state.players[42] = order.participant;
    assert(!Policy.order(state, cfg, bot, now));
    state.period = R.VALIDATE;
    state.winner = R.DAWN;
    assert(!Policy.order(state, cfg, bot, now));
    state.owners[R.GNOSIS] = R.DAWN;
    const run = { state, cfg };
    Ground.set(run);
    const allowed = (name, id, members) => Routes.groundVerdict({ name },
        { characterId: id }, { mode: 'party', capacityStates: members }).allowed;
    assert(allowed('Catacomb of the Witch', 1));
    assert(!allowed('Catacomb of the Witch', 1, [{ characterId: 42 }]));
    assert(!allowed('Necropolis of Saints', 1));
    assert(!allowed('Catacomb of the Witch', 42));
    assert(allowed('Other valley', 42));
    const denied = invoke('GameServer/Bot/Population/BackgroundPartyResolver').resolve({
        party: { partyId: 'signs-test', stats: {} },
        members: [1, 42].map(characterId => ({ characterId, stats: {}, level: 40 })),
        spot: { id: 'catacomb_of_the_witch' }
    });
    assert.equal(denied.debug.reason, 'seven_signs_access');
    assert.equal(denied.debug.fights, 0);
    const messages = [];
    const sink = { ready: true, workerEpoch: 1, post: (type, payload) => messages.push({ type, payload }) };
    run.phase = '1/3';
    Ground.publish(run, sink);
    assert.equal(messages[0].type, 'seven_signs');
    assert.deepEqual(messages[0].payload.entries, [[1, 6], [42, 0]]);
    Ground.publish(run, sink);
    assert.equal(messages.length, 1);
    Ground.set(null);
}

async function main() {
    const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-signs-bots-'));
    options.default.Database.path = path.join(directory, 'world.sqlite');
    options.default.SevenSigns = {};
    Data.init({ validate: false });
    policy();
    World.user = { sessions: [] };
    World.npc = { spawns: [], grid: {}, nextId: 1000000, raidBossRespawnTimers: new Map() };
    Database.init();
    const find = id => World.npc.spawns.find(n => n.fetchSelfId() === id);
    const count = async (id, item) => (await Database.fetchItems(id)).find(i => i.selfId === item)?.amount || 0;
    try {
        await Event.start(World);
        const run = Event.current();
        clearInterval(run.timer);
        await Event.transact(run, state => {
            state.period = R.COMPETE;
            state.next = Date.now() + 86400000;
        });
        const priest = find(8085);
        const pos = { locX: priest.fetchLocX(), locY: priest.fetchLocY(), locZ: priest.fetchLocZ() };
        async function create(account, name) {
            await Database.createAccount(account, 'test');
            await Database.createCharacter(account, { name, race: 0, classId: 2, maxHp: 300, maxMp: 120,
                sex: 0, face: 0, hair: 0, hairColor: 0, ...pos });
            const [character] = await Database.fetchCharacters(account);
            await Database.updateCharacterExperience(character.id, 40, Number(Data.experience[39]), 100);
            await Database.setItem(character.id, { selfId: 6361, name: Event.item(6361).template.name, amount: 100 });
            return character;
        }
        const cold = await create('bot_signs_cold', 'SignsCold');
        const hot = await create('bot_signs_hot', 'SignsHot');
        const id = Number(cold.id);
        const inventory = Life.inventorySummaryFromItems(await Database.fetchItems(id));
        const now = Date.now();
        await Database.execute([`INSERT INTO bot_life_state (characterId, accountName, characterName, phase, activity, level, exp,
            activityStartedAt, nextResolveAt, lastResolvedAt, locX, locY, locZ, hp, maxHp, mp, maxMp,
            statsJson, inventorySummary, updatedAt) VALUES (?, ?, ?, 'cold', 'hunting', 40, ?, ?, ?, ?, ?, ?, ?,
            300, 300, 120, 120, ?, ?, ?)`, [id, 'bot_signs_cold', cold.name, Number(Data.experience[39]),
            now, now + 600000, now, pos.locX, pos.locY, pos.locZ, JSON.stringify({ classId: 2 }), JSON.stringify(inventory), now]]);
        assert(await Life.init());
        await worker.start({ executeWorkerLifecycleCommand() { return null; } });
        for (let i = 0; i < 300 && !worker.ready; i++) await new Promise(resolve => setTimeout(resolve, 50));
        assert(worker.ready);
        await Database.execute(['UPDATE bot_life_state SET simulationRevision=simulationRevision+1 WHERE characterId=?', [id]]);
        await Bots.settle(run, [id], worker);
        assert(!run.state.players[id], 'a stale worker snapshot cannot spend stones or cast a vote');
        assert.equal(await count(id, 6361), 100);
        await Life.reloadRow(id);
        await Event.tick(run);
        await run.pending;
        assert.equal(run.state.players[id]?.credit, 500);
        assert.equal(await count(id, 6361), 0);
        assert(!Life.cachedState(id).inventory[6361]);
        assert(!worker.isFenced(id));
        const session = { accountId: 'bot_signs_hot', plan: 'shopping', dataSendToMe() {}, dataSendToOthers() {} };
        const template = Data.classTemplates.find(t => t.classId === 2);
        const actor = session.actor = new Actor(session, { ...utils.crushOb(template), ...hot, ...pos,
            level: 40, hp: 300, mp: 120, maxLoad: 50000, isOnline: true, items: [], paperdoll: {} });
        for (const row of await Database.fetchItems(hot.id)) actor.backpack.insertItem(row.id, row.selfId, row);
        session.playerAutopilot = true;
        await Visit.exchange(session, priest);
        assert(!run.state.players[hot.id]);
        session.playerAutopilot = false;
        session.plan = 'hunting';
        assert(Visit.tick(session, actor));
        await session.signsVisit.pending;
        assert.equal(session.plan, 'hunting');
        assert.equal(run.state.players[hot.id].credit, 500);
        assert.equal(await count(hot.id, 6361), 0);
        await Event.transact(run, state => { state.next = Date.now() - 16 * R.MIN; });
        await Event.tick(run);
        await run.pending;
        assert.equal(run.state.winner, R.DUSK);
        assert.equal(run.state.period, R.VALIDATE);
        assert.equal(await count(id, 5575), 500);
        assert(Visit.tick(session, actor, Date.now() + 6000));
        await session.signsVisit.pending;
        assert.equal(await count(hot.id, 5575), 500);
        const market = find(8092);
        actor.setLocXYZ({ locX: market.fetchLocX(), locY: market.fetchLocY(), locZ: market.fetchLocZ() });
        assert(Visit.tick(session, actor, Date.now() + 12000));
        await session.signsVisit.pending;
        await Bots.settle(run, [id], worker);
        await Bots.settle(run, [id], worker);
        for (const who of [id, hot.id]) {
            assert.equal(await count(who, 5575), 0);
            assert.equal(await count(who, 57), 500);
            assert.equal(run.state.players[who].credit, 0);
        }
        assert.equal(Life.cachedState(id).adena, 500);
        assert.equal(Life.cachedState(id).inventory[57].amount, 500);
        assert(worker.ready);
        console.log('PASS Seven Signs bot registration, eligibility, party access, worker settlement and town exchange');
    } finally {
        Event.stop(World);
        await worker.stop();
        await Database.close();
        for (const name of fs.readdirSync(directory)) fs.unlinkSync(path.join(directory, name));
        fs.rmdirSync(directory);
    }
}

main().catch(err => { console.error(err); process.exitCode = 1; });
