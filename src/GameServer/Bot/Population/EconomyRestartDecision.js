'use strict';

// The existing stats update carries one bounded decision, never its graph.
// The economy owner validates the saved proof.
const FailureLog = require('../../../FailureLog');
const { deflateRawSync, inflateRawSync } = require('node:zlib');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopEconRestartCardData',
    'botPopEconRestartPackPlain',
    'botPopEconRestartWireFits',
    'botPopEconRestartDecodeB64',
    'botPopEconRestartUnpackPlain'
])();
const MAX_BYTES = 1024, MAX_PLAIN_BYTES = 16384;
const VERSION = 9;
const numOrNan = v => (typeof v === 'number' ? v : Number.NaN);

function cardData(value, maxBytes) {
    if (typeof value !== 'string') return null;
    const bytes = addon.botPopEconRestartCardData(value, numOrNan(maxBytes));
    return bytes != null ? bytes.buffer : null;
}

function encode(accepted, baselineIdentity) {
    if (!(accepted?.eventProof instanceof Uint8Array) || !(accepted.card?.data instanceof ArrayBuffer)
        || typeof baselineIdentity !== 'string') return null;
    try {
        const plain = addon.botPopEconRestartPackPlain(
            numOrNan(accepted.decisionSeq), numOrNan(accepted.activityLeaf),
            typeof accepted.focus === 'string' ? accepted.focus : undefined,
            typeof accepted.activity === 'string' ? accepted.activity : undefined,
            numOrNan(accepted.mp), numOrNan(accepted.characterId),
            new Uint8Array(accepted.card.data), accepted.eventProof, baselineIdentity
        );
        if (plain == null) return null;
        const b64 = deflateRawSync(plain, { level: 6 }).toString('base64');
        return addon.botPopEconRestartWireFits(b64) ? [VERSION, b64] : null;
    } catch (error) { FailureLog.note('economy.codec:advisory_encode', error); return null; }
}

function decode(value, timestamp, maxCardBytes, characterId, baseline, baselineIdentity) {
    if (!Array.isArray(value) || value.length !== 2 || typeof value[1] !== 'string'
        || typeof baselineIdentity !== 'string' || !/^[a-f0-9]{64}$/.test(baselineIdentity)) return null;
    try {
        const compressed = addon.botPopEconRestartDecodeB64(numOrNan(value[0]), value[1]);
        if (compressed == null) return null;
        const plain = inflateRawSync(compressed, { maxOutputLength: MAX_PLAIN_BYTES });
        const out = addon.botPopEconRestartUnpackPlain(
            new Uint8Array(plain.buffer, plain.byteOffset, plain.byteLength),
            numOrNan(timestamp), numOrNan(maxCardBytes), numOrNan(characterId),
            numOrNan(baseline?.at), baselineIdentity
        );
        if (out == null) return null;
        return {
            data: out.data.buffer, decisionSeq: out.decisionSeq, activityLeaf: out.activityLeaf,
            focus: out.focus ?? null, baseline, activity: out.activity, mp: out.mp,
            eventProof: out.eventProof, characterId: out.characterId, saved: value
        };
    } catch (error) {
        // A saved card that inflates past the cap is refused like the checks above; anything else is a bug.
        if (error?.code !== 'ERR_BUFFER_TOO_LARGE') FailureLog.note('economy.codec:advisory_decode', error);
        return null;
    }
}

module.exports = { encode, decode, cardData, MAX_BYTES };
