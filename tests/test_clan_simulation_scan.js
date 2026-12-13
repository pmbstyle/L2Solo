process.env.BOT_DEVELOPER_DIAGNOSTICS = 'true'; // This fixture inspects optional developer metrics.
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const { DatabaseSync } = require('node:sqlite');

require('../src/Global');

const rootDir = path.resolve(__dirname, '..');
const databasePath = path.join(rootDir, 'tmp', 'test-clan-simulation-scan.sqlite');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const ClanSimulationService = invoke('GameServer/Clan/ClanSimulationService');
const Policy = invoke('GameServer/Clan/ClanSimulationPolicy');

function removeDatabaseFiles() {
    [databasePath, `${databasePath}-wal`, `${databasePath}-shm`].forEach((file) => fs.rmSync(file, { force: true }));
}

const BLOCKED_TRAITS = {
    ambition: 0.70,
    assertiveness: 0.60,
    resilience: 0.60,
    sociability: 0.50,
    commitment: 0.40
};
const FOUNDER_TRAITS = {
    ambition: 0.90,
    assertiveness: 0.80,
    resilience: 0.80,
    sociability: 0.70,
    commitment: 0.80
};

async function resetPopulation(entries) {
    await Database.execute(['DELETE FROM clan_simulation_clans', []]);
    await Database.execute(['DELETE FROM clans', []]);
    await Database.execute(['DELETE FROM bot_personas', []]);
    await Database.execute(['DELETE FROM bot_life_state', []]);
    await Database.execute(['DELETE FROM characters', []]);
    for (const entry of entries) {
        const classId = entry.classId ?? 4;
        const stats = {
            generatedCold: true,
            generatedIndex: entry.id,
            classId,
            partyHistory: entry.partyHistory || {}
        };
        await Database.execute([`INSERT INTO characters(
            id, username, name, classId, race, level, maxHp, maxMp,
            sex, face, hair, hairColor, locX, locY, locZ
        ) VALUES (?, 'bot_pop_scan', ?, ?, 0, ?, 500, 250, 0, 0, 0, 0, 83400, 148600, -3400)`,
        [entry.id, entry.name, classId, entry.level]]);
        await Database.execute([`INSERT INTO bot_life_state(
            characterId, accountName, characterName, level, activity, phase,
            inventorySummary, statsJson, updatedAt
        ) VALUES (?, 'bot_pop_scan', ?, ?, 'hunting', 'cold', '{}', ?, ?)`,
        [entry.id, entry.name, entry.level, JSON.stringify(stats), entry.id]]);
        await Database.execute([`INSERT INTO bot_personas(
            characterId, version, seed, primaryDrive, archetype, traitsJson, textCard, createdAt, updatedAt
        ) VALUES (?, 2, ?, 'progression', 'steady_achiever', ?, 'scan regression persona', 0, 0)`,
        [entry.id, String(entry.id), JSON.stringify(entry.traits || BLOCKED_TRAITS)]]);
    }
    ClanSimulationService.resetMetrics();
}

