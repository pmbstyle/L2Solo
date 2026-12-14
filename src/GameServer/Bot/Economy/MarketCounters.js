// What a bot can know of the board's past: the
// counters of board purchases, one per sub-kind and grade (gear, shot,
// recipe, material x none..s: 24 numbers per world, +1 per deal), and the
// last deal prices of each item. The main thread counts every board deal
// (AfkTradeService) and replays the journal at start; the cold worker reads
// the same numbers from the 'market' table (ColdTableChannel). Static code
// otherwise: the counter of an item is a lookup built once.
//
// A counter holds: deals (all of them), the buyers per hour (an exponential
// rate over the last hour of uptime), the market index (the mean log of the
// deal price over the item's first price, the last ~32 deals), and its
// hourly move (how much the index changes in an hour of uptime). Each counter
// also keeps its buyers per hour in each town where it had deals (the
// shop town, MarketTownPolicy.shopTown).
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Uptime = require('../Population/Uptime');
const DataCache = invoke('GameServer/DataCache');
const GearGradeRule = invoke('GameServer/Bot/AI/GearGradeRule');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const TradeDemand = require('./MarketTradeDemand');
const Diagnostics = require('./EconomyDiagnostics');
const loadAddon = require('../../../NativeAddon').createRequiredLoader(['NativeMarketCounters', 'botEcoMeanMove']);

// The starting hourly move of a counter no deal has measured yet: the median
// hourly move over the counters of the board journal (44 h).
const STARTING_MOVE = 0.05;
// The deals of each item replayed at start (load), however long the stop.
const REPLAY_DEALS = 32;
const COUNTER_KEYS = Object.freeze(['gear', 'shot', 'recipe', 'material']
    .flatMap((kind) => GearGradeRule.GRADES.map((grade) => `${kind} ${grade}`)));
// The table row key of each counter, built once (a fresh string is hashed on every read).
const COUNTER_ROW_KEYS = Object.freeze(COUNTER_KEYS.map((key) => `c:${key}`));
const COUNTER_KEY_SET = new Set(COUNTER_KEYS);
const NO_DEALS = Object.freeze({ deals: 0, units: 1, prices: Object.freeze([]), sellers: Object.freeze([]), buyers: Object.freeze([]) });
const NO_PRICE_EVIDENCE = Object.freeze({ deals: 0, logMedian: null });

let engine = null, syncedStartedAt = null, catalogItemsRef, catalogItemsLen = -1, catalogRecipesRef = null;
let spotsSource = () => [], mirror = null, channel = null, loading = false;
// Public deal evidence is shared across price readers, never across owners'
// current offers, knowledge or payment. Weak keys follow the native row's life.
let priceEvidenceCache = new WeakMap();
const changeListeners = new Set();
// The mean of the measured counter moves (moveOf's fallback), shared by every
// reader until a move can change: a deal on this thread, a reset, a new table
// or, in a worker, movesChanged() from its 'market' table watch. A worker that
// never calls movesChanged keeps no mean: its rows change underneath.
let mirrorMeanMove = null, movesWatched = false;

const isUint32 = (n) => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
const isItemId = (n) => isUint32(n) && n > 0 && n !== 57;

