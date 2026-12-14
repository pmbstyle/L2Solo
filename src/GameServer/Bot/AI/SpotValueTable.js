const fs = require('fs');
const path = require('path');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const Rewards = require('../Economy/SpotRewardExpectation');
const SpotIndex = require('./SpotIndex');
const DiagnosticConfig = require('../Population/PopulationConfig');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const NativeEval = require('./SpotValueNativeEvaluator');
const DataCache = invoke('GameServer/DataCache');

const addon = require('../../../NativeAddon').createRequiredLoader([
    'BotAiPlanSpotMemo',
    'BotAiPlanSpotIncomeCache',
    'BotAiPlanSpotFixtureTable',
    'botAiPlanSpotExpGapFactor',
    'botAiPlanSpotHuntShare',
    'botAiPlanSpotOutleveled',
    'botAiPlanSpotFillCurve',
    'botAiPlanSpotExpScanLevelOrder',
    'botAiPlanSpotKitSurfaceBand'
])();

// The world spot table: what an hour of solo hunting on a spot gives a bot of a
// role and level, with shots or without. By default it evaluates spots live on
// demand in Rust (`l2-spot-eval-core` via `SpotValueNativeEvaluator`), while
// pure math, memoization, income ranking, and synthetic JSON fixtures execute in
// Rust (`l2-bot-ai-planning-core` via `spot_table_math`).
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
const valueMemo = new addon.BotAiPlanSpotMemo();
const incomeBases = new addon.BotAiPlanSpotIncomeCache();
const stats = { memoHits: 0, memoMisses: 0, memoEvictions: 0, incomeEvictions: 0, baseEvictions: 0, resets: 0,
    bestHits: 0, bestMisses: 0, incomeHits: 0, incomeMisses: 0, spotIdRanks: 0 };
function countReset(rows) { DiagnosticConfig.developerDiagnostics && rows && (stats.resets += 1); }
function cachedRows() { return valueMemo.size() + bestRows.size + incomeRows.size + incomeBases.size(); }
function cacheStats() {
    return { memo: valueMemo.size(), best: bestRows.size, income: incomeRows.size, bases: incomeBases.size(),
        cells: incomeBases.totalCells(), ...stats };
}
let incomeTable, incomeRates;
const EMPTY_SPOTS = [];
let spotSource = () => EMPTY_SPOTS;
let rewardSpots = EMPTY_SPOTS, rewardSpotCount = 0;
let rewardRevision = 0;
let nativeCacheEpoch = -1;
let catalogVersion = 0;
let tableRevision = 0;
const spoilLevels = new Map();

function useSpots(source) {
    spotSource = typeof source === 'function' ? source : () => source || EMPTY_SPOTS;
}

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

let geodataName;
function geodataProfile() {
    if (geodataName !== undefined) return geodataName;
    try {
        const directory = invoke('GameServer/Geodata/GeodataEngine').getGeodataDir();
        geodataName = JSON.parse(fs.readFileSync(path.join(directory, '.l2solo-geodata-manifest.json'), 'utf8')).profile || null;
    } catch { geodataName = null; }
    return geodataName;
}

function dropRows() {
    tableRevision++;
    countReset(cachedRows());
    valueMemo.clear(); bestRows.clear(); incomeRows.clear();
    incomeBases.clear();
    if (table) {
        table.spotRewardEntries.fill(undefined);
        table.spotLiveEntries.fill(undefined);
        if (table.spotRooms) table.spotRooms.fill(NaN);
        table.spotCatalogVersion = catalogVersion;
        if (table.bestExpByKit) table.bestExpByKit.clear();
        if (table.refLevelCache) table.refLevelCache.clear();
        if (table.nativeFixture) table.nativeFixture.clearSpotCaches();
    }
}

function roleSpoilLevel(role, level) {
    const key = `${role}|${level}`;
    if (!spoilLevels.has(key)) {
        const classId = roleClass(role, level);
        spoilLevels.set(key, classId === null ? 0 : Rewards.spoilSkillLevel({ level, stats: { classId } }));
    }
    return spoilLevels.get(key);
}

let valueMemoTable = null, valueMemoRates = null;
function refreshValueMemo(t, rates) {
    if (t !== valueMemoTable || rates !== valueMemoRates) {
        countReset(valueMemo.size());
        valueMemo.clear();
        valueMemoTable = t;
        valueMemoRates = rates;
    }
}

