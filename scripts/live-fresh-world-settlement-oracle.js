#!/usr/bin/env node
'use strict';

/**
 * live-fresh-world-settlement-oracle.js -- Unseeded fresh-world settlement oracle.
 *
 *   node scripts/live-fresh-world-settlement-oracle.js [--binary <path>] [--data-dir <path>]
 *        [--mode geodata|no-geodata] [--warmup-sec <n>] [--observe-ms <ms>] [--bots <n>] [--json]
 *
 * Starts from a COMPLETELY EMPTY temp SQLite database with ephemeral ports.
 * Performs ZERO manual SQLite writes into bot_life_state, afk_trade_shops,
 * afk_trade_lines, craftShop, or any bot character row.
 *
 * Phase 1 (Natural fresh-world warmup at L2NODE_WORLD_TIME_SCALE=100):
 *   Lets l2-server seed, level, promote, migrate, and open shops organically.
 *   Cleanly stops l2-server via stdin EOF so WAL flushes.
 *
 * Phase 1b (Read-only SQLite verification on the naturally grown world):
 *   1. Active afk_trade_shops (sell type 1 AND buy type 3) with positive
 *      afk_trade_lines exist naturally, including Giran and mainland markets
 *      (Dion/Gludio for D-grade). All Giran shops sit inside the stall area,
 *      outside GIRAN_HOLE + clearance, with pairwise spacing >= 40.
 *   2. Open craftShop workshops (activity='crafting', stats.craftShop.open=true,
 *      non-empty entries) exist naturally, with >= 1 in Giran inside valid
 *      stall area and outside GIRAN_HOLE.
 *   3. Lv 20+ traders and crafters settle on mainland market towns
 *      (mainland share >= 90%, Giran > 0, Dion/Gludio > 0, 0 region mismatches).
 *   4. Hunters Lv 20+ (and Lv 40+) exist naturally, have non-starter mainland
 *      locX/locY/currentRegion matching their coordinates (Lv 20+ >= 80%, Lv 40+ >= 90%,
 *      0 region mismatches against regional_town(locX, locY, locZ)).
 *
 * Phase 2 (Restart at 1.0x real time + live TCP player in Giran Plaza):
 *   Creates human observer headless_1/HeadlessChar1 via normal TCP CharacterCreate
 *   and positions ONLY headless_1 at Giran Plaza (81920, 148000, -3466).
 *   Verifies CharInfo (0x03), PrivateStoreMsg (0x9c), PrivateStoreBuyMsg (0xb9),
 *   RecipeShopMsg (0xdb), valid stall geometry/spacing, clicking real sell (0x9b)
 *   and buy (0xb8) stores (>= 1 row each), and bot-only MoveToLocation (0x01)
 *   with movingActorsObserved > 0 and 0 stalled actors.
 *
 * Never touches a running server or live SQLite database.
 * Exit code 0 = PASS, 1 = FAIL.
 */

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { TcpPlayerClient } = require('./lib/c4-client/tcp-player-client');
const { parseCharInfoHeader } = require('./lib/c4-client/headless-parsers');

const REPO_ROOT = path.resolve(__dirname, '..');
const ACCOUNT = 'headless_1';
const CHAR_NAME = 'HeadlessChar1';

// Exact Giran plaza constants matching l2-bot-ops-core::shop_places / ShopPlaces.js
const GIRAN_BOUNDARY = { minX: 80911, maxX: 82947, minY: 147662, maxY: 149550 };
const GIRAN_MARGIN = 60;
const GIRAN_HOLE = { minX: 81667, maxX: 82174, minY: 148354, maxY: 148857, clearance: 80 };
const GIRAN_SPACING = 40;
const GIRAN_OBSERVER = { x: 81920, y: 148000, z: -3466 };

// MoveTo.js parity constants
const MOVE_PROGRESS_DISTANCE = 8;
const MOVE_STALL_SAMPLES = 3;

const STARTER_VILLAGES = new Set([
    'Talking Island',
    'Elven Village',
    'Dark Elven Village',
    'Orc Village',
    'Dwarven Village',
]);

const MAINLAND_MARKETS = new Set([
    'Giran',
    'Dion',
    'Gludio',
    'Gludin',
    'Oren',
    "Hunter's Village",
    'Heine',
    'Aden',
    'Goddard',
    'Rune',
    'Floran Village',
]);

// Starter spawn/village reference points for detecting stranded hunters.
const STARTER_SPAWN_CENTERS = [
    { name: 'Talking Island', x: -84108, y: 244604 },
    { name: 'Elven Village', x: 46926, y: 51511 },
    { name: 'Dark Elven Village', x: 9670, y: 15537 },
    { name: 'Orc Village', x: -45264, y: -112512 },
    { name: 'Dwarven Village', x: 115072, y: -178176 },
];

// Exact TownRespawn.js / l2-bot-ops-core::leveling_routes::regional_town lookup.
const TOWNS = [
    { name: 'Aden', locX: 146737, locY: 25807, locZ: -2008 },
    { name: 'Dark Elven Village', locX: 9670, locY: 15537, locZ: -4576 },
    { name: 'Dion', locX: 15631, locY: 142885, locZ: -2704 },
    { name: 'Dwarven Village', locX: 115072, locY: -178176, locZ: -880 },
    { name: 'Elven Village', locX: 46926, locY: 51511, locZ: -2976 },
    { name: 'Floran Village', locX: 17144, locY: 170156, locZ: -3504 },
    { name: 'Giran', locX: 83396, locY: 147904, locZ: -3400 },
    { name: 'Gludin', locX: -80752, locY: 149776, locZ: -3040 },
    { name: 'Gludio', locX: -12736, locY: 122816, locZ: -3112 },
    { name: 'Goddard', locX: 147966, locY: -55228, locZ: -2728 },
    { name: "Hunter's Village", locX: 117129, locY: 76917, locZ: -2688 },
    { name: 'Heine', locX: 111386, locY: 219413, locZ: -3544 },
    { name: 'Orc Village', locX: -45264, locY: -112512, locZ: -256 },
    { name: 'Oren', locX: 82992, locY: 53171, locZ: -1496 },
    { name: 'Rune', locX: 43824, locY: -47664, locZ: -792 },
    { name: 'Talking Island', locX: -84108, locY: 244604, locZ: -3728 },
];

const RESPAWN_ZONES = [
    { townIdx: 13, points: [[117258, -17696], [111573, -6727], [104357, -204], [98363, -186], [98372, -24720]] },
    { townIdx: 9, points: [[97820, -33007], [130600, -33101], [131029, -19205], [114478, -17118], [113183, -18971], [97723, -24594]] },
    { townIdx: 0, points: [[130704, -21362], [130886, -209], [112747, -173], [108637, -3399], [115372, -13695]] },
];

