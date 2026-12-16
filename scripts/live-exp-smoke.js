#!/usr/bin/env node
'use strict';

/**
 * Live headless TCP EXP/SP and level-up regression smoke test.
 *
 * Boots an isolated native l2-server on ephemeral ports with a throwaway SQLite
 * database, drives the real GameServer protocol with the vendored headless C4
 * client, and asserts the player-facing kill progression contract:
 *
 *   fresh kill:    Die -> SystemMessage 95 [exp, sp] -> UserInfo -> full StatusUpdate
 *   level-up kill: Die -> 95 -> SocialAction(15) -> SystemMessage 96 -> UserInfo
 *                  -> SkillsList -> ExStorageMaxCount -> full StatusUpdate
 *
 * It also asserts the negative control (a logged-in bystander that never kills
 * gains no EXP), characters.level/exp/sp in SQLite, relogin persistence, and a
 * clean restart over the same database.
 *
 * Usage:
 *   node scripts/live-exp-smoke.js [--binary <path>] [--data-dir <path>]
 *                                  [--json] [--timeout-ms <ms>]
 *
 * The default binary is target/release/l2-server under the repository root.
 * Exit code 0 = GREEN, 1 = RED. Never touches a running server or live database.
 */

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { TcpPlayerClient } = require('./lib/c4-client/tcp-player-client');

const REPO_ROOT = path.resolve(__dirname, '..');
const GREMLIN_TEMPLATE_ID = 5198; // C4 starter Gremlin: level 1, rewards.exp 29, rewards.sp 2
const HUNT_SPOT = { x: -71338, y: 258271, z: -3104 };
const SAFE_SPOT = { x: -81392, y: 243424, z: -3720 }; // Talking Island warehouse approach
const KILLER_ACCOUNT = 'exp_probe_1';
const KILLER_NAME = 'ExpProbe1';
const BYSTANDER_ACCOUNT = 'exp_probe_2';
const BYSTANDER_NAME = 'ExpProbe2';
const FRESH_LEVEL = 1;
const FRESH_EXP = 29;
const FRESH_SP = 2;
const LEVEL_UP_SEED_EXP = 50;
const LEVEL_UP_LEVEL = 2;
const LEVEL_UP_EXP = 79;
const LEVEL_UP_SP = 2;
const LEVEL_UP_MAX_HP = 145;
const LEVEL_UP_MAX_MP = 45;
// Full native player refresh (same 22 attribute slots as .admin set-level with exp+load).
const FULL_STATUS_ATTRS = [
    0x01, 0x02, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12,
    0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x21, 0x22
];

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: null,
        json: false,
        timeoutMs: 5000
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
        else if (arg === '--json') opts.json = true;
        else if (arg === '--timeout-ms') opts.timeoutMs = Number(next());
        else if (arg === '-h' || arg === '--help') {
            console.log([
                'Usage: node scripts/live-exp-smoke.js [options]',
                '  --binary <path>      Native l2-server binary (default: target/release/l2-server)',
                '  --data-dir <path>    Static C4 data directory (default: <repo>/data)',
                '  --timeout-ms <ms>    Client packet timeout in ms (default: 5000)',
                '  --json               Print one machine-readable JSON result to stdout',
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

function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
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

function getCharId(dbPath, name) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT id FROM characters WHERE name = ?').get(name);
        assert.ok(row && row.id, 'Expected character "' + name + '" in DB');
        return Number(row.id);
    });
}

function getCharProgress(dbPath, name) {
    return withDb(dbPath, (db) => {
        const row = db.prepare(
            'SELECT id, name, level, exp, sp, hp, maxHp, mp, maxMp FROM characters WHERE name = ?'
        ).get(name);
        if (!row) return null;
        return {
            id: Number(row.id),
            name: row.name,
            level: Number(row.level),
            exp: Number(row.exp),
            sp: Number(row.sp),
            hp: Number(row.hp),
            maxHp: Number(row.maxHp),
            mp: Number(row.mp),
            maxMp: Number(row.maxMp)
        };
    });
}

async function waitForCharProgress(dbPath, name, predicate, timeoutMs = 8000) {
    const deadline = Date.now() + timeoutMs;
    let last = null;
    while (Date.now() < deadline) {
        try { last = getCharProgress(dbPath, name); } catch (_) { last = null; }
        if (last && predicate(last)) return last;
        await sleep(200);
    }
    return last;
}

function setCharState(dbPath, charId, state) {
    withDb(dbPath, (db) => {
        db.prepare(
            'UPDATE characters SET locX = ?, locY = ?, locZ = ?, level = ?, exp = ?, sp = ?, hp = ?, maxHp = ?, mp = ?, maxMp = ? WHERE id = ?'
        ).run(
            state.x, state.y, state.z,
            state.level, state.exp, state.sp,
            state.hp, state.maxHp, state.mp, state.maxMp,
            charId
        );
    });
}

// ---------------------------------------------------------------------------
// C4 reference progression helpers (mirror the pre-cutover JS server ordering)
// ---------------------------------------------------------------------------

function jsRound(value) {
    const n = Number(value);
    if (!Number.isFinite(n)) return 0;
    return Math.floor(n + 0.5);
}

