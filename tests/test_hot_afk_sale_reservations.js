const assert = require('assert');
const path = require('path');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
DataCache.init();

const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
const BotManager = invoke('GameServer/Bot/BotManager');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const ShoppingState = invoke('GameServer/Bot/AI/States/ShoppingState');
const TradeService = invoke('GameServer/Bot/TradeService');
const SaleRefusals = require('../src/GameServer/Bot/Economy/MeetingSaleRefusals');

// A hot bot selling loot to an AFK buy order offers only what a store sale
// may take (TradeService.previewSaleToStore): not the materials its craft
// plan reserves, not a pet-locked item.
const VARNISH = 1865;
const STEM = 1864;
const ANIMAL_BONE = 1872;
const npcTalkPath = require.resolve(path.join(__dirname, '../src/GameServer/World/Generics/NpcTalkResponse'));
require(npcTalkPath);

function item(selfId, amount, options = {}) {
    return {
        fetchId: () => options.objectId ?? 700000 + selfId,
        fetchSelfId: () => selfId,
        fetchName: () => `Item ${selfId}`,
        fetchAmount: () => amount,
        fetchEquipped: () => false,
        fetchPetLocked: () => options.petLocked === true
    };
}

// The hot seller stands in Gludio: since 71143511 an ad is answered only over
// a known trip from the bot's own location, which main reads from the bot's
// own position (MarketPricing, the trip reader of a view without one).
const GLUDIO = { locX: -14225, locY: 123540, locZ: -3121 };
const items = [item(57, 1000), item(VARNISH, 10), item(STEM, 10, { petLocked: true }), item(ANIMAL_BONE, 20)];
const bot = {
    fetchId: () => 930001,
    fetchName: () => 'HotSeller',
    fetchLocX: () => GLUDIO.locX,
    fetchLocY: () => GLUDIO.locY,
    fetchLocZ: () => GLUDIO.locZ,
    backpack: { fetchItems: () => items, fetchItemFromSelfId: () => null }
};
const state = {
    characterId: 930001,
    level: 30,
    loc: { ...GLUDIO },
    inventory: { [VARNISH]: { selfId: VARNISH, amount: 10 }, [STEM]: { selfId: STEM, amount: 10 },
        [ANIMAL_BONE]: { selfId: ANIMAL_BONE, amount: 20 } },
    stats: { classId: 0, equipmentPlan: { status: 'active', strategy: 'craft',
        materials: [{ selfId: VARNISH, amount: 10 }] } }
};
const store = {
    storeType: 3,
    afkTrade: true,
    projectionObjectId: 940001,
    items: [VARNISH, STEM, ANIMAL_BONE].map((selfId) => ({ selfId, name: `Item ${selfId}`, count: 50, price: 100 }))
};
const projection = { session: { actor: { fetchName: () => 'Buyer', fetchPrivateStore: () => store } },
    actor: { fetchPrivateStore: () => store } };

const original = {
    findSessionById: BotManager.findSessionById,
    findProjection: AfkTrade.findProjection,
    sellToShop: AfkTrade.sellToShop,
    findBuyOffers: MarketOpportunity.findBuyOffers,
    scheduleRestock: ShoppingState.scheduleRestock,
    npcTalk: require.cache[npcTalkPath].exports
};