const CELL_TO_TOWN = new Map([
    ['23_18', 0], ['24_17', 0], ['24_18', 0], ['25_17', 0], ['25_18', 0], ['25_19', 0], ['24_19', 0],
    ['20_18', 1], ['19_18', 1], ['19_19', 1], ['18_19', 1], ['18_18', 1], ['18_20', 1], ['17_19', 1],
    ['18_10', 2], ['20_21', 2], ['20_22', 2], ['21_21', 2], ['21_22', 2],
    ['23_10', 3], ['23_11', 3], ['23_12', 3], ['24_10', 3], ['24_11', 3], ['24_12', 3], ['25_10', 3], ['25_11', 3], ['25_12', 3],
    ['21_19', 4], ['21_20', 4], ['20_19', 4], ['20_20', 4],
    ['20_23', 5],
    ['21_23', 6], ['22_21', 6], ['22_22', 6], ['23_21', 6], ['23_22', 6], ['24_21', 6], ['25_21', 6], ['20_24', 6], ['21_24', 6], ['21_25', 6],
    ['16_20', 7], ['16_21', 7], ['16_22', 7], ['17_20', 7], ['17_21', 7], ['17_22', 7], ['17_23', 7], ['18_22', 7], ['18_23', 7], ['18_24', 7], ['19_24', 7],
    ['19_20', 8], ['18_21', 8], ['19_21', 8], ['19_22', 8], ['19_23', 8], ['19_26', 8], ['20_26', 8],
    ['23_16', 9], ['24_14', 9], ['24_15', 9], ['24_16', 9], ['25_14', 9], ['25_15', 9], ['25_16', 9], ['26_14', 9],
    ['20_10', 10], ['23_20', 10], ['23_19', 10], ['24_20', 10], ['25_20', 10],
    ['22_23', 11], ['22_24', 11], ['22_25', 11], ['23_23', 11], ['23_24', 11], ['23_25', 11], ['24_23', 11],
    ['18_14', 12], ['19_13', 12], ['19_14', 12], ['19_15', 12], ['20_13', 12], ['20_14', 12], ['20_15', 12], ['16_10', 12],
    ['19_10', 13], ['21_18', 13], ['22_20', 13], ['22_19', 13], ['22_18', 13], ['22_17', 13], ['23_17', 13],
    ['21_15', 14], ['21_16', 14], ['21_17', 14], ['22_15', 14], ['22_16', 14], ['23_15', 14], ['16_11', 14], ['17_10', 14], ['17_11', 14], ['19_17', 14], ['20_16', 14], ['20_17', 14], ['19_16', 14], ['15_10', 14], ['15_11', 14], ['15_12', 14],
    ['15_23', 15], ['15_24', 15], ['15_25', 15], ['16_23', 15], ['16_24', 15], ['16_25', 15], ['17_24', 15], ['17_25', 15], ['18_25', 15],
]);

function regionalTownName(x, y, z) {
    if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
    const cellX = ((x | 0) >> 15) + 20;
    const cellY = ((y | 0) >> 15) + 18;
    if (cellX === 21 && cellY === 25 && Number.isFinite(z) && z < -3790) {
        return TOWNS[15].name;
    }
    for (const zone of RESPAWN_ZONES) {
        let inside = false;
        const pts = zone.points;
        let prev = pts.length - 1;
        for (let i = 0; i < pts.length; i += 1) {
            const [px, py] = pts[i];
            const [qx, qy] = pts[prev];
            if ((py > y) !== (qy > y) && x < ((qx - px) * (y - py)) / (qy - py) + px) {
                inside = !inside;
            }
            prev = i;
        }
        if (inside) return TOWNS[zone.townIdx].name;
    }
    const idx = CELL_TO_TOWN.get(`${cellX}_${cellY}`);
    if (idx !== undefined) return TOWNS[idx].name;
    let best = TOWNS[0];
    let bestD2 = Infinity;
    for (const t of TOWNS) {
        const dx = x - t.locX;
        const dy = y - t.locY;
        const d2 = dx * dx + dy * dy;
        if (d2 < bestD2) {
            bestD2 = d2;
            best = t;
        }
    }
    return best.name;
}

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: path.join(REPO_ROOT, 'data'),
        mode: 'no-geodata',
        warmupSec: 18,
        observeMs: 7000,
        bots: 180,
        json: false,
    };
    for (let i = 0; i < argv.length; i += 1) {
        const arg = argv[i];
        const next = () => {
            if (i + 1 >= argv.length) throw new Error('Missing value for ' + arg);
            i += 1;
            return argv[i];
        };
        if (arg === '--binary') opts.binary = path.resolve(next());
        else if (arg === '--data-dir') opts.dataDir = path.resolve(next());
        else if (arg === '--mode') opts.mode = next();
        else if (arg === '--warmup-sec') {
            const v = Number(next());
            if (!Number.isFinite(v) || v < 5) throw new Error('Invalid --warmup-sec: ' + v);
            opts.warmupSec = v;
        } else if (arg === '--observe-ms') {
            const v = Number(next());
            if (!Number.isFinite(v) || v < 1000) throw new Error('Invalid --observe-ms: ' + v);
            opts.observeMs = v;
        } else if (arg === '--bots') {
            const v = Number(next());
            if (!Number.isInteger(v) || v < 40) throw new Error('Invalid --bots: ' + v + ' (minimum 40)');
            opts.bots = v;
        } else if (arg === '--json') opts.json = true;
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node scripts/live-fresh-world-settlement-oracle.js [--binary <path>] [--data-dir <path>] [--mode geodata|no-geodata] [--warmup-sec <n>] [--observe-ms <ms>] [--bots <n>] [--json]');
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
    if (opts.mode !== 'geodata' && opts.mode !== 'no-geodata') {
        throw new Error('Invalid --mode: ' + opts.mode + ' (expected geodata or no-geodata)');
    }
    return opts;
}

function sleep(ms) { return new Promise((resolve) => setTimeout(resolve, ms)); }

function inGiranHole(x, y) {
    const c = GIRAN_HOLE.clearance;
    return x >= GIRAN_HOLE.minX - c && x <= GIRAN_HOLE.maxX + c &&
        y >= GIRAN_HOLE.minY - c && y <= GIRAN_HOLE.maxY + c;
}

function inGiranStallArea(x, y) {
    const m = GIRAN_MARGIN;
    return x >= GIRAN_BOUNDARY.minX + m && x <= GIRAN_BOUNDARY.maxX - m &&
        y >= GIRAN_BOUNDARY.minY + m && y <= GIRAN_BOUNDARY.maxY - m &&
        !inGiranHole(x, y);
}

function dist2d(ax, ay, bx, by) {
    return Math.hypot(ax - bx, ay - by);
}

function segmentIntersectsBox(ax, ay, bx, by, minX, maxX, minY, maxY) {
    let t0 = 0;
    let t1 = 1;
    const dx = bx - ax;
    const dy = by - ay;
    const edges = [[-dx, ax - minX], [dx, maxX - ax], [-dy, ay - minY], [dy, maxY - ay]];
    for (const [p, q] of edges) {
        if (Math.abs(p) < 1e-9) {
            if (q < 0) return false;
        } else {
            const r = q / p;
            if (p < 0) {
                if (r > t1) return false;
                if (r > t0) t0 = r;
            } else {
                if (r < t0) return false;
                if (r < t1) t1 = r;
            }
        }
    }
    return true;
}

function exitBoxStep(pt, minX, maxX, minY, maxY, pad) {
    if (pt.locX < minX || pt.locX > maxX || pt.locY < minY || pt.locY > maxY) {
        return pt;
    }
    const candidates = [
        { locX: minX - pad, locY: pt.locY, locZ: pt.locZ },
        { locX: maxX + pad, locY: pt.locY, locZ: pt.locZ },
        { locX: pt.locX, locY: minY - pad, locZ: pt.locZ },
        { locX: pt.locX, locY: maxY + pad, locZ: pt.locZ },
    ];
    candidates.sort((a, b) => dist2d(pt.locX, pt.locY, a.locX, a.locY) - dist2d(pt.locX, pt.locY, b.locX, b.locY));
    return candidates[0];
}

function boxCornerPath(start, end, minX, maxX, minY, maxY, pad) {
    if (!segmentIntersectsBox(start.locX, start.locY, end.locX, end.locY, minX, maxX, minY, maxY)) {
        return [end];
    }
    const corners = [
        { locX: minX - pad, locY: minY - pad, locZ: end.locZ },
        { locX: maxX + pad, locY: minY - pad, locZ: end.locZ },
        { locX: maxX + pad, locY: maxY + pad, locZ: end.locZ },
        { locX: minX - pad, locY: maxY + pad, locZ: end.locZ },
    ];
    const clear = (a, b) => !segmentIntersectsBox(a.locX, a.locY, b.locX, b.locY, minX, maxX, minY, maxY);
    let best = null;
    let bestLen = Infinity;
    const consider = (pts) => {
        let len = 0;
        let prev = start;
        for (const p of pts) {
            if (!clear(prev, p)) return;
            len += dist2d(prev.locX, prev.locY, p.locX, p.locY);
            prev = p;
        }
        if (len < bestLen) {
            bestLen = len;
            best = pts;
        }
    };
    for (let i = 0; i < corners.length; i += 1) {
        consider([corners[i], end]);
        consider([corners[i], corners[(i + 1) % 4], end]);
        consider([corners[i], corners[(i + 3) % 4], end]);
    }
    return best || [end];
}

