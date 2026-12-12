'use strict';

const assert = require('node:assert/strict');
const EventEmitter = require('node:events');
const path = require('node:path');
const workerThreads = require('node:worker_threads');

const coordinatorPath = require.resolve('../src/DatabaseCheckpointCoordinator');
const OriginalWorker = workerThreads.Worker;

function deferred() {
    let resolve;
    let reject;
    const promise = new Promise((yes, no) => {
        resolve = yes;
        reject = no;
    });
    return { promise, resolve, reject };
}

function flushMicrotasks(turns = 6) {
    let chain = Promise.resolve();
    for (let i = 0; i < turns; i += 1) {
        chain = chain.then(() => undefined);
    }
    return chain;
}

class ControlledCheckpointWorker extends EventEmitter {
    constructor(scriptPath, options = {}) {
        super();
        this.scriptPath = scriptPath;
        this.workerData = options.workerData || {};
        this.messages = [];
        this.terminated = false;
        this.autoReady = true;
        this.onCheckpoint = null;
        this.onShutdown = null;
        this.onTerminate = null;
        ControlledCheckpointWorker.instances.push(this);
        if (ControlledCheckpointWorker.onConstruct) {
            ControlledCheckpointWorker.onConstruct(this);
        }
        if (this.autoReady) {
            queueMicrotask(() => {
                if (!this.terminated) this.emit('message', { type: 'ready' });
            });
        }
    }

    unref() {}

    postMessage(message) {
        this.messages.push(message);
        if (message.type === 'checkpoint') {
            if (this.onCheckpoint) {
                this.onCheckpoint(message, this);
                return;
            }
            queueMicrotask(() => {
                this.emit('message', {
                    type: 'result',
                    id: message.id,
                    result: { ok: true, mode: message.mode, busy: 0, logFrames: 1, checkpointedFrames: 1 }
                });
            });
            return;
        }
        if (message.type === 'shutdown') {
            if (this.onShutdown) {
                this.onShutdown(message, this);
                return;
            }
            queueMicrotask(() => {
                this.emit('message', {
                    type: 'result',
                    id: message.id,
                    result: { ok: true, mode: message.final ? 'truncate' : 'passive', busy: 0 }
                });
            });
        }
    }

    async terminate() {
        this.terminated = true;
        if (this.onTerminate) return this.onTerminate(this);
        return 0;
    }
}
ControlledCheckpointWorker.instances = [];
ControlledCheckpointWorker.onConstruct = null;

function loadCoordinator() {
    ControlledCheckpointWorker.instances.length = 0;
    ControlledCheckpointWorker.onConstruct = null;
    delete require.cache[coordinatorPath];
    workerThreads.Worker = ControlledCheckpointWorker;
    return require(coordinatorPath);
}

const db1 = path.join(process.cwd(), 'tmp', 'synthetic-checkpoint-coordinator-1.sqlite');
const db2 = path.join(process.cwd(), 'tmp', 'synthetic-checkpoint-coordinator-2.sqlite');

async function testNormalLifecycle() {
    const Coordinator = loadCoordinator();
    const initial = Coordinator.start(db1, { intervalMs: 60000 });
    assert.equal(initial.started, true);
    assert.equal(initial.databasePath, path.resolve(db1));
    await flushMicrotasks();
    assert.equal(Coordinator.snapshot().ready, true);

    const res = await Coordinator.request({ force: true, mode: 'passive' });
    assert.equal(res.ok, true);
    assert.equal(res.mode, 'passive');
    assert.equal(Coordinator.snapshot().inFlight, false);

    const stopped = await Coordinator.stop({ final: true });
    assert.equal(stopped.stopped, true);
    assert.equal(stopped.final.ok, true);
    assert.equal(stopped.final.mode, 'truncate');

    const snap = Coordinator.snapshot();
    assert.equal(snap.started, false);
    assert.equal(snap.ready, false);
    assert.equal(snap.inFlight, false);
    assert.equal(snap.databasePath, null);
}

