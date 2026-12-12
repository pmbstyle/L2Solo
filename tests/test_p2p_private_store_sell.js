'use strict';

const assert = require('assert');
const fs = require('fs');
const path = require('path');
const { DatabaseSync } = require('node:sqlite');
const isolated = require('./helpers/isolatedSocialDatabase')('p2p_private_store_sell', path.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);

const Actor = invoke('GameServer/Actor/Actor');
const BotLifeState = invoke('GameServer/Bot/Population/BotLifeState');
const BotManager = invoke('GameServer/Bot/BotManager');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const PrivateStore = invoke('GameServer/PrivateStore');
const PrivateStoreBuy = invoke('GameServer/Network/Request/PrivateStoreBuy');
const PrivateStoreLimits = invoke('GameServer/PrivateStoreLimits');
const Purchase = invoke('GameServer/Network/Request/Purchase');
const Select = invoke('GameServer/Actor/Generics/Select');
const ServerResponse = invoke('GameServer/Network/Response');
const TradeService = invoke('GameServer/Bot/TradeService');
const World = invoke('GameServer/World/World');

const ACTION_FAILED = ServerResponse.actionFailed();
const MAX_INT32 = 0x7fffffff;
const SHORT_SWORD = 1;
const STEM = 1864;
const VARNISH = 1865;
const SUEDE = 1866;
const ANIMAL_SKIN = 1867;
const THREAD = 1868;
const IRON_ORE = 1869;
const COAL = 1870;
const CHARCOAL = 1871;
const ANIMAL_BONE = 1872;
const SILVER_NUGGET = 1873;
const ORIHARUKON_ORE = 1874;
const STONE_OF_PURITY = 1875;

const ORIGIN = { locX: 83000, locY: 148000, locZ: -3400 };

function buildBuyPacket(merchantId, rows) {
    const buffer = Buffer.alloc(9 + rows.length * 12);
    buffer.writeUInt8(0x79, 0);
    buffer.writeInt32LE(merchantId, 1);
    buffer.writeInt32LE(rows.length, 5);
    rows.forEach(([objectId, amount, price], index) => {
        const offset = 9 + index * 12;
        buffer.writeInt32LE(objectId, offset);
        buffer.writeInt32LE(amount, offset + 4);
        buffer.writeInt32LE(price, offset + 8);
    });
    return buffer;
}

function buildPurchasePacket(listId, lines) {
    const buffer = Buffer.alloc(9 + lines.length * 8);
    buffer.writeUInt8(0x1f, 0);
    buffer.writeInt32LE(listId, 1);
    buffer.writeInt32LE(lines.length, 5);
    lines.forEach(([selfId, amount], index) => {
        buffer.writeInt32LE(selfId, 9 + index * 8);
        buffer.writeInt32LE(amount, 13 + index * 8);
    });
    return buffer;
}

function assertActionFailedOnly(sent, message) {
    assert.strictEqual(sent.length, 1, `${message}: expected exactly one packet, got ${sent.length}`);
    assert(Buffer.isBuffer(sent[0]) && sent[0].equals(ACTION_FAILED), `${message}: expected ActionFailed (0x25)`);
}

function assertNoActionFailed(sent, message) {
    assert.strictEqual(
        sent.some((packet) => Buffer.isBuffer(packet) && packet.equals(ACTION_FAILED)),
        false,
        `${message}: unexpected ActionFailed`
    );
}

async function waitForSelect() {
    for (let i = 0; i < 6; i += 1) {
        await new Promise((resolve) => setImmediate(resolve));
    }
}

async function createPlayer(account, name, items, optionsOverride = {}) {
    const { race = 0, classId = 0, expandTrade = 0, loc = ORIGIN } = optionsOverride;
    await Database.createAccount(account, 'pw');
    const id = Number((await Database.createCharacter(account, {
        name, race, classId, maxHp: 100, maxMp: 100, sex: 0, face: 0, hair: 0, hairColor: 0,
        locX: loc.locX, locY: loc.locY, locZ: loc.locZ
    })).insertId);
    for (const item of items) {
        const template = DataCache.items.find((entry) => Number(entry.selfId) === Number(item.selfId));
        await Database.setItem(id, {
            name: template?.template?.name || `Item ${item.selfId}`,
            enchant: 0,
            equipped: false,
            slot: template?.etc?.slot || 0,
            ...item
        });
    }
    if (expandTrade > 0) {
        await Database.setSkill({
            selfId: PrivateStoreLimits.EXPAND_TRADE,
            name: 'Expand Trade',
            passive: true,
            level: expandTrade
        }, id);
    }
    const row = (await Database.fetchCharacters(account))[0];
    const session = {
        accountId: account,
        sent: [],
        othersSent: [],
        socket: { write() {}, destroyed: false },
        fetchAccountId() { return this.accountId; },
        dataSendToMe(packet) { this.sent.push(packet); },
        dataSendToOthers(packet) { this.othersSent.push(packet); },
        dataSendToMeAndOthers(packet) { this.sent.push(packet); this.othersSent.push(packet); }
    };
    const classInfo = DataCache.classTemplates.find((entry) => Number(entry.classId) === classId)
        || DataCache.classTemplates[0];
    session.actor = new Actor(session, {
        ...row,
        ...utils.crushOb(classInfo),
        items: await Database.fetchItems(id),
        paperdoll: utils.tupleAlloc(16, {})
    });
    if (expandTrade > 0) {
        session.actor.skillset.fetchSkill = (skillId) => (
            Number(skillId) === PrivateStoreLimits.EXPAND_TRADE ? { fetchLevel: () => expandTrade } : null
        );
    }
    session.actor.setIsOnline(true);
    World.user.sessions.push(session);
    return { id, session };
}

async function sqlAmount(characterId, selfId) {
    const [row] = await Database.execute([
        'SELECT COALESCE(SUM(amount), 0) AS amount FROM items WHERE characterId = ? AND selfId = ?',
        [characterId, selfId]
    ]);
    return Number(row.amount);
}

function bagAmount(session, selfId) {
    return session.actor.backpack.fetchItems()
        .filter((item) => Number(item.fetchSelfId()) === Number(selfId))
        .reduce((sum, item) => sum + Number(item.fetchAmount()), 0);
}

function publishLiveSell(sellerSession, rows, { packageSale = false, title = 'WTS Mats' } = {}) {
    assert.strictEqual(PrivateStore.open(sellerSession, PrivateStore.SELL), true, 'open manage sell store');
    assert.strictEqual(PrivateStore.setTitle(sellerSession, PrivateStore.SELL, title), true, 'set sell store title');
    assert.strictEqual(PrivateStore.publishSell(sellerSession, packageSale, rows), true, 'publish live sell store');
    assert.strictEqual(sellerSession.actor.fetchPrivateStoreType(), PrivateStore.SELL);
    return sellerSession.actor.fetchPrivateStore();
}

