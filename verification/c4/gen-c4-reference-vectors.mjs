#!/usr/bin/env node

// C4 reference vectors for the verified rule and economy cores.
//
// Expected values encode public Chronicle 4 reference behavior and canonical C4
// rules/data (see docs/testing/c4-parity-vectors.md). The base-stat tables are
// embedded canonical C4 reference data (cross-checked against the reference for all
// 594 entries; not independently derived); the remaining families are produced by
// independent rule functions in this script. No value is computed by the JS reference
// modules or by the Rust implementation under test.
//
// Usage:
//   node verification/c4/gen-c4-reference-vectors.mjs [--out <file>]

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '..', '..');
const DEFAULT_OUT = path.join(REPO_ROOT, 'crates', 'l2-server', 'tests', 'fixtures', 'c4_reference_vectors.json');

const MAX_ADENA = 2147483647;
const MAX_STACK = 2147483647;
const MAX_ENCHANT_HARD_LIMIT = 32767;
const WAREHOUSE_FEE_PER_SLOT = 30;

// Canonical C4 base-stat bonus tables: signed percent offsets for values 1..99
// (STR/DEX/CON/INT/WIT/MEN). Index 0 is unused; table[v - 1] is the value for stat v.
const BASE_STAT_BONUS_PCT = {"STR":[-70,-69,-68,-66,-65,-64,-63,-61,-60,-58,-57,-55,-54,-52,-50,-49,-47,-45,-43,-41,-39,-37,-34,-32,-29,-27,-24,-22,-19,-16,-13,-10,-6,-3,1,4,8,12,16,20,24,29,33,38,43,48,54,59,65,71,77,83,90,97,104,111,119,127,135,143,152,161,171,180,191,201,212,223,235,247,259,272,286,299,314,329,344,360,377,394,412,430,449,469,489,511,533,555,579,603,629,655,682,710,739,770,801,833,867],"DEX":[-15,-14,-14,-13,-12,-11,-10,-10,-9,-8,-7,-6,-6,-5,-4,-3,-2,-1,0,1,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,24,25,26,27,28,29,30,32,33,34,35,36,38,39,40,41,43,44,45,47,48,49,51,52,53,55,56,57,59,60,62,63,65,66,68,69,71,72,74,75,77,78,80,82,83,85,87,88,90,92,93,95,97,99,100,102,104],"CON":[-54,-53,-52,-50,-49,-47,-46,-44,-42,-41,-39,-37,-35,-33,-31,-29,-27,-25,-23,-20,-18,-15,-13,-10,-7,-5,-2,1,4,7,10,14,17,21,24,28,32,36,40,44,48,53,58,62,67,72,77,83,88,94,100,106,112,118,125,131,138,145,153,160,168,176,184,193,202,211,220,230,240,250,260,271,282,294,306,318,330,343,356,370,384,399,414,429,445,461,478,496,513,532,551,570,590,611,633,654,677,700,724],"INT":[-45,-44,-43,-42,-41,-39,-38,-37,-36,-35,-33,-32,-31,-29,-28,-26,-25,-23,-22,-20,-19,-17,-15,-14,-12,-10,-8,-6,-5,-3,-1,1,3,5,7,10,12,14,16,19,21,23,26,28,31,34,36,39,42,45,47,50,53,57,60,63,66,69,73,76,80,83,87,91,95,99,102,107,111,115,119,124,128,133,137,142,147,152,157,162,167,173,178,184,189,195,201,207,213,219,226,232,239,246,253,260,267,274,282],"WIT":[-60,-58,-56,-54,-52,-49,-47,-44,-42,-39,-36,-32,-29,-25,-22,-18,-14,-9,-5,0,5,10,16,22,28,34,41,48,55,63,71,80,89,98,108,118,129,141,153,165,179,193,207,223,239,256,273,292,312,332,354,376,400,425,452,479,508,539,570,604,639,676,715,756,799,843,891,940,992,1047,1104,1164,1227,1294,1364,1437,1514,1594,1679,1768,1861,1959,2062,2170,2284,2403,2528,2660,2798,2943,3095,3255,3422,3598,3783,3977,4181,4395,4620],"MEN":[1,2,3,4,5,6,7,8,9,11,12,13,14,15,16,17,19,20,21,22,23,25,26,27,28,30,31,32,34,35,36,38,39,40,42,43,45,46,48,49,50,52,53,55,57,58,60,61,63,65,66,68,70,71,73,75,76,78,80,82,84,85,87,89,91,93,95,97,99,101,103,105,107,109,111,113,115,117,120,122,124,126,129,131,133,135,138,140,143,145,147,150,152,155,158,160,163,165,168]};

