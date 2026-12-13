const assert = require('assert');
const fs = require('fs');
const path = require('path');
const isolated = require('./helpers/isolatedSocialDatabase')('purchase_shop_validation', path.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);

const DataCache = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const Actor = invoke('GameServer/Actor/Actor');
const Purchase = invoke('GameServer/Network/Request/Purchase');
const PurchaseItems = invoke('GameServer/World/Generics/PurchaseItems');
const BuyShop = invoke('GameServer/World/Generics/NpcBypasses/BuyShop');
const AdminShop = invoke('GameServer/World/Generics/NpcBypasses/AdminShop');
const Select = invoke('GameServer/Actor/Generics/Select');
const ServerResponse = invoke('GameServer/Network/Response');
const TradeService = invoke('GameServer/Bot/TradeService');
const MarketTelemetry = invoke('GameServer/Bot/Economy/MarketTelemetry');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const AfkTradeService = invoke('GameServer/AfkTrade/AfkTradeService');
const CastleServices = require('../src/GameServer/Siege/CastleServices');

DataCache.init();

const AURAKYRIA_LANCE = 307;    // S-grade polearm, template.price = 0
const BEGINNERS_POTION = 1073;  // stackable potion, template.price = 0, mass = 5
const RING_OF_QUEEN_ANT = 6660; // epic raid jewel
const NG_SOULSHOT = 1835;       // Talking Island grocer item
const LESSER_HEAL = 1060;       // Talking Island grocer item
const MAX_INT32 = 0x7fffffff;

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

function makeInventoryItem({ id = 1, selfId, amount = 1, stackable = true, mass = 0 }) {
    return {
        fetchId: () => id,
        fetchSelfId: () => selfId,
        fetchAmount: () => amount,
        fetchStackable: () => stackable,
        fetchMass: () => mass,
        fetchClass1: () => 4,
        fetchClass2: () => 4,
        fetchEquipped: () => 0,
        fetchSlot: () => 0,
        isWearable: () => false,
        fetchEnchantLevel: () => 0
    };
}

function makeActor({ id = 2000100, name = 'ShopTester', race = 0, adena = 0, items = [], load = 123, maxLoad = 5000 } = {}) {
    const bagItems = [...items];
    if (adena > 0 && !bagItems.some((item) => item.fetchSelfId() === 57)) {
        bagItems.push(makeInventoryItem({ id: 570001, selfId: 57, amount: adena, stackable: true, mass: 0 }));
    }
    let deleted = [];
    let destId = 0;
    const backpack = {
        fetchItems: () => bagItems,
        fetchTotalAdena: () => bagItems.find((item) => item.fetchSelfId() === 57)?.fetchAmount() ?? 0,
        fetchItemFromSelfId: (selfId) => bagItems.find((item) => item.fetchSelfId() === selfId),
        fetchPaperdollId: () => 0,
        fetchPaperdollSelfId: () => 0,
        fetchTotalLoad: () => load,
        deleteItem(_session, itemId, amount, onDone) {
            deleted.push({ itemId, amount });
            onDone();
        },
        _deleted: deleted
    };
    return {
        backpack,
        cubics: new Map(),
        effects: {},
        fetchId: () => id,
        fetchName: () => name,
        fetchRace: () => race,
        fetchSex: () => 0,
        fetchClassId: () => 0,
        fetchLevel: () => 1,
        fetchExp: () => 0,
        fetchMaxHp: () => 100,
        fetchHp: () => 100,
        fetchMaxMp: () => 100,
        fetchMp: () => 100,
        fetchMaxCp: () => 50,
        fetchCp: () => 50,
        fetchSp: () => 0,
        fetchMaxLoad: () => maxLoad,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchLocZ: () => 0,
        fetchHead: () => 0,
        fetchDestId: () => destId,
        setDestId: (next) => { destId = next; },
        fetchCollectivePAtk: () => 10,
        fetchCollectiveAtkSpd: () => 300,
        fetchCollectivePDef: () => 40,
        fetchCollectiveEvasion: () => 10,
        fetchCollectiveAccur: () => 10,
        fetchCollectiveCritical: () => 40,
        fetchCollectiveMAtk: () => 10,
        fetchCollectiveCastSpd: () => 300,
        fetchCollectiveMDef: () => 40,
        fetchPvpFlag: () => 0,
        fetchKarma: () => 0,
        fetchCollectiveRunSpd: () => 120,
        fetchCollectiveWalkSpd: () => 80,
        fetchMoveMultiplier: () => 1,
        fetchAtkSpdMultiplier: () => 1,
        fetchRadius: () => 9,
        fetchSize: () => 23,
        fetchHair: () => 0,
        fetchHairColor: () => 0,
        fetchFace: () => 0,
        fetchIsGM: () => 0,
        fetchTitle: () => '',
        fetchPrivateStoreType: () => 0,
        fetchIsCrafter: () => 0,
        fetchPk: () => 0,
        fetchPvp: () => 0,
        fetchRecRemain: () => 0,
        fetchEvalScore: () => 0,
        fetchSTR: () => 40,
        fetchDEX: () => 30,
        fetchCON: () => 43,
        fetchINT: () => 21,
        fetchWIT: () => 11,
        fetchMEN: () => 25,
        isDead: () => false
    };
}