function toJsRow(r) {
    if (!r) return null;
    return {
        kills: r.kills, deaths: r.deaths, exp: r.exp, sp: r.sp, adena: r.adena,
        dropLoot: r.dropLoot, spoilLoot: r.spoilLoot, loot: r.loot,
        rewardSource: r.rewardIsNpc ? 'npc_rewards' : 'unavailable',
        shots: r.shots, potions: r.potions, stacks: r.stacks ?? null, load: r.load,
        busyShare: r.busyShare, production: r.production ?? null
    };
}

function fromJsRow(row) {
    if (!row) return undefined;
    return {
        kills: row.kills, deaths: row.deaths, exp: row.exp, sp: row.sp, adena: row.adena,
        dropLoot: row.dropLoot, spoilLoot: row.spoilLoot, loot: row.loot,
        rewardIsNpc: row.rewardSource === 'npc_rewards',
        shots: row.shots, potions: row.potions,
        stacks: row.stacks ?? undefined, load: row.load,
        busyShare: row.busyShare, production: row.production ?? undefined
    };
}

function roleSlot(t, role) {
    return t.roleIndex.get(typeof role === 'string' ? role : `${role}`);
}

function spotSlot(t, spotId) {
    const key = typeof spotId === 'string' ? spotId : `${spotId}`;
    const own = t.spotIndex.get(key);
    if (own !== undefined) return own;
    const named = SpotIndex.spotById(spotSource() || EMPTY_SPOTS, key)?.id;
    return named === undefined ? undefined : t.spotIndex.get(String(named));
}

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

function shotKey(shots) {
    return shots === 2 ? 2 : shots ? 1 : 0;
}

function buildLocaleRanks(ids) {
    const ranks = new Uint32Array(ids.length);
    const order = Array.from({ length: ids.length }, (_, i) => i)
        .sort((a, b) => String(ids[a]).localeCompare(String(ids[b])));
    for (let rank = 0; rank < order.length; rank++) ranks[order[rank]] = rank;
    return ranks;
}

// Keep SharedArrayBuffer packing in JS so worker threads can attach the descriptor.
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

