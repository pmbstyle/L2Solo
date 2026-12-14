'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { Worker } = require('node:worker_threads');
require('./helpers/databaseIsolation');
const isolated = require('./helpers/isolatedSocialDatabase')('clan-pure-helpers');
require('../src/Global');
isolated.assertConfigured(options.default);
try {
    const Data = invoke('GameServer/DataCache');
    Data.init();
    const Tree = require('../src/GameServer/Bot/Population/ColdSkillTree');
    const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const Craft = require('../src/GameServer/Bot/Economy/CraftEligibility');
    const Shops = invoke('GameServer/Bot/Economy/CraftShopService');
    const Rest = require('../src/GameServer/Bot/Population/ColdRest');
    const Resolver = invoke('GameServer/Bot/Population/BackgroundResolver');
    assert.equal(Profile.treeSkillLevel, Tree.treeSkillLevel);
    for (const method of ['isServiceCrafter', 'craftLevelFor', 'canCraft']) assert.equal(Shops[method], Craft[method]);
    assert.equal(Resolver.estimateRestMs, Rest.estimateRestMs);
    assert.equal(Resolver.coldRestRegenPerTick, Rest.coldRestRegenPerTick);
    const ids = Data.classTemplates.map(row => Number(row.classId));
    let learnedRows = 0;
    for (const classId of ids) {
        const line = Tree.classProgressionIds(classId);
        assert.equal(line.at(-1), classId);
        assert.equal(new Set(line).size, line.length);
        const entries = Tree.skillTreeEntries(classId);
        for (const level of [1, 20, 40, 61, 76, 78, 80]) {
            for (const skill of entries) {
                const row = Tree.learnedTreeRow(skill, level);
                assert.equal(Tree.treeSkillLevel(classId, level, skill.selfId), Number(row?.level) || 0);
                if (row) { assert(skill.levels.includes(row)); learnedRows++; }
            }
            const state = { classId, level, stats: { classId } };
            assert.equal(Craft.craftLevelFor(state), Tree.treeSkillLevel(classId, level, 172));
            for (const recipe of [{ level: 1 }, { level: 5 }, { level: 9 }]) {
                assert.equal(Craft.canCraft(state, recipe), Craft.isServiceCrafter(state)
                    && Tree.treeSkillLevel(classId, level, 172) >= recipe.level);
            }
            const vitals = { hp: 450, maxHp: 1000, mp: 0, maxMp: 10000 };
            for (const restOptions of [{ requireMana: true }, { requireMana: false }, { party: true },
                { requireMana: true, hpMultiplier: 2, mpMultiplier: 0.5 }]) {
                const elapsed = Rest.estimateRestMs(state, vitals, restOptions);
                assert(Number.isInteger(elapsed) && elapsed >= 8000);
                assert.equal(elapsed, Resolver.estimateRestMs(state, vitals, restOptions));
            }
        }
    }
    // Create Item is shared by every class that has learned it (a9b995ba): the spoiler line
    // keeps the level 1 it learned as a Dwarven Fighter and crafts nothing above it.
    for (const classId of [53, 54, 55, 117]) {
        assert.equal(Craft.canCraft({ classId, level: 78 }, { level: 1 }), true);
        assert.equal(Craft.canCraft({ classId, level: 78 }, { level: 2 }), false);
    }
    for (const classId of [56, 57, 118]) assert.equal(Craft.canCraft({ classId, level: 78 }, { level: 1 }), true);
    const tree = Data.skillTree;
    Data.skillTree = tree.filter(row => Number(row.classId) !== 56);
    assert.equal(Craft.craftLevelFor({ classId: 57, level: 41 }), 1);
    Data.skillTree = tree;
    assert.equal(Craft.craftLevelFor({ classId: 57, level: 41 }), 4);
    assert.equal(Craft.craftLevelFor({ classId: 57, level: 41, craftLevel: 7 }), 7);
    console.log('PASS native shared class-line, learned-row identity, crafter classification and regeneration', ids.length, learnedRows);
} finally {
    fs.rmSync(isolated.directory, { recursive: true, force: true });
}

