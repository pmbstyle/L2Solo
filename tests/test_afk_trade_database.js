const assert = require('assert');
const fs = require('fs');
const path = require('path');
require('../src/Global');
invoke('GameServer/DataCache').init();

const Database = invoke('Database');
const databasePath = path.join(process.cwd(), 'tmp', 'test-afk-trade.sqlite');

function clean() {
    for (const suffix of ['', '-wal', '-shm']) fs.rmSync(databasePath + suffix, { force: true });
}

function character(name, locX = 83000) {
    return {
        name,
        race: 0,
        classId: 0,
        maxHp: 100,
        maxMp: 100,
        sex: 0,
        face: 0,
        hair: 0,
        hairColor: 0,
        locX,
        locY: 148000,
        locZ: -3400
    };
}

async function inventory(characterId) {
    return Database.fetchItems(characterId);
}

function amountOf(rows, selfId) {
    return rows.filter((row) => Number(row.selfId) === Number(selfId))
        .reduce((sum, row) => sum + Number(row.amount), 0);
}

(async () => {
    clean();
    options.default.Database.path = path.relative(process.cwd(), databasePath);
    Database.init();

    await Database.createAccount('afk_owner', 'pw');
    await Database.createAccount('afk_customer', 'pw');
    const ownerId = Number((await Database.createCharacter('afk_owner', character('AfkOwner'))).insertId);
    const customerId = Number((await Database.createCharacter('afk_customer', character('AfkCustomer'))).insertId);
    const stockId = Number((await Database.setItem(ownerId, {
        selfId: 1864, name: 'Stem', amount: 10, enchant: 0, equipped: false, slot: 0
    })).insertId);
    await Database.setItem(customerId, {
        selfId: 57, name: 'Adena', amount: 1000, enchant: 0, equipped: false, slot: 0
    });

    const sale = await Database.createAfkTradeShop(ownerId, {
        storeType: 1,
        title: 'Persistent sale',
        town: 'Giran',
        locX: 83000,
        locY: 148000,
        locZ: -3400,
        appearance: { model: { name: 'AfkOwner' } },
        lines: [{ objectId: stockId, selfId: 1864, name: 'Stem', count: 4, price: 10, stackable: true }]
    });
    assert.strictEqual(amountOf(sale.ownerInventory, 1864), 6, 'sale stock must leave usable inventory');
    assert.strictEqual((await Database.fetchAfkTradeShops(ownerId))[0].lines[0].count, 4);

    const purchased = await Database.buyFromAfkTradeShop(customerId, {
        shopId: sale.shop.id,
        ownerId,
        lineId: sale.shop.lines[0].id,
        amount: 2,
        expectedPrice: 10,
        expectedRevision: 1
    });
    assert.strictEqual(purchased.filled, false);
    assert.strictEqual(amountOf(purchased.ownerInventory, 57), 20);
    assert.strictEqual(amountOf(purchased.counterpartyInventory, 57), 980);
    assert.strictEqual(amountOf(purchased.counterpartyInventory, 1864), 2);
    assert.strictEqual(purchased.shop.lines[0].count, 2);

    const stoppedSale = await Database.closeAfkTradeShop(ownerId);
    assert.strictEqual(stoppedSale.closed, true);
    assert.strictEqual(amountOf(stoppedSale.ownerInventory, 1864), 8, 'unsold escrow must return to owner');

    await Database.setItem(ownerId, {
        selfId: 57, name: 'Adena', amount: 100, enchant: 0, equipped: false, slot: 0
    });
    const customerStockId = Number((await Database.setItem(customerId, {
        selfId: 2002, name: 'Wanted Material', amount: 3, enchant: 0, equipped: false, slot: 0
    })).insertId);
    const purchaseShop = await Database.createAfkTradeShop(ownerId, {
        storeType: 3,
        title: 'Persistent purchase',
        town: 'Giran',
        locX: 83000,
        locY: 148000,
        locZ: -3400,
        appearance: { model: { name: 'AfkOwner' } },
        lines: [{ selfId: 2002, name: 'Wanted Material', count: 3, price: 5, stackable: true }]
    });
    assert.strictEqual(amountOf(purchaseShop.ownerInventory, 57), 105, 'buy escrow must reserve exact Adena');

    const sold = await Database.sellToAfkTradeShop(customerId, {
        shopId: purchaseShop.shop.id,
        ownerId,
        lineId: purchaseShop.shop.lines[0].id,
        objectId: customerStockId,
        amount: 2,
        expectedPrice: 5,
        expectedRevision: 1
    });
    assert.strictEqual(amountOf(sold.ownerInventory, 2002), 2);
    assert.strictEqual(amountOf(sold.counterpartyInventory, 2002), 1);
    assert.strictEqual(amountOf(sold.counterpartyInventory, 57), 990);
    assert.strictEqual(sold.shop.escrowAdena, 5);

    const stoppedPurchase = await Database.closeAfkTradeShop(ownerId);
    assert.strictEqual(amountOf(stoppedPurchase.ownerInventory, 57), 110, 'unused buy escrow must return');
    const events = await Database.fetchAfkTradeNotifications(ownerId);
    assert.strictEqual(events.length, 2);
    assert.deepStrictEqual(events.map((event) => event.kind), ['sale', 'purchase']);
    const marketTrades = await Database.readHistory([
        `SELECT eventKey, channel, sourceType, selfId, quantity, unitPrice, totalPrice
         FROM market_trades ORDER BY id ASC`
    ], 'test:afk-market-journal');
    assert.deepStrictEqual(marketTrades, [{
        eventKey: `afk:${events[0].id}`,
        channel: 'player_wts',
        sourceType: 'afk_player_store',
        selfId: 1864,
        quantity: 2,
        unitPrice: 10,
        totalPrice: 20
    }, {
        eventKey: `afk:${events[1].id}`,
        channel: 'wtb',
        sourceType: 'afk_player_buy_store',
        selfId: 2002,
        quantity: 2,
        unitPrice: 5,
        totalPrice: 10
    }], 'AFK settlement and market journal must commit together');
    await Database.markAfkTradeNotificationsDelivered(ownerId, events.map((event) => event.id));
    assert.strictEqual((await Database.fetchAfkTradeNotifications(ownerId)).length, 0);

    const currentStock = (await inventory(ownerId)).find((row) => row.selfId === 1864);
    await Database.createAfkTradeShop(ownerId, {
        storeType: 1,
        title: 'Restart sale',
        town: 'Giran',
        locX: 83000,
        locY: 148000,
        locZ: -3400,
        appearance: { model: { name: 'AfkOwner' } },
        lines: [{ objectId: currentStock.id, selfId: 1864, name: 'Stem', count: 1, price: 12, stackable: true }]
    });
    await Database.close();
    Database.init();
    const restored = await Database.fetchAfkTradeShops(ownerId);
    assert.strictEqual(restored.length, 1);
    assert.strictEqual(restored[0].title, 'Restart sale');
    assert.strictEqual(restored[0].lines[0].count, 1);
    await Database.closeAfkTradeShop(ownerId);

    const expandedLines = [];
    for (let index = 0; index < 6; index += 1) {
        const selfId = 3000 + index;
        const item = await Database.setItem(ownerId, { selfId, name: 'Expanded stock', amount: 2 });
        expandedLines.push({ objectId: Number(item.insertId), selfId, count: 2, price: 1, stackable: true });
    }
    await assert.rejects(Database.createAfkTradeShop(ownerId, { storeType: 1, lines: expandedLines }), /at most 3/);
    assert.strictEqual((await Database.fetchAfkTradeShops(ownerId)).length, 0);
    assert.strictEqual(amountOf(await inventory(ownerId), 3005), 2, 'rejected shop keeps its stock');
    await Database.setSkill({ selfId: 1370, name: 'Expand Trade', passive: true, level: 3 }, ownerId);
    await Database.createAfkTradeShop(ownerId, { storeType: 1, lines: expandedLines });
    await Database.close();
    Database.init();
    const expanded = (await Database.fetchAfkTradeShops(ownerId))[0];
    assert.strictEqual(expanded.lines.length, 6, 'all six slots survive SQLite reopen');
    assert.deepStrictEqual(expanded.lines.map(line => line.selfId), expandedLines.map(line => line.selfId));
    await Database.closeAfkTradeShop(ownerId);
    assert.strictEqual(amountOf(await inventory(ownerId), 3005), 2, 'sixth slot stock returns on closure');

    const remoteStock = (await inventory(ownerId)).find((row) => Number(row.selfId) === 1864);
    await Database.createAfkTradeShop(ownerId, {
        storeType: 1, town: 'Giran', locX: 83000, locY: 148000, locZ: -3400,
        lines: [{ objectId: remoteStock.id, selfId: 1864, name: 'Stem',
            count: 1, price: 12, stackable: true }]
    });
    await Database.createAfkTradeShop(customerId, {
        storeType: 3, town: 'Dion', locX: 16308, locY: 143760, locZ: -2888,
        lines: [{ selfId: 1864, name: 'Stem', count: 1, price: 20, stackable: true }]
    });
    // Records never settle against each other from afar (E45): no such move exists.
    assert.strictEqual(Database.matchAfkTradeShops, undefined);
    assert.strictEqual((await Database.fetchAfkTradeShops(ownerId))[0].lines[0].count, 1);
    assert.strictEqual((await Database.fetchAfkTradeShops(customerId))[0].escrowAdena, 20);
    await Database.closeAfkTradeShop(ownerId);
    await Database.closeAfkTradeShop(customerId);

    // TON14/L2Solo#99 AFK Trade DB guards: quest/regalia/beginner-shot item rejection,
    // Int32 stack/Adena overflow rejection, and buyer slot/weight capacity enforcement.
    for (const [restrictedId, restrictedName] of [
        [1001, 'Book of Aklantoth - Part 4'],
        [1160, 'Dark Bezoar'],
        [6841, 'Lord\'s Crown'],
        [5789, 'Soulshot: No Grade for Beginners']
    ]) {
        const restrictedRowId = Number((await Database.setItem(ownerId, {
            selfId: restrictedId, name: restrictedName, amount: 1, enchant: 0, equipped: false, slot: 0
        })).insertId);
        await assert.rejects(
            Database.createAfkTradeShop(ownerId, {
                storeType: 1, town: 'Giran', locX: 83000, locY: 148000, locZ: -3400,
                lines: [{ objectId: restrictedRowId, selfId: restrictedId, name: restrictedName, count: 1, price: 10, stackable: true }]
            }),
            /quest_item_not_transferable|beginner_shot_not_tradable/,
            `AFK trade must block restricted item ${restrictedId}`
        );
        await Database.deleteItem(ownerId, restrictedRowId);
    }

    // Int32 overflow in afkTradeCreditAdenaUnsafe & afkTradeCreditItemUnsafe.
    await Database.createAccount('headless_overflow', 'pw');
    const richSellerId = Number((await Database.createCharacter('headless_overflow', character('RichSeller'))).insertId);
    await Database.setItem(richSellerId, { selfId: 57, name: 'Adena', amount: 0x7fffffff - 2 });
    const sellableRowId = Number((await Database.setItem(richSellerId, { selfId: 1864, name: 'Stem', amount: 2 })).insertId);
    const buyShop = await Database.createAfkTradeShop(ownerId, {
        storeType: 3, town: 'Giran', locX: 83000, locY: 148000, locZ: -3400,
        lines: [{ selfId: 1864, name: 'Stem', count: 2, price: 5, stackable: true }]
    });
    await assert.rejects(
        Database.sellToAfkTradeShop(richSellerId, {
            shopId: buyShop.shop.id, ownerId, lineId: buyShop.shop.lines[0].id,
            objectId: sellableRowId, amount: 1, expectedPrice: 5
        }),
        /inventory_stack_overflow/,
        'AFK buy-shop payout exceeding signed Int32 Adena must roll back'
    );
    assert.strictEqual(amountOf(await inventory(richSellerId), 1864), 2, 'rolled-back Int32 Adena overflow must keep seller item');
    await Database.closeAfkTradeShop(ownerId);

    const nearFullStackBuyer = Number((await Database.createCharacter('headless_overflow', character('FullStackBuyer'))).insertId);
    await Database.setItem(nearFullStackBuyer, { selfId: 57, name: 'Adena', amount: 1000 });
    await Database.setItem(nearFullStackBuyer, { selfId: 1864, name: 'Stem', amount: 0x7fffffff - 1 });
    const stackShopStock = (await inventory(ownerId)).find((row) => Number(row.selfId) === 1864);
    const sellShop = await Database.createAfkTradeShop(ownerId, {
        storeType: 1, town: 'Giran', locX: 83000, locY: 148000, locZ: -3400,
        lines: [{ objectId: stackShopStock.id, selfId: 1864, name: 'Stem', count: 2, price: 10, stackable: true }]
    });
    await assert.rejects(
        Database.buyFromAfkTradeShop(nearFullStackBuyer, {
            shopId: sellShop.shop.id, ownerId, lineId: sellShop.shop.lines[0].id,
            amount: 2, expectedPrice: 10
        }),
        /inventory_stack_overflow/,
        'AFK buy exceeding signed Int32 item stack must roll back'
    );
    assert.strictEqual(amountOf(await inventory(nearFullStackBuyer), 57), 1000, 'rolled-back Int32 stack overflow must keep buyer Adena');

    // Inventory slot capacity & weight limit on AFK buy + positive control.
    const fullBagBuyer = Number((await Database.createCharacter('headless_overflow', character('FullBagBuyer'))).insertId);
    await Database.setItem(fullBagBuyer, { selfId: 57, name: 'Adena', amount: 1000 });
    for (let i = 0; i < 79; i += 1) {
        await Database.setItem(fullBagBuyer, { selfId: 1, name: 'Short Sword', amount: 1 });
    }
    await assert.rejects(
        Database.buyFromAfkTradeShop(fullBagBuyer, {
            shopId: sellShop.shop.id, ownerId, lineId: sellShop.shop.lines[0].id,
            amount: 1, expectedPrice: 10
        }),
        /inventory_full/,
        'AFK buy must reject when buyer inventory slots are full'
    );
    const buyerRows = await inventory(fullBagBuyer);
    const oneSword = buyerRows.find((r) => Number(r.selfId) === 1);
    await Database.deleteItem(fullBagBuyer, oneSword.id);
    await assert.rejects(
        Database.buyFromAfkTradeShop(fullBagBuyer, {
            shopId: sellShop.shop.id, ownerId, lineId: sellShop.shop.lines[0].id,
            amount: 1, expectedPrice: 10, maxLoad: 1
        }),
        /inventory_overweight/,
        'AFK buy must reject when purchase exceeds buyer maxLoad'
    );
    assert.strictEqual(Database.refused(new Error('inventory_full')), true,
        'inventory_full must be classified as a clean Database refusal');
    assert.strictEqual(Database.refused(new Error('inventory_overweight')), true,
        'inventory_overweight must be classified as a clean Database refusal');
    assert.strictEqual(Database.refused(new Error('unexpected_db_bug')), false,
        'positive control: unknown errors must remain real failures, not refusals');

    // Single-row buyFromLivePrivateStore must reject restricted items (Regalia, Seal, Beginner Shots, Quest items).
    const restrictedLiveSeller = Number((await Database.createCharacter('headless_overflow', character('RestrictedLiveSeller'))).insertId);
    const restrictedLiveBuyer = Number((await Database.createCharacter('headless_overflow', character('RestrictedLiveBuyer'))).insertId);
    await Database.setItem(restrictedLiveBuyer, { selfId: 57, name: 'Adena', amount: 10000 });
    const questRowId = Number((await Database.setItem(restrictedLiveSeller, { selfId: 1160, name: 'Dark Bezoar', amount: 1 })).insertId);
    for (const badId of [3870, 6841, 5789]) {
        await assert.rejects(
            Database.buyFromLivePrivateStore(restrictedLiveBuyer, {
                sellerId: restrictedLiveSeller, objectId: questRowId, selfId: badId, amount: 1, price: 10, validate: () => {}
            }),
            /invalid_private_store_purchase/,
            `buyFromLivePrivateStore must reject restricted selfId ${badId}`
        );
    }
    await assert.rejects(
        Database.buyFromLivePrivateStore(restrictedLiveBuyer, {
            sellerId: restrictedLiveSeller, objectId: questRowId, selfId: 1160, amount: 1, price: 10, validate: () => {}
        }),
        /private_store_stock_changed/,
        'buyFromLivePrivateStore must reject Other.Quest items'
    );

    const okBuy = await Database.buyFromAfkTradeShop(fullBagBuyer, {
        shopId: sellShop.shop.id, ownerId, lineId: sellShop.shop.lines[0].id,
        amount: 1, expectedPrice: 10, maxLoad: 9999999
    });
    assert.strictEqual(amountOf(okBuy.counterpartyInventory, 1864), 1,
        'positive control: AFK buy succeeds when buyer has slot and weight capacity');
    await Database.closeAfkTradeShop(ownerId);

    // Closing a buy record with oversized (> Int32) escrow refunds the owner cleanly without trapping funds.
    const whaleId = Number((await Database.createCharacter('headless_overflow', character('EscrowWhale'))).insertId);
    await Database.setItem(whaleId, { selfId: 57, name: 'Adena', amount: 5000000000 });
    const wideBid = await Database.createAfkTradeShop(whaleId, {
        storeType: 3, town: 'Giran', locX: 83000, locY: 148000, locZ: -3400,
        lines: [{ selfId: 1864, name: 'Stem', count: 1, price: 3000000000, stackable: true }]
    });
    await Database.closeBoardRecord(whaleId, wideBid.shop.id);
    assert.strictEqual(amountOf(await inventory(whaleId), 57), 5000000000,
        'closing an oversized escrow buy record must refund all escrowed Adena back to owner');

    // Buying a stackable C4 item (e.g. Soulshots 1464) whose line stored stackable=0 still uses 1 stackable slot.
    const shotOwnerId = Number((await Database.createCharacter('headless_overflow', character('ShotLineSeller'))).insertId);
    const shotBuyerId = Number((await Database.createCharacter('headless_overflow', character('ShotLineBuyer'))).insertId);
    const shotRowId = Number((await Database.setItem(shotOwnerId, { selfId: 1464, name: 'Soulshot: C-grade', amount: 200 })).insertId);
    await Database.setItem(shotBuyerId, { selfId: 57, name: 'Adena', amount: 100000 });
    const shotShop = await Database.createAfkTradeShop(shotOwnerId, {
        storeType: 1, town: 'Giran', locX: 83000, locY: 148000, locZ: -3400,
        lines: [{ objectId: shotRowId, selfId: 1464, name: 'Soulshot: C-grade', count: 200, price: 20, stackable: false }]
    });
    await Database.buyFromAfkTradeShop(shotBuyerId, {
        shopId: shotShop.shop.id, ownerId: shotOwnerId, lineId: shotShop.shop.lines[0].id,
        amount: 200, expectedPrice: 20
    });
    const shotBuyerBag = await inventory(shotBuyerId);
    assert.strictEqual(amountOf(shotBuyerBag, 1464), 200, 'stackable C4 item with line stackable=0 must still buy cleanly');
    assert.strictEqual(shotBuyerBag.filter((row) => Number(row.selfId) === 1464).length, 1,
        'stackable C4 item must occupy 1 stackable row rather than count separate slots');

    await Database.close();
    clean();
    console.log('AFK trade database checks passed');
})().catch(async (error) => {
    console.error(error);
    try { await Database.close(); } catch { /* ignore close error during cleanup */ }
    clean();
    process.exitCode = 1;
});
