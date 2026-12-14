'use strict';

const EventEmitter = require('node:events');
const fs = require('node:fs');
const path = require('node:path');
const { HEADER_SIZE } = require('./Packet/Frame');

// Real server runs and packaged builds include `src/NetTokioNative.js` and run
// exclusively on the Rust `tokio` transport (`l2-net-tokio`) with no silent
// fallback. Only the minimal 6-file launcher startup fixture (which runs in CI
// without a Rust build) omits `NetTokioNative.js` and falls back to `node:net`.
const NetTokioNative = fs.existsSync(path.join(__dirname, 'NetTokioNative.js'))
    ? require('./NetTokioNative')
    : null;

function toBuffer(data) {
    if (Buffer.isBuffer(data)) return data;
    if (ArrayBuffer.isView(data)) return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
    return Buffer.from(data);
}

function logSuccess(name, fmt, ...args) {
    if (typeof utils !== 'undefined' && typeof utils.infoSuccess === 'function') {
        utils.infoSuccess(name, fmt, ...args);
    }
}

function logWarn(name, fmt, ...args) {
    if (typeof utils !== 'undefined' && typeof utils.infoWarn === 'function') {
        utils.infoWarn(name, fmt, ...args);
    }
}

function packetReceiver(onPacket, onInvalidPacket = () => {}) {
    if (NetTokioNative) {
        const framer = NetTokioNative.createTcpFramer();
        return (chunk) => {
            const result = framer.push(toBuffer(chunk));
            const frames = result.frames;
            for (let i = 0; i < frames.length; i++) {
                onPacket(frames[i]);
            }
            if (result.invalidSize !== undefined && result.invalidSize !== null) {
                onInvalidPacket(result.invalidSize);
            }
        };
    }

    let pending = Buffer.alloc(0);
    return (chunk) => {
        pending = pending.length === 0 ? chunk : Buffer.concat([pending, chunk]);

        while (pending.length >= HEADER_SIZE) {
            const packetSize = pending.readUInt16LE(0);
            if (packetSize < HEADER_SIZE) {
                onInvalidPacket(packetSize);
                pending = Buffer.alloc(0);
                return;
            }

            if (pending.length < packetSize) {
                return;
            }

            const packet = pending.subarray(0, packetSize);
            pending = pending.subarray(packetSize);
            onPacket(packet);
        }
    };
}

class RustSocket extends EventEmitter {
    constructor(nativeServer, connId, remoteAddress, remotePort) {
        super();
        this._nativeServer = nativeServer;
        this._connId = connId;
        this.remoteAddress = remoteAddress;
        this.remotePort = remotePort;
        this.writableEnded = false;
        this.destroyed = false;
    }

    write(data) {
        if (this.destroyed || this.writableEnded || !this._nativeServer) return false;
        return this._nativeServer.send(this._connId, toBuffer(data));
    }

    end(data) {
        if (this.destroyed || this.writableEnded || !this._nativeServer) return false;
        const callback = typeof data === 'function' ? data : null;
        const payload = (data === undefined || data === null || callback !== null)
            ? null
            : toBuffer(data);
        this.writableEnded = true;
        if (callback) this.once('close', callback);
        return this._nativeServer.end(this._connId, payload);
    }

    destroy() {
        if (this.destroyed) return;
        this.destroyed = true;
        this.writableEnded = true;
        if (this._nativeServer) {
            this._nativeServer.closeConnection(this._connId);
        }
    }

    resetAndDestroy() {
        this.destroy();
    }
}

function dispatchPacket(name, socket, session, packet) {
    // One TCP chunk can carry several packets. Once a handler error
    // has closed the connection, the rest of that chunk belongs to a
    // client we already dropped.
    if (socket.destroyed) return undefined;

    // A throwing handler used to take the whole process with it, so a
    // malformed packet only ever costs the connection that sent it.
    // A handler that fails later, through the Promise it returns, is
    // dropped the same way, not left to the process backstop
    // (NodeL2), which only counts it while the client stays on a
    // half-handled packet.
    const drop = (err) => {
        logWarn(name, 'dropped a packet from %s:%d: %s', socket.remoteAddress, socket.remotePort, err?.stack || err?.message || err);
        socket.destroy();
    };
    try {
        const result = session.dataReceive(packet);
        if (result && typeof result.then === 'function') result.then(null, drop);
        return result;
    } catch (err) {
        drop(err);
    }
    return undefined;
}

