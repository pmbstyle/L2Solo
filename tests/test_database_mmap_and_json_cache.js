'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { DatabaseSync } = require('node:sqlite');
require('./helpers/databaseIsolation');
const isolated = require('./helpers/isolatedSocialDatabase')('database-mmap-json');
require('../src/Global');
isolated.assertConfigured(options.default);

const Database = invoke('Database');
const BotLifeState = invoke('GameServer/Bot/Population/BotLifeState');
const History = invoke('HistoryDatabase');
const Protocol = invoke('GameServer/Bot/Population/ColdSimulationProtocol');
const NativeWriteCheckpoint = invoke('GameServer/Bot/Population/NativeWriteCheckpoint');
const BotLifeJsonCache = require('../src/DatabaseBotLifeJsonCache');

function readRowFresh(characterId) {
    const raw = new DatabaseSync(isolated.world, { readOnly: true, timeout: 5000 });
    try {
        return raw.prepare('SELECT * FROM bot_life_state WHERE characterId = ?').get(characterId);
    } finally {
        raw.close();
    }
}

async function createBotCharacter(accountName, charName) {
    await Database.createAccount(accountName, 'fixture');
    const created = await Database.createCharacter(accountName, {
        name: charName, race: 0, classId: 0, maxHp: 500, maxMp: 300,
        sex: 0, face: 0, hair: 0, hairColor: 0, locX: 83000, locY: 148000, locZ: -3400
    });
    return Number(created.insertId);
}

function makeColdPatch(base, overrides = {}) {
    return {
        level: 25,
        exp: 10000,
        sp: 500,
        adena: 2000,
        homeRegion: 'gludio',
        currentRegion: 'gludio',
        spotId: 'spot_gludio_1',
        activity: 'hunting',
        phase: 'cold',
        activityStartedAt: 1000,
        nextResolveAt: 2000,
        lastResolvedAt: 1000,
        lastHotAt: null,
        locX: 83000,
        locY: 148000,
        locZ: -3400,
        hp: 450,
        maxHp: 500,
        mp: 250,
        maxMp: 300,
        targetLevelBand: '20-29',
        deathCount: 0,
        partyId: null,
        inventorySummary: base.inventorySummary,
        statsJson: base.statsJson,
        mindJson: base.mindJson,
        updatedAt: 2000,
        ...overrides
    };
}

