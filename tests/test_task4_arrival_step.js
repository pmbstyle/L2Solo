'use strict';
// On arrival a cold bot buys
// only the card's step: this item in this town, at most the plan's unit
// price (goal.target.adena), at most what is still missing (the goal read from
// the card: its amount less what reached the bag or accepted incoming since).
// A miss plans nothing on main: the worker is asked for a new card. The board
// line is funded by the goal's terms, the ones its offer was budgeted with.
// Native ColdMarketService in a sandbox with declared adapters; no game DB.
const fs = require('node:fs'), vm = require('node:vm'), assert = require('node:assert/strict');
const root = require('node:path').resolve(__dirname, '..');
let current, offer, offered = [], quoted = [], funded = [], refreshes = [], refreshedOn = [];
let budgetCalls = [], npcOffers = [], collected = [], basketCalls = [];
const dependencies = {
    'GameServer/Bot/Population/PartyMarketBreak': require(root + '/src/GameServer/Bot/Population/PartyMarketBreak'),
    'GameServer/Inventory/ShotStock': { SHOT_IDS: [1463], planForState: () => ({ selfId: 1463 }) },
    'GameServer/Bot/AI/HealingPotionStock': { purchasePotionFor: () => ({ selfId: 1060 }) },
    'GameServer/Clan/ClanConsumableSupply': { forColdShots: async () => null },
    'GameServer/Bot/Economy/EconomyContext': { keptKit: () => { throw Error('wholeWallet arrival must not load keptKit'); } },
    'GameServer/Bot/Population/BotLifeState': {
        // The gear rules of the purchase gate are out of this scene.
        cachedState: () => current, hotRow: () => null, planWants: () => false,
        marketPurchaseBlocker: () => null,
        subscribeChanges: () => () => {}, subscribeMarketReviewChanges: () => () => {},
        upsertState: async next => (current = next)
    },
    // A miss raises the failed step on the row (the worker decides anew): the
    // raise records the state it lands on.
    'GameServer/Bot/AI/DecisionEvents': { raiseOn: (id, name, payload) => {
        assert.equal(name, 'goal_failed'); assert.equal(payload?.impossible, true);
        refreshes.push(id); refreshedOn.push(current); return Promise.resolve(current); } },
    'GameServer/Bot/Economy/MarketOpportunity': { botCanBuy: () => true, fixedStoreOffers: () => [],
        npcOffersAll: id => npcOffers.filter(row => Number(row.selfId) === Number(id)),
        bestOffer: (_id, options) => { offered.push(options); return offer && options.accept(offer) ? offer : null; } },
    'GameServer/Bot/Economy/MarketTelemetry': { offerChanged: () => {}, noOffer: () => {}, purchaseFailed: () => {} },
    'GameServer/Bot/Economy/PurchaseFunding': { budget: () => 100000, spendable: () => 100000,
        payable: (_state, _escrow, options) => { budgetCalls.push(options); return 100000; },
        goalTerms: goal => goal?.plan?.weaponBridge === true ? { itemId: goal?.target?.itemId, wholeWallet: true }
            : goal?.plan?.valueRate === undefined ? { itemId: goal?.target?.itemId } : { r: goal.plan.valueRate },
        nativeTerms: (options, itemId) => ({ itemId, ...(options.r !== undefined ? { r: options.r } : {}),
            ...(options.wholeWallet === true ? { wholeWallet: true } : {}) }) },
    // The bot holds no buy order: its bids' escrow is none, no step bid to take back.
    'GameServer/Bot/Economy/BotAfkMarketService': { buyOrderEscrow: () => 0, stepBidMoney: () => 0, freeStepBids: () => null },
    'GameServer/Bot/Economy/ColdMarketTradeChat': { maybeAnnounceWanted: state => ({ state, announced: false }) },
    'GameServer/Bot/Goals/GoalExecutor': { finishMarketVisit: state => ({ ...state, activity: 'hunting' }) },
    'GameServer/AfkTrade/AfkTradeService': { subscribeBoardChanges: () => () => {}, boardIndex: () => ({}),
        buyFromShop: async (_buyer, _store, _id, _qty, options) => { funded.push(options.funding); return { pending: true, meetingId: 1 }; } }
};
global.invoke = name => dependencies[name] || {};
const Decision = { economyFor: () => { throw Error('arrival builds no economy view'); } };
const sandbox = { module: { exports: {} }, invoke: global.invoke, utils: { infoWarn: () => {} }, Date, Promise, console,
    require: name => name === './EconomyDiagnostics' ? { active: () => false }
        : name === '../DecisionTrace' ? require(root + '/src/GameServer/Bot/DecisionTrace')
        : name === '../AI/GearMarks' ? require(root + '/src/GameServer/Bot/AI/GearMarks')
        : name === '../../Inventory/ArrowStock' ? require(root + '/src/GameServer/Inventory/ArrowStock')
        : name === '../Population/ColdEconomyDecision' ? Decision
        : name === '../Population/CombinedErrandPolicy' ? { pending: () => [], ERRAND_MS: 1 }
        : name === './OfferOrder' ? { farmingOrigin: () => null, tripCost: () => () => 0, purchaseTrip: () => () => 0 }
        : name === './OfferQuery' ? { cheapestTown: (_board, _id, options) => { quoted.push(options); return null; } }
        : name === './BotWarehouseService' ? { restockPersonalShots: async state => ({ state, aborted: false }) }
        : name === './NpcRestockPlan' ? {
            quoteFor: (id, town, price) => npcOffers.find(row => Number(row.selfId) === Number(id) && row.town === town && Number(row.price) === Number(price)) || null,
            collect: (_state, opts) => {
                collected.push(opts);
                const extra = opts.extras[0];
                return [{ seller: opts.seller, lines: [{ selfId: extra.selfId, amount: extra.amount, unitPrice: opts.seller.price,
                    fundingParts: [{ amount: extra.amount, funding: extra.funding, order: 0 }] }] }];
            }
        }
        : name === './NpcPurchaseBasket' ? {
            purchase: async (state, basket) => { basketCalls.push(basket); return { ok: true, state, lines: basket.lines }; },
            finalRefusal: () => false
        } : {} };
