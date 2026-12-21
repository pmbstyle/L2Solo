#!/usr/bin/env node
'use strict';

/**
 * Live multi-client Echelon 2 end-to-end regression smoke test.
 *
 * Boots an isolated native l2-server on ephemeral ports with a throwaway SQLite
 * database, drives the real C4 GameServer protocol with vendored headless
 * clients, and asserts positive + negative controls across core Echelon 2
 * runtime subsystems:
 *
 *   1. Command Channel (`.cc`):
 *      - negative: clanless leader cannot `.cc create`
 *      - positive: level-5 clan leader in a party opens CC #1
 *      - negative: target party leader declining `.cc invite` does not join
 *      - positive: target party leader accepting `.cc invite` joins CC #1
 *      - cleanup:  target leaves CC cleanly
 *   2. Castle Manor (`Manor Manager`, template 8402, Goddard):
 *      - positive: nearby player receives Manor Manager HTML (no lord link)
 *      - positive: `bypass manor seed_info` returns seed listing HTML
 *      - negative: non-lord `bypass manor configure` is rejected
 *      - negative: player with active Manor talk walks >250u away and `bypass manor menu`
 *                  returns ActionFailed with zero NpcHtml packets
 *   3. Seven Signs (`Priest of Dawn`, template 8692, Goddard):
 *      - negative: 0-Adena player rejected on Record of Seven Signs purchase
 *      - positive: funded player buys item 5707 for 500 Adena (`Purchased Record of the Seven Signs.`)
 *      - positive: item 5707 and deducted Adena survive a full server restart
 *      - positive: using item 5707 returns Seven Signs SSQStatus (0xf5) page 1
 *   4. Strict clean shutdown (`exit 0`) on every phase.
 *
 * Usage:
 *   node scripts/live-echelon2-smoke.js [--binary <path>] [--data-dir <path>]
 *                                       [--json] [--timeout-ms <ms>]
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

const REPO_ROOT = path.resolve(__dirname, '..');

const ADENA_ID = 57;
const RECORD_OF_SEVEN_SIGNS_ID = 5707;
const RECORD_PRICE = 500;
const MANOR_MANAGER_GODDARD_ID = 8402;
const PRIEST_OF_DAWN_GODDARD_ID = 8692;
const MANOR_SPOT = { x: 145704, y: -57104, z: -2976 };
const PRIEST_SPOT = { x: 148256, y: -55504, z: -2776 };

const ACCOUNTS = [
    { account: 'headless_1', name: 'HeadlessChar1' },
    { account: 'headless_2', name: 'HeadlessChar2' },
    { account: 'headless_3', name: 'HeadlessChar3' },
    { account: 'headless_4', name: 'HeadlessChar4' }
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
                'Usage: node scripts/live-echelon2-smoke.js [options]',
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
    if (!Number.isFinite(opts.timeoutMs) || opts.timeoutMs < 500) {
        throw new Error('Invalid --timeout-ms');
    }
    return opts;
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const toLoc = (spot) => ({ locX: spot.x, locY: spot.y, locZ: spot.z });

// ---------------------------------------------------------------------------
// Packet parsers
// ---------------------------------------------------------------------------

function readUcs2ZAt(buf, offset) {
    let end = offset;
    while (end + 1 < buf.length && !(buf[end] === 0 && buf[end + 1] === 0)) end += 2;
    return {
        value: buf.subarray(offset, end).toString('utf16le'),
        next: Math.min(buf.length, end + 2)
    };
}

function parseSpeak(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 13 || b[0] !== 0x4a) return null;
    const speakerId = b.readInt32LE(1);
    const type = b.readInt32LE(5);
    const speaker = readUcs2ZAt(b, 9);
    const text = readUcs2ZAt(b, speaker.next);
    return { speakerId, type, speaker: speaker.value, text: text.value };
}

function parseNpcHtml(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 7 || b[0] !== 0x0f) return null;
    const objectId = b.readUInt32LE(1);
    const html = readUcs2ZAt(b, 5).value;
    return { objectId, html };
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

function parseAskForTeamUp(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 7 || b[0] !== 0x39) return null;
    const name = readUcs2ZAt(b, 1);
    return { name: name.value, distribution: b.readInt32LE(name.next) };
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

function setCharLocation(dbPath, charId, loc) {
    withDb(dbPath, (db) => {
        db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE id = ?')
            .run(loc.x, loc.y, loc.z, charId);
    });
}

function seedLevel5Clan(dbPath, leaderCharId, clanName) {
    return withDb(dbPath, (db) => {
        const info = db.prepare(
            'INSERT INTO clans (name, level, leaderId) VALUES (?, 5, ?)'
        ).run(clanName, leaderCharId);
        const clanId = Number(info.lastInsertRowid);
        db.prepare('UPDATE characters SET clanId = ? WHERE id = ?').run(clanId, leaderCharId);
        return clanId;
    });
}

function insertItem(dbPath, charId, selfId, name, amount) {
    withDb(dbPath, (db) => {
        db.prepare(
            'INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, ?, 0, 0, 0, ?)'
        ).run(selfId, name, amount, charId);
    });
}

function queryItemAmount(dbPath, charId, selfId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare(
            'SELECT COALESCE(SUM(amount), 0) AS total FROM items WHERE characterId = ? AND selfId = ?'
        ).get(charId, selfId);
        return Number(row ? row.total : 0);
    });
}

function queryItemObjectId(dbPath, charId, selfId) {
    return withDb(dbPath, (db) => {
        const row = db.prepare(
            'SELECT id FROM items WHERE characterId = ? AND selfId = ? ORDER BY id LIMIT 1'
        ).get(charId, selfId);
        assert.ok(row && row.id, 'Expected item ' + selfId + ' for character ' + charId);
        return Number(row.id);
    });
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
        '[SevenSigns]', 'enabled = true', 'botParticipation = false',
        '[General]', 'maxLevel = 78', 'progressionPreset = x1', 'expRate = 1.0', 'spRate = 1.0', ''
    ].join('\n');
}

function spawnServer(opts, paths, logs) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof'];
    if (opts.dataDir) args.push('--data-dir', opts.dataDir);
    const env = { ...process.env, L2NODE_CONFIG_FILE: paths.iniPath, L2NODE_SHARED_CONFIG_FILE: '' };
    const proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
    proc.stdin?.on('error', () => {});
    proc.on('error', (err) => {
        logs.spawnError = err;
        logs.text += '\nspawn error: ' + (err && err.message ? err.message : String(err));
    });
    proc.stdout.on('data', (chunk) => { logs.text += chunk.toString(); });
    proc.stderr.on('data', (chunk) => { logs.text += chunk.toString(); });
    return proc;
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 30000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (logs.spawnError) {
            throw new Error('l2-server failed to spawn: ' + logs.spawnError.message);
        }
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited before ready: ' + logs.text.slice(-800));
        }
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0 && Number.isInteger(ready.gamePort) && ready.gamePort > 0) {
                return ready;
            }
        } catch (_) { /* not ready yet */ }
        await sleep(100);
    }
    throw new Error('l2-server did not become ready in ' + timeoutMs + 'ms: ' + logs.text.slice(-800));
}