(async () => {
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('node:assert/strict');
            const path = require('node:path');
            const { parentPort, workerData } = require('node:worker_threads');
            const root = workerData.root;
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();
            const PlayerActivitySignal = require(path.join(root, 'src/GameServer/Bot/Population/PlayerActivitySignal'));
            const SpotRecords = require(path.join(root, 'src/GameServer/Bot/Population/SpotRecords'));
            const PopulationConfig = require(path.join(root, 'src/GameServer/Bot/Population/PopulationConfig'));
            const ColdNpcPlanningCatalog = require(path.join(root, 'src/GameServer/Bot/Population/ColdNpcPlanningCatalog'));
            const ColdRaidEncounter = require(path.join(root, 'src/GameServer/Bot/Population/ColdRaidEncounter'));
            const RaidRosterCoverage = require(path.join(root, 'src/GameServer/Bot/Population/RaidRosterCoverage'));
            const Monogram = require(path.join(root, 'src/GameServer/Clan/CrestGeneration/Monogram'));

            // Positive and negative controls across all 10 l2-bot-population-core submodules in a clean worker thread.
            assert.equal(addon.botPopCbNormalizeMonogram('a'), 'A');
            assert.equal(addon.botPopCbNormalizeMonogram('ab'), null);
            assert.equal(typeof Monogram.normalizeMonogram, 'function');
            assert.equal(addon.botPopClanEconRestFraction(60, 40), 0.4);
            assert.equal(addon.botPopClanEconRestFraction(0, 0), 0);
            assert.equal(addon.botPopColdEconDecKindCode('improvement'), 1);
            assert.equal(addon.botPopColdEconDecKindCode(undefined), 0);
            assert.equal(addon.botPopRestMidpointBand('1-19'), 10);
            assert.equal(addon.botPopRestMidpointBand('unknown'), 1);
            assert.equal(typeof PlayerActivitySignal.observe, 'function');
            assert.deepEqual(addon.botPopHuntManaMusic(['song_of_earth', 'dance_of_warrior'], [264, 271], 2, 0, 0, false), [1, 0]);
            assert.deepEqual(addon.botPopHuntManaMusic([], [], 0, 0, 0, false), []);
            const sweep = new addon.BotPopAoSafetySweep(30000, 10, 65536);
            assert.equal(sweep.isRunning(), false);
            assert.ok(addon.botPopMaConfigEnvKeys().length > 0);
            assert.equal(typeof PopulationConfig.maxPlayingPopulation, 'number');
            const reg = new addon.BotPopPsJobRegistry(250);
            reg.start(0);
            const t1 = reg.armDeadline(4000);
            const t2 = reg.armDeadline(2000);
            assert.notEqual(t1, t2);
            assert.equal(reg.popDueDeadline(2000), t2);
            assert.equal(reg.popDueDeadline(2000), null);
            assert.equal(reg.popDueDeadline(4000), t1);
            assert.equal(ColdRaidEncounter.keyFor({ raidBossTemplateId: 25001 }), 'raid:25001');
            assert.equal(ColdRaidEncounter.keyFor({}), null);
            assert.equal(addon.botPopRaidHealEfficiency({ mp: 50, power: 200, maxHp: 1000 }), 4);
            assert.equal(addon.botPopRaidHealEfficiency({ mp: 0, power: 200, maxHp: 1000 }), 0);
            assert.equal(RaidRosterCoverage.choose(5, 2), 10n);
            const spotStore = new addon.BotPopSpotRecordsStore();
            assert.equal(spotStore.repelledSpots(1, '', { weapon: 0, glow: 0, body: 0 }), null);
            assert.equal(SpotRecords.arrived(null, 2, [{ members: [] }, { members: [] }]).contested, 1);
            assert.equal(SpotRecords.arrived({ contested: 5 }, 0.5, []), null);
            assert.equal(typeof SpotRecords.reader, 'function');
            assert.equal(typeof ColdNpcPlanningCatalog.createLookup, 'function');

            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe bot-population modules must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`BotPopulation worker exited ${code}`)); });
    });
    assert.equal(workerRes.ok, true);
    console.log('PASS l2-bot-population-core 10-submodule worker purity and positive/negative controls');
})().catch((err) => {
    console.error(err);
    process.exit(1);
});
