const C4ProtocolNative = require('../../../C4ProtocolNative');
const playerMoveDestination = invoke('GameServer/Geodata/PlayerMoveDestination');

function moveToLocation(session, buffer) {
    const [dstX, dstY, dstZ, srcX, srcY, srcZ] = C4ProtocolNative.decodeFields(buffer, 'dddddd').ints;

    consume(session, {
        from: {
            locX: srcX,
            locY: srcY,
            locZ: srcZ
        },
        to: {
            locX: dstX,
            locY: dstY,
            // C4 sends the clicked floor Z, while movement destinations use
            // actor Z. Match Lisvus MoveBackwardToLocation's collisionHeight
            // correction here, at the client boundary, so server-generated
            // routes and the already-correct source Z are not raised again.
            locZ: Math.trunc(dstZ + session.actor.fetchSize())
        }
    });
}

function consume(session, data) {
    const recovery = invoke('GameServer/Geodata/PlayerTransitionRecovery');
    data.from = recovery.source(session, data.from);
    data.to = playerMoveDestination(session.actor, data.from, data.to);
    session.actor.moveTo(data);
    recovery.command(session, data);
}

module.exports = moveToLocation;
