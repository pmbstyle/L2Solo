const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const DataCache = invoke('GameServer/DataCache');
const BotEconomyPricing = invoke('GameServer/Bot/Economy/BotEconomyPricing');
const { isServiceCrafter, craftLevelFor, canCraft } = require('./CraftEligibility');
const ProgressionCap = invoke('GameServer/Progression/ProgressionCap');

const ShopPlaces = invoke('GameServer/Bot/Economy/ShopPlaces');
const GameDataCatalogue = require('../../Knowledge/GameDataCatalogue');

const MAX_PUBLIC_RECIPES = 16;
const EMPTY_RECIPES = Object.freeze([]);
const CRAFT_LOC_Z = ShopPlaces.PLAZAS.Giran.locZ;
const craftLoc = (locX, locY) => Object.freeze({ locX, locY, locZ: CRAFT_LOC_Z });
// The sellable limits of the Giran plaza, inset by its store margin.  Keep
// service crafters on this outer frame: the large central column remains
// completely free for player movement.
const GIRAN_CRAFT_OUTER = Object.freeze(ShopPlaces.stallBounds('Giran'));

function perimeterStalls(bounds, count) {
    const width = bounds.maxX - bounds.minX;
    const height = bounds.maxY - bounds.minY;
    const perimeter = 2 * (width + height);
    return Object.freeze(Array.from({ length: count }, (_, index) => {
        const distance = (perimeter * index) / count;
        if (distance < width) return craftLoc(Math.round(bounds.minX + distance), bounds.minY);
        if (distance < width + height) return craftLoc(bounds.maxX, Math.round(bounds.minY + distance - width));
        if (distance < 2 * width + height) return craftLoc(Math.round(bounds.maxX - (distance - width - height)), bounds.maxY);
        return craftLoc(bounds.minX, Math.round(bounds.maxY - (distance - 2 * width - height)));
    }));
}

