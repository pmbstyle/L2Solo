const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { setTimeout: wait } = require('node:timers/promises');
const { Worker } = require('node:worker_threads');
require('../src/Global');

const Christmas = invoke('GameServer/Events/Christmas');
const ChristmasBots = invoke('GameServer/Events/ChristmasBots');
const Database = invoke('Database');
const Data = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Actor = invoke('GameServer/Actor/Actor');
const Effects = invoke('GameServer/Effects/EffectStore');
const EffectStats = invoke('GameServer/Effects/EffectStats');
const Ticker = invoke('GameServer/Effects/EffectTicker');
const talk = invoke('GameServer/World/Generics/NpcTalk');
const bypass = invoke('GameServer/World/Generics/NpcTalkResponse');
const choose = invoke('GameServer/Network/Request/MultiSellChoose');
const shop = invoke('GameServer/Items/LuxuryShopService');
const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-christmas-'));
const dbPath = path.join(directory, 'test.sqlite');
options.default.Database.path = dbPath;

function flags(christmasDecorations, christmasEvent) {
    options.default.SeasonalEvents = { christmasDecorations, christmasEvent };
}

function checkSpawns() {
    const npcIds = () => [12619, 12617].map(id => World.npc.spawns.filter(npc => npc.fetchSelfId() === id).length);
    const mob = { fetchKind: () => 'Monster', fetchLevel: () => 30 };
    for (const [decorations, event, expected] of [
        [false, false, [0, 0]], [true, false, [191, 0]], [false, true, [0, 15]], [true, true, [191, 15]]
    ]) {
        flags(decorations, event);
        Christmas.start(World);
        Christmas.start(World);
        assert.deepEqual(npcIds(), expected);
        assert.equal(Christmas.exchangeList().length, event ? 13 : 0);
        assert.deepEqual(Christmas.rollDrops(mob, 39, () => 0), event ? [5556, 5557, 5558, 5559, 5562, 5563, 5564, 5565, 5566] : []);
        assert.deepEqual(Christmas.rollDrops(mob, 40, () => 0), [], 'no event items when the mob is over nine levels below the player');
        assert.deepEqual(Christmas.rollDrops(mob, 20, () => 0.05), event ? [5558] : []);
        assert.deepEqual(Christmas.rollDrops({ ...mob, questSpawn: { ownerId: 1 } }, 30, () => 0), []);
        Christmas.stop(World);
        assert.deepEqual(npcIds(), [0, 0]);
    }
}

async function addItem(actor, selfId, amount) {
    const template = Data.items.find(item => item.selfId === selfId);
    const row = await Database.setItem(actor.fetchId(), {
        selfId, amount, name: template.template.name, slot: template.etc.slot ?? 0, equipped: false
    });
    actor.backpack.insertItem(Number(row.insertId), selfId, { amount, equipped: false });
}

function held(actor, selfId) {
    return actor.backpack.fetchItems().filter(item => item.fetchSelfId() === selfId);
}

function checkHotBotDrops(session) {
    const rewards = invoke('GameServer/World/Generics/NpcRewards');
    const mob = Data.npcs.find(npc => npc.template?.kind === 'Monster' && npc.template.level === 40);
    const npc = new (invoke('GameServer/Npc/Npc'))(1_999_999, {
        ...utils.crushOb(mob), locX: 82218, locY: 148605, locZ: -3470
    });
    const drops = [];
    const world = { spawnItem(owner, id, amount, point) { drops.push({ owner, id, amount, point }); } };
    const originalRandom = Math.random;
    try {
        Math.random = () => 0.005;
        rewards.call(world, session, npc);
        const ornament = drops.find(row => row.id === 5556);
        assert(ornament, 'native NPC rewards spawn event loot for a bot kill');
        assert.equal(ornament.owner, session);
        assert.equal(ornament.amount, 1);
        assert.equal(ornament.point.partyLootLeaderId, session.actor.fetchId());
        drops.length = 0;
        rewards.call(world, { ...session, persistenceMode: 'ephemeral' }, npc);
        assert(!drops.some(row => row.id === 5556));
    } finally {
        Math.random = originalRandom;
    }
}

