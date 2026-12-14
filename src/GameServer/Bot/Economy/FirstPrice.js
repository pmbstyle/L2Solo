'use strict';
// Thin JS facade over Rust `NativeFirstPriceEngine` via `l2-napi`.
const Sources = require('../../Items/ItemAcquisitionCatalog');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const HuntEfficiency = invoke('GameServer/Bot/AI/BotHuntEfficiency');
const SpotValueTable = invoke('GameServer/Bot/AI/SpotValueTable');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const loadAddon = require('../../../NativeAddon').createRequiredLoader(['NativeFirstPriceEngine']);

let engine = null, lastNpcRows = null, npcRev = 0, lastRates = null, ratesRev = 0, nextSpotsId = 1, lastSyncKey = null, crafterCache = null;
let lastConsumablesKey = null, consumablesRev = 0;
const spotsIds = new WeakMap(), hourSources = new Map();
const toU32 = v => (Number.isSafeInteger(Number(v)) && Number(v) >= 0 && Number(v) <= 0xffffffff ? Number(v) : 0);

function crafterTables() {
    if (crafterCache) return crafterCache;
    const CraftShop = invoke('GameServer/Bot/Economy/CraftShopService'), ColdRest = invoke('GameServer/Bot/Population/ColdRest');
    const crafterLevels = [], seen = new Set(), crafterMpRates = [];
    for (let lvl = 1; lvl <= 80; lvl++) {
        const classId = lvl >= 40 ? 57 : lvl >= 20 ? 56 : 53, found = CraftShop.craftLevelFor({ classId, level: lvl });
        if (found && !crafterLevels.some(e => e.craftLevel === found)) {
            crafterLevels.push({ craftLevel: found, charLevel: lvl });
            if (!seen.has(lvl)) {
                seen.add(lvl);
                const ms = ColdRest.estimateRestMs({ level: lvl, stats: { classId } }, { hp: 1000, maxHp: 1000, mp: 0, maxMp: 10000 }, { requireMana: true });
                crafterMpRates.push({ charLevel: lvl, mpPerSecond: 10000 / Math.max(1, ms / 1000) });
            }
        }
    }
    return (crafterCache = { crafterLevels, crafterMpRates });
}

const mapGroups = groups => (groups || []).map(g => ({
    overall: Number(g.overall || 0), epic: g.epic === true, hasAdena: (g.items || []).some(it => Number(it.selfId) === 57),
    items: (g.items || []).map(it => ({ selfId: toU32(it.selfId), chance: Number(it.chance || 0), min: Number(it.min || 0), max: Number(it.max || 0) }))
}));

function syncCatalog(inst, spots) {
    const sourcesRev = Sources.revision(), tableRev = SpotValueTable.revision();
    const npcRows = invoke('GameServer/Bot/Economy/BotMarketPricing').npcPriceRows(), rates = ProgressionRates.profile();
    if (npcRows !== lastNpcRows) { lastNpcRows = npcRows; npcRev += 1; }
    if (rates !== lastRates) { lastRates = rates; ratesRev += 1; hourSources.clear(); }
    if (lastSyncKey && lastSyncKey.tableRev !== tableRev) hourSources.clear();
    const spotsRev = !Array.isArray(spots) || !spots.length ? 0 : (spotsIds.get(spots) || (spotsIds.set(spots, nextSpotsId), nextSpotsId++));
    const spotsLen = Array.isArray(spots) ? spots.length : 0;
    const shotsOff = invoke('GameServer/Bot/Economy/ProductionPolicy').shotsDisabled();
    const merchantVer = invoke('GameServer/Bot/Economy/FixedShotOffers').version();
    const lowCosts = HuntEfficiency.consumablePrices({ level: 1, stats: {} });
    const highCosts = HuntEfficiency.consumablePrices({ level: 20, stats: {} });
    const consumablesKey = `${shotsOff ? 1 : 0}:${merchantVer}:${lowCosts.shots}:${lowCosts.potions}:${highCosts.shots}:${highCosts.potions}`;
    if (consumablesKey !== lastConsumablesKey) { lastConsumablesKey = consumablesKey; consumablesRev += 1; hourSources.clear(); }
    const rawItems = DataCache.items, itemsLen = Array.isArray(rawItems) ? rawItems.length : 0;
    const npcs = DataCache.npcs, npcsLen = Array.isArray(npcs) ? npcs.length : 0;
    const rawRewards = DataCache.npcRewards, rewardsLen = Array.isArray(rawRewards) ? rawRewards.length : 0;
    if (lastSyncKey && lastSyncKey.sourcesRev === sourcesRev && lastSyncKey.tableRev === tableRev
        && lastSyncKey.spotsRev === spotsRev && lastSyncKey.spotsLen === spotsLen
        && lastSyncKey.npcRev === npcRev && lastSyncKey.ratesRev === ratesRev
        && lastSyncKey.consumablesRev === consumablesRev
        && lastSyncKey.rawItems === rawItems && lastSyncKey.itemsLen === itemsLen
        && lastSyncKey.npcs === npcs && lastSyncKey.npcsLen === npcsLen
        && lastSyncKey.rawRewards === rawRewards && lastSyncKey.rewardsLen === rewardsLen) return;
    const items = [], recipes = [], npcRewards = [];
    for (let i = 0; i < itemsLen; i++) {
        const it = rawItems[i], selfId = toU32(it?.selfId);
        if (!selfId) continue;
        items.push({
            selfId, basePrice: Number(it.template?.price || 0), hasSource: Boolean(Sources.hasSource(selfId)),
            hasSlot: Boolean(it.etc && it.etc.slot !== undefined), kind: String(it.template?.kind || ''), name: String(it.template?.name || ''),
            crystals: toU32(it.etc?.cristals), crystalRank: it.etc?.rank != null && it.etc.rank !== '' ? String(it.etc.rank) : undefined
        });
        const rec = C4RecipeItems.resolveByProductId(selfId);
        if (rec && Sources.allowsRecipe(rec)) recipes.push({
            recipeId: toU32(rec.recipeId), productId: selfId, productCount: Math.max(1, toU32(rec.productCount) || 1),
            level: toU32(rec.level), mpCost: Number(rec.mpCost || 0), allowed: true,
            materials: (rec.materials || []).map(m => ({ selfId: toU32(m.selfId), amount: Number(m.amount || 0) }))
        });
    }
    for (const rw of rawRewards || []) {
        if (!rw?.rewards?.length && !rw?.spoils?.length) continue;
        const npc = ItemTemplateIndex.find(npcs, rw.selfId);
        npcRewards.push({ selfId: toU32(rw.selfId), name: String(rw.template?.name || ''), npcLevel: Number(npc?.template?.level || 0),
            protectedRaid: BotRaidSafety.isProtectedRaidEntity(npc), drops: mapGroups(rw.rewards), spoils: mapGroups(rw.spoils) });
    }
    const { crafterLevels, crafterMpRates } = crafterTables();
    inst.syncCatalog({
        revisions: { sourcesRev, tableRev, spotsRev, npcRev, ratesRev, consumablesRev },
        rates: { drop: Number(rates.drop), spoil: Number(rates.spoil), adena: Number(rates.adena), epicDrop: Number(rates.epicDrop), shopMultiplier: Number(rates.multiplier) },
        items, recipes, npcRewards, spotRoles: SpotValueTable.roles().map(String), crafterLevels, crafterMpRates,
        spots: (spots || []).map(s => ({ id: String(s.id), raidBoss: s.raidBoss === true, avgLevel: Number(s.avgLevel || 0),
            npcEntries: (s.npcEntries || []).map(e => ({ selfId: toU32(e.selfId), name: String(e.name || ''), count: Number(e.count || 1) })) })),
        npcSellPrices: (npcRows || []).map(r => ({ selfId: toU32(r.selfId), price: Number(r.price) }))
    });
    lastSyncKey = { sourcesRev, tableRev, spotsRev, spotsLen, npcRev, ratesRev, consumablesRev, rawItems, itemsLen, npcs, npcsLen, rawRewards, rewardsLen };
}

