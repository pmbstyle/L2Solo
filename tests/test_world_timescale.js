'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawn, spawnSync } = require('node:child_process');
const { Worker } = require('node:worker_threads');
const { DatabaseSync } = require('node:sqlite');

const REPO_ROOT = path.resolve(__dirname, '..');
const RealClock = require('../src/RealClock');

const MINUTE_MS = 60 * 1000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;

async function testRealClockPassThroughAndHook() {
    assert.equal(RealClock.isAccelerated(), false);
    assert.equal(RealClock.scale(), 1);
    assert.ok(Math.abs(RealClock.now() - Date.now()) < 100);

    let fired = 0;
    let cancelledFired = 0;
    const cancelHandle = RealClock.setTimeout(() => { cancelledFired += 1; }, 20);
    RealClock.clearTimeout(cancelHandle);
    await new Promise((resolve) => {
        RealClock.setTimeout(() => { fired += 1; resolve(); }, 35);
    });
    assert.equal(fired, 1);
    assert.equal(cancelledFired, 0);

    let ticks = 0;
    await new Promise((resolve) => {
        const iv = RealClock.setInterval(() => {
            ticks += 1;
            if (ticks >= 2) {
                RealClock.clearInterval(iv);
                resolve();
            }
        }, 15);
    });
    assert.ok(ticks >= 2);

    // Positive control: synthetic __L2_REAL_CLOCK hook switches RealClock to accelerated mode.
    const prevHook = globalThis.__L2_REAL_CLOCK;
    try {
        const fakeRealNow = 1700000000123;
        globalThis.__L2_REAL_CLOCK = {
            now: () => fakeRealNow,
            setTimeout: globalThis.setTimeout.bind(globalThis),
            clearTimeout: globalThis.clearTimeout.bind(globalThis),
            setInterval: globalThis.setInterval.bind(globalThis),
            clearInterval: globalThis.clearInterval.bind(globalThis),
            currentScale: () => 12
        };
        assert.equal(RealClock.isAccelerated(), true);
        assert.equal(RealClock.scale(), 12);
        assert.equal(RealClock.now(), fakeRealNow);

        // Non-numeric custom scale falls back safely to 1.
        globalThis.__L2_REAL_CLOCK.currentScale = () => 'not-a-number';
        assert.equal(RealClock.scale(), 1);
    } finally {
        if (prevHook === undefined) delete globalThis.__L2_REAL_CLOCK;
        else globalThis.__L2_REAL_CLOCK = prevHook;
    }
    assert.equal(RealClock.isAccelerated(), false);
}

async function testRealClockWorkerSandbox() {
    const realClockPath = path.join(REPO_ROOT, 'src', 'RealClock.js');
    const result = await new Promise((resolve, reject) => {
        const worker = new Worker(
            `
            const { parentPort, workerData } = require('node:worker_threads');
            const rc = require(workerData.realClockPath);
            const loaded = Object.keys(require.cache);
            const forbidden = loaded.filter((p) => /\\/(Database|World|BotManager|Network)\\.js$/.test(p));
            parentPort.postMessage({
                ok: rc.scale() === 1 && rc.isAccelerated() === false && typeof rc.now() === 'number',
                forbidden
            });
            `,
            { eval: true, workerData: { realClockPath } }
        );
        worker.once('message', resolve);
        worker.once('error', reject);
        worker.once('exit', (code) => {
            if (code !== 0) reject(new Error(`worker exited with code ${code}`));
        });
    });
    assert.equal(result.ok, true);
    assert.deepEqual(result.forbidden, []);
}

