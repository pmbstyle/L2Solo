'use strict';

// One immutable catalogue per reader thread. Dynamic quotes and route
// expansion are streamed; no owner holds a recipe/town graph or whole board.
const Data = invoke('GameServer/DataCache');
const ItemIndex = require('../../Item/ItemTemplateIndex');
const Packet = require('../Economy/StatsPacket');
const Routes = require('../Travel/TravelRoutes');
const Towns = require('../../World/TownRespawn');
const Production = require('../Economy/ProductionPolicy');
const { personalOfferAllowed } = require('./PartyAdmission');
const Price = require('../Economy/PriceDecision');
const OfferQuery = require('../Economy/OfferQuery');
const ShotSalePolicy = require('../Economy/ProductionSalePolicy');
const { QUOTE_DEPTH } = Price;
const EMPTY = Object.freeze([]);
let npcOfferView, mpRates, townByName, townOrdinal, gearByRank;
const npcOffersFor = id => npcOfferView?.offersFor(id) || EMPTY;

function initialise() {
    if (mpRates) return;
    mpRates = new Map();
    gearByRank = new Map();
    townByName = new Map(); townOrdinal = new Map();
    for (const town of Object.values(Towns.towns)) { townOrdinal.set(town.name, townOrdinal.size); townByName.set(town.name, town); }
    // Retain the original startup-time stock/rates, borrowing the shared shop
    // owner's snapshot instead of constructing a private item/town index.
    npcOfferView = require('../../Knowledge/GameDataCatalogue').native().npcTownOffers();
    require('../../Knowledge/CrystalCatalog').coldGearByRank(Data.items || [],
        item => invoke('GameServer/Bot/Economy/MarketCounters').counterOf(item.selfId), gearByRank);
    // Exact native seated recovery is static in class/level on this branch.
    const Rest = invoke('GameServer/Bot/Population/ColdRest');
    require('../../Knowledge/RecoveryCatalog').seatedMpRates(Data.classTemplates, Rest, mpRates);
}

// What a build holds back is the owner's reading, the one the act and the
// commit read.
function* reservations(state) {
    const Disposition = invoke('GameServer/Bot/Economy/ItemDisposition');
    const plan = Disposition.equipmentInputPlan(state);
    // ARCH-NOTE: accepted clan/provider allocations belong to their existing
    // owner. Missing immutable allocation adapter makes this forecast unknown.
    if (['active', 'component_ready', 'ready_to_craft'].includes(plan?.status) && plan.strategy === 'craft'
        && plan.clanGoal?.clanId && plan.recipeId) return null;
    yield 'ingredient';
    return Disposition.reservedEquipmentAmounts(state);
}

// Whether a look may keep an own SELL line on sale (BoardLook.indexedFeasibility) on
// the state it looks at, its reservations read once at the first line asked.
function canSell(state, lines) {
    const Look = invoke('GameServer/Bot/Economy/BoardLook');
    let reserved;
    return line => {
        if (reserved === undefined) {
            reserved = null;
            if (lines.length <= Look.MAX_OWNED_LINES) {
                const run = reservations(state);
                let next;
                do next = run.next(); while (!next.done);
                reserved = next.value;
            }
        }
        return Look.indexedFeasibility(state, line, reserved);
    };
}

const EconomicTrip = require('../Economy/EconomicTrip');
const { regionalTown, details: tripDetails } = EconomicTrip;
let ShotTradeDemandMod = null;
function recipeIndex(board) {
    initialise();
    return invoke('GameServer/Bot/Economy/RecipeProductionIndex').forBoard(board, {
        standingDemand: recipe => !!(ShotTradeDemandMod ||= require('../Economy/ShotTradeDemand')).forecast(recipe.productId) });
}

// One value of an owned item for the wish and the producer:
// what the bot gets selling one unit now. NPC buyback, the top
// QUOTE_DEPTH board bids of others (a bot sells to no fixed buyer).
function* exitValue(state, id, board = null) {
    initialise();
    const item = ItemIndex.find(Data.items, Number(id));
    let value = invoke('GameServer/Items/NpcSellRules').npcBuyPrice(Number(item?.template?.price || 0));
    let count = 0;
    for (const line of board?.list(Number(id), 3) || []) {
        if (count++ === QUOTE_DEPTH) break;
        if (Number(line.ownerId) === Number(state.characterId)) { yield 'quote'; continue; }
        value = Math.max(value, Number(line.price || 0)); yield 'quote';
    }
    return Number.isFinite(value) ? Math.max(0, value) : NaN;
}