function syncCatalog(inst) {
    const rawItems = DataCache.items, len = Array.isArray(rawItems) ? rawItems.length : 0;
    if (!len) {
        if (catalogItemsLen !== 0) {
            if (catalogItemsLen > 0) inst.setCatalog([], []);
            catalogItemsRef = Array.isArray(rawItems) ? rawItems : null;
            catalogItemsLen = 0;
            catalogRecipesRef = null;
        }
        return;
    }
    const recipesMap = C4RecipeItems.loadRecipeItems();
    if (rawItems === catalogItemsRef && len === catalogItemsLen && recipesMap === catalogRecipesRef) return;
    const items = [], recipes = [];
    for (let i = 0; i < len; i++) {
        const item = rawItems[i], selfId = Number(item?.selfId);
        if (!item || !isUint32(selfId)) continue;
        items.push({
            selfId, name: String(item.template?.name || ''), kind: String(item.template?.kind || ''),
            hasSlot: Boolean(item.etc && item.etc.slot !== undefined), rank: item.etc?.rank != null ? String(item.etc.rank) : undefined
        });
    }
    if (recipesMap && typeof recipesMap === 'object') {
        for (const r of Object.values(recipesMap)) {
            const recipeItemId = Number(r?.recipeItemId), productId = Number(r?.productId);
            if (!r || !isUint32(recipeItemId) || recipeItemId <= 0 || !isUint32(productId)) continue;
            const materialIds = [];
            for (const mat of r.materials || []) {
                const matId = Number(mat?.selfId);
                if (isUint32(matId) && matId > 0) materialIds.push(matId);
            }
            recipes.push({ recipeItemId, productId, materialIds });
        }
    }
    inst.setCatalog(items, recipes);
    catalogItemsRef = rawItems; catalogItemsLen = len; catalogRecipesRef = recipesMap;
}

function getEngine() {
    const startedAt = Number(Uptime.SERVER_STARTED_AT);
    if (!engine) engine = new (loadAddon().NativeMarketCounters)(syncedStartedAt = startedAt);
    else if (startedAt !== syncedStartedAt) engine.setServerStartedAt(syncedStartedAt = startedAt);
    syncCatalog(engine);
    return engine;
}

const counterRow = (s) => [`c:${s.key}`, s.deals, s.rate, s.at, s.index, s.indexed ? 1 : 0, s.moveRate ?? null];
const itemRow = (s) => [`i:${s.selfId}`, s.deals, s.units, ...s.prices, ...s.sellers, ...s.buyers];
const townRow = (s) => { const r = [`t:${s.key}`]; for (const e of s.entries) r.push(e.town, e.rate, e.at); return r; };
const flowRow = (s) => [`f:${s.key}`, s.count];
const toCounterSnap = (key, r) => ({ key, deals: Number(r[1]), rate: Number(r[2]), at: Number(r[3]),
    index: Number(r[4]), indexed: Boolean(r[5]), moveRate: r[6] != null ? Number(r[6]) : undefined });
function toItemSnap(selfId, r) {
    const kept = Math.max(0, Math.floor((r.length - 3) / 3));
    return { selfId, deals: Number(r[1]), units: Number(r[2]),
        prices: r.slice(3, 3 + kept).map(Number),
        sellers: r.slice(3 + kept, 3 + 2 * kept).map(toSafeIntOrZero),
        buyers: r.slice(3 + 2 * kept, 3 + 3 * kept).map(toSafeIntOrZero) };
}
function toTownSnap(key, r) {
    const entries = [];
    for (let at = 1; at + 2 < r.length; at += 3) {
        if (typeof r[at] === 'string' && r[at]) entries.push({ town: r[at], rate: Number(r[at + 1]), at: Number(r[at + 2]) });
    }
    return { key, entries };
}

function notifyChanged(change) {
    if (loading) return;
    for (const listener of changeListeners) {
        try { listener(change); } catch (e) { utils.infoWarn('Market', 'counter listener failed: %s', e.message); }
    }
}
function subscribeChanges(listener) {
    if (typeof listener !== 'function') return () => {};
    changeListeners.add(listener);
    return () => changeListeners.delete(listener);
}

// Missing quality is harmless only for items that cannot be enchanted.
function flowEnchant(id, enchant) {
    if (Number.isSafeInteger(enchant) && enchant >= 0) return enchant;
    const item = ItemTemplateIndex.find(DataCache.items, Number(id)) || null;
    return item && !/^(Weapon|Armor)\./.test(String(item.template?.kind || '')) ? 0 : null;
}

function publishFlow(id, row) {
    if (!row) return;
    const key = counterOf(id), inst = getEngine();
    inst.recordFlow(key);
    channel?.changed('market', row);
    channel?.changed('market', [`f:${key}`, inst.flowCount(key)]);
}

