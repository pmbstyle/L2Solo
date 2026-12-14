'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');

module.exports = function changeWaitType(session, buffer) {
    const [waitType] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    if (!session.actor || ![0, 1].includes(waitType)) return;
    invoke(path.actor).basicAction(session, session.actor, { actionId: 0, seated: waitType === 0 });
};
