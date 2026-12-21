#!/usr/bin/env node
'use strict';

/**
 * live-npc-dialog-oracle.js -- Track 1 live TCP NPC dialog & merchant oracle.
 *
 *   node scripts/live-npc-dialog-oracle.js [--binary <path>] [--data-dir <path>]
 *                                          [--timeout-ms <ms>] [--json]
 *
 * Boots an isolated l2-server on ephemeral ports with a temp SQLite database,
 * creates a real TCP player (`headless_1` / `HeadlessChar1`), verifies Giran
 * merchants, multisell traders, temple priests, dual-sword smiths, warehouses,
 * and non-HTML NPCs over real TCP packets (`Action`, `RequestBypassToServer`,
 * `DestSelected`, `NpcHtml`, `PurchaseList`, `SellList`, `MultiSellList`,
 * `WareHouseDepositList`), including separate `Quest` link checks and
 * positive controls.
 *
 * Never touches a running server or live SQLite database.
 * Exit code 0 = PASS, 1 = FAIL.
 */

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { TcpPlayerClient } = require('./lib/c4-client/tcp-player-client');
const { parseNpcInfoHeader } = require('./lib/c4-client/headless-parsers');
const { npcHtml } = require('./lib/c4-client/inspect');

const REPO_ROOT = path.resolve(__dirname, '..');
const ACCOUNT = 'headless_1';
const CHAR_NAME = 'HeadlessChar1';

const NOQUEST_MARKERS = [
    'you are either not on a quest',
    'you are not on a quest that involves this npc',
    "don't meet this npc's minimum quest requirements",
    'minimum quest requirements',
];

const QUEST_REFUSAL_MARKERS = [
    'come back after reaching level',
    'come back at level',
    'return at level',
    'this task is for adventurers below level',
    'you have already completed this quest',
    'you have already completed the ',
    'you must first bring',
    'this task is for dark elves only',
    'this duty is for orcs only',
    'this quest is only for',
    'this journey is for ',
    'this adventure is for ',
    'only elves of level',
    'only dark elves of level',
    'only elves may',
    'only humans may',
    'only dwarves may',
    'only dark elves may',
    'only orcs may',
    'only mystics may',
    'only fighters may',
    'only level ',
];

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: path.join(REPO_ROOT, 'data'),
        timeoutMs: 7000,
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
        else if (arg === '--timeout-ms') opts.timeoutMs = Number(next());
        else if (arg === '--json') opts.json = true;
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node scripts/live-npc-dialog-oracle.js [--binary <path>] [--data-dir <path>] [--timeout-ms <ms>] [--json]');
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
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
        '',
    ].join('\n');
}

function spawnServer(opts, paths, logs) {
    const args = ['--config', paths.iniPath, '--ready-file', paths.readyFile, '--exit-on-stdin-eof', '--data-dir', opts.dataDir];
    const env = { ...process.env, L2NODE_CONFIG_FILE: paths.iniPath, L2NODE_SHARED_CONFIG_FILE: '' };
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

function loadDisplayIdMap(dataDir) {
    const rawPairs = [];
    const realSelfIds = new Set();
    const walk = (dir) => {
        if (!fs.existsSync(dir)) return;
        for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
            const full = path.join(dir, entry.name);
            if (entry.isDirectory()) walk(full);
            else if (entry.name.endsWith('.json')) {
                try {
                    const data = JSON.parse(fs.readFileSync(full, 'utf8'));
                    const list = Array.isArray(data) ? data : (Array.isArray(data?.npcs) ? data.npcs : []);
                    for (const t of list) {
                        const selfId = Number(t?.selfId ?? t?.id);
                        if (Number.isFinite(selfId)) realSelfIds.add(selfId);
                        const dispId = Number(t?.template?.displayId ?? t?.displayId);
                        if (Number.isFinite(selfId) && Number.isFinite(dispId) && dispId > 0) {
                            rawPairs.push([dispId, selfId]);
                        }
                    }
                } catch (_) { /* ignore non-template json */ }
            }
        }
    };
    walk(path.join(dataDir, 'Npcs'));
    const dispToSelf = new Map();
    for (const [dispId, selfId] of rawPairs) {
        if (!realSelfIds.has(dispId)) {
            dispToSelf.set(dispId, selfId);
        }
    }
    return dispToSelf;
}

