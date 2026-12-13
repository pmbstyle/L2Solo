'use strict';
const assert = require('node:assert/strict');
require('../src/Global');
invoke('GameServer/DataCache').init();
const { BoardIndex } = require('../src/GameServer/AfkTrade/BoardIndex');
const Refusals = require('../src/GameServer/Bot/Economy/MeetingPriceRefusals');
const Choice = require('../src/GameServer/Bot/Economy/ReadyTradeChoice');
const board = new BoardIndex();
const put = (id, ownerId, price, revision, custodyPolicy) => board.put({ id, ownerId, price, revision,
    storeType: 1, kind: custodyPolicy ? 'sell_ad' : 'shop', custodyPolicy, town: 'Giran',
    lines: [{ lineId: id + 1, selfId: 1459, count: 200, price }] });
put(10, 30, 2448, 1, 1); put(20, 40, 2342, 1, 0);
const buyer = { characterId: 1, phase: 'cold', activity: 'shopping', currentRegion: 'Giran',
    loc: { locX: 83396, locY: 147904, locZ: -3400 }, inventory: {}, adena: 1000000,
    stats: { money: [1000, .001, 0, 0] } };
const request = { actorA: 1, actorB: 30, lines: [{ payer: 0, selfId: 1459, enchant: 0,
    adId: 10, adRevision: 1, count: 118, price: 2448 }] };
const purchase = { selfId: 1459, enchant: 0, units: 118, cost: 118 * 2448 };
const witness = [[20, 21, 1, 118, 2342]];
const remember = () => Refusals.remember(buyer, board, request, purchase,
    () => Refusals.witnessCurrent(board, witness, purchase), { fundingDominance: true });
const line = () => board.records.get(10)[0];
const economy = { network: { activity: { activity: 'shopping', kind: 'buy', sourceType: 'afk',
    itemId: 1459, amount: 118, unitPrice: 2448, quoted: true, executable: true, town: 'Giran' } } };
remember();
assert(Refusals.rejects(line(), 118, buyer), 'the same buyer cannot repeat a proven overpriced sale');
assert.equal(Choice.purchase(buyer, economy, board), null, 'worker selection skips the refused seller');
assert(!Refusals.rejects(line(), 117, buyer), 'a different quantity is not covered');
assert(!Refusals.rejects(line(), 118, { ...buyer, characterId: 2 }), 'another buyer keeps its own decision');
assert(!Refusals.rejects(line(), 118, { ...buyer, currentRegion: 'Dion' }), 'a changed route requires a fresh comparison');
remember();
put(20, 40, 2500, 2, 0);
assert(!Refusals.rejects(line(), 118, buyer), 'the refusal expires when the cheaper backed source changes');
put(20, 40, 2342, 1, 0); remember();
put(10, 30, 2400, 2, 1);
assert(!Refusals.rejects(line(), 118, buyer), 'a new revision of the seller offer is evaluated again');
Refusals.clear();

