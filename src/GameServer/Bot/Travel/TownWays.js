'use strict';

// Worker-safe thin JS facade over `l2-bot-travel-core::travel_ways` (`BotTravelWaysEngine`).
const fs = require('fs');
const path = require('path');
const FailureLog = require('../../../FailureLog');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botTravelWaysCreate',
    'botTravelWaysReachedOn',
    'botTravelWaysNext',
    'botTravelWaysAtStart',
    'botTravelWaysLeadsCloser',
    'botTravelWaysPickIntoIdx',
    'botTravelWaysWayPointSlice',
    'botTravelWaysTownName',
    'botTravelWaysTownKey'
])();

const DEFAULT_FILE = path.resolve(__dirname, '../../../../data/Bots/town-ways.json');
const ARRIVAL = 250;
const JOIN = 4500;
const FLOOR = 256;
const SPUR_ENTRY = 300;
const EMPTY_F64 = new Float64Array(0);
const EMPTY_U32 = new Uint32Array(0);

let file = DEFAULT_FILE;
let table;
const ways = new Map();
const townSpurs = new Map();
const nativeWayIndices = new WeakMap();
const flatPointsCache = new WeakMap();
let nativeEngine = null;
let nativeTableRef = null;

function finiteFlatStride3(arr) {
    if (!Array.isArray(arr)) return null;
    const usable = arr.length - (arr.length % 3);
    if (usable === 0) return EMPTY_F64;
    const out = new Float64Array(usable);
    for (let i = 0; i < usable; i++) {
        const v = Number(arr[i]);
        if (!Number.isFinite(v)) return null;
        out[i] = v;
    }
    return out;
}

function flattenPoints(points) {
    if (!Array.isArray(points) || points.length === 0) return EMPTY_F64;
    if (Object.isFrozen(points) && flatPointsCache.has(points)) return flatPointsCache.get(points);
    const out = new Float64Array(points.length * 3);
    for (let i = 0; i < points.length; i++) {
        const pt = points[i], o = i * 3;
        out[o] = Number(pt.locX);
        out[o + 1] = Number(pt.locY);
        out[o + 2] = Number(pt.locZ);
    }
    if (Object.isFrozen(points)) flatPointsCache.set(points, out);
    return out;
}

function packSpurs(spurs, allowEmpty) {
    if (!Array.isArray(spurs) || spurs.length === 0) return { flat: EMPTY_F64, lens: EMPTY_U32 };
    let total = 0;
    const parts = [];
    for (const s of spurs) {
        const pts = allowEmpty ? (finiteFlatStride3(s?.points) || EMPTY_F64) : flattenPoints(s);
        parts.push(pts);
        total += pts.length;
    }
    const flat = new Float64Array(total);
    const lens = new Uint32Array(parts.length);
    for (let i = 0, off = 0; i < parts.length; i++) {
        flat.set(parts[i], off);
        lens[i] = parts[i].length;
        off += parts[i].length;
    }
    return { flat, lens };
}

function ensureNativeEngine(loadedTable) {
    if (!loadedTable) return null;
    if (nativeEngine && nativeTableRef === loadedTable) return nativeEngine;
    if (!nativeEngine) nativeEngine = addon.botTravelWaysCreate();
    else nativeEngine.clear();
    nativeTableRef = null;
    try {
        for (const [townKey, townRow] of Object.entries(loadedTable.towns || {})) {
            for (const row of townRow?.spurs || []) {
                const backF64 = finiteFlatStride3(row?.points);
                if (!backF64) continue;
                const rawAt = Array.isArray(row.at) && row.at.length >= 3
                    ? [Number(row.at[0]), Number(row.at[1]), Number(row.at[2])] : null;
                const hasAt = rawAt !== null && rawAt.every(Number.isFinite);
                if ((row.at !== undefined && !hasAt) || (!hasAt && backF64.length < 3)) continue;
                let intoMode = 0, intoF64 = EMPTY_F64;
                if (row.toNpc) {
                    const parsed = finiteFlatStride3(row.toNpc);
                    if (parsed && parsed.length > 0) { intoMode = 1; intoF64 = parsed; }
                    else intoMode = 2;
                }
                const hasNpcId = Number.isInteger(row.npc) && row.npc >= -2147483648 && row.npc <= 2147483647;
                nativeEngine.addTownSpur(
                    townKey, hasNpcId, hasNpcId ? row.npc : 0,
                    hasAt, hasAt ? rawAt[0] : 0, hasAt ? rawAt[1] : 0, hasAt ? rawAt[2] : 0,
                    backF64, intoMode, intoF64
                );
            }
        }
        for (const [spotId, row] of Object.entries(loadedTable.ways || {})) {
            if (!row || !Array.isArray(row.out) || row.out.length < 6 || !addon.botTravelWaysTownName(String(row.town || ''))) continue;
            const outF64 = finiteFlatStride3(row.out);
            if (!outF64 || outF64.length < 6) continue;
            const hasBack = Boolean(row.back);
            const backF64 = hasBack ? (finiteFlatStride3(row.back) || EMPTY_F64) : EMPTY_F64;
            const packed = packSpurs(row.spurs, true);
            nativeEngine.addWay(spotId, row.town, outF64, hasBack, backF64, packed.flat, packed.lens);
        }
        nativeTableRef = loadedTable;
    } catch (error) {
        nativeEngine.clear();
        nativeTableRef = null;
        throw error;
    }
    return nativeEngine;
}

