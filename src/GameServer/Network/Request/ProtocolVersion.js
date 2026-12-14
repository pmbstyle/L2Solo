'use strict';

const ServerResponse = invoke('GameServer/Network/Response');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function protocolVersion(session, buffer) {
    const [version] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    consume(session, { protocolVersion: version });
}

function consume(session, data) {
    const optn = options.default.General;

    if (data.protocolVersion !== optn.protocol) { // TODO: Add error feedback on-screen
        utils.infoWarn('GameServer', 'Protocol mismatch, expected %d, provided %d', optn.protocol, data.protocolVersion);
    }

    session.dataSendToMe(
        ServerResponse.cipherInit()
    );
}

module.exports = protocolVersion;
