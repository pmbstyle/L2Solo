'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const PrivateStore = invoke('GameServer/PrivateStore');

module.exports = (type) => (session, buffer) => {
    const [title] = C4ProtocolNative.decodeFields(buffer, 's').strings;
    if (!PrivateStore.setTitle(session, type, title)) session?.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
};
