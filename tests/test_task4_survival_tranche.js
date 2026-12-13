'use strict';
// A survival item's buy ad may spend its kit cost from the survival
// reserve, as the meeting and the NPC restock do. The worker decides the
// tranche once with the bid (its own unit price estimate); the plan carries
// it and the main executePlan check and the native conditional bid check
// reuse that value; any other item stays funded by the queue alone.
const assert = require('node:assert/strict'), fs = require('node:fs');
require('./helpers/databaseIsolation');
const fixture = require('./helpers/isolatedSocialDatabase')('task4-survival-tranche');
require('../src/Global');
fixture.assertConfigured(options.default);
process.on('exit', () => fs.rmSync(fixture.directory, { recursive: true, force: true }));
const Database = invoke('Database'), Data = invoke('GameServer/DataCache');
const Afk = invoke('GameServer/AfkTrade/AfkTradeService');
const Native = require('./helpers/nativeMarketFixture');
const owner = 9311, SHOT = 1835, OTHER = 1864;
// The queue holds only OTHER (r 0.001 at money price 0.001): a shot has no
// queue money, so its ad lives on the survival tranche alone.
const packet = [36000, 0.001, 9000, 0, 0.001, 400, OTHER];
const config = (selfId, count, price, survivalCost) => ({ storeType: 3, town: 'Dion', title: 'Kit',
    lines: [{ selfId, count, price, name: `Item ${selfId}`, enchant: 0, stackable: true,
        ...(survivalCost !== undefined ? { survivalCost } : {}) }] });
