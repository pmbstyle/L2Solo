#!/usr/bin/env node
'use strict';

/**
 * live-bot-behavior-oracle.js -- Track 2 live TCP bot & trader parity oracle.
 *
 *   node scripts/live-bot-behavior-oracle.js [--binary <path>] [--data-dir <path>]
 *        [--mode geodata|no-geodata] [--observe-ms <ms>] [--json]
 *
 * Boots an isolated l2-server on ephemeral ports with a temp SQLite database,
 * seeds representative afk_trade_shops (sell type 1 + buy type 3 across all 4
 * quadrants of Giran plaza, negative-control shops inside GIRAN_HOLE / outside
 * GIRAN_BOUNDARY, Dion & Talking Island multi-town shops), a seated crafting
 * workshop (type 5), and a moving bot (positive control), then checks:
 *   1. Giran CharInfo + PrivateStoreMsg (0x9c) + PrivateStoreBuyMsg (0xb9) +
 *      RecipeShopMsg (0xdb), matching storeType & title, 4-quadrant coverage,
 *      margin=60 stall area, SPACING=40, and 0 shops in hole / outside boundary.
 *   2. Real private-store interaction (click shop -> receive item list 0x9b/0xb8).
 *   3. Multi-town observer visit to Dion and Talking Island verifying their shops.
 *   4. MoveToLocation (0x01) positive control (movers > 0) and stall/oscillation
 *      detection across MOVE_STALL_SAMPLES=3.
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
const GIRAN_MID_X = (GIRAN_BOUNDARY.minX + GIRAN_BOUNDARY.maxX) / 2;
const GIRAN_MID_Y = (GIRAN_BOUNDARY.minY + GIRAN_BOUNDARY.maxY) / 2;
const GIRAN_OBSERVER = { x: 81920, y: 148000, z: -3466 };

// MoveTo.js parity constants
const MOVE_PROGRESS_DISTANCE = 8;
const MOVE_STALL_SAMPLES = 3;

const SEEDED_GIRAN_SHOPS = [
    { seq: 1, name: 'OracleShop1', storeType: 1, title: 'OracleSellSW', x: 81200, y: 147900, z: -3466, q: 0 },
    { seq: 2, name: 'OracleShop2', storeType: 3, title: 'OracleBuyNW', x: 81200, y: 149200, z: -3466, q: 1 },
    { seq: 3, name: 'OracleShop3', storeType: 3, title: 'OracleBuySE', x: 82600, y: 147900, z: -3466, q: 2 },
    { seq: 4, name: 'OracleShop4', storeType: 1, title: 'OracleSellNE', x: 82600, y: 149200, z: -3466, q: 3 },
];

// Negative controls: bot shops seeded inside GIRAN_HOLE and outside GIRAN_BOUNDARY
// must be relocated by giranShopDistributionV1 into valid stall slots (never left invalid).
const SEEDED_INVALID_GIRAN_SHOPS = [
    { seq: 7, name: 'OracleHoleBad', storeType: 1, title: 'OracleHole', x: 81920, y: 148600, z: -3466 },
    { seq: 8, name: 'OracleOutBad', storeType: 1, title: 'OracleOut', x: 83400, y: 147900, z: -3466 },
];

const SEEDED_OTHER_TOWNS = [
    { seq: 5, name: 'OracleShop5', town: 'Dion', storeType: 1, title: 'OracleDionSell', x: 16800, y: 144700, z: -2900 },
    { seq: 6, name: 'OracleShop6', town: 'Talking Island', storeType: 3, title: 'OracleTIBuy', x: -84600, y: 244300, z: -3730 },
];

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: path.join(REPO_ROOT, 'data'),
        mode: 'no-geodata',
        observeMs: 7000,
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
        else if (arg === '--observe-ms') {
            const v = Number(next());
            if (!Number.isFinite(v) || v < 0) throw new Error('Invalid --observe-ms: ' + v);
            opts.observeMs = v;
        }
        else if (arg === '--json') opts.json = true;
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node scripts/live-bot-behavior-oracle.js [--binary <path>] [--data-dir <path>] [--mode geodata|no-geodata] [--observe-ms <ms>] [--json]');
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

function inGiranStallArea(x, y) {
    const m = GIRAN_MARGIN;
    return x >= GIRAN_BOUNDARY.minX + m && x <= GIRAN_BOUNDARY.maxX - m &&
        y >= GIRAN_BOUNDARY.minY + m && y <= GIRAN_BOUNDARY.maxY - m &&
        !inGiranHole(x, y);
}

function inGiranBounds(x, y) {
    return x >= GIRAN_BOUNDARY.minX && x <= GIRAN_BOUNDARY.maxX &&
        y >= GIRAN_BOUNDARY.minY && y <= GIRAN_BOUNDARY.maxY;
}

function inGiranHole(x, y) {
    const c = GIRAN_HOLE.clearance;
    return x >= GIRAN_HOLE.minX - c && x <= GIRAN_HOLE.maxX + c &&
        y >= GIRAN_HOLE.minY - c && y <= GIRAN_HOLE.maxY + c;
}

function quadrantOf(x, y) {
    return (x >= GIRAN_MID_X ? 2 : 0) | (y >= GIRAN_MID_Y ? 1 : 0);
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
        } catch (_) { /* server rejected or didn't echo; keep last confirmed actorLoc */ }
        await sleep(Math.min(6000, Math.max(250, Math.ceil((hopDist / 115) * 1000) + 250)));
        if (confirmed) {
            cur = { locX: confirmed.toX, locY: confirmed.toY, locZ: confirmed.toZ };
            client.actorLoc = { ...cur };
        } else {
            break;
        }
    }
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

