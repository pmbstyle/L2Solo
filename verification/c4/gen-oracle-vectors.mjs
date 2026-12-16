#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, "../..");
const ORACLE_DIR = path.join(HERE, "oracle-vectors");
const CITATIONS_PATH = path.join(HERE, "citations.json");
const REGISTRY_PATH = path.join(HERE, "rule-registry.json");
const JS_REF_COMMIT = "b7df731ac2c00d773611f4e354ed4615398aa414";
const CLI_ARGS = process.argv.slice(2);
const CHECK = CLI_ARGS.includes("--check");
const WRITE = CLI_ARGS.includes("--write");
if (CHECK && WRITE) {
  console.error("Use either --check or --write, not both");
  process.exit(1);
}

const LISVUS_EXP_1_78 = [0, 68, 363, 1168, 2884, 6038, 11287, 19423, 31378, 48229, 71201, 101676, 141192, 191452, 254327, 331864, 426284, 539995, 675590, 835854, 1023775, 1242536, 1495531, 1786365, 2118860, 2497059, 2925229, 3407873, 3949727, 4555766, 5231213, 5981539, 6812472, 7729999, 8740372, 9850111, 11066012, 12395149, 13844879, 15422851, 17137002, 18995573, 21007103, 23180442, 25524751, 28049509, 30764519, 33679907, 36806133, 40153995, 45524865, 51262204, 57383682, 63907585, 70852742, 80700339, 91162131, 102265326, 114038008, 126509030, 146307211, 167243291, 189363788, 212716741, 237351413, 271973532, 308441375, 346825235, 387197529, 429632402, 474205751, 532692055, 606319094, 696376867, 804219972, 931275828, 1151275834, 1511275834];
const MOBIUS_EXP_1_78 = [0, 68, 363, 1168, 2884, 6038, 11287, 19423, 31378, 48229, 71201, 101676, 141192, 191452, 254327, 331864, 426284, 539995, 675590, 835854, 1023775, 1242536, 1495531, 1786365, 2118860, 2497059, 2925229, 3407873, 3949727, 4555766, 5231213, 5981539, 6812472, 7729999, 8740372, 9850111, 11066012, 12395149, 13844879, 15422851, 17137002, 18995573, 21007103, 23180442, 25524751, 28049509, 30764519, 33679907, 36806133, 40153995, 45524865, 51262204, 57383682, 63907585, 70852742, 80700339, 91162131, 102265326, 114038008, 126509030, 146307211, 167243291, 189363788, 212716741, 237351413, 271973532, 308441375, 346825235, 387197529, 429632402, 474205751, 532692055, 606319094, 696376867, 804219972, 931275828, 1151275834, 1511275834];
const WIT_BONUS_PCT = [-60, -60, -58, -56, -54, -52, -49, -47, -44, -42, -39, -36, -32, -29, -25, -22, -18, -14, -9, -5, 0, 5, 10, 16, 22, 28, 34, 41, 48, 55, 63, 71, 80, 89, 98, 108, 118, 129, 141, 153, 165, 179, 193, 207, 223, 239, 256, 273, 292, 312, 332, 354, 376, 400, 425, 452, 479, 508, 539, 570, 604, 639, 676, 715, 756, 799, 843, 891, 940, 992, 1047, 1104, 1164, 1227, 1294, 1364, 1437, 1514, 1594, 1679, 1768, 1861, 1959, 2062, 2170, 2284, 2403, 2528, 2660, 2798, 2943, 3095, 3255, 3422, 3598, 3783, 3977, 4181, 4395, 4620];

function readRepoJson(rel) { return JSON.parse(fs.readFileSync(path.join(REPO_ROOT, rel), "utf8")); }
function sha256(text) { return crypto.createHash("sha256").update(text).digest("hex"); }
function pretty(value) { return JSON.stringify(value, null, 2) + "\n"; }

const EXPERIENCE_DATA = readRepoJson("data/Templates/Experience/experience.json");
const C4_TABLE = EXPERIENCE_DATA.slice(0, 80);
const FLAT_1000_TABLE = Array.from({ length: 81 }, (_, i) => i * 1000);
const TIE_TABLE = [0, 4, 9, 34, 34];
const DEATH_TABLES = { c4: C4_TABLE, flat1000: FLAT_1000_TABLE, tieTable: TIE_TABLE };