async function walkSegment(client, from, to) {
    const hops = Math.max(1, Math.ceil(dist2d(from.locX, from.locY, to.locX, to.locY) / 600));
    let cur = { ...from };
    for (let i = 1; i <= hops; i += 1) {
        const next = {
            locX: Math.round(from.locX + ((to.locX - from.locX) * i) / hops),
            locY: Math.round(from.locY + ((to.locY - from.locY) * i) / hops),
            locZ: to.locZ,
        };
        const hopDist = dist2d(cur.locX, cur.locY, next.locX, next.locY);
        const seq = client.seq;
        client.walk(next, cur);
        let confirmed = null;
        try {
            const pkt = await client.packet('MoveToLocation', {
                sinceSeq: seq,
                timeoutMs: 1200,
                match: (entry) => entry.body.length >= 29 && entry.body.readUInt32LE(1) === client.actorId,
            });
            confirmed = parseMoveToLocation(pkt.body);
        } catch (_) { /* server rejected or did not echo */ }
        if (!confirmed) {
            break;
        }
        await sleep(Math.min(6000, Math.max(250, Math.ceil((hopDist / 115) * 1000) + 250)));
        cur = { locX: confirmed.toX, locY: confirmed.toY, locZ: confirmed.toZ };
        client.actorLoc = { ...cur };
    }
}

async function walkNear(client, target) {
    const cur = client.actorLoc || { locX: target.locX, locY: target.locY, locZ: target.locZ };
    const d3 = Math.hypot(cur.locX - target.locX, cur.locY - target.locY, cur.locZ - target.locZ);
    if (d3 <= 100) return;
    const d = dist2d(cur.locX, cur.locY, target.locX, target.locY);
    if (d < 1) return;
    const dx = target.locX - cur.locX;
    const dy = target.locY - cur.locY;
    const scale = Math.max(0, d - 60) / d;
    const dest = {
        locX: Math.round(cur.locX + dx * scale),
        locY: Math.round(cur.locY + dy * scale),
        locZ: target.locZ,
    };
    const hMinX = GIRAN_HOLE.minX - GIRAN_HOLE.clearance;
    const hMaxX = GIRAN_HOLE.maxX + GIRAN_HOLE.clearance;
    const hMinY = GIRAN_HOLE.minY - GIRAN_HOLE.clearance;
    const hMaxY = GIRAN_HOLE.maxY + GIRAN_HOLE.clearance;
    const pad = 40;
    const startSafe = exitBoxStep(cur, hMinX, hMaxX, hMinY, hMaxY, pad);
    const waypoints = [];
    if (startSafe !== cur) waypoints.push(startSafe);
    if (segmentIntersectsBox(startSafe.locX, startSafe.locY, dest.locX, dest.locY, hMinX, hMaxX, hMinY, hMaxY)) {
        const destSafe = exitBoxStep(dest, hMinX, hMaxX, hMinY, hMaxY, pad);
        for (const p of boxCornerPath(startSafe, destSafe, hMinX, hMaxX, hMinY, hMaxY, pad)) {
            waypoints.push(p);
        }
        if (destSafe !== dest) waypoints.push(dest);
    } else {
        waypoints.push(dest);
    }
    let from = cur;
    for (const wp of waypoints) {
        await walkSegment(client, from, wp);
        from = client.actorLoc || wp;
    }
}

function buildIni(dbPath, bots) {
    const starterPerRace = Math.max(5, Math.min(20, Math.floor(bots / 9)));
    return [
        '[Database]',
        'path = ' + dbPath,
        '[AuthServer]',
        'hostname = 127.0.0.1',
        'port = 0',
        '[GameServer]',
        'hostname = 127.0.0.1',
        'port = 0',
        'allowDirectZeroAuth = true',
        '[WorldObserver]',
        'enabled = false',
        '[BotPopulation]',
        'enabled = true',
        'maxBots = ' + bots,
        'starterBotsPerRace = ' + starterPerRace,
        'maxPlayingPopulation = ' + (bots + 40),
        'generatedColdBatchSize = 40',
        'generatedColdSeedDelayMs = 2000',
        '[ClanSimulation]',
        'enabled = true',
        '[Sieges]',
        'enabled = false',
        '[ClanWars]',
        'enabled = false',
        '[SevenSigns]',
        'enabled = false',
        '[General]',
        'maxLevel = 78',
        'progressionPreset = x10',
        '',
    ].join('\n');
}

function appendLog(logs, chunk) {
    logs.text += chunk.toString();
    if (logs.text.length > 65536) {
        logs.text = logs.text.slice(-32768);
    }
}

function normalizeRegionName(name) {
    const raw = typeof name === 'string' ? name.trim() : '';
    if (raw.toLowerCase() === 'floran_village') return 'Floran Village';
    return raw;
}

function spawnServer(opts, paths, logs, geoDir, timeScale) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof', '--data-dir', opts.dataDir];
    const env = {
        ...process.env,
        L2NODE_CONFIG_FILE: paths.iniPath,
        L2NODE_SHARED_CONFIG_FILE: '',
        L2NODE_GEODATA_DIR: geoDir,
        L2NODE_WORLD_TIME_SCALE: String(timeScale),
    };
    const proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
    proc.on('error', (err) => {
        logs.spawnError = err;
        appendLog(logs, `\n[spawn error] ${err.message}\n`);
    });
    proc.stdin?.on('error', () => {});
    proc.stdout.on('data', (c) => appendLog(logs, c));
    proc.stderr.on('data', (c) => appendLog(logs, c));
    return proc;
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 45000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (logs.spawnError) {
            throw new Error('l2-server failed to spawn: ' + logs.spawnError.message);
        }
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited early (code=' + proc.exitCode + ', signal=' + proc.signalCode + '); tail: ' + logs.text.slice(-1200));
        }
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0 && Number.isInteger(ready.gamePort) && ready.gamePort > 0) {
                return ready;
            }
        } catch (_) { /* pending */ }
        await sleep(100);
    }
    throw new Error('l2-server ready timeout; tail: ' + logs.text.slice(-1200));
}

async function stopServer(proc, report = null, label = 'server') {
    if (!proc) return;
    let forcedKill = false;
    if (proc.exitCode === null && proc.signalCode === null) {
        const exited = new Promise((resolve) => proc.once('exit', resolve));
        try { proc.stdin?.end(); } catch (_) { /* ignore */ }
        const timer = setTimeout(() => {
            if (proc.exitCode === null && proc.signalCode === null) {
                forcedKill = true;
                try { proc.kill('SIGKILL'); } catch (_) { /* ignore */ }
            }
        }, 8000);
        await exited;
        clearTimeout(timer);
        if (forcedKill) {
            const msg = `${label} required SIGKILL during shutdown (WAL may be unflushed)`;
            if (report) report.failures.push(msg);
            else throw new Error(msg);
        }
    }
    if (proc.exitCode !== 0 && proc.exitCode !== null) {
        const msg = `${label} exited non-zero on shutdown (code=${proc.exitCode}, signal=${proc.signalCode})`;
        if (report) report.failures.push(msg);
    } else if (!forcedKill && proc.signalCode !== null) {
        const msg = `${label} terminated by signal on shutdown (${proc.signalCode})`;
        if (report) report.failures.push(msg);
    }
}

