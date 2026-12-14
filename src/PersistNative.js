'use strict';

// Worker-safe thin facade over the Rust `l2-persist-core` WAL + Chunked CoW persistence store.
// Zero Database / World / BotManager / Network / Global dependencies.

const NativeAddon = require('./NativeAddon');

const REQUIRED_EXPORTS = Object.freeze([
    'NativePersistWorld',
    'NativeHotCharacterJournal',
    'persistRecoverSummary',
    'persistRecoverHotWal',
    'persistCrc32'
]);

const loadAddon = NativeAddon.createRequiredLoader(REQUIRED_EXPORTS);

function openPersistWorld(dir, botCount, initialAdena = 0) {
    if (typeof dir !== 'string' || !dir.length) {
        throw new TypeError('dir must be a non-empty string');
    }
    const Addon = loadAddon();
    return new Addon.NativePersistWorld(dir, botCount, initialAdena);
}

// Strictly read-only inspection: never mutates or truncates WAL files on disk.
function recoverSummary(dir) {
    if (typeof dir !== 'string' || !dir.length) {
        throw new TypeError('dir must be a non-empty string');
    }
    const Addon = loadAddon();
    const raw = Addon.persistRecoverSummary(dir);
    return {
        hasBaseSnap: raw[0] !== 0,
        snapshotSeq: raw[1],
        lastSeq: raw[2],
        deltaApplied: raw[3] !== 0,
        replayedBatches: raw[4],
        tornTailsDetected: raw[5],
        botCount: raw[6]
    };
}

function decodeBotRecord(raw) {
    if (!raw) return null;
    return {
        botId: raw[0],
        classId: raw[1],
        level: raw[2],
        spotId: raw[3],
        hp: raw[4],
        mp: raw[5],
        x: raw[6],
        y: raw[7],
        z: raw[8],
        exp: raw[9],
        sp: raw[10],
        adena: raw[11],
        deaths: raw[12],
        revision: raw[13],
        inventorySlots: raw[14]
    };
}

function createHotCharacterJournal() {
    const Addon = loadAddon();
    return new Addon.NativeHotCharacterJournal();
}

function recoverHotWal(dir, expectedWorldToken, globalProjectedSeq = 0, charWatermarksFlat = [], readOnly = false) {
    if (typeof dir !== 'string' || !dir.length) {
        throw new TypeError('dir must be a non-empty string');
    }
    if (typeof expectedWorldToken !== 'string' || !expectedWorldToken.length) {
        throw new TypeError('expectedWorldToken must be a non-empty string');
    }
    const Addon = loadAddon();
    return Addon.persistRecoverHotWal(dir, expectedWorldToken, globalProjectedSeq, charWatermarksFlat, !!readOnly);
}

function crc32(buffer) {
    const Addon = loadAddon();
    const buf = Buffer.isBuffer(buffer) ? buffer : Buffer.from(buffer);
    return Addon.persistCrc32(buf);
}

module.exports = {
    openPersistWorld,
    recoverSummary,
    decodeBotRecord,
    createHotCharacterJournal,
    recoverHotWal,
    crc32
};
