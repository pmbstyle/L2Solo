'use strict';

const { spawn } = require('child_process');
const path = require('path');
const fs = require('fs');
const { ensureGeodata, releaseGeodataUsage, transferGeodataUsage } = require('./geodata-bootstrap');
const {
    acquireDatabaseAccess,
    resolveDatabasePaths,
    rejectUpdateBeforeMigrations,
    beginUpdateMigrations
} = require('./database-access');

const rootDir = fs.existsSync(path.join(__dirname, '..', 'config', 'default.ini'))
    ? path.resolve(__dirname, '..')
    : path.resolve(__dirname, '../..');
const isWindows = process.platform === 'win32';
const readyFile = path.join(rootDir, 'tmp', 'ready.json');
const statusFile = path.join(rootDir, 'tmp', 'launcher-status.json');
let serverChild = null;
let shuttingDown = false;
let geodataUsage = null;
let geodataOwnerPid = process.pid;
let releaseDbAccess = null;
let readyTimer = null;
let populationTimer = null;

function log(message) {
    console.info(`Startup    :: ${message}`);
}

// Small INI reader for the [Database] layer resolution (same layering as the
// launcher and the native server: default.ini, optional shared override, then
// local.ini or L2NODE_CONFIG_FILE).
function parseIni(file, target = {}) {
    let raw;
    try { raw = fs.readFileSync(file, 'utf8'); } catch (_) { return target; }
    let section = target;
    for (const line of raw.split(/\r?\n/)) {
        const trimmed = line.trim();
        if (!trimmed || trimmed.startsWith(';') || trimmed.startsWith('#')) continue;
        const header = trimmed.match(/^\[([^\]]+)\]$/);
        if (header) {
            section = target[header[1]] = target[header[1]] || {};
            continue;
        }
        const separator = trimmed.indexOf('=');
        if (separator === -1) continue;
        section[trimmed.slice(0, separator).trim()] = trimmed.slice(separator + 1).trim();
    }
    return target;
}

function readConfig() {
    const config = parseIni(path.join(rootDir, 'config', 'default.ini'));
    const shared = process.env.L2NODE_SHARED_CONFIG_FILE;
    const override = process.env.L2NODE_CONFIG_FILE;
    const local = override ? null : path.join(rootDir, 'config', 'local.ini');
    for (const file of [shared, local, override]) if (file) parseIni(path.resolve(rootDir, file), config);
    return config;
}

function resolveServerBinary() {
    const configured = String(process.env.L2SERVER_BIN || '').trim();
    if (configured) return path.resolve(rootDir, configured);
    const platform = `${process.platform}-${process.arch}`;
    const exe = isWindows ? '.exe' : '';
    const candidates = [
        path.join(rootDir, 'bin', `l2-server.${platform}${exe}`),
        path.join(rootDir, 'bin', `l2-server${exe}`),
        path.join(rootDir, 'target', 'release', `l2-server${exe}`),
        path.join(rootDir, 'target', 'debug', `l2-server${exe}`)
    ];
    const found = candidates.find(file => { try { return fs.statSync(file).isFile(); } catch (_) { return false; } });
    if (!found) {
        throw new Error(`No native l2-server binary found (looked for ${candidates.map(file => path.relative(rootDir, file)).join(', ')}).`);
    }
    return found;
}

function readJson(file) {
    try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
    catch (_) { return null; }
}

function sendToLauncher(message) {
    if (process.connected && !shuttingDown) process.send(message, () => {});
}

function reportPopulation() {
    if (shuttingDown || !process.connected) return;
    const status = readJson(statusFile);
    if (!status || ![status.bots, status.players, status.capacity].every(value => Number.isSafeInteger(value) && value >= 0 && value <= 1000000)) return;
    sendToLauncher({ type: 'launcher:population', bots: status.bots, players: status.players, capacity: status.capacity });
}

function announceReady() {
    if (shuttingDown) return;
    const ready = readJson(readyFile);
    if (!ready || !Number.isSafeInteger(ready.authPort) || !Number.isSafeInteger(ready.gamePort)) return;
    if (readyTimer) { clearInterval(readyTimer); readyTimer = null; }
    sendToLauncher({ type: 'launcher:listening', service: 'AuthServer', port: ready.authPort });
    sendToLauncher({ type: 'launcher:listening', service: 'GameServer', port: ready.gamePort });
    sendToLauncher({ type: 'launcher:initialized' });
    console.info('GameServer :: successful init');
    reportPopulation();
    if (!populationTimer) {
        populationTimer = setInterval(reportPopulation, 2000);
        populationTimer.unref?.();
    }
}

function releaseDatabaseLock() {
    if (!releaseDbAccess) return;
    const release = releaseDbAccess;
    releaseDbAccess = null;
    try { release(); } catch (_) { /* lock already closed */ }
}

