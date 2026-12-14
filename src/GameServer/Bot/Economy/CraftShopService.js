'use strict';

const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const DataCache = invoke('GameServer/DataCache');
const BotEconomyPricing = invoke('GameServer/Bot/Economy/BotEconomyPricing');
const { isServiceCrafter, craftLevelFor, canCraft } = require('./CraftEligibility');
const ProgressionCap = invoke('GameServer/Progression/ProgressionCap');
const GameDataCatalogue = require('../../Knowledge/GameDataCatalogue');

const native = require('../../../NativeAddon').createRequiredLoader([
    'botEcoCraftGiranStalls', 'botEcoCraftStations', 'botEcoCraftStationCrafter', 'botEcoCraftStationIndexForSlot',
    'botEcoCraftStationIndexFor', 'botEcoCraftLocationFor', 'botEcoCraftIsStationService', 'botEcoCraftProductPrice',
    'botEcoCraftAvailableRecipes', 'botEcoCraftStationRecipes', 'botEcoCraftPublishedStationRecipes',
    'botEcoCraftProfileFor', 'botEcoCraftListing', 'botEcoCraftUniqueRecipeIds'
]);

const MAX_PUBLIC_RECIPES = 16;
const EMPTY_RECIPES = Object.freeze([]);
const GiranCraftStalls = Object.freeze(native().botEcoCraftGiranStalls().map(loc => Object.freeze(loc)));
const CraftStations = Object.freeze(native().botEcoCraftStations().map(st => Object.freeze({
    ...st, recipeIds: st.recipeIds != null ? Object.freeze(st.recipeIds) : null, loc: Object.freeze(st.loc)
})));
const STATION_CRAFTER = Object.freeze(native().botEcoCraftStationCrafter(78, 78));
let catalog = null;

const optStr = v => (v == null ? undefined : String(v));
const optNum = v => (v == null ? undefined : Number(v));
const toLoc = l => (l ? { locX: Number(l.locX || 0), locY: Number(l.locY || 0), locZ: Number(l.locZ || 0) } : undefined);
function toRecipe(recipe) {
    const p = ItemTemplateIndex.find(DataCache.items, recipe.productId);
    return { recipeId: Number(recipe.recipeId || 0), level: Number(recipe.level || 0), productId: Number(recipe.productId || 0),
        productCount: Number(recipe.productCount || 1), mpCost: Number(recipe.mpCost || 0), successRate: Number(recipe.successRate || 0),
        productPrice: Number(p?.template?.price || 0), productKind: String(p?.template?.kind || ''), productRank: String(p?.etc?.rank || '') };
}
function toState(state = {}) {
    const s = state || {}, shop = s.stats?.craftShop, ws = s.stats?.workshop;
    const hasLearned = s.craftLevel != null || s.stats?.dwarvenCraftLevel != null;
    return {
        characterId: Number(s.characterId || 0), name: String(s.name || ''), accountName: optStr(s.accountName),
        username: optStr(s.username), classId: Number(s.classId || s.stats?.classId || 0), level: Number(s.level || 1),
        craftLevel: optNum(s.craftLevel), dwarvenCraftLevel: optNum(s.stats?.dwarvenCraftLevel),
        treeCraftLevel: hasLearned ? undefined : craftLevelFor(s), generatedIndex: optNum(s.stats?.generatedIndex),
        craftStationId: optStr(s.stats?.craftStationId), currentRegion: optStr(s.currentRegion), loc: toLoc(s.loc),
        customShop: shop ? { title: optStr(shop.title), loc: toLoc(shop.loc),
            entries: Array.isArray(shop.entries) ? shop.entries.map(e => ({ recipeId: Number(e?.recipeId), price: Number(e?.price) })) : undefined } : undefined,
        workshop: ws ? { title: optStr(ws.title), town: optStr(ws.town), loc: toLoc(ws.loc),
            entries: Array.isArray(ws.entries) ? ws.entries.map(e => ({ recipeId: Number(e?.recipeId), price: Number(e?.price || 0),
                firstPrice: Number(e?.firstPrice || 0), earned: Number(e?.earned || 0), fills: Number(e?.fills || 0) })) : undefined } : undefined
    };
}
function recipeCatalog() {
    C4RecipeItems.loadRecipeItems();
    const dwarven = GameDataCatalogue.native().dwarvenRecipesForItems() || EMPTY_RECIPES;
    const items = DataCache.items, itemsLen = Array.isArray(items) ? items.length : -1;
    if (catalog?.dwarven === dwarven && catalog?.items === items && catalog?.itemsLen === itemsLen) return catalog;
    catalog = { dwarven, items, itemsLen, byId: new Map(dwarven.map(r => [Number(r.recipeId), r])),
        nativeRecipes: dwarven.map(toRecipe), byCraftLevel: new Map(), published: null, publishedLevel: null };
    return catalog;
}
function stationCrafter() {
    const { maxLevel, contentCap } = ProgressionCap.validate();
    return native().botEcoCraftStationCrafter(maxLevel, contentCap);
}
const stationForSlot = slot => CraftStations[native().botEcoCraftStationIndexForSlot(Number(slot))];
const stationFor = (state = {}) => CraftStations[native().botEcoCraftStationIndexFor(toState(state))];
const locationFor = characterId => native().botEcoCraftLocationFor(Number(characterId));
const isStationService = (state = {}) => native().botEcoCraftIsStationService(toState(state));
const productPrice = recipe => native().botEcoCraftProductPrice(toRecipe(recipe), BotEconomyPricing.economyRate());

