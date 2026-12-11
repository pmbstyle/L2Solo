// Trading on the board by trips: what a trip
// costs, where a bot with karma may go, and the decisions built on them.
const assert = require('assert');
const fs = require('node:fs');
const nodePath = require('node:path');
const isolated = require('./helpers/isolatedSocialDatabase')('board_trips', nodePath.resolve(__dirname, '..'));
require('./helpers/databaseIsolation');
require('../src/Global');
isolated.assertConfigured(options.default);

const DataCache = invoke('GameServer/DataCache');
DataCache.init();
const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const ColdTrip = invoke('GameServer/Bot/Population/ColdTrip');
const Karma = invoke('GameServer/Karma');
const OfferOrder = invoke('GameServer/Bot/Economy/OfferOrder');
const TownRespawn = invoke('GameServer/World/TownRespawn');
const Efficiency = invoke('GameServer/Bot/AI/BotHuntEfficiency');

async function checkBoardTrips() {
const HOUR_MS = 3600000;
const town = (name) => Object.values(TownRespawn.towns).find((candidate) => candidate.name === name);
const SPOT = { locX: 20000, locY: 140000, locZ: -3000 };

function hunter(extra = {}) {
    return { characterId: 990001, level: 40, adena: 500000, loc: { ...SPOT },
        inventory: { 736: { selfId: 736, amount: 5 } }, stats: {}, ...extra };
}

// 1. A trip costs the way there and back (item 8): the town leg the trip
// builder plans plus the return to the spot, at the bot's hour, and the fee.
{
    const state = hunter();
    const hour = Efficiency.hourValue(state, Date.now()).perHour;
    const giran = town('Giran');
    const plan = ColdTrip.townPlan(state, giran);
    const back = ColdTrip.spotPlan({ ...state, loc: ColdTrip.point(giran) }, SPOT).durationMs;
    assert(back > 0);
    const expected = Math.round((plan.durationMs + back) / HOUR_MS * hour) + plan.route.fee;
    assert.strictEqual(OfferOrder.tripCost(state)('Giran'), expected, 'round trip');
}
// The author's fixed shot merchant supplies the trips (off by default since T116).
Config.staticShotsDisabled = false;

// 2. A bot with karma enters no town but Floran, on foot (E48).
{
    const red = hunter({ stats: { karma: 720 } });
    assert.strictEqual(ColdTrip.townPlan(red, town('Giran')), null, 'Giran is closed to a PK');
    const floran = ColdTrip.townPlan(red, town(Karma.TOWN_NAME));
    assert.strictEqual(floran.method, 'walk');
    assert.strictEqual(floran.scroll, false);
    assert.strictEqual(floran.route.fee, 0);
    const cost = OfferOrder.tripCost(red);
    assert.strictEqual(cost('Dion'), Infinity);
    assert(Number.isFinite(cost(Karma.TOWN_NAME)) && cost(Karma.TOWN_NAME) > 0, 'Floran is priced');
    const trip = ColdTrip.toTown(red, { to: { ...ColdTrip.point(town(Karma.TOWN_NAME)) }, townName: Karma.TOWN_NAME,
        arrivalActivity: 'shopping' }, 1000);
    assert.strictEqual(trip.stats.travel.method, 'walk');
    assert.strictEqual(trip.inventory[736].amount, 5, 'no scroll is read');
    assert.strictEqual(Karma.townFor(720, 'Giran'), Karma.TOWN_NAME);
    assert.strictEqual(Karma.townFor(0, 'Giran'), 'Giran');
}

// 3. The shop town: one weighted roll over the towns with shop
// places, by the item's buyers there less the trip; the author's grade table
// seeds it while its counter has no deals.
{
    const MarketCounters = invoke('GameServer/Bot/Economy/MarketCounters');
    const MarketTownPolicy = invoke('GameServer/Bot/Economy/MarketTownPolicy');
    const PriceDecision = invoke('GameServer/Bot/Economy/PriceDecision');
    const SABER = 123;
    const flatTrip = () => 1000;
    const tally = (items, state = hunter(), runs = 400) => {
        const counts = new Map();
        for (let run = 0; run < runs; run++) {
            const town = MarketTownPolicy.shopTown(state, items, { tripCost: flatTrip, timestamp: 5000, rollKey: ['t', run] });
            counts.set(town, (counts.get(town) || 0) + 1);
        }
        return counts;
    };
    MarketCounters.reset();
    const seed = MarketTownPolicy.targetTownForItems(hunter(), [{ selfId: SABER }]);
    const seeded = tally([{ selfId: SABER, price: 50000, count: 1 }]);
    assert(seeded.get(seed) >= 380, `the seed town takes the roll (${seed}: ${seeded.get(seed)})`);
    // Buyers of 'gear d': three in Giran for each one in Gludio.
    for (let deal = 0; deal < 40; deal++) MarketCounters.deal(SABER, 50000, 1, 1000 + deal, 7, deal % 4 ? 'Giran' : 'Gludio');
    const rolled = tally([{ selfId: SABER, price: 50000, count: 1 }]);
    assert.strictEqual(rolled.get(seed), 400, 'category history cannot replace an unsupported item/town forecast');
    // A trip that costs more than the shop would see there leaves it nothing.
    const farGiran = MarketTownPolicy.shopTown(hunter(), [{ selfId: SABER, price: 50000, count: 1 }],
        { tripCost: (name) => (name === 'Giran' ? 1e9 : 0), timestamp: 5000, rollKey: ['far'] });
    assert.notStrictEqual(farGiran, 'Giran');
    assert.strictEqual(MarketTownPolicy.shopTown(hunter({ stats: { karma: 1 } }), [{ selfId: SABER, price: 1, count: 1 }]),
        Karma.TOWN_NAME, 'a PK opens in Floran');
    // The decision is made once: a bot that chose keeps its town.
    const chose = hunter({ stats: { shopTown: { town: 'Dion', at: 1 } } });
    assert.deepStrictEqual(MarketTownPolicy.openingTown(chose, [{ selfId: SABER, price: 50000, count: 1 }]),
        { town: 'Dion', shopTown: null });
    const fresh = MarketTownPolicy.openingTown(hunter(), [{ selfId: SABER, price: 50000, count: 1 }], 7000);
    assert.deepStrictEqual(fresh.shopTown, { town: fresh.town, at: 7000 }, 'a new decision is returned to keep');
    // The weighted roll: zero-valued options together keep TendencyRoll.MIN.
    const options = [{ action: 'a', value: 100 }, { action: 'b', value: 0 }, { action: 'c', value: -5 }];
    let others = 0;
    for (let run = 0; run < 2000; run++) if (PriceDecision.chooseByWeight(options, ['w', run]).action !== 'a') others += 1;
    assert(others > 10 && others < 90, `the floor is small and never zero (${others} of 2000)`);
    MarketCounters.reset();
}

// 4. A buy ad is answered by the side that acts: a seller
// chooses it in its sale decision when the ad's price less its trip there
// beats listing, the NPC and keeping; it sells only in the ad's town.
{
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    const ListingPolicy = invoke('GameServer/Bot/Economy/MarketListingPolicy');
    const MarketPricing = invoke('GameServer/Bot/Economy/MarketPricing');
    const World = invoke('GameServer/World/World');
    World.user = { sessions: [], revision: 0 };
    const STEM = 1864;
    AfkTrade.refreshRecord({ id: 995001, ownerId: 995000, ownerName: 'Wanted', ownerAccount: 'bot_995000', kind: 'buy_ad',
        storeType: AfkTrade.BUY, status: 'active', town: 'Dion', title: '', revision: 1, expiresAt: 0, locX: 0, locY: 0, locZ: 0,
        appearance: {}, lines: [{ id: 9950011, selfId: STEM, name: 'Stem', count: 40, price: 900, enchant: 0 }] });
    const seller = (activity, loc, region) => ({ characterId: 995100, accountName: 'bot_995100', name: 'Stems', level: 30,
        phase: 'cold', activity, currentRegion: region, adena: 20000, loc: { ...loc },
        inventory: { [STEM]: { selfId: STEM, name: 'Stem', amount: 30, kind: 'Other.Material', rank: 'none' } },
        stats: { generatedCold: true }, vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 } });
    const inDion = seller('shopping', town('Dion'), 'Dion');
    const ctx = ListingPolicy.traderContext(inDion, {});
    const answer = MarketPricing.bestAnswer(STEM, ctx, { units: 30 });
    assert.strictEqual(answer.line.town, 'Dion');
    assert.strictEqual(answer.count, 30);
    assert.strictEqual(answer.net, 900 * 30, 'no trip to the town the bot stands in');
    // One bag and board roll once (the roll stands on the item's facts); twenty
    // trials name their own rolls to sample the choice.
    let chosen = 0;
    for (let run = 0; run < 20; run++) {
        const market = ListingPolicy.evaluate(inDion, { now: 1000, decisionPoint: `trial:${run}` });
        if (market.answers.some((entry) => entry.line.town === 'Dion' && entry.count === 30)) chosen += 1;
    }
    assert(chosen >= 18, `a generous ad in the bot's own town is answered (${chosen} of 20)`);
    // Far away the trip is part of the price: a long trip at a high hour
    // leaves nothing to answer it for.
    const far = seller('hunting', { locX: -80000, locY: 240000, locZ: -3000 }, 'Talking Island');
    const farCtx = { ...ListingPolicy.traderContext(far, {}), travel: () => 900 * 30 };
    assert.strictEqual(MarketPricing.bestAnswer(STEM, farCtx, { units: 30 }).net, 0);
    AfkTrade._resetForTests();
}

