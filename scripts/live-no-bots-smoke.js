#!/usr/bin/env node
'use strict';

/**
 * Live no-bots player-core smoke test.
 *
 * Boots the native l2-server with the tracked config/profiles/c4-player.ini
 * profile on ephemeral ports and a fresh temporary SQLite database, then
 * verifies the no-bots contract:
 *
 *   - characters/bot_life_state/clans/bot_* tables start empty,
 *   - the observer reports zero bot population and no merchants or AFK stores,
 *   - the startup log announces bots=disabled,
 *   - a headless TCP player can create/enter a character, kill a Gremlin for
 *     EXP/SP, and complete the Q303 quest turn-in,
 *   - no bot rows appear while the player is online, and the log has no errors.
 *
 * Usage:
 *   node scripts/live-no-bots-smoke.js [--binary <path>] [--config <path>]
 *                                      [--data-dir <path>] [--work-dir <path>]
 *                                      [--json] [--timeout-ms <ms>]
 *
 * Exit code 0 = GREEN, 1 = RED. Never touches a running server or live database.
 */

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { TcpPlayerClient } = require('./lib/c4-client/tcp-player-client');

const REPO_ROOT = path.resolve(__dirname, '..');
const GREMLIN_TEMPLATE_ID = 5198;
const MINIA_TEMPLATE_ID = 7029;
const ARROWHEAD_ID = 963;
const ADENA_ID = 57;
const HUNT_SPOT = { x: -71338, y: 258271, z: -3104 };
const TOWN_SPOT = { x: -83175, y: 243065, z: -3718 };
const ACCOUNT = 'nobots_probe_1';
const CHAR_NAME = 'NoBotsProbe';
const QUEST_LEVEL = 10;
const QUEST_START_EXP = 48229;
const QUEST_REWARD_EXP = 2000;

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        config: path.join(REPO_ROOT, 'config', 'profiles', 'c4-player.ini'),
        dataDir: path.join(REPO_ROOT, 'data'),
        workDir: null,
        json: false,
        timeoutMs: 6000
    };
    for (let i = 0; i < argv.length; i += 1) {
        const arg = argv[i];
        const next = () => {
            if (i + 1 >= argv.length) throw new Error('Missing value for ' + arg);
            i += 1;
            return argv[i];
        };
        if (arg === '--binary') opts.binary = path.resolve(next());
        else if (arg === '--config') opts.config = path.resolve(next());
        else if (arg === '--data-dir') opts.dataDir = path.resolve(next());
        else if (arg === '--work-dir') opts.workDir = path.resolve(next());
        else if (arg === '--json') opts.json = true;
        else if (arg === '--timeout-ms') opts.timeoutMs = Number(next());
        else if (arg === '-h' || arg === '--help') {
            console.log([
                'Usage: node scripts/live-no-bots-smoke.js [options]',
                '  --binary <path>    Native l2-server binary (default: target/release/l2-server)',
                '  --config <path>    No-bots profile (default: config/profiles/c4-player.ini)',
                '  --data-dir <path>  Static C4 data directory (default: <repo>/data)',
                '  --work-dir <path>  Directory for the temporary database/log (default: OS temp)',
                '  --timeout-ms <ms>  Client packet timeout in ms (default: 6000)',
                '  --json             Print one machine-readable JSON result to stdout',
                'Exit code 0 = GREEN, 1 = RED. Boots an isolated server on ephemeral ports and a temp DB.'
            ].join('\n'));
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
    if (!Number.isFinite(opts.timeoutMs) || opts.timeoutMs < 500) throw new Error('Invalid --timeout-ms');
    return opts;
}

function sleep(ms) { return new Promise((resolve) => setTimeout(resolve, ms)); }

async function waitForLog(logs, pattern, timeoutMs = 5000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (pattern.test(logs.text)) return;
        await sleep(50);
    }
    throw new Error('Server log did not match ' + pattern + '; log tail: ' + logs.text.slice(-1200));
}

// ---------------------------------------------------------------------------
// SQLite helpers
// ---------------------------------------------------------------------------

function withDb(dbPath, fn) {
    const db = new DatabaseSync(dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000;');
        return fn(db);
    } finally {
        db.close();
    }
}

