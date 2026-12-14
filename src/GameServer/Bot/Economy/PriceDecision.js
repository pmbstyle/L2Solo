// Thin JS facade over Rust `l2-bot-policy-core::price_decision` via `l2-napi`.
// Keeps live BoardIndex / DataCache / MarketCounters lookups in JS while
// offloading pure numerical pricing, 19-point grid prep, ask/bid selection,
// and tendency rolls to pure-safe Rust.
const TendencyRoll = require('../AI/TendencyRoll');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const { SELL, BUY, compareLines } = require('../../AfkTrade/BoardIndex');
const DataCache = invoke('GameServer/DataCache');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const MarketCounters = invoke('GameServer/Bot/Economy/MarketCounters');
const PriceBelief = invoke('GameServer/Bot/Economy/PriceBelief');

const native = require('../../../NativeAddon').createRequiredLoader([
    'botPriceWaitRate',
    'botPriceTraderOf',
    'botPricePhi',
    'botPriceSaleUtility',
    'botPricePurchaseCost',
    'botPriceSaleOutcome',
    'botPriceWillingUnitsAt',
    'botPriceCheaperAsks',
    'botPriceExitCompetition',
    'botPriceAskGridPrices',
    'botPricePrepareAskGrid',
    'botPriceChooseAsk',
    'botPriceChooseBid',
    'botPriceChooseByValue',
    'botPriceChooseByWeight',
    'botPriceChooseSlots'
]);

const GRID = Object.freeze(Array.from({ length: 19 }, (_, at) => -2 + at * 0.25));
const NEAR_BEST = 0.02;
const PERCEPTION = 0.08;
const RIVALS_SEEN = 20;
const QUOTE_DEPTH = 5;
const EMPTY_F64 = new Float64Array(0);
const strictNum = (v, def = NaN) => (v === undefined ? def : typeof v === 'number' ? v : NaN);

function waitRate({ hourAdena, moneyPrice, gapHorizonHours } = {}) {
    return native().botPriceWaitRate(Number(hourAdena), Number(moneyPrice), Number(gapHorizonHours));
}

function traderOf(persona, economy) {
    const traits = persona?.traits || {}, eco = economy || {};
    return native().botPriceTraderOf(
        Number(eco.hourAdena), Number(eco.moneyPrice), Number(eco.gapHorizonHours),
        Number(traits.commitment ?? 0.5), Number(traits.assertiveness ?? 0.5),
        Number(traits.caution ?? 0.5), Number(persona?.understanding ?? 0.3)
    );
}

const phi = z => native().botPricePhi(Number(z));
const saleUtility = (price, reference, caution) => native().botPriceSaleUtility(Number(price), Number(reference), Number(caution));
const purchaseCost = (price, reference, caution) => native().botPricePurchaseCost(Number(price), Number(reference), Number(caution));

function buyback(selfId) {
    const item = ItemTemplateIndex.find(DataCache.items, Number(selfId));
    return NpcSellRules.npcBuyPrice(Number(item?.template?.price || 0));
}

function saleOutcome({ units, applicableUnits, willingUnits, cheaperUnits, price,
    residualUnitValue = 0, delayHours = 0, discountRate = 0 } = {}) {
    return native().botPriceSaleOutcome(
        strictNum(units), strictNum(applicableUnits), strictNum(willingUnits), strictNum(cheaperUnits),
        strictNum(price), strictNum(residualUnitValue, 0), strictNum(delayHours, 0), strictNum(discountRate, 0)
    );
}

function willingUnitsAt(belief, trader, { price, applicableUnits, landed = price, npcLanded = Infinity, quotedBid = false }) {
    const width = Number(PriceBelief.sigma(belief));
    const effNpc = npcLanded === undefined ? Infinity : typeof npcLanded === 'number' ? npcLanded : NaN;
    return native().botPriceWillingUnitsAt(
        Number(belief.mu), width, Number(trader.assertiveness), Number(price),
        Number(applicableUnits), Number(landed), effNpc, Boolean(quotedBid)
    );
}

