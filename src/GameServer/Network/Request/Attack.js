const C4ProtocolNative = require('../../../C4ProtocolNative');

function attack(session, buffer) {
    const [id, locX, locY, locZ, actionId] = C4ProtocolNative.decodeFields(buffer, 'ddddc').ints;

    consume(session, {
        id,
        locX,
        locY,
        locZ,
        actionId,
        ctrl: true
    });
}

function consume(session, data) {
    session.actor.select(data);
}

module.exports = attack;
