'use strict';

const C4ProtocolNative = require('../../C4ProtocolNative');

module.exports = function doorPackets(door) {
    // C4 binds a server object to the door already present in the client map.
    const includeState = door.attackable !== undefined;
    const open = Boolean(door.open);
    const damage = door.hp === undefined ? 0 : Math.max(0, 6 - Math.ceil(6 * door.hp / door.maxHp));
    return [
        C4ProtocolNative.encodeDoorInfo(door.objectId, door.id, includeState, open, door.maxHp, door.hp),
        C4ProtocolNative.encodeDoorStatusUpdate(
            door.objectId, open, damage, Boolean(door.attackable), door.id, door.maxHp, door.hp ?? door.maxHp
        )
    ];
};