async function walkNear(client, target) {
    const cur = client.actorLoc || { locX: target.locX, locY: target.locY, locZ: target.locZ };
    const d = dist2d(cur.locX, cur.locY, target.locX, target.locY);
    if (d <= 100) return;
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

function buildIni(dbPath) {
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
        'maxBots = 24',
        'starterBotsPerRace = 2',
        '[ClanSimulation]',
        'enabled = false',
        '[Sieges]',
        'enabled = false',
        '[ClanWars]',
        'enabled = false',
        '[SevenSigns]',
        'enabled = false',
        '[General]',
        'maxLevel = 78',
        'progressionPreset = x1',
        '',
    ].join('\n');
}

function spawnServer(opts, paths, logs, geoDir) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof', '--data-dir', opts.dataDir];
    const env = {
        ...process.env,
        L2NODE_CONFIG_FILE: paths.iniPath,
        L2NODE_SHARED_CONFIG_FILE: '',
        L2NODE_GEODATA_DIR: geoDir,
    };
    const proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
    proc.stdin?.on('error', () => {});
    proc.stdout.on('data', (c) => { logs.text += c.toString(); });
    proc.stderr.on('data', (c) => { logs.text += c.toString(); });
    return proc;
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 30000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited early (code=' + proc.exitCode + '); tail: ' + logs.text.slice(-1200));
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

async function stopServer(proc) {
    if (!proc || proc.exitCode !== null || proc.signalCode !== null) return;
    const exited = new Promise((resolve) => proc.once('exit', resolve));
    try { proc.stdin?.end(); } catch (_) { /* ignore */ }
    const timer = setTimeout(() => { try { proc.kill('SIGKILL'); } catch (_) { /* ignore */ } }, 6000);
    await exited;
    clearTimeout(timer);
}