function quoteIdent(name) {
    return '"' + String(name).replace(/"/g, '""') + '"';
}

function tableCount(db, table) {
    return Number(db.prepare('SELECT COUNT(*) AS n FROM ' + quoteIdent(table)).get().n);
}

function readBotState(dbPath) {
    return withDb(dbPath, (db) => {
        const botTables = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name GLOB 'bot_*' ORDER BY name").all().map((row) => row.name);
        const botCounts = {};
        for (const table of botTables) botCounts[table] = tableCount(db, table);
        const fixedCounts = {};
        for (const table of ['characters', 'clans', 'clan_simulation_clans', 'afk_trade_shops', 'afk_trade_lines']) {
            fixedCounts[table] = tableCount(db, table);
        }
        const botCharacters = Number(db.prepare("SELECT COUNT(*) AS n FROM characters WHERE username LIKE 'bot\\_%' ESCAPE '\\'").get().n);
        return { botTables, botCounts, fixedCounts, botCharacters };
    });
}

function charIdByName(dbPath, name) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT id FROM characters WHERE name = ?').get(name);
        assert.ok(row && row.id, 'Expected character "' + name + '" in DB');
        return Number(row.id);
    });
}

function charProgress(dbPath, charId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT id, level, exp, sp FROM characters WHERE id = ?').get(charId);
        if (!row) return null;
        return { id: Number(row.id), level: Number(row.level), exp: Number(row.exp), sp: Number(row.sp) };
    });
}

async function waitForCharProgress(dbPath, charId, predicate, timeoutMs = 8000) {
    const deadline = Date.now() + timeoutMs;
    let last = null;
    while (Date.now() < deadline) {
        try { last = charProgress(dbPath, charId); } catch (_) { last = null; }
        if (last && predicate(last)) return last;
        await sleep(150);
    }
    return last;
}

function updateChar(dbPath, charId, state) {
    withDb(dbPath, (db) => {
        db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ?, level = ?, exp = ?, sp = ?, hp = ?, maxHp = ?, mp = ?, maxMp = ? WHERE id = ?')
            .run(state.x, state.y, state.z, state.level, state.exp, state.sp, state.hp, state.maxHp, state.mp, state.maxMp, charId);
    });
}

function addArrowheads(dbPath, charId) {
    withDb(dbPath, (db) => {
        db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, ?, 0, 0, 0, ?)')
            .run(ARROWHEAD_ID, 'Arrowhead', 10, charId);
    });
}

function itemAmount(dbPath, charId, selfId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT COALESCE(SUM(amount), 0) AS total FROM items WHERE characterId = ? AND selfId = ?').get(charId, selfId);
        return Number(row ? row.total : 0);
    });
}

// Seeds an older save shape with a legacy bot character, bot_life_state row,
// and legacy bot clan, plus a genuine player-managed clan for the same player.
function seedLegacyClanFixture(dbPath, playerCharId) {
    return withDb(dbPath, (db) => {
        db.prepare('INSERT OR IGNORE INTO accounts(username, password) VALUES (?, ?)').run('bot_legacy_2', '');
        const bot = db.prepare(
            'INSERT INTO characters(username, name, classId, race, level, hp, maxHp, mp, maxMp, sex, face, hair, hairColor, locX, locY, locZ) '
            + "VALUES ('bot_legacy_2', 'LegacyBot2', 0, 0, 10, 400, 400, 300, 300, 0, 0, 0, 0, -71338, 258271, -3104)"
        ).run();
        const botId = Number(bot.lastInsertRowid);
        const legacyClan = db.prepare("INSERT INTO clans(name, level, leaderId) VALUES ('LegacyClan2', 0, ?)").run(botId);
        const legacyClanId = Number(legacyClan.lastInsertRowid);
        db.prepare('UPDATE characters SET clanId = ?, clanPrivileges = 2047 WHERE id = ?').run(legacyClanId, botId);
        db.prepare(
            'INSERT INTO bot_life_state(characterId, accountName, characterName, level, exp, sp, adena, activity, phase, '
            + 'locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt) '
            + "VALUES (?, 'bot_legacy_2', 'LegacyBot2', 10, 500, 0, 0, 'hunting', 'cold', -71338, 258271, -3104, 400, 400, 300, 300, '{}', 1)"
        ).run(botId);
        const playerClan = db.prepare("INSERT INTO clans(name, level, leaderId) VALUES ('PlayerClan', 0, ?)").run(playerCharId);
        const playerClanId = Number(playerClan.lastInsertRowid);
        db.prepare('UPDATE characters SET clanId = ?, clanPrivileges = 2047 WHERE id = ?').run(playerClanId, playerCharId);
        return { botId, legacyClanId, playerClanId };
    });
}

// ---------------------------------------------------------------------------
// Observer helpers
// ---------------------------------------------------------------------------

function httpJson(port, route, timeoutMs = 5000) {
    return new Promise((resolve, reject) => {
        const req = http.get({ host: '127.0.0.1', port, path: route, timeout: timeoutMs }, (res) => {
            let body = '';
            res.setEncoding('utf8');
            res.on('data', (chunk) => { body += chunk; });
            res.on('end', () => {
                if (res.statusCode !== 200) {
                    reject(new Error(route + ' returned HTTP ' + res.statusCode + ': ' + body.slice(0, 200)));
                    return;
                }
                try { resolve(JSON.parse(body)); } catch (err) { reject(new Error(route + ' returned invalid JSON: ' + err.message)); }
            });
        });
        req.on('timeout', () => req.destroy(new Error(route + ' timed out')));
        req.on('error', reject);
    });
}

