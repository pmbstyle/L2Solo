const Sources = require('../../Items/ItemAcquisitionCatalog');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const NpcShopPriceScale = require('../../World/Generics/NpcShopPriceScale');
const DataCache = invoke('GameServer/DataCache');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const HuntEfficiency = invoke('GameServer/Bot/AI/BotHuntEfficiency');
const SpotValueTable = invoke('GameServer/Bot/AI/SpotValueTable');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const { CRYSTAL_IDS } = invoke('GameServer/Items/C4EnchantRules');

// The first price of an item nobody has traded yet: the hours a
// bot hunts to obtain one times what an hour of bots of that level earns,
// not below the NPC buy-back and not above the NPC price.
//
// Where (design: the best spot with the item): on every ordinary spot where
// a monster drops (or, for the spoiler, spoils) the item, items per hour =
// kills per hour from the spot table x the monster's share of the spot's
// spawns x the expected amount per kill at the server's rate (the author's
// itemDropYield, with the deep-blue rule at the level the table rates the
// spot at). The spot with the most items per hour wins; its level is the
// item's level.
//
// How long: the kills needed there, 1 / (share x amount per kill), at the
// kill rate of the bots of that level, the same bots whose hour prices the
// hour (BotHuntEfficiency.huntIncome). Their hour over their income per kill
// is their kills per hour, so hours x hour = kills needed x their income per
// kill. The table's own kill rate does not enter the hours: it is the bot in
// the author's planned kit, counted per hour of combat and recovery, several
// times the kill rate behind the bots' measured hour, and mixing the two
// would put every common drop at the buy-back.
//
// An item without a hunting source (user 2026-10-05): a crafted one
// costs its materials (each at the NPC price when an NPC sells it, else at
// its own first price) plus the labour, the craft time (its MP over the
// seated MP regeneration of the lowest crafter able to make it) at that
// crafter's hour; a crystal costs the cheapest gear of its grade per crystal
// it breaks into; a no-grade shot the NPC price; anything else the NPC
// buy-back. Every price stays inside the NPC walls. Adena and items without
// a base price have none (null).
let npcShareCache = new WeakMap();
function npcShare(spot, reward) {
    const entries = spot?.npcEntries;
    if (!entries || !entries.length) return 0;
    const rewardId = Number(reward.selfId);
    const name = String(reward.template?.name || '').trim().toLowerCase();
    let byKey = npcShareCache.get(entries);
    if (!byKey || byKey.length !== entries.length) {
        byKey = { length: entries.length, map: new Map() };
        npcShareCache.set(entries, byKey);
    }
    const cacheKey = `${rewardId}\0${name}`;
    const cached = byKey.map.get(cacheKey);
    if (cached !== undefined) return cached;
    let total = 0;
    let matched = 0;
    for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        const count = Math.max(1, Number(entry.count || 1));
        total += count;
        if (Number(entry.selfId) === rewardId || String(entry.name || '').trim().toLowerCase() === name) matched += count;
    }
    const result = total > 0 ? matched / total : 0;
    if (byKey.map.size < 256) byKey.map.set(cacheKey, result);
    return result;
}

// Kills per hour of the roles able to hunt the spot alone, each at the
// level the table rates the spot at for it, and the mean of those levels.
const MAX_HUNT_CACHE = 4096;
let huntCache = { table: null, roles: null, drop: new Map(), spoil: new Map() };
function huntFor(spotId, spoil) {
    const table = SpotValueTable.revision();
    const allRoles = SpotValueTable.roles();
    if (huntCache.table !== table || huntCache.roles !== allRoles) {
        huntCache = { table, roles: allRoles, drop: new Map(), spoil: new Map() };
    }
    const map = spoil ? huntCache.spoil : huntCache.drop;
    if (map.has(spotId)) return map.get(spotId);
    const roles = spoil ? ['spoiler'] : allRoles;
    let kills = 0;
    let levels = 0;
    let count = 0;
    for (let i = 0; i < roles.length; i++) {
        const role = roles[i];
        const level = SpotValueTable.referenceLevel(spotId, role, true);
        const perHour = level === null ? null : SpotValueTable.kills(spotId, role, level, true);
        if (!perHour) continue;
        kills += perHour;
        levels += level;
        count += 1;
    }
    const value = count ? { kills: kills / count, level: Math.round(levels / count) } : null;
    if (map.size >= MAX_HUNT_CACHE) map.delete(map.keys().next().value);
    map.set(spotId, value);
    return value;
}

