'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const AutoSoulShot = invoke('GameServer/Network/Request/AutoSoulShot');

// C4 multiplexes several requests behind opcode 0xD0. Route only the
// subcommands we implement; their payloads are not interchangeable.
function extendedRequest(session, buffer) {
    if (buffer.length < 3) {
        return;
    }

    const [subOpcode] = C4ProtocolNative.decodeFields(buffer, 'h').ints;
    if (subOpcode === 5) {
        AutoSoulShot(session, buffer);
    }
}

module.exports = extendedRequest;