function c4GapFactor(killerLevel, npcLevel) {
    const diff = Number(killerLevel) - Number(npcLevel);
    return diff > 5 ? (5 / 6) ** (diff - 5) : 1;
}

function loadNpcRewardCatalog(repoDir) {
    const dir = path.join(repoDir, 'data', 'Npcs');
    const catalog = new Map();
    if (!fs.existsSync(dir)) return catalog;
    for (const entry of fs.readdirSync(dir)) {
        if (!entry.endsWith('.json')) continue;
        let parsed;
        try { parsed = JSON.parse(fs.readFileSync(path.join(dir, entry), 'utf8')); } catch (_) { continue; }
        if (!Array.isArray(parsed)) continue;
        for (const npc of parsed) {
            if (!npc || typeof npc.selfId !== 'number' || !npc.template || !npc.rewards) continue;
            catalog.set(npc.selfId, {
                selfId: npc.selfId,
                name: npc.template.name,
                level: Number(npc.template.level) || 1,
                exp: Number(npc.rewards.exp) || 0,
                sp: Number(npc.rewards.sp) || 0
            });
        }
    }
    return catalog;
}

function loadExperienceTable(repoDir) {
    for (const rel of ['data/Templates/Experience/experience.json', 'data/Templates/experience.json']) {
        const file = path.join(repoDir, rel);
        try {
            if (!fs.existsSync(file)) continue;
            const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
            if (Array.isArray(parsed) && parsed.length >= 2) return parsed.map((value) => Number(value));
        } catch (_) { /* try next */ }
    }
    return null;
}

function expectedSoloKillReward(mob, killerLevel, expRate = 1, spRate = 1) {
    const level = Math.max(1, Number(mob.level) || 1);
    const baseExp = level * level * Math.max(0, Number(mob.exp) || 0);
    const baseSp = Math.max(0, Number(mob.sp) || 0);
    const gapFactor = c4GapFactor(killerLevel, level);
    // Solo party share is rounded before rate multiplication (C4 JS ordering).
    const shareExp = Math.max(0, jsRound(baseExp * gapFactor));
    const shareSp = Math.max(0, jsRound(baseSp * gapFactor));
    return {
        baseExp,
        baseSp,
        gapFactor,
        grantedExp: Math.max(0, jsRound(shareExp * expRate)),
        grantedSp: Math.max(0, jsRound(shareSp * spRate))
    };
}

function expectedProgressAfterKill({ currentExp, currentLevel, mob, table, maxLevel = 78 }) {
    const reward = expectedSoloKillReward(mob, currentLevel);
    const experience = table && table.length >= 2 ? table : null;
    const capLevel = Math.max(1, Math.min(maxLevel, experience ? experience.length : maxLevel));
    // ProgressionCap.maximumAllowedExperience = experience[levelCap] - 1: the
    // threshold of the first level above the cap (index 78 for cap 78).
    const maxAllowedExp = !experience
        ? Number.MAX_SAFE_INTEGER
        : (capLevel < experience.length
            ? Math.max(0, Number(experience[capLevel] || 0) - 1)
            : Math.max(0, Number(experience[experience.length - 1] || 0) - 1));
    const totalExp = Math.max(0, Math.min(currentExp + reward.grantedExp, maxAllowedExp));
    const acceptedExp = Math.max(0, totalExp - Math.min(currentExp, totalExp));
    let level = Math.max(1, Math.min(currentLevel, capLevel));
    if (experience) {
        for (let lv = capLevel; lv >= 1; lv -= 1) {
            if (totalExp >= Number(experience[lv - 1] || 0)) { level = lv; break; }
        }
    }
    return { ...reward, acceptedExp, totalExp, level };
}

// ---------------------------------------------------------------------------
// Packet parsers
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
    // cp/maxCp sit before the trailing nameColor sentinel: max_cp is 29 bytes
    // before it and cp 25 bytes before it (same anchor as the inventory-limit parser).
    const nameColorIdx = b.lastIndexOf(Buffer.from([0xff, 0xff, 0xff, 0x00]));
    return {
        objectId,
        name: name.value,
        race: b.readInt32LE(off),
        sex: b.readInt32LE(off + 4),
        classId: b.readInt32LE(off + 8),
        level: b.readInt32LE(off + 12),
        exp: b.readInt32LE(off + 16),
        maxHp: b.readInt32LE(off + 44),
        hp: b.readInt32LE(off + 48),
        maxMp: b.readInt32LE(off + 52),
        mp: b.readInt32LE(off + 56),
        sp: b.readInt32LE(off + 60),
        ...(nameColorIdx >= 29 ? { maxCp: b.readInt32LE(nameColorIdx - 29), cp: b.readInt32LE(nameColorIdx - 25) } : {})
    };
}

function parseSocialAction(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 9 || b[0] !== 0x2d) return null;
    return { id: b.readUInt32LE(1), action: b.readInt32LE(5) };
}

function parseStatusUpdate(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 9 || b[0] !== 0x0e) return null;
    const objectId = b.readUInt32LE(1);
    const count = b.readInt32LE(5);
    const attrs = [];
    for (let i = 0; i < count && 9 + i * 8 + 8 <= b.length; i += 1) {
        attrs.push({ id: b.readInt32LE(9 + i * 8), value: b.readInt32LE(13 + i * 8) });
    }
    return { objectId, attrs };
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