function testPreloadSharedArrayBufferAndReArming() {
    const preloadPath = path.join(REPO_ROOT, 'scripts', 'world-timescale-preload.js');
    const realClockPath = path.join(REPO_ROOT, 'src', 'RealClock.js');
    const childCode = `
        const { Worker } = require('node:worker_threads');
        const RealClock = require(${JSON.stringify(realClockPath)});
        const startReal = RealClock.now();
        const initialMainScale = RealClock.scale();

        // Spawn worker immediately while still at 1x so BOTH main and worker arm 6000ms timers at 1x
        // and must be shortened via SharedArrayBuffer scaleEpoch re-arming when pacemaker engages 20x.
        const worker = new Worker(\`
            const { parentPort } = require('node:worker_threads');
            const RealClock = require(${JSON.stringify(realClockPath)});
            const t0 = RealClock.now();
            const initialWorkerScale = RealClock.scale();
            parentPort.postMessage({ type: 'armed', initialWorkerScale });
            setTimeout(() => {
                parentPort.postMessage({
                    type: 'timer_fired',
                    elapsedReal: RealClock.now() - t0,
                    finalScale: RealClock.scale()
                });
            }, 6000);
            parentPort.on('message', (msg) => {
                if (msg === 'ping_clock') {
                    parentPort.postMessage({
                        type: 'pong_clock',
                        virtualNow: Date.now(),
                        realNow: RealClock.now(),
                        scale: RealClock.scale()
                    });
                }
            });
        \`, { eval: true });

        let workerInitialScale = null;
        let workerTimerElapsed = null;
        let workerFinalScale = null;
        let mainArmedScale = null;
        let mainTimerElapsed = null;
        let realTimerElapsed = null;

        const workerArmed = new Promise((resolve, reject) => {
            worker.on('error', reject);
            const onMsg = (msg) => {
                if (msg.type === 'armed') {
                    workerInitialScale = msg.initialWorkerScale;
                    worker.off('message', onMsg);
                    resolve();
                }
            };
            worker.on('message', onMsg);
        });

        const workerTimerDone = new Promise((resolve, reject) => {
            worker.on('error', reject);
            const onMsg = (msg) => {
                if (msg.type === 'timer_fired') {
                    workerTimerElapsed = msg.elapsedReal;
                    workerFinalScale = msg.finalScale;
                    worker.off('message', onMsg);
                    resolve();
                }
            };
            worker.on('message', onMsg);
        });

        // Unscaled RealClock timeout must NOT be accelerated.
        const realDone = new Promise((resolve) => {
            const t0 = RealClock.now();
            RealClock.setTimeout(() => {
                realTimerElapsed = RealClock.now() - t0;
                resolve();
            }, 180);
        });

        (async () => {
            await workerArmed;
            mainArmedScale = RealClock.scale();
            const mainArmStart = RealClock.now();
            const mainTimerDone = new Promise((resolve) => {
                setTimeout(() => {
                    mainTimerElapsed = RealClock.now() - mainArmStart;
                    resolve();
                }, 6000);
            });

            await Promise.all([mainTimerDone, workerTimerDone, realDone]);

            // Bracket worker clock query with main virtual clock reads before/after to avoid spawn-latency flakiness.
            const mainBefore = Date.now();
            const workerClock = await new Promise((resolve, reject) => {
                worker.on('error', reject);
                const onMsg = (msg) => {
                    if (msg.type === 'pong_clock') {
                        worker.off('message', onMsg);
                        resolve(msg);
                    }
                };
                worker.on('message', onMsg);
                worker.postMessage('ping_clock');
            });
            const mainAfter = Date.now();
            const mainRealNow = RealClock.now();
            const acceleratedBeforeStop = RealClock.isAccelerated();
            const scaleBeforeStop = RealClock.scale();
            await worker.terminate();

            // Register an app-level SIGTERM listener (like NodeL2.js) so preload's prependListener
            // clamps scale to 1.0x immediately before the app handler executes.
            let scaleSeenInAppSigtermHandler = null;
            process.on('SIGTERM', () => {
                scaleSeenInAppSigtermHandler = RealClock.scale();
            });
            process.emit('SIGTERM');

            process.stdout.write(JSON.stringify({
                initialMainScale,
                workerInitialScale,
                mainArmedScale,
                mainTimerElapsed,
                workerTimerElapsed,
                workerFinalScale,
                realTimerElapsed,
                totalRealElapsed: RealClock.now() - startReal,
                mainBefore,
                mainAfter,
                workerVirtualNow: workerClock.virtualNow,
                workerRealNow: workerClock.realNow,
                workerClockScale: workerClock.scale,
                mainVirtualLeadMs: mainAfter - mainRealNow,
                workerVirtualLeadMs: workerClock.virtualNow - workerClock.realNow,
                acceleratedBeforeStop,
                scaleBeforeStop,
                scaleSeenInAppSigtermHandler,
                scaleAfterSigterm: RealClock.scale()
            }));
        })().catch((err) => {
            console.error(err);
            process.exit(1);
        });
    `;

    const env = {
        ...process.env,
        NODE_OPTIONS: `--require "${preloadPath}"`,
        L2DEV_TIMESCALE: '20',
        L2DEV_TIMESCALE_MODE: 'fixed',
        L2DEV_TIMESCALE_BOOT_GRACE_MS: '300',
        L2DEV_TIMESCALE_IMMEDIATE: '1'
    };
    const stdout = execFileSync(process.execPath, ['-e', childCode], {
        env,
        encoding: 'utf8',
        timeout: 15000
    });
    const lastLine = stdout.trim().split(/\r?\n/).pop();
    const out = JSON.parse(lastLine);

    assert.equal(out.initialMainScale, 1, 'preload must start at 1.0x before pacemaker engagement');
    assert.equal(out.workerInitialScale, 1, 'worker must observe 1.0x before pacemaker engagement');
    assert.equal(out.mainArmedScale, 1, 'main 6000ms timer must be armed while still at 1.0x');
    assert.equal(out.acceleratedBeforeStop, true);
    assert.equal(out.scaleBeforeStop, 20);
    assert.equal(out.workerFinalScale, 20);
    assert.equal(out.workerClockScale, 20);
    assert.ok(out.mainTimerElapsed >= 300 && out.mainTimerElapsed < 3500,
        `Expected re-armed main 6000ms virtual timer in [300, 3500)ms real, got ${out.mainTimerElapsed}ms`);
    assert.ok(out.workerTimerElapsed >= 300 && out.workerTimerElapsed < 3500,
        `Expected re-armed worker 6000ms virtual timer in [300, 3500)ms real, got ${out.workerTimerElapsed}ms`);
    assert.ok(out.realTimerElapsed >= 140,
        `Expected unscaled RealClock 180ms timer >= 140ms real, got ${out.realTimerElapsed}ms`);
    assert.ok(out.mainVirtualLeadMs > 2000, `Expected virtual lead > 2000ms, got ${out.mainVirtualLeadMs}ms`);
    assert.ok(out.workerVirtualLeadMs > 2000, `Expected worker virtual lead > 2000ms, got ${out.workerVirtualLeadMs}ms`);
    assert.ok(out.workerVirtualNow >= out.mainBefore - 50 && out.workerVirtualNow <= out.mainAfter + 50,
        `Expected worker virtualNow (${out.workerVirtualNow}) inside [${out.mainBefore - 50}, ${out.mainAfter + 50}]`);
    assert.equal(out.scaleSeenInAppSigtermHandler, 1);
    assert.equal(out.scaleAfterSigterm, 1);
}

async function testPreloadReadinessGateAndSignalNonSwallowing() {
    const preloadPath = path.join(REPO_ROOT, 'scripts', 'world-timescale-preload.js');
    const realClockPath = path.join(REPO_ROOT, 'src', 'RealClock.js');

    // Negative control: bootGraceMs=0 WITHOUT L2DEV_TIMESCALE_IMMEDIATE=1 must stay at 1.0x when coordinator is not ready.
    const gateStdout = execFileSync(process.execPath, ['-e', `
        const RealClock = require(${JSON.stringify(realClockPath)});
        const initialScale = RealClock.scale();
        RealClock.setTimeout(() => {
            process.stdout.write(JSON.stringify({ initialScale, afterGraceScale: RealClock.scale() }));
        }, 650);
    `], {
        env: {
            ...process.env,
            NODE_OPTIONS: `--require "${preloadPath}"`,
            L2DEV_TIMESCALE: '20',
            L2DEV_TIMESCALE_MODE: 'fixed',
            L2DEV_TIMESCALE_BOOT_GRACE_MS: '0',
            L2DEV_TIMESCALE_IMMEDIATE: '0'
        },
        encoding: 'utf8',
        timeout: 10000
    });
    const gateOut = JSON.parse(gateStdout.trim().split(/\r?\n/).pop());
    assert.equal(gateOut.initialScale, 1, 'bootGraceMs=0 must not eagerly accelerate at require time');
    assert.equal(gateOut.afterGraceScale, 1, 'readiness gate must hold 1.0x without coordinator ready or immediate flag');

    // Signal non-swallowing control: standalone script without its own SIGTERM handler must still terminate on SIGTERM.
    const exitInfo = await new Promise((resolve, reject) => {
        const child = spawn(process.execPath, ['-e', 'console.log("READY"); setInterval(() => {}, 1000);'], {
            env: {
                ...process.env,
                NODE_OPTIONS: `--require "${preloadPath}"`,
                L2DEV_TIMESCALE: '10',
                L2DEV_TIMESCALE_MODE: 'fixed',
                L2DEV_TIMESCALE_BOOT_GRACE_MS: '100',
                L2DEV_TIMESCALE_IMMEDIATE: '1'
            },
            stdio: ['ignore', 'pipe', 'pipe']
        });
        let sent = false;
        const killer = setTimeout(() => {
            child.kill('SIGKILL');
            reject(new Error('Child swallowed SIGTERM and did not exit'));
        }, 5000);
        child.stdout.on('data', (chunk) => {
            if (!sent && String(chunk).includes('READY')) {
                sent = true;
                child.kill('SIGTERM');
            }
        });
        child.once('error', (err) => { clearTimeout(killer); reject(err); });
        child.once('exit', (code, signal) => { clearTimeout(killer); resolve({ code, signal }); });
    });
    assert.equal(exitInfo.signal, 'SIGTERM', 'preload must not swallow default SIGTERM termination when no app handler is registered');
}