vm.runInNewContext(fs.readFileSync(root + '/src/GameServer/Bot/Economy/ColdMarketService.js', 'utf8'), sandbox, { filename: 'ColdMarketService.js' });
const Market = sandbox.module.exports;
const bot = extra => ({ characterId: 7, name: 'Arrival', phase: 'cold', activity: 'shopping', level: 45, adena: 100000,
    currentRegion: 'Giran', stats: {}, timing: {}, inventory: {}, simulation: { revision: 3 }, ...extra });
const gear = (adena, plan = {}) => ({ type: 'upgrade_gear', status: 'active',
    target: { itemId: 48, itemName: 'Short Gloves', adena }, plan: { marketTown: 'Giran', ...plan } });

(async () => {
    // A board line above the plan's unit price is not bought; the worker is asked.
    offer = { sourceType: 'afk_bot_store', selfId: 48, price: 80, store: { shopId: 1 }, town: 'Giran' };
    current = bot();
    const above = await Market.tryPurchase(current, gear(75));
    assert.equal(above.purchased, false);
    assert.deepEqual(funded, [], 'no line above the plan price reaches the writer');
    assert.deepEqual(refreshes, [7], 'a miss asks the worker for a new card');
    assert.equal(above.state.stats.marketWanted?.itemId, 48, 'the bot waits for a new offer instead of replanning on main');
    // The worker is posted the written return, not the state before it: a
    // card decided on the old state would never match the bot again.
    assert.equal(refreshedOn[0], above.state, 'the failure is raised after the return is written');
    assert.equal(refreshedOn[0].activity, 'hunting');

    // A goal without the plan's unit price is not the card's step: nothing to buy.
    refreshes = []; offered = [];
    const unpriced = await Market.tryPurchase(bot(), gear(undefined));
    assert.equal(unpriced.purchased, false);
    assert.deepEqual(offered, [], 'no market lookup without the card step');
    assert.deepEqual(refreshes, [7]);

    // At the plan price the line is bought with the goal's funding terms.
    offer = { ...offer, price: 75 };
    const bought = await Market.tryPurchase(bot(), gear(75, { valueRate: 0.02 }));
    assert.equal(bought.pending, true);
    assert.deepEqual(funded.at(-1), { itemId: 48, r: 0.02 }, 'the native writer funds the root\'s place in the money queue');
    // A weapon bridge was budgeted by the whole wallet: explicit wholeWallet funding term.
    await Market.tryPurchase(bot(), gear(75, { valueRate: 0.02, weaponBridge: true }));
    assert.deepEqual(funded.at(-1), { itemId: 48, wholeWallet: true });
    assert.deepEqual({ ...budgetCalls.at(-1) }, { itemId: 48, wholeWallet: true });
    // Non-boolean truthy weaponBridge never bypasses queue funding.
    await Market.tryPurchase(bot(), gear(75, { valueRate: 0.02, weaponBridge: 1 }));
    assert.deepEqual(funded.at(-1), { itemId: 48, r: 0.02 });

    // NPC weapon-bridge arrival routes through buyHere with wholeWallet: true and skips
    // survival kit restock so consumables cannot drain the bridge purse; non-bridge NPC gear
    // still enforces queue terms and keeps its kit basket.
    npcOffers = [{ sourceType: 'npc', sourceId: 30001, selfId: 48, town: 'Giran', price: 75 }];
    offer = { sourceType: 'npc', sourceId: 30001, selfId: 48, price: 75, town: 'Giran' };
    collected = []; basketCalls = []; budgetCalls = [];
    const npcBridge = await Market.tryPurchase(bot(), gear(75, { valueRate: 0.02, weaponBridge: true }));
    assert.equal(npcBridge.purchased, true);
    assert.deepEqual({ ...budgetCalls.at(0) }, { itemId: 48, wholeWallet: true });
    assert.equal(collected.at(-1).shots, false, 'weapon bridge NPC basket skips shots');
    assert.equal(collected.at(-1).potions, false, 'weapon bridge NPC basket skips potions');
    assert.equal(collected.at(-1).scrolls, false, 'weapon bridge NPC basket skips scrolls');
    assert.deepEqual({ ...collected.at(-1).extras[0].funding }, { wholeWallet: true });
    assert.deepEqual({ ...basketCalls.at(-1).lines[0].fundingParts[0].funding }, { wholeWallet: true });
    collected = []; basketCalls = []; budgetCalls = [];
    const npcNormal = await Market.tryPurchase(bot(), gear(75, { valueRate: 0.02 }));
    assert.equal(npcNormal.purchased, true);
    assert.deepEqual({ ...budgetCalls.at(0) }, { r: 0.02 });
    assert.equal(collected.at(-1).shots, true, 'non-bridge NPC basket keeps kit restock');
    assert.equal(collected.at(-1).potions, true);
    assert.equal(collected.at(-1).scrolls, true);
    assert.deepEqual({ ...collected.at(-1).extras[0].funding }, { r: 0.02 });
    npcOffers = [];

    // A material: the goal (read from the card on the arriving state) names
    // what is still missing; only that, at most the plan price, in this town.
    refreshes = [];
    const material = { type: 'buy_craft_material', target: { itemId: 48, amount: 3, adena: 75 },
        plan: { marketTown: 'Giran', purpose: 'supply', valueRate: 0.02 } };
    const missed = await Market.tryPurchase(bot({ inventory: { 48: { selfId: 48, amount: 3 } } }), material);
    assert.equal(quoted.length, 1);
    assert.equal(quoted[0].amount, 3, 'only what is still missing');
    assert.equal(quoted[0].maxPrice, 75, 'at most the plan\'s unit price');
    assert.deepEqual([...quoted[0].towns], ['Giran'], 'only this town');
    assert.equal(missed.purchased, false);
    assert.deepEqual(refreshes, [7], 'no source here: the worker decides anew');
    console.log('PASS arrival step: plan price cap, remaining amount, worker refresh, goal funding');
})().catch(error => { console.error(error.stack); process.exitCode = 1; });