function readUcs2Z(body, offset) {
    let end = offset;
    while (end + 1 < body.length) {
        if (body[end] === 0 && body[end + 1] === 0) {
            return { value: body.subarray(offset, end).toString('utf16le'), next: end + 2, terminated: true };
        }
        end += 2;
    }
    return { value: body.subarray(offset, end).toString('utf16le'), next: body.length, terminated: false };
}

function parseCharInfoPrivateStoreType(body) {
    // Matches crates/l2-c4-protocol/src/entity_responses.rs::encode_char_info:
    // op(1) + x,y,z,boat,actorId(20) + name(ucs2z) + 28*i32(112) + 4*f64(32) + 3*i32(12)
    // + title(ucs2z) + 5*i32(20) + 6*u8(6) + private_store_type(1).
    if (!body || body.length < 23 || body[0] !== 0x03) return null;
    const name = readUcs2Z(body, 21);
    if (!name.terminated) return null;
    const titleOffset = name.next + 156;
    if (titleOffset + 2 > body.length) return null;
    const title = readUcs2Z(body, titleOffset);
    if (!title.terminated) return null;
    const storeTypeOffset = title.next + 26;
    if (storeTypeOffset >= body.length) return null;
    return body[storeTypeOffset];
}

function parseStoreMsg(body, expectedOp) {
    if (!body || body.length < 7 || body[0] !== expectedOp) return null;
    const objectId = body.readUInt32LE(1);
    const decoded = readUcs2Z(body, 5);
    if (!decoded.terminated) return null;
    return { objectId, msg: decoded.value };
}

function parseMoveToLocation(body) {
    if (!body || body.length < 29) return null;
    return {
        objectId: body.readUInt32LE(1),
        toX: body.readInt32LE(5),
        toY: body.readInt32LE(9),
        toZ: body.readInt32LE(13),
        fromX: body.readInt32LE(17),
        fromY: body.readInt32LE(21),
        fromZ: body.readInt32LE(25),
    };
}

function parseStoreListResponse(body, op) {
    // 0x9b PrivateStoreListSell: op(1) + sellerId(4) + packageSale(4) + adena(4) + count(4) = 17-byte header, 34 bytes/row
    // 0xb8 PrivateStoreListBuy:  op(1) + merchantId(4) + adena(4) + count(4) = 13-byte header, 34 bytes/row
    if (op !== 0x9b && op !== 0xb8) {
        return { ownerId: 0, rowCount: 0, validFrame: false };
    }
    const headerLen = op === 0x9b ? 17 : 13;
    const countOffset = headerLen - 4;
    if (!body || body.length < headerLen || body[0] !== op) {
        return { ownerId: 0, rowCount: 0, validFrame: false };
    }
    const ownerId = body.readUInt32LE(1);
    const rowCount = body.readInt32LE(countOffset);
    // Match PacketWriter::finish(true) in crates/l2-c4-protocol/src/wire.rs:
    // pad payload to a 4-byte multiple, then append 4 + ((len + 4) % 8) bytes.
    const rawLen = headerLen + rowCount * 34;
    const rem4 = rawLen % 4;
    const aligned4 = rem4 === 0 ? rawLen : rawLen + (4 - rem4);
    const paddedLen = aligned4 + 4 + ((aligned4 + 4) % 8);
    const validFrame = rowCount >= 0 && body.length === paddedLen;
    return { ownerId, rowCount: validFrame ? rowCount : 0, validFrame };
}

function bumpMap(obj, key) {
    const k = key || '(empty)';
    obj[k] = (obj[k] || 0) + 1;
}