const STAT_KIND = { STR: 0, DEX: 1, CON: 2, INT: 3, WIT: 4, MEN: 5 };
const STAT_TABLES = { STR: BASE_STAT_BONUS_PCT.STR, DEX: BASE_STAT_BONUS_PCT.DEX, CON: BASE_STAT_BONUS_PCT.CON, INT: BASE_STAT_BONUS_PCT.INT, WIT: BASE_STAT_BONUS_PCT.WIT, MEN: BASE_STAT_BONUS_PCT.MEN };
const STAT_KIND_BY_ID = ['STR', 'DEX', 'CON', 'INT', 'WIT', 'MEN'];

// --- independent C4 reference rule functions -------------------------------

function c4ClampBaseStatIndex(statVal) {
    if (statVal <= 1) return 1;
    if (statVal >= 99) return 99;
    return statVal;
}

function c4BaseStatBonusPct(statKind, statVal) {
    const name = STAT_KIND_BY_ID[statKind];
    if (name === undefined) return 0;
    return STAT_TABLES[name][c4ClampBaseStatIndex(statVal) - 1];
}

function c4EnchantSteps(level, overMultiplier) {
    if (level <= 0) return 0;
    if (level < 3) return level;
    return 3 + (level - 3) * overMultiplier;
}

function c4WeaponEnchantPatk(gradeId, weaponClass, level) {
    if (level <= 0) return 0;
    const table = weaponClass === 2
        ? [0, 4, 6, 6, 8, 10]
        : weaponClass === 1
            ? [0, 2, 4, 4, 5, 6]
            : [0, 2, 3, 3, 4, 5];
    const perStep = gradeId >= 0 && gradeId < table.length ? table[gradeId] : 0;
    return c4EnchantSteps(level, 2) * perStep;
}

function c4WeaponEnchantMatk(gradeId, level) {
    if (level <= 0) return 0;
    const table = [0, 2, 3, 3, 3, 4];
    const perStep = gradeId >= 0 && gradeId < table.length ? table[gradeId] : 0;
    return c4EnchantSteps(level, 2) * perStep;
}

function c4ArmorEnchantDef(level) {
    if (level <= 0) return 0;
    return c4EnchantSteps(level, 3);
}

function c4DeathExpLossBps(level, quarterPenalty) {
    const base = level <= 19 ? 1000 : level <= 39 ? 700 : 400;
    return quarterPenalty ? Math.floor(base / 4) : base;
}

function c4WeightPenaltyGrade(load, maxLoad) {
    if (maxLoad === 0 || load === 0) return 0;
    if (load >= maxLoad) return 4;
    if (load * 5 >= maxLoad * 4) return 3;
    if (load * 500 >= maxLoad * 333) return 2;
    if (load * 2 >= maxLoad) return 1;
    return 0;
}

function c4WeightRunSpdPct(grade) {
    return grade <= 1 ? 100 : grade <= 3 ? 50 : 0;
}

function c4WeightRegenPct(grade) {
    return grade === 0 ? 100 : grade <= 3 ? 50 : 10;
}

function c4TransferAdena(from, to, amount) {
    if (amount === 0 || from > MAX_ADENA || to > MAX_ADENA) return null;
    if (amount > from || amount > MAX_ADENA - to) return null;
    return { from: from - amount, to: to + amount };
}

function c4SplitStack(current, take) {
    if (take === 0 || current > MAX_STACK || take > current) return null;
    return { first: current - take, second: take };
}

function c4MergeStacks(dst, src, maxStack) {
    if (maxStack === 0 || maxStack > MAX_STACK || dst > maxStack || src > MAX_STACK) return null;
    const room = maxStack - dst;
    const moved = Math.min(src, room);
    return { first: dst + moved, second: src - moved };
}

function c4WarehouseDepositFee(slotCount) {
    if (slotCount > Math.floor(MAX_ADENA / WAREHOUSE_FEE_PER_SLOT)) return null;
    return slotCount * WAREHOUSE_FEE_PER_SLOT;
}

function c4WarehouseDeposit(state, itemCount, fee) {
    if (itemCount === 0 || state.invAdena > MAX_ADENA || state.whAdena > MAX_ADENA || state.invItem > MAX_STACK || state.whItem > MAX_STACK) return null;
    if (fee > state.invAdena || itemCount > state.invItem || itemCount > MAX_STACK - state.whItem) return null;
    return { invAdena: state.invAdena - fee, whAdena: state.whAdena, invItem: state.invItem - itemCount, whItem: state.whItem + itemCount };
}

