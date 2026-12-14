'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { spawn } = require('node:child_process');
const { DatabaseSync } = require('node:sqlite');

const ROOT = path.resolve(__dirname, '..');

function runChildCrash(mode, dbPath) {
    return new Promise((resolve, reject) => {
        const child = spawn(process.execPath, [__filename, `--child=${mode}`, dbPath], {
            cwd: ROOT,
            env: {
                ...process.env,
                L2NODE_CONFIG_FILE: 'config/default.ini',
                L2NODE_SHARED_CONFIG_FILE: ''
            },
            stdio: ['ignore', 'pipe', 'pipe']
        });
        let stdout = '';
        let stderr = '';
        let killed = false;
        let timedOut = false;
        const timer = setTimeout(() => {
            timedOut = true;
            try { process.kill(child.pid, 'SIGKILL'); } catch (_) { /* already exited */ }
        }, 15000);
        child.stdout.on('data', (chunk) => {
            stdout += chunk.toString('utf8');
            if (!killed && stdout.includes('READY_FOR_SIGKILL')) {
                killed = true;
                process.kill(child.pid, 'SIGKILL');
            }
        });
        child.stderr.on('data', (chunk) => {
            stderr += chunk.toString('utf8');
        });
        child.on('error', (err) => {
            clearTimeout(timer);
            reject(err);
        });
        child.on('exit', (code, signal) => {
            clearTimeout(timer);
            if (timedOut) {
                reject(new Error(`child ${mode} timed out before READY_FOR_SIGKILL: ${stderr}`));
                return;
            }
            resolve({ code, signal, killed, stdout, stderr });
        });
    });
}

function assertKilled(result, label) {
    assert.equal(result.killed, true, `${label} did not reach READY_FOR_SIGKILL: ${result.stderr}`);
    if (process.platform === 'win32') {
        assert.notEqual(result.code, 0, `${label} must exit non-zero on termination`);
    } else {
        assert.equal(result.signal, 'SIGKILL', `${label} must terminate with SIGKILL`);
    }
}

function initDatabaseAsync(Database) {
    return new Promise((resolve, reject) => {
        let settled = false;
        const timer = setTimeout(() => {
            if (!settled) {
                settled = true;
                reject(new Error('Database.init timed out'));
            }
        }, 15000);
        Database.init(() => {
            if (!settled) {
                settled = true;
                clearTimeout(timer);
                resolve();
            }
        });
    });
}

async function seedTwoCharacters(dbPath) {
    require('../src/Global');
    options.default.Database.path = dbPath;
    options.default.Database.historyPath = `${dbPath}.history.sqlite`;
    const Database = invoke('Database');
    await initDatabaseAsync(Database);
    await Database.execute(['INSERT INTO accounts (username, password) VALUES (?, ?)', ['headless_1', 'pw']]);
    await Database.execute([
        `INSERT INTO characters (id, username, name, classId, race, level, hp, maxHp, mp, maxMp, exp, sp, sex, face, hair, hairColor, locX, locY, locZ, head, pvp, pk, karma)
         VALUES (1, 'headless_1', 'headless_char1', 0, 0, 10, 100, 200, 50, 100, 1000, 50, 0, 0, 0, 0, 10, 20, -3000, 0, 0, 0, 0)`
    ]);
    await Database.execute([
        `INSERT INTO characters (id, username, name, classId, race, level, hp, maxHp, mp, maxMp, exp, sp, sex, face, hair, hairColor, locX, locY, locZ, head, pvp, pk, karma)
         VALUES (2, 'headless_1', 'headless_char2', 10, 0, 12, 120, 220, 60, 120, 2000, 80, 0, 0, 0, 0, 30, 40, -3100, 0, 0, 0, 0)`
    ]);
    await Database.execute([
        `INSERT INTO items (id, characterId, selfId, name, amount, equipped, slot, enchant)
         VALUES (101, 1, 1835, 'Soulshot: No Grade', 1000, 0, 0, 0)`
    ]);
    await Database.execute([
        `INSERT INTO items (id, characterId, selfId, name, amount, equipped, slot, enchant)
         VALUES (102, 1, 1060, 'Lesser Healing Potion', 5, 0, 0, 0)`
    ]);
    await Database.close();
}

