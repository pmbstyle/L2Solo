'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');

function socialAction(session, buffer) {
    const [actionId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    consume(session, { actionId });
}

function consume(session, data) {
    session.actor.socialAction(data);
}

module.exports = socialAction;
