#!/usr/bin/env node
'use strict';

/**
 * Live multi-client party & player-to-player trade regression smoke test.
 *
 * Boots an isolated native l2-server on ephemeral ports with a throwaway SQLite
 * database and drives the real C4 GameServer protocol with several vendored
 * headless clients. Covers TON14/L2Solo#285 (player party invite/answer/oust/leave/dismiss,
 * party HUD windows, party chat, party EXP/SP split, party quest kill credit,
 * relogin cleanup) and TON14/L2Solo#189 (player-to-player trade request/accept/decline,
 * escrow add, confirm/cancel, range/safety guards, atomic settlement and
 * persistence).
 *
 * Usage:
 *   node scripts/live-party-trade-smoke.js [--binary <path>] [--data-dir <path>]
 *                                         [--json] [--timeout-ms <ms>]
 *
 * Exit code 0 = GREEN, 1 = RED. Never touches a running server or live database.
 */

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { TcpPlayerClient } = require('./lib/c4-client/tcp-player-client');
const parsers = require('./lib/c4-client/headless-parsers');

const REPO_ROOT = path.resolve(__dirname, '..');
const GREMLIN_TEMPLATE_ID = 5198;
const WOLF_TEMPLATE_ID = 120;
const WOLF_PELT_ID = 702;
const ADENA_ID = 57;
const LESSER_HEALING_POTION_ID = 1060;
const D_GRADE_SOULSHOT_ID = 1463;
const HUNT_SPOT = { x: -71338, y: 258271, z: -3104 };
const SAFE_SPOT = { x: -81392, y: 243424, z: -3720 };
const WOLF_SPOT = { x: -82550, y: 250150, z: -3700 };
const FAR_OFFSET = 4000;

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: null,
        json: false,
        timeoutMs: 5000
    };
    for (let i = 0; i < argv.length; i += 1) {
        const arg = argv[i];
        const next = () => { if (i + 1 >= argv.length) throw new Error('Missing value for ' + arg); i += 1; return argv[i]; };
        if (arg === '--binary') opts.binary = path.resolve(next());
        else if (arg === '--data-dir') opts.dataDir = path.resolve(next());
        else if (arg === '--json') opts.json = true;
        else if (arg === '--timeout-ms') opts.timeoutMs = Number(next());
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node scripts/live-party-trade-smoke.js [--binary <path>] [--data-dir <path>] [--json] [--timeout-ms <ms>]');
            process.exit(0);
        } else throw new Error('Unknown option: ' + arg);
    }
    if (!Number.isFinite(opts.timeoutMs) || opts.timeoutMs < 500) throw new Error('Invalid --timeout-ms');
    return opts;
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// ---------------------------------------------------------------------------
// SQLite helpers
// ---------------------------------------------------------------------------

function withDb(dbPath, fn) {
    const db = new DatabaseSync(dbPath);
    try { db.exec('PRAGMA busy_timeout = 5000;'); return fn(db); } finally { db.close(); }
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
        const row = db.prepare('SELECT id, name, level, exp, sp, hp, maxHp, mp, maxMp FROM characters WHERE name = ?').get(name);
        if (!row) return null;
        return { id: Number(row.id), name: row.name, level: Number(row.level), exp: Number(row.exp), sp: Number(row.sp), hp: Number(row.hp), maxHp: Number(row.maxHp), mp: Number(row.mp), maxMp: Number(row.maxMp) };
    });
}

async function waitForCharProgress(dbPath, name, predicate, timeoutMs = 8000) {
    const deadline = Date.now() + timeoutMs;
    let last = null;
    while (Date.now() < deadline) {
        try { last = getCharProgress(dbPath, name); } catch (_) { last = null; }
        if (last && predicate(last)) return last;
        await sleep(150);
    }
    return last;
}

function setCharState(dbPath, charId, state) {
    withDb(dbPath, (db) => {
        db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ?, level = ?, exp = ?, sp = ?, hp = ?, maxHp = ?, mp = ?, maxMp = ? WHERE id = ?')
            .run(state.x, state.y, state.z, state.level, state.exp, state.sp, state.hp, state.maxHp, state.mp, state.maxMp, charId);
    });
}

function insertItem(dbPath, charId, selfId, name, amount, opts = {}) {
    withDb(dbPath, (db) => {
        db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, ?, 0, ?, ?, ?)')
            .run(selfId, name, amount, opts.equipped ? 1 : 0, opts.slot || 0, charId);
    });
}

function seedQuestStarted(dbPath, charId, questId, vars) {
    withDb(dbPath, (db) => {
        db.prepare('INSERT INTO character_quests (characterId, questId, state, variables) VALUES (?, ?, ?, ?)')
            .run(charId, questId, 'started', JSON.stringify(vars));
    });
}

function queryItemAmount(dbPath, charId, selfId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT COALESCE(SUM(amount), 0) AS total FROM items WHERE characterId = ? AND selfId = ?').get(charId, selfId);
        return Number(row ? row.total : 0);
    });
}

function queryItemRows(dbPath, charId, selfId) {
    return withDb(dbPath, (db) => db.prepare('SELECT id, selfId, amount, equipped FROM items WHERE characterId = ? AND selfId = ? ORDER BY id').all(charId, selfId).map((r) => ({ id: Number(r.id), selfId: Number(r.selfId), amount: Number(r.amount), equipped: Number(r.equipped) })));
}

function queryItemObjectId(dbPath, charId, selfId) {
    const rows = withDb(dbPath, (db) => db.prepare('SELECT id, amount FROM items WHERE characterId = ? AND selfId = ? AND equipped = 0 ORDER BY id').all(charId, selfId));
    assert.ok(rows.length > 0, 'expected item ' + selfId + ' for character ' + charId);
    return Number(rows[0].id);
}

function queryQuest(dbPath, charId, questId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT state, variables FROM character_quests WHERE characterId = ? AND questId = ?').get(charId, questId);
        if (!row) return null;
        let vars = {};
        try { vars = JSON.parse(row.variables || '{}'); } catch (_) { vars = {}; }
        return { state: row.state, vars };
    });
}

// ---------------------------------------------------------------------------
// C4 packet parsers local to this smoke test
// ---------------------------------------------------------------------------

function readUcs2ZAt(buf, offset) {
    let end = offset;
    while (end + 1 < buf.length && !(buf[end] === 0 && buf[end + 1] === 0)) end += 2;
    return { value: buf.subarray(offset, end).toString('utf16le'), next: Math.min(buf.length, end + 2) };
}

function parseAskForTeamUp(pkt) {
    const b = pkt.body;
    assert.equal(b[0], 0x39, 'AskForTeamUp opcode');
    const name = readUcs2ZAt(b, 1);
    return { name: name.value, distribution: b.readInt32LE(name.next) };
}

function parseJoinParty(pkt) {
    const b = pkt.body;
    assert.equal(b[0], 0x3a, 'JoinParty opcode');
    return { response: b.readInt32LE(1) };
}

function parseSpeak(pkt) {
    const b = pkt.body;
    assert.equal(b[0], 0x4a, 'Speak opcode');
    const speakerId = b.readInt32LE(1);
    const type = b.readInt32LE(5);
    const speaker = readUcs2ZAt(b, 9);
    const text = readUcs2ZAt(b, speaker.next);
    return { speakerId, type, speaker: speaker.value, text: text.value };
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
        if (kind === 0) { const text = readUcs2ZAt(b, off); args.push({ kind, value: text.value }); off = text.next; }
        else if (kind === 1 || kind === 2 || kind === 3) { args.push({ kind, value: b.readInt32LE(off) }); off += 4; }
        else if (kind === 4) { args.push({ kind, value: [b.readInt32LE(off), b.readInt32LE(off + 4)] }); off += 8; }
        else if (kind === 7) { args.push({ kind, value: [b.readInt32LE(off), b.readInt32LE(off + 4), b.readInt32LE(off + 8)] }); off += 12; }
        else { args.push({ kind, value: null }); break; }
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
        objectId, name: name.value, race: b.readInt32LE(off), sex: b.readInt32LE(off + 4), classId: b.readInt32LE(off + 8),
        level: b.readInt32LE(off + 12), exp: b.readInt32LE(off + 16), maxHp: b.readInt32LE(off + 44), hp: b.readInt32LE(off + 48),
        maxMp: b.readInt32LE(off + 52), mp: b.readInt32LE(off + 56), sp: b.readInt32LE(off + 60)
    };
}

