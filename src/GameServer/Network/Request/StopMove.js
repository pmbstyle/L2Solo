'use strict';

const ServerResponse = invoke('GameServer/Network/Response');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function stopMove(session, buffer) {
    const [locX, locY, locZ, head] = C4ProtocolNative.decodeFields(buffer, 'dddd').ints;

    consume(session, {
        locX,
        locY,
        locZ,
        head
    });
}

function consume(session, data) {
    invoke('GameServer/Geodata/PlayerTransitionRecovery').cancel(session);
    utils.infoWarn('GameServer', 'stopped actor');
    session.dataSendToMeAndOthers(ServerResponse.stopMove(session.actor.fetchId(), data), session.actor);
}

module.exports = stopMove;
