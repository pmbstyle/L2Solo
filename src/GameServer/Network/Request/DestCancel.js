'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');

function destCancel(session, buffer) {
    invoke('GameServer/Geodata/PlayerTransitionRecovery').cancel(session);
    const [unselectMode] = C4ProtocolNative.decodeFields(buffer, 'h').ints;

    const isEscKeyPressed = unselectMode === 0;
    if (isEscKeyPressed && session.actor.attack?.abortCast?.(session, session.actor)) {
        return;
    }

    session.actor.unselect();
}

module.exports = destCancel;