async function checkBots(characterTemplate, player, santa) {
    const session = { accountId: 'bot_christmas_test', botSession: true, plan: 'hunting',
        dataSendToMe() {}, dataSendToOthers() {}, dataSendToMeAndOthers() {} };
    const [character] = await Database.fetchCharacters(session.accountId);
    const actor = session.actor = new Actor(session, { ...utils.crushOb(characterTemplate), ...character,
        hp: 100, mp: 100, isOnline: true, items: [], paperdoll: {} });
    const now = Date.now();
    const town = invoke('GameServer/World/TownRespawn').towns.giran_town;
    const botAI = { getClosestTown: () => ({ name: town.name, x: town.locX, y: town.locY, z: town.locZ }) };
    try {
        checkHotBotDrops(session);
        for (const [id, count] of [[5556, 40], [5557, 40], [5558, 100], [5559, 10]]) await addItem(actor, id, count);
        actor.setLocXYZ({ locX: 87000, locY: 155000, locZ: -3400 });
        const pending = { reason: 'restock_shots', requestedAt: now, forced: true };
        session.pendingTownTrip = pending;
        session.townTravelRetryAt = now + 60_000;
        assert.equal(ChristmasBots.tick(session, actor, botAI, now), false);
        assert.equal(session.pendingTownTrip, pending, 'the native visit keeps its reason and priority');
        assert.equal(session.christmasVisit, undefined);
        session.pendingTownTrip = undefined;
        session.townTravelRetryAt = undefined;
        actor.setLocXYZ({ locX: santa.fetchLocX(), locY: santa.fetchLocY(), locZ: santa.fetchLocZ() });
        assert.equal(ChristmasBots.tick(session, actor, botAI, now), true);
        assert.equal(session.christmasVisit.santa, santa);
        await session.christmasVisit.exchange;
        assert.equal(session.plan, 'hunting');
        assert.equal(held(actor, 5561)[0].fetchAmount(), 1);
        assert.equal(held(actor, 5556).length, 0);
        assert.equal(held(actor, 5560).length, 0);

        actor.setLocXYZ({ locX: 87000, locY: 155000, locZ: -3400 });
        assert.equal(ChristmasBots.tick(session, actor, botAI, now + 2000), true);
        assert.equal(held(actor, 5561).length, 0);
        assert(World.npc.spawns.some(npc => npc.fetchSelfId() === 12620 && npc.fetchLocX() === 87000));

        await addItem(actor, 5556, 2);
        await addItem(actor, 5560, 3);
        await addItem(actor, 5561, 1);
        await addItem(player, 5556, 2);
        const seed = new DatabaseSync(dbPath);
        try {
            seed.prepare('INSERT INTO warehouse_items (characterId, selfId, name, amount) VALUES (?, ?, ?, ?)').run(2, 5558, 'Fir Tree Branch', 8);
            seed.prepare(`INSERT INTO bot_life_state (characterId, accountName, inventorySummary, simulationRevision)
                VALUES (2, ?, ?, 5)`).run(session.accountId, JSON.stringify({ 5556: { selfId: 5556, amount: 2 }, 5560: { selfId: 5560, amount: 3 } }));
            seed.exec(`INSERT INTO items (characterId, selfId, name, amount) VALUES
                (3, 57, 'Adena', 2147483647), (3, 5559, 'Flower Pot', 4)`);
            seed.exec(`INSERT INTO bot_life_state (characterId, accountName, inventorySummary, simulationRevision)
                VALUES (4, 'bot_christmas_pending', '{}', 8)`);
            assert.equal(await ChristmasBots.settleEndedEvent(), undefined);
            flags(true, false);
            seed.exec(`CREATE TRIGGER fail_christmas_sale BEFORE DELETE ON items
                WHEN OLD.characterId = 4 AND OLD.selfId = 5559
                BEGIN SELECT RAISE(ABORT, 'christmas_sale_fixture'); END`);
            await assert.rejects(ChristmasBots.settleEndedEvent(), /christmas_sale_fixture/);
            assert.equal(seed.prepare('SELECT COUNT(*) AS count FROM board_settlements WHERE ownerId IN (2, 4)').get().count, 5);
            assert.equal(seed.prepare('SELECT simulationRevision FROM bot_life_state WHERE characterId = 2').get().simulationRevision, 5);
            assert.deepEqual(Database.boardSettlementOwners().sort(), [1, 2, 4]);
            seed.exec('DROP TRIGGER fail_christmas_sale');

            assert.deepEqual(await ChristmasBots.settleEndedEvent(), { amount: 29, adena: 29 });
            assert.deepEqual(await ChristmasBots.settleEndedEvent(), { amount: 0, adena: 0 });
            const items = await Database.fetchItems(2);
            assert.deepEqual(items.map(row => [row.selfId, row.amount]).sort((a, b) => a[0] - b[0]), [[57, 25], [1864, 1], [5561, 1]]);
            assert.equal((await Database.fetchWarehouseItems(2)).length, 0);
            assert.equal((await Database.fetchItems(1)).find(row => row.selfId === 5556).amount, 2);
            const state = seed.prepare('SELECT * FROM bot_life_state WHERE characterId = 2').get();
            assert.equal(state.adena, 25);
            assert.equal(state.simulationRevision, 6);
            assert.equal(JSON.parse(state.inventorySummary)[5556], undefined);
            assert.equal(JSON.parse(state.inventorySummary)[5560], undefined);
            assert.equal(JSON.parse(state.inventorySummary)[1864].amount, 1);
            assert.deepEqual((await Database.fetchItems(3)).map(row => [row.selfId, row.amount]), [[57, 2147483647]]);
            assert.deepEqual((await Database.fetchWarehouseItems(3)).map(row => [row.selfId, row.amount]), [[57, 4]]);
            assert.deepEqual((await Database.fetchItems(4)).map(row => [row.selfId, row.amount]), [[57, 9]]);
            assert.equal(seed.prepare('SELECT simulationRevision FROM bot_life_state WHERE characterId = 4').get().simulationRevision, 9);
            assert.deepEqual(Database.boardSettlementOwners(), [1]);
            assert.equal(seed.prepare('SELECT amount FROM board_settlements WHERE ownerId = 1').get().amount, 11);
        } finally {
            seed.close();
        }
    } finally {
        Ticker.clearAll(actor);
    }
}

