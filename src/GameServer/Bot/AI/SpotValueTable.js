const fs = require('fs');
const path = require('path');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const Rewards = require('../Economy/SpotRewardExpectation');
const SpotIndex = require('./SpotIndex');
const DiagnosticConfig = require('../Population/PopulationConfig');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const NativeEval = require('./SpotValueNativeEvaluator');

// The world spot table: what an hour of solo hunting on a spot gives a bot of a
// role and level, with shots or without. By default it evaluates spots live on
// demand in Rust (`l2-spot-eval-core` via `SpotValueNativeEvaluator` +
// `l2-matchup-core`) over the compact spot composition catalog
// (`data/Bots/spot-reward-npcs.json`), with zero baked 20 MB table file and
// zero 34 MB SharedArrayBuffer. Unit tests may still pass synthetic JSON
// fixtures via `useFile(customPath)`.
const DEFAULT_FILE = path.resolve(__dirname, '../../../../data/Bots/spot-table.json');
const REWARD_FILE = NativeEval.REWARD_CATALOG_FILE;
let offlineSpots = null;

function offlineRewardSpot(spotId) {
    if (!offlineSpots) offlineSpots = new Map(JSON.parse(fs.readFileSync(REWARD_FILE, 'utf8')).rows.map(
        ([id, entries, adenaMin, adenaMax]) => [id, { id, npcEntries: entries.map(([selfId, count]) => ({ selfId, count })),
            rewards: { adenaMin, adenaMax } }]));
    return offlineSpots.get(String(spotId)) || null;
}

let table = null;
let customFile = null;
let testOverrides = null;
const bestRows = new Map();
const incomeRows = new Map();
const incomeBases = new Map();
// Four doubles and one index per cell, in typed arrays outside the V8 heap:
// at most 19 MiB per thread. The bound is cells, what the memory is; measured
// (one key per class line x level x shots): 388947 cells held, no drop
// at a scratch 1M bound. An entry cap of 256, from the role keys, read ~100%
// misses, 14 ms a read against 0.126.
const MAX_INCOME_BASE_CELLS = 524288;
let incomeBaseCells = 0;
// Cache use for the cold worker heartbeat; counted only with developer diagnostics.
// memoEvictions, incomeEvictions, baseEvictions count the oldest-row drops at their caps; resets the
// wholesale clears that dropped rows (catalog, table or rate change).
const stats = { memoHits: 0, memoMisses: 0, memoEvictions: 0, incomeEvictions: 0, baseEvictions: 0, resets: 0,
    bestHits: 0, bestMisses: 0, incomeHits: 0, incomeMisses: 0, spotIdRanks: 0 };
function countReset(rows) { DiagnosticConfig.developerDiagnostics && rows && (stats.resets += 1); }
function cachedRows() { return valueMemo.size + bestRows.size + incomeRows.size + incomeBases.size; }
function cacheStats() {
    return { memo: valueMemo.size, best: bestRows.size, income: incomeRows.size, bases: incomeBases.size,
        cells: incomeBaseCells, ...stats };
}
let incomeTable, incomeRates;
const EMPTY_SPOTS = [];
let spotSource = () => EMPTY_SPOTS;
let rewardSpots = EMPTY_SPOTS, rewardSpotCount = 0;
let rewardRevision = 0;
let nativeCacheEpoch = -1;
let catalogVersion = 0;
// Moves whenever the table's rows are dropped (spot catalog, rewards, rates, table file): a reader keeping
// values computed from the table keeps them while it holds (ShotStock.blessedPays, HuntCycle).
let tableRevision = 0;
const spoilLevels = new Map();

function useSpots(source) {
    spotSource = typeof source === 'function' ? source : () => source || EMPTY_SPOTS;
}

// rates: the profile the caller has just read (one rate read per call).
function refreshCatalog(rates) {
    const spots = spotSource() || EMPTY_SPOTS;
    const revision = Rewards.revision(rates);
    const nativeEpoch = table && table.native ? NativeEval.cacheEpoch() : nativeCacheEpoch;
    if (catalogMoved(spots) || revision !== rewardRevision || nativeEpoch !== nativeCacheEpoch) {
        if (catalogMoved(spots)) checkCatalog(spots);
        rewardSpots = spots; rewardSpotCount = spots.length;
        rewardRevision = revision;
        nativeCacheEpoch = nativeEpoch;
        catalogVersion++;
        dropRows();
        spoilLevels.clear();
    }
}

function catalogMoved(spots) {
    return spots !== rewardSpots || spots.length !== rewardSpotCount;
}

// The server's catalogue against the table's, one line per catalogue (a
// repeated one is not logged again): the hunting spots the table has no row
// set for (they get no value: a table of another catalogue, other geodata
// floors) and the geodata the table was measured on against the server's.
let catalogLine = null;
function checkCatalog(spots) {
    if (!spots.length) return;
    const t = load();
    let hunting = 0, missing = 0;
    for (const spot of spots) {
        if (spot.raidBoss === true) continue;
        hunting++;
        if (!t.spotIndex.has(String(spot.id))) missing++;
    }
    const tableGeodata = t.header.inputs?.geodata ?? null, serverGeodata = geodataProfile();
    const revision = t.header.revision ?? null;
    const line = `${revision}|${missing}|${hunting}|${tableGeodata}|${serverGeodata}`;
    if (line === catalogLine) return;
    catalogLine = line;
    const log = global.utils?.[missing || tableGeodata !== serverGeodata ? 'infoWarn' : 'infoSuccess'];
    log?.('SpotTable', '%d of %d catalogue spots missing from the spot table; geodata: table %s, server %s; table revision %s',
        missing, hunting, tableGeodata, serverGeodata, revision);
}

// The profile of the geodata pack the server stands on (its manifest's, the
// pack scripts/geodata-release.json names), or null without one. Read once:
// the pack changes only with a restart.
let geodataName;
function geodataProfile() {
    if (geodataName !== undefined) return geodataName;
    try {
        const directory = invoke('GameServer/Geodata/GeodataEngine').getGeodataDir(); // lazy: optional read once, at the first catalogue check (an offline table reader needs no geodata)
        geodataName = JSON.parse(fs.readFileSync(path.join(directory, '.l2solo-geodata-manifest.json'), 'utf8')).profile || null;
    } catch (_) { geodataName = null; }
    return geodataName;
}

// The table's computed rows go with the inputs they came from.
function dropRows() {
    tableRevision++;
    countReset(cachedRows());
    clearValueMemo(); bestRows.clear(); incomeRows.clear();
    clearIncomeBases();
    if (table) {
        table.spotRewardEntries.fill(undefined);
        table.spotLiveEntries.fill(undefined);
        if (table.spotRooms) table.spotRooms.fill(NaN);
        table.spotCatalogVersion = catalogVersion;
        if (table.bestExpByKit) table.bestExpByKit.clear();
        if (table.refLevelCache) table.refLevelCache.clear();
    }
}

// The Spoil level of the class a table key measured at a level (0 without
// Spoil): a spoiler line's own loot.
function roleSpoilLevel(role, level) {
    const key = `${role}|${level}`;
    if (!spoilLevels.has(key)) {
        const classId = roleClass(role, level);
        spoilLevels.set(key, classId === null ? 0 : Rewards.spoilSkillLevel({ level, stats: { classId } }));
    }
    return spoilLevels.get(key);
}
// value() is a pure function of the table, the rate profile and its four
// arguments; every bot of a role and level asks the same spots. One bounded
// answer per argument set, dropped when the table or the profile changes
// (ProgressionRates keeps one profile object while the rates are equal).
const MAX_VALUE_MEMO = 32768;
const valueMemo = new Map();
// ARCH-NOTE: PERF valueMemo's keys by slot, a ring in insertion order; valueMemoTail is the next
// slot to fill, at the cap the oldest row's, so the drop at the cap reads the oldest key here.
// Asking the Map for its first key walks every slot an earlier drop left empty (4.3 s per 131k
// drops at the cap).
const valueMemoOrder = [];
let valueMemoTail = 0;
function clearValueMemo() { valueMemo.clear(); valueMemoOrder.length = 0; valueMemoTail = 0; }
// The Map holds a key's slot; the row lives at that slot as 14 numbers in a slab and a flag
// byte. A new row drops the key filed at its slot, so a slot holds its key's row while the key
// lives. At the cap (x10, 24k real rows) the memo held 7.0 MB of the cold worker heap
// with object rows, 1.0 MB so, plus the slab's 3 MB outside the JS heap (arrayBuffers). The ring fills
// its slots in order before it wraps, so the slab grows by doubling and a small memo stays small.
const ROW_NUMBERS = 14;
const NO_ROW = 1, NO_STACKS = 2, NO_REWARDS = 4;
const ADENA = 4, LOOT = 7, SHOTS = 8, POTIONS = 9, PRODUCTION = 12;
let memoNumbers = new Float64Array(0), memoFlags = new Uint8Array(0);
function growSlab() {
    const rows = Math.min(MAX_VALUE_MEMO, Math.max(1024, memoFlags.length * 2));
    const numbers = new Float64Array(rows * ROW_NUMBERS), flags = new Uint8Array(rows);
    numbers.set(memoNumbers);
    flags.set(memoFlags);
    memoNumbers = numbers;
    memoFlags = flags;
}
function storeRow(slot, row) {
    if (slot >= memoFlags.length) growSlab();
    if (!row) { memoFlags[slot] = NO_ROW; return; }
    const n = memoNumbers, at = slot * ROW_NUMBERS;
    n[at] = row.kills; n[at + 1] = row.deaths; n[at + 2] = row.exp; n[at + 3] = row.sp; n[at + ADENA] = row.adena;
    n[at + 5] = row.dropLoot; n[at + 6] = row.spoilLoot; n[at + LOOT] = row.loot; n[at + SHOTS] = row.shots;
    n[at + POTIONS] = row.potions; n[at + 10] = row.stacks ?? 0; n[at + 11] = row.busyShare;
    n[at + PRODUCTION] = row.production ?? NaN; n[at + 13] = row.load;
    memoFlags[slot] = (row.stacks === null ? NO_STACKS : 0) | (row.rewardSource === 'npc_rewards' ? 0 : NO_REWARDS);
}
// A fresh row of computeValue's shape and key order, or null.
function rowAt(slot) {
    const flags = memoFlags[slot];
    if (flags & NO_ROW) return null;
    const n = memoNumbers, at = slot * ROW_NUMBERS;
    return { kills: n[at], deaths: n[at + 1], exp: n[at + 2], sp: n[at + 3], adena: n[at + ADENA], dropLoot: n[at + 5],
        spoilLoot: n[at + 6], loot: n[at + LOOT], rewardSource: flags & NO_REWARDS ? 'unavailable' : 'npc_rewards',
        shots: n[at + SHOTS], potions: n[at + POTIONS], stacks: flags & NO_STACKS ? null : n[at + 10], load: n[at + 13],
        busyShare: n[at + 11], production: Number.isNaN(n[at + PRODUCTION]) ? null : n[at + PRODUCTION] };
}
let valueMemoTable = null, valueMemoRates = null;
function refreshValueMemo(t, rates) {
    if (t !== valueMemoTable || rates !== valueMemoRates) {
        countReset(valueMemo.size);
        clearValueMemo();
        valueMemoTable = t;
        valueMemoRates = rates;
    }
}
function clearIncomeBases() { incomeBases.clear(); incomeBaseCells = 0; }

