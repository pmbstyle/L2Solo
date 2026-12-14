'use strict';
// Thin JS facade over Rust `l2-bot-economy-core::merchant_stock` (CrafterStock) via `l2-napi`.
const Diagnostics = require('./EconomyDiagnostics');
const { carryRoom } = require('./TownShotLoad');
const SupplierRoles = require('./SupplierRoles');
const { ROLES, roleOf, isStationTrader } = SupplierRoles;
const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botEcoCrafterIsCrafter', 'botEcoCrafterOwed', 'botEcoCrafterConsignPatch', 'botEcoCrafterSettlement'
]);
const CATALOG_SYM = Symbol.for('l2.merchantCatalog');
const CRAFTER_CLASSES = ROLES.crafter.classes;
const PIECES_PER_HOUR = 6, STOCK_HOURS = 2, OWED_PIECES = 12, OWED_MONEY = 60000000;
const SHOT_STOCK_UNITS = 20000, MATERIAL_BID_RATE = 1.2, MATERIAL_BID_UNITS = 300;
let FixedMod = null, StaticMod = null, gearSlotItems = null, gearSlotLen = -1, gearSlotCache = new Map();
let townOffersKey = null, townOffersCache = new Map();

const bridge = () => (FixedMod ||= require('./FixedShotOffers'))[CATALOG_SYM];
const toU32 = v => bridge().toU32(v);
const sync = (needAnchors = false) => SupplierRoles[CATALOG_SYM](bridge().sync({ needAnchors }));
const roleClass = state => toU32(invoke('GameServer/Bot/AI/BotRoles').roleClassId(state));
const isCrafter = state => loadAddon().botEcoCrafterIsCrafter(roleClass(state));
const askCeiling = selfId => { const id = toU32(selfId); return id === undefined ? 0 : sync(true).askCeiling(id); };
const shotCeiling = selfId => { const id = toU32(selfId); return id === undefined ? Infinity : sync(true).shotCeiling(id); };

function allowance(state, grade, now) {
    const held = state?.stats?.gnomeAllowance?.[grade];
    return sync().allowance(roleOf(state) ?? undefined,
        held ? { pieces: Number(held.pieces || 0), at: Number(held.at || 0) } : undefined, Number(now));
}

function gearSlot(selfId) {
    const eng = sync(), items = invoke('GameServer/DataCache').items, len = Array.isArray(items) ? items.length : -1;
    if (gearSlotItems !== items || gearSlotLen !== len) { gearSlotItems = items; gearSlotLen = len; gearSlotCache = new Map(); }
    const id = toU32(selfId);
    if (id === undefined) return null;
    let hit = gearSlotCache.get(id);
    if (hit !== undefined) return hit;
    const slot = eng.gearSlot(id);
    hit = slot ? Object.freeze({ grade: slot.grade, group: slot.group, gradeGroup: slot.gradeGroup }) : null;
    gearSlotCache.set(id, hit);
    return hit;
}

function townOffers(state) {
    const role = roleOf(state);
    if (!role) return [];
    const eng = sync(true), key = `${eng.version()}:${eng.anchorsRev()}:${eng.recipesRev()}`;
    if (townOffersKey !== key) { townOffersCache = new Map(); townOffersKey = key; }
    const classId = roleClass(state) ?? 0, region = String(state.currentRegion || '');
    const cacheKey = `${role}:${classId}:${region}`;
    let hit = townOffersCache.get(cacheKey);
    if (hit !== undefined) return hit;
    hit = Object.freeze(eng.crafterTownOffers(role, region, bridge().buyerCtx(state)).map(o => Object.freeze(o)));
    townOffersCache.set(cacheKey, hit);
    return hit;
}

const consignOffer = (state, selfId, unitPrice) => townOffers(state).find(o => o.selfId === Number(selfId) && o.price === Number(unitPrice)) || null;

function packStock(state) {
    const entries = Object.entries(state?.stats?.gnomeStock || {}), out = new Float64Array(entries.length * 4);
    let n = 0;
    for (const [k, r] of entries) {
        const id = toU32(k);
        if (id !== undefined && r) { out[n++] = id; out[n++] = Number(r.cost || 0); out[n++] = Number(r.ceiling || 0); out[n++] = Number(r.owed || 0); }
    }
    return n === out.length ? out : out.subarray(0, n);
}

const packIds = (ids, fn) => {
    const out = new Float64Array(ids.length * 2);
    for (let i = 0; i < ids.length; i++) { out[i * 2] = ids[i]; out[i * 2 + 1] = Number(fn(ids[i]) || 0); }
    return out;
};

const owed = state => loadAddon().botEcoCrafterOwed(packStock(state));

function consignPatch(state, offer, units) {
    const id = Number(offer.selfId), prev = state?.stats?.gnomeStock?.[id]?.owed;
    return { gnomeStock: { [id]: loadAddon().botEcoCrafterConsignPatch(prev === undefined ? undefined : Number(prev),
        Number(offer.price), Number(offer.ceiling), Number(units)) } };
}

function settlement(state, heldFor = () => 0) {
    const stock = packStock(state), ids = [];
    for (let i = 0; i < stock.length; i += 4) ids.push(stock[i]);
    return loadAddon().botEcoCrafterSettlement(Math.max(0, Number(state?.adena || 0)), stock, packIds(ids, heldFor));
}