// ---------------------------------------------------------------------------
// Server lifecycle
// ---------------------------------------------------------------------------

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
        'enabled = false',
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
        'expRate = 1.0',
        'spRate = 1.0',
        ''
    ].join('\n');
}

function spawnServer(opts, paths, logs) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof'];
    if (opts.dataDir) args.push('--data-dir', opts.dataDir);
    const env = { ...process.env, L2NODE_CONFIG_FILE: paths.iniPath, L2NODE_SHARED_CONFIG_FILE: '' };
    const proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
    proc.stdin?.on('error', () => { /* child already gone */ });
    proc.stdout.on('data', (chunk) => { logs.text += chunk.toString(); });
    proc.stderr.on('data', (chunk) => { logs.text += chunk.toString(); });
    return proc;
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 30000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited before becoming ready (code=' + proc.exitCode
                + ' signal=' + proc.signalCode + '); log tail: ' + logs.text.slice(-800));
        }
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0
                && Number.isInteger(ready.gamePort) && ready.gamePort > 0) {
                return ready;
            }
        } catch (_) { /* not written yet */ }
        await sleep(100);
    }
    throw new Error('l2-server did not become ready in ' + timeoutMs + 'ms; log tail: ' + logs.text.slice(-800));
}

async function stopServer(proc, { strict = false, label = 'clean shutdown', logTail = null } = {}) {
    if (!proc) return null;
    const exited = () => proc.exitCode !== null || proc.signalCode !== null;
    if (!exited()) {
        // Clean shutdown: stdin "quit" + EOF lets the native server flush hot WAL rows.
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
    const state = {
        exitCode: proc.exitCode,
        signalCode: proc.signalCode,
        clean: proc.signalCode === null && proc.exitCode === 0
    };
    if (strict) {
        const tail = logTail ? '\n--- l2-server log tail ---\n' + logTail() : '';
        assert.strictEqual(proc.signalCode, null,
            label + ': server was terminated by signal ' + proc.signalCode
            + ' instead of exiting cleanly on stdin quit/EOF' + tail);
        assert.strictEqual(proc.exitCode, 0,
            label + ': clean shutdown must exit with code 0, got ' + proc.exitCode + tail);
    }
    return state;
}

// ---------------------------------------------------------------------------
// Scenario
// ---------------------------------------------------------------------------

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    const result = {
        ok: false,
        binary: opts.binary,
        repoRoot: REPO_ROOT,
        checks: [],
        evidence: {},
        error: null
    };
    const check = (name, detail) => {
        result.checks.push({ name, ok: true, ...(detail ? { detail } : {}) });
        if (!opts.json) console.log('[PASS] ' + name + (detail ? ' ' + JSON.stringify(detail) : ''));
    };
    const say = (line) => { if (!opts.json) console.log(line); };

    if (!fs.existsSync(opts.binary)) {
        result.error = 'Native binary not found: ' + opts.binary + ' (build with: cargo build --release -p l2-server)';
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else console.error('[FAIL] ' + result.error);
        process.exitCode = 1;
        return;
    }

    const catalog = loadNpcRewardCatalog(REPO_ROOT);
    const experience = loadExperienceTable(REPO_ROOT);
    const gremlin = catalog.get(GREMLIN_TEMPLATE_ID);
    const setupErrors = [];
    if (!experience || experience.length < 2) setupErrors.push('experience table missing from data/Templates/Experience/experience.json');
    if (!gremlin) setupErrors.push('Gremlin (5198) reward row missing from data/Npcs');
    if (gremlin) {
        const baseline = expectedSoloKillReward(gremlin, 1);
        if (baseline.grantedExp !== FRESH_EXP || baseline.grantedSp !== FRESH_SP) {
            setupErrors.push('C4 reference reward sanity failed for Gremlin: expected 29/2, computed '
                + baseline.grantedExp + '/' + baseline.grantedSp);
        }
    }
    if (setupErrors.length > 0) {
        result.error = setupErrors.join('; ');
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else console.error('[FAIL] ' + result.error);
        process.exitCode = 1;
        return;
    }
    result.evidence.mob = { selfId: GREMLIN_TEMPLATE_ID, level: gremlin.level, exp: gremlin.exp, sp: gremlin.sp };

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-live-exp-smoke-'));
    const dbPath = path.join(tmpDir, 'nodel2.sqlite');
    const iniPath = path.join(tmpDir, 'isolated.ini');
    const readyFile = path.join(tmpDir, 'ready.json');
    const paths = { dbPath, iniPath, readyFile };
    fs.writeFileSync(iniPath, buildIni(dbPath));
    const logs = { text: '' };
    let proc = null;
    let ready = null;
    const openClients = [];
    const openClient = (port) => {
        const client = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs: opts.timeoutMs });
        openClients.push(client);
        return client;
    };

    const latestUserInfo = (entries) => {
        for (let i = entries.length - 1; i >= 0; i -= 1) {
            if (entries[i].name !== 'UserInfo') continue;
            const state = parseUserInfoState(entries[i]);
            if (state && !state.truncated) return { pkt: entries[i], state };
        }
        return null;
    };
    const consoleEntries = (entries, textId) => entries
        .filter((p) => p.name === 'SystemMessage')
        .map((p) => ({ pkt: p, parsed: parseConsoleText(p) }))
        .filter((e) => e.parsed && e.parsed.textId === textId);
    const expMessages = (entries) => entries
        .filter((p) => p.name === 'SystemMessage')
        .map((p) => ({ pkt: p, parsed: parseConsoleText(p) }))
        .filter((e) => e.parsed && (e.parsed.textId === 95 || e.parsed.textId === 96));
    const assertNoExpMessages = (entries, label) => {
        const msgs = expMessages(entries);
        assert.strictEqual(msgs.length, 0, label + ': unexpected EXP/level messages '
            + JSON.stringify(msgs.map((e) => ({ seq: e.pkt.seq, parsed: e.parsed }))));
    };
    const near = (a, b) => typeof a === 'number' && typeof b === 'number' && Math.abs(a - b) <= 1;

    const loginAndRead = async (account) => {
        const client = openClient(ready.gamePort);
        await client.login({ account, slot: 0 });
        await sleep(700);
        const ui = latestUserInfo(client.received);
        assert.ok(ui, 'login(' + account + '): no complete UserInfo received');
        assertNoExpMessages(client.received, 'login(' + account + ')');
        return { client, ui };
    };
    const ensureChar = async (account, name) => {
        const client = openClient(ready.gamePort);
        try {
            const auth = await client.authenticate({ account });
            if (auth.characters.count === 0) await client.createChar({ name, race: 0, sex: 0, classId: 0 });
        } finally {
            client.close();
        }
    };
    const waitForAttackableGremlin = async (client, excludeIds) => {
        const deadline = Date.now() + 8000;
        while (Date.now() < deadline) {
            const deadIds = new Set(excludeIds);
            for (const p of client.received) {
                if (p.name === 'Die' && p.body.length >= 5) deadIds.add(p.body.readUInt32LE(1));
            }
            const seen = new Map();
            for (const p of client.received) {
                if (p.name !== 'NpcInfo') continue;
                const info = parseNpcInfo(p);
                if (!info || info.attackable !== 1 || info.templateId !== GREMLIN_TEMPLATE_ID || deadIds.has(info.objectId)) continue;
                const dist = Math.hypot(info.locX - client.actorLoc.locX, info.locY - client.actorLoc.locY);
                if (dist <= 700) seen.set(info.objectId, { ...info, dist: Math.round(dist) });
            }
            const candidates = [...seen.values()].sort((a, b) => a.dist - b.dist);
            if (candidates.length > 0) return candidates[0];
            await sleep(400);
        }
        const nearby = client.received.filter((p) => p.name === 'NpcInfo').map(parseNpcInfo).filter(Boolean)
            .filter((n) => n.attackable === 1)
            .map((n) => ({ id: n.objectId, templateId: n.templateId, dist: Math.round(Math.hypot(n.locX - client.actorLoc.locX, n.locY - client.actorLoc.locY)) }));
        throw new Error('No live Gremlin (5198) within 700 units of ' + JSON.stringify(client.actorLoc) + '; attackable NpcInfo=' + JSON.stringify(nearby.slice(0, 10)));
    };
    const killTarget = async (client, target) => {
        const seqSel = client.seq;
        client.action(target.objectId, { locX: target.locX, locY: target.locY, locZ: target.locZ });
        await client.packet('DestSelected', { sinceSeq: seqSel, timeoutMs: 3000 });
        const seqAttack = client.seq;
        client.attack(target.objectId, { locX: target.locX, locY: target.locY, locZ: target.locZ });
        let diePkt;
        try {
            diePkt = await client.packet('Die', {
                sinceSeq: seqAttack,
                timeoutMs: 20000,
                match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === target.objectId
            });
        } catch (err) {
            const after = client.receivedAfter(seqAttack);
            const summary = after.map((p) => p.name
                + (p.name === 'Attack' && p.body.length >= 9
                    ? '(atk=' + p.body.readUInt32LE(1) + '->' + p.body.readUInt32LE(5) + ')'
                    : '')
                + (p.name === 'Die' && p.body.length >= 5 ? '(' + p.body.readUInt32LE(1) + ')' : ''));
            const lastUi = latestUserInfo(client.received);
            throw new Error('No Die (0x06) for target ' + JSON.stringify(target)
                + ' from actorLoc ' + JSON.stringify(client.actorLoc)
                + '; actor=' + JSON.stringify(lastUi?.state || null)
                + '; packets after attack=' + JSON.stringify(summary.slice(-30)));
        }
        // Let trailing refresh packets (UserInfo/StatusUpdate/SkillsList/ExStorageMaxCount) land.
        await sleep(1400);
        return { diePkt, window: client.receivedAfter(seqAttack), seqAttack };
    };
    const assertFullStatusUpdate = ({ window, actorId, label, expected, userInfo, afterSeq }) => {
        const candidates = window
            .filter((p) => p.name === 'StatusUpdate')
            .map((p) => ({ pkt: p, parsed: parseStatusUpdate(p) }))
            .filter((e) => e.parsed && e.parsed.objectId === actorId && e.pkt.seq > afterSeq);
        const status = candidates.find((e) => {
            const attrs = Object.fromEntries(e.parsed.attrs.map((a) => [a.id, a.value]));
            return attrs[0x01] === expected.level
                && attrs[0x02] === expected.exp
                && attrs[0x0d] === expected.sp
                && near(attrs[0x09], userInfo.hp) && attrs[0x0a] === userInfo.maxHp
                && near(attrs[0x0b], userInfo.mp) && attrs[0x0c] === userInfo.maxMp;
        });
        assert.ok(status, label + ': expected full player StatusUpdate (0x0e) after seq ' + afterSeq
            + ' with level=' + expected.level + ' exp=' + expected.exp + ' sp=' + expected.sp
            + ' vitals=' + JSON.stringify({ hp: userInfo.hp, maxHp: userInfo.maxHp, mp: userInfo.mp, maxMp: userInfo.maxMp })
            + '; observed='
            + JSON.stringify(candidates.map((e) => ({ seq: e.pkt.seq, attrs: e.parsed.attrs }))));
        const attrs = Object.fromEntries(status.parsed.attrs.map((a) => [a.id, a.value]));
        const present = new Set(Object.keys(attrs).map(Number));
        const missing = FULL_STATUS_ATTRS.filter((id) => !present.has(id));
        assert.strictEqual(missing.length, 0, label + ': StatusUpdate is missing full-refresh attributes '
            + JSON.stringify(missing.map((id) => '0x' + id.toString(16))));
        for (const id of [0x01, 0x02, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x21, 0x22]) {
            assert.strictEqual(typeof attrs[id], 'number', label + ': StatusUpdate attr 0x' + id.toString(16) + ' must be numeric');
        }
        if (typeof userInfo.cp === 'number' && typeof userInfo.maxCp === 'number') {
            // StatusUpdate values are rounded (full-refresh encoder) while UserInfo
            // truncates fractional vitals, so a 1-point CP delta is expected parity;
            // level/exp/sp and the exact level-up HP/MP maxima are asserted above.
            assert.ok(near(attrs[0x21], userInfo.cp), label + ': StatusUpdate cp mismatch; userInfo='
                + JSON.stringify({ cp: userInfo.cp, maxCp: userInfo.maxCp }) + ' attrs=' + JSON.stringify(attrs));
            assert.ok(near(attrs[0x22], userInfo.maxCp), label + ': StatusUpdate maxCp mismatch; userInfo='
                + JSON.stringify({ cp: userInfo.cp, maxCp: userInfo.maxCp }) + ' attrs=' + JSON.stringify(attrs));
        }
        return status;
    };

    try {
        // --- 1. Boot isolated server on ephemeral ports + temp DB.
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        check('boot isolated l2-server', { authPort: ready.authPort, gamePort: ready.gamePort, pid: ready.pid });
        withDb(dbPath, (db) => {
            for (const acc of [KILLER_ACCOUNT, BYSTANDER_ACCOUNT]) {
                db.prepare('INSERT OR IGNORE INTO accounts(username, password) VALUES (?, ?)').run(acc, 'test');
            }
        });

        // Create both characters without entering the world, then seed SQLite exactly.
        await ensureChar(KILLER_ACCOUNT, KILLER_NAME);
        await ensureChar(BYSTANDER_ACCOUNT, BYSTANDER_NAME);
        const killerId = getCharId(dbPath, KILLER_NAME);
        const bystanderId = getCharId(dbPath, BYSTANDER_NAME);
        setCharState(dbPath, killerId, { ...HUNT_SPOT, level: 1, exp: 0, sp: 0, hp: 120, maxHp: 126, mp: 36, maxMp: 38 });
        setCharState(dbPath, bystanderId, { ...SAFE_SPOT, level: 1, exp: 0, sp: 0, hp: 120, maxHp: 126, mp: 36, maxMp: 38 });
        result.evidence.killerId = killerId;
        result.evidence.bystanderId = bystanderId;

        // --- 2. Negative control: bystander is online at a safe spot and never attacks.
        const bystander = await loginAndRead(BYSTANDER_ACCOUNT);
        assert.deepStrictEqual(
            { level: bystander.ui.state.level, exp: bystander.ui.state.exp, sp: bystander.ui.state.sp },
            { level: 1, exp: 0, sp: 0 },
            'Negative control bystander must start at level 1 / exp 0 / sp 0');
        let firstKillTargetId = null;

        // --- 3. Fresh kill: new character idles (no kill -> no EXP), then kills one Gremlin.
        const fresh = await loginAndRead(KILLER_ACCOUNT);
        const freshClient = fresh.client;
        {
            const before = fresh.ui.state;
            assert.deepStrictEqual(
                { level: before.level, exp: before.exp, sp: before.sp },
                { level: 1, exp: 0, sp: 0 },
                'Fresh character must start at level 1 / exp 0 / sp 0');
            await sleep(1200);
            assertNoExpMessages(freshClient.received, 'Fresh character idle before kill');
            check('negative control: idle fresh character gains no EXP');

            await freshClient.packet('NpcInfo', {
                sinceSeq: 0,
                timeoutMs: 5000,
                match: (p) => {
                    const info = parseNpcInfo(p);
                    return Boolean(info && info.attackable === 1 && info.templateId === GREMLIN_TEMPLATE_ID);
                }
            }).catch(() => null);
            await sleep(400);
            const target = await waitForAttackableGremlin(freshClient, new Set());
            firstKillTargetId = target.objectId;
            const expected = expectedProgressAfterKill({
                currentExp: before.exp,
                currentLevel: before.level,
                mob: gremlin,
                table: experience
            });
            assert.deepStrictEqual(
                { level: expected.level, totalExp: expected.totalExp, acceptedExp: expected.acceptedExp, grantedSp: expected.grantedSp },
                { level: FRESH_LEVEL, totalExp: FRESH_EXP, acceptedExp: FRESH_EXP, grantedSp: FRESH_SP },
                'C4 reference fresh-kill expectation drift');

            const kill = await killTarget(freshClient, target);
            const window = kill.window;
            const console95 = consoleEntries(window, 95);
            assert.strictEqual(console95.length, 1,
                'Fresh kill must emit exactly one SystemMessage 95 (earnedExpAndSp), got '
                + JSON.stringify(console95.map((e) => ({ seq: e.pkt.seq, parsed: e.parsed }))));
            assert.deepStrictEqual(console95[0].parsed.args, [{ kind: 1, value: 29 }, { kind: 1, value: 2 }],
                'Fresh-kill SystemMessage 95 args must be [exp=29, sp=2]');
            assert.ok(kill.diePkt.seq < console95[0].pkt.seq, 'Die must precede SystemMessage 95');
            assert.strictEqual(consoleEntries(window, 96).length, 0, 'Fresh kill at 29 EXP must not emit level-up message 96');
            assert.strictEqual(
                window.filter((p) => p.name === 'SocialAction' && parseSocialAction(p)?.action === 15).length, 0,
                'Fresh kill at 29 EXP must not emit SocialAction(15)');

            const userInfo = latestUserInfo(window);
            assert.ok(userInfo, 'Fresh kill must emit a refreshed UserInfo (0x04)');
            assert.ok(console95[0].pkt.seq < userInfo.pkt.seq, 'UserInfo must follow SystemMessage 95');
            assert.deepStrictEqual(
                { level: userInfo.state.level, exp: userInfo.state.exp, sp: userInfo.state.sp },
                { level: 1, exp: 29, sp: 2 },
                'Fresh-kill UserInfo must be level 1 / exp 29 / sp 2');
            const status = assertFullStatusUpdate({
                window,
                actorId: killerId,
                label: 'Fresh kill',
                expected: { level: 1, exp: 29, sp: 2 },
                userInfo: userInfo.state,
                afterSeq: userInfo.pkt.seq
            });
            check('fresh kill: Die -> SystemMessage 95 [29,2] -> UserInfo -> full StatusUpdate', {
                dieSeq: kill.diePkt.seq,
                console95Seq: console95[0].pkt.seq,
                userInfoSeq: userInfo.pkt.seq,
                statusUpdateSeq: status.pkt.seq,
                userInfo: { level: userInfo.state.level, exp: userInfo.state.exp, sp: userInfo.state.sp }
            });

            const freshDb = await waitForCharProgress(dbPath, KILLER_NAME,
                (row) => row.level === 1 && row.exp === 29 && row.sp === 2, 8000);
            assert.deepStrictEqual(
                { level: freshDb?.level, exp: freshDb?.exp, sp: freshDb?.sp },
                { level: 1, exp: 29, sp: 2 },
                'SQLite characters.level/exp/sp after fresh kill');
            check('fresh kill persisted to SQLite characters.exp/sp/level', { level: freshDb.level, exp: freshDb.exp, sp: freshDb.sp });

            await sleep(600);
            assertNoExpMessages(bystander.client.received, 'Bystander (no kill)');
            const bystanderUi = latestUserInfo(bystander.client.received);
            assert.deepStrictEqual(
                { level: bystanderUi.state.level, exp: bystanderUi.state.exp, sp: bystanderUi.state.sp },
                { level: 1, exp: 0, sp: 0 },
                'Bystander must not gain EXP from another character kill');
            const bystanderDb = getCharProgress(dbPath, BYSTANDER_NAME);
            assert.deepStrictEqual(
                { level: bystanderDb.level, exp: bystanderDb.exp, sp: bystanderDb.sp },
                { level: 1, exp: 0, sp: 0 },
                'Bystander SQLite characters.exp/sp/level must stay 1/0/0');
            check('negative control: bystander online during kill gains no EXP');
            result.evidence.freshKill = {
                dieSeq: kill.diePkt.seq,
                target: { objectId: target.objectId, locX: target.locX, locY: target.locY, locZ: target.locZ },
                console95: console95[0].parsed,
                userInfo: userInfo.state,
                statusUpdateSeq: status.pkt.seq,
                db: { level: freshDb.level, exp: freshDb.exp, sp: freshDb.sp }
            };
            await freshClient.logoutAndClose();
        }
        await bystander.client.logoutAndClose();

        // --- 4. Relogin persistence after the fresh kill.
        const reloginFresh = await loginAndRead(KILLER_ACCOUNT);
        assert.deepStrictEqual(
            { level: reloginFresh.ui.state.level, exp: reloginFresh.ui.state.exp, sp: reloginFresh.ui.state.sp },
            { level: 1, exp: 29, sp: 2 },
            'Relogin must restore level 1 / exp 29 / sp 2');
        await reloginFresh.client.logoutAndClose();
        check('relogin restored level 1 / exp 29 / sp 2');
        result.evidence.reloginFresh = { level: reloginFresh.ui.state.level, exp: reloginFresh.ui.state.exp, sp: reloginFresh.ui.state.sp };

        // --- 5. Level-up crossing: seed 50 EXP offline, one Gremlin kill => 79 EXP, level 2.
        setCharState(dbPath, killerId, { ...HUNT_SPOT, level: 1, exp: LEVEL_UP_SEED_EXP, sp: 0, hp: 120, maxHp: 126, mp: 36, maxMp: 38 });
        const levelSession = await loginAndRead(KILLER_ACCOUNT);
        const levelClient = levelSession.client;
        {
            const before = levelSession.ui.state;
            assert.deepStrictEqual(
                { level: before.level, exp: before.exp, sp: before.sp },
                { level: 1, exp: LEVEL_UP_SEED_EXP, sp: 0 },
                'Seeded level-up character must enter at level 1 / exp 50 / sp 0');
            await levelClient.packet('NpcInfo', {
                sinceSeq: 0,
                timeoutMs: 5000,
                match: (p) => {
                    const info = parseNpcInfo(p);
                    return Boolean(info && info.attackable === 1 && info.templateId === GREMLIN_TEMPLATE_ID);
                }
            }).catch(() => null);
            await sleep(400);
            const knownDead = new Set([firstKillTargetId]);
            const expected = expectedProgressAfterKill({
                currentExp: before.exp,
                currentLevel: before.level,
                mob: gremlin,
                table: experience
            });
            assert.deepStrictEqual(
                { level: expected.level, totalExp: expected.totalExp, acceptedExp: expected.acceptedExp, grantedSp: expected.grantedSp },
                { level: LEVEL_UP_LEVEL, totalExp: LEVEL_UP_EXP, acceptedExp: 29, grantedSp: LEVEL_UP_SP },
                'C4 reference level-up expectation drift');
            const target = await waitForAttackableGremlin(levelClient, knownDead);
            result.evidence.levelUpTarget = { ...target, excluded: [firstKillTargetId] };
            const kill = await killTarget(levelClient, target);
            const window = kill.window;

            const console95 = consoleEntries(window, 95);
            assert.strictEqual(console95.length, 1,
                'Level-up kill must emit exactly one SystemMessage 95, got '
                + JSON.stringify(console95.map((e) => ({ seq: e.pkt.seq, parsed: e.parsed }))));
            assert.deepStrictEqual(console95[0].parsed.args, [{ kind: 1, value: 29 }, { kind: 1, value: 2 }],
                'Level-up SystemMessage 95 args must be [exp=29, sp=2]');
            const console96 = consoleEntries(window, 96);
            assert.strictEqual(console96.length, 1,
                'Level-up kill must emit exactly one SystemMessage 96 (levelUp), got '
                + JSON.stringify(console96.map((e) => ({ seq: e.pkt.seq, parsed: e.parsed }))));

            const socials = window
                .filter((p) => p.name === 'SocialAction')
                .map((p) => ({ pkt: p, parsed: parseSocialAction(p) }))
                .filter((e) => e.parsed && e.parsed.action === 15);
            assert.ok(socials.length >= 1, 'Level-up kill must emit SocialAction(15)');
            const social = socials.find((e) => e.parsed.id === killerId || e.parsed.id === levelClient.actorId) || socials[0];
            assert.ok(kill.diePkt.seq < console95[0].pkt.seq, 'Die must precede SystemMessage 95');
            assert.ok(console95[0].pkt.seq < social.pkt.seq && social.pkt.seq < console96[0].pkt.seq,
                'Expected order 95 -> SocialAction(15) -> 96');

            const userInfo = latestUserInfo(window);
            assert.ok(userInfo, 'Level-up kill must emit a refreshed UserInfo (0x04)');
            assert.ok(console96[0].pkt.seq < userInfo.pkt.seq, 'UserInfo must follow level-up SystemMessage 96');
            assert.deepStrictEqual(
                {
                    level: userInfo.state.level, exp: userInfo.state.exp, sp: userInfo.state.sp,
                    maxHp: userInfo.state.maxHp, hp: userInfo.state.hp,
                    maxMp: userInfo.state.maxMp, mp: userInfo.state.mp
                },
                {
                    level: 2, exp: 79, sp: 2,
                    maxHp: LEVEL_UP_MAX_HP, hp: LEVEL_UP_MAX_HP,
                    maxMp: LEVEL_UP_MAX_MP, mp: LEVEL_UP_MAX_MP
                },
                'Level-up UserInfo must be level 2 / exp 79 / sp 2 with full Lv2 vitals');

            const skillsList = window.filter((p) => p.name === 'SkillsList');
            assert.ok(skillsList.length >= 1, 'Level-up must emit SkillsList (0x58)');
            assert.ok(skillsList[0].seq > userInfo.pkt.seq, 'SkillsList must follow the level-up UserInfo');
            const exStorage = window.filter((p) => p.name === 'ExStorageMaxCount');
            assert.ok(exStorage.length >= 1, 'Level-up must emit ExStorageMaxCount (0xfe 0x2e)');
            assert.ok(exStorage[0].seq > skillsList[0].seq, 'ExStorageMaxCount must follow SkillsList');

            const status = assertFullStatusUpdate({
                window,
                actorId: killerId,
                label: 'Level-up kill',
                expected: { level: 2, exp: 79, sp: 2 },
                userInfo: userInfo.state,
                afterSeq: exStorage[0].seq
            });
            check('level-up kill: 95 -> SocialAction(15) -> 96 -> UserInfo(2/79/2, 145/45) -> SkillsList -> ExStorageMaxCount -> full StatusUpdate', {
                dieSeq: kill.diePkt.seq,
                console95Seq: console95[0].pkt.seq,
                socialSeq: social.pkt.seq,
                console96Seq: console96[0].pkt.seq,
                userInfoSeq: userInfo.pkt.seq,
                skillsListSeq: skillsList[0].seq,
                exStorageSeq: exStorage[0].seq,
                statusUpdateSeq: status.pkt.seq
            });

            const levelDb = await waitForCharProgress(dbPath, KILLER_NAME,
                (row) => row.level === 2 && row.exp === 79 && row.sp === 2, 8000);
            assert.deepStrictEqual(
                { level: levelDb?.level, exp: levelDb?.exp, sp: levelDb?.sp },
                { level: 2, exp: 79, sp: 2 },
                'SQLite characters.level/exp/sp after level-up');
            check('level-up persisted to SQLite characters.exp/sp/level', { level: levelDb.level, exp: levelDb.exp, sp: levelDb.sp });
            result.evidence.levelUp = {
                dieSeq: kill.diePkt.seq,
                console95: console95[0].parsed,
                socialAction: social.parsed,
                console96: console96[0].parsed,
                userInfo: userInfo.state,
                skillsListSeq: skillsList[0].seq,
                exStorageSeq: exStorage[0].seq,
                statusUpdateSeq: status.pkt.seq,
                db: { level: levelDb.level, exp: levelDb.exp, sp: levelDb.sp }
            };
            await levelClient.logoutAndClose();
        }

        // --- 6. Relogin persistence after level-up.
        const reloginLevel = await loginAndRead(KILLER_ACCOUNT);
        assert.deepStrictEqual(
            { level: reloginLevel.ui.state.level, exp: reloginLevel.ui.state.exp, sp: reloginLevel.ui.state.sp },
            { level: 2, exp: 79, sp: 2 },
            'Relogin must restore level 2 / exp 79 / sp 2');
        await reloginLevel.client.logoutAndClose();
        check('relogin restored level 2 / exp 79 / sp 2');
        result.evidence.reloginLevel = { level: reloginLevel.ui.state.level, exp: reloginLevel.ui.state.exp, sp: reloginLevel.ui.state.sp };

        // --- 7. Restart persistence: clean stop, relaunch on the same temp DB, login again.
        const cleanShutdown = await stopServer(proc, {
            strict: true,
            label: 'clean restart',
            logTail: () => logs.text.slice(-1500)
        });
        result.evidence.cleanShutdown = cleanShutdown;
        check('clean shutdown exited with code 0 (no SIGTERM/SIGKILL fallback)', cleanShutdown);
        proc = null;
        try { fs.unlinkSync(readyFile); } catch (_) { /* not present */ }
        await sleep(300);
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        check('clean restart on the same database', { authPort: ready.authPort, gamePort: ready.gamePort, pid: ready.pid });
        const afterRestart = await loginAndRead(KILLER_ACCOUNT);
        assert.deepStrictEqual(
            { level: afterRestart.ui.state.level, exp: afterRestart.ui.state.exp, sp: afterRestart.ui.state.sp },
            { level: 2, exp: 79, sp: 2 },
            'Restart must restore level 2 / exp 79 / sp 2 from SQLite');
        const restartDb = getCharProgress(dbPath, KILLER_NAME);
        assert.deepStrictEqual(
            { level: restartDb.level, exp: restartDb.exp, sp: restartDb.sp },
            { level: 2, exp: 79, sp: 2 },
            'SQLite characters.level/exp/sp must persist across restart');
        await afterRestart.client.logoutAndClose();
        check('restart restored level 2 / exp 79 / sp 2 and SQLite row');
        result.evidence.restart = {
            userInfo: { level: afterRestart.ui.state.level, exp: afterRestart.ui.state.exp, sp: afterRestart.ui.state.sp },
            db: { level: restartDb.level, exp: restartDb.exp, sp: restartDb.sp }
        };

        result.ok = true;
    } catch (err) {
        result.error = err && err.message ? err.message : String(err);
        if (err && err.stack) result.errorStack = err.stack;
        result.serverLogTail = logs.text.slice(-3000);
        if (!opts.json) console.error('[FAIL] ' + result.error);
        if (!opts.json && result.serverLogTail) console.error('--- l2-server log tail ---\n' + result.serverLogTail);
    } finally {
        for (const client of openClients) {
            try { client.close(); } catch (_) { /* already closed */ }
        }
        await stopServer(proc);
        try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch (_) { /* temp cleanup best effort */ }
    }

    if (opts.json) {
        console.log(JSON.stringify(result, null, 2));
    } else if (result.ok) {
        say('GREEN: live EXP smoke passed (fresh kill 29/2, level-up 2/79/2, negative control, relogin, restart)');
    } else {
        say('RED: live EXP smoke failed');
    }
    process.exitCode = result.ok ? 0 : 1;
}

main().catch((err) => {
    console.error(err && err.stack ? err.stack : String(err));
    process.exitCode = 1;
});
