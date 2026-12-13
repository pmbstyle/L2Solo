'use strict';

const assert = require('assert');
const EventEmitter = require('events');

require('../src/Global');

const Server = require('../src/Server');
const Frame = invoke('Packet/Frame');
const GameOpcodes = invoke('GameServer/Network/Opcodes');
const AuthOpcodes = invoke('AuthenticationServer/Network/Opcodes');
const GameSession = invoke('GameServer/Session');
const AuthSession = invoke('AuthenticationServer/Session');

function fakeSocket() {
    const socket = new EventEmitter();
    socket.remoteAddress = '127.0.0.1';
    socket.remotePort = 1;
    socket.destroyed = false;
    socket.written = [];
    socket.write = (data) => socket.written.push(data);
    socket.destroy = () => { socket.destroyed = true; };
    return socket;
}

function captureWarnings(fn) {
    const warnings = [];
    const originalWarn = utils.infoWarn;
    utils.infoWarn = (prefix, ...params) => {
        warnings.push({ prefix, params });
    };
    const restore = () => {
        utils.infoWarn = originalWarn;
    };
    try {
        const result = fn(warnings);
        if (result && typeof result.then === 'function') {
            return result.finally(restore);
        }
        restore();
        return result;
    } catch (error) {
        restore();
        throw error;
    }
}

(async () => {
    for (const [label, opcodes] of [['GameServer', GameOpcodes], ['AuthServer', AuthOpcodes]]) {
        assert.strictEqual(
            opcodes.table.length,
            256,
            `${label} Opcodes.table must allocate 256 slots for byte opcodes 0x00..0xff`
        );
        for (let opcode = 0x00; opcode <= 0xff; opcode += 1) {
            assert.strictEqual(
                typeof opcodes.table[opcode],
                'function',
                `${label} Opcodes.table[0x${utils.toHex(opcode)}] must be a function`
            );
        }
    }

    // GameServer: receiving opcode 0xff logs an unknown-opcode warning and keeps
    // the connection open so subsequent packets still dispatch cleanly.
    captureWarnings((warnings) => {
        const socket = fakeSocket();
        let session;
        Server.prototype.onSocket.call({
            name: 'GameServer',
            callback: (value) => {
                session = new GameSession(value);
                session.accountId = 'headless-account-opcodes';
                session.actor = {};
                return session;
            }
        }, socket);

        const followed = [];
        const originalRotate = GameOpcodes.table[0x4a];
        GameOpcodes.table[0x4a] = (_, packet) => {
            followed.push(packet[0]);
        };
        try {
            socket.emit('data', Buffer.concat([
                Frame.frame(Buffer.from([0xff])),
                Frame.frame(Buffer.from([0x4a]))
            ]));
        } finally {
            GameOpcodes.table[0x4a] = originalRotate;
        }

        assert.strictEqual(socket.destroyed, false, 'GameServer must keep the socket open on unknown opcode 0xff');
        assert.deepStrictEqual(followed, [0x4a], 'subsequent packets after 0xff must still dispatch');
        assert.ok(
            warnings.some((entry) => entry.prefix === 'GameServer' && entry.params[0] === 'unknown Opcode 0x%s' && entry.params[1] === 'ff'),
            'GameServer must log unknown Opcode 0xff warning'
        );
    });

    // GameServer: deferred enterWorldReady queue also dispatches 0xff without TypeError.
    await captureWarnings(async (warnings) => {
        let finishEntry;
        const socket = fakeSocket();
        const session = new GameSession(socket);
        session.accountId = 'headless-account-opcodes';
        session.actor = {};
        session.enterWorldReady = new Promise((resolve) => {
            finishEntry = resolve;
        });

        const deferred = session.dataReceive(Frame.frame(Buffer.from([0xff])));
        finishEntry();
        await deferred;

        assert.strictEqual(socket.destroyed, false, 'deferred 0xff packet must not drop the session');
        assert.ok(
            warnings.some((entry) => entry.prefix === 'GameServer' && entry.params[0] === 'unknown Opcode 0x%s' && entry.params[1] === 'ff'),
            'deferred GameServer 0xff packet must hit unknown Opcode warning handler'
        );
        assert.strictEqual(
            warnings.some((entry) => entry.prefix === 'Character' && String(entry.params[0]).includes('login packet deferred')),
            false,
            'deferred GameServer 0xff packet must not fail with a TypeError'
        );
    });

    // AuthServer: receiving a deciphered packet with opcode 0xff logs an
    // unknown-opcode warning and keeps the connection open cleanly.
    captureWarnings((warnings) => {
        const blowfish = require('blowfish-ecb');
        const originalDecipher = blowfish.decipher;
        blowfish.decipher = (_, data) => data;
        try {
            const socket = fakeSocket();
            Server.prototype.onSocket.call({
                name: 'AuthServer',
                callback: (value) => new AuthSession(value)
            }, socket);

            socket.emit('data', Frame.frame(Buffer.from([0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00])));

            assert.strictEqual(socket.destroyed, false, 'AuthServer must keep the socket open on unknown opcode 0xff');
            assert.ok(
                warnings.some((entry) => entry.prefix === 'AuthServer' && entry.params[0] === 'unknown Opcode 0x%s' && entry.params[1] === 'ff'),
                'AuthServer must log unknown Opcode 0xff warning'
            );
        } finally {
            blowfish.decipher = originalDecipher;
        }
    });

    console.log('opcodes table coverage ok');
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