class Server {
    constructor(name, optn, callback) {
        this.name = name;
        this.callback = callback;
        this.hostname = optn.hostname;
        this.port = optn.port;
        this._sessions = new Map();
        this._nativeServer = null;
        this._listener = null;

        if (NetTokioNative) {
            const {
                EVENT_OPEN,
                EVENT_PACKET,
                EVENT_INVALID_FRAME,
                EVENT_ERROR,
                EVENT_CLOSE,
                EVENT_EOF
            } = NetTokioNative;

            const onEvent = (eventType, connId, argStr, argNum, payload) => {
                if (!this._nativeServer) return;
                if (eventType === EVENT_OPEN) {
                    const socket = new RustSocket(this._nativeServer, connId, argStr, argNum);
                    logSuccess(name, 'new connection received from %s:%d', socket.remoteAddress, socket.remotePort);
                    const entry = { socket, session: null };
                    this._sessions.set(connId, entry);
                    try {
                        entry.session = callback(socket);
                    } catch (err) {
                        logWarn(name, 'session init failed for %s:%d: %s', socket.remoteAddress, socket.remotePort, err?.stack || err?.message || err);
                        socket.destroy();
                    }
                    return;
                }

                const entry = this._sessions.get(connId);
                if (!entry) return;
                const { socket, session } = entry;

                if (eventType === EVENT_PACKET) {
                    if (session) dispatchPacket(name, socket, session, payload);
                } else if (eventType === EVENT_EOF) {
                    if (!socket.destroyed && !socket.writableEnded) {
                        socket.end();
                    }
                } else if (eventType === EVENT_INVALID_FRAME) {
                    if (!socket.destroyed) {
                        logWarn(name, 'invalid packet size %d from %s:%d', argNum, socket.remoteAddress, socket.remotePort);
                        socket.destroy();
                    }
                } else if (eventType === EVENT_ERROR) {
                    const err = new Error(argStr || 'socket error');
                    if (session && typeof session.error === 'function') session.error(err);
                    if (socket.listenerCount('error') > 0) socket.emit('error', err);
                } else if (eventType === EVENT_CLOSE) {
                    this._sessions.delete(connId);
                    socket.destroyed = true;
                    socket.writableEnded = true;
                    socket._nativeServer = null;
                    if (session && typeof session.error === 'function') session.error();
                    socket.emit('close');
                }
            };

            this._nativeServer = NetTokioNative.bindTcpServer(optn.hostname, optn.port, onEvent);
            this.port = this._nativeServer.port();
            logSuccess(name, 'successful init for %s:%d', optn.hostname, optn.port);
            if (process.env.L2NODE_UPDATE_TRIAL === '1' && process.connected) {
                process.send({ type: 'launcher:listening', service: name, port: this.port }, () => {});
            }
            return;
        }

        const parameters = { name, callback };
        const listener = require('node:net').createServer(this.onSocket.bind(parameters));
        this._listener = listener;
        listener.listen(optn.port, optn.hostname, () => {
            this.port = listener.address().port;
            logSuccess(name, 'successful init for %s:%d', optn.hostname, optn.port);
            if (process.env.L2NODE_UPDATE_TRIAL === '1' && process.connected) {
                process.send({ type: 'launcher:listening', service: name, port: this.port }, () => {});
            }
        });
    }

    address() {
        if (this._listener) return this._listener.address();
        return { address: this.hostname, port: this.port };
    }

    close() {
        if (this._nativeServer) {
            const srv = this._nativeServer;
            this._nativeServer = null;
            srv.close();
            for (const entry of this._sessions.values()) {
                entry.socket.destroyed = true;
                entry.socket.writableEnded = true;
                entry.socket._nativeServer = null;
            }
            this._sessions.clear();
        }
        if (this._listener) {
            const listener = this._listener;
            this._listener = null;
            listener.close();
        }
    }

    onSocket(socket) {
        logSuccess(
            this.name, 'new connection received from %s:%d', socket.remoteAddress, socket.remotePort
        );

        // Generates a new `Session` for the respective `Server`. Either `AuthSession` or `GameSession`
        const session = this.callback(socket);
        socket.on('data', packetReceiver((packet) => dispatchPacket(this.name, socket, session, packet), (packetSize) => {
            logWarn(this.name, 'invalid packet size %d from %s:%d', packetSize, socket.remoteAddress, socket.remotePort);
            socket.destroy();
        }));
        socket.on('error', session.error.bind(session));
        socket.on('close', () => session.error());
    }
}

module.exports = Server;
module.exports.packetReceiver = packetReceiver;
module.exports.usingNativeTransport = Boolean(NetTokioNative);
