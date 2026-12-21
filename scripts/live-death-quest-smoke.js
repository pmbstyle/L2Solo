#!/usr/bin/env node
'use strict';

/**
 * live-death-quest-smoke.js -- isolated live/TCP smoke for the death, overhit and
 * quest-reward fixes (TON14/L2Solo#274, TON14/L2Solo#275, TON14/L2Solo#286).
 *
 *   node scripts/live-death-quest-smoke.js [--binary <path>] [--data-dir <path>]
 *                                            [--json] [--timeout-ms <ms>]
 *
 * Boots a private l2-server on ephemeral ports with a temp SQLite database, then
 * drives real TcpPlayerClient sessions through:
 *   1. Level 10 player death -> C4 v2.1 ramp penalty (55000 -> 52962) and pending
 *      character_death_experience row;
 *   2. Elven Oracle (class 29, WIT 23) skill 1016 at power 60 -> WIT-scaled
 *      recovery 69.6% -> restored 1418, total 54380, row resolved as resurrection;
 *   3. Second Level 10 death + RestartPoint(0) -> row cleared as restart_to_town
 *      without restoring EXP;
 *   4. Overhit Power Strike (skill 3, OverHit) kill -> SystemMessage 361 + bonus
 *      EXP, versus the base kill EXP; and
 *   5. Q303 turn-in with questExpRate=30 -> 60000 EXP, C4 Level 15 skill/vital
 *      level-up packets at 253500 -> 313500 EXP.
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
const GREMLIN = 5198;
const MINIA = 7029;
const HUNT = { x: -71338, y: 258271, z: -3104 };
const TOWN = { x: -83175, y: 243065, z: -3718 };
const TALLOTH = 7141;
const DE_TOWN = { x: 11012, y: 14128, z: -4242 };
const ARROWHEAD = 963;
const ADENA = 57;
const ENCHANT_ARMOR_D = 956;
const VICTIM_ACCOUNT = 'dq_victim_1';
const VICTIM2_ACCOUNT = 'dq_victim_2';
const ORACLE_ACCOUNT = 'dq_oracle_1';
const OVERHIT_ACCOUNT = 'dq_overhit_1';
const QUEST_ACCOUNT = 'dq_quest_1';
const SCRIPTED_ACCOUNT = 'dq_scripted_1';
const VICTIM_NAME = 'DqVictim1';
const VICTIM2_NAME = 'DqVictim2';
const ORACLE_NAME = 'DqOracle';
const OVERHIT_NAME = 'DqOverhit';
const QUEST_NAME = 'DqQuestHero';
const SCRIPTED_NAME = 'DqScripted';
const QUEST_EXP_RATE = 30;
const LOST_L10 = 2038;
const ORACLE_WIT_23_PCT = 69.6;
const EXPECTED_ORACLE_RESTORE = Math.floor(LOST_L10 * ORACLE_WIT_23_PCT / 100 + 0.5);
const VICTIM_START_EXP = 55000;
const VICTIM_AFTER_DEATH_EXP = 52962;
const VICTIM_AFTER_RESURRECT_EXP = 54380;

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: path.join(REPO_ROOT, 'data'),
        json: false,
        timeoutMs: 7000
    };
    for (let i = 0; i < argv.length; i += 1) {
        const arg = argv[i];
        const next = () => { if (i + 1 >= argv.length) throw new Error('Missing value for ' + arg); i += 1; return argv[i]; };
        if (arg === '--binary') opts.binary = path.resolve(next());
        else if (arg === '--data-dir') opts.dataDir = path.resolve(next());
        else if (arg === '--json') opts.json = true;
        else if (arg === '--timeout-ms') opts.timeoutMs = Number(next());
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node scripts/live-death-quest-smoke.js [--binary <path>] [--data-dir <path>] [--json] [--timeout-ms <ms>]');
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
    if (!Number.isFinite(opts.timeoutMs) || opts.timeoutMs < 500) throw new Error('Invalid --timeout-ms');
    return opts;
}

function sleep(ms) { return new Promise((resolve) => setTimeout(resolve, ms)); }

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
        'questRewardRate = 1.0',
        'questExpRate = ' + QUEST_EXP_RATE,
        'questSpRate = 1.0',
        ''
    ].join('\n');
}

function spawnServer(opts, paths, logs) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof', '--data-dir', opts.dataDir];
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
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited before ready (code=' + proc.exitCode + '); log tail: ' + logs.text.slice(-1200));
        }
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0 && Number.isInteger(ready.gamePort) && ready.gamePort > 0) return ready;
        } catch (_) { /* not written yet */ }
        await sleep(100);
    }
    throw new Error('l2-server did not become ready in ' + timeoutMs + 'ms; log tail: ' + logs.text.slice(-1200));
}

