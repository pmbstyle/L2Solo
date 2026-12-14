'use strict';

// `npm run check`: structural integrity check for the committed bot tables
// (`data/Bots/spot-reward-npcs.json`, `data/Bots/town-ways.json`, and any
// present optional `data/Bots/spot-table.json` or offline `data/Bots/hunt/*.json`
// files). Verifies presence, JSON/schema validity, spot compositions, and town
// route coordinates without coupling PR checks to raw source-file hashes.
//
// Usage:
//   node scripts/check-tables.js [--strict] [--root=<dir>]
//   node scripts/check-tables.js --drift [--samples=6] [--hours=0.5] [--max-drift=20]
const fs = require('fs');
const os = require('os');
const path = require('path');

const ROOT = path.resolve(__dirname, '..');
const REQUIRED = Object.freeze(['data/Bots/spot-reward-npcs.json', 'data/Bots/town-ways.json']);
const OPTIONAL_SPOT_TABLE = 'data/Bots/spot-table.json';
const REQUIRED_SPOT_FIELDS = Object.freeze([
    'minGap', 'refGap', 'kph', 'busy', 'deaths', 'exp', 'sp', 'adena', 'loot', 'shots', 'potions'
]);

function validateSpotRewardCatalog(data, file) {
    const errors = [];
    if (!data || typeof data !== 'object' || data.schema !== 1 || !Array.isArray(data.rows) || !data.rows.length) {
        errors.push(`Bot table ${file}: invalid or missing schema/rows (expected schema 1 and non-empty rows).`);
        return errors;
    }
    for (let i = 0; i < data.rows.length; i++) {
        const row = data.rows[i];
        if (!Array.isArray(row) || row.length < 4
            || typeof row[0] !== 'string' || !row[0]
            || !Array.isArray(row[1]) || !row[1].length
            || typeof row[2] !== 'number' || !Number.isFinite(row[2]) || row[2] < 0
            || typeof row[3] !== 'number' || !Number.isFinite(row[3]) || row[3] < 0) {
            errors.push(`Bot table ${file}: malformed spot composition at index ${i}.`);
            break;
        }
        if (row.length >= 5 && (typeof row[4] !== 'number' || !Number.isFinite(row[4]) || row[4] < 0)) {
            errors.push(`Bot table ${file}: malformed spawnArea at spot '${row[0]}'.`);
            break;
        }
        let badEntry = false;
        for (let j = 0; j < row[1].length; j++) {
            const entry = row[1][j];
            if (!Array.isArray(entry) || entry.length < 2
                || !Number.isInteger(entry[0]) || entry[0] <= 0
                || typeof entry[1] !== 'number' || !Number.isFinite(entry[1]) || entry[1] <= 0) {
                badEntry = true;
                break;
            }
            if (entry.length >= 3 && (!Array.isArray(entry[2]) || entry[2].some(p => (
                !Array.isArray(p) || p.length < 2
                || typeof p[0] !== 'number' || !Number.isFinite(p[0]) || p[0] < 1
                || typeof p[1] !== 'number' || !Number.isFinite(p[1]) || p[1] < 0
            )))) {
                badEntry = true;
                break;
            }
        }
        if (badEntry) {
            errors.push(`Bot table ${file}: malformed NPC entry at spot '${row[0]}'.`);
            break;
        }
    }
    return errors;
}

function isFiniteCoordArray(arr, minLen) {
    if (!Array.isArray(arr) || arr.length < minLen || arr.length % 3 !== 0) return false;
    for (let i = 0; i < arr.length; i++) {
        if (typeof arr[i] !== 'number' || !Number.isFinite(arr[i])) return false;
    }
    return true;
}