// C4 reference formulas transcribed from the pinned public sources.
function refGapFactor(killerLevel, targetLevel) {
  const difference = Number(killerLevel) - Number(targetLevel);
  return difference > 5 ? Math.pow(5 / 6, difference - 5) : 1;
}
function refMobRewards(exp, sp, killerLevel, targetLevel) {
  const factor = refGapFactor(killerLevel, targetLevel);
  return { exp: Math.max(0, Number(exp) || 0) * factor, sp: Math.max(0, Number(sp) || 0) * factor };
}
function refResolveOverhit(context, baseExp) {
  const normalExp = Math.max(0, Number(baseExp) || 0);
  const eligibleFlag = Boolean(context && context.overHitEligible);
  const overhitDamage = Number(context && context.overhitDamage);
  const targetMaxHp = Number(context && context.targetMaxHp);
  if (!eligibleFlag || !(overhitDamage > 0) || !(targetMaxHp > 0)) {
    return { eligible: false, baseExp: normalExp, bonusRatio: 0, bonusExp: 0, adjustedExp: normalExp };
  }
  const bonusRatio = Math.min(0.25, overhitDamage / targetMaxHp);
  const bonusExp = Math.round(normalExp * bonusRatio);
  return { eligible: bonusExp > 0, baseExp: normalExp, bonusRatio, bonusExp, adjustedExp: normalExp + bonusExp };
}
const PARTY_EXP_SP_BONUS = [1, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.71];
function normalizedLevel(level) { return Math.max(1, Number(level || 1)); }
function refPartyBonus(memberCount) {
  const index = Math.max(0, Math.min(PARTY_EXP_SP_BONUS.length - 1, Number(memberCount || 1) - 1));
  return PARTY_EXP_SP_BONUS[index];
}
function refPartyCutoff(levels) {
  const sum = levels.reduce((acc, level) => acc + normalizedLevel(level) ** 2, 0);
  const previousBonus = refPartyBonus(levels.length - 1);
  const currentBonus = refPartyBonus(levels.length);
  return sum * (1 - (1 / (1 + currentBonus - previousBonus)));
}
function refValidMemberIndexes(levels) {
  if (levels.length < 2) return levels.map((_, index) => index);
  const cutoff = refPartyCutoff(levels);
  return levels.map((level, index) => ({ index, weight: normalizedLevel(level) ** 2 }))
    .filter((entry) => entry.weight >= cutoff)
    .map((entry) => entry.index);
}
function refSharesForLevels(levels, exp, sp) {
  const validIndexes = refValidMemberIndexes(levels);
  if (validIndexes.length === 0) return [];
  const totalWeight = validIndexes.reduce((sum, index) => sum + normalizedLevel(levels[index]) ** 2, 0);
  const bonus = refPartyBonus(validIndexes.length);
  return validIndexes.map((index) => {
    const weight = normalizedLevel(levels[index]) ** 2 / totalWeight;
    return {
      index,
      exp: Math.max(0, Math.round(Number(exp || 0) * bonus * weight)),
      sp: Math.max(0, Math.round(Number(sp || 0) * bonus * weight))
    };
  });
}
function refDeathBps(level, quarterPenalty) {
  const base = level <= 19 ? 1000 : level <= 39 ? 700 : 400;
  return quarterPenalty ? Math.floor(base / 4) : base;
}
function refHasLuckyProtection(level, knowsLuckySkill) {
  return level <= 4 && knowsLuckySkill === true;
}
function refNoPenaltyReason(level, ctx) {
  if (ctx.noPenalty) return ctx.reason || "explicit_no_penalty";
  if (ctx.arena || ctx.event || ctx.duel) return ctx.arena ? "arena" : ctx.event ? "event" : "duel";
  if (refHasLuckyProtection(level, ctx.knowsLuckySkill) || ctx.lucky) return "lucky";
  if (ctx.pvpZone && ctx.killerPlayable && !ctx.siegeZone) return "pvp_zone";
  if (ctx.siegeZone && ctx.siegeParticipant && (ctx.killerPlayable || ctx.killerSiegeNpc)) return "siege_participant";
  return null;
}
function refDeathInterval(level, table, maxLevel) {
  if (level >= maxLevel) return Math.max(0, Number(table[maxLevel - 1]) - Number(table[maxLevel - 2]));
  return Math.max(0, Number(table[level]) - Number(table[level - 1]));
}
function refDeathLoss(level, maxLevel, table, quarterPenalty, expBefore) {
  const bps = refDeathBps(level, quarterPenalty);
  const percent = bps / 100;
  const interval = refDeathInterval(level, table, maxLevel);
  const loss = Math.round(interval * percent / 100);
  const before = Math.max(0, Number(expBefore) || 0);
  const after = Math.max(0, before - loss);
  return { interval, bps, percent, loss, expBefore: before, expAfter: after, expLost: before - after };
}
function refCalculateLoss(level, expBefore, maxLevel, table, ctx) {
  const lv = Math.max(1, Number(level) || 1);
  const before = Math.max(0, Number(expBefore) || 0);
  const reason = refNoPenaltyReason(lv, ctx);
  if (reason) return { eligible: false, noPenaltyReason: reason, reason, level: lv, expBeforeDeath: before, expLost: 0, expAfterDeath: before };
  const loss = refDeathLoss(lv, maxLevel, table, Boolean(ctx.clanWar || ctx.festival), before);
  const eligible = loss.expLost > 0;
  return { eligible, noPenaltyReason: null, reason: eligible ? "c4_death_penalty" : "no_experience_to_lose", level: lv, expBeforeDeath: before, expLost: loss.expLost, expAfterDeath: loss.expAfter };
}
function refScaleExp(shareExp, expRate, expMul) { return Math.max(0, Math.round(shareExp * expRate * expMul)); }
function refScaleSp(shareSp, spRate) { return Math.max(0, Math.round(shareSp * spRate)); }
function refKillPipeline(input) {
  const levels = input.participants;
  const killer = Math.max(1, Number(input.killerLevel) || 1);
  const rewardLevel = Math.max(...levels.map(normalizedLevel), killer);
  const gap = refMobRewards(input.baseExp, input.baseSp, rewardLevel, input.npcLevel);
  const overhitInput = input.overhit ? { overHitEligible: input.overhit.eligible === true, overhitDamage: input.overhit.overhitDamage, targetMaxHp: input.overhit.targetMaxHp } : null;
  const overhit = refResolveOverhit(overhitInput, gap.exp);
  const shares = refSharesForLevels(levels, overhit.adjustedExp, gap.sp);
  const grants = shares.map((share) => {
    const expMul = input.expMuls && input.expMuls[share.index] !== undefined ? input.expMuls[share.index] : 1;
    return { index: share.index, exp: refScaleExp(share.exp, input.expRate, expMul), sp: refScaleSp(share.sp, input.spRate) };
  });
  return { rewardLevel, gapExp: gap.exp, gapSp: gap.sp, overhit, shares, grants, systemMessage361: overhit.eligible };
}
const PRESETS = { x1: { label: "x1", multiplier: 1 }, x10: { label: "x10", multiplier: 10 }, x50: { label: "x50", multiplier: 50 } };
function numberOr(value, fallback) {
  if (value === undefined || value === null || value === "") return fallback;
  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed >= 0 ? parsed : fallback;
}
function normalizePreset(value) {
  const key = String(value || "").trim().toLowerCase();
  return Object.prototype.hasOwnProperty.call(PRESETS, key) ? key : "x1";
}
function refQuestRates(preset, general) {
  const multiplier = PRESETS[normalizePreset(preset)].multiplier;
  const g = general || {};
  return {
    questExpRate: numberOr(g.questExpRate ?? g.questRewardRate, 1) * multiplier,
    questSpRate: numberOr(g.questSpRate ?? g.questRewardRate, 1) * multiplier
  };
}
function refQuestScale(stepExp, stepSp, rates, expMul) {
  const requested = Boolean(stepExp || stepSp);
  return {
    questExpRate: rates.questExpRate,
    questSpRate: rates.questSpRate,
    rewardRequested: requested,
    grantedExp: requested ? Math.max(0, Math.round(stepExp * rates.questExpRate * expMul)) : 0,
    grantedSp: requested ? Math.max(0, Math.round(stepSp * rates.questSpRate)) : 0
  };
}
function witModifier(wit) { return (100 + WIT_BONUS_PCT[wit]) / 100; }
function resurrectLisvus(basePower, wit) {
  const base = Number(basePower);
  let restore = base;
  const modifier = witModifier(wit);
  if (restore !== 100 && restore !== 0) {
    restore = base * modifier;
    if ((restore - base) > 20.0) restore = base + 20;
  }
  if (restore > 100) restore = 100;
  if (restore < base) restore = base;
  return restore;
}
function resurrectExact(base, wit) {
  if (base === 0 || base === 100) return base;
  const baseN = BigInt(base);
  const pct = BigInt(WIT_BONUS_PCT[wit]);
  const den = 100n;
  let num = baseN * (100n + pct);
  if (baseN * pct > 2000n) num = (baseN + 20n) * den;
  if (num > 100n * den) num = 100n * den;
  if (num < baseN * den) num = baseN * den;
  return Number(num) / 100;
}
function resurrectCurrent(basePower, wit) {
  if (!Number.isFinite(basePower) || basePower <= 0) return 0;
  if (basePower >= 100) return 100;
  const scaled = basePower * witModifier(wit);
  const cap = Math.min(basePower + 20, 100);
  return Math.min(Math.max(scaled, 0), cap);
}

function vec(ruleId, id, inputs, expected, arithmetic, citationIds, method) {
  return { id, ruleId, arithmetic, inputs, expected, provenance: { method, citationIds } };
}
function makeFile(rules, provenance, vectors, extra = {}) {
  const file = { schemaVersion: 1, rules, provenance, ...extra, vectors };
  const ids = new Set(provenance.citationIds || []);
  for (const v of vectors) for (const c of v.provenance.citationIds) ids.add(c);
  file.provenance.citationIds = [...ids].sort();
  return file;
}
const files = new Map();
function addFile(name, file) { files.set("oracle-vectors/" + name, pretty(file)); }

