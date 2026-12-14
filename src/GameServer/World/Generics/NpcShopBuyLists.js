'use strict';

const NativeAddon = require('../../../NativeAddon');
const NpcShopPriceScale = require('./NpcShopPriceScale');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');

const requireItemsAddon = NativeAddon.createRequiredLoader([
    'itemsNpcShopIds',
    'itemsNpcShopForNpc',
    'itemsNpcShopFallback',
    'itemsNpcShopAllEntries'
]);

let ProgressionRates;
function progressionMultiplier() {
    return (ProgressionRates ||= invoke('GameServer/ProgressionRates')).profile().multiplier;
}

let DataCache;
function templatePrice(selfId) {
    DataCache ||= invoke('GameServer/DataCache');
    return Number(ItemTemplateIndex.find(DataCache.items, selfId)?.template?.price || 0);
}

function hydrateEntries(rawEntries, rate) {
    return rawEntries.map((entry) => {
        const price = entry.basePrice !== undefined ? entry.basePrice : templatePrice(entry.selfId);
        return { selfId: entry.selfId, price: NpcShopPriceScale.price(price, rate) };
    });
}

let rowIndexRate = null;
let rowIndexItems = null;
let rowIndexItemsLength = null;
const rowIndexes = new Map();

function rowIndexForNpc(npcSelfId) {
    const rate = progressionMultiplier();
    DataCache ||= invoke('GameServer/DataCache');
    if (rowIndexRate !== rate || rowIndexItems !== DataCache.items || rowIndexItemsLength !== DataCache.items?.length) {
        rowIndexRate = rate;
        rowIndexItems = DataCache.items;
        rowIndexItemsLength = DataCache.items?.length;
        rowIndexes.clear();
    }
    const key = String(npcSelfId);
    if (!rowIndexes.has(key)) {
        const index = new Map();
        const rows = Object.freeze(hydrateEntries(requireItemsAddon().itemsNpcShopForNpc(Number(npcSelfId) || 0), rate));
        for (const row of rows) {
            const selfId = Number(row.selfId);
            if (!index.has(selfId)) index.set(selfId, row);
        }
        rowIndexes.set(key, { index, rows });
    }
    return rowIndexes.get(key);
}

let townOfferView;
let townPriceView;

function viewInputs(rate) {
    return {
        spawns: DataCache.npcSpawns,
        length: DataCache.npcSpawns?.length,
        rate,
        items: DataCache.items,
        itemsLength: DataCache.items?.length,
        reader: module.exports.rowsForNpc
    };
}

function sameInputs(held, rate) {
    return held && held.spawns === DataCache.npcSpawns && held.length === DataCache.npcSpawns?.length
        && held.rate === rate && held.items === DataCache.items && held.itemsLength === DataCache.items?.length
        && held.reader === module.exports.rowsForNpc;
}

const EMPTY = Object.freeze([]);

function townOffers() {
    DataCache ||= invoke('GameServer/DataCache');
    const rate = progressionMultiplier();
    if (!Array.isArray(DataCache.npcSpawns)) return null;
    if (sameInputs(townOfferView, rate)) return townOfferView.view;
    const inputs = viewInputs(rate);
    const Towns = require('../TownRespawn');
    const sellers = new Set(module.exports.npcIds());
    const towns = new Set();
    const offers = new Map();
    const byItem = new Map();
    for (const zone of inputs.spawns) {
        for (const spawn of zone.spawns || []) {
            const sourceId = Number(spawn.selfId);
            if (!sellers.has(sourceId)) continue;
            for (const loc of spawn.coords || []) {
                if (![loc.locX, loc.locY, loc.locZ].every(Number.isFinite)) continue;
                const town = Towns.getClosestTown(loc.locX, loc.locY, loc.locZ);
                if (!town || Math.hypot(town.locX - loc.locX, town.locY - loc.locY) > 7500) continue;
                towns.add(town.name);
                for (const row of inputs.reader(sourceId)) {
                    const key = `${row.selfId}:${town.name}`;
                    const held = offers.get(key);
                    if (!held || Number(row.price) < held.price || Number(row.price) === held.price && sourceId < held.sourceId) {
                        offers.set(key, Object.freeze({
                            selfId: Number(row.selfId),
                            price: Number(row.price),
                            sourceId,
                            sourceType: 'npc',
                            town: town.name,
                            repeatable: true
                        }));
                    }
                }
            }
        }
    }
    for (const row of offers.values()) {
        if (!byItem.has(row.selfId)) byItem.set(row.selfId, []);
        byItem.get(row.selfId).push(row);
    }
    for (const rows of byItem.values()) Object.freeze(rows);
    const view = Object.freeze({
        offersFor: id => byItem.get(Number(id)) || EMPTY,
        hasSellerInTown: town => towns.has(town),
        itemCount: byItem.size,
        quoteCount: offers.size
    });
    townOfferView = { ...inputs, view };
    return view;
}

function townPrices() {
    DataCache ||= invoke('GameServer/DataCache');
    const rate = progressionMultiplier();
    if (!sameInputs(townPriceView, rate)) {
        const inputs = viewInputs(rate);
        const TownNpcCatalog = invoke('GameServer/Bot/Economy/TownNpcCatalog');
        const sellers = new Set(TownNpcCatalog.rows().map(row => Number(row.npcSelfId)));
        const prices = new Map();
        for (const seller of sellers) {
            for (const row of inputs.reader(seller)) {
                const price = Number(row.price || 0);
                const id = Number(row.selfId);
                if (price > 0) prices.set(id, Math.min(price, prices.get(id) ?? Infinity));
            }
        }
        townPriceView = { ...inputs, prices };
    }
    return townPriceView.prices;
}

function townPriceForItem(selfId) {
    return townPrices().get(Number(selfId)) ?? null;
}

module.exports = {
    fetchForNpc(npcSelfId) {
        return hydrateEntries(requireItemsAddon().itemsNpcShopForNpc(Number(npcSelfId) || 0), progressionMultiplier());
    },
    rowForNpc(npcSelfId, selfId) {
        return rowIndexForNpc(npcSelfId).index.get(Number(selfId)) || null;
    },
    rowsForNpc(npcSelfId) {
        return rowIndexForNpc(npcSelfId).rows;
    },
    townOffers,
    townPrices,
    townPriceForItem,
    npcIds() {
        return requireItemsAddon().itemsNpcShopIds();
    },
    fetchFallback(key) {
        return hydrateEntries(requireItemsAddon().itemsNpcShopFallback(String(key ?? '')), progressionMultiplier());
    },
    allEntries() {
        return hydrateEntries(requireItemsAddon().itemsNpcShopAllEntries(), progressionMultiplier());
    }
};