function validateSpotTable(data, file) {
    const errors = [];
    const header = data?.header;
    if (!header || header.schema !== 1) {
        errors.push(`Bot table ${file}: invalid or missing header.schema (expected 1).`);
        return errors;
    }
    if (header.generator !== 'scripts/generate-spot-table.js') {
        errors.push(`Bot table ${file}: unexpected header.generator '${header.generator}'.`);
    }
    const inputs = header.inputs;
    if (!inputs || typeof inputs !== 'object'
        || typeof inputs.bandLevels !== 'number' || !Number.isFinite(inputs.bandLevels) || inputs.bandLevels <= 0
        || typeof inputs.maxLevel !== 'number' || !Number.isFinite(inputs.maxLevel) || inputs.maxLevel <= 0) {
        errors.push(`Bot table ${file}: invalid or missing header.inputs (requires positive bandLevels and maxLevel).`);
    }
    if (!Array.isArray(data.roles) || !data.roles.length) errors.push(`Bot table ${file}: missing roles array.`);
    if (!Array.isArray(data.shots) || !data.shots.length) errors.push(`Bot table ${file}: missing shots array.`);
    if (!Array.isArray(data.gaps) || !data.gaps.length) errors.push(`Bot table ${file}: missing gaps array.`);
    if (!Array.isArray(data.rowFields) || !data.rowFields.length) errors.push(`Bot table ${file}: missing rowFields array.`);
    if (!Array.isArray(data.curveFields) || !data.curveFields.length) errors.push(`Bot table ${file}: missing curveFields array.`);
    if (!Array.isArray(data.spots) || !data.spots.length) errors.push(`Bot table ${file}: missing spots array.`);
    if (!Array.isArray(data.rows) || !data.rows.length) errors.push(`Bot table ${file}: missing rows array.`);
    if (!data.curves || typeof data.curves !== 'object') errors.push(`Bot table ${file}: missing curves object.`);
    if (errors.length) return errors;

    for (const name of REQUIRED_SPOT_FIELDS) {
        if (!data.rowFields.includes(name)) errors.push(`Bot table ${file}: rowFields missing '${name}'.`);
    }
    if (data.rows.length !== data.spots.length) {
        errors.push(`Bot table ${file}: rows.length (${data.rows.length}) !== spots.length (${data.spots.length}).`);
    }
    if (errors.length) return errors;

    const width = data.roles.length * data.shots.length;
    const fieldCount = data.rowFields.length;
    const kphIdx = data.rowFields.indexOf('kph');
    const expIdx = data.rowFields.indexOf('exp');
    let huntableRows = 0;

    for (let s = 0; s < data.spots.length; s++) {
        const spot = data.spots[s];
        if (!Array.isArray(spot) || typeof spot[0] !== 'string' || !spot[0]
            || typeof spot[1] !== 'number' || !Number.isFinite(spot[1])) {
            errors.push(`Bot table ${file}: malformed spot entry at index ${s}.`);
            break;
        }
        const rowSet = data.rows[s];
        if (!Array.isArray(rowSet) || rowSet.length !== width) {
            errors.push(`Bot table ${file}: spot '${spot[0]}' has ${Array.isArray(rowSet) ? rowSet.length : 'non-array'} cells (expected ${width}).`);
            break;
        }
        let badRow = null;
        for (let c = 0; c < width; c++) {
            const row = rowSet[c];
            if (row === null) continue;
            if (!Array.isArray(row) || row.length !== fieldCount
                || typeof row[kphIdx] !== 'number' || !Number.isFinite(row[kphIdx]) || row[kphIdx] < 0
                || typeof row[expIdx] !== 'number' || !Number.isFinite(row[expIdx]) || row[expIdx] < 0) {
                badRow = `spot '${spot[0]}' cell ${c}`;
                break;
            }
            huntableRows += 1;
        }
        if (badRow) {
            errors.push(`Bot table ${file}: invalid row at ${badRow}.`);
            break;
        }
    }
    if (!errors.length && huntableRows === 0) {
        errors.push(`Bot table ${file}: contains zero huntable rows.`);
    }

    const gapCount = data.gaps.length;
    for (const role of data.roles) {
        const byBand = data.curves[role];
        if (!byBand || typeof byBand !== 'object' || !Object.keys(byBand).length) {
            errors.push(`Bot table ${file}: missing curves for role '${role}'.`);
            break;
        }
        let badBand = null;
        for (const [band, fields] of Object.entries(byBand)) {
            if (!fields || typeof fields !== 'object') { badBand = `${role}:${band}`; break; }
            for (const curveField of data.curveFields) {
                const values = fields[curveField];
                if (!Array.isArray(values) || values.length !== gapCount
                    || values.some(v => v !== null && (typeof v !== 'number' || !Number.isFinite(v)))
                    || (curveField === 'kph' && !values.some(v => typeof v === 'number'))) {
                    badBand = `${role}:${band}.${curveField}`;
                    break;
                }
            }
            if (badBand) break;
        }
        if (badBand) {
            errors.push(`Bot table ${file}: malformed curve ${badBand}.`);
            break;
        }
    }
    return errors;
}

