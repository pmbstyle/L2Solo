'use strict';

const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
require('../src/Global');
const Session = invoke('GameServer/Session');

// The packet trace and the e2e client name a server packet after the Network/Response encoder that
// sends its opcode (direct generic Rust opcode bindings in Network/Response/index.js and Rust
// encoders in crates/l2-c4-protocol/src/{game,entity,economy,social}_responses.rs).
const dir = path.join(__dirname, '../src/GameServer/Network/Response');
const sent = new Map(), extended = new Map();
const SPECIAL_CASING = { SsqStatus: 'SSQStatus', ShowXmasSeal: 'ShowXMasSeal' };
const normalizeName = (name) => SPECIAL_CASING[name] || name;
const camelToPascal = (camel) => normalizeName(camel[0].toUpperCase() + camel.slice(1));
const snakeToPascal = (snake) => normalizeName(
    snake.split('_').map(part => part[0].toUpperCase() + part.slice(1)).join('')
);
const addSent = (target, key, name) => {
    const list = target.get(key) || [];
    if (!list.includes(name)) list.push(name);
    target.set(key, list);
};

// 1. Verify zero legacy JS SendPacket encoders remain in src/GameServer/Network/Response/*.js.
for (const file of fs.readdirSync(dir).filter(name => name.endsWith('.js'))) {
    const text = fs.readFileSync(path.join(dir, file), 'utf8');
    assert.equal(
        /new SendPacket\(/.test(text),
        false,
        `${file} must not construct legacy JS SendPacket after Rust l2-c4-protocol migration`
    );
}
// SystemMessage.js delegates opcode 0x64 to C4.encodeConsoleText.
const sysMsgText = fs.readFileSync(path.join(dir, 'SystemMessage.js'), 'utf8');
assert.ok(sysMsgText.includes('C4.encodeConsoleText('), 'SystemMessage.js must delegate 0x64 to Rust encodeConsoleText');
addSent(sent, 0x64, 'SystemMessage');

// 2. Scan src/GameServer/Network/Response/index.js for every direct generic Rust opcode binding
// (C4.encodeEmpty / C4.encodeD1..D5 / C4.encodeDString) so hardcoded JS opcodes cannot drift
// independently of crates/l2-c4-protocol/src/game_responses.rs.
const indexText = fs.readFileSync(path.join(dir, 'index.js'), 'utf8');
const directBindings = new Map();
const recordDirectBinding = (camelName, opcodeHex) => {
    const opcode = parseInt(opcodeHex, 16);
    const name = camelToPascal(camelName);
    directBindings.set(name, opcode);
    addSent(sent, opcode, name);
};
for (const match of indexText.matchAll(/^\s*function\s+([a-z][A-Za-z0-9]*)\s*\([^)]*\)\s*\{[\s\S]*?^\}/gm)) {
    const opMatch = /C4\.encode(?:Empty|D[1-5]|DString)\(\s*(0x[0-9a-fA-F]+)/.exec(match[0]);
    if (opMatch) recordDirectBinding(match[1], opMatch[1]);
}
for (const match of indexText.matchAll(/^\s+([a-z][A-Za-z0-9]*):\s*\([^)]*\)\s*=>\s*C4\.encode(?:Empty|D[1-5]|DString)\(\s*(0x[0-9a-fA-F]+)/gm)) {
    recordDirectBinding(match[1], match[2]);
}
assert.ok(directBindings.size >= 35, `expected >=35 direct Rust opcode bindings in Response/index.js, found ${directBindings.size}`);
for (const [name, opcode] of directBindings) {
    assert.equal(
        Session.SERVER_PACKET_NAMES[opcode],
        name,
        `Response/index.js binds ${name} to 0x${opcode.toString(16)}, which is named ${Session.SERVER_PACKET_NAMES[opcode]}`
    );
}

// 3. Scan all Rust GameServer response modules in crates/l2-c4-protocol/src/.
const GENERIC_HELPERS = new Set([
    'empty', 'single_d', 'two_d', 'three_d', 'four_d', 'five_d', 'd_string'
]);
const rustFiles = [
    'game_responses.rs',
    'entity_responses.rs',
    'economy_responses.rs',
    'social_responses.rs'
];
for (const rel of rustFiles) {
    const filePath = path.join(__dirname, '../crates/l2-c4-protocol/src', rel);
    const rustText = fs.readFileSync(filePath, 'utf8');
    const headers = [...rustText.matchAll(/pub fn encode_([a-z0-9_]+)\(/g)];
    for (let i = 0; i < headers.length; i++) {
        const snake = headers[i][1];
        if (GENERIC_HELPERS.has(snake)) continue;
        const start = headers[i].index;
        const end = i + 1 < headers.length ? headers[i + 1].index : rustText.length;
        const body = rustText.slice(start, end);
        const opMatch = /(?:PacketWriter::(?:with_capacity|new)|encode_(?:empty|single_d|two_d|three_d|four_d|five_d|d_string|warehouse_list))\(\s*(0x[0-9a-fA-F]+)/.exec(body);
        assert.ok(opMatch, `Rust encoder encode_${snake} in ${rel} has no recognizable opcode`);
        const opcode = parseInt(opMatch[1], 16);
        const name = snakeToPascal(snake);
        if (opcode === 0xfe) {
            const subMatch = /write_h\(\s*(0x[0-9a-fA-F]+)/.exec(body);
            assert.ok(subMatch, `Rust extended encoder encode_${snake} (0xfe) in ${rel} has no recognizable sub-opcode`);
            addSent(extended, parseInt(subMatch[1], 16), name);
        } else {
            addSent(sent, opcode, name);
        }
    }
}

for (const [opcode, files] of sent) {
    assert.ok(files.includes(Session.SERVER_PACKET_NAMES[opcode]),
        `0x${opcode.toString(16)} is sent by ${files.join(', ')} but named ${Session.SERVER_PACKET_NAMES[opcode]}`);
}
for (const opcode of Object.keys(Session.SERVER_PACKET_NAMES).map(Number)) {
    assert.ok(sent.has(opcode), `0x${opcode.toString(16)} is named ${Session.SERVER_PACKET_NAMES[opcode]} but no Response encoder sends it`);
}
for (const [sub, files] of extended) {
    assert.ok(files.includes(Session.EXTENDED_SERVER_PACKET_NAMES[sub]), `0xfe:0x${sub.toString(16)}`);
}
for (const sub of Object.keys(Session.EXTENDED_SERVER_PACKET_NAMES).map(Number)) {
    assert.ok(extended.has(sub), `0xfe:0x${sub.toString(16)} is named ${Session.EXTENDED_SERVER_PACKET_NAMES[sub]} but no Response encoder sends it`);
}
assert.equal(Session.serverPacketName(0x28), 'TeleportToLocation');
assert.equal(Session.serverPacketName(0xfe, 0x2e), 'ExStorageMaxCount');
assert.equal(Session.serverPacketName(0xfe, 0x99), 'Ex0x99');
assert.equal(Session.serverPacketName(0x99), 'Unknown');
console.log('test_server_packet_names passed');
