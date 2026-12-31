#!/usr/bin/env node

/**
 * Reproducible C4 parity-vector generator.
 *
 * Extracts the pre-cutover JS reference modules and their static data tables from
 * public git history (default commit 559c85a0b, the designated pre-cutover JS
 * reference; the formula-bearing modules below are unchanged at the final
 * pre-cutover commit b7df731ac except the base-stat dispatch covered by the caps
 * section), executes them with thin stubs, and writes the committed JSON vector
 * fixture consumed by the Rust parity tests in
 * crates/l2-server/tests/c4_parity_vectors.rs.
 *
 * The generator never calls the Rust implementation to compute an expected
 * value. Caps/brackets in the caps section encode public C4 reference rules.
 *
 * Usage:
 *   node verification/c4/gen-c4-parity-vectors.mjs [--ref 559c85a0b] [--out <file>]
 *
 * The generator is pinned to the designated pre-cutover JS reference 559c85a0b:
 * its Formulas.js is pure JS. The final pre-cutover commit moved base-stat and
 * skill helpers behind the native C4RulesNative addon, so other --ref values are
 * rejected rather than executed with silently different behavior.
 */

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const require = createRequire(import.meta.url);
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '..', '..');
const DEFAULT_REF = '559c85a0b';
const DEFAULT_OUT = path.join(REPO_ROOT, 'crates', 'l2-server', 'tests', 'fixtures', 'c4_parity_vectors.json');

const REFERENCE_FILES = [
    'src/GameServer/Formulas.js',
    'src/GameServer/Progression/MobExperience.js',
    'src/GameServer/Progression/ProgressionCap.js',
    'src/GameServer/Actor/PartyRewardMath.js',
    'src/GameServer/ProgressionRates.js',
    'src/GameServer/ClassProgression.js',
    'src/GameServer/Items/NpcSellRules.js',
    'data/Templates/class-vitals.json',
    'data/Templates/Experience/experience.json',
    'data/Npcs/c4_mobius_monsters.json',
    'src/GameServer/Progression/OverhitReward.js',
    'src/GameServer/Karma.js',
    'src/GameServer/PkDropPolicy.js',
    'src/GameServer/Items/C4BeginnerShots.js',
    'data/Templates/Items/items.json'
];

function parseArgs(argv) {
    const opts = { ref: DEFAULT_REF, out: DEFAULT_OUT };
    for (let i = 0; i < argv.length; i += 1) {
        const arg = argv[i];
        const next = () => {
            if (i + 1 >= argv.length) throw new Error('Missing value for ' + arg);
            i += 1;
            return argv[i];
        };
        if (arg === '--ref') opts.ref = next();
        else if (arg === '--out') opts.out = path.resolve(next());
        else if (arg === '-h' || arg === '--help') {
            console.log('Usage: node verification/c4/gen-c4-parity-vectors.mjs [--ref ' + DEFAULT_REF + '] [--out <file>]');
            process.exit(0);
        } else {
            throw new Error('Unknown option: ' + arg);
        }
    }
    if (opts.ref !== DEFAULT_REF) {
        throw new Error('Unsupported --ref ' + opts.ref + ': only the designated pre-cutover JS reference '
            + DEFAULT_REF + ' is supported. That reference keeps Formulas.js pure JS; the final pre-cutover '
            + 'commit moved base-stat and skill helpers behind the native C4RulesNative addon, which this '
            + 'dependency-free generator does not load.');
    }
    return opts;
}

function gitShow(ref, file) {
    return execFileSync('git', ['-C', REPO_ROOT, 'show', ref + ':' + file], {
        encoding: 'utf8',
        maxBuffer: 128 * 1024 * 1024
    });
}

function extractReference(ref) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-c4-parity-ref-'));
    for (const file of REFERENCE_FILES) {
        const target = path.join(dir, file);
        fs.mkdirSync(path.dirname(target), { recursive: true });
        fs.writeFileSync(target, gitShow(ref, file));
    }
    return dir;
}

function readJson(file) {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
}

function jsRound(value) {
    const n = Number(value);
    if (!Number.isFinite(n)) return 0;
    return Math.floor(n + 0.5);
}

// NpcSellRules.js pulls inventory/siege helpers at module load; npcBuyPrice itself
// is self-contained, so evaluate the extracted module with inert requires.
function evaluateWithStubRequires(file) {
    const source = fs.readFileSync(file, 'utf8');
    const module = { exports: {} };
    const sandbox = {
        module,
        exports: module.exports,
        require: () => ({}),
        console
    };
    vm.runInNewContext(source, sandbox, { filename: file });
    return module.exports;
}

// Evaluates a module with explicit require overrides and extra sandbox globals.
function evaluateWithOverrides(file, requireOverrides, extraGlobals = {}) {
    const source = fs.readFileSync(file, 'utf8');
    const module = { exports: {} };
    const sandbox = {
        module,
        exports: module.exports,
        require: (spec) => (Object.prototype.hasOwnProperty.call(requireOverrides, spec) ? requireOverrides[spec] : {}),
        console,
        ...extraGlobals
    };
    vm.runInNewContext(source, sandbox, { filename: file });
    return module.exports;
}
// Public C4 reference rules encoded here as independent expectations (not computed
// from the Rust implementation). See the caps section provenance note.
function c4WeightPenaltyGrade(load, maxLoad) {
    if (maxLoad === 0 || load === 0) return 0;
    if (load >= maxLoad) return 4;
    if (load * 5 >= maxLoad * 4) return 3;
    if (load * 3 >= maxLoad * 2) return 2;
    if (load * 2 >= maxLoad) return 1;
    return 0;
}

function c4WeightRunSpdPct(grade) {
    return grade === 0 || grade === 1 ? 100 : grade === 2 || grade === 3 ? 50 : 0;
}

function c4WeightRegenPct(grade) {
    return grade === 0 ? 100 : grade <= 3 ? 50 : 10;
}

function c4DeathExpLossBps(level, quarterPenalty) {
    const base = level <= 19 ? 1000 : level <= 39 ? 700 : 400;
    return quarterPenalty ? Math.floor(base / 4) : base;
}

function c4ServitorExpPenaltyPct(skillId) {
    if (skillId >= 1331 && skillId <= 1333) return 5;
    if (skillId >= 1276 && skillId <= 1278) return 10;
    if ([25, 283, 1129, 1334].includes(skillId)) return 15;
    if ([301, 1111, 1128, 1226].includes(skillId)) return 30;
    if ([1154, 1225, 1227, 1228].includes(skillId)) return 90;
    return 0;
}

// Canonical C4 physical hit chance (cube-root curve, positional multipliers
// front 1.0 / side 1.2 / behind 1.3, elevation bonus on dz = target_z - actor_z
// = -zDiff, no global night hit penalty, clamped to [0.30, 0.98]).
function c4HitChance(accuracy, evasion, context = {}, zDiff = 0) {
    const acc = Number.isFinite(Number(accuracy)) ? Number(accuracy) : 0;
    const eva = Number.isFinite(Number(evasion)) ? Number(evasion) : 0;
    const d = Math.max(0, (eva - 23.595812471552115 - acc) * -26811.9);
    const base = Math.cbrt(d) + 5;
    const locBonus = context.behind ? 1.3 : (context.front ? 1.0 : 1.2);
    const dz = Number.isFinite(Number(zDiff)) ? -Number(zDiff) : 0;
    let heightBonus;
    if (dz <= -1100) heightBonus = 0;
    else if (dz <= -300) heightBonus = (dz * 0.125 + 37.5) / 100 + 1;
    else if (dz <= 100) heightBonus = 1;
    else if (dz <= 500) heightBonus = (dz * -0.25 + 25) / 100 + 1;
    else heightBonus = 0;
    if (heightBonus === 0) return 0.3;
    const rawPermille = heightBonus * locBonus * base * 10;
    if (!(rawPermille > 0)) return 0.3;
    return Math.min(980, Math.max(300, rawPermille)) / 1000;
}

