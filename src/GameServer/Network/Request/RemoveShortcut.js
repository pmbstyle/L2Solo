const FailureLog = require('../../../FailureLog');
const ReceivePacket = invoke('Packet/Receive');
const Database      = invoke('Database');

const MAX_SHORTCUT_SLOTS = 120;

function removeShortcut(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) return;
    const packet = new ReceivePacket(buffer);

    packet
        .readD(); // Slot

    return consume(session, {
        slot: packet.data[0]
    });
}

function consume(session, data) {
    const actor = session?.actor;
    if (!actor) return;
    if (!Number.isInteger(data.slot) || data.slot < 0 || data.slot >= MAX_SHORTCUT_SLOTS) return;
    return Database.deleteShortcut(actor.fetchId(), data.slot).catch(error => FailureLog.note('db.write:shortcut_delete', error));
}

module.exports = removeShortcut;