async function run() {
    const sold = [];
    BotManager.findSessionById = () => null;
    AfkTrade.findProjection = () => projection;
    AfkTrade.sellToShop = async (_sellerId, _store, selfId, qty) => {
        sold.push(selfId);
        return { totalPrice: qty * 100 };
    };
    MarketOpportunity.findBuyOffers = (selfId) => [{ sourceType: 'afk_bot_buy_store', price: 100, count: 50,
        selfId, sourceName: 'Buyer', locX: 1, locY: 2, locZ: 3, town: 'Gludio',
        projection: { actor: { fetchId: () => 940001 } } }];
    ShoppingState.scheduleRestock = () => {};
    require.cache[npcTalkPath].exports = () => {};

    const session = { actor: bot, plan: 'shopping', shoppingTarget: { actorId: 940001 }, coldLifeState: state };
    await ShoppingState.sellAndRestock(session, bot, null, { say() {} });
    assert.deepStrictEqual(sold, [ANIMAL_BONE],
        'a hot sale to an AFK buy order must skip reserved craft materials and pet-locked items');

    // The bot sells what its decision chose for the record, no more.
    const limited = [];
    AfkTrade.sellToShop = async (_sellerId, _store, selfId, qty) => {
        limited.push([selfId, qty]);
        return { totalPrice: qty * 100 };
    };
    await ShoppingState.sellAndRestock({ actor: bot, plan: 'shopping', shoppingTarget: { actorId: 940001, sale: { [ANIMAL_BONE]: 5 } }, coldLifeState: state },
        bot, null, { say() {} });
    assert.deepStrictEqual(limited, [[ANIMAL_BONE, 5]], 'the decided units only');

    // A sale chosen before the bot selected a symbol must be checked against
    // the current dye reserve when the hot bot finally reaches the buyer.
    const DYE = 4601;
    const dyeBot = { ...bot, backpack: { fetchItems: () => [item(DYE, 50)] } };
    const dyeState = { ...state, inventory: { [DYE]: { selfId: DYE, amount: 50 } },
        stats: { classId: 55, hennas: [], wishFocus: ['henna:157', 0, 0] } };
    store.items.push({ selfId: DYE, name: 'Dye', count: 50, price: 100 });
    limited.length = 0;
    await ShoppingState.sellAndRestock({ actor: dyeBot, plan: 'shopping', shoppingTarget: { actorId: 940001, sale: { [DYE]: 50 } }, coldLifeState: dyeState },
        dyeBot, null, { say() {} });
    assert.deepStrictEqual(limited, [], 'a stale held sale cannot take the newly selected symbol dye');
    assert.deepStrictEqual(TradeService.sellableActorItems(dyeBot, { ...dyeState,
        stats: { ...dyeState.stats, wishFocus: ['stock:shots', 0, 0] } }).map(row => row.fetchSelfId()), [DYE],
    'dropping the symbol releases the stack to the normal sale path');
    store.items.pop();

    // The buyer search of a shopping or companion bot weighs the same items,
    // by the cold bots' sale decision: buy ads in Gludio for all three, the
    // reserved varnish and the pet-locked stems paying the most.
    [[VARNISH, 10000], [STEM, 10000], [ANIMAL_BONE, 3000]].forEach(([selfId, price], index) => AfkTrade.refreshRecord({
        id: 941001 + index, ownerId: 941000 + index, ownerName: 'Buyer', ownerAccount: `bot_${941000 + index}`, kind: 'buy_ad',
        storeType: AfkTrade.BUY, status: 'active', town: 'Gludio', title: '', revision: 1, expiresAt: 0,
        locX: 1, locY: 2, locZ: 3, appearance: {},
        lines: [{ id: 9410010 + index, selfId, name: `Item ${selfId}`, count: 50, price, enchant: 0 }] }));
    try {
        const best = TradeService.findAfkBuyerForActor(bot, { name: 'Gludio' }, state, { now: 1800000000000 });
        assert.deepStrictEqual(best?.sale, { [ANIMAL_BONE]: 20 }, 'the AFK buyer search must weigh only sellable items');
        assert.strictEqual(best.score, 20 * 3000);
    } finally {
        AfkTrade._resetForTests();
    }

    const GEAR = 18;
    const gearBot = { ...bot, backpack: { fetchItems: () => [950011, 950012, 950013]
        .map(objectId => item(GEAR, 1, { objectId })) } };
    const gearState = { ...state, phase: 'hot', activity: 'shopping', currentRegion: 'Gludio',
        inventory: {}, stats: { classId: 0 } };
    const bid = { id: 950020, ownerId: 950021, ownerName: 'Buyer', ownerAccount: 'bot_950021', kind: 'buy_ad',
        custodyPolicy: 1, storeType: AfkTrade.BUY, status: 'active', town: 'Gludio', title: '', revision: 1, expiresAt: 0,
        ...GLUDIO, appearance: {}, lines: [{ id: 950022, selfId: GEAR, name: 'Gear', count: 3, price: 100000, enchant: 0 }] };
    AfkTrade.refreshRecord(bid);
    const Pricing = invoke('GameServer/Bot/Economy/PriceDecision'), choose = Pricing.chooseByValue;
    try {
        Pricing.chooseByValue = choices => choices.find(option => option.action === 'ad') || null;
        const select = () => TradeService.findAfkBuyerForActor(gearBot, { name: 'Gludio' }, gearState, { now: 1800000000000 });
        const selected = select();
        assert.deepStrictEqual(selected?.sale, { [GEAR]: 3 }, 'the bid initially attracts all three copies');
        const board = AfkTrade.boardIndex(), quote = board.records.get(bid.id)[0];
        let submitted;
        AfkTrade.sellToShop = async (id, _store, selfId, quantity) => {
            assert.strictEqual(selfId, GEAR);
            submitted = quantity;
            SaleRefusals.remember(board, quote, quantity, id, board.itemFingerprint(selfId));
            throw Error('trade_meeting_sale_changed');
        };
        const target = { ...MarketOpportunity.offerTarget(selected.offer, 'Gludio'), sale: selected.sale };
        await ShoppingState.sellAndRestock({ actor: gearBot, plan: 'shopping', shoppingTarget: target, coldLifeState: gearState },
            gearBot, null, { say() {} });
        assert.strictEqual(submitted, 1, 'hot execution sends the first object alone');
        assert.strictEqual(select(), null, 'a refusal for that object stops the aggregated lot from choosing the same bid');
    } finally {
        Pricing.chooseByValue = choose;
        SaleRefusals.clear();
        AfkTrade._resetForTests();
    }

    // Consigned gnomeStock TOCTOU guards on hot execution paths:
    // 1. findAfkBuyerForActor rejects sub-floor BUY ads and accepts >= floor bids.
    // 2. TradeService.previewSaleToStore refuses a live player buy store repriced below gnomeFloor.
    // 3. ShoppingState.sellInventoryToAfk refuses an AFK buy shop repriced below gnomeFloor on arrival.
    const FLAMBERGE = 71;
    const flamFloor = ItemDisposition.gnomeFloor(
        { stats: { gnomeStock: { [FLAMBERGE]: { cost: 1, ceiling: 10, owed: 1 } } } },
        FLAMBERGE
    );
    assert(flamFloor > 1000000, `Flamberge consigned liquidation floor is > 1M (${flamFloor})`);
    const consignedState = {
        ...state,
        level: 50,
        phase: 'hot',
        activity: 'shopping',
        currentRegion: 'Gludio',
        inventory: {},
        stats: { classId: 57, gnomeStock: { [FLAMBERGE]: { cost: flamFloor, ceiling: flamFloor + 200000, owed: 1 } } }
    };
    const equippedWeapon = { ...item(162, 1, { objectId: 960000 }), fetchEquipped: () => true };
    const consignedBot = {
        ...bot,
        fetchLevel: () => 50,
        fetchClassId: () => 57,
        session: { botSession: true, accountId: 'bot_940002', coldLifeState: consignedState },
        backpack: { fetchItems: () => [equippedWeapon, item(FLAMBERGE, 1, { objectId: 960001 })] }
    };
    const playerBuyStore = {
        kind: 'player',
        storeType: 3,
        items: [{ selfId: FLAMBERGE, name: 'Flamberge', count: 1, price: 1, enchant: 0 }]
    };
    const richBuyer = { backpack: { fetchTotalAdena: () => 50000000 } };
    assert.strictEqual(
        TradeService.previewSaleToStore(consignedBot, playerBuyStore, { buyerActor: richBuyer, state: consignedState, sale: { [FLAMBERGE]: 1 } }).itemCount,
        0,
        'hot previewSaleToStore blocks consigned sale into sub-floor live player buy store (bait-and-switch TOCTOU)'
    );
    assert.strictEqual(
        TradeService.previewSaleToStore(consignedBot, playerBuyStore, { buyerActor: richBuyer, sale: { [FLAMBERGE]: 1 } }).itemCount,
        0,
        'hot previewSaleToStore falls back to actor.session.coldLifeState when options.state is omitted'
    );
    playerBuyStore.items[0].price = flamFloor;
    assert.strictEqual(
        TradeService.previewSaleToStore(consignedBot, playerBuyStore, { buyerActor: richBuyer, state: consignedState, sale: { [FLAMBERGE]: 1 } }).itemCount,
        1,
        'hot previewSaleToStore allows consigned sale at >= gnomeFloor'
    );

    const lowAfkBid = {
        id: 960010, ownerId: 960011, ownerName: 'LowBuyer', ownerAccount: 'bot_960011', kind: 'shop',
        custodyPolicy: 0, storeType: AfkTrade.BUY, status: 'active', town: 'Gludio', title: '', revision: 1, expiresAt: 0,
        ...GLUDIO, appearance: {}, lines: [{ id: 960012, selfId: FLAMBERGE, name: 'Flamberge', count: 1, price: flamFloor - 1, enchant: 0 }]
    };
    AfkTrade.refreshRecord(lowAfkBid);
    try {
        Pricing.chooseByValue = choices => choices.find(option => option.action === 'ad') || choices[0] || null;
        assert.strictEqual(
            TradeService.findAfkBuyerForActor(consignedBot, { name: 'Gludio' }, consignedState, { now: 1800000000000 }),
            null,
            'hot findAfkBuyerForActor rejects sub-floor AFK BUY shop for consigned stock'
        );
        const soldCalls = [];
        AfkTrade.sellToShop = async (sellerId, targetStore, selfId, quantity, opts) => {
            assert.strictEqual(sellerId, consignedBot.fetchId());
            assert(targetStore);
            soldCalls.push([selfId, quantity, opts.expectedPrice]);
            return { totalPrice: quantity * opts.expectedPrice, coldState: consignedState };
        };
        // Simulate hot bot arriving after AFK buy shop repriced below floor mid-walk.
        await ShoppingState.sellAndRestock(
            { actor: consignedBot, plan: 'shopping', shoppingTarget: { recordId: lowAfkBid.id, sale: { [FLAMBERGE]: 1 } }, coldLifeState: consignedState },
            consignedBot, null, { say() {} }
        );
        assert.deepStrictEqual(soldCalls, [], 'hot sellInventoryToAfk blocks sub-floor AFK buy shop on arrival');

        AfkTrade.refreshRecord({
            ...lowAfkBid, revision: 2,
            lines: [{ id: 960012, selfId: FLAMBERGE, name: 'Flamberge', count: 1, price: flamFloor, enchant: 0 }]
        });
        const validSelected = TradeService.findAfkBuyerForActor(consignedBot, { name: 'Gludio' }, consignedState, { now: 1800000000000 });
        assert.deepStrictEqual(validSelected?.sale, { [FLAMBERGE]: 1 }, 'hot findAfkBuyerForActor accepts >= floor AFK BUY shop');
        await ShoppingState.sellAndRestock(
            { actor: consignedBot, plan: 'shopping', shoppingTarget: { recordId: lowAfkBid.id, sale: { [FLAMBERGE]: 1 } }, coldLifeState: consignedState },
            consignedBot, null, { say() {} }
        );
        assert.deepStrictEqual(soldCalls, [[FLAMBERGE, 1, flamFloor]], 'hot sellInventoryToAfk executes when live AFK buy price >= floor');
    } finally {
        Pricing.chooseByValue = choose;
        AfkTrade._resetForTests();
    }
}

run().then(() => console.log('Hot AFK sale reservation checks passed'))
    .catch((error) => { console.error(error); process.exitCode = 1; })
    .finally(() => {
        BotManager.findSessionById = original.findSessionById;
        AfkTrade.findProjection = original.findProjection;
        AfkTrade.sellToShop = original.sellToShop;
        MarketOpportunity.findBuyOffers = original.findBuyOffers;
        ShoppingState.scheduleRestock = original.scheduleRestock;
        require.cache[npcTalkPath].exports = original.npcTalk;
    });