const STATION_LAYOUT = [
    ['d', 'heavy', 'D Heavy: Brigandine Set', [79, 263, 266, 268, 271]],
    ['d', 'robe', 'D Robe: Mithril Set', [82, 83, 272]],
    ['d', 'light', 'D Light: Manticore Set', [80, 81, 267]],
    ['d', 'weapons', 'D Grade Weapons'],
    ['d', 'jewelry', 'D Jewelry', [50, 51, 52]],
    ['c', 'heavy', 'C Heavy: Full Plate Set', [124, 303, 305, 307]],
    ['c', 'robe', 'C Robes: Karmian & Divine', [100, 92, 282, 288, 126, 127, 302, 309]],
    ['c', 'light', 'C Light: Plated Leather Set', [104, 105, 283]],
    ['c', 'weapons', 'C Weapons: Top', [246, 247, 248, 249, 250, 252, 313], 'c_weapons_top'],
    ['c', 'jewelry', 'C Jewelry', [59, 63, 261]],
    ['b', 'heavy', 'B Heavy: Blue Wolf & Doom', [386, 390, 406, 410, 422, 392, 408, 412, 428, 384]],
    ['b', 'robe', 'B Robes: Avadon, Blue Wolf & Doom', [372, 374, 376, 426, 398, 402, 400, 404]],
    ['b', 'light', 'B Light: Blue Wolf & Doom', [394, 410, 422, 396, 412, 428]],
    ['b', 'weapons', 'B Weapons: Top', [439, 459, 461, 463, 465, 467, 469, 471, 473]],
    ['b', 'jewelry', 'B Jewelry: Black Ore', [335, 337, 339]],
    ['a', 'heavy', 'A Heavy: Dark Crystal & Tallum', [554, 562, 564, 546, 538, 534, 556, 566, 548, 540]],
    ['a', 'robe', 'A Robes: DC, Tallum, Nightmare, Majestic', [526, 524, 528, 530]],
    ['a', 'light', 'A Light: DC, Tallum, Nightmare, Majestic', [514, 516, 518, 520]],
    ['a', 'weapons', 'A Grade: Core Weapons', [572, 580, 586, 592, 598, 602]],
    ['a', 'jewelry', 'A Jewelry: Phoenix & Majestic', [614, 616, 618, 620, 622, 624]],
    ['a', 'heavy', 'A Heavy: Nightmare & Majestic', [558, 568, 550, 542, 536, 560, 570, 552, 544], 'a_heavy_elite'],
    ['s', 'heavy', 'S Heavy: Imperial Crusader', [653, 655, 657, 659, 661, 663]],
    ['s', 'robe', 'S Robe: Major Arcana', [673, 675, 677, 679]],
    ['s', 'light', 'S Light: Draconic', [665, 667, 669, 671]],
    ['s', 'weapons', 'S Grade: Core Weapons', [627, 629, 631, 633, 637, 639, 641, 643, 645, 775]],
    ['s', 'jewelry', 'S Jewelry: Tateossian', [647, 649, 651]],
    ['resource', 'core', 'Resources: Molds & Alloys', [27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 497]],
    ['resource', 'master', 'Resources: Maestro Components', [474, 475, 476, 477, 607, 608, 609, 610, 611, 612]],
    // Append new services only: generated service slots are persisted, so
    // inserting these before an existing station would repurpose its bot.
    // C has a long progression window.  Publishing only each weapon kind's
    // strongest recipe made a fresh level-40 bot aim at a 6.13m weapon, so
    // the catalogue intentionally mirrors the entry, mid and late tiers.
    ['c', 'weapons', 'C Weapons: Entry', [191, 192, 198, 199, 201, 205], 'c_weapons_entry'],
    ['c', 'weapons', 'C Weapons: Mid', [208, 209, 213, 214, 216, 217, 312], 'c_weapons_mid'],
    ['c', 'weapons', 'C Weapons: Late', [220, 222, 223, 228, 230, 234, 237, 238, 240], 'c_weapons_late'],
    // B needs both entry weapons and physical/caster blunts. Selecting one
    // recipe per weapon kind hid axes behind the most expensive staff.
    ['b', 'weapons', 'B Weapons: Entry', [437, 441, 443, 445, 447, 449, 451, 453, 455, 457], 'b_weapons_entry'],
    // Preserve every existing account slot. These native 100% recipes fill
    // the entry B sets; Avadon robes, circlet, gloves and boots already have services.
    ['b', 'armor', 'B Armor: Zubei Sets', [342, 344, 434, 424, 430, 432, 362, 364, 368, 370], 'b_armor_zubei'],
    ['b', 'armor', 'B Armor: Avadon Heavy & Light', [358, 360, 366, 479], 'b_armor_avadon'],
    ['b', 'jewelry', 'B Jewelry: Adamantite', [329, 331, 333], 'b_jewelry_entry']
];

// Position groups independently from generated account slots.  Existing craft
// accounts retain their slot identity while the visible market can be ordered
// by grade: D, C (including all C weapon tiers), B, A, S, then resources.
const STATION_LOCATION_ORDER = Object.freeze([
    'd_heavy', 'd_robe', 'd_light', 'd_weapons', 'd_jewelry',
    'c_heavy', 'c_robe', 'c_light', 'c_weapons_entry', 'c_weapons_mid', 'c_weapons_late', 'c_weapons_top', 'c_jewelry',
    'b_armor_zubei', 'b_armor_avadon', 'b_heavy', 'b_robe', 'b_light', 'b_weapons_entry', 'b_weapons', 'b_jewelry_entry', 'b_jewelry',
    'a_heavy', 'a_robe', 'a_light', 'a_weapons', 'a_jewelry', 'a_heavy_elite',
    's_heavy', 's_robe', 's_light', 's_weapons', 's_jewelry',
    'resource_core', 'resource_master'
]);
// 35 offers fit on the outer frame at a regular 211-unit interval. If the
// catalogue grows beyond this compact ring, add a second full perimeter around
// the central column rather than filling its interior in partial rows.
const GiranCraftStalls = perimeterStalls(GIRAN_CRAFT_OUTER, STATION_LOCATION_ORDER.length);
const stationLocations = new Map(STATION_LOCATION_ORDER.map((stationId, index) => [stationId, GiranCraftStalls[index]]));

