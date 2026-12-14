'use strict';

const C4 = require('../../../C4ProtocolNative');

// C4 SystemMessage packet (opcode 0x64).
function systemMessage(id, ...strings) {
    return C4.encodeConsoleText(Number(id) || 0, strings.map((value) => ({ kind: 0, value: String(value) })));
}

// Lisvus SystemMessage.sendString: S1_S2 (614), one TYPE_TEXT (0) argument.
systemMessage.text = function text(message) {
    return systemMessage(614, message);
};

// C4 TYPE_NUMBER is 1; recommendation confirmation has text + integer.
systemMessage.typed = function typed(id, ...args) {
    const params = args.map((value) => (
        value && typeof value === 'object' && Number.isInteger(value.number)
            ? { kind: 1, value: value.number }
            : { kind: 0, value: String(value) }
    ));
    return C4.encodeConsoleText(id, params);
};

module.exports = systemMessage;