async function stopServer(proc, { strict = false, label = 'clean shutdown', logTail = null } = {}) {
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
    const state = {
        exitCode: proc.exitCode,
        signalCode: proc.signalCode,
        clean: proc.signalCode === null && proc.exitCode === 0
    };
    if (strict) {
        const tail = logTail ? '\n--- l2-server log tail ---\n' + logTail() : '';
        assert.strictEqual(proc.signalCode, null, label + ': terminated by signal ' + proc.signalCode + tail);
        assert.strictEqual(proc.exitCode, 0, label + ': expected exit code 0, got ' + proc.exitCode + tail);
    }
    return state;
}

// ---------------------------------------------------------------------------
// Main scenario
// ---------------------------------------------------------------------------

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    const result = { ok: false, binary: opts.binary, checks: [], evidence: {}, error: null };
    const check = (name, detail) => {
        result.checks.push({ name, ok: true, ...(detail ? { detail } : {}) });
        if (!opts.json) console.log('[PASS] ' + name + (detail ? ' ' + JSON.stringify(detail) : ''));
    };

    if (!fs.existsSync(opts.binary)) {
        result.error = 'Native binary not found: ' + opts.binary;
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else console.error('[FAIL] ' + result.error);
        process.exitCode = 1;
        return;
    }

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-live-echelon2-'));
    const dbPath = path.join(tmpDir, 'nodel2.sqlite');
    const iniPath = path.join(tmpDir, 'isolated.ini');
    const readyFile = path.join(tmpDir, 'ready.json');
    const paths = { dbPath, iniPath, readyFile };
    fs.writeFileSync(iniPath, buildIni(dbPath));
    const logs = { text: '' };
    let proc = null;
    let ready = null;
    const openClients = [];
    const openClient = () => {
        const client = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs });
        openClients.push(client);
        return client;
    };

    const waitForSpeakMatching = async (client, sinceSeq, predicate, label) => {
        const pkt = await client.packet('Speak', {
            sinceSeq,
            timeoutMs: opts.timeoutMs,
            match: (p) => {
                const s = parseSpeak(p);
                return Boolean(s && predicate(s));
            }
        });
        const parsed = parseSpeak(pkt);
        assert.ok(parsed, 'Expected Speak packet for ' + label);
        return parsed;
    };

    const waitForNpcByTemplate = async (client, templateId, label) => {
        const existing = client.receivedAfter(0).find((p) => {
            const info = parseNpcInfo(p);
            return info && info.templateId === templateId;
        });
        if (existing) return parseNpcInfo(existing);
        const pkt = await client.packet('NpcInfo', {
            sinceSeq: 0,
            timeoutMs: opts.timeoutMs,
            match: (p) => {
                const info = parseNpcInfo(p);
                return Boolean(info && info.templateId === templateId);
            }
        });
        const parsed = parseNpcInfo(pkt);
        assert.ok(parsed, 'Expected NpcInfo for ' + label);
        return parsed;
    };

    const talkToNpc = async (client, npc, spot, label) => {
        const seq = client.receivedAfter(0).length;
        // C4 targets an NPC on the first Action click and opens its HTML dialog on the second.
        client.action(npc.objectId, toLoc(spot));
        await sleep(80);
        client.action(npc.objectId, toLoc(spot));
        const pkt = await client.packet('NpcHtml', { sinceSeq: seq, timeoutMs: opts.timeoutMs });
        const html = parseNpcHtml(pkt);
        assert.ok(html, 'Expected NpcHtml for ' + label);
        return html;
    };

    const closeAllClients = async () => {
        while (openClients.length > 0) {
            const c = openClients.pop();
            try { await c.logoutAndClose({ timeoutMs: 1200 }); } catch (_) { c.close(); }
        }
    };

    const formParty = async (leader, member, memberName) => {
        const askSeq = member.receivedAfter(0).length;
        leader.askForTeamUp(memberName, 0);
        const askPkt = await member.packet('AskForTeamUp', { sinceSeq: askSeq, timeoutMs: opts.timeoutMs });
        const ask = parseAskForTeamUp(askPkt);
        assert.ok(ask, 'Expected AskForTeamUp packet');
        const joinSeq = leader.receivedAfter(0).length;
        member.answerForTeamUp(1);
        await leader.packet('PartySmallWindowAdd', { sinceSeq: joinSeq, timeoutMs: opts.timeoutMs });
    };

    try {
        // Phase 1: bootstrap characters and verify clanless .cc create negative control
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        for (const a of ACCOUNTS) {
            const c = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs });
            try {
                const auth = await c.authenticate({ account: a.account });
                if (auth.characters.count === 0) {
                    await c.createChar({ name: a.name, race: 0, sex: 0, classId: 0 });
                }
            } finally {
                c.close();
            }
        }
        const charIds = Object.fromEntries(ACCOUNTS.map((a) => [a.account, getCharId(dbPath, a.name)]));

        const probe = openClient();
        await probe.login({ account: ACCOUNTS[0].account });
        const ccNegSeq = probe.receivedAfter(0).length;
        probe.say('.cc create');
        await probe.packet('ActionFailed', { sinceSeq: ccNegSeq, timeoutMs: opts.timeoutMs });
        const ccNegMsg = await waitForSpeakMatching(
            probe,
            ccNegSeq,
            (s) => s.text.includes('Cannot create command channel'),
            'clanless .cc create rejection'
        );
        check('cc.create.negative_no_clan', { text: ccNegMsg.text });
        await closeAllClients();

        // Clean stop, seed level-5 clan + Adena + NPC locations, restart
        const stop1 = await stopServer(proc, { strict: true, label: 'phase1 shutdown', logTail: () => logs.text.slice(-1200) });
        proc = null;
        check('server.phase1_clean_stop', stop1);

        const clanId = seedLevel5Clan(dbPath, charIds.headless_1, 'HeadlessClan');
        insertItem(dbPath, charIds.headless_1, ADENA_ID, 'Adena', 10000);
        setCharLocation(dbPath, charIds.headless_1, MANOR_SPOT);
        setCharLocation(dbPath, charIds.headless_2, PRIEST_SPOT);
        setCharLocation(dbPath, charIds.headless_3, MANOR_SPOT);
        setCharLocation(dbPath, charIds.headless_4, MANOR_SPOT);
        result.evidence.clanId = clanId;

        if (fs.existsSync(readyFile)) fs.unlinkSync(readyFile);
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);

        const c1 = openClient();
        const c2 = openClient();
        const c3 = openClient();
        const c4 = openClient();
        await c1.login({ account: ACCOUNTS[0].account });
        await c2.login({ account: ACCOUNTS[1].account });
        await c3.login({ account: ACCOUNTS[2].account });
        await c4.login({ account: ACCOUNTS[3].account });

        // Phase 2: Command Channel consent flow (2 distinct parties)
        await formParty(c1, c2, ACCOUNTS[1].name);
        await formParty(c3, c4, ACCOUNTS[3].name);

        const createSeq = c1.receivedAfter(0).length;
        c1.say('.cc create');
        const createdMsg = await waitForSpeakMatching(
            c1,
            createSeq,
            (s) => s.text.includes('Command channel #') && s.text.includes('opened'),
            '.cc create'
        );
        check('cc.create.positive_level5_clan', { text: createdMsg.text });

        // Negative control: invite then decline does NOT join
        const inv1Seq = c3.receivedAfter(0).length;
        c1.say('.cc invite ' + ACCOUNTS[2].name);
        const inv1Msg = await waitForSpeakMatching(
            c3,
            inv1Seq,
            (s) => s.text.includes('invites your party to command channel'),
            '.cc invite (decline)'
        );
        const decSeq = c3.receivedAfter(0).length;
        c3.say('.cc decline');
        const decMsg = await waitForSpeakMatching(
            c3,
            decSeq,
            (s) => s.text.includes('Command channel invitation declined'),
            '.cc decline'
        );
        const leaveNegSeq = c3.receivedAfter(0).length;
        c3.say('.cc leave');
        await c3.packet('ActionFailed', { sinceSeq: leaveNegSeq, timeoutMs: opts.timeoutMs });
        const leaveNegMsg = await waitForSpeakMatching(
            c3,
            leaveNegSeq,
            (s) => s.text.includes('Your party is not in a command channel.'),
            '.cc leave negative'
        );
        check('cc.invite_decline.negative_stays_out', { invite: inv1Msg.text, decline: decMsg.text, leave: leaveNegMsg.text });

        // Positive control: invite then accept joins 2 parties
        const inv2Seq = c3.receivedAfter(0).length;
        c1.say('.cc invite ' + ACCOUNTS[2].name);
        await waitForSpeakMatching(
            c3,
            inv2Seq,
            (s) => s.text.includes('invites your party to command channel'),
            '.cc invite (accept)'
        );
        const accSeq = c3.receivedAfter(0).length;
        c3.say('.cc accept');
        const accMsg = await waitForSpeakMatching(
            c3,
            accSeq,
            (s) => s.text.includes('Your party joined command channel #') && s.text.includes('2 parties'),
            '.cc accept'
        );
        check('cc.invite_accept.positive_joined', { text: accMsg.text });

        const leaveSeq = c3.receivedAfter(0).length;
        c3.say('.cc leave');
        await waitForSpeakMatching(
            c3,
            leaveSeq,
            (s) => s.text.includes('Command channel #'),
            '.cc leave'
        );

        // Phase 3: Castle Manor Manager NPC talk & bypasses (positive + negative)
        const manorNpc = await waitForNpcByTemplate(c1, MANOR_MANAGER_GODDARD_ID, 'Goddard Manor Manager');
        const manorTalkHtml = await talkToNpc(c1, manorNpc, MANOR_SPOT, 'Goddard Manor Manager');
        assert.ok(manorTalkHtml.html.includes('Manor Manager'), 'Expected Manor Manager HTML');
        assert.ok(manorTalkHtml.html.includes('bypass -h manor seed_info'), 'Expected seed_info link');
        assert.ok(!manorTalkHtml.html.includes('bypass -h manor configure'), 'Non-lord must not see configure link');
        check('manor.talk.positive_non_lord_html', { npcObjectId: manorNpc.objectId });

        const seedSeq = c1.receivedAfter(0).length;
        c1.bypass('manor seed_info');
        const seedHtml = parseNpcHtml(await c1.packet('NpcHtml', { sinceSeq: seedSeq, timeoutMs: opts.timeoutMs }));
        assert.ok(seedHtml && seedHtml.html.includes('bypass -h manor menu'), 'Expected seed_info HTML with Back link');
        check('manor.seed_info.positive_html');

        const cfgSeq = c1.receivedAfter(0).length;
        c1.bypass('manor configure');
        const cfgHtml = parseNpcHtml(await c1.packet('NpcHtml', { sinceSeq: cfgSeq, timeoutMs: opts.timeoutMs }));
        assert.ok(cfgHtml && cfgHtml.html.includes('Only the castle lord can configure the manor.'), 'Expected non-lord rejection');
        assert.ok(!cfgHtml.html.includes('Manor Configuration'), 'Non-lord must not receive config page');
        check('manor.configure.negative_non_lord_denied');

        // Negative control: with active_npc_talk still set to Manor Manager 8402,
        // walk c1 past MANOR_TALK_RANGE (250u) along the open plaza toward Priest of Dawn
        // and confirm `bypass manor menu` returns ActionFailed with zero NpcHtml packets.
        const farDest = { x: MANOR_SPOT.x + 400, y: MANOR_SPOT.y + 250, z: MANOR_SPOT.z };
        const walkSeq = c1.receivedAfter(0).length;
        c1.walk(toLoc(farDest), toLoc(MANOR_SPOT));
        await c1.packet('MoveToLocation', { sinceSeq: walkSeq, timeoutMs: opts.timeoutMs });
        await sleep(4200);
        const farSeq = c1.receivedAfter(0).length;
        c1.bypass('manor menu');
        await c1.packet('ActionFailed', { sinceSeq: farSeq, timeoutMs: opts.timeoutMs });
        await sleep(250);
        const farHtmlCount = c1.receivedAfter(farSeq).filter((p) => p.name === 'NpcHtml').length;
        assert.strictEqual(farHtmlCount, 0, 'Out-of-range manor bypass must emit zero NpcHtml packets');
        check('manor.bypass.negative_out_of_range', { farHtmlCount, npcObjectId: manorNpc.objectId });

        // Phase 4: Seven Signs Priest talk, Record buy (negative + positive), item use
        const priestNpc = await waitForNpcByTemplate(c2, PRIEST_OF_DAWN_GODDARD_ID, 'Priest of Dawn');
        const p2TalkHtml = await talkToNpc(c2, priestNpc, PRIEST_SPOT, 'Priest of Dawn');
        assert.ok(p2TalkHtml.html.includes('Priest of Dawn'), 'Expected Priest of Dawn HTML');
        assert.ok(p2TalkHtml.html.includes('bypass -h seven-signs record'), 'Expected record buy link');

        const p2BuySeq = c2.receivedAfter(0).length;
        c2.bypass('seven-signs record');
        const p2BuyHtml = parseNpcHtml(await c2.packet('NpcHtml', { sinceSeq: p2BuySeq, timeoutMs: opts.timeoutMs }));
        assert.ok(p2BuyHtml && p2BuyHtml.html.includes('You do not have enough Adena.'), 'Expected insufficient Adena message');
        assert.strictEqual(queryItemAmount(dbPath, charIds.headless_2, RECORD_OF_SEVEN_SIGNS_ID), 0, 'Unfunded player must not gain record');
        check('seven_signs.record_buy.negative_insufficient_adena');

        await closeAllClients();
        const stop2 = await stopServer(proc, { strict: true, label: 'phase3 shutdown', logTail: () => logs.text.slice(-1200) });
        proc = null;
        check('server.phase3_clean_stop', stop2);

        // Move funded headless_1 to Priest of Dawn and restart to verify persistence + positive record buy + item use
        setCharLocation(dbPath, charIds.headless_1, PRIEST_SPOT);
        if (fs.existsSync(readyFile)) fs.unlinkSync(readyFile);
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);

        const c1b = openClient();
        await c1b.login({ account: ACCOUNTS[0].account });
        const priestNpcB = await waitForNpcByTemplate(c1b, PRIEST_OF_DAWN_GODDARD_ID, 'Priest of Dawn (after restart)');
        await talkToNpc(c1b, priestNpcB, PRIEST_SPOT, 'Priest of Dawn (after restart)');

        const p1BuySeq = c1b.receivedAfter(0).length;
        c1b.bypass('seven-signs record');
        const p1BuyHtml = parseNpcHtml(await c1b.packet('NpcHtml', { sinceSeq: p1BuySeq, timeoutMs: opts.timeoutMs }));
        assert.ok(p1BuyHtml && p1BuyHtml.html.includes('Purchased Record of the Seven Signs.'), 'Expected purchase confirmation HTML');
        assert.ok(!p1BuyHtml.html.includes('You do not have enough Adena.'), 'Funded purchase must not fail');
        const adenaAfter = queryItemAmount(dbPath, charIds.headless_1, ADENA_ID);
        const recordAfter = queryItemAmount(dbPath, charIds.headless_1, RECORD_OF_SEVEN_SIGNS_ID);
        assert.strictEqual(recordAfter, 1, 'Expected 1 Record of Seven Signs in DB');
        assert.strictEqual(adenaAfter, 10000 - RECORD_PRICE, 'Expected 500 Adena deducted');
        check('seven_signs.record_buy.positive_persisted', { adenaAfter, recordAfter });

        // Restart server to confirm the purchased Record of Seven Signs and Adena persist across restart
        await closeAllClients();
        const stop3 = await stopServer(proc, { strict: true, label: 'post-purchase shutdown', logTail: () => logs.text.slice(-1200) });
        proc = null;
        check('server.post_purchase_clean_stop', stop3);

        const adenaRestarted = queryItemAmount(dbPath, charIds.headless_1, ADENA_ID);
        const recordRestarted = queryItemAmount(dbPath, charIds.headless_1, RECORD_OF_SEVEN_SIGNS_ID);
        assert.strictEqual(recordRestarted, 1, 'Record of Seven Signs must survive restart');
        assert.strictEqual(adenaRestarted, 10000 - RECORD_PRICE, 'Deducted Adena must survive restart');

        if (fs.existsSync(readyFile)) fs.unlinkSync(readyFile);
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);

        const c1c = openClient();
        await c1c.login({ account: ACCOUNTS[0].account });
        const recordObjId = queryItemObjectId(dbPath, charIds.headless_1, RECORD_OF_SEVEN_SIGNS_ID);
        const useSeq = c1c.receivedAfter(0).length;
        c1c.useItem(recordObjId);
        const ssqPkt = await c1c.packet('SSQStatus', { sinceSeq: useSeq, timeoutMs: opts.timeoutMs });
        assert.ok(Buffer.isBuffer(ssqPkt.body) && ssqPkt.body.length >= 2 && ssqPkt.body[0] === 0xf5, 'Expected SSQStatus (0xf5) packet');
        assert.strictEqual(ssqPkt.body[1], 1, 'Expected SSQStatus page 1');
        check('seven_signs.record_use.positive_ssq_status', { bytes: ssqPkt.body.length, page: ssqPkt.body[1], recordRestarted, adenaRestarted });

        await closeAllClients();
        const stop4 = await stopServer(proc, { strict: true, label: 'final shutdown', logTail: () => logs.text.slice(-1200) });
        proc = null;
        check('server.final_clean_stop', stop4);

        result.ok = true;
    } catch (err) {
        result.error = err && err.stack ? err.stack : String(err);
        process.exitCode = 1;
    } finally {
        await closeAllClients();
        if (proc) {
            try { await stopServer(proc, { strict: false }); } catch (_) { /* ignore */ }
        }
        try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch (_) { /* ignore */ }
    }

    if (opts.json) {
        console.log(JSON.stringify(result, null, 2));
    } else if (!result.ok) {
        console.error('[FAIL] ' + result.error);
        if (logs.text) console.error('--- l2-server log tail ---\n' + logs.text.slice(-1500));
    } else {
        console.log('OK: live-echelon2-smoke passed (' + result.checks.length + ' checks)');
    }
}

main();
