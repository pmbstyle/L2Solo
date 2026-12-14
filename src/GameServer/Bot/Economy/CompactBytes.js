'use strict';
// Thin JS facade over Rust `l2-bot-policy-core::compact_bytes` via `l2-napi`.
const native = require('../../../NativeAddon').createRequiredLoader([
    'BotCompactWriter',
    'BotCompactReader',
    'botCompactFromBase64'
]);

function writer() {
    const w = new (native().BotCompactWriter)();
    const uint = value => { w.uint(value); };
    return {
        uint,
        double: value => { w.double(Number(value)); },
        signed: value => { w.signed(value); },
        byte: value => { w.byte(value >>> 0); },
        raw: value => { w.raw(value instanceof Uint8Array ? value : Uint8Array.from(value)); },
        number: (value, nullable = false) => { w.number(value, Boolean(nullable)); },
        text: value => {
            if (typeof value !== 'string' || !value.isWellFormed()) throw Error('compact text');
            w.text(value);
        },
        list: (values, write) => { if (!Array.isArray(values)) throw Error('compact list'); uint(values.length); values.forEach(write); },
        finish: () => w.finish()
    };
}

function reader(value) {
    const bytes = value instanceof Uint8Array ? value : new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    const r = new (native().BotCompactReader)(bytes);
    return {
        byte: () => r.byte(),
        raw: size => r.raw(Number(size)),
        uint: () => r.uint(),
        double: () => r.double(),
        signed: () => r.signed(),
        number: (nullable = false) => r.number(Boolean(nullable)) ?? null,
        text: () => r.text(),
        list(read) {
            const count = r.listCount();
            return Array.from({ length: count }, read);
        },
        rest: () => r.rest(),
        done: () => r.done()
    };
}

function fromBase64(text, maxBytes) {
    return native().botCompactFromBase64(text, Number(maxBytes)) ?? null;
}

module.exports = { writer, reader, fromBase64 };
