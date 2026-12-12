'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('trade-service-atomicity');
require('../src/Global');
fixture.assertConfigured(options.default);

const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Backpack = invoke('GameServer/Actor/Backpack');
const TradeService = invoke('GameServer/Bot/TradeService');
const InventoryLimits = require('../src/GameServer/Inventory/InventoryLimits');
const Native = require('./helpers/nativeMarketFixture');

DataCache.init();

const MAX_INT32 = 0x7fffffff;
const SHORT_SWORD = 1;
const RING = 881;
const VARNISH = 1864;
const SUEDE = 1865;

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function createActor(id, name, account, seedItems = []) {
    await Native.character(Database, id, name, account);
    for (const entry of seedItems) {
        if (entry.selfId === 57) {
            await Database.setItem(id, { selfId: 57, name: 'Adena', amount: entry.amount, equipped: false, slot: 0 });
        } else {
            const template = DataCache.items.find((item) => Number(item.selfId) === Number(entry.selfId));
            await Database.setItemInstances(id, {
                selfId: entry.selfId,
                name: template.template.name,
                amount: entry.amount,
                enchant: entry.enchant ?? 0,
                equipped: false,
                slot: template.etc?.slot ?? 0
            });
        }
    }
    const backpack = new Backpack({
        id,
        items: await Database.fetchItems(id),
        paperdoll: utils.tupleAlloc(16, {})
    });
    return { fetchId: () => id, fetchName: () => name, backpack };
}