function load() {
    if (table !== undefined) return table;
    try {
        table = JSON.parse(fs.readFileSync(file, 'utf8'));
    } catch (error) {
        FailureLog.note('TownWays.load', error);
        table = null;
    }
    return table;
}

function decode(flat) {
    const points = [];
    for (let i = 0; i + 2 < flat.length; i += 3) {
        points.push(Object.freeze({ locX: flat[i], locY: flat[i + 1], locZ: flat[i + 2] }));
    }
    return Object.freeze(points);
}

function spursOfTown(townKey) {
    if (!townSpurs.has(townKey)) {
        const rows = load()?.towns?.[townKey]?.spurs || [];
        const back = Object.freeze(rows.map((spur) => decode(spur.points)));
        const into = Object.freeze(rows.map((row, i) => (!row.toNpc ? Object.freeze(back[i].slice().reverse())
            : row.toNpc.length ? decode(row.toNpc) : null)));
        const npcs = Object.freeze(rows.map((row, i) => (row.at ? decode(row.at)[0] : back[i][0])));
        townSpurs.set(townKey, { back, into, npcs });
    }
    return townSpurs.get(townKey);
}

function way(spotId) {
    const id = String(spotId);
    if (ways.has(id)) return ways.get(id);
    const loaded = load();
    const row = loaded?.ways?.[id] || null;
    const townName = row ? addon.botTravelWaysTownName(String(row.town || '')) : null;
    let decoded = null;
    if (row && Array.isArray(row.out) && row.out.length >= 6 && townName) {
        const engine = ensureNativeEngine(loaded);
        const out = decode(row.out);
        const town = spursOfTown(row.town);
        decoded = Object.freeze({
            spotId: id,
            townKey: row.town,
            townName,
            start: out[0],
            out,
            back: row.back ? decode(row.back) : Object.freeze(out.slice().reverse()),
            spurs: Object.freeze((row.spurs || []).map((spur) => decode(spur.points))),
            townSpurs: town.back,
            npcs: town.npcs,
            into: Object.freeze(town.into.map((spur) => (spur ? Object.freeze([...out, ...spur.slice(1)]) : null)))
        });
        const idx = engine ? engine.lookupWayIdx(id) : null;
        if (idx !== null && idx !== undefined) nativeWayIndices.set(decoded, { engineTable: loaded, idx });
    }
    ways.set(id, decoded);
    return decoded;
}

const atStart = (w, to) => !!w && !!to && addon.botTravelWaysAtStart(
    w.start.locX, w.start.locY, w.start.locZ, Number(to.locX), Number(to.locY), Number(to.locZ)
);