let shared = null;
function describe(raw) {
    const neutral = Object.fromEntries(raw.curveFields.map((name) => [name, raw.gaps.map(() => (name === 'deaths' ? 0 : 1))]));
    const maxBand = Math.max(0, ...raw.spots.map((spot) => Math.floor(spot[1] / raw.header.inputs.bandLevels)));
    const curves = raw.roles.map((role) => {
        const measured = raw.curves[role] || {};
        const byBand = new Map(Object.entries(measured).map(([band, curve]) => [Number(band), Object.fromEntries(
            raw.curveFields.map((name) => [name, addon.botAiPlanSpotFillCurve(
                curve[name].map((v) => v ?? undefined), name === 'deaths' ? 0 : 1)]))]));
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
        spotLocaleRanks: buildLocaleRanks(spotRecs.map((r) => r.id)),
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
        if (t.nativeFixture) t.nativeFixture.clearSpotCaches();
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
        if (t.spotCatalogVersion !== catalogVersion) liveSpotAt(t, s);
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
    for (const [alias, line] of Object.entries(d.header.inputs?.roleLines || {})) {
        if (roleIndex.has(line)) roleIndex.set(alias, roleIndex.get(line));
    }
    const spotIndex = new Map(d.spots.map((spot, index) => [String(spot[0]), index]));
    const rowFields = d.rowFields;
    const shotsIndex = new Map(d.shots.map((shots, index) => [shotKey(shots), index]));
    const shotsSlots = new Int32Array([-1, -1, -1]);
    for (const [k, index] of shotsIndex) shotsSlots[k] = index;
    const rows = rowViews(d.rows.buffer, d.rows.layout);
    const spotCount = d.spots.length;
    const spotLevels = new Float64Array(spotCount);
    const spotAt10 = new Float64Array(spotCount);
    const spotAt50 = new Float64Array(spotCount);
    const spotFallbackCap = new Float64Array(spotCount);
    const spotAccur = new Float64Array(spotCount);
    const spotEvasion = new Float64Array(spotCount);
    for (let s = 0; s < spotCount; s++) {
        const sp = d.spots[s];
        spotLevels[s] = sp[1];
        spotAt10[s] = sp[5] ?? NaN;
        spotAt50[s] = sp[6] ?? NaN;
        spotFallbackCap[s] = Number(sp[3]) * Number(sp[4]);
        spotAccur[s] = Number(sp[7]) || 0;
        spotEvasion[s] = Number(sp[8]) || 0;
    }
    const layout = {
        width: rows.width, fields: rows.fields, numGaps: rows.gaps,
        hasGates: !!rows.gates, hasGateShares: !!rows.gateShares,
        minGap: field(rowFields, 'minGap'), refGap: field(rowFields, 'refGap'),
        kph: field(rowFields, 'kph'), busy: field(rowFields, 'busy'),
        deaths: field(rowFields, 'deaths'), exp: field(rowFields, 'exp'),
        sp: field(rowFields, 'sp'), shots: field(rowFields, 'shots'),
        potions: field(rowFields, 'potions'), stacks: rowFields.indexOf('stacks'),
        fight: rowFields.indexOf('fight'), rest: rowFields.indexOf('rest'),
        taken: rowFields.indexOf('taken'), spellTaken: rowFields.indexOf('spellTaken'),
        cap: rowFields.indexOf('cap'), mix: rowFields.indexOf('mix'),
        gate: rowFields.indexOf('gate'), hpLost: rowFields.indexOf('hpLost'),
        mpLost: rowFields.indexOf('mpLost')
    };
    const curvesFlat = [];
    for (let r = 0; r < d.roles.length; r++) {
        for (let b = 0; b <= d.maxBand; b++) {
            const c = d.curves[r][b] || {};
            curvesFlat.push({
                kph: c.kph || [], fight: c.fight || [], exp: c.exp || [],
                busy: c.busy || [], deaths: c.deaths || [], taken: c.taken || []
            });
        }
    }
    const nativeFixture = new addon.BotAiPlanSpotFixtureTable(
        spotCount, d.roles.length, d.maxBand,
        d.header.inputs.bandLevels, d.header.inputs.maxLevel, ProgressionRates.DEEP_BLUE_LEVEL_GAP,
        spotLevels, spotAt10, spotAt50, spotFallbackCap, spotAccur, spotEvasion,
        Float64Array.from(d.gaps), layout,
        rows.cells, rows.numbers, rows.gates || EMPTY_F64, rows.gateShares || EMPTY_F64,
        rows.hasGate, rows.mix, rows.mixStart, curvesFlat
    );
    table = {
        header: d.header,
        roles: d.roles,
        roleIndex,
        spotIndex,
        spots: d.spots,
        spotLevels,
        spotLocaleRanks: buildLocaleRanks(d.spots.map((s) => s[0])),
        spotMinGaps: Float64Array.from(nativeFixture.spotMinGaps()),
        rows,
        curves: d.curves,
        kitSurface: d.kitSurface,
        maxBand: d.maxBand,
        gaps: d.gaps,
        shotsIndex,
        shotsCount: shotsIndex.size,
        shotsSlots,
        bandLevels: d.header.inputs.bandLevels,
        maxLevel: d.header.inputs.maxLevel,
        spotCatalogVersion: -1,
        spotRewardEntries: Array.from({ length: spotCount }),
        spotLiveEntries: Array.from({ length: spotCount }),
        nativeFixture,
        f: layout
    };
    return table;
}

function sharedDescriptor() {
    const t = load();
    if (t.native) {
        return { version: 2, mode: 'native', overrides: serializeOverrides(testOverrides) };
    }
    return shared;
}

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

function value(spotId, role, level, shots = true, rewardOptions = {}) {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    refreshValueMemo(t, rates);
    const spoilLevel = t.native ? (NativeEval.normalizeLevel(level, t.maxLevel) ?? level) : level;
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, spoilLevel);
    return toJsRow(valueMemo.rowAt(memoValue(t, rates, spotId, role, level, shots, skill)));
}

const MEMO_LEVELS = 128, MEMO_SKILLS = 32, MEMO_MAX_KEY = 2 ** 30;
function memoPart(value, limit) {
    if (typeof value === 'number') return Number.isInteger(value) && value >= 0 && value < limit ? value : -1;
    const text = `${value}`, number = Number(text);
    return Number.isInteger(number) && number >= 0 && number < limit && `${number}` === text ? number : -1;
}
function memoKeyParts(t, s, r, spotId, role, level, shots, skill) {
    const l = memoPart(level, MEMO_LEVELS), k = memoPart(skill, MEMO_SKILLS);
    if (s !== undefined && r !== undefined && l >= 0 && k >= 0) {
        const key = (((s * t.roles.length + r) * 3 + shotKey(shots)) * MEMO_LEVELS + l) * MEMO_SKILLS + k;
        if (key < MEMO_MAX_KEY) return [key, undefined];
    }
    return [undefined, `${spotId}\u0000${role}\u0000${level}\u0000${shotKey(shots)}\u0000${skill}`];
}
function memoValueResolved(t, rates, s, r, spotId, role, level, shots, skill, known = undefined) {
    const [keyInt, keyStr] = memoKeyParts(t, s, r, spotId, role, level, shots, skill);
    let slot = valueMemo.getSlot(keyInt, keyStr);
    if (slot == null) {
        DiagnosticConfig.developerDiagnostics && (stats.memoMisses += 1);
        const row = s === undefined || r === undefined ? null
            : computeValueResolved(t, rates, s, r, level, shots, skill, known);
        const stored = valueMemo.store(keyInt, keyStr, fromJsRow(row));
        if (stored.evicted) DiagnosticConfig.developerDiagnostics && (stats.memoEvictions += 1);
        slot = stored.slot;
    } else DiagnosticConfig.developerDiagnostics && (stats.memoHits += 1);
    return slot;
}
function memoValue(t, rates, spotId, role, level, shots, skill, known = undefined) {
    return memoValueResolved(t, rates, spotSlot(t, spotId), roleSlot(t, role), spotId, role, level, shots, skill, known);
}

const ALL_SPECIES = 255;
const EMPTY_F64 = new Float64Array(0);
let prodSummaries = new WeakMap();
let nextProdSummaryId = 0;
function allocateProdSummaryId() {
    if (nextProdSummaryId >= 0x7ffffffe) {
        nextProdSummaryId = 0;
        prodSummaries = new WeakMap();
        catalogVersion++;
        if (table) {
            table.spotRewardEntries.fill(undefined);
            table.spotLiveEntries.fill(undefined);
            table.spotCatalogVersion = catalogVersion;
            if (table.nativeFixture) table.nativeFixture.clearSpotCaches();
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
        const summary = { id, base, entries, entriesLen, count: 0, ids: EMPTY_F64, prods: EMPTY_F64 };
        prodSummaries.set(base, summary);
        return summary;
    }
    const ids = new Float64Array(count);
    const prods = new Float64Array(count);
    let at = 0;
    for (let i = 0; i < entriesLen; i++) {
        const entry = entries[i];
        const p = entry.production;
        if (!Number.isFinite(p)) continue;
        ids[at] = Number(entry.selfId);
        prods[at] = p;
        at++;
    }
    const summary = { id, base, entries, entriesLen, count, ids, prods };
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
        if (t.nativeFixture) t.nativeFixture.clearSpotCaches();
    }
    let entry = t.spotRewardEntries[s];
    if (entry === undefined) {
        const spotId = t.spots[s][0];
        const live = SpotIndex.spotById(rewardSpots, spotId);
        t.spotLiveEntries[s] = live;
        entry = prodSummaryFor(live || offlineRewardSpot(spotId));
        t.spotRewardEntries[s] = entry;
        t.nativeFixture?.setSpotProd(s, entry?.id || 0, entry?.ids || EMPTY_F64, entry?.prods || EMPTY_F64);
        return entry;
    }
    if (entry !== null) {
        const base = entry.base;
        const entries = base.npcEntries;
        if (entry.entries !== entries || entry.entriesLen !== (entries ? entries.length : 0)) {
            entry = prodSummaryFor(base);
            t.spotRewardEntries[s] = entry;
            t.nativeFixture?.setSpotProd(s, entry?.id || 0, entry?.ids || EMPTY_F64, entry?.prods || EMPTY_F64);
        }
    }
    return entry;
}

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

function killSpotAt(t, rowIdx, s, mask = ALL_SPECIES, maskedMixKey = '') {
    const prod = spotMetaAt(t, s);
    const base = prod ? prod.base : null;
    if (t.f.mix < 0 || !base) return base;
    const mixStart = t.rows.mixStart[rowIdx], mixEnd = t.rows.mixStart[rowIdx + 1];
    if (mixEnd <= mixStart) return base;
    const entries = base.npcEntries;
    const entriesLen = entries ? entries.length : 0;
    const key = `${t.spots[s][0]}|${maskedMixKey}|${entriesLen}`;
    let held = killSpots.get(key);
    if (held && held.base === base && held.entries === entries) return held.spot;
    held = { base, entries, spot: Rewards.mixSpot(base, t.rows.mix.subarray(mixStart, mixEnd), mask) };
    killSpotSet(key, held);
    return held.spot;
}

let speciesTable = null, speciesNpcs = null, speciesNpcCount = -1;
function syncSpeciesLevels(t) {
    const npcs = DataCache.npcs;
    const count = npcs ? npcs.length : -1;
    if (speciesTable === t && speciesNpcs === npcs && speciesNpcCount === count) return;
    speciesTable = t; speciesNpcs = npcs; speciesNpcCount = count;
    if (!npcs || !npcs.length) {
        t.nativeFixture.setSpeciesLevels(EMPTY_F64, EMPTY_F64);
        return;
    }
    const ids = new Float64Array(npcs.length), lvls = new Float64Array(npcs.length);
    const seen = new Set();
    let n = 0;
    for (let i = 0; i < npcs.length; i++) {
        const id = Number(npcs[i]?.selfId);
        if (!Number.isSafeInteger(id) || seen.has(id)) continue;
        seen.add(id);
        ids[n] = id;
        lvls[n++] = Number(npcs[i]?.template?.level) || 0;
    }
    t.nativeFixture.setSpeciesLevels(ids.subarray(0, n), lvls.subarray(0, n));
}

function prepareFixtureCombat(t, s, r, cellBase, botLevel) {
    syncSpeciesLevels(t);
    spotMetaAt(t, s);
    return t.nativeFixture.prepareCombat(s, r, cellBase, botLevel) || null;
}

function outleveled(spotId, level) {
    if (spotId == null) return 0;
    const t = load(), s = spotSlot(t, spotId);
    return s !== undefined
        ? addon.botAiPlanSpotOutleveled(t.spots[s][1], t.maxLevel, Number(level), ProgressionRates.DEEP_BLUE_LEVEL_GAP)
        : 0;
}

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
        c = prepareFixtureCombat(t, s, r, r * t.shotsCount + shotSlot, botLevel);
        if (!c) return null;
    }
    const rewards = Rewards.value(killSpotAt(t, c.rowIdx, s, c.mask, c.maskedMixKey), botLevel, { spoilSkillLevel: skill });
    return toJsRow(t.nativeFixture.finishValueFromCombat(
        c.token, rates.exp, rates.sp, rates.drop, !!rewards,
        rewards?.adena || 0, rewards?.drop || 0, rewards?.spoil || 0, rewards?.load || 0
    ));
}

