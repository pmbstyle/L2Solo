// Native shot decisions, shared by town reviews and the cold worker.
const Recipes = invoke('GameServer/Items/C4RecipeItems');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const Profit = require('./CraftProfitPolicy');
const Basket = require('./WealthCraftPolicy');
const Wealth = require('./WealthCraftDecision');
const ShotFunding = require('./ShotProductionFunding');
const Horizon = require('./ShotProductionHorizon');
const { isMainThread } = require('node:worker_threads');
const PurchaseFunding = require('./PurchaseFunding');
const SHOT_RECIPE_IDS = [20, 21, 22, 23, 24, 317, 318, 319, 320, 321,
    323, 324, 325, 326, 327];
const SHOT_PRODUCT_IDS = new Set(SHOT_RECIPE_IDS
    .map((id) => Number(Recipes.resolveByRecipeId(id)?.productId || 0)).filter(Boolean));
const SHOT_RECIPE_ITEM_IDS = new Set(SHOT_RECIPE_IDS
    .map((id) => Number(Recipes.resolveByRecipeId(id)?.recipeItemId || 0)).filter(Boolean));
const CRYSTAL_BY_RANK = { d: 1458, c: 1459, b: 1460, a: 1461, s: 1462 };
const SHOT_RANK_BY_ID = require('./ProductionPolicy').SHOT_GRADE;
let townNames;
function townCode(town) {
    townNames ||= Object.values(require('../../World/TownRespawn').towns).map(row => row.name);
    return townNames.indexOf(town) + 1;
}
function townForCode(code) {
    townNames ||= Object.values(require('../../World/TownRespawn').towns).map(row => row.name);
    return townNames[Number(code) - 1] || null;
}
function selectionFor(route) {
    if (!route) return null;
    const offer = route.exit?.offer;
    const personal = route.context?.stock?.('shots') || route.personalStock;
    const ownReserve = Number(personal?.itemId) === Number(route.recipe.productId) ? Math.max(0, Number(personal.target || 0)) : 0;
    const exit = offer ? [Number(offer.recordId), Number(offer.lineId), Number(route.exit.price),
        Number(offer.revision ?? offer.expectedRevision)] : route.exit?.type === 'use'
        ? [-1, Number(route.exit.ownUseUnits), Number(route.exit.ownUseUnitHours), ownReserve]
        : route.exit?.type === 'listing' ? [route.exit.forecast.origin === 'public_buy_interest' ? -3 : -2,
            townCode(route.exit.town), Number(route.exit.price),
            Number(route.exit.forecast.authority.revision)] : null;
    const source = route.gear;
    let gear = null;
    if (source) {
        const quote = source.offer || source;
        const code = source.source === 'craft' ? Number(source.recipe?.recipeId) : source.source === 'owned' ? -1
            : source.source === 'npc' ? -2 : source.source === 'crystals' ? -3 : 0;
        gear = [Number(source.selfId), code, code === 0 ? Number(quote.recordId || 0) : townCode(source.town),
            code === 0 ? Number(quote.lineId || 0) : 0, Number(source.price || 0),
            code === 0 ? Number(quote.revision ?? quote.expectedRevision ?? 0) : 0];
    }
    return { recipeId: Number(route.recipe.recipeId), batches: Number(route.batches),
        ...(exit?.every(Number.isFinite) ? { exit } : {}), ...(gear ? { gear } : {}), ...(ownReserve > 0 ? { ownReserve } : {}),
        ...(Number(route.horizonBatches) > Number(route.batches) ? { horizonBatches: Number(route.horizonBatches) } : {}) };
}
function fundedDemand(index, productId, price, characterId) {
    let units = 0;
    const seen = new Set();
    for (const signal of index.shotDemand.get(Number(productId)) || []) {
        if (Number(signal.characterId) === Number(characterId) || Number(signal.maxPrice) < price) continue;
        // Compatibility amount/budget fields are public quote depth, never a
        // foreign wallet. Repeated representations of one line count once.
        const key = signal.needId || (signal.authority ? `${signal.authority.recordId}:${signal.authority.lineId}` : signal);
        if (seen.has(key)) continue;
        seen.add(key); units += Math.max(0, Number(signal.amount || 0));
    }
    return units;
}


function recipeTarget(state, index = null, knownRecipeIds = [], selectedRecipeId = 0) {
    if (!index) return null;
    const known = new Set(knownRecipeIds.map(Number));
    let best = null;
    for (const id of SHOT_RECIPE_IDS) {
        if (known.has(id) || selectedRecipeId && Number(id) !== selectedRecipeId) continue;
        const recipe = Recipes.resolveByRecipeId(id);
        if (!recipe || !CraftShopService.canCraft(state, recipe)) continue;
        const plan = craftPlan(state, recipe, index);
        if (!plan) continue;
        const route = plan.first;
        const asks = index.offersFor(Number(recipe.recipeItemId), 1, state.characterId);
        let ask = null;
        for (const offer of asks) if (Number(offer.price) > 0 && Number(offer.count) > 0
            && (!ask || Number(offer.price) < Number(ask.price))) ask = offer;
        const owned = Number(state.inventory?.[recipe.recipeItemId]?.amount || 0) > 0;
        const bids = index.offersFor(Number(recipe.recipeItemId), 3, state.characterId);
        let sale = null;
        for (const bid of bids) if (Number(bid.count) > 0 && (!sale || bid.price > sale.price)) sale = bid;
        const decision = ShotFunding.recipePaths(state, recipe, { route: plan.series, allowSeeking: true,
            acquisition: ask ? { available: true, price: Number(ask.price), hours: Number(route.context?.trip?.details?.(ask.town)?.hours || 0),
                fees: Number(route.context?.trip?.details?.(ask.town)?.fees || 0) } : null,
            sale, context: route.context });
        if (!['learn', 'acquire', 'seek'].includes(decision.best.kind)) continue;
        const entry = { recipe, route, production: plan.series, recipeDecision: decision, owned };
        if (!best || decision.best.valueHours > best.recipeDecision.best.valueHours) best = entry;
    }
    return best;
}