// The one static classifier of an item: its counter 'kind grade', as
// 'gear d', 'shot d', 'recipe c', 'material b'. The market counters and the
// shop town (MarketTownPolicy) read it.
const counterOf = (selfId) => { const id = Number(selfId); return isUint32(id) ? getEngine().counterOf(id) : 'material none'; };
// The grade part of an item's counter: 'none', 'd'..'s'.
const gradeOf = (selfId) => { const id = Number(selfId); return isUint32(id) ? getEngine().gradeOf(id) : 'none'; };
const firstPriceOf = (selfId, timestamp) => invoke('GameServer/Bot/Economy/FirstPrice').cachedFirstPrice(selfId, { spots: spotsSource(), timestamp });
const toSafeIntOrZero = (v) => { const n = Math.trunc(Number(v) || 0); return Number.isSafeInteger(n) ? n : 0; };

// One board deal: +1 on its counter (and on its town, where the deal was
// made) and the item's price list.
function deal(selfId, unitPrice, quantity, timestamp = Date.now(), sellerId = 0, town = null, buyerId = 0, enchant = null) {
    const id = Number(selfId), price = Number(unitPrice), qty = Number(quantity), ts = Number(timestamp);
    if (!isItemId(id) || !(price > 0) || !Number.isFinite(price) || !(qty > 0) || !Number.isFinite(qty) || !Number.isFinite(ts)) return;
    const inst = getEngine(), first = firstPriceOf(id, ts), townStr = town ? String(town) : undefined;
    const key = inst.recordDeal(id, price, qty, ts, toSafeIntOrZero(sellerId), townStr, toSafeIntOrZero(buyerId), first > 0 ? first : undefined);
    if (!key) return;
    const demand = !loading && TradeDemand.deal(id, qty, town, ts, flowEnchant(id, enchant));
    let dealsCount = null;
    if (channel) {
        const cSnap = inst.counterSnapshot(key), iSnap = inst.itemSnapshot(id), tSnap = townStr && inst.townSnapshot(key);
        if (cSnap) { dealsCount = cSnap.deals; channel.changed('market', counterRow(cSnap)); }
        if (iSnap) channel.changed('market', itemRow(iSnap));
        if (tSnap) channel.changed('market', townRow(tSnap));
    }
    publishFlow(id, demand);
    if (!loading && changeListeners.size) notifyChanged({ key, deals: dealsCount ?? inst.readCounter(key, ts).deals });
}

function loadRows(rows) {
    for (const r of rows) deal(r.selfId, r.unitPrice, r.quantity, Number(r.occurredAt), r.sellerCharacterId, r.town || null, r.buyerCharacterId, r.enchant);
    // Prices and rates replay a bounded tail. Observation cursors use the
    // world's durable totals, including items whose history was pruned.
    const totals = new Map((rows.dealCounts || []).map(({ selfId, deals }) => [Number(selfId), Number(deals)]));
    for (const r of rows) if (Number.isSafeInteger(r.totalDeals)) totals.set(Number(r.selfId), r.totalDeals);
    if (totals.size) {
        const inst = getEngine(), entries = [];
        for (const [selfId, deals] of totals) if (isItemId(selfId) && Number.isSafeInteger(deals) && deals >= 0) entries.push({ selfId, deals });
        if (entries.length) inst.applyItemDealTotals(entries);
        if (channel) {
            for (const snap of inst.countersSnapshot()) channel.changed('market', counterRow(snap));
            for (const snap of inst.itemsSnapshot()) channel.changed('market', itemRow(snap));
        }
    }
    return rows.length;
}