function wayInto(w, to) {
    if (!to) return w.out;
    const nativeRef = nativeWayIndices.get(w);
    if (nativeRef && nativeEngine && nativeRef.engineTable === nativeTableRef) {
        const idx = nativeEngine.wayIntoIdx(nativeRef.idx, true, Number(to.locX), Number(to.locY), Number(to.locZ));
        return idx >= 0 ? w.into[idx] : w.out;
    }
    if (!w.npcs || !w.into) return w.out;
    const hasInto = new Uint8Array(w.into.length);
    for (let i = 0; i < w.into.length; i++) hasInto[i] = w.into[i] ? 1 : 0;
    const idx = addon.botTravelWaysPickIntoIdx(flattenPoints(w.npcs), hasInto, Number(to.locX), Number(to.locY), Number(to.locZ));
    return idx >= 0 ? w.into[idx] : w.out;
}

function serviceRoute(townName, from, npc) {
    if (!from || !npc || !Number.isInteger(npc.npcSelfId)) return null;
    const key = addon.botTravelWaysTownKey(String(townName || ''));
    const loaded = load();
    if (!key || !Object.prototype.hasOwnProperty.call(loaded?.towns || {}, key)) return null;
    const engine = ensureNativeEngine(loaded);
    const flatRoute = engine?.serviceRoute(
        key, Number(from.locX), Number(from.locY), Number(from.locZ),
        npc.npcSelfId, Number(npc.locX), Number(npc.locY), Number(npc.locZ)
    );
    if (!flatRoute || flatRoute.length < 3) return null;
    const points = new Array(flatRoute.length / 3);
    for (let i = 0, j = 0; i + 2 < flatRoute.length; i += 3, j += 1) {
        points[j] = { locX: flatRoute[i], locY: flatRoute[i + 1], locZ: flatRoute[i + 2] };
    }
    return points;
}

function leadsCloser(w, to, from) {
    const end = w.out[w.out.length - 1];
    return addon.botTravelWaysLeadsCloser(Number(from.locX), Number(from.locY), Number(to.locX), Number(to.locY), end.locX, end.locY);
}

function reachedOn(points, from, firstReach = ARRIVAL) {
    if (!Array.isArray(points) || points.length === 0 || !from) return -1;
    return addon.botTravelWaysReachedOn(flattenPoints(points), Number(from.locX), Number(from.locY), Number(from.locZ), Number(firstReach));
}

function next(points, from) {
    if (!Array.isArray(points) || points.length === 0 || !from) return null;
    const pt = addon.botTravelWaysNext(flattenPoints(points), Number(from.locX), Number(from.locY), Number(from.locZ));
    if (!pt) return null;
    for (let i = 0; i < points.length; i++) {
        const p = points[i];
        if (Number(p.locX) === pt[0] && Number(p.locY) === pt[1] && Number(p.locZ) === pt[2]) return p;
    }
    return { locX: pt[0], locY: pt[1], locZ: pt[2] };
}

function wayPoint(w, from, outward, inTown = false, to = null) {
    if (!w || !from) return null;
    const nativeRef = nativeWayIndices.get(w);
    if (nativeRef && nativeEngine && nativeRef.engineTable === nativeTableRef) {
        const pt = nativeEngine.wayPointByIdx(
            nativeRef.idx, Number(from.locX), Number(from.locY), Number(from.locZ),
            Boolean(outward), Boolean(inTown), Boolean(to),
            to ? Number(to.locX) : 0, to ? Number(to.locY) : 0, to ? Number(to.locZ) : 0
        );
        return pt ? { locX: pt[0], locY: pt[1], locZ: pt[2] } : null;
    }
    const points = outward ? wayInto(w, to) : w.back;
    if (!points || !points.length) return null;
    const packed = packSpurs(outward ? w.spurs : w.townSpurs, false);
    const pt = addon.botTravelWaysWayPointSlice(
        flattenPoints(points), packed.flat, packed.lens,
        Number(from.locX), Number(from.locY), Number(from.locZ), Boolean(outward), Boolean(inTown)
    );
    return pt ? { locX: pt[0], locY: pt[1], locZ: pt[2] } : null;
}

function useFile(nextFile = DEFAULT_FILE) { file = nextFile; reset(); }

function reset() {
    table = undefined;
    ways.clear();
    townSpurs.clear();
    nativeTableRef = null;
    if (nativeEngine) nativeEngine.clear();
}

module.exports = { way, atStart, wayInto, serviceRoute, leadsCloser, reachedOn, next, wayPoint, useFile, reset, ARRIVAL, JOIN, FLOOR, SPUR_ENTRY, DEFAULT_FILE };