async function stopServer(proc, label) {
    if (!proc) return;
    const exited = new Promise((resolve) => proc.once('exit', resolve));
    try { proc.stdin?.end(); } catch (_) { /* ignore */ }
    const timer = setTimeout(() => { try { proc.kill('SIGKILL'); } catch (_) { /* ignore */ } }, 6000);
    await exited;
    clearTimeout(timer);
    if (label) console.log('  stop ' + label + ': exit=' + proc.exitCode + ' signal=' + proc.signalCode);
}

function withDb(dbPath, fn) {
    const db = new DatabaseSync(dbPath);
    try { return fn(db); } finally { db.close(); }
}

function seedWorld(dbPath) {
    return withDb(dbPath, (db) => {
        const addChar = db.prepare(
            'INSERT INTO characters(username,name,title,classId,race,level,hp,maxHp,mp,maxMp,cp,exp,sp,pk,pvp,sex,face,hair,hairColor,karma,locX,locY,locZ,head) '
            + "VALUES (?,?,'',?,0,?,?,?,?,?,?,?,?,0,0,0,0,0,0,0,?,?,?,0)"
        );
        const addSkill = db.prepare('INSERT INTO skills(selfId,name,passive,level,characterId) VALUES (?,?,0,?,?)');
        const addItem = db.prepare('INSERT INTO items(selfId,name,amount,enchant,equipped,slot,characterId) VALUES (?,?,?,0,?,?,?)');
        const addAccount = db.prepare('INSERT OR IGNORE INTO accounts(username,password) VALUES (?,?)');
        const mk = (account, name, classId, level, exp, sp, hp, mp, loc) => {
            addAccount.run(account, 'test');
            const info = addChar.run(account, name, classId, level, hp, Math.max(hp, 400), mp, 900, 64, exp, sp, loc.x, loc.y, loc.z);
            return Number(info.lastInsertRowid);
        };
        const victimId = mk(VICTIM_ACCOUNT, VICTIM_NAME, 10, 10, VICTIM_START_EXP, 0, 1, 400, HUNT);
        const victim2Id = mk(VICTIM2_ACCOUNT, VICTIM2_NAME, 10, 10, VICTIM_START_EXP, 0, 1, 400, HUNT);
        const oracleId = mk(ORACLE_ACCOUNT, ORACLE_NAME, 29, 70, 0, 0, 900, 900, HUNT);
        addSkill.run(1016, 'Resurrection', 7, oracleId);
        // Level 1 plus a no-grade Short Sword keeps the Expertise expMul at 1.0
        // while satisfying Power Strike's sword requirement. Power Strike level 9
        // (power 70) deals ~140 damage to a 62-HP Gremlin, well above the 1.25x
        // overkill cap.
        const overhitId = mk(OVERHIT_ACCOUNT, OVERHIT_NAME, 0, 1, 0, 0, 500, 400, HUNT);
        addSkill.run(3, 'Power Strike', 9, overhitId);
        addItem.run(1, 'Short Sword', 1, 1, 7, overhitId);
        const questId = mk(QUEST_ACCOUNT, QUEST_NAME, 0, 14, 253500, 0, 500, 400, TOWN);
        addItem.run(ARROWHEAD, 'Arrowhead', 10, 0, 0, questId);
        addAccount.run(SCRIPTED_ACCOUNT, 'test');
        const scriptedInfo = db.prepare(
            'INSERT INTO characters(username,name,title,classId,race,level,hp,maxHp,mp,maxMp,cp,exp,sp,pk,pvp,sex,face,hair,hairColor,karma,locX,locY,locZ,head) '
            + "VALUES (?,?,'',31,2,16,500,500,400,400,64,0,0,0,0,0,0,0,0,0,?,?,?,0)"
        ).run(SCRIPTED_ACCOUNT, SCRIPTED_NAME, DE_TOWN.x - 40, DE_TOWN.y, DE_TOWN.z);
        const scriptedId = Number(scriptedInfo.lastInsertRowid);
        addItem.run(1081, 'Onyx Beast Eye', 1, 0, 0, scriptedId);
        addItem.run(1082, 'Taint Stone', 1, 0, 0, scriptedId);
        addItem.run(1083, 'Succubus Blood', 1, 0, 0, scriptedId);
        return { victimId, victim2Id, oracleId, overhitId, questId, scriptedId };
    });
}