async function checkHotSantaHat(characterTemplate, santa) {
    const session = { accountId: 'bot_christmas_hat', botSession: true, plan: 'hunting',
        dataSendToMe() {}, dataSendToOthers() {}, dataSendToMeAndOthers() {} };
    const [character] = await Database.fetchCharacters(session.accountId);
    const actor = session.actor = new Actor(session, { ...utils.crushOb(characterTemplate), ...character,
        hp: 100, mp: 100, isOnline: true, items: [], paperdoll: {} });
    const loc = { locX: santa.fetchLocX(), locY: santa.fetchLocY(), locZ: santa.fetchLocZ() };
    actor.setLocXYZ(loc);
    const botAI = { getClosestTown: () => ({ name: 'Giran', x: loc.locX, y: loc.locY, z: loc.locZ }) };
    const now = Date.now();
    try {
        const helmet = Data.items.find(item => item.etc?.slot === 6 && item.template?.kind === 'Armor.Wear');
        await addItem(actor, helmet.selfId, 1);
        actor.backpack.useItem(session, held(actor, helmet.selfId)[0].fetchId());
        await addItem(actor, 5560, 20);
        assert.equal(ChristmasBots.tick(session, actor, botAI, now), true);
        await session.christmasVisit.exchange;
        assert.equal(held(actor, 7836).length, 1);
        assert.equal(held(actor, 5561).length, 1, 'the surplus can still go toward a special tree');
        assert.equal(actor.backpack.fetchPaperdollSelfId(16), 7836);
        assert.equal(actor.backpack.fetchPaperdollSelfId(6), helmet.selfId);
        const written = (await Database.fetchItems(actor.fetchId())).find(item => item.selfId === 7836);
        assert.equal(Number(written.equipped), 1);
        assert.equal(written.slot, 16);

        await addItem(actor, 5560, 10);
        assert.equal(ChristmasBots.tick(session, actor, botAI, now + 61_000), true);
        await session.christmasVisit.exchange;
        assert.equal(held(actor, 7836).length, 1, 'a bot wearing a hat does not buy a second one');
        assert.equal(held(actor, 5561)[0].fetchAmount(), 2);
    } finally {
        Ticker.clearAll(actor);
    }
}

