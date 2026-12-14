const C4ProtocolNative = require('../../../C4ProtocolNative');
const ServerResponse = invoke('GameServer/Network/Response');
const BotTradeService = invoke('GameServer/Bot/BotTradeService');

function addTradeItem(session, buffer) {
    const [, objectId, count] = C4ProtocolNative.decodeFields(buffer, 'ddd').ints;

    const result = BotTradeService.addItem(session, objectId, count);
    if (!result.ok) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    session.dataSendToMe(ServerResponse.tradeOwnAdd(result.line));
}

module.exports = addTradeItem;
