'use strict';

const World = invoke('GameServer/World/World');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function oustPartyMember(session, buffer) {
    const [name] = C4ProtocolNative.decodeFields(buffer, 's').strings;
    consume(session, { name });
}

function consume(session, data) {
    World.oustPartyMember(session, session.actor, data);
}

module.exports = oustPartyMember;