function readUcs2ZAt(buf, offset) {
    let end = offset;
    while (end + 1 < buf.length && !(buf[end] === 0 && buf[end + 1] === 0)) end += 2;
    return { value: buf.subarray(offset, end).toString('utf16le'), next: Math.min(buf.length, end + 2) };
}

function parseConsoleText(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 5 || b[0] !== 0x64) return null;
    const textId = b.readInt32LE(1);
    const count = b.length >= 9 ? b.readInt32LE(5) : 0;
    const args = [];
    let off = 9;
    for (let i = 0; i < count && off + 4 <= b.length; i += 1) {
        const kind = b.readInt32LE(off); off += 4;
        if (kind === 0) { const s = readUcs2ZAt(b, off); args.push(s.value); off = s.next; }
        else if (kind === 1) { args.push(b.readInt32LE(off)); off += 4; }
        else if (kind === 2 || kind === 3) { args.push(b.readUInt32LE(off)); off += 4; }
        else { break; }
    }
    return { textId, args };
}

function parseUserInfoState(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 30 || b[0] !== 0x04) return null;
    const objectId = b.readUInt32LE(17);
    const name = readUcs2ZAt(b, 21);
    const off = name.next;
    if (off + 64 > b.length) return { objectId, name: name.value, truncated: true };
    return {
        objectId, name: name.value,
        classId: b.readInt32LE(off + 8), level: b.readInt32LE(off + 12), exp: b.readInt32LE(off + 16),
        maxHp: b.readInt32LE(off + 44), hp: b.readInt32LE(off + 48),
        maxMp: b.readInt32LE(off + 52), mp: b.readInt32LE(off + 56), sp: b.readInt32LE(off + 60)
    };
}

function parseNpcInfo(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 25 || b[0] !== 0x16) return null;
    return { objectId: b.readUInt32LE(1), templateId: b.readUInt32LE(5) - 1000000, attackable: b.readInt32LE(9), locX: b.readInt32LE(13), locY: b.readInt32LE(17), locZ: b.readInt32LE(21) };
}

function parseDie(pkt) {
    const b = pkt?.body;
    return Buffer.isBuffer(b) && b.length >= 5 && b[0] === 0x06 ? b.readUInt32LE(1) : null;
}

const latestUserInfo = (entries) => {
    for (let i = entries.length - 1; i >= 0; i -= 1) {
        const state = parseUserInfoState(entries[i]);
        if (state && !state.truncated) return { pkt: entries[i], state };
    }
    return null;
};

function summarize(entries, limit = 25) {
    return entries.slice(-limit).map((p) => p.name + (p.name === 'SystemMessage' ? JSON.stringify(parseConsoleText(p)) : ''));
}

async function loginClient(port, account, timeoutMs) {
    const client = new TcpPlayerClient({ host: '127.0.0.1', port, timeoutMs });
    await client.login({ account, slot: 0 });
    await sleep(900);
    const ui = latestUserInfo(client.received);
    assert.ok(ui, 'login(' + account + '): no complete UserInfo');
    return { client, ui };
}

async function waitForNpc(client, templateId, timeoutMs = 9000) {
    const deadline = Date.now() + timeoutMs;
    let last = [];
    while (Date.now() < deadline) {
        const seen = new Map();
        for (const p of client.received) {
            if (p.name !== 'NpcInfo') continue;
            const info = parseNpcInfo(p);
            if (!info || info.templateId !== templateId) continue;
            const dist = Math.hypot(info.locX - client.actorLoc.locX, info.locY - client.actorLoc.locY);
            if (dist <= 900) seen.set(info.objectId, { ...info, dist: Math.round(dist) });
        }
        last = [...seen.values()];
        if (last.length > 0) return last[0];
        await sleep(300);
    }
    throw new Error('No NpcInfo for template ' + templateId + ' within 900 units of ' + JSON.stringify(client.actorLoc) + '; observed=' + JSON.stringify(client.received.filter((p) => p.name === 'NpcInfo').map(parseNpcInfo).filter(Boolean)));
}

async function selectNpc(client, npc) {
    const seq = client.seq;
    client.action(npc.objectId, { locX: npc.locX, locY: npc.locY, locZ: npc.locZ });
    await client.packet('DestSelected', { sinceSeq: seq, timeoutMs: 3000, match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === npc.objectId });
}

