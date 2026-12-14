'use strict';

// Worker-safe thin facade over the Rust `l2-net-tokio` async TCP server and
// `l2-c4-protocol::framing::TcpStreamFramer` bindings in `l2-napi`.
// Zero Database / World / BotManager / Network / Global dependencies so it can
// be imported safely from worker threads and standalone network tools.

const NativeAddon = require('./NativeAddon');

const REQUIRED_EXPORTS = [
    'NativeTcpFramer',
    'NativeTcpServer'
];

const requireAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

const EVENT_OPEN = 1;
const EVENT_PACKET = 2;
const EVENT_INVALID_FRAME = 3;
const EVENT_ERROR = 4;
const EVENT_CLOSE = 5;
const EVENT_EOF = 6;

function createTcpFramer() {
    const addon = requireAddon();
    return new addon.NativeTcpFramer();
}

function bindTcpServer(hostname, port, onEvent) {
    if (typeof onEvent !== 'function') {
        throw new TypeError('onEvent callback must be a function');
    }
    if (port === null || port === undefined || typeof port === 'boolean'
        || (typeof port === 'string' && port.trim() === '')) {
        throw new RangeError(`TCP port must be an integer in 0..=65535 (got ${port})`);
    }
    const host = hostname === undefined || hostname === null ? '0.0.0.0' : String(hostname);
    const portNum = Number(port);
    if (!Number.isInteger(portNum) || portNum < 0 || portNum > 65535) {
        throw new RangeError(`TCP port must be an integer in 0..=65535 (got ${port})`);
    }
    const addon = requireAddon();
    return addon.NativeTcpServer.bind(host, portNum, onEvent);
}

module.exports = {
    REQUIRED_EXPORTS,
    EVENT_OPEN,
    EVENT_PACKET,
    EVENT_INVALID_FRAME,
    EVENT_ERROR,
    EVENT_CLOSE,
    EVENT_EOF,
    createTcpFramer,
    bindTcpServer
};