const CraftStations = Object.freeze(STATION_LAYOUT.map(([grade, category, title, recipeIds, stationId], index) => {
    const id = stationId || `${grade}_${category}`;
    return Object.freeze({
        id,
        grade,
        category,
        title,
        recipeIds: recipeIds ? Object.freeze([...recipeIds]) : null,
        loc: Object.freeze({ ...(stationLocations.get(id) || GiranCraftStalls[index]) })
    });
}));

function stationForSlot(slot) {
    const rawSlot = Math.abs(Number(slot) || 0);
    // Generated craft services use a reserved index range.  Keep its first
    // account at the first physical stall instead of rotating it by 10,000.
    const serviceSlot = rawSlot >= 10000 && rawSlot < 10000 + CraftStations.length
        ? rawSlot - 10000
        : rawSlot;
    const index = serviceSlot % CraftStations.length;
    return CraftStations[index];
}

function serviceStationSlot(state = {}) {
    const accountName = String(state.accountName || state.username || '');
    const accountMatch = /^bot_craft_(\d+)$/i.exec(accountName);
    if (accountMatch) return Math.max(0, Number(accountMatch[1]) - 1);

    const generatedIndex = Number(state.stats?.generatedIndex);
    if (generatedIndex >= 10000 && generatedIndex < 10000 + CraftStations.length) {
        return generatedIndex - 10000;
    }
    return null;
}

function stationFor(state = {}) {
    const serviceSlot = serviceStationSlot(state);
    if (serviceSlot !== null) return stationForSlot(serviceSlot);

    const stationId = String(state.stats?.craftStationId || '');
    return CraftStations.find((station) => station.id === stationId)
        || stationForSlot(state.stats?.generatedIndex ?? state.characterId);
}

function portfolioStationFor(state = {}) {
    if (isStationService(state)) {
        return stationFor(state);
    }
    const craftLevel = craftLevelFor(state);
    const grade = craftLevel >= 9 ? 's' : craftLevel >= 7 ? 'a' : craftLevel >= 5 ? 'b' : craftLevel >= 4 ? 'c' : 'd';
    return CraftStations.find((station) => station.grade === grade && station.category === 'heavy') || CraftStations[0];
}

function locationFor(characterId) {
    return { ...stationForSlot(characterId).loc };
}

function productPrice(recipe) {
    const product = ItemTemplateIndex.find(DataCache.items, recipe.productId);
    const value = Number(product?.template?.price || 0) * Math.max(1, Number(recipe.productCount || 1));
    // A manufacture fee must remain a fee, not silently turn a player-supplied
    // recipe into an NPC shop. The cap also keeps malformed item prices from
    // producing unusable C4 dialogs. Fee and bounds follow the server's Adena rate.
    return BotEconomyPricing.scalePrice(Math.max(100, Math.min(1000000, Math.round(value * 0.03) + Number(recipe.mpCost || 0) * 10)));
}

// The Giran station crafters: level-70 Warsmiths, seeded at the content cap.
const STATION_CRAFTER = Object.freeze({ classId: 57, level: 70 });

function stationCrafter() {
    return { classId: STATION_CRAFTER.classId, level: ProgressionCap.clampLevel(STATION_CRAFTER.level) };
}

// Recipes and items are datapack data: the dwarven recipe lists are built once
// per item catalogue, what the Giran stations publish once per item catalogue
// and station crafter level.
let catalog = null;

function recipeCatalog() {
    // This entry point historically loads native recipe scrolls. Public
    // optional catalogue queries themselves remain read-only/non-loading.
    C4RecipeItems.loadRecipeItems();
    const dwarven = GameDataCatalogue.native().dwarvenRecipesForItems() || EMPTY_RECIPES;
    if (catalog?.dwarven === dwarven) return catalog;
    // Eligibility and station publication remain this policy's owned views;
    // the static recipe/product relation belongs to RecipeCatalog.
    catalog = { dwarven, byCraftLevel: new Map(), published: null, publishedLevel: null };
    return catalog;
}