function testWorldTimeRebase() {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-timescale-rebase-'));
    try {
        const srcWorld = path.join(tmpDir, 'world.sqlite');
        const srcHistory = path.join(tmpDir, 'world.history.sqlite');
        const outDir = path.join(tmpDir, 'rebased');

        const targetNow = 1790000000000;
        const shiftHoursMs = 26 * HOUR_MS; // crosses UTC day, hour, and minute boundaries
        const futureNow = targetNow + shiftHoursMs;
        const leadAheadMs = 180000;

        const targetDay = Math.floor(targetNow / DAY_MS);
        const futureDay = Math.floor(futureNow / DAY_MS);
        const deltaDays = targetDay - futureDay;
        const futureHour = Math.floor(futureNow / HOUR_MS);
        const targetHour = Math.floor(targetNow / HOUR_MS);
        const deltaHours = targetHour - futureHour;
        const futureMinute = Math.floor(futureNow / MINUTE_MS);
        const targetMinute = Math.floor(targetNow / MINUTE_MS);
        const deltaMinutes = targetMinute - futureMinute;

        // Build synthetic world DB covering scalar cols, lead-ahead lastResolvedAt, trigger-derived projection,
        // world_meta string+JSON rows, character_death_experience.deathContext, clan_alliance_quests.lastTick,
        // epoch-ms version stamps, coarse epoch-bucketed tables, and non-time numeric control columns.
        const wdb = new DatabaseSync(srcWorld);
        wdb.exec(`
            CREATE TABLE characters (
                id INTEGER PRIMARY KEY,
                name TEXT,
                seed INTEGER,
                exp INTEGER,
                adena INTEGER,
                recDay INTEGER NOT NULL DEFAULT -1
            );
            CREATE TABLE character_recommendations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                day INTEGER NOT NULL,
                sourceId INTEGER NOT NULL,
                targetId INTEGER NOT NULL,
                reason TEXT NOT NULL,
                createdAt INTEGER NOT NULL,
                UNIQUE(day, sourceId, targetId)
            );
            CREATE TABLE character_death_experience (
                characterId INTEGER PRIMARY KEY,
                deathContext TEXT NOT NULL DEFAULT '{}',
                penaltyAppliedAt INTEGER NOT NULL
            );
            CREATE TABLE bot_life_state (
                characterId INTEGER PRIMARY KEY,
                phase TEXT,
                activity TEXT,
                updatedAt INTEGER,
                lastResolvedAt INTEGER,
                nextResolveAt INTEGER,
                statsJson TEXT
            );
            CREATE TABLE bot_party_candidate_projection (
                characterId INTEGER PRIMARY KEY,
                updatedAt INTEGER,
                statsJson TEXT
            );
            CREATE TRIGGER bot_party_candidate_stats AFTER UPDATE OF statsJson ON bot_life_state
            BEGIN
                UPDATE bot_party_candidate_projection
                SET updatedAt = NEW.updatedAt, statsJson = NEW.statsJson
                WHERE characterId = NEW.characterId;
            END;
            CREATE TABLE world_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE clan_alliance_quests (
                clanId INTEGER PRIMARY KEY,
                stateJson TEXT NOT NULL
            );
            CREATE TABLE castle_tax_income (
                minute INTEGER NOT NULL,
                castleId INTEGER NOT NULL,
                amount INTEGER NOT NULL,
                PRIMARY KEY (minute, castleId)
            ) WITHOUT ROWID;
            CREATE TABLE interaction_relations (
                id INTEGER PRIMARY KEY,
                updatedAt INTEGER,
                rowJson TEXT
            );
            CREATE TABLE castle_sieges (
                castleId INTEGER PRIMARY KEY,
                state TEXT
            );
            CREATE TABLE board_trade_meetings (
                id INTEGER PRIMARY KEY,
                terms TEXT NOT NULL
            );
        `);

        const largeSeed = 1790001234567; // Deliberately inside epoch-ms range as negative control
        const largeExp = 1790009999999;
        wdb.prepare('INSERT INTO characters (id, name, seed, exp, adena, recDay) VALUES (?, ?, ?, ?, ?, ?)')
            .run(1, 'headless-char-1', largeSeed, largeExp, 5000000, futureDay);
        wdb.prepare('INSERT INTO characters (id, name, seed, exp, adena, recDay) VALUES (?, ?, ?, ?, ?, ?)')
            .run(2, 'headless-char-2', 42, 100, 1000, -1); // -1 sentinel must remain untouched

        // Two consecutive days for same pair to prove zero UNIQUE(day, sourceId, targetId) collision during shift.
        wdb.prepare('INSERT INTO character_recommendations (id, day, sourceId, targetId, reason, createdAt) VALUES (?, ?, ?, ?, ?, ?)')
            .run(1, futureDay - 1, 1, 2, 'hunt', futureNow - DAY_MS);
        wdb.prepare('INSERT INTO character_recommendations (id, day, sourceId, targetId, reason, createdAt) VALUES (?, ?, ?, ?, ?, ?)')
            .run(2, futureDay, 1, 2, 'hunt', futureNow - 1000);

        wdb.prepare('INSERT INTO character_death_experience (characterId, deathContext, penaltyAppliedAt) VALUES (?, ?, ?)')
            .run(1, JSON.stringify({ timestamp: futureNow - 120000, cold: true }), futureNow - 120000);

        const statsObj = {
            restUntil: futureNow + 30000,
            coldPvp: { until: futureNow + 60000 },
            clanMembershipVersion: futureNow - 10000,
            clanGoalInvalidationVersion: futureNow - 5000,
            clanLevelSpVersion: 3, // Small counter version negative control must remain untouched
            generatedIndex: 1790005555555
        };
        wdb.prepare('INSERT INTO bot_life_state (characterId, phase, activity, updatedAt, lastResolvedAt, nextResolveAt, statsJson) VALUES (?, ?, ?, ?, ?, ?, ?)')
            .run(1, 'cold', 'hunting', futureNow, futureNow + leadAheadMs, futureNow + 15000, JSON.stringify(statsObj));
        wdb.prepare('INSERT INTO bot_party_candidate_projection (characterId, updatedAt, statsJson) VALUES (?, ?, ?)')
            .run(1, futureNow, JSON.stringify(statsObj));

        wdb.prepare('INSERT INTO world_meta (key, value) VALUES (?, ?)')
            .run('giranShopDistributionV1', String(futureNow - 60000));
        wdb.prepare('INSERT INTO world_meta (key, value) VALUES (?, ?)')
            .run('clanActionScheduler:v1', JSON.stringify({ claim: { leaseUntil: futureNow + 45000 } }));
        wdb.prepare('INSERT INTO world_meta (key, value) VALUES (?, ?)')
            .run('botMarketCountsMoved', '1');

        wdb.prepare('INSERT INTO clan_alliance_quests (clanId, stateJson) VALUES (?, ?)')
            .run(1, JSON.stringify({ step: 2, lastTick: futureNow - 30000 }));

        // Consecutive minutes + a pre-existing bucket at targetMinute-1 (via an older window row) to verify collision-safe upsert.
        wdb.prepare('INSERT INTO castle_tax_income (minute, castleId, amount) VALUES (?, ?, ?)')
            .run(futureMinute - 1, 1, 1500);
        wdb.prepare('INSERT INTO castle_tax_income (minute, castleId, amount) VALUES (?, ?, ?)')
            .run(futureMinute, 1, 2500);

        const relObj = {
            lastHelpAt: { helped_in_combat: futureNow - 5000 },
            seenAt: futureNow - 10000
        };
        wdb.prepare('INSERT INTO interaction_relations (id, updatedAt, rowJson) VALUES (?, ?, ?)')
            .run(1, futureNow - 5000, JSON.stringify(relObj));

        const siegeObj = {
            startsAt: futureNow + 3600000,
            endsAt: futureNow + 7200000,
            owner: 0
        };
        wdb.prepare('INSERT INTO castle_sieges (castleId, state) VALUES (?, ?)')
            .run(1, JSON.stringify(siegeObj));
        wdb.prepare('INSERT INTO board_trade_meetings (id, terms) VALUES (?, ?)')
            .run(1, JSON.stringify({ parties: [{ hotAt: 0 }, { hotAt: futureNow - 2000 }] }));
        wdb.close();

        const hdb = new DatabaseSync(srcHistory);
        hdb.exec(`
            CREATE TABLE bot_life_events (id INTEGER PRIMARY KEY, createdAt INTEGER, eventType TEXT);
            CREATE TABLE market_trades (id INTEGER PRIMARY KEY, occurredAt INTEGER, price INTEGER);
            CREATE TABLE clan_actions (id INTEGER PRIMARY KEY, updatedAt INTEGER, resultJson TEXT);
            CREATE TABLE economy_flow_hour (
                hour INTEGER NOT NULL,
                operation TEXT NOT NULL,
                store TEXT NOT NULL,
                selfId INTEGER NOT NULL,
                delta INTEGER NOT NULL DEFAULT 0,
                events INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (hour, operation, store, selfId)
            ) WITHOUT ROWID;
            CREATE TABLE pvp_conflict_hour (
                hour INTEGER NOT NULL,
                source TEXT NOT NULL,
                action TEXT NOT NULL,
                outcome TEXT NOT NULL,
                conflicts INTEGER NOT NULL DEFAULT 0,
                kills INTEGER NOT NULL DEFAULT 0,
                pkKills INTEGER NOT NULL DEFAULT 0,
                playerInvolved INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (hour, source, action, outcome)
            ) WITHOUT ROWID;
        `);
        hdb.prepare('INSERT INTO bot_life_events (id, createdAt, eventType) VALUES (?, ?, ?)')
            .run(1, futureNow - 1000, 'hunt');
        hdb.prepare('INSERT INTO market_trades (id, occurredAt, price) VALUES (?, ?, ?)')
            .run(1, futureNow - 2000, 1790004444444); // price inside epoch range -> negative control
        hdb.prepare('INSERT INTO clan_actions (id, updatedAt, resultJson) VALUES (?, ?, ?)')
            .run(1, futureNow - 3000, JSON.stringify({ state: { lastTick: futureNow - 4000 } }));
        hdb.prepare('INSERT INTO economy_flow_hour (hour, operation, store, selfId, delta, events) VALUES (?, ?, ?, ?, ?, ?)')
            .run(futureHour - 1, 'mint', 'npc', 57, 10000, 5);
        hdb.prepare('INSERT INTO economy_flow_hour (hour, operation, store, selfId, delta, events) VALUES (?, ?, ?, ?, ?, ?)')
            .run(futureHour, 'mint', 'npc', 57, 20000, 8);
        hdb.prepare('INSERT INTO pvp_conflict_hour (hour, source, action, outcome, conflicts, kills, pkKills, playerInvolved) VALUES (?, ?, ?, ?, ?, ?, ?, ?)')
            .run(futureHour, 'bot', 'spot', 'win', 3, 2, 0, 0);
        hdb.close();

        const rebaseScript = path.join(REPO_ROOT, 'scripts', 'world-time-rebase.js');

        // 1. Safety negative controls: same-dir --out-dir, symlinked --out-dir, and invalid --target-now / --virtual-now.
        const sameDirRes = spawnSync(process.execPath, [
            '--no-warnings', rebaseScript, '--world', srcWorld, '--out-dir', tmpDir, '--target-now', String(targetNow)
        ], { encoding: 'utf8', timeout: 10000 });
        assert.notEqual(sameDirRes.status, 0, '--out-dir pointing at source directory must fail');
        assert.equal(fs.existsSync(srcWorld), true, 'source world DB must NOT be deleted when --out-dir matches source dir');
        assert.equal(fs.existsSync(srcHistory), true, 'source history DB must NOT be deleted when --out-dir matches source dir');

        const symlinkDir = path.join(tmpDir, 'same-dir-link');
        fs.symlinkSync(tmpDir, symlinkDir);
        const symlinkDirRes = spawnSync(process.execPath, [
            '--no-warnings', rebaseScript, '--world', srcWorld, '--out-dir', symlinkDir, '--target-now', String(targetNow)
        ], { encoding: 'utf8', timeout: 10000 });
        assert.notEqual(symlinkDirRes.status, 0, 'symlinked --out-dir resolving to source directory must fail');
        assert.equal(fs.existsSync(srcWorld), true, 'source world DB must remain intact after symlink guard rejection');

        for (const badArgs of [
            ['--world', srcWorld, '--out-dir', outDir, '--target-now', 'not-a-number'],
            ['--world', srcWorld, '--out-dir', outDir, '--target-now', '12345'],
            ['--world', srcWorld, '--out-dir', outDir, '--virtual-now', 'abc'],
            ['--world', srcWorld, '--out-dir', outDir, '--target-now']
        ]) {
            const badRes = spawnSync(process.execPath, ['--no-warnings', rebaseScript, ...badArgs], { encoding: 'utf8', timeout: 10000 });
            assert.notEqual(badRes.status, 0, `invalid args (${badArgs.join(' ')}) must fail fast`);
        }

        // 2. --dry-run must report planned shifts without mutating source DB.
        const dryStdout = execFileSync(process.execPath, [
            '--no-warnings', rebaseScript, '--world', srcWorld, '--dry-run', '--target-now', String(targetNow)
        ], { encoding: 'utf8', timeout: 15000 });
        const dryReport = JSON.parse(dryStdout);
        assert.equal(dryReport.dryRun, true);
        assert.ok(dryReport.world.scalarCells > 0 && dryReport.world.jsonFields > 0);
        const checkUnchanged = new DatabaseSync(srcWorld, { readOnly: true });
        assert.equal(checkUnchanged.prepare('SELECT updatedAt FROM bot_life_state WHERE characterId = 1').get().updatedAt, futureNow);
        checkUnchanged.close();

        // 3. Full safe-copy --out-dir rebase and exhaustive verification.
        const stdout = execFileSync(process.execPath, [
            '--no-warnings',
            rebaseScript,
            '--world', srcWorld,
            '--out-dir', outDir,
            '--target-now', String(targetNow)
        ], { encoding: 'utf8', timeout: 15000 });
        const report = JSON.parse(stdout);

        assert.equal(report.virtualNow, futureNow, 'detectVirtualNow must ignore lead-ahead lastResolvedAt');
        assert.equal(report.deltaMs, -shiftHoursMs);
        assert.equal(report.verification.ok, true);
        assert.equal(report.verification.residualDriftMs, 0);

        const outWorld = new DatabaseSync(path.join(outDir, 'world.sqlite'), { readOnly: true });
        try {
            const ch1 = outWorld.prepare('SELECT seed, exp, adena, recDay FROM characters WHERE id = 1').get();
            assert.equal(ch1.seed, largeSeed, 'non-time seed column must remain untouched');
            assert.equal(ch1.exp, largeExp, 'non-time exp column must remain untouched');
            assert.equal(ch1.adena, 5000000);
            assert.equal(ch1.recDay, futureDay + deltaDays, 'characters.recDay must shift by deltaDays');

            const ch2 = outWorld.prepare('SELECT recDay FROM characters WHERE id = 2').get();
            assert.equal(ch2.recDay, -1, 'characters.recDay=-1 sentinel must remain untouched');

            const recs = outWorld.prepare('SELECT id, day, createdAt FROM character_recommendations ORDER BY id').all();
            assert.equal(recs.length, 2);
            assert.equal(recs[0].day, futureDay - 1 + deltaDays);
            assert.equal(recs[1].day, futureDay + deltaDays);
            assert.equal(recs[1].createdAt, targetNow - 1000);

            const deathRow = outWorld.prepare('SELECT deathContext, penaltyAppliedAt FROM character_death_experience WHERE characterId = 1').get();
            assert.equal(deathRow.penaltyAppliedAt, targetNow - 120000);
            assert.equal(JSON.parse(deathRow.deathContext).timestamp, targetNow - 120000);

            const life = outWorld.prepare('SELECT updatedAt, lastResolvedAt, nextResolveAt, statsJson FROM bot_life_state WHERE characterId = 1').get();
            assert.equal(life.updatedAt, targetNow);
            assert.equal(life.lastResolvedAt, targetNow + leadAheadMs);
            assert.equal(life.nextResolveAt, targetNow + 15000);
            const parsedStats = JSON.parse(life.statsJson);
            assert.equal(parsedStats.restUntil, targetNow + 30000);
            assert.equal(parsedStats.coldPvp.until, targetNow + 60000);
            assert.equal(parsedStats.clanMembershipVersion, targetNow - 10000);
            assert.equal(parsedStats.clanGoalInvalidationVersion, targetNow - 5000);
            assert.equal(parsedStats.clanLevelSpVersion, 3, 'small counter version must remain untouched');
            assert.equal(parsedStats.generatedIndex, 1790005555555, 'JSON skip key generatedIndex must remain untouched');

            const proj = outWorld.prepare('SELECT updatedAt FROM bot_party_candidate_projection WHERE characterId = 1').get();
            assert.equal(proj.updatedAt, targetNow, 'trigger-derived projection must not be double-shifted');

            const metaDist = outWorld.prepare("SELECT value FROM world_meta WHERE key = 'giranShopDistributionV1'").get();
            assert.equal(metaDist.value, String(targetNow - 60000));
            const metaSched = JSON.parse(outWorld.prepare("SELECT value FROM world_meta WHERE key = 'clanActionScheduler:v1'").get().value);
            assert.equal(metaSched.claim.leaseUntil, targetNow + 45000);
            const metaCount = outWorld.prepare("SELECT value FROM world_meta WHERE key = 'botMarketCountsMoved'").get();
            assert.equal(metaCount.value, '1');

            const allianceQuest = JSON.parse(outWorld.prepare('SELECT stateJson FROM clan_alliance_quests WHERE clanId = 1').get().stateJson);
            assert.equal(allianceQuest.lastTick, targetNow - 30000);

            const taxRows = outWorld.prepare('SELECT minute, castleId, amount FROM castle_tax_income ORDER BY minute').all();
            assert.deepEqual(taxRows.map((r) => ({ minute: r.minute, castleId: r.castleId, amount: r.amount })), [
                { minute: futureMinute - 1 + deltaMinutes, castleId: 1, amount: 1500 },
                { minute: futureMinute + deltaMinutes, castleId: 1, amount: 2500 }
            ]);

            const rel = outWorld.prepare('SELECT updatedAt, rowJson FROM interaction_relations WHERE id = 1').get();
            assert.equal(rel.updatedAt, targetNow - 5000);
            const parsedRel = JSON.parse(rel.rowJson);
            assert.equal(parsedRel.lastHelpAt.helped_in_combat, targetNow - 5000);
            assert.equal(parsedRel.seenAt, targetNow - 10000);

            const siege = JSON.parse(outWorld.prepare('SELECT state FROM castle_sieges WHERE castleId = 1').get().state);
            assert.equal(siege.startsAt, targetNow + 3600000);
            assert.equal(siege.endsAt, targetNow + 7200000);

            const meetingTerms = JSON.parse(outWorld.prepare('SELECT terms FROM board_trade_meetings WHERE id = 1').get().terms);
            assert.equal(meetingTerms.parties[0].hotAt, 0);
            assert.equal(meetingTerms.parties[1].hotAt, targetNow - 2000);
        } finally {
            outWorld.close();
        }

        const outHistory = new DatabaseSync(path.join(outDir, 'world.history.sqlite'), { readOnly: true });
        try {
            const ev = outHistory.prepare('SELECT createdAt FROM bot_life_events WHERE id = 1').get();
            assert.equal(ev.createdAt, targetNow - 1000);
            const tr = outHistory.prepare('SELECT occurredAt, price FROM market_trades WHERE id = 1').get();
            assert.equal(tr.occurredAt, targetNow - 2000);
            assert.equal(tr.price, 1790004444444, 'non-time price column must remain untouched');
            const ca = outHistory.prepare('SELECT updatedAt, resultJson FROM clan_actions WHERE id = 1').get();
            assert.equal(ca.updatedAt, targetNow - 3000);
            assert.equal(JSON.parse(ca.resultJson).state.lastTick, targetNow - 4000);
            const econ = outHistory.prepare('SELECT hour, delta, events FROM economy_flow_hour ORDER BY hour').all();
            assert.deepEqual(econ.map((r) => ({ hour: r.hour, delta: r.delta, events: r.events })), [
                { hour: futureHour - 1 + deltaHours, delta: 10000, events: 5 },
                { hour: futureHour + deltaHours, delta: 20000, events: 8 }
            ]);
            const pvp = outHistory.prepare('SELECT hour, conflicts, kills FROM pvp_conflict_hour').all();
            assert.deepEqual(pvp.map((r) => ({ hour: r.hour, conflicts: r.conflicts, kills: r.kills })), [
                { hour: futureHour + deltaHours, conflicts: 3, kills: 2 }
            ]);
        } finally {
            outHistory.close();
        }

        // 4. --in-place rebase must create backup files and rebase cleanly.
        const inPlaceStdout = execFileSync(process.execPath, [
            '--no-warnings', rebaseScript, '--world', srcWorld, '--in-place', '--target-now', String(targetNow)
        ], { encoding: 'utf8', timeout: 15000 });
        const inPlaceReport = JSON.parse(inPlaceStdout);
        assert.equal(inPlaceReport.verification.ok, true);
        assert.equal(inPlaceReport.verification.residualDriftMs, 0);
        const backups = fs.readdirSync(tmpDir).filter((f) => f.includes('.pre-rebase-') && f.endsWith('.bak'));
        assert.equal(backups.length, 2, 'expected both world and history pre-rebase backups');
    } finally {
        fs.rmSync(tmpDir, { recursive: true, force: true });
    }
}

