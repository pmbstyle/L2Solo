const assert = require('assert');
const fs = require('fs');
const path = require('path');

require('../src/Global');

const Database = invoke('Database');
const Backpack = invoke('GameServer/Actor/Backpack');
const BotTradeService = invoke('GameServer/Bot/BotTradeService');
const addTradeItem = invoke('GameServer/Network/Request/AddTradeItem');
const ENCHANT_SCROLL_ID = 955;

async function scrollSession(id, accountId, name) {
    const packets = [];
    return {
        accountId, packets, dataSendToMe: packet => packets.push(packet),
        actor: {
            fetchId: () => id, fetchName: () => name, fetchIsOnline: () => true,
            fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0,
            backpack: new Backpack({ id, paperdoll: {},
                items: (await Database.fetchItems(id)).filter(row => row.selfId === ENCHANT_SCROLL_ID) })
        }
    };
}

async function checkEnchantScrollTrade(playerId, botId) {
    invoke('GameServer/DataCache').init({ validate: false });
    const selfId = ENCHANT_SCROLL_ID;
    await Database.setItemInstances(playerId, { selfId, name: 'Scroll: Enchant Weapon (Grade D)', amount: 5 });
    const player = await scrollSession(playerId, 'trade_db_player', 'TradeDbPlayer');
    const bot = await scrollSession(botId, 'bot_trade_db', 'TradeDbBot');
    bot.partyCompanion = true;
    bot.followPlayerSession = player;

    const scrolls = session => session.actor.backpack.fetchItems().filter(item => item.fetchSelfId() === selfId);
    const addScroll = (item, count) => {
        const packet = Buffer.alloc(13);
        packet[0] = 0x16;
        packet.writeInt32LE(item.fetchId(), 5);
        packet.writeInt32LE(count, 9);
        addTradeItem(player, packet);
        return player.packets.at(-1);
    };
    const checkInventory = async (session, expected) => {
        const rows = (await Database.fetchItems(session.actor.fetchId())).filter(row => row.selfId === selfId);
        assert.deepStrictEqual(rows.map(row => row.amount), Array(expected).fill(1));
        assert.deepStrictEqual(scrolls(session).map(item => item.fetchAmount()), Array(expected).fill(1));
    };

    assert(BotTradeService.startPlayerTrade(player, bot).ok);
    assert.notStrictEqual(addScroll(scrolls(player)[0], 5)[0], 0x20,
        'adding five from an object that holds one scroll must never add a partial offer');
    assert.strictEqual(player.activeTrade.playerItems.size, 0);
    for (const item of scrolls(player)) {
        const packet = addScroll(item, 1);
        assert.strictEqual(packet[0], 0x20);
        assert.strictEqual(packet.readInt32LE(5), item.fetchId());
        assert.strictEqual(packet.readInt32LE(13), 1);
    }
    assert((await BotTradeService.commit(player)).ok);
    await checkInventory(player, 0);
    await checkInventory(bot, 5);

    const objectIds = scrolls(bot).map(item => item.fetchId());
    assert.deepStrictEqual(BotTradeService.startBotTradeWithOffer(bot, player, objectIds[0], 6),
        { ok: false, reason: 'insufficient_item' }, 'a short offer must fail as a whole');
    assert.strictEqual(bot.botTradeReservations.size, 0);
    assert(!player.packets.some(packet => packet[0] === 0x21));
    const offered = BotTradeService.startBotTradeWithOffer(bot, player, objectIds[0], 5);
    assert(offered.ok);
    assert.strictEqual(offered.count, 5);
    const packets = player.packets.filter(packet => packet[0] === 0x21);
    assert.deepStrictEqual(packets.map(packet => packet.readInt32LE(5)), objectIds,
        'one offer of five scrolls must display all five objects');
    assert(packets.every(packet => packet.readInt32LE(13) === 1));
    assert((await BotTradeService.commit(player)).ok);
    await checkInventory(bot, 0);
    await checkInventory(player, 5);
}