function auditDatabase(dbPath, report) {
    const db = new DatabaseSync(dbPath, { readOnly: true });
    try {
        db.exec('PRAGMA busy_timeout = 5000;');
        const bots = db.prepare(`
            SELECT characterId, accountName, characterName, level, currentRegion, spotId,
                   activity, phase, locX, locY, locZ, statsJson
            FROM bot_life_state
        `).all();

        // Mirror load_active_afk_trade_shops (JOIN characters, revision > 0,
        // escrowAdena >= 0, ORDER BY s.id, one active shop per owner).
        // LEFT JOIN bot_life_state so orphaned active shops remain visible to
        // corrupt/duplicate/region/geometry/spacing checks and fail dbOrphanShops.
        const rawShops = db.prepare(`
            SELECT s.id, s.ownerId, s.storeType, s.status, s.title, s.town, s.locX, s.locY, s.locZ,
                   s.revision, s.escrowAdena,
                   (b.characterId IS NOT NULL) AS ownerInLifeState,
                   (SELECT COUNT(*) FROM afk_trade_lines l WHERE l.shopId = s.id AND l.count > 0) AS lineCount
            FROM afk_trade_shops s
            INNER JOIN characters c ON c.id = s.ownerId
            LEFT JOIN bot_life_state b ON b.characterId = s.ownerId
            WHERE s.status = 'active' AND s.kind = 'shop' AND s.storeType IN (1, 3)
            ORDER BY s.id
        `).all();

        let dbCorruptShops = 0;
        let dbDuplicateOwnerShops = 0;
        let dbOrphanShops = 0;
        const seenShopOwners = new Set();
        const shops = [];
        for (const s of rawShops) {
            if (Number(s.ownerInLifeState) === 0) {
                dbOrphanShops += 1;
            }
            if (s.revision == null || Number(s.revision) <= 0 || s.escrowAdena == null || Number(s.escrowAdena) < 0) {
                dbCorruptShops += 1;
                continue;
            }
            const oid = Number(s.ownerId);
            if (seenShopOwners.has(oid)) {
                dbDuplicateOwnerShops += 1;
                continue;
            }
            seenShopOwners.add(oid);
            shops.push(s);
        }

        const totalLines = db.prepare(`
            SELECT COUNT(*) AS cnt
            FROM afk_trade_lines l
            JOIN afk_trade_shops s ON s.id = l.shopId
            INNER JOIN characters c ON c.id = s.ownerId
            WHERE s.status = 'active' AND s.kind = 'shop' AND s.storeType IN (1, 3)
              AND s.revision > 0 AND s.escrowAdena >= 0 AND l.count > 0
        `).get().cnt;

        const sellShops = shops.filter((s) => Number(s.storeType) === 1 && Number(s.lineCount) > 0);
        const buyShops = shops.filter((s) => Number(s.storeType) === 3 && Number(s.lineCount) > 0);
        const shopsWithLines = shops.filter((s) => Number(s.lineCount) > 0);
        const shopsByTown = {};
        const sellByTown = {};
        const buyByTown = {};
        const giranShops = [];
        let dbGiranOutside = 0;
        let dbGiranInHole = 0;
        let dbShopRegionMismatch = 0;
        const shopMismatchSamples = [];
        for (const s of shopsWithLines) {
            const normTown = typeof s.town === 'string' && s.town.length > 0 ? normalizeRegionName(s.town) : 'Giran';
            const expectedShopTown = regionalTownName(s.locX, s.locY, s.locZ);
            if (!expectedShopTown || normTown !== expectedShopTown) {
                dbShopRegionMismatch += 1;
                if (shopMismatchSamples.length < 5) {
                    shopMismatchSamples.push({ id: s.id, ownerId: s.ownerId, town: normTown, expectedTown: expectedShopTown, x: s.locX, y: s.locY });
                }
            }
            bumpMap(shopsByTown, normTown);
            if (Number(s.storeType) === 1) bumpMap(sellByTown, normTown);
            if (Number(s.storeType) === 3) bumpMap(buyByTown, normTown);
            if (normTown === 'Giran' || expectedShopTown === 'Giran') {
                giranShops.push({ kind: 'afk', id: s.id, locX: s.locX, locY: s.locY });
                if (!inGiranStallArea(s.locX, s.locY)) {
                    if (inGiranHole(s.locX, s.locY)) dbGiranInHole += 1;
                    else dbGiranOutside += 1;
                }
            }
        }

        // Open craftShop workshops in bot_life_state.
        // Geometry/region/spacing guards inspect ALL server-active craft shops
        // (open !== false, matching living_world.rs unwrap_or(true)); existence
        // counters require explicit open === true with valid non-empty entries.
        const activeShopOwners = new Set(shopsWithLines.map((s) => Number(s.ownerId)));
        const craftShops = [];
        const giranCraftStalls = [];
        const craftByTown = {};
        let giranCraftShops = 0;
        let dbCraftOutside = 0;
        let dbCraftInHole = 0;
        let dbCraftRegionMismatch = 0;
        let dbCraftInvalidJson = 0;
        for (const b of bots) {
            if (b.activity !== 'crafting' || activeShopOwners.has(Number(b.characterId))) continue;
            let stats = null;
            try {
                stats = JSON.parse(b.statsJson || '{}');
            } catch (_) {
                dbCraftInvalidJson += 1;
                continue;
            }
            const cs = stats && stats.craftShop;
            if (!cs || typeof cs !== 'object' || Array.isArray(cs) || cs.open === false) continue;
            const town = typeof cs.town === 'string' && cs.town.length > 0 ? normalizeRegionName(cs.town) : normalizeRegionName(b.currentRegion);
            const expectedCraftTown = regionalTownName(b.locX, b.locY, b.locZ);
            if (!expectedCraftTown || town !== expectedCraftTown) dbCraftRegionMismatch += 1;
            if (town === 'Giran' || expectedCraftTown === 'Giran') {
                giranCraftStalls.push({ kind: 'craft', id: b.characterId, locX: b.locX, locY: b.locY });
                if (!inGiranStallArea(b.locX, b.locY)) {
                    if (inGiranHole(b.locX, b.locY)) dbCraftInHole += 1;
                    else dbCraftOutside += 1;
                }
            }
            const entries = Array.isArray(cs.entries) ? cs.entries : [];
            const validEntries = entries.filter((e) =>
                e &&
                typeof e.recipeId === 'number' && Number.isInteger(e.recipeId) && e.recipeId > 0 &&
                typeof e.price === 'number' && Number.isSafeInteger(e.price) && e.price > 0
            );
            if (cs.open === true && validEntries.length > 0) {
                craftShops.push({ id: b.characterId, town, locX: b.locX, locY: b.locY, locZ: b.locZ, title: cs.title });
                bumpMap(craftByTown, town);
                if (town === 'Giran' || expectedCraftTown === 'Giran') {
                    giranCraftShops += 1;
                }
            }
        }

        // Combined pairwise spacing check across ALL Giran AFK shops + open craftShops
        const giranAllStalls = [...giranShops, ...giranCraftStalls];
        let dbGiranTooClose = 0;
        for (let i = 0; i < giranAllStalls.length; i += 1) {
            for (let j = i + 1; j < giranAllStalls.length; j += 1) {
                if (dist2d(giranAllStalls[i].locX, giranAllStalls[i].locY, giranAllStalls[j].locX, giranAllStalls[j].locY) < GIRAN_SPACING) {
                    dbGiranTooClose += 1;
                }
            }
        }

        // Lv 20+ traders and crafters distribution
        const lv20TradersCrafters = bots.filter((b) =>
            Number(b.level) >= 20 &&
            (b.activity === 'merchant' || b.activity === 'crafting' || activeShopOwners.has(Number(b.characterId)))
        );
        const lv20TradersByTown = {};
        let lv20TradersMainland = 0;
        let lv20TradersStarter = 0;
        let lv20TradersGiran = 0;
        let lv20TradersDionGludio = 0;
        let lv20TradersRegionMismatch = 0;
        const traderMismatchSamples = [];
        for (const b of lv20TradersCrafters) {
            const normRegion = normalizeRegionName(b.currentRegion);
            const expectedRegion = regionalTownName(b.locX, b.locY, b.locZ);
            if (!expectedRegion || normRegion !== expectedRegion) {
                lv20TradersRegionMismatch += 1;
                if (traderMismatchSamples.length < 5) {
                    traderMismatchSamples.push({ id: b.characterId, lv: b.level, region: normRegion, expectedRegion, x: b.locX, y: b.locY });
                }
            }
            bumpMap(lv20TradersByTown, expectedRegion || '(invalid)');
            if (expectedRegion && MAINLAND_MARKETS.has(expectedRegion)) lv20TradersMainland += 1;
            if (expectedRegion && STARTER_VILLAGES.has(expectedRegion)) lv20TradersStarter += 1;
            if (expectedRegion === 'Giran') lv20TradersGiran += 1;
            if (expectedRegion === 'Dion' || expectedRegion === 'Gludio') lv20TradersDionGludio += 1;
        }
        const lv20TraderMainlandShare = lv20TradersCrafters.length > 0
            ? lv20TradersMainland / lv20TradersCrafters.length
            : 0;

        // Hunters Lv 20+ and Lv 40+
        const hunters20 = bots.filter((b) => b.activity === 'hunting' && Number(b.level) >= 20);
        const hunters40 = bots.filter((b) => b.activity === 'hunting' && Number(b.level) >= 40);
        const hunters20ByRegion = {};
        const hunters40ByRegion = {};
        let hunters20Mainland = 0;
        let hunters40Mainland = 0;
        let hunters20OnStarterPixel = 0;
        let hunters20RegionMismatch = 0;
        const mismatchSamples = [];
        for (const b of hunters20) {
            const normRegion = normalizeRegionName(b.currentRegion);
            const expectedRegion = regionalTownName(b.locX, b.locY, b.locZ);
            bumpMap(hunters20ByRegion, normRegion);
            if (Number(b.level) >= 40) bumpMap(hunters40ByRegion, normRegion);
            if (expectedRegion && !STARTER_VILLAGES.has(expectedRegion)) {
                hunters20Mainland += 1;
                if (Number(b.level) >= 40) hunters40Mainland += 1;
            }
            const nearStarter = STARTER_SPAWN_CENTERS.some((sc) => dist2d(b.locX, b.locY, sc.x, sc.y) <= 2500);
            if (nearStarter) hunters20OnStarterPixel += 1;
            if (!expectedRegion || normRegion !== expectedRegion) {
                hunters20RegionMismatch += 1;
                if (mismatchSamples.length < 5) {
                    mismatchSamples.push({ id: b.characterId, lv: b.level, region: normRegion, expectedRegion, x: b.locX, y: b.locY, spotId: b.spotId });
                }
            }
        }
        const hunters20MainlandShare = hunters20.length > 0 ? hunters20Mainland / hunters20.length : 0;
        const hunters40MainlandShare = hunters40.length > 0 ? hunters40Mainland / hunters40.length : 0;

        report.db = {
            totalBots: bots.length,
            activeAfkShops: shopsWithLines.length,
            activeAfkLines: Number(totalLines),
            sellShops: sellShops.length,
            buyShops: buyShops.length,
            dbCorruptShops,
            dbDuplicateOwnerShops,
            dbOrphanShops,
            shopsByTown,
            sellByTown,
            buyByTown,
            giranShops: giranShops.length,
            dbShopRegionMismatch,
            shopMismatchSamples,
            dbGiranOutside,
            dbGiranInHole,
            dbGiranTooClose,
            openCraftShops: craftShops.length,
            craftByTown,
            giranCraftShops,
            dbCraftOutside,
            dbCraftInHole,
            dbCraftRegionMismatch,
            dbCraftInvalidJson,
            lv20TradersCrafters: lv20TradersCrafters.length,
            lv20TradersByTown,
            lv20TradersMainland,
            lv20TradersStarter,
            lv20TradersGiran,
            lv20TradersDionGludio,
            lv20TradersRegionMismatch,
            traderMismatchSamples,
            lv20TraderMainlandShare: Number(lv20TraderMainlandShare.toFixed(3)),
            hunters20: hunters20.length,
            hunters40: hunters40.length,
            hunters20ByRegion,
            hunters40ByRegion,
            hunters20Mainland,
            hunters20MainlandShare: Number(hunters20MainlandShare.toFixed(3)),
            hunters40Mainland,
            hunters40MainlandShare: Number(hunters40MainlandShare.toFixed(3)),
            hunters20OnStarterPixel,
            hunters20RegionMismatch,
            mismatchSamples,
        };

        if (bots.length < 40) report.failures.push(`too few naturally spawned bots: ${bots.length}`);
        if (dbCorruptShops > 0) report.failures.push(`${dbCorruptShops} corrupt active afk_trade_shops (revision<=0 or escrowAdena<0)`);
        if (dbDuplicateOwnerShops > 0) report.failures.push(`${dbDuplicateOwnerShops} duplicate active afk_trade_shops for the same ownerId`);
        if (dbOrphanShops > 0) report.failures.push(`${dbOrphanShops} orphaned active afk_trade_shops missing from bot_life_state`);
        if (shopsWithLines.length === 0) report.failures.push('0 active afk_trade_shops with positive afk_trade_lines');
        if (sellShops.length === 0) report.failures.push('0 active sell afk_trade_shops (storeType=1) with lines');
        if (buyShops.length === 0) report.failures.push('0 active buy afk_trade_shops (storeType=3) with lines');
        if (giranShops.length === 0) report.failures.push('0 active afk_trade_shops in Giran');
        if (dbShopRegionMismatch > 0) {
            report.failures.push(`${dbShopRegionMismatch} active afk_trade_shops have town != regional_town(locX, locY, locZ): ${JSON.stringify(shopMismatchSamples)}`);
        }
        if (dbGiranOutside > 0) report.failures.push(`${dbGiranOutside} Giran afk_trade_shops outside stall area`);
        if (dbGiranInHole > 0) report.failures.push(`${dbGiranInHole} Giran afk_trade_shops inside GIRAN_HOLE + clearance`);
        if (dbGiranTooClose > 0) report.failures.push(`${dbGiranTooClose} Giran shop/craft pairs closer than SPACING=${GIRAN_SPACING}`);
        if ((shopsByTown.Dion || 0) + (shopsByTown.Gludio || 0) === 0) {
            report.failures.push('0 active afk_trade_shops in D-grade markets (Dion/Gludio)');
        }

        if (dbCraftInvalidJson > 0) report.failures.push(`${dbCraftInvalidJson} crafting bot(s) have unparseable statsJson`);
        if (craftShops.length === 0) report.failures.push('0 open craftShop workshops in bot_life_state');
        if (giranCraftShops === 0) report.failures.push('0 open craftShop workshops in Giran');
        if (dbCraftRegionMismatch > 0) report.failures.push(`${dbCraftRegionMismatch} open craftShop workshops have town != regional_town(locX, locY, locZ)`);
        if (dbCraftOutside > 0) report.failures.push(`${dbCraftOutside} Giran craftShop workshops outside stall area`);
        if (dbCraftInHole > 0) report.failures.push(`${dbCraftInHole} Giran craftShop workshops inside GIRAN_HOLE + clearance`);

        if (lv20TradersCrafters.length === 0) {
            report.failures.push('0 Lv 20+ traders or crafters');
        } else {
            if (lv20TradersRegionMismatch > 0) {
                report.failures.push(`${lv20TradersRegionMismatch} Lv 20+ trader/crafter(s) have currentRegion != regional_town(locX, locY, locZ): ${JSON.stringify(traderMismatchSamples)}`);
            }
            if (lv20TraderMainlandShare < 0.9) {
                report.failures.push(`Lv 20+ traders/crafters mainland share too low: ${(lv20TraderMainlandShare * 100).toFixed(1)}% (${lv20TradersMainland}/${lv20TradersCrafters.length}, starter=${lv20TradersStarter})`);
            }
            if (lv20TradersGiran === 0) report.failures.push('0 Lv 20+ traders/crafters in Giran');
            if (lv20TradersDionGludio === 0) report.failures.push('0 Lv 20+ traders/crafters in Dion/Gludio');
        }

        if (hunters20.length < 20) {
            report.failures.push(`too few Lv 20+ hunters after warmup: ${hunters20.length} (expected >= 20)`);
        }
        if (hunters40.length === 0) {
            report.failures.push('0 Lv 40+ hunters after warmup');
        } else if (hunters40MainlandShare < 0.9) {
            report.failures.push(`Lv 40+ hunters mainland share too low: ${(hunters40MainlandShare * 100).toFixed(1)}% (${hunters40Mainland}/${hunters40.length})`);
        }
        if (hunters20.length > 0 && hunters20MainlandShare < 0.8) {
            report.failures.push(`Lv 20+ hunters mainland share too low: ${(hunters20MainlandShare * 100).toFixed(1)}% (${hunters20Mainland}/${hunters20.length}, onStarterPixel=${hunters20OnStarterPixel})`);
        }
        if (hunters20RegionMismatch > 0) {
            report.failures.push(`${hunters20RegionMismatch} Lv 20+ hunter(s) have currentRegion != regional_town(locX, locY, locZ): ${JSON.stringify(mismatchSamples)}`);
        }
    } finally {
        db.close();
    }
}