// A curve with no value at a gap (no curve spot hunts there) takes the
// nearest higher gap's value, else the nearest lower one.
function filled(values, neutral) {
    const out = values.slice();
    for (let i = 0; i < out.length; i++) {
        if (out[i] !== null) continue;
        let j = i + 1;
        while (j < out.length && values[j] === null) j++;
        if (j < out.length) { out[i] = values[j]; continue; }
        j = i - 1;
        while (j >= 0 && values[j] === null) j--;
        out[i] = j >= 0 ? values[j] : neutral;
    }
    return out;
}

function roleSlot(t, role) {
    return t.roleIndex.get(typeof role === 'string' ? role : `${role}`);
}

// A spot's index in the table, by its own id or by the id of a cell piece it
// took in (SpotIndex.spotById over the server's catalogue: a spotId saved
// before the cut names the spot that holds its field now), or undefined.
function spotSlot(t, spotId) {
    const key = typeof spotId === 'string' ? spotId : `${spotId}`;
    const own = t.spotIndex.get(key);
    if (own !== undefined) return own;
    const named = SpotIndex.spotById(spotSource() || EMPTY_SPOTS, key)?.id;
    return named === undefined ? undefined : t.spotIndex.get(String(named));
}

// The table key of a bot. A table by class lines (header roleLines):
// its class's line (a third class its second's; a base or first
// class the line of its role's alias when that line holds the class, else
// the first line that does; a split-kit first class its future second
// class's line). An older table by roles: BotRoles.tableRoleFor.
function roleFor(state = {}) {
    const role = BotRoles.tableRoleFor(state);
    const inputs = load().header.inputs;
    if (!inputs.roleLines) return role;
    const classId = state.stats?.classId ?? state.classId ?? null;
    const future = BotRoles.kitClassId({ classId, characterId: state.characterId });
    return lineOf(inputs, future ?? BotRoles.roleClassId(classId), role);
}

function lineOf(inputs, classId, role) {
    if (!Number.isInteger(classId)) return role;
    if (inputs.roleClasses[classId]) return String(classId);
    const own = inputs.roleLines[role];
    if (own && inputs.roleClasses[own]?.includes(classId)) return own;
    return load().roles.find((line) => inputs.roleClasses[line]?.includes(classId)) || role;
}

// A row's shots state: 0 none, 1 the weapon's shots (true), 2 Blessed
// Spiritshot (the generator's SHOTS; a table before it has no 2).
function shotKey(shots) {
    return shots === 2 ? 2 : shots ? 1 : 0;
}

// The rows as columns: a JSON row is an array of ~22 numbers with two
// nested arrays, ~61 MB of JS objects per thread (10-30 heap snapshot);
// packed they are typed arrays with the same values. cells[spot * width +
// cell]: the row's index or -1; numbers: its fields at index * fields (mix and
// gate NaN; a null field 0, as it read in arithmetic, a null stacks NaN, read
// as unknown); gates: its gate per gap; gateShares: its admitted share per
// gap (null for a table before the column); mix: [selfId, share, ...] from
// mixStart[index] to mixStart[index + 1]. Hot paths index directly by row
// index (tableRowIndex, gateGapIndex, killGapFactorAt, productionCapAt) with
// zero subarray views.
// All columns are views of one SharedArrayBuffer (~34 MB), written once here
// before any worker sees it: the cold and clan workers attach it (attachShared)
// instead of holding their own ~33 MB copy.
function packRows(raw) {
    const fields = raw.rowFields.length, gaps = raw.gaps.length;
    const mixField = raw.rowFields.indexOf('mix'), gateField = raw.rowFields.indexOf('gate');
    const gateShareField = raw.rowFields.indexOf('gateShare');
    const stacksField = raw.rowFields.indexOf('stacks');
    const width = raw.rows.reduce((most, cells) => Math.max(most, cells?.length || 0), 0);
    let count = 0, mixLength = 0;
    for (const cells of raw.rows) for (const row of cells || []) if (row) {
        count += 1;
        if (mixField >= 0 && Array.isArray(row[mixField])) mixLength += row[mixField].length;
    }
    const layout = { width, fields, gaps, count, spots: raw.rows.length, mixLength,
        gates: gateField >= 0, gateShares: gateShareField >= 0 };
    const rows = rowViews(new SharedArrayBuffer(rowBytes(layout)), layout);
    const { cells, numbers, gates, gateShares, hasGate, mix, mixStart } = rows;
    cells.fill(-1);
    numbers.fill(NaN);
    let index = 0, at = 0;
    for (let spot = 0; spot < raw.rows.length; spot++) {
        const spotCells = raw.rows[spot];
        if (!spotCells) continue;
        const cellBase = spot * width;
        for (let cell = 0; cell < spotCells.length; cell++) {
            const row = spotCells[cell];
            if (!row) continue;
            cells[cellBase + cell] = index;
            const numBase = index * fields;
            for (let field = 0; field < fields; field++) {
                if (field === mixField || field === gateField || field === gateShareField) continue;
                const val = row[field];
                if (val === undefined) continue;
                numbers[numBase + field] = val === null ? (field === stacksField ? NaN : 0) : val;
            }
            if (gates && Array.isArray(row[gateField])) {
                hasGate[index] = 1;
                const gateRow = row[gateField], gateBase = index * gaps;
                for (let gap = 0; gap < gaps; gap++) gates[gateBase + gap] = Number(gateRow[gap]) || 0;
            }
            if (gateShares && Array.isArray(row[gateShareField])) {
                const shareRow = row[gateShareField], gateBase = index * gaps;
                for (let gap = 0; gap < gaps; gap++) gateShares[gateBase + gap] = Number(shareRow[gap]) || 0;
            }
            mixStart[index] = at;
            if (mixField >= 0 && Array.isArray(row[mixField])) {
                const mixRow = row[mixField];
                for (let m = 0; m < mixRow.length; m++) mix[at++] = mixRow[m];
            }
            index += 1;
        }
    }
    mixStart[count] = at;
    return rows;
}

// The columns' order in the buffer: doubles first (8-byte aligned), then the
// int32 indexes, then the gate flags. numbers at offset 0 (rowIndex).
function rowColumns(layout) {
    const { width, fields, gaps, count, spots, mixLength } = layout;
    return [['numbers', Float64Array, count * fields],
        ['gates', Float64Array, layout.gates ? count * gaps : -1],
        ['gateShares', Float64Array, layout.gateShares ? count * gaps : -1],
        ['mix', Float64Array, mixLength],
        ['cells', Int32Array, spots * width],
        ['mixStart', Int32Array, count + 1],
        ['hasGate', Uint8Array, count]];
}
function rowBytes(layout) {
    let bytes = 0;
    for (const [, Type, length] of rowColumns(layout)) if (length >= 0) bytes += length * Type.BYTES_PER_ELEMENT;
    return bytes;
}
function rowViews(buffer, layout) {
    const rows = { width: layout.width, fields: layout.fields, gaps: layout.gaps, layout, buffer };
    let offset = 0;
    for (const [name, Type, length] of rowColumns(layout)) {
        if (length < 0) { rows[name] = null; continue; }
        rows[name] = new Type(buffer, offset, length);
        offset += length * Type.BYTES_PER_ELEMENT;
    }
    return rows;
}

// The row index of a spot's cell (spot index s, cell r * shots + shots slot), or -1.
function tableRowIndex(t, s, cell) {
    const rows = t.rows, index = rows.cells[s * rows.width + cell];
    return index >= 0 ? index : -1;
}

// The table as it crosses to a worker (workerData.spotTable): the packed rows'
// buffer and layout plus the small parts (~0.7 MB as JSON: header, spots,
// curves by band, kit surface) a structured clone copies. Built once per file
// on the thread that parses it; a worker that attached one never reads the file.
let shared = null;
function describe(raw) {
    // A role without any measured curve keeps its rows' values at every gap.
    const neutral = Object.fromEntries(raw.curveFields.map((name) => [name, raw.gaps.map(() => (name === 'deaths' ? 0 : 1))]));
    const maxBand = Math.max(0, ...raw.spots.map((spot) => Math.floor(spot[1] / raw.header.inputs.bandLevels)));
    // curves[role][band]: every band takes its own curve, else the nearest
    // measured band of the role, lower first.
    const curves = raw.roles.map((role) => {
        const measured = raw.curves[role] || {};
        const byBand = new Map(Object.entries(measured).map(([band, curve]) => [Number(band), Object.fromEntries(
            raw.curveFields.map((name) => [name, filled(curve[name], name === 'deaths' ? 0 : 1)]))]));
        const out = [];
        for (let band = 0; band <= maxBand; band++) {
            let curve = null;
            for (let distance = 0; !curve && distance <= maxBand + 1; distance++) {
                curve = byBand.get(band - distance) || byBand.get(band + distance) || null;
            }
            out.push(curve || neutral);
        }
        return out;
    });
    const rows = packRows(raw);
    return { version: 1, header: raw.header, roles: raw.roles, spots: raw.spots, shots: raw.shots,
        rowFields: raw.rowFields, gaps: raw.gaps, kitSurface: raw.kitSurface || null, maxBand, curves,
        rows: { buffer: rows.buffer, layout: rows.layout } };
}

function serializeOverrides(overrides) {
    if (!overrides) return null;
    return {
        onlySpots: overrides.onlySpots ? [...overrides.onlySpots] : null,
        potionsPerKill: overrides.potionsPerKill ?? null
    };
}

function deserializeOverrides(raw) {
    if (!raw || typeof raw !== 'object') return null;
    const onlySpots = Array.isArray(raw.onlySpots) && raw.onlySpots.length
        ? new Set(raw.onlySpots.map(String))
        : null;
    const potionsPerKill = raw.potionsPerKill !== null && raw.potionsPerKill !== undefined
        && Number.isFinite(Number(raw.potionsPerKill))
        ? Number(raw.potionsPerKill)
        : null;
    if (!onlySpots && potionsPerKill === null) return null;
    return { onlySpots, potionsPerKill };
}

function validDescriptor(d) {
    if (d?.version === 2 && d.mode === 'native') return true;
    return d?.version === 1 && d.rows?.buffer instanceof SharedArrayBuffer && d.rows.layout
        && d.rows.buffer.byteLength === rowBytes(d.rows.layout) && Array.isArray(d.roles) && Array.isArray(d.spots)
        && Array.isArray(d.rowFields) && Array.isArray(d.gaps) && Array.isArray(d.curves) && d.header?.inputs;
}

