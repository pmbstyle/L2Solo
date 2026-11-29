'use strict';
// The configured reserve a bot buys from, shared by main and cold workers: the
// city stores' hidden lines marked `reserve` (crafter, trader and spoiler scroll rows,
// ProductionPolicy.allowsFixed); a bot buys no other static row. No live World or
// database dependency: selection and execution read the same configured rows.
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Production = require('./ProductionPolicy');
const EMPTY_OFFERS = Object.freeze([]);
let fixedAdena = NaN, fixedExp = NaN, fixedConfig = null, fixedRows = null, fixedVersion = 0;
let fixedByItem = new Map(), fixedByTown = new Map(), fixedLowest = new Map();
let fixedHasMarkup = new Set(), fixedHasRestricted = new Set();
let ProgressionRatesMod = null, MerchantStoreConfigsMod = null, StaticMerchantPricingMod = null;
let DataCacheMod = null, MarketCountersMod = null, RateScaleMod = null, DiagnosticsMod = null;
// Builds the table once per config and rate profile (the rates the anchor prices
// read, PriceAnchor); false while the switch removes the reserve.
function built() {
    if (Production.shotsDisabled()) return false;
    const rates = (ProgressionRatesMod ||= invoke('GameServer/ProgressionRates')).profile();
    const stores = (MerchantStoreConfigsMod ||= invoke('GameServer/Bot/MerchantStoreConfigs'));
    if (!fixedRows || fixedAdena !== rates.adena || fixedExp !== rates.exp || fixedConfig !== stores) {
        fixedAdena = rates.adena; fixedExp = rates.exp; fixedConfig = stores; fixedVersion++;
        fixedByItem = new Map();
        fixedByTown = new Map();
        fixedLowest = new Map();
        fixedHasMarkup = new Set();
        fixedHasRestricted = new Set();
        const rows = [], Pricing = (StaticMerchantPricingMod ||= require('./StaticMerchantPricing'));
        const items = (DataCacheMod ||= invoke('GameServer/DataCache')).items;
        const reserveIds = Object.values(stores).flatMap(store => (store.items || [])
            .filter(line => line.reserve === true).map(line => Number(line.selfId)));
        for (const id of new Set(reserveIds)) {
            const itemName = ItemTemplateIndex.find(items, id)?.template?.name || `Item ${id}`;
            const sources = Pricing.sellersOf(id)
                .filter(row => Number(row.price) > 0 && Production.allowsFixed({ selfId: id, reserve: row.reserve }))
                .map(row => {
                    const store = stores[row.sourceName];
                    return Object.freeze({ ...row, sourceType: 'configured_store', sourceId: row.sourceName,
                        sellerKind: 'fixed', selfId: id, itemName, count: Infinity, available: true,
                        locX: Number(store?.locX || 0), locY: Number(store?.locY || 0), locZ: Number(store?.locZ || 0) });
                });
            const frozenSources = Object.freeze(sources);
            fixedByItem.set(id, frozenSources);
            let anyMarkup = false, anyRestricted = false;
            for (let i = 0; i < sources.length; i++) {
                const s = sources[i];
                if (s.boardMarkup) anyMarkup = true;
                if (restricted(s)) anyRestricted = true;
                if (s.town) {
                    let list = fixedByTown.get(s.town);
                    if (!list) fixedByTown.set(s.town, list = []);
                    list.push(s);
                }
            }
            if (anyMarkup) fixedHasMarkup.add(id);
            if (anyRestricted) fixedHasRestricted.add(id);
            // The price without a buyer: the open rows' (a crafter or trader gear row sells to
            // its line only), the restricted rows' where no open row sells the item.
            const open = anyRestricted ? sources.filter(row => !restricted(row)) : sources;
            if (sources.length) fixedLowest.set(id, Math.min(...(open.length ? open : sources).map(row => Number(row.price))));
            rows.push(...sources);
        }
        fixedRows = Object.freeze(rows);
    }
    return true;
}
// A row sold to named classes or a role only (ProductionPolicy.allowsFixed).
const restricted = row => !!(row.buyerClasses || row.buyerRole);
// buyer (a bot's state or actor): only the rows it may buy (ProductionPolicy.allowsFixed:
// a row naming buyerClasses or buyerRole; a consignment row only with
// options.consignment, a supplier's restock); none: every row (quotes and prices).
function offers(selfId = null, buyer = undefined, options = {}) {
    if (!built()) return EMPTY_OFFERS;
    if (selfId === null) {
        const rows = fixedRows;
        return buyer === undefined || !fixedHasRestricted.size ? rows
            : rows.filter(row => Production.allowsFixed(row, buyer, options));
    }
    const id = Number(selfId);
    let rows = fixedByItem.get(id) || EMPTY_OFFERS;
    if (!rows.length) return rows;
    if (fixedHasMarkup.has(id)) rows = rows.map(priced);
    return buyer === undefined || !fixedHasRestricted.has(id) ? rows
        : rows.filter(row => Production.allowsFixed(row, buyer, options));
}
function townOffers(town, buyer = undefined, options = {}) {
    if (!built()) return EMPTY_OFFERS;
    const rows = fixedByTown.get(town) || EMPTY_OFFERS;
    if (!rows.length) return rows;
    return buyer === undefined ? rows : rows.filter(row => Production.allowsFixed(row, buyer, options));
}
// A row marked boardMarkup sells at that markup over the board's median deal price of
// the item (MarketCounters.itemPriceEvidence), its configured price while the board has
// none: what a seller would list it at, plus the markup. Our rule (spoiler scrolls).
function priced(row) {
    if (!row.boardMarkup) return row;
    const median = (MarketCountersMod ||= invoke('GameServer/Bot/Economy/MarketCounters')).itemPriceEvidence(row.selfId).logMedian;
    return median === null ? row : Object.freeze({ ...row, price: Math.max(1, Math.round(Math.exp(median) * row.boardMarkup)) });
}
// A row's server stock (hourlyStock): the units it sells a game hour, refilled each
// full hour and held at most STOCK_HOURS hours' worth; in memory on the thread that
// executes the purchase (main), from one hour's worth at start. take(selfId, amount)
// grants what the stock holds (an item without hourlyStock: all of it) and counts
// a refusal; restore gives back a grant whose purchase failed. Our rule.
const HOUR_MS = 3600000, STOCK_HOURS = 2;
const stocks = new Map();
// hourlyStock is the x50 stock; the server's drop rate scales it (supplyScale), so at
// x1 a stock refills a unit in some hours; whole units are granted.
function stockOf(selfId, now) {
    const cap = Number(offers(selfId).find(row => row.hourlyStock > 0)?.hourlyStock || 0)
        * invoke('GameServer/Bot/Economy/RateScale').supplyScale();
    if (!cap) return null;
    let stock = stocks.get(selfId);
    if (!stock) stocks.set(selfId, stock = { units: cap, at: now, refused: 0 });
    const hours = Math.floor((now - stock.at) / HOUR_MS);
    if (hours > 0) {
        stock.units = Math.min(Math.max(1, cap * STOCK_HOURS), stock.units + hours * cap);
        stock.at += hours * HOUR_MS;
    }
    return stock;
}
function take(selfId, amount, now = Date.now()) {
    const id = Number(selfId), wanted = Math.max(0, Math.floor(Number(amount) || 0));
    const stock = stockOf(id, now);
    if (!stock) return wanted;
    const granted = Math.min(wanted, Math.floor(stock.units));
    stock.units -= granted;
    if (granted < wanted) {
        stock.refused += wanted - granted;
        const Diagnostics = (DiagnosticsMod ||= require('./EconomyDiagnostics'));
        if (Diagnostics.active()) Diagnostics.count('fixed_stock', 'refused', String(id));
    }
    return granted;
}
function restore(selfId, amount, now = Date.now()) {
    const stock = stockOf(Number(selfId), now);
    if (stock) stock.units += Math.max(0, Math.floor(Number(amount) || 0));
}
// The units refused so far for lack of stock (diagnostics, tests).
function refused(selfId) {
    return Number(stocks.get(Number(selfId))?.refused || 0);
}
// The lowest price a bot pays for an item at the configured stores (Infinity: none).
function lowestPrice(selfId) {
    if (!built()) return Infinity;
    const id = Number(selfId);
    if (fixedHasMarkup.has(id)) {
        const rows = fixedByItem.get(id);
        if (rows && rows.every(restricted)) return Math.min(...rows.map(row => priced(row).price));
    }
    return fixedLowest.get(id) ?? Infinity;
}
function version() { return built() ? fixedVersion : -1; }
module.exports = { offers, townOffers, lowestPrice, take, restore, refused, version };