function validateTownWays(data, file) {
    const errors = [];
    const header = data?.header;
    if (!header || header.schema !== 1) {
        errors.push(`Bot table ${file}: invalid or missing header.schema (expected 1).`);
        return errors;
    }
    if (header.generator !== 'scripts/generate-town-ways.js') {
        errors.push(`Bot table ${file}: unexpected header.generator '${header.generator}'.`);
    }
    if (!data.towns || typeof data.towns !== 'object' || Array.isArray(data.towns) || !Object.keys(data.towns).length) {
        errors.push(`Bot table ${file}: missing or empty towns map.`);
    }
    if (!data.ways || typeof data.ways !== 'object' || Array.isArray(data.ways) || !Object.keys(data.ways).length) {
        errors.push(`Bot table ${file}: missing or empty ways map.`);
    }
    if (errors.length) return errors;

    for (const [townKey, town] of Object.entries(data.towns)) {
        if (!town || typeof town !== 'object' || Array.isArray(town)) {
            errors.push(`Bot table ${file}: malformed town '${townKey}'.`);
            break;
        }
        const spurs = town.spurs === undefined ? [] : town.spurs;
        if (!Array.isArray(spurs)) {
            errors.push(`Bot table ${file}: town '${townKey}' spurs is not an array.`);
            break;
        }
        let badSpur = false;
        for (const spur of spurs) {
            if (!spur || typeof spur !== 'object' || !isFiniteCoordArray(spur.points, 3)
                || (spur.toNpc !== undefined && (!Array.isArray(spur.toNpc) || (spur.toNpc.length > 0 && !isFiniteCoordArray(spur.toNpc, 3))))
                || (spur.at !== undefined && !isFiniteCoordArray(spur.at, 3))) {
                badSpur = true;
                break;
            }
        }
        if (badSpur) {
            errors.push(`Bot table ${file}: town '${townKey}' has malformed spur coordinates.`);
            break;
        }
    }

    for (const [spotId, way] of Object.entries(data.ways)) {
        if (!way || typeof way !== 'object'
            || typeof way.town !== 'string'
            || !Object.prototype.hasOwnProperty.call(data.towns, way.town)
            || !isFiniteCoordArray(way.out, 6)) {
            errors.push(`Bot table ${file}: malformed way for spot '${spotId}'.`);
            break;
        }
        if (way.back !== undefined && (!Array.isArray(way.back) || (way.back.length > 0 && !isFiniteCoordArray(way.back, 6)))) {
            errors.push(`Bot table ${file}: malformed back path for spot '${spotId}'.`);
            break;
        }
        if (way.spurs !== undefined) {
            if (!Array.isArray(way.spurs) || way.spurs.some(spur => !spur || !isFiniteCoordArray(spur.points, 3))) {
                errors.push(`Bot table ${file}: malformed spot spurs for spot '${spotId}'.`);
                break;
            }
        }
    }
    return errors;
}

function validateHuntTable(data, file) {
    const errors = [];
    const header = data?.header;
    if (!header || header.schema !== 1 || header.generator !== 'scripts/hunt-tables/build.js') {
        errors.push(`Bot table ${file}: invalid header (expected schema 1 from scripts/hunt-tables/build.js).`);
    }
    return errors;
}

function huntFiles(root) {
    const huntDir = path.join(root, 'data', 'Bots', 'hunt');
    if (!fs.existsSync(huntDir)) return [];
    return fs.readdirSync(huntDir)
        .filter(name => name.endsWith('.json'))
        .sort()
        .map(name => `data/Bots/hunt/${name}`);
}

function parseTable(root, file) {
    try {
        return { data: JSON.parse(fs.readFileSync(path.join(root, file), 'utf8')), error: null };
    } catch (error) {
        return { data: null, error: `Bot table ${file}: unreadable JSON (${error.message}).` };
    }
}

function checkTables(root = ROOT, strict = true) {
    const errors = [], warnings = [], fresh = [];
    for (const file of REQUIRED) {
        const full = path.join(root, file);
        if (!fs.existsSync(full)) {
            const rebuild = file === 'data/Bots/town-ways.json' ? 'tables/ways/$sha' : 'tables/spot/$sha';
            (strict ? errors : warnings).push(`Bot table ${file} is missing. Rebuild with \`npm run tables -- --force\` or ${rebuild}.`);
            continue;
        }
        const { data, error } = parseTable(root, file);
        if (error) { errors.push(error); continue; }
        const found = file === 'data/Bots/spot-reward-npcs.json'
            ? validateSpotRewardCatalog(data, file)
            : validateTownWays(data, file);
        if (found.length) errors.push(...found);
        else fresh.push(file);
    }
    if (fs.existsSync(path.join(root, OPTIONAL_SPOT_TABLE))) {
        const { data, error } = parseTable(root, OPTIONAL_SPOT_TABLE);
        if (error) errors.push(error);
        else {
            const found = validateSpotTable(data, OPTIONAL_SPOT_TABLE);
            if (found.length) errors.push(...found);
            else fresh.push(OPTIONAL_SPOT_TABLE);
        }
    }
    for (const file of huntFiles(root)) {
        const { data, error } = parseTable(root, file);
        if (error) { errors.push(error); continue; }
        const found = validateHuntTable(data, file);
        if (found.length) errors.push(...found);
        else fresh.push(file);
    }
    return { errors, warnings, fresh };
}