async function dieToGremlin(client, charId, label, timeoutMs = 18000) {
    const gremlin = await waitForNpc(client, GREMLIN);
    await selectNpc(client, gremlin);
    const deadline = Date.now() + timeoutMs;
    const seq = client.seq;
    let diePkt = null;
    while (Date.now() < deadline && !diePkt) {
        client.attack(gremlin.objectId, { locX: gremlin.locX, locY: gremlin.locY, locZ: gremlin.locZ });
        try {
            diePkt = await client.packet('Die', { sinceSeq: seq, timeoutMs: 1300, match: (p) => parseDie(p) === charId });
        } catch (_) { /* keep attacking */ }
        if (!diePkt) await sleep(250);
    }
    assert.ok(diePkt, label + ': player did not die to Gremlin; recent packets=' + JSON.stringify(summarize(client.receivedAfter(seq), 30)));
    await sleep(700);
    return gremlin;
}

function deathRow(dbPath, charId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT expBeforeDeath, expLost, expAfterDeath, pendingRestoration, resolutionReason, resolvedAt FROM character_death_experience WHERE characterId = ?').get(charId);
        if (!row) return null;
        return {
            expBeforeDeath: Number(row.expBeforeDeath), expLost: Number(row.expLost), expAfterDeath: Number(row.expAfterDeath),
            pending: Number(row.pendingRestoration) === 1, resolutionReason: row.resolutionReason, resolvedAt: row.resolvedAt
        };
    });
}

function charProgress(dbPath, charId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT id, name, classId, level, exp, sp, hp, maxHp, mp, maxMp FROM characters WHERE id = ?').get(charId);
        return { ...row, id: Number(row.id), classId: Number(row.classId), level: Number(row.level), exp: Number(row.exp), sp: Number(row.sp), hp: Number(row.hp), maxHp: Number(row.maxHp), mp: Number(row.mp), maxMp: Number(row.maxMp) };
    });
}

function skillLevels(dbPath, charId) {
    return withDb(dbPath, (db) => Object.fromEntries(db.prepare('SELECT selfId, level FROM skills WHERE characterId = ?').all(charId).map((r) => [Number(r.selfId), Number(r.level)])));
}