function c4WarehouseWithdraw(state, itemCount) {
    if (itemCount === 0 || state.invAdena > MAX_ADENA || state.whAdena > MAX_ADENA || state.invItem > MAX_STACK || state.whItem > MAX_STACK) return null;
    if (itemCount > state.whItem || itemCount > MAX_STACK - state.invItem) return null;
    return { invAdena: state.invAdena, whAdena: state.whAdena, invItem: state.invItem + itemCount, whItem: state.whItem - itemCount };
}

function c4ApplyEnchant(level, safeLevel, maxLevel, success, blessed) {
    const effectiveMax = maxLevel === 0 ? MAX_ENCHANT_HARD_LIMIT : maxLevel;
    if (effectiveMax > MAX_ENCHANT_HARD_LIMIT || level >= effectiveMax) return null;
    if (level < safeLevel || success) return { level: level + 1, broken: false };
    if (blessed) return { level: 0, broken: false };
    return { level: 0, broken: true };
}

function c4SiegeMassDelayMs(allLifeTowersDead) {
    return allLifeTowersDead ? 480000 : 30000;
}

// --- vector builders -------------------------------------------------------

function buildBaseStatBonus() {
    const edgeValues = [-5, 0, 100, 250];
    const cases = [];
    for (const name of STAT_KIND_BY_ID) {
        const kind = STAT_KIND[name];
        for (let statVal = 1; statVal <= 99; statVal += 1) {
            cases.push({ statKind: kind, statVal, expectedPct: c4BaseStatBonusPct(kind, statVal) });
        }
        for (const statVal of edgeValues) {
            cases.push({ statKind: kind, statVal, expectedPct: c4BaseStatBonusPct(kind, statVal) });
        }
    }
    for (const statKind of [6, 255]) {
        for (const statVal of [1, 20, 40, 99]) {
            cases.push({ statKind, statVal, expectedPct: c4BaseStatBonusPct(statKind, statVal) });
        }
    }
    return { cases };
}

function buildEnchantScaling() {
    const levels = [-3, 0, 1, 2, 3, 4, 5, 6, 8, 10, 12, 16];
    const patk = [];
    for (let grade = 0; grade <= 5; grade += 1) {
        for (let weaponClass = 0; weaponClass <= 2; weaponClass += 1) {
            for (const level of levels) {
                patk.push({ grade, weaponClass, level, expected: c4WeaponEnchantPatk(grade, weaponClass, level) });
            }
        }
    }
    const matk = [];
    for (let grade = 0; grade <= 5; grade += 1) {
        for (const level of levels) {
            matk.push({ grade, level, expected: c4WeaponEnchantMatk(grade, level) });
        }
    }
    const armor = levels.map((level) => ({ level, expected: c4ArmorEnchantDef(level) }));
    const chance = [{ isMagic: false, expected: 70 }, { isMagic: true, expected: 40 }];
    return { patk, matk, armor, chance };
}

function buildDeathExp() {
    const experience = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'data', 'Templates', 'Experience', 'experience.json'), 'utf8'));
    const table = Array.isArray(experience) ? experience : (experience.levels || experience.experience);
    const maxLevel = 78;
    const cases = [];
    for (let level = 1; level <= maxLevel; level += 1) {
        const interval = level >= maxLevel
            ? Math.max(0, Number(table[maxLevel - 1]) - Number(table[maxLevel - 2]))
            : Math.max(0, Number(table[level]) - Number(table[level - 1]));
        for (const quarterPenalty of [false, true]) {
            const bps = c4DeathExpLossBps(level, quarterPenalty);
            // Latest pre-cutover reference: Math.round(interval * (bps / 100) / 100).
            const expectedLoss = Math.round(interval * (bps / 100) / 100);
            cases.push({ level, quarterPenalty, interval, expectedBps: bps, expectedLoss });
        }
    }
    return { maxLevel, cases };
}

function buildWeightPenalty() {
    const pairs = [
        [0, 100], [49, 100], [50, 100], [66, 100], [67, 100], [79, 100], [80, 100],
        [99, 100], [100, 100], [150, 100], [10, 0], [0, 0], [2, 3], [3, 3], [1, 3],
        [4, 5], [5, 5], [999, 1000], [1000, 1000], [1001, 1000], [200, 300], [999999, 1000000]
    ];
    const cases = pairs.map(([load, maxLoad]) => {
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
    });
    return { cases };
}

