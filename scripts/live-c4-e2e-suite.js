#!/usr/bin/env node
'use strict';

/**
 * Live multi-client Chronicle 4 end-to-end subsystem suite.
 *
 * Complements live-exp-smoke.js, live-party-trade-smoke.js,
 * live-no-bots-smoke.js, live-death-quest-smoke.js, and live-echelon2-smoke.js
 * by driving real C4 TCP sessions against an isolated native l2-server on
 * ephemeral ports with a throwaway SQLite database and full server restart +
 * relogin persistence checks across:
 *
 *   1. Olympiad & Heroes (`8688` Grand Olympiad Manager, `8690` Monument of Heroes):
 *      - negative: non-Noblesse rejected on `olympiad register-nonclassed`
 *      - positive: seeded Noblesse reads `olympiad status` and `olympiad heroes` HTML
 *      - positive: seeded active Hero activates status & claims Infinity Blade (`6611`)
 *      - negative: Hero weapon (`6611`) cannot be enchanted (persists untouched across restart)
 *   2. Siege & Castle Services (`12253` Sir Tyron Gludio Herald, `12121` Chamberlain Crosby):
 *      - positive: `castle-siege status` returns Gludio schedule HTML
 *      - negative: clanless player rejected on `castle-siege attack`
 *      - positive: level-4 clan leader registers on `castle-siege attack` -> persists in `castle_sieges`
 *      - negative: non-owner player rejected on `castle-chamberlain`
 *   3. Fishing (`8579` Fisherman Klaus):
 *      - positive: `fisherman info` returns status HTML
 *      - negative: 0-SP player rejected on `fisherman learn` (0 fishing skills learned)
 *      - positive: funded-SP player learns fishing skill `1312` -> persists across restart
 *   4. Dimensional Rift (`8488` Rift Post Recruit):
 *      - positive: `rift status` returns rift status HTML
 *      - negative: solo player without party/fragments rejected on `rift enter recruit`
 *   5. Pets & Summons (Wolf Collar `2375`):
 *      - positive: `useItem(2375)` spawns pet (`PetInfo` 0xb1) -> persists in `pet_data` across restart
 *   6. Warehouse (`7005` Wilford), Enchant (`129` + `955`), and Clan (`clan level-info`):
 *      - negative: far-away player gets `ActionFailed` (0x25) on `warehouse deposit`
 *      - positive: nearby player opens warehouse deposit window (`0x41`)
 *      - positive: safe weapon enchant `+0 -> +1` (`129` + `955`) persists across restart
 *      - positive: `clan level-info` returns HTML
 *
 * Usage:
 *   node scripts/live-c4-e2e-suite.js [--binary <path>] [--data-dir <path>]
 *                                     [--json] [--timeout-ms <ms>]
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

const OLYMPIAD_MANAGER_ID = 8688;
const MONUMENT_OF_HEROES_ID = 8690;
const FISHERMAN_KLAUS_ID = 8579;
const RIFT_RECRUIT_ID = 8488;
const GLUDIO_HERALD_ID = 12253;
const GLUDIO_CHAMBERLAIN_ID = 12121;
const WAREHOUSE_WILFORD_ID = 7005;

const OLY_SPOT = { x: 147472, y: -55232, z: -2728 };
const FISHERMAN_SPOT = { x: 149278, y: -57653, z: -2968 };
const RIFT_SPOT = { x: -114224, y: -181504, z: -6752 };
const HERALD_SPOT = { x: -15144, y: 116712, z: -3216 };
const CHAMBERLAIN_SPOT = { x: 22155, y: 161005, z: -2666 };
const WAREHOUSE_SPOT = { x: -81512, y: 243424, z: -3720 };

const HERO_WEAPON_ID = 6611; // Infinity Blade
const WOLF_COLLAR_ID = 2375;
const SWORD_OF_REVOLUTION_ID = 129;
const ENCHANT_WEAPON_D_ID = 955;

const ACCOUNTS = [
    { account: 'headless_1', name: 'HeadlessE2E1' },
    { account: 'headless_2', name: 'HeadlessE2E2' }
];

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: null,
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
        else if (arg === '--data-dir') opts.dataDir = path.resolve(next());
        else if (arg === '--json') opts.json = true;
        else if (arg === '--timeout-ms') opts.timeoutMs = Number(next());
        else if (arg === '-h' || arg === '--help') {
            console.log([
                'Usage: node scripts/live-c4-e2e-suite.js [options]',
                '  --binary <path>      Native l2-server binary (default: target/release/l2-server)',
                '  --data-dir <path>    Static C4 data directory (default: <repo>/data)',
                '  --json               Print one machine-readable JSON result to stdout',
                '  --timeout-ms <ms>    Client packet timeout in ms (default: 6000)',
                'Exit code 0 = GREEN, 1 = RED.'
            ].join('\n'));
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
    return opts;
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const toLoc = (spot) => ({ locX: spot.x, locY: spot.y, locZ: spot.z });

function readUcs2ZAt(buf, offset) {
    let end = offset;
    while (end + 1 < buf.length && !(buf[end] === 0 && buf[end + 1] === 0)) end += 2;
    return { value: buf.subarray(offset, end).toString('utf16le'), next: Math.min(buf.length, end + 2) };
}

function parseNpcHtml(pkt) {
    const b = pkt?.body;
    if (!Buffer.isBuffer(b) || b.length < 7 || b[0] !== 0x0f) return null;
    return { objectId: b.readUInt32LE(1), html: readUcs2ZAt(b, 5).value };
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

function withDb(dbPath, fn) {
    const db = new DatabaseSync(dbPath);
    try {
        db.exec('PRAGMA busy_timeout = 5000;');
        return fn(db);
    } finally {
        db.close();
    }
}

function buildIni(dbPath) {
    return [
        '[Database]', 'path = ' + dbPath,
        '[AuthServer]', 'hostname = 127.0.0.1', 'port = 0',
        '[GameServer]', 'hostname = 127.0.0.1', 'port = 0', 'allowDirectZeroAuth = true',
        '[WorldObserver]', 'enabled = false',
        '[BotPopulation]', 'enabled = false',
        '[ClanSimulation]', 'enabled = false',
        '[Sieges]', 'enabled = true',
        '[ClanWars]', 'enabled = true',
        '[SevenSigns]', 'enabled = true', 'botParticipation = false',
        '[General]', 'maxLevel = 78', 'progressionPreset = x1', 'expRate = 1.0', 'spRate = 1.0', ''
    ].join('\n');
}

function spawnServer(opts, paths, logs) {
    try { fs.unlinkSync(paths.readyFile); } catch (_) { /* ignore */ }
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