function townSupply(board, town, ownerId) {
    const SELL = 1, own = Number(ownerId), units = new Map(), shown = new Set();
    if (board?.itemIds) {
        for (const selfId of board.itemIds(SELL, town)) {
            const slot = gearSlot(selfId);
            if (slot && (board.lines?.(selfId, SELL, town) || []).some(l => l.ownerId !== own)) shown.add(slot.group).add(slot.gradeGroup);
        }
    }
    const listedFor = (selfId) => {
        const id = Number(selfId);
        let count = units.get(id);
        if (count === undefined) {
            count = 0;
            for (const line of board?.lines?.(id, SELL, town) || []) if (line.ownerId !== own) count += Number(line.count || 0);
            units.set(id, count);
        }
        return count;
    };
    return { listedFor, shown };
}

function restock(state, { offers = [], demandFor = () => 0, heldFor = () => 0, parkedFor = () => 0,
    listedFor = () => 0, shown = new Set(), now = Date.now() } = {}) {
    const role = roleOf(state);
    if (!role) return { rows: [], allowance: null };
    const eng = sync(true), gearIds = [], shotIds = [], gearSeen = new Set(), shotSeen = new Set(), coreOffers = [];
    for (const o of offers) {
        const id = toU32(o?.selfId);
        if (id === undefined) continue;
        coreOffers.push({ selfId: id, price: Number(o.price), ceiling: Number(o.ceiling),
            recipeLevel: Number(o.recipeLevel || 0), grade: o.grade ? String(o.grade) : undefined, group: String(o.group || '') });
        if (o.group === 'Shot') { if (!shotSeen.has(id)) { shotSeen.add(id); shotIds.push(id); } }
        else if (!gearSeen.has(id)) { gearSeen.add(id); gearIds.push(id); }
    }
    const craftLevel = role === 'crafter' ? Number(invoke('GameServer/Bot/Economy/CraftEligibility').craftLevelFor(state)) || 0 : 0;
    const actor = {
        role, level: Number(state?.level ?? 1), craftLevel,
        carryRoom: ROLES[role].shots ? Math.max(0, carryRoom(state)) : Infinity,
        gnomeAllowance: Object.entries(state?.stats?.gnomeAllowance || {}).map(([grade, v]) => ({
            grade, pieces: Number(v?.pieces || 0), at: Number(v?.at || 0) })),
        gnomeStockFlat: packStock(state)
    };
    const res = eng.restock(actor, coreOffers, packIds(gearIds, demandFor),
        packIds([...gearIds, ...shotIds], heldFor), packIds(shotIds, parkedFor),
        packIds(gearIds, listedFor), [...shown], Number(now));
    if ((res.owedLimitPiecesHits > 0 || res.owedLimitMoneyHits > 0) && Diagnostics.active()) {
        for (let i = 0; i < res.owedLimitPiecesHits; i++) Diagnostics.count('crafter_stock', 'owed_limit', 'pieces');
        for (let i = 0; i < res.owedLimitMoneyHits; i++) Diagnostics.count('crafter_stock', 'owed_limit', 'money');
    }
    const allowanceOut = res.allowance ? { ...(state.stats?.gnomeAllowance || {}) } : null;
    if (allowanceOut) for (const a of res.allowance) allowanceOut[a.grade] = { pieces: a.pieces, at: a.at };
    return { rows: res.rows, allowance: allowanceOut };
}

function materialBids(state, { board = null, timestamp = Date.now() } = {}) {
    const role = roleOf(state);
    if (!ROLES[role]?.bids) return [];
    const level = Number(invoke('GameServer/Bot/Economy/CraftEligibility').craftLevelFor(state)) || 0;
    if (!(level > 0)) return [];
    const eng = (StaticMod ||= require('./StaticMerchantPricing'))[CATALOG_SYM]();
    SupplierRoles[CATALOG_SYM](eng);
    const stocked = state?.stats?.gnomeStock || {}, Demand = require('./MarketDemand');
    const demanded = eng.bidRecipeProductIds(level).filter(pid => !(Number(stocked[pid]?.cost) > 0) && Demand.towns(pid, board, timestamp).length);
    const invEntries = Object.entries(state?.inventory || {}), inv = new Float64Array(invEntries.length * 2);
    let n = 0;
    for (const [k, r] of invEntries) { const id = toU32(k); if (id !== undefined) { inv[n++] = id; inv[n++] = Number(r?.amount || 0); } }
    return eng.materialBids(role, level, Number(state?.characterId), packStock(state), demanded, n === inv.length ? inv : inv.subarray(0, n));
}

module.exports = { isCrafter, carryRoom, isStationTrader, roleOf, askCeiling, allowance, gearSlot, townOffers, townSupply, shotCeiling, consignOffer, restock, owed, consignPatch, settlement, materialBids, CRAFTER_CLASSES, PIECES_PER_HOUR, STOCK_HOURS,
    OWED_PIECES, OWED_MONEY, SHOT_STOCK_UNITS, MATERIAL_BID_RATE, MATERIAL_BID_UNITS };
