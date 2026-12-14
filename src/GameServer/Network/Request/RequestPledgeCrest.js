const C4ProtocolNative = require('../../../C4ProtocolNative');
const ClanService = invoke('GameServer/Clan/ClanService');
const ServerResponse = invoke('GameServer/Network/Response');

function requestPledgeCrest(session, buffer) {
    const { crestId, clanId } = C4ProtocolNative.decodePledgeCrest(buffer);
    const actorName = session?.actor?.fetchName?.() || session?.accountId || 'unknown';
    utils.infoSuccess('ClanCrest', 'request actor=%s crest=%d clan=%d packetBytes=%d',
        actorName, crestId, clanId, buffer?.length || 0);

    return ClanService.findSmallCrest(crestId).then((crest) => {
        if (!crest) {
            utils.infoWarn('ClanCrest', 'missing crest actor=%s crest=%d clan=%d', actorName, crestId, clanId);
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        const response = ServerResponse.pledgeCrest(crest.id, crest.data);
        utils.infoSuccess('ClanCrest', 'response actor=%s crest=%d clan=%d bytes=%d signature=%s',
            actorName, crest.id, crest.clanId, crest.data.length, crest.data.toString('ascii', 0, 4));
        session.dataSendToMe(response);
    }).catch((error) => {
        utils.infoWarn('ClanCrest', 'request failed actor=%s crest=%d clan=%d: %s',
            actorName, crestId, clanId, error.message);
        session.dataSendToMe(ServerResponse.actionFailed());
    });
}

module.exports = requestPledgeCrest;
