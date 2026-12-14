'use strict';
// Thin JS facade over shared Rust `NativeMerchantCatalog` (`FixedShotOffers` + shared catalog sync).
const Production = require('./ProductionPolicy');
const loadAddon = require('../../../NativeAddon').createRequiredLoader(['NativeMerchantCatalog']);
const CATALOG_SYM = Symbol.for('l2.merchantCatalog');
const EMPTY = Object.freeze([]);
const isUint32 = n => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
const toU32 = v => (v === null || v === undefined || v === '' ? undefined : isUint32(Number(v)) ? Number(v) : undefined);
const toLine = (l, id = toU32(l?.selfId) ?? 0) => ({
    selfId: id, count: l?.count == null ? undefined : Number(l.count), price: l?.price === undefined ? undefined : Number(l.price),
    priceRate: l?.priceRate == null ? undefined : Number(l.priceRate), reserve: l?.reserve === true, npcRate: l?.npcRate === undefined ? undefined : Number(l.npcRate),
    boardMarkup: l?.boardMarkup ? Number(l.boardMarkup) : undefined, buyerRole: l?.buyerRole ? String(l.buyerRole) : undefined,
    buyerClasses: Array.isArray(l?.buyerClasses) ? l.buyerClasses.map(n => toU32(n) ?? 0) : undefined,
    hourlyStock: l?.hourlyStock == null ? undefined : Number(l.hourlyStock), consignment: l?.consignment === true
});
const EMPTY_F64 = new Float64Array(0);
const mapToF64 = m => { const out = []; for (const [k, v] of m) if (v > 0) out.push(k, v); return new Float64Array(out); };
let eng = null, sDis = null, sAd = NaN, sExp = NaN, sSup = NaN, sStores = null, sItems = null, sLen = -1;
let sAKey = '', sAItems = null, sALen = -1, sAExp = null, sAExpLen = -1, sAAd = NaN, sAExpRate = NaN, sAFull = false;
let sReserve = new Set(), cacheVer = -1, cachedAll = null, AnchorMod, DiagMod;
const sAnchors = new Map(), sShotAnchors = new Map(), cachedByItem = new Map(), cachedByTown = new Map();
function syncCatalog({ needAnchors = false, extraAnchorId = undefined } = {}) {
    eng ||= new (loadAddon().NativeMerchantCatalog)();
    const disabled = Production.shotsDisabled();
    if (disabled !== sDis) eng.setShotsDisabled(sDis = disabled);
    const rates = invoke('GameServer/ProgressionRates').profile(), adena = Number(rates?.adena);
    const exp = rates?.exp === undefined ? 1 : Number(rates.exp), sup = Number(invoke('GameServer/Bot/Economy/RateScale').supplyScale());
    if (!Object.is(adena, sAd) || !Object.is(exp, sExp) || !Object.is(sup, sSup)) eng.setRates({ adena, exp, supplyScale: sSup = sup });
    const stores = invoke('GameServer/Bot/MerchantStoreConfigs');
    if (stores !== sStores || !Object.is(adena, sAd) || !Object.is(exp, sExp)) {
        sStores = stores; sAd = adena; sExp = exp;
        const reserve = new Set();
        eng.setStores(Object.entries(stores).filter(([, s]) => s).map(([sourceName, s]) => ({
            sourceName, storeType: Number(s.storeType) || 0, town: s.town ? String(s.town) : undefined,
            locX: Number(s.locX || 0), locY: Number(s.locY || 0), locZ: Number(s.locZ || 0),
            items: (s.items || []).flatMap(l => {
                const id = toU32(l?.selfId);
                if (id === undefined) return [];
                const row = toLine(l, id);
                if (row.reserve && row.npcRate !== undefined && !row.boardMarkup) reserve.add(id);
                return [row];
            })
        })));
        sReserve = reserve;
    }
    const Data = invoke('GameServer/DataCache'), rawItems = Data.items, len = Array.isArray(rawItems) ? rawItems.length : -1;
    if (rawItems !== sItems || len !== sLen) {
        sItems = rawItems; sLen = len;
        eng.setItems((rawItems || []).flatMap(it => { const id = toU32(it?.selfId); return id === undefined ? [] : [{
            selfId: id, name: String(it.template?.name || ''), basePrice: Number(it.template?.price || 0), mass: Number(it.template?.mass || 0),
            kind: String(it.template?.kind || ''), rank: String(it.etc?.rank || ''), slot: toU32(it.etc?.slot) ?? 0 }]; }));
    }
    const expRef = Data.experience, expReady = len > 0 && Array.isArray(expRef) && expRef.length > 0;
    const extra = extraAnchorId === undefined ? undefined : toU32(extraAnchorId), want = Boolean(needAnchors) || sReserve.size > 0 || extra !== undefined;
    if (!want || !expReady) {
        if ((sAFull || sAnchors.size || sShotAnchors.size) && (!expReady || !Object.is(adena, sAAd) || !Object.is(exp, sAExpRate)
            || rawItems !== sAItems || len !== sALen || expRef !== sAExp || expRef.length !== sAExpLen)) {
            sAKey = ''; sAFull = false; sAnchors.clear(); sShotAnchors.clear(); eng.setAnchors(EMPTY_F64, EMPTY_F64);
        }
        return eng;
    }
    const Src = invoke('GameServer/Items/ItemAcquisitionCatalog'), srcRev = typeof Src.revision === 'function' ? Src.revision() : 0;
    const aKey = `${invoke('GameServer/Bot/AI/SpotValueTable').revision()}|${srcRev}|${adena}|${exp}`;
    if (aKey !== sAKey || rawItems !== sAItems || len !== sALen || expRef !== sAExp || expRef.length !== sAExpLen) {
        sAKey = aKey; sAItems = rawItems; sALen = len; sAExp = expRef; sAExpLen = expRef.length; sAAd = adena; sAExpRate = exp;
        sAFull = false; sAnchors.clear(); sShotAnchors.clear();
    }
    const ensure = id => {
        if (sAnchors.has(id)) return false;
        const v = (AnchorMod ||= require('./PriceAnchor')).anchor(id);
        sAnchors.set(id, v > 0 ? v : 0);
        return true;
    };
    if (needAnchors && !sAFull) {
        const Anchor = (AnchorMod ||= require('./PriceAnchor'));
        sShotAnchors.clear();
        for (let i = 0; i < len; i++) {
            const id = toU32(rawItems[i]?.selfId), r = String(rawItems[i]?.etc?.rank || '').toLowerCase();
            if (id !== undefined && (r === 'c' || r === 'b' || r === 'a' || r === 's') && !sAnchors.has(id)) {
                const v = Anchor.anchor(id);
                sAnchors.set(id, v > 0 ? v : 0);
            }
        }
        for (const id of sReserve) ensure(id);
        if (extra !== undefined) ensure(extra);
        for (const id of Production.GRADED_SHOTS) { const v = Anchor.shotAnchor(id); if (v > 0) sShotAnchors.set(id, v); }
        sAFull = true;
        eng.setAnchors(mapToF64(sAnchors), mapToF64(sShotAnchors));
    } else {
        let dirty = false;
        for (const id of sReserve) if (ensure(id)) dirty = true;
        if (extra !== undefined && ensure(extra)) dirty = true;
        if (dirty) eng.setAnchors(mapToF64(sAnchors), sAFull ? mapToF64(sShotAnchors) : EMPTY_F64);
    }
    return eng;
}
const buyerCtx = b => b === undefined ? undefined : { rawClassId: toU32(invoke('GameServer/Bot/AI/BotRoles').classIdOf(b)),
    roleClassId: toU32(invoke('GameServer/Bot/AI/BotRoles').roleClassId(b)), isStationTrader: !!b?.stats?.stationTrader };