function availableRecipes(state) {
    const craftLevel = craftLevelFor(state);
    if (!isServiceCrafter(state) || craftLevel <= 0) return [];
    const current = recipeCatalog();
    if (!current.byCraftLevel.has(craftLevel)) {
        current.byCraftLevel.set(craftLevel, Object.freeze(
            current.dwarven.filter((recipe) => canCraft(state, recipe))
        ));
    }
    return current.byCraftLevel.get(craftLevel);
}

function compareScores(left, right) {
    for (let index = 0; index < left.length; index++) {
        if (left[index] !== right[index]) return left[index] - right[index];
    }
    return 0;
}

function topWeaponRecipes(grade, allowedRecipes) {
    const bestByKind = new Map();
    allowedRecipes.forEach((recipe) => {
        const product = ItemTemplateIndex.find(DataCache.items, recipe.productId);
        const kind = product?.template?.kind || '';
        if (String(product?.etc?.rank || '').toLowerCase() !== grade || !kind.startsWith('Weapon.')) return;
        const current = bestByKind.get(kind);
        const score = [Number(recipe.level || 0), Number(product?.template?.price || 0), Number(recipe.successRate || 0), Number(recipe.recipeId || 0)];
        const currentScore = current?.score || [];
        if (!current || compareScores(score, currentScore) > 0) {
            bestByKind.set(kind, { recipe, score });
        }
    });
    return [...bestByKind.values()]
        .map((entry) => entry.recipe)
        .sort((a, b) => Number(a.recipeId) - Number(b.recipeId));
}

function stationRecipes(station, allowedRecipes) {
    const allowedById = new Map(allowedRecipes.map((recipe) => [Number(recipe.recipeId), recipe]));
    if (station.recipeIds) {
        return station.recipeIds.map((recipeId) => allowedById.get(Number(recipeId))).filter(Boolean);
    }
    return station.category === 'weapons' ? topWeaponRecipes(station.grade, allowedRecipes) : [];
}

// What the Giran stations publish for a top station crafter: each recipe once,
// with the first station (in station order) that publishes it.
function publishedStationRecipes() {
    const current = recipeCatalog();
    const crafter = stationCrafter();
    if (current.published && current.publishedLevel === crafter.level) return current.published;
    const allowed = availableRecipes(crafter);
    const stationByRecipeId = new Map();
    const recipes = [];
    for (const station of CraftStations) {
        for (const recipe of stationRecipes(station, allowed)) {
            const recipeId = Number(recipe.recipeId);
            if (stationByRecipeId.has(recipeId)) continue;
            stationByRecipeId.set(recipeId, station);
            recipes.push(recipe);
        }
    }
    current.publishedLevel = crafter.level;
    current.published = Object.freeze({
        recipes: Object.freeze(recipes),
        ids: new Set(stationByRecipeId.keys()),
        stationByRecipeId
    });
    return current.published;
}

function generatedEntries(state) {
    const recipes = stationRecipes(portfolioStationFor(state), availableRecipes(state));
    return recipes.slice(0, MAX_PUBLIC_RECIPES).map((recipe) => ({
        recipeId: Number(recipe.recipeId),
        price: productPrice(recipe)
    }));
}

function normalizeEntries(entries, state) {
    const allowed = new Map(availableRecipes(state).map((recipe) => [Number(recipe.recipeId), recipe]));
    const seen = new Set();
    return (Array.isArray(entries) ? entries : []).flatMap((entry) => {
        const recipeId = Number(entry?.recipeId);
        const recipe = allowed.get(recipeId);
        const price = Number(entry?.price);
        if (!recipe || seen.has(recipeId) || !Number.isSafeInteger(price) || price < 0) return [];
        seen.add(recipeId);
        return [{ recipeId, price }];
    }).slice(0, MAX_PUBLIC_RECIPES);
}

// A Giran station crafter: the server's public infrastructure, not an
// ordinary player (its seeded station id, account or reserved slot). An
// ordinary generated bot's index is a timestamp, far above the slot range.
function isStationService(state = {}) {
    return Boolean(state.stats?.craftStationId) || serviceStationSlot(state) !== null;
}

