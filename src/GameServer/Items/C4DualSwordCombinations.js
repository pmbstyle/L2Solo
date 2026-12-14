const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader(['itemsDualSwordsCatalog']);

let cachedCatalog = null;
function catalog() {
    if (cachedCatalog) return cachedCatalog;
    const raw = requireItemsAddon().itemsDualSwordsCatalog();
    const STATIONS = {};
    for (const s of raw.stations) {
        STATIONS[s.key] = Object.freeze({
            id: s.id,
            npcId: s.npcId,
            npcName: s.npcName,
            townName: s.townName,
            regionName: s.regionName,
            loc: Object.freeze({ locX: s.locX, locY: s.locY, locZ: s.locZ })
        });
    }
    Object.freeze(STATIONS);
    const COMBINATIONS = Object.freeze(raw.combinations.map((c) => [c.productId, c.leftId, c.rightId, c.stationKey]));
    cachedCatalog = { RECIPE_ID_OFFSET: raw.recipeIdOffset, STATIONS, COMBINATIONS };
    return cachedCatalog;
}

let itemSource = null;
let recipes = [];
let byProductId = new Map();
let byRecipeId = new Map();

function aggregateMaterials(leftId, rightId) {
    const amounts = new Map();
    [leftId, rightId].forEach((selfId) => amounts.set(Number(selfId), Number(amounts.get(Number(selfId)) || 0) + 1));
    return Array.from(amounts, ([selfId, amount]) => ({ selfId, amount }));
}

function loadRecipes() {
    if (itemSource === DataCache.items) return recipes;
    itemSource = DataCache.items;
    const { COMBINATIONS, RECIPE_ID_OFFSET, STATIONS } = catalog();
    const items = ItemTemplateIndex.lastIndex(DataCache.items || [], loadRecipes);
    recipes = COMBINATIONS.flatMap(([productId, leftId, rightId, stationKey]) => {
        const product = items.get(Number(productId));
        const left = items.get(Number(leftId));
        const right = items.get(Number(rightId));
        if (product?.template?.kind !== 'Weapon.Dual'
            || left?.template?.kind !== 'Weapon.Sword'
            || right?.template?.kind !== 'Weapon.Sword') return [];
        return [{
            type: 'blacksmith_exchange',
            kind: 'dual_sword_combine',
            recipeId: RECIPE_ID_OFFSET + Number(productId),
            productId: Number(productId),
            productCount: 1,
            materials: aggregateMaterials(leftId, rightId),
            successRate: 100,
            mpCost: 0,
            station: STATIONS[stationKey]
        }];
    });
    byProductId = new Map(recipes.map((recipe) => [recipe.productId, recipe]));
    byRecipeId = new Map(recipes.map((recipe) => [recipe.recipeId, recipe]));
    return recipes;
}

function resolveByProductId(productId) {
    loadRecipes();
    return byProductId.get(Number(productId)) || null;
}

function resolveByRecipeId(recipeId) {
    loadRecipes();
    return byRecipeId.get(Number(recipeId)) || null;
}

function isCombination(recipe) {
    return recipe?.kind === 'dual_sword_combine';
}

module.exports = {
    get COMBINATIONS() { return catalog().COMBINATIONS; },
    get RECIPE_ID_OFFSET() { return catalog().RECIPE_ID_OFFSET; },
    get STATIONS() { return catalog().STATIONS; },
    isCombination,
    loadRecipes,
    resolveByProductId,
    resolveByRecipeId
};