// Regression: WishPurchaseEvidence and ColdOccupationSources.preparePurchase filter
// MeetingPriceRefusals and avoid local conditional sell_ads dominated by cheaper cross-town backed shops.
{
    const WishEvidence = require('../src/GameServer/Bot/Economy/WishPurchaseEvidence');
    const OccupationSources = require('../src/GameServer/Bot/Population/ColdOccupationSources');
    const Basket = require('../src/GameServer/Bot/Economy/WealthCraftPolicy');
    const BoardClaims = require('../src/GameServer/Bot/Economy/BoardClaims');
    OccupationSources.initialise();
    const evBoard = new BoardIndex();
    evBoard.put({ id: 50, ownerId: 51, revision: 1, storeType: 1, kind: 'sell_ad', custodyPolicy: 1,
        town: 'Giran', lines: [{ lineId: 52, selfId: 1867, enchant: 0, count: 1, price: 100 }] });
    evBoard.put({ id: 53, ownerId: 54, revision: 1, storeType: 1, kind: 'shop', custodyPolicy: 0,
        town: 'Giran', lines: [{ lineId: 55, selfId: 1867, enchant: 0, count: 1, price: 120 }] });
    const trip = Object.assign(town => town === 'Giran' ? 0 : 100, {
        details: town => town === 'Giran' ? { known: true, hours: 0, fees: 0 } : { known: true, hours: 0, fees: 100 }
    });
    const evBuyer = { ...buyer, characterId: 77 };
    const read = () => WishEvidence.reader(evBuyer, { board: evBoard, trip }, { npcOffersFor: () => [] })(1867);
    assert.equal(read().price, 100, 'positive control: unrefused cheaper conditional sell_ad is quoted by WishPurchaseEvidence');
    Refusals.remember(evBuyer, evBoard, { actorA: 77, actorB: 51, lines: [{ payer: 0, selfId: 1867, enchant: 0, adId: 50, adRevision: 1, count: 1, price: 100 }] },
        { selfId: 1867, enchant: 0, units: 1, cost: 100 }, () => true, { fundingDominance: true });
    assert.equal(read().price, 120, 'refused single-unit conditional sell_ad is skipped in WishPurchaseEvidence');
    Refusals.clear();

    const occBoard = new BoardIndex();
    occBoard.put({ id: 60, ownerId: 61, revision: 1, storeType: 1, kind: 'sell_ad', custodyPolicy: 1,
        town: 'Giran', lines: [{ lineId: 62, selfId: 1458, enchant: 0, count: 500, price: 700 }] });
    occBoard.put({ id: 63, ownerId: 64, revision: 1, storeType: 1, kind: 'shop', custodyPolicy: 0,
        town: 'Giran', lines: [{ lineId: 65, selfId: 1458, enchant: 0, count: 500, price: 750 }] });
    const crafter = {
        characterId: 88, phase: 'cold', activity: 'shopping', level: 40, adena: 500000,
        currentRegion: 'Giran', loc: { locX: 83396, locY: 147904, locZ: -3400 },
        vitals: { hp: 1000, maxHp: 1000, mp: 500, maxMp: 500 }, inventory: {},
        stats: { classId: 56, money: [10000, .0001, 0, 0] }
    };
    const prepFor = () => Basket.drain(OccupationSources.prepare(crafter, { board: occBoard, timestamp: Date.now() }));
    // Positive control: without refusal or cheaper cross-town backed shop, preparePurchase takes Giran conditional sell_ad @ 700.
    const baseline = Basket.drain(prepFor().options.preparePurchase(crafter, 1458, 280));
    assert.equal(baseline.lines[0].line.recordId, 60, 'positive control: unrefused local conditional sell_ad is selected');
    // Refusal filtering: remembering a refusal on 280 units skips record 60 and selects backed shop 63 (while 281 still allows 60).
    Refusals.remember(crafter, occBoard, { actorA: 88, actorB: 61, lines: [{ payer: 0, selfId: 1458, enchant: 0, adId: 60, adRevision: 1, count: 280, price: 700 }] },
        { selfId: 1458, enchant: 0, units: 280, cost: 280 * 700 }, () => true, { fundingDominance: true });
    const afterRefusal = Basket.drain(prepFor().options.preparePurchase(crafter, 1458, 280));
    assert.equal(afterRefusal.lines[0].line.recordId, 63, 'preparePurchase skips refused conditional sell_ad for matching quantity');
    const otherQty = Basket.drain(prepFor().options.preparePurchase(crafter, 1458, 281));
    assert.equal(otherQty.lines[0].line.recordId, 60, 'negative control: refusal for 280 does not reject 281 units');
    Refusals.clear();
    // Cross-town backed dominance: cheaper backed shop in Dion dominates local Giran conditional sell_ad @ 700,
    // so preparePurchase falls back to Giran backed shop 63 instead of staging a doomed conditional meeting.
    occBoard.put({ id: 66, ownerId: 67, revision: 1, storeType: 1, kind: 'shop', custodyPolicy: 0,
        town: 'Dion', lines: [{ lineId: 68, selfId: 1458, enchant: 0, count: 500, price: 500 }] });
    const dominated = Basket.drain(prepFor().options.preparePurchase(crafter, 1458, 280));
    assert.equal(dominated.lines[0].line.recordId, 63, 'cross-town cheaper backed shop prevents picking doomed local conditional sell_ad');
    // Negative control: if Dion backed shop is claimed by another bot, Giran conditional sell_ad is allowed again.
    const claimRows = new Map([['66:68', { key: '66:68', claims: [[999, 499, 'other@1', 0]] }]]);
    BoardClaims.useRows(() => claimRows);
    try {
        const claimedAlt = Basket.drain(prepFor().options.preparePurchase(crafter, 1458, 280));
        assert.equal(claimedAlt.lines[0].line.recordId, 60, 'claimed cross-town backed shop does not block local conditional sell_ad');
    } finally {
        claimRows.clear();
    }

    // Regression: cross-town backed dominance on a smaller batch must NOT trigger monotonicFail or
    // crystalsExhaustedAt and cut off larger quantities that exceed the cross-town shop's stock.
    {
        const ShotCraft = require('../src/GameServer/Bot/Economy/ShotCraftPolicy');
        const Recipes = invoke('GameServer/Items/C4RecipeItems');
        const limitedBoard = new BoardIndex();
        // Giran conditional sell_ad has 500 D-crystals @ 25000; Dion backed shop has only crystalReq @ 500 (cheaper even with Giran->Dion trip); NO local Giran backed shop.
        limitedBoard.put({ id: 70, ownerId: 71, revision: 1, storeType: 1, kind: 'sell_ad', custodyPolicy: 1,
            town: 'Giran', lines: [{ lineId: 72, selfId: 1458, enchant: 0, count: 500, price: 25000 }] });
        limitedBoard.put({ id: 73, ownerId: 74, revision: 1, storeType: 1, kind: 'shop', custodyPolicy: 0,
            town: 'Dion', lines: [{ lineId: 75, selfId: 1458, enchant: 0, count: 4, price: 500 }] });
        // Also seed a Soul Ore backed line in Giran and a profitable D-shot buy exit in Giran.
        limitedBoard.put({ id: 76, ownerId: 77, revision: 1, storeType: 1, kind: 'shop', custodyPolicy: 0,
            town: 'Giran', lines: [{ lineId: 78, selfId: 1785, enchant: 0, count: 500, price: 250 }] });
        const dShot = Recipes.resolveByRecipeId(20);
        const crystalReq = Number(dShot.materials.find(row => Number(row.selfId) === 1458).amount);
        // Ensure Dion backed stock covers batch 1 (crystalReq) but NOT batch 2 (crystalReq * 2).
        limitedBoard.put({ id: 73, ownerId: 74, revision: 2, storeType: 1, kind: 'shop', custodyPolicy: 0,
            town: 'Dion', lines: [{ lineId: 75, selfId: 1458, enchant: 0, count: crystalReq, price: 500 }] });
        const shotCrafter = {
            ...crafter, characterId: 89, level: 25, adena: 500000,
            vitals: { hp: 1000, maxHp: 1000, mp: 1000, maxMp: 1000 },
            stats: { classId: 56, money: [10000, .0001, 0, 0] }
        };
        const prepared = Basket.drain(OccupationSources.prepare(shotCrafter, { board: limitedBoard, timestamp: Date.now() }));
        assert.equal(prepared.options.preparePurchase.monotonic, true, 'preparePurchase stays monotonic when no refusals exist');
        const small = Basket.drain(prepared.options.preparePurchase(shotCrafter, 1458, crystalReq, { npc: false }));
        assert.equal(small.whole, false, 'batch 1 is rejected because Dion backed shop dominates Giran sell_ad');
        assert.equal(small.dominated, true, 'dominated small batch carries dominated: true marker');
        const large = Basket.drain(prepared.options.preparePurchase(shotCrafter, 1458, crystalReq * 2, { npc: false }));
        assert.equal(large.whole, true, 'batch 2 exceeds Dion stock and succeeds via Giran conditional sell_ad');
        assert.equal(large.lines[0].line.recordId, 70);

        // WealthCraftPolicy.searchQuantity with monotonicPurchase: true must NOT break at batch 1.
        const synthRecipe = { recipeId: 999001, productId: 1463, productCount: 100, mpCost: 10, level: 1, successRate: 100,
            materials: [{ selfId: 1458, amount: crystalReq }] };
        const fakeExit = { type: 'buy_order', town: 'Giran', price: 400, count: 100000, tripDetails: { hours: 0, fees: 0 } };
        const foundQty = Basket.drain(Basket.searchQuantity({
            state: shotCrafter, recipe: synthRecipe, planFor: () => null, exits: [fakeExit], ownedFor: () => null,
            context: { ...prepared.context, hourAdena: 100, mpPerHour: 1000, monotonicPurchase: true,
                preparePurchase: (id, missing) => prepared.options.preparePurchase(shotCrafter, id, missing, { npc: false }) }
        }));
        assert(foundQty && foundQty.batches >= 2,
            'WealthCraftPolicy.searchQuantity continues past dominated batch 1 and selects larger batch >= 2');

        // ShotCraftPolicy.createShot with monotonicPurchase: true must NOT set crystalsExhaustedAt on dominated batch 1.
        const shotCursor = ShotCraft.createShot(shotCrafter, [20], { ...prepared.context, hourAdena: 100, mpPerHour: 1000 }, {
            ...prepared.options, knownShotRecipes: [20],
            prepareExits: function* () { yield 'exit'; return [fakeExit]; },
            gearRowsFor: function* () {}
        });
        const shotPlan = Basket.drain(shotCursor.iterator);
        assert(shotPlan?.craft && shotPlan.craft.batches >= 2,
            'ShotCraftPolicy continues past dominated crystal batch 1 and selects a larger valid batch');

        // Negative control on the same fixture: genuine stock exhaustion (no offers) STILL sets meta.monotonicFail = true.
        const emptyBoard = new BoardIndex();
        const emptyPrep = Basket.drain(OccupationSources.prepare(shotCrafter, { board: emptyBoard, timestamp: Date.now() }));
        const emptyMeta = { monotonicFail: false };
        const emptyBasket = Basket.drain(Basket.prepareBasket(synthRecipe, () => null, () => null, 1, {
            ...emptyPrep.context, monotonicPurchase: true,
            preparePurchase: (id, missing) => emptyPrep.options.preparePurchase(shotCrafter, id, missing, { npc: false })
        }, emptyMeta));
        assert.equal(emptyBasket, null);
        assert.equal(emptyMeta.monotonicFail, true,
            'negative control: genuine stock exhaustion still trips meta.monotonicFail');
    }
}
console.log('PASS sell-ad price refusal is buyer, quantity, route, source and revision specific');