async function checkColdBots() {
    flags(false, true);
    const mob = Data.npcs.find(npc => npc.template?.kind === 'Monster' && npc.template.level === 30);
    assert(mob);
    const state = { characterId: 2, accountName: 'bot_christmas_test', level: 30, activity: 'hunting', stats: { classId: 0 },
        loc: { locX: 87000, locY: 155000, locZ: -3400 } };
    const timestamp = Date.now();
    const result = { patch: { activity: 'hunting' }, debug: { killedNpcs: { [mob.selfId]: 10 } } };
    const loot = ChristmasBots.coldInventory(state, result, {}, timestamp, () => () => 0);
    assert.equal(loot[5556].amount, 10);
    assert.equal(loot[5566].amount, 10);
    const lostFight = { ...result, patch: { activity: 'dead' } };
    assert.deepEqual(ChristmasBots.coldInventory(state, lostFight, {}, timestamp, () => () => 0), loot,
        'a later death keeps the drops from completed wins');
    const higherLevel = ChristmasBots.coldInventory({ ...state, level: 40 }, result, {}, timestamp, () => () => 0);
    assert.deepEqual(higherLevel, {});

    const partyResult = { ...result, debug: { partyRoster: '2,3', partyId: 'friends', defeatedNpcIds: [mob.selfId] } };
    assert.equal(ChristmasBots.coldInventory(state, partyResult, {}, timestamp, () => () => 0)[5556].amount, 1);
    assert.deepEqual(ChristmasBots.coldInventory({ ...state, characterId: 3 }, partyResult, {}, timestamp, () => () => 0), {});
    assert.deepEqual(ChristmasBots.coldInventory({ ...state, accountName: 'christmas_test' }, result, {}, timestamp, () => () => 0), {});

    const fullRecipe = Object.fromEntries([[5556, 40], [5557, 40], [5558, 100], [5559, 10]].map(([selfId, amount]) =>
        [selfId, { selfId, amount, stackable: true }]));
    const disposition = invoke('GameServer/Bot/Economy/ItemDisposition');
    assert.equal(disposition.saleFreeAmount(state, fullRecipe[5556]), 0);
    assert.equal(disposition.saleFreeAmount({ ...state, accountName: 'christmas_test' }, fullRecipe[5556]), 40);
    const trip = ChristmasBots.coldTrip({ ...state, inventory: fullRecipe }, result, timestamp);
    assert.equal(trip.activity, 'traveling');
    assert.equal(trip.stats.travel.townName, 'Giran');
    const arrival = { patch: { activity: 'shopping', loc: trip.stats.travel.to }, debug: { arrived: true } };
    const exchanged = ChristmasBots.coldInventory(trip, arrival, fullRecipe, trip.timing.nextResolveAt);
    assert.equal(exchanged[5559].amount, 0);
    assert.equal(exchanged[5560].amount, 0);
    assert.equal(exchanged[5561].amount, 1);
    const hatSeeker = { ...trip, characterId: 3 };
    const withHat = ChristmasBots.coldInventory(hatSeeker, arrival, fullRecipe, trip.timing.nextResolveAt);
    assert.equal(withHat[5560].amount, 0);
    assert.equal(withHat[5561], undefined);
    assert.deepEqual(withHat[7836].equippedSlots, [16]);
    assert.equal(withHat[7836].instances[0].equipped, true);
    const otherHair = { selfId: 999999, amount: 1, equipped: true, slot: 16 };
    const blocked = ChristmasBots.coldInventory(hatSeeker, arrival, { ...fullRecipe, [otherHair.selfId]: otherHair }, trip.timing.nextResolveAt);
    assert.equal(blocked[7836], undefined, 'an occupied hair slot keeps its accessory');
    assert.equal(blocked[5561].amount, 1);
    assert.equal(ChristmasBots.coldTrip({ ...state, inventory: fullRecipe }, {
        ...result, debug: { ...result.debug, pendingFight: true }
    }, timestamp), null);

    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const projection = { persist: false, projectClassProgression: true, moneyEscrowFor: () => 0 };
    const huntingState = { ...state, phase: 'cold', level: 1, inventory: fullRecipe };
    const planned = await Life.prepareResolve(huntingState, result, { ...projection, timestamp });
    assert.equal(planned.stats.travel.reason, 'christmas_exchange');
    const projectedArrival = await Life.prepareResolve(planned, arrival, { ...projection, timestamp: trip.timing.nextResolveAt });
    assert.equal(projectedArrival.inventory[5561].amount, 1);

    const spot = { id: 'christmas-camp', spawns: [] };
    const resting = { ...huntingState, spotId: spot.id, activity: 'resting',
        vitals: { hp: 10, mp: 5 }, timing: { lastResolvedAt: timestamp } };
    const rest = { debug: { activity: 'resting' }, patch: { activity: 'resting' } };
    const stock = (ordinary, special = 0) => ({ 5560: { selfId: 5560, amount: ordinary, stackable: true },
        5561: { selfId: 5561, amount: special, stackable: true } });
    const ordinary = ChristmasBots.coldPlant({ ...resting, inventory: stock(2) }, rest, timestamp);
    assert.equal(ordinary.inventory[5560].amount, 1);
    assert.equal(ChristmasBots.coldPlant({ ...resting, characterId: 3, inventory: stock(2) }, rest, timestamp), null,
        'a bot saving for Santa keeps its incomplete set');
    assert.equal(ChristmasBots.coldPlant({ ...resting, inventory: stock(10) }, rest, timestamp), null);
    assert.equal(ChristmasBots.coldPlant({ ...resting, inventory: stock(11) }, rest, timestamp).inventory[5560].amount, 10);
    assert.equal(ChristmasBots.coldPlant({ ...resting, inventory: stock(0, 1) }, { debug: { wins: 1, pendingFight: true } }, timestamp), null);

    const camp = await Life.prepareResolve({ ...resting, inventory: stock(2, 1) }, rest, { ...projection, timestamp });
    assert.equal(camp.inventory[5561].amount, 0);
    assert.equal(camp.inventory[5560].amount, 2);
    assert.equal(camp.stats.christmasTree.until, timestamp + Christmas.TREE_LIFETIME_MS);
    assert.equal(ChristmasBots.coldPlant({ ...camp, inventory: stock(2, 1) }, rest, timestamp + 1000), null);

    const elapsedMs = 6000;
    const recovery = { spot, elapsedMs, timestamp: timestamp + elapsedMs };
    const base = ChristmasBots.resolveColdSolo({ ...recovery, state: resting });
    const restored = ChristmasBots.resolveColdSolo({ ...recovery, state: camp });
    assert.equal(ChristmasBots.resolveColdSolo({ ...recovery, state: { ...resting, ...ordinary } }).patch.vitals.hp, base.patch.vitals.hp);
    assert.ok(restored.patch.vitals.hp > base.patch.vitals.hp, 'a special tree increases HP recovery');
    assert.ok(restored.patch.vitals.mp > base.patch.vitals.mp, 'a special tree increases MP recovery');
    assert.equal(ChristmasBots.resolveColdSolo({ ...recovery, state: camp, spot: { id: 'another-spot' } }).patch.vitals.hp, base.patch.vitals.hp);
    assert.equal(ChristmasBots.resolveColdSolo({ ...recovery, state: camp, timestamp: camp.stats.christmasTree.until }).patch.vitals.hp, base.patch.vitals.hp);

    const member = { ...resting, characterId: 9 };
    const party = { partyId: 'christmas-party', leaderId: camp.characterId, memberIds: [camp.characterId, member.characterId], status: 'active', stats: {} };
    const partyOptions = { ...recovery, party };
    const partyMemberHp = members => ChristmasBots.resolveColdParty({ ...partyOptions, members })
        .memberResults.find(entry => entry.state.characterId === member.characterId).result.patch.vitals.hp;
    assert.ok(partyMemberHp([camp, member]) > partyMemberHp([resting, member]), 'a special tree also helps party members on the same spot');
    const afterRecovery = await Life.prepareResolve(camp, restored, { ...projection, timestamp: recovery.timestamp });
    assert.equal(afterRecovery.stats.coldCombat?.effects.some(effect => effect.id === 2139), false,
        'the local aura does not become a saved character buff');

    flags(false, false);
    assert.deepEqual(ChristmasBots.coldInventory(state, result, {}, timestamp, () => () => 0), {});
    assert.equal(ChristmasBots.coldTrip({ ...state, inventory: fullRecipe }, result, timestamp), null);
    assert.equal(ChristmasBots.coldPlant({ ...resting, inventory: stock(2, 1) }, rest, timestamp), null);
    assert.equal(ChristmasBots.resolveColdSolo({ ...recovery, state: camp }).patch.vitals.hp, base.patch.vitals.hp);
}