function production(spotId, role, level, shots = true) {
    const t = load(), rates = ProgressionRates.profile();
    refreshCatalog(rates);
    refreshValueMemo(t, rates);
    const slot = memoValue(t, rates, spotId, role, level, shots, roleSpoilLevel(role, level));
    return valueMemo.productionAt(slot) ?? null;
}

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
    syncSpeciesLevels(t);
    spotMetaAt(t, s);
    return t.nativeFixture.evalKills(s, r, r * t.shotsCount + shotSlot, Math.min(t.maxLevel, Number(level))) ?? null;
}

function huntShare(production, hunters, kills) {
    return addon.botAiPlanSpotHuntShare(
        production == null ? NaN : Number(production),
        hunters == null ? NaN : Number(hunters),
        kills == null ? NaN : Number(kills)
    );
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
        const row = toJsRow(valueMemo.rowAt(slot));
        if (!row) return null;
        return NativeEval.cycleFromCombat(combat, row, spotRec);
    }
    if (t.f.fight < 0) return null;
    const shotSlot = t.shotsSlots[shotKey(shots)];
    if (shotSlot < 0) return null;
    const c = prepareFixtureCombat(t, s, r, r * t.shotsCount + shotSlot, Math.min(t.maxLevel, Number(level)));
    if (!c) return null;
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    const slot = memoValueResolved(t, rates, s, r, spotId, role, level, shots, skill, c);
    const stored = valueMemo.rowAt(slot);
    if (!stored) return null;
    const cy = t.nativeFixture.finishCycleFromCombat(c.token, stored);
    return cy ? { spotId: t.spots[s][0], ...cy } : null;
}

