const FailureLog = require('../../../FailureLog');
const C4ProtocolNative = require('../../../C4ProtocolNative');
const Database      = invoke('Database');

const MAX_SHORTCUT_SLOTS = 120;

function removeShortcut(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) return;
    const [slot] = C4ProtocolNative.decodeFields(buffer, 'd').ints;

    return consume(session, { slot });
}

function consume(session, data) {
    const actor = session?.actor;
    if (!actor) return;
    if (!Number.isInteger(data.slot) || data.slot < 0 || data.slot >= MAX_SHORTCUT_SLOTS) return;
    return Database.deleteShortcut(actor.fetchId(), data.slot).catch(error => FailureLog.note('db.write:shortcut_delete', error));
}

module.exports = removeShortcut;