function itemAmount(dbPath, charId, selfId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare('SELECT COALESCE(SUM(amount), 0) AS total FROM items WHERE characterId = ? AND selfId = ?').get(charId, selfId);
        return Number(row.total);
    });
}

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    if (!fs.existsSync(opts.binary)) throw new Error('l2-server binary not found: ' + opts.binary);
    const work = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-death-quest-smoke-'));
    const dbPath = path.join(work, 'world.sqlite');
    const iniPath = path.join(work, 'smoke.ini');
    const readyFile = path.join(work, 'ready.json');
    const logs = { text: '' };
    const paths = { iniPath, readyFile };
    const evidence = { work };
    let proc = null;
    try {
        fs.writeFileSync(iniPath, buildIni(dbPath));
        // Boot once so the server creates the schema, then seed deterministic rows.
        proc = spawnServer(opts, paths, logs);
        await waitForReady(proc, readyFile, logs);
        await stopServer(proc, 'schema bootstrap');
        proc = null;
        try { fs.rmSync(readyFile, { force: true }); } catch (_) { /* ignore */ }
        const ids = seedWorld(dbPath);
        Object.assign(evidence, ids);
        // Boot the scenario server.
        proc = spawnServer(opts, paths, logs);
        const ready = await waitForReady(proc, readyFile, logs);
        evidence.ports = { auth: ready.authPort, game: ready.gamePort };
        const port = ready.gamePort;

        // --- Scenario 1/2: death penalty -> Oracle 1016 WIT-scaled resurrection.
        const victim = await loginClient(port, VICTIM_ACCOUNT, opts.timeoutMs);
        const oracle = await loginClient(port, ORACLE_ACCOUNT, opts.timeoutMs);
        assert.equal(oracle.ui.state.classId, 29, 'Oracle must load as class 29');
        const victimUi0 = victim.ui.state;
        assert.deepStrictEqual({ level: victimUi0.level, exp: victimUi0.exp, classId: victimUi0.classId }, { level: 10, exp: VICTIM_START_EXP, classId: 10 }, 'Victim starts at level 10 / 55000 EXP');
        // AOI announces another player with CharInfo (0x03): x,y,z,boat,actorId.
        await oracle.client.packet('CharInfo', { sinceSeq: 0, timeoutMs: 5000, match: (p) => p.body.length >= 21 && p.body.readUInt32LE(17) === ids.victimId });
        await dieToGremlin(victim.client, ids.victimId, 'resurrection victim');
        let dbRow = charProgress(dbPath, ids.victimId);
        assert.deepStrictEqual([dbRow.level, dbRow.exp], [10, VICTIM_AFTER_DEATH_EXP], 'Level 10 death must lose 2038 EXP (55000 -> 52962)');
        let row = deathRow(dbPath, ids.victimId);
        assert.ok(row && row.pending, 'death must persist pending character_death_experience');
        assert.deepStrictEqual([row.expBeforeDeath, row.expLost, row.expAfterDeath], [VICTIM_START_EXP, LOST_L10, VICTIM_AFTER_DEATH_EXP]);
        evidence.deathPenalty = { charId: ids.victimId, after: { level: dbRow.level, exp: dbRow.exp }, row };
        console.log('PASS death penalty: 55000 -> 52962, pending row expLost=' + row.expLost);

        const oracleTargetSeq = oracle.client.seq;
        oracle.client.action(ids.victimId, { locX: HUNT.x, locY: HUNT.y, locZ: HUNT.z });
        await oracle.client.packet('DestSelected', { sinceSeq: oracleTargetSeq, timeoutMs: 4000, match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === ids.victimId });
        const reviveSeq = victim.client.seq;
        const oracleCastSeq = oracle.client.seq;
        oracle.client.skillUse(1016);
        const revivePkt = await victim.client.packet('Revive', { sinceSeq: reviveSeq, timeoutMs: 9000, match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === ids.victimId });
        await sleep(700);
        dbRow = charProgress(dbPath, ids.victimId);
        assert.equal(dbRow.level, 10, 'resurrection keeps level 10');
        assert.equal(EXPECTED_ORACLE_RESTORE, 1418, '2038 * 69.6% references 1418');
        assert.equal(dbRow.exp, VICTIM_AFTER_RESURRECT_EXP, 'Elven Oracle WIT 23 / power 60 restores 69.6% = 1418 -> 54380');
        row = deathRow(dbPath, ids.victimId);
        assert.ok(row && !row.pending && row.resolutionReason === 'resurrection', 'death row must resolve as resurrection');
        const expectedReviveHp = Math.floor(dbRow.maxHp * 0.7 + 0.5);
        assert.equal(dbRow.hp, expectedReviveHp, 'resurrection revives at 70% max HP');
        const victimUi1 = latestUserInfo(victim.client.received);
        assert.ok(victimUi1 && victimUi1.state.exp === VICTIM_AFTER_RESURRECT_EXP, 'victim UserInfo must show restored EXP ' + VICTIM_AFTER_RESURRECT_EXP);
        const oracleWindow = oracle.client.receivedAfter(oracleCastSeq);
        assert.ok(oracleWindow.some((p) => p.name === 'SocialAction' && p.body.length >= 9 && p.body.readUInt32LE(1) === ids.victimId && p.body.readInt32LE(5) === 9), 'resurrection emits SocialAction 9');
        evidence.oracleResurrection = { reviveSeq: revivePkt.seq, restorePct: ORACLE_WIT_23_PCT, restored: EXPECTED_ORACLE_RESTORE, after: { level: dbRow.level, exp: dbRow.exp, hp: dbRow.hp, maxHp: dbRow.maxHp }, row };
        console.log('PASS Oracle 1016 WIT-scaled resurrection: 69.6% -> restored ' + EXPECTED_ORACLE_RESTORE + ', exp ' + dbRow.exp + ', row resurrection');
        await victim.client.logoutAndClose();
        await oracle.client.logoutAndClose();

        // --- Scenario 3: second death -> RestartPoint(0) clears the row.
        const victim2 = await loginClient(port, VICTIM2_ACCOUNT, opts.timeoutMs);
        await dieToGremlin(victim2.client, ids.victim2Id, 'restart victim');
        dbRow = charProgress(dbPath, ids.victim2Id);
        assert.deepStrictEqual([dbRow.level, dbRow.exp], [10, VICTIM_AFTER_DEATH_EXP], 'second victim loses ' + LOST_L10 + ' EXP');
        row = deathRow(dbPath, ids.victim2Id);
        assert.ok(row && row.pending, 'second victim pending row');
        const restartSeq = victim2.client.seq;
        victim2.client.sendRaw(0x6d, Buffer.alloc(4));
        await victim2.client.packet('Revive', { sinceSeq: restartSeq, timeoutMs: 7000, match: (p) => p.body.length >= 5 && p.body.readUInt32LE(1) === ids.victim2Id });
        await sleep(700);
        dbRow = charProgress(dbPath, ids.victim2Id);
        row = deathRow(dbPath, ids.victim2Id);
        assert.deepStrictEqual([dbRow.level, dbRow.exp], [10, VICTIM_AFTER_DEATH_EXP], 'RestartPoint must not restore penalized EXP');
        assert.ok(row && !row.pending && row.resolutionReason === 'restart_to_town', 'RestartPoint(0) resolves row as restart_to_town');
        evidence.restartPoint = { after: { level: dbRow.level, exp: dbRow.exp }, row };
        console.log('PASS RestartPoint(0): exp stays ' + dbRow.exp + ', row cleared restart_to_town');
        await victim2.client.logoutAndClose();

        // --- Scenario 4: Overhit Power Strike kill -> SystemMessage 361 + bonus EXP.
        const fighter = await loginClient(port, OVERHIT_ACCOUNT, opts.timeoutMs);
        const fighterUi0 = fighter.ui.state;
        assert.deepStrictEqual({ level: fighterUi0.level, exp: fighterUi0.exp, sp: fighterUi0.sp }, { level: 1, exp: 0, sp: 0 }, 'Overhit fighter starts at level 1 / 0 EXP');
        const gremlin = await waitForNpc(fighter.client, GREMLIN);
        // Gremlin spawns can be up to ~700 units away; walk next to it so the
        // melee-range overhit skill starts immediately (same as a player would).
        fighter.client.walk({ locX: gremlin.locX - 20, locY: gremlin.locY, locZ: gremlin.locZ });
        await sleep(5500);
        await selectNpc(fighter.client, gremlin);
        const castSeq = fighter.client.seq;
        fighter.client.skillUse(3);
        let msg95;
        try {
            msg95 = await fighter.client.packet('SystemMessage', { sinceSeq: castSeq, timeoutMs: 10000, match: (p) => parseConsoleText(p)?.textId === 95 });
        } catch (err) {
            throw new Error('overhit: no ConsoleText 95 after skillUse(3): ' + err.message
                + '; gremlin=' + JSON.stringify(gremlin)
                + '; fighter=' + JSON.stringify(latestUserInfo(fighter.client.received)?.state)
                + '; names=' + JSON.stringify(summarize(fighter.client.receivedAfter(castSeq), 40)));
        }
        await sleep(600);
        const fightWindow = fighter.client.receivedAfter(castSeq);
        const texts = fightWindow.filter((p) => p.name === 'SystemMessage').map((p) => parseConsoleText(p)).filter(Boolean);
        assert.ok(texts.some((t) => t.textId === 361), 'overhit kill must emit SystemMessage 361: ' + JSON.stringify(texts));
        const parsed95 = parseConsoleText(msg95);
        assert.deepStrictEqual(parsed95.args, [36, 2], 'overhit Gremlin: base 29/2 + round(29*0.25)=7/0 bonus = 36/2');
        dbRow = charProgress(dbPath, ids.overhitId);
        assert.deepStrictEqual([dbRow.level, dbRow.exp, dbRow.sp], [1, 36, 2], 'overhit DB progress 0 + 36 EXP / 2 SP');
        evidence.overhit = { texts: texts.slice(0, 8), expArgs: parsed95.args, after: { level: dbRow.level, exp: dbRow.exp, sp: dbRow.sp } };
        console.log('PASS overhit skill kill: SystemMessage 361 + ConsoleText 95 [36,2], exp 36');
        await fighter.client.logoutAndClose();

        // --- Scenario 5: Q303 turn-in scales 2000 EXP x30 -> 60000 and levels 14 -> 15.
        const hero = await loginClient(port, QUEST_ACCOUNT, opts.timeoutMs);
        const heroUi0 = hero.ui.state;
        assert.deepStrictEqual({ level: heroUi0.level, exp: heroUi0.exp }, { level: 14, exp: 253500 }, 'Quest hero starts at level 14 / 253500 EXP');
        assert.equal(itemAmount(dbPath, ids.questId, ARROWHEAD), 10, 'Q303 hero carries 10 arrowheads');
        const minia = await waitForNpc(hero.client, MINIA);
        await selectNpc(hero.client, minia);
        const htmlSeq = hero.client.seq;
        hero.client.action(minia.objectId, { locX: minia.locX, locY: minia.locY, locZ: minia.locZ });
        await hero.client.packet('NpcHtml', { sinceSeq: htmlSeq, timeoutMs: 5000 });
        hero.client.bypass('quest 303 start');
        await sleep(500);
        const turnInSeq = hero.client.seq;
        hero.client.bypass('quest 303 show_quest');
        const quest95 = await hero.client.packet('SystemMessage', { sinceSeq: turnInSeq, timeoutMs: 9000, match: (p) => parseConsoleText(p)?.textId === 95 });
        await sleep(900);
        const questWindow = hero.client.receivedAfter(turnInSeq);
        const questTexts = questWindow.filter((p) => p.name === 'SystemMessage').map((p) => parseConsoleText(p)).filter(Boolean);
        assert.deepStrictEqual(parseConsoleText(quest95).args, [60000, 0], 'questExpRate=30 scales Q303 2000 EXP to 60000');
        assert.ok(questTexts.some((t) => t.textId === 96), 'level-up ConsoleText 96: ' + JSON.stringify(questTexts));
        assert.ok(questWindow.some((p) => p.name === 'SocialAction' && p.body.length >= 9 && p.body.readUInt32LE(1) === ids.questId && p.body.readInt32LE(5) === 15), 'level-up SocialAction 15');
        const skillsPkt = questWindow.find((p) => p.name === 'SkillsList');
        assert.ok(skillsPkt, 'SkillsList must be emitted on quest level-up');
        const skillMap = {};
        {
            let off = 5;
            const count = skillsPkt.body.readInt32LE(1);
            for (let i = 0; i < count; i += 1) {
                const level = skillsPkt.body.readInt32LE(off + 4);
                const id = skillsPkt.body.readInt32LE(off + 8);
                skillMap[id] = level;
                off += 12;
            }
        }
        for (const [id, level] of [[3, 9], [16, 9], [56, 9], [141, 3], [142, 5]]) {
            assert.equal(skillMap[id], level, 'SkillsList Level 15 skill ' + id);
        }
        const heroDb = charProgress(dbPath, ids.questId);
        assert.deepStrictEqual([heroDb.level, heroDb.exp], [15, 313500], '253500 + 60000 EXP must resolve level 15 / 313500');
        assert.equal(heroDb.hp, heroDb.maxHp, 'level-up fills HP');
        assert.equal(heroDb.mp, heroDb.maxMp, 'level-up fills MP');
        const persistedSkills = skillLevels(dbPath, ids.questId);
        for (const [id, level] of [[3, 9], [16, 9], [56, 9], [141, 3], [142, 5]]) {
            assert.equal(persistedSkills[id], level, 'DB Level 15 skill ' + id);
        }
        assert.equal(itemAmount(dbPath, ids.questId, ARROWHEAD), 0, 'Q303 consumes 10 arrowheads');
        assert.ok(itemAmount(dbPath, ids.questId, ADENA) >= 1000, 'Q303 grants 1000 Adena');
        const heroUi1 = latestUserInfo(hero.client.received);
        assert.ok(heroUi1 && heroUi1.state.level === 15 && heroUi1.state.exp === 313500, 'UserInfo reflects level 15 / 313500 EXP');
        evidence.quest = { expArgs: parseConsoleText(quest95).args, after: { level: heroDb.level, exp: heroDb.exp, hp: heroDb.hp, maxHp: heroDb.maxHp }, skills: persistedSkills, arrowheads: itemAmount(dbPath, ids.questId, ARROWHEAD), adena: itemAmount(dbPath, ids.questId, ADENA) };
        console.log('PASS quest reward scaling + level-up: 2000 x30 = 60000, level 14 -> 15 at 313500, Level 15 skills');
        await hero.client.logoutAndClose();

        // --- Scenario 6: Newly registered scripted quest Q003 over real TCP.
        const de = await loginClient(port, SCRIPTED_ACCOUNT, opts.timeoutMs);
        const deBefore = charProgress(dbPath, ids.scriptedId);
        const deAdenaBefore = itemAmount(dbPath, ids.scriptedId, ADENA);
        const talloth = await waitForNpc(de.client, TALLOTH);
        await selectNpc(de.client, talloth);
        const q3HtmlSeq = de.client.seq;
        de.client.action(talloth.objectId, { locX: talloth.locX, locY: talloth.locY, locZ: talloth.locZ });
        await de.client.packet('NpcHtml', { sinceSeq: q3HtmlSeq, timeoutMs: 5000 });
        const q3AcceptSeq = de.client.seq;
        de.client.bypass('quest 3 start');
        const q3ListPkt = await de.client.packet('QuestList', { sinceSeq: q3AcceptSeq, timeoutMs: 5000 });
        assert.ok(q3ListPkt && q3ListPkt.body.length >= 9, 'Q003 accept must emit QuestList');
        let foundQ3 = false;
        const qCount = q3ListPkt.body.readInt16LE(1);
        for (let i = 0; i < qCount && 3 + (i + 1) * 8 <= q3ListPkt.body.length; i += 1) {
            if (q3ListPkt.body.readInt32LE(3 + i * 8) === 3) foundQ3 = true;
        }
        assert.ok(foundQ3, 'QuestList must contain started Q003');
        await de.client.logoutAndClose();
        // Advance persisted row to cond=2 offline (normally set by the 3rd quest drop),
        // then relogin to also verify persistence + completion over real TCP.
        withDb(dbPath, (db) => {
            const row = db.prepare('SELECT variables FROM character_quests WHERE characterId = ? AND questId = 3').get(ids.scriptedId);
            const vars = JSON.parse(row?.variables || '{}');
            vars.cond = '2';
            db.prepare('UPDATE character_quests SET variables = ? WHERE characterId = ? AND questId = 3').run(JSON.stringify(vars), ids.scriptedId);
        });
        const de2 = await loginClient(port, SCRIPTED_ACCOUNT, opts.timeoutMs);
        const talloth2 = await waitForNpc(de2.client, TALLOTH);
        await selectNpc(de2.client, talloth2);
        const q3DoneSeq = de2.client.seq;
        de2.client.action(talloth2.objectId, { locX: talloth2.locX, locY: talloth2.locY, locZ: talloth2.locZ });
        const q3DoneHtmlPkt = await de2.client.packet('NpcHtml', { sinceSeq: q3DoneSeq, timeoutMs: 5000 });
        let q3DoneHtml = '';
        if (q3DoneHtmlPkt.buffer && q3DoneHtmlPkt.buffer.length >= 9) {
            let end = 7;
            while (end + 1 < q3DoneHtmlPkt.buffer.length && !(q3DoneHtmlPkt.buffer[end] === 0 && q3DoneHtmlPkt.buffer[end + 1] === 0)) {
                end += 2;
            }
            q3DoneHtml = q3DoneHtmlPkt.buffer.toString('ucs2', 7, end);
        }
        assert.ok(q3DoneHtml.includes('The seal has been broken'), 'Q003 completion HTML must confirm reward, got: ' + q3DoneHtml);
        await sleep(500);
        const deAfter = charProgress(dbPath, ids.scriptedId);
        const scrollAmt = itemAmount(dbPath, ids.scriptedId, ENCHANT_ARMOR_D);
        const deAdenaAfter = itemAmount(dbPath, ids.scriptedId, ADENA);
        const q3Row = withDb(dbPath, (db) => db.prepare('SELECT state FROM character_quests WHERE characterId = ? AND questId = 3').get(ids.scriptedId));
        assert.equal(q3Row?.state, 'completed', 'Q003 must persist as completed');
        assert.equal(scrollAmt, 1, 'Q003 must award Scroll: Enchant Armor (Grade D) 956');
        assert.equal(deAdenaAfter - deAdenaBefore, 0, 'Q003 must award 0 Adena in C4');
        assert.equal(deAfter.exp - deBefore.exp, 0, 'Q003 must award 0 EXP in C4');
        evidence.scriptedQ003 = { state: q3Row?.state, scrollAmt, adenaDelta: deAdenaAfter - deAdenaBefore, expDelta: deAfter.exp - deBefore.exp };
        console.log('PASS scripted Q003 live TCP: accept -> QuestList -> relogin -> complete -> item 956, 0 Adena / 0 EXP');
        await de2.client.logoutAndClose();

        evidence.result = 'GREEN';
        if (opts.json) console.log(JSON.stringify(evidence, null, 2));
        else console.log('GREEN live death/quest smoke: all 6 scenarios passed');
    } catch (err) {
        console.error('RED live death/quest smoke: ' + (err && err.stack ? err.stack : err));
        if (logs.text) console.error('--- server log tail ---\n' + logs.text.slice(-2500));
        process.exitCode = 1;
    } finally {
        try { await stopServer(proc); } catch (_) { /* ignore */ }
        if (process.exitCode) {
            console.error('Artifacts kept at ' + work);
        } else {
            try { fs.rmSync(work, { recursive: true, force: true }); } catch (_) { /* ignore */ }
        }
    }
}

main();
