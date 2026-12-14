'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const Crystallize = invoke('GameServer/Crystallize');

module.exports = (session, buffer) => {
    if (!buffer || buffer.length < 9) return;
    const [objectId, count] = C4ProtocolNative.decodeFields(buffer, 'dd').ints;
    Crystallize.crystallize(session, objectId, count);
};