async function waitForLiveObserver(port, timeoutMs = 10000) {
    const deadline = Date.now() + timeoutMs;
    let lastEpoch = null;
    while (Date.now() < deadline) {
        try {
            const status = await httpJson(port, '/observer/api/world/status');
            lastEpoch = status && status.epoch;
            if (String(lastEpoch || '').startsWith('native-')) return;
        } catch (_) { /* observer not serving yet */ }
        await sleep(150);
    }
    throw new Error('Observer did not publish a native live projection (last epoch=' + JSON.stringify(lastEpoch) + ')');
}

// ---------------------------------------------------------------------------
// C4 packet parsers
// ---------------------------------------------------------------------------

function readUcs2ZAt(buf, offset) {
    let end = offset;
    while (end + 1 < buf.length && !(buf[end] === 0 && buf[end + 1] === 0)) end += 2;
    return { value: buf.subarray(offset, end).toString('utf16le'), next: Math.min(buf.length, end + 2) };
}

function parseConsoleText(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 5 || b[0] !== 0x64) return null;
    const textId = b.readInt32LE(1);
    if (b.length < 9) return { textId, count: 0, args: [] };
    const count = b.readInt32LE(5);
    const args = [];
    let off = 9;
    for (let i = 0; i < count && off + 4 <= b.length; i += 1) {
        const kind = b.readInt32LE(off);
        off += 4;
        if (kind === 0) {
            const text = readUcs2ZAt(b, off);
            args.push({ kind, value: text.value });
            off = text.next;
        } else if (kind === 1) {
            args.push({ kind, value: b.readInt32LE(off) });
            off += 4;
        } else if (kind === 2 || kind === 3) {
            args.push({ kind, value: b.readUInt32LE(off) });
            off += 4;
        } else if (kind === 4) {
            args.push({ kind, value: [b.readInt32LE(off), b.readInt32LE(off + 4)] });
            off += 8;
        } else if (kind === 7) {
            args.push({ kind, value: [b.readInt32LE(off), b.readInt32LE(off + 4), b.readInt32LE(off + 8)] });
            off += 12;
        } else {
            args.push({ kind, value: null });
            break;
        }
    }
    return { textId, count, args };
}

function parseUserInfoState(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 30 || b[0] !== 0x04) return null;
    const objectId = b.readUInt32LE(17);
    const name = readUcs2ZAt(b, 21);
    const off = name.next;
    if (off + 64 > b.length) return { objectId, name: name.value, truncated: true };
    return {
        objectId,
        name: name.value,
        classId: b.readInt32LE(off + 8),
        level: b.readInt32LE(off + 12),
        exp: b.readInt32LE(off + 16),
        maxHp: b.readInt32LE(off + 44),
        hp: b.readInt32LE(off + 48),
        maxMp: b.readInt32LE(off + 52),
        mp: b.readInt32LE(off + 56),
        sp: b.readInt32LE(off + 60)
    };
}

function parseNpcInfo(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 25 || b[0] !== 0x16) return null;
    return {
        objectId: b.readUInt32LE(1),
        templateId: b.readUInt32LE(5) - 1000000,
        attackable: b.readInt32LE(9),
        locX: b.readInt32LE(13),
        locY: b.readInt32LE(17),
        locZ: b.readInt32LE(21)
    };
}

const latestUserInfo = (entries) => {
    for (let i = entries.length - 1; i >= 0; i -= 1) {
        if (entries[i].name !== 'UserInfo') continue;
        const state = parseUserInfoState(entries[i]);
        if (state && !state.truncated) return { pkt: entries[i], state };
    }
    return null;
};

// ---------------------------------------------------------------------------
// Server lifecycle
// ---------------------------------------------------------------------------

function spawnServer(opts, paths, logs) {
    const args = [
        '--config', opts.config,
        '--data-dir', opts.dataDir,
        '--db-path', paths.dbPath,
        '--auth-host', '127.0.0.1',
        '--game-host', '127.0.0.1',
        '--auth-port', '0',
        '--game-port', '0',
        '--observer-port', '0',
        '--ready-file', paths.readyFile,
        '--exit-on-stdin-eof'
    ];
    const env = { ...process.env, L2NODE_CONFIG_FILE: opts.config, L2NODE_SHARED_CONFIG_FILE: '' };
    delete env.L2NODE_WORLD_TIME_SCALE;
    const proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
    proc.stdin?.on('error', () => { /* child already gone */ });
    proc.stdout.on('data', (chunk) => { logs.text += chunk.toString(); logs.stdout += chunk.toString(); });
    proc.stderr.on('data', (chunk) => { logs.text += chunk.toString(); logs.stderr += chunk.toString(); });
    return proc;
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 30000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited before becoming ready (code=' + proc.exitCode
                + ' signal=' + proc.signalCode + '); log tail: ' + logs.text.slice(-1200));
        }
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0
                && Number.isInteger(ready.gamePort) && ready.gamePort > 0
                && Number.isInteger(ready.observerPort) && ready.observerPort > 0) {
                return ready;
            }
        } catch (_) { /* not written yet */ }
        await sleep(100);
    }
    throw new Error('l2-server did not become ready in ' + timeoutMs + 'ms; log tail: ' + logs.text.slice(-1200));
}