async function testWorkerExitDuringStopActiveRequestClearsState() {
    const Coordinator = loadCoordinator();
    ControlledCheckpointWorker.onConstruct = (instance) => {
        instance.onCheckpoint = () => { /* hold request open until worker exits */ };
    };
    Coordinator.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();
    const worker1 = ControlledCheckpointWorker.instances[0];
    assert.equal(Coordinator.snapshot().ready, true);

    const reqPromise = Coordinator.request({ force: true, mode: 'passive' });
    assert.equal(Coordinator.snapshot().inFlight, true);

    const stopPromise = Coordinator.stop({ final: true });
    worker1.emit('exit', 1);

    await assert.rejects(reqPromise, /checkpoint worker exited code=1/);
    const stopped = await stopPromise;
    assert.deepEqual(stopped, { stopped: true, final: null });

    const snap = Coordinator.snapshot();
    assert.equal(snap.started, false);
    assert.equal(snap.ready, false);
    assert.equal(snap.inFlight, false);
    assert.equal(snap.databasePath, null);
    assert.equal(worker1.messages.filter((m) => m.type === 'shutdown').length, 0,
        'dead worker must not receive a shutdown message');

    // Coordinator must be reusable cleanly for another database afterward.
    ControlledCheckpointWorker.onConstruct = null;
    Coordinator.start(db2, { intervalMs: 60000 });
    await flushMicrotasks();
    assert.equal(Coordinator.snapshot().started, true);
    assert.equal(Coordinator.snapshot().ready, true);
    assert.equal(Coordinator.snapshot().databasePath, path.resolve(db2));
    await Coordinator.stop({ final: false });
}

async function testConcurrentStartAfterExitDuringStopActiveRequestIsNotClobbered() {
    const Coordinator = loadCoordinator();
    let created = 0;
    ControlledCheckpointWorker.onConstruct = (instance) => {
        created += 1;
        if (created === 1) {
            instance.onCheckpoint = () => { /* hold until exit */ };
        }
    };

    Coordinator.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();
    const worker1 = ControlledCheckpointWorker.instances[0];

    const reqPromise = Coordinator.request({ force: true, mode: 'passive' });
    // Registered before stop() awaits activeRequest.promise, so this runs
    // in the microtask queue right after worker1 exits and before stop() resumes.
    let restartSnapshot = null;
    const restartDone = reqPromise.catch(() => {
        restartSnapshot = Coordinator.start(db2, { intervalMs: 60000 });
    });

    const stopPromise = Coordinator.stop({ final: true });
    worker1.emit('exit', 1);

    await restartDone;
    const stopped = await stopPromise;
    assert.deepEqual(stopped, { stopped: true, final: null });
    assert.equal(restartSnapshot.databasePath, path.resolve(db2));

    await flushMicrotasks();
    const snap = Coordinator.snapshot();
    assert.equal(snap.started, true, 'old stop() must not clear the newly started worker');
    assert.equal(snap.ready, true, 'old stop() must not clobber ready state of the new worker');
    assert.equal(snap.databasePath, path.resolve(db2), 'old stop() must not clobber databasePath of the new worker');

    const res = await Coordinator.request({ force: true, mode: 'passive' });
    assert.equal(res.ok, true);
    await Coordinator.stop({ final: false });
    assert.equal(Coordinator.snapshot().databasePath, null);
}

async function testWorkerExitDuringShutdownAndConcurrentStartDuringTerminate() {
    // 1. Worker exits during shutdown without answering.
    const Coordinator1 = loadCoordinator();
    ControlledCheckpointWorker.onConstruct = (instance) => {
        instance.onShutdown = () => {
            queueMicrotask(() => instance.emit('exit', 7));
        };
    };
    Coordinator1.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();
    const stopResult = await Coordinator1.stop({ final: true });
    assert.equal(stopResult.stopped, true);
    assert.equal(stopResult.final.ok, false);
    assert.match(stopResult.final.error, /checkpoint worker exited code=7/);
    assert.equal(Coordinator1.snapshot().started, false);
    assert.equal(Coordinator1.snapshot().ready, false);
    assert.equal(Coordinator1.snapshot().inFlight, false);
    assert.equal(Coordinator1.snapshot().databasePath, null);

    // 2. Worker emits exit during terminate(), and a new start(db2) runs
    // before terminate()'s promise resolves.
    const Coordinator2 = loadCoordinator();
    const terminateGate = deferred();
    let count = 0;
    ControlledCheckpointWorker.onConstruct = (instance) => {
        count += 1;
        if (count === 1) {
            instance.onTerminate = async (self) => {
                self.emit('exit', 0);
                await terminateGate.promise;
                return 0;
            };
        }
    };
    Coordinator2.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();

    const stopPromise = Coordinator2.stop({ final: true });
    await flushMicrotasks();

    // worker1 has exited inside terminate(), while stopPromise is still pending on terminateGate.
    assert.equal(Coordinator2.snapshot().started, false);
    assert.equal(Coordinator2.snapshot().databasePath, null);

    Coordinator2.start(db2, { intervalMs: 60000 });
    await flushMicrotasks();
    assert.equal(Coordinator2.snapshot().started, true);
    assert.equal(Coordinator2.snapshot().ready, true);
    assert.equal(Coordinator2.snapshot().databasePath, path.resolve(db2));

    terminateGate.resolve();
    const stopped = await stopPromise;
    assert.equal(stopped.stopped, true);

    const afterStop = Coordinator2.snapshot();
    assert.equal(afterStop.started, true, 'late terminate resolution must not clear the new worker');
    assert.equal(afterStop.ready, true, 'late terminate resolution must not clear ready on the new worker');
    assert.equal(afterStop.databasePath, path.resolve(db2), 'late terminate resolution must not clear new databasePath');

    await Coordinator2.stop({ final: false });
    assert.equal(Coordinator2.snapshot().databasePath, null);
}