const freeze = rows => Object.freeze(rows.map(r => Object.freeze(r)));
const medianOf = id => eng.hasMarkup(id) ? invoke('GameServer/Bot/Economy/MarketCounters').itemPriceEvidence(id).logMedian ?? undefined : undefined;
const syncVer = () => { const v = syncCatalog().version(); if (v !== cacheVer) { cacheVer = v; cachedAll = null; cachedByItem.clear(); cachedByTown.clear(); } return v; };
function offers(selfId = null, buyer = undefined, options = {}) {
    if (syncVer() < 0) return EMPTY;
    const c = Boolean(options?.consignment), ctx = buyerCtx(buyer), id = selfId === null ? null : toU32(selfId);
    if (id === undefined) return EMPTY;
    if (id === null) return ctx === undefined && !c ? (cachedAll ||= freeze(eng.allOffers(undefined, false))) : freeze(eng.allOffers(ctx, c));
    if (ctx === undefined && !c && !eng.hasMarkup(id)) return cachedByItem.get(id) || cachedByItem.set(id, freeze(eng.offers(id, undefined, false, undefined))).get(id);
    return freeze(eng.offers(id, ctx, c, medianOf(id)));
}
const townOffers = (town, buyer = undefined, options = {}) => (!town || syncVer() < 0 ? EMPTY
    : buyer === undefined && !options?.consignment ? (cachedByTown.get(String(town)) || cachedByTown.set(String(town), freeze(eng.townOffers(String(town), undefined, false))).get(String(town)))
        : freeze(eng.townOffers(String(town), buyerCtx(buyer), Boolean(options?.consignment))));
const lowestPrice = selfId => { const id = syncVer() < 0 ? undefined : toU32(selfId); return id === undefined ? Infinity : eng.lowestPrice(id, medianOf(id)); };
function take(selfId, amount, now = Date.now()) {
    const id = toU32(selfId), wanted = Math.max(0, Math.floor(Number(amount) || 0));
    if (id === undefined) return wanted;
    const res = syncCatalog().take(id, wanted, Number(now));
    if (res.refusedDelta > 0 && (DiagMod ||= require('./EconomyDiagnostics')).active()) DiagMod.count('fixed_stock', 'refused', String(id));
    return res.granted;
}
const restore = (selfId, amount, now = Date.now()) => { const id = toU32(selfId); if (id !== undefined) syncCatalog().restore(id, Number(amount), Number(now)); };
const refused = selfId => { const id = toU32(selfId); return id === undefined || !eng ? 0 : eng.refused(id); };
module.exports = { offers, townOffers, lowestPrice, take, restore, refused, version: () => syncVer() };
Object.defineProperty(module.exports, CATALOG_SYM, { value: { sync: syncCatalog, buyerCtx, toU32, toLine } });
