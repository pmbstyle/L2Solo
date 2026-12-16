'use strict';

// The 2-byte length in front of every L2 packet (game and login server, both
// ways). The length counts itself and is unsigned: a frame is 2..65535 bytes.
// A packet that does not fit is refused with a counted reason, never cut.
// Callers: GameServer/Session, AuthenticationServer/Session (both ways),
// Bot/BotSession (out), Perf/PlayerClient (a scripted client's packets: frame,
// fits; its oversize packet is a script error, not a server refusal);
// Server.packetReceiver splits the stream on the same length. Packet/Receive
// counts a string without its terminator here too.
const HEADER_SIZE = 2;
const MAX_FRAME = 0xffff;

// Since start, on the status line (PopulationStatus.packetRefusedText).
const refused = { inbound: 0, outbound: 0, unterminated: 0 };

function refusal(message, code) {
    const error = new Error(message);
    error.code = code;
    return error;
}

// The packet inside an inbound frame. A length below the header or past the
// frame fails the packet (the connection drops it, Server.onSocket).
function body(frame) {
    const size = frame.length >= HEADER_SIZE ? frame.readUInt16LE(0) : 0;
    if (size < HEADER_SIZE || size > frame.length) {
        refused.inbound += 1;
        throw refusal(`packet frame of ${size} B in ${frame.length} B`, 'PACKET_FRAME_SIZE');
    }
    return frame.subarray(HEADER_SIZE, size);
}

// The frame for a packet that fits one (a caller checked: Frame.fits).
function frame(data) {
    const size = data.length + HEADER_SIZE;
    const framed = Buffer.allocUnsafe(size);
    framed.writeUInt16LE(size, 0);
    (Buffer.isBuffer(data) ? data : Buffer.from(data)).copy(framed, HEADER_SIZE);
    return framed;
}

function fits(data) {
    return data.length + HEADER_SIZE <= MAX_FRAME;
}

// A string field with no terminator before the end of the packet: the packet
// fails instead of shifting every later field.
function unterminated(offset) {
    refused.unterminated += 1;
    return refusal(`string at ${offset} has no terminator`, 'PACKET_STRING_UNTERMINATED');
}

function refusals() {
    return { ...refused };
}

// The outbound `pack` helper from the pre-cutover server is intentionally not
// vendored here: it depended on the server logger (`utils`), and the client only
// frames outbound client packets through `frame`/`fits`.
module.exports = { HEADER_SIZE, MAX_FRAME, body, frame, fits, unterminated, refusals };