async function main() {
    Database.init();
    const originalDb = {
        updateItemAmount: Database.updateItemAmount,
        deleteItem: Database.deleteItem
    };
    try {
        // 1. Buying qty > 1 of a non-stackable weapon creates distinct DB rows and distinct Backpack instances.
        const swordBuyer = await createActor(9501, 'headless_char1', 'headless_1', [
            { selfId: 57, amount: 1500 }
        ]);
        const swordStore = { storeType: 1, items: [{ selfId: SHORT_SWORD, price: 250, count: 5 }] };
        const boughtSwords = await TradeService.buyFromStore(swordBuyer, swordStore, SHORT_SWORD, 3);
        assert.equal(boughtSwords.qty, 3);
        assert.equal(boughtSwords.totalAdena, 750);
        assert.equal(swordStore.items[0].count, 2);

        const bagSwords = swordBuyer.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === SHORT_SWORD);
        const dbRowsAfterBuy = await Database.fetchItems(9501);
        const dbSwords = dbRowsAfterBuy.filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.equal(bagSwords.length, 3, 'buying 3 non-stackable weapons must add 3 separate Backpack instances');
        assert.equal(new Set(bagSwords.map((entry) => Number(entry.fetchId()))).size, 3, 'each weapon must have a unique objectId');
        assert(bagSwords.every((entry) => entry.fetchAmount() === 1 && !entry.fetchStackable()), 'each weapon instance must have amount 1');
        assert.equal(dbSwords.length, 3, 'SQLite must store 3 separate rows for 3 non-stackable weapons');
        assert(dbSwords.every((row) => Number(row.amount) === 1), 'every non-stackable SQLite row must have amount = 1');
        assert.deepEqual(
            bagSwords.map((entry) => Number(entry.fetchId())).sort((a, b) => a - b),
            dbSwords.map((row) => Number(row.id)).sort((a, b) => a - b),
            'in-memory objectIds must match SQLite row ids'
        );
        assert.equal(swordBuyer.backpack.fetchTotalAdena(), 750);
        assert.equal(Native.amount(dbRowsAfterBuy, 57), 750);

        // Buying 1 more of the same non-stackable weapon creates a 4th distinct row instead of stacking.
        await TradeService.buyFromStore(swordBuyer, swordStore, SHORT_SWORD, 1);
        const bagSwordsFour = swordBuyer.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === SHORT_SWORD);
        const dbSwordsFour = (await Database.fetchItems(9501)).filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.equal(bagSwordsFour.length, 4);
        assert.equal(new Set(bagSwordsFour.map((entry) => Number(entry.fetchId()))).size, 4);
        assert.equal(dbSwordsFour.length, 4);
        assert(dbSwordsFour.every((row) => Number(row.amount) === 1));

        // 2. Non-stackable capacity guard & atomic multi-row rollback on DB failure (including full-wallet refund).
        const capStore = { storeType: 1, items: [{ selfId: SHORT_SWORD, price: 1, count: InventoryLimits.MAX_CAPACITY + 5 }] };
        await assert.rejects(
            TradeService.buyFromStore(swordBuyer, capStore, SHORT_SWORD, InventoryLimits.MAX_CAPACITY + 1),
            /Inventory capacity exceeded/
        );
        assert.equal(capStore.items[0].count, InventoryLimits.MAX_CAPACITY + 5, 'capacity rejection must not consume store stock');
        assert.equal(swordBuyer.backpack.fetchTotalAdena(), 500, 'capacity rejection must not charge Adena');

        const rollbackBuyer = await createActor(9502, 'headless_char2', 'headless_2', [
            { selfId: 57, amount: 300 }
        ]);
        const rollbackStore = { storeType: 1, items: [{ selfId: SHORT_SWORD, price: 100, count: 3 }] };
        await Database.execute([`CREATE TRIGGER fail_second_trade_sword BEFORE INSERT ON items
            WHEN NEW.characterId = 9502 AND NEW.selfId = ${SHORT_SWORD}
                AND (SELECT COUNT(*) FROM items WHERE characterId = 9502 AND selfId = ${SHORT_SWORD}) >= 1
            BEGIN SELECT RAISE(ABORT, 'forced_second_instance_failure'); END`]);
        try {
            await assert.rejects(
                TradeService.buyFromStore(rollbackBuyer, rollbackStore, SHORT_SWORD, 3),
                /forced_second_instance_failure/
            );
        } finally {
            await Database.execute(['DROP TRIGGER fail_second_trade_sword']);
        }
        assert.equal(rollbackStore.items[0].count, 3, 'failed multi-instance buy must restore store count');
        assert.equal(rollbackBuyer.backpack.fetchTotalAdena(), 300, 'full-wallet Adena must be refunded in memory');
        assert.equal(Native.amount(await Database.fetchItems(9502), 57), 300, 'full-wallet Adena must be refunded in SQLite');
        assert.equal((await Database.fetchItems(9502)).filter((row) => Number(row.selfId) === SHORT_SWORD).length, 0,
            'atomic setItemInstances failure must leave zero sword rows in SQLite');
        assert.equal(rollbackBuyer.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === SHORT_SWORD).length, 0);

        // 2b. Partial in-memory insert failure after DB commit cleans up all persisted rows and keeps inventory binding live.
        const partialInsertBuyer = await createActor(9512, 'headless_char12', 'headless_12', [
            { selfId: 57, amount: 500 }
        ]);
        const partialStore = { storeType: 1, items: [{ selfId: SHORT_SWORD, price: 100, count: 3 }] };
        const realInsertItem = partialInsertBuyer.backpack.insertItem.bind(partialInsertBuyer.backpack);
        let insertCalls = 0;
        const observedChanges = [];
        partialInsertBuyer.backpack.onInventoryChange = (changedSelfId) => { observedChanges.push(Number(changedSelfId)); };
        partialInsertBuyer.backpack.insertItem = (objectId, itemSelfId, data) => {
            insertCalls++;
            if (insertCalls === 2) throw new Error('forced_second_backpack_insert_failure');
            return realInsertItem(objectId, itemSelfId, data);
        };
        const revBeforePartial = Number(partialInsertBuyer.backpack.inventoryRevision || 0);
        try {
            await assert.rejects(
                TradeService.buyFromStore(partialInsertBuyer, partialStore, SHORT_SWORD, 3),
                /forced_second_backpack_insert_failure/
            );
        } finally {
            partialInsertBuyer.backpack.insertItem = realInsertItem;
        }
        assert.equal(partialStore.items[0].count, 3, 'post-insert failure must restore store stock');
        assert.equal(partialInsertBuyer.backpack.fetchTotalAdena(), 500, 'post-insert failure must refund Adena in memory');
        assert.equal(Native.amount(await Database.fetchItems(9512), 57), 500, 'post-insert failure must refund Adena in SQLite');
        assert.equal((await Database.fetchItems(9512)).filter((row) => Number(row.selfId) === SHORT_SWORD).length, 0,
            'post-insert cleanup must delete all committed non-stackable rows from SQLite');
        assert.equal(partialInsertBuyer.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === SHORT_SWORD).length, 0,
            'post-insert cleanup must remove partially inserted item from Backpack');
        assert.deepEqual(
            observedChanges,
            [57, SHORT_SWORD, SHORT_SWORD, 57],
            'deduction, first insert, cleanup rebind, and post-cleanup Adena refund must each fire onInventoryChange'
        );
        assert.equal(
            Number(partialInsertBuyer.backpack.inventoryRevision || 0),
            revBeforePartial + 4,
            'inventoryRevision must increment across deduction, first insert, cleanup rebind, and Adena refund'
        );

        // 3a. Concurrent buyFromStore double-spend attempt on the same actor with async DB latency.
        const slowDb = () => {
            Database.updateItemAmount = async (...args) => {
                await delay(15);
                return originalDb.updateItemAmount.apply(Database, args);
            };
            Database.deleteItem = async (...args) => {
                await delay(15);
                return originalDb.deleteItem.apply(Database, args);
            };
        };
        const restoreDb = () => {
            Database.updateItemAmount = originalDb.updateItemAmount;
            Database.deleteItem = originalDb.deleteItem;
        };

        const doubleBuyer = await createActor(9503, 'headless_char3', 'headless_3', [
            { selfId: 57, amount: 100 }
        ]);
        const doubleBuyStore = { storeType: 1, items: [{ selfId: VARNISH, price: 100, count: 5 }] };
        slowDb();
        let buyResults;
        try {
            buyResults = await Promise.allSettled([
                TradeService.buyFromStore(doubleBuyer, doubleBuyStore, VARNISH, 1),
                TradeService.buyFromStore(doubleBuyer, doubleBuyStore, VARNISH, 1)
            ]);
        } finally {
            restoreDb();
        }
        assert.equal(buyResults.filter((result) => result.status === 'fulfilled').length, 1, 'only one concurrent buy may succeed');
        assert.equal(buyResults.filter((result) => result.status === 'rejected').length, 1);
        assert.match(buyResults.find((result) => result.status === 'rejected').reason.message, /Not enough Adena/);
        assert.equal(doubleBuyStore.items[0].count, 4);
        assert.equal(doubleBuyer.backpack.fetchTotalAdena(), 0);
        assert.equal(doubleBuyer.backpack.fetchItemFromSelfId(VARNISH).fetchAmount(), 1);
        const doubleBuyerRows = await Database.fetchItems(9503);
        assert.equal(Native.amount(doubleBuyerRows, 57), 0, 'SQLite Adena must be 0 after single successful buy');
        assert.equal(Native.amount(doubleBuyerRows, VARNISH), 1, 'SQLite must contain exactly 1 Varnish');

        // 3b. Concurrent buyFromStore via two distinct actor wrappers sharing the same characterId across two stores.
        const splitHandleActor = await createActor(9504, 'headless_char4', 'headless_4', [
            { selfId: 57, amount: 100 }
        ]);
        const handleA = { fetchId: () => 9504, fetchName: () => 'headless_char4', backpack: splitHandleActor.backpack };
        const handleB = { fetchId: () => 9504, fetchName: () => 'headless_char4', backpack: splitHandleActor.backpack };
        const storeA = { storeType: 1, items: [{ selfId: VARNISH, price: 80, count: 2 }] };
        const storeB = { storeType: 1, items: [{ selfId: SUEDE, price: 80, count: 2 }] };
        slowDb();
        let splitBuyResults;
        try {
            splitBuyResults = await Promise.allSettled([
                TradeService.buyFromStore(handleA, storeA, VARNISH, 1),
                TradeService.buyFromStore(handleB, storeB, SUEDE, 1)
            ]);
        } finally {
            restoreDb();
        }
        assert.equal(splitBuyResults.filter((result) => result.status === 'fulfilled').length, 1,
            'concurrent buys across distinct actor handles for the same characterId must serialize');
        assert.match(splitBuyResults.find((result) => result.status === 'rejected').reason.message, /Not enough Adena/);
        const splitRows = await Database.fetchItems(9504);
        assert.equal(Native.amount(splitRows, 57), 20);
        assert.equal(Native.amount(splitRows, VARNISH) + Native.amount(splitRows, SUEDE), 1);

        // 4a. Concurrent sellToStore double-sell attempt on the same actor across two buy stores.
        const doubleSeller = await createActor(9505, 'headless_char5', 'headless_5', [
            { selfId: 57, amount: 50 },
            { selfId: RING, amount: 1 }
        ]);
        const buyStoreOne = { storeType: 3, items: [{ selfId: RING, price: 200, count: 2 }] };
        const buyStoreTwo = { storeType: 3, items: [{ selfId: RING, price: 200, count: 2 }] };
        slowDb();
        let sellResults;
        try {
            sellResults = await Promise.allSettled([
                TradeService.sellToStore(doubleSeller, buyStoreOne, RING, 1),
                TradeService.sellToStore(doubleSeller, buyStoreTwo, RING, 1)
            ]);
        } finally {
            restoreDb();
        }
        assert.equal(sellResults.filter((result) => result.status === 'fulfilled').length, 1, 'only one concurrent sell may succeed');
        assert.equal(sellResults.filter((result) => result.status === 'rejected').length, 1);
        assert.match(sellResults.find((result) => result.status === 'rejected').reason.message, /No items to sell/);
        assert.equal(doubleSeller.backpack.fetchTotalAdena(), 250, 'seller must receive payout exactly once');
        assert.equal(doubleSeller.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === RING).length, 0);
        const doubleSellerRows = await Database.fetchItems(9505);
        assert.equal(Native.amount(doubleSellerRows, 57), 250, 'SQLite Adena must reflect exactly one sale');
        assert.equal(Native.amount(doubleSellerRows, RING), 0, 'sold ring row must be removed from SQLite');
        assert.equal(buyStoreOne.items[0].count + buyStoreTwo.items[0].count, 3, 'only one store may decrement its buy count');

        // 4b. Concurrent sellToStore via two distinct actor handles sharing the same characterId.
        const splitSeller = await createActor(9506, 'headless_char6', 'headless_6', [
            { selfId: 57, amount: 10 },
            { selfId: VARNISH, amount: 1 }
        ]);
        const sellHandleA = { fetchId: () => 9506, fetchName: () => 'headless_char6', backpack: splitSeller.backpack };
        const sellHandleB = { fetchId: () => 9506, fetchName: () => 'headless_char6', backpack: splitSeller.backpack };
        const splitBuyStoreA = { storeType: 3, items: [{ selfId: VARNISH, price: 100, count: 1 }] };
        const splitBuyStoreB = { storeType: 3, items: [{ selfId: VARNISH, price: 100, count: 1 }] };
        slowDb();
        let splitSellResults;
        try {
            splitSellResults = await Promise.allSettled([
                TradeService.sellToStore(sellHandleA, splitBuyStoreA, VARNISH, 1),
                TradeService.sellToStore(sellHandleB, splitBuyStoreB, VARNISH, 1)
            ]);
        } finally {
            restoreDb();
        }
        assert.equal(splitSellResults.filter((result) => result.status === 'fulfilled').length, 1);
        assert.match(splitSellResults.find((result) => result.status === 'rejected').reason.message, /No items to sell/);
        const splitSellerRows = await Database.fetchItems(9506);
        assert.equal(Native.amount(splitSellerRows, 57), 110);
        assert.equal(Native.amount(splitSellerRows, VARNISH), 0);

        // 5. Budget-backed rollback preserves enchant level and blocks self-trade.
        const enchantSeller = await createActor(9507, 'headless_char7', 'headless_7', [
            { selfId: 57, amount: 100 },
            { selfId: SHORT_SWORD, amount: 1, enchant: 5 }
        ]);
        const enchantBuyer = await createActor(9508, 'headless_char8', 'headless_8', [
            { selfId: 57, amount: 1000 }
        ]);
        await assert.rejects(
            TradeService.sellToStore(enchantSeller, { storeType: 3, budgetBacked: true, items: [{ selfId: SHORT_SWORD, price: 100, count: 1 }] },
                SHORT_SWORD, 1, { buyerActor: enchantSeller }),
            /Cannot trade with yourself/
        );
        Database.updateItemAmount = async (characterId, objectId, amount) => {
            if (Number(characterId) === 9507) throw new Error('forced_seller_adena_failure');
            return originalDb.updateItemAmount.call(Database, characterId, objectId, amount);
        };
        const enchantStore = { storeType: 3, budgetBacked: true, items: [{ selfId: SHORT_SWORD, price: 500, count: 1 }] };
        try {
            await assert.rejects(
                TradeService.sellToStore(enchantSeller, enchantStore, SHORT_SWORD, 1, { buyerActor: enchantBuyer }),
                /forced_seller_adena_failure/
            );
        } finally {
            restoreDb();
        }
        assert.equal(enchantStore.items[0].count, 1);
        assert.equal(enchantBuyer.backpack.fetchTotalAdena(), 1000);
        assert.equal(Native.amount(await Database.fetchItems(9508), 57), 1000);
        assert.equal(enchantBuyer.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === SHORT_SWORD).length, 0);
        assert.equal(Native.amount(await Database.fetchItems(9508), SHORT_SWORD), 0);
        const restoredSellerSwords = (await Database.fetchItems(9507)).filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.equal(restoredSellerSwords.length, 1);
        assert.equal(Number(restoredSellerSwords[0].enchant), 5, 'rollback must preserve non-stackable enchant level in SQLite');
        assert.equal(enchantSeller.backpack.fetchItemFromSelfId(SHORT_SWORD).fetchEnchantLevel(), 5);

        // Successful budget-backed sale transfers the +5 enchant to the buyer in both memory and SQLite.
        const enchantSale = await TradeService.sellToStore(enchantSeller, enchantStore, SHORT_SWORD, 1, { buyerActor: enchantBuyer });
        assert.equal(enchantSale.qty, 1);
        assert.equal(enchantSale.totalAdena, 500);
        assert.equal(enchantBuyer.backpack.fetchTotalAdena(), 500);
        assert.equal(enchantSeller.backpack.fetchTotalAdena(), 600);
        assert.equal(enchantBuyer.backpack.fetchItemFromSelfId(SHORT_SWORD).fetchEnchantLevel(), 5);
        const buyerEnchantRows = (await Database.fetchItems(9508)).filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.equal(buyerEnchantRows.length, 1);
        assert.equal(Number(buyerEnchantRows[0].enchant), 5);

        // 5b. Multi-grant undoGrants rollback (budget-backed sale creating 2 distinct non-stackable rows for buyer).
        const multiGrantSeller = await createActor(9513, 'headless_char13', 'headless_13', [
            { selfId: 57, amount: 100 }
        ]);
        const legacyRow = await Database.setItem(9513, {
            selfId: SHORT_SWORD,
            name: 'Short Sword',
            amount: 2,
            equipped: false,
            slot: 7
        });
        multiGrantSeller.backpack.insertItem(Number(legacyRow.insertId), SHORT_SWORD, { amount: 2 });
        const multiGrantBuyer = await createActor(9514, 'headless_char14', 'headless_14', [
            { selfId: 57, amount: 1000 }
        ]);
        const multiGrantStore = { storeType: 3, budgetBacked: true, items: [{ selfId: SHORT_SWORD, price: 200, count: 2 }] };
        Database.updateItemAmount = async (characterId, objectId, amount) => {
            if (Number(characterId) === 9513) throw new Error('forced_multi_grant_payout_failure');
            return originalDb.updateItemAmount.call(Database, characterId, objectId, amount);
        };
        try {
            await assert.rejects(
                TradeService.sellToStore(multiGrantSeller, multiGrantStore, SHORT_SWORD, 2, { buyerActor: multiGrantBuyer }),
                /forced_multi_grant_payout_failure/
            );
        } finally {
            restoreDb();
        }
        assert.equal(multiGrantStore.items[0].count, 2, 'multi-grant rollback must restore store buy count');
        assert.equal(multiGrantBuyer.backpack.fetchTotalAdena(), 1000);
        assert.equal(Native.amount(await Database.fetchItems(9514), 57), 1000);
        assert.equal(multiGrantBuyer.backpack.fetchItems().filter((entry) => entry.fetchSelfId() === SHORT_SWORD).length, 0,
            'multi-grant undoGrants must remove all created non-stackable copies from buyer Backpack');
        assert.equal((await Database.fetchItems(9514)).filter((row) => Number(row.selfId) === SHORT_SWORD).length, 0,
            'multi-grant undoGrants must delete all created non-stackable rows from buyer SQLite');
        const restoredMultiSellerRows = (await Database.fetchItems(9513)).filter((row) => Number(row.selfId) === SHORT_SWORD);
        assert.equal(restoredMultiSellerRows.length, 2, 'seller rollback restores 2 separate non-stackable rows');
        assert(restoredMultiSellerRows.every((row) => Number(row.amount) === 1));

        // 6. Int32 (0x7fffffff) stack & Adena overflow guards + invalid price validation.
        const stackOverflowBuyer = await createActor(9509, 'headless_char9', 'headless_9', [
            { selfId: 57, amount: 5000 },
            { selfId: VARNISH, amount: MAX_INT32 - 5 }
        ]);
        const stackStore = { storeType: 1, items: [{ selfId: VARNISH, price: 10, count: 20 }] };
        await assert.rejects(
            TradeService.buyFromStore(stackOverflowBuyer, stackStore, VARNISH, 10),
            /Item stack limit exceeded/
        );
        assert.equal(stackStore.items[0].count, 20, 'stack overflow must leave store stock untouched');
        assert.equal(stackOverflowBuyer.backpack.fetchTotalAdena(), 5000, 'stack overflow must not deduct Adena');
        assert.equal(stackOverflowBuyer.backpack.fetchItemFromSelfId(VARNISH).fetchAmount(), MAX_INT32 - 5);
        assert.equal(Native.amount(await Database.fetchItems(9509), VARNISH), MAX_INT32 - 5);

        const adenaOverflowSeller = await createActor(9510, 'headless_char10', 'headless_10', [
            { selfId: 57, amount: MAX_INT32 - 50 },
            { selfId: VARNISH, amount: 5 }
        ]);
        const adenaBuyStore = { storeType: 3, items: [{ selfId: VARNISH, price: 100, count: 5 }] };
        await assert.rejects(
            TradeService.sellToStore(adenaOverflowSeller, adenaBuyStore, VARNISH, 1),
            /Adena limit exceeded/
        );
        assert.equal(adenaBuyStore.items[0].count, 5, 'Adena overflow must leave store count untouched');
        assert.equal(adenaOverflowSeller.backpack.fetchItemFromSelfId(VARNISH).fetchAmount(), 5, 'Adena overflow must not take seller items');
        assert.equal(adenaOverflowSeller.backpack.fetchTotalAdena(), MAX_INT32 - 50);
        assert.equal(Native.amount(await Database.fetchItems(9510), 57), MAX_INT32 - 50);

        // Budget-backed buyer stack overflow rejected before touching seller or buyer Adena.
        const budgetOverflowStore = { storeType: 3, budgetBacked: true, items: [{ selfId: VARNISH, price: 10, count: 10 }] };
        const freshSeller = await createActor(9511, 'headless_char11', 'headless_11', [
            { selfId: VARNISH, amount: 10 }
        ]);
        await assert.rejects(
            TradeService.sellToStore(freshSeller, budgetOverflowStore, VARNISH, 10, { buyerActor: stackOverflowBuyer }),
            /Item stack limit exceeded/
        );
        assert.equal(freshSeller.backpack.fetchItemFromSelfId(VARNISH).fetchAmount(), 10);
        assert.equal(stackOverflowBuyer.backpack.fetchTotalAdena(), 5000);
        assert.equal(budgetOverflowStore.items[0].count, 10);

        // New Adena row payout exceeding Int32 rejected before taking seller items.
        const hugeBuyStore = { storeType: 3, items: [{ selfId: VARNISH, price: 300000000, count: 10 }] };
        await assert.rejects(
            TradeService.sellToStore(freshSeller, hugeBuyStore, VARNISH, 10),
            /Adena limit exceeded/
        );
        assert.equal(freshSeller.backpack.fetchItemFromSelfId(VARNISH).fetchAmount(), 10);
        assert.equal(Native.amount(await Database.fetchItems(9511), 57), 0);

        // Invalid store prices (0, negative, NaN) rejected cleanly without mutating state.
        for (const badPrice of [0, -10, Number.NaN]) {
            await assert.rejects(
                TradeService.buyFromStore(swordBuyer, { storeType: 1, items: [{ selfId: VARNISH, price: badPrice, count: 1 }] }, VARNISH, 1),
                /Invalid store price/
            );
            await assert.rejects(
                TradeService.sellToStore(freshSeller, { storeType: 3, items: [{ selfId: VARNISH, price: badPrice, count: 1 }] }, VARNISH, 1),
                /Invalid store price/
            );
        }

        console.log('TradeService atomicity, non-stackable instances, and Int32 overflow checks passed');
    } finally {
        Database.updateItemAmount = originalDb.updateItemAmount;
        Database.deleteItem = originalDb.deleteItem;
        await Database.close();
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