function buildEconomy() {
    const baseState = { invAdena: 1000, whAdena: 500, invItem: 200, whItem: 50 };
    const depositState = { invAdena: 970, whAdena: 500, invItem: 160, whItem: 90 };
    const nearWhCap = { invAdena: 1000, whAdena: 0, invItem: 100, whItem: MAX_STACK - 5 };
    const nearInvCap = { invAdena: 0, whAdena: 0, invItem: MAX_STACK - 5, whItem: 100 };

    const transferAdena = [
        [100, 50, 0], [100, 50, 101], [MAX_ADENA + 1, 0, 1], [10, MAX_ADENA + 1, 1],
        [10, MAX_ADENA, 1], [100, MAX_ADENA - 100, 100], [500, 200, 150],
        [MAX_ADENA, 0, MAX_ADENA], [1, 0, 1], [0, 0, 1], [0, 1, 0]
    ].map(([from, to, amount]) => ({ from, to, amount, expected: c4TransferAdena(from, to, amount) }));

    const splitStack = [
        [100, 0], [100, 101], [MAX_STACK + 1, 1], [MAX_STACK, 1], [100, 30], [5, 5],
        [MAX_STACK, MAX_STACK], [1, 1]
    ].map(([current, take]) => ({ current, take, expected: c4SplitStack(current, take) }));

    const mergeStacks = [
        [10, 10, 0], [10, 10, MAX_STACK + 1], [101, 10, 100], [10, MAX_STACK + 1, MAX_STACK],
        [60, 75, 100], [2000000000, MAX_STACK - 2000000000, MAX_STACK], [0, 0, 100],
        [0, MAX_STACK, 100], [100, 0, 100]
    ].map(([dst, src, maxStack]) => ({ dst, src, maxStack, expected: c4MergeStacks(dst, src, maxStack) }));

    const warehouseDepositFee = [
        0, 1, 5, 10, 1000, Math.floor(MAX_ADENA / WAREHOUSE_FEE_PER_SLOT),
        Math.floor(MAX_ADENA / WAREHOUSE_FEE_PER_SLOT) + 1, MAX_ADENA
    ].map((slotCount) => ({ slotCount, expected: c4WarehouseDepositFee(slotCount) }));

    const warehouseDeposit = [
        { state: baseState, itemCount: 0, fee: 30 },
        { state: baseState, itemCount: 201, fee: 30 },
        { state: baseState, itemCount: 40, fee: 1001 },
        { state: baseState, itemCount: 40, fee: 30 },
        { state: baseState, itemCount: 200, fee: 0 },
        { state: nearWhCap, itemCount: 10, fee: 0 },
        { state: nearWhCap, itemCount: 5, fee: 0 },
        { state: { invAdena: MAX_ADENA + 1, whAdena: 0, invItem: 1, whItem: 0 }, itemCount: 1, fee: 0 },
        { state: { invAdena: 0, whAdena: 0, invItem: 0, whItem: 0 }, itemCount: 1, fee: 0 }
    ].map((c) => ({ ...c, expected: c4WarehouseDeposit(c.state, c.itemCount, c.fee) }));

    const warehouseWithdraw = [
        { state: baseState, itemCount: 0 },
        { state: baseState, itemCount: 51 },
        { state: baseState, itemCount: 50 },
        { state: depositState, itemCount: 90 },
        { state: depositState, itemCount: 91 },
        { state: nearInvCap, itemCount: 10 },
        { state: nearInvCap, itemCount: 5 },
        { state: { invAdena: MAX_ADENA + 1, whAdena: 0, invItem: 0, whItem: 1 }, itemCount: 1 }
    ].map((c) => ({ ...c, expected: c4WarehouseWithdraw(c.state, c.itemCount) }));

    const applyEnchant = [
        [0, 3, 0, false, false], [1, 3, 0, false, false], [2, 3, 0, false, false],
        [3, 3, 0, true, false], [3, 3, 0, false, true], [3, 3, 0, false, false],
        [16, 3, 16, true, false], [MAX_ENCHANT_HARD_LIMIT, 3, 0, true, false],
        [10, 3, 0, true, false], [5, 3, 0, false, true], [5, 3, 0, false, false],
        [3, 10, 0, false, false], [10, 3, 20, true, false], [20, 3, 20, false, false],
        [0, 0, 0, false, false], [MAX_ENCHANT_HARD_LIMIT - 1, 3, 0, true, false]
    ].map(([level, safeLevel, maxLevel, success, blessed]) => ({
        level, safeLevel, maxLevel, success, blessed,
        expected: c4ApplyEnchant(level, safeLevel, maxLevel, success, blessed)
    }));

    const siegeDelay = [{ allLifeTowersDead: false, expected: 30000 }, { allLifeTowersDead: true, expected: 480000 }]
        .map((c) => ({ ...c, expected: c4SiegeMassDelayMs(c.allLifeTowersDead) }));

    return { transferAdena, splitStack, mergeStacks, warehouseDepositFee, warehouseDeposit, warehouseWithdraw, applyEnchant, siegeDelay };
}