// The journal of the last demand replay window at start (oldest first): the same deals again.
function load(rows = [], supplyRows = []) {
    loading = true;
    try {
        const result = loadRows(rows), inst = getEngine();
        // Price learning retains an old per-item tail. Flow must not revive
        // an obsolete item's purchases on every reboot. Anchor the window
        // to the last public receipt so real downtime still freezes rates.
        const receipts = [...rows, ...supplyRows];
        const latest = receipts.reduce((at, row) => Math.max(at, Number(row.occurredAt) || 0), 0);
        const cutoff = latest - TradeDemand.replayMs();
        TradeDemand.reset();
        TradeDemand.load(receipts.filter((r) => r.occurredAt >= cutoff)
            .map((r) => ({ ...r, enchant: flowEnchant(r.selfId, r.enchant) }))
            .sort((a, b) => a.occurredAt - b.occurredAt));
        for (const key of COUNTER_KEYS) inst.setFlow(key, 0);
        for (const row of TradeDemand.rows()) {
            const key = counterOf(Number(row[0].slice(2)));
            inst.setFlow(key, inst.flowCount(key) + row[1]);
            channel?.changed('market', row);
        }
        for (const key of COUNTER_KEYS) channel?.changed('market', [`f:${key}`, inst.flowCount(key)]);
        return result;
    } finally {
        loading = false;
        for (const snap of getEngine().countersSnapshot()) notifyChanged({ key: snap.key, deals: snap.deals });
    }
}

// A counter as its readers see it at `timestamp`: buyers per hour now,
// deals so far, the index (null before a first price) and the hourly move.
function counter(key, timestamp = Date.now()) {
    const empty = { key, deals: 0, perHour: 0, index: null, move: null };
    if (!COUNTER_KEY_SET.has(key)) return empty;
    const inst = getEngine(), ts = Number(timestamp);
    let view = null;
    if (mirror) {
        const row = mirror()?.get(`c:${key}`);
        view = row && inst.readCounterRow(toCounterSnap(key, row), ts);
    } else {
        view = inst.readCounter(key, ts);
    }
    if (!view) return empty;
    view.index ??= null;
    view.move ??= null;
    return view;
}

// The market index of one counter (counter().index): null before a first
// price. The same fields, without its rate, clock or object.
function indexOf(key) {
    if (mirror) { const row = mirror()?.get(`c:${key}`); return row?.[5] ? row[4] : null; }
    return COUNTER_KEY_SET.has(key) ? (getEngine().indexOf(key) ?? null) : null;
}

// The hourly move of a counter: its own, else the mean of the counters that
// have one, else the starting value. A move needs no clock; the table is read
// once and no counter object is built (24 reads on every unmeasured counter).
function moveOf(key) {
    if (mirror) {
        const rows = mirror(), own = rows?.get(`c:${key}`)?.[6] ?? null;
        if (own !== null) return own;
        if (movesWatched && mirrorMeanMove !== null) {
            if (Diagnostics.active()) Diagnostics.count('market', 'mean_move', 'hit');
            return mirrorMeanMove;
        }
        if (Diagnostics.active()) Diagnostics.count('market', 'mean_move', 'miss');
        const mean = loadAddon().botEcoMeanMove(COUNTER_ROW_KEYS.map((rk) => rows?.get(rk)?.[6] ?? undefined));
        if (movesWatched) mirrorMeanMove = mean;
        return mean;
    }
    const inst = getEngine();
    if (COUNTER_KEY_SET.has(key)) { const own = inst.measuredMove(key); if (own != null) return own; }
    if (Diagnostics.active()) Diagnostics.count('market', 'mean_move', inst.hasCachedMeanMove() ? 'hit' : 'miss');
    return inst.meanMove();
}

// Worker: a 'c:' row of its 'market' table changed (or the table was reset).
function movesChanged() { mirrorMeanMove = null; movesWatched = true; getEngine().movesChanged(); }

// The buyers per hour of a counter in each town at `timestamp`: [{ town,
// perHour }], the towns where it has had deals.
function townDemand(key, timestamp = Date.now()) {
    if (!COUNTER_KEY_SET.has(key)) return [];
    const inst = getEngine(), ts = Number(timestamp);
    if (!mirror) return inst.townDemand(key, ts);
    const row = mirror()?.get(`t:${key}`);
    return row ? inst.townDemandRow(toTownSnap(key, row), ts) : [];
}

// The item's deals so far, the units a deal takes on average and its last
// prices with their sellers and buyers, oldest first.
function itemDeals(selfId) {
    const id = Number(selfId);
    if (!isItemId(id)) return NO_DEALS;
    const inst = getEngine();
    let view = null;
    if (mirror) {
        const row = mirror()?.get(`i:${id}`);
        view = row && inst.itemDealsRow(toItemSnap(id, row));
    } else {
        view = inst.itemDeals(id);
    }
    return (!view || (view.deals === 0 && view.prices.length === 0 && view.units === 1)) ? NO_DEALS : view;
}