// Seated MP recovery per hour, one reader for the wish and the producer.
function mpPerHour(state) {
    initialise();
    return mpRates.get(Number(state.stats?.classId ?? state.classId))?.[Number(state.level)];
}

// The native craft executor's facts, one reader for the wish and the
// producer: a hot bot crafts one batch per command; a cold command is bound
// by the MP cap the executor's vitals carry (the combat profile only when
// none is stored); seated recovery prices the labour.
function craftLabour(state, timestamp = Date.now(), profile = null) {
    if (state.phase === 'hot') return { executor: 'hot', mpCapacity: Infinity, mpPerHour: mpPerHour(state) };
    const stored = Number(state.vitals?.maxMp);
    const mpCapacity = stored > 0 ? stored : Number((profile ? profile()
        : invoke('GameServer/Bot/Population/ColdCombatProfile').profileFor(state, timestamp))?.maxMp);
    return { executor: 'cold', mpCapacity, mpPerHour: mpPerHour(state) };
}

// A bot with no plan hunts on and shops nothing: each reason says so once per
// thread, with the first bot it met, for the live log; told (prepare's onNoPlan): the
// asker that counts its own unknown answer by the reason.
const noPlanSeen = new Set();
function noPlan(reason, state, told = null) {
    told?.(reason);
    if (!noPlanSeen.has(reason)) {
        noPlanSeen.add(reason);
        utils.infoWarn('ColdWork', 'no occupation plan: %s (first bot %d)', reason, Number(state.characterId));
    }
    return null;
}