function findUtf16Terminator(buffer, startOffset) {
    for (let offset = startOffset; offset + 1 < buffer.length; offset += 2) {
        if (buffer[offset] === 0 && buffer[offset + 1] === 0) return offset;
    }
    throw new Error('UTF-16 terminator not found');
}

function opcodes(packets) {
    return packets.map((packet) => packet[0]);
}

async function testUnshoppedPurchaseRejected() {
    const calls = [];
    const originalPurchaseItems = World.purchaseItems;
    World.purchaseItems = (...args) => calls.push(args);
    try {
        const exploits = [
            ['zero-price S-grade weapon', [[AURAKYRIA_LANCE, 1]]],
            ['zero-price mass-overflow potions', [[BEGINNERS_POTION, 2000000000]]],
            ['epic raid boss jewelry', [[RING_OF_QUEEN_ANT, 1]]],
            ['normal priced consumable', [[NG_SOULSHOT, 10]]]
        ];
        for (const [label, lines] of exploits) {
            const sent = [];
            const session = { actor: makeActor({ adena: 0 }), dataSendToMe: (p) => sent.push(p) };
            await Purchase(session, buildPurchasePacket(0, lines));
            assert.strictEqual(calls.length, 0, `${label}: must never reach World.purchaseItems`);
            assert.deepStrictEqual(opcodes(sent), [0x25], `${label}: must reject with ActionFailed`);
        }

        // A WTB merchant trade (storeType === 3) must also never fall through to un-shopped Purchase.
        const wtbSent = [];
        const wtbSession = {
            actor: makeActor({ adena: 100000 }),
            activeMerchantTrade: { store: { storeType: 3, items: [] }, merchant: { fetchId: () => 3000001 } },
            dataSendToMe: (p) => wtbSent.push(p)
        };
        await Purchase(wtbSession, buildPurchasePacket(0, [[AURAKYRIA_LANCE, 1]]));
        assert.strictEqual(calls.length, 0, 'WTB store must not fall through to World.purchaseItems');
        assert.deepStrictEqual(opcodes(wtbSent), [0x25], 'WTB store Purchase must reject with ActionFailed');
    } finally {
        World.purchaseItems = originalPurchaseItems;
    }
}

async function testMalformedPurchasePacketsRejected() {
    const calls = [];
    const originalPurchaseItems = World.purchaseItems;
    World.purchaseItems = (...args) => calls.push(args);
    try {
        const makeOpenNpcSession = (sent) => ({
            actor: makeActor({ adena: 100000 }),
            activeNpcShop: { listId: 1, itemIds: new Set([NG_SOULSHOT]), prices: new Map([[NG_SOULSHOT, 8]]) },
            dataSendToMe: (p) => sent.push(p)
        });

        const malformed = [
            ['too short', Buffer.from([0x1f, 0, 0])],
            ['zero count', buildPurchasePacket(1, [])],
            ['negative count', (() => { const b = Buffer.alloc(9); b[0] = 0x1f; b.writeInt32LE(1, 1); b.writeInt32LE(-1, 5); return b; })()],
            ['oversized count', (() => { const b = Buffer.alloc(9); b[0] = 0x1f; b.writeInt32LE(1, 1); b.writeInt32LE(1000, 5); return b; })()],
            ['truncated payload', buildPurchasePacket(1, [[NG_SOULSHOT, 1]]).subarray(0, 15)],
            ['trailing bytes', Buffer.concat([buildPurchasePacket(1, [[NG_SOULSHOT, 1]]), Buffer.alloc(4)])]
        ];
        for (const [label, buffer] of malformed) {
            const sent = [];
            await Purchase(makeOpenNpcSession(sent), buffer);
            assert.strictEqual(calls.length, 0, `${label}: must not reach World.purchaseItems`);
            assert.deepStrictEqual(opcodes(sent), [0x25], `${label}: must reject with ActionFailed`);
        }
    } finally {
        World.purchaseItems = originalPurchaseItems;
    }
}

