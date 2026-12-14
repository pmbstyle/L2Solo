const FailureLog = require('../../../FailureLog');
const { SELL } = require('../../AfkTrade/BoardIndex');
const Funding = require('../Economy/PurchaseFunding');
const Packet = require('../Economy/StatsPacket');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const { fnv1a32 } = require('../Fnv1a');
const MAX_BYTES = 768;
const MAX_SHOT_BYTES = 128;
const { COMMAND_HEADER_BYTES, MAX_SHOT_PAYLOAD_BYTES } = require('./ColdEconomyDecision');
const MAX_PLAN_PAYLOAD_BYTES = MAX_BYTES - COMMAND_HEADER_BYTES - 32 - 8;
const BoardRules = require('../../AfkTrade/BoardRules');
const Listing = require('../Economy/MarketListingPolicy');
const Ready = require('../Economy/ReadyTradeChoice');
const Alternative = require('../Economy/BidPurchaseAlternative');
const NeedsEvaluator = require('../Goals/NeedsEvaluator');
const BuyAds = require('../Economy/BuyAdPolicy');
const TradeIntent = require('../Economy/TradeIntent');
const Shots = require('../Economy/ShotCraftPolicy');
const MarketPricing = require('../Economy/MarketPricing');
const PriceBelief = require('../Economy/PriceBelief');
const Trace = require('../DecisionTrace');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopColdEconPlanSellSigma', 'botPopColdEconPlanBuyBatch', 'botPopColdEconPlanSellWithdraw',
    'botPopColdEconPlanBuyShopPolicy', 'botPopColdEconPlanUnprepared',
    'botPopColdEconPlanCanActState', 'botPopColdEconPlanLearnRecipeReady'
])();

function acts(plan) {
    return !!plan && !!(plan.learnRecipe || plan.take || plan.travel || plan.shot || plan.sell?.length || plan.withdraw?.length || plan.buyAds?.length);
}

