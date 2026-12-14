'use strict';

const fs = require('fs');
const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader([
    'itemsParseExtractableCsv',
    'itemsRollExtractableProducts'
]);

const EXTRACTABLE_DATA_PATH = 'data/ExtractableItems/extractable_items.csv';
let extractableItems = null;

function loadExtractableItems() {
    if (extractableItems) return extractableItems;
    extractableItems = {};
    if (!fs.existsSync(EXTRACTABLE_DATA_PATH)) return extractableItems;
    const entries = requireItemsAddon().itemsParseExtractableCsv(fs.readFileSync(EXTRACTABLE_DATA_PATH, 'utf8'));
    for (const entry of entries) {
        extractableItems[entry.selfId] = { products: entry.products };
    }
    return extractableItems;
}

function resolve(selfId) {
    return loadExtractableItems()[Number(selfId)] || null;
}

function rollProducts(extractableItem, rng = Math.random) {
    if (!extractableItem?.products?.length) return [];
    return requireItemsAddon().itemsRollExtractableProducts(extractableItem.products, Number(rng()));
}

module.exports = {
    EXTRACTABLE_DATA_PATH,
    loadExtractableItems,
    resolve,
    rollProducts
};