async function stopServer(proc) {
    if (!proc) return;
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
    assert.strictEqual(proc.signalCode, null, 'Expected clean exit without signal');
    assert.strictEqual(proc.exitCode, 0, 'Expected exit code 0, got ' + proc.exitCode);
}

async function waitForNpcByTemplate(client, templateId, timeoutMs, label) {
    const existing = client.receivedAfter(0).find((p) => {
        const info = parseNpcInfo(p);
        return info && info.templateId === templateId;
    });
    if (existing) return parseNpcInfo(existing);
    const pkt = await client.packet('NpcInfo', {
        sinceSeq: 0,
        timeoutMs,
        match: (p) => {
            const info = parseNpcInfo(p);
            return Boolean(info && info.templateId === templateId);
        }
    });
    const parsed = parseNpcInfo(pkt);
    assert.ok(parsed, 'Expected NpcInfo for ' + label);
    return parsed;
}

async function talkAndBypass(client, npc, spot, bypassCmd, timeoutMs, label) {
    const htmlSeq = client.receivedAfter(0).length;
    client.action(npc.objectId, toLoc(spot));
    await sleep(80);
    client.action(npc.objectId, toLoc(spot));
    const openPkt = await client.packet('NpcHtml', { sinceSeq: htmlSeq, timeoutMs }).catch(() => null);
    if (!openPkt) {
        // Fallback: bypass can still be sent once targeted.
    }
    const seq = client.receivedAfter(0).length;
    client.bypass(bypassCmd);
    const pkt = await client.packet('NpcHtml', { sinceSeq: seq, timeoutMs });
    const parsed = parseNpcHtml(pkt);
    assert.ok(parsed && parsed.html.length > 0, 'Expected NpcHtml for ' + label);
    return parsed;
}

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    const result = { ok: false, binary: opts.binary, checks: [], error: null };
    const check = (name, detail) => {
        result.checks.push({ name, ok: true, ...(detail ? { detail } : {}) });
        if (!opts.json) console.log('[PASS] ' + name + (detail ? ' ' + JSON.stringify(detail) : ''));
    };

    if (!fs.existsSync(opts.binary)) {
        throw new Error('Native binary not found: ' + opts.binary);
    }

    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-live-c4-e2e-'));
    const dbPath = path.join(tmpDir, 'nodel2.sqlite');
    const iniPath = path.join(tmpDir, 'isolated.ini');
    const readyFile = path.join(tmpDir, 'ready.json');
    const paths = { dbPath, iniPath, readyFile };
    fs.writeFileSync(iniPath, buildIni(dbPath));
    const logs = { text: '' };
    let proc = null;
    let ready = null;

    const restartServer = async () => {
        await stopServer(proc);
        proc = null;
        try { fs.unlinkSync(readyFile); } catch (_) { /* ignore */ }
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
    };

    const loginEnter = async (account, slot = 0) => {
        const c = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs });
        await c.login({ account, slot, waitItems: true, timeoutMs: opts.timeoutMs });
        return c;
    };

    try {
        // Bootstrap server and create synthetic accounts.
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        check('boot isolated l2-server', { authPort: ready.authPort, gamePort: ready.gamePort });

        const charIds = {};
        for (const a of ACCOUNTS) {
            const c = new TcpPlayerClient({ host: '127.0.0.1', port: ready.gamePort, timeoutMs: opts.timeoutMs });
            try {
                const auth = await c.authenticate({ account: a.account, timeoutMs: opts.timeoutMs });
                if (auth.characters.count === 0) {
                    await c.createChar({ name: a.name, race: 0, sex: 0, classId: 0, timeoutMs: opts.timeoutMs });
                }
                c.close();
            } finally {
                c.close();
            }
        }
        withDb(dbPath, (db) => {
            for (const a of ACCOUNTS) {
                const row = db.prepare('SELECT id FROM characters WHERE name = ?').get(a.name);
                assert.ok(row && row.id, 'Missing character ' + a.name);
                charIds[a.account] = Number(row.id);
            }
            // Seed headless_1 at Goddard Olympiad square (initially non-Noblesse, 0 SP).
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ?, level = 75, sp = 0 WHERE id = ?')
                .run(OLY_SPOT.x, OLY_SPOT.y, OLY_SPOT.z, charIds.headless_1);
            // Seed headless_2 at Fisherman Klaus with 0 SP first.
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ?, level = 40, sp = 0 WHERE id = ?')
                .run(FISHERMAN_SPOT.x, FISHERMAN_SPOT.y, FISHERMAN_SPOT.z, charIds.headless_2);
        });

        // ------------------------------------------------------------------
        // 1. Olympiad negative control + Fishing negative control
        // ------------------------------------------------------------------
        {
            const c1 = await loginEnter('headless_1');
            try {
                const olyNpc = await waitForNpcByTemplate(c1, OLYMPIAD_MANAGER_ID, opts.timeoutMs, 'Grand Olympiad Manager');
                const negReg = await talkAndBypass(c1, olyNpc, OLY_SPOT, 'olympiad register-nonclassed', opts.timeoutMs, 'olympiad neg reg');
                assert.match(negReg.html, /noblesse|not eligible|level|class/i, 'Expected non-Noblesse rejection HTML: ' + negReg.html);
                check('olympiad negative: non-Noblesse rejected');
            } finally {
                await c1.logoutAndClose({ timeoutMs: 1500 }).catch(() => c1.close());
            }

            const c2 = await loginEnter('headless_2');
            try {
                const fishNpc = await waitForNpcByTemplate(c2, FISHERMAN_KLAUS_ID, opts.timeoutMs, 'Fisherman Klaus');
                const info = await talkAndBypass(c2, fishNpc, FISHERMAN_SPOT, 'fisherman info', opts.timeoutMs, 'fisherman info');
                assert.match(info.html, /fish/i, 'Expected fisherman info HTML');
                await talkAndBypass(c2, fishNpc, FISHERMAN_SPOT, 'fisherman learn', opts.timeoutMs, 'fisherman neg learn');
                const learned = withDb(dbPath, (db) => Number(
                    db.prepare('SELECT COUNT(*) AS cnt FROM skills WHERE characterId = ? AND selfId IN (1312, 1313, 1314, 1315)').get(charIds.headless_2).cnt
                ));
                assert.strictEqual(learned, 0, 'Expected 0 fishing skills learned with 0 SP');
                check('fishing positive+negative: info HTML and 0-SP learn rejected');
            } finally {
                await c2.logoutAndClose({ timeoutMs: 1500 }).catch(() => c2.close());
            }
        }

        // Seed Noblesse + active Hero for headless_1, SP + Wolf Collar + Enchant items for headless_2, Clan for headless_1.
        await stopServer(proc);
        proc = null;
        const nowMs = Date.now();
        withDb(dbPath, (db) => {
            db.prepare(
                'INSERT OR REPLACE INTO olympiad_nobles (char_id, class_id, char_name, olympiad_points, competitions_done, competitions_won, competitions_lost, is_noblesse, updated_at) VALUES (?, 0, ?, 18, 10, 8, 2, 1, ?)'
            ).run(charIds.headless_1, ACCOUNTS[0].name, nowMs);
            db.prepare(
                'INSERT OR REPLACE INTO heroes (char_id, class_id, char_name, cycle, stand_by, abilities_active, weapon_item_id, win_count, updated_at) VALUES (?, 0, ?, 1, 1, 0, NULL, 1, ?)'
            ).run(charIds.headless_1, ACCOUNTS[0].name, nowMs);
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ?, sp = 500000 WHERE id = ?')
                .run(FISHERMAN_SPOT.x, FISHERMAN_SPOT.y, FISHERMAN_SPOT.z, charIds.headless_2);
            db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, 1, 0, 0, 0, ?)')
                .run(WOLF_COLLAR_ID, 'Wolf Collar', charIds.headless_2);
            db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, 1, 0, 0, 0, ?)')
                .run(SWORD_OF_REVOLUTION_ID, 'Sword of Revolution', charIds.headless_2);
            db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, 2, 0, 0, 0, ?)')
                .run(ENCHANT_WEAPON_D_ID, 'Scroll: Enchant Weapon (Grade D)', charIds.headless_2);
            db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, 100000, 0, 0, 0, ?)')
                .run(57, 'Adena', charIds.headless_2);
        });
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);

        // ------------------------------------------------------------------
        // 2. Hero activation + claim Hero weapon + fishing learn + pet summon + enchant + negative warehouse distance
        // ------------------------------------------------------------------
        {
            const c1 = await loginEnter('headless_1');
            try {
                const olyNpc = await waitForNpcByTemplate(c1, OLYMPIAD_MANAGER_ID, opts.timeoutMs, 'Grand Olympiad Manager');
                const status = await talkAndBypass(c1, olyNpc, OLY_SPOT, 'olympiad status', opts.timeoutMs, 'olympiad status');
                assert.match(status.html, /olympiad|point|noblesse/i, 'Expected Olympiad status HTML');

                const monNpc = await waitForNpcByTemplate(c1, MONUMENT_OF_HEROES_ID, opts.timeoutMs, 'Monument of Heroes');
                const act = await talkAndBypass(c1, monNpc, OLY_SPOT, 'olympiad activate', opts.timeoutMs, 'olympiad activate');
                assert.match(act.html, /hero|activated/i, 'Expected hero activation HTML: ' + act.html);

                const claim = await talkAndBypass(c1, monNpc, OLY_SPOT, 'olympiad claim-weapon ' + HERO_WEAPON_ID, opts.timeoutMs, 'olympiad claim-weapon');
                assert.match(claim.html, /Infinity Blade|received/i, 'Expected hero weapon claim HTML: ' + claim.html);
                check('olympiad+hero positive: status, activate, and claim Infinity Blade (6611)');
            } finally {
                await c1.logoutAndClose({ timeoutMs: 1500 }).catch(() => c1.close());
            }

            const c2 = await loginEnter('headless_2');
            try {
                const fishNpc = await waitForNpcByTemplate(c2, FISHERMAN_KLAUS_ID, opts.timeoutMs, 'Fisherman Klaus');
                await talkAndBypass(c2, fishNpc, FISHERMAN_SPOT, 'fisherman learn', opts.timeoutMs, 'fisherman learn');
                const learned = withDb(dbPath, (db) => Number(
                    db.prepare('SELECT COUNT(*) AS cnt FROM skills WHERE characterId = ? AND selfId IN (1312, 1313, 1314, 1315)').get(charIds.headless_2).cnt
                ));
                assert.ok(learned > 0, 'Expected fishing skills learned with SP');
                check('fishing positive: skills learned', { count: learned });

                // Negative warehouse check: far from Wilford -> ActionFailed.
                const seqWhNeg = c2.receivedAfter(0).length;
                c2.bypass('warehouse deposit');
                const whNeg = await c2.packet('ActionFailed', { sinceSeq: seqWhNeg, timeoutMs: opts.timeoutMs });
                assert.ok(whNeg, 'Expected ActionFailed when far from warehouse');
                check('warehouse negative: far-away deposit rejected');

                // Summon pet via Wolf Collar (2375).
                const collarId = withDb(dbPath, (db) => Number(
                    db.prepare('SELECT id FROM items WHERE characterId = ? AND selfId = ? ORDER BY id LIMIT 1').get(charIds.headless_2, WOLF_COLLAR_ID).id
                ));
                const petSeq = c2.receivedAfter(0).length;
                c2.useItem(collarId);
                await c2.packet('PetInfo', { sinceSeq: petSeq, timeoutMs: opts.timeoutMs });
                const petRows = withDb(dbPath, (db) => Number(
                    db.prepare('SELECT COUNT(*) AS cnt FROM pet_data WHERE object_id = ?').get(collarId).cnt
                ));
                assert.strictEqual(petRows, 1, 'Expected pet_data row persisted for Wolf Collar');
                check('pet summon positive: Wolf summoned and persisted in pet_data');

                // Safe enchant +0 -> +1 on Sword of Revolution (129) with Scroll (955).
                const [swordId, scrollId] = withDb(dbPath, (db) => [
                    Number(db.prepare('SELECT id FROM items WHERE characterId = ? AND selfId = ? LIMIT 1').get(charIds.headless_2, SWORD_OF_REVOLUTION_ID).id),
                    Number(db.prepare('SELECT id FROM items WHERE characterId = ? AND selfId = ? LIMIT 1').get(charIds.headless_2, ENCHANT_WEAPON_D_ID).id)
                ]);
                const encSeq = c2.receivedAfter(0).length;
                c2.useItem(scrollId);
                await sleep(100);
                c2.enchantItem(swordId);
                await c2.packet('EnchantResult', { sinceSeq: encSeq, timeoutMs: opts.timeoutMs });
                const swordEnc = withDb(dbPath, (db) => Number(
                    db.prepare('SELECT enchant FROM items WHERE id = ?').get(swordId).enchant
                ));
                assert.strictEqual(swordEnc, 1, 'Expected Sword of Revolution enchanted to +1');
                check('enchant positive: safe +0 -> +1 upgrade persisted');
            } finally {
                await c2.logoutAndClose({ timeoutMs: 1500 }).catch(() => c2.close());
            }
        }

        // ------------------------------------------------------------------
        // 3. Restart persistence + Hero weapon unenchantable + Rift + Siege + Warehouse
        // ------------------------------------------------------------------
        await stopServer(proc);
        proc = null;
        // Verify Hero weapon & enchant persisted, then place accounts at Rift / Herald / Warehouse.
        const heroWeaponObjId = withDb(dbPath, (db) => {
            const hw = db.prepare('SELECT id FROM items WHERE characterId = ? AND selfId = ? LIMIT 1').get(charIds.headless_1, HERO_WEAPON_ID);
            assert.ok(hw && hw.id, 'Expected Hero weapon 6611 persisted in items');
            const sw = db.prepare('SELECT enchant FROM items WHERE characterId = ? AND selfId = ? LIMIT 1').get(charIds.headless_2, SWORD_OF_REVOLUTION_ID);
            assert.strictEqual(Number(sw.enchant), 1, 'Expected +1 enchant persisted');
            const fishCnt = Number(db.prepare('SELECT COUNT(*) AS cnt FROM skills WHERE characterId = ? AND selfId IN (1312, 1313, 1314, 1315)').get(charIds.headless_2).cnt);
            assert.ok(fishCnt > 0, 'Expected fishing skills persisted');
            const petCnt = Number(db.prepare('SELECT COUNT(*) AS cnt FROM pet_data').get().cnt);
            assert.strictEqual(petCnt, 1, 'Expected Wolf pet_data row persisted across restart');
            // Give headless_1 an enchant scroll to prove Hero weapon cannot be enchanted.
            db.prepare('INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?, ?, 1, 0, 0, 0, ?)')
                .run(729, 'Scroll: Enchant Weapon (Grade A)', charIds.headless_1);
            // Move headless_1 to Gludio Herald for siege test; headless_2 to Rift Post Recruit.
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE id = ?')
                .run(HERALD_SPOT.x, HERALD_SPOT.y, HERALD_SPOT.z, charIds.headless_1);
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE id = ?')
                .run(RIFT_SPOT.x, RIFT_SPOT.y, RIFT_SPOT.z, charIds.headless_2);
            return Number(hw.id);
        });
        check('restart persistence: hero weapon, fishing skills, and +1 enchant survived shutdown');

        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);

        {
            const c1 = await loginEnter('headless_1');
            try {
                // Negative: hero weapon cannot be enchanted.
                const aScrollId = withDb(dbPath, (db) => Number(
                    db.prepare('SELECT id FROM items WHERE characterId = ? AND selfId = 729 LIMIT 1').get(charIds.headless_1).id
                ));
                const encSeq = c1.receivedAfter(0).length;
                c1.useItem(aScrollId);
                await sleep(100);
                c1.enchantItem(heroWeaponObjId);
                const errPkt = await c1.packet(['EnchantResult', 'ActionFailed', 'SystemMessage'], { sinceSeq: encSeq, timeoutMs: opts.timeoutMs }).catch(() => null);
                const [hwEnc, scrollAmt] = withDb(dbPath, (db) => [
                    Number(db.prepare('SELECT enchant FROM items WHERE id = ?').get(heroWeaponObjId).enchant),
                    Number(db.prepare('SELECT COALESCE(SUM(amount), 0) AS amt FROM items WHERE id = ?').get(aScrollId).amt)
                ]);
                assert.strictEqual(hwEnc, 0, 'Hero weapon must remain +0');
                assert.strictEqual(scrollAmt, 1, 'Enchant scroll must not be consumed when hero weapon is rejected');
                check('hero weapon negative: unenchantable guard held', { reply: errPkt ? errPkt.name : 'none', scrollAmt });

                // Siege Herald negative: clanless player cannot register attack.
                const herald = await waitForNpcByTemplate(c1, GLUDIO_HERALD_ID, opts.timeoutMs, 'Sir Tyron');
                const siegeStatus = await talkAndBypass(c1, herald, HERALD_SPOT, 'castle-siege status', opts.timeoutMs, 'siege status');
                assert.match(siegeStatus.html, /gludio|siege/i, 'Expected Gludio siege status HTML');
                const negSiege = await talkAndBypass(c1, herald, HERALD_SPOT, 'castle-siege attack', opts.timeoutMs, 'siege neg attack');
                assert.ok(!/Attackers:|Your registration:\s*attack/i.test(negSiege.html), 'Clanless player must not be registered: ' + negSiege.html);
                const negRow = withDb(dbPath, (db) => db.prepare('SELECT state FROM castle_sieges WHERE castleId = 1').get());
                const negRegs = negRow && negRow.state ? (JSON.parse(negRow.state).registrations || []) : [];
                assert.strictEqual(negRegs.length, 0, 'Clanless player must not persist any siege registration');
                check('siege negative: clanless registration rejected with 0 DB rows');
            } finally {
                await c1.logoutAndClose({ timeoutMs: 1500 }).catch(() => c1.close());
            }

            const c2 = await loginEnter('headless_2');
            try {
                const riftNpc = await waitForNpcByTemplate(c2, RIFT_RECRUIT_ID, opts.timeoutMs, 'Rift Post Recruit');
                const rStatus = await talkAndBypass(c2, riftNpc, RIFT_SPOT, 'rift status', opts.timeoutMs, 'rift status');
                assert.match(rStatus.html, /rift|recruit|fragment|party/i, 'Expected Rift status HTML');
                const rNeg = await talkAndBypass(c2, riftNpc, RIFT_SPOT, 'rift enter recruit', opts.timeoutMs, 'rift neg enter');
                assert.match(rNeg.html, /party|fragment|member|cannot/i, 'Expected Rift solo rejection HTML: ' + rNeg.html);
                check('rift positive+negative: status HTML and solo enter rejected');
            } finally {
                await c2.logoutAndClose({ timeoutMs: 1500 }).catch(() => c2.close());
            }
        }

        // Seed level-4 clan for headless_1 at Herald; move headless_2 to Warehouse Keeper Wilford.
        await stopServer(proc);
        proc = null;
        withDb(dbPath, (db) => {
            const info = db.prepare('INSERT INTO clans (name, level, leaderId) VALUES (?, 4, ?)').run('HeadlessClanE2E', charIds.headless_1);
            db.prepare('UPDATE characters SET clanId = ? WHERE id = ?').run(Number(info.lastInsertRowid), charIds.headless_1);
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE id = ?')
                .run(WAREHOUSE_SPOT.x, WAREHOUSE_SPOT.y, WAREHOUSE_SPOT.z, charIds.headless_2);
        });
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);

        {
            const c1 = await loginEnter('headless_1');
            try {
                const herald = await waitForNpcByTemplate(c1, GLUDIO_HERALD_ID, opts.timeoutMs, 'Sir Tyron');
                const atkHtml = await talkAndBypass(c1, herald, HERALD_SPOT, 'castle-siege attack', opts.timeoutMs, 'siege attack');
                assert.match(atkHtml.html, /HeadlessClanE2E/i, 'Expected HeadlessClanE2E in siege attack HTML');
                const siegeRow = withDb(dbPath, (db) => db.prepare('SELECT state FROM castle_sieges WHERE castleId = 1').get());
                assert.ok(siegeRow && siegeRow.state, 'Expected Gludio castle_sieges row persisted');
                const parsedSiege = JSON.parse(siegeRow.state);
                assert.ok(Array.isArray(parsedSiege.registrations) && parsedSiege.registrations.length === 1, 'Expected 1 persisted registration');
                check('siege positive: level-4 clan leader registered and persisted in castle_sieges', {
                    registrations: parsedSiege.registrations
                });

                // Positive clan bypass HTML.
                const clanSeq = c1.receivedAfter(0).length;
                c1.bypass('clan level-info');
                const clanPkt = await c1.packet('NpcHtml', { sinceSeq: clanSeq, timeoutMs: opts.timeoutMs });
                const clanHtml = parseNpcHtml(clanPkt);
                assert.ok(clanHtml && /level|clan/i.test(clanHtml.html), 'Expected clan level-info HTML, got: ' + (clanHtml && clanHtml.html));
                check('clan positive: level-info HTML returned');
            } finally {
                await c1.logoutAndClose({ timeoutMs: 1500 }).catch(() => c1.close());
            }

            const c2 = await loginEnter('headless_2');
            try {
                const wh = await waitForNpcByTemplate(c2, WAREHOUSE_WILFORD_ID, opts.timeoutMs, 'Wilford');
                const openSeq = c2.receivedAfter(0).length;
                c2.action(wh.objectId, toLoc(WAREHOUSE_SPOT));
                await sleep(80);
                c2.action(wh.objectId, toLoc(WAREHOUSE_SPOT));
                await sleep(100);
                c2.bypass('warehouse deposit');
                const whPkt = await c2.packet('WareHouseDepositList', { sinceSeq: openSeq, timeoutMs: opts.timeoutMs });
                assert.ok(whPkt, 'Expected WareHouseDepositList (0x41)');
                check('warehouse positive: personal deposit window opened');
            } finally {
                await c2.logoutAndClose({ timeoutMs: 1500 }).catch(() => c2.close());
            }
        }

        // Verify siege registration survived a full server restart before checking Chamberlain.
        await stopServer(proc);
        proc = null;
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        {
            const c1 = await loginEnter('headless_1');
            try {
                const herald = await waitForNpcByTemplate(c1, GLUDIO_HERALD_ID, opts.timeoutMs, 'Sir Tyron');
                const stHtml = await talkAndBypass(c1, herald, HERALD_SPOT, 'castle-siege status', opts.timeoutMs, 'siege status after restart');
                assert.match(stHtml.html, /HeadlessClanE2E/i, 'Expected HeadlessClanE2E siege registration to survive restart');
                assert.match(stHtml.html, /Your registration:\s*attack/i, 'Expected attacker registration line after restart');
                check('siege restart persistence: attacker registration survived restart');
            } finally {
                await c1.logoutAndClose({ timeoutMs: 1500 }).catch(() => c1.close());
            }
        }

        // Negative Chamberlain check for non-owner.
        await stopServer(proc);
        proc = null;
        withDb(dbPath, (db) => {
            db.prepare('UPDATE characters SET locX = ?, locY = ?, locZ = ? WHERE id = ?')
                .run(CHAMBERLAIN_SPOT.x, CHAMBERLAIN_SPOT.y, CHAMBERLAIN_SPOT.z, charIds.headless_1);
        });
        proc = spawnServer(opts, paths, logs);
        ready = await waitForReady(proc, readyFile, logs);
        {
            const c1 = await loginEnter('headless_1');
            try {
                const ch = await waitForNpcByTemplate(c1, GLUDIO_CHAMBERLAIN_ID, opts.timeoutMs, 'Chamberlain Crosby');
                const chHtml = await talkAndBypass(c1, ch, CHAMBERLAIN_SPOT, 'castle-chamberlain', opts.timeoutMs, 'chamberlain non-owner');
                assert.match(chHtml.html, /not (the )?(castle )?owner|only (the )?(castle )?owner|do not own|not lord|deny/i, 'Expected non-owner rejection HTML: ' + chHtml.html);
                check('castle services negative: non-owner rejected by Chamberlain Crosby');
            } finally {
                await c1.logoutAndClose({ timeoutMs: 1500 }).catch(() => c1.close());
            }
        }

        await stopServer(proc);
        proc = null;
        check('clean shutdown exited with code 0');

        result.ok = true;
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else console.log('GREEN: live C4 E2E suite passed (' + result.checks.length + ' checks)');
    } catch (err) {
        result.error = err && err.stack ? err.stack : String(err);
        if (opts.json) console.log(JSON.stringify(result, null, 2));
        else {
            console.error('[FAIL] ' + (err && err.message ? err.message : String(err)));
            if (logs.text) console.error('--- l2-server log tail ---\n' + logs.text.slice(-1500));
        }
        process.exitCode = 1;
    } finally {
        if (proc) {
            try { await stopServer(proc); } catch (_) { /* ignore in cleanup */ }
        }
        try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch (_) { /* ignore */ }
    }
}

main();