function prepare(state, economy, options = {}) {
    const iterator = prepareNative(state, economy, options);
    return Diagnostics.active() ? measured(iterator) : iterator;
}
function* measured(iterator) {
    if (Diagnostics.active()) Diagnostics.count('plan_compute', 'request');
    let elapsed = 0, next;
    try {
        do {
            const diagnostic = Diagnostics.active(), started = diagnostic ? performance.now() : 0;
            next = iterator.next();
            if (diagnostic && Diagnostics.active()) elapsed += performance.now() - started;
            if (!next.done) yield next.value;
        } while (!next.done);
        if (Diagnostics.active()) {
            Diagnostics.count('plan_compute', 'build');
            Diagnostics.duration('plan_compute', elapsed);
        }
        return next.value;
    } finally {
        if (!next?.done) iterator.return();
    }
}
function canAct(state, economy, now) {
    return addon.botPopColdEconPlanCanActState(
        Boolean(economy.intentPending), typeof state.activity === 'string' ? state.activity : undefined,
        Boolean(state.stats?.tradeMeeting), Boolean(state.incomingPending)
    ) && !invoke('GameServer/Bot/Population/SurvivalFloor').forState(state, Number(now) || Date.now());
}
const TOWN_LEAVES = new Set(['shopping', 'selling', 'improving']);
function leafStart(state, economy, options = {}) {
    const leaf = economy?.network?.activity;
    const take = canAct(state, economy, options.now)
        ? Ready.purchase(state, economy, options.board) || Ready.clanCraftPurchase(state, economy, options.board) : null;
    if (take) return { take, sell: [], withdraw: [], travel: null };
    if (!TOWN_LEAVES.has(leaf?.activity) || !leaf.rootKey) return null;
    const itemId = Number(leaf.itemId || (typeof leaf.object === 'number' ? leaf.object : leaf.object?.itemId) || 0);
    if (leaf.activity === 'shopping' && !(itemId > 0
        && require('./ColdEconomyDecision').remainingToOrder(leaf, state, economy.state || state, itemId) > 0)) return null;
    return { sell: [], withdraw: [], travel: leaf.rootKey };
}
function* prepareNative(state, economy, options) {
    const wanted = state.stats?.shotRecipeDemand;
    const recipe = wanted && invoke('GameServer/Items/C4RecipeItems').resolveByRecipeId(Number(wanted.recipeId));
    const learnId = state.phase === 'cold' && recipe && Shots.SHOT_RECIPE_ITEM_IDS.has(Number(recipe.recipeItemId))
        ? addon.botPopColdEconPlanLearnRecipeReady(
            'cold', typeof state.activity === 'string' ? state.activity : undefined,
            Boolean(state.stats?.tradeMeeting), Boolean(state.incomingPending),
            Number(recipe.recipeId), Number(recipe.recipeItemId), Number(wanted.itemId),
            Number(state.inventory?.[wanted.itemId]?.amount || 0), true,
            Boolean(invoke('GameServer/Bot/Economy/CraftEligibility').canCraft(state, recipe)))
        : null;
    if (learnId != null) return { learnRecipe: learnId, sell: [], withdraw: [], travel: null };

    const canTrade = canAct(state, economy, options.now);
    const own = options.board?.ownerLines(Number(state.characterId)) || [];
    const ctx = Listing.traderContext(state, { ...options, economy });
    const limits = [];
    const bidCtx = economy.trip?.details ? { ...ctx, travelDetails: economy.trip.details } : ctx;
    for (const line of own.filter(row => row.storeType === 3 && row.count > 0 && row.pricing).slice(0, BoardRules.buyWants(state))) {
        const ceiling = Math.min(Alternative.forLine(line, bidCtx), Alternative.cashCap(line, bidCtx));
        if (Number.isSafeInteger(ceiling) && ceiling >= 0 && ceiling < line.price)
            limits.push([line.lineId, line.recordId, line.revision, line.count, line.price, ceiling]);
        yield 'owned';
    }
    const bidLimits = limits.length ? { bidLimits: limits } : {};
    const start = options.visit ? null : leafStart(state, economy, options);
    if (options.build && start?.take) return { ...start, ...bidLimits };
    const standingShop = own.find(line => line.kind === 'shop' && line.storeType === SELL);
    const Town = invoke('GameServer/Bot/Economy/MarketTownPolicy');
    let plan, shopTown, showcaseRows = 0;
    if (options.build) {
        shopTown = standingShop?.town || state.stats?.shopTown?.town || null;
        plan = { sell: [], withdraw: [], travel: null, ...bidLimits };
    } else {
        const saleInput = Listing.ownSaleInputs(state, own, { ...options, economy, productionKit: shotKit(state, economy, options) });
        const sale = Listing.evaluate(saleInput.state, saleInput.options);
        const answer = canTrade && !options.visit ? Ready.sale(sale.answers, state, saleInput.options.board) : null;
        if (answer) return { take: answer, sell: [], withdraw: [], travel: null, ...bidLimits };
        if (start?.take) return { ...start, ...bidLimits };
        const townOptions = { context: ctx, tripCost: options.tripCost || ctx.tripCost, timestamp: options.now,
            prepareTrip: options.prepareTrip, findSpot: options.findSpot, onDecision: options.onTownDecision };
        const listings = Listing.prioritizeListings(sale.listings, { board: options.board, characterId: state.characterId, timestamp: options.now });
        const visitTown = state.activity === 'shopping' && invoke('GameServer/Bot/Economy/ShopPlaces').hasPlaza(state.currentRegion)
            ? state.currentRegion : null;
        const heldTown = state.stats?.storeTown?.town || standingShop?.town || state.stats?.shopTown?.town || visitTown;
        shopTown = heldTown || (yield* Town.chooseTown(state, listings.slice(0, 3), townOptions)).town;
        const publishShop = standingShop?.town === shopTown || state.activity === 'shopping' && state.currentRegion === shopTown;
        const ownTown = (id, enc) => own.find(l => l.storeType === SELL && l.selfId === id && Number(l.enchant || 0) === enc)?.town;
        const chosen = [];
        for (let at = 0; at < Math.min(8, listings.length); at++) {
            const row = listings[at], enc = Number(row.enchant || 0);
            const town = (publishShop && at < 3 ? shopTown : ownTown(Number(row.selfId), enc))
                || (at < 3 ? shopTown : (yield* Town.chooseTown(state, [row], townOptions)).town);
            chosen.push({ selfId: Number(row.selfId), enchant: enc, count: Number(row.count), price: Number(row.price),
                chosenTown: typeof town === 'string' && town ? town : undefined, sigma: 0 });
            yield 'stock';
        }
        const built = addon.botPopColdEconPlanSellWithdraw(
            chosen, sale.listings.map(r => ({ selfId: Number(r.selfId), enchant: Number(r.enchant || 0) })),
            own.map(l => ({ lineId: Number(l.lineId), storeType: Number(l.storeType), selfId: Number(l.selfId),
                enchant: Number(l.enchant || 0), count: Number(l.count), price: Number(l.price),
                town: typeof l.town === 'string' && l.town ? l.town : undefined, isShop: l.kind === 'shop' })),
            typeof shopTown === 'string' ? shopTown : undefined, Boolean(publishShop));
        showcaseRows = built.showcaseRows;
        const sell = built.sell.map(r => {
            const sigma = sellSigma(listings[r.listingIdx], ctx);
            return [r.selfId, r.count, r.price, r.town, r.enchant, ...(sigma ? [sigma] : [])];
        });
        plan = { sell, withdraw: built.withdraw, ...(built.showcaseChanged ? { shop: built.shop ?? null } : {}), travel: null, ...bidLimits };
    }
    let goal, money, recipeBidId = 0;
    {
        const needs = NeedsEvaluator.evaluate(state, { ...options, economy, errand: null, now: options.now, saleTown: shopTown });
        goal = needs[0];
        let lines = [];
        if (!economy.served) {
            const buyState = { ...state, adena: Funding.budget(state, options.buyOrderEscrow || 0) };
            money = BuyAds.goalMoney(state, goal, options.buyOrderEscrow || 0, economy);
            lines = BuyAds.linesFor(buyState, goal, { ...options, economy,
                townFor: items => Town.buyAdTown(state, items, own, { findSpot: options.findSpot }),
                watchList: economy.watchList || [], money });
            lines = BuyAds.keepRetainedBids(state, own, lines, economy.network?.moneyPrice, options.buyOrderEscrow || 0,
                BuyAds.heldPurchaseRoot(goal));
            let batch;
            try { batch = buyBatch(state, lines); }
            catch (error) { FailureLog.note('economy.buy_batch', error); batch = { buyAds: [null] }; }
            Object.assign(plan, batch);
            const unprepared = addon.botPopColdEconPlanUnprepared(
                Boolean(economy.intentPending), plan.buyAds.some(row => row === null), Boolean(state.incomingPending));
            if (unprepared != null) {
                dropBuyBatch(plan);
                if (unprepared.deferFlag) plan.d = 1;
                if (Diagnostics.active()) Diagnostics.count('economy_plan', 'deferred', unprepared.diagReason);
            }
        }
        plan.travel = start?.travel || null;
        const shopPolicy = addon.botPopColdEconPlanBuyShopPolicy(
            typeof goal?.type === 'string' ? goal.type : undefined, Boolean(economy.served),
            own.some(line => line.storeType === BoardRules.BUY && line.count > 0), lines.length,
            own.some(line => line.kind === 'shop' && line.storeType === BoardRules.BUY));
        plan.buyShop = shopPolicy.buyShop;
        if (shopPolicy.deleteShop) delete plan.shop;
        const selected = options.visit && !Object.hasOwn(options, 'preparedCraft') ? heldCraft(economy) : options.preparedCraft;
        const shot = options.build ? null : options.visit && !Object.hasOwn(options, 'preparedCraft') ? heldCraft(economy) && economy.shot
            : decideShot(state, economy, { ...options, ownLines: own });
        recipeBidId = lines.find(line => line.intent?.shotRecipeInvestment === true
            && Number(line.intent.recipeId) === Number(selected?.recipeTarget)
            && Number(line.selfId) === Number(state.stats?.shotRecipeDemand?.itemId))?.selfId || 0;
        if (shot) plan.shot = shot;
    }
    if (Buffer.byteLength(JSON.stringify({ buyAds: plan.buyAds, buyKit: plan.buyKit, buyCaps: plan.buyCaps,
        bidLimits: plan.bidLimits })) > MAX_PLAN_PAYLOAD_BYTES) {
        dropBuyBatch(plan); plan.d = (plan.d || 0) | 1;
        if (Diagnostics.active()) Diagnostics.count('economy_plan', 'deferred', 'bytes');
    }
    fit(plan, showcaseRows);
    if (recipeBidId && plan.buyAds?.some(row => row[0] === recipeBidId)) delete plan.shot;
    if (plan.d > 1 && Diagnostics.active()) Diagnostics.count('economy_plan', 'deferred', `bytes_${plan.d & ~1}`);
    if (Trace.detailed(state.characterId)) {
        const trace = { owner: state.characterId, caller: options.caller || 'cold_plan',
            trigger: options.trigger || 'plan_request', phase: 'plan_compute',
            inputHash: economy.inputHash ?? fnv1a32(economy.inputKey || ''),
            decisionSeq: economy.network?.decisionSeq ?? state.stats?.decisionSeq,
            activityLeaf: economy.network?.activityLeaf ?? state.stats?.activityLeaf,
            wishKey: goal?.plan?.wishKey, wallet: state.adena, escrow: options.buyOrderEscrow,
            budget: money, available: money, reserve: Packet.refillReserve(state.stats?.money) };
        Trace.detail({ ...trace, reason: plan.travel ? 'travel_planned' : 'plan_prepared', town: goal?.plan?.marketTown });
        for (const row of plan.buyAds || []) Trace.detail({ ...trace, phase: 'buy_request', reason: 'bid_planned',
            item: row[0], planned: row[1], unitPrice: row[2], source: 'board_bid' });
    }
    return plan;
}
function sellSigma(row, ctx) {
    const known = row.pricing?.sigma > 0 ? Number(row.pricing.sigma) : NaN;
    const belief = Number.isFinite(known) ? null : MarketPricing.beliefFor(row.selfId, ctx, Number(row.enchant || 0));
    const sigma = belief ? Number(PriceBelief.sigma(belief)) : NaN;
    return addon.botPopColdEconPlanSellSigma(known, sigma);
}
function dropBuyBatch(plan) { delete plan.buyAds; delete plan.buyKit; delete plan.buyCaps; }
function buyBatch(state, lines) {
    const rows = lines.slice(0, BoardRules.buyWants(state));
    const res = addon.botPopColdEconPlanBuyBatch(rows.length, rows.map(r => ({
        survivalCost: Number(r.survivalCost) || 0,
        purchaseCap: typeof r.purchaseCap === 'number' ? r.purchaseCap : Number.NaN
    })));
    const buyAds = rows.slice(0, res.limit).map(r => (r.intent ? TradeIntent.encode(r.intent) : [r.selfId, r.count, r.price]));
    const buyCaps = res.hasBuyCaps ? res.buyCaps.map(v => (Number.isFinite(v) ? v : null)) : null;
    return { buyAds, ...(res.hasBuyKit ? { buyKit: res.buyKit } : {}), ...(buyCaps ? { buyCaps } : {}) };
}
function fit(plan, showcaseRows = 0) {
    while (Buffer.byteLength(JSON.stringify(plan)) > MAX_PLAN_PAYLOAD_BYTES) {
        if (plan.sell.length) {
            plan.sell.pop(); plan.d = (plan.d || 0) | 2;
            if (plan.shop && plan.sell.length < showcaseRows) { plan.sell = []; delete plan.shop; }
        }
        else if (plan.withdraw.length) { plan.withdraw.pop(); plan.d = (plan.d || 0) | 4; }
        else if (plan.travel) { plan.travel = null; plan.d = (plan.d || 0) | 8; }
        else if (plan.shot) { delete plan.shot; plan.d = (plan.d || 0) | 16; }
        else if (plan.buyAds) { dropBuyBatch(plan); plan.d = (plan.d || 0) | 1; }
        else throw Error('economy_plan_payload_overflow');
    }
}
function decide(state, economy, options = {}) {
    const iterator = prepare(state, economy, options);
    let next; do { next = iterator.next(); } while (!next.done);
    return next.value;
}
const heldCraft = economy => economy?.shot && !economy.shot.unknown ? Shots.unpackStep(economy.shot) : null;
function shotKit(state, economy, options = {}) {
    const selected = options.visit && !Object.hasOwn(options, 'preparedCraft') ? heldCraft(economy) : options.preparedCraft;
    if (!selected || !invoke('GameServer/Bot/Economy/CraftShopService').isServiceCrafter(state)) return {};
    const action = selected.craft || selected.wealth || (selected.recipeTarget ? selected.recipeRoute : null)
        || (selected.recipeId > 0 ? selected : null);
    return action ? invoke('GameServer/Bot/Economy/ItemDisposition').recipeInputAmounts(action.recipeId, action.batches || 1) : {};
}
function decideShot(state, economy, options = {}) {
    if (!invoke('GameServer/Bot/Economy/CraftShopService').isServiceCrafter(state)) return null;
    if (Object.hasOwn(options, 'preparedCraft')) {
        const selected = options.preparedCraft;
        const step = selected?.craft || selected?.wealth || selected?.recipeTarget ? Shots.packStep(selected)
            : selected?.recipeId > 0 ? Shots.packStep({ wealth: { ...selected,
                recipeId: Number(selected.recipeId), batches: Number(selected.batches || 1) } }) : null;
        return step && Buffer.byteLength(JSON.stringify(step)) > MAX_SHOT_PAYLOAD_BYTES ? { unknown: true } : step;
    }
    return { unknown: true };
}
module.exports = { acts, leafStart, decide, prepare, fit, buyBatch, decideShot, MAX_BYTES, MAX_SHOT_BYTES, MAX_PLAN_PAYLOAD_BYTES, MAX_SHOT_PAYLOAD_BYTES };
