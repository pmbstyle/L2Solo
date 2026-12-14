'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotSpotIndex',
    'BotSpotNpcWeights',
    'botSpotIndexPiecesOf',
    'botSpotIndexCovers'
])();

const tables = new WeakMap();
const EMPTY = Object.freeze([]);
const weights = new WeakMap();

const optNum = (v) => (v === null || v === undefined ? undefined : Number(v));
const finiteOpt = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);
const toPiece = (p) => ({
    cell: p?.cell === null || p?.cell === undefined ? '\0__none__' : String(p.cell),
    low: optNum(p?.low),
    high: optNum(p?.high)
});
const toFloor = (spot) => (spot?.floor ? toPiece(spot.floor) : undefined);
const toJoins = (spot) => (spot?.joins?.length ? spot.joins.map(toPiece) : []);

function indexFor(spots) {
    let built = tables.get(spots);
    if (!built || built.length !== spots.length) {
        built = { length: spots.length };
        tables.set(spots, built);
    }
    return built;
}

function ensureNative(spots) {
    const built = indexFor(spots);
    if (!built.native) {
        const rows = spots.map((spot) => ({
            id: String(spot.id),
            raidBoss: spot.raidBoss === true,
            floor: toFloor(spot),
            joins: (spot.joins || []).map((piece) => ({
                id: piece.id ? String(piece.id) : undefined,
                piece: toPiece(piece)
            })),
            npcSelfIds: (spot.npcEntries || []).map((entry) => Number(entry.selfId))
        }));
        built.native = new addon.BotSpotIndex(rows);
    }
    return built;
}

function tableFor(spots) {
    const built = ensureNative(spots);
    if (!built.table) {
        built.table = new Map();
        for (const entry of built.native.idEntries()) built.table.set(entry.id, spots[entry.ordinal]);
    }
    return built.table;
}

function piecesOf(spot) {
    return addon.botSpotIndexPiecesOf(String(spot?.id ?? ''), toFloor(spot), toJoins(spot))
        .map((piece) => ({ cell: piece.cell, low: piece.low ?? null, high: piece.high ?? null }));
}

function covers(spot, cell, z) {
    const cellStr = typeof cell === 'string' ? cell : '\0__non_str__';
    return addon.botSpotIndexCovers(String(spot?.id ?? ''), toFloor(spot), toJoins(spot), cellStr, finiteOpt(z));
}

function spotAt(spots, cell, z) {
    if (!Array.isArray(spots)) return null;
    const ord = ensureNative(spots).native.spotAt(String(cell), finiteOpt(z));
    return ord === undefined ? null : spots[ord] || null;
}

function strictTableFor(spots) {
    if (!Array.isArray(spots)) return new Map();
    const built = indexFor(spots);
    if (!built.strictTable) built.strictTable = new Map(spots.map((spot) => [spot.id, spot]));
    return built.strictTable;
}

function spotById(spots, spotId) {
    if (!Array.isArray(spots)) return null;
    const built = ensureNative(spots);
    if (built.table) return built.table.get(String(spotId)) || null;
    const ord = built.native.spotById(String(spotId));
    return ord === undefined ? null : spots[ord] || null;
}

function ordinalFor(spots, spot) {
    if (!Array.isArray(spots)) return -1;
    const built = indexFor(spots);
    if (!built.ordinals) {
        built.ordinals = new Map();
        for (let at = 0; at < spots.length; at++) if (!built.ordinals.has(spots[at])) built.ordinals.set(spots[at], at);
    }
    return built.ordinals.get(spot) ?? -1;
}

function spotsForNpc(spots, npcId) {
    if (!Array.isArray(spots)) return null;
    const built = ensureNative(spots);
    if (!built.byNpc) built.byNpc = new Map();
    const key = Number(npcId);
    if (built.byNpc.has(key)) return built.byNpc.get(key);
    const ords = built.native.spotsForNpc(key);
    const rows = ords.length ? Object.freeze(ords.map((idx) => spots[idx])) : EMPTY;
    if (!Number.isNaN(key)) built.byNpc.set(key, rows);
    return rows;
}

function npcWeights(spot, npcId) {
    if (!spot) return null;
    const entries = spot.npcEntries || EMPTY;
    let built = weights.get(spot);
    if (!built || built.entries !== entries || built.length !== entries.length) {
        built = {
            entries,
            length: entries.length,
            native: new addon.BotSpotNpcWeights(entries.map((entry) => ({
                selfId: Number(entry.selfId),
                count: Number(entry.count) || 0
            })))
        };
        weights.set(spot, built);
    }
    return built.native.query(Number(npcId));
}

module.exports = { tableFor, strictTableFor, spotById, ordinalFor, spotsForNpc, npcWeights, piecesOf, covers, spotAt };