async function stopServer(proc) {
    if (!proc) return null;
    const exited = () => proc.exitCode !== null || proc.signalCode !== null;
    if (!exited()) {
        try {
            if (proc.stdin && !proc.stdin.destroyed) {
                proc.stdin.write('quit\n');
                proc.stdin.end();
            }
        } catch (_) { /* ignore */ }
        let deadline = Date.now() + 15000;
        while (!exited() && Date.now() < deadline) await sleep(100);
        if (!exited()) {
            try { proc.kill('SIGTERM'); } catch (_) { /* ignore */ }
            deadline = Date.now() + 3000;
            while (!exited() && Date.now() < deadline) await sleep(100);
        }
        if (!exited()) {
            try { proc.kill('SIGKILL'); } catch (_) { /* ignore */ }
            await sleep(300);
        }
    }
    return { exitCode: proc.exitCode, signalCode: proc.signalCode };
}

// ---------------------------------------------------------------------------
// Player-core flow over TCP
// ---------------------------------------------------------------------------

async function loginAndRead(port, account, timeoutMs) {
    const client = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs });
    await client.login({ account, slot: 0 });
    await sleep(900);
    const ui = latestUserInfo(client.received);
    assert.ok(ui, 'login(' + account + '): no complete UserInfo received');
    return { client, ui };
}

async function waitForNpc(client, templateId, timeoutMs = 9000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        const seen = new Map();
        for (const p of client.received) {
            if (p.name !== 'NpcInfo') continue;
            const info = parseNpcInfo(p);
            if (!info || info.templateId !== templateId) continue;
            const dist = Math.hypot(info.locX - client.actorLoc.locX, info.locY - client.actorLoc.locY);
            if (dist <= 900) seen.set(info.objectId, { ...info, dist: Math.round(dist) });
        }
        const candidates = [...seen.values()];
        if (candidates.length > 0) return candidates[0];
        await sleep(300);
    }
    throw new Error('No NpcInfo for template ' + templateId + ' within 900 units of ' + JSON.stringify(client.actorLoc));
}

async function selectNpc(client, npc) {
    const seq = client.seq;
    client.action(npc.objectId, { locX: npc.locX, locY: npc.locY, locZ: npc.locZ });
    await client.packet('DestSelected', {
        sinceSeq: seq,
        timeoutMs: 3000,
        match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === npc.objectId
    });
}

async function killGremlin(client) {
    const deadline = Date.now() + 8000;
    let target = null;
    while (Date.now() < deadline && !target) {
        const seen = new Map();
        for (const p of client.received) {
            if (p.name !== 'NpcInfo') continue;
            const info = parseNpcInfo(p);
            if (!info || info.attackable !== 1 || info.templateId !== GREMLIN_TEMPLATE_ID) continue;
            const dist = Math.hypot(info.locX - client.actorLoc.locX, info.locY - client.actorLoc.locY);
            if (dist <= 700) seen.set(info.objectId, { ...info, dist: Math.round(dist) });
        }
        const candidates = [...seen.values()].sort((a, b) => a.dist - b.dist);
        if (candidates.length > 0) target = candidates[0];
        else await sleep(400);
    }
    assert.ok(target, 'No live Gremlin (5198) within 700 units of ' + JSON.stringify(client.actorLoc));
    await selectNpc(client, target);
    const attackSeq = client.seq;
    client.attack(target.objectId, { locX: target.locX, locY: target.locY, locZ: target.locZ });
    let diePkt = null;
    try {
        diePkt = await client.packet('Die', {
            sinceSeq: attackSeq,
            timeoutMs: 20000,
            match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === target.objectId
        });
    } catch (err) {
        throw new Error('No Die for Gremlin ' + target.objectId + ': ' + err.message
            + '; actor=' + JSON.stringify(latestUserInfo(client.received)?.state || null));
    }
    await sleep(1000);
    const window = client.receivedAfter(attackSeq);
    const msg95 = window
        .filter((p) => p.name === 'SystemMessage')
        .map((p) => parseConsoleText(p))
        .filter((parsed) => parsed && parsed.textId === 95);
    assert.ok(msg95.length >= 1, 'Gremlin kill must emit SystemMessage 95');
    assert.deepStrictEqual(msg95[0].args, [{ kind: 1, value: 29 }, { kind: 1, value: 2 }],
        'Gremlin kill must grant 29 EXP / 2 SP');
    return { target, dieSeq: diePkt.seq, reward: msg95[0] };
}