function parseStoreMsg(body) {
    if (!body || body.length < 7) return null;
    const objectId = body.readUInt32LE(1);
    let end = 5;
    while (end + 1 < body.length && !(body[end] === 0 && body[end + 1] === 0)) end += 2;
    const msg = body.subarray(5, end).toString('utf16le');
    return { objectId, msg };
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

function seedAfkShopsAndBots(dbPath) {
    const db = new DatabaseSync(dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000;');
        const now = Date.now();
        const insertAccount = db.prepare(`
            INSERT OR IGNORE INTO accounts (username, password)
            VALUES (?, 'oracle-disabled')
        `);
        const insertChar = db.prepare(`
            INSERT INTO characters (username, name, level, classId, race, sex, face, hair, hairColor, locX, locY, locZ, hp, maxHp, mp, maxMp, exp, sp)
            VALUES (?, ?, 40, 56, 4, 0, 0, 0, 0, ?, ?, ?, 900, 900, 400, 400, 4000000, 100000)
        `);
        const insertLife = db.prepare(`
            INSERT INTO bot_life_state (characterId, accountName, characterName, level, exp, sp, adena, homeRegion, currentRegion, spotId, activity, phase, locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt)
            VALUES (?, ?, ?, 40, 4000000, 100000, 500000, 'dwarf', ?, ?, 'resting', 'cold', ?, ?, ?, 900, 900, 400, 400, '{}', ?)
        `);
        const insertShop = db.prepare(`
            INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
            VALUES (?, ?, 'active', ?, ?, ?, ?, ?, 0, '{}', 0, 100000, 1, ?, ?, 'shop', 0)
        `);
        const insertLine = db.prepare(`
            INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
            VALUES (?, 1864, 'Stem', 10, 10, 100, 0, 0, 1, ?, ?)
        `);

        const allShops = [
            ...SEEDED_GIRAN_SHOPS.map((s) => ({ ...s, town: 'Giran' })),
            ...SEEDED_INVALID_GIRAN_SHOPS.map((s) => ({ ...s, town: 'Giran' })),
            ...SEEDED_OTHER_TOWNS,
        ];
        for (const s of allShops) {
            const acc = 'bot_o_' + s.seq;
            insertAccount.run(acc);
            const charRes = insertChar.run(acc, s.name, s.x, s.y, s.z);
            const charId = Number(charRes.lastInsertRowid);
            insertLife.run(charId, acc, s.name, s.town, 'oracle_shop_' + s.seq, s.x, s.y, s.z, now);
            const shopRes = insertShop.run(charId, s.storeType, s.title, s.town, s.x, s.y, s.z, now, now);
            insertLine.run(Number(shopRes.lastInsertRowid), now, now);
        }

        // Seed 1 seated crafting workshop bot in Giran to verify RecipeShopMsg (0xdb).
        const craftAcc = 'bot_o_c1';
        insertAccount.run(craftAcc);
        const craftRes = insertChar.run(craftAcc, 'OracleCraft1', GIRAN_OBSERVER.x - 100, GIRAN_OBSERVER.y + 80, GIRAN_OBSERVER.z);
        const craftId = Number(craftRes.lastInsertRowid);
        db.prepare(`
            INSERT INTO bot_life_state (characterId, accountName, characterName, level, exp, sp, adena, homeRegion, currentRegion, spotId, activity, phase, locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt)
            VALUES (?, ?, 'OracleCraft1', 40, 4000000, 100000, 50000, 'dwarf', 'Giran', 'giran_craft_oracle', 'crafting', 'cold', ?, ?, ?, 900, 900, 400, 400, ?, ?)
        `).run(craftId, craftAcc, GIRAN_OBSERVER.x - 100, GIRAN_OBSERVER.y + 80, GIRAN_OBSERVER.z, JSON.stringify({ craftShop: { town: 'Giran', open: true, title: 'OracleCraft' } }), now);

        // Seed 1 moving hot bot in Giran as a positive control for movement observation.
        const moverAcc = 'bot_o_m1';
        insertAccount.run(moverAcc);
        const moverRes = insertChar.run(moverAcc, 'OracleMover1', GIRAN_OBSERVER.x + 80, GIRAN_OBSERVER.y, GIRAN_OBSERVER.z);
        const moverId = Number(moverRes.lastInsertRowid);
        db.prepare(`
            INSERT INTO bot_life_state (characterId, accountName, characterName, level, exp, sp, adena, homeRegion, currentRegion, spotId, activity, phase, locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt)
            VALUES (?, ?, 'OracleMover1', 40, 4000000, 100000, 50000, 'human', 'Giran', 'giran_mover', 'hunting', 'cold', ?, ?, ?, 900, 900, 400, 400, '{}', ?)
        `).run(moverId, moverAcc, GIRAN_OBSERVER.x + 80, GIRAN_OBSERVER.y, GIRAN_OBSERVER.z, now);
    } finally {
        db.close();
    }
}

async function observeAt(opts, paths, logs, geoDir, loc, observeMs) {
    const db = new DatabaseSync(paths.dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000;');
        db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE name = ?')
            .run(loc.x, loc.y, loc.z, CHAR_NAME);
    } finally {
        db.close();
    }
    fs.rmSync(paths.readyFile, { force: true });
    const proc = spawnServer(opts, paths, logs, geoDir);
    let client = null;
    try {
        const ready = await waitForReady(proc, paths.readyFile, logs);
        client = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: 10000 });
        await client.connect(10000);
        const startSeq = client.seq || 0;
        await client.login({ account: ACCOUNT, slot: 0, waitItems: true, timeoutMs: 10000 });
        await sleep(observeMs);

        const allPackets = client.receivedAfter(startSeq);
        const charsById = new Map();
        const sellMsgs = new Map();
        const buyMsgs = new Map();
        const recipeMsgs = new Map();
        const movesByActor = new Map();
        for (const entry of allPackets) {
            const body = entry.body || entry.raw || entry;
            if (!Buffer.isBuffer(body) || body.length < 1) continue;
            const op = body[0];
            if (op === 0x03) {
                const c = parseCharInfoHeader(body);
                if (c && c.objectId) charsById.set(c.objectId, c);
            } else if (op === 0x9c) {
                const m = parseStoreMsg(body);
                if (m) sellMsgs.set(m.objectId, m.msg);
            } else if (op === 0xb9) {
                const m = parseStoreMsg(body);
                if (m) buyMsgs.set(m.objectId, m.msg);
            } else if (op === 0xdb) {
                const m = parseStoreMsg(body);
                if (m) recipeMsgs.set(m.objectId, m.msg);
            } else if (op === 0x01) {
                const mv = parseMoveToLocation(body);
                if (mv) {
                    const arr = movesByActor.get(mv.objectId) || [];
                    arr.push(mv);
                    movesByActor.set(mv.objectId, arr);
                }
            }
        }
        return { client, proc, charsById, sellMsgs, buyMsgs, recipeMsgs, movesByActor };
    } catch (err) {
        try { if (client) await client.close(); } catch (_) { /* ignore */ }
        await stopServer(proc);
        throw err;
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
            return fs.readdirSync(dir).some((f) => {
                const m = /^(\d{1,2})_(\d{1,2})\.l2j$/.exec(f);
                return m && Number(m[1]) <= 40 && Number(m[2]) <= 40;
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

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-track2-live-'));
    const paths = {
        iniPath: path.join(tmpDir, 'local.ini'),
        dbPath: path.join(tmpDir, 'oracle.sqlite'),
        readyFile: path.join(tmpDir, 'ready.json'),
        emptyGeoDir: path.join(tmpDir, 'empty-geodata'),
    };
    fs.mkdirSync(paths.emptyGeoDir, { recursive: true });
    fs.writeFileSync(paths.iniPath, buildIni(paths.dbPath), 'utf8');
    const geoDir = opts.mode === 'geodata' ? resolvedGeoDir : paths.emptyGeoDir;

    const logs = { text: '' };
    const report = { mode: opts.mode, geodataDir: geoDir, checks: {}, failures: [] };

    try {
        // Phase 1: bootstrap SQLite schema, stop, and seed test entities.
        let proc = spawnServer(opts, paths, logs, geoDir);
        try {
            await waitForReady(proc, paths.readyFile, logs);
        } finally {
            await stopServer(proc);
        }
        seedAfkShopsAndBots(paths.dbPath);

        // Phase 2: create observer character via real TCP handshake.
        fs.rmSync(paths.readyFile, { force: true });
        proc = spawnServer(opts, paths, logs, geoDir);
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
            await stopServer(proc);
        }

        // Phase 3: observe Giran plaza (shops, store msgs, interaction, movement).
        const giran = await observeAt(opts, paths, logs, geoDir, GIRAN_OBSERVER, opts.observeMs);
        try {
            const { client, charsById, sellMsgs, buyMsgs, recipeMsgs, movesByActor } = giran;
            const visibleChars = Array.from(charsById.values());
            report.checks.visibleChars = visibleChars.length;
            if (visibleChars.length === 0) {
                report.failures.push('positive control failed: observer saw 0 CharInfo packets in Giran');
            }

            const quadrantsSeen = new Set();
            const shopCoords = [];
            let outsideCount = 0;
            let inHoleCount = 0;
            let sellListInteractive = false;
            let buyListInteractive = false;

            const seenShopNames = new Map();
            const sellCandidates = [];
            const buyCandidates = [];
            const allExpectedGiran = [...SEEDED_GIRAN_SHOPS, ...SEEDED_INVALID_GIRAN_SHOPS];
            for (const [objId, ch] of charsById.entries()) {
                const isSell = sellMsgs.has(objId);
                const isBuy = buyMsgs.has(objId);
                if (isSell && isBuy) {
                    report.failures.push(`actor ${ch.name} (${objId}) broadcast BOTH sell (0x9c) and buy (0xb9) store messages`);
                }
                if (!isSell && !isBuy) continue;
                seenShopNames.set(ch.name, { objId, x: ch.locX, y: ch.locY, isSell, isBuy });
                shopCoords.push({ name: ch.name, x: ch.locX, y: ch.locY, isSell, isBuy });
                if (!inGiranStallArea(ch.locX, ch.locY)) {
                    if (inGiranHole(ch.locX, ch.locY)) inHoleCount += 1;
                    else outsideCount += 1;
                }
                if (inGiranBounds(ch.locX, ch.locY)) {
                    quadrantsSeen.add(quadrantOf(ch.locX, ch.locY));
                }
                const spec = allExpectedGiran.find((s) => s.name === ch.name);
                if (spec) {
                    const actualType = isSell ? 1 : 3;
                    const actualMsg = isSell ? sellMsgs.get(objId) : buyMsgs.get(objId);
                    if (actualType !== spec.storeType || actualMsg !== spec.title) {
                        report.failures.push(`shop ${spec.name} mismatch: expected type=${spec.storeType} title=${spec.title}, got type=${actualType} title=${actualMsg}`);
                    }
                }
                if (isSell) sellCandidates.push({ objId, ch });
                if (isBuy) buyCandidates.push({ objId, ch });
            }

            // Explicitly assert every seeded Giran shop and negative control appeared
            // (prevents vacuous PASS if an invalid shop failed to spawn or broadcast).
            for (const spec of SEEDED_GIRAN_SHOPS) {
                if (!seenShopNames.has(spec.name)) {
                    report.failures.push(`seeded Giran shop ${spec.name} missing from CharInfo/store broadcasts`);
                }
            }
            for (const bad of SEEDED_INVALID_GIRAN_SHOPS) {
                const seen = seenShopNames.get(bad.name);
                if (!seen) {
                    report.failures.push(`negative-control shop ${bad.name} missing (cannot verify relocation)`);
                } else {
                    if (seen.x === bad.x && seen.y === bad.y) {
                        report.failures.push(`negative-control shop ${bad.name} remained at invalid seed (${bad.x},${bad.y})`);
                    }
                    if (!inGiranStallArea(seen.x, seen.y)) {
                        report.failures.push(`negative-control shop ${bad.name} relocated to invalid (${seen.x},${seen.y})`);
                    }
                }
            }
            // Verify seeded crafting workshop OracleCraft1 specifically advertised title 'OracleCraft'.
            const craftEntry = Array.from(charsById.entries()).find(([, c]) => c.name === 'OracleCraft1');
            if (!craftEntry || recipeMsgs.get(craftEntry[0]) !== 'OracleCraft') {
                report.failures.push('seeded crafting workshop OracleCraft1 missing or wrong RecipeShopMsg title');
            }

            // Pick the nearest sell shop and buy shop to the observer, walking
            // around GIRAN_HOLE if needed so strict interact range stays untouched.
            const tryOpenStore = async (candidates, packetName) => {
                if (candidates.length === 0) return false;
                const ref = client.actorLoc || { locX: GIRAN_OBSERVER.x, locY: GIRAN_OBSERVER.y };
                const sorted = [...candidates].sort((a, b) =>
                    dist2d(ref.locX, ref.locY, a.ch.locX, a.ch.locY) -
                    dist2d(ref.locX, ref.locY, b.ch.locX, b.ch.locY));
                const chosen = sorted[0];
                await walkNear(client, { locX: chosen.ch.locX, locY: chosen.ch.locY, locZ: chosen.ch.locZ });
                for (let attempt = 0; attempt < 2; attempt += 1) {
                    const s = client.seq;
                    client.action(chosen.objId, { locX: chosen.ch.locX, locY: chosen.ch.locY, locZ: chosen.ch.locZ });
                    try {
                        await client.packet(packetName, { sinceSeq: s, timeoutMs: 2500 });
                        return true;
                    } catch (_) { /* retry select -> open */ }
                }
                return false;
            };
            sellListInteractive = await tryOpenStore(sellCandidates, 'PrivateStoreListSell');
            buyListInteractive = await tryOpenStore(buyCandidates, 'PrivateStoreListBuy');

            let tooClose = 0;
            for (let i = 0; i < shopCoords.length; i += 1) {
                for (let j = i + 1; j < shopCoords.length; j += 1) {
                    if (dist2d(shopCoords[i].x, shopCoords[i].y, shopCoords[j].x, shopCoords[j].y) < GIRAN_SPACING) {
                        tooClose += 1;
                    }
                }
            }

            report.checks.sellStoreMsgs = sellMsgs.size;
            report.checks.buyStoreMsgs = buyMsgs.size;
            report.checks.recipeShopMsgs = recipeMsgs.size;
            report.checks.sellListInteractive = sellListInteractive;
            report.checks.buyListInteractive = buyListInteractive;
            report.checks.quadrantsCovered = Array.from(quadrantsSeen).sort();
            report.checks.shopsOutsideGiranStallArea = outsideCount;
            report.checks.shopsInsideGiranHole = inHoleCount;
            report.checks.shopPairsTooClose = tooClose;

            if (sellMsgs.size === 0) report.failures.push('no PrivateStoreMsg (sell type 1) observed in Giran');
            if (buyMsgs.size === 0) report.failures.push('no PrivateStoreBuyMsg (buy type 3) observed in Giran');
            if (recipeMsgs.size === 0) report.failures.push('no RecipeShopMsg (craft type 5) observed in Giran');
            if (!sellListInteractive) report.failures.push('could not open PrivateStoreListSell (0x9b) on Giran sell shop');
            if (!buyListInteractive) report.failures.push('could not open PrivateStoreListBuy (0xb8) on Giran buy shop');
            if (quadrantsSeen.size < 4) {
                report.failures.push('Giran trader quadrants incomplete: saw ' + JSON.stringify(Array.from(quadrantsSeen).sort()) + ' (expected [0,1,2,3])');
            }
            if (outsideCount > 0) report.failures.push(outsideCount + ' Giran shops outside stall area (boundary + margin=60)');
            if (inHoleCount > 0) report.failures.push(inHoleCount + ' Giran shops inside GIRAN_HOLES + clearance');
            if (tooClose > 0) report.failures.push(tooClose + ' Giran shop pairs closer than SPACING=' + GIRAN_SPACING);

            // Check bot-only movement (ignore ambient NPC MoveToLocation packets).
            const botMovesByActor = new Map();
            for (const [objId, moves] of movesByActor.entries()) {
                if (charsById.has(objId)) {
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
                        stalledActors.push({ objectId: objId, name: charsById.get(objId)?.name || null, samples: moves.length, x: cur.fromX, y: cur.fromY });
                        break;
                    }
                }
            }
            const moverEntry = Array.from(charsById.entries()).find(([, c]) => c.name === 'OracleMover1');
            const moverMoved = Boolean(moverEntry && botMovesByActor.has(moverEntry[0]));
            report.checks.movingActorsObserved = botMovesByActor.size;
            report.checks.oracleMoverMoved = moverMoved;
            report.checks.stalledActors = stalledActors;
            if (!moverMoved) {
                report.failures.push('positive control failed: seeded hot bot OracleMover1 emitted 0 MoveToLocation (0x01) packets in Giran');
            }
            if (botMovesByActor.size === 0) {
                report.failures.push('positive control failed: expected >=1 moving bot actor (MoveToLocation 0x01) in Giran');
            }
            if (stalledActors.length > 0) {
                report.failures.push('detected ' + stalledActors.length + ' stalled hot bot actor(s): ' + JSON.stringify(stalledActors));
            }
        } finally {
            try { await giran.client.logoutAndClose(); } catch (_) { giran.client.close(); }
            await stopServer(giran.proc);
        }

        // Phase 4: multi-town checks (Dion sell shop & Talking Island buy shop).
        for (const townSpec of SEEDED_OTHER_TOWNS) {
            const obs = await observeAt(opts, paths, logs, geoDir, { x: townSpec.x + 80, y: townSpec.y, z: townSpec.z }, 2500);
            try {
                const found = Array.from(obs.charsById.entries()).find(([, c]) => c.name === townSpec.name);
                const actualMsg = townSpec.storeType === 1 ? obs.sellMsgs.get(found?.[0]) : obs.buyMsgs.get(found?.[0]);
                const okMsg = Boolean(found && actualMsg === townSpec.title);
                report.checks['town_' + townSpec.town] = Boolean(okMsg);
                if (!okMsg) {
                    report.failures.push(`multi-town shop ${townSpec.name} (${townSpec.town}, type=${townSpec.storeType}) not visible`);
                }
            } finally {
                try { await obs.client.logoutAndClose(); } catch (_) { obs.client.close(); }
                await stopServer(obs.proc);
            }
        }

        if (opts.json) {
            console.log(JSON.stringify(report, null, 2));
        } else {
            console.log(`[live-bot-behavior-oracle] mode=${opts.mode} chars=${report.checks.visibleChars} sell=${report.checks.sellStoreMsgs} buy=${report.checks.buyStoreMsgs} craft=${report.checks.recipeShopMsgs} quads=${JSON.stringify(report.checks.quadrantsCovered)} outside=${report.checks.shopsOutsideGiranStallArea} hole=${report.checks.shopsInsideGiranHole} close=${report.checks.shopPairsTooClose} movers=${report.checks.movingActorsObserved} stalled=${report.checks.stalledActors.length} dion=${report.checks.town_Dion} ti=${report.checks['town_Talking Island']}`);
            for (const f of report.failures) console.log('FAIL: ' + f);
            if (report.failures.length === 0) console.log('PASS: all Track 2 live assertions passed');
        }
        process.exitCode = report.failures.length === 0 ? 0 : 1;
    } finally {
        fs.rmSync(tmpDir, { recursive: true, force: true });
    }
}

main().catch((err) => {
    console.error('[live-bot-behavior-oracle] ERROR:', err && err.stack ? err.stack : err);
    process.exit(1);
});