function loadNativeTable() {
    const catalog = NativeEval.loadCatalog();
    const roleList = NativeEval.roles();
    const roleClasses = NativeEval.roleClasses();
    const roleIndex = new Map(roleList.map((role, index) => [role, index]));
    for (const [alias, line] of Object.entries(NativeEval.ROLE_LINES)) {
        if (roleIndex.has(line)) roleIndex.set(alias, roleIndex.get(line));
    }
    const onlySpots = testOverrides?.onlySpots || null;
    const spotRecs = onlySpots
        ? catalog.spots.filter((rec) => onlySpots.has(rec.id))
        : catalog.spots;
    const spotCount = spotRecs.length;
    const spots = new Array(spotCount);
    const spotLevels = new Float64Array(spotCount);
    const spotIndex = new Map();
    const spotsByLevel = new Map();
    for (let i = 0; i < spotCount; i++) {
        const rec = spotRecs[i];
        spots[i] = [rec.id, rec.avgLevel, rec.density];
        spotLevels[i] = rec.avgLevel;
        spotIndex.set(rec.id, i);
        if (!rec.soloExcluded) {
            let bucket = spotsByLevel.get(rec.avgLevel);
            if (!bucket) {
                bucket = [];
                spotsByLevel.set(rec.avgLevel, bucket);
            }
            bucket.push(i);
        }
    }
    // Order each level bucket by descending spawn density so best() hits high-yield
    // spots first and prunes low-yield spots early via expUpperBoundFromBundle.
    for (const bucket of spotsByLevel.values()) {
        bucket.sort((a, b) => (spotRecs[b].density - spotRecs[a].density) || (a - b));
    }
    return {
        native: true,
        header: {
            schema: 2,
            mode: 'native',
            revision: 'native-rust',
            inputs: {
                geodata: catalog.geodata,
                bandLevels: NativeEval.BAND_LEVELS,
                maxLevel: NativeEval.MAX_LEVEL,
                roleLines: NativeEval.ROLE_LINES,
                roleClasses
            }
        },
        roles: roleList,
        roleIndex,
        spotIndex,
        spots,
        spotRecs,
        spotLevels,
        spotsByLevel,
        bestExpByKit: new Map(),
        refLevelCache: new Map(),
        spotRooms: new Float64Array(spotCount).fill(NaN),
        shotsSlots: new Int32Array([0, 1, 2]),
        shotsCount: 3,
        bandLevels: NativeEval.BAND_LEVELS,
        maxLevel: NativeEval.MAX_LEVEL,
        kitSurface: null,
        maxBand: 0,
        spotCatalogVersion: -1,
        spotRewardEntries: Array.from({ length: spotCount }),
        spotLiveEntries: Array.from({ length: spotCount })
    };
}

function liveSpotAt(t, s) {
    if (t.spotCatalogVersion !== catalogVersion) {
        t.spotCatalogVersion = catalogVersion;
        t.spotRewardEntries.fill(undefined);
        t.spotLiveEntries.fill(undefined);
        if (t.spotRooms) t.spotRooms.fill(NaN);
    }
    let live = t.spotLiveEntries[s];
    if (live === undefined) {
        live = SpotIndex.spotById(rewardSpots, t.spots[s][0]) || null;
        t.spotLiveEntries[s] = live;
    }
    return live;
}

function spotRoomAt(t, s) {
    if (t.spotRooms) {
        if (t.spotCatalogVersion !== catalogVersion) {
            liveSpotAt(t, s);
        }
        const cached = t.spotRooms[s];
        if (cached === cached) return cached;
    }
    if (t.native) liveSpotAt(t, s);
    else spotMetaAt(t, s);
    const spot = t.spotLiveEntries[s] || { density: t.spots[s][2] };
    const room = (LevelingRoutes ||= invoke('GameServer/Bot/AI/LevelingRoutes')).roomForSpot(spot);
    if (t.spotRooms) t.spotRooms[s] = room;
    return room;
}

const PROD_CACHE_BITS = 15;
const PROD_CACHE_SIZE = 1 << PROD_CACHE_BITS;
const PROD_CACHE_SHIFT = 32 - PROD_CACHE_BITS;

function load() {
    if (table) return table;
    if (!customFile && !shared) {
        table = loadNativeTable();
        return table;
    }
    if (!shared) {
        const raw = JSON.parse(fs.readFileSync(customFile, 'utf8'));
        shared = describe(raw);
    }
    const d = shared;
    const field = (fields, name) => {
        const index = fields.indexOf(name);
        if (index < 0) throw new Error(`spot table: missing field ${name}`);
        return index;
    };
    const roleIndex = new Map(d.roles.map((role, index) => [role, index]));
    // A table by class lines answers a role name by its alias line.
    for (const [alias, line] of Object.entries(d.header.inputs?.roleLines || {})) {
        if (roleIndex.has(line)) roleIndex.set(alias, roleIndex.get(line));
    }
    const spotIndex = new Map(d.spots.map((spot, index) => [String(spot[0]), index]));
    const rowFields = d.rowFields;
    const shotsIndex = new Map(d.shots.map((shots, index) => [shotKey(shots), index]));
    const shotsSlots = new Int32Array([-1, -1, -1]);
    for (const [k, index] of shotsIndex) shotsSlots[k] = index;
    const rows = rowViews(d.rows.buffer, d.rows.layout);
    const minGapField = field(rowFields, 'minGap');
    const spotCount = d.spots.length;
    const spotLevels = new Float64Array(spotCount);
    const spotMinGaps = new Float64Array(spotCount);
    const cells = rows.cells, numbers = rows.numbers, width = rows.width, fields = rows.fields;
    for (let s = 0; s < spotCount; s++) {
        spotLevels[s] = d.spots[s][1];
        let minG = Infinity;
        const base = s * width;
        for (let c = 0; c < width; c++) {
            const idx = cells[base + c];
            if (idx >= 0) {
                const mg = numbers[idx * fields + minGapField];
                if (mg < minG) minG = mg;
            }
        }
        spotMinGaps[s] = minG;
    }
    const gaps = d.gaps;
    const gapLastIdx = gaps.length - 1;
    const gapFirst = gapLastIdx >= 0 ? gaps[0] : 0;
    const gapLast = gapLastIdx >= 0 ? gaps[gapLastIdx] : 0;
    const gapStep = gapLastIdx >= 1 ? gaps[1] - gapFirst : 0;
    let gapUniform = Number.isFinite(gapStep) && gapStep > 0 && Number.isFinite(gapLast - gapFirst);
    for (let i = 2; gapUniform && i <= gapLastIdx; i++) {
        if (gaps[i] - gaps[i - 1] !== gapStep) gapUniform = false;
    }
    table = {
        header: d.header,
        roles: d.roles,
        roleIndex,
        spotIndex,
        spots: d.spots,
        spotLevels,
        spotMinGaps,
        rows,
        curves: d.curves,
        kitSurface: d.kitSurface,
        maxBand: d.maxBand,
        gaps,
        gapFirst,
        gapLastIdx,
        gapLast,
        gapStep,
        gapUniform,
        shotsIndex,
        shotsCount: shotsIndex.size,
        shotsSlots,
        bandLevels: d.header.inputs.bandLevels,
        maxLevel: d.header.inputs.maxLevel,
        spotCatalogVersion: -1,
        spotRewardEntries: Array.from({ length: spotCount }),
        spotLiveEntries: Array.from({ length: spotCount }),
        prodCacheKeys: new Int32Array(PROD_CACHE_SIZE).fill(-1),
        prodCacheIds: new Int32Array(PROD_CACHE_SIZE),
        prodCacheVals: new Float64Array(PROD_CACHE_SIZE),
        f: {
            minGap: minGapField, refGap: field(rowFields, 'refGap'), kph: field(rowFields, 'kph'),
            busy: field(rowFields, 'busy'), deaths: field(rowFields, 'deaths'), exp: field(rowFields, 'exp'),
            sp: field(rowFields, 'sp'), adena: field(rowFields, 'adena'), loot: field(rowFields, 'loot'),
            shots: field(rowFields, 'shots'), potions: field(rowFields, 'potions'),
            stacks: rowFields.indexOf('stacks'),
            // The hunt cycle columns (cycle); a table before them has none.
            fight: rowFields.indexOf('fight'), rest: rowFields.indexOf('rest'), taken: rowFields.indexOf('taken'),
            spellTaken: rowFields.indexOf('spellTaken'),
            // Per-mob rows (pull, cap, mix); a table before them counts fights.
            pull: rowFields.indexOf('pull'), cap: rowFields.indexOf('cap'), mix: rowFields.indexOf('mix'),
            // The gate per curve gap (cap and admitted mix); a table before it reads the reference's.
            // gateShare: per gap, the admitted part of the masked species' production; a table before it 1.
            gate: rowFields.indexOf('gate'), gateShare: rowFields.indexOf('gateShare'),
            hpLost: rowFields.indexOf('hpLost'), mpLost: rowFields.indexOf('mpLost')
        }
    };
    return table;
}

// The table for a worker (main: ColdSimulationCoordinator, ClanPlanningCoordinator).
// In default live Rust mode this returns a tiny metadata descriptor (~40 bytes)
// with zero SharedArrayBuffer allocation.
function sharedDescriptor() {
    const t = load();
    if (t.native) {
        return { version: 2, mode: 'native', overrides: serializeOverrides(testOverrides) };
    }
    return shared;
}

// A worker takes main's table (workerData.spotTable) at boot, before its first read.
function attachShared(descriptor) {
    if (!validDescriptor(descriptor)) throw new Error('Invalid shared spot table descriptor');
    if (descriptor.version === 2 && descriptor.mode === 'native') {
        customFile = null;
        shared = null;
        table = null;
        testOverrides = deserializeOverrides(descriptor.overrides);
        NativeEval.clearCaches();
        dropRows();
        return;
    }
    if (shared?.rows.buffer === descriptor.rows.buffer) return;
    customFile = null;
    testOverrides = null;
    shared = descriptor;
    table = null;
    dropRows();
}

// A curve's value using precomputed interpolation (idx, frac): frac === -Infinity
// selects the clamped endpoint values[idx] directly; otherwise linear between
// values[idx] and values[idx + 1].
function interp(values, idx, frac) {
    return frac === -Infinity ? values[idx] : values[idx] + (values[idx + 1] - values[idx]) * frac;
}
function ratioInterp(values, rIdx, rFrac, gIdx, gFrac) {
    const reference = interp(values, rIdx, rFrac);
    return reference > 0 ? interp(values, gIdx, gFrac) / reference : 1;
}

// Loot does not grow in proportion to the drop rate (a group stops at 100%
// and then drops one item): the spot keeps its loot at drop rate 10 and 50
// over rate x its loot at rate 1; other rates take the log-linear blend.
function lootRateFactor(spot, dropRate) {
    const [, , , , , at10, at50] = spot;
    if (!(dropRate > 1)) return 1;
    if (dropRate <= 10) return 1 + (at10 - 1) * Math.log10(dropRate);
    if (dropRate <= 50) return at10 + (at50 - at10) * Math.log(dropRate / 10) / Math.log(5);
    return at50;
}

