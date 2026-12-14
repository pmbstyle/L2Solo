'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ManufactureShop = invoke('GameServer/Crafting/ManufactureShop');

module.exports = (session, buffer) => {
    if (!Buffer.isBuffer(buffer) || buffer.length !== 9) return session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
    const [crafterId, recipeId] = C4ProtocolNative.decodeFields(buffer, 'dd').ints;
    ManufactureShop.makeInfo(session, crafterId, recipeId);
};
