'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ManufactureShop = invoke('GameServer/Crafting/ManufactureShop');

module.exports = (session, buffer) => {
    const flat = C4ProtocolNative.decodeRecipeShopListSet(buffer);
    if (!flat) return;
    const entries = [];
    for (let i = 0; i < flat.length; i += 2) {
        entries.push({ recipeId: flat[i], price: flat[i + 1] });
    }
    if (!ManufactureShop.publish(session, entries)) session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
};