const records = () => Database.fetchAfkTradeShops(owner);
const wallet = async () => Native.amount(await Database.fetchItems(owner), 57);
const expected = rows => Object.fromEntries(rows.map(row => [row.id, row.revision]));
async function run() {
    Database.init(); Data.init();
    const Life = invoke('GameServer/Bot/Population/BotLifeState');
    const Funding = invoke('GameServer/Bot/Economy/PurchaseFunding');
    const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
    const Market = invoke('GameServer/Bot/Economy/BotAfkMarketService');
    const BuyAdPolicy = invoke('GameServer/Bot/Economy/BuyAdPolicy');
    await Native.character(Database, owner, 'SurvivalBuyer', 'bot_survival_buyer');
    await Database.setItem(owner, { selfId: 57, name: 'Adena', amount: 10000, stackable: true });
    await Life.upsertState({ characterId: owner, accountName: 'bot_survival_buyer', name: 'SurvivalBuyer',
        phase: 'cold', activity: 'hunting', level: 20, adena: await wallet(), currentRegion: 'Dion',
        inventory: Life.inventorySummaryFromItems(await Database.fetchItems(owner)),
        loc: { locX: 19000, locY: 145000, locZ: -3100 }, vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 }, timing: {},
        stats: { money: packet } }, 'survival_fixture');
    const state = Life.cachedState(owner);
    assert.equal(Funding.spendable(state, 0, { itemId: SHOT }), 0, 'the queue gives a shot nothing');
    assert.equal(Funding.spendable(state, 0, { itemId: SHOT, survivalCost: 1000 }), 1000);

    // 1. Native conditional bid check: the line's survivalCost funds it.
    await assert.rejects(Afk.replaceBotRecords(owner, 'buy_ad', [config(SHOT, 100, 7)], { expected: {} }),
        /economy_funding_changed/, 'without the kit cost the shot ad is unfunded');
    await assert.rejects(Afk.replaceBotRecords(owner, 'buy_ad', [config(SHOT, 100, 7, 500)], { expected: {} }),
        /economy_funding_changed/, 'a kit cost below the bid does not fund it');
    await Afk.replaceBotRecords(owner, 'buy_ad', [config(SHOT, 100, 7, 1000)], { expected: {} });
    let ads = await records();
    assert.equal(ads.length, 1); assert.equal(ads[0].lines[0].selfId, SHOT); assert.equal(ads[0].lines[0].count, 100);
    assert.equal(await wallet(), 10000, 'a conditional ad holds no money');
    await Afk.replaceBotRecords(owner, 'buy_ad', [], { expected: expected(ads) });
    assert.equal((await records()).length, 0);

    // 2. executePlan: the main check and the line reuse the tranche the
    // worker decided the bid with (plan.buyKit). This bot's real kit cost
    // (EconomyContext.basics) is 0: a second computation on main refuses.
    assert.equal(Economy.basics(Life.cachedState(owner)).kitCost(SHOT), 0);
    {
        assert.equal((await Market.executePlan(Life.cachedState(owner), { buyAds: [[SHOT, 100, 7]] })).stale, true,
            'no tranche: the shot ad is refused on main');
        assert.equal(Market.planBidRefused().economy_plan_bid_unfunded, 1, 'the refusal is counted in the status');
        assert.equal((await records()).length, 0);
        // The writer's own allowance check finds the bid's money gone (an earlier step
        // spent it): an outcome, the plan's bids stale for the next build, never a fault.
        const Shop = invoke('GameServer/Bot/Economy/BotBuyShopService'), publish = Shop.publish;
        Shop.publish = async () => { throw Error('economy_funding_changed'); };
        try {
            assert.equal((await Market.executePlan(Life.cachedState(owner), { buyAds: [[OTHER, 1, 300]] })).stale, true,
                'a bid the writer finds unfunded is refused');
        } finally { Shop.publish = publish; }
        assert.equal(Market.planBidRefused().economy_funding_changed, 1);
        assert.equal((await records()).length, 0);
        await Market.executePlan(Life.cachedState(owner), { buyAds: [[SHOT, 100, 7], [OTHER, 1, 300]], buyKit: [1000, 0] });
        ads = await records();
        assert.deepEqual(ads.map(ad => [ad.lines[0].selfId, ad.lines[0].count]).sort((a, b) => a[0] - b[0]),
            [[SHOT, 100], [OTHER, 1]].sort((a, b) => a[0] - b[0]));
        assert.equal(await wallet(), 10000);
        const before = await records();
        assert.equal((await Market.executePlan(Life.cachedState(owner), { buyAds: [[SHOT, 200, 7]], buyKit: [500] })).stale, true,
            'a bid above queue + tranche is refused');
        assert.deepEqual(await records(), before, 'the refused bid changes no ad');
        await Afk.replaceBotRecords(owner, 'buy_ad', [], { expected: expected(await records()) });
    }

    // 3. Worker bid: the kit cost is the bot's own estimate (survivalMissing
    // 100 x unit price 10 = 1000), whatever it bids. A bid below 10 for 250
    // shots buys floor(1000 / price) (e.g. 7: 142 = 994): the worker, main
    // and the native check must all allow it, not 100 x price (700).
    const kitCost = (id, unitPrice = null) => Number(id) === SHOT ? 100 * (unitPrice > 0 ? unitPrice : 10) : 0;
    // A meeting in the bot's own town: no fare (a bid pays its own trip, MarketPricing.bid).
    const trip = Object.assign(() => 0, { details: () => ({ known: true, hours: 0, fees: 0 }) });
    const economy = { kitCost, worth: () => 7, moneyPrice: 0, trip };
    const goal = { type: 'buy_craft_material', target: { itemId: SHOT, amount: 250, adena: 7 },
        plan: { estimatedCost: 7, priceSource: 'market' } };
    const poor = Life.cachedState(owner);
    assert.equal(BuyAdPolicy.bidFor(poor, goal, { economy: { ...economy, kitCost: () => 0 }, board: null }), null,
        'no queue money and no kit: no bid');
    // The goal path caps the bid by the goal's money: without the tranche
    // there is none, with it the whole kit.
    assert.equal(BuyAdPolicy.bidFor(poor, goal, { economy, board: null,
        money: Funding.spendable(poor, 0, Funding.goalTerms(goal)) }), null, 'goal money without the tranche funds nothing');
    const money = BuyAdPolicy.goalMoney(poor, goal, 0, economy);
    assert.equal(money, 1000, 'the goal money holds the tranche');
    const bid = BuyAdPolicy.bidFor(poor, goal, { economy, board: null, money });
    assert(bid, 'the tranche funds a shot bid');
    assert(bid.price > 0 && bid.price < 10, `a bid below the unit price: ${bid.price}`);
    assert.equal(bid.count, Math.floor(1000 / bid.price)); assert.equal(bid.survivalCost, 1000);
    assert(bid.count * bid.price > 100 * bid.price, 'more than a kit priced at the bid');
    const otherGoal = { ...goal, target: { itemId: OTHER, amount: 100, adena: 7 } };
    const otherBid = BuyAdPolicy.bidFor(poor, otherGoal, { economy, board: null, money: BuyAdPolicy.goalMoney(poor, otherGoal, 0, economy) });
    assert(!otherBid || otherBid.count * otherBid.price <= Funding.spendable(poor, 0, { itemId: OTHER }),
        'another item stays on its queue money');

    // 4. The whole chain: the worker's lines, the plan batch, executePlan and
    // the native check publish the bid the worker decided.
    const lines = BuyAdPolicy.linesFor(poor, goal, { economy, board: null, watchList: [], money });
    assert.deepEqual(lines.map(line => [line.selfId, line.count, line.price, line.survivalCost]), [[SHOT, bid.count, bid.price, 1000]]);
    const batch = invoke('GameServer/Bot/Population/ColdEconomyPlan').buyBatch(poor, lines);
    assert.deepEqual(batch, { buyAds: [[SHOT, bid.count, bid.price]], buyCaps: [bid.purchaseCap], buyKit: [1000] });
    await Market.executePlan(Life.cachedState(owner), batch);
    ads = await records();
    assert.deepEqual(ads.map(ad => [ad.lines[0].selfId, ad.lines[0].count, ad.lines[0].price]), [[SHOT, bid.count, bid.price]]);
    assert.equal(await wallet(), 10000);
    await Afk.replaceBotRecords(owner, 'buy_ad', [], { expected: expected(ads) });

    // 5. Regression: purchaseTerms aligns with purchaseMoney and Database.checkEconomyFundingUnsafe
    // for graded shot offers (npcPrice === 0, offer.price > survivalPrice, and quoteScale > 1).
    {
        const ColdMarket = invoke('GameServer/Bot/Economy/ColdMarketService');
        const StatsPacket = require('../src/GameServer/Bot/Economy/StatsPacket');
        const GRADED_SHOT = 1463;
        const sellerId = 9312;
        await Native.character(Database, sellerId, 'ShotShopSeller', 'bot_shot_seller');
        const stock = await Database.setItem(sellerId, { selfId: GRADED_SHOT, name: 'Soulshot: D-Grade', amount: 500, stackable: true });
        const shop = await Afk.publishBot(sellerId, {
            kind: 'shop', storeType: 1, town: 'Dion', title: 'DShots', locX: 19000, locY: 145000, locZ: -3100,
            lines: [{ objectId: Number(stock.insertId), selfId: GRADED_SHOT, name: 'Soulshot: D-Grade', count: 500, price: 25, stackable: true }]
        });
        const kitRates = StatsPacket.kitRates({
            shotId: GRADED_SHOT, shotUse: 100, shotBenefit: 0.001, shotsPay: true, shotsCanRestock: true,
            potionId: 1060, potionUse: 0, potionRestUse: 0, potionBenefit: 0, scrollHours: 0, bagHours: 2, gapHorizonHours: 1
        });
        await Database.execute(['DELETE FROM items WHERE characterId=? AND selfId=57', [owner]]);
        await Database.setItem(owner, { selfId: 57, name: 'Adena', amount: 5000, stackable: true });
        const dWeapon = { selfId: 123, amount: 1, equipped: true, equippedCount: 1, equippedSlots: [7], slot: 7, rank: 'd', kind: 'Weapon.Sword' };
        // Give owner an unfunded wishFocus and kitRates with graded shot 1463 (npcPrice === 0),
        // then buy from backed shop at offer.price = 25 (> survival estimate): purchaseTerms passes
        // offer.price (not npcPrice: 0) so native checkEconomyFundingUnsafe accepts the exact buyHere count.
        const shotBuyer = await Life.upsertState({
            ...Life.cachedState(owner), activity: 'shopping', adena: 5000,
            inventory: { ...Life.inventorySummaryFromItems(await Database.fetchItems(owner)), 123: dWeapon },
            stats: { ...Life.cachedState(owner).stats, classId: 0, money: [36000, 0.001, 4500, 0.001], kitRates }
        }, 'graded_shot_offer_price');
        const origKeptKit = Economy.keptKit;
        let sawRefreshFlag = false;
        Economy.keptKit = (s, deps, opts) => {
            if (opts?.refreshBagHours) sawRefreshFlag = true;
            return {
                stock: () => ({ itemId: GRADED_SHOT, needed: true, survivalMissing: 100, missing: 0, unitPrice: 12 }),
                kitCost: (id, q = null) => Number(id) === GRADED_SHOT ? 100 * (Number(q) > 0 ? Number(q) : 12) : 0,
                refillReserve: 1200,
                price: id => Number(id) === GRADED_SHOT ? 40 : 0
            };
        };
        try {
            const bought = await ColdMarket.acquire(shotBuyer, GRADED_SHOT, 100, {
                purpose: 'shots', money: 5000, npc: false, persist: false
            });
            assert.equal(bought.bought, true, 'graded shot buy at offer.price > survivalPrice passes native checkEconomyFundingUnsafe');
            assert.equal(bought.units, 100);
            assert.equal(sawRefreshFlag, true, 'shot purchaseTerms/purchaseMoney refreshes bag hours');
        } finally { Economy.keptKit = origKeptKit; }

        // End-to-end quoteScale forwarding through ColdMarket.acquire -> buyHere -> buyOffer ->
        // PurchaseFunding.nativeTerms -> Database.checkEconomyFundingUnsafe.
        // Item 1463 has packet ratio r = 0.0006 (< moneyPrice 0.001), estimate = 50, offer.price = 25
        // -> quoteScale = 2 -> quoted ratio 0.0012 >= 0.001 (funded).
        assert.equal(Funding.nativeTerms({ quoteScale: 2 }, GRADED_SHOT).quoteScale, 2,
            'PurchaseFunding.nativeTerms preserves finite positive quoteScale');
        assert.equal(Funding.nativeTerms({ quoteScale: Infinity }, GRADED_SHOT).quoteScale, undefined,
            'PurchaseFunding.nativeTerms drops non-finite quoteScale');
        assert.equal(Funding.nativeTerms({ quoteScale: 0 }, GRADED_SHOT).quoteScale, undefined,
            'PurchaseFunding.nativeTerms drops non-positive quoteScale');
        const scaleBuyer = await Life.upsertState({
            ...Life.cachedState(owner), activity: 'shopping', adena: await wallet(),
            stats: { ...Life.cachedState(owner).stats, money: [36000, 0.001, 0, 0, 0.0006, 5000, GRADED_SHOT] }
        }, 'graded_shot_quote_scale');
        const shopLine = Afk.boardIndex().records.get(shop.id)[0];
        const shopStore = Afk.offerOf(shopLine).store;
        await assert.rejects(Afk.buyFromShop(owner, shopStore, GRADED_SHOT, 10, {
            lineId: shopLine.lineId, expectedRevision: shopLine.revision, expectedPrice: 25,
            coldState: scaleBuyer, funding: { itemId: GRADED_SHOT }
        }), /economy_funding_changed/, 'negative control: missing quoteScale rejects below-moneyPrice shot ratio');
        const keptKitCalls = [];
        Economy.keptKit = (s, deps, opts) => {
            keptKitCalls.push(opts);
            return {
                stock: () => ({ itemId: GRADED_SHOT, needed: false, survivalMissing: 0, missing: 0, unitPrice: 50 }),
                kitCost: () => 0,
                refillReserve: 0,
                price: id => Number(id) === GRADED_SHOT ? 50 : 0
            };
        };
        try {
            const e2eScaled = await ColdMarket.acquire(Life.cachedState(owner), GRADED_SHOT, 10, {
                purpose: 'shots', towns: ['Dion'], money: 5000, npc: false, persist: false
            });
            assert.equal(e2eScaled.bought, true,
                'positive control: end-to-end ColdMarket.acquire preserves quoteScale through nativeTerms into Database');
            assert.equal(e2eScaled.units, 10);
            assert(keptKitCalls.length > 0 && keptKitCalls.every(opts => opts?.refreshBagHours === true),
                'planPurchase and purchaseTerms/purchaseMoney all pass refreshBagHours: true for shots');

            // Negative control on the same end-to-end fixture: when estimate === offer.price (quoteScale === 1),
            // below-moneyPrice shot ratio 0.0006 < 0.001 is rejected by ColdMarket.acquire.
            Economy.keptKit = () => ({
                stock: () => ({ itemId: GRADED_SHOT, needed: false, survivalMissing: 0, missing: 0, unitPrice: 25 }),
                kitCost: () => 0,
                refillReserve: 0,
                price: id => Number(id) === GRADED_SHOT ? 25 : 0
            });
            const unscaledDenied = await ColdMarket.acquire(Life.cachedState(owner), GRADED_SHOT, 10, {
                purpose: 'shots', towns: ['Dion'], money: 5000, npc: false, persist: false
            });
            assert.equal(unscaledDenied.bought, false,
                'negative control: quoteScale === 1 does not fund below-moneyPrice shot buy through ColdMarket.acquire');
        } finally { Economy.keptKit = origKeptKit; }
        await Afk.stop(sellerId).catch(() => {});
        Afk.boardIndex().remove(shop.id);
    }

    // 6. Regression: ColdMarketService.tryPurchase freeStepBids subtracts pending clanCredit from bag.
    {
        const ColdMarket = invoke('GameServer/Bot/Economy/ColdMarketService');
        const sellerId = 9313;
        const GEAR_ITEM = 1867;
        await Native.character(Database, sellerId, 'ClanCreditSeller', 'bot_clan_credit_s');
        const stock = await Database.setItem(sellerId, { selfId: GEAR_ITEM, name: 'Animal Skin', amount: 5, stackable: true });
        const sellShop = await Afk.publishBot(sellerId, {
            kind: 'shop', storeType: 1, town: 'Dion', title: 'GearSell', locX: 19000, locY: 145000, locZ: -3100,
            lines: [{ objectId: Number(stock.insertId), selfId: GEAR_ITEM, name: 'Animal Skin', count: 5, price: 5000, stackable: true }]
        });
        // Give owner 15000 Adena, lock 5000 in a backed buy shop on OTHER -> physical bag = 10000.
        // Pending clan errand holds clanPart = 8000 -> free personal bag = 2000 (< 5000 cost <= 10000 raw bag).
        await Database.execute(['DELETE FROM items WHERE characterId=? AND selfId=57', [owner]]);
        await Database.setItem(owner, { selfId: 57, name: 'Adena', amount: 15000, stackable: true });
        const escrowCreated = await Database.createAfkTradeShop(owner, {
            kind: 'shop', storeType: 3, custodyPolicy: 0, town: 'Dion', title: 'StepBidShop', locX: 19000, locY: 145000, locZ: -3100,
            lines: [{ selfId: OTHER, name: 'Stem', count: 5, price: 1000, stackable: true,
                pricing: { price: 1000, worth: 1000, rival: 0, seenCounter: 0, seenItem: 0, seenFills: 0 } }]
        });
        Afk.refreshRecord(escrowCreated.shop);
        await Life.reloadRow(owner);
        const clanErrand = { selfId: 1868, amount: 1, town: 'Giran', purpose: 'clan', tag: { clanId: 1, clanPart: 8000 }, at: Date.now() };
        const clanState = await Life.upsertState({
            ...Life.cachedState(owner), activity: 'shopping', currentRegion: 'Dion', adena: await wallet(),
            inventory: Life.inventorySummaryFromItems(await Database.fetchItems(owner)),
            stats: { ...Life.cachedState(owner).stats, money: [36000, 0.0001, 0, 0], marketErrands: [clanErrand], gearMarks: undefined }
        }, 'clan_credit_step_bids');
        const gearGoal = {
            type: 'upgrade_gear',
            target: { itemId: GEAR_ITEM, amount: 1, adena: 5000 },
            plan: { expectedBenefit: 'market_search_for_gear', marketTown: 'Dion', valueRate: 0.001, bids: [OTHER] }
        };
        // Negative control: without stepBids (bids: []), personal bag after clanCredit (2000) < 5000 -> funding_short.
        const shortRes = await ColdMarket.tryPurchase(clanState, { ...gearGoal, plan: { ...gearGoal.plan, bids: [] } });
        assert.equal(shortRes.purchased, false);
        assert.equal(shortRes.reason, 'funding_short', 'negative control: pending clanCredit is protected without stepBids');
        // Restore SQLite wallet (finishBlockedPurchase's return travel may debit GK fee) and clear marks.
        await Database.execute(['UPDATE items SET amount=10000 WHERE characterId=? AND selfId=57', [owner]]);
        await Life.reloadRow(owner);
        const cleanClanState = await Life.upsertState({
            ...Life.cachedState(owner), activity: 'shopping', currentRegion: 'Dion', adena: 10000,
            inventory: Life.inventorySummaryFromItems(await Database.fetchItems(owner)),
            stats: { ...Life.cachedState(owner).stats, money: [36000, 0.0001, 0, 0], marketErrands: [clanErrand], gearMarks: undefined }
        }, 'clan_credit_step_bids_positive');
        // Positive control: with bids: [OTHER], freeStepBids subtracts clanCredit (2000 < 5000), frees the 5000 escrow bid, and buys cleanly.
        const okRes = await ColdMarket.tryPurchase(cleanClanState, gearGoal);
        assert.equal(okRes.purchased, true, 'freeStepBids subtracts pending clanCredit, frees escrow bid, and completes purchase');
        assert.equal(okRes.spent, 5000);
        assert.equal(await wallet(), 10000, 'clan credit (8000) remains intact after freeing 5000 escrow and spending 5000');
        await Afk.stop(sellerId).catch(() => {});
        Afk.boardIndex().remove(sellShop.id);
    }

    console.log('Survival tranche: native bid check, executePlan and worker bid fund a shot ad by its kit cost');
}
run().then(() => Database.close()).catch(async error => { console.error(error); process.exitCode = 1; await Database.close(); });