function scrapCraftRoutes(state, knownRecipes, index) {
    const routes = [];
    const owned = new Map(ItemDisposition.saleCandidates(state, { unlimited: true })
        .map(item => [Number(item.selfId), item]));
    const prices = new Map();
    const purchasePrice = id => {
        if (!prices.has(id)) {
            const offers = index.offersFor(id, 1, state.characterId);
            prices.set(id, { offers, npc: Number(index.npcPrice.get(id) || Infinity) });
        }
        return prices.get(id);
    };
    for (const known of knownRecipes) {
        const recipe = Recipes.resolveByRecipeId(known.recipeId);
        const template = recipe && index.itemTemplates.get(Number(recipe.productId));
        if (!recipe || recipe.type !== 'dwarven' || !CraftShopService.canCraft(state, recipe)
            || Number(recipe.successRate) !== 100 || Number(recipe.productCount) !== 1
            || !/^(Weapon|Armor)\./.test(String(template?.template?.kind || ''))
            || Number(template?.etc?.cristals || 0) <= 0 || Number(recipe.mpCost) >= Number(state.vitals?.mp || 0)) continue;
        let cost = 0, cash = 0;
        const inputs = [];
        for (const material of recipe.materials || []) {
            const id = Number(material.selfId), amount = Number(material.amount);
            const stock = owned.get(id);
            const own = Math.min(amount, Number(stock?.count || 0));
            const { offers, npc } = purchasePrice(id);
            // Each ingredient must have a concrete source for the whole deficit.
            const offer = offers.filter(o => Number(o.count) >= amount - own && Number(o.price) > 0)
                .sort((a, b) => a.price - b.price)[0];
            const price = Math.min(npc, Number(offer?.price || Infinity));
            if (own < amount && !Number.isFinite(price)) { cost = Infinity; break; }
            const spend = own < amount ? (amount - own) * price : 0;
            cost += own * Number(stock?.price || 0) + spend;
            cash += spend;
            inputs.push({ selfId: id, amount, npcPrice: npc, maxPrice: price });
        }
        if (!Number.isFinite(cost) || cost <= 0 || cash > PurchaseFunding.spendable(state, 0, { upperBound: true })) continue;
        routes.push({ selfId: Number(recipe.productId), rank: template.etc.rank,
            source: 'craft', crystals: Number(template.etc.cristals), price: cost, cash,
            unitValue: cost / Number(template.etc.cristals), recipe, inputs });
    }
    return routes;
}

function crystalRoute(state, rank, crystalId, required, index) {
    const routes = (index.gear.get(rank) || []).filter(gear => gear.ownerId !== Number(state.characterId)
        && gear.price <= PurchaseFunding.spendable(state, 0, { upperBound: true }))
        .map(gear => ({ ...gear, cash: gear.price, unitValue: gear.price / gear.crystals }));
    routes.push(...(index.scrapCraftRoutes || []).filter(route => route.rank === rank));
    for (const stock of ItemDisposition.saleCandidates(state, { unlimited: true })) {
        const template = index.itemTemplates.get(Number(stock.selfId));
        if (template?.etc?.rank !== rank || Number(template?.etc?.cristals || 0) < required
            || !/^(Weapon|Armor)\./.test(String(template?.template?.kind || ''))
            || stock.npcComparable === false || Number(stock.enchant || 0) > 0) continue;
        routes.push({ selfId: Number(stock.selfId), source: 'owned', crystals: Number(template.etc.cristals),
            price: stock.price, cash: 0, unitValue: stock.price / Number(template.etc.cristals) });
    }
    for (const offer of index.offersFor(crystalId, 1, state.characterId)) {
        if (Number(offer.price) <= 0 || Number(offer.count) < required) continue;
        routes.push({ selfId: crystalId, source: 'crystals', ownerId: Number(offer.sourceId),
            price: Number(offer.price), unitValue: Number(offer.price), cash: Number(offer.price) * required,
            crystals: Number(offer.count), town: offer.town, offer });
    }
    return routes.filter(route => route.cash <= PurchaseFunding.spendable(state, 0, { upperBound: true }))
        .sort((a, b) => a.unitValue - b.unitValue || a.cash - b.cash)[0] || null;
}