async function testNpcShopValidationAndCastleTax() {
    const calls = [];
    const originalPurchaseItems = World.purchaseItems;
    const originalTaxedPurchase = CastleServices.purchaseTaxedShop;
    World.purchaseItems = (session, list, purchaseOptions) => { calls.push({ session, list, purchaseOptions }); };
    try {
        const packets = [];
        const session = {
            activeNpcTalk: { selfId: 7004 }, // Talking Island grocer
            actor: makeActor({ adena: 100000 }),
            dataSendToMe: (p) => packets.push(p)
        };
        BuyShop(session, ['buy-shop', 'npc']);
        const buyList = packets[0];
        assert.strictEqual(buyList[0], 0x11, 'BuyShop must send BuyList');
        const listId = buyList.readInt32LE(5);
        assert(listId > 0, 'BuyShop must assign a positive listId');
        assert.strictEqual(session.activeNpcShop.listId, listId, 'BuyList packet listId must match activeNpcShop.listId');

        // Wrong listId is rejected cleanly without clearing the open shop.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(listId + 1, [[NG_SOULSHOT, 5]]));
        assert.strictEqual(calls.length, 0, 'wrong listId must not pay');
        assert.deepStrictEqual(opcodes(packets), [0x25], 'wrong listId must return ActionFailed');
        assert.ok(session.activeNpcShop, 'wrong listId keeps activeNpcShop intact');

        // Valid catalog item with matching listId succeeds.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 5], [LESSER_HEAL, 2]]));
        assert.strictEqual(calls.length, 1, 'valid NPC shop purchase must proceed');
        assert.deepStrictEqual(calls[0].list, [{ selfId: NG_SOULSHOT, amount: 5 }, { selfId: LESSER_HEAL, amount: 2 }]);
        assert.strictEqual(calls[0].purchaseOptions.prices, session.activeNpcShop.prices);
        calls.length = 0;

        // Item outside the open NPC shop catalog is rejected and clears activeNpcShop.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[AURAKYRIA_LANCE, 1]]));
        assert.strictEqual(calls.length, 0, 'out-of-catalog item must not pay');
        assert.deepStrictEqual(opcodes(packets), [0x25], 'out-of-catalog item must return ActionFailed');
        assert.strictEqual(session.activeNpcShop, null, 'out-of-catalog item invalidates activeNpcShop');

        // Taxed NPC shop enforces listId before delegating to CastleServices.purchaseTaxedShop.
        const taxedCalls = [];
        CastleServices.purchaseTaxedShop = async (_session, shop, list) => { taxedCalls.push({ shop, list }); };
        const taxedPackets = [];
        const taxedShop = { listId: 42, itemIds: new Set([NG_SOULSHOT]), castleTax: { rate: 10 } };
        const taxedSession = {
            actor: makeActor({ adena: 100000 }),
            activeNpcShop: taxedShop,
            dataSendToMe: (p) => taxedPackets.push(p)
        };
        await Purchase(taxedSession, buildPurchasePacket(99, [[NG_SOULSHOT, 2]]));
        assert.strictEqual(taxedCalls.length, 0, 'taxed NPC shop must reject mismatched listId');
        assert.deepStrictEqual(opcodes(taxedPackets), [0x25]);

        taxedPackets.length = 0;
        await Purchase(taxedSession, buildPurchasePacket(42, [[NG_SOULSHOT, 2]]));
        assert.strictEqual(taxedCalls.length, 1, 'taxed NPC shop with matching listId delegates to CastleServices');
        assert.deepStrictEqual(taxedCalls[0].list, [{ selfId: NG_SOULSHOT, amount: 2 }]);
    } finally {
        World.purchaseItems = originalPurchaseItems;
        CastleServices.purchaseTaxedShop = originalTaxedPurchase;
    }
}