async function main() {
    const databasePath = path.join(process.cwd(), 'tmp', 'test-bot-trade.sqlite');
    fs.rmSync(databasePath, { force: true });
    options.default.Database.path = path.relative(process.cwd(), databasePath);
    Database.init();

    await Database.createAccount('trade_db_player', 'secret');
    await Database.createAccount('trade_db_bot', 'secret');
    await Database.createCharacter('trade_db_player', {
        name: 'TradeDbPlayer', race: 0, classId: 0, maxHp: 50, maxMp: 25,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    });
    await Database.createCharacter('trade_db_bot', {
        name: 'TradeDbBot', race: 0, classId: 0, maxHp: 50, maxMp: 25,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 0, locY: 0, locZ: 0
    });

    const playerId = Number((await Database.fetchCharacterName('TradeDbPlayer'))[0].id);
    const botId = Number((await Database.fetchCharacterName('TradeDbBot'))[0].id);
    const playerItemId = Number((await Database.setItem(playerId, {
        selfId: 7001, name: 'Player Token', amount: 2, enchant: 7, equipped: false, slot: 0
    })).insertId);
    const botItemId = Number((await Database.setItem(botId, {
        selfId: 7002, name: 'Bot Token', amount: 3, enchant: 5, equipped: false, slot: 0
    })).insertId);

    const moved = await Database.transferInventoryBetweenCharacters([
        { fromCharacterId: playerId, toCharacterId: botId, sourceItemId: playerItemId, selfId: 7001, amount: 1, stackable: true, name: 'Player Token' },
        { fromCharacterId: botId, toCharacterId: playerId, sourceItemId: botItemId, selfId: 7002, amount: 2, stackable: true, name: 'Bot Token' }
    ]);
    assert.strictEqual(moved.length, 2);
    assert.strictEqual((await Database.fetchItems(playerId)).find((item) => Number(item.selfId) === 7001).amount, 1);
    assert.strictEqual((await Database.fetchItems(playerId)).find((item) => Number(item.selfId) === 7002).amount, 2);
    assert.strictEqual((await Database.fetchItems(botId)).find((item) => Number(item.selfId) === 7001).amount, 1);
    assert.strictEqual((await Database.fetchItems(botId)).find((item) => Number(item.selfId) === 7002).amount, 1);
    assert.strictEqual((await Database.fetchItems(playerId)).find((item) => Number(item.selfId) === 7002).enchant, 5);
    assert.strictEqual((await Database.fetchItems(botId)).find((item) => Number(item.selfId) === 7001).enchant, 7);

    await assert.rejects(
        Database.transferInventoryBetweenCharacters([
            { fromCharacterId: playerId, toCharacterId: botId, sourceItemId: playerItemId, selfId: 7001, amount: 1, stackable: true },
            { fromCharacterId: botId, toCharacterId: playerId, sourceItemId: 999999, selfId: 7002, amount: 1, stackable: true }
        ]),
        /inventory item changed/
    );
    assert.strictEqual((await Database.fetchItems(playerId)).find((item) => Number(item.selfId) === 7001).amount, 1, 'failed transfer must roll back the first side');

    // Bidirectional same-selfId stackable swap (full stack + partial stack) must conserve every unit
    // in both SQLite and live Backpack memory and keep ItemModel bindings active after item removal.
    invoke('GameServer/DataCache').init({ validate: false });
    const ssP = Number((await Database.setItem(playerId, { selfId: 1835, name: 'Soulshot: No Grade', amount: 100, enchant: 0, equipped: false, slot: 0 })).insertId);
    const ssB = Number((await Database.setItem(botId, { selfId: 1835, name: 'Soulshot: No Grade', amount: 50, enchant: 0, equipped: false, slot: 0 })).insertId);
    const keepP = Number((await Database.setItem(playerId, { selfId: 1060, name: 'Lesser Healing Potion', amount: 10, enchant: 0, equipped: false, slot: 0 })).insertId);
    const removeP = Number((await Database.setItem(playerId, { selfId: 1061, name: 'Healing Potion', amount: 2, enchant: 0, equipped: false, slot: 0 })).insertId);

    const makeLiveSession = async (id, accountId, name) => {
        const rows = await Database.fetchItems(id);
        const backpack = new Backpack({ id, paperdoll: {}, items: rows });
        return {
            accountId,
            packets: [],
            dataSendToMe(pkt) { this.packets.push(pkt); },
            actor: {
                fetchId: () => id, fetchName: () => name, fetchIsOnline: () => true,
                fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, isDead: () => false,
                fetchPrivateStoreType: () => 0, fetchRace: () => 0,
                backpack
            }
        };
    };

    const pSwap = await makeLiveSession(playerId, 'headless_swap_p', 'HeadlessSwapP');
    const bSwap = await makeLiveSession(botId, 'bot_swap_b', 'HeadlessSwapB');
    bSwap.partyCompanion = true;
    bSwap.followPlayerSession = pSwap;
    assert(BotTradeService.startBotTrade(bSwap, pSwap).ok);
    assert(BotTradeService.addItem(pSwap, ssP, 30).ok);
    assert(BotTradeService.addItem(pSwap, removeP, 2).ok);
    assert(BotTradeService.offerBotItem(bSwap, ssB, 50).ok);
    const swapCommit = await BotTradeService.commit(pSwap);
    assert(swapCommit.ok, `expected bidirectional same-selfId swap to succeed: ${swapCommit.reason}`);

    const pDbAfterSwap = (await Database.fetchItems(playerId)).filter((r) => Number(r.selfId) === 1835).reduce((s, r) => s + Number(r.amount), 0);
    const bDbAfterSwap = (await Database.fetchItems(botId)).filter((r) => Number(r.selfId) === 1835).reduce((s, r) => s + Number(r.amount), 0);
    assert.strictEqual(pDbAfterSwap, 120, 'player SQLite stack must be 100 - 30 + 50 = 120');
    assert.strictEqual(bDbAfterSwap, 30, 'bot SQLite stack must be 50 - 50 + 30 = 30 (no destruction)');
    assert.strictEqual(pSwap.actor.backpack.fetchItemFromSelfId(1835)?.fetchAmount(), 120, 'player memory stack must match SQLite');
    assert.strictEqual(bSwap.actor.backpack.fetchItemFromSelfId(1835)?.fetchAmount(), 30, 'bot memory stack must match SQLite');

    // Partial-stack bidirectional swap of same selfId
    const bSsRow2 = (await Database.fetchItems(botId)).find((r) => Number(r.selfId) === 1835);
    assert(BotTradeService.startBotTrade(bSwap, pSwap).ok);
    assert(BotTradeService.addItem(pSwap, ssP, 20).ok);
    assert(BotTradeService.offerBotItem(bSwap, bSsRow2.id, 10).ok);
    assert((await BotTradeService.commit(pSwap)).ok);
    assert.strictEqual((await Database.fetchItems(playerId)).find((r) => Number(r.selfId) === 1835).amount, 110);
    assert.strictEqual((await Database.fetchItems(botId)).find((r) => Number(r.selfId) === 1835).amount, 40);
    assert.strictEqual(pSwap.actor.backpack.fetchItemFromSelfId(1835).fetchAmount(), 110);
    assert.strictEqual(bSwap.actor.backpack.fetchItemFromSelfId(1835).fetchAmount(), 40);

    // ItemModel.bindInventory must remain active on remaining items after an item is removed
    let notifiedSelfId = null;
    pSwap.actor.backpack.onInventoryChange = (sid) => { notifiedSelfId = sid; };
    const revBefore = Number(pSwap.actor.backpack.inventoryRevision || 0);
    pSwap.actor.backpack.fetchItemRaw(keepP).setAmount(9);
    assert.strictEqual(Number(pSwap.actor.backpack.inventoryRevision), revBefore + 1, 'remaining item setAmount must still bump inventoryRevision');
    assert.strictEqual(notifiedSelfId, 1060, 'remaining item setAmount must still fire onInventoryChange');

    // MAX_INT32 stack overflow guard in Database.transferInventoryBetweenCharacters and expectedEnchant check
    const adenaP = Number((await Database.setItem(playerId, { selfId: 57, name: 'Adena', amount: 2000000000, enchant: 0, equipped: false, slot: 0 })).insertId);
    const adenaB = Number((await Database.setItem(botId, { selfId: 57, name: 'Adena', amount: 500000000, enchant: 0, equipped: false, slot: 0 })).insertId);
    await assert.rejects(
        Database.transferInventoryBetweenCharacters([
            { fromCharacterId: botId, toCharacterId: playerId, sourceItemId: adenaB, selfId: 57, amount: 500000000, stackable: true, name: 'Adena' }
        ]),
        /inventory_stack_overflow/
    );
    assert.strictEqual((await Database.fetchItems(playerId)).find((r) => Number(r.id) === adenaP).amount, 2000000000, 'overflowed Adena transfer must roll back');
    assert.strictEqual((await Database.fetchItems(botId)).find((r) => Number(r.id) === adenaB).amount, 500000000);

    await assert.rejects(
        Database.transferInventoryBetweenCharacters([
            { fromCharacterId: playerId, toCharacterId: botId, sourceItemId: playerItemId, selfId: 7001, amount: 1, stackable: true, expectedEnchant: 99 }
        ]),
        /inventory item changed/
    );

    // Non-integer amount (float) and self-transfer must be rejected strictly
    await assert.rejects(
        Database.transferInventoryBetweenCharacters([
            { fromCharacterId: playerId, toCharacterId: botId, sourceItemId: playerItemId, selfId: 7001, amount: 1.5, stackable: true }
        ]),
        /invalid inventory transfer/
    );
    await assert.rejects(
        Database.transferInventoryBetweenCharacters([
            { fromCharacterId: playerId, toCharacterId: playerId, sourceItemId: playerItemId, selfId: 7001, amount: 1, stackable: true }
        ]),
        /invalid inventory transfer/
    );

    await checkEnchantScrollTrade(playerId, botId);
    console.log('Bot trade database checks passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