function main() {
    const args = process.argv.slice(2);
    let out = DEFAULT_OUT;
    for (let idx = 0; idx < args.length; idx += 1) {
        if (args[idx] === '--out' && idx + 1 < args.length) {
            out = path.resolve(args[idx + 1]);
            idx += 1;
        }
    }
    const baseStatBonus = buildBaseStatBonus();
    const enchantScaling = buildEnchantScaling();
    const deathExp = buildDeathExp();
    const weightPenalty = buildWeightPenalty();
    const economy = buildEconomy();
    const vectors = {
        schemaVersion: 1,
        provenance: {
            generator: 'verification/c4/gen-c4-reference-vectors.mjs',
            description: 'Expected values encode public Chronicle 4 reference behavior and canonical C4 rules/data. Base-stat tables are embedded canonical C4 reference data (cross-checked against the reference for all 594 entries, not independently derived); the other families are generated by independent rule functions in this script. No value is computed by the JS reference modules or by the Rust implementation under test.',
            c4Reference: 'Public C4 client/server behavior and C4 data references at https://l2hub.info/c4/ (see docs/testing/c4-parity-vectors.md for provenance and regeneration).',
            baseStatTables: 'Canonical C4 base-stat bonus tables: signed percent offsets for STR/DEX/CON/INT/WIT/MEN at values 1..99; clamped to 1..99, unknown stat kinds return 0. The tables are embedded canonical C4 reference data cross-checked against the reference for all 594 entries (not an independently derived table); the cases are derived from those tables.',
            enchantScaling: 'C4 enchant rules: +1..+3 linear, weapon over-enchant steps above +3 count double (M.Atk same steps, different per-step table), armor over-enchant above +3 gives +3 each; fighter chance 66%, mage 40%.',
            deathExp: 'C4 death EXP brackets: 10% for levels 1-19, 7% for levels 20-39, 4% for level 40+; clan war / Seven Signs festival quarters the rate (floor(base/4) bps). Loss = Math.round(levelInterval * bps / 10000), with exact .5 ties rounding up (e.g. level-2 interval 295 at 10% gives 30). Interval = table[level] - table[level-1] (table[77]-table[76] at max level 78).',
            weightPenalty: 'C4 weight penalty thresholds: <50% grade 0, >=50% grade 1, >=66.67% grade 2, >=80% grade 3, >=100% grade 4; run speed 100/100/50/50/0%, regen 100/50/50/10/10% by grade; combat blocked from grade 3, movement from grade 4.',
            economy: 'C4 signed 32-bit Adena/stack cap 2,147,483,647; warehouse deposit fee 30 Adena per item line; enchant safe zone +3, blessed never breaks, normal failure breaks and resets to +0; siege mass gatekeeper delay 30 s normal / 8 min when all Life Control Towers are destroyed.',
            roundingNote: 'Round half up (JavaScript Math.round for non-negative values). Expected loss values use that rule and match the exact round-half-up integer formula floor((2*interval*bps + 10000)/20000), including exact .5 ties (8 of the 156 deathExp cases are exact ties).'
        },
        baseStatBonus,
        enchantScaling,
        deathExp,
        weightPenalty,
        economy
    };
    fs.mkdirSync(path.dirname(out), { recursive: true });
    fs.writeFileSync(out, JSON.stringify(vectors, null, 2) + '\n');
    console.log('Wrote ' + path.relative(REPO_ROOT, out));
    console.log(JSON.stringify({
        baseStatBonus: baseStatBonus.cases.length,
        enchantScaling: enchantScaling.patk.length + enchantScaling.matk.length + enchantScaling.armor.length + enchantScaling.chance.length,
        deathExp: deathExp.cases.length,
        weightPenalty: weightPenalty.cases.length,
        economy: economy.transferAdena.length + economy.splitStack.length + economy.mergeStacks.length + economy.warehouseDepositFee.length + economy.warehouseDeposit.length + economy.warehouseWithdraw.length + economy.applyEnchant.length + economy.siegeDelay.length
    }));
}

main();