function median(values) {
    if (!values.length) return 0;
    const sorted = values.slice().sort((a, b) => a - b);
    return sorted[(sorted.length - 1) >> 1];
}

function resolveShotSlot(shots) {
    for (const candidate of [1, true, 'on']) {
        const idx = shots.indexOf(candidate);
        if (idx >= 0) return { shotsIdx: idx, shotArg: 1 };
    }
    for (const candidate of [0, false, 'off']) {
        const idx = shots.indexOf(candidate);
        if (idx >= 0) return { shotsIdx: idx, shotArg: 0 };
    }
    for (const candidate of [2, 'blessed']) {
        const idx = shots.indexOf(candidate);
        if (idx >= 0) return { shotsIdx: idx, shotArg: 2 };
    }
    throw new Error(`spot-table.json has no recognized shot mode in [${shots.join(', ')}]`);
}

// Behavior-drift probe: runs live cold combat (`scripts/generate-spot-table.js`)
// on a deterministic sample of huntable spot-table cells and reports relative
// kph drift against the committed `data/Bots/spot-table.json`.
function measureDrift({ root = ROOT, samples = 6, hours = 0.5 } = {}) {
    process.env.TZ = 'UTC';
    const file = path.join(root, 'data/Bots/spot-table.json');
    const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
    const kphIdx = raw.rowFields.indexOf('kph');
    const refGapIdx = raw.rowFields.indexOf('refGap');
    const { shotsIdx, shotArg } = resolveShotSlot(raw.shots);
    const width = raw.shots.length;
    const preferredRoles = ['2', '12', '8', '24', '5', '16'].filter(r => raw.roles.includes(r));
    const roleIndices = (preferredRoles.length ? preferredRoles : raw.roles.slice(0, 6)).map(r => raw.roles.indexOf(r));

    const Generator = require('./generate-spot-table');
    const catalogue = Generator.buildCatalogue();
    const profileById = new Map(catalogue.profiles.map(p => [String(p.id), p]));
    const tmpCat = path.join(os.tmpdir(), `check-tables-drift-${process.pid}-${Date.now()}.json`);
    let sim;
    try {
        fs.writeFileSync(tmpCat, JSON.stringify({ spots: catalogue.spots, profiles: catalogue.profiles }));
        sim = Generator.loadSimulation(tmpCat);
    } finally {
        fs.rmSync(tmpCat, { force: true });
    }

    const candidates = [];
    for (let s = 0; s < raw.spots.length; s++) {
        const spotId = String(raw.spots[s][0]);
        const spotLevel = Number(raw.spots[s][1]);
        const profile = profileById.get(spotId);
        if (!profile || profile.raidBoss === true) continue;
        // Skip spots whose floor split differs from the committed table when running without geodata.
        if (Math.abs(Number(profile.avgLevel) - spotLevel) > 0.01) continue;
        candidates.push({ s, spotId, spotLevel, profile });
    }
    candidates.sort((a, b) => a.spotLevel - b.spotLevel || a.spotId.localeCompare(b.spotId));

    const picked = [];
    const usedSpots = new Set();
    for (let i = 0; i < samples && candidates.length; i++) {
        const r = roleIndices[i % roleIndices.length];
        const role = raw.roles[r];
        const targetIdx = Math.floor((i + 0.5) * candidates.length / samples);
        let chosen = null;
        for (let offset = 0; offset < candidates.length; offset++) {
            for (const dir of offset === 0 ? [0] : [1, -1]) {
                const idx = targetIdx + dir * offset;
                if (idx < 0 || idx >= candidates.length) continue;
                const cand = candidates[idx];
                if (usedSpots.has(cand.spotId)) continue;
                const row = raw.rows[cand.s]?.[r * width + shotsIdx];
                if (!row || !(row[kphIdx] > 5)) continue;
                const level = Math.min(raw.header?.inputs?.maxLevel || 78, Math.max(1, Math.round(cand.spotLevel + row[refGapIdx])));
                chosen = { spotId: cand.spotId, spotLevel: cand.spotLevel, role, level, tableKph: row[kphIdx], profile: cand.profile };
                break;
            }
            if (chosen) break;
        }
        if (chosen) {
            usedSpots.add(chosen.spotId);
            picked.push(chosen);
        }
    }

    const results = [];
    for (const item of picked) {
        const measured = Generator.perKill(Generator.hunt(item.profile, item.role, item.level, shotArg, hours, sim));
        const liveKph = Number(measured?.kph || 0);
        const driftPct = item.tableKph > 0 ? Math.abs(liveKph - item.tableKph) / item.tableKph * 100 : 0;
        results.push({ spotId: item.spotId, role: item.role, level: item.level, tableKph: item.tableKph, liveKph, driftPct });
    }
    const medianDriftPct = median(results.map(r => r.driftPct));
    const maxObservedDriftPct = results.reduce((m, r) => Math.max(m, r.driftPct), 0);
    return { results, medianDriftPct, maxObservedDriftPct };
}