function main() {
    const opts = parseArgs(process.argv.slice(2));
    const refDir = extractReference(opts.ref);
    const cleanup = () => {
        try { fs.rmSync(refDir, { recursive: true, force: true }); } catch (_) { /* best effort */ }
    };
    try {
        const experience = readJson(path.join(refDir, 'data', 'Templates', 'Experience', 'experience.json'));
        const mobs = readJson(path.join(refDir, 'data', 'Npcs', 'c4_mobius_monsters.json'));
        const gremlin = mobs.find((npc) => npc && npc.selfId === 5198);
        if (!gremlin) throw new Error('Gremlin (5198) missing from reference mob data');
        // Real level>1 reward rows store a level-squared EXP coefficient (for
        // example Blade Stakato level 41 x 1.251041046996 = 2103), so they pin
        // the hot-path base reward formula that a Gremlin-only test cannot.
        const realDataMobs = [794, 798].map((selfId) => {
            const npc = mobs.find((row) => row && row.selfId === selfId);
            if (!npc) throw new Error('reference mob ' + selfId + ' missing from mob data');
            return {
                selfId,
                name: npc.template.name,
                npcLevel: npc.template.level,
                rewardExp: npc.rewards.exp,
                rewardSp: npc.rewards.sp
            };
        });

        delete process.env.L2NODE_PROGRESSION_RATE;
        global.options = {
            default: {
                General: {
                    maxLevel: 78,
                    progressionPreset: 'x1',
                    expRate: 1,
                    spRate: 1,
                    adenaRate: 1,
                    dropChanceRate: 1,
                    epicDropChanceRate: 1,
                    spoilRate: 1
                }
            }
        };
        const ClassProgression = require(path.join(refDir, 'src', 'GameServer', 'ClassProgression.js'));
        global.invoke = (name) => {
            if (name === 'GameServer/DataCache') return { experience };
            if (name === 'GameServer/ClassProgression') return ClassProgression;
            throw new Error('Unexpected invoke in vector generator: ' + name);
        };
        global.utils = {
            sqrt: Math.sqrt,
            oneFromSpan: (low, high) => low + Math.floor(Math.random() * (high - low + 1))
        };
        global.path = { actor: 'actor' };

        const Formulas = require(path.join(refDir, 'src', 'GameServer', 'Formulas.js'));
        const MobExperience = require(path.join(refDir, 'src', 'GameServer', 'Progression', 'MobExperience.js'));
        const ProgressionCap = require(path.join(refDir, 'src', 'GameServer', 'Progression', 'ProgressionCap.js'));
        const PartyRewardMath = require(path.join(refDir, 'src', 'GameServer', 'Actor', 'PartyRewardMath.js'));
        const ProgressionRates = require(path.join(refDir, 'src', 'GameServer', 'ProgressionRates.js'));
        const NpcSellRules = evaluateWithStubRequires(path.join(refDir, 'src', 'GameServer', 'Items', 'NpcSellRules.js'));
        const OverhitReward = evaluateWithStubRequires(path.join(refDir, 'src', 'GameServer', 'Progression', 'OverhitReward.js'));
        const Karma = evaluateWithStubRequires(path.join(refDir, 'src', 'GameServer', 'Karma.js'));
        const C4BeginnerShots = evaluateWithStubRequires(path.join(refDir, 'src', 'GameServer', 'Items', 'C4BeginnerShots.js'));
        const starterItemsSource = readJson(path.join(refDir, 'data', 'Templates', 'Items', 'items.json'));
        const pkDropGlobal = { options: { default: { General: { pkDeathDropChance: 0.7 } } } };
        const PkDropPolicy = evaluateWithOverrides(path.join(refDir, 'src', 'GameServer', 'PkDropPolicy.js'), {
            './Items/C4BeginnerShots': C4BeginnerShots,
            './Knowledge/StarterItemCatalog': {
                importIds: (source) => new Set(source.flatMap((row) => row.items.map((item) => Number(item.selfId))))
            },
            '../../data/Templates/Items/items.json': starterItemsSource
        }, { global: pkDropGlobal });

        const setRates = ({ expRate = 1, spRate = 1, adenaRate = 1, dropChanceRate = 1, epicDropChanceRate = 1, spoilRate = 1 } = {}) => {
            global.options.default.General = {
                maxLevel: 78,
                progressionPreset: 'x1',
                expRate,
                spRate,
                adenaRate,
                dropChanceRate,
                epicDropChanceRate,
                spoilRate
            };
            ProgressionRates.reset();
            return ProgressionRates.profile();
        };

        const setQuestRates = (preset, reward, expRate, spRate) => {
            const general = {
                maxLevel: 78,
                progressionPreset: preset,
                expRate: 1,
                spRate: 1,
                adenaRate: 1,
                dropChanceRate: 1,
                epicDropChanceRate: 1,
                spoilRate: 1,
                questRewardRate: reward
            };
            if (expRate !== null && expRate !== undefined) general.questExpRate = expRate;
            if (spRate !== null && spRate !== undefined) general.questSpRate = spRate;
            global.options.default.General = general;
            ProgressionRates.reset();
            return ProgressionRates.profile();
        };
        // ------------------------------------------------------------------
        // EXP vectors
        // ------------------------------------------------------------------
        const gapCases = [
            [1, 1], [5, 1], [6, 1], [7, 1], [10, 1], [20, 1], [20, 20], [40, 20], [78, 40], [78, 78], [1, 20]
        ];
        const acquiredCases = [
            { npcLevel: 1, rewardExp: 29, rewardSp: 2 },
            { npcLevel: 5, rewardExp: 100, rewardSp: 10 },
            { npcLevel: 10, rewardExp: 100, rewardSp: 10 },
            { npcLevel: 20, rewardExp: 100, rewardSp: 10 },
            { npcLevel: 40, rewardExp: 1000, rewardSp: 100 },
            { npcLevel: 70, rewardExp: 5000, rewardSp: 500 },
            { npcLevel: 78, rewardExp: 10000, rewardSp: 1000 }
        ].concat(realDataMobs.map((mob) => ({
            npcLevel: mob.npcLevel,
            rewardExp: mob.rewardExp,
            rewardSp: mob.rewardSp
        })));
        const acquiredExp = acquiredCases.map((c) => ({
            npcLevel: c.npcLevel,
            rewardExp: c.rewardExp,
            rewardSp: c.rewardSp,
            acquiredExp: Formulas.calcAcquiredExp(c.npcLevel, c.rewardExp)
        }));
        const mobRewards = [];
        for (const c of acquiredExp) {
            const killerLevels = c.npcLevel === 1
                ? [1, 5, 6, 7, 10, 20, 40]
                : [c.npcLevel, Math.min(78, c.npcLevel + 5), Math.min(78, c.npcLevel + 6), Math.min(78, c.npcLevel + 20), 78];
            for (const killerLevel of killerLevels) {
                const expected = MobExperience.rewards(c.acquiredExp, c.rewardSp, killerLevel, c.npcLevel);
                mobRewards.push({
                    label: 'mob' + c.npcLevel + '_killer' + killerLevel,
                    exp: c.acquiredExp,
                    sp: c.rewardSp,
                    killerLevel,
                    npcLevel: c.npcLevel,
                    expectedExp: expected.exp,
                    expectedSp: expected.sp
                });
            }
        }
        mobRewards.push({ label: 'zero_rewards', exp: 0, sp: 0, killerLevel: 1, npcLevel: 1, expectedExp: 0, expectedSp: 0 });
        mobRewards.push({ label: 'negative_rewards_clamped', exp: -5, sp: -2, killerLevel: 1, npcLevel: 1, expectedExp: 0, expectedSp: 0 });

        const soloCases = [
            { label: 'gremlin_l1_x1', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1 },
            { label: 'gremlin_l1_x50_expRate2', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 100, spRate: 100, expMul: 1 },
            { label: 'gremlin_l1_killer_l20_x1', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 20, expRate: 1, spRate: 1, expMul: 1 },
            { label: 'gremlin_l1_killer_l20_x100', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 20, expRate: 100, spRate: 100, expMul: 1 },
            { label: 'mob_l20_reward100_killer_l20_x1', npcLevel: 20, rewardExp: 100, rewardSp: 10, killerLevel: 20, expRate: 1, spRate: 1, expMul: 1 },
            { label: 'mob_l20_reward100_killer_l40_x1', npcLevel: 20, rewardExp: 100, rewardSp: 10, killerLevel: 40, expRate: 1, spRate: 1, expMul: 1 },
            { label: 'mob_l20_reward100_killer_l40_x100', npcLevel: 20, rewardExp: 100, rewardSp: 10, killerLevel: 40, expRate: 100, spRate: 100, expMul: 1 }
        ].concat(realDataMobs.flatMap((mob) => [
            {
                label: 'real_mob' + mob.selfId + '_l' + mob.npcLevel + '_x1',
                npcLevel: mob.npcLevel,
                rewardExp: mob.rewardExp,
                rewardSp: mob.rewardSp,
                killerLevel: mob.npcLevel,
                expRate: 1,
                spRate: 1,
                expMul: 1
            },
            {
                label: 'real_mob' + mob.selfId + '_l' + mob.npcLevel + '_killer_l78_x1',
                npcLevel: mob.npcLevel,
                rewardExp: mob.rewardExp,
                rewardSp: mob.rewardSp,
                killerLevel: 78,
                expRate: 1,
                spRate: 1,
                expMul: 1
            }
        ]));
        const soloKill = soloCases.map((c) => {
            const profile = setRates({ expRate: c.expRate, spRate: c.spRate });
            const acquired = Formulas.calcAcquiredExp(c.npcLevel, c.rewardExp);
            const reward = MobExperience.rewards(acquired, c.rewardSp, c.killerLevel, c.npcLevel);
            const shares = PartyRewardMath.sharesForLevels([c.killerLevel], reward.exp, reward.sp);
            const share = shares[0];
            const grantedExp = Math.max(0, jsRound(share.exp * profile.exp * c.expMul));
            const grantedSp = Math.max(0, jsRound(share.sp * profile.sp));
            return {
                label: c.label,
                npcLevel: c.npcLevel,
                rewardExp: c.rewardExp,
                rewardSp: c.rewardSp,
                killerLevel: c.killerLevel,
                expRate: c.expRate,
                spRate: c.spRate,
                expMul: c.expMul,
                acquiredExp: acquired,
                preRateExp: reward.exp,
                preRateSp: reward.sp,
                shareExp: share.exp,
                shareSp: share.sp,
                grantedExp,
                grantedSp
            };
        });

        const configs = {
            default: { General: { maxLevel: 78 }, Progression: { contentCap: 78 } },
            contentCap40: { General: { maxLevel: 78 }, Progression: { contentCap: 40 } }
        };
        const capConfigs = Object.entries(configs).map(([name, config]) => ({
            name,
            maxLevel: config.General.maxLevel,
            contentCap: config.Progression.contentCap,
            effectiveLevelCap: ProgressionCap.effectiveLevelCap(config),
            maxAllowedExp: ProgressionCap.maximumAllowedExperience(config, experience)
        }));
        const maxAllowed = ProgressionCap.maximumAllowedExperience(configs.default, experience);
        const levelForExperienceCases = [
            { totalExp: 0, fallback: 1, config: 'default' },
            { totalExp: 67, fallback: 1, config: 'default' },
            { totalExp: 68, fallback: 1, config: 'default' },
            { totalExp: 79, fallback: 1, config: 'default' },
            { totalExp: 362, fallback: 1, config: 'default' },
            { totalExp: 363, fallback: 1, config: 'default' },
            { totalExp: 1168, fallback: 1, config: 'default' },
            { totalExp: 50, fallback: 5, config: 'default' },
            { totalExp: maxAllowed, fallback: 1, config: 'default' },
            { totalExp: maxAllowed + 100, fallback: 1, config: 'default' },
            { totalExp: 999999999999, fallback: 1, config: 'default' },
            { totalExp: 1000000, fallback: 1, config: 'contentCap40' },
            { totalExp: 2099275833, fallback: 1, config: 'contentCap40' }
        ].map((c) => ({
            ...c,
            expectedLevel: ProgressionCap.levelForExperience(c.totalExp, c.fallback, configs[c.config], experience)
        }));
        const applyAwardCases = [
            { currentExp: 0, requestedExp: 29, config: 'default' },
            { currentExp: 50, requestedExp: 29, config: 'default' },
            { currentExp: 67, requestedExp: 29, config: 'default' },
            { currentExp: 68, requestedExp: 29, config: 'default' },
            { currentExp: maxAllowed - 10, requestedExp: 100, config: 'default' },
            { currentExp: maxAllowed, requestedExp: 100, config: 'default' },
            { currentExp: 0, requestedExp: 0, config: 'default' },
            { currentExp: 0, requestedExp: -5, config: 'default' },
            { currentExp: 1000000, requestedExp: 500000, config: 'contentCap40' }
        ].map((c) => ({
            ...c,
            ...ProgressionCap.applyAward(c.currentExp, c.requestedExp, configs[c.config], experience)
        }));
        const clampLevelCases = [
            { level: -5, config: 'default' },
            { level: 0, config: 'default' },
            { level: 1, config: 'default' },
            { level: 50, config: 'default' },
            { level: 78, config: 'default' },
            { level: 100, config: 'default' },
            { level: 40, config: 'contentCap40' },
            { level: 41, config: 'contentCap40' }
        ].map((c) => ({ ...c, expectedLevel: ProgressionCap.clampLevel(c.level, configs[c.config]) }));

        const partyCases = [
            [20, 20], [20, 30], [20, 1], [1, 1, 1], [20, 20, 20], [10, 20, 30, 40, 50, 60, 70, 78],
            [78], [], [1, 2, 3, 4, 5, 6, 7, 8, 9], [40, 40, 1, 40]
        ];
        const partyCutoff = partyCases.map((levels) => {
            const valid = PartyRewardMath.validMemberIndexes(levels);
            return { levels, validIndexes: valid, sharesAll: valid.length === levels.length };
        });
        const partyShares = [
            { levels: [20, 20], exp: 100, sp: 20 },
            { levels: [20, 30], exp: 130, sp: 26 },
            { levels: [20, 1], exp: 100, sp: 20 },
            { levels: [10, 20, 30, 40, 50, 60, 70, 78], exp: 1000, sp: 100 },
            { levels: [40, 40, 1, 40], exp: 200, sp: 20 }
        ].map((c) => ({ ...c, shares: PartyRewardMath.sharesForLevels(c.levels, c.exp, c.sp) }));
        setRates();

        const expSection = {
            gremlin: {
                selfId: 5198,
                name: gremlin.template.name,
                level: gremlin.template.level,
                rewardExp: gremlin.rewards.exp,
                rewardSp: gremlin.rewards.sp,
                c4ReferenceAcquireRate: 29.39,
                c4ReferenceNote: 'The C4 reference sample for Gremlin 5198 lists acquire_exp_rate 29.39, while the JS reference reward row stores exp 29. The JS formula level^2 * reward uses 29, so both round to 29 solo at x1; x50 with expRate 2.0 gives 2900 from the JS value.'
            },
            realDataMobs,
            gapFactor: gapCases.map(([killerLevel, npcLevel]) => ({
                killerLevel,
                npcLevel,
                factor: MobExperience.gapFactor(killerLevel - npcLevel)
            })),
            acquiredExp,
            mobRewards,
            soloKill,
            table: experience.slice(0, 78).map((threshold, index) => ({ level: index + 1, threshold })),
            progressionCap: {
                configs: capConfigs,
                levelForExperience: levelForExperienceCases,
                applyAward: applyAwardCases,
                clampLevel: clampLevelCases
            },
            party: {
                bonus: Array.from({ length: 9 }, (_, index) => ({ members: index + 1, bonus: PartyRewardMath.partyBonus(index + 1) })),
                cutoff: partyCutoff,
                shares: partyShares
            }
        };

        // ------------------------------------------------------------------
        // TON14/L2Solo#286 overhit EXP, TON14/L2Solo#275 quest reward scaling,
        // TON14/L2Solo#274 death EXP loss, TON14/L2Solo#286/#274 karma,
        // TON14/L2Solo#274 PK death drop.
        // ------------------------------------------------------------------
        const overhitCases = [
            { label: 'gremlin_x1_full_overkill', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 50, targetMaxHp: 100 },
            { label: 'gremlin_x1_ineligible', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1, overhitEligible: false, overhitDamage: 50, targetMaxHp: 100 },
            { label: 'gremlin_x1_zero_overkill', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 0, targetMaxHp: 100 },
            { label: 'gremlin_x1_zero_max_hp', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 100, targetMaxHp: 0 },
            { label: 'gremlin_x1_ratio_0_125', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 25, targetMaxHp: 200 },
            { label: 'gremlin_x1_ratio_capped', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 400, targetMaxHp: 10 },
            { label: 'gremlin_x50_expRate2', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 2, spRate: 2, expMul: 1, overhitEligible: true, overhitDamage: 50, targetMaxHp: 100, preset: 'x50' },
            { label: 'gremlin_grade_penalty_0_22', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 1, expRate: 1, spRate: 1, expMul: 0.22, overhitEligible: true, overhitDamage: 50, targetMaxHp: 100 },
            { label: 'stakato_l41_overhit', npcLevel: 41, rewardExp: 1.251041046996, rewardSp: 137, killerLevel: 41, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 5000, targetMaxHp: 2000 },
            { label: 'stakato_l41_no_overhit', npcLevel: 41, rewardExp: 1.251041046996, rewardSp: 137, killerLevel: 41, expRate: 1, spRate: 1, expMul: 1, overhitEligible: false, overhitDamage: 5000, targetMaxHp: 2000 },
            { label: 'gremlin_l20_killer_gap_and_overhit', npcLevel: 1, rewardExp: 29, rewardSp: 2, killerLevel: 20, expRate: 1, spRate: 1, expMul: 1, overhitEligible: true, overhitDamage: 50, targetMaxHp: 100 }
        ];
        const overhitVectors = overhitCases.map((c) => {
            global.options.default.General = {
                maxLevel: 78,
                progressionPreset: c.preset || 'x1',
                expRate: c.expRate,
                spRate: c.spRate,
                adenaRate: 1,
                dropChanceRate: 1,
                epicDropChanceRate: 1,
                spoilRate: 1
            };
            ProgressionRates.reset();
            const profile = ProgressionRates.profile();
            const acquired = Formulas.calcAcquiredExp(c.npcLevel, c.rewardExp);
            const gap = MobExperience.rewards(acquired, c.rewardSp, c.killerLevel, c.npcLevel);
            const overhit = OverhitReward.resolveContext({
                overHitEligible: c.overhitEligible,
                overhitDamage: c.overhitDamage,
                targetMaxHp: c.targetMaxHp
            }, gap.exp);
            const share = PartyRewardMath.sharesForLevels([c.killerLevel], overhit.adjustedExp, gap.sp)[0];
            return {
                label: c.label,
                npcLevel: c.npcLevel,
                rewardExp: c.rewardExp,
                rewardSp: c.rewardSp,
                killerLevel: c.killerLevel,
                expRate: c.expRate,
                spRate: c.spRate,
                expMul: c.expMul,
                preset: c.preset || 'x1',
                overhitEligible: c.overhitEligible,
                overhitDamage: c.overhitDamage,
                targetMaxHp: c.targetMaxHp,
                acquiredExp: acquired,
                gapExp: gap.exp,
                gapSp: gap.sp,
                outcomeEligible: overhit.eligible,
                bonusRatio: overhit.bonusRatio,
                bonusExp: overhit.bonusExp,
                adjustedExp: overhit.adjustedExp,
                shareExp: share.exp,
                shareSp: share.sp,
                grantedExp: Math.max(0, jsRound(share.exp * profile.exp * c.expMul)),
                grantedSp: Math.max(0, jsRound(share.sp * profile.sp))
            };
        });
        setRates();

        const questProfileCases = [
            { name: 'x1_default', preset: 'x1', reward: 1, exp: null, sp: null },
            { name: 'x10_preset', preset: 'x10', reward: 1, exp: null, sp: null },
            { name: 'x1_reward2', preset: 'x1', reward: 2, exp: null, sp: null },
            { name: 'x10_specific_rates', preset: 'x10', reward: 2, exp: 3, sp: 4 },
            { name: 'x50_custom_rates', preset: 'x50', reward: 0.5, exp: 1.5, sp: 2.5 },
            { name: 'x1_zero_exp_rate', preset: 'x1', reward: 1, exp: 0, sp: null },
            { name: 'x1_reward4_sp2', preset: 'x1', reward: 4, exp: null, sp: 2 },
            { name: 'unknown_preset_falls_back_x1', preset: 'custom', reward: 3, exp: null, sp: null }
        ];
        const questRateProfiles = questProfileCases.map((c) => {
            const profile = setQuestRates(c.preset, c.reward, c.exp, c.sp);
            return {
                name: c.name,
                progressionPreset: c.preset,
                questRewardRate: c.reward,
                questExpRate: c.exp,
                questSpRate: c.sp,
                expectedQuestExp: profile.questExp,
                expectedQuestSp: profile.questSp
            };
        });
        const questRewardCases = [
            { label: 'x1_2000_10', preset: 'x1', reward: 1, exp: null, sp: null, expMul: 1, stepExp: 2000, stepSp: 10 },
            { label: 'x10_specific_exp_mul', preset: 'x10', reward: 2, exp: 3, sp: 4, expMul: 0.22, stepExp: 1000, stepSp: 10 },
            { label: 'x1_grade_penalty', preset: 'x1', reward: 1, exp: null, sp: null, expMul: 0.22, stepExp: 2000, stepSp: 0 },
            { label: 'x1_half_rounding', preset: 'x1', reward: 0.5, exp: null, sp: null, expMul: 1, stepExp: 11, stepSp: 11 },
            { label: 'x1_negative_steps', preset: 'x1', reward: 1, exp: null, sp: null, expMul: 1, stepExp: -5, stepSp: -5 },
            { label: 'x1_zero_rates', preset: 'x1', reward: 0, exp: null, sp: null, expMul: 1, stepExp: 2000, stepSp: 10 },
            { label: 'x10_large', preset: 'x10', reward: 1, exp: null, sp: null, expMul: 1, stepExp: 1000000000, stepSp: 50 }
        ];
        const questRewardVectors = questRewardCases.map((c) => {
            const profile = setQuestRates(c.preset, c.reward, c.exp, c.sp);
            return {
                label: c.label,
                stepExp: c.stepExp,
                stepSp: c.stepSp,
                progressionPreset: c.preset,
                questRewardRate: c.reward,
                questExpRate: c.exp,
                questSpRate: c.sp,
                expMul: c.expMul,
                effectiveQuestExp: profile.questExp,
                effectiveQuestSp: profile.questSp,
                expectedExp: Math.max(0, jsRound(c.stepExp * profile.questExp * c.expMul)),
                expectedSp: Math.max(0, jsRound(c.stepSp * profile.questSp))
            };
        });
        setRates();

        const deathLossCases = [
            [1, 78, false], [1, 78, true], [4, 78, false], [5, 78, false],
            [10, 78, false], [10, 78, true], [15, 78, false], [19, 78, false],
            [20, 78, false], [20, 78, true], [25, 78, false], [39, 78, false],
            [40, 78, false], [40, 78, true], [50, 78, false], [76, 78, false],
            [78, 78, false], [78, 78, true],
            [10, 15, false], [14, 15, false], [15, 15, false], [15, 15, true], [20, 15, false],
            [10, 50, true], [50, 50, false], [60, 50, false]
        ];
        const deathLoss = deathLossCases.map(([level, maxLevel, quarterPenalty]) => {
            const interval = level >= maxLevel
                ? Math.max(0, Number(experience[maxLevel - 1] || 0) - Number(experience[maxLevel - 2] || 0))
                : Math.max(0, Number(experience[level] || 0) - Number(experience[level - 1] || 0));
            const percent = c4DeathExpLossBps(level, quarterPenalty) / 100;
            return {
                level,
                maxLevel,
                quarterPenalty,
                interval,
                expectedLoss: Math.max(0, Math.round(interval * percent / 100))
            };
        });

        const karmaIncreaseByLevel = [
            0.772184315, 0.772184315, 2.069377971, 2.315085083, 2.467800843, 2.514219611, 2.510075822, 2.532083418,
            2.473028945, 2.377178509, 2.285526643, 2.654635163, 2.963434737, 3.266100461, 3.561112664, 3.847320291,
            4.123878064, 4.390194136, 4.645886341, 4.890745518, 5.124704707, 6.97914069, 7.270620642, 7.548951721,
            7.81438302, 8.067235867, 8.307889422, 8.536768399, 8.754332624, 8.961068152, 9.157479758, 11.41901707,
            11.64989746, 11.87007991, 12.08015809, 12.28072687, 12.47237891, 12.65570177, 12.83127553, 12.99967093,
            13.16144786, 15.6563607, 15.84513182, 16.02782135, 16.20501182, 16.37727218, 16.54515749, 16.70920885,
            16.86995336, 17.02790439, 17.18356182, 19.85792061, 20.04235517, 20.22556446, 20.40806338, 20.59035551,
            20.77293378, 20.95628115, 21.1408714, 21.3271699, 21.51563446, 24.3895427, 24.61486587, 24.84389213,
            25.07711247, 25.31501442, 25.55808296, 25.80680152, 26.06165297, 26.32312062, 26.59168923, 26.86784604,
            27.15208178, 27.44489172, 27.74677676, 28.05824444, 28.37981005, 28.71199773, 29.05534154, 29.41038662,
            29.77769028
        ];
        const c4KarmaWash = (exp, level = 1) => {
            const lv = Math.min(80, Math.max(1, Math.trunc(level)));
            return Math.max(0, Math.floor((Math.abs(exp) / karmaIncreaseByLevel[lv]) / 15));
        };
        const c4PkKillKarma = (actorPk) => {
            const pk = Math.min(10000, Math.max(0, Math.max(0, actorPk) + 1));
            if (pk < 100) return Math.trunc(((pk - 1) * 0.5 + 1.0) * 240.0);
            if (pk < 180) return Math.trunc(((pk + 1) * 0.125 + 37.5) * 240.0);
            return 14400;
        };
        const karmaWash = [0, 1, 259, 260, 519, 977, 2297, 100000, -260, -519].map((exp) => ({
            exp,
            expectedWash: c4KarmaWash(exp, 1)
        }));
        const karmaLost = [
            [0, 2297], [-5, 2297], [500, 2297], [5, 2297], [500, 0], [10000, 2600000]
        ].map(([karma, exp]) => ({
            karma,
            exp,
            expectedLost: karma <= 0 ? 0 : Math.min(karma, c4KarmaWash(exp, 1))
        }));
        const karmaPkKill = [
            [0, 10, 10], [1, 10, 10], [2, 10, 10], [3, 10, 10], [4, 10, 10], [5, 10, 10],
            [0, 50, 10], [0, 50, 60], [0, 1, 60], [100, 78, 1], [-3, 10, 10]
        ].map(([actorPk, actorLevel, victimLevel]) => ({
            actorPk,
            actorLevel,
            victimLevel,
            expected: c4PkKillKarma(actorPk)
        }));

        const starterIds = Array.from(new Set(
            starterItemsSource.flatMap((row) => row.items.map((item) => Number(item.selfId)))
        )).sort((a, b) => a - b);
        const pkDropChanceVectors = [
            { equipped: false, kind: 'Other.None' },
            { equipped: true, kind: 'Weapon.Sword' },
            { equipped: true, kind: 'Armor.Wear' },
            { equipped: false, kind: 'Weapon.Sword' }
        ].map((c) => ({
            ...c,
            expected: PkDropPolicy.chance({ selfId: 1, kind: c.kind, equipped: c.equipped })
        }));
        const pkDropEligibilityCases = [
            { label: 'regular_potion', selfId: 1060, kind: 'Other.Potion', equipped: false, amount: 1 },
            { label: 'regular_weapon', selfId: 1001, kind: 'Weapon.Sword', equipped: true, amount: 1 },
            { label: 'adena_excluded', selfId: 57, kind: 'Other.None', equipped: false, amount: 100 },
            { label: 'id_5575_excluded', selfId: 5575, kind: 'Other.None', equipped: false, amount: 1 },
            { label: 'starter_excluded', selfId: 10, kind: 'Weapon.Knife', equipped: true, amount: 1 },
            { label: 'beginner_shot_excluded', selfId: 5789, kind: 'Other.Shot', equipped: false, amount: 10 },
            { label: 'hero_jewel_excluded', selfId: 6611, kind: 'Armor.Jewel', equipped: true, amount: 1 },
            { label: 'quest_kind_excluded', selfId: 2001, kind: 'Other.Quest', equipped: false, amount: 1 },
            { label: 'shadow_kind_excluded', selfId: 2002, kind: 'Armor.Shadow', equipped: false, amount: 1 },
            { label: 'zero_amount', selfId: 2003, kind: 'Other.Potion', equipped: false, amount: 0 }
        ];
        const pkDropEligibility = pkDropEligibilityCases.map((c) => ({
            ...c,
            expectedEligible: PkDropPolicy.eligible({
                selfId: c.selfId,
                kind: c.kind,
                equipped: c.equipped,
                amount: c.amount
            })
        }));
        const pkDropPlanCases = [
            {
                label: 'bag_items_and_excluded',
                dropChance: 0.7,
                candidates: [
                    { selfId: 1060, kind: 'Other.Potion', equipped: false, amount: 2 },
                    { selfId: 1835, kind: 'Other.Shot', equipped: false, amount: 1 },
                    { selfId: 57, kind: 'Other.None', equipped: false, amount: 100 },
                    { selfId: 5789, kind: 'Other.Shot', equipped: false, amount: 10 }
                ],
                rolls: [0.69, 0.49, 0.5, 0.0]
            },
            {
                label: 'global_roll_fails',
                dropChance: 0.7,
                candidates: [
                    { selfId: 1060, kind: 'Other.Potion', equipped: false, amount: 2 },
                    { selfId: 1835, kind: 'Other.Shot', equipped: false, amount: 1 }
                ],
                rolls: [0.7, 0.0, 0.0]
            },
            {
                label: 'weapon_armor_bag_chances',
                dropChance: 1,
                candidates: [
                    { selfId: 1001, kind: 'Weapon.Sword', equipped: true, amount: 1 },
                    { selfId: 1002, kind: 'Armor.Wear', equipped: true, amount: 1 },
                    { selfId: 1003, kind: 'Other.None', equipped: false, amount: 1 }
                ],
                rolls: [0.0, 0.09, 0.1, 0.39]
            },
            {
                label: 'weapon_armor_bag_boundaries',
                dropChance: 1,
                candidates: [
                    { selfId: 1001, kind: 'Weapon.Sword', equipped: true, amount: 1 },
                    { selfId: 1002, kind: 'Armor.Wear', equipped: true, amount: 1 },
                    { selfId: 1003, kind: 'Other.None', equipped: false, amount: 1 }
                ],
                rolls: [0.0, 0.1, 0.4, 0.5]
            },
            {
                label: 'max_five_drops',
                dropChance: 1,
                candidates: Array.from({ length: 12 }, (_, index) => ({
                    selfId: 3000 + index, kind: 'Other.Potion', equipped: false, amount: 1
                })),
                rolls: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
            },
            {
                label: 'drop_chance_zero',
                dropChance: 0,
                candidates: [{ selfId: 1060, kind: 'Other.Potion', equipped: false, amount: 1 }],
                rolls: [0.0, 0.0]
            },
            {
                label: 'drop_chance_one',
                dropChance: 1,
                candidates: [{ selfId: 1060, kind: 'Other.Potion', equipped: false, amount: 1 }],
                rolls: [0.99, 0.0]
            },
            {
                label: 'no_eligible_items',
                dropChance: 1,
                candidates: [
                    { selfId: 57, kind: 'Other.None', equipped: false, amount: 100 },
                    { selfId: 6611, kind: 'Armor.Jewel', equipped: true, amount: 1 }
                ],
                rolls: []
            }
        ];
        const pkDropPlan = pkDropPlanCases.map((c) => {
            pkDropGlobal.options.default.General.pkDeathDropChance = c.dropChance;
            let rollIndex = 0;
            const rng = () => (rollIndex < c.rolls.length ? c.rolls[rollIndex++] : 1.0);
            const drops = PkDropPolicy.rollPlan(
                { karma: 240, pk: 5, inventory: c.candidates },
                rng
            );
            return {
                ...c,
                expectedDroppedSelfIds: drops.slice(0, 5).map((item) => Number(item.selfId))
            };
        });
        pkDropGlobal.options.default.General.pkDeathDropChance = 0.7;
        const pkDropSection = {
            starterIds,
            minPk: PkDropPolicy.MIN_PK,
            defaultDropChance: PkDropPolicy.DROP_CHANCE,
            maxDrops: 5,
            itemChance: pkDropChanceVectors,
            eligibility: pkDropEligibility,
            plan: pkDropPlan,
            note: 'Expected values computed by executing the pre-cutover PkDropPolicy.js with an injected deterministic rng and stubbed StarterItemCatalog/beginner-shot modules extracted from the same reference commit.'
        };
        const karmaSection = { wash: karmaWash, lost: karmaLost, pkKill: karmaPkKill };
        expSection.overhit = overhitVectors;
        expSection.questReward = { profiles: questRateProfiles, cases: questRewardVectors };
        expSection.deathLoss = deathLoss;
        // ------------------------------------------------------------------
        // Combat vectors (pure Formulas functions unchanged between the two
        // pre-cutover reference commits; base-stat-table functions are covered by
        // the caps section instead of the older floating-point base formula).
        // ------------------------------------------------------------------
        const attackTimes = {
            meleeAtkTime: [0, 1, 2, 100, 278, 333, 1000].map((atkSpd) => ({ atkSpd, expected: Formulas.calcMeleeAtkTime(atkSpd) })),
            bowAttackTimes: [
                [0, 1500, 1], [1, 1500, 1], [2, 1500, 1], [278, 1500, 1], [333, 1500, 1], [500, 1500, 1],
                [345, 1200, 1.5], [345, 1500, 0.5]
            ].map(([atkSpd, reuseDelay, reuseModifier]) => {
                const expected = Formulas.calcBowAttackTimes(atkSpd, reuseDelay, reuseModifier);
                return { atkSpd, reuseDelay, reuseModifier, expected };
            }),
            skillHitTime: [
                [1000, 333, {}],
                [1000, 333, { magic: true }],
                [1000, 333, { magic: true, spiritshot: true }],
                [400, 333, {}],
                [400, 333, { magic: true, spiritshot: true }],
                [400, 333, { staticHitTime: true }],
                [500, 500, { magic: true }]
            ].map(([baseHitTime, speed, options]) => ({
                baseHitTime,
                speed,
                magic: Boolean(options.magic),
                spiritshot: Boolean(options.spiritshot),
                staticHitTime: Boolean(options.staticHitTime),
                expected: Formulas.calcSkillHitTime(baseHitTime, speed, options)
            }))
        };

        const contextCases = [
            { name: 'default', js: {}, rust: { behind: false, front: true, night: false } },
            { name: 'behind', js: { behind: true }, rust: { behind: true, front: false, night: false } },
            { name: 'side', js: { front: false }, rust: { behind: false, front: false, night: false } },
            { name: 'night', js: { night: true }, rust: { behind: false, front: true, night: true } },
            { name: 'behind_night', js: { behind: true, night: true }, rust: { behind: true, front: false, night: true } }
        ];
        const hitPairs = [
            [0, 0, 0], [10, 10, 0], [50, 20, 0], [20, 50, 0], [100, 100, 0],
            [50, 20, 51], [50, 20, -51], [500, 100, 0], [-10, 0, 0]
        ];
        const hitChance = [];
        for (const context of contextCases) {
            for (const [accuracy, evasion, zDiff] of hitPairs) {
                hitChance.push({
                    accuracy,
                    evasion,
                    context: context.name,
                    behind: context.rust.behind,
                    front: context.rust.front,
                    night: context.rust.night,
                    zDiff,
                    expected: c4HitChance(accuracy, evasion, context.rust, zDiff)
                });
            }
        }
        for (const [accuracy, evasion, context, zDiff] of [
            [80, 100, contextCases[0], 0],
            [80, 100, contextCases[2], 0],
            [80, 100, contextCases[1], 0],
            [80, 100, contextCases[3], 0],
            [20, 20, contextCases[0], 0],
            [20, 20, contextCases[0], -300],
            [20, 20, contextCases[0], 700],
            [0, 500, contextCases[0], 0],
            [200, 0, contextCases[0], 0]
        ]) {
            hitChance.push({
                accuracy,
                evasion,
                context: context.name,
                behind: context.rust.behind,
                front: context.rust.front,
                night: context.rust.night,
                zDiff,
                expected: c4HitChance(accuracy, evasion, context.rust, zDiff)
            });
        }
        const rollCritical = [
            [0, 0], [0, 0.5], [1, 0.0009], [1, 0.001], [40, 0.039], [40, 0.0399], [40, 0.04],
            [100, 0.099], [100, 0.1], [500, 0.499], [500, 0.5], [500, 0.501], [1000, 0.999]
        ].map(([critical, roll]) => ({
            critical,
            roll,
            expected: Formulas.rollCritical(critical, () => roll)
        }));

        const meleeDamage = [
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: false, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: true, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: false, soulshot: true, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: false, soulshot: false, skillPower: 50, critMul: 1, critAdd: 0, spreadRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: true, soulshot: false, skillPower: 50, critMul: 1.5, critAdd: 10, spreadRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: false, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: false, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.25 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, critical: false, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.99 },
            { pAtk: 4, pAtkRnd: 30, pDef: 39, critical: false, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 0, pDef: 80, critical: false, soulshot: false, skillPower: 0, critMul: 1, critAdd: 0, spreadRoll: 0.5 }
        ].map((c) => ({
            ...c,
            expected: Formulas.calcMeleeDamage(c.pAtk, c.pAtkRnd, c.pDef, {
                critical: c.critical,
                soulshot: c.soulshot,
                skillPower: c.skillPower,
                criticalDamageMultiplier: c.critMul,
                criticalDamageAdd: c.critAdd,
                rng: () => c.spreadRoll
            })
        }));

        const blowDamage = [
            { pAtk: 100, pAtkRnd: 20, pDef: 80, power: 0, soulshot: false, critMul: 1, critAdd: 0, rngRoll: 0.5 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, power: 40, soulshot: false, critMul: 1.5, critAdd: 10, rngRoll: 0.25 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, power: 40, soulshot: true, critMul: 1.5, critAdd: 10, rngRoll: 0.99 },
            { pAtk: 50, pAtkRnd: 0, pDef: 40, power: 10, soulshot: false, critMul: 1, critAdd: 0, rngRoll: 0 },
            { pAtk: 100, pAtkRnd: 20, pDef: 80, power: 0, soulshot: false, critMul: 1, critAdd: 0, rngRoll: 0.75 }
        ].map((c) => ({
            ...c,
            expected: Formulas.calcBlowDamage(c.pAtk, c.pAtkRnd, c.pDef, c.power, {
                soulshot: c.soulshot,
                criticalDamageMultiplier: c.critMul,
                criticalDamageAdd: c.critAdd,
                rng: () => c.rngRoll
            })
        }));

        const magicDamage = [
            [100, 30, 50, false, false, false],
            [100, 30, 50, true, false, false],
            [100, 30, 50, false, true, false],
            [100, 30, 50, false, false, true],
            [50, 100, 80, true, false, true],
            [0, 30, 50, false, false, false]
        ].map(([mAtk, power, mDef, spiritshot, blessedSpiritshot, magicCritical]) => ({
            mAtk,
            power,
            mDef,
            spiritshot,
            blessedSpiritshot,
            magicCritical,
            expected: Formulas.calcMagicDamage(mAtk, power, mDef, { spiritshot, blessedSpiritshot, magicCritical })
        }));

        const deathLinkPower = [
            [100, 100, 100], [100, 50, 100], [100, 0, 100], [250, 10, 100], [0, 50, 100], [100, 50, 0]
        ].map(([power, currentHp, maxHp]) => ({
            power,
            currentHp,
            maxHp,
            expected: Formulas.calcDeathLinkPower(power, currentHp, maxHp)
        }));
        const fatalPower = [
            [100, 100, 100], [100, 50, 100], [100, 0, 100], [250, 10, 100], [0, 50, 100]
        ].map(([power, currentHp, maxHp]) => ({
            power,
            currentHp,
            maxHp,
            expected: Formulas.calcFatalPower(power, currentHp, maxHp)
        }));
        const drainHeal = [
            [100, 80, 0.5, 10], [100, 150, 0.5, 10], [0, 80, 0.5, 10], [100, 80, 0, 0], [100, 80, 1, 0]
        ].map(([damage, targetHp, absorbPart, absorbAbs]) => ({
            damage,
            targetHp,
            absorbPart,
            absorbAbs,
            expected: Formulas.calcDrainHeal({ damage, targetHp, absorbPart, absorbAbs })
        }));
        const healAmount = [
            [100, false, false], [100, true, false], [100, false, true], [100, true, true], [0, false, false], [-5, false, false]
        ].map(([power, spiritshot, blessedSpiritshot]) => ({
            power,
            spiritshot,
            blessedSpiritshot,
            expected: Formulas.calcHealAmount(power, { spiritshot, blessedSpiritshot })
        }));
        const lethalStrikeChance = [
            [10, 10, 0], [20, 10, 0], [10, 20, 0], [40, 20, 20], [40, 20, 0], [70, 60, 60], [70, 60, 50], [70, 60, 40]
        ].map(([attackerLevel, targetLevel, magicLevel]) => ({
            attackerLevel,
            targetLevel,
            magicLevel,
            expected: Formulas.calcLethalStrikeChance(attackerLevel, targetLevel, magicLevel)
        }));
        const shieldBlockRate = [];
        const shieldChances = [];
        for (const shieldRate of [0, 5, 20, 40]) {
            for (const facing of [true, false]) {
                for (const bow of [true, false]) {
                    shieldBlockRate.push({
                        shieldRate,
                        dex: 20,
                        facing,
                        bow,
                        expected: Formulas.shieldBlockRate({ shieldRate, dex: 20, facing, bow })
                    });
                    const chances = Formulas.shieldChances({ shieldRate, dex: 20, facing, bow, perfectBlockRate: 5 });
                    shieldChances.push({ shieldRate, dex: 20, facing, bow, perfectBlockRate: 5, expected: chances });
                }
            }
        }

        const combatSection = {
            attackTimes,
            hitChance,
            rollCritical,
            meleeDamage,
            blowDamage,
            magicDamage,
            deathLinkPower,
            fatalPower,
            drainHeal,
            healAmount,
            lethalStrikeChance,
            shieldBlockRate,
            shieldChances,
            notes: 'Pure formula values generated from the JS reference, except combat.hitChance which uses the canonical C4 cube-root curve (front 1.0 / side 1.2 / behind 1.3, elevation bonus on dz = target_z - actor_z, no global night hit penalty, [0.30, 0.98] clamps). shieldBlockRate/shieldChances use DEX 20, where the JS base-stat value (1.01) and the current C4 integer stat table agree; base-stat table rounding is documented in the caps/provenance notes.'
        };

        // ------------------------------------------------------------------
        // Caps / C4 rules vectors (public C4 reference behavior)
        // ------------------------------------------------------------------
        const capsSection = {
            clampCritRate: [-10, 0, 1, 250, 499, 500, 501, 9999].map((input) => ({ input, expected: Math.max(0, Math.min(500, input)) })),
            clampPatkSpd: [-5, 0, 1, 2, 500, 1499, 1500, 1501, 9999].map((input) => ({ input, expected: Math.max(1, Math.min(1500, input)) })),
            clampCastSpd: [-5, 0, 1, 500, 1999, 2000, 99999].map((input) => ({ input, expected: Math.max(1, Math.min(1999, input)) })),
            clampRunSpd: [-5, 0, 1, 100, 250, 251, 999].map((input) => ({ input, expected: Math.max(0, Math.min(250, input)) })),
            clampBaseStatIndex: [-5, 0, 1, 2, 50, 98, 99, 100, 999].map((input) => ({ input, expected: Math.max(1, Math.min(99, input)) })),
            deathExpLossBps: [1, 19, 20, 39, 40, 78].flatMap((level) => [false, true].map((quarterPenalty) => ({
                level,
                quarterPenalty,
                expected: c4DeathExpLossBps(level, quarterPenalty)
            }))),
            weightPenalty: [
                [0, 100], [49, 100], [50, 100], [66, 100], [67, 100], [79, 100], [80, 100], [99, 100], [100, 100], [150, 100], [10, 0], [0, 0]
            ].map(([load, maxLoad]) => {
                const grade = c4WeightPenaltyGrade(load, maxLoad);
                return {
                    load,
                    maxLoad,
                    expectedGrade: grade,
                    expectedRunSpdPct: c4WeightRunSpdPct(grade),
                    expectedRegenPct: c4WeightRegenPct(grade),
                    expectedBlocksCombat: grade >= 3,
                    expectedBlocksMove: grade >= 4
                };
            }),
            servitorExpPenaltyPct: [1331, 1332, 1333, 1276, 1277, 1278, 25, 283, 1129, 1334, 301, 1111, 1128, 1226, 1154, 1225, 1227, 1228, 13, 299, 999999].map((skillId) => ({
                skillId,
                expectedPct: c4ServitorExpPenaltyPct(skillId)
            })),
            hennaSlots: [0, 1, 2, 3, 4].map((lineageLen) => ({
                lineageLen,
                expected: lineageLen <= 1 ? 0 : lineageLen === 2 ? 2 : 3
            })),
            hennaCancelFee: [0, 1, 4, 5, 19, 20, 100, 1000].map((wearFee) => ({ wearFee, expected: Math.floor(wearFee / 5) })),
            raidCurseApplies: [
                [9, 0], [8, 0], [10, 1], [20, 12], [21, 12], [78, 70], [79, 70]
            ].map(([attackerLevel, bossLevel]) => ({ attackerLevel, bossLevel, expected: attackerLevel > bossLevel + 8 })),
            weaponEnchantChancePct: [
                { isMagic: false, expected: 70 },
                { isMagic: true, expected: 40 }
            ],
            note: 'Expected values encode public C4 reference caps/brackets (hard stat caps, death EXP loss brackets, weight penalty thresholds, servitor EXP penalties, henna slots/fee, raid curse level gap, enchant chances); the JS reference delegates these rules to the C4 rules engine rather than implementing them in pure JS.'
        };

        // ------------------------------------------------------------------
        // Drop / loot rate vectors (ProgressionRates.js)
        // ------------------------------------------------------------------
        const dropGroups = {
            adena: { overall: 100, items: [{ selfId: 57, min: 7, max: 13, chance: 100 }] },
            regular: {
                overall: 12.5,
                items: [
                    { selfId: 1060, min: 1, max: 3, chance: 40 },
                    { selfId: 1864, min: 1, max: 1, chance: 30 }
                ]
            },
            epic: { overall: 30, epic: true, items: [{ selfId: 6659, min: 1, max: 1, chance: 100 }] },
            spoil: { overall: 50, items: [{ selfId: 1874, min: 1, max: 2, chance: 25 }] }
        };
        const rateProfiles = {
            x1: { expRate: 1, spRate: 1, adenaRate: 1, dropChanceRate: 1, epicDropChanceRate: 1, spoilRate: 1 },
            custom: { expRate: 1, spRate: 1, adenaRate: 2, dropChanceRate: 1.5, epicDropChanceRate: 2, spoilRate: 3 }
        };
        const groupRateVectors = [];
        for (const [profileName, profileInput] of Object.entries(rateProfiles)) {
            setRates(profileInput);
            const profile = ProgressionRates.profile();
            for (const [groupName, group] of Object.entries(dropGroups)) {
                for (const kind of ['drop', 'spoil']) {
                    groupRateVectors.push({
                        profile: {
                            name: profileName,
                            adena: profile.adena,
                            drop: profile.drop,
                            epicDrop: profile.epicDrop,
                            spoil: profile.spoil
                        },
                        group: groupName,
                        kind,
                        expected: ProgressionRates.groupRate(group, kind)
                    });
                }
            }
        }
        setRates();
        const dropBaseChance = [];
        const dropSelectionWeight = [];
        const dropExpectedAmount = [];
        for (const [groupName, group] of Object.entries(dropGroups)) {
            for (let itemIndex = 0; itemIndex < group.items.length; itemIndex += 1) {
                const item = group.items[itemIndex];
                dropBaseChance.push({
                    group: groupName,
                    itemIndex,
                    item,
                    expected: ProgressionRates.dropItemBaseChance(group, item)
                });
                for (const rate of [1, 1.5, 2]) {
                    dropSelectionWeight.push({
                        group: groupName,
                        itemIndex,
                        item,
                        rate,
                        expected: ProgressionRates.dropItemSelectionWeight(group, item, rate)
                    });
                    dropExpectedAmount.push({
                        group: groupName,
                        itemIndex,
                        item,
                        rate,
                        expected: ProgressionRates.expectedDropAmount(group, item, rate)
                    });
                }
            }
        }
        const dropsSection = {
            groups: dropGroups,
            groupRate: groupRateVectors,
            dropItemBaseChance: dropBaseChance,
            dropItemSelectionWeight: dropSelectionWeight,
            expectedDropAmount: dropExpectedAmount
        };

        // ------------------------------------------------------------------
        // Prices (NpcSellRules.npcBuyPrice)
        // ------------------------------------------------------------------
        const pricesSection = {
            npcBuyPrice: [1, 2, 3, 4, 5, 7, 10, 17, 50, 99, 100, 999, 1000, 12345, 1000000].map((basePrice) => ({
                basePrice,
                expected: NpcSellRules.npcBuyPrice(basePrice)
            })),
            note: 'Positive sellable C4 item prices only. At the designated 559c85a0b reference the pure-JS helper is Math.max(1, Math.floor(Number(basePrice || 0) * 0.5)), which clamps 0/negative input to 1; the final pre-cutover commit b7df731ac delegates to the shared C4 helper, which returns 0 for non-positive base prices and max(1, floor(base/2)) for positive prices. The non-positive edge is intentionally excluded from these positive-only parity vectors; the full price matrix including 0/negative is pinned in verification/c4/oracle-vectors/shop-sell.json.'
        };

        // ------------------------------------------------------------------
        // Professions (ClassProgression maps)
        // ------------------------------------------------------------------
        const professionsSection = {
            secondProf: Object.keys(ClassProgression.secondProfMap).map((classId) => ({
                classId: Number(classId),
                options: ClassProgression.secondProfMap[classId]
            })),
            thirdClassParent: Object.keys(ClassProgression.thirdClasses).map((classId) => ({
                classId: Number(classId),
                parentClassId: ClassProgression.thirdClasses[classId].parentClassId,
                name: ClassProgression.thirdClasses[classId].name
            }))
        };

        const vectors = {
            schemaVersion: 1,
            provenance: {
                generator: 'verification/c4/gen-c4-parity-vectors.mjs',
                jsReferenceCommit: opts.ref,
                jsReferenceNote: 'Expected values are produced by executing the pre-cutover JS reference modules and data tables extracted from public git history at commit 559c85a0b. MobExperience, ProgressionCap, PartyRewardMath, ProgressionRates and ClassProgression are unchanged at the final pre-cutover commit b7df731ac; Formulas vectors cover pure functions unchanged across both commits.',
                formulaPinningNote: 'Pinned from 559c85a0b: pure-JS Formulas.js, NpcSellRules.js and the reference data tables. Deliberately not taken from 559c: base-stat integer-percent tables and skill-effect helpers (moved behind C4RulesNative in b7df), and the shield perfect-block default (559c used 0; the current C4 default is 5, so shield vectors pass perfectBlockRate=5 explicitly and use DEX 20 where both stat tables agree).',
                generatorRuntimeNote: 'Committed fixture generated with the project runtime Node.js 22.23.0 (V8). Regenerating with another Node major can change last floating digits (Math.pow/round); Rust consumers compare with a 1e-9 relative tolerance, and Node 22.23.0 should be used for a byte-identical fixture diff.',
                c4ReferenceNote: 'caps and prices expectations encode public C4 reference behavior (hard stat caps, death EXP brackets, weight penalty thresholds, servitor EXP penalties, NPC sell floor); they are not computed by the Rust implementation. exp.deathLoss uses the same C4 death EXP brackets (10%/7%/4%, quarter in clan war/festival) that the final pre-cutover JS reference delegates to C4RulesNative.deathExpLossBps; overhit/questReward/karma/pkDrop expectations execute the pre-cutover JS modules (OverhitReward.js, QuestStep ordering with ProgressionRates, Karma.js, PkDropPolicy.js) unchanged between 559c85a0b and b7df731ac.',
                roundingNote: 'Solo kills follow JS ordering: level^2 * reward -> gap factor -> solo party share Math.round -> Math.round(share * expRate * expMul) and Math.round(share * spRate). The C4 reference sample for Gremlin 5198 lists acquire_exp_rate 29.39 while the JS reward row stores exp 29; the vector uses 29 (x1 = 29/2; x50 with expRate 2.0 = 2900/200). Base-stat tables moved from the older JS floating formula to C4 integer-percent tables in the final pre-cutover reference; caps vectors pin the C4 caps, the live harness pins Gremlin x1 and level-up runtime values, and real-data Stakato vectors are pinned by this fixture and the Rust consumers.'
            },
            exp: expSection,
            combat: combatSection,
            karma: karmaSection,
            pkDrop: pkDropSection,
            caps: capsSection,
            drops: dropsSection,
            prices: pricesSection,
            professions: professionsSection
        };

        fs.mkdirSync(path.dirname(opts.out), { recursive: true });
        fs.writeFileSync(opts.out, JSON.stringify(vectors, null, 2) + '\n');

        const counts = {
            expGap: expSection.gapFactor.length,
            expAcquired: expSection.acquiredExp.length,
            expMobRewards: expSection.mobRewards.length,
            expSoloKill: expSection.soloKill.length,
            expCap: expSection.progressionCap.levelForExperience.length + expSection.progressionCap.applyAward.length + expSection.progressionCap.clampLevel.length,
            expParty: expSection.party.cutoff.length + expSection.party.shares.length,
            expOverhit: expSection.overhit.length,
            expQuestReward: expSection.questReward.profiles.length + expSection.questReward.cases.length,
            expDeathLoss: expSection.deathLoss.length,
            karma: karmaSection.wash.length + karmaSection.lost.length + karmaSection.pkKill.length,
            pkDrop: pkDropSection.itemChance.length + pkDropSection.eligibility.length + pkDropSection.plan.length,
            combatHitChance: combatSection.hitChance.length,
            combatMelee: combatSection.meleeDamage.length,
            combatBlow: combatSection.blowDamage.length,
            combatMagic: combatSection.magicDamage.length,
            combatOther: combatSection.rollCritical.length + combatSection.shieldBlockRate.length + combatSection.shieldChances.length +
                combatSection.attackTimes.meleeAtkTime.length + combatSection.attackTimes.bowAttackTimes.length + combatSection.attackTimes.skillHitTime.length +
                combatSection.deathLinkPower.length + combatSection.fatalPower.length + combatSection.drainHeal.length + combatSection.healAmount.length + combatSection.lethalStrikeChance.length,
            drops: dropsSection.groupRate.length + dropsSection.dropItemBaseChance.length + dropsSection.dropItemSelectionWeight.length + dropsSection.expectedDropAmount.length,
            prices: pricesSection.npcBuyPrice.length,
            professions: professionsSection.secondProf.length + professionsSection.thirdClassParent.length
        };
        console.log('Wrote ' + path.relative(REPO_ROOT, opts.out) + ' from JS reference ' + opts.ref);
        console.log(JSON.stringify(counts));
    } finally {
        cleanup();
    }
}

try {
    main();
} catch (err) {
    console.error(err && err.stack ? err.stack : String(err));
    process.exitCode = 1;
}