async function testAdminShopValidation() {
    const calls = [];
    const originalPurchaseItems = World.purchaseItems;
    World.purchaseItems = (session, list, purchaseOptions) => { calls.push({ session, list, purchaseOptions }); };
    try {
        const packets = [];
        const session = {
            activeNpcShop: { listId: 1, itemIds: new Set([NG_SOULSHOT]), prices: new Map([[NG_SOULSHOT, 8]]) },
            actor: makeActor({ adena: 0 }),
            dataSendToMe: (p) => packets.push(p)
        };
        AdminShop(session, ['admin-shop', 'epic-jewels']);
        assert.strictEqual(session.activeNpcShop, null, 'opening AdminShop clears stale activeNpcShop');
        assert.strictEqual(packets[0][0], 0x11);
        const listId = packets[0].readInt32LE(5);
        assert(listId > 0 && session.activeAdminShop.listId === listId);

        // Wrong listId is rejected.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(0, [[RING_OF_QUEEN_ANT, 1]]));
        assert.strictEqual(calls.length, 0, 'AdminShop rejects mismatched listId');
        assert.deepStrictEqual(opcodes(packets), [0x25]);

        // Matching listId and catalog item succeeds with free: true.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[RING_OF_QUEEN_ANT, 1]]));
        assert.strictEqual(calls.length, 1, 'AdminShop allows catalog item with matching listId');
        assert.deepStrictEqual(calls[0].purchaseOptions, { free: true });
        calls.length = 0;

        // Item outside the open AdminShop category is rejected and clears activeAdminShop.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[AURAKYRIA_LANCE, 1]]));
        assert.strictEqual(calls.length, 0, 'AdminShop rejects item outside open category');
        assert.deepStrictEqual(opcodes(packets), [0x25]);
        assert.strictEqual(session.activeAdminShop, null);
    } finally {
        World.purchaseItems = originalPurchaseItems;
    }
}

async function testMerchantTradeValidation() {
    const originalBuy = TradeService.buyFromStore;
    const originalRecord = MarketTelemetry.recordTrade;
    const originalSocial = BotSocialMemory.recordTradeCompleted;
    const originalFindProjection = AfkTradeService.findProjection;
    const bought = [];
    TradeService.buyFromStore = async (_actor, store, selfId, qty) => {
        bought.push({ selfId, qty });
        store.items.find((row) => row.selfId === selfId).count -= qty;
        return { qty, name: 'Soulshot: No Grade', totalAdena: qty * 8 };
    };
    MarketTelemetry.recordTrade = () => {};
    BotSocialMemory.recordTradeCompleted = () => Promise.resolve(null);
    try {
        const store = { storeType: 1, revision: 1, items: [{ selfId: NG_SOULSHOT, objectId: 99001, count: 10, price: 8 }] };
        const merchant = {
            fetchId: () => 3000099,
            fetchName: () => 'MerchantBot',
            fetchPrivateStore: () => store,
            fetchPrivateStoreType: () => 1,
            fetchTitle: () => ''
        };
        const actor = makeActor({ adena: 5000 });
        actor.setDestId(merchant.fetchId());
        const packets = [];
        const session = {
            accountId: 'headless_1',
            actor,
            activeNpcShop: { listId: 5, itemIds: new Set([NG_SOULSHOT]), prices: new Map([[NG_SOULSHOT, 8]]) },
            activeAdminShop: { listId: 6, itemIds: new Set([RING_OF_QUEEN_ANT]) },
            dataSendToMe: (p) => packets.push(p)
        };
        AfkTradeService.findProjection = (id) => (Number(id) === merchant.fetchId() ? { actor: merchant } : null);
        Select(session, actor, { id: merchant.fetchId() });
        assert.strictEqual(session.activeNpcShop, null, 'opening merchant trade clears stale activeNpcShop');
        assert.strictEqual(session.activeAdminShop, null, 'opening merchant trade clears stale activeAdminShop');

        // Wrong listId rejected cleanly.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(77, [[NG_SOULSHOT, 2]]));
        assert.strictEqual(bought.length, 0, 'merchant trade rejects wrong listId');
        assert.deepStrictEqual(opcodes(packets), [0x25]);

        // Valid merchant purchase with listId=0 succeeds.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(0, [[NG_SOULSHOT, 2]]));
        assert.deepStrictEqual(bought, [{ selfId: NG_SOULSHOT, qty: 2 }], 'merchant trade succeeds with matching listId');
        assert(packets.some((p) => p[0] === 0x04), 'merchant trade refreshes UserInfo');
        assert(packets.some((p) => p[0] === 0x1b), 'merchant trade refreshes ItemsList');
        assert(packets.some((p) => p[0] === 0x11), 'merchant trade refreshes BuyList');
    } finally {
        TradeService.buyFromStore = originalBuy;
        MarketTelemetry.recordTrade = originalRecord;
        BotSocialMemory.recordTradeCompleted = originalSocial;
        AfkTradeService.findProjection = originalFindProjection;
    }
}

