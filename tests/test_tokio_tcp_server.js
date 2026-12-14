'use strict';

const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const net = require('node:net');
const path = require('node:path');

require('../src/Global');

const Server = require('../src/Server');
const NetTokioNative = require('../src/NetTokioNative');
const SendPacket = invoke('Packet/Send');
const doorPackets = require('../src/GameServer/Network/DoorPackets');

function frame(payload) {
    const body = Buffer.isBuffer(payload) ? payload : Buffer.from(payload);
    const out = Buffer.alloc(body.length + 2);
    out.writeUInt16LE(out.length, 0);
    body.copy(out, 2);
    return out;
}

function connectAndReadAll(port, onConnect) {
    return new Promise((resolve, reject) => {
        const chunks = [];
        const sock = net.connect(port, '127.0.0.1');
        sock.setNoDelay(true);
        sock.setTimeout(5000, () => {
            sock.destroy();
            reject(new Error('TCP client timed out'));
        });
        sock.on('connect', () => {
            if (onConnect) onConnect(sock);
        });
        sock.on('data', (chunk) => chunks.push(chunk));
        sock.on('end', () => resolve(Buffer.concat(chunks)));
        sock.on('error', (err) => {
            if (err.code === 'ECONNRESET' || err.code === 'EPIPE') {
                resolve(Buffer.concat(chunks));
                return;
            }
            reject(err);
        });
    });
}

async function waitUntil(predicate, timeoutMs = 4000, label = 'condition') {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (predicate()) return;
        await new Promise((resolve) => setTimeout(resolve, 10));
    }
    throw new Error(`Timed out waiting for ${label}`);
}

function testDoorPacketsParity() {
    function refDoorPackets(door) {
        const binding = new SendPacket(0x4c).writeD(door.objectId).writeD(door.id);
        if (door.attackable !== undefined) {
            binding.writeD(1).writeD(1).writeD(door.open ? 0 : 1)
                .writeD(door.maxHp).writeD(door.hp).writeD(0).writeD(0);
        }
        const damage = door.hp === undefined ? 0 : Math.max(0, 6 - Math.ceil(6 * door.hp / door.maxHp));
        return [
            binding.fetchBuffer(),
            new SendPacket(0x4d).writeD(door.objectId).writeD(door.open ? 0 : 1)
                .writeD(damage).writeD(door.attackable ? 1 : 0).writeD(door.id)
                .writeD(door.maxHp).writeD(door.hp ?? door.maxHp).fetchBuffer()
        ];
    }

    const cases = [
        { objectId: 5001, id: 19160001, open: true, maxHp: 10000 },
        { objectId: 5002, id: 19160002, open: false, attackable: true, maxHp: 10000, hp: 7500 },
        { objectId: 5003, id: 20220001, open: false, attackable: false, maxHp: 50000, hp: 50000 },
        { objectId: 5004, id: 20220002, open: true, attackable: true, maxHp: 50000, hp: 0 }
    ];
    for (const door of cases) {
        const actual = doorPackets(door);
        const expected = refDoorPackets(door);
        assert.equal(actual.length, 2);
        assert.deepEqual(actual[0], expected[0], `DoorInfo 0x4c mismatch for door ${door.id}`);
        assert.deepEqual(actual[1], expected[1], `DoorStatusUpdate 0x4d mismatch for door ${door.id}`);
    }
}

