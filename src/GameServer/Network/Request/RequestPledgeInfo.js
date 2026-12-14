'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ClanService = invoke('GameServer/Clan/ClanService');
const ServerResponse = invoke('GameServer/Network/Response');

function requestPledgeInfo(session, buffer) {
    const [clanId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;

    const clan = ClanService.findById(clanId);
    if (!clan) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    session.dataSendToMe(ServerResponse.pledgeInfo(clan));
}

module.exports = requestPledgeInfo;