function itemPriceEvidence(selfId) {
    const id = Number(selfId);
    if (!isItemId(id)) return NO_PRICE_EVIDENCE;
    const inst = getEngine();
    if (mirror) {
        const row = mirror()?.get(`i:${id}`);
        if (!row) return NO_PRICE_EVIDENCE;
        const deals = row[1], kept = Math.max(0, Math.floor((row.length - 3) / 3)), held = priceEvidenceCache.get(row);
        if (held?.deals === deals && held.kept === kept) return held.evidence;
        const ev = inst.itemPriceEvidenceRow(toItemSnap(id, row));
        if (!ev || (ev.deals === 0 && ev.logMedian == null)) return NO_PRICE_EVIDENCE;
        const evidence = Object.freeze({ deals: ev.deals, logMedian: ev.logMedian ?? null });
        priceEvidenceCache.set(row, { deals, kept, evidence });
        return evidence;
    }
    const ev = inst.itemPriceEvidence(id);
    return (ev.deals === 0 && ev.logMedian == null) ? NO_PRICE_EVIDENCE : Object.freeze({ deals: ev.deals, logMedian: ev.logMedian ?? null });
}

const firstPrice = (selfId, timestamp = Date.now()) => firstPriceOf(selfId, timestamp);

// Main thread: the counters go to the workers as the 'market' table.
function publish(tableChannel) {
    channel = tableChannel;
    channel.register('market', {
        eventDriven: true,
        key: (row) => row[0],
        allRows: () => {
            const inst = getEngine();
            return [...inst.countersSnapshot().map(counterRow), ...inst.itemsSnapshot().map(itemRow),
                ...inst.townsSnapshot().map(townRow), ...TradeDemand.rows(), ...inst.flowsSnapshot().map(flowRow)];
        }
    });
}

function clearCaches() { mirrorMeanMove = null; priceEvidenceCache = new WeakMap(); }
// Worker: the rows of its 'market' table (a Map), read when asked.
function useTable(rows) { clearCaches(); mirror = rows; getEngine().reset(); TradeDemand.useTable(rows); }
// Where the spots for first prices come from in this thread.
function useSpots(source) { spotsSource = source || (() => []); }

// A token that changes with every deal of the counter (and on a reset): a
// reader that priced an item knows whether its counter moved since.
function revisionOf(key) {
    const inst = getEngine();
    if (mirror) return `${inst.resets()}.${mirror()?.get(`c:${key}`)?.[1] || 0}`;
    return COUNTER_KEY_SET.has(key) ? inst.revisionOf(key) : `${inst.resets()}.0`;
}

// Meetings read category representatives. Keep public item flow in their
// shared revision without counting configured purchases as peer experience.
function meetingRevisionOf(key) {
    if (mirror) { const rows = mirror(); return `${rows?.get(`c:${key}`)?.[1] || 0}:${rows?.get(`f:${key}`)?.[1] || 0}`; }
    return COUNTER_KEY_SET.has(key) ? getEngine().meetingRevisionOf(key) : '0:0';
}

function reset() { clearCaches(); getEngine().reset(); TradeDemand.reset(); mirror = null; notifyChanged({ reset: true }); }

// A completed configured-store purchase is public item flow. It is not a
// peer price index, board fill or personal board-trading experience.
function supplyDeal(selfId, quantity, town, timestamp = Date.now(), enchant = null) {
    publishFlow(selfId, TradeDemand.deal(selfId, quantity, town, timestamp, flowEnchant(selfId, enchant)));
}

module.exports = { STARTING_MOVE, COUNTER_KEYS, REPLAY_DEALS, counterOf, gradeOf, deal, supplyDeal, load, counter, indexOf,
    revisionOf, meetingRevisionOf, moveOf, movesChanged, itemDeals, itemPriceEvidence, townDemand, firstPrice,
    publish, useTable, useSpots, reset, subscribeChanges };