const expGapFactor = require('../../Progression/MobExperience').gapFactor;
const NpcIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');

// What one hour of solo hunting gives: kills, deaths, exp, SP, adena, loot at
// the NPC buy-back, shots and potions used, and the share of the hour spent in
// combat and recovery (the bots' own records count only that share), and the
// mobs per hour the spawns it may fight give back (production: what a crowd
// of hunters shares, huntShare; null without production data). Null when the
// spot or role is unknown or the bot finds no target it may fight alone there
// at this level. spotId: a spot's own id or a piece's it took in (spotSlot).
function value(spotId, role, level, shots = true, rewardOptions = {}) {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    refreshValueMemo(t, rates);
    const spoilLevel = t.native ? (NativeEval.normalizeLevel(level, t.maxLevel) ?? level) : level;
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, spoilLevel);
    // Callers own the result: a fresh row.
    return rowAt(memoValue(t, rates, spotId, role, level, shots, skill));
}

// The memo key: one small integer for a known spot, role, an integer level
// and spoil skill (no string per call); any other argument set keeps the
// five-part string. Each part is read as its string, as the string key reads
// it ("5" and 5 share one row), so both forms name the same rows: one Map,
// the same entries and the same oldest-first eviction. Levels below 128
// (80 is the top) and Spoil levels below 32 keep the key of 31 class lines
// over ~1600 spots under MEMO_MAX_KEY.
const MEMO_LEVELS = 128, MEMO_SKILLS = 32, MEMO_MAX_KEY = 2 ** 30;
function memoPart(value, limit) {
    if (typeof value === 'number') return Number.isInteger(value) && value >= 0 && value < limit ? value : -1;
    const text = `${value}`, number = Number(text);
    return Number.isInteger(number) && number >= 0 && number < limit && `${number}` === text ? number : -1;
}
function memoKeyResolved(t, s, r, spotId, role, level, shots, skill) {
    const l = memoPart(level, MEMO_LEVELS), k = memoPart(skill, MEMO_SKILLS);
    if (s !== undefined && r !== undefined && l >= 0 && k >= 0) {
        const key = (((s * t.roles.length + r) * 3 + shotKey(shots)) * MEMO_LEVELS + l) * MEMO_SKILLS + k;
        if (key < MEMO_MAX_KEY) return key;
    }
    return `${spotId}\u0000${role}\u0000${level}\u0000${shotKey(shots)}\u0000${skill}`;
}
// The slot of the argument set's row; valid until the next memoValue call.
// known: as computeValueResolved's.
function memoValueResolved(t, rates, s, r, spotId, role, level, shots, skill, known = undefined) {
    const key = memoKeyResolved(t, s, r, spotId, role, level, shots, skill);
    let slot = valueMemo.get(key);
    if (slot === undefined) {
        DiagnosticConfig.developerDiagnostics && (stats.memoMisses += 1);
        const row = s === undefined || r === undefined ? null
            : computeValueResolved(t, rates, s, r, level, shots, skill, known);
        slot = valueMemoTail;
        valueMemoTail = (valueMemoTail + 1) % MAX_VALUE_MEMO;
        const dropped = valueMemoOrder[slot];
        if (dropped !== undefined && valueMemo.delete(dropped)) DiagnosticConfig.developerDiagnostics && (stats.memoEvictions += 1);
        valueMemoOrder[slot] = key;
        storeRow(slot, row);
        valueMemo.set(key, slot);
    } else DiagnosticConfig.developerDiagnostics && (stats.memoHits += 1);
    return slot;
}
function memoValue(t, rates, spotId, role, level, shots, skill, known = undefined) {
    return memoValueResolved(t, rates, spotSlot(t, spotId), roleSlot(t, role), spotId, role, level, shots, skill, known);
}

// A row's gate gap index at a bot's level gap (the generator's gapGate,
// measured at the curve gaps; combat reads it at or above the row's minGap):
// index i in [0, t.gaps.length - 1] with positive gate value, or -1 when the
// bot may fight none. Caller verifies t.f.gate >= 0 && t.rows.hasGate[rowIdx].
function gateGapIndex(t, gateBase, gap) {
    const gaps = t.gaps, gates = t.rows.gates;
    let i = t.gapLastIdx;
    if (i < 0) return -1;
    if (t.gapUniform) {
        if (gap <= t.gapFirst) i = 0;
        else if (gap < t.gapLast) {
            i = Math.floor((gap - t.gapFirst) / t.gapStep);
            while (i > 0 && gaps[i] > gap) i--;
            while (i < t.gapLastIdx && gaps[i + 1] <= gap) i++;
        }
    } else {
        while (i > 0 && gaps[i] > gap) i--;
    }
    // Between a closed gap and an open one, the row's own minGap already
    // says the bot hunts: the open one's.
    let value = gates[gateBase + i];
    if ((value === 0 || value !== value) && gap > gaps[i] && i < t.gapLastIdx) value = gates[gateBase + (++i)];
    return value > 0 ? i : -1;
}
const ALL_SPECIES = 255;

// Per-spot reward metadata and packed production entries, cached per live spot
// object via WeakMap (GC'd automatically when spots rotate) and indexed by spot
// slot s on each table instance (invalidated whenever the spot catalog moves or
// base.npcEntries reference/length changes). Each summary carries a unique
// integer id so t.prodCacheIds stays an off-heap Int32Array with zero GC
// write barriers and zero retention of discarded base spot objects.
const EMPTY_F64 = new Float64Array(0);
let prodSummaries = new WeakMap();
let nextProdSummaryId = 0;
function allocateProdSummaryId() {
    if (nextProdSummaryId >= 0x7ffffffe) {
        nextProdSummaryId = 0;
        prodSummaries = new WeakMap();
        catalogVersion++;
        if (table) {
            table.prodCacheIds.fill(0);
            table.spotRewardEntries.fill(undefined);
            table.spotLiveEntries.fill(undefined);
            table.spotCatalogVersion = catalogVersion;
        }
    }
    return ++nextProdSummaryId;
}
function buildProdSummary(base) {
    const entries = base.npcEntries;
    const entriesLen = entries ? entries.length : 0;
    let count = 0;
    for (let i = 0; i < entriesLen; i++) {
        if (Number.isFinite(entries[i].production)) count++;
    }
    const id = allocateProdSummaryId();
    if (count === 0) {
        const summary = { id, base, entries, entriesLen, count: 0, totalCap: NaN, ids: EMPTY_F64, prods: EMPTY_F64, hasNaN: false };
        prodSummaries.set(base, summary);
        return summary;
    }
    const ids = new Float64Array(count);
    const prods = new Float64Array(count);
    let at = 0, total = 0, hasNaN = false;
    for (let i = 0; i < entriesLen; i++) {
        const entry = entries[i];
        const p = entry.production;
        if (!Number.isFinite(p)) continue;
        const npcId = Number(entry.selfId);
        if (Number.isNaN(npcId)) hasNaN = true;
        ids[at] = npcId;
        prods[at] = p;
        total += p;
        at++;
    }
    const summary = { id, base, entries, entriesLen, count, totalCap: total > 0 ? total : NaN, ids, prods, hasNaN };
    prodSummaries.set(base, summary);
    return summary;
}
function prodSummaryFor(base) {
    if (!base) return null;
    const held = prodSummaries.get(base);
    if (held && held.entries === base.npcEntries && held.entriesLen === (base.npcEntries ? base.npcEntries.length : 0)) {
        return held;
    }
    return buildProdSummary(base);
}
function spotMetaAt(t, s) {
    if (t.spotCatalogVersion !== catalogVersion) {
        t.spotCatalogVersion = catalogVersion;
        t.spotRewardEntries.fill(undefined);
        t.spotLiveEntries.fill(undefined);
    }
    let entry = t.spotRewardEntries[s];
    if (entry === undefined) {
        const spotId = t.spots[s][0];
        const live = SpotIndex.spotById(rewardSpots, spotId);
        t.spotLiveEntries[s] = live;
        entry = prodSummaryFor(live || offlineRewardSpot(spotId));
        t.spotRewardEntries[s] = entry;
        return entry;
    }
    if (entry !== null) {
        const base = entry.base;
        const entries = base.npcEntries;
        if (entry.entries !== entries || entry.entriesLen !== (entries ? entries.length : 0)) {
            entry = prodSummaryFor(base);
            t.spotRewardEntries[s] = entry;
        }
    }
    return entry;
}

// The spot a row's kills are priced on (Rewards): the species its bot killed
// in their measured shares (an entry's count is its share: the kill draw
// weighs by count), else the spot's spawns. One per row, so the reward
// memos hold it. User 10-29: a bot kills only what it may fight alone, so a
// spot's other mobs neither pay nor set the level gap.
// mask: the species of the mix the bot may fight at its gap (gateGapIndex).
// Only the measured species the spot spawns in this period count (a live spot
// of other spawns than the table's prices by its own spawns).
// Single bounded Map with a circular oldest-first eviction ring (matching
// valueMemoOrder): full SPOT_CACHE_LIMIT scan-resistant capacity, zero
// Map.delete() or Map.set() writes on cache hits, strictly <= SPOT_CACHE_LIMIT.
const SPOT_CACHE_LIMIT = 8192;
const killSpots = new Map();
const killSpotOrder = [];
let killSpotTail = 0;
function killSpotSet(key, held) {
    if (killSpots.has(key)) {
        killSpots.set(key, held);
        return;
    }
    const slot = killSpotTail;
    killSpotTail = (killSpotTail + 1) % SPOT_CACHE_LIMIT;
    const dropped = killSpotOrder[slot];
    if (dropped !== undefined) killSpots.delete(dropped);
    killSpotOrder[slot] = key;
    killSpots.set(key, held);
}
function maskedMixRangeKey(mix, start, end, mask) {
    let key = '';
    for (let at = start; at < end; at += 2) {
        if (mask & (1 << ((at - start) >>> 1))) {
            const share = at + 1 < end ? mix[at + 1] : undefined;
            key += `${mix[at]}:${share},`;
        }
    }
    return key;
}

function killSpotAt(t, rowIdx, s, mask = ALL_SPECIES) {
    const prod = spotMetaAt(t, s);
    const base = prod ? prod.base : null;
    if (t.f.mix < 0 || !base) return base;
    const mixStart = t.rows.mixStart[rowIdx], mixEnd = t.rows.mixStart[rowIdx + 1];
    if (mixEnd <= mixStart) return base;
    const entries = base.npcEntries;
    const entriesLen = entries ? entries.length : 0;
    // Keyed by the live spot too: its spawns of the period decide which of
    // the measured species are there now.
    const key = `${t.spots[s][0]}|${maskedMixRangeKey(t.rows.mix, mixStart, mixEnd, mask)}|${entriesLen}`;
    let held = killSpots.get(key);
    if (held && held.base === base && held.entries === entries) return held.spot;
    held = { base, entries, spot: Rewards.mixSpot(base, t.rows.mix.subarray(mixStart, mixEnd), mask) };
    killSpotSet(key, held);
    return held.spot;
}

