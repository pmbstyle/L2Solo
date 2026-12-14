const C4ProtocolNative = require('../../../C4ProtocolNative');
const ClanService = invoke('GameServer/Clan/ClanService');
const ServerResponse = invoke('GameServer/Network/Response');

function requestSetPledgeCrest(session, buffer) {
    const actorName = session?.actor?.fetchName?.() || session?.accountId || 'unknown';
    const parsed = Buffer.isBuffer(buffer)
        ? C4ProtocolNative.decodeSetPledgeCrest(buffer, ClanService.SMALL_CREST_MAX_BYTES)
        : { status: 'truncated_header', length: 0, data: null };
    if (parsed.status === 'truncated_header') {
        utils.infoWarn('ClanCrest', 'upload rejected actor=%s reason=truncated_header packetBytes=%d',
            actorName, buffer?.length || 0);
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'truncated_header' });
    }
    const length = parsed.length;
    if (parsed.status === 'invalid_size') {
        utils.infoWarn('ClanCrest', 'upload rejected actor=%s reason=invalid_size bytes=%d packetBytes=%d',
            actorName, length, buffer.length);
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'invalid_size' });
    }
    if (parsed.status === 'truncated_data') {
        utils.infoWarn('ClanCrest', 'upload rejected actor=%s reason=truncated_data bytes=%d packetBytes=%d',
            actorName, length, buffer.length);
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'truncated_data' });
    }

    const crestData = parsed.data;
    utils.infoSuccess('ClanCrest', 'upload actor=%s bytes=%d packetBytes=%d signature=%s',
        actorName, length, buffer.length, crestData?.toString('ascii', 0, 4) || '');

    return ClanService.setSmallCrest(session.actor, crestData).then((result) => {
        if (!result.ok) {
            utils.infoWarn('ClanCrest', 'upload rejected actor=%s reason=%s bytes=%d',
                actorName, result.code || 'not_allowed', length);
            session.dataSendToMe(ServerResponse.actionFailed());
            return result;
        }

        utils.infoSuccess('ClanCrest', 'upload stored actor=%s clan=%d crest=%d bytes=%d deleted=%s',
            actorName, result.clan.id, result.crestId || 0, length, result.deleted ? 'yes' : 'no');
        session.dataSendToMe(ServerResponse.pledgeShowInfoUpdate(result.clan));
        ClanService.broadcastAppearance(result.clan);
        return result;
    }).catch((error) => {
        utils.infoWarn('ClanCrest', 'upload failed actor=%s bytes=%d: %s', actorName, length, error.message);
        session.dataSendToMe(ServerResponse.actionFailed());
        return { ok: false, code: 'upload_failed' };
    });
}

module.exports = requestSetPledgeCrest;
