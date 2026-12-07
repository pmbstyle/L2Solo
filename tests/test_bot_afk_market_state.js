const assert = require('assert');
const { useRate } = require('./helpers/progressionRate');
const fs = require('fs');
const path = require('path');
const fixtureDirectory = require('node:os').tmpdir() + '/l2solo-afk-state-' + require('node:crypto').randomUUID();
fs.mkdirSync(fixtureDirectory);
const databasePath = path.join(fixtureDirectory, 'world.sqlite');
const historyPath = path.join(fixtureDirectory, 'history.sqlite');
const fixtureConfig = path.join(fixtureDirectory, 'fixture.ini');
const defaultConfig = fs.readFileSync(path.resolve('config/default.ini'), 'utf8');
const laterSections = defaultConfig.indexOf('[AuthServer]'); assert(laterSections > 0);
fs.writeFileSync(fixtureConfig, `[Database]\npath = ${databasePath}\nhistoryPath = ${historyPath}\n\n${defaultConfig.slice(laterSections)}`);
process.env.L2NODE_CONFIG_FILE = fixtureConfig; delete process.env.L2NODE_SHARED_CONFIG_FILE;
require('./helpers/databaseIsolation');
require('../src/Global');
assert.strictEqual(options.default.Database.path, databasePath);
assert.strictEqual(options.default.Database.historyPath, historyPath);
console.log('Isolated native paths:', databasePath, historyPath);

const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
const BotAfkMarket = invoke('GameServer/Bot/Economy/BotAfkMarketService');
const BotAfkTradeChat = invoke('GameServer/Bot/Economy/BotAfkTradeChat');
const BotManager = invoke('GameServer/Bot/BotManager');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const ListingPolicy = invoke('GameServer/Bot/Economy/MarketListingPolicy');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const MarketSnapshot = invoke('GameServer/Bot/Economy/MarketSnapshot');
const MarketTownPolicy = invoke('GameServer/Bot/Economy/MarketTownPolicy');
const MarketCounters = invoke('GameServer/Bot/Economy/MarketCounters');
const Negotiation = invoke('GameServer/Bot/Economy/BotNegotiationService');
const World = invoke('GameServer/World/World');
const originalEvaluate = ListingPolicy.evaluate;
const originalShopTown = MarketTownPolicy.shopTown;
const townChoices = [];
MarketTownPolicy.shopTown = (...args) => {
    const town = originalShopTown(...args);
    townChoices.push(town);
    return town;
};

function character(name) {
    return { name, race: 0, classId: 0, maxHp: 100, maxMp: 100,
        sex: 0, face: 0, hair: 0, hairColor: 0,
        locX: -84700, locY: 244200, locZ: -3730 };
}

function amount(rows, selfId) {
    return rows.filter((row) => Number(row.selfId) === Number(selfId))
        .reduce((sum, row) => sum + Number(row.amount), 0);
}

