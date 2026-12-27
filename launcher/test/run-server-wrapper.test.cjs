'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { fork } = require('node:child_process');

const WINDOWS = process.platform === 'win32';

function webpackFixture() {
    const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-native-wrapper-'));
    const root = path.join(directory, 'server');
    const put = (name, content, mode) => {
        const file = path.join(root, name);
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, content, mode ? { mode } : undefined);
        return file;
    };
    put('package.json', '{"version":"0.3.3"}');
    put('config/default.ini', '[Database]\npath = tmp/world.sqlite\n[AuthServer]\nhostname=127.0.0.1\nport=2107\n[GameServer]\nhostname=127.0.0.1\nport=7777\n');
    put('scripts/database-access.js', fs.readFileSync(path.resolve(__dirname, '../server-scripts/database-access.js')));
    put('scripts/run-server.js', fs.readFileSync(path.resolve(__dirname, '../server-scripts/run-server.js')));
    put('scripts/geodata-release.json', '{}');
    put('scripts/geodata-bootstrap.js', `'use strict';
        const fs = require('node:fs');
        const path = require('node:path');
        const usageFile = path.join(__dirname, 'usage.json');
        module.exports = {
            async ensureGeodata() { fs.writeFileSync(usageFile, JSON.stringify({ pid: process.pid })); return { directory: __dirname, usageFile }; },
            async transferGeodataUsage(file, pid) { fs.writeFileSync(file, JSON.stringify({ pid })); },
            releaseGeodataUsage(file, pid) { try { if (JSON.parse(fs.readFileSync(file, 'utf8')).pid === pid) fs.rmSync(file, { force: true }); } catch (_) {} }
        };`);
    const binaryName = process.platform === 'win32' ? 'l2-server.win32-x64.exe' : `l2-server.${process.platform}-${process.arch}`;
    const binary = put(`bin/${binaryName}`, `#!/usr/bin/env node
        'use strict';
        const fs = require('node:fs');
        const path = require('node:path');
        const args = process.argv.slice(2);
        const ready = args[args.indexOf('--ready-file') + 1];
        const status = args[args.indexOf('--status-file') + 1];
        fs.mkdirSync(path.dirname(ready), { recursive: true });
        fs.writeFileSync(ready, JSON.stringify({ authPort: 2107, gamePort: 7777, observerPort: null, pid: process.pid }));
        fs.writeFileSync(status, JSON.stringify({ bots: 5, players: 1, capacity: 15, updatedAt: Date.now() }));
        console.log('l2-server ready: fixture');
        process.stdin.resume();
        process.stdin.on('end', () => process.exit(0));
        process.on('SIGTERM', () => process.exit(0));
    `, 0o755);
    return { directory, root, binary };
}