function prospectiveExit(state, exit, { board, persona, timestamp = Date.now(), belief = null } = {}) {
    const unsupported = () => { const rest = { ...exit }; delete rest.prospective; return rest; };
    const offer = exit?.offer;
    const ownerId = Number(offer?.ownerId ?? offer?.sourceId), id = Number(offer?.selfId);
    const revision = offer?.revision ?? offer?.expectedRevision;
    if (!(exit?.conditional || offer?.conditional || offer?.custodyPolicy === 1)
        || !board?.records || !Number.isSafeInteger(id) || id <= 0
        || !Number.isSafeInteger(ownerId) || ownerId <= 0 || ownerId === Number(state?.characterId)
        || Number(offer?.enchant || 0) || !Number.isSafeInteger(Number(offer?.count)) || Number(offer.count) <= 0
        || !(Number(offer?.price) > 0) || !Number.isFinite(Number(offer.price))
        || Number(exit.price) !== Number(offer.price) || Number(exit.count) !== Number(offer.count)) return unsupported();
    const line = board.records.get(Number(offer.recordId))?.find(row => Number(row.lineId) === Number(offer.lineId));
    if (!line || line.storeType !== BUY || line.custodyPolicy !== 1 || line.ownerId !== ownerId
        || line.selfId !== id || Number(line.enchant || 0) || line.price !== Number(offer.price)
        || line.count !== Number(offer.count) || line.revision !== revision) return unsupported();
    persona ||= invoke('GameServer/Bot/AI/BotPersona').of(state);
    if (!persona) return unsupported();
    belief ||= PriceBelief.prior(id, { board, characterId: Number(state.characterId), timestamp,
        understanding: Number(persona.understanding ?? 0.3), marketTrades: state.marketTrades || {} });
    if (!belief || !Number.isFinite(belief.mu) || !(PriceBelief.sigma(belief) > 0)) return unsupported();
    const willingUnits = willingUnitsAt(belief, traderOf(persona), { price: line.price, applicableUnits: line.count, quotedBid: true });
    if (!Number.isFinite(willingUnits) || willingUnits < 0) return unsupported();
    return { ...exit, trial: true, repeatable: false, residualUnitValue: buyback(id), prospective: {
        known: true, origin: 'public_bid', authority: { recordId: line.recordId, lineId: line.lineId, revision: line.revision },
        applicableUnits: line.count, willingUnits, observedAt: timestamp } };
}

function productionBids(board, selfId) {
    const rows = board?.list(Number(selfId), BUY).slice(0, QUOTE_DEPTH) || [];
    const backed = board?.backedBids?.(Number(selfId)) || [];
    for (let at = 0; at < Math.min(QUOTE_DEPTH, backed.length); at++) {
        if (!rows.includes(backed[at])) rows.push(backed[at]);
    }
    return rows.sort(compareLines);
}

function packAsks(asks) {
    const n = Math.min(asks.length, QUOTE_DEPTH + 1), flat = new Float64Array(n * 4);
    for (let i = 0; i < n; i++) {
        const line = asks[i];
        flat[i * 4] = Number(line.ownerId ?? line.sourceId); flat[i * 4 + 1] = Number(line.enchant || 0);
        flat[i * 4 + 2] = Number(line.price); flat[i * 4 + 3] = Number(line.count);
    }
    return flat;
}

const cheaperAsks = (asks, { ownerId, price, enchant = 0 }) =>
    native().botPriceCheaperAsks(packAsks(asks), Number(ownerId), Number(price), Number(enchant));

const exitCompetition = (asks, { ownerId, price, enchant = 0, count }) =>
    native().botPriceExitCompetition(packAsks(asks), Number(ownerId), Number(price), Number(enchant), Number(count));