async function testConcurrentClientsFramingAndLifecycle() {
    assert.equal(Server.usingNativeTransport, true, 'Server must run on Rust l2-net-tokio');

    const unhandled = [];
    const onUnhandled = (err) => unhandled.push(err);
    process.on('unhandledRejection', onUnhandled);

    const sessions = [];
    const server = new Server('TokioTest', { hostname: '127.0.0.1', port: 0 }, (socket) => {
        const state = {
            socket,
            received: [],
            closeEvents: 0,
            errorCalls: 0,
            dataReceive(packet) {
                state.received.push(packet);
                const opcode = packet[2];
                if (opcode === 0x01) {
                    // Echo framed payload back to client.
                    socket.write(packet);
                } else if (opcode === 0x02) {
                    // Flush queued prefix + graceful end with trailing text.
                    socket.write('ok:');
                    socket.end('player-admitted');
                } else if (opcode === 0x03) {
                    throw new Error('sync handler failure');
                } else if (opcode === 0x04) {
                    return Promise.reject(new Error('async handler failure'));
                }
                return undefined;
            },
            error() {
                state.errorCalls += 1;
            }
        };
        socket.once('close', () => {
            state.closeEvents += 1;
        });
        sessions.push(state);
        return state;
    });

    try {
        const port = server.port;
        assert.ok(port > 0, 'ephemeral port must be assigned synchronously');
        assert.equal(server.address().port, port);

        // 1. 50 concurrent TCP clients with split + coalesced + large (40,000 B) frames.
        const largePayload = Buffer.alloc(40_000, 0x38);
        largePayload[0] = 0x01;
        const largeFrame = frame(largePayload);

        const clientResults = await Promise.all(Array.from({ length: 50 }, (_, idx) => new Promise((resolve, reject) => {
            const small = frame([0x01, idx & 0xff, 0xaa, 0xbb]);
            const expected = idx === 0 ? Buffer.concat([small, largeFrame]) : small;
            const chunks = [];
            let got = 0;
            const sock = net.connect(port, '127.0.0.1');
            sock.setNoDelay(true);
            sock.setTimeout(5000, () => {
                sock.destroy();
                reject(new Error(`client ${idx} timed out`));
            });
            sock.on('connect', () => {
                if (idx === 0) {
                    // Split first header across 2 TCP writes + coalesce large 40 KB frame.
                    sock.write(expected.subarray(0, 3));
                    setTimeout(() => sock.write(expected.subarray(3)), 10);
                } else {
                    sock.write(small);
                }
            });
            sock.on('data', (chunk) => {
                chunks.push(chunk);
                got += chunk.length;
                if (got >= expected.length) {
                    sock.end();
                    resolve({ idx, actual: Buffer.concat(chunks), expected });
                }
            });
            sock.on('error', reject);
        })));

        for (const res of clientResults) {
            assert.deepEqual(res.actual, res.expected, `echo mismatch on client ${res.idx}`);
        }
        await waitUntil(() => sessions.length === 50 && sessions.every((s) => s.closeEvents === 1 && s.errorCalls >= 1), 4000, '50 client close events');

        // 2. Graceful end_connection with queued write + trailing bytes.
        const endReply = await connectAndReadAll(port, (sock) => {
            sock.write(frame([0x02]));
        });
        assert.equal(endReply.toString('utf8'), 'ok:player-admitted');

        // 3. Valid frame immediately followed by invalid size (< 2) in one write.
        const beforeBad = sessions.length;
        await connectAndReadAll(port, (sock) => {
            sock.write(Buffer.concat([frame([0x05, 0x99]), Buffer.from([0x01, 0x00, 0xff])]));
        });
        await waitUntil(() => sessions.length > beforeBad && sessions[beforeBad].socket.destroyed, 4000, 'invalid frame disconnect');
        assert.equal(sessions[beforeBad].received.length, 1, 'valid frame preceding invalid header must still be delivered');
        assert.equal(sessions[beforeBad].received[0][2], 0x05);

        // 4. Sync throw drops ONLY that connection and stops subsequent coalesced frames.
        const beforeSync = sessions.length;
        await connectAndReadAll(port, (sock) => {
            sock.write(Buffer.concat([frame([0x03]), frame([0x01, 0x77])]));
        });
        await waitUntil(() => sessions.length > beforeSync && sessions[beforeSync].socket.destroyed && sessions[beforeSync].closeEvents === 1, 4000, 'sync throw drop');
        assert.equal(sessions[beforeSync].received.length, 1, 'packet after sync throw must not be dispatched');

        // 5. Async Promise rejection drops ONLY that connection with zero unhandledRejection.
        const beforeAsync = sessions.length;
        await connectAndReadAll(port, (sock) => {
            sock.write(frame([0x04]));
        });
        await waitUntil(() => sessions.length > beforeAsync && sessions[beforeAsync].socket.destroyed && sessions[beforeAsync].closeEvents === 1, 4000, 'async rejection drop');
        assert.deepEqual(unhandled, [], 'rejected async handler must not escape as unhandledRejection');

        // 6. Sibling healthy client still works cleanly after all fault injections.
        const afterFaults = await connectAndReadAll(port, (sock) => {
            sock.write(frame([0x02]));
        });
        assert.equal(afterFaults.toString('utf8'), 'ok:player-admitted');

        // 7. TCP half-close after frame (`client.end(frame)`): 20/20 echo replies must survive FIFO PeerEof.
        for (let i = 0; i < 20; i += 1) {
            const probe = frame([0x01, i & 0xff, 0x55]);
            const echoed = await connectAndReadAll(port, (sock) => {
                sock.end(probe);
            });
            assert.deepEqual(echoed, probe, `half-close echo reply lost on iteration ${i}`);
        }
    } finally {
        process.off('unhandledRejection', onUnhandled);
        server.close();
    }

    // 8. TCP half-close immediately on connect (`client.end()`) while Open handler calls `socket.end('player-admitted')`: 20/20 must succeed.
    const admitSrv = new Server('HalfCloseAdmit', { hostname: '127.0.0.1', port: 0 }, (socket) => {
        socket.end('player-admitted');
        return { dataReceive() {}, error() {} };
    });
    try {
        for (let i = 0; i < 20; i += 1) {
            const reply = await connectAndReadAll(admitSrv.port, (sock) => {
                sock.end();
            });
            assert.equal(reply.toString('utf8'), 'player-admitted', `half-close Open reply lost on iteration ${i}`);
        }
    } finally {
        admitSrv.close();
    }

    // 9. Stalled peer (<16 MiB queued) + `socket.end()` keeps `destroyed === false` so `socket.destroy()` force-closes immediately.
    const stalledSockets = [];
    let stalledClosed = false;
    const stalledSrv = new Server('StalledDrain', { hostname: '127.0.0.1', port: 0 }, (socket) => {
        stalledSockets.push(socket);
        socket.once('close', () => { stalledClosed = true; });
        return { dataReceive() {}, error() {} };
    });
    const pausedClient = net.connect(stalledSrv.port, '127.0.0.1');
    pausedClient.pause();
    try {
        await waitUntil(() => stalledSockets.length === 1, 3000, 'stalled client connect');
        const srvSock = stalledSockets[0];
        assert.equal(srvSock.write(Buffer.alloc(8 * 1024 * 1024, 0x41)), true);
        assert.equal(srvSock.end(Buffer.from('bye')), true);
        assert.equal(srvSock.writableEnded, true, 'end() must mark writableEnded=true');
        assert.equal(srvSock.destroyed, false, 'end() must leave destroyed=false so destroy() can force-abort');
        assert.equal(srvSock.write(Buffer.from('after-end')), false, 'write() after end() must return false');
        srvSock.destroy();
        assert.equal(srvSock.destroyed, true);
        await waitUntil(() => stalledClosed && stalledSrv._nativeServer.connectionCount() === 0, 3000, 'destroy() after end() closes stalled socket');
    } finally {
        pausedClient.destroy();
        stalledSrv.close();
    }

    // 10. `socket.end(null)`, `socket.end(cb)`, and invalid `socket.end(number)` safety without leaking connections.
    const endSockets = [];
    const endSrv = new Server('EndVariants', { hostname: '127.0.0.1', port: 0 }, (socket) => {
        endSockets.push(socket);
        return { dataReceive() {}, error() {} };
    });
    try {
        // end(null) cleanly closes without throwing.
        const cNull = connectAndReadAll(endSrv.port);
        await waitUntil(() => endSockets.length === 1, 3000, 'end(null) connect');
        assert.equal(endSockets[0].end(null), true);
        assert.equal((await cNull).length, 0);

        // end(cb) cleanly closes and invokes cb on close.
        let cbCalled = false;
        const cCb = connectAndReadAll(endSrv.port);
        await waitUntil(() => endSockets.length === 2, 3000, 'end(cb) connect');
        assert.equal(endSockets[1].end(() => { cbCalled = true; }), true);
        await cCb;
        await waitUntil(() => cbCalled, 3000, 'end(cb) callback');

        // Invalid end(12345) throws TypeError BEFORE mutating state so destroy() still closes cleanly.
        const cBad = connectAndReadAll(endSrv.port);
        await waitUntil(() => endSockets.length === 3, 3000, 'end(bad) connect');
        assert.throws(() => endSockets[2].end(12345), TypeError);
        assert.equal(endSockets[2].writableEnded, false);
        assert.equal(endSockets[2].destroyed, false);
        endSockets[2].destroy();
        await cBad;
        await waitUntil(() => endSrv._nativeServer.connectionCount() === 0, 3000, 'all end-variant sockets closed');
    } finally {
        endSrv.close();
    }

    // 11. Immediate destroy inside Open callback (update trial gate behavior).
    const gated = new Server('GateTest', { hostname: '127.0.0.1', port: 0 }, (socket) => {
        socket.destroy();
        return { dataReceive() {}, error() {} };
    });
    try {
        const data = await connectAndReadAll(gated.port);
        assert.equal(data.length, 0, 'immediately destroyed socket must transmit 0 bytes');
    } finally {
        gated.close();
    }
}