async function waitForWarmup(proc, dbPath, warmupSec, targetBots, logs) {
    const deadline = Date.now() + warmupSec * 1000;
    const minWait = Date.now() + Math.min(8, warmupSec) * 1000;
    while (Date.now() < deadline) {
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error(`warmup server exited early (code=${proc.exitCode}, signal=${proc.signalCode}); tail: ${logs.text.slice(-1200)}`);
        }
        await sleep(1000);
        if (Date.now() < minWait) continue;
        if (!fs.existsSync(dbPath)) continue;
        try {
            const probe = { db: {}, failures: [] };
            auditDatabase(dbPath, probe);
            if (
                probe.db.totalBots >= Math.min(targetBots, 120) &&
                probe.db.hunters40 >= 5 &&
                probe.db.sellShops >= 2 &&
                probe.failures.length === 0 &&
                Date.now() >= minWait + 2000
            ) {
                return;
            }
        } catch (_) { /* DB not yet initialized or busy */ }
    }
}

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    if (!fs.existsSync(opts.binary)) {
        throw new Error('Server binary not found: ' + opts.binary);
    }

    const hasL2jFiles = (dir) => {
        if (!dir || !fs.existsSync(dir)) return false;
        try {
            return fs.readdirSync(dir, { withFileTypes: true }).some((ent) => {
                const m = /^(\d{1,2})_(\d{1,2})\.l2j$/.exec(ent.name);
                if (!m || Number(m[1]) > 40 || Number(m[2]) > 40) return false;
                if (ent.isFile()) return true;
                try {
                    return ent.isSymbolicLink() && fs.statSync(path.join(dir, ent.name)).isFile();
                } catch (_) {
                    return false;
                }
            });
        } catch (_) {
            return false;
        }
    };
    const dataGeoDir = path.join(opts.dataDir, 'Geodata');
    const envGeoDir = process.env.L2NODE_GEODATA_DIR || '';
    const resolvedGeoDir = opts.mode === 'geodata'
        ? (hasL2jFiles(dataGeoDir) ? dataGeoDir : (hasL2jFiles(envGeoDir) ? envGeoDir : dataGeoDir))
        : null;
    if (opts.mode === 'geodata' && !hasL2jFiles(resolvedGeoDir)) {
        throw new Error('Geodata dir missing or contains no <rx>_<ry>.l2j files for --mode geodata: ' + resolvedGeoDir);
    }

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-fresh-world-'));
    const paths = {
        iniPath: path.join(tmpDir, 'local.ini'),
        dbPath: path.join(tmpDir, 'fresh.sqlite'),
        readyFile: path.join(tmpDir, 'ready.json'),
        emptyGeoDir: path.join(tmpDir, 'empty-geodata'),
    };
    fs.mkdirSync(paths.emptyGeoDir, { recursive: true });
    fs.writeFileSync(paths.iniPath, buildIni(paths.dbPath, opts.bots), 'utf8');
    const geoDir = opts.mode === 'geodata' ? resolvedGeoDir : paths.emptyGeoDir;

    const logs = { text: '' };
    const report = { mode: opts.mode, geodataDir: geoDir, db: {}, tcp: {}, failures: [] };

    try {
        // Phase 1: completely unseeded warmup at 100x world clock.
        let proc = spawnServer(opts, paths, logs, geoDir, 100);
        try {
            await waitForReady(proc, paths.readyFile, logs);
            await waitForWarmup(proc, paths.dbPath, opts.warmupSec, opts.bots, logs);
        } finally {
            await stopServer(proc, report, 'warmup-server');
        }

        // Phase 1b: read-only SQLite audit of the naturally grown fresh world.
        auditDatabase(paths.dbPath, report);

        // Phase 2: restart on the SAME naturally grown DB at 1.0x real time and
        // inspect Giran Plaza as a live TCP human observer (headless_1).
        fs.rmSync(paths.readyFile, { force: true });
        proc = spawnServer(opts, paths, logs, geoDir, 1);
        let setupClient = null;
        try {
            const ready = await waitForReady(proc, paths.readyFile, logs);
            setupClient = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: 10000 });
            await setupClient.connect(10000);
            await setupClient.authenticate({ account: ACCOUNT, timeoutMs: 10000 });
            await setupClient.createChar({ name: CHAR_NAME, race: 0, sex: 0, classId: 0, timeoutMs: 10000 });
            await setupClient.logoutAndClose().catch(() => setupClient.close());
        } finally {
            if (setupClient) { try { setupClient.close(); } catch (_) { /* ignore */ } }
            await stopServer(proc, report, 'setup-server');
        }

        // Position ONLY the human observer camera (headless_1) at Giran Plaza.
        const obsDb = new DatabaseSync(paths.dbPath);
        try {
            obsDb.exec('PRAGMA busy_timeout = 5000;');
            const res = obsDb.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE username = ?')
                .run(GIRAN_OBSERVER.x, GIRAN_OBSERVER.y, GIRAN_OBSERVER.z, ACCOUNT);
            if (res.changes !== 1) {
                throw new Error(`expected 1 observer row updated for ${ACCOUNT}, got ${res.changes}`);
            }
        } finally {
            obsDb.close();
        }

        fs.rmSync(paths.readyFile, { force: true });
        proc = spawnServer(opts, paths, logs, geoDir, 1);
        let client = null;
        try {
            const ready = await waitForReady(proc, paths.readyFile, logs);
            client = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: 10000 });
            await client.connect(10000);
            const startSeq = client.seq || 0;
            await client.login({ account: ACCOUNT, slot: 0, waitItems: true, timeoutMs: 10000 });
            await sleep(opts.observeMs);

            const allPackets = client.receivedAfter(startSeq);
            const ringEvicted = allPackets.length > 0 && allPackets[0].seq > startSeq + 1;
            if (ringEvicted) {
                report.failures.push(`TcpPlayerClient ring buffer evicted packets between seq ${startSeq + 1} and ${allPackets[0].seq}`);
            }
            const charsById = new Map();
            const seenCharsById = new Map();
            const sellMsgs = new Map();
            const buyMsgs = new Map();
            const recipeMsgs = new Map();
            const movesByActor = new Map();
            const clearStoreMsgs = (objectId) => {
                sellMsgs.delete(objectId);
                buyMsgs.delete(objectId);
                recipeMsgs.delete(objectId);
            };
            const applyStoreMsg = (targetMap, opHex, msg) => {
                if (!msg) {
                    report.failures.push(`malformed/unterminated store message packet (opcode ${opHex})`);
                    return;
                }
                if (msg.msg.trim().length > 0) {
                    targetMap.set(msg.objectId, msg.msg);
                } else {
                    targetMap.delete(msg.objectId);
                }
            };
            for (const entry of allPackets) {
                const body = entry.body || entry.raw || entry;
                if (!Buffer.isBuffer(body) || body.length < 1) continue;
                const op = body[0];
                if (op === 0x03) {
                    const c = parseCharInfoHeader(body);
                    if (c && c.objectId) {
                        const pst = parseCharInfoPrivateStoreType(body);
                        c.privateStoreType = pst;
                        charsById.set(c.objectId, c);
                        seenCharsById.set(c.objectId, c);
                        if (pst === 0) clearStoreMsgs(c.objectId);
                        else if (pst === 1) { buyMsgs.delete(c.objectId); recipeMsgs.delete(c.objectId); }
                        else if (pst === 3) { sellMsgs.delete(c.objectId); recipeMsgs.delete(c.objectId); }
                        else if (pst === 5) { sellMsgs.delete(c.objectId); buyMsgs.delete(c.objectId); }
                    }
                } else if (op === 0x12 && body.length >= 5) {
                    const objectId = body.readUInt32LE(1);
                    charsById.delete(objectId);
                    clearStoreMsgs(objectId);
                } else if (op === 0x9c) {
                    applyStoreMsg(sellMsgs, '0x9c', parseStoreMsg(body, 0x9c));
                } else if (op === 0xb9) {
                    applyStoreMsg(buyMsgs, '0xb9', parseStoreMsg(body, 0xb9));
                } else if (op === 0xdb) {
                    applyStoreMsg(recipeMsgs, '0xdb', parseStoreMsg(body, 0xdb));
                } else if (op === 0x01) {
                    const mv = parseMoveToLocation(body);
                    if (mv) {
                        const arr = movesByActor.get(mv.objectId) || [];
                        arr.push(mv);
                        movesByActor.set(mv.objectId, arr);
                    }
                }
            }

            const shopCoords = [];
            const sellCandidates = [];
            const buyCandidates = [];
            let visibleSellShops = 0;
            let visibleBuyShops = 0;
            let visibleCraftShops = 0;
            let outsideCount = 0;
            let inHoleCount = 0;
            for (const [objId, ch] of charsById.entries()) {
                const isSell = sellMsgs.has(objId);
                const isBuy = buyMsgs.has(objId);
                const isCraft = recipeMsgs.has(objId);
                const typeCount = (isSell ? 1 : 0) + (isBuy ? 1 : 0) + (isCraft ? 1 : 0);
                if (typeCount > 1) {
                    report.failures.push(`actor ${ch.name} (${objId}) emitted conflicting store messages (sell=${isSell}, buy=${isBuy}, craft=${isCraft})`);
                }
                const msgType = isSell ? 1 : (isBuy ? 3 : (isCraft ? 5 : 0));
                if (ch.privateStoreType === null || ch.privateStoreType === undefined) {
                    report.failures.push(`actor ${ch.name} (${objId}) CharInfo privateStoreType could not be parsed`);
                } else if (msgType !== 0 && ch.privateStoreType !== msgType) {
                    report.failures.push(`actor ${ch.name} (${objId}) CharInfo privateStoreType=${ch.privateStoreType} disagrees with store msg type=${msgType}`);
                } else if ((ch.privateStoreType === 1 || ch.privateStoreType === 3 || ch.privateStoreType === 5) && msgType === 0) {
                    report.failures.push(`actor ${ch.name} (${objId}) advertised CharInfo privateStoreType=${ch.privateStoreType} with no matching store message`);
                }
                const isStoreActor = isSell || isBuy || isCraft || ch.privateStoreType === 1 || ch.privateStoreType === 3 || ch.privateStoreType === 5;
                if (!isStoreActor) continue;
                if (isSell) visibleSellShops += 1;
                if (isBuy) visibleBuyShops += 1;
                if (isCraft) visibleCraftShops += 1;
                shopCoords.push({ name: ch.name, x: ch.locX, y: ch.locY, isSell, isBuy, isCraft });
                if (!inGiranStallArea(ch.locX, ch.locY)) {
                    if (inGiranHole(ch.locX, ch.locY)) inHoleCount += 1;
                    else outsideCount += 1;
                }
                if (isSell) sellCandidates.push({ objId, ch });
                if (isBuy) buyCandidates.push({ objId, ch });
            }
            let tooClose = 0;
            for (let i = 0; i < shopCoords.length; i += 1) {
                for (let j = i + 1; j < shopCoords.length; j += 1) {
                    if (dist2d(shopCoords[i].x, shopCoords[i].y, shopCoords[j].x, shopCoords[j].y) < GIRAN_SPACING) {
                        tooClose += 1;
                    }
                }
            }

            const tryOpenStore = async (candidates, packetName, op) => {
                if (candidates.length === 0) return { ok: false, rowCount: 0 };
                const ref = client.actorLoc || { locX: GIRAN_OBSERVER.x, locY: GIRAN_OBSERVER.y };
                const sorted = [...candidates].sort((a, b) =>
                    dist2d(ref.locX, ref.locY, a.ch.locX, a.ch.locY) -
                    dist2d(ref.locX, ref.locY, b.ch.locX, b.ch.locY));
                const attempts = sorted.slice(0, 3);
                let last = { ok: false, rowCount: 0 };
                for (const chosen of attempts) {
                    await walkNear(client, { locX: chosen.ch.locX, locY: chosen.ch.locY, locZ: chosen.ch.locZ });
                    for (let attempt = 0; attempt < 2; attempt += 1) {
                        const s = client.seq;
                        client.action(chosen.objId, { locX: chosen.ch.locX, locY: chosen.ch.locY, locZ: chosen.ch.locZ });
                        try {
                            const pkt = await client.packet(packetName, {
                                sinceSeq: s,
                                timeoutMs: 2500,
                                match: (entry) => entry.body.length >= 5 && entry.body.readUInt32LE(1) === chosen.objId,
                            });
                            const parsed = parseStoreListResponse(pkt.body, op);
                            last = {
                                ok: parsed.validFrame && parsed.ownerId === chosen.objId && parsed.rowCount > 0,
                                rowCount: parsed.rowCount,
                                ownerMatch: parsed.ownerId === chosen.objId,
                                validFrame: parsed.validFrame,
                                shopName: chosen.ch.name,
                            };
                            if (last.ok) return last;
                        } catch (_) { /* retry select -> open */ }
                    }
                }
                return last;
            };

            const sellOpen = await tryOpenStore(sellCandidates, 'PrivateStoreListSell', 0x9b);
            const buyOpen = await tryOpenStore(buyCandidates, 'PrivateStoreListBuy', 0xb8);

            // Filter MoveToLocation (0x01) against all ever-seen CharInfo (0x03)
            // bot objectIds (not pruned by DeleteOb) so departed stalled/moving bots
            // are never dropped silently while ambient NPC moves stay excluded.
            const botMovesByActor = new Map();
            for (const [objId, moves] of movesByActor.entries()) {
                if (seenCharsById.has(objId)) {
                    botMovesByActor.set(objId, moves);
                }
            }
            const stalledActors = [];
            for (const [objId, moves] of botMovesByActor.entries()) {
                let stallSamples = 1;
                for (let i = 1; i < moves.length; i += 1) {
                    const prev = moves[i - 1];
                    const cur = moves[i];
                    if (dist2d(prev.fromX, prev.fromY, cur.fromX, cur.fromY) < MOVE_PROGRESS_DISTANCE) {
                        stallSamples += 1;
                    } else {
                        stallSamples = 1;
                    }
                    if (stallSamples >= MOVE_STALL_SAMPLES) {
                        stalledActors.push({ objectId: objId, name: seenCharsById.get(objId)?.name || null, samples: moves.length, x: cur.fromX, y: cur.fromY });
                        break;
                    }
                }
            }

            report.tcp = {
                visibleChars: charsById.size,
                ringEvicted,
                sellStoreMsgs: visibleSellShops,
                buyStoreMsgs: visibleBuyShops,
                recipeShopMsgs: visibleCraftShops,
                sellListOpen: sellOpen,
                buyListOpen: buyOpen,
                shopsOutsideGiranStallArea: outsideCount,
                shopsInsideGiranHole: inHoleCount,
                shopPairsTooClose: tooClose,
                movingActorsObserved: botMovesByActor.size,
                stalledActors,
            };

            if (charsById.size === 0) report.failures.push('TCP observer saw 0 CharInfo (0x03) bots on Giran Plaza');
            if (visibleSellShops === 0) report.failures.push('TCP observer saw 0 non-empty PrivateStoreMsg (sell type 1) matching visible CharInfo on Giran Plaza');
            if (visibleBuyShops === 0) report.failures.push('TCP observer saw 0 non-empty PrivateStoreBuyMsg (buy type 3) matching visible CharInfo on Giran Plaza');
            if (visibleCraftShops === 0) report.failures.push('TCP observer saw 0 non-empty RecipeShopMsg (craft type 5) matching visible CharInfo on Giran Plaza');
            if (!sellOpen.ok) report.failures.push(`failed to open natural Giran sell store (0x9b): ${JSON.stringify(sellOpen)}`);
            if (!buyOpen.ok) report.failures.push(`failed to open natural Giran buy store (0xb8): ${JSON.stringify(buyOpen)}`);
            if (outsideCount > 0) report.failures.push(`TCP: ${outsideCount} Giran shop(s) outside stall area`);
            if (inHoleCount > 0) report.failures.push(`TCP: ${inHoleCount} Giran shop(s) inside GIRAN_HOLE + clearance`);
            if (tooClose > 0) report.failures.push(`TCP: ${tooClose} Giran shop pair(s) closer than SPACING=${GIRAN_SPACING}`);
            if (botMovesByActor.size === 0) report.failures.push('TCP: 0 moving bot actors (MoveToLocation 0x01) observed on Giran Plaza');
            if (stalledActors.length > 0) report.failures.push(`TCP: ${stalledActors.length} stalled hot bot(s): ${JSON.stringify(stalledActors)}`);
        } finally {
            try { if (client) await client.logoutAndClose(); } catch (_) { client?.close(); }
            await stopServer(proc, report, 'observe-server');
        }

        if (opts.json) {
            console.log(JSON.stringify(report, null, 2));
        } else {
            console.log(
                `[live-fresh-world-settlement-oracle] mode=${opts.mode} bots=${report.db.totalBots} ` +
                `shops=${report.db.activeAfkShops} (sell=${report.db.sellShops}, buy=${report.db.buyShops}, lines=${report.db.activeAfkLines}, giran=${report.db.giranShops}) ` +
                `craft=${report.db.openCraftShops} (giran=${report.db.giranCraftShops}) ` +
                `traders20+=${report.db.lv20TradersCrafters} (mainland=${(report.db.lv20TraderMainlandShare * 100).toFixed(1)}%) ` +
                `hunters20+=${report.db.hunters20} (40+=${report.db.hunters40}, mainland=${(report.db.hunters20MainlandShare * 100).toFixed(1)}%, mismatch=${report.db.hunters20RegionMismatch}) ` +
                `tcp(chars=${report.tcp.visibleChars}, sell=${report.tcp.sellStoreMsgs}, buy=${report.tcp.buyStoreMsgs}, craft=${report.tcp.recipeShopMsgs}, movers=${report.tcp.movingActorsObserved}, stalled=${report.tcp.stalledActors?.length ?? 0})`
            );
            for (const f of report.failures) console.log('FAIL: ' + f);
            if (report.failures.length === 0) console.log('PASS: all unseeded fresh-world settlement assertions passed');
        }
        process.exitCode = report.failures.length === 0 ? 0 : 1;
    } finally {
        fs.rmSync(tmpDir, { recursive: true, force: true });
    }
}

main().catch((err) => {
    console.error('[live-fresh-world-settlement-oracle] ERROR:', err && err.stack ? err.stack : err);
    process.exit(1);
});