async function runChildMode(mode, dbPath) {
    require('../src/Global');
    options.default.Database.path = dbPath;
    options.default.Database.historyPath = `${dbPath}.history.sqlite`;
    const Database = invoke('Database');
    const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
    await initDatabaseAsync(Database);

    if (mode === 'sigkill-basic') {
        CharacterWriteQueue.experience(1, 25, 987654321, 45678);
        CharacterWriteQueue.location(1, { locX: 83400.7, locY: 147943, locZ: -3404, head: 12345 });
        CharacterWriteQueue.vitals(1, 777.5, 900.25, 333.5, 450.75);
        CharacterWriteQueue.karma(1, 7, 2, 480);
        CharacterWriteQueue.itemAmount(1, 101, 777);
        CharacterWriteQueue.itemAmount(1, 102, 0);
        CharacterWriteQueue.experience(2, 33, 555000, 9900);
        const seq = CharacterWriteQueue.commitWal(true);
        assert.ok(seq >= 1, `expected WAL seq >= 1, got ${seq}`);
        process.stdout.write('READY_FOR_SIGKILL\n');
        await new Promise(() => {});
    }

    if (mode === 'sigkill-watermark-no-dupe') {
        CharacterWriteQueue.itemAmount(1, 101, 500);
        CharacterWriteQueue.experience(2, 30, 50000, 1200);
        const seq1 = CharacterWriteQueue.commitWal(true);
        assert.ok(seq1 >= 1);

        await CharacterWriteQueue.flushCharacter(1);
        await Database.execute(['UPDATE items SET amount = 120 WHERE id = 101 AND characterId = 1']);

        CharacterWriteQueue.vitals(1, 888.5, 1000, 444.5, 500);
        const seq2 = CharacterWriteQueue.commitWal(true);
        assert.ok(seq2 > seq1);

        process.stdout.write('READY_FOR_SIGKILL\n');
        await new Promise(() => {});
    }

    throw new Error(`unknown child mode: ${mode}`);
}

function readRawSqlite(dbPath) {
    const db = new DatabaseSync(dbPath, { readOnly: true });
    try {
        const c1 = db.prepare('SELECT level, exp, sp, hp, maxHp, mp, maxMp, locX, locY, locZ, head, pvp, pk, karma FROM characters WHERE id = 1').get();
        const c2 = db.prepare('SELECT level, exp, sp FROM characters WHERE id = 2').get();
        const items = db.prepare('SELECT id, amount FROM items WHERE characterId = 1 ORDER BY id').all();
        const walSeq = Number(db.prepare("SELECT value FROM world_meta WHERE key = 'persistWalSeq'").get()?.value || 0);
        const token = db.prepare("SELECT value FROM world_meta WHERE key = 'persistWorldToken'").get()?.value || '';
        const charWms = db.prepare("SELECT key, value FROM world_meta WHERE key >= 'persistCharSeq:' AND key < 'persistCharSeq;'").all();
        return { c1, c2, items, walSeq, token, charWms };
    } finally {
        db.close();
    }
}

function hotWalFiles(persistDir) {
    if (!fs.existsSync(persistDir)) return [];
    return fs.readdirSync(persistDir).filter((name) => /^hot_wal_\d+\.log$/.test(name)).sort();
}

function latestHotWalFile(persistDir) {
    const files = hotWalFiles(persistDir);
    assert.ok(files.length > 0, `expected hot_wal_*.log in ${persistDir}`);
    return path.join(persistDir, files[files.length - 1]);
}