function testCleanNodeExitOnClose() {
    const root = path.resolve(__dirname, '..');
    const script = `
        const net = require('node:net');
        const Server = require(${JSON.stringify(path.join(root, 'src', 'Server.js'))});
        const srv = new Server('ExitCheck', { hostname: '127.0.0.1', port: 0 }, (socket) => ({
            dataReceive(pkt) { socket.end(pkt); },
            error() {}
        }));
        const chunks = [];
        const client = net.connect(srv.port, '127.0.0.1', () => {
            client.write(Buffer.from([4, 0, 0xaa, 0xbb]));
        });
        client.on('data', (chunk) => chunks.push(chunk));
        client.on('end', () => {
            if (!Buffer.concat(chunks).equals(Buffer.from([4, 0, 0xaa, 0xbb]))) {
                process.exitCode = 2;
            }
            srv.close();
        });
    `;
    const res = spawnSync(process.execPath, ['-e', script], {
        cwd: root,
        timeout: 8000,
        encoding: 'utf8'
    });
    assert.equal(res.status, 0, `server.close() must allow clean process exit without hanging (status=${res.status}, signal=${res.signal}, stderr=${res.stderr})`);
}

function testNegativeControls() {
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', 70000, () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', -1, () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', '', () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', '   ', () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', null, () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', false, () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', 0, 'not-a-fn'), TypeError);

    const framer = NetTokioNative.createTcpFramer();
    const first = framer.push(Buffer.from([5, 0, 0x01, 0x02]));
    assert.equal(first.frames.length, 0);
    assert.equal(first.invalidSize, undefined);
    assert.equal(framer.pendingBytes(), 4);
    const second = framer.push(Buffer.from([0x03, 1, 0]));
    assert.equal(second.frames.length, 1);
    assert.deepEqual(second.frames[0], Buffer.from([5, 0, 0x01, 0x02, 0x03]));
    assert.equal(second.invalidSize, 1);
    assert.equal(framer.pendingBytes(), 0);
}

async function main() {
    testDoorPacketsParity();
    testNegativeControls();
    await testConcurrentClientsFramingAndLifecycle();
    testCleanNodeExitOnClose();
    console.log('test_tokio_tcp_server: PASS');
}

main().catch((err) => {
    console.error(err);
    process.exit(1);
});