async function checkEvent() {
    const seed = new DatabaseSync(dbPath);
    seed.exec(fs.readFileSync(path.resolve(__dirname, '../database/sql/sqlite.sql'), 'utf8'));
    seed.exec("INSERT INTO accounts(username, password) VALUES ('christmas_test', 'test')");
    seed.exec("INSERT INTO accounts(username, password) VALUES ('bot_christmas_test', 'test')");
    seed.exec("INSERT INTO accounts(username, password) VALUES ('bot_christmas_full', 'test')");
    seed.exec("INSERT INTO accounts(username, password) VALUES ('bot_christmas_pending', 'test')");
    seed.exec("INSERT INTO accounts(username, password) VALUES ('bot_christmas_hat', 'test')");
    seed.exec(`INSERT INTO characters(id, username, name, classId, race, level, maxHp, maxMp, sex, face, hair, hairColor, locX, locY, locZ)
        VALUES (1, 'christmas_test', 'ChristmasTest', 0, 0, 40, 100, 100, 0, 0, 0, 0, 82218, 148605, -3470),
            (2, 'bot_christmas_test', 'ChristmasBot', 0, 0, 40, 100, 100, 0, 0, 0, 0, 82218, 148605, -3470),
            (3, 'bot_christmas_full', 'ChristmasFull', 0, 0, 40, 100, 100, 0, 0, 0, 0, 82218, 148605, -3470),
            (4, 'bot_christmas_pending', 'ChristmasQueue', 0, 0, 40, 100, 100, 0, 0, 0, 0, 82218, 148605, -3470),
            (6, 'bot_christmas_hat', 'ChristmasHat', 0, 0, 40, 100, 100, 0, 0, 0, 0, 82218, 148605, -3470);
        INSERT INTO board_settlements (ownerId, selfId, name, amount, stackable, createdAt) VALUES
            (1, 5556, 'Star Ornament', 11, 1, 1),
            (2, 5556, 'Star Ornament', 7, 1, 1), (2, 1864, 'Stem', 1, 1, 1), (2, 57, 'Adena', 5, 1, 1),
            (4, 5559, 'Flower Pot', 5, 1, 1), (4, 57, 'Adena', 4, 1, 1)`);
    seed.close();
    Database.init();
    const session = { accountId: 'christmas_test', packets: [], knownNpcIds: new Set(), dataSendToOthers() {},
        dataSendToMe(packet) { this.packets.push(packet); }, dataSendToMeAndOthers(packet) { this.dataSendToMe(packet); } };
    const [character] = await Database.fetchCharacters(session.accountId);
    const template = Data.classTemplates.find(row => row.classId === character.classId);
    const actor = session.actor = new Actor(session, { ...utils.crushOb(template), ...character,
        hp: 100, mp: 100, isOnline: true, items: [], paperdoll: {} });
    World.user.sessions.push(session);
    const stock = [[5556, 40], [5557, 40], [5558, 100], [5559, 10]];
    try {
        flags(false, true);
        Christmas.start(World);
        const santa = World.npc.spawns.find(npc => npc.fetchSelfId() === 12617 && npc.fetchLocX() === actor.fetchLocX());
        assert(santa, 'Giran Santa spawned at the reference position');
        Christmas.welcome(session, actor);
        assert.match(session.packets.at(-1).subarray(9).toString('utf16le'), /Christmas is here/);
        Christmas.tick(World);
        assert.equal(Effects.list(actor).filter(effect => effect.id >= 4322 && effect.id <= 4396).length, 7);
        assert(Effects.list(actor).some(effect => effect.id === 4327 && effect.stats.pAtkSpdMul === 1.15));

        talk(session, santa);
        assert.match(session.packets.at(-2).subarray(5).toString('utf16le'), /multisell 12617/);
        bypass(session, { link: 'multisell 12617' });
        const list = session.packets.at(-2);
        assert.equal(list[0], 0xd0);
        assert.equal(list.readInt32LE(17), 13);
        const firstIngredient = 21 + 9 + 14;
        for (const [index, id] of [5556, 5557, 5558, 5559].entries()) {
            const offset = firstIngredient + index * 10;
            assert.equal(list.readUInt16LE(offset), id);
            assert.equal(list.readUInt16LE(offset + 2), 5, 'tree ingredients use the C4 etc-item type');
        }

        for (const [id, amount] of stock) await addItem(actor, id, amount);
        await assert.rejects(shop.exchange(session, 12617, 100000, 11), /multisell_missing_materials/);
        assert.deepEqual(stock.map(([id]) => held(actor, id)[0].fetchAmount()), stock.map(([, amount]) => amount));
        const request = Buffer.alloc(13);
        request[0] = 0xa7;
        [12617, 100000, 9].forEach((value, index) => request.writeInt32LE(value, 1 + index * 4));
        await choose(session, request);
        const [initialTrees] = held(actor, 5560);
        assert.equal(initialTrees.fetchAmount(), 9);
        await shop.exchange(session, 12617, 100000, 1);
        assert.deepEqual(held(actor, 5560).map(item => [item.fetchId(), item.fetchAmount()]), [[initialTrees.fetchId(), 10]]);
        const dbTrees = (await Database.fetchItems(actor.fetchId())).filter(item => item.selfId === 5560);
        assert.deepEqual(dbTrees.map(item => [item.id, item.amount]), [[initialTrees.fetchId(), 10]]);

        await shop.exchange(session, 12617, 200000, 1);
        assert.equal(held(actor, 5560).length, 0);
        const [specialTree] = held(actor, 5561);
        assert(specialTree);
        actor.backpack.useItem(session, specialTree.fetchId());
        assert.equal(held(actor, 5561).length, 0);
        const planted = World.npc.spawns.find(npc => npc.fetchSelfId() === 12620);
        assert.equal(planted.fetchLocZ(), actor.fetchLocZ());
        assert.equal(EffectStats.multiplier(actor, 'regHp'), 1.2, 'Santa gives Regeneration');
        Christmas.tick(World);
        assert(Effects.list(actor).some(effect => effect.id === 2139 && effect.stats.regHp === 1.4 && effect.stats.regMp === 1.2));
        assert.equal(EffectStats.multiplier(actor, 'regHp'), 1.4, 'the special tree replaces Santa Regeneration');
        assert.equal(Effects.apply(actor, { id: 1044, key: 'regeneration', level: 3,
            durationMs: 5000, stats: { regHp: 1.2 } }), null, 'ordinary Regeneration cannot overwrite the active tree');

        await addItem(actor, 5587, 1);
        session.packets.length = 0;
        actor.backpack.useItem(session, held(actor, 5587)[0].fetchId());
        assert.equal(held(actor, 5587).length, 0);
        assert(session.packets.some(packet => packet[0] === 0x48 && packet.readUInt32LE(9) === 2149),
            'the client receives the tenth carol skill');

        await addItem(actor, 5560, 10);
        await shop.exchange(session, 12617, 1300000, 1);
        actor.backpack.useItem(session, held(actor, 7836)[0].fetchId());
        assert.equal(actor.backpack.fetchPaperdollSelfId(16), 7836);

        session.knownNpcIds.add(planted.fetchId());
        Christmas.tick(World, Date.now() + 20 * 60_000);
        assert(!World.npc.spawns.includes(planted));
        assert(session.packets.some(packet => packet[0] === 0x12 && packet.readUInt32LE(1) === planted.fetchId()));
        await checkHotSantaHat(template, santa);
        await checkBots(template, actor, santa);
        flags(false, false);
        await assert.rejects(shop.exchange(session, 12617, 200000, 1), /luxury_shop_unavailable/);
    } finally {
        Christmas.stop(World);
        Ticker.clearAll(actor);
        await Database.close();
    }
}