function nativeShotOptions(state, index, context) {
    const trip = context.trip || Profit.tripFor(state, context);
    const reserved = ItemDisposition.reservedEquipmentAmounts(state), ownStock = new Map();
    const ownLines = index.board?.ownerLines(Number(state.characterId)) || [];
    const stock = context.stock?.('shots');
    for (const key in state.inventory || {}) {
        const row = state.inventory[key], id = Number(row.selfId || key);
        // Accepted incoming shots are the seller's own output too; the reserve
        // for its own use comes off their sum (the recheck's rule).
        const shot = String(index.itemTemplates.get(id)?.template?.kind || '').startsWith('Other.Shot');
        let free = Wealth.freeAmount(state, row, reserved) + (shot ? Number(state.acceptedIncoming?.[id] || 0) : 0);
        if (Number(stock?.itemId) === id) free = Math.max(0, free - Number(stock.target || 0));
        if (free) ownStock.set(id, { count: free, unitValue: Number(context.independentPrice?.(id)
            ?? context.price?.(id) ?? ItemDisposition.priceFor(state, row, index.itemTemplates.get(id))) });
    }
    for (const key in state.acceptedIncoming || {}) {
        const id = Number(key), template = index.itemTemplates.get(id);
        if (ownStock.has(id) || state.inventory?.[id] || !String(template?.template?.kind || '').startsWith('Other.Shot')) continue;
        const free = Math.max(0, Number(state.acceptedIncoming[key] || 0) - (Number(stock?.itemId) === id ? Number(stock.target || 0) : 0));
        if (free) ownStock.set(id, { count: free, unitValue: Number(context.independentPrice?.(id)
            ?? context.price?.(id) ?? ItemDisposition.priceFor(state, { selfId: id }, template)) });
    }
    const preparePurchase = function* (owner, id, amount, query = {}) {
        let plan = null;
        if (index.planPurchase) plan = index.planPurchase(id, amount, query);
        else if (isMainThread) plan = invoke('GameServer/Bot/Economy/ColdMarketService').planPurchase(owner, id, amount, query);
        if (!plan?.whole) {
            const towns = new Map();
            for (const offer of index.offersFor(id, 1, state.characterId)) {
                if (!(offer.price > 0) || !(offer.count > 0)) continue;
                const town = offer.town;
                if (!towns.has(town)) towns.set(town, []);
                towns.get(town).push(offer);
                yield 'quote';
            }
            for (const [town, offers] of towns) {
                const filled = invoke('GameServer/Bot/Economy/OfferQuery').fill(offers, amount, { excludeOwner: owner.characterId });
                const travel = trip(town), landed = filled.cost + travel;
                if (filled.units >= amount && Number.isFinite(landed)
                    && (!plan?.whole || landed < plan.landed)) plan = { ...filled, town, whole: true, landed,
                    tripDetails: trip.details?.(town) };
                yield 'candidate';
            }
        }
        yield 'quote';
        return plan;
    };
    const prepareExits = function* (owner, recipe) {
        const exits = [];
        for (const quote of index.offersFor(Number(recipe.productId), 3, owner.characterId)) {
            if (!(quote.price > 0) || !(quote.count > 0)) continue;
            // The whole ask list, own lines included: the recheck reads the raw board list.
            const { cheaperUnits, limit } = require('./PriceDecision').exitCompetition(
                index.offersFor(Number(recipe.productId), 1),
                { ownerId: owner.characterId, price: Number(quote.price), enchant: Number(quote.enchant || 0), count: Number(quote.count) });
            yield 'quote';
            exits.push(require('./PriceDecision').prospectiveExit(state, {
                type: 'afk', conditional: !!quote.conditional, price: Number(quote.price), count: Number(quote.count), cheaperUnits,
                ...(limit ? { applicableUnits: NaN } : {}), town: quote.town, trip: trip(quote.town), tripDetails: trip.details?.(quote.town), offer: quote
            }, { board: index.board, timestamp: index.at }));
            yield 'quote';
        }
        exits.push(...yield* require('./ProductionSalePolicy').exits(owner, recipe, { board: index.board, timestamp: index.at,
            trip, npcOffersFor: id => require('../Population/ColdOccupationSources').npcOffersFor(id),
            reserve: Number(stock?.itemId) === Number(recipe.productId)
                ? Math.max(0, Number(stock.target || 0) - Number(state.inventory?.[recipe.productId]?.amount || 0)
                    - Number(state.acceptedIncoming?.[recipe.productId] || 0)) : 0,
            existing: Number(ownStock.get(Number(recipe.productId))?.count || 0)
                + ownLines.filter(line => line.storeType === 1 && line.custodyPolicy !== 1
                    && line.selfId === Number(recipe.productId)).reduce((sum, line) => sum + line.count, 0) }));
        return exits;
    };
    return { context: { ...context, trip }, options: { ownStock, ownLines, stock, preparePurchase, prepareExits,
        ownIncludesIncoming: true,
        prepareTrip: function* (town) { yield 'trip'; return trip.details?.(town) || { known: true, hours: 0, fees: 0 }; },
        gearRowsFor: rank => index.gear.get(rank) || [], itemTemplate: id => index.itemTemplates.get(Number(id)),
        knownRecipes: (index.scrapCraftRoutes || []).map(row => ({ recipeId: row.recipe.recipeId })) } };
}
function craftCandidate(state, recipe, index) {
    const context = index.context || Profit.contextFor(state, index.at);
    const input = nativeShotOptions(state, index, context);
    return Basket.drain(recipeShotSearch(state, recipe, input.context, input.options));
}
function craftPlan(state, recipe, index) {
    const context = index.context || Profit.contextFor(state, index.at);
    const input = nativeShotOptions(state, index, context);
    return Basket.drain(recipeShotPlan(state, recipe, input.context, input.options));
}

function batchCount(state, candidate) {
    const mpPerBatch = Number(candidate.recipe.mpCost || 0);
    // The crystals the bot may spend: the native writer's free-units rule (its summary's
    // protections and every reserve, a luxury exchange's or a clan's among them).
    const ownCrystals = Wealth.freeOf(state, candidate.crystalId);
    const potential = ownCrystals + Number(candidate.gear?.crystals || 0);
    const availableMp = Number(state.vitals?.mp || 0) - Number(candidate.gear?.recipe?.mpCost || 0);
    return Math.max(0, Math.min(64, Number(candidate.batches || 1),
        Math.floor(potential / candidate.requiredCrystals), mpPerBatch > 0 ? Math.floor(availableMp / mpPerBatch) : 64));
}