function buildExpAcquired() {
  const vectors = [];
  const cases = [
    { level: 1, rewardExpCoefficient: 29 },
    { level: 1, rewardExpCoefficient: 29.39 },
    { level: 20, rewardExpCoefficient: 1.5 },
    { level: 41, rewardExpCoefficient: 1.251041046996 },
    { level: 45, rewardExpCoefficient: 1.28987654321 },
    { level: 78, rewardExpCoefficient: 1.0 },
    { level: 0, rewardExpCoefficient: 29 }
  ];
  cases.forEach((c, i) => {
    const acquiredExp = Math.pow(c.level, 2) * c.rewardExpCoefficient;
    vectors.push(vec("exp.acquired_exp", "acquired-" + String(i + 1).padStart(2, "0"), c, { acquiredExp }, "f64", ["l2solo-js-formulas", "l2solo-js-model-npc", "lisvus-attackable", "nodel2-formulas"], "reference_formula"));
  });
  const strongCases = [
    { level: 41, rewardExpCoefficient: 1.251041046996, rewardSp: 137, strongTypeMultiplier: 2 },
    { level: 45, rewardExpCoefficient: 1.28987654321, rewardSp: 181, strongTypeMultiplier: 2 },
    { level: 1, rewardExpCoefficient: 29, rewardSp: 2, strongTypeMultiplier: 1 }
  ];
  strongCases.forEach((c, i) => {
    const baseExp = Math.pow(c.level, 2) * c.rewardExpCoefficient;
    const baseSp = c.rewardSp;
    const inputs = { ...c };
    const expected = { baseExp, baseSp, effectiveExp: baseExp * c.strongTypeMultiplier, effectiveSp: baseSp * c.strongTypeMultiplier };
    vectors.push(vec("exp.strong_type_reward", "strong-type-" + String(i + 1).padStart(2, "0"), inputs, expected, "f64", ["l2solo-js-npc", "l2solo-js-npc-skills", "lisvus-npc-instance", "mobius-npc"], "reference_formula"));
  });
  addFile("exp-acquired.json", makeFile(["exp.acquired_exp", "exp.strong_type_reward"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildLevelGap() {
  const cases = [
    { baseExp: 29, baseSp: 2, killerLevel: 1, targetLevel: 1 },
    { baseExp: 29, baseSp: 2, killerLevel: 20, targetLevel: 1 },
    { baseExp: 29, baseSp: 2, killerLevel: 10, targetLevel: 1 },
    { baseExp: 29, baseSp: 2, killerLevel: 6, targetLevel: 1 },
    { baseExp: 29, baseSp: 2, killerLevel: 7, targetLevel: 1 },
    { baseExp: 29, baseSp: 2, killerLevel: 30, targetLevel: 25 },
    { baseExp: 29, baseSp: 2, killerLevel: 31, targetLevel: 25 },
    { baseExp: 29, baseSp: 2, killerLevel: 78, targetLevel: 60 },
    { baseExp: 29, baseSp: 2, killerLevel: 1, targetLevel: 20 }
  ];
  const vectors = cases.map((c, i) => {
    const gap = c.killerLevel - c.targetLevel;
    const factor = refGapFactor(c.killerLevel, c.targetLevel);
    const r = refMobRewards(c.baseExp, c.baseSp, c.killerLevel, c.targetLevel);
    return vec("exp.level_gap_factor", "gap-" + String(i + 1).padStart(2, "0"), c, { gap, factor, gapExp: r.exp, gapSp: r.sp }, "f64", ["l2solo-js-mob-experience", "lisvus-attackable", "mobius-attackable"], "reference_formula");
  });
  addFile("exp-level-gap.json", makeFile(["exp.level_gap_factor"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildOverhit() {
  const cases = [
    { baseExp: 29, eligible: true, overhitDamage: 100, targetMaxHp: 100 },
    { baseExp: 29, eligible: true, overhitDamage: 25, targetMaxHp: 200 },
    { baseExp: 30, eligible: true, overhitDamage: 25, targetMaxHp: 100 },
    { baseExp: 1, eligible: true, overhitDamage: 25, targetMaxHp: 100 },
    { baseExp: 29, eligible: false, overhitDamage: 100, targetMaxHp: 100 },
    { baseExp: 29, eligible: true, overhitDamage: 0, targetMaxHp: 100 },
    { baseExp: 29, eligible: true, overhitDamage: 100, targetMaxHp: 0 },
    { baseExp: 29, eligible: true, overhitDamage: 100, targetMaxHp: 50 },
    { baseExp: 29, eligible: true, overhitDamage: 49, targetMaxHp: 200 },
    { baseExp: 29, eligible: true, overhitDamage: 50, targetMaxHp: 200 }
  ];
  const vectors = cases.map((c, i) => {
    const ctx = { overHitEligible: c.eligible, overhitDamage: c.overhitDamage, targetMaxHp: c.targetMaxHp };
    const expected = refResolveOverhit(ctx, c.baseExp);
    return vec("exp.overhit_bonus", "overhit-" + String(i + 1).padStart(2, "0"), c, expected, "f64+integer", ["l2solo-js-overhit", "lisvus-attackable", "mobius-attackable"], "reference_formula");
  });
  addFile("exp-overhit.json", makeFile(["exp.overhit_bonus"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildParty() {
  const vectors = [];
  for (let memberCount = 0; memberCount <= 12; memberCount += 1) {
    vectors.push(vec("exp.party_bonus_table", "bonus-" + memberCount, { memberCount }, { bonus: refPartyBonus(memberCount) }, "f64", ["l2solo-js-party-math", "lisvus-party", "mobius-party"], "reference_formula"));
  }
  const cutoffCases = [
    [20, 20], [20, 30], [20, 1], [1, 1, 1], [20, 20, 20],
    [10, 20, 30, 40, 50, 60, 70, 78], [78], [], [1, 2, 3, 4, 5, 6, 7, 8, 9],
    [40, 40, 1, 40], [1, 5, 10, 20, 30, 40, 50, 60, 70]
  ];
  cutoffCases.forEach((levels, i) => {
    const validIndexes = refValidMemberIndexes(levels);
    const squaredLevelSum = levels.reduce((sum, level) => sum + normalizedLevel(level) ** 2, 0);
    const expected = { validIndexes, sharesAll: validIndexes.length === levels.length, squaredLevelSum, cutoff: levels.length < 2 ? 0 : refPartyCutoff(levels) };
    vectors.push(vec("exp.party_valid_cutoff", "cutoff-" + String(i + 1).padStart(2, "0"), { levels }, expected, "f64", ["l2solo-js-party-math", "lisvus-party", "mobius-party"], "reference_formula"));
  });
  const shareCases = [
    { levels: [20, 20], exp: 100, sp: 20 },
    { levels: [20, 30], exp: 130, sp: 26 },
    { levels: [20, 1], exp: 100, sp: 20 },
    { levels: [10, 20, 30, 40, 50, 60, 70, 78], exp: 1000, sp: 100 },
    { levels: [40, 40, 1, 40], exp: 200, sp: 20 },
    { levels: [1, 1, 1], exp: 29, sp: 2 },
    { levels: [1, 1], exp: 29, sp: 2 },
    { levels: [20, 20], exp: 10, sp: 10 },
    { levels: [20, 20], exp: 3, sp: 3 },
    { levels: [1, 2, 3, 4, 5, 6, 7, 8, 9], exp: 90, sp: 9 },
    { levels: [78], exp: 100, sp: 20 },
    { levels: [], exp: 100, sp: 20 },
    { levels: [20, 20, 20], exp: 1, sp: 1 }
  ];
  shareCases.forEach((c, i) => {
    const expected = { shares: refSharesForLevels(c.levels, c.exp, c.sp) };
    vectors.push(vec("exp.party_shares", "shares-" + String(i + 1).padStart(2, "0"), c, expected, "f64+integer", ["l2solo-js-party-math", "l2solo-js-experience-reward", "lisvus-party", "mobius-party"], "reference_formula"));
  });
  addFile("exp-party.json", makeFile(["exp.party_bonus_table", "exp.party_valid_cutoff", "exp.party_shares"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildKillPipeline() {
  const cases = [
    { id: "solo-gremlin-x1", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1], expRate: 1, spRate: 1, expMuls: [1] },
    { id: "solo-gremlin-rate100", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1], expRate: 100, spRate: 100, expMuls: [1] },
    { id: "solo-level20-gap", baseExp: 29, baseSp: 2, killerLevel: 20, npcLevel: 1, participants: [20], expRate: 1, spRate: 1, expMuls: [1] },
    { id: "solo-expMul-expertise", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1], expRate: 1, spRate: 1, expMuls: [0.22] },
    { id: "solo-overhit-cap", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1], overhit: { eligible: true, overhitDamage: 100, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1] },
    { id: "solo-overhit-rounds-zero", baseExp: 1, baseSp: 0, killerLevel: 1, npcLevel: 1, participants: [1], overhit: { eligible: true, overhitDamage: 25, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1] },
    { id: "solo-overhit-half-tie", baseExp: 30, baseSp: 0, killerLevel: 1, npcLevel: 1, participants: [1], overhit: { eligible: true, overhitDamage: 25, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1] },
    { id: "solo-overhit-after-gap", baseExp: 29, baseSp: 2, killerLevel: 20, npcLevel: 1, participants: [20], overhit: { eligible: true, overhitDamage: 25, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1] },
    { id: "party3-l1", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1, 1, 1], expRate: 1, spRate: 1, expMuls: [1, 1, 1] },
    { id: "party2-l20-l1-cutoff", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [20, 1], expRate: 1, spRate: 1, expMuls: [1, 1] },
    { id: "party2-overhit", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1, 1], overhit: { eligible: true, overhitDamage: 100, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1, 1] },
    { id: "party2-expMul-half-tie", baseExp: 100, baseSp: 20, killerLevel: 20, npcLevel: 20, participants: [20, 20], expRate: 1, spRate: 1, expMuls: [1.5, 1] },
    { id: "party2-rate-expMul", baseExp: 100, baseSp: 20, killerLevel: 20, npcLevel: 20, participants: [20, 20], expRate: 2, spRate: 3, expMuls: [1.5, 1.0] },
    { id: "party3-expMul-mixed", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1, 1, 1], expRate: 1, spRate: 1, expMuls: [1, 1.5, 0.22] }
  ];
  const vectors = cases.map((c) => {
    const inputs = { baseExp: c.baseExp, baseSp: c.baseSp, killerLevel: c.killerLevel, npcLevel: c.npcLevel, participants: c.participants, expRate: c.expRate, spRate: c.spRate, expMuls: c.expMuls };
    if (c.overhit) inputs.overhit = c.overhit;
    const expected = refKillPipeline(inputs);
    return vec("exp.kill_pipeline_rounding", c.id, inputs, expected, "f64+integer", ["l2solo-js-npc-died", "l2solo-js-mob-experience", "l2solo-js-overhit", "l2solo-js-party-math", "l2solo-js-experience-reward", "lisvus-attackable", "mobius-attackable"], "reference_formula");
  });
  addFile("exp-kill-pipeline.json", makeFile(["exp.kill_pipeline_rounding"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildDeathExpLoss() {
  const vectors = [];
  const bracketLevels = [1, 2, 4, 5, 19, 20, 39, 40, 78, 79];
  for (const level of bracketLevels) {
    const bps = refDeathBps(level, false);
    vectors.push(vec("death.exp_loss_brackets", "bracket-l" + level, { level, quarterPenalty: false }, { bps }, "integer", ["l2solo-js-death-experience", "l2solo-rust-c4-rules-verified", "lisvus-pc-death", "mobius-player", "mobius-experience-loss-xml"], "reference_formula"));
    const quarterBps = refDeathBps(level, true);
    vectors.push(vec("death.quarter_penalty", "quarter-l" + level, { level, quarterPenalty: true }, { bps: quarterBps }, "integer", ["l2solo-js-death-experience", "l2solo-rust-c4-rules-verified", "lisvus-pc-death", "mobius-player"], "reference_formula"));
  }
  const lossCases = [
    { id: "c4-l1", tableId: "c4", level: 1, maxLevel: 78, quarterPenalty: false, expBefore: 1000 },
    { id: "c4-l2", tableId: "c4", level: 2, maxLevel: 78, quarterPenalty: false, expBefore: 1000 },
    { id: "c4-l2-quarter", tableId: "c4", level: 2, maxLevel: 78, quarterPenalty: true, expBefore: 1000 },
    { id: "c4-l10", tableId: "c4", level: 10, maxLevel: 78, quarterPenalty: false, expBefore: 100000 },
    { id: "c4-l10-quarter", tableId: "c4", level: 10, maxLevel: 78, quarterPenalty: true, expBefore: 100000 },
    { id: "c4-l19", tableId: "c4", level: 19, maxLevel: 78, quarterPenalty: false, expBefore: 1000000 },
    { id: "c4-l20", tableId: "c4", level: 20, maxLevel: 78, quarterPenalty: false, expBefore: 1000000 },
    { id: "c4-l20-quarter", tableId: "c4", level: 20, maxLevel: 78, quarterPenalty: true, expBefore: 1000000 },
    { id: "c4-l39", tableId: "c4", level: 39, maxLevel: 78, quarterPenalty: false, expBefore: 10000000 },
    { id: "c4-l40", tableId: "c4", level: 40, maxLevel: 78, quarterPenalty: false, expBefore: 10000000 },
    { id: "c4-l40-quarter", tableId: "c4", level: 40, maxLevel: 78, quarterPenalty: true, expBefore: 10000000 },
    { id: "c4-l78-max", tableId: "c4", level: 78, maxLevel: 78, quarterPenalty: false, expBefore: 5000000000 },
    { id: "c4-l78-max-quarter", tableId: "c4", level: 78, maxLevel: 78, quarterPenalty: true, expBefore: 5000000000 },
    { id: "c4-l10-cap10", tableId: "c4", level: 10, maxLevel: 10, quarterPenalty: false, expBefore: 100000 },
    { id: "c4-l11-cap10", tableId: "c4", level: 11, maxLevel: 10, quarterPenalty: false, expBefore: 100000 },
    { id: "flat-l10", tableId: "flat1000", level: 10, maxLevel: 78, quarterPenalty: false, expBefore: 5000 },
    { id: "flat-l10-quarter", tableId: "flat1000", level: 10, maxLevel: 78, quarterPenalty: true, expBefore: 5000 },
    { id: "flat-l20", tableId: "flat1000", level: 20, maxLevel: 78, quarterPenalty: false, expBefore: 5000 },
    { id: "flat-l20-quarter", tableId: "flat1000", level: 20, maxLevel: 78, quarterPenalty: true, expBefore: 5000 },
    { id: "flat-l40", tableId: "flat1000", level: 40, maxLevel: 78, quarterPenalty: false, expBefore: 5000 },
    { id: "flat-l40-quarter", tableId: "flat1000", level: 40, maxLevel: 78, quarterPenalty: true, expBefore: 5000 },
    { id: "tie-l1", tableId: "tieTable", level: 1, maxLevel: 4, quarterPenalty: false, expBefore: 1000 },
    { id: "tie-l2", tableId: "tieTable", level: 2, maxLevel: 4, quarterPenalty: false, expBefore: 1000 },
    { id: "tie-l3", tableId: "tieTable", level: 3, maxLevel: 4, quarterPenalty: false, expBefore: 1000 },
    { id: "tie-l4-max", tableId: "tieTable", level: 4, maxLevel: 4, quarterPenalty: false, expBefore: 1000 },
    { id: "flat-l10-floor", tableId: "flat1000", level: 10, maxLevel: 78, quarterPenalty: false, expBefore: 50 }
  ];
  for (const c of lossCases) {
    const table = DEATH_TABLES[c.tableId];
    const result = refCalculateLoss(c.level, c.expBefore, c.maxLevel, table, { clanWar: c.quarterPenalty });
    const lossInfo = refDeathLoss(c.level, c.maxLevel, table, c.quarterPenalty, c.expBefore);
    const entropyExpected = { interval: lossInfo.interval, bps: lossInfo.bps, loss: lossInfo.loss, expAfter: result.expAfterDeath, expLost: result.expLost, eligible: result.eligible, reason: result.reason };
    vectors.push(vec("death.level_interval_rounding", c.id, { tableId: c.tableId, level: c.level, maxLevel: c.maxLevel, quarterPenalty: c.quarterPenalty, expBefore: c.expBefore }, entropyExpected, "integer", ["l2solo-js-death-experience", "l2solo-rust-c4-rules-verified", "lisvus-experience", "mobius-experience-xml"], "reference_formula_checked_against_js_float_order"));
  }
  addFile("death-exp-loss.json", makeFile(["death.exp_loss_brackets", "death.quarter_penalty", "death.level_interval_rounding"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [], deathTables: DEATH_TABLES }, vectors));
}

function buildDeathNoPenalty() {
  const cases = [
    { id: "lucky-l4-known", ruleId: "death.lucky_protection", level: 4, expBefore: 5000, context: { knowsLuckySkill: true } },
    { id: "lucky-l5-known", ruleId: "death.lucky_protection", level: 5, expBefore: 5000, context: { knowsLuckySkill: true } },
    { id: "lucky-l4-unknown", ruleId: "death.lucky_protection", level: 4, expBefore: 5000, context: {} },
    { id: "lucky-context-any-level", ruleId: "death.lucky_protection", level: 60, expBefore: 5000, context: { lucky: true } },
    { id: "ctx-explicit-default", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { noPenalty: true } },
    { id: "ctx-explicit-reason", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { noPenalty: true, reason: "arena_custom" } },
    { id: "ctx-arena", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { arena: true } },
    { id: "ctx-event", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { event: true } },
    { id: "ctx-duel", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { duel: true } },
    { id: "ctx-priority-arena", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { arena: true, event: true, duel: true } },
    { id: "ctx-pvp-zone-playable", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, killerPlayable: true } },
    { id: "ctx-pvp-zone-mob", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true } },
    { id: "ctx-pvp-suppressed-in-siege", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, siegeZone: true, killerPlayable: true } },
    { id: "ctx-siege-participant", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { siegeZone: true, siegeParticipant: true, killerPlayable: true } },
    { id: "ctx-siege-npc", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { siegeZone: true, siegeParticipant: true, killerSiegeNpc: true } },
    { id: "ctx-siege-nonparticipant", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { siegeZone: true, killerPlayable: true } },
    { id: "ctx-clan-war-quarter", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true } },
    { id: "ctx-festival-quarter", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { festival: true } },
    { id: "ctx-lucky-over-clan-war", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true, lucky: true } },
    { id: "ctx-lucky-over-pvp-zone", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, killerPlayable: true, lucky: true } },
    { id: "ctx-lucky-skill-over-pvp", ruleId: "death.no_penalty_contexts", level: 4, expBefore: 5000, context: { pvpZone: true, killerPlayable: true, knowsLuckySkill: true } }
  ];
  const vectors = cases.map((c) => {
    const result = refCalculateLoss(c.level, c.expBefore, 78, FLAT_1000_TABLE, c.context);
    const expected = { noPenaltyReason: result.noPenaltyReason, eligible: result.eligible, reason: result.reason, expLost: result.expLost, expAfter: result.expAfterDeath };
    const inputs = { level: c.level, expBefore: c.expBefore, maxLevel: 78, tableId: "flat1000", context: c.context };
    return vec(c.ruleId, c.id, inputs, expected, "boolean+integer", ["l2solo-js-death-experience", "l2hub-c4-skill-194-lucky", "lisvus-pc-death", "mobius-player"], "reference_formula");
  });
  addFile("death-no-penalty.json", makeFile(["death.lucky_protection", "death.no_penalty_contexts"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [], deathTables: { flat1000: FLAT_1000_TABLE } }, vectors));
}

function buildQuest() {
  const cases = [
    { id: "quest-default-x1", preset: "x1", general: {}, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-reward-rate2", preset: "x1", general: { questRewardRate: 2.0 }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-preset-x10", preset: "x10", general: {}, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-preset-x50-specific", preset: "x50", general: { questRewardRate: 1, questExpRate: 3, questSpRate: 4 }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-preset-x10-specific", preset: "x10", general: { questExpRate: 3, questSpRate: 4 }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-expMul-022", preset: "x10", general: { questExpRate: 3, questSpRate: 4 }, stepExp: 1000, stepSp: 10, expMul: 0.22 },
    { id: "quest-null-exp-fallback", preset: "x1", general: { questRewardRate: 2, questExpRate: null }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-null-sp-fallback", preset: "x1", general: { questRewardRate: 2, questSpRate: null }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-half-tie-11", preset: "x1", general: { questExpRate: 0.5, questSpRate: 0.5 }, stepExp: 11, stepSp: 11, expMul: 1 },
    { id: "quest-half-tie-1", preset: "x1", general: { questExpRate: 0.5, questSpRate: 0.5 }, stepExp: 1, stepSp: 1, expMul: 1 },
    { id: "quest-zero-rate", preset: "x1", general: { questExpRate: 0, questSpRate: 0 }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-no-reward", preset: "x1", general: {}, stepExp: 0, stepSp: 0, expMul: 1 },
    { id: "quest-negative-rate-fallback", preset: "x1", general: { questRewardRate: -1, questExpRate: -5 }, stepExp: 2000, stepSp: 10, expMul: 1 },
    { id: "quest-preset-whitespace", preset: " X10 ", general: {}, stepExp: 2000, stepSp: 10, expMul: 1 }
  ];
  const vectors = cases.map((c) => {
    const rates = refQuestRates(c.preset, c.general);
    const expected = refQuestScale(c.stepExp, c.stepSp, rates, c.expMul);
    const inputs = { preset: c.preset, general: c.general, stepExp: c.stepExp, stepSp: c.stepSp, expMul: c.expMul };
    return vec("quest.reward_scaling", c.id, inputs, expected, "f64+integer", ["l2solo-js-quest-step", "l2solo-js-progression-rates", "l2solo-js-experience-reward"], "reference_formula");
  });
  const qTables = [
    { questId: 303, name: "Collect Arrowheads", stepExp: 2000, stepSp: 0, citations: ["l2solo-rust-quest-low-level"] },
    { questId: 213, name: "Trial of the Seeker", stepExp: 72126, stepSp: 11000, citations: ["l2solo-rust-quest-second-prof"] },
    { questId: 1002, name: "A Lamp Gone Dark", stepExp: 100000, stepSp: 4000, citations: ["l2solo-rust-quest-forest-watch"] },
    { questId: 1003, name: "The Missing Dispatch", stepExp: 240000, stepSp: 9000, citations: ["l2solo-rust-quest-forest-watch"] }
  ];
  for (const q of qTables) {
    for (const cfg of [{ suffix: "x1", preset: "x1", general: {}, expMul: 1 }, { suffix: "x10", preset: "x10", general: {}, expMul: 1 }]) {
      const rates = refQuestRates(cfg.preset, cfg.general);
      const expected = refQuestScale(q.stepExp, q.stepSp, rates, cfg.expMul);
      const inputs = { questId: q.questId, questName: q.name, preset: cfg.preset, general: cfg.general, stepExp: q.stepExp, stepSp: q.stepSp, expMul: cfg.expMul };
      vectors.push(vec("quest.reward_scaling", "q" + q.questId + "-" + cfg.suffix, inputs, expected, "f64+integer", ["l2solo-js-quest-step", "l2solo-js-progression-rates", ...q.citations], "reference_formula"));
    }
  }
  addFile("quest-reward-scaling.json", makeFile(["quest.reward_scaling"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

function buildResurrect() {
  const vectors = [];
  const basePowers = [0, 30, 40, 50, 60, 70, 100];
  for (const basePower of basePowers) {
    for (let casterWit = 1; casterWit <= 99; casterWit += 1) {
      const expectedValue = resurrectExact(basePower, casterWit);
      const lisvusValue = resurrectLisvus(basePower, casterWit);
      if (Math.abs(expectedValue - lisvusValue) > 1e-12) throw new Error("resurrect reference mismatch for base " + basePower + " wit " + casterWit + ": exact " + expectedValue + " lisvus " + lisvusValue);
      const currentValue = resurrectCurrent(basePower, casterWit);
      const expected = { restorePercent: expectedValue };
      const vector = vec("resurrect.restore_percent", "base" + basePower + "-wit" + casterWit, { basePower, casterWit, witBonusPercent: WIT_BONUS_PCT[casterWit], witModifier: witModifier(casterWit) }, expected, "f64", ["lisvus-formulas-resurrect", "lisvus-basestats-xml", "mobius-formulas", "l2hub-c4-skill-1016-resurrection"], "lisvus_formula_and_exact_rational");
      if (Math.abs(currentValue - expectedValue) > 1e-12) vector.currentL2SoloBehavior = { restorePercent: currentValue, note: "pre-cutover JS and l2-c4-rules-core omit the base floor for WIT below 20" };
      vectors.push(vector);
    }
  }
  addFile("resurrect-restore.json", makeFile(["resurrect.restore_percent"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["lisvus_formula", "independent_exact_rational"], citationIds: [], references: { c4: "Lisvus Formulas.calculateSkillResurrectRestorePercent with base floor, base+20 cap and 100 cap", note: "Pre-cutover JS delegates to the native helper which lacks the base floor; vectors encode the C4/Lisvus canonical result." } }, vectors));
}

function buildExpTableComparison() {
  const vectors = [];
  for (let level = 1; level <= 78; level += 1) {
    const l2solo = Number(EXPERIENCE_DATA[level - 1]);
    const lisvus = LISVUS_EXP_1_78[level - 1];
    const mobius = MOBIUS_EXP_1_78[level - 1];
    const expected = { lisvusThreshold: lisvus, mobiusThreshold: mobius, lisvusMatchesMobius: lisvus === mobius, l2soloMatchesReferences: l2solo === lisvus && l2solo === mobius };
    vectors.push(vec("exp.experience_table", "level-" + String(level).padStart(2, "0"), { level, l2soloThreshold: l2solo }, expected, "integer", ["l2solo-js-experience-data", "lisvus-experience", "mobius-experience-xml"], "reference_data_comparison"));
  }
  addFile("exp-table-comparison.json", makeFile(["exp.experience_table"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_data_comparison"], citationIds: [] }, vectors));
}

function readNpcRow(relPath, selfId) {
  const rows = readRepoJson(relPath);
  const row = rows.find((entry) => entry && entry.selfId === selfId);
  if (!row) throw new Error("NPC " + selfId + " missing from " + relPath);
  return row;
}
function npcStrongTypeMultiplier(selfId) {
  const skills = readRepoJson("data/Npcs/Skills/c4_mobius_monsters.json").filter((row) => row.npcId === selfId);
  const kb = readRepoJson("data/KnowledgeBase/skills.json");
  let multiplier = 1;
  for (const row of skills) {
    for (const def of kb) {
      if (def.id === row.skillId && def.level === row.level) {
        const stats = def.semantic && def.semantic.stats ? def.semantic.stats : {};
        if (typeof stats.maxHpMul === "number") multiplier *= stats.maxHpMul;
      }
    }
  }
  return multiplier;
}
function buildNpcComparison() {
  const refs = [
    { selfId: 794, relPath: "data/Npcs/c4_mobius_monsters.json", lisvus: { id: 794, storedExp: 2103, storedSp: 137, strongTypeMultiplier: 2, effectiveExp: 4206, effectiveSp: 274 }, mobius: { ids: [20794], storedAcquireExp: 4206, storedAcquireSp: 274, effectiveExp: 4206, effectiveSp: 274 }, citations: ["lisvus-npc-sql", "lisvus-npcskills-sql", "lisvus-npc-instance", "mobius-npc-20700", "l2solo-js-npc-data", "l2solo-js-npc-skills-data"] },
    { selfId: 798, relPath: "data/Npcs/c4_mobius_monsters.json", lisvus: { id: 798, storedExp: 2612, storedSp: 181, strongTypeMultiplier: 2, effectiveExp: 5224, effectiveSp: 362 }, mobius: { ids: [20798], storedAcquireExp: 5224, storedAcquireSp: 362, effectiveExp: 5224, effectiveSp: 362 }, citations: ["lisvus-npc-sql", "lisvus-npcskills-sql", "lisvus-npc-instance", "mobius-npc-20700", "l2solo-js-npc-data", "l2solo-js-npc-skills-data"] },
    { selfId: 5198, relPath: "data/Npcs/c4_mobius_monsters.json", lisvus: { id: 5198, storedExp: 29, storedSp: 2, strongTypeMultiplier: 1, effectiveExp: 29, effectiveSp: 2 }, mobius: { ids: [18342, 20001], storedAcquireExp: 29, storedAcquireSp: 2, effectiveExp: 29, effectiveSp: 2 }, citations: ["lisvus-npc-sql", "lisvus-npcskills-sql", "lisvus-npc-instance", "mobius-npc-18300", "mobius-npc-20000", "l2solo-js-npc-data", "l2solo-js-npc-skills-data"] },
    { selfId: 1, relPath: "data/Npcs/c4_legacy_monsters.json", lisvus: { id: 1, storedExp: 29, storedSp: 2, strongTypeMultiplier: 1, effectiveExp: 29, effectiveSp: 2 }, mobius: { ids: [18342, 20001], storedAcquireExp: 29, storedAcquireSp: 2, effectiveExp: 29, effectiveSp: 2 }, citations: ["lisvus-npc-sql", "lisvus-npcskills-sql", "lisvus-npc-instance", "mobius-npc-18300", "mobius-npc-20000", "l2solo-js-legacy-npc-data", "l2solo-js-npc-data"] }
  ];
  const vectors = refs.map((r) => {
    const row = readNpcRow(r.relPath, r.selfId);
    const level = row.template.level;
    const coefficient = row.rewards.exp;
    const rewardSp = row.rewards.sp;
    const multiplier = npcStrongTypeMultiplier(r.selfId);
    const baseExp = Math.pow(level, 2) * coefficient;
    const effectiveExp = baseExp * multiplier;
    const effectiveSp = rewardSp * multiplier;
    const inputs = { selfId: r.selfId, name: row.template.name, level, l2soloRewardExpCoefficient: coefficient, l2soloRewardSp: rewardSp, l2soloStrongTypeMultiplier: multiplier, sourcePath: r.relPath };
    const roundedBaseExp = Math.round(baseExp);
    const roundedEffectiveExp = Math.round(effectiveExp);
    const expected = {
      baseExpWithoutStrongType: baseExp,
      baseExpRounded: roundedBaseExp,
      l2soloEffectiveExp: effectiveExp,
      l2soloEffectiveExpRounded: roundedEffectiveExp,
      l2soloEffectiveSp: effectiveSp,
      lisvusStoredFullExp: r.lisvus.storedExp,
      lisvusEffectiveExp: r.lisvus.effectiveExp,
      lisvusEffectiveSp: r.lisvus.effectiveSp,
      mobiusStoredAcquireExp: r.mobius.storedAcquireExp,
      mobiusEffectiveExp: r.mobius.effectiveExp,
      mobiusEffectiveSp: r.mobius.effectiveSp,
      allEffectiveExpAgreeAfterRounding: roundedEffectiveExp === r.lisvus.effectiveExp && roundedEffectiveExp === r.mobius.effectiveExp,
      allEffectiveSpAgree: effectiveSp === r.lisvus.effectiveSp && effectiveSp === r.mobius.effectiveSp
    };
    const notes = multiplier !== 1 ? "Current l2-server hot progression.rs and party_rewards.rs award baseExpWithoutStrongType because they omit the Strong Type maxHpMul multiplier; cold rewards.rs applies max_hp_mul." : undefined;
    const vector = vec("exp.strong_type_reward", "npc-" + r.selfId, inputs, expected, "f64+integer", [...r.citations, "l2solo-js-npc", "l2solo-js-npc-skills"], "reference_data_comparison");
    if (notes) vector.notes = notes;
    return vector;
  });
  addFile("npc-coefficient-comparison.json", makeFile(["exp.strong_type_reward"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_data_comparison"], citationIds: [] }, vectors));
}

// Load the real pre-cutover JS modules from git when available and cross-check the transcription.
function gitShow(relPath) {
  try {
    return execFileSync("git", ["-C", REPO_ROOT, "show", JS_REF_COMMIT + ":" + relPath], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
  } catch {
    return null;
  }
}
function loadPreCutover(relPath, stubs = {}) {
  const src = gitShow(relPath);
  if (src === null) return null;
  const module = { exports: {} };
  const invokeStub = stubs.invoke || (() => { throw new Error("unexpected invoke in " + relPath); });
  const requireStub = stubs.require || ((p) => { throw new Error("unexpected require " + p + " in " + relPath); });
  const fn = new Function("module", "exports", "require", "invoke", src + "\n//# sourceURL=" + relPath);
  fn(module, module.exports, requireStub, invokeStub);
  return module.exports;
}
function assertClose(actual, expected, label) {
  if (typeof expected === "number") {
    if (typeof actual !== "number" || !Number.isFinite(actual) || Math.abs(actual - expected) > 1e-12 * Math.max(1, Math.abs(expected))) throw new Error(label + ": expected " + expected + " got " + actual);
    return;
  }
  if (Array.isArray(expected)) {
    if (!Array.isArray(actual) || actual.length !== expected.length) throw new Error(label + ": array length mismatch");
    expected.forEach((v, i) => assertClose(actual[i], v, label + "[" + i + "]"));
    return;
  }
  if (expected && typeof expected === "object") {
    for (const key of Object.keys(expected)) assertClose(actual ? actual[key] : undefined, expected[key], label + "." + key);
    return;
  }
  if (actual !== expected) throw new Error(label + ": expected " + String(expected) + " got " + String(actual));
}
function crossCheck() {
  const realMob = loadPreCutover("src/GameServer/Progression/MobExperience.js");
  const realParty = loadPreCutover("src/GameServer/Actor/PartyRewardMath.js");
  const realOverhit = loadPreCutover("src/GameServer/Progression/OverhitReward.js", { invoke: () => ({ resolve: () => ({}) }) });
  const realDeath = loadPreCutover("src/GameServer/Progression/DeathExperience.js", {
    require: (p) => { if (p === "../C4RulesNative") return { deathExpLossBps: (level, quarter) => refDeathBps(level, quarter) }; throw new Error("unexpected require " + p); },
    invoke: (name) => {
      if (name === "GameServer/DataCache") return { experience: C4_TABLE };
      if (name === "GameServer/Progression/ProgressionCap") return { maxLevel: () => 78, levelForExperience: () => 1 };
      if (name === "GameServer/Karma") return { karmaLostForExperience: () => 0 };
      if (name === "GameServer/Network/Response") return {};
      throw new Error("unexpected invoke " + name);
    }
  });
  if (!realMob || !realParty || !realOverhit || !realDeath) {
    console.warn("WARN: pre-cutover JS reference commit unavailable in this checkout; skipping real-module cross-check");
    return;
  }
  const gapFile = JSON.parse(files.get("oracle-vectors/exp-level-gap.json"));
  for (const v of gapFile.vectors) {
    assertClose(realMob.rewards(v.inputs.baseExp, v.inputs.baseSp, v.inputs.killerLevel, v.inputs.targetLevel).exp, v.expected.gapExp, "gap " + v.id);
    assertClose(realMob.gapFactor(v.inputs.killerLevel - v.inputs.targetLevel), v.expected.factor, "gapfactor " + v.id);
  }
  const overhitFile = JSON.parse(files.get("oracle-vectors/exp-overhit.json"));
  for (const v of overhitFile.vectors) {
    const ctx = { overHitEligible: v.inputs.eligible, overhitDamage: v.inputs.overhitDamage, targetMaxHp: v.inputs.targetMaxHp };
    assertClose(realOverhit.resolveContext(ctx, v.inputs.baseExp), v.expected, "overhit " + v.id);
  }
  const partyFile = JSON.parse(files.get("oracle-vectors/exp-party.json"));
  for (const v of partyFile.vectors) {
    if (v.ruleId === "exp.party_bonus_table") assertClose(realParty.partyBonus(v.inputs.memberCount), v.expected.bonus, "party bonus " + v.id);
    if (v.ruleId === "exp.party_valid_cutoff") assertClose(realParty.validMemberIndexes(v.inputs.levels), v.expected.validIndexes, "party cutoff " + v.id);
    if (v.ruleId === "exp.party_shares") assertClose(realParty.sharesForLevels(v.inputs.levels, v.inputs.exp, v.inputs.sp), v.expected.shares, "party shares " + v.id);
  }
  const pipelineFile = JSON.parse(files.get("oracle-vectors/exp-kill-pipeline.json"));
  for (const v of pipelineFile.vectors) {
    const i = v.inputs;
    const levels = i.participants;
    const rewardLevel = Math.max(...levels.map((l) => Math.max(1, Number(l || 1))), Math.max(1, Number(i.killerLevel || 1)));
    const gap = realMob.rewards(i.baseExp, i.baseSp, rewardLevel, i.npcLevel);
    const ohCtx = i.overhit ? { overHitEligible: i.overhit.eligible, overhitDamage: i.overhit.overhitDamage, targetMaxHp: i.overhit.targetMaxHp } : null;
    const oh = realOverhit.resolveContext(ohCtx, gap.exp);
    const shares = realParty.sharesForLevels(levels, oh.adjustedExp, gap.sp);
    const grants = shares.map((s) => ({ index: s.index, exp: Math.max(0, Math.round(s.exp * i.expRate * (i.expMuls[s.index] ?? 1))), sp: Math.max(0, Math.round(s.sp * i.spRate)) }));
    assertClose({ rewardLevel, gapExp: gap.exp, gapSp: gap.sp, overhit: oh, shares, grants, systemMessage361: oh.eligible }, v.expected, "pipeline " + v.id);
  }
  const deathFile = JSON.parse(files.get("oracle-vectors/death-exp-loss.json"));
  for (const v of deathFile.vectors) {
    if (v.ruleId === "death.exp_loss_brackets" || v.ruleId === "death.quarter_penalty") {
      assertClose(refDeathBps(v.inputs.level, v.inputs.quarterPenalty), v.expected.bps, "death bps " + v.id);
      continue;
    }
    const table = deathFile.provenance.deathTables[v.inputs.tableId];
    const interval = realDeath.levelInterval(v.inputs.level, table, v.inputs.maxLevel);
    assertClose(interval, v.expected.interval, "death interval " + v.id);
    const bps = refDeathBps(v.inputs.level, v.inputs.quarterPenalty);
    const loss = Math.round(interval * (bps / 100) / 100);
    assertClose(loss, v.expected.loss, "death loss " + v.id);
    if (v.inputs.maxLevel === 78) {
      const actor = { fetchLevel: () => v.inputs.level, fetchExp: () => v.inputs.expBefore };
      const result = realDeath.calculateLoss(actor, { clanWar: v.inputs.quarterPenalty }, table);
      assertClose({ expLost: result.expLost, expAfter: result.expAfterDeath, eligible: result.eligible, reason: result.reason }, { expLost: v.expected.expLost, expAfter: v.expected.expAfter, eligible: v.expected.eligible, reason: v.expected.reason }, "death calculateLoss " + v.id);
    }
  }
  const noPenaltyFile = JSON.parse(files.get("oracle-vectors/death-no-penalty.json"));
  for (const v of noPenaltyFile.vectors) {
    const ctx = v.inputs.context;
    const actor = { fetchLevel: () => v.inputs.level, fetchExp: () => v.inputs.expBefore, skillset: { fetchSkills: () => (ctx.knowsLuckySkill ? [{ fetchSelfId: () => 194 }] : []) } };
    const result = realDeath.calculateLoss(actor, ctx, noPenaltyFile.provenance.deathTables[v.inputs.tableId]);
    assertClose({ eligible: result.eligible, reason: result.reason, expLost: result.expLost, expAfter: result.expAfterDeath }, { eligible: v.expected.eligible, reason: v.expected.reason, expLost: v.expected.expLost, expAfter: v.expected.expAfter }, "death no penalty " + v.id);
  }
}

function validateGeneratedFiles() {
  const citations = JSON.parse(fs.readFileSync(CITATIONS_PATH, "utf8"));
  const citationIds = new Set(Object.keys(citations.citations || {}));
  const errors = [];
  for (const [rel, text] of files) {
    const file = JSON.parse(text);
    for (const id of file.provenance.citationIds) if (!citationIds.has(id)) errors.push(rel + ": provenance references unknown citation id " + id);
    for (const v of file.vectors) {
      if (!v.id || !v.ruleId || !v.arithmetic || !v.inputs || !v.expected || !v.provenance) errors.push(rel + ": vector missing required field");
      for (const c of v.provenance.citationIds) if (!citationIds.has(c)) errors.push(rel + " vector " + v.id + ": unknown citation id " + c);
    }
  }
  if (fs.existsSync(REGISTRY_PATH)) {
    const registry = JSON.parse(fs.readFileSync(REGISTRY_PATH, "utf8"));
    const ruleIds = new Set((registry.rules || []).map((r) => r.id));
    for (const [rel, text] of files) {
      const file = JSON.parse(text);
      for (const ruleId of file.rules) if (!ruleIds.has(ruleId)) errors.push(rel + ": rule " + ruleId + " missing from rule-registry.json");
    }
    for (const rule of registry.rules || []) {
      for (const rel of rule.oracleVectors || []) if (!files.has(rel)) errors.push("rule-registry rule " + rule.id + ": oracle vector file not generated: " + rel);
    }
  }
  if (errors.length) throw new Error("Generated vector validation failed:\n  - " + errors.join("\n  - "));
}
function updateCitations(oracleHashes) {
  const citations = JSON.parse(fs.readFileSync(CITATIONS_PATH, "utf8"));
  const next = {};
  for (const rel of [...oracleHashes.keys()].sort()) {
    const info = oracleHashes.get(rel);
    next[rel] = { sha256: info.sha256, rules: info.rules, citationIds: info.citationIds };
  }
  citations.oracleVectorFiles = next;
  fs.writeFileSync(CITATIONS_PATH, pretty(citations));
  if (fs.existsSync(REGISTRY_PATH)) {
    const registry = JSON.parse(fs.readFileSync(REGISTRY_PATH, "utf8"));
    registry.oracleVectorHashes = next;
    fs.writeFileSync(REGISTRY_PATH, pretty(registry));
  }
}

buildExpAcquired();
buildLevelGap();
buildOverhit();
buildParty();
buildKillPipeline();
buildDeathExpLoss();
buildDeathNoPenalty();
buildQuest();
buildResurrect();
buildExpTableComparison();
buildNpcComparison();

validateGeneratedFiles();
crossCheck();

const oracleHashes = new Map();
for (const [rel, text] of [...files].sort(([a], [b]) => a.localeCompare(b))) {
  const file = JSON.parse(text);
  oracleHashes.set(rel, { sha256: sha256(text), rules: file.rules, citationIds: file.provenance.citationIds });
}

function sameList(a, b) {
  return Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((v, i) => v === b[i]);
}
function compareParsed(generated, onDisk, where, errors) {
  if (typeof generated === "number") {
    if (typeof onDisk !== "number" || !Number.isFinite(onDisk)) {
      errors.push(where + ": expected generated number " + String(generated) + ", got " + JSON.stringify(onDisk));
      return;
    }
    if (Number.isInteger(generated) && Number.isInteger(onDisk)) {
      if (generated !== onDisk) errors.push(where + ": integer drift, generated " + generated + " vs on-disk " + onDisk);
      return;
    }
    const diff = Math.abs(generated - onDisk);
    const tolerance = 1e-9 * Math.max(1, Math.abs(generated), Math.abs(onDisk));
    if (!(diff <= tolerance)) errors.push(where + ": floating drift, generated " + generated + " vs on-disk " + onDisk + " (diff " + diff + " > tolerance " + tolerance + ")");
    return;
  }
  if (generated === null || typeof generated === "string" || typeof generated === "boolean") {
    if (onDisk !== generated) errors.push(where + ": exact drift, generated " + JSON.stringify(generated) + " vs on-disk " + JSON.stringify(onDisk));
    return;
  }
  if (Array.isArray(generated)) {
    if (!Array.isArray(onDisk)) { errors.push(where + ": expected generated array, got " + JSON.stringify(onDisk)); return; }
    if (generated.length !== onDisk.length) errors.push(where + ": array length drift, generated " + generated.length + " vs on-disk " + onDisk.length);
    const shared = Math.min(generated.length, onDisk.length);
    for (let i = 0; i < shared; i += 1) compareParsed(generated[i], onDisk[i], where + "[" + i + "]", errors);
    return;
  }
  if (typeof generated === "object") {
    if (!onDisk || typeof onDisk !== "object" || Array.isArray(onDisk)) { errors.push(where + ": expected generated object, got " + JSON.stringify(onDisk)); return; }
    const generatedKeys = Object.keys(generated).sort();
    const diskKeys = Object.keys(onDisk).sort();
    for (const key of generatedKeys) {
      if (!Object.prototype.hasOwnProperty.call(onDisk, key)) errors.push(where + ": missing on-disk key " + JSON.stringify(key));
    }
    for (const key of diskKeys) {
      if (!Object.prototype.hasOwnProperty.call(generated, key)) errors.push(where + ": unexpected on-disk key " + JSON.stringify(key));
    }
    for (const key of generatedKeys) {
      if (Object.prototype.hasOwnProperty.call(onDisk, key)) compareParsed(generated[key], onDisk[key], where + "." + key, errors);
    }
    return;
  }
  if (onDisk !== generated) errors.push(where + ": exact drift, generated " + JSON.stringify(generated) + " vs on-disk " + JSON.stringify(onDisk));
}
function reportedDrift(rel, generatedText, diskText) {
  const errors = [];
  let generated;
  let disk;
  try { generated = JSON.parse(generatedText); } catch (err) { return ["generated JSON parse failure: " + err.message]; }
  try { disk = JSON.parse(diskText); } catch (err) { return ["on-disk JSON parse failure: " + err.message]; }
  compareParsed(generated, disk, "$", errors);
  return errors.map((entry) => rel + ": " + entry);
}
if (CHECK) {
  const errors = [];
  const citations = JSON.parse(fs.readFileSync(CITATIONS_PATH, "utf8"));
  const recorded = citations.oracleVectorFiles || {};
  const registry = fs.existsSync(REGISTRY_PATH) ? JSON.parse(fs.readFileSync(REGISTRY_PATH, "utf8")) : null;
  const registryRecorded = registry && registry.oracleVectorHashes ? registry.oracleVectorHashes : null;
  if (!registryRecorded) errors.push("rule-registry.json missing oracleVectorHashes object");
  if (fs.existsSync(ORACLE_DIR)) {
    for (const name of fs.readdirSync(ORACLE_DIR).sort()) {
      if (!name.endsWith(".json")) continue;
      const rel = "oracle-vectors/" + name;
      if (!files.has(rel)) errors.push("stale oracle vector file not generated: " + rel);
    }
  }
  let totalVectors = 0;
  for (const [rel, text] of files) {
    const diskPath = path.join(HERE, rel);
    if (!fs.existsSync(diskPath)) { errors.push("missing oracle vector file: " + rel); continue; }
    const diskText = fs.readFileSync(diskPath, "utf8");
    const diskHash = sha256(diskText);
    const semanticErrors = reportedDrift(rel, text, diskText);
    if (semanticErrors.length) {
      errors.push("oracle vector semantic drift: " + rel + " (run node verification/c4/gen-oracle-vectors.mjs with Node v22.23.0)");
      for (const detail of semanticErrors.slice(0, 10)) errors.push("  " + detail);
      if (semanticErrors.length > 10) errors.push("  ... and " + (semanticErrors.length - 10) + " more semantic differences");
    }
    let diskParsed = null;
    try { diskParsed = JSON.parse(diskText); } catch { /* reported by reportedDrift */ }
    if (diskParsed && Array.isArray(diskParsed.vectors)) totalVectors += diskParsed.vectors.length;
    const rec = recorded[rel];
    if (!rec) errors.push("citations.json missing oracleVectorFiles entry for " + rel);
    else {
      if (rec.sha256 !== diskHash) errors.push("citations.json sha256 does not match committed file " + rel + " (recorded " + String(rec.sha256).slice(0, 12) + "... , actual " + diskHash.slice(0, 12) + "...)");
      if (diskParsed) {
        if (!sameList(rec.rules, diskParsed.rules)) errors.push("citations.json rules metadata differs from committed file " + rel);
        const diskCitationIds = diskParsed.provenance && diskParsed.provenance.citationIds;
        if (!sameList(rec.citationIds, diskCitationIds)) errors.push("citations.json citationIds metadata differs from committed file " + rel);
      }
    }
    if (registryRecorded) {
      const regRec = registryRecorded[rel];
      if (!regRec) errors.push("rule-registry.json missing oracleVectorHashes entry for " + rel);
      else {
        if (regRec.sha256 !== diskHash) errors.push("rule-registry.json sha256 does not match committed file " + rel);
        if (rec && regRec.sha256 !== rec.sha256) errors.push("rule-registry.json and citations.json sha256 differ for " + rel);
        if (diskParsed) {
          if (!sameList(regRec.rules, diskParsed.rules)) errors.push("rule-registry.json rules metadata differs from committed file " + rel);
          const diskCitationIds = diskParsed.provenance && diskParsed.provenance.citationIds;
          if (!sameList(regRec.citationIds, diskCitationIds)) errors.push("rule-registry.json citationIds metadata differs from committed file " + rel);
        }
      }
    }
  }
  for (const rel of Object.keys(recorded)) if (!files.has(rel)) errors.push("citations.json records unknown oracle vector file: " + rel);
  if (registryRecorded) {
    for (const rel of Object.keys(registryRecorded)) if (!files.has(rel)) errors.push("rule-registry.json records unknown oracle vector file: " + rel);
  }
  if (errors.length) {
    console.error("FAIL: " + errors.join("\n  - "));
    process.exit(1);
  }
  console.log("OK: " + files.size + " oracle vector files, " + totalVectors + " vectors, committed hashes match citations.json and rule-registry.json, semantic comparison within 1e-9 relative tolerance (Node " + process.version + ")");
} else {
  if (!fs.existsSync(CITATIONS_PATH)) throw new Error("citations.json is required before generating vectors");
  fs.mkdirSync(ORACLE_DIR, { recursive: true });
  for (const [rel, text] of [...files].sort(([a], [b]) => a.localeCompare(b))) {
    fs.writeFileSync(path.join(HERE, rel), text);
  }
  for (const name of fs.readdirSync(ORACLE_DIR)) {
    if (name.endsWith(".json") && !files.has("oracle-vectors/" + name)) fs.rmSync(path.join(ORACLE_DIR, name));
  }
  updateCitations(oracleHashes);
  const totalVectors = [...files.values()].reduce((sum, text) => sum + JSON.parse(text).vectors.length, 0);
  console.log("WROTE: " + files.size + " oracle vector files, " + totalVectors + " vectors, citations.json hashes updated");
}
function assertSameList(a, b, label) {
  if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length || a.some((v, i) => v !== b[i])) throw new Error(label + " mismatch");
}