test('native server wrapper announces ports, relays population and drains on shutdown', { skip: WINDOWS }, async () => {
    const fixture = webpackFixture();
    const child = fork(path.join(fixture.root, 'scripts/run-server.js'), [], {
        cwd: fixture.root,
        env: { ...process.env, L2SERVER_BIN: fixture.binary, L2NODE_UPDATE_TRIAL: '0', L2NODE_CONFIG_FILE: path.join(fixture.root, 'config/default.ini') },
        silent: true
    });
    const { acquireDatabaseAccess } = require(path.join(fixture.root, 'scripts/database-access.js'));
    const messages = [];
    let stdout = '';
    let exitInfo = null;
    child.on('message', message => messages.push(message));
    child.stdout.on('data', data => { stdout += data; });
    child.stderr.on('data', data => { stdout += data; });
    const exited = new Promise(resolve => child.once('exit', (code, signal) => { exitInfo = { code, signal }; resolve({ code, signal }); }));
    try {
        const deadline = Date.now() + 20000;
        while (!messages.some(message => message.type === 'launcher:population') && Date.now() < deadline) {
            await new Promise(resolve => setTimeout(resolve, 30));
        }
        const listening = messages.filter(message => message.type === 'launcher:listening');
        assert.deepEqual(listening.map(message => [message.service, message.port]).sort(), [['AuthServer', 2107], ['GameServer', 7777]],
            `messages=${JSON.stringify(messages)} exit=${JSON.stringify(exitInfo)} output=${stdout} ready=${(() => { try { return fs.readFileSync(path.join(fixture.root, 'tmp/ready.json'), 'utf8'); } catch (e) { return e.message; } })()} envTrial=${process.env.L2NODE_UPDATE_TRIAL}`);
        assert.equal(messages.some(message => message.type === 'launcher:initialized'), true);
        const population = messages.find(message => message.type === 'launcher:population');
        assert.deepEqual({ bots: population.bots, players: population.players, capacity: population.capacity }, { bots: 5, players: 1, capacity: 15 });
        assert.match(stdout, /GameServer :: successful init/);
        assert.equal(fs.existsSync(path.join(fixture.root, 'tmp/ready.json')), true);
        assert.throws(() => acquireDatabaseAccess(path.join(fixture.root, 'tmp/world.sqlite')), error => error.statusCode === 409);
        assert.equal(fs.existsSync(path.join(fixture.root, 'tmp/world.sqlite.access.sqlite')), true);
        child.send({ type: 'shutdown' });
        const result = await exited;
        assert.equal(result.code, 0);
        assert.equal(fs.existsSync(path.join(fixture.root, 'scripts/usage.json')), false, 'geodata usage lease must be released');
        const release = acquireDatabaseAccess(path.join(fixture.root, 'tmp/world.sqlite'));
        release();
    } finally {
        if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
});

function trialFixture() {
    const fixture = webpackFixture();
    const journalPath = path.join(fixture.root, '.l2solo/transaction.json');
    const world = path.join(fixture.root, 'tmp/world.sqlite');
    const history = path.join(fixture.root, 'tmp/world-history.sqlite');
    const databaseBackup = { files: [{ path: world, existed: false }, { path: history, existed: false }] };
    fs.mkdirSync(path.dirname(journalPath), { recursive: true });
    fs.writeFileSync(journalPath, JSON.stringify({ id: 'test', phase: 'starting', startupProtocolVersion: 2, operations: [], databaseBackup }));
    return { ...fixture, journalPath, expected: JSON.stringify(databaseBackup.files) };
}

test('update trial marks the world rollback window open atomically before the server starts', { skip: WINDOWS }, async () => {
    const fixture = trialFixture();
    const child = fork(path.join(fixture.root, 'scripts/run-server.js'), [], {
        cwd: fixture.root,
        env: { ...process.env, L2SERVER_BIN: fixture.binary, L2NODE_UPDATE_TRIAL: '1',
            L2NODE_UPDATE_DATABASES: fixture.expected, L2NODE_CONFIG_FILE: path.join(fixture.root, 'config/default.ini') },
        silent: true
    });
    const messages = [];
    child.on('message', message => messages.push(message));
    const exited = new Promise(resolve => child.once('exit', (code, signal) => resolve({ code, signal })));
    try {
        const deadline = Date.now() + 20000;
        while (!messages.some(message => message.type === 'launcher:initialized') && Date.now() < deadline) {
            await new Promise(resolve => setTimeout(resolve, 30));
        }
        assert.equal(messages.some(message => message.type === 'launcher:initialized'), true);
        const journal = JSON.parse(fs.readFileSync(fixture.journalPath, 'utf8'));
        assert.equal(journal.phase, 'migrating');
        assert.equal(journal.startupDatabasePaths.length, 2);
        child.send({ type: 'shutdown' });
        const result = await exited;
        assert.equal(result.code, 0);
    } finally {
        if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
});

test('update trial fails closed when the rollback marker cannot be authorized', { skip: WINDOWS }, async () => {
    const fixture = trialFixture();
    const journalBefore = fs.readFileSync(fixture.journalPath, 'utf8');
    const child = fork(path.join(fixture.root, 'scripts/run-server.js'), [], {
        cwd: fixture.root,
        env: { ...process.env, L2SERVER_BIN: fixture.binary, L2NODE_UPDATE_TRIAL: '1',
            L2NODE_UPDATE_DATABASES: JSON.stringify([{ path: 'different.sqlite', existed: false }]),
            L2NODE_CONFIG_FILE: path.join(fixture.root, 'config/default.ini') },
        silent: true
    });
    const messages = [];
    let stderr = '';
    child.on('message', message => messages.push(message));
    child.stderr.on('data', chunk => { stderr += chunk; });
    const exited = new Promise(resolve => child.once('exit', (code, signal) => resolve({ code, signal })));
    try {
        const result = await exited;
        assert.notEqual(result.code, 0);
        assert.equal(messages.some(message => message.type === 'launcher:initialized'), false);
        assert.match(stderr, /not authorized|startup failed/i);
        assert.equal(JSON.parse(fs.readFileSync(fixture.journalPath, 'utf8')).phase, 'starting');
        assert.equal(fs.readFileSync(fixture.journalPath, 'utf8'), journalBefore);
        assert.equal(fs.existsSync(path.join(fixture.root, 'tmp/ready.json')), false);
    } finally {
        if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
        fs.rmSync(fixture.directory, { recursive: true, force: true });
    }
});