function stopServer() {
    if (shuttingDown) return;
    shuttingDown = true;
    if (readyTimer) { clearInterval(readyTimer); readyTimer = null; }
    if (populationTimer) { clearInterval(populationTimer); populationTimer = null; }

    if (!serverChild || serverChild.killed || serverChild.exitCode !== null) {
        releaseDatabaseLock();
        process.exit(0);
        return;
    }

    serverChild.once('exit', () => process.exit(0));
    // The native server drains and checkpoints on stdin EOF (`--exit-on-stdin-eof`).
    try { serverChild.stdin.end(); } catch (_) { /* already closed */ }
    setTimeout(() => {
        if (serverChild && serverChild.exitCode === null && serverChild.signalCode === null) serverChild.kill('SIGKILL');
    }, 18000).unref();
}

function prepareDatabaseAndTrial() {
    const databasePaths = resolveDatabasePaths(rootDir, readConfig().Database || {});
    let expected = null;
    if (process.env.L2NODE_UPDATE_TRIAL === '1') {
        if (!process.env.L2NODE_UPDATE_DATABASES) throw new Error('The update trial is missing its database snapshot authorization.');
        expected = JSON.parse(process.env.L2NODE_UPDATE_DATABASES);
    }
    try {
        releaseDbAccess = acquireDatabaseAccess(databasePaths[0]);
        if (expected) beginUpdateMigrations(rootDir, expected, databasePaths);
    } catch (error) {
        releaseDatabaseLock();
        if (expected) rejectUpdateBeforeMigrations(rootDir, expected);
        throw error;
    }
}

async function startServer(directory) {
    // Resolve the binary before opening the update rollback window: a missing
    // binary must not look like a database-touching startup failure.
    const binary = resolveServerBinary();
    prepareDatabaseAndTrial();
    log(`starting native l2-server (${path.relative(rootDir, binary) || binary})`);
    for (const file of [readyFile, statusFile]) { try { fs.rmSync(file, { force: true }); } catch (_) { /* no stale file */ } }
    fs.mkdirSync(path.dirname(readyFile), { recursive: true });
    serverChild = spawn(binary, ['--ready-file', readyFile, '--status-file', statusFile, '--exit-on-stdin-eof'], {
        cwd: rootDir,
        stdio: ['pipe', 'pipe', 'pipe'],
        env: { ...process.env, L2NODE_GEODATA_DIR: directory, L2NODE_GEODATA_USAGE_FILE: geodataUsage },
        windowsHide: isWindows
    });

    const child = serverChild;
    child.stdin?.on('error', () => {});
    child.stdout.on('data', chunk => process.stdout.write(chunk));
    child.stderr.on('data', chunk => process.stderr.write(chunk));
    child.on('error', (error) => {
        if (readyTimer) { clearInterval(readyTimer); readyTimer = null; }
        if (populationTimer) { clearInterval(populationTimer); populationTimer = null; }
        releaseGeodataUsage(geodataUsage, geodataOwnerPid);
        releaseDatabaseLock();
        console.error(`Startup    :: failed to start native l2-server: ${error.message}`);
        if (serverChild === child) serverChild = null;
        process.exit(1);
    });
    child.on('exit', (code, signal) => {
        if (readyTimer) { clearInterval(readyTimer); readyTimer = null; }
        if (populationTimer) { clearInterval(populationTimer); populationTimer = null; }
        releaseGeodataUsage(geodataUsage, child.pid);
        releaseDatabaseLock();
        serverChild = null;
        if (shuttingDown) {
            process.exit(0);
            return;
        }
        if (signal) {
            process.kill(process.pid, signal);
            return;
        }
        process.exit(code || 0);
    });
    try {
        await transferGeodataUsage(geodataUsage, child.pid);
        geodataOwnerPid = child.pid;
    } catch (error) {
        try { child.kill('SIGTERM'); } catch (_) { /* already exited */ }
        releaseDatabaseLock();
        throw error;
    }
    readyTimer = setInterval(announceReady, 100);
    readyTimer.unref?.();
}

async function main() {
    const transaction = path.join(rootDir, '.l2solo/transaction.json');
    if (fs.existsSync(transaction) && JSON.parse(fs.readFileSync(transaction, 'utf8')).phase !== 'committed'
        && process.env.L2NODE_UPDATE_TRIAL !== '1') throw new Error('Finish verifying this server update in the desktop launcher before starting it directly.');
    const geodata = await ensureGeodata({ logger: log, acquireUsage: true });
    geodataUsage = geodata.usageFile;
    await startServer(geodata.directory);
}

process.on('exit', () => {
    releaseGeodataUsage(geodataUsage, geodataOwnerPid);
    releaseDatabaseLock();
});
process.on('SIGINT', () => stopServer());
process.on('SIGTERM', () => stopServer());
// A desktop launcher can disappear without sending a signal (crash/OS quit).
// Retain the normal database drain rather than orphaning the server tree.
process.on('disconnect', () => stopServer());
process.on('message', (message) => {
    if (message?.type === 'shutdown') stopServer();
    // The native server has no trial-commit handshake; the wrapper keeps the
    // process alive until the launcher commits or stops it.
});
main().catch((error) => {
    console.error(`Startup    :: server startup failed: ${error.message}`);
    process.exit(1);
});
