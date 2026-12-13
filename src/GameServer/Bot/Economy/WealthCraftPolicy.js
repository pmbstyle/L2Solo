'use strict';
const Profit = require('./CraftProfitPolicy');
const { remainingQuantity } = require('./WishNetwork');
const Valuation = require('./EconomicValuation');
const Price = require('./PriceDecision');
const MAX_BATCHES = 64;
const count = value => Number.isSafeInteger(Number(value)) && Number(value) >= 0 ? Number(value) : NaN;

function* prepareBasket(recipe, planFor, ownedFor = () => null, batches = 1, context = {}, meta = null) {
    // Learning consumes one scroll for this whole decision, never one per
    // manufactured batch. Its purchase joins the same town/fee allocation.
    const entry = Number(context.recipeInput || 0);
    const facts = yield* Profit.prepareCraftFacts(recipe, { batches, recipeInput: entry,
        executor: context.executor, mpCapacity: context.mpCapacity, mpPerHour: context.mpPerHour });
    if (facts.status !== 'ready' && facts.reason !== 'mp_regen') {
        if (meta) meta.monotonicFail = true;
        return null;
    }
    const required = facts.gross;
    const purchases = [], owned = [], trips = new Map(), allocated = new Map();
    let cashCost = 0, ownedValue = 0, actualCashFees = 0, travelHours = 0, processingHours = 0,
        extraMp = 0, residualValue = 0, unknownTrip = false, dominated = false;
    for (const [selfId, needed] of required) {
        let missing = needed;
        const stock = (selfId === entry ? context.recipeStock : ownedFor(selfId)) || {};
        const prevAllocated = Number(allocated.get(selfId) || 0);
        const available = count(Math.max(0, Number(stock.count ?? 0) - prevAllocated));
        if (!Number.isFinite(available)) return null;
        // The Core quantity reader subtracts held units once, as for a wish.
        const ownCount = needed - remainingQuantity({ required: needed, freePhysical: available }).toOrder;
        if (ownCount) {
            const unitValue = Number(stock.unitValue);
            if (!Number.isFinite(unitValue) || unitValue < 0) return null;
            owned.push({ selfId, count: ownCount, unitValue });
            allocated.set(selfId, prevAllocated + ownCount);
            ownedValue += ownCount * unitValue;
            missing -= ownCount;
        }
        yield 'owned';
        if (!missing) continue;
        const plan = context.preparePurchase ? yield* context.preparePurchase(selfId, missing, { allocated })
            : planFor(selfId, missing);
        if (!context.preparePurchase) yield 'quote';
        if (!plan?.whole || Number(plan.units ?? missing) < missing || !Number.isFinite(Number(plan.cost))
            || Number(plan.cost) < 0 || !Number.isFinite(Number(plan.landed))) {
            if (meta && (context.monotonicSupply === true || context.monotonicPurchase === true) && prevAllocated === 0
                && !plan?.dominated
                && (!plan?.whole || Number(plan.units ?? missing) < missing)) {
                meta.monotonicFail = true;
            }
            return null;
        }
        if (plan.dominated) dominated = true;
        for (const input of plan.ownedInputs || []) {
            const inputId = Number(input.selfId), used = Number(input.count), stock = ownedFor(inputId);
            const total = Number(allocated.get(inputId) || 0) + used;
            if (!Number.isSafeInteger(used) || used <= 0 || total > Number(stock?.count || 0)) return null;
            allocated.set(inputId, total); owned.push({ selfId: inputId, count: used, unitValue: Number(input.unitValue) });
            yield 'owned';
        }
        purchases.push({ selfId, count: missing, town: plan.town, cost: Number(plan.cost),
            landed: Number(plan.landed), lines: plan.lines, npc: plan.npc, npcPrice: plan.npcPrice, source: plan.gear });
        cashCost += Number(plan.cost);
        ownedValue += Number(plan.ownedValue || 0);
        processingHours += Number(plan.processingHours || 0);
        extraMp += Number(plan.extraMp || 0);
        residualValue += Number(plan.residualValue || 0);
        const details = plan.tripDetails || context.trip?.details?.(plan.town);
        const key = plan.routeKey ?? plan.town ?? `input:${selfId}`;
        const trip = Math.max(0, Number(plan.landed) - Number(plan.cost));
        if (!trips.has(key)) trips.set(key, { trip, details });
        else if (trip > trips.get(key).trip) trips.set(key, { trip, details });
        if (trips.size > 8) return null;
    }
    let tripEquivalent = 0;
    for (const { trip, details } of trips.values()) {
        if (details && Number.isFinite(details.hours) && Number.isFinite(details.fees)) {
            actualCashFees += Math.max(0, details.fees); travelHours += Math.max(0, details.hours);
            tripEquivalent += Math.max(0, details.fees) + Math.max(0, details.hours) * Number(context.hourAdena || 0);
        } else if (!trip) { /* same town */ }
        else if (Number(context.hourAdena) > 0) {
            travelHours += trip / Number(context.hourAdena); tripEquivalent += trip; unknownTrip = true;
        } else return null;
        yield 'trip';
    }
    if (entry) processingHours += Number(context.learningHours || 0);
    const cost = cashCost + ownedValue + tripEquivalent;
    return Number.isFinite(cost) ? { purchases, owned, cashCost, ownedValue, actualCashFees, travelHours,
        processingHours, extraMp, residualValue, tripTowns: trips, unknownTrip, cost: Math.ceil(cost), batches, facts,
        ...(dominated ? { dominated: true } : {}) } : null;
}
function drain(iterator) { let step; do { step = iterator.next(); } while (!step.done); return step.value; }
function basketFor(recipe, planFor, ownedFor = () => null, batches = 1, context = {}) {
    if (!Number.isSafeInteger(batches) || batches < 0 || batches > MAX_BATCHES) return null;
    return drain(prepareBasket(recipe, planFor, ownedFor, batches, context));
}
function craftMargin(recipe, productPrice, basketCost) { return Profit.revenue(recipe, productPrice) - Number(basketCost); }
function saleInput(exit, units, context) {
    const conditional = exit.conditional || exit.offer?.conditional;
    const snapshot = exit.prospective, authority = snapshot?.authority, offer = exit.offer;
    const prospective = conditional && exit.trial === true && exit.repeatable !== true
        && snapshot?.known === true && snapshot.origin === 'public_bid'
        && authority?.recordId === Number(offer?.recordId) && authority?.lineId === Number(offer?.lineId)
        && authority?.revision === (offer?.revision ?? offer?.expectedRevision)
        && snapshot.applicableUnits === Number(exit.count) && Number(offer?.count) === Number(exit.count)
        && Number(offer?.price) === Number(exit.price)
        && Number.isFinite(snapshot.willingUnits) && snapshot.willingUnits >= 0
        && snapshot.willingUnits <= snapshot.applicableUnits;
    return { units, applicableUnits: conditional ? prospective ? Number(exit.applicableUnits ?? snapshot.applicableUnits) : 0
        : Number(exit.applicableUnits ?? exit.count),
        willingUnits: prospective ? snapshot.willingUnits : Number(exit.willingUnits ?? exit.count), cheaperUnits: Number(exit.cheaperUnits || 0),
        price: Number(exit.price), residualUnitValue: Number(exit.residualUnitValue ?? context.residualUnitValue ?? 0) };
}
function* evaluatePrepared({ state, recipe, batches = 1, basket, exit, ownedFor = () => null, context = {} }) {
    // Chance, MP and labour of the basket's own craft facts, the reader the
    // wish network prices the same craft by.
    const facts = basket?.facts?.batches === batches ? basket.facts
        : Profit.craftFacts(recipe, { batches, executor: context.executor, mpCapacity: context.mpCapacity, mpPerHour: context.mpPerHour });
    const successRate = facts.successProbability;
    const productCount = Number(recipe?.productCount) * batches;
    const mp = Number(facts.mp);
    if (!recipe || exit.unknownJoint || !Number.isSafeInteger(batches) || batches < 1 || batches > MAX_BATCHES
        || exit.trial === true && batches !== 1
        || batches > Number(exit.maxBatches ?? MAX_BATCHES)
        || !Number.isSafeInteger(productCount) || productCount <= 0 || !(successRate > 0 && successRate <= 1)
        || !Number.isFinite(mp) || mp < 0 || !basket || mp + Number(basket.extraMp || 0) > Number(state?.vitals?.mp || 0)
        || basket.cashCost + basket.actualCashFees > Number(state?.adena || 0)
        || productCount > Number(context.destinationCapacity ?? Infinity)
        || productCount > Number(context.assignedCapacity ?? Infinity)) return null;
    const hourAdena = Number(context.hourAdena ?? context.hunt?.perHour);
    const moneyPrice = Number(context.moneyPrice ?? (hourAdena > 0 ? 1 / hourAdena : NaN));
    if (!Number.isFinite(moneyPrice) || moneyPrice <= 0) return null;
    const mpHours = Number(facts.labourHours);
    if (!Number.isFinite(mpHours) || mpHours < 0) return null;
    const activeHours = Number(context.activeCraftHours || 0) * batches + Number(basket.processingHours || 0);
    const shopHours = Number(exit.shopHours || 0), exitDetails = exit.tripDetails || context.trip?.details?.(exit.town);
    const exitTrip = Number(exit.trip || 0);
    const sameVisit = !!exit.town && basket.tripTowns?.has(exit.town);
    const exitHours = sameVisit ? 0 : exitDetails ? Number(exitDetails.hours) : exitTrip ? exitTrip / hourAdena : 0;
    const exitFees = sameVisit ? 0 : exitDetails ? Number(exitDetails.fees) : 0;
    const cycleHours = mpHours + activeHours + basket.travelHours + exitHours + shopHours;
    if (!Number.isFinite(cycleHours) || cycleHours < 0 || !Number.isFinite(exitFees) || exitFees < 0) return null;
    const oldCount = count(context.existingOutput ?? ownedFor(Number(recipe.productId))?.count ?? 0);
    if (!Number.isFinite(oldCount) || !Number.isSafeInteger(oldCount + productCount)) return null;
    // A commercial batch first fills the crafter's missing personal stock.
    // Those units give their own use benefit, never external sale receipts.
    // An exit paying more than the crafter's own price to buy the unit back
    // (outputReplacePrice: the store) takes them all: it sells and restocks there.
    const reservedOutput = exit.type === 'use' || Number(exit.price) > Number(context.outputReplacePrice ?? Infinity) ? 0
        : Math.min(productCount, count(context.outputReserve ?? 0));
    if (!Number.isFinite(reservedOutput)) return null;
    const without = Price.saleOutcome(saleInput(exit, oldCount, context));
    yield 'without';
    if (!without.known) return null;
    const marketed = oldCount + productCount - reservedOutput;
    const input = saleInput(exit, marketed, context);
    // A conditional quote may support a minimum physical lot, not inflate
    // its quantity with its price. One unfunded bid for one shot cannot
    // justify manufacturing hundreds; own-use units are accounted separately.
    const conditionalMarket = exit.trial === true
        || exit.forecast?.origin === 'public_buy_interest' && exit.forecast.conditionalUnits > 0;
    if (conditionalMarket && marketed > Math.max(0, input.applicableUnits - input.cheaperUnits)) return null;
    const full = Price.saleOutcome(input);
    yield 'success';
    if (!full.known) return null;
    if (exit.trial === true && !(full.sold > without.sold)) return null;
    // One native command draws once, including a multi-batch command. Cap each
    // physical outcome before mixing, so 100 output at 60% against 10 sells 6.
    const receipts = full.receipts - without.receipts;
    const residual = full.residualValue - without.residualValue;
    const ownUse = Math.min(Math.max(0, full.residual - without.residual), Math.max(0, Number(exit.ownUseUnits || 0)));
    const ownBenefit = ownUse * Number(exit.ownUseUnitHours || 0)
        + reservedOutput * Number(context.reservedOutputUnitHours || 0);
    // Valuable leftover inputs alone need not justify manufacturing output.
    if (context.requireOutputBenefit === true && !(full.sold > without.sold || ownBenefit > 0)) return null;
    const base = { cashNow: basket.cashCost, ownInputOpportunityValue: basket.ownedValue,
        actualCashFees: basket.actualCashFees + exitFees,
        foregoneBenefitHours: mpHours + activeHours + basket.travelHours + exitHours
            + (exit.concurrentAlternative === true ? 0 : shopHours),
        riskHours: Number(context.riskHours || 0), delayHours: Number(exit.delayHours || 0), cycleHours };
    const monetaryResidual = residual - ownUse * Number(exit.residualUnitValue ?? context.residualUnitValue ?? 0)
        + Number(basket.residualValue || 0);
    const outcomes = [{ ...base, probability: successRate, receipts, monetaryResidual,
        ownBenefitHours: ownBenefit }];
    if (successRate < 1) outcomes.push({ ...base, probability: 1 - successRate, receipts: 0,
        monetaryResidual: Number(basket.residualValue || 0), ownBenefitHours: 0 });
    const accumulator = Valuation.createOpportunity({ ...context, moneyPrice });
    for (const outcome of outcomes) {
        Valuation.addOutcome(accumulator, outcome);
        yield 'utility';
    }
    const value = Valuation.finishOpportunity(accumulator);
    if (!value.known) return null;
    const rawProfit = value.valueHours / moneyPrice;
    const expectedProfit = Math.abs(rawProfit - Math.round(rawProfit)) < 1e-7 ? Math.round(rawProfit) : rawProfit;
    const expectedRevenue = successRate * receipts;
    const labour = (mpHours + activeHours + basket.travelHours + exitHours + shopHours) / moneyPrice;
    const netCash = expectedRevenue + successRate * (monetaryResidual - Number(basket.residualValue || 0))
        + Number(basket.residualValue || 0)
        - basket.cashCost - basket.ownedValue - basket.actualCashFees - exitFees;
    return { recipe, basket, exit, batches, revenue: Number(exit.price) * productCount,
        expectedProfit, successRate, hours: cycleHours, valueHours: value.valueHours, valuation: value,
        expectedSold: successRate * (full.sold - without.sold),
        margin: { expectedRevenue, inputs: basket.cost, labour, hours: cycleHours, profit: expectedProfit,
            netCash, cycleHours } };
}
function evaluateBasket(args, recipe, planFor, exit, ownedFor, context, batches = 1) {
    const input = arguments.length === 1 ? args : { state: args, recipe, planFor, exit, ownedFor, context, batches };
    const basket = input.basket || basketFor(input.recipe, input.planFor, input.ownedFor, input.batches ?? 1, input.context);
    return drain(evaluatePrepared({ ...input, basket }));
}
function* searchQuantity({ state, recipe, planFor, exits = [], ownedFor = () => null, context = {}, refusal = null }) {
    let best = null;
    if (!exits.length && !refusal) return null;
    // Complete bounded search also handles discontinuous quote/fee breakpoints.
    // Zero is the without-case; never force production when every value is <=0.
    const mp = Number(recipe?.mpCost || 0);
    let limit = Math.min(MAX_BATCHES, mp > 0 ? Math.floor(Number(state?.vitals?.mp || 0) / mp) : MAX_BATCHES,
        Math.max(0, Math.floor(Number(context.maxBatches ?? MAX_BATCHES))));
    const productCount = Number(recipe?.productCount);
    if (!refusal && productCount > 0) {
        const destCap = Number(context.destinationCapacity);
        if (Number.isFinite(destCap)) limit = Math.min(limit, Math.max(0, Math.floor(destCap / productCount)));
        const assignedCap = Number(context.assignedCapacity);
        if (Number.isFinite(assignedCap)) limit = Math.min(limit, Math.max(0, Math.floor(assignedCap / productCount)));
    }
    if (!refusal && exits.length && exits.every(exit => exit && typeof exit.forQuantity !== 'function')) {
        let maxExitBatches = 0;
        for (let i = 0; i < exits.length; i++) {
            const exit = exits[i];
            if (exit.unknownJoint) continue;
            const bound = exit.trial === true ? 1 : Number(exit.maxBatches ?? MAX_BATCHES);
            if (Number.isFinite(bound) && bound > maxExitBatches) maxExitBatches = Math.floor(bound);
        }
        limit = Math.min(limit, Math.max(0, maxExitBatches));
    }
    const first = context.fixedBatches === undefined ? 1 : Number(context.fixedBatches);
    const end = context.fixedBatches === undefined ? limit : Math.min(limit, first);
    if (!Number.isSafeInteger(first) || first < 1 || first > MAX_BATCHES) return null;
    const adenaLimit = Number(state?.adena || 0);
    const monotonic = context.monotonicPurchase === true;
    const meta = { monotonicFail: false };
    for (let batches = first; batches <= end; batches++) {
        meta.monotonicFail = false;
        const basket = yield* prepareBasket(recipe, planFor, ownedFor, batches, context, meta);
        if (!basket) {
            if (refusal) refusal.reason = 'no_basket';
            if (meta.monotonicFail) break;
            continue;
        }
        if (monotonic && !basket.dominated && basket.cashCost + basket.actualCashFees > adenaLimit) {
            if (refusal && exits.length) refusal.reason = 'no_outcome';
            break;
        }
        for (const exit of exits) {
            yield 'exit';
            const pricedExit = typeof exit.forQuantity === 'function' ? exit.forQuantity(batches) : exit;
            if (!pricedExit) continue;
            // Unsupported external demand permits only an explicitly valued
            // minimum trial, never a speculative larger production command.
            if (pricedExit.trial === true && batches > 1) continue;
            const evaluated = yield* evaluatePrepared({ state, recipe, batches, basket, exit: pricedExit, ownedFor, context });
            const candidate = evaluated && context.prepareCandidate ? yield* context.prepareCandidate(evaluated)
                : evaluated && context.valueCandidate ? context.valueCandidate(evaluated) : evaluated;
            if (candidate && context.acceptCandidate && !context.acceptCandidate(candidate)) continue;
            if (candidate && Number.isFinite(candidate.valueHours) && candidate.valueHours > (context.minimumValueHours ?? 0)
                && (!best || candidate.valueHours > best.valueHours)) best = candidate;
            else if (refusal) refusal.reason = candidate ? 'no_value' : 'no_outcome';
        }
        yield 'candidate';
    }
    return best;
}
// A crafter's MP enters a craft decision only through thresholds: a recipe's
// batches floor(mp / mpCost), at most MAX_BATCHES (searchQuantity, the wish's
// producer capacity); a basket's mpCost x batches + its gear craft's MP <= mp
// (evaluatePrepared: a shot's crystals from a scrap craft); a scrap recipe
// only below the bot's MP (mp > its mpCost, ShotCraftPolicy). craftMpBand is
// the band of MP values on which every such check answers as at mp, over
// every recipe the bot could craft at its craft level (the catalogue's: a
// recipe in the bag or on the board is a candidate too), every dwarven 100 %
// one-product recipe taken as a scrap: [low, lowIncluded, high, highIncluded].
const bandCosts = new Map();
function costsAt(level) {
    let costs = bandCosts.get(level);
    if (costs) return costs;
    const shots = new Set(require('./ShotCraftPolicy').SHOT_RECIPE_IDS); // lazy: ShotCraftPolicy reads this module at its load
    const all = new Set(), shot = new Set(), scrap = new Set();
    for (const recipe of require('../../Items/C4RecipeItems').nativeSource().rows) {
        const mp = Math.max(1, Number(recipe.mpCost) || 0), required = Number(recipe.level);
        if (!(required > 0) || required > level) continue;
        all.add(mp);
        if (shots.has(Number(recipe.recipeId))) shot.add(mp);
        if (recipe.type === 'dwarven' && Number(recipe.successRate) === 100 && Number(recipe.productCount) === 1) scrap.add(mp);
    }
    bandCosts.set(level, costs = { all: [...all], shot: [...shot], scrap: [...scrap] });
    return costs;
}
function craftMpBand(craftLevel, mp) {
    mp = Number(mp) || 0;
    const band = [-Infinity, false, Infinity, false];
    const below = (value, included) => { if (value > band[0] || value === band[0] && !included) { band[0] = value; band[1] = included; } };
    const above = (value, included) => { if (value < band[2] || value === band[2] && !included) { band[2] = value; band[3] = included; } };
    // mp >= at for at = base + k x cost, k = 1..MAX_BATCHES.
    const steps = (base, cost) => {
        const k = Math.floor((mp - base) / cost);
        if (k >= 1) below(base + Math.min(k, MAX_BATCHES) * cost, true);
        if (k + 1 <= MAX_BATCHES) above(base + Math.max(1, k + 1) * cost, false);
    };
    const { all, shot, scrap } = costsAt(Number(craftLevel) || 0);
    for (const cost of all) steps(0, cost);
    for (const gear of scrap) {
        if (mp > gear) below(gear, false); else above(gear, true);
        for (const cost of shot) steps(gear, cost);
    }
    return band;
}
const inMpBand = (band, mp) => (mp > band[0] || band[1] && mp === band[0]) && (mp < band[2] || band[3] && mp === band[2]);
// Whether every craft check answers the same at both MP values.
function sameCraftMp(craftLevel, mp, other) {
    return Number(mp) === Number(other) || inMpBand(craftMpBand(craftLevel, mp), Number(other) || 0);
}
function chooseQuantity(input) { return drain(searchQuantity(input)); }
function opportunityFor(state, recipe, planFor, exits = [], ownedFor = () => null, context = {}) {
    if (recipe?.type !== 'dwarven') return null;
    return chooseQuantity({ state, recipe, planFor, exits, ownedFor, context });
}
module.exports = { MAX_BATCHES, basketFor, craftMargin, evaluateBasket, chooseQuantity,
    opportunityFor, prepareBasket, evaluatePrepared, searchQuantity, drain, craftMpBand, sameCraftMp };