function eligible(state, now = Date.now()) {
    return state?.phase === 'cold' && ['hunting', 'resting', 'shopping', 'grouped'].includes(state.activity)
        && CraftShopService.isServiceCrafter(state) && CraftShopService.craftLevelFor(state) >= 2
        && !state.party?.partyId && !state.partyId && !state.stats?.craftStationId
        && !invoke('GameServer/Bot/Population/CombinedErrandPolicy').pending(state, now).length
        && !(state.stats?.equipmentPlan?.strategy === 'craft'
            && ['active', 'component_ready', 'ready_to_craft'].includes(state.stats.equipmentPlan.status));
}
function decide(state, index, knownRecipeIds = []) {
    if (!eligible(state, index.at)) return null;
    // Existing published workshop entries also carry learned gear recipes
    // for the unchanged scrap-craft rule; shot DB ids arrive in context.
    const ids = new Set([...knownRecipeIds.map(Number), ...(state.stats?.workshop?.entries || []).map(row => Number(row.recipeId))]);
    const known = [...ids].map(recipeId => ({ recipeId }));
    const shotRecipes = known.map(row => Recipes.resolveByRecipeId(row.recipeId))
        .filter(recipe => recipe && SHOT_RECIPE_IDS.includes(Number(recipe.recipeId))
            && CraftShopService.canCraft(state, recipe));
    const view = { ...index, scrapCraftRoutes: scrapCraftRoutes(state, known, index) };
    const candidate = shotRecipes.map(recipe => craftPlan(state, recipe, view)).filter(Boolean)
        .sort((a, b) => b.series.valueHours - a.series.valueHours)[0];
    const selected = recipeTarget(state, view, shotRecipes.map(recipe => Number(recipe.recipeId)));
    if (selected && (!candidate || selected.recipeDecision.best.valueHours > candidate.series.valueHours)) return {
        recipeTarget: Number(selected.recipe.recipeId), recipeRoute: selectionFor({ ...selected.route,
            horizonBatches: selected.production.batches }) };
    const batches = candidate ? batchCount(state, candidate.first) : 0;
    return batches > 0 ? { craft: { ...selectionFor({ ...candidate.first,
        horizonBatches: candidate.series.batches }), batches } } : null;
}
// Heavy shot planning uses the same bounded basket/outcome iterator as wealth.
// Source adapters provide one indexed quote/route per yield; native rechecks
// use the synchronous convenience adapter only for the selected recipe/quantity.
let NpcSellRulesMod = null, CraftEligibilityMod = null, StaticMerchantPricingMod = null;
function* recipeShotSearch(state, recipe, context, options = {}) {
    const rank = SHOT_RANK_BY_ID[Number(recipe.productId)], crystalId = CRYSTAL_BY_RANK[rank];
    const output = options.itemTemplate?.(recipe.productId) || invoke('GameServer/Item/ItemTemplateIndex')
        .find(invoke('GameServer/DataCache').items, Number(recipe.productId));
    const required = new Map();
    for (const row of recipe.materials || []) {
        required.set(Number(row.selfId), Number(required.get(Number(row.selfId)) || 0) + Number(row.amount));
        yield 'ingredient';
    }
    const requiredCrystals = Number(required.get(crystalId) || 0);
    const oreRows = [];
    for (const entry of required) { if (entry[0] !== crystalId) oreRows.push(entry); yield 'ingredient'; }
    if (!output || !requiredCrystals || oreRows.length !== 1) return null;
    const [oreId, oreAmount] = oreRows[0], ore = { selfId: oreId, amount: oreAmount };
    const ownStock = options.ownStock || new Map();
    const ownFor = id => ownStock.get(Number(id)) || null;
    const trip = context.trip;
    // A shot search request (shotSearch) passes searchMemo: its recipes and
    // 1..64 batches share the rank walks below, none of which depends on the
    // missing count. It lives as long as the request's iterator.
    const memo = options.searchMemo || null;
    // The first walk of a rank keeps the uncached walk's yields (one per row),
    // so no planner unit grows; later batches read the list without them.
    const perRank = function* (name, walk) {
        const key = `${name}:${rank}`;
        if (memo?.has(key)) return memo.get(key);
        const rows = yield* walk();
        memo?.set(key, rows);
        return rows;
    };
    const templateOf = id => options.itemTemplate?.(id) || invoke('GameServer/Item/ItemTemplateIndex')
        .find(invoke('GameServer/DataCache').items, Number(id));
    const crystalResidualPrice = (NpcSellRulesMod ||= require('../../Items/NpcSellRules')).npcBuyPrice(templateOf(crystalId)?.template?.price);
    const canBreakGear = (CraftEligibilityMod ||= require('./CraftEligibility')).canCrystallize(state, rank);
    const sourceAllowed = gear => !Object.hasOwn(options, 'planningGear') || Horizon.sameSource(gear, options.planningGear);
    const gearKind = template => /^(Weapon|Armor)\./.test(String(template?.template?.kind || ''));
    // Null edges and own lines never pass consider; only the rest are held,
    // as the row and its score once a batch has scored it.
    const gearRows = function* () {
        const rows = [];
        let maxCrystals = 0;
        for (const row of options.gearRowsFor?.(rank) || []) {
            yield 'edge';
            if (row && Number(row.ownerId) !== Number(state.characterId)) {
                const c = Number(row.crystals) || 0;
                if (c > maxCrystals) maxCrystals = c;
                rows.push({ row, crystals: c, gear: null, scored: undefined });
            }
        }
        rows.maxCrystals = maxCrystals;
        return rows;
    };
    const ownedRows = function* () {
        const rows = [];
        let maxCrystals = 0;
        for (const [selfId, held] of ownStock) {
            yield 'stock';
            const template = templateOf(selfId);
            if (template?.etc?.rank === rank && gearKind(template)) {
                const c = Number(template.etc.cristals) || 0;
                if (c > maxCrystals) maxCrystals = c;
                rows.push([selfId, held, c]);
            }
        }
        rows.maxCrystals = maxCrystals;
        return rows;
    };
    const scrapRows = function* () {
        const rows = [];
        let maxCrystals = 0;
        for (const known of options.knownRecipes || []) {
            const scrap = Recipes.resolveByRecipeId(Number(known.recipeId ?? known));
            yield 'recipe';
            if (!scrap || scrap.type !== 'dwarven' || Number(scrap.successRate) !== 100 || Number(scrap.productCount) !== 1
                || !CraftShopService.canCraft(state, scrap) || Number(scrap.mpCost) >= Number(state.vitals?.mp || 0)) continue;
            const template = templateOf(scrap.productId);
            if (template?.etc?.rank === rank && gearKind(template)) {
                const c = Number(template.etc.cristals) || 0;
                if (c > maxCrystals) maxCrystals = c;
                rows.push({ scrap, template, crystals: c });
            }
        }
        rows.maxCrystals = maxCrystals;
        return rows;
    };
    // The batch-independent part of a crystal source: its trip and score.
    const scoreGear = function* (gear) {
        const details = ['owned', 'craft'].includes(gear.source) ? { known: true,
            hours: Number(gear.travelHours || 0), fees: 0 }
            : options.prepareTrip ? yield* options.prepareTrip(gear.town) : trip?.details?.(gear.town);
        yield 'trip';
        if (!details?.known) return null;
        const cash = Number(gear.cash ?? (gear.source === 'owned' ? 0 : gear.price));
        const ownedValue = Number(gear.ownedValue ?? Math.max(0, Number(gear.price) - cash));
        const mp = Number(gear.recipe?.mpCost || 0), processingHours = mp ? mp / Number(context.mpPerHour) : 0;
        if (!Number.isFinite(processingHours) || !Number.isFinite(cash) || cash < 0 || !Number.isFinite(ownedValue)) return null;
        const travel = details.hours * Number(context.hourAdena) + details.fees;
        return { details, cash, ownedValue, mp, processingHours, travel,
            score: cash + ownedValue + travel + processingHours * Number(context.hourAdena) };
    };
    const monotonicPurchase = options.preparePurchase?.monotonic === true;
    let crystalsExhaustedAt = Infinity;
    const prepareCrystal = function* (id, missing, allocation = {}) {
        const availableOwn = inputId => {
            const stock = ownFor(inputId);
            return stock ? { ...stock, count: Math.max(0, stock.count - Number(allocation.allocated?.get(inputId) || 0)) } : null;
        };
        let best = null, dominated = false;
        if (options.preparePurchase && missing < crystalsExhaustedAt) {
            best = yield* options.preparePurchase(state, id, missing, { npc: false, cost: trip });
            dominated = best?.dominated === true;
            if (best?.whole) best = { ...best, gear: { selfId: id, source: 'crystals', price: best.cost / missing,
                cash: best.cost, crystals: missing, town: best.town }, score: best.landed };
            else {
                best = null;
                if (monotonicPurchase && !dominated && missing < crystalsExhaustedAt) crystalsExhaustedAt = missing;
            }
        }
        if (best && !sourceAllowed(best.gear)) best = null;
        // Buying ready crystals does not require Crystallize. Breaking gear
        // does: a C recipe alone cannot make an Artisan break C equipment.
        if (!canBreakGear) return best || (dominated ? { whole: false, units: 0, dominated: true } : null);
        const take = (gear, scored) => {
            best = { town: gear.town, units: missing, whole: true,
                cost: scored.cash, ownedValue: scored.ownedValue, landed: scored.cash + scored.travel, tripDetails: scored.details,
                // The whole gear purchase is cash up front. Crystals not used
                // by this lot remain physical assets at the native NPC floor;
                // public bids and hoped-for later shot sales add no value here.
                processingHours: scored.processingHours, extraMp: scored.mp,
                residualValue: Math.max(0, Number(gear.crystals) - missing) * crystalResidualPrice, gear,
                score: scored.score, ownedInputs: gear.ownedInputs };
        };
        const consider = function* (gear) {
            if (!gear || !sourceAllowed(gear)) return;
            if (Number(gear.ownerId) === Number(state.characterId) || Number(gear.crystals) < missing) return;
            const scored = yield* scoreGear(gear);
            if (scored && (!best || scored.score < best.score)) take(gear, scored);
        };
        // Same order as the uncached walk: the strict score test keeps the first
        // best, and a row's trip is first read where that walk first read it.
        const gearSource = entry => entry.gear || (entry.gear = { ...entry.row, cash: Number(entry.row.price), ownedValue: 0 });
        const rows = yield* perRank('gear', gearRows);
        let scoredNow = false;
        if (rows.length && !(rows.maxCrystals < missing)) {
            for (let i = 0; i < rows.length; i++) {
                const entry = rows[i];
                if (entry.crystals < missing) continue;
                if (!sourceAllowed(entry.row)) continue;
                if (entry.scored === undefined) { entry.scored = yield* scoreGear(gearSource(entry)); scoredNow = true; }
                if (entry.scored && (!best || entry.scored.score < best.score)) take(gearSource(entry), entry.scored);
            }
        }
        // A scored row can never be taken when it failed scoring, or when an
        // earlier scored row has at least its crystals and at most its score:
        // whenever it passes, that row passed first. Unscored rows stay.
        if (memo && scoredNow) {
            const kept = [], frontier = [];
            let maxCrystals = 0;
            for (let i = 0; i < rows.length; i++) {
                const entry = rows[i];
                if (entry.scored === null) continue;
                if (entry.scored) {
                    const crystals = entry.crystals, score = entry.scored.score;
                    if (frontier.some(other => other.crystals >= crystals && other.scored.score <= score)) continue;
                    frontier.push(entry);
                }
                if (entry.crystals > maxCrystals) maxCrystals = entry.crystals;
                kept.push(entry);
            }
            kept.maxCrystals = maxCrystals;
            memo.set(`gear:${rank}`, kept);
        }
        const ownedList = yield* perRank('owned', ownedRows);
        if (ownedList.length && !(ownedList.maxCrystals < missing)) {
            for (let i = 0; i < ownedList.length; i++) {
                const [selfId, held, crystals] = ownedList[i];
                if (!(crystals >= missing) || !(availableOwn(selfId)?.count > 0)) continue;
                yield* consider({ selfId, source: 'owned', crystals, cash: 0,
                    price: Number(held.unitValue), ownedValue: Number(held.unitValue), town: state.currentRegion,
                    ownedInputs: [{ selfId, count: 1, unitValue: Number(held.unitValue) }] });
            }
        }
        const scrapList = yield* perRank('scraps', scrapRows);
        if (scrapList.length && !(scrapList.maxCrystals < missing)) {
            const scrapMemoAllowed = !!memo && monotonicPurchase;
            for (let i = 0; i < scrapList.length; i++) {
                const { scrap, crystals } = scrapList[i];
                if (!(crystals >= missing)) continue;
                let overlapsAllocated = false;
                if (scrapMemoAllowed && allocation.allocated?.size) {
                    for (const row of scrap.materials || []) {
                        if (Number(allocation.allocated.get(Number(row.selfId)) || 0) > 0) { overlapsAllocated = true; break; }
                    }
                }
                const scrapKey = scrapMemoAllowed && !overlapsAllocated
                    ? `scrap:${scrap.recipeId}:${state.activity}:${state.currentRegion}` : null;
                if (scrapKey && memo.has(scrapKey)) {
                    const cached = memo.get(scrapKey);
                    if (cached && sourceAllowed(cached.gear) && (!best || cached.scored.score < best.score)) take(cached.gear, cached.scored);
                    continue;
                }
                const inputs = yield* Basket.prepareBasket(scrap, () => null, availableOwn, 1, {
                    ...context, preparePurchase: (inputId, amount) => options.preparePurchase(state, inputId, amount, { npc: true, cost: trip }) });
                if (!inputs) {
                    if (scrapKey) memo.set(scrapKey, null);
                    continue;
                }
                const materialInputs = [], materialAmounts = new Map(), inputQuotes = new Map();
                for (const purchase of inputs.purchases) { inputQuotes.set(purchase.selfId, purchase); yield 'quote'; }
                for (const row of scrap.materials || []) {
                    materialAmounts.set(Number(row.selfId), Number(materialAmounts.get(Number(row.selfId)) || 0) + Number(row.amount));
                    yield 'ingredient';
                }
                for (const [selfId, amount] of materialAmounts) {
                    const purchase = inputQuotes.get(selfId);
                    materialInputs.push({ selfId, amount, maxPrice: purchase ? purchase.cost / purchase.count : Infinity });
                    yield 'ingredient';
                }
                const gear = { selfId: Number(scrap.productId), source: 'craft', recipe: scrap,
                    crystals, cash: inputs.cashCost + inputs.actualCashFees,
                    price: inputs.cost, ownedValue: inputs.ownedValue, travelHours: inputs.travelHours,
                    town: state.currentRegion, inputs: materialInputs, ownedInputs: inputs.owned,
                    purchases: inputs.purchases };
                if (scrapKey) {
                    const scored = yield* scoreGear(gear);
                    memo.set(scrapKey, scored ? { gear, scored } : null);
                    if (scored && sourceAllowed(gear) && (!best || scored.score < best.score)) take(gear, scored);
                } else {
                    yield* consider(gear);
                }
            }
        }
        return best || (dominated ? { whole: false, units: 0, dominated: true } : null);
    };
    const preparePurchase = (id, amount, allocation) => Number(id) === crystalId ? prepareCrystal(id, amount, allocation)
        : options.preparePurchase(state, id, amount, { npc: true, cost: trip });
    const exits = options.prepareExits ? yield* options.prepareExits(state, recipe, output, trip) : [];
    const personal = options.stock || context.stock?.('shots');
    if (Number(personal?.itemId) === Number(recipe.productId)) {
        const missing = Math.max(0, Number(personal.survivalMissing || 0) + Number(personal.missing || 0));
        const unitValue = Number(personal.benefitHours || 0) / Math.max(1, Number(personal.target || missing));
        if (missing && unitValue > 0) exits.push({ type: 'use', price: 0, count: 0, ownUseUnits: missing,
            ownUseUnitHours: unitValue, residualUnitValue: 0 });
    }
    if (!exits.length) return null;
    const ownedOutput = Number(ownFor(Number(recipe.productId))?.count || 0);
    const postedOutput = (options.ownLines || []).filter(line => line.storeType === 1 && line.custodyPolicy !== 1
        && line.selfId === Number(recipe.productId)).reduce((sum, line) => sum + Number(line.count), 0);
    const outputReserve = Number(personal?.itemId) === Number(recipe.productId)
        ? Math.max(0, Number(personal.target || 0) - Number(state.inventory?.[recipe.productId]?.amount || 0)
            - Number(state.acceptedIncoming?.[recipe.productId] || 0)) : 0;
    const selected = yield* Basket.searchQuantity({ state: { ...state,
        adena: PurchaseFunding.spendable(state, 0, { upperBound: true }) }, recipe, exits, ownedFor: ownFor,
        planFor: () => null, context: { ...context, requireOutputBenefit: true, existingOutput: ownedOutput + postedOutput
            + (options.ownIncludesIncoming ? 0 : Number(state.acceptedIncoming?.[recipe.productId] || 0)),
            outputReserve, outputReplacePrice: (StaticMerchantPricingMod ||= invoke('GameServer/Bot/Economy/StaticMerchantPricing')).botBuyPrice(recipe.productId), reservedOutputUnitHours: Number(personal?.benefitHours || 0) / Math.max(1, Number(personal?.target || 0)), monotonicSupply: monotonicPurchase, preparePurchase,
            ...(options.horizonFirst ? { valueCandidate: candidate => Horizon.value(candidate,
                options.horizonState, options.horizonFirst, context) } : {}),
            ...(options.prepareCandidate ? { prepareCandidate: options.prepareCandidate } : {}),
            ...(options.physicalOnly ? { minimumValueHours: -Infinity }
                : { acceptCandidate: candidate => ShotFunding.canFund(state, candidate, context) }) } });
    if (!selected) return null;
    const cash = selected.basket.cashCost + selected.basket.actualCashFees;
    const funding = ShotFunding.investment(selected, context);
    if (!options.physicalOnly && (!funding || cash > PurchaseFunding.spendable(state, 0, funding.terms))) return null;
    const r = options.physicalOnly ? 0 : funding.terms.r;
    const orePurchase = selected.basket.purchases.find(row => row.selfId === oreId);
    const crystalPurchase = selected.basket.purchases.find(row => row.selfId === crystalId);
    return { ...selected, output, rank, crystalId, requiredCrystals, ore,
        orePrice: orePurchase ? orePurchase.cost / orePurchase.count : Number(ownFor(oreId)?.unitValue || 0),
        gear: crystalPurchase?.source || null, salePrice: selected.exit.price,
        profit: selected.expectedProfit, cost: selected.basket.cost, demand: selected.exit.count,
        r, context, personalStock: personal };
}