async function testConcurrentStopCoalescesAndStartRejectsWhileWorkerAlive() {
    const Coordinator = loadCoordinator();
    let releaseRequest = null;
    ControlledCheckpointWorker.onConstruct = (instance) => {
        instance.onCheckpoint = (message) => {
            releaseRequest = () => instance.emit('message', {
                type: 'result',
                id: message.id,
                result: { ok: true, mode: message.mode, busy: 0 }
            });
        };
    };

    Coordinator.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();
    const worker1 = ControlledCheckpointWorker.instances[0];

    const req = Coordinator.request({ force: true });
    const stop1 = Coordinator.stop({ final: true });
    const stop2 = Coordinator.stop({ final: true });
    assert.equal(stop1, stop2, 'concurrent stop() calls must share the in-flight stop promise');

    assert.throws(() => Coordinator.start(db2, { intervalMs: 60000 }),
        /checkpoint coordinator already started for another database/,
        'start() must reject while the previous worker is still alive during stop()');

    releaseRequest();
    await req;
    const [res1, res2] = await Promise.all([stop1, stop2]);
    assert.equal(res1.stopped, true);
    assert.equal(res2.stopped, true);
    assert.equal(worker1.messages.filter((m) => m.type === 'shutdown').length, 1,
        'concurrent stop() calls must send only one shutdown message');
    assert.equal(Coordinator.snapshot().databasePath, null);
}

async function testPostMessageFailureAndRestartTimerCleanup() {
    const Coordinator = loadCoordinator();
    let failNextCheckpoint = true;
    ControlledCheckpointWorker.onConstruct = (instance) => {
        instance.onCheckpoint = () => {
            if (failNextCheckpoint) {
                failNextCheckpoint = false;
                throw new Error('synthetic_post_message_failure');
            }
        };
        instance.onShutdown = () => {
            throw new Error('synthetic_shutdown_post_failure');
        };
    };

    Coordinator.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();
    await assert.rejects(Coordinator.request({ force: true }), /synthetic_post_message_failure/);
    assert.equal(Coordinator.snapshot().inFlight, false, 'failed request postMessage must clear activeRequest');

    const stopped = await Coordinator.stop({ final: true });
    assert.equal(stopped.stopped, true);
    assert.equal(stopped.final.ok, false);
    assert.equal(stopped.final.error, 'synthetic_shutdown_post_failure');
    assert.equal(ControlledCheckpointWorker.instances[0].terminated, true,
        'worker must still be terminated when shutdown postMessage throws');
    assert.equal(Coordinator.snapshot().databasePath, null);
    assert.equal(Coordinator.snapshot().started, false);

    // Crash while running -> restartTimer armed -> idempotent start(db1) succeeds, stop() cancels restart & clears path.
    const Coordinator2 = loadCoordinator();
    Coordinator2.start(db1, { intervalMs: 60000 });
    await flushMicrotasks();
    ControlledCheckpointWorker.instances[0].emit('exit', 1);
    assert.equal(Coordinator2.snapshot().started, false);
    assert.equal(Coordinator2.snapshot().databasePath, path.resolve(db1));

    const sameDbSnap = Coordinator2.start(db1, { intervalMs: 60000 });
    assert.equal(sameDbSnap.databasePath, path.resolve(db1));
    assert.throws(() => Coordinator2.start(db2, { intervalMs: 60000 }),
        /checkpoint coordinator already started for another database/);

    const stopDuringRestart = await Coordinator2.stop({ final: false });
    assert.deepEqual(stopDuringRestart, { stopped: true, final: null });
    assert.equal(Coordinator2.snapshot().databasePath, null);
    assert.equal(Coordinator2.snapshot().started, false);
    assert.equal(Coordinator2.snapshot().ready, false);
    assert.equal(Coordinator2.snapshot().inFlight, false);
}

async function run() {
    try {
        await testNormalLifecycle();
        await testWorkerExitDuringStopActiveRequestClearsState();
        await testConcurrentStartAfterExitDuringStopActiveRequestIsNotClobbered();
        await testWorkerExitDuringShutdownAndConcurrentStartDuringTerminate();
        await testConcurrentStopCoalescesAndStartRejectsWhileWorkerAlive();
        await testPostMessageFailureAndRestartTimerCleanup();
        console.log('Database checkpoint coordinator stop cleanup checks passed');
    } finally {
        workerThreads.Worker = OriginalWorker;
        delete require.cache[coordinatorPath];
    }
}

run().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
