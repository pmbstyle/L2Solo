'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotSpotIndex',
    'BotSpotNpcWeights',
    'botSpotIndexPiecesOf',
    'botSpotIndexCovers'
])();

const tables = new WeakMap();
const EMPTY = Object.freeze([]);
const EMPTY_MAP = new Map();
const weights = new WeakMap();

const optNum = (v) => (v === null || v === undefined ? undefined : Number(v));
const finiteOpt = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);
const toPiece = (p) => ({
    cell: p?.cell === null || p?.cell === undefined ? undefined : String(p.cell),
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
    const built = indexFor(spots);
    if (!built.table) {
        built.table = new Map(spots.map((spot) => [String(spot.id), spot]));
        for (const spot of spots) {
            for (const piece of spot.joins || []) {
                if (piece.id && !built.table.has(String(piece.id))) built.table.set(String(piece.id), spot);
            }
        }
    }
    return built.table;
}

function piecesOf(spot) {
    return addon.botSpotIndexPiecesOf(String(spot?.id ?? ''), toFloor(spot), toJoins(spot))
        .map((piece) => ({ cell: piece.cell, low: piece.low ?? null, high: piece.high ?? null }));
}

function covers(spot, cell, z) {
    if (typeof cell !== 'string') return false;
    return addon.botSpotIndexCovers(String(spot?.id ?? ''), toFloor(spot), toJoins(spot), cell, finiteOpt(z));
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
    return Array.isArray(spots) ? tableFor(spots).get(String(spotId)) || null : null;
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
        if (!entries.length) {
            built = { entries, length: 0, totalCount: 0, byNpc: EMPTY_MAP };
        } else {
            const summary = new addon.BotSpotNpcWeights(entries.map((entry) => ({
                selfId: Number(entry.selfId),
                count: Number(entry.count) || 0
            }))).summary();
            const byNpc = new Map();
            for (const item of summary.entries) byNpc.set(item.selfId, item.count);
            built = { entries, length: entries.length, totalCount: summary.totalCount, byNpc };
        }
        weights.set(spot, built);
    }
    return { count: built.byNpc.get(Number(npcId)) || 0, totalCount: built.totalCount };
}

module.exports = { tableFor, strictTableFor, spotById, ordinalFor, spotsForNpc, npcWeights, piecesOf, covers, spotAt };