function* recipeShotPlan(state, recipe, context, options = {}) {
    const first = yield* recipeShotSearch(state, recipe, context, options);
    const projected = Horizon.projectState(state, recipe, context);
    if (!projected || context.fixedBatches !== undefined || first?.exit.type === 'use') return first ? { first, series: first } : null;
    if (!first) {
        // The first command may pay for a whole piece of gear. Admit that
        // investment only with a fresh, fully funded profitable series.
        // Price every finite series candidate with its real-MP first command.
        const prepareCandidate = function* (candidate) {
            const batches = Math.min(candidate.batches, Math.floor((Number(state.vitals?.mp || 0)
                - Number(candidate.basket.extraMp || 0)) / Number(recipe.mpCost)));
            if (!(batches > 0 && batches < candidate.batches) || candidate.exit.type === 'use') return null;
            const crystalId = CRYSTAL_BY_RANK[SHOT_RANK_BY_ID[Number(recipe.productId)]];
            const gear = candidate.basket.purchases.find(row => Number(row.selfId) === crystalId)?.source || null;
            const towns = new Map(candidate.basket.purchases.map(row => [Number(row.selfId), row.town]));
            const preparePurchase = function* (owner, id, amount, query) {
                const bought = yield* options.preparePurchase(owner, id, amount, query);
                return bought?.whole && towns.has(Number(id)) && towns.get(Number(id)) !== bought.town ? null : bought;
            };
            const physical = yield* recipeShotSearch(state, recipe, { ...context, fixedBatches: batches }, {
                ...options, physicalOnly: true, planningGear: gear, prepareCandidate: null,
                horizonFirst: null, prepareExits: function* () { yield 'exit'; return [candidate.exit]; },
                ...(options.preparePurchase ? { preparePurchase } : {}) });
            const valued = physical && Horizon.value(candidate, state, physical, context);
            return valued ? { ...valued, physicalFirst: physical } : null;
        };
        const series = yield* recipeShotSearch(projected, recipe, context, { ...options, prepareCandidate });
        return series?.physicalFirst ? { first: series.physicalFirst, series } : null;
    }
    const towns = new Map(first.basket.purchases.map(row => [Number(row.selfId), row.town]));
    const preparePurchase = function* (owner, id, amount, query) {
        const bought = yield* options.preparePurchase(owner, id, amount, query);
        return bought?.whole && towns.has(Number(id)) && towns.get(Number(id)) !== bought.town ? null : bought;
    };
    const series = yield* recipeShotSearch(projected, recipe, context, { ...options,
        planningGear: first.gear || null, horizonFirst: first, horizonState: state,
        ...(options.preparePurchase ? { preparePurchase } : {}) });
    return { first, series: series && series.valueHours > first.valueHours ? series : first };
}