async function run() {
    for (const suffix of ['', '-wal', '-shm']) fs.rmSync(databasePath + suffix, { force: true });
    Database.init();
    DataCache.init();
    World.user = { sessions: [], revision: 0 };
    await LifeState.init();

    await Database.createAccount('bot_afk_state_owner', 'pw');
    await Database.createAccount('afk_state_customer', 'pw');
    const ownerId = Number((await Database.createCharacter('bot_afk_state_owner', character('RemoteTrader'))).insertId);
    const customerId = Number((await Database.createCharacter('afk_state_customer', character('Customer'))).insertId);
    const stockId = Number((await Database.setItem(ownerId, {
        selfId: 1865, name: 'Varnish', amount: 30, enchant: 0, equipped: false, slot: 0
    })).insertId);
    await Database.setItem(ownerId, { selfId: 57, name: 'Adena', amount: 10000000,
        enchant: 0, equipped: false, slot: 0 });
    await Database.setItem(customerId, { selfId: 57, name: 'Adena', amount: 10000,
        enchant: 0, equipped: false, slot: 0 });
    const cWeapon = DataCache.items.find((item) => item?.etc?.rank === 'c'
        && item.template?.kind?.startsWith('Weapon.') && Number(item.template?.price || 0) > 1000);
    assert(cWeapon);
    const customerStockId = Number((await Database.setItem(customerId, {
        selfId: cWeapon.selfId, name: cWeapon.template.name, amount: 1,
        enchant: 0, equipped: false, slot: cWeapon.etc.slot
    })).insertId);
    const inventory = LifeState.inventorySummaryFromItems(await Database.fetchItems(ownerId));
    const hunting = await LifeState.upsertState({
        characterId: ownerId, accountName: 'bot_afk_state_owner', name: 'RemoteTrader',
        phase: 'cold', activity: 'hunting', level: 45, adena: amount(await Database.fetchItems(ownerId), 57),
        loc: { locX: -84700, locY: 244200, locZ: -3730 },
        currentRegion: 'Talking Island', inventory,
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
        stats: { generatedCold: true, money: [36000, 0, 0, 0] }, timing: {}
    }, 'test_bot_afk_hunting');
    assert(hunting);
    ListingPolicy.evaluate = () => ({ listings: [{ selfId: 1865, name: 'Varnish',
        count: 21, price: 100, rank: 'none' }] });
    const sellGoal = { type: 'sell_inventory', status: 'active',
        plan: { expectedBenefit: 'market_sale_inventory' } };
    // A shop opens at a market visit in the town the bot chose (group C);
    // from then on the bot reviews it from afar.
    assert.strictEqual(BotAfkMarket.canTradeRemotely(hunting, sellGoal), false, 'no shop is opened from afar');
    await BotAfkMarket.listOnBoard({ ...hunting, activity: 'shopping',
        stats: { ...hunting.stats, shopTown: { town: 'Talking Island', at: 1 } } });
    const opened = { state: LifeState.snapshot(ownerId), shop: AfkTrade.findOwnerProjection(ownerId).shop };
    assert.strictEqual(BotAfkMarket.canTradeRemotely(opened.state, sellGoal), true);
    assert.strictEqual(opened.shop.storeType, AfkTrade.SELL);
    // The build's sale trip sells to the NPC buyback, which the shop cannot make:
    // the shop owner still leaves the hunt for it (x1 run: 171537 trips refused in 2 h).
    assert(invoke('GameServer/Bot/Goals/GoalExecutor').beginMarketTravel({ ...opened.state, activity: 'hunting' },
        { ...sellGoal, plan: { ...sellGoal.plan, marketTown: 'Talking Island' } }), 'a shop owner still takes its sale trip');
    assert.strictEqual(Number(opened.shop.expiresAt), 0, 'the shop has no deadline: it closes by events (the board)');
    assert.strictEqual(opened.shop.town, 'Talking Island');
    assert.strictEqual(MarketSnapshot.snapshot().dynamic.wts, 1,
        'world status should count bot AFK shops');
    assert.strictEqual(amount(await Database.fetchItems(ownerId), 1865), 9);
    assert.strictEqual(AfkTrade.offers(1865, AfkTrade.SELL)[0].sourceType, 'afk_bot_store');
    assert.strictEqual(AfkTrade.offers(1865, AfkTrade.SELL)[0].playerPriority, false);
    assert.strictEqual(MarketOpportunity.bestOffer(1865, { town: 'Talking Island',
        buyerCharacterId: customerId })?.sourceType, 'afk_bot_store',
    'bot purchase planning must see a persistent AFK listing');
    const remotePlayer = { accountId: 'afk_state_customer', dataSendToMe() {}, actor: {
        fetchId: () => customerId, fetchName: () => 'Customer', fetchIsOnline: () => true,
        fetchLocX: () => 900000, fetchLocY: () => 900000, fetchLocZ: () => 0
    } };
    const remoteQuote = Negotiation.quoteItem(AfkTrade.findOwnerProjection(ownerId).session,
        remotePlayer, 1865, 1, 100);
    assert.strictEqual(remoteQuote.ok, true, 'shop owner must negotiate without leaving the hunt');
    assert.strictEqual(Negotiation.declinePrice(AfkTrade.findOwnerProjection(ownerId).session,
        remotePlayer).ok, true);
    assert.strictEqual(await BotAfkMarket.reconcile(opened.state, sellGoal).then((result) => result.changed), false);

    await Database.setItem(ownerId, { selfId: 1865, name: 'Varnish', amount: 2,
        enchant: 0, equipped: false, slot: 0 });
    const withLoot = await LifeState.syncExternalInventory(ownerId, 'test_new_loot', LifeState.snapshot(ownerId));
    ListingPolicy.evaluate = () => ({ listings: [{ selfId: 1865, name: 'Varnish',
        count: 23, price: 100, rank: 'none' }] });
    const refreshed = await BotAfkMarket.reconcile(withLoot, sellGoal);
    assert.strictEqual(refreshed.changed, true, 'new loot should refresh the same persistent shop');
    assert.strictEqual(refreshed.shop.lines[0].count, 23);
    assert.strictEqual((await Database.fetchAfkTradeShops(ownerId)).length, 1);
    // Firing the personal shot moves no listing (it is never one): the review
    // keeps the shop without judging the bag again, nor when the shots rise (the
    // kit's rates do not move with the bag), until another stack moves.
    let evaluations = 0;
    const counted = ListingPolicy.evaluate;
    ListingPolicy.evaluate = (...args) => { evaluations++; return counted(...args); };
    const armed = async (shots, extra = {}) => {
        const current = LifeState.snapshot(ownerId);
        const state = await LifeState.upsertState({ ...current, inventory: { ...current.inventory, ...extra,
            1: { selfId: 1, name: 'Short Sword', amount: 1, equipped: true, equippedCount: 1, equippedSlots: [7], slot: 7, kind: 'Weapon.Sword', rank: 'none' },
            1835: { selfId: 1835, name: 'Soulshot: No Grade', amount: shots, stackable: true } },
        stats: { ...current.stats, kitRates: [1835, 0.001, 0, 1061, 0, 0, 1, 2, 1],
            earning: { ...current.stats.earning, shotsPerHour: 500, potionsPerHour: 5 } } }, 'test_shots');
        return BotAfkMarket.reconcile(state, sellGoal);
    };
    await armed(500);
    const before = evaluations;
    assert.strictEqual((await armed(430)).changed, false);
    assert.strictEqual(evaluations, before, 'fired shots do not judge the bag again');
    await armed(520);
    assert.strictEqual(evaluations, before, 'shots rising past the build\'s count do not judge it again');
    await armed(520, { 1866: { selfId: 1866, name: 'Suede', amount: 3, stackable: true } });
    assert.strictEqual(evaluations, before + 1, 'another stack judges it again');
    ListingPolicy.evaluate = counted;
    const originalFindHot = BotManager.findSessionByName;
    BotManager.findSessionByName = (name) => name === 'RemoteTrader'
        ? { actor: { fetchId: () => ownerId } } : null;
    try {
        const smallOffer = BotAfkTradeChat.parse(LifeState.snapshot(ownerId),
            'offer 90 Adena for Varnish x1', remotePlayer);
        assert.strictEqual((await BotAfkTradeChat.handle(remotePlayer,
            LifeState.snapshot(ownerId), smallOffer)).ok, true, 'one material reaches ordinary negotiation');
        Negotiation.declinePrice(AfkTrade.findOwnerProjection(ownerId).session, remotePlayer);
        const invalidOffer = { ...smallOffer, quantity: 0 };
        const invalidReply = await BotAfkTradeChat.handle(remotePlayer, LifeState.snapshot(ownerId), invalidOffer);
        assert.strictEqual(invalidReply.reason, 'invalid_shop_offer');
        assert.match(invalidReply.reply, /positive whole quantity/);
        assert.strictEqual(await World.messageBotByName(remotePlayer, remotePlayer.actor,
            'RemoteTrader', 'offer 2200 Adena for Varnish x22'), true);
        assert.strictEqual(await World.messageBotByName(remotePlayer, remotePlayer.actor,
            'RemoteTrader', 'accept'), true);
    } finally {
        BotManager.findSessionByName = originalFindHot;
    }
    assert.strictEqual(AfkTrade.findOwnerProjection(ownerId).actor.fetchPrivateStore().items[0].count, 22);
    assert.strictEqual(AfkTrade.findOwnerProjection(ownerId).actor.fetchPrivateStore().items[0].price, 100);
    assert.strictEqual(LifeState.snapshot(ownerId).activity, 'hunting');

    const bought = await AfkTrade.buyFromShop(customerId,
        AfkTrade.findOwnerProjection(ownerId).actor.fetchPrivateStore(), 1865, 1);
    assert.strictEqual(bought.amount, 1);
    assert.strictEqual(LifeState.snapshot(ownerId).activity, 'hunting');
    assert.strictEqual(LifeState.snapshot(ownerId).adena, 10000000, 'the far owner\'s row waits for its own commit');
    assert.deepStrictEqual(Database.boardSettlementOwners(), [ownerId], 'its price waits on the board');

    const buyGoal = { type: 'upgrade_gear', status: 'active',
        target: { itemId: cWeapon.selfId, itemName: cWeapon.template.name },
        plan: { expectedBenefit: 'market_search_for_weapon', marketTown: 'Giran' } };
    // A buy goal's bid (its build's plan row, posted by main) opens a buy ad on
    // the board beside the shop: the bot sells and buys at once; the shop and
    // its stock stay.
    const bidPlan = (state, goal) => ({ buyShop: AfkTrade.BUY, buyAds: invoke('GameServer/Bot/Economy/BuyAdPolicy')
        .linesFor(state, goal, { watchList: [], board: AfkTrade.boardIndex() }).map(line => [line.selfId, line.count, line.price]) });
    const postBid = async goal => {
        const posted = await BotAfkMarket.executePlan(LifeState.snapshot(ownerId), bidPlan(LifeState.snapshot(ownerId), goal),
            { reviewGoal: false });
        return { state: posted.state, shop: AfkTrade.ownerRecords(ownerId).find(record => record.kind === 'buy_ad') };
    };
    const varnishBefore = amount(await Database.fetchItems(ownerId), 1865);
    const switched = await postBid(buyGoal);
    assert.strictEqual(switched.state.activity, 'hunting');
    assert.strictEqual(switched.shop.storeType, AfkTrade.BUY);
    assert.strictEqual(switched.shop.kind, 'buy_ad');
    assert.strictEqual(switched.shop.town, MarketTownPolicy.targetTownForItems(LifeState.snapshot(ownerId), [{ selfId: cWeapon.selfId }]), 'new bids use their item fallback without fabricating sale receipts');
    assert.strictEqual(MarketSnapshot.snapshot().dynamic.wtb, 1);
    assert.strictEqual((await Database.fetchAfkTradeShops(ownerId)).length, 2, 'the shop and the buy ad');
    assert(AfkTrade.findOwnerProjection(ownerId), 'the shop still stands');
    assert.strictEqual(amount(await Database.fetchItems(ownerId), 1865), varnishBefore,
        'a buy ad leaves the shop\'s stock where it is');
    assert.strictEqual(AfkTrade.offers(cWeapon.selfId, AfkTrade.BUY)[0].sourceType, 'afk_bot_buy_store');
    assert.strictEqual(await BotAfkMarket.reconcile(switched.state, buyGoal).then((result) => result.changed), false);
    const walletBeforeReprice = LifeState.snapshot(ownerId).adena;
    const repriced = await AfkTrade.repriceBot(ownerId, switched.shop.lines[0].id,
        Number(switched.shop.lines[0].price) - 1, switched.shop.revision);
    assert.strictEqual(repriced.escrowAdena, 0, 'a conditional bid has no escrow to refund on a price edit');
    assert.strictEqual(LifeState.snapshot(ownerId).adena, walletBeforeReprice, 'changing willingness does not create adena');
    await assert.rejects(AfkTrade.repriceBot(ownerId, repriced.lines[0].id,
        Number(repriced.lines[0].price) - 1, switched.shop.revision), /afk_trade_shop_changed/);

    const sellShop = AfkTrade.findOwnerProjection(ownerId).shop;
    await assert.rejects(Database.createAfkTradeShop(ownerId, {
        replace: true, storeType: AfkTrade.SELL,
        lines: [{ objectId: stockId, selfId: 1865, count: 999, price: 1 }]
    }));
    assert.deepStrictEqual((await Database.fetchAfkTradeShops(ownerId)).map((shop) => shop.id), [sellShop.id, repriced.id],
        'failed remote update must leave the prior shop and escrow intact');

    AfkTrade._resetForTests();
    assert.strictEqual(await AfkTrade.init(), 2);
    assert(AfkTrade.findOwnerProjection(ownerId), 'shop state must restore after restart');
    const beforeRemote = await Promise.all([Database.fetchItems(ownerId), Database.fetchItems(customerId)]);
    await assert.rejects(AfkTrade.sellToShop(customerId, AfkTrade.recordStore(repriced.id), cWeapon.selfId, 1,
        { objectId: customerStockId }), /trade_meeting_player_at_point/,
    'a conditional bid cannot buy from a remote player without final confirmation');
    assert.deepStrictEqual(await Promise.all([Database.fetchItems(ownerId), Database.fetchItems(customerId)]), beforeRemote,
        'refused remote consent moves no physical goods or money');
    assert.strictEqual((await Database.fetchAfkTradeShops(ownerId)).find(row => row.id === repriced.id).lines[0].count, 1,
        'a refusal preserves the public conditional quantity');
    const history = await Database.readHistory([
        `SELECT channel, sourceType FROM market_trades ORDER BY id`, []
    ]);
    assert.deepStrictEqual(history.map((row) => row.sourceType), ['afk_bot_store'],
        'neither editing a conditional bid nor refusing remote consent fabricates a trade');
    // A separate physical acquisition (for example ordinary loot) completes
    // the target. Its inventory event must close the now-obsolete advert.
    await Database.setItem(ownerId, { selfId: cWeapon.selfId, name: cWeapon.template.name,
        amount: 1, enchant: 0, equipped: false, slot: 0 });
    await LifeState.syncExternalInventory(ownerId, 'test_actual_gear_acquired', LifeState.snapshot(ownerId));
    // A review on main leaves the bid; the economy build's next plan, without the item, takes it back.
    await BotAfkMarket.reconcile(LifeState.snapshot(ownerId), buyGoal);
    assert.deepStrictEqual((await Database.fetchAfkTradeShops(ownerId)).map((shop) => shop.kind), ['shop', 'buy_ad']);
    await BotAfkMarket.executePlan(LifeState.snapshot(ownerId), { buyAds: [], buyShop: 0 }, { reviewGoal: false });
    assert.strictEqual(LifeState.snapshot(ownerId).activity, 'hunting');
    assert.strictEqual(Number(LifeState.snapshot(ownerId).inventory[cWeapon.selfId]?.amount), 1);
    assert.deepStrictEqual((await Database.fetchAfkTradeShops(ownerId)).map((shop) => shop.kind), ['shop'],
        'the next build closes only the obsolete conditional buy advert');

    const dGradeGoal = { type: 'upgrade_gear', status: 'active',
        target: { itemId: 45, itemName: 'Bone Helmet', adena: 1000000 },
        plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Giran', priceSource: 'offer' } };
    const choicesBefore = townChoices.length;
    const dGradeBuyer = await postBid(dGradeGoal);
    assert(dGradeBuyer.shop, 'the purchase bid opens');
    assert.strictEqual(townChoices.length, choicesBefore, 'a purchase bid never invokes a sale-income town roll');
    assert.strictEqual(dGradeBuyer.shop.town, MarketTownPolicy.targetTownForItems(LifeState.snapshot(ownerId), [{ selfId: 45 }]),
        'an unsupported new purchase bid keeps the declared grade fallback');
    await BotAfkMarket.withdraw(ownerId);

    await Database.createAccount('bot_afk_second_seller', 'pw');
    await Database.createAccount('bot_afk_second_buyer', 'pw');
    const sellerId = Number((await Database.createCharacter('bot_afk_second_seller', character('SecondSeller'))).insertId);
    const buyerId = Number((await Database.createCharacter('bot_afk_second_buyer', character('SecondBuyer'))).insertId);
    const sellerStockId = Number((await Database.setItem(sellerId, { selfId: 1865, name: 'Varnish',
        amount: 1, enchant: 0, equipped: false, slot: 0 })).insertId);
    await Database.setItem(buyerId, { selfId: 57, name: 'Adena', amount: 200,
        enchant: 0, equipped: false, slot: 0 });
    const stall = { town: 'Giran', locX: 81000, locY: 148000, locZ: -3466,
        appearance: { model: character('SecondTrader') } };
    await AfkTrade.publishBot(buyerId, { ...stall, storeType: AfkTrade.BUY, title: 'WTB Varnish',
        lines: [{ selfId: 1865, name: 'Varnish', count: 1, price: 200, stackable: true }] });
    await AfkTrade.publishBot(sellerId, { ...stall, town: 'Dion', locX: 16308,
        locY: 143760, locZ: -2888, storeType: AfkTrade.SELL, title: 'Varnish',
        lines: [{ objectId: sellerStockId, selfId: 1865, name: 'Varnish',
            count: 1, price: 150, stackable: true }] });
    // A bot's ask in Dion and a bid in Giran cross, but nobody travelled:
    // both stand (E45). The buyer that comes to Dion buys in person.
    assert.strictEqual((await Database.fetchAfkTradeShops(sellerId)).length, 1, 'the ask in Dion stands');
    assert.strictEqual((await Database.fetchAfkTradeShops(buyerId)).length, 1, 'the bid in Giran stands');
    await AfkTrade.stop(buyerId);
    await AfkTrade.buyFromShop(buyerId, AfkTrade.findOwnerProjection(sellerId).actor.fetchPrivateStore(), 1865, 1);
    assert.strictEqual((await Database.fetchAfkTradeShops(sellerId)).length, 0);
    assert.strictEqual(amount(await Database.fetchItems(sellerId), 57), 150);
    assert.strictEqual(amount(await Database.fetchItems(buyerId), 57), 50);
    assert.strictEqual(amount(await Database.fetchItems(buyerId), 1865), 1);
    const crossTownTrade = await Database.readHistory([
        'SELECT town, unitPrice FROM market_trades WHERE sellerCharacterId = ? AND buyerCharacterId = ? ORDER BY id DESC LIMIT 1',
        [sellerId, buyerId]
    ]);
    assert.deepStrictEqual(crossTownTrade, [{ town: 'Dion', unitPrice: 150 }],
        'the trade journal must record the seller town and executed ask');

    await Database.createAccount('bot_afk_fallback', 'pw');
    const fallbackId = Number((await Database.createCharacter('bot_afk_fallback', character('FallbackSeller'))).insertId);
    await Database.setItem(fallbackId, { selfId: 1865, name: 'Varnish', amount: 20,
        enchant: 0, equipped: false, slot: 0 });
    const fallbackState = await LifeState.upsertState({
        characterId: fallbackId, accountName: 'bot_afk_fallback', name: 'FallbackSeller',
        phase: 'cold', activity: 'hunting', level: 45, adena: 0,
        loc: { locX: -84700, locY: 244200, locZ: -3730 },
        currentRegion: 'Talking Island',
        inventory: LifeState.inventorySummaryFromItems(await Database.fetchItems(fallbackId)),
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
        stats: { generatedCold: true }, timing: {}
    }, 'test_bot_afk_fallback');
    ListingPolicy.evaluate = () => ({ listings: [] });
    const fallback = await BotAfkMarket.reconcile(fallbackState, sellGoal);
    assert.strictEqual(fallback.changed, false, 'material fallback must not bypass listing policy');
    assert.strictEqual(AfkTrade.findOwnerProjection(fallbackId), null);
    assert.strictEqual(amount(await Database.fetchItems(fallbackId), 1865), 20);

    ListingPolicy.evaluate = originalEvaluate;
    await Database.createAccount('bot_afk_surplus_gear', 'pw');
    const surplusOwnerId = Number((await Database.createCharacter('bot_afk_surplus_gear',
        character('SurplusSeller'))).insertId);
    const surplusItemId = Number((await Database.setItem(surplusOwnerId, {
        selfId: 45, name: 'Bone Helmet', amount: 1, enchant: 0,
        equipped: false, slot: 0
    })).insertId);
    await Database.setItem(surplusOwnerId, {
        selfId: 45, name: 'Bone Helmet', amount: 1, enchant: 0,
        equipped: true, slot: 6
    });
    await LifeState.upsertState({
        characterId: surplusOwnerId, accountName: 'bot_afk_surplus_gear', name: 'SurplusSeller',
        phase: 'cold', activity: 'hunting', level: 40, adena: 0,
        loc: { locX: -84700, locY: 244200, locZ: -3730 },
        currentRegion: 'Talking Island',
        inventory: LifeState.inventorySummaryFromItems(await Database.fetchItems(surplusOwnerId)),
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
        stats: { generatedCold: true }, timing: {}
    }, 'test_bot_afk_surplus');
    await AfkTrade.publishBot(surplusOwnerId, {
        storeType: AfkTrade.SELL, title: 'Bone Helmet', town: 'Gludio',
        locX: -14900, locY: 123000, locZ: -3100,
        appearance: { model: character('SurplusSeller') },
        lines: [{ objectId: surplusItemId, selfId: 45, name: 'Bone Helmet',
            count: 1, price: 23223, stackable: false }]
    });
    assert.strictEqual(amount(await Database.fetchItems(surplusOwnerId), 45), 1,
        'the equipped helmet remains with the bot while its duplicate is for sale');
    // Group E: buyers of its kind on the board keep the line worth more than
    // the NPC; with none at all its best outcome is no board line.
    try {
        for (let deal = 0; deal < 12; deal++) MarketCounters.deal(45, 23000, 1, Date.now() - (12 - deal) * 5 * 60 * 1000, 999);
        const retained = await BotAfkMarket.reconcile(LifeState.snapshot(surplusOwnerId), null);
        assert.strictEqual(retained.changed, false,
            'buyers of its kind keep a persistent gear listing at its price');
        assert(AfkTrade.findOwnerProjection(surplusOwnerId));
    } finally {
        MarketCounters.reset();
        BotAfkMarket._resetForTests();
    }
    // A reset supplies no price-review edge: the main review keeps the line.
    const kept = await BotAfkMarket.reconcile(LifeState.snapshot(surplusOwnerId), null);
    assert.strictEqual(kept.changed, false, 'the main review does not decide a kept line');
    const MarketPricing = invoke('GameServer/Bot/Economy/MarketPricing');
    const board = AfkTrade.boardIndex();
    const lookCtx = { ...ListingPolicy.traderContext(LifeState.snapshot(surplusOwnerId), {}), timestamp: Date.now() };
    const look = MarketPricing.look({ ...LifeState.snapshot(surplusOwnerId), activity: 'resting' },
        board.ownerLines(surplusOwnerId), lookCtx);
    // FX-C2b: a reset is not an advancing counter edge. Activity alone
    // cannot initiate a new price review, even when the bot is resting.
    assert.strictEqual(look, null, 'a reset counter does not authorize a new look');
    const noLookItems = await Database.fetchItems(surplusOwnerId);
    const noLookState = LifeState.snapshot(surplusOwnerId);
    assert.deepStrictEqual(await BotAfkMarket.applyReview(surplusOwnerId, {}), { changed: 0, updated: 0 });
    assert.deepStrictEqual(await Database.fetchItems(surplusOwnerId), noLookItems,
        'no proposal changes no physical inventory');
    assert.strictEqual(LifeState.snapshot(surplusOwnerId), noLookState,
        'an empty review publishes no lifecycle state');
    assert.strictEqual(AfkTrade.findOwnerProjection(surplusOwnerId).shop.lines[0].price, 23223,
        'the original retained line keeps its ask');

    // A separate native counter update at the original historical price
    // reaches the real pricing decision. It may keep its standing price;
    // neither a reprice nor an NPC withdrawal is fabricated for this input.
    const PriceBelief = invoke('GameServer/Bot/Economy/PriceBelief');
    const originalPrior = PriceBelief.prior;
    let priorCalls = 0;
    PriceBelief.prior = function (id, context) {
        if (Number(id) === 45) priorCalls++;
        return originalPrior.call(this, id, context);
    };
    try {
        MarketCounters.deal(45, 23000, 1, lookCtx.timestamp, 999);
        const line = board.ownerLines(surplusOwnerId).find(row => row.selfId === 45);
        assert(MarketCounters.counter(MarketCounters.counterOf(45), lookCtx.timestamp).deals > line.pricing.seenCounter,
            'the declared native deal advances the line counter');
        MarketPricing.look({ ...LifeState.snapshot(surplusOwnerId), activity: 'resting' },
            board.ownerLines(surplusOwnerId), lookCtx);
        assert.strictEqual(priorCalls, 1, 'the actual advanced edge reaches native pricing once');
        assert.deepStrictEqual(await Database.fetchItems(surplusOwnerId), noLookItems,
            'computing a look alone cannot write or move escrow');
    } finally {
        PriceBelief.prior = originalPrior;
        MarketCounters.reset();
    }
    // Explicit native owner withdrawal independently proves the old physical
    // return invariant. The absent counter edge is not an NPC-choice proof.
    const retired = await BotAfkMarket.withdraw(surplusOwnerId);
    assert.strictEqual(retired.stopped, true, 'the actual owner withdrawal closes the retained shop');
    assert.strictEqual(AfkTrade.findOwnerProjection(surplusOwnerId), null);
    assert.strictEqual(amount(await Database.fetchItems(surplusOwnerId), 45), 2,
        'withdrawal must return the item from escrow');
    await Database.createAccount('bot_afk_legacy_fragment', 'pw');
    const fragmentOwnerId = Number((await Database.createCharacter('bot_afk_legacy_fragment',
        character('FragmentSeller'))).insertId);
    const fragmentItemId = Number((await Database.setItem(fragmentOwnerId, { selfId: 1962,
        name: 'Karmian Tunic Pattern', amount: 2, enchant: 0,
        equipped: false, slot: 0 })).insertId);
    const skinId = Number((await Database.setItem(fragmentOwnerId, { selfId: 1867,
        name: 'Animal Skin', amount: 20, enchant: 0, equipped: false, slot: 0 })).insertId);
    const boneId = Number((await Database.setItem(fragmentOwnerId, { selfId: 1872,
        name: 'Animal Bone', amount: 20, enchant: 0, equipped: false, slot: 0 })).insertId);
    const legacyFragment = await Database.createAfkTradeShop(fragmentOwnerId, {
        storeType: AfkTrade.SELL, town: 'Elven Village',
        locX: 46600, locY: 50000, locZ: -3060,
        appearance: { model: character('FragmentSeller') },
        lines: [{ objectId: fragmentItemId, selfId: 1962,
            name: 'Karmian Tunic Pattern', count: 2, price: 48750, stackable: true },
        { objectId: skinId, selfId: 1867, name: 'Animal Skin',
            count: 20, price: 1200, stackable: true },
        { objectId: boneId, selfId: 1872, name: 'Animal Bone',
            count: 20, price: 1215, stackable: true }]
    });
    await AfkTrade._resetForTests();
    assert.strictEqual(await AfkTrade.init(), 1);
    // A restart moves nothing on the board: the old world's bot records
    // closed once at the board's first start (Database.migrateBoardWorld).
    const restoredFragment = (await Database.fetchAfkTradeShops(fragmentOwnerId))[0];
    assert.strictEqual(restoredFragment.id, legacyFragment.shop.id, 'a restart keeps a record as it is');
    assert.strictEqual(restoredFragment.town, 'Elven Village');
    assert.strictEqual(restoredFragment.lines.find((line) => line.selfId === 1962).count, 2);
    assert.strictEqual(amount(await Database.fetchItems(fragmentOwnerId), 1962), 0);
    const fragmentState = { characterId: fragmentOwnerId, name: 'FragmentSeller' };
    for (const locale of ['en-US', 'pt-BR', 'fr-FR', 'es-ES']) {
        const price = new Intl.NumberFormat(locale).format(1234567);
        const offer = BotAfkTradeChat.parse(fragmentState, `Karmian: ${price} Adena?`, remotePlayer);
        assert.equal(offer?.totalPrice, 1234567, `preserve the full ${locale} advertised price`);
    }
    for (const invalid of ['72.86', '72,86', '1.23.456']) {
        const offer = BotAfkTradeChat.parse(fragmentState, `offer ${invalid} Adena for Karmian`, remotePlayer);
        assert.equal(offer?.action, 'help');
    }
    const casualOffer = BotAfkTradeChat.parse(fragmentState,
        '47k for karmian?', remotePlayer);
    assert.strictEqual(casualOffer?.action, 'quote', 'natural price shorthand must reach the shop tool');
    assert.strictEqual(casualOffer.itemId, 1962, 'partial item name must resolve one listed line');
    assert.strictEqual(casualOffer.totalPrice, 47000);
    assert.strictEqual((await BotAfkTradeChat.handle(remotePlayer, fragmentState, casualOffer)).ok, true);
    const clarifiedOffer = BotAfkTradeChat.parse(fragmentState,
        'karmian tunic pattern for 47k?', remotePlayer);
    assert.strictEqual(clarifiedOffer?.action, 'counter');
    assert.strictEqual((await BotAfkTradeChat.handle(remotePlayer, fragmentState, clarifiedOffer)).ok, true);
    assert(Negotiation.activeSummary(AfkTrade.findOwnerProjection(fragmentOwnerId).session),
        'the natural offer must create a negotiation owned by the shop');
    assert.strictEqual(Negotiation.activeSummary(AfkTrade.findOwnerProjection(fragmentOwnerId).session).playerName,
        remotePlayer.actor.fetchName());
    const casualAccept = BotAfkTradeChat.parse(fragmentState, 'yes, for one', remotePlayer);
    assert.strictEqual(casualAccept?.action, 'accept');
    assert.strictEqual((await BotAfkTradeChat.handle(remotePlayer, fragmentState, casualAccept)).ok, true);
    assert.strictEqual((await Database.fetchAfkTradeShops(fragmentOwnerId))[0].lines
        .find((line) => line.selfId === 1962).price, 47000,
        'agreement must update the real persistent shop');
    const updateRequest = BotAfkTradeChat.parse(fragmentState, 'update the shop', remotePlayer);
    assert.strictEqual(updateRequest?.action, 'status');
    assert.match((await BotAfkTradeChat.handle(remotePlayer, fragmentState, updateRequest)).reply,
        /47000 Adena/, 'after the shop changed, a status request must report its actual price');

    const originalRate = process.env.L2NODE_PROGRESSION_RATE;
    try {
        useRate('x1');
        useRate('x10');
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1865, count: 19, price: 1000 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1865, count: 20, price: 1000 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1875, count: 1, price: 25000 }), true,
            'one common resource reaches the economic decision');
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1875, count: 5, price: 25000 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 2508, count: 4, price: 5000 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1962, count: 1, price: 48750 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 2095, count: 1, price: 333305 }), true,
            'a weapon blade is a crafting piece, not a bulk resource');
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: cWeapon.selfId, count: 1, price: 1 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1835, kind: 'Other.Shot', count: 499, price: 1 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1865, count: 2, price: 1 }), true);
        assert.strictEqual(BotAfkMarket.viableSellLine({ selfId: 1865, count: 0, price: 1000 }), false);
        useRate('x50');
        useRate('x10');

        await Database.createAccount('bot_afk_lot_seller', 'pw');
        const lotOwnerId = Number((await Database.createCharacter('bot_afk_lot_seller',
            character('LotSeller'))).insertId);
        const lotStockId = Number((await Database.setItem(lotOwnerId, { selfId: 1865,
            name: 'Varnish', amount: 19, enchant: 0, equipped: false, slot: 0 })).insertId);
        const lotState = await LifeState.upsertState({
            characterId: lotOwnerId, accountName: 'bot_afk_lot_seller', name: 'LotSeller',
            phase: 'cold', activity: 'hunting', level: 45, adena: 0,
            loc: { locX: -84700, locY: 244200, locZ: -3730 },
            currentRegion: 'Talking Island',
            inventory: LifeState.inventorySummaryFromItems(await Database.fetchItems(lotOwnerId)),
            vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
            stats: { generatedCold: true }, timing: {}
        }, 'test_bot_afk_lot');
        ListingPolicy.evaluate = (state) => ({ listings: [{ selfId: 1865, name: 'Varnish',
            kind: 'Other.Material', count: Number(state.inventory?.['1865']?.amount || 0), price: 1000 }] });
        const premature = await BotAfkMarket.reconcile(lotState, sellGoal);
        assert.strictEqual(premature.changed, false);
        assert.strictEqual(AfkTrade.findOwnerProjection(lotOwnerId), null, 'a remote quote does not move physical stock');
        assert.strictEqual(amount(await Database.fetchItems(lotOwnerId), 1865), 19);
        await Database.updateItemAmount(lotOwnerId, lotStockId, 20);
        const accumulated = await LifeState.syncExternalInventory(lotOwnerId,
            'test_lot_accumulated', LifeState.snapshot(lotOwnerId));
        await BotAfkMarket.listOnBoard({ ...accumulated, activity: 'shopping',
            stats: { ...accumulated.stats, shopTown: { town: 'Talking Island', at: 1 } } });
        const bulk = { shop: AfkTrade.findOwnerProjection(lotOwnerId).shop };
        assert.strictEqual(bulk.shop.lines[0].count, 20);
        assert.strictEqual(bulk.shop.lines[0].price, 1000);
        await AfkTrade.buyFromShop(customerId,
            AfkTrade.findOwnerProjection(lotOwnerId).actor.fetchPrivateStore(), 1865, 1);
        assert.strictEqual(AfkTrade.findOwnerProjection(lotOwnerId).shop.lines[0].count, 19,
            'a small positive remainder stays in the physical shop');
        assert.strictEqual(amount(await Database.fetchItems(lotOwnerId), 1865), 0,
            'unsold physical stock remains held by its existing shop');
        await BotAfkMarket.withdraw(lotOwnerId);
        assert.strictEqual(amount(await Database.fetchItems(lotOwnerId), 1865), 19,
            'closing the shop returns only unsold units');

        await Database.createAccount('bot_afk_old_small_lot', 'pw');
        const oldOwnerId = Number((await Database.createCharacter('bot_afk_old_small_lot',
            character('OldLotSeller'))).insertId);
        const oldResourceId = Number((await Database.setItem(oldOwnerId, { selfId: 1875,
            name: 'Stone of Purity', amount: 1, enchant: 0, equipped: false, slot: 0 })).insertId);
        const oldPatternId = Number((await Database.setItem(oldOwnerId, { selfId: 1962,
            name: 'Karmian Tunic Pattern', amount: 1, enchant: 0,
            equipped: false, slot: 0 })).insertId);
        await AfkTrade.publishBot(oldOwnerId, {
            storeType: AfkTrade.SELL, title: 'Old materials', town: 'Giran',
            locX: 81100, locY: 148000, locZ: -3466,
            appearance: { model: character('OldLotSeller') },
            lines: [{ objectId: oldResourceId, selfId: 1875,
                name: 'Stone of Purity', count: 1, price: 25000, stackable: true },
            { objectId: oldPatternId, selfId: 1962,
                name: 'Karmian Tunic Pattern', count: 1, price: 48750, stackable: true }]
        });
        AfkTrade._resetForTests();
        assert.strictEqual(await AfkTrade.init(), 2);
        assert.deepStrictEqual(AfkTrade.findOwnerProjection(oldOwnerId).shop.lines.map((line) => Number(line.selfId)), [1875, 1962],
            'a restart keeps valid single-unit lots');
    } finally {
        useRate(originalRate);
    }

    await Database.createAccount('bot_afk_gear_seller', 'pw');
    await Database.createAccount('bot_afk_gear_buyer', 'pw');
    const gearSellerId = Number((await Database.createCharacter('bot_afk_gear_seller',
        character('GearSeller'))).insertId);
    const gearBuyerId = Number((await Database.createCharacter('bot_afk_gear_buyer',
        character('GearBuyer'))).insertId);
    const helmetObjectId = Number((await Database.setItem(gearSellerId, {
        selfId: 45, name: 'Bone Helmet', amount: 1, enchant: 0, equipped: false, slot: 0
    })).insertId);
    await Database.setItem(gearBuyerId, {
        selfId: 57, name: 'Adena', amount: 100000, enchant: 0, equipped: false, slot: 0
    });
    const gearBuyer = await LifeState.upsertState({
        characterId: gearBuyerId, accountName: 'bot_afk_gear_buyer', name: 'GearBuyer',
        phase: 'cold', activity: 'shopping', level: 40, adena: 100000,
        loc: { locX: -84700, locY: 244200, locZ: -3730 },
        currentRegion: 'Gludio',
        inventory: LifeState.inventorySummaryFromItems(await Database.fetchItems(gearBuyerId)),
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
        // This physical equip/sync fixture declares no reserved spending queue;
        // real economic selection and funding rejection have separate native tests.
        stats: { generatedCold: true, classId: 0, money: [36000, 0, 0, 0],
            equipmentPlan: { status: 'active', strategy: 'market',
                target: { selfId: 45, name: 'Bone Helmet', slot: 6 } } }, timing: {}
    }, 'test_afk_gear_buyer');
    await AfkTrade.publishBot(gearSellerId, {
        storeType: AfkTrade.SELL, title: 'Bone Helmet', town: 'Gludio',
        locX: -14900, locY: 123000, locZ: -3100,
        appearance: { model: character('GearSeller') },
        lines: [{ objectId: helmetObjectId, selfId: 45, name: 'Bone Helmet',
            count: 1, price: 25000, stackable: false }]
    });
    const gearTrade = await AfkTrade.buyFromShop(gearBuyerId,
        AfkTrade.findOwnerProjection(gearSellerId).actor.fetchPrivateStore(), 45, 1,
        { coldState: gearBuyer });
    assert.strictEqual(gearTrade.coldState.inventory[45].equipped, true,
        'AFK market gear should be equipped during the committed trade sync');
    assert.strictEqual(gearTrade.coldState.stats.equipmentPlan, undefined,
        'equipping the purchased target completes the acquisition plan');
    assert.strictEqual((await Database.fetchItems(gearBuyerId))
        .find((item) => Number(item.selfId) === 45)?.equipped, 1,
        'the physical inventory must keep the equipped slot after a restart');

    ListingPolicy.evaluate = originalEvaluate;
    await Database.createAccount('bot_afk_recipe_seller', 'pw');
    await Database.createAccount('bot_afk_recipe_buyer', 'pw');
    const recipeSellerId = Number((await Database.createCharacter('bot_afk_recipe_seller',
        character('RecipeSeller'))).insertId);
    const recipeBuyerId = Number((await Database.createCharacter('bot_afk_recipe_buyer',
        character('RecipeBuyer'))).insertId);
    const materialRows = [];
    for (const selfId of [1864, 1865, 1866]) {
        const inserted = await Database.setItem(recipeSellerId, { selfId, name: `Material ${selfId}`,
            amount: 10, equipped: false, slot: 0 });
        materialRows.push({ objectId: Number(inserted.insertId), selfId,
            name: `Material ${selfId}`, count: 10, price: 100000, stackable: true });
    }
    await Database.setItem(recipeSellerId, { selfId: 3033, name: 'Recipe: Spiritshot C',
        amount: 1, equipped: false, slot: 0 });
    await Database.setItem(recipeBuyerId, { selfId: 57, name: 'Adena', amount: 1000000,
        equipped: false, slot: 0 });
    await LifeState.upsertState({ characterId: recipeSellerId, accountName: 'bot_afk_recipe_seller',
        name: 'RecipeSeller', phase: 'cold', activity: 'hunting', level: 45, adena: 0,
        currentRegion: 'Giran', loc: { locX: 81100, locY: 148000, locZ: -3466 },
        inventory: LifeState.inventorySummaryFromItems(await Database.fetchItems(recipeSellerId)),
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
        stats: { generatedCold: true, classId: 28 }, timing: {} }, 'recipe_seller_ready');
    await LifeState.upsertState({ characterId: recipeBuyerId, accountName: 'bot_afk_recipe_buyer',
        name: 'RecipeBuyer', phase: 'cold', activity: 'hunting', level: 60, adena: 1000000,
        currentRegion: 'Giran', loc: { locX: 81100, locY: 148000, locZ: -3466 },
        inventory: LifeState.inventorySummaryFromItems(await Database.fetchItems(recipeBuyerId)),
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 },
        stats: { generatedCold: true, classId: 57, money: [36000, 0, 0, 0],
            shotRecipeDemand: { itemId: 3033, amount: 1, maxSpend: 1000000, at: Date.now() } },
        timing: {} }, 'recipe_buyer_ready');
    await AfkTrade.publishBot(recipeSellerId, { storeType: AfkTrade.SELL, title: 'Materials',
        town: 'Giran', locX: 81100, locY: 148000, locZ: -3466,
        appearance: { model: character('RecipeSeller') }, lines: materialRows });
    // The most valuable unit asks keep the showcase. A recipe without an
    // existing buyer may still wait in a conditional overflow advertisement.
    try {
        for (let deal = 0; deal < 30; deal++) {
            for (const row of materialRows) MarketCounters.deal(row.selfId, 100000, 10, Date.now() - (30 - deal) * 60000, 999);
        }
        await BotAfkMarket.reconcile(LifeState.snapshot(recipeSellerId), sellGoal);
        const shopLines = AfkTrade.findOwnerProjection(recipeSellerId).shop.lines.filter((line) => Number(line.count) > 0);
        assert(shopLines.length && !shopLines.some((line) => Number(line.selfId) === 3033), 'the recipe takes no line first');
        assert.strictEqual(amount(await Database.fetchItems(recipeSellerId), 3033), 1, 'the recipe nobody trades stays in the bag');
        assert(AfkTrade.ownerRecords(recipeSellerId).some((record) => record.kind === 'sell_ad'
            && record.custodyPolicy === 1 && (record.lines || []).some((line) => Number(line.selfId) === 3033)),
        'the recipe can await a buyer on the board without losing physical stock');
    } finally {
        MarketCounters.reset();
    }
    await AfkTrade._resetForTests();
    BotAfkMarket._resetForTests();
    console.log('Bot AFK market state checks passed');
}

run().catch((error) => { console.error(error); process.exitCode = 1; }).finally(async () => {
    ListingPolicy.evaluate = originalEvaluate;
    MarketTownPolicy.shopTown = originalShopTown;
    await AfkTrade._resetForTests();
    await Database.close();
    fs.rmSync(fixtureDirectory, { recursive: true, force: true });
});
