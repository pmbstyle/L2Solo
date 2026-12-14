const C4ProtocolNative = require('../../../C4ProtocolNative');

function action(session, buffer) {
    const [id, locX, locY, locZ, actionId] = C4ProtocolNative.decodeFields(buffer, 'ddddc').ints;

    consume(session, {
        id,
        locX,
        locY,
        locZ,
        actionId,
        ctrl: false
    });
}

function consume(session, data) {
    session.actor.select(data);
}

module.exports = action;