function getEngine(spots) { engine ||= new (loadAddon().NativeFirstPriceEngine)(); syncCatalog(engine, spots); return engine; }
function fillNeeds(inst, id, timestamp) {
    const spotIds = inst.missingSpotIds(id);
    if (spotIds.length) {
        const allRoles = SpotValueTable.roles(), roles = allRoles.includes('spoiler') ? allRoles : [...allRoles, 'spoiler'], rows = [];
        for (const spotId of spotIds) for (const role of roles) {
            const level = SpotValueTable.referenceLevel(spotId, role, true);
            const perHour = level === null ? null : SpotValueTable.kills(spotId, role, level, true);
            if (perHour) rows.push({ spotId, role, referenceLevel: toU32(level), killsPerHour: Number(perHour) });
        }
        inst.addSpotKills(spotIds, rows);
    }
    const levels = inst.missingIncomeLevels(id);
    if (levels.length) {
        const Shots = invoke('GameServer/Inventory/ShotStock'), rows = [];
        for (const level of levels) {
            const probe = { level, stats: {} }, shots = Shots.shotRows(Shots.planForState(probe));
            const costs = HuntEfficiency.consumablePrices(probe), hour = HuntEfficiency.huntIncome(probe, timestamp);
            hourSources.set(level, hour.source);
            rows.push({ level, shotKey: shots === 2 ? 2 : shots ? 1 : 0, shotsCost: Number(costs.shots || 0),
                potionsCost: Number(costs.potions || 0), perHour: Number(hour.perHour || 0), perKill: Number(hour.perKill || 0) });
        }
        inst.addHuntIncomes(rows);
    }
}
function formatResult(r) {
    if (!r) return null;
    if (r.source === 'drop') return { price: r.price, kills: r.kills, hours: r.hours, spotId: r.spotId,
        npcId: r.npcId, kind: r.kind, level: r.level, hourSource: hourSources.get(r.level), source: 'drop' };
    if (r.source === 'craft') return { price: r.price, materials: r.materials, labour: r.labour, crafterLevel: r.crafterLevel, source: 'craft' };
    if (r.source === 'crystal') return { price: r.price, gearId: r.gearId, source: 'crystal' };
    return { price: r.price, source: r.source };
}
function firstPrice(itemId, { spots = [], timestamp = Date.now() } = {}) {
    const id = toU32(itemId);
    if (!id) return null;
    const inst = getEngine(spots);
    fillNeeds(inst, id, Number(timestamp));
    return formatResult(inst.firstPrice(id));
}
function cachedFirstPrice(itemId, options = {}) {
    const id = toU32(itemId);
    if (!id) return null;
    const inst = getEngine(options.spots || []);
    const hit = inst.tryCachedFirstPrice(id);
    if (hit.hit) return hit.price ?? null;
    fillNeeds(inst, id, Number(options.timestamp || Date.now()));
    return inst.cachedFirstPrice(id) ?? null;
}
function resetCache() { lastSyncKey = null; lastConsumablesKey = null; crafterCache = null; hourSources.clear(); engine?.resetCache(); }
module.exports = { firstPrice, cachedFirstPrice, resetCache };