// Base table-only hunt income for `{ level, stats: {} }`: depends only on the
// spot table revision, progression rates, shot eligibility, and current
// consumable prices (never on wall/virtual timestamp since there are no samples).
const MAX_BASE_INCOME_CACHE = 512;
let baseIncomeCache = { table: null, rates: null, map: new Map() };
function baseHuntIncome(level, timestamp) {
    const table = SpotValueTable.revision();
    const rates = ProgressionRates.profile();
    if (baseIncomeCache.table !== table || baseIncomeCache.rates !== rates) {
        baseIncomeCache = { table, rates, map: new Map() };
    }
    const probe = { level, stats: {} };
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const shots = Shots.shotRows(Shots.planForState(probe));
    const costs = HuntEfficiency.consumablePrices(probe);
    const shotKey = shots === 2 ? 2 : shots ? 1 : 0;
    const key = `${level}:${shotKey}:${costs.shots}:${costs.potions}`;
    const cached = baseIncomeCache.map.get(key);
    if (cached !== undefined) return cached;
    const hour = HuntEfficiency.huntIncome(probe, timestamp);
    if (baseIncomeCache.map.size >= MAX_BASE_INCOME_CACHE) {
        baseIncomeCache.map.delete(baseIncomeCache.map.keys().next().value);
    }
    baseIncomeCache.map.set(key, hour);
    return hour;
}

function dropPrice(id, item, spots, timestamp) {
    let best = null;
    for (const source of GearAcquisitionPlanner.sourceIndexFor(spots).get(id) || []) {
        if (source.spot?.raidBoss === true) continue;
        const share = npcShare(source.spot, source.reward);
        if (!(share > 0)) continue;
        const where = huntFor(source.spot.id, source.kind === 'spoil');
        if (!where) continue;
        const { expectedYield } = GearAcquisitionPlanner.itemDropYield(source.reward, id, source.kind,
            { npcLevel: source.npcLevel, killerLevel: where.level });
        const perKill = share * Number(expectedYield || 0);
        const perHour = where.kills * perKill;
        if (!(perHour > 0) || (best && perHour <= best.perHour)) continue;
        best = { perHour, perKill, level: where.level, spotId: source.spot.id, npcId: Number(source.reward.selfId), kind: source.kind };
    }
    if (!best) return null;
    const kills = 1 / best.perKill;
    const hour = baseHuntIncome(best.level, timestamp);
    return { price: withinWalls(item, kills * hour.perKill), kills, hours: kills * hour.perKill / hour.perHour,
        spotId: best.spotId, npcId: best.npcId, kind: best.kind, level: best.level, hourSource: hour.source, source: 'drop' };
}

// `made`: the price comes from making the item (a crafted one, a crystal), not
// from hunting it. The floor is the NPC buy-back for every item. The ceiling
// is the NPC shop price, and a made item has it only where an NPC sells it: the
// NPC is then the buyer's other source. A D+ shot or a crystal that no NPC
// sells has no ceiling (user 2026-10-07: the market balances it); with
// the ceiling at the NPC price scaled by the rate, a D shot was clamped to 20
// while its cost is 58. A hunted item keeps the ceiling.
function withinWalls(item, price, { made = false } = {}) {
    const base = Number(item.template?.price || 0);
    if (base > 0) {
        const floor = NpcSellRules.npcBuyPrice(base);
        const open = made && !Number.isFinite(invoke('GameServer/Bot/Economy/BotMarketPricing').npcPrice({ selfId: item.selfId }));
        const ceiling = open ? Infinity : NpcShopPriceScale.price(base, ProgressionRates.profile().multiplier);
        price = Math.min(ceiling, Math.max(floor, price));
    }
    return Math.max(1, Math.round(price));
}

