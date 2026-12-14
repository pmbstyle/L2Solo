'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const Enchant = invoke('GameServer/Enchant');

module.exports = function enchantItem(session, buffer) {
    if (!buffer || buffer.length < 5) return;
    const [objectId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    Enchant.enchant(session, objectId).catch?.(() => {});
};