function testAdaptiveControllerDeduplicationAndHysteresis() {
    const preloadPath = path.join(REPO_ROOT, 'scripts', 'world-timescale-preload.js');
    const stdout = execFileSync(process.execPath, ['-e', `
        const assert = require('node:assert/strict');
        const bridge = globalThis.__L2_REAL_CLOCK;
        assert.equal(typeof bridge.createAdaptiveController, 'function');

        const ctrl = bridge.createAdaptiveController();
        const mkBp = (snap, overrides = {}) => ({
            hasCoordinator: true,
            workerSnapRef: snap,
            mainElu: 0.25,
            workerElu: snap ? (snap.eventLoopUtilization || 0) : 0,
            workerLag: snap ? (snap.eventLoopLagMaxMs || 0) : 0,
            queueHeadOverdue: Boolean(snap?.queueHead?.overdue),
            queueHeadAgeMs: Number(snap?.queueHead?.ageMs || 0),
            inFlight: Number(snap?.inFlight || 0),
            dbPending: 0,
            realPlayers: 0,
            activeSieges: 0,
            ready: true,
            ...overrides
        });

        const s0 = { eventLoopUtilization: 0.45, eventLoopLagMaxMs: 25, inFlight: 4 };
        ctrl.onEngage(1000, mkBp(s0));

        // 1. Stale moderate-lag snapshot must not compound cuts across repeated 500ms ticks.
        const sBlip = { eventLoopUtilization: 0.57, eventLoopLagMaxMs: 139, inFlight: 6 };
        let scale = 10;
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 2000, bp: mkBp(sBlip) });
        assert.equal(scale, 10, 'single moderate lag blip must hold scale');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 2500, bp: mkBp(sBlip) });
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 3000, bp: mkBp(sBlip) });
        assert.equal(scale, 10, 'repeated ticks on same stale blip snapshot must stay held');

        // 1b. Non-vacuous reset check: healthy beat after 1 moderate blip clears consecutiveWorkerPressure,
        // so a later single moderate blip holds again (does not cut).
        const sClear = { eventLoopUtilization: 0.50, eventLoopLagMaxMs: 40, inFlight: 6 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 3100, bp: mkBp(sClear) });
        assert.equal(scale, 11.5, 'healthy beat >=900ms after prior worker step ramps by 1.15x and clears pressure');
        const sBlipAfterClear = { eventLoopUtilization: 0.57, eventLoopLagMaxMs: 140, inFlight: 6 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 4100, bp: mkBp(sBlipAfterClear) });
        assert.equal(scale, 11.5, 'single moderate blip after healthy reset must hold (pressure was cleared)');

        // Positive control: a second FRESH moderate-pressure beat >=900ms later backs off once (0.88x).
        const sBlip2 = { eventLoopUtilization: 0.58, eventLoopLagMaxMs: 145, inFlight: 6 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 5100, bp: mkBp(sBlip2) });
        assert.equal(scale, 10.12, 'second consecutive fresh moderate-pressure beat must cut to 0.88x');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 5600, bp: mkBp(sBlip2) });
        assert.equal(scale, 10.12, 'stale tick after moderate cut must not compound');

        // 1c. Sub-second spot-contest heartbeat coalescing: fresh beats arriving within <900ms
        // must not double-step, and a severe spike within that window is retained when 900ms elapses.
        const sSubFast1 = { eventLoopUtilization: 0.40, eventLoopLagMaxMs: 20, inFlight: 4 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 5700, bp: mkBp(sSubFast1) });
        assert.equal(scale, 10.12, 'fresh beat within <900ms cooldown must coalesce without stepping');
        const sSubSpike = { eventLoopUtilization: 0.90, eventLoopLagMaxMs: 280, inFlight: 28 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 5900, bp: mkBp(sSubSpike) });
        assert.equal(scale, 10.12, 'severe beat inside cooldown is latched until 900ms window opens');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 6000, bp: mkBp(sSubSpike) });
        assert.equal(scale, 8.3, 'latched severe beat fires once (0.82x) at 900ms boundary');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 6500, bp: mkBp(sSubSpike) });
        assert.equal(scale, 8.3, 'stale severe snapshot must not compound cuts before heartbeat stall window');

        // 2. Genuine worker heartbeat stall (>= 4000ms without a new snapshot) backs off once per 2000ms
        // AND resets prior moderate consecutiveWorkerPressure (non-vacuous: prime with 1 moderate blip first).
        const sModBeforeStall = { eventLoopUtilization: 0.58, eventLoopLagMaxMs: 140, inFlight: 6 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 7000, bp: mkBp(sModBeforeStall) });
        assert.equal(scale, 8.3, 'first moderate blip primes pressure and holds scale');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 11000, bp: mkBp(sModBeforeStall) });
        assert.equal(scale, 6.64, 'heartbeat stalled >=4000ms must trigger 0.80x backoff');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 11500, bp: mkBp(sModBeforeStall) });
        assert.equal(scale, 6.64, 'stale backoff must throttle within <2000ms');
        // Positive control for stale throttle expiry at +2000ms:
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 13000, bp: mkBp(sModBeforeStall) });
        assert.equal(scale, 5.31, 'stale backoff must fire again once 2000ms elapsed');
        // Non-vacuous check that stale backoff cleared consecutiveWorkerPressure: 1 fresh moderate blip holds.
        const sModAfterStall = { eventLoopUtilization: 0.58, eventLoopLagMaxMs: 140, inFlight: 6 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 14000, bp: mkBp(sModAfterStall) });
        assert.equal(scale, 5.31, 'single moderate blip after stale backoff must hold (pressure was reset)');

        // 3. Healthy fresh beat ramps up once per >=900ms window (1.15x) with lag=55ms, inFlight=18.
        const sHealthy = { eventLoopUtilization: 0.50, eventLoopLagMaxMs: 55, inFlight: 18 };
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 15000, bp: mkBp(sHealthy) });
        assert.equal(scale, 6.11, 'healthy fresh beat must ramp up by 1.15x');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 15500, bp: mkBp(sHealthy) });
        assert.equal(scale, 6.11, 'stale healthy beat must not double-ramp');

        // 4. Main-thread overload cuts immediately (throttled to 1000ms) + positive control at +1000ms.
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 16000, bp: mkBp(sHealthy, { mainElu: 0.80 }) });
        assert.equal(scale, 5.19, 'main-thread overload must back off immediately by 0.85x');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 16500, bp: mkBp(sHealthy, { mainElu: 0.80 }) });
        assert.equal(scale, 5.19, 'main-thread backoff must throttle within <1000ms');
        scale = ctrl.step({ cur: scale, effectiveMin: 1, effectiveMax: 50, realNow: 17000, bp: mkBp(sHealthy, { mainElu: 0.80 }) });
        assert.equal(scale, 4.41, 'main-thread backoff must fire again once 1000ms elapsed');

        // 5. Active siege effectiveMax clamp applies immediately.
        const sSiege = { eventLoopUtilization: 0.40, eventLoopLagMaxMs: 20, inFlight: 4 };
        scale = ctrl.step({ cur: 4.03, effectiveMin: 1, effectiveMax: 4, realNow: 17500, bp: mkBp(sSiege, { activeSieges: 1 }) });
        assert.equal(scale, 4, 'effectiveMax clamp must drop 4.03 -> 4 immediately during active sieges');

        // 6. cur < effectiveMin during overload must never jump UP to effectiveMin and never drop < 1.
        const sMinOver = { eventLoopUtilization: 0.90, eventLoopLagMaxMs: 280, inFlight: 28 };
        scale = ctrl.step({ cur: 1.5, effectiveMin: 3, effectiveMax: 50, realNow: 18500, bp: mkBp(sMinOver) });
        assert.ok(scale >= 1 && scale <= 1.5, 'overload while cur < effectiveMin must stay in [1, cur]');
        const sMinOver2 = { eventLoopUtilization: 0.90, eventLoopLagMaxMs: 280, inFlight: 28 };
        scale = ctrl.step({ cur: 1, effectiveMin: 3, effectiveMax: 50, realNow: 19500, bp: mkBp(sMinOver2) });
        assert.equal(scale, 1, 'overload at cur=1 with effectiveMin>1 must clamp at 1, never <1');

        // 7. No-coordinator mode ramps on mainElu alone, and late coordinator appearance gets a fresh 4s grace.
        const ctrlNoCoord = bridge.createAdaptiveController();
        ctrlNoCoord.onEngage(1000, { hasCoordinator: false, workerSnapRef: null });
        let ncScale = ctrlNoCoord.step({ cur: 4, effectiveMin: 1, effectiveMax: 50, realNow: 2000, bp: mkBp(null, { hasCoordinator: false, mainElu: 0.20 }) });
        assert.equal(ncScale, 4.6, 'no-coordinator mode must ramp by 1.15x on healthy mainElu');
        // Coordinator appears at realNow=8000 (>4000ms after engage) with empty snapshot: must NOT fire immediate stale cut.
        ncScale = ctrlNoCoord.step({ cur: ncScale, effectiveMin: 1, effectiveMax: 50, realNow: 8000, bp: mkBp(null, { hasCoordinator: true, mainElu: 0.20 }) });
        assert.equal(ncScale, 4.6, 'late coordinator load with null snapshot must get fresh 4s grace before stale backoff');
        ctrlNoCoord.onRealPlayers(9000, mkBp(null, { hasCoordinator: true }));
        // 12500 - 8000 = 4500ms (>= 4000ms would cut without refresh), while 12500 - 9000 = 3500ms (< 4000ms) holds 4.6.
        ncScale = ctrlNoCoord.step({ cur: 4.6, effectiveMin: 1, effectiveMax: 50, realNow: 12500, bp: mkBp(null, { hasCoordinator: true }) });
        assert.equal(ncScale, 4.6, 'onRealPlayers must refresh heartbeat grace timer past original 4s window');
        // Positive control: once 4000ms elapses after onRealPlayers (13000 - 9000 = 4000ms), stale backoff fires.
        ncScale = ctrlNoCoord.step({ cur: ncScale, effectiveMin: 1, effectiveMax: 50, realNow: 13000, bp: mkBp(null, { hasCoordinator: true }) });
        assert.equal(ncScale, 3.68, 'positive control: stale backoff must fire 4000ms after onRealPlayers grace refresh');

        process.stdout.write(JSON.stringify({ ok: true }));
    `], {
        env: {
            ...process.env,
            NODE_OPTIONS: `--require "${preloadPath}"`,
            L2DEV_TIMESCALE: '8',
            L2DEV_TIMESCALE_MODE: 'adaptive',
            L2DEV_TIMESCALE_BOOT_GRACE_MS: '60000'
        },
        encoding: 'utf8',
        timeout: 10000
    });
    const out = JSON.parse(stdout.trim().split(/\r?\n/).pop());
    assert.equal(out.ok, true);

    // Tick-driven real 500ms pacemaker integration test (zero fixed-window timing races):
    // verifies inspectBackpressure() ignores snapshots_loaded payloads lacking ELU/lag,
    // ramps on healthy telemetry, clamps 4.03 -> 4.00 past the 0.05 deadband on active siege,
    // and holds 8x across >=3 pacemaker ticks (>900ms) on a single stale moderate-lag snapshot.
    const intStdout = execFileSync(process.execPath, ['-e', `
        const bridge = globalThis.__L2_REAL_CLOCK;
        const coord = {
            ready: true,
            snapshotsLoaded: true,
            lastWorkerSnapshot: {}
        };
        let siegeActive = false;
        let phase = 0;
        let blipTicks = 0;
        let phaseScheduled = false;
        const timeline = {};

        function afterTick() {
            phaseScheduled = false;
            if (!bridge.getState().active) return;
            if (phase === 0) {
                // Engaged at 4x; now inject a post-engage snapshots_loaded payload (simulating worker restart).
                coord.lastWorkerSnapshot = { phase: 'snapshots_loaded', inFlight: 0, states: 100 };
                phase = 1;
                return;
            }
            if (phase === 1) {
                timeline.afterNonTelemetryScale = bridge.currentScale();
                // Positive control: real healthy telemetry must ramp 4 -> 4.6.
                coord.lastWorkerSnapshot = { eventLoopUtilization: 0.30, eventLoopLagMaxMs: 10, inFlight: 4 };
                phase = 2;
                return;
            }
            if (phase === 2) {
                timeline.afterHealthyTelemetryScale = bridge.currentScale();
                // Set scale to 4.03 (within 0.03 of hotScaleCap=4) and activate siege.
                bridge.setScale(4.03);
                siegeActive = true;
                phase = 3;
                return;
            }
            if (phase === 3) {
                timeline.afterSiegeClampScale = bridge.currentScale();
                siegeActive = false;
                // Feed a single moderate-lag telemetry snapshot and hold across >=3 ticks (>900ms window + stale ticks).
                bridge.setScale(8);
                coord.lastWorkerSnapshot = { eventLoopUtilization: 0.55, eventLoopLagMaxMs: 140, inFlight: 4 };
                phase = 4;
                blipTicks = 0;
                return;
            }
            if (phase === 4) {
                blipTicks += 1;
                if (blipTicks >= 3) {
                    timeline.afterStaleBlipScale = bridge.currentScale();
                    timeline.blipTicks = blipTicks;
                    process.stdout.write(JSON.stringify(timeline));
                    process.exit(0);
                }
            }
        }

        globalThis.invoke = (name) => {
            if (name === 'GameServer/Bot/Population/ColdSimulationCoordinator') {
                if (bridge.getState().active && !phaseScheduled) {
                    phaseScheduled = true;
                    bridge.setTimeout(afterTick, 0);
                }
                return coord;
            }
            if (name === 'Database') return { pending: () => 0 };
            if (name === 'GameServer/Bot/Population/PopulationService') return { playerActivityProfile: () => ({ realPlayers: 0 }) };
            if (name === 'GameServer/Siege/Runtime') return { enabled: () => true, active: (id) => siegeActive && id === 1, battlefield: () => null };
            return null;
        };

        bridge.setTimeout(() => {
            console.error('Pacemaker integration test timed out at phase', phase, timeline);
            process.exit(1);
        }, 12000);
    `], {
        env: {
            ...process.env,
            NODE_OPTIONS: `--require "${preloadPath}"`,
            L2DEV_TIMESCALE: '4',
            L2DEV_TIMESCALE_MODE: 'adaptive',
            L2DEV_TIMESCALE_MAX: '50',
            L2DEV_TIMESCALE_HOT_CAP: '4',
            L2DEV_TIMESCALE_BOOT_GRACE_MS: '100'
        },
        encoding: 'utf8',
        timeout: 15000
    });
    const intOut = JSON.parse(intStdout.trim().split(/\r?\n/).pop());
    assert.equal(intOut.afterNonTelemetryScale, 4,
        `post-engage snapshots_loaded without ELU/lag must not ramp scale up, got ${intOut.afterNonTelemetryScale}`);
    assert.equal(intOut.afterHealthyTelemetryScale, 4.6,
        `positive control: real healthy telemetry snapshot must ramp 4 -> 4.6, got ${intOut.afterHealthyTelemetryScale}`);
    assert.equal(intOut.afterSiegeClampScale, 4,
        `siege hotScaleCap must clamp 4.03 -> 4 bypassing 0.05 deadband, got ${intOut.afterSiegeClampScale}`);
    assert.equal(intOut.afterStaleBlipScale, 8,
        `single stale moderate-lag snapshot across multiple 500ms pacemaker ticks must hold 8x, got ${intOut.afterStaleBlipScale}`);
    assert.ok(intOut.blipTicks >= 3, 'integration test must observe >= 3 post-blip pacemaker ticks');
}

async function run() {
    await testRealClockPassThroughAndHook();
    await testRealClockWorkerSandbox();
    testPreloadSharedArrayBufferAndReArming();
    await testPreloadReadinessGateAndSignalNonSwallowing();
    testAdaptiveControllerDeduplicationAndHysteresis();
    testWorldTimeRebase();
    console.log('test_world_timescale: PASS');
}

run().catch((err) => {
    console.error(err);
    process.exit(1);
});