function* prepare(state, { board, timestamp, read = () => {}, readScope = () => {}, stock = null, economy = null,
    routeRows = null, routeKey = null, targetRecipe = null, onNoPlan = null } = {}) {
    const packet = state.stats?.money;
    if (!board) return noPlan('no_board', state, onNoPlan);
    if (!Packet.hasMoney(packet)) return noPlan('no_money_packet', state, onNoPlan);
    if (!(Packet.hourAdena(packet) > 0)) return noPlan('no_hour_value', state, onNoPlan);
    if (!(Packet.moneyPrice(packet) > 0)) return noPlan('no_money_price', state, onNoPlan);
    const admission = targetRecipe ? null : recipeIndex(board);
    const craftLevel = invoke('GameServer/Bot/Economy/CraftShopService').craftLevelFor(state);
    if (admission) readScope(admission.scopeFor(craftLevel));
    const reserved = yield* reservations(state);
    if (!reserved) return noPlan('unknown_reservations', state, onNoPlan);
    const targetItems = targetRecipe ? new Set([Number(targetRecipe.productId), Number(targetRecipe.recipeItemId),
        ...(targetRecipe.materials || []).map(row => Number(row.selfId))]) : null;
    const ownStock = new Map(), routes = [];
    const key = EconomicTrip.key(state);
    const directRows = routeKey === key && Array.isArray(routeRows) && routeRows.length === EconomicTrip.towns.length
        ? routeRows : null;
    const readyRows = directRows || (economy?.routeKey === key ? economy.routeRows : null);
    const readyTrip = Array.isArray(readyRows) && readyRows.length === EconomicTrip.towns.length
        ? EconomicTrip.preparedReader(readyRows, { hourAdena: Number(Packet.hourAdena(packet)) }) : null;
    const context = { timestamp, state, insideContext: true, hourAdena: Number(Packet.hourAdena(packet)), moneyPrice: Number(Packet.moneyPrice(packet)),
        refillReserve: Number(Packet.refillReserve(packet)), ...craftLabour(state, timestamp),
        independentPrice: id => ownStock.get(Number(id))?.unitValue ?? NaN, worth: id => ownStock.get(Number(id))?.unitValue ?? NaN };
    const ensureTrip = function* (town) {
        const index = townOrdinal.get(town);
        if (index === undefined) return { known: false, hours: NaN, fees: NaN };
        if (!routes[index]) routes[index] = readyTrip ? readyTrip.details(town) : yield* tripDetails(state, town);
        return routes[index];
    };
    const trip = town => {
        const row = routes[townOrdinal.get(town)];
        return row?.known ? row.hours * context.hourAdena + row.fees : Infinity;
    };
    trip.details = town => routes[townOrdinal.get(town)] || { known: false, hours: NaN, fees: NaN };
    context.trip = trip;
    for (const key in state.inventory || {}) {
        const id = Number(state.inventory[key].selfId || key);
        if (targetItems && !targetItems.has(id)) { yield 'stock'; continue; }
        read(id);
        const value = yield* exitValue(state, id, board);
        let amount = invoke('GameServer/Bot/Economy/WealthCraftDecision').freeAmount(state, state.inventory[key], reserved);
        if (Number(stock?.itemId) === id) amount = Math.max(0, amount - Math.min(amount,
            Math.max(0, Number(stock.target || 0))));
        ownStock.set(id, { count: amount, unitValue: value }); yield 'stock';
    }
    const prepareExits = function* (owner, recipe) {
        const result = []; read(recipe.productId);
        for (const line of Price.productionBids(board, recipe.productId)) {
            if (Number(line.ownerId) === Number(owner.characterId) || Number(line.enchant || 0)
                || !personalOfferAllowed(line, owner)) { yield 'quote'; continue; }
            const details = yield* ensureTrip(line.town);
            result.push({ type: 'afk', conditional: line.custodyPolicy === 1, offer: line, price: Number(line.price), count: Number(line.count), town: line.town,
                trip: trip(line.town), tripDetails: details, repeatable: false });
            yield 'quote';
        }
        for (const exit of result) {
            if (exit.type !== 'afk') { yield 'exit'; continue; }
            const { cheaperUnits, limit } = Price.exitCompetition(board?.list(recipe.productId, 1) || [],
                { ownerId: owner.characterId, price: exit.price, count: exit.count });
            exit.cheaperUnits = cheaperUnits;
            if (limit) exit.applicableUnits = NaN;
            yield 'quote';
            Object.assign(exit, Price.prospectiveExit(state, exit, { board, timestamp }));
            yield 'exit';
        }
        const own = ownStock.get(Number(recipe.productId));
        result.push(...yield* ShotSalePolicy.exits(state, recipe, { board, timestamp,
            trip, prepareTrip: ensureTrip, npcOffersFor, read,
            reserve: Number(stock?.itemId) === Number(recipe.productId)
                ? Math.max(0, Number(stock.target || 0) - Number(state.inventory?.[recipe.productId]?.amount || 0)
                    - Number(state.acceptedIncoming?.[recipe.productId] || 0)) : 0,
            existing: Number(own?.count || 0) + Number(state.acceptedIncoming?.[recipe.productId] || 0)
                + (board.ownerLines(state.characterId) || []).filter(line => line.storeType === 1
                    && line.custodyPolicy !== 1 && line.selfId === Number(recipe.productId)).reduce((sum, line) => sum + line.count, 0) }));
        return result;
    };
    // One town table per item and NPC admission for this request: a craft
    // search prices the same input for batches 1..64 and across recipes.
    // A board change of a read item invalidates the request (planner
    // validation), so a table never outlives the board it was read from.
    // A crafter buys its inputs and recipe only in the town it stands in (no
    // errand to another town, ColdMarketService.acquire; temporary: cross-town
    // craft errands return when the market is redesigned): none in the field.
    const Refusals = require('../Economy/MeetingPriceRefusals');
    const { MAX_INSPECTED } = require('../Economy/ReadyTradeChoice');
    const purchaseTables = new Map();
    const preparePurchase = function* (owner, id, amount, query = {}) {
        read(id);
        const npc = query.npc === true && Production.allowsNpcShot(id);
        const hasRefusal = Refusals.hasFor(owner, id);
        const tableKey = `${Number(owner.characterId)}:${Number(id)}:${npc ? 1 : 0}:${hasRefusal ? 1 : 0}`;
        let table = purchaseTables.get(tableKey);
        if (!table) {
            const here = owner.activity === 'shopping' ? owner.currentRegion : null;
            // Static NPC stock is the only unlimited ingredient source admitted here.
            const npcOffers = npc && here ? npcOffersFor(id).filter(offer => offer.town === here) : EMPTY;
            if (here && townOrdinal.has(here)) yield* ensureTrip(here);
            yield 'quote';
            // The units other bots' trips claim are gone for this buyer (OfferQuery.takeableUnits).
            table = OfferQuery.townTable(board, id, { towns: [here], quoteDepth: QUOTE_DEPTH, excludeOwner: owner.characterId,
                accept: OfferQuery.admitsFor(owner, { excludeEnchant: true }),
                ...(hasRefusal ? { acceptFill: (line, count) => !(line.custodyPolicy === 1 && Refusals.rejects(line, count, owner)) } : {}),
                countOf: line => OfferQuery.takeableUnits(line, owner), npcOffers, cost: trip });
            purchaseTables.set(tableKey, table);
        }
        let best = OfferQuery.cheapestIn(table, amount);
        let dominated = false, dominatedTown = null;
        if (best?.whole && best.lines?.some(entry => entry.line.custodyPolicy === 1)) {
            const here = owner.activity === 'shopping' ? owner.currentRegion : null;
            const otherTowns = new Set();
            const inspectDepth = Math.max(QUOTE_DEPTH, MAX_INSPECTED);
            for (const line of (board.list(id, 1) || []).slice(0, inspectDepth)) {
                if (line.custodyPolicy !== 1 && line.town && line.town !== here) otherTowns.add(line.town);
            }
            const allNpc = npc ? npcOffersFor(id) : EMPTY;
            for (const offer of allNpc) if (offer.town && offer.town !== here) otherTowns.add(offer.town);
            if (otherTowns.size) {
                for (const where of otherTowns) if (townOrdinal.has(where)) yield* ensureTrip(where);
                const ownerAdena = Math.max(0, Number(owner.adena || 0));
                const alt = OfferQuery.cheapestTown(board, id, {
                    amount, cost: trip, excludeOwner: owner.characterId, quoteDepth: inspectDepth,
                    towns: [...otherTowns], npcOffers: allNpc,
                    moneyForTown: where => {
                        const route = trip.details(where);
                        return route?.known && Number.isFinite(route.fees) && route.fees <= ownerAdena ? ownerAdena - route.fees : 0;
                    },
                    accept: line => line.custodyPolicy !== 1 && !Number(line.enchant || 0) && OfferQuery.admits(line, owner),
                    countOf: line => OfferQuery.takeableUnits(line, owner)
                });
                if (alt?.whole && Number(alt.landed) < Number(best.landed)) {
                    const backedKey = `${tableKey}:backed`;
                    let backedTable = purchaseTables.get(backedKey);
                    if (!backedTable) {
                        const npcLocal = npc && here ? allNpc.filter(offer => offer.town === here) : EMPTY;
                        backedTable = OfferQuery.townTable(board, id, { towns: [here], quoteDepth: QUOTE_DEPTH, excludeOwner: owner.characterId,
                            accept: line => line.custodyPolicy !== 1 && !Number(line.enchant || 0) && OfferQuery.admits(line, owner),
                            countOf: line => OfferQuery.takeableUnits(line, owner), npcOffers: npcLocal, cost: trip });
                        purchaseTables.set(backedKey, backedTable);
                    }
                    best = OfferQuery.cheapestIn(backedTable, amount);
                    dominated = true;
                    dominatedTown = here;
                }
            }
        }
        yield 'candidate';
        if (best) return { ...best, ...(dominated ? { dominated: true } : {}), tripDetails: trip.details(best.town), routeKey: best.town };
        return dominated ? { whole: false, units: 0, town: dominatedTown, dominated: true } : null;
    };
    preparePurchase.monotonic = !Refusals.hasAnyFor(state);
    const gearRowsFor = function* (rank) {
        for (const gear of gearByRank.get(rank) || []) {
            // Null is one static adjacency edge. The consumer yields before
            // skipping it, including catalogue entries with no observed quote.
            yield null; read(gear.selfId);
            for (const offer of npcOffersFor(gear.selfId)) {
                const price = Number(offer.price);
                if (price > 0) yield { ...gear, source: 'npc', price, cash: price, count: 1,
                    town: offer.town, ownerId: 0 };
                else yield null;
            }
            let depth = 0;
            for (const line of board?.list(gear.selfId, 1) || []) {
                if (depth++ === QUOTE_DEPTH) break;
                if (Number(line.ownerId) !== Number(state.characterId) && !Number(line.enchant || 0) && Number(line.price) > 0
                    && OfferQuery.admits(line, state)) {
                    yield { ...gear, source: 'afk', price: Number(line.price), cash: Number(line.price), count: Number(line.count),
                        town: line.town, ownerId: Number(line.ownerId), offer: line };
                } else yield null;
            }
        }
    };
    return { context, options: { reserved, ownStock, prepareExits, preparePurchase, prepareTrip: ensureTrip, gearRowsFor,
        unknownRecipes: () => admission ? admission.rowsFor(craftLevel) : [],
        ownLines: board?.ownerLines(Number(state.characterId)) || [] } };
}

module.exports = { initialise, prepare, exitValue, craftLabour, reservations, canSell, tripDetails, regionalTown, QUOTE_DEPTH, recipeIndex,
    hasNpcSellerInTown: town => { initialise(); return npcOfferView?.hasSellerInTown(town) || false; },
    npcOffersFor,
    catalogCounts: () => ({ npcItems: npcOfferView?.itemCount || 0,
        npcQuotes: npcOfferView?.quoteCount || 0,
        teleportEdges: Routes.teleportPoints().length, townPairs: townByName?.size || 0 }) };