function* shotSearch(state, knownRecipes, context, options) {
    const ids = new Set();
    for (const row of knownRecipes || []) { ids.add(Number(row.recipeId ?? row)); yield 'recipe'; }
    for (const id of unpackKnown(options.knownShotRecipes || [])) { ids.add(id); yield 'recipe'; }
    let best = null, bestRate = 0, knownSeriesValue = 0, recipeChoice = null;
    const shared = { ...options, knownRecipes, searchMemo: new Map() };
    for (const id of SHOT_RECIPE_IDS) {
        const recipe = Recipes.resolveByRecipeId(id);
        yield 'recipe';
        if (!recipe || !CraftShopService.canCraft(state, recipe) || Wealth.refused(state, id)) continue;
        const plan = yield* recipeShotPlan(state, recipe, context, shared);
        if (!plan) continue;
        const route = plan.first, series = plan.series;
        if (ids.has(id)) {
            // Known jobs compete on the same work hour: the priced series
            // includes MP recovery, preparation and every required trip.
            const rate = series.valueHours / Math.max(1 / 3600, series.hours);
            knownSeriesValue = Math.max(knownSeriesValue, series.valueHours);
            if (!best || rate > bestRate) { best = plan; bestRate = rate; }
            continue;
        }
        const owned = Number(state.inventory?.[recipe.recipeItemId]?.amount || 0) > 0;
        const scrollPurchase = !owned && options.preparePurchase
            ? yield* options.preparePurchase(state, Number(recipe.recipeItemId), 1, { npc: false, cost: context.trip }) : null;
        const scrollExits = options.prepareExits ? yield* options.prepareExits(state,
            { productId: recipe.recipeItemId }, { template: { kind: 'Other.Recipe' } }, context.trip) : [];
        let sale = null;
        for (const exit of scrollExits) { if (!sale || exit.price > sale.price) sale = exit; yield 'quote'; }
        const decision = ShotFunding.recipePaths(state, recipe, { route: series, sale, allowSeeking: true,
            acquisition: scrollPurchase?.whole ? { available: true, price: scrollPurchase.cost,
                hours: scrollPurchase.tripDetails?.hours || 0, fees: scrollPurchase.tripDetails?.fees || 0 } : null, context });
        yield 'utility';
        if (['learn', 'acquire', 'seek'].includes(decision.best.kind)
            && (!recipeChoice || decision.best.valueHours > recipeChoice.valueHours)) recipeChoice = {
            recipe, route, series, decision, valueHours: decision.best.valueHours };
    }
    // A new book repays its one-off purchase over its complete finite
    // investment, against the strongest already-known series.
    if (recipeChoice && (!best || recipeChoice.valueHours > knownSeriesValue)) {
        options.onSelection?.(recipeChoice.valueHours * recipeChoice.route.batches / recipeChoice.series.batches);
        return {
        recipeTarget: Number(recipeChoice.recipe.recipeId), recipeRoute: selectionFor({ ...recipeChoice.route,
            horizonBatches: recipeChoice.series.batches }) };
    }
    options.onSelection?.(best ? Math.max(best.first.valueHours,
        best.series.valueHours * best.first.batches / best.series.batches) : 0);
    return best ? { craft: selectionFor({ ...best.first, horizonBatches: best.series.batches }) } : null;
}
function createShot(state, knownRecipes, context, options = {}) {
    const cursor = { iterator: null, done: false, value: null, stage: 0, units: 0, selectedValueHours: 0 };
    cursor.iterator = shotSearch(state, knownRecipes, context, { ...options,
        onSelection: value => { cursor.selectedValueHours = value; } });
    return cursor;
}
const stepShot = Wealth.stepAction;
function resultShot(cursor) { return cursor.done ? cursor.value : null; }