async function checkWorkerChristmas() {
    const workerConfig = path.join(directory, 'christmas-worker.ini');
    fs.writeFileSync(workerConfig, '[SeasonalEvents]\nchristmasEvent=true\n');
    class ChristmasWorker extends Worker {
        constructor(filename, settings) {
            super(filename, { ...settings, env: { ...process.env, L2NODE_CONFIG_FILE: workerConfig } });
        }
    }
    const { ColdSimulationCoordinator } = require('../src/GameServer/Bot/Population/ColdSimulationCoordinator');
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const coordinator = new ColdSimulationCoordinator({ WorkerClass: ChristmasWorker });
    const account = 'bot_christmas_worker';
    const from = { locX: 87000, locY: 155000, locZ: -3400 };
    const to = { locX: 83396, locY: 147904, locZ: -3400 };
    flags(false, true);
    World.user.sessions.length = 0;
    options.default.Database.path = path.join(directory, 'worker.sqlite');
    Database.init();
    try {
        await Database.createAccount(account, 'test');
        await Database.createCharacter(account, { name: 'ChristmasWorker', race: 0, classId: 0, maxHp: 300, maxMp: 120,
            sex: 0, face: 0, hair: 0, hairColor: 0, ...from });
        const [character] = await Database.fetchCharacters(account);
        const id = Number(character.id);
        const experience = Number(Data.experience[19]);
        await Database.updateCharacterExperience(id, 20, experience, 100);
        for (const [selfId, amount] of [[5556, 40], [5557, 40], [5558, 100], [5559, 10]]) {
            await Database.setItem(id, { selfId, amount, name: Data.items.find(item => item.selfId === selfId).template.name });
        }
        const inventory = Life.inventorySummaryFromItems(await Database.fetchItems(id));
        const now = Date.now();
        // An ordinary saved shopping trip with no townName needs the worker's
        // position-based town check when it arrives.
        const travel = { from, to, startedAt: now - 30_000, arrivalAt: now - 1, method: 'walk',
            reason: 'market_sale_inventory', arrivalActivity: 'shopping' };
        await Database.execute([`INSERT INTO bot_life_state (characterId, accountName, characterName, phase, activity, level, exp,
            activityStartedAt, nextResolveAt, lastResolvedAt, locX, locY, locZ, hp, maxHp, mp, maxMp,
            statsJson, inventorySummary, updatedAt) VALUES (?, ?, ?, 'cold', 'traveling', 20, ?, ?, ?, ?, ?, ?, ?,
            300, 300, 120, 120, ?, ?, ?)`, [id, account, character.name, experience, travel.startedAt, travel.arrivalAt,
            travel.startedAt, from.locX, from.locY, from.locZ, JSON.stringify({ classId: 0, travel }), JSON.stringify(inventory), now]]);
        const campAccount = 'bot_christmas_camp';
        await Database.createAccount(campAccount, 'test');
        await Database.createCharacter(campAccount, { name: 'ChristmasCamp', race: 0, classId: 0, maxHp: 300, maxMp: 120,
            sex: 0, face: 0, hair: 0, hairColor: 0, ...from });
        const [campCharacter] = await Database.fetchCharacters(campAccount);
        const campId = Number(campCharacter.id);
        await Database.updateCharacterExperience(campId, 20, experience, 100);
        await Database.setItem(campId, { selfId: 5561, amount: 1, name: 'Special Christmas Tree' });
        const bag = Life.inventorySummaryFromItems(await Database.fetchItems(campId));
        await Database.execute([`INSERT INTO bot_life_state (characterId, accountName, characterName, phase, activity, level, exp,
            spotId, activityStartedAt, nextResolveAt, lastResolvedAt, locX, locY, locZ, hp, maxHp, mp, maxMp,
            statsJson, inventorySummary, updatedAt) VALUES (?, ?, ?, 'cold', 'resting', 20, ?, ?, ?, ?, ?, ?, ?, ?,
            20, 300, 10, 120, ?, ?, ?)`, [campId, campAccount, campCharacter.name, experience, 'christmas-worker-camp',
            now - 6000, now - 1, now - 6000, from.locX, from.locY, from.locZ, JSON.stringify({ classId: 0 }), JSON.stringify(bag), now]]);
        const hatId = 2000010, hatAccount = 'bot_christmas_worker_hat', hatName = 'ChristmasWorkerHat';
        await Database.createAccount(hatAccount, 'test');
        await Database.execute([`INSERT INTO characters (id, username, name, classId, race, level, maxHp, maxMp,
            sex, face, hair, hairColor, locX, locY, locZ) VALUES (?, ?, ?, 0, 0, 20, 300, 120, 0, 0, 0, 0, ?, ?, ?)`,
        [hatId, hatAccount, hatName, from.locX, from.locY, from.locZ]]);
        await Database.updateCharacterExperience(hatId, 20, experience, 100);
        await Database.setItem(hatId, { selfId: 5560, amount: 10, name: 'Christmas Tree' });
        const hatBag = Life.inventorySummaryFromItems(await Database.fetchItems(hatId));
        await Database.execute([`INSERT INTO bot_life_state (characterId, accountName, characterName, phase, activity, level, exp,
            activityStartedAt, nextResolveAt, lastResolvedAt, locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, inventorySummary, updatedAt)
            SELECT ?, ?, ?, phase, activity, level, exp, activityStartedAt, nextResolveAt, lastResolvedAt, locX, locY, locZ,
                hp, maxHp, mp, maxMp, statsJson, ?, updatedAt FROM bot_life_state WHERE characterId = ?`,
        [hatId, hatAccount, hatName, JSON.stringify(hatBag), id]]);
        assert.equal(await Life.init(), true);
        const initial = await Life.reviewTrainingAfterCommit(Life.cachedState(id));
        assert.equal(initial.activity, 'traveling');
        const initialCamp = await Life.reviewTrainingAfterCommit(Life.cachedState(campId));
        assert.equal(initialCamp.activity, 'resting');
        await coordinator.start({ executeWorkerLifecycleCommand() { return null; } });

        let items;
        const deadline = Date.now() + 25_000;
        do {
            items = await Database.fetchItems(id);
            if (items.some(item => item.selfId === 5561) && Life.cachedState(id).inventory[5561]?.amount === 1
                && Life.cachedState(campId).stats.christmasTree && Life.cachedState(hatId).inventory[7836]?.equipped) break;
            await wait(50);
        } while (Date.now() < deadline);

        assert(coordinator.snapshot().ready, 'the real cold worker booted');
        assert.deepEqual(items.filter(item => item.selfId !== 57).map(item => [item.selfId, item.amount]), [[5561, 1]],
            'arrival through the real worker commits both exchanges to the native bag');
        assert.equal(Life.cachedState(id).inventory[5561]?.amount, 1);
        const planted = Life.cachedState(campId).stats.christmasTree;
        assert.equal(planted?.itemId, 5561, 'the real worker notified the main thread of the planted special tree');
        assert.equal(planted.spotId, 'christmas-worker-camp');
        assert(!(await Database.fetchItems(campId)).some(item => item.selfId === 5561), 'the worker debits the special tree from the native bag');
        const hatItems = (await Database.fetchItems(hatId)).filter(item => [5560, 5561, 7836].includes(item.selfId));
        assert.deepEqual(hatItems.map(item => [item.selfId, item.amount, Number(item.equipped), item.slot]), [[7836, 1, 1, 16]],
            'the real worker exchanges ten trees for one hat and persists the worn copy');
    } finally {
        await coordinator.stop();
        await Database.close();
    }
}

async function main() {
    Data.init();
    World.npc = { spawns: [], grid: {}, nextId: 1_000_000 };
    World.user = { sessions: [] };
    checkSpawns();
    await checkColdBots();
    await checkEvent();
    await checkWorkerChristmas();
    console.log('PASS Christmas drops, Santa exchange and planting on the real worker, camp recovery and liquidation with board settlements');
}

main().then(() => {
    for (const file of fs.readdirSync(directory)) fs.unlinkSync(path.join(directory, file));
    fs.rmdirSync(directory);
}).catch(error => {
    console.error(error);
    process.exitCode = 1;
});