function testPurchaseItemsBoundsAndDefenseInDepth() {
    const awarded = [];
    const fakeWorld = { purchaseItem: (...args) => awarded.push(args) };

    // 1. Direct call without free:true and without explicit prices Map is rejected.
    const noPriceSent = [];
    const noPriceSession = { actor: makeActor({ adena: 100000 }), dataSendToMe: (p) => noPriceSent.push(p) };
    assert.strictEqual(PurchaseItems.call(fakeWorld, noPriceSession, [{ selfId: AURAKYRIA_LANCE, amount: 1 }]), false);
    assert.deepStrictEqual(opcodes(noPriceSent), [0x25]);

    // 2. Price 0 or missing entry in non-free shop is rejected.
    const zeroPriceSent = [];
    const zeroPriceSession = { actor: makeActor({ adena: 100000 }), dataSendToMe: (p) => zeroPriceSent.push(p) };
    assert.strictEqual(
        PurchaseItems.call(fakeWorld, zeroPriceSession, [{ selfId: AURAKYRIA_LANCE, amount: 1 }], { prices: new Map([[AURAKYRIA_LANCE, 0]]) }),
        false
    );
    assert.deepStrictEqual(opcodes(zeroPriceSent), [0x25]);

    // 3. Int32 total cost overflow (single line AND multi-line sum) is rejected before spending Adena.
    const singleOverflowSent = [];
    const singleOverflowActor = makeActor({ adena: 2000000000 });
    assert.strictEqual(
        PurchaseItems.call(
            fakeWorld,
            { actor: singleOverflowActor, dataSendToMe: (p) => singleOverflowSent.push(p) },
            [{ selfId: NG_SOULSHOT, amount: 500000000 }],
            { prices: new Map([[NG_SOULSHOT, 8]]) }
        ),
        false
    );
    assert.deepStrictEqual(opcodes(singleOverflowSent), [0x25]);
    assert.strictEqual(singleOverflowActor.backpack._deleted.length, 0);

    const sumOverflowSent = [];
    const sumOverflowActor = makeActor({ adena: 2000000000 });
    assert.strictEqual(
        PurchaseItems.call(
            fakeWorld,
            { actor: sumOverflowActor, dataSendToMe: (p) => sumOverflowSent.push(p) },
            [{ selfId: NG_SOULSHOT, amount: 200000000 }, { selfId: LESSER_HEAL, amount: 10000000 }],
            { prices: new Map([[NG_SOULSHOT, 8], [LESSER_HEAL, 90]]) }
        ),
        false
    );
    assert.deepStrictEqual(opcodes(sumOverflowSent), [0x25]);
    assert.strictEqual(sumOverflowActor.backpack._deleted.length, 0);

    // 4. Int32 stack sum overflow: existing stack + purchase > MAX_INT32 rejected (even in free AdminShop).
    const existingStackSent = [];
    const existingStackActor = makeActor({
        items: [makeInventoryItem({ id: 9001, selfId: NG_SOULSHOT, amount: 2000000000, stackable: true, mass: 4 })]
    });
    assert.strictEqual(
        PurchaseItems.call(
            fakeWorld,
            { actor: existingStackActor, dataSendToMe: (p) => existingStackSent.push(p) },
            [{ selfId: NG_SOULSHOT, amount: 200000000 }],
            { free: true }
        ),
        false
    );
    assert.deepStrictEqual(opcodes(existingStackSent), [0x25]);

    // 5. Int32 stack sum overflow across duplicate lines in one basket rejected.
    const dupStackSent = [];
    assert.strictEqual(
        PurchaseItems.call(
            fakeWorld,
            { actor: makeActor(), dataSendToMe: (p) => dupStackSent.push(p) },
            [{ selfId: NG_SOULSHOT, amount: 1500000000 }, { selfId: NG_SOULSHOT, amount: 1500000000 }],
            { free: true }
        ),
        false
    );
    assert.deepStrictEqual(opcodes(dupStackSent), [0x25]);
    assert.strictEqual(awarded.length, 0, 'no rejected PurchaseItems call may award items');
}