function bidSale(state, offer, { board, persona, timestamp = Date.now(), asks = [], oldUnits = 0, units,
    residualUnitValue, belief = null } = {}) {
    const exit = prospectiveExit(state, { conditional: offer.custodyPolicy === 1, price: offer.price, count: offer.count, offer },
        { board, persona, timestamp, belief });
    const forecast = exit.prospective
        || (!exit.conditional ? { known: true, applicableUnits: offer.count, willingUnits: offer.count } : null);
    if (!forecast?.known) return { status: 'unknown', exit };
    const { cheaperUnits, limit } = exitCompetition(asks, { ownerId: state?.characterId, price: offer.price,
        enchant: Number(offer.enchant || 0), count: forecast.applicableUnits });
    if (limit) return { status: 'limit', exit, forecast, cheaperUnits };
    const input = { applicableUnits: forecast.applicableUnits, willingUnits: forecast.willingUnits, cheaperUnits, price: offer.price,
        residualUnitValue: Number(residualUnitValue ?? exit.residualUnitValue ?? 0) };
    const before = saleOutcome({ ...input, units: oldUnits }), after = saleOutcome({ ...input, units: oldUnits + units });
    if (!before.known || !after.known) return { status: 'unknown', exit, forecast, cheaperUnits };
    return { status: 'ready', exit, forecast, cheaperUnits, before, after,
        gross: after.receipts + after.residualValue - before.receipts - before.residualValue };
}

function marketFor(selfId, { board = null, ownerId = 0, town = null, units = 1, tripCost = null,
    npcOffers = [], timestamp = Date.now(), enchant = 0, demand = null, ownUnits = null,
    jointKnown = true, keepValue = 0 } = {}) {
    const id = Number(selfId);
    const trip = (where) => (tripCost ? Math.min(Number(tripCost(where)) || 0, Number.MAX_SAFE_INTEGER) : 0);
    const rivals = [], source = board ? board.list(id, SELL) : [], observed = source.slice(0, 2 * RIVALS_SEEN);
    let truncated = source.length > observed.length;
    for (const line of observed) {
        if (line.ownerId === Number(ownerId) || Number(line.enchant || 0) !== Number(enchant)) continue;
        if (rivals.length < RIVALS_SEEN) rivals.push({ landed: line.price + trip(line.town), units: line.count,
            origin: 'public_ask', authority: { recordId: line.recordId, lineId: line.lineId, revision: line.revision },
            selfId: id, enchant: Number(enchant), observedAt: timestamp, scope: 'board',
            availability: { from: timestamp, until: timestamp } });
        else truncated = true;
    }
    let npcLanded = Infinity;
    for (const offer of enchant > 0 ? [] : npcOffers || []) {
        if (offer?.price > 0) npcLanded = Math.min(npcLanded, Number(offer.price) + trip(offer.town));
    }
    const supported = Boolean(jointKnown && demand && demand.known !== false && demand.origin && demand.authority
        && Number(demand.selfId ?? id) === id && Number(demand.enchant ?? enchant) === Number(enchant)
        && Number.isFinite(demand.applicableUnits) && demand.applicableUnits >= 0
        && Number.isFinite(demand.availability?.from) && Number.isFinite(demand.availability?.until)
        && demand.availability.from <= timestamp && demand.availability.until >= timestamp);
    const npc = buyback(id);
    return {
        buyback: npc,
        keepValue: Number(keepValue) > npc ? Number(keepValue) : npc,
        known: supported && !truncated,
        applicableUnits: supported ? demand.applicableUnits : NaN,
        delayHours: supported ? Number(demand.delayHours ?? 0) : NaN,
        buyersPerHour: supported && Number.isFinite(demand.arrivalsPerHour) ? demand.arrivalsPerHour : NaN,
        lot: Math.max(1, MarketCounters.itemDeals(id).units || 1),
        units: Math.max(1, Number(ownUnits ?? units) || 1),
        rivals, npcLanded, ownTrip: trip(town),
        sourceRevision: board?.itemRevision(id) ?? null,
        demand: supported ? demand : null,
        truncated
    };
}

function demandAtPrice(belief, market, trader, price) {
    const sources = market.demand?.alternatives || [market.demand || market];
    const result = [];
    for (const source of sources) {
        const row = source.atPrice ? source.atPrice(price) : source;
        if (!row || !Number.isFinite(row.applicableUnits) || row.applicableUnits < 0) continue;
        const conditional = row.conditionalUnits;
        const willingUnits = conditional === undefined
            ? willingUnitsAt(belief, trader, { price, applicableUnits: row.applicableUnits,
                landed: price + market.ownTrip, npcLanded: market.npcLanded })
            : row.backedUnits + willingUnitsAt(belief, trader, { price, applicableUnits: conditional,
                landed: price + market.ownTrip, npcLanded: market.npcLanded, quotedBid: true });
        if (Number.isFinite(willingUnits) && willingUnits >= 0) result.push({ source,
            applicableUnits: row.applicableUnits, willingUnits, delayHours: Number(source.delayHours || 0) });
    }
    return result;
}

