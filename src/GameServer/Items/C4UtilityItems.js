'use strict';

const NativeAddon = require('../../NativeAddon');

const requireItemsAddon = NativeAddon.createRequiredLoader([
    'itemsResolveUtilityItem',
    'itemsUtilityItemEntries'
]);

let utilityItemsCache;
function getUtilityItems() {
    if (!utilityItemsCache) {
        utilityItemsCache = Object.fromEntries(
            requireItemsAddon().itemsUtilityItemEntries().map((e) => [e.selfId, { handler: e.handler }])
        );
    }
    return utilityItemsCache;
}

function resolve(selfId) {
    const handler = requireItemsAddon().itemsResolveUtilityItem(Math.trunc(Number(selfId) || 0));
    return handler ? { handler } : null;
}

module.exports = {
    get UTILITY_ITEMS() {
        return getUtilityItems();
    },
    resolve
};
