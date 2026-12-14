'use strict';

const assert = require('node:assert/strict');
const { spawnSync } = require('child_process');
const { Worker } = require('node:worker_threads');
const fs = require('fs');
const os = require('os');
const path = require('path');

const checkScript = path.join(__dirname, '..', 'scripts', 'check-tables.js');
const { checkTables, parseCliArgs } = require('../scripts/check-tables');

// Structural verification of committed bot tables without raw source-file hashing,
// plus PriceAnchor live DataCache kit-price verification (zero dependency on data/Bots/hunt/gear.json).
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'check-tables-'));
const put = (file, objOrText) => {
    const full = path.join(root, file);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, typeof objOrText === 'string' ? objOrText : JSON.stringify(objOrText));
};

const offCi = { ...process.env };
delete offCi.CI;
const runCheck = (strict = true, extraArgs = []) => spawnSync(
    process.execPath,
    [checkScript, `--root=${root}`, ...(strict ? ['--strict'] : []), ...extraArgs],
    { encoding: 'utf8', env: strict ? process.env : offCi }
);

function validSpotRewardCatalog() {
    return {
        schema: 1,
        rows: [
            ['0_0', [[20001, 3, [[1, 0.8], [2, 0.2]]]], 10, 40, 36000000]
        ]
    };
}

function validSpotTable() {
    return {
        header: {
            schema: 1,
            generator: 'scripts/generate-spot-table.js',
            revision: 'abc1234',
            inputs: { bandLevels: 2, maxLevel: 78 }
        },
        roles: ['2', '12'],
        shots: [1, 0, 2],
        gaps: [-4, 0, 6],
        rowFields: ['minGap', 'refGap', 'kph', 'busy', 'deaths', 'exp', 'sp', 'adena', 'loot', 'shots', 'potions'],
        curveFields: ['kph', 'exp', 'rest'],
        spots: [['0_0', 20, 1, 100, 1, 1, 1, 50, 50]],
        rows: [[
            [-2, 6, 180, 18, 0, 500, 50, 100, 20, 4, 0],
            [-2, 6, 120, 20, 0, 500, 50, 100, 20, 0, 0],
            null,
            [-2, 6, 150, 19, 0, 500, 50, 100, 20, 2, 0],
            [-2, 6, 100, 22, 0, 500, 50, 100, 20, 0, 0],
            [-2, 6, 200, 16, 0, 500, 50, 100, 20, 2, 0]
        ]],
        curves: {
            2: { 10: { kph: [null, 1, 1.2], exp: [null, 1, 1], rest: [null, null, null] } },
            12: { 10: { kph: [0.8, 1, 1.2], exp: [1, 1, 1], rest: [1.5, 1, 0.5] } }
        }
    };
}

function validTownWays() {
    return {
        header: { schema: 1, generator: 'scripts/generate-town-ways.js', revision: 'abc1234' },
        towns: {
            gludio: {
                spurs: [{ npc: 30001, points: [0, 0, 0, 100, 0, 0], toNpc: [] }]
            }
        },
        ways: {
            '0_0': {
                town: 'gludio',
                out: [0, 0, 0, 500, 0, 0],
                back: []
            }
        }
    };
}

