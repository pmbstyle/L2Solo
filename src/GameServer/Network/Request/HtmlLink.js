'use strict';

const World = invoke('GameServer/World/World');
const C4ProtocolNative = require('../../../C4ProtocolNative');

function htmlLink(session, buffer) {
    if (!session?.actor || session.characterLeaving || !buffer || buffer.length < 3) return;
    const [link] = C4ProtocolNative.decodeFields(buffer, 's').strings;
    consume(session, { link });
}

function consume(session, data) {
    World.npcTalkResponse(session, data);
}

module.exports = htmlLink;