function roleClass(role, level) {
    const classes = lineClasses(role);
    return classes ? classes[level < 20 ? 0 : level < 40 ? 1 : 2] : null;
}

function lineClass(role) {
    return lineClasses(role)?.[2] ?? null;
}

function lineClasses(role) {
    const inputs = load().header.inputs, name = `${role}`;
    return inputs.roleClasses?.[name] || inputs.roleClasses?.[inputs.roleLines?.[name]];
}

function spotLevel(spotId) {
    const t = load();
    const s = spotSlot(t, spotId);
    return s === undefined ? null : t.spots[s][1];
}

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
    return t.nativeFixture.referenceLevel(s, r, r * t.shotsCount + shotSlot) ?? null;
}

const bestExpScratch = new Float64Array(3);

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
                        const scanLevels = addon.botAiPlanSpotExpScanLevelOrder(botLevel, minSpotLvl, maxSpotLvl);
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
                                    bestIndex = s; bestHeld = held; bestLvl = lvl; bestS = s;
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
                                bestIndex = s; bestHeld = held; bestLvl = lvl; bestS = s;
                            }
                        }
                    }
                }
                if (expKitCacheKey) t.bestExpByKit.set(expKitCacheKey, bestIndex);
            }
        } else if (!t.native) {
            const cellBase = r * t.shotsCount + shotSlot;
            if (isIncome) {
                const spotMinGaps = t.spotMinGaps;
                for (let s = 0; s < spotCount; s++) {
                    const gap = botLevel - spotLevels[s];
                    if (gap > deepBlue || !(gap >= spotMinGaps[s])) continue;
                    const c = prepareFixtureCombat(t, s, r, cellBase, botLevel);
                    if (!c) continue;
                    const row = computeValueResolved(t, rates, s, r, level, shots, skill, c);
                    if (!row) continue;
                    const held = (row.adena + row.loot) * fullShare(t, s, c.production ?? NaN, c.kills);
                    if (bestIndex < 0 || held > bestHeld) { bestIndex = s; bestHeld = held; bestRow = row; }
                }
            } else {
                syncSpeciesLevels(t);
                for (let s = 0; s < spotCount; s++) spotMetaAt(t, s);
                const cands = t.nativeFixture.bestExpCandidates(r, cellBase, botLevel, rates.exp);
                for (let i = 0; i < cands.length; i++) {
                    const cand = cands[i];
                    const held = cand.exp * fullShare(t, cand.s, cand.production ?? NaN, cand.kills);
                    if (bestIndex < 0 || held > bestHeld) { bestIndex = cand.s; bestHeld = held; }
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
        const row = toJsRow(valueMemo.rowAt(memoValueResolved(t, rates, index, r, spotId, role, level, shots, skill)));
        return Object.freeze({ ...row, income, spotId, useShots: shots });
    }));
    if (incomeRows.size >= 128) {
        incomeRows.delete(incomeRows.keys().next().value);
        DiagnosticConfig.developerDiagnostics && (stats.incomeEvictions += 1);
    }
    incomeRows.set(key, result);
    return result;
}

