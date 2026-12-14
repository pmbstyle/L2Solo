'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ManufactureShop = invoke('GameServer/Crafting/ManufactureShop');

module.exports = (session, buffer) => {
    if (!Buffer.isBuffer(buffer) || buffer.length !== 13) return Promise.resolve(session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed()));
    const [crafterId, recipeId] = C4ProtocolNative.decodeFields(buffer, 'ddd').ints;
    return ManufactureShop.craft(session, crafterId, recipeId);
};