function testLoadSerializationBounded() {
    const cases = [
        { load: 123, maxLoad: 5000, expectedLoad: 123, expectedMaxLoad: 5000 },
        { load: MAX_INT32, maxLoad: 50000, expectedLoad: MAX_INT32, expectedMaxLoad: 50000 },
        { load: 2500000000, maxLoad: 50000, expectedLoad: 2500000000, expectedMaxLoad: 50000 },
        { load: 10000000000, maxLoad: 10000000000, expectedLoad: 0xffffffff, expectedMaxLoad: 0xffffffff },
        { load: -50, maxLoad: Number.NaN, expectedLoad: 0, expectedMaxLoad: 0 }
    ];

    for (const entry of cases) {
        const actor = makeActor({ load: entry.load, maxLoad: entry.maxLoad });
        const userInfo = ServerResponse.userInfo(actor);
        assert.strictEqual(userInfo[0], 0x04);
        const nameEnd = findUtf16Terminator(userInfo, 21);
        const afterName = nameEnd + 2;
        assert.strictEqual(
            userInfo.readUInt32LE(afterName + 64),
            entry.expectedLoad,
            `UserInfo totalLoad for ${entry.load} must serialize cleanly`
        );
        assert.strictEqual(
            userInfo.readUInt32LE(afterName + 68),
            entry.expectedMaxLoad,
            `UserInfo maxLoad for ${entry.maxLoad} must serialize cleanly`
        );

        const vitals = Actor.vitalsPacket(actor, actor);
        assert.strictEqual(vitals[0], 0x0e);
        const fields = new Map();
        const fieldCount = vitals.readInt32LE(5);
        for (let i = 0; i < fieldCount; i++) {
            fields.set(vitals.readInt32LE(9 + i * 8), vitals.readUInt32LE(13 + i * 8));
        }
        assert.strictEqual(fields.get(0x0e), entry.expectedLoad, `StatusUpdate totalLoad for ${entry.load} must serialize cleanly`);
        assert.strictEqual(fields.get(0x0f), entry.expectedMaxLoad, `StatusUpdate maxLoad for ${entry.maxLoad} must serialize cleanly`);
    }
}

