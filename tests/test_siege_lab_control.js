'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const scripts = path.resolve(__dirname, '../scripts');
const lab = path.resolve(__dirname, '../tmp/siege-lab');
const run = path.join(lab, 'run-shutdown-fixture');
const pid = 32123;
const instance = 'a'.repeat(32);
const priorInstance = 'b'.repeat(32);

function fixture({ snapshotInstance = instance, age = 0 } = {}) {
    const files = new Map([
        [path.join(lab, 'current.json'), JSON.stringify({ run, pid, instance })],
        [path.join(run, 'ready.pid'), String(pid)],
        [path.join(run, 'roster.json'), JSON.stringify({ castleId: 1, clanId: 1, members: [] })],
        [path.join(run, 'state.json'), JSON.stringify({ instance: snapshotInstance, time: new Date(Date.now() - age).toISOString() })]
    ]);
    const fakeFs = {
        existsSync: file => files.has(file),
        readFileSync: file => files.get(file),
        writeFileSync: (file, contents) => files.set(file, contents),
        mkdirSync() {}
    };
    return { files, fakeFs };
}

function runScript(file, modules, globals) {
    const filename = path.join(scripts, file);
    const source = fs.readFileSync(filename, 'utf8');
    const script = file === 'siege-lab-runtime.js' ? `(function () {\n${source}\n})()` : source;
    return vm.runInNewContext(script, {
        __dirname: scripts,
        require: name => Object.hasOwn(modules, name) ? modules[name] : require(name),
        ...globals
    }, { filename });
}

async function stop(fixture, waitForRuntime = () => assert.fail('Unexpected wait for shutdown')) {
    const errors = [];
    const probes = [];
    const cli = { argv: ['', '', 'stop'], chdir() {}, kill: (...args) => probes.push(args) };
    await runScript('siege-lab.js', {
        'node:fs': fixture.fakeFs,
        'node:timers/promises': { setTimeout: async () => waitForRuntime() }
    }, { process: cli, console: { error: message => errors.push(message) } });
    assert(probes.length > 0 && probes.every(([probedPid, signal]) => probedPid === pid && signal === 0));
    return { errors, exitCode: cli.exitCode };
}

async function main() {
    // A worker inherits the preload, but must never initialize the lab's world hooks.
    assert.equal(runScript('siege-lab-runtime.js', { 'node:worker_threads': { isMainThread: false } }, {}), undefined);
    const marker = path.join(run, `stop-${instance}`);
    for (const stale of [fixture({ age: 60000 }), fixture({ snapshotInstance: priorInstance })]) {
        // Even a live, reused PID with a matching ready.pid cannot authorize shutdown.
        assert.deepEqual(await stop(stale), { errors: ['No running siege lab'], exitCode: 1 });
        assert.equal(stale.files.has(marker), false);
    }

    const current = fixture();
    const priorMarker = path.join(run, `stop-${priorInstance}`);
    const receipt = path.join(run, `stopped-${instance}`);
    current.files.set(priorMarker, '');
    let tick;
    let onExit;
    let stopped = false;
    const signals = [];
    const loopback = { hostname: '127.0.0.1' };
    const config = { AuthServer: loopback, GameServer: loopback, WorldObserver: loopback,
        Database: { path: path.join(run, 'world.sqlite'), historyPath: path.join(run, 'history.sqlite') } };
    runScript('siege-lab-runtime.js', {
        'node:fs': current.fakeFs,
        '../src/Global': {},
        '../src/GameServer/Siege/Runtime': { battlefield: () => null },
        '../src/GameServer/Siege/CastleSiege': { CastleSiege: class {} },
        '../src/GameServer/Siege/Rules': {},
        '../src/GameServer/Siege/BotAttackPlan': {}
    }, {
        global: { options: { default: config } },
        invoke: name => name === 'GameServer/Npc/Npc' ? class {} : {},
        setInterval(callback) { tick = callback; return { unref() {} }; },
        clearInterval() { stopped = true; },
        process: {
            env: { L2NODE_SIEGE_LAB: run, L2NODE_CONFIG_FILE: path.join(run, 'world.ini'), L2NODE_SIEGE_LAB_INSTANCE: instance },
            pid,
            once(event, callback) { assert.equal(event, 'exit'); onExit = callback; },
            kill(...args) { signals.push(args); }
        },
        console: { error: (...args) => assert.fail(args.join(' ')) }
    });
    tick();
    assert.equal(stopped, false);
    assert.deepEqual(signals, []);

    let waits = 0;
    const result = await stop(current, () => {
        assert(++waits <= 2, 'CLI did not accept the matching shutdown receipt');
        if (waits === 1) {
            assert(current.files.has(marker));
            tick();
            assert.equal(stopped, true);
            assert.deepEqual(signals, [[pid, 'SIGTERM']]);
            assert.equal(current.files.has(receipt), false);
        } else {
            onExit();
        }
    });
    assert.deepEqual(result, { errors: [], exitCode: undefined });
    assert.equal(waits, 2);
    assert(current.files.has(receipt));
    console.log('Siege lab stop rejects stale PIDs and waits for its own shutdown receipt');
}

main().catch(error => { console.error(error); process.exitCode = 1; });
