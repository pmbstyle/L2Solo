'use strict';

// Pure packet-inspection helpers shared by in-process (src/Perf/PlayerClient)
// and out-of-process TCP (scripts/headless-tcp-client) scripted clients.

// The HTML of an NpcHtml packet (0x0f: object id, then the text as UTF-16, null-terminated).
function npcHtml(entry) {
    const buffer = entry.buffer;
    let end = 7;
    while (end + 1 < buffer.length && !(buffer[end] === 0 && buffer[end + 1] === 0)) end += 2;
    return { npcId: buffer.readInt32LE(3), html: buffer.toString('ucs2', 7, end) };
}

// The object id a packet is about, at its field offset in the packed bytes (header 2, opcode 1):
// TeleportToLocation 3 (the actor), CharInfo 19 (after x, y, z and the boat id).
function objectIdAt(entry, offset) {
    return entry.buffer.length >= offset + 4 ? entry.buffer.readInt32LE(offset) : null;
}

// Whether a packet carries a text (strings go as UTF-16): a chat line, a system text.
function carries(entry, text) {
    return entry.buffer.includes(Buffer.from(String(text), 'ucs2'));
}

// The commands of an NPC window's links ("bypass -h <command>").
function bypasses(html) {
    return [...String(html).matchAll(/bypass\s+(?:-h\s+)?([^"]+)"/g)].map(match => match[1].trim());
}

// A condition that holds within the time: the expectation for whatever bot AI does when it will.
async function within(timeoutMs, condition, { everyMs = 250, what = 'condition' } = {}) {
    const end = Date.now() + timeoutMs;
    for (;;) {
        const value = await condition();
        if (value) return value;
        if (Date.now() >= end) throw new Error(`${what} did not hold within ${timeoutMs} ms`);
        await new Promise(resolve => setTimeout(resolve, everyMs));
    }
}

module.exports = { npcHtml, bypasses, carries, objectIdAt, within };