function testUnitCacheIsolationAndMemoryDb() {
    const dbA = new DatabaseSync(':memory:');
    const dbB = new DatabaseSync(':memory:');
    try {
        for (const db of [dbA, dbB]) {
            db.exec(`
                PRAGMA foreign_keys = ON;
                CREATE TABLE characters (id INTEGER PRIMARY KEY);
                CREATE TABLE bot_life_state (
                    characterId INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
                    statsJson TEXT,
                    mindJson TEXT,
                    inventorySummary TEXT
                );
                CREATE TABLE character_hennas (
                    characterId INTEGER NOT NULL,
                    slot INTEGER NOT NULL,
                    symbolId INTEGER NOT NULL
                );
            `);
            BotLifeJsonCache.attach(db);
        }
        dbA.prepare('INSERT INTO characters VALUES (1), (2), (3), (4)').run();
        dbA.prepare('INSERT INTO bot_life_state VALUES (1, ?, ?, ?)').run('{"v":1}', '{"m":1}', '{"57":{"amount":10}}');
        BotLifeJsonCache.recordColdCommit(dbA, 1, {
            coldStatsInput: '{"v":1}',
            mindJson: '{"m":1}',
            inventorySummary: '{"57":{"amount":10}}'
        });
        assert.equal(BotLifeJsonCache.size(dbA), 1);
        assert.equal(BotLifeJsonCache.size(dbB), 0, 'cache state must be isolated per connection');
        assert.equal(BotLifeJsonCache.get(dbB, 1), null);

        // Rolled-back transaction must NOT commit staged entries and must evict touched row.
        dbA.exec('BEGIN IMMEDIATE');
        BotLifeJsonCache.beginTransaction(dbA);
        dbA.prepare('UPDATE bot_life_state SET statsJson = ? WHERE characterId = 1').run('{"v":2}');
        BotLifeJsonCache.recordColdCommit(dbA, 1, { coldStatsInput: '{"v":2}' });
        assert.equal(BotLifeJsonCache.get(dbA, 1).coldStatsInput, '{"v":2}');
        dbA.exec('ROLLBACK');
        BotLifeJsonCache.rollbackTransaction(dbA);
        assert.equal(BotLifeJsonCache.get(dbA, 1), null, 'rollback must discard staged state and evict touched row');

        // Re-populate and verify saveStatsInput deduplication + column-level invalidation on direct UPDATE.
        BotLifeJsonCache.recordSave(dbA, 1, {
            statsJson: '{"v":1}',
            saveStatsInput: '{"v":1}',
            mindJson: '{"m":1}',
            inventorySummary: '{"57":{"amount":10}}',
            hennaSynced: true
        });
        assert.equal(BotLifeJsonCache.get(dbA, 1).saveStatsInput, null,
            'identical saveStatsInput must not retain a duplicate statsJson string');
        BotLifeJsonCache.recordSave(dbA, 1, {
            statsJson: '{"v":1,"hennas":[null,null,null]}',
            saveStatsInput: '{"v":1}',
            mindJson: '{"m":1}',
            inventorySummary: '{"57":{"amount":10}}',
            hennaSynced: true
        });
        assert.equal(BotLifeJsonCache.get(dbA, 1).saveStatsInput, '{"v":1}',
            'distinct saveStatsInput must be retained for unpatched input hits');
        dbA.prepare('UPDATE bot_life_state SET mindJson = ? WHERE characterId = 1').run('{"m":2}');
        const afterMind = BotLifeJsonCache.get(dbA, 1);
        assert.equal(afterMind.mindJson, null, 'updating mindJson invalidates mindJson');
        assert.equal(afterMind.statsJson, '{"v":1,"hennas":[null,null,null]}', 'updating mindJson keeps statsJson cached');
        assert.equal(afterMind.inventorySummary, '{"57":{"amount":10}}', 'updating mindJson keeps inventorySummary cached');

        // Henna table mutation clears hennaSynced only.
        dbA.prepare('INSERT INTO character_hennas VALUES (1, 1, 101)').run();
        assert.equal(BotLifeJsonCache.get(dbA, 1).hennaSynced, false, 'henna insert must invalidate hennaSynced');

        // UPDATE OF characterId must evict old characterId (and any entry for new characterId).
        dbA.prepare('UPDATE bot_life_state SET characterId = 3 WHERE characterId = 1').run();
        assert.equal(BotLifeJsonCache.get(dbA, 1), null, 'PK rename must evict old characterId');
        assert.equal(BotLifeJsonCache.get(dbA, 3), null, 'PK rename must not leave stale entry under new characterId');
        assert.equal(BotLifeJsonCache.size(dbA), 0);

        // DELETE removes entry completely.
        BotLifeJsonCache.recordColdCommit(dbA, 3, { coldStatsInput: '{"v":1}', mindJson: '{"m":2}', inventorySummary: '{"57":{"amount":10}}' });
        assert.notEqual(BotLifeJsonCache.get(dbA, 3), null);
        dbA.prepare('DELETE FROM bot_life_state WHERE characterId = 3').run();
        assert.equal(BotLifeJsonCache.get(dbA, 3), null, 'DELETE must remove cached row');
        assert.equal(BotLifeJsonCache.size(dbA), 0);

        // ON DELETE CASCADE from characters must explicitly evict the bot_life_state cache entry.
        dbA.prepare('INSERT INTO bot_life_state VALUES (4, ?, ?, ?)').run('{"c":1}', '{}', '{}');
        BotLifeJsonCache.recordColdCommit(dbA, 4, { coldStatsInput: '{"c":1}', mindJson: '{}', inventorySummary: '{}' });
        assert.notEqual(BotLifeJsonCache.get(dbA, 4), null);
        dbA.prepare('DELETE FROM characters WHERE id = 4').run();
        assert.equal(BotLifeJsonCache.get(dbA, 4), null, 'ON DELETE CASCADE must evict cached row');
        assert.equal(BotLifeJsonCache.size(dbA), 0);

        // Untracked manual transaction must bypass cache reads and evict on write.
        dbA.prepare('INSERT INTO bot_life_state VALUES (2, ?, ?, ?)').run('{"a":1}', '{}', '{}');
        BotLifeJsonCache.recordColdCommit(dbA, 2, { coldStatsInput: '{"a":1}', mindJson: '{}', inventorySummary: '{}' });
        assert.notEqual(BotLifeJsonCache.get(dbA, 2), null);
        dbA.exec('BEGIN');
        assert.equal(BotLifeJsonCache.get(dbA, 2), null, 'untracked manual transaction must bypass cache');
        dbA.prepare('UPDATE bot_life_state SET statsJson = ? WHERE characterId = 2').run('{"a":2}');
        dbA.exec('ROLLBACK');
        assert.equal(BotLifeJsonCache.get(dbA, 2), null, 'untracked manual tx write must evict row');
    } finally {
        dbA.close();
        dbB.close();
    }
}