function loadGiranNpcCoords(dataDir) {
    const spawnsDir = path.join(dataDir, 'Npcs', 'Spawns');
    const coords = new Map();
    const visit = (node) => {
        if (Array.isArray(node)) {
            for (const item of node) visit(item);
            return;
        }
        if (!node || typeof node !== 'object') return;
        if (Array.isArray(node.spawns)) {
            for (const sp of node.spawns) {
                const selfId = Number(sp.selfId ?? sp.npcId ?? sp.id);
                const list = Array.isArray(sp.coords) ? sp.coords : [];
                for (const c of list) {
                    const locX = Number(c.locX ?? c.x);
                    const locY = Number(c.locY ?? c.y);
                    const locZ = Number(c.locZ ?? c.z);
                    // Wide Giran bounds covering square, church, temple, blacksmith (77458), and mage guild (153248).
                    if (locX >= 75000 && locX <= 89000 && locY >= 145000 && locY <= 155000 && !coords.has(selfId)) {
                        coords.set(selfId, { locX, locY, locZ });
                    }
                }
            }
        }
        for (const v of Object.values(node)) {
            if (v && typeof v === 'object') visit(v);
        }
    };
    for (const file of fs.readdirSync(spawnsDir)) {
        if (!file.endsWith('.json')) continue;
        try {
            visit(JSON.parse(fs.readFileSync(path.join(spawnsDir, file), 'utf8')));
        } catch (_) { /* ignore */ }
    }
    return coords;
}

function collectKnownNpcs(client, dispToSelf) {
    const bySelfId = new Map();
    for (const entry of client.receivedAfter(0)) {
        if (entry.name !== 'NpcInfo') continue;
        const info = parseNpcInfoHeader(entry);
        if (!info || !info.objectId || !Number.isFinite(info.dispSelfId)) continue;
        const rawId = info.dispSelfId >= 1000000 ? info.dispSelfId - 1000000 : info.dispSelfId;
        const selfId = dispToSelf.get(rawId) ?? rawId;
        bySelfId.set(selfId, {
            objectId: info.objectId,
            loc: { locX: info.locX, locY: info.locY, locZ: info.locZ },
        });
    }
    return bySelfId;
}

async function moveCharAndRelogin(dbPath, ready, loc, questSetup, timeoutMs, level = 76, classId = 2) {
    const db = new DatabaseSync(dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000');
        db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ?, level = ?, classId = ? WHERE name = ?')
            .run(loc.locX, loc.locY, loc.locZ, level, classId, CHAR_NAME);
        const ch = db.prepare('SELECT id FROM characters WHERE name = ?').get(CHAR_NAME);
        db.prepare('DELETE FROM character_quests WHERE characterId = ?').run(ch.id);
        if (questSetup) {
            db.prepare(
                'INSERT INTO character_quests (characterId, questId, state, variables) VALUES (?, ?, ?, ?)'
            ).run(ch.id, questSetup.questId, questSetup.state, JSON.stringify(questSetup.variables));
        }
    } finally {
        db.close();
    }

    const client = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs });
    try {
        await client.connect(timeoutMs);
        await client.login({ account: ACCOUNT, slot: 0, waitItems: true, timeoutMs });
        await sleep(300);
        return client;
    } catch (err) {
        client.close();
        throw err;
    }
}

