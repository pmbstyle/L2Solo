'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');

function recommend(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length !== 5) {
        session.dataSendToMe(invoke('GameServer/Network/Response').actionFailed());
        return;
    }
    return invoke('GameServer/Recommendations/Runtime').recommend(session, C4ProtocolNative.decodeFields(buffer, 'd').ints[0]);
}

module.exports = recommend;