function packRivals(rivals) {
    const list = rivals || [], flat = new Float64Array(list.length * 2);
    for (let i = 0; i < list.length; i++) { flat[i * 2] = Number(list[i].landed); flat[i * 2 + 1] = Number(list[i].units); }
    return flat;
}

function packDemandRows(sources, hasAtPrice, mu, width, buybackVal) {
    const out = [];
    const pushRow = (pIdx, sIdx, row, source) => {
        if (!row || typeof row.applicableUnits !== 'number' || !Number.isFinite(row.applicableUnits) || row.applicableUnits < 0) return;
        const cond = row.conditionalUnits;
        out.push(pIdx, sIdx, row.applicableUnits, Number(source.delayHours || 0),
            cond === undefined ? 0 : 1, cond === undefined ? 0 : Number(cond), cond === undefined ? 0 : Number(row.backedUnits));
    };
    if (!hasAtPrice) {
        for (let s = 0; s < sources.length; s++) pushRow(-1, s, sources[s], sources[s]);
        return { demandsFlat: Float64Array.from(out), priceCount: 0 };
    }
    const prices = native().botPriceAskGridPrices(mu, width, buybackVal);
    for (let p = 0; p < prices.length; p++) {
        for (let s = 0; s < sources.length; s++) {
            const src = sources[s];
            pushRow(p, s, src.atPrice ? src.atPrice(prices[p]) : src, src);
        }
    }
    return { demandsFlat: Float64Array.from(out), priceCount: prices.length };
}

function packStandingAt(sources, price) {
    const out = [];
    for (let s = 0; s < sources.length; s++) {
        const src = sources[s], row = src.atPrice ? src.atPrice(price) : src;
        if (!row || typeof row.applicableUnits !== 'number' || !Number.isFinite(row.applicableUnits) || row.applicableUnits < 0) continue;
        const cond = row.conditionalUnits;
        out.push(-1, s, row.applicableUnits, Number(src.delayHours || 0),
            cond === undefined ? 0 : 1, cond === undefined ? 0 : Number(cond), cond === undefined ? 0 : Number(row.backedUnits));
    }
    return Float64Array.from(out);
}

function unpackPackedEntries(packed, sources) {
    const entries = [];
    let at = 0;
    while (at < packed.length) {
        const price = packed[at], rawUtility = packed[at + 1], count = packed[at + 2];
        at += 3;
        const demands = new Array(count);
        for (let i = 0; i < count; i++, at += 6) {
            demands[i] = { source: sources[packed[at]], applicableUnits: packed[at + 1],
                willingUnits: packed[at + 2], delayHours: packed[at + 3], netDemand: packed[at + 4], discount: packed[at + 5] };
        }
        entries.push({ price, rawUtility, demands });
    }
    return entries;
}

function packCustomEntries(entries, baseSources) {
    const resolved = baseSources.slice(), out = [];
    for (const entry of entries || []) {
        out.push(Number(entry.price), Number(entry.rawUtility), entry.demands.length);
        for (const d of entry.demands) {
            let sIdx = resolved.indexOf(d.source);
            if (sIdx < 0) { sIdx = resolved.length; resolved.push(d.source); }
            out.push(sIdx, Number(d.applicableUnits), Number(d.willingUnits),
                Number(d.delayHours), Number(d.netDemand), Number(d.discount));
        }
    }
    return { packed: Float64Array.from(out), sources: resolved };
}