async function main() {
    try {
        // 1. Committed repository tables pass strict structural verification.
        const repoResult = checkTables(path.join(__dirname, '..'), true);
        assert.deepStrictEqual(repoResult.errors, [], `committed repo tables must pass: ${repoResult.errors.join('; ')}`);
        assert(repoResult.fresh.includes('data/Bots/spot-reward-npcs.json'), 'spot-reward-npcs.json is valid');
        assert(repoResult.fresh.includes('data/Bots/town-ways.json'), 'town-ways.json is valid');

        // 2. Missing required runtime tables fail under --strict and warn locally off-CI.
        put('data/Bots/spot-reward-npcs.json', validSpotRewardCatalog());
        let res = runCheck(true);
        assert.strictEqual(res.status, 1, 'missing town-ways.json fails under --strict');
        assert.match(res.stderr, /error: Bot table data\/Bots\/town-ways\.json is missing/);
        res = runCheck(false);
        assert.strictEqual(res.status, 0, 'missing town-ways.json warns off CI');
        assert.match(res.stderr, /warning: Bot table data\/Bots\/town-ways\.json is missing/);

        // 3. Valid spot-reward-npcs + town-ways pass even when source files change (no source-hash coupling).
        put('data/Bots/town-ways.json', validTownWays());
        put('src/GameServer/Formulas.js', '// edited combat formula\n');
        put('data/Npcs/Rewards/rewards.json', '{"edited":true}\n');
        res = runCheck(true);
        assert.strictEqual(res.status, 0, `valid tables must pass after source edits: ${res.stderr}`);
        assert.match(res.stdout, /2 valid tables/);

        // 3b. Corrupt spot-reward-npcs structure fails immediately (negative controls paired with positive control above).
        const badCatalog = validSpotRewardCatalog();
        badCatalog.rows[0][1][0][1] = 0;
        put('data/Bots/spot-reward-npcs.json', badCatalog);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'non-positive NPC count in spot-reward-npcs must fail');
        assert.match(res.stderr, /malformed NPC entry at spot '0_0'/);

        const badArea = validSpotRewardCatalog();
        badArea.rows[0][4] = -10;
        put('data/Bots/spot-reward-npcs.json', badArea);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'negative spawnArea in spot-reward-npcs must fail');
        assert.match(res.stderr, /malformed spawnArea at spot '0_0'/);
        put('data/Bots/spot-reward-npcs.json', validSpotRewardCatalog());

        // 4. Optional offline hunt tables and optional spot-table.json are checked structurally when present.
        put('data/Bots/hunt/mobs.json', { header: { schema: 1, generator: 'scripts/hunt-tables/build.js', revision: 'abc1234' }, mobs: [] });
        res = runCheck(true);
        assert.strictEqual(res.status, 0, `valid hunt table passes: ${res.stderr}`);
        assert.match(res.stdout, /3 valid tables/);

        // 5. Corrupt optional spot-table structure fails immediately when present.
        const brokenSpot = validSpotTable();
        brokenSpot.rows[0][0][2] = -5;
        put('data/Bots/spot-table.json', brokenSpot);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'negative kph row must fail');
        assert.match(res.stderr, /invalid row at spot '0_0' cell 0/);

        const missingInputs = validSpotTable();
        delete missingInputs.header.inputs;
        put('data/Bots/spot-table.json', missingInputs);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'spot-table missing header.inputs must fail');
        assert.match(res.stderr, /invalid or missing header\.inputs/);

        const missingField = validSpotTable();
        missingField.rowFields = missingField.rowFields.filter(f => f !== 'busy');
        put('data/Bots/spot-table.json', missingField);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'spot-table missing required SpotValueTable field must fail');
        assert.match(res.stderr, /rowFields missing 'busy'/);

        const nonNumericLevel = validSpotTable();
        nonNumericLevel.spots[0][1] = null;
        put('data/Bots/spot-table.json', nonNumericLevel);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'spot with null level must fail');
        assert.match(res.stderr, /malformed spot entry at index 0/);
        put('data/Bots/spot-table.json', validSpotTable());

        // 6. Corrupt town-ways references, prototype names, or coordinates fail immediately.
        const brokenWays = validTownWays();
        brokenWays.ways['0_0'].town = 'toString';
        put('data/Bots/town-ways.json', brokenWays);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'prototype property name must not match towns map');
        assert.match(res.stderr, /malformed way for spot '0_0'/);

        const brokenSpur = validTownWays();
        brokenSpur.towns.gludio.spurs[0].toNpc = {};
        put('data/Bots/town-ways.json', brokenSpur);
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'non-array spur.toNpc must fail');
        assert.match(res.stderr, /malformed spur coordinates/);
        put('data/Bots/town-ways.json', validTownWays());

        // 7. Corrupt JSON fails immediately.
        put('data/Bots/hunt/mobs.json', '{not-json');
        res = runCheck(true);
        assert.strictEqual(res.status, 1, 'malformed JSON must fail');
        assert.match(res.stderr, /unreadable JSON/);
        fs.rmSync(path.join(root, 'data/Bots/hunt/mobs.json'));

        // 8. CLI flag validation: zero tolerance allowed, malformed/duplicate/unknown flags rejected, missing spot-table fails cleanly under --drift.
        assert.strictEqual(parseCliArgs(['--drift', '--max-drift=0', '--samples=1', '--hours=0.25'], {}).maxDrift, 0);
        assert.throws(() => parseCliArgs(['--drift', '--samples=0'], {}), /Invalid argument/);
        assert.throws(() => parseCliArgs(['--drift', '--samples=0.5'], {}), /Invalid argument/);
        assert.throws(() => parseCliArgs(['--drift', '--max-drift='], {}), /Invalid argument/);
        assert.throws(() => parseCliArgs(['--drift', '--max-drift=-1'], {}), /Invalid argument/);
        assert.throws(() => parseCliArgs(['--drift', '--max-drift', '10'], {}), /Unknown argument/);
        assert.throws(() => parseCliArgs(['--drift', '--samples=2', '--samples=3'], {}), /Duplicate argument/);
        fs.rmSync(path.join(root, 'data/Bots/spot-table.json'));
        res = runCheck(false, ['--drift']);
        assert.strictEqual(res.status, 1, '--drift off-CI must fail cleanly when spot-table.json is missing');
        assert.match(res.stderr, /Cannot measure --drift/);
    } finally {
        fs.rmSync(root, { recursive: true, force: true });
    }

    // 9. PriceAnchor computes live C/B/A/S anchors from DataCache without data/Bots/hunt/gear.json,
    // passes real worker_threads isolation (zero forbidden main-thread modules loaded),
    // pins default.ini x1 config, and covers kitPrice edge/invalidation/armor-set invariants.
    {
        const gearPath = path.resolve(__dirname, '../data/Bots/hunt/gear.json');
        const globalPath = path.resolve(__dirname, '../src/Global.js');
        const workerEnv = { ...process.env, L2NODE_CONFIG_FILE: path.resolve(__dirname, '../config/default.ini'), L2NODE_PROGRESSION_RATE: 'x1' };
        delete workerEnv.L2NODE_SHARED_CONFIG_FILE;
        const workerResult = await new Promise((resolve, reject) => {
            const worker = new Worker(`
                const { parentPort, workerData } = require('node:worker_threads');
                require(workerData.globalPath);
                const DataCache = invoke('GameServer/DataCache');
                DataCache.init();
                const PriceAnchor = invoke('GameServer/Bot/Economy/PriceAnchor');
                const Table = invoke('GameServer/Bot/AI/SpotValueTable');
                PriceAnchor.warmup();
                const anchors = { c: PriceAnchor.anchor(71), b: PriceAnchor.anchor(79), a: PriceAnchor.anchor(81), s: PriceAnchor.anchor(6364), ng: PriceAnchor.anchor(1) };
                const kits = { c: PriceAnchor.kitPrice('c'), b: PriceAnchor.kitPrice('b'), a: PriceAnchor.kitPrice('a'), s: PriceAnchor.kitPrice('s'), upperS: PriceAnchor.kitPrice('S') };
                const forbidden = ['Database.js', 'Network/', 'World.js', 'BotManager.js'];
                const forbiddenLoaded = Object.keys(require.cache).filter(k => forbidden.some(f => k.replace(/\\\\/g, '/').includes(f)));
                const gearLoaded = Boolean(require.cache[workerData.gearPath]);

                // Non-paid / invalid / prototype-key grades must short-circuit without touching Table.revision().
                const origRevision = Table.revision;
                let invalidRevCalls = 0;
                Table.revision = (...args) => { invalidRevCalls += 1; return origRevision(...args); };
                const invalidKits = ['d', 'none', 'invalid', 'toString', 'constructor', null, undefined].map(g => PriceAnchor.kitPrice(g));
                Table.revision = origRevision;

                // Synthetic DataCache checks: prototype rank guard, Infinity price ignored, negative stats clamped,
                // and ARMOR_SETS loop preserves immutable baseArmor (Wooden helm must not leak into Theca).
                const origItems = DataCache.items;
                const origRoles = Table.roles;
                const syntheticResults = {};
                try {
                    const mkItem = (selfId, name, kind, slot, rank, price, stats) => ({
                        selfId,
                        template: { name, kind, price },
                        etc: { slot, rank },
                        stats
                    });
                    // Pin to a single leather-armor dagger line ('8') so median === that class's exact kit.
                    // Use real obtainable IDs so ItemAcquisitionCatalog.hasSource() admits every piece into the pool.
                    Table.roles = () => ['8'];
                    DataCache.items = [
                        mkItem(90001, 'Proto Knife', 'Weapon.Knife', 7, 'toString', 100000, { pAtk: 100, atkSpd: 433, crit: 12 }),
                        mkItem(233, 'Inf Dark Screamer', 'Weapon.Knife', 7, 'c', Infinity, { pAtk: 9999, atkSpd: 433, crit: 12 }),
                        mkItem(224, 'Neg Stat Maingauche', 'Weapon.Knife', 7, 'c', 1000000, { pAtk: 100, atkSpd: 433, crit: -2000 }),
                        // Wooden Leather Set (23 chest, 2386 legs, 43 helm; pDefMul 1.02) vs Theca Leather Set (400 chest, 420 legs, 2436 boots; pDefMul 1.0524) + Best Helm 2417.
                        mkItem(23, 'Wooden Breastplate', 'Armor.Leather', 10, 'c', 1000000, { pDef: 150 }),
                        mkItem(2386, 'Wooden Gaiters', 'Armor.Leather', 11, 'c', 1000000, { pDef: 100 }),
                        mkItem(43, 'Wooden Helmet', 'Armor.Wear', 6, 'c', 210000, { pDef: 95 }),
                        mkItem(400, 'Theca Leather Armor', 'Armor.Leather', 10, 'c', 2000000, { pDef: 145 }),
                        mkItem(420, 'Theca Leather Gaiters', 'Armor.Leather', 11, 'c', 2000000, { pDef: 95 }),
                        mkItem(2436, 'Theca Leather Boots', 'Armor.Wear', 12, 'c', 300000, { pDef: 9 }),
                        mkItem(2417, 'Best Helm', 'Armor.Wear', 6, 'c', 1000000, { pDef: 100 })
                    ];
                    syntheticResults.protoAnchor = PriceAnchor.anchor(90001);
                    syntheticResults.cKit = PriceAnchor.kitPrice('c');
                    syntheticResults.emptyKit = (DataCache.items = [], PriceAnchor.kitPrice('c'));
                } finally {
                    Table.roles = origRoles;
                    DataCache.items = origItems;
                }
                // Cache invalidates cleanly back to real datapack.
                const restoredS = PriceAnchor.kitPrice('s');

                parentPort.postMessage({ anchors, kits, forbiddenLoaded, gearLoaded, invalidKits, invalidRevCalls, syntheticResults, restoredS });
            `, { eval: true, env: workerEnv, workerData: { gearPath, globalPath } });
            worker.once('message', resolve);
            worker.once('error', reject);
            worker.once('exit', code => {
                if (code !== 0) reject(new Error(`PriceAnchor worker exited ${code}`));
            });
        });
        assert.deepStrictEqual(workerResult.forbiddenLoaded, [], `PriceAnchor worker must not load main-only modules: ${workerResult.forbiddenLoaded.join(', ')}`);
        assert.strictEqual(workerResult.gearLoaded, false, 'PriceAnchor must not load data/Bots/hunt/gear.json');
        assert.deepStrictEqual(workerResult.invalidKits, [0, 0, 0, 0, 0, 0, 0], 'non-paid/invalid/prototype grades must return 0');
        assert.strictEqual(workerResult.invalidRevCalls, 0, 'non-paid/invalid grades must short-circuit without cache/revision churn');
        assert.strictEqual(workerResult.kits.upperS, workerResult.kits.s, 'uppercase grade normalizes cleanly');
        assert.strictEqual(workerResult.syntheticResults.protoAnchor, 0, 'prototype-key rank must return anchor 0');
        // Light-armor dagger line ('8') picks Neg Stat Maingauche (1M, Infinity Dark Screamer ignored) +
        // Theca set (2M+2M+300k) + Best Helm (1M) = 6,300,000. Without the immutable baseArmor fix,
        // Wooden's 210k helm would leak into Theca's remainder (5,510,000 instead of 6,300,000).
        assert.strictEqual(workerResult.syntheticResults.cKit, 6300000, `Expected Dagger + Theca + Best Helm (6300000), got ${workerResult.syntheticResults.cKit}`);
        assert.strictEqual(workerResult.syntheticResults.emptyKit, 0, 'empty DataCache.items returns kitPrice 0');
        // Exact numerical parity against gear-ladder reference kit prices
        // (includes unsealed Majestic/Tateossian necklaces after C4 mDef fix).
        const expectedKits = { c: 11100000, b: 24148000, a: 46940000, s: 84650000 };
        for (const [grade, expected] of Object.entries(expectedKits)) {
            assert.strictEqual(workerResult.kits[grade], expected, `PriceAnchor.kitPrice('${grade}') must match reference kit price ${expected}`);
        }
        assert.strictEqual(workerResult.restoredS, expectedKits.s, 'kitPrice cache must invalidate cleanly when DataCache.items is restored');
        // Numerical parity for C/B/A/S weapon anchors under pinned default.ini x1 (tolerance <= 5%, expected exact match).
        // S-grade baseline calibrated to canonical live Rust C4 evaluator (attackerView/defenderView + shot-kind + in-loop opening/vamp).
        const expectedAnchors = { c: 2290001, b: 13100000, a: 27000001, s: 165401745 };
        for (const [grade, expected] of Object.entries(expectedAnchors)) {
            const actual = workerResult.anchors[grade];
            const relErr = Math.abs(actual - expected) / expected;
            assert(relErr <= 0.05, `PriceAnchor ${grade}-grade anchor=${actual} drifted ${(relErr * 100).toFixed(2)}% from expected ${expected}`);
        }
        assert.strictEqual(workerResult.anchors.ng, 0, 'no-grade item anchor must be 0');
    }

    console.log('Bot tables structural check, CLI validation, and PriceAnchor worker independence passed');
}

main().catch(error => {
    console.error(error);
    process.exit(1);
});