async function runParentSuite() {
    const tmpBase = path.join(ROOT, 'tmp');
    fs.mkdirSync(tmpBase, { recursive: true });
    const runDir = fs.mkdtempSync(path.join(tmpBase, 'hot-wal-sigkill-'));
    try {
        // 1. Real NVMe SIGKILL + appended torn WAL tail recovery (with positive control).
        const db1 = path.join(runDir, 'world1.sqlite');
        await seedTwoCharacters(db1);
        const crash1 = await runChildCrash('sigkill-basic', db1);
        assertKilled(crash1, 'child1');

        const before1 = readRawSqlite(db1);
        assert.equal(before1.c1.level, 10, 'positive control: SQLite must not have unprojected level yet');
        assert.equal(before1.items.find((r) => r.id === 101).amount, 1000, 'positive control: SQLite item must still be 1000');
        assert.equal(before1.items.find((r) => r.id === 102).amount, 5, 'positive control: deleted item must still exist in SQLite');

        const persistDir1 = `${db1}.persist`;
        fs.appendFileSync(latestHotWalFile(persistDir1), Buffer.from('HWAL\x01\x00\x00\x00\xff\x00\x00\x00TORN!'));

        require('../src/Global');
        const Database = invoke('Database');
        const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
        const PersistNative = require('../src/PersistNative');
        const DatabaseRestore = require('../src/DatabaseRestore');

        const inspectBefore = PersistNative.recoverHotWal(persistDir1, before1.token, before1.walSeq, [], true);
        assert.equal(inspectBefore.tornTailsTrimmed, 1, 'read-only inspect must detect torn tail');
        assert.equal(inspectBefore.deltas.length, 2, 'read-only inspect must see 2 unprojected characters');

        options.default.Database.path = db1;
        options.default.Database.historyPath = `${db1}.history.sqlite`;
        await initDatabaseAsync(Database);
        await Database.close();

        const after1 = readRawSqlite(db1);
        assert.equal(after1.c1.level, 25);
        assert.equal(after1.c1.exp, 987654321);
        assert.equal(after1.c1.sp, 45678);
        assert.equal(after1.c1.hp, 777.5);
        assert.equal(after1.c1.maxHp, 900.25);
        assert.equal(after1.c1.mp, 333.5);
        assert.equal(after1.c1.maxMp, 450.75);
        assert.equal(after1.c1.locX, 83400, 'fractional coordinate must truncate cleanly without dropping snapshot');
        assert.equal(after1.c1.locY, 147943);
        assert.equal(after1.c1.locZ, -3404);
        assert.equal(after1.c1.head, 12345);
        assert.equal(after1.c1.pvp, 7);
        assert.equal(after1.c1.pk, 2);
        assert.equal(after1.c1.karma, 480);
        assert.equal(after1.c2.level, 33);
        assert.equal(after1.c2.exp, 555000);
        assert.equal(after1.c2.sp, 9900);
        assert.deepEqual(after1.items.map((r) => ({ id: r.id, amount: r.amount })), [{ id: 101, amount: 777 }],
            'item 101 must recover to 777 and item 102 (amount=0) must be deleted');
        assert.ok(after1.walSeq >= 1, 'global persistWalSeq must advance on startup recovery');
        assert.equal(hotWalFiles(persistDir1).length, 0, 'clean close must compact projected WAL segments');

        const inspectAfter = PersistNative.recoverHotWal(persistDir1, after1.token, after1.walSeq, [], true);
        assert.equal(inspectAfter.tornTailsTrimmed, 0);
        assert.equal(inspectAfter.deltas.length, 0, 'second restart must be idempotent (0 ops to replay)');

        // 2. Per-character watermark no-dupe proof under real SIGKILL.
        const db2 = path.join(runDir, 'world2.sqlite');
        await seedTwoCharacters(db2);
        const crash2 = await runChildCrash('sigkill-watermark-no-dupe', db2);
        assertKilled(crash2, 'child2');

        const before2 = readRawSqlite(db2);
        assert.equal(before2.items.find((r) => r.id === 101).amount, 120);
        assert.equal(before2.c1.hp, 100);
        assert.equal(before2.c2.level, 12);

        options.default.Database.path = db2;
        options.default.Database.historyPath = `${db2}.history.sqlite`;
        await initDatabaseAsync(Database);
        await Database.close();

        const after2 = readRawSqlite(db2);
        assert.equal(after2.items.find((r) => r.id === 101).amount, 120,
            'per-character watermark must prevent replaying seq1 item=500 over committed shop spend 120');
        assert.equal(after2.c1.hp, 888.5, 'char 1 seq2 vitals AFTER watermark must still recover');
        assert.equal(after2.c2.level, 30);
        assert.equal(after2.c2.exp, 50000);

        // 3. Generation fencing: swapping world.sqlite with a different world token must NOT replay stale WAL!
        const db3 = path.join(runDir, 'world3.sqlite');
        await seedTwoCharacters(db3);
        const crash3 = await runChildCrash('sigkill-basic', db3);
        assertKilled(crash3, 'child3');
        const freshReplacement = path.join(runDir, 'fresh-replacement.sqlite');
        await seedTwoCharacters(freshReplacement);
        for (const s of ['', '-wal', '-shm']) fs.rmSync(db3 + s, { force: true });
        fs.copyFileSync(freshReplacement, db3);

        options.default.Database.path = db3;
        options.default.Database.historyPath = `${db3}.history.sqlite`;
        await initDatabaseAsync(Database);
        await Database.close();

        const after3 = readRawSqlite(db3);
        assert.equal(after3.c1.level, 10, 'world_token mismatch must refuse replaying stale WAL onto restored DB');
        assert.equal(after3.items.find((r) => r.id === 101).amount, 1000);

        // 4. Clean close drains both in-flight + pending writes, handles single valueFault
        // without dropping healthy characters, advances persistWalSeq, and compacts WAL segments.
        options.default.Database.path = db3;
        options.default.Database.historyPath = `${db3}.history.sqlite`;
        await initDatabaseAsync(Database);
        CharacterWriteQueue.karma(1, 9, 3, 999);
        const seqClean = CharacterWriteQueue.commitWal(true);
        assert.ok(seqClean >= 1);
        await Database.close();

        const afterClean = readRawSqlite(db3);
        assert.equal(afterClean.c1.pvp, 9);
        assert.equal(afterClean.c1.pk, 3);
        assert.equal(afterClean.c1.karma, 999);
        assert.ok(afterClean.walSeq >= seqClean, 'clean close must advance global persistWalSeq');
        assert.equal(hotWalFiles(`${db3}.persist`).length, 0, 'clean close must delete compacted WAL segments');
        assert.equal(CharacterWriteQueue.walStatus().attached, false);
        assert.equal(CharacterWriteQueue.walStatus().pending, 0);
        assert.equal(CharacterWriteQueue.walStatus().inFlight, 0);

        // 5. Partial valueFault on close-drain must NOT drop healthy character writes, AND
        // invalid itemAmount (NaN / null / undefined / 1.5) must NEVER silently delete the stack!
        options.default.Database.path = db3;
        options.default.Database.historyPath = `${db3}.history.sqlite`;
        await initDatabaseAsync(Database);
        for (const badAmount of [Number.NaN, null, undefined, 1.5]) {
            CharacterWriteQueue.itemAmount(1, 101, badAmount);
            await assert.rejects(CharacterWriteQueue.flushCharacter(1), /NOT NULL|constraint/i,
                `invalid itemAmount=${String(badAmount)} must trigger SQLite constraint instead of deleting stack`);
            const row = (await Database.fetchItems(1)).find((item) => item.id === 101);
            assert.equal(row?.amount, 1000, `item 101 must survive bad itemAmount=${String(badAmount)}`);
        }
        // Queue a good write on char 2 alongside a bad write on char 1, then close().
        CharacterWriteQueue.experience(2, 44, 777000, 12345);
        CharacterWriteQueue.vitals(1, null, 200, 50, 100);
        await Database.close();
        const afterPartialClose = readRawSqlite(db3);
        assert.equal(afterPartialClose.c2.level, 44, 'healthy char 2 must still commit when char 1 hits valueFault on close');
        assert.equal(afterPartialClose.c2.exp, 777000);
        assert.equal(CharacterWriteQueue.pendingCount(), 0, 'close must leave zero leftover pending state for next DB');

        // 6. Emptied snapshot (0 fields / 0 items) must NEVER advance persistCharSeq watermark!
        options.default.Database.path = db3;
        options.default.Database.historyPath = `${db3}.history.sqlite`;
        await initDatabaseAsync(Database);
        const beforeEmpty = readRawSqlite(db3);
        await Database.applyBufferedCharacterState(1, { character: {}, items: {} }, { walSeq: beforeEmpty.walSeq + 99 });
        await Database.close();
        const afterEmpty = readRawSqlite(db3);
        assert.equal(afterEmpty.charWms.length, 0, 'empty state must not write a bogus persistCharSeq watermark');

        // 7. DatabaseRestore.install must remove stale .persist directory cleanly.
        const db4 = path.join(runDir, 'world4.sqlite');
        await seedTwoCharacters(db4);
        const crash4 = await runChildCrash('sigkill-basic', db4);
        assertKilled(crash4, 'child4');
        assert.ok(fs.existsSync(`${db4}.persist`), 'positive control: .persist dir exists before restore');
        const opId = randomUUID();
        const restoreSrc = path.join(runDir, 'restore-source.sqlite');
        await seedTwoCharacters(restoreSrc);
        fs.copyFileSync(restoreSrc, DatabaseRestore.files(db4, opId).next);
        DatabaseRestore.install(db4, `${db4}.history.sqlite`, opId, false);
        assert.equal(fs.existsSync(`${db4}.persist`), false, 'DatabaseRestore.install must remove stale .persist dir');

        console.log('test_hot_character_wal_recovery: PASS (SIGKILL + torn-tail + watermark + token fence + invalid itemAmount + close drain + restore cleanup)');
    } finally {
        fs.rmSync(runDir, { recursive: true, force: true });
    }
}

const childArg = process.argv.find((arg) => arg.startsWith('--child='));
if (childArg) {
    const mode = childArg.slice('--child='.length);
    const dbPath = process.argv[process.argv.indexOf(childArg) + 1];
    runChildMode(mode, dbPath).catch((err) => {
        console.error(err);
        process.exit(1);
    });
} else {
    runParentSuite().catch((err) => {
        console.error(err);
        process.exit(1);
    });
}