async function testUntaxedNpcProximityStateAndWeightGuards() {
    const NpcObjectIndex = require('../src/GameServer/World/NpcObjectIndex');
    const Sell = invoke('GameServer/Network/Request/Sell');
    const SellShop = invoke('GameServer/World/Generics/NpcBypasses/SellShop');
    const Database = invoke('Database');
    const savedNpc = World.npc;
    const savedPurchaseItem = World.purchaseItem;
    const savedSellItems = Database.sellItemsToNpc;
    const merchant = {
        fetchId: () => 7004999,
        fetchSelfId: () => 7004,
        fetchLocX: () => 1000,
        fetchLocY: () => 2000,
        fetchLocZ: () => -3000,
        isDead: () => false
    };
    World.npc = { spawns: [merchant], grid: {} };
    NpcObjectIndex.reset(World);
    NpcObjectIndex.add(World, merchant);
    let deliveries = 0;
    let sellCommits = 0;
    World.purchaseItem = async () => { deliveries += 1; return true; };
    Database.sellItemsToNpc = async (_charId, lines, validate) => {
        validate();
        sellCommits += 1;
        return {
            sold: lines.map((line) => ({ objectId: line.objectId, amount: line.expectedAmount - line.amount })),
            adena: { id: 570001, amount: 100000 }
        };
    };
    try {
        const sellItem = {
            ...makeInventoryItem({ id: 91001, selfId: LESSER_HEAL, amount: 2, stackable: true, mass: 20 }),
            fetchPrice: () => 40,
            setAmount() {}
        };
        let locX = 1020;
        let dead = false;
        let storeType = 0;
        let load = 100;
        const actor = makeActor({ adena: 100000, items: [sellItem], load: 100, maxLoad: 150 });
        actor.backpack.fetchItemFromSelfId(57).setAmount = () => {};
        actor.fetchLocX = () => locX;
        actor.fetchLocY = () => 2000;
        actor.fetchLocZ = () => -3000;
        actor.isDead = () => dead;
        actor.fetchPrivateStoreType = () => storeType;
        actor.backpack.fetchTotalLoad = () => load;
        const packets = [];
        const session = {
            activeNpcTalk: { objectId: 7004999, selfId: 7004 },
            actor,
            dataSendToMe: (p) => packets.push(p)
        };
        BuyShop(session, ['buy-shop', 'npc']);
        const listId = session.activeNpcShop.listId;
        const sellReq = Buffer.alloc(21);
        sellReq.writeInt32LE(0, 1);
        sellReq.writeInt32LE(1, 5);
        sellReq.writeInt32LE(91001, 9);
        sellReq.writeInt32LE(LESSER_HEAL, 13);
        sellReq.writeInt32LE(1, 17);

        // Overweight basket (load=100, maxLoad=150; 20x NG_SOULSHOT mass=80 > 50 remaining) must be rejected.
        packets.length = 0;
        await Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 20]]));
        assert.strictEqual(deliveries, 0, 'PurchaseItems must enforce actor.fetchMaxLoad()');
        assert.deepStrictEqual(opcodes(packets), [0x25]);

        // Out-of-range merchant, dead, trade, private store, enchant all block untaxed Purchase and Sell.
        const blockedTransitions = [
            () => { locX = 5000; return () => { locX = 1020; }; },
            () => { dead = true; return () => { dead = false; }; },
            () => { session.activeTrade = {}; return () => { session.activeTrade = null; }; },
            () => { storeType = 1; return () => { storeType = 0; }; },
            () => { session.activeEnchantItem = { itemId: 1 }; return () => { session.activeEnchantItem = null; }; }
        ];
        for (const enter of blockedTransitions) {
            const restore = enter();
            await Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 1]]));
            assert.strictEqual(deliveries, 0, 'blocked state/range must reject untaxed NPC Purchase');
            restore();
        }
        // Positive control for untaxed Purchase within range & weight budget.
        await Purchase(session, buildPurchasePacket(listId, [[NG_SOULSHOT, 1]]));
        assert.strictEqual(deliveries, 1, 'positive control: nearby valid untaxed NPC Purchase succeeds');

        // Untaxed NPC Sell guards + positive control.
        SellShop(session, ['sell-shop']);
        for (const enter of blockedTransitions) {
            const restore = enter();
            await Sell(session, sellReq);
            assert.strictEqual(sellCommits, 0, 'blocked state/range must reject untaxed NPC Sell');
            restore();
        }
        await Sell(session, sellReq);
        assert.strictEqual(sellCommits, 1, 'positive control: nearby valid untaxed NPC Sell succeeds');
    } finally {
        World.npc = savedNpc;
        World.purchaseItem = savedPurchaseItem;
        Database.sellItemsToNpc = savedSellItems;
    }
}

async function main() {
    try {
        await testUnshoppedPurchaseRejected();
        await testMalformedPurchasePacketsRejected();
        await testNpcShopValidationAndCastleTax();
        await testAdminShopValidation();
        await testMerchantTradeValidation();
        testPurchaseItemsBoundsAndDefenseInDepth();
        testLoadSerializationBounded();
        await testUntaxedNpcProximityStateAndWeightGuards();
    } finally {
        fs.rmSync(isolated.directory, { recursive: true, force: true });
    }
    console.log('Purchase shop validation and load bound checks passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
