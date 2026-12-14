'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ManufactureShop = invoke('GameServer/Crafting/ManufactureShop');

module.exports = (session, buffer) => {
    const [title] = C4ProtocolNative.decodeFields(buffer, 's').strings;
    if (!ManufactureShop.title(session, title)) session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
};
