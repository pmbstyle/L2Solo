'use strict';
// Thin JS facade over shared Rust `NativeMerchantCatalog` (`StaticMerchantPricing`) + live-actor board quote tail.
const { isMainThread } = require('node:worker_threads');
const OfferQuery = require('./OfferQuery');
const production = require('./ProductionPolicy');
const FixedShotOffers = require('./FixedShotOffers');
const BotMarketPricing = invoke('GameServer/Bot/Economy/BotMarketPricing');
const { SELL, BUY } = require('../../AfkTrade/BoardIndex');

const CATALOG_SYM = Symbol.for('l2.merchantCatalog');
const BUYBACK_RATIO = 0.9;
const EMPTY_SELLERS = Object.freeze([]);
let boardSource = null, MarketCountersMod = null, sellersVer = -1, syncedNpc = null;
const sellersCache = new Map();

const bridge = () => FixedShotOffers[CATALOG_SYM];
const toU32 = v => bridge().toU32(v);
const toLine = l => bridge().toLine(l);
function sync(opts) {
    const eng = bridge().sync(opts), npcRows = BotMarketPricing.npcPriceRows();
    if (npcRows !== syncedNpc) {
        syncedNpc = npcRows;
        const flat = new Float64Array(npcRows.length * 2);
        for (let i = 0; i < npcRows.length; i++) { flat[i * 2] = npcRows[i].selfId; flat[i * 2 + 1] = npcRows[i].price; }
        eng.setNpcPrices(flat);
    }
    return eng;
}

const reserveAnchorId = l => (l?.price === undefined && l?.reserve === true && l?.npcRate !== undefined && !l?.boardMarkup ? toU32(l.selfId) : undefined);
const lineOpts = (isBuy, l) => (isBuy ? { needAnchors: production.GRADED_SHOTS.has(toU32(l?.selfId)) } : { extraAnchorId: reserveAnchorId(l) });
const configuredPrice = line => sync({ extraAnchorId: reserveAnchorId(line) }).configuredPrice(toLine(line));
const buyLinePrice = line => sync(lineOpts(true, line)).botPriceFor(BUY, toLine(line));
const buyCeiling = selfId => { const id = toU32(selfId); return id === undefined ? Infinity : sync({ needAnchors: production.GRADED_SHOTS.has(id) }).buyCeiling(id); };
const botPriceFor = (store, line) => { const t = Number(store?.storeType) || 0; return sync(lineOpts(t === BUY, line)).botPriceFor(t, toLine(line)); };
const botNpcListPrice = selfId => { const id = toU32(selfId); return id === undefined ? Infinity : sync().botNpcListPrice(id); };

function cheapestPurchase(selfId, { forBot = false } = {}) {
    const id = toU32(selfId);
    if (id === undefined) return Infinity;
    const isShot = Boolean(forBot) && production.GRADED_SHOTS.has(id);
    let eng = sync({ needAnchors: isShot });
    if (forBot && !isShot && Number.isFinite(eng.lowestPrice(id, undefined))) eng = sync({ extraAnchorId: id });
    const median = forBot && eng.hasMarkup(id)
        ? (MarketCountersMod ||= require('./MarketCounters')).itemPriceEvidence(id).logMedian ?? undefined
        : undefined;
    return eng.cheapestPurchase(id, Boolean(forBot), median);
}

function sellersOf(selfId) {
    const id = toU32(selfId);
    if (id === undefined) return EMPTY_SELLERS;
    const eng = sync(), ver = eng.staticVersion();
    if (ver !== sellersVer) { sellersCache.clear(); sellersVer = ver; }
    return sellersCache.get(id) || sellersCache.set(id, eng.sellersOf(id)).get(id);
}

