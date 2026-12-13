const ReceivePacket  = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');
const Database       = invoke('Database');

const MAX_MACROS = 24;
const MAX_COMMANDS = 12;
const MAX_NAME_LENGTH = 12;
const MAX_DESCRIPTION_LENGTH = 32;
const MAX_ACRONYM_LENGTH = 4;
const MAX_COMMAND_LENGTH = 255;
const COMMAND_TYPES = new Set([1, 3, 4]);
const MIN_MAKE_MACRO_BYTES = 13; // opcode(1) + id(4) + 3 empty UCS2 strings(6) + icon(1) + count(1)
const MIN_COMMAND_BYTES = 9;     // entry(1) + type(1) + d1(4) + d2(1) + empty UCS2 string(2)

function sendMacros(session, macros) {
    const revision = (session.macroRevision || 0) + 1;
    session.macroRevision = revision;
    ServerResponse.macroList(macros, revision).forEach((packet) => session.dataSendToMe(packet));
}

function readMacro(buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < MIN_MAKE_MACRO_BYTES) return null;
    const packet = new ReceivePacket(buffer);
    packet.readD().readS().readS().readS();
    if (packet.offset + 2 > buffer.length) return null;
    packet.readC().readC();
    const [id, name, descr, acronym, icon, count] = packet.data;

    if (count > MAX_COMMANDS) return null;

    const commands = [];
    for (let index = 0; index < count; index++) {
        if (packet.offset + MIN_COMMAND_BYTES > buffer.length) return null;
        packet.readC().readC().readD().readC().readS();
        const [entry, type, d1, d2, command] = packet.data.slice(-5);
        commands.push({ entry, type, d1, d2, command });
    }

    return { id, name, descr, acronym, icon, commands };
}

function validMacro(macro) {
    return Boolean(macro) && Number.isInteger(macro.id) && macro.id >= 0 &&
        Number.isInteger(macro.icon) && macro.icon >= 0 && macro.icon <= 255 &&
        typeof macro.name === 'string' && macro.name.length > 0 && macro.name.length <= MAX_NAME_LENGTH &&
        typeof macro.descr === 'string' && macro.descr.length <= MAX_DESCRIPTION_LENGTH &&
        typeof macro.acronym === 'string' && macro.acronym.length <= MAX_ACRONYM_LENGTH &&
        Array.isArray(macro.commands) && macro.commands.length <= MAX_COMMANDS &&
        macro.commands.every((command) => COMMAND_TYPES.has(command.type) && typeof command.command === 'string' && command.command.length <= MAX_COMMAND_LENGTH) &&
        macro.commands.reduce((length, command) => length + command.command.length, 0) <= MAX_COMMAND_LENGTH;
}

function nextMacroId(macros) {
    return Math.max(999, ...macros.map((macro) => macro.id)) + 1;
}

function createOrUpdate(session, buffer) {
    const actor = session?.actor;
    if (!actor) return;
    const macro = readMacro(buffer);
    if (!validMacro(macro)) return;

    // The macro is the character's that made it; its list is not sent after
    // Restart to another character on the same connection.
    const characterId = actor.fetchId();
    return Database.fetchMacros(characterId).then((macros) => {
        const exists = macros.some((stored) => stored.id === macro.id);
        if (!exists && macros.length >= MAX_MACROS) return;

        macro.id = macro.id || nextMacroId(macros);
        return Database.setMacro(characterId, macro).then(() => {
            const updated = macros.filter((stored) => stored.id !== macro.id);
            updated.push(macro);
            if (session.actor !== actor) return;
            sendMacros(session, updated);
        });
    }).catch((error) => utils.infoWarn('Macro', 'failed to store macro: %s', error.message));
}

function remove(session, buffer) {
    if (buffer.length < 5) return;
    const actor = session?.actor;
    if (!actor) return;
    const packet = new ReceivePacket(buffer);
    packet.readD();
    const macroId = packet.data[0];
    if (!Number.isInteger(macroId) || macroId < 0) return;
    const characterId = actor.fetchId();

    return Database.deleteMacro(characterId, macroId)
        .then(() => Database.deleteMacroShortcuts(characterId, macroId))
        .then(() => Database.fetchMacros(characterId))
        .then((macros) => {
            if (session.actor !== actor) return;
            sendMacros(session, macros);
        })
        .catch((error) => utils.infoWarn('Macro', 'failed to delete macro: %s', error.message));
}

function macro(session, buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 1) return;
    if (buffer[0] === 0xc1) return createOrUpdate(session, buffer);
    else if (buffer[0] === 0xc2) return remove(session, buffer);
}

module.exports = macro;