// ARCH-NOTE: the native catalogue has fifteen shot recipes. Ordinary contexts
// carry <=8 IDs; a rare larger collection uses one negative 15-bit bitmap, so
// every known recipe is retained within the fixed eight-number/64-byte budget.
function packKnown(ids) {
    const shot = [...new Set(ids.map(Number))].filter(id => SHOT_RECIPE_IDS.includes(id));
    if (shot.length <= 8) return shot;
    return [-1 - shot.reduce((mask, id) => mask | (1 << SHOT_RECIPE_IDS.indexOf(id)), 0)];
}
function unpackKnown(ids = []) {
    if (ids.length === 1 && Number(ids[0]) < 0) {
        const mask = -1 - Number(ids[0]);
        return SHOT_RECIPE_IDS.filter((id, at) => mask & (1 << at));
    }
    return ids.map(Number).filter(id => SHOT_RECIPE_IDS.includes(id));
}
// The command header reserves 59 B. Sparse tuples retain source identity in
// the remaining 69 B; exact public revisions let native rechecks recover the
// unchanged price/record from the same bounded indexed view.
function packStep(step) {
    const sparseExit = row => !row ? [] : row[0] === -2 || row[0] === -3
        ? [-Number(row[1]), Number(row[2]), (row[0] === -3 ? -1 : 1) * Number(row[3])]
        : row[0] > 0 || row[0] == null ? [Number(row[1]), Number(row[3])]
        : row[0] === -1 ? [0, Number(row[1]), Number(row[2]), Number(row[3])]
            : [-Number(row[1]), Number(row[2])];
    const sparseGear = row => !row ? [] : Number(row[1]) === 0 ? [Number(row[0]), 0, Number(row[3]), Number(row[5])]
        : Number(row[1]) === -2 ? [Number(row[0]), -2, Number(row[2]), Number(row[4])]
            : Number(row[1]) === -3 ? [Number(row[0]), -3, Number(row[2])] : [Number(row[0]), Number(row[1])];
    const tuple = action => {
        // Negative counts carry the bounded series in the same integer:
        // no new command fields or padding consume its fixed byte budget.
        const batches = Number(action.batches), horizon = Number(action.horizonBatches);
        const row = [Number(action.recipeId), horizon > batches ? -(batches + 64 * (horizon - 1)) : batches];
        if (action.exit || action.gear || action.ownReserve) row.push(sparseExit(action.exit));
        if (action.gear || action.ownReserve) row.push(sparseGear(action.gear));
        if (action.ownReserve) row.push(Number(action.ownReserve));
        if (action.scroll) {
            while (row.length < 5) row.push(null);
            row.push(action.scroll.map(Number));
        }
        return row;
    };
    if (step?.craft) return { craft: tuple(step.craft) };
    if (step?.recipeTarget && step.recipeRoute) return { recipeTarget: tuple(step.recipeRoute) };
    if (step?.wealth) return { wealth: tuple({ ...step.wealth, batches: step.wealth.batches || 1 }) };
    return step;
}
function unpackStep(step) {
    const action = row => {
        const result = { recipeId: Number(row[0]), batches: Number(row[1]) };
        if (result.batches < 0) {
            const packed = -result.batches - 1;
            result.batches = packed % 64 + 1;
            result.horizonBatches = Math.floor(packed / 64) + 1;
        }
        if (Array.isArray(row[5])) result.scroll = row[5].map(Number);
        if (Array.isArray(row[2])) {
            const exit = row[2], gear = row[3];
            if (exit.length === 2) result.exit = exit[0] > 0 ? [null, Number(exit[0]), null, Number(exit[1])]
                : [0, -Number(exit[0]), Number(exit[1]), 0];
            else if (exit.length === 3 && exit[0] < 0) result.exit = [exit[2] < 0 ? -3 : -2,
                -Number(exit[0]), Number(exit[1]), Math.abs(Number(exit[2]))];
            else if (exit.length === 4 && exit[0] === 0) result.exit = [-1, Number(exit[1]), Number(exit[2]), Number(exit[3])];
            if (Array.isArray(gear) && gear.length >= 2) result.gear = gear[1] === 0
                ? [Number(gear[0]), 0, null, Number(gear[2]), null, Number(gear[3])]
                : [Number(gear[0]), Number(gear[1]), Number(gear[2] || 0), 0, Number(gear[3] || 0), 0];
            if (row[4] > 0) result.ownReserve = Number(row[4]);
        } else {
            // Existing durable compact packets retain their former six fields.
            if (row.length >= 6 && !Array.isArray(row[5]) && (row[2] !== 0 || row[3] > 0)) result.exit = row.slice(2, 6).map(Number);
            if (row.length >= 12 && row[6] > 0) result.gear = row.slice(6, 12).map(Number);
            if (row.length === 13 && row[12] > 0) result.ownReserve = Number(row[12]);
        }
        return result;
    };
    if (Array.isArray(step?.craft)) return { craft: action(step.craft) };
    if (Array.isArray(step?.recipeTarget)) return { recipeTarget: Number(step.recipeTarget[0]), recipeRoute: action(step.recipeTarget) };
    if (Array.isArray(step?.wealth)) return { wealth: action(step.wealth) };
    if (typeof step?.wealth === 'number') return { wealth: { recipeId: step.wealth, batches: 1 } };
    return step;
}

module.exports = { SHOT_RECIPE_IDS, SHOT_PRODUCT_IDS, SHOT_RECIPE_ITEM_IDS, CRYSTAL_BY_RANK,
    fundedDemand, recipeTarget, scrapCraftRoutes, crystalRoute, craftCandidate,
    batchCount, eligible, decide, packKnown, unpackKnown, packStep, unpackStep,
    recipeShotSearch, recipeShotPlan, createShot, stepShot, resultShot, selectionFor, townCode, townForCode };