// The lowest crafter level with each craft level (the dwarf lines: Dwarven
// Fighter, Artisan from 20, Warsmith from 40) and its seated MP per second,
// static tables built once.
let crafterLevels = null;
function crafterLevel(craftLevel) {
    if (!crafterLevels) {
        const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
        crafterLevels = new Map();
        for (let level = 1; level <= 80; level++) {
            const found = CraftShopService.craftLevelFor({ classId: crafterClass(level), level });
            if (found && !crafterLevels.has(found)) crafterLevels.set(found, level);
        }
    }
    for (let wanted = Math.max(1, Number(craftLevel) || 1); wanted <= 10; wanted++) {
        if (crafterLevels.has(wanted)) return crafterLevels.get(wanted);
    }
    return null;
}
function crafterClass(level) {
    return level >= 40 ? 57 : level >= 20 ? 56 : 53;
}
const mpPerSecond = new Map();
function seatedMpPerSecond(level) {
    if (!mpPerSecond.has(level)) {
        const ms = invoke('GameServer/Bot/Population/ColdRest').estimateRestMs(
            { level, stats: { classId: crafterClass(level) } },
            { hp: 1000, maxHp: 1000, mp: 0, maxMp: 10000 }, { requireMana: true });
        mpPerSecond.set(level, 10000 / Math.max(1, ms / 1000));
    }
    return mpPerSecond.get(level);
}

const MAX_CRAFT_DEPTH = 5;
function craftPrice(id, item, options, depth) {
    const recipe = C4RecipeItems.resolveByProductId(id);
    if (!Sources.allowsRecipe(recipe)) return null;
    if (depth >= MAX_CRAFT_DEPTH) {
        // Cut short: what is priced from here is no full price to keep.
        options.cut = true;
        return null;
    }
    const BotMarketPricing = invoke('GameServer/Bot/Economy/BotMarketPricing');
    let materials = 0;
    for (const material of recipe.materials || []) {
        const npc = BotMarketPricing.npcPrice({ selfId: material.selfId });
        const unit = Number.isFinite(npc) ? npc : cachedFirstPrice(material.selfId, options, depth + 1);
        if (!(unit > 0)) return null;
        materials += unit * Number(material.amount || 0);
    }
    const level = crafterLevel(recipe.level);
    if (!level) return null;
    const seconds = Number(recipe.mpCost || 0) / seatedMpPerSecond(level);
    const hour = baseHuntIncome(level, options.timestamp);
    const labour = seconds / 3600 * hour.perHour;
    const count = Math.max(1, Number(recipe.productCount || 1));
    return { price: withinWalls(item, (materials + labour) / count, { made: true }), materials: materials / count, labour: labour / count,
        crafterLevel: level, source: 'craft' };
}

// The gear that breaks into each crystal, with its crystal count: crystal
// selfId -> [{ gear, crystals }], static data built once.
let gearByCrystal = null;
let crystalRevision = -1;
function crystalSources(id) {
    const revision = Sources.revision();
    if (!gearByCrystal || crystalRevision !== revision) {
        crystalRevision = revision;
        gearByCrystal = new Map();
        for (const { gear, crystals, rank } of require('../../Knowledge/CrystalCatalog').facts(DataCache.items)) {
            const crystalId = CRYSTAL_IDS[rank.toUpperCase()];
            if (!Sources.hasSource(gear.selfId) || !(crystals > 0) || !crystalId) continue;
            if (!gearByCrystal.has(crystalId)) gearByCrystal.set(crystalId, []);
            gearByCrystal.get(crystalId).push({ gear, crystals });
        }
    }
    return gearByCrystal.get(id) || null;
}

