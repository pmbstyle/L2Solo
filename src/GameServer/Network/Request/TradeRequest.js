'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ServerResponse = invoke('GameServer/Network/Response');
const BotManager = invoke('GameServer/Bot/BotManager');
const BotTradeService = invoke('GameServer/Bot/BotTradeService');

function tradeRequest(session, buffer) {
    const [targetId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;

    const targetSession = BotManager.findSessionById(targetId);
    const result = BotTradeService.startPlayerTrade(session, targetSession);

    if (!result.ok) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    session.dataSendToMe(ServerResponse.tradeStart(
        targetSession.actor,
        session.actor.backpack.fetchItems()
    ));
}

module.exports = tradeRequest;