function parseStatusUpdate(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 9 || b[0] !== 0x0e) return null;
    const objectId = b.readUInt32LE(1);
    const count = b.readInt32LE(5);
    const attrs = [];
    for (let i = 0; i < count && 9 + i * 8 + 8 <= b.length; i += 1) attrs.push({ id: b.readInt32LE(9 + i * 8), value: b.readInt32LE(13 + i * 8) });
    return { objectId, attrs };
}

function parseNpcInfo(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 25 || b[0] !== 0x16) return null;
    return { objectId: b.readUInt32LE(1), templateId: b.readUInt32LE(5) - 1000000, attackable: b.readInt32LE(9), locX: b.readInt32LE(13), locY: b.readInt32LE(17), locZ: b.readInt32LE(21) };
}

// ---------------------------------------------------------------------------
// Server lifecycle
// ---------------------------------------------------------------------------

function buildIni(dbPath) {
    return [
        '[Database]', 'path = ' + dbPath,
        '[AuthServer]', 'hostname = 127.0.0.1', 'port = 0',
        '[GameServer]', 'hostname = 127.0.0.1', 'port = 0', 'allowDirectZeroAuth = true',
        '[WorldObserver]', 'enabled = false',
        '[BotPopulation]', 'enabled = false',
        '[ClanSimulation]', 'enabled = false',
        '[Sieges]', 'enabled = false',
        '[ClanWars]', 'enabled = false',
        '[SevenSigns]', 'enabled = false',
        '[General]', 'maxLevel = 78', 'progressionPreset = x1', 'expRate = 1.0', 'spRate = 1.0', ''
    ].join('\n');
}

function spawnServer(opts, paths, logs) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof'];
    if (opts.dataDir) args.push('--data-dir', opts.dataDir);
    const env = { ...process.env, L2NODE_CONFIG_FILE: paths.iniPath, L2NODE_SHARED_CONFIG_FILE: '' };
    const proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
    proc.stdin?.on('error', () => {});
    proc.stdout.on('data', (chunk) => { logs.text += chunk.toString(); });
    proc.stderr.on('data', (chunk) => { logs.text += chunk.toString(); });
    return proc;
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 30000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (proc.exitCode !== null || proc.signalCode !== null) throw new Error('l2-server exited before ready: ' + logs.text.slice(-800));
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0 && Number.isInteger(ready.gamePort) && ready.gamePort > 0) return ready;
        } catch (_) { /* not ready */ }
        await sleep(100);
    }
    throw new Error('l2-server did not become ready in ' + timeoutMs + 'ms: ' + logs.text.slice(-800));
}