function availableRecipes(state) {
    const level = craftLevelFor(state);
    if (!isServiceCrafter(state) || level <= 0) return [];
    const current = recipeCatalog();
    if (!current.byCraftLevel.has(level)) {
        const ids = native().botEcoCraftAvailableRecipes(toState(state), current.nativeRecipes);
        current.byCraftLevel.set(level, Object.freeze(ids.map(id => current.byId.get(id)).filter(Boolean)));
    }
    return current.byCraftLevel.get(level);
}
function stationRecipes(station, allowedRecipes) {
    const byId = new Map(allowedRecipes.map(r => [Number(r.recipeId), r]));
    const ids = native().botEcoCraftStationRecipes(String(station?.id || ''), String(station?.grade || ''),
        String(station?.category || ''), Array.isArray(station?.recipeIds) ? station.recipeIds.map(Number) : undefined, allowedRecipes.map(toRecipe));
    return ids.map(id => byId.get(id)).filter(Boolean);
}
function publishedStationRecipes() {
    const current = recipeCatalog(), crafter = stationCrafter();
    if (current.published && current.publishedLevel === crafter.level) return current.published;
    const raw = native().botEcoCraftPublishedStationRecipes(toState(crafter), current.nativeRecipes);
    const stationByRecipeId = new Map(raw.map(r => [r.recipeId, CraftStations[r.stationIndex]]));
    current.publishedLevel = crafter.level;
    current.published = Object.freeze({ recipes: Object.freeze(raw.map(r => current.byId.get(r.recipeId)).filter(Boolean)),
        ids: new Set(stationByRecipeId.keys()), stationByRecipeId });
    return current.published;
}
const publishedRecipeIndex = () => new Map(publishedStationRecipes().recipes.map(r => [Number(r.recipeId), r]));
const profileFor = (state = {}) => native().botEcoCraftProfileFor(toState(state), recipeCatalog().nativeRecipes, BotEconomyPricing.economyRate());

function listing(state, book, rivalFees = () => []) {
    const held = state?.stats?.workshop;
    const prior = new Map((held?.entries || []).map(e => [Number(e.recipeId), e]));
    const resolved = (book || []).map(row => C4RecipeItems.resolveByRecipeId(Number(row?.recipeId ?? row)));
    const station = isStationService(state), rivals = [], seen = new Set();
    if (!station && typeof rivalFees === 'function') for (const r of resolved) if (r && !seen.has(r.recipeId)) {
        seen.add(r.recipeId); rivals.push({ recipeId: Number(r.recipeId), fees: (rivalFees(r.recipeId) || []).map(Number) });
    }
    const res = native().botEcoCraftListing(toState(state), resolved.map(r => (r ? toRecipe(r) : undefined)),
        station ? recipeCatalog().nativeRecipes : [], rivals, BotEconomyPricing.economyRate());
    if (res == null) return held;
    return { title: res.title, town: state.currentRegion, loc: state.loc,
        entries: res.entries.map(e => ({ ...prior.get(e.recipeId), recipeId: e.recipeId, price: e.price, firstPrice: e.firstPrice })) };
}
function ensureRecipes(characterId, profile) {
    const entries = (profile?.entries || []).map(e => ({ recipeId: Number(e?.recipeId), price: Number(e?.price || 0) })).filter(e => Number.isSafeInteger(e.recipeId));
    return native().botEcoCraftUniqueRecipeIds(entries).reduce((chain, recipeId) => chain.then(() => invoke('Database').setCharacterRecipe(characterId, recipeId, 'dwarven')), Promise.resolve())
        .then(() => { invoke('GameServer/Bot/Economy/CraftWorkshopService').recipesChanged(characterId); return profile; });
}
module.exports = { productPrice, listing, MAX_PUBLIC_RECIPES, GiranCraftStalls, CraftStations, STATION_CRAFTER,
    stationCrafter, isServiceCrafter, isStationService, craftLevelFor, canCraft, stationForSlot, stationFor,
    locationFor, availableRecipes, stationRecipes, publishedStationRecipes, publishedRecipeIndex, profileFor, ensureRecipes };