function seedDatabase() {
    removeDatabaseFiles();
    const seed = new DatabaseSync(databasePath);
    seed.exec(fs.readFileSync(path.join(rootDir, 'database', 'sql', 'sqlite.sql'), 'utf8'));
    seed.prepare('INSERT INTO accounts(username, password) VALUES (?, ?)').run('bot_pop_scan', 'test-only');

    const insertCharacter = seed.prepare(`INSERT INTO characters(
        id, username, name, classId, race, level, maxHp, maxMp,
        sex, face, hair, hairColor, locX, locY, locZ
    ) VALUES (?, 'bot_pop_scan', ?, 4, 0, ?, 500, 250, 0, 0, 0, 0, 83400, 148600, -3400)`);
    const insertState = seed.prepare(`INSERT INTO bot_life_state(
        characterId, accountName, characterName, level, activity, phase,
        inventorySummary, statsJson, updatedAt
    ) VALUES (?, 'bot_pop_scan', ?, ?, 'hunting', 'cold', '{}', ?, ?)`);
    const insertPersona = seed.prepare(`INSERT INTO bot_personas(
        characterId, version, seed, primaryDrive, archetype, traitsJson, textCard, createdAt, updatedAt
    ) VALUES (?, 2, ?, 'progression', 'steady_achiever', ?, 'scan regression persona', 0, 0)`);

    const blockedTraits = {
        ambition: 0.70,
        assertiveness: 0.60,
        resilience: 0.60,
        sociability: 0.50,
        commitment: 0.40
    };
    const founderTraits = {
        ambition: 0.90,
        assertiveness: 0.80,
        resilience: 0.80,
        sociability: 0.70,
        commitment: 0.60
    };

    for (let index = 1; index <= 21; index += 1) {
        const id = 4200000 + index;
        const level = index <= 16 ? 60 : 50;
        const name = `ScanCandidate${index}`;
        const stats = {
            generatedCold: true,
            generatedIndex: index,
            classId: 4,
            partyHistory: { scan: { runs: 1 } }
        };
        insertCharacter.run(id, name, level);
        insertState.run(id, name, level, JSON.stringify(stats), index);
        insertPersona.run(id, String(id), JSON.stringify(index <= 16 ? blockedTraits : founderTraits));
    }
    seed.close();
}