// 5. The cheapest town for a stack: the board's lines of each
// town, then its NPC as one more offer, plus the trip; the whole amount first.
{
    const OfferQuery = invoke('GameServer/Bot/Economy/OfferQuery');
    const { BoardIndex, SELL } = require('../src/GameServer/AfkTrade/BoardIndex');
    const SHOT = 1463;
    const index = new BoardIndex();
    const put = (id, town, count, price, ownerId = 7) => index.put({ id, kind: 'sell_ad', storeType: SELL, ownerId, town,
        botOwned: true, lines: [{ lineId: id * 10, selfId: SHOT, count, price }] });
    put(1, 'Giran', 100, 80);
    put(2, 'Dion', 2000, 90);
    put(3, 'Dion', 500, 95, 99);
    put(4, 'Talking Island', 50, 120);
    const npcOffers = ['Giran', 'Dion', 'Talking Island'].map((name) => ({ town: name, price: 100 }));
    const trips = { Giran: 50000, Dion: 10000, 'Talking Island': 0 };
    const cost = (name) => trips[name] ?? Infinity;
    const best = OfferQuery.cheapestTown(index, SHOT, { amount: 3000, npcOffers, cost, excludeOwner: 99 });
    assert.strictEqual(best.town, 'Dion', 'Dion: 2,000 at 90 + 1,000 from the NPC + its trip');
    assert.deepStrictEqual(best.lines.map((entry) => [entry.line.recordId, entry.count]), [[2, 2000]], 'not its own line');
    assert.strictEqual(best.npc, 1000);
    assert.strictEqual(best.landed, 2000 * 90 + 1000 * 100 + 10000);
    trips.Dion = 30000;
    const village = OfferQuery.cheapestTown(index, SHOT, { amount: 3000, npcOffers, cost });
    assert.strictEqual(village.town, 'Talking Island', 'a dearer trip sends the bot to its own village\'s NPC');
    assert.deepStrictEqual(village.lines, [], 'a line dearer than the NPC is never taken');
    // A short wallet fills no town: the least landed price a unit wins.
    const poor = OfferQuery.cheapestTown(index, SHOT, { amount: 3000, npcOffers, cost, money: 9000 });
    assert.strictEqual(poor.whole, false);
    assert.strictEqual(poor.town, 'Talking Island');
    assert.strictEqual(OfferQuery.cheapestTown(index, SHOT, { amount: 10, npcOffers: [], cost: () => Infinity }), null);
    const filled = OfferQuery.fill([{ price: 5, count: 10, sourceId: 1 }, { price: 9, count: 10, sourceId: 2 }], 15,
        { npcPrice: 8, maxPrice: 8, money: 100 });
    assert.deepStrictEqual([filled.lines.length, filled.npc, filled.units, filled.cost], [1, 5, 15, 90]);
    // Non-finite money, npcPrice, maxPrice, amount, or line prices must never propagate NaN or bypass caps.
    const nanMoney = OfferQuery.fill([{ price: 10, count: 5, sourceId: 1 }], 3, { money: NaN, npcPrice: 10 });
    assert.deepStrictEqual([nanMoney.lines.length, nanMoney.npc, nanMoney.units, nanMoney.cost], [0, 0, 0, 0]);
    const negInfMoney = OfferQuery.fill([{ price: 10, count: 5, sourceId: 1 }], 3, { money: -Infinity, npcPrice: 10 });
    assert.deepStrictEqual([negInfMoney.lines.length, negInfMoney.npc, negInfMoney.units, negInfMoney.cost], [0, 0, 0, 0]);
    const nanNpcEmpty = OfferQuery.fill([], 0, { money: 100, npcPrice: NaN });
    assert.deepStrictEqual([nanNpcEmpty.lines.length, nanNpcEmpty.npc, nanNpcEmpty.units, nanNpcEmpty.cost], [0, 0, 0, 0]);
    const nanNpcFilled = OfferQuery.fill([{ price: 10, count: 5, sourceId: 1 }], 3, { money: 100, npcPrice: NaN });
    assert.deepStrictEqual([nanNpcFilled.lines.length, nanNpcFilled.npc, nanNpcFilled.units, nanNpcFilled.cost], [1, 0, 3, 30]);
    const infNpcEmpty = OfferQuery.fill([], 5, { npcPrice: Infinity });
    assert.deepStrictEqual([infNpcEmpty.lines.length, infNpcEmpty.npc, infNpcEmpty.units, infNpcEmpty.cost], [0, 0, 0, 0]);
    const infNpcBoard = OfferQuery.fill([{ price: 10, count: 5, sourceId: 1 }], 5, { npcPrice: Infinity });
    assert.deepStrictEqual([infNpcBoard.lines.length, infNpcBoard.npc, infNpcBoard.units, infNpcBoard.cost], [1, 0, 5, 50]);
    const negInfNpc = OfferQuery.fill([], 5, { npcPrice: -Infinity });
    assert.deepStrictEqual([negInfNpc.lines.length, negInfNpc.npc, negInfNpc.units, negInfNpc.cost], [0, 0, 0, 0]);
    const nanMaxPrice = OfferQuery.fill([{ price: 10, count: 5, sourceId: 1 }], 5, { money: 100, maxPrice: NaN, npcPrice: 10 });
    assert.deepStrictEqual([nanMaxPrice.lines.length, nanMaxPrice.npc, nanMaxPrice.units, nanMaxPrice.cost], [0, 0, 0, 0]);
    const infLinePrice = OfferQuery.fill([{ price: Infinity, count: 5, sourceId: 1 }, { price: 10, count: 5, sourceId: 2 }], 3, { money: Infinity });
    assert.deepStrictEqual([infLinePrice.lines.length, infLinePrice.npc, infLinePrice.units, infLinePrice.cost], [1, 0, 3, 30]);
    const infAmount = OfferQuery.fill([{ price: 10, count: Infinity, sourceId: 1 }], Infinity, { npcPrice: 10 });
    assert.deepStrictEqual([infAmount.lines.length, infAmount.npc, infAmount.units, infAmount.cost], [0, 0, 0, 0]);
    const unlimitedLine = OfferQuery.fill([{ price: 10, count: Infinity, sourceId: 1 }], 5, { money: 100 });
    assert.deepStrictEqual([unlimitedLine.lines.length, unlimitedLine.npc, unlimitedLine.units, unlimitedLine.cost], [1, 0, 5, 50]);
    const fractionalLine = OfferQuery.fill([{ price: 10, count: 2.7, sourceId: 1 }], 5, { money: 100 });
    assert.deepStrictEqual([fractionalLine.lines.length, fractionalLine.npc, fractionalLine.units, fractionalLine.cost], [1, 0, 2, 20]);
    const overflowBudget = OfferQuery.fill([{ price: 1e308, count: 10, sourceId: 1 }], 15, { money: Infinity, npcPrice: 1e308 });
    assert.deepStrictEqual([overflowBudget.lines.length, overflowBudget.npc, overflowBudget.units], [1, 5, 15]);
    const infNpcTown = OfferQuery.cheapestTown(index, SHOT, {
        amount: 50,
        npcOffers: [{ town: 'Talking Island', price: Infinity }],
        cost: (name) => (name === 'Talking Island' ? 0 : Infinity)
    });
    assert.strictEqual(infNpcTown.town, 'Talking Island');
    assert.strictEqual(infNpcTown.npc, 0);
    assert.strictEqual(infNpcTown.units, 50);
}