// The caller may add its learned clan recipes. Keys use the current raw rows,
// numeric LAST and Map insertion order, just as the former consumer copy did.
function publishedRecipeIndex() {
    return new Map(publishedStationRecipes().recipes.map(recipe => [Number(recipe.recipeId), recipe]));
}

function profileFor(state = {}) {
    const current = state.stats?.craftShop || {};
    const station = stationFor(state);
    // Public station configuration is owned by the server.  Do not retain a
    // persisted snapshot here: it would prevent a changed catalogue, title or
    // placement from reaching an already-seeded service crafter.
    const preserveCustomShop = !isStationService(state);
    const entries = preserveCustomShop ? normalizeEntries(current.entries, state) : [];
    const published = entries.length ? entries : generatedEntries(state);
    return {
        type: 'dwarven',
        title: String(preserveCustomShop ? current.title || station.title : station.title).slice(0, 52),
        town: 'Giran',
        loc: preserveCustomShop && current.loc ? { ...current.loc } : { ...station.loc },
        stationId: station.id,
        entries: published
    };
}

// A crafter's service listing, the workshop decision's offer (the worker when it takes
// the decision; main at a station's seeding): the recipes of its book (ids or { recipeId })
// it can craft, a station its own list only, at most MAX_PUBLIC_RECIPES. Each fee is the
// market pricing's (MarketPricing.serviceFee over rivalFees(recipeId): every rival's
// listed fee) and a station's its fixed fee; an entry keeps its own fills and earnings.
// The record the bot holds (stats.workshop): the one it holds when nothing moved, none
// when it offers nothing and held none.
function listing(state, book, rivalFees = () => []) {
    const held = state.stats?.workshop, previous = held?.entries || [];
    const prior = new Map(previous.map(entry => [Number(entry.recipeId), entry]));
    const fees = isStationService(state) ? new Map(profileFor(state).entries.map(entry => [Number(entry.recipeId), entry.price])) : null;
    const Pricing = invoke('GameServer/Bot/Economy/MarketPricing');
    const entries = (book || []).map(row => C4RecipeItems.resolveByRecipeId(Number(row?.recipeId ?? row)))
        .filter(recipe => recipe && canCraft(state, recipe) && (!fees || fees.has(Number(recipe.recipeId))))
        .slice(0, MAX_PUBLIC_RECIPES).map(recipe => {
            const entry = prior.get(Number(recipe.recipeId)), fee = fees?.get(Number(recipe.recipeId));
            return { ...entry, recipeId: recipe.recipeId, price: fees ? fee : Pricing.serviceFee(recipe, entry, rivalFees(recipe.recipeId)),
                firstPrice: fees ? fee : productPrice(recipe) };
        });
    if (!entries.length && !previous.length) return held;
    if (entries.length === previous.length && entries.every((entry, i) => Number(entry.recipeId) === Number(previous[i].recipeId)
        && ['price', 'firstPrice', 'earned', 'fills'].every(key => Number(entry[key] || 0) === Number(previous[i][key] || 0)))) return held;
    return { title: `${state.name}'s workshop`, entries, town: state.currentRegion, loc: state.loc };
}

function ensureRecipes(characterId, profile) {
    const recipeIds = [...new Set((profile?.entries || []).map((entry) => Number(entry.recipeId)).filter(Number.isSafeInteger))];
    return recipeIds.reduce((chain, recipeId) => (
        chain.then(() => invoke('Database').setCharacterRecipe(characterId, recipeId, 'dwarven'))
    ), Promise.resolve()).then(() => {
        invoke('GameServer/Bot/Economy/CraftWorkshopService').recipesChanged(characterId);
        return profile;
    });
}

module.exports = {
    productPrice,
    listing,
    MAX_PUBLIC_RECIPES,
    GiranCraftStalls,
    CraftStations,
    STATION_CRAFTER,
    stationCrafter,
    isServiceCrafter,
    isStationService,
    craftLevelFor,
    canCraft,
    stationForSlot,
    stationFor,
    locationFor,
    availableRecipes,
    stationRecipes,
    publishedStationRecipes,
    publishedRecipeIndex,
    profileFor,
    ensureRecipes
};
