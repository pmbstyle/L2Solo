#!/usr/bin/env node
'use strict';

/**
 * Isolated accelerated living-world soak test for native l2-server.
 *
 * Boots target/release/l2-server on a throwaway SQLite DB and ephemeral ports
 * with BotPopulation enabled (never touches server/tmp/nodel2.sqlite), runs for
 * a bounded duration while sampling RSS RAM and SQLite progress, asserts:
 *   - process stays alive and responsive throughout the soak window
 *   - zero Rust panics, SQLITE_BUSY / database-is-locked errors, or fatal logs
 *   - RSS RAM stays bounded below --max-rss-mb
 *   - clean shutdown exits with code 0
 *
 * Usage:
 *   node scripts/live-soak-smoke.js [--binary <path>] [--duration-sec <n>]
 *                                   [--bots <n>] [--max-rss-mb <n>] [--json]
 */

const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');

const REPO_ROOT = path.resolve(__dirname, '..');

function parseArgs(argv) {
    const opts = {
        binary: path.join(REPO_ROOT, 'target', 'release', 'l2-server'),
        dataDir: null,
        durationSec: 25,
        bots: 40,
        maxRssMb: 2048,
        json: false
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
        else if (arg === '--duration-sec') opts.durationSec = Number(next());
        else if (arg === '--bots') opts.bots = Number(next());
        else if (arg === '--max-rss-mb') opts.maxRssMb = Number(next());
        else if (arg === '--json') opts.json = true;
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node scripts/live-soak-smoke.js [--binary <path>] [--duration-sec <n>] [--bots <n>] [--max-rss-mb <n>] [--json]');
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
    return opts;
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function readRssMb(pid) {
    try {
        const status = fs.readFileSync('/proc/' + pid + '/status', 'utf8');
        const m = status.match(/^VmRSS:\s+(\d+)\s+kB$/m);
        return m ? Math.round((Number(m[1]) / 1024) * 10) / 10 : null;
    } catch (_) {
        return null;
    }
}

function buildIni(dbPath, bots) {
    return [
        '[Database]', 'path = ' + dbPath,
        '[AuthServer]', 'hostname = 127.0.0.1', 'port = 0',
        '[GameServer]', 'hostname = 127.0.0.1', 'port = 0', 'allowDirectZeroAuth = true',
        '[WorldObserver]', 'enabled = false',
        '[BotPopulation]',
        'enabled = true',
        'maxBots = ' + bots,
        'starterBotsPerRace = ' + Math.max(1, Math.floor(bots / 5)),
        'maxPlayingPopulation = ' + bots,
        'generatedColdSeedDelayMs = 1000',
        '[ClanSimulation]', 'enabled = true',
        '[Sieges]', 'enabled = true',
        '[ClanWars]', 'enabled = true',
        '[SevenSigns]', 'enabled = true', 'botParticipation = true',
        '[General]', 'maxLevel = 78', 'progressionPreset = x1', 'expRate = 1.0', 'spRate = 1.0', ''
    ].join('\n');
}

async function waitForReady(proc, readyFile, logs, timeoutMs = 45000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (proc.exitCode !== null || proc.signalCode !== null) {
            throw new Error('l2-server exited before ready: ' + logs.text.slice(-1000));
        }
        try {
            const ready = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
            if (Number.isInteger(ready.authPort) && ready.authPort > 0 && Number.isInteger(ready.gamePort) && ready.gamePort > 0) {
                return ready;
            }
        } catch (_) { /* not ready yet */ }
        await sleep(100);
    }
    throw new Error('l2-server did not become ready in ' + timeoutMs + 'ms: ' + logs.text.slice(-1000));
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
        let deadline = Date.now() + 20000;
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
    assert.strictEqual(proc.signalCode, null, 'Soak server killed by signal ' + proc.signalCode);
    assert.strictEqual(proc.exitCode, 0, 'Soak server exited with ' + proc.exitCode);
}

async function main() {
    const opts = parseArgs(process.argv.slice(2));
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-live-soak-'));
    const dbPath = path.join(tmpDir, 'nodel2.sqlite');
    const iniPath = path.join(tmpDir, 'soak.ini');
    const readyFile = path.join(tmpDir, 'ready.json');
    fs.writeFileSync(iniPath, buildIni(dbPath, opts.bots));
    const logs = { text: '' };
    let proc = null;

    try {
        const args = ['--config', iniPath, '--ready-file', readyFile, '--exit-on-stdin-eof'];
        if (opts.dataDir) args.push('--data-dir', opts.dataDir);
        const env = { ...process.env, L2NODE_CONFIG_FILE: iniPath, L2NODE_SHARED_CONFIG_FILE: '' };
        proc = spawn(opts.binary, args, { cwd: REPO_ROOT, env, stdio: ['pipe', 'pipe', 'pipe'] });
        proc.stdin?.on('error', () => {});
        proc.stdout.on('data', (chunk) => { logs.text += chunk.toString(); });
        proc.stderr.on('data', (chunk) => { logs.text += chunk.toString(); });

        const ready = await waitForReady(proc, readyFile, logs);
        const rssSamples = [];
        const start = Date.now();
        while (Date.now() - start < opts.durationSec * 1000) {
            assert.strictEqual(proc.exitCode, null, 'Soak server exited prematurely: ' + logs.text.slice(-1000));
            assert.strictEqual(proc.signalCode, null, 'Soak server killed by signal ' + proc.signalCode);
            const rss = readRssMb(proc.pid);
            if (rss !== null) {
                rssSamples.push(rss);
                assert.ok(rss <= opts.maxRssMb, 'RSS ' + rss + ' MB exceeded limit ' + opts.maxRssMb + ' MB');
            }
            await sleep(2000);
        }

        await stopServer(proc);
        proc = null;

        // Scan server logs for panics, SQLite lock contention, or fatal errors.
        const badMatch = logs.text.match(/thread '[^']+' panicked|SQLITE_BUSY|database is locked|FATAL|fatal error/i);
        assert.ok(!badMatch, 'Bad log line detected during soak: ' + (badMatch ? badMatch[0] : ''));

        // Inspect SQLite integrity and active bot state.
        const db = new DatabaseSync(dbPath, { readOnly: true });
        let botRows = 0;
        let integrity = 'unknown';
        try {
            integrity = String(db.prepare('PRAGMA integrity_check;').get().integrity_check);
            const t = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='bot_life_state'").get();
            if (t) {
                botRows = Number(db.prepare('SELECT COUNT(*) AS cnt FROM bot_life_state').get().cnt);
            }
        } finally {
            db.close();
        }
        assert.strictEqual(integrity, 'ok', 'SQLite integrity_check failed: ' + integrity);
        assert.ok(botRows > 0, 'Expected active bots in bot_life_state, got ' + botRows);

        const peakRssMb = rssSamples.length ? Math.max(...rssSamples) : null;
        const summary = {
            ok: true,
            durationSec: opts.durationSec,
            botsConfigured: opts.bots,
            botLifeStateRows: botRows,
            authPort: ready.authPort,
            gamePort: ready.gamePort,
            rssSamplesMb: rssSamples,
            peakRssMb,
            integrity
        };
        if (opts.json) console.log(JSON.stringify(summary, null, 2));
        else console.log('GREEN: live soak passed ' + JSON.stringify(summary));
    } catch (err) {
        if (opts.json) console.log(JSON.stringify({ ok: false, error: String(err) }, null, 2));
        else {
            console.error('[FAIL] ' + (err && err.message ? err.message : String(err)));
            if (logs.text) console.error('--- l2-server log tail ---\n' + logs.text.slice(-1500));
        }
        process.exitCode = 1;
    } finally {
        if (proc) {
            try { await stopServer(proc); } catch (_) { /* ignore */ }
        }
        try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch (_) { /* ignore */ }
    }
}

main();