// 6. An errand (ColdMarketService.acquire) is a market goal: the author's
// market trip takes the bot to its town (a party member by its party's
// market break), where the purchase is made on arrival.
{
    const NeedsEvaluator = invoke('GameServer/Bot/Goals/NeedsEvaluator');
    const GoalExecutor = invoke('GameServer/Bot/Goals/GoalExecutor');
    const ColdMarketService = invoke('GameServer/Bot/Economy/ColdMarketService');
    const errand = { selfId: 1463, amount: 2000, town: 'Dion', money: 50000, maxPrice: null, purpose: 'shots', at: 1 };
    const state = { ...hunter({ stats: { marketErrand: errand } }), phase: 'cold', activity: 'hunting', accountName: 'bot_990001',
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 } };
    const goal = NeedsEvaluator.evaluate(state, { now: 1000 }).find((candidate) => candidate.type === 'market_errand');
    assert(goal, 'the errand is a goal');
    assert.strictEqual(goal.plan.marketTown, 'Dion');
    // On a visit to another town the errand waits for the visit's end: this town's stops come first.
    const visiting = { ...state, activity: 'shopping', currentRegion: 'Giran' };
    assert(!NeedsEvaluator.evaluate(visiting, { now: 1000, economy: { network: { activity: null } } })
        .some(candidate => candidate.type === 'market_errand'), 'a Giran visit is not spent on the Dion errand');
    assert.strictEqual(goal.target.itemId, 1463);
    // The errand's town and arrival are the subject here (its road was weighed when it was taken).
    // A bot in the field travels to Dion and shops on arrival.
    const field = { ...state, loc: { locX: 30000, locY: 140000, locZ: -3000 } };
    const travel = GoalExecutor.beginMarketTravel(field, { ...goal, status: 'active' }, 1000);
    assert.strictEqual(travel.activity, 'traveling');
    assert.strictEqual(travel.stats.travel.townName, 'Dion');
    assert.strictEqual(travel.stats.travel.arrivalActivity, 'shopping');
    // A bot standing in Dion (its spot here is inside the town) does the errand there: no trip, no arrival.
    const here = GoalExecutor.beginMarketTravel(state, { ...goal, status: 'active' }, 1000);
    assert(here.activity === 'shopping' && here.currentRegion === 'Dion' && !here.stats.travel,
        'a bot standing in the errand\'s town shops there');
    assert.deepStrictEqual(ColdMarketService.errandGoal(errand).plan.marketTown, 'Dion');
}