function rankedSpotIds(role, level, costs = { shots: 0, potions: 0 }, minGap = -7, shots = true, rewardOptions = {}) {
    const { t, rates } = incomeSource();
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    DiagnosticConfig.developerDiagnostics && (stats.spotIdRanks += 1);
    return rankIncome(t, rates, role, level, costs, minGap, shots, skill).map(({ index }) => t.spots[index][0]);
}

function rankedSpotValues(role, level, costs = { shots: 0, potions: 0 }, minGap = -7, shots = true, rewardOptions = {}) {
    const { t, rates } = incomeSource();
    const skill = rewardOptions.spoilSkillLevel ?? roleSpoilLevel(role, level);
    DiagnosticConfig.developerDiagnostics && (stats.spotIdRanks += 1);
    return rankIncome(t, rates, role, level, costs, minGap, shots, skill).map(({ index, held }) => ({ spotId: t.spots[index][0], value: held }));
}

const BASIS_MIN_GAP = -15;
function rankIncome(t, rates, role, level, costs, minGap, shots, skill) {
    const lvlNum = t.native ? NativeEval.normalizeLevel(level, t.maxLevel) : Number(level);
    if (lvlNum === null || !Number.isFinite(lvlNum)) return [];
    const basisGap = Math.min(minGap, BASIS_MIN_GAP);
    const basisKey = `${role}:${lvlNum}:${basisGap}:${shotKey(shots)}:${skill}`;
    let ranked = incomeBases.rank(basisKey, lvlNum, minGap, costs.shots, costs.potions);
    if (ranked) return ranked;

    const nSpots = t.spots.length;
    const indexes = new Uint32Array(nSpots);
    const levels = new Float64Array(nSpots);
    const localeRanks = new Uint32Array(nSpots);
    const moneys = new Float64Array(nSpots);
    const shotVec = new Float64Array(nSpots);
    const potionVec = new Float64Array(nSpots);
    const shares = new Float64Array(nSpots);
    let count = 0;
    const r = roleSlot(t, role);
    const shotSlot = t.shotsSlots[shotKey(shots)];
    if (r !== undefined && shotSlot >= 0) {
        const botLevel = Math.min(t.maxLevel, lvlNum);
        const spotLevels = t.spotLevels, spotRanks = t.spotLocaleRanks;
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
                    levels[count] = spotLevels[index];
                    localeRanks[count] = spotRanks[index];
                    moneys[count] = inc.money;
                    shotVec[count] = inc.shots;
                    potionVec[count] = inc.potions;
                    shares[count] = fullShare(t, index, combat.production, inc.kills);
                    count++;
                }
            }
        } else {
            const cellBase = r * t.shotsCount + shotSlot;
            for (let index = 0; index < nSpots; index++) {
                const diff = spotLevels[index] - lvlNum;
                if (diff < basisGap || diff > 8) continue;
                const c = prepareFixtureCombat(t, index, r, cellBase, botLevel);
                if (!c) continue;
                const slot = memoValueResolved(t, rates, index, r, t.spots[index][0], role, lvlNum, shots, skill, c);
                const row = valueMemo.rowAt(slot);
                if (!row) continue;
                indexes[count] = index;
                levels[count] = spotLevels[index];
                localeRanks[count] = spotRanks[index];
                moneys[count] = row.adena + row.loot;
                shotVec[count] = row.shots;
                potionVec[count] = row.potions;
                shares[count] = fullShare(t, index, c.production ?? NaN, row.kills);
                count++;
            }
        }
    }
    const evictions = incomeBases.insert(
        basisKey, indexes.subarray(0, count), levels.subarray(0, count),
        localeRanks.subarray(0, count), moneys.subarray(0, count),
        shotVec.subarray(0, count), potionVec.subarray(0, count), shares.subarray(0, count)
    );
    if (evictions > 0 && DiagnosticConfig.developerDiagnostics) stats.baseEvictions += evictions;
    return incomeBases.rank(basisKey, lvlNum, minGap, costs.shots, costs.potions) || [];
}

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