async function main() {
    DataCache.init();
    seedDatabase();
    options.default.Database.path = path.relative(rootDir, databasePath);
    Database.init();
    ClanSimulationService.resetMetrics();

    try {
        const characterIndexes = await Database.execute(['PRAGMA index_list(characters)', []]);
        assert(characterIndexes.some((entry) => entry.name === 'characters_clan_level_id'), 'founder scan ordering index must exist');

        const first = await ClanSimulationService.resolveBatch(16, { budgetMs: 5000 });
        assert.strictEqual(first.created, 0, 'the blocked first page must not create a clan');
        assert.strictEqual(first.blocked, 16, 'the first page should contain only blocked founders');
        assert(ClanSimulationService.metrics().stages.scan_loop.count > 0, 'founder scan-loop latency must be observable');

        const second = await ClanSimulationService.resolveBatch(16, { budgetMs: 5000 });
        assert.strictEqual(second.created, 1, 'the rotating scan must reach the eligible next page');

        const [count] = await Database.execute(['SELECT COUNT(*) AS count FROM clan_simulation_clans', []]);
        assert.strictEqual(Number(count.count), 1);

        // Regression 1: when no clans exist, resolveBatch stops at < founderMinLevel, wraps
        // founderScanOffset back to 0, and skips selectRecruitment for blocked founders.
        await resetPopulation([
            ...Array.from({ length: 4 }, (_, index) => ({
                id: 4210001 + index,
                name: `BlockedHigh${index + 1}`,
                level: 25,
                traits: BLOCKED_TRAITS,
                partyHistory: {}
            })),
            ...Array.from({ length: 20 }, (_, index) => ({
                id: 4210101 + index,
                name: `LowTail${index + 1}`,
                level: 10,
                traits: BLOCKED_TRAITS,
                partyHistory: {}
            }))
        ]);
        const originalSuitability = Policy.clanSuitability;
        const originalEligibility = Policy.founderEligibility;
        let suitabilityCalls = 0;
        let evaluatedIds = [];
        Policy.clanSuitability = (...args) => {
            suitabilityCalls += 1;
            return originalSuitability(...args);
        };
        Policy.founderEligibility = (candidate, ...args) => {
            evaluatedIds.push(candidate.characterId);
            return originalEligibility(candidate, ...args);
        };
        try {
            const firstWrap = await ClanSimulationService.resolveBatch(16, { budgetMs: 5000 });
            assert.strictEqual(firstWrap.attempted, 4, 'must stop before < founderMinLevel tail when no clans exist');
            assert.strictEqual(firstWrap.blocked, 4);
            assert.strictEqual(suitabilityCalls, 0, 'blocked founders must not invoke clanSuitability/selectRecruitment');
            assert.deepStrictEqual(evaluatedIds, [4210001, 4210002, 4210003, 4210004]);

            evaluatedIds = [];
            const secondWrap = await ClanSimulationService.resolveBatch(16, { budgetMs: 5000 });
            assert.strictEqual(secondWrap.attempted, 4, 'early wrap must reset founderScanOffset to 0');
            assert.deepStrictEqual(evaluatedIds, [4210001, 4210002, 4210003, 4210004]);

            // Regression 2: if a full page of >= founderMinLevel candidates advances scanOffset
            // onto a < founderMinLevel next page while no clans exist, the next batch wraps
            // immediately back to offset 0 instead of wasting a pass on low-level candidates.
            await resetPopulation([
                ...Array.from({ length: 8 }, (_, index) => ({
                    id: 4220001 + index,
                    name: `ExactPageHigh${index + 1}`,
                    level: 25,
                    traits: BLOCKED_TRAITS,
                    partyHistory: {}
                })),
                ...Array.from({ length: 10 }, (_, index) => ({
                    id: 4220101 + index,
                    name: `NextPageLow${index + 1}`,
                    level: 12,
                    traits: BLOCKED_TRAITS,
                    partyHistory: {}
                }))
            ]);
            evaluatedIds = [];
            const fullHighPage = await ClanSimulationService.resolveBatch(8, { budgetMs: 5000 });
            assert.strictEqual(fullHighPage.attempted, 8);
            assert.strictEqual(evaluatedIds[0], 4220001);

            evaluatedIds = [];
            const wrappedNextPass = await ClanSimulationService.resolveBatch(8, { budgetMs: 5000 });
            assert.strictEqual(wrappedNextPass.attempted, 8, 'landing on < founderMinLevel with offset > 0 must wrap immediately');
            assert.deepStrictEqual(evaluatedIds, Array.from({ length: 8 }, (_, index) => 4220001 + index));
        } finally {
            Policy.clanSuitability = originalSuitability;
            Policy.founderEligibility = originalEligibility;
        }

        // Regression 3: < founderMinLevel bots remain in pool as founding recruits AND are
        // evaluated to join a clan founded earlier in the same batch once clans.length >= 1.
        await resetPopulation([
            {
                id: 4230001,
                name: 'YoungWorldFounder',
                level: 25,
                classId: 4,
                traits: FOUNDER_TRAITS,
                partyHistory: { 4230002: { runs: 2 } }
            },
            ...Array.from({ length: 9 }, (_, index) => ({
                id: 4230002 + index,
                name: `YoungRecruit${index + 1}`,
                level: 15,
                classId: [15, 21, 11, 54, 1, 15, 21, 11, 54][index],
                traits: { ...BLOCKED_TRAITS, commitment: 0.85 },
                partyHistory: { 4230001: { runs: 4 } }
            }))
        ]);
        const mixedBatch = await ClanSimulationService.resolveBatch(16, { budgetMs: 5000 });
        assert.strictEqual(mixedBatch.created, 1, 'Lv25 founder must be able to recruit Lv15 bots from the batch pool');
        assert(mixedBatch.joined >= 1, `unreserved Lv15 bots must join the clan founded earlier in the same batch: ${JSON.stringify(mixedBatch)}`);
        const [lowMemberCount] = await Database.execute([
            'SELECT COUNT(*) AS count FROM characters WHERE clanId <> 0 AND level < 20', []
        ]);
        assert(Number(lowMemberCount.count) >= 5, `Lv15 bots must fill both founding and join slots: ${lowMemberCount.count}`);

        console.log('Clan simulation rotating founder scan checks passed');
    } finally {
        await Database.close();
        removeDatabaseFiles();
    }
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