// 7. A crafter's material purchase weighs the landed price (item 7): an
// offer a little cheaper in a far town loses to one in the town it stands in.
{
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    const NeedsEvaluator = invoke('GameServer/Bot/Goals/NeedsEvaluator');
    const STEM = 1864;
    const ad = (id, town, price) => AfkTrade.refreshRecord({ id, ownerId: 996000 + id % 10, ownerName: 'S', ownerAccount: 'bot_996',
        kind: 'sell_ad', storeType: AfkTrade.SELL, status: 'active', town, title: '', revision: 1, expiresAt: 0,
        locX: 0, locY: 0, locZ: 0, appearance: {}, lines: [{ id: id * 10, selfId: STEM, name: 'Stem', count: 10, price, enchant: 0 }] });
    ad(996001, 'Giran', 95);
    ad(996002, 'Dion', 100);
    const crafter = { characterId: 996100, accountName: 'bot_996100', name: 'Crafter', level: 40, phase: 'cold',
        activity: 'shopping', currentRegion: 'Dion', loc: { ...town('Dion') }, adena: 5000000,
        vitals: { hp: 100, maxHp: 100, mp: 100, maxMp: 100 }, inventory: {},
        stats: { equipmentPlan: { status: 'active', strategy: 'craft', recipeId: 1,
            materials: [{ selfId: STEM, amount: 10, missing: 10, farmEffort: 1e6 }] } } };
    const ColdMarketService = invoke('GameServer/Bot/Economy/ColdMarketService');
    // A stale acquisition field is not a cold wish decision (FX-C1).
    // Preserve that missing-decision contract separately from the trip quote.
    const missingDecision = NeedsEvaluator.evaluate(crafter, { now: 1000 });
    assert(!missingDecision.some(candidate => candidate.type === 'buy_craft_material'),
        'without a worker decision main must not invent a material-shopping leaf');
    // The native planner owns stack/town selection. This is an offer quote,
    // with the original wallet as its pre-filter bound, not an admitted spend
    // or a fabricated money packet. Its public errand adapter keeps the same
    // town assertion while testing the actual landed-price owner.
    const materialPlan = ColdMarketService.planPurchase(crafter, STEM, 10,
        { money: crafter.adena, timestamp: 1000 });
    const goal = materialPlan ? ColdMarketService.errandGoal(materialPlan) : null;
    assert.strictEqual(goal?.plan?.marketTown, 'Dion', `the near offer wins by its landed price (${goal?.plan?.marketTown})`);
    AfkTrade._resetForTests();
}