function prepareAskGrid(belief, market, trader) {
    const width = Number(PriceBelief.sigma(belief)), mu = Number(belief.mu), buybackVal = Number(market.buyback);
    const sources = market.demand?.alternatives || [market.demand || market];
    const hasAtPrice = sources.some(s => typeof s?.atPrice === 'function');
    const knownIn = market.known !== false, truncated = Boolean(market.truncated);
    const keepVal = Number(market.keepValue), appUnits = strictNum(market.applicableUnits), delay = strictNum(market.delayHours);
    const wait = Number(trader.wait), npcLanded = market.npcLanded === undefined ? Infinity : typeof market.npcLanded === 'number' ? market.npcLanded : NaN;
    const keepCheck = keepVal > buybackVal ? keepVal : buybackVal;
    const ready = knownIn && Number.isFinite(appUnits) && Number.isFinite(delay) && delay >= 0 && !truncated
        && Number.isFinite(keepCheck) && keepCheck >= 0 && Number.isFinite(wait) && wait >= 0;
    const { demandsFlat, priceCount } = ready ? packDemandRows(sources, hasAtPrice, mu, width, buybackVal) : { demandsFlat: EMPTY_F64, priceCount: 0 };
    const res = native().botPricePrepareAskGrid(
        mu, width, buybackVal, keepVal, Number(market.ownTrip), npcLanded,
        knownIn, appUnits, delay, truncated, Boolean(market.demand?.atPrice || market.demand?.alternatives),
        wait, Number(trader.assertiveness), Number(trader.caution),
        ready ? packRivals(market.rivals) : EMPTY_F64, demandsFlat, priceCount
    );
    let lazyEntries = null, entriesTouched = false;
    const grid = { width: res.width, reference: res.reference, npcValue: res.npcValue, keep: res.keep,
        keepValue: res.keepValue, known: res.known, hasDemandMeta: res.hasDemandMeta };
    Object.defineProperties(grid, {
        entries: {
            enumerable: true, configurable: true,
            get() { entriesTouched = true; return lazyEntries || (lazyEntries = unpackPackedEntries(res.packed, sources)); },
            set(v) { entriesTouched = true; lazyEntries = v; }
        },
        _packed: { value: res.packed },
        _sources: { value: sources },
        _entriesTouched: { get() { return entriesTouched; } }
    });
    return grid;
}

function chooseAsk(belief, market, trader, rollKey, current = 0, askGrid = null) {
    const mu = Number(belief.mu), buybackVal = Number(market.buyback), cur = Number(current);
    const width = askGrid ? Number(askGrid.width) : Number(PriceBelief.sigma(belief));
    const baseSources = askGrid?._sources || (market.demand?.alternatives || [market.demand || market]);
    let resolvedSources = baseSources;
    const hasAtPrice = baseSources.some(s => typeof s?.atPrice === 'function');
    const knownIn = market.known !== false, truncated = Boolean(market.truncated);
    const keepVal = Number(market.keepValue), appUnits = strictNum(market.applicableUnits), delay = strictNum(market.delayHours);
    const wait = Number(trader.wait), unitsNum = strictNum(market.units);
    const validUnits = Number.isSafeInteger(unitsNum) && unitsNum >= 0;
    const keepCheck = keepVal > buybackVal ? keepVal : buybackVal;
    const ready = knownIn && Number.isFinite(appUnits) && Number.isFinite(delay) && delay >= 0 && !truncated
        && Number.isFinite(keepCheck) && keepCheck >= 0 && Number.isFinite(wait) && wait >= 0;
    const npcLanded = market.npcLanded === undefined ? Infinity : typeof market.npcLanded === 'number' ? market.npcLanded : NaN;
    const rivalsFlat = (askGrid || ready) ? packRivals(market.rivals) : EMPTY_F64;
    let demandsFlat = EMPTY_F64, priceCount = 0, packedOpt, metaOpt;
    if (askGrid) {
        if (askGrid._packed && !askGrid._entriesTouched) {
            packedOpt = askGrid._packed;
        } else {
            const custom = packCustomEntries(askGrid.entries, baseSources);
            packedOpt = custom.packed; resolvedSources = custom.sources;
        }
        metaOpt = new Float64Array([width, Number(askGrid.reference), Number(askGrid.npcValue),
            Number(askGrid.keep), Number(askGrid.keepValue), askGrid.known ? 1 : 0, askGrid.hasDemandMeta ? 1 : 0]);
    } else if (ready) {
        ({ demandsFlat, priceCount } = packDemandRows(baseSources, hasAtPrice, mu, width, buybackVal));
    }
    const needLazyStanding = cur > buybackVal && validUnits && (askGrid ? Boolean(askGrid.known) : ready) && hasAtPrice;
    const standingFlat = needLazyStanding
        ? undefined
        : (cur > buybackVal && validUnits && (askGrid ? Boolean(askGrid.known) : ready)
            ? (!askGrid && priceCount === 0 && demandsFlat.length ? demandsFlat : packStandingAt(baseSources, cur))
            : EMPTY_F64);
    const standingFn = needLazyStanding ? () => packStandingAt(baseSources, cur) : undefined;
    const r = native().botPriceChooseAsk(
        mu, width, buybackVal, keepVal, Number(market.ownTrip), npcLanded,
        knownIn, appUnits, delay, truncated,
        Boolean(market.demand?.atPrice || market.demand?.alternatives),
        wait, Number(trader.assertiveness), Number(trader.caution),
        unitsNum, cur, rivalsFlat, demandsFlat, priceCount, standingFlat,
        packedOpt, metaOpt, () => TendencyRoll.roll(...rollKey), standingFn
    );
    const out = { price: r.price, value: r.value, money: r.money, npc: r.npc, npcValue: r.npcValue, known: r.known };
    if (r.sold !== undefined) { out.sold = r.sold; out.residual = r.residual; }
    if (r.sourceIdx !== undefined) {
        const src = resolvedSources[r.sourceIdx] || baseSources[r.sourceIdx];
        out.demandOrigin = src.origin; out.demandRevision = src.authority.revision;
        out.applicableUnits = r.applicableUnits; out.willingUnits = r.willingUnits; out.delayHours = r.delayHours;
    }
    return out;
}