// The mobs per hour the spawns of the species a bot may fight at its gap
// give back (their respawns), every spawn of them whole (combat multiplies by
// the admitted gate share). Returns a positive number or NaN when unavailable.
// Direct-indexed over the packed mix and per-spot production summary with a
// fixed-size direct-mapped typed-array cache on t (zero string keys, zero
// subarray/Set allocations, strictly bounded memory).
function productionCapAt(t, rowIdx, s, mask = ALL_SPECIES) {
    const prod = spotMetaAt(t, s);
    if (prod === null || prod.count === 0) return NaN;
    if (t.f.mix < 0) return prod.totalCap;
    const mixStart = t.rows.mixStart[rowIdx], mixEnd = t.rows.mixStart[rowIdx + 1];
    if (mixEnd <= mixStart) return prod.totalCap;
    if (mask === 0) return NaN;
    const cacheable = (mask & 255) === mask && rowIdx < 0x7fffff;
    let key = 0, slot = 0;
    const prodId = prod.id;
    if (cacheable) {
        key = (rowIdx << 8) | mask;
        slot = Math.imul(key, 2654435761) >>> PROD_CACHE_SHIFT;
        if (t.prodCacheKeys[slot] === key && t.prodCacheIds[slot] === prodId) {
            return t.prodCacheVals[slot];
        }
    }
    const ids = prod.ids, prods = prod.prods, count = prod.count;
    const mix = t.rows.mix;
    const pairs = ((mixEnd - mixStart) + 1) >>> 1;
    let cap = 0;
    if (!prod.hasNaN) {
        if (pairs < 31 && (mask & ((1 << pairs) - 1)) === ((1 << pairs) - 1)) {
            for (let i = 0; i < count; i++) {
                const id = ids[i];
                for (let at = mixStart; at < mixEnd; at += 2) {
                    if (mix[at] === id) {
                        cap += prods[i];
                        break;
                    }
                }
            }
        } else {
            for (let i = 0; i < count; i++) {
                const id = ids[i];
                for (let at = mixStart; at < mixEnd; at += 2) {
                    if ((mask & (1 << ((at - mixStart) >>> 1))) && mix[at] === id) {
                        cap += prods[i];
                        break;
                    }
                }
            }
        }
    } else {
        for (let i = 0; i < count; i++) {
            const id = ids[i];
            const idNaN = Number.isNaN(id);
            for (let at = mixStart; at < mixEnd; at += 2) {
                if (!(mask & (1 << ((at - mixStart) >>> 1)))) continue;
                const mid = mix[at];
                if (mid === id || (idNaN && Number.isNaN(mid))) {
                    cap += prods[i];
                    break;
                }
            }
        }
    }
    const result = cap > 0 ? cap : NaN;
    if (cacheable) {
        t.prodCacheKeys[slot] = key;
        t.prodCacheIds[slot] = prodId;
        t.prodCacheVals[slot] = result;
    }
    return result;
}

// The exp level-gap factor of a row's kills for a bot of level: the
// species' own factors (MobExperience) in their measured shares, else the
// spot's mean level's.
// Species levels by NPC id, per npc list (an array per row held ~56k arrays,
// 10 MB of the worker heap, 10-30 heap snapshot). Fast Int16Array table covers
// all standard C4 hunting NPC ids (< 16384) with Map fallback for out-of-range.
const SPECIES_FAST_LIMIT = 16384;
const speciesLevelFast = new Int16Array(SPECIES_FAST_LIMIT).fill(-1);
const speciesLevels = new Map();
let speciesNpcs = null;
let speciesNpcCount = -1;
function syncSpeciesLevels() {
    const npcs = DataCache.npcs;
    const count = npcs ? npcs.length : -1;
    if (speciesNpcs !== npcs || speciesNpcCount !== count) {
        speciesLevelFast.fill(-1);
        speciesLevels.clear();
        speciesNpcs = npcs;
        speciesNpcCount = count;
    }
}
function speciesLevel(selfId, spotLevel) {
    if (selfId >= 0 && selfId < SPECIES_FAST_LIMIT && (selfId | 0) === selfId) {
        const held = speciesLevelFast[selfId];
        if (held >= 0) return held || spotLevel;
        if (held === -1) {
            const level = Number(NpcIndex.find(DataCache.npcs, selfId)?.template?.level) || 0;
            if (Number.isInteger(level) && level >= 0 && level <= 32767) {
                speciesLevelFast[selfId] = level;
                return level || spotLevel;
            }
            speciesLevelFast[selfId] = -2;
            speciesLevels.set(selfId, level);
            return level || spotLevel;
        }
    }
    let held = speciesLevels.get(selfId);
    if (held === undefined) {
        held = Number(NpcIndex.find(DataCache.npcs, selfId)?.template?.level) || 0;
        speciesLevels.set(selfId, held);
    }
    return held || spotLevel;
}
function killGapFactorAt(t, rowIdx, level, spotLevel, mask = ALL_SPECIES) {
    if (t.f.mix < 0) return expGapFactor(level - spotLevel);
    const start = t.rows.mixStart[rowIdx], end = t.rows.mixStart[rowIdx + 1];
    if (end <= start) return expGapFactor(level - spotLevel);
    syncSpeciesLevels();
    const mix = t.rows.mix;
    let factor = 0, weight = 0;
    for (let at = start; at < end; at += 2) {
        if (!(mask & (1 << ((at - start) >>> 1)))) continue;
        const share = at + 1 < end ? mix[at + 1] : undefined;
        factor += share * expGapFactor(level - speciesLevel(mix[at], spotLevel));
        weight += share;
    }
    return weight > 0 ? factor / weight : expGapFactor(level - spotLevel);
}

// A row's kills per hour at the bot's gap with the walk of that gap: the
// row measured the walk to its reference's admitted spawns (a cap is 3600 /
// the walk per mob, BackgroundResolver.soloWalkMs) inside its hour; the bot
// of the gap walks to its own. The level curve (measured: the row's
// kills at the gap) moves the rest of a kill's time (combat splits that
// time into fight and rest); a walk to a mob takes the same time at any
// level. refWalk, gapWalk: the walk to one mob at the reference and at the
// gap (seconds), both 0 without the two gates: the kills as measured.
function walked(kph, refWalk, gapWalk, measured) {
    if (!(measured > 0)) return measured;
    // Seconds per mob besides the walk, at the reference, then at the gap.
    const rest = Math.max(0, 3600 / kph - refWalk) * kph / measured;
    return 3600 / (rest + gapWalk);
}

// Spots down to the first deep-blue level only (below it the C4 drop falls to
// 30% and less, ProgressionRates' deep-blue gap): a spot further
// below the bot is no candidate (combat), and a held one is outleveled.
const beyondDeepBlue = gap => gap > ProgressionRates.DEEP_BLUE_LEVEL_GAP;
// Did the bot outlevel this spot (its monsters past the deep-blue gap below its
// level, the level the table reads)? 1 or 0; 0 for no spot or one the table lacks.
// The earning spot's fact (DecisionSections.stateView: spot_outleveled).
function outleveled(spotId, level) {
    if (spotId == null) return 0;
    const t = load(), s = spotSlot(t, spotId);
    return s !== undefined && beyondDeepBlue(Math.min(t.maxLevel, Number(level)) - t.spots[s][1]) ? 1 : 0;
}

function newCombatState() {
    // Initialize float64 fields as Doubles (never null) so V8 keeps one stable
    // unboxed-Double hidden class without HeapNumber boxing on writes.
    return { rowIdx: -1, numBase: 0, curve: null, gap: 0.5, refGap: 0.5, gIdx: 0, gFrac: 0.5, rIdx: 0, rFrac: 0.5,
        kills: 0.5, cap: 0.5, production: NaN, mask: ALL_SPECIES, fight: 0.5, rest: 0.5, busy: 0.5, fightRatio: 1.5 };
}

// The table-only part of a spot's hour (no rewards): writes the measured row
// index, precomputed curve interpolation coordinates, kills and time budget
// into `out`, returning true on a valid solo hunt or false when the bot finds
// no target it may fight alone there at this level. Zero subarray or wrapper
// allocations on the hot path.
function combatInto(out, t, s, r, cellBase, botLevel) {
    const spotLevel = t.spotLevels[s];
    const gap = botLevel - spotLevel;
    if (beyondDeepBlue(gap)) return false;
    const rows = t.rows;
    const rowIdx = rows.cells[s * rows.width + cellBase];
    if (!(rowIdx >= 0)) return false;
    const f = t.f, numbers = rows.numbers, numBase = rowIdx * rows.fields;
    if (!(gap >= numbers[numBase + f.minGap])) return false;

    const hasGate = f.gate >= 0 && rows.hasGate[rowIdx] !== 0;
    let gateBase = 0, gateCap = 0, mask = ALL_SPECIES, gateShare = 1;
    if (hasGate) {
        gateBase = rowIdx * rows.gaps;
        const gi = gateGapIndex(t, gateBase, gap);
        if (gi < 0) return false;
        const gateVal = rows.gates[gateBase + gi];
        gateCap = Math.floor(gateVal / 256);
        mask = gateVal % 256;
        const gateShares = rows.gateShares;
        const heldShare = gateShares ? gateShares[gateBase + gi] : 0;
        gateShare = heldShare > 0 ? Math.min(1, heldShare) : 1;
    }

    const curve = t.curves[r][Math.floor(spotLevel / t.bandLevels)];
    const refGap = numbers[numBase + f.refGap];
    const gaps = t.gaps, g0 = t.gapFirst, gLast = t.gapLastIdx, gMax = t.gapLast, step = t.gapStep;
    let gIdx, gFrac;
    if (gap <= g0) {
        gIdx = 0; gFrac = -Infinity;
    } else if (gap >= gMax) {
        gIdx = gLast; gFrac = -Infinity;
    } else {
        gIdx = Math.floor((gap - g0) / step);
        const diff = gap - gaps[gIdx];
        gFrac = diff === 0 ? -Infinity : diff / step;
    }
    let rIdx, rFrac;
    if (refGap <= g0) {
        rIdx = 0; rFrac = -Infinity;
    } else if (refGap >= gMax) {
        rIdx = gLast; rFrac = -Infinity;
    } else {
        rIdx = Math.floor((refGap - g0) / step);
        const diff = refGap - gaps[rIdx];
        rFrac = diff === 0 ? -Infinity : diff / step;
    }

    const kph = numbers[numBase + f.kph];
    const measured = kph * ratioInterp(curve.kph, rIdx, rFrac, gIdx, gFrac);
    const production = productionCapAt(t, rowIdx, s, mask) * gateShare;
    let rawCap;
    if (hasGate) rawCap = gateCap;
    else if (f.cap >= 0) rawCap = numbers[numBase + f.cap];
    else { const spot = t.spots[s]; rawCap = spot[3] * spot[4]; }
    const cap = Number.isNaN(production) ? rawCap : Math.min(rawCap, production);
    // One time budget per kill: the row's kill time is its fight (the walk to
    // the mob inside) + its rest + the time no step counts (idle: respawn
    // waits, the gap between rounds), and at the gap it stays one. The kill
    // rate and the fight are the curves' best-measured parts (our choice, no
    // C4 source): the kill time follows the level curve with the gap's walk,
    // the fight the fight curve, the rest is what the kill time leaves, and a
    // fight longer than that time lengthens the kill. A table before the
    // cycle columns reads no fight and no idle: the level curve's kills. The
    // rows' 4-digit rounding can leave a row's idle a hair below 0: it is 0.
    // The fight holds the walk to its mob: the fight curve moves the fight
    // besides the walk, and the gap's walk replaces the reference's, as in
    // the kills (walked).
    let refWalk = 0, gapWalk = 0;
    if (hasGate && gateCap > 0) {
        const refGi = gateGapIndex(t, gateBase, refGap);
        if (refGi >= 0) {
            const refCap = Math.floor(rows.gates[gateBase + refGi] / 256);
            if (refCap > 0) {
                refWalk = 3600 / refCap;
                gapWalk = 3600 / gateCap;
            }
        }
    }
    let fightRatio = 1, fight = 0, idle = 0;
    if (f.fight >= 0) {
        fightRatio = ratioInterp(curve.fight, rIdx, rFrac, gIdx, gFrac);
        const rowFight = numbers[numBase + f.fight];
        fight = Math.max(0, rowFight - refWalk) * fightRatio + gapWalk;
        idle = Math.max(0, 3600 / kph - rowFight - numbers[numBase + f.rest]);
    }
    const busy = Math.max(fight, 3600 / walked(kph, refWalk, gapWalk, measured) - idle);
    const kills = Math.min(3600 / (busy + idle), cap);
    if (!(kills > 0)) return false;

    out.rowIdx = rowIdx;
    out.numBase = numBase;
    out.curve = curve;
    out.gap = gap;
    out.refGap = refGap;
    out.gIdx = gIdx;
    out.gFrac = gFrac;
    out.rIdx = rIdx;
    out.rFrac = rFrac;
    out.kills = kills;
    out.cap = cap;
    out.production = production;
    out.mask = mask;
    out.fight = fight;
    out.rest = busy - fight;
    out.busy = busy;
    out.fightRatio = fightRatio;
    return true;
}