// 8. Sell lines and buy ads share one stateless review. A buy ad keeps its
// worth and exact fills in the line; fills say the bid is no higher and
// sellers of the same counter who went elsewhere say it is higher.
{
    const MarketCounters = invoke('GameServer/Bot/Economy/MarketCounters');
    const MarketPricing = invoke('GameServer/Bot/Economy/MarketPricing');
    const PriceBelief = invoke('GameServer/Bot/Economy/PriceBelief');
    const PriceDecision = invoke('GameServer/Bot/Economy/PriceDecision');
    const { BoardIndex, BUY } = require('../src/GameServer/AfkTrade/BoardIndex');
    const STEM = 1864;
    const me = 997001;
    const run = (dealsBy) => {
        MarketCounters.reset();
        const t0 = 1800000000000;
        for (let deal = 0; deal < 10; deal++) MarketCounters.deal(STEM, 200, 5, t0 + deal, 5, 'Giran', 5);
        const board = new BoardIndex({ groupOf: MarketCounters.counterOf });
        const state = { characterId: me, level: 30, adena: 50000, activity: 'resting', loc: { ...SPOT }, inventory: {}, stats: {} };
        const ctx = MarketPricing.traderContext(state, { board, persona: { traits: {}, understanding: 0.5 }, npcOffersFor: () => [],
            timestamp: t0 + 100, knowledgeEnabled: false });
        // N79 derives current OwnWorth from native usefulness/money price.
        // These original empty-bag inputs need no Stem, so a new ad is refused.
        const nativeWorth = ctx.economy.itemUsefulness(STEM) / ctx.economy.moneyPrice;
        assert.strictEqual(ctx.economy.worth(STEM), nativeWorth);
        assert.strictEqual(nativeWorth, 0, 'no native Stem use is manufactured from legacy metadata');
        assert.strictEqual(MarketPricing.bid(STEM, ctx, { units: 20, worth: 400, cap: 400, rollKey: ['b'] }), null,
            'legacy metadata cannot fund a new bid above current OwnWorth');
        // This branch is explicitly a historical standing-line learning unit,
        // not a new native buy-ad publication or physical SQLite trade. Preserve
        // the original prior/market/trader/grid/roll and worth400 metadata that
        // MarketPricing.look reads from an already open line.
        const historical = PriceDecision.chooseBid(PriceBelief.prior(STEM, ctx),
            PriceDecision.marketFor(STEM, { board: ctx.board, ownerId: ctx.characterId, units: 20,
                tripCost: ctx.tripCost, npcOffers: ctx.npcOffersFor(STEM), timestamp: ctx.timestamp }),
            ctx.trader, { worth: 400, cap: 400 }, ['b']);
        const chosen = historical ? { ...historical, pricing: MarketPricing.lineState(STEM, ctx,
            { price: historical.price, storeType: BUY, worth: 400 }) } : null;
        assert(chosen, 'a bid');
        assert.strictEqual(chosen.pricing.worth, 400, 'the line carries the authored worth');
        board.put({ id: 1, kind: 'buy_ad', storeType: BUY, ownerId: me, town: 'Giran', botOwned: true,
            revision: 1, lines: [{ lineId: 10, selfId: STEM, count: dealsBy === me ? 8 : 20,
                price: chosen.price, fills: dealsBy === me ? 6 : 0, pricing: chosen.pricing }] });
        for (let deal = 0; deal < 6; deal++) MarketCounters.deal(STEM, chosen.price, 2, t0 + 200 + deal, 9, 'Giran', dealsBy);
        // A standing bid is reviewed at the owner's current prepared value
        // (b8516c65, 6f5a2b65), not the worth authored into the line. Supply
        // that current value as 400 so only the observed prior moves.
        const reviewCtx = { ...ctx, timestamp: t0 + 4000000, preparedWorth: id => Number(id) === STEM ? 400 : NaN };
        const publicPrior = PriceBelief.prior(STEM, reviewCtx);
        const before = publicPrior.mu;
        const observations = PriceBelief.lineObservations(board.ownerLines(me)[0], publicPrior, reviewCtx);
        assert.strictEqual(observations.length, 1);
        assert.strictEqual(observations[0][1], 6, 'six transactions supply six observations despite twelve units');
        // A fill of the bid says sellers ask no more than it, a seller passing it to others
        // that the price is above it: each is a bound at half a width beyond the bid, and a
        // belief already on its side of the bound stays where it is. (The old pin took the
        // bound itself, so a bid filled below a belief raised the belief and a line passed
        // under one pulled it back up to the line: a crafter's ceiling ask, passed by every
        // deal in its town at 40, kept its ceiling.)
        const bound = Math.log(chosen.price) + (dealsBy === me ? -1 : 1) * 0.5 * PriceBelief.sigma(publicPrior);
        assert(Math.abs(observations[0][0] - (dealsBy === me ? Math.min(before, bound) : Math.max(before, bound))) < 1e-12,
            'BUY own fills observe at most below the bid, passed sellers at least above it');
        const chooseBid = PriceDecision.chooseBid;
        let after;
        let looked;
        let reviewCalls = 0;
        let reviewChoice;
        try {
            PriceDecision.chooseBid = (belief, market, trader, options, ...rest) => {
                reviewCalls++;
                after = belief.mu;
                assert.strictEqual(options.worth, 400, 'review uses the owner current worth, not its moving public prior');
                reviewChoice = chooseBid(belief, market, trader, options, ...rest);
                return reviewChoice;
            };
            looked = MarketPricing.look(state, board.ownerLines(me), reviewCtx);
        } finally { PriceDecision.chooseBid = chooseBid; }
        assert.strictEqual(reviewCalls, 1, 'the native counter event reaches the shared bid choice');
        if (reviewChoice && reviewChoice.price === chosen.price) {
            assert.strictEqual(looked, null, 'a learned near-best standing bid needs no line mutation');
        } else if (reviewChoice) {
            assert(looked?.reprices.some(move => move.price === reviewChoice.price), 'a new native price is returned as a proposal');
        } else assert(looked?.withdrawals.length, 'the native refusal proposes withdrawal');
        assert.strictEqual(board.ownerLines(me)[0].price, chosen.price, 'stateless review leaves the standing board line unchanged');
        assert(Number.isFinite(after), 'shared bid decision received the observed prior');
        const observationWeight = observations.reduce((sum, row) => sum + row[1], 0);
        const expectedAfter = (publicPrior.K * before + observations.reduce((sum, row) => sum + row[0] * row[1], 0))
            / (publicPrior.K + observationWeight);
        assert(Math.abs(after - expectedAfter) < 1e-12, 'review uses the unchanged weighted line-observation update');
        return { before, after, price: chosen.price, observation: observations[0][0] };
    };
    const filled = run(me);
    // A below-bid observation never exceeds the fresh public prior (a bound
    // the prior already meets leaves it); mirror ordering below is the
    // direction contract, independent of removed speculative priors.
    assert(filled.after >= Math.min(filled.before, filled.observation)
        && filled.after <= Math.max(filled.before, filled.observation));
    const passed = run(5);
    assert.strictEqual(passed.before, filled.before, 'the mirror comparison starts from the same fresh public prior');
    assert.strictEqual(passed.price, filled.price, 'the mirror comparison uses the same standing bid');
    assert(passed.after > filled.after, 'sellers selling to others say it is higher');
    MarketCounters.reset();
}