function botBuyPrice(selfId) {
    const id = toU32(selfId);
    if (id === undefined) return 0;
    const isShot = production.GRADED_SHOTS.has(id);
    let eng = sync({ needAnchors: isShot });
    if (!isShot && Number.isFinite(eng.lowestPrice(id, undefined))) eng = sync({ extraAnchorId: id });
    let ask, logMedian, firstPrice;
    if (isShot) {
        const board = boardSource ? boardSource() : isMainThread ? invoke('GameServer/AfkTrade/AfkTradeService').boardIndex() : null;
        const best = board?.first(id, SELL, {
            enchant: 0,
            accept: row => (row.kind === 'shop' || row.kind === 'sell_ad')
                && Number(row.count) > 0 && Number(row.price) > 0 && Number.isFinite(Number(row.price))
        });
        if (best?.price > 0) ask = Number(best.price);
        if (!ask || !Number.isFinite(eng.shotCeiling(id))) {
            const counters = (MarketCountersMod ||= require('./MarketCounters'));
            const ev = counters.itemPriceEvidence(id);
            if (Number.isFinite(ev.logMedian)) logMedian = ev.logMedian;
            const made = counters.firstPrice(id);
            if (Number.isFinite(made) && made > 0) firstPrice = made;
        }
    } else if (eng.hasMarkup(id)) {
        logMedian = (MarketCountersMod ||= require('./MarketCounters')).itemPriceEvidence(id).logMedian ?? undefined;
    }
    return eng.botBuyPrice(id, ask, logMedian, firstPrice);
}

const validPrice = (line, minimum = 1) => Number.isSafeInteger(Number(line.price)) && Number(line.price) >= minimum;

function buyOffers(selfId, { actor, viewerId = 0, enchant = 0 } = {}) {
    return invoke('GameServer/AfkTrade/AfkTradeService').offers(selfId, BUY, {
        characterId: actor?.fetchId?.() || viewerId, enchant, limit: 5,
        accept: offer => ['shop', 'buy_ad'].includes(offer.recordKind) && validPrice(offer)
            && (!(offer.conditional || offer.store?.conditional) || actor && Math.hypot(
                Number(actor.fetchLocX?.()) - Number(offer.locX),
                Number(actor.fetchLocY?.()) - Number(offer.locY),
                Number(actor.fetchLocZ?.()) - Number(offer.locZ)) <= 200)
    });
}

function buyQuote(store, line, options = {}) {
    const linePrice = buyLinePrice(line), offers = buyOffers(line.selfId, options);
    const price = Math.max(linePrice, ...offers.map(offer => Number(offer.price)));
    const best = offers.filter(offer => Number(offer.price) === price);
    const count = price === linePrice ? Number(line.count ?? 1) : best.reduce((s, o) => s + Number(o.storeItem.count), 0);
    return { price, count: Math.min(Number(line.count ?? 1), count), linePrice, offers: best };
}

function priceFor(store, line, { viewerId = 0, actor = null, enchant = 0 } = {}) {
    const index = invoke('GameServer/AfkTrade/AfkTradeService').boardIndex();
    if (Number(store.storeType) === BUY) {
        if (actor) return buyQuote(store, line, { actor, viewerId, enchant }).price;
        const bid = index.first(line.selfId, BUY, { excludeOwner: Number(viewerId) || 0, accept: c => ['shop', 'buy_ad'].includes(c.kind) && validPrice(c) });
        return Math.max(buyLinePrice(line), Number(bid?.price || 0));
    }
    const price = configuredPrice(line);
    if (Number(store.storeType) !== SELL) return price;
    const ask = OfferQuery.bestSellOffer(index, line.selfId, { accept: offer => ['shop', 'sell_ad'].includes(offer.recordKind) && validPrice(offer, 0) });
    return ask ? Math.max(price, Number(ask.price)) : price;
}

module.exports = {
    BUYBACK_RATIO, botPriceFor, buyCeiling, configuredPrice, buyQuote, cheapestPurchase,
    botPurchasePrice: id => cheapestPurchase(id, { forBot: true }),
    botNpcListPrice, botBuyPrice, priceFor, sellersOf, useBoard: source => { boardSource = source; }
};
Object.defineProperty(module.exports, CATALOG_SYM, { value: sync });