function parseCliArgs(argv, env = process.env) {
    const out = { root: ROOT, strict: env.CI === 'true', drift: false, samples: 6, hours: 0.5, maxDrift: Infinity };
    const seen = new Set();
    const mark = name => {
        if (seen.has(name)) throw new Error(`Duplicate argument: --${name}`);
        seen.add(name);
    };
    for (const arg of argv) {
        if (arg === '--strict') {
            mark('strict');
            out.strict = true;
        } else if (arg === '--drift') {
            mark('drift');
            out.drift = true;
        } else if (arg.startsWith('--root=')) {
            mark('root');
            const value = arg.slice('--root='.length);
            if (!value) throw new Error('Invalid argument: --root= requires a directory path');
            out.root = path.resolve(value);
        } else if (arg.startsWith('--samples=')) {
            mark('samples');
            const raw = arg.slice('--samples='.length);
            if (!/^[1-9]\d*$/.test(raw)) throw new Error(`Invalid argument: ${arg} (expected integer >= 1)`);
            out.samples = Number(raw);
        } else if (arg.startsWith('--hours=')) {
            mark('hours');
            const raw = arg.slice('--hours='.length).trim();
            const value = raw ? Number(raw) : NaN;
            if (!Number.isFinite(value) || value <= 0) throw new Error(`Invalid argument: ${arg} (expected number > 0)`);
            out.hours = value;
        } else if (arg.startsWith('--max-drift=')) {
            mark('max-drift');
            const raw = arg.slice('--max-drift='.length).trim();
            const value = raw ? Number(raw) : NaN;
            if (!Number.isFinite(value) || value < 0) throw new Error(`Invalid argument: ${arg} (expected number >= 0)`);
            out.maxDrift = value;
        } else {
            throw new Error(`Unknown argument: ${arg}`);
        }
    }
    return out;
}

function main() {
    let options;
    try {
        options = parseCliArgs(process.argv.slice(2));
    } catch (error) {
        console.error(`error: ${error.message}`);
        process.exit(1);
    }
    const { errors, warnings, fresh } = checkTables(options.root, options.strict);
    for (const warning of warnings) console.warn(`warning: ${warning}`);
    for (const error of errors) console.error(`error: ${error}`);
    if (errors.length) process.exit(1);
    console.log(`Bot tables check passed: ${fresh.length} valid table${fresh.length === 1 ? '' : 's'}`
        + `${warnings.length ? `, ${warnings.length} warning${warnings.length === 1 ? '' : 's'}` : ''}`);

    if (options.drift) {
        if (!fresh.includes('data/Bots/spot-table.json')) {
            console.error('error: Cannot measure --drift because data/Bots/spot-table.json is missing or invalid.');
            process.exit(1);
        }
        const report = measureDrift({ root: options.root, samples: options.samples, hours: options.hours });
        if (!report.results.length) {
            console.error('error: Spot table behavior drift probe matched 0 huntable samples.');
            process.exit(1);
        }
        for (const row of report.results) {
            console.log(`  drift ${row.spotId} role=${row.role} lv=${row.level}: table=${row.tableKph.toFixed(1)} kph, live=${row.liveKph.toFixed(1)} kph (${row.driftPct.toFixed(1)}%)`);
        }
        console.log(`Spot table behavior drift (${report.results.length} samples, ${options.hours}h): median=${report.medianDriftPct.toFixed(1)}%, max=${report.maxObservedDriftPct.toFixed(1)}%`);
        if (report.medianDriftPct > options.maxDrift) {
            console.error(`error: Spot table median drift ${report.medianDriftPct.toFixed(1)}% exceeds --max-drift=${options.maxDrift}% (rebuild with \`npm run tables -- --force\`).`);
            process.exit(1);
        }
    }
}

if (require.main === module) main();

module.exports = { ROOT, checkTables, measureDrift, parseCliArgs };
