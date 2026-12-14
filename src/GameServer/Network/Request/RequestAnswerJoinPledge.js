'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const ClanInviteService = invoke('GameServer/Clan/ClanInviteService');

function requestAnswerJoinPledge(session, buffer) {
    const [answer] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    consume(session, { answer });
}

function consume(session, data) {
    return ClanInviteService.accept(session, { answer: data.answer });
}

module.exports = requestAnswerJoinPledge;
module.exports.consume = consume;