async function selectSellerTwice(buyerSession, sellerActor) {
    buyerSession.sent = [];
    Select(buyerSession, buyerSession.actor, { id: sellerActor.fetchId() });
    await waitForSelect();
    assert.strictEqual(buyerSession.actor.fetchDestId(), sellerActor.fetchId(), 'first click must target seller');

    buyerSession.sent = [];
    Select(buyerSession, buyerSession.actor, { id: sellerActor.fetchId() });
    await waitForSelect();
}

async function runTests() {
    Database.init();
    DataCache.init();
    World.user = { sessions: [], revision: 0 };
    World.npc = { list: [] };
    World.items = [];
    BotManager.sessions = [];

    const seller = await createPlayer('headless_1', 'HeadlessSeller', [
        { selfId: 57, amount: 100 },
        { selfId: VARNISH, amount: 8 },
        { selfId: SUEDE, amount: 4 },
        { selfId: SHORT_SWORD, amount: 1, enchant: 7 },
        { selfId: THREAD, amount: 2 }
    ]);
    const buyer = await createPlayer('headless_2', 'HeadlessBuyer', [
        { selfId: 57, amount: 10000 }
    ]);
    const poorBuyer = await createPlayer('headless_3', 'HeadlessPoor', [
        { selfId: 57, amount: 22 }
    ]);
    const rivalBuyer = await createPlayer('headless_4', 'HeadlessRival', [
        { selfId: 57, amount: 5000 }
    ]);

    // 1. Live P2P Select -> PrivateStoreListSell (0x9b) -> RequestPrivateStoreBuy (0x79) partial & sell-out.
    {
        const varnishItem = seller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const suedeItem = seller.session.actor.backpack.fetchItemFromSelfId(SUEDE);
        const store = publishLiveSell(seller.session, [
            { objectId: varnishItem.fetchId(), count: 5, price: 11 },
            { objectId: suedeItem.fetchId(), count: 4, price: 25 }
        ], { packageSale: false, title: 'Fresh Mats' });

        // Stale NPC/Admin shop contexts must be cleared when opening a live private sell store.
        buyer.session.activeNpcShop = { listId: 11, itemIds: new Set([VARNISH]), prices: new Map([[VARNISH, 11]]) };
        buyer.session.activeAdminShop = { listId: 12, itemIds: new Set([VARNISH]) };
        buyer.session.activeNpcSellShop = { items: new Map() };

        await selectSellerTwice(buyer.session, seller.session.actor);

        assert.strictEqual(buyer.session.activeNpcShop, null, 'Select clears stale activeNpcShop');
        assert.strictEqual(buyer.session.activeAdminShop, null, 'Select clears stale activeAdminShop');
        assert.strictEqual(buyer.session.activeNpcSellShop, null, 'Select clears stale activeNpcSellShop');
        assert(buyer.session.activeMerchantTrade, 'Select sets activeMerchantTrade for live seller');
        assert.strictEqual(buyer.session.activeMerchantTrade.merchant, seller.session.actor);
        assert.strictEqual(buyer.session.activeMerchantTrade.store, store);
        assert.strictEqual(buyer.session.activeMerchantTrade.packageSale, false);
        assert.strictEqual(buyer.session.viewedPrivateStoreSeller, seller.session.actor);

        const msgPacket = buyer.session.sent.find((packet) => packet[0] === 0x9c);
        const listPacket = buyer.session.sent.find((packet) => packet[0] === 0x9b);
        assert(msgPacket, 'Select sends PrivateStoreMsg (0x9c)');
        assert(listPacket, 'Select sends PrivateStoreListSell (0x9b)');
        assert.strictEqual(listPacket.readInt32LE(1), seller.id, '0x9b carries seller objectId');
        assert.strictEqual(listPacket.readInt32LE(5), 0, '0x9b packageSale flag is 0');
        assert.strictEqual(listPacket.readInt32LE(13), 2, '0x9b lists both advertised rows');

        // NPC Purchase (0x1f) must NOT bypass PrivateStoreBuy (0x79) on a live player store.
        buyer.session.sent = [];
        await Purchase(buyer.session, buildPurchasePacket(0, [[VARNISH, 1]]));
        assertActionFailedOnly(buyer.session.sent, 'NPC Purchase (0x1f) blocked on live player sell store');
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), 0);
        assert.strictEqual(await sqlAmount(buyer.id, 57), 10000);

        // Partial purchase on lot 1 + full purchase on lot 2 in one 0x79 packet.
        buyer.session.sent = [];
        seller.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(seller.id, [
            [varnishItem.fetchId(), 2, 11],
            [suedeItem.fetchId(), 4, 25]
        ]));
        assertNoActionFailed(buyer.session.sent, 'valid live P2P multi-lot buy');
        assert(buyer.session.sent.some((packet) => packet[0] === 0x1b), 'buyer receives ItemsList (0x1b)');
        assert(buyer.session.sent.some((packet) => packet[0] === 0x04), 'buyer receives UserInfo (0x04)');
        assert(buyer.session.sent.some((packet) => packet[0] === 0x64), 'buyer receives SystemMessage (0x64)');
        assert(seller.session.sent.some((packet) => packet[0] === 0x1b), 'seller receives ItemsList (0x1b)');
        assert(seller.session.sent.some((packet) => packet[0] === 0x04), 'seller receives UserInfo (0x04)');
        assert(seller.session.sent.some((packet) => packet[0] === 0x64), 'seller receives SystemMessage (0x64)');

        const expectedSpent = 2 * 11 + 4 * 25;
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), 2);
        assert.strictEqual(await sqlAmount(buyer.id, SUEDE), 4);
        assert.strictEqual(await sqlAmount(buyer.id, 57), 10000 - expectedSpent);
        assert.strictEqual(bagAmount(buyer.session, VARNISH), 2);
        assert.strictEqual(bagAmount(buyer.session, SUEDE), 4);
        assert.strictEqual(bagAmount(buyer.session, 57), 10000 - expectedSpent);

        assert.strictEqual(await sqlAmount(seller.id, VARNISH), 6, 'seller keeps 3 listed + 3 unlisted Varnish');
        assert.strictEqual(await sqlAmount(seller.id, SUEDE), 0);
        assert.strictEqual(await sqlAmount(seller.id, 57), 100 + expectedSpent);
        assert.strictEqual(bagAmount(seller.session, VARNISH), 6);
        assert.strictEqual(bagAmount(seller.session, SUEDE), 0);
        assert.strictEqual(bagAmount(seller.session, 57), 100 + expectedSpent);

        assert.strictEqual(seller.session.actor.fetchPrivateStoreType(), 1, 'store stays open with remaining lot');
        assert.strictEqual(store.items.length, 1);
        assert.strictEqual(store.items[0].count, 3);

        // Buy remaining 3 Varnish -> store sells out and closes automatically.
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(seller.id, [
            [varnishItem.fetchId(), 3, 11]
        ]));
        assertNoActionFailed(buyer.session.sent, 'buying final lot succeeds');
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), 5);
        assert.strictEqual(await sqlAmount(seller.id, VARNISH), 3, 'seller keeps 3 unlisted Varnish');
        assert.strictEqual(seller.session.actor.fetchPrivateStoreType(), 0, 'sold-out live store closes');
        assert.strictEqual(store.items.length, 0);
        assert.strictEqual(buyer.session.activeMerchantTrade, null, 'viewer trade context cleared on sell-out');
        assert.strictEqual(buyer.session.viewedPrivateStoreSeller, null, 'viewedPrivateStoreSeller cleared on sell-out');
    }

    // 2. Enchanted non-stackable item preservation + 0-price giveaway lot + exact Adena spend.
    {
        const exactBuyer = await createPlayer('headless_5', 'HeadlessExact', [
            { selfId: 57, amount: 500 }
        ]);
        const swordItem = seller.session.actor.backpack.fetchItemFromSelfId(SHORT_SWORD);
        const threadItem = seller.session.actor.backpack.fetchItemFromSelfId(THREAD);
        publishLiveSell(seller.session, [
            { objectId: swordItem.fetchId(), count: 1, price: 500 },
            { objectId: threadItem.fetchId(), count: 2, price: 0 }
        ], { packageSale: false });

        await selectSellerTwice(exactBuyer.session, seller.session.actor);
        exactBuyer.session.sent = [];
        await PrivateStoreBuy(exactBuyer.session, buildBuyPacket(seller.id, [
            [swordItem.fetchId(), 1, 500],
            [threadItem.fetchId(), 2, 0]
        ]));
        assertNoActionFailed(exactBuyer.session.sent, 'enchanted gear + 0-price lot buy');
        const buyerSwords = (await Database.fetchItems(exactBuyer.id)).filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.strictEqual(buyerSwords.length, 1);
        assert.strictEqual(Number(buyerSwords[0].enchant), 7, 'SQLite preserves +7 enchant');
        assert.strictEqual(exactBuyer.session.actor.backpack.fetchItemFromSelfId(SHORT_SWORD).fetchEnchantLevel(), 7, 'backpack preserves +7 enchant');
        assert.strictEqual(await sqlAmount(exactBuyer.id, THREAD), 2);
        assert.strictEqual(await sqlAmount(exactBuyer.id, 57), 0);
        assert.strictEqual(bagAmount(exactBuyer.session, 57), 0);
        assert.strictEqual(seller.session.actor.fetchPrivateStoreType(), 0, 'store closed after sell-out');
    }

    // 3. Live P2P packageSale: true all-or-nothing atomicity and rollback checks.
    {
        const pkgSeller = await createPlayer('headless_6', 'HeadlessPkg', [
            { selfId: 57, amount: 50 },
            { selfId: VARNISH, amount: 2 },
            { selfId: SUEDE, amount: 3 }
        ]);
        const lot1 = pkgSeller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const lot2 = pkgSeller.session.actor.backpack.fetchItemFromSelfId(SUEDE);
        const pkgStore = publishLiveSell(pkgSeller.session, [
            { objectId: lot1.fetchId(), count: 2, price: 11 },
            { objectId: lot2.fetchId(), count: 3, price: 25 }
        ], { packageSale: true, title: 'Bundle Deal' });

        await selectSellerTwice(buyer.session, pkgSeller.session.actor);
        const pkgListPacket = buyer.session.sent.find((packet) => packet[0] === 0x9b);
        assert(pkgListPacket && pkgListPacket.readInt32LE(5) === 1, '0x9b exposes packageSale=1');
        assert.strictEqual(buyer.session.activeMerchantTrade.packageSale, true);

        const buyerAdenaStart = await sqlAmount(buyer.id, 57);
        const buyerVarnishStart = await sqlAmount(buyer.id, VARNISH);
        const buyerSuedeStart = await sqlAmount(buyer.id, SUEDE);

        const badPackageCases = [
            ['duplicate objectId', [[lot1.fetchId(), 2, 11], [lot1.fetchId(), 2, 11]]],
            ['missing second lot', [[lot1.fetchId(), 2, 11]]],
            ['partial quantity on lot 1', [[lot1.fetchId(), 1, 11], [lot2.fetchId(), 3, 25]]],
            ['wrong price on lot 2', [[lot1.fetchId(), 2, 11], [lot2.fetchId(), 3, 24]]]
        ];
        for (const [label, rows] of badPackageCases) {
            buyer.session.sent = [];
            await PrivateStoreBuy(buyer.session, buildBuyPacket(pkgSeller.id, rows));
            assertActionFailedOnly(buyer.session.sent, `live packageSale (${label})`);
            assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishStart);
            assert.strictEqual(await sqlAmount(buyer.id, SUEDE), buyerSuedeStart);
            assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaStart);
            assert.strictEqual(pkgStore.items.length, 2);
        }

        // Insufficient Adena upfront AND SQLite rollback behind stale backpack.
        await selectSellerTwice(poorBuyer.session, pkgSeller.session.actor);
        poorBuyer.session.sent = [];
        await PrivateStoreBuy(poorBuyer.session, buildBuyPacket(pkgSeller.id, [
            [lot1.fetchId(), 2, 11],
            [lot2.fetchId(), 3, 25]
        ]));
        assertActionFailedOnly(poorBuyer.session.sent, 'live packageSale upfront insufficient Adena');
        assert.strictEqual(await sqlAmount(poorBuyer.id, VARNISH), 0);
        assert.strictEqual(await sqlAmount(poorBuyer.id, 57), 22);

        const origFetchAdena = poorBuyer.session.actor.backpack.fetchTotalAdena;
        poorBuyer.session.actor.backpack.fetchTotalAdena = () => 1000;
        try {
            poorBuyer.session.sent = [];
            await PrivateStoreBuy(poorBuyer.session, buildBuyPacket(pkgSeller.id, [
                [lot1.fetchId(), 2, 11],
                [lot2.fetchId(), 3, 25]
            ]));
            assertActionFailedOnly(poorBuyer.session.sent, 'live packageSale SQLite rollback on insufficient Adena');
        } finally {
            poorBuyer.session.actor.backpack.fetchTotalAdena = origFetchAdena;
        }
        assert.strictEqual(await sqlAmount(poorBuyer.id, VARNISH), 0);
        assert.strictEqual(await sqlAmount(poorBuyer.id, SUEDE), 0);
        assert.strictEqual(await sqlAmount(poorBuyer.id, 57), 22);
        assert.strictEqual(pkgStore.items.length, 2);

        // SQLite trigger failure on seller Adena credit rolls back entire package atomically.
        const control = new DatabaseSync(isolated.world);
        control.exec(`CREATE TRIGGER fail_p2p_pkg_credit BEFORE UPDATE OF amount ON items
            WHEN NEW.characterId=${pkgSeller.id} AND NEW.selfId=57
            BEGIN SELECT RAISE(ABORT,'injected_p2p_credit_failure'); END`);
        try {
            buyer.session.sent = [];
            await PrivateStoreBuy(buyer.session, buildBuyPacket(pkgSeller.id, [
                [lot1.fetchId(), 2, 11],
                [lot2.fetchId(), 3, 25]
            ]));
            assertActionFailedOnly(buyer.session.sent, 'live packageSale SQLite credit failure rollback');
        } finally {
            control.exec('DROP TRIGGER fail_p2p_pkg_credit');
            control.close();
        }
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishStart);
        assert.strictEqual(await sqlAmount(buyer.id, SUEDE), buyerSuedeStart);
        assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaStart);
        assert.strictEqual(pkgStore.items.length, 2);

        // Complete distinct package purchase in reversed row order succeeds atomically.
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(pkgSeller.id, [
            [lot2.fetchId(), 3, 25],
            [lot1.fetchId(), 2, 11]
        ]));
        assertNoActionFailed(buyer.session.sent, 'live packageSale reversed-order complete buy');
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishStart + 2);
        assert.strictEqual(await sqlAmount(buyer.id, SUEDE), buyerSuedeStart + 3);
        assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaStart - 97);
        assert.strictEqual(await sqlAmount(pkgSeller.id, 57), 50 + 97);
        assert.strictEqual(pkgSeller.session.actor.fetchPrivateStoreType(), 0, 'package store closed');
    }

    // 4. Live P2P > 4 slots (6 slots on Dwarf + Expand Trade Lv 2, and 12 slots with Expand Trade Lv 8; 13 rejected).
    {
        const sixIds = [STEM, VARNISH, SUEDE, ANIMAL_SKIN, THREAD, IRON_ORE];
        const dwarf6 = await createPlayer('headless_7', 'HeadlessDwarf6',
            sixIds.map((selfId) => ({ selfId, amount: 2 })),
            { race: 4, classId: 53, expandTrade: 2 }
        );
        const sixRows = sixIds.map((selfId, idx) => ({
            objectId: dwarf6.session.actor.backpack.fetchItemFromSelfId(selfId).fetchId(),
            count: 2,
            price: 10 + idx
        }));
        publishLiveSell(dwarf6.session, sixRows, { packageSale: true, title: '6-Slot Dwarf' });
        await selectSellerTwice(rivalBuyer.session, dwarf6.session.actor);

        rivalBuyer.session.sent = [];
        await PrivateStoreBuy(rivalBuyer.session, buildBuyPacket(
            dwarf6.id,
            sixRows.map((row) => [row.objectId, row.count, row.price])
        ));
        assertNoActionFailed(rivalBuyer.session.sent, '6-slot dwarf package purchase must succeed');
        const expectedSixCost = sixRows.reduce((sum, row) => sum + row.count * row.price, 0);
        for (const selfId of sixIds) {
            assert.strictEqual(await sqlAmount(rivalBuyer.id, selfId), 2, `buyer received 6-slot item ${selfId}`);
        }
        assert.strictEqual(await sqlAmount(dwarf6.id, 57), expectedSixCost);
        assert.strictEqual(dwarf6.session.actor.fetchPrivateStoreType(), 0);

        const twelveIds = [
            STEM, VARNISH, SUEDE, ANIMAL_SKIN, THREAD, IRON_ORE,
            COAL, CHARCOAL, ANIMAL_BONE, SILVER_NUGGET, ORIHARUKON_ORE, STONE_OF_PURITY
        ];
        const dwarf12 = await createPlayer('headless_8', 'HeadlessDwarf12',
            twelveIds.map((selfId) => ({ selfId, amount: 1 })),
            { race: 4, classId: 53, expandTrade: 8 }
        );
        const twelveRows = twelveIds.map((selfId, idx) => ({
            objectId: dwarf12.session.actor.backpack.fetchItemFromSelfId(selfId).fetchId(),
            count: 1,
            price: 5 + idx
        }));
        publishLiveSell(dwarf12.session, twelveRows, { packageSale: false, title: '12-Slot Max' });
        await selectSellerTwice(rivalBuyer.session, dwarf12.session.actor);

        // 13 rows (> MAX_SELL_LIMIT) rejected upfront.
        rivalBuyer.session.sent = [];
        await PrivateStoreBuy(rivalBuyer.session, buildBuyPacket(
            dwarf12.id,
            [...twelveRows, twelveRows[0]].map((row) => [row.objectId, row.count, row.price])
        ));
        assertActionFailedOnly(rivalBuyer.session.sent, '13 rows (> MAX_SELL_LIMIT) must be rejected');

        rivalBuyer.session.sent = [];
        await PrivateStoreBuy(rivalBuyer.session, buildBuyPacket(
            dwarf12.id,
            twelveRows.map((row) => [row.objectId, row.count, row.price])
        ));
        assertNoActionFailed(rivalBuyer.session.sent, '12-slot max live private store buy succeeds');
        const expectedTwelveCost = twelveRows.reduce((sum, row) => sum + row.count * row.price, 0);
        assert.strictEqual(await sqlAmount(dwarf12.id, 57), expectedTwelveCost);
        assert.strictEqual(dwarf12.session.actor.fetchPrivateStoreType(), 0);
    }

    // 5. Security, distance, store-state, revision, static-merchant, capacity, weight & lifecycle guards.
    {
        const guardSeller = await createPlayer('headless_9', 'HeadlessGuard', [
            { selfId: 57, amount: 500 },
            { selfId: VARNISH, amount: 5 }
        ]);
        const varnishLot = guardSeller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const guardStore = publishLiveSell(guardSeller.session, [
            { objectId: varnishLot.fetchId(), count: 5, price: 20 }
        ], { packageSale: false });

        // Self-buy rejected.
        guardSeller.session.activeMerchantTrade = { merchant: guardSeller.session.actor, store: guardStore, revision: guardStore.revision };
        guardSeller.session.sent = [];
        await PrivateStoreBuy(guardSeller.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assertActionFailedOnly(guardSeller.session.sent, 'self-buy must be rejected');
        guardSeller.session.activeMerchantTrade = null;

        await selectSellerTwice(buyer.session, guardSeller.session.actor);

        // Out-of-range (> 300 units) rejected.
        buyer.session.actor.setLocXYZ({ locX: ORIGIN.locX + 350, locY: ORIGIN.locY, locZ: ORIGIN.locZ });
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assertActionFailedOnly(buyer.session.sent, 'out-of-range live purchase rejected');
        buyer.session.actor.setLocXYZ({ ...ORIGIN });

        // Price mismatch / excess count rejected.
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 19]]));
        assertActionFailedOnly(buyer.session.sent, 'price mismatch rejected');

        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 6, 20]]));
        assertActionFailedOnly(buyer.session.sent, 'excess count rejected');

        // Seller closes store -> rejected.
        PrivateStore.quit(guardSeller.session, PrivateStore.SELL);
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assertActionFailedOnly(buyer.session.sent, 'closed live store rejected');

        // Seller republishes store -> stale revision in buyer's old trade window rejected.
        publishLiveSell(guardSeller.session, [
            { objectId: varnishLot.fetchId(), count: 5, price: 20 }
        ], { packageSale: false });
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assertActionFailedOnly(buyer.session.sent, 'stale revision after republish rejected');

        // Static bot merchant (no afkTrade, no kind='player') rejected on 0x79.
        const savedTrade = buyer.session.activeMerchantTrade;
        buyer.session.activeMerchantTrade = {
            merchant: { fetchId: () => 555555 },
            store: { storeType: 1, items: [{ objectId: 600000001, selfId: VARNISH, count: 5, price: 20 }] }
        };
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(555555, [[600000001, 1, 20]]));
        assertActionFailedOnly(buyer.session.sent, 'static bot merchant rejected on 0x79');
        buyer.session.activeMerchantTrade = savedTrade;

        // Capacity check: buyer with 80/80 slots cannot receive a new item when Adena stays > 0,
        // but succeeds when spending ALL Adena frees 1 slot.
        const fullItems = [{ selfId: 57, amount: 20 }];
        for (let slot = 0; slot < 79; slot += 1) fullItems.push({ selfId: SHORT_SWORD, amount: 1 });
        const fullBuyer = await createPlayer('headless_10', 'HeadlessFull', fullItems);
        fullBuyer.session.actor.fetchMaxLoad = () => 10000000;
        await selectSellerTwice(fullBuyer.session, guardSeller.session.actor);

        // Give buyer 40 Adena first so spending 20 keeps Adena row (0 freed slots -> 81/80 rejected).
        const fullBuyerAdena = fullBuyer.session.actor.backpack.fetchItemFromSelfId(57);
        await Database.updateItemAmount(fullBuyer.id, fullBuyerAdena.fetchId(), 40);
        fullBuyerAdena.setAmount(40);
        fullBuyer.session.sent = [];
        await PrivateStoreBuy(fullBuyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assertActionFailedOnly(fullBuyer.session.sent, 'full inventory (81/80) rejected');
        assert.strictEqual(await sqlAmount(fullBuyer.id, VARNISH), 0);

        // Now reduce buyer Adena to exact 20 -> spending all 20 frees 1 Adena slot -> 80/80 allowed!
        await Database.updateItemAmount(fullBuyer.id, fullBuyerAdena.fetchId(), 20);
        fullBuyerAdena.setAmount(20);
        fullBuyer.session.sent = [];
        await PrivateStoreBuy(fullBuyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assertNoActionFailed(fullBuyer.session.sent, 'exact Adena spend freeing 1 slot fits 80/80');
        assert.strictEqual(await sqlAmount(fullBuyer.id, VARNISH), 1);
        assert.strictEqual(await sqlAmount(fullBuyer.id, 57), 0);

        // Weight check: buyer whose maxLoad cannot hold added mass is rejected.
        await selectSellerTwice(buyer.session, guardSeller.session.actor);
        const origMaxLoad = buyer.session.actor.fetchMaxLoad;
        buyer.session.actor.fetchMaxLoad = () => 1;
        try {
            buyer.session.sent = [];
            await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
            assertActionFailedOnly(buyer.session.sent, 'overweight live purchase rejected');
        } finally {
            buyer.session.actor.fetchMaxLoad = origMaxLoad;
        }

        // Character leaving / destroyed socket aborts silently without ActionFailed.
        buyer.session.characterLeaving = true;
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(guardSeller.id, [[varnishLot.fetchId(), 1, 20]]));
        assert.deepStrictEqual(buyer.session.sent, [], 'characterLeaving aborts without ActionFailed');
        buyer.session.characterLeaving = false;

        PrivateStore.quit(guardSeller.session, PrivateStore.SELL);
    }

    // 6. Concurrency race: seller holds 10 Varnish, lists ONLY 5 -> two concurrent buyers cannot oversell.
    {
        const raceSeller = await createPlayer('headless_11', 'HeadlessRace', [
            { selfId: VARNISH, amount: 10 }
        ]);
        const raceLot = raceSeller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        publishLiveSell(raceSeller.session, [
            { objectId: raceLot.fetchId(), count: 5, price: 30 }
        ], { packageSale: false });

        await selectSellerTwice(buyer.session, raceSeller.session.actor);
        await selectSellerTwice(rivalBuyer.session, raceSeller.session.actor);
        const buyerVarnishBefore = await sqlAmount(buyer.id, VARNISH);
        const rivalVarnishBefore = await sqlAmount(rivalBuyer.id, VARNISH);

        buyer.session.sent = [];
        rivalBuyer.session.sent = [];
        await Promise.all([
            PrivateStoreBuy(buyer.session, buildBuyPacket(raceSeller.id, [[raceLot.fetchId(), 5, 30]])),
            PrivateStoreBuy(rivalBuyer.session, buildBuyPacket(raceSeller.id, [[raceLot.fetchId(), 5, 30]]))
        ]);

        const buyerDelta = (await sqlAmount(buyer.id, VARNISH)) - buyerVarnishBefore;
        const rivalDelta = (await sqlAmount(rivalBuyer.id, VARNISH)) - rivalVarnishBefore;
        assert.strictEqual(buyerDelta + rivalDelta, 5, 'concurrent buyers must buy exactly the 5 listed items');
        assert.strictEqual(await sqlAmount(raceSeller.id, VARNISH), 5, 'unlisted 5 Varnish must never be oversold');
        assert.strictEqual(await sqlAmount(raceSeller.id, 57), 150, 'seller receives payment once');
        assert.strictEqual(raceSeller.session.actor.fetchPrivateStoreType(), 0, 'store closes after single winner');
        const failedBuyers = [buyer.session.sent, rivalBuyer.session.sent].filter((sent) => (
            sent.some((packet) => Buffer.isBuffer(packet) && packet.equals(ACTION_FAILED))
        ));
        assert.strictEqual(failedBuyers.length, 1, 'loser of concurrency race receives ActionFailed');
    }

    // 7. Non-merchant bot with live player-kind sell store (Select bot branch -> 0x79).
    {
        const botSeller = await createPlayer('headless_12', 'HeadlessBotSel', [
            { selfId: COAL, amount: 3 }
        ]);
        botSeller.session.plan = 'hunting';
        BotManager.sessions.push(botSeller.session);
        const coalLot = botSeller.session.actor.backpack.fetchItemFromSelfId(COAL);
        publishLiveSell(botSeller.session, [
            { objectId: coalLot.fetchId(), count: 3, price: 15 }
        ], { packageSale: false, title: 'Bot Live WTS' });

        buyer.session.activeNpcShop = { listId: 99, itemIds: new Set([COAL]), prices: new Map([[COAL, 15]]) };
        await selectSellerTwice(buyer.session, botSeller.session.actor);
        assert.strictEqual(buyer.session.activeNpcShop, null, 'bot live sell Select clears stale activeNpcShop');
        assert.strictEqual(buyer.session.activeMerchantTrade?.merchant, botSeller.session.actor);
        assert(buyer.session.sent.some((packet) => packet[0] === 0x9b), 'bot live sell Select sends 0x9b');

        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(botSeller.id, [[coalLot.fetchId(), 3, 15]]));
        assertNoActionFailed(buyer.session.sent, 'buying from non-merchant bot live sell store succeeds');
        assert.strictEqual(await sqlAmount(buyer.id, COAL), 3);
        assert.strictEqual(await sqlAmount(botSeller.id, 57), 45);
        assert.strictEqual(botSeller.session.actor.fetchPrivateStoreType(), 0);
    }

    // 8. Seller Adena Int32 (0x7fffffff) boundary: exact cap succeeds, +1 rolls back completely, 0-price still succeeds.
    {
        const richSeller = await createPlayer('headless_13', 'HeadlessRich', [
            { selfId: 57, amount: MAX_INT32 - 10 },
            { selfId: VARNISH, amount: 2 },
            { selfId: THREAD, amount: 1 }
        ]);
        const richVarnish = richSeller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const richThread = richSeller.session.actor.backpack.fetchItemFromSelfId(THREAD);
        const richStore = publishLiveSell(richSeller.session, [
            { objectId: richVarnish.fetchId(), count: 2, price: 10 },
            { objectId: richThread.fetchId(), count: 1, price: 0 }
        ], { packageSale: false });

        await selectSellerTwice(buyer.session, richSeller.session.actor);
        const buyerVarnishBefore = await sqlAmount(buyer.id, VARNISH);
        const buyerAdenaBefore = await sqlAmount(buyer.id, 57);

        // 2x 10 = 20 pushes seller to 0x7fffffff + 10 -> rejected & rolled back completely.
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(richSeller.id, [
            [richVarnish.fetchId(), 2, 10]
        ]));
        assertActionFailedOnly(buyer.session.sent, 'seller Adena above 0x7fffffff rejected');
        assert.strictEqual(await sqlAmount(richSeller.id, 57), MAX_INT32 - 10);
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishBefore);
        assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaBefore);
        assert.strictEqual(richStore.items.find((line) => line.objectId === richVarnish.fetchId()).count, 2);

        // 1x 10 = 10 lands seller at exact 0x7fffffff -> succeeds.
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(richSeller.id, [
            [richVarnish.fetchId(), 1, 10]
        ]));
        assertNoActionFailed(buyer.session.sent, 'seller Adena reaching exact 0x7fffffff succeeds');
        assert.strictEqual(await sqlAmount(richSeller.id, 57), MAX_INT32);
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishBefore + 1);
        assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaBefore - 10);

        // Next 1x 10 pushes seller to 0x7fffffff + 10 -> rejected & rolled back.
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(richSeller.id, [
            [richVarnish.fetchId(), 1, 10]
        ]));
        assertActionFailedOnly(buyer.session.sent, 'seller Adena at 0x7fffffff + 10 rejected');
        assert.strictEqual(await sqlAmount(richSeller.id, 57), MAX_INT32);
        assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishBefore + 1);

        // Free 0-price lot still succeeds when seller is already at 0x7fffffff Adena.
        const buyerThreadBefore = await sqlAmount(buyer.id, THREAD);
        buyer.session.sent = [];
        await PrivateStoreBuy(buyer.session, buildBuyPacket(richSeller.id, [
            [richThread.fetchId(), 1, 0]
        ]));
        assertNoActionFailed(buyer.session.sent, '0-price lot succeeds even at seller 0x7fffffff Adena');
        assert.strictEqual(await sqlAmount(buyer.id, THREAD), buyerThreadBefore + 1);
        assert.strictEqual(await sqlAmount(richSeller.id, 57), MAX_INT32);
        PrivateStore.quit(richSeller.session, PrivateStore.SELL);
    }

    // 9. Buyer stackable Int32 (0x7fffffff) cap (private_store_stack_full).
    {
        const stackSeller = await createPlayer('headless_14', 'HeadlessStackS', [
            { selfId: VARNISH, amount: 2 }
        ]);
        const stackBuyer = await createPlayer('headless_15', 'HeadlessStackB', [
            { selfId: 57, amount: 1000 },
            { selfId: VARNISH, amount: MAX_INT32 - 1 }
        ]);
        stackBuyer.session.actor.fetchMaxLoad = () => Number.MAX_SAFE_INTEGER;
        const lot = stackSeller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const store = publishLiveSell(stackSeller.session, [
            { objectId: lot.fetchId(), count: 2, price: 10 }
        ], { packageSale: false });

        await selectSellerTwice(stackBuyer.session, stackSeller.session.actor);

        // (0x7fffffff - 1) + 2 > 0x7fffffff -> rejected & rolled back.
        stackBuyer.session.sent = [];
        await PrivateStoreBuy(stackBuyer.session, buildBuyPacket(stackSeller.id, [
            [lot.fetchId(), 2, 10]
        ]));
        assertActionFailedOnly(stackBuyer.session.sent, 'buyer stackable overflow above 0x7fffffff rejected');
        assert.strictEqual(await sqlAmount(stackBuyer.id, VARNISH), MAX_INT32 - 1);
        assert.strictEqual(await sqlAmount(stackBuyer.id, 57), 1000);
        assert.strictEqual(store.items[0].count, 2);

        // (0x7fffffff - 1) + 1 === 0x7fffffff -> succeeds.
        stackBuyer.session.sent = [];
        await PrivateStoreBuy(stackBuyer.session, buildBuyPacket(stackSeller.id, [
            [lot.fetchId(), 1, 10]
        ]));
        assertNoActionFailed(stackBuyer.session.sent, 'buyer stackable hitting exact 0x7fffffff succeeds');
        assert.strictEqual(await sqlAmount(stackBuyer.id, VARNISH), MAX_INT32);
        assert.strictEqual(await sqlAmount(stackBuyer.id, 57), 990);
        PrivateStore.quit(stackSeller.session, PrivateStore.SELL);
    }

    // 10. petData preservation & non-mergeability (both directions).
    {
        const petSeller = await createPlayer('headless_16', 'HeadlessPetS', [
            { selfId: VARNISH, amount: 1, petData: '{"pet":"alpha"}' },
            { selfId: VARNISH, amount: 2 },
            { selfId: SHORT_SWORD, amount: 1, petData: '{"pet":"wolf"}' }
        ]);
        const petBuyer = await createPlayer('headless_17', 'HeadlessPetB', [
            { selfId: 57, amount: 1000 },
            { selfId: VARNISH, amount: 1, petData: '{"pet":"existing"}' },
            { selfId: VARNISH, amount: 3 }
        ]);
        const sellerDbItems = await Database.fetchItems(petSeller.id);
        const sellerPetVarnish = sellerDbItems.find((row) => Number(row.selfId) === VARNISH && row.petData);
        const sellerPlainVarnish = sellerDbItems.find((row) => Number(row.selfId) === VARNISH && !row.petData);
        const sellerPetSword = sellerDbItems.find((row) => Number(row.selfId) === SHORT_SWORD);
        publishLiveSell(petSeller.session, [
            { objectId: Number(sellerPetVarnish.id), count: 1, price: 10 },
            { objectId: Number(sellerPlainVarnish.id), count: 2, price: 10 },
            { objectId: Number(sellerPetSword.id), count: 1, price: 10 }
        ], { packageSale: true });

        await selectSellerTwice(petBuyer.session, petSeller.session.actor);
        petBuyer.session.sent = [];
        await PrivateStoreBuy(petBuyer.session, buildBuyPacket(petSeller.id, [
            [Number(sellerPetVarnish.id), 1, 10],
            [Number(sellerPlainVarnish.id), 2, 10],
            [Number(sellerPetSword.id), 1, 10]
        ]));
        assertNoActionFailed(petBuyer.session.sent, 'petData multi-lot purchase succeeds');

        const buyerRows = await Database.fetchItems(petBuyer.id);
        const buyerVarnishRows = buyerRows.filter((row) => Number(row.selfId) === VARNISH);
        assert.strictEqual(buyerVarnishRows.length, 3, 'petData items never merge into plain stacks or each other');
        assert.strictEqual(Number(buyerVarnishRows.find((row) => row.petData === '{"pet":"existing"}').amount), 1);
        assert.strictEqual(Number(buyerVarnishRows.find((row) => row.petData === '{"pet":"alpha"}').amount), 1);
        assert.strictEqual(Number(buyerVarnishRows.find((row) => !row.petData).amount), 5);
        const buyerPetSword = buyerRows.find((row) => Number(row.selfId) === SHORT_SWORD);
        assert.strictEqual(buyerPetSword?.petData, '{"pet":"wolf"}', 'non-stackable petData preserved');
    }

    // 11. Concurrent Bot (TradeService.buyFromStore) vs Live Player (PrivateStoreBuy) race on same live seller.
    {
        const mixedSeller = await createPlayer('headless_18', 'HeadlessMixS', [
            { selfId: VARNISH, amount: 10 }
        ]);
        const botBuyer = await createPlayer('bot_headless_1', 'HeadlessBotBuy', [
            { selfId: 57, amount: 5000 }
        ]);
        botBuyer.session.botSession = true;
        botBuyer.session.coldLifeState = {
            characterId: botBuyer.id,
            phase: 'hot',
            accountName: botBuyer.session.accountId,
            name: botBuyer.session.actor.fetchName(),
            activity: 'shopping',
            level: 30,
            adena: 5000,
            inventory: BotLifeState.inventorySummaryFromItems(await Database.fetchItems(botBuyer.id)),
            stats: { classId: 0, money: [77000, 1e-5, 1000, 0, 4e-5, 1000000, VARNISH] }
        };
        const lot = mixedSeller.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const mixedStore = publishLiveSell(mixedSeller.session, [
            { objectId: lot.fetchId(), count: 5, price: 10 }
        ], { packageSale: false });

        await selectSellerTwice(buyer.session, mixedSeller.session.actor);
        const humanVarnishBefore = await sqlAmount(buyer.id, VARNISH);
        const botVarnishBefore = await sqlAmount(botBuyer.id, VARNISH);
        buyer.session.sent = [];

        const [botOutcome] = await Promise.allSettled([
            TradeService.buyFromStore(botBuyer.session.actor, mixedStore, VARNISH, 5, {
                objectId: lot.fetchId(),
                expectedUnitPrice: 10,
                funding: { itemId: VARNISH }
            }),
            PrivateStoreBuy(buyer.session, buildBuyPacket(mixedSeller.id, [[lot.fetchId(), 5, 10]]))
        ]);

        const humanDelta = (await sqlAmount(buyer.id, VARNISH)) - humanVarnishBefore;
        const botDelta = (await sqlAmount(botBuyer.id, VARNISH)) - botVarnishBefore;
        assert.strictEqual(humanDelta + botDelta, 5, 'bot vs player race must sell exactly the 5 listed items');
        assert.strictEqual(await sqlAmount(mixedSeller.id, VARNISH), 5, 'seller retains 5 unlisted Varnish');
        assert.strictEqual(await sqlAmount(mixedSeller.id, 57), 50, 'seller paid once');
        assert.strictEqual(mixedSeller.session.actor.fetchPrivateStoreType(), 0, 'store closed after race');
        if (botOutcome.status === 'fulfilled') {
            assert.strictEqual(botDelta, 5);
            assert.strictEqual(humanDelta, 0);
            assertActionFailedOnly(buyer.session.sent, 'human loser in bot-vs-player race receives ActionFailed');
        } else {
            assert.strictEqual(botDelta, 0);
            assert.strictEqual(humanDelta, 5);
            assertNoActionFailed(buyer.session.sent, 'human winner in bot-vs-player race succeeds');
        }
    }

    // 12. Mid-await mutations inside Database.buyItemsFromLivePrivateStore + enchant mismatch + seated buyer guards.
    {
        const raceSeller2 = await createPlayer('headless_19', 'HeadlessAwaitS', [
            { selfId: SHORT_SWORD, amount: 1, enchant: 3 },
            { selfId: VARNISH, amount: 5 }
        ]);
        const swordLot = raceSeller2.session.actor.backpack.fetchItemFromSelfId(SHORT_SWORD);
        const varnishLot = raceSeller2.session.actor.backpack.fetchItemFromSelfId(VARNISH);
        const awaitStore = publishLiveSell(raceSeller2.session, [
            { objectId: swordLot.fetchId(), count: 1, price: 100 },
            { objectId: varnishLot.fetchId(), count: 5, price: 20 }
        ], { packageSale: false });

        await selectSellerTwice(buyer.session, raceSeller2.session.actor);

        // Seated buyers (any privateStoreType !== 0) rejected upfront with zero transfer.
        for (const storeType of [1, 2, 3, 5]) {
            buyer.session.actor.setPrivateStoreType(storeType);
            buyer.session.sent = [];
            await PrivateStoreBuy(buyer.session, buildBuyPacket(raceSeller2.id, [[varnishLot.fetchId(), 1, 20]]));
            assertActionFailedOnly(buyer.session.sent, `seated buyer storeType=${storeType} rejected upfront`);
        }
        buyer.session.actor.setPrivateStoreType(0);

        const buyerAdenaFrozen = await sqlAmount(buyer.id, 57);
        const buyerVarnishFrozen = await sqlAmount(buyer.id, VARNISH);
        const nativeBatchBuy = Database.buyItemsFromLivePrivateStore;
        const runMidAwaitMutation = async (label, mutate, restore, rows = [[varnishLot.fetchId(), 1, 20]]) => {
            Database.buyItemsFromLivePrivateStore = (id, details) => {
                mutate();
                return nativeBatchBuy(id, details);
            };
            try {
                buyer.session.sent = [];
                await PrivateStoreBuy(buyer.session, buildBuyPacket(raceSeller2.id, rows));
                assertActionFailedOnly(buyer.session.sent, `mid-await ${label} rejected`);
            } finally {
                Database.buyItemsFromLivePrivateStore = nativeBatchBuy;
                restore();
            }
            assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaFrozen, `mid-await ${label} preserves buyer Adena`);
            assert.strictEqual(await sqlAmount(buyer.id, VARNISH), buyerVarnishFrozen, `mid-await ${label} preserves buyer Varnish`);
        };

        await runMidAwaitMutation(
            'seller closes store',
            () => { raceSeller2.session.actor.setPrivateStoreType(0); },
            () => { raceSeller2.session.actor.setPrivateStoreType(1); }
        );
        await runMidAwaitMutation(
            'seller republishes (revision bump)',
            () => { awaitStore.revision += 1; },
            () => { awaitStore.revision -= 1; }
        );
        const origSellerDead = raceSeller2.session.actor.isDead;
        await runMidAwaitMutation(
            'seller dies',
            () => { raceSeller2.session.actor.isDead = () => true; },
            () => { raceSeller2.session.actor.isDead = origSellerDead; }
        );
        await runMidAwaitMutation(
            'seller disconnects',
            () => { World.user.sessions = World.user.sessions.filter((s) => s !== raceSeller2.session); },
            () => { World.user.sessions.push(raceSeller2.session); }
        );
        await runMidAwaitMutation(
            'seller moves out of range',
            () => { raceSeller2.session.actor.setLocXYZ({ locX: ORIGIN.locX + 500, locY: ORIGIN.locY, locZ: ORIGIN.locZ }); },
            () => { raceSeller2.session.actor.setLocXYZ({ ...ORIGIN }); }
        );
        const origBuyerMaxLoad = buyer.session.actor.fetchMaxLoad;
        await runMidAwaitMutation(
            'buyer weight buff expires (maxLoad evaluated in tx)',
            () => { buyer.session.actor.fetchMaxLoad = () => 1; },
            () => { buyer.session.actor.fetchMaxLoad = origBuyerMaxLoad; }
        );
        await runMidAwaitMutation(
            'buyer opens private store mid-await',
            () => { buyer.session.actor.setPrivateStoreType(1); },
            () => { buyer.session.actor.setPrivateStoreType(0); }
        );

        // Listed enchant mismatch in backpack AND in SQLite both rejected with zero transfer.
        const origEnchantFetch = swordLot.fetchEnchantLevel;
        swordLot.fetchEnchantLevel = () => 9;
        try {
            buyer.session.sent = [];
            await PrivateStoreBuy(buyer.session, buildBuyPacket(raceSeller2.id, [[swordLot.fetchId(), 1, 100]]));
            assertActionFailedOnly(buyer.session.sent, 'live backpack enchant mismatch rejected');
        } finally {
            swordLot.fetchEnchantLevel = origEnchantFetch;
        }
        await Database.execute(['UPDATE items SET enchant = 9 WHERE id = ?', [swordLot.fetchId()]]);
        try {
            buyer.session.sent = [];
            await PrivateStoreBuy(buyer.session, buildBuyPacket(raceSeller2.id, [[swordLot.fetchId(), 1, 100]]));
            assertActionFailedOnly(buyer.session.sent, 'SQLite enchant mismatch rejected');
        } finally {
            await Database.execute(['UPDATE items SET enchant = 3 WHERE id = ?', [swordLot.fetchId()]]);
        }
        assert.strictEqual(await sqlAmount(buyer.id, 57), buyerAdenaFrozen);
        assert.strictEqual(await sqlAmount(raceSeller2.id, SHORT_SWORD), 1);

        PrivateStore.quit(raceSeller2.session, PrivateStore.SELL);
    }

    await Database.close();
    const history = new DatabaseSync(isolated.history, { readOnly: true });
    try {
        const trades = history.prepare("SELECT * FROM market_trades WHERE sourceType = 'private_store'").all();
        assert(trades.length >= 25, `expected durable market_trades entries for committed P2P buys, got ${trades.length}`);
    } finally {
        history.close();
    }
}

async function main() {
    try {
        await runTests();
    } finally {
        BotManager.sessions = [];
        try { await Database.close(); } catch { /* cleanup only */ }
        fs.rmSync(isolated.directory, { recursive: true, force: true });
    }
    console.log('Live P2P PrivateStoreBuy (0x79) checks passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
