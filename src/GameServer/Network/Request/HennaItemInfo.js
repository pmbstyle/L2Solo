'use strict';

const HennaService = invoke('GameServer/Henna/HennaService');
const C4ProtocolNative = require('../../../C4ProtocolNative');
const ServerResponse = invoke('GameServer/Network/Response');

function hennaItemInfo(session, buffer) {
    if (!session?.actor || session.characterLeaving) return;
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return;
    }
    const [symbolId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    HennaService.sendHennaItemInfo(session, symbolId);
}

module.exports = hennaItemInfo;