function chooseBid(belief, market, trader, { worth, cap }, rollKey, current = 0) {
    const width = Number(PriceBelief.sigma(belief));
    const effCap = Math.min(cap, market.purchaseCap ?? Infinity);
    return native().botPriceChooseBid(
        Number(belief.mu), width, Number(trader.assertiveness), Number(trader.caution), Number(trader.wait),
        Number(worth), effCap, Number.isFinite(market.purchaseCap), Number(market.units), Number(market.lot),
        Number(market.buyersPerHour), Number(current), () => TendencyRoll.roll(...rollKey)
    ) ?? null;
}

function chooseByValue(options, rollKey) {
    const values = new Float64Array(options.length);
    for (let i = 0; i < options.length; i++) { const v = options[i]?.value; values[i] = typeof v === 'number' ? v : NaN; }
    const idx = native().botPriceChooseByValue(values, TendencyRoll.MIN, () => TendencyRoll.roll(...rollKey));
    return idx !== null && idx !== undefined ? options[idx] : null;
}

function chooseByWeight(options, rollKey) {
    const values = new Float64Array(options.length);
    for (let i = 0; i < options.length; i++) { const v = options[i]?.value; values[i] = typeof v === 'number' ? v : NaN; }
    const idx = native().botPriceChooseByWeight(values, TendencyRoll.MIN, () => TendencyRoll.roll(...rollKey));
    return idx !== null && idx !== undefined ? options[idx] : null;
}

function chooseSlots(candidates, slots, seed) {
    const weights = new Float64Array(candidates.length);
    for (let i = 0; i < candidates.length; i++) weights[i] = Number(candidates[i].slotWeight ?? candidates[i].gain);
    return Array.from(native().botPriceChooseSlots(weights, Number(slots), String(seed)), idx => candidates[idx]);
}

module.exports = { GRID, NEAR_BEST, PERCEPTION, waitRate, traderOf, phi, saleUtility, purchaseCost, marketFor,
    demandAtPrice, saleOutcome, willingUnitsAt, prospectiveExit, QUOTE_DEPTH, productionBids, cheaperAsks,
    exitCompetition, bidSale, prepareAskGrid, chooseAsk, chooseBid, chooseByValue, chooseByWeight, chooseSlots };