// known: the spot's combatInto() or NativeEval combat state for these arguments when the caller read it.
function computeValueResolved(t, rates, s, r, level, shots, skill, known = undefined) {
    if (t.native) {
        const botLevel = NativeEval.normalizeLevel(level, t.maxLevel);
        if (botLevel === null) return null;
        const spotRec = t.spotRecs[s];
        const liveSpot = liveSpotAt(t, s);
        const combat = known || NativeEval.combatForSpot(spotRec, liveSpot, t.roles[r], botLevel, shots, catalogVersion);
        return NativeEval.valueFromCombat(combat, spotRec, liveSpot, botLevel, rates, skill, testOverrides);
    }
    const botLevel = Math.min(t.maxLevel, Number(level));
    let c = known;
    if (c === undefined) {
        const shotSlot = t.shotsSlots[shotKey(shots)];
        if (shotSlot < 0) return null;
        c = newCombatState();
        if (!combatInto(c, t, s, r, r * t.shotsCount + shotSlot, botLevel)) return null;
    }
    // Snapshot scalars out of `c` before external Rewards.value() in case a mock re-enters.
    const rowIdx = c.rowIdx, numBase = c.numBase, curve = c.curve;
    const gIdx = c.gIdx, gFrac = c.gFrac, rIdx = c.rIdx, rFrac = c.rFrac;
    const kills = c.kills, production = c.production, mask = c.mask, cBusy = c.busy;
    const spot = t.spots[s], spotLevel = spot[1], f = t.f, numbers = t.rows.numbers;
    const expRatio = ratioInterp(curve.exp, rIdx, rFrac, gIdx, gFrac);
    const busyRatio = ratioInterp(curve.busy, rIdx, rFrac, gIdx, gFrac);
    const gapFactor = killGapFactorAt(t, rowIdx, botLevel, spotLevel, mask);
    // Combat remains an offline measurement. Money comes from the native
    // reward groups at each defeated NPC's level and the current rates.
    // Keep the original multiplication order and return a fresh result.
    const lootFactor = lootRateFactor(spot, rates.drop);
    const rewards = Rewards.value(killSpotAt(t, rowIdx, s, mask), botLevel, { spoilSkillLevel: skill });
    // A kill's busy seconds: the budget's fight + rest (combat), or the busy
    // curve's in a table before the cycle columns.
    const busy = f.fight < 0 ? numbers[numBase + f.busy] * busyRatio : cBusy;
    return {
        kills,
        deaths: kills * Math.max(0, numbers[numBase + f.deaths] + interp(curve.deaths, gIdx, gFrac) - interp(curve.deaths, rIdx, rFrac)),
        exp: kills * (numbers[numBase + f.exp] * expRatio * gapFactor) * rates.exp,
        sp: kills * numbers[numBase + f.sp] * expRatio * gapFactor * rates.sp,
        adena: kills * (rewards?.adena || 0),
        dropLoot: kills * (rewards?.drop || 0),
        spoilLoot: kills * (rewards?.spoil || 0),
        loot: kills * ((rewards?.drop || 0) + (rewards?.spoil || 0)),
        rewardSource: rewards ? 'npc_rewards' : 'unavailable',
        shots: kills * numbers[numBase + f.shots] * busyRatio,
        potions: kills * numbers[numBase + f.potions] * busyRatio,
        stacks: f.stacks < 0 || Number.isNaN(numbers[numBase + f.stacks]) ? null
            : kills * numbers[numBase + f.stacks] * lootFactor,
        // The kill mix's expected drop (and a spoiler's landed spoil) weight an
        // hour; an NPC without reward data drops only the fallback adena, so 0.
        load: kills * (rewards?.load || 0),
        busyShare: Math.min(1, kills * busy / 3600),
        production: Number.isNaN(production) ? null : production
    };
}

// One kill of the reference bot (the role's class in the author's kit) at the
// spot for the role at the level, the hunt cycle model's input (HuntCycle):
// fight and rest seconds (the parts of the kill's one time budget), the
// mob's damage before heals (taken; spellTaken its part from spells, 0 in a
// table before the column), the HP and
// MP it ends short (hpLost, mpLost), deaths, money (adena and loot at the NPC
// buy-back), shots and potions per kill, all at the bot's level gap (the
// curves; HP lost follows taken, MP lost the fight); kph the kills per hour
// at the bot's gap (value()'s), cap the spot's, pull the monsters per pull; the kills'
// mean accuracy and evasion. Null where value() has no row or the table has
// no cycle columns.
// The mobs per hour the spawns a bot of role and level may fight on a spot
// give back (value()'s production, from the value memo), or null (no row, no
// production data): the whole a crowd of hunters shares (huntShare).
function production(spotId, role, level, shots = true) {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    refreshValueMemo(t, rates);
    const slot = memoValue(t, rates, spotId, role, level, shots, roleSpoilLevel(role, level));
    const held = memoFlags[slot] & NO_ROW ? NaN : memoNumbers[slot * ROW_NUMBERS + PRODUCTION];
    return Number.isNaN(held) ? null : held;
}

// value()'s kills per hour without pricing them: no reward rows and no memo
// row held, for a reader of the kill rate alone (FirstPrice's hunt over every
// spot of an item, main too: its value() rows held ~18-25 MB of main's heap).
// Null where value() is null.
const killsScratch = newCombatState();
function kills(spotId, role, level, shots = true) {
    const t = load();
    refreshCatalog(ProgressionRates.profile());
    const s = spotSlot(t, spotId), r = roleSlot(t, role);
    if (s === undefined || r === undefined) return null;
    if (t.native) {
        const botLevel = NativeEval.normalizeLevel(level, t.maxLevel);
        if (botLevel === null) return null;
        const combat = NativeEval.combatForSpot(
            t.spotRecs[s], liveSpotAt(t, s), t.roles[r], botLevel, shots, catalogVersion
        );
        return combat ? combat.kills : null;
    }
    const shotSlot = t.shotsSlots[shotKey(shots)];
    if (shotSlot < 0) return null;
    return combatInto(killsScratch, t, s, r, r * t.shotsCount + shotSlot, Math.min(t.maxLevel, Number(level)))
        ? killsScratch.kills : null;
}

// The share of its row's kills one of `hunters` bots on a spot keeps: the
// mobs per hour the spawns it may fight give back (production, value()'s)
// over the hunters, over its kills (an hour's), at most 1; 1 without
// production data. The one share rule of a spot's value: the live crowd
// (SpotEconomics) and the full spot of the ranking (fullShare).
function huntShare(production, hunters, kills) {
    return production > 0 && kills > 0 && hunters > 0 ? Math.min(1, production / hunters / kills) : 1;
}

function cycle(spotId, role, level, shots = true, rewardOptions = {}) {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    refreshValueMemo(t, rates);
    const s = spotSlot(t, spotId), r = roleSlot(t, role);
    if (s === undefined || r === undefined) return null;
    if (t.native) {
        const botLevel = NativeEval.normalizeLevel(level, t.maxLevel);
        if (botLevel === null) return null;
        const spotRec = t.spotRecs[s];
        const liveSpot = liveSpotAt(t, s);
        const combat = NativeEval.combatForSpot(spotRec, liveSpot, t.roles[r], botLevel, shots, catalogVersion);
        if (!combat) return null;
        const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, botLevel);
        const slot = memoValueResolved(t, rates, s, r, spotId, role, botLevel, shots, skill, combat);
        if (memoFlags[slot] & NO_ROW) return null;
        return NativeEval.cycleFromCombat(combat, rowAt(slot), spotRec);
    }
    if (t.f.fight < 0) return null;
    const shotSlot = t.shotsSlots[shotKey(shots)];
    if (shotSlot < 0) return null;
    const c = newCombatState();
    if (!combatInto(c, t, s, r, r * t.shotsCount + shotSlot, Math.min(t.maxLevel, Number(level)))) return null;
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    const slot = memoValueResolved(t, rates, s, r, spotId, role, level, shots, skill, c);
    if (memoFlags[slot] & NO_ROW) return null;
    const n = memoNumbers, at = slot * ROW_NUMBERS, kph = n[at];
    const numBase = c.numBase, numbers = t.rows.numbers, f = t.f, spot = t.spots[s];
    const taken = ratioInterp(c.curve.taken, c.rIdx, c.rFrac, c.gIdx, c.gFrac);
    // kph: the hour's kills, value()'s (combat: the walk at the bot's gap, at
    // most the cap); cap: the spawns' and their production's. fight and rest:
    // the parts of the kill's one time budget (combat), so fight + rest never
    // outgrow 3600 / kph.
    return { spotId: spot[0], kph, cap: c.cap, pull: 1,
        fight: c.fight, rest: c.rest,
        taken: numbers[numBase + f.taken] * taken, spellTaken: f.spellTaken < 0 ? 0 : numbers[numBase + f.spellTaken] * taken,
        hpLost: numbers[numBase + f.hpLost] * taken, mpLost: numbers[numBase + f.mpLost] * c.fightRatio,
        deaths: n[at + 1] / kph, money: (n[at + ADENA] + n[at + LOOT]) / kph,
        shots: n[at + SHOTS] / kph, potions: n[at + POTIONS] / kph,
        mobAccur: Number(spot[7]) || 0, mobEvasion: Number(spot[8]) || 0 };
}