async function run() {
    testUnitCacheIsolationAndMemoryDb();
    try {
        Database.init();
        assert.equal(Database.isReady(), true);

        // 1. Verify PRAGMA mmap_size is active on file-backed DB and history reader.
        const [mmapRow] = await Database.execute(['PRAGMA mmap_size', []]);
        assert.equal(Number(mmapRow.mmap_size), 268435456, 'file-backed world DB must enable 256 MiB PRAGMA mmap_size');
        const historyMmap = History.one('PRAGMA mmap_size');
        assert.equal(Number(historyMmap.mmap_size), 268435456, 'file-backed history reader must enable 256 MiB PRAGMA mmap_size');

        const botA = await createBotCharacter('headless_1', 'headless_char1');
        const botB = await createBotCharacter('headless_2', 'headless_char2');
        await BotLifeState.init();

        const baseJson = {
            inventorySummary: JSON.stringify({
                57: { selfId: 57, name: 'Adena', amount: 2000, stackable: true },
                1835: { selfId: 1835, name: 'Soulshot: No Grade', amount: 1200, stackable: true }
            }),
            statsJson: JSON.stringify({
                classId: 0,
                role: 'fighter',
                generatedCold: true,
                generatedIndex: 1,
                coldCombat: { version: 2, pAtk: 140, mAtk: 45, skills: [] },
                equipment: { weapon: 1, armor: 2 },
                clanInventoryRevision: 3,
                clanLevelSpVersion: 2,
                clanMembershipVersion: 1
            }),
            mindJson: JSON.stringify({ decisionSeq: 7, activityLeaf: 'hunt', huntSpot: { spotId: 'spot_gludio_1' } })
        };

        for (const [id, accountName, charName] of [[botA, 'headless_1', 'headless_char1'], [botB, 'headless_2', 'headless_char2']]) {
            await Database.execute([`INSERT INTO bot_life_state (
                characterId, accountName, characterName, level, exp, sp, adena,
                homeRegion, currentRegion, spotId, activity, phase,
                activityStartedAt, nextResolveAt, lastResolvedAt,
                locX, locY, locZ, hp, maxHp, mp, maxMp,
                targetLevelBand, deathCount, partyId,
                inventorySummary, statsJson, mindJson, updatedAt, simulationRevision
            ) VALUES (?, ?, ?, 25, 10000, 500, 2000, 'gludio', 'gludio', 'spot_gludio_1', 'hunting', 'cold',
                1000, 2000, 1000, 83000, 148000, -3400, 450, 500, 250, 300,
                '20-29', 0, NULL, ?, ?, ?, 2000, 0)`,
            [id, accountName, charName, baseJson.inventorySummary, baseJson.statsJson, baseJson.mindJson]]);
        }

        // Install temp audit triggers to prove unchanged JSON columns are genuinely omitted from UPDATE SET.
        await Database.execute(['CREATE TEMP TABLE test_json_writes (characterId INTEGER, col TEXT)', []]);
        await Database.execute([`CREATE TEMP TRIGGER test_audit_stats AFTER UPDATE OF statsJson ON bot_life_state
            BEGIN INSERT INTO test_json_writes VALUES (NEW.characterId, 'stats'); END`, []]);
        await Database.execute([`CREATE TEMP TRIGGER test_audit_mind AFTER UPDATE OF mindJson ON bot_life_state
            BEGIN INSERT INTO test_json_writes VALUES (NEW.characterId, 'mind'); END`, []]);
        await Database.execute([`CREATE TEMP TRIGGER test_audit_inv AFTER UPDATE OF inventorySummary ON bot_life_state
            BEGIN INSERT INTO test_json_writes VALUES (NEW.characterId, 'inv'); END`, []]);
        const drainAudit = async (characterId) => {
            const rows = await Database.execute(['SELECT col FROM test_json_writes WHERE characterId = ? ORDER BY rowid', [characterId]]);
            await Database.execute(['DELETE FROM test_json_writes WHERE characterId = ?', [characterId]]);
            return rows.map((row) => row.col);
        };

        // 2. Cold commit: first commit warms cache, second scalar-only commit skips unchanged JSON
        //    and preserves statsJson/mindJson/inventorySummary byte-for-byte on fresh connection.
        const [c1] = await Database.commitAndReleaseColdSimulationLeases([{
            characterId: botA,
            expectedRevision: 0,
            timestamp: 3000,
            patch: makeColdPatch(baseJson, { exp: 10500, updatedAt: 3000 })
        }]);
        assert.equal(c1.ok, true);
        assert.equal(c1.revision, 1);
        assert.deepEqual((await drainAudit(botA)).sort(), ['inv', 'mind', 'stats'], 'initial cold commit writes all 3 JSON columns');
        const rowAfterC1 = readRowFresh(botA);

        const [c2] = await Database.commitAndReleaseColdSimulationLeases([{
            characterId: botA,
            expectedRevision: 1,
            timestamp: 4000,
            patch: makeColdPatch(baseJson, { exp: 11250, sp: 540, adena: 2150, hp: 410, mp: 220, locX: 83123, updatedAt: 4000 })
        }]);
        assert.equal(c2.ok, true);
        assert.equal(c2.revision, 2);
        assert.deepEqual(await drainAudit(botA), [], 'scalar-only cold commit must omit all 3 unchanged JSON columns from UPDATE SET');
        const rowAfterC2 = readRowFresh(botA);
        assert.equal(Number(rowAfterC2.exp), 11250);
        assert.equal(Number(rowAfterC2.sp), 540);
        assert.equal(Number(rowAfterC2.adena), 2150);
        assert.equal(Number(rowAfterC2.hp), 410);
        assert.equal(Number(rowAfterC2.locX), 83123);
        assert.equal(rowAfterC2.statsJson, rowAfterC1.statsJson, 'scalar-only commit must preserve statsJson byte-for-byte');
        assert.equal(rowAfterC2.mindJson, rowAfterC1.mindJson, 'scalar-only commit must preserve mindJson byte-for-byte');
        assert.equal(rowAfterC2.inventorySummary, rowAfterC1.inventorySummary, 'scalar-only commit must preserve inventorySummary byte-for-byte');
        assert.equal(Number(rowAfterC2.inventoryRevision), Number(rowAfterC1.inventoryRevision), 'unchanged bag must keep inventoryRevision');

        // 3. Mutated statsJson, mindJson, and inventorySummary MUST persist immediately (and skip untouched ones).
        const updatedStats = JSON.stringify({ ...JSON.parse(baseJson.statsJson), fightsWon: 42 });
        const updatedMind = JSON.stringify({ ...JSON.parse(baseJson.mindJson), decisionSeq: 8 });
        const updatedInv = JSON.stringify({
            57: { selfId: 57, name: 'Adena', amount: 2500, stackable: true },
            1835: { selfId: 1835, name: 'Soulshot: No Grade', amount: 1180, stackable: true }
        });

        const [c3] = await Database.commitAndReleaseColdSimulationLeases([{
            characterId: botA, expectedRevision: 2, timestamp: 5000,
            patch: makeColdPatch(baseJson, { statsJson: updatedStats, updatedAt: 5000 })
        }]);
        assert.equal(c3.ok, true);
        assert.deepEqual(await drainAudit(botA), ['stats'], 'only mutated statsJson should be written');
        let fresh = readRowFresh(botA);
        assert.equal(JSON.parse(fresh.statsJson).fightsWon, 42, 'mutated statsJson must persist immediately');
        assert.equal(fresh.mindJson, baseJson.mindJson);
        assert.equal(fresh.inventorySummary, baseJson.inventorySummary);

        const [c4] = await Database.commitAndReleaseColdSimulationLeases([{
            characterId: botA, expectedRevision: 3, timestamp: 6000,
            patch: makeColdPatch(baseJson, { statsJson: updatedStats, mindJson: updatedMind, updatedAt: 6000 })
        }]);
        assert.equal(c4.ok, true);
        assert.deepEqual(await drainAudit(botA), ['mind'], 'only mutated mindJson should be written');
        fresh = readRowFresh(botA);
        assert.equal(JSON.parse(fresh.mindJson).decisionSeq, 8, 'mutated mindJson must persist immediately');

        const invRevBefore = Number(fresh.inventoryRevision);
        const [c5] = await Database.commitAndReleaseColdSimulationLeases([{
            characterId: botA, expectedRevision: 4, timestamp: 7000,
            patch: makeColdPatch(baseJson, { statsJson: updatedStats, mindJson: updatedMind, inventorySummary: updatedInv, updatedAt: 7000 })
        }]);
        assert.equal(c5.ok, true);
        assert.deepEqual(await drainAudit(botA), ['inv'], 'only mutated inventorySummary should be written');
        fresh = readRowFresh(botA);
        assert.equal(fresh.inventorySummary, updatedInv, 'mutated inventorySummary must persist immediately');
        assert.equal(Number(fresh.inventoryRevision), invRevBefore + 1, 'mutated inventorySummary must bump inventoryRevision');

        // 4. Rolled-back transaction MUST NOT poison cached JSON state:
        //    In a 2-bot batch, botA commits new JSON first (staging txPending), then botB hits
        //    a BEFORE UPDATE RAISE(ABORT) trigger forcing SQLite ROLLBACK of the whole transaction.
        const revA = Number(readRowFresh(botA).simulationRevision);
        const revB = Number(readRowFresh(botB).simulationRevision);

        const rollbackStats = JSON.stringify({ ...JSON.parse(updatedStats), fightsWon: 99 });
        const rollbackMind = JSON.stringify({ ...JSON.parse(updatedMind), decisionSeq: 99 });
        const rollbackInv = JSON.stringify({ 57: { selfId: 57, name: 'Adena', amount: 9999, stackable: true } });

        await Database.execute([`CREATE TEMP TRIGGER test_force_rollback BEFORE UPDATE ON bot_life_state
            WHEN NEW.characterId = ${botB} BEGIN SELECT RAISE(ABORT, 'forced_test_rollback'); END`, []]);
        try {
            await assert.rejects(Database.commitAndReleaseColdSimulationLeases([
                {
                    characterId: botA,
                    expectedRevision: revA,
                    timestamp: 8000,
                    patch: makeColdPatch(baseJson, {
                        statsJson: rollbackStats,
                        mindJson: rollbackMind,
                        inventorySummary: rollbackInv,
                        updatedAt: 8000
                    })
                },
                {
                    characterId: botB,
                    expectedRevision: revB,
                    timestamp: 8000,
                    patch: makeColdPatch(baseJson, { exp: 12345, updatedAt: 8000 })
                }
            ]), /forced_test_rollback/, 'second bot in batch must force full transaction rollback');
        } finally {
            await Database.execute(['DROP TRIGGER IF EXISTS test_force_rollback', []]);
        }

        // Confirm rollback left DB untouched at pre-rollback JSON values.
        const afterRollback = readRowFresh(botA);
        assert.equal(Number(afterRollback.simulationRevision), revA, 'rolled-back tx must keep old revision');
        assert.equal(JSON.parse(afterRollback.statsJson).fightsWon, 42, 'rolled-back tx must keep old statsJson');
        assert.equal(JSON.parse(afterRollback.mindJson).decisionSeq, 8, 'rolled-back tx must keep old mindJson');
        assert.equal(afterRollback.inventorySummary, updatedInv, 'rolled-back tx must keep old inventorySummary');
        await drainAudit(botA);

        // Now commit the EXACT same rollbackStats/rollbackMind/rollbackInv in a succeeding transaction!
        // If the rollback had poisoned the cache, this commit would skip writing them and leave old JSON!
        const [afterRecovery] = await Database.commitAndReleaseColdSimulationLeases([{
            characterId: botA,
            expectedRevision: revA,
            timestamp: 9000,
            patch: makeColdPatch(baseJson, {
                statsJson: rollbackStats,
                mindJson: rollbackMind,
                inventorySummary: rollbackInv,
                updatedAt: 9000
            })
        }]);
        assert.equal(afterRecovery.ok, true);
        assert.deepEqual((await drainAudit(botA)).sort(), ['inv', 'mind', 'stats'],
            'subsequent commit after rollback must write all 3 JSON columns (not skip via poisoned cache)');
        const persistedAfterRecovery = readRowFresh(botA);
        assert.equal(JSON.parse(persistedAfterRecovery.statsJson).fightsWon, 99,
            'subsequent commit after rollback must persist new statsJson');
        assert.equal(JSON.parse(persistedAfterRecovery.mindJson).decisionSeq, 99,
            'subsequent commit after rollback must persist new mindJson');
        assert.equal(persistedAfterRecovery.inventorySummary, rollbackInv,
            'subsequent commit after rollback must persist new inventorySummary');

        // 5. BotLifeState.save fast UPDATE path + henna invalidation + clan version WHERE guard.
        const seedState = {
            characterId: botA,
            accountName: 'headless_1',
            name: 'headless_char1',
            level: 26,
            exp: 20000,
            sp: 600,
            adena: 3000,
            homeRegion: 'gludio',
            currentRegion: 'gludio',
            spotId: 'spot_gludio_1',
            activity: 'hunting',
            phase: 'hot',
            loc: { locX: 83200, locY: 148200, locZ: -3400 },
            vitals: { hp: 480, maxHp: 500, mp: 280, maxMp: 300 },
            timing: { activityStartedAt: 1000, nextResolveAt: null, lastResolvedAt: 9000, lastHotAt: 9500 },
            party: { partyId: null },
            stats: {
                classId: 0,
                role: 'fighter',
                clanInventoryRevision: 5,
                clanLevelSpVersion: 2,
                clanMembershipVersion: 1,
                decisionSeq: 12,
                activityLeaf: 'hunt'
            },
            inventory: { 57: { selfId: 57, name: 'Adena', amount: 3000, stackable: true } },
            updatedAt: 9500
        };
        const saved1 = await BotLifeState.upsertState(seedState, 'test_fast_save');
        await drainAudit(botA);
        const rowAfterSave1 = readRowFresh(botA);
        assert.deepEqual(JSON.parse(rowAfterSave1.statsJson).hennas, [null, null, null]);

        // Scalar-only save with unchanged reason/stats/mind/inventory (fast UPDATE path):
        // preserves statsJson/mindJson/inventorySummary byte-for-byte and omits all 3 JSON columns.
        const saved2 = await BotLifeState.upsertState({
            ...saved1,
            exp: 22500,
            vitals: { ...saved1.vitals, hp: 420, mp: 210 },
            loc: { locX: 83333, locY: 148444, locZ: -3400 }
        }, 'test_fast_save');
        assert.deepEqual(await drainAudit(botA), [], 'scalar-only BotLifeState.save must skip all 3 unchanged JSON columns');
        const rowAfterSave2 = readRowFresh(botA);
        assert.equal(Number(rowAfterSave2.exp), 22500);
        assert.equal(Number(rowAfterSave2.hp), 420);
        assert.equal(Number(rowAfterSave2.locX), 83333);
        assert.equal(rowAfterSave2.statsJson, rowAfterSave1.statsJson, 'scalar-only BotLifeState.save must preserve statsJson');
        assert.equal(rowAfterSave2.mindJson, rowAfterSave1.mindJson, 'scalar-only BotLifeState.save must preserve mindJson');
        assert.equal(rowAfterSave2.inventorySummary, rowAfterSave1.inventorySummary, 'scalar-only BotLifeState.save must preserve inventorySummary');

        // Insert a henna row -> trigger invalidates hennaSynced -> next save with identical stats/reason
        // MUST sync hennas into statsJson!
        await Database.execute(['INSERT INTO character_hennas (characterId, slot, symbolId) VALUES (?, 1, 174)', [botA]]);
        await BotLifeState.upsertState({ ...saved2, exp: 23000 }, 'test_fast_save');
        assert.ok((await drainAudit(botA)).includes('stats'), 'henna insert must force statsJson rewrite');
        const rowAfterHenna = readRowFresh(botA);
        assert.deepEqual(JSON.parse(rowAfterHenna.statsJson).hennas, [174, null, null],
            'character_hennas mutation must invalidate hennaSynced so BotLifeState.save writes updated hennas');

        // Bump clanInventoryRevision via direct SQL -> stale save must still be rejected by WHERE guard!
        const bumpedStats = JSON.stringify({ ...JSON.parse(rowAfterHenna.statsJson), clanInventoryRevision: 10 });
        await Database.execute(['UPDATE bot_life_state SET statsJson = ? WHERE characterId = ?', [bumpedStats, botA]]);
        await drainAudit(botA);
        const staleResult = await BotLifeState.upsertState(
            { ...saved2, exp: 77777, stats: { ...saved2.stats, clanInventoryRevision: 5 } },
            'test_fast_save'
        );
        assert.equal(staleResult, null,
            'direct UPDATE to statsJson must invalidate cache so clan revision WHERE guard rejects stale saves');
        const afterStale = readRowFresh(botA);
        assert.equal(JSON.parse(afterStale.statsJson).clanInventoryRevision, 10, 'stale save must not overwrite bumped clanInventoryRevision');
        assert.equal(Number(afterStale.exp), 23000, 'rejected stale save must not write scalar columns either');

        // 5b. Brand-new row INSERT must NOT cache statsJson or hennaSynced=true:
        //     pre-insert a character_hennas row, then INSERT via BotLifeState.upsertState with
        //     economyCommit: null; the first subsequent scalar-only UPDATE must run ON CONFLICT
        //     DO UPDATE to sync hennas and drop economyCommit: null; the next save skips all 3.
        const botC = await createBotCharacter('headless_3', 'headless_char3');
        await Database.execute(['INSERT INTO character_hennas (characterId, slot, symbolId) VALUES (?, 1, 174)', [botC]]);
        const insertState = {
            ...seedState,
            characterId: botC,
            accountName: 'headless_3',
            name: 'headless_char3',
            stats: { ...seedState.stats, economyCommit: null }
        };
        const inserted1 = await BotLifeState.upsertState(insertState, 'test_insert_sanitize');
        await drainAudit(botC);
        const inserted2 = await BotLifeState.upsertState({ ...inserted1, exp: 20500 }, 'test_insert_sanitize');
        assert.ok((await drainAudit(botC)).includes('stats'),
            'first UPDATE after fresh INSERT must not skip statsJson before ON CONFLICT sanitizes and syncs hennas');
        const sanitizedRow = readRowFresh(botC);
        const sanitizedStats = JSON.parse(sanitizedRow.statsJson);
        assert.deepEqual(sanitizedStats.hennas, [174, null, null],
            'first UPDATE after fresh INSERT must sync pre-existing character_hennas into statsJson');
        assert.equal(Object.hasOwn(sanitizedStats, 'economyCommit'), false,
            'first UPDATE after fresh INSERT must drop unsanitized economyCommit: null');
        await BotLifeState.upsertState({ ...inserted2, exp: 21000 }, 'test_insert_sanitize');
        assert.deepEqual(await drainAudit(botC), [],
            'subsequent scalar-only UPDATE after sanitization must skip all 3 JSON columns');

        // 5c. buildSaveFastUpdate partial-skip branches (skipInv=false, skipMind=false on hot & cold-fenced,
        //     and nativeProof via NativeWriteCheckpoint).
        const invRevBeforeFast = Number(readRowFresh(botC).inventoryRevision);
        const fastInvState = await BotLifeState.upsertState({
            ...inserted2,
            exp: 21500,
            inventory: { 57: { selfId: 57, name: 'Adena', amount: 4500, stackable: true } }
        }, 'test_insert_sanitize');
        assert.deepEqual(await drainAudit(botC), ['inv'],
            'fast save with mutated inventory only must write inv and keep stats/mind skipped');
        const afterFastInv = readRowFresh(botC);
        assert.equal(JSON.parse(afterFastInv.inventorySummary)['57'].amount, 4500);
        assert.equal(Number(afterFastInv.inventoryRevision), invRevBeforeFast + 1);

        // Hot bot with mutated mind only (skipStats=true, skipInv=true, skipMind=false).
        const fastMindState = await BotLifeState.upsertState({
            ...fastInvState,
            exp: 22000,
            stats: { ...fastInvState.stats, decisionSeq: 44 }
        }, 'test_insert_sanitize');
        assert.deepEqual(await drainAudit(botC), ['mind'],
            'fast save with mutated mind only must write mind and keep stats/inv skipped');
        assert.equal(JSON.parse(readRowFresh(botC).mindJson).decisionSeq, 44);

        // Capture canonical BotLifeState.save statement to exercise buildSaveFastUpdate with
        // (a) phase='cold' mind revision fence (skipMind=false, stale revision keeps DB mind)
        // and (b) nativeProof (NativeWriteCheckpoint.create + bindRow + advance).
        const origSaveBotLifeState = Database.saveBotLifeState;
        let capturedStmt = null;
        Database.saveBotLifeState = function captureCanonical(statement, ...rest) {
            capturedStmt = [statement[0], [...statement[1]]];
            return origSaveBotLifeState.call(this, statement, ...rest);
        };
        let coldStateC;
        try {
            coldStateC = await BotLifeState.upsertState({
                ...fastMindState,
                phase: 'cold',
                timing: { ...fastMindState.timing, nextResolveAt: 25000 }
            }, 'test_insert_sanitize', { releaseHot: true });
        } finally {
            Database.saveBotLifeState = origSaveBotLifeState;
        }
        assert.ok(capturedStmt, 'canonical BotLifeState.save statement must be captured');
        await drainAudit(botC);

        // Cold mind fence on buildSaveFastUpdate: DB simulationRevision > staleRev keeps DB mindJson.
        const coldRowBeforeFence = readRowFresh(botC);
        const liveRev = Number(coldRowBeforeFence.simulationRevision);
        const fencedParams = [...capturedStmt[1]];
        fencedParams[4] = 22222; // exp
        fencedParams[27] = coldRowBeforeFence.statsJson;
        fencedParams[28] = Number(coldRowBeforeFence.updatedAt) + 100;
        fencedParams[31] = JSON.stringify({ decisionSeq: 1, activityLeaf: 'stale_mind' });
        fencedParams[32] = Math.max(0, liveRev - 1); // older than DB revision
        if (liveRev === 0) {
            // Ensure DB revision > 0 so the cold mind fence triggers.
            await Database.execute(['UPDATE bot_life_state SET simulationRevision = 3 WHERE characterId = ?', [botC]]);
            fencedParams[32] = 1;
        }
        const fencedRes = await Database.saveBotLifeState([capturedStmt[0], fencedParams], {}, botC);
        assert.equal(fencedRes.affectedRows, 1);
        assert.deepEqual(await drainAudit(botC), ['mind'],
            'cold mind fence fast save must touch mind only and keep stats/inv skipped');
        assert.equal(JSON.parse(fencedRes.mindJson).decisionSeq, 44,
            'buildSaveFastUpdate must preserve DB mindJson when cold simulationRevision > fence');
        assert.equal(JSON.parse(readRowFresh(botC).mindJson).decisionSeq, 44);

        // NativeWriteCheckpoint (nativeProof) on buildSaveFastUpdate: must skip all 3 JSON cols and advance checkpoint!
        const rowForProof = readRowFresh(botC);
        const checkpoint = Protocol.commandCheckpoint({
            ...rowForProof,
            activityStartedAt: rowForProof.activityStartedAt || 0,
            nextResolveAt: rowForProof.nextResolveAt || 0,
            lastResolvedAt: rowForProof.lastResolvedAt || 0,
            lastHotAt: rowForProof.lastHotAt || 0
        });
        const beforeWrite = NativeWriteCheckpoint.create(botC, {
            workerAdmission: { characterId: botC, commandId: 'fast-save-proof', commandCheckpoint: checkpoint, check: () => null }
        });
        const proofParams = [...capturedStmt[1]];
        proofParams[4] = 22555; // exp
        proofParams[27] = rowForProof.statsJson;
        proofParams[28] = Number(rowForProof.updatedAt) + 200;
        proofParams[31] = rowForProof.mindJson;
        proofParams[32] = Number(rowForProof.simulationRevision);
        const proofStmt = [capturedStmt[0], proofParams];
        NativeWriteCheckpoint.bindRow(beforeWrite, proofStmt, botC);
        const proofRes = await Database.saveBotLifeState(proofStmt, { beforeWrite }, botC);
        assert.equal(proofRes.affectedRows, 1);
        assert.deepEqual(await drainAudit(botC), [],
            'nativeProof scalar-only save must use buildSaveFastUpdate and skip all 3 JSON columns');
        assert.equal(Number(proofRes.simulationRevision), Number(rowForProof.simulationRevision) + 1);
        await Database.updateCharacterVitals(botC, 390, 500, 210, 300, { beforeWrite });
        const [vitalsAfterProof] = await Database.execute(['SELECT hp, mp FROM characters WHERE id = ?', [botC]]);
        assert.deepEqual(vitalsAfterProof, { hp: 390, mp: 210 },
            'NativeWriteCheckpoint must advance from buildSaveFastUpdate RETURNING columns');
        assert.ok(coldStateC);

        // 5d. Database.reclaimUnusedSpace() (VACUUM) clears cache and preserves TEMP TRIGGER invalidation.
        const reclaimed = await Database.reclaimUnusedSpace({ minFreePages: 0, minFreeRatio: 0 });
        assert.equal(reclaimed.reclaimed, true, 'reclaimUnusedSpace must run VACUUM');
        const postVacRow = readRowFresh(botC);
        const postVacParams = [...proofParams];
        postVacParams[4] = 22600;
        postVacParams[27] = postVacRow.statsJson;
        postVacParams[28] = Number(postVacRow.updatedAt) + 300;
        postVacParams[31] = postVacRow.mindJson;
        postVacParams[32] = Number(postVacRow.simulationRevision);
        await Database.saveBotLifeState([capturedStmt[0], postVacParams], {}, botC);
        assert.deepEqual((await drainAudit(botC)).sort(), ['inv', 'mind', 'stats'],
            'VACUUM must clear cache so the next save performs a full write');
        // Verify cache warms again after VACUUM and TEMP TRIGGERs still fire after VACUUM!
        postVacParams[4] = 22700;
        postVacParams[28] += 100;
        await Database.saveBotLifeState([capturedStmt[0], postVacParams], {}, botC);
        assert.deepEqual(await drainAudit(botC), [], 'cache must re-warm cleanly after VACUUM');
        const postVacDirectStats = JSON.stringify({ ...JSON.parse(postVacRow.statsJson), postVacuumEdit: true });
        await Database.execute(['UPDATE bot_life_state SET statsJson = ? WHERE characterId = ?', [postVacDirectStats, botC]]);
        await drainAudit(botC);
        postVacParams[4] = 22800;
        postVacParams[28] += 100;
        await Database.saveBotLifeState([capturedStmt[0], postVacParams], {}, botC);
        assert.ok((await drainAudit(botC)).includes('stats'),
            'TEMP TRIGGERs must keep invalidating statsJson after VACUUM');
        assert.equal(JSON.parse(readRowFresh(botC).statsJson).postVacuumEdit, undefined,
            'post-VACUUM invalidation must overwrite direct SQL stats edit');

        // 6. External connection write detection via PRAGMA data_version.
        const externalDb = new DatabaseSync(isolated.world, { timeout: 5000 });
        try {
            const revBNow = Number(readRowFresh(botB).simulationRevision);
            const [b1] = await Database.commitAndReleaseColdSimulationLeases([{
                characterId: botB, expectedRevision: revBNow, timestamp: 10000,
                patch: makeColdPatch(baseJson, { updatedAt: 10000 })
            }]);
            assert.equal(b1.ok, true);
            await drainAudit(botB);

            // External connection mutates botB's statsJson directly!
            const externalStats = JSON.stringify({ ...JSON.parse(baseJson.statsJson), externalEdit: true });
            externalDb.prepare('UPDATE bot_life_state SET statsJson = ? WHERE characterId = ?').run(externalStats, botB);

            // Next commit on Database.js with baseJson.statsJson MUST overwrite externalEdit (NOT skip via stale cache!).
            const [b2] = await Database.commitAndReleaseColdSimulationLeases([{
                characterId: botB, expectedRevision: b1.revision, timestamp: 11000,
                patch: makeColdPatch(baseJson, { exp: 15000, updatedAt: 11000 })
            }]);
            assert.equal(b2.ok, true);
            assert.deepEqual((await drainAudit(botB)).sort(), ['inv', 'mind', 'stats'],
                'PRAGMA data_version change must invalidate cache and rewrite all JSON columns');
            const rowB = readRowFresh(botB);
            assert.equal(JSON.parse(rowB.statsJson).externalEdit, undefined,
                'PRAGMA data_version must invalidate cache after external connection write');
        } finally {
            externalDb.close();
        }

        // 7. Row DELETE, ON DELETE CASCADE, and DB close + reopen cleanly invalidate tracking.
        await Database.execute(['DELETE FROM bot_life_state WHERE characterId = ?', [botA]]);
        assert.equal(readRowFresh(botA), undefined);
        // Re-inserting via BotLifeState.save after DELETE must succeed cleanly via INSERT path!
        await BotLifeState.upsertState({ ...seedState, exp: 33333 }, 'test_reinsert_after_delete');
        const reinserted = readRowFresh(botA);
        assert.ok(reinserted, 'BotLifeState.save after row DELETE must re-insert cleanly');
        assert.equal(Number(reinserted.exp), 33333);

        // ON DELETE CASCADE from characters table must invalidate cache cleanly.
        await Database.execute(['DELETE FROM characters WHERE id = ?', [botB]]);
        assert.equal(readRowFresh(botB), undefined);

        // Close and reopen DB: PRAGMA mmap_size re-enabled, cache cleanly reset, reads & writes intact.
        await Database.close();
        Database.init();
        assert.equal(Database.isReady(), true);
        const [mmapAfterReopen] = await Database.execute(['PRAGMA mmap_size', []]);
        assert.equal(Number(mmapAfterReopen.mmap_size), 268435456, 'reopened DB must re-enable PRAGMA mmap_size');
        const rowAfterReopen = readRowFresh(botA);
        assert.equal(Number(rowAfterReopen.exp), 33333, 'data must survive close + reopen intact');

        console.log('PASS database mmap_size and bot_life_state JSON cache: mmap, skip, mutation, rollback, henna, external write, delete, reopen');
    } finally {
        await Database.close();
        fs.rmSync(isolated.directory, { recursive: true, force: true, maxRetries: 8, retryDelay: 100 });
        assert.equal(fs.existsSync(isolated.directory), false);
    }
}

run().catch((error) => { console.error(error); process.exitCode = 1; });