// ---------------------------------------------------------------------------
// Scenario
// ---------------------------------------------------------------------------

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    const result = {
        ok: false,
        binary: opts.binary,
        config: opts.config,
        repoRoot: REPO_ROOT,
        checks: [],
        evidence: {},
        error: null,
        artifactsDir: null
    };
    const check = (name, detail) => {
        result.checks.push({ name, ok: true, ...(detail ? { detail } : {}) });
        if (!opts.json) console.log('[PASS] ' + name + (detail ? ' ' + JSON.stringify(detail) : ''));
    };

    if (!fs.existsSync(opts.binary)) {
        result.error = 'Native binary not found: ' + opts.binary + ' (build with: cargo build --release -p l2-server)';
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else console.error('[FAIL] ' + result.error);
        process.exitCode = 1;
        return;
    }
    if (!fs.existsSync(opts.config)) {
        result.error = 'No-bots profile not found: ' + opts.config;
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else console.error('[FAIL] ' + result.error);
        process.exitCode = 1;
        return;
    }

    const baseDir = opts.workDir ? path.join(opts.workDir, 'no-bots-smoke-') : path.join(os.tmpdir(), 'l2-live-no-bots-smoke-');
    if (opts.workDir) fs.mkdirSync(opts.workDir, { recursive: true });
    const tmpDir = fs.mkdtempSync(baseDir);
    result.artifactsDir = tmpDir;
    const dbPath = path.join(tmpDir, 'world.sqlite');
    const readyFile = path.join(tmpDir, 'ready.json');
    const paths = { dbPath, readyFile };
    const logs = { text: '', stdout: '', stderr: '' };
    let proc = null;
    let cleanShutdown = false;
    const openClients = [];
    const openClient = (port) => {
        const client = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: opts.timeoutMs });
        openClients.push(client);
        return client;
    };

    try {
        proc = spawnServer(opts, paths, logs);
        const ready = await waitForReady(proc, readyFile, logs);
        result.evidence.ports = { authPort: ready.authPort, gamePort: ready.gamePort, observerPort: ready.observerPort };
        result.evidence.dbPath = dbPath;
        check('boot isolated no-bots server on ephemeral ports', result.evidence.ports);

        await waitForLog(logs, /l2-server ready: .*bots=disabled/, 5000);
        result.evidence.startupLine = (logs.stdout.split('\n').find((line) => line.includes('l2-server ready:')) || '').trim();
        check('startup log advertises bots=disabled', { line: result.evidence.startupLine });

        // Let the living-world tick initialize and publish the observer snapshot.
        await waitForLiveObserver(ready.observerPort);
        await sleep(1200);

        // --- 1. Fresh DB has no bot/clan/character/merchant rows.
        const initial = readBotState(dbPath);
        result.evidence.initialDb = initial;
        assert.ok(initial.botTables.includes('bot_life_state'), 'schema must create bot_life_state');
        assert.ok(initial.botTables.includes('bot_background_parties'), 'schema must create bot_background_parties');
        for (const table of initial.botTables) {
            assert.strictEqual(initial.botCounts[table], 0, table + ' must start empty');
        }
        for (const table of ['characters', 'clans', 'clan_simulation_clans', 'afk_trade_shops', 'afk_trade_lines']) {
            assert.strictEqual(initial.fixedCounts[table], 0, table + ' must start empty');
        }
        assert.strictEqual(initial.botCharacters, 0, 'no bot_* characters may exist');
        check('fresh DB has 0 characters/clans/bot_* rows and 0 AFK shops', {
            botTables: initial.botTables.length,
            fixedCounts: initial.fixedCounts
        });

        // --- 2. Observer shows zero bot population and no merchants/stores.
        const status = await httpJson(ready.observerPort, '/observer/api/world/status');
        const statusPopulation = status.population || {};
        for (const key of ['hot', 'active', 'warm', 'cold', 'parties', 'merchants', 'services', 'total', 'persisted']) {
            assert.strictEqual(statusPopulation[key], 0, 'observer population.' + key + ' must be 0');
        }
        const bootstrap = await httpJson(ready.observerPort, '/observer/api/world/bootstrap');
        assert.deepStrictEqual(bootstrap.bots, [], 'observer bootstrap must have no bots');
        assert.deepStrictEqual(bootstrap.players, [], 'observer bootstrap must have no players before login');
        const snapshot = await httpJson(ready.observerPort, '/observer/api/snapshot');
        assert.deepStrictEqual(snapshot.bots, [], 'observer snapshot must have no bots');
        assert.deepStrictEqual(snapshot.players, [], 'observer snapshot must have no players before login');
        assert.strictEqual(snapshot.population.merchants, 0, 'observer snapshot merchants must be 0');
        const market = await httpJson(ready.observerPort, '/observer/api/market');
        assert.deepStrictEqual(market.stores, [], 'observer market must have no AFK stores');
        assert.deepStrictEqual(market.items, [], 'observer market must have no items');
        assert.deepStrictEqual(market.transactions.recent, [], 'observer market must have no synthetic trades');
        const clans = await httpJson(ready.observerPort, '/observer/api/clans');
        assert.strictEqual(clans.total, 0, 'observer clans must be empty');
        assert.deepStrictEqual(clans.clans, [], 'observer clans list must be empty');
        const clanWars = await httpJson(ready.observerPort, '/observer/api/clans/wars');
        assert.strictEqual(clanWars.enabled, false, 'observer clan wars must be disabled');
        check('observer reports 0 bot population, 0 merchants, 0 AFK stores, 0 clans', {
            population: statusPopulation,
            marketStores: market.stores.length,
            clans: clans.total
        });

        // --- 3. Headless player creates and enters a character.
        withDb(dbPath, (db) => {
            db.prepare('INSERT OR IGNORE INTO accounts(username, password) VALUES (?, ?)').run(ACCOUNT, 'test');
        });
        const creator = openClient(ready.gamePort);
        const auth = await creator.authenticate({ account: ACCOUNT });
        assert.strictEqual(auth.characters.count, 0, 'fresh account must have 0 characters');
        await creator.createChar({ name: CHAR_NAME, race: 0, sex: 0, classId: 0 });
        creator.close();
        const charId = charIdByName(dbPath, CHAR_NAME);
        result.evidence.charId = charId;
        updateChar(dbPath, charId, { ...HUNT_SPOT, level: 1, exp: 0, sp: 0, hp: 120, maxHp: 126, mp: 36, maxMp: 38 });
        check('created character over TCP and seeded hunt location', { charId });

        // --- 4. Enter world, kill a Gremlin, gain EXP/SP.
        const hunter = await loginAndRead(ready.gamePort, ACCOUNT, opts.timeoutMs);
        openClients.push(hunter.client);
        assert.deepStrictEqual(
            { level: hunter.ui.state.level, exp: hunter.ui.state.exp, sp: hunter.ui.state.sp },
            { level: 1, exp: 0, sp: 0 },
            'new character must enter at level 1 / exp 0 / sp 0');
        const kill = await killGremlin(hunter.client);
        const freshDb = await waitForCharProgress(dbPath, charId,
            (row) => row.level === 1 && row.exp === 29 && row.sp === 2, 8000);
        assert.deepStrictEqual(
            { level: freshDb?.level, exp: freshDb?.exp, sp: freshDb?.sp },
            { level: 1, exp: 29, sp: 2 },
            'Gremlin kill must persist level 1 / exp 29 / sp 2');
        const hunterUi = latestUserInfo(hunter.client.receivedAfter(kill.dieSeq));
        assert.ok(hunterUi && hunterUi.state.exp === 29, 'UserInfo must reflect the 29 EXP kill reward');
        result.evidence.gremlinKill = {
            target: { objectId: kill.target.objectId, templateId: kill.target.templateId },
            reward: kill.reward.args,
            db: { level: freshDb.level, exp: freshDb.exp, sp: freshDb.sp }
        };
        check('player killed Gremlin over TCP for 29 EXP / 2 SP', result.evidence.gremlinKill);
        await hunter.client.logoutAndClose();

        // --- 5. Quest interaction: Q303 start and turn-in at Minia.
        updateChar(dbPath, charId, {
            ...TOWN_SPOT,
            level: QUEST_LEVEL,
            exp: QUEST_START_EXP,
            sp: 0,
            hp: 400,
            maxHp: 400,
            mp: 300,
            maxMp: 300
        });
        addArrowheads(dbPath, charId);
        const hero = await loginAndRead(ready.gamePort, ACCOUNT, opts.timeoutMs);
        openClients.push(hero.client);
        assert.deepStrictEqual(
            { level: hero.ui.state.level, exp: hero.ui.state.exp },
            { level: QUEST_LEVEL, exp: QUEST_START_EXP },
            'quest character must enter at level 10 / exp 48229');
        const minia = await waitForNpc(hero.client, MINIA_TEMPLATE_ID);
        await selectNpc(hero.client, minia);
        const htmlSeq = hero.client.seq;
        hero.client.action(minia.objectId, { locX: minia.locX, locY: minia.locY, locZ: minia.locZ });
        await hero.client.packet('NpcHtml', { sinceSeq: htmlSeq, timeoutMs: 5000 });
        hero.client.bypass('quest 303 start');
        await sleep(500);
        const turnInSeq = hero.client.seq;
        hero.client.bypass('quest 303 show_quest');
        const quest95 = await hero.client.packet('SystemMessage', {
            sinceSeq: turnInSeq,
            timeoutMs: 9000,
            match: (p) => parseConsoleText(p)?.textId === 95
        });
        await sleep(900);
        assert.deepStrictEqual(parseConsoleText(quest95).args, [{ kind: 1, value: QUEST_REWARD_EXP }, { kind: 1, value: 0 }],
            'Q303 turn-in must grant 2000 EXP / 0 SP at x1 rates');
        const questDb = await waitForCharProgress(dbPath, charId,
            (row) => row.level === QUEST_LEVEL && row.exp === QUEST_START_EXP + QUEST_REWARD_EXP && row.sp === 0, 8000);
        assert.deepStrictEqual(
            { level: questDb?.level, exp: questDb?.exp, sp: questDb?.sp },
            { level: QUEST_LEVEL, exp: QUEST_START_EXP + QUEST_REWARD_EXP, sp: 0 },
            'Q303 turn-in must persist level 10 / exp 50229 / sp 0');
        assert.strictEqual(itemAmount(dbPath, charId, ARROWHEAD_ID), 0, 'Q303 must consume 10 arrowheads');
        assert.ok(itemAmount(dbPath, charId, ADENA_ID) >= 1000, 'Q303 must grant 1000 Adena');
        result.evidence.quest = {
            npc: { objectId: minia.objectId, templateId: minia.templateId },
            reward: parseConsoleText(quest95).args,
            db: { level: questDb.level, exp: questDb.exp, sp: questDb.sp },
            arrowheads: itemAmount(dbPath, charId, ARROWHEAD_ID),
            adena: itemAmount(dbPath, charId, ADENA_ID)
        };
        check('Q303 quest start/turn-in over TCP granted 2000 EXP, 0 SP and 1000 Adena', result.evidence.quest);
        await hero.client.logoutAndClose();

        // --- 6. Bot state stays empty after player activity.
        await sleep(1500);
        const finalState = readBotState(dbPath);
        result.evidence.finalDb = finalState;
        for (const table of finalState.botTables) {
            assert.strictEqual(finalState.botCounts[table], 0, table + ' must stay empty');
        }
        for (const table of ['clans', 'clan_simulation_clans', 'afk_trade_shops', 'afk_trade_lines']) {
            assert.strictEqual(finalState.fixedCounts[table], 0, table + ' must stay empty');
        }
        assert.strictEqual(finalState.fixedCounts.characters, 1, 'only the player character may exist');
        assert.strictEqual(finalState.botCharacters, 0, 'no bot_* characters may appear');
        const finalStatus = await httpJson(ready.observerPort, '/observer/api/world/status');
        const finalPopulation = finalStatus.population || {};
        for (const key of ['hot', 'active', 'warm', 'cold', 'parties', 'merchants', 'services', 'total', 'persisted']) {
            assert.strictEqual(finalPopulation[key], 0, 'final observer population.' + key + ' must be 0');
        }
        const finalSnapshot = await httpJson(ready.observerPort, '/observer/api/snapshot');
        assert.deepStrictEqual(finalSnapshot.bots, [], 'final observer snapshot must have no bots');
        assert.deepStrictEqual(finalSnapshot.players, [], 'observer must clear players after logout');
        const finalMarket = await httpJson(ready.observerPort, '/observer/api/market');
        assert.deepStrictEqual(finalMarket.stores, [], 'final observer market must have no AFK stores');
        check('no bot rows, merchants, or observer population appeared after player activity', {
            characters: finalState.fixedCounts.characters,
            botTables: finalState.botTables.length
        });

        // --- 7. Legacy DB fixture: old bot rows stay in SQLite but are not
        // loaded or merged as player-managed; a genuine player clan still is.
        const firstShutdown = await stopServer(proc);
        proc = null;
        assert.strictEqual(firstShutdown.signalCode, null, 'server must exit on stdin quit, not a signal');
        assert.strictEqual(firstShutdown.exitCode, 0, 'server must exit cleanly with code 0');
        const legacyFixture = seedLegacyClanFixture(dbPath, charId);
        result.evidence.legacyFixture = legacyFixture;
        try { fs.unlinkSync(readyFile); } catch (_) { /* not present */ }
        await sleep(300);
        proc = spawnServer(opts, paths, logs);
        const legacyReady = await waitForReady(proc, readyFile, logs);
        await waitForLiveObserver(legacyReady.observerPort);
        await sleep(1200);
        const legacyObserverClans = await httpJson(legacyReady.observerPort, '/observer/api/clans');
        assert.strictEqual(legacyObserverClans.total, 1, 'only the player-managed clan is merged into the observer');
        assert.strictEqual(legacyObserverClans.totals.autonomous, 0, 'legacy bot clans must not be reported as autonomous bot clans');
        assert.strictEqual(legacyObserverClans.totals.playerManaged, 1, 'the genuine player clan must stay player-managed');
        assert.strictEqual(legacyObserverClans.totals.bots, 0, 'legacy bot characters must not be loaded as bots');
        assert.strictEqual(legacyObserverClans.totals.players, 1, 'the player-managed clan keeps its one player member');
        assert.deepStrictEqual(
            legacyObserverClans.clans.map((clan) => clan.name),
            ['PlayerClan'],
            'legacy bot clan must not be presented as player-managed');
        const playerClanView = legacyObserverClans.clans[0];
        assert.strictEqual(playerClanView.playerManaged, true);
        assert.strictEqual(playerClanView.autonomous, false);
        assert.strictEqual(playerClanView.bots, 0);
        assert.strictEqual(playerClanView.players, 1);
        const legacyDb = readBotState(dbPath);
        assert.strictEqual(legacyDb.fixedCounts.clans, 2, 'legacy and player clans both remain in SQLite');
        assert.strictEqual(legacyDb.fixedCounts.characters, 2, 'legacy bot character remains in SQLite');
        assert.strictEqual(legacyDb.botCounts.bot_life_state, 1, 'legacy bot_life_state row remains untouched');
        assert.strictEqual(legacyDb.botCharacters, 1, 'legacy bot character is preserved, not deleted');
        const legacyStatus = await httpJson(legacyReady.observerPort, '/observer/api/world/status');
        for (const key of ['hot', 'active', 'warm', 'cold', 'parties', 'merchants', 'services', 'total', 'persisted']) {
            assert.strictEqual(legacyStatus.population[key], 0, 'legacy-DB observer population.' + key + ' must be 0');
        }
        const legacySnapshot = await httpJson(legacyReady.observerPort, '/observer/api/snapshot');
        assert.deepStrictEqual(legacySnapshot.bots, [], 'legacy bot rows must not be loaded as live bots');
        check('legacy bot clan/bot_life_state rows preserved but excluded; player-managed clan still reported', {
            observerClans: legacyObserverClans.clans.map((clan) => ({
                name: clan.name, playerManaged: clan.playerManaged, autonomous: clan.autonomous, players: clan.players, bots: clan.bots
            })),
            dbClans: legacyDb.fixedCounts.clans,
            dbBotLife: legacyDb.botCounts.bot_life_state
        });

        // --- 8. Clean shutdown and log error scan.
        const shutdown = await stopServer(proc);
        proc = null;
        assert.strictEqual(shutdown.signalCode, null, 'server must exit on stdin quit, not a signal');
        assert.strictEqual(shutdown.exitCode, 0, 'server must exit cleanly with code 0');
        cleanShutdown = true;
        result.evidence.shutdown = shutdown;
        assert.match(logs.text, /l2-server ready: .*bots=disabled/, 'startup log must include bots=disabled');
        const errorPattern = /l2-server: (?:failed|shutdown failed|world observer failed|observer server failed)|panicked|\bERROR\b|\bFATAL\b/;
        assert.doesNotMatch(logs.text, errorPattern, 'server log contains errors: ' + logs.text.slice(-2000));
        check('clean shutdown with no server log errors', { exitCode: shutdown.exitCode });

        result.ok = true;
    } catch (err) {
        result.error = err && err.message ? err.message : String(err);
        if (err && err.stack) result.errorStack = err.stack;
        result.serverLogTail = logs.text.slice(-3000);
        if (!opts.json) {
            console.error('[FAIL] ' + result.error);
            if (result.serverLogTail) console.error('--- l2-server log tail ---\n' + result.serverLogTail);
        }
    } finally {
        for (const client of openClients) {
            try { client.close(); } catch (_) { /* already closed */ }
        }
        if (proc) await stopServer(proc);
        if (cleanShutdown && result.ok) {
            try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch (_) { /* best effort */ }
        } else if (!opts.json) {
            console.error('Artifacts kept at ' + tmpDir);
        }
    }

    if (opts.json) {
        console.log(JSON.stringify(result, null, 2));
    } else if (result.ok) {
        console.log('GREEN: live no-bots player-core smoke passed (0 bot rows, 0 observer bots/merchants, Gremlin kill 29/2, Q303 2000 EXP)');
    } else {
        console.log('RED: live no-bots player-core smoke failed');
    }
    process.exitCode = result.ok ? 0 : 1;
}

main().catch((err) => {
    console.error(err && err.stack ? err.stack : String(err));
    process.exitCode = 1;
});