async function talkToNpc(client, npc, timeoutMs) {
    const since1 = client.seq;
    client.action(npc.objectId, npc.loc);
    await client.packet('DestSelected', { sinceSeq: since1, timeoutMs });
    await sleep(60);
    const since2 = client.seq;
    client.action(npc.objectId, npc.loc);
    const pkt = await client.packet('NpcHtml', { sinceSeq: since2, timeoutMs });
    return npcHtml(pkt).html;
}

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    if (!fs.existsSync(opts.binary)) {
        throw new Error('Binary not found: ' + opts.binary);
    }

    const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-npc-dialog-oracle-'));
    const paths = {
        dbPath: path.join(tempDir, 'oracle.sqlite'),
        iniPath: path.join(tempDir, 'server.ini'),
        readyFile: path.join(tempDir, 'ready.json'),
    };
    fs.writeFileSync(paths.iniPath, buildIni(paths.dbPath), 'utf8');
    const logs = { text: '' };
    let proc = null;
    const failures = [];
    const results = [];

    try {
        proc = spawnServer(opts, paths, logs);
        const ready = await waitForReady(proc, paths.readyFile, logs);

        const initClient = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs });
        await initClient.connect(opts.timeoutMs);
        await initClient.authenticate({ account: ACCOUNT, timeoutMs: opts.timeoutMs });
        await initClient.createChar({ name: CHAR_NAME, race: 0, sex: 0, classId: 0, timeoutMs: opts.timeoutMs });
        await initClient.logoutAndClose();

        const dispToSelf = loadDisplayIdMap(opts.dataDir);
        const giranCoords = loadGiranNpcCoords(opts.dataDir);
        const checks = [
            {
                id: 7081, label: 'Helvetia (buy-shop)',
                expectSub: 'buy-shop', forbidNoQuest: true, forbidQuestBypass: true,
                testBypass: { cmd: 'buy-shop npc', expectPkt: 'PurchaseList' },
            },
            {
                id: 7094, label: 'Gentler (buy-shop)',
                expectSub: 'buy-shop', forbidNoQuest: true, forbidQuestBypass: true,
                testBypass: { cmd: 'sell-shop', expectPkt: 'SellList' },
            },
            {
                id: 7097, label: 'Galladucci (luxury multisell + active Q43 cond=4)',
                questSetup: { questId: 43, state: 'started', variables: { cond: '4' } },
                expectSub: 'multisell 7097', forbidNoQuest: true, forbidQuestBypass: true, expectQuestLink: true,
                testBypass: { cmd: 'multisell 7097', expectPkt: 'MultiSellList' },
                testQuestLinkOpens: 'bypass -h quest 43',
            },
            {
                id: 7098, label: 'Alexandria (luxury multisell)',
                expectSub: 'multisell 7098', forbidNoQuest: true, forbidQuestBypass: true, expectQuestLink: true,
                testBypass: { cmd: 'multisell 7098', expectPkt: 'MultiSellList' },
            },
            {
                id: 7120, label: 'Maximilian (temple priest Lv76)',
                expectSub: 'change-class', forbidNoQuest: true, forbidQuestBypass: true, expectQuestLink: true,
                testBypass: { cmd: 'change-class menu human', expectPkt: 'NpcHtml', expectHtmlSub: 'change-class' },
            },
            {
                id: 7300, label: 'Pushkin (dual-sword multisell smith)',
                expectSub: 'multisell 7300', forbidNoQuest: true, forbidQuestBypass: true, expectQuestLink: true,
                testBypass: { cmd: 'multisell 7300', expectPkt: 'MultiSellList' },
            },
            {
                id: 7086, label: 'Taurin (warehouse)',
                expectSub: 'warehouse deposit', forbidNoQuest: true, forbidQuestBypass: true,
                testBypass: { cmd: 'warehouse deposit', expectPkt: 'WareHouseDepositList' },
            },
            {
                id: 7512, label: 'Kusto (non-HTML NPC)',
                forbidNoQuest: true, forbidQuestBypass: true, forbidRefusal: true,
                testNoQuestControl: true,
            },
            {
                id: 7109, label: 'Hannavalt (non-HTML Grand Master)',
                expectSub: 'Hannavalt', expectQuestLink: true, forbidNoQuest: true, forbidQuestBypass: true, forbidRefusal: true,
            },
            {
                id: 7115, label: 'Jurek (non-HTML Grand Magister)',
                expectSub: 'Jurek', expectQuestLink: true, forbidNoQuest: true, forbidQuestBypass: true, forbidRefusal: true,
            },
            {
                id: 7141, label: 'Talloth (DE non-service Lv1 Human refusal positive control)',
                locOverride: { locX: 11012, locY: 14128, locZ: -4242 },
                level: 1, classId: 0,
                expectSub: 'Talloth', expectQuestLink: true, forbidNoQuest: true, forbidQuestBypass: true, forbidRefusal: true,
                testRefusalControl: true,
            },
        ];

        for (const check of checks) {
            const loc = check.locOverride || giranCoords.get(check.id);
            if (!loc) {
                const msg = 'coordinates not found in Giran spawns';
                results.push({ id: check.id, label: check.label, ok: false, notes: [msg] });
                failures.push(`${check.id} ${check.label}: ${msg}`);
                continue;
            }
            const client = await moveCharAndRelogin(
                paths.dbPath, ready, loc, check.questSetup || null, opts.timeoutMs,
                check.level ?? 76, check.classId ?? 2,
            );
            try {
                const known = collectKnownNpcs(client, dispToSelf);
                const npc = known.get(check.id);
                if (!npc) {
                    const msg = `NPC not visible after login at (${loc.locX},${loc.locY},${loc.locZ})`;
                    results.push({ id: check.id, label: check.label, ok: false, notes: [msg] });
                    failures.push(`${check.id} ${check.label}: ${msg}`);
                    continue;
                }
                const html = await talkToNpc(client, npc, opts.timeoutMs);
                const lower = html.toLowerCase();
                let ok = true;
                const notes = [];
                if (check.expectSub && !lower.includes(check.expectSub.toLowerCase())) {
                    ok = false; notes.push(`missing "${check.expectSub}"`);
                }
                if (check.forbidQuestBypass && (lower.includes('bypass -h quest ') || lower.includes('bypass quest '))) {
                    ok = false; notes.push('unexpected quest bypass (quest hijack!)');
                }
                if (check.forbidNoQuest && NOQUEST_MARKERS.some((m) => lower.includes(m))) {
                    ok = false; notes.push('direct click returned noquest text');
                }
                if (check.forbidRefusal && QUEST_REFUSAL_MARKERS.some((m) => lower.includes(m))) {
                    ok = false; notes.push('direct click returned quest refusal text');
                }
                if (check.expectQuestLink && !lower.includes(`html ${check.id}-quest`)) {
                    ok = false; notes.push(`missing Quest link "html ${check.id}-quest"`);
                }
                if (ok && check.testBypass) {
                    const sinceB = client.seq;
                    client.bypass(check.testBypass.cmd);
                    const bPkt = await client.packet(check.testBypass.expectPkt, { sinceSeq: sinceB, timeoutMs: opts.timeoutMs });
                    if (check.testBypass.expectHtmlSub) {
                        const bHtml = npcHtml(bPkt).html.toLowerCase();
                        if (!bHtml.includes(check.testBypass.expectHtmlSub.toLowerCase())) {
                            ok = false;
                            notes.push(`bypass "${check.testBypass.cmd}" HTML missing "${check.testBypass.expectHtmlSub}"`);
                        }
                    }
                }
                if (ok && check.testQuestLinkOpens) {
                    const sinceQ = client.seq;
                    client.bypass(`html ${check.id}-quest`);
                    const qPkt = await client.packet('NpcHtml', { sinceSeq: sinceQ, timeoutMs: opts.timeoutMs });
                    const qHtml = npcHtml(qPkt).html.toLowerCase();
                    if (!qHtml.includes(check.testQuestLinkOpens.toLowerCase())) {
                        ok = false;
                        notes.push(`positive control failed: QuestLink did not contain "${check.testQuestLinkOpens}"`);
                    }
                }
                if (ok && check.testNoQuestControl) {
                    const sinceQ = client.seq;
                    client.bypass(`html ${check.id}-quest`);
                    const qPkt = await client.packet('NpcHtml', { sinceSeq: sinceQ, timeoutMs: opts.timeoutMs });
                    const qHtml = npcHtml(qPkt).html.toLowerCase();
                    if (!NOQUEST_MARKERS.some((m) => qHtml.includes(m))) {
                        ok = false;
                        notes.push('positive control failed: explicit QuestLink did not emit noquest');
                    }
                }
                if (ok && check.testRefusalControl) {
                    const sinceQ = client.seq;
                    client.bypass(`html ${check.id}-quest`);
                    const qPkt = await client.packet('NpcHtml', { sinceSeq: sinceQ, timeoutMs: opts.timeoutMs });
                    const qHtml = npcHtml(qPkt).html.toLowerCase();
                    if (!QUEST_REFUSAL_MARKERS.some((m) => qHtml.includes(m))) {
                        ok = false;
                        notes.push('positive control failed: explicit QuestLink did not match QUEST_REFUSAL_MARKERS');
                    }
                }
                results.push({ id: check.id, label: check.label, ok, notes });
                if (!ok) failures.push(`${check.id} ${check.label}: ${notes.join('; ')}`);
            } catch (err) {
                results.push({ id: check.id, label: check.label, ok: false, notes: [err.message] });
                failures.push(`${check.id} ${check.label}: ${err.message}`);
            } finally {
                await client.logoutAndClose().catch(() => client.close());
            }
        }

        const passed = results.filter((r) => r.ok).length;
        if (opts.json) {
            console.log(JSON.stringify({ ok: failures.length === 0, passed, total: checks.length, results, failures }, null, 2));
        } else {
            for (const r of results) {
                console.log(`${r.ok ? 'PASS' : 'FAIL'} [${r.id}] ${r.label}${r.notes.length ? ' -> ' + r.notes.join('; ') : ''}`);
            }
            console.log(`Live NPC dialog oracle: ${passed}/${checks.length} passed`);
        }
        assert.equal(failures.length, 0, 'Track 1 live NPC dialog oracle failed:\n' + failures.join('\n'));
    } finally {
        await stopServer(proc);
        fs.rmSync(tempDir, { recursive: true, force: true });
    }
}

main().catch((err) => {
    console.error(err.stack || err.message);
    process.exit(1);
});