// The class the table measured a role with at a level (its header's
// roleClasses: below 20, 20-39, 40 and up; a role name its alias line's),
// or null for an unknown role.
function roleClass(role, level) {
    const classes = lineClasses(role);
    return classes ? classes[level < 20 ? 0 : level < 40 ? 1 : 2] : null;
}

// The second class a role's line is named by (its fights from 40), or null.
function lineClass(role) {
    return lineClasses(role)?.[2] ?? null;
}

function lineClasses(role) {
    const inputs = load().header.inputs, name = `${role}`;
    return inputs.roleClasses?.[name] || inputs.roleClasses?.[inputs.roleLines?.[name]];
}

// The level of a spot in the table (its monsters' average), or null.
function spotLevel(spotId) {
    const t = load();
    const s = spotSlot(t, spotId);
    return s === undefined ? null : t.spots[s][1];
}

// The level the table measured the spot at for the role: where the role
// hunts it in the author's combat.
const MAX_REF_LEVEL_CACHE = 65536;
function referenceLevel(spotId, role, shots = true, evalLevel = null) {
    const t = load();
    refreshCatalog(ProgressionRates.profile());
    const s = spotSlot(t, spotId);
    const r = roleSlot(t, role);
    if (s === undefined || r === undefined) return null;
    if (t.native) {
        const useCache = evalLevel === null || evalLevel === undefined;
        let cacheKey = -1;
        if (useCache && t.refLevelCache) {
            cacheKey = (s * t.roles.length + r) * 3 + shotKey(shots);
            const hit = t.refLevelCache.get(cacheKey);
            if (hit !== undefined) return hit;
        }
        const lvl = NativeEval.referenceLevel(t.spotRecs[s], liveSpotAt(t, s), t.roles[r], shots, catalogVersion, evalLevel);
        if (useCache && t.refLevelCache) {
            if (t.refLevelCache.size >= MAX_REF_LEVEL_CACHE) {
                t.refLevelCache.delete(t.refLevelCache.keys().next().value);
            }
            t.refLevelCache.set(cacheKey, lvl);
        }
        return lvl;
    }
    const shotSlot = t.shotsSlots[shotKey(shots)];
    if (shotSlot < 0) return null;
    const rowIdx = tableRowIndex(t, s, r * t.shotsCount + shotSlot);
    return rowIdx >= 0 ? t.spots[s][1] + t.rows.numbers[rowIdx * t.rows.fields + t.f.refGap] : null;
}

const bestExpScratch = new Float64Array(3);
function expScanLevelOrder(botLevel, minSpotLvl, maxSpotLvl) {
    const levels = [];
    const seen = new Set();
    const push = (lvl) => {
        if (lvl >= minSpotLvl && lvl <= maxSpotLvl && !seen.has(lvl)) {
            seen.add(lvl);
            levels.push(lvl);
        }
    };
    push(botLevel);
    for (let d = 1; d <= maxSpotLvl - minSpotLvl + 4; d++) {
        push(botLevel + d);
        push(botLevel - d);
    }
    return levels;
}

