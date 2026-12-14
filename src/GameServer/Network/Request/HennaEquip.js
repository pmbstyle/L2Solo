'use strict';

const HennaService = invoke('GameServer/Henna/HennaService');
const ServerResponse = invoke('GameServer/Network/Response');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function hennaEquip(session, buffer) {
    if (!session?.actor || session.characterLeaving || !Buffer.isBuffer(buffer) || buffer.length < 5) {
        if (session && !session.characterLeaving) {
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        return;
    }
    const [symbolId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    HennaService.drawSymbol(session, symbolId);
}

module.exports = hennaEquip;
