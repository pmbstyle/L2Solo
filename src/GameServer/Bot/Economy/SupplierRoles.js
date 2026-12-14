'use strict';
// Thin JS facade over Rust `l2-bot-economy-core::merchant_stock` (SupplierRoles) via `l2-napi`.
const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botEcoSupplierTables', 'botEcoSupplierRoleOf', 'botEcoSupplierSeatTown'
]);
const CATALOG_SYM = Symbol.for('l2.merchantCatalog');
const EMPTY_GRADES = Object.freeze([]);
const isUint32 = n => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;
const toOptU32 = v => (v === null || v === undefined || v === '' ? undefined : isUint32(Number(v)) ? Number(v) : undefined);

const tables = loadAddon().botEcoSupplierTables();
const COST_RATE = tables.costRate;
const ROLES = Object.freeze(Object.fromEntries(tables.roles.map(r => [r.role, Object.freeze({
    classes: r.classes ? Object.freeze(r.classes) : null, share: r.share, gate: r.gate, shots: r.shots, bids: r.bids
})])));
const TRADER_TOWNS = Object.freeze(Object.fromEntries(tables.traderTowns.map(t => [t.town, Object.freeze({
    count: t.count, grades: Object.freeze(t.grades)
})])));
const SEATS = Object.freeze(tables.seats.map(s => Object.freeze({ slot: s.slot, town: s.town })));
const HUB_SHARE = Object.freeze(Object.fromEntries(tables.hubShare.map(h => [h.group, h.share])));
const HUBS = Object.freeze(Object.fromEntries(tables.hubs.map(h => [h.group, h.town])));

let TownArrivals = null, FixedOffersMod = null, CatMod = null, sRecRev = null, sSrcRev = -1;
function syncRecipes(eng) {
    const Src = invoke('GameServer/Items/ItemAcquisitionCatalog'), srcRev = typeof Src.revision === 'function' ? Src.revision() : 0;
    const Rec = invoke('GameServer/Items/C4RecipeItems'), rSrc = Rec.nativeSource();
    if (rSrc.revision !== sRecRev || srcRev !== sSrcRev) {
        sRecRev = rSrc.revision; sSrcRev = srcRev;
        const toR = r => ({ productId: toOptU32(r?.productId) ?? 0, isDwarven: r?.type === 'dwarven', level: Number(r?.level || 0),
            allowed: Boolean(Src.allowsRecipe(r)),
            materialIds: Array.isArray(r?.materials) ? r.materials.flatMap(m => { const id = toOptU32(m?.selfId); return id ? [id] : []; }) : [] });
        eng.setRecipes((CatMod ||= require('../../Knowledge/RecipeCatalog')).recipeItemRows(Rec).map(toR), rSrc.rows.map(toR));
    }
    return eng;
}
const catalog = () => syncRecipes((FixedOffersMod ||= require('./FixedShotOffers'))[CATALOG_SYM].sync());
const isStationTrader = state => !!state?.stats?.stationTrader;
const traderGrades = town => TRADER_TOWNS[town]?.grades || EMPTY_GRADES;

function roleOf(state) {
    if (isStationTrader(state)) return 'trader';
    const classId = invoke('GameServer/Bot/AI/BotRoles').roleClassId(state);
    return loadAddon().botEcoSupplierRoleOf(false, toOptU32(classId)) ?? null;
}

const craftLevel = (state, role) => (role === 'crafter' ? Number(invoke('GameServer/Bot/Economy/CraftEligibility').craftLevelFor(state)) || 0 : 0);

function gradeGroupOf(state) {
    const role = roleOf(state);
    return role ? (catalog().gradeGroupOf(role, Number(state?.level), craftLevel(state, role)) ?? null) : null;
}

function toArrivals(map) {
    const list = [];
    for (const [town, count] of map || []) list.push({ town: String(town), count: Number(count) });
    return list;
}

const seatTown = (group, seat, arrivals, towns) => loadAddon().botEcoSupplierSeatTown(
    String(group), Number(seat), toArrivals(arrivals), Array.from(towns || [], String)) ?? undefined;

function storeTown(state, arrivals = group => (TownArrivals ||= require('./TownArrivals')).arrivals(group)) {
    if (isStationTrader(state)) return null;
    const role = roleOf(state), cl = craftLevel(state, role), eng = role ? catalog() : null;
    const group = eng ? (eng.gradeGroupOf(role, Number(state?.level), cl) ?? null) : null;
    if (!group) return null;
    const list = toArrivals(arrivals(group));
    return eng.storeTownSelect(false, role, Number(state?.level), cl, Number(state?.characterId),
        group === 'd' ? list : [], group === 'c+' ? list : [], invoke('GameServer/Bot/Economy/ShopPlaces').SHOP_TOWNS) ?? null;
}

module.exports = { COST_RATE, ROLES, TRADER_TOWNS, SEATS, HUB_SHARE, HUBS, isStationTrader, roleOf, traderGrades, gradeGroupOf, seatTown, storeTown };
Object.defineProperty(module.exports, CATALOG_SYM, { value: syncRecipes });