async function stopServer(proc, { strict = false, label = 'clean shutdown', logTail = null } = {}) {
    if (!proc) return null;
    const exited = () => proc.exitCode !== null || proc.signalCode !== null;
    if (!exited()) {
        try { if (proc.stdin && !proc.stdin.destroyed) { proc.stdin.write('quit\n'); proc.stdin.end(); } } catch (_) { /* ignore */ }
        let deadline = Date.now() + 15000;
        while (!exited() && Date.now() < deadline) await sleep(100);
        if (!exited()) { try { proc.kill('SIGTERM'); } catch (_) { /* ignore */ } deadline = Date.now() + 3000; while (!exited() && Date.now() < deadline) await sleep(100); }
        if (!exited()) { try { proc.kill('SIGKILL'); } catch (_) { /* ignore */ } await sleep(300); }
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
// Main scenario
// ---------------------------------------------------------------------------

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    const result = { ok: false, binary: opts.binary, checks: [], evidence: {}, error: null };
    const check = (name, detail) => { result.checks.push({ name, ok: true, ...(detail ? { detail } : {}) }); if (!opts.json) console.log('[PASS] ' + name + (detail ? ' ' + JSON.stringify(detail) : '')); };
    const say = (line) => { if (!opts.json) console.log(line); };
    if (!fs.existsSync(opts.binary)) {
        result.error = 'Native binary not found: ' + opts.binary;
        if (opts.json) console.log(JSON.stringify(result, null, 2)); else console.error('[FAIL] ' + result.error);
        process.exitCode = 1; return;
    }

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-live-party-trade-'));
    const dbPath = path.join(tmpDir, 'nodel2.sqlite');
    const iniPath = path.join(tmpDir, 'isolated.ini');
    const readyFile = path.join(tmpDir, 'ready.json');
    const paths = { dbPath, iniPath, readyFile };
    fs.writeFileSync(iniPath, buildIni(dbPath));
    const logs = { text: '' };
    let proc = null;
    let ready = null;
    const openClients = [];
    const openClient = () => { const client = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs }); openClients.push(client); return client; };

    const latestUserInfo = (entries) => {
        for (let i = entries.length - 1; i >= 0; i -= 1) {
            if (entries[i].name !== 'UserInfo') continue;
            const state = parseUserInfoState(entries[i]);
            if (state && !state.truncated) return { pkt: entries[i], state };
        }
        return null;
    };
    const consoleEntries = (entries, textId) => entries.filter((p) => p.name === 'SystemMessage').map((p) => ({ pkt: p, parsed: parseConsoleText(p) })).filter((e) => e.parsed && (textId === undefined || e.parsed.textId === textId));
    const ops = (client, sinceSeq) => client.receivedAfter(sinceSeq).map((p) => p.name);

    const ensureChar = async (account, name) => {
        const client = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs });
        try {
            const auth = await client.authenticate({ account });
            if (auth.characters.count === 0) await client.createChar({ name, race: 0, sex: 0, classId: 0 });
        } finally { client.close(); }
    };
    const loginAs = async (account) => {
        const client = openClient();
        await client.login({ account, slot: 0 });
        await sleep(700);
        const ui = latestUserInfo(client.received);
        assert.ok(ui, 'login(' + account + '): no complete UserInfo');
        return { client, actorId: client.actorId, ui };
    };
    const teleport = async (client, spot) => {
        client.bypass('admin-teleport ' + spot.x + ' ' + spot.y + ' ' + spot.z);
        await sleep(1300);
    };
    const setLevel = async (client, level) => {
        client.bypass('admin-set-level ' + level);
        await sleep(700);
    };
    const waitForMob = async (client, templateId, excludeIds = [], timeoutMs = 10000, maxDist = 700) => {
        const deadline = Date.now() + timeoutMs;
        while (Date.now() < deadline) {
            const dead = new Set(excludeIds);
            for (const p of client.received) if (p.name === 'Die' && p.body.length >= 5) dead.add(p.body.readUInt32LE(1));
            const seen = new Map();
            for (const p of client.received) {
                if (p.name !== 'NpcInfo') continue;
                const info = parseNpcInfo(p);
                if (!info || info.attackable !== 1 || info.templateId !== templateId || dead.has(info.objectId)) continue;
                const dist = Math.hypot(info.locX - client.actorLoc.locX, info.locY - client.actorLoc.locY);
                if (dist <= maxDist) seen.set(info.objectId, { ...info, dist: Math.round(dist) });
            }
            const candidates = [...seen.values()].sort((a, b) => a.dist - b.dist);
            if (candidates.length > 0) return candidates[0];
            await sleep(400);
        }
        throw new Error('No live attackable template ' + templateId + ' within ' + maxDist + ' of actorLoc ' + JSON.stringify(client.actorLoc));
    };
    const killMob = async (client, target) => {
        const seqSel = client.seq;
        client.action(target.objectId, { locX: target.locX, locY: target.locY, locZ: target.locZ });
        await client.packet('DestSelected', { sinceSeq: seqSel, timeoutMs: 3000 });
        const seqAttack = client.seq;
        client.attack(target.objectId, { locX: target.locX, locY: target.locY, locZ: target.locZ });
        const die = await client.packet('Die', { sinceSeq: seqAttack, timeoutMs: 25000, match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === target.objectId });
        await sleep(1600);
        return { die, seqAttack, window: client.receivedAfter(seqAttack) };
    };

    try {
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        check('boot isolated l2-server', { authPort: ready.authPort, gamePort: ready.gamePort, pid: ready.pid });
        withDb(dbPath, (db) => { for (let i = 1; i <= 7; i += 1) db.prepare('INSERT OR IGNORE INTO accounts(username, password) VALUES (?, ?)').run('headless_' + i, 'test'); });
        const CHARS = [['headless_1', 'PartyOne'], ['headless_2', 'PartyTwo'], ['headless_3', 'PartyThree'], ['headless_4', 'QuestOne'], ['headless_5', 'QuestTwo'], ['headless_6', 'TradeOne'], ['headless_7', 'TradeTwo']];
        for (const [account, name] of CHARS) await ensureChar(account, name);
        const ids = {};
        for (const [, name] of CHARS) ids[name] = getCharId(dbPath, name);
        const fresh = { level: 1, exp: 0, sp: 0, hp: 120, maxHp: 126, mp: 36, maxMp: 38 };
        for (const name of ['PartyOne', 'PartyTwo', 'PartyThree']) setCharState(dbPath, ids[name], { ...HUNT_SPOT, ...fresh });
        for (const name of ['QuestOne', 'QuestTwo']) {
            setCharState(dbPath, ids[name], { ...WOLF_SPOT, ...fresh });
            insertItem(dbPath, ids[name], WOLF_PELT_ID, 'Wolf Pelt', 39);
            seedQuestStarted(dbPath, ids[name], 258, { cond: '1', revision: '0' });
        }
        for (const name of ['TradeOne', 'TradeTwo']) setCharState(dbPath, ids[name], { ...SAFE_SPOT, ...fresh });
        // TradeOne: 100 Adena, 10 Lesser Healing Potion, 10 D-grade Soulshot; TradeTwo: 50 Adena, 5 Potions.
        insertItem(dbPath, ids.TradeOne, ADENA_ID, 'Adena', 100);
        insertItem(dbPath, ids.TradeOne, LESSER_HEALING_POTION_ID, 'Lesser Healing Potion', 10);
        insertItem(dbPath, ids.TradeOne, D_GRADE_SOULSHOT_ID, 'Soulshot: D-Grade', 10);
        insertItem(dbPath, ids.TradeTwo, ADENA_ID, 'Adena', 50);
        insertItem(dbPath, ids.TradeTwo, LESSER_HEALING_POTION_ID, 'Lesser Healing Potion', 5);
        result.evidence.characterIds = ids;

        // =====================================================================
        // 1. Player party state: invite / answer / HUD / chat / oust / leave
        // =====================================================================
        say('--- party lifecycle ---');
        const A = await loginAs('headless_1');
        const B = await loginAs('headless_2');
        const C = await loginAs('headless_3');
        assert.equal(A.actorId, ids.PartyOne);
        const A_ID = A.actorId; const B_ID = B.actorId; const C_ID = C.actorId;
        await sleep(1200);

        // Invite A -> B with distribution 2.
        const seqB0 = B.client.seq;
        A.client.askForTeamUp('PartyTwo', 2);
        const askPkt = await B.client.packet('AskForTeamUp', { sinceSeq: seqB0 });
        const ask = parseAskForTeamUp(askPkt);
        assert.equal(ask.name, 'PartyOne'); assert.equal(ask.distribution, 2);
        check('invite: target receives AskForTeamUp(0x39) with requestor name and distribution', ask);

        // Accept: B -> JoinParty(1) + WindowAll; A -> WindowAdd + JoinParty(1).
        const seqA1 = A.client.seq; const seqB1 = B.client.seq;
        B.client.answerForTeamUp(1);
        const bAllPkt = await B.client.packet('PartySmallWindowAll', { sinceSeq: seqB1 });
        const aAddPkt = await A.client.packet('PartySmallWindowAdd', { sinceSeq: seqA1 });
        await A.client.packet('JoinParty', { sinceSeq: seqA1 });
        await sleep(500);
        const bAll = parsers.parsePartySmallWindowAll(bAllPkt);
        const aAdd = parsers.parsePartySmallWindowAdd(aAddPkt);
        const aJoin = parseJoinParty(A.client.receivedAfter(seqA1).find((p) => p.name === 'JoinParty'));
        assert.equal(aJoin.response, 1, 'requestor gets JoinParty(1)');
        assert.equal(bAll.leaderId, A_ID); assert.equal(bAll.distribution, 2);
        assert.equal(bAll.count, 1, 'PartySmallWindowAll excludes the receiver');
        assert.deepEqual(bAll.members.map((m) => m.name), ['PartyOne']);
        assert.equal(aAdd.leaderId, A_ID); assert.equal(aAdd.distribution, 2);
        assert.equal(aAdd.member.id, B_ID); assert.equal(aAdd.member.name, 'PartyTwo');
        assert.equal(aAdd.member.level, 1); assert.equal(aAdd.member.classId, 0);
        assert.ok(aAdd.member.maxHp > 0 && aAdd.member.hp > 0, 'member row carries live vitals');
        const aPos = parsers.parsePartyMemberPosition(A.client.receivedAfter(seqA1).find((p) => p.name === 'PartyMemberPosition'));
        assert.ok(aPos && aPos.count === 2, 'PartyMemberPosition includes both members');
        assert.deepEqual(aPos.members.map((m) => m.id).sort(), [A_ID, B_ID].sort());
        assert.ok(!ops(A.client, seqA1).includes('ActionFailed'));
        assert.ok(!ops(B.client, seqB1).includes('ActionFailed'));
        check('accept: JoinParty(1), PartySmallWindowAll(excludes self), PartySmallWindowAdd and PartyMemberPosition', { bAll: { leaderId: bAll.leaderId, distribution: bAll.distribution, members: bAll.members.map((m) => m.name) }, aAdd: { id: aAdd.member.id, name: aAdd.member.name, level: aAdd.member.level } });

        // Declines and guards.
        const seqCAsk = C.client.seq;
        A.client.askForTeamUp('PartyThree', 2);
        await C.client.packet('AskForTeamUp', { sinceSeq: seqCAsk });
        const seqADecline = A.client.seq;
        C.client.answerForTeamUp(0);
        const declinePkt = await A.client.packet('JoinParty', { sinceSeq: seqADecline });
        assert.equal(parseJoinParty(declinePkt).response, 0, 'decline forwards JoinParty(0)');
        await sleep(300);
        assert.ok(!C.client.receivedAfter(seqCAsk).some((p) => p.name === 'PartySmallWindowAll'), 'declined target gets no party window');
        check('decline: requestor receives JoinParty(0), target receives no party window');

        // Non-leader cannot invite; already-in-party target cannot be invited.
        const seqBInvite = B.client.seq;
        B.client.askForTeamUp('PartyThree', 0);
        await B.client.packet('ActionFailed', { sinceSeq: seqBInvite });
        const seqAInviteInParty = A.client.seq;
        A.client.askForTeamUp('PartyTwo', 0);
        await A.client.packet('ActionFailed', { sinceSeq: seqAInviteInParty });
        check('invite guards: non-leader and already-in-party target both ActionFailed');

        // Re-invite C and accept -> 3-member party.
        const seqCAsk2 = C.client.seq; const seqA2 = A.client.seq; const seqB2 = B.client.seq;
        A.client.askForTeamUp('PartyThree', 2);
        await C.client.packet('AskForTeamUp', { sinceSeq: seqCAsk2 });
        C.client.answerForTeamUp(1);
        await C.client.packet('PartySmallWindowAll', { sinceSeq: seqCAsk2 });
        const aAddC = await A.client.packet('PartySmallWindowAdd', { sinceSeq: seqA2 });
        const bAddC = await B.client.packet('PartySmallWindowAdd', { sinceSeq: seqB2 });
        await A.client.packet('JoinParty', { sinceSeq: seqA2 });
        await sleep(400);
        assert.equal(parsers.parsePartySmallWindowAdd(aAddC).member.name, 'PartyThree');
        assert.equal(parsers.parsePartySmallWindowAdd(bAddC).member.name, 'PartyThree');
        const cAllPkt = C.client.receivedAfter(seqCAsk2).find((p) => p.name === 'PartySmallWindowAll');
        const cAll = parsers.parsePartySmallWindowAll(cAllPkt);
        assert.equal(cAll.leaderId, A_ID); assert.equal(cAll.count, 2);
        assert.deepEqual(cAll.members.map((m) => m.name).sort(), ['PartyOne', 'PartyTwo']);
        check('third member joins: existing members get PartySmallWindowAdd, new member gets PartySmallWindowAll with 2 members');

        // Party chat: all three members receive Speak type 3.
        const seqChatA = A.client.seq; const seqChatB = B.client.seq; const seqChatC = C.client.seq;
        B.client.say('party hello', 3);
        await A.client.packet('Speak', { sinceSeq: seqChatA, match: (p) => parseSpeak(p).text === 'party hello' });
        await C.client.packet('Speak', { sinceSeq: seqChatC, match: (p) => parseSpeak(p).text === 'party hello' });
        await B.client.packet('Speak', { sinceSeq: seqChatB, match: (p) => parseSpeak(p).text === 'party hello' });
        const chat = parseSpeak(A.client.receivedAfter(seqChatA).find((p) => p.name === 'Speak' && parseSpeak(p).text === 'party hello'));
        assert.deepEqual({ speakerId: chat.speakerId, type: chat.type, speaker: chat.speaker, text: chat.text }, { speakerId: B_ID, type: 3, speaker: 'PartyTwo', text: 'party hello' });
        check('party chat: Speak(3) relayed to every party member including speaker', chat);

        // HUD update: B levels to 2 -> A and C receive PartySmallWindowUpdate for B.
        const seqHudA = A.client.seq; const seqHudC = C.client.seq;
        await setLevel(B.client, 2);
        const bHudA = await A.client.packet('PartySmallWindowUpdate', { sinceSeq: seqHudA, match: (p) => parsers.parsePartySmallWindowUpdate(p)?.id === B_ID && parsers.parsePartySmallWindowUpdate(p)?.level === 2, timeoutMs: 5000 });
        const bHudC = await C.client.packet('PartySmallWindowUpdate', { sinceSeq: seqHudC, match: (p) => parsers.parsePartySmallWindowUpdate(p)?.id === B_ID && parsers.parsePartySmallWindowUpdate(p)?.level === 2, timeoutMs: 5000 });
        const hud = parsers.parsePartySmallWindowUpdate(bHudA);
        assert.equal(parsers.parsePartySmallWindowUpdate(bHudC).id, B_ID);
        assert.ok(hud.maxHp > 126, 'level-up HUD carries updated max HP');
        check('party HUD: level change emits PartySmallWindowUpdate to other members', { id: hud.id, level: hud.level, maxHp: hud.maxHp });
        // Return B to level 1 for the deterministic level-1 EXP split.
        await setLevel(B.client, 1);
        await sleep(700);

        // PartyMemberPosition after moving within range (>150 units away).
        const seqPosA = A.client.seq;
        await teleport(B.client, { x: HUNT_SPOT.x + 350, y: HUNT_SPOT.y, z: HUNT_SPOT.z });
        const posPkt = await A.client.packet('PartyMemberPosition', { sinceSeq: seqPosA, match: (p) => { const m = parsers.parsePartyMemberPosition(p); return m && m.members.some((e) => e.id === B_ID && Math.abs(e.x - (HUNT_SPOT.x + 350)) <= 20); }, timeoutMs: 5000 });
        const pos = parsers.parsePartyMemberPosition(posPkt);
        assert.equal(pos.count, 3);
        check('party AoI: PartyMemberPosition follows a member move', { bMember: pos.members.find((m) => m.id === B_ID) });

        // Oust: leader kicks C -> C DeleteAll, A/B Delete(C); non-leader oust rejected.
        const seqOustA = A.client.seq; const seqOustB = B.client.seq; const seqOustC = C.client.seq;
        A.client.oustPartyMember('PartyThree');
        await C.client.packet('PartySmallWindowDeleteAll', { sinceSeq: seqOustC });
        const delCForA = await A.client.packet('PartySmallWindowDelete', { sinceSeq: seqOustA });
        const delCForB = await B.client.packet('PartySmallWindowDelete', { sinceSeq: seqOustB });
        assert.deepEqual(parsers.parsePartySmallWindowDelete(delCForA), { id: C_ID, name: 'PartyThree' });
        assert.deepEqual(parsers.parsePartySmallWindowDelete(delCForB), { id: C_ID, name: 'PartyThree' });
        await sleep(300);
        const seqCOustDenied = C.client.seq;
        C.client.dismissParty();
        await C.client.packet('ActionFailed', { sinceSeq: seqCOustDenied });
        const seqCInviteDenied = C.client.seq;
        C.client.askForTeamUp('PartyOne', 0);
        await C.client.packet('ActionFailed', { sinceSeq: seqCInviteDenied });
        check('oust: kicked member gets PartySmallWindowDeleteAll, remaining get PartySmallWindowDelete(id,name); kicked member has no party state');

        // Re-invite C, then leader A leaves -> leadership passes to B with full windows.
        const seqCRe = C.client.seq; const seqARe = A.client.seq;
        A.client.askForTeamUp('PartyThree', 2);
        await C.client.packet('AskForTeamUp', { sinceSeq: seqCRe });
        C.client.answerForTeamUp(1);
        await C.client.packet('PartySmallWindowAll', { sinceSeq: seqCRe });
        await A.client.packet('JoinParty', { sinceSeq: seqARe });
        await sleep(400);
        const seqLeaveB = B.client.seq; const seqLeaveC = C.client.seq; const seqLeaveA = A.client.seq;
        A.client.dismissParty();
        await A.client.packet('PartySmallWindowDeleteAll', { sinceSeq: seqLeaveA });
        const bAllNewLeader = await B.client.packet('PartySmallWindowAll', { sinceSeq: seqLeaveB, match: (p) => parsers.parsePartySmallWindowAll(p)?.leaderId === B_ID });
        const cAllNewLeader = await C.client.packet('PartySmallWindowAll', { sinceSeq: seqLeaveC, match: (p) => parsers.parsePartySmallWindowAll(p)?.leaderId === B_ID });
        const bLeaderView = parsers.parsePartySmallWindowAll(bAllNewLeader);
        const cLeaderView = parsers.parsePartySmallWindowAll(cAllNewLeader);
        assert.deepEqual(bLeaderView.members.map((m) => m.name), ['PartyThree']);
        assert.deepEqual(cLeaderView.members.map((m) => m.name), ['PartyTwo']);
        assert.ok(ops(B.client, seqLeaveB).includes('PartySmallWindowDelete'), 'remaining members see the leader removed');
        check('leader leave: remaining receive Delete(old leader)+DeleteAll+WindowAll and the next member becomes leader', { newLeader: B_ID, bView: bLeaderView.members.map((m) => m.name), cView: cLeaderView.members.map((m) => m.name) });

        // Leader dismiss (0x2d) ends the party for everyone.
        const seqDismissB = B.client.seq; const seqDismissC = C.client.seq;
        B.client.requestDismissParty();
        await B.client.packet('PartySmallWindowDeleteAll', { sinceSeq: seqDismissB });
        await C.client.packet('PartySmallWindowDeleteAll', { sinceSeq: seqDismissC });
        await sleep(300);
        check('leader dismiss (0x2d): every remaining member receives PartySmallWindowDeleteAll');

        // Party relogin cleanup: B leaves on logout; A's party ends.
        const seqAInvite2 = A.client.seq; const seqBAsk2 = B.client.seq;
        A.client.askForTeamUp('PartyTwo', 0);
        await B.client.packet('AskForTeamUp', { sinceSeq: seqBAsk2 });
        B.client.answerForTeamUp(1);
        await A.client.packet('JoinParty', { sinceSeq: seqAInvite2 });
        await sleep(400);
        const seqABeforeLogout = A.client.seq;
        await B.client.logoutAndClose();
        await A.client.packet('PartySmallWindowDelete', { sinceSeq: seqABeforeLogout, match: (p) => parsers.parsePartySmallWindowDelete(p)?.id === B_ID });
        await A.client.packet('PartySmallWindowDeleteAll', { sinceSeq: seqABeforeLogout });
        const bBack = await loginAs('headless_2');
        await sleep(500);
        assert.ok(!bBack.client.received.some((p) => p.name === 'PartySmallWindowAll' || p.name === 'PartySmallWindowAdd'), 'relogin starts with no party window');
        assert.ok(bBack.client.received.some((p) => p.name === 'PartySmallWindowDeleteAll'), 'enter-world party reset still sent');
        check('logout cleanup: offline member removed, 2-member party ends; relogin has no party state');

        // =====================================================================
        // 2. Party EXP/SP split (Gremlin kills at HUNT_SPOT)
        // =====================================================================
        say('--- party EXP/SP split ---');
        // A and B are solo at this point; re-form a 2-player party for the split.
        const seqA3 = A.client.seq; const seqB3 = bBack.client.seq;
        A.client.askForTeamUp('PartyTwo', 0);
        await bBack.client.packet('AskForTeamUp', { sinceSeq: seqB3 });
        bBack.client.answerForTeamUp(1);
        await A.client.packet('JoinParty', { sinceSeq: seqA3 });
        await bBack.client.packet('PartySmallWindowAll', { sinceSeq: seqB3 });
        await sleep(500);
        // Both are within 2500 of each other (A at HUNT_SPOT, B at +350).
        const gremlin = await waitForMob(A.client, GREMLIN_TEMPLATE_ID);
        const seqKillA = A.client.seq; const seqKillB = bBack.client.seq;
        await killMob(A.client, gremlin);
        const aExp1 = consoleEntries(A.client.receivedAfter(seqKillA), 95);
        const bExp1 = consoleEntries(bBack.client.receivedAfter(seqKillB), 95);
        assert.equal(aExp1.length, 1, 'killer receives exactly one SystemMessage 95, got ' + JSON.stringify(aExp1.map((e) => e.parsed)));
        assert.equal(bExp1.length, 1, 'party member receives exactly one SystemMessage 95, got ' + JSON.stringify(bExp1.map((e) => e.parsed)));
        // Level-1 Gremlin (29 EXP, 2 SP), 2 members level 1: bonus 1.3, weight 0.5 -> floor(18.85)=18 EXP, floor(1.3)=1 SP each (C4 v2.1).
        assert.deepEqual(aExp1[0].parsed.args, [{ kind: 1, value: 18 }, { kind: 1, value: 1 }]);
        assert.deepEqual(bExp1[0].parsed.args, [{ kind: 1, value: 18 }, { kind: 1, value: 1 }]);
        const aAfter1 = await waitForCharProgress(dbPath, 'PartyOne', (row) => row.exp === 18 && row.sp === 1, 8000);
        const bAfter1 = await waitForCharProgress(dbPath, 'PartyTwo', (row) => row.exp === 18 && row.sp === 1, 8000);
        assert.deepEqual({ exp: aAfter1.exp, sp: aAfter1.sp, level: aAfter1.level }, { exp: 18, sp: 1, level: 1 });
        assert.deepEqual({ exp: bAfter1.exp, sp: bAfter1.sp, level: bAfter1.level }, { exp: 18, sp: 1, level: 1 });
        const aUi1 = latestUserInfo(A.client.receivedAfter(seqKillA));
        const bUi1 = latestUserInfo(bBack.client.receivedAfter(seqKillB));
        assert.deepEqual({ level: aUi1.state.level, exp: aUi1.state.exp, sp: aUi1.state.sp }, { level: 1, exp: 18, sp: 1 });
        assert.deepEqual({ level: bUi1.state.level, exp: bUi1.state.exp, sp: bUi1.state.sp }, { level: 1, exp: 18, sp: 1 });
        assert.ok(A.client.receivedAfter(seqKillA).some((p) => p.name === 'StatusUpdate' && parseStatusUpdate(p)?.objectId === A_ID), 'killer gets StatusUpdate');
        assert.ok(bBack.client.receivedAfter(seqKillB).some((p) => p.name === 'StatusUpdate' && parseStatusUpdate(p)?.objectId === B_ID), 'member gets StatusUpdate');
        check('party of 2 (level 1) kills Gremlin: each gets 18 EXP / 1 SP (bonus 1.3, equal squared-level shares, C4 v2.1 floor), UserInfo+StatusUpdate, DB rows', { killer: aExp1[0].parsed, member: bExp1[0].parsed, db: { A: { exp: aAfter1.exp, sp: aAfter1.sp }, B: { exp: bAfter1.exp, sp: bAfter1.sp } } });
        result.evidence.partyExpFirstKill = { killer: aExp1[0].parsed, member: bExp1[0].parsed, dbA: { exp: aAfter1.exp, sp: aAfter1.sp }, dbB: { exp: bAfter1.exp, sp: bAfter1.sp } };

        // Negative control: out-of-range member gets no share; killer falls back to solo (29/2).
        await teleport(bBack.client, { x: HUNT_SPOT.x + FAR_OFFSET, y: HUNT_SPOT.y, z: HUNT_SPOT.z });
        const deadIds1 = new Set([gremlin.objectId]);
        for (const p of A.client.received) if (p.name === 'Die' && p.body.length >= 5) deadIds1.add(p.body.readUInt32LE(1));
        const gremlin2 = await waitForMob(A.client, GREMLIN_TEMPLATE_ID, [...deadIds1]);
        const seqFarA = A.client.seq; const seqFarB = bBack.client.seq;
        await killMob(A.client, gremlin2);
        const aFar95 = consoleEntries(A.client.receivedAfter(seqFarA), 95);
        assert.equal(aFar95.length, 1, 'solo fallback emits one SystemMessage 95');
        assert.deepEqual(aFar95[0].parsed.args, [{ kind: 1, value: 29 }, { kind: 1, value: 2 }], 'out-of-range member excluded -> killer gets solo 29/2');
        assert.equal(consoleEntries(bBack.client.receivedAfter(seqFarB), 95).length, 0, 'out-of-range member receives no EXP message');
        const aAfter2 = await waitForCharProgress(dbPath, 'PartyOne', (row) => row.exp === 47 && row.sp === 3, 8000);
        const bAfter2 = await waitForCharProgress(dbPath, 'PartyTwo', (row) => row.exp === 18 && row.sp === 1, 1500);
        assert.deepEqual({ exp: bAfter2.exp, sp: bAfter2.sp }, { exp: 18, sp: 1 });
        assert.deepEqual({ exp: aAfter2.exp, sp: aAfter2.sp }, { exp: 47, sp: 3 });
        check('negative control: out-of-range party member gets no EXP/SP; killer gets solo 29/2 (DB 47/3)', { a95: aFar95[0].parsed, dbA: { exp: aAfter2.exp, sp: aAfter2.sp }, dbB: { exp: bAfter2.exp, sp: bAfter2.sp } });
        result.evidence.partyExpOutOfRange = { killer95: aFar95[0].parsed, dbA: { exp: aAfter2.exp, sp: aAfter2.sp }, dbB: { exp: bAfter2.exp, sp: bAfter2.sp } };

        // Level gap check: level-20 member vs level-1 killer and level-1 Gremlin (C4 v2.1: no retired squared-level cutoff; killer receives 0/0 share).
        await teleport(bBack.client, { x: HUNT_SPOT.x + 350, y: HUNT_SPOT.y, z: HUNT_SPOT.z });
        await setLevel(bBack.client, 20);
        const bBeforeCutoff = getCharProgress(dbPath, 'PartyTwo');
        const deadIds2 = new Set(deadIds1);
        for (const p of A.client.received) if (p.name === 'Die' && p.body.length >= 5) deadIds2.add(p.body.readUInt32LE(1));
        const gremlin3 = await waitForMob(A.client, GREMLIN_TEMPLATE_ID, [...deadIds2]);
        const seqCutA = A.client.seq; const seqCutB = bBack.client.seq;
        await killMob(A.client, gremlin3);
        const aCut95 = consoleEntries(A.client.receivedAfter(seqCutA), 95);
        const bCut95 = consoleEntries(bBack.client.receivedAfter(seqCutB), 95);
        assert.equal(aCut95.length, 1, 'C4 v2.1: level-1 killer remains in share list (receives 0/0)');
        assert.deepEqual(aCut95[0].parsed.args, [{ kind: 1, value: 0 }, { kind: 1, value: 0 }]);
        assert.equal(bCut95.length, 1, 'level-20 member receives the share');
        assert.deepEqual(bCut95[0].parsed.args, [{ kind: 1, value: 2 }, { kind: 1, value: 0 }]);
        const bAfterCut = await waitForCharProgress(dbPath, 'PartyTwo', (row) => row.exp === bBeforeCutoff.exp + 2, 8000);
        assert.equal(bAfterCut.exp, bBeforeCutoff.exp + 2);
        const aAfterCut = getCharProgress(dbPath, 'PartyOne');
        assert.deepEqual({ exp: aAfterCut.exp, sp: aAfterCut.sp }, { exp: 47, sp: 3 });
        check('level gap (C4 v2.1): level-1 killer receives 0 EXP / 0 SP share; level-20 member receives 2 EXP / 0 SP', { killer95: aCut95[0].parsed, member95: bCut95[0].parsed, dbB: { before: bBeforeCutoff.exp, after: bAfterCut.exp }, dbA: { exp: aAfterCut.exp, sp: aAfterCut.sp } });
        result.evidence.partyExpLevelCutoff = { killer95: aCut95[0].parsed, member95: bCut95[0].parsed, dbB: { before: bBeforeCutoff.exp, after: bAfterCut.exp }, dbA: { exp: aAfterCut.exp, sp: aAfterCut.sp } };

        // =====================================================================
        // 3. Party quest kill credit (Q258 Bring Wolf Pelts)
        // =====================================================================
        say('--- party quest credit ---');
        for (const session of [A, bBack]) { try { await session.client.logoutAndClose(); } catch (_) { /* closed */ } }
        const Q1 = await loginAs('headless_4');
        const Q2 = await loginAs('headless_5');
        await setLevel(Q1.client, 10);
        await setLevel(Q2.client, 10);
        await sleep(500);
        // Form a 2-player party at the wolf spawn.
        const seqQ2 = Q2.client.seq;
        Q1.client.askForTeamUp('QuestTwo', 0);
        await Q2.client.packet('AskForTeamUp', { sinceSeq: seqQ2 });
        Q2.client.answerForTeamUp(1);
        await Q2.client.packet('PartySmallWindowAll', { sinceSeq: seqQ2 });
        await sleep(500);
        const wolf = await waitForMob(Q1.client, WOLF_TEMPLATE_ID, [], 12000, 1800);
        // Close the distance so the melee kill is quick; Q2 remains within the
        // 2500 party reward radius of the corpse.
        await teleport(Q1.client, { x: wolf.locX + 40, y: wolf.locY, z: wolf.locZ });
        const seqQKill1 = Q1.client.seq; const seqQKill2 = Q2.client.seq;
        await killMob(Q1.client, wolf);
        const q1Window = Q1.client.receivedAfter(seqQKill1);
        const q2Window = Q2.client.receivedAfter(seqQKill2);
        // Party EXP/SP was also applied to both; Q258 grants the 40th pelt to each and advances cond 1 -> 2.
        assert.ok(q1Window.some((p) => p.name === 'QuestList'), 'killer receives QuestList when Q258 advances');
        assert.ok(q2Window.some((p) => p.name === 'QuestList'), 'party member receives QuestList when Q258 advances');
        assert.ok(q1Window.some((p) => p.opcode === 0x98), 'killer receives quest item sound');
        assert.ok(q2Window.some((p) => p.opcode === 0x98), 'party member receives quest item sound');
        assert.equal(queryItemAmount(dbPath, ids.QuestOne, WOLF_PELT_ID), 40, 'killer has 40 pelts');
        assert.equal(queryItemAmount(dbPath, ids.QuestTwo, WOLF_PELT_ID), 40, 'party member has 40 pelts');
        const q1Quest = queryQuest(dbPath, ids.QuestOne, 258);
        const q2Quest = queryQuest(dbPath, ids.QuestTwo, 258);
        assert.equal(q1Quest.state, 'started'); assert.equal(q1Quest.vars.cond, '2');
        assert.equal(q2Quest.state, 'started'); assert.equal(q2Quest.vars.cond, '2');
        const q1Exp = consoleEntries(q1Window, 95); const q2Exp = consoleEntries(q2Window, 95);
        assert.equal(q1Exp.length, 1); assert.equal(q2Exp.length, 1, 'both party members receive party EXP/SP for the wolf kill');
        check('party quest credit (Q258): both members receive QuestList + quest item sound, 40 pelts and cond 2; both receive party EXP/SP', { wolf: { id: wolf.objectId, level: 'wolf-4' }, q1: { pelts: 40, cond: q1Quest.vars.cond, exp95: q1Exp[0].parsed.args }, q2: { pelts: 40, cond: q2Quest.vars.cond, exp95: q2Exp[0].parsed.args } });
        result.evidence.partyQuestCredit = { questOne: queryQuest(dbPath, ids.QuestOne, 258), questTwo: queryQuest(dbPath, ids.QuestTwo, 258), peltsOne: queryItemAmount(dbPath, ids.QuestOne, WOLF_PELT_ID), peltsTwo: queryItemAmount(dbPath, ids.QuestTwo, WOLF_PELT_ID), exp95: { one: q1Exp[0].parsed.args, two: q2Exp[0].parsed.args } };
        for (const session of [Q1, Q2]) { try { await session.client.logoutAndClose(); } catch (_) { /* closed */ } }

        // =====================================================================
        // 4. Player-to-player trade (TON14/L2Solo#189)
        // =====================================================================
        say('--- player trade ---');
        const T1 = await loginAs('headless_6');
        const T2 = await loginAs('headless_7');
        const T1_ID = T1.actorId; const T2_ID = T2.actorId;
        await sleep(1200);
        const t1Adena = queryItemObjectId(dbPath, T1_ID, ADENA_ID);
        const t1Potion = queryItemObjectId(dbPath, T1_ID, LESSER_HEALING_POTION_ID);
        const t1Shot = queryItemObjectId(dbPath, T1_ID, D_GRADE_SOULSHOT_ID);
        const t2Adena = queryItemObjectId(dbPath, T2_ID, ADENA_ID);
        const t2Potion = queryItemObjectId(dbPath, T2_ID, LESSER_HEALING_POTION_ID);

        // Guards: self, unknown target, out-of-range target.
        let seq = T1.client.seq;
        T1.client.tradeRequest(T1_ID);
        await T1.client.packet('ActionFailed', { sinceSeq: seq });
        seq = T1.client.seq;
        T1.client.tradeRequest(99999999);
        await T1.client.packet('ActionFailed', { sinceSeq: seq });
        await teleport(T2.client, { x: SAFE_SPOT.x + 500, y: SAFE_SPOT.y, z: SAFE_SPOT.z });
        seq = T1.client.seq;
        T1.client.tradeRequest(T2_ID);
        await T1.client.packet('ActionFailed', { sinceSeq: seq });
        await teleport(T2.client, SAFE_SPOT);
        check('trade guards: self-trade, unknown target and out-of-range target return ActionFailed');

        // Request + decline.
        const seqReqB1 = T2.client.seq;
        T1.client.tradeRequest(T2_ID);
        const sendReq = await T2.client.packet('TradeRequest', { sinceSeq: seqReqB1 });
        assert.equal(parsers.parseSendTradeRequest(sendReq).senderId, T1_ID);
        const seqDeclineA = T1.client.seq;
        T2.client.answerTradeRequest(0);
        const declineDone = await T1.client.packet('TradeDone', { sinceSeq: seqDeclineA });
        assert.equal(parsers.parseTradeDone(declineDone).result, 0);
        await sleep(300);
        assert.ok(!T1.client.receivedAfter(seqDeclineA).some((p) => p.name === 'TradeStart'), 'declined trade must not open TradeStart');
        assert.ok(!T2.client.receivedAfter(seqReqB1).some((p) => p.name === 'TradeStart'), 'declined trade must not open TradeStart');
        check('trade request: target gets SendTradeRequest(0x5e) with sender id; decline sends TradeDone(0) and opens no escrow');

        // Open trade, negative add guards, then cancel both sides -> nothing moves.
        let seqT2 = T2.client.seq;
        T1.client.tradeRequest(T2_ID);
        await T2.client.packet('TradeRequest', { sinceSeq: seqT2 });
        const seqStartA = T1.client.seq; const seqStartB = T2.client.seq;
        T2.client.answerTradeRequest(1);
        const tsA = await T1.client.packet('TradeStart', { sinceSeq: seqStartA });
        const tsB = await T2.client.packet('TradeStart', { sinceSeq: seqStartB });
        const tradeStartA = parsers.parseTradeStart(tsA);
        const tradeStartB = parsers.parseTradeStart(tsB);
        assert.equal(tradeStartA.partnerId, T2_ID); assert.equal(tradeStartB.partnerId, T1_ID);
        assert.ok(tradeStartA.items.some((it) => it.itemId === ADENA_ID && it.amount === 100), 'TradeStart lists own tradable items (A)');
        assert.ok(tradeStartA.items.some((it) => it.itemId === LESSER_HEALING_POTION_ID && it.amount === 10));
        assert.ok(tradeStartA.items.some((it) => it.itemId === D_GRADE_SOULSHOT_ID && it.amount === 10));
        assert.ok(tradeStartB.items.some((it) => it.itemId === ADENA_ID && it.amount === 50));
        assert.ok(!tradeStartB.items.some((it) => it.itemId === D_GRADE_SOULSHOT_ID), 'TradeStart only lists the receiver own items');
        // Duplicate add, over-count add and unknown object add are rejected.
        let seqNegA = T1.client.seq;
        const seqOtherB0 = T2.client.seq;
        T1.client.addTradeItem(t1Adena, 5);
        const ownAdd = await T1.client.packet('TradeOwnAdd', { sinceSeq: seqNegA });
        const ownParsed = parsers.parseTradeAdd(ownAdd);
        assert.equal(ownParsed.item.objectId, t1Adena); assert.equal(ownParsed.item.amount, 5);
        await T1.client.packet('TradeUpdate', { sinceSeq: seqNegA });
        const otherAdd0 = parsers.parseTradeAdd(await T2.client.packet('TradeOtherAdd', { sinceSeq: seqOtherB0 }));
        assert.equal(otherAdd0.item.objectId, t1Adena);
        assert.equal(otherAdd0.item.amount, 5);
        await sleep(200);
        seqNegA = T1.client.seq;
        T1.client.addTradeItem(t1Adena, 5);
        await T1.client.packet('ActionFailed', { sinceSeq: seqNegA });
        seqNegA = T1.client.seq;
        T1.client.addTradeItem(t1Potion, 999);
        await T1.client.packet('ActionFailed', { sinceSeq: seqNegA });
        seqNegA = T1.client.seq;
        T1.client.addTradeItem(99999999, 1);
        await T1.client.packet('ActionFailed', { sinceSeq: seqNegA });
        const seqNegB = T2.client.seq;
        T2.client.addTradeItem(t2Adena, 60);
        await T2.client.packet('ActionFailed', { sinceSeq: seqNegB });
        // Cancel by T1: both receive TradeDone(0); DB untouched.
        const seqCancelA = T1.client.seq; const seqCancelB = T2.client.seq;
        T1.client.tradeDone(0);
        assert.equal(parsers.parseTradeDone(await T1.client.packet('TradeDone', { sinceSeq: seqCancelA })).result, 0);
        assert.equal(parsers.parseTradeDone(await T2.client.packet('TradeDone', { sinceSeq: seqCancelB })).result, 0);
        assert.equal(queryItemAmount(dbPath, T1_ID, ADENA_ID), 100);
        assert.equal(queryItemAmount(dbPath, T2_ID, ADENA_ID), 50);
        check('trade add guards (duplicate/over-count/unknown object -> ActionFailed) and cancel -> TradeDone(0) on both, inventories untouched');

        // Out-of-range mid-trade: tick cancels the open escrow for both sides.
        seqT2 = T2.client.seq; const seqReqA2 = T1.client.seq;
        T1.client.tradeRequest(T2_ID);
        await T2.client.packet('TradeRequest', { sinceSeq: seqT2 });
        T2.client.answerTradeRequest(1);
        await T1.client.packet('TradeStart', { sinceSeq: seqReqA2 });
        await T2.client.packet('TradeStart', { sinceSeq: seqT2 });
        const seqFarA2 = T1.client.seq;
        await teleport(T2.client, { x: SAFE_SPOT.x + 500, y: SAFE_SPOT.y, z: SAFE_SPOT.z });
        // Tick cancels once out of range; T1 receives TradeDone(0) within a few ticks.
        assert.equal(parsers.parseTradeDone(await T1.client.packet('TradeDone', { sinceSeq: seqFarA2, timeoutMs: 4000 })).result, 0);
        await teleport(T2.client, SAFE_SPOT);
        await sleep(300);
        check('trade safety: moving out of range cancels the open escrow (TradeDone(0) to remaining side)');

        // Logout mid-trade cancels for the partner and persists nothing.
        seqT2 = T2.client.seq; const seqReqA3 = T1.client.seq;
        T1.client.tradeRequest(T2_ID);
        await T2.client.packet('TradeRequest', { sinceSeq: seqT2 });
        T2.client.answerTradeRequest(1);
        await T1.client.packet('TradeStart', { sinceSeq: seqReqA3 });
        await T2.client.packet('TradeStart', { sinceSeq: seqT2 });
        const seqLogoutA = T1.client.seq;
        T1.client.addTradeItem(t1Adena, 10);
        await T1.client.packet('TradeOwnAdd', { sinceSeq: seqLogoutA });
        await T2.client.packet('TradeOtherAdd', { sinceSeq: seqT2 });
        const seqPartnerCancel = T2.client.seq;
        await T1.client.logoutAndClose();
        assert.equal(parsers.parseTradeDone(await T2.client.packet('TradeDone', { sinceSeq: seqPartnerCancel, timeoutMs: 4000 })).result, 0, 'partner gets TradeDone(0) when the other side logs out');
        assert.equal(queryItemAmount(dbPath, T1_ID, ADENA_ID), 100, 'logout during trade moves no items');
        const T1b = await loginAs('headless_6');
        check('trade safety: logout during trade cancels for the partner and moves no items');

        // Successful two-sided settlement: T1 gives 30 Adena + 6 Potions + 4 D-grade Soulshots,
        // T2 gives 20 Adena + 2 Potions.
        const seqReqB3 = T2.client.seq;
        T1b.client.tradeRequest(T2_ID);
        await T2.client.packet('TradeRequest', { sinceSeq: seqReqB3 });
        const seqAcceptA = T1b.client.seq;
        T2.client.answerTradeRequest(1);
        await T1b.client.packet('TradeStart', { sinceSeq: seqAcceptA });
        await T2.client.packet('TradeStart', { sinceSeq: seqReqB3 });
        // T1b adds 30 Adena and 6 potions; T2 adds 20 Adena and 2 potions.
        let seqAddA = T1b.client.seq;
        let seqOtherB = T2.client.seq;
        T1b.client.addTradeItem(t1Adena, 30);
        await T1b.client.packet('TradeOwnAdd', { sinceSeq: seqAddA });
        await T1b.client.packet('TradeUpdate', { sinceSeq: seqAddA });
        await T2.client.packet('TradeOtherAdd', { sinceSeq: seqOtherB });
        seqAddA = T1b.client.seq;
        seqOtherB = T2.client.seq;
        T1b.client.addTradeItem(t1Potion, 6);
        await T1b.client.packet('TradeOwnAdd', { sinceSeq: seqAddA });
        await T1b.client.packet('TradeUpdate', { sinceSeq: seqAddA });
        await T2.client.packet('TradeOtherAdd', { sinceSeq: seqOtherB });
        seqAddA = T1b.client.seq;
        seqOtherB = T2.client.seq;
        T1b.client.addTradeItem(t1Shot, 4);
        await T1b.client.packet('TradeOwnAdd', { sinceSeq: seqAddA });
        await T1b.client.packet('TradeUpdate', { sinceSeq: seqAddA });
        await T2.client.packet('TradeOtherAdd', { sinceSeq: seqOtherB });
        let seqAddB = T2.client.seq;
        let seqOtherA = T1b.client.seq;
        T2.client.addTradeItem(t2Adena, 20);
        await T2.client.packet('TradeOwnAdd', { sinceSeq: seqAddB });
        await T2.client.packet('TradeUpdate', { sinceSeq: seqAddB });
        await T1b.client.packet('TradeOtherAdd', { sinceSeq: seqOtherA });
        seqAddB = T2.client.seq;
        seqOtherA = T1b.client.seq;
        T2.client.addTradeItem(t2Potion, 2);
        await T2.client.packet('TradeOwnAdd', { sinceSeq: seqAddB });
        await T2.client.packet('TradeUpdate', { sinceSeq: seqAddB });
        await T1b.client.packet('TradeOtherAdd', { sinceSeq: seqOtherA });
        // First confirmation locks the offer list; further adds fail.
        const seqConfirmA = T1b.client.seq; const seqConfirmB = T2.client.seq;
        T1b.client.tradeDone(1);
        await T2.client.packet('SystemMessage', { sinceSeq: seqConfirmB });
        const seqLockedAdd = T1b.client.seq;
        T1b.client.addTradeItem(t1Shot, 1);
        await T1b.client.packet('ActionFailed', { sinceSeq: seqLockedAdd });
        // Second confirmation settles atomically; both get TradeDone(1) + refreshed inventory/load.
        T2.client.tradeDone(1);
        const doneA = await T1b.client.packet('TradeDone', { sinceSeq: seqConfirmA, match: (p) => parsers.parseTradeDone(p).result === 1, timeoutMs: 5000 });
        const doneB = await T2.client.packet('TradeDone', { sinceSeq: seqConfirmB, match: (p) => parsers.parseTradeDone(p).result === 1, timeoutMs: 5000 });
        assert.equal(parsers.parseTradeDone(doneA).result, 1); assert.equal(parsers.parseTradeDone(doneB).result, 1);
        await sleep(500);
        const assertSettled = () => {
            assert.equal(queryItemAmount(dbPath, T1_ID, ADENA_ID), 90, 'T1 Adena 100-30+20');
            assert.equal(queryItemAmount(dbPath, T1_ID, LESSER_HEALING_POTION_ID), 6, 'T1 potions 10-6+2');
            assert.equal(queryItemAmount(dbPath, T1_ID, D_GRADE_SOULSHOT_ID), 6, 'T1 D-grade soulshots 10-4');
            assert.equal(queryItemAmount(dbPath, T2_ID, ADENA_ID), 60, 'T2 Adena 50-20+30');
            assert.equal(queryItemAmount(dbPath, T2_ID, LESSER_HEALING_POTION_ID), 9, 'T2 potions 5-2+6');
            assert.equal(queryItemAmount(dbPath, T2_ID, D_GRADE_SOULSHOT_ID), 4, 'T2 received 4 D-grade soulshots');
            assert.equal(queryItemRows(dbPath, T1_ID, LESSER_HEALING_POTION_ID).length, 1, 'T1 potions merged into one stack');
            assert.equal(queryItemRows(dbPath, T2_ID, LESSER_HEALING_POTION_ID).length, 1, 'T2 potions merged into one stack');
        };
        assertSettled();
        // Both sides receive refreshed inventory and load updates after settlement.
        const t1Win = T1b.client.receivedAfter(seqConfirmA);
        const t2Win = T2.client.receivedAfter(seqConfirmB);
        assert.ok(t1Win.some((p) => p.name === 'UserInfo'), 'T1 gets refreshed UserInfo');
        assert.ok(t1Win.some((p) => p.name === 'ItemsList'), 'T1 gets refreshed ItemsList');
        assert.ok(t1Win.some((p) => p.name === 'StatusUpdate' && parseStatusUpdate(p)?.attrs.some((a) => a.id === 0x0e)), 'T1 gets StatusUpdate cur_load');
        assert.ok(t2Win.some((p) => p.name === 'UserInfo'), 'T2 gets refreshed UserInfo');
        assert.ok(t2Win.some((p) => p.name === 'ItemsList'), 'T2 gets refreshed ItemsList');
        assert.ok(t2Win.some((p) => p.name === 'StatusUpdate' && parseStatusUpdate(p)?.attrs.some((a) => a.id === 0x0e)), 'T2 gets StatusUpdate cur_load');
        check('trade settle: both confirm -> TradeDone(1), atomic inventory swap (A 90 Adena/6 potions/6 D-shots, B 60 Adena/9 potions/4 D-shots), refreshed UserInfo/ItemsList/load', { dbA: { adena: 90, potions: 6, shots: 6 }, dbB: { adena: 60, potions: 9, shots: 4 } });
        result.evidence.tradeSettle = { t1: { adena: queryItemAmount(dbPath, T1_ID, ADENA_ID), potions: queryItemAmount(dbPath, T1_ID, LESSER_HEALING_POTION_ID), dShots: queryItemAmount(dbPath, T1_ID, D_GRADE_SOULSHOT_ID) }, t2: { adena: queryItemAmount(dbPath, T2_ID, ADENA_ID), potions: queryItemAmount(dbPath, T2_ID, LESSER_HEALING_POTION_ID), dShots: queryItemAmount(dbPath, T2_ID, D_GRADE_SOULSHOT_ID) } };

        // Relogin persistence of settled trade inventory.
        await T1b.client.logoutAndClose(); await T2.client.logoutAndClose();
        const T1c = await loginAs('headless_6');
        const T2c = await loginAs('headless_7');
        await sleep(500);
        assertSettled();
        const t1Ui = latestUserInfo(T1c.client.received);
        const t2Ui = latestUserInfo(T2c.client.received);
        assert.equal(t1Ui.state.level, 1); assert.equal(t2Ui.state.level, 1);
        check('trade persistence: relogin restores settled Adena/potion/shot stack amounts');
        try { await T1c.client.logoutAndClose(); await T2c.client.logoutAndClose(); } catch (_) { /* closed */ }

        result.ok = true;
    } catch (err) {
        result.error = err && err.message ? err.message : String(err);
        if (err && err.stack) result.errorStack = err.stack;
        result.serverLogTail = logs.text.slice(-3000);
        if (!opts.json) { console.error('[FAIL] ' + result.error); if (result.serverLogTail) console.error('--- l2-server log tail ---\n' + result.serverLogTail); }
    } finally {
        for (const client of openClients) { try { client.close(); } catch (_) { /* already closed */ } }
        try {
            const shutdown = await stopServer(proc, {
                strict: true,
                label: 'clean shutdown',
                logTail: () => logs.text
            });
            result.evidence.shutdown = shutdown;
            if (result.ok && shutdown) {
                result.checks.push({ name: 'clean shutdown exit 0', ok: true, detail: shutdown });
                if (!opts.json) console.log('[PASS] clean shutdown exit 0 ' + JSON.stringify(shutdown));
            }
        } catch (shutdownError) {
            result.evidence.shutdown = {
                exitCode: proc ? proc.exitCode : null,
                signalCode: proc ? proc.signalCode : null,
                clean: false
            };
            if (result.ok) {
                result.ok = false;
                result.error = shutdownError.message;
            }
            if (!opts.json) console.error('[FAIL] ' + shutdownError.message);
        }
        try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch (_) { /* temp cleanup */ }
    }
    if (opts.json) console.log(JSON.stringify(result, null, 2));
    else if (result.ok) say('GREEN: live party & player-trade smoke passed');
    else say('RED: live party & player-trade smoke failed');
    process.exitCode = result.ok ? 0 : 1;
}

main().catch((err) => { console.error(err && err.stack ? err.stack : String(err)); process.exitCode = 1; });