function kitSurface(role, level) {
    const t = load(), byBand = t.kitSurface?.rows?.[`${role}`] || t.kitSurface?.rows?.[t.header.inputs.roleLines?.[role]];
    if (!byBand) return null;
    const rows = Array.from({ length: Math.max(byBand.length, t.maxBand + 2) }, (_, i) => {
        const row = byBand[i];
        return row ? { fight: row[0], taken: row[1] } : undefined;
    });
    return addon.botAiPlanSpotKitSurfaceBand(rows, Math.floor(Number(level) / t.bandLevels), t.maxBand) || null;
}

function revision() {
    incomeSource();
    return tableRevision;
}

function useFile(next = null) {
    customFile = !next || path.resolve(next) === path.resolve(DEFAULT_FILE) ? null : next;
    testOverrides = null;
    table = null;
    shared = null;
    NativeEval.clearCaches();
    tableRevision++;
    bestRows.clear();
    valueMemo.clear();
    incomeBases.clear();
}

function setTestOverrides(overrides = null) {
    testOverrides = deserializeOverrides(overrides);
    table = null;
    tableRevision++;
    bestRows.clear();
    valueMemo.clear();
    incomeBases.clear();
}

function isDefaultLive() {
    return !customFile && !shared && !testOverrides && load().native === true;
}

function activeSpots() {
    return spotSource() || EMPTY_SPOTS;
}

const expGapFactor = (gap) => addon.botAiPlanSpotExpGapFactor(Number(gap));

module.exports = { value, kills, cycle, production, huntShare, geodataProfile, kitSurface, roleClass, lineClass, roleFor, roleSpoilLevel, spotLevel, outleveled, referenceLevel, roles, spotIds, revision, best, rankedIncome, rankedSpotIds, rankedSpotValues, useFile, useSpots, setTestOverrides, isDefaultLive, activeSpots, expGapFactor, cacheStats, sharedDescriptor, attachShared, DEFAULT_FILE };