// Static role/level/shot result, shared by every bot of that role: the row
// of the most exp (or income: adena and loot) per hour a bot keeps on a spot
// full of the bots it has room for (fullShare, rankIncome's ranking), the
// row itself one bot's. Built once per game-data combination, never by
// walking the population.
function best(role, level, shots = true, metric = 'exp') {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    if (t !== incomeTable || rates !== incomeRates) {
        incomeTable = t; incomeRates = rates;
        dropRows();
    }
    const key = `${role}:${level}:${shotKey(shots)}:${metric}`;
    if (bestRows.has(key)) { DiagnosticConfig.developerDiagnostics && (stats.bestHits += 1); return bestRows.get(key); }
    DiagnosticConfig.developerDiagnostics && (stats.bestMisses += 1);
    const r = roleSlot(t, role);
    const shotSlot = t.shotsSlots[shotKey(shots)];
    const botLevel = t.native ? NativeEval.normalizeLevel(level, t.maxLevel) : Math.min(t.maxLevel, Number(level));
    let bestIndex = -1, bestHeld = 0, bestRow = null;
    if (r !== undefined && shotSlot >= 0) {
        const isIncome = metric === 'income';
        const skill = isIncome && botLevel !== null ? roleSpoilLevel(role, botLevel) : 0;
        const spotLevels = t.spotLevels, spotCount = spotLevels.length;
        const deepBlue = ProgressionRates.DEEP_BLUE_LEVEL_GAP;
        if (t.native && botLevel !== null) {
            const line = t.roles[r];
            const kitKey = !isIncome ? NativeEval.kitKeyFor(line, botLevel) : null;
            const expKitCacheKey = kitKey ? `${kitKey}:${botLevel}:${shotKey(shots)}` : null;
            if (expKitCacheKey && t.bestExpByKit.has(expKitCacheKey)) {
                bestIndex = t.bestExpByKit.get(expKitCacheKey);
            } else {
                const minSpotLvl = Math.max(1, Math.floor(botLevel - deepBlue));
                const maxSpotLvl = Math.ceil(botLevel + 4);
                if (!isIncome) {
                    const scan = NativeEval.prepareBestScan(line, botLevel, shots, catalogVersion);
                    if (scan) {
                        const scanLevels = expScanLevelOrder(botLevel, minSpotLvl, maxSpotLvl);
                        let bestLvl = -1, bestS = 0x7fffffff;
                        const expRate = rates.exp;
                        const out3 = bestExpScratch;
                        for (let li = 0; li < scanLevels.length; li++) {
                            const lvl = scanLevels[li];
                            const bucket = t.spotsByLevel.get(lvl);
                            if (!bucket) continue;
                            const gap = botLevel - lvl;
                            if (gap > deepBlue || gap < -4) continue;
                            for (let bi = 0; bi < bucket.length; bi++) {
                                const s = bucket[bi];
                                const spotRec = t.spotRecs[s];
                                const liveSpot = liveSpotAt(t, s);
                                const room = spotRoomAt(t, s);
                                if (bestIndex >= 0
                                    && NativeEval.expUpperBoundFromBundle(spotRec, liveSpot, scan.bundle, botLevel, expRate, room) < bestHeld) {
                                    continue;
                                }
                                if (!NativeEval.evalSpotExpFast(scan, spotRec, liveSpot, out3)) continue;
                                const kills = out3[0];
                                const exp = kills * out3[1] * expRate;
                                const held = exp * huntShare(out3[2], room, kills);
                                if (bestIndex < 0 || held > bestHeld
                                    || (held === bestHeld && (lvl > bestLvl || (lvl === bestLvl && s < bestS)))) {
                                    bestIndex = s;
                                    bestHeld = held;
                                    bestLvl = lvl;
                                    bestS = s;
                                }
                            }
                        }
                    }
                } else {
                    let bestLvl = -1, bestS = 0x7fffffff;
                    for (let lvl = maxSpotLvl; lvl >= minSpotLvl; lvl--) {
                        const bucket = t.spotsByLevel.get(lvl);
                        if (!bucket) continue;
                        const gap = botLevel - lvl;
                        if (gap > deepBlue || gap < -4) continue;
                        for (let bi = 0; bi < bucket.length; bi++) {
                            const s = bucket[bi];
                            const spotRec = t.spotRecs[s];
                            const liveSpot = liveSpotAt(t, s);
                            const combat = NativeEval.combatForSpot(spotRec, liveSpot, line, botLevel, shots, catalogVersion);
                            if (!combat) continue;
                            const inc = NativeEval.incomeFromCombat(combat, spotRec, liveSpot, botLevel, rates, skill, testOverrides);
                            if (!inc) continue;
                            const held = inc.money * fullShare(t, s, combat.production, inc.kills);
                            if (bestIndex < 0 || held > bestHeld
                                || (held === bestHeld && (lvl > bestLvl || (lvl === bestLvl && s < bestS)))) {
                                bestIndex = s;
                                bestHeld = held;
                                bestLvl = lvl;
                                bestS = s;
                            }
                        }
                    }
                }
                if (expKitCacheKey) t.bestExpByKit.set(expKitCacheKey, bestIndex);
            }
        } else if (!t.native) {
            const cellBase = r * t.shotsCount + shotSlot;
            const numbers = t.rows.numbers, expField = t.f.exp, expRate = rates.exp;
            const spotMinGaps = t.spotMinGaps;
            const c = newCombatState();
            for (let s = 0; s < spotCount; s++) {
                const spotLevel = spotLevels[s];
                const gap = botLevel - spotLevel;
                if (gap > deepBlue || !(gap >= spotMinGaps[s])) continue;
                if (!combatInto(c, t, s, r, cellBase, botLevel)) continue;
                if (isIncome) {
                    const row = computeValueResolved(t, rates, s, r, level, shots, skill, c);
                    if (!row) continue;
                    const held = (row.adena + row.loot) * fullShare(t, s, c.production, c.kills);
                    if (bestIndex < 0 || held > bestHeld) { bestIndex = s; bestHeld = held; bestRow = row; }
                } else {
                    const expRatio = ratioInterp(c.curve.exp, c.rIdx, c.rFrac, c.gIdx, c.gFrac);
                    const gapFactor = killGapFactorAt(t, c.rowIdx, botLevel, spotLevel, c.mask);
                    const exp = c.kills * (numbers[c.numBase + expField] * expRatio * gapFactor) * expRate;
                    const held = exp * fullShare(t, s, c.production, c.kills);
                    if (bestIndex < 0 || held > bestHeld) { bestIndex = s; bestHeld = held; }
                }
            }
        }
    }
    const spotId = bestIndex < 0 ? null : t.spots[bestIndex][0];
    const spoilLevel = botLevel ?? level;
    const result = bestIndex < 0 ? null : { ...(bestRow || computeValueResolved(t, rates, bestIndex, r, level, shots, roleSpoilLevel(role, spoilLevel))), spotId };
    bestRows.set(key, result);
    return result;
}
// The table and rates of one income read, the shared rows reset when either moved.
function incomeSource() {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    if (t !== incomeTable || rates !== incomeRates) {
        incomeTable = t; incomeRates = rates;
        dropRows();
    }
    refreshValueMemo(t, rates);
    return { t, rates };
}
// A shared bounded shortlist keeps route reviews from scanning the atlas
// on every actor tick. Final safety, occupancy and travel remain actor facts.
function rankedIncome(role, level, costs = { shots: 0, potions: 0 }, minGap = -7, shots = true, rewardOptions = {}) {
    const { t, rates } = incomeSource();
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    const key = `${role}:${level}:${costs.shots}:${costs.potions}:${minGap}:${shotKey(shots)}:${skill}`;
    if (incomeRows.has(key)) {
        DiagnosticConfig.developerDiagnostics && (stats.incomeHits += 1);
        const held = incomeRows.get(key);
        incomeRows.delete(key); incomeRows.set(key, held);
        return held;
    }
    DiagnosticConfig.developerDiagnostics && (stats.incomeMisses += 1);
    const ranked = rankIncome(t, rates, role, level, costs, minGap, shots, skill);
    const r = roleSlot(t, role);
    const result = Object.freeze(ranked.map(({ index, income }) => {
        const spotId = t.spots[index][0];
        return Object.freeze({ ...rowAt(memoValueResolved(t, rates, index, r, spotId, role, level, shots, skill)), income, spotId, useShots: shots });
    }));
    if (incomeRows.size >= 128) {
        incomeRows.delete(incomeRows.keys().next().value);
        DiagnosticConfig.developerDiagnostics && (stats.incomeEvictions += 1);
    }
    incomeRows.set(key, result);
    return result;
}
// The spot ids of rankedIncome's shortlist, in its order. For a caller that
// prices consumables with the bot's own beliefs: those prices are no key of
// the shared shortlist (every bot would add its own row and evict the shared
// game-data rows), and only the ids are read, so no row objects are built.
function rankedSpotIds(role, level, costs = { shots: 0, potions: 0 }, minGap = -7, shots = true, rewardOptions = {}) {
    const { t, rates } = incomeSource();
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    DiagnosticConfig.developerDiagnostics && (stats.spotIdRanks += 1);
    return rankIncome(t, rates, role, level, costs, minGap, shots, skill).map(({ index }) => t.spots[index][0]);
}
// rankedSpotIds with the value each is ranked by (rankIncome's held income): [{ spotId, value }], for a
// search that compares values (SpotSearch's leveling goal: its habit band).
function rankedSpotValues(role, level, costs = { shots: 0, potions: 0 }, minGap = -7, shots = true, rewardOptions = {}) {
    const { t, rates } = incomeSource();
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    DiagnosticConfig.developerDiagnostics && (stats.spotIdRanks += 1);
    return rankIncome(t, rates, role, level, costs, minGap, shots, skill).map(({ index, held }) => ({ spotId: t.spots[index][0], value: held }));
}
// The positive incomes of the role/level band at these consumable prices,
// best first, ties to the spot whose level is closest to the bot's, then by
// spot id; the first 64: [{ index, income }]. Best by what one bot gets on
// the spot when it holds all the bots it has room for
// (a spot ranks by what it gives with the bots it holds, not one bot's
// kills): the row's kills at most the production of its spawns over that
// room (fullShare); `income` stays the one bot's row. One basis per role and level
// spans the widest band any reader asks (BASIS_MIN_GAP, the income route's);
// a narrower minGap filters its rows, so the readers share one basis.
const BASIS_MIN_GAP = -15;
function rankIncome(t, rates, role, level, costs, minGap, shots, skill) {
    const lvlNum = t.native ? NativeEval.normalizeLevel(level, t.maxLevel) : Number(level);
    if (lvlNum === null || !Number.isFinite(lvlNum)) return [];
    const basisGap = Math.min(minGap, BASIS_MIN_GAP);
    const basisKey = `${role}:${lvlNum}:${basisGap}:${shotKey(shots)}:${skill}`;
    let basis = incomeBases.get(basisKey);
    if (basis) {
        incomeBases.delete(basisKey); incomeBases.set(basisKey, basis);
    } else {
        // Keep only the scalars needed to price a band. Retaining full value
        // objects here duplicated the point memo and evicted active bands
        // after 32768 cells, forcing the atlas to be measured again per bot.
        const indexes = new Uint32Array(t.spots.length);
        const values = new Float64Array(t.spots.length * 3);
        const shares = new Float64Array(t.spots.length);
        let count = 0;
        const r = roleSlot(t, role);
        const shotSlot = t.shotsSlots[shotKey(shots)];
        if (r !== undefined && shotSlot >= 0) {
            const botLevel = Math.min(t.maxLevel, lvlNum);
            const spots = t.spots, spotLevels = t.spotLevels;
            if (t.native) {
                const line = t.roles[r];
                const deepBlue = ProgressionRates.DEEP_BLUE_LEVEL_GAP;
                const minSpotLvl = Math.max(1, Math.ceil(Math.max(lvlNum + basisGap, botLevel - deepBlue)));
                const maxSpotLvl = Math.floor(Math.min(lvlNum + 8, botLevel + 4));
                for (let lvl = minSpotLvl; lvl <= maxSpotLvl; lvl++) {
                    const bucket = t.spotsByLevel.get(lvl);
                    if (!bucket) continue;
                    for (let bi = 0; bi < bucket.length; bi++) {
                        const index = bucket[bi];
                        const spotRec = t.spotRecs[index];
                        const liveSpot = liveSpotAt(t, index);
                        const combat = NativeEval.combatForSpot(spotRec, liveSpot, line, botLevel, shots, catalogVersion);
                        if (!combat) continue;
                        const inc = NativeEval.incomeFromCombat(combat, spotRec, liveSpot, botLevel, rates, skill, testOverrides);
                        if (!inc) continue;
                        indexes[count] = index;
                        values[count * 3] = inc.money;
                        values[count * 3 + 1] = inc.shots;
                        values[count * 3 + 2] = inc.potions;
                        shares[count] = fullShare(t, index, combat.production, inc.kills);
                        count++;
                    }
                }
            } else {
                const cellBase = r * t.shotsCount + shotSlot;
                const c = newCombatState();
                for (let index = 0; index < spots.length; index++) {
                    const diff = spotLevels[index] - lvlNum;
                    if (diff < basisGap || diff > 8) continue;
                    // One combat read per spot: the row's (on a memo miss) and its share's.
                    if (!combatInto(c, t, index, r, cellBase, botLevel)) continue;
                    const slot = memoValueResolved(t, rates, index, r, spots[index][0], role, lvlNum, shots, skill, c);
                    if (memoFlags[slot] & NO_ROW) continue;
                    const at = slot * ROW_NUMBERS;
                    indexes[count] = index;
                    values[count * 3] = memoNumbers[at + ADENA] + memoNumbers[at + LOOT];
                    values[count * 3 + 1] = memoNumbers[at + SHOTS];
                    values[count * 3 + 2] = memoNumbers[at + POTIONS];
                    shares[count] = fullShare(t, index, c.production, memoNumbers[at]);
                    count++;
                }
            }
        }
        basis = { indexes: indexes.slice(0, count), values: values.slice(0, count * 3), shares: shares.slice(0, count) };
        for (const oldest of incomeBases.keys()) {
            if (incomeBaseCells + count <= MAX_INCOME_BASE_CELLS) break;
            incomeBaseCells -= incomeBases.get(oldest).indexes.length;
            incomeBases.delete(oldest);
            DiagnosticConfig.developerDiagnostics && (stats.baseEvictions += 1);
        }
        if (count <= MAX_INCOME_BASE_CELLS) { incomeBases.set(basisKey, basis); incomeBaseCells += count; }
    }
    // New quotes price compact bands; only the selected spots need complete
    // combat/reward rows. Preserve every candidate, the exact prices and ties.
    const rows = [];
    for (let index = 0; index < basis.indexes.length; index++) {
        if (t.spots[basis.indexes[index]][1] - lvlNum < minGap) continue;
        const income = basis.values[index * 3] - basis.values[index * 3 + 1] * costs.shots
            - basis.values[index * 3 + 2] * costs.potions;
        if (income > 0) rows.push({ index: basis.indexes[index], income, held: income * basis.shares[index] });
    }
    rows.sort((a, b) => b.held - a.held
        || Math.abs(t.spots[a.index][1] - lvlNum) - Math.abs(t.spots[b.index][1] - lvlNum)
        || String(t.spots[a.index][0]).localeCompare(String(t.spots[b.index][0])));
    return rows.slice(0, 64);
}
// The share of its row's kills one bot keeps on a spot full of hunters
// (huntShare): the bots the spot has room for (LevelingRoutes.roomForSpot,
// the room check at arrival). The live hunters on a spot crowd a bot's own
// value (SpotEconomics.create, crowded).
function fullShare(t, s, production, kills) {
    if (!(production > 0 && kills > 0)) return 1;
    return huntShare(production, spotRoomAt(t, s), kills);
}
let LevelingRoutes = null;

function roles() {
    return load().roles;
}

function spotIds() {
    return load().spots.map((spot) => spot[0]);
}

// The kit surface of a table key at a level: { fight, taken }
// coefficients over HuntCycle.KIT_FEATURES, measured on its band's curve
// spots (the nearest measured band, lower first), or null (an older table, a
// band without enough fights).
function kitSurface(role, level) {
    const t = load(), byBand = t.kitSurface?.rows?.[`${role}`] || t.kitSurface?.rows?.[t.header.inputs.roleLines?.[role]];
    if (!byBand) return null;
    const want = Math.floor(Number(level) / t.bandLevels);
    for (let distance = 0; distance <= t.maxBand + 1; distance++) {
        const row = byBand[want - distance] || byBand[want + distance];
        if (row) return { fight: row[0], taken: row[1] };
    }
    return null;
}

// The table's revision as of now: the spot catalog, rewards, rates and the table file are checked at once
// (incomeSource), so a reader keyed on it is not moved by the table's own next read (the clan worker's rate
// switch comes with its NPC snapshot).
function revision() {
    incomeSource();
    return tableRevision;
}

// Tests: read a custom JSON fixture file, or reset to live Rust SpotEval mode.
function useFile(next = null) {
    customFile = !next || path.resolve(next) === path.resolve(DEFAULT_FILE) ? null : next;
    testOverrides = null;
    table = null;
    shared = null;
    NativeEval.clearCaches();
    tableRevision++;
    bestRows.clear();
    clearValueMemo();
    clearIncomeBases();
}

// Tests: constrain active spots or override per-kill potion consumption in live
// Rust mode without cloning a baked JSON table to disk. Cleared by `useFile()`.
function setTestOverrides(overrides = null) {
    testOverrides = deserializeOverrides(overrides);
    table = null;
    tableRevision++;
    bestRows.clear();
    clearValueMemo();
    clearIncomeBases();
}

function isDefaultLive() {
    return !customFile && !shared && !testOverrides && load().native === true;
}

function activeSpots() {
    return spotSource() || EMPTY_SPOTS;
}

module.exports = { value, kills, cycle, production, huntShare, geodataProfile, kitSurface, roleClass, lineClass, roleFor, roleSpoilLevel, spotLevel, outleveled, referenceLevel, roles, spotIds, revision, best, rankedIncome, rankedSpotIds, rankedSpotValues, useFile, useSpots, setTestOverrides, isDefaultLive, activeSpots, expGapFactor, cacheStats, sharedDescriptor, attachShared, DEFAULT_FILE };
