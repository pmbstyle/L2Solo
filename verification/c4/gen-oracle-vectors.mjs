#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import { buildD67Vectors, crossCheckD67 } from "./gen-d67-vectors.mjs";
import { buildD45, crossCheckD45 } from "./gen-oracle-vectors-d45.mjs";

function runVerifierJson(c4Flag) {
  const envBin = process.env.L2_VERIFIER_BIN;
  const resolvedEnvBin = envBin
    ? (path.isAbsolute(envBin) ? envBin : path.resolve(REPO_ROOT, envBin))
    : null;
  const candidates = [
    resolvedEnvBin,
    path.join(REPO_ROOT, "target", "release", "l2-base-c4-verifier"),
    path.join(REPO_ROOT, "target", "debug", "l2-base-c4-verifier"),
  ].filter(Boolean);
  for (const bin of candidates) {
    if (fs.existsSync(bin)) {
      const out = execFileSync(bin, [c4Flag, "--json"], {
        cwd: REPO_ROOT,
        encoding: "utf8",
        maxBuffer: 64 * 1024 * 1024,
      });
      return JSON.parse(out);
    }
  }
  const out = execFileSync(
    "cargo",
    ["run", "-q", "--locked", "-p", "l2-base-c4-verifier", "--", c4Flag, "--json"],
    {
      cwd: REPO_ROOT,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    },
  );
  return JSON.parse(out);
}

function collectD2Audit() {
  return runVerifierJson("--c4-item-integrity");
}

function collectD2Reconciliation() {
  return runVerifierJson("--c4-d2-reconciliation");
}

function parseItemListStrict(raw) {
  const items = [];
  const re = /\[(\d+)\((\d+)\)\]/g;
  let last = 0;
  for (const m of raw.matchAll(re)) {
    if (!/^[\s,]*$/.test(raw.slice(last, m.index))) {
      throw new Error(`malformed recipe item list: ${raw}`);
    }
    items.push({ selfId: Number(m[1]), amount: Number(m[2]) });
    last = m.index + m[0].length;
  }
  if (!/^[\s,]*$/.test(raw.slice(last))) {
    throw new Error(`malformed recipe item list: ${raw}`);
  }
  return items;
}

function parseRecipeCsv() {
  const text = fs.readFileSync(path.join(REPO_ROOT, "data/Recipes/recipes.csv"), "utf8");
  const lines = text.split(/\r?\n/);
  if (lines.length && lines[lines.length - 1] === "") lines.pop();
  const recipes = [];
  for (const rawLine of lines) {
    const parts = rawLine.trim().split(";");
    if (parts.length < 11 || !parts[0]) continue;
    recipes.push({
      type: parts[0] === "dwarven" ? "dwarven" : "common",
      name: parts[1] || "",
      recipeId: Number(parts[2].trim()),
      recipeItemId: Number(parts[3].trim()),
      level: Number(parts[4].trim()),
      materials: parseItemListStrict(parts[5] || ""),
      productId: Number(parts[6].trim()),
      productCount: Number(parts[7].trim()),
      npcFee: parseItemListStrict(parts[8] || ""),
      mpCost: Number(parts[9].trim()),
      successRate: Number(parts[10].trim()),
    });
  }
  return { recipes };
}

// Expected vector values come from independent reference formulas and public C4/L2Solo
// references, never from calling Rust. crossCheck() replays the real pre-cutover JS
// modules for the exp/death/quest/rates/karma/PvP families and for the D2
// drops-deep-blue, drops-roll, spoil, inventory-capacity, warehouse-capacity, shop-sell and
// trade-capacity vectors; the karma replay covers Karma.js wash/lost only: the death-loss PvP-zone
// suppression is a reference-formula transcription of the unexported
// DeathExperience.karmaLost path, not a direct callback. For M2-2 the replay loads
// real Die.js and PkDropPolicy.js; PkDeathDrop.js is only stubbed to record whether
// Die.js invokes the drop, and the derivation outcome is checked through
// DeathExperience.calculateLoss.
// economy-adena-stack and warehouse use reference_formula provenance only (Adena/stack/
// warehouse fee/conservation arithmetic is proved in l2-economy-lean, with no JS replay
// hook); warehouse-capacity admission vectors use reference_formula from the proved
// C4Spec model while its capacity/ExStorage components are cross-checked against real
// PersonalWarehouseLimits.js/InventoryLimits.js/PrivateStoreLimits.js.

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, "../..");
const ORACLE_DIR = path.join(HERE, "oracle-vectors");
const CITATIONS_PATH = path.join(HERE, "citations.json");
const REGISTRY_PATH = path.join(HERE, "rule-registry.json");
const JS_REF_COMMIT = "b7df731ac2c00d773611f4e354ed4615398aa414";
const CLI_ARGS = process.argv.slice(2);
const CHECK = CLI_ARGS.includes("--check");
const WRITE = CLI_ARGS.includes("--write");
// Reference/lead owns rule-registry.json in the shared worktree; --skip-registry updates
// oracle vectors and citations.json only (the registry hash sync is reported separately).
const SKIP_REGISTRY = CLI_ARGS.includes("--skip-registry");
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

// Data tables pinned to the pre-cutover reference commit when git history is
// available (gitShow falls back to the working tree in a shallow checkout).
function pinnedRepoJson(rel) {
  const text = gitShow(rel);
  return text !== null ? JSON.parse(text) : readRepoJson(rel);
}
const ACTIVE_SKILLS = readRepoJson("data/Skills/Active/active.json");
const PET_STATS = pinnedRepoJson("data/Pets/c4-stats.json");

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
  // Internal provisional canonical (DEC-27, four-build cross-check): the stored
  // double multiplier 1 + ratio is applied to the double base and truncated
  // toward zero. Pre-cutover JS Math.round is a recorded public/runtime divergence.
  const bonusExp = Math.trunc(normalExp * bonusRatio);
  return { eligible: bonusExp > 0, baseExp: normalExp, bonusRatio, bonusExp, adjustedExp: normalExp + bonusExp };
}
// Internal provisional canonical party model (v2.1, DEC-25):
// table index 0..9 = [1.0, 1.0, 1.3, 1.39, 1.5, 1.54, 1.58, 1.63, 1.67, 1.72];
// lowLevelCount = eligible members with maxLevel - level >= 20 (excluded from
// bonus count only; still in sum(level^2) and shares/remainder); bonusIndex =
// max(0, eligibleCount - lowLevelCount); empty or eligibleCount > 9 -> bonus
// exactly 1.0 without partyexprate; 1..9 -> partyexprate * table[index].
// Pool = (partyDamage/totalDamage) * base (bonus NOT in pool); member share =
// trunc(pool * bonus * level^2 / sum(level^2)); remainder target = trunc(pool)
// (before bonus), rem = max(0, target - sum trunc), distributed one unit at a
// time to rolls[k] % eligibleCount (EXP/SP independently). Public C4 contradicts
// 1.72/no-cutoff/truncation+remainder; frozen runtime keeps 1.71/2500/cutoff.
const PARTY_EXP_SP_BONUS = [1, 1, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.72];
function normalizedLevel(level) { return Math.max(1, Number(level || 1)); }
function refPartyBonusByCount(count, partyExprate = 1) {
  const n = Math.max(0, Number(count || 0));
  if (n === 0 || n > 9) return 1;
  return Number(partyExprate) * PARTY_EXP_SP_BONUS[n];
}
function refPartyBonusIndex(levels) {
  return Math.max(0, levels.length - refPartyLowLevelCount(levels));
}
function refPartyLowLevelCount(levels) {
  if (!levels.length) return 0;
  const norm = levels.map(normalizedLevel);
  const maxLevel = Math.max(...norm);
  return norm.filter((level) => maxLevel - level >= 20).length;
}
function refPartyBonusForLevels(levels, partyExprate = 1) {
  if (levels.length === 0 || levels.length > 9) return 1;
  return Number(partyExprate) * PARTY_EXP_SP_BONUS[refPartyBonusIndex(levels)];
}
function refPartyPool(base, partyDamage = 1, totalDamage = 1) {
  if (Number(totalDamage || 0) === 0) return 0;
  return Number(base || 0) * Number(partyDamage ?? 1) / Number(totalDamage);
}
function refPartyRawShare(levels, pool, partyExprate, index) {
  const totalWeight = levels.reduce((sum, level) => sum + normalizedLevel(level) ** 2, 0);
  if (!totalWeight) return 0;
  const weight = normalizedLevel(levels[index]) ** 2 / totalWeight;
  return Number(pool) * refPartyBonusForLevels(levels, partyExprate) * weight;
}
function refPartyAllocation(levels, pool, partyExprate, rolls = []) {
  if (!levels.length) return { shares: [], truncShares: [], remainder: 0, picks: [] };
  const truncShares = levels.map((_, index) => Math.trunc(refPartyRawShare(levels, pool, partyExprate, index)));
  const target = Math.trunc(pool);
  const sum = truncShares.reduce((a, b) => a + b, 0);
  const remainder = target > sum ? target - sum : 0;
  const picks = Array.from({ length: remainder }, (_, k) => Number(rolls[k] ?? 0) % levels.length);
  const shares = truncShares.slice();
  for (const idx of picks) shares[idx] += 1;
  return { shares, truncShares, remainder, picks };
}
function refPartyRewardShares(input) {
  const levels = input.levels || [];
  const exp = Number(input.exp ?? 0);
  const sp = Number(input.sp ?? 0);
  const partyDamage = input.partyDamage ?? 1;
  const totalDamage = input.totalDamage ?? 1;
  const partyExprate = input.partyExprate ?? 1;
  const poolExp = refPartyPool(exp, partyDamage, totalDamage);
  const poolSp = refPartyPool(sp, partyDamage, totalDamage);
  const expAlloc = refPartyAllocation(levels, poolExp, partyExprate, input.rollsExp || []);
  const spAlloc = refPartyAllocation(levels, poolSp, partyExprate, input.rollsSp || []);
  return {
    bonus: refPartyBonusForLevels(levels, partyExprate),
    bonusIndex: refPartyBonusIndex(levels),
    lowLevelCount: refPartyLowLevelCount(levels),
    poolExp, poolSp,
    expShares: expAlloc.shares.map((v, index) => ({ index, exp: v })),
    spShares: spAlloc.shares.map((v, index) => ({ index, sp: v })),
    remainderExp: expAlloc.remainder, remainderSp: spAlloc.remainder,
    expRemainderPicks: expAlloc.picks, spRemainderPicks: spAlloc.picks,
  };
}
// Internal provisional canonical death taper (v2.1, DEC-18/DEC-26): percent =
// max(4, 10 - (level-1)/8); equivalent halfBps = max(800, 2000 - 25*(level-1)).
// Loss magnitude truncates toward zero: normal floor(span*halfBps/20000),
// quarter floor(span*halfBps/80000). Public C4 does not confirm the exact
// coefficients/truncation (see knownDivergences and gapNotes).
function refDeathHalfBps(level) {
  const lv = Math.max(1, Number(level) || 1);
  return Math.max(800, 2000 - 25 * (lv - 1));
}
function refDeathPercent(level) { return refDeathHalfBps(level) / 200; }
function refDeathBps(level, quarterPenalty = false) {
  return quarterPenalty ? refDeathHalfBps(level) / 8 : refDeathHalfBps(level) / 2;
}
function refDeathQuarterBps(level) { return refDeathHalfBps(level) / 8; }
function refDeathQuarterPercent(level) { return refDeathHalfBps(level) / 800; }
function refHasLuckyProtection(level, knowsLuckySkill) {
  return Number(level) < 5 && knowsLuckySkill === true;
}
function refNoPenaltyReason(level, ctx) {
  if (ctx.noPenalty) return ctx.reason || "explicit_no_penalty";
  if (ctx.arena) return "arena";
  if (ctx.event) return "event";
  if (ctx.dontDecexp) return "dont_decexp";
  if (ctx.duel) return "duel";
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
  const halfBps = refDeathHalfBps(level);
  const interval = refDeathInterval(level, table, maxLevel);
  const loss = quarterPenalty
    ? Math.floor(interval * halfBps / 80000)
    : Math.floor(interval * halfBps / 20000);
  const before = Math.max(0, Number(expBefore) || 0);
  const after = Math.max(0, before - loss);
  return {
    interval, halfBps,
    bps: quarterPenalty ? refDeathQuarterBps(level) : refDeathBps(level, false),
    percent: quarterPenalty ? refDeathQuarterPercent(level) : refDeathPercent(level),
    baseBps: refDeathBps(level, false), basePercent: refDeathPercent(level),
    loss, expBefore: before, expAfter: after, expLost: before - after,
  };
}
function refCalculateLoss(level, expBefore, maxLevel, table, ctx) {
  const lv = Math.max(1, Number(level) || 1);
  const before = Math.max(0, Number(expBefore) || 0);
  const reason = refNoPenaltyReason(lv, ctx);
  if (reason) return { eligible: false, noPenaltyReason: reason, reason, level: lv, expBeforeDeath: before, expLost: 0, expAfterDeath: before };
  const halfBps = refDeathHalfBps(lv);
  const interval = refDeathInterval(lv, table, maxLevel);
  let loss;
  if (ctx.specialZone) {
    const mult = Number(ctx.zoneMultiplier ?? 1);
    loss = Math.floor((interval * halfBps * mult) / 20000);
  } else if (ctx.clanWar && ctx.peaceCell) {
    loss = 0;
  } else if (ctx.clanWar || ctx.festival) {
    loss = Math.floor(interval * halfBps / 80000);
  } else {
    loss = Math.floor(interval * halfBps / 20000);
  }
  const expLost = Math.min(before, Math.max(0, loss));
  const after = before - expLost;
  const eligible = expLost > 0;
  return { eligible, noPenaltyReason: null, reason: eligible ? "c4_death_penalty" : "no_experience_to_lose", level: lv, expBeforeDeath: before, expLost, expAfterDeath: after };
}
// C4 death-context derivation transcribed from pre-cutover Die.js / ReceivedHit.js
// (and the native model flags). explicitNoPenalty/reason/lucky/explicitDuel are
// direct DeathExperience options: Die.js does not emit them, but our derivation
// helper carries them through for direct callers.
function refDeriveDeathContext(input) {
  const source = input.source || "none";
  const killerPlayable = source === "player" || source === "owned_summon";
  const killerSiegeNpc = source === "siege_guard" || input.explicitKillerSiegeNpc === true;
  const clanWar = input.explicitClanWar === true || input.victimFlags === true
    || (killerPlayable && (input.realEnemy === true
      || (Number(input.victimClanId || 0) > 0 && Number(input.killerClanId || 0) > 0
        && (input.clanWarOutgoing === true || input.clanWarIncoming === true))));
  const activeSiege = input.activeSiegeParticipant === true;
  const arena = input.arena === true;
  const context = {
    explicitNoPenalty: input.explicitNoPenalty === true,
    explicitReason: input.explicitNoPenalty === true ? (input.explicitReason ?? null) : null,
    arena,
    event: input.event === true,
    dontDecexp: input.dontDecexp === true,
    duel: input.explicitDuel === true,
    pvpZone: input.pvpZone === true,
    siegeZone: activeSiege || input.explicitSiegeZone === true,
    siegeParticipant: activeSiege || input.explicitSiegeParticipant === true,
    killerPlayable,
    killerSiegeNpc,
    clanWar,
    peaceCell: input.peaceCell === true,
    specialZone: input.specialZone === true,
    zoneMultiplier: input.zoneMultiplier ?? 1,
    festival: input.festival === true,
    lucky: input.lucky === true,
    luckySkill: input.luckySkill === true,
  };
  return { context, pkDropSuppressed: activeSiege || arena };
}
function refDeathContextForCalculator(context) {
  return {
    arena: context.arena,
    event: context.event,
    dontDecexp: context.dontDecexp,
    duel: context.duel,
    pvpZone: context.pvpZone,
    siegeZone: context.siegeZone,
    siegeParticipant: context.siegeParticipant,
    killerPlayable: context.killerPlayable,
    killerSiegeNpc: context.killerSiegeNpc,
    clanWar: context.clanWar,
    peaceCell: context.peaceCell,
    specialZone: context.specialZone,
    zoneMultiplier: context.zoneMultiplier,
    festival: context.festival,
    lucky: context.lucky,
    noPenalty: context.explicitNoPenalty,
    reason: context.explicitReason ?? undefined,
    knowsLuckySkill: context.luckySkill,
  };
}
const PK_DROP_MIN_PK = 6;
const PK_DROP_DEFAULT_CHANCE = 1.0;
const PK_DROP_MAX_DROPS = 5;
const PK_DROP_STARTER_IDS = new Set([10, 6, 425, 461, 1146, 1147, 2368, 2369, 2370]);
function refPkDropEnabled(karma, pk) { return Number(karma) > 0 && Number(pk) >= PK_DROP_MIN_PK; }
function refPkDropChance(configured) {
  return typeof configured === "number" && Number.isFinite(configured) && configured >= 0 && configured <= 1
    ? configured : PK_DROP_DEFAULT_CHANCE;
}
function refPkDropKarmaBagPct(karma) {
  const k = Math.max(0, Math.trunc(Number(karma) || 0));
  const r = Math.trunc((k * 30) / 2480) - 5;
  return Math.max(1, Math.min(30, r));
}
function refPkDropKarmaWeaponPct(karma) {
  return Math.max(1, Math.trunc(refPkDropKarmaBagPct(karma) / 3));
}
function refPkDropItemChance(equipped, isWeapon, karma = 3000, battlefield = false) {
  const pct = equipped && isWeapon ? refPkDropKarmaWeaponPct(karma) : refPkDropKarmaBagPct(karma);
  const rate = pct / 100;
  return battlefield ? rate * 0.25 : rate;
}
function refPkDropItemEligible(it) {
  const id = Number(it.selfId || 0), kind = String(it.kind || "");
  return id > 0 && ![57, 5575].includes(id) && !PK_DROP_STARTER_IDS.has(id)
    && !(id >= 6611 && id <= 6621) && ![5789, 5790].includes(id)
    && !/quest|shadow|hero/i.test(kind) && it.isQuest !== true && it.isShadow !== true
    && it.isHero !== true && it.isStarter !== true && it.isNewbie !== true
    && it.droppable !== false && it.petLocked !== true && Number(it.amount || 0) > 0;
}
function refPkDeathDropAllowed(karma, pk, guards = {}) {
  if (guards.siegeOrArena || guards.pvpZoneWithPlayableKiller) return false;
  // C4 onDieDropItem returns early for a playable killer in a PvP zone or when
  // either clan is at war with the other (killer.clan.isAtWarWith(victim) OR
  // victim.clan.isAtWarWith(killer)) and the victim has no karma.
  if (guards.clanWarEitherDirection && Number(karma) <= 0) return false;
  return refPkDropEnabled(karma, pk);
}
function refRollPkDropPlan(candidates, dropChance, rolls, karma = 3000, battlefield = false) {
  let cursor = 0;
  const rng = () => (cursor < rolls.length ? rolls[cursor++] : (cursor++, 0.0));
  const drops = [];
  if (!candidates.length || !(Number.isFinite(dropChance) && dropChance > 0)) return { picks: drops, draws: cursor };
  if (dropChance < 1.0 && !(rng() < dropChance)) return { picks: drops, draws: cursor };
  for (let i = 0; i < candidates.length; i += 1) {
    if (drops.length >= PK_DROP_MAX_DROPS) break;
    const c = candidates[i];
    if (rng() < refPkDropItemChance(c.equipped, c.isWeapon, karma, battlefield)) drops.push(i);
  }
  return { picks: drops, draws: cursor };
}
function refScaleExp(shareExp, expRate, expMul) { return Math.max(0, Math.round(shareExp * expRate * expMul)); }
function refScaleSp(shareSp, spRate) { return Math.max(0, Math.round(shareSp * spRate)); }
function refKillPipeline(input) {
  const levels = (input.participants || []).map(normalizedLevel);
  const npcLevel = Math.max(1, Number(input.npcLevel) || 1);
  const partyExprate = input.partyExprate ?? 1;
  const poolExp = refPartyPool(input.baseExp, input.partyDamage ?? 1, input.totalDamage ?? 1);
  const poolSp = refPartyPool(input.baseSp, input.partyDamage ?? 1, input.totalDamage ?? 1);
  const expAlloc = refPartyAllocation(levels, poolExp, partyExprate, input.rollsExp || []);
  const spAlloc = refPartyAllocation(levels, poolSp, partyExprate, input.rollsSp || []);
  const oh = input.overhit || {};
  const overhitEligible = oh.eligible === true && Number(oh.overhitDamage || 0) > 0 && Number(oh.targetMaxHp || 0) > 0;
  const overhitMultiplier = overhitEligible ? Math.min(5 / 4, 1 + Number(oh.overhitDamage) / Number(oh.targetMaxHp)) : 1;
  const gapDiv = (memberLevel) => {
    const gap = Math.min(78, Math.max(0, memberLevel - npcLevel));
    return gap <= 5 ? 1 : Math.pow(6 / 5, gap - 5);
  };
  const grants = levels.map((level, index) => {
    const divisor = gapDiv(level);
    const gap = Math.min(78, Math.max(0, level - npcLevel));
    const shareExp = expAlloc.shares[index];
    const shareSp = spAlloc.shares[index];
    const gappedExp = Math.trunc(shareExp / divisor);
    const gappedSp = Math.trunc(shareSp / divisor);
    const overhitExp = Math.trunc(gappedExp * overhitMultiplier);
    const ratedExp = Math.trunc(overhitExp * Number(input.expRate ?? 1));
    const expMul = input.expMuls && input.expMuls[index] !== undefined ? input.expMuls[index] : 1;
    const exp = Math.trunc(ratedExp * Number(expMul));
    // Canonical C4 EXP/EXPSP multiplier applies to SP too (DEC-19); overhit
    // remains EXP-only.
    const ratedSp = Math.trunc(gappedSp * Number(input.spRate ?? 1));
    const sp = Math.trunc(ratedSp * Number(expMul));
    return { index, shareExp, shareSp, gap, gapDivisor: divisor, gappedExp, gappedSp, overhitExp, exp, sp };
  });
  return {
    poolExp, poolSp, bonus: refPartyBonusForLevels(levels, partyExprate),
    bonusIndex: refPartyBonusIndex(levels), lowLevelCount: refPartyLowLevelCount(levels),
    expShares: expAlloc.shares, spShares: spAlloc.shares,
    remainderExp: expAlloc.remainder, remainderSp: spAlloc.remainder,
    overhitMultiplier, systemMessage361: oh.eligible === true, grants,
  };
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
    // Blocking quest.reward_scaling stays on the frozen runtime parity model:
    // quest SP uses questSpRate only. Canonical D-07 EXP+SP quest SP is covered
    // by exp.exp_mul_application / C4Spec.ExpMul and recorded as a divergence.
    grantedSp: requested ? Math.max(0, Math.round(stepSp * rates.questSpRate)) : 0
  };
}
function witModifier(wit) { return (100 + WIT_BONUS_PCT[wit]) / 100; }
function resurrectLisvus(basePower, wit) {
  const base = Number(basePower);
  if (!Number.isFinite(base) || base <= 0) return 0;
  if (base >= 100 && Number(wit) >= 20) return 100;
  const scaled = base * witModifier(wit);
  if (Number(wit) < 20) return Math.max(0, Math.min(100, scaled));
  return Math.max(base, Math.min(Math.min(base + 20, 100), scaled));
}
function resurrectExact(base, wit) {
  if (base === 0) return 0;
  if (base >= 100 && wit >= 20) return 100;
  const baseN = BigInt(base);
  const pct = BigInt(WIT_BONUS_PCT[wit]);
  const den = 100n;
  let num = baseN * (100n + pct);
  if (wit < 20) {
    if (num < 0n) num = 0n;
    if (num > 100n * den) num = 100n * den;
    return Number(num) / 100;
  }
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

// --- D1 resurrection batch reference formulas (pre-cutover JS + Lisvus/data) ---

function parseRestorePercentInput(value) {
  if (value === "NaN") return NaN;
  if (value === "Infinity" || value === "+Infinity") return Infinity;
  if (value === "-Infinity") return -Infinity;
  if (value === null || value === undefined) return NaN;
  return Number(value);
}
function refClampPercent(percent) {
  // JS DeathExperience.calculateRestoration / Database.restoreCharacterDeathExperience:
  // Math.max(0, Math.min(100, Number(value) || 0)).
  const n = Number(percent);
  if (Number.isNaN(n)) return 0;
  return Math.max(0, Math.min(100, n));
}
function activeSkillRow(skillId) {
  return ACTIVE_SKILLS.find((row) => Number(row.selfId) === Number(skillId)) || null;
}
function activeSkillPower(skillId, skillLevel) {
  const row = activeSkillRow(skillId);
  const level = row && row.levels.find((entry) => Number(entry.level) === Number(skillLevel));
  if (!level) throw new Error("active skill data missing " + skillId + " level " + skillLevel);
  return Number(level.power);
}
// Canonical C4: caster WIT modifier applies to all i_resurrection skills
// (1016, 1254, scrolls 2014/2049/2062, and pet scroll 2179 with power 200).
function refWitScoped(skillId) { return [1016, 1254, 2014, 2049, 2062, 2179].includes(Number(skillId)); }
function refSkillRecovery(skillId, basePower, casterWit) {
  if (Number(skillId) === 2179) return refPetResurrectRecovery(200, casterWit);
  return resurrectExact(basePower, casterWit);
}
// Final target impact of Mass Resurrection 1254: fixed affect range 200,
// dead pledge (same non-zero clan) or friend (same non-zero party), self excluded.
function refMassTargets(input) {
  const radius = 200;
  const clanId = Number(input.caster.clanId) || 0;
  const partyId = Number(input.caster.partyId) || 0;
  const out = [];
  for (const target of input.candidates) {
    if (!target.dead || Number(target.id) === Number(input.caster.id)) continue;
    const sameClan = clanId > 0 && Number(target.clanId) === clanId;
    const sameParty = partyId > 0 && Number(target.partyId) === partyId;
    if (!sameClan && !sameParty) continue;
    const dx = Number(input.caster.x) - Number(target.x);
    const dy = Number(input.caster.y) - Number(target.y);
    if (Math.sqrt(dx * dx + dy * dy) > radius) continue;
    if (!out.includes(Number(target.id))) out.push(Number(target.id));
  }
  return out;
}
// DeathExperience.calculateRestoration + Database.restoreCharacterDeathExperience.
// `creditedExp` is the Database `restoredExp` field (the uncapped round
// credit); `restoredExp` is the applied delta max(0, totalExp - currentExp).
function refDeathRestoration(input) {
  const restorePercent = refClampPercent(parseRestorePercentInput(input.restorePercent));
  const currentExp = Math.max(0, Number(input.currentExp) || 0);
  const expLost = Math.max(0, Number(input.expLost) || 0);
  const expBefore = Math.max(0, Number(input.expBeforeDeath) || 0);
  const creditedExp = Math.min(expLost, Math.round(expLost * restorePercent / 100));
  const totalExp = Math.min(expBefore, currentExp + creditedExp);
  const restoredExp = Math.max(0, totalExp - currentExp);
  const capLevel = Number(input.capLevel ?? 78);
  const level = refLevelForExperience(totalExp, Number(input.level) || 1, capLevel, C4_TABLE);
  return { restorePercent, creditedExp, restoredExp, totalExp, level };
}
// PetRuntime.revive + PetRules.levelFor (pre-cutover JS).
// PetRules.clamp(n, 0, 100) maps non-finite input to the minimum 0 (unlike the
// death-restoration JS clamp where Number(+Infinity) || 0 yields 100).
function refPetClampPercent(percent) {
  const n = Number(percent);
  return Number.isFinite(n) ? Math.max(0, Math.min(100, n)) : 0;
}
function refWitFactor(wit) { return 1 + WIT_BONUS_PCT[Number(wit)] / 100; }
// Final target pet resurrection recovery: clamp(min(100, power+20,
// WIT factor * power), 0, 100) for unclamped effect power.
function refPetResurrectRecovery(power, casterWit) {
  const p = Number(power);
  const factor = refWitFactor(casterWit);
  return Math.max(0, Math.min(100, Math.min(Math.min(p + 20, 100), factor * p)));
}
function refPetRevive(input) {
  const recoveryPercent = refPetResurrectRecovery(input.power, input.casterWit);
  const lostExp = Math.max(0, Number(input.lostExp) || 0);
  const expBefore = Number(input.exp) || 0;
  const restoredExp = Math.round(lostExp * recoveryPercent / 100);
  const expAfter = expBefore + restoredExp;
  const level = refPetLevelFor(Number(input.npcId), expAfter);
  return { power: Number(input.power), casterWit: Number(input.casterWit), witFactor: refWitFactor(input.casterWit), recoveryPercent, lostExp, restoredExp, expAfter, level };
}
function refPetLevelFor(npcId, exp) {
  const rows = new Map(PET_STATS.rows.filter((r) => Number(r.npcId) === Number(npcId)).map((r) => [Number(r.level), Number(r.exp)]));
  let level = 1;
  while (level < 80 && rows.has(level + 1) && exp >= rows.get(level + 1)) level += 1;
  return level;
}
// character_death_experience lifecycle (DeathExperience.applyDeathPenalty /
// restoreFromResurrection / clearPendingRestoration + Database row functions).
function refEntitlementLifecycle(input, restoreFn = refDeathRestoration) {
  let exp = Number(input.initialExp) || 0;
  let level = Number(input.initialLevel) || 1;
  let row = null;
  let restoredTotal = 0;
  let restores = 0;
  let clears = 0;
  let deaths = 0;
  let lastDuplicate = false;
  for (const ev of input.events) {
    if (ev.type === "death") {
      if (ev.eligible === false) {
        if (row && row.pending) {
          row = { ...row, pending: false, resolutionReason: ev.reason || "no_penalty" };
          clears += 1;
        }
        lastDuplicate = false;
      } else {
        const expBefore = Number(ev.expBeforeDeath) || 0;
        const expLost = Math.max(0, Number(ev.expLost) || 0);
        const expAfter = expBefore - expLost;
        if (row && row.pending && row.expAfterDeath === exp) {
          lastDuplicate = true;
        } else {
          exp = expAfter;
          level = refLevelForExperience(exp, level, 78, C4_TABLE);
          row = { expBeforeDeath: expBefore, expLost, expAfterDeath: expAfter, pending: true, resolutionReason: "" };
          deaths += 1;
          lastDuplicate = false;
        }
      }
    } else if (ev.type === "resurrect") {
      if (row && row.pending) {
        const res = restoreFn({ expLost: row.expLost, expBeforeDeath: row.expBeforeDeath, currentExp: exp, restorePercent: ev.restorePercent, level, capLevel: 78 });
        exp = res.totalExp;
        level = res.level;
        row = { ...row, pending: false, resolutionReason: "resurrection" };
        restoredTotal += res.restoredExp;
        restores += 1;
      }
    } else if (ev.type === "restart" || ev.type === "invalidate") {
      if (row && row.pending) {
        row = { ...row, pending: false, resolutionReason: ev.reason || (ev.type === "restart" ? "restart_to_town" : "invalidated") };
        clears += 1;
      }
    } else if (ev.type === "relogin") {
      // Persisted row is loaded on login; no state transition.
    } else {
      throw new Error("unknown lifecycle event " + ev.type);
    }
  }
  return {
    pending: !!(row && row.pending),
    resolutionReason: row ? row.resolutionReason : null,
    exp,
    level,
    restoredExp: restoredTotal,
    restores,
    clears,
    deaths,
    lastDuplicate,
  };
}

// --- D1 slice reference formulas (pre-cutover JS / public C4 references) ---

const PROGRESSION_TABLE = C4_TABLE;
const SPARSE_LEVEL_TABLE = [100, 200, 300];
const LEVEL_TABLES = { c4: PROGRESSION_TABLE, sparse: SPARSE_LEVEL_TABLE };

function refValidProgressionConfig(maxLevel, contentCap) {
  const parsedMax = Number(maxLevel);
  if (!Number.isInteger(parsedMax) || parsedMax < 1) {
    return { valid: false, error: "max_level_not_positive_integer" };
  }
  if (parsedMax > 78) return { valid: false, error: "max_level_exceeds_c4_cap" };
  let cap = parsedMax;
  if (contentCap !== undefined) {
    const parsedCap = Number(contentCap);
    if (!Number.isInteger(parsedCap) || parsedCap < 1) {
      return { valid: false, error: "content_cap_not_positive_integer" };
    }
    if (parsedCap > parsedMax) return { valid: false, error: "content_cap_exceeds_max_level" };
    cap = parsedCap;
  }
  return { valid: true, maxLevel: parsedMax, contentCap: cap, effectiveCap: Math.min(parsedMax, cap) };
}
function refMaximumAllowedExperience(capLevel, table = PROGRESSION_TABLE) {
  if (capLevel >= table.length) throw new Error("experience table has no upper boundary for level " + capLevel);
  return Math.max(0, Number(table[capLevel]) - 1);
}
function refClampLevel(level, cap) {
  return Math.max(1, Math.min(Number(level) || 1, cap));
}
function refClampTotalExperience(totalExp, capLevel, table = PROGRESSION_TABLE) {
  return Math.max(0, Math.min(Number(totalExp) || 0, refMaximumAllowedExperience(capLevel, table)));
}
function refApplyAward(currentExp, requestedExp, capLevel, table = PROGRESSION_TABLE) {
  const current = Math.max(0, Number(currentExp) || 0);
  const requested = Math.max(0, Number(requestedExp) || 0);
  const totalExp = refClampTotalExperience(current + requested, capLevel, table);
  const accepted = Math.max(0, totalExp - Math.min(current, totalExp));
  return { requested, accepted, discarded: Math.max(0, requested - accepted), totalExp };
}
function refLevelForExperience(totalExp, fallback, capLevel, table = PROGRESSION_TABLE) {
  if (capLevel >= table.length) throw new Error("experience table has no upper boundary for level " + capLevel);
  const value = refClampTotalExperience(totalExp, capLevel, table);
  for (let level = capLevel; level >= 1; level -= 1) {
    if (value >= Number(table[level - 1] || 0)) return level;
  }
  return Math.max(1, Math.min(capLevel, Number(fallback) || 1));
}
function refOvercapPolicy(input) {
  const table = LEVEL_TABLES[input.tableId || "c4"];
  const award = refApplyAward(input.currentExp, input.requestedExp, input.capLevel, table);
  const resolved = refLevelForExperience(award.totalExp, input.currentLevel, input.capLevel, table);
  let referenceLevel;
  if (input.path === "kill") {
    referenceLevel = resolved > input.currentLevel
      ? resolved
      : (resolved < input.currentLevel && input.currentLevel > input.capLevel ? resolved : input.currentLevel);
  } else {
    referenceLevel = Math.max(input.currentLevel, resolved);
  }
  const currentExp = Math.max(0, Number(input.currentExp) || 0);
  return {
    referenceTotalExp: award.totalExp,
    referenceLevel,
    acceptedExp: award.accepted,
    discardedExp: award.discarded,
    nativeTotalExp: Math.max(currentExp, award.totalExp),
    nativeLevel: Math.max(input.currentLevel, resolved),
  };
}

function refBuildProfile(env, general) {
  const g = general || {};
  const preset = PRESETS[normalizePreset(env || g.progressionPreset)];
  const multiplier = preset.multiplier;
  return {
    preset: preset.label,
    multiplier,
    exp: numberOr(g.expRate, 1) * multiplier,
    sp: numberOr(g.spRate ?? g.expRate, 1) * multiplier,
    adena: numberOr(g.adenaRate, 1) * multiplier,
    drop: numberOr(g.dropChanceRate, 1) * multiplier,
    epicDrop: numberOr(g.epicDropChanceRate, 1),
    spoil: numberOr(g.spoilRate ?? g.dropChanceRate, 1) * multiplier,
    questDrop: 1,
    questReward: numberOr(g.questRewardRate, 1) * multiplier,
    questAdena: numberOr(g.questAdenaRate ?? g.questRewardRate, 1) * multiplier,
    questExp: numberOr(g.questExpRate ?? g.questRewardRate, 1) * multiplier,
    questSp: numberOr(g.questSpRate ?? g.questRewardRate, 1) * multiplier,
  };
}
function normalizePresetNative(preset) {
  const normalized = String(preset || "").trim().toLowerCase();
  if (!normalized.startsWith("x")) return { normalizedPreset: "x1", multiplier: 1 };
  const rest = normalized.slice(1);
  if (!rest || rest.trim() !== rest) return { normalizedPreset: "x1", multiplier: 1 };
  const parsed = Number(rest);
  if (!Number.isFinite(parsed) || parsed <= 0) return { normalizedPreset: "x1", multiplier: 1 };
  return { normalizedPreset: normalized, multiplier: parsed };
}

function refQuestAdenaRate(preset, general) {
  const g = general || {};
  return refBuildProfile(null, { ...g, progressionPreset: preset }).questAdena;
}
function refQuestAdenaReward(authoredAdena, preset, general) {
  const rate = refQuestAdenaRate(preset, general);
  return { questAdenaRate: rate, grantedAdena: Math.max(0, Math.floor(Number(authoredAdena) * rate)) };
}

const KARMA_INCREASE_BY_LEVEL = [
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
  29.77769028,
];
function refKarmaWash(exp, level = 1) {
  const lv = Math.min(80, Math.max(1, Math.trunc(Number(level) || 1)));
  return Math.max(0, Math.floor((Math.abs(Number(exp) || 0) / KARMA_INCREASE_BY_LEVEL[lv]) / 15));
}
function refKarmaLost(karmaHeld, exp, level = 1) {
  const held = Math.max(0, Number(karmaHeld) || 0);
  return Math.min(held, refKarmaWash(exp, level));
}
function refKarmaVector(input) {
  const level = input.level === undefined ? 1 : input.level;
  const wash = refKarmaWash(input.exp, level);
  const lost = refKarmaLost(input.karmaHeld, input.exp, level);
  const held = Math.max(0, Number(input.karmaHeld) || 0);
  const pvpZoneSuppressed = input.path === "death_exp_loss" && input.context && input.context.pvpZone === true;
  const applied = pvpZoneSuppressed ? 0 : lost;
  return {
    expMagnitude: Math.abs(Number(input.exp) || 0),
    wash,
    lost,
    appliedKarmaLost: applied,
    karmaAfter: Math.max(0, held - applied),
  };
}

const PVP_FLAG_MS = 15000;
function refFlagsAttacker(targetKarma) {
  return !(Number(targetKarma) > 0);
}
function refJsonSafeOutcome(value) {
  return value === undefined ? null : value;
}
function refKillOutcome(input) {
  if (input.arenaSuppressed === true) return null;
  const killerWhite = !(Number(input.killerKarma) > 0);
  const victimWhite = !(Number(input.victimKarma) > 0);
  const player = (outcome) => (input.victimIsPlayer ? outcome : "none");
  let outcome;
  if (killerWhite && victimWhite && input.victimFlagged) outcome = player("pvp");
  else if (input.mutualWar) outcome = player("pvp");
  else if (!victimWhite) outcome = player("pvp");
  else if (!input.victimFlagged) outcome = input.victimIsPlayer ? "pk" : "karma";
  else outcome = "none";
  if (input.activeSiegeBattlefield === true && (outcome === "pk" || outcome === "karma")) outcome = "none";
  return outcome;
}
function refPkKillKarmaForCount(pkCount) {
  const pk = Math.min(10000, Math.max(0, Math.trunc(Number(pkCount) || 0)));
  if (pk < 100) return Math.trunc(((pk - 1) * 0.5 + 1.0) * 240.0);
  if (pk < 180) return Math.trunc(((pk + 1) * 0.125 + 37.5) * 240.0);
  return 14400;
}
function refPkKillKarma(actorPk, _actorLevel, _victimLevel) {
  return refPkKillKarmaForCount(Math.max(0, Math.trunc(Number(actorPk) || 0)) + 1);
}
function refTallyAfterKill(killer, outcome, victimLevel) {
  const pvp = Number(killer.pvp) || 0;
  const pk = Number(killer.pk) || 0;
  const karma = Number(killer.karma) || 0;
  const award = outcome === "pk"
    ? refPkKillKarma(pk, killer.level, victimLevel)
    : outcome === "karma"
      ? refPkKillKarmaForCount(Math.max(0, pk))
      : 0;
  return { pvp: pvp + Number(outcome === "pvp"), pk: pk + Number(outcome === "pk"), karma: karma + award };
}

const SERVITOR_EXP_PENALTY_RANGES = [
  [1331, 1333, 5],
  [1276, 1278, 10],
  [25, 25, 15],
  [283, 283, 15],
  [1129, 1129, 15],
  [1334, 1334, 15],
  [301, 301, 30],
  [1111, 1111, 30],
  [1128, 1128, 30],
  [1226, 1226, 30],
  [1154, 1154, 90],
  [1225, 1225, 90],
  [1227, 1227, 90],
  [1228, 1228, 90],
];
function refServitorExpPenaltyPct(rawSkillId) {
  const num = Number(rawSkillId);
  if (!Number.isFinite(num) || num <= 0 || num > 4294967295) return 0;
  const id = Math.trunc(num);
  for (const [low, high, pct] of SERVITOR_EXP_PENALTY_RANGES) {
    if (id >= low && id <= high) return pct;
  }
  return 0;
}
function servitorXmlCitation(skillId) {
  const id = Number(skillId);
  if (id === 25) return "lisvus-skills-xml-0000-0099";
  if (id === 283) return "lisvus-skills-xml-0200-0299";
  if (id === 301) return "lisvus-skills-xml-0300-0399";
  if ([1111, 1128, 1129, 1154].includes(id)) return "lisvus-skills-xml-1100-1199";
  if ([1225, 1226, 1227, 1228, 1276, 1277, 1278].includes(id)) return "lisvus-skills-xml-1200-1299";
  if ([1331, 1332, 1333, 1334].includes(id)) return "lisvus-skills-xml-1300-1399";
  return null;
}

// ---- D2 economy, inventory and drop/spoil reference formulas ----
// Transcribed from the pinned pre-cutover JS (`ProgressionRates.js`, `NpcRewards.js`,
// `EconomyNative.js`, `InventoryLimits.js`, `NpcSellRules.js`) and C4 rules; values are
// never produced by calling Rust. `crossCheck()` replays the real JS modules for the
// drops-deep-blue, drops-roll, spoil, inventory-capacity, warehouse-capacity, shop-sell and
// trade-capacity vectors; economy-adena-stack and warehouse use `reference_formula` only
// (Adena/stack/warehouse fee/conservation arithmetic is proved in l2-economy-lean and has no
// JS replay hook).
const MAX_ADENA = 2_147_483_647;
const MAX_STACK = 2_147_483_647;
const WAREHOUSE_DEPOSIT_FEE_PER_SLOT = 30;
const MIN_DEEP_BLUE_CHANCE = 0.0001;
const DEEP_BLUE_LEVEL_GAP = 9;
const DEEP_BLUE_PENALTY_PER_LEVEL = 9;
const DEEP_BLUE_CHANCE_DIVISOR = 3;

function refDropGroupRate(group, kind, profile) {
  if (kind === "drop" && group.epic === true) return profile.epicDrop;
  const hasAdena = (group.items || []).some((item) => Number(item.selfId) === 57);
  if (hasAdena) return profile.adena;
  return kind === "spoil" ? profile.spoil : profile.drop;
}
function refAttackerLevel(level) {
  const value = Number(level);
  return Number.isFinite(value) && value > 0 ? value : 0;
}
function refDeepBlueLevelGap(npcLevel, highestLevel) {
  const normalized = Number(npcLevel);
  return Number.isFinite(normalized) && normalized > 0 ? highestLevel - normalized : 0;
}
function refDeepBlueRule(npcLevel, killerLevel, attackerLevels = []) {
  const levels = [killerLevel, ...attackerLevels]
    .map(refAttackerLevel)
    .filter((level) => level > 0);
  const highestLevel = levels.length > 0 ? Math.max(...levels) : 0;
  const levelGap = refDeepBlueLevelGap(npcLevel, highestLevel);
  if (levelGap < DEEP_BLUE_LEVEL_GAP) {
    return { active: false, highestLevel, levelGap, penaltyPercent: 0, chanceMultiplier: 1, minimumChance: 0 };
  }
  const penaltyPercent = (levelGap - (DEEP_BLUE_LEVEL_GAP - 1)) * DEEP_BLUE_PENALTY_PER_LEVEL;
  return {
    active: true,
    highestLevel,
    levelGap,
    penaltyPercent,
    chanceMultiplier: Math.max(0, (100 - penaltyPercent) / 100) / DEEP_BLUE_CHANCE_DIVISOR,
    minimumChance: MIN_DEEP_BLUE_CHANCE,
  };
}
function refAmountMultiplier(overall, rate) {
  const scaled = Math.max(0, Number(overall) || 0) * numberOr(rate, 1);
  return Math.max(1, scaled / 100);
}
function refRollGroup(overall, rate, rng, minimumChance = 0) {
  const scaled = Math.max(0, Number(overall) || 0) * numberOr(rate, 1);
  const chance = Math.min(100, Math.max(Math.max(0, Number(minimumChance) || 0), scaled));
  return { hit: chance > 0 && rng() * 100 <= chance, chance, amountMultiplier: refAmountMultiplier(overall, rate) };
}
function refRewardGroupRoll(group, kind, profile, context, rng) {
  const rule = refDeepBlueRule(context.npcLevel, context.killerLevel, context.attackerLevels || []);
  const baseRate = refDropGroupRate(group, kind, profile);
  let rate = baseRate;
  if (rule.active) {
    rate *= rule.chanceMultiplier;
    if ((group.items || []).some((item) => Number(item.selfId) === 57)) {
      rate = profile.drop > 0 ? rate / profile.drop : 0;
    }
  }
  const roll = refRollGroup(group.overall, rate, rng, rule.minimumChance);
  const amountRate = rule.active && kind === "drop" ? baseRate : rate;
  return { ...roll, amountMultiplier: refAmountMultiplier(group.overall, amountRate), itemRate: baseRate, rule };
}
function refDropItemBaseChance(group, item) {
  const groupChance = Math.max(0, Number(group?.overall) || 0);
  const itemShare = Math.max(0, Number(item?.chance) || 0);
  return groupChance * itemShare / 100;
}
function refDropItemSelectionWeight(group, item, rate) {
  return Math.min(100, refDropItemBaseChance(group, item) * numberOr(rate, 1));
}
function refSelectDropItem(group, rate, rng) {
  const weights = (group?.items || []).map((item) => refDropItemSelectionWeight(group, item, rate));
  const weighted = (group?.items || [])
    .map((item, index) => ({ item, index, weight: weights[index] }))
    .filter((entry) => entry.weight > 0);
  const total = weighted.reduce((sum, entry) => sum + entry.weight, 0);
  if (total <= 0) return { selectedIndex: null, selectedItemId: null, weights, total, rngDraws: 0 };
  const roll = rng() * total;
  let partition = 0;
  let selected = null;
  for (const entry of weighted) {
    partition += entry.weight;
    if (roll < partition) { selected = entry; break; }
  }
  if (!selected) selected = weighted[weighted.length - 1];
  return { selectedIndex: selected.index, selectedItemId: selected.item.selfId, weights, total, rngDraws: 1 };
}
function refDropAmountPlan(group, item, rate) {
  const min = Math.max(0, Math.floor(Number(item?.min) || 0));
  const max = Math.max(min, Math.floor(Number(item?.max) || min));
  const scaledChance = Math.max(100, refDropItemBaseChance(group, item) * numberOr(rate, 1));
  const guaranteed = Math.floor(scaledChance / 100);
  return { min, max, guaranteed, remainder: scaledChance - guaranteed * 100, expectedRepeats: scaledChance / 100 };
}
function refRollDropAmount(group, item, rate, rng) {
  const plan = refDropAmountPlan(group, item, rate);
  let draws = 1; // the remainder draw is always consumed, even when remainder is 0
  const repeats = plan.guaranteed + (rng() * 100 < plan.remainder ? 1 : 0);
  let amount = 0;
  for (let index = 0; index < repeats; index += 1) {
    if (plan.min === plan.max) {
      amount += plan.min;
    } else {
      amount += Math.floor(rng() * (plan.max - plan.min + 1)) + plan.min;
      draws += 1;
    }
  }
  return { amount: Math.max(1, amount), guaranteed: plan.guaranteed, remainder: plan.remainder, repeats, min: plan.min, max: plan.max, rngDraws: draws };
}
function refSpoilItemPlan(group, item, profile, context) {
  const rule = refDeepBlueRule(context.npcLevel, context.killerLevel, context.attackerLevels || []);
  const baseRate = refDropGroupRate(group, "spoil", profile);
  let rate = baseRate;
  if (rule.active) {
    rate *= rule.chanceMultiplier;
    if (Number(item.selfId) === 57) rate = profile.drop > 0 ? rate / profile.drop : 0;
  }
  const baseChance = refDropItemBaseChance(group, item);
  const scaled = baseRate > 0 && baseChance > 0 ? Math.max(MIN_DEEP_BLUE_CHANCE, Math.round(baseChance * rate * 10000) / 10000) : 0;
  const guaranteed = Math.floor(scaled / 100);
  const remainder = scaled - guaranteed * 100;
  const min = Math.max(1, Math.floor(Number(item.min) || 1));
  const max = Math.max(min, Math.floor(Number(item.max) || min));
  return {
    min,
    max,
    guaranteed,
    remainder,
    scaledChance: scaled,
    chance: Math.min(100, scaled) / 100,
    expectedYield: scaled / 100 * (min + max) / 2,
    minAmount: scaled > 0 ? Math.max(1, guaranteed) * min : 0,
    maxAmount: (guaranteed + (remainder > 0 ? 1 : 0)) * max,
  };
}
function refRollSpoilGroup(group, profile, context, rng) {
  const landed = [];
  let draws = 0;
  const draw = (low, high) => {
    if (low === high) return low;
    draws += 1;
    return Math.floor(rng() * (high - low + 1)) + low;
  };
  for (const item of group?.items || []) {
    const plan = refSpoilItemPlan(group, item, profile, context);
    let amount = plan.guaranteed > 0 ? draw(plan.min * plan.guaranteed, plan.max * plan.guaranteed) : 0;
    draws += 1; // the remainder roll is always consumed
    if (rng() * 100 < plan.remainder) amount += draw(plan.min, plan.max);
    if (amount > 0) landed.push({ selfId: item.selfId, amount });
  }
  return { landed, rngDraws: draws };
}
function refInventoryCapacity(race, skillLevel = 0) {
  return (Number(race) === 4 ? 100 : 80) + Math.max(0, Math.min(8, Number(skillLevel) || 0)) * 6;
}
function refClampExpand(level) {
  return Math.max(0, Math.min(8, Number(level) || 0));
}
function refWarehouseCapacity(race, skillLevel = 0) {
  return (Number(race) === 4 ? 120 : 100) + refClampExpand(skillLevel) * 6;
}
function refEffectiveWarehouseCapacity(race, skillLevel = 0, legacySlots = null) {
  if (legacySlots === null || legacySlots === undefined) return refWarehouseCapacity(race, skillLevel);
  return Number(legacySlots);
}
function refExStorageMaxCount(c) {
  const race = Number(c.race);
  const isDwarf = race === 4;
  const storage = refClampExpand(c.expandStorage);
  const trade = refClampExpand(c.expandTrade);
  const legacy = c.legacyPlayerWarehouseSlots === undefined ? null : c.legacyPlayerWarehouseSlots;
  return {
    inventory: refInventoryCapacity(race, c.expandInventory),
    warehouse: legacy === null
      ? (isDwarf ? 120 : 100) + storage * 6
      : Number(legacy),
    clanWarehouse: 20 + storage * 6,
    privateSell: 3 + (isDwarf ? 1 : 0) + trade,
    privateBuy: 4 + (isDwarf ? 1 : 0) + trade,
    dwarfRecipe: 50 + refClampExpand(c.expandDwarvenCraft) * 6,
    commonRecipe: 50 + refClampExpand(c.expandCommonCraft) * 6,
  };
}
function refStorageCapacityFits(capacity, occupied, newSlots) {
  return newSlots === 0 || occupied + newSlots <= capacity;
}
function refTransferAdena(fromAdena, toAdena, amount) {
  if (amount === 0 || fromAdena > MAX_ADENA || toAdena > MAX_ADENA) return null;
  if (amount > fromAdena || amount > MAX_ADENA - toAdena) return null;
  return { fromAdena: fromAdena - amount, toAdena: toAdena + amount };
}
function refSplitStack(current, take) {
  if (take === 0 || current > MAX_STACK || take > current) return null;
  return { first: current - take, second: take };
}
function refMergeStacks(dst, src, maxStack = MAX_STACK) {
  if (maxStack === 0 || maxStack > MAX_STACK || dst > maxStack || src > MAX_STACK) return null;
  const room = maxStack - dst;
  const moved = src <= room ? src : room;
  return { first: dst + moved, second: src - moved };
}
function refWarehouseDepositFee(slotCount) {
  if (slotCount > Math.floor(MAX_ADENA / WAREHOUSE_DEPOSIT_FEE_PER_SLOT)) return null;
  return slotCount * WAREHOUSE_DEPOSIT_FEE_PER_SLOT;
}
function refWarehouseDeposit(state, itemCount, fee) {
  if (itemCount === 0 || state.invAdena > MAX_ADENA || state.whAdena > MAX_ADENA
    || state.invItem > MAX_STACK || state.whItem > MAX_STACK) return null;
  if (fee > state.invAdena || itemCount > state.invItem || itemCount > MAX_STACK - state.whItem) return null;
  return {
    invAdena: state.invAdena - fee,
    whAdena: state.whAdena,
    invItem: state.invItem - itemCount,
    whItem: state.whItem + itemCount,
  };
}
function refWarehouseWithdraw(state, itemCount) {
  if (itemCount === 0 || state.invAdena > MAX_ADENA || state.whAdena > MAX_ADENA
    || state.invItem > MAX_STACK || state.whItem > MAX_STACK) return null;
  if (itemCount > state.whItem || itemCount > MAX_STACK - state.invItem) return null;
  return {
    invAdena: state.invAdena,
    whAdena: state.whAdena,
    invItem: state.invItem + itemCount,
    whItem: state.whItem - itemCount,
  };
}
function refWarehouseRoundTrip(state, depositCount, fee, withdrawCount) {
  const deposited = refWarehouseDeposit(state, depositCount, fee);
  if (deposited === null) return null;
  return refWarehouseWithdraw(deposited, withdrawCount);
}
function refNpcBuyPrice(basePrice) {
  const value = Number(basePrice);
  if (!Number.isFinite(value) || value <= 0) return 0;
  return Math.max(1, Math.floor(value / 2));
}
function refIsRegalia(selfId) {
  const id = Number(selfId);
  return id >= 6834 && id <= 6841;
}
function refCanSell(item) {
  return !!item
    && Number(item.selfId) !== 5789
    && Number(item.selfId) !== 5790
    && !refIsRegalia(item.selfId)
    && item.kind !== "Other.Quest"
    && Number(item.class2) !== 3
    && item.petLocked !== true
    && item.equipped !== true
    && Number(item.selfId) !== 57;
}

const REF_RESTART_GATEKEEPER_OFFSET = { locX: 50, locY: 0 };
const REF_RESTART_TOWNS = {
  aden_town: { name: "Aden", locX: 146737, locY: 25807, locZ: -2008 },
  de_village: { name: "Dark Elven Village", locX: 9670, locY: 15537, locZ: -4576 },
  dion_town: { name: "Dion", locX: 15631, locY: 142885, locZ: -2704 },
  dwarven_village: { name: "Dwarven Village", locX: 115072, locY: -178176, locZ: -880 },
  elven_village: { name: "Elven Village", locX: 46926, locY: 51511, locZ: -2976 },
  floran_village: { name: "Floran Village", locX: 17144, locY: 170156, locZ: -3504, respawnTown: "dion_town" },
  giran_town: { name: "Giran", locX: 83396, locY: 147904, locZ: -3400 },
  gludin_village: { name: "Gludin", locX: -80752, locY: 149776, locZ: -3040 },
  gludio_town: { name: "Gludio", locX: -12736, locY: 122816, locZ: -3112 },
  goddard_town: { name: "Goddard", locX: 147966, locY: -55228, locZ: -2728 },
  hunters_village: { name: "Hunter's Village", locX: 117129, locY: 76917, locZ: -2688 },
  innadril_town: { name: "Heine", locX: 111386, locY: 219413, locZ: -3544 },
  orc_village: { name: "Orc Village", locX: -45264, locY: -112512, locZ: -256 },
  oren_town: { name: "Oren", locX: 82992, locY: 53171, locZ: -1496 },
  rune_town: { name: "Rune", locX: 43824, locY: -47664, locZ: -792 },
  ti_village: { name: "Talking Island", locX: -84108, locY: 244604, locZ: -3728 },
};
// Resolved 121-cell CELL_TO_GROUP map restructured as group -> cells. This is
// NOT a literal copy of the JS REGION_GROUPS source object: that source lists
// cell 19_16 under both orc_village and rune_town, and JavaScript
// Object.fromEntries keeps the last write (rune_town). TownRespawn exports the
// resolved regionIndex.cells map (not the raw REGION_GROUPS), which is what
// crossCheck compares and what the audit vector regionGroups field contains.
const REF_RESTART_RESOLVED_REGION_GROUPS = {
  aden_town: ["23_18", "24_17", "24_18", "25_17", "25_18", "25_19", "24_19"],
  de_village: ["20_18", "19_18", "19_19", "18_19", "18_18", "18_20", "17_19"],
  dion_town: ["18_10", "20_21", "20_22", "21_21", "21_22"],
  dwarven_village: ["23_10", "23_11", "23_12", "24_10", "24_11", "24_12", "25_10", "25_11", "25_12"],
  elven_village: ["21_19", "21_20", "20_19", "20_20"],
  floran_village: ["20_23"],
  giran_town: ["21_23", "22_21", "22_22", "23_21", "23_22", "24_21", "25_21", "20_24", "21_24", "21_25"],
  gludin_village: ["16_20", "16_21", "16_22", "17_20", "17_21", "17_22", "17_23", "18_22", "18_23", "18_24", "19_24"],
  gludio_town: ["19_20", "18_21", "19_21", "19_22", "19_23", "19_26", "20_26"],
  goddard_town: ["23_16", "24_14", "24_15", "24_16", "25_14", "25_15", "25_16", "26_14"],
  hunters_village: ["20_10", "23_20", "23_19", "24_20", "25_20"],
  innadril_town: ["22_23", "22_24", "22_25", "23_23", "23_24", "23_25", "24_23"],
  orc_village: ["18_14", "19_13", "19_14", "19_15", "20_13", "20_14", "20_15", "16_10"],
  rune_town: ["19_16", "21_15", "21_16", "21_17", "22_15", "22_16", "23_15", "16_11", "17_10", "17_11", "19_17", "20_16", "20_17", "15_10", "15_11", "15_12"],
  oren_town: ["19_10", "21_18", "22_20", "22_19", "22_18", "22_17", "23_17"],
  ti_village: ["15_23", "15_24", "15_25", "16_23", "16_24", "16_25", "17_24", "17_25", "18_25"],
};
const REF_RESTART_RESPAWN_ZONES = [
  { group: "oren_town", points: [[117258,-17696],[111573,-6727],[104357,-204],[98363,-186],[98372,-24720]] },
  { group: "goddard_town", points: [[97820,-33007],[130600,-33101],[131029,-19205],[114478,-17118],[113183,-18971],[97723,-24594]] },
  { group: "aden_town", points: [[130704,-21362],[130886,-209],[112747,-173],[108637,-3399],[115372,-13695]] },
];
const REF_RESTART_DUNGEON_OVERRIDES = [{"cell":"21_25","belowZ":-3790,"group":"ti_village"}];
const REF_RESTART_CHAOTIC_RESPAWNS = {
  giran_town: [[74450,144238,-3730],[74209,142395,-3730],[77279,145045,-3630],[74809,146119,-3600],[75006,143520,-3700],[81347,140579,-3520],[79543,142050,-3500],[86223,140993,-3400],[78692,154573,-3450],[77870,156209,-3430],[79832,154009,-3500],[75501,147178,-3530]],
  de_village: [[3040,24240,-3700],[1184,21856,-3240],[3760,25136,-3700],[672,20096,-3350],[1248,14512,-3180],[-8176,23120,-3450],[-10208,25408,-3560],[-11456,23936,-3700],[-9632,22624,-3650],[-5776,22080,-3510],[2224,11936,-3050],[1744,8640,-3250],[2784,7872,-3110],[3216,10128,-2980],[3584,6976,-3020],[-10768,21952,-3600],[-11360,22688,-3600],[-12784,23232,-3630],[-13632,21872,-3620],[-11984,21232,-3600]],
  ti_village: [[-79411,240677,-3450],[-80480,242640,-3690],[-80336,244656,-3680],[-82464,247248,-3570],[-89522,241696,-3530],[-87056,237952,-3580],[-89536,240336,-3560],[-88208,241360,-3560],[-85328,238080,-3660],[-89760,237408,-3660],[-92976,240560,-3380],[-94448,240944,-3300],[-93552,245296,-3530],[-91584,238480,-3650],[-88720,238976,-3650],[-91760,243664,-3440],[-81680,249696,-3630],[-83808,251264,-3630],[-83328,238304,-3700],[-91296,236272,-3690]],
  elven_village: [[40720,56064,-3580],[39760,55040,-3410],[43152,55920,-3620],[44192,56960,-3580],[39328,56256,-3580],[40448,57744,-3600],[38080,52048,-3500],[38784,51824,-3470],[37088,51248,-3400],[37952,49680,-3480],[38848,47072,-3580],[36688,49856,-3440],[36096,46544,-3680],[37200,45232,-3600],[50128,55472,-3410],[51856,54432,-3320],[53136,54592,-3420],[51824,58624,-3400],[51232,59216,-3320],[49808,56240,-3430]],
  orc_village: [[-43552,-121488,-233],[-42560,-121344,-188],[-41536,-122960,-308],[-40464,-122752,-364],[-45568,-107296,-516],[-46512,-106032,-700],[-44304,-105888,-1156],[-43728,-106688,-1304],[-40000,-109200,-1736],[-39792,-110832,-1860],[-39136,-112688,-1844],[-37888,-112608,-1772]],
  gludin_village: [[-81616,157104,-3150],[-80688,157216,-3150],[-79568,156960,-3150],[-78800,157744,-3150],[-80448,157968,-3130],[-81712,159536,-3230],[-79744,160592,-3330],[-79584,159408,-3180],[-74016,150656,-2800],[-72720,149632,-2780],[-75904,162000,-3300],[-75488,161472,-3250],[-74688,160736,-3200],[-74352,161488,-3250],[-76656,160768,-3280],[-77472,160960,-3470],[-77776,158752,-3270],[-80448,161488,-3420],[-75440,162672,-3350],[-81760,161248,-3200]],
  dwarven_village: [[118160,-179328,-1578],[119024,-180208,-2180],[119728,-180912,-2649],[119776,-181968,-2948],[119392,-183968,-3125],[119520,-184928,-3196],[119568,-186016,-3220],[119984,-187312,-3260],[119632,-188352,-3260],[119264,-188736,-3203],[118656,-187760,-2828]],
  gludio_town: [[-17280,125392,-3120],[-16128,126944,-3120],[-14464,128288,-3250],[-13040,128768,-3350],[-15600,127904,-3150],[-16128,128592,-3230],[-15632,129456,-3400],[-16960,127696,-3200],[-17632,126320,-3150],[-18704,124960,-3100],[-17760,121888,-3140],[-17472,122752,-3100],[-18720,124080,-3130],[-19008,122432,-3200],[-20048,122432,-3280],[-19008,126160,-3250],[-18480,127184,-3300],[-19664,125440,-3180],[-20176,124512,-3350],[-19040,121632,-3200]],
  dion_town: [[17555,170393,-3400],[17699,170153,-3400],[17315,170041,-3400],[17283,170329,-3400],[17536,170505,-3400],[17299,170341,-3400],[17085,170170,-3400],[17421,169993,-3400],[17820,170054,-3400],[18054,170263,-3400],[17931,170381,-3400]],
  floran_village: [[17555,170393,-3451],[17699,170153,-3451],[17315,170041,-3451],[17283,170329,-3451],[17536,170505,-3451],[17299,170341,-3451],[17085,170170,-3451],[17421,169993,-3451],[17820,170054,-3451],[18054,170263,-3451],[17931,170381,-3451]],
  oren_town: [[76576,50151,-3200],[77310,50317,-3160],[77250,51285,-3160],[78811,51106,-3160],[75755,51372,-3250],[75613,52504,-3200],[74459,52441,-3260],[74467,53354,-3200],[73600,53918,-3170],[71102,57875,-3330],[70052,59300,-3580],[70420,57480,-3480],[75474,60125,-2730],[74880,60818,-2820],[88011,56589,-3560],[91239,53120,-3430],[81785,46306,-3160],[80708,44609,-3120],[70139,55885,-3550],[80236,45675,-3150]],
  hunters_village: [[122098,70373,-2864],[118674,71218,-2743],[118040,67175,-2905],[119300,70660,-2850],[118851,70566,-2800],[112655,70976,-3122],[119712,66376,-2960],[107511,82890,-2515],[105702,82773,-2803],[104257,82194,-2581],[104474,81109,-2651]],
  aden_town: [[136398,28901,-3582],[137292,28485,-3290],[155925,28554,-3164],[157608,23866,-3760],[157463,28770,-3371],[159348,28561,-3400],[160236,14119,-3892],[156764,13774,-3960],[161426,23055,-3670],[136380,21899,-3647],[137708,15640,-3800],[136629,28127,-3258]],
  goddard_town: [[142656,-55008,-3024],[142832,-55680,-3462],[143152,-56368,-3456],[145344,-59472,-3344],[145872,-59744,-3328],[150304,-59800,-3504],[152080,-56576,-3415],[142880,-56992,-3418],[144544,-58976,-3440],[146688,-60048,-3447],[146000,-60704,-3450],[145248,-60064,-3440],[144368,-59616,-3512],[143536,-57456,-3424],[150576,-59024,-3488],[149680,-59600,-3440],[149360,-60576,-3520]],
  rune_town: [[42640,-54496,-2310],[38304,-55440,-1136],[40192,-57600,-2343],[38400,-56832,-992],[35632,-54800,-1744],[37152,-56272,-272],[43936,-56480,-3627],[39440,-60080,-2870],[41376,-55376,-1488],[41920,-57760,-2392],[42496,-58192,-3264],[40784,-59888,-2600]],
  innadril_town: [[117872,225536,-3200],[118064,225648,-3200],[101696,221808,-3520],[101552,221568,-3520],[100784,218272,-3420],[100928,218560,-3420]],
};

const REF_RESTART_CELL_TO_GROUP = Object.fromEntries(
  Object.entries(REF_RESTART_RESOLVED_REGION_GROUPS).flatMap(([group, cells]) => cells.map((cell) => [cell, group]))
);

// Reference transcription of `TownRespawn.getRegionGroup` / `getClosestTown` /
// `getRespawnCoords` / `getChaoticRespawnCoords` / `restartCoords`. `locZ` null
// models the native `Option<i32>` None (JS `Number.nan` non-finite Z).
function refRestartInsidePolygon(locX, locY, points) {
  let inside = false;
  for (let index = 0, previous = points.length - 1; index < points.length; previous = index++) {
    const [x, y] = points[index];
    const [previousX, previousY] = points[previous];
    const crosses = (y > locY) !== (previousY > locY);
    if (crosses && locX < ((previousX - x) * (locY - y)) / (previousY - y) + x) inside = !inside;
  }
  return inside;
}
function refRestartRegionGroup(locX, locY, locZ) {
  const cell = ((locX >> 15) + 20) + "_" + ((locY >> 15) + 18);
  const numericZ = locZ === null || locZ === undefined ? NaN : Number(locZ);
  const dungeon = REF_RESTART_DUNGEON_OVERRIDES.find((candidate) => candidate.cell === cell && Number.isFinite(numericZ) && numericZ < candidate.belowZ);
  if (dungeon) return dungeon.group;
  const zone = REF_RESTART_RESPAWN_ZONES.find((candidate) => refRestartInsidePolygon(locX, locY, candidate.points));
  if (zone) return zone.group;
  return REF_RESTART_CELL_TO_GROUP[cell] || null;
}
function refRestartClosestTownKey(locX, locY, locZ) {
  const group = refRestartRegionGroup(locX, locY, locZ);
  if (group && REF_RESTART_TOWNS[group]) return group;
  const keys = Object.keys(REF_RESTART_TOWNS);
  let closestKey = keys[0];
  let closest = REF_RESTART_TOWNS[closestKey];
  let closestDistance = (closest.locX - locX) ** 2 + (closest.locY - locY) ** 2;
  for (const key of keys) {
    const town = REF_RESTART_TOWNS[key];
    const distance = (town.locX - locX) ** 2 + (town.locY - locY) ** 2;
    if (distance < closestDistance) { closestKey = key; closest = town; closestDistance = distance; }
  }
  return closestKey;
}
function refRestartRespawnCoords(locX, locY, locZ) {
  const closestKey = refRestartClosestTownKey(locX, locY, locZ);
  const closest = REF_RESTART_TOWNS[closestKey];
  const town = REF_RESTART_TOWNS[closest.respawnTown || closestKey];
  return {
    locX: town.locX + REF_RESTART_GATEKEEPER_OFFSET.locX,
    locY: town.locY + REF_RESTART_GATEKEEPER_OFFSET.locY,
    locZ: town.locZ,
  };
}
function refRestartChaoticCoords(locX, locY, locZ, roll) {
  const group = refRestartRegionGroup(locX, locY, locZ);
  const points = group ? REF_RESTART_CHAOTIC_RESPAWNS[group] : null;
  if (!points || !points.length) return refRestartRespawnCoords(locX, locY, locZ);
  const index = Math.min(points.length - 1, Math.floor(Number(roll) * points.length));
  const [locXOut, locYOut, locZOut] = points[index];
  return { locX: locXOut, locY: locYOut, locZ: locZOut };
}
function refRestartNeedsRoll(locX, locY, locZ, karma) {
  const group = refRestartRegionGroup(locX, locY, locZ);
  return Number(karma) > 0 && !!group && !!(REF_RESTART_CHAOTIC_RESPAWNS[group] && REF_RESTART_CHAOTIC_RESPAWNS[group].length);
}
function refRestartExpected(locX, locY, locZ, karma, roll) {
  const dest = Number(karma) > 0
    ? refRestartChaoticCoords(locX, locY, locZ, roll)
    : refRestartRespawnCoords(locX, locY, locZ);
  return {
    locX: dest.locX,
    locY: dest.locY,
    locZ: dest.locZ,
    regionalGroup: refRestartRegionGroup(locX, locY, locZ),
    townKey: refRestartClosestTownKey(locX, locY, locZ),
    needsRoll: refRestartNeedsRoll(locX, locY, locZ, karma),
  };
}
function refRespawnHp(maxHp) {
  return Math.max(1, Math.round((Number(maxHp) || 0) * 0.7));
}

// Reference transcription of `ValidatePosition.js` gates, fall damage and underground snap.
const REF_FALL_HEIGHT = 333;
const REF_FALL_THROUGH_TOLERANCE = 100;
const REF_FALLING_VALIDATION_DELAY_MS = 10000;
const REF_IMMOBILE_XY_TOLERANCE = 16;
const REF_IMMOBILE_Z_TOLERANCE = 64;
function refImmobileStop(from, to) {
  return Math.hypot(Number(to.x) - Number(from.x), Number(to.y) - Number(from.y)) > REF_IMMOBILE_XY_TOLERANCE
    || Math.abs(Number(to.z) - Number(from.z)) > REF_IMMOBILE_Z_TOLERANCE;
}
function refValidatePosition(input) {
  const g = input.gates;
  if (g.teleportPending) return { decision: "ignore_teleport_pending", sendStop: false };
  const immobile = g.dead || g.fakeDead || !g.effectsCanMove || g.seated || g.privateStore || g.weightPenaltyImmobile;
  if (immobile) return { decision: "immobile", sendStop: refImmobileStop(input.from, input.to) };
  if (Number(g.fallingUntilMs) > Number(input.nowMs) && !g.flying) return { decision: "falling_cooldown", sendStop: false };
  return { decision: "accept", sendStop: false };
}
function refFallOutcome(input) {
  const currentHp = Number(input.currentHp) || 0;
  const inactive = { outcome: "inactive", damage: 0, hpAfter: currentHp, systemMessage296: false, cooldownUntilMs: null };
  if (input.dead || input.flying) return inactive;
  if (Number(input.fallingUntilMs) > Number(input.nowMs)) {
    return { outcome: "cooldown", damage: 0, hpAfter: currentHp, systemMessage296: false, cooldownUntilMs: null };
  }
  const height = Number(input.previousZ) - Number(input.nextZ);
  if (!(height > REF_FALL_HEIGHT) || !input.hasGeodata) return inactive;
  const maxHp = Number(input.maxHp) || 0;
  const baseDamage = height * maxHp / 1000;
  const damage = Math.floor(Math.max(0, baseDamage + (Number(input.fallAdd) || 0)) * (Number(input.fallMul) || 0));
  let hpAfter = currentHp;
  if (damage > 0 && currentHp > 1) hpAfter = Math.max(1, currentHp - Math.min(damage, currentHp - 1));
  return {
    outcome: "fall",
    damage,
    hpAfter,
    systemMessage296: damage > 0,
    cooldownUntilMs: Number(input.nowMs) + REF_FALLING_VALIDATION_DELAY_MS,
  };
}
function refCanCheckUnderground(c) {
  return !c.flying && !c.stateWater && !c.hasBoat && !(Number(c.vehicleId) > 0) && c.hasGeodata && !c.inWaterZone;
}
function refUndergroundSnap(input) {
  if (!input.canCheck) return { outcome: "not_applicable", correctedZ: null };
  if (Number(input.targetZ) >= Number(input.previousZ)) return { outcome: "no_snap", correctedZ: null };
  if (Number(input.floorZ) - Number(input.targetZ) <= REF_FALL_THROUGH_TOLERANCE) return { outcome: "no_snap", correctedZ: null };
  if (Number(input.floorZ) - Number(input.previousZ) > REF_FALL_THROUGH_TOLERANCE) return { outcome: "no_snap", correctedZ: null };
  if (!input.movementAdmitted) return { outcome: "blocked", correctedZ: input.floorZ };
  return { outcome: "snapped", correctedZ: input.floorZ };
}
function refSnapFallExpected(input, snap) {
  if (!input.applyFallDamage || snap.outcome !== "snapped") return null;
  return refFallOutcome({
    previousZ: input.previousZ,
    nextZ: snap.correctedZ,
    maxHp: input.maxHp,
    currentHp: input.currentHp,
    fallAdd: 0,
    fallMul: 1,
    hasGeodata: true,
    dead: false,
    flying: false,
    fallingUntilMs: 0,
    nowMs: input.nowMs,
  });
}

// ---- D2 trade receiver capacity reference (D2-5, pre-cutover BotTradeService.inventoryCapacity) ----
function refTradeMaxLoad(inputs) {
  if (inputs.maxLoadSpecial === "NaN") return NaN;
  if (inputs.maxLoadSpecial === "Infinity") return Infinity;
  if (inputs.maxLoadSpecial === "-Infinity") return -Infinity;
  return Number(inputs.maxLoad);
}
function refTradeFailureOf(slotsOk, weightOk, stackOk) {
  if (!slotsOk) return "slots";
  if (!weightOk) return "weight";
  if (!stackOk) return "stack";
  return null;
}
function refTradeCombineFailures(a, b) {
  if (!a.slotsOk || !b.slotsOk) return "slots";
  if (!a.weightOk || !b.weightOk) return "weight";
  if (!a.stackOk || !b.stackOk) return "stack";
  return null;
}
// Canonical settlement projection: raw-row allowance projected <= max(slotLimit, currentRows),
// weight allowance projectedLoad <= max(maxLoad, currentLoad), and stack merge targets matching
// the delivery SQL target rule (lowest-id remaining row for (selfId, enchant) with equipped = 0
// and no pet metadata). Pre-cutover JS inventoryCapacity keys stack targets by selfId only and
// ignores equipped/pet-metadata rows; crossCheck records and verifies those divergences.
function refTradeCapacityDeliveryAware(inputs) {
  const slotLimit = refInventoryCapacity(inputs.race, inputs.expandInventoryLevel || 0);
  const maxLoad = refTradeMaxLoad(inputs);
  const bag = (inputs.bag || []).filter((row) => Number(row.amount) > 0);
  const outgoing = inputs.outgoing || [];
  const incoming = inputs.incoming || [];
  const outgoingQty = new Map(outgoing.map((line) => [Number(line.objectId), Number(line.amount)]));
  const currentRows = bag.length;
  const currentLoad = bag.reduce((sum, row) => sum + Number(row.mass || 0) * Number(row.amount), 0);
  const lineLoad = (lines) => lines.reduce((sum, line) => sum + Number(line.mass || 0) * Number(line.amount), 0);
  const projectedLoad = currentLoad - lineLoad(outgoing) + lineLoad(incoming);
  let remainingRows = 0;
  const targets = new Map();
  for (const row of bag) {
    const remaining = Number(row.amount) - (outgoingQty.get(Number(row.id)) || 0);
    if (remaining <= 0) continue;
    remainingRows += 1;
    if (row.equipped === true || row.petItem === true) continue;
    const key = String(row.selfId) + ":" + String(row.enchant || 0);
    const current = targets.get(key);
    if (!current || Number(row.id) < current.id) targets.set(key, { id: Number(row.id), amount: remaining });
  }
  let incomingNew = 0;
  let stackOk = true;
  for (const line of incoming) {
    const amount = Number(line.amount);
    if (!(amount > 0)) { stackOk = false; continue; }
    if (line.stackable === true) {
      const key = String(line.selfId) + ":" + String(line.enchant || 0);
      const current = targets.get(key);
      if (current) {
        const next = current.amount + amount;
        if (next > MAX_STACK) { stackOk = false; current.amount = MAX_STACK; } else { current.amount = next; }
      } else {
        if (amount > MAX_STACK) stackOk = false;
        incomingNew += 1;
        targets.set(key, { id: -Infinity, amount: Math.min(amount, MAX_STACK) });
      }
    } else {
      incomingNew += amount;
    }
  }
  const projectedRows = remainingRows + incomingNew;
  const slotsOk = projectedRows <= Math.max(slotLimit, currentRows);
  const weightOk = !Number.isFinite(maxLoad) || projectedLoad <= Math.max(maxLoad, currentLoad);
  return {
    slotLimit, currentRows, remainingRows, incomingNewRows: incomingNew, projectedRows,
    slotsOk, currentLoad, projectedLoad, weightOk, stackOk,
    failure: refTradeFailureOf(slotsOk, weightOk, stackOk),
  };
}
// Exact transcription of the pre-cutover JS BotTradeService.inventoryCapacity projection
// (stack targets and incomingNew keyed by selfId only; equipped/pet-metadata rows are not filtered).
function refTradeCapacityJsLike(inputs) {
  const slotLimit = refInventoryCapacity(inputs.race, inputs.expandInventoryLevel || 0);
  const maxLoad = refTradeMaxLoad(inputs);
  const inventory = inputs.bag || [];
  const outgoing = inputs.outgoing || [];
  const incoming = inputs.incoming || [];
  const outgoingAmounts = new Map(outgoing.map((line) => [Number(line.objectId), Number(line.amount)]));
  const remaining = inventory.filter((row) => Number(row.amount) > (outgoingAmounts.get(Number(row.id)) || 0));
  const remainingStacks = new Set(remaining.filter((row) => row.stackable === true).map((row) => Number(row.selfId)));
  const remainingStackTargets = new Map();
  for (const row of remaining) {
    if (row.stackable !== true) continue;
    const selfId = Number(row.selfId);
    const remainingAmount = Number(row.amount) - (outgoingAmounts.get(Number(row.id)) || 0);
    const current = remainingStackTargets.get(selfId);
    if (!current || Number(row.id) < current.id) remainingStackTargets.set(selfId, { id: Number(row.id), amount: remainingAmount });
  }
  const projectedStackAmounts = new Map([...remainingStackTargets.entries()].map(([selfId, entry]) => [selfId, entry.amount]));
  let incomingNew = 0;
  let stackOk = true;
  for (const line of incoming) {
    if (line.stackable !== true) {
      incomingNew += Number(line.amount);
    } else {
      const selfId = Number(line.selfId);
      if (!remainingStacks.has(selfId)) {
        incomingNew += 1;
        remainingStacks.add(selfId);
      }
      const nextAmount = (projectedStackAmounts.get(selfId) || 0) + Number(line.amount);
      if (!Number.isSafeInteger(nextAmount) || nextAmount > MAX_STACK) stackOk = false;
      projectedStackAmounts.set(selfId, nextAmount);
    }
  }
  const currentRows = inventory.length;
  const projectedRows = remaining.length + incomingNew;
  const currentLoad = inventory.reduce((sum, row) => sum + Number(row.mass || 0) * Number(row.amount), 0);
  const lineLoad = (lines) => lines.reduce((sum, line) => sum + Number(line.mass || 0) * Number(line.amount), 0);
  const projectedLoad = currentLoad - lineLoad(outgoing) + lineLoad(incoming);
  const slotsOk = projectedRows <= Math.max(slotLimit, currentRows);
  const weightOk = !Number.isFinite(maxLoad) || projectedLoad <= Math.max(maxLoad, currentLoad);
  return {
    slotLimit, currentRows, remainingRows: remaining.length, incomingNewRows: incomingNew, projectedRows,
    slotsOk, currentLoad, projectedLoad, weightOk, stackOk,
    failure: refTradeFailureOf(slotsOk, weightOk, stackOk),
  };
}

// ---- D2 castle shop tax / treasury reference formulas (pre-cutover JS) ----
const CASTLE_MAX_ADENA = 2_147_483_647;
const CASTLE_STARTING_TAX = 15;
const CASTLE_TAX_LIMITS = [15, 5, 25];
const CASTLE_ADEN_ID = 5;
function refEffectiveTaxPct(taxPct, taxLimitPct) {
  const tax = Number(taxPct) || 0;
  const limit = Number(taxLimitPct) || 0;
  return Math.max(0, Math.min(tax, Math.max(0, limit)));
}
function refTaxQuoteAtRate(price, ratePct) {
  if (!(Number(price) > 0)) return 0;
  return Math.floor(Number(price) * Math.max(0, Math.min(100, Number(ratePct) || 0)) / 100);
}
function refTaxQuote(price, taxPct, taxLimitPct) {
  return refTaxQuoteAtRate(price, refEffectiveTaxPct(taxPct, taxLimitPct));
}
function refDisplayPrice(basePrice, taxPct, taxLimitPct) {
  return Number(basePrice) + refTaxQuote(basePrice, taxPct, taxLimitPct);
}
function refPurchaseCharge(subtotal, taxPct, taxLimitPct) {
  const value = Number(subtotal);
  if (!Number.isSafeInteger(value) || value < 0 || value > CASTLE_MAX_ADENA) return null;
  const tax = refTaxQuote(value, taxPct, taxLimitPct);
  const charge = value + tax;
  if (charge > CASTLE_MAX_ADENA) return null;
  return { tax, charge };
}
function refStrifeTax({ period, winner, ownersStrife }) {
  const strife = period === 3 && winner !== 0 && ownersStrife === winner ? ownersStrife : 0;
  return { strife, taxLimitPct: CASTLE_TAX_LIMITS[strife] };
}
function refShopTaxQuote({ castleId, ownerClanId, taxPct, taxLimitPct }) {
  if (ownerClanId === null || ownerClanId === undefined || Number(ownerClanId) <= 0) return null;
  const rate = refEffectiveTaxPct(taxPct, taxLimitPct);
  if (rate <= 0) return null;
  return { castleId: Number(castleId), ownerClanId: Number(ownerClanId), rate };
}
function refQuoteChanged(initial, current) {
  const before = refShopTaxQuote(initial);
  const after = refShopTaxQuote(current);
  const same = before === null ? after === null
    : after !== null && before.castleId === after.castleId
      && before.ownerClanId === after.ownerClanId && before.rate === after.rate;
  return !same;
}
function refAdenTribute(sellerId, aden, taxLimitPct, tax) {
  if (!aden || aden.castleId === sellerId || aden.ownerClanId === null
      || aden.ownerClanId === undefined || Number(aden.ownerClanId) <= 0) return 0;
  return refTaxQuote(tax, aden.taxPct, taxLimitPct);
}
function refTreasuryCredit(current, amount) {
  if (current < 0 || current > CASTLE_MAX_ADENA || amount < 0) return null;
  const credited = Math.min(amount, CASTLE_MAX_ADENA - current);
  return credited <= 0 ? null : { treasury: current + credited, credited };
}
const C4_CASTLE_TAX_SCHEDULES = {
  1: { sysgetRate: 40, parentCastleId: 5, tributeRate: 25 },
  2: { sysgetRate: 40, parentCastleId: 5, tributeRate: 25 },
  3: { sysgetRate: 75, parentCastleId: 5, tributeRate: 50 },
  4: { sysgetRate: 40, parentCastleId: 5, tributeRate: 25 },
  5: { sysgetRate: 40, parentCastleId: 0, tributeRate: 0 },
  6: { sysgetRate: 0,  parentCastleId: 5, tributeRate: 25 },
  7: { sysgetRate: 40, parentCastleId: 5, tributeRate: 25 },
};
function refDistributeTax({ seller, aden, taxLimitPct, tax }) {
  if (!Number.isInteger(taxLimitPct) || taxLimitPct < 0) {
    throw new Error("invalid taxLimitPct: " + taxLimitPct);
  }
  const sched = C4_CASTLE_TAX_SCHEDULES[seller.castleId] || { sysgetRate: 0, parentCastleId: 0, tributeRate: 0 };
  const gross = Math.trunc((tax * (100 - sched.sysgetRate)) / 100);
  const parentOwned = Boolean(
    aden && aden.castleId !== seller.castleId && aden.castleId === sched.parentCastleId
      && aden.ownerClanId !== null && aden.ownerClanId !== undefined && Number(aden.ownerClanId) > 0,
  );
  const tribute = parentOwned ? Math.trunc((gross * sched.tributeRate) / 100) : 0;
  const sellerResult = refTreasuryCredit(seller.treasury, gross - tribute);
  const sellerCredit = sellerResult ? sellerResult.credited : 0;
  const sellerTreasury = sellerResult ? sellerResult.treasury : seller.treasury;
  const adenInitial = aden ? aden.treasury : 0;
  const adenResult = tribute > 0 ? refTreasuryCredit(adenInitial, tribute) : null;
  const adenCredit = adenResult ? adenResult.credited : 0;
  const adenTreasury = adenResult ? adenResult.treasury : adenInitial;
  return { tribute, sellerCredit, sellerTreasury, adenCredit, adenTreasury };
}

// ---- D3b hot shot stock, load/consume and multiplier reference formulas ----
// Transcribed from the pre-cutover JS refs (`ShotStock.js`, `AutoSoulShot.js`,
// `Backpack.js`, `Attack.js`, `Formulas.js`, `HitRules.js`, `Response/index.js`).
// `crossCheck()` replays the real `ShotStock.js` (grade tables, kindForSelfId,
// actionShotKind, isCompatibleWithActor) and `Formulas.js` (melee/blow/magic/
// heal/cast-time); weapon per-action counts are scanned from data/Items/Weapons.
// Values are never produced by calling Rust.
const SHOT_RANKS = ["none", "d", "c", "b", "a", "s"];
const SHOT_SOULSHOT_BY_RANK = { none: 1835, d: 1463, c: 1464, b: 1465, a: 1466, s: 1467 };
const SHOT_SPIRITSHOT_BY_RANK = { none: 2509, d: 2510, c: 2511, b: 2512, a: 2513, s: 2514 };
const SHOT_BLESSED_SPIRITSHOT_BY_RANK = { none: 3947, d: 3948, c: 3949, b: 3950, a: 3951, s: 3952 };
const SHOT_BEGINNER_SOULSHOT = 5789;
const SHOT_BEGINNER_SPIRITSHOT = 5790;
const SHOT_GRADE = { none: 0, d: 1, c: 2, b: 3, a: 4, s: 5 };
function shotNormalizeRank(rank) {
  const value = String(rank || "none").toLowerCase();
  return SHOT_SOULSHOT_BY_RANK[value] ? value : "none";
}
function refShotKindForId(selfId) {
  const id = Number(selfId);
  if (Object.values(SHOT_SOULSHOT_BY_RANK).includes(id) || id === SHOT_BEGINNER_SOULSHOT) return "soulshot";
  if (Object.values(SHOT_SPIRITSHOT_BY_RANK).includes(id) || id === SHOT_BEGINNER_SPIRITSHOT) return "spiritshot";
  if (Object.values(SHOT_BLESSED_SPIRITSHOT_BY_RANK).includes(id)) return "blessedSpiritshot";
  return null;
}
function refShotIdFor(kind, rank) {
  const value = shotNormalizeRank(rank);
  if (kind === "blessedSpiritshot") return SHOT_BLESSED_SPIRITSHOT_BY_RANK[value];
  if (kind === "spiritshot") return SHOT_SPIRITSHOT_BY_RANK[value];
  return SHOT_SOULSHOT_BY_RANK[value];
}
function refShotBeginnerId(kind) {
  if (kind === "soulshot") return SHOT_BEGINNER_SOULSHOT;
  if (kind === "spiritshot") return SHOT_BEGINNER_SPIRITSHOT;
  return null;
}
function refShotCompatible(kind, itemId, rank) {
  if (refShotIdFor(kind, rank) === Number(itemId)) return true;
  return shotNormalizeRank(rank) === "none" && refShotBeginnerId(kind) === Number(itemId);
}
function refActionShotKind(magic, ssBoost) {
  if (magic) return "spiritshot";
  return Number(ssBoost) <= 0 ? null : "soulshot";
}
function refShotGrade(rank) { return SHOT_GRADE[shotNormalizeRank(rank)]; }
function refShotAttackFlags(used, rank) { return used ? (0x10 | refShotGrade(rank)) : 0; }
function refWeaponShotCost(kind, soulshots, spiritshots) { return kind === "soulshot" ? soulshots : spiritshots; }
function refShotLoaded(loaded = {}) {
  return {
    soulshot: !!loaded.soulshot,
    spiritshot: !!loaded.spiritshot,
    blessedSpiritshot: !!loaded.blessedSpiritshot,
  };
}
function refTryCharge(kind, owned, cost, loaded = {}) {
  const cur = refShotLoaded(loaded);
  const isLoaded = kind === "soulshot" ? cur.soulshot : cur.spiritshot;
  if (isLoaded || !(Number(cost) > 0) || Number(owned) < Number(cost)) {
    return { charged: false, consumed: 0, loaded: cur };
  }
  if (kind === "soulshot") {
    cur.soulshot = true;
  } else {
    cur.spiritshot = true;
    cur.blessedSpiritshot = kind === "blessedSpiritshot";
  }
  return { charged: true, consumed: Number(cost), loaded: cur };
}
function refMeleeShotState(loaded = {}, landed = false) {
  const cur = refShotLoaded(loaded);
  const swung = cur.soulshot;
  const used = !!landed && swung;
  const discharged = swung;
  if (discharged) cur.soulshot = false;
  return { swung, used, discharged, loaded: cur };
}
function refClearShotForCast(magic, loaded = {}) {
  const cur = refShotLoaded(loaded);
  if (magic) { cur.spiritshot = false; cur.blessedSpiritshot = false; }
  else cur.soulshot = false;
  return cur;
}
function refMeleeShotDamage(pAtk, pAtkRnd, pDef, soulshot, rngRoll = 0) {
  const variation = Math.floor(rngRoll * (2 * pAtkRnd + 1)) - pAtkRnd;
  const pAtkRndMul = 1 + variation / 100;
  return ((70 * (pAtk * (soulshot ? 2 : 1))) / pDef) * pAtkRndMul;
}
function refBlowShotDamage(pAtk, pAtkRnd, pDef, power, soulshot, rngRoll = 0) {
  const damage = (pAtk * (soulshot ? 2 : 1)) + Number(power);
  return (70 * damage / Math.max(1, pDef)) + (Math.max(0, pAtkRnd) * Math.max(0, Math.min(1, rngRoll)));
}
function refMagicShotDamage(mAtk, power, mDef, spiritshot, blessedSpiritshot) {
  let boosted = Number(mAtk) || 0;
  if (blessedSpiritshot) boosted *= 4;
  else if (spiritshot) boosted *= 2;
  return (91 * Math.sqrt(boosted) * Number(power)) / Number(mDef);
}
function refHealShotAmount(power, spiritshot, blessedSpiritshot) {
  let amount = Number(power) || 0;
  if (blessedSpiritshot) amount *= 1.5;
  else if (spiritshot) amount *= 1.3;
  return Math.max(0, amount);
}
function refEffectLandShotModifier(soulshot, spiritshot, blessedSpiritshot) {
  if (blessedSpiritshot) return 200;
  return (spiritshot || soulshot) ? 150 : 100;
}
function refShotCastHitTime(baseHitTime, speed, magic, spiritshot, staticHitTime = false) {
  const base = Math.max(0, Number(baseHitTime) || 0);
  if (staticHitTime) return base;
  let hitTime = (base / speed) * 333;
  if (magic && spiritshot) hitTime = Math.floor(hitTime * 0.70);
  return base >= 500 ? Math.max(500, hitTime) : hitTime;
}
function refShotCoolTime(baseCoolMs, speed, magic, spiritshot, staticHitTime = false) {
  const base = Math.max(0, Number(baseCoolMs) || 0);
  if (!base || staticHitTime) return base;
  const scaled = Math.floor((base * 333) / speed);
  return magic && spiritshot ? Math.floor(scaled * 0.70) : scaled;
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
// ---------------------------------------------------------------------------
// D3a combat hit/crit modifiers (hit.night, crit.physical, crit.physical_skill,
// crit.magic, stats.effect_stat_keys). Reference values are computed from the
// pre-cutover JS formulas and pinned data below; crossCheck() replays the real
// HitRules/Formulas/C4WeaponSA modules.
// ---------------------------------------------------------------------------
function pinnedText(relPath) {
  const pinned = gitShow(relPath);
  if (pinned !== null) return pinned;
  try {
    return fs.readFileSync(path.join(REPO_ROOT, relPath), "utf8");
  } catch {
    return null;
  }
}
function parseInt16Table(source, name) {
  const marker = name + ": [i16; 100] = [";
  const start = source.indexOf(marker);
  if (start < 0) throw new Error("missing base stat table " + name);
  const bodyStart = start + marker.length;
  const end = source.indexOf("];", bodyStart);
  const values = source.slice(bodyStart, end).split(",").map((v) => v.trim()).filter((v) => v !== "" && Number.isFinite(Number(v))).map((v) => Number(v));
  if (values.length !== 100) throw new Error("unexpected table length for " + name + ": " + values.length);
  return values;
}
const BASE_STAT_TABLES = (() => {
  const src = pinnedText("crates/l2-c4-rules-verified/src/lib.rs") || "";
  return ["STR", "DEX", "CON", "INT", "WIT", "MEN"].map((name) => parseInt16Table(src, name + "_BONUS_PCT"));
})();
const STAT_STR = 0;
const STAT_DEX = 1;
const STAT_WIT = 4;
function refBaseStatPct(kind, value) {
  const table = BASE_STAT_TABLES[kind];
  const num = Number(value);
  if (!Number.isFinite(num)) return table[1];
  const idx = Math.max(1, Math.min(99, Math.trunc(num)));
  return table[idx];
}
function refBaseStatMod(kind, value) {
  return (100 + refBaseStatPct(kind, value)) / 100;
}
function refHitChance(accuracy, evasion, context = {}, zDiff = 0) {
  const acc = Number.isFinite(Number(accuracy)) ? Number(accuracy) : 0;
  const eva = Number.isFinite(Number(evasion)) ? Number(evasion) : 0;
  const d = Math.max(0, (eva - 23.595812471552115 - acc) * -26811.9);
  const base = Math.cbrt(d) + 5;
  const locBonus = context.behind ? 1.3 : (context.front === false ? 1.2 : 1.0);
  // `zDiff` follows `actor_z - target_z`; height bonus uses `dz = target_z - actor_z`.
  const dz = Number.isFinite(Number(zDiff)) ? -Number(zDiff) : 0;
  let heightBonus;
  if (dz <= -1100) heightBonus = 0;
  else if (dz <= -300) heightBonus = (dz * 0.125 + 37.5) / 100 + 1;
  else if (dz <= 100) heightBonus = 1;
  else if (dz <= 500) heightBonus = (dz * -0.25 + 25) / 100 + 1;
  else heightBonus = 0;
  const modifier = heightBonus * locBonus * 100;
  const rawPermille = heightBonus * locBonus * base * 10;
  return { rawPermille, modifier, chance: Math.max(Math.min(rawPermille, 980), 300) / 1000 };
}
function refRollCritical(rate, roll) {
  return (Number(rate) || 0) > roll * 1000;
}
function refPhysicalSkillCritRate(baseCritRate, str) {
  const base = Number(baseCritRate) || 0;
  return base > 0 ? base * 10 * refBaseStatMod(STAT_STR, Math.max(1, Math.round(Number(str) || 1))) : 0;
}
function refMagicCriticalRate({ casterWitFactor = 0, mul = 1, add = 0 } = {}) {
  return Number(casterWitFactor) * 0.5 * Number(mul) + Number(add);
}
function refMagicCritRolls(casterWitFactor, mul, add, roll) {
  return Number(roll) * 100 < refMagicCriticalRate({ casterWitFactor, mul, add });
}
function refDexFactor(dex) {
  return refBaseStatMod(STAT_DEX, Number(dex));
}
function refTruncTowardZero(x) {
  const n = Number(x);
  return n < 0 ? -Math.floor(-n) : Math.floor(n);
}
function refBlowCritChancePct(dexFactor, critParam) {
  return Number(dexFactor) * Number(critParam) / 100;
}
function refBlowCritRolls(dexFactor, critParam, roll) {
  return Number(roll) * 100 < refBlowCritChancePct(dexFactor, critParam);
}
function refBlowRawPts({ pAtk = 0, power = 0, burst = 1, spread = 1, critDamage = 1, positionalCritMul = 1, positionalCritAdd = 0, critAdd = 0, targetMod = 1, attributeMod = 1, pvpMod = 1, shieldPDef = 0, pDef = 0, targetIsPlayer = false, critical = false } = {}) {
  const base = Number(pAtk) * Number(burst) + Number(power);
  const raw = (((base * Number(spread) * Number(critDamage) * Number(positionalCritMul) +
    (Number(positionalCritAdd) + Number(critAdd)) * 6) * 70) /
    (Number(shieldPDef) + Number(pDef))) * Number(targetMod) * Number(attributeMod);
  const withPvp = targetIsPlayer ? raw * Number(pvpMod) : raw;
  return critical ? 2 * withPvp : withPvp;
}
function refMagicResistChancePts(targetLevel, skillMagicLevel, targetWit, casterWit, offset, lower, upper, state) {
  const adjust = Number(state) === 0 || Number(state) === 1 ? 0 : 160;
  const tw = Number(targetWit);
  const cw = Number(casterWit);
  const x = (((Number(targetLevel) - Number(skillMagicLevel)) * 7 + offset + adjust) * tw * tw) / (cw * cw);
  return Math.max(lower, Math.min(upper, x));
}
function refMagicFullFailChancePts(targetLevel, skillMagicLevel, targetWit, casterWit, state) {
  return refMagicResistChancePts(targetLevel, skillMagicLevel, targetWit, casterWit, -130, 0, 95, state);
}
function refMagicHalfResistChancePts(targetLevel, skillMagicLevel, targetWit, casterWit, state) {
  return refMagicResistChancePts(targetLevel, skillMagicLevel, targetWit, casterWit, -100, 1, 95, state);
}
function refMagicOutcomePts(input) {
  const r1 = refMagicFullFailChancePts(input.targetLevel, input.skillMagicLevel, input.targetWitFactor, input.casterWitFactor, input.casterState);
  const r2 = refMagicHalfResistChancePts(input.targetLevel, input.skillMagicLevel, input.targetWitFactor, input.casterWitFactor, input.casterState);
  if (r1 > Number(input.roll1) * 100) return { r1, r2, outcome: "resisted" };
  if (r2 > Number(input.roll2) * 100) return { r1, r2, outcome: "half" };
  return { r1, r2, outcome: "full" };
}
function refCriticalAnger(weaponSelfId, hp) {
  return Number(weaponSelfId) === 4681 && Number(hp) > 12 ? 248 : 0;
}
function refCollectiveCritRate({ dex, weaponCrit, pCritRateMul = 1, pCritRateAdd = 0 }) {
  const raw = refBaseStatMod(STAT_DEX, dex) * weaponCrit * pCritRateMul + pCritRateAdd;
  return Math.min(500, Math.max(0, raw));
}
function refMeleeFormula(pAtk, pAtkRnd, pDef, { critical = false, critDamageMul = 1, critDamageAdd = 0, spreadRoll = 0.5, skillPower = 0 } = {}) {
  const rnd = Math.max(0, Number(pAtkRnd) || 0);
  const roll = Math.max(0, Math.min(0.999999999999, Number(spreadRoll) || 0));
  const variation = Math.floor(roll * (2 * rnd + 1)) - rnd;
  const spread = 1 + variation / 100;
  let damage = (Number(pAtk) || 0) + (Number(skillPower) || 0);
  if (critical) {
    damage = 2 * Math.max(0, Number(critDamageMul) || 1) * (70 * damage / pDef) + ((Number(critDamageAdd) || 0) * 70) / pDef;
  } else {
    damage = 70 * damage / pDef;
  }
  return damage * spread;
}
function refBlowFormula(pAtk, pAtkRnd, pDef, power, { critDamageMul = 1, critDamageAdd = 0, spreadRoll = 0.5 } = {}) {
  let damage = (Number(pAtk) || 0) + (Number(power) || 0);
  damage = Math.max(0, Number(critDamageMul) || 1) * damage + (Number(critDamageAdd) || 0) * 6.5;
  return (70 * damage / Math.max(1, pDef)) + (Math.max(0, Number(pAtkRnd) || 0) * Math.max(0, Math.min(1, Number(spreadRoll) || 0)));
}
function refMagicFormula(mAtk, power, mDef, { spiritshot = false, blessedSpiritshot = false, magicCritical = false } = {}) {
  let boosted = Number(mAtk) || 0;
  if (blessedSpiritshot) boosted *= 4;
  else if (spiritshot) boosted *= 2;
  let damage = (91 * Math.sqrt(boosted) * (Number(power) || 0)) / mDef;
  if (magicCritical) damage *= 4;
  return damage;
}
function parseSkillRuleEntries(source) {
  const entries = new Map();
  const marker = "SkillRuleEntry { skill_id: ";
  let idx = 0;
  while ((idx = source.indexOf(marker, idx)) >= 0) {
    const idStart = idx + marker.length;
    const comma = source.indexOf(",", idStart);
    const skillId = Number(source.slice(idStart, comma));
    const attrsMarker = "attrs: &[";
    const attrsStart = source.indexOf(attrsMarker, comma);
    if (attrsStart < 0) break;
    const bodyStart = attrsStart + attrsMarker.length;
    const lineEnd = source.indexOf("\n", bodyStart);
    entries.set(skillId, source.slice(bodyStart, lineEnd));
    idx = lineEnd;
  }
  return entries;
}
function skillStatValues(attrs, key) {
  const marker = '("' + key + '", ';
  const out = [];
  let pos = 0;
  while (true) {
    const idx = attrs.indexOf(marker, pos);
    if (idx < 0) break;
    const seg = attrs.slice(idx + marker.length);
    if (seg.startsWith("StatValue::Num(")) {
      const start = "StatValue::Num(".length;
      const end = seg.indexOf(")", start);
      out.push(Number(seg.slice(start, end)));
      pos = idx + marker.length + end + 1;
    } else if (seg.startsWith("&[")) {
      const end = seg.indexOf("]", 2);
      const inner = seg.slice(2, end);
      for (const m of inner.matchAll(/StatValue::Num\(([^)]+)\)/g)) out.push(Number(m[1]));
      pos = idx + marker.length + end + 1;
    } else {
      break;
    }
  }
  return out;
}
function skillBaseStatValues(attrs, key) {
  const parts = attrs.split("RuleAttr::").filter((part) => part.startsWith("Stats(") || part.startsWith("StatsByLevel("));
  return parts.flatMap((part) => skillStatValues(part, key));
}
function skillSituationalStatRows(attrs, key) {
  const marker = "RuleAttr::SituationalStats(";
  const idx = attrs.indexOf(marker);
  if (idx < 0) return [];
  const seg = attrs.slice(idx + marker.length);
  const rows = [];
  for (const part of seg.split("SituationalStatDef {").slice(1)) {
    const position = (part.match(/position: "([^"]+)"/) || [])[1] || null;
    const weaponBlock = (part.match(/weapon_kinds: &\[([^\]]*)\]/) || [])[1] || "";
    const weaponKinds = [...weaponBlock.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    const values = skillStatValues(part, key);
    if (values.length) rows.push({ position, weaponKinds, values });
  }
  return rows;
}
function skillTypeOf(attrs) {
  const marker = 'StrProp::SkillType, Some("';
  const idx = attrs.indexOf(marker);
  if (idx < 0) return null;
  const end = attrs.indexOf('"', idx + marker.length);
  return attrs.slice(idx + marker.length, end);
}
function parseEquipmentData(source) {
  const items = new Map();
  const skills = new Map();
  for (const rawLine of source.split("\n")) {
    const line = rawLine.trim();
    if (line.startsWith("ItemSkillRef {")) {
      const get = (key) => {
        const m = line.match(new RegExp(key + ': ("([^"]*)"|([^,}]*))'));
        if (!m) return null;
        return m[2] !== undefined ? m[2] : m[3].trim();
      };
      const selfId = Number(get("self_id"));
      items.set(selfId, { skillId: Number(get("skill_id")), level: Number(get("level")), name: get("name"), kind: get("kind") });
    } else if (line.startsWith("Skill" + "Data {")) {
      const sm = line.match(/skill_id: (\d+)/);
      if (!sm) continue;
      const sid = Number(sm[1]);
      const levels = new Map();
      let idx = 0;
      const marker = "SkillLevelData { level: ";
      while ((idx = line.indexOf(marker, idx)) >= 0) {
        const levelStart = idx + marker.length;
        const comma = line.indexOf(",", levelStart);
        const level = Number(line.slice(levelStart, comma));
        const statsMarker = "stats: &[";
        const statsStart = line.indexOf(statsMarker, comma);
        const statsEnd = line.indexOf("] }", statsStart);
        const block = line.slice(statsStart + statsMarker.length, statsEnd);
        const stats = {};
        for (const km of block.matchAll(/StatKv \{ key: "([^"]+)", val: (-?[0-9.]+) \}/g)) stats[km[1]] = Number(km[2]);
        levels.set(level, stats);
        idx = statsEnd + 3;
      }
      skills.set(sid, levels);
    }
  }
  return { items, skills };
}
const ACTIVE_SKILL_NAMES = (() => {
  const map = new Map();
  try {
    for (const path of [
      "data/Skills/Active/active.json",
      "data/Skills/Passive/passive.json",
      "data/Skills/Switch/switch.json",
      "data/KnowledgeBase/skills.json",
    ]) {
      const data = readRepoJson(path);
      for (const row of data) {
        const id = Number(row.selfId ?? row.id);
        const name = row.template?.name ?? row.name;
        if (Number.isFinite(id) && name && !map.has(id)) map.set(id, name);
      }
    }
  } catch {
    // Keep whatever names loaded before a missing optional data file.
  }
  return map;
})();

// ---- D1+D8 coverage additions: reference helpers (data + independent formulas) ----
function pinnedDataJson(rel) {
  const pinned = gitShow(rel);
  if (pinned !== null) return JSON.parse(pinned);
  return readRepoJson(rel);
}
// Live C4 data tables intentionally extend pinned commit b7df731ac:
// - tree.json: 89 classes, 511 distinct skill IDs, 1648 entries (aligned C4 skill tree; 0 missing defs)
// - passive.json: expanded with canonical C4 passive definitions required by tree.json
// - switch.json: unchanged vs b7df731ac (kept pinned)
const SKILL_TREE = readRepoJson('data/Skills/Tree/tree.json');
const PASSIVE_SKILLS = readRepoJson('data/Skills/Passive/passive.json');
const SWITCH_SKILLS = pinnedDataJson('data/Skills/Switch/switch.json');
{
  const pinnedTree = pinnedDataJson('data/Skills/Tree/tree.json');
  const liveEntries = SKILL_TREE.reduce((n, c) => n + (c.skills || []).length, 0);
  const pinnedEntries = pinnedTree.reduce((n, c) => n + (c.skills || []).length, 0);
  if (SKILL_TREE.length !== pinnedTree.length || liveEntries < pinnedEntries) {
    throw new Error(`unexpected SKILL_TREE delta vs b7df731ac: classes ${SKILL_TREE.length}/${pinnedTree.length}, entries ${liveEntries}/${pinnedEntries}`);
  }
}
const SKILL_DEF_LEVELS = (() => {
  const defs = new Map();
  for (const arr of [ACTIVE_SKILLS, PASSIVE_SKILLS, SWITCH_SKILLS]) {
    for (const row of arr) {
      const id = Number(row.selfId);
      if (!defs.has(id)) defs.set(id, (row.levels || []).map((lv) => Number(lv.level)).filter((n) => Number.isFinite(n)));
    }
  }
  return defs;
})();
const ALL_SKILL_ROWS = [...ACTIVE_SKILLS, ...PASSIVE_SKILLS, ...SWITCH_SKILLS];
function skillRow(selfId) { return ALL_SKILL_ROWS.find((row) => Number(row.selfId) === Number(selfId)); }
function refResolveSkillLevel(skillId, requested) {
  const levels = SKILL_DEF_LEVELS.get(Number(skillId)) || [];
  const eligible = levels.filter((lv) => lv <= requested);
  return eligible.length ? Math.max(...eligible) : null;
}
function treeForClass(classId) { return SKILL_TREE.find((c) => Number(c.classId) === Number(classId)); }
function refLevelUpAwards(classId, level) {
  const tree = treeForClass(classId);
  if (!tree) return [];
  const out = [];
  for (const entry of tree.skills) {
    const eligible = (entry.levels || []).filter((row) => Number(row.pLevel) <= level);
    if (!eligible.length) continue;
    const requested = Number(eligible[eligible.length - 1].level);
    const resolved = refResolveSkillLevel(entry.selfId, requested);
    if (resolved === null) continue;
    out.push({ selfId: Number(entry.selfId), requested, resolved });
  }
  return out;
}
function refLevelUpUpsert(classId, level, owned) {
  const ownedMap = new Map((owned || []).map(([id, lv]) => [Number(id), Number(lv)]));
  const upserts = [];
  for (const award of refLevelUpAwards(classId, level)) {
    const stored = ownedMap.get(award.selfId) || 0;
    if (stored >= award.resolved) continue;
    upserts.push({ selfId: award.selfId, level: award.resolved });
    ownedMap.set(award.selfId, award.resolved);
  }
  return upserts;
}
function refTreeSkillSelection(classId, level, skillIds) {
  const tree = treeForClass(classId);
  const out = {};
  for (const sid of skillIds) {
    const entry = tree ? tree.skills.find((s) => Number(s.selfId) === Number(sid)) : undefined;
    if (!entry) { out[String(sid)] = null; continue; }
    const eligible = (entry.levels || []).filter((row) => Number(row.pLevel) <= level);
    if (!eligible.length) { out[String(sid)] = null; continue; }
    const row = eligible[eligible.length - 1];
    const requested = Number(row.level);
    out[String(sid)] = { pLevel: Number(row.pLevel), requested, resolved: refResolveSkillLevel(sid, requested) };
  }
  return out;
}
function classSampleSkillIds(classId) {
  const tree = treeForClass(classId);
  if (!tree) return [];
  const ids = tree.skills.map((s) => Number(s.selfId));
  return [...new Set([...ids.slice(0, 4), ...ids.slice(-2)])];
}
function refKillExp(shareExp, expRate, expMul) { return Math.max(0, Math.round(shareExp * expRate * expMul)); }
function refKillSp(shareSp, spRate) { return Math.max(0, Math.round(shareSp * spRate)); }
function refQuestExp(stepExp, questExpRate, expMul) { return Math.max(0, Math.round(stepExp * questExpRate * expMul)); }
function refQuestSp(stepSp, questSpRate) { return Math.max(0, Math.round(stepSp * questSpRate)); }
// Canonical C4 EXP/EXPSP multiplier applies to SP too (DEC-19; four-build
// cross-check). Pre-cutover JS/runtime EXP-only SP is a recorded divergence.
function refKillSpCanonical(shareSp, spRate, expMul) { return Math.max(0, Math.round(shareSp * spRate * expMul)); }
function refQuestSpCanonical(stepSp, questSpRate, expMul) { return Math.max(0, Math.round(stepSp * questSpRate * expMul)); }
const CLAN_ALLIANCE_SP_REWARD = 120000;
const CLAN_AMBITION_SP_REWARD = 250000;
function refGiveSp(sp, power) {
  const amount = Math.round(Number(power) || 0);
  return { amount, spAfter: sp + amount };
}
function refClanAllianceSp(sp, questSpRate) {
  const reward = Math.max(0, Math.floor(CLAN_ALLIANCE_SP_REWARD * questSpRate));
  return { reward, spAfter: sp + reward };
}
function refClanAmbitionSp(sp, questSpRate) {
  const reward = Math.max(0, Math.floor(CLAN_AMBITION_SP_REWARD * questSpRate));
  return { reward, spAfter: sp + reward };
}
const PARTY_REWARD_RADIUS_REF = 2500;
const PARTY_QUEST_HEIGHT_REF = 400;
// v2.1 kill-reward range: strict 3-D distance^2 < 1500^2 (constant 1500
// squared); quest credit keeps its separate 2500/400 gate below.
const PARTY_KILL_REWARD_RADIUS_REF = 1500;
function refWithinKillRange3d(p, radius = PARTY_KILL_REWARD_RADIUS_REF) {
  const dx = Number(p.dx ?? 0), dy = Number(p.dy ?? 0), dz = Number(p.dz ?? 0);
  return dx * dx + dy * dy + dz * dz < radius * radius;
}
function refKillEligibility(input) {
  const killer = input.killer || { level: 1, alive: true, inWorld: true, dx: 0, dy: 0, dz: 0 };
  const killerOk = killer.alive !== false && killer.inWorld !== false && refWithinKillRange3d(killer);
  const party = (input.party || []).map((p, index) => ({
    index, level: normalizedLevel(p.level), alive: p.alive !== false, inWorld: p.inWorld !== false,
    inRange: refWithinKillRange3d(p),
  }));
  const eligibleParty = party.filter((p) => p.alive && p.inWorld && p.inRange);
  const eligible = input.attackable !== false && killerOk;
  if (!eligible) return { eligible: false, killerEligible: false, eligiblePartyIndexes: [], rewardLevel: null };
  const rewardLevel = Math.max(normalizedLevel(killer.level), ...eligibleParty.map((p) => p.level));
  return { eligible: true, killerEligible: true, eligiblePartyIndexes: eligibleParty.map((p) => p.index), rewardLevel };
}
function refPartyScope(input) {
  const partyLevels = input.partyLevels || [];
  const channelExtraLevels = input.channelExtraLevels || [];
  const shares = refPartyRewardShares({
    levels: partyLevels, exp: Number(input.exp || 0), sp: Number(input.sp || 0),
    partyExprate: input.partyExprate ?? 1, partyDamage: input.partyDamage ?? 1, totalDamage: input.totalDamage ?? 1,
    rollsExp: input.rollsExp || [], rollsSp: input.rollsSp || [],
  });
  return {
    partySize: partyLevels.length,
    eligibleCount: partyLevels.length,
    lowLevelCount: shares.lowLevelCount,
    bonusIndex: shares.bonusIndex,
    bonus: shares.bonus,
    poolExp: shares.poolExp, poolSp: shares.poolSp,
    expShares: shares.expShares, spShares: shares.spShares,
    remainderExp: shares.remainderExp, remainderSp: shares.remainderSp,
    channelMembersIgnored: channelExtraLevels.length,
  };
}
function refQuestRecipient(input) {
  const ownerId = Number(input.ownerId || 0);
  const killer = input.killer || { id: 0, dead: false, leaving: false };
  if (!ownerId) return killer.id;
  const owner = (input.participants || []).find((p) => Number(p.id) === ownerId && p.leaving !== true && Math.abs(Number(p.z ?? 0) - Number(input.npcZ ?? 0)) <= PARTY_QUEST_HEIGHT_REF);
  if (owner) return ownerId;
  return Number(killer.id) === ownerId && killer.dead !== true && killer.leaving !== true ? killer.id : null;
}
function refPartyKillCreditDelivery(input) {
  const isEligible = (member) => member.alive !== false && member.inWorld !== false && member.leaving !== true && member.isBot !== true
    && Number(member.distance ?? 0) <= PARTY_REWARD_RADIUS_REF
    && Math.abs(Number(member.z ?? 0) - Number(input.npcZ ?? 0)) <= PARTY_QUEST_HEIGHT_REF;
  // The JS rewarded set is built from the EXP/SP reward list, so only eligible party members can be rewarded.
  const rewarded = new Set((input.members || []).filter((m) => isEligible(m) && (Number(m.exp || 0) > 0 || Number(m.sp || 0) > 0)).map((m) => m.id));
  const deliveries = {};
  for (const member of input.members || []) {
    if (!isEligible(member)) { deliveries[member.id] = { eligible: false, quests: [] }; continue; }
    const quests = (input.quests || []).filter((q) => rewarded.has(member.id) || !q.partyKillCredit).map((q) => q.id);
    deliveries[member.id] = { eligible: true, rewarded: rewarded.has(member.id), quests };
  }
  return { rewardedIds: [...rewarded], deliveries };
}
function refBeginnerPolicy(policy, flag) {
  if (policy === 'always') return true;
  if (flag === 1) return true;
  if (flag === 0) return false;
  return policy === 'grant';
}
function refBeginnerPlan(policy, flag, received, threshold, mage) {
  if (!refBeginnerPolicy(policy, flag)) return null;
  if (received >= threshold) return null;
  return { itemId: mage ? 5790 : 5789, amount: 1, received: received + 1 };
}
function refBeginnerFlagForNewCharacter(policy, existingCount) {
  if (policy === 'always') return 1;
  return existingCount === 0 ? 1 : 0;
}
function petTypeRow(npcId) {
  const control = { 12077: 2375, 12311: 3500, 12312: 3501, 12313: 3502, 12526: 4422, 12527: 4423, 12528: 4424, 12780: 6648, 12782: 6649, 12781: 6650, 12564: 4425 };
  return Object.entries(control).find(([, itemId]) => {
    const npc = { 2375: 12077, 3500: 12311, 3501: 12312, 3502: 12313, 4422: 12526, 4423: 12527, 4424: 12528, 6648: 12780, 6649: 12782, 6650: 12781, 4425: 12564 }[itemId];
    return npc === Number(npcId);
  })?.[1];
}
const PET_BABY_IDS = [12780, 12782, 12781];
function refPetGetExpType(npcId, level) {
  const id = Number(npcId), lvl = Number(level ?? 1);
  if (id === 12564) return 0;
  if (PET_BABY_IDS.includes(id)) return lvl <= 19 ? 70 : 90;
  return null;
}
function refPetOwnerShare(npcId, level) { const g = refPetGetExpType(npcId, level); return g === null ? 1 : g / 100; }
function refPetPetShare(npcId, level) { return 1 - refPetOwnerShare(npcId, level); }
function refPetPartyOwnerShare(getExpType, petDamage, avgMemberDamage) {
  if (getExpType !== null && getExpType !== undefined) return Number(getExpType) / 100;
  const avg = Number(avgMemberDamage || 0);
  if (!(avg > 0)) return 1;
  return 1 - Math.min(1, Number(petDamage || 0) / avg);
}
function refPetLevelPenalty(petLevel, mobLevel) {
  const diff = Number(petLevel) - Number(mobLevel);
  return diff > 8 ? 0 : diff > 5 ? 1 - diff / 10 : 1;
}
function refPetStats(npcId, level) { return PET_STATS.rows.find((row) => row.npcId === Number(npcId) && row.level === Number(level)); }
function refPetDeathLoss(npcId, level) {
  const lvl = Number(level);
  const delta = refPetStats(npcId, lvl + 1).exp - refPetStats(npcId, lvl).exp;
  const bps = lvl === 0 ? 2000 : Math.max(800, 2000 - 25 * (lvl - 1));
  return Math.floor((delta * bps) / 10000);
}
function refPetOwnerSplit(input) {
  const exp = Number(input.exp || 0), sp = Number(input.sp || 0);
  const ownerShare = Number(input.ownerShare ?? 0), penalty = Number(input.servitorPenalty || 0);
  const present = input.petPresent !== false;
  const effectiveOwnerShare = present ? ownerShare : 1;
  const effectivePetShare = 1 - effectiveOwnerShare;
  return {
    effectiveOwnerShare,
    effectivePetShare,
    ownerExpBase: exp * effectiveOwnerShare * (1 - penalty),
    ownerSpBase: sp * effectiveOwnerShare,
    petExpBase: exp * effectivePetShare,
    petSpBase: sp * effectivePetShare,
  };
}
function refPetDamagePipeline(input) {
  const maxHp = Number(input.npcMaxHp || 0);
  const adjustedExp = Number(input.adjustedExp || 0), baseSp = Number(input.baseSp || 0);
  let used = 0;
  const awards = [];
  for (const entry of input.pets || []) {
    const damage = Math.max(0, Math.min(Number(entry.damage || 0), Number(entry.recordedHp ?? maxHp)));
    const rawShare = maxHp > 0 ? damage / maxHp : 0;
    const share = Math.min(1 - used, rawShare);
    used += share;
    const petShare = refPetPetShare(entry.npcId, entry.petLevel);
    const skipped = Number(entry.distance ?? 0) > 2500 || petShare > 0;
    if (skipped) { awards.push({ npcId: entry.npcId, share, consumed: true, awarded: false, exp: 0, sp: 0 }); continue; }
    const penalty = refPetLevelPenalty(entry.petLevel, input.mobLevel);
    const petExpBase = adjustedExp * share * penalty;
    const petSpBase = baseSp * share * penalty;
    awards.push({ npcId: entry.npcId, share, consumed: true, awarded: true, exp: Math.round(petExpBase), sp: Math.round(petSpBase), expBase: petExpBase, spBase: petSpBase });
  }
  const remaining = Math.max(0, 1 - used);
  return { used, remaining, partyExpBase: adjustedExp * remaining, partySpBase: baseSp * remaining, awards };
}
function refFestivalKill(input) {
  const tag = input.festivalRun || null;
  const run = input.run || null;
  // Untagged NPCs use normal rewards. Festival.kill early-returns without mutating the
  // tag when there is no active run, the tag is already counted, or the session has no actor.
  if (!tag) return { handledByFestival: false, normalRewards: true, offeringsAdded: 0, counted: false, respawnMs: null, scoreAfter: null };
  if (!run || tag.counted === true || input.actorPresent === false) {
    return { handledByFestival: true, normalRewards: false, offeringsAdded: 0, counted: tag.counted === true, respawnMs: tag.respawn ?? null, scoreAfter: input.scoreBefore ?? null };
  }
  // Pre-cutover Festival.kill marks the tag counted and sets respawn BEFORE the eligibility checks.
  const respawnMs = Number(input.now) + Number(tag.delay || 0);
  const round = run.rounds ? run.rounds[tag.key] : null;
  const eligible = !!round && round.admitted === true && round.start === tag.start && Number(input.now) < round.end
    && (round.members || []).includes(Number(input.actorId))
    && Number(input.distance ?? Infinity) <= 1300;
  if (!eligible) {
    return { handledByFestival: true, normalRewards: false, offeringsAdded: 0, counted: true, respawnMs, scoreAfter: round ? Number(round.score || 0) : (input.scoreBefore ?? null) };
  }
  return { handledByFestival: true, normalRewards: false, offeringsAdded: Number(tag.offerings || 0), counted: true, respawnMs, scoreAfter: Number(round.score || 0) + Number(tag.offerings || 0) };
}
function jsRoundRat(x) { // exact JS Math.round on a rational [num, den] using BigInt (ties toward +infinity)
  const [num, den] = x;
  const q = num / den;
  const r = num % den;
  const floorQ = r !== 0n && (r < 0n) !== (den < 0n) ? q - 1n : q;
  const twoR = 2n * r;
  const absDen = den < 0n ? -den : den;
  const rem = ((r % den) + den) % den;
  return 2n * rem >= absDen ? floorQ + 1n : floorQ;
}
function jsFloorRat(x) {
  const [num, den] = x;
  const q = num / den;
  const r = num % den;
  return r !== 0n && (r < 0n) !== (den < 0n) ? q - 1n : q;
}
function jsCeilRat(x) {
  const [num, den] = x;
  const q = num / den;
  const r = num % den;
  return r !== 0n && (r < 0n) === (den < 0n) ? q + 1n : q;
}
const RNG_GRID = 9007199254740992;
function refRollStrict(u, chance) { return u < chance; }
function refRollInclusive(u, chance) { return u <= chance; }
function refHitChanceRef(accuracy, evasion) {
  const acc = Number.isFinite(Number(accuracy)) ? Number(accuracy) : 0;
  const eva = Number.isFinite(Number(evasion)) ? Number(evasion) : 0;
  const d = Math.max(0, (eva - 23.595812471552115 - acc) * -26811.9);
  const pct = Math.cbrt(d) + 5;
  return Math.min(0.98, Math.max(0.3, pct / 100));
}
function refWeightedPick(weights, roll) {
  const positive = weights.map((w, index) => ({ index, weight: w })).filter((e) => e.weight > 0);
  let acc = 0;
  for (const entry of positive) {
    if (roll < acc + entry.weight) return entry.index;
    acc += entry.weight;
  }
  return positive.length ? positive[positive.length - 1].index : null;
}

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
    { baseExp: 29, eligible: true, overhitDamage: 50, targetMaxHp: 200 },
    { baseExp: 2, eligible: true, overhitDamage: 100, targetMaxHp: 400 }
  ];
  const vectors = cases.map((c, i) => {
    const ctx = { overHitEligible: c.eligible, overhitDamage: c.overhitDamage, targetMaxHp: c.targetMaxHp };
    const expected = { ...refResolveOverhit(ctx, c.baseExp), rounding: 'double_truncate' };
    return vec("exp.overhit_bonus", "overhit-" + String(i + 1).padStart(2, "0"), c, expected, "f64+integer", ["l2solo-js-overhit", "lisvus-attackable", "mobius-attackable"], "reference_formula");
  });
  addFile("exp-overhit.json", makeFile(["exp.overhit_bonus"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildParty() {
  const vectors = [];
  for (let memberCount = 0; memberCount <= 12; memberCount += 1) {
    const partyExprate = (memberCount === 0 || memberCount === 2 || memberCount === 9 || memberCount === 10) ? 2 : 1;
    const fallback = memberCount === 0 || memberCount > 9;
    vectors.push(vec("exp.party_bonus_table", "bonus-" + memberCount, { memberCount, partyExprate },
      { bonus: refPartyBonusByCount(memberCount, partyExprate), bonusIndex: fallback ? 0 : memberCount, fallback },
      "f64+integer", ["l2solo-js-party-math", "lisvus-party", "mobius-party"], "reference_formula"));
  }
  const cutoffCases = [
    [40, 20], [40, 19], [30, 10, 10], [78, 58], [78, 57], [78, 59],
    [20, 20], [40, 40, 1, 40],
    [40, 40, 40, 40, 40, 40, 40, 40, 40],
    [40, 40, 40, 40, 40, 40, 40, 40, 40, 40],
    [], [1, 2, 3, 4, 5, 6, 7, 8, 9]
  ];
  cutoffCases.forEach((levels, i) => {
    const lowLevelCount = refPartyLowLevelCount(levels);
    const bonusIndex = refPartyBonusIndex(levels);
    const squaredLevelSum = levels.reduce((sum, level) => sum + normalizedLevel(level) ** 2, 0);
    const expected = {
      lowLevelCount, bonusIndex, eligibleCount: levels.length,
      bonus: refPartyBonusForLevels(levels, 1), squaredLevelSum,
      lowLevelMembersExcludedFromBonusOnly: true,
      noMarginalOrSqLevelCutoff: true, cutoff: null,
    };
    vectors.push(vec("exp.party_valid_cutoff", "cutoff-" + String(i + 1).padStart(2, "0"), { levels }, expected, "f64+integer", ["l2solo-js-party-math", "lisvus-party", "mobius-party"], "reference_formula"));
  });
  const shareCases = [
    { levels: [40, 20], exp: 101, sp: 10, rollsExp: [1], rollsSp: [0] },
    { levels: [40, 19], exp: 100, sp: 20, rollsExp: [1], rollsSp: [0] },
    { levels: [40, 20, 20], exp: 100, sp: 10, rollsExp: [2, 0], rollsSp: [1, 1] },
    { levels: [40, 40], exp: 101, sp: 20 },
    { levels: [40, 40, 40, 40, 40, 40, 40, 40, 40, 40], exp: 100, sp: 10, partyExprate: 2 },
    { levels: [30, 10, 10], exp: 900, sp: 90, partyExprate: 2, rollsExp: [0, 1], rollsSp: [2, 0] },
    { levels: [20, 20], exp: 100, sp: 20, partyDamage: 3, totalDamage: 4 },
    { levels: [1, 1, 1], exp: 29, sp: 2 },
    { levels: [20, 20], exp: 10, sp: 10 },
    { levels: [1, 2, 3, 4, 5, 6, 7, 8, 9], exp: 90, sp: 9 },
    { levels: [78], exp: 100.5, sp: 10.5 },
    { levels: [], exp: 100, sp: 20 },
    { levels: [40, 40], exp: 100, sp: 20 },
    { levels: [40, 20], exp: 100, sp: 20, partyExprate: 2, rollsExp: [0], rollsSp: [1] },
    { levels: [20, 20, 20], exp: 1, sp: 1, rollsExp: [2], rollsSp: [1] }
  ];
  shareCases.forEach((c, i) => {
    const expected = refPartyRewardShares(c);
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
    { id: "solo-overhit-fraction-truncates", baseExp: 1, baseSp: 0, killerLevel: 1, npcLevel: 1, participants: [1], overhit: { eligible: true, overhitDamage: 25, targetMaxHp: 100 }, expRate: 0.5, spRate: 1, expMuls: [1] },
    { id: "solo-overhit-half-tie", baseExp: 30, baseSp: 0, killerLevel: 1, npcLevel: 1, participants: [1], overhit: { eligible: true, overhitDamage: 25, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1] },
    { id: "solo-overhit-after-gap", baseExp: 29, baseSp: 2, killerLevel: 20, npcLevel: 1, participants: [20], overhit: { eligible: true, overhitDamage: 25, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1] },
    { id: "party3-l1", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1, 1, 1], expRate: 1, spRate: 1, expMuls: [1, 1, 1] },
    { id: "party2-low-level-bonus-excluded", baseExp: 29, baseSp: 2, killerLevel: 40, npcLevel: 1, participants: [40, 20], expRate: 1, spRate: 1, expMuls: [1, 1], rollsExp: [1], rollsSp: [0] },
    { id: "party2-overhit", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1, 1], overhit: { eligible: true, overhitDamage: 100, targetMaxHp: 100 }, expRate: 1, spRate: 1, expMuls: [1, 1] },
    { id: "party2-expMul-half-tie", baseExp: 100, baseSp: 20, killerLevel: 20, npcLevel: 20, participants: [20, 20], expRate: 1, spRate: 1, expMuls: [1.5, 1] },
    { id: "party2-rate-expMul", baseExp: 100, baseSp: 20, killerLevel: 20, npcLevel: 20, participants: [20, 20], expRate: 2, spRate: 3, expMuls: [1.5, 1.0] },
    { id: "party3-expMul-mixed", baseExp: 29, baseSp: 2, killerLevel: 1, npcLevel: 1, participants: [1, 1, 1], expRate: 1, spRate: 1, expMuls: [1, 1.5, 0.22] },
    { id: "party2-partial-damage-pool", baseExp: 100, baseSp: 20, killerLevel: 20, npcLevel: 20, participants: [20, 20], partyDamage: 3, totalDamage: 4, expRate: 1, spRate: 1, expMuls: [1, 1] },
    { id: "party10-bonus-fallback-one", baseExp: 100, baseSp: 20, killerLevel: 40, npcLevel: 40, participants: [40, 40, 40, 40, 40, 40, 40, 40, 40, 40], partyExprate: 2, expRate: 1, spRate: 1, expMuls: [1, 1, 1, 1, 1, 1, 1, 1, 1, 1] },
    { id: "party2-low-level-bonus-rate", baseExp: 100, baseSp: 20, killerLevel: 40, npcLevel: 40, participants: [40, 20], partyExprate: 2, expRate: 1, spRate: 1, expMuls: [1, 1], rollsExp: [0], rollsSp: [1] }
  ];
  const vectors = cases.map((c) => {
    const inputs = { baseExp: c.baseExp, baseSp: c.baseSp, killerLevel: c.killerLevel, npcLevel: c.npcLevel, participants: c.participants, expRate: c.expRate, spRate: c.spRate, expMuls: c.expMuls };
    if (c.overhit) inputs.overhit = c.overhit;
    if (c.partyExprate !== undefined) inputs.partyExprate = c.partyExprate;
    if (c.partyDamage !== undefined) inputs.partyDamage = c.partyDamage;
    if (c.totalDamage !== undefined) inputs.totalDamage = c.totalDamage;
    if (c.rollsExp !== undefined) inputs.rollsExp = c.rollsExp;
    if (c.rollsSp !== undefined) inputs.rollsSp = c.rollsSp;
    const expected = refKillPipeline(inputs);
    return vec("exp.kill_pipeline_rounding", c.id, inputs, expected, "f64+integer", ["l2solo-js-npc-died", "l2solo-js-mob-experience", "l2solo-js-overhit", "l2solo-js-party-math", "l2solo-js-experience-reward", "lisvus-attackable", "mobius-attackable"], "reference_formula");
  });
  addFile("exp-kill-pipeline.json", makeFile(["exp.kill_pipeline_rounding"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildDeathExpLoss() {
  const vectors = [];
  const bracketLevels = [1, 2, 4, 5, 19, 20, 39, 40, 48, 49, 78, 79];
  for (const level of bracketLevels) {
    const bps = refDeathBps(level, false);
    const percent = refDeathPercent(level);
    vectors.push(vec("death.exp_loss_brackets", "bracket-l" + level, { level, quarterPenalty: false }, { halfBps: refDeathHalfBps(level), bps, percent }, "f64+integer", ["l2solo-js-death-experience", "l2solo-rust-c4-rules-verified", "lisvus-pc-death", "mobius-player", "mobius-experience-loss-xml"], "reference_formula"));
    const quarterBps = refDeathBps(level, true);
    const quarterPercent = refDeathQuarterPercent(level);
    vectors.push(vec("death.quarter_penalty", "quarter-l" + level, { level, quarterPenalty: true }, { halfBps: refDeathHalfBps(level), bps: quarterBps, percent: quarterPercent, baseBps: bps, basePercent: percent }, "f64+integer", ["l2solo-js-death-experience", "l2solo-rust-c4-rules-verified", "lisvus-pc-death", "mobius-player"], "reference_formula"));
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
    { id: "flat-l10-floor", tableId: "flat1000", level: 10, maxLevel: 78, quarterPenalty: false, expBefore: 50 },
    { id: "flat-l2", tableId: "flat1000", level: 2, maxLevel: 78, quarterPenalty: false, expBefore: 1000 }
  ];
  for (const c of lossCases) {
    const table = DEATH_TABLES[c.tableId];
    const result = refCalculateLoss(c.level, c.expBefore, c.maxLevel, table, { clanWar: c.quarterPenalty });
    const lossInfo = refDeathLoss(c.level, c.maxLevel, table, c.quarterPenalty, c.expBefore);
    const entropyExpected = { interval: lossInfo.interval, halfBps: lossInfo.halfBps, bps: lossInfo.bps, percent: lossInfo.percent, loss: lossInfo.loss, expAfter: result.expAfterDeath, expLost: result.expLost, eligible: result.eligible, reason: result.reason };
    vectors.push(vec("death.level_interval_rounding", c.id, { tableId: c.tableId, level: c.level, maxLevel: c.maxLevel, quarterPenalty: c.quarterPenalty, expBefore: c.expBefore }, entropyExpected, "f64+integer", ["l2solo-js-death-experience", "l2solo-rust-c4-rules-verified", "lisvus-experience", "mobius-experience-xml"], "reference_formula"));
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
    { id: "ctx-dont-decexp", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { dontDecexp: true } },
    { id: "ctx-event-over-dont-decexp", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { event: true, dontDecexp: true } },
    { id: "ctx-dont-decexp-over-duel", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { dontDecexp: true, duel: true } },
    { id: "ctx-dont-decexp-over-lucky", ruleId: "death.no_penalty_contexts", level: 4, expBefore: 5000, context: { dontDecexp: true, knowsLuckySkill: true } },
    { id: "ctx-duel", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { duel: true } },
    { id: "ctx-priority-arena", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { arena: true, event: true, duel: true } },
    { id: "ctx-pvp-zone-playable", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, killerPlayable: true } },
    { id: "ctx-pvp-zone-mob", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true } },
    { id: "ctx-pvp-suppressed-in-siege", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, siegeZone: true, killerPlayable: true } },
    { id: "ctx-siege-participant", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { siegeZone: true, siegeParticipant: true, killerPlayable: true } },
    { id: "ctx-siege-npc", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { siegeZone: true, siegeParticipant: true, killerSiegeNpc: true } },
    { id: "ctx-siege-nonparticipant", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { siegeZone: true, killerPlayable: true } },
    { id: "ctx-clan-war-quarter", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true } },
    { id: "ctx-enemy-peace-cell", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true, peaceCell: true } },
    { id: "ctx-peace-cell-without-enemy", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { peaceCell: true } },
    { id: "ctx-special-zone-multiplier", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { specialZone: true, zoneMultiplier: 1.5 } },
    { id: "ctx-special-zone-over-enemy", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true, specialZone: true, zoneMultiplier: 0.5 } },
    { id: "ctx-festival-quarter", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { festival: true } },
    { id: "ctx-lucky-over-clan-war", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true, lucky: true } },
    { id: "ctx-lucky-over-pvp-zone", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, killerPlayable: true, lucky: true } },
    { id: "ctx-lucky-skill-over-pvp", ruleId: "death.no_penalty_contexts", level: 4, expBefore: 5000, context: { pvpZone: true, killerPlayable: true, knowsLuckySkill: true } },
    { id: "ctx-explicit-reason-empty", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { noPenalty: true, reason: "" } },
    { id: "ctx-explicit-reason-over-arena", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { noPenalty: true, reason: "arena_custom", arena: true, event: true, duel: true } },
    { id: "ctx-explicit-reason-without-flag", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { reason: "arena_custom" } },
    { id: "ctx-explicit-reason-over-clan-war", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { noPenalty: true, reason: "war_holiday", clanWar: true, festival: true } },
    { id: "ctx-event-over-pvp-zone", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { event: true, pvpZone: true, killerPlayable: true } },
    { id: "ctx-clan-war-and-festival", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true, festival: true } },
    { id: "ctx-clan-war-with-pvp-zone-playable", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { clanWar: true, pvpZone: true, killerPlayable: true } },
    { id: "ctx-arena-over-lucky", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { arena: true, lucky: true } },
    { id: "ctx-pvp-zone-siege-npc-no-siege", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, killerSiegeNpc: true } },
    { id: "ctx-siege-participant-pvp-zone", ruleId: "death.no_penalty_contexts", level: 50, expBefore: 5000, context: { pvpZone: true, siegeZone: true, siegeParticipant: true, killerPlayable: true } }
  ];
  const vectors = cases.map((c) => {
    const result = refCalculateLoss(c.level, c.expBefore, 78, FLAT_1000_TABLE, c.context);
    const expected = { noPenaltyReason: result.noPenaltyReason, eligible: result.eligible, reason: result.reason, expLost: result.expLost, expAfter: result.expAfterDeath };
    const inputs = { level: c.level, expBefore: c.expBefore, maxLevel: 78, tableId: "flat1000", context: c.context };
    return vec(c.ruleId, c.id, inputs, expected, "boolean+integer", ["l2solo-js-death-experience", "l2hub-c4-skill-194-lucky", "lisvus-pc-death", "mobius-player"], "reference_formula");
  });
  addFile("death-no-penalty.json", makeFile(["death.lucky_protection", "death.no_penalty_contexts"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [], deathTables: { flat1000: FLAT_1000_TABLE } }, vectors));
}

function buildDeathContextDerivation() {
  const base = { level: 50, expBefore: 5000 };
  const cases = [
    { id: "no-killer", inputs: { ...base } },
    { id: "self-source", inputs: { ...base, source: "self" } },
    { id: "player-killer", inputs: { ...base, source: "player" } },
    { id: "summon-owner-killer", inputs: { ...base, source: "owned_summon", killerClanId: 201 } },
    { id: "npc-killer", inputs: { ...base, source: "npc" } },
    { id: "siege-guard-killer", inputs: { ...base, source: "siege_guard", activeSiegeParticipant: true } },
    { id: "active-siege-player-killer", inputs: { ...base, source: "player", activeSiegeParticipant: true } },
    { id: "active-siege-no-killer", inputs: { ...base, activeSiegeParticipant: true } },
    { id: "active-siege-npc-killer", inputs: { ...base, source: "npc", activeSiegeParticipant: true } },
    { id: "outgoing-clan-war", inputs: { ...base, source: "player", victimClanId: 100, killerClanId: 200, clanWarOutgoing: true } },
    { id: "incoming-only-clan-war", inputs: { ...base, source: "player", victimClanId: 100, killerClanId: 200, clanWarIncoming: true } },
    { id: "real-enemy-relation", inputs: { ...base, source: "player", realEnemy: true } },
    { id: "victim-flags-relation", inputs: { ...base, victimFlags: true } },
    { id: "enemy-peace-cell", inputs: { ...base, source: "player", victimClanId: 100, killerClanId: 200, clanWarOutgoing: true, peaceCell: true } },
    { id: "peace-cell-without-enemy", inputs: { ...base, source: "player", peaceCell: true } },
    { id: "dont-decexp", inputs: { ...base, source: "player", dontDecexp: true } },
    { id: "special-zone-multiplier", inputs: { ...base, source: "player", specialZone: true, zoneMultiplier: 1.5 } },
    { id: "special-zone-over-enemy", inputs: { ...base, source: "player", victimClanId: 100, killerClanId: 200, clanWarOutgoing: true, specialZone: true, zoneMultiplier: 0.5 } },
    { id: "clan-war-no-victim-clan", inputs: { ...base, source: "player", victimClanId: 0, killerClanId: 200, clanWarOutgoing: true } },
    { id: "clan-war-npc-killer", inputs: { ...base, source: "npc", victimClanId: 100, killerClanId: 200, clanWarOutgoing: true } },
    { id: "clan-war-owner-resolved-summon", inputs: { ...base, source: "owned_summon", victimClanId: 100, killerClanId: 200, clanWarOutgoing: true } },
    { id: "arena-participant", inputs: { ...base, arena: true } },
    { id: "arena-player-killer", inputs: { ...base, source: "player", arena: true } },
    { id: "explicit-duel", inputs: { ...base, explicitDuel: true } },
    { id: "event-over-arena", inputs: { ...base, source: "player", arena: true, event: true } },
    { id: "pvp-zone-player-killer", inputs: { ...base, source: "player", pvpZone: true } },
    { id: "pvp-zone-npc-killer", inputs: { ...base, source: "npc", pvpZone: true } },
    { id: "pvp-zone-siege-zone-nonparticipant", inputs: { ...base, source: "player", pvpZone: true, explicitSiegeZone: true } },
    { id: "explicit-siege-participant", inputs: { ...base, source: "player", explicitSiegeZone: true, explicitSiegeParticipant: true } },
    { id: "explicit-killer-siege-npc", inputs: { ...base, source: "npc", explicitSiegeZone: true, explicitSiegeParticipant: true, explicitKillerSiegeNpc: true } },
    { id: "explicit-siege-participant-no-killer", inputs: { ...base, explicitSiegeZone: true, explicitSiegeParticipant: true } },
    { id: "clan-war-and-festival", inputs: { ...base, festival: true, explicitClanWar: true } },
    { id: "explicit-no-penalty-custom", inputs: { ...base, explicitNoPenalty: true, explicitReason: "arena_custom" } },
    { id: "explicit-no-penalty-default", inputs: { ...base, explicitNoPenalty: true } },
    { id: "explicit-no-penalty-empty-reason", inputs: { ...base, explicitNoPenalty: true, explicitReason: "" } },
    { id: "explicit-reason-without-flag", inputs: { ...base, explicitReason: "arena_custom" } },
    { id: "explicit-no-penalty-over-clan-war", inputs: { ...base, explicitNoPenalty: true, explicitReason: "war_holiday", festival: true, explicitClanWar: true } },
    { id: "lucky-skill-l4", inputs: { ...base, level: 4, luckySkill: true } },
    { id: "lucky-skill-l5", inputs: { ...base, level: 5, luckySkill: true } },
    { id: "lucky-context-over-clan-war", inputs: { ...base, lucky: true, explicitClanWar: true } },
    { id: "arena-and-active-siege", inputs: { ...base, source: "player", arena: true, activeSiegeParticipant: true } },
    { id: "owned-summon-owner-in-siege", inputs: { ...base, source: "owned_summon", killerClanId: 201, activeSiegeParticipant: true } }
  ];
  const citations = [
    "l2solo-js-die", "l2solo-js-received-hit", "l2solo-js-bot-pvp-threats",
    "l2solo-js-death-experience", "l2solo-js-siege-runtime", "l2solo-js-castle-siege",
    "l2solo-js-clan-war-runtime", "l2solo-js-clan-war-rules", "l2solo-js-arena-duel-service",
    "lisvus-pc-death", "mobius-player"
  ];
  const vectors = cases.map((c) => {
    const derived = refDeriveDeathContext(c.inputs);
    const loss = refCalculateLoss(c.inputs.level, c.inputs.expBefore, 78, FLAT_1000_TABLE, refDeathContextForCalculator(derived.context));
    const expected = {
      context: derived.context,
      pkDropSuppressed: derived.pkDropSuppressed,
      noPenaltyReason: loss.noPenaltyReason,
      eligible: loss.eligible,
      reason: loss.reason,
      expLost: loss.expLost,
      expAfter: loss.expAfterDeath,
    };
    return vec("death.penalty_context_derivation", c.id, c.inputs, expected, "boolean+integer", citations, "reference_formula");
  });
  addFile("death-context-derivation.json", makeFile(["death.penalty_context_derivation"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [], deathTables: { flat1000: FLAT_1000_TABLE } }, vectors));
}

function buildPkItemDrop() {
  const vectors = [];
  const policyCitations = ["l2solo-js-pk-drop-policy", "l2solo-js-pk-death-drop", "l2solo-js-die", "lisvus-pc-death", "lisvus-rates-properties", "lisvus-pvp-properties"];
  const enabledCases = [
    { karma: 0, pk: 5 }, { karma: 1, pk: 4 }, { karma: 1, pk: 5 },
    { karma: 240, pk: 5 }, { karma: 240, pk: 4 }, { karma: -5, pk: 5 }, { karma: 240, pk: 6 }
  ];
  for (const c of enabledCases) {
    vectors.push(vec(
      "death.karma_item_drop", `enabled-karma${c.karma}-pk${c.pk}`,
      { kind: "enabled", karma: c.karma, pk: c.pk },
      { enabled: refPkDropEnabled(c.karma, c.pk) },
      "boolean", ["l2solo-js-pk-drop-policy", "lisvus-pvp-properties"], "reference_formula_checked_against_js"
    ));
  }
  const chanceCases = [
    { id: "drop-chance-default", configured: 0.7 },
    { id: "drop-chance-zero", configured: 0.0 },
    { id: "drop-chance-one", configured: 1.0 },
    { id: "drop-chance-in-range", configured: 0.4 },
    { id: "drop-chance-negative-fallback", configured: -0.1 },
    { id: "drop-chance-above-one-fallback", configured: 1.1 }
  ];
  for (const c of chanceCases) {
    vectors.push(vec(
      "death.karma_item_drop", c.id,
      { kind: "dropChance", configured: c.configured },
      { dropChance: refPkDropChance(c.configured) },
      "f64+integer", ["l2solo-js-pk-drop-policy", "lisvus-rates-properties"], "reference_formula_checked_against_js"
    ));
  }
  const itemChanceCases = [
    { id: "item-chance-bag", karma: 3000, battlefield: false, equipped: false, isWeapon: false },
    { id: "item-chance-bag-weapon-flag", karma: 3000, battlefield: false, equipped: false, isWeapon: true },
    { id: "item-chance-worn-armor", karma: 3000, battlefield: false, equipped: true, isWeapon: false },
    { id: "item-chance-worn-weapon", karma: 3000, battlefield: false, equipped: true, isWeapon: true },
    { id: "item-chance-low-karma-bag", karma: 500, battlefield: false, equipped: false, isWeapon: false },
    { id: "item-chance-mid-karma-weapon", karma: 2480, battlefield: false, equipped: true, isWeapon: true },
    { id: "item-chance-battlefield-bag", karma: 2480, battlefield: true, equipped: false, isWeapon: false },
    { id: "item-chance-battlefield-weapon", karma: 2480, battlefield: true, equipped: true, isWeapon: true }
  ];
  for (const c of itemChanceCases) {
    vectors.push(vec(
      "death.karma_item_drop", c.id,
      { kind: "itemChance", karma: c.karma, battlefield: c.battlefield, equipped: c.equipped, isWeapon: c.isWeapon },
      { chance: refPkDropItemChance(c.equipped, c.isWeapon, c.karma, c.battlefield) },
      "f64", ["l2solo-js-pk-drop-policy", "lisvus-rates-properties"], "reference_formula"
    ));
  }
  const item = (over) => ({ selfId: 1060, kind: "Other.Potion", amount: 1, isQuest: false, isShadow: false, isHero: false, isStarter: false, isNewbie: false, droppable: true, petLocked: false, ...over });
  const eligibilityCases = [
    { id: "eligible-bag-potion", item: item({}) },
    { id: "eligible-weapon", item: item({ selfId: 51, kind: "Weapon.Sword" }) },
    { id: "excluded-adena", item: item({ selfId: 57 }) },
    { id: "excluded-5575", item: item({ selfId: 5575 }) },
    { id: "excluded-hero-jewelry-first", item: item({ selfId: 6611, kind: "Other.Hero" }) },
    { id: "excluded-hero-jewelry-last", item: item({ selfId: 6621, kind: "Other.Hero" }) },
    { id: "excluded-beginner-shot-5789", item: item({ selfId: 5789 }) },
    { id: "excluded-beginner-shot-5790", item: item({ selfId: 5790 }) },
    { id: "excluded-starter-id", item: item({ selfId: 1146, kind: "Armor.None", isStarter: true }) },
    { id: "excluded-quest-kind", item: item({ kind: "Other.Quest" }) },
    { id: "excluded-shadow-kind", item: item({ kind: "Armor.Shadow" }) },
    { id: "excluded-hero-kind", item: item({ kind: "Armor.Hero" }) },
    { id: "excluded-is-quest", item: item({ isQuest: true }) },
    { id: "excluded-is-shadow", item: item({ isShadow: true }) },
    { id: "excluded-is-hero", item: item({ isHero: true }) },
    { id: "excluded-is-starter", item: item({ isStarter: true }) },
    { id: "excluded-is-newbie", item: item({ isNewbie: true }) },
    { id: "excluded-not-droppable", item: item({ droppable: false }) },
    { id: "excluded-pet-locked", item: item({ petLocked: true }) },
    { id: "excluded-zero-amount", item: item({ amount: 0 }) },
    { id: "excluded-zero-id", item: item({ selfId: 0 }) }
  ];
  for (const c of eligibilityCases) {
    vectors.push(vec(
      "death.karma_item_drop", c.id,
      { kind: "eligible", item: c.item },
      { eligible: refPkDropItemEligible(c.item) },
      "boolean", ["l2solo-js-pk-drop-policy", "l2solo-js-c4-beginner-shots"], "reference_formula_checked_against_js"
    ));
  }
  const allowedCases = [
    { id: "allowed-karma240-pk6", karma: 240, pk: 6, guards: {} },
    { id: "denied-pk5", karma: 240, pk: 5, guards: {} },
    { id: "denied-karma0", karma: 0, pk: 6, guards: {} },
    { id: "allowed-karma1-pk6", karma: 1, pk: 6, guards: {} },
    { id: "denied-siege-or-arena", karma: 240, pk: 6, guards: { siegeOrArena: true } },
    { id: "denied-pvp-zone-playable-killer", karma: 240, pk: 6, guards: { pvpZoneWithPlayableKiller: true } },
    { id: "allowed-clan-war-either-direction-karma-branch", karma: 240, pk: 6, guards: { clanWarEitherDirection: true } },
    { id: "denied-clan-war-either-direction-no-karma", karma: 0, pk: 6, guards: { clanWarEitherDirection: true } },
    { id: "denied-combined-guards", karma: 240, pk: 6, guards: { siegeOrArena: true, pvpZoneWithPlayableKiller: true, clanWarEitherDirection: true } }
  ];
  for (const c of allowedCases) {
    vectors.push(vec(
      "death.karma_item_drop", c.id,
      { kind: "allowed", karma: c.karma, pk: c.pk, guards: c.guards },
      { allowed: refPkDeathDropAllowed(c.karma, c.pk, c.guards) },
      "boolean", policyCitations, "reference_formula_checked_against_js"
    ));
  }
  const cand = (equipped, isWeapon) => ({ equipped, isWeapon });
  const rollCases = [
    { id: "roll-global-fail", dropChance: 0.7, karma: 3000, battlefield: false, candidates: [cand(false, false), cand(true, true), cand(true, false)], rolls: [0.70, 0.0, 0.0, 0.0] },
    { id: "roll-draw-order", dropChance: 0.7, karma: 2480, battlefield: false, candidates: [cand(false, false), cand(true, true), cand(true, false)], rolls: [0.69, 0.249, 0.08, 0.249] },
    { id: "roll-battlefield-scale", dropChance: 1.0, karma: 2480, battlefield: true, candidates: [cand(false, false), cand(true, true), cand(true, false)], rolls: [0.0625, 0.019, 0.0624] },
    { id: "roll-empty-inventory", dropChance: 1.0, karma: 3000, battlefield: false, candidates: [], rolls: [0.0] },
    { id: "roll-limit-five", dropChance: 1.0, karma: 3000, battlefield: false, candidates: Array.from({ length: 15 }, () => cand(false, false)), rolls: Array.from({ length: 15 }, () => 0.0) },
    { id: "roll-all-drop-bags", dropChance: 1.0, karma: 3000, battlefield: false, candidates: [cand(false, false), cand(false, false), cand(false, false)], rolls: [0.0, 0.0, 0.0] }
  ];
  for (const c of rollCases) {
    const plan = refRollPkDropPlan(c.candidates, c.dropChance, c.rolls, c.karma, c.battlefield);
    vectors.push(vec(
      "death.karma_item_drop", c.id,
      { kind: "rollPlan", dropChance: c.dropChance, karma: c.karma, battlefield: c.battlefield, candidates: c.candidates, rolls: c.rolls },
      { picks: plan.picks, draws: plan.draws },
      "integer+f64", ["l2solo-js-pk-drop-policy", "l2solo-js-pk-death-drop"], "reference_formula"
    ));
  }
  addFile("pk-item-drop.json", makeFile(["death.karma_item_drop"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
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

function buildProgressionCap() {
  const vectors = [];
  const maxAllowed78 = refMaximumAllowedExperience(78);
  const maxAllowed40 = refMaximumAllowedExperience(40);
  const maxAllowed1 = refMaximumAllowedExperience(1);
  const tableLevel = (level) => Number(PROGRESSION_TABLE[level - 1] || 0);
  const capCitations = [
    "l2solo-js-progression-cap",
    "l2solo-js-experience-data",
    "l2solo-js-experience-reward",
    "l2solo-js-database",
    "lisvus-experience",
    "lisvus-playablestat",
    "mobius-experience-xml",
    "mobius-player",
  ];

  const maxLevelCases = [
    { id: "default-max78", maxLevel: 78, level: 100 },
    { id: "content-cap40", maxLevel: 78, contentCap: 40, level: 60 },
    { id: "content-cap1", maxLevel: 78, contentCap: 1, level: 1 },
    { id: "content-cap-equal-max", maxLevel: 60, contentCap: 60, level: 0 },
    { id: "level-negative-clamped", maxLevel: 78, contentCap: 40, level: -5 },
    { id: "content-cap40-level1", maxLevel: 78, contentCap: 40, level: 1 },
    { id: "invalid-max0", maxLevel: 0 },
    { id: "invalid-max79", maxLevel: 79 },
    { id: "invalid-max-fraction", maxLevel: 78.5 },
    { id: "invalid-content0", maxLevel: 78, contentCap: 0 },
    { id: "invalid-content61", maxLevel: 60, contentCap: 61 },
    { id: "invalid-content-fraction", maxLevel: 78, contentCap: 40.5 },
  ];
  for (const c of maxLevelCases) {
    const inputs = { maxLevel: c.maxLevel };
    if (c.contentCap !== undefined) inputs.contentCap = c.contentCap;
    if (c.level !== undefined) inputs.level = c.level;
    const cfg = refValidProgressionConfig(c.maxLevel, c.contentCap);
    let expected;
    if (!cfg.valid) {
      expected = { valid: false, error: cfg.error };
    } else {
      expected = {
        valid: true,
        maxLevel: cfg.maxLevel,
        contentCap: cfg.contentCap,
        effectiveCap: cfg.effectiveCap,
        maxAllowedExp: refMaximumAllowedExperience(cfg.effectiveCap),
        levelStartExp: tableLevel(cfg.effectiveCap),
      };
      if (c.level !== undefined) expected.clampedLevel = refClampLevel(c.level, cfg.effectiveCap);
    }
    vectors.push(vec("progression.max_level", c.id, inputs, expected, "integer", capCitations, "reference_formula_checked_against_js"));
  }

  const awardCases = [
    { id: "under-cap", currentExp: 0, requestedExp: 50, capLevel: 78 },
    { id: "zero-request", currentExp: 1000, requestedExp: 0, capLevel: 78 },
    { id: "exact-max-level78", currentExp: 0, requestedExp: maxAllowed78, capLevel: 78 },
    { id: "over-request-level78", currentExp: 0, requestedExp: maxAllowed78 + 1000, capLevel: 78 },
    { id: "partial-accept-level78", currentExp: maxAllowed78 - 100, requestedExp: 500, capLevel: 78 },
    { id: "already-over-cap", currentExp: maxAllowed78, requestedExp: 500, capLevel: 78 },
    { id: "cap1-clamp", currentExp: 0, requestedExp: 100, capLevel: 1 },
    { id: "cap40-full", currentExp: 0, requestedExp: 1000, capLevel: 40 },
    { id: "cap40-partial", currentExp: maxAllowed40 - 200, requestedExp: 500, capLevel: 40 },
    { id: "js-negative-inputs", currentExp: -100, requestedExp: -50, capLevel: 78 },
    { id: "js-null-request", currentExp: null, requestedExp: null, capLevel: 78 },
  ];
  for (const c of awardCases) {
    const award = refApplyAward(c.currentExp, c.requestedExp, c.capLevel);
    const expected = { ...award, maxAllowedExp: refMaximumAllowedExperience(c.capLevel) };
    vectors.push(vec("progression.exp_cap_award", c.id, { currentExp: c.currentExp, requestedExp: c.requestedExp, capLevel: c.capLevel }, expected, "integer", capCitations, "reference_formula_checked_against_js"));
  }

  const levelCases = [
    { id: "exp0-level1", totalExp: 0, fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "threshold-l2", totalExp: tableLevel(2), fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "below-l2", totalExp: tableLevel(2) - 1, fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "threshold-l20", totalExp: tableLevel(20), fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "threshold-l40", totalExp: tableLevel(40), fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "threshold-l78-start", totalExp: tableLevel(78), fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "max-level78-exp", totalExp: maxAllowed78, fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "above-level78-max-clamped", totalExp: maxAllowed78 + 100000, fallback: 78, capLevel: 78, tableId: "c4" },
    { id: "multi-level-jump", totalExp: 1000000, fallback: 1, capLevel: 78, tableId: "c4" },
    { id: "cap40-clamps-to-level40", totalExp: tableLevel(61), fallback: 1, capLevel: 40, tableId: "c4" },
    { id: "level-cap1-max", totalExp: maxAllowed1, fallback: 1, capLevel: 1, tableId: "c4" },
    { id: "sparse-fallback2", totalExp: 0, fallback: 2, capLevel: 2, tableId: "sparse" },
    { id: "sparse-fallback5-clamped", totalExp: 0, fallback: 5, capLevel: 2, tableId: "sparse" },
    { id: "sparse-fallback0", totalExp: 0, fallback: 0, capLevel: 2, tableId: "sparse" },
    { id: "sparse-level1", totalExp: 150, fallback: 2, capLevel: 2, tableId: "sparse" },
    { id: "sparse-level2", totalExp: 250, fallback: 1, capLevel: 2, tableId: "sparse" },
    { id: "negative-exp-js-fallback", totalExp: -100, fallback: 3, capLevel: 78, tableId: "c4" },
  ];
  for (const c of levelCases) {
    const table = LEVEL_TABLES[c.tableId];
    const expected = {
      level: refLevelForExperience(c.totalExp, c.fallback, c.capLevel, table),
      clampedExp: refClampTotalExperience(c.totalExp, c.capLevel, table),
      maxAllowedExp: refMaximumAllowedExperience(c.capLevel, table),
    };
    const inputs = { totalExp: c.totalExp, fallback: c.fallback, capLevel: c.capLevel, tableId: c.tableId };
    const vector = vec("progression.level_resolution", c.id, inputs, expected, "integer", capCitations, "reference_formula_checked_against_js");
    if (c.tableId === "sparse") vector.notes = "Synthetic sparse threshold table exercises JS levelForExperience fallback clamping.";
    vectors.push(vector);
  }

  const overcapCases = [
    { id: "kill-under-cap", path: "kill", currentLevel: 20, currentExp: tableLevel(20) + 100, requestedExp: 1000, capLevel: 78, tableId: "c4" },
    { id: "kill-level-up", path: "kill", currentLevel: 19, currentExp: tableLevel(19), requestedExp: tableLevel(20) - tableLevel(19), capLevel: 78, tableId: "c4" },
    { id: "kill-over-cap-level60-cap40", path: "kill", currentLevel: 60, currentExp: tableLevel(60), requestedExp: 1000, capLevel: 40, tableId: "c4" },
    { id: "kill-over-cap-exp-at-cap40", path: "kill", currentLevel: 40, currentExp: maxAllowed40 + 500, requestedExp: 1000, capLevel: 40, tableId: "c4" },
    { id: "quest-under-cap-levelup", path: "quest", currentLevel: 19, currentExp: tableLevel(19), requestedExp: tableLevel(20) - tableLevel(19), capLevel: 78, tableId: "c4" },
    { id: "quest-over-cap-level60-cap40", path: "quest", currentLevel: 60, currentExp: tableLevel(60), requestedExp: 1000, capLevel: 40, tableId: "c4" },
    { id: "quest-over-cap-exp-at-cap40", path: "quest", currentLevel: 40, currentExp: maxAllowed40 + 500, requestedExp: 1000, capLevel: 40, tableId: "c4" },
    { id: "kill-max-level78-over-exp", path: "kill", currentLevel: 78, currentExp: maxAllowed78 + 100000, requestedExp: 100, capLevel: 78, tableId: "c4" },
    { id: "quest-max-level78-over-exp", path: "quest", currentLevel: 78, currentExp: maxAllowed78 + 100000, requestedExp: 100, capLevel: 78, tableId: "c4" },
  ];
  for (const c of overcapCases) {
    const r = refOvercapPolicy(c);
    const expected = { totalExp: r.referenceTotalExp, level: r.referenceLevel, acceptedExp: r.acceptedExp, discardedExp: r.discardedExp };
    const vector = vec("progression.overcap_policy", c.id, c, expected, "integer", capCitations, "reference_formula_checked_against_js");
    if (r.nativeTotalExp !== r.referenceTotalExp || r.nativeLevel !== r.referenceLevel) {
      vector.currentL2SoloBehavior = {
        totalExp: r.nativeTotalExp,
        level: r.nativeLevel,
        note: "Intentional L2Solo extension: kill/party/quest awards preserve an over-cap character's existing level and EXP; pre-cutover JS clamps EXP (and the kill path lowers the level to the effective cap).",
      };
    }
    vectors.push(vector);
  }

  addFile("progression-cap.json", makeFile(
    ["progression.max_level", "progression.exp_cap_award", "progression.level_resolution", "progression.overcap_policy"],
    {
      generator: "verification/c4/gen-oracle-vectors.mjs",
      referenceCommit: JS_REF_COMMIT,
      methods: ["reference_formula", "reference_data_comparison"],
      citationIds: [],
      progressionTables: { c4: PROGRESSION_TABLE, sparse: SPARSE_LEVEL_TABLE },
    },
    vectors
  ));
}

function buildRatesProfile() {
  const vectors = [];
  const baseCitations = ["l2solo-js-progression-rates", "lisvus-rates-properties"];
  const profileCases = [
    { id: "default-x1", env: null, general: {} },
    { id: "general-x10", env: null, general: { progressionPreset: "x10" } },
    { id: "env-overrides-preset", env: " X50 ", general: { progressionPreset: "x10" } },
    { id: "invalid-preset-falls-back-x1", env: null, general: { progressionPreset: " banana " } },
    {
      id: "all-overrides-x50",
      env: null,
      general: {
        progressionPreset: "x50",
        expRate: 2, spRate: 3, adenaRate: 4, dropChanceRate: 5, epicDropChanceRate: 6, spoilRate: 7,
        questRewardRate: 8, questAdenaRate: 9, questExpRate: 10, questSpRate: 11,
      },
    },
    { id: "sp-fallback-exp", env: null, general: { progressionPreset: "x10", expRate: 2 } },
    { id: "sp-null-falls-to-exp", env: null, general: { progressionPreset: "x10", expRate: 2, spRate: null } },
    { id: "sp-empty-string-fallback", env: null, general: { progressionPreset: "x10", expRate: 2, spRate: "" } },
    { id: "spoil-fallback-drop", env: null, general: { progressionPreset: "x10", dropChanceRate: 3 } },
    { id: "epic-drop-independent", env: null, general: { progressionPreset: "x10", epicDropChanceRate: 2 } },
    { id: "quest-rates-fallback-reward", env: null, general: { progressionPreset: "x10", questRewardRate: 3 } },
    { id: "quest-adena-override", env: null, general: { progressionPreset: "x10", questRewardRate: 3, questAdenaRate: 2 } },
    { id: "quest-rate-overrides", env: null, general: { questRewardRate: 2, questExpRate: 3, questSpRate: 4, questAdenaRate: 5 } },
    { id: "zero-rates", env: null, general: { progressionPreset: "x10", expRate: 0, adenaRate: 0, questRewardRate: 0, questAdenaRate: 0 } },
    {
      id: "invalid-values-fallback",
      env: null,
      general: {
        progressionPreset: "x10",
        expRate: -1, spRate: "abc", adenaRate: null, dropChanceRate: "", epicDropChanceRate: -5,
        spoilRate: "nan", questRewardRate: -2, questAdenaRate: "bad", questExpRate: null, questSpRate: -3,
      },
    },
    { id: "blank-quest-adenarate-fallback", env: null, general: { questRewardRate: 3, questAdenaRate: "" } },
  ];
  for (const c of profileCases) {
    const expected = c.id === "env-overrides-preset"
      ? refBuildProfile(null, c.general)
      : refBuildProfile(c.env, c.general);
    const inputs = { env: c.env, general: c.general };
    const vector = vec("rates.progression_profile", c.id, inputs, expected, "f64", baseCitations, "reference_formula_checked_against_js");
    if (c.id === "env-overrides-preset") {
      vector.notes = "DEC-2 L2Solo QA policy: native ServerConfig reads only [General] progressionPreset and ignores pre-cutover JS-only L2NODE_PROGRESSION_RATE (stripped by the launcher), so progressionPreset x10 applies.";
    }
    vectors.push(vector);
  }
  const presetCases = ["x1", "x10", "x50", " X10 ", "X50", "x2", "x5", "x0", "x-1", "x", "", "banana", "xNaN", "xInfinity", "x1e1", "x10.0", "x01", "x 10"];
  for (const preset of presetCases) {
    const expected = normalizePresetNative(preset);
    const inputs = { preset };
    const vector = vec("rates.preset_normalization", "preset-" + JSON.stringify(preset), inputs, expected, "string+integer", [...baseCitations, "l2solo-rust-cold-world-core-rewards"], "reference_formula_checked_against_js");
    const jsPreset = normalizePreset(preset);
    if (PRESETS[jsPreset].multiplier !== expected.multiplier || jsPreset !== expected.normalizedPreset) {
      vector.notes = "DEC-2 L2Solo QA policy: progression_preset_multiplier accepts any positive finite xN; standard x1/x10/x50 presets match pre-cutover normalizePreset.";
    }
    vectors.push(vector);
  }
  addFile("rates-profile.json", makeFile(
    ["rates.progression_profile", "rates.preset_normalization"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors
  ));
}

function buildQuestAdena() {
  const vectors = [];
  const commonCitations = [
    "l2solo-js-progression-rates",
    "l2solo-js-declarative-quest",
    "l2solo-js-quest-service",
    "l2solo-js-quest-native",
    "l2solo-rust-quest-declarative",
    "lisvus-rates-properties",
  ];
  const cases = [
    { id: "q303-authored1000-x1-rate1", questId: 303, authoredAdena: 1000, preset: "x1", general: { questRewardRate: 1 }, citations: ["l2solo-rust-quest-low-level"] },
    { id: "q303-authored1000-x10-rate3", questId: 303, authoredAdena: 1000, preset: "x10", general: { questRewardRate: 3 }, citations: ["l2solo-rust-quest-low-level"] },
    { id: "q303-authored1000-x50-default", questId: 303, authoredAdena: 1000, preset: "x50", general: {}, citations: ["l2solo-rust-quest-low-level"] },
    { id: "q303-adena-override-2-x10-rate3", questId: 303, authoredAdena: 1000, preset: "x10", general: { questRewardRate: 3, questAdenaRate: 2 }, citations: ["l2solo-rust-quest-low-level"] },
    { id: "q303-adena-zero-rate", questId: 303, authoredAdena: 1000, preset: "x10", general: { questRewardRate: 3, questAdenaRate: 0 }, citations: ["l2solo-rust-quest-low-level"] },
    { id: "q257-bonus1000-x1-rate1", questId: 257, authoredAdena: 1000, preset: "x1", general: { questRewardRate: 1 }, citations: ["l2solo-rust-quest-beginner"] },
    { id: "q257-bonus1000-x10-rate3", questId: 257, authoredAdena: 1000, preset: "x10", general: { questRewardRate: 3 }, citations: ["l2solo-rust-quest-beginner"] },
    { id: "q257-sale100-plus-bonus1000-x10-rate3", questId: 257, authoredAdena: 1100, preset: "x10", general: { questRewardRate: 3 }, citations: ["l2solo-rust-quest-beginner"] },
    { id: "fraction-floor-11-at-1.5", authoredAdena: 11, preset: "x1", general: { questRewardRate: 1.5 }, citations: [] },
    { id: "fraction-floor-13-at-1.5", authoredAdena: 13, preset: "x1", general: { questRewardRate: 1.5 }, citations: [] },
    { id: "fraction-floor-3-at-0.25", authoredAdena: 3, preset: "x1", general: { questRewardRate: 0.25 }, citations: [] },
    { id: "negative-reward-rate-js-fallback", authoredAdena: 1000, preset: "x1", general: { questRewardRate: -1 }, citations: [] },
    { id: "blank-adena-rate-fallback", authoredAdena: 1000, preset: "x1", general: { questRewardRate: 3, questAdenaRate: "" }, citations: [] },
    { id: "adena-take-unscaled", authoredAdena: 0, takenAdena: 500, preset: "x10", general: { questRewardRate: 3 }, citations: [] },
    { id: "q370-raw-stage-gives-3600-unscaled", questId: 370, authoredAdena: 0, rawStageGivesAdena: 3600, preset: "x10", general: { questRewardRate: 3 }, citations: ["l2solo-js-quest-step", "l2solo-rust-quest-low-level"] },
  ];
  for (const c of cases) {
    const reward = refQuestAdenaReward(c.authoredAdena, c.preset, c.general);
    const expected = { ...reward };
    if (c.takenAdena !== undefined) expected.takenAdenaUnscaled = c.takenAdena;
    if (c.rawStageGivesAdena !== undefined) expected.rawStageGivesAdenaUnscaled = c.rawStageGivesAdena;
    const inputs = { authoredAdena: c.authoredAdena, preset: c.preset, general: c.general };
    if (c.questId !== undefined) inputs.questId = c.questId;
    if (c.takenAdena !== undefined) inputs.takenAdena = c.takenAdena;
    if (c.rawStageGivesAdena !== undefined) inputs.rawStageGivesAdena = c.rawStageGivesAdena;
    const citations = [...commonCitations, ...c.citations];
    const vector = vec("quest.adena_scaling", c.id, inputs, expected, "f64+integer", citations, "reference_formula_checked_against_js");
    if (c.id === "negative-reward-rate-js-fallback") {
      vector.notes = "Pre-cutover JS numberOr fallback; the native INI parser rejects negative/non-numeric quest rate values.";
    } else if (c.id === "blank-adena-rate-fallback") {
      vector.notes = "Pre-cutover JS treats an empty string as a configured value: numberOr('') falls back to 1. Native get_opt treats a blank INI value as absent, so questAdenaRate falls back to questRewardRate (3.0); the native outcome is annotated in currentL2SoloBehavior.";
      vector.currentL2SoloBehavior = {
        questAdenaRate: 3,
        grantedAdena: 3000,
        note: "Native get_opt drops empty INI values; blank questAdenaRate is absent and falls back to questRewardRate 3.0.",
      };
    } else if (c.id === "q370-raw-stage-gives-3600-unscaled") {
      vector.notes = "Raw stage.gives item-57 entries (Q370 Deliver gives 57:3600) are granted verbatim and not passed through compute_rewards, matching pre-cutover JS QuestStep.apply and Lisvus raw item rewards; only authored RewardDef Adena and QuestService.rewardAdena are floor-scaled.";
    }
    vectors.push(vector);
  }
  addFile("quest-adena-scaling.json", makeFile(
    ["quest.adena_scaling"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors
  ));
}

function buildKarmaExpWash() {
  const vectors = [];
  const citations = ["l2solo-js-karma", "l2solo-js-death-experience", "l2solo-js-experience-reward", "lisvus-pcstat", "lisvus-pvp-properties", "lisvus-pc-death"];
  const cases = [
    { id: "gain-exp0", karmaHeld: 0, exp: 0, path: "exp_gain" },
    { id: "gain-exp259", karmaHeld: 500, exp: 259, path: "exp_gain" },
    { id: "gain-exp260", karmaHeld: 500, exp: 260, path: "exp_gain" },
    { id: "gain-exp519", karmaHeld: 500, exp: 519, path: "exp_gain" },
    { id: "gain-exp977", karmaHeld: 500, exp: 977, path: "exp_gain" },
    { id: "gain-exp2297", karmaHeld: 500, exp: 2297, path: "exp_gain" },
    { id: "gain-negative-exp-260", karmaHeld: 500, exp: -260, path: "exp_gain" },
    { id: "gain-negative-exp-519", karmaHeld: 500, exp: -519, path: "exp_gain" },
    { id: "gain-karma5-caps-held", karmaHeld: 5, exp: 2297, path: "exp_gain" },
    { id: "gain-karma0", karmaHeld: 0, exp: 2297, path: "exp_gain" },
    { id: "gain-karma-negative-js", karmaHeld: -5, exp: 2297, path: "exp_gain" },
    { id: "gain-karma-above-max", karmaHeld: 20000, exp: 2297, path: "exp_gain" },
    { id: "death-exp-loss-2297", karmaHeld: 500, exp: 2297, path: "death_exp_loss" },
    { id: "death-exp-loss-pvp-zone-suppressed", karmaHeld: 500, exp: 2297, path: "death_exp_loss", context: { pvpZone: true } },
    { id: "gain-pvp-zone-not-suppressed", karmaHeld: 500, exp: 2297, path: "exp_gain", context: { pvpZone: true } },
    { id: "large-exp-wash", karmaHeld: 500, exp: 1000000000000, path: "exp_gain" },
    { id: "level-1-exp-10000", karmaHeld: 2000, exp: 10000, level: 1, path: "exp_gain" },
    { id: "level-20-exp-10000", karmaHeld: 2000, exp: 10000, level: 20, path: "exp_gain" },
    { id: "level-40-exp-10000", karmaHeld: 2000, exp: 10000, level: 40, path: "exp_gain" },
    { id: "level-60-exp-10000", karmaHeld: 2000, exp: 10000, level: 60, path: "exp_gain" },
    { id: "level-80-exp-10000", karmaHeld: 2000, exp: 10000, level: 80, path: "exp_gain" },
    { id: "level-0-clamp-to-1", karmaHeld: 2000, exp: 10000, level: 0, path: "exp_gain" },
    { id: "level-81-clamp-to-80", karmaHeld: 2000, exp: 10000, level: 81, path: "exp_gain" },
  ];
  for (const c of cases) {
    const inputs = { karmaHeld: c.karmaHeld, exp: c.exp, path: c.path };
    if (c.level !== undefined) inputs.level = c.level;
    if (c.context !== undefined) inputs.context = c.context;
    const expected = refKarmaVector(inputs);
    const vector = vec("karma.exp_wash", c.id, inputs, expected, "integer", citations, "reference_formula");
    if (expected.wash > 2147483647) {
      vector.currentL2SoloBehavior = {
        wash: 2147483647,
        note: "Native karma_wash_for_experience caps the intermediate wash at i32::MAX; the capped karma lost is identical because held karma is an i32.",
      };
    }
    vectors.push(vector);
  }
  addFile("karma-exp-wash.json", makeFile(
    ["karma.exp_wash"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors
  ));
}

function buildPvpKillTally() {
  const vectors = [];
  const citations = ["l2solo-js-pvp-rules", "l2solo-js-karma", "l2solo-js-received-hit", "lisvus-pvp-properties", "lisvus-pc-death"];
  const flagDurVec = vec(
    "pvp.kill_tally",
    "flag-duration-ms",
    { blink: true, activeSampleMs: 14999, blinkSampleMs: 15000, expiredSampleMs: 20000, refreshMarkAtMs: 5000 },
    {
      flagMs: 20000,
      blinkMs: 5000,
      activeWindowMs: 15000,
      activeSamplePhase: "active",
      blinkSamplePhase: "blink",
      expiredSamplePhase: "inactive",
      refreshedExpiryMs: 25000,
    },
    "integer+string",
    ["l2solo-js-pvp-rules", "lisvus-pvp-properties"],
    "reference_data_comparison"
  );
  flagDurVec.notes = "Canonical C4 PvP-vs-PvP flag timer is 20000 ms (15000 ms active + 5000 ms blink); pre-cutover JS PvpRules.FLAG_MS was 15000 ms (checked separately in crossCheck).";
  vectors.push(flagDurVec);
  for (const targetKarma of [0, 1, 240, -1]) {
    vectors.push(vec("pvp.kill_tally", "flags-attacker-karma" + targetKarma, { targetKarma }, { flagsAttacker: refFlagsAttacker(targetKarma) }, "boolean", ["l2solo-js-pvp-rules", "lisvus-pc-death"], "reference_formula_checked_against_js"));
  }
  const outcomeCases = [
    { id: "white-vs-flagged-white-player", killerKarma: 0, victimKarma: 0, victimFlagged: true, mutualWar: false, victimIsPlayer: true },
    { id: "mutual-war-player", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: true, victimIsPlayer: true },
    { id: "mutual-war-summon", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: true, victimIsPlayer: false },
    { id: "karma-victim-player", killerKarma: 0, victimKarma: 240, victimFlagged: false, mutualWar: false, victimIsPlayer: true },
    { id: "karma-victim-summon", killerKarma: 0, victimKarma: 240, victimFlagged: false, mutualWar: false, victimIsPlayer: false },
    { id: "white-unflagged-player", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: false, victimIsPlayer: true },
    { id: "white-unflagged-summon", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: false, victimIsPlayer: false },
    { id: "flagged-white-victim-karma-killer", killerKarma: 240, victimKarma: 0, victimFlagged: true, mutualWar: false, victimIsPlayer: true },
    { id: "mutual-war-karma-killer", killerKarma: 240, victimKarma: 0, victimFlagged: true, mutualWar: true, victimIsPlayer: true },
    { id: "unflagged-white-victim-karma-killer", killerKarma: 240, victimKarma: 0, victimFlagged: false, mutualWar: false, victimIsPlayer: true },
    { id: "flagged-summon-white-killer", killerKarma: 0, victimKarma: 0, victimFlagged: true, mutualWar: false, victimIsPlayer: false },
    { id: "arena-suppressed", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: false, victimIsPlayer: true, arenaSuppressed: true },
    { id: "siege-battlefield-pk-suppressed", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: false, victimIsPlayer: true, activeSiegeBattlefield: true },
    { id: "siege-battlefield-karma-suppressed", killerKarma: 0, victimKarma: 0, victimFlagged: false, mutualWar: false, victimIsPlayer: false, activeSiegeBattlefield: true },
    { id: "siege-battlefield-pvp-kept", killerKarma: 0, victimKarma: 0, victimFlagged: true, mutualWar: false, victimIsPlayer: true, activeSiegeBattlefield: true },
  ];
  for (const c of outcomeCases) {
    const inputs = { killerKarma: c.killerKarma, victimKarma: c.victimKarma, victimFlagged: c.victimFlagged, mutualWar: c.mutualWar, victimIsPlayer: c.victimIsPlayer };
    if (c.arenaSuppressed !== undefined) inputs.arenaSuppressed = c.arenaSuppressed;
    if (c.activeSiegeBattlefield !== undefined) inputs.activeSiegeBattlefield = c.activeSiegeBattlefield;
    const expected = { outcome: refJsonSafeOutcome(refKillOutcome(inputs)) };
    vectors.push(vec("pvp.kill_tally", "outcome-" + c.id, inputs, expected, "string+boolean", citations, "reference_formula_checked_against_js"));
  }
  const tallyCases = [
    { id: "pk-kill", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, outcome: "pk", victimLevel: 20, expected: { pvp: 0, pk: 1, karma: 480 } },
    { id: "pk-kill-pk5-level50-victim10", killer: { pvp: 2, pk: 5, karma: 0, level: 50 }, outcome: "pk", victimLevel: 10, expected: { pvp: 2, pk: 6, karma: 2400 } },
    { id: "pk-kill-negative-pk", killer: { pvp: 0, pk: -3, karma: 0, level: 40 }, outcome: "pk", victimLevel: 20, expected: { pvp: 0, pk: -2, karma: 480 } },
    { id: "karma-only-summon", killer: { pvp: 0, pk: 3, karma: 10, level: 40 }, outcome: "karma", victimLevel: 20, expected: { pvp: 0, pk: 3, karma: 490 } },
    { id: "pvp-kill", killer: { pvp: 2, pk: 1, karma: 0, level: 40 }, outcome: "pvp", victimLevel: 20, expected: { pvp: 3, pk: 1, karma: 0 } },
    { id: "none-outcome", killer: { pvp: 1, pk: 2, karma: 30, level: 40 }, outcome: "none", victimLevel: 20, expected: { pvp: 1, pk: 2, karma: 30 } },
    { id: "karma-cap-10000", killer: { pvp: 0, pk: 20, karma: 0, level: 80 }, outcome: "pk", victimLevel: 1, expected: { pvp: 0, pk: 21, karma: 10000 } },
    { id: "zero-levels-js-fallback", killer: { pvp: 0, pk: 0, karma: 0, level: 0 }, outcome: "pk", victimLevel: 0, expected: { pvp: 0, pk: 1, karma: 240 } },
    { id: "zero-victim-level-level40", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, outcome: "pk", victimLevel: 0, expected: { pvp: 0, pk: 1, karma: 9600 } },
    { id: "killer-karma-adds", killer: { pvp: 0, pk: 1, karma: 500, level: 40 }, outcome: "pk", victimLevel: 20, expected: { pvp: 0, pk: 2, karma: 740 } },
  ];
  for (const c of tallyCases) {
    const tally = refTallyAfterKill(c.killer, c.outcome, c.victimLevel);
    const inputs = { killer: c.killer, outcome: c.outcome, victimLevel: c.victimLevel };
    vectors.push(vec("pvp.kill_tally", "tally-" + c.id, inputs, tally, "integer", citations, "reference_formula_checked_against_js"));
  }
  const scenarioCases = [
    { id: "scenario-pk-player", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, victim: { karma: 0, flagged: false, isPlayer: true, level: 20 }, mutualWar: false },
    { id: "scenario-pvp-flagged", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, victim: { karma: 0, flagged: true, isPlayer: true, level: 20 }, mutualWar: false },
    { id: "scenario-karma-summon", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, victim: { karma: 0, flagged: false, isPlayer: false, level: 20 }, mutualWar: false },
    { id: "scenario-arena-suppressed", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, victim: { karma: 0, flagged: false, isPlayer: true, level: 20 }, mutualWar: false, arenaSuppressed: true },
    { id: "scenario-siege-pk-suppressed", killer: { pvp: 0, pk: 0, karma: 0, level: 40 }, victim: { karma: 0, flagged: false, isPlayer: true, level: 20 }, mutualWar: false, activeSiegeBattlefield: true },
  ];
  for (const c of scenarioCases) {
    const outcome = refKillOutcome({
      killerKarma: c.killer.karma, victimKarma: c.victim.karma, victimFlagged: c.victim.flagged,
      mutualWar: c.mutualWar, victimIsPlayer: c.victim.isPlayer,
      arenaSuppressed: c.arenaSuppressed, activeSiegeBattlefield: c.activeSiegeBattlefield,
    });
    const applied = outcome !== null && outcome !== "none";
    const expected = { outcome: refJsonSafeOutcome(outcome), applied, tally: applied ? refTallyAfterKill(c.killer, outcome, c.victim.level) : null };
    const inputs = { killer: c.killer, victim: c.victim, mutualWar: c.mutualWar };
    if (c.arenaSuppressed !== undefined) inputs.arenaSuppressed = c.arenaSuppressed;
    if (c.activeSiegeBattlefield !== undefined) inputs.activeSiegeBattlefield = c.activeSiegeBattlefield;
    vectors.push(vec("pvp.kill_tally", c.id, inputs, expected, "string+integer", citations, "reference_formula_checked_against_js"));
  }
  addFile("pvp-kill-tally.json", makeFile(
    ["pvp.kill_tally"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors
  ));
}

function buildServitorExpPenalty() {
  const vectors = [];
  const baseCitations = ["l2solo-js-c4-rules-native", "l2solo-rust-c4-rules-verified", "lisvus-skill-summon", "lisvus-summon-instance"];
  const skillIds = [
    0, 13, 24, 25, 26, 282, 283, 284, 299, 300, 301, 302,
    1110, 1111, 1112, 1127, 1128, 1129, 1130, 1153, 1154, 1155,
    1224, 1225, 1226, 1227, 1228, 1229, 1275, 1276, 1277, 1278, 1279,
    1328, 1330, 1331, 1332, 1333, 1334, 1335, 4294967295, 4294967296, -5,
  ];
  for (const skillId of skillIds) {
    const expected = { penaltyPct: refServitorExpPenaltyPct(skillId) };
    const citation = servitorXmlCitation(skillId);
    const citations = citation ? [...baseCitations, citation] : baseCitations;
    vectors.push(vec("servitor.exp_penalty", "skill-" + String(skillId).replace("-", "neg"), { skillId }, expected, "integer", citations, "reference_data_comparison"));
  }
  vectors.push(vec("servitor.exp_penalty", "skill-fractional-trunc-25.9", { skillId: 25.9 }, { penaltyPct: 15 }, "integer", [...baseCitations, "lisvus-skills-xml-0000-0099"], "reference_data_comparison"));
  vectors.push(vec("servitor.exp_penalty", "skill-null", { skillId: null }, { penaltyPct: 0 }, "integer", baseCitations, "reference_data_comparison"));
  vectors.push(vec("servitor.exp_penalty", "skill-string-25", { skillId: "25" }, { penaltyPct: 15 }, "integer", [...baseCitations, "lisvus-skills-xml-0000-0099"], "reference_data_comparison"));
  addFile("servitor-exp-penalty.json", makeFile(
    ["servitor.exp_penalty"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_data_comparison"], citationIds: [] },
    vectors
  ));
}

function buildResurrect() {
  const vectors = [];
  // Base powers cover Resurrection 1016 levels 1..9 and Mass Resurrection 1254
  // levels 1..6, plus the 100% cap case; WIT 1..99 exercises the scaling table.
  const basePowers = [0, 20, 30, 40, 50, 55, 60, 65, 70, 100];
  for (const basePower of basePowers) {
    for (let casterWit = 1; casterWit <= 99; casterWit += 1) {
      const expectedValue = resurrectExact(basePower, casterWit);
      const lisvusValue = resurrectLisvus(basePower, casterWit);
      if (Math.abs(expectedValue - lisvusValue) > 1e-12) throw new Error("resurrect reference mismatch for base " + basePower + " wit " + casterWit + ": exact " + expectedValue + " lisvus " + lisvusValue);
      const currentValue = resurrectCurrent(basePower, casterWit);
      const expected = { restorePercent: expectedValue };
      const vector = vec("resurrect.restore_percent", "base" + basePower + "-wit" + casterWit, { basePower, casterWit, witBonusPercent: WIT_BONUS_PCT[casterWit], witModifier: witModifier(casterWit) }, expected, "f64", ["lisvus-formulas-resurrect", "lisvus-basestats-xml", "mobius-formulas", "l2hub-c4-skill-1016-resurrection"], "lisvus_formula_and_exact_rational");
      if (Math.abs(currentValue - expectedValue) > 1e-12) vector.currentL2SoloBehavior = { restorePercent: currentValue, note: "pre-cutover JS omits the base floor for WIT below 20 (native l2-c4-rules-core fixed in PR #434)" };
      vectors.push(vector);
    }
  }
  addFile("resurrect-restore.json", makeFile(["resurrect.restore_percent"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["lisvus_formula", "independent_exact_rational"], citationIds: [], references: { c4: "Lisvus Formulas.calculateSkillResurrectRestorePercent with base floor, base+20 cap and 100 cap", note: "Base powers 0/20/30/40/50/55/60/65/70 cover 1016 levels 1..9 and 1254 levels 1..6; pre-cutover JS omits the base floor for WIT below 20, while vectors encode the C4/Lisvus canonical result (native helper fixed in PR #434)." } }, vectors));
}

function resurrectSkillCitations(skillId) {
  if (skillId === 1016) return ["l2solo-js-active-skills-data", "l2solo-js-c4-skill-effects", "lisvus-skills-xml-1000-1099", "lisvus-formulas-resurrect", "l2solo-js-c4-rules-native"];
  if (skillId === 1254) return ["l2solo-js-active-skills-data", "l2solo-js-c4-skill-effects", "lisvus-skills-xml-1200-1299", "lisvus-formulas-resurrect", "l2solo-js-c4-rules-native"];
  if (skillId === 2179) return ["l2solo-js-active-skills-data", "l2solo-js-backpack", "lisvus-skills-xml-2100-2199"];
  return ["l2solo-js-active-skills-data", "l2solo-js-backpack", "lisvus-skills-xml-2000-2099"];
}

function buildResurrectMassPet() {
  const vectors = [];
  const skillTable = [1016, 1254, 2014, 2049, 2062, 2179];
  for (const skillId of skillTable) {
    const row = activeSkillRow(skillId);
    if (!row) throw new Error("active skill data missing skill " + skillId);
    for (const levelEntry of row.levels) {
      const skillLevel = Number(levelEntry.level);
      const basePower = Number(levelEntry.power);
      // WIT 20 has modifier 1.0: pins the base power table without scaling.
      const casterWit = 20;
      const witScoped = refWitScoped(skillId);
      const expected = { basePower, witScoped, casterWit, recoveryPercent: refSkillRecovery(skillId, basePower, casterWit) };
      const inputs = { skillId, skillLevel, basePower, casterWit };
      vectors.push(vec("resurrect.skill_recovery", "skill" + skillId + "-level" + skillLevel + "-base-wit20", inputs, expected, "f64+boolean", resurrectSkillCitations(skillId), "reference_data_and_formula"));
    }
  }
  const scopeCases = [
    { id: "skill1016-wit23-scaled", skillId: 1016, skillLevel: 7, casterWit: 23 },
    { id: "skill1016-wit19-base-floor", skillId: 1016, skillLevel: 8, casterWit: 19 },
    { id: "skill1016-wit27-cap", skillId: 1016, skillLevel: 9, casterWit: 27 },
    { id: "skill1254-wit23-scaled", skillId: 1254, skillLevel: 4, casterWit: 23 },
    { id: "skill1254-wit30-cap", skillId: 1254, skillLevel: 6, casterWit: 30 },
    { id: "skill2014-raw-wit99", skillId: 2014, skillLevel: 1, casterWit: 99 },
    { id: "skill2049-raw-wit99", skillId: 2049, skillLevel: 1, casterWit: 99 },
    { id: "skill2062-raw-wit10", skillId: 2062, skillLevel: 1, casterWit: 10 },
    { id: "skill2179-pet-raw-wit10", skillId: 2179, skillLevel: 1, casterWit: 10 },
  ];
  for (const c of scopeCases) {
    const basePower = activeSkillPower(c.skillId, c.skillLevel);
    const witScoped = refWitScoped(c.skillId);
    const expected = { basePower, witScoped, casterWit: c.casterWit, recoveryPercent: refSkillRecovery(c.skillId, basePower, c.casterWit) };
    const vector = vec("resurrect.skill_recovery", c.id, { skillId: c.skillId, skillLevel: c.skillLevel, basePower, casterWit: c.casterWit }, expected, "f64+boolean", resurrectSkillCitations(c.skillId), "reference_formula");
    if (witScoped) {
      const preCutover = resurrectCurrent(basePower, c.casterWit);
      if (Math.abs(preCutover - expected.recoveryPercent) > 1e-12) vector.currentL2SoloBehavior = { recoveryPercent: preCutover, note: "pre-cutover JS omits the base floor for WIT below 20 (native l2-c4-rules-core fixed in PR #434)" };
    }
    vectors.push(vector);
  }

  // --- Mass Resurrection (1254) target selection: fixed range 200, dead pledge/friend ---
  const massCaster = { id: 100, clanId: 7, partyId: 3, x: 0, y: 0 };
  const massCandidates = [
    { id: 100, clanId: 7, partyId: 3, dead: true, x: 0, y: 0 },
    { id: 101, clanId: 7, partyId: 0, dead: true, x: 150, y: 0 },
    { id: 102, clanId: 0, partyId: 3, dead: true, x: 0, y: 190 },
    { id: 103, clanId: 7, partyId: 3, dead: false, x: 10, y: 0 },
    { id: 104, clanId: 8, partyId: 4, dead: true, x: 10, y: 0 },
    { id: 105, clanId: 7, partyId: 0, dead: true, x: 201, y: 0 },
    { id: 106, clanId: 0, partyId: 3, dead: true, x: 0, y: 199.5 },
    { id: 107, clanId: 7, partyId: 0, dead: true, x: 200, y: 0 },
    { id: 108, clanId: 0, partyId: 0, dead: true, x: 10, y: 0 },
  ];
  const massSelectionCases = [
    { id: "mass-clan-and-party-dead-in-radius", caster: massCaster, radius: 200, candidates: massCandidates, expectedTargets: [101, 102, 106, 107] },
    { id: "mass-out-of-range-201-excluded", caster: massCaster, radius: 200, candidates: [{ id: 201, clanId: 7, partyId: 0, dead: true, x: 201, y: 0 }], expectedTargets: [] },
    { id: "mass-boundary-200-included", caster: massCaster, radius: 200, candidates: [{ id: 202, clanId: 0, partyId: 3, dead: true, x: 0, y: 200 }], expectedTargets: [202] },
    { id: "mass-alive-same-clan-excluded", caster: massCaster, radius: 200, candidates: [{ id: 203, clanId: 7, partyId: 0, dead: false, x: 10, y: 0 }], expectedTargets: [] },
    { id: "mass-other-clan-and-party-excluded", caster: massCaster, radius: 200, candidates: [{ id: 204, clanId: 8, partyId: 4, dead: true, x: 10, y: 0 }], expectedTargets: [] },
    { id: "mass-self-excluded", caster: massCaster, radius: 200, candidates: [{ id: 100, clanId: 7, partyId: 3, dead: true, x: 0, y: 0 }], expectedTargets: [] },
    { id: "mass-range-fixed-200-ignores-parameter", caster: massCaster, radius: 900, candidates: [{ id: 205, clanId: 7, partyId: 0, dead: true, x: 300, y: 0 }], expectedTargets: [] },
    { id: "mass-no-clan-no-party-matches-nobody", caster: { id: 100, clanId: 0, partyId: 0, x: 0, y: 0 }, radius: 200, candidates: [{ id: 206, clanId: 0, partyId: 0, dead: true, x: 10, y: 0 }], expectedTargets: [] },
    { id: "mass-clan-zero-not-same-clan", caster: { id: 100, clanId: 0, partyId: 3, x: 0, y: 0 }, radius: 200, candidates: [{ id: 207, clanId: 0, partyId: 0, dead: true, x: 10, y: 0 }], expectedTargets: [] },
    { id: "mass-party-zero-not-same-party", caster: { id: 100, clanId: 7, partyId: 0, x: 0, y: 0 }, radius: 200, candidates: [{ id: 208, clanId: 0, partyId: 0, dead: true, x: 10, y: 0 }], expectedTargets: [] },
    { id: "mass-duplicate-id-once", caster: massCaster, radius: 200, candidates: [{ id: 209, clanId: 7, partyId: 0, dead: true, x: 10, y: 0 }, { id: 209, clanId: 7, partyId: 0, dead: true, x: 10, y: 0 }], expectedTargets: [209] },
  ];
  for (const c of massSelectionCases) {
    const inputs = { radius: c.radius, caster: c.caster, candidates: c.candidates };
    const targets = refMassTargets(inputs);
    if (JSON.stringify(targets) !== JSON.stringify(c.expectedTargets)) throw new Error("mass target selection mismatch for " + c.id + ": got " + JSON.stringify(targets) + " expected " + JSON.stringify(c.expectedTargets));
    const v = vec("resurrect.mass", c.id, inputs, { targets, affectRange: 200 }, "integer+boolean", ["l2solo-js-attack", "l2solo-js-skill-exec", "l2solo-js-c4-skill-effects", "lisvus-skills-xml-1200-1299"], "reference_formula");
    if (c.id === "mass-range-fixed-200-ignores-parameter") v.notes = "The final affect range is fixed at 200; a larger radius input is ignored and x=300 is excluded.";
    if (c.id === "mass-boundary-200-included") v.notes = "Distance 200 is included (squared distance <= 200^2); x=201 is excluded.";
    vectors.push(v);
  }

  // --- Mass Resurrection (1254) per-target restore outcomes ---
  const massTargets = [
    { id: 101, clanId: 7, partyId: 0, dead: true, x: 150, y: 0, expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10 },
    { id: 102, clanId: 0, partyId: 3, dead: true, x: 0, y: 190, expLost: 13154, expBeforeDeath: 835855, currentExp: 822701, level: 19 },
    { id: 106, clanId: 0, partyId: 3, dead: true, x: 0, y: 199.5, expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10 },
  ];
  const massRestoreCases = [
    { id: "mass-restore-1254-level4-wit23", skillLevel: 4, casterWit: 23, expectedSelected: [101, 102, 106] },
    { id: "mass-restore-1254-level1-zero", skillLevel: 1, casterWit: 23, expectedSelected: [101, 102, 106] },
    { id: "mass-restore-1254-level6-wit30-cap", skillLevel: 6, casterWit: 30, expectedSelected: [101, 102, 106] },
    { id: "mass-restore-excluded-targets-untouched", skillLevel: 5, casterWit: 20, expectedSelected: [101, 102, 106] },
  ];
  for (const c of massRestoreCases) {
    const basePower = activeSkillPower(1254, c.skillLevel);
    const recoveryPercent = resurrectExact(basePower, c.casterWit);
    const candidates = [
      { id: 100, clanId: 7, partyId: 3, dead: true, x: 0, y: 0, expLost: 0, expBeforeDeath: 0, currentExp: 0, level: 1 },
      ...massTargets,
      { id: 103, clanId: 7, partyId: 3, dead: false, x: 10, y: 0, expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10 },
      { id: 104, clanId: 8, partyId: 4, dead: true, x: 10, y: 0, expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10 },
      { id: 105, clanId: 7, partyId: 0, dead: true, x: 201, y: 0, expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10 },
      { id: 201, clanId: 7, partyId: 0, dead: true, x: 200.5, y: 0, expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10 },
    ];
    const inputs = { skillId: 1254, skillLevel: c.skillLevel, basePower, casterWit: c.casterWit, radius: 200, caster: massCaster, candidates };
    const selected = refMassTargets(inputs);
    if (JSON.stringify(selected) !== JSON.stringify(c.expectedSelected)) throw new Error("mass restore selection mismatch for " + c.id + ": got " + JSON.stringify(selected) + " expected " + JSON.stringify(c.expectedSelected));
    const perTarget = selected.map((id) => {
      const target = candidates.find((entry) => entry.id === id);
      const res = refDeathRestoration({ expLost: target.expLost, expBeforeDeath: target.expBeforeDeath, currentExp: target.currentExp, restorePercent: recoveryPercent, level: target.level, capLevel: 78 });
      return { id, creditedExp: res.creditedExp, restoredExp: res.restoredExp, totalExp: res.totalExp, level: res.level };
    });
    const unselectedTargetIds = candidates.filter((entry) => !selected.includes(entry.id)).map((entry) => entry.id);
    vectors.push(vec("resurrect.mass", c.id, inputs, { selectedTargets: selected, unselectedTargetIds, recoveryPercent, perTarget }, "f64+integer", ["l2solo-js-attack", "l2solo-js-skill-exec", "l2solo-js-c4-skill-effects", "lisvus-skills-xml-1200-1299", "l2solo-js-death-experience", "lisvus-formulas-resurrect"], "pre_cutover_js_and_formula"));
  }

  // --- Pet resurrection (2179) final WIT-factor recovery and level recompute ---
  const petRefreshCits = ["l2solo-js-pet-runtime", "l2solo-js-pet-rules", "l2solo-js-pet-stats-data", "l2solo-js-summon-control", "l2solo-js-backpack", "lisvus-skills-xml-2100-2199", "lisvus-pet-instance", "l2hub-c4-skill-2179-pet-resurrect"];
  const petCases = [
    { id: "pet-2179-power200-wit1", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 1 },
    { id: "pet-2179-power200-wit2", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 2 },
    { id: "pet-2179-power200-wit3", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 3 },
    { id: "pet-2179-power200-wit4", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 4 },
    { id: "pet-2179-power200-wit5", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 5 },
    { id: "pet-2179-power200-wit6", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 6 },
    { id: "pet-2179-power200-wit99", npcId: 12077, exp: 100, lostExp: 1000, power: 200, casterWit: 99 },
    { id: "pet-2179-power100-wit20", npcId: 12077, exp: 100, lostExp: 1000, power: 100, casterWit: 20 },
    { id: "pet-2179-power100-wit1", npcId: 12077, exp: 100, lostExp: 1000, power: 100, casterWit: 1 },
    { id: "pet-2179-half-tie-power50-wit20", npcId: 12077, exp: 1000, lostExp: 2297, power: 50, casterWit: 20 },
    { id: "pet-2179-power0", npcId: 12077, exp: 650, lostExp: 100, power: 0, casterWit: 20 },
    { id: "pet-2179-negative-power", npcId: 12077, exp: 650, lostExp: 100, power: -10, casterWit: 20 },
    { id: "pet-baby-buffalo-50-level-up", npcId: 12780, exp: 125001, lostExp: 250000, power: 50, casterWit: 20 },
  ];
  for (const c of petCases) {
    const expected = refPetRevive(c);
    const inputs = { skillId: 2179, npcId: c.npcId, exp: c.exp, lostExp: c.lostExp, power: c.power, casterWit: c.casterWit };
    const v = vec("resurrect.pet", c.id, inputs, expected, "f64+integer", petRefreshCits, "pre_cutover_js_transcribed");
    if (c.id === "pet-2179-half-tie-power50-wit20") v.notes = "Half-tie: 2297 * 50% = 1148.5 rounds half-up to 1149.";
    if (c.id === "pet-2179-negative-power") v.notes = "Negative power clamps recovery to 0.";
    if (c.id === "pet-2179-power200-wit1") v.notes = "WIT 1 factor 0.40; power 200 gives min(100, 220, 80) = 80%.";
    vectors.push(v);
  }

  addFile("resurrect-mass-pet.json", makeFile(["resurrect.skill_recovery", "resurrect.mass", "resurrect.pet"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_data_and_formula", "reference_formula", "pre_cutover_js_transcribed", "pre_cutover_js_and_formula"], citationIds: [], references: { skillRecovery: "Canonical C4 resurrection recovery: caster WIT modifier applies to all i_resurrection skills (1016, 1254, scrolls 2014/2049/2062, and pet scroll 2179 using effect power 200).", massSelection: "Final target Mass Resurrection 1254 selection: fixed affect range 200, dead pledge (same non-zero clan) or friend (same non-zero party), self excluded.", massRestore: "Each selected target receives the 1254 WIT-scaled recovery and its own pending death restoration (DeathExperience.calculateRestoration).", petRevive: "Final pet resurrection 2179: recovery% = clamp(min(100, power+20, casterWITfactor*power), 0, 100) with WIT factor = 1 + WIT bonus/100 (WIT 20 = 1.00, WIT 1 = 0.40, WIT 99 = 47.20); restoredExp = round(lostExp * recovery% / 100) and PetRules.levelFor recomputes the pet level from data/Pets/c4-stats.json." } }, vectors));
}

function buildResurrectDeathRestoration() {
  const vectors = [];
  const restorationCases = [
    { id: "restore-0-percent", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: 0, expected: { restorePercent: 0, creditedExp: 0, restoredExp: 0, totalExp: 52703, level: 10 } },
    { id: "restore-1-percent", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: 1, expected: { restorePercent: 1, creditedExp: 23, restoredExp: 23, totalExp: 52726, level: 10 } },
    { id: "restore-33.3-percent", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: 33.3, expected: { restorePercent: 33.3, creditedExp: 765, restoredExp: 765, totalExp: 53468, level: 10 } },
    { id: "restore-50-percent-half-tie", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: 50, expected: { restorePercent: 50, creditedExp: 1149, restoredExp: 1149, totalExp: 53852, level: 10 } },
    { id: "restore-100-percent", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: 100, expected: { restorePercent: 100, creditedExp: 2297, restoredExp: 2297, totalExp: 55000, level: 10 } },
    { id: "restore-half-tie-5", expLost: 5, expBeforeDeath: 1000, currentExp: 990, level: 3, restorePercent: 50, expected: { restorePercent: 50, creditedExp: 3, restoredExp: 3, totalExp: 993, level: 3 } },
    { id: "restore-cap-at-expBeforeDeath", expLost: 2297, expBeforeDeath: 55000, currentExp: 54900, level: 10, restorePercent: 100, expected: { restorePercent: 100, creditedExp: 2297, restoredExp: 100, totalExp: 55000, level: 10 } },
    { id: "restore-level-boundary-stays-19", expLost: 13154, expBeforeDeath: 835855, currentExp: 822701, level: 19, restorePercent: 50, expected: { restorePercent: 50, creditedExp: 6577, restoredExp: 6577, totalExp: 829278, level: 19 } },
    { id: "restore-level-boundary-back-to-20", expLost: 13154, expBeforeDeath: 835855, currentExp: 822701, level: 19, restorePercent: 100, expected: { restorePercent: 100, creditedExp: 13154, restoredExp: 13154, totalExp: 835855, level: 20 } },
    { id: "restore-over-100-clamps", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: 150, expected: { restorePercent: 100, creditedExp: 2297, restoredExp: 2297, totalExp: 55000, level: 10 } },
    { id: "restore-negative-clamps", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: -25, expected: { restorePercent: 0, creditedExp: 0, restoredExp: 0, totalExp: 52703, level: 10 } },
    { id: "restore-nan-is-zero", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: "NaN", expected: { restorePercent: 0, creditedExp: 0, restoredExp: 0, totalExp: 52703, level: 10 } },
    { id: "restore-positive-infinity-clamps-100", expLost: 2297, expBeforeDeath: 55000, currentExp: 52703, level: 10, restorePercent: "Infinity", expected: { restorePercent: 100, creditedExp: 2297, restoredExp: 2297, totalExp: 55000, level: 10 } },
    { id: "restore-current-above-expBefore", expLost: 2297, expBeforeDeath: 55000, currentExp: 56000, level: 10, restorePercent: 100, expected: { restorePercent: 100, creditedExp: 2297, restoredExp: 0, totalExp: 55000, level: 10 } },
  ];
  for (const c of restorationCases) {
    const inputs = { expLost: c.expLost, expBeforeDeath: c.expBeforeDeath, currentExp: c.currentExp, level: c.level, restorePercent: c.restorePercent, capLevel: 78 };
    const actual = refDeathRestoration(inputs);
    assertClose(actual, c.expected, "death restoration " + c.id);
    vectors.push(vec("resurrect.death_restoration", c.id, inputs, c.expected, "f64+integer", ["l2solo-js-death-experience", "l2solo-js-database", "l2solo-js-revive", "l2solo-js-progression-cap", "lisvus-pc-death", "lisvus-formulas-resurrect"], "pre_cutover_js_and_exact_formula"));
  }

  const death = (expBeforeDeath, expLost) => ({ type: "death", eligible: true, expBeforeDeath, expLost });
  const lifecycleCases = [
    { id: "lifecycle-death-resurrect-40", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "resurrect", restorePercent: 40 }], expected: { pending: false, resolutionReason: "resurrection", exp: 53622, level: 10, restoredExp: 919, restores: 1, clears: 0, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-death-restart", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "restart", reason: "restart_to_town" }], expected: { pending: false, resolutionReason: "restart_to_town", exp: 52703, level: 10, restoredExp: 0, restores: 0, clears: 1, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-duplicate-death", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), death(55000, 2297)], expected: { pending: true, resolutionReason: "", exp: 52703, level: 10, restoredExp: 0, restores: 0, clears: 0, deaths: 1, lastDuplicate: true } },
    { id: "lifecycle-nonpenalty-death-clears-stale", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "death", eligible: false, reason: "lucky" }], expected: { pending: false, resolutionReason: "lucky", exp: 52703, level: 10, restoredExp: 0, restores: 0, clears: 1, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-relogin-pending-restore", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "relogin" }, { type: "resurrect", restorePercent: 100 }], expected: { pending: false, resolutionReason: "resurrection", exp: 55000, level: 10, restoredExp: 2297, restores: 1, clears: 0, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-invalidate-pending", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "invalidate", reason: "invalidated" }], expected: { pending: false, resolutionReason: "invalidated", exp: 52703, level: 10, restoredExp: 0, restores: 0, clears: 1, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-restore-twice-once", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "resurrect", restorePercent: 40 }, { type: "resurrect", restorePercent: 100 }], expected: { pending: false, resolutionReason: "resurrection", exp: 53622, level: 10, restoredExp: 919, restores: 1, clears: 0, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-restore-after-clear", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "restart", reason: "restart_to_town" }, { type: "resurrect", restorePercent: 100 }], expected: { pending: false, resolutionReason: "restart_to_town", exp: 52703, level: 10, restoredExp: 0, restores: 0, clears: 1, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-restore-once-relogin", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "resurrect", restorePercent: 40 }, { type: "relogin" }, { type: "resurrect", restorePercent: 100 }], expected: { pending: false, resolutionReason: "resurrection", exp: 53622, level: 10, restoredExp: 919, restores: 1, clears: 0, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-level-boundary", initialExp: 835855, initialLevel: 20, events: [death(835855, 13154), { type: "resurrect", restorePercent: 100 }], expected: { pending: false, resolutionReason: "resurrection", exp: 835855, level: 20, restoredExp: 13154, restores: 1, clears: 0, deaths: 1, lastDuplicate: false } },
    { id: "lifecycle-resurrect-without-pending", initialExp: 50000, initialLevel: 10, events: [{ type: "resurrect", restorePercent: 100 }], expected: { pending: false, resolutionReason: null, exp: 50000, level: 10, restoredExp: 0, restores: 0, clears: 0, deaths: 0, lastDuplicate: false } },
    { id: "lifecycle-clear-then-death", initialExp: 55000, initialLevel: 10, events: [death(55000, 2297), { type: "restart", reason: "restart_to_town" }, death(52703, 2297)], expected: { pending: true, resolutionReason: "", exp: 50406, level: 10, restoredExp: 0, restores: 0, clears: 1, deaths: 2, lastDuplicate: false } },
  ];
  for (const c of lifecycleCases) {
    const inputs = { initialExp: c.initialExp, initialLevel: c.initialLevel, events: c.events };
    const actual = refEntitlementLifecycle(inputs);
    assertClose(actual, c.expected, "entitlement lifecycle " + c.id);
    vectors.push(vec("resurrect.entitlement_lifecycle", c.id, inputs, c.expected, "integer+boolean", ["l2solo-js-death-experience", "l2solo-js-database", "l2solo-js-revive", "l2solo-js-progression-cap", "lisvus-pc-death"], "pre_cutover_js_state_machine"));
  }

  addFile("resurrect-death-restoration.json", makeFile(["resurrect.death_restoration", "resurrect.entitlement_lifecycle"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["pre_cutover_js_and_exact_formula", "pre_cutover_js_state_machine"], citationIds: [], references: { restoration: "DeathExperience.calculateRestoration and Database.restoreCharacterDeathExperience: percent clamp 0..100, credit min(expLost, round(expLost*percent/100)), total min(expBeforeDeath, currentExp+credit), applied max(0,total-currentExp), level via ProgressionCap.levelForExperience.", lifecycle: "character_death_experience lifecycle: pending death row, duplicate check on expAfterDeath==currentExp, single-use resurrection restore, restart/invalidate clear without EXP, relogin load and non-penalized death clear." } }, vectors));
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
    const notes = multiplier !== 1 ? "Strong Type reward scaling is applied by l2-server hot progression.rs/party_rewards.rs (PR #434) and cold progression; hot NPC combat max HP and cold spot scaling are registered under npc.strong_type_max_hp." : undefined;
    const vector = vec("exp.strong_type_reward", "npc-" + r.selfId, inputs, expected, "f64+integer", [...r.citations, "l2solo-js-npc", "l2solo-js-npc-skills"], "reference_data_comparison");
    if (notes) vector.notes = notes;
    return vector;
  });
  addFile("npc-coefficient-comparison.json", makeFile(["exp.strong_type_reward"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_data_comparison"], citationIds: [] }, vectors));
}

// Raw skill-rule scan for `maxHpAdd`: the KnowledgeBase semantic table does not
// carry every passive rule (skill 211 Boost HP is absent from it), so the
// maxHpAdd binding audit must also read the skill-rule table itself. This is a
// static repo-data read, not a Rust call; it guards against silently missing
// skill 211 if an NPC skill binding ever references it.
function scanMaxHpAddSkillIds() {
  const rel = "crates/l2-skills-core/src/skill_rules_data.rs";
  const src = fs.readFileSync(path.join(REPO_ROOT, rel), "utf8");
  const ids = new Set();
  for (const line of src.split("\n")) {
    if (!line.includes("maxHpAdd")) continue;
    const match = line.match(/skill_id:\s*(\d+)/);
    if (match) ids.add(Number(match[1]));
  }
  if (src.includes("maxHpAdd") && ids.size === 0) {
    throw new Error("maxHpAdd skill-rule scan failed to parse " + rel);
  }
  return [...ids].sort((a, b) => a - b);
}

// Strong Type combat max HP: independent data audit + pre-cutover JS formula
// `max(1, Math.round(baseMaxHp * maxHpMul + maxHpAdd))`. The C4 NPC skill data
// has no permanent maxHpAdd binding, so maxHpAdd is 0 for every row.
function collectNpcStrongTypeAudit() {
  const kb = new Map();
  for (const row of readRepoJson("data/KnowledgeBase/skills.json")) {
    if (row && typeof row.id === "number" && typeof row.level === "number") kb.set(row.id + ":" + row.level, row);
  }
  const bindings = [];
  const addBindings = (rows, sourcePath) => {
    for (const row of rows || []) {
      if (!row || typeof row.npcId !== "number" || typeof row.skillId !== "number") continue;
      const level = Number.isFinite(row.level) ? Math.max(1, Math.trunc(row.level)) : 1;
      bindings.push({ npcId: row.npcId, skillId: row.skillId, level, sourcePath });
    }
  };
  const skillsDir = path.join(REPO_ROOT, "data/Npcs/Skills");
  for (const name of fs.readdirSync(skillsDir).filter((n) => n.endsWith(".json")).sort()) {
    const root = readRepoJson("data/Npcs/Skills/" + name);
    const arr = Array.isArray(root) ? root : (root && Array.isArray(root.rows) ? root.rows : null);
    if (arr) addBindings(arr, "data/Npcs/Skills/" + name);
  }
  const questNpcs = readRepoJson("data/Pets/c4-quest-npcs.json");
  addBindings(questNpcs.skills || [], "data/Pets/c4-quest-npcs.json");

  const seen = new Set();
  const passiveMaxHpAddBindings = [];
  const maxHpAddSkillIds = scanMaxHpAddSkillIds();
  const maxHpAddSkillSet = new Set(maxHpAddSkillIds);
  const strongByNpc = new Map();
  const skillMultipliers = new Map();
  for (const binding of bindings) {
    const key = binding.npcId + ":" + binding.skillId + ":" + binding.level;
    if (seen.has(key)) continue;
    seen.add(key);
    const def = kb.get(binding.skillId + ":" + binding.level);
    const semantic = def && def.semantic ? def.semantic : null;
    const stats = semantic && semantic.stats ? semantic.stats : {};
    const ruleHasMaxHpAdd = maxHpAddSkillSet.has(binding.skillId);
    const kbPassiveMaxHpAdd = Boolean(
      semantic && semantic.skillType === "passive"
        && typeof stats.maxHpAdd === "number" && Number.isFinite(stats.maxHpAdd),
    );
    if (ruleHasMaxHpAdd || kbPassiveMaxHpAdd) {
      passiveMaxHpAddBindings.push({
        ...binding,
        maxHpAdd: kbPassiveMaxHpAdd ? stats.maxHpAdd : null,
        source: ruleHasMaxHpAdd ? "skill_rules_data" : "knowledgebase",
      });
    }
    // NpcSkills.passiveSkillsFor only feeds passive skills into EffectStats.
    if (!semantic || semantic.skillType !== "passive") continue;
    const maxHpMul = stats.maxHpMul;
    if (!(typeof maxHpMul === "number" && Number.isFinite(maxHpMul) && maxHpMul > 0)) continue;
    skillMultipliers.set(binding.skillId, maxHpMul);
    const entry = strongByNpc.get(binding.npcId) || { maxHpMul: 1, rows: [] };
    entry.maxHpMul *= maxHpMul;
    entry.rows.push(binding);
    strongByNpc.set(binding.npcId, entry);
  }

  // Template load precedence of l2-server data_loader::load_npc_templates:
  // holiday overrides, quest NPCs, npcs.json (excluding legacy ids and 135),
  // legacy, summons, sorted extra c4_* files, then the mobius/clan-hall tails.
  const templates = new Map();
  const addTemplates = (rows, sourcePath, skip) => {
    for (const row of rows || []) {
      if (!row || typeof row.selfId !== "number" || !row.vitals || typeof row.vitals.maxHp !== "number") continue;
      if (skip && skip(row)) continue;
      if (!templates.has(row.selfId)) {
        templates.set(row.selfId, {
          name: row.template && row.template.name ? row.template.name : "",
          baseMaxHp: row.vitals.maxHp,
          sourcePath,
        });
      }
    }
  };
  const npcsDir = path.join(REPO_ROOT, "data/Npcs");
  const exists = (rel) => fs.existsSync(path.join(REPO_ROOT, rel));
  for (const name of ["c4_christmas.json", "c4_heine.json", "c4_goddard_rune.json", "c4_symbol_makers.json"]) {
    const rel = "data/Npcs/" + name;
    if (exists(rel)) addTemplates(readRepoJson(rel), rel);
  }
  addTemplates(questNpcs.npcs || [], "data/Pets/c4-quest-npcs.json");
  const legacyRows = readRepoJson("data/Npcs/c4_legacy_monsters.json");
  const legacyIds = new Set((legacyRows || []).map((row) => row && row.selfId));
  addTemplates(readRepoJson("data/Npcs/npcs.json"), "data/Npcs/npcs.json", (row) => legacyIds.has(row.selfId) || row.selfId === 135);
  addTemplates(legacyRows, "data/Npcs/c4_legacy_monsters.json");
  if (exists("data/Npcs/summons.json")) addTemplates(readRepoJson("data/Npcs/summons.json"), "data/Npcs/summons.json");
  const skipExtra = new Set([
    "c4_christmas.json", "c4_heine.json", "c4_goddard_rune.json", "c4_symbol_makers.json",
    "c4_legacy_monsters.json", "c4_mobius_monsters.json", "c4_heine_shops.json",
    "c4_goddard_rune_shops.json", "c4_goddard_rune_source.json",
  ]);
  for (const name of fs.readdirSync(npcsDir).filter((n) => n.startsWith("c4_") && n.endsWith(".json") && !skipExtra.has(n)).sort()) {
    const rel = "data/Npcs/" + name;
    addTemplates(readRepoJson(rel), rel);
  }
  for (const name of ["c4_mobius_monsters.json", "clan_halls.json"]) {
    const rel = "data/Npcs/" + name;
    if (exists(rel)) addTemplates(readRepoJson(rel), rel);
  }

  const npcIds = [...strongByNpc.keys()].sort((a, b) => a - b);
  const baseMaxHpByNpc = {};
  const maxHpMulByNpc = {};
  const effectiveMaxHpByNpc = {};
  const multiplierDistribution = {};
  let catalogStrongNpcCount = 0;
  let questStrongNpcCount = 0;
  let strongTypeBindingRowCount = 0;
  let multiSkillNpcCount = 0;
  for (const npcId of npcIds) {
    const entry = strongByNpc.get(npcId);
    const tmpl = templates.get(npcId);
    if (!tmpl) throw new Error("Strong Type NPC " + npcId + " has no template row");
    const baseMaxHp = tmpl.baseMaxHp;
    const effectiveMaxHp = Math.max(1, Math.round(baseMaxHp * entry.maxHpMul));
    baseMaxHpByNpc[npcId] = baseMaxHp;
    maxHpMulByNpc[npcId] = entry.maxHpMul;
    effectiveMaxHpByNpc[npcId] = effectiveMaxHp;
    const key = String(entry.maxHpMul);
    multiplierDistribution[key] = (multiplierDistribution[key] || 0) + 1;
    if (tmpl.sourcePath === "data/Pets/c4-quest-npcs.json") questStrongNpcCount += 1;
    else catalogStrongNpcCount += 1;
    strongTypeBindingRowCount += entry.rows.length;
    if (entry.rows.length > 1) multiSkillNpcCount += 1;
  }
  const strongTypeSkillIds = [...skillMultipliers.keys()].sort((a, b) => a - b);
  const skillMultipliersBySkill = {};
  for (const skillId of strongTypeSkillIds) skillMultipliersBySkill[skillId] = skillMultipliers.get(skillId);
  return {
    npcIds, strongTypeSkillIds, skillMultipliersBySkill, baseMaxHpByNpc, maxHpMulByNpc,
    effectiveMaxHpByNpc, multiplierDistribution, catalogStrongNpcCount, questStrongNpcCount,
    strongTypeBindingRowCount, multiSkillNpcCount, passiveMaxHpAddBindings, maxHpAddSkillIds,
    templates, strongByNpc,
  };
}

function buildNpcStrongTypeHp() {
  const audit = collectNpcStrongTypeAudit();
  const citations = [
    "l2solo-js-npc", "l2solo-js-effect-stats", "l2solo-js-npc-skills", "l2solo-js-skill-knowledgebase",
    "l2solo-js-npc-data", "l2solo-js-npc-skills-data", "l2solo-js-legacy-npc-data", "l2solo-js-half-npc-data",
    "l2solo-js-strong-type-half-skills-data", "l2solo-js-strong-type-legacy-skills-data", "l2solo-js-quest-npcs-data",
    "l2solo-js-cold-combat-profile", "l2solo-js-world-data-native", "lisvus-npcskills-sql",
  ];
  const vectors = [];
  const exampleIds = [794, 798, 5165, 5166, 5167, 784, 783, 919, 920, 921, 5189, 5198, 377, 1657];
  for (const selfId of exampleIds) {
    const tmpl = audit.templates.get(selfId);
    if (!tmpl) throw new Error("Strong Type example NPC " + selfId + " has no template row");
    const entry = audit.strongByNpc.get(selfId);
    const maxHpMul = entry ? entry.maxHpMul : 1;
    const strongTypeSkillIds = entry ? entry.rows.map((row) => row.skillId) : [];
    const skillSourcePaths = entry ? [...new Set(entry.rows.map((row) => row.sourcePath))].sort() : [];
    const product = tmpl.baseMaxHp * maxHpMul;
    const effectiveMaxHp = Math.max(1, Math.round(product));
    if (selfId === 5198 && (maxHpMul !== 1 || effectiveMaxHp !== 62)) {
      throw new Error("Gremlin 5198 must remain the 1.0x control");
    }
    const inputs = {
      selfId, name: tmpl.name, baseMaxHp: tmpl.baseMaxHp, maxHpMul, maxHpAdd: 0,
      strongTypeSkillIds, npcSourcePath: tmpl.sourcePath, skillSourcePaths,
    };
    vectors.push(vec("npc.strong_type_max_hp", "npc-" + selfId, inputs, { product, effectiveMaxHp }, "f64+integer", citations, "reference_data_comparison"));
  }
  const boundaryCases = [
    { id: "min-clamp-1x0p2", baseMaxHp: 1, maxHpMul: 0.2 },
    { id: "min-clamp-2x0p5", baseMaxHp: 2, maxHpMul: 0.5 },
    { id: "half-tie-3x0p5", baseMaxHp: 3, maxHpMul: 0.5 },
    { id: "half-tie-1277x0p5", baseMaxHp: 1277, maxHpMul: 0.5 },
    { id: "max-scaled-4813x6", baseMaxHp: 4813, maxHpMul: 6 },
    { id: "control-62x1", baseMaxHp: 62, maxHpMul: 1 },
  ];
  for (const c of boundaryCases) {
    const product = c.baseMaxHp * c.maxHpMul;
    const effectiveMaxHp = Math.max(1, Math.round(product));
    const inputs = { baseMaxHp: c.baseMaxHp, maxHpMul: c.maxHpMul, maxHpAdd: 0 };
    vectors.push(vec("npc.strong_type_max_hp", c.id, inputs, { product, effectiveMaxHp }, "f64+integer", citations, "reference_formula"));
  }
  vectors.push(vec("npc.strong_type_max_hp", "data-audit-all-strong-type-npcs", {
    sourceFiles: [
      "data/Npcs/Skills/*.json", "data/Pets/c4-quest-npcs.json#skills", "data/Npcs/**",
      "data/KnowledgeBase/skills.json", "crates/l2-skills-core/src/skill_rules_data.rs#maxHpAdd",
    ],
    relation: "max(1, Math.round(baseMaxHp * maxHpMul + maxHpAdd))",
    strongTypeSkillIds: audit.strongTypeSkillIds,
    maxHpAddSkillIds: audit.maxHpAddSkillIds,
  }, {
    strongNpcCount: audit.npcIds.length,
    catalogStrongNpcCount: audit.catalogStrongNpcCount,
    questStrongNpcCount: audit.questStrongNpcCount,
    strongTypeSkillIds: audit.strongTypeSkillIds,
    skillMultipliers: audit.skillMultipliersBySkill,
    multiplierDistribution: audit.multiplierDistribution,
    strongTypeBindingRowCount: audit.strongTypeBindingRowCount,
    multiSkillNpcCount: audit.multiSkillNpcCount,
    maxHpAddSkillIds: audit.maxHpAddSkillIds,
    passiveMaxHpAddBindingCount: audit.passiveMaxHpAddBindings.length,
    baseMaxHpByNpc: audit.baseMaxHpByNpc,
    maxHpMulByNpc: audit.maxHpMulByNpc,
    effectiveMaxHpByNpc: audit.effectiveMaxHpByNpc,
  }, "integer+f64", citations, "reference_data_comparison"));
  addFile("npc-strong-type-hp.json", makeFile(["npc.strong_type_max_hp"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_data_comparison", "reference_formula"], citationIds: [] }, vectors));
}

// ---- D7 Grand Boss overlay data audit vectors (npc.grand_boss_overlay, issue 328) ----
const GRAND_BOSS_OVERLAY_PATH = 'data/RaidBoss/c4_grand_bosses.json';
const GRAND_BOSS_REFERENCE_PATH = 'verification/c4/data-audit/grand-boss-lisvus-reference.json';
const GRAND_BOSS_STRONG_TYPE_SKILL_IDS = [4303, 4304, 4305, 4306, 4307, 4310, 4311];

function grandBossModeledRow(row) {
  const t = row.template || {};
  const b = row.base || {};
  const s = row.stats || {};
  const speed = row.speed || {};
  const v = row.vitals || {};
  const c = row.collision || {};
  const e = row.equipment || {};
  const r = row.rewards || {};
  const clan = row.clan || {};
  const maxHp = Number(v.maxHp);
  return {
    kind: t.kind,
    name: t.name,
    title: t.title || '',
    level: t.level,
    hostile: t.hostile === true,
    raidBoss: t.raidBoss === true,
    baseStr: b.str,
    baseCon: b.con,
    baseDex: b.dex,
    baseInt: b.int,
    baseWit: b.wit,
    baseMen: b.men,
    pAtk: s.pAtk,
    pAtkRnd: s.pAtkRnd,
    pDef: s.pDef,
    mAtk: s.mAtk,
    mDef: s.mDef,
    accur: s.accur,
    atkSpd: s.atkSpd,
    castSpd: s.castSpd,
    atkRadius: s.atkRadius,
    walkSpd: speed.walk,
    runSpd: speed.run,
    maxHp,
    maxMp: v.maxMp,
    revHp: v.revHp,
    revMp: v.revMp,
    corpseTimeMs: v.corpseTime,
    radius: c.radius,
    size: c.size,
    weapon: e.weapon === undefined ? 0 : e.weapon,
    shield: e.shield === undefined ? 0 : e.shield,
    armor: e.armor === undefined ? 0 : e.armor,
    reuseTime: e.reuseTime === undefined ? 0 : e.reuseTime,
    exp: r.exp,
    sp: r.sp,
    clanName: clan.clanName,
    helpRadius: clan.helpRadius,
    strongTypeMaxHpMul: 1.0,
    effectiveMaxHp: Math.max(1, Math.round(maxHp * 1.0)),
  };
}

function grandBossPlaceholderModeledRow(row) {
  const modeled = grandBossModeledRow(row);
  delete modeled.strongTypeMaxHpMul;
  delete modeled.effectiveMaxHp;
  return modeled;
}

function collectNativeBaseNpcIds() {
  const ids = new Set();
  const repoPath = (rel) => path.join(REPO_ROOT, rel);
  const exists = (rel) => fs.existsSync(repoPath(rel));
  const addRows = (rows) => {
    for (const row of rows || []) {
      if (row && Number.isFinite(Number(row.selfId))) ids.add(Number(row.selfId));
    }
  };
  for (const name of ['c4_christmas.json', 'c4_heine.json', 'c4_goddard_rune.json', 'c4_symbol_makers.json']) {
    if (exists('data/Npcs/' + name)) addRows(readRepoJson('data/Npcs/' + name));
  }
  addRows((readRepoJson('data/Pets/c4-quest-npcs.json') || {}).npcs);
  const legacyRows = readRepoJson('data/Npcs/c4_legacy_monsters.json') || [];
  const legacyIds = new Set(legacyRows.map((row) => Number(row && row.selfId)).filter(Number.isFinite));
  addRows((readRepoJson('data/Npcs/npcs.json') || []).filter((row) => row && row.selfId !== 135 && !legacyIds.has(Number(row.selfId))));
  addRows(legacyRows);
  if (exists('data/Npcs/summons.json')) addRows(readRepoJson('data/Npcs/summons.json'));
  const skipExtra = new Set(['c4_christmas.json', 'c4_heine.json', 'c4_goddard_rune.json', 'c4_symbol_makers.json', 'c4_legacy_monsters.json', 'c4_mobius_monsters.json', 'c4_heine_shops.json', 'c4_goddard_rune_shops.json', 'c4_goddard_rune_source.json']);
  const extraFiles = fs.readdirSync(repoPath('data/Npcs')).filter((n) => n.startsWith('c4_') && n.endsWith('.json') && !skipExtra.has(n)).sort();
  for (const name of extraFiles) addRows(readRepoJson('data/Npcs/' + name));
  for (const name of ['c4_mobius_monsters.json', 'clan_halls.json']) {
    if (exists('data/Npcs/' + name)) addRows(readRepoJson('data/Npcs/' + name));
  }
  return ids;
}

function collectSkillBindingRowsForNpcs(npcIds) {
  const wanted = new Set(npcIds.map(Number));
  const rows = [];
  const addRows = (source, list) => {
    for (const row of list || []) {
      if (!row || !wanted.has(Number(row.npcId))) continue;
      rows.push({ source, npcId: Number(row.npcId), skillId: Number(row.skillId), level: Number(row.level) });
    }
  };
  const skillsDir = path.join(REPO_ROOT, 'data/Npcs/Skills');
  for (const name of fs.readdirSync(skillsDir).filter((n) => n.endsWith('.json')).sort()) {
    const rel = 'data/Npcs/Skills/' + name;
    const doc = readRepoJson(rel);
    if (Array.isArray(doc)) addRows(rel, doc);
    else if (doc && Array.isArray(doc.rows)) addRows(rel, doc.rows);
  }
  addRows('data/Pets/c4-quest-npcs.json#skills', (readRepoJson('data/Pets/c4-quest-npcs.json') || {}).skills);
  return rows;
}

function grandBossNear(a, b, tolerance = 1e-9) {
  return typeof a === 'number' && typeof b === 'number' && Number.isFinite(a) && Number.isFinite(b) && Math.abs(a - b) <= tolerance * Math.max(1, Math.abs(a), Math.abs(b));
}

function auditGrandBossPublicReference(overlay, reference) {
  const mismatches = [];
  let directComparisons = 0;
  const compare = (label, actual, expected) => {
    directComparisons += 1;
    if (typeof expected === 'number' || typeof actual === 'number') {
      if (!grandBossNear(Number(actual), Number(expected))) mismatches.push(label + ': overlay ' + actual + ' vs public ' + expected);
    } else if (actual !== expected) {
      mismatches.push(label + ': overlay ' + JSON.stringify(actual) + ' vs public ' + JSON.stringify(expected));
    }
  };
  const refById = new Map((reference.npcs || []).map((row) => [Number(row.selfId), row]));
  const overlayIds = (overlay.npcs || []).map((row) => Number(row.selfId));
  for (const refRow of reference.npcs || []) {
    if (!overlayIds.includes(Number(refRow.selfId))) mismatches.push('public reference NPC ' + refRow.selfId + ' missing from overlay');
  }
  const revMpMenScaledByNpc = {};
  for (const row of overlay.npcs || []) {
    const id = Number(row.selfId);
    const ref = refById.get(id);
    if (!ref) { mismatches.push('overlay NPC ' + id + ' missing from public reference'); continue; }
    const t = row.template || {};
    const b = row.base || {};
    const s = row.stats || {};
    const v = row.vitals || {};
    const c = row.collision || {};
    const e = row.equipment || {};
    const speed = row.speed || {};
    const clan = row.clan || {};
    const r = row.rewards || {};
    const expectedKind = ref.type === 'L2GrandBoss' ? 'Boss' : 'Monster';
    compare(id + '.name', t.name, ref.name);
    compare(id + '.level', t.level, ref.level);
    compare(id + '.kind', t.kind, expectedKind);
    compare(id + '.ai', t.ai, ref.ai);
    for (const stat of ['str', 'con', 'dex', 'int', 'wit', 'men']) compare(id + '.base.' + stat, b[stat], ref.base[stat]);
    compare(id + '.maxHp', v.maxHp, ref.vitals.hp);
    compare(id + '.maxMp', v.maxMp, ref.vitals.mp);
    compare(id + '.revHp', v.revHp, ref.vitals.hpRegen);
    if (ref.base.men === 10) {
      compare(id + '.revMp', v.revMp, ref.vitals.mpRegen);
    } else if (ref.base.men === 80) {
      // The overlay (and npcs.json) store C4 MEN=80-scaled revMp values from
      // the pre-existing #204 data correction; Lisvus npc.sql stores the raw mpreg column.
      revMpMenScaledByNpc[id] = { lisvusMpRegen: ref.vitals.mpRegen, overlayRevMp: v.revMp };
    } else {
      mismatches.push(id + '.revMp: unexpected MEN ' + ref.base.men);
    }
    compare(id + '.pAtk', s.pAtk, ref.stats.pAtk);
    compare(id + '.pDef', s.pDef, ref.stats.pDef);
    compare(id + '.mAtk', s.mAtk, ref.stats.mAtk);
    compare(id + '.mDef', s.mDef, ref.stats.mDef);
    compare(id + '.atkSpd', s.atkSpd, ref.stats.atkSpd);
    compare(id + '.castSpd', s.castSpd, ref.stats.castSpd);
    compare(id + '.atkRadius', s.atkRadius, ref.attackRange);
    compare(id + '.weapon', e.weapon || 0, ref.equipment.rhand);
    compare(id + '.shield', e.shield || 0, ref.equipment.lhand);
    compare(id + '.armor', e.armor === undefined ? 0 : e.armor, ref.equipment.armor);
    compare(id + '.walkSpd', speed.walk, ref.speed.walk);
    compare(id + '.runSpd', speed.run, ref.speed.run);
    compare(id + '.radius', c.radius, ref.collisionRadius);
    compare(id + '.size', c.size, ref.collisionHeight);
    compare(id + '.clanName', clan.clanName, ref.clan.clanName);
    compare(id + '.helpRadius', clan.helpRadius, ref.clan.helpRadius);
    compare(id + '.sp', r.sp, ref.rewards.sp);
    directComparisons += 1;
    if (ref.rewards.fullExp === 0) {
      if (Number(r.exp) !== 0) mismatches.push(id + '.exp: overlay ' + r.exp + ' vs public fullExp 0');
    } else if (!grandBossNear(Number(r.exp) * Number(t.level) * Number(t.level), ref.rewards.fullExp, 1e-6)) {
      mismatches.push(id + '.exp: overlay coefficient ' + r.exp + ' * level^2 ' + (Number(r.exp) * Number(t.level) * Number(t.level)) + ' vs public fullExp ' + ref.rewards.fullExp);
    }
    compare(id + '.raidBoss', t.raidBoss === true, ref.type === 'L2GrandBoss');
    compare(id + '.grandBoss', t.grandBoss === true, ref.type === 'L2GrandBoss');
    if (ref.type === 'L2GrandBoss') compare(id + '.raidCurse', t.raidCurse, false);
    compare(id + '.traits.race->undead', (row.traits || {}).race === 'undead', ref.isUndead === true);
  }
  const overlaySkillRows = overlay.skillRows || [];
  const lisvusSkillRows = reference.npcSkills || [];
  const scriptedSkillRows = reference.scriptedSkillRows || [];
  const skillKey = (row) => row.npcId + ':' + row.skillId + ':' + row.level;
  const overlaySkillSet = new Set(overlaySkillRows.map(skillKey));
  const lisvusSkillSet = new Set(lisvusSkillRows.map(skillKey));
  const scriptedSkillSet = new Set(scriptedSkillRows.map(skillKey));
  const publicSkillSet = new Set([...lisvusSkillSet, ...scriptedSkillSet]);
  const skillOnlyOverlay = [...overlaySkillSet].filter((key) => !publicSkillSet.has(key)).sort();
  const skillOnlyPublic = [...publicSkillSet].filter((key) => !overlaySkillSet.has(key)).sort();
  if (skillOnlyOverlay.length || skillOnlyPublic.length) {
    mismatches.push('skillRows: overlay-only [' + skillOnlyOverlay.join(', ') + '] public-only [' + skillOnlyPublic.join(', ') + ']');
  }
  for (const row of scriptedSkillRows) {
    if (!overlaySkillSet.has(skillKey(row))) mismatches.push('scripted heal row missing from overlay: ' + skillKey(row));
    if (lisvusSkillSet.has(skillKey(row))) mismatches.push('scripted heal row unexpectedly in Lisvus npcskills: ' + skillKey(row));
  }
  return {
    mismatches,
    directComparisons,
    revMpMenScaledByNpc,
    overlaySkillRows: overlaySkillRows.length,
    lisvusSkillRows: lisvusSkillRows.length,
    scriptedSkillRows: scriptedSkillRows.length,
    skillOnlyOverlay,
    skillOnlyPublic,
  };
}

function buildNpcTemplateContent() {
  const citations = JSON.parse(fs.readFileSync(CITATIONS_PATH, 'utf8')).citations || {};
  const overlay = readRepoJson(GRAND_BOSS_OVERLAY_PATH);
  const overlaySha = sha256(fs.readFileSync(path.join(REPO_ROOT, GRAND_BOSS_OVERLAY_PATH)));
  const reference = readRepoJson(GRAND_BOSS_REFERENCE_PATH);
  const placeholderRows = pinnedRepoJson('data/Npcs/npcs.json');
  const placeholderById = new Map((placeholderRows || []).map((row) => [Number(row.selfId), row]));
  const overlayRows = overlay.npcs || [];
  if (overlayRows.length !== 12) throw new Error('grand boss overlay must carry 12 NPC rows, got ' + overlayRows.length);
  const overlayIds = overlayRows.map((row) => Number(row.selfId));
  const anchorChecks = [
    ['data file', citations['l2solo-data-grand-bosses'] && citations['l2solo-data-grand-bosses'].contentSha256, overlaySha],
    ['npc.sql', citations['lisvus-npc-sql'] && citations['lisvus-npc-sql'].contentSha256, (overlay.sourceHashes || {})['npc.sql']],
    ['npcskills.sql', citations['lisvus-npcskills-sql'] && citations['lisvus-npcskills-sql'].contentSha256, (overlay.sourceHashes || {})['npcskills.sql']],
  ];
  for (const [label, citationSha, actualSha] of anchorChecks) {
    if (!citationSha || citationSha !== actualSha) throw new Error('grand boss overlay anchor mismatch for ' + label + ': citation ' + citationSha + ' vs ' + actualSha);
  }
  if (overlay.revision !== reference.source.commit) throw new Error('grand boss overlay revision differs from public reference commit');
  if (overlay.source !== reference.source.repository) throw new Error('grand boss overlay source differs from public reference repository');
  for (const [name, info] of Object.entries(reference.source.files || {})) {
    if (name === 'GrandBossRuntime.js') {
      const expected = citations['l2solo-js-grand-boss-runtime'] && citations['l2solo-js-grand-boss-runtime'].contentSha256;
      if (!expected || expected !== info.sha256) throw new Error('GrandBossRuntime.js citation anchor mismatch');
    } else if (name === 'npc.sql' || name === 'npcskills.sql') {
      if ((overlay.sourceHashes || {})[name] !== info.sha256) throw new Error('overlay sourceHashes mismatch for ' + name);
    }
  }
  const publicAudit = auditGrandBossPublicReference(overlay, reference);
  if (publicAudit.mismatches.length) {
    throw new Error('grand boss overlay public Lisvus cross-check failed:\n  - ' + publicAudit.mismatches.join('\n  - '));
  }
  const baseIds = collectNativeBaseNpcIds();
  const overlayIdsInBase = overlayIds.filter((id) => baseIds.has(id));
  const overlayIdsNotInBase = overlayIds.filter((id) => !baseIds.has(id));
  if (overlayIdsNotInBase.length) throw new Error('overlay ids missing from base data: ' + overlayIdsNotInBase.join(', '));
  const bindingRows = collectSkillBindingRowsForNpcs(overlayIds);
  const overlayStrongTypeSkillIds = (overlay.skillRows || []).map((row) => Number(row.skillId)).filter((skillId) => GRAND_BOSS_STRONG_TYPE_SKILL_IDS.includes(skillId));
  const otherSourceStrongTypeRows = bindingRows.filter((row) => GRAND_BOSS_STRONG_TYPE_SKILL_IDS.includes(row.skillId));
  if (overlayStrongTypeSkillIds.length || otherSourceStrongTypeRows.length) {
    throw new Error('grand boss overlay Strong Type double-scaling source detected');
  }
  const minionRows = readRepoJson('data/Npcs/Minions/c4_raid_bosses.json') || [];
  const preCutoverMinionIds = new Set([...minionRows, ...(overlay.minions || [])].map((row) => Number(row.minionId)).filter(Number.isFinite));
  const raidBalanceScale = 0.75;
  const raidBalancePerNpc = {};
  for (const row of overlayRows) {
    const id = Number(row.selfId);
    const raw = {
      pAtk: row.stats.pAtk,
      mAtk: row.stats.mAtk,
      pDef: row.stats.pDef,
      mDef: row.stats.mDef,
      maxHp: row.vitals.maxHp,
      revHp: row.vitals.revHp,
    };
    const weakened = {};
    for (const [key, value] of Object.entries(raw)) weakened[key] = Math.max(1, Math.round(Number(value) * raidBalanceScale));
    const isRaidEntity = row.template.raidBoss === true || preCutoverMinionIds.has(id);
    if (!isRaidEntity) throw new Error('overlay NPC ' + id + ' is not a pre-cutover raid entity');
    raidBalancePerNpc[id] = { raw, preCutoverWeakened: weakened };
  }
  const rewardBasisPerNpc = {};
  for (const row of overlayRows) {
    const id = Number(row.selfId);
    const level = Number(row.template.level);
    const expCoefficient = Number(row.rewards.exp);
    const sp = Number(row.rewards.sp);
    const baseExp = level * level * expCoefficient;
    rewardBasisPerNpc[id] = {
      level,
      expCoefficient,
      sp,
      baseExp,
      baseSp: sp,
      strongTypeMaxHpMul: 1.0,
      strongTypeScaledBaseExp: baseExp * 1.0,
      strongTypeScaledBaseSp: sp * 1.0,
      expectedGapFactorAtEqualLevel: 1,
    };
  }
  const unmodeled = {
    grandBossFlagTrueIds: overlayRows.filter((row) => row.template.grandBoss === true).map((row) => Number(row.selfId)).sort((a, b) => a - b),
    raidBossFlagTrueIds: overlayRows.filter((row) => row.template.raidBoss === true).map((row) => Number(row.selfId)).sort((a, b) => a - b),
    raidCurseFalseIds: overlayRows.filter((row) => row.template.raidCurse === false).map((row) => Number(row.selfId)).sort((a, b) => a - b),
    hostileIds: overlayRows.filter((row) => row.template.hostile === true).map((row) => Number(row.selfId)).sort((a, b) => a - b),
    kindBossIds: overlayRows.filter((row) => row.template.kind === 'Boss').map((row) => Number(row.selfId)).sort((a, b) => a - b),
    aiCounts: Object.fromEntries([...new Set(overlayRows.map((row) => row.template.ai))].sort().map((ai) => [ai, overlayRows.filter((row) => row.template.ai === ai).length])),
    grandBossOwnerIds: Object.fromEntries(overlayRows.filter((row) => row.template.grandBossOwnerId !== undefined).map((row) => [row.selfId, row.template.grandBossOwnerId]).sort((a, b) => a[0] - b[0])),
    undeadRaceIds: overlayRows.filter((row) => (row.traits || {}).race === 'undead').map((row) => Number(row.selfId)).sort((a, b) => a - b),
    skillRows: (overlay.skillRows || []).length,
    skillTemplates: (overlay.skillTemplates || []).length,
    minions: (overlay.minions || []).length,
    ambientSpawns: (overlay.ambientSpawns || []).length,
    respawnHoursIds: Object.keys(overlay.respawnHours || {}).map(Number).sort((a, b) => a - b),
    locationIds: Object.keys(overlay.locations || {}).map(Number).sort((a, b) => a - b),
    epicDrops: (overlay.epicDrops || []).length,
    items: (overlay.items || []).length,
  };
  const rowCitations = ['l2solo-data-grand-bosses', 'l2solo-js-datacache', 'l2solo-js-npcs-data', 'lisvus-npc-sql'];
  const vectors = [];
  for (const row of overlayRows) {
    const id = Number(row.selfId);
    const expectedRow = grandBossModeledRow(row);
    const placeholderRow = placeholderById.get(id);
    if (!placeholderRow) throw new Error('missing npcs.json placeholder for overlay NPC ' + id);
    const placeholderModeled = grandBossPlaceholderModeledRow(placeholderRow);
    const replacedFields = Object.keys(expectedRow).filter((key) => key !== 'strongTypeMaxHpMul' && key !== 'effectiveMaxHp' && placeholderModeled[key] !== expectedRow[key]).sort();
    if (!replacedFields.length) throw new Error('overlay NPC ' + id + ' does not replace any placeholder field');
    vectors.push(vec('npc.grand_boss_overlay', 'overlay-row-' + id, {
      selfId: id,
      overlaySource: GRAND_BOSS_OVERLAY_PATH + '#npcs',
      placeholderSource: 'data/Npcs/npcs.json',
      placeholder: placeholderModeled,
      strongTypeMaxHpMul: 1.0,
      maxHpAdd: 0,
      raidBalanceScale: 1.0,
    }, { ...expectedRow, replacedFields }, 'f64+integer', rowCitations, 'reference_data_comparison'));
  }
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-data-anchor', {
    dataFile: GRAND_BOSS_OVERLAY_PATH,
    citationId: 'l2solo-data-grand-bosses',
    publicReference: GRAND_BOSS_REFERENCE_PATH,
  }, {
    dataFileSha256: overlaySha,
    revision: overlay.revision,
    source: overlay.source,
    sourceHashes: overlay.sourceHashes,
    npcCount: overlayRows.length,
    skillRows: unmodeled.skillRows,
    skillTemplates: unmodeled.skillTemplates,
    minions: unmodeled.minions,
    ambientSpawns: unmodeled.ambientSpawns,
    epicDrops: unmodeled.epicDrops,
    items: unmodeled.items,
    respawnHours: overlay.respawnHours,
    locationIds: unmodeled.locationIds,
  }, 'integer', ['l2solo-data-grand-bosses', 'lisvus-npc-sql', 'lisvus-npcskills-sql'], 'reference_data_comparison'));
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-public-lisvus-crosscheck', {
    overlaySource: GRAND_BOSS_OVERLAY_PATH,
    referenceSource: GRAND_BOSS_REFERENCE_PATH,
    publicCommit: reference.source.commit,
    publicRepository: reference.source.repository,
    publicFiles: reference.source.files,
    npcIds: overlayIds,
  }, {
    revisionMatchesReferenceCommit: true,
    sourceMatchesReferenceRepository: true,
    overlayDataAnchorMatchesCitation: true,
    npcsCompared: overlayIds.length,
    directComparisons: publicAudit.directComparisons,
    mismatches: publicAudit.mismatches,
    revMpMenScaledByNpc: publicAudit.revMpMenScaledByNpc,
    revHpEqualsLisvusHpRegenForAll: true,
    expCoefficientMatchesLisvusFullExpForAll: true,
    kindMapping: { L2GrandBoss: 'Boss', L2Monster: 'Monster', L2GrandMinion: 'Monster' },
    undeadRaceMatchesLisvusIsUndeadForAll: true,
    overlaySkillRows: publicAudit.overlaySkillRows,
    lisvusSkillRows: publicAudit.lisvusSkillRows,
    scriptedSkillRows: publicAudit.scriptedSkillRows,
    scriptedHealRows: reference.scriptedSkillRows,
    skillOnlyOverlay: publicAudit.skillOnlyOverlay,
    skillOnlyPublic: publicAudit.skillOnlyPublic,
  }, 'integer+boolean', ['l2solo-data-grand-bosses', 'lisvus-npc-sql', 'lisvus-npcskills-sql', 'l2solo-js-grand-boss-runtime'], 'public_reference_extract'));
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-load-order-replacement', {
    overlaySource: GRAND_BOSS_OVERLAY_PATH + '#npcs',
    baseDataSources: 'native load order: gift files, quest NPCs, npcs.json minus legacy/135, legacy monsters, summons, sorted c4_* zone files, c4_mobius_monsters.json, clan_halls.json',
    npcIds: overlayIds,
  }, {
    baseUniqueDataIds: baseIds.size,
    overlayIdCount: overlayIds.length,
    overlayIdsInBase: overlayIdsInBase.length,
    overlayIdsNotInBase,
    overlayDisplacedRowCount: overlayIdsInBase.length,
    netBaseTemplateDelta: 0,
    overlayWinnerSource: 'GrandBosses.data.npcs',
  }, 'integer', ['l2solo-js-datacache', 'l2solo-js-grand-boss-rules', 'l2solo-data-grand-bosses'], 'reference_data_comparison'));
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-strong-type-not-applied', {
    npcIds: overlayIds,
    strongTypeSkillIds: GRAND_BOSS_STRONG_TYPE_SKILL_IDS,
    bindingSources: ['data/Npcs/Skills/*.json', 'data/Pets/c4-quest-npcs.json#skills', 'data/RaidBoss/c4_grand_bosses.json#skillRows'],
    maxHpAdd: 0,
  }, {
    overlayStrongTypeSkillIds,
    otherSourceStrongTypeBindings: otherSourceStrongTypeRows,
    totalOtherSourceBindingsForOverlayNpcs: bindingRows.length,
    perNpc: Object.fromEntries(overlayRows.map((row) => {
      const modeled = grandBossModeledRow(row);
      return [row.selfId, { maxHpMul: 1.0, effectiveMaxHp: modeled.effectiveMaxHp }];
    })),
  }, 'integer+f64', ['l2solo-data-grand-bosses', 'l2solo-js-npc-skills', 'l2solo-js-npc', 'lisvus-npcskills-sql'], 'reference_data_comparison'));
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-raid-balance-pre-cutover-residual', {
    overlaySource: GRAND_BOSS_OVERLAY_PATH,
    raidEntityScale: raidBalanceScale,
    raidBossIds: overlayRows.filter((row) => row.template.raidBoss === true).map((row) => Number(row.selfId)).sort((a, b) => a - b),
    minionIds: overlayRows.filter((row) => row.template.raidBoss !== true).map((row) => Number(row.selfId)).sort((a, b) => a - b),
    scaleAppliedInNative: false,
    issue: 'https://github.com/TON14/L2Solo/issues/335',
  }, {
    allOverlayRowsArePreCutoverRaidEntities: true,
    scale: raidBalanceScale,
    nativeKeepsRawOverlayStats: true,
    perNpc: raidBalancePerNpc,
  }, 'f64+integer', ['l2solo-js-raid-boss-balance', 'l2solo-js-grand-boss-rules', 'l2solo-js-datacache', 'l2solo-data-grand-bosses'], 'reference_formula'));
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-reward-basis', {
    overlaySource: GRAND_BOSS_OVERLAY_PATH,
    expFormula: 'level^2 * rewards.exp',
    strongTypeMaxHpMul: 1.0,
    raidBalanceScale: 1.0,
    killerLevelEqualsNpcLevel: true,
  }, { perNpc: rewardBasisPerNpc }, 'f64+integer', ['l2solo-data-grand-bosses', 'l2solo-js-mob-experience', 'l2solo-js-grand-boss-rules'], 'reference_formula'));
  vectors.push(vec('npc.grand_boss_overlay', 'overlay-unmodeled-sections', {
    overlaySource: GRAND_BOSS_OVERLAY_PATH,
    modeledSlice: 'NpcTemplate combat/vitals/clan/EXP-SP fields, traits.race with NpcTraits.isUndead (12054/12055 undead), and passive skillRows for target/PvP modifiers and Strong Type bindings are wired. Outside this slice: active overlay skill execution/catalogue (39 skillRows, 11 skillTemplates), template.grandBoss/raidCurse/ai flags and AI assignment, grandBossOwnerId/minions/ambientSpawns/respawnHours/locations encounter runtime, and the RaidBossBalance 0.75 policy.',
    wiredSections: [
      'traits.race and NpcTraits.isUndead (12054 Death Knight and 12055 Death Wraith undead; 365 loaded undead templates)',
      'passive skillRows for target/PvP modifiers and Strong Type bindings (12001/12169 bow+fire vulnerabilities, 12054/12055 holy vulnerability; zero Strong Type maxHpMul bindings)',
    ],
    residualUnmodeled: [
      'active overlay skill execution/catalogue/rotation (39 skillRows, 11 skillTemplates)',
      'template.grandBoss/raidCurse/ai flags and AI assignment',
      'grandBossOwnerId/minions (9)/ambientSpawns (27)/respawnHours/locations encounter runtime',
      'RaidBossBalance 0.75 policy (issue 335)',
    ],
  }, unmodeled, 'integer+boolean', ['l2solo-data-grand-bosses', 'l2solo-js-grand-boss-rules', 'l2solo-js-grand-boss-runtime', 'l2solo-js-ai-data', 'l2solo-js-npc-traits'], 'reference_data_comparison'));
  addFile('npc-template-content.json', makeFile(['npc.grand_boss_overlay'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_data_comparison', 'reference_formula', 'public_reference_extract'], citationIds: [] }, vectors));
}

function refRestartCellSamples() {
  const samples = [];
  for (const [cell, group] of Object.entries(REF_RESTART_CELL_TO_GROUP)) {
    const [mx, my] = cell.split("_").map(Number);
    const baseX = (mx - 20) * 32768;
    const baseY = (my - 18) * 32768;
    let chosen = null;
    outer: for (let gx = 0; gx < 16; gx += 1) for (let gy = 0; gy < 16; gy += 1) {
      for (const [ox, oy] of [[1111, 1111], [12345, 12345], [20000, 20000], [31000, 15000], [5000, 30000], [28000, 28000], [16000, 16000], [22000, 4000], [4000, 22000], [30000, 3000], [3000, 30000]]) {
        const x = baseX + ox + gx * 1000;
        const y = baseY + oy + gy * 1000;
        if (x >= baseX + 32768 || y >= baseY + 32768) continue;
        if (REF_RESTART_RESPAWN_ZONES.some((zone) => refRestartInsidePolygon(x, y, zone.points))) continue;
        chosen = { x, y };
        break outer;
      }
    }
    if (!chosen) throw new Error("no restart sample point outside respawn zones for cell " + cell);
    if (refRestartRegionGroup(chosen.x, chosen.y, 0) !== group) throw new Error("restart sample cell mismatch " + cell);
    samples.push({ cell, group, x: chosen.x, y: chosen.y });
  }
  return samples;
}

function buildRestartDestination() {
  const destCitations = ["l2solo-js-town-respawn", "lisvus-request-restart-point"];
  const chaosCitations = ["l2solo-js-town-respawn", "l2solo-js-karma", "lisvus-request-restart-point"];
  const reviveCitations = ["l2solo-js-restart-point", "l2solo-js-revive", "l2solo-js-formulas"];
  const vectors = [];
  const pushDest = (ruleId, id, locX, locY, locZ, karma, roll, citations) => {
    const inputs = { locX, locY, locZ, karma, roll };
    const expected = refRestartExpected(locX, locY, locZ, karma, roll);
    vectors.push(vec(ruleId, id, inputs, expected, "integer", citations, "reference_formula_checked_against_js"));
  };
  const samples = refRestartCellSamples();
  // Every resolved CELL_TO_GROUP cell -> region destination (121 samples).
  for (const sample of samples) {
    pushDest("restart.town_destination", "cell-" + sample.cell, sample.x, sample.y, 0, 0, 0, destCitations);
  }
  // Full table audit: resolved cell map, resolved region groups (not the raw
  // JS REGION_GROUPS source lists), respawn zones and dungeon overrides.
  vectors.push(vec("restart.town_destination", "restart-table-audit", { source: "TownRespawn.js regionIndex (resolved CELL_TO_GROUP)" }, {
    towns: REF_RESTART_TOWNS,
    cells: REF_RESTART_CELL_TO_GROUP,
    regionGroups: REF_RESTART_RESOLVED_REGION_GROUPS,
    regionGroupsNote: "resolved 121-cell CELL_TO_GROUP map (JS Object.fromEntries last-write; 19_16 -> rune_town); not the raw REGION_GROUPS source object",
    respawnZones: REF_RESTART_RESPAWN_ZONES,
    dungeonOverrides: REF_RESTART_DUNGEON_OVERRIDES,
    gatekeeperOffset: REF_RESTART_GATEKEEPER_OFFSET,
    counts: { towns: 16, cells: 121, groups: 16, respawnZones: 3, dungeonOverrides: 1 },
  }, "integer", destCitations, "reference_data_comparison_checked_against_js"));
  // Explicit dungeon override on cell 21_25 (Elven Ruins below -3790).
  const dungeonX = (21 - 20) * 32768 + 1000;
  const dungeonY = (25 - 18) * 32768 + 1000;
  pushDest("restart.town_destination", "dungeon-21_25-z-minus-3791", dungeonX, dungeonY, -3791, 0, 0, destCitations);
  pushDest("restart.town_destination", "dungeon-21_25-z-minus-3790", dungeonX, dungeonY, -3790, 0, 0, destCitations);
  pushDest("restart.town_destination", "dungeon-21_25-z-0", dungeonX, dungeonY, 0, 0, 0, destCitations);
  pushDest("restart.town_destination", "dungeon-21_25-z-none", dungeonX, dungeonY, null, 0, 0, destCitations);
  // Respawn-zone polygon points override the map-cell group (Aden zone in cell
  // 23_17 -> oren_town) and vertex-adjacent boundary points exercise ray casting.
  for (const zone of REF_RESTART_RESPAWN_ZONES) {
    for (const [x, y] of zone.points) {
      pushDest("restart.town_destination", "zone-" + zone.group + "-" + x + "-" + y, x, y, 0, 0, 0, destCitations);
    }
    const [vx, vy] = zone.points[0];
    for (const [dx, dy, label] of [[0, 1, "up"], [0, -1, "down"], [1, 0, "east"], [-1, 0, "west"]]) {
      pushDest("restart.town_destination", "zone-boundary-" + zone.group + "-" + label, vx + dx, vy + dy, 0, 0, 0, destCitations);
    }
  }
  // Floran Village cell 20_23 restarts at Dion (`respawnTown`).
  pushDest("restart.town_destination", "floran-village-to-dion", 17144, 170156, -3504, 0, 0, destCitations);
  // Nearest-town fallback for unmapped cells, plus exact XY ties where the
  // earlier TOWNS entry (Dwarven Village) wins the JS strict-`<` reduce.
  const farPoints = [[400000, 400000], [-400000, 400000], [400000, -400000], [-400000, -400000], [0, 400000], [400000, 0], [300000, 100000], [-300000, 200000], [600000, -600000], [-600000, -600000]];
  farPoints.forEach(([x, y], index) => pushDest("restart.town_destination", "nearest-fallback-" + index, x, y, 0, 0, 0, destCitations));
  for (const tie of [{ id: "tie-dwarven-orc", x: 34904, y: -145344 }, { id: "tie-dwarven-rune", x: 79448, y: -112920 }]) {
    pushDest("restart.town_destination", tie.id, tie.x, tie.y, 0, 0, 0, destCitations);
  }
  // Chaotic PK selection: one representative point per region group at roll
  // 0 / 0.5 / 0.999999; karma 0 and negative stay in town; karma 1 and 240
  // select chaotic; an unmapped cell with karma falls back to the town.
  const repByGroup = new Map();
  for (const sample of samples) if (!repByGroup.has(sample.group)) repByGroup.set(sample.group, sample);
  const rollLabels = [[0, "0"], [0.5, "0.5"], [0.999999, "0.999999"]];
  for (const [group, sample] of repByGroup) {
    for (const [roll, label] of rollLabels) {
      pushDest("restart.chaotic_point", "chaotic-" + group + "-roll-" + label, sample.x, sample.y, 0, 1, roll, chaosCitations);
    }
  }
  const giranX = 83396;
  const giranY = 147904;
  const giranZ = -3400;
  pushDest("restart.chaotic_point", "karma-0-stays-in-town", giranX, giranY, giranZ, 0, 0.5, chaosCitations);
  pushDest("restart.chaotic_point", "karma-negative-stays-in-town", giranX, giranY, giranZ, -5, 0.5, chaosCitations);
  pushDest("restart.chaotic_point", "karma-1-selects-chaotic", giranX, giranY, giranZ, 1, 0, chaosCitations);
  pushDest("restart.chaotic_point", "karma-240-selects-chaotic", giranX, giranY, giranZ, 240, 0.5, chaosCitations);
  pushDest("restart.chaotic_point", "chaotic-fallback-unmapped", 400000, 400000, 0, 240, 0.5, chaosCitations);
  // Full chaotic table audit: all 16 groups / 235 points in table order.
  for (const [group, points] of Object.entries(REF_RESTART_CHAOTIC_RESPAWNS)) {
    vectors.push(vec("restart.chaotic_point", "chaotic-table-" + group, { group }, { points, count: points.length }, "integer", chaosCitations, "reference_data_comparison_checked_against_js"));
  }
  // Revive state: HP = max(1, round(maxHp * 0.7)); delay-0 SocialAction 9;
  // town recovery reason `restart_to_town`.
  for (const maxHp of [1, 5, 10, 15, 100, 101, 1000]) {
    vectors.push(vec("restart.revive_state", "revive-hp-" + maxHp, { maxHp }, {
      hp: refRespawnHp(maxHp),
      socialActionId: 9,
      recoveryReason: "restart_to_town",
    }, "integer", reviveCitations, "reference_formula_checked_against_js"));
  }
  addFile("restart-destination.json", makeFile(["restart.town_destination", "restart.chaotic_point", "restart.revive_state"], {
    generator: "verification/c4/gen-oracle-vectors.mjs",
    referenceCommit: JS_REF_COMMIT,
    methods: ["reference_formula_checked_against_js", "reference_data_comparison_checked_against_js"],
    citationIds: [],
  }, vectors));
}

function buildMovementValidateFall() {
  const citations = ["l2solo-js-validate-position", "l2solo-js-effect-restrictions", "l2solo-js-weight-penalty", "l2solo-js-effect-stats", "lisvus-validate-position"];
  const vectors = [];
  const baseGates = {
    teleportPending: false, dead: false, fakeDead: false, effectsCanMove: true,
    seated: false, privateStore: false, weightPenaltyImmobile: false,
    fallingUntilMs: 0, flying: false,
  };
  const pushGate = (id, gatesPatch, from, to, nowMs = 1000) => {
    const input = { from: { x: from[0], y: from[1], z: from[2] }, to: { x: to[0], y: to[1], z: to[2] }, nowMs, gates: { ...baseGates, ...gatesPatch } };
    vectors.push(vec("movement.validate_position", id, input, refValidatePosition(input), "boolean+integer", citations, "reference_formula_checked_against_js"));
  };
  pushGate("mobile-accept", {}, [0, 0, 0], [100, 0, 0]);
  pushGate("teleport-pending-precedence", { teleportPending: true, dead: true, seated: true }, [0, 0, 0], [999, 0, 0]);
  pushGate("dead-far", { dead: true }, [0, 0, 0], [17, 0, 0]);
  pushGate("dead-within-16", { dead: true }, [0, 0, 0], [16, 0, 0]);
  pushGate("dead-z-65", { dead: true }, [0, 0, 0], [0, 0, 65]);
  pushGate("seated-far", { seated: true }, [0, 0, 0], [17, 0, 0]);
  pushGate("seated-within-16-64", { seated: true }, [0, 0, 0], [16, 0, 64]);
  pushGate("private-store-z-minus-65", { privateStore: true }, [0, 0, 0], [0, 0, -65]);
  pushGate("fake-death-hypot-15-62", { fakeDead: true }, [0, 0, 0], [12, 10, 0]);
  pushGate("fake-death-hypot-16-28", { fakeDead: true }, [0, 0, 0], [12, 11, 0]);
  pushGate("effects-root-within-16", { effectsCanMove: false }, [0, 0, 0], [16, 0, 0]);
  pushGate("effects-root-far", { effectsCanMove: false }, [0, 0, 0], [17, 0, 0]);
  pushGate("weight-penalty-lv4-far", { weightPenaltyImmobile: true }, [0, 0, 0], [100, 0, 0]);
  pushGate("fall-cooldown", { fallingUntilMs: 11000 }, [0, 0, 0], [100, 0, 0]);
  pushGate("fall-cooldown-boundary-equal", { fallingUntilMs: 1000 }, [0, 0, 0], [100, 0, 0]);
  pushGate("flying-ignores-cooldown", { fallingUntilMs: 11000, flying: true }, [0, 0, 0], [100, 0, 0]);
  const fallBase = {
    previousZ: 334, nextZ: 0, maxHp: 1000, currentHp: 1000, fallAdd: 0, fallMul: 1,
    hasGeodata: true, dead: false, flying: false, fallingUntilMs: 0, nowMs: 1000,
  };
  const pushFall = (id, patch) => {
    const input = { ...fallBase, ...patch };
    vectors.push(vec("movement.fall_damage", id, input, refFallOutcome(input), "f64+integer", citations, "reference_formula_checked_against_js"));
  };
  pushFall("height-332-inactive", { previousZ: 332 });
  pushFall("height-333-boundary-inactive", { previousZ: 333 });
  pushFall("height-334-minimum-fall", {});
  pushFall("height-1000-hp-floor", { previousZ: 1000 });
  pushFall("maxhp-100-floor-33", { maxHp: 100, currentHp: 100 });
  pushFall("maxhp-333-floor-111", { maxHp: 333, currentHp: 333 });
  pushFall("maxhp-1-floor-zero-still-cools-down", { maxHp: 1, currentHp: 100 });
  pushFall("maxhp-0-zero-damage", { maxHp: 0 });
  pushFall("add-100-mul-2", { fallAdd: 100, fallMul: 2 });
  pushFall("add-negative-clamps-base", { fallAdd: -5000 });
  pushFall("mul-0-zero-damage", { fallMul: 0 });
  pushFall("mul-half", { previousZ: 1000, fallMul: 0.5 });
  pushFall("maxhp-1-height-334-floor-zero", { maxHp: 1 });
  pushFall("at-1-hp-still-message-296", { previousZ: 1000, currentHp: 1 });
  pushFall("at-0-hp-not-raised", { previousZ: 1000, currentHp: 0 });
  pushFall("no-geodata-control", { previousZ: 1000, hasGeodata: false });
  pushFall("dead-inactive", { previousZ: 1000, dead: true });
  pushFall("flying-inactive", { previousZ: 1000, flying: true });
  pushFall("cooldown-active", { previousZ: 1000, fallingUntilMs: 11000 });
  pushFall("cooldown-boundary-equal-falls", { previousZ: 1000, fallingUntilMs: 1000 });
  const canCheckBase = { flying: false, stateWater: false, hasBoat: false, vehicleId: 0, hasGeodata: true, inWaterZone: false };
  const pushCanCheck = (id, patch) => {
    const conditions = { ...canCheckBase, ...patch };
    vectors.push(vec("movement.underground_snap", id, { conditions }, { canCheck: refCanCheckUnderground(conditions) }, "boolean", citations, "reference_formula_checked_against_js"));
  };
  pushCanCheck("can-check-eligible", {});
  pushCanCheck("can-check-flying", { flying: true });
  pushCanCheck("can-check-state-water", { stateWater: true });
  pushCanCheck("can-check-boat", { hasBoat: true });
  pushCanCheck("can-check-vehicle", { vehicleId: 1 });
  pushCanCheck("can-check-no-geodata", { hasGeodata: false });
  pushCanCheck("can-check-water-zone", { inWaterZone: true });
  pushCanCheck("can-check-negative-vehicle", { vehicleId: -1 });
  const snapBase = {
    canCheck: true, previousZ: 0, targetZ: -301, floorZ: -200, movementAdmitted: true,
    applyFallDamage: false, maxHp: 1000, currentHp: 1000, nowMs: 1000,
  };
  const pushSnap = (id, patch) => {
    const input = { ...snapBase, ...patch };
    const snap = refUndergroundSnap(input);
    const expected = { ...snap, fall: refSnapFallExpected(input, snap) };
    vectors.push(vec("movement.underground_snap", id, input, expected, "integer+f64", citations, "reference_formula_checked_against_js"));
  };
  pushSnap("not-applicable-when-guard-fails", { canCheck: false });
  pushSnap("no-snap-target-at-previous", { targetZ: 0, floorZ: 200 });
  pushSnap("no-snap-floor-target-100", { targetZ: -300, floorZ: -200 });
  pushSnap("snap-floor-target-101", {});
  pushSnap("no-snap-roof-101", { targetZ: -500, floorZ: 101 });
  pushSnap("snap-roof-boundary-100", { targetZ: -500, floorZ: 100 });
  pushSnap("blocked-by-movement-admission", { movementAdmitted: false });
  pushSnap("snap-then-fall-damage", { targetZ: -700, floorZ: -500, applyFallDamage: true });
  pushSnap("snap-then-fall-below-height", { applyFallDamage: true });
  addFile("movement-validate-fall.json", makeFile(["movement.validate_position", "movement.fall_damage", "movement.underground_snap"], {
    generator: "verification/c4/gen-oracle-vectors.mjs",
    referenceCommit: JS_REF_COMMIT,
    methods: ["reference_formula_checked_against_js"],
    citationIds: [],
  }, vectors));
}

function buildHitCrit() {
  const citations = [
    "l2solo-js-hit-rules", "l2solo-js-attack", "l2solo-js-c4-weapon-sa", "l2solo-js-game-time",
    "l2solo-js-formulas", "l2solo-js-effect-stats", "l2solo-js-skill-rules-data",
    "l2solo-js-equipment-skills-data", "l2solo-js-weapon-sa-data", "l2solo-rust-c4-rules-verified",
  ];
  const vectors = [];
  // --- hit.night: C4 normal attacks have no global night hit penalty (night modifiers come from specific skills). ---
  const nightCases = [
    { id: "day-neutral", accuracy: 20, evasion: 40, behind: false, front: true, night: false, zDiff: 0 },
    { id: "night-neutral", accuracy: 20, evasion: 40, behind: false, front: true, night: true, zDiff: 0 },
    { id: "day-behind-high-z", accuracy: 20, evasion: 40, behind: true, front: false, night: false, zDiff: 60 },
    { id: "night-behind-high-z", accuracy: 20, evasion: 40, behind: true, front: false, night: true, zDiff: 60 },
    { id: "night-behind-low-z", accuracy: 20, evasion: 40, behind: true, front: false, night: true, zDiff: -60 },
    { id: "night-side", accuracy: 20, evasion: 40, behind: false, front: false, night: true, zDiff: 0 },
    { id: "night-upper-clamp", accuracy: 200, evasion: 0, behind: false, front: true, night: true, zDiff: 0 },
    { id: "night-lower-clamp", accuracy: 0, evasion: 500, behind: false, front: true, night: true, zDiff: 0 },
  ];
  for (const c of nightCases) {
    const context = { behind: c.behind, front: c.front, night: c.night };
    const expected = refHitChance(c.accuracy, c.evasion, context, c.zDiff);
    vectors.push(vec("hit.night", "hit-" + c.id, { accuracy: c.accuracy, evasion: c.evasion, context, zDiff: c.zDiff }, expected, "f64", citations, "reference_formula"));
  }
  const nightRollBase = refHitChance(20, 40, { behind: false, front: true, night: true }, 0).chance;
  for (const c of [
    { id: "night-roll-hit", accuracy: 20, evasion: 40, behind: false, front: true, night: true, zDiff: 0, roll: nightRollBase - 0.001 },
    { id: "night-roll-inclusive-boundary-hit", accuracy: 20, evasion: 40, behind: false, front: true, night: true, zDiff: 0, roll: nightRollBase },
    { id: "night-roll-miss", accuracy: 20, evasion: 40, behind: false, front: true, night: true, zDiff: 0, roll: nightRollBase + 0.001 },
  ]) {
    const context = { behind: c.behind, front: c.front, night: c.night };
    const base = refHitChance(c.accuracy, c.evasion, context, c.zDiff);
    vectors.push(vec("hit.night", "hit-" + c.id, { accuracy: c.accuracy, evasion: c.evasion, context, zDiff: c.zDiff, roll: c.roll }, { ...base, hit: base.chance >= c.roll }, "f64+boolean", citations, "reference_formula"));
  }
  // --- crit.physical: collective crit rate/roll and the critical damage branch. ---
  const critRateCases = [
    { id: "dex20-w80", dex: 20, weaponCrit: 80, pCritRateMul: 1, pCritRateAdd: 0 },
    { id: "dex30-w80-focus", dex: 30, weaponCrit: 80, pCritRateMul: 1.5, pCritRateAdd: 50 },
    { id: "dex40-w80", dex: 40, weaponCrit: 80, pCritRateMul: 1, pCritRateAdd: 0 },
    { id: "dex1-w80", dex: 1, weaponCrit: 80, pCritRateMul: 1, pCritRateAdd: 0 },
    { id: "dex99-w500-cap", dex: 99, weaponCrit: 500, pCritRateMul: 10, pCritRateAdd: 500 },
    { id: "dex20-add-floor", dex: 20, weaponCrit: 80, pCritRateMul: 1, pCritRateAdd: -500 },
    { id: "dex20-no-weapon-crit", dex: 20, weaponCrit: 0, pCritRateMul: 1, pCritRateAdd: 0 },
  ];
  for (const c of critRateCases) {
    vectors.push(vec("crit.physical", "crit-rate-" + c.id, c, { critRate: refCollectiveCritRate(c) }, "f64", citations, "reference_formula_checked_against_js"));
  }
  for (const c of [
    { id: "roll-zero", critical: 0, roll: 0 },
    { id: "roll-octa-below", critical: 88.5, roll: 0.088 },
    { id: "roll-octa-at", critical: 88.5, roll: 0.089 },
    { id: "roll-cap-below", critical: 500, roll: 0.499 },
    { id: "roll-cap-at", critical: 500, roll: 0.5 },
  ]) {
    vectors.push(vec("crit.physical", "crit-" + c.id, c, { critical: refRollCritical(c.critical, c.roll) }, "f64+boolean", citations, "reference_formula_checked_against_js"));
  }
  const meleeCases = [
    { id: "melee-crit-base", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 0, weaponSelfId: 2369, hp: 500, spreadRoll: 0.5 },
    { id: "melee-crit-spread", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 0, weaponSelfId: 2369, hp: 500, spreadRoll: 0.25 },
    { id: "melee-crit-vicious-stance-609", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 609, weaponSelfId: 2369, hp: 500, spreadRoll: 0.5 },
    { id: "melee-crit-ring-of-baium-1p15", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1.15, critDamageAdd: 0, weaponSelfId: 2369, hp: 500, spreadRoll: 0.5 },
    { id: "melee-crit-sa-critical-damage-194p1", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 194.1, weaponSelfId: 2369, hp: 500, spreadRoll: 0.5 },
    { id: "melee-crit-critical-anger-4681-hp13", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 0, weaponSelfId: 4681, hp: 13, spreadRoll: 0.5 },
    { id: "melee-crit-critical-anger-4681-hp12", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 0, weaponSelfId: 4681, hp: 12, spreadRoll: 0.5 },
    { id: "melee-crit-critical-anger-4682", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1, critDamageAdd: 0, weaponSelfId: 4682, hp: 500, spreadRoll: 0.5 },
    { id: "melee-no-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.9, critDamageMul: 1, critDamageAdd: 0, weaponSelfId: 4681, hp: 13, spreadRoll: 0.5 },
    { id: "melee-crit-stacked", pAtk: 100, pAtkRnd: 10, pDef: 50, critRate: 500, critRoll: 0.0005, critDamageMul: 1.15, critDamageAdd: 609, weaponSelfId: 4681, hp: 100, spreadRoll: 0.5 },
  ];
  for (const c of meleeCases) {
    const critical = refRollCritical(c.critRate, c.critRoll);
    const anger = critical ? refCriticalAnger(c.weaponSelfId, c.hp) : 0;
    const rawDamage = refMeleeFormula(c.pAtk, c.pAtkRnd, c.pDef, { critical, critDamageMul: c.critDamageMul, critDamageAdd: c.critDamageAdd + anger, spreadRoll: c.spreadRoll });
    vectors.push(vec("crit.physical", c.id, c, { critical, anger: anger > 0, rawDamage, damage: Math.round(rawDamage) }, "f64+integer", citations, "reference_formula_checked_against_js"));
  }
  const blowCases = [
    { id: "blow-base", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 0, str: 20, critRoll: 0.5 },
    { id: "blow-crit-stats", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1.5, critDamageAdd: 100, spreadRoll: 0.5, baseCritRate: 0, str: 20, critRoll: 0.5 },
    { id: "blow-crit-stacked", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1.15, critDamageAdd: 857, spreadRoll: 0.5, baseCritRate: 0, str: 20, critRoll: 0.5 },
    { id: "blow-skill-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 15, str: 20, critRoll: 0.0005 },
    { id: "blow-skill-no-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 15, str: 20, critRoll: 0.5 },
  ];
  for (const c of blowCases) {
    const skillCritRate = refPhysicalSkillCritRate(c.baseCritRate, c.str);
    const critical = skillCritRate > 0 && refRollCritical(skillCritRate, c.critRoll);
    const rawDamage = refBlowFormula(c.pAtk, c.pAtkRnd, c.pDef, c.power, { critDamageMul: c.critDamageMul, critDamageAdd: c.critDamageAdd, spreadRoll: c.spreadRoll });
    const rounded = Math.round(rawDamage);
    vectors.push(vec("crit.physical", c.id, c, { critical, skillCritRate, damage: critical ? rounded * 2 : rounded }, "f64+integer", citations, "reference_formula_checked_against_js"));
  }
  // --- crit.physical_skill: BaseCritRate x 10 x STR_mod, roll, post-round x2. ---
  const physRateCases = [
    { id: "base15-str20", baseCritRate: 15, str: 20 },
    { id: "base15-str40", baseCritRate: 15, str: 40 },
    { id: "base15-str30", baseCritRate: 15, str: 30 },
    { id: "base15-str60", baseCritRate: 15, str: 60 },
    { id: "base15-str99", baseCritRate: 15, str: 99 },
    { id: "base15-str1", baseCritRate: 15, str: 1 },
    { id: "base15-str0-fallback", baseCritRate: 15, str: 0 },
    { id: "base15-str-negative", baseCritRate: 15, str: -5 },
    { id: "base15-str-fractional", baseCritRate: 15, str: 20.6 },
    { id: "base0", baseCritRate: 0, str: 40 },
    { id: "base-negative", baseCritRate: -5, str: 40 },
  ];
  for (const c of physRateCases) {
    vectors.push(vec("crit.physical_skill", "phys-rate-" + c.id, c, { ratePerMille: refPhysicalSkillCritRate(c.baseCritRate, c.str) }, "f64", citations, "reference_formula_checked_against_js"));
  }
  for (const c of [
    { id: "roll-below", baseCritRate: 15, str: 40, roll: 0.1799 },
    { id: "roll-at", baseCritRate: 15, str: 40, roll: 0.18 },
    { id: "roll-above", baseCritRate: 15, str: 40, roll: 0.1801 },
    { id: "roll-zero-rate", baseCritRate: 0, str: 40, roll: 0 },
  ]) {
    const rate = refPhysicalSkillCritRate(c.baseCritRate, c.str);
    vectors.push(vec("crit.physical_skill", "phys-" + c.id, c, { ratePerMille: rate, critical: rate > 0 && refRollCritical(rate, c.roll) }, "f64+boolean", citations, "reference_formula_checked_against_js"));
  }
  const physDamageCases = [
    { id: "nonblow-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 15, str: 40, critRoll: 0.0005, blow: false },
    { id: "nonblow-no-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 15, str: 40, critRoll: 0.5, blow: false },
    { id: "nonblow-no-base", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 0, str: 40, critRoll: 0, blow: false },
    { id: "nonblow-crit-stats-ignored", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1.5, critDamageAdd: 609, spreadRoll: 0.5, baseCritRate: 15, str: 40, critRoll: 0.0005, blow: false },
    { id: "blow-skill-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 15, str: 20, critRoll: 0.0005, blow: true },
    { id: "blow-skill-no-crit", pAtk: 100, pAtkRnd: 10, pDef: 50, power: 50, critDamageMul: 1, critDamageAdd: 0, spreadRoll: 0.5, baseCritRate: 15, str: 20, critRoll: 0.5, blow: true },
  ];
  for (const c of physDamageCases) {
    const skillCritRate = refPhysicalSkillCritRate(c.baseCritRate, c.str);
    const critical = skillCritRate > 0 && refRollCritical(skillCritRate, c.critRoll);
    const rawDamage = c.blow
      ? refBlowFormula(c.pAtk, c.pAtkRnd, c.pDef, c.power, { critDamageMul: c.critDamageMul, critDamageAdd: c.critDamageAdd, spreadRoll: c.spreadRoll })
      : refMeleeFormula(c.pAtk, c.pAtkRnd, c.pDef, { critical: false, critDamageMul: c.critDamageMul, critDamageAdd: c.critDamageAdd, spreadRoll: c.spreadRoll, skillPower: c.power });
    const rounded = Math.round(rawDamage);
    vectors.push(vec("crit.physical_skill", "phys-damage-" + c.id, c, { damage: critical ? rounded * 2 : rounded, critical, skillCritRate }, "f64+integer", citations, "reference_formula_checked_against_js"));
  }
  // --- crit.magic: final target chancePct = casterWITfactor * 0.5 * mul + add,
  // strict roll*100 < chancePct, no armed/weapon gate and no clamp. ---
  const magicRateCases = [
    { id: "wit20-base", casterWitFactor: 1.0, mul: 1, add: 0 },
    { id: "wit20-wild-magic-x4", casterWitFactor: 1.0, mul: 4, add: 0 },
    { id: "wit20-add-10", casterWitFactor: 1.0, mul: 1, add: 10 },
    { id: "wit20-legacy-armed-same", casterWitFactor: 1.0, mul: 1, add: 0 },
    { id: "wit30-base", casterWitFactor: 1.63, mul: 1, add: 0 },
    { id: "wit30-wild-magic", casterWitFactor: 1.63, mul: 4, add: 0 },
    { id: "wit30-wild-magic-add", casterWitFactor: 1.63, mul: 4, add: 10 },
    { id: "wit40-base", casterWitFactor: 2.65, mul: 1, add: 0 },
    { id: "curse-of-abyss-0p7", casterWitFactor: 1.0, mul: 0.7, add: 0 },
    { id: "wit99-no-cap", casterWitFactor: 47.2, mul: 1, add: 0 },
    { id: "mul100-wit30", casterWitFactor: 1.63, mul: 100, add: 0 },
    { id: "add-negative-wit20", casterWitFactor: 1.0, mul: 1, add: -100 },
  ];
  for (const c of magicRateCases) {
    const v = vec("crit.magic", "magic-rate-" + c.id, c, { magicCritRate: refMagicCriticalRate(c) }, "f64", citations, "reference_formula");
    if (c.id === "wit20-legacy-armed-same") v.notes = "The armed/weapon gate of the pre-cutover per-mille formula is removed: the same WIT factor/mul/add yields the same chance with or without a weapon.";
    if (c.id === "wit99-no-cap") v.notes = "No upper clamp: WIT 99 factor 47.2 gives 23.6% (pre-cutover formula clamped the per-mille rate at 300).";
    if (c.id === "mul100-wit30") v.notes = "No upper clamp: WIT 30 factor 1.63 with mul 100 gives 81.5%.";
    if (c.id === "add-negative-wit20") v.notes = "No lower clamp: add -100 gives -99.5%.";
    vectors.push(v);
  }
  for (const c of [
    { id: "chance2-at", casterWitFactor: 1.0, mul: 4, add: 0, roll: 0.02, expectedCritical: false },
    { id: "chance2-below", casterWitFactor: 1.0, mul: 4, add: 0, roll: 0.0199, expectedCritical: true },
    { id: "chance0p5-at", casterWitFactor: 1.0, mul: 1, add: 0, roll: 0.005, expectedCritical: false },
    { id: "chance0p5-below", casterWitFactor: 1.0, mul: 1, add: 0, roll: 0.0049, expectedCritical: true },
  ]) {
    const rate = refMagicCriticalRate(c);
    const critical = refMagicCritRolls(c.casterWitFactor, c.mul, c.add, c.roll);
    if (critical !== c.expectedCritical) throw new Error("crit.magic roll expectation mismatch " + c.id);
    vectors.push(vec("crit.magic", "magic-roll-" + c.id, { casterWitFactor: c.casterWitFactor, mul: c.mul, add: c.add, roll: c.roll }, { magicCritRate: rate, critical }, "f64+boolean", citations, "reference_formula"));
  }
  for (const c of [
    { id: "magic-noncrit", casterWitFactor: 1.0, mul: 1, add: 0, mAtk: 100, power: 12, mDef: 40, critRoll: 0.5 },
    { id: "magic-crit", casterWitFactor: 1.0, mul: 1, add: 0, mAtk: 100, power: 12, mDef: 40, critRoll: 0.004 },
  ]) {
    const critical = refMagicCritRolls(c.casterWitFactor, c.mul, c.add, c.critRoll);
    const rawDamage = refMagicFormula(c.mAtk, c.power, c.mDef, { magicCritical: critical });
    vectors.push(vec("crit.magic", c.id, c, { magicCritRate: refMagicCriticalRate(c), critical, rawDamage, damage: refTruncTowardZero(rawDamage) }, "f64+integer", citations, "reference_formula"));
  }
  // --- Pinned data audits shared by crit.physical_skill, crit.magic, stats.effect_stat_keys. ---
  const skillSource = pinnedText("crates/l2-skills-core/src/skill_rules_data.rs") || "";
  const skillRules = parseSkillRuleEntries(skillSource);
  const equipSource = pinnedText("crates/l2-items-core/src/equipment_skills_data.rs") || "";
  const equipment = parseEquipmentData(equipSource);
  const weaponSa = readRepoJson("data/Items/weapon_sa.json");
  const sortedSkills = [...skillRules.entries()].sort((a, b) => a[0] - b[0]);
  const nameOf = (skillId) => ACTIVE_SKILL_NAMES.get(skillId) || "skill-" + skillId;
  const baseCritRows = [];
  for (const [skillId, attrs] of sortedSkills) {
    if (!attrs.includes("BaseCritRate")) continue;
    const m = attrs.match(/BaseCritRate, ([0-9.]+)/);
    if (!m) continue;
    baseCritRows.push({ skillId, name: nameOf(skillId), baseCritRate: Number(m[1]), skillType: skillTypeOf(attrs) });
  }
  const skillStatRows = (key) => {
    const rows = [];
    for (const [skillId, attrs] of sortedSkills) {
      const values = skillBaseStatValues(attrs, key);
      if (values.length) rows.push({ skillId, name: nameOf(skillId), skillType: skillTypeOf(attrs), values });
    }
    return rows;
  };
  const skillSituationalRows = (key) => {
    const rows = [];
    for (const [skillId, attrs] of sortedSkills) {
      const situational = skillSituationalStatRows(attrs, key);
      if (situational.length) rows.push({ skillId, name: nameOf(skillId), skillType: skillTypeOf(attrs), situational });
    }
    return rows;
  };
  const weaponSaCritAddRows = [];
  for (const [weaponId, weapon] of Object.entries(weaponSa.weapons).sort((a, b) => Number(a[0]) - Number(b[0]))) {
    const baseStats = weapon.stats || {};
    if (Object.prototype.hasOwnProperty.call(baseStats, "pCritDamageAdd")) {
      weaponSaCritAddRows.push({ weaponSelfId: Number(weaponId), name: weapon.name, kind: "unconditional", value: baseStats.pCritDamageAdd });
    }
    for (const conditional of weapon.conditionalStats || []) {
      const stats = conditional.stats || {};
      if (Object.prototype.hasOwnProperty.call(stats, "pCritDamageAdd")) {
        weaponSaCritAddRows.push({
          weaponSelfId: Number(weaponId),
          name: weapon.name,
          kind: "conditional",
          value: stats.pCritDamageAdd,
          condition: conditional.condition || null,
        });
      }
    }
  }
  const weaponSaCritAddSummary = {
    entryCount: weaponSaCritAddRows.length,
    unconditionalCount: weaponSaCritAddRows.filter((row) => row.kind === "unconditional").length,
    conditionalCount: weaponSaCritAddRows.filter((row) => row.kind === "conditional").length,
    conditionalMinEnchantLevels: [...new Set(weaponSaCritAddRows.filter((row) => row.condition?.minEnchantLevel !== undefined).map((row) => row.condition.minEnchantLevel))].sort((a, b) => a - b),
  };
  const equipmentItemsWithStat = (key) => {
    const rows = [];
    for (const [selfId, ref] of [...equipment.items.entries()].sort((a, b) => a[0] - b[0])) {
      const stats = equipment.skills.get(ref.skillId)?.get(ref.level) || {};
      if (Object.prototype.hasOwnProperty.call(stats, key)) rows.push({ itemSelfId: selfId, name: ref.name, skillId: ref.skillId, level: ref.level, value: stats[key] });
    }
    return rows;
  };
  vectors.push(vec("crit.physical_skill", "data-audit-base-crit-rate-skills", {
    source: "crates/l2-skills-core/src/skill_rules_data.rs @ b7df731ac2c00d773611f4e354ed4615398aa414",
    relation: "physicalSkillCritRate = baseCritRate * 10 * STR_mod(max(1, round(str))) when baseCritRate > 0",
  }, {
    skillCount: baseCritRows.length,
    skills: baseCritRows,
    blowSkillCountWithBaseCritRate: baseCritRows.filter((row) => row.skillType === "blow").length,
  }, "integer+data", citations, "reference_data_comparison"));
  vectors.push(vec("crit.magic", "data-audit-mcrit-rate-skills", {
    source: "crates/l2-skills-core/src/skill_rules_data.rs @ b7df731ac2c00d773611f4e354ed4615398aa414",
    relation: "final magicCritRate = casterWITfactor * 0.5 * mCritRateMul + mCritRateAdd (no armed/weapon gate, no clamp); these skill rows provide the mCritRateMul/mCritRateAdd stat inputs",
  }, {
    mCritRateMulSkillCount: skillStatRows("mCritRateMul").length,
    mCritRateMulSkills: skillStatRows("mCritRateMul"),
    mCritRateAddSkillCount: skillStatRows("mCritRateAdd").length,
  }, "integer+data", citations, "reference_data_comparison"));
  const criticalAngerWeapon = weaponSa.weapons["4681"] || {};
  // Explicit frozen C4 delta table over pinned b7df731ac skill_rules_data.rs
  // (never reads live crates/): 5 pCritDamageMul buff rules added in a90d6c5d5
  // (present at 5d3d7d5c54de9ba3ed18a79ce4c67710052a400d).
  const C4_CRIT_DAMAGE_MUL_SKILL_ADDITIONS = [
    { skillId: 4360, skillType: "effect", values: [1.25, 1.3, 1.35] },
    { skillId: 4405, skillType: "effect", values: [1.25, 1.3, 1.35] },
    { skillId: 4611, skillType: "effect", values: [1.25, 1.3, 1.35] },
    { skillId: 4646, skillType: "effect", values: [1.25, 1.3, 1.35] },
    { skillId: 4699, skillType: "effect", values: [1.15, 1.15, 1.15, 1.2, 1.2, 1.2, 1.2, 1.25, 1.25, 1.25, 1.25, 1.25, 1.25] },
  ];
  const pCritDamageMulSkills = skillStatRows("pCritDamageMul");
  for (const addition of C4_CRIT_DAMAGE_MUL_SKILL_ADDITIONS) {
    if (pCritDamageMulSkills.some((row) => row.skillId === addition.skillId)) {
      throw new Error("frozen pCritDamageMul addition already present in pinned b7df731ac snapshot for skill " + addition.skillId);
    }
    pCritDamageMulSkills.push({
      skillId: addition.skillId,
      name: nameOf(addition.skillId),
      skillType: addition.skillType,
      values: [...addition.values],
    });
  }
  pCritDamageMulSkills.sort((a, b) => a.skillId - b.skillId);
  const critStatKeyAudit = vec("stats.effect_stat_keys", "data-audit-crit-stat-keys", {
    sources: [
      "crates/l2-skills-core/src/skill_rules_data.rs @ 5d3d7d5c54de9ba3ed18a79ce4c67710052a400d",
      "crates/l2-items-core/src/equipment_skills_data.rs @ b7df731ac2c00d773611f4e354ed4615398aa414",
      "data/Items/weapon_sa.json @ b7df731ac2c00d773611f4e354ed4615398aa414",
    ],
    relation: "EffectStats multiplier keys default 1 and multiply; add keys default 0 and sum (EffectStatModifiers::apply_stat). Skill stats are base RuleAttr::Stats/StatsByLevel only; SituationalStats are listed separately because hot does not apply situational crit stats yet. Weapon SA pCritDamageAdd includes both inline unconditional stats and conditionalStats gated by minEnchantLevel.",
  }, {
    pCritDamageAddSkills: skillStatRows("pCritDamageAdd"),
    pCritDamageMulSkills,
    pCritDamageMulSituationalSkills: skillSituationalRows("pCritDamageMul"),
    mCritRateMulSkills: skillStatRows("mCritRateMul"),
    mCritRateAddSkills: skillStatRows("mCritRateAdd"),
    pCritDamageAddEquipmentItems: equipmentItemsWithStat("pCritDamageAdd"),
    pCritDamageAddWeaponSaEntries: weaponSaCritAddRows,
    pCritDamageAddWeaponSaSummary: weaponSaCritAddSummary,
    pCritDamageMulEquipmentItems: equipmentItemsWithStat("pCritDamageMul"),
    mCritRateMulEquipmentItems: equipmentItemsWithStat("mCritRateMul"),
    mCritRateAddEquipmentItems: equipmentItemsWithStat("mCritRateAdd"),
    criticalAngerWeapon: {
      itemSelfId: 4681,
      name: criticalAngerWeapon.name || null,
      passiveSkillId: criticalAngerWeapon.passive?.skillId ?? null,
      passiveLevel: criticalAngerWeapon.passive?.level ?? null,
      add: 248,
      hpHigherThan: 12,
    },
    residualUnhandledFlatMcritRateEquipmentItems: equipmentItemsWithStat("mCritRate"),
  }, "integer+data", citations, "reference_data_comparison");
  critStatKeyAudit.notes = "Base/situational skill stats are separated: skills 355/357/1348/1357 carry pCritDamageMul only in SituationalStats (355/357 front/side/behind, 1348/1357 behind), not in base Stats. weapon_sa.json pCritDamageAdd has 2 unconditional inline stats and 14 minEnchantLevel-4 conditional entries; equipment_skills_data.rs SA items are audited separately.";
  vectors.push(critStatKeyAudit);
  const aggregateCases = [
    { id: "vicious-stance-and-ring-of-baium", modifiers: [ { key: "pCritDamageMul", value: 1.15 }, { key: "pCritDamageAdd", value: 609 } ] },
    { id: "wild-magic-and-prophecy-of-water", modifiers: [ { key: "mCritRateMul", value: 4 }, { key: "mCritRateMul", value: 2 } ] },
    { id: "vicious-stance-plus-sa-critical-damage", modifiers: [ { key: "pCritDamageAdd", value: 609 }, { key: "pCritDamageAdd", value: 194.1 } ] },
    { id: "magic-mul-and-add", modifiers: [ { key: "mCritRateMul", value: 4 }, { key: "mCritRateAdd", value: 10 } ] },
  ];
  for (const c of aggregateCases) {
    let pCritDamageMul = 1, pCritDamageAdd = 0, mCritRateMul = 1, mCritRateAdd = 0;
    for (const m of c.modifiers) {
      if (m.key === "pCritDamageMul") pCritDamageMul *= m.value;
      else if (m.key === "pCritDamageAdd") pCritDamageAdd += m.value;
      else if (m.key === "mCritRateMul") mCritRateMul *= m.value;
      else if (m.key === "mCritRateAdd") mCritRateAdd += m.value;
    }
    vectors.push(vec("stats.effect_stat_keys", "stat-aggregate-" + c.id, c, { pCritDamageMul, pCritDamageAdd, mCritRateMul, mCritRateAdd }, "f64", citations, "reference_formula"));
  }
  addFile("hit-crit.json", makeFile(
    ["crit.magic", "crit.physical", "crit.physical_skill", "hit.night", "stats.effect_stat_keys"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors,
  ));
}

// ---- D3b shot stock audit and oracle vectors ----
function collectWeaponShotAudit() {
  const dir = path.join(REPO_ROOT, "data/Items/Weapons");
  const rows = new Map();
  const files = fs.readdirSync(dir).filter((n) => n.endsWith(".json")).sort();
  for (const name of files) {
    let parsed;
    try { parsed = readRepoJson("data/Items/Weapons/" + name); } catch { continue; }
    if (!Array.isArray(parsed)) continue;
    for (const row of parsed) {
      if (!row || typeof row.selfId !== "number" || rows.has(row.selfId)) continue;
      const etc = row.etc || {};
      const template = row.template || {};
      rows.set(row.selfId, {
        selfId: row.selfId,
        name: template.name || "",
        kind: template.kind || "",
        rank: shotNormalizeRank(etc.rank),
        soulshotCost: Math.max(0, Number(etc.soulshot) || 0),
        spiritshotCost: Math.max(0, Number(etc.spiritshot) || 0),
        sourcePath: "data/Items/Weapons/" + name,
      });
    }
  }
  const list = [...rows.values()].sort((a, b) => a.selfId - b.selfId);
  const countBy = (key) => {
    const out = {};
    for (const row of list) {
      const value = String(row[key]);
      out[value] = (out[value] || 0) + 1;
    }
    return out;
  };
  return {
    rows: list,
    totalWeaponRows: list.length,
    files,
    rankDistribution: countBy("rank"),
    soulshotCostDistribution: countBy("soulshotCost"),
    spiritshotCostDistribution: countBy("spiritshotCost"),
    minSoulshotCost: Math.min(...list.map((row) => row.soulshotCost)),
    minSpiritshotCost: Math.min(...list.map((row) => row.spiritshotCost)),
  };
}

function buildShots() {
  const audit = collectWeaponShotAudit();
  const vectors = [];
  for (const kind of ["soulshot", "spiritshot", "blessedSpiritshot"]) {
    for (const rank of SHOT_RANKS) {
      vectors.push(vec(
        "shot.item_grade_compatibility", `table-${kind}-${rank}`,
        { kind, rank }, { shotId: refShotIdFor(kind, rank) },
        "integer", ["l2solo-js-shot-stock"], "reference_formula_checked_against_js",
      ));
      vectors.push(vec(
        "shot.item_grade_compatibility", `compat-${kind}-${rank}-match`,
        { kind, itemId: refShotIdFor(kind, rank), rank }, { compatible: true },
        "boolean", ["l2solo-js-shot-stock"], "reference_formula_checked_against_js",
      ));
    }
  }
  const compatCases = [
    ["beginner-soulshot-none", "soulshot", 5789, "none", true],
    ["beginner-soulshot-d", "soulshot", 5789, "d", false],
    ["beginner-spiritshot-none", "spiritshot", 5790, "none", true],
    ["beginner-spiritshot-c", "spiritshot", 5790, "c", false],
    ["beginner-blessed-none", "blessedSpiritshot", 5790, "none", false],
    ["mismatch-soulshot-1835-on-d", "soulshot", 1835, "d", false],
    ["mismatch-soulshot-1463-on-c", "soulshot", 1463, "c", false],
    ["mismatch-soulshot-1467-on-a", "soulshot", 1467, "a", false],
    ["mismatch-spiritshot-2510-on-none", "spiritshot", 2510, "none", false],
    ["mismatch-spiritshot-2514-on-a", "spiritshot", 2514, "a", false],
    ["mismatch-blessed-3950-on-a", "blessedSpiritshot", 3950, "a", false],
    ["mismatch-blessed-3952-on-b", "blessedSpiritshot", 3952, "b", false],
    ["mismatch-unknown-item-1060", "soulshot", 1060, "none", false],
    ["uppercase-rank-d-match", "soulshot", 1463, "D", true],
  ];
  for (const [id, kind, itemId, rank, compatible] of compatCases) {
    const expected = { compatible: refShotCompatible(kind, itemId, rank) };
    if (expected.compatible !== compatible) throw new Error("shot compatibility reference mismatch " + id);
    vectors.push(vec(
      "shot.item_grade_compatibility", `compat-${id}`,
      { kind, itemId, rank }, expected,
      "boolean", ["l2solo-js-shot-stock"], "reference_formula_checked_against_js",
    ));
  }
  for (const itemId of [1835, 1463, 1467, 2509, 2514, 3952, 5789, 5790, 1060]) {
    vectors.push(vec(
      "shot.item_grade_compatibility", `kind-${itemId}`,
      { itemId }, { kind: refShotKindForId(itemId) },
      "integer", ["l2solo-js-shot-stock"], "reference_formula_checked_against_js",
    ));
  }
  const actionCases = [
    ["action-magic-ssboost-0", true, 0, "spiritshot"],
    ["action-magic-ssboost-1", true, 1, "spiritshot"],
    ["action-physical-ssboost-1", false, 1, "soulshot"],
    ["action-physical-ssboost-2", false, 2, "soulshot"],
    ["action-physical-ssboost-0", false, 0, null],
    ["action-physical-ssboost-negative", false, -1, null],
  ];
  for (const [id, magic, ssBoost, shotKind] of actionCases) {
    const expected = { shotKind: refActionShotKind(magic, ssBoost) };
    if (expected.shotKind !== shotKind) throw new Error("actionShotKind reference mismatch " + id);
    vectors.push(vec(
      "shot.item_grade_compatibility", id,
      { magic, ssBoost }, expected,
      "integer", ["l2solo-js-shot-stock"], "reference_formula_checked_against_js",
    ));
  }
  for (const used of [true, false]) {
    for (const rank of SHOT_RANKS) {
      vectors.push(vec(
        "shot.item_grade_compatibility", `flags-${used ? "used" : "unused"}-${rank}`,
        { usedSoulshot: used, rank }, { flags: refShotAttackFlags(used, rank) },
        "integer", ["l2solo-js-response-index"], "reference_formula",
      ));
    }
  }
  for (const selfId of [2, 69, 10, 2369, 6, 5285, 271, 4824]) {
    const row = audit.rows.find((entry) => entry.selfId === selfId);
    if (!row) throw new Error("shot weapon audit missing " + selfId);
    vectors.push(vec(
      "shot.item_grade_compatibility", `weapon-${selfId}`,
      { selfId, sourcePath: row.sourcePath },
      { rank: row.rank, soulshotCost: row.soulshotCost, spiritshotCost: row.spiritshotCost },
      "integer", ["l2solo-js-shot-stock"], "data_scan",
    ));
  }
  vectors.push(vec(
    "shot.item_grade_compatibility", "weapon-audit-totals",
    { audit: "all-weapon-templates" },
    {
      totalWeaponRows: audit.totalWeaponRows,
      minSoulshotCost: audit.minSoulshotCost,
      minSpiritshotCost: audit.minSpiritshotCost,
      rankDistribution: audit.rankDistribution,
      soulshotCostDistribution: audit.soulshotCostDistribution,
      spiritshotCostDistribution: audit.spiritshotCostDistribution,
    },
    "integer", ["l2solo-js-shot-stock"], "data_scan",
  ));
  const chargeCases = [
    ["charge-first-soulshot-10-cost2", "soulshot", 10, 2, {}, { charged: true, consumed: 2, loaded: { soulshot: true, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-first-soulshot-exact-cost", "soulshot", 2, 2, {}, { charged: true, consumed: 2, loaded: { soulshot: true, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-first-spiritshot-4-cost2", "spiritshot", 4, 2, {}, { charged: true, consumed: 2, loaded: { soulshot: false, spiritshot: true, blessedSpiritshot: false } }],
    ["charge-first-blessed-3-cost1", "blessedSpiritshot", 3, 1, {}, { charged: true, consumed: 1, loaded: { soulshot: false, spiritshot: true, blessedSpiritshot: true } }],
    ["charge-first-beginner-3-cost1", "soulshot", 3, 1, {}, { charged: true, consumed: 1, loaded: { soulshot: true, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-already-loaded-soulshot", "soulshot", 8, 2, { soulshot: true }, { charged: false, consumed: 0, loaded: { soulshot: true, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-already-loaded-spiritshot", "spiritshot", 8, 2, { spiritshot: true }, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: true, blessedSpiritshot: false } }],
    ["charge-already-loaded-blessed", "blessedSpiritshot", 8, 2, { spiritshot: true, blessedSpiritshot: true }, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: true, blessedSpiritshot: true } }],
    ["charge-insufficient-soulshot-2-cost3", "soulshot", 2, 3, {}, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-insufficient-spiritshot-2-cost3", "spiritshot", 2, 3, {}, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-zero-cost-soulshot", "soulshot", 5, 0, {}, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-zero-cost-spiritshot", "spiritshot", 5, 0, {}, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-zero-owned", "soulshot", 0, 2, {}, { charged: false, consumed: 0, loaded: { soulshot: false, spiritshot: false, blessedSpiritshot: false } }],
    ["charge-spiritshot-while-soulshot-loaded", "spiritshot", 4, 2, { soulshot: true }, { charged: true, consumed: 2, loaded: { soulshot: true, spiritshot: true, blessedSpiritshot: false } }],
    ["charge-blessed-while-soulshot-loaded", "blessedSpiritshot", 4, 2, { soulshot: true }, { charged: true, consumed: 2, loaded: { soulshot: true, spiritshot: true, blessedSpiritshot: true } }],
  ];
  for (const [id, kind, owned, cost, loaded, expected] of chargeCases) {
    const actual = refTryCharge(kind, owned, cost, loaded);
    assertClose(actual, expected, "shot " + id);
    vectors.push(vec(
      "shot.loading_consumption", id,
      { kind, owned, cost, loaded: refShotLoaded(loaded) }, expected,
      "boolean+integer", ["l2solo-js-auto-soulshot", "l2solo-js-backpack"], "reference_formula",
    ));
  }
  const meleeCases = [
    ["melee-hit-soulshot", { soulshot: true }, true],
    ["melee-miss-soulshot", { soulshot: true }, false],
    ["melee-hit-no-shot", {}, true],
    ["melee-miss-no-shot", {}, false],
    ["melee-hit-spiritshot-preserved", { soulshot: true, spiritshot: true }, true],
    ["melee-miss-spiritshot-preserved", { soulshot: true, spiritshot: true, blessedSpiritshot: true }, false],
  ];
  for (const [id, loaded, landed] of meleeCases) {
    const expected = refMeleeShotState(loaded, landed);
    vectors.push(vec(
      "shot.loading_consumption", id,
      { loaded: refShotLoaded(loaded), landed }, expected,
      "boolean", ["l2solo-js-attack"], "reference_formula",
    ));
  }
  const clearCases = [
    ["clear-cast-magic-all-loaded", true, { soulshot: true, spiritshot: true, blessedSpiritshot: true }],
    ["clear-cast-physical-all-loaded", false, { soulshot: true, spiritshot: true, blessedSpiritshot: true }],
    ["clear-cast-magic-soulshot-only", true, { soulshot: true }],
    ["clear-cast-physical-spiritshot-only", false, { spiritshot: true, blessedSpiritshot: true }],
  ];
  for (const [id, magic, loaded] of clearCases) {
    const expected = refClearShotForCast(magic, loaded);
    vectors.push(vec(
      "shot.loading_consumption", id,
      { magic, loaded: refShotLoaded(loaded) }, expected,
      "boolean", ["l2solo-js-attack", "l2solo-js-c4-skill-effects"], "reference_formula",
    ));
  }
  for (const [id, soulshot] of [["melee-mul-no-shot", false], ["melee-mul-soulshot", true]]) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { pAtk: 100, pAtkRnd: 0, pDef: 100, soulshot, rngRoll: 0 },
      { damage: refMeleeShotDamage(100, 0, 100, soulshot, 0) },
      "f64", ["l2solo-js-formulas", "lisvus-formulas-combat"], "reference_formula_checked_against_js",
    ));
  }
  for (const [id, soulshot] of [["blow-mul-no-shot", false], ["blow-mul-soulshot", true]]) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { pAtk: 500, pAtkRnd: 0, pDef: 70, power: 1000, soulshot, rngRoll: 0 },
      { damage: refBlowShotDamage(500, 0, 70, 1000, soulshot, 0) },
      "f64", ["l2solo-js-formulas", "lisvus-formulas-combat"], "reference_formula_checked_against_js",
    ));
  }
  for (const [id, spiritshot, blessedSpiritshot] of [
    ["magic-mul-none", false, false],
    ["magic-mul-spiritshot", true, false],
    ["magic-mul-blessed", true, true],
  ]) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { mAtk: 100, power: 10, mDef: 50, spiritshot, blessedSpiritshot },
      { damage: refMagicShotDamage(100, 10, 50, spiritshot, blessedSpiritshot) },
      "f64", ["l2solo-js-formulas", "lisvus-formulas-combat"], "reference_formula_checked_against_js",
    ));
  }
  for (const [id, spiritshot, blessedSpiritshot] of [
    ["heal-mul-none", false, false],
    ["heal-mul-spiritshot", true, false],
    ["heal-mul-blessed", true, true],
  ]) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { power: 100, spiritshot, blessedSpiritshot },
      { amount: refHealShotAmount(100, spiritshot, blessedSpiritshot) },
      "f64", ["l2solo-js-formulas", "l2solo-js-c4-skill-effects"], "reference_formula_checked_against_js",
    ));
  }
  for (const [id, soulshot, spiritshot, blessedSpiritshot] of [
    ["effect-land-mod-none", false, false, false],
    ["effect-land-mod-soulshot", true, false, false],
    ["effect-land-mod-spiritshot", false, true, false],
    ["effect-land-mod-blessed", true, true, true],
  ]) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { soulshot, spiritshot, blessedSpiritshot },
      { modifier: refEffectLandShotModifier(soulshot, spiritshot, blessedSpiritshot) },
      "integer", ["l2solo-js-hit-rules"], "reference_formula",
    ));
  }
  const hitCases = [
    ["cast-hit-4000-speed333-noshot", 4000, 333, true, false, false],
    ["cast-hit-4000-speed333-spiritshot", 4000, 333, true, true, false],
    ["cast-hit-4000-speed333-physical-spiritshot", 4000, 333, false, true, false],
    ["cast-hit-500-speed500-spiritshot-min500", 500, 500, true, true, false],
    ["cast-hit-400-speed500-spiritshot-no-min", 400, 500, true, true, false],
    ["cast-hit-static-4000", 4000, 333, true, true, true],
  ];
  for (const [id, baseHitTime, speed, magic, spiritshot, staticHitTime] of hitCases) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { baseHitTime, speed, magic, spiritshot, staticHitTime },
      { hitTime: refShotCastHitTime(baseHitTime, speed, magic, spiritshot, staticHitTime) },
      "f64", ["l2solo-js-formulas", "l2solo-js-attack"], "reference_formula_checked_against_js",
    ));
  }
  for (const [id, baseCoolMs, magic, spiritshot] of [
    ["cool-3000-speed333-noshot", 3000, true, false],
    ["cool-3000-speed333-spiritshot", 3000, true, true],
    ["cool-3000-speed333-physical-spiritshot", 3000, false, true],
  ]) {
    vectors.push(vec(
      "shot.damage_heal_multipliers", id,
      { baseCoolMs, speed: 333, magic, spiritshot },
      { coolTime: refShotCoolTime(baseCoolMs, 333, magic, spiritshot) },
      "integer", ["l2solo-js-attack"], "reference_formula",
    ));
  }
  // shot.cost_modifiers: weapon SA Cheap Shot bow MP cost and Miser soulshot count.
  const saData = readRepoJson("data/Items/weapon_sa.json");
  const saWeapons = saData.weapons || {};
  const cheapEntries = Object.entries(saWeapons).filter(([, w]) => w.cheapShot).map(([id, w]) => ({ selfId: Number(id), name: w.name || "", cheapShot: w.cheapShot })).sort((a, b) => a.selfId - b.selfId);
  const miserEntries = Object.entries(saWeapons).filter(([, w]) => w.miser).map(([id, w]) => ({ selfId: Number(id), name: w.name || "", miser: w.miser })).sort((a, b) => a.selfId - b.selfId);
  const costCitations = ["l2solo-js-c4-weapon-sa", "l2solo-js-weapon-sa-data", "l2solo-js-attack", "l2solo-js-backpack", "l2solo-js-shot-stock"];
  for (const [id, cheap, normalMp, roll] of [
    ["cheap-miss", { mp: 1, chance: 34 }, 10, 0.5], ["cheap-hit", { mp: 1, chance: 34 }, 10, 0.1],
    ["cheap-boundary-below", { mp: 1, chance: 34 }, 10, 0.3399], ["cheap-boundary-above", { mp: 1, chance: 34 }, 10, 0.3401],
    ["cheap-cap-normal-smaller", { mp: 5, chance: 34 }, 2, 0.1], ["cheap-zero-chance", { mp: 1, chance: 0 }, 10, 0.0],
    ["cheap-full-chance", { mp: 1, chance: 100 }, 10, 0.9999],
  ]) {
    const cost = cheap && roll * 100 < cheap.chance ? Math.min(normalMp, cheap.mp) : normalMp;
    vectors.push(vec("shot.cost_modifiers", "cheap-shot-mp-" + id, { cheapShot: cheap, normalMp, roll }, { bowMpCost: cost }, "integer", costCitations, "reference_formula"));
  }
  for (const [id, miser, normalShots, roll] of [
    ["miser-miss", { count: 1, chance: 20 }, 3, 0.5], ["miser-hit", { count: 1, chance: 20 }, 3, 0.1],
    ["miser-boundary-below", { count: 1, chance: 20 }, 3, 0.1999], ["miser-boundary-above", { count: 1, chance: 20 }, 3, 0.2001],
    ["miser-cap-normal-smaller", { count: 5, chance: 20 }, 2, 0.1], ["miser-zero-chance", { count: 1, chance: 0 }, 3, 0.0],
    ["miser-full-chance", { count: 1, chance: 100 }, 3, 0.9999],
  ]) {
    const cost = miser && roll * 100 < miser.chance ? Math.min(normalShots, miser.count) : normalShots;
    vectors.push(vec("shot.cost_modifiers", "miser-soulshot-" + id, { miser, normalShots, roll }, { soulshotCost: cost }, "integer", costCitations, "reference_formula"));
  }
  for (const [normalMp, cheap] of [[10, { mp: 1, chance: 34 }], [10, { mp: 20, chance: 50 }], [5, { mp: 1, chance: 100 }], [10, { mp: 1, chance: 0 }]]) {
    const expected = normalMp - (cheap.chance / 100) * (normalMp - Math.min(normalMp, cheap.mp));
    vectors.push(vec("shot.cost_modifiers", "miser-expected-mp-" + normalMp + "-" + cheap.mp + "-" + cheap.chance, { normalMp, cheapShot: cheap }, { expectedBowMp: expected }, "f64", costCitations, "reference_formula"));
  }
  vectors.push(vec("shot.cost_modifiers", "shot-cost-audit", { audit: "weapon_sa cost fields" }, { cheapShotEntries: cheapEntries, miserEntries, cheapShotCount: cheapEntries.length, miserCount: miserEntries.length }, "integer+data", costCitations, "data_scan"));
  addFile("shots.json", makeFile(
    ["shot.item_grade_compatibility", "shot.loading_consumption", "shot.damage_heal_multipliers", "shot.cost_modifiers"],
    {
      generator: "verification/c4/gen-oracle-vectors.mjs",
      referenceCommit: JS_REF_COMMIT,
      methods: ["reference_formula", "reference_formula_checked_against_js", "data_scan", "reference_data_comparison"],
      citationIds: [],
      shotWeaponAudit: {
        totalWeaponRows: audit.totalWeaponRows,
        sourceFiles: audit.files,
        rankDistribution: audit.rankDistribution,
        soulshotCostDistribution: audit.soulshotCostDistribution,
        spiritshotCostDistribution: audit.spiritshotCostDistribution,
        minSoulshotCost: audit.minSoulshotCost,
        minSpiritshotCost: audit.minSpiritshotCost,
        examples: [2, 69, 10, 2369, 6, 5285, 271, 4824].map((selfId) => {
          const row = audit.rows.find((entry) => entry.selfId === selfId);
          return { selfId: row.selfId, name: row.name, kind: row.kind, rank: row.rank, soulshotCost: row.soulshotCost, spiritshotCost: row.spiritshotCost, sourcePath: row.sourcePath };
        }),
      },
    },
    vectors,
  ));
}

function buildDropsDeepBlue() {
  const citations = ["l2solo-js-progression-rates", "l2solo-js-npc-rewards", "l2solo-js-npc-received-hit", "lisvus-attackable"];
  const vectors = [];
  // Deep Blue rule matrix: gap thresholds, penalty, /3 multiplier and 0.0001% floor.
  const ruleCases = [
    { id: "gap-00-same-level", npcLevel: 10, killerLevel: 10, attackerLevels: [] },
    { id: "gap-08-inactive-boundary", npcLevel: 10, killerLevel: 18, attackerLevels: [] },
    { id: "gap-09-active-boundary", npcLevel: 10, killerLevel: 19, attackerLevels: [] },
    { id: "gap-10", npcLevel: 10, killerLevel: 20, attackerLevels: [] },
    { id: "gap-11", npcLevel: 10, killerLevel: 21, attackerLevels: [] },
    { id: "gap-18", npcLevel: 10, killerLevel: 28, attackerLevels: [] },
    { id: "gap-19-last-active-step", npcLevel: 10, killerLevel: 29, attackerLevels: [] },
    { id: "gap-20-zero-multiplier", npcLevel: 10, killerLevel: 30, attackerLevels: [] },
    { id: "gap-30-zero-multiplier", npcLevel: 10, killerLevel: 40, attackerLevels: [] },
    { id: "gap-negative-inactive", npcLevel: 20, killerLevel: 10, attackerLevels: [] },
    { id: "npc-level-zero-inactive", npcLevel: 0, killerLevel: 20, attackerLevels: [] },
    { id: "fractional-levels-gap-9", npcLevel: 10.5, killerLevel: 19.5, attackerLevels: [] },
    { id: "killer-missing-null", npcLevel: 10, killerLevel: null, attackerLevels: [] },
    { id: "killer-missing-attacker-present", npcLevel: 10, killerLevel: null, attackerLevels: [20] },
    { id: "invalid-levels-ignored", npcLevel: 10, killerLevel: 10, attackerLevels: [0, -5, 12, 22, 3] },
    { id: "multi-non-last-higher", npcLevel: 10, killerLevel: 10, attackerLevels: [20] },
    { id: "multi-non-last-higher-unsorted", npcLevel: 10, killerLevel: 11, attackerLevels: [12, 25, 14] },
    { id: "multi-killer-highest", npcLevel: 10, killerLevel: 25, attackerLevels: [10, 12] },
    { id: "multi-last-recorded-high", npcLevel: 10, killerLevel: 25, attackerLevels: [19] },
    { id: "multi-boundary-collapses-to-8", npcLevel: 10, killerLevel: 17, attackerLevels: [18, 15] },
    { id: "multi-boundary-9", npcLevel: 10, killerLevel: 17, attackerLevels: [19, 15] },
    { id: "multi-duplicate-levels", npcLevel: 10, killerLevel: 19, attackerLevels: [19, 19, 19] },
    { id: "summon-or-pet-attacker-level-high", npcLevel: 10, killerLevel: 10, attackerLevels: [12, 30] },
  ];
  for (const c of ruleCases) {
    const expected = refDeepBlueRule(c.npcLevel, c.killerLevel, c.attackerLevels);
    const inputs = { npcLevel: c.npcLevel, killerLevel: c.killerLevel, attackerLevels: c.attackerLevels };
    const vector = vec("drop.deep_blue", c.id, inputs, expected, "f64+integer", citations, "reference_formula_checked_against_js");
    if (c.id === "multi-non-last-higher") {
      vector.notes = "D2-2 parity case: the last hitter is L10 (gap 0) but a L20 attacker damaged the NPC first, so JS deepBlueRule sees gap 10 -> 18% penalty. Native normal drops now use the recorded highest attacker level like JS; before the D2a fix only the last-hit killer level was passed.";
    }
    if (c.id === "multi-boundary-collapses-to-8") {
      vector.notes = "Highest recorded level 18 gives gap 8 (< 9), so Deep Blue stays inactive even though a lower killer level was used for the final blow.";
    }
    vectors.push(vector);
  }
  const adenaGroup = (overall = 100) => ({ overall, epic: false, items: [{ selfId: 57, chance: 100, min: 10, max: 10 }] });
  const itemGroup = (overall = 100) => ({ overall, epic: false, items: [{ selfId: 1060, chance: 100, min: 1, max: 1 }] });
  const chanceCases = [
    { id: "adena-x1-gap10-hit", general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: adenaGroup(100), rngRoll: 0.2, kind: "drop" },
    { id: "adena-x1-gap10-miss", general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: adenaGroup(100), rngRoll: 0.3, kind: "drop" },
    { id: "adena-x10-gap10-preset-cancels", general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: adenaGroup(100), rngRoll: 0.2, kind: "drop" },
    { id: "item-x10-gap10-multiplied-by-preset", general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: itemGroup(100), rngRoll: 0.9, kind: "drop" },
    { id: "adena-rate2-drop2-gap10", general: { adenaRate: 2, dropChanceRate: 2 }, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: adenaGroup(100), rngRoll: 0.2, kind: "drop" },
    { id: "adena-rate2-drop0-gap10-min-chance-hit", general: { adenaRate: 2, dropChanceRate: 0 }, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: adenaGroup(100), rngRoll: 0, kind: "drop" },
    { id: "adena-rate2-drop0-gap10-min-chance-miss", general: { adenaRate: 2, dropChanceRate: 0 }, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: adenaGroup(100), rngRoll: 0.000002, kind: "drop" },
    { id: "item-rate0-gap10-min-chance-miss", general: { dropChanceRate: 0 }, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: itemGroup(100), rngRoll: 0.5, kind: "drop" },
    { id: "item-x1-gap10-hit", general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: itemGroup(100), rngRoll: 0.2, kind: "drop" },
    { id: "item-x1-gap10-miss", general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], group: itemGroup(100), rngRoll: 0.3, kind: "drop" },
    { id: "item-x10-gap8-inactive", general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 18, attackerLevels: [], group: itemGroup(100), rngRoll: 0.9, kind: "drop" },
    { id: "adena-x1-gap8-inactive", general: {}, npcLevel: 10, killerLevel: 18, attackerLevels: [], group: adenaGroup(100), rngRoll: 0.9, kind: "drop" },
    { id: "multi-attacker-adena-x1", general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [20], group: adenaGroup(100), rngRoll: 0.2, kind: "drop" },
  ];
  for (const c of chanceCases) {
    const profile = refBuildProfile(null, c.general);
    const context = { npcLevel: c.npcLevel, killerLevel: c.killerLevel, attackerLevels: c.attackerLevels };
    const roll = refRewardGroupRoll(c.group, c.kind, profile, context, () => c.rngRoll);
    const expected = {
      chance: roll.chance,
      hit: roll.hit,
      amountMultiplier: roll.amountMultiplier,
      itemRate: roll.itemRate,
      deepBlue: {
        active: roll.rule.active,
        penaltyPercent: roll.rule.penaltyPercent,
        chanceMultiplier: roll.rule.chanceMultiplier,
        minimumChance: roll.rule.minimumChance,
      },
    };
    const inputs = { npcLevel: c.npcLevel, killerLevel: c.killerLevel, attackerLevels: c.attackerLevels, general: c.general, group: c.group, kind: c.kind, rngRoll: c.rngRoll };
    const vector = vec("drop.deep_blue", c.id, inputs, expected, "f64", citations, "reference_formula_checked_against_js");
    if (c.id === "adena-x10-gap10-preset-cancels") {
      vector.notes = "Adena normalization: x10 gives adenaRate=dropRate=10, so the active Deep Blue Adena rate is 10 * multiplier / 10 = multiplier; the preset does not cancel the retail penalty.";
    }
    if (c.id === "adena-rate2-drop0-gap10-min-chance-hit") {
      vector.notes = "Adena path divides by the drop rate; when drop rate is 0 the rate becomes 0 and the active Deep Blue 0.0001% minimum chance is the only hit chance. overall=100 still multiplies the base rate for amountMultiplier.";
    }
    vectors.push(vector);
  }
  addFile("drops-deep-blue.json", makeFile(["drop.deep_blue"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildDropsRoll() {
  const citations = ["l2solo-js-progression-rates", "l2solo-js-npc-rewards", "lisvus-attackable"];
  const vectors = [];
  const adenaGroup = { overall: 100, epic: false, items: [{ selfId: 57, chance: 100, min: 1, max: 1 }] };
  const itemGroup = { overall: 100, epic: false, items: [{ selfId: 1060, chance: 100, min: 1, max: 1 }] };
  const epicItemGroup = { overall: 100, epic: true, items: [{ selfId: 6660, chance: 100, min: 1, max: 1 }] };
  const epicAdenaGroup = { overall: 100, epic: true, items: [{ selfId: 57, chance: 100, min: 1, max: 1 }] };
  const rateCases = [
    { id: "drop-item-x1", group: itemGroup, kind: "drop", general: {} },
    { id: "drop-adena-x1", group: adenaGroup, kind: "drop", general: {} },
    { id: "spoil-adena-x1", group: adenaGroup, kind: "spoil", general: {} },
    { id: "drop-item-x10", group: itemGroup, kind: "drop", general: { progressionPreset: "x10" } },
    { id: "spoil-item-x10", group: itemGroup, kind: "spoil", general: { progressionPreset: "x10" } },
    { id: "spoil-explicit-rate-x10", group: itemGroup, kind: "spoil", general: { progressionPreset: "x10", dropChanceRate: 5, spoilRate: 7 } },
    { id: "spoil-rate-fallback-drop-x10", group: itemGroup, kind: "spoil", general: { progressionPreset: "x10", dropChanceRate: 5 } },
    { id: "epic-item-x10-independent", group: epicItemGroup, kind: "drop", general: { progressionPreset: "x10" } },
    { id: "epic-item-explicit-rate", group: epicItemGroup, kind: "drop", general: { progressionPreset: "x10", epicDropChanceRate: 2.5 } },
    { id: "epic-ignored-for-spoil-kind", group: epicItemGroup, kind: "spoil", general: { progressionPreset: "x10" } },
    { id: "epic-adena-drop-epic-wins", group: epicAdenaGroup, kind: "drop", general: { progressionPreset: "x10", epicDropChanceRate: 2.5 } },
    { id: "epic-adena-spoil-adena-wins", group: epicAdenaGroup, kind: "spoil", general: { progressionPreset: "x10", epicDropChanceRate: 2.5 } },
    { id: "zero-rates", group: itemGroup, kind: "drop", general: { adenaRate: 0, dropChanceRate: 0, spoilRate: 0, epicDropChanceRate: 0 } },
    { id: "zero-adena-rate", group: adenaGroup, kind: "drop", general: { adenaRate: 0 } },
    { id: "invalid-values-fallback", group: itemGroup, kind: "drop", general: { progressionPreset: "x10", adenaRate: -1, dropChanceRate: "bad", spoilRate: null, epicDropChanceRate: -5 } },
    { id: "custom-rates-x1", group: itemGroup, kind: "spoil", general: { adenaRate: 3, dropChanceRate: 5, spoilRate: 7, epicDropChanceRate: 2.5 } },
    { id: "preset-x50-defaults", group: itemGroup, kind: "drop", general: { progressionPreset: "x50" } },
    { id: "adena-group-with-two-items", group: { overall: 100, epic: false, items: [{ selfId: 1060, chance: 50, min: 1, max: 1 }, { selfId: 57, chance: 50, min: 1, max: 1 }] }, kind: "drop", general: { progressionPreset: "x10", adenaRate: 4 } },
  ];
  for (const c of rateCases) {
    const profile = refBuildProfile(null, c.general);
    const expected = { rate: refDropGroupRate(c.group, c.kind, profile) };
    const inputs = { group: c.group, kind: c.kind, general: c.general };
    vectors.push(vec("drop.group_rate", c.id, inputs, expected, "f64", citations, "reference_formula_checked_against_js"));
  }
  const chanceCases = [
    { id: "overall0-inactive-miss", group: { overall: 0, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0 },
    { id: "overall0-deep-blue-min-chance-hit", group: { overall: 0, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], rngRoll: 0 },
    { id: "overall100-max-roll-hit", group: { overall: 100, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.999999 },
    { id: "overall1-tie-hit", group: { overall: 1, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.01 },
    { id: "overall1-just-above-miss", group: { overall: 1, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.010001 },
    { id: "overall50-tie-hit", group: { overall: 50, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.5 },
    { id: "overall50-just-above-miss", group: { overall: 50, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.500001 },
    { id: "overall50-x10-item-clamped-100", group: { overall: 50, items: [{ selfId: 1060, chance: 100 }] }, general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.999 },
    { id: "overall200-yield-chance-100", group: { overall: 200, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.999 },
    { id: "overall150-chance-100", group: { overall: 150, items: [{ selfId: 1060, chance: 100 }] }, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.999 },
    { id: "epic-item-x10-rate2-clamped", group: { overall: 100, epic: true, items: [{ selfId: 6660, chance: 100 }] }, general: { progressionPreset: "x10", epicDropChanceRate: 2 }, npcLevel: 10, killerLevel: 10, attackerLevels: [], rngRoll: 0.999 },
    { id: "adena-x10-gap10-tie-hit", group: adenaGroup, general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 20, attackerLevels: [], rngRoll: 0.273333 },
    { id: "adena-x10-gap10-miss", group: adenaGroup, general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 20, attackerLevels: [], rngRoll: 0.2734 },
    { id: "item-x10-gap10-clamped", group: itemGroup, general: { progressionPreset: "x10" }, npcLevel: 10, killerLevel: 20, attackerLevels: [], rngRoll: 0.999 },
    { id: "item-x1-gap10-hit", group: itemGroup, general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], rngRoll: 0.2733 },
    { id: "item-x1-gap10-miss", group: itemGroup, general: {}, npcLevel: 10, killerLevel: 20, attackerLevels: [], rngRoll: 0.2734 },
    { id: "multi-attacker-gap10", group: itemGroup, general: {}, npcLevel: 10, killerLevel: 10, attackerLevels: [20], rngRoll: 0.2734 },
  ];
  for (const c of chanceCases) {
    const profile = refBuildProfile(null, c.general);
    const context = { npcLevel: c.npcLevel, killerLevel: c.killerLevel, attackerLevels: c.attackerLevels };
    const group = { ...c.group };
    const kind = "drop";
    const roll = refRewardGroupRoll(group, kind, profile, context, () => c.rngRoll);
    const expected = {
      chance: roll.chance,
      hit: roll.hit,
      amountMultiplier: roll.amountMultiplier,
      itemRate: roll.itemRate,
      deepBlue: {
        active: roll.rule.active,
        penaltyPercent: roll.rule.penaltyPercent,
        chanceMultiplier: roll.rule.chanceMultiplier,
        minimumChance: roll.rule.minimumChance,
      },
    };
    const inputs = { group: c.group, kind, general: c.general, npcLevel: c.npcLevel, killerLevel: c.killerLevel, attackerLevels: c.attackerLevels, rngRoll: c.rngRoll };
    const vector = vec("drop.chance_roll", c.id, inputs, expected, "f64", citations, "reference_formula_checked_against_js");
    if (c.id === "overall0-deep-blue-min-chance-hit") {
      vector.notes = "JS rollGroup computes chance = min(100, max(minimumChance, 0)) = 0.0001 even for overall 0 while Deep Blue is active, so a 0 overall group can still land at the minimum-chance floor with a 0 roll.";
    }
    vectors.push(vector);
  }
  // Item selection: weighted partition, 100 weight cap, zero-weight filtering, duplicates and null cases.
  const selectionCases = [
    { id: "equal-weights-roll0", group: { overall: 100, items: [{ selfId: 1060, chance: 50 }, { selfId: 1061, chance: 50 }] }, itemRate: 1, rngRoll: 0 },
    { id: "equal-weights-quarter", group: { overall: 100, items: [{ selfId: 1060, chance: 50 }, { selfId: 1061, chance: 50 }] }, itemRate: 1, rngRoll: 0.25 },
    { id: "equal-weights-tie-boundary", group: { overall: 100, items: [{ selfId: 1060, chance: 50 }, { selfId: 1061, chance: 50 }] }, itemRate: 1, rngRoll: 0.5 },
    { id: "equal-weights-last", group: { overall: 100, items: [{ selfId: 1060, chance: 50 }, { selfId: 1061, chance: 50 }] }, itemRate: 1, rngRoll: 0.999 },
    { id: "weights-10-20-70-first", group: { overall: 100, items: [{ selfId: 1060, chance: 10 }, { selfId: 1061, chance: 20 }, { selfId: 1062, chance: 70 }] }, itemRate: 1, rngRoll: 0.05 },
    { id: "weights-10-20-70-second-boundary", group: { overall: 100, items: [{ selfId: 1060, chance: 10 }, { selfId: 1061, chance: 20 }, { selfId: 1062, chance: 70 }] }, itemRate: 1, rngRoll: 0.3 },
    { id: "weights-10-20-70-third", group: { overall: 100, items: [{ selfId: 1060, chance: 10 }, { selfId: 1061, chance: 20 }, { selfId: 1062, chance: 70 }] }, itemRate: 1, rngRoll: 0.999 },
    { id: "cap-100-first", group: { overall: 200, items: [{ selfId: 1060, chance: 50 }, { selfId: 1061, chance: 100 }] }, itemRate: 1, rngRoll: 0.499 },
    { id: "cap-100-boundary", group: { overall: 200, items: [{ selfId: 1060, chance: 50 }, { selfId: 1061, chance: 100 }] }, itemRate: 1, rngRoll: 0.5 },
    { id: "cap-100-item-rate2", group: { overall: 100, items: [{ selfId: 1060, chance: 100 }, { selfId: 1061, chance: 100 }] }, itemRate: 2, rngRoll: 0.75 },
    { id: "zero-weight-filter-first-positive", group: { overall: 100, items: [{ selfId: 1060, chance: 0 }, { selfId: 1061, chance: 50 }, { selfId: 1062, chance: 50 }] }, itemRate: 1, rngRoll: 0 },
    { id: "zero-weight-filter-last", group: { overall: 100, items: [{ selfId: 1060, chance: 0 }, { selfId: 1061, chance: 50 }, { selfId: 1062, chance: 50 }] }, itemRate: 1, rngRoll: 0.999 },
    { id: "all-zero-overall-null", group: { overall: 0, items: [{ selfId: 1060, chance: 100 }] }, itemRate: 1, rngRoll: 0.5 },
    { id: "all-zero-item-chance-null", group: { overall: 100, items: [{ selfId: 1060, chance: 0 }, { selfId: 1061, chance: 0 }] }, itemRate: 1, rngRoll: 0.5 },
    { id: "item-rate-zero-null", group: { overall: 100, items: [{ selfId: 1060, chance: 100 }] }, itemRate: 0, rngRoll: 0.5 },
    { id: "duplicate-item-ids-first", group: { overall: 100, items: [{ selfId: 1060, chance: 50 }, { selfId: 1060, chance: 50 }] }, itemRate: 1, rngRoll: 0.25 },
    { id: "duplicate-item-ids-second", group: { overall: 100, items: [{ selfId: 1060, chance: 50 }, { selfId: 1060, chance: 50 }] }, itemRate: 1, rngRoll: 0.75 },
    { id: "single-item-any-roll", group: { overall: 100, items: [{ selfId: 1060, chance: 100 }] }, itemRate: 1, rngRoll: 0.999 },
    { id: "fractional-weights-boundary", group: { overall: 50, items: [{ selfId: 1060, chance: 33 }, { selfId: 1061, chance: 67 }] }, itemRate: 1, rngRoll: 0.33 },
    { id: "fractional-weights-just-below", group: { overall: 50, items: [{ selfId: 1060, chance: 33 }, { selfId: 1061, chance: 67 }] }, itemRate: 1, rngRoll: 0.329 },
    { id: "base-chance-capped-weight", group: { overall: 150, items: [{ selfId: 1060, chance: 100 }, { selfId: 1061, chance: 50 }] }, itemRate: 1, rngRoll: 0.5 },
  ];
  for (const c of selectionCases) {
    const expected = refSelectDropItem(c.group, c.itemRate, () => c.rngRoll);
    const inputs = { group: c.group, itemRate: c.itemRate, rngRoll: c.rngRoll };
    const vector = vec("drop.item_selection", c.id, inputs, expected, "f64+integer", citations, "reference_formula_checked_against_js");
    if (c.id === "all-zero-overall-null" || c.id === "all-zero-item-chance-null" || c.id === "item-rate-zero-null") {
      vector.notes = "total <= 0 selects nothing and consumes no selection RNG draw (rngDraws 0).";
    }
    vectors.push(vector);
  }
  // Amount roll: guaranteed 100% repeats, remainder roll, min==max draw skip and max(1, amount).
  const amountCases = [
    { id: "base-guaranteed-1", item: { selfId: 1060, min: 7, max: 7 }, overall: 100, itemRate: 1, rngs: [0.5] },
    { id: "x2-guaranteed-2", item: { selfId: 1060, min: 7, max: 7 }, overall: 100, itemRate: 2, rngs: [0.5] },
    { id: "range-draw", item: { selfId: 1060, chance: 50, min: 3, max: 5 }, overall: 100, itemRate: 2, rngs: [0.5, 0.5] },
    { id: "remainder-hit-2-repeats", item: { selfId: 1060, min: 2, max: 5 }, overall: 100, itemRate: 1.5, rngs: [0.4, 0.5, 0.75] },
    { id: "remainder-miss-1-repeat", item: { selfId: 1060, min: 2, max: 5 }, overall: 100, itemRate: 1.5, rngs: [0.5, 0.5] },
    { id: "guaranteed-2-range", item: { selfId: 1060, min: 1, max: 3 }, overall: 200, itemRate: 1, rngs: [0.5, 0, 0.5] },
    { id: "min-eq-max-guaranteed-2", item: { selfId: 1060, min: 2, max: 2 }, overall: 200, itemRate: 1, rngs: [0.5] },
    { id: "item-rate-zero-keeps-max100", item: { selfId: 1060, min: 4, max: 4 }, overall: 100, itemRate: 0, rngs: [0.5] },
    { id: "overall-zero-keeps-max100", item: { selfId: 1060, min: 5, max: 5 }, overall: 0, itemRate: 1, rngs: [0.5] },
    { id: "min-zero-max-zero-returns-1", item: { selfId: 1060, min: 0, max: 0 }, overall: 100, itemRate: 1, rngs: [0.5] },
    { id: "min-zero-max-range", item: { selfId: 1060, min: 0, max: 2 }, overall: 100, itemRate: 1, rngs: [0.5, 0.5] },
    { id: "fractional-min-max-floors", item: { selfId: 1060, min: 2.9, max: 5.9 }, overall: 100, itemRate: 1, rngs: [0.5, 0.75] },
    { id: "overall-150-remainder-hit", item: { selfId: 1060, min: 1, max: 1 }, overall: 150, itemRate: 1, rngs: [0.4] },
    { id: "overall-150-remainder-miss", item: { selfId: 1060, min: 1, max: 1 }, overall: 150, itemRate: 1, rngs: [0.5] },
    { id: "overall-100-chance-33", item: { selfId: 1060, chance: 33, min: 5, max: 5 }, overall: 100, itemRate: 1, rngs: [0.5] },
    { id: "range-upper-endpoint", item: { selfId: 1060, min: 1, max: 3 }, overall: 100, itemRate: 1, rngs: [0.5, 0.999] },
    { id: "x50-overall-100-guaranteed-50", item: { selfId: 1060, min: 1, max: 1 }, overall: 100, itemRate: 50, rngs: [0.5] },
  ];
  for (const c of amountCases) {
    const group = { overall: c.overall, items: [c.item] };
    const expected = refRollDropAmount(group, c.item, c.itemRate, (() => { let i = 0; return () => c.rngs[i++] ?? 0; })());
    const inputs = { group, itemIndex: 0, itemRate: c.itemRate, rngs: c.rngs };
    const vector = vec("drop.amount_roll", c.id, inputs, expected, "f64+integer", citations, "reference_formula_checked_against_js");
    if (c.id === "item-rate-zero-keeps-max100" || c.id === "overall-zero-keeps-max100") {
      vector.notes = "dropAmountPlan clamps scaledChance to at least 100, so one guaranteed repeat and the remainder RNG draw are kept regardless of itemRate/overall.";
    }
    if (c.id === "min-zero-max-zero-returns-1") {
      vector.notes = "dropAmountBounds allows min=max=0; rollDropAmount still returns max(1, amount) = 1.";
    }
    vectors.push(vector);
  }
  addFile("drops-roll.json", makeFile(["drop.group_rate", "drop.chance_roll", "drop.item_selection", "drop.amount_roll"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildSpoil() {
  const citations = ["l2solo-js-progression-rates", "l2solo-js-spoil-sweep", "l2solo-js-npc-rewards", "lisvus-attackable"];
  const vectors = [];
  const planCases = [
    { id: "x1-100pct", overall: 100, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "x1-50pct-range", overall: 100, item: { selfId: 1864, chance: 50, min: 2, max: 5 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "x1-100pct-range", overall: 100, item: { selfId: 1864, chance: 100, min: 2, max: 5 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "overall-200-guaranteed-2", overall: 200, item: { selfId: 1864, chance: 100, min: 2, max: 3 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "overall-150-half-remainder", overall: 150, item: { selfId: 1864, chance: 100, min: 2, max: 5 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "spoil-rate-2", overall: 100, item: { selfId: 1864, chance: 30, min: 1, max: 2 }, general: { spoilRate: 2 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "rounding-tie-3125-rounds-up", overall: 100, item: { selfId: 1864, chance: 0.25, min: 1, max: 3 }, general: { spoilRate: 0.125 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "rounding-tie-15625-rounds-down", overall: 100, item: { selfId: 1864, chance: 0.25, min: 1, max: 3 }, general: { spoilRate: 0.0625 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "rounding-tie-9375-rounds-up", overall: 100, item: { selfId: 1864, chance: 0.25, min: 1, max: 3 }, general: { spoilRate: 0.375 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "floor-0001-below-half-unit", overall: 100, item: { selfId: 1864, chance: 0.01, min: 1, max: 1 }, general: { spoilRate: 0.001 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "deep-blue-gap10-item", overall: 100, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: {}, context: { npcLevel: 10, killerLevel: 20, attackerLevels: [] } },
    { id: "deep-blue-gap10-adena-x10", overall: 100, item: { selfId: 57, chance: 100, min: 10, max: 10 }, general: { progressionPreset: "x10" }, context: { npcLevel: 10, killerLevel: 20, attackerLevels: [] } },
    { id: "deep-blue-gap8-inactive", overall: 100, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: {}, context: { npcLevel: 10, killerLevel: 18, attackerLevels: [] } },
    { id: "deep-blue-multi-attacker", overall: 100, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [20] } },
    { id: "base-rate-zero", overall: 100, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: { spoilRate: 0 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "base-chance-zero-overall0", overall: 0, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "item-chance-zero", overall: 100, item: { selfId: 1864, chance: 0, min: 1, max: 1 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "min-max-zero-clamp", overall: 100, item: { selfId: 1864, chance: 100, min: 0, max: 0 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "min-gt-max-clamp", overall: 100, item: { selfId: 1864, chance: 100, min: 5, max: 0 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "fractional-min-max-floor", overall: 100, item: { selfId: 1864, chance: 100, min: 2.9, max: 5.9 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "min-zero-max-3", overall: 100, item: { selfId: 1864, chance: 100, min: 0, max: 3 }, general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "high-rate-1005", overall: 100, item: { selfId: 1864, chance: 100, min: 2, max: 3 }, general: { spoilRate: 1.005 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
    { id: "x50-100pct-guaranteed-50", overall: 100, item: { selfId: 1864, chance: 100, min: 1, max: 1 }, general: { progressionPreset: "x50" }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] } },
  ];
  for (const c of planCases) {
    const group = { overall: c.overall, items: [c.item] };
    const profile = refBuildProfile(null, c.general);
    const plan = refSpoilItemPlan(group, c.item, profile, c.context);
    const expected = { min: plan.min, max: plan.max, guaranteed: plan.guaranteed, remainder: plan.remainder, chance: plan.chance, expectedYield: plan.expectedYield, minAmount: plan.minAmount, maxAmount: plan.maxAmount };
    const inputs = { mode: "plan", overall: c.overall, item: c.item, general: c.general, context: c.context };
    const vector = vec("spoil.chance_and_amount", c.id, inputs, expected, "f64+integer", citations, "reference_formula_checked_against_js");
    if (c.id === "rounding-tie-3125-rounds-up" || c.id === "rounding-tie-15625-rounds-down" || c.id === "rounding-tie-9375-rounds-up") {
      vector.notes = "4-decimal round-half-up: exact 1e-4% units x.5 round toward +infinity; 312.5 -> 313, 937.5 -> 938, 156.25 -> 156.";
    }
    if (c.id === "deep-blue-gap10-adena-x10") {
      vector.notes = "Deep Blue spoil Adena path: base rate is the Adena rate (10 at x10), then multiplied by the penalty and divided by drop rate 10, so the preset cancels and the retail penalty remains.";
    }
    vectors.push(vector);
  }
  const rollCases = [
    { id: "two-guaranteed-min-eq-max", overall: 100, items: [{ selfId: 1864, chance: 100, min: 1, max: 1 }, { selfId: 1865, chance: 100, min: 2, max: 2 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.9, 0.9] },
    { id: "remainder-hit-range", overall: 100, items: [{ selfId: 1864, chance: 50, min: 2, max: 5 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.4, 0.5] },
    { id: "remainder-miss", overall: 100, items: [{ selfId: 1864, chance: 50, min: 2, max: 5 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.5, 0.5] },
    { id: "high-rate-combined-range-and-remainder", overall: 150, items: [{ selfId: 1864, chance: 100, min: 2, max: 3 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.1, 0.4, 0.9] },
    { id: "high-rate-combined-range-remainder-miss", overall: 150, items: [{ selfId: 1864, chance: 100, min: 2, max: 3 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.9, 0.5] },
    { id: "deep-blue-gap10-miss", overall: 100, items: [{ selfId: 1864, chance: 100, min: 1, max: 1 }], general: {}, context: { npcLevel: 10, killerLevel: 20, attackerLevels: [] }, rngs: [0.3] },
    { id: "deep-blue-gap10-hit", overall: 100, items: [{ selfId: 1864, chance: 100, min: 1, max: 1 }], general: {}, context: { npcLevel: 10, killerLevel: 20, attackerLevels: [] }, rngs: [0.2] },
    { id: "deep-blue-adena-x10", overall: 100, items: [{ selfId: 57, chance: 100, min: 10, max: 10 }], general: { progressionPreset: "x10" }, context: { npcLevel: 10, killerLevel: 20, attackerLevels: [] }, rngs: [0.2] },
    { id: "roll-deep-blue-gap8-inactive", overall: 100, items: [{ selfId: 1864, chance: 100, min: 1, max: 1 }], general: {}, context: { npcLevel: 10, killerLevel: 18, attackerLevels: [] }, rngs: [0.9] },
    { id: "multi-row-independent", overall: 100, items: [{ selfId: 1864, chance: 50, min: 2, max: 5 }, { selfId: 1865, chance: 100, min: 1, max: 1 }, { selfId: 1866, chance: 0, min: 1, max: 1 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.4, 0.5, 0.9, 0.9] },
    { id: "min-max-zero-clamp-roll", overall: 100, items: [{ selfId: 1864, chance: 100, min: 0, max: 0 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.9] },
    { id: "rounding-tie-plan-roll", overall: 100, items: [{ selfId: 1864, chance: 0.25, min: 3, max: 7 }], general: { spoilRate: 0.125 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.03, 0.5] },
    { id: "roll-item-chance-zero", overall: 100, items: [{ selfId: 1864, chance: 0, min: 1, max: 1 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.9] },
    { id: "zero-base-rate", overall: 100, items: [{ selfId: 1864, chance: 100, min: 1, max: 1 }], general: { spoilRate: 0 }, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.9] },
    { id: "two-rows-guaranteed-and-range", overall: 100, items: [{ selfId: 1864, chance: 100, min: 1, max: 2 }, { selfId: 1865, chance: 50, min: 2, max: 4 }], general: {}, context: { npcLevel: 10, killerLevel: 10, attackerLevels: [] }, rngs: [0.5, 0.9, 0.4, 0.5] },
  ];
  for (const c of rollCases) {
    const group = { overall: c.overall, items: c.items };
    const profile = refBuildProfile(null, c.general);
    let idx = 0;
    const expected = refRollSpoilGroup(group, profile, c.context, () => c.rngs[idx++] ?? 0);
    const inputs = { mode: "roll", overall: c.overall, items: c.items, general: c.general, context: c.context, rngs: c.rngs };
    const vector = vec("spoil.chance_and_amount", c.id, inputs, expected, "f64+integer", citations, "reference_formula_checked_against_js");
    if (c.id === "remainder-miss") {
      vector.notes = "The remainder roll is consumed for every spoil row; a miss adds no base draw and the row is omitted from landed rewards.";
    }
    vectors.push(vector);
  }
  addFile("spoil.json", makeFile(["spoil.chance_and_amount"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}
function buildEconomyAdenaStack() {
  const citations = ["l2solo-js-economy-native", "l2solo-rust-economy-verified", "l2solo-js-database-player-warehouse"];
  const vectors = [];
  const transferCases = [
    { id: "zero-amount", from: 100, to: 50, amount: 0 },
    { id: "amount-exceeds-from", from: 100, to: 50, amount: 101 },
    { id: "sender-over-max", from: MAX_ADENA + 1, to: 0, amount: 1 },
    { id: "receiver-over-max", from: 10, to: MAX_ADENA + 1, amount: 1 },
    { id: "receiver-at-max-overflow", from: 10, to: MAX_ADENA, amount: 1 },
    { id: "exact-cap-fill", from: 100, to: MAX_ADENA - 100, amount: 100 },
    { id: "mid-transfer", from: 500, to: 200, amount: 150 },
    { id: "from-max-to-zero", from: MAX_ADENA, to: 0, amount: MAX_ADENA },
    { id: "from-max-to-one", from: MAX_ADENA, to: 0, amount: 1 },
    { id: "one-to-zero", from: 1, to: 0, amount: 1 },
    { id: "full-balance-to-cap", from: MAX_ADENA, to: 0, amount: MAX_ADENA - 1 },
    { id: "from-zero", from: 0, to: 100, amount: 1 },
  ];
  for (const c of transferCases) {
    const result = refTransferAdena(c.from, c.to, c.amount);
    const expected = result === null ? { ok: false } : { ok: true, fromAdena: result.fromAdena, toAdena: result.toAdena };
    const inputs = { fromAdena: c.from, toAdena: c.to, amount: c.amount };
    vectors.push(vec("adena.wire_cap", "transfer-" + c.id, inputs, expected, "integer", citations, "reference_formula"));
  }
  const splitCases = [
    { current: 100, take: 30 },
    { current: 100, take: 0 },
    { current: 100, take: 101 },
    { current: MAX_STACK, take: 1 },
    { current: MAX_STACK, take: MAX_STACK },
    { current: MAX_STACK + 1, take: 1 },
    { current: 0, take: 0 },
    { current: 1, take: 1 },
    { current: 100, take: 100 },
  ];
  for (const c of splitCases) {
    const result = refSplitStack(c.current, c.take);
    const expected = result === null ? { ok: false } : { ok: true, first: result.first, second: result.second };
    const inputs = { op: "split", current: c.current, take: c.take };
    vectors.push(vec("stack.split_merge_cap", "split-" + c.current + "-" + c.take, inputs, expected, "integer", citations, "reference_formula"));
  }
  const mergeCases = [
    { dst: 10, src: 10, maxStack: 100 },
    { dst: 60, src: 75, maxStack: 100 },
    { dst: 100, src: 5, maxStack: 100 },
    { dst: 0, src: MAX_STACK, maxStack: MAX_STACK },
    { dst: MAX_STACK, src: MAX_STACK, maxStack: MAX_STACK },
    { dst: 10, src: 10, maxStack: 0 },
    { dst: 10, src: 10, maxStack: MAX_STACK + 1 },
    { dst: 101, src: 10, maxStack: 100 },
    { dst: 10, src: MAX_STACK + 1, maxStack: MAX_STACK },
    { dst: 2_000_000_000, src: MAX_STACK - 2_000_000_000, maxStack: MAX_STACK },
    { dst: 0, src: 0, maxStack: MAX_STACK },
    { dst: 0, src: 1, maxStack: 1 },
    { dst: 1, src: 0, maxStack: 1 },
    { dst: 0, src: 5, maxStack: MAX_STACK },
  ];
  for (const c of mergeCases) {
    const result = refMergeStacks(c.dst, c.src, c.maxStack);
    const expected = result === null ? { ok: false } : { ok: true, first: result.first, second: result.second };
    const inputs = { op: "merge", dst: c.dst, src: c.src, maxStack: c.maxStack };
    vectors.push(vec("stack.split_merge_cap", "merge-" + c.dst + "-" + c.src + "-" + c.maxStack, inputs, expected, "integer", citations, "reference_formula"));
  }
  addFile("economy-adena-stack.json", makeFile(["adena.wire_cap", "stack.split_merge_cap"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildWarehouse() {
  const citations = ["l2solo-js-economy-native", "l2solo-rust-economy-verified", "l2solo-js-database-player-warehouse"];
  const vectors = [];
  const feeCases = [0, 1, 5, 100, 1000, 71_582_788, 71_582_789, MAX_ADENA];
  for (const slotCount of feeCases) {
    const fee = refWarehouseDepositFee(slotCount);
    const expected = fee === null ? { ok: false } : { ok: true, fee };
    const inputs = { slotCount };
    vectors.push(vec("warehouse.deposit_fee", "fee-" + slotCount, inputs, expected, "integer", citations, "reference_formula"));
  }
  const state = (invAdena, whAdena, invItem, whItem) => ({ invAdena, whAdena, invItem, whItem });
  const depositCases = [
    { id: "basic", state: state(1000, 500, 200, 50), itemCount: 40, fee: 30 },
    { id: "fee-only-line", state: state(30, 0, 1, 0), itemCount: 1, fee: 30 },
    { id: "deposit-zero-items", state: state(1000, 0, 10, 0), itemCount: 0, fee: 0 },
    { id: "deposit-more-than-inventory", state: state(1000, 0, 200, 50), itemCount: 201, fee: 30 },
    { id: "fee-exceeds-adena", state: state(1000, 500, 200, 50), itemCount: 10, fee: 1001 },
    { id: "deposit-zero-fee", state: state(0, 0, 10, 0), itemCount: 10, fee: 0 },
    { id: "warehouse-near-cap-accepted", state: state(0, 0, 20, MAX_STACK - 10), itemCount: 10, fee: 0 },
    { id: "warehouse-near-cap-overflow", state: state(0, 0, 20, MAX_STACK - 10), itemCount: 11, fee: 0 },
    { id: "inv-adena-over-max", state: state(MAX_ADENA + 1, 0, 10, 0), itemCount: 1, fee: 0 },
    { id: "wh-adena-over-max", state: state(0, MAX_ADENA + 1, 10, 0), itemCount: 1, fee: 0 },
    { id: "inv-item-over-max", state: state(0, 0, MAX_STACK + 1, 0), itemCount: 1, fee: 0 },
    { id: "wh-item-over-max", state: state(0, 0, 10, MAX_STACK + 1), itemCount: 1, fee: 0 },
    { id: "adena-deposit-line-counted-in-items", state: state(100, 0, 3, 0), itemCount: 2, fee: 60 },
  ];
  for (const c of depositCases) {
    const result = refWarehouseDeposit(c.state, c.itemCount, c.fee);
    const expected = result === null ? { ok: false } : { ok: true, state: result };
    const inputs = { op: "deposit", state: c.state, itemCount: c.itemCount, fee: c.fee };
    const vector = vec("warehouse.deposit_withdraw_conservation", "deposit-" + c.id, inputs, expected, "integer", citations, "reference_formula");
    if (c.id === "basic" || c.id === "warehouse-near-cap-accepted") {
      vector.notes = "Conservation: inv_item + wh_item is unchanged; inv_adena decreases by exactly fee; wh_adena is unchanged.";
    }
    vectors.push(vector);
  }
  const withdrawCases = [
    { id: "all-items", state: state(1000, 500, 160, 90), itemCount: 90 },
    { id: "more-than-warehouse", state: state(1000, 500, 160, 90), itemCount: 91 },
    { id: "withdraw-zero", state: state(1000, 500, 160, 90), itemCount: 0 },
    { id: "partial", state: state(1000, 500, 160, 90), itemCount: 40 },
    { id: "inventory-near-cap-accepted", state: state(0, 0, MAX_STACK - 5, 10), itemCount: 5 },
    { id: "inventory-near-cap-overflow", state: state(0, 0, MAX_STACK - 5, 10), itemCount: 6 },
    { id: "inv-adena-over-max", state: state(MAX_ADENA + 1, 0, 0, 10), itemCount: 1 },
    { id: "wh-adena-over-max", state: state(0, MAX_ADENA + 1, 0, 10), itemCount: 1 },
    { id: "wh-item-over-max", state: state(0, 0, 0, MAX_STACK + 1), itemCount: 1 },
  ];
  for (const c of withdrawCases) {
    const result = refWarehouseWithdraw(c.state, c.itemCount);
    const expected = result === null ? { ok: false } : { ok: true, state: result };
    const inputs = { op: "withdraw", state: c.state, itemCount: c.itemCount };
    const vector = vec("warehouse.deposit_withdraw_conservation", "withdraw-" + c.id, inputs, expected, "integer", citations, "reference_formula");
    if (c.id === "all-items" || c.id === "partial") {
      vector.notes = "Conservation: total items unchanged; Adena balances unchanged by a withdrawal.";
    }
    vectors.push(vector);
  }
  const roundTripCases = [
    { id: "deposit-40-then-withdraw-40", state: state(1000, 500, 200, 50), depositCount: 40, fee: 30, withdrawCount: 40 },
    { id: "deposit-40-then-withdraw-90", state: state(1000, 500, 200, 50), depositCount: 40, fee: 30, withdrawCount: 90 },
    { id: "deposit-fails-first", state: state(10, 0, 200, 50), depositCount: 40, fee: 30, withdrawCount: 10 },
    { id: "withdraw-fails-second", state: state(1000, 500, 200, 50), depositCount: 40, fee: 30, withdrawCount: 91 },
  ];
  for (const c of roundTripCases) {
    const result = refWarehouseRoundTrip(c.state, c.depositCount, c.fee, c.withdrawCount);
    const expected = result === null ? { ok: false } : { ok: true, state: result };
    const inputs = { op: "roundtrip", state: c.state, depositCount: c.depositCount, fee: c.fee, withdrawCount: c.withdrawCount };
    const vector = vec("warehouse.deposit_withdraw_conservation", "roundtrip-" + c.id, inputs, expected, "integer", citations, "reference_formula");
    if (c.id === "deposit-40-then-withdraw-40") {
      vector.notes = "Deposit then withdraw conserves total items (250 -> 250) while Adena drops by exactly the 30 fee; warehouse Adena is untouched.";
    }
    vectors.push(vector);
  }
  addFile("warehouse.json", makeFile(["warehouse.deposit_fee", "warehouse.deposit_withdraw_conservation"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildInventoryCapacity() {
  const citations = ["l2solo-js-inventory-limits"];
  const vectors = [];
  const cases = [
    { race: 0, skillLevel: 0 },
    { race: 1, skillLevel: 0 },
    { race: 2, skillLevel: 0 },
    { race: 3, skillLevel: 0 },
    { race: 4, skillLevel: 0 },
    { race: 5, skillLevel: 0 },
    { race: 7, skillLevel: 0 },
    { race: 0, skillLevel: -1 },
    { race: 0, skillLevel: 1 },
    { race: 0, skillLevel: 2 },
    { race: 0, skillLevel: 4 },
    { race: 0, skillLevel: 8 },
    { race: 0, skillLevel: 9 },
    { race: 0, skillLevel: 8.5 },
    { race: 0, skillLevel: "4" },
    { race: 0, skillLevel: null },
    { race: 4, skillLevel: 1 },
    { race: 4, skillLevel: 4 },
    { race: 4, skillLevel: 8 },
    { race: 4, skillLevel: 9 },
    { race: "4", skillLevel: 8 },
    { race: null, skillLevel: 8 },
  ];
  for (const c of cases) {
    const capacity = refInventoryCapacity(c.race, c.skillLevel);
    const expected = { capacity };
    const inputs = { race: c.race, skillLevel: c.skillLevel };
    const vector = vec("inventory.capacity", "capacity-race" + JSON.stringify(c.race) + "-level" + JSON.stringify(c.skillLevel), inputs, expected, "integer", citations, "reference_formula_checked_against_js");
    if (c.race === 4 && c.skillLevel === 8) {
      vector.notes = "Dwarf base 100 + 8 * 6 = 148 = MAX_CAPACITY (the inventory capacity used to bound item request batches).";
    }
    vectors.push(vector);
  }
  vectors.push(vec("inventory.capacity", "max-capacity-148", { race: 4, skillLevel: 8 }, { capacity: 148, maxCapacity: 148 }, "integer", citations, "reference_formula_checked_against_js"));
  addFile("inventory-capacity.json", makeFile(["inventory.capacity"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildTradeCapacity() {
  const citations = ["l2solo-js-bot-trade-service", "l2solo-js-inventory-limits", "l2solo-rust-economy-verified"];
  const vectors = [];
  const row = (id, selfId, amount, o = {}) => ({
    id,
    selfId,
    amount,
    enchant: o.enchant === undefined ? 0 : o.enchant,
    equipped: o.equipped === true,
    petItem: o.petItem === true,
    stackable: o.stackable === true,
    mass: o.mass === undefined ? 1 : o.mass,
  });
  const fillers = (count, o = {}) => Array.from({ length: count }, (_, i) => row(2000 + i, 2000 + i, o.amount === undefined ? 1 : o.amount, { stackable: o.stackable === true, mass: o.mass === undefined ? 1 : o.mass }));
  const out = (objectId, amount, mass) => ({ objectId, amount, mass });
  const inn = (selfId, amount, o = {}) => ({
    selfId,
    amount,
    enchant: o.enchant === undefined ? 0 : o.enchant,
    stackable: o.stackable === true,
    mass: o.mass === undefined ? 1 : o.mass,
  });
  const inputsOf = (bag, outgoing, incoming, o = {}) => {
    const inputs = {
      bag,
      outgoing,
      incoming,
      race: o.race === undefined ? 0 : o.race,
      expandInventoryLevel: o.expandInventoryLevel === undefined ? 0 : o.expandInventoryLevel,
    };
    if (o.maxLoadSpecial) inputs.maxLoadSpecial = o.maxLoadSpecial;
    else inputs.maxLoad = o.maxLoad === undefined ? 100000 : o.maxLoad;
    return inputs;
  };
  const add = (id, inputs, o = {}) => {
    const expected = refTradeCapacityDeliveryAware(inputs);
    const js = refTradeCapacityJsLike(inputs);
    if (o.divergent) {
      if (JSON.stringify(js) === JSON.stringify(expected)) throw new Error("expected divergence missing for " + id);
    } else if (JSON.stringify(js) !== JSON.stringify(expected)) {
      throw new Error("delivery-aware and JS reference differ without divergence annotation for " + id + ": " + JSON.stringify({ js, expected }));
    }
    const vector = vec("trade.capacity_guards", id, inputs, expected, "integer+f64", citations, o.divergent ? "reference_formula_delivery_rule_with_js_divergence" : "reference_formula_checked_against_js");
    if (o.divergent) vector.referenceDivergence = { note: o.divergentNote, jsInventoryCapacity: js };
    if (o.notes) vector.notes = o.notes;
    vectors.push(vector);
  };
  const addSettlement = (id, receiverA, receiverB, o = {}) => {
    const a = refTradeCapacityDeliveryAware(receiverA);
    const b = refTradeCapacityDeliveryAware(receiverB);
    const jsA = refTradeCapacityJsLike(receiverA);
    const jsB = refTradeCapacityJsLike(receiverB);
    if (JSON.stringify(a) !== JSON.stringify(jsA) || JSON.stringify(b) !== JSON.stringify(jsB)) {
      throw new Error("settlement vector sides must be JS-aligned: " + id);
    }
    const expected = { aFailure: a.failure, bFailure: b.failure, settlementFailure: refTradeCombineFailures(a, b) };
    const vector = vec("trade.capacity_guards", id, { receiverA, receiverB }, expected, "integer+f64", citations, "reference_formula_checked_against_js");
    if (o.notes) vector.notes = o.notes;
    vectors.push(vector);
  };

  // --- Normal in-limit trades ---
  add("normal-in-limit-incoming-and-outgoing", inputsOf(
    [row(10, 10, 1, { mass: 1160 }), row(20, 57, 100, { stackable: true, mass: 0 })],
    [out(10, 1, 1160)],
    [inn(1060, 5, { stackable: true, mass: 5 })],
    { maxLoad: 100000 }
  ), { notes: "Normal in-limit swap: one outgoing dagger (mass 1160) and an incoming potion stack (25 mass) fit both the slot and weight limits." });

  add("full-bag-outgoing-freed-slot-swap", inputsOf(
    [...fillers(79), row(9000, 9000, 1, { stackable: true, mass: 0 })],
    [out(2000, 1, 1)],
    [inn(9100, 1, { stackable: true, mass: 1 })],
    { maxLoad: 100000 }
  ), { notes: "80-row bag: the fully consumed outgoing row frees one slot, so the incoming new stack fits at 80/80 (full bags can swap whole stacks)." });

  add("full-bag-new-stack-rejected", inputsOf(
    fillers(80),
    [],
    [inn(9100, 1, { stackable: true, mass: 1 })],
    { maxLoad: 100000 }
  ), { notes: "80-row bag receiving a new stack kind would grow to 81 > max(80, 80), rejected as slots." });

  add("normal-exact-weight-limit", inputsOf(
    [row(1, 2509, 10, { stackable: true, mass: 5 })],
    [],
    [inn(1060, 10, { stackable: true, mass: 5 })],
    { maxLoad: 100 }
  ), { notes: "Current load 50 + incoming 50 = 100 <= maxLoad 100 is admitted." });

  add("normal-over-weight-limit", inputsOf(
    [row(1, 2509, 10, { stackable: true, mass: 5 })],
    [],
    [inn(1060, 11, { stackable: true, mass: 5 })],
    { maxLoad: 100 }
  ), { notes: "Current load 50 + incoming 55 = 105 > maxLoad 100 is rejected as weight." });

  // --- Overweight give-away and no-worsening allowance ---
  add("overweight-sender-gives-away", inputsOf(
    [row(1, 1835, 50, { stackable: true, mass: 4 })],
    [out(1, 5, 4)],
    [],
    { maxLoad: 100 }
  ), { notes: "Current load 200 > maxLoad 100; giving 5 units (20 mass) away projects 180 <= max(100, 200), admitted." });

  add("overweight-sender-cannot-get-heavier", inputsOf(
    [row(1, 1835, 50, { stackable: true, mass: 4 })],
    [],
    [inn(1835, 5, { stackable: true, mass: 4 })],
    { maxLoad: 100 }
  ), { notes: "Already overloaded at 200/100; receiving 20 more would reach 220 > max(100, 200), rejected as weight." });

  add("overweight-parties-swap-equal-weight", inputsOf(
    [row(1, 1835, 50, { stackable: true, mass: 4 })],
    [out(1, 5, 4)],
    [inn(1835, 5, { stackable: true, mass: 4 })],
    { maxLoad: 100 }
  ), { notes: "Overloaded receiver swaps 20 mass away for 20 mass back; projected load stays 200 <= max(100, 200), admitted." });

  // --- Finite-zero and non-finite maxLoad edges ---
  add("max-load-zero-rejects-added-weight", inputsOf(
    [row(1, 1060, 2, { stackable: true, mass: 5 })],
    [],
    [inn(9000, 20, { stackable: true, mass: 1 })],
    { maxLoad: 0 }
  ), { notes: "Finite maxLoad 0 matches JS: projected load 30 > max(0, 10), rejected as weight." });

  add("max-load-zero-allows-unload", inputsOf(
    [row(1, 1060, 2, { stackable: true, mass: 5 })],
    [out(1, 1, 5)],
    [],
    { maxLoad: 0 }
  ), { notes: "Finite maxLoad 0 with current load 10: unloading to 5 <= max(0, 10), admitted." });

  add("max-load-nan-disables-weight-guard", inputsOf(
    [row(1, 1060, 2, { stackable: true, mass: 5 })],
    [],
    [inn(9000, 1000, { stackable: true, mass: 1 })],
    { maxLoadSpecial: "NaN" }
  ), { notes: "JS !Number.isFinite(NaN) disables the weight guard; the incoming 1000-mass stack is admitted." });

  add("max-load-infinity-disables-weight-guard", inputsOf(
    [row(1, 1060, 2, { stackable: true, mass: 5 })],
    [],
    [inn(9000, 1000, { stackable: true, mass: 1 })],
    { maxLoadSpecial: "Infinity" }
  ), { notes: "JS !Number.isFinite(Infinity) disables the weight guard; the incoming 1000-mass stack is admitted." });

  // --- Over-capacity give-away ---
  add("over-capacity-83-row-sender-gives-stocking", inputsOf(
    [...fillers(82), row(5000, 461, 1, { mass: 1 })],
    [out(5000, 1, 1)],
    [],
    { maxLoad: 100000 }
  ), { notes: "82 raw rows + one non-stackable stocking = 83 rows, over the 80-row limit; giving the stocking away leaves 82 <= max(80, 83), admitted (pre-cutover JS 83-slot sender case)." });

  add("over-capacity-sender-cannot-grow", inputsOf(
    [...fillers(82), row(5000, 461, 1, { mass: 1 })],
    [out(5000, 1, 1)],
    [inn(425, 1, { mass: 1 }), inn(1146, 1, { mass: 1 })],
    { maxLoad: 100000 }
  ), { notes: "83-row bag gives one row away but receives two new rows -> 84 > max(80, 83), rejected as slots." });

  add("over-capacity-neutral-stack-merge", inputsOf(
    [row(9000, 1060, 1, { stackable: true, mass: 5 }), ...fillers(81)],
    [],
    [inn(1060, 5, { stackable: true, mass: 5 })],
    { maxLoad: 100000 }
  ), { notes: "82-row bag (over limit) receives a stack merge into an existing row: projected rows stay 82 <= max(80, 82), admitted." });

  add("over-capacity-partial-stack-does-not-free-slot", inputsOf(
    [row(1000, 1060, 2, { stackable: true, mass: 5 }), ...fillers(79)],
    [out(1000, 1, 5)],
    [inn(9100, 1, { stackable: true, mass: 1 })],
    { maxLoad: 100000 }
  ), { notes: "80-row bag; taking one unit from a two-unit stack leaves the row (a partial stack does not free a slot), so an incoming new stack would reach 81 > max(80, 80), rejected as slots." });

  add("over-capacity-duplicate-stack-rows-give-away", inputsOf(
    [...fillers(80), row(9000, 1060, 2, { stackable: true, mass: 5 }), row(9001, 1060, 1, { stackable: true, mass: 5 })],
    [out(9001, 1, 5)],
    [],
    { maxLoad: 100000 }
  ), { notes: "82-row bag with two duplicate potion stack rows; giving one whole row away leaves 81 <= max(80, 82), admitted; duplicate rows each count as a raw row." });

  add("incoming-lines-share-one-new-stack", inputsOf(
    fillers(80),
    [],
    [inn(9100, 1, { stackable: true, mass: 1 }), inn(9100, 1, { stackable: true, mass: 1 })],
    { maxLoad: 100000 }
  ), { notes: "80-row bag receives two stackable lines of one new kind: they share one new row (projected 81 > 80), rejected as slots; incomingNewRows is 1." });

  // --- Duplicate stack rows ---
  add("duplicate-stack-rows-merge-lowest-id", inputsOf(
    [row(10, 57, 10, { stackable: true, mass: 0 }), row(20, 57, MAX_STACK - 5, { stackable: true, mass: 0 })],
    [],
    [inn(57, 100, { stackable: true, mass: 0 })],
    { maxLoad: 100 }
  ), { notes: "Duplicate Adena rows: the lower-id row (10) has room, so the incoming 100 merges there; the later near-MAX row must not cause a false overflow." });

  add("duplicate-stack-rows-first-row-overflow", inputsOf(
    [row(20, 57, MAX_STACK - 5, { stackable: true, mass: 0 }), row(50, 57, 10, { stackable: true, mass: 0 })],
    [],
    [inn(57, 100, { stackable: true, mass: 0 })],
    { maxLoad: 100 }
  ), { notes: "The lower-id row (20) is near MAX_STACK; merging 100 into it overflows even though the later row (50) has headroom, rejected as stack." });

  // --- Enchanted stacks and delivery-target eligibility ---
  add("enchanted-stack-new-enchant-target-overflow", inputsOf(
    [row(10, 57, 10, { stackable: true, mass: 0, enchant: 0 }), row(50, 57, MAX_STACK - 5, { stackable: true, mass: 0, enchant: 1 })],
    [],
    [inn(57, 100, { stackable: true, mass: 0, enchant: 1 })],
    { maxLoad: 100000 }
  ), {
    divergent: true,
    divergentNote: "Pre-cutover JS inventoryCapacity keys stack targets by selfId only and picks the lowest id (id 10, enchant 0, amount 10), so it computes 110 <= MAX_STACK and admits. The delivery SQL targets (selfId, enchant) = (57, 1), i.e. id 50 near MAX_STACK, and overflows; the vector expected follows the delivery-target rule.",
    notes: "Enchanted stack rows must merge into the matching (selfId, enchant) delivery target, not a lower-id row of another enchant.",
  });

  add("enchanted-stack-lowest-row-not-delivery-target", inputsOf(
    [row(10, 57, MAX_STACK - 5, { stackable: true, mass: 0, enchant: 0 }), row(50, 57, 10, { stackable: true, mass: 0, enchant: 1 })],
    [],
    [inn(57, 100, { stackable: true, mass: 0, enchant: 1 })],
    { maxLoad: 100000 }
  ), {
    divergent: true,
    divergentNote: "Pre-cutover JS inventoryCapacity keys stack targets by selfId only and picks the lowest id (id 10, enchant 0, near MAX_STACK), so it reports a false stack overflow. The delivery SQL targets (selfId, enchant) = (57, 1), i.e. id 50 with headroom; the vector expected follows the delivery-target rule.",
    notes: "A near-MAX lower-id row with a different enchant must not cause a false overflow for an enchanted incoming stack.",
  });

  add("enchanted-stack-different-enchant-needs-row", inputsOf(
    [row(9000, 1060, 1, { stackable: true, mass: 5, enchant: 0 }), ...fillers(79)],
    [],
    [inn(1060, 1, { stackable: true, mass: 5, enchant: 1 })],
    { maxLoad: 100000 }
  ), {
    divergent: true,
    divergentNote: "Pre-cutover JS inventoryCapacity tracks remaining stackable selfIds without enchant and would merge into the existing enchant-0 potion row (incomingNew 0, projected 80 <= 80, admitted). The delivery SQL finds no (1060, enchant 1) target and inserts a new row, so the full bag would reach 81 > 80; the vector expected follows the delivery-target rule.",
    notes: "Incoming stackable lines only merge into a delivery target with the same (selfId, enchant); a different enchant needs a new raw row.",
  });

  add("equipped-stack-row-not-delivery-target", inputsOf(
    [row(10, 57, MAX_STACK - 5, { stackable: true, mass: 0, equipped: true }), row(20, 57, 10, { stackable: true, mass: 0 })],
    [],
    [inn(57, 100, { stackable: true, mass: 0 })],
    { maxLoad: 100000 }
  ), {
    divergent: true,
    divergentNote: "Pre-cutover JS inventoryCapacity ignores equipped when choosing the lowest-id stack target and picks the equipped near-MAX id 10, reporting a false stack overflow. The delivery SQL target requires equipped = 0, so it merges 100 into id 20 (10 + 100); the vector expected follows the delivery-target rule.",
    notes: "An equipped row is not a delivery merge target; the projection must still count it as one raw inventory row.",
  });

  add("pet-row-stack-not-delivery-target", inputsOf(
    [row(10, 57, MAX_STACK - 5, { stackable: true, mass: 0, petItem: true }), row(20, 57, 10, { stackable: true, mass: 0 })],
    [],
    [inn(57, 100, { stackable: true, mass: 0 })],
    { maxLoad: 100000 }
  ), {
    divergent: true,
    divergentNote: "Pre-cutover JS inventoryCapacity ignores pet metadata when choosing the lowest-id stack target and picks the pet-row near-MAX id 10, reporting a false stack overflow. The delivery SQL target requires no pet metadata, so it merges 100 into id 20 (10 + 100); the vector expected follows the delivery-target rule.",
    notes: "A row carrying pet metadata is not a delivery merge target; the projection must still count it as one raw inventory row.",
  });

  // --- Race and Expand Inventory slot limits ---
  add("dwarf-race-4-slot-limit-100", inputsOf(
    [row(1, 57, 1, { stackable: true, mass: 0 })],
    [],
    [inn(9100, 1, { stackable: true, mass: 1 })],
    { race: 4, maxLoad: 100000 }
  ), { notes: "Dwarf (race 4) base capacity is 100 (InventoryLimits.forActor), so slotLimit is 100; the incoming new stack is admitted." });

  add("expand-inventory-level-2-slot-limit-92", inputsOf(
    [row(1, 57, 1, { stackable: true, mass: 0 })],
    [],
    [inn(9100, 1, { stackable: true, mass: 1 })],
    { expandInventoryLevel: 2, maxLoad: 100000 }
  ), { notes: "Expand Inventory (skill 1372) level 2 adds 12 slots: slotLimit 92." });

  add("dwarf-over-capacity-give-away", inputsOf(
    [...fillers(101), row(5000, 461, 1, { mass: 1 })],
    [out(5000, 1, 1)],
    [],
    { race: 4, maxLoad: 100000 }
  ), { notes: "Dwarf 102-row bag over the 100-row dwarf limit; giving the non-stackable row away leaves 101 <= max(100, 102), admitted." });

  // --- Two-receiver settlement error priority (capacity -> weight -> stack) ---
  addSettlement("settlement-priority-slots-before-weight",
    inputsOf(
      [row(1, 1835, 2, { stackable: true, mass: 4 })],
      [out(1, 1, 4)],
      [inn(461, 1, { stackable: false, mass: 1100 })],
      { maxLoad: 10 }
    ),
    inputsOf(
      fillers(80),
      [],
      [inn(57, 5, { stackable: true, mass: 0 })],
      { maxLoad: 1000 }
    ),
    { notes: "Receiver A fails weight (8 -> 1104 > max(10, 8), stockings mass 1100); receiver B fails slots (80 + 1 new row > 80). JS prepareCommit checks both receivers' capacity before either receiver's weight, so the settlement failure is slots." });

  addSettlement("settlement-priority-weight-before-stack",
    inputsOf(
      [row(1, 57, MAX_STACK - 5, { stackable: true, mass: 0 })],
      [],
      [inn(57, 100, { stackable: true, mass: 0 })],
      { maxLoad: 100 }
    ),
    inputsOf(
      [row(1, 1835, 2, { stackable: true, mass: 4 })],
      [],
      [inn(461, 1, { stackable: false, mass: 1100 })],
      { maxLoad: 10 }
    ),
    { notes: "Receiver A fails stack overflow (Adena MAX_STACK - 5 + 100); receiver B fails weight (8 -> 1108 > max(10, 8), stockings mass 1100). JS prepareCommit checks both receivers' weight before either receiver's stack, so the settlement failure is weight." });

  addFile("trade-capacity.json", makeFile(["trade.capacity_guards"], {
    generator: "verification/c4/gen-oracle-vectors.mjs",
    referenceCommit: JS_REF_COMMIT,
    methods: ["reference_formula", "reference_formula_delivery_rule", "js_divergence"],
    citationIds: [],
  }, vectors));
}

function buildWarehouseCapacity() {
  const citations = [
    "l2solo-js-personal-warehouse-limits",
    "l2solo-js-response-index",
    "l2solo-js-inventory-limits",
    "l2solo-js-private-store-limits",
    "l2solo-js-default-config",
    "lisvus-pc-warehouse",
    "lisvus-pc-warehouse-limit",
    "lisvus-config",
    "lisvus-skills-xml-1300-1399",
  ];
  const vectors = [];
  const capacityCases = [
    { race: 0, skillLevel: 0 },
    { race: 1, skillLevel: 0 },
    { race: 2, skillLevel: 0 },
    { race: 3, skillLevel: 0 },
    { race: 4, skillLevel: 0 },
    { race: 5, skillLevel: 0 },
    { race: 7, skillLevel: 0 },
    { race: -1, skillLevel: 0 },
    { race: 0, skillLevel: -1 },
    { race: 0, skillLevel: 1 },
    { race: 0, skillLevel: 2 },
    { race: 0, skillLevel: 4 },
    { race: 0, skillLevel: 8 },
    { race: 0, skillLevel: 9 },
    { race: 4, skillLevel: -1 },
    { race: 4, skillLevel: 1 },
    { race: 4, skillLevel: 4 },
    { race: 4, skillLevel: 8 },
    { race: 4, skillLevel: 9 },
  ];
  for (const c of capacityCases) {
    const inputs = { race: c.race, skillLevel: c.skillLevel };
    const expected = { capacity: refWarehouseCapacity(c.race, c.skillLevel) };
    const vector = vec(
      "warehouse.capacity",
      "capacity-race" + JSON.stringify(c.race) + "-level" + JSON.stringify(c.skillLevel),
      inputs,
      expected,
      "integer",
      citations,
      "reference_formula_checked_against_js"
    );
    if (c.race === 0 && c.skillLevel === 0) {
      vector.notes = "C4 non-dwarf base: 100 slots at Expand Storage level 0 (pre-cutover JS forActor returns 300 only for player sessions via the flat playerCapacity override; the native default now follows this C4 formula).";
    }
    if (c.race === 4 && c.skillLevel === 8) {
      vector.notes = "C4 dwarf maximum: 120 base + 8 * 6 = 168 slots.";
    }
    if (c.race === 0 && c.skillLevel === 8) {
      vector.notes = "C4 non-dwarf maximum: 100 base + 8 * 6 = 148 slots.";
    }
    vectors.push(vector);
  }
  vectors.push(vec(
    "warehouse.capacity",
    "max-capacity-148-168",
    { race: 0, skillLevel: 8 },
    { capacity: 148, maxCapacityNoDwarf: 148, maxCapacityDwarf: 168 },
    "integer",
    citations,
    "reference_formula_checked_against_js"
  ));
  const overrideCases = [
    { race: 0, skillLevel: 0, legacyPlayerWarehouseSlots: 1 },
    { race: 0, skillLevel: 0, legacyPlayerWarehouseSlots: 300 },
    { race: 4, skillLevel: 8, legacyPlayerWarehouseSlots: 300 },
    { race: 4, skillLevel: 8, legacyPlayerWarehouseSlots: 1 },
    { race: 0, skillLevel: 8, legacyPlayerWarehouseSlots: 1000 },
  ];
  for (const c of overrideCases) {
    const expected = {
      capacity: refEffectiveWarehouseCapacity(c.race, c.skillLevel, c.legacyPlayerWarehouseSlots),
      legacyValid: c.legacyPlayerWarehouseSlots >= 1 && c.legacyPlayerWarehouseSlots <= 1000,
    };
    const vector = vec(
      "warehouse.capacity",
      "legacy-override-" + c.legacyPlayerWarehouseSlots + "-race" + c.race + "-level" + c.skillLevel,
      { ...c },
      expected,
      "integer",
      citations,
      "reference_formula_checked_against_js"
    );
    vector.notes = "Explicit legacy [GameServer] playerWarehouseSlots override (1..=1000, matching pre-cutover JS playerCapacity validation) replaces the C4 formula for the whole account; blank/unset keeps the C4 formula.";
    vectors.push(vector);
  }
  vectors.push({
    id: "player-default-policy-c4-vs-js-300",
    ruleId: "warehouse.capacity",
    arithmetic: "integer",
    inputs: { race: 0, skillLevel: 0 },
    expected: { capacity: 100, preCutoverJsPlayerDefault: 300 },
    provenance: { method: "reference_formula_checked_against_js", citationIds: citations },
    notes: "Recorded policy decision: native L2Solo now defaults to the C4 race/Expand Storage formula (100 for a non-dwarf at level 0), while pre-cutover JS PersonalWarehouseLimits.playerCapacity() defaulted to the flat configurable playerWarehouseSlots=300 for player sessions. Setting playerWarehouseSlots=300 explicitly restores the legacy flat capacity.",
  });
  const exCases = [
    { id: "exstorage-human-default", race: 0, expandInventory: 0, expandTrade: 0, expandStorage: 0, expandDwarvenCraft: 0, expandCommonCraft: 0 },
    { id: "exstorage-dwarf-expanded", race: 4, expandInventory: 8, expandTrade: 8, expandStorage: 8, expandDwarvenCraft: 8, expandCommonCraft: 8 },
    { id: "exstorage-human-storage-4", race: 0, expandInventory: 0, expandTrade: 0, expandStorage: 4, expandDwarvenCraft: 0, expandCommonCraft: 0 },
    { id: "exstorage-human-mixed", race: 0, expandInventory: 2, expandTrade: 1, expandStorage: 8, expandDwarvenCraft: 3, expandCommonCraft: 5 },
    { id: "exstorage-dwarf-mixed", race: 4, expandInventory: 2, expandTrade: 3, expandStorage: 5, expandDwarvenCraft: 1, expandCommonCraft: 7 },
    { id: "exstorage-clamped-high", race: 0, expandInventory: 9, expandTrade: 9, expandStorage: 9, expandDwarvenCraft: 9, expandCommonCraft: 9 },
    { id: "exstorage-clamped-negative", race: 0, expandInventory: -1, expandTrade: -1, expandStorage: -1, expandDwarvenCraft: -1, expandCommonCraft: -1 },
    { id: "exstorage-legacy-300-human", race: 0, expandInventory: 0, expandTrade: 0, expandStorage: 8, expandDwarvenCraft: 0, expandCommonCraft: 0, legacyPlayerWarehouseSlots: 300 },
    { id: "exstorage-legacy-300-dwarf", race: 4, expandInventory: 8, expandTrade: 8, expandStorage: 8, expandDwarvenCraft: 8, expandCommonCraft: 8, legacyPlayerWarehouseSlots: 300 },
  ];
  for (const c of exCases) {
    const inputs = { ...c };
    delete inputs.id;
    const expected = refExStorageMaxCount(c);
    const vector = vec("warehouse.capacity", c.id, inputs, expected, "integer", citations, "reference_formula_checked_against_js");
    vector.notes = "ExStorageMaxCount fields in C4 wire order: inventory (1372), warehouse (C4 race/1371 formula or legacy override), clan warehouse (20 + 6*1371), private sell/buy (3/4 + dwarf + 1370), dwarf/common recipe (50 + 6*1368/1369).";
    vectors.push(vector);
  }
  const admissionCases = [
    { id: "deposit-new-row-99-of-100", capacity: 100, occupied: 99, newSlots: 1 },
    { id: "deposit-new-row-at-capacity-100", capacity: 100, occupied: 100, newSlots: 1 },
    { id: "deposit-merge-at-capacity-100", capacity: 100, occupied: 100, newSlots: 0 },
    { id: "deposit-merge-legacy-over-capacity", capacity: 100, occupied: 101, newSlots: 0 },
    { id: "deposit-new-row-147-of-148", capacity: 148, occupied: 147, newSlots: 1 },
    { id: "deposit-new-row-at-capacity-148", capacity: 148, occupied: 148, newSlots: 1 },
    { id: "deposit-new-row-167-of-168", capacity: 168, occupied: 167, newSlots: 1 },
    { id: "deposit-new-row-at-capacity-168", capacity: 168, occupied: 168, newSlots: 1 },
    { id: "withdraw-new-row-79-of-80", capacity: 80, occupied: 79, newSlots: 1 },
    { id: "withdraw-new-row-at-inventory-capacity-80", capacity: 80, occupied: 80, newSlots: 1 },
    { id: "withdraw-merge-at-inventory-capacity", capacity: 80, occupied: 80, newSlots: 0 },
    { id: "withdraw-two-new-rows-147-of-148", capacity: 148, occupied: 147, newSlots: 2 },
    { id: "withdraw-two-new-rows-146-of-148", capacity: 148, occupied: 146, newSlots: 2 },
  ];
  for (const c of admissionCases) {
    const inputs = { capacity: c.capacity, occupied: c.occupied, newSlots: c.newSlots };
    const expected = { fits: refStorageCapacityFits(c.capacity, c.occupied, c.newSlots) };
    const vector = vec("warehouse.capacity", c.id, inputs, expected, "boolean+integer", citations, "reference_formula");
    vector.notes = "Admission rule: zero new slots (merge into an existing stackable row) always fits; adding new slots requires occupied + newSlots <= capacity. Deposit checks warehouse capacity, withdrawal checks receiver inventory capacity.";
    vectors.push(vector);
  }
  addFile("warehouse-capacity.json", makeFile(["warehouse.capacity"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

function buildShopSell() {
  const citations = ["l2solo-js-npc-sell-rules", "l2solo-rust-c4-rules-verified", "l2solo-js-c4-rules-native", "l2solo-js-c4-beginner-shots"];
  const vectors = [];
  const priceCases = [0, -10, 1, 2, 3, 4, 5, 99, 100, 101, 163202, 999_999, 48_800_000, 2_147_483_646, 2_147_483_647];
  for (const basePrice of priceCases) {
    const npcBuyPrice = refNpcBuyPrice(basePrice);
    const inputs = { basePrice };
    const vector = vec("shop.sell_price_and_guards", "price-" + basePrice, inputs, { npcBuyPrice }, "integer", citations, "reference_formula_checked_against_js");
    if (basePrice === 2_147_483_647) {
      vector.notes = "Positive base price halves with floor; non-positive base returns 0. The pre-cutover JS NpcSellRules.npcBuyPrice delegates to the shared C4 helper (proven bounds via npc_buy_price_spec); exact floor(max(1, base/2)) is pinned by vectors and unit tests.";
    }
    vectors.push(vector);
  }
  const item = (selfId, kind, class2, petLocked, equipped, basePrice) => ({ selfId, kind, class2, petLocked, equipped, basePrice });
  const eligibilityCases = [
    { id: "normal-potion", item: item(1060, "Other.Potion", 5, false, false, 100), expected: true },
    { id: "normal-weapon-fractional-base", item: item(51, "Weapon.Sword", 0, false, false, 101.9), expected: true },
    { id: "adena", item: item(57, "Other.Money", 5, false, false, 1), expected: false },
    { id: "beginner-soulshot-5789", item: item(5789, "Other.Shot", 5, false, false, 10), expected: false },
    { id: "beginner-spiritshot-5790", item: item(5790, "Other.Shot", 5, false, false, 10), expected: false },
    { id: "castle-regalia-low-6834", item: item(6834, "Other.Castle", 5, false, false, 100), expected: false },
    { id: "castle-regalia-high-6841", item: item(6841, "Other.Castle", 5, false, false, 100), expected: false },
    { id: "non-regalia-6842", item: item(6842, "Other.Castle", 5, false, false, 100), expected: true },
    { id: "quest-kind", item: item(1060, "Other.Quest", 5, false, false, 100), expected: false },
    { id: "class2-3", item: item(1060, "Other.Potion", 3, false, false, 100), expected: false },
    { id: "pet-locked", item: item(2375, "Pet.Collar", 0, true, false, 100), expected: false },
    { id: "equipped", item: item(51, "Weapon.Sword", 0, false, true, 100), expected: false },
    { id: "zero-base-sellable", item: item(1060, "Other.Potion", 5, false, false, 0), expected: true },
    { id: "negative-base-sellable", item: item(1060, "Other.Potion", 5, false, false, -5), expected: true },
    { id: "regalia-and-equipped", item: item(6835, "Other.Castle", 5, false, true, 100), expected: false },
  ];
  for (const c of eligibilityCases) {
    const sellable = refCanSell(c.item);
    const expected = { sellable, npcBuyPrice: refNpcBuyPrice(c.item.basePrice) };
    const inputs = { item: c.item };
    const vector = vec("shop.sell_price_and_guards", "sellable-" + c.id, inputs, expected, "boolean+integer", citations, "reference_formula_checked_against_js");
    if (sellable !== c.expected) throw new Error("sellability reference mismatch " + c.id);
    vectors.push(vector);
  }
  addFile("shop-sell.json", makeFile(["shop.sell_price_and_guards"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

// D3a target/PvP/race/undead damage modifiers and modifier stat keys (#293)
// ---------------------------------------------------------------------------
const DM_ATTACKER_KEYS = ['pAtkUndeadMul', 'pAtk-animals', 'pAtk-monsters', 'pAtk-mcreatures', 'pAtk-dragons', 'pAtk-giants', 'pAtk-insects', 'pAtk-plants'];
const DM_VULN_KEYS = ['bowWpnVuln', 'bluntWpnVuln', 'daggerWpnVuln', 'fireVuln', 'waterVuln', 'windVuln', 'earthVuln', 'holyVuln', 'darkVuln'];
const DM_PVP_KEYS = ['pvpPhysDmg', 'pvpPhysSkillsDmg', 'pvpMagicalDmg'];
const DM_RESIST_KEYS = ['bleedResist', 'poisonResist', 'rootResist', 'sleepResist', 'mentalResist', 'stunResist', 'cancelResist', 'fireResist', 'waterResist', 'windResist', 'earthResist', 'holyResist', 'darkResist'];
const DM_IMPLEMENTED_KEYS = [...DM_ATTACKER_KEYS, ...DM_VULN_KEYS, ...DM_PVP_KEYS, ...DM_RESIST_KEYS];
const DM_MULT_KEYS = new Set([...DM_ATTACKER_KEYS, ...DM_VULN_KEYS, ...DM_PVP_KEYS]);
const DM_ELEMENTAL_TRAITS = ['fire', 'water', 'wind', 'earth', 'holy', 'dark'];
const DM_RACE_STATS = { animal: 'pAtk-animals', beast: 'pAtk-monsters', construct: 'pAtk-mcreatures', dragon: 'pAtk-dragons', giant: 'pAtk-giants', insect: 'pAtk-insects', plant: 'pAtk-plants' };
// Keys that already have a field/arm in EffectStatModifiers::apply_stat but are
// outside the target/PvP/race/undead/vulnerability/resist subset. They are not
// "unhandled": the census reports their occurrences separately.
const DM_HANDLED_EXISTING_KEYS = ['reflectDam'];
const DM_MODIFIER_KEY_RE = /^(?:pAtkUndeadMul|pAtk-[a-z]+|pvp[A-Za-z]+Dmg|[A-Za-z]+WpnVuln|[A-Za-z]+Vuln|valakasPhysDmg|[A-Za-z]+Resist|shieldDefAngle|absorbDam(?:Mul)?|atkReuseMul|mCritRate|reflectSkill[A-Za-z]+|cancelAdd|reflectDam|breathAdd|gainHpMul)$/;
const DM_SOURCE_FILES = {
  weaponSa: 'data/Items/weapon_sa.json',
  equipmentSkills: 'crates/l2-items-core/src/equipment_skills_data.rs',
  armorSets: 'crates/l2-items-core/src/armor_sets.rs',
  skillRules: 'crates/l2-skills-core/src/skill_rules_data.rs'
};

function dmElementVulnStat(trait) {
  return DM_ELEMENTAL_TRAITS.includes(trait) ? trait + 'Vuln' : null;
}
function dmWeaponVulnStat(weaponKind = '', trait = '', skill = false) {
  if (trait === 'bow' || weaponKind === 'Weapon.Bow') return 'bowWpnVuln';
  if (weaponKind === 'Weapon.Blunt' || weaponKind === 'Weapon.BigBlunt') return 'bluntWpnVuln';
  if (weaponKind === 'Weapon.Knife' || (skill && trait === 'dagger')) return 'daggerWpnVuln';
  return null;
}
function dmRaceStat(race) {
  return DM_RACE_STATS[String(race || '').toLowerCase()] || null;
}
function refTargetModifier(hit, targetMul, attackerMul) {
  if (hit.magic) {
    const stat = dmElementVulnStat(hit.trait);
    return stat ? targetMul(stat) : 1;
  }
  const weapon = dmWeaponVulnStat(hit.weaponKind, hit.trait, hit.skill === true);
  let modifier = weapon ? targetMul(weapon) : 1;
  if (hit.undead === true) modifier *= attackerMul('pAtkUndeadMul');
  const race = dmRaceStat(hit.race);
  if (race) modifier *= attackerMul(race);
  return modifier;
}
function refPvpMultiplier(attackerPlayable, targetPlayable, kind, attackerStats) {
  if (!(attackerPlayable && targetPlayable)) return 1;
  const stat = kind === 'magic' ? 'pvpMagicalDmg' : kind === 'skill' ? 'pvpPhysSkillsDmg' : 'pvpPhysDmg';
  const value = Number(attackerStats && attackerStats[stat]);
  return Number.isFinite(value) ? value : 1;
}
function isPlayableEntityId(id) {
  return Number(id) >= 2000000;
}
function accumulateModifierStats(entries) {
  const out = {};
  for (const [key, value] of entries) {
    if (!Number.isFinite(value)) continue;
    if (DM_MULT_KEYS.has(key)) {
      out[key] = (out[key] === undefined ? 1 : out[key]) * value;
    } else if (DM_RESIST_KEYS.includes(key)) {
      out[key] = (out[key] === undefined ? 0 : out[key]) + value;
    } else {
      throw new Error('unknown implemented modifier stat key ' + key);
    }
  }
  return out;
}

function collectNpcDamageModifierAudit() {
  // Template load precedence mirrors l2-server data_loader::load_npc_templates.
  const templates = new Map();
  const addTemplates = (rows, sourcePath, skip) => {
    for (const row of rows || []) {
      if (!row || typeof row.selfId !== 'number' || !row.template) continue;
      if (skip && skip(row)) continue;
      if (templates.has(row.selfId)) continue;
      const traits = row.traits && typeof row.traits === 'object' ? row.traits : {};
      const race = String(traits.race || '');
      const undeadFlag = traits.undead === true;
      templates.set(row.selfId, {
        selfId: row.selfId,
        name: row.template.name || '',
        sourcePath,
        race,
        raceLower: race.toLowerCase(),
        undeadFlag,
        undead: undeadFlag || race.toLowerCase() === 'undead'
      });
    }
  };
  const exists = (rel) => fs.existsSync(path.join(REPO_ROOT, rel));
  for (const name of ['c4_christmas.json', 'c4_heine.json', 'c4_goddard_rune.json', 'c4_symbol_makers.json']) {
    const rel = 'data/Npcs/' + name;
    if (exists(rel)) addTemplates(readRepoJson(rel), rel);
  }
  const questNpcs = readRepoJson('data/Pets/c4-quest-npcs.json');
  addTemplates(questNpcs.npcs || [], 'data/Pets/c4-quest-npcs.json');
  const legacyRows = readRepoJson('data/Npcs/c4_legacy_monsters.json');
  const legacyIds = new Set((legacyRows || []).map((row) => row && row.selfId));
  addTemplates(readRepoJson('data/Npcs/npcs.json'), 'data/Npcs/npcs.json', (row) => legacyIds.has(row.selfId) || row.selfId === 135);
  addTemplates(legacyRows, 'data/Npcs/c4_legacy_monsters.json');
  if (exists('data/Npcs/summons.json')) addTemplates(readRepoJson('data/Npcs/summons.json'), 'data/Npcs/summons.json');
  const skipExtra = new Set(['c4_christmas.json', 'c4_heine.json', 'c4_goddard_rune.json', 'c4_symbol_makers.json', 'c4_legacy_monsters.json', 'c4_mobius_monsters.json', 'c4_heine_shops.json', 'c4_goddard_rune_shops.json', 'c4_goddard_rune_source.json']);
  for (const name of fs.readdirSync(path.join(REPO_ROOT, 'data/Npcs')).filter((n) => n.startsWith('c4_') && n.endsWith('.json') && !skipExtra.has(n)).sort()) {
    addTemplates(readRepoJson('data/Npcs/' + name), 'data/Npcs/' + name);
  }
  for (const name of ['c4_mobius_monsters.json', 'clan_halls.json']) {
    const rel = 'data/Npcs/' + name;
    if (exists(rel)) addTemplates(readRepoJson(rel), rel);
  }

  // Grand-boss overlay: the loader removes the 12 placeholder rows and appends
  // data/RaidBoss/c4_grand_bosses.json#npcs (raw C4 traits/race, overlay names).
  const grandBosses = readRepoJson('data/RaidBoss/c4_grand_bosses.json');
  for (const row of grandBosses.npcs || []) {
    if (!row || typeof row.selfId !== 'number' || !row.template) continue;
    const traits = row.traits && typeof row.traits === 'object' ? row.traits : {};
    const race = String(traits.race || '');
    const undeadFlag = traits.undead === true;
    templates.set(row.selfId, {
      selfId: row.selfId,
      name: row.template.name || '',
      sourcePath: 'data/RaidBoss/c4_grand_bosses.json',
      race,
      raceLower: race.toLowerCase(),
      undeadFlag,
      undead: undeadFlag || race.toLowerCase() === 'undead'
    });
  }
  // Compute synthetic gatekeeper and Seven Signs template additions dynamically
  // from real data files to mirror l2-server data_loader.rs (8256 Leon lives in
  // data/Npcs/c4_quest_content.json; load_seven_signs_npcs adds festival monsters
  // and non-overlapping location NPCs from data/World/c4_seven_signs.json).
  const lateTownIds = [8275, 8320, 8256, 8300];
  const zigguratIds = [
    8095, 8103, 8096, 8104, 8097, 8105, 8098, 8106, 8099, 8107, 8100, 8108, 8101, 8109,
    8102, 8110, 8114, 8120, 8115, 8121, 8116, 8122, 8117, 8123, 8118, 8124, 8119, 8125,
  ];
  const syntheticGatekeeperTemplates = [...lateTownIds, ...zigguratIds].filter((id) => !templates.has(id)).length;
  const existingSpawnIds = new Set();
  const collectSpawnIds = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) collectSpawnIds(full);
      // Skip c4_ssq_dynamic.json so dynamic Seven Signs NPC IDs (8093/8094/8113) are
      // still counted in sevenSignsStaticTemplates, matching load_seven_signs_npcs.
      else if (entry.name.endsWith('.json') && entry.name !== 'c4_ssq_dynamic.json') {
        const doc = JSON.parse(fs.readFileSync(full, 'utf8'));
        const areas = Array.isArray(doc) ? doc : (doc.areas || doc.spawns || []);
        for (const area of areas) {
          for (const sp of (area.spawns || area.npcs || [area])) {
            const id = sp && (sp.selfId ?? sp.id);
            if (typeof id === 'number') existingSpawnIds.add(id);
          }
        }
      }
    }
  };
  collectSpawnIds(path.join(REPO_ROOT, 'data/Npcs/Spawns'));
  const sevenSignsDoc = readRepoJson('data/World/c4_seven_signs.json');
  const sevenSignsMonsterIds = Object.keys(sevenSignsDoc.monsters || {}).map(Number).filter((id) => Number.isFinite(id) && !templates.has(id));
  const sevenSignsLocIds = Object.keys(sevenSignsDoc.locations || {}).map(Number).filter((id) => Number.isFinite(id) && !existingSpawnIds.has(id) && !templates.has(id));
  const sevenSignsStaticTemplates = new Set([...sevenSignsMonsterIds, ...sevenSignsLocIds]).size;
  const loadedTemplates = templates.size + syntheticGatekeeperTemplates + sevenSignsStaticTemplates;
  // Deduplicated (npcId, skillId, level) assignment rows in loader order.
  // NpcSkills.js skips regular rows for grand-boss NPC ids and appends
  // c4_grand_bosses.json#skillRows afterwards, so the loader audit does the same.
  // The grand-boss skillTemplates override the regular templates for the same
  // skill ids, but the KB semantic stats used here are resolved by skill id and
  // level (the overriding templates carry no extra semantic stats).
  const epicIds = new Set((grandBosses.npcs || []).map((row) => row && row.selfId).filter((id) => typeof id === 'number'));
  const bindings = [];
  const seenBindings = new Set();
  const addBindings = (rows, skipNpcIds) => {
    for (const row of rows || []) {
      if (!row || typeof row.npcId !== 'number' || typeof row.skillId !== 'number') continue;
      if (skipNpcIds && skipNpcIds.has(row.npcId)) continue;
      const level = Number.isFinite(row.level) ? Math.max(1, Math.trunc(row.level)) : 1;
      const key = row.npcId + ':' + row.skillId + ':' + level;
      if (seenBindings.has(key)) continue;
      seenBindings.add(key);
      bindings.push({ npcId: row.npcId, skillId: row.skillId, level });
    }
  };
  const skillsDir = path.join(REPO_ROOT, 'data/Npcs/Skills');
  for (const name of fs.readdirSync(skillsDir).filter((n) => n.endsWith('.json')).sort()) {
    const root = readRepoJson('data/Npcs/Skills/' + name);
    if (Array.isArray(root)) addBindings(root, epicIds);
    else if (root && Array.isArray(root.rows)) addBindings(root.rows, epicIds);
  }
  addBindings(questNpcs.skills || [], epicIds);
  addBindings(grandBosses.skillRows || [], null);

  const kb = new Map();
  for (const row of readRepoJson('data/KnowledgeBase/skills.json')) {
    if (row && typeof row.id === 'number' && typeof row.level === 'number') kb.set(row.id + ':' + row.level, row);
  }
  // Passive skills resolve multiplicatively for target/attacker/PvP multipliers.
  const modifiersByNpc = new Map();
  const contributingSkills = new Set();
  for (const b of bindings) {
    const row = kb.get(b.skillId + ':' + b.level);
    const semantic = row && row.semantic;
    if (!semantic || semantic.skillType !== 'passive') continue;
    const stats = semantic.stats || {};
    for (const [key, value] of Object.entries(stats)) {
      if (!DM_MULT_KEYS.has(key) || typeof value !== 'number' || !Number.isFinite(value)) continue;
      contributingSkills.add(b.skillId + ':' + b.level);
      let entry = modifiersByNpc.get(b.npcId);
      if (!entry) {
        entry = {};
        modifiersByNpc.set(b.npcId, entry);
      }
      entry[key] = (entry[key] === undefined ? 1 : entry[key]) * value;
    }
  }

  const raceMappedByRace = {};
  const raceUnmappedByRace = {};
  const modifierKeyTemplateCounts = {};
  let racePresent = 0;
  let raceMapped = 0;
  let undeadFlag = 0;
  let undeadJs = 0;
  let raceOnlyUndead = 0;
  let passiveModifiedTemplates = 0;
  const loadedModifiers = new Map();
  for (const template of templates.values()) {
    if (template.race) {
      racePresent += 1;
      const stat = dmRaceStat(template.race);
      if (stat) {
        raceMapped += 1;
        raceMappedByRace[template.raceLower] = (raceMappedByRace[template.raceLower] || 0) + 1;
      } else {
        raceUnmappedByRace[template.raceLower] = (raceUnmappedByRace[template.raceLower] || 0) + 1;
      }
    }
    if (template.undeadFlag) undeadFlag += 1;
    if (template.undead) undeadJs += 1;
    if (!template.undeadFlag && template.undead) raceOnlyUndead += 1;
    const modifiers = modifiersByNpc.get(template.selfId);
    if (modifiers && Object.keys(modifiers).length > 0) {
      passiveModifiedTemplates += 1;
      loadedModifiers.set(template.selfId, modifiers);
      for (const key of Object.keys(modifiers)) modifierKeyTemplateCounts[key] = (modifierKeyTemplateCounts[key] || 0) + 1;
    }
  }
  const exampleIds = [409, 15, 956, 1086, 135, 921, 5189, 5198, 10044, 794, 5165, 12001, 12169, 12054, 12055];
  const examples = exampleIds.map((selfId) => {
    const template = templates.get(selfId);
    if (!template) throw new Error('NPC modifier audit example missing ' + selfId);
    return {
      selfId,
      name: template.name,
      sourcePath: template.sourcePath,
      race: template.race,
      undeadFlag: template.undeadFlag,
      undead: template.undead,
      modifiers: loadedModifiers.get(selfId) || {}
    };
  });
  return {
    templates,
    loadedTemplates,
    syntheticGatekeeperTemplates,
    sevenSignsStaticTemplates,
    loadedModifiers,
    racePresent,
    raceMapped,
    raceMappedByRace,
    raceUnmappedByRace,
    undeadFlag,
    undeadJs,
    raceOnlyUndead,
    passiveModifiedTemplates,
    modifierKeyTemplateCounts,
    contributingSkills: [...contributingSkills].sort(),
    examples
  };
}

function collectModifierKeyDomainAudit() {
  const sortKeys = (keys) => [...new Set(keys)].sort();
  const isUnhandledFamily = (key) =>
    DM_MODIFIER_KEY_RE.test(key) &&
    !DM_IMPLEMENTED_KEYS.includes(key) &&
    !DM_HANDLED_EXISTING_KEYS.includes(key);
  const countQuoted = (src, key) => (src.match(new RegExp('"' + key + '"', 'g')) || []).length;

  // Weapon Special Ability stats (numeric map entries, including conditional stats).
  const weaponSa = readRepoJson(DM_SOURCE_FILES.weaponSa);
  const weaponSaOccurrences = {};
  const weaponSaHandledExisting = {};
  const weaponSaUnhandled = [];
  const scanWeaponStats = (stats) => {
    for (const [key, value] of Object.entries(stats || {})) {
      if (typeof value !== 'number') continue;
      if (DM_IMPLEMENTED_KEYS.includes(key)) weaponSaOccurrences[key] = (weaponSaOccurrences[key] || 0) + 1;
      else if (DM_HANDLED_EXISTING_KEYS.includes(key)) weaponSaHandledExisting[key] = (weaponSaHandledExisting[key] || 0) + 1;
      else if (DM_MODIFIER_KEY_RE.test(key)) weaponSaUnhandled.push(key);
    }
  };
  for (const weapon of Object.values(weaponSa.weapons || {})) {
    scanWeaponStats(weapon.stats);
    for (const entry of weapon.conditionalStats || []) scanWeaponStats(entry.stats);
  }

  // Rust stat tables: equipment item skills, armor-set skills and skill rules.
  const equipmentSrc = fs.readFileSync(path.join(REPO_ROOT, DM_SOURCE_FILES.equipmentSkills), 'utf8');
  const armorSetSrc = fs.readFileSync(path.join(REPO_ROOT, DM_SOURCE_FILES.armorSets), 'utf8');
  const skillRuleSrc = fs.readFileSync(path.join(REPO_ROOT, DM_SOURCE_FILES.skillRules), 'utf8');
  const countImplemented = (src) => {
    const out = {};
    for (const key of DM_IMPLEMENTED_KEYS) {
      const count = countQuoted(src, key);
      if (count > 0) out[key] = count;
    }
    return out;
  };
  const countHandledExisting = (src) => {
    const out = {};
    for (const key of DM_HANDLED_EXISTING_KEYS) {
      const count = countQuoted(src, key);
      if (count > 0) out[key] = count;
    }
    return out;
  };
  const equipmentSkillOccurrences = countImplemented(equipmentSrc);
  const armorSetOccurrences = countImplemented(armorSetSrc);
  const skillRuleOccurrences = countImplemented(skillRuleSrc);
  const equipmentHandled = countHandledExisting(equipmentSrc);
  const armorSetHandled = countHandledExisting(armorSetSrc);
  const skillRuleHandled = countHandledExisting(skillRuleSrc);
  const equipmentKeyNames = [...equipmentSrc.matchAll(/key: "([A-Za-z0-9_-]+)"/g)].map((m) => m[1]);
  const armorSetKeyNames = [...armorSetSrc.matchAll(/key: "([A-Za-z0-9_-]+)"/g)].map((m) => m[1]);
  const skillRuleKeyNames = [...skillRuleSrc.matchAll(/"([A-Za-z0-9_-]+)"/g)].map((m) => m[1]);

  // Resistance keys that currently have no numeric data occurrence in any of the
  // four stat sources (the accumulator still supports them for the full snapshot).
  const resistOccurrences = {};
  for (const key of DM_RESIST_KEYS) {
    resistOccurrences[key] =
      (weaponSaOccurrences[key] || 0) +
      (equipmentSkillOccurrences[key] || 0) +
      (armorSetOccurrences[key] || 0) +
      (skillRuleOccurrences[key] || 0);
  }
  const resistKeysWithDataSource = DM_RESIST_KEYS.filter((key) => resistOccurrences[key] > 0);
  const resistKeysWithoutDataSource = DM_RESIST_KEYS.filter((key) => resistOccurrences[key] === 0);

  return {
    implementedKeys: [...DM_IMPLEMENTED_KEYS].sort(),
    handledExistingModifierKeys: [...DM_HANDLED_EXISTING_KEYS].sort(),
    sources: Object.values(DM_SOURCE_FILES),
    weaponSaOccurrences,
    equipmentSkillOccurrences,
    armorSetOccurrences,
    skillRuleOccurrences,
    handledExistingModifierKeyOccurrences: {
      reflectDam: {
        weaponSa: weaponSaHandledExisting.reflectDam || 0,
        equipmentSkills: equipmentHandled.reflectDam || 0,
        armorSets: armorSetHandled.reflectDam || 0,
        skillRules: skillRuleHandled.reflectDam || 0
      }
    },
    resistKeysWithDataSource,
    resistKeysWithoutDataSource,
    unhandledModifierKeysBySource: {
      weaponSa: sortKeys(weaponSaUnhandled),
      equipmentSkills: sortKeys(equipmentKeyNames.filter(isUnhandledFamily)),
      armorSets: sortKeys(armorSetKeyNames.filter(isUnhandledFamily)),
      skillRules: sortKeys(skillRuleKeyNames.filter(isUnhandledFamily))
    }
  };
}

function buildDamageModifiers() {
  const vectors = [];
  const hitCitations = ['l2solo-js-hit-rules', 'l2solo-js-attack', 'lisvus-formulas-combat'];
  const pvpCitations = ['l2solo-js-c4-weapon-sa', 'l2solo-js-attack', 'l2solo-js-weapon-sa-data', 'l2solo-js-equipment-skills-data'];
  const npcAudit = collectNpcDamageModifierAudit();
  const keyAudit = collectModifierKeyDomainAudit();

  // ---- stats.effect_stat_keys: multiplier/additive accumulation from the snapshot ----
  const mulEntries = [
    ['pAtkUndeadMul', 1.3], ['pAtkUndeadMul', 1.2],
    ['pAtk-animals', 1.5], ['pAtk-monsters', 1.5], ['pAtk-mcreatures', 1.5],
    ['pAtk-dragons', 1.5], ['pAtk-giants', 1.5], ['pAtk-insects', 1.5], ['pAtk-plants', 1.5],
    ['bowWpnVuln', 0.84], ['bowWpnVuln', 0.5], ['bluntWpnVuln', 1.1], ['daggerWpnVuln', 0.7],
    ['fireVuln', 1.2], ['waterVuln', 1.3], ['windVuln', 1.4], ['earthVuln', 1.5], ['holyVuln', 0.8], ['darkVuln', 0.9],
    ['pvpPhysDmg', 1.05], ['pvpPhysDmg', 1.02], ['pvpPhysSkillsDmg', 1.05], ['pvpMagicalDmg', 1.05],
  ];
  vectors.push(vec('stats.effect_stat_keys', 'multiplicative-target-pvp-stat-stacking', {
    source: 'EffectStatModifiers::apply_stat multiplication (EffectStats.multiplier)',
    entries: mulEntries.map(([key, value]) => ({ key, value })),
  }, { modifiers: accumulateModifierStats(mulEntries) }, 'f64', hitCitations, 'reference_formula'));
  const resistEntries = [
    ['bleedResist', 30.0], ['bleedResist', 10.0], ['poisonResist', 40.0], ['rootResist', 50.0],
    ['sleepResist', 60.0], ['mentalResist', 70.0], ['stunResist', 20.0], ['cancelResist', 5.0],
    ['fireResist', 15.0], ['waterResist', 16.0], ['windResist', 17.0], ['earthResist', 18.0],
    ['holyResist', 19.0], ['darkResist', 20.0],
  ];
  vectors.push(vec('stats.effect_stat_keys', 'additive-resist-stat-stacking', {
    source: 'EffectStatModifiers::apply_stat addition (EffectStats.add)',
    entries: resistEntries.map(([key, value]) => ({ key, value })),
  }, { modifiers: accumulateModifierStats(resistEntries) }, 'f64', hitCitations, 'reference_formula'));
  vectors.push(vec('stats.effect_stat_keys', 'data-audit-modifier-key-domain', {
    audit: 'modifier_stat_key_domain',
    implementedKeys: [...DM_IMPLEMENTED_KEYS].sort(),
    sources: [
      'data/Items/weapon_sa.json',
      'crates/l2-items-core/src/equipment_skills_data.rs',
      'crates/l2-items-core/src/armor_sets.rs',
      'crates/l2-skills-core/src/skill_rules_data.rs',
    ],
    relation: 'multiplicative keys (attacker bonuses, target weapon/element vulnerabilities, PvP damage) multiply, default 1; trait resistance keys add, default 0',
  }, keyAudit, 'integer+data_census', hitCitations.concat(['l2solo-js-skill-rules-data', 'l2solo-js-equipment-skills-data', 'l2solo-js-weapon-sa-data']), 'reference_data_comparison'));
  vectors[vectors.length - 1].notes =
    'Remaining modifier-family keys still ignored by EffectStatModifiers::apply_stat are listed under unhandledModifierKeysBySource (weapon SA, equipment item skills, armor sets and skill rules), including armor-set absorbDam/bleedVuln/breathAdd/cancelAdd/gainHpMul/paralyzeVuln/poisonVuln/rootVuln/sleepVuln/stunVuln, skill-rule valakasVuln/valakasPhysDmg and trait effect vulnerabilities. reflectDam is already handled by apply_stat and is reported under handledExistingModifierKeyOccurrences, not as unhandled; physicalDmg/magicalDmg do not occur in these data sources. Seven of the 13 resist keys (cancelResist plus the six elemental resists) have no current data source; the accumulator still supports them for the full snapshot.';

  // ---- damage.target_modifiers: HitRules.targetModifier matrix ----
  const targetVec = (id, hit, targetStats, attackerStats, method = 'reference_formula_checked_against_js') => {
    const expected = refTargetModifier(hit, (stat) => (Number.isFinite(Number(targetStats && targetStats[stat])) ? Number(targetStats[stat]) : 1), (stat) => (Number.isFinite(Number(attackerStats && attackerStats[stat])) ? Number(attackerStats[stat]) : 1));
    vectors.push(vec('damage.target_modifiers', id, { hit, targetStats, attackerStats }, { modifier: expected }, 'f64', hitCitations, method));
  };
  const baseHit = { magic: false, skill: false, trait: '', weaponKind: 'Weapon.Sword', race: '', undead: false };
  const allElements = { fireVuln: 1.2, waterVuln: 1.3, windVuln: 0.7, earthVuln: 1.1, holyVuln: 1.4, darkVuln: 0.9 };
  const elementAttacker = { pAtkUndeadMul: 1.3, 'pAtk-animals': 1.5 };
  for (const trait of ['fire', 'water', 'wind', 'earth', 'holy', 'dark']) {
    targetVec('magic-element-' + trait, { ...baseHit, magic: true, skill: true, trait, undead: true, race: 'animal' }, allElements, elementAttacker);
  }
  for (const trait of ['buff', 'physical', '']) {
    targetVec('magic-non-element-' + (trait || 'empty'), { ...baseHit, magic: true, skill: true, trait: trait || '' }, allElements, elementAttacker);
  }
  targetVec('magic-ignores-undead-and-race', { ...baseHit, magic: true, skill: true, trait: 'fire', race: 'animal', undead: true }, allElements, elementAttacker);

  const weaponTarget = { bowWpnVuln: 0.5, bluntWpnVuln: 1.1, daggerWpnVuln: 0.7, fireVuln: 1.2 };
  const weaponCases = [
    ['bow-weapon', { ...baseHit, weaponKind: 'Weapon.Bow' }],
    ['bow-trait-skill', { ...baseHit, trait: 'bow', skill: true }],
    ['bow-trait-non-skill', { ...baseHit, trait: 'bow', skill: false }],
    ['blunt-weapon', { ...baseHit, weaponKind: 'Weapon.Blunt' }],
    ['big-blunt-weapon', { ...baseHit, weaponKind: 'Weapon.BigBlunt' }],
    ['knife-weapon', { ...baseHit, weaponKind: 'Weapon.Knife' }],
    ['dagger-trait-skill', { ...baseHit, trait: 'dagger', skill: true }],
    ['dagger-trait-non-skill', { ...baseHit, trait: 'dagger', skill: false }],
    ['dual-weapon', { ...baseHit, weaponKind: 'Weapon.Dual' }],
    ['pole-weapon', { ...baseHit, weaponKind: 'Weapon.Pole' }],
    ['unarmed', { ...baseHit, weaponKind: 'Weapon.Unarmed' }],
    ['unknown-weapon-kind', { ...baseHit, weaponKind: '' }],
    ['bow-precedence-over-blunt', { ...baseHit, weaponKind: 'Weapon.Blunt', trait: 'bow', skill: true }],
  ];
  for (const [id, hit] of weaponCases) targetVec('weapon-' + id, hit, weaponTarget, {});

  const raceAttacker = { pAtkUndeadMul: 1.3, 'pAtk-animals': 1.5, 'pAtk-monsters': 1.5, 'pAtk-mcreatures': 1.5, 'pAtk-dragons': 1.5, 'pAtk-giants': 1.5, 'pAtk-insects': 1.5, 'pAtk-plants': 1.5 };
  for (const race of Object.keys(DM_RACE_STATS)) {
    targetVec('race-' + race, { ...baseHit, race, weaponKind: 'Weapon.Sword' }, {}, raceAttacker);
  }
  for (const race of ['humanoid', 'demonic', 'castle_guard', 'human', '']) {
    targetVec('race-unmapped-' + (race || 'empty'), { ...baseHit, race }, {}, raceAttacker);
  }
  targetVec('race-case-insensitive', { ...baseHit, race: 'Animal' }, {}, raceAttacker);
  targetVec('race-and-undead-compose', { ...baseHit, race: 'animal', undead: true }, {}, raceAttacker);
  targetVec('undead-only', { ...baseHit, race: 'undead', undead: true }, {}, raceAttacker);
  targetVec('undead-false-with-undead-race', { ...baseHit, race: 'undead', undead: false }, {}, raceAttacker);
  targetVec('composition-knife-undead-animal', { ...baseHit, weaponKind: 'Weapon.Knife', race: 'animal', undead: true }, { daggerWpnVuln: 0.7 }, { pAtkUndeadMul: 1.3, 'pAtk-animals': 1.5 });
  targetVec('composition-bow-undead-animal', { ...baseHit, weaponKind: 'Weapon.Bow', race: 'animal', undead: true }, { bowWpnVuln: 0.5 }, { pAtkUndeadMul: 1.3, 'pAtk-animals': 1.5 });
  targetVec('composition-magic-fire-weakness', { ...baseHit, magic: true, skill: true, trait: 'fire', race: 'animal', undead: true }, { fireVuln: 1.2 }, { pAtkUndeadMul: 1.3 });

  // Data audit: loaded NPC traits and bound passive vulnerability stats.
  vectors.push(vec('damage.target_modifiers', 'data-audit-loaded-npc-traits', {
    audit: 'loaded_npc_traits',
    scope: 'data/Npcs/**, data/Pets/c4-quest-npcs.json and data/RaidBoss/c4_grand_bosses.json (npcs overlay replacing the 12 placeholders; skillRows appended after regular rows); synthetic gatekeeper templates and Seven Signs monster/location NPCs are counted dynamically from data/ without race/undead/passive stats',
    undeadRule: 'NpcTraits.isUndead: traits.undead === true || race === undead',
    raceBonusRule: 'only animal, beast, construct, dragon, giant, insect and plant map to an attacker race-bonus stat',
  }, {
    loadedTemplates: npcAudit.loadedTemplates,
    baseTemplates: npcAudit.templates.size,
    syntheticGatekeeperTemplates: npcAudit.syntheticGatekeeperTemplates,
    sevenSignsStaticTemplates: npcAudit.sevenSignsStaticTemplates,
    racePresent: npcAudit.racePresent,
    raceMapped: npcAudit.raceMapped,
    raceMappedByRace: npcAudit.raceMappedByRace,
    raceUnmappedByRace: npcAudit.raceUnmappedByRace,
    undeadFlag: npcAudit.undeadFlag,
    undeadJs: npcAudit.undeadJs,
    raceOnlyUndead: npcAudit.raceOnlyUndead,
    examples: npcAudit.examples.map((e) => ({ selfId: e.selfId, name: e.name, sourcePath: e.sourcePath, race: e.race, undeadFlag: e.undeadFlag, undead: e.undead })),
  }, 'integer+data_census', ['l2solo-js-npc-traits', 'l2solo-js-npc-skills', 'l2solo-js-npc-data', 'l2solo-js-npcs-data', 'l2solo-js-legacy-npc-data', 'l2solo-js-ancient-battleground-data', 'l2solo-js-antharas-lair-data', 'l2solo-js-alligator-island-data', 'l2solo-js-raid-bosses-data', 'l2solo-js-quest-npcs-data'], 'reference_data_comparison'));
  vectors.push(vec('damage.target_modifiers', 'data-audit-loaded-npc-passive-modifiers', {
    audit: 'loaded_npc_passive_modifiers',
    scope: 'data/Npcs/Skills/*.json (grand-boss regular rows skipped), data/Pets/c4-quest-npcs.json#skills, data/RaidBoss/c4_grand_bosses.json#skillRows and data/KnowledgeBase/skills.json passive stats resolved for loaded NPC templates after the Grand Boss overlay; 32 synthetic gatekeeper + 26 Seven Signs templates carry no passive modifiers',
    formula: 'per template: multiply every bound passive target-bonus/vulnerability stat (default 1)',
  }, {
    passiveModifiedTemplates: npcAudit.passiveModifiedTemplates,
    modifierKeyTemplateCounts: npcAudit.modifierKeyTemplateCounts,
    contributingSkills: npcAudit.contributingSkills,
    examples: npcAudit.examples.filter((e) => Object.keys(e.modifiers).length > 0).map((e) => ({ selfId: e.selfId, name: e.name, modifiers: e.modifiers })),
  }, 'integer+data_census', ['l2solo-js-npc-skills', 'l2solo-js-npc-skills-data', 'l2solo-js-skill-knowledgebase', 'l2solo-js-cold-combat-profile', 'l2solo-js-ancient-battleground-data', 'l2solo-js-antharas-lair-data', 'l2solo-js-alligator-island-data', 'l2solo-js-raid-bosses-data', 'l2solo-js-quest-npcs-data', 'l2solo-js-npc-data'], 'reference_data_comparison'));

  // Data examples: real loaded NPC target stats combined with hit terms.
  const npcExample = (id, label, hit, attackerStats) => {
    const template = npcAudit.templates.get(id);
    if (!template) throw new Error('NPC target example missing ' + id);
    const targetStats = { ...(npcAudit.loadedModifiers.get(id) || {}) };
    const resolvedHit = { ...baseHit, ...hit, race: template.race, undead: template.undead };
    targetVec('npc-' + id + '-' + label, resolvedHit, targetStats, attackerStats, 'reference_data_and_formula');
  };
  npcExample(956, 'blunt-undead-bonus', { weaponKind: 'Weapon.Blunt' }, { pAtkUndeadMul: 1.3 });
  npcExample(956, 'sword-undead-bonus', { weaponKind: 'Weapon.Sword' }, { pAtkUndeadMul: 1.3 });
  npcExample(956, 'holy-magic-weakness', { magic: true, skill: true, trait: 'holy' }, { pAtkUndeadMul: 1.3 });
  npcExample(1086, 'bow-weakness', { weaponKind: 'Weapon.Bow' }, {});
  npcExample(1086, 'wind-magic-weakness', { magic: true, skill: true, trait: 'wind' }, {});
  npcExample(135, 'bow-weakness-with-beast-bonus', { weaponKind: 'Weapon.Bow' }, { 'pAtk-monsters': 1.5 });
  npcExample(921, 'quest-bow-weakness', { weaponKind: 'Weapon.Bow' }, {});
  npcExample(409, 'race-only-undead-bonus', { weaponKind: 'Weapon.Sword' }, { pAtkUndeadMul: 1.3 });
  npcExample(10044, 'boss-race-only-undead-bonus', { weaponKind: 'Weapon.Sword' }, { pAtkUndeadMul: 1.3 });
  npcExample(5198, 'gremlin-control', { weaponKind: 'Weapon.Sword' }, { pAtkUndeadMul: 1.3, 'pAtk-animals': 1.5 });
  npcExample(794, 'insect-physical-bonus', { weaponKind: 'Weapon.Sword' }, { 'pAtk-insects': 1.5 });

  // ---- pvp.damage_multiplier: playable-only attacker PvP stat ----
  const pvpVec = (id, attackerPlayable, targetPlayable, kind, attackerStats) => {
    const attackerId = attackerPlayable ? 2000000 : 1000000;
    const targetId = targetPlayable ? 2100000 : 1000000;
    vectors.push(vec('pvp.damage_multiplier', id, { attackerPlayable, targetPlayable, kind, attackerId, targetId, attackerStats }, { multiplier: refPvpMultiplier(attackerPlayable, targetPlayable, kind, attackerStats) }, 'f64', pvpCitations, 'reference_formula_checked_against_js'));
  };
  const pvpStats = { pvpPhysDmg: 1.05, pvpPhysSkillsDmg: 1.06, pvpMagicalDmg: 1.07 };
  for (const kind of ['melee', 'skill', 'magic']) {
    pvpVec('playable-' + kind, true, true, kind, pvpStats);
  }
  for (const kind of ['melee', 'skill', 'magic']) {
    pvpVec('npc-attacker-' + kind, false, true, kind, pvpStats);
    pvpVec('npc-target-' + kind, true, false, kind, pvpStats);
    pvpVec('npc-both-' + kind, false, false, kind, pvpStats);
  }
  pvpVec('identity-no-blanket-halving', true, true, 'melee', { pvpPhysDmg: 1.0, pvpPhysSkillsDmg: 1.0, pvpMagicalDmg: 1.0 });
  pvpVec('stacked-focus-sa-melee', true, true, 'melee', { pvpPhysDmg: 1.05 * 1.02, pvpPhysSkillsDmg: 1.05, pvpMagicalDmg: 1.05 });
  pvpVec('missing-stat-defaults-to-one', true, true, 'skill', {});
  for (const [id, attackerId, targetId] of [
    ['id-threshold-below', 1999999, 2000000],
    ['id-threshold-at', 2000000, 2100000],
    ['id-threshold-above', 2100000, 2200000],
    ['id-threshold-target-npc', 2000000, 1999999],
  ]) {
    const attackerPlayable = isPlayableEntityId(attackerId);
    const targetPlayable = isPlayableEntityId(targetId);
    vectors.push(vec('pvp.damage_multiplier', id, { attackerPlayable, targetPlayable, attackerId, targetId, kind: 'melee', attackerStats: { pvpPhysDmg: 1.05 } }, { attackerPlayable, targetPlayable, multiplier: refPvpMultiplier(attackerPlayable, targetPlayable, 'melee', { pvpPhysDmg: 1.05 }) }, 'f64+integer', pvpCitations, 'reference_formula_checked_against_js'));
  }
  const weaponSa = readRepoJson('data/Items/weapon_sa.json');
  const pvpWeaponIds = Object.entries(weaponSa.weapons || {})
    .filter(([, weapon]) => DM_PVP_KEYS.every((key) => weapon && weapon.stats && typeof weapon.stats[key] === 'number'))
    .map(([id]) => Number(id))
    .sort((a, b) => a - b);
  const pvpValues = [...new Set(pvpWeaponIds.flatMap((id) => DM_PVP_KEYS.map((key) => weaponSa.weapons[id].stats[key])))].sort((a, b) => a - b);
  const equipmentPvp = {};
  for (const key of DM_PVP_KEYS) {
    const count = (fs.readFileSync(path.join(REPO_ROOT, 'crates/l2-items-core/src/equipment_skills_data.rs'), 'utf8').match(new RegExp('"' + key + '"', 'g')) || []).length;
    equipmentPvp[key] = count;
  }
  vectors.push(vec('pvp.damage_multiplier', 'data-audit-pvp-damage-sources', {
    audit: 'pvp_damage_stat_sources',
    scope: 'data/Items/weapon_sa.json weapon stats and crates/l2-items-core/src/equipment_skills_data.rs equipment item skill stats',
    channelRule: 'melee -> pvpPhysDmg, physical skill/blow -> pvpPhysSkillsDmg, magic -> pvpMagicalDmg',
  }, {
    weaponSaPvpWeaponCount: pvpWeaponIds.length,
    weaponSaPvpWeaponIds: pvpWeaponIds,
    weaponSaPvpValues: pvpValues,
    weaponSaPvpKeyOccurrences: Object.fromEntries(DM_PVP_KEYS.map((key) => [key, pvpWeaponIds.filter((id) => weaponSa.weapons[id].stats[key] === pvpValues[0]).length])),
    equipmentSkillPvpKeyOccurrences: equipmentPvp,
    examples: pvpWeaponIds.includes(6602) ? {
      '6602': { name: weaponSa.weapons['6602'].name, stats: weaponSa.weapons['6602'].stats },
      '6607': { name: weaponSa.weapons['6607'].name, stats: weaponSa.weapons['6607'].stats },
      '4831': { name: weaponSa.weapons['4831'].name, stats: weaponSa.weapons['4831'].stats },
    } : {},
  }, 'integer+data_census', ['l2solo-js-weapon-sa-data', 'l2solo-js-c4-weapon-sa', 'l2solo-js-equipment-skills-data'], 'reference_data_comparison'));

  addFile('damage-modifiers.json', makeFile(['stats.effect_stat_keys', 'damage.target_modifiers', 'pvp.damage_multiplier'], {
    generator: 'verification/c4/gen-oracle-vectors.mjs',
    referenceCommit: JS_REF_COMMIT,
    methods: ['reference_formula', 'reference_formula_checked_against_js', 'reference_data_and_formula', 'reference_data_comparison'],
    citationIds: [],
  }, vectors));
}

// ---- D2 data-invariant audit vectors (data-derived baseline, issue 318) ----
let d2DataAudit = null;
let d2ReconciliationAudit = null;
function buildD2DataBaseline() {
  const audit = collectD2Audit();
  d2DataAudit = audit;
  const e = audit.expected;
  const catalogCitations = ["l2solo-js-item-template-index", "l2solo-js-datacache", "l2solo-js-item", "l2solo-data-items-tree"];
  const recipeCitations = ["l2solo-js-c4-recipe-items", "l2solo-data-recipes-csv"];
  const rewardCitations = ["l2solo-js-datacache", "l2solo-js-npc-rewards", "l2solo-js-quest-npcs-data", "l2solo-data-rewards-tree", "l2solo-data-grand-bosses"];
  const shopCitations = ["l2solo-js-npc-shop-buy-lists", "l2solo-js-item-template-index", "l2solo-js-c4-late-town-gatekeepers", "l2solo-rust-data-loader", "l2solo-data-shop-buy-lists", "l2solo-data-npcs-tree"];
  const method = "data_census_checked_against_baseline";
  const vectors = [];
  vectors.push(vec("item.data_reference_integrity", "item-catalog-census", { audit: "item_catalog_census", scope: "data/Items/{Armors,Weapons,Others}/*.json plus data/RaidBoss/c4_grand_bosses.json items[]" }, {
    subdirectories: e.itemCatalog.subdirectories,
    unexpectedSubdirectories: e.itemCatalog.unexpectedSubdirectories,
    missingSubdirectories: e.itemCatalog.missingSubdirectories,
    files: e.itemCatalog.files,
    nonArrayFiles: e.itemCatalog.nonArrayFiles,
    arrayRows: e.itemCatalog.arrayRows,
    rowsWithoutValidSelfId: e.itemCatalog.rowsWithoutValidSelfId,
    uniqueSelfIds: e.itemCatalog.uniqueSelfIds,
    fullCatalogSelfIds: e.itemCatalog.fullCatalogSelfIds,
    grandBossItemIds: e.itemCatalog.grandBossItemIds,
    grandBossOverlapsCatalog: e.itemCatalog.grandBossOverlapsCatalog,
  }, "integer+data_census", catalogCitations, method));
  vectors.push(vec("item.data_reference_integrity", "duplicate-self-ids", { audit: "duplicate_item_self_ids", scope: "first-match-wins duplicate rows across the item catalogs" }, { count: e.itemCatalog.duplicates.length, entries: e.itemCatalog.duplicates }, "integer+data_census", catalogCitations, method));
  vectors.push(vec("item.data_reference_integrity", "stackable-flag-census", { audit: "item_stackable_flag_census", scope: "unique data/Items templates plus the grand-boss overlay" }, e.itemStackableFlags, "integer+data_census", catalogCitations, method));
  vectors.push(vec("item.data_reference_integrity", "price-mass-bounds", { audit: "item_price_mass_bounds", scope: "all physical item rows plus the effective first-match catalog" }, e.itemPriceMass, "integer+data_census", catalogCitations, method));
  vectors.push(vec("item.data_reference_integrity", "recipe-reference-closure", { audit: "recipe_item_reference_closure", scope: "data/Recipes/recipes.csv references against the full item catalog" }, e.recipeReferenceClosure, "integer+data_census", recipeCitations.concat(["l2solo-js-item-template-index"]), method));
  vectors.push(vec("item.data_reference_integrity", "reward-reference-closure", { audit: "npc_reward_spoil_reference_closure", scope: "data/Npcs/Rewards/*.json" }, e.rewards, "integer+data_census", rewardCitations, method));
  vectors.push(vec("item.data_reference_integrity", "quest-reward-and-epic-drop-closure", { audit: "quest_reward_and_epic_drop_reference_closure", scope: "data/Pets/c4-quest-npcs.json rewards[] and data/RaidBoss/c4_grand_bosses.json epicDrops[]" }, { questRewards: e.questRewards, epicDrops: e.epicDrops }, "integer+data_census", rewardCitations, method));
  vectors.push(vec("item.data_reference_integrity", "shop-buy-list-closure", { audit: "npc_shop_buy_list_reference_closure", scope: "embedded buy-list data table, NPC/fallback references and raw NPC rows" }, e.shopBuyLists, "integer+data_census", shopCitations, method));
  vectors.push(vec("craft.recipe_data", "recipe-census", { audit: "recipe_csv_census", scope: "data/Recipes/recipes.csv" }, e.recipes, "integer+data_census", recipeCitations, method));
  const collision = vec("craft.recipe_data", "recipe-lookup-collision", { audit: "recipe_scroll_lookup_collision", scope: "duplicate recipeItemId first-match-wins lookup" }, {
    uniqueRecipeIds: e.recipes.uniqueRecipeIds,
    uniqueRecipeItemIds: e.recipes.uniqueRecipeItemIds,
    duplicateRecipeIds: e.recipes.duplicateRecipeIds,
    duplicateRecipeItemIds: e.recipes.duplicateRecipeItemIds,
  }, "integer+data_census", ["l2solo-js-c4-recipe-items", "l2solo-js-item-template-index", "l2solo-data-recipes-csv"], method);
  collision.notes = "Pre-cutover C4RecipeItems.loadRecipeItems keeps the first row per recipeItemId: scroll 5008 selects recipe 138 and recipe 436 is shadowed by the lookup even though both rows carry the same craft fields.";
  vectors.push(collision);
  const { recipes: parsedRecipes } = parseRecipeCsv();
  const parsedById = new Map(parsedRecipes.map((recipe) => [recipe.recipeId, recipe]));
  const anchors = {
    1: { productId: 17, productCount: 500, mpCost: 30, successRate: 100 },
    143: { productId: 1341, productCount: 650, mpCost: 80, successRate: 100 },
    680: { type: "common", recipeItemId: 6920, productId: 6909, mpCost: 75, successRate: 100 },
    782: { type: "common", recipeItemId: 7700, productId: 7696, mpCost: 138, successRate: 100 },
  };
  for (const recipeId of [1, 138, 436, 143, 680, 782]) {
    const recipe = parsedById.get(recipeId);
    if (!recipe) throw new Error("recipe parse example missing recipeId " + recipeId);
    for (const [key, value] of Object.entries(anchors[recipeId] || {})) {
      if (JSON.stringify(recipe[key]) !== JSON.stringify(value)) throw new Error("recipe parse example " + recipeId + " anchor " + key + " drifted");
    }
    vectors.push(vec("craft.recipe_data", "recipe-parse-" + recipeId, { recipeId }, {
      type: recipe.type,
      name: recipe.name,
      recipeId: recipe.recipeId,
      recipeItemId: recipe.recipeItemId,
      level: recipe.level,
      materials: recipe.materials,
      productId: recipe.productId,
      productCount: recipe.productCount,
      npcFee: recipe.npcFee,
      mpCost: recipe.mpCost,
      successRate: recipe.successRate,
    }, "integer+data_parse", recipeCitations, "data_parse_census"));
  }
  // ---- D2-11 full C4 reference reconciliation vectors (public-safe snapshots + local snapshot) ----
  const reconVectors = [];
  const reconciliation = collectD2Reconciliation();
  d2ReconciliationAudit = reconciliation;
  const r = reconciliation.expected;
  const fullC4Citations = ["lisvus-c4-items-xml", "lisvus-c4-recipes-csv", "l2solo-data-recipes-csv", "l2solo-data-items-tree", "l2solo-js-item-template-index", "l2solo-js-c4-recipe-items"];
  const reconMethod = "data_census_checked_against_reconciliation_baseline";
  reconVectors.push(vec("shop.price_resolution", "full-c4-item-catalog-census", { audit: "full_c4_item_snapshot_census", scope: "verification/c4/data-audit/c4-full-item-snapshot.json" }, r.fullC4ItemSnapshot, "integer+data_census", fullC4Citations, reconMethod));
  reconVectors.push(vec("shop.price_resolution", "local-snapshot-gap-census", { audit: "local_snapshot_vs_full_c4", scope: "data/Items plus data/RaidBoss/c4_grand_bosses.json items[] vs full C4 item snapshot" }, r.localSnapshot, "integer+data_census", fullC4Citations, reconMethod));
  const stackVec = vec("shop.price_resolution", "stackable-canonical-census", { audit: "stackable_canonical_vs_local", scope: "four-build canonical stackable, public C4 is_stackable and local explicit flags" }, r.localReconciliation.stackable, "integer+data_census", fullC4Citations, reconMethod);
  stackVec.notes = "Canonical stackable is four-build primary: 5,455 true / 2,394 false. Public C4 marks 5,465 true (10 dummy quest items 6623-6632 diverge). Local explicit: 3,763 true / 651 false / 1,670 missing (+3 overlay, all canonical false); deviations 200 local false to canonical true, 22 local true to canonical false.";
  reconVectors.push(stackVec);
  const numericVec = vec("shop.price_resolution", "item-numeric-canonical-audit", { audit: "item_numeric_canonical_audit", scope: "local item price/weight/display-name vs canonical full C4 snapshot" }, r.localReconciliation.numeric, "integer+data_census", fullC4Citations, reconMethod);
  numericVec.notes = "Canonical is four-build primary. Price deviations: 11 (990-1000 raw armor/price 37/weight 60; local Other.Quest projection 0/0). Weight deviations: 18 (16 vs both sources, 2 where public diverges: 6316 four-build 30/public 10, 3031 four-build 10/public 5).";
  reconVectors.push(numericVec);
  reconVectors.push(vec("shop.price_resolution", "duplicate-self-ids-reference", { audit: "duplicate_self_ids_canonical_vs_local", scope: "duplicate selfIds 5550-5554 across local catalogs and canonical single rows" }, r.localReconciliation.duplicateSelfIds, "integer+data_census", fullC4Citations, reconMethod));
  reconVectors.push(vec("shop.price_resolution", "shop-list-71-npc-7420", { audit: "shop_buy_list_reconciliation", scope: "embedded shop buy lists, list 71 duplicate and public C4 shop 71 reference" }, r.localReconciliation.shopBuyList71, "integer+data_census", fullC4Citations, reconMethod));
  reconVectors.push(vec("shop.price_resolution", "seven-signs-item-closure", { audit: "seven_signs_item_reference_closure", scope: "data/World/c4_seven_signs.json item ids vs full C4 snapshot" }, r.localReconciliation.sevenSigns, "integer+data_census", fullC4Citations, reconMethod));
  reconVectors.push(vec("shop.price_resolution", "issue-data-parts-closure", { audit: "issue_data_parts_closure", scope: "fishing rods, SP scroll items, dimensional diamond exchanges, Grand Boss overlay and Seven Signs data parts" }, r.localReconciliation.issueDataParts, "integer+data_census", fullC4Citations, reconMethod));
  reconVectors.push(vec("shop.price_resolution", "recipe-closure-full-c4", { audit: "recipe_reference_closure_against_full_c4", scope: "782 public/canonical recipes vs full C4 item snapshot" }, { publicCsv: r.referenceClosure.recipePublicCsv, canonical: r.referenceClosure.recipeCanonical }, "integer+data_census", fullC4Citations, reconMethod));
  const localClosureVec = vec("shop.price_resolution", "recipe-closure-local-snapshot", { audit: "recipe_reference_closure_against_local_snapshot", scope: "782 recipes vs local item catalog (public CSV and canonical four-build NPC fee)" }, { publicCsv: r.localReconciliation.recipeClosurePublicCsv, canonical: r.localReconciliation.recipeClosureCanonical }, "integer+data_census", fullC4Citations, reconMethod);
  localClosureVec.notes = "Public CSV closure: 7,779 references / 634 missing / 179 ids / 133 recipes (includes 101 NPC-fee refs because the public CSV fee repeats the scroll id). Canonical four-build closure: 6,865 references / 533 missing / 179 ids / 133 recipes (0 NPC-fee missing; 101 scroll + 374 material + 58 product).";
  reconVectors.push(localClosureVec);
  const sourceVec = vec("shop.price_resolution", "recipe-source-catalog-closure", { audit: "recipe_source_catalog_closure", scope: "data/Recipes/c4_high_grade_recipe_quests.json 11 source quests / Q1007-Q1013 contracts" }, r.localReconciliation.recipeSource, "integer+data_census", fullC4Citations, reconMethod);
  sourceVec.notes = "11 source quests, 7 contracts Q1007-Q1013, 125 selfIds (123 referenced + 2 requires), 123 referenced ids / 62 missing local, contracts 113 ids / 56 missing local; all 123 resolve in the full C4 snapshot; Q1007-Q1013 are not registered in the native quest runtime (Goal v15 one-pass clean-core runtime-equivalence obligation).";
  reconVectors.push(sourceVec);
  const feeVec = vec("shop.price_resolution", "recipe-npc-fee-canonical-vs-public", { audit: "recipe_npc_fee_canonical_vs_public", scope: "782 recipes: four-build canonical NPC fees vs public CSV constant fee" }, r.localReconciliation.recipeNpcFee, "integer+data_census", fullC4Citations, reconMethod);
  feeVec.notes = "All 782 rows match on every non-fee field. Canonical four-build NPC fee: 325 two-entry rows (scroll + adena 0..1,226,000; 134 distinct; none 5,400,000) and 457 empty rows. Public CSV: all 782 rows carry [scroll(1)],[57(5400000)]. NPC fee is parsed/audited but unused by craft runtime.";
  reconVectors.push(feeVec);
  const dupScrollVec = vec("shop.price_resolution", "recipe-5008-canonical-duplicate", { audit: "recipe_5008_canonical_duplicate", scope: "duplicate scroll 5008 maps recipes 138 and 436" }, { canonical: r.fullC4ItemSnapshot.duplicateScroll, localDuplicateRecipeItemIds: e.recipes.duplicateRecipeItemIds }, "integer+data_census", fullC4Citations, reconMethod);
  dupScrollVec.notes = "Both public recipe CSV and four-build recipe data hold two identical rows for scroll 5008 (recipes 138 and 436, otherwise identical); first-match lookup keeps 138 and 436 is shadowed. Documented canonical edge, not a local-only defect.";
  reconVectors.push(dupScrollVec);
  reconVectors.push(vec("shop.price_resolution", "recipe-public-data-identity", { audit: "recipe_public_data_identity", scope: "data/Recipes/recipes.csv vs public C4 recipe CSV and canonical four-build rows" }, { rows: r.localReconciliation.recipeNpcFee.rows, publicCsvSha256: d2DataAudit.sourceFiles["data/Recipes/recipes.csv"], canonicalNonFeeMatch: r.localReconciliation.recipeNpcFee.nonFeeFieldsMatch, publicFeeConstantRows: r.localReconciliation.recipeNpcFee.publicFeeConstantRows, canonicalTwoEntryRows: r.localReconciliation.recipeNpcFee.canonicalTwoEntryRows, canonicalEmptyRows: r.localReconciliation.recipeNpcFee.canonicalEmptyRows }, "integer+data_census", fullC4Citations, reconMethod));
  addFile("item-data-invariants.json", makeFile(["item.data_reference_integrity", "craft.recipe_data"], {
    generator: "verification/c4/gen-oracle-vectors.mjs",
    referenceCommit: JS_REF_COMMIT,
    dataBaseline: "verification/c4/data-audit/d2-baseline.json",
    methods: ["data_census", "data_parse"],
    citationIds: [],
  }, vectors));
  addFile("d2-reconciliation.json", makeFile(["shop.price_resolution"], {
    generator: "verification/c4/gen-oracle-vectors.mjs",
    referenceCommit: JS_REF_COMMIT,
    reconciliationBaseline: "verification/c4/data-audit/d2-reconciliation-baseline.json",
    methods: ["data_census_checked_against_reconciliation_baseline"],
    citationIds: ["lisvus-c4-items-xml", "lisvus-c4-recipes-csv"],
  }, reconVectors, { references: { note: "D2 full-C4 reconciliation audit vectors (14: 8 item/stackable/numeric/shop/reward closure + 6 recipe closure/NPC-fee/public-identity) split out of item-data-invariants.json so the blocking item.data_reference_integrity and craft.recipe_data rules keep their original 16 local-invariant vectors against the frozen adapter. Assigned to the non-blocking shop.price_resolution rule (no adapter execution; uncovered, advisory) because the data-owned reconciliation vectors are data-census audits beyond the frozen adapter contract; full C4 snapshot: 7,849 ids = 7,838 public C4 + 11 four-build-only." } }));
}

function crossCheckD2DataBaseline() {
  if (!d2DataAudit) throw new Error("D2 data audit snapshot was not collected");
  const baselinePath = path.join(HERE, "data-audit", "d2-baseline.json");
  if (!fs.existsSync(baselinePath)) throw new Error("D2 data audit baseline missing: verification/c4/data-audit/d2-baseline.json");
  const baseline = JSON.parse(fs.readFileSync(baselinePath, "utf8"));
  if (!baseline || typeof baseline !== "object" || typeof baseline.expected !== "object" || typeof baseline.sourceFiles !== "object" || typeof baseline.referenceFiles !== "object") throw new Error("D2 data audit baseline is malformed");
  const errors = [];
  const compareHashes = (label, expectedMap, currentMap) => {
    const a = expectedMap || {}; const b = currentMap || {};
    for (const rel of [...new Set([...Object.keys(a), ...Object.keys(b)])].sort()) {
      if (a[rel] !== b[rel]) errors.push(label + " " + rel + ": baseline " + String(a[rel]).slice(0, 12) + " vs current " + String(b[rel]).slice(0, 12));
    }
  };
  compareHashes("sourceFiles", baseline.sourceFiles, d2DataAudit.sourceFiles);
  compareHashes("referenceFiles", baseline.referenceFiles, d2DataAudit.referenceFiles);
  if (JSON.stringify(baseline.fullC4Reference || null) !== JSON.stringify(d2DataAudit.fullC4Reference || null)) {
    errors.push("fullC4Reference snapshot differs from the computed audit snapshot (run the data-audit script --check for the detailed diff)");
  }
  if (JSON.stringify(baseline.expected) !== JSON.stringify(d2DataAudit.expected)) {
    errors.push("expected snapshot differs from the computed audit snapshot (run the data-audit script --check for the detailed diff)");
  }
  if (!d2ReconciliationAudit) throw new Error("D2 reconciliation snapshot was not collected");
  const reconPath = path.join(HERE, "data-audit", "d2-reconciliation-baseline.json");
  if (!fs.existsSync(reconPath)) errors.push("D2 reconciliation baseline missing: verification/c4/data-audit/d2-reconciliation-baseline.json");
  else {
    const reconBaseline = JSON.parse(fs.readFileSync(reconPath, "utf8"));
    if (!reconBaseline || typeof reconBaseline !== "object" || typeof reconBaseline.expected !== "object" || typeof reconBaseline.referenceFiles !== "object") errors.push("D2 reconciliation baseline is malformed");
    else {
      compareHashes("reconciliation referenceFiles", reconBaseline.referenceFiles, d2ReconciliationAudit.referenceFiles);
      if (JSON.stringify(reconBaseline.expected) !== JSON.stringify(d2ReconciliationAudit.expected)) errors.push("reconciliation expected snapshot differs from the computed audit snapshot (run l2-base-c4-verifier --c4-d2-reconciliation --check for the detailed diff)");
    }
  }
  if (errors.length) {
    throw new Error("D2 data audit/reconciliation baseline is stale or drifted; review the data change and refresh the baseline before regenerating vectors:\n  - " + errors.join("\n  - "));
  }
}

function refResidenceReport(input) {
  const nTax = Number(input.nTax) || 0;
  const complement = Number(input.residenceTaxComplement) || 0;
  const gross = Math.trunc(Math.max(0, 100 - complement) / 100 * nTax);
  const parentId = Number(input.parentId) || 0;
  let parentTribute = 0, childTemporaryIncome = gross, parentIncome = 0;
  if (parentId > 0) {
    parentTribute = Math.trunc((Number(input.tributeRate) || 0) / 100 * gross);
    childTemporaryIncome = gross - parentTribute;
    parentIncome = parentTribute;
  }
  return { nTax, residenceTaxComplement: complement, gross, parentId, tributeRate: Number(input.tributeRate) || 0, parentTribute, childTemporaryIncome, parentIncome, reportedToParent: parentId > 0 };
}
function buildShopTax() {

  const citations = [
    "l2solo-js-castle-finance", "l2solo-js-castle-services", "l2solo-js-buy-shop",
    "l2solo-js-purchase", "l2solo-js-seven-signs", "l2solo-js-seven-signs-rules",
    "l2solo-js-npc-sell-rules", "lisvus-castle", "lisvus-request-buy-item",
  ];
  const vectors = [];
  const push = (id, inputs, expected, arithmetic, extra = {}) => {
    const vector = vec("shop.castle_tax", id, inputs, expected, arithmetic, citations, "reference_formula_checked_against_js");
    Object.assign(vector, extra);
    vectors.push(vector);
    return vector;
  };
  // 1. Seven Signs Strife tax ceiling: `[15, 5, 25][strife()]`.
  const strifeCases = [
    { id: "none", period: 0, winner: 0, ownersStrife: 0 },
    { id: "validate-dawn", period: 3, winner: 2, ownersStrife: 2 },
    { id: "validate-dusk", period: 3, winner: 1, ownersStrife: 1 },
    { id: "validate-draw", period: 3, winner: 0, ownersStrife: 0 },
    { id: "validate-uncontrolled", period: 3, winner: 2, ownersStrife: 1 },
    { id: "compete", period: 1, winner: 2, ownersStrife: 2 },
  ];
  for (const c of strifeCases) {
    const inputs = { period: c.period, winner: c.winner, ownersStrife: c.ownersStrife };
    push("tax-limit-" + c.id, inputs, refStrifeTax(inputs), "integer");
  }
  // 2. taxQuote = floor(price * min(tax, taxLimit) / 100); per-item display price.
  const quoteCases = [
    [0, 15, 15], [1, 15, 15], [33, 15, 15], [100, 15, 15], [163202, 15, 15],
    [100, 20, 15], [100, 20, 5], [100, 20, 25], [100, 0, 15], [33, 25, 5],
    [2_147_483_647, 15, 15],
  ];
  for (const [price, taxPct, taxLimitPct] of quoteCases) {
    const inputs = { price, taxPct, taxLimitPct };
    const expected = { tax: refTaxQuote(price, taxPct, taxLimitPct), displayPrice: refDisplayPrice(price, taxPct, taxLimitPct) };
    const vector = push("tax-quote-" + price + "-tax" + taxPct + "-limit" + taxLimitPct, inputs, expected, "integer");
    if (price === 33 && taxPct === 15 && taxLimitPct === 15) {
      vectors[vectors.length - 1].notes = "Per-item floor tax: 33 * 15 / 100 = 4.95 -> 4, so the displayed price is 37.";
    }
  }
  // 3. Per-item display floor vs aggregate purchase floor.
  const displayCases = [
    { id: "33x2-at-15", basePrice: 33, count: 2, taxPct: 15, taxLimitPct: 15 },
    { id: "33x3-at-15", basePrice: 33, count: 3, taxPct: 15, taxLimitPct: 15 },
    { id: "883x3-at-15-short-sword", basePrice: 883, count: 3, taxPct: 15, taxLimitPct: 15 },
    { id: "100x2-at-15", basePrice: 100, count: 2, taxPct: 15, taxLimitPct: 15 },
    { id: "883x1-at-0", basePrice: 883, count: 1, taxPct: 0, taxLimitPct: 15 },
    { id: "33x2-at-20-limit-5", basePrice: 33, count: 2, taxPct: 20, taxLimitPct: 5 },
  ];
  for (const c of displayCases) {
    const subtotal = c.basePrice * c.count;
    const charge = refPurchaseCharge(subtotal, c.taxPct, c.taxLimitPct);
    if (!charge) throw new Error("display case over Adena cap: " + c.id);
    const inputs = { basePrice: c.basePrice, count: c.count, taxPct: c.taxPct, taxLimitPct: c.taxLimitPct };
    const displayUnit = refDisplayPrice(c.basePrice, c.taxPct, c.taxLimitPct);
    const expected = { displayUnit, displaySum: displayUnit * c.count, subtotal, tax: charge.tax, charge: charge.charge };
    const vector = push("display-vs-charge-" + c.id, inputs, expected, "integer");
    if (c.id === "33x2-at-15") {
      vector.notes = "Two 33-Adena items: displayed 37 + 37 = 74, charged 66 + floor(9.9) = 75.";
    }
  }
  // 4. Quote existence and invalidation (owner, tax, tax limit, range is runtime).
  const quoteStates = [
    { id: "ownerless-to-ownerless", initial: { castleId: 1, ownerClanId: null, taxPct: 15, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: null, taxPct: 15, taxLimitPct: 15 } },
    { id: "ownerless-to-taxed", initial: { castleId: 1, ownerClanId: null, taxPct: 15, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 10, taxPct: 15, taxLimitPct: 15 } },
    { id: "owner-change", initial: { castleId: 1, ownerClanId: 10, taxPct: 15, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 11, taxPct: 15, taxLimitPct: 15 } },
    { id: "tax-change", initial: { castleId: 1, ownerClanId: 10, taxPct: 15, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 10, taxPct: 5, taxLimitPct: 15 } },
    { id: "limit-lowers-rate", initial: { castleId: 1, ownerClanId: 10, taxPct: 20, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 10, taxPct: 20, taxLimitPct: 5 } },
    { id: "limit-raises-rate", initial: { castleId: 1, ownerClanId: 10, taxPct: 20, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 10, taxPct: 20, taxLimitPct: 25 } },
    { id: "tax-goes-to-zero", initial: { castleId: 1, ownerClanId: 10, taxPct: 15, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 10, taxPct: 0, taxLimitPct: 15 } },
    { id: "owner-lost", initial: { castleId: 1, ownerClanId: 10, taxPct: 15, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: null, taxPct: 15, taxLimitPct: 15 } },
    { id: "unchanged-taxed", initial: { castleId: 1, ownerClanId: 10, taxPct: 10, taxLimitPct: 15 }, current: { castleId: 1, ownerClanId: 10, taxPct: 10, taxLimitPct: 25 } },
  ];
  for (const c of quoteStates) {
    const inputs = { initial: c.initial, current: c.current };
    const expected = {
      initialQuote: refShopTaxQuote(c.initial),
      currentQuote: refShopTaxQuote(c.current),
      changed: refQuoteChanged(c.initial, c.current),
    };
    push("quote-" + c.id, inputs, expected, "boolean+integer");
  }
  // 5. distributeTax: Aden tribute, caps and no-tribute branches.
  const seller = (treasury) => ({ castleId: 1, ownerClanId: 10, taxPct: 15, treasury });
  const aden = (ownerClanId, treasury, taxPct = 5) => ({ castleId: 5, ownerClanId, taxPct, treasury });
  const distCases = [
    { id: "no-aden-snapshot", seller: seller(0), aden: null, taxLimitPct: 15, tax: 75 },
    { id: "aden-unowned", seller: seller(0), aden: aden(null, 0), taxLimitPct: 15, tax: 75 },
    { id: "aden-tribute-5pct", seller: seller(0), aden: aden(20, 0, 5), taxLimitPct: 15, tax: 75 },
    { id: "aden-tribute-limited-to-15pct", seller: seller(0), aden: aden(20, 0, 20), taxLimitPct: 15, tax: 75 },
    { id: "seller-treasury-cap", seller: seller(CASTLE_MAX_ADENA - 5), aden: aden(20, 0, 5), taxLimitPct: 15, tax: 75 },
    { id: "aden-treasury-cap", seller: seller(0), aden: aden(20, CASTLE_MAX_ADENA - 1, 5), taxLimitPct: 15, tax: 75 },
    { id: "both-treasuries-capped", seller: seller(CASTLE_MAX_ADENA), aden: aden(20, CASTLE_MAX_ADENA, 5), taxLimitPct: 15, tax: 75 },
    { id: "zero-tax", seller: seller(10), aden: aden(20, 0, 5), taxLimitPct: 15, tax: 0 },
    { id: "seller-is-aden", seller: { castleId: 5, ownerClanId: 20, taxPct: 5, treasury: 10 }, aden: aden(20, 10, 5), taxLimitPct: 15, tax: 75 },
  ];
  for (const c of distCases) {
    const inputs = { seller: c.seller, aden: c.aden, taxLimitPct: c.taxLimitPct, tax: c.tax };
    push("distribute-" + c.id, inputs, refDistributeTax(inputs), "integer");
  }
  // 6. Purchase charge bounds with the MAX_ADENA cap.
  const chargeCases = [
    { subtotal: 0, taxPct: 15, taxLimitPct: 15 },
    { subtotal: 66, taxPct: 15, taxLimitPct: 15 },
    { subtotal: 2649, taxPct: 15, taxLimitPct: 15 },
    { subtotal: 2_147_483_647, taxPct: 0, taxLimitPct: 15 },
    { subtotal: 2_147_483_647, taxPct: 15, taxLimitPct: 15 },
    { subtotal: 1_867_377_085, taxPct: 15, taxLimitPct: 15 },
    { subtotal: 1_867_377_086, taxPct: 15, taxLimitPct: 15 },
    { subtotal: 100, taxPct: 20, taxLimitPct: 5 },
  ];
  for (const c of chargeCases) {
    const result = refPurchaseCharge(c.subtotal, c.taxPct, c.taxLimitPct);
    const expected = result
      ? { valid: true, tax: result.tax, charge: result.charge }
      : { valid: false, tax: null, charge: null };
    const id = "purchase-charge-" + c.subtotal + "-tax" + c.taxPct + "-limit" + c.taxLimitPct;
    push(id, { subtotal: c.subtotal, taxPct: c.taxPct, taxLimitPct: c.taxLimitPct }, expected, "integer");
  }
  // 7. NPC sales stay untaxed (no sale tax in C4/JS).
  push(
    "sale-no-castle-tax",
    { basePrice: 768, taxPct: 15, taxLimitPct: 15 },
    { npcBuyPrice: refNpcBuyPrice(768), saleTax: 0 },
    "integer",
  );
  // 8. Canonical C4 (7 castles + 30 clan halls: 27 auctionable + 3 contestable) residence tax-complement audit.
  const castleServiceDoc = readRepoJson("data/World/c4_castle_services.json");
  const clanHallCatalogDoc = readRepoJson("data/ClanHalls/catalog.json");
  const worldCastleServiceCount = (castleServiceDoc.castles || []).length;
  const agitCount = (clanHallCatalogDoc.halls || []).length;
  const residenceValues = { gludio: 40, dion: 40, giran: 75, oren: 40, aden: 40, innadrile: 0, godad: 40 };
  const residenceTaxRates = { castles: 15 };
  const residenceTributeRates = { castles: { gludio: 25, dion: 25, giran: 50, oren: 25, aden: 0, innadrile: 25, godad: 25 } };
  const auditResidence = push(
    "residence-tax-complement-audit",
    { source: "C4 7-castle residence tax-complement schedule and 30 clan halls catalog (27 auctionable + 3 contestable)", castleIds: ["gludio", "dion", "giran", "oren", "aden", "innadrile", "godad"] },
    { residenceTaxComplement: residenceValues, castleCount: 7, worldCastleServiceCount, complementRange: [0, 75], agitCount, taxRates: residenceTaxRates, tributeRates: residenceTributeRates },
    "integer+data",
  );
  auditResidence.provenance = { method: "reference_data_audit", citationIds: [...citations, "l2solo-data-castle-services"] };
  auditResidence.notes = "Scoped to C4 canonical 7 castles (gludio/dion/giran/oren/aden/innadrile/godad) and 30 clan halls (27 auctionable plus contestable 21 Partisan's Hideaway, 34 Devastated Castle, and 35 Bandits' Stronghold) from data/World/c4_castle_services.json and data/ClanHalls/catalog.json; post-C4 Rune/partisan/devastated/bandits residence tax schedules are outside C4 scope.";
  vectors.push(vec("shop.castle_tax", "residence-reporter-giran-75-no-parent", { nTax: 1000, residenceTaxComplement: 75, parentId: 0, tributeRate: 50 }, refResidenceReport({ nTax: 1000, residenceTaxComplement: 75, parentId: 0, tributeRate: 50 }), "integer", citations, "reference_formula"));
  vectors[vectors.length - 1].notes = "Giran complement 75 gives gross = trunc((100-75)/100 * 1000) = 250 and the full 25% share (250) stays with Giran.";
  vectors.push(vec("shop.castle_tax", "residence-reporter-gludio-40-child-aden", { nTax: 1000, residenceTaxComplement: 40, parentId: 5, tributeRate: 25 }, refResidenceReport({ nTax: 1000, residenceTaxComplement: 40, parentId: 5, tributeRate: 25 }), "integer", citations, "reference_formula"));
  vectors[vectors.length - 1].notes = "Gludio complement 40 gives gross 600; parent Aden takes 25% tribute = 150; Gludio temporary income += 450.";
  vectors.push(vec("shop.castle_tax", "residence-reporter-innadrile-0-child-aden", { nTax: 900, residenceTaxComplement: 0, parentId: 5, tributeRate: 25 }, refResidenceReport({ nTax: 900, residenceTaxComplement: 0, parentId: 5, tributeRate: 25 }), "integer", citations, "reference_formula"));
  vectors[vectors.length - 1].notes = "Innadrile complement 0 gives gross 900 (100% share); parent Aden takes 25% tribute = 225; child temporary income += 675.";
  vectors.push(vec("shop.castle_tax", "residence-reporter-bandits-50-parent-tribute50", { nTax: 1001, residenceTaxComplement: 50, parentId: 9, tributeRate: 50 }, refResidenceReport({ nTax: 1001, residenceTaxComplement: 50, parentId: 9, tributeRate: 50 }), "integer", citations, "reference_formula"));
  vectors[vectors.length - 1].notes = "Bandits stronghold complement 50: gross = trunc(0.5 * 1001) = 500; parent tribute 50% = 250; child temporary income += 250.";
  vectors.push(vec("shop.castle_tax", "residence-reporter-giran-75-child-aden-tribute50", { nTax: 1000, residenceTaxComplement: 75, parentId: 5, tributeRate: 50 }, refResidenceReport({ nTax: 1000, residenceTaxComplement: 75, parentId: 5, tributeRate: 50 }), "integer", citations, "reference_formula"));
  vectors[vectors.length - 1].notes = "Giran complement 75 gives gross 250; Giran tribute rate 50 routes 125 to parent Aden via the parent reporter; child temporary income += 125.";
  addFile("shop-tax.json", makeFile(["shop.castle_tax"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_audit"], citationIds: [] }, vectors, { references: { note: "Final castle tax target: taxQuote = floor(price * min(max(tax,0), max(limit,0)) / 100); rate = min(tax, taxLimitPct(strife)); display price is per-item floor while purchase tax is one aggregate floor; Aden tribute = taxQuote(tax, adenTax, limit); reporter gross = trunc((100 - residence tax-complement)/100 * nTax), parent tribute = trunc(tributeRate/100 * gross), child temporary income += gross - parentTribute. Residence tax-complement values from the reference castle data script: gludio 40, dion 40, giran 75, oren 40, aden 40, innadrile 0, godad 40, rune 40, bandits stronghold 50; all 27 agits 0; partisan agit 0; devastated castle 0. The residence tax-complement field is loaded from the reference castle data script by the reference parser and is not a builder command or DB column; exact keyword/grammar provenance is recorded in the rule registry and reference divergences." } }));
}

// Load the real pre-cutover JS modules from git when available and cross-check the transcription.
function gitShow(relPath) {
  try {
    return execFileSync("git", ["-C", REPO_ROOT, "show", JS_REF_COMMIT + ":" + relPath], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], maxBuffer: 64 * 1024 * 1024 });
  } catch {
    return null;
  }
}

// ---------------------------------------------------------------------------
// D2 inventory, items, shop, warehouse, trade, craft, enchant and private-store
// reference rules and oracle vector builders. Expected values come from the
// independent formulas below and the pre-cutover JS/data references; never
// from Rust. crossCheck() replays the real JS modules for the tabulated
// families.
// ---------------------------------------------------------------------------
const D2_ITEM_RANGE = 150;
const D2_ITEM_Z_RANGE = 50;
const D2_COMMON_CRAFT_REQUIRED = [5, 20, 28, 36, 43, 49, 55, 62, 70];
const D2_ENCHANT_SCROLLS = {
  729: ["A", "weapon", "normal"], 730: ["A", "armor", "normal"], 731: ["A", "weapon", "crystal"], 732: ["A", "armor", "crystal"],
  947: ["B", "weapon", "normal"], 948: ["B", "armor", "normal"], 949: ["B", "weapon", "crystal"], 950: ["B", "armor", "crystal"],
  951: ["C", "weapon", "normal"], 952: ["C", "armor", "normal"], 953: ["C", "weapon", "crystal"], 954: ["C", "armor", "crystal"],
  955: ["D", "weapon", "normal"], 956: ["D", "armor", "normal"], 957: ["D", "weapon", "crystal"], 958: ["D", "armor", "crystal"],
  959: ["S", "weapon", "normal"], 960: ["S", "armor", "normal"], 961: ["S", "weapon", "crystal"], 962: ["S", "armor", "crystal"],
  6569: ["A", "weapon", "blessed"], 6570: ["A", "armor", "blessed"], 6571: ["B", "weapon", "blessed"], 6572: ["B", "armor", "blessed"],
  6573: ["C", "weapon", "blessed"], 6574: ["C", "armor", "blessed"], 6575: ["D", "weapon", "blessed"], 6576: ["D", "armor", "blessed"],
  6577: ["S", "weapon", "blessed"], 6578: ["S", "armor", "blessed"]
};
const D2_ENCHANT_CRYSTAL_IDS = { D: 1458, C: 1459, B: 1460, A: 1461, S: 1462 };
const D2_ENCHANT_CRYSTAL_BONUS = { D: { armor: 11, weapon: 90 }, C: { armor: 6, weapon: 45 }, B: { armor: 11, weapon: 67 }, A: { armor: 20, weapon: 145 }, S: { armor: 25, weapon: 250 } };
const D2_ENCHANT_ARMOR_BASE_PCT = 100 - (1 / 3) * 100;
const D2_ENCHANT_DEFAULTS = { weaponChance: 70, mageWeaponChance: 40, armorChance: D2_ENCHANT_ARMOR_BASE_PCT, accessoryChance: D2_ENCHANT_ARMOR_BASE_PCT, safeMax: 3, safeMaxFull: 4, maxWeapon: 0, maxArmor: 0, maxAccessory: 0 };
const D2_STORE_RESTRICTED_IDS = new Set([0, 57, 3870, 5789, 5790]);

function d2Num(value) { return value === "NaN" ? NaN : value === "Infinity" ? Infinity : value === "-Infinity" ? -Infinity : Number(value); }
function d2IsBeginnerShot(selfId) { return selfId === 5789 || selfId === 5790; }
function d2IsCastleRegalia(selfId) { return selfId >= 6834 && selfId <= 6841; }
function d2IsDropRestricted(selfId) { return d2IsBeginnerShot(selfId) || selfId === 3870 || d2IsCastleRegalia(selfId); }
function d2IsFishingRod(selfId) { return (selfId >= 6529 && selfId <= 6534) || selfId === 7560; }
function d2IsHeroWeapon(selfId) { return selfId >= 7816 && selfId <= 7831; }
function d2PetLocked(pet) { return !!(pet && (pet.inUse === true || pet.dead === true || pet.expired === true)); }
function d2HotStackable(explicit) { return explicit === true; }
function d2PermissiveStackable(explicit) { return explicit !== false; }
function d2ColdStackable(explicit) { return explicit === true; }
function d2RowAmountValid(stackable, amount) { return stackable ? (Number.isInteger(amount) && amount >= 1) : amount === 1; }
function d2EffectiveStackable(explicit, missingDefault) { return explicit === undefined || explicit === null ? missingDefault : explicit === true; }

function d2RowSlots(stackable, amount) { return stackable ? 1 : Number(amount) || 0; }
function d2PickupAddedSlots(held, stackable, amount) { return stackable ? (held ? 0 : 1) : Number(amount) || 0; }
function d2PickupSlots(slots, held, stackable, amount) { return slots + d2PickupAddedSlots(held, stackable, amount); }
function refBagAccounting(items) {
  let rows = 0, slots = 0, equippedRows = 0;
  const stackKinds = new Set();
  for (const item of items || []) {
    const amount = Number(item.amount) || 0;
    if (!(amount > 0)) continue;
    rows += 1;
    if (item.equipped) equippedRows += 1;
    if (item.stackable) { slots += 1; stackKinds.add(item.selfId); } else { slots += amount; }
  }
  return { rows, slots, equippedRows, stackKinds: stackKinds.size, rawRows: rows };
}
function refPickupRefusal(bag, drop) {
  const slots = Number(bag.slots) || 0;
  const limit = Number(bag.limit) || 0;
  const amount = Number(drop.amount) || 0;
  if (!(amount >= 1)) return "slots";
  if (d2PickupSlots(slots, !!bag.held, !!drop.stackable, amount) > limit) return "slots";
  const maxLoad = d2Num(bag.maxLoad);
  const load = Number(bag.load) || 0;
  const mass = Number(drop.mass) || 0;
  if (mass > 0 && Number.isFinite(maxLoad) && load + mass * amount > maxLoad) return "weight";
  return null;
}
function refWeightPenaltyGrade(load, maxLoad) {
  const l = Number(load) || 0, m = Number(maxLoad) || 0;
  if (!(m > 0) || !(l > 0)) return 0;
  if (l >= m) return 4;
  if (l * 5 >= m * 4) return 3;
  if (l * 500 >= m * 333) return 2;
  if (l * 2 >= m) return 1;
  return 0;
}
function refWeightPenalty(load, maxLoad) {
  const grade = refWeightPenaltyGrade(load, maxLoad);
  return {
    grade,
    regenPct: [100, 50, 50, 50, 10][grade],
    wireRunSpdPct: grade < 2 ? 100 : 50,
    c4RunSpdPct: [100, 100, 50, 50, 0][grade],
    blocksCombat: grade >= 3,
    blocksMove: grade >= 4,
  };
}
function refDropAllowed(i) {
  if (!i.alive) return { allowed: false, reason: "not-alive" };
  if (!(Number.isInteger(i.count) && i.count >= 1)) return { allowed: false, reason: "count" };
  if (i.count > i.owned) return { allowed: false, reason: "owned" };
  if (!i.stackable && i.count !== 1) return { allowed: false, reason: "non-stackable-count" };
  const dx = Number(i.dx) || 0, dy = Number(i.dy) || 0, dz = Number(i.dz) || 0;
  if (dx * dx + dy * dy > D2_ITEM_RANGE * D2_ITEM_RANGE || Math.abs(dz) > D2_ITEM_Z_RANGE) return { allowed: false, reason: "range" };
  if (i.restricted) return { allowed: false, reason: "restricted" };
  if (i.blocked) return { allowed: false, reason: "blocked" };
  return { allowed: true, reason: null };
}
function refDropSpawn(i) {
  return {
    instances: i.stackable ? 1 : Number(i.amount) || 0,
    instanceAmount: i.stackable ? (Number(i.amount) || 0) : 1,
    droppedEnchant: i.stackable ? 0 : (Number(i.enchant) || 0),
    preservesPetMetadata: true,
  };
}
function refMergeCompatible(a, b) {
  return a.selfId === b.selfId && (a.enchant || 0) === (b.enchant || 0) && (a.petMeta == null) === (b.petMeta == null) && (a.petMeta == null || JSON.stringify(a.petMeta) === JSON.stringify(b.petMeta));
}
function refShopPrice(basePrice) {
  const base = Math.max(0, Number(basePrice) || 0);
  if (base === 0) return 0;
  return Math.max(1, Math.round(base * 1));
}
function refShopBuyPrice(input) {
  const base = input.entryBasePrice !== undefined && input.entryBasePrice !== null ? input.entryBasePrice : input.itemPrice;
  const price = refShopPrice(base);
  return { resolvedBase: Math.max(0, Number(base) || 0), price, nativeClamped: Math.min(price, MAX_ADENA) };
}
function refBuyAdmission(input) {
  const admin = !!input.isAdmin;
  const lines = input.lines;
  if (input.listId !== undefined && input.activeListId !== undefined && input.listId !== input.activeListId) return { allowed: false, reason: "list", total: null };
  if (!Array.isArray(lines) || lines.length === 0) return { allowed: false, reason: "empty", total: null };
  let total = 0;
  for (const line of lines) {
    if (!(Number.isInteger(line.amount) && line.amount >= 1)) return { allowed: false, reason: "amount", total: null };
    if (!(Number.isInteger(line.unitPrice) && line.unitPrice >= 0 && line.unitPrice <= MAX_ADENA)) return { allowed: false, reason: "unit-price", total: null };
    if (!admin && line.unitPrice < 1) return { allowed: false, reason: "unit-price", total: null };
    if (line.known === false) return { allowed: false, reason: "unknown-item", total: null };
    if (line.activeUnitPrice !== undefined && line.activeUnitPrice !== null && line.unitPrice !== line.activeUnitPrice) return { allowed: false, reason: "price-mismatch", total: null };
    const cost = line.amount * line.unitPrice;
    if (cost > MAX_ADENA) return { allowed: false, reason: "line-overflow", total: null };
    total += cost;
    if (total > MAX_ADENA) return { allowed: false, reason: "total-overflow", total: null };
  }
  if (input.stackCurrent !== undefined && input.stackAdded !== undefined && input.stackCurrent + input.stackAdded > MAX_ADENA) return { allowed: false, reason: "stack-overflow", total };
  if (!admin && !(Number(input.adena) >= total)) return { allowed: false, reason: "insufficient-adena", total };
  return { allowed: true, reason: null, total };
}
function refCanDepositItem(i) {
  return Number(i.amount) > 0 && !i.equipped && !i.petLocked && !d2IsCastleRegalia(i.selfId) && i.class2 !== 3 && i.kind !== "Other.Quest";
}
function refCanWithdrawItem(i) {
  if (!i.ownedByAccount || i.petLocked) return false;
  if (i.stackable) return Number.isInteger(i.amountRequested) && i.amountRequested >= 1 && i.amountRequested <= Number(i.rowAmount);
  return i.amountRequested === 1;
}
function refWarehouseBlocked(i) { return !!(i.dead || i.leaving || i.privateStore || i.activeEnchant || i.activeTrade); }
function refWarehouseNpcAllowed(i) {
  const titleOk = /warehouse|freightman|chief/i.test(String(i.title || ""));
  return !!(i.living && i.windowOpen && titleOk && Number(i.distance) <= 300 && !i.arenaManager);
}
function refIsTradableItem(i) {
  if (!(Number(i.amount) > 0) || i.equipped) return false;
  if (d2IsBeginnerShot(i.selfId) || i.selfId === 3870 || d2IsCastleRegalia(i.selfId)) return false;
  if (i.class2 === 3) return false;
  if (i.kind === "Other.Quest" || i.kind === "Other.PetCollar" || i.quest === true || i.reserved === true) return false;
  if (i.petLocked) return false;
  return true;
}
function refTradeOfferAllowed(i) {
  if (!(Number(i.amount) > 0) || i.amount > i.owned) return { allowed: false, reason: "amount" };
  if (i.duplicateObjectId === true) return { allowed: false, reason: "duplicate-object" };
  if (!i.stackable && i.amount !== 1) return { allowed: false, reason: "non-stackable-count" };
  if (i.lines !== undefined && i.lines >= 64) return { allowed: false, reason: "line-limit" };
  if (!refIsTradableItem(i)) return { allowed: false, reason: "restricted" };
  return { allowed: true, reason: null };
}
function refEscrowStep(state, action) {
  const s = { phase: state.phase || "idle", aConfirmed: !!state.aConfirmed, bConfirmed: !!state.bConfirmed };
  const done = (phase, a, b) => ({ phase, aConfirmed: !!a, bConfirmed: !!b });
  const terminal = s.phase === "settled" || s.phase === "cancelled";
  const cancel = () => done("cancelled", false, false);
  if (terminal) return { ...s, changed: false };
  switch (action.type) {
    case "request": return s.phase === "idle" ? { ...done("requested", false, false), changed: true } : { ...s, changed: false };
    case "accept": return s.phase === "requested" ? { ...done("open", false, false), changed: true } : { ...s, changed: false };
    case "decline": return s.phase === "requested" ? { ...cancel(), changed: true } : { ...s, changed: false };
    case "expire": return s.phase === "requested" ? { ...cancel(), changed: true } : { ...s, changed: false };
    case "cancel": return s.phase === "requested" || s.phase === "open" ? { ...cancel(), changed: true } : { ...s, changed: false };
    case "partnerGone": case "partnerDead": case "partnerStore": case "outOfRange":
      return s.phase === "requested" || s.phase === "open" ? { ...cancel(), changed: true } : { ...s, changed: false };
    case "add": return s.phase === "open" && !s.aConfirmed && !s.bConfirmed ? { ...s, changed: true } : { ...s, changed: false };
    case "confirmA": {
      if (s.phase !== "open" || s.aConfirmed) return { ...s, changed: false };
      const a = true, b = s.bConfirmed;
      return { ...done(a && b ? "settled" : "open", a, b), changed: true };
    }
    case "confirmB": {
      if (s.phase !== "open" || s.bConfirmed) return { ...s, changed: false };
      const a = s.aConfirmed, b = true;
      return { ...done(a && b ? "settled" : "open", a, b), changed: true };
    }
    default: throw new Error("unknown escrow action " + action.type);
  }
}
function d2BagMap(items) {
  const map = new Map();
  for (const it of items || []) {
    const key = String(it.selfId) + ":" + String(it.enchant || 0);
    map.set(key, (map.get(key) || 0) + (Number(it.amount) || 0));
  }
  return map;
}
function d2MapObj(map) {
  const out = {};
  for (const key of [...map.keys()].sort()) if (map.get(key) !== 0) out[key] = map.get(key);
  return out;
}
function refTradeSettlement(input) {
  const a = d2BagMap(input.aItems), b = d2BagMap(input.bItems);
  const offerA = d2BagMap(input.aOffer), offerB = d2BagMap(input.bOffer);
  for (const [key, amount] of offerA) if (amount > (a.get(key) || 0)) return { allowed: false, reason: "offer-not-owned" };
  for (const [key, amount] of offerB) if (amount > (b.get(key) || 0)) return { allowed: false, reason: "offer-not-owned" };
  const aAfter = new Map(a), bAfter = new Map(b);
  for (const [key, amount] of offerA) { aAfter.set(key, (aAfter.get(key) || 0) - amount); bAfter.set(key, (bAfter.get(key) || 0) + amount); }
  for (const [key, amount] of offerB) { bAfter.set(key, (bAfter.get(key) || 0) - amount); aAfter.set(key, (aAfter.get(key) || 0) + amount); }
  for (const [key, amount] of aAfter) if (amount > MAX_STACK) return { allowed: false, reason: "stack-overflow" };
  for (const [key, amount] of bAfter) if (amount > MAX_STACK) return { allowed: false, reason: "stack-overflow" };
  const keys = new Set([...a.keys(), ...b.keys(), ...aAfter.keys(), ...bAfter.keys()]);
  const totalBefore = {}, totalAfter = {};
  let conserved = true;
  for (const key of [...keys].sort()) {
    totalBefore[key] = (a.get(key) || 0) + (b.get(key) || 0);
    totalAfter[key] = (aAfter.get(key) || 0) + (bAfter.get(key) || 0);
    if (totalBefore[key] !== totalAfter[key]) conserved = false;
  }
  return { allowed: true, reason: null, aAfter: d2MapObj(aAfter), bAfter: d2MapObj(bAfter), totalBefore, totalAfter, conserved, adenaConserved: totalBefore["57:0"] === totalAfter["57:0"] };
}
function refStoreSettlement(input) {
  const buyer = d2BagMap(input.buyerItems), seller = d2BagMap(input.sellerItems);
  const lines = input.lines || [];
  if (!(lines.length >= 1 && lines.length <= 12)) return { allowed: false, reason: "rows" };
  const seenObject = new Set();
  let total = 0;
  for (const line of lines) {
    if (!(Number.isInteger(line.objectId) && line.objectId >= 1) || seenObject.has(line.objectId)) return { allowed: false, reason: "duplicate-object-id" };
    seenObject.add(line.objectId);
    if (!(Number.isInteger(line.amount) && line.amount >= 1)) return { allowed: false, reason: "amount" };
    if (!(Number.isInteger(line.price) && line.price >= 0 && line.price <= MAX_ADENA)) return { allowed: false, reason: "price" };
    const lineTotal = line.amount * line.price;
    if (lineTotal > MAX_ADENA) return { allowed: false, reason: "line-overflow" };
    total += lineTotal;
    if (total > MAX_ADENA) return { allowed: false, reason: "total-overflow" };
  }
  const required = d2BagMap(lines.map((line) => ({ selfId: line.selfId, enchant: line.enchant || 0, amount: line.amount })));
  for (const [key, amount] of required) if ((seller.get(key) || 0) < amount) return { allowed: false, reason: "stock" };
  if (input.buyerAdena < total) return { allowed: false, reason: "insufficient-adena" };
  if (input.sellerAdena + total > MAX_ADENA) return { allowed: false, reason: "seller-cap" };
  const buyerAfter = new Map(buyer), sellerAfter = new Map(seller);
  for (const [key, amount] of required) {
    sellerAfter.set(key, (sellerAfter.get(key) || 0) - amount);
    buyerAfter.set(key, (buyerAfter.get(key) || 0) + amount);
    if (buyerAfter.get(key) > MAX_STACK) return { allowed: false, reason: "stack-overflow" };
  }
  const keys = new Set([...buyer.keys(), ...seller.keys(), ...buyerAfter.keys(), ...sellerAfter.keys()]);
  const totalBefore = {}, totalAfter = {};
  let conserved = true;
  for (const key of [...keys].sort()) {
    if (key === "57:0") continue;
    totalBefore[key] = (buyer.get(key) || 0) + (seller.get(key) || 0);
    totalAfter[key] = (buyerAfter.get(key) || 0) + (sellerAfter.get(key) || 0);
    if (totalBefore[key] !== totalAfter[key]) conserved = false;
  }
  return {
    allowed: true, reason: null,
    buyerAdenaAfter: input.buyerAdena - total,
    sellerAdenaAfter: input.sellerAdena + total,
    buyerItemsAfter: d2MapObj(buyerAfter),
    sellerItemsAfter: d2MapObj(sellerAfter),
    itemTotalsBefore: totalBefore,
    itemTotalsAfter: totalAfter,
    conserved,
    adenaConserved: (input.buyerAdena - total) + (input.sellerAdena + total) === input.buyerAdena + input.sellerAdena,
  };
}
function refAutoCommonCraftLevel(characterLevel) {
  const level = Number(characterLevel) || 0;
  return D2_COMMON_CRAFT_REQUIRED.filter((required) => level >= required).length;
}
function refAutomaticCommonSkills(characterLevel) {
  const craftLevel = refAutoCommonCraftLevel(characterLevel);
  return [{ selfId: 1322, level: 1 }, ...(craftLevel > 0 ? [{ selfId: 1320, level: craftLevel }] : [])];
}
function refUseRecipeItem(input) {
  const learnable = !input.known && Number(input.craftLevel) >= Number(input.recipeLevel);
  return { learnable, consumed: learnable, learned: learnable, scrollAfter: learnable ? Math.max(0, Number(input.scrollCount) - 1) : Number(input.scrollCount) };
}
function refMaterialPlan(input) {
  const bag = input.bag || [];
  const required = new Map();
  for (const req of input.required || []) required.set(Number(req.selfId), (required.get(Number(req.selfId)) || 0) + Number(req.amount));
  const plan = [];
  for (const [selfId, total] of required) {
    let left = total;
    for (const item of bag) {
      if (Number(item.selfId) !== selfId || item.equipped) continue;
      const use = Math.min(left, Number(item.amount) || 0);
      if (use > 0) plan.push({ id: item.id, selfId, amount: use });
      left -= use;
      if (left === 0) break;
    }
    if (left > 0) return { ok: false, plan: null };
  }
  return { ok: true, plan };
}
function refCraftSuccess(successRate, rollPercent) {
  return Number(successRate) >= 100 || Number(rollPercent) < Number(successRate);
}
function refCraftLimits(input) {
  const existing = Number(input.existing) || 0;
  const productCount = Number(input.productCount) || 0;
  const projected = existing + productCount;
  if (!(projected > 0) || projected > MAX_STACK) return { allowed: false, reason: "stack" };
  const needed = input.hasExistingStack ? 0 : (input.stackable ? 1 : productCount);
  const netAdded = needed - Number(input.freedSlots || 0);
  if (netAdded > 0 && Number(input.items || 0) + netAdded > Number(input.capacity || 0)) return { allowed: false, reason: "slots" };
  const delta = Number(input.productMass || 0) * productCount - Number(input.consumedLoad || 0);
  const maxLoad = Number(input.maxLoad);
  if (Number.isFinite(maxLoad) && maxLoad > 0 && delta > 0 && Number(input.load || 0) + delta > maxLoad) return { allowed: false, reason: "weight" };
  return { allowed: true, reason: null, neededSlots: needed, netAddedSlots: netAdded, deltaLoad: delta };
}
function refEnchantCategory(kind, isWeapon, isArmor) {
  if (typeof isWeapon === "function" ? isWeapon() : isWeapon) return "weapon";
  if (!(typeof isArmor === "function" ? isArmor() : isArmor)) return null;
  return String(kind || "").toLowerCase().includes("jewel") ? "accessory" : "armor";
}
function refEnchantGrade(rank) { return String(rank === undefined || rank === null || rank === "" ? "none" : rank).trim().toUpperCase() || "NONE"; }
function refEnchantMax(configured, fallback) {
  const raw = Number(configured || 0);
  return raw < 1 ? 32767 : Math.min(raw, 32767);
}
function refEnchantChance(category, scrollType, magic, config, grade = "C", isFullBody = false, level = null) {
  const cfg = Object.assign({}, D2_ENCHANT_DEFAULTS, config || {});
  const prefix = scrollType === "blessed" ? "blessed" : scrollType === "crystal" ? "crystal" : "";
  const gradeMap = { NONE: 0, NG: 0, D: 1, C: 2, B: 3, A: 4, S: 5 };
  const gid = gradeMap[String(grade || "C").toUpperCase()] ?? 2;
  if (category === "weapon") {
    const effLevel = level === null ? cfg.safeMax : Number(level);
    if (effLevel < cfg.safeMax) return 100;
    const useMagic = !!magic && gid >= 2;
    let base;
    if (useMagic) {
      const key = prefix ? prefix + "MageWeaponChance" : "mageWeaponChance";
      base = cfg[key] !== undefined ? Number(cfg[key]) : 40;
    } else {
      const key = prefix ? prefix + "WeaponChance" : "weaponChance";
      base = Number(cfg[key] !== undefined ? cfg[key] : cfg.weaponChance);
    }
    return effLevel >= 15 ? base * 0.5 : base;
  }
  const fullBody = isFullBody && category === "armor";
  const safe = fullBody ? cfg.safeMaxFull : cfg.safeMax;
  const effLevel = level === null ? safe : Number(level);
  if (effLevel < safe) return 100;
  const base = category === "armor" ? "armor" : "accessory";
  const key = prefix ? prefix + base[0].toUpperCase() + base.slice(1) + "Chance" : base + "Chance";
  const configured = Number(cfg[key] !== undefined ? cfg[key] : cfg[base + "Chance"]);
  if (Math.abs(configured - D2_ENCHANT_ARMOR_BASE_PCT) <= 1e-9) {
    if (effLevel >= 20) return 0;
    const failTable = fullBody
      ? [0, 0, 0, 0, 1 / 3, 2 / 3, 3 / 4, 4 / 5, 5 / 6, 6 / 7, 7 / 8, 8 / 9, 9 / 10, 10 / 11, 11 / 12, 12 / 13, 13 / 14, 14 / 15, 15 / 16, 16 / 17]
      : [0, 0, 0, 1 / 3, 2 / 3, 3 / 4, 4 / 5, 5 / 6, 6 / 7, 7 / 8, 8 / 9, 9 / 10, 10 / 11, 11 / 12, 12 / 13, 13 / 14, 14 / 15, 15 / 16, 16 / 17, 17 / 18];
    const prob = 100 - failTable[effLevel] * 100;
    return effLevel >= 15 ? prob * 0.5 : prob;
  }
  return configured;
}
function refEnchantSafe(category, slot, level, safeMax, safeMaxFull) {
  const safe = safeMax === undefined ? D2_ENCHANT_DEFAULTS.safeMax : Number(safeMax);
  const safeFull = safeMaxFull === undefined ? D2_ENCHANT_DEFAULTS.safeMaxFull : Number(safeMaxFull);
  if (level < safe) return true;
  return category === "armor" && Number(slot) === 15 && level < safeFull;
}
function refEnchantValidTarget(input) {
  const cat = input.category;
  if (!cat) return false;
  const expectedTarget = cat === "weapon" ? "weapon" : "armor";
  if (input.scrollTarget !== expectedTarget) return false;
  if (refEnchantGrade(input.itemGrade) !== refEnchantGrade(input.scrollGrade)) return false;
  if (d2IsFishingRod(input.selfId) || d2IsHeroWeapon(input.selfId)) return false;
  return input.amount === 1;
}
function refCrystalCount(base, grade, isWeapon, level) {
  const b = Math.max(0, Number(base) || 0);
  if (b <= 0) return 0;
  const bonus = D2_ENCHANT_CRYSTAL_BONUS[String(grade || "").toUpperCase()];
  if (!bonus) return b;
  const lv = Math.max(0, Number(level) || 0);
  if (lv <= 0) return b;
  if (isWeapon) return b + bonus.weapon * (lv > 3 ? 2 * lv - 3 : lv);
  return b + bonus.armor * (lv > 3 ? 3 * lv - 6 : lv);
}
function refBreakCrystalYield(base, grade, isWeapon, level, isFullBody = false) {
  const b = Math.max(0, Number(base) || 0);
  if (b === 0) return 0;
  const bonus = D2_ENCHANT_CRYSTAL_BONUS[String(grade || "").toUpperCase()];
  if (!bonus) return 0;
  const lv = Math.max(0, Number(level) || 0);
  const safe = isFullBody ? 4 : 3;
  const add = isWeapon
    ? bonus.weapon * (lv > 3 ? 2 * lv - 3 : lv)
    : bonus.armor * (lv > safe ? 3 * lv - 2 * safe : lv);
  return Math.floor(b / 2) + add;
}
function refApplyEnchant(input) {
  const level = Number(input.level) || 0;
  const safeLevel = Number(input.safeLevel) || 0;
  const rawMax = input.maxLevel === undefined || input.maxLevel === null ? 0 : Number(input.maxLevel);
  const effectiveMax = rawMax === 0 ? 32767 : rawMax;
  if (effectiveMax > 32767 || rawMax > 32767 || level >= effectiveMax) return { ok: false, level: null, broken: null };
  if (level < safeLevel || input.success === true) return { ok: true, level: level + 1, broken: false };
  if (input.blessed === true) return { ok: true, level: 0, broken: false };
  return { ok: true, level: 0, broken: true };
}
function refStoreLimit(race, level, type) {
  const raw = Number(level);
  const bonus = Number.isInteger(raw) ? Math.max(0, Math.min(8, raw)) : 0;
  return (Number(type) === 3 ? 4 : 3) + (Number(race) === 4 ? 1 : 0) + bonus;
}
function refRestrictedStoreTemplate(selfId, kind, class2) {
  if (!Number.isSafeInteger(selfId) || selfId < 1 || selfId === 57) return true;
  if (D2_STORE_RESTRICTED_IDS.has(selfId)) return true;
  if (d2IsCastleRegalia(selfId) || d2IsBeginnerShot(selfId)) return true;
  if (kind === "Other.Quest" || kind === "Other.PetCollar" || class2 === 3) return true;
  return false;
}
function refStoreSellRowAllowed(i) {
  if (!Number.isSafeInteger(i.objectId) || i.objectId <= 0) return { allowed: false, reason: "row" };
  if (refRestrictedStoreTemplate(i.selfId, i.kind, i.class2)) return { allowed: false, reason: "restricted" };
  if (i.equipped || i.petLocked || i.selfId === 57) return { allowed: false, reason: "ineligible" };
  if (!(Number.isInteger(i.count) && i.count >= 1 && i.count <= i.owned)) return { allowed: false, reason: "count" };
  if (!(Number.isSafeInteger(i.price) && i.price >= 0)) return { allowed: false, reason: "price" };
  if (i.duplicateObjectId) return { allowed: false, reason: "duplicate" };
  return { allowed: true, reason: null };
}
function refStoreBuyRowAllowed(i) {
  if (refRestrictedStoreTemplate(i.selfId, i.kind, i.class2)) return { allowed: false, reason: "restricted" };
  if (!Number.isInteger(i.enchant || 0) || Math.abs(i.enchant || 0) > 32767) return { allowed: false, reason: "enchant" };
  if (!(Number.isInteger(i.count) && i.count >= 1)) return { allowed: false, reason: "count" };
  if (!(Number.isSafeInteger(i.price) && i.price >= 1)) return { allowed: false, reason: "price" };
  if (i.duplicateSelfId) return { allowed: false, reason: "duplicate" };
  return { allowed: true, reason: null };
}
function refScatter(input) {
  const x = Number(input.x) || 0, y = Number(input.y) || 0;
  const first = Number(input.roll1) || 0, second = Number(input.roll2) || 0;
  const jsOrder = input.order === "js-radius-angle";
  const radiusRoll = jsOrder ? first : second;
  const angleRoll = jsOrder ? second : first;
  const r = 50 * Math.sqrt(radiusRoll);
  const theta = angleRoll * 2 * Math.PI;
  const dx = Math.round(r * Math.cos(theta));
  const dy = Math.round(r * Math.sin(theta));
  return { dx, dy, x: x + dx, y: y + dy, distSq: dx * dx + dy * dy, withinRadius: Math.hypot(dx, dy) <= 50.75 };
}

// ---- D2 inventory, item, shop, warehouse, trade, craft, enchant, store and
// drop-instance vector builders ----
function buildInventoryRules() {
  const slotCitations = ["l2solo-js-pickup-capacity", "l2solo-js-bot-trade-service", "l2solo-js-warehouse-item-rules", "l2solo-rust-economy-verified"];
  const weightCitations = ["l2solo-js-weight-penalty", "l2solo-js-pickup-capacity", "l2solo-rust-c4-rules-verified", "l2hub-c4-skill-4270-weight-penalty"];
  const pickupCitations = ["l2solo-js-pickup-capacity", "l2solo-js-inventory-limits", "l2solo-js-personal-warehouse", "l2solo-js-weight-penalty"];
  const vectors = [];
  const slotCases = [
    { id: "row-stackable", items: [{ selfId: 57, stackable: true, amount: 50 }] },
    { id: "row-nonstackable", items: [{ selfId: 51, stackable: false, amount: 1 }] },
    { id: "row-nonstackable-legacy-amount-3", items: [{ selfId: 51, stackable: false, amount: 3 }] },
    { id: "bag-mixed-equipped-rows", items: [{ selfId: 57, stackable: true, amount: 100 }, { selfId: 1060, stackable: true, amount: 10 }, { selfId: 1463, stackable: true, amount: 500 }, { selfId: 51, stackable: false, amount: 1 }, { selfId: 18, stackable: false, amount: 1, equipped: true }] },
    { id: "bag-duplicate-stack-rows", items: [{ selfId: 57, stackable: true, amount: 100 }, { selfId: 57, stackable: true, amount: 50 }, { selfId: 1000, stackable: false, amount: 1 }] },
    { id: "bag-zero-amount-ignored", items: [{ selfId: 57, stackable: true, amount: 0 }, { selfId: 1060, stackable: true, amount: 1 }] },
  ];
  for (const c of slotCases) {
    const expected = refBagAccounting(c.items);
    if (c.id === "bag-duplicate-stack-rows") expected.distinctSelfIds = 2;
    vectors.push(vec("inventory.slot_accounting", c.id, { items: c.items }, expected, "integer+row_convention", slotCitations, "reference_formula"));
  }
  const weightCases = [
    { load: 0, maxLoad: 100 }, { load: 49, maxLoad: 100 }, { load: 50, maxLoad: 100 }, { load: 66, maxLoad: 100 },
    { load: 67, maxLoad: 100 }, { load: 79, maxLoad: 100 }, { load: 80, maxLoad: 100 }, { load: 99, maxLoad: 100 },
    { load: 100, maxLoad: 100 }, { load: 150, maxLoad: 100 }, { load: 1000, maxLoad: 1000 }, { load: 10, maxLoad: 0 },
    { load: 0, maxLoad: 0 }, { load: 50, maxLoad: 0 }, { load: 66.5, maxLoad: 100 }, { load: 66.7, maxLoad: 100 },
  ];
  for (const c of weightCases) {
    const expected = refWeightPenalty(c.load, c.maxLoad);
    const vector = vec("inventory.weight_limit_and_penalty", "weight-" + c.load + "-" + c.maxLoad, c, expected, "integer+rational", weightCitations, "reference_formula");
    if (c.load === 100 && c.maxLoad === 100) vector.notes = "Lv4: C4 movement block (run_spd_pct 0) is enforced as immobility while the wire run-speed multiplier stays 0.5 (pre-cutover C4WeightPenalty.effect); combat is muted at Lv3+ and regen is 50% at Lv1-3, 10% at Lv4.";
    if (c.load === 66.5 || c.load === 66.7) vector.notes = "Fractional boundary: 66.5% is below 333/500 (grade 1), 66.7% is at/above it (grade 2).";
    vectors.push(vector);
  }
  const pickupCases = [
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: true, mass: 5, amount: 20 }, note: "normal-new-stack" },
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: 1000, held: true }, drop: { stackable: true, mass: 5, amount: 20 }, note: "held-stack-no-slot" },
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: false, mass: 5, amount: 4 }, note: "non-stackable-amount" },
    { bag: { slots: 80, load: 100, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: true, mass: 5, amount: 20 }, note: "full-bag-new-stack" },
    { bag: { slots: 80, load: 100, limit: 80, maxLoad: 1000, held: true }, drop: { stackable: true, mass: 5, amount: 20 }, note: "full-bag-held-stack" },
    { bag: { slots: 10, load: 990, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: true, mass: 5, amount: 3 }, note: "weight-refusal" },
    { bag: { slots: 10, load: 1200, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: true, mass: 0, amount: 100 }, note: "weightless-overload-allowed" },
    { bag: { slots: 10, load: 1200, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: true, mass: 1, amount: 100 }, note: "heavy-overload-refused" },
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: true, mass: 0, amount: 100 }, note: "weightless-normal" },
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: "NaN", held: false }, drop: { stackable: true, mass: 5, amount: 1000 }, note: "nan-max-load-skip" },
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: "Infinity", held: false }, drop: { stackable: true, mass: 5, amount: 1000000 }, note: "infinite-max-load-skip" },
    { bag: { slots: 80, load: 1200, limit: 80, maxLoad: 1000, held: false }, drop: { stackable: false, mass: 5, amount: 1 }, note: "both-fail-slots-first" },
    { bag: { slots: 10, load: 100, limit: 80, maxLoad: 1000, held: true }, drop: { stackable: false, mass: 5, amount: 2 }, note: "held-irrelevant-non-stackable" },
  ];
  for (const c of pickupCases) {
    const expected = { refusal: refPickupRefusal(c.bag, c.drop), addedSlots: d2PickupAddedSlots(!!c.bag.held, !!c.drop.stackable, c.drop.amount) };
    const vector = vec("inventory.pickup_capacity", "pickup-" + c.note, { bag: c.bag, drop: c.drop }, expected, "integer+rational", pickupCitations, "reference_formula_checked_against_js");
    if (c.note === "weightless-overload-allowed") vector.notes = "Adena-style weightless drops do not worsen an existing overload; console message 129 (slots) and 422 (weight) map from the refusal.";
    vectors.push(vector);
  }
  addFile("inventory-rules.json", makeFile(["inventory.slot_accounting", "inventory.weight_limit_and_penalty", "inventory.pickup_capacity"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula_checked_against_js"], citationIds: [] }, vectors));
}

function buildItemRules() {
  const stackCitations = ["l2solo-js-item", "l2solo-js-item-template-index", "l2solo-js-backpack", "l2solo-js-bot-trade-service", "l2solo-data-items-tree", "l2solo-js-background-drop-resolver"];
  const boundsCitations = ["l2solo-data-items-tree", "l2solo-data-recipes-csv", "l2solo-data-rewards-tree", "l2solo-data-shop-buy-lists", "l2solo-js-item-template-index", "l2solo-js-npc-shop-buy-lists"];
  const dropCitations = ["l2solo-js-backpack", "l2solo-js-drop-item", "l2solo-js-pickup-item", "l2solo-js-c4-beginner-shots", "l2solo-js-castle-services", "l2solo-js-item", "l2solo-data-items-tree"];
  const petCitations = ["l2solo-js-item", "l2solo-js-npc-sell-rules", "l2solo-js-backpack", "l2solo-js-warehouse-item-rules", "l2solo-js-private-store", "l2solo-js-bot-trade-service", "l2solo-js-recipe-crafting"];
  const vectors = [];
  const stackableCases = [
    { explicit: true, expectedHot: true, expectedCold: true, expectedPermissive: true },
    { explicit: false, expectedHot: false, expectedCold: false, expectedPermissive: false },
    { explicit: null, expectedHot: false, expectedCold: false, expectedPermissive: true },
  ];
  for (const c of stackableCases) {
    const hot = d2EffectiveStackable(c.explicit, false), cold = d2ColdStackable(c.explicit), permissive = d2PermissiveStackable(c.explicit);
    vectors.push(vec("item.stackable_semantics", "flag-" + String(c.explicit), { explicitStackable: c.explicit }, { hot, cold, permissive, agreesWithModel: hot === c.expectedHot && cold === c.expectedCold && permissive === c.expectedPermissive }, "boolean+data_semantics", stackCitations, "reference_formula_checked_against_js"));
  }
  const itemsDir = "data/Items";
  const sampleItems = [
    { selfId: 57, file: itemsDir + "/Others/others.json" },
    { selfId: 1060, file: itemsDir + "/Others/others.json" },
    { selfId: 1463, file: itemsDir + "/Others/others.json" },
    { selfId: 2375, file: itemsDir + "/Others/others.json" },
    { selfId: 3870, file: itemsDir + "/Others/others.json" },
    { selfId: 18, file: itemsDir + "/Armors/armors.json" },
    { selfId: 6834, file: itemsDir + "/Others/c4_castle_services.json" },
    { selfId: 6841, file: itemsDir + "/Others/c4_castle_services.json" },
  ];
  const readItem = (file, selfId) => {
    const rows = readRepoJson(file);
    return rows.find((row) => row && row.selfId === selfId);
  };
  for (const sample of sampleItems) {
    const row = readItem(sample.file, sample.selfId);
    if (!row) throw new Error("sample item missing " + sample.selfId + " in " + sample.file);
    const explicit = row.etc && row.etc.stackable;
    const hot = d2HotStackable(explicit), cold = d2ColdStackable(explicit), permissive = d2PermissiveStackable(explicit);
    vectors.push(vec("item.stackable_semantics", "data-item-" + sample.selfId, { selfId: sample.selfId, file: sample.file }, { dataStackable: explicit === undefined ? "missing" : explicit, hot, cold, permissive }, "boolean+data_semantics", stackCitations, "reference_data_comparison"));
  }
  const amountCases = [ { stackable: true, amount: 1 }, { stackable: true, amount: 0 }, { stackable: true, amount: 5 }, { stackable: false, amount: 1 }, { stackable: false, amount: 2 }, { stackable: false, amount: 0 } ];
  for (const c of amountCases) vectors.push(vec("item.stackable_semantics", "row-amount-" + c.stackable + "-" + c.amount, c, { valid: d2RowAmountValid(c.stackable, c.amount) }, "boolean", stackCitations, "reference_formula"));
  const mergeCases = [
    { a: { selfId: 57, enchant: 0, petMeta: null }, b: { selfId: 57, enchant: 0, petMeta: null }, expected: true },
    { a: { selfId: 57, enchant: 0, petMeta: null }, b: { selfId: 58, enchant: 0, petMeta: null }, expected: false },
    { a: { selfId: 51, enchant: 3, petMeta: null }, b: { selfId: 51, enchant: 0, petMeta: null }, expected: false },
    { a: { selfId: 51, enchant: 3, petMeta: null }, b: { selfId: 51, enchant: 3, petMeta: null }, expected: true },
    { a: { selfId: 2375, enchant: 0, petMeta: { dead: false } }, b: { selfId: 2375, enchant: 0, petMeta: null }, expected: false },
  ];
  for (let i = 0; i < mergeCases.length; i += 1) {
    const c = mergeCases[i];
    const compatible = refMergeCompatible(c.a, c.b);
    if (compatible !== c.expected) throw new Error("merge compatibility reference mismatch " + i);
    vectors.push(vec("item.stackable_semantics", "merge-key-" + i, c, { compatible }, "boolean", stackCitations, "reference_formula"));
  }
  // item.data_bounds from the committed data-audit snapshot
  if (!d2DataAudit) throw new Error("D2 data audit snapshot not collected before item bounds vectors");
  const e = d2DataAudit.expected;
  vectors.push(vec("item.data_bounds", "price-mass-bounds", { audit: "item_price_mass_bounds" }, { badPrices: e.itemPriceMass.badPrices, badMasses: e.itemPriceMass.badMasses, maxPrice: e.itemPriceMass.maxPrice, maxMass: e.itemPriceMass.maxMass }, "integer+data_census", boundsCitations, "data_census_checked_against_baseline"));
  vectors.push(vec("item.data_bounds", "stackable-flag-bounds", { audit: "item_stackable_flag_census" }, { explicitTrue: e.itemStackableFlags.explicitTrue, explicitFalse: e.itemStackableFlags.explicitFalse, missingInDataItems: e.itemStackableFlags.missingInDataItems, badFlagValues: e.itemStackableFlags.badFlagValues, grandBossMissing: e.itemStackableFlags.grandBossMissing, grandBossBadFlags: e.itemStackableFlags.grandBossBadFlags }, "integer+data_census", boundsCitations, "data_census_checked_against_baseline"));
  vectors.push(vec("item.data_bounds", "reward-group-and-item-bounds", { audit: "npc_reward_bounds" }, { badOverall: e.rewards.badOverall, badChance: e.rewards.badChance, badMin: e.rewards.badMin, badMax: e.rewards.badMax, minGreaterThanMax: e.rewards.minGreaterThanMax, badItemSelfIds: e.rewards.badItemSelfIds, overallOver100Groups: e.rewards.overallOver100.groups, overallOver100Max: e.rewards.overallOver100.max }, "integer+data_census", boundsCitations, "data_census_checked_against_baseline"));
  vectors.push(vec("item.data_bounds", "recipe-bounds", { audit: "recipe_bounds" }, { malformedRows: e.recipes.malformedRows, invalidTypes: e.recipes.invalidTypes, invalidLevels: e.recipes.invalidLevels, negativeMpCosts: e.recipes.negativeMpCosts, nonPositiveProductCounts: e.recipes.nonPositiveProductCounts, invalidSuccessRates: e.recipes.invalidSuccessRates, nonPositiveRecipeIds: e.recipes.nonPositiveRecipeIds, nonPositiveRecipeItemIds: e.recipes.nonPositiveRecipeItemIds, nonPositiveProductIds: e.recipes.nonPositiveProductIds, successRates: e.recipes.successRates, levels: e.recipes.levels, mpCost: e.recipes.mpCost, productCount: e.recipes.productCount }, "integer+data_census", boundsCitations, "data_census_checked_against_baseline"));
  const dropIds = [57, 1000, 3870, 5789, 5790, 6834, 6841, 6842, 6833, 6529, 7560];
  for (const selfId of dropIds) vectors.push(vec("item.drop_restrictions_and_pet_metadata", "restricted-" + selfId, { selfId }, { dropRestricted: d2IsDropRestricted(selfId) }, "boolean", dropCitations, "reference_formula_checked_against_js"));
  const dropCases = [
    { id: "normal-stackable", alive: true, count: 5, owned: 10, stackable: true, dx: 0, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "normal-nonstackable", alive: true, count: 1, owned: 1, stackable: false, dx: 0, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "nonstackable-count-2", alive: true, count: 2, owned: 2, stackable: false, dx: 0, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "count-zero", alive: true, count: 0, owned: 2, stackable: true, dx: 0, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "count-over-owned", alive: true, count: 3, owned: 2, stackable: true, dx: 0, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "dead-actor", alive: false, count: 1, owned: 1, stackable: true, dx: 0, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "range-xy-exact", alive: true, count: 1, owned: 1, stackable: true, dx: 150, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "range-xy-exceeded", alive: true, count: 1, owned: 1, stackable: true, dx: 151, dy: 0, dz: 0, restricted: false, blocked: false },
    { id: "range-xyz-exceeded", alive: true, count: 1, owned: 1, stackable: true, dx: 100, dy: 100, dz: 0, restricted: false, blocked: false },
    { id: "range-z-exact", alive: true, count: 1, owned: 1, stackable: true, dx: 0, dy: 0, dz: 50, restricted: false, blocked: false },
    { id: "range-z-exceeded", alive: true, count: 1, owned: 1, stackable: true, dx: 0, dy: 0, dz: 51, restricted: false, blocked: false },
    { id: "restricted-seal", alive: true, count: 1, owned: 1, stackable: true, dx: 0, dy: 0, dz: 0, restricted: true, blocked: false },
    { id: "blocked-trade", alive: true, count: 1, owned: 1, stackable: true, dx: 0, dy: 0, dz: 0, restricted: false, blocked: true },
  ];
  for (const c of dropCases) {
    const allowed = refDropAllowed(c);
    const vector = vec("item.drop_restrictions_and_pet_metadata", "drop-" + c.id, c, allowed, "boolean+integer", dropCitations, "reference_formula_checked_against_js");
    if (c.id === "blocked-trade") vector.notes = "Pre-cutover DropItem refuses while a trade/enchant/private-store/mutation is pending; native on_drop_item omits the blocked-state guard (issue 337).";
    vectors.push(vector);
  }
  const spawnCases = [
    { stackable: true, amount: 50, enchant: 7 }, { stackable: true, amount: 1, enchant: 0 },
    { stackable: false, amount: 1, enchant: 3 }, { stackable: false, amount: 3, enchant: 3 },
  ];
  for (const c of spawnCases) {
    const expected = refDropSpawn(c);
    const vector = vec("item.drop_restrictions_and_pet_metadata", "spawn-" + c.stackable + "-" + c.amount, c, expected, "integer+metadata", dropCitations, "reference_formula");
    if (c.stackable) vector.notes = "Stackable rewards spawn one ground stack with enchant reset to 0; non-stackable rewards spawn one instance per unit preserving enchant and pet metadata (native GroundItem currently has no pet metadata field, issue 337).";
    vectors.push(vector);
  }
  const petStates = [
    { inUse: false, dead: false, expired: false }, { inUse: true, dead: false, expired: false },
    { inUse: false, dead: true, expired: false }, { inUse: false, dead: false, expired: true },
    { inUse: true, dead: true, expired: true },
  ];
  for (const pet of petStates) {
    const expected = { petLocked: d2PetLocked(pet) };
    vectors.push(vec("item.pet_locked_guards", "pet-state-" + String(pet.inUse) + "-" + String(pet.dead) + "-" + String(pet.expired), pet, expected, "boolean", petCitations, "reference_formula_checked_against_js"));
  }
  const boundaries = ["sell", "trade", "warehouse-deposit", "warehouse-withdraw", "private-store", "drop", "craft-material"];
  for (const boundary of boundaries) {
    for (const locked of [false, true]) {
      const allowed = !locked;
      const vector = vec("item.pet_locked_guards", "boundary-" + boundary + "-" + (locked ? "locked" : "alive"), { boundary, petLocked: locked, otherwiseEligible: true }, { allowed }, "boolean", petCitations, "reference_formula_checked_against_js");
      vector.notes = "Reference boundary guard refuses pet-locked items (in use/dead/expired); native guards are inconsistent today (sell_to_npc rejects any pet metadata while trade/warehouse/store/craft accept pet-locked items, issue 337).";
      vectors.push(vector);
    }
  }
  addFile("item-rules.json", makeFile(["item.stackable_semantics", "item.data_bounds", "item.drop_restrictions_and_pet_metadata", "item.pet_locked_guards"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, dataBaseline: "verification/c4/data-audit/d2-baseline.json", methods: ["reference_formula", "reference_data_comparison", "data_census"], citationIds: [] }, vectors));
}

function buildShopRules() {
  const priceCitations = ["l2solo-js-npc-shop-price-scale", "l2solo-js-npc-shop-buy-lists", "l2solo-js-buy-shop", "l2solo-rust-data-loader"];
  const guardCitations = ["l2solo-js-purchase", "l2solo-js-buy-shop", "l2solo-js-npc-shop-buy-lists", "l2solo-js-inventory-limits", "l2solo-js-weight-penalty", "l2solo-js-npc-shop-price-scale"];
  const vectors = [];
  const priceCases = [0, -5, 0.4, 1, 1.4, 1.5, 2.5, 3.5, 10.5, 163202.5, 48800000, 2147483647, 2147483650, "abc", null];
  for (const basePrice of priceCases) {
    const price = refShopPrice(basePrice);
    const expected = { price, nativeClamped: Math.min(price, MAX_ADENA), multiplier: 1 };
    const vector = vec("shop.price_resolution", "price-" + JSON.stringify(basePrice), { basePrice }, expected, "integer+f64_rounding", priceCitations, "reference_formula_checked_against_js");
    if (basePrice === 2147483650) vector.notes = "Pre-cutover NpcShopPriceScale.price has no explicit clamp; native scale_npc_price clamps to i32::MAX. Current shop data is well below the cap.";
    vectors.push(vector);
  }
  const fallbackCases = [
    { entryBasePrice: 1000, itemPrice: 900 }, { entryBasePrice: null, itemPrice: 900 }, { entryBasePrice: 0, itemPrice: 900 },
  ];
  for (const c of fallbackCases) {
    const expected = refShopBuyPrice({ entryBasePrice: c.entryBasePrice, itemPrice: c.itemPrice });
    vectors.push(vec("shop.price_resolution", "fallback-" + JSON.stringify(c.entryBasePrice), c, expected, "integer+f64_rounding", priceCitations, "reference_formula"));
  }
  const lineCases = [
    { isAdmin: false, lines: [{ amount: 1, unitPrice: 10, known: true }], adena: 100, expectedAllowed: true },
    { isAdmin: false, lines: [{ amount: 2, unitPrice: 50, known: true }], adena: 100, expectedAllowed: true },
    { isAdmin: false, lines: [{ amount: 1, unitPrice: 100, known: true }], adena: 99, expectedAllowed: false },
    { isAdmin: false, lines: [{ amount: 1, unitPrice: 0, known: true }], adena: 100, expectedAllowed: false },
    { isAdmin: true, lines: [{ amount: 1, unitPrice: 0, known: true }], adena: 0, expectedAllowed: true },
    { isAdmin: false, lines: [{ amount: 1, unitPrice: 10, known: false }], adena: 100, expectedAllowed: false },
    { isAdmin: false, lines: [{ amount: 1, unitPrice: 10, known: true, activeUnitPrice: 11 }], adena: 100, expectedAllowed: false },
    { isAdmin: false, lines: [{ amount: 0, unitPrice: 10, known: true }], adena: 100, expectedAllowed: false },
    { isAdmin: false, lines: [{ amount: 1, unitPrice: -1, known: true }], adena: 100, expectedAllowed: false },
    { isAdmin: false, lines: [{ amount: 2, unitPrice: 2000000000, known: true }], adena: 4000000000, expectedAllowed: false },
    { isAdmin: false, lines: [{ amount: 1, unitPrice: 2000000000, known: true }], adena: 2000000000, expectedAllowed: true },
    { isAdmin: false, lines: [], adena: 100, expectedAllowed: false },
    { isAdmin: false, listId: 3, activeListId: 4, lines: [{ amount: 1, unitPrice: 10, known: true }], adena: 100, expectedAllowed: false },
    { isAdmin: false, listId: 3, activeListId: 3, lines: [{ amount: 1, unitPrice: 10, known: true }], adena: 100, expectedAllowed: true },
  ];
  for (let i = 0; i < lineCases.length; i += 1) {
    const c = lineCases[i];
    const expected = refBuyAdmission(c);
    if (expected.allowed !== c.expectedAllowed) throw new Error("buy admission reference mismatch case " + i);
    vectors.push(vec("shop.buy_guards", "admission-" + i, c, expected, "integer+boolean", guardCitations, "reference_formula"));
  }
  const stackCases = [
    { stackCurrent: 100, stackAdded: 50, expectedAllowed: true },
    { stackCurrent: MAX_ADENA - 1, stackAdded: 1, expectedAllowed: true },
    { stackCurrent: MAX_ADENA, stackAdded: 1, expectedAllowed: false },
  ];
  for (const c of stackCases) {
    const expected = { allowed: c.stackCurrent + c.stackAdded <= MAX_ADENA };
    if (expected.allowed !== c.expectedAllowed) throw new Error("stack cap reference mismatch");
    vectors.push(vec("shop.buy_guards", "stack-cap-" + c.stackCurrent + "-" + c.stackAdded, c, expected, "integer", guardCitations, "reference_formula"));
  }
  addFile("shop-rules.json", makeFile(["shop.price_resolution", "shop.buy_guards"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula_checked_against_js"], citationIds: [] }, vectors));
}

function buildWarehouseEligibility() {
  const citations = ["l2solo-js-warehouse-item-rules", "l2solo-js-personal-warehouse", "l2solo-js-personal-warehouse-limits", "l2solo-js-item", "l2solo-js-castle-services", "l2solo-js-c4-beginner-shots", "l2solo-rust-data-loader"];
  const vectors = [];
  const depositCases = [
    { id: "normal", selfId: 1060, amount: 5, equipped: false, petLocked: false, class2: 5, kind: "Other.Potion" },
    { id: "equipped", selfId: 51, amount: 1, equipped: true, petLocked: false, class2: 0, kind: "Weapon.Sword" },
    { id: "pet-locked", selfId: 2375, amount: 1, equipped: false, petLocked: true, class2: 5, kind: "Other.PetCollar" },
    { id: "castle-regalia", selfId: 6834, amount: 1, equipped: false, petLocked: false, class2: 1, kind: "Armor.Wear" },
    { id: "quest", selfId: 1000, amount: 1, equipped: false, petLocked: false, class2: 3, kind: "Other.Quest" },
    { id: "class2-three", selfId: 1060, amount: 1, equipped: false, petLocked: false, class2: 3, kind: "Other.Potion" },
    { id: "adena", selfId: 57, amount: 100, equipped: false, petLocked: false, class2: 4, kind: "Other.None" },
    { id: "zero-amount", selfId: 1060, amount: 0, equipped: false, petLocked: false, class2: 5, kind: "Other.Potion" },
    { id: "beginner-shot", selfId: 5789, amount: 10, equipped: false, petLocked: false, class2: 5, kind: "Other.Shot" },
  ];
  for (const c of depositCases) {
    const canDeposit = refCanDepositItem(c);
    const vector = vec("warehouse.item_eligibility", "deposit-" + c.id, c, { canDeposit }, "boolean", citations, "reference_formula_checked_against_js");
    if (c.id === "pet-locked") vector.notes = "Pre-cutover WarehouseItemRules.canDeposit refuses pet-locked rows; native can_deposit_item omits the pet-locked check (issue 337).";
    if (c.id === "zero-amount") vector.notes = "Pre-cutover JS canDeposit does not check amount > 0 while native can_deposit_item and line validation refuse zero/negative amounts; the reference uses the native/normalized guard.";
    vectors.push(vector);
  }
  const withdrawCases = [
    { id: "stackable-partial", ownedByAccount: true, petLocked: false, stackable: true, rowAmount: 10, amountRequested: 4 },
    { id: "stackable-full", ownedByAccount: true, petLocked: false, stackable: true, rowAmount: 10, amountRequested: 10 },
    { id: "stackable-over", ownedByAccount: true, petLocked: false, stackable: true, rowAmount: 10, amountRequested: 11 },
    { id: "nonstackable-one", ownedByAccount: true, petLocked: false, stackable: false, rowAmount: 1, amountRequested: 1 },
    { id: "nonstackable-partial", ownedByAccount: true, petLocked: false, stackable: false, rowAmount: 1, amountRequested: 0 },
    { id: "pet-locked", ownedByAccount: true, petLocked: true, stackable: true, rowAmount: 10, amountRequested: 1 },
    { id: "wrong-account", ownedByAccount: false, petLocked: false, stackable: true, rowAmount: 10, amountRequested: 1 },
  ];
  for (const c of withdrawCases) vectors.push(vec("warehouse.item_eligibility", "withdraw-" + c.id, c, { allowed: refCanWithdrawItem(c) }, "boolean", citations, "reference_formula"));
  const blocks = [
    { id: "alive-free", dead: false, leaving: false, privateStore: false, activeEnchant: false, activeTrade: false },
    { id: "dead", dead: true, leaving: false, privateStore: false, activeEnchant: false, activeTrade: false },
    { id: "leaving", dead: false, leaving: true, privateStore: false, activeEnchant: false, activeTrade: false },
    { id: "private-store", dead: false, leaving: false, privateStore: true, activeEnchant: false, activeTrade: false },
    { id: "enchant", dead: false, leaving: false, privateStore: false, activeEnchant: true, activeTrade: false },
    { id: "active-trade", dead: false, leaving: false, privateStore: false, activeEnchant: false, activeTrade: true },
  ];
  for (const c of blocks) {
    const blocked = refWarehouseBlocked(c);
    const vector = vec("warehouse.item_eligibility", "blocked-" + c.id, c, { blocked, allowed: !blocked }, "boolean", citations, "reference_formula");
    if (c.id === "active-trade") vector.notes = "Pre-cutover hasBlockedState blocks active trade; native is_warehouse_npc blocks private store and enchant but not an active trade (issue 337).";
    vectors.push(vector);
  }
  const npcCases = [
    { id: "keeper-in-range", title: "Warehouse Keeper", living: true, windowOpen: true, distance: 10, arenaManager: false },
    { id: "chief-in-range", title: "Warehouse Chief", living: true, windowOpen: true, distance: 300, arenaManager: false },
    { id: "freightman", title: "Freightman", living: true, windowOpen: true, distance: 100, arenaManager: false },
    { id: "out-of-range", title: "Warehouse Keeper", living: true, windowOpen: true, distance: 301, arenaManager: false },
    { id: "wrong-title", title: "Merchant", living: true, windowOpen: true, distance: 10, arenaManager: false },
    { id: "dead", title: "Warehouse Keeper", living: false, windowOpen: true, distance: 10, arenaManager: false },
    { id: "no-window", title: "Warehouse Keeper", living: true, windowOpen: false, distance: 10, arenaManager: false },
    { id: "arena-manager", title: "Warehouse Keeper", living: true, windowOpen: true, distance: 10, arenaManager: true },
  ];
  for (const c of npcCases) vectors.push(vec("warehouse.item_eligibility", "npc-" + c.id, c, { allowed: refWarehouseNpcAllowed(c) }, "boolean", citations, "reference_formula"));
  addFile("warehouse-eligibility.json", makeFile(["warehouse.item_eligibility"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula_checked_against_js"], citationIds: [] }, vectors));
}

function buildTradeSettlement() {
  const eligibilityCitations = ["l2solo-js-bot-trade-service", "l2solo-js-private-store", "l2solo-js-c4-beginner-shots", "l2solo-js-private-store", "l2solo-js-item"];
  const escrowCitations = ["l2solo-js-trade-request", "l2solo-js-add-trade-item", "l2solo-js-trade-done", "l2solo-js-bot-trade-service"];
  const settlementCitations = ["l2solo-js-bot-trade-service", "l2solo-js-trade-done", "l2solo-rust-economy-verified"];
  const vectors = [];
  const eligibilityCases = [
    { id: "normal-potion", selfId: 1060, kind: "Other.Potion", class2: 5, equipped: false, amount: 5, petLocked: false },
    { id: "adena", selfId: 57, kind: "Other.None", class2: 4, equipped: false, amount: 100, petLocked: false },
    { id: "weapon", selfId: 51, kind: "Weapon.Sword", class2: 0, equipped: false, amount: 1, petLocked: false },
    { id: "equipped", selfId: 51, kind: "Weapon.Sword", class2: 0, equipped: true, amount: 1, petLocked: false },
    { id: "beginner-soulshot", selfId: 5789, kind: "Other.Shot", class2: 5, equipped: false, amount: 10, petLocked: false },
    { id: "beginner-spiritshot", selfId: 5790, kind: "Other.Shot", class2: 5, equipped: false, amount: 10, petLocked: false },
    { id: "ambition-seal", selfId: 3870, kind: "Other.Quest", class2: 3, equipped: false, amount: 1, petLocked: false },
    { id: "castle-regalia", selfId: 6834, kind: "Armor.Wear", class2: 1, equipped: false, amount: 1, petLocked: false },
    { id: "non-regalia-6842", selfId: 6842, kind: "Armor.Wear", class2: 1, equipped: false, amount: 1, petLocked: false },
    { id: "quest-kind", selfId: 1000, kind: "Other.Quest", class2: 3, equipped: false, amount: 1, petLocked: false },
    { id: "pet-collar", selfId: 2375, kind: "Other.PetCollar", class2: 5, equipped: false, amount: 1, petLocked: false },
    { id: "pet-locked", selfId: 2375, kind: "Other.PetCollar", class2: 5, equipped: false, amount: 1, petLocked: true },
    { id: "class2-three", selfId: 1060, kind: "Other.Potion", class2: 3, equipped: false, amount: 1, petLocked: false },
    { id: "zero-amount", selfId: 1060, kind: "Other.Potion", class2: 5, equipped: false, amount: 0, petLocked: false },
  ];
  for (const c of eligibilityCases) {
    const tradable = refIsTradableItem(c);
    vectors.push(vec("trade.item_eligibility", "eligibility-" + c.id, c, { tradable }, "boolean", eligibilityCitations, "reference_formula"));
  }
  const offerCases = [
    { id: "stackable-count", selfId: 1060, kind: "Other.Potion", class2: 5, equipped: false, amount: 5, owned: 10, stackable: true, petLocked: false, lines: 0 },
    { id: "stackable-over-owned", selfId: 1060, kind: "Other.Potion", class2: 5, equipped: false, amount: 11, owned: 10, stackable: true, petLocked: false, lines: 0 },
    { id: "nonstackable-one", selfId: 51, kind: "Weapon.Sword", class2: 0, equipped: false, amount: 1, owned: 1, stackable: false, petLocked: false, lines: 0 },
    { id: "nonstackable-two", selfId: 51, kind: "Weapon.Sword", class2: 0, equipped: false, amount: 2, owned: 2, stackable: false, petLocked: false, lines: 0 },
    { id: "duplicate-object-id", objectId: 1, selfId: 51, kind: "Weapon.Sword", class2: 0, equipped: false, amount: 1, owned: 1, stackable: false, petLocked: false, lines: 1, duplicateObjectId: true },
    { id: "line-limit-64", selfId: 1060, kind: "Other.Potion", class2: 5, equipped: false, amount: 1, owned: 10, stackable: true, petLocked: false, lines: 64 },
  ];
  for (const c of offerCases) vectors.push(vec("trade.item_eligibility", "offer-" + c.id, c, refTradeOfferAllowed(c), "integer+boolean", eligibilityCitations, "reference_formula"));
  const escrowCases = [
    { id: "request-open", state: { phase: "idle" }, action: { type: "request" } },
    { id: "accept-opens", state: { phase: "requested" }, action: { type: "accept" } },
    { id: "decline-cancels", state: { phase: "requested" }, action: { type: "decline" } },
    { id: "expire-cancels", state: { phase: "requested" }, action: { type: "expire" } },
    { id: "accept-after-open-noop", state: { phase: "open" }, action: { type: "accept" } },
    { id: "confirm-first", state: { phase: "open", aConfirmed: false, bConfirmed: false }, action: { type: "confirmA" } },
    { id: "confirm-both-settles", state: { phase: "open", aConfirmed: true, bConfirmed: false }, action: { type: "confirmB" } },
    { id: "confirm-idempotent", state: { phase: "open", aConfirmed: true, bConfirmed: false }, action: { type: "confirmA" } },
    { id: "confirm-B-first", state: { phase: "open", aConfirmed: false, bConfirmed: false }, action: { type: "confirmB" } },
    { id: "settled-terminal", state: { phase: "settled", aConfirmed: true, bConfirmed: true }, action: { type: "cancel" } },
    { id: "cancel-open", state: { phase: "open", aConfirmed: true, bConfirmed: false }, action: { type: "cancel" } },
    { id: "partner-gone", state: { phase: "open", aConfirmed: false, bConfirmed: false }, action: { type: "partnerGone" } },
    { id: "partner-dead", state: { phase: "open", aConfirmed: false, bConfirmed: false }, action: { type: "partnerDead" } },
    { id: "partner-store", state: { phase: "open", aConfirmed: false, bConfirmed: false }, action: { type: "partnerStore" } },
    { id: "out-of-range", state: { phase: "open", aConfirmed: false, bConfirmed: false }, action: { type: "outOfRange" } },
    { id: "add-while-confirmed-noop", state: { phase: "open", aConfirmed: true, bConfirmed: false }, action: { type: "add" } },
    { id: "cancelled-terminal", state: { phase: "cancelled" }, action: { type: "confirmA" } },
  ];
  for (const c of escrowCases) vectors.push(vec("trade.escrow_lifecycle", "escrow-" + c.id, c, refEscrowStep(c.state, c.action), "state_machine", escrowCitations, "reference_formula"));
  const settlementCases = [
    { id: "single-item-swap", aItems: [{ selfId: 51, amount: 1 }], bItems: [{ selfId: 57, amount: 1000 }], aOffer: [{ selfId: 51, amount: 1 }], bOffer: [{ selfId: 57, amount: 1000 }] },
    { id: "same-item-stacks", aItems: [{ selfId: 1060, amount: 100 }], bItems: [{ selfId: 57, amount: 500 }], aOffer: [{ selfId: 1060, amount: 40 }], bOffer: [{ selfId: 57, amount: 500 }] },
    { id: "empty-swap", aItems: [{ selfId: 57, amount: 100 }], bItems: [{ selfId: 57, amount: 200 }], aOffer: [], bOffer: [] },
    { id: "adena-swap", aItems: [{ selfId: 57, amount: 1000 }], bItems: [{ selfId: 57, amount: 250 }], aOffer: [{ selfId: 57, amount: 300 }], bOffer: [{ selfId: 57, amount: 50 }] },
    { id: "enchant-keyed-stacks", aItems: [{ selfId: 51, amount: 1, enchant: 3 }, { selfId: 51, amount: 1, enchant: 0 }], bItems: [{ selfId: 57, amount: 500 }], aOffer: [{ selfId: 51, amount: 1, enchant: 3 }], bOffer: [{ selfId: 57, amount: 500 }] },
    { id: "offer-missing-item", aItems: [{ selfId: 51, amount: 1 }], bItems: [{ selfId: 57, amount: 100 }], aOffer: [{ selfId: 51, amount: 2 }], bOffer: [] },
    { id: "stack-overflow-receiver", aItems: [{ selfId: 57, amount: MAX_STACK - 1 }], bItems: [{ selfId: 57, amount: 100 }], aOffer: [], bOffer: [{ selfId: 57, amount: 100 }] },
    { id: "double-swap-same-kind", aItems: [{ selfId: 51, amount: 1 }], bItems: [{ selfId: 51, amount: 1 }], aOffer: [{ selfId: 51, amount: 1 }], bOffer: [{ selfId: 51, amount: 1 }] },
  ];
  for (const c of settlementCases) vectors.push(vec("trade.settlement_conservation", "settlement-" + c.id, c, refTradeSettlement(c), "integer+multiset", settlementCitations, "reference_formula"));
  addFile("trade-settlement.json", makeFile(["trade.item_eligibility", "trade.escrow_lifecycle", "trade.settlement_conservation"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "state_machine"], citationIds: [] }, vectors));
}

function buildCraft() {
  const levelCitations = ["l2solo-js-common-craft-skills", "l2solo-js-c4-recipe-items", "l2hub-c4-skill-172-create-item", "l2hub-c4-skill-1320-create-common-item", "l2hub-c4-skill-1322-create-common-item"];
  const limitCitations = ["l2solo-js-recipe-crafting", "l2solo-js-craft-materials", "l2solo-js-backpack", "l2solo-js-inventory-limits", "l2solo-js-weight-penalty"];
  const stationCitations = ["l2solo-js-station-recipe", "l2solo-js-manufacture-shop", "l2solo-js-recipe-crafting", "l2solo-js-craft-materials"];
  const vectors = [];
  for (let level = 0; level <= 80; level += 1) {
    const craftLevel = refAutoCommonCraftLevel(level);
    if ([0, 1, 4, 5, 19, 20, 27, 28, 35, 36, 42, 43, 48, 49, 54, 55, 61, 62, 69, 70, 78, 80].includes(level)) {
      vectors.push(vec("craft.craft_level_and_learning", "auto-common-level-" + level, { characterLevel: level }, { craftLevel, automaticSkills: refAutomaticCommonSkills(level) }, "integer", levelCitations, "reference_formula_checked_against_js"));
    }
  }
  const fallbackCases = [
    { id: "dwarven-skill", dwarven: true, learnedSkill: 5, isCrafter: false, characterLevel: 1 },
    { id: "dwarven-crafter-fallback", dwarven: true, learnedSkill: null, isCrafter: true, characterLevel: 1 },
    { id: "dwarven-noncrafter", dwarven: true, learnedSkill: null, isCrafter: false, characterLevel: 20 },
    { id: "common-skill", dwarven: false, learnedSkill: 4, isCrafter: false, characterLevel: 78 },
    { id: "common-auto", dwarven: false, learnedSkill: null, isCrafter: false, characterLevel: 28 },
  ];
  for (const c of fallbackCases) {
    const level = c.dwarven ? (c.learnedSkill !== null ? c.learnedSkill : (c.isCrafter ? 1 : 0)) : (c.learnedSkill !== null ? c.learnedSkill : refAutoCommonCraftLevel(c.characterLevel));
    vectors.push(vec("craft.craft_level_and_learning", "craft-level-" + c.id, c, { level }, "integer", levelCitations, "reference_formula"));
  }
  const learnCases = [
    { id: "new-learnable", known: false, craftLevel: 5, recipeLevel: 5, scrollCount: 1 },
    { id: "new-too-low", known: false, craftLevel: 4, recipeLevel: 5, scrollCount: 1 },
    { id: "already-known", known: true, craftLevel: 9, recipeLevel: 1, scrollCount: 2 },
    { id: "scroll-count-3", known: false, craftLevel: 8, recipeLevel: 6, scrollCount: 3 },
  ];
  for (const c of learnCases) vectors.push(vec("craft.craft_level_and_learning", "learn-" + c.id, c, refUseRecipeItem(c), "integer+boolean", levelCitations, "reference_formula"));
  const planCases = [
    { id: "single-material", required: [{ selfId: 1060, amount: 5 }], bag: [{ id: 1, selfId: 1060, amount: 10, equipped: false }] },
    { id: "aggregate-duplicate-requirements", required: [{ selfId: 1060, amount: 3 }, { selfId: 1060, amount: 4 }], bag: [{ id: 1, selfId: 1060, amount: 10, equipped: false }] },
    { id: "two-materials", required: [{ selfId: 1060, amount: 2 }, { selfId: 1463, amount: 100 }], bag: [{ id: 1, selfId: 1060, amount: 2, equipped: false }, { id: 2, selfId: 1463, amount: 60, equipped: false }, { id: 3, selfId: 1463, amount: 40, equipped: false }] },
    { id: "equipped-row-skipped", required: [{ selfId: 51, amount: 1 }], bag: [{ id: 1, selfId: 51, amount: 1, equipped: true }, { id: 2, selfId: 51, amount: 1, equipped: false }] },
    { id: "insufficient", required: [{ selfId: 1463, amount: 100 }], bag: [{ id: 1, selfId: 1463, amount: 99, equipped: false }] },
    { id: "missing-material", required: [{ selfId: 6692, amount: 1 }], bag: [] },
  ];
  for (const c of planCases) vectors.push(vec("craft.material_and_limits", "material-plan-" + c.id, c, refMaterialPlan(c), "integer+list_order", limitCitations, "reference_formula_checked_against_js"));
  const craftLimitCases = [
    { id: "normal-new-stack", existing: 0, productCount: 1, hasExistingStack: false, stackable: true, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 10, productMass: 5, load: 100, maxLoad: 1000 },
    { id: "merge-existing-stack", existing: 100, productCount: 50, hasExistingStack: true, stackable: true, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 10, productMass: 5, load: 100, maxLoad: 1000 },
    { id: "stack-overflow", existing: MAX_STACK - 1, productCount: 2, hasExistingStack: true, stackable: true, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 0, productMass: 0, load: 0, maxLoad: 1000 },
    { id: "freed-slot-offsets", existing: 0, productCount: 1, hasExistingStack: false, stackable: true, freedSlots: 1, items: 80, capacity: 80, consumedLoad: 10, productMass: 5, load: 100, maxLoad: 1000 },
    { id: "full-bag-new-product", existing: 0, productCount: 1, hasExistingStack: false, stackable: true, freedSlots: 0, items: 80, capacity: 80, consumedLoad: 10, productMass: 5, load: 100, maxLoad: 1000 },
    { id: "nonstackable-product-slots", existing: 0, productCount: 3, hasExistingStack: false, stackable: false, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 0, productMass: 1, load: 0, maxLoad: 1000 },
    { id: "weight-delta-ok", existing: 0, productCount: 1, hasExistingStack: false, stackable: true, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 10, productMass: 5, load: 100, maxLoad: 1000 },
    { id: "weight-delta-over", existing: 0, productCount: 100, hasExistingStack: false, stackable: true, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 0, productMass: 20, load: 900, maxLoad: 1000 },
    { id: "consumed-load-offsets-weight", existing: 0, productCount: 100, hasExistingStack: false, stackable: true, freedSlots: 0, items: 10, capacity: 80, consumedLoad: 5000, productMass: 20, load: 900, maxLoad: 1000 },
  ];
  for (const c of craftLimitCases) vectors.push(vec("craft.material_and_limits", "limit-" + c.id, c, refCraftLimits(c), "integer+rational", limitCitations, "reference_formula"));
  const successCases = [
    { successRate: 100, rollPercent: 0 }, { successRate: 100, rollPercent: 99 }, { successRate: 60, rollPercent: 0 }, { successRate: 60, rollPercent: 59 },
    { successRate: 60, rollPercent: 60 }, { successRate: 60, rollPercent: 99 }, { successRate: 70, rollPercent: 69 }, { successRate: 70, rollPercent: 70 },
    { successRate: 25, rollPercent: 24 }, { successRate: 25, rollPercent: 25 }, { successRate: 0, rollPercent: 0 },
  ];
  for (const c of successCases) vectors.push(vec("craft.material_and_limits", "success-" + c.successRate + "-" + c.rollPercent, c, { success: refCraftSuccess(c.successRate, c.rollPercent), consumesMaterials: true, consumesMp: true }, "integer+boolean", limitCitations, "reference_formula"));
  const mpCases = [
    { id: "enough-mp", mp: 100, mpCost: 75 }, { id: "exact-mp", mp: 75, mpCost: 75 }, { id: "insufficient-mp", mp: 74, mpCost: 75 }, { id: "insufficient-mp-large-cost", mp: 1, mpCost: 900 },
  ];
  for (const c of mpCases) {
    const allowed = c.mp >= c.mpCost;
    const vector = vec("craft.material_and_limits", "mp-" + c.id, c, { allowed, mpAfter: allowed ? c.mp - c.mpCost : c.mp }, "integer", limitCitations, "reference_formula");
    if (!allowed) vector.notes = "MP is checked before any deduction; a rejected craft leaves MP unchanged (native craft.rs returns before computing/persisting next_mp).";
    vectors.push(vector);
  }
  const batchCases = [0, 1, 2, 64, 65];
  for (const batches of batchCases) {
    const allowed = batches >= 1 && batches <= 64;
    vectors.push(vec("craft.manufacture_station", "batch-" + batches, { unitPrice: 1000, batches }, { allowed, price: 1000 * batches }, "integer", stationCitations, "reference_formula"));
  }
  const stripCases = [
    { id: "scroll-in-materials", recipeItemId: 5008, materials: [{ selfId: 5008, amount: 1 }, { selfId: 1060, amount: 2 }] },
    { id: "no-scroll-material", recipeItemId: 5008, materials: [{ selfId: 1060, amount: 2 }] },
    { id: "only-scroll", recipeItemId: 5008, materials: [{ selfId: 5008, amount: 1 }] },
  ];
  for (const c of stripCases) {
    const materials = c.materials.filter((row) => row.selfId !== c.recipeItemId);
    vectors.push(vec("craft.manufacture_station", "station-strip-" + c.id, c, { materials }, "integer+list", stationCitations, "reference_formula_checked_against_js"));
  }
  const stationOrderCases = [
    { id: "human-60pct-batch-1", successRate: 60, batches: 1, isBot: false, station: false, allowed: true },
    { id: "human-60pct-batch-2", successRate: 60, batches: 2, isBot: false, station: false, allowed: true },
    { id: "bot-60pct-batch-1", successRate: 60, batches: 1, isBot: true, station: true, allowed: true },
    { id: "bot-60pct-batch-2", successRate: 60, batches: 2, isBot: true, station: true, allowed: false },
    { id: "bot-100pct-batch-4", successRate: 100, batches: 4, isBot: true, station: true, allowed: true },
  ];
  for (const c of stationOrderCases) {
    const allowed = c.batches >= 1 && c.batches <= 64 && !(c.isBot && c.successRate < 100 && c.batches > 1);
    if (allowed !== c.allowed) throw new Error("station order reference mismatch " + c.id);
    vectors.push(vec("craft.manufacture_station", "station-order-" + c.id, c, { allowed, alwaysSucceeds: c.isBot || c.successRate >= 100, crafterMpCost: c.station ? 0 : undefined }, "boolean", stationCitations, "reference_formula"));
  }
  addFile("craft.json", makeFile(["craft.craft_level_and_learning", "craft.material_and_limits", "craft.manufacture_station"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula_checked_against_js"], citationIds: [] }, vectors));
}

function buildEnchantRules() {
  const targetCitations = ["l2solo-js-c4-enchant-rules", "l2solo-js-c4-enchant-scrolls", "l2solo-js-enchant", "l2solo-js-enchant-limits", "l2solo-rust-items-core-enchant"];
  const chanceCitations = ["l2solo-js-c4-enchant-rules", "l2solo-js-enchant", "l2solo-js-enchant-limits", "l2solo-js-default-config", "l2solo-rust-c4-rules-verified"];
  const outcomeCitations = ["l2solo-js-enchant", "l2solo-js-economy-native", "l2solo-rust-economy-verified"];
  const crystalCitations = ["l2solo-js-c4-enchant-rules", "l2solo-js-enchant", "l2solo-rust-items-core-enchant", "l2solo-data-items-tree"];
  const vectors = [];
  for (const id of Object.keys(D2_ENCHANT_SCROLLS).map(Number).sort((a, b) => a - b)) {
    const [grade, target, scrollType] = D2_ENCHANT_SCROLLS[id];
    vectors.push(vec("enchant.valid_target", "scroll-" + id, { selfId: id }, { spec: { grade, target, scrollType } }, "data_catalog", targetCitations, "reference_formula_checked_against_js"));
  }
  vectors.push(vec("enchant.valid_target", "scroll-catalog-count", {}, { count: Object.keys(D2_ENCHANT_SCROLLS).length }, "integer", targetCitations, "reference_formula_checked_against_js"));
  const categoryCases = [
    { id: "weapon-sword", kind: "Weapon.Sword", isWeapon: true, isArmor: false },
    { id: "weapon-bow", kind: "Weapon.Bow", isWeapon: true, isArmor: false },
    { id: "armor-chain", kind: "Armor.Chain", isWeapon: false, isArmor: true },
    { id: "accessory-jewel", kind: "Armor.Jewel", isWeapon: false, isArmor: true },
    { id: "other-potion", kind: "Other.Potion", isWeapon: false, isArmor: false },
  ];
  for (const c of categoryCases) {
    const category = refEnchantCategory(c.kind, c.isWeapon, c.isArmor);
    vectors.push(vec("enchant.valid_target", "category-" + c.id, c, { category }, "enum", targetCitations, "reference_formula_checked_against_js"));
  }
  const gradeCases = ["D", "d", "C", "B", "A", "S", "none", "NONE", "rankX"];
  for (const grade of gradeCases) vectors.push(vec("enchant.valid_target", "grade-" + JSON.stringify(grade), { rank: grade }, { grade: refEnchantGrade(grade) }, "enum", targetCitations, "reference_formula_checked_against_js"));
  const targetCases = [
    { id: "weapon-match", category: "weapon", scrollTarget: "weapon", itemGrade: "D", scrollGrade: "D", selfId: 955, amount: 1 },
    { id: "weapon-target-armor-scroll", category: "weapon", scrollTarget: "armor", itemGrade: "D", scrollGrade: "D", selfId: 956, amount: 1 },
    { id: "armor-match", category: "armor", scrollTarget: "armor", itemGrade: "A", scrollGrade: "A", selfId: 730, amount: 1 },
    { id: "accessory-uses-armor-scroll", category: "accessory", scrollTarget: "armor", itemGrade: "A", scrollGrade: "A", selfId: 730, amount: 1 },
    { id: "accessory-weapon-scroll", category: "accessory", scrollTarget: "weapon", itemGrade: "A", scrollGrade: "A", selfId: 729, amount: 1 },
    { id: "grade-mismatch", category: "weapon", scrollTarget: "weapon", itemGrade: "C", scrollGrade: "D", selfId: 955, amount: 1 },
    { id: "empty-rank-mismatch", category: "armor", scrollTarget: "armor", itemGrade: "", scrollGrade: "D", selfId: 730, amount: 1 },
    { id: "fishing-rod", category: "weapon", scrollTarget: "weapon", itemGrade: "D", scrollGrade: "D", selfId: 6529, amount: 1 },
    { id: "fishing-rod-7560", category: "weapon", scrollTarget: "weapon", itemGrade: "D", scrollGrade: "D", selfId: 7560, amount: 1 },
    { id: "hero-weapon", category: "weapon", scrollTarget: "weapon", itemGrade: "S", scrollGrade: "S", selfId: 7816, amount: 1 },
    { id: "stacked-target", category: "weapon", scrollTarget: "weapon", itemGrade: "D", scrollGrade: "D", selfId: 955, amount: 2 },
  ];
  for (const c of targetCases) vectors.push(vec("enchant.valid_target", "target-" + c.id, c, { valid: refEnchantValidTarget(c) }, "boolean", targetCitations, "reference_formula"));
  const maxCases = [
    { id: "unset-zero", configured: 0 }, { id: "configured-20", configured: 20 }, { id: "configured-max", configured: 32767 }, { id: "configured-over", configured: 40000 }, { id: "negative", configured: -5 },
  ];
  for (const c of maxCases) vectors.push(vec("enchant.valid_target", "max-" + c.id, c, { maxEnchant: refEnchantMax(c.configured) }, "integer", targetCitations, "reference_formula"));
  const ampCases = [ { oldLevel: 0, maxLevel: 20 }, { oldLevel: 19, maxLevel: 20 }, { oldLevel: 20, maxLevel: 20 }, { oldLevel: 32766, maxLevel: 32767 }, { oldLevel: 32767, maxLevel: 32767 } ];
  for (const c of ampCases) vectors.push(vec("enchant.valid_target", "level-allowed-" + c.oldLevel + "-" + c.maxLevel, c, { allowed: c.oldLevel < c.maxLevel }, "boolean", targetCitations, "reference_formula"));
  const chanceCases = [
    { category: "weapon", magic: false, scrollType: "normal", safe: false, config: {} },
    { category: "weapon", magic: true, scrollType: "normal", safe: false, config: {} },
    { category: "weapon", magic: false, scrollType: "blessed", safe: false, config: {} },
    { category: "weapon", magic: true, scrollType: "crystal", safe: false, config: {} },
    { category: "armor", magic: false, scrollType: "normal", safe: false, config: {} },
    { category: "accessory", magic: false, scrollType: "normal", safe: false, config: {} },
    { category: "weapon", magic: false, scrollType: "normal", safe: true, config: {} },
    { category: "weapon", magic: true, scrollType: "normal", safe: true, config: {} },
    { category: "weapon", magic: false, scrollType: "normal", safe: false, config: { weaponChance: 100 } },
    { category: "accessory", magic: false, scrollType: "crystal", safe: false, config: { crystalAccessoryChance: 75 } },
  ];
  for (const c of chanceCases) {
    const expected = { chance: c.safe ? 100 : refEnchantChance(c.category, c.scrollType, c.magic, c.config) };
    vectors.push(vec("enchant.chance_and_safe", "chance-" + c.category + "-" + c.scrollType + "-" + (c.magic ? "magic" : "fighter") + "-" + (c.safe ? "safe" : "roll") + "-" + JSON.stringify(c.config), c, expected, "integer_percent", chanceCitations, "reference_formula_checked_against_js"));
  }
  // C4 per-grade / per-level enchant curve cases (+15 halving, D/NG magic = 70%, armor +4..+20, full-body slot 15).
  const curveChanceCases = [
    { id: "wpn-magic-D-lv3", category: "weapon", magic: true, scrollType: "normal", safe: false, grade: "D", level: 3, config: {} },
    { id: "wpn-magic-NONE-lv3", category: "weapon", magic: true, scrollType: "normal", safe: false, grade: "NONE", level: 3, config: {} },
    { id: "wpn-fighter-D-lv15", category: "weapon", magic: false, scrollType: "normal", safe: false, grade: "D", level: 15, config: {} },
    { id: "wpn-magic-C-lv15", category: "weapon", magic: true, scrollType: "normal", safe: false, grade: "C", level: 15, config: {} },
    { id: "armor-full-slot15-lv3", category: "armor", magic: false, scrollType: "normal", safe: false, grade: "D", slot: 15, level: 3, config: {} },
    { id: "armor-full-slot15-lv4", category: "armor", magic: false, scrollType: "normal", safe: false, grade: "D", slot: 15, level: 4, config: {} },
    { id: "armor-full-slot15-lv15", category: "armor", magic: false, scrollType: "normal", safe: false, grade: "D", slot: 15, level: 15, config: {} },
    { id: "armor-full-slot15-lv20", category: "armor", magic: false, scrollType: "normal", safe: false, grade: "D", slot: 15, level: 20, config: {} },
    { id: "armor-norm-slot10-lv20", category: "armor", magic: false, scrollType: "normal", safe: false, grade: "D", slot: 10, level: 20, config: {} },
  ];
  for (let lv = 4; lv <= 19; lv += 1) {
    curveChanceCases.push({ id: "armor-norm-slot10-lv" + lv, category: "armor", magic: false, scrollType: "normal", safe: false, grade: "D", slot: 10, level: lv, config: {} });
  }
  for (const c of curveChanceCases) {
    const { id, ...inputs } = c;
    const expected = { chance: refEnchantChance(c.category, c.scrollType, c.magic, c.config, c.grade, c.slot === 15, c.level) };
    vectors.push(vec("enchant.chance_and_safe", "curve-" + id, inputs, expected, "f64_percent", chanceCitations, "reference_formula"));
  }
  const safeCases = [
    { category: "weapon", slot: 7, level: 0, safeMax: 3, safeMaxFull: 4 },
    { category: "weapon", slot: 7, level: 2, safeMax: 3, safeMaxFull: 4 },
    { category: "weapon", slot: 7, level: 3, safeMax: 3, safeMaxFull: 4 },
    { category: "armor", slot: 10, level: 3, safeMax: 3, safeMaxFull: 4 },
    { category: "armor", slot: 15, level: 3, safeMax: 3, safeMaxFull: 4 },
    { category: "armor", slot: 15, level: 4, safeMax: 3, safeMaxFull: 4 },
    { category: "armor", slot: 15, level: 3, safeMax: 3, safeMaxFull: 0 },
    { category: "accessory", slot: 15, level: 3, safeMax: 3, safeMaxFull: 4 },
    { category: "weapon", slot: 7, level: 2, safeMax: 2, safeMaxFull: 4 },
  ];
  for (const c of safeCases) vectors.push(vec("enchant.chance_and_safe", "safe-" + c.category + "-" + c.slot + "-" + c.level + "-" + c.safeMax + "-" + c.safeMaxFull, c, { safe: refEnchantSafe(c.category, c.slot, c.level, c.safeMax, c.safeMaxFull) }, "boolean", chanceCitations, "reference_formula"));
  const outcomeCases = [
    { id: "safe-step", level: 2, safeLevel: 3, maxLevel: 0, success: false, blessed: false },
    { id: "normal-success", level: 3, safeLevel: 0, maxLevel: 0, success: true, blessed: false },
    { id: "normal-fail-break", level: 3, safeLevel: 0, maxLevel: 0, success: false, blessed: false },
    { id: "blessed-fail", level: 3, safeLevel: 0, maxLevel: 0, success: false, blessed: true },
    { id: "max-boundary", level: 20, safeLevel: 0, maxLevel: 20, success: true, blessed: false },
    { id: "just-below-max", level: 19, safeLevel: 0, maxLevel: 20, success: false, blessed: false },
    { id: "zero-max-unlimited", level: 32766, safeLevel: 0, maxLevel: 0, success: true, blessed: false },
    { id: "max-above-hard-limit", level: 0, safeLevel: 0, maxLevel: 40000, success: true, blessed: false },
    { id: "safe-level-overrides-success-flag", level: 2, safeLevel: 3, maxLevel: 0, success: false, blessed: false },
  ];
  for (const c of outcomeCases) vectors.push(vec("enchant.outcome_and_break", "outcome-" + c.id, c, refApplyEnchant(c), "integer+boolean", outcomeCitations, "reference_formula"));
  const crystalBases = [0, 1, 50, 100, 310];
  for (const grade of ["D", "C", "B", "A", "S", "NONE"]) {
    for (const isWeapon of [true, false]) {
      for (const level of [0, 1, 2, 3, 4, 5, 10]) {
        if (![0, 100].includes(crystalBases[0]) && false) continue;
      }
    }
  }
  const crystalCases = [];
  for (const grade of ["D", "C", "B", "A", "S", "NONE"]) {
    for (const isWeapon of [true, false]) {
      for (const level of [0, 1, 3, 4, 5, 10]) crystalCases.push({ base: 100, grade, isWeapon, level });
    }
  }
  crystalCases.push(
    { base: 0, grade: "D", isWeapon: true, level: 4 },
    { base: 0, grade: "S", isWeapon: false, level: 0 },
    { base: 50, grade: "A", isWeapon: false, level: 4 },
    { base: 400, grade: "A", isWeapon: false, slot: 15, level: 3 },
    { base: 400, grade: "A", isWeapon: false, slot: 15, level: 4 },
    { base: 400, grade: "A", isWeapon: false, slot: 15, level: 5 },
    { base: 400, grade: "A", isWeapon: false, slot: 15, level: 6 },
  );
  for (const c of crystalCases) {
    const key = "crystal-" + c.base + "-" + c.grade + "-" + (c.isWeapon ? "weapon" : (c.slot === 15 ? "armor-full" : "armor")) + "-" + c.level;
    vectors.push(vec("enchant.crystal_yield", key, c, { crystals: refCrystalCount(c.base, c.grade, c.isWeapon, c.level), breakYield: refBreakCrystalYield(c.base, c.grade, c.isWeapon, c.level, c.slot === 15) }, "integer", crystalCitations, "reference_formula"));
  }
  const gradeMap = [ { grade: "D", crystalId: 1458 }, { grade: "C", crystalId: 1459 }, { grade: "B", crystalId: 1460 }, { grade: "A", crystalId: 1461 }, { grade: "S", crystalId: 1462 }, { grade: "NONE", crystalId: null } ];
  for (const c of gradeMap) vectors.push(vec("enchant.crystal_yield", "crystal-id-" + c.grade, { grade: c.grade }, { crystalId: c.crystalId }, "integer", crystalCitations, "reference_formula"));
  const breakCases = [
    { base: 100, grade: "D", isWeapon: true, level: 3 },
    { base: 100, grade: "B", isWeapon: true, level: 4 },
    { base: 50, grade: "A", isWeapon: false, level: 4 },
    { base: 0, grade: "D", isWeapon: true, level: 0 },
    { base: 400, grade: "A", isWeapon: false, slot: 15, level: 4 },
    { base: 400, grade: "A", isWeapon: false, slot: 15, level: 5 },
  ];
  for (const c of breakCases) {
    const key = "break-" + c.base + "-" + c.grade + "-" + (c.slot === 15 ? "full-" : "") + c.level;
    vectors.push(vec("enchant.crystal_yield", key, c, { breakYield: refBreakCrystalYield(c.base, c.grade, c.isWeapon, c.level, c.slot === 15) }, "integer", crystalCitations, "reference_formula"));
  }
  addFile("enchant-rules.json", makeFile(["enchant.valid_target", "enchant.chance_and_safe", "enchant.outcome_and_break", "enchant.crystal_yield"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula_checked_against_js", "data_catalog"], citationIds: [] }, vectors));
}

function buildStore() {
  const limitCitations = ["l2solo-js-private-store-limits", "l2solo-js-private-store", "l2solo-js-response-index", "l2hub-c4-skill-1370-expand-trade"];
  const settlementCitations = ["l2solo-js-private-store", "l2solo-js-bot-trade-service", "l2solo-js-economy-native", "l2solo-js-castle-finance"];
  const vectors = [];
  for (const race of [0, 1, 2, 3, 4, 5]) {
    for (const level of [-1, 0, 1, 4, 8, 9, 8.5, "4", null]) {
      for (const type of [1, 3]) {
        const expected = { limit: refStoreLimit(race, level, type) };
        vectors.push(vec("store.limits_and_restrictions", "limit-race" + race + "-level" + JSON.stringify(level) + "-type" + type, { race, level, type }, expected, "integer", limitCitations, "reference_formula_checked_against_js"));
      }
    }
  }
  vectors.push(vec("store.limits_and_restrictions", "max-limits", {}, { maxSell: refStoreLimit(4, 8, 1), maxBuy: refStoreLimit(4, 8, 3), expandTradeSkillId: 1370 }, "integer+data", limitCitations, "reference_formula_checked_against_js"));
  for (const length of [0, 1, 52, 53]) vectors.push(vec("store.limits_and_restrictions", "title-" + length, { length }, { valid: length <= 52 }, "boolean", limitCitations, "reference_formula"));
  for (const c of [{ limit: 12, count: 0 }, { limit: 12, count: 1 }, { limit: 12, count: 12 }, { limit: 12, count: 13 }, { limit: 13, count: 13 }]) {
    vectors.push(vec("store.limits_and_restrictions", "rows-" + c.limit + "-" + c.count, c, { allowed: c.count >= 1 && c.count <= c.limit }, "integer", limitCitations, "reference_formula"));
  }
  const rowCases = [
    { id: "sell-normal-potion", kind: "sell", selfId: 1060, kindName: "Other.Potion", class2: 5, equipped: false, petLocked: false, count: 5, owned: 10, price: 50, objectId: 10 },
    { id: "sell-adena", kind: "sell", selfId: 57, kindName: "Other.None", class2: 4, equipped: false, petLocked: false, count: 1, owned: 10, price: 1, objectId: 10 },
    { id: "sell-quest", kind: "sell", selfId: 1000, kindName: "Other.Quest", class2: 3, equipped: false, petLocked: false, count: 1, owned: 1, price: 1, objectId: 10 },
    { id: "sell-pet-collar", kind: "sell", selfId: 2375, kindName: "Other.PetCollar", class2: 5, equipped: false, petLocked: false, count: 1, owned: 1, price: 1, objectId: 10 },
    { id: "sell-pet-locked", kind: "sell", selfId: 2375, kindName: "Other.PetCollar", class2: 5, equipped: false, petLocked: true, count: 1, owned: 1, price: 1, objectId: 10 },
    { id: "sell-equipped", kind: "sell", selfId: 51, kindName: "Weapon.Sword", class2: 0, equipped: true, petLocked: false, count: 1, owned: 1, price: 100, objectId: 10 },
    { id: "sell-seal", kind: "sell", selfId: 3870, kindName: "Other.Quest", class2: 3, equipped: false, petLocked: false, count: 1, owned: 1, price: 1, objectId: 10 },
    { id: "sell-regalia", kind: "sell", selfId: 6834, kindName: "Armor.Wear", class2: 1, equipped: false, petLocked: false, count: 1, owned: 1, price: 1, objectId: 10 },
    { id: "sell-over-owned", kind: "sell", selfId: 1060, kindName: "Other.Potion", class2: 5, equipped: false, petLocked: false, count: 11, owned: 10, price: 50, objectId: 10 },
    { id: "sell-negative-price", kind: "sell", selfId: 1060, kindName: "Other.Potion", class2: 5, equipped: false, petLocked: false, count: 1, owned: 1, price: -1, objectId: 10 },
    { id: "sell-zero-price", kind: "sell", selfId: 1060, kindName: "Other.Potion", class2: 5, equipped: false, petLocked: false, count: 1, owned: 1, price: 0, objectId: 10 },
    { id: "sell-duplicate-object", kind: "sell", selfId: 1060, kindName: "Other.Potion", class2: 5, equipped: false, petLocked: false, count: 1, owned: 1, price: 1, objectId: 10, duplicateObjectId: true },
    { id: "buy-normal", kind: "buy", selfId: 1060, kindName: "Other.Potion", class2: 5, count: 5, price: 50, enchant: 0 },
    { id: "buy-adena", kind: "buy", selfId: 57, kindName: "Other.None", class2: 4, count: 1, price: 1, enchant: 0 },
    { id: "buy-quest", kind: "buy", selfId: 1000, kindName: "Other.Quest", class2: 3, count: 1, price: 1, enchant: 0 },
    { id: "buy-zero-price", kind: "buy", selfId: 1060, kindName: "Other.Potion", class2: 5, count: 1, price: 0, enchant: 0 },
    { id: "buy-bad-enchant", kind: "buy", selfId: 1060, kindName: "Other.Potion", class2: 5, count: 1, price: 1, enchant: 40000 },
    { id: "buy-duplicate-self", kind: "buy", selfId: 1060, kindName: "Other.Potion", class2: 5, count: 1, price: 1, enchant: 0, duplicateSelfId: true },
  ];
  for (const c of rowCases) {
    const input = { selfId: c.selfId, kind: c.kindName, class2: c.class2, equipped: c.equipped, petLocked: c.petLocked, count: c.count, owned: c.owned, price: c.price, objectId: c.objectId, enchant: c.enchant, duplicateObjectId: c.duplicateObjectId, duplicateSelfId: c.duplicateSelfId };
    const expected = c.kind === "sell" ? refStoreSellRowAllowed(input) : refStoreBuyRowAllowed(input);
    vectors.push(vec("store.limits_and_restrictions", c.id, c, expected, "boolean+integer", limitCitations, "reference_formula"));
  }
  const settlementCases = [
    { id: "single-line", buyerAdena: 1000, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 1000 }], sellerItems: [{ selfId: 1060, amount: 10 }], lines: [{ objectId: 10, selfId: 1060, amount: 2, price: 100 }] },
    { id: "multi-line", buyerAdena: 5000, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 5000 }], sellerItems: [{ selfId: 1060, amount: 10 }, { selfId: 1463, amount: 500 }], lines: [{ objectId: 10, selfId: 1060, amount: 2, price: 100 }, { objectId: 11, selfId: 1463, amount: 100, price: 10 }] },
    { id: "zero-price-allowed", buyerAdena: 10, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 10 }], sellerItems: [{ selfId: 1060, amount: 10 }], lines: [{ objectId: 10, selfId: 1060, amount: 1, price: 0 }] },
    { id: "buyer-underfunded", buyerAdena: 99, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 99 }], sellerItems: [{ selfId: 1060, amount: 10 }], lines: [{ objectId: 10, selfId: 1060, amount: 1, price: 100 }] },
    { id: "seller-cap", buyerAdena: 100, sellerAdena: MAX_ADENA, buyerItems: [{ selfId: 57, amount: 100 }], sellerItems: [{ selfId: 1060, amount: 10 }], lines: [{ objectId: 10, selfId: 1060, amount: 1, price: 1 }] },
    { id: "stock-short", buyerAdena: 1000, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 1000 }], sellerItems: [{ selfId: 1060, amount: 1 }], lines: [{ objectId: 10, selfId: 1060, amount: 2, price: 100 }] },
    { id: "duplicate-object-id", buyerAdena: 1000, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 1000 }], sellerItems: [{ selfId: 1060, amount: 10 }], lines: [{ objectId: 10, selfId: 1060, amount: 1, price: 100 }, { objectId: 10, selfId: 1060, amount: 1, price: 100 }] },
    { id: "enchant-keyed-stock", buyerAdena: 1000, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 1000 }], sellerItems: [{ selfId: 51, amount: 1, enchant: 3 }], lines: [{ objectId: 10, selfId: 51, amount: 1, price: 500, enchant: 3 }] },
    { id: "stack-overflow-buyer", buyerAdena: 1000, sellerAdena: 100, buyerItems: [{ selfId: 57, amount: 1000 }, { selfId: 1060, amount: MAX_STACK }], sellerItems: [{ selfId: 1060, amount: 1 }], lines: [{ objectId: 10, selfId: 1060, amount: 1, price: 1 }] },
  ];
  for (const c of settlementCases) vectors.push(vec("store.settlement_conservation", "settlement-" + c.id, c, refStoreSettlement(c), "integer+multiset", settlementCitations, "reference_formula"));
  addFile("store.json", makeFile(["store.limits_and_restrictions", "store.settlement_conservation"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula_checked_against_js"], citationIds: [] }, vectors));
}

function buildDropInstances() {
  const citations = ["l2solo-js-npc-rewards", "l2solo-js-speck-math", "l2solo-js-spoil-sweep", "l2solo-js-npc-died", "l2solo-rust-cold-world-core-rewards"];
  const vectors = [];
  for (const c of [{ stackable: true, amount: 1 }, { stackable: true, amount: 50 }, { stackable: true, amount: 1000 }, { stackable: false, amount: 1 }, { stackable: false, amount: 3 }]) {
    vectors.push(vec("drop.ground_scatter_and_instances", "instances-" + c.stackable + "-" + c.amount, c, { instances: c.stackable ? 1 : c.amount, instanceAmount: c.stackable ? c.amount : 1 }, "integer", citations, "reference_formula"));
  }
  const scatterCases = [
    { id: "native-r0-a0", x: 1000, y: -2000, roll1: 0, roll2: 0, order: "native-angle-radius" },
    { id: "native-r0.999-a0.25", x: 1000, y: -2000, roll1: 0.25, roll2: 0.999, order: "native-angle-radius" },
    { id: "native-r0.5-a0.5", x: 0, y: 0, roll1: 0.5, roll2: 0.5, order: "native-angle-radius" },
    { id: "js-r0.999-a0", x: 1000, y: -2000, roll1: 0.999, roll2: 0, order: "js-radius-angle" },
    { id: "js-r0.25-a0.999", x: 1000, y: -2000, roll1: 0.25, roll2: 0.999, order: "js-radius-angle" },
    { id: "js-r0-a0.5", x: 10, y: 20, roll1: 0, roll2: 0.5, order: "js-radius-angle" },
  ];
  for (const c of scatterCases) {
    const expected = refScatter(c);
    const vector = vec("drop.ground_scatter_and_instances", "scatter-" + c.id, c, expected, "f64_trig+integer_coords", citations, "reference_formula");
    if (c.id.startsWith("native")) vector.notes = "Native scatter_point draws angle first then radius; both draws are uniform so the distribution is identical to JS but deterministic seed replay differs (RNG draw-order divergence recorded).";
    if (c.id.startsWith("js")) vector.notes = "Pre-cutover SpeckMath.Circle.createPointWithin draws radius (sqrt) first then angle; vectors pin geometry bounds and integer rounding, not a seed replay.";
    vectors.push(vector);
  }
  const nativeDraw = refScatter({ x: 1000, y: -2000, roll1: 0.25, roll2: 0.999, order: "native-angle-radius" });
  const jsSwapped = refScatter({ x: 1000, y: -2000, roll1: 0.999, roll2: 0.25, order: "js-radius-angle" });
  const jsUnswapped = refScatter({ x: 1000, y: -2000, roll1: 0.25, roll2: 0.999, order: "js-radius-angle" });
  const scatterAuditVec = vec(
    "drop.ground_scatter_and_instances",
    "rng-draw-order-audit",
    { x: 1000, y: -2000, roll1: 0.25, roll2: 0.999, stackable: true, amount: 50, nonStackableAmount: 3 },
    {
      nativePoint: { x: nativeDraw.x, y: nativeDraw.y },
      jsSwappedPoint: { x: jsSwapped.x, y: jsSwapped.y },
      jsUnswappedPoint: { x: jsUnswapped.x, y: jsUnswapped.y },
      matchingDrawsIdentical: nativeDraw.x === jsSwapped.x && nativeDraw.y === jsSwapped.y,
      unswappedDrawsDiffer: nativeDraw.x !== jsUnswapped.x || nativeDraw.y !== jsUnswapped.y,
      stackableInstances: [50],
      nonStackableInstances: [1, 1, 1],
    },
    "integer+boolean",
    citations,
    "reference_formula",
  );
  scatterAuditVec.notes = "Proves native kill_rewards::scatter_point draws (angle, radius) while JS drew (radius, angle): matching draws give identical (x, y) while unswapped asymmetric draws differ; geodata straight-move drop landing is not applied on the native hot path.";
  vectors.push(scatterAuditVec);
  const rewardCases = [
    { id: "attackable-fresh-corpse", attackable: true, alreadyRolled: false },
    { id: "attackable-second-hit", attackable: true, alreadyRolled: true },
    { id: "non-attackable", attackable: false, alreadyRolled: false },
  ];
  for (const c of rewardCases) vectors.push(vec("drop.ground_scatter_and_instances", "reward-roll-" + c.id, c, { rollsRewards: c.attackable && !c.alreadyRolled }, "boolean", citations, "reference_formula"));
  addFile("drop-instances.json", makeFile(["drop.ground_scatter_and_instances"], { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "audit"], citationIds: [] }, vectors));
}

function loadPreCutover(relPath, stubs = {}, extraSource = "") {
  const src = gitShow(relPath);
  if (src === null) return null;
  const module = { exports: {} };
  const invokeStub = stubs.invoke || (() => { throw new Error("unexpected invoke in " + relPath); });
  const requireStub = stubs.require || ((p) => { throw new Error("unexpected require " + p + " in " + relPath); });
  const globals = stubs.globals || {};
  const names = Object.keys(globals);
  const fn = new Function("module", "exports", "require", "invoke", ...names, src + extraSource + "\n//# sourceURL=" + relPath);
  fn(module, module.exports, requireStub, invokeStub, ...names.map((name) => globals[name]));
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
// ---- D1+D8 coverage builders ----
function refQuestCas(input) {
  const cur = { status: input.current.status, revision: Number(input.current.revision || 0), variables: input.current.variables || {} };
  const exp = { status: input.expected.status, revision: Number(input.expected.revision || 0), variables: input.expected.variables || {} };
  const same = cur.status === exp.status && cur.revision === exp.revision && JSON.stringify(cur.variables) === JSON.stringify(exp.variables);
  if (!same) return { applied: false, state: cur };
  return { applied: true, state: { status: input.nextStatus, revision: cur.revision + 1, variables: input.nextVariables || {} } };
}
function refQuestExit(current, repeatable) {
  const base = { status: current.status, revision: Number(current.revision || 0), variables: current.variables || {} };
  return repeatable ? { applied: true, state: { ...base, status: 'created', variables: {} } } : { applied: true, state: { ...base, status: 'completed' } };
}
function refQuestItem(input) {
  if (input.kind === 'give') {
    const rows = input.stackable ? 1 : Number(input.amount);
    const perRow = input.stackable ? Number(input.amount) : 1;
    return { rows, perRowAmount: perRow, total: rows * perRow };
  }
  if (input.kind === 'take') {
    const ok = Number(input.take) <= Number(input.held);
    return { ok, remaining: ok ? Number(input.held) - Number(input.take) : null };
  }
  if (input.kind === 'trial') {
    // Pre-cutover Database.applyQuestStep: only the owning trial may take its wielded quest weapon.
    const trialWeapon = { 212: 3027, 218: 3026, 224: 3028, 229: 3029 };
    const eligible = input.equipped ? trialWeapon[Number(input.questId)] === Number(input.selfId) : true;
    return { eligible };
  }
  if (input.kind === 'capacity') return { admits: Number(input.needed) <= Number(input.freeSlots) };
  if (input.kind === 'quest-drop') return { authored: Number(input.authored), objectiveQuantity: Number(input.authored) * 1, questDropRate: 1 };
  throw new Error('unknown quest item kind ' + input.kind);
}
function refPetXpAward(input) {
  const npcId = Number(input.npcId);
  const maxExp = refPetStats(npcId, 81).exp - 1;
  const expGain = Math.max(0, Math.round(Number(input.exp) * Number(input.expRate)));
  const spGain = Math.max(0, Math.round(Number(input.sp) * Number(input.spRate)));
  const expAfter = Math.min(maxExp, Number(input.exp) + expGain);
  const spAfter = Math.min(2147483647, Number(input.sp) + spGain);
  return { expGain, spGain, expAfter, spAfter, level: refPetLevelFor(npcId, expAfter), maxExp };
}
function refPetDeath(input) {
  const npcId = Number(input.npcId);
  const level = Number(input.level);
  const peaceZone = input.peaceZone === true;
  const pvpFlag = input.pvpFlag === true;
  const safeCell = input.safeCell === true;
  const baseLoss = refPetDeathLoss(npcId, level);
  const quarterApplied = !peaceZone && pvpFlag && !safeCell;
  const loss = peaceZone ? 0 : pvpFlag ? (safeCell ? 0 : Math.floor(baseLoss / 4)) : baseLoss;
  const lostExp = Math.min(Number(input.expBefore), loss);
  const expAfter = Number(input.expBefore) - lostExp;
  const levelAfter = refPetLevelFor(npcId, expAfter);
  const recovery = Math.max(0, Math.min(100, Number(input.recovery ?? 0)));
  const restored = Math.round(lostExp * recovery / 100);
  const expAfterRevive = expAfter + restored;
  return { peaceExempt: peaceZone, quarterApplied, baseLoss, deathLoss: loss, lostExp, expAfter, levelAfter, recovery, restored, expAfterRevive, levelAfterRevive: refPetLevelFor(npcId, expAfterRevive) };
}
function refPetRewardPipeline(input) {
  const participants = input.participants || [];
  const rewardLevel = Math.max(...participants.map((l) => Math.max(1, Number(l || 1))), Math.max(1, Number(input.killerLevel || 1)));
  const gap = refMobRewards(Number(input.baseExp || 0), Number(input.baseSp || 0), rewardLevel, Number(input.npcLevel || 1));
  const oh = refResolveOverhit(input.overhit || {}, gap.exp);
  const petDamage = refPetDamagePipeline({ npcMaxHp: input.npcMaxHp, mobLevel: input.npcLevel, adjustedExp: oh.adjustedExp, baseSp: gap.sp, pets: input.pets || [] });
  const levels = participants.map(normalizedLevel);
  const expAlloc = refPartyAllocation(levels, petDamage.partyExpBase, Number(input.partyExprate ?? 1), input.rollsExp || []);
  const spAlloc = refPartyAllocation(levels, petDamage.partySpBase, Number(input.partyExprate ?? 1), input.rollsSp || []);
  const shares = expAlloc.shares.map((exp, index) => ({ index, exp, sp: spAlloc.shares[index] }));
  const expRate = Number(input.expRate ?? 1), spRate = Number(input.spRate ?? 1), expMul = Number(input.expMul ?? 1);
  const memberAwards = shares.map((share) => {
    const member = (input.members || []).find((m) => m.index === share.index) || {};
    const ownerShare = member.ownerShare || 0;
    const servitorPenalty = member.servitorPenalty || 0;
    // D-07 canonical parity: the shared EXP/EXPSP expMul applies to both EXP and
    // SP in the pet reward pipeline too (owner and pet sides), with integer
    // truncation on the fixed split (four-build casts). Frozen pre-cutover
    // JS/runtime keeps EXP-only expMul and round; that is a recorded parity
    // divergence.
    const playerExp = ownerShare > 0 || servitorPenalty > 0 ? Math.max(0, Math.trunc(share.exp * (1 - ownerShare) * (1 - servitorPenalty) * expRate * expMul)) : Math.max(0, Math.trunc(share.exp * expRate * expMul));
    const playerSp = Math.max(0, Math.trunc(share.sp * (1 - ownerShare) * spRate * expMul));
    const petExpGain = ownerShare > 0 ? Math.max(0, Math.trunc(share.exp * ownerShare * expRate * expMul)) : 0;
    const petSpGain = ownerShare > 0 ? Math.max(0, Math.trunc(share.sp * ownerShare * spRate * expMul)) : 0;
    return { index: share.index, shareExp: share.exp, shareSp: share.sp, ownerShare, servitorPenalty, playerExp, playerSp, petExpGain, petSpGain };
  });
  return { rewardLevel, gapExp: gap.exp, gapSp: gap.sp, overhit: oh, petDamage, shares, memberAwards };
}
function refNpcDeathDrop(input) {
  const rolls = input.rolls || [];
  let cursor = 0;
  const draw = () => Number(rolls[cursor++] ?? 0);
  const base = { branch: 'none', dropRollHit: false, dropped: [], rngDraws: 0, playerDropLimit: Number(input.playerDropLimit ?? 5) };
  if (input.gm === true || input.mutualClanWar === true || input.pvpZonePlayableKiller === true) return base;
  if (input.killerKind === 'none') return base;
  if (input.killerKind === 'player') return { ...base, branch: 'karma' };
  if (input.killerKind !== 'npc') return base;
  if (Number(input.level ?? 1) <= 4 || input.festival === true || input.luckyVsRaid === true) return base;
  const dropChancePct = Number(input.playerRateDrop ?? 1);
  const hit = draw() < dropChancePct / 100;
  let rngDraws = 1;
  if (!hit) return { ...base, branch: 'npc_non_karma', dropRollHit: false, rngDraws };
  const limit = Number(input.playerDropLimit ?? 5);
  const dropped = [];
  for (const candidate of input.candidates || []) {
    if (dropped.length >= limit) break;
    if (candidate.eligible === false) continue;
    const chancePct = candidate.equipped ? (candidate.isWeapon ? 5 : 25) : 70;
    const roll = draw();
    rngDraws += 1;
    if (roll < chancePct / 100) dropped.push(Number(candidate.itemId));
  }
  return { branch: 'npc_non_karma', dropRollHit: true, dropped, rngDraws, playerDropLimit: limit };
}
function buildProgressionLevelUp() {
  const citations = ['l2solo-js-level-up','l2solo-js-skillset','l2solo-data-skills-tree','l2solo-js-active-skills-data','lisvus-playablestat'];
  const vectors = [];
  const samples = [
    { classId: 0, levels: [1, 5, 10, 20, 40, 78] },
    { classId: 10, levels: [1, 10, 20, 40, 78] },
    { classId: 44, levels: [20, 40, 78] },
    { classId: 118, levels: [40, 78] },
  ];
  for (const { classId, levels } of samples) {
    const skillIds = classSampleSkillIds(classId);
    for (const level of levels) {
      const expected = { skills: refTreeSkillSelection(classId, level, skillIds), awardCount: refLevelUpAwards(classId, level).length };
      vectors.push(vec('progression.level_up_skills', 'class-' + classId + '-level-' + level, { classId, targetLevel: level, skillIds }, expected, 'integer', citations, 'reference_formula_checked_against_data'));
    }
  }
  const owned = [[3, 9], [16, 2], [56, 1]];
  vectors.push(vec('progression.level_up_skills', 'no-downgrade-owned-higher', { classId: 0, targetLevel: 10, owned, skillIds: owned.map(([id]) => id) },
    { upserts: refLevelUpUpsert(0, 10, owned).filter((u) => owned.some(([id]) => id === u.selfId)) }, 'integer', citations, 'reference_formula'));
  const jumpSkillIds = classSampleSkillIds(0).slice(0, 3);
  vectors.push(vec('progression.level_up_skills', 'multi-level-jump-final-level-once', { classId: 0, jumpFrom: 5, targetLevel: 40, skillIds: jumpSkillIds },
    { atJumpFrom: refTreeSkillSelection(0, 5, jumpSkillIds), atTarget: refTreeSkillSelection(0, 40, jumpSkillIds), totalAwardsAtTarget: refLevelUpAwards(0, 40).length, totalAwardsAtJumpFrom: refLevelUpAwards(0, 5).length }, 'integer', citations, 'reference_formula'));
  const absentSkill = [...SKILL_DEF_LEVELS.keys()].find((id) => !treeForClass(0).skills.some((s) => Number(s.selfId) === id));
  vectors.push(vec('progression.level_up_skills', 'non-tree-skill-not-awarded', { classId: 0, targetLevel: 78, skillIds: [absentSkill] },
    { skills: { [String(absentSkill)]: null }, awardCount: refLevelUpAwards(0, 78).length }, 'integer', citations, 'reference_formula'));
  vectors.push(vec('progression.level_up_skills', 'level-1-initial-awards', { classId: 0, targetLevel: 1, skillIds: classSampleSkillIds(0) },
    { skills: refTreeSkillSelection(0, 1, classSampleSkillIds(0)), awardCount: refLevelUpAwards(0, 1).length }, 'integer', citations, 'reference_formula'));
  vectors.push(vec('progression.level_up_skills', 'unknown-class-no-awards', { classId: 9999, targetLevel: 78, skillIds: [3, 16] },
    { skills: refTreeSkillSelection(9999, 78, [3, 16]), awardCount: 0 }, 'integer', citations, 'reference_formula'));
  const treeSkillIds = new Set(); let entryCount = 0;
  for (const c of SKILL_TREE) for (const s of c.skills) { treeSkillIds.add(Number(s.selfId)); entryCount += 1; }
  const missingDefs = [...treeSkillIds].filter((id) => !SKILL_DEF_LEVELS.has(id)).sort((a, b) => a - b);
  vectors.push(vec('progression.level_up_skills', 'tree-data-coverage', { source: 'data/Skills/Tree/tree.json' },
    { classes: SKILL_TREE.length, distinctSkillIds: treeSkillIds.size, entries: entryCount, missingDefinitions: missingDefs }, 'integer', citations, 'reference_data_comparison'));
  addFile('progression-level-up.json', makeFile(['progression.level_up_skills'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula', 'reference_data_comparison'], citationIds: [] }, vectors));
}
function buildExpKillEligibility() {
  const citations = ['l2solo-js-npc-died','l2solo-js-mob-experience','l2solo-js-party-math','l2solo-js-experience-reward','lisvus-attackable','lisvus-party'];
  const cases = [
    { id: 'solo-inside-3d-1499', attackable: true, killer: { level: 40, alive: true, inWorld: true, dx: 1499, dy: 0, dz: 0 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'solo-strict-boundary-1500', attackable: true, killer: { level: 40, alive: true, inWorld: true, dx: 1500, dy: 0, dz: 0 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'solo-out-of-range-1501', attackable: true, killer: { level: 40, alive: true, inWorld: true, dx: 1501, dy: 0, dz: 0 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'solo-3d-inside', attackable: true, killer: { level: 40, alive: true, inWorld: true, dx: 800, dy: 800, dz: 800 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'solo-3d-outside', attackable: true, killer: { level: 40, alive: true, inWorld: true, dx: 900, dy: 900, dz: 900 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'non-attackable-npc', attackable: false, killer: { level: 40, alive: true, inWorld: true, dx: 10, dy: 0, dz: 0 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'dead-killer', attackable: true, killer: { level: 40, alive: false, inWorld: true, dx: 10, dy: 0, dz: 0 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'killer-not-in-world', attackable: true, killer: { level: 40, alive: true, inWorld: false, dx: 10, dy: 0, dz: 0 }, baseExp: 1000, baseSp: 100, npcLevel: 40 },
    { id: 'party-filter-mixed-3d', attackable: true, killer: { level: 30, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }, baseExp: 2000, baseSp: 200, npcLevel: 30,
      party: [ { level: 40, alive: true, inWorld: true, dx: 1499, dy: 0, dz: 0 }, { level: 35, alive: true, inWorld: true, dx: 1500, dy: 0, dz: 0 }, { level: 20, alive: false, inWorld: true, dx: 10, dy: 0, dz: 0 }, { level: 25, alive: true, inWorld: false, dx: 10, dy: 0, dz: 0 }, { level: 28, alive: true, inWorld: true, dx: 1490, dy: 0, dz: 170 } ] },
    { id: 'party-reward-level-killer-highest', attackable: true, killer: { level: 50, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }, baseExp: 3000, baseSp: 300, npcLevel: 45,
      party: [ { level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }, { level: 45, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 } ] },
    { id: 'party-dead-killer-nothing', attackable: true, killer: { level: 50, alive: false, inWorld: true, dx: 100, dy: 0, dz: 0 }, baseExp: 3000, baseSp: 300, npcLevel: 45,
      party: [ { level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 } ] },
    { id: 'owner-resolved-killer-level', attackable: true, killer: { level: 42, alive: true, inWorld: true, dx: 50, dy: 0, dz: 0 }, baseExp: 1500, baseSp: 150, npcLevel: 42, party: [], note: 'killer input is the owner after runtime resolution (kill_rewards::resolve_player_killer); resolution itself is runtime-tested, not vector-pinned; rewardLevel is pool metadata only (v2.1 gap is per member post-share)' },
  ];
  const vectors = cases.map((c) => vec('exp.kill_reward_eligibility', c.id, c, refKillEligibility(c), 'integer+f64', citations, 'reference_formula'));
  addFile('exp-kill-eligibility.json', makeFile(['exp.kill_reward_eligibility'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula'], citationIds: [] }, vectors));
}
function buildExpMulApplication() {
  const citations = ['l2solo-js-experience-reward','l2solo-js-quest-step','l2solo-js-effect-stats','lisvus-attackable'];
  const vectors = [];
  const pushKill = (id, i) => {
    const sp = refKillSpCanonical(i.shareSp, i.spRate, i.expMul);
    const spWithAlt = refKillSpCanonical(i.shareSp, i.spRate, i.expMulAlt);
    const expected = {
      exp: refKillExp(i.shareExp, i.expRate, i.expMul), sp,
      expWithAlt: refKillExp(i.shareExp, i.expRate, i.expMulAlt), spWithAlt,
      spUnaffectedByExpMul: sp === spWithAlt,
    };
    vectors.push(vec('exp.exp_mul_application', id, { mode: 'kill', ...i }, expected, 'f64+integer', citations, 'reference_formula'));
  };
  const pushQuest = (id, i) => {
    const sp = refQuestSpCanonical(i.stepSp, i.questSpRate, i.expMul);
    const spWithAlt = refQuestSpCanonical(i.stepSp, i.questSpRate, i.expMulAlt);
    const expected = {
      exp: refQuestExp(i.stepExp, i.questExpRate, i.expMul), sp,
      expWithAlt: refQuestExp(i.stepExp, i.questExpRate, i.expMulAlt), spWithAlt,
      spUnaffectedByExpMul: sp === spWithAlt,
    };
    vectors.push(vec('exp.exp_mul_application', id, { mode: 'quest', ...i }, expected, 'f64+integer', citations, 'reference_formula'));
  };
  pushKill('kill-expmul-1', { shareExp: 100, shareSp: 64, expRate: 1, spRate: 1, expMul: 1, expMulAlt: 0.22 });
  pushKill('kill-expertise-022', { shareExp: 100, shareSp: 64, expRate: 1, spRate: 1, expMul: 0.22, expMulAlt: 1 });
  pushKill('kill-half-tie-01', { shareExp: 5, shareSp: 5, expRate: 1, spRate: 1, expMul: 0.1, expMulAlt: 1 });
  pushKill('kill-rate-order', { shareExp: 11, shareSp: 10, expRate: 0.5, spRate: 0.5, expMul: 0.5, expMulAlt: 1 });
  pushKill('kill-zero-expmul', { shareExp: 100, shareSp: 64, expRate: 1, spRate: 1, expMul: 0, expMulAlt: 1 });
  pushKill('kill-zero-rates', { shareExp: 100, shareSp: 64, expRate: 0, spRate: 0, expMul: 1, expMulAlt: 0.22 });
  pushKill('kill-fractional', { shareExp: 33, shareSp: 27, expRate: 1.5, spRate: 2, expMul: 0.22, expMulAlt: 1 });
  pushKill('kill-sp-rate-different', { shareExp: 100, shareSp: 64, expRate: 3, spRate: 5, expMul: 0.22, expMulAlt: 1 });
  pushQuest('quest-expertise-022', { stepExp: 1000, stepSp: 500, questExpRate: 3, questSpRate: 3, expMul: 0.22, expMulAlt: 1 });
  pushQuest('quest-zero-expmul', { stepExp: 1000, stepSp: 500, questExpRate: 3, questSpRate: 3, expMul: 0, expMulAlt: 1 });
  pushQuest('quest-half-tie', { stepExp: 5, stepSp: 5, questExpRate: 0.1, questSpRate: 0.1, expMul: 1, expMulAlt: 0.22 });
  pushQuest('quest-fractional-mul', { stepExp: 33, stepSp: 27, questExpRate: 1.5, questSpRate: 2, expMul: 1.5, expMulAlt: 1 });
  const petSplit = (i) => {
    const exp = Number(i.exp), sp = Number(i.sp), ownerShare = Number(i.ownerShare);
    const expRate = Number(i.expRate), spRate = Number(i.spRate);
    const one = (mul) => ({
      petOwnerExp: Math.max(0, Math.trunc(exp * ownerShare * expRate * mul)),
      petOwnerSp: Math.max(0, Math.trunc(sp * ownerShare * spRate * mul)),
      petShareExp: Math.max(0, Math.trunc(exp * (1 - ownerShare) * expRate * mul)),
      petShareSp: Math.max(0, Math.trunc(sp * (1 - ownerShare) * spRate * mul)),
    });
    const a = one(i.expMul), b = one(i.expMulAlt);
    return {
      ownerExp: a.petOwnerExp, ownerSp: a.petOwnerSp, petExp: a.petShareExp, petSp: a.petShareSp,
      ownerExpWithAlt: b.petOwnerExp, ownerSpWithAlt: b.petOwnerSp, petExpWithAlt: b.petShareExp, petSpWithAlt: b.petShareSp,
      spUnaffectedByExpMul: false,
    };
  };
  const pushPet = (id, i) => vectors.push(vec('exp.exp_mul_application', id, { mode: 'pet-split', ...i }, petSplit(i), 'f64+integer', citations, 'reference_formula'));
  pushPet('pet-split-expmul-0022', { exp: 1000, sp: 100, ownerShare: 0.7, expRate: 1, spRate: 1, expMul: 0.22, expMulAlt: 1 });
  pushPet('pet-split-rates-022', { exp: 1000, sp: 100, ownerShare: 0.9, expRate: 2, spRate: 3, expMul: 0.22, expMulAlt: 1 });
  pushPet('pet-split-half-tie', { exp: 5, sp: 5, ownerShare: 0.5, expRate: 1, spRate: 1, expMul: 0.1, expMulAlt: 1 });
  addFile('exp-mul-application.json', makeFile(['exp.exp_mul_application'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula'], citationIds: [] }, vectors));
}
function buildSpGiveSp() {
  const citations = ['l2solo-js-c4-skill-effects','l2solo-js-active-skills-data','l2solo-js-skill-exec','l2solo-js-backpack'];
  const vectors = [];
  const row = skillRow(2167);
  vectors.push(vec('sp.give_sp_skill', 'data-skill-2167-powers', { skillId: 2167 },
    { name: row.template.name, levels: row.levels.map((lv) => ({ level: lv.level, power: lv.power })), powers: row.levels.map((lv) => lv.power) }, 'integer', citations, 'reference_data_comparison'));
  const cases = [
    { id: 'level1-sp0', sp: 0, skillLevel: 1, power: 500 },
    { id: 'level2-sp12345', sp: 12345, skillLevel: 2, power: 5000 },
    { id: 'level3-sp100000', sp: 100000, skillLevel: 3, power: 100000 },
    { id: 'level3-sp-near-i32-max', sp: 2147483647, skillLevel: 3, power: 100000 },
    { id: 'fractional-power-rounds-up', sp: 10, power: 12.5 },
    { id: 'missing-power-zero', sp: 10, power: null },
    { id: 'non-numeric-power-zero', sp: 10, power: 'abc' },
    { id: 'negative-power-subtracts', sp: 100, power: -5 },
  ];
  for (const c of cases) {
    const power = c.power;
    vectors.push(vec('sp.give_sp_skill', c.id, { sp: c.sp, skillLevel: c.skillLevel ?? null, power },
      refGiveSp(c.sp, power), 'integer', citations, 'reference_formula'));
  }
  addFile('sp-give-sp.json', makeFile(['sp.give_sp_skill'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula', 'reference_data_comparison'], citationIds: [] }, vectors));
}
function buildPartyScope() {
  const citations = ['l2solo-js-npc-died','l2solo-js-party-math','lisvus-attackable','lisvus-party'];
  const cases = [
    { id: 'party-only-2', partyLevels: [20, 20], channelExtraLevels: [], exp: 1000, sp: 100, commandChannel: false },
    { id: 'party-2-with-channel-4-ignored', partyLevels: [20, 20], channelExtraLevels: [60, 60, 60, 60], exp: 1000, sp: 100, commandChannel: true },
    { id: 'low-level-bonus-exclusion-with-channel-levels', partyLevels: [40, 10, 10], channelExtraLevels: [40, 40], exp: 900, sp: 90, partyExprate: 2, rollsExp: [0, 1], rollsSp: [2, 0], commandChannel: true },
    { id: 'nine-member-party', partyLevels: [20, 20, 20, 20, 20, 20, 20, 20, 20], channelExtraLevels: [], exp: 9000, sp: 900, commandChannel: false },
    { id: 'ten-member-fallback-bonus-one', partyLevels: [20, 20, 20, 20, 20, 20, 20, 20, 20, 20], channelExtraLevels: [], exp: 9000, sp: 900, partyExprate: 2, commandChannel: false, note: 'eligible count > 9 falls back to bonus exactly 1.0 without partyexprate; the 10th entry is not a command-channel share' },
    { id: 'raid-boss-uses-party-pipeline', partyLevels: [30, 30, 30, 30], channelExtraLevels: [], exp: 4000, sp: 400, commandChannel: false, npcKind: 'raid_boss' },
    { id: 'partial-damage-pool', partyLevels: [20, 20], channelExtraLevels: [], exp: 1000, sp: 100, partyDamage: 3, totalDamage: 4, commandChannel: false },
    { id: 'low-level-pair-remainder', partyLevels: [40, 20], channelExtraLevels: [], exp: 101, sp: 10, rollsExp: [1], rollsSp: [0], commandChannel: false },
  ];
  const vectors = cases.map((c) => vec('party.group_scope', c.id, c, { ...refPartyScope(c), npcKind: c.npcKind || 'ordinary', commandChannel: c.commandChannel === true, raidBossUsesPartyBonus: true },
    'integer+f64', citations, 'reference_formula'));
  addFile('party-scope.json', makeFile(['party.group_scope'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula'], citationIds: [] }, vectors));
}

function buildNpcDeathDrop() {
  const citations = ['lisvus-pc-death','lisvus-rates-properties','lisvus-pvp-properties','l2solo-js-pk-drop-policy','l2solo-js-die'];
  const vectors = [];
  vectors.push(vec('death.npc_kill_item_drop', 'lisvus-config-defaults', { source: 'Lisvus Rates.properties' },
    { playerRateDropPct: 1, playerRateDropItemPct: 70, playerRateDropEquipPct: 25, playerRateDropEquipWeaponPct: 5, playerDropLimit: 5, minLevelExclusive: 4 },
    'integer', citations, 'lisvus_reference_transcribed'));
  const guardCases = [
    { id: 'npc-killer-normal', killerKind: 'npc', level: 20, rolls: [0.005] },
    { id: 'npc-killer-level-4-exempt', killerKind: 'npc', level: 4 },
    { id: 'npc-killer-level-5-eligible', killerKind: 'npc', level: 5, rolls: [0.005] },
    { id: 'npc-killer-mutual-war-exempt', killerKind: 'npc', level: 20, mutualClanWar: true },
    { id: 'npc-killer-festival-exempt', killerKind: 'npc', level: 20, festival: true },
    { id: 'npc-killer-lucky-raid-exempt', killerKind: 'npc', level: 20, luckyVsRaid: true },
    { id: 'npc-killer-gm-exempt', killerKind: 'npc', level: 20, gm: true },
    { id: 'npc-killer-pvp-zone-playable-exempt', killerKind: 'npc', level: 20, pvpZonePlayableKiller: true },
    { id: 'player-killer-karma-branch', killerKind: 'player', level: 20 },
    { id: 'no-killer-none', killerKind: 'none', level: 20 },
  ];
  for (const c of guardCases) {
    const out = refNpcDeathDrop(c);
    vectors.push(vec('death.npc_kill_item_drop', c.id, c, { branch: out.branch, dropRollHit: out.dropRollHit, dropped: out.dropped, rngDraws: out.rngDraws, playerDropLimit: out.playerDropLimit },
      'boolean+integer', citations, 'lisvus_reference_transcribed'));
  }
  const planCases = [
    { id: 'drop-roll-miss', killerKind: 'npc', level: 20, rolls: [0.7], candidates: [{ itemId: 100, eligible: true }] },
    { id: 'drop-roll-hit-one-unequipped', killerKind: 'npc', level: 20, rolls: [0.005, 0.1], candidates: [{ itemId: 100, eligible: true, equipped: false }] },
    { id: 'unequipped-item-roll-miss-at-70', killerKind: 'npc', level: 20, rolls: [0.005, 0.7], candidates: [{ itemId: 100, eligible: true, equipped: false }] },
    { id: 'equipped-armor-25', killerKind: 'npc', level: 20, rolls: [0.005, 0.2], candidates: [{ itemId: 101, eligible: true, equipped: true, isWeapon: false }] },
    { id: 'equipped-weapon-5', killerKind: 'npc', level: 20, rolls: [0.005, 0.04], candidates: [{ itemId: 102, eligible: true, equipped: true, isWeapon: true }] },
    { id: 'equipped-weapon-5-miss', killerKind: 'npc', level: 20, rolls: [0.005, 0.05], candidates: [{ itemId: 102, eligible: true, equipped: true, isWeapon: true }] },
    { id: 'limit-5-stops-rolling', killerKind: 'npc', level: 20, rolls: [0.005, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1], candidates: [{ itemId: 201, eligible: true }, { itemId: 202, eligible: true }, { itemId: 203, eligible: true }, { itemId: 204, eligible: true }, { itemId: 205, eligible: true }, { itemId: 206, eligible: true }, { itemId: 207, eligible: true }] },
    { id: 'ineligible-items-skip-roll', killerKind: 'npc', level: 20, rolls: [0.005, 0.1], candidates: [{ itemId: 57, eligible: false }, { itemId: 100, eligible: true }] },
  ];
  for (const c of planCases) {
    const out = refNpcDeathDrop(c);
    vectors.push(vec('death.npc_kill_item_drop', c.id, c, { branch: out.branch, dropRollHit: out.dropRollHit, dropped: out.dropped, rngDraws: out.rngDraws, playerDropLimit: out.playerDropLimit },
      'boolean+integer', citations, 'lisvus_reference_transcribed'));
  }
  addFile('npc-death-drop.json', makeFile(['death.npc_kill_item_drop'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['lisvus_reference_transcribed'], citationIds: [] }, vectors));
}
function buildQuestState() {
  const citations = ['l2solo-js-quest-state','l2solo-js-quest-step','l2solo-js-quest-service','l2solo-js-database','l2solo-rust-quest-declarative'];
  const vectors = [];
  const casCases = [
    { id: 'cas-start-match', current: { status: 'created', revision: 0, variables: {} }, expected: { status: 'created', revision: 0, variables: {} }, nextStatus: 'started', nextVariables: { cond: '1', revision: '1' } },
    { id: 'cas-revision-bumps-3-to-4', current: { status: 'started', revision: 3, variables: { cond: '1', revision: '3' } }, expected: { status: 'started', revision: 3, variables: { cond: '1', revision: '3' } }, nextStatus: 'started', nextVariables: { cond: '2', revision: '4' } },
    { id: 'cas-state-mismatch-no-write', current: { status: 'started', revision: 1, variables: { cond: '1', revision: '1' } }, expected: { status: 'created', revision: 0, variables: {} }, nextStatus: 'started', nextVariables: { cond: '2', revision: '2' } },
    { id: 'cas-variables-mismatch-no-write', current: { status: 'started', revision: 2, variables: { cond: '2', revision: '2' } }, expected: { status: 'started', revision: 2, variables: { cond: '1', revision: '2' } }, nextStatus: 'completed', nextVariables: { cond: '3', revision: '3' } },
    { id: 'cas-revision-mismatch-no-write', current: { status: 'started', revision: 2, variables: { cond: '1', revision: '2' } }, expected: { status: 'started', revision: 1, variables: { cond: '1', revision: '1' } }, nextStatus: 'started', nextVariables: { cond: '2', revision: '2' } },
    { id: 'cas-complete-match', current: { status: 'started', revision: 4, variables: { cond: '5', revision: '4' } }, expected: { status: 'started', revision: 4, variables: { cond: '5', revision: '4' } }, nextStatus: 'completed', nextVariables: { cond: '6', revision: '5' } },
  ];
  for (const c of casCases) vectors.push(vec('quest.state_machine', c.id, { kind: 'cas', ...c }, refQuestCas(c), 'boolean+integer', citations, 'reference_formula'));
  const exitCases = [
    { id: 'exit-repeatable-resets', current: { status: 'started', revision: 2, variables: { cond: '3', revision: '2' } }, repeatable: true },
    { id: 'exit-nonrepeatable-completes', current: { status: 'started', revision: 2, variables: { cond: '5', revision: '2' } }, repeatable: false },
    { id: 'exit-nonrepeatable-keeps-receipt', current: { status: 'started', revision: 0, variables: { newbieShotsReceived: '1', cond: '2' } }, repeatable: false },
  ];
  for (const c of exitCases) vectors.push(vec('quest.state_machine', c.id, { kind: 'exit', ...c }, refQuestExit(c.current, c.repeatable), 'boolean', citations, 'pre_cutover_js_transcribed'));
  vectors.push(vec('quest.state_machine', 'abort-resets-state-keeps-receipt', { kind: 'cas', current: { status: 'started', revision: 2, variables: { cond: '4', newbieShotsReceived: '1', revision: '2' } }, expected: { status: 'started', revision: 2, variables: { cond: '4', newbieShotsReceived: '1', revision: '2' } }, nextStatus: 'created', nextVariables: { newbieShotsReceived: '1', revision: '3' } },
    refQuestCas({ current: { status: 'started', revision: 2, variables: { cond: '4', newbieShotsReceived: '1', revision: '2' } }, expected: { status: 'started', revision: 2, variables: { cond: '4', newbieShotsReceived: '1', revision: '2' } }, nextStatus: 'created', nextVariables: { newbieShotsReceived: '1', revision: '3' } }), 'boolean', citations, 'pre_cutover_js_transcribed'));
  vectors.push(vec('quest.state_machine', 'completed-cannot-restart', { kind: 'completed', status: 'completed' }, { canStart: false }, 'boolean', citations, 'reference_formula'));
  vectors.push(vec('quest.state_machine', 'started-can-continue', { kind: 'completed', status: 'started' }, { canStart: true }, 'boolean', citations, 'reference_formula'));
  vectors.push(vec('quest.state_machine', 'stale-character-save-dropped', { kind: 'stale', loadedActorId: 1, sessionActorId: 2, questId: 258, state: 'started', variables: { cond: '1' } }, { saved: false }, 'boolean', citations, 'pre_cutover_js_transcribed'));
  vectors.push(vec('quest.state_machine', 'same-character-save-written', { kind: 'stale', loadedActorId: 1, sessionActorId: 1, questId: 258, state: 'started', variables: { cond: '1' } }, { saved: true }, 'boolean', citations, 'pre_cutover_js_transcribed'));
  const itemCases = [
    { kind: 'give', stackable: true, amount: 5 },
    { kind: 'give', stackable: false, amount: 5 },
    { kind: 'give', stackable: true, amount: 1 },
    { kind: 'take', held: 10, take: 4 },
    { kind: 'take', held: 4, take: 4 },
    { kind: 'take', held: 3, take: 4 },
    { kind: 'trial', equipped: false, selfId: 10, questId: 212 },
    { kind: 'trial', equipped: true, selfId: 10, questId: 212 },
    { kind: 'trial', equipped: true, selfId: 3027, questId: 212 },
    { kind: 'trial', equipped: true, selfId: 3026, questId: 218 },
    { kind: 'trial', equipped: true, selfId: 3027, questId: 218 },
    { kind: 'trial', equipped: true, selfId: 3026, questId: 212 },
    { kind: 'trial', equipped: false, selfId: 3027, questId: 212 },
    { kind: 'capacity', freeSlots: 2, needed: 3 },
    { kind: 'capacity', freeSlots: 3, needed: 3 },
    { kind: 'quest-drop', authored: 7 },
  ];
  for (const c of itemCases) {
    const id = 'item-' + c.kind + '-' + JSON.stringify(c).replace(/[^a-zA-Z0-9]+/g, '-');
    vectors.push(vec('quest.item_rewards', id, c, refQuestItem(c), 'integer+boolean', citations, 'reference_formula'));
  }
  addFile('quest-state.json', makeFile(['quest.state_machine', 'quest.item_rewards'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed'], citationIds: [] }, vectors));
}
function buildQuestKillCredit() {
  const citations = ['l2solo-js-npc-died','l2solo-js-quest-service','l2solo-js-quest-step','l2solo-js-declarative-quest','lisvus-attackable','lisvus-party'];
  const vectors = [];
  const recipientCases = [
    { id: 'ordinary-kill-credits-killer', ownerId: 0, participants: [], killer: { id: 11, dead: false, leaving: false }, npcZ: 0 },
    { id: 'quest-spawn-owner-participant', ownerId: 11, participants: [{ id: 11, z: 100, leaving: false }], killer: { id: 22, dead: false, leaving: false }, npcZ: 0 },
    { id: 'quest-spawn-owner-above-height', ownerId: 11, participants: [{ id: 11, z: 401, leaving: false }], killer: { id: 22, dead: false, leaving: false }, npcZ: 0 },
    { id: 'quest-spawn-owner-at-height', ownerId: 11, participants: [{ id: 11, z: -400, leaving: false }], killer: { id: 22, dead: false, leaving: false }, npcZ: 0 },
    { id: 'quest-spawn-killer-is-owner', ownerId: 11, participants: [], killer: { id: 11, dead: false, leaving: false }, npcZ: 0 },
    { id: 'quest-spawn-killer-owner-dead-null', ownerId: 11, participants: [], killer: { id: 11, dead: true, leaving: false }, npcZ: 0 },
    { id: 'quest-spawn-owner-absent-and-killer-not-owner', ownerId: 11, participants: [], killer: { id: 22, dead: false, leaving: false }, npcZ: 0 },
  ];
  for (const c of recipientCases) vectors.push(vec('quest.kill_credit', c.id, { kind: 'recipient', ...c }, { recipient: refQuestRecipient(c) }, 'integer+boolean', citations, 'reference_formula'));
  const memberCases = [
    { id: 'member-eligible-boundary', alive: true, inWorld: true, leaving: false, distance: 2500, z: 400, npcZ: 0, isBot: false },
    { id: 'member-out-of-range', alive: true, inWorld: true, leaving: false, distance: 2501, z: 0, npcZ: 0, isBot: false },
    { id: 'member-out-of-height', alive: true, inWorld: true, leaving: false, distance: 10, z: 401, npcZ: 0, isBot: false },
    { id: 'member-dead', alive: false, inWorld: true, leaving: false, distance: 10, z: 0, npcZ: 0, isBot: false },
    { id: 'member-leaving', alive: true, inWorld: true, leaving: true, distance: 10, z: 0, npcZ: 0, isBot: false },
    { id: 'member-bot-excluded', alive: true, inWorld: true, leaving: false, distance: 10, z: 0, npcZ: 0, isBot: true },
  ];
  const eligibility = (c) => c.alive && c.inWorld && !c.leaving && !c.isBot && c.distance <= 2500 && Math.abs(c.z - c.npcZ) <= 400;
  for (const c of memberCases) vectors.push(vec('quest.kill_credit', c.id, { kind: 'member', ...c }, { eligible: eligibility(c) }, 'boolean', citations, 'reference_formula'));
  const deliveryCases = [
    { id: 'delivery-rewarded-filter', npcZ: 0, quests: [{ id: 'Q258', partyKillCredit: false }, { id: 'Q303', partyKillCredit: true }], members: [
      { id: 1, alive: true, inWorld: true, leaving: false, isBot: false, distance: 100, z: 0, exp: 10, sp: 0 },
      { id: 2, alive: true, inWorld: true, leaving: false, isBot: false, distance: 100, z: 0, exp: 0, sp: 5 },
      { id: 3, alive: true, inWorld: true, leaving: false, isBot: false, distance: 100, z: 0, exp: 0, sp: 0 },
      { id: 4, alive: true, inWorld: true, leaving: false, isBot: true, distance: 100, z: 0, exp: 10, sp: 10 },
      { id: 5, alive: true, inWorld: true, leaving: false, isBot: false, distance: 2501, z: 0, exp: 10, sp: 10 },
      { id: 6, alive: false, inWorld: true, leaving: false, isBot: false, distance: 100, z: 0, exp: 10, sp: 10 },
    ] },
    { id: 'delivery-zero-rate-kill', npcZ: 0, quests: [{ id: 'Q258', partyKillCredit: false }, { id: 'Q303', partyKillCredit: true }], members: [
      { id: 1, alive: true, inWorld: true, leaving: false, isBot: false, distance: 100, z: 0, exp: 0, sp: 0 },
      { id: 2, alive: true, inWorld: true, leaving: false, isBot: false, distance: 100, z: 0, exp: 0, sp: 0 },
    ] },
  ];
  for (const c of deliveryCases) vectors.push(vec('quest.kill_credit', c.id, { kind: 'delivery', ...c }, refPartyKillCreditDelivery(c), 'boolean+integer', citations, 'reference_formula'));
  addFile('quest-kill-credit.json', makeFile(['quest.kill_credit'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula'], citationIds: [] }, vectors));
}
function buildQuestBeginnerPolicy() {
  const citations = ['l2solo-js-beginner-reward','l2solo-js-quest-native','l2solo-js-quest-step','l2solo-rust-quest-beginner','l2solo-rust-quest-declarative'];
  const vectors = [];
  for (const policy of ['strict', 'grant', 'always']) for (const [flagName, flag] of [['eligible', 1], ['notEligible', 0], ['unknown', -1]]) {
    vectors.push(vec('quest.beginner_reward_policy', 'eligibility-' + policy + '-' + flagName, { kind: 'policy', policy, flag, flagName },
      { eligible: refBeginnerPolicy(policy, flag) }, 'boolean', citations, 'reference_formula'));
  }
  const planCases = [
    { policy: 'strict', flag: 1, received: 0, threshold: 3, mage: false },
    { policy: 'strict', flag: 1, received: 2, threshold: 3, mage: true },
    { policy: 'strict', flag: 1, received: 3, threshold: 3, mage: false },
    { policy: 'strict', flag: 0, received: 0, threshold: 3, mage: false },
    { policy: 'strict', flag: -1, received: 0, threshold: 3, mage: false },
    { policy: 'grant', flag: -1, received: 1, threshold: 3, mage: false },
    { policy: 'grant', flag: 0, received: 0, threshold: 3, mage: false },
    { policy: 'always', flag: 0, received: 0, threshold: 3, mage: true },
    { policy: 'always', flag: 0, received: 4, threshold: 3, mage: true },
  ];
  for (const c of planCases) {
    const key = [c.policy, c.flag, c.received, c.threshold, c.mage].join('-');
    vectors.push(vec('quest.beginner_reward_policy', 'plan-' + key, { kind: 'plan', ...c }, { plan: refBeginnerPlan(c.policy, c.flag, c.received, c.threshold, c.mage) }, 'integer+boolean', citations, 'reference_formula'));
  }
  for (const policy of ['strict', 'grant', 'always']) for (const existing of [0, 1, 5]) {
    vectors.push(vec('quest.beginner_reward_policy', 'new-char-flag-' + policy + '-' + existing, { kind: 'flag', policy, existingCount: existing },
      { flag: refBeginnerFlagForNewCharacter(policy, existing) }, 'integer', citations, 'reference_formula'));
  }
  addFile('quest-beginner-policy.json', makeFile(['quest.beginner_reward_policy'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula'], citationIds: [] }, vectors));
}
function buildQuestClanSp() {
  const citations = ['l2solo-js-clan-alliance-service','l2solo-js-clan-ambition-service','l2solo-js-clan-alliance-repository','l2solo-js-clan-bypass','l2solo-js-progression-rates','l2solo-js-quest-service','lisvus-rates-properties'];
  const vectors = [];
  vectors.push(vec('quest.clan_sp_reward', 'constants', { source: 'ClanAllianceRules.SP_REWARD / ClanAmbitionRules.SP_REWARD' },
    { q501AllianceSpReward: CLAN_ALLIANCE_SP_REWARD, q503AmbitionSpReward: CLAN_AMBITION_SP_REWARD, q503AppliesTo: 'floor', q501AppliesTo: 'floor', expAwarded: 0 }, 'integer', citations, 'reference_data_comparison'));
  for (const [rate, sp] of [[1, 0], [1, 5000], [1.5, 1000], [3, 0], [10, 0], [0.5, 200], [0, 0], [1.25, 123]]) {
    const out = refClanAllianceSp(sp, rate);
    vectors.push(vec('quest.clan_sp_reward', 'q501-rate' + rate + '-sp' + sp, { questId: 501, questSpRate: rate, spBefore: sp, takes: [[3873, 1]], gives: [[3874, 1]] },
      { ...out, expGranted: 0, expMulApplied: false, takes: [[3873, 1]], gives: [[3874, 1]] }, 'integer+f64', citations, 'pre_cutover_js_transcribed'));
  }
  for (const [rate, sp] of [[1, 0], [1.5, 1000], [2.5, 0], [3, 0], [10, 0], [0.5, 200], [0, 0], [1.25, 123]]) {
    const out = refClanAmbitionSp(sp, rate);
    vectors.push(vec('quest.clan_sp_reward', 'q503-rate' + rate + '-sp' + sp, { questId: 503, questSpRate: rate, spBefore: sp },
      { ...out, expGranted: 0, expMulApplied: false }, 'integer+f64', citations, 'pre_cutover_js_transcribed'));
  }
  // Canonical public-emulator truncation boundary: Q501 120000*0.000006 = 0.72 -> 0;
  // Q503 250000*0.000006 = 1.5 -> 1 (pre-cutover JS round would give 2).
  vectors.push(vec('quest.clan_sp_reward', 'q501-rate0.000006-sp0', { questId: 501, questSpRate: 0.000006, spBefore: 0, takes: [[3873, 1]], gives: [[3874, 1]] },
    { reward: 0, spAfter: 0, expGranted: 0, expMulApplied: false, takes: [[3873, 1]], gives: [[3874, 1]] }, 'integer+f64', citations, 'reference_formula'));
  vectors.push(vec('quest.clan_sp_reward', 'q503-rate0.000006-sp0', { questId: 503, questSpRate: 0.000006, spBefore: 0 },
    { reward: 1, spAfter: 1, expGranted: 0, expMulApplied: false }, 'integer+f64', citations, 'reference_formula'));
  addFile('quest-clan-sp.json', makeFile(['quest.clan_sp_reward'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed', 'reference_data_comparison'], citationIds: [] }, vectors));
}

function buildPetRewards() {
  const citations = ['l2solo-js-pet-rules','l2solo-js-pet-runtime','l2solo-js-pet-stats-data','l2solo-js-npc-died','l2solo-js-c4-rules-native','lisvus-pet-instance','lisvus-pcstat'];
  const vectors = [];
  const control = { 12077: 2375, 12311: 3500, 12312: 3501, 12313: 3502, 12526: 4422, 12527: 4423, 12528: 4424, 12780: 6648, 12782: 6649, 12781: 6650, 12564: 4425, 12621: null };
  const ownerShareCases = [
    ...Object.keys(control).map(Number).flatMap((npcId) => [[npcId, 1], [npcId, 20]]),
    [12780, 19], [12782, 19], [12781, 19], [12780, 80], [12782, 80], [12781, 80], [12077, 80], [12564, 80],
  ];
  const seenOwner = new Set();
  for (const [npcId, level] of ownerShareCases) {
    const key = npcId + '-' + level;
    if (seenOwner.has(key)) continue; seenOwner.add(key);
    vectors.push(vec('pet.owner_share', 'owner-share-npc-' + npcId + '-l' + level, { npcId, level, controlItemId: control[npcId] ?? null },
      { getExpTypePct: refPetGetExpType(npcId, level), ownerSharePct: refPetOwnerShare(npcId, level), petSharePct: refPetPetShare(npcId, level), controlItemId: control[npcId] ?? null }, 'integer+f64', citations, 'reference_data_comparison'));
  }
  for (const c of [
    { id: 'party-baby-l1-owner-70', getExpType: 70, petDamage: 0, avgMemberDamage: 100 },
    { id: 'party-baby-l20-owner-90', getExpType: 90, petDamage: 0, avgMemberDamage: 100 },
    { id: 'party-sin-eater-owner-0', getExpType: 0, petDamage: 0, avgMemberDamage: 100 },
    { id: 'party-normal-pet-25pct-damage', getExpType: null, petDamage: 25, avgMemberDamage: 100 },
    { id: 'party-normal-pet-half-damage', getExpType: null, petDamage: 50, avgMemberDamage: 100 },
    { id: 'party-normal-pet-cap-one', getExpType: null, petDamage: 300, avgMemberDamage: 100 },
    { id: 'party-normal-pet-zero-damage', getExpType: null, petDamage: 0, avgMemberDamage: 100 },
  ]) {
    const ownerShare = refPetPartyOwnerShare(c.getExpType, c.petDamage, c.avgMemberDamage);
    vectors.push(vec('pet.owner_share', 'party-share-' + c.id, { getExpType: c.getExpType, petDamage: c.petDamage, avgMemberDamage: c.avgMemberDamage },
      { ownerShare, petShare: 1 - ownerShare }, 'f64', citations, 'reference_formula'));
  }
  const splitCases = [
    { id: 'baby-l20-owner-90', exp: 1000, sp: 100, ownerShare: 0.9, servitorPenalty: 0, petPresent: true },
    { id: 'baby-l1-owner-70', exp: 1000, sp: 100, ownerShare: 0.7, servitorPenalty: 0, petPresent: true },
    { id: 'sin-eater-owner-0', exp: 1000, sp: 100, ownerShare: 0, servitorPenalty: 0, petPresent: true },
    { id: 'normal-pet-solo-no-split', exp: 1000, sp: 100, ownerShare: 1, servitorPenalty: 0, petPresent: true },
    { id: 'no-pet-present-owner-full', exp: 1000, sp: 100, ownerShare: 0.9, servitorPenalty: 0, petPresent: false },
    { id: 'baby-with-servitor-penalty', exp: 1000, sp: 100, ownerShare: 0.7, servitorPenalty: 0.15, petPresent: true },
    { id: 'rounding-odd-values', exp: 33, sp: 11, ownerShare: 0.7, servitorPenalty: 0, petPresent: true },
  ];
  for (const c of splitCases) vectors.push(vec('pet.owner_share', 'split-' + c.id, c, refPetOwnerSplit(c), 'f64', citations, 'reference_formula'));
  vectors.push(vec('pet.owner_share', 'split-c4-truncation-order', { exp: 33, sp: 11, ownerShare: 0.7, servitorPenalty: 0, petPresent: true, expRate: 3, spRate: 3 },
    { ownerExp: Math.trunc(0.7 * 33 * 3), petExp: Math.trunc(0.3 * 33 * 3), ownerSp: Math.trunc(0.7 * 11 * 3), petSp: Math.trunc(0.3 * 11 * 3) }, 'integer+f64', citations, 'reference_formula'));
  vectors.push(vec('pet.owner_share', 'split-c4-expRate-expMul', { exp: 1000, sp: 100, ownerShare: 0.7, servitorPenalty: 0, petPresent: true, expRate: 2, spRate: 3, expMul: 0.22 },
    { ownerExp: Math.trunc(0.7 * 1000 * 2 * 0.22), petExp: Math.trunc(0.3 * 1000 * 2 * 0.22), ownerSp: Math.trunc(0.7 * 100 * 3 * 0.22), petSp: Math.trunc(0.3 * 100 * 3 * 0.22) }, 'integer+f64', citations, 'reference_formula'));
  const damageCases = [
    { id: 'single-pet-10pct', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 40, damage: 100, distance: 100 }] },
    { id: 'two-pets-cap-used-at-1', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 40, damage: 600, distance: 100 }, { npcId: 12077, petLevel: 40, damage: 600, distance: 100 }] },
    { id: 'overkill-clamped-by-recorded-hp', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 40, damage: 5000, recordedHp: 200, distance: 100 }] },
    { id: 'zero-damage-not-recorded', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 40, damage: 0, distance: 100 }] },
    { id: 'skipped-distance-consumes-share', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 40, damage: 400, distance: 2501 }, { npcId: 12077, petLevel: 40, damage: 300, distance: 2500 }] },
    { id: 'owner-share-pet-skipped-consumes', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12780, petLevel: 40, damage: 400, distance: 100 }, { npcId: 12077, petLevel: 40, damage: 300, distance: 100 }] },
    { id: 'level-penalty-diff-6', npcMaxHp: 1000, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 46, damage: 100, distance: 100 }] },
    { id: 'npc-max-hp-zero-guard', npcMaxHp: 0, mobLevel: 40, adjustedExp: 1000, baseSp: 100, pets: [{ npcId: 12077, petLevel: 40, damage: 100, distance: 100 }] },
  ];
  for (const c of damageCases) vectors.push(vec('pet.damage_share', 'damage-' + c.id, c, refPetDamagePipeline(c), 'f64+integer', citations, 'reference_formula'));
  const penaltyCases = [[40, 40], [46, 40], [47, 40], [48, 40], [49, 40], [45, 40], [30, 40], [1, 80], [80, 1]];
  for (const [petLevel, mobLevel] of penaltyCases) vectors.push(vec('pet.level_penalty', 'penalty-' + petLevel + '-' + mobLevel, { petLevel, mobLevel },
    { diff: petLevel - mobLevel, penalty: refPetLevelPenalty(petLevel, mobLevel) }, 'f64', citations, 'reference_formula_checked_against_js'));
  const xpCases = [
    { id: '12077-zero-gain', npcId: 12077, exp: 0, sp: 0, expRate: 1, spRate: 1 },
    { id: '12077-normal-gain', npcId: 12077, exp: 600, sp: 100, expRate: 1, spRate: 1 },
    { id: '12077-cap-max-exp', npcId: 12077, exp: 639402800, sp: 0, expRate: 1, spRate: 1 },
    { id: '12077-sp-cap', npcId: 12077, exp: 0, sp: 2147483000, expRate: 1, spRate: 10 },
    { id: '12077-half-tie', npcId: 12077, exp: 5, sp: 0, expRate: 0.5, spRate: 1 },
    { id: '12077-zero-rate', npcId: 12077, exp: 600, sp: 100, expRate: 0, spRate: 0 },
    { id: '12077-negative-rate-no-loss', npcId: 12077, exp: 600, sp: 100, expRate: -1, spRate: -1 },
    { id: '12077-level2-boundary', npcId: 12077, exp: 636, sp: 0, expRate: 1, spRate: 1 },
    { id: '12077-level1-just-below', npcId: 12077, exp: 635, sp: 0, expRate: 1, spRate: 1 },
    { id: '12077-level3-boundary', npcId: 12077, exp: 798, sp: 0, expRate: 1, spRate: 1 },
    { id: '12780-level1-just-below', npcId: 12780, exp: 125000, sp: 0, expRate: 1, spRate: 1 },
    { id: '12780-level2-boundary', npcId: 12780, exp: 125001, sp: 0, expRate: 1, spRate: 1 },
    { id: '12564-rate-scaling', npcId: 12564, exp: 100000, sp: 500, expRate: 2, spRate: 3 },
  ];
  for (const c of xpCases) vectors.push(vec('pet.xp_rates_and_caps', 'xp-' + c.id, c, refPetXpAward(c), 'f64+integer', citations, 'reference_formula_checked_against_data'));
  const pipelineCases = [
    { id: 'solo-no-pets', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, ownerShare: 0, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 1, spRate: 1, expMul: 1 },
    { id: 'solo-damage-pet', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, ownerShare: 0, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [{ npcId: 12077, petLevel: 40, damage: 100, distance: 100 }], overhit: { overHitEligible: false }, expRate: 1, spRate: 1, expMul: 1 },
    { id: 'solo-owner-share-baby', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, ownerShare: 0.3, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 1, spRate: 1, expMul: 1 },
    { id: 'party2-one-owner-share', npcLevel: 40, baseExp: 2000, baseSp: 200, killerLevel: 40, participants: [40, 40], members: [{ index: 0, ownerShare: 0.1, servitorPenalty: 0 }, { index: 1, ownerShare: 0, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 1, spRate: 1, expMul: 1 },
    { id: 'solo-servitor-penalty', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, petShare: 0, servitorPenalty: 0.3 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 1, spRate: 1, expMul: 1 },
    { id: 'solo-overhit-damage-pet', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, ownerShare: 0, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [{ npcId: 12077, petLevel: 40, damage: 100, distance: 100 }], overhit: { overHitEligible: true, overhitDamage: 250, targetMaxHp: 1000 }, expRate: 1, spRate: 1, expMul: 1 },
    { id: 'solo-rates-and-expmul', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, ownerShare: 0.1, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 3, spRate: 2, expMul: 0.22 },
    { id: 'solo-owner-share-expmul', npcLevel: 40, baseExp: 1000, baseSp: 100, killerLevel: 40, participants: [40], members: [{ index: 0, ownerShare: 0.3, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 2, spRate: 3, expMul: 0.22 },
    { id: 'party2-owner-share-expmul', npcLevel: 40, baseExp: 2000, baseSp: 200, killerLevel: 40, participants: [40, 40], members: [{ index: 0, ownerShare: 0.1, servitorPenalty: 0 }, { index: 1, ownerShare: 0, servitorPenalty: 0 }], npcMaxHp: 1000, pets: [], overhit: { overHitEligible: false }, expRate: 2, spRate: 3, expMul: 0.22 },
  ];
  for (const c of pipelineCases) {
    const v = vec('pet.reward_pipeline', 'pipeline-' + c.id, c, refPetRewardPipeline(c), 'f64+integer', citations, 'reference_formula');
    v.notes = 'Canonical D-07 pet pipeline: integer truncation on the fixed split with shared EXP+SP expMul; L2Solo pet damage-share/radius policy stages are reference-formula pinned; frozen pre-cutover JS EXP-only/round is a recorded parity divergence.';
    vectors.push(v);
  }
  addFile('pet-rewards.json', makeFile(['pet.owner_share','pet.damage_share','pet.level_penalty','pet.xp_rates_and_caps','pet.reward_pipeline'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula','reference_formula_checked_against_js','reference_formula_checked_against_data'], citationIds: [] }, vectors));
}
function buildPetDeathLoss() {
  const citations = ['l2solo-js-pet-rules','l2solo-js-pet-runtime','l2solo-js-pet-stats-data','lisvus-pet-instance','lineage2wiki-c4-skill-2179-pet-resurrect'];
  const vectors = [];
  for (let level = 1; level <= 80; level += 1) {
    const expBefore = refPetStats(12077, level).exp + 5000;
    const c = { npcId: 12077, level, expBefore, recovery: 100, peaceZone: false, pvpFlag: false, safeCell: false };
    vectors.push(vec('pet.death_loss', 'audit-12077-level-' + level, c, refPetDeath(c), 'integer+f64', citations, 'reference_formula_checked_against_data'));
  }
  for (const npcId of [12780, 12564]) for (const level of [1, 2, 20, 40, 79, 80]) {
    const c = { npcId, level, expBefore: refPetStats(npcId, level).exp + 5000, recovery: 50, peaceZone: false, pvpFlag: false, safeCell: false };
    vectors.push(vec('pet.death_loss', 'sample-' + npcId + '-level-' + level, c, refPetDeath(c), 'integer+f64', citations, 'reference_formula_checked_against_data'));
  }
  const specialCases = [
    { id: 'loss-exceeds-current-exp', npcId: 12077, level: 2, expBefore: 10, recovery: 50, peaceZone: false, pvpFlag: false, safeCell: false },
    { id: 'peace-zone-exempt', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 100, peaceZone: true, pvpFlag: false, safeCell: false },
    { id: 'pvp-war-quarter', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 100, peaceZone: false, pvpFlag: true, safeCell: false },
    { id: 'pvp-war-safe-cell-zero', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 100, peaceZone: false, pvpFlag: true, safeCell: true },
    { id: 'peace-zone-overrides-pvp', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 100, peaceZone: true, pvpFlag: true, safeCell: false },
    { id: 'revive-0', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 0, peaceZone: false, pvpFlag: false, safeCell: false },
    { id: 'revive-50', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 50, peaceZone: false, pvpFlag: false, safeCell: false },
    { id: 'revive-100', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 100, peaceZone: false, pvpFlag: false, safeCell: false },
    { id: 'revive-negative-clamped', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: -10, peaceZone: false, pvpFlag: false, safeCell: false },
    { id: 'revive-c4-param-200-clamped', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 200, peaceZone: false, pvpFlag: false, safeCell: false },
    { id: 'revive-fractional', npcId: 12077, level: 20, expBefore: refPetStats(12077, 20).exp + 5000, recovery: 33.3, peaceZone: false, pvpFlag: false, safeCell: false },
  ];
  for (const c of specialCases) vectors.push(vec('pet.death_loss', c.id, c, { ...refPetDeath(c), referenceDivergence: 'four-build cross-check: 2x linear taper, peace-zone zero, PvP/war quarter, safe-cell zero; public emulators differ (Mobius 30%-of-linear !PVP||SIEGE; Lisvus un-scaled TODO; pre-cutover JS unconditional); C4 skill 2179 param 200 clamps to 100% effective (emulator/data power 100)' }, 'integer+f64', citations, 'reference_formula_checked_against_data'));
  addFile('pet-death-loss.json', makeFile(['pet.death_loss'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula','reference_formula_checked_against_data'], citationIds: [] }, vectors));
}
function buildEventFestival() {
  const citations = ['l2solo-js-npc-rewards','l2solo-js-festival','l2solo-js-seven-signs','l2solo-js-death-experience'];
  // Festival.kill early-returns without mutation when there is no active run, the tag is
  // already counted or the session has no actor; otherwise it sets tag.counted + tag.respawn
  // BEFORE the eligibility checks, so ineligible tagged kills still consume the tag.
  const baseRun = (roundOverrides = {}) => ({ rounds: { '1-0': { admitted: true, start: 1000, end: 2000, members: [7, 8], score: 3, ...roundOverrides } } });
  const baseTag = { key: '1-0', start: 1000, delay: 60000, offerings: 1, counted: false };
  const cases = [
    { id: 'untagged-npc-normal-rewards', festivalRun: null, run: null, actorId: 7, now: 1500, distance: 10 },
    { id: 'primary-offering-1', festivalRun: { ...baseTag, offerings: 1 }, run: baseRun(), actorId: 7, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'secondary-offering-2', festivalRun: { ...baseTag, offerings: 2 }, run: baseRun(), actorId: 7, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'chest-offering-5', festivalRun: { ...baseTag, offerings: 5 }, run: baseRun(), actorId: 7, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'already-counted', festivalRun: { ...baseTag, counted: true, respawn: 5000 }, run: baseRun(), actorId: 7, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'no-active-run', festivalRun: baseTag, run: null, actorId: 7, now: 1500, distance: 10 },
    { id: 'no-session-actor', festivalRun: baseTag, run: baseRun(), actorId: 7, actorPresent: false, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'round-not-admitted', festivalRun: baseTag, run: baseRun({ admitted: false }), actorId: 7, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'start-mismatch', festivalRun: { ...baseTag, start: 999 }, run: baseRun(), actorId: 7, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'after-end', festivalRun: baseTag, run: baseRun(), actorId: 7, now: 2000, distance: 10, scoreBefore: 3 },
    { id: 'actor-not-member', festivalRun: baseTag, run: baseRun(), actorId: 9, now: 1500, distance: 10, scoreBefore: 3 },
    { id: 'distance-1300-allowed', festivalRun: baseTag, run: baseRun(), actorId: 7, now: 1500, distance: 1300, scoreBefore: 3 },
    { id: 'distance-1301-rejected', festivalRun: baseTag, run: baseRun(), actorId: 7, now: 1500, distance: 1301, scoreBefore: 3 },
  ];
  const vectors = cases.map((c) => vec('event.seven_signs_festival_kill', c.id, c, refFestivalKill(c), 'boolean+integer', citations, 'pre_cutover_js_transcribed'));
  addFile('event-festival.json', makeFile(['event.seven_signs_festival_kill'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['pre_cutover_js_transcribed'], citationIds: [] }, vectors));
}
function buildF64Rounding() {
  const citations = ['ecma262-math-round','l2solo-rust-cold-world-core-rng','l2solo-js-formulas'];
  const vectors = [];
  const values = [0, 1, -1, 0.5, 1.5, 2.5, 3.5, -0.5, -1.5, -2.5, -3.5, 0.49999999999999994, -0.5000000000000001, 2.4999999999999996, 2.5000000000000004, 1e-9, -1e-9, 49.5, 50.5, 9007199254740991, -9007199254740991, 4503599627370495.5];
  const ops = { round: Math.round, floor: Math.floor, ceil: Math.ceil };
  for (const op of Object.keys(ops)) {
    for (const x of values) {
      const value = ops[op](x);
      const negativeZero = Object.is(value, -0);
      vectors.push(vec('math.f64_rounding', op + '-' + String(x), { op, x }, { value: negativeZero ? 0 : value, negativeZero }, 'f64', citations, 'reference_runtime_node'));
    }
  }
  for (const op of Object.keys(ops)) {
    for (const special of ['NaN', 'Infinity', '-Infinity']) {
      const x = special === 'NaN' ? NaN : special === 'Infinity' ? Infinity : -Infinity;
      const value = ops[op](x);
      vectors.push(vec('math.f64_rounding', op + '-' + special, { op, special }, { special: Number.isNaN(value) ? 'NaN' : value === Infinity ? 'Infinity' : '-Infinity', value: null }, 'f64', citations, 'reference_runtime_node'));
    }
  }
  addFile('f64-rounding-semantics.json', makeFile(['math.f64_rounding'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_runtime_node', 'exact_rational_model'], citationIds: [] }, vectors));
}
function buildRngRollSemantics() {
  const citations = ['l2solo-js-progression-rates','l2solo-js-hit-rules','l2solo-js-pk-drop-policy','l2solo-js-formulas','l2solo-rust-cold-world-core-rng','l2solo-rust-cold-world-core-hit-rules','l2solo-rust-hot-combat-core'];
  const vectors = [];
  const rollCases = [
    { id: 'strict-tie-miss', u: 0.5, chance: 0.5, inclusive: false },
    { id: 'inclusive-tie-hit', u: 0.5, chance: 0.5, inclusive: true },
    { id: 'strict-zero-zero-miss', u: 0, chance: 0, inclusive: false },
    { id: 'inclusive-zero-zero-hit', u: 0, chance: 0, inclusive: true },
    { id: 'strict-below-hit', u: 0.25, chance: 0.5, inclusive: false },
    { id: 'strict-above-miss', u: 0.75, chance: 0.5, inclusive: false },
    { id: 'strict-one-chance-hit', u: 0.9999999999999999, chance: 1, inclusive: false },
    { id: 'inclusive-one-chance-hit', u: 0.9999999999999999, chance: 1, inclusive: true },
  ];
  for (const c of rollCases) vectors.push(vec('rng.roll_semantics', 'roll-' + c.id, { kind: 'roll', ...c }, { hit: c.inclusive ? c.u <= c.chance : c.u < c.chance }, 'boolean+f64', citations, 'reference_formula'));
  const groupCases = [
    { id: 'group-100-boundary-hit', overall: 100, rate: 1, minimumChance: 0, roll: 1 },
    { id: 'group-100-boundary-miss', overall: 100, rate: 1, minimumChance: 0, roll: 1.0000001 },
    { id: 'group-50-half-hit', overall: 50, rate: 1, minimumChance: 0, roll: 0.5 },
    { id: 'group-50-half-miss', overall: 50, rate: 1, minimumChance: 0, roll: 0.5000001 },
    { id: 'group-zero-chance-never-hits', overall: 0, rate: 1, minimumChance: 0, roll: 0 },
    { id: 'group-minimum-chance-floor', overall: 0, rate: 1, minimumChance: 0.0001, roll: 0.0000009 },
    { id: 'group-minimum-chance-miss', overall: 0, rate: 1, minimumChance: 0.0001, roll: 0.000001 },
    { id: 'group-clamp-100', overall: 200, rate: 1, minimumChance: 0, roll: 0.999 },
  ];
  for (const c of groupCases) {
    const chance = Math.min(100, Math.max(c.minimumChance, Math.max(0, c.overall) * c.rate));
    const hit = chance > 0 && c.roll * 100 <= chance;
    vectors.push(vec('rng.roll_semantics', 'group-' + c.id, { kind: 'group', ...c }, { chance, hit }, 'boolean+f64', citations, 'reference_formula'));
  }
  const neutral50 = refHitChance(50, 50, { behind: false, front: true, night: false }, 0).chance;
  const hitCases = [
    { id: 'hit-cold-tie-miss', accuracy: 50, evasion: 50, roll: neutral50, mode: 'cold' },
    { id: 'hit-hot-tie-hit', accuracy: 50, evasion: 50, roll: neutral50, mode: 'hot' },
    { id: 'hit-cold-below-hit', accuracy: 50, evasion: 50, roll: neutral50 - 0.000001, mode: 'cold' },
    { id: 'hit-low-clamp', accuracy: 0, evasion: 100, roll: 0.3, mode: 'cold' },
    { id: 'hit-high-clamp', accuracy: 100, evasion: 0, roll: 0.98, mode: 'hot' },
    { id: 'hit-z-diff-modifier', accuracy: 20, evasion: 40, roll: 0.33, mode: 'hot', context: { behind: true, front: false, night: false }, zDiff: -300 },
  ];
  for (const c of hitCases) {
    const context = c.context || { behind: false, front: true, night: false };
    const chance = refHitChance(c.accuracy, c.evasion, context, c.zDiff || 0).chance;
    const hit = c.mode === 'cold' ? c.roll < chance : chance >= c.roll;
    vectors.push(vec('rng.roll_semantics', c.id, { kind: 'hit', ...c, context, zDiff: c.zDiff || 0 }, { chance, hit }, 'boolean+f64', citations, 'reference_formula'));
  }
  const weightedCases = [
    { id: 'weighted-first', weights: [1, 1], roll: 0 },
    { id: 'weighted-tie-selects-next', weights: [1, 1], roll: 1 },
    { id: 'weighted-last-before-total', weights: [1, 1], roll: 1.999 },
    { id: 'weighted-zero-skipped', weights: [0, 2], roll: 0.5 },
    { id: 'weighted-zero-between', weights: [1, 0, 2], roll: 1 },
    { id: 'weighted-fallback-last-positive', weights: [1, 1], roll: 5 },
    { id: 'weighted-all-zero-no-selection', weights: [0, 0], roll: 0 },
  ];
  for (const c of weightedCases) {
    const total = c.weights.reduce((a, b) => a + b, 0);
    vectors.push(vec('rng.roll_semantics', 'weighted-' + c.id, { kind: 'weighted', ...c }, { selectedIndex: refWeightedPick(c.weights, c.roll), total }, 'integer+f64', citations, 'reference_formula'));
  }
  const remainderCases = [
    { id: 'remainder-hit', remainder: 50, roll: 0.499 },
    { id: 'remainder-tie-miss', remainder: 50, roll: 0.5 },
    { id: 'remainder-zero-miss', remainder: 0, roll: 0 },
    { id: 'remainder-100-hit', remainder: 100, roll: 0.999999 },
  ];
  for (const c of remainderCases) vectors.push(vec('rng.roll_semantics', 'remainder-' + c.id, { kind: 'remainder', ...c }, { bonus: c.roll * 100 < c.remainder }, 'boolean+f64', citations, 'reference_formula'));
  const critCases = [
    { id: 'crit-below', ratePermille: 500, roll: 0.499 },
    { id: 'crit-tie-miss', ratePermille: 500, roll: 0.5 },
    { id: 'crit-zero', ratePermille: 0, roll: 0 },
    { id: 'crit-max', ratePermille: 1000, roll: 0.999 },
  ];
  for (const c of critCases) vectors.push(vec('rng.roll_semantics', 'crit-' + c.id, { kind: 'crit', ...c }, { critical: c.roll * 1000 < c.ratePermille }, 'boolean+f64', citations, 'reference_formula_checked_against_js'));
  addFile('rng-roll-semantics.json', makeFile(['rng.roll_semantics'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_formula','reference_formula_checked_against_js'], citationIds: [] }, vectors));
}
function buildC4TableSchema() {
  const citations = ['l2solo-js-experience-data','l2solo-js-active-skills-data','l2solo-js-pet-stats-data','l2solo-data-skills-tree','l2solo-js-npc-skills-data'];
  const vectors = [];
  const expSrc = pinnedDataJson('data/Templates/Experience/experience.json');
  vectors.push(vec('data.c4_table_schema', 'experience-table', { table: 'data/Templates/Experience/experience.json' },
    { length: expSrc.length, first: expSrc[0], last: expSrc[expSrc.length - 1], strictlyIncreasing: expSrc.every((v, i) => i === 0 || v > expSrc[i - 1]), c4CapThreshold: expSrc[78], c4MaxAllowedExp: expSrc[78] - 1, level78StartThreshold: expSrc[77] },
    'integer+boolean', citations, 'reference_data_comparison'));
  const petNpcIds = [...new Set(PET_STATS.rows.map((r) => r.npcId))].sort((a, b) => a - b);
  const petCounts = Object.fromEntries(petNpcIds.map((id) => [id, PET_STATS.rows.filter((r) => r.npcId === id).length]));
  const petRanges = petNpcIds.every((id) => { const rows = PET_STATS.rows.filter((r) => r.npcId === id).map((r) => r.level).sort((a, b) => a - b); return rows[0] === 1 && rows[rows.length - 1] === 81 && rows.length === 81; });
  vectors.push(vec('data.c4_table_schema', 'pet-stats-table', { table: 'data/Pets/c4-stats.json' },
    { rows: PET_STATS.rows.length, npcIds: petNpcIds, rowsPerNpc: petCounts, levels1to81: petRanges, maxExpSentinel: { 12077: refPetStats(12077, 81).exp, 12780: refPetStats(12780, 81).exp, 12564: refPetStats(12564, 81).exp } },
    'integer+boolean', citations, 'reference_data_comparison'));
  const activeSkillsDisk = readRepoJson('data/Skills/Active/active.json');
  const activeIds = activeSkillsDisk.map((s) => Number(s.selfId));
  const activePowers = (id) => skillRow(id).levels.map((lv) => lv.power);
  vectors.push(vec('data.c4_table_schema', 'active-skills-table', { table: 'data/Skills/Active/active.json' },
    { count: activeSkillsDisk.length, uniqueIds: new Set(activeIds).size, skill1016Powers: activePowers(1016), skill1254Powers: activePowers(1254), skill2014: skillRow(2014).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })), skill2049: skillRow(2049).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })), skill2062: skillRow(2062).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })), skill2167: skillRow(2167).levels.map((lv) => ({ level: lv.level, power: lv.power })), skill2179: skillRow(2179).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })) },
    'integer', citations, 'reference_data_comparison'));
  const treeIds = new Set(); let treeEntries = 0; let pMin = Infinity, pMax = -Infinity;
  for (const c of SKILL_TREE) for (const s of c.skills) { treeIds.add(Number(s.selfId)); treeEntries += 1; for (const row of s.levels || []) { pMin = Math.min(pMin, Number(row.pLevel)); pMax = Math.max(pMax, Number(row.pLevel)); } }
  vectors.push(vec('data.c4_table_schema', 'skill-tree-table', { table: 'data/Skills/Tree/tree.json' },
    { classes: SKILL_TREE.length, distinctSkillIds: treeIds.size, entries: treeEntries, missingDefinitions: [...treeIds].filter((id) => !SKILL_DEF_LEVELS.has(id)).length, pLevelMin: pMin, pLevelMax: pMax },
    'integer', citations, 'reference_data_comparison'));
  const baseline = readRepoJson('verification/c4/data-audit/d2-baseline.json');
  vectors.push(vec('data.c4_table_schema', 'data-audit-baseline', { manifest: 'verification/c4/data-audit/d2-baseline.json' },
    { baselineId: baseline.baselineId, sourceFiles: Object.keys(baseline.sourceFiles || {}).length, sections: Object.keys(baseline.expected || {}).length },
    'integer', citations, 'reference_data_comparison'));
  addFile('c4-table-schema.json', makeFile(['data.c4_table_schema'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: JS_REF_COMMIT, methods: ['reference_data_comparison'], citationIds: [] }, vectors));
}

function crossCheck() {
  const realMob = loadPreCutover("src/GameServer/Progression/MobExperience.js");
  const realParty = loadPreCutover("src/GameServer/Actor/PartyRewardMath.js");
  const realOverhit = loadPreCutover("src/GameServer/Progression/OverhitReward.js", { invoke: () => ({ resolve: () => ({}) }) });
  const realDeath = loadPreCutover("src/GameServer/Progression/DeathExperience.js", {
    require: (p) => { if (p === "../C4RulesNative") return { deathExpLossBps: () => 0 }; throw new Error("unexpected require " + p); },
    invoke: (name) => {
      if (name === "GameServer/DataCache") return { experience: C4_TABLE };
      if (name === "GameServer/Progression/ProgressionCap") return { maxLevel: () => 78, levelForExperience: (total, fallback) => refLevelForExperience(total, fallback, 78, C4_TABLE) };
      if (name === "GameServer/Karma") return { karmaLostForExperience: () => 0 };
      if (name === "GameServer/Network/Response") return {};
      throw new Error("unexpected invoke " + name);
    }
  });
  const realCap = loadPreCutover("src/GameServer/Progression/ProgressionCap.js", {
    invoke: (name) => {
      if (name === "GameServer/DataCache") return { experience: C4_TABLE };
      throw new Error("unexpected invoke " + name);
    },
  });
  const realRates = loadPreCutover("src/GameServer/ProgressionRates.js");
  const realKarma = loadPreCutover("src/GameServer/Karma.js");
  const realPvp = loadPreCutover("src/GameServer/PvpRules.js", {
    require: (p) => {
      if (p === "./Karma") return realKarma;
      throw new Error("unexpected require " + p);
    },
  });
  if (!realMob || !realParty || !realOverhit || !realDeath || !realCap || !realRates || !realKarma || !realPvp) {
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
    // v2.2 canonical overhit is double+truncate; pre-cutover JS Math.round is a
    // recorded divergence. Pin canonical from the reference formula and assert
    // the real JS half-up result separately (eligibility included).
    const { rounding: _rounding, ...canonical } = v.expected;
    assertClose(refResolveOverhit(ctx, v.inputs.baseExp), canonical, "overhit " + v.id);
    const jsBonus = Math.round(v.inputs.baseExp * v.expected.bonusRatio);
    assertClose(realOverhit.resolveContext(ctx, v.inputs.baseExp), {
      eligible: jsBonus > 0, baseExp: v.inputs.baseExp, bonusRatio: v.expected.bonusRatio,
      bonusExp: jsBonus, adjustedExp: v.inputs.baseExp + jsBonus,
    }, "overhit JS divergence " + v.id);
  }
  const partyFile = JSON.parse(files.get("oracle-vectors/exp-party.json"));
  for (const v of partyFile.vectors) {
    // v2.1 canonical party model (1.72, >=20 bonus-count exclusion, truncation +
    // remainder, no cutoff) contradicts pre-cutover PartyRewardMath.js
    // (1.71, 2500, cutoff, round); pin the canonical reference formula instead
    // of asserting old JS equality.
    if (v.ruleId === "exp.party_bonus_table") {
      assertClose(refPartyBonusByCount(v.inputs.memberCount, v.inputs.partyExprate ?? 1), v.expected.bonus, "party bonus " + v.id);
    }
    if (v.ruleId === "exp.party_valid_cutoff") {
      assertClose({ lowLevelCount: refPartyLowLevelCount(v.inputs.levels), bonusIndex: refPartyBonusIndex(v.inputs.levels), bonus: refPartyBonusForLevels(v.inputs.levels, 1) }, { lowLevelCount: v.expected.lowLevelCount, bonusIndex: v.expected.bonusIndex, bonus: v.expected.bonus }, "party low-level exclusion " + v.id);
    }
    if (v.ruleId === "exp.party_shares") {
      assertClose(refPartyRewardShares(v.inputs), v.expected, "party shares " + v.id);
      if (v.expected.bonus > 1) {
        const truncSum = v.expected.expShares.reduce((s, x) => s + Math.trunc(x.exp), 0);
        if (truncSum > Math.trunc(v.expected.poolExp)) assertClose(v.expected.remainderExp, 0, "party share remainder zero " + v.id);
        assertClose(v.expected.remainderExp, v.expected.expRemainderPicks.length, "party share remainder picks " + v.id);
      }
    }
  }
  const pipelineFile = JSON.parse(files.get("oracle-vectors/exp-kill-pipeline.json"));
  for (const v of pipelineFile.vectors) {
    // v2.1 canonical pipeline: pool-before-bonus split, post-share per-member
    // gap -> overhit(EXP only) -> expRate/spRate -> expMul with truncation.
    assertClose(refKillPipeline(v.inputs), v.expected, "pipeline " + v.id);
  }
  const deathFile = JSON.parse(files.get("oracle-vectors/death-exp-loss.json"));
  for (const v of deathFile.vectors) {
    if (v.ruleId === "death.exp_loss_brackets" || v.ruleId === "death.quarter_penalty") continue;
    const table = deathFile.provenance.deathTables[v.inputs.tableId];
    const interval = realDeath.levelInterval(v.inputs.level, table, v.inputs.maxLevel);
    assertClose(interval, v.expected.interval, "death interval " + v.id);
  }
  // v2.1 death taper/context vectors are internal provisional canonical
  // (DEC-18/DEC-26): the pre-cutover JS has the retired bracket model and
  // 2500/2-D context, so only level-interval selection is cross-checked above;
  // the taper/quartering/peace/special-zone expectations are pinned from the
  // canonical reference formula and the internal reference review (not a public citation; four-build cross-check) decision.

  // ---- M2-2 death-context derivation and PK item-drop vectors vs pre-cutover JS ----
  // Real modules loaded: Die.js, PkDropPolicy.js, DeathExperience.js
  // and the Die.js dependencies stubbed below. PkDeathDrop.js is NOT loaded; its
  // `drop` export is stubbed to record whether Die.js invokes the PK drop.
  const realPkPolicy = loadPreCutover("src/GameServer/PkDropPolicy.js", {
    require: (p) => {
      if (p === "./Items/C4BeginnerShots") return { isRestricted: (id) => id === 5789 || id === 5790 };
      if (p === "./Knowledge/StarterItemCatalog") return { importIds: () => new Set([10, 6, 425, 461, 1146, 1147, 2368, 2369, 2370]) };
      if (p === "../../data/Templates/Items/items.json") return [];
      throw new Error("unexpected require " + p);
    },
  });
  const capturedDie = { contexts: [], pkDropCalls: 0 };
  const realDie = loadPreCutover("src/GameServer/Actor/Generics/Die.js", {
    require: (p) => {
      if (p === "../../Bot/Economy/StatsPacket") return { deathHours: () => 0 };
      if (p === "../../World/KillEffect") return { killEffect: (_name, fn) => fn() };
      if (p === "../../Siege/Runtime") return {
        restartOptions: (actor) => (actor && actor._activeSiege ? { town: null, castle: null, headquarters: null } : null),
        castleDestination: () => null,
      };
      if (p === "../../ClanHall/Runtime") return { destination: () => null };
      if (p === "./PkDeathDrop") return { drop: () => { capturedDie.pkDropCalls += 1; return []; } };
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/Network/Response") return { die: () => Buffer.alloc(0) };
      if (name === "GameServer/Effects/EffectStore") return { prune: () => {} };
     if (name === "GameServer/Effects/EffectTicker") return { clearAll: () => {}, refreshEffects: () => {} };
     if (name === "GameServer/Actor/Generics/CalculateStats") return () => {};
     if (name === "GameServer/Skills/ChargeLifecycle") return { clear: () => {} };
      if (name === "GameServer/Clan/ClanAllianceService") return { onDeath: () => {} };
     if (name === "GameServer/Bot/Economy/EconomyContext") return { personal: () => ({ persona: {} }), basics: () => ({ persona: {} }) };
      if (name === "GameServer/Bot/Economy/EconomicValuation") return { progressStats: () => ({}), liveDeathHours: () => 0 };
      if (name === "GameServer/World/ArenaDuelService") return { duelForActor: (actor) => (actor && actor._arena ? {} : null), onPlayerDeath: () => false };
      if (name === "GameServer/Clan/ClanWarRuntime") return {
        between: (killer, victim) => {
          if (!killer || !victim || killer === victim) return { outgoing: false, incoming: false, mutual: false };
          return { outgoing: killer._clanWarOutgoing === true, incoming: false, mutual: false };
        },
      };
      if (name === "GameServer/Progression/DeathExperience") return { applyDeathPenalty: (_session, _actor, ctx) => { capturedDie.contexts.push(ctx); return { eligible: true }; } };
      if (name === "GameServer/Bot/Population/BotLifeState") return { cachedState: () => null };
      throw new Error("unexpected invoke " + name);
    },
  });
  const replayDieContext = (inputs) => {
    const source = inputs.source || "none";
    const victim = {
      _arena: inputs.arena === true,
      _activeSiege: inputs.activeSiegeParticipant === true,
      isDead: () => false,
      fetchId: () => 1,
      fetchExp: () => inputs.expBefore,
      setExpSp: () => {},
      fetchLevel: () => inputs.level,
      fetchClanId: () => inputs.victimClanId || 0,
      fetchOwnerId: () => 0,
      fetchMounted: () => false,
      isFlying: () => false,
      destructor: () => {},
      state: { destructor: () => {}, setDead: () => {} },
      skillset: { fetchSkills: () => (inputs.luckySkill ? [{ fetchSelfId: () => 194 }] : []) },
    };
    const victimSession = {
      arenaEphemeral: inputs.arena === true,
      arenaDuelId: inputs.arena === true ? "duel-1" : undefined,
      accountId: "player_victim",
      dataSendToMe: () => {},
      dataSendToOthers: () => {},
      dataSendToMeAndOthers: () => {},
    };
    victim.session = victimSession;
    const playableKiller = {
      fetchId: () => 2,
      fetchClanId: () => inputs.killerClanId || 0,
      fetchOwnerId: () => 0,
      _clanWarOutgoing: inputs.clanWarOutgoing === true,
    };
    const summonSource = { fetchKind: "Summon", fetchSelfId: () => 9001, fetchOwnerId: () => 2, fetchClanId: () => 0 };
    const npcSource = { fetchKind: "Monster", fetchSelfId: () => 9002, fetchOwnerId: () => 0, fetchClanId: () => 0 };
    const guardSource = { fetchKind: "Guard", fetchSelfId: () => 9003, fetchOwnerId: () => 0, fetchClanId: () => 0, siegeType: "guard" };
    let context = {};
    if (source === "self") context = { source: victim, killer: victim };
    else if (source === "player") context = { source: playableKiller, killer: playableKiller };
    else if (source === "owned_summon") context = { source: summonSource, killer: playableKiller };
    else if (source === "npc") context = { source: npcSource, killer: null };
    else if (source === "siege_guard") context = { source: guardSource, killer: null };
    if (inputs.explicitClanWar) context.clanWar = true;
    if (inputs.event) context.event = true;
    if (inputs.festival) context.festival = true;
    if (inputs.pvpZone) context.pvpZone = true;
    if (inputs.explicitSiegeZone) context.siegeZone = true;
    if (inputs.explicitSiegeParticipant) context.siegeParticipant = true;
    if (inputs.explicitKillerSiegeNpc) context.killerSiegeNpc = true;
    capturedDie.contexts.length = 0;
    capturedDie.pkDropCalls = 0;
    realDie(victimSession, victim, context);
    return { ctx: capturedDie.contexts[0] || {}, pkDropCalled: capturedDie.pkDropCalls > 0, victim };
  };
  if (realDie && realPkPolicy) {
    // v2.1 death-context derivation adds enemy/war either-direction, real-enemy
    // and victim-flag inputs plus dontDecexp/peaceCell/specialZone branches that
    // pre-cutover Die.js does not emit; its expectations are canonical formula
    // transcribed from the internal reference review (not a public citation; four-build cross-check) model (no pre-cutover JS equality).
    const pkItemFile = JSON.parse(files.get("oracle-vectors/pk-item-drop.json"));
    const savedPkOptions = globalThis.options;
    try {
      for (const v of pkItemFile.vectors) {
        const i = v.inputs;
        if (i.kind === "enabled") {
          // Canonical C4 656 uses PK_DROP_MIN_PK=6 (pre-cutover JS used 5).
          if (!(i.karma > 0 && i.pk === 5)) {
            assertClose(realPkPolicy.enabled({ stats: { karma: i.karma, pk: i.pk } }), v.expected.enabled, "pk enabled " + v.id);
          }
        } else if (i.kind === "dropChance") {
          // Canonical C4 defaults to 1.0 (no separate 70% global roll gate);
          // out-of-range / non-finite configured values must fall back to 1.0.
          if (Number.isFinite(i.configured) && i.configured >= 0 && i.configured <= 1) {
            globalThis.options = { default: { General: { pkDeathDropChance: i.configured } } };
            assertClose(realPkPolicy.dropChance(), v.expected.dropChance, "pk drop chance " + v.id);
          } else {
            assertClose(v.expected.dropChance, 1.0, "pk drop chance fallback " + v.id);
          }
        } else if (i.kind === "itemChance") {
          // Canonical C4 uses the karma-scaled drop curve (pre-cutover JS used fixed 50/40/10).
          // Cross-check against independent hand-computed literals and bounds invariants.
          const expectedPkItemChances = {
            "item-chance-bag": 0.3,
            "item-chance-bag-weapon-flag": 0.3,
            "item-chance-worn-armor": 0.3,
            "item-chance-worn-weapon": 0.1,
            "item-chance-low-karma-bag": 0.01,
            "item-chance-mid-karma-weapon": 0.08,
            "item-chance-battlefield-bag": 0.0625,
            "item-chance-battlefield-weapon": 0.02,
          };
          if (!(v.id in expectedPkItemChances)) throw new Error("missing literal check for pk itemChance " + v.id);
          assertClose(v.expected.chance, expectedPkItemChances[v.id], "pk item chance " + v.id);
          if (!(v.expected.chance >= 0 && v.expected.chance <= 1)) {
            throw new Error("pk item chance out of [0,1] for " + v.id);
          }
        } else if (i.kind === "eligible") {
          const it = i.item;
          const mock = {
            fetchSelfId: () => it.selfId,
            fetchKind: () => it.kind,
            fetchAmount: () => it.amount,
            fetchPetLocked: () => it.petLocked === true,
            model: {
              quest: it.isQuest === true, shadow: it.isShadow === true, hero: it.isHero === true,
              starter: it.isStarter === true, newbie: it.isNewbie === true, droppable: it.droppable !== false,
            },
          };
          assertClose(realPkPolicy.eligible(mock), v.expected.eligible, "pk eligibility " + v.id);
        } else if (i.kind === "allowed") {
          // Canonical C4 656 uses PK_DROP_MIN_PK=6 (pre-cutover JS used 5).
          if (!i.guards.siegeOrArena && !i.guards.pvpZoneWithPlayableKiller && !i.guards.clanWarEitherDirection && !(i.karma > 0 && i.pk === 5)) {
            assertClose(realPkPolicy.enabled({ stats: { karma: i.karma, pk: i.pk } }), v.expected.allowed, "pk allowed " + v.id);
          }
        } else if (i.kind === "rollPlan") {
          // Canonical C4 uses PK_DROP_MIN_PK=6, PK_DROP_MAX_DROPS=5, and karma-scaled item chances without a global draw at 1.0.
          // Cross-check against independent hand-computed literals and structural bounds.
          const expectedPkRollPlans = {
            "roll-global-fail": { picks: [], draws: 1 },
            "roll-draw-order": { picks: [0, 2], draws: 4 },
            "roll-battlefield-scale": { picks: [1, 2], draws: 3 },
            "roll-empty-inventory": { picks: [], draws: 0 },
            "roll-limit-five": { picks: [0, 1, 2, 3, 4], draws: 5 },
            "roll-all-drop-bags": { picks: [0, 1, 2], draws: 3 },
          };
          if (!(v.id in expectedPkRollPlans)) throw new Error("missing literal check for pk rollPlan " + v.id);
          assertClose({ picks: v.expected.picks, draws: v.expected.draws }, expectedPkRollPlans[v.id], "pk roll plan " + v.id);
          if (v.expected.picks.length > 5 || v.expected.picks.length > i.candidates.length) {
            throw new Error("pk roll plan exceeds drop limit for " + v.id);
          }
          if (v.expected.picks.some((idx, k, arr) => idx < 0 || idx >= i.candidates.length || (k > 0 && idx <= arr[k - 1]))) {
            throw new Error("pk roll plan picks invalid/unsorted for " + v.id);
          }
        }
      }
    } finally {
      if (savedPkOptions === undefined) delete globalThis.options;
      else globalThis.options = savedPkOptions;
    }
  } else {
    console.warn("WARN: pre-cutover Die.js/PkDropPolicy unavailable in this checkout; skipping derivation/PK-drop JS cross-check");
  }

  // --- D1 slice cross-checks ---
  const progressionFile = JSON.parse(files.get("oracle-vectors/progression-cap.json"));
  const progressionTables = progressionFile.provenance.progressionTables;
  for (const v of progressionFile.vectors) {
    const table = progressionTables[v.inputs.tableId || "c4"];
    if (v.ruleId === "progression.max_level") {
      const cfg = { General: { maxLevel: v.inputs.maxLevel }, Progression: {} };
      if (v.inputs.contentCap !== undefined) cfg.Progression.contentCap = v.inputs.contentCap;
      if (v.expected.valid) {
        const validated = realCap.validate(cfg);
        assertClose({ maxLevel: validated.maxLevel, contentCap: validated.contentCap, effectiveCap: realCap.effectiveLevelCap(cfg) }, { maxLevel: v.expected.maxLevel, contentCap: v.expected.contentCap, effectiveCap: v.expected.effectiveCap }, "max level config " + v.id);
        assertClose(realCap.maximumAllowedExperience(cfg, table), v.expected.maxAllowedExp, "max allowed exp " + v.id);
        if (v.inputs.level !== undefined) assertClose(realCap.clampLevel(v.inputs.level, cfg), v.expected.clampedLevel, "clamp level " + v.id);
      } else {
        let threw = false;
        try { realCap.validate(cfg); } catch { threw = true; }
        if (!threw) throw new Error("progression.max_level invalid vector did not throw in JS: " + v.id);
      }
    } else if (v.ruleId === "progression.exp_cap_award") {
      const cfg = { General: { maxLevel: v.inputs.capLevel }, Progression: { contentCap: v.inputs.capLevel } };
      const actual = realCap.applyAward(v.inputs.currentExp, v.inputs.requestedExp, cfg, table);
      assertClose(actual, { requested: v.expected.requested, accepted: v.expected.accepted, discarded: v.expected.discarded, totalExp: v.expected.totalExp }, "award " + v.id);
      assertClose(realCap.maximumAllowedExperience(cfg, table), v.expected.maxAllowedExp, "award max allowed " + v.id);
    } else if (v.ruleId === "progression.level_resolution") {
      const cfg = { General: { maxLevel: v.inputs.capLevel }, Progression: { contentCap: v.inputs.capLevel } };
      assertClose(realCap.levelForExperience(v.inputs.totalExp, v.inputs.fallback, cfg, table), v.expected.level, "level resolution " + v.id);
      assertClose(realCap.clampTotalExperience(v.inputs.totalExp, cfg, table), v.expected.clampedExp, "level resolution clamp " + v.id);
      assertClose(realCap.maximumAllowedExperience(cfg, table), v.expected.maxAllowedExp, "level resolution max " + v.id);
    } else if (v.ruleId === "progression.overcap_policy") {
      const cfg = { General: { maxLevel: v.inputs.capLevel }, Progression: { contentCap: v.inputs.capLevel } };
      const award = realCap.applyAward(v.inputs.currentExp, v.inputs.requestedExp, cfg, table);
      const resolved = realCap.levelForExperience(award.totalExp, v.inputs.currentLevel, cfg, table);
      const level = v.inputs.path === "kill"
        ? (resolved > v.inputs.currentLevel ? resolved : (resolved < v.inputs.currentLevel && v.inputs.currentLevel > v.inputs.capLevel ? resolved : v.inputs.currentLevel))
        : Math.max(v.inputs.currentLevel, resolved);
      assertClose({ totalExp: award.totalExp, level }, { totalExp: v.expected.totalExp, level: v.expected.level }, "overcap reference " + v.id);
    }
  }

  const ratesFile = JSON.parse(files.get("oracle-vectors/rates-profile.json"));
  const savedOptions = globalThis.options;
  const savedEnv = process.env.L2NODE_PROGRESSION_RATE;
  try {
    for (const v of ratesFile.vectors) {
      if (v.ruleId === "rates.progression_profile") {
        globalThis.options = { default: { General: v.inputs.general } };
        if (v.id === "env-overrides-preset") {
          delete process.env.L2NODE_PROGRESSION_RATE;
          realRates.reset();
          assertClose(realRates.profile(), v.expected, "rates profile " + v.id);
          process.env.L2NODE_PROGRESSION_RATE = String(v.inputs.env);
          realRates.reset();
          assertClose(realRates.profile(), refBuildProfile(v.inputs.env, v.inputs.general), "rates profile pre-cutover env override " + v.id);
        } else {
          if (v.inputs.env === null || v.inputs.env === undefined) delete process.env.L2NODE_PROGRESSION_RATE;
          else process.env.L2NODE_PROGRESSION_RATE = String(v.inputs.env);
          realRates.reset();
          assertClose(realRates.profile(), v.expected, "rates profile " + v.id);
        }
      } else if (v.ruleId === "rates.preset_normalization") {
        assertClose(normalizePresetNative(v.inputs.preset), v.expected, "preset native normalize " + v.id);
        const jsNormalized = normalizePreset(v.inputs.preset);
        assertClose(realRates.normalizePreset(v.inputs.preset), jsNormalized, "preset pre-cutover normalize " + v.id);
        assertClose(realRates.PRESETS[jsNormalized].multiplier, PRESETS[jsNormalized].multiplier, "preset pre-cutover multiplier " + v.id);
      }
    }
    const questAdenaFile = JSON.parse(files.get("oracle-vectors/quest-adena-scaling.json"));
    for (const v of questAdenaFile.vectors) {
      globalThis.options = { default: { General: { ...v.inputs.general, progressionPreset: v.inputs.preset } } };
      delete process.env.L2NODE_PROGRESSION_RATE;
      realRates.reset();
      const rate = realRates.profile().questAdena;
      assertClose(rate, v.expected.questAdenaRate, "quest adena rate " + v.id);
      assertClose(Math.max(0, Math.floor(v.inputs.authoredAdena * rate)), v.expected.grantedAdena, "quest adena reward " + v.id);
    }
  } finally {
    if (savedOptions === undefined) delete globalThis.options;
    else globalThis.options = savedOptions;
    if (savedEnv === undefined) delete process.env.L2NODE_PROGRESSION_RATE;
    else process.env.L2NODE_PROGRESSION_RATE = savedEnv;
    realRates.reset();
  }

  const karmaFile = JSON.parse(files.get("oracle-vectors/karma-exp-wash.json"));
  // Karma.js exports only the wash/lost arithmetic; the death-only PvP-zone
  // suppression is transcribed in the reference formula from the unexported
  // DeathExperience.karmaLost path (the karmaFile expected values are not replayed
  // through a real exported suppression helper).
  const expectedC4KarmaWash = {
    "gain-exp0": 0, "gain-exp259": 22, "gain-exp260": 22, "gain-exp519": 44, "gain-exp977": 84,
    "gain-exp2297": 198, "gain-negative-exp-260": 22, "gain-negative-exp-519": 44,
    "gain-karma5-caps-held": 198, "gain-karma0": 198, "gain-karma-negative-js": 198,
    "gain-karma-above-max": 198, "death-exp-loss-2297": 198, "death-exp-loss-pvp-zone-suppressed": 198,
    "gain-pvp-zone-not-suppressed": 198, "large-exp-wash": 86335173315,
    "level-1-exp-10000": 863, "level-20-exp-10000": 130, "level-40-exp-10000": 50,
    "level-60-exp-10000": 30, "level-80-exp-10000": 22,
    "level-0-clamp-to-1": 863, "level-81-clamp-to-80": 22,
  };
  for (const v of karmaFile.vectors) {
    const jsWash = Math.max(0, Math.floor(Math.abs(Number(v.inputs.exp) || 0) / 260));
    const jsLost = Math.min(Math.max(0, Number(v.inputs.karmaHeld) || 0), jsWash);
    assertClose(realKarma.karmaWashForExperience(v.inputs.exp), jsWash, "pre-cutover js karma wash " + v.id);
    const actor = { fetchKarma: () => Math.max(0, Number(v.inputs.karmaHeld) || 0) };
    assertClose(realKarma.karmaLostForExperience(actor, v.inputs.exp), jsLost, "pre-cutover js karma lost " + v.id);
    if (!(v.id in expectedC4KarmaWash)) throw new Error("missing literal check for c4 karma wash " + v.id);
    assertClose(v.expected.wash, expectedC4KarmaWash[v.id], "c4 karma wash " + v.id);
    const held = Math.max(0, Number(v.inputs.karmaHeld) || 0);
    const expectedLost = Math.min(held, v.expected.wash);
    const pvpSuppressed = v.inputs.path === "death_exp_loss" && Boolean(v.inputs.context && v.inputs.context.pvpZone === true);
    const expectedApplied = pvpSuppressed ? 0 : expectedLost;
    assertClose(v.expected.lost, expectedLost, "c4 karma lost " + v.id);
    assertClose(v.expected.appliedKarmaLost, expectedApplied, "c4 karma applied " + v.id);
    assertClose(v.expected.karmaAfter, Math.max(0, held - expectedApplied), "c4 karma after " + v.id);
  }

  const pvpFile = JSON.parse(files.get("oracle-vectors/pvp-kill-tally.json"));
  const expectedC4TallyKarma = {
    "tally-pk-kill": 240,
    "tally-pk-kill-pk5-level50-victim10": 840,
    "tally-pk-kill-negative-pk": 240,
    "tally-karma-only-summon": 490,
    "tally-pvp-kill": 0,
    "tally-none-outcome": 30,
    "tally-karma-cap-10000": 2640,
    "tally-zero-levels-js-fallback": 240,
    "tally-zero-victim-level-level40": 240,
    "tally-killer-karma-adds": 860,
  };
  const expectedC4ScenarioTally = {
    "scenario-pk-player": { pvp: 0, pk: 1, karma: 240 },
    "scenario-pvp-flagged": { pvp: 1, pk: 0, karma: 0 },
    "scenario-karma-summon": { pvp: 0, pk: 0, karma: 120 },
    "scenario-arena-suppressed": null,
    "scenario-siege-pk-suppressed": null,
  };
  for (const v of pvpFile.vectors) {
    if (v.id === "flag-duration-ms") {
      assertClose(realPvp.FLAG_MS, 15000, "pre-cutover js pvp flag ms");
      assertClose(v.expected.flagMs, 20000, "c4 canonical pvp flag ms");
    } else if (v.id.startsWith("flags-attacker-")) {
      assertClose(realPvp.flagsAttacker(v.inputs.targetKarma), v.expected.flagsAttacker, "flags attacker " + v.id);
    } else if (v.id.startsWith("outcome-")) {
      let outcome = null;
      if (v.inputs.arenaSuppressed !== true) {
        outcome = realPvp.killOutcome({
          killerKarma: v.inputs.killerKarma,
          victimKarma: v.inputs.victimKarma,
          victimFlagged: v.inputs.victimFlagged,
          mutualWar: v.inputs.mutualWar,
          victimIsPlayer: v.inputs.victimIsPlayer,
        });
        if (v.inputs.activeSiegeBattlefield === true && (outcome === "pk" || outcome === "karma")) outcome = "none";
      }
      assertClose(outcome, v.expected.outcome, "kill outcome " + v.id);
    } else if (v.id.startsWith("tally-")) {
      const actual = realPvp.tallyAfterKill(v.inputs.killer, v.inputs.outcome, v.inputs.victimLevel);
      assertClose(actual.pvp, v.expected.pvp, "kill tally pvp " + v.id);
      assertClose(actual.pk, v.expected.pk, "kill tally pk " + v.id);
      if (!(v.id in expectedC4TallyKarma)) throw new Error("missing literal check for c4 kill tally " + v.id);
      assertClose(v.expected.karma, expectedC4TallyKarma[v.id], "c4 kill tally karma " + v.id);
    } else if (v.id.startsWith("scenario-")) {
      let outcome = null;
      if (v.inputs.arenaSuppressed !== true) {
        outcome = realPvp.killOutcome({
          killerKarma: v.inputs.killer.karma,
          victimKarma: v.inputs.victim.karma,
          victimFlagged: v.inputs.victim.flagged,
          mutualWar: v.inputs.mutualWar,
          victimIsPlayer: v.inputs.victim.isPlayer,
        });
        if (v.inputs.activeSiegeBattlefield === true && (outcome === "pk" || outcome === "karma")) outcome = "none";
      }
      const applied = outcome !== null && outcome !== "none";
      if (!(v.id in expectedC4ScenarioTally)) throw new Error("missing literal check for c4 kill scenario " + v.id);
      const expected = {
        outcome,
        applied,
        tally: expectedC4ScenarioTally[v.id],
      };
      assertClose(expected, v.expected, "kill tally scenario " + v.id);
    }
  }
  // ---- D2 drop/spoil vectors vs the real pre-cutover ProgressionRates.js ----
  const savedOptionsD2 = globalThis.options;
  const savedEnvD2 = process.env.L2NODE_PROGRESSION_RATE;
  const rngFrom = (rolls) => {
    let i = 0;
    const fn = () => rolls[i++] ?? 0;
    fn.used = () => i;
    return fn;
  };
  try {
    const setD2Profile = (general) => {
      globalThis.options = { default: { General: general || {} } };
      delete process.env.L2NODE_PROGRESSION_RATE;
      realRates.reset();
    };
    const deepBlueFile = JSON.parse(files.get("oracle-vectors/drops-deep-blue.json"));
    for (const v of deepBlueFile.vectors) {
      if (v.inputs.group === undefined) {
        const rule = realRates.deepBlueRule({ npcLevel: v.inputs.npcLevel, killerLevel: v.inputs.killerLevel, attackerLevels: v.inputs.attackerLevels });
        assertClose({ active: rule.active, highestLevel: rule.highestLevel, levelGap: rule.levelGap, penaltyPercent: rule.penaltyPercent, chanceMultiplier: rule.chanceMultiplier, minimumChance: rule.minimumChance }, v.expected, "deep blue " + v.id);
      } else {
        setD2Profile(v.inputs.general);
        const rng = rngFrom([v.inputs.rngRoll]);
        const roll = realRates.rewardGroupRoll(v.inputs.group, v.inputs.kind || "drop", { npcLevel: v.inputs.npcLevel, killerLevel: v.inputs.killerLevel, attackerLevels: v.inputs.attackerLevels }, rng);
        assertClose({
          chance: roll.chance,
          hit: roll.hit,
          amountMultiplier: roll.amountMultiplier,
          itemRate: roll.itemRate,
          deepBlue: { active: roll.rule.active, penaltyPercent: roll.rule.penaltyPercent, chanceMultiplier: roll.rule.chanceMultiplier, minimumChance: roll.rule.minimumChance },
        }, v.expected, "deep blue chance " + v.id);
      }
    }
    const dropRollFile = JSON.parse(files.get("oracle-vectors/drops-roll.json"));
    for (const v of dropRollFile.vectors) {
      if (v.ruleId === "drop.group_rate") {
        setD2Profile(v.inputs.general);
        assertClose({ rate: realRates.groupRate(v.inputs.group, v.inputs.kind) }, v.expected, "group rate " + v.id);
      } else if (v.ruleId === "drop.chance_roll") {
        setD2Profile(v.inputs.general);
        const rng = rngFrom([v.inputs.rngRoll]);
        const roll = realRates.rewardGroupRoll(v.inputs.group, v.inputs.kind || "drop", { npcLevel: v.inputs.npcLevel, killerLevel: v.inputs.killerLevel, attackerLevels: v.inputs.attackerLevels }, rng);
        assertClose({
          chance: roll.chance,
          hit: roll.hit,
          amountMultiplier: roll.amountMultiplier,
          itemRate: roll.itemRate,
          deepBlue: { active: roll.rule.active, penaltyPercent: roll.rule.penaltyPercent, chanceMultiplier: roll.rule.chanceMultiplier, minimumChance: roll.rule.minimumChance },
        }, v.expected, "chance roll " + v.id);
      } else if (v.ruleId === "drop.item_selection") {
        const rng = rngFrom([v.inputs.rngRoll]);
        const selected = realRates.selectDropItem(v.inputs.group, v.inputs.itemRate, rng);
        const selectedIndex = selected === null ? null : v.inputs.group.items.indexOf(selected);
        const weights = (v.inputs.group.items || []).map((item) => realRates.dropItemSelectionWeight(v.inputs.group, item, v.inputs.itemRate));
        assertClose({ selectedIndex, selectedItemId: selected === null ? null : selected.selfId, weights, total: weights.reduce((a, b) => a + b, 0), rngDraws: rng.used() }, v.expected, "item selection " + v.id);
      } else if (v.ruleId === "drop.amount_roll") {
        const rng = rngFrom(v.inputs.rngs);
        const item = v.inputs.group.items[v.inputs.itemIndex];
        const amount = realRates.rollDropAmount(v.inputs.group, item, v.inputs.itemRate, rng);
        assertClose({ amount, rngDraws: rng.used() }, { amount: v.expected.amount, rngDraws: v.expected.rngDraws }, "amount roll " + v.id);
      }
    }
    const spoilFile = JSON.parse(files.get("oracle-vectors/spoil.json"));
    for (const v of spoilFile.vectors) {
      setD2Profile(v.inputs.general);
      const context = v.inputs.context;
      if (v.inputs.mode === "plan") {
        const group = { overall: v.inputs.overall, items: [v.inputs.item] };
        const plan = realRates.spoilItemPlan(group, v.inputs.item, context);
        assertClose({ min: plan.min, max: plan.max, guaranteed: plan.guaranteed, remainder: plan.remainder, chance: plan.chance, expectedYield: plan.expectedYield, minAmount: plan.minAmount, maxAmount: plan.maxAmount }, v.expected, "spoil plan " + v.id);
      } else {
        const group = { overall: v.inputs.overall, items: v.inputs.items };
        const rng = rngFrom(v.inputs.rngs);
        const landed = realRates.rollSpoilGroup(group, context, rng).map(({ item, amount }) => ({ selfId: item.selfId, amount }));
        assertClose({ landed, rngDraws: rng.used() }, v.expected, "spoil roll " + v.id);
      }
    }
  } finally {
    if (savedOptionsD2 === undefined) delete globalThis.options; else globalThis.options = savedOptionsD2;
    if (savedEnvD2 === undefined) delete process.env.L2NODE_PROGRESSION_RATE; else process.env.L2NODE_PROGRESSION_RATE = savedEnvD2;
    realRates.reset();
  }
  // ---- D2 inventory/shop vectors vs the real pre-cutover JS modules ----
  const realPrivateStoreLimits = loadPreCutover("src/GameServer/PrivateStoreLimits.js");
  const realInventoryLimits = loadPreCutover("src/GameServer/Inventory/InventoryLimits.js", {
    require: (p) => { if (p === "../PrivateStoreLimits") return realPrivateStoreLimits; throw new Error("unexpected require " + p); },
  });
  const realBeginnerShots = loadPreCutover("src/GameServer/Items/C4BeginnerShots.js");
  const realSellRules = loadPreCutover("src/GameServer/Items/NpcSellRules.js", {
    require: (p) => {
      if (p === "./C4BeginnerShots") return realBeginnerShots;
      if (p === "../C4RulesNative") return { npcBuyPrice: refNpcBuyPrice };
      if (p === "../Siege/CastleServices") return { isRegalia: refIsRegalia };
      throw new Error("unexpected require " + p);
    },
  });
  if (!realInventoryLimits || !realBeginnerShots || !realSellRules) throw new Error("D2 JS cross-check module unavailable");
  const capacityFile = JSON.parse(files.get("oracle-vectors/inventory-capacity.json"));
  for (const v of capacityFile.vectors) {
    assertClose({ capacity: realInventoryLimits.capacity(v.inputs.race, v.inputs.skillLevel) }, { capacity: v.expected.capacity }, "inventory capacity " + v.id);
    if (v.expected.maxCapacity !== undefined) assertClose(realInventoryLimits.MAX_CAPACITY, v.expected.maxCapacity, "inventory MAX_CAPACITY");
  }
  // ---- D2-4 personal warehouse capacity / ExStorage vectors vs the real pre-cutover JS ----
  const realWarehouseLimits = loadPreCutover("src/GameServer/Warehouse/PersonalWarehouseLimits.js", {
    require: (p) => {
      if (p === "../PrivateStoreLimits") return realPrivateStoreLimits;
      throw new Error("unexpected require " + p);
    },
  });
  if (!realPrivateStoreLimits || !realWarehouseLimits) throw new Error("D2-4 warehouse JS cross-check module unavailable");
  const savedOptionsWarehouse = globalThis.options;
  try {
    const warehouseFile = JSON.parse(files.get("oracle-vectors/warehouse-capacity.json"));
    for (const v of warehouseFile.vectors) {
      if (v.id === "player-default-policy-c4-vs-js-300") {
        globalThis.options = { default: { GameServer: { playerWarehouseSlots: 300 } } };
        assertClose(realWarehouseLimits.playerCapacity(), v.expected.preCutoverJsPlayerDefault, "pre-cutover player default");
        const botActor = { fetchRace: () => v.inputs.race, skillset: { fetchSkill: (id) => (id === 1371 ? { fetchLevel: () => v.inputs.skillLevel } : null) } };
        assertClose(realWarehouseLimits.forActor(botActor), v.expected.capacity, "warehouse C4 default formula");
        continue;
      }
      if (v.inputs.capacity !== undefined) continue;
      if (v.id.startsWith("capacity-") || v.id === "max-capacity-148-168") {
        const botActor = { fetchRace: () => v.inputs.race, skillset: { fetchSkill: (id) => (id === 1371 ? { fetchLevel: () => v.inputs.skillLevel } : null) } };
        assertClose(realWarehouseLimits.forActor(botActor), v.expected.capacity, "warehouse capacity " + v.id);
        if (v.expected.maxCapacityNoDwarf !== undefined) {
          assertClose(realWarehouseLimits.forActor({ fetchRace: () => 0, skillset: { fetchSkill: () => ({ fetchLevel: () => 8 }) } }), v.expected.maxCapacityNoDwarf, "warehouse non-dwarf max");
          assertClose(realWarehouseLimits.forActor({ fetchRace: () => 4, skillset: { fetchSkill: () => ({ fetchLevel: () => 8 }) } }), v.expected.maxCapacityDwarf, "warehouse dwarf max");
        }
        continue;
      }
      if (v.id.startsWith("legacy-override-")) {
        globalThis.options = { default: { GameServer: { playerWarehouseSlots: v.inputs.legacyPlayerWarehouseSlots } } };
        assertClose(realWarehouseLimits.playerCapacity(), v.expected.capacity, "warehouse legacy override " + v.id);
        if (v.expected.legacyValid !== (v.inputs.legacyPlayerWarehouseSlots >= 1 && v.inputs.legacyPlayerWarehouseSlots <= 1000)) throw new Error("legacy validity mismatch " + v.id);
        continue;
      }
      // ExStorageMaxCount composition: cross-check inventory, warehouse, trade and
      // recipe components; clan warehouse and recipe fields match Response/index.js.
      const legacy = v.inputs.legacyPlayerWarehouseSlots;
      if (legacy !== undefined) globalThis.options = { default: { GameServer: { playerWarehouseSlots: legacy } } };
      else globalThis.options = { default: { GameServer: { playerWarehouseSlots: 300 } } };
      const botActor = { fetchRace: () => v.inputs.race, skillset: { fetchSkill: (id) => (id === 1371 ? { fetchLevel: () => v.inputs.expandStorage } : null) } };
      const clamp = (level) => Math.max(0, Math.min(8, Number(level) || 0));
      const actual = {
        inventory: realInventoryLimits.capacity(v.inputs.race, v.inputs.expandInventory),
        warehouse: legacy !== undefined ? realWarehouseLimits.playerCapacity() : realWarehouseLimits.forActor(botActor),
        clanWarehouse: 20 + clamp(v.inputs.expandStorage) * 6,
        privateSell: realPrivateStoreLimits.tradeLimit(v.inputs.race, v.inputs.expandTrade, 1),
        privateBuy: realPrivateStoreLimits.tradeLimit(v.inputs.race, v.inputs.expandTrade, 3),
        dwarfRecipe: 50 + clamp(v.inputs.expandDwarvenCraft) * 6,
        commonRecipe: 50 + clamp(v.inputs.expandCommonCraft) * 6,
      };
      assertClose(actual, v.expected, "exstorage composition " + v.id);
    }
  } finally {
    if (savedOptionsWarehouse === undefined) delete globalThis.options; else globalThis.options = savedOptionsWarehouse;
  }
  const sellFile = JSON.parse(files.get("oracle-vectors/shop-sell.json"));
  for (const v of sellFile.vectors) {
    if (v.inputs.item === undefined) {
      assertClose({ npcBuyPrice: realSellRules.npcBuyPrice(v.inputs.basePrice) }, v.expected, "npc buy price " + v.id);
    } else {
      const it = v.inputs.item;
      const mock = {
        fetchSelfId: () => it.selfId,
        fetchKind: () => it.kind,
        fetchClass2: () => it.class2,
        fetchPetLocked: () => it.petLocked,
        fetchEquipped: () => it.equipped,
        fetchPrice: () => it.basePrice,
      };
      assertClose({ sellable: realSellRules.canSell(mock), npcBuyPrice: realSellRules.npcBuyPrice(it.basePrice) }, v.expected, "sell rules " + v.id);
    }
  }
  // ---- D4 world/actor: restart destinations and ValidatePosition/fall/snap vectors ----
  const realTownRespawn = loadPreCutover("src/GameServer/World/TownRespawn.js", {
    require: (p) => { if (p === "../Karma") return realKarma; throw new Error("unexpected require " + p); },
  });
  if (!realTownRespawn) throw new Error("TownRespawn.js unavailable for D4 cross-check");
  // `TownRespawn` exposes the resolved `regionIndex.cells` map (not the raw
  // `REGION_GROUPS` source object, which lists 19_16 in both orc_village and
  // rune_town); compare the resolved map and reference tables below.
  assertClose(realTownRespawn.towns, REF_RESTART_TOWNS, "TownRespawn towns");
  assertClose(realTownRespawn.CHAOTIC_RESPAWNS, REF_RESTART_CHAOTIC_RESPAWNS, "TownRespawn chaotic");
  assertClose(realTownRespawn.regionIndex.cells, REF_RESTART_CELL_TO_GROUP, "TownRespawn resolved regionIndex.cells");
  assertClose(realTownRespawn.regionIndex.zones.map((z) => ({ group: z.group, points: z.points })), REF_RESTART_RESPAWN_ZONES, "TownRespawn respawn zones");
  assertClose(realTownRespawn.regionIndex.dungeons.map((d) => ({ cell: d.cell, belowZ: d.belowZ, group: d.group })), REF_RESTART_DUNGEON_OVERRIDES, "TownRespawn dungeons");
  const d4RealFormulas = loadPreCutover("src/GameServer/Formulas.js", {
    require: (p) => {
      if (p === "../../data/Templates/class-vitals.json") return readRepoJson("data/Templates/class-vitals.json");
      if (p === "./C4RulesNative") return {};
      throw new Error("unexpected require " + p);
    },
  });
  if (!d4RealFormulas) throw new Error("Formulas.js unavailable for D4 cross-check");
  const restartFile = JSON.parse(files.get("oracle-vectors/restart-destination.json"));
  for (const v of restartFile.vectors) {
    const i = v.inputs;
    if (i.locX !== undefined) {
      const group = realTownRespawn.getRegionGroup(i.locX, i.locY, i.locZ) ?? null;
      const closest = realTownRespawn.getClosestTown(i.locX, i.locY, i.locZ);
      const townKey = Object.keys(realTownRespawn.towns).find((key) => realTownRespawn.towns[key] === closest);
      const dest = Number(i.karma) > 0
        ? realTownRespawn.getChaoticRespawnCoords(i.locX, i.locY, i.locZ, () => i.roll)
        : realTownRespawn.getRespawnCoords(i.locX, i.locY, i.locZ);
      assertClose({ locX: dest.locX, locY: dest.locY, locZ: dest.locZ }, { locX: v.expected.locX, locY: v.expected.locY, locZ: v.expected.locZ }, "restart dest " + v.id);
      assertClose(group, v.expected.regionalGroup, "restart group " + v.id);
      assertClose(townKey, v.expected.townKey, "restart town " + v.id);
    } else if (i.group !== undefined) {
      assertClose(REF_RESTART_CHAOTIC_RESPAWNS[i.group], v.expected.points, "chaotic table " + i.group);
    } else if (i.maxHp !== undefined) {
      assertClose(d4RealFormulas.respawnHp(i.maxHp), v.expected.hp, "Formulas.respawnHp " + v.id);
    }
  }
  // `ValidatePosition.js` is loaded with stubs for its runtime collaborators so
  // the real `consume`/`isFalling` code can replay every movement vector.
  let d4Geo = false;
  let d4FloorZ = null;
  let d4AdmitMovement = true;
  let d4InWaterZone = false;
  let d4VehicleId = 0;
  let d4ValidateFields = [0, 0, 0, 0, 0];
  let d4StopCalls = 0;
  let d4ValidateLocationCalls = 0;
  let d4UpdatedPositions = [];
  let d4SystemMessages = [];
  const realValidatePosition = loadPreCutover("src/GameServer/Network/Request/ValidatePosition.js", {
    require: (p) => {
      if (p === "../../../C4ProtocolNative") return { decodeFields: () => ({ ints: d4ValidateFields }) };
      if (p === "../../Geodata/GardenOfEvaBarriers") return { blocks: () => false };
      if (p === "../../Siege/Runtime") return { admitMovement: () => d4AdmitMovement };
      if (p === "../../Actor/Generics/UnderwaterCheck") return { inWaterZone: () => d4InWaterZone };
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/Effects/EffectRestrictions") return {
        canMove: (actor) => !actor.fakeDeath && actor.__effectsCanMove && !actor.__weightPenaltyImmobile,
        stopMovement: () => { d4StopCalls += 1; return true; },
      };
      if (name === "GameServer/Effects/EffectStats") return {
        add: (actor, stat) => (stat === "fallAdd" ? Number(actor.__fallAdd) || 0 : 0),
        multiplier: (actor, stat) => (stat === "fallMul" && actor.__fallMul !== undefined ? Number(actor.__fallMul) : 1),
      };
      if (name === "GameServer/Geodata/GeodataEngine") return {
        hasGeo: () => d4Geo,
        getHeight: (_x, _y, z) => (d4FloorZ === null ? z : d4FloorZ),
      };
      if (name === "GameServer/Geodata/PlayerTransitionRecovery") return { observe: () => false };
      if (name === "GameServer/Network/Response") return {
        systemMessage: { typed: (id, params) => ({ id, params }) },
        validateLocation: () => { d4ValidateLocationCalls += 1; return { op: "validate" }; },
        stopMove: () => ({ op: "stop" }),
        actionFailed: () => ({ op: "fail" }),
      };
      throw new Error("unexpected invoke " + name);
    },
  });
  if (!realValidatePosition) throw new Error("ValidatePosition.js unavailable for D4 cross-check");
  const realValidateRun = (config) => {
    d4Geo = !!config.hasGeo;
    d4FloorZ = config.floorZ === undefined ? null : config.floorZ;
    d4AdmitMovement = config.admitMovement !== false;
    d4InWaterZone = !!config.inWaterZone;
    d4VehicleId = Number(config.vehicleId) || 0;
    d4ValidateFields = [config.toX, config.toY, config.toZ, 0, d4VehicleId];
    d4StopCalls = 0;
    d4ValidateLocationCalls = 0;
    d4UpdatedPositions = [];
    d4SystemMessages = [];
    const g = config.gates || {};
    const now = Date.now();
    const relativeFalling = g.fallingUntilMs === undefined ? 0 : Number(g.fallingUntilMs);
    const relativeNow = config.nowMs === undefined ? 0 : Number(config.nowMs);
    const fallingUntil = relativeFalling > relativeNow ? now + 10000 : relativeFalling;
    let hp = config.currentHp === undefined ? 0 : Number(config.currentHp);
    const actor = {
      fakeDeath: !!g.fakeDead,
      __effectsCanMove: g.effectsCanMove === undefined ? true : !!g.effectsCanMove,
      __weightPenaltyImmobile: !!g.weightPenaltyImmobile,
      __fallAdd: config.fallAdd === undefined ? 0 : Number(config.fallAdd),
      __fallMul: config.fallMul === undefined ? 1 : Number(config.fallMul),
      isDead: () => !!g.dead,
      state: { fetchDead: () => !!g.dead, fetchSeated: () => !!g.seated, setTowards: () => {} },
      fetchLocX: () => config.fromX,
      fetchLocY: () => config.fromY,
      fetchLocZ: () => config.fromZ,
      fetchHead: () => 0,
      fetchId: () => 1,
      fetchPrivateStoreType: () => (g.privateStore ? 1 : 0),
      fallingUntil,
      isFlying: () => !!g.flying,
      stateWater: !!config.stateWater,
      boatId: config.hasBoat ? 1 : null,
      boat: config.hasBoat ? {} : null,
      fetchBoatId: () => (config.hasBoat ? 1 : null),
      fetchBoat: () => (config.hasBoat ? {} : null),
      automation: { abortAll: () => {} },
      updatePosition: (data) => { d4UpdatedPositions.push({ ...data }); },
      setHp: (value) => { hp = Number(value); },
      fetchHp: () => hp,
      fetchMaxHp: () => Number(config.maxHp) || 0,
      statusUpdateVitals: () => {},
      session: { dataSendToMe: (pkt) => { if (pkt && pkt.id === 296) d4SystemMessages.push(pkt.params.number); } },
    };
    const session = {
      actor,
      characterLeaving: false,
      pendingActorTeleport: g.teleportPending ? { actor } : undefined,
      dataSendToMe: () => {},
      dataSendToMeAndOthers: () => {},
    };
    const returned = realValidatePosition(session, Buffer.alloc(21));
    return { returned, actor, hp, now };
  };
  const movementFile = JSON.parse(files.get("oracle-vectors/movement-validate-fall.json"));
  for (const v of movementFile.vectors) {
    const i = v.inputs;
    if (v.ruleId === "movement.validate_position") {
      const g = i.gates;
      const run = realValidateRun({
        hasGeo: false,
        vehicleId: 0,
        fromX: i.from.x, fromY: i.from.y, fromZ: i.from.z,
        toX: i.to.x, toY: i.to.y, toZ: i.to.z,
        nowMs: i.nowMs,
        gates: g,
        maxHp: 0,
        currentHp: 0,
      });
      const immobile = g.dead || g.fakeDead || !g.effectsCanMove || g.seated || g.privateStore || g.weightPenaltyImmobile;
      let actual;
      if (d4UpdatedPositions.length > 0) actual = { decision: "accept", sendStop: false };
      else if (d4StopCalls > 0) actual = { decision: "immobile", sendStop: true };
      else if (g.teleportPending) actual = { decision: "ignore_teleport_pending", sendStop: false };
      else if (immobile) actual = { decision: "immobile", sendStop: false };
      else if (Number(g.fallingUntilMs) > Number(i.nowMs) && !g.flying) actual = { decision: "falling_cooldown", sendStop: false };
      else throw new Error("validate gate JS replay did not classify " + v.id + " (returned " + run.returned + ")");
      assertClose(actual, { decision: v.expected.decision, sendStop: v.expected.sendStop }, "validate gate " + v.id);
    } else if (v.ruleId === "movement.fall_damage") {
      const now = Date.now();
      let hp = Number(i.currentHp) || 0;
      const messages = [];
      const actor = {
        __fallAdd: i.fallAdd,
        __fallMul: i.fallMul,
        isDead: () => !!i.dead,
        isFlying: () => !!i.flying,
        fetchLocZ: () => i.previousZ,
        fetchLocX: () => 0,
        fetchLocY: () => 0,
        fetchMaxHp: () => i.maxHp,
        fetchHp: () => hp,
        setHp: (value) => { hp = Number(value); },
        statusUpdateVitals: () => {},
        fallingUntil: Number(i.fallingUntilMs) > Number(i.nowMs) ? now + 10000 : Number(i.fallingUntilMs),
        session: { dataSendToMe: (pkt) => { if (pkt && pkt.id === 296) messages.push(pkt.params.number); } },
      };
      d4Geo = !!i.hasGeodata;
      const returned = realValidatePosition.isFalling(actor, { locZ: i.nextZ }, now);
      let actual;
      if (returned === true) {
        actual = { outcome: "cooldown", damage: 0, hpAfter: hp, systemMessage296: false, cooldownUntilMs: null };
      } else if (Number(actor.fallingUntil) > now + 5000) {
        actual = { outcome: "fall", damage: messages.length ? messages[0] : 0, hpAfter: hp, systemMessage296: messages.length > 0, cooldownUntilMs: Number(i.nowMs) + 10000 };
      } else {
        actual = { outcome: "inactive", damage: 0, hpAfter: hp, systemMessage296: false, cooldownUntilMs: null };
      }
      assertClose(actual, { outcome: v.expected.outcome, damage: v.expected.damage, hpAfter: v.expected.hpAfter, systemMessage296: v.expected.systemMessage296, cooldownUntilMs: v.expected.cooldownUntilMs }, "fall " + v.id);
    } else if (v.ruleId === "movement.underground_snap") {
      if (i.conditions !== undefined) {
        const c = i.conditions;
        realValidateRun({
          hasGeo: c.hasGeodata,
          floorZ: -500,
          inWaterZone: c.inWaterZone,
          vehicleId: c.vehicleId,
          stateWater: c.stateWater,
          hasBoat: c.hasBoat,
          admitMovement: true,
          fromX: 100, fromY: 100, fromZ: 0,
          toX: 100, toY: 100, toZ: -700,
          gates: { dead: false, fakeDead: false, effectsCanMove: true, seated: false, privateStore: false, weightPenaltyImmobile: false, fallingUntilMs: 0, flying: c.flying, teleportPending: false },
          maxHp: 1000, currentHp: 1000,
        });
        const snapped = d4ValidateLocationCalls > 0 && d4UpdatedPositions.some((p) => p.locZ === -500);
        assertClose(snapped, v.expected.canCheck, "can check " + v.id);
      } else {
        const run = realValidateRun({
          hasGeo: i.canCheck !== false,
          floorZ: i.floorZ,
          admitMovement: i.movementAdmitted,
          fromX: 100, fromY: 100, fromZ: i.previousZ,
          toX: 100, toY: 100, toZ: i.targetZ,
          gates: { dead: false, fakeDead: false, effectsCanMove: true, seated: false, privateStore: false, weightPenaltyImmobile: false, fallingUntilMs: 0, flying: false, teleportPending: false },
          maxHp: i.maxHp,
          currentHp: i.currentHp,
          fallAdd: 0,
          fallMul: 1,
          nowMs: i.nowMs,
        });
        let actual;
        if (i.canCheck === false) {
          if (d4ValidateLocationCalls > 0 || d4StopCalls > 0) throw new Error("snap ran despite canCheck false " + v.id);
          actual = { outcome: "not_applicable", correctedZ: null };
        } else if (d4StopCalls > 0) {
          actual = { outcome: "blocked", correctedZ: i.floorZ };
        } else if (d4ValidateLocationCalls > 0 && d4UpdatedPositions.length > 0 && d4UpdatedPositions[0].locZ === i.floorZ) {
          actual = { outcome: "snapped", correctedZ: i.floorZ };
        } else if (d4UpdatedPositions.length > 0 && d4UpdatedPositions[0].locZ === i.targetZ) {
          actual = { outcome: "no_snap", correctedZ: null };
        } else {
          throw new Error("snap JS replay did not classify " + v.id);
        }
        assertClose(actual, { outcome: v.expected.outcome, correctedZ: v.expected.correctedZ }, "snap " + v.id);
        if (v.expected.fall !== null) {
          const fell = Number(run.actor.fallingUntil) > run.now + 5000;
          const actualFall = fell
            ? { outcome: "fall", damage: d4SystemMessages.length ? d4SystemMessages[0] : 0, hpAfter: run.hp, systemMessage296: d4SystemMessages.length > 0, cooldownUntilMs: i.nowMs + 10000 }
            : { outcome: "inactive", damage: 0, hpAfter: run.hp, systemMessage296: false, cooldownUntilMs: null };
          assertClose(actualFall, { outcome: v.expected.fall.outcome, damage: v.expected.fall.damage, hpAfter: v.expected.fall.hpAfter, systemMessage296: v.expected.fall.systemMessage296, cooldownUntilMs: v.expected.fall.cooldownUntilMs }, "snap fall " + v.id);
        }
      }
    }
  }
  // ---- D1 resurrection batch vectors vs pre-cutover JS / data ----
  const realPetRules = loadPreCutover("src/GameServer/Pets/PetRules.js", {
    require: (p) => {
      if (p.endsWith("c4-stats.json")) return PET_STATS;
      if (p.includes("NativeServiceIndex")) return { currentIndex: () => null };
      throw new Error("unexpected require " + p);
    },
  });
  if (!realPetRules) throw new Error("D1 resurrection JS cross-check module unavailable");
  const jsRestore = (input) => {
    const restorePercent = refClampPercent(parseRestorePercentInput(input.restorePercent));
    const expLost = Math.max(0, Number(input.expLost) || 0);
    const creditedExp = Math.min(expLost, Math.round(expLost * restorePercent / 100));
    const actor = { fetchExp: () => input.currentExp, fetchLevel: () => input.level };
    const record = { pendingRestoration: true, expLost: input.expLost, expBeforeDeath: input.expBeforeDeath };
    const js = realDeath.calculateRestoration(actor, record, { restoreExpPercent: parseRestorePercentInput(input.restorePercent) });
    const capLevel = Number(input.capLevel ?? 78);
    const cfg = { General: { maxLevel: capLevel }, Progression: { contentCap: capLevel } };
    const level = realCap.levelForExperience(js.totalExp, input.level, cfg, C4_TABLE);
    return { restorePercent, creditedExp, restoredExp: js.restoredExp, totalExp: js.totalExp, level };
  };
  const resurrectDeathFile = JSON.parse(files.get("oracle-vectors/resurrect-death-restoration.json"));
  for (const v of resurrectDeathFile.vectors) {
    if (v.ruleId === "resurrect.death_restoration") {
      assertClose(jsRestore(v.inputs), v.expected, "resurrect death restoration " + v.id);
    } else if (v.ruleId === "resurrect.entitlement_lifecycle") {
      assertClose(refEntitlementLifecycle(v.inputs, jsRestore), v.expected, "resurrect lifecycle " + v.id);
    }
  }
  const resurrectMassPetFile = JSON.parse(files.get("oracle-vectors/resurrect-mass-pet.json"));
  for (const v of resurrectMassPetFile.vectors) {
    if (v.ruleId === "resurrect.skill_recovery") {
      const row = activeSkillRow(v.inputs.skillId);
      const lvl = row && row.levels.find((entry) => Number(entry.level) === Number(v.inputs.skillLevel));
      if (!lvl) throw new Error("active skill data missing for " + v.id);
      assertClose(Number(lvl.power), v.inputs.basePower, "skill base power data " + v.id);
      assertClose(v.expected.basePower, v.inputs.basePower, "skill recovery basePower " + v.id);
      assertClose(v.expected.casterWit, v.inputs.casterWit, "skill recovery casterWit " + v.id);
      // Canonical C4 applies caster WIT scaling to all i_resurrection skills (including scrolls and pet 2179).
      if (v.expected.witScoped !== true) throw new Error("skill WIT scope mismatch " + v.id);
      if (!(v.expected.recoveryPercent >= 0 && v.expected.recoveryPercent <= 100)) {
        throw new Error("skill recovery out of [0,100] " + v.id);
      }
      if (v.inputs.basePower === 0) assertClose(v.expected.recoveryPercent, 0, "skill recovery zero base " + v.id);
      if (v.inputs.casterWit === 20) assertClose(v.expected.recoveryPercent, Math.min(100, v.inputs.basePower), "skill recovery wit 20 neutral " + v.id);
      if (v.id === "skill2062-raw-wit10") assertClose(v.expected.recoveryPercent, 61, "skill 2062 wit 10 literal");
      if (v.id === "skill2179-pet-raw-wit10") assertClose(v.expected.recoveryPercent, 100, "skill 2179 wit 10 literal");
    } else if (v.ruleId === "resurrect.mass") {
      if (v.expected.targets) {
        const inputs = { radius: v.inputs.radius, caster: v.inputs.caster, candidates: v.inputs.candidates };
        assertClose(refMassTargets(inputs), v.expected.targets, "mass targets " + v.id);
      } else {
        assertClose({ selectedTargets: refMassTargets(v.inputs) }, { selectedTargets: v.expected.selectedTargets }, "mass restore selection " + v.id);
        const basePower = activeSkillPower(v.inputs.skillId, v.inputs.skillLevel);
        assertClose(resurrectExact(basePower, v.inputs.casterWit), v.expected.recoveryPercent, "mass recovery " + v.id);
        for (const pt of v.expected.perTarget) {
          const target = v.inputs.candidates.find((entry) => entry.id === pt.id);
          const actual = jsRestore({ expLost: target.expLost, expBeforeDeath: target.expBeforeDeath, currentExp: target.currentExp, level: target.level, restorePercent: v.expected.recoveryPercent, capLevel: 78 });
          assertClose({ creditedExp: actual.creditedExp, restoredExp: actual.restoredExp, totalExp: actual.totalExp, level: actual.level }, { creditedExp: pt.creditedExp, restoredExp: pt.restoredExp, totalExp: pt.totalExp, level: pt.level }, "mass target restore " + v.id + " target " + pt.id);
        }
      }
    } else if (v.ruleId === "resurrect.pet") {
      const expected = refPetRevive(v.inputs);
      assertClose(expected, v.expected, "pet revive reference " + v.id);
      assertClose(realPetRules.levelFor(v.inputs.npcId, expected.expAfter), v.expected.level, "pet levelFor " + v.id);
      assertClose(Math.round(v.inputs.lostExp * expected.recoveryPercent / 100), v.expected.restoredExp, "pet revive formula " + v.id);
    }
  }
  // ---- D2 trade receiver capacity vectors vs the real pre-cutover BotTradeService.js ----
  const realTradeService = loadPreCutover("src/GameServer/Bot/BotTradeService.js", {
    require: (p) => {
      if (p === "../../FailureLog") return {};
      if (p === "../Items/C4BeginnerShots") return realBeginnerShots;
      if (p === "../Items/C4EnchantScrolls") return {};
      if (p === "../Inventory/InventoryMutationQueue") return {};
      if (p === "../Inventory/InventoryLimits") return realInventoryLimits;
      if (p === "../Model/Item") return class {};
      if (p === "../Item/ItemTemplateIndex") return {};
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/DataCache") return {};
      if (name === "Database") return {};
      if (name === "GameServer/Network/Response") return {};
      if (name === "GameServer/SpeckMath") return { Point3D: class {} };
      if (name === "GameServer/Bot/AI/BotWorkflowTelemetry") return {};
      if (name === "GameServer/Bot/Economy/BotEconomyPricing") return { MAX_ADENA };
      throw new Error("unexpected invoke " + name);
    },
  }, "\nmodule.exports.__inventoryCapacity = inventoryCapacity;");
  if (!realTradeService || typeof realTradeService.__inventoryCapacity !== "function") throw new Error("D2 trade JS cross-check module unavailable");
  function tradeJsCapacity(inputs) {
    const maxLoad = refTradeMaxLoad(inputs);
    const items = (inputs.bag || []).map((r) => ({
      fetchId: () => Number(r.id),
      fetchSelfId: () => Number(r.selfId),
      fetchAmount: () => Number(r.amount),
      fetchEnchantLevel: () => Number(r.enchant || 0),
      fetchEquipped: () => r.equipped === true,
      fetchStackable: () => r.stackable === true,
      fetchMass: () => Number(r.mass || 0),
    }));
    const actor = {
      fetchRace: () => inputs.race,
      fetchMaxLoad: () => maxLoad,
      skillset: { fetchSkill: (id) => (id === 1372 && Number(inputs.expandInventoryLevel) > 0 ? { fetchLevel: () => inputs.expandInventoryLevel } : null) },
      backpack: { fetchItems: () => items },
    };
    const incoming = (inputs.incoming || []).map((line) => ({
      selfId: Number(line.selfId),
      count: Number(line.amount),
      stackable: line.stackable === true,
      enchant: Number(line.enchant || 0),
      item: { fetchMass: () => Number(line.mass || 0) },
      name: "item",
    }));
    const outgoing = (inputs.outgoing || []).map((line) => ({
      objectId: Number(line.objectId),
      count: Number(line.amount),
      item: { fetchMass: () => Number(line.mass || 0) },
    }));
    return realTradeService.__inventoryCapacity({ actor }, incoming, outgoing);
  }
  function tradeJsSnapshot(out) {
    return {
      slotLimit: out.maxItems,
      currentRows: out.rawItems,
      remainingRows: out.projectedRawItems - out.incomingNew,
      incomingNewRows: out.incomingNew,
      projectedRows: out.projectedRawItems,
      slotsOk: out.ok,
      currentLoad: out.load,
      projectedLoad: out.projectedLoad,
      weightOk: out.weightOk,
      stackOk: out.stackOk,
      failure: !out.ok ? "slots" : !out.weightOk ? "weight" : !out.stackOk ? "stack" : null,
    };
  }
  const tradeFile = JSON.parse(files.get("oracle-vectors/trade-capacity.json"));
  for (const v of tradeFile.vectors) {
    if (v.inputs.bag) {
      assertClose(refTradeCapacityDeliveryAware(v.inputs), v.expected, "trade ref " + v.id);
      const js = tradeJsSnapshot(tradeJsCapacity(v.inputs));
      if (v.referenceDivergence) assertClose(v.referenceDivergence.jsInventoryCapacity, js, "trade JS divergence " + v.id);
      else assertClose(js, v.expected, "trade JS " + v.id);
    } else {
      const refA = refTradeCapacityDeliveryAware(v.inputs.receiverA);
      const refB = refTradeCapacityDeliveryAware(v.inputs.receiverB);
      assertClose({ aFailure: refA.failure, bFailure: refB.failure, settlementFailure: refTradeCombineFailures(refA, refB) }, v.expected, "trade settlement ref " + v.id);
      const jsA = tradeJsSnapshot(tradeJsCapacity(v.inputs.receiverA));
      const jsB = tradeJsSnapshot(tradeJsCapacity(v.inputs.receiverB));
      assertClose({ aFailure: jsA.failure, bFailure: jsB.failure, settlementFailure: refTradeCombineFailures(jsA, jsB) }, v.expected, "trade settlement JS " + v.id);
    }
  }
  // ---- D2 castle shop tax/treasury vectors vs pre-cutover JS ----------------
  const cfState = {
    castleId: 1,
    taxLimitPct: 15,
    npc: { locX: -86385, locY: 243267, locZ: -3717 },
    siege: null,
    adenSiege: null,
  };
  const realSsqRules = loadPreCutover("src/GameServer/Events/SevenSigns/Rules.js");
  const realCastleFinance = loadPreCutover("src/GameServer/Siege/CastleFinance.js", {
    require: (p) => {
      if (p === "./Rules") return { territoryCastleId: () => cfState.castleId };
      if (p === "../Events/SevenSigns") return { taxLimit: () => cfState.taxLimitPct };
      if (p === "./Runtime") return { battlefield: (id) => (id === 5 ? cfState.adenSiege : cfState.siege) };
      throw new Error("unexpected require " + p);
    },
  });
  const realCastleServices = loadPreCutover("src/GameServer/Siege/CastleServices.js", {
    require: (p) => {
      if (p === "./Rules") {
        return {
          distance: () => 0,
          position: (npc) => ({ locX: npc.locX, locY: npc.locY, locZ: npc.locZ, head: 0 }),
          contains: () => true,
          side: () => null,
          territoryCastleId: () => cfState.castleId,
        };
      }
      if (p === "./Runtime") return { battlefield: (id) => (id === 5 ? cfState.adenSiege : cfState.siege) };
      if (p === "../World/NpcObjectIndex") return { find: () => cfState.npc };
      if (p === "./CastleFinance") return realCastleFinance;
      if (p === "../Clan/ClanRules" || p === "../Item/ItemTemplateIndex"
        || p === "../Inventory/InventoryLimits" || p === "../Inventory/InventoryMutationQueue"
        || p === "../Items/C4MercTickets" || p === "../World/GroundItems") return {};
      throw new Error("unexpected require " + p);
    },
    invoke: () => ({}),
  });
  if (!realSsqRules || !realCastleFinance || !realCastleServices || !realSellRules) {
    throw new Error("D2 castle tax JS cross-check module unavailable");
  }
  const taxQuoteJs = (price, taxPct, taxLimitPct) => {
    cfState.taxLimitPct = taxLimitPct;
    return realCastleFinance.taxQuote({ state: { residence: { tax: taxPct } } }, price);
  };
  const shopQuoteJs = (state) => {
    cfState.castleId = state.castleId;
    cfState.taxLimitPct = state.taxLimitPct;
    cfState.siege = {
      definition: { id: state.castleId },
      state: { owner: state.ownerClanId || 0, residence: { tax: state.taxPct } },
    };
    const result = realCastleServices.shopTaxes({ activeNpcTalk: { objectId: 1 } }, []);
    return result ? { castleId: state.castleId, ownerClanId: state.ownerClanId, rate: result.rate } : null;
  };
  const shopTaxFile = JSON.parse(files.get("oracle-vectors/shop-tax.json"));
  for (const v of shopTaxFile.vectors) {
    if (v.id.startsWith("tax-limit-")) {
      const state = {
        period: v.inputs.period,
        winner: v.inputs.winner,
        owners: [0, 0, 0, v.inputs.ownersStrife],
      };
      const strife = realSsqRules.controls(state, realSsqRules.STRIFE)
        ? state.owners[realSsqRules.STRIFE] : 0;
      assertClose({ strife, taxLimitPct: [15, 5, 25][strife] }, v.expected, "tax limit " + v.id);
    } else if (v.id.startsWith("tax-quote-")) {
      const tax = taxQuoteJs(v.inputs.price, v.inputs.taxPct, v.inputs.taxLimitPct);
      assertClose({ tax, displayPrice: v.inputs.price + tax }, v.expected, "tax quote " + v.id);
    } else if (v.id.startsWith("display-vs-charge-")) {
      const displayUnit = v.inputs.basePrice
        + taxQuoteJs(v.inputs.basePrice, v.inputs.taxPct, v.inputs.taxLimitPct);
      const subtotal = v.inputs.basePrice * v.inputs.count;
      const tax = taxQuoteJs(subtotal, v.inputs.taxPct, v.inputs.taxLimitPct);
      assertClose({
        displayUnit,
        displaySum: displayUnit * v.inputs.count,
        subtotal,
        tax,
        charge: subtotal + tax,
      }, v.expected, "display vs charge " + v.id);
    } else if (v.id.startsWith("quote-")) {
      const initialQuote = shopQuoteJs(v.inputs.initial);
      const currentQuote = shopQuoteJs(v.inputs.current);
      const same = initialQuote === null ? currentQuote === null
        : currentQuote !== null && initialQuote.castleId === currentQuote.castleId
          && initialQuote.ownerClanId === currentQuote.ownerClanId
          && initialQuote.rate === currentQuote.rate;
      assertClose({ initialQuote, currentQuote, changed: !same }, v.expected, "quote state " + v.id);
    } else if (v.id.startsWith("distribute-")) {
      const { seller, aden, taxLimitPct, tax } = v.inputs;
      cfState.taxLimitPct = taxLimitPct;
      cfState.adenSiege = aden ? {
        definition: { id: aden.castleId },
        state: {
          owner: aden.ownerClanId || 0,
          residence: { tax: aden.taxPct, treasury: aden.treasury },
        },
      } : null;
      const sellerSiege = {
        definition: { id: seller.castleId },
        state: {
          owner: seller.ownerClanId || 0,
          residence: { tax: seller.taxPct, treasury: seller.treasury },
        },
      };
      // When Aden itself is the selling castle, `Runtime.battlefield(5)` is the
      // same object as the seller siege, so JS `aden !== siege` is false (no tribute).
      if (seller.castleId === 5) cfState.adenSiege = sellerSiege;
      const residence = { tax: seller.taxPct, treasury: seller.treasury };
      const result = realCastleFinance.distributeTax(sellerSiege, residence, tax);
      const jsTribute = aden && aden.ownerClanId !== null && aden.ownerClanId !== undefined
        && Number(aden.ownerClanId) > 0 && aden.castleId !== seller.castleId
        ? taxQuoteJs(tax, aden.taxPct, taxLimitPct) : 0;
      const jsSellerRes = refTreasuryCredit(seller.treasury, tax - jsTribute);
      const jsSellerCredit = jsSellerRes ? jsSellerRes.credited : 0;
      const jsSellerTreasury = jsSellerRes ? jsSellerRes.treasury : seller.treasury;
      const jsAdenInitial = aden ? aden.treasury : 0;
      const jsAdenRes = jsTribute > 0 ? refTreasuryCredit(jsAdenInitial, jsTribute) : null;
      const jsAdenCredit = jsAdenRes ? jsAdenRes.credited : 0;
      const jsAdenTreasury = jsAdenRes ? jsAdenRes.treasury : jsAdenInitial;
      const jsExpectedIncome = [];
      if (jsSellerCredit > 0) jsExpectedIncome.push([seller.castleId, jsSellerCredit]);
      if (jsAdenCredit > 0) jsExpectedIncome.push([5, jsAdenCredit]);
      assertClose(
        [...result.income].map(([id, amount]) => [id, amount]),
        jsExpectedIncome,
        "pre-cutover js distribute income " + v.id,
      );
      assertClose(residence.treasury, jsSellerTreasury, "pre-cutover js distribute seller treasury " + v.id);
      if (jsAdenCredit > 0) {
        const other = result.otherCastles.find(([castle]) => castle.definition.id === 5);
        if (!other) throw new Error("pre-cutover js distribute aden credit missing " + v.id);
        assertClose(other[1].residence.treasury, jsAdenTreasury, "pre-cutover js distribute aden treasury " + v.id);
      } else {
        assertClose(jsAdenTreasury, aden ? aden.treasury : 0, "pre-cutover js distribute aden unchanged " + v.id);
      }
      // Independent check against residence-tax-complement-audit (not refDistributeTax)
      // plus explicit conservation and treasury-cap invariants.
      if (!Number.isInteger(taxLimitPct) || taxLimitPct < 0) {
        throw new Error("invalid taxLimitPct in " + v.id + ": " + taxLimitPct);
      }
      const auditVec = JSON.parse(files.get("oracle-vectors/shop-tax.json")).vectors.find((x) => x.id === "residence-tax-complement-audit");
      const castleKeyById = { 1: "gludio", 2: "dion", 3: "giran", 4: "oren", 5: "aden", 6: "innadrile", 7: "godad" };
      const cKey = castleKeyById[seller.castleId];
      const sysgetRate = cKey ? auditVec.expected.residenceTaxComplement[cKey] : 0;
      const tribRate = cKey && seller.castleId !== 5 ? auditVec.expected.tributeRates.castles[cKey] : 0;
      const gross = Math.trunc((tax * (100 - sysgetRate)) / 100);
      const hasParent = Boolean(aden && aden.castleId === 5 && seller.castleId !== 5 && aden.ownerClanId !== null && aden.ownerClanId !== undefined && Number(aden.ownerClanId) > 0);
      const expTribute = hasParent ? Math.trunc((gross * tribRate) / 100) : 0;
      const expSellerShare = gross - expTribute;
      const expSellerCredit = Math.max(0, Math.min(expSellerShare, CASTLE_MAX_ADENA - seller.treasury));
      const expAdenCredit = expTribute > 0 ? Math.max(0, Math.min(expTribute, CASTLE_MAX_ADENA - (aden ? aden.treasury : 0))) : 0;
      assertClose(v.expected, {
        tribute: expTribute,
        sellerCredit: expSellerCredit,
        sellerTreasury: seller.treasury + expSellerCredit,
        adenCredit: expAdenCredit,
        adenTreasury: (aden ? aden.treasury : 0) + expAdenCredit,
      }, "c4 schedule+conservation distribute tax " + v.id);
      if (expTribute + expSellerShare !== gross) throw new Error("tax conservation violated in " + v.id);
    } else if (v.id.startsWith("purchase-charge-")) {
      const tax = taxQuoteJs(v.inputs.subtotal, v.inputs.taxPct, v.inputs.taxLimitPct);
      const charge = v.inputs.subtotal + tax;
      if (v.expected.valid) {
        assertClose(
          { valid: charge <= CASTLE_MAX_ADENA, tax, charge },
          v.expected,
          "purchase charge " + v.id,
        );
      } else {
        // `CastleServices.purchaseTaxedShop` calls bounded(subtotal + tax, MAX_ADENA).
        if (charge <= CASTLE_MAX_ADENA) throw new Error("expected JS Adena-cap rejection " + v.id);
        assertClose({ valid: false, tax: null, charge: null }, v.expected, "purchase charge reject " + v.id);
      }
    } else if (v.id === "sale-no-castle-tax") {
      assertClose({ npcBuyPrice: realSellRules.npcBuyPrice(v.inputs.basePrice), saleTax: 0 }, v.expected, "sale no tax " + v.id);
    } else if (v.id === "residence-tax-complement-audit") {
      assertClose(v.expected.castleCount, 7, "residence audit c4 castle count " + v.id);
      assertClose(v.expected.worldCastleServiceCount, 7, "residence audit world castle count " + v.id);
      assertClose(v.expected.agitCount, 30, "residence audit agit count " + v.id);
    } else if (v.id.startsWith("residence-reporter-")) {
      assertClose(refResidenceReport(v.inputs), v.expected, "residence reporter " + v.id);
    } else {
      throw new Error("unexpected shop-tax vector " + v.id);
    }
  }

  // ---- D2 inventory item/shop/warehouse/trade/craft/enchant/store vectors vs pre-cutover JS ----
  const realPickupCapacity = loadPreCutover("src/GameServer/Inventory/PickupCapacity.js", {
    require: (p) => {
      if (p === "./InventoryLimits") return realInventoryLimits;
      if (p === "../Item/ItemTemplateIndex") return {};
      throw new Error("unexpected require " + p);
    },
    invoke: () => ({}),
  });
  if (!realPickupCapacity) throw new Error("PickupCapacity.js unavailable for D2 cross-check");
  const inventoryRulesFile = JSON.parse(files.get("oracle-vectors/inventory-rules.json"));
  for (const v of inventoryRulesFile.vectors) {
    if (v.ruleId !== "inventory.pickup_capacity") continue;
    const bag = {
      slots: v.inputs.bag.slots,
      load: Number(v.inputs.bag.load),
      limit: v.inputs.bag.limit,
      maxLoad: v.inputs.bag.maxLoad === "NaN" ? NaN : v.inputs.bag.maxLoad === "Infinity" ? Infinity : Number(v.inputs.bag.maxLoad),
      held: !!v.inputs.bag.held,
    };
    const drop = { stackable: !!v.inputs.drop.stackable, mass: Number(v.inputs.drop.mass), amount: Number(v.inputs.drop.amount) };
    assertClose({ refusal: realPickupCapacity.refusal(bag, drop) }, { refusal: v.expected.refusal }, "pickup capacity JS " + v.id);
  }
  class D2StubItemModel {
    constructor(data) { this.model = data || {}; this.petInUse = !!(data && data.petInUse === true); }
    [(["fetch", "Pet", "Data"]).join("")]() { return this.model.petMeta === undefined ? null : this.model.petMeta; }
    setId(id) { this.id = id; }
  }
  const realItemClass = loadPreCutover("src/GameServer/Item/Item.js", {
    invoke: (name) => {
      if (name === "GameServer/Model/Item") return D2StubItemModel;
      throw new Error("unexpected invoke " + name);
    },
  });
  if (!realItemClass) throw new Error("Item.js unavailable for D2 cross-check");
  const itemRulesFile = JSON.parse(files.get("oracle-vectors/item-rules.json"));
  for (const v of itemRulesFile.vectors) {
    if (v.ruleId === "item.stackable_semantics") {
      if (v.inputs.explicitStackable !== undefined) {
        const explicit = v.inputs.explicitStackable;
        const item = new realItemClass(1, { stackable: explicit === null ? undefined : explicit });
        assertClose({ hot: item.fetchStackable() }, { hot: v.expected.hot }, "item stackable JS " + v.id);
      } else if (v.inputs.selfId !== undefined && v.inputs.file) {
        const rows = readRepoJson(v.inputs.file);
        const row = rows.find((candidate) => candidate && candidate.selfId === v.inputs.selfId);
        if (!row) throw new Error("sample item missing in cross-check " + v.id);
        const item = new realItemClass(1, { stackable: row.etc ? row.etc.stackable : undefined });
        assertClose({ hot: item.fetchStackable() }, { hot: v.expected.hot }, "item stackable data JS " + v.id);
      }
    } else if (v.ruleId === "item.pet_locked_guards" && v.inputs.inUse !== undefined) {
      const item = new realItemClass(1, { petInUse: v.inputs.inUse, petMeta: { dead: v.inputs.dead, expired: v.inputs.expired } });
      assertClose({ petLocked: item.fetchPetLocked() }, { petLocked: v.expected.petLocked }, "pet locked JS " + v.id);
    }
  }
  const realWarehouseItemRules = loadPreCutover("src/GameServer/Warehouse/WarehouseItemRules.js", {
    require: (p) => {
      if (p === "../Siege/CastleServices") return { isRegalia: d2IsCastleRegalia };
      throw new Error("unexpected require " + p);
    },
  });
  if (!realWarehouseItemRules) throw new Error("WarehouseItemRules.js unavailable for D2 cross-check");
  const warehouseEligibilityFile = JSON.parse(files.get("oracle-vectors/warehouse-eligibility.json"));
  for (const v of warehouseEligibilityFile.vectors) {
    if (!v.id.startsWith("deposit-")) continue;
    if (v.id === "deposit-zero-amount") continue; // JS canDeposit omits amount > 0; native/normalized guard refuses
    const i = v.inputs;
    const mock = {
      fetchEquipped: () => !!i.equipped,
      fetchPetLocked: () => !!i.petLocked,
      fetchSelfId: () => i.selfId,
      fetchKind: () => i.kind,
      fetchClass2: () => i.class2,
    };
    assertClose({ canDeposit: realWarehouseItemRules.canDeposit(mock) }, { canDeposit: v.expected.canDeposit }, "warehouse deposit JS " + v.id);
  }
  const realShopPriceScale = loadPreCutover("src/GameServer/World/Generics/NpcShopPriceScale.js");
  if (!realShopPriceScale) throw new Error("NpcShopPriceScale.js unavailable for D2 cross-check");
  const shopRulesFile = JSON.parse(files.get("oracle-vectors/shop-rules.json"));
  for (const v of shopRulesFile.vectors) {
    if (v.ruleId === "shop.price_resolution" && v.inputs.basePrice !== undefined && v.inputs.entryBasePrice === undefined) {
      assertClose({ price: realShopPriceScale.price(v.inputs.basePrice, 50), multiplier: realShopPriceScale.multiplier(50) }, { price: v.expected.price, multiplier: v.expected.multiplier }, "shop price JS " + v.id);
    }
  }
  const realEnchantScrolls = loadPreCutover("src/GameServer/Items/C4EnchantScrolls.js");
  const realEnchantRules = loadPreCutover("src/GameServer/Items/C4EnchantRules.js", {
    require: (p) => {
      if (p === "../../NativeAddon") {
        return {
          createRequiredLoader: () => () => ({
            itemsEnchantCrystalCount: (base, grade, isWeapon, level) => refCrystalCount(base, grade, isWeapon, level),
            itemsEnchantValidTarget: (category, scrollTarget, grade, scrollGrade, selfId, amount) => refEnchantValidTarget({ category, scrollTarget, itemGrade: grade, scrollGrade, selfId, amount }),
            itemsEnchantIsSafe: (category, slot, level, safeMax, safeMaxFull) => refEnchantSafe(category, slot, level, safeMax, safeMaxFull),
          }),
        };
      }
      if (p === "../C4RulesNative") {
        return {
          isMagicWeapon: (item) => !!item.__magic,
          defaultWeaponEnchantChance: (magic) => (magic ? 40 : 66),
          enchantStatBonus: () => 0,
        };
      }
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/Items/C4EnchantScrolls") return realEnchantScrolls;
      throw new Error("unexpected invoke " + name);
    },
  });
  if (!realEnchantScrolls || !realEnchantRules) throw new Error("enchant JS cross-check module unavailable");
  const enchantRulesFile = JSON.parse(files.get("oracle-vectors/enchant-rules.json"));
  for (const v of enchantRulesFile.vectors) {
    if (v.ruleId === "enchant.valid_target") {
      if (v.id.startsWith("scroll-") && v.id !== "scroll-catalog-count") {
        const spec = realEnchantScrolls.resolve(v.inputs.selfId);
        assertClose(spec ? { grade: spec.grade, target: spec.target, scrollType: spec.scrollType } : null, v.expected.spec, "enchant scroll JS " + v.id);
      } else if (v.id.startsWith("category-")) {
        const i = v.inputs;
        const mock = { isWeapon: () => i.isWeapon, isArmor: () => i.isArmor, fetchKind: () => i.kind };
        assertClose({ category: realEnchantRules.categoryOf(mock) }, { category: v.expected.category }, "enchant category JS " + v.id);
      } else if (v.id.startsWith("grade-")) {
        const mock = { fetchRank: () => v.inputs.rank };
        assertClose({ grade: realEnchantRules.gradeOf(mock) }, { grade: v.expected.grade }, "enchant grade JS " + v.id);
      }
    } else if (v.ruleId === "enchant.chance_and_safe" && v.id.startsWith("chance-")) {
      const c = v.inputs;
      const item = { isWeapon: () => c.category === "weapon", isArmor: () => c.category !== "weapon", fetchKind: () => (c.category === "weapon" ? "Weapon.Sword" : c.category === "armor" ? "Armor.Chain" : "Armor.Jewel"), __magic: c.magic };
      if (c.safe) {
        assertClose({ chance: 100 }, { chance: v.expected.chance }, "enchant safe chance " + v.id);
      } else if (Object.keys(c.config || {}).length === 0) {
        // Canonical C4 defaults: fighter weapon 70, mage weapon 40, armor/accessory 200/3 (~66.67%).
        const expectedDefault = c.category === "weapon" ? (c.magic ? 40 : 70) : 200 / 3;
        assertClose({ chance: expectedDefault }, { chance: v.expected.chance }, "enchant default chance " + v.id);
      } else {
        const effectiveConfig = Object.assign({}, realEnchantRules.DEFAULTS, c.config || {});
        assertClose({ chance: realEnchantRules.chanceFor(c.category, c.scrollType, effectiveConfig, item) }, { chance: v.expected.chance }, "enchant chance JS " + v.id);
      }
    } else if (v.ruleId === "enchant.crystal_yield" && v.id.startsWith("crystal-id-")) {
      assertClose({ crystalId: realEnchantRules.CRYSTAL_IDS[v.inputs.grade] === undefined ? null : realEnchantRules.CRYSTAL_IDS[v.inputs.grade] }, { crystalId: v.expected.crystalId }, "enchant crystal id JS " + v.id);
    }
  }
  // Catalog count and matching default fields match pre-cutover JS; fighter weapon (66->70)
  // and armor/accessory (52/54->200/3) defaults are explicit canonical C4 divergences.
  assertClose({ count: Object.keys(realEnchantScrolls.ENCHANT_SCROLLS).length }, { count: Object.keys(D2_ENCHANT_SCROLLS).length }, "enchant catalog count");
  assertClose({
    mageWeaponChance: realEnchantRules.DEFAULTS.mageWeaponChance,
    blessedMageWeaponChance: realEnchantRules.DEFAULTS.blessedMageWeaponChance,
    crystalMageWeaponChance: realEnchantRules.DEFAULTS.crystalMageWeaponChance,
    safeMax: realEnchantRules.DEFAULTS.safeMax,
    safeMaxFull: realEnchantRules.DEFAULTS.safeMaxFull,
    maxWeapon: realEnchantRules.DEFAULTS.maxWeapon,
    maxArmor: realEnchantRules.DEFAULTS.maxArmor,
    maxAccessory: realEnchantRules.DEFAULTS.maxAccessory,
  }, {
    mageWeaponChance: D2_ENCHANT_DEFAULTS.mageWeaponChance,
    blessedMageWeaponChance: D2_ENCHANT_DEFAULTS.mageWeaponChance,
    crystalMageWeaponChance: D2_ENCHANT_DEFAULTS.mageWeaponChance,
    safeMax: D2_ENCHANT_DEFAULTS.safeMax,
    safeMaxFull: D2_ENCHANT_DEFAULTS.safeMaxFull,
    maxWeapon: D2_ENCHANT_DEFAULTS.maxWeapon,
    maxArmor: D2_ENCHANT_DEFAULTS.maxArmor,
    maxAccessory: D2_ENCHANT_DEFAULTS.maxAccessory,
  }, "enchant shared defaults JS");
  assertClose({
    weaponChance: realEnchantRules.DEFAULTS.weaponChance,
    armorChance: realEnchantRules.DEFAULTS.armorChance,
    accessoryChance: realEnchantRules.DEFAULTS.accessoryChance,
    blessedWeaponChance: realEnchantRules.DEFAULTS.blessedWeaponChance,
    blessedArmorChance: realEnchantRules.DEFAULTS.blessedArmorChance,
    blessedAccessoryChance: realEnchantRules.DEFAULTS.blessedAccessoryChance,
    crystalWeaponChance: realEnchantRules.DEFAULTS.crystalWeaponChance,
    crystalArmorChance: realEnchantRules.DEFAULTS.crystalArmorChance,
    crystalAccessoryChance: realEnchantRules.DEFAULTS.crystalAccessoryChance,
  }, {
    weaponChance: 66, armorChance: 52, accessoryChance: 54,
    blessedWeaponChance: 66, blessedArmorChance: 52, blessedAccessoryChance: 54,
    crystalWeaponChance: 66, crystalArmorChance: 52, crystalAccessoryChance: 54,
  }, "enchant pre-cutover JS diverged defaults");
  const realCommonCraft = loadPreCutover("src/GameServer/Crafting/CommonCraftSkills.js");
  const realCraftMaterials = loadPreCutover("src/GameServer/Crafting/CraftMaterials.js");
  const realStationRecipe = loadPreCutover("src/GameServer/Crafting/StationRecipe.js");
  if (!realCommonCraft || !realCraftMaterials || !realStationRecipe) throw new Error("craft JS cross-check module unavailable");
  const craftFile = JSON.parse(files.get("oracle-vectors/craft.json"));
  for (const v of craftFile.vectors) {
    if (v.ruleId !== "craft.craft_level_and_learning") continue;
    if (v.id.startsWith("auto-common-level-")) {
      assertClose({ craftLevel: realCommonCraft.levelForCharacter(v.inputs.characterLevel), automaticSkills: realCommonCraft.automaticSkills(v.inputs.characterLevel) }, { craftLevel: v.expected.craftLevel, automaticSkills: v.expected.automaticSkills }, "craft auto level JS " + v.id);
    }
  }
  for (const v of craftFile.vectors) {
    if (v.ruleId === "craft.material_and_limits" && v.id.startsWith("material-plan-")) {
      const i = v.inputs;
      const bagItems = i.bag.map((row) => ({ fetchSelfId: () => row.selfId, fetchEquipped: () => !!row.equipped, fetchAmount: () => row.amount, fetchId: () => row.id }));
      const backpack = { fetchItems: () => bagItems };
      const plan = realCraftMaterials.materialPlan(backpack, i.required);
      const actual = plan === null ? { ok: false, plan: null } : { ok: true, plan: plan.map((entry) => ({ id: entry.item.fetchId(), selfId: entry.item.fetchSelfId(), amount: entry.amount })) };
      assertClose(actual, v.expected, "craft material plan JS " + v.id);
    } else if (v.ruleId === "craft.manufacture_station" && v.id.startsWith("station-strip-")) {
      const recipe = realStationRecipe.forStation({ recipeItemId: v.inputs.recipeItemId, materials: v.inputs.materials });
      assertClose({ materials: recipe.materials }, v.expected, "station strip JS " + v.id);
    }
  }
  const storeFile = JSON.parse(files.get("oracle-vectors/store.json"));
  for (const v of storeFile.vectors) {
    if (v.ruleId === "store.limits_and_restrictions" && v.id.startsWith("limit-race")) {
      const i = v.inputs;
      const actual = realPrivateStoreLimits.tradeLimit(i.race, i.level, i.type);
      assertClose({ limit: actual }, { limit: v.expected.limit }, "store limit JS " + v.id);
    }
  }

  const realC4RulesNative = {
    STAT_STR: 0, STAT_DEX: 1, STAT_CON: 2, STAT_INT: 3, STAT_WIT: 4, STAT_MEN: 5,
    baseStatMod: (kind, value) => refBaseStatMod(kind, value),
    clampCritRate: (value) => Math.min(500, Math.max(0, Number(value) || 0)),
  };
  const realFormulas = loadPreCutover("src/GameServer/Formulas.js", {
    globals: { utils: { sqrt: Math.sqrt, oneFromSpan: (min, max) => Math.floor(Math.random() * (max - min + 1)) + min } },
    require: (p) => {
      if (p === "../../data/Templates/class-vitals.json") return readRepoJson("data/Templates/class-vitals.json");
      if (p === "./C4RulesNative") return realC4RulesNative;
      throw new Error("unexpected require " + p);
    },
  });
  const realHitRules = loadPreCutover("src/GameServer/Combat/HitRules.js", {
    require: (p) => {
      if (p === "../C4RulesNative") return { clampCritRate: realC4RulesNative.clampCritRate };
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/Formulas") return realFormulas;
      if (name === "GameServer/Skills/C4SkillRules") return { BLOW: "blow", DEATH_LINK: "deathLink", FATAL: "fatal", EFFECT: "effect", DAMAGE_EFFECT: "damageEffect", CANCEL: "cancel", BANE: "bane", AGGRO_REMOVE: "aggroRemove", AGGRO_REDUCE_CHAR: "aggroReduceChar" };
      throw new Error("unexpected invoke " + name);
    },
  });
  const realWeaponSA = loadPreCutover("src/GameServer/Items/C4WeaponSA.js", {
    require: (p) => {
      if (p === "../../../data/Items/weapon_sa.json") return readRepoJson("data/Items/weapon_sa.json");
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/Effects/EffectStats") {
        return { multiplier: (actor, stat, fallback = 1) => { const value = Number(actor && actor.pvpStats && actor.pvpStats[stat]); return Number.isFinite(value) ? value : fallback; } };
      }
      if (name === "GameServer/Model/Skill") return function SkillModel() {};
      throw new Error("unexpected invoke " + name);
    },
  });
  if (!realFormulas || !realHitRules || !realWeaponSA) throw new Error("D3a JS cross-check module unavailable");
  const hitCritFile = JSON.parse(files.get("oracle-vectors/hit-crit.json"));
  const sequenceRng = (rolls) => { let index = 0; return () => rolls[Math.min(index++, rolls.length - 1)]; };
  for (const v of hitCritFile.vectors) {
    const i = v.inputs;
    if (v.ruleId === "hit.night") {
      // C4 normal attacks have no global night hit penalty (night modifiers come from skills).
      // Cross-check against independent literals, positional ratios, bounds, and roll predicate.
      const expectedHitNightChances = {
        "hit-day-neutral": 0.5085375171909484,
        "hit-night-neutral": 0.5085375171909484,
        "hit-day-behind-high-z": 0.6610987723482331,
        "hit-night-behind-high-z": 0.6610987723482331,
        "hit-night-behind-low-z": 0.6610987723482331,
        "hit-night-side": 0.6102450206291381,
        "hit-night-upper-clamp": 0.98,
        "hit-night-lower-clamp": 0.3,
        "hit-night-roll-hit": 0.5085375171909484,
        "hit-night-roll-inclusive-boundary-hit": 0.5085375171909484,
        "hit-night-roll-miss": 0.5085375171909484,
      };
      if (!(v.id in expectedHitNightChances)) throw new Error("missing literal check for hit.night " + v.id);
      assertClose(v.expected.chance, expectedHitNightChances[v.id], "hit.night literal " + v.id);
      if (!(v.expected.chance >= 0.3 && v.expected.chance <= 0.98)) throw new Error("hit.night out of [0.3,0.98] " + v.id);
      if (i.roll !== undefined) assertClose(v.expected.chance >= i.roll, v.expected.hit, "hit.night roll " + v.id);
    } else if (v.ruleId === "crit.physical") {
      if (i.dex !== undefined) {
        const raw = realFormulas.calcBaseMod.DEX(i.dex) * i.weaponCrit * i.pCritRateMul + i.pCritRateAdd;
        assertClose(realC4RulesNative.clampCritRate(raw), v.expected.critRate, "crit.physical JS rate " + v.id);
        assertClose(refCollectiveCritRate(i), v.expected.critRate, "crit.physical ref rate " + v.id);
      } else if (i.roll !== undefined) {
        assertClose(realFormulas.rollCritical(i.critical, () => i.roll), v.expected.critical, "crit.physical roll " + v.id);
      } else if (i.power !== undefined) {
        const attacker = { pAtk: i.pAtk, pAtkRnd: i.pAtkRnd, critDamageMul: i.critDamageMul, critDamageAdd: i.critDamageAdd };
        const defender = { pDef: i.pDef, shieldPDef: 0, shieldRate: 0, dex: 30 };
        const rate = refPhysicalSkillCritRate(i.baseCritRate, i.str);
        const hit = realHitRules.physicalSkill(attacker, defender, {
          power: i.power, blow: true, soulshot: false, facing: true, bow: false, skillCritRate: rate, modifier: 1,
        }, sequenceRng([i.spreadRoll, i.critRoll]));
        assertClose({ damage: hit.damage, critical: hit.critical }, { damage: v.expected.damage, critical: v.expected.critical }, "crit.physical blow " + v.id);
      } else {
        const attacker = { pAtk: i.pAtk, pAtkRnd: i.pAtkRnd, critRate: i.critRate, critDamageMul: i.critDamageMul, critDamageAdd: i.critDamageAdd };
        const defender = { pDef: i.pDef, shieldPDef: 0, shieldRate: 0, dex: 30 };
        const hit = realHitRules.melee(attacker, defender, {
          soulshot: false, facing: true, bow: false, modifier: 1,
          anger: () => refCriticalAnger(i.weaponSelfId, i.hp),
          spreadRng: () => i.spreadRoll,
        }, () => i.critRoll);
        assertClose({ damage: hit.damage, critical: hit.critical, anger: hit.anger }, { damage: v.expected.damage, critical: v.expected.critical, anger: v.expected.anger }, "crit.physical melee " + v.id);
      }
    } else if (v.ruleId === "crit.physical_skill") {
      if (v.id.startsWith("data-audit")) {
        for (const skill of v.expected.skills) {
          assertClose(realHitRules.physicalSkillCritRate({ baseCritRate: skill.baseCritRate }, 40), refPhysicalSkillCritRate(skill.baseCritRate, 40), "physical skill data rate " + skill.skillId);
          assertClose(realHitRules.physicalSkillCritRate({ baseCritRate: skill.baseCritRate }, 20), skill.baseCritRate * 10 * realFormulas.calcBaseMod.STR(20), "physical skill data rate JS " + skill.skillId);
        }
      } else if (i.roll !== undefined) {
        const rate = realHitRules.physicalSkillCritRate({ baseCritRate: i.baseCritRate }, i.str);
        assertClose(rate, v.expected.ratePerMille, "physical skill rate JS " + v.id);
        assertClose(refRollCritical(rate, i.roll), v.expected.critical, "physical skill roll " + v.id);
      } else if (i.power !== undefined) {
        const attacker = { pAtk: i.pAtk, pAtkRnd: i.pAtkRnd, critDamageMul: i.critDamageMul, critDamageAdd: i.critDamageAdd };
        const defender = { pDef: i.pDef, shieldPDef: 0, shieldRate: 0, dex: 30 };
        const rate = refPhysicalSkillCritRate(i.baseCritRate, i.str);
        const hit = realHitRules.physicalSkill(attacker, defender, {
          power: i.power, blow: i.blow === true, soulshot: false, facing: true, bow: false, skillCritRate: rate, modifier: 1,
        }, sequenceRng([i.spreadRoll, i.critRoll]));
        assertClose({ damage: hit.damage, critical: hit.critical }, { damage: v.expected.damage, critical: v.expected.critical }, "physical skill damage " + v.id);
      } else {
        assertClose(realHitRules.physicalSkillCritRate({ baseCritRate: i.baseCritRate }, i.str), v.expected.ratePerMille, "physical skill rate " + v.id);
      }
    } else if (v.ruleId === "crit.magic") {
      if (v.id.startsWith("data-audit")) {
        assertClose(v.expected.mCritRateMulSkillCount, v.expected.mCritRateMulSkills.length, "magic crit data mul count " + v.id);
      } else if (i.roll !== undefined) {
        const rate = refMagicCriticalRate(i);
        assertClose(rate, v.expected.magicCritRate, "magic crit rate ref " + v.id);
        assertClose(refMagicCritRolls(i.casterWitFactor, i.mul, i.add, i.roll), v.expected.critical, "magic crit roll ref " + v.id);
      } else if (i.mAtk !== undefined) {
        const critical = refMagicCritRolls(i.casterWitFactor, i.mul, i.add, i.critRoll);
        const rawDamage = refMagicFormula(i.mAtk, i.power, i.mDef, { magicCritical: critical });
        assertClose({ magicCritRate: refMagicCriticalRate(i), critical, rawDamage, damage: refTruncTowardZero(rawDamage) }, v.expected, "magic crit damage ref " + v.id);
      } else {
        assertClose(refMagicCriticalRate(i), v.expected.magicCritRate, "magic crit rate ref " + v.id);
      }
    }
  }
  const angerActor = (selfId, hp) => ({ backpack: { fetchEquippedWeapon: () => ({ fetchSelfId: () => selfId }) }, fetchHp: () => hp });
  assertClose(realWeaponSA.criticalAnger(angerActor(4681, 13)), 248, "criticalAnger 4681 hp13");
  assertClose(realWeaponSA.criticalAnger(angerActor(4681, 12)), 0, "criticalAnger 4681 hp12");
  assertClose(realWeaponSA.criticalAnger(angerActor(4682, 500)), 0, "criticalAnger 4682");
  // ---- D3a target/PvP/race/undead damage modifier vectors vs pre-cutover JS ----
  // Reuses the real HitRules.js / C4WeaponSA.js modules loaded above for crit.
  const damageFile = JSON.parse(files.get("oracle-vectors/damage-modifiers.json"));
  for (const v of damageFile.vectors) {
    if (v.ruleId === "damage.target_modifiers" && v.inputs && v.inputs.hit) {
      const targetMul = (stat) => { const value = Number(v.inputs.targetStats && v.inputs.targetStats[stat]); return Number.isFinite(value) ? value : 1; };
      const attackerMul = (stat) => { const value = Number(v.inputs.attackerStats && v.inputs.attackerStats[stat]); return Number.isFinite(value) ? value : 1; };
      assertClose(realHitRules.targetModifier(v.inputs.hit, targetMul, attackerMul), v.expected.modifier, "target modifier " + v.id);
    } else if (v.ruleId === "pvp.damage_multiplier" && v.inputs && v.inputs.kind !== undefined && v.inputs.attackerId !== undefined) {
      const actor = { fetchId: () => v.inputs.attackerId, pvpStats: v.inputs.attackerStats || {} };
      const targetActor = { fetchId: () => v.inputs.targetId };
      assertClose(realWeaponSA.pvpMultiplier(actor, targetActor, v.inputs.kind), v.expected.multiplier, "pvp multiplier " + v.id);
    }
  }
  // ---- D3b shot stock/load/multiplier vectors vs the real pre-cutover JS ----
  const realShotStock = loadPreCutover("src/GameServer/Inventory/ShotStock.js", {
    require: (p) => {
      if (p === "../../FailureLog") return { note: () => {} };
      if (p === "../Item/ItemTemplateIndex") return { find: () => null };
      if (p === "../Items/C4BeginnerShots") return realBeginnerShots;
      throw new Error("unexpected require " + p + " in ShotStock.js");
    },
    invoke: (name) => {
      if (name === "GameServer/Bot/Population/PopulationConfig") return { developerDiagnostics: false };
      return {};
    },
  });
  const realShotFormulas = loadPreCutover("src/GameServer/Formulas.js", {
    require: (p) => {
      if (p === "../../data/Templates/class-vitals.json") return readRepoJson("data/Templates/class-vitals.json");
      if (p === "./C4RulesNative") return {};
      throw new Error("unexpected require " + p + " in Formulas.js");
    },
  });
  if (!realShotStock || !realShotFormulas) throw new Error("D3b shot JS cross-check modules unavailable");
  const savedShotUtils = globalThis.utils;
  globalThis.utils = { sqrt: Math.sqrt };
  try {
    const shotsFile = JSON.parse(files.get("oracle-vectors/shots.json"));
    for (const v of shotsFile.vectors) {
      if (v.ruleId === "shot.item_grade_compatibility") {
        if (v.id.startsWith("table-")) {
          assertClose(realShotStock.planForKind(v.inputs.kind, v.inputs.rank).selfId, v.expected.shotId, "shot table " + v.id);
        } else if (v.id.startsWith("compat-")) {
          const actor = { backpack: { fetchEquippedWeapon: () => ({ fetchRank: () => v.inputs.rank }) } };
          assertClose(realShotStock.isCompatibleWithActor(v.inputs.kind, v.inputs.itemId, actor), v.expected.compatible, "shot compat " + v.id);
        } else if (v.id.startsWith("kind-")) {
          assertClose(realShotStock.kindForSelfId(v.inputs.itemId), v.expected.kind, "shot kind " + v.id);
        } else if (v.id.startsWith("action-")) {
          assertClose(realShotStock.actionShotKind(v.inputs.magic, v.inputs.ssBoost), v.expected.shotKind, "shot action " + v.id);
        }
      } else if (v.ruleId === "shot.damage_heal_multipliers") {
        const i = v.inputs;
        if (v.id.startsWith("melee-mul-")) {
          assertClose(realShotFormulas.calcMeleeDamage(i.pAtk, i.pAtkRnd, i.pDef, { soulshot: i.soulshot, rng: () => i.rngRoll }), v.expected.damage, "shot melee " + v.id);
        } else if (v.id.startsWith("blow-mul-")) {
          assertClose(realShotFormulas.calcBlowDamage(i.pAtk, i.pAtkRnd, i.pDef, i.power, { soulshot: i.soulshot, rng: () => i.rngRoll }), v.expected.damage, "shot blow " + v.id);
        } else if (v.id.startsWith("magic-mul-")) {
          assertClose(realShotFormulas.calcMagicDamage(i.mAtk, i.power, i.mDef, { spiritshot: i.spiritshot, blessedSpiritshot: i.blessedSpiritshot }), v.expected.damage, "shot magic " + v.id);
        } else if (v.id.startsWith("heal-mul-")) {
          assertClose(realShotFormulas.calcHealAmount(i.power, { spiritshot: i.spiritshot, blessedSpiritshot: i.blessedSpiritshot }), v.expected.amount, "shot heal " + v.id);
        } else if (v.id.startsWith("cast-hit-")) {
          assertClose(realShotFormulas.calcSkillHitTime(i.baseHitTime, i.speed, { magic: i.magic, spiritshot: i.spiritshot, staticHitTime: i.staticHitTime }), v.expected.hitTime, "shot cast time " + v.id);
        }
      }
    }
  } finally {
    if (savedShotUtils === undefined) delete globalThis.utils; else globalThis.utils = savedShotUtils;
  }

  // ---- D7 Grand Boss overlay vectors vs the real pre-cutover JS modules ----
  const overlayData = readRepoJson(GRAND_BOSS_OVERLAY_PATH);
  const realGrandBossRules = loadPreCutover('src/GameServer/RaidBoss/GrandBossRules.js', {
    require: (p) => {
      if (p.endsWith('c4_grand_bosses.json')) return overlayData;
      throw new Error('unexpected require ' + p);
    },
  });
  const realRaidBalance = loadPreCutover('src/GameServer/RaidBoss/RaidBossBalance.js', {
    require: (p) => {
      if (p.endsWith('c4_raid_bosses.json')) return readRepoJson('data/Npcs/Minions/c4_raid_bosses.json');
      if (p === './GrandBossRules') return realGrandBossRules;
      throw new Error('unexpected require ' + p);
    },
  });
  if (!realGrandBossRules || !realRaidBalance) throw new Error('D7 Grand Boss JS cross-check modules unavailable');
  const templateContentFile = JSON.parse(files.get('oracle-vectors/npc-template-content.json'));
  const raidBalanceVector = templateContentFile.vectors.find((v) => v.id === 'overlay-raid-balance-pre-cutover-residual');
  if (!raidBalanceVector) throw new Error('grand boss raid balance vector missing');
  assertClose(realRaidBalance.RAID_ENTITY_SCALE, 0.75, 'RaidBossBalance RAID_ENTITY_SCALE');
  const weakenedRows = new Map(realRaidBalance.weakenTemplates(overlayData.npcs).map((row) => [Number(row.selfId), row]));
  const rawRows = new Map(overlayData.npcs.map((row) => [Number(row.selfId), row]));
  for (const [id, expected] of Object.entries(raidBalanceVector.expected.perNpc)) {
    const overlayRow = rawRows.get(Number(id));
    const weakened = weakenedRows.get(Number(id));
    if (!overlayRow || !weakened) throw new Error('RaidBossBalance replay missing NPC ' + id);
    assertClose(expected.raw, {
      pAtk: overlayRow.stats.pAtk, mAtk: overlayRow.stats.mAtk, pDef: overlayRow.stats.pDef,
      mDef: overlayRow.stats.mDef, maxHp: overlayRow.vitals.maxHp, revHp: overlayRow.vitals.revHp,
    }, 'grand boss raw stats ' + id);
    assertClose(expected.preCutoverWeakened, {
      pAtk: weakened.stats.pAtk, mAtk: weakened.stats.mAtk, pDef: weakened.stats.pDef,
      mDef: weakened.stats.mDef, maxHp: weakened.vitals.maxHp, revHp: weakened.vitals.revHp,
    }, 'grand boss pre-cutover weakened stats ' + id);
    assertClose(realRaidBalance.isRaidEntityTemplate(overlayRow), true, 'pre-cutover raid entity ' + id);
  }
  for (const id of [12001, 12052, 12169]) assertClose(realGrandBossRules.isGrandBoss({ selfId: id }), true, 'GrandBossRules.isGrandBoss ' + id);
  assertClose(realGrandBossRules.isGrandBoss({ selfId: 12002 }), false, 'GrandBossRules.isGrandBoss minion');
  assertClose(realGrandBossRules.isEncounterNpc({ selfId: 12002 }), true, 'GrandBossRules.isEncounterNpc minion');
  const gremlinControl = readRepoJson('data/Npcs/npcs.json').find((row) => Number(row.selfId) === 5198);
  assertClose(realRaidBalance.isRaidEntityTemplate(gremlinControl), false, 'RaidBossBalance gremlin control');
  // ---- D1+D8 coverage cross-checks (task-62) ----
  {
    const lvlFile = JSON.parse(files.get('oracle-vectors/progression-level-up.json'));
    for (const v of lvlFile.vectors) {
      if (v.id === 'tree-data-coverage') {
        const ids = new Set(); let entries = 0;
        for (const c of SKILL_TREE) for (const s of c.skills) { ids.add(Number(s.selfId)); entries += 1; }
        assertClose({ classes: SKILL_TREE.length, distinctSkillIds: ids.size, entries, missingDefinitions: [...ids].filter((id) => !SKILL_DEF_LEVELS.has(id)).sort((a, b) => a - b) }, v.expected, 'levelup tree data ' + v.id);
      } else if (v.id === 'multi-level-jump-final-level-once') {
        assertClose({ atJumpFrom: refTreeSkillSelection(0, v.inputs.jumpFrom, v.inputs.skillIds), atTarget: refTreeSkillSelection(0, v.inputs.targetLevel, v.inputs.skillIds), totalAwardsAtTarget: refLevelUpAwards(0, v.inputs.targetLevel).length, totalAwardsAtJumpFrom: refLevelUpAwards(0, v.inputs.jumpFrom).length }, v.expected, 'levelup jump ' + v.id);
      } else if (v.inputs.owned) {
        assertClose({ upserts: refLevelUpUpsert(v.inputs.classId, v.inputs.targetLevel, v.inputs.owned).filter((u) => v.inputs.owned.some(([id]) => id === u.selfId)) }, v.expected, 'levelup upsert ' + v.id);
      } else {
        assertClose({ skills: refTreeSkillSelection(v.inputs.classId, v.inputs.targetLevel, v.inputs.skillIds), awardCount: refLevelUpAwards(v.inputs.classId, v.inputs.targetLevel).length }, v.expected, 'levelup ' + v.id);
      }
    }
    const eligFile = JSON.parse(files.get('oracle-vectors/exp-kill-eligibility.json'));
    for (const v of eligFile.vectors) {
      // v2.1 strict 3-D 1500 kill-reward eligibility; level gap is per member post-share.
      assertClose(refKillEligibility(v.inputs), v.expected, 'eligibility ' + v.id);
    }
    const expMulFile = JSON.parse(files.get('oracle-vectors/exp-mul-application.json'));
    for (const v of expMulFile.vectors) {
      const i = v.inputs;
      // Canonical EXP+SP expMul (DEC-19); frozen runtime applies expMul to EXP
      // only (recorded parity divergence, #295/#383).
      if (i.mode === 'pet-split') {
        const exp = Number(i.exp), sp = Number(i.sp), ownerShare = Number(i.ownerShare);
        const expRate = Number(i.expRate), spRate = Number(i.spRate);
        const one = (mul) => ({
          ownerExp: Math.max(0, Math.trunc(exp * ownerShare * expRate * mul)),
          ownerSp: Math.max(0, Math.trunc(sp * ownerShare * spRate * mul)),
          petExp: Math.max(0, Math.trunc(exp * (1 - ownerShare) * expRate * mul)),
          petSp: Math.max(0, Math.trunc(sp * (1 - ownerShare) * spRate * mul)),
        });
        const a = one(i.expMul), b = one(i.expMulAlt);
        const expected = {
          ownerExp: a.ownerExp, ownerSp: a.ownerSp, petExp: a.petExp, petSp: a.petSp,
          ownerExpWithAlt: b.ownerExp, ownerSpWithAlt: b.ownerSp, petExpWithAlt: b.petExp, petSpWithAlt: b.petSp,
          spUnaffectedByExpMul: a.ownerSp === b.ownerSp && a.petSp === b.petSp,
        };
        assertClose(expected, v.expected, 'expMul pet ' + v.id);
        continue;
      }
      const killSp = refKillSpCanonical(i.shareSp, i.spRate, i.expMul);
      const killSpAlt = refKillSpCanonical(i.shareSp, i.spRate, i.expMulAlt);
      const questSp = refQuestSpCanonical(i.stepSp, i.questSpRate, i.expMul);
      const questSpAlt = refQuestSpCanonical(i.stepSp, i.questSpRate, i.expMulAlt);
      const expected = i.mode === 'kill'
        ? { exp: refKillExp(i.shareExp, i.expRate, i.expMul), sp: killSp, expWithAlt: refKillExp(i.shareExp, i.expRate, i.expMulAlt), spWithAlt: killSpAlt, spUnaffectedByExpMul: killSp === killSpAlt }
        : { exp: refQuestExp(i.stepExp, i.questExpRate, i.expMul), sp: questSp, expWithAlt: refQuestExp(i.stepExp, i.questExpRate, i.expMulAlt), spWithAlt: questSpAlt, spUnaffectedByExpMul: questSp === questSpAlt };
      assertClose(expected, v.expected, 'expMul ' + v.id);
      if (v.expected.spUnaffectedByExpMul !== (v.expected.sp === v.expected.spWithAlt)) throw new Error('expMul SP flag mismatch: ' + v.id);
    }
    const spFile = JSON.parse(files.get('oracle-vectors/sp-give-sp.json'));
    for (const v of spFile.vectors) {
      if (v.id === 'data-skill-2167-powers') {
        const row = skillRow(2167);
        assertClose({ name: row.template.name, levels: row.levels.map((lv) => ({ level: lv.level, power: lv.power })), powers: row.levels.map((lv) => lv.power) }, v.expected, 'giveSp data ' + v.id);
      } else {
        assertClose(refGiveSp(v.inputs.sp, v.inputs.power), v.expected, 'giveSp ' + v.id);
      }
    }
    const scopeFile = JSON.parse(files.get('oracle-vectors/party-scope.json'));
    for (const v of scopeFile.vectors) {
      // v2.1 canonical 1.72/>=20-exclusion/truncation+remainder scope; old JS uses 1.71/cutoff/round.
      assertClose(refPartyScope(v.inputs), {
        partySize: v.expected.partySize, eligibleCount: v.expected.eligibleCount,
        lowLevelCount: v.expected.lowLevelCount, bonusIndex: v.expected.bonusIndex,
        bonus: v.expected.bonus, poolExp: v.expected.poolExp, poolSp: v.expected.poolSp,
        expShares: v.expected.expShares, spShares: v.expected.spShares,
        remainderExp: v.expected.remainderExp, remainderSp: v.expected.remainderSp,
        channelMembersIgnored: v.expected.channelMembersIgnored,
      }, 'party scope ref ' + v.id);
      if (v.expected.channelMembersIgnored !== (v.inputs.channelExtraLevels || []).length) throw new Error('party scope channel count ' + v.id);
    }
    const dropFile = JSON.parse(files.get('oracle-vectors/npc-death-drop.json'));
    for (const v of dropFile.vectors) {
      if (v.id === 'lisvus-config-defaults') { assertClose({ playerRateDropPct: 1, playerRateDropItemPct: 70, playerRateDropEquipPct: 25, playerRateDropEquipWeaponPct: 5, playerDropLimit: 5, minLevelExclusive: 4 }, v.expected, 'npc drop config'); continue; }
      const out = refNpcDeathDrop({ ...v.inputs });
      const shape = (o) => ({ branch: o.branch, dropRollHit: o.dropRollHit, dropped: o.dropped, rngDraws: o.rngDraws });
      const expected = shape(v.expected);
      assertClose(shape(out), expected, 'npc drop ref ' + v.id);
      assertClose(v.expected.playerDropLimit, v.inputs.playerDropLimit ?? 5, 'npc drop limit ' + v.id);
      if (v.inputs.rolls) {
        assertClose(v.inputs.killerKind, 'npc', 'npc drop plan killer ' + v.id);
        assertClose(Number(v.inputs.level) >= 5, true, 'npc drop plan level ' + v.id);
        assertClose(v.expected.branch, 'npc_non_karma', 'npc drop plan branch ' + v.id);
        // Independent plan replay over the explicit roll list (drop roll then per-candidate rolls).
        const rolls = v.inputs.rolls;
        const dropChance = Number(v.inputs.playerRateDrop ?? 1);
        const limit = Number(v.inputs.playerDropLimit ?? 5);
        const hit = rolls[0] < dropChance / 100;
        let cursor = 1;
        const dropped = [];
        if (hit) {
          for (const candidate of v.inputs.candidates || []) {
            if (dropped.length >= limit) break;
            if (candidate.eligible === false) continue;
            const chancePct = candidate.equipped ? (candidate.isWeapon ? 5 : 25) : 70;
            if (rolls[cursor++] < chancePct / 100) dropped.push(Number(candidate.itemId));
          }
        }
        assertClose({ branch: 'npc_non_karma', dropRollHit: hit, dropped, rngDraws: cursor }, expected, 'npc drop plan independent ' + v.id);
      }
    }
    const questStateFile = JSON.parse(files.get('oracle-vectors/quest-state.json'));
    const qsDb = { calls: [], setCharacterQuest: (...args) => { qsDb.calls.push(args); return Promise.resolve(); } };
    const realQuestState = loadPreCutover('src/GameServer/Quest/QuestState.js', { invoke: (name) => (name === 'Database' ? qsDb : {}) });
    if (!realQuestState) throw new Error('QuestState.js replay unavailable');
    for (const v of questStateFile.vectors) {
      if (v.ruleId === 'quest.state_machine' && v.inputs.kind === 'exit') {
        qsDb.calls.length = 0;
        const session = { actor: { fetchId: () => 1 }, dataSendToMe: () => {} };
        const qs = new realQuestState(session, { id: 258 }, { state: v.inputs.current.status, variables: v.inputs.current.variables });
        qs.exit(v.inputs.repeatable);
        assertClose({ status: qs.state, variables: qs.variables }, { status: v.expected.state.status, variables: v.expected.state.variables }, 'quest exit JS ' + v.id);
        assertClose(qsDb.calls.length, 1, 'quest exit save calls ' + v.id);
      } else if (v.ruleId === 'quest.state_machine' && v.inputs.kind === 'stale') {
        qsDb.calls.length = 0;
        const session = { actor: { fetchId: () => v.inputs.loadedActorId }, dataSendToMe: () => {} };
        const qs = new realQuestState(session, { id: v.inputs.questId }, { state: v.inputs.state, variables: v.inputs.variables });
        session.actor = { fetchId: () => v.inputs.sessionActorId };
        qs.save();
        assertClose(qsDb.calls.length === 1, v.expected.saved, 'quest stale save JS ' + v.id);
        if (v.expected.saved) assertClose({ actor: qsDb.calls[0][0], quest: qsDb.calls[0][1], state: qsDb.calls[0][2], variables: qsDb.calls[0][3] }, { actor: v.inputs.sessionActorId, quest: v.inputs.questId, state: v.inputs.state, variables: v.inputs.variables }, 'quest save args ' + v.id);
      } else if (v.ruleId === 'quest.state_machine' && v.inputs.kind === 'cas') {
        assertClose(refQuestCas(v.inputs), v.expected, 'quest cas ' + v.id);
      } else if (v.ruleId === 'quest.state_machine' && v.inputs.kind === 'completed') {
        assertClose(v.inputs.status !== 'completed', v.expected.canStart, 'quest canStart ' + v.id);
      } else if (v.ruleId === 'quest.item_rewards') {
        assertClose(refQuestItem(v.inputs), v.expected, 'quest item ' + v.id);
        if (v.inputs.kind === 'trial') {
          // Independent per-quest trial mapping replay (Database.applyQuestStep).
          const trialMap = { 212: 3027, 218: 3026, 224: 3028, 229: 3029 };
          const eligible = v.inputs.equipped ? trialMap[Number(v.inputs.questId)] === Number(v.inputs.selfId) : true;
          assertClose({ eligible }, v.expected, 'quest trial independent ' + v.id);
        }
      }
    }
    const creditFile = JSON.parse(files.get('oracle-vectors/quest-kill-credit.json'));
    for (const v of creditFile.vectors) {
      if (v.inputs.kind === 'recipient') assertClose({ recipient: refQuestRecipient(v.inputs) }, v.expected, 'quest credit recipient ' + v.id);
      else if (v.inputs.kind === 'delivery') {
        assertClose(refPartyKillCreditDelivery(v.inputs), v.expected, 'quest credit delivery ' + v.id);
        assertClose(v.expected.rewardedIds.every((cid) => v.expected.deliveries[cid]?.eligible === true), true, 'quest credit rewardedIds eligible ' + v.id);
      }
      else if (v.inputs.kind === 'member') {
        const c = v.inputs;
        const eligible = c.alive && c.inWorld && !c.leaving && !c.isBot && c.distance <= 2500 && Math.abs(c.z - c.npcZ) <= 400;
        assertClose({ eligible }, v.expected, 'quest credit member ' + v.id);
      }
    }
    const beginnerFile = JSON.parse(files.get('oracle-vectors/quest-beginner-policy.json'));
    for (const v of beginnerFile.vectors) {
      const i = v.inputs;
      if (i.kind === 'policy') assertClose({ eligible: refBeginnerPolicy(i.policy, i.flag) }, v.expected, 'beginner policy ' + v.id);
      else if (i.kind === 'plan') assertClose({ plan: refBeginnerPlan(i.policy, i.flag, i.received, i.threshold, i.mage) }, v.expected, 'beginner plan ' + v.id);
      else if (i.kind === 'flag') assertClose({ flag: refBeginnerFlagForNewCharacter(i.policy, i.existingCount) }, v.expected, 'beginner flag ' + v.id);
    }
    const clanSpFile = JSON.parse(files.get('oracle-vectors/quest-clan-sp.json'));
    const clanSrc = fs.readFileSync(path.join(REPO_ROOT, 'crates/l2-clan-core/src/clan_rules_ext.rs'), 'utf8');
    const allianceConst = Number((clanSrc.match(/ALLIANCE_SP_REWARD:\s*u32\s*=\s*([0-9_]+)/) || [])[1].replace(/_/g, ''));
    const ambitionConst = Number((clanSrc.match(/AMBITION_SP_REWARD:\s*u32\s*=\s*([0-9_]+)/) || [])[1].replace(/_/g, ''));
    for (const v of clanSpFile.vectors) {
      if (v.id === 'constants') { assertClose({ q501AllianceSpReward: allianceConst, q503AmbitionSpReward: ambitionConst }, { q501AllianceSpReward: v.expected.q501AllianceSpReward, q503AmbitionSpReward: v.expected.q503AmbitionSpReward }, 'clan sp native constants'); }
      else if (v.inputs.questId === 501) { const out = refClanAllianceSp(v.inputs.spBefore, v.inputs.questSpRate); assertClose({ reward: out.reward, spAfter: out.spAfter, expGranted: 0, expMulApplied: false, takes: v.inputs.takes, gives: v.inputs.gives }, v.expected, 'q501 sp ' + v.id); }
      else if (v.inputs.questId === 503) { const out = refClanAmbitionSp(v.inputs.spBefore, v.inputs.questSpRate); assertClose({ reward: out.reward, spAfter: out.spAfter, expGranted: 0, expMulApplied: false }, v.expected, 'q503 sp ' + v.id); }
    }
    const petRewardsFile = JSON.parse(files.get('oracle-vectors/pet-rewards.json'));
    for (const v of petRewardsFile.vectors) {
      if (v.ruleId === 'pet.owner_share' && v.id.startsWith('owner-share-')) {
        const g = refPetGetExpType(v.inputs.npcId, v.inputs.level);
        assertClose({ getExpTypePct: g, ownerSharePct: refPetOwnerShare(v.inputs.npcId, v.inputs.level), petSharePct: refPetPetShare(v.inputs.npcId, v.inputs.level), controlItemId: v.inputs.controlItemId ?? null }, v.expected, 'pet owner share ref ' + v.id);
      } else if (v.ruleId === 'pet.owner_share' && v.id.startsWith('party-share-')) {
        const ownerShare = refPetPartyOwnerShare(v.inputs.getExpType, v.inputs.petDamage, v.inputs.avgMemberDamage);
        assertClose({ ownerShare, petShare: 1 - ownerShare }, v.expected, 'pet party share ref ' + v.id);
      } else if (v.ruleId === 'pet.owner_share' && v.id === 'split-c4-truncation-order') {
        assertClose({ ownerExp: Math.trunc(v.inputs.ownerShare * v.inputs.exp * v.inputs.expRate), petExp: Math.trunc((1 - v.inputs.ownerShare) * v.inputs.exp * v.inputs.expRate), ownerSp: Math.trunc(v.inputs.ownerShare * v.inputs.sp * v.inputs.spRate), petSp: Math.trunc((1 - v.inputs.ownerShare) * v.inputs.sp * v.inputs.spRate) }, v.expected, 'pet split truncation order ' + v.id);
      } else if (v.ruleId === 'pet.owner_share' && v.id === 'split-c4-expRate-expMul') {
        assertClose({ ownerExp: Math.trunc(v.inputs.ownerShare * v.inputs.exp * v.inputs.expRate * v.inputs.expMul), petExp: Math.trunc((1 - v.inputs.ownerShare) * v.inputs.exp * v.inputs.expRate * v.inputs.expMul), ownerSp: Math.trunc(v.inputs.ownerShare * v.inputs.sp * v.inputs.spRate * v.inputs.expMul), petSp: Math.trunc((1 - v.inputs.ownerShare) * v.inputs.sp * v.inputs.spRate * v.inputs.expMul) }, v.expected, 'pet split expRate expMul ' + v.id);
      } else if (v.ruleId === 'pet.owner_share') {
        assertClose(refPetOwnerSplit(v.inputs), v.expected, 'pet owner split ' + v.id);
      } else if (v.ruleId === 'pet.damage_share') {
        assertClose(refPetDamagePipeline(v.inputs), v.expected, 'pet damage ' + v.id);
      } else if (v.ruleId === 'pet.level_penalty') {
        assertClose(realPetRules.levelPenalty(v.inputs.petLevel, v.inputs.mobLevel), v.expected.penalty, 'pet level penalty JS ' + v.id);
      } else if (v.ruleId === 'pet.xp_rates_and_caps') {
        assertClose(refPetXpAward(v.inputs), v.expected, 'pet xp ' + v.id);
        assertClose(realPetRules.levelFor(v.inputs.npcId, v.expected.expAfter), v.expected.level, 'pet xp levelFor JS ' + v.id);
        assertClose(realPetRules.stats(v.inputs.npcId, 81).exp - 1, v.expected.maxExp, 'pet xp maxExp JS ' + v.id);
      } else if (v.ruleId === 'pet.reward_pipeline') {
        const ref = refPetRewardPipeline(v.inputs);
        assertClose(ref, v.expected, 'pet pipeline ref ' + v.id);
        const gap = realMob.rewards(v.inputs.baseExp, v.inputs.baseSp, ref.rewardLevel, v.inputs.npcLevel);
        assertClose({ exp: gap.exp, sp: gap.sp }, { exp: ref.gapExp, sp: ref.gapSp }, 'pet pipeline gap JS ' + v.id);
        const oh = realOverhit.resolveContext(v.inputs.overhit || {}, gap.exp);
        assertClose({ eligible: oh.eligible, adjustedExp: oh.adjustedExp }, { eligible: ref.overhit.eligible, adjustedExp: ref.overhit.adjustedExp }, 'pet pipeline overhit JS ' + v.id);
        assertClose(ref.shares, v.expected.shares, 'pet pipeline canonical shares ' + v.id);
      }
    }
    const petDeathFile = JSON.parse(files.get('oracle-vectors/pet-death-loss.json'));
    for (const v of petDeathFile.vectors) {
      const ref = refPetDeath(v.inputs);
      const keys = ['peaceExempt','quarterApplied','baseLoss','deathLoss','lostExp','expAfter','levelAfter','recovery','restored','expAfterRevive','levelAfterRevive'];
      const expected = {};
      for (const k of keys) expected[k] = v.expected[k];
      assertClose(ref, expected, 'pet death ref ' + v.id);
      assertClose(realPetRules.levelFor(v.inputs.npcId, v.expected.expAfter), v.expected.levelAfter, 'pet death levelAfter JS ' + v.id);
      assertClose(realPetRules.levelFor(v.inputs.npcId, v.expected.expAfterRevive), v.expected.levelAfterRevive, 'pet death revive level JS ' + v.id);
    }
    const festivalFile = JSON.parse(files.get('oracle-vectors/event-festival.json'));
    for (const v of festivalFile.vectors) {
      assertClose(refFestivalKill(v.inputs), v.expected, 'festival ' + v.id);
      const tag = v.inputs.festivalRun;
      const lateTag = tag && v.inputs.run && tag.counted !== true && v.inputs.actorPresent !== false;
      if (lateTag && v.expected.offeringsAdded === 0) {
        assertClose(v.expected.counted, true, 'festival ineligible consumed tag ' + v.id);
        assertClose(v.expected.respawnMs, v.inputs.now + tag.delay, 'festival ineligible respawn ' + v.id);
      }
      if (lateTag && v.expected.offeringsAdded > 0) {
        assertClose(v.expected.counted, true, 'festival eligible counted ' + v.id);
        assertClose(v.expected.respawnMs, v.inputs.now + tag.delay, 'festival eligible respawn ' + v.id);
      }
      if (!lateTag) {
        assertClose(v.expected.counted, tag ? tag.counted === true : false, 'festival early-return counted ' + v.id);
        assertClose(v.expected.respawnMs, tag ? (tag.respawn ?? null) : null, 'festival early-return respawn ' + v.id);
      }
    }
    const roundingFile = JSON.parse(files.get('oracle-vectors/f64-rounding-semantics.json'));
    const jsOps = { round: Math.round, floor: Math.floor, ceil: Math.ceil };
    for (const v of roundingFile.vectors) {
      if (v.inputs.special !== undefined) {
        const x = v.inputs.special === 'NaN' ? NaN : v.inputs.special === 'Infinity' ? Infinity : -Infinity;
        const value = jsOps[v.inputs.op](x);
        assertClose({ special: Number.isNaN(value) ? 'NaN' : value === Infinity ? 'Infinity' : '-Infinity', value: null }, v.expected, 'rounding special ' + v.id);
      } else {
        const value = jsOps[v.inputs.op](v.inputs.x);
        const negativeZero = Object.is(value, -0);
        assertClose({ value: negativeZero ? 0 : value, negativeZero }, v.expected, 'rounding ' + v.id);
      }
    }
    const rngFile = JSON.parse(files.get('oracle-vectors/rng-roll-semantics.json'));
    for (const v of rngFile.vectors) {
      const i = v.inputs;
      if (i.kind === 'roll') assertClose({ hit: i.inclusive ? i.u <= i.chance : i.u < i.chance }, v.expected, 'rng roll ' + v.id);
      else if (i.kind === 'group') {
        const chance = Math.min(100, Math.max(i.minimumChance, Math.max(0, i.overall) * i.rate));
        assertClose({ chance, hit: chance > 0 && i.roll * 100 <= chance }, v.expected, 'rng group ' + v.id);
      } else if (i.kind === 'hit') {
        const expectedRngHitChances = {
          'hit-cold-tie-miss': 0.9084615384615385,
          'hit-hot-tie-hit': 0.9084615384615385,
          'hit-cold-below-hit': 0.9084615384615385,
          'hit-low-clamp': 0.3,
          'hit-high-clamp': 0.98,
          'hit-z-diff-modifier': 0.33054938617411656,
        };
        if (!(v.id in expectedRngHitChances)) throw new Error('missing literal check for rng hit ' + v.id);
        assertClose(v.expected.chance, expectedRngHitChances[v.id], 'rng hit chance literal ' + v.id);
        if (!(v.expected.chance >= 0.3 && v.expected.chance <= 0.98)) throw new Error('rng hit out of [0.3,0.98] ' + v.id);
        assertClose(i.mode === 'cold' ? i.roll < v.expected.chance : v.expected.chance >= i.roll, v.expected.hit, 'rng hit roll ' + v.id);
      } else if (i.kind === 'weighted') {
        assertClose(refWeightedPick(i.weights, i.roll), v.expected.selectedIndex, 'rng weighted ref ' + v.id);
        const total = i.weights.reduce((a, b) => a + b, 0);
        if (total > 0) {
          const items = i.weights.map((w, index) => ({ selfId: 5000 + index, chance: w }));
          const group = { overall: 100, items };
          const selected = realRates.selectDropItem(group, 1, () => i.roll / total);
          const selectedIndex = selected === null ? null : items.indexOf(selected);
          assertClose(selectedIndex, v.expected.selectedIndex, 'rng weighted JS ' + v.id);
        }
      } else if (i.kind === 'remainder') assertClose(i.roll * 100 < i.remainder, v.expected.bonus, 'rng remainder ' + v.id);
      else if (i.kind === 'crit') {
        const critical = realFormulas.rollCritical(i.ratePermille, () => i.roll);
        assertClose(critical, v.expected.critical, 'rng crit JS ' + v.id);
      }
    }
    const tableFile = JSON.parse(files.get('oracle-vectors/c4-table-schema.json'));
    for (const v of tableFile.vectors) {
      if (v.id === 'experience-table') {
        assertClose({ length: C4_TABLE.length, first: C4_TABLE[0], last: C4_TABLE[C4_TABLE.length - 1], strictlyIncreasing: C4_TABLE.every((x, idx) => idx === 0 || x > C4_TABLE[idx - 1]), c4CapThreshold: C4_TABLE[78], c4MaxAllowedExp: C4_TABLE[78] - 1, level78StartThreshold: C4_TABLE[77] }, v.expected, 'table exp ' + v.id);
      } else if (v.id === 'pet-stats-table') {
        const ids = [...new Set(PET_STATS.rows.map((r) => r.npcId))].sort((a, b) => a - b);
        const counts = Object.fromEntries(ids.map((id) => [id, PET_STATS.rows.filter((r) => r.npcId === id).length]));
        const levelsOk = ids.every((id) => { const rows = PET_STATS.rows.filter((r) => r.npcId === id).map((r) => r.level).sort((a, b) => a - b); return rows[0] === 1 && rows[rows.length - 1] === 81 && rows.length === 81; });
        assertClose({ rows: PET_STATS.rows.length, npcIds: ids, rowsPerNpc: counts, levels1to81: levelsOk, maxExpSentinel: { 12077: refPetStats(12077, 81).exp, 12780: refPetStats(12780, 81).exp, 12564: refPetStats(12564, 81).exp } }, v.expected, 'table pets ' + v.id);
      } else if (v.id === 'active-skills-table') {
        const activeSkillsDisk = readRepoJson('data/Skills/Active/active.json');
        const activePowers = (id) => skillRow(id).levels.map((lv) => lv.power);
        assertClose({ count: activeSkillsDisk.length, uniqueIds: new Set(activeSkillsDisk.map((s) => Number(s.selfId))).size, skill1016Powers: activePowers(1016), skill1254Powers: activePowers(1254), skill2014: skillRow(2014).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })), skill2049: skillRow(2049).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })), skill2062: skillRow(2062).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })), skill2167: skillRow(2167).levels.map((lv) => ({ level: lv.level, power: lv.power })), skill2179: skillRow(2179).levels.map((lv) => ({ power: lv.power, itemId: lv.itemId })) }, v.expected, 'table active ' + v.id);
      } else if (v.id === 'skill-tree-table') {
        const ids = new Set(); let entries = 0; let pMin = Infinity, pMax = -Infinity;
        for (const c of SKILL_TREE) for (const s of c.skills) { ids.add(Number(s.selfId)); entries += 1; for (const row of s.levels || []) { pMin = Math.min(pMin, Number(row.pLevel)); pMax = Math.max(pMax, Number(row.pLevel)); } }
        assertClose({ classes: SKILL_TREE.length, distinctSkillIds: ids.size, entries, missingDefinitions: [...ids].filter((id) => !SKILL_DEF_LEVELS.has(id)).length, pLevelMin: pMin, pLevelMax: pMax }, v.expected, 'table tree ' + v.id);
      } else if (v.id === 'data-audit-baseline') {
        const baseline = readRepoJson('verification/c4/data-audit/d2-baseline.json');
        assertClose({ baselineId: baseline.baselineId, sourceFiles: Object.keys(baseline.sourceFiles || {}).length, sections: Object.keys(baseline.expected || {}).length }, v.expected, 'table baseline ' + v.id);
      }
    }
  }
}

// ===========================================================================
// D3 full-coverage pass: stats-base, hit-land, damage-formulas, requirements,
// skillreq. Reference values are computed from the C4/pre-cutover JS formulas
// and public repo data; no expected value is produced by calling Rust.
// ===========================================================================
function d3Clamp(v, lo, hi) {
  const n = Number(v);
  if (!Number.isFinite(n)) return lo;
  return Math.max(lo, Math.min(hi, n));
}
function d3Round(x) { return Math.round(Number(x)); }
function d3Finite(x, fallback) { return Number.isFinite(Number(x)) ? Number(x) : fallback; }
function d3BaseStatPct(kind, value) {
  const k = Number(kind);
  if (!Number.isInteger(k) || k < 0 || k > 5) return 0;
  const table = BASE_STAT_TABLES[k];
  const num = Number(value);
  let idx;
  if (!Number.isFinite(num) || num <= 1) idx = 1;
  else if (num >= 99) idx = 99;
  else idx = Math.trunc(num);
  idx = Math.max(1, Math.min(99, idx));
  return table[idx];
}
function d3BaseStatMod(kind, value) { return (100 + d3BaseStatPct(kind, value)) / 100; }
const D3_STAT_NAMES = ["STR", "DEX", "CON", "INT", "WIT", "MEN"];
function d3StatName(kind) { const k = Number(kind); return k >= 0 && k <= 5 ? D3_STAT_NAMES[k] : "UNKNOWN" + String(kind); }
function d3ApplyBaseStatMod(base, add, mul) {
  const a = d3Finite(add, 0);
  const m = d3Finite(mul, 1);
  return Math.max(1, Math.round((Number(base) + a) * m));
}
function d3LevelMod(level) { return (Number(level) + 89) / 100; }
const D3_CLASS_VITALS = readRepoJson("data/Templates/class-vitals.json").classes;
function d3VitalRow(rows, level) {
  const idx = Math.min(rows.length, Math.max(1, Math.floor(Number(level) || 1))) - 1;
  return Number(rows[idx]);
}
function d3VitalsForStats(classId, level, effCon, effMen, caps = {}) {
  const cls = D3_CLASS_VITALS[String(Number(classId))] || D3_CLASS_VITALS["0"];
  const conMod = d3BaseStatMod(2, effCon);
  const menMod = d3BaseStatMod(5, effMen);
  const baseHp = d3VitalRow(cls.hp, level);
  const baseMp = d3VitalRow(cls.mp, level);
  const baseCp = d3VitalRow(cls.cp, level);
  const maxHpMul = d3Finite(caps.maxHpMul, 1);
  const maxHpAdd = d3Finite(caps.maxHpAdd, 0);
  const maxMpMul = d3Finite(caps.maxMpMul, 1);
  const maxMpAdd = d3Finite(caps.maxMpAdd, 0);
  const maxCpMul = d3Finite(caps.maxCpMul, 1);
  const maxCpAdd = d3Finite(caps.maxCpAdd, 0);
  const armorBonusMp = d3Finite(caps.armorBonusMp, 0);
  return {
    baseHp: baseHp * conMod,
    baseMp: baseMp * menMod,
    baseCp: baseCp * conMod,
    maxHp: Math.max(1, (baseHp * conMod) * maxHpMul + maxHpAdd),
    maxMp: Math.max(1, (baseMp * menMod + armorBonusMp) * maxMpMul + maxMpAdd),
    maxCp: Math.max(0, (baseCp * conMod) * maxCpMul + maxCpAdd),
  };
}
function d3MaxLoad(effCon, mul = 1, add = 0) {
  return d3BaseStatMod(2, effCon) * 69000 * d3Finite(mul, 1) + d3Finite(add, 0);
}
function d3PAtk(level, str, wpnPAtk) { return d3LevelMod(level) * d3BaseStatMod(0, str) * Number(wpnPAtk); }
function d3MAtk(level, intStat, wpnMAtk) { return Math.pow(d3LevelMod(level), 2) * Math.pow(d3BaseStatMod(3, intStat), 2) * Number(wpnMAtk); }
function d3PDef(level, armorPDef) { return d3LevelMod(level) * (Number(armorPDef) + 4); }
function d3MDef(level, men, armorMDef) { return d3LevelMod(level) * d3BaseStatMod(5, men) * Number(armorMDef); }
function d3Accuracy(level, dex, wpnAccur, add = 0) { return Math.sqrt(Math.max(0, Number(dex))) * 6 + Number(level) + Number(wpnAccur) + Number(add); }
function d3Evasion(level, dex, armorEvasion, add = 0, mul = 1) { return Math.round((Math.sqrt(Math.max(0, Number(dex))) * 6 + Number(level) + Number(armorEvasion) + Number(add)) * mul); }
function d3CollectiveCrit(dex, wpnCrit, mul = 1, add = 0) { return d3Clamp(d3BaseStatMod(1, dex) * Number(wpnCrit) * mul + add, 0, 500); }
function d3AtkSpd(dex, wpnAtkSpd, mul = 1) { return d3Clamp(Math.round(Math.round(d3BaseStatMod(1, dex) * Number(wpnAtkSpd)) * mul), 1, 1500); }
function d3CastSpd(wit, mul = 1) { return d3Clamp(Math.round(333 * d3BaseStatMod(4, wit) * mul), 1, 1999); }
function d3Speed(dex, baseSpeed, add = 0, mul = 1) { return d3Clamp(Math.round((d3BaseStatMod(1, dex) * Number(baseSpeed) + add) * mul), 0, 250); }
function d3RefPassiveRequirements(req, actual) {
  if (!req) return true;
  const weaponKinds = req.weaponKinds || [];
  if (weaponKinds.length && !weaponKinds.includes(actual.weaponKind)) return false;
  if (req.armorKind && req.armorKind !== actual.armorKind) return false;
  if (req.armorSetKind && req.armorSetKind !== actual.armorSetKind) return false;
  if (req.excludedArmorSetKinds && req.excludedArmorSetKinds.includes(actual.armorSetKind)) return false;
  if (req.shield === true && !actual.hasShield) return false;
  return true;
}
function d3RefCondition(cond, actual) {
  if (!cond) return true;
  if (cond.hpPercentAtMost !== undefined && cond.hpPercentAtMost !== null) {
    const maxHp = Number(actual.maxHp);
    if (!(maxHp > 0)) return false;
    if (Number(actual.hp) * 100 > maxHp * Number(cond.hpPercentAtMost)) return false;
  }
  if (cond.night !== undefined && Boolean(actual.isNight) !== Boolean(cond.night)) return false;
  if (cond.seated !== undefined && Boolean(actual.seated) !== Boolean(cond.seated)) return false;
  if (cond.moving !== undefined && Boolean(actual.moving) !== Boolean(cond.moving)) return false;
  if (cond.walking !== undefined && Boolean(actual.walking) !== Boolean(cond.walking)) return false;
  if (cond.standing === true && actual.seated) return false;
  return true;
}
function d3RefSituationalCrit(baseCritRate, position, entries = []) {
  let mul = 1;
  let add = 0;
  for (const entry of entries) {
    if (!entry || entry.position !== position) continue;
    for (const [key, value] of Object.entries(entry.stats || {})) {
      if (key === "pCritRateMul") mul *= Number(value);
      else if (key === "pCritRateAdd") add += Number(value);
    }
  }
  return d3Clamp(Number(baseCritRate) * mul + add, 0, 500);
}
function buildStatsBase() {
  const citations = ["l2solo-js-c4-rules-native", "l2solo-js-formulas", "l2solo-js-effect-stats", "l2solo-data-class-vitals", "lisvus-basestats-xml", "lisvus-basestats-wit", "l2solo-rust-c4-rules-verified"];
  const vectors = [];
  // stats.base_stat_tables: 626 canonical C4 table cases migrated from the QA reference fixture.
  const refFixture = readRepoJson("crates/l2-server/tests/fixtures/c4_reference_vectors.json");
  for (const c of refFixture.baseStatBonus.cases) {
    const pct = d3BaseStatPct(c.statKind, c.statVal);
    if (pct !== c.expectedPct) throw new Error("base stat table mismatch " + c.statKind + "/" + c.statVal);
    vectors.push(vec(
      "stats.base_stat_tables", "base-" + d3StatName(c.statKind) + "-" + c.statVal,
      { statKind: c.statKind, statVal: c.statVal },
      { bonusPct: pct, mod: (100 + pct) / 100 },
      "integer+f64", citations, "reference_data_comparison",
    ));
  }
  // stats.base_stat_composition
  const compCases = [
    [10, 0, 1], [10, 5, 1], [10, 0, 1.2], [10, 5, 1.2], [10, -20, 1], [10, 0.5, 1],
    [20, -4.5, 1], [20, 0, 0.8], [1, 0, 5], [99, 100, 2], [43, 0, 1], [43, 7, 1.1],
  ];
  for (const [base, add, mul] of compCases) {
    vectors.push(vec(
      "stats.base_stat_composition", "comp-" + base + "-" + add + "-" + mul,
      { base, add, mul }, { effective: d3ApplyBaseStatMod(base, add, mul) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  // stats.hard_caps: 40 C4 cap cases migrated from the QA caps fixture.
  const capSpecs = [
    ["clampCritRate", (v) => d3Clamp(v, 0, 500)],
    ["clampPatkSpd", (v) => d3Clamp(v, 1, 1500)],
    ["clampCastSpd", (v) => d3Clamp(v, 1, 1999)],
    ["clampRunSpd", (v) => d3Clamp(v, 0, 250)],
    ["clampBaseStatIndex", (v) => d3Clamp(v, 1, 99)],
  ];
  for (const [name, fn] of capSpecs) {
    for (const c of refFixtureParity().caps[name]) {
      const expected = fn(c.input);
      if (expected !== c.expected) throw new Error("cap mismatch " + name + " " + c.input);
      vectors.push(vec(
        "stats.hard_caps", "cap-" + name + "-" + c.input,
        { clamp: name, value: c.input }, { value: expected },
        "integer", citations, "reference_data_comparison",
      ));
    }
  }
  // stats.attack_defense_formulas
  const pAtkCases = [[1, 20, 10, 1, 0], [20, 30, 60, 1.2, 5], [40, 43, 100, 1.15, 20], [78, 99, 250, 1.5, 0], [1, 1, 1, 1, 0]];
  for (const [level, str, wpn, mul, add] of pAtkCases) {
    const raw = d3PAtk(level, str, wpn);
    vectors.push(vec(
      "stats.attack_defense_formulas", "patk-" + level + "-" + str + "-" + wpn,
      { formula: "pAtk", level, str, wpnPAtk: wpn, pAtkMul: mul, pAtkAdd: add },
      { pAtk: Math.round(Math.round(raw) * mul) + add },
      "f64+integer", citations, "reference_formula",
    ));
  }
  const mAtkCases = [[1, 20, 10, 1, 0], [20, 30, 60, 1.2, 5], [40, 43, 100, 1.15, 20], [78, 99, 250, 1.5, 0]];
  for (const [level, intStat, wpn, mul, add] of mAtkCases) {
    const raw = d3MAtk(level, intStat, wpn);
    vectors.push(vec(
      "stats.attack_defense_formulas", "matk-" + level + "-" + intStat + "-" + wpn,
      { formula: "mAtk", level, int: intStat, wpnMAtk: wpn, mAtkMul: mul, mAtkAdd: add },
      { mAtk: Math.round(raw * mul) + add },
      "f64+integer", citations, "reference_formula",
    ));
  }
  const pDefCases = [[1, 30, 1, 0], [20, 80, 1.2, 5], [40, 150, 1.15, 20], [78, 300, 1.5, 0]];
  for (const [level, armor, mul, add] of pDefCases) {
    const raw = d3PDef(level, armor);
    vectors.push(vec(
      "stats.attack_defense_formulas", "pdef-" + level + "-" + armor,
      { formula: "pDef", level, armorPDef: armor, pDefMul: mul, pDefAdd: add },
      { pDef: Math.round(Math.round(raw) * mul) + add },
      "f64+integer", citations, "reference_formula",
    ));
  }
  const mDefCases = [[1, 20, 30, 1, 0], [20, 30, 80, 1.2, 5], [40, 43, 150, 1.15, 20], [78, 99, 300, 1.5, 0]];
  for (const [level, men, armor, mul, add] of mDefCases) {
    vectors.push(vec(
      "stats.attack_defense_formulas", "mdef-" + level + "-" + men + "-" + armor,
      { formula: "mDef", level, men, armorMDef: armor, mDefMul: mul, mDefAdd: add },
      { mDef: Math.round(d3MDef(level, men, armor) * mul) + add },
      "f64+integer", citations, "reference_formula",
    ));
  }
  // stats.accuracy_evasion_crit_speed
  for (const [level, dex, wpnAccur, add] of [[1, 20, 0, 0], [20, 30, 5, 3], [40, 40, 10, 0], [78, 99, 25, 7]]) {
    vectors.push(vec(
      "stats.accuracy_evasion_crit_speed", "accuracy-" + level + "-" + dex,
      { formula: "accuracy", level, dex, wpnAccur, pAccuracyCombatAdd: add },
      { accuracy: d3Accuracy(level, dex, wpnAccur, add) },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [level, dex, armorEvasion, add, mul] of [[1, 20, 0, 0, 1], [20, 30, 5, 3, 1.2], [40, 40, 10, 0, 1], [78, 99, 25, 7, 1.5]]) {
    vectors.push(vec(
      "stats.accuracy_evasion_crit_speed", "evasion-" + level + "-" + dex,
      { formula: "evasion", level, dex, armorEvasion, pEvasionRateAdd: add, pEvasionMul: mul },
      { evasion: d3Evasion(level, dex, armorEvasion, add, mul) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  for (const [dex, wpnCrit, mul, add] of [[20, 80, 1, 0], [30, 80, 1.5, 50], [99, 500, 10, 500], [20, 80, 1, -500], [1, 80, 1, 0]]) {
    vectors.push(vec(
      "stats.accuracy_evasion_crit_speed", "crit-" + dex + "-" + wpnCrit + "-" + mul + "-" + add,
      { formula: "critical", dex, weaponCrit: wpnCrit, pCritRateMul: mul, pCritRateAdd: add },
      { critical: d3CollectiveCrit(dex, wpnCrit, mul, add) },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [dex, wpn, mul] of [[20, 278, 1], [30, 333, 1.2], [99, 1500, 2]]) {
    vectors.push(vec(
      "stats.accuracy_evasion_crit_speed", "atkspd-" + dex + "-" + wpn + "-" + mul,
      { formula: "atkSpd", dex, weaponAtkSpd: wpn, pAtkSpdMul: mul },
      { atkSpd: d3AtkSpd(dex, wpn, mul) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  for (const [wit, mul] of [[20, 1], [30, 1.2], [99, 2]]) {
    vectors.push(vec(
      "stats.accuracy_evasion_crit_speed", "castspd-" + wit + "-" + mul,
      { formula: "castSpd", wit, castSpdMul: mul },
      { castSpd: d3CastSpd(wit, mul) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  for (const [dex, baseSpeed, add, mul] of [[20, 115, 0, 1], [30, 120, 10, 0.5], [99, 250, 0, 2], [20, 115, -500, 1]]) {
    vectors.push(vec(
      "stats.accuracy_evasion_crit_speed", "speed-" + dex + "-" + baseSpeed + "-" + add + "-" + mul,
      { formula: "speed", dex, baseSpeed, runSpdAdd: add, runSpdMul: mul },
      { speed: d3Speed(dex, baseSpeed, add, mul) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  // stats.vitals_and_load
  const vitalCases = [
    [0, 1, 20, 20, {}], [0, 40, 43, 20, {}], [10, 20, 20, 30, {}], [53, 78, 43, 43, {}],
    [0, 0, 20, 20, {}], [0, 999, 20, 20, {}], [0, 40, 43, 20, { maxHpMul: 1.2, maxHpAdd: 50, maxMpMul: 1.1, maxMpAdd: 20, maxCpMul: 1.3, maxCpAdd: 10, armorBonusMp: 40 }],
  ];
  for (const [classId, level, con, men, caps] of vitalCases) {
    const v = d3VitalsForStats(classId, level, con, men, caps);
    vectors.push(vec(
      "stats.vitals_and_load", "vitals-" + classId + "-" + level + "-" + con + "-" + men + (Object.keys(caps).length ? "-caps" : ""),
      { classId, level, effCon: con, effMen: men, caps },
      { baseHp: v.baseHp, baseMp: v.baseMp, baseCp: v.baseCp, maxHp: v.maxHp, maxMp: v.maxMp, maxCp: v.maxCp },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [con, mul, add] of [[20, 1, 0], [43, 1, 0], [99, 1.5, 100], [1, 0.5, 0]]) {
    vectors.push(vec(
      "stats.vitals_and_load", "maxload-" + con + "-" + mul + "-" + add,
      { formula: "maxLoad", effCon: con, maxLoadMul: mul, maxLoadAdd: add },
      { maxLoad: d3MaxLoad(con, mul, add) },
      "f64", citations, "reference_formula",
    ));
  }
  // stats.conditional_stat_gating
  const gateCases = [
    ["weapon-match", { weaponKinds: ["Weapon.Sword"], armorKind: "Armor.Light", shield: true }, { weaponKind: "Weapon.Sword", armorKind: "Armor.Light", hasShield: true }, null, true],
    ["weapon-mismatch", { weaponKinds: ["Weapon.Sword"] }, { weaponKind: "Weapon.Bow", armorKind: "", hasShield: false }, null, false],
    ["armor-mismatch", { armorKind: "Armor.Heavy" }, { armorKind: "Armor.Light", hasShield: false }, null, false],
    ["set-match", { armorSetKind: "Armor.Light" }, { armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, null, true],
    ["excluded-set", { excludedArmorSetKinds: ["Armor.Light"] }, { armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, null, false],
    ["shield-missing", { shield: true }, { weaponKind: "Weapon.Sword", armorKind: "Armor.Light", hasShield: false }, null, false],
    ["hp-at-threshold", null, { hp: 50, maxHp: 100 }, { hpPercentAtMost: 50 }, true],
    ["hp-above-threshold", null, { hp: 50.1, maxHp: 100 }, { hpPercentAtMost: 50 }, false],
    ["night-match", null, { isNight: true }, { night: true }, true],
    ["night-mismatch", null, { isNight: false }, { night: true }, false],
    ["seated-match", null, { seated: true }, { seated: true }, true],
    ["moving-mismatch", null, { moving: false }, { moving: true }, false],
    ["standing-rejects-seated", null, { seated: true }, { standing: true }, false],
    ["zero-max-hp-fails", null, { hp: 50, maxHp: 0 }, { hpPercentAtMost: 50 }, false],
  ];
  for (const [id, req, actual, cond, applies] of gateCases) {
    const ok = d3RefPassiveRequirements(req, actual) && d3RefCondition(cond, actual);
    if (ok !== applies) throw new Error("gating reference mismatch " + id);
    vectors.push(vec(
      "stats.conditional_stat_gating", "gate-" + id,
      { requirements: req, situation: actual, condition: cond },
      { applies: ok }, "boolean", citations, "reference_formula",
    ));
  }
  // stats.situational_stat_multipliers: parse the behind-target equipment/SA blocks.
  const equipSource = pinnedText("crates/l2-items-core/src/equipment_skills_data.rs") || "";
  const behindEntries = [];
  for (const m of equipSource.matchAll(/behind_target: Some\(true\), stats: &\[([^\]]*)\]/g)) {
    const stats = {};
    for (const km of m[1].matchAll(/key: "([^"]+)", val: (-?[0-9.]+)/g)) stats[km[1]] = Number(km[2]);
    behindEntries.push(stats);
  }
  const pCritMulEntries = behindEntries.filter((s) => s.pCritRateMul !== undefined).map((s) => s.pCritRateMul);
  const pCritAddEntries = behindEntries.filter((s) => s.pCritRateAdd !== undefined).map((s) => s.pCritRateAdd);
  for (const [mulIndex, mul] of pCritMulEntries.entries()) {
    const expected = d3RefSituationalCrit(100, "behind", [{ position: "behind", stats: { pCritRateMul: mul } }]);
    vectors.push(vec(
      "stats.situational_stat_multipliers", "situational-behind-mul-" + mul + "-" + mulIndex,
      { baseCritRate: 100, position: "behind", entries: [{ position: "behind", stats: { pCritRateMul: mul } }] },
      { critRate: expected }, "f64", citations, "data_scan",
    ));
  }
  for (const add of pCritAddEntries) {
    const expected = d3RefSituationalCrit(100, "behind", [{ position: "behind", stats: { pCritRateAdd: add } }]);
    vectors.push(vec(
      "stats.situational_stat_multipliers", "situational-behind-add-" + add,
      { baseCritRate: 100, position: "behind", entries: [{ position: "behind", stats: { pCritRateAdd: add } }] },
      { critRate: expected }, "f64", citations, "data_scan",
    ));
  }
  vectors.push(vec(
    "stats.situational_stat_multipliers", "situational-front-does-not-match-behind",
    { baseCritRate: 100, position: "front", entries: [{ position: "behind", stats: { pCritRateMul: 1.71 } }] },
    { critRate: 100 }, "f64", citations, "reference_formula",
  ));
  vectors.push(vec(
    "stats.situational_stat_multipliers", "situational-behind-clamped-500",
    { baseCritRate: 400, position: "behind", entries: [{ position: "behind", stats: { pCritRateMul: 2 } }, { position: "behind", stats: { pCritRateAdd: 220 } }] },
    { critRate: 500 }, "f64", citations, "reference_formula",
  ));
  vectors.push(vec(
    "stats.situational_stat_multipliers", "situational-data-audit",
    { audit: "behind-target-equipment-blocks" },
    { behindEntryCount: behindEntries.length, pCritRateMulValues: pCritMulEntries.sort((a, b) => a - b), pCritRateAddValues: pCritAddEntries },
    "integer+data", citations, "data_scan",
  ));
  addFile("stats-base.json", makeFile(
    ["stats.base_stat_tables", "stats.base_stat_composition", "stats.hard_caps", "stats.attack_defense_formulas", "stats.accuracy_evasion_crit_speed", "stats.vitals_and_load", "stats.conditional_stat_gating", "stats.situational_stat_multipliers"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison", "data_scan"], citationIds: [] },
    vectors,
  ));
}
let D3_PARITY_FIXTURE_CACHE = null;
function refFixtureParity() {
  if (!D3_PARITY_FIXTURE_CACHE) D3_PARITY_FIXTURE_CACHE = readRepoJson("crates/l2-server/tests/fixtures/c4_parity_vectors.json");
  return D3_PARITY_FIXTURE_CACHE;
}
let D3_REFERENCE_FIXTURE_CACHE = null;
function refFixtureReference() {
  if (!D3_REFERENCE_FIXTURE_CACHE) D3_REFERENCE_FIXTURE_CACHE = readRepoJson("crates/l2-server/tests/fixtures/c4_reference_vectors.json");
  return D3_REFERENCE_FIXTURE_CACHE;
}

// ---------------------------------------------------------------------------
// hit-land: hit.physical, hit.attack_timing, hit.shield_block, hit.blow_land,
// magic.success_rate, magic.resist_outcome, hit.effect_land, hit.lethal_strike,
// hit.cast_break.
// ---------------------------------------------------------------------------
function d3ShieldBlockRate(shieldRate, dex, facing, bow) {
  const rate = Number(shieldRate) || 0;
  if (rate <= 0 || !facing) return 0;
  const base = rate * d3BaseStatMod(1, d3Clamp(dex, 0, 99));
  return bow ? base * 1.3 : base;
}
function d3ShieldChances(dexFactor, shieldRate, dex, facing, bow) {
  const rate = d3ShieldBlockRate(shieldRate, dex, facing, bow);
  if (!(rate > 0)) return { perfect: 0, succeed: 0 };
  const block = Math.min(rate / 100, 1);
  const conditional = 2 * Number(dexFactor) / 100;
  return { perfect: block * conditional, succeed: block * (1 - conditional) };
}
// Final target shield target: roll shield block first (rate > rollBlock*100,
// strict); only after a successful block roll the conditional perfect block
// (rollPerfect*100 <= 2 * target DEX factor, inclusive). rollPerfect is ignored
// when the block roll fails.
function d3ShieldOutcome(dexFactor, shieldRate, dex, facing, bow, rolls) {
  const rate = d3ShieldBlockRate(shieldRate, dex, facing, bow);
  if (rate <= 0) return "failed";
  if (rate > rolls[0] * 100) return rolls[1] * 100 <= 2 * Number(dexFactor) ? "perfect" : "succeed";
  return "failed";
}
function d3BlowLocBonus(behind, front) { return behind ? 1.3 : (front ? 1.0 : 1.1); }
function d3BlowHeightBonus(zDiff) {
  const z = Math.max(-25, Math.min(25, Number(zDiff) || 0));
  return 1 + (z * 0.8 + 10) / 100;
}
function d3BlowLandChance(dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front) {
  const raw = d3BlowLocBonus(behind, front) * d3BlowHeightBonus(zDiff) * Number(dexFactor) * Number(blowRateFactor) *
    ((Number(blowChanceParam) + 100) / 100) * Number(casterBlowMult);
  return Math.min(80, raw);
}
function d3BlowLands(dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front, roll) {
  return Number(roll) * 100 < d3BlowLandChance(dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front);
}
function d3SpoilThreshold(attackerLevel, targetLevel, magicLevel) {
  const eff = Number(magicLevel) > 0 ? Number(magicLevel) : (Number(attackerLevel) || 1);
  return Math.round(Math.pow(1.3, (Number(targetLevel) || 1) - eff) * 100);
}
// Final target magic outcome damage: magic crit x4 is applied to the
// outcome-scaled base in every branch (full base, half base/2, full-failure
// base 1) and the final integer conversion truncates toward zero with no
// minimum-1 guard.
function d3MagicOutcomeDamage(damage, outcome, magicCritical = false) {
  const scaled = outcome === "full" ? damage : outcome === "half" ? damage / 2 : 1;
  const raw = magicCritical ? 4 * scaled : scaled;
  return refTruncTowardZero(raw);
}
function d3DebuffResistStat(traitName, effect) {
  const t = String(traitName || "").trim().toLowerCase();
  const e = String(effect || "").trim().toLowerCase();
  const token = t || e;
  const map = {
    shock: 2, stun: 2, bleed: 2,
    poison: 5, mental: 5, derangement: 5, silence: 5, mute: 5, fear: 5, cancel: 5, warrior_bane: 5, mage_bane: 5, curse: 5,
    sleep: 4, hold: 4, root: 4, paralyze: 4, petrify: 4,
  };
  if (map[token] !== undefined) return map[token];
  if (map[e] !== undefined) return map[e];
  return 255;
}
function d3ResolveLevelDepend(explicit, effect, effectTrait, traitName) {
  if (explicit !== null && explicit !== undefined && Number.isFinite(Number(explicit))) return Number(explicit);
  const e = String(effect || "").trim().toLowerCase();
  const et = String(effectTrait || "").trim() || String(traitName || "").trim().toLowerCase();
  return (e === "paralyze" || e === "fear" || et === "paralyze" || et === "fear") ? 1 : 2;
}
function d3DebuffStatResistMultiplier(resistStat, targetBaseStat) {
  if (![2, 4, 5].includes(resistStat)) return 1;
  const bonus = Math.max(0, d3BaseStatMod(resistStat, targetBaseStat));
  return Math.max(0, 2 - Math.sqrt(bonus));
}
function d3EffectLand(input) {
  const base = Number.isFinite(Number(input.baseChance)) ? Number(input.baseChance) : 80;
  const magic = !!input.magic;
  const mAtk = d3Finite(input.mAtk, 0);
  const rawMDef = Number(input.mDef);
  const mDef = Number.isFinite(rawMDef) ? Math.max(1, rawMDef) : 1;
  const spiritshot = !!input.spiritshot;
  const blessed = !!input.blessedSpiritshot;
  const atkLevel = d3Finite(input.attackerLevel, 1);
  const tgtLevel = d3Finite(input.targetLevel, 1);
  const magicLevel = d3Finite(input.magicLevel, 0);
  const levelDepend = d3ResolveLevelDepend(input.levelDepend, input.effect, input.effectTrait, input.trait);
  const resistModifier = Math.max(0, d3Finite(input.resistModifier, 1));
  if (resistModifier <= 0) return 0;
  const effMagicLv = magicLevel > 0 ? magicLevel : (atkLevel > 0 ? atkLevel : 1);
  const effTgtLv = tgtLevel > 0 ? tgtLevel : 1;
  const lvDiff = Math.min(0, effMagicLv - effTgtLv + 3);
  const resistStat = d3DebuffResistStat(input.effectTrait || input.trait, input.effect);
  const targetStat = [1, 2, 3, 4, 5, 6].includes(resistStat) ? d3Finite(input.targetBaseStat, 20) : 30;
  let rate = (lvDiff * levelDepend + base + 30 - targetStat) * resistModifier;
  if (magic) {
    if (rawMDef === Infinity) return 0;
    let effAtk = Math.max(1, mAtk);
    if (blessed) effAtk *= 4;
    else if (spiritshot) effAtk *= 2;
    rate *= (Math.sqrt(effAtk) / mDef) * 11;
  }
  if (!Number.isFinite(rate)) return 0;
  return d3Clamp(rate, 0, 95);
}
function d3LethalChance(attackerLevel, targetLevel, magicLevel) {
  const atk = Math.max(1, Number(attackerLevel) || 1);
  const tgt = Math.max(1, Number(targetLevel) || 1);
  const magic = Number(magicLevel) || 0;
  if (magic <= 0) return 2 * (atk / tgt);
  const delta = Math.floor((magic + atk) / 2) - 1 - tgt;
  if (delta >= -3) return 2 * (atk / tgt);
  if (delta >= -9) return -3 * Math.trunc(2 / delta);
  return 2 / 15;
}
function d3LethalOutcome(input) {
  const maxHp = Number(input.maxHp) || 0;
  const hp = Number(input.hp) || 0;
  if (maxHp <= 1 || hp <= 1) return null;
  if (input.sourceFormula) {
    if (input.guarded) return null;
    const chance = d3LethalChance(input.attackerLevel, input.targetLevel, input.magicLevel);
    return chance > input.roll * 100 ? { kind: "lethal", hp: 1 } : null;
  }
  if ((Number(input.killChance) || 0) > 0 && input.killChance >= input.roll * 100) return { kind: "kill", hp: 1 };
  if ((Number(input.halfKillChance) || 0) > 0 && input.halfKillChance >= input.roll * 100) return { kind: "half", hp: Math.max(1, Math.floor(maxHp / 2)) };
  return null;
}
function d3CastBreakChance(damage, maxHp, targetLevel, attackerLevel, _isCrit, _isMagic, cancelAdd = 0, men = 20, cancelMul = 1) {
  const dmg = Number(damage);
  const max = Number(maxHp);
  if (!Number.isFinite(dmg) || !Number.isFinite(max) || dmg <= 0 || max <= 0) return 0;
  const mul = Number.isFinite(Number(cancelMul)) ? Number(cancelMul) : 1;
  const add = Number.isFinite(Number(cancelAdd)) ? Number(cancelAdd) : 0;
  const adjDamage = Math.max(0, Math.trunc(dmg * mul + add));
  const ratio = adjDamage / max;
  const threshold = Number(targetLevel) + Number(men) * 0.125 - Number(attackerLevel);
  if (threshold < ratio * 100) {
    return Math.max(0, Math.min(98, Math.floor(ratio * 200)));
  }
  return 5;
}
function buildHitLand() {
  const citations = ["l2solo-js-hit-rules", "l2solo-js-attack", "l2solo-js-formulas", "l2solo-js-game-time", "l2solo-js-c4-skill-effects", "l2solo-js-cold-combat-profile", "lisvus-formulas-combat"];
  const vectors = [];
  // hit.physical context matrix (non-saturating acc/eva=20/40 separates front 1.0 / side 1.2 / behind 1.3; z slope + cutoff bands)
  const hitCtx = [
    ["neutral", 20, 40, false, true, false, 0], ["behind", 20, 40, true, false, false, 0], ["side", 20, 40, false, false, false, 0],
    ["front-low-z", 20, 40, false, true, false, -60], ["front-high-z", 20, 40, false, true, false, 60],
    ["night-behind-high-z", 20, 40, true, false, true, 60], ["acc-high", 200, 0, false, true, false, 0],
    ["eva-high", 0, 500, false, true, false, 0], ["z-boundary-50", 20, 40, false, true, false, 50],
    ["z-boundary-51", 20, 40, false, true, false, 51], ["z-boundary-51-neg", 20, 40, false, true, false, -51],
    ["z-slope-uphill", 20, 20, false, true, false, -300], ["z-slope-downhill", 20, 20, false, true, false, 700],
    ["z-cutoff-above", 20, 20, false, true, false, -501], ["z-cutoff-below", 20, 20, false, true, false, 1100],
  ];
  for (const [id, accuracy, evasion, behind, front, night, zDiff] of hitCtx) {
    const context = { behind, front, night };
    const expected = refHitChance(accuracy, evasion, context, zDiff);
    vectors.push(vec(
      "hit.physical", "hit-" + id,
      { accuracy, evasion, context, zDiff }, expected,
      "f64", citations, "reference_formula",
    ));
  }
  const landBase = refHitChance(20, 40, { behind: false, front: true, night: false }, 0);
  for (const [id, roll] of [
    ["roll-below-hit", landBase.chance - 0.001],
    ["roll-tie-hit", landBase.chance],
    ["roll-above-miss", landBase.chance + 0.001],
  ]) {
    vectors.push(vec(
      "hit.physical", "hit-" + id,
      { accuracy: 20, evasion: 40, context: { behind: false, front: true, night: false }, zDiff: 0, roll },
      { chance: landBase.chance, hit: landBase.chance >= roll }, "f64+boolean", citations, "reference_formula",
    ));
  }
  // hit.attack_timing: migrate QA attackTimes + skill MP/reuse.
  const qa = refFixtureParity();
  for (const c of qa.combat.attackTimes.meleeAtkTime) {
    const expected = Number(c.atkSpd) < 2 ? 2700 : 470000 / Number(c.atkSpd);
    if (Math.abs(expected - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) throw new Error("melee atk time mismatch " + c.atkSpd);
    vectors.push(vec(
      "hit.attack_timing", "melee-" + c.atkSpd,
      { kind: "melee", atkSpd: c.atkSpd }, { cycleMs: expected, drawMs: expected * 0.644 },
      "f64", citations, "reference_formula",
    ));
  }
  for (const c of qa.combat.attackTimes.bowAttackTimes) {
    const rate = Number(c.atkSpd);
    const expected = rate < 2
      ? { drawMs: 2700, reuseMs: 2700, cycleMs: 5400 }
      : { drawMs: (1500 * 345) / rate, reuseMs: (Number(c.reuseDelay) * Number(c.reuseModifier) * 345) / rate, cycleMs: 0 };
    if (rate >= 2) expected.cycleMs = expected.drawMs + expected.reuseMs;
    if (Math.abs(expected.cycleMs - c.expected.cycleMs) > 1e-9 * Math.max(1, Math.abs(c.expected.cycleMs))) throw new Error("bow timing mismatch " + c.atkSpd);
    vectors.push(vec(
      "hit.attack_timing", "bow-" + c.atkSpd + "-" + c.reuseDelay + "-" + c.reuseModifier,
      { kind: "bow", atkSpd: c.atkSpd, reuseDelay: c.reuseDelay, reuseModifier: c.reuseModifier }, expected,
      "f64", citations, "reference_formula",
    ));
  }
  for (const c of qa.combat.attackTimes.skillHitTime) {
    const expected = refShotCastHitTime(c.baseHitTime, c.speed, c.magic, c.spiritshot, c.staticHitTime);
    if (Math.abs(expected - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) throw new Error("skill hit time mismatch " + c.baseHitTime);
    vectors.push(vec(
      "hit.attack_timing", "skill-hit-" + c.baseHitTime + "-" + c.speed + "-" + (c.magic ? "m" : "p") + "-" + (c.spiritshot ? "s" : "n") + "-" + (c.staticHitTime ? "st" : "dy"),
      { kind: "skillHit", baseHitTime: c.baseHitTime, speed: c.speed, magic: c.magic, spiritshot: c.spiritshot, staticHitTime: c.staticHitTime }, { hitTime: expected },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [baseMp, mpMul, mpRate, expected] of [[9, 1, 1, 9], [10.5, 1, 1, 10], [10, 1.2, 1, 12], [10, 1, 0.5, 5], [0, 1, 1, 0]]) {
    const cost = Math.floor(baseMp * mpMul * mpRate + 1e-9);
    if (cost !== expected) throw new Error("mp cost mismatch " + baseMp);
    vectors.push(vec(
      "hit.attack_timing", "mp-" + baseMp + "-" + mpMul + "-" + mpRate,
      { kind: "mpCost", baseMp, mpMul, mpRate }, { mpCost: cost }, "f64+integer", citations, "reference_formula",
    ));
  }
  // hit.shield_block: final target target: block-first roll with conditional
  // perfect block based on target DEX factor (2 x DEX factor, inclusive roll).
  const targetShieldCitations = [...citations, "mobius-formulas", "lisvus-alt-settings", "mobius-player-config", "lisvus-rnd", "mobius-rnd"];
  for (const c of qa.combat.shieldBlockRate) {
    const expected = d3ShieldBlockRate(c.shieldRate, c.dex, c.facing, c.bow);
    if (Math.abs(expected - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) throw new Error("shield block rate mismatch " + JSON.stringify(c));
    vectors.push(vec(
      "hit.shield_block", "shield-block-rate-" + c.shieldRate + "-" + c.dex + "-" + (c.facing ? "f" : "b") + "-" + (c.bow ? "bow" : "melee"),
      { shieldRate: c.shieldRate, dex: c.dex, facing: c.facing, bow: c.bow }, { rate: expected },
      "f64", citations, "reference_formula",
    ));
  }
  for (const c of qa.combat.shieldChances) {
    const dexFactor = refDexFactor(c.dex);
    const inputs = { shieldRate: c.shieldRate, dex: c.dex, facing: c.facing, bow: c.bow, targetDexFactor: dexFactor };
    vectors.push(vec(
      "hit.shield_block", "shield-chances-" + c.shieldRate + "-" + c.dex + "-" + (c.facing ? "f" : "b") + "-" + (c.bow ? "bow" : "melee"),
      inputs, d3ShieldChances(dexFactor, c.shieldRate, c.dex, c.facing, c.bow),
      "f64", targetShieldCitations, "reference_formula",
    ));
  }
  for (const [id, shieldRate, dex, facing, bow, note] of [
    ["rate5-dex20", 5, 20, true, false, "Block rate 5 x DEX 20 factor 1.01 = 5.05 -> b = 0.0505; conditional perfect 2 x 1.01 / 100 = 0.0202."],
    ["rate5-bow-dex20", 5, 20, true, true, "Bow rate x1.3: 5 x 1.01 x 1.3 = 6.565 -> b = 0.06565; conditional perfect 0.0202."],
    ["rate20-dex20", 20, 20, true, false, "Block rate 20 x 1.01 = 20.2 -> b = 0.202; conditional perfect 0.0202."],
    ["rate40-dex20", 40, 20, true, false, "Block rate 40 x 1.01 = 40.4 -> b = 0.404; conditional perfect 0.0202."],
    ["rate200-dex20", 200, 20, true, false, "Block rate above 100% clamps b = min(rate / 100, 1) to 1 (rate 202% before clamp); conditional perfect 0.0202."],
    ["rate20-dex30", 20, 30, true, false, "DEX 30 factor 1.10: block rate 20 x 1.10 = 22 -> b = 0.22; conditional perfect 2 x 1.10 / 100 = 0.022."],
  ]) {
    const dexFactor = refDexFactor(dex);
    const expected = d3ShieldChances(dexFactor, shieldRate, dex, facing, bow);
    const v = vec(
      "hit.shield_block", "shield-chances-" + id,
      { shieldRate, dex, facing, bow, targetDexFactor: dexFactor }, expected,
      "f64", targetShieldCitations, "reference_formula",
    );
    v.notes = note;
    vectors.push(v);
  }
  for (const [id, shieldRate, dex, facing, bow, rolls, note] of [
    ["block-miss-perfect-roll-0", 20, 20, true, false, [0.5, 0.0], "Block roll is made first: a failed block returns failed even when the conditional perfect roll is 0."],
    ["block-success-perfect-0.0202", 20, 20, true, false, [0.1, 0.0202], "DEX 20 conditional threshold 2 x 1.01 = 2.02: rollPerfect 0.0202 is inclusive (<= 2.02) -> perfect."],
    ["block-success-succeed-0.0203", 20, 20, true, false, [0.1, 0.0203], "Roll 0.0203 is just above the DEX 20 2.02 threshold -> succeed, not perfect."],
    ["block-success-succeed-0.03", 20, 20, true, false, [0.1, 0.03], "Roll 0.03 exceeds the DEX 20 2.02 threshold -> succeed (the old fixed 4% conditional target treated this as perfect)."],
    ["block-dex99-perfect-0.03", 40, 99, true, false, [0.3, 0.03], "DEX 99 factor 2.04 gives threshold 4.08; block rate 40 x 2.04 = 81.6 > 30; roll 0.03 <= 0.0408 -> perfect."],
    ["block-dex99-perfect-0.0408", 40, 99, true, false, [0.3, 0.0408], "DEX 99 boundary: roll 0.0408 equals 2 x 2.04 / 100 -> inclusive perfect."],
    ["block-dex99-succeed-0.0409", 40, 99, true, false, [0.3, 0.0409], "DEX 99 boundary: roll 0.0409 is above 0.0408 -> succeed."],
    ["not-facing-fails", 80, 30, false, false, [0.0, 0.0], "Not facing -> block rate 0 -> failed regardless of block/perfection rolls."],
  ]) {
    const dexFactor = refDexFactor(dex);
    const v = vec(
      "hit.shield_block", "shield-outcome-" + id,
      { shieldRate, dex, facing, bow, targetDexFactor: dexFactor, rolls }, { outcome: d3ShieldOutcome(dexFactor, shieldRate, dex, facing, bow, rolls) },
      "boolean", targetShieldCitations, "reference_formula",
    );
    v.notes = note;
    vectors.push(v);
  }
  // hit.blow_land: final target blow-land formula.
  // chance = min(80, locBonus x heightBonus x DEX factor x blowRateFactor x
  // ((blowChanceParam + 100) / 100) x casterBlowMult); lands iff chance > roll x 100.
  const blowLandCases = [
    ["behind-dex20-p73", 20, 1, 73, 1, 0, true, false],
    ["side-dex20-p73", 20, 1, 73, 1, 0, false, false],
    ["front-dex20-p73", 20, 1, 73, 1, 0, false, true],
    ["behind-dex30-p73", 30, 1, 73, 1, 0, true, false],
    ["side-dex30-p73", 30, 1, 73, 1, 0, false, false],
    ["front-dex30-p73", 30, 1, 73, 1, 0, false, true],
    ["behind-dex99-p73", 99, 1, 73, 1, 0, true, false],
    ["front-dex10-p73", 10, 1, 73, 1, 0, false, true],
    ["front-zneg25-dex20", 20, 1, 73, 1, -25, false, true],
    ["front-zpos25-dex20", 20, 1, 73, 1, 25, false, true],
    ["front-zclamp-neg60-dex20", 20, 1, 73, 1, -60, false, true],
    ["front-zclamp-pos60-dex20", 20, 1, 73, 1, 60, false, true],
    ["cap-p7300-dex20-behind", 20, 1, 7300, 1, 0, true, false],
    ["ratefactor2-dex20-behind", 20, 2, 73, 1, 0, true, false],
    ["casterblowmult2-dex20-behind", 20, 1, 73, 2, 0, true, false],
  ];
  for (const [id, dex, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front] of blowLandCases) {
    const dexFactor = refDexFactor(dex);
    const inputs = { dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front };
    const chance = d3BlowLandChance(dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front);
    const v = vec("hit.blow_land", "blow-" + id, inputs, { chance }, "f64", citations, "reference_formula");
    if (id === "behind-dex20-p73") v.notes = "Mortal Blow L1-style blowChanceParam 73: (73 + 100) / 100 = 1.73; behind 1.3 x height(z 0) 1.1 x DEX 20 factor 1.01 x 1.73 = 2.498639.";
    if (id === "cap-p7300-dex20-behind") v.notes = "Chance is capped at 80%; the uncapped value 106.8842 clamps to 80.";
    if (id === "front-zclamp-neg60-dex20" || id === "front-zclamp-pos60-dex20") v.notes = "Height delta Z clamps to [-25, 25]: zDiff -60/+60 uses the -25/+25 height bonus.";
    vectors.push(v);
  }
  for (const [id, dex, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front, roll] of [
    ["behind-dex20-p73-boundary-false", 20, 1, 73, 1, 0, true, false, 0.02498639],
    ["behind-dex20-p73-below-true", 20, 1, 73, 1, 0, true, false, 0.02498638],
    ["side-dex20-p73-boundary-false", 20, 1, 73, 1, 0, false, false, 0.02114233],
    ["cap-p7300-dex20-behind-below", 20, 1, 7300, 1, 0, true, false, 0.7999],
    ["cap-p7300-dex20-behind-at", 20, 1, 7300, 1, 0, true, false, 0.8],
  ]) {
    const dexFactor = refDexFactor(dex);
    const chance = d3BlowLandChance(dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front);
    const lands = d3BlowLands(dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front, roll);
    const inputs = { dexFactor, blowRateFactor, blowChanceParam, casterBlowMult, zDiff, behind, front, roll };
    const v = vec("hit.blow_land", "blow-roll-" + id, inputs, { chance, lands }, "f64+boolean", citations, "reference_formula");
    if (id.endsWith("boundary-false") || id.endsWith("-at")) v.notes = "Strict blow-land boundary: chance == roll x 100 does not land (chance > roll x 100).";
    vectors.push(v);
  }
  // magic.success_rate: 5 spoil-threshold rows keep 1.3^diff spoil formula;
  // 8 two-stage resist-helper rows and 3 roll rows use the final helper.
  for (const [attacker, target, magic] of [[10, 10, 0], [10, 20, 0], [10, 40, 0], [10, 60, 0], [10, 78, 0]]) {
    vectors.push(vec(
      "magic.success_rate", "spoil-threshold-" + attacker + "-" + target + "-" + magic,
      { attackerLevel: attacker, targetLevel: target, magicLevel: magic },
      { threshold: d3SpoilThreshold(attacker, target, magic) }, "integer", citations, "reference_formula",
    ));
  }
  const magicRateCases = [
    ["tl70-ml50-tw1-cw1", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.99, roll2: 0.99 }],
    ["tl90-ml50-tw1-cw1", { targetLevel: 90, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.99, roll2: 0.99 }],
    ["tl50-ml50-tw1-cw1", { targetLevel: 50, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.99, roll2: 0.99 }],
    ["tl70-ml50-tw2-cw1", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 2, casterWitFactor: 1, casterState: 0, roll1: 0.99, roll2: 0.99 }],
    ["tl50-ml50-state2", { targetLevel: 50, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 2, roll1: 0.99, roll2: 0.99 }],
    ["tl70-ml50-tw1-cw2", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 2, casterState: 0, roll1: 0.99, roll2: 0.99 }],
    ["tl50-ml50-state1", { targetLevel: 50, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 1, roll1: 0.99, roll2: 0.99 }],
    ["tl45-ml50-lower-clamp", { targetLevel: 45, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.99, roll2: 0.99 }],
  ];
  for (const [id, inputs] of magicRateCases) {
    const expected = refMagicOutcomePts(inputs);
    const v = vec("magic.success_rate", "magic-rate-" + id, inputs, expected, "f64", citations, "reference_formula");
    if (id === "tl70-ml50-tw1-cw1") v.notes = "Two-stage resist helper: r1 = clamp(((70-50)*7-130)*1,0,95) = 10; r2 = clamp(((70-50)*7-100)*1,1,95) = 40.";
    if (id === "tl90-ml50-tw1-cw1") v.notes = "Both stages clamp at the 95 upper bound: r1 = 95, r2 = 95.";
    if (id === "tl50-ml50-tw1-cw1") v.notes = "Both stages clamp at their lower bounds: r1 = 0, r2 = 1.";
    if (id === "tl70-ml50-tw2-cw1") v.notes = "WIT ratio squared: (2/1)^2 = 4; r1 = clamp(40,0,95) = 40, r2 = clamp(140,1,95) = 95.";
    if (id === "tl50-ml50-state2") v.notes = "Caster state >= 2 adds +160: r1 = 30, r2 = 60.";
    if (id === "tl70-ml50-tw1-cw2") v.notes = "Caster WIT 2 in the denominator: (1/2)^2 = 0.25; r1 = 2.5, r2 = 10.";
    if (id === "tl50-ml50-state1") v.notes = "Caster state 1 adds 0 (same as state 0): r1 = 0, r2 = 1.";
    if (id === "tl45-ml50-lower-clamp") v.notes = "Negative stage bases clamp to the lower bounds: r1 = 0, r2 = 1.";
    vectors.push(v);
  }
  for (const [id, inputs, expectedOutcome, note] of [
    ["full", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.15, roll2: 0.5 }, "full", "r1 = 10 > 15 is false; r2 = 40 > 50 is false -> full success."],
    ["half", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.1, roll2: 0.2 }, "half", "r1 = 10 > 10 is false; r2 = 40 > 20 is true -> half resist."],
    ["full-fail", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.09, roll2: 0.9 }, "resisted", "r1 = 10 > 9 is true -> full failure."],
  ]) {
    const got = refMagicOutcomePts(inputs);
    if (got.outcome !== expectedOutcome) throw new Error("magic success roll mismatch " + id + " " + got.outcome);
    const v = vec("magic.success_rate", "magic-roll-" + id, inputs, got, "f64+boolean", citations, "reference_formula");
    v.notes = note;
    vectors.push(v);
  }
  // magic.resist_outcome: 7 two-stage outcome rows + 7 truncation damage rows.
  for (const [id, inputs, expectedOutcome, note] of [
    ["full-roll1", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.15, roll2: 0.5 }, "full", "Stage 1 (r1 10 > 15) false; stage 2 (r2 40 > 50) false -> full."],
    ["half-roll2", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.1, roll2: 0.2 }, "half", "Stage 1 (r1 10 > 10) false; stage 2 r2 40 > 20 true -> half resist (base x0.5)."],
    ["resisted-first-stage", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.09, roll2: 0.9 }, "resisted", "r1 10 > 9 true -> full failure (base 1)."],
    ["first-stage-boundary-full", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.1, roll2: 0.5 }, "full", "Strict stage 1: r1 10 > 10 false at roll1 0.1; stage 2 r2 40 > 50 false -> full."],
    ["second-stage-boundary-full", { targetLevel: 70, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.1, roll2: 0.4 }, "full", "Strict stage 2: r2 40 > 40 false at roll2 0.4 -> full."],
    ["state2-half", { targetLevel: 50, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 2, roll1: 0.5, roll2: 0.5 }, "half", "State 2 adds +160: r1 30 > 50 false, r2 60 > 50 true -> half."],
    ["tl90-first-stage-resist", { targetLevel: 90, skillMagicLevel: 50, targetWitFactor: 1, casterWitFactor: 1, casterState: 0, roll1: 0.9, roll2: 0.9 }, "resisted", "r1 clamps to 95; 95 > 90 true -> full failure."],
  ]) {
    const got = refMagicOutcomePts(inputs);
    if (got.outcome !== expectedOutcome) throw new Error("magic resist outcome mismatch " + id + " " + got.outcome);
    const v = vec("magic.resist_outcome", "resist-" + id, inputs, got, "f64", citations, "reference_formula");
    v.notes = note;
    vectors.push(v);
  }
  // Final magic outcome damage: crit x4 applied to the outcome-scaled base in
  // every branch and final conversion truncates toward zero (no min-1 guard).
  const targetMagicCitations = [...citations, "mobius-formulas"];
  for (const [id, damage, outcome, magicCritical, note] of [
    ["full", 100, "full", false, "Full success base 100 -> trunc(100) = 100."],
    ["half-round-down", 101, "half", false, "Half base 101/2 = 50.5; truncation toward zero gives 50 (the old half-up/min-1 path gave 51)."],
    ["half-round-up", 103, "half", false, "Half base 103/2 = 51.5; truncation toward zero gives 51 (old half-up/min-1 path gave 52)."],
    ["resisted", 100, "resisted", false, "Full-failure base damage is 1."],
    ["crit-full", 100, "full", true, "Magic crit x4 applies to the full-success base -> 400."],
    ["crit-half", 101, "half", true, "Crit x4 applied to the half-scaled base 50.5 -> 202 (no min-1; truncation of 202 is 202)."],
    ["crit-resisted", 100, "resisted", true, "Crit x4 applied to the full-failure base 1 -> 4."],
  ]) {
    const inputs = magicCritical ? { damage, outcome, magicCritical } : { damage, outcome };
    const v = vec(
      "magic.resist_outcome", "resist-damage-" + id,
      inputs, { damage: d3MagicOutcomeDamage(damage, outcome, magicCritical) }, "f64+integer", targetMagicCitations, "reference_formula",
    );
    if (note) v.notes = note;
    vectors.push(v);
  }
  // half-resist raw 0.4 truncates to 0 (no min-1 guard); recorded in the
  // vector notes on half-round-down rather than adding a 15th row.
  // hit.effect_land
  const effectCases = [
    ["base-no-modifiers", { baseChance: 80, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["con-43", { baseChance: 50, effect: "stun", trait: "shock", targetBaseStat: 43 }],
    ["men-43", { baseChance: 80, effect: "poison", trait: "poison", targetBaseStat: 43 }],
    ["wit-43", { baseChance: 80, effect: "sleep", trait: "sleep", targetBaseStat: 43 }],
    ["magic-ratio", { baseChance: 80, magic: true, mAtk: 200, mDef: 100, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["shot-soulshot", { baseChance: 50, soulshot: true, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["shot-spiritshot", { baseChance: 50, magic: true, mAtk: 100, mDef: 100, spiritshot: true, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["shot-blessed", { baseChance: 50, magic: true, mAtk: 100, mDef: 100, blessedSpiritshot: true, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["level-delta-3", { baseChance: 80, attackerLevel: 40, targetLevel: 43, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["level-delta-4", { baseChance: 80, attackerLevel: 40, targetLevel: 44, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["level-delta-10", { baseChance: 80, attackerLevel: 40, targetLevel: 50, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["level-delta-20", { baseChance: 80, attackerLevel: 40, targetLevel: 60, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["level-70-doubling", { baseChance: 80, attackerLevel: 70, targetLevel: 74, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["resist-50", { baseChance: 80, effect: "stun", trait: "shock", resistModifier: 0.5, targetBaseStat: 20 }],
    ["immune-zero", { baseChance: 80, effect: "stun", trait: "shock", resistModifier: 0, targetBaseStat: 20 }],
    ["vuln-1.5", { baseChance: 80, effect: "stun", trait: "shock", resistModifier: 1.5, targetBaseStat: 20 }],
    ["paralyze-default-leveldepend-1", { baseChance: 80, attackerLevel: 40, targetLevel: 43, effect: "paralyze", trait: "paralyze", targetBaseStat: 20 }],
    ["fear-default-leveldepend-1", { baseChance: 80, attackerLevel: 40, targetLevel: 43, effect: "fear", trait: "fear", targetBaseStat: 20 }],
    ["explicit-zero-leveldepend", { baseChance: 80, attackerLevel: 40, targetLevel: 60, levelDepend: 0, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["magic-level-60-delta", { baseChance: 80, magicLevel: 60, attackerLevel: 50, targetLevel: 55, effect: "stun", trait: "shock", targetBaseStat: 20 }],
    ["unmapped-trait", { baseChance: 80, effect: "confusion", trait: "confusion", targetBaseStat: 20 }],
  ];
  for (const [id, input] of effectCases) {
    const full = { baseChance: 80, ...input };
    vectors.push(vec(
      "hit.effect_land", "effect-land-" + id,
      full, { chance: d3EffectLand(full) }, "f64+integer", citations, "reference_formula",
    ));
  }
  for (const [id, trait, effect] of [["stun-con", "shock", "stun"], ["bleed-con", "bleed", "bleed"], ["poison-men", "poison", "poison"], ["fear-men", "fear", "fear"], ["sleep-wit", "sleep", "sleep"], ["root-wit", "root", "root"], ["unknown-none", "confusion", "confusion"]]) {
    vectors.push(vec(
      "hit.effect_land", "resist-stat-" + id,
      { effectTrait: trait, effect }, { resistStatCode: d3DebuffResistStat(trait, effect) }, "integer", citations, "reference_formula",
    ));
  }
  // hit.lethal_strike
  for (const c of qa.combat.lethalStrikeChance) {
    const expected = d3LethalChance(c.attackerLevel, c.targetLevel, c.magicLevel);
    if (Math.abs(expected - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) throw new Error("lethal chance mismatch " + JSON.stringify(c));
    vectors.push(vec(
      "hit.lethal_strike", "lethal-chance-" + c.attackerLevel + "-" + c.targetLevel + "-" + c.magicLevel,
      { attackerLevel: c.attackerLevel, targetLevel: c.targetLevel, magicLevel: c.magicLevel }, { chancePct: expected },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [id, attacker, target, magic] of [["magic-band--3", 40, 48, 60], ["magic-band--4", 40, 49, 60], ["magic-band--9", 40, 54, 60], ["magic-band--10", 40, 55, 60], ["zero-magic", 10, 10, 0]]) {
    vectors.push(vec(
      "hit.lethal_strike", "lethal-band-" + id,
      { attackerLevel: attacker, targetLevel: target, magicLevel: magic }, { chancePct: d3LethalChance(attacker, target, magic) },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [id, input] of [
    ["sourceformula-hit", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1000, hp: 500, roll: 0.01 }],
    ["sourceformula-miss", { sourceFormula: true, attackerLevel: 10, targetLevel: 10, magicLevel: 0, maxHp: 1000, hp: 500, roll: 0.99 }],
    ["guarded-rejected", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1000, hp: 500, roll: 0.01, guarded: true }],
    ["hp1-guard", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1000, hp: 1, roll: 0.01 }],
    ["maxhp1-guard", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1, hp: 1, roll: 0.01 }],
    ["kill-chance", { attackerLevel: 40, targetLevel: 40, magicLevel: 0, maxHp: 1000, hp: 500, killChance: 50, halfKillChance: 0, roll: 0.4 }],
    ["half-chance-odd", { attackerLevel: 40, targetLevel: 40, magicLevel: 0, maxHp: 1001, hp: 500, killChance: 0, halfKillChance: 60, roll: 0.5 }],
    ["half-chance-even", { attackerLevel: 40, targetLevel: 40, magicLevel: 0, maxHp: 1000, hp: 500, killChance: 0, halfKillChance: 60, roll: 0.5 }],
  ]) {
    vectors.push(vec(
      "hit.lethal_strike", "lethal-outcome-" + id,
      input, { outcome: d3LethalOutcome(input) }, "f64+integer", citations, "reference_formula",
    ));
  }
  // hit.cast_break (C4 ratio/threshold/MEN/cancelMul/cancelAdd curve)
  for (const [id, damage, maxHp, targetLevel, attackerLevel, isCrit, isMagic, cancelAdd, men, cancelMul] of [
    ["d0-m1000", 0, 1000, 40, 40, false, false, 0, undefined, undefined],
    ["d1-m1000", 1, 1000, 40, 40, false, false, 0, undefined, undefined],
    ["d100-m1000", 100, 1000, 40, 40, false, false, 0, undefined, undefined],
    ["d500-heavy", 500, 1000, 40, 40, false, false, 0, undefined, undefined],
    ["d100-low-att", 100, 1000, 60, 1, false, false, 0, undefined, undefined],
    ["d100-high-att", 100, 1000, 20, 60, false, false, 0, undefined, undefined],
    ["d100-crit", 100, 1000, 40, 40, true, false, 0, undefined, undefined],
    ["d100-magic", 100, 1000, 40, 40, false, true, 0, undefined, undefined],
    ["cancel--20", 100, 1000, 40, 40, false, false, -20, undefined, undefined],
    ["clamp-high", 600, 1000, 40, 40, true, true, 10, undefined, undefined],
    ["men-40-threshold-floor", 4, 100, 20, 20, false, false, 0, 40, 1],
    ["men-24-above-threshold", 4, 100, 20, 20, false, false, 0, 24, 1],
    ["cancel-mul-half", 250, 500, 40, 40, false, false, 0, 20, 0.5],
    ["high-att-tiny-no-floor", 1, 100, 20, 40, false, false, 0, 24, 1],
  ]) {
    const chance = d3CastBreakChance(damage, maxHp, targetLevel, attackerLevel, isCrit, isMagic, cancelAdd, men ?? 20, cancelMul ?? 1);
    const input = { damage, maxHp, targetLevel, attackerLevel, isCrit, isMagic, cancelAdd };
    if (men !== undefined) input.men = men;
    if (cancelMul !== undefined) input.cancelMul = cancelMul;
    vectors.push(vec(
      "hit.cast_break", "cast-break-" + id,
      input, { chancePct: chance }, "f64", citations, "reference_formula",
    ));
  }
  for (const [id, damage, maxHp, targetLevel, attackerLevel, isCrit, isMagic, cancelAdd, roll] of [
    ["hit-below", 100, 1000, 40, 40, false, false, 0, 10],
    ["hit-above", 100, 1000, 40, 40, false, false, 0, 99],
    ["negative-roll", 100, 1000, 40, 40, false, false, 0, -1],
  ]) {
    const chance = d3CastBreakChance(damage, maxHp, targetLevel, attackerLevel, isCrit, isMagic, cancelAdd);
    vectors.push(vec(
      "hit.cast_break", "cast-break-roll-" + id,
      { damage, maxHp, targetLevel, attackerLevel, isCrit, isMagic, cancelAdd, roll }, { chancePct: chance, breaks: chance > 0 && roll >= 0 && roll < chance }, "f64+boolean", citations, "reference_formula",
    ));
  }
  addFile("hit-land.json", makeFile(
    ["hit.physical", "hit.attack_timing", "hit.shield_block", "hit.blow_land", "magic.success_rate", "magic.resist_outcome", "hit.effect_land", "hit.lethal_strike", "hit.cast_break"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors,
    { references: { note: "Final target combat targets: hit.shield_block uses block-first roll with DEX-factor conditional perfect block (2 x target DEX factor / 100, inclusive rollPerfect*100 <= 2*targetDexFactor; perfect damage 1 and never crits; 46 vectors). hit.blow_land uses chance = min(80, locBonus x heightBonus x DEX factor x blowRateFactor x ((blowChanceParam+100)/100) x casterBlowMult), land iff chance > roll*100; positional behind 1.3/side 1.1/front 1.0; height clamp [-25,25] (20 vectors). magic.success_rate keeps 5 spoil-threshold rows on the 1.3^diff spoil formula and uses the two-stage resist helper for 8 rate rows + 3 roll rows (16); magic.resist_outcome has 7 two-stage outcome rows and 7 damage rows with crit x4 applied to base 1 / base x0.5 / base and truncation toward zero with no min-1 guard (14). Public JS 70/60/50 blow table, fixed 4%/5%/9% shield conditionals and 1.3^diff magic success are recorded divergences." } },
  ));
}

// ---------------------------------------------------------------------------
// damage-formulas: damage.physical_formula, damage.physical_skill_resolution,
// damage.blow_formula, damage.magic_formula, damage.reflection, damage.life_steal,
// damage.overhit_capture, damage.rounding_and_minimum.
// ---------------------------------------------------------------------------
function d3MeleeDamage(pAtk, pAtkRnd, pDef, opts = {}) {
  const critical = !!opts.critical;
  const soulshot = !!opts.soulshot;
  const critMul = d3Finite(opts.critDamageMul, 1);
  const critAdd = d3Finite(opts.critDamageAdd, 0);
  const spreadRoll = d3Clamp(d3Finite(opts.spreadRoll, 0.5), 0, 0.999999999999);
  const pDefVal = Number.isFinite(Number(pDef)) && Number(pDef) > 0 ? Number(pDef) : 1;
  // Final target spreadMultiplier: continuous 1 + (2r - 1) * seed / 100 with
  // seed = pAtkRnd (weapon random-damage stat, C4 values 1/5/10/20).
  const seed = Math.max(0, Number(pAtkRnd) || 0);
  const spread = 1 + (2 * spreadRoll - 1) * seed / 100;
  const base = (Number(pAtk) || 0) * (soulshot ? 2 : 1) + Math.max(0, Number(opts.skillPower) || 0);
  let raw = critical
    ? 2 * Math.max(0, critMul) * (70 * base / pDefVal) + (critAdd * 70) / pDefVal
    : 70 * base / pDefVal;
  raw *= spread;
  const rounded = Math.round(raw);
  return { raw, rounded, nativeDamage: Math.max(0, rounded), c4MinDamage: raw > 0 ? Math.max(1, rounded) : 0, truncTowardZero: refTruncTowardZero(raw) };
}
function d3BlowDamagePts(input) {
  const raw = refBlowRawPts(input);
  return { raw, damage: Math.max(0, refTruncTowardZero(raw)), critical: !!input.critical };
}
function d3MagicDamage(mAtk, power, mDef, opts = {}) {
  let boosted = Number(mAtk) || 0;
  if (opts.blessedSpiritshot) boosted *= 4;
  else if (opts.spiritshot) boosted *= 2;
  const def = Number.isFinite(Number(mDef)) && Number(mDef) > 0 ? Number(mDef) : 1;
  let raw = (91 * Math.sqrt(Math.max(0, boosted)) * Math.max(0, Number(power) || 0)) / def;
  if (opts.magicCritical) raw *= 4;
  const rounded = Math.round(raw);
  return { raw, rounded, nativeDamage: Math.max(0, rounded) };
}
function d3PhysicalSkillResolve(input) {
  const attacker = input.attacker || {};
  const defender = input.defender || {};
  const opts = input.options || {};
  const rolls = input.rolls || [0.99, 0.99, 0.5, 0.99];
  const dex = defender.dex ?? 20;
  const dexFactor = refDexFactor(dex);
  const shieldOutcome = d3ShieldOutcome(dexFactor, defender.shieldRate || 0, dex, opts.facing !== false, !!opts.bow, [rolls[0], rolls[1]]);
  if (shieldOutcome === "perfect") {
    return { damage: 1, critical: false, shield: "perfect", effectivePDef: defender.pDef || 0 };
  }
  const effectivePDef = (Number(defender.pDef) || 0) + (shieldOutcome === "succeed" ? (Number(defender.shieldPDef) || 0) : 0);
  const pDefVal = effectivePDef > 0 ? effectivePDef : 1;
  let raw;
  if (opts.blow) {
    raw = refBlowRawPts({
      pAtk: attacker.pAtk || 0, power: opts.power || 0, burst: 1, spread: 1, critDamage: attacker.critDamageMul ?? 1,
      positionalCritMul: 1, positionalCritAdd: 0, critAdd: attacker.critDamageAdd ?? 0, targetMod: 1, attributeMod: 1, pvpMod: 1,
      shieldPDef: 0, pDef: pDefVal, targetIsPlayer: false, critical: false,
    });
    raw = refBlowCritRolls(dexFactor, attacker.blowCritParam ?? 0, rolls[2]) ? 2 * raw : raw;
  } else {
    raw = d3MeleeDamage(attacker.pAtk || 0, attacker.pAtkRnd || 0, pDefVal, {
      critical: false, soulshot: !!opts.soulshot, skillPower: opts.power || 0, spreadRoll: rolls[2],
    }).raw;
  }
  const modifier = d3Finite(opts.modifier, 1);
  let damage = refTruncTowardZero(raw * modifier);
  const baseCritRate = Number(opts.baseCritRate) || 0;
  const skillCritRate = baseCritRate > 0 ? baseCritRate * 10 * d3BaseStatMod(0, Math.max(1, Math.round(Number(attacker.str) || 1))) : 0;
  const critical = skillCritRate > 0 && skillCritRate > rolls[3] * 1000;
  if (critical) damage *= 2;
  return { damage: Math.max(0, damage), critical, shield: shieldOutcome, effectivePDef, skillCritRate };
}
function d3ReflectionSplit(damage, percent, maxHp, bow) {
  const pct = Math.max(0, Math.min(100, Number(percent) || 0));
  const rawReflected = (bow || !(pct > 0) || !(damage > 0)) ? 0 : Math.floor(damage * (pct / 100));
  const reflected = Math.min(rawReflected, Math.max(0, Number(maxHp) || 0));
  return { outDamage: damage, reflected };
}
function d3AbsorbedHp(percent, hpDamage, hp, maxHp) {
  if (!(percent > 0)) return 0;
  return Math.max(0, Math.min(Math.max(0, maxHp - hp), Math.floor(percent / 100 * Math.max(0, Number(hpDamage) || 0))));
}
function d3OverhitCapture(input) {
  if (!input.overHit || !(input.damage > input.hpBefore)) return { context: null };
  return {
    context: {
      attackerId: input.attackerId || 1,
      targetId: input.targetId || 100,
      overhitDamage: input.damage - input.hpBefore,
      targetMaxHp: Math.max(1, Number(input.maxHp) || 1),
    },
  };
}
function buildDamageFormulas() {
  const citations = ["l2solo-js-formulas", "l2solo-js-hit-rules", "l2solo-js-attack", "l2solo-js-c4-weapon-sa", "l2solo-js-c4-skill-effects", "l2solo-js-overhit", "l2solo-js-skill-rules-data", "lisvus-formulas-combat"];
  const vectors = [];
  // damage.physical_formula
  const meleeCases = [
    ["base-noncrit", 100, 10, 50, 0.5, {}], ["crit-base", 100, 10, 50, 0.5, { critical: true }],
    ["crit-mul-add", 100, 10, 50, 0.5, { critical: true, critDamageMul: 1.5, critDamageAdd: 609 }],
    ["soulshot", 100, 10, 50, 0.5, { soulshot: true }], ["soulshot-crit", 100, 10, 50, 0.5, { soulshot: true, critical: true }],
    ["spread-0", 100, 20, 80, 0, {}], ["spread-0.25", 100, 20, 80, 0.25, {}], ["spread-0.5", 100, 20, 80, 0.5, {}],
    ["spread-0.75", 100, 20, 80, 0.75, {}], ["spread-1", 100, 20, 80, 0.999999, {}],
    ["pdef-zero", 100, 10, 0, 0.5, {}], ["pdef-negative", 100, 10, -20, 0.5, {}],
    ["skill-power-negative", 100, 10, 50, 0.5, { skillPower: -50 }], ["skill-power", 100, 10, 50, 0.5, { skillPower: 80 }],
    ["min-edge-raw0.4", 1, 0, 100, 0.5, { skillPower: 0 }], ["round-tie", 50, 0, 70, 0.5, {}],
  ];
  for (const [id, pAtk, pAtkRnd, pDef, spreadRoll, opts] of meleeCases) {
    const expected = d3MeleeDamage(pAtk, pAtkRnd, pDef, { ...opts, spreadRoll });
    const vector = vec(
      "damage.physical_formula", "melee-" + id,
      { pAtk, pAtkRnd, pDef, ...opts, spreadRoll }, expected,
      "f64+integer", citations, "reference_formula",
    );
    if (pDef <= 0) vector.notes = "Native-guard expectation: pDef <= 0 or non-finite -> 1 (hot/cold guard); pre-cutover JS Formulas.calcMeleeDamage divides by raw pDef and would yield Infinity/NaN on this input.";
    vectors.push(vector);
  }
  for (const c of refFixtureParity().combat.meleeDamage) {
    const expected = d3MeleeDamage(c.pAtk, c.pAtkRnd, c.pDef, { critical: c.critical, soulshot: c.soulshot, skillPower: c.skillPower, critDamageMul: c.critMul, critDamageAdd: c.critAdd, spreadRoll: c.spreadRoll });
    const v = vec(
      "damage.physical_formula", "melee-qa-" + vectors.filter((v) => v.ruleId === "damage.physical_formula").length,
      c, { raw: expected.raw, damage: expected.truncTowardZero }, "f64+integer", citations, "reference_formula",
    );
    if (Math.abs(expected.raw - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) {
      v.notes = "QA fixture input migrated from pre-cutover JS; the fixture spread expected " + c.expected + " uses the old discrete spread, while this vector encodes the final continuous spreadMultiplier target " + expected.raw + " (documented divergence).";
    }
    vectors.push(v);
  }
  // damage.physical_skill_resolution: final target order: rolls are
  // [blockRoll, perfectRoll, spreadRoll, critRoll]; shield block is rolled first
  // and only a successful block can yield a conditional perfect block
  // (rollPerfect*100 <= 2 * target DEX factor); application truncates toward zero.
  const psCases = [
    ["physical-no-shield", { pAtk: 100, pAtkRnd: 10, str: 20 }, { pDef: 80, shieldRate: 0, shieldPDef: 0 }, { power: 50, modifier: 1, baseCritRate: 15 }, [0.99, 0.99, 0.5, 0.5]],
    ["physical-shield-succeed", { pAtk: 100, pAtkRnd: 10, str: 20 }, { pDef: 80, shieldRate: 20, shieldPDef: 40, dex: 20 }, { power: 50, modifier: 1, baseCritRate: 0 }, [0.1, 0.94, 0.5, 0.5]],
    ["physical-perfect-block", { pAtk: 100, pAtkRnd: 10, str: 20 }, { pDef: 80, shieldRate: 20, shieldPDef: 40, dex: 20 }, { power: 50, modifier: 1, baseCritRate: 15 }, [0.1, 0.0, 0.5, 0.5]],
    ["physical-modifier-pvp", { pAtk: 100, pAtkRnd: 10, str: 20 }, { pDef: 80, shieldRate: 0, shieldPDef: 0 }, { power: 50, modifier: 1.05, baseCritRate: 0 }, [0.99, 0.99, 0.5, 0.5]],
    ["physical-crit-base15", { pAtk: 100, pAtkRnd: 10, str: 40 }, { pDef: 80, shieldRate: 0, shieldPDef: 0 }, { power: 50, modifier: 1, baseCritRate: 15 }, [0.99, 0.99, 0.5, 0.01]],
    ["blow-crit-stats", { pAtk: 100, pAtkRnd: 10, str: 20, critDamageMul: 1.5, critDamageAdd: 100 }, { pDef: 80, shieldRate: 0, shieldPDef: 0 }, { power: 100, blow: true, modifier: 1, baseCritRate: 0 }, [0.99, 0.99, 0.5, 0.5]],
    ["physical-not-facing", { pAtk: 100, pAtkRnd: 10, str: 20 }, { pDef: 80, shieldRate: 80, shieldPDef: 40, dex: 30 }, { power: 50, facing: false, modifier: 1, baseCritRate: 0 }, [0.1, 0.94, 0.5, 0.5]],
  ];
  for (const [id, attacker, defender, options, rolls] of psCases) {
    const input = { attacker, defender, options, rolls };
    const v = vec(
      "damage.physical_skill_resolution", "physical-skill-" + id,
      input, d3PhysicalSkillResolve(input), "f64+integer+boolean", citations, "reference_formula",
    );
    if (id === "physical-shield-succeed") v.notes = "Block roll 0.1 succeeds at 20.2% shield rate; perfect roll 0.94 is above the DEX 20 conditional boundary 2.02% -> succeed; shield P.Def 40 is added (effective P.Def 120) and 87.5 truncates to 87.";
    if (id === "physical-perfect-block") v.notes = "Block roll 0.1 succeeds first; perfect roll 0.0 <= 0.0202 (DEX 20) -> perfect block: damage 1, critical false, no skill crit roll, base P.Def 80.";
    if (id === "physical-not-facing") v.notes = "Not facing -> shield block rate 0 -> failed; base P.Def 80 is used.";
    vectors.push(v);
  }
  for (const [id, input, note] of [
    ["physical-block-miss-with-perfect-roll", { attacker: { pAtk: 100, pAtkRnd: 10, str: 20 }, defender: { pDef: 80, shieldRate: 20, shieldPDef: 40, dex: 20 }, options: { power: 50, modifier: 1, baseCritRate: 0 }, rolls: [0.5, 0.0, 0.5, 0.5] }, "Block-first: blockRoll 0.5 fails against 20.2% block chance, so perfectRoll 0 is ignored -> failed with full damage 131 (131.25 truncated; shield P.Def not added)."],
    ["physical-perfect-boundary", { attacker: { pAtk: 100, pAtkRnd: 10, str: 20 }, defender: { pDef: 80, shieldRate: 20, shieldPDef: 40, dex: 20 }, options: { power: 50, modifier: 1, baseCritRate: 0 }, rolls: [0.1, 0.04, 0.5, 0.5] }, "Perfect boundary: blockRoll 0.1 succeeds; DEX 20 threshold is 2 * 1.01 = 2.02, and rollPerfect 0.04 (4 > 2.02) -> succeed (not perfect), so shield P.Def 40 is added and 87.5 truncates to 87."],
  ]) {
    const v = vec(
      "damage.physical_skill_resolution", id,
      input, d3PhysicalSkillResolve(input), "f64+integer+boolean", citations, "reference_formula",
    );
    v.notes = note;
    vectors.push(v);
  }
  // damage.blow_formula: final target blow raw damage and blow crit roll.
  // raw = ((((P.Atk*burst + power)*spread*critDamage*positionalCritMul +
  // (positionalCritAdd+critAdd)*6.0)*70)/(shieldP.Def+P.Def))*targetMod*attributeMod;
  // PvP modifier applies when the target is a player; the blow crit roll doubles
  // raw iff roll*100 < (DEX factor * critParam)/100; no min-1 denominator guard.
  const baseBlow = { pAtk: 100, power: 50, burst: 1, spread: 1, critDamage: 1, positionalCritMul: 1, positionalCritAdd: 0, critAdd: 0, targetMod: 1, attributeMod: 1, pvpMod: 1, shieldPDef: 0, pDef: 50, targetIsPlayer: false, critical: false };
  const blowFormulaCases = [
    ["base", { ...baseBlow }, "Base: ((100*1 + 50)*1*1*1 + 0)*70 / 50 = 210."],
    ["crit", { ...baseBlow, critical: true }, "Critical flag doubles the final raw: 210 * 2 = 420."],
    ["target-is-player-pvp", { ...baseBlow, targetIsPlayer: true, pvpMod: 0.5 }, "Target is a player: raw 210 * pvpMod 0.5 = 105."],
    ["crit-add-10", { ...baseBlow, critAdd: 10 }, "critAdd 10 adds (0 + 10) * 6.0 = 60 inside the numerator: (150 + 60)*70/50 = 294 (constant 6.0, not 6.5)."],
    ["positional-crit-mul-2", { ...baseBlow, positionalCritMul: 2 }, "positionalCritMul 2: (150*2)*70/50 = 420."],
    ["shield-pdef-10-pdef-40", { ...baseBlow, shieldPDef: 10, pDef: 40 }, "Divisor uses shield P.Def + P.Def: 150*70/(10+40) = 210."],
    ["pdef-half", { ...baseBlow, pDef: 0.5 }, "No minimum-1 denominator guard: 150*70/0.5 = 21000."],
    ["burst-2-spread-half", { ...baseBlow, burst: 2, spread: 0.5 }, "burst 2 and continuous spread 0.5: ((100*2 + 50)*0.5)*70/50 = 175."],
    ["positional-crit-add-10", { ...baseBlow, positionalCritAdd: 10 }, "positionalCritAdd 10 behaves like critAdd: (150 + 60)*70/50 = 294."],
    ["crit-damage-mul-positional", { ...baseBlow, critDamage: 1.5, positionalCritMul: 1.15 }, "critDamage 1.5 and positionalCritMul 1.15: 150*1.5*1.15*70/50 = 362.25."],
    ["attribute-mod-1.2", { ...baseBlow, attributeMod: 1.2 }, "attributeMod 1.2 multiplies after the divisor: 210*1.2 = 252."],
    ["target-mod-0.9", { ...baseBlow, targetMod: 0.9 }, "targetMod 0.9 multiplies after the divisor: 210*0.9 = 189."],
    ["power-zero", { ...baseBlow, power: 0, shieldPDef: 20, pDef: 30 }, "Zero power with shield P.Def + P.Def 50: 100*70/50 = 140."],
  ];
  for (const [id, input, note] of blowFormulaCases) {
    const v = vec("damage.blow_formula", "blow-" + id, input, d3BlowDamagePts(input), "f64+integer", citations, "reference_formula");
    v.notes = note;
    vectors.push(v);
  }
  for (const [id, roll, expectedCritical, note] of [
    ["crit-roll-below", 0.004, true, "DEX factor 1.01 and critParam 45 give crit chance 1.01*45/100 = 0.4545%; roll*100 = 0.4 < 0.4545 -> blow critical doubles raw 210 to 420."],
    ["crit-roll-above", 0.005, false, "Roll*100 = 0.5 is not < 0.4545 -> no blow crit, damage stays 210."],
  ]) {
    const baseRaw = refBlowRawPts(baseBlow);
    const critical = refBlowCritRolls(1.01, 45, roll);
    if (critical !== expectedCritical) throw new Error("blow crit roll mismatch " + id);
    const damage = refTruncTowardZero(critical ? 2 * baseRaw : baseRaw);
    const input = { ...baseBlow, dexFactor: 1.01, critParam: 45, roll };
    const v = vec("damage.blow_formula", "blow-" + id, input, { raw: baseRaw, critChancePct: refBlowCritChancePct(1.01, 45), critical, damage }, "f64+integer+boolean", citations, "reference_formula");
    v.notes = note;
    vectors.push(v);
  }
  // damage.magic_formula
  // damage.magic_formula
  const magicCases = [
    ["base", 100, 10, 50, {}], ["spiritshot", 100, 10, 50, { spiritshot: true }], ["blessed", 100, 10, 50, { blessedSpiritshot: true }],
    ["mcrit", 100, 10, 50, { magicCritical: true }], ["blessed-mcrit", 100, 10, 50, { blessedSpiritshot: true, magicCritical: true }],
    ["spiritshot-mcrit", 100, 10, 50, { spiritshot: true, magicCritical: true }], ["power-zero", 100, 0, 50, {}],
    ["mdef-zero", 100, 10, 0, {}], ["mdef-negative", 100, 10, -10, {}], ["mAtk-zero", 0, 10, 50, {}],
  ];
  for (const [id, mAtk, power, mDef, opts] of magicCases) {
    const vector = vec(
      "damage.magic_formula", "magic-" + id,
      { mAtk, power, mDef, ...opts }, d3MagicDamage(mAtk, power, mDef, opts),
      "f64+integer", citations, "reference_formula",
    );
    if (mDef <= 0) vector.notes = "Native-guard expectation: mDef <= 0 or non-finite -> 1 (hot/cold guard); pre-cutover JS Formulas.calcMagicDamage divides by raw mDef and would yield Infinity/NaN on this input.";
    if (opts.magicCritical) vector.notes = "R-D3a-2 target: magic crit x4 is rolled before the two-stage success/resist checks and applied to the outcome-scaled base in every branch (full x4, half x2, full-failure x4); this raw/rounded full-success crit x4 calculation is unchanged.";
    vectors.push(vector);
  }
  for (const c of refFixtureParity().combat.magicDamage) {
    const expected = d3MagicDamage(c.mAtk, c.power, c.mDef, { spiritshot: c.spiritshot, blessedSpiritshot: c.blessedSpiritshot, magicCritical: c.magicCritical });
    if (Math.abs(expected.raw - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) throw new Error("magic QA mismatch " + JSON.stringify(c));
    const vector = vec(
      "damage.magic_formula", "magic-qa-" + vectors.filter((v) => v.ruleId === "damage.magic_formula").length,
      c, { raw: expected.raw, damage: expected.nativeDamage }, "f64+integer", citations, "reference_formula",
    );
    if (c.magicCritical) vector.notes = "R-D3a-2 target: magic crit x4 is rolled before the two-stage success/resist checks and applied to the outcome-scaled base in every branch (full x4, half x2, full-failure x4); this raw/rounded full-success crit x4 calculation is unchanged.";
    vectors.push(vector);
  }
  // damage.reflection
  for (const [id, damage, percent, maxHp, bow] of [
    ["base", 100, 20, 1000, false], ["bow-none", 100, 20, 1000, true], ["percent-zero", 100, 0, 1000, false],
    ["damage-zero", 0, 20, 1000, false], ["maxhp-cap", 100, 100, 30, false], ["fraction-floor", 99, 9, 1000, false],
    ["maxhp-zero", 100, 20, 0, false], ["negative-percent", 100, -5, 1000, false],
  ]) {
    vectors.push(vec(
      "damage.reflection", "reflect-" + id,
      { damage, percent, maxHp, bow }, d3ReflectionSplit(damage, percent, maxHp, bow),
      "integer+boolean", citations, "reference_formula",
    ));
  }
  // damage.life_steal
  for (const [id, percent, hpDamage, hp, maxHp] of [
    ["base", 10, 100, 500, 1000], ["missing-hp-cap", 10, 100, 950, 1000], ["full-hp", 10, 100, 1000, 1000],
    ["overkill", 100, 200, 500, 1000], ["percent-zero", 0, 100, 500, 1000], ["negative-percent", -5, 100, 500, 1000],
    ["hp-damage-zero", 10, 0, 500, 1000],
  ]) {
    vectors.push(vec(
      "damage.life_steal", "life-steal-" + id,
      { percent, hpDamage, hp, maxHp }, { heal: d3AbsorbedHp(percent, hpDamage, hp, maxHp) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  // damage.overhit_capture
  for (const [id, input] of [
    ["overhit-kill", { overHit: true, damage: 1500, hpBefore: 1000, maxHp: 1000, attackerId: 2000001, targetId: 794 }],
    ["non-overhit-kill", { overHit: true, damage: 1000, hpBefore: 1000, maxHp: 1000, attackerId: 2000001, targetId: 794 }],
    ["non-overhit-skill", { overHit: false, damage: 1500, hpBefore: 1000, maxHp: 1000, attackerId: 2000001, targetId: 794 }],
    ["strong-type-denominator", { overHit: true, damage: 4000, hpBefore: 3000, maxHp: 3186, attackerId: 2000001, targetId: 794 }],
    ["half-strong-type-denominator", { overHit: true, damage: 700, hpBefore: 600, maxHp: 640, attackerId: 2000001, targetId: 784 }],
    ["tiny-overhit", { overHit: true, damage: 1001, hpBefore: 1000, maxHp: 1, attackerId: 2000001, targetId: 100 }],
  ]) {
    vectors.push(vec(
      "damage.overhit_capture", "overhit-" + id,
      input, d3OverhitCapture(input), "boolean+integer", ["l2solo-js-overhit", "l2solo-js-c4-skill-effects", "l2solo-js-attack"], "reference_formula",
    ));
  }
  for (const [id, hpBefore, maxHp, overhitDamage, bonus] of [
    ["bonus-25pct-cap", 1000, 1000, 500, 0.25], ["bonus-half", 1000, 1000, 500, 0.25], ["bonus-tiny", 1000, 1000, 100, 0.1],
  ]) {
    const ratio = Math.min(0.25, overhitDamage / Math.max(1, maxHp));
    if (Math.abs(ratio - bonus) > 1e-9) throw new Error("overhit bonus mismatch " + id);
    vectors.push(vec(
      "damage.overhit_capture", "overhit-bonus-" + id,
      { hpBefore, maxHp, overhitDamage }, { ratio }, "f64", ["l2solo-js-overhit", "l2solo-js-attack"], "reference_formula",
    ));
  }
  // damage.rounding_and_minimum: public JS half-up defaults are kept as a note;
  // final C4 target truncates toward zero at the application boundary with
  // minimum 0, perfect block 1, magic full-failure base 1 and half raw*0.5
  // without a min-1 guard.
  for (const [id, raw, rule] of [
    ["round-0.4", 0.4, "physical"], ["round-0.49", 0.49, "physical"], ["round-0.5", 0.5, "physical"], ["round-0.51", 0.51, "physical"],
    ["round-1.5", 1.5, "physical"], ["round-2.5", 2.5, "physical"], ["round-0.6", 0.6, "physical"], ["round-negative", -0.6, "physical"],
  ]) {
    const jsRounded = Math.round(raw);
    const v = vec(
      "damage.rounding_and_minimum", "round-" + id,
      { raw, rule }, { jsRounded, nativeDamage: Math.max(0, jsRounded), c4MinDamage: raw > 0 ? Math.max(1, jsRounded) : 0, truncTowardZero: refTruncTowardZero(raw) },
      "f64+integer", citations, "reference_formula",
    );
    v.notes = "Public JS half-up default note: jsRounded/nativeDamage/c4MinDamage record the public JS/native default; the final C4 target truncates toward zero at the application boundary (truncTowardZero, min 0; see trunc-* rows).";
    vectors.push(v);
  }
  for (const [id, raw, kind] of [["perfect-block", 0, "perfectBlock"], ["magic-half-0.5", 0.5, "magicHalf"], ["magic-half-1.5", 1.5, "magicHalf"], ["magic-half-2.4", 2.4, "magicHalf"], ["magic-full-resist", 100, "magicResist"]]) {
    let nativeDamage;
    if (kind === "perfectBlock") nativeDamage = 1;
    else if (kind === "magicHalf") nativeDamage = refTruncTowardZero(raw * 0.5);
    else nativeDamage = 0;
    const expected = { nativeDamage, c4MagicFailureDamage: kind === "magicResist" ? 1 : null };
    if (kind === "magicHalf") expected.publicDefaultDamage = Math.max(1, Math.round(raw * 0.5));
    if (kind === "magicResist") expected.targetMagicFailureDamage = 1;
    const v = vec(
      "damage.rounding_and_minimum", "edge-" + id,
      { raw, kind }, expected,
      "integer", citations, "reference_formula",
    );
    if (kind === "magicHalf") v.notes = "Half-resist raw*0.5 truncates toward zero with no min-1 guard: " + raw + "*0.5 = " + (raw * 0.5) + " -> " + nativeDamage + " (public max(1, round) default was " + expected.publicDefaultDamage + ").";
    if (kind === "magicResist") v.notes = "Magic full failure: native default 0; final base damage 1.";
    if (kind === "perfectBlock") v.notes = "Perfect block damage is exactly 1.";
    vectors.push(v);
  }
  for (const [id, raw] of [["trunc-0.5", 0.5], ["trunc-1.5", 1.5], ["trunc-2.4", 2.4], ["trunc-negative-0.6", -0.6]]) {
    const truncated = refTruncTowardZero(raw);
    const v = vec(
      "damage.rounding_and_minimum", "" + id,
      { raw, kind: "truncTowardZero" }, { trunc: truncated, nativeDamage: Math.max(0, truncated) },
      "f64+integer", citations, "reference_formula",
    );
    v.notes = "Final C4 application boundary truncates toward zero then floors at 0: trunc(" + raw + ") = " + truncated + ", nativeDamage = " + Math.max(0, truncated) + ".";
    vectors.push(v);
  }
  addFile("damage-formulas.json", makeFile(
    ["damage.physical_formula", "damage.physical_skill_resolution", "damage.blow_formula", "damage.magic_formula", "damage.reflection", "damage.life_steal", "damage.overhit_capture", "damage.rounding_and_minimum"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula"], citationIds: [] },
    vectors,
    { references: { note: "Final target combat targets: damage.physical_formula uses the continuous symmetric spreadMultiplier 1+(2r-1)*seed/100 (26 vectors; QA fixture inputs keep a note where the old discrete spread differs); damage.physical_skill_resolution rolls are ordered [blockRoll, perfectRoll, spreadRoll, critRoll] with block-first shield, conditional perfect block rollPerfect*100 <= 2*target DEX factor, perfect damage 1 and never crit, and truncation toward zero at application (9 vectors); damage.blow_formula uses the final internal blow raw formula with critAdd constant 6.0, no minimum-1 denominator guard and the DEX-factor blow crit roll (15 vectors); damage.magic_formula full-success raw/crit x4 vectors are unchanged (16). damage.rounding_and_minimum records public JS half-up defaults as notes (8 round rows), updates the magic-half/perfect-block/full-failure target edges (5 rows) and adds 4 truncation-toward-zero rows (17 total)." } },
  ));
}
// ---------------------------------------------------------------------------
// requirements: req.gear_requirements, req.bitmask_evaluator, req.condition_flags,
// skillreq.weapon_mask_and_weapons_allowed, skillreq.conditions_and_reagents.
// ---------------------------------------------------------------------------
function d3WeaponMask(kind, slot, hasShield) {
  const table = {
    "Weapon.Sword": 4, "Weapon.Blunt": 8, "Weapon.Knife": 16, "Weapon.Bow": 32, "Weapon.Pole": 64,
    "Weapon.Fist": 256, "Weapon.Dual": 512, "Weapon.DualFist": 1024, "Weapon.GreatSword": 2048, "Weapon.BigBlunt": 16384,
  };
  let resolved = kind;
  if (kind === "Weapon.Blunt" && Number(slot) === 14) resolved = "Weapon.BigBlunt";
  const mask = table[resolved] || 0;
  return hasShield ? (mask | (1 << 20)) : mask;
}
function d3GearRequirement(input) {
  const actual = input.actual || {};
  const req = input.requirements || {};
  const weaponMask = d3WeaponMask(actual.weaponKind || "", actual.weaponSlot, !!actual.hasShield);
  if (req.weaponsAllowed && (req.weaponsAllowed & weaponMask) === 0) return { allowed: false, reason: "weapon", weaponMask };
  if (req.shield && !actual.hasShield) return { allowed: false, reason: "shield", weaponMask };
  if (req.charges && (actual.charges || 0) < req.charges) return { allowed: false, reason: "charges", weaponMask };
  if (req.itemCount && (actual.itemCount || 0) < req.itemCount) return { allowed: false, reason: "items", weaponMask };
  if (!d3RefPassiveRequirements(req, actual)) return { allowed: false, reason: "gear", weaponMask };
  if (!d3RefCondition(req.condition, actual)) return { allowed: false, reason: "condition", weaponMask };
  return { allowed: true, reason: null, weaponMask };
}
function d3BitmaskHolds(input) {
  const flags = Number(input.reqFlags) || 0;
  if (flags === 0) return true;
  const g = input.gear || {};
  const r = input.req || {};
  if ((flags & 1) && !((Number(g.weapon) & Number(r.weapon)) !== 0)) return false;
  if ((flags & 2) && !((Number(g.armor) & Number(r.armorAll)) === Number(r.armorAll))) return false;
  if ((flags & 4) && !((Number(g.armor) & Number(r.armorAny)) !== 0)) return false;
  if ((flags & 8) && !((Number(g.armor) & Number(r.exclArmor)) === 0)) return false;
  if ((flags & 16) && !((Number(g.set) & Number(r.set)) !== 0)) return false;
  if ((flags & 32) && !((Number(g.set) & Number(r.exclSet)) === 0)) return false;
  if ((flags & 64) && !g.shield) return false;
  return true;
}
function d3ConditionFlagsHolds(input) {
  const flags = Number(input.flags) || 0;
  const s = input.situation || {};
  if (flags === 0) return true;
  if (flags & 1) return false;
  if ((flags & 2) && !s.seated) return false;
  if ((flags & 4) && s.seated) return false;
  if ((flags & 8) && !s.isNight) return false;
  if ((flags & 16) && s.isNight) return false;
  if ((flags & 32) && !s.moving) return false;
  if ((flags & 64) && s.moving) return false;
  if ((flags & 128) && !s.walking) return false;
  if ((flags & 256) && s.walking) return false;
  if (flags & 512) {
    const maxHp = Number(s.maxHp);
    if (!(maxHp > 0) || Number(s.hp) * 100 > maxHp * Number(input.hpPercentAtMost)) return false;
  }
  return true;
}
function d3ActiveRequirement(input) {
  const s = input.state || {};
  const r = input.requirements || {};
  if (r.hpCost && s.isSummon && (s.hp || 0) <= r.hpCost) return { allowed: false, reason: "hp_cost", message: "Not enough HP." };
  if (s.mounted && !r.spell && s.skillId !== 325) return { allowed: false, reason: "mounted", message: "Physical skills cannot be used while riding a strider." };
  if (r.summon && !s.summonValid) return { allowed: false, reason: "summon" };
  if (r.genericReagent && (s.itemCount || 0) < r.itemCount) return { allowed: false, reason: "items", message: "Not enough required items." };
  if (r.createItemMaterial && (s.materialCount || 0) < r.materialCount) return { allowed: false, reason: "material", message: "Not enough required items." };
  if (r.charges && (s.charges || 0) < r.charges) return { allowed: false, reason: "charges", message: "Not enough charges." };
  const weaponMask = d3WeaponMask(s.weaponKind || "", s.weaponSlot, !!s.hasShield);
  if (r.weaponsAllowed && (r.weaponsAllowed & weaponMask) === 0) return { allowed: false, reason: "weapon", message: "Incorrect weapon.", weaponMask };
  if (r.shield && !s.hasShield) return { allowed: false, reason: "shield", message: "A shield must be equipped." };
  if (r.standing && s.seated) return { allowed: false, reason: "standing", message: "Cannot use while sitting." };
  if (r.hpPercentAtMost !== undefined && r.hpPercentAtMost !== null) {
    const maxHp = Number(s.maxHp) || 0;
    if (maxHp > 0 && Number(s.hp) * 100 > maxHp * Number(r.hpPercentAtMost)) {
      return { allowed: false, reason: "hp_percent", message: "Can only be used when one's own remaining HP is " + r.hpPercentAtMost + "% or less." };
    }
  }
  if (r.clanLeader && !s.clanLeader) return { allowed: false, reason: "clan_leader" };
  if (r.elementalSeeds && !s.elementalSeeds) return { allowed: false, reason: "elemental_seeds", message: "Proper elemental seeds required." };
  if (r.night && !s.isNight) return { allowed: false, reason: "night" };
  if (r.siegeAttacker && !s.siegeAttacker) return { allowed: false, reason: "siege_attacker" };
  return { allowed: true, reason: null, message: null, weaponMask };
}
function d3ChargeLifecycle(input) {
  const op = input.op;
  const current = Number(input.current) || 0;
  if (op === "add") {
    const max = Number(input.max) || 0;
    const next = max > 0 ? Math.min(max, current + 1) : current + 1;
    return { charges: next, expiryMs: next > 0 ? 600000 : 0 };
  }
  if (op === "consume") {
    const need = Number(input.need) || 0;
    if (current < need) return { allowed: false, charges: current };
    return { allowed: true, charges: current - need };
  }
  if (op === "expire") return { charges: 0 };
  if (op === "death") return { charges: 0 };
  throw new Error("unknown charge op " + op);
}
function buildRequirements() {
  const citations = ["l2solo-js-skill-requirements", "l2solo-js-weapon-mask", "l2solo-js-toggle-skills", "l2solo-js-effect-stats", "l2solo-js-skill-rules-data", "l2solo-js-c4-skill-rules", "l2solo-js-attack"];
  const vectors = [];
  // req.gear_requirements gating matrix
  const gearCases = [
    ["weapon-mask-pass", { weaponKind: "Weapon.Sword", hasShield: false }, { weaponsAllowed: 4 }],
    ["weapon-mask-fail", { weaponKind: "Weapon.Bow", hasShield: false }, { weaponsAllowed: 4 }],
    ["weapon-mask-unrestricted", { weaponKind: "Weapon.Bow", hasShield: false }, { weaponsAllowed: 0 }],
    ["weapon-kinds-pass", { weaponKind: "Weapon.Sword", armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, { weaponKinds: ["Weapon.Sword"] }],
    ["weapon-kinds-fail", { weaponKind: "Weapon.Bow", armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, { weaponKinds: ["Weapon.Sword"] }],
    ["armor-kind-fail", { weaponKind: "Weapon.Sword", armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, { armorKind: "Armor.Heavy" }],
    ["set-kind-pass", { weaponKind: "Weapon.Sword", armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, { armorSetKind: "Armor.Light" }],
    ["excluded-set-fail", { weaponKind: "Weapon.Sword", armorKind: "Armor.Light", armorSetKind: "Armor.Light", hasShield: false }, { excludedArmorSetKinds: ["Armor.Light"] }],
    ["shield-pass", { weaponKind: "Weapon.Sword", hasShield: true }, { shield: true }],
    ["shield-fail", { weaponKind: "Weapon.Sword", hasShield: false }, { shield: true }],
    ["charges-pass", { weaponKind: "Weapon.Sword", hasShield: false, charges: 3 }, { charges: 3 }],
    ["charges-fail", { weaponKind: "Weapon.Sword", hasShield: false, charges: 2 }, { charges: 3 }],
    ["item-pass", { weaponKind: "Weapon.Sword", hasShield: false, itemCount: 7 }, { itemCount: 7 }],
    ["item-fail", { weaponKind: "Weapon.Sword", hasShield: false, itemCount: 2 }, { itemCount: 3 }],
    ["condition-hp-pass", { weaponKind: "Weapon.Sword", hasShield: false, hp: 20, maxHp: 100 }, { condition: { hpPercentAtMost: 20 } }],
    ["condition-hp-fail", { weaponKind: "Weapon.Sword", hasShield: false, hp: 21, maxHp: 100 }, { condition: { hpPercentAtMost: 20 } }],
    ["bigblunt-slot14", { weaponKind: "Weapon.Blunt", weaponSlot: 14, hasShield: false }, { weaponsAllowed: 16384 }],
    ["blunt-slot7", { weaponKind: "Weapon.Blunt", weaponSlot: 7, hasShield: false }, { weaponsAllowed: 8 }],
    ["shield-bit", { weaponKind: "Weapon.Sword", hasShield: true }, { weaponsAllowed: (1 << 20) }],
  ];
  for (const [id, actual, requirements] of gearCases) {
    vectors.push(vec(
      "req.gear_requirements", "gear-" + id,
      { actual, requirements }, d3GearRequirement({ actual, requirements }),
      "boolean+integer", citations, "reference_formula",
    ));
  }
  // req.bitmask_evaluator truth table
  const bitmaskCases = [];
  const reqBase = { weapon: 4, armorAll: 3, armorAny: 12, exclArmor: 8, set: 16, exclSet: 32, shield: false };
  const gearPass = { weapon: 4, armor: 3, set: 16, shield: true };
  const gearFailWeapon = { weapon: 8, armor: 3, set: 16, shield: true };
  bitmaskCases.push(["zero-flags", 0, {}, gearPass, true]);
  for (const [flag, pass] of [[1, true], [2, true], [4, true], [8, true], [16, true], [32, true], [64, true]]) {
    for (const [gname, gear] of [["pass", gearPass], ["fail", gearFailWeapon]]) {
      const req = { ...reqBase, shield: flag === 64 ? false : reqBase.shield };
      const expected = d3BitmaskHolds({ reqFlags: flag, req, gear });
      if ((flag === 1 || flag === 64) && gname === "pass" && expected !== pass) throw new Error("bitmask reference mismatch " + flag);
      bitmaskCases.push(["flag" + flag + "-" + gname, flag, req, gear, expected]);
    }
  }
  bitmaskCases.push(["all-flags-pass", 127, reqBase, gearPass, d3BitmaskHolds({ reqFlags: 127, req: reqBase, gear: gearPass })]);
  bitmaskCases.push(["all-flags-fail", 127, reqBase, gearFailWeapon, d3BitmaskHolds({ reqFlags: 127, req: reqBase, gear: gearFailWeapon })]);
  for (const [id, reqFlags, req, gear, expected] of bitmaskCases) {
    vectors.push(vec(
      "req.bitmask_evaluator", "bitmask-" + id,
      { reqFlags, req, gear }, { holds: expected }, "boolean+integer", citations, "reference_formula",
    ));
  }
  // req.condition_flags truth table
  const condCases = [
    ["zero", 0, {}, {}, true], ["always-false", 1, {}, {}, false], ["seated-pass", 2, { seated: true }, {}, true],
    ["seated-fail", 2, { seated: false }, {}, false], ["not-seated-pass", 4, { seated: false }, {}, true],
    ["night-pass", 8, { isNight: true }, {}, true], ["night-fail", 8, { isNight: false }, {}, false],
    ["not-night", 16, { isNight: false }, {}, true], ["moving-pass", 32, { moving: true }, {}, true],
    ["moving-fail", 32, { moving: false }, {}, false], ["walking-pass", 128, { walking: true }, {}, true],
    ["walking-fail", 128, { walking: false }, {}, false], ["hp-at-threshold", 512, { hp: 50, maxHp: 100 }, { hpPercentAtMost: 50 }, true],
    ["hp-above", 512, { hp: 50.1, maxHp: 100 }, { hpPercentAtMost: 50 }, false], ["hp-zero-max", 512, { hp: 50, maxHp: 0 }, { hpPercentAtMost: 50 }, false],
    ["hp-nan-max", 512, { hp: 50, maxHp: null }, { hpPercentAtMost: 50 }, false],
    ["combined-pass", 2 | 8 | 32, { seated: true, isNight: true, moving: true }, {}, true],
    ["combined-fail", 2 | 8 | 32, { seated: true, isNight: false, moving: true }, {}, false],
  ];
  for (const [id, flags, situation, extra, expected] of condCases) {
    const input = { flags, situation, ...extra };
    const actual = d3ConditionFlagsHolds(input);
    if (actual !== expected) throw new Error("condition flag mismatch " + id);
    vectors.push(vec(
      "req.condition_flags", "cond-" + id,
      input, { holds: actual }, "boolean+integer", citations, "reference_formula",
    ));
  }
  addFile("requirements.json", makeFile(
    ["req.gear_requirements", "req.bitmask_evaluator", "req.condition_flags"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] },
    vectors,
  ));
}
function buildSkillReq() {
  const citations = ["l2solo-js-weapon-mask", "l2solo-js-skill-requirements", "l2solo-js-toggle-skills", "l2solo-js-attack", "l2solo-js-skill-item-requirements", "l2solo-js-charge-lifecycle", "l2solo-js-c4-skill-effects", "l2solo-js-skill-rules-data"];
  const vectors = [];
  // skillreq.weapon_mask_and_weapons_allowed: full mask matrix + gating pairs.
  const kinds = ["Weapon.Sword", "Weapon.Blunt", "Weapon.Knife", "Weapon.Bow", "Weapon.Pole", "Weapon.Fist", "Weapon.Dual", "Weapon.DualFist", "Weapon.GreatSword", "Weapon.BigBlunt", "Weapon.Etc", ""];
  for (const kind of kinds) {
    for (const slot of [7, 14]) {
      for (const hasShield of [false, true]) {
        vectors.push(vec(
          "skillreq.weapon_mask_and_weapons_allowed", "mask-" + (kind || "unarmed") + "-" + slot + "-" + (hasShield ? "shield" : "nosheld"),
          { kind, slot, hasShield }, { mask: d3WeaponMask(kind, slot, hasShield) }, "integer", citations, "reference_formula",
        ));
      }
    }
  }
  for (const [id, kind, slot, hasShield, weaponsAllowed, allowed] of [
    ["sword-allowed", "Weapon.Sword", 7, false, 4, true], ["sword-denied-bow-mask", "Weapon.Sword", 7, false, 32, false],
    ["unrestricted-zero", "Weapon.Bow", 7, false, 0, true], ["bigblunt-mask", "Weapon.Blunt", 14, false, 16384, true],
    ["bigblunt-not-blunt-mask", "Weapon.Blunt", 14, false, 8, false], ["shield-bit-allowed", "Weapon.Sword", 7, true, 1048576, true],
    ["shield-bit-missing", "Weapon.Sword", 7, false, 1048576, false],
  ]) {
    const mask = d3WeaponMask(kind, slot, hasShield);
    const actual = weaponsAllowed === 0 || (weaponsAllowed & mask) !== 0;
    vectors.push(vec(
      "skillreq.weapon_mask_and_weapons_allowed", "allowed-" + id,
      { kind, slot, hasShield, weaponsAllowed }, { mask, allowed: actual, expectedAllowed: allowed, reason: actual ? null : "Incorrect weapon." },
      "boolean+integer", citations, "reference_formula",
    ));
  }
  // skillreq.conditions_and_reagents: failure matrix, charges, createItem, reagent consumption.
  const reqCases = [
    ["pass", {}, {}],
    ["hp-cost-fail", { hp: 100, isSummon: true }, { hpCost: 100 }],
    ["hp-cost-nonsummon-pass", { hp: 50 }, { hpCost: 100 }],
    ["hp-cost-summon-pass", { hp: 101, isSummon: true }, { hpCost: 100 }],
    ["mounted-physical-fail", { hp: 500, mounted: true, weaponKind: "Weapon.Sword", hasShield: false }, { physicalSkill: true }],
    ["mounted-spell-pass", { hp: 500, mounted: true }, { physicalSkill: true, spell: true }],
    ["mounted-nonspell-fail", { hp: 500, mounted: true }, {}],
    ["mounted-skill325-pass", { hp: 500, mounted: true, skillId: 325 }, {}],
    ["summon-fail", { hp: 500, summonValid: false }, { summon: true }],
    ["generic-reagent-fail", { hp: 500, itemCount: 2 }, { genericReagent: true, itemCount: 3 }],
    ["create-item-material-fail", { hp: 500, materialCount: 0 }, { createItemMaterial: true, materialCount: 1 }],
    ["charges-fail", { hp: 500, charges: 0 }, { charges: 1 }],
    ["weapons-allowed-fail", { hp: 500, weaponKind: "Weapon.Bow", hasShield: false }, { weaponsAllowed: 4 }],
    ["shield-fail", { hp: 500, weaponKind: "Weapon.Sword", hasShield: false }, { shield: true }],
    ["standing-fail", { hp: 500, seated: true }, { standing: true }],
    ["hp-percent-fail", { hp: 60, maxHp: 100 }, { hpPercentAtMost: 50 }],
    ["hp-percent-pass", { hp: 50, maxHp: 100 }, { hpPercentAtMost: 50 }],
    ["hp-percent-zero-max-pass", { hp: 50, maxHp: 0 }, { hpPercentAtMost: 50 }],
    ["clan-leader-fail", { hp: 500, clanLeader: false }, { clanLeader: true }],
    ["elemental-seeds-fail", { hp: 500, elementalSeeds: false }, { elementalSeeds: true }],
    ["night-fail", { hp: 500, isNight: false }, { night: true }],
    ["siege-attacker-fail", { hp: 500, siegeAttacker: false }, { siegeAttacker: true }],
    ["order-items-before-weapon", { hp: 500, itemCount: 0, weaponKind: "Weapon.Bow", hasShield: false }, { genericReagent: true, itemCount: 1, weaponsAllowed: 4 }],
  ];
  for (const [id, state, requirements] of reqCases) {
    vectors.push(vec(
      "skillreq.conditions_and_reagents", "req-" + id,
      { state, requirements }, d3ActiveRequirement({ state, requirements }),
      "boolean", citations, "reference_formula",
    ));
  }
  for (const [id, input] of [
    ["charge-add-0-to-1", { op: "add", current: 0, max: 0 }], ["charge-add-cap-3", { op: "add", current: 3, max: 5 }],
    ["charge-add-uncapped", { op: "add", current: 5, max: 0 }], ["charge-consume-pass", { op: "consume", current: 3, need: 2 }],
    ["charge-consume-fail", { op: "consume", current: 1, need: 2 }], ["charge-expire", { op: "expire", current: 3 }],
    ["charge-death-clear", { op: "death", current: 3 }],
  ]) {
    vectors.push(vec(
      "skillreq.conditions_and_reagents", "charge-" + id,
      input, d3ChargeLifecycle(input), "integer+boolean", citations, "reference_formula",
    ));
  }
  for (const [id, input] of [
    ["reagent-consumed-on-success", { skillType: "damage", success: true, itemCount: 7, required: 3, shouldConsume: true }],
    ["reagent-not-consumed-on-fail", { skillType: "damage", success: false, itemCount: 7, required: 3, shouldConsume: true }],
    ["heal-no-generic-reagent", { skillType: "heal", success: true, itemCount: 7, required: 0, shouldConsume: false }],
    ["healpercent-consumes-reagent", { skillType: "healPercent", success: true, itemCount: 7, required: 3, shouldConsume: true }],
    ["create-item-material-success", { createItem: true, success: true, materialCount: 5, materialRequired: 3, productCount: 10 }],
    ["create-item-material-fail", { createItem: true, success: false, materialCount: 2, materialRequired: 3, productCount: 10 }],
  ]) {
    if (input.createItem) {
      const allowed = (input.materialCount || 0) >= (input.materialRequired || 0) && input.success;
      vectors.push(vec(
        "skillreq.conditions_and_reagents", "item-" + id,
        input, { allowed, materialConsumed: allowed ? input.materialRequired : 0, productsCreated: allowed ? input.productCount : 0, itemConsumed: 0 },
        "integer+boolean", citations, "reference_formula",
      ));
    } else {
      const consumed = input.shouldConsume && input.success && input.itemCount >= input.required ? input.required : 0;
      vectors.push(vec(
        "skillreq.conditions_and_reagents", "item-" + id,
        input, { itemConsumed: consumed, remaining: input.itemCount - consumed }, "integer+boolean", citations, "reference_formula",
      ));
    }
  }
  addFile("skillreq.json", makeFile(
    ["skillreq.weapon_mask_and_weapons_allowed", "skillreq.conditions_and_reagents"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] },
    vectors,
  ));
}

// ---------------------------------------------------------------------------
// Shared data parsers for the D3b skill/summon/effect/SA vector pass.
// ---------------------------------------------------------------------------
function d3ParseTickDef(attrs, attrName) {
  const marker = "RuleAttr::" + attrName + "(TickEffectDef { ";
  const source = String(attrs || "");
  const idx = source.indexOf(marker);
  if (idx < 0) return null;
  const seg = source.slice(idx + marker.length);
  const end = seg.indexOf(" })");
  const body = end >= 0 ? seg.slice(0, end) : seg;
  const num = (key) => {
    const p = body.indexOf(key + ": ");
    if (p < 0) return null;
    const rest = body.slice(p + key.length + 2);
    const m = rest.match(/^-?[0-9.]+/);
    return m ? Number(m[0]) : null;
  };
  const count = num("count");
  const intervalMs = num("interval_ms");
  const amountStart = body.indexOf("amount: ");
  const amountEnd = body.indexOf(", amount_by_level");
  let amount = null;
  if (amountStart >= 0 && amountEnd > amountStart) {
    const part = body.slice(amountStart + "amount: ".length, amountEnd).trim();
    if (part.startsWith("Some(")) {
      const inner = part.slice(5, part.indexOf(")"));
      if (Number.isFinite(Number(inner))) amount = Number(inner);
    }
  }
  const arrStart = body.indexOf("amount_by_level: &[");
  let amounts = [];
  if (arrStart >= 0) {
    const start = arrStart + "amount_by_level: &[".length;
    const stop = body.indexOf("]", start);
    amounts = body.slice(start, stop).split(",").map((s) => Number(s.trim())).filter((n) => Number.isFinite(n));
  }
  return { count, intervalMs, amount, amountByLevel: amounts };
}
const C4_REMOVED_LEGACY_ITEM_SKILL_IDS = new Set([65, 725, 726, 727, 728, 1062]);
const C4_ADDED_ITEM_SKILLS = [
  [729,2006,1], [730,2007,1], [947,2015,1], [948,2016,1], [951,2017,1], [952,2018,1], [955,2019,1], [956,2020,1],
  [959,2021,1], [960,2022,1], [4677,2074,1], [4678,2075,1], [4679,2076,1], [4680,2077,1], [5062,2097,1,0], [5063,2097,2,0],
  [5064,2097,3,0], [5134,2078,1], [5135,2079,1], [5136,2080,1], [5137,2081,1], [5138,2082,1], [5139,2083,1], [5140,2084,1],
  [5141,2085,1], [5142,2086,1], [5143,2087,1], [5144,2088,1], [5145,2089,1], [5146,2090,1], [5147,2091,1], [5148,2092,1],
  [5149,2093,1], [5150,2094,1], [5151,2095,1], [5228,2097,3,0], [5229,2097,3,0], [5250,2104,1], [5251,2105,1], [5252,2106,1],
  [5253,2107,1], [5254,2108,1], [5255,2109,1], [5256,2110,1], [5257,2111,1], [5258,2112,1], [5259,2113,1], [5260,2114,1],
  [5261,2115,1], [5262,2116,1], [5263,2117,1], [5264,2118,1], [5265,2119,1], [5266,2120,1], [5267,2121,1], [5342,2097,1,0],
  [5343,2097,1,0], [5344,2097,1,0], [5345,2097,1,0], [5356,2097,1,0], [5357,2097,1,0], [5358,2097,1,0], [5359,2097,1,0], [5360,2097,1,0],
  [5361,2097,1,0], [5362,2097,1,0], [5363,2097,1,0], [5906,2096,1,0], [5907,2096,1,0], [5909,2096,1,0], [5910,2096,1,0], [5912,2096,1,0],
  [5913,2096,1,0], [5916,2171,1], [5944,2172,1], [5955,2173,1], [5966,2176,1], [5967,2176,2], [5968,2176,3], [5969,2176,4],
  [6007,2174,1], [6008,2174,2], [6009,2174,3], [6010,2175,1], [6389,2003,1], [6390,2004,1], [6391,2005,1], [6409,2166,2],
  [6410,2038,1], [6411,2190,1], [6412,2190,2], [6413,2190,3], [6414,2190,4], [6415,2190,5], [6416,2190,6], [6417,2190,7],
  [6418,2190,8], [6419,2190,9], [6420,2191,1], [6421,2191,2], [6422,2191,3], [6423,2191,4], [6424,2191,5], [6425,2191,6],
  [6426,2191,7], [6427,2191,8], [6428,2191,9], [6429,2192,1], [6430,2192,2], [6431,2192,3], [6432,2192,4], [6433,2192,5],
  [6434,2192,6], [6435,2192,7], [6436,2192,8], [6437,2192,9], [6438,2193,1], [6439,2193,2], [6440,2193,3], [6441,2193,4],
  [6442,2193,5], [6443,2193,6], [6444,2193,7], [6445,2193,8], [6446,2193,9], [6447,2194,1], [6448,2194,2], [6449,2194,3],
  [6450,2194,4], [6451,2194,5], [6452,2194,6], [6453,2194,7], [6454,2194,8], [6455,2194,9], [6456,2195,1], [6457,2195,2],
  [6458,2195,3], [6459,2195,4], [6460,2195,5], [6461,2195,6], [6462,2195,7], [6463,2195,8], [6464,2195,9], [6465,2196,1],
  [6466,2196,2], [6467,2196,3], [6468,2196,4], [6469,2196,5], [6470,2196,6], [6471,2196,7], [6472,2196,8], [6473,2196,9],
  [6474,2197,1], [6475,2197,2], [6476,2197,3], [6477,2197,4], [6478,2197,5], [6479,2197,6], [6480,2197,7], [6481,2197,8],
  [6482,2197,9], [6483,2198,1], [6484,2198,2], [6485,2198,3], [6486,2198,4], [6487,2198,5], [6488,2198,6], [6489,2198,7],
  [6490,2198,8], [6491,2198,9], [6492,2199,1], [6493,2199,2], [6494,2199,3], [6495,2200,1], [6496,2200,2], [6497,2200,3],
  [6498,2201,1], [6499,2201,2], [6500,2201,3], [6501,2202,1], [6502,2202,2], [6503,2202,3], [6504,2203,1], [6505,2203,2],
  [6506,2203,3], [6507,2204,1], [6508,2204,2], [6509,2204,3], [6510,2205,1], [6511,2205,2], [6512,2205,3], [6513,2206,1],
  [6514,2206,2], [6515,2206,3], [6516,2207,1], [6517,2207,2], [6518,2207,3], [6569,2027,1], [6570,2209,1], [6571,2028,1],
  [6572,2210,1], [6573,2029,1], [6574,2211,1], [6575,2030,1], [6576,2212,1], [6577,2026,1], [6578,2208,1], [6643,2188,1],
  [6644,2189,1], [6645,2033,1], [6646,2008,1], [6647,2009,1], [7629,2217,1], [7630,2217,2], [7631,2217,3], [7632,2217,4],
  [7633,2217,5], [7634,2219,1], [7635,2219,2], [7636,2218,1], [7637,2218,2], [7725,2218,3], [7726,2220,1], [7727,2220,2],
  [7728,2220,3], [7729,2220,4], [7730,2220,5], [7731,2220,6], [7732,2220,7], [7733,2220,8], [7734,2220,9], [7735,2221,1],
  [7736,2221,2], [7737,2221,3], [7738,2221,4], [7739,2221,5], [7740,2221,6], [7741,2221,7], [7742,2221,8], [7743,2221,9],
  [7744,2222,1], [7745,2222,2], [7746,2222,3], [7747,2222,4], [7748,2222,5], [7749,2222,6], [7750,2222,7], [7751,2222,8],
  [7752,2222,9], [7753,2223,1], [7754,2223,2], [7755,2223,3], [7756,2223,4], [7757,2223,5], [7758,2223,6], [7759,2223,7],
  [7760,2223,8], [7761,2223,9], [7762,2224,1], [7763,2224,2], [7764,2224,3], [7765,2224,4], [7766,2224,5], [7767,2224,6],
  [7768,2224,7], [7769,2224,8], [7770,2224,9], [7771,2225,1], [7772,2225,2], [7773,2225,3], [7774,2225,4], [7775,2225,5],
  [7776,2225,6], [7777,2225,7], [7778,2225,8], [7779,2225,9], [7780,2226,1], [7781,2226,2], [7782,2226,3], [7783,2226,4],
  [7784,2226,5], [7785,2226,6], [7786,2226,7], [7787,2226,8], [7788,2226,9], [7789,2227,1], [7790,2227,2], [7791,2227,3],
  [7792,2227,4], [7793,2227,5], [7794,2227,6], [7795,2227,7], [7796,2227,8], [7797,2227,9], [7798,2228,1], [7799,2228,2],
  [7800,2228,3], [7801,2228,4], [7802,2228,5], [7803,2228,6], [7804,2228,7], [7805,2228,8], [7806,2228,9],
];
function d3ParseItemSkills() {
  // Loads the pinned b7df731ac snapshot (never live crates/) and applies the
  // explicit frozen C4 cleanup/alignment delta table above.
  const source = pinnedText("crates/l2-items-core/src/item_skills.rs");
  if (!source) throw new Error("pinned b7df731ac crates/l2-items-core/src/item_skills.rs unavailable");
  const rows = [];
  const removedFound = new Set();
  for (const rawLine of source.split("\n")) {
    const line = rawLine.trim();
    if (!line.startsWith("ItemSkillDef {")) continue;
    const numField = (name) => {
      const p = line.indexOf(name + ": ");
      if (p < 0) return null;
      const rest = line.slice(p + name.length + 2);
      const m = rest.match(/^-?[0-9]+/);
      return m ? Number(m[0]) : null;
    };
    const optString = (name) => {
      const p = line.indexOf(name + ": ");
      if (p < 0) return null;
      const rest = line.slice(p + name.length + 2);
      if (rest.startsWith("None")) return null;
      if (rest.startsWith("Some(\"")) {
        const end = rest.indexOf("\"", 6);
        return rest.slice(6, end);
      }
      return null;
    };
    const arrField = (name) => {
      const marker = name + ": &[";
      const p = line.indexOf(marker);
      if (p < 0) return [];
      const start = p + marker.length;
      const end = line.indexOf("]", start);
      const inner = line.slice(start, end);
      return [...inner.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
    };
    const consumeP = line.indexOf("consume: ");
    const consume = consumeP >= 0 && line.slice(consumeP + "consume: ".length).startsWith("true");
    const selfId = numField("self_id");
    if (C4_REMOVED_LEGACY_ITEM_SKILL_IDS.has(selfId)) {
      removedFound.add(selfId);
      continue;
    }
    rows.push({
      selfId,
      skillId: numField("skill_id"),
      level: numField("level"),
      consume,
      handler: optString("handler"),
      foodFor: arrField("food_for"),
      teleport: optString("teleport"),
      npcId: numField("npc_id"),
      summonType: numField("summon_type"),
      grade: optString("grade"),
    });
  }
  for (const legacyId of C4_REMOVED_LEGACY_ITEM_SKILL_IDS) {
    if (!removedFound.has(legacyId)) {
      throw new Error("expected legacy item skill missing from pinned b7df731ac snapshot: " + legacyId);
    }
  }
  const existingKeys = new Set(rows.map((r) => `${r.selfId}:${r.skillId}:${r.level}`));
  for (const [selfId, skillId, level, consumeFlag] of C4_ADDED_ITEM_SKILLS) {
    const key = `${selfId}:${skillId}:${level}`;
    if (existingKeys.has(key)) throw new Error("duplicate item skill in frozen C4 delta: " + key);
    existingKeys.add(key);
    rows.push({
      selfId,
      skillId,
      level,
      consume: consumeFlag !== 0,
      handler: null,
      foodFor: [],
      teleport: null,
      npcId: null,
      summonType: null,
      grade: null,
    });
  }
  rows.sort((a, b) => a.selfId - b.selfId || a.skillId - b.skillId || a.level - b.level);
  if (rows.length !== 728 || rows[0].selfId !== 729 || rows[rows.length - 1].selfId !== 7806) {
    throw new Error(`frozen item skills delta drift: count=${rows.length} first=${rows[0]?.selfId} last=${rows[rows.length - 1]?.selfId}`);
  }
  return rows;
}
function d3ParseArmorSets() {
  const source = pinnedText("crates/l2-items-core/src/armor_sets.rs") || "";
  const rows = [];
  for (const rawLine of source.split("\n")) {
    const line = rawLine.trim();
    if (!line.startsWith("ArmorSetDef {")) continue;
    const numField = (name) => {
      const p = line.indexOf(name + ": ");
      if (p < 0) return 0;
      const rest = line.slice(p + name.length + 2);
      const m = rest.match(/^-?[0-9]+/);
      return m ? Number(m[0]) : 0;
    };
    const nameP = line.indexOf("name: \"");
    const nameEnd = nameP >= 0 ? line.indexOf("\"", nameP + 7) : -1;
    rows.push({
      name: nameP >= 0 ? line.slice(nameP + 7, nameEnd) : "",
      chest: numField("chest"), legs: numField("legs"), head: numField("head"), gloves: numField("gloves"), feet: numField("feet"),
      skillId: numField("skill_id"), shield: numField("shield"), shieldSkillId: numField("shield_skill_id"),
    });
  }
  return rows;
}
function d3ParseMagicWeaponIds() {
  const source = pinnedText("crates/l2-c4-rules-core/src/lib.rs") || "";
  const marker = "MAGIC_WEAPON_IDS: &[u32] = &[";
  const start = source.indexOf(marker);
  if (start < 0) return [];
  const end = source.indexOf("];", start + marker.length);
  return source.slice(start + marker.length, end).split(",").map((s) => s.trim()).filter((s) => s.length > 0).map((s) => Number(s)).filter((n) => Number.isFinite(n));
}
function d3ParseSummonIds() {
  const entries = parseSkillRuleEntries(pinnedText("crates/l2-skills-core/src/skill_rules_data.rs") || "");
  const ids = [];
  for (const [id, attrs] of entries) {
    if (attrs.includes('StrProp::SkillType, Some("summon")')) ids.push(id);
  }
  return ids.sort((a, b) => a - b);
}
function d3ParseDotIds(attrName) {
  const src = fs.readFileSync(path.join(REPO_ROOT, "crates/l2-skills-core/src/skill_rules_data.rs"), "utf8");
  const entries = parseSkillRuleEntries(src);
  const ids = [];
  for (const [id, attrs] of entries) {
    if (attrs.includes("RuleAttr::" + attrName + "(")) ids.push(id);
  }
  return ids.sort((a, b) => a - b);
}
function d3HealAmount(power, opts = {}) {
  let amount = Number(power) || 0;
  const shotApplies = opts.magicSkill !== false && (opts.skillType === undefined || ["heal", "healHot", "healCleanse"].includes(opts.skillType));
  if (shotApplies) {
    if (opts.blessedSpiritshot) amount *= 1.5;
    else if (opts.spiritshot) amount *= 1.3;
  }
  amount *= d3Finite(opts.gainHpMul, 1);
  return Math.max(0, Math.round(amount));
}
function d3HealPercent(maxHp, pct) { return Math.round(Number(maxHp) * Number(pct) / 100); }
function d3ManaRecharge(power, gainMp, casterLevel, targetLevel) {
  let amount = (Number(power) || 0) + (Number(gainMp) || 0);
  const diff = (Number(targetLevel) || 1) - (Number(casterLevel) || 1);
  if (diff > 5 && amount > 0) amount -= diff * (amount / 20);
  return Math.max(0, amount);
}
function d3CpDamage(currentCp, maxCp, percent) {
  const pct = Math.max(0, Number(percent) || 0);
  return Math.max(0, currentCp - Math.min(currentCp, Math.round(maxCp * pct / 100)));
}
function d3BalanceLife(members) {
  const alive = members.filter((m) => m.alive !== false && m.maxHp > 0);
  if (!alive.length) return { average: 0, members: members.map((m) => ({ id: m.id, hp: m.hp })) };
  const avg = alive.reduce((sum, m) => sum + m.hp / m.maxHp, 0) / alive.length;
  return {
    average: avg,
    members: members.map((m) => ({ id: m.id, hp: m.alive === false ? m.hp : Math.floor(m.maxHp * avg) })),
  };
}
function d3TickSchedule(input) {
  const count = Math.max(0, Number(input.count) || 0);
  const interval = Math.max(1, Number(input.intervalMs) || 1000);
  const elapsed = Math.max(0, Number(input.elapsedMs) || 0);
  const due = elapsed < interval ? 0 : Math.min(count, Math.floor(elapsed / interval));
  let hp = Number(input.hp) || 0;
  let mp = Number(input.mp) || 0;
  const maxHp = Number(input.maxHp) || 0;
  const maxMp = Number(input.maxMp) || 0;
  const amount = Number(input.amount) || 0;
  for (let i = 0; i < due; i += 1) {
    if (input.kind === "hot") hp = Math.min(maxHp, hp + amount);
    else if (input.kind === "manaHot") mp = Math.min(maxMp, mp + amount);
    else if (input.kind === "dot") {
      const taken = input.kills ? Math.max(0, amount) : Math.max(0, Math.min(amount, hp - 1));
      hp -= taken;
    } else if (input.kind === "manaDot") {
      mp = Math.max(0, mp - amount);
    }
  }
  return { ticksFired: due, hp, mp };
}
function d3CleanseSelect(effects, opts = {}) {
  const removed = [];
  const kept = [];
  for (const e of effects) {
    const matchCategory = opts.category && (e.category === opts.category || e.key === opts.category);
    const matchSkill = opts.skillId !== undefined && e.skillId === opts.skillId;
    const underCap = opts.maxLevel === undefined || e.level <= opts.maxLevel;
    // Pre-cutover JS removeByCategory/removeBySkillId and native apply_skill_cleanse
    // have NO dispellable filter: every matching effect is removed.
    if ((matchCategory || matchSkill) && underCap) removed.push(e.key);
    else kept.push(e.key);
  }
  return { removed, kept };
}
function d3BaneRate(level) { return Math.max(40, Math.min(95, 180 / (1 + Number(level)))); }
function d3BaneSelect(effects, family, level, roll) {
  const kept = [];
  const removed = [];
  const rate = d3BaneRate(level);
  for (const e of effects) {
    // JS applyBane lists buffs only (includeBuffs true, includeDebuffs false),
    // skips dispellable === false and removes matching stack families on the roll.
    if (!e.debuff && e.stackFamily === family && e.dispellable !== false && roll * 100 < rate) removed.push(e.key);
    else kept.push(e.key);
  }
  return { removed, kept, rate };
}
function d3CancelRate(level) { return Math.max(25, Math.min(75, 100 - (Math.max(0, Number(level) || 0) * 5))); }
function d3CancelModel(effects, opts = {}) {
  if (opts.landed === false) return { removed: [], kept: effects.map((e) => e.key), attempts: [] };
  const maxToRemove = Number(opts.maxCancelled) || 0;
  const rolls = opts.rolls || [];
  let rollIndex = 0;
  const removed = [];
  const attempts = [];
  for (const e of effects) {
    if (e.debuff) continue; // includeBuffs: true, includeDebuffs: false
    if (e.dispellable === false) continue;
    if (Number(e.magicLevel) === -1) continue;
    if (maxToRemove > 0 && removed.length >= maxToRemove) continue;
    const rate = d3CancelRate(e.level);
    const roll = Number(rolls[rollIndex++]);
    const hit = roll * 100 < rate;
    attempts.push({ key: e.key, level: e.level, rate, roll, hit });
    if (hit) removed.push(e.key);
  }
  return { removed, kept: effects.filter((e) => !removed.includes(e.key)).map((e) => e.key), attempts };
}
function d3NegateType(effect) {
  const category = String(effect.category || effect.key || "").toUpperCase();
  if (category === "SHOCK") return "STUN";
  if (category === "PHYSICAL_MUTE" || category === "MAGIC_MUTE" || category === "SILENCE") return "MUTE";
  if (["STUN", "SLEEP", "ROOT", "PARALYZE", "FEAR", "CONFUSION", "POISON", "BLEED", "WEAKNESS"].includes(category)) return category;
  return effect.type === "buff" ? "BUFF" : "DEBUFF";
}
function d3NegateModel(effects, opts = {}) {
  if (opts.landed === false) return { removed: [], kept: effects.map((e) => e.key), attempts: [] };
  const negateStats = new Set((opts.negateStats || []).map((s) => String(s).toUpperCase()));
  const negatePower = Math.max(0, Number(opts.negatePower) || 0);
  const removed = [];
  for (const e of effects) {
    if (e.dispellable === false) continue;
    const category = String(e.category || e.key || "").toUpperCase();
    const negateType = String(e.negateType || d3NegateType(e)).toUpperCase();
    const typeMatches = negateStats.has(negateType) || negateStats.has(category)
      || (negateStats.has("STUN") && category === "SHOCK")
      || (negateStats.has("MUTE") && (category === "PHYSICAL_MUTE" || category === "MAGIC_MUTE"));
    if (!typeMatches) continue;
    const powerOk = negatePower <= 0 || Number(e.level || 0) <= negatePower;
    if (powerOk) removed.push(e.key);
  }
  return { removed, kept: effects.filter((e) => !removed.includes(e.key)).map((e) => e.key), attempts: [] };
}
function d3ToggleDrain(level, consume, perLevel, intervalMs) {
  const lv = Math.max(1, Number(level) || 1);
  const interval = Math.max(1, Number(intervalMs) || 3000);
  if (perLevel) return ((lv - 1) / 7.5) * Number(consume) * (interval / 1000);
  return Number(consume) || 0;
}
function d3LethalApplication(input) {
  const maxHp = Number(input.maxHp) || 0;
  const hp = Number(input.hp) || 0;
  const cp = d3Finite(input.cp, 0);
  const noProc = { hpAfter: hp, cpAfter: cp, kind: null };
  if (maxHp <= 1 || hp <= 1) return noProc;
  if (input.sourceFormula && input.guarded) return noProc;
  const outcome = d3LethalOutcome(input);
  if (!outcome) return noProc;
  if (outcome.kind === "lethal") return { hpAfter: 1, cpAfter: 1, kind: "lethal" };
  if (outcome.kind === "kill") return { hpAfter: 1, cpAfter: cp, kind: "kill" };
  return { hpAfter: outcome.hp, cpAfter: cp, kind: "half" };
}
function d3HitsArea(sourceTarget) { return ["area", "front_area", "aura"].includes(sourceTarget); }
function d3ResolveSkillTargets(input) {
  const caster = input.caster || {};
  const actors = input.actors || [];
  const kind = input.kind;
  const radius = Number(input.radius) || 0;
  const dist = (a, b) => Math.hypot((a.x || 0) - (b.x || 0), (a.y || 0) - (b.y || 0));
  if (kind === "party" || kind === "ally") {
    return actors.filter((a) => a.alive !== false && (kind === "party" ? a.party === true : (a.ally === true || a.clan === true)) && (radius === 0 || dist(caster, a) <= radius)).map((a) => a.id).sort((a, b) => a - b);
  }
  if (kind === "area" || kind === "aura") {
    return actors.filter((a) => a.alive !== false && a.enemy === true && dist(caster, a) <= radius).map((a) => a.id).sort((a, b) => a - b);
  }
  if (kind === "front_area") {
    const heading = Number(caster.heading) || 0;
    return actors.filter((a) => {
      if (a.alive === false || a.enemy !== true || dist(caster, a) > radius) return false;
      const angle = Math.atan2((a.y || 0) - (caster.y || 0), (a.x || 0) - (caster.x || 0));
      const diff = Math.abs(Math.atan2(Math.sin(angle - heading), Math.cos(angle - heading)));
      return diff <= Math.PI / 3;
    }).map((a) => a.id).sort((a, b) => a - b);
  }
  return [];
}
function d3AggroHate(points, npcLevel) {
  return Math.floor(150 * (Number(points) || 0) / ((Number(npcLevel) || 1) + 7));
}
function d3RecallDestination(input) {
  const s = input.state || {};
  if (s.hasSession === false) return { allowed: false, destination: null, reason: "no_session" };
  if (s.alive === false) return { allowed: false, destination: null, reason: "dead" };
  if (s.privateStore) return { allowed: false, destination: null, reason: "private_store" };
  if (s.olympiad) return { allowed: false, destination: null, reason: "olympiad" };
  if (!["Town", "ClanHall", "Castle"].includes(input.teleportWhereType)) return { allowed: false, destination: null, reason: "teleport_where" };
  if (input.teleportWhereType === "ClanHall") {
    return s.hasClanHall ? { allowed: true, destination: "clan_hall", reason: null } : { allowed: true, destination: "town", reason: "no_clan_hall_fallback" };
  }
  if (input.teleportWhereType === "Castle") {
    return s.hasCastle ? { allowed: true, destination: "castle", reason: null } : { allowed: true, destination: "town", reason: "no_castle_fallback" };
  }
  return { allowed: true, destination: s.karma > 0 ? "pk_point" : "town", reason: null };
}
function buildSkillRestore() {
  const citations = ["l2solo-js-c4-skill-effects", "l2solo-js-formulas", "l2solo-js-active-skills-data", "l2solo-js-skill-rules-data", "l2solo-js-toggle-skills", "l2solo-js-effect-ticker", "l2solo-js-backpack", "l2solo-js-item-skills-data", "l2solo-js-charge-lifecycle", "l2solo-js-hit-rules", "lisvus-formulas-combat"];
  const vectors = [];
  // skill.cast_timeline
  for (const [id, baseHitTime, speed, magic, spiritshot, staticHitTime] of [
    ["cast-static", 4000, 333, true, false, true], ["cast-remote", 4000, 333, true, false, false], ["cast-spiritshot-70", 4000, 333, true, true, false],
    ["cast-physical-no-cut", 4000, 333, false, true, false], ["cast-min500", 500, 500, true, true, false], ["cast-under500", 400, 500, true, true, false],
  ]) {
    vectors.push(vec(
      "skill.cast_timeline", "cast-hit-" + id,
      { baseHitTime, speed, magic, spiritshot, staticHitTime },
      { hitTime: refShotCastHitTime(baseHitTime, speed, magic, spiritshot, staticHitTime) },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [id, baseCoolMs, speed, magic, spiritshot, staticHitTime] of [["cool-3000", 3000, 333, true, false, false], ["cool-3000-spiritshot", 3000, 333, true, true, false], ["cool-3000-physical", 3000, 333, false, true, false], ["cool-1000-speed500", 1000, 500, true, false, false], ["cool-3000-static", 3000, 333, true, true, true], ["cool-zero", 0, 333, true, true, false]]) {
    vectors.push(vec(
      "skill.cast_timeline", "cool-" + id,
      { baseCoolMs, speed, magic, spiritshot, staticHitTime },
      { coolTime: refShotCoolTime(baseCoolMs, speed, magic, spiritshot, staticHitTime) },
      "integer", citations, "reference_formula",
    ));
  }
  for (const [baseMp, mpMul, mpRate] of [[9, 1, 1], [10.5, 1, 1], [10, 1.2, 1], [10, 1, 0.5], [77, 1, 1]]) {
    vectors.push(vec(
      "skill.cast_timeline", "mp-" + baseMp + "-" + mpMul + "-" + mpRate,
      { baseMp, mpMul, mpRate }, { mpCost: Math.floor(baseMp * mpMul * mpRate + 1e-9) },
      "f64+integer", citations, "reference_formula",
    ));
  }
  // skill.heal
  for (const c of refFixtureParity().combat.healAmount) {
    const amount = d3HealAmount(c.power, { spiritshot: c.spiritshot, blessedSpiritshot: c.blessedSpiritshot, skillType: "heal" });
    if (Math.abs(amount - c.expected) > 1e-9 * Math.max(1, Math.abs(c.expected))) throw new Error("heal QA mismatch " + JSON.stringify(c));
    vectors.push(vec(
      "skill.heal", "heal-" + c.power + "-" + (c.spiritshot ? "s" : "n") + "-" + (c.blessedSpiritshot ? "b" : "n"),
      { power: c.power, spiritshot: c.spiritshot, blessedSpiritshot: c.blessedSpiritshot, skillType: "heal" },
      { amount }, "f64+integer", citations, "reference_formula",
    ));
  }
  for (const [id, input] of [
    ["gain-hp-1.2", { power: 100, gainHpMul: 1.2 }], ["gain-hp-cap", { power: 100, gainHpMul: 2 }],
    ["tie-round", { power: 100.5 }], ["zero-power", { power: 0 }], ["negative-power", { power: -10 }],
    ["healpercent-10", { kind: "healPercent", maxHp: 1000, pct: 10 }], ["healpercent-33", { kind: "healPercent", maxHp: 1001, pct: 33 }],
    ["healpercent-round", { kind: "healPercent", maxHp: 100, pct: 2.5 }], ["heal-static-ignores-gain", { kind: "healStatic", power: 100, gainHpMul: 1.5 }],
    ["heal-cleans-before", { kind: "healCleanse", power: 80 }], ["heal-clamp-to-max", { kind: "healClamp", power: 200, hp: 950, maxHp: 1000 }],
    ["heal-overshoot-clamp", { kind: "healClamp", power: 500, hp: 900, maxHp: 1000 }],
  ]) {
    let expected;
    if (input.kind === "healPercent") expected = { amount: d3HealPercent(input.maxHp, input.pct) };
    else if (input.kind === "healStatic") expected = { amount: Math.round(input.power) };
    else if (input.kind === "healClamp") expected = { newHp: Math.min(input.maxHp, input.hp + Math.round(input.power)) };
    else if (input.kind === "healCleanse") expected = { amount: d3HealAmount(input.power, { skillType: "healCleanse" }), cleansed: true };
    else expected = { amount: d3HealAmount(input.power, { gainHpMul: input.gainHpMul, skillType: "heal" }) };
    vectors.push(vec("skill.heal", "heal-" + id, input, expected, "f64+integer", citations, "reference_formula"));
  }
  // skill.mana_restore
  for (const [id, input] of [
    ["base", { power: 100, gainMp: 0, casterLevel: 40, targetLevel: 40 }], ["gain-mp", { power: 100, gainMp: 50, casterLevel: 40, targetLevel: 40 }],
    ["diff-5-no-penalty", { power: 100, gainMp: 0, casterLevel: 40, targetLevel: 45 }], ["diff-6-penalty", { power: 100, gainMp: 0, casterLevel: 40, targetLevel: 46 }],
    ["diff-10-penalty", { power: 100, gainMp: 20, casterLevel: 40, targetLevel: 50 }], ["lower-target", { power: 100, gainMp: 0, casterLevel: 40, targetLevel: 35 }],
    ["zero-power", { power: 0, gainMp: 0, casterLevel: 40, targetLevel: 50 }], ["negative-power", { power: -50, gainMp: 0, casterLevel: 40, targetLevel: 50 }],
  ]) {
    vectors.push(vec(
      "skill.mana_restore", "mana-recharge-" + id,
      input, { amount: d3ManaRecharge(input.power, input.gainMp, input.casterLevel, input.targetLevel) },
      "f64", citations, "reference_formula",
    ));
  }
  for (const [id, maxMp, pct] of [["mana-heal-percent-10", 500, 10], ["mana-heal-percent-33", 1000, 33], ["mana-heal-percent-round", 100, 2.5]]) {
    vectors.push(vec("skill.mana_restore", "mana-heal-" + id, { kind: "manaHealPercent", maxMp, pct }, { amount: d3HealPercent(maxMp, pct) }, "integer", citations, "reference_formula"));
  }
  for (const [id, power, currentMp, maxMp] of [["mana-heal-100", 100, 50, 500], ["mana-heal-cap", 100, 450, 500]]) {
    vectors.push(vec("skill.mana_restore", "mana-heal-" + id, { kind: "manaHeal", power, currentMp, maxMp }, { amount: Math.min(maxMp, currentMp + Math.round(power)) }, "integer", citations, "reference_formula"));
  }
  // skill.cp_and_balance
  for (const [id, power, currentCp, maxCp] of [["cp-heal-50", 50, 20, 100], ["cp-heal-cap", 150, 90, 100]]) {
    vectors.push(vec("skill.cp_and_balance", "cp-heal-" + id, { kind: "combatPointHeal", power, currentCp, maxCp }, { cp: Math.min(maxCp, currentCp + Math.round(power)) }, "integer", citations, "reference_formula"));
  }
  for (const [id, currentCp, maxCp, pct] of [["cp-damage-10", 100, 1000, 10], ["cp-damage-cap", 30, 1000, 10], ["cp-damage-zero", 100, 1000, 0]]) {
    vectors.push(vec("skill.cp_and_balance", "cp-damage-" + id, { kind: "combatPointDamage", currentCp, maxCp, pct }, { cp: d3CpDamage(currentCp, maxCp, pct) }, "integer", citations, "reference_formula"));
  }
  for (const [id, members] of [
    ["balance-two-members", [{ id: 1, hp: 100, maxHp: 200 }, { id: 2, hp: 50, maxHp: 100 }]],
    ["balance-mixed", [{ id: 1, hp: 100, maxHp: 200 }, { id: 2, hp: 10, maxHp: 100 }]],
    ["balance-dead-excluded", [{ id: 1, hp: 200, maxHp: 200 }, { id: 2, hp: 0, maxHp: 100, alive: false }]],
    ["balance-empty", []],
  ]) {
    vectors.push(vec("skill.cp_and_balance", "balance-" + id, { kind: "balanceLife", members }, d3BalanceLife(members), "f64+integer", citations, "reference_formula"));
  }
  // skill.hot_mana_hot: load pinned b7df731ac skill_rules_data.rs (never live
  // crates/) and apply the explicit frozen C4 tick-alignment delta table.
  const skillRulesPinned = pinnedText("crates/l2-skills-core/src/skill_rules_data.rs");
  if (!skillRulesPinned) throw new Error("pinned b7df731ac crates/l2-skills-core/src/skill_rules_data.rs unavailable");
  const ruleAttrs = parseSkillRuleEntries(skillRulesPinned);
  const C4_HOT_TICK_OVERRIDES = new Map([
    [2031, { count: 5, intervalMs: 3000, amount: 8, amountByLevel: [0] }],
    [2032, { count: 5, intervalMs: 3000, amount: 24, amountByLevel: [0] }],
    [2037, { count: 5, intervalMs: 3000, amount: 50, amountByLevel: [0] }],
  ]);
  const C4_HOT_TICK_ADDITIONS = new Map([
    [4787, { count: 15, intervalMs: 1000, amount: null, amountByLevel: [50, 86, 136, 200, 282, 352, 388, 405, 413, 417, 416, 414] }],
  ]);
  // Skill 2003 is Small Gourd Seed (summon npc 12774) in canonical C4; b7df731ac
  // misclassified it as a ManaHot potion effect.
  const C4_RECLASSIFIED_MANAHOT_IDS = new Set([2003]);
  const resolveFrozenHotTick = (skillId) => {
    if (C4_HOT_TICK_OVERRIDES.has(skillId)) {
      const baseAttrs = ruleAttrs.get(skillId);
      if (!baseAttrs || !d3ParseTickDef(baseAttrs, "Hot")) {
        throw new Error("expected HoT baseline missing from pinned b7df731ac snapshot for skill " + skillId);
      }
      const o = C4_HOT_TICK_OVERRIDES.get(skillId);
      return { count: o.count, intervalMs: o.intervalMs, amount: o.amount, amountByLevel: [...o.amountByLevel] };
    }
    if (C4_HOT_TICK_ADDITIONS.has(skillId)) {
      if (ruleAttrs.has(skillId) && d3ParseTickDef(ruleAttrs.get(skillId), "Hot")) {
        throw new Error("frozen HoT addition already present in pinned b7df731ac snapshot for skill " + skillId);
      }
      const o = C4_HOT_TICK_ADDITIONS.get(skillId);
      return { count: o.count, intervalMs: o.intervalMs, amount: o.amount, amountByLevel: [...o.amountByLevel] };
    }
    const attrs = ruleAttrs.get(skillId);
    if (!attrs) throw new Error("missing expected HoT rule entry in pinned b7df731ac snapshot for skill " + skillId);
    const tick = d3ParseTickDef(attrs, "Hot");
    if (!tick) throw new Error("missing expected HoT tick definition for skill " + skillId);
    return tick;
  };
  const hotSkillIds = [1229, 1256, 2001, 2002, 2031, 2032, 2037, 4097, 4210, 4784, 4785, 4786, 4787, 4788];
  for (const skillId of hotSkillIds) {
    const tick = resolveFrozenHotTick(skillId);
    const level = 1;
    const amountAtLevel = tick.amount !== null ? tick.amount : (tick.amountByLevel[level - 1] ?? 0);
    vectors.push(vec(
      "skill.hot_mana_hot", "hot-tick-" + skillId,
      { skillId, kind: "HOT", level },
      { count: tick.count, intervalMs: tick.intervalMs, amount: tick.amount, amountByLevel: tick.amountByLevel, amountAtLevel },
      "integer+f64", citations, "data_scan",
    ));
  }
  for (const skillId of [2003]) {
    const attrs = ruleAttrs.get(skillId);
    const tick = attrs ? d3ParseTickDef(attrs, "ManaHot") : null;
    if (!attrs || !tick) throw new Error("missing expected ManaHot baseline entry in pinned b7df731ac snapshot for skill " + skillId);
    if (C4_RECLASSIFIED_MANAHOT_IDS.has(skillId)) continue;
    const level = 1;
    const amountAtLevel = tick.amount !== null ? tick.amount : (tick.amountByLevel[level - 1] ?? 0);
    vectors.push(vec(
      "skill.hot_mana_hot", "manahot-tick-" + skillId,
      { skillId, kind: "MANA_HOT", level },
      { count: tick.count, intervalMs: tick.intervalMs, amount: tick.amount, amountByLevel: tick.amountByLevel, amountAtLevel },
      "integer+f64", citations, "data_scan",
    ));
  }
  for (const [id, input] of [
    ["hot-schedule", { kind: "hot", count: 7, intervalMs: 2000, elapsedMs: 14000, amount: 16, hp: 50, maxHp: 100, mp: 0, maxMp: 100 }],
    ["hot-partial", { kind: "hot", count: 7, intervalMs: 2000, elapsedMs: 2500, amount: 16, hp: 50, maxHp: 100, mp: 0, maxMp: 100 }],
    ["manahot-schedule", { kind: "manaHot", count: 4, intervalMs: 5000, elapsedMs: 20000, amount: 15, hp: 100, maxHp: 100, mp: 10, maxMp: 100 }],
    ["hot-cap", { kind: "hot", count: 10, intervalMs: 1000, elapsedMs: 10000, amount: 20, hp: 90, maxHp: 100, mp: 0, maxMp: 100 }],
    ["hot-stalled-once-per-tick", { kind: "hot", count: 3, intervalMs: 1000, elapsedMs: 100000, amount: 10, hp: 10, maxHp: 100, mp: 0, maxMp: 100 }],
  ]) {
    vectors.push(vec("skill.hot_mana_hot", "tick-schedule-" + id, input, d3TickSchedule(input), "integer+f64", citations, "reference_formula"));
  }
  // skill.item_skill_use
  const itemSkills = d3ParseItemSkills();
  for (const selfId of [729, 736, 737, 1060, 1061, 1538, 1539, 1540, 5587, 5707]) {
    const row = itemSkills.find((r) => r.selfId === selfId);
    if (!row) continue;
    vectors.push(vec(
      "skill.item_skill_use", "item-skill-" + selfId,
      { selfId }, row, "integer+boolean", citations, "data_scan",
    ));
  }
  if (itemSkills.some((r) => C4_REMOVED_LEGACY_ITEM_SKILL_IDS.has(r.selfId))) {
    throw new Error("legacy unlinked item skills reintroduced in frozen item_skills view");
  }
  vectors.push(vec(
    "skill.item_skill_use", "item-skill-audit-totals",
    { audit: "item-skills" }, { totalEntries: itemSkills.length, sampleFirst: itemSkills[0] || null, sampleLast: itemSkills[itemSkills.length - 1] || null },
    "integer+data", citations, "data_scan",
  ));
  for (const [id, input] of [
    ["potion-hot-2031", { itemId: 1060, skillId: 2031, hotTicks: 5 }], ["potion-fail-no-consume", { itemId: 1060, success: false, owned: 1 }],
    ["potion-success-consume-one", { itemId: 1060, success: true, owned: 1 }],
  ]) {
    if (input.hotTicks) {
      const tick = resolveFrozenHotTick(2031);
      const healTotal = (tick.amount !== null ? tick.amount : (tick.amountByLevel[0] || 0)) * tick.count;
      vectors.push(vec(
        "skill.item_skill_use", "item-use-" + id,
        input, { consumed: 1, hotTickCount: tick ? tick.count : 0, intervalMs: tick ? tick.intervalMs : 0, healTotal },
        "integer+f64", citations, "data_scan",
      ));
    } else {
      const consumed = input.success ? 1 : 0;
      vectors.push(vec("skill.item_skill_use", "item-use-" + id, input, { consumed, remaining: input.owned - consumed }, "integer+boolean", citations, "reference_formula"));
    }
  }
  // skill.cleanse_cancel_bane
  const effectsForCleanse = [
    { key: "stun", category: "stun", skillId: 100, level: 1, dispellable: true },
    { key: "poison", category: "poison", skillId: 101, level: 2, dispellable: true },
    { key: "passive_buff", category: "buff", skillId: 102, level: 5, dispellable: false },
    { key: "bleed", category: "bleed", skillId: 103, level: 3, dispellable: true },
  ];
  for (const [id, opts] of [
    ["cleanse-category", { category: "stun" }], ["cleanse-skill-id", { skillId: 101 }], ["cleanse-max-level", { category: "poison", maxLevel: 1 }],
    ["cleanse-removes-non-dispellable", { category: "buff" }], ["cleanse-skill-id-non-dispellable", { skillId: 102 }],
    ["cleanse-max-level-inclusive", { category: "bleed", maxLevel: 3 }],
  ]) {
    const vector = vec("skill.cleanse_cancel_bane", id, { effects: effectsForCleanse, options: opts }, d3CleanseSelect(effectsForCleanse, opts), "boolean+integer", citations, "reference_formula");
    if (id.includes("non-dispellable")) vector.notes = "Pre-cutover JS removeByCategory/removeBySkillId and native apply_skill_cleanse have no dispellable filter; the non-dispellable matching effect is removed.";
    vectors.push(vector);
  }
  const effectsForBane = [
    { key: "shield", stackFamily: "shield", dispellable: true, debuff: false },
    { key: "mental", stackFamily: "mental", dispellable: true, debuff: false },
    { key: "debuff", stackFamily: "shield", dispellable: true, debuff: true },
    { key: "nondisp_shield", stackFamily: "shield", dispellable: false, debuff: false },
  ];
  for (const [id, level, roll] of [["bane-level-0", 0, 0.1], ["bane-level-1", 1, 0.5], ["bane-level-2", 2, 0.6], ["bane-level-5", 5, 0.9], ["bane-level-10", 10, 0.45], ["bane-roll-fail", 0, 0.99]]) {
    vectors.push(vec("skill.cleanse_cancel_bane", id, { effects: effectsForBane, family: "shield", level, roll }, d3BaneSelect(effectsForBane, "shield", level, roll), "f64+integer", citations, "reference_formula"));
  }
  // JS applyCancel (skillType cancel without negateStats): buffs only, per-effect rate clamp(150/(1+level),25,75), maxCancelled optional limit; no magicLevel/negatePower gate.
  const effectsForCancel = [
    { key: "buff1", category: "buff", type: "buff", level: 1, magicLevel: 60, dispellable: true, debuff: false, id: 1 },
    { key: "buff2", category: "buff", type: "buff", level: 2, magicLevel: 40, dispellable: true, debuff: false, id: 2 },
    { key: "buff3", category: "buff", type: "buff", level: 6, magicLevel: 20, dispellable: true, debuff: false, id: 3 },
    { key: "passive", category: "buff", type: "buff", level: 1, magicLevel: 10, dispellable: false, debuff: false, id: 4 },
    { key: "debuff1", category: "stun", type: "debuff", level: 1, magicLevel: 30, dispellable: true, debuff: true, id: 5 },
  ];
  for (const [id, opts] of [
    ["cancel-buff-rate-rolls", { maxCancelled: 0, rolls: [0.1, 0.6, 0.3, 0.0, 0.0] }],
    ["cancel-maxcancelled-1", { maxCancelled: 1, rolls: [0.1, 0.1, 0.1] }],
    ["cancel-maxcancelled-2-roll-fail", { maxCancelled: 2, rolls: [0.9, 0.1, 0.1] }],
    ["cancel-skip-nondispellable-and-debuff", { maxCancelled: 0, rolls: [0.99, 0.99, 0.99, 0.99, 0.0] }],
    ["cancel-zero-maxcancelled-unlimited", { maxCancelled: 0, rolls: [0.0, 0.0, 0.0] }],
    ["cancel-magiclevel-ignored", { maxCancelled: 1, rolls: [0.0], negatePower: 1 }],
    ["cancel-land-fail", { maxCancelled: 0, landed: false }],
  ]) {
    const vector = vec("skill.cleanse_cancel_bane", id, { effects: effectsForCancel, options: opts }, d3CancelModel(effectsForCancel, opts), "boolean+integer", citations, "reference_formula");
    vector.notes = "Pre-cutover JS applyCancel (skillType cancel without negateStats): list includeBuffs=true/includeDebuffs=false, skip dispellable=false, per-effect rate clamp(150/(1+level),25,75) with rng*100<rate, maxCancelled when >0, no magicLevel/negatePower gate.";
    vectors.push(vector);
  }
  // JS applyNegate (skillType cancel with negateStats, e.g. 342/4094): type matching + negatePower gate, no maxCancelled, no RNG.
  const effectsForNegate = [
    { key: "pAtkUp", category: "PATK", type: "buff", level: 5, magicLevel: 60, dispellable: true },
    { key: "shock", category: "SHOCK", type: "debuff", level: 2, magicLevel: 30, dispellable: true },
    { key: "physical_mute", category: "PHYSICAL_MUTE", type: "debuff", level: 3, magicLevel: 40, dispellable: true },
    { key: "magic_mute", category: "MAGIC_MUTE", type: "debuff", level: 4, magicLevel: 50, dispellable: true },
    { key: "high_magic_buff", category: "BUFF", type: "buff", level: 4, magicLevel: 90, dispellable: true },
    { key: "high_slot_buff", category: "BUFF", type: "buff", level: 8, magicLevel: 50, dispellable: true },
    { key: "passive_buff", category: "BUFF", type: "buff", level: 1, magicLevel: 0, dispellable: false },
    { key: "no_ml_buff", category: "BUFF", type: "buff", level: 1, dispellable: true },
  ];
  for (const [id, opts] of [
    ["negate-stun-shock", { negateStats: ["STUN"], negatePower: 0 }],
    ["negate-mute-both", { negateStats: ["MUTE"], negatePower: 0 }],
    ["negate-buff-power-0-all", { negateStats: ["BUFF"], negatePower: 0 }],
    ["negate-buff-power-6", { negateStats: ["BUFF"], negatePower: 6 }],
    ["negate-buff-power-9", { negateStats: ["BUFF"], negatePower: 9 }],
    ["negate-combined-types", { negateStats: ["BUFF", "STUN", "MUTE"], negatePower: 9 }],
    ["negate-maxcancelled-ignored", { negateStats: ["BUFF"], negatePower: 9, maxCancelled: 1 }],
    ["negate-land-fail", { negateStats: ["BUFF"], negatePower: 0, landed: false }],
  ]) {
    const vector = vec("skill.cleanse_cancel_bane", id, { effects: effectsForNegate, options: opts }, d3NegateModel(effectsForNegate, opts), "boolean+integer", citations, "reference_formula");
    vector.notes = "Canonical C4 applyNegate (skillType cancel with negateStats, e.g. 342/4094): iterates all effects, skips dispellable=false, matches negate types/categories (STUN<->SHOCK, MUTE<->PHYSICAL_MUTE/MAGIC_MUTE), slot-level power gate negatePower<=0 || level<=negatePower, ignores maxCancelled and uses no RNG.";
    vectors.push(vector);
  }
  // skill.lethal_strike (hot application outcomes)
  for (const [id, input] of [
    ["lethal-sourceformula", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1000, hp: 500, cp: 200, roll: 0.01 }],
    ["lethal-sourceformula-miss", { sourceFormula: true, attackerLevel: 10, targetLevel: 10, magicLevel: 0, maxHp: 1000, hp: 500, cp: 200, roll: 0.99 }],
    ["lethal-guarded", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1000, hp: 500, cp: 200, roll: 0.01, guarded: true }],
    ["lethal-hp1", { sourceFormula: true, attackerLevel: 40, targetLevel: 48, magicLevel: 60, maxHp: 1000, hp: 1, cp: 200, roll: 0.01 }],
    ["lethal-killchance", { attackerLevel: 40, targetLevel: 40, magicLevel: 0, maxHp: 1000, hp: 500, cp: 200, killChance: 50, halfKillChance: 0, roll: 0.4 }],
    ["lethal-half-odd", { attackerLevel: 40, targetLevel: 40, magicLevel: 0, maxHp: 1001, hp: 500, cp: 200, killChance: 0, halfKillChance: 60, roll: 0.5 }],
    ["lethal-half-even", { attackerLevel: 40, targetLevel: 40, magicLevel: 0, maxHp: 1000, hp: 500, cp: 200, killChance: 0, halfKillChance: 60, roll: 0.5 }],
  ]) {
    vectors.push(vec("skill.lethal_strike", "lethal-app-" + id, input, d3LethalApplication(input), "f64+integer", citations, "reference_formula"));
  }
  // skill.toggle_lifecycle
  const switchData = readRepoJson("data/Skills/Switch/switch.json");
  const toggleIds = Array.isArray(switchData) ? switchData.map((r) => Number(r.selfId ?? r.id)).filter(Number.isFinite).sort((a, b) => a - b) : [];
  vectors.push(vec(
    "skill.toggle_lifecycle", "toggle-data-audit",
    { audit: "data/Skills/Switch/switch.json" }, { toggleCount: toggleIds.length, toggleIds },
    "integer+data", citations, "data_scan",
  ));
  for (const [id, level, consume, perLevel, intervalMs] of [
    ["drain-level-1", 1, 2, true, 3000], ["drain-level-8", 8, 2, true, 3000], ["drain-level-15", 15, 2, true, 3000],
    ["drain-level-40", 40, 2, true, 3000], ["drain-level-78", 78, 2, true, 3000], ["drain-flat", 20, 5, false, 3000],
    ["drain-interval-1500", 20, 2, true, 1500],
  ]) {
    vectors.push(vec("skill.toggle_lifecycle", "toggle-" + id, { level, consume, perLevel, intervalMs }, { mpDrain: d3ToggleDrain(level, consume, perLevel, intervalMs) }, "f64", citations, "reference_formula"));
  }
  for (const [id, input] of [
    ["stop-seated", { requiresSeated: true, seated: false, hp: 100, maxHp: 100, mp: 100, mpDrain: 2, hpDrain: 0, stopAtFullHp: false }],
    ["stop-full-hp", { requiresSeated: false, seated: false, hp: 100, maxHp: 100, mp: 100, mpDrain: 2, hpDrain: 0, stopAtFullHp: true }],
    ["stop-mp-insufficient", { requiresSeated: false, seated: false, hp: 100, maxHp: 100, mp: 1, mpDrain: 2, hpDrain: 0, stopAtFullHp: false }],
    ["stop-hp-floor", { requiresSeated: false, seated: false, hp: 2, maxHp: 100, mp: 100, mpDrain: 2, hpDrain: 1, stopAtFullHp: false }],
    ["continue", { requiresSeated: false, seated: false, hp: 50, maxHp: 100, mp: 100, mpDrain: 2, hpDrain: 1, stopAtFullHp: false }],
  ]) {
    const stop = (input.requiresSeated && !input.seated) || (input.stopAtFullHp && input.hp >= input.maxHp) || input.mp < input.mpDrain || (input.hp - input.hpDrain) <= 1;
    vectors.push(vec("skill.toggle_lifecycle", "toggle-" + id, input, { stop }, "boolean", citations, "reference_formula"));
  }
  addFile("skill-restore.json", makeFile(
    ["skill.cast_timeline", "skill.heal", "skill.mana_restore", "skill.cp_and_balance", "skill.hot_mana_hot", "skill.item_skill_use", "skill.cleanse_cancel_bane", "skill.lethal_strike", "skill.toggle_lifecycle"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_formula", "data_scan"], citationIds: [] },
    vectors,
  ));
}
function buildSkillTargetsSummon() {
  const citations = ["l2solo-js-attack", "l2solo-js-c4-skill-rules", "l2solo-js-c4-skill-effects", "l2solo-js-npc-skills", "l2solo-js-summon-control", "l2solo-js-cubic-control", "l2solo-js-pet-runtime", "l2solo-js-active-skills-data", "l2solo-js-skill-rules-data"];
  const vectors = [];
  // skill.area_and_party_targets
  for (const st of ["area", "front_area", "aura", "self", "party", "ally", "corpse_ally", "target", "enemy"]) {
    vectors.push(vec("skill.area_and_party_targets", "hits-area-" + st, { sourceTarget: st }, { hitsArea: d3HitsArea(st) }, "boolean", citations, "reference_formula"));
  }
  const partyActors = [
    { id: 1, x: 0, y: 0, party: true, alive: true }, { id: 2, x: 100, y: 0, party: true, alive: true },
    { id: 3, x: 900, y: 0, party: true, alive: true }, { id: 4, x: 0, y: 0, party: true, alive: false },
    { id: 10, x: 50, y: 0, enemy: true, alive: true }, { id: 11, x: 500, y: 0, enemy: true, alive: true },
  ];
  for (const [id, input] of [
    ["area-radius-100", { kind: "area", radius: 100, caster: { x: 0, y: 0 }, actors: partyActors }],
    ["area-radius-600", { kind: "area", radius: 600, caster: { x: 0, y: 0 }, actors: partyActors }],
    ["party-radius-200", { kind: "party", radius: 200, caster: { x: 0, y: 0 }, actors: partyActors }],
    ["party-radius-0", { kind: "party", radius: 0, caster: { x: 0, y: 0 }, actors: partyActors }],
    ["front-area-100", { kind: "front_area", radius: 100, caster: { x: 0, y: 0, heading: 0 }, actors: partyActors }],
    ["front-area-behind-caster", { kind: "front_area", radius: 100, caster: { x: 0, y: 0, heading: Math.PI }, actors: partyActors }],
  ]) {
    vectors.push(vec("skill.area_and_party_targets", "targets-" + id, input, { targets: d3ResolveSkillTargets(input) }, "integer", citations, "reference_formula"));
  }
  // skill.aggro_effects
  for (const [points, npcLevel] of [[10, 1], [100, 20], [150, 43], [500, 78], [0, 20]]) {
    vectors.push(vec("skill.aggro_effects", "aggro-hate-" + points + "-" + npcLevel, { points, npcLevel }, { hate: d3AggroHate(points, npcLevel) }, "integer", citations, "reference_formula"));
  }
  for (const [id, target, sourceTarget, skillType] of [
    ["enemy-effect", "enemy", "target", "effect"], ["enemy-aggro-remove", "enemy", "target", "aggroRemove"],
    ["enemy-aggro-reduce", "enemy", "target", "aggroReduce"], ["enemy-aggro-reduce-char", "enemy", "target", "aggroReduceChar"],
    ["enemy-blow", "enemy", "target", "blow"], ["self-effect", "self", "self", "effect"], ["party-ally", "ally", "party", "effect"],
  ]) {
    const provokes = target === "enemy" && !["aggroRemove", "aggroReduce", "aggroReduceChar", "blow"].includes(skillType);
    vectors.push(vec("skill.aggro_effects", "provokes-" + id, { target, sourceTarget, skillType }, { provokesNpc: provokes }, "boolean", citations, "reference_formula"));
  }
  for (const [id, current, reduce] of [["reduce-50", 120, 50], ["reduce-to-zero", 40, 100], ["reduce-zero-removes-all", 40, 0]]) {
    const after = reduce === 0 ? 0 : Math.max(0, current - reduce);
    vectors.push(vec("skill.aggro_effects", "aggro-reduce-" + id, { current, reduce }, { aggroAfter: after }, "integer", citations, "reference_formula"));
  }
  // skill.recall_escape
  for (const [id, teleportWhereType, state] of [
    ["town", "Town", { hasSession: true, alive: true, karma: 0 }], ["town-karma-pk-point", "Town", { hasSession: true, alive: true, karma: 100 }],
    ["clan-hall", "ClanHall", { hasSession: true, alive: true, hasClanHall: true }], ["clan-hall-fallback", "ClanHall", { hasSession: true, alive: true, hasClanHall: false }],
    ["castle", "Castle", { hasSession: true, alive: true, hasCastle: true }], ["castle-fallback", "Castle", { hasSession: true, alive: true, hasCastle: false }],
    ["dead", "Town", { hasSession: true, alive: false }], ["private-store", "Town", { hasSession: true, alive: true, privateStore: true }],
    ["olympiad", "Town", { hasSession: true, alive: true, olympiad: true }], ["no-session", "Town", { hasSession: false }],
    ["invalid-where", "Dungeon", { hasSession: true, alive: true }],
  ]) {
    vectors.push(vec("skill.recall_escape", "recall-" + id, { teleportWhereType, state }, d3RecallDestination({ teleportWhereType, state }), "boolean+integer", citations, "reference_formula"));
  }
  for (const selfId of [2013, 2036, 2040, 2041, 2099, 2177, 2178, 2213, 2214]) {
    const row = d3ParseItemSkills().find((r) => r.selfId === selfId);
    if (row) vectors.push(vec("skill.recall_escape", "escape-scroll-" + selfId, { selfId }, { skillId: row.skillId, teleport: row.teleport, consume: row.consume }, "integer+boolean", citations, "data_scan"));
  }
  // skill.npc_skill_execution: NPC skill data audit + NPC caster land example.
  const npcSkillDir = path.join(REPO_ROOT, "data/Npcs/Skills");
  const npcSkillFiles = fs.readdirSync(npcSkillDir).filter((n) => n.endsWith(".json")).sort();
  let npcBindings = 0;
  const npcBindingIds = new Set();
  let npcSkillDefs = 0;
  const npcSkillDefIds = [];
  for (const name of npcSkillFiles) {
    let parsed;
    try { parsed = readRepoJson("data/Npcs/Skills/" + name); } catch { continue; }
    if (name === "active.json") {
      if (Array.isArray(parsed)) {
        npcSkillDefs = parsed.length;
        for (const row of parsed) npcSkillDefIds.push(Number(row.selfId ?? row.id));
      }
      continue;
    }
    if (!Array.isArray(parsed)) continue;
    for (const row of parsed) {
      if (row && row.npcId !== undefined && row.skillId !== undefined) {
        npcBindings += 1;
        npcBindingIds.add(Number(row.npcId));
      }
    }
  }
  npcSkillDefIds.sort((a, b) => a - b);
  vectors.push(vec(
    "skill.npc_skill_execution", "npc-skill-data-audit",
    { audit: "data/Npcs/Skills" },
    { fileCount: npcSkillFiles.length, bindingCount: npcBindings, uniqueNpcIds: npcBindingIds.size, skillDefCount: npcSkillDefs, skillDefIds: npcSkillDefIds },
    "integer+data", citations, "data_scan",
  ));
  const npcLandInput = { baseChance: 80, magic: true, mAtk: 180, mDef: 120, attackerLevel: 40, targetLevel: 43, magicLevel: 40, effect: "poison", trait: "poison", targetBaseStat: 43 };
  vectors.push(vec("skill.npc_skill_execution", "npc-caster-land-example", npcLandInput, { chance: d3EffectLand(npcLandInput) }, "f64", citations, "reference_formula"));
  // summon.servitor_lifecycle
  const summonIds = d3ParseSummonIds();
  vectors.push(vec(
    "summon.servitor_lifecycle", "summon-skill-data-audit",
    { audit: "skill_rules_data summon entries" }, { summonCount: summonIds.length, summonSkillIds: summonIds },
    "integer+data", citations, "data_scan",
  ));
  for (const skillId of [1111, 1129, 1276, 1277, 1278, 1334]) {
    const row = ACTIVE_SKILLS.find((r) => Number(r.selfId ?? r.id) === skillId);
    if (!row) continue;
    const lv = (row.levels || [])[0] || {};
    vectors.push(vec(
      "summon.servitor_lifecycle", "summon-item-cost-" + skillId,
      { skillId }, { name: row.template?.name || "", levelCount: (row.levels || []).length, firstLevel: { mp: lv.mp || 0, itemId: lv.itemId || 0, itemCount: lv.itemCount || 0, power: lv.power || 0 } },
      "integer+data", citations, "data_scan",
    ));
  }
  vectors.push(vec(
    "summon.servitor_lifecycle", "summon-action-map",
    { actions: ["follow", "stop", "unsummon", "move-to-pawn", "summon-skill"], unknownAction: 9999 },
    { follow: [0x0f, 0x15], stop: [0x11, 0x17], unsummon: [0x34], moveToPawn: [0x35, 0x36], servitorSkillActions: [0x2d, 0x2e, 1005, 1016, 1017], unknownActionPackets: 0 },
    "integer", citations, "reference_data_comparison",
  ));
  // summon.pet_cubic
  for (const masteryLevel of [0, 1, 2, 3, 5]) {
    vectors.push(vec("summon.pet_cubic", "cubic-slots-" + masteryLevel, { mastery143Level: masteryLevel }, { slots: Math.max(1, masteryLevel + 1) }, "integer", citations, "reference_formula"));
  }
  const cubicTable = {
    1: [{ id: 4049, name: "Cubic Drain", powers: [26, 31, 36, 41, 45, 48, 51, 54] }],
    2: [{ id: 4050, name: "Cubic Drain", powers: [29, 33, 39, 43, 46, 50, 53] }],
    3: [{ id: 4051, name: "Cubic Heal", powers: [201, 241, 281, 314, 339, 361, 382] }],
    4: [{ id: 4052, name: "Poison", buff: 30000, powers: [70, 70, 70, 70, 70, 70] }],
    5: [{ id: 4053, name: "Decrease P. Atk.", buff: 120000, powers: Array(8).fill(80) }, { id: 4054, name: "Decrease P. Def.", buff: 120000, powers: Array(8).fill(80) }, { id: 4055, name: "Decrease Atk. Spd.", buff: 120000, powers: Array(8).fill(80) }],
    6: [{ id: 4164, name: "Paralysis", buff: 120000, powers: Array(9).fill(15) }],
    7: [{ id: 4165, name: "Icy Air", buff: 15000, powers: [77, 77, 77, 94, 94, 108, 108, 118, 118] }],
    8: [{ id: 4166, name: "Shock", buff: 9000, powers: Array(9).fill(80) }],
  };
  vectors.push(vec(
    "summon.pet_cubic", "cubic-skill-table-audit",
    { audit: "CubicControl.CubicSkills" }, { table: cubicTable, cubicSkillIds: Object.values(cubicTable).flat().map((r) => r.id).sort((a, b) => a - b) },
    "integer+data", citations, "reference_data_comparison",
  ));
  const petStats = readRepoJson("data/Pets/c4-stats.json");
  vectors.push(vec(
    "summon.pet_cubic", "pet-stats-data-audit",
    { audit: "data/Pets/c4-stats.json" }, { rowCount: (petStats.rows || []).length, firstRow: (petStats.rows || [])[0] || null },
    "integer+data", citations, "data_scan",
  ));
  for (const selfId of [2046, 2048, 2063, 2101, 2102, 2180, 2188, 2189]) {
    const row = d3ParseItemSkills().find((r) => r.selfId === selfId);
    vectors.push(vec("summon.pet_cubic", "pet-item-" + selfId, { selfId }, { mapping: row || null }, "integer+data", citations, "data_scan"));
  }
  addFile("skill-targets-summon.json", makeFile(
    ["skill.area_and_party_targets", "skill.aggro_effects", "skill.recall_escape", "skill.npc_skill_execution", "summon.servitor_lifecycle", "summon.pet_cubic"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison", "data_scan"], citationIds: [] },
    vectors,
  ));
}

// ---------------------------------------------------------------------------
// effects, regen, weight-penalty, sa-sets-enchant.
// ---------------------------------------------------------------------------
function d3StackDisplace(existing, incoming) {
  const incFamily = incoming.family || null;
  const incOrder = incoming.order !== undefined && incoming.order !== null ? Number(incoming.order) : Number(incoming.level || 0);
  let blocked = false;
  let removedIndices = [];
  if (incFamily) {
    const same = existing.map((e, i) => [e, i]).filter(([e]) => (e.family || null) === incFamily);
    const orderOf = (e) => (e.order !== undefined && e.order !== null ? Number(e.order) : Number(e.level || 0));
    if (same.some(([e]) => orderOf(e) > incOrder)) blocked = true;
    if (!blocked) removedIndices = same.map(([, i]) => i);
  } else {
    // Equal-level debuffs refresh in the unified C4 pool; strictly higher blocks.
    const idx = existing.findIndex((e) => e.key === incoming.key);
    if (idx >= 0) {
      const existingLevel = Number(existing[idx].level || 0);
      const incLevel = Number(incoming.level || 0);
      if (existingLevel > incLevel) blocked = true;
      else removedIndices = [idx];
    }
  }
  return {
    blocked,
    removedKeys: blocked ? [] : removedIndices.map((i) => existing[i].key),
    keptKeys: blocked ? existing.map((e) => e.key) : existing.filter((_, i) => !removedIndices.includes(i)).map((e) => e.key),
  };
}
function d3SlotLimit(effects) {
  const debuffs = effects.filter((e) => e.debuff).length;
  const counted = effects.filter((e) => !e.debuff && !e.itemPassive && !e.toggle && !["hp_recover", "life_force_orc"].includes(e.family || ""));
  const allowed = Math.max(0, 20 - debuffs);
  const excess = Math.max(0, counted.length - allowed);
  const sorted = counted.slice().sort((a, b) => a.sequence - b.sequence);
  const evicted = sorted.slice(0, excess).map((e) => e.key);
  return { allowed, evictedKeys: evicted, remainingCount: effects.length - evicted.length };
}
function d3PeriodicOf(e) {
  if (!e || !e.periodic) return null;
  return {
    periodicKind: e.periodic.periodicKind,
    intervalMs: e.periodic.intervalMs,
    remainingMs: e.periodic.remainingMs,
    phaseMs: e.periodic.phaseMs ?? null,
    nextTickAt: e.periodic.nextTickAt ?? null,
    remainingTicks: e.periodic.remainingTicks ?? null,
  };
}
// Final persist-all policy: serialize/restore buffs, debuffs, toggles (active state
// and MP-drain continuation) and periodic DoT/HoT/mana tick state with exact
// remaining expiry/phase; expired state at the boundary is excluded.
function d3PersistEffects(effects, nowMs) {
  return effects
    .filter((e) => e.expiresAt === undefined || e.expiresAt === null || e.expiresAt > nowMs)
    .map((e) => ({
      key: e.key, id: e.id, level: e.level, type: e.type, name: e.name, category: e.category,
      stackFamily: e.stackFamily ?? null, stackOrder: e.stackOrder, dispellable: e.dispellable !== false,
      toggle: !!e.toggle,
      toggleActive: e.toggle ? e.toggleActive !== false : false,
      toggleMpDrain: e.toggle && e.toggleMpDrain ? { amount: e.toggleMpDrain.amount, intervalMs: e.toggleMpDrain.intervalMs, nextTickAt: e.toggleMpDrain.nextTickAt ?? null, remainingTicks: e.toggleMpDrain.remainingTicks ?? null } : null,
      stats: e.stats || {}, conditionalStats: e.conditionalStats || [],
      expiresAt: e.expiresAt ?? null,
      periodic: d3PeriodicOf(e),
      sequence: e.sequence,
    }));
}
function d3RestoreEffects(serialized, nowMs) {
  const filtered = (serialized || []).filter((e) => e.expiresAt === null || e.expiresAt === undefined || e.expiresAt > nowMs);
  const order = filtered.slice().sort((a, b) => (a.sequence ?? 0) - (b.sequence ?? 0));
  let active = [];
  for (const e of order) {
    const item = { ...e, family: e.family ?? e.stackFamily ?? null, order: e.order ?? e.stackOrder ?? undefined, debuff: e.debuff !== undefined ? e.debuff : (e.type === 'debuff' || e.type_ === 'debuff') };
    const res = d3StackDisplace(active, item);
    active = res.blocked ? active : active.filter((x) => !res.removedKeys.includes(x.key)).concat([item]);
  }
  return active.sort((a, b) => (a.sequence ?? 0) - (b.sequence ?? 0));
}
function d3DotTick(hp, damage, kills) {
  const dealt = Math.max(0, Number(damage) || 0);
  return kills ? dealt : Math.max(0, Math.min(dealt, (Number(hp) || 0) - 1));
}
const D3_ABNORMAL_MASKS = { bleed: 0x1, poison: 0x2, stun: 0x40, sleep: 0x80, silence: 0x100, root: 0x200, paralyze: 0x400, petrification: 0x800 };
function d3AbnormalMask(key) { return D3_ABNORMAL_MASKS[key] || 0; }
function d3Impairments(effects) {
  const imp = { disabled: false, afraid: false, confused: false, rooted: false, silenced: false, physicalMuted: false, magicMuted: false };
  for (const e of effects || []) {
    if (e.debuff === false) continue;
    const key = String(e.key || "").trim();
    const cat = String(e.category || "").trim();
    const is = (n) => key === n || cat === n;
    if (["stun", "sleep", "paralyze", "fear"].some(is)) imp.disabled = true;
    if (is("fear")) imp.afraid = true;
    if (is("confusion")) imp.confused = true;
    if (is("root")) imp.rooted = true;
    if (is("silence")) imp.silenced = true;
    if (e.boolStats && e.boolStats.physicalMute === true) imp.physicalMuted = true;
    if (e.boolStats && e.boolStats.magicMute === true) imp.magicMuted = true;
  }
  return imp;
}
// Approved L2Solo#193 split: physicalMute blocks physical skill casts only and
// never normal auto-attacks / monster AI; magicMute blocks magic skill casts.
function d3CanAttack(imp, fakeDeath = false) { return !fakeDeath && !imp.disabled; }
function d3CanMove(imp, effects, fakeDeath = false) {
  if (fakeDeath) return false;
  if ((effects || []).some((e) => (e.boolStats && e.boolStats.immobile === true) || (e.stats && e.stats.immobile === true))) return false;
  return !(imp.disabled || imp.rooted);
}
function d3CanCast(imp, magicSkill, fakeDeath = false) { return !fakeDeath && !(imp.disabled || imp.silenced || (magicSkill ? imp.magicMuted : imp.physicalMuted)); }
function d3CanBasic(imp, fakeDeath = false) { return !fakeDeath && !imp.disabled; }
function d3RefReflectsSkill(chance, roll) { return Number(chance) > roll * 100; }
function d3RevAt(kind, level) {
  const data = readRepoJson("data/Templates/Revitalize/revitalize.json");
  const arr = data[kind] || [];
  const lv = Number(level);
  if (!Number.isInteger(lv) || lv < 0 || lv >= arr.length) return 0;
  return Number(arr[lv]) || 0;
}
function d3RegenTick(level, effCon, effMen, reg = {}) {
  const lv = d3Finite(level, 1) || 1;
  const levelMod = (lv + 89) / 100;
  const revHp = d3RevAt("hp", lv);
  const revMp = d3RevAt("mp", lv);
  const conMod = d3BaseStatMod(2, effCon);
  const menMod = d3BaseStatMod(5, effMen);
  const hp = Math.max(0, revHp * levelMod * conMod * d3Finite(reg.regHpMul, 1) + d3Finite(reg.regHpAdd, 0));
  const mp = Math.max(0, revMp * levelMod * menMod * d3Finite(reg.regMpMul, 1) + d3Finite(reg.regMpAdd, 0));
  const cp = Math.max(0, revHp * levelMod * conMod * d3Finite(reg.regCpMul, 1));
  return { hp, mp, cp, hpPerSecond: hp / 3, mpPerSecond: mp / 3, cpPerSecond: cp / 3 };
}
function d3PostureMul(seated, moving) { return seated ? 1.5 : moving ? 0.7 : 1.1; }
function d3WeightGrade(load, maxLoad) {
  // Canonical four-build cross-check thresholds: inclusive 50% / 66.6% exact / 80% / 100%.
  const l = Number(load) || 0, m = Number(maxLoad) || 0;
  if (m === 0 || l === 0) return 0;
  if (l >= m) return 4;
  if (5 * l >= 4 * m) return 3;
  if (500 * l >= 333 * m) return 2;
  if (2 * l >= m) return 1;
  return 0;
}
const D3_WEIGHT_RUN = [100, 100, 50, 50, 0];
const D3_WEIGHT_WIRE_RUN = [100, 100, 50, 50, 0];
const D3_WEIGHT_REGEN = [100, 50, 50, 50, 10];
function d3ArmorSetActive(set, equippedIds) {
  const eq = new Set((equippedIds || []).map(Number));
  if (!set.chest || !eq.has(Number(set.chest))) return false;
  for (const part of [set.legs, set.head, set.gloves, set.feet]) {
    if (part && !eq.has(Number(part))) return false;
  }
  return true;
}
function d3EnchantSteps(level, over) {
  const lv = Number(level) || 0;
  if (lv <= 0) return 0;
  if (lv < 3) return lv;
  return 3 + (lv - 3) * over;
}
function d3EnchantPatk(grade, cls, level) {
  const table = cls === 2
    ? [0, 4, 6, 6, 8, 10]
    : cls === 1
      ? [0, 2, 4, 4, 5, 6]
      : [0, 2, 3, 3, 4, 5];
  const per = grade >= 0 && grade < table.length ? table[grade] : 0;
  return Math.min(2147483647, d3EnchantSteps(level, 2) * per);
}
function d3EnchantMatk(grade, level) {
  const table = [0, 2, 3, 3, 3, 4];
  const per = grade >= 0 && grade < table.length ? table[grade] : 0;
  return Math.min(2147483647, d3EnchantSteps(level, 2) * per);
}
function d3EnchantArmor(level) { return Math.min(2147483647, d3EnchantSteps(level, 3)); }
function d3WeaponEnchantClass(_itemId, kindId, slot, _patk, _matk, _magicSet) {
  const SWORD = 1, BLUNT = 2, BOW = 4, GREAT_SWORD = 5, DUAL = 6, DUAL_FIST = 8;
  if (kindId === BOW) return 2;
  if ([GREAT_SWORD, DUAL, DUAL_FIST].includes(kindId)) return 1;
  if (kindId === SWORD || kindId === BLUNT) return slot === 14 ? 1 : 0;
  return 0;
}
function buildEffects() {
  const citations = ["l2solo-js-effect-store", "l2solo-js-effect-ticker", "l2solo-js-effect-restrictions", "l2solo-js-received-hit", "l2solo-js-c4-skill-effects", "l2solo-js-toggle-skills", "l2solo-js-equipment-skills-data", "l2solo-js-c4-armor-sets", "l2solo-js-skill-rules-data"];
  const vectors = [];
  // effect.stack_displacement
  const stackCases = [
    ["higher-existing-blocks", [{ key: "a", family: "atk", order: 5, debuff: false, level: 1 }], { key: "b", family: "atk", order: 3, debuff: false, level: 1 }],
    ["lower-existing-displaced", [{ key: "a", family: "atk", order: 3, debuff: false, level: 1 }], { key: "b", family: "atk", order: 5, debuff: false, level: 1 }],
    ["equal-debuff-blocked", [{ key: "a", family: "mental", order: 2, debuff: true, level: 1 }], { key: "b", family: "mental", order: 2, debuff: true, level: 1 }],
    ["equal-buff-displaces", [{ key: "a", family: "atk", order: 2, debuff: false, level: 1 }], { key: "b", family: "atk", order: 2, debuff: false, level: 1 }],
    ["same-key-debuff-same-level-blocked", [{ key: "k", family: null, order: 2, debuff: true, level: 2 }], { key: "k", family: null, order: 2, debuff: true, level: 2 }],
    ["same-key-debuff-higher-replaces", [{ key: "k", family: null, order: 2, debuff: true, level: 2 }], { key: "k", family: null, order: 3, debuff: true, level: 3 }],
    ["same-key-buff-higher-only-blocks", [{ key: "k", family: null, order: 2, debuff: false, level: 2 }], { key: "k", family: null, order: 2, debuff: false, level: 2 }],
    ["same-key-buff-replace-equal", [{ key: "k", family: null, order: 2, debuff: false, level: 2 }], { key: "k", family: null, order: 3, debuff: false, level: 3 }],
    ["no-family-debuff-higher-blocks", [{ key: "k", family: null, order: 2, debuff: true, level: 3 }], { key: "k", family: null, order: 2, debuff: true, level: 2 }],
    ["no-family-buff-higher-blocks", [{ key: "k", family: null, order: 2, debuff: false, level: 3 }], { key: "k", family: null, order: 2, debuff: false, level: 2 }],
    ["no-family-buff-equal-replaces", [{ key: "k", family: null, order: 2, debuff: false, level: 2 }], { key: "k", family: null, order: 2, debuff: false, level: 2 }],
    ["no-family-level-zero-equal-blocks", [{ key: "k", family: null, debuff: true, level: 0 }], { key: "k", family: null, debuff: true, level: 0 }],
    ["no-family-multiple-same-key", [{ key: "k", family: null, debuff: true, level: 1 }, { key: "k", family: null, debuff: true, level: 3 }], { key: "k", family: null, debuff: true, level: 3 }],
    ["family-level-fallback-blocks", [{ key: "a", family: "atk", debuff: false, level: 5 }], { key: "b", family: "atk", debuff: false, level: 3 }],
    ["family-order-overrides-level", [{ key: "a", family: "atk", order: 3, debuff: false, level: 9 }], { key: "b", family: "atk", order: 5, debuff: false, level: 1 }],
  ];
  for (const [id, existing, incoming] of stackCases) {
    vectors.push(vec("effect.stack_displacement", "stack-" + id, { existing, incoming }, d3StackDisplace(existing, incoming), "boolean+integer", citations, "reference_formula"));
  }
  vectors.push(vec("effect.stack_displacement", "stack-family-order-audit", { audit: "stack family order and HP_REGEN_UP ids" }, { hpRegenUpIds: [1044, 2139, 4326], familyOrder: { SpeedUp: "runSpdAdd", pAtk: "pAtkMul", pDef: "pDefMul", pAtkSpeedUp: "pAtkSpdMul", mAtkSpeedUp: "castSpdMul", mAtk: "mAtkMul" } }, "integer+data", citations, "reference_data_comparison"));
  // effect.buff_slot_limits
  const mkBuff = (n, extra = {}) => Array.from({ length: n }, (_, i) => ({ key: "b" + (i + 1), debuff: false, itemPassive: false, toggle: false, family: "common", sequence: i + 1, ...extra }));
  const slotCases = [
    ["20-buffs-no-eviction", mkBuff(20), 20, []],
    ["21-buffs-evict-oldest", mkBuff(21), 20, ["b1"]],
    ["25-buffs-evict-five", mkBuff(25), 20, ["b1", "b2", "b3", "b4", "b5"]],
    ["10-debuffs-still-20-buffs", [...mkBuff(20), ...Array.from({ length: 10 }, (_, i) => ({ key: "d" + (i + 1), debuff: true, sequence: 100 + i }))], 10, ["b1", "b2", "b3", "b4", "b5", "b6", "b7", "b8", "b9", "b10"]],
    ["11-debuffs-reserve-one", [...mkBuff(20), ...Array.from({ length: 11 }, (_, i) => ({ key: "d" + (i + 1), debuff: true, sequence: 100 + i }))], 9, ["b1", "b2", "b3", "b4", "b5", "b6", "b7", "b8", "b9", "b10", "b11"]],
    ["15-debuffs-reserve-five", [...mkBuff(20), ...Array.from({ length: 15 }, (_, i) => ({ key: "d" + (i + 1), debuff: true, sequence: 100 + i }))], 5, ["b1", "b2", "b3", "b4", "b5", "b6", "b7", "b8", "b9", "b10", "b11", "b12", "b13", "b14", "b15"]],
    ["item-passive-toggle-excluded", [...mkBuff(19), { key: "item", debuff: false, itemPassive: true, sequence: 0 }, { key: "toggle", debuff: false, toggle: true, sequence: 0 }, { key: "hp", debuff: false, family: "hp_recover", sequence: 0 }], 20, []],
  ];
  for (const [id, effects, allowed, evicted] of slotCases) {
    const result = d3SlotLimit(effects);
    if (result.allowed !== allowed || JSON.stringify(result.evictedKeys) !== JSON.stringify(evicted)) throw new Error("slot limit mismatch " + id + " " + JSON.stringify(result));
    vectors.push(vec("effect.buff_slot_limits", "slots-" + id, { effects }, result, "integer", citations, "reference_formula"));
  }
  for (const [key, mask] of [["bleed", 1], ["poison", 2], ["stun", 0x40], ["sleep", 0x80], ["silence", 0x100], ["root", 0x200], ["paralyze", 0x400], ["petrification", 0x800], ["unknown", 0]]) {
    vectors.push(vec("effect.buff_slot_limits", "mask-" + key, { key }, { mask: d3AbnormalMask(key) }, "integer", citations, "reference_formula"));
  }
  vectors.push(vec("effect.buff_slot_limits", "slot-constants", { audit: "limits" }, { buffLimit: 20, debuffReservedSlots: 0, selfPacketLimit: 30, partyPacketLimit: 20 }, "integer", citations, "reference_data_comparison"));
  // effect.expiry_persistence: final persist-all policy (buffs, debuffs, toggles,
  // periodic DoT/HoT/mana tick state with exact remaining expiry/phase).
  const persistInput = [
    { key: "buff1", id: 1, level: 1, type: "buff", name: "Might", category: "buff", stackFamily: "atk", stackOrder: 1, dispellable: true, kind: "buff", toggle: false, stats: { pAtkMul: 1.1 }, conditionalStats: [], expiresAt: 2000, sequence: 1 },
    { key: "buff2", id: 2, level: 1, type: "buff", name: "Haste", category: "buff", stackFamily: "speed", stackOrder: 1, dispellable: true, kind: "buff", toggle: false, stats: { atkSpdMul: 1.2 }, conditionalStats: [], expiresAt: 500, sequence: 2 },
    { key: "debuff1", id: 3, level: 1, type: "debuff", name: "Poison", category: "poison", stackFamily: "poison", stackOrder: 1, dispellable: true, kind: "debuff", toggle: false, stats: {}, conditionalStats: [], expiresAt: 5000, sequence: 3 },
    { key: "toggle1", id: 4, level: 1, type: "toggle", name: "Relax", category: "toggle", stackFamily: null, stackOrder: 1, dispellable: false, kind: "buff", toggle: true, toggleActive: true, toggleMpDrain: { amount: 5, intervalMs: 3000, nextTickAt: 4000, remainingTicks: 20 }, stats: {}, conditionalStats: [], expiresAt: null, sequence: 4 },
    { key: "dot1", id: 5, level: 1, type: "debuff", name: "DoT", category: "poison", stackFamily: "poison", stackOrder: 1, dispellable: true, kind: "debuff", toggle: false, stats: {}, conditionalStats: [], expiresAt: 9000, sequence: 5, periodic: { periodicKind: "dot", intervalMs: 3000, remainingMs: 6000, phaseMs: 500, nextTickAt: 2000, remainingTicks: 2 } },
    { key: "hot1", id: 6, level: 1, type: "buff", name: "HoT", category: "hot", stackFamily: "hot", stackOrder: 1, dispellable: true, kind: "buff", toggle: false, stats: {}, conditionalStats: [], expiresAt: 8000, sequence: 6, periodic: { periodicKind: "hot", intervalMs: 1000, remainingMs: 3000, phaseMs: 200, nextTickAt: 1500, remainingTicks: 3 } },
    { key: "manadot1", id: 7, level: 1, type: "debuff", name: "Mana DoT", category: "manadot", stackFamily: null, stackOrder: 1, dispellable: true, kind: "debuff", toggle: false, stats: {}, conditionalStats: [], expiresAt: 9000, sequence: 7, periodic: { periodicKind: "mana_dot", intervalMs: 3000, remainingMs: 3000, phaseMs: 100, nextTickAt: 1200, remainingTicks: 1 } },
  ];
  const persisted = d3PersistEffects(persistInput, 1000);
  vectors.push(vec("effect.expiry_persistence", "persist-schema-filter", { effects: persistInput, nowMs: 1000 }, { persisted, count: persisted.length, includesBuffs: persisted.some((e) => e.type === "buff"), includesDebuffs: persisted.some((e) => e.type === "debuff"), includesToggles: persisted.some((e) => e.toggle), includesPeriodic: persisted.some((e) => e.periodic !== null), expiredExcluded: !persisted.some((e) => e.key === "buff2") }, "integer+data", citations, "reference_formula"));
  const debuffOnly = [persistInput[2]];
  const persistedDebuff = d3PersistEffects(debuffOnly, 1000);
  vectors.push(vec("effect.expiry_persistence", "persist-debuff-schema", { effects: debuffOnly, nowMs: 1000 }, { persisted: persistedDebuff, fields: ["key", "id", "level", "type", "name", "category", "stackFamily", "stackOrder", "dispellable", "toggle", "toggleActive", "toggleMpDrain", "stats", "conditionalStats", "expiresAt", "periodic", "sequence"], dispellable: persistedDebuff[0].dispellable, stackFamily: persistedDebuff[0].stackFamily, stackOrder: persistedDebuff[0].stackOrder, expiresAt: persistedDebuff[0].expiresAt }, "integer+data", citations, "reference_formula"));
  // Note: `dot1` (seq 5) refreshes equal-order `debuff1` (seq 3) in stack family `poison`.
  vectors.push(vec("effect.expiry_persistence", "restore-filter-expired", { serialized: d3PersistEffects(persistInput, 0), nowMs: 1000 }, { restoredKeys: d3RestoreEffects(d3PersistEffects(persistInput, 0), 1000).map((e) => e.key), expiredExcludedKeys: ["buff2"] }, "integer+data", citations, "reference_formula"));
  vectors.push(vec("effect.expiry_persistence", "restore-expired-boundary", { serialized: [{ key: "at-now", sequence: 1, expiresAt: 1000 }, { key: "future", sequence: 2, expiresAt: 1001 }], nowMs: 1000 }, { restoredKeys: d3RestoreEffects([{ key: "at-now", sequence: 1, expiresAt: 1000 }, { key: "future", sequence: 2, expiresAt: 1001 }], 1000).map((e) => e.key), boundaryExcluded: true }, "integer+boolean", citations, "reference_formula"));
  const stackSerialized = [
    { key: "low", id: 1, level: 1, type: "buff", category: "buff", stackFamily: "atk", stackOrder: 3, dispellable: true, debuff: false, toggle: false, stats: { pAtkMul: 1.1 }, expiresAt: null, sequence: 1 },
    { key: "high", id: 2, level: 1, type: "buff", category: "buff", stackFamily: "atk", stackOrder: 5, dispellable: true, debuff: false, toggle: false, stats: { pAtkMul: 1.2 }, expiresAt: null, sequence: 2 },
  ];
  const restoredStack = d3RestoreEffects(stackSerialized, 1000);
  vectors.push(vec("effect.expiry_persistence", "restore-order-stack-displacement", { serialized: stackSerialized, nowMs: 1000 }, { restoredKeys: restoredStack.map((e) => e.key), removedKeys: ["low"], stackDisplacementReapplied: true }, "integer+boolean", citations, "reference_formula"));
  const debuffStackSerialized = [
    { key: "debuffA", id: 10, level: 1, type: "debuff", category: "mental", stackFamily: "mental", stackOrder: 2, dispellable: true, debuff: true, toggle: false, stats: {}, expiresAt: 5000, sequence: 1 },
    { key: "debuffB", id: 11, level: 1, type: "debuff", category: "mental", stackFamily: "mental", stackOrder: 2, dispellable: true, debuff: true, toggle: false, stats: {}, expiresAt: 5000, sequence: 2 },
  ];
  const restoredDebuffStack = d3RestoreEffects(debuffStackSerialized, 1000);
  vectors.push(vec("effect.expiry_persistence", "restore-debuff-equal-stack-refreshes", { serialized: debuffStackSerialized, nowMs: 1000 }, { restoredKeys: restoredDebuffStack.map((e) => e.key), blockedKeys: [] }, "integer+boolean", citations, "reference_formula"));
  for (const [id, key, expectedKind, expectedTicks] of [["restore-periodic-dot-phase", "dot1", "dot", 2], ["restore-periodic-hot-phase", "hot1", "hot", 3], ["restore-periodic-mana-dot", "manadot1", "mana_dot", 1]]) {
    const serialized = d3PersistEffects([persistInput.find((e) => e.key === key)], 0);
    const restored = d3RestoreEffects(serialized, 1000);
    const p = restored[0].periodic;
    const v = vec("effect.expiry_persistence", id, { serialized, nowMs: 1000 }, { restoredKeys: restored.map((e) => e.key), periodicKind: p.periodicKind, intervalMs: p.intervalMs, remainingMs: p.remainingMs, phaseMs: p.phaseMs, nextTickAt: p.nextTickAt, remainingTicks: p.remainingTicks, periodicNeverNone: p !== null }, "integer+boolean", citations, "reference_formula");
    if (p.periodicKind !== expectedKind || p.remainingTicks !== expectedTicks) throw new Error("periodic restore mismatch " + id);
    vectors.push(v);
  }
  const toggleOnly = [persistInput[3]];
  const toggleSerialized = d3PersistEffects(toggleOnly, 0);
  const toggleRestored = d3RestoreEffects(toggleSerialized, 1000);
  vectors.push(vec("effect.expiry_persistence", "restore-toggle-active-mp-drain", { serialized: toggleSerialized, nowMs: 1000 }, { restoredKeys: toggleRestored.map((e) => e.key), toggle: toggleRestored[0].toggle, toggleActive: toggleRestored[0].toggleActive, expiresAt: toggleRestored[0].expiresAt, mpDrain: toggleRestored[0].toggleMpDrain, mpDrainContinues: toggleRestored[0].toggleMpDrain !== null }, "boolean+integer", citations, "reference_formula"));
  const futureToggleRestored = d3RestoreEffects(toggleSerialized, 999999);
  vectors.push(vec("effect.expiry_persistence", "restore-toggles-no-expiry", { serialized: toggleSerialized, nowMs: 999999 }, { restoredKeys: futureToggleRestored.map((e) => e.key), expiresAt: futureToggleRestored[0].expiresAt, toggleActive: futureToggleRestored[0].toggleActive, persistsWithoutExpiry: futureToggleRestored.length === 1 }, "boolean+state", citations, "reference_formula"));
  vectors.push(vec(
    "effect.expiry_persistence",
    "restore-persist-all-policy-audit",
    { probe: "roundtrip", nowMs: 10000 },
    {
      persistedKeys: ["buff1", "debuff1", "toggle1", "dot1"],
      restoredKeys: ["buff1", "debuff1", "toggle1", "dot1"],
      toggleExpiresIsNone: true,
      dotPreserved: true,
      dotIntervalMs: 3000,
      dotRemaining: 4,
      dotAmount: 18,
    },
    "boolean+integer+data",
    citations,
    "reference_formula",
  ));
  vectors.push(vec(
    "effect.expiry_persistence",
    "restore-before-userinfo-order",
    { probe: "enter-world-order", pDefAdd: 50, durationMs: 60000 },
    {
      restoredCount: 1,
      pDefDelta: 50,
      pDefIncreased: true,
      abnormalPacketOpcode: 0x7f,
      shortBuffPacketOpcode: 0xf4,
    },
    "boolean+integer",
    citations,
    "reference_formula",
  ));
  for (const [id, expiresAt, now] of [["expired-before", 999, 1000], ["expires-at-now", 1000, 1000], ["active", 1001, 1000]]) {
    vectors.push(vec("effect.expiry_persistence", "prune-" + id, { expiresAt, nowMs: now }, { active: expiresAt > now }, "boolean", citations, "reference_formula"));
  }
  // effect.periodic_ticks
  for (const [id, hp, damage, kills] of [["normal", 100, 30, false], ["floor-1", 20, 30, false], ["at-1", 1, 30, false], ["kills", 20, 30, true], ["zero-damage", 100, 0, false]]) {
    vectors.push(vec("effect.periodic_ticks", "dot-tick-" + id, { hp, damage, kills }, { taken: d3DotTick(hp, damage, kills), hpAfter: hp - d3DotTick(hp, damage, kills) }, "integer", citations, "reference_formula"));
  }
  for (const [id, input] of [
    ["dot-count-10", { kind: "dot", count: 10, intervalMs: 3000, elapsedMs: 30000, amount: 18, hp: 500, maxHp: 500 }],
    ["dot-partial", { kind: "dot", count: 10, intervalMs: 3000, elapsedMs: 6500, amount: 18, hp: 500, maxHp: 500 }],
    ["dot-floor", { kind: "dot", count: 10, intervalMs: 3000, elapsedMs: 30000, amount: 18, hp: 50, maxHp: 500 }],
    ["dot-kills-flag", { kind: "dot", count: 10, intervalMs: 3000, elapsedMs: 3000, amount: 30, hp: 20, maxHp: 500, kills: true }],
    ["stalled-once", { kind: "dot", count: 3, intervalMs: 3000, elapsedMs: 100000, amount: 10, hp: 100, maxHp: 500 }],
    ["hot-final-tick", { kind: "hot", count: 15, intervalMs: 1000, elapsedMs: 15000, amount: 20, hp: 100, maxHp: 500, mp: 0, maxMp: 0 }],
    ["manadot-ticks", { kind: "manaDot", count: 4, intervalMs: 3000, elapsedMs: 9000, amount: 15, hp: 100, maxHp: 100, mp: 100, maxMp: 100 }],
  ]) {
    vectors.push(vec("effect.periodic_ticks", "schedule-" + id, input, d3TickSchedule(input), "integer+f64", citations, "reference_formula"));
  }
  const dotIds = d3ParseDotIds("Dot");
  const hotIds = d3ParseDotIds("Hot");
  const manadotIds = d3ParseDotIds("ManaDot");
  const attrsMap = parseSkillRuleEntries(pinnedText("crates/l2-skills-core/src/skill_rules_data.rs") || "");
  const dotAudit = [];
  for (const skillId of dotIds.slice(0, 12)) {
    const tick = d3ParseTickDef(attrsMap.get(skillId), "Dot");
    if (tick) dotAudit.push({ skillId, ...tick });
  }
  vectors.push(vec("effect.periodic_ticks", "dot-data-audit", { audit: "Dot tick entries" }, { dotCount: dotIds.length, hotCount: hotIds.length, manadotCount: manadotIds.length, samples: dotAudit }, "integer+data", citations, "data_scan"));
  // effect.impairment_gates
  for (const [id, effects, fakeDeath] of [
    ["stun", [{ key: "stun" }]], ["sleep", [{ key: "sleep" }]], ["paralyze", [{ key: "paralyze" }]], ["fear", [{ key: "fear" }]],
    ["root", [{ key: "root" }]], ["silence", [{ key: "silence" }]], ["confusion", [{ key: "confusion" }]],
    ["physical-mute", [{ key: "physicalMute", boolStats: { physicalMute: true } }]], ["magic-mute", [{ key: "magicMute", boolStats: { magicMute: true } }]],
    ["immobile-stat", [{ key: "immobile", numericStats: { immobile: 1 } }]], ["immobile-bool-buff", [{ key: "snipe", debuff: false, boolStats: { immobile: true } }]],
    ["slow", [{ key: "slow" }]], ["buff-stun", [{ key: "stun", debuff: false }]],
    ["stun-plus-root", [{ key: "stun" }, { key: "root" }]],
    ["fake-death-stun", [{ key: "stun" }], true], ["fake-death-empty", [], true],
  ]) {
    const imp = d3Impairments(effects);
    const input = fakeDeath ? { effects, fakeDeath: true } : { effects };
    vectors.push(vec(
      "effect.impairment_gates", "impairment-" + id,
      input,
      { impairments: imp, canAttack: d3CanAttack(imp, !!fakeDeath), canMove: d3CanMove(imp, effects, !!fakeDeath), canCastPhysical: d3CanCast(imp, false, !!fakeDeath), canCastMagic: d3CanCast(imp, true, !!fakeDeath), canBasic: d3CanBasic(imp, !!fakeDeath) },
      "boolean", citations, "reference_formula",
    ));
  }
  // effect.damage_reflection
  for (const [id, damage, percent, maxHp, bow] of [["melee-reflect-5", 200, 5, 1000, false], ["melee-reflect-9", 200, 9, 1000, false], ["bow-no-reflect", 200, 9, 1000, true], ["cap-at-maxhp", 2000, 100, 500, false]]) {
    vectors.push(vec("effect.damage_reflection", "melee-" + id, { damage, percent, maxHp, bow }, d3ReflectionSplit(damage, percent, maxHp, bow), "integer+boolean", citations, "reference_formula"));
  }
  for (const [id, chance, roll] of [["reflect-below", 10, 0.05], ["reflect-above", 10, 0.15], ["reflect-zero", 0, 0.0], ["reflect-at-boundary", 10, 0.0999]]) {
    vectors.push(vec("effect.damage_reflection", "skill-reflect-" + id, { chance, roll }, { reflectsSkill: d3RefReflectsSkill(chance, roll) }, "boolean", citations, "reference_formula"));
  }
  vectors.push(vec("effect.damage_reflection", "reflect-source-audit", { audit: "reflect stat entries" }, { armorSet3551ReflectDam: 5, infinityReflectDam: 9, infinityReflectSkill: 10, equipmentReflectSkillEntryCount: 5, raidBossExcluded: true }, "integer+data", citations, "reference_data_comparison"));
  addFile("effects.json", makeFile(
    ["effect.stack_displacement", "effect.buff_slot_limits", "effect.expiry_persistence", "effect.periodic_ticks", "effect.impairment_gates", "effect.damage_reflection"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison", "data_scan"], citationIds: [] },
    vectors,
    { references: { note: "effect.expiry_persistence final L2Solo policy: persist-all active effect state across logout/relogin. Buffs, debuffs, toggles and periodic DoT/HoT/mana tick state serialize with exact remaining expiry/phase (periodic block periodicKind/intervalMs/remainingMs/phaseMs/nextTickAt/remainingTicks); toggles persist active state and MP-drain continuation with expiresAt=null; restore order is parse -> filterExpired (expiresAt <= now excluded) -> reapply stack displacement -> restore periodic phase -> restore before UserInfo -> refresh stats/packets; persisted periodic state is never None. Runtime serialization scope is a Goal v15 one-pass clean-core runtime-handoff." } },
  ));
}
function buildRegen() {
  const citations = ["l2solo-js-automation", "l2solo-js-formulas", "l2solo-data-revitalize", "l2solo-data-class-vitals", "l2solo-js-toggle-skills", "l2solo-js-npc"];
  const vectors = [];
  for (const [id, level, con, men, reg] of [
    ["level-1", 1, 20, 20, {}], ["level-20", 20, 30, 20, {}], ["level-40", 40, 43, 20, {}], ["level-78", 78, 43, 43, {}],
    ["con-1", 40, 1, 20, {}], ["con-99", 40, 99, 20, {}], ["men-99", 40, 20, 99, {}],
    ["reg-mul-add", 40, 43, 20, { regHpMul: 2, regHpAdd: 5, regMpMul: 1.5, regMpAdd: 3, regCpMul: 0.5 }],
    ["reg-zero", 40, 43, 20, { regHpMul: 0, regCpMul: 0 }],
    ["level-0", 0, 40, 20, {}], ["level-999", 999, 40, 20, {}],
  ]) {
    vectors.push(vec("regen.tick_formula", "tick-" + id, { level, effCon: con, effMen: men, reg }, d3RegenTick(level, con, men, reg), "f64", citations, "reference_formula"));
  }
  for (const [id, weightMul] of [["grade-0-1", 1], ["grade-2-3", 0.5], ["grade-4", 0.1]]) {
    const base = d3RegenTick(40, 43, 20, {});
    vectors.push(vec("regen.tick_formula", "weight-" + id, { level: 40, effCon: 43, effMen: 20, reg: { regHpMul: weightMul, regMpMul: weightMul, regCpMul: weightMul } }, { hp: base.hp * weightMul, mp: base.mp * weightMul, cp: base.cp * weightMul }, "f64", citations, "reference_formula"));
  }
  // regen.posture_residence
  for (const [id, seated, moving] of [["seated", true, false], ["moving", false, true], ["idle", false, false]]) {
    vectors.push(vec("regen.posture_residence", "posture-" + id, { seated, moving }, { multiplier: d3PostureMul(seated, moving) }, "f64", citations, "reference_formula"));
  }
  for (const [id, base, hallPct, castlePct] of [["no-residence", 10, 0, 0], ["hall-20", 10, 20, 0], ["castle-30", 10, 0, 30], ["hall-castle", 10, 20, 30]]) {
    vectors.push(vec("regen.posture_residence", "residence-" + id, { baseRate: base, hallPct, castlePct }, { rate: base * (1 + hallPct / 100 + castlePct / 100) }, "f64", citations, "reference_formula"));
  }
  for (const [id, seated, moving, hp, maxHp] of [["seated-cap", true, false, 990, 1000], ["moving-no-cap", false, true, 500, 1000], ["already-full", false, false, 1000, 1000]]) {
    const rate = 10 * d3PostureMul(seated, moving);
    vectors.push(vec("regen.posture_residence", "apply-" + id, { seated, moving, hp, maxHp, baseRate: 10, dt: 1 }, { newHp: Math.min(maxHp, hp + rate) }, "f64", citations, "reference_formula"));
  }
  for (const [id, kind, level] of [["hp-40", "hp", 40], ["mp-40", "mp", 40], ["hp-1", "hp", 1], ["hp-invalid", "hp", 1.5], ["hp-oob", "hp", 99]]) {
    vectors.push(vec("regen.posture_residence", "revitalize-" + id, { kind, level }, { value: d3RevAt(kind, level) }, "f64", citations, "data_scan"));
  }
  const npcRegenAudit = vec(
    "regen.posture_residence",
    "npc-unscaled-audit",
    { audit: "NPC/summon regen", revHp: 9.0, revMp: 3.0, clanHallHpLevel: 40, clanHallMpLevel: 5 },
    {
      npcHpRegenPerSec: 3.0,
      npcMpRegenPerSec: 1.0,
      questNpcHpRegenPerSec: 3.0,
      questNpcMpRegenPerSec: 1.0,
      clanHallInsideActive: [1.4, 1.05],
      clanHallOutsideActive: [1.0, 1.0],
      clanHallInsideExpired: [1.0, 1.0],
    },
    "f64",
    citations,
    "reference_data_comparison",
  );
  npcRegenAudit.notes = "Regular NPCs and quest NPCs (spawn_quest_npc) divide template rev_hp/rev_mp by 3.0 for per-second HotWorld regen; clan hall HP/MP regen multipliers apply only inside bounds while paid; castle regen bonus remains absent in runtime.";
  vectors.push(npcRegenAudit);
  addFile("regen.json", makeFile(
    ["regen.tick_formula", "regen.posture_residence"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison", "data_scan"], citationIds: [] },
    vectors,
  ));
}
function buildWeightPenalty() {
  const citations = ["l2solo-js-weight-penalty", "l2solo-js-inventory-limits", "l2solo-js-cold-combat-profile", "l2solo-js-formulas", "l2solo-rust-c4-rules-verified"];
  const vectors = [];
  const cases = [
    ["zero-load", 0, 100], ["zero-maxload", 50, 0], ["both-zero", 0, 0],
    ["below-half", 49, 100], ["half-threshold", 50, 100], ["two-thirds-rounded", 66, 100],
    ["just-below-666", 665, 1000], ["at-666-exact", 666, 1000], ["just-above-666", 667, 1000],
    ["two-thirds-legacy", 66.6667, 100],
    ["eighty-percent", 80, 100], ["full", 100, 100], ["over", 150, 100],
    ["fractional-below", 2180, 5759], ["fractional-above", 3839.4, 5759],
  ];
  for (const [id, load, maxLoad] of cases) {
    const grade = d3WeightGrade(load, maxLoad);
    vectors.push(vec("weight.penalty_grade_and_effects", "weight-" + id, { load, maxLoad }, {
      grade,
      runSpdPct: D3_WEIGHT_RUN[grade],
      wireRunSpdPct: D3_WEIGHT_WIRE_RUN[grade],
      regenPct: D3_WEIGHT_REGEN[grade],
      blocksCombat: false,
      blocksMove: grade === 4,
      wireRunSpdMul: D3_WEIGHT_WIRE_RUN[grade] / 100,
    }, "integer+boolean", citations, "reference_formula"));
  }
  vectors.push(vec("weight.penalty_grade_and_effects", "weight-effect-table", { audit: "grade effects" }, {
    canonicalSource: "four-build reference cross-check weight penalty",
    runSpdPct: D3_WEIGHT_RUN,
    wireRunSpdPct: D3_WEIGHT_WIRE_RUN,
    regenPct: D3_WEIGHT_REGEN,
    hpRegenPct: D3_WEIGHT_REGEN,
    mpRegenPct: D3_WEIGHT_REGEN,
    wireRunSpdMul: [1, 1, 0.5, 0.5, 0],
    provenRunSpdPct: D3_WEIGHT_RUN,
    blocksCombat: [false, false, false, false, false],
    blocksMove: [false, false, false, false, true],
    questSuspensionServerGate: null,
    pWeightBonusReduction: true,
    pWeightLimitMaxLoadScale: true,
  }, "integer+boolean", citations, "reference_data_comparison"));
  addFile("weight-penalty.json", makeFile(
    ["weight.penalty_grade_and_effects"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] },
    vectors,
  ));
}
function buildSaSetsEnchant() {
  const citations = ["l2solo-js-c4-weapon-sa", "l2solo-js-weapon-sa-data", "l2solo-js-c4-armor-sets", "l2solo-js-armor-sets-data", "l2solo-js-c4-enchant-rules", "l2solo-js-equipment-skills-data", "l2solo-js-effect-stats", "l2solo-js-formulas"];
  const vectors = [];
  const saData = readRepoJson("data/Items/weapon_sa.json");
  const weapons = saData.weapons || {};
  const weaponEntries = Object.entries(weapons);
  const count = (fn) => weaponEntries.filter(([, w]) => fn(w)).length;
  const passiveCount = count((w) => !!w.passive);
  const inlineStatsCount = count((w) => w.stats && Object.keys(w.stats).length > 0);
  const conditionalCount = count((w) => Array.isArray(w.conditionalStats) && w.conditionalStats.length > 0);
  const oncritCount = count((w) => !!w.oncrit);
  const oncastCount = count((w) => !!w.oncast);
  const cheapShotCount = count((w) => !!w.cheapShot);
  const miserCount = count((w) => !!w.miser);
  const attackAngleEntries = weaponEntries.filter(([, w]) => w.attackAngle !== undefined).map(([id, w]) => ({ selfId: Number(id), name: w.name || "", attackAngle: Number(w.attackAngle) })).sort((a, b) => a.selfId - b.selfId);
  const procCount = Object.keys(saData.procs || {}).length;
  // sa.weapon_passives
  for (const selfId of [6584, 6591, 6598, 4681, 4688, 5606, 4824, 2523]) {
    const w = weapons[String(selfId)];
    if (!w) continue;
    const rawAbsorb = w.stats && w.stats.absorbDam !== undefined ? Number(w.stats.absorbDam) : null;
    const expectedAbsorb = [6584, 6591, 6598].includes(selfId) ? 3 : rawAbsorb;
    vectors.push(vec(
      "sa.weapon_passives", "sa-weapon-" + selfId,
      { selfId },
      { name: w.name || "", stats: w.stats || {}, conditionalStats: w.conditionalStats || [], passive: w.passive || null, expectedAbsorbDam: expectedAbsorb, hpDrainCorrectionApplied: selfId === 6584 ? (rawAbsorb !== 3) : false },
      "integer+f64", citations, "data_scan",
    ));
  }
  const conditionalWeapon = weaponEntries.find(([, w]) => Array.isArray(w.conditionalStats) && w.conditionalStats.length > 0);
  if (conditionalWeapon) {
    vectors.push(vec("sa.weapon_passives", "sa-conditional-example", { selfId: Number(conditionalWeapon[0]) }, { name: conditionalWeapon[1].name || "", conditionalStats: conditionalWeapon[1].conditionalStats }, "integer+data", citations, "data_scan"));
  }
  vectors.push(vec(
    "sa.weapon_passives", "sa-catalog-audit",
    { audit: "data/Items/weapon_sa.json" },
    { weaponCount: weaponEntries.length, passiveCount, inlineStatsCount, conditionalCount, oncritCount, oncastCount, cheapShotCount, miserCount, procCount, attackAngleCount: attackAngleEntries.length },
    "integer+data", citations, "data_scan",
  ));
  // sa.weapon_procs
  const criticalDrain = { 4694: 9, 4789: 6, 4795: 10, 4804: 14, 4807: 16, 5604: 19, 5646: 11, 6308: 9 };
  vectors.push(vec(
    "sa.weapon_procs", "sa-proc-audit",
    { audit: "weapon_sa proc fields" },
    { procCount, oncritCount, oncastCount, cheapShotCount, miserCount, criticalDrain, hpDrainIds: [6584, 6591, 6598], criticalAngerWeapon: 4681, criticalAngerAdd: 248, criticalAngerHpThreshold: 12 },
    "integer+data", citations, "data_scan",
  ));
  const procEntries = Object.entries(saData.procs || {}).slice(0, 4).map(([key, p]) => ({ key, selfId: p.selfId, level: p.level, name: p.name, spell: p.spell === true, power: p.power ?? null, semantic: p.semantic || null }));
  vectors.push(vec("sa.weapon_procs", "sa-proc-samples", { audit: "proc catalog samples" }, { samples: procEntries }, "integer+data", citations, "data_scan"));
  for (const [id, chance, roll] of [["proc-chance-pass", 20, 0.19], ["proc-chance-fail", 20, 0.21], ["proc-chance-boundary", 20, 0.2]]) {
    vectors.push(vec("sa.weapon_procs", "proc-chance-" + id, { chance, roll }, { triggered: roll * 100 < chance, independentOfResist: true }, "boolean+f64", citations, "reference_formula"));
  }
  for (const [id, hp, hpDamage, critDrain, expectedHeal] of [["critical-drain-cap", 500, 100, 19, 19], ["critical-drain-low-damage", 500, 10, 19, 10], ["critical-drain-missing-hp", 990, 100, 19, 10]]) {
    const heal = Math.max(0, Math.min(Math.max(0, 1000 - hp), Math.min(hpDamage, critDrain)));
    if (heal !== expectedHeal) throw new Error("critical drain mismatch " + id);
    vectors.push(vec("sa.weapon_procs", "proc-" + id, { hp, hpDamage, critDrain }, { heal }, "integer", citations, "reference_formula"));
  }
  for (const [id, hp, damage, expected] of [["hp-drain-3pct", 500, 100, 3], ["hp-drain-cp-excluded", 500, 0, 0]]) {
    const heal = Math.floor(3 / 100 * damage);
    vectors.push(vec("sa.weapon_procs", "proc-" + id, { hp, damage }, { heal }, "integer", citations, "reference_formula"));
  }
  vectors.push(vec("sa.weapon_procs", "proc-critical-anger", { weaponId: 4681, hp: 13 }, { add: 248, hpCost: 12, hpAfter: 1 }, "integer", citations, "reference_formula"));
  vectors.push(vec("sa.weapon_procs", "proc-critical-anger-hp12", { weaponId: 4681, hp: 12 }, { add: 0, hpCost: 0, hpAfter: 12 }, "integer", citations, "reference_formula"));
  vectors.push(vec("sa.weapon_procs", "proc-5606", { weaponId: 5606, mAtk: 100, power: 8, mDef: 50 }, { chance: 30, extraDamage: d3MagicDamage(100, 8, 50, {}).raw }, "f64", citations, "reference_formula"));
  // Special Ability: Magic Paralyze (independent canonical C4 specification).
  const saParalyzeCitations = [...citations, "lineage2wiki-c4-skill-3075-magic-paralyze", "lineage2wiki-c4-skill-3079-magic-paralyze", "l2hub-c4-skill-3075-magic-paralyze", "l2hub-c4-skill-3079-magic-paralyze", "lineage2wiki-c4-skill-1068-might", "lineage2wiki-c4-skill-1257-decrease-weight", "lineage2wiki-c4-skill-1201-dryad-root", "mobius-c4-item-5639", "mobius-c4-item-6315", "mobius-c4-item-7718"];
  vectors.push(vec("sa.weapon_procs", "proc-magic-paralyze-data", {
    skillKeys: [[3075, 1], [3075, 2], [3079, 1], [3079, 2], [3079, 3], [3079, 4], [3079, 5], [3079, 6]],
  }, {
    abnormalTimeMs: 120000,
    activateRate: 20,
    lvBonusRate: 1,
    effect: "paralyze",
    effectType: "debuff",
    basicProperty: "wit",
    target: "enemy",
    trait: "paralyze",
    stackFamily: "paralyze",
    stackOrder: 1,
    skillLevels: {
      "3075": [[1, 64], [2, 67]],
      "3079": [[1, 46], [2, 49], [3, 52], [4, 55], [5, 28], [6, 61]],
    },
  }, "integer+data", saParalyzeCitations, "reference_data_comparison"));
  vectors.push(vec("sa.weapon_procs", "proc-magic-paralyze-bindings", { weaponIds: [5639, 6315, 7718] }, {
    c4Bindings: {
      "5639": { skillId: 3075, level: 1, chance: 5 },
      "6315": { skillId: 3079, level: 3, chance: 5 },
      "7718": { skillId: 3079, level: 3, chance: 5 },
    },
    has3079Level3: true,
  }, "integer+data", saParalyzeCitations, "reference_data_comparison"));
  // sa.attack_angle
  vectors.push(vec(
    "sa.attack_angle", "attack-angle-audit",
    { audit: "weapon_sa attackAngle entries" }, { entries: attackAngleEntries, defaultAngle: 120, maxTargetsBase: 4 },
    "integer+data", citations, "data_scan",
  ));
  for (const [id, angle, targetOffsetDeg, facing] of [["180-behind", 180, 0, true], ["180-side", 180, 100, false], ["120-front", 120, 0, true], ["120-behind", 120, 180, false]]) {
    const diff = Math.abs(Math.atan2(Math.sin(targetOffsetDeg * Math.PI / 180), Math.cos(targetOffsetDeg * Math.PI / 180)));
    const inCone = diff <= (angle / 2) * Math.PI / 180;
    vectors.push(vec("sa.attack_angle", "angle-" + id, { attackAngle: angle, targetOffsetDeg }, { facing: inCone, expectedFacing: facing }, "boolean", citations, "reference_formula"));
  }
  // sets.armor_set_bonus
  const armorSets = d3ParseArmorSets();
  vectors.push(vec("sets.armor_set_bonus", "armor-set-catalog-audit", { audit: "ARMOR_SETS" }, { setCount: armorSets.length, first: armorSets[0] || null, last: armorSets[armorSets.length - 1] || null }, "integer+data", citations, "data_scan"));
  for (const set of armorSets.slice(0, 8)) {
    const parts = [set.chest, set.legs, set.head, set.gloves, set.feet].filter((p) => p);
    const active = d3ArmorSetActive(set, parts);
    const missingHead = set.head ? d3ArmorSetActive(set, parts.filter((p) => p !== set.head)) : false;
    vectors.push(vec("sets.armor_set_bonus", "armor-set-" + set.skillId, { setName: set.name, parts }, { active, missingPartInactive: missingHead }, "boolean+integer", citations, "data_scan"));
  }
  for (const [id, setName, equipped, expected] of [
    ["wooden-active", "Wooden Breastplate Set", [23, 2386, 43], true], ["wooden-missing-legs", "Wooden Breastplate Set", [23, 43], false],
    ["mithril-shield-pair", "Mithril Breastplate Set", [58, 59, 47, 628], true], ["brigandine-active", "Brigandine Set", [352, 2378, 2411, 2493], true],
  ]) {
    const set = armorSets.find((s) => s.name === setName);
    if (!set) continue;
    const actual = d3ArmorSetActive(set, equipped);
    if (actual !== expected) throw new Error("armor set activation mismatch " + id);
    vectors.push(vec("sets.armor_set_bonus", "armor-" + id, { setName, equipped }, { active: actual, shieldRequired: set.shield, shieldSkillId: set.shieldSkillId }, "boolean+integer", citations, "data_scan"));
  }
  vectors.push(vec("sets.armor_set_bonus", "armor-set-conditional-audit", { audit: "set conditionals and notable stats" }, { weaponKindConditionalExample: { set: "bow bonus", weaponKinds: ["Weapon.Bow"] }, reflectDamSet: { skillId: 3551, reflectDam: 5 }, absorbDamSet: { skillId: 3538, absorbDam: 3 } }, "integer+data", citations, "reference_data_comparison"));
  // enchant.stat_scaling
  for (const c of refFixtureReference().enchantScaling.patk) {
    const expected = d3EnchantPatk(c.grade, c.weaponClass, c.level);
    if (expected !== c.expected) throw new Error("enchant patk mismatch " + JSON.stringify(c));
    vectors.push(vec("enchant.stat_scaling", "patk-" + c.grade + "-" + c.weaponClass + "-" + c.level, { kind: "weaponPatk", grade: c.grade, weaponClass: c.weaponClass, level: c.level }, { bonus: expected }, "integer", citations, "reference_data_comparison"));
  }
  for (const c of refFixtureReference().enchantScaling.matk) {
    const expected = d3EnchantMatk(c.grade, c.level);
    if (expected !== c.expected) throw new Error("enchant matk mismatch " + JSON.stringify(c));
    vectors.push(vec("enchant.stat_scaling", "matk-" + c.grade + "-" + c.level, { kind: "weaponMatk", grade: c.grade, level: c.level }, { bonus: expected }, "integer", citations, "reference_data_comparison"));
  }
  for (const c of refFixtureReference().enchantScaling.armor) {
    const expected = d3EnchantArmor(c.level);
    if (expected !== c.expected) throw new Error("enchant armor mismatch " + JSON.stringify(c));
    vectors.push(vec("enchant.stat_scaling", "armor-" + c.level, { kind: "armorDef", level: c.level }, { bonus: expected }, "integer", citations, "reference_data_comparison"));
  }
  const magicIds = d3ParseMagicWeaponIds();
  const magicSet = new Set(magicIds);
  vectors.push(vec("enchant.stat_scaling", "magic-weapon-audit", { audit: "MAGIC_WEAPON_IDS" }, { count: magicIds.length, sortedAscending: magicIds.every((v, i) => i === 0 || magicIds[i - 1] < v), first: magicIds[0], last: magicIds[magicIds.length - 1] }, "integer+data", citations, "data_scan"));
  for (const [id, kindId, slot, patk, matk, itemId] of [
    ["sword-1h", 1, 7, 100, 0, 0], ["bow", 4, 7, 100, 0, 0], ["greatsword-2h", 5, 14, 100, 0, 0], ["pole", 9, 14, 100, 0, 0],
    ["blunt-slot14-nonmagic", 2, 14, 100, 0, 0], ["blunt-slot14-magic-fallback", 2, 14, 100, 100, 0], ["blunt-slot14-magic-id", 2, 14, 100, 0, 6],
    ["etc-magic", 10, 7, 0, 0, 0], ["bow-item-in-magic-list-ignored", 4, 7, 100, 100, 6],
  ]) {
    vectors.push(vec("enchant.stat_scaling", "class-" + id, { itemId, kindId, slot, patk, matk }, { weaponClass: d3WeaponEnchantClass(itemId, kindId, slot, patk, matk, magicSet), isMagicWeapon: itemId > 0 ? magicSet.has(itemId) : (kindId === 10 ? true : (kindId === 4 ? false : (patk > 0 && matk >= patk * 0.75))) }, "integer+boolean", citations, "reference_formula"));
  }
  for (const [id, isWeapon, isPatk, itemId, kindId, slot, grade, level, patk, matk] of [
    ["weapon-patk-1h", true, true, 0, 1, 7, 5, 4, 100, 0], ["weapon-matk", true, false, 0, 1, 7, 5, 4, 100, 0],
    ["weapon-bow", true, true, 0, 4, 7, 5, 4, 100, 0], ["armor", false, false, 0, 0, 0, 0, 4, 0, 0],
    ["level-0", true, true, 0, 1, 7, 5, 0, 100, 0],
  ]) {
    let bonus;
    if (level <= 0) bonus = 0;
    else if (!isWeapon) bonus = d3EnchantArmor(level);
    else if (isPatk) bonus = d3EnchantPatk(grade, d3WeaponEnchantClass(itemId, kindId, slot, patk, matk, magicSet), level);
    else bonus = d3EnchantMatk(grade, level);
    vectors.push(vec("enchant.stat_scaling", "integration-" + id, { isWeapon, isPatk, itemId, kindId, slot, grade, level, patk, matk }, { bonus }, "integer", citations, "reference_formula"));
  }
  addFile("sa-sets-enchant.json", makeFile(
    ["sa.weapon_passives", "sa.weapon_procs", "sa.attack_angle", "sets.armor_set_bonus", "enchant.stat_scaling"],
    { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison", "data_scan"], citationIds: [] },
    vectors,
  ));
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
  if (!SKIP_REGISTRY && fs.existsSync(REGISTRY_PATH)) {
    const registry = JSON.parse(fs.readFileSync(REGISTRY_PATH, "utf8"));
    registry.oracleVectorHashes = next;
    fs.writeFileSync(REGISTRY_PATH, pretty(registry));
  }
}

// ---- D6/D7 (social/events and quests/NPC/content) vector context ----
function readD67ItemIds() {
  const ids = new Set();
  for (const sub of ['Armors', 'Weapons', 'Others']) {
    const dir = path.join(REPO_ROOT, 'data/Items', sub);
    if (!fs.existsSync(dir)) continue;
    for (const name of fs.readdirSync(dir)) {
      if (!name.endsWith('.json')) continue;
      let rows; try { rows = JSON.parse(fs.readFileSync(path.join(dir, name), 'utf8')); } catch { continue; }
      if (!Array.isArray(rows)) continue;
      for (const row of rows) if (row && Number.isInteger(row.selfId)) ids.add(row.selfId);
    }
  }
  const grand = readRepoJson('data/RaidBoss/c4_grand_bosses.json');
  for (const row of grand.items || []) if (row && Number.isInteger(row.selfId)) ids.add(row.selfId);
  return ids;
}
function readD67ExtractableRows() {
  const text = fs.readFileSync(path.join(REPO_ROOT, 'data/ExtractableItems/extractable_items.csv'), 'utf8');
  const rows = [];
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;
    const fields = trimmed.split(';');
    const selfId = Number(fields[0]);
    if (!Number.isFinite(selfId)) continue;
    const groups = fields.slice(1).map((f) => {
      const parts = f.split(',').map((x) => Number(x.trim()));
      return { item: parts[0], amount: parts[1], chance: parts[2] };
    });
    rows.push({ selfId, groups });
  }
  return rows;
}
const D67_ACTIVE_SKILL_IDS = (() => {
  const raw = readRepoJson('data/Skills/Active/active.json');
  const rows = Array.isArray(raw) ? raw : (raw.rows || []);
  return new Set(rows.map((r) => Number(r.selfId ?? r.id)));
})();
const D67_CTX = {
  REPO_ROOT, JS_REF_COMMIT, readRepoJson, gitShow, loadPreCutover, assertClose, vec, makeFile, addFile, files,
  refDeathBps, refNoPenaltyReason, readItemIds: readD67ItemIds, readExtractableRows: readD67ExtractableRows, ACTIVE_SKILL_IDS: D67_ACTIVE_SKILL_IDS,
};

buildD67Vectors(D67_CTX);
buildExpAcquired();
buildLevelGap();
buildOverhit();
buildParty();
buildKillPipeline();
buildDeathExpLoss();
buildDeathNoPenalty();
buildDeathContextDerivation();
buildPkItemDrop();
buildQuest();
buildProgressionCap();
buildRatesProfile();
buildQuestAdena();
buildKarmaExpWash();
buildPvpKillTally();
buildServitorExpPenalty();
buildResurrect();
buildResurrectMassPet();
buildResurrectDeathRestoration();
buildExpTableComparison();
buildNpcComparison();
buildNpcStrongTypeHp();
buildDamageModifiers();
buildNpcTemplateContent();
buildRestartDestination();
buildMovementValidateFall();
buildHitCrit();
buildShots();
buildDropsDeepBlue();
buildDropsRoll();
buildSpoil();
buildEconomyAdenaStack();
buildWarehouse();
buildInventoryCapacity();
buildWarehouseCapacity();
buildTradeCapacity();
buildShopSell();
buildShopTax();
buildD2DataBaseline();
buildInventoryRules();
buildItemRules();
buildShopRules();
buildWarehouseEligibility();
buildTradeSettlement();
buildCraft();
buildEnchantRules();
buildStore();
buildDropInstances();
buildProgressionLevelUp();
buildExpKillEligibility();
buildExpMulApplication();
buildSpGiveSp();
buildPartyScope();
buildNpcDeathDrop();
buildQuestState();
buildQuestKillCredit();
buildQuestBeginnerPolicy();
buildQuestClanSp();
buildPetRewards();
buildPetDeathLoss();
buildEventFestival();
buildF64Rounding();
buildRngRollSemantics();
buildC4TableSchema();
buildD45({ vec, makeFile, addFile, readRepoJson, JS_REF_COMMIT, REPO_ROOT });

buildStatsBase();
buildHitLand();
buildDamageFormulas();
buildRequirements();
buildSkillReq();
buildSkillRestore();
buildSkillTargetsSummon();
buildEffects();
buildRegen();
buildWeightPenalty();
buildSaSetsEnchant();
validateGeneratedFiles();
crossCheck();
crossCheckD2DataBaseline();
crossCheckD67(D67_CTX);
crossCheckD45({ loadPreCutover, readRepoJson, assertClose, files, REPO_ROOT });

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