function crystalPrice(id, item, options) {
    const sources = crystalSources(id);
    if (!sources) return null;
    let best = null;
    for (const { gear, crystals } of sources) {
        const drop = dropPrice(Number(gear.selfId), gear, options.spots, options.timestamp);
        if (!drop) continue;
        const unit = drop.price / crystals;
        if (!best || unit < best.unit) best = { unit, gearId: Number(gear.selfId) };
    }
    return best ? { price: withinWalls(item, best.unit, { made: true }), gearId: best.gearId, source: 'crystal' } : null;
}

// A shot of no grade, by the one item classifier (MarketCounters.counterOf).
function noGradeShotPrice(item) {
    if (invoke('GameServer/Bot/Economy/MarketCounters').counterOf(item.selfId) !== 'shot none') return null;
    const npc = invoke('GameServer/Bot/Economy/BotMarketPricing').npcPrice(item);
    return Number.isFinite(npc) ? { price: Math.max(1, Math.round(npc)), source: 'npc' } : null;
}

function priceOf(id, options, depth) {
    const item = ItemTemplateIndex.find(DataCache.items, id);
    if (!Sources.hasSource(id) || !item || id === 57 || !(Number(item.template?.price) > 0)) return null;
    return dropPrice(id, item, options.spots, options.timestamp)
        || craftPrice(id, item, options, depth)
        || crystalPrice(id, item, options)
        || noGradeShotPrice({ ...item, selfId: id })
        || { price: NpcSellRules.npcBuyPrice(Number(item.template.price)), source: 'buyback' };
}

function firstPrice(itemId, { spots = [], timestamp = Date.now() } = {}) {
    return priceOf(Number(itemId), { spots, timestamp }, 0);
}

// The first price for the market's readers (PriceBelief) and of a recipe's
// materials, kept until one of its inputs is loaded again. Its inputs are game
// data, each read here by its revision: the acquisition catalogue (Sources),
// the spot table with its spot catalogue and rates (SpotValueTable.revision),
// the spot list's source index, the NPC price table (npcPriceRows, the same
// rows the workers get) and the rate profile. The hour it prices is the base
// hunting income (huntIncome with no samples: a function of those tables
// alone, not of the clock). A price whose recipe chain was cut at
// MAX_CRAFT_DEPTH deep inside another item's materials is kept apart by its
// depth: the item's own price, asked at the top, prices its whole chain.
const cache = new Map();
const cutCache = new Map();
let held = { sources: null, table: null, index: null, npcRows: null, rates: null };
function dropMovedInputs(spots) {
    const sources = Sources.revision(), table = SpotValueTable.revision();
    const index = GearAcquisitionPlanner.sourceIndexFor(spots);
    const npcRows = invoke('GameServer/Bot/Economy/BotMarketPricing').npcPriceRows(), rates = ProgressionRates.profile();
    if (held.sources === sources && held.table === table && held.index === index && held.npcRows === npcRows
        && held.rates === rates) return;
    held = { sources, table, index, npcRows, rates };
    cache.clear();
    cutCache.clear();
}
function cachedFirstPrice(itemId, options = {}, depth = 0) {
    const id = Number(itemId);
    const spots = options.spots || [];
    if (depth === 0) dropMovedInputs(spots);
    // priceOf admits the source; an item without one is kept as a null price.
    const kept = cache.get(id) || (depth > 0 ? cutCache.get(id * 8 + depth) : undefined);
    if (kept) {
        if (kept.cut) options.cut = true;
        return kept.value;
    }
    const own = { spots, timestamp: Number(options.timestamp || Date.now()), cut: false };
    const value = priceOf(id, own, depth)?.price ?? null;
    if (own.cut) options.cut = true;
    if (own.cut && depth > 0) cutCache.set(id * 8 + depth, { value, cut: true });
    else cache.set(id, { value, cut: own.cut });
    return value;
}

module.exports = {
    firstPrice,
    cachedFirstPrice,
    resetCache() {
        cache.clear();
        cutCache.clear();
        npcShareCache = new WeakMap();
        huntCache = { table: null, roles: null, drop: new Map(), spoil: new Map() };
        baseIncomeCache = { table: null, rates: null, map: new Map() };
    }
};