// 9. A legacy arrival plan fills the town's cheaper public line before its
// NPC remainder. A plan alone does not supply native execution authority.
await (async () => {
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
    const ColdMarketService = invoke('GameServer/Bot/Economy/ColdMarketService');
    const Database = invoke('Database');
    const kept = { upsertState: LifeState.upsertState, refreshInventory: LifeState.refreshInventory,
        buyFromShop: AfkTrade.buyFromShop, npc: Database.purchaseNpcInventoryItem };
    const buys = [];
    try {
        Database.init();
        LifeState.upsertState = async (state) => state;
        AfkTrade.buyFromShop = async (_id, _store, selfId, amount, options) => {
            buys.push(['line', amount, options.expectedPrice]);
            return kept.buyFromShop.call(AfkTrade, _id, _store, selfId, amount, options);
        };
        LifeState.refreshInventory = async (state) => state;
        Database.purchaseNpcInventoryItem = async (_id, item, ...args) => {
            buys.push(['merchant', item.amount, item.unitPrice]);
            return kept.npc.call(Database, _id, item, ...args);
        };
        // A bot buys no static shot row: the board line is its only D soulshot supply.
        const cheaper = 100;
        AfkTrade.refreshRecord({ id: 998001, ownerId: 998000, ownerName: 'Seller', ownerAccount: 'bot_998000', kind: 'sell_ad',
            storeType: AfkTrade.SELL, status: 'active', town: 'Dion', title: '', revision: 1, expiresAt: 0, locX: 0, locY: 0, locZ: 0,
            appearance: {}, lines: [{ id: 9980011, selfId: 1463, name: 'Soulshot: D-grade', count: 500, price: cheaper, enchant: 0 }] });
        const arrived = { ...hunter(), phase: 'cold', activity: 'shopping', currentRegion: 'Dion', loc: { ...town('Dion') },
            adena: 300000, stats: { marketErrand: { selfId: 1463, amount: 2000, town: 'Dion', money: 180000, maxPrice: null,
                purpose: 'shots', at: Date.now() } } };
        // An errand past its 30 minutes lapsed: nothing is bought for it.
        const lapsed = { ...arrived, stats: { marketErrand: { ...arrived.stats.marketErrand, at: Date.now() - 31 * 60 * 1000 } } };
        assert.strictEqual((await ColdMarketService.tryPurchase(lapsed, null)).purchased, false);
        assert.deepStrictEqual(buys, [], 'a lapsed errand buys nothing');
        const planned = ColdMarketService.planPurchase(arrived, 1463, 2000,
            { money: 180000, towns: ['Dion'], purpose: 'shots' });
        assert.deepStrictEqual(planned.lines.map(entry => [entry.count, entry.price]), [[500, cheaper]],
            'the original quote and finite stock supply what the board holds');
        assert.strictEqual(Number(planned.npc || 0), 0, 'no static merchant supplies the remaining units');
        assert.strictEqual(planned.cost, 500 * cheaper);
        // ARCH-NOTE: the original unit had synthetic board/state projections
        // and mocked physical writers, with no declared SQL owner/life row.
        // It now proves the native admission refusal rather than inventing an
        // E2 receipt. Real admitted success/replay is covered by its own fixture.
        const before = structuredClone(arrived);
        await ColdMarketService.tryPurchase(arrived, null).catch(() => null);
        assert.deepStrictEqual(arrived, before, 'the attempt leaves the original wallet, bag and errand');
        assert.deepStrictEqual(buys, [['line', 500, cheaper]], 'the board line alone is tried; no static merchant');
        assert.deepStrictEqual(await Database.fetchItems(arrived.characterId), [],
            'synthetic bag projections never mint native holdings');
    } finally {
        Object.assign(LifeState, { upsertState: kept.upsertState, refreshInventory: kept.refreshInventory });
        Database.purchaseNpcInventoryItem = kept.npc;
        AfkTrade.buyFromShop = kept.buyFromShop;
        AfkTrade._resetForTests();
        await Database.close();
    }
    console.log('Board trips: trip cost, karma towns, the shop town, buy-ad answers, the cheapest town, errands, landed material'
        + ' prices, the buy-ad look and arrival admission boundary passed');
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});

}
checkBoardTrips().catch(error => {
    console.error(error);
    process.exitCode = 1;
}).finally(() => {
    fs.rmSync(isolated.directory, { recursive: true, force: true });
});
