#!/usr/bin/env node
/**
 * verify-base-c4.mjs — Unified Layer 1 (Base C4 Game, 0 bots) verifier CLI.
 *
 * Aggregates all 4 pillars of Layer 1 verification without requiring external
 * npm packages or bundling external formal-verification tooling:
 *   - Build & Dependency Graph: `l2-server --no-default-features` excludes all 13 bot crates
 *   - Pillar 1: Lean (`check-proofs.sh c4-spec`) & `l2-c4-conformance` report (316 rules)
 *   - Pillar 2 & 4 (Formal): External Kani (`crates/l2-c4-protocol`) & TLA+ (`formal/tla/`)
 *   - Pillar 3: Honest 8-group client-perspective subsystem registry + isolated live perf probe
 *
 * Usage:
 *   node scripts/verify-base-c4.mjs [--report] [--json] [--selftest]
 *                                   [--skip-live] [--skip-formal] [--out <file>]
 *
 * Environment overrides (no hardcoded personal or plugin paths):
 *   CARGO_BUILD_TARGET_DIR   Cargo target directory override (relative to repo root or absolute)
 *   CARGO_TARGET_DIR         Cargo target directory fallback (default: <repo>/target)
 *   FORMAL_VERIFY_SKILL_DIR  External formal-verify skill directory (unset -> SKIPPED/UNAVAILABLE)
 *   LAKE_BIN                 Lean Lake binary override (default: `lake` on PATH / ~/.elan/bin)
 *   TMPDIR                   Temp directory for probes and formal runners (default: os.tmpdir())
 *
 * Exit codes:
 *   0 = PASS (SKIPPED/UNAVAILABLE formal checks never count as FAIL or false PASS)
 *   1 = FAIL (build, bot-crate leak, conformance failure, formal FAIL, registry, or live probe)
 *   2 = invalid CLI arguments
 */

import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const THIS_FILE = fileURLToPath(import.meta.url);
const DEFAULT_REPO_ROOT = path.resolve(path.dirname(THIS_FILE), '..');
const DEFAULT_CMD_TIMEOUT_MS = 10 * 60 * 1000;

export const BOT_CRATES = Object.freeze([
  'l2-bot-ai-core',
  'l2-bot-ai-planning-core',
  'l2-bot-economy-core',
  'l2-bot-ops-core',
  'l2-bot-party-core',
  'l2-bot-policy-core',
  'l2-bot-population-core',
  'l2-bot-travel-core',
  'l2-cold-resolver-core',
  'l2-population-state-core',
  'l2-spot-eval-core',
  'l2-wish-core',
  'l2-wish-verified',
]);

export const REQUIRED_SUBSYSTEM_GROUP_IDS = Object.freeze([
  'lobby_relog_macros_shortcuts',
  'npc_dialogs_town_services',
  'combat_skills_sa_effects',
  'mob_ai_geodata_doors',
  'pets_summons_cubics',
  'economy_shops_wh_trade_craft_manor',
  'clans_wars_alliances_kh_sieges',
  'arena_olympiad_ssq_rift_fishing_epics',
]);

const VALID_SUBSYSTEM_STATUSES = new Set(['verified', 'partial', 'unchecked']);

export const BASE_C4_SUBSYSTEMS = Object.freeze([
  Object.freeze({
    id: 'lobby_relog_macros_shortcuts',
    title: 'Lobby / Relog / Macros / Shortcuts',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-no-bots-smoke.js',
      'scripts/live-exp-smoke.js',
    ]),
    openIssues: Object.freeze([]),
    gaps: Object.freeze([
      'Missing dedicated live TCP oracle for macros',
      'Missing dedicated live TCP oracle for shortcuts',
      'No full buff/cooldown/quest relogin persistence matrix',
    ]),
  }),
  Object.freeze({
    id: 'npc_dialogs_town_services',
    title: 'NPC Dialogs & Town Services',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-npc-dialog-oracle.js',
      'scripts/live-echelon2-smoke.js',
    ]),
    openIssues: Object.freeze([]),
    gaps: Object.freeze([
      'live-npc-dialog-oracle.js focuses on Giran NPCs; non-Giran town service/bypass coverage incomplete',
    ]),
  }),
  Object.freeze({
    id: 'combat_skills_sa_effects',
    title: 'Combat / Skills / SA / Effects',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-exp-smoke.js',
      'scripts/live-death-quest-smoke.js',
      'scripts/live-no-bots-smoke.js',
    ]),
    openIssues: Object.freeze([
      'TON14/L2Solo#293',
      'TON14/L2Solo#297',
      'TON14/L2Solo#298',
      'TON14/L2Solo#36',
    ]),
    gaps: Object.freeze([
      'Hot-skill heal/fear/confusion/soulshot/DoT-HoT follow-ups (TON14/L2Solo#293)',
      'Stats/posture/mid-cast mute/mid-leg speed follow-ups (TON14/L2Solo#297)',
      'Party loot modes/PartySpelled follow-ups (TON14/L2Solo#298)',
      'Paired ring/earring slot swap (TON14/L2Solo#36)',
      'Conformance unsupported: sa.weapon_procs, effect.damage_reflection, effect.expiry_persistence, damage.target_modifiers',
    ]),
  }),
  Object.freeze({
    id: 'mob_ai_geodata_doors',
    title: 'Mob AI / Geodata / Doors',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-exp-smoke.js',
    ]),
    openIssues: Object.freeze([]),
    gaps: Object.freeze([
      'Missing dedicated live TCP oracle for mob aggro/social/return AI, geodata LoS, and doors',
      'Conformance unsupported: geodata.los, geodata.barrier_siege, geodata.barrier_garden_of_eva, npc.ai.combat_loop',
    ]),
  }),
  Object.freeze({
    id: 'pets_summons_cubics',
    title: 'Pets / Summons / Cubics',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-c4-e2e-suite.js',
    ]),
    openIssues: Object.freeze([
      'TON14/L2Solo#344',
    ]),
    gaps: Object.freeze([
      'Native pet/cubic lifecycle, summon skill actions, and servitor attack mode missing (TON14/L2Solo#344)',
      'Conformance unsupported: summon.pet_cubic, summon.servitor_lifecycle',
    ]),
  }),
  Object.freeze({
    id: 'economy_shops_wh_trade_craft_manor',
    title: 'Economy / Shops / Warehouse / CWH / Trade / Private Stores / Craft / Enchant / Manor',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-party-trade-smoke.js',
      'scripts/live-echelon2-smoke.js',
      'scripts/live-c4-e2e-suite.js',
      'scripts/live-npc-dialog-oracle.js',
    ]),
    openIssues: Object.freeze([
      'TON14/L2Solo#359',
    ]),
    gaps: Object.freeze([
      'Canonical C4 item and NPC shop numeric audit open (TON14/L2Solo#359)',
      'Missing dedicated 0-bot live TCP oracle for private stores, CWH, and craft workflows',
      'Conformance unsupported: shop.castle_tax, shop.price_resolution, manor.order_and_trade',
    ]),
  }),
  Object.freeze({
    id: 'clans_wars_alliances_kh_sieges',
    title: 'Clans / Wars / Alliances / Clan Halls / Sieges',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-c4-e2e-suite.js',
      'scripts/live-echelon2-smoke.js',
    ]),
    openIssues: Object.freeze([
      'TON14/L2Solo#212',
      'TON14/L2Solo#297',
    ]),
    gaps: Object.freeze([
      'Clan Hall upgrade fees and Bless Shield MP cost typos (TON14/L2Solo#212)',
      'Missing dedicated live TCP oracle for clan_hall functions, wars, alliances, and full siege artifact capture',
      'Conformance unsupported: clan.level_up_cost, clan_hall.functions, clan_war.period_and_cooldown, alliance.management, siege.artifacts_and_capture, siege.headquarters_and_siege_skills, zone.siege_battlefield',
    ]),
  }),
  Object.freeze({
    id: 'arena_olympiad_ssq_rift_fishing_epics',
    title: 'Arena / Olympiad / Seven Signs / Rift / Fishing / Epic Bosses',
    status: 'partial',
    liveOracles: Object.freeze([
      'scripts/live-c4-e2e-suite.js',
      'scripts/live-echelon2-smoke.js',
    ]),
    openIssues: Object.freeze([]),
    gaps: Object.freeze([
      'Missing dedicated live TCP oracle for arena combat/death, full Olympiad matches, Rift runs, Fishing loop, and Epic Boss fights',
      'Conformance unsupported/not-executed: arena.giran_zone, olympiad.competition, olympiad.hero_selection_and_status, noblesse.grant_and_status, seven_signs.cycle_periods, seven_signs.dungeon_access, seven_signs.priest_blessing, seven_signs.record_item, fishing.activity, rift.passage_access, npc.grand_boss_overlay, spawn.grand_boss_respawn',
    ]),
  }),
]);

function escapeRegExp(str) {
  return str.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function fmtMs(value) {
  return typeof value === 'number' && Number.isFinite(value) ? value.toFixed(3) : 'n/a';
}

function extractSummaryLine(text, { preferError = false } = {}) {
  if (typeof text !== 'string' || text.length === 0) return null;
  const lines = text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  if (lines.length === 0) return null;
  if (!preferError) {
    for (let i = lines.length - 1; i >= 0; i -= 1) {
      if (/\bSUMMARY\b/i.test(lines[i])) return lines[i];
    }
    for (let i = lines.length - 1; i >= 0; i -= 1) {
      if (/^OK:/.test(lines[i])) return lines[i];
    }
    return lines[lines.length - 1];
  }
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    if (!/^OK:/.test(lines[i])) return lines[i];
  }
  return lines[lines.length - 1];
}

function extractErrorSummary(stderr, stdout) {
  const fromStderr = extractSummaryLine(stderr, { preferError: true });
  if (fromStderr) return fromStderr;
  return extractSummaryLine(stdout, { preferError: true });
}

export function resolveFormalSkillDir(env = process.env) {
  const configured = typeof env.FORMAL_VERIFY_SKILL_DIR === 'string'
    ? env.FORMAL_VERIFY_SKILL_DIR.trim()
    : '';
  return configured.length > 0 ? path.resolve(configured) : null;
}

export function resolveDefaultTmpBase(env = process.env) {
  const configured = typeof env.TMPDIR === 'string' ? env.TMPDIR.trim() : '';
  return configured.length > 0 ? path.resolve(configured) : os.tmpdir();
}

export function resolveLakeBin(env = process.env) {
  const raw = typeof env.LAKE_BIN === 'string' ? env.LAKE_BIN.trim() : '';
  if (raw.length === 0) return 'lake';
  return (raw.includes('/') || raw.includes(path.sep)) ? path.resolve(raw) : raw;
}

function resolveCargoTargetDir(repoRoot, env = process.env) {
  const candidates = [env.CARGO_BUILD_TARGET_DIR, env.CARGO_TARGET_DIR];
  for (const candidate of candidates) {
    if (typeof candidate === 'string' && candidate.trim().length > 0) {
      return path.resolve(repoRoot, candidate.trim());
    }
  }
  return path.join(repoRoot, 'target');
}

function buildAugmentedElanPath(env = process.env) {
  const elanBin = path.join(os.homedir(), '.elan', 'bin');
  const current = env.PATH || '';
  return current ? `${elanBin}${path.delimiter}${current}` : elanBin;
}

function ensureDir(dirPath) {
  fs.mkdirSync(dirPath, { recursive: true });
  return dirPath;
}

function safeRmDir(dirPath) {
  if (!dirPath) return;
  try {
    fs.rmSync(dirPath, { recursive: true, force: true });
  } catch {
    // Cleanup error must never mask the primary verification result.
  }
}

function listFilesRecursive(dirPath, predicate) {
  if (!fs.existsSync(dirPath)) return [];
  const results = [];
  const stack = [dirPath];
  while (stack.length > 0) {
    const current = stack.pop();
    let entries;
    try {
      entries = fs.readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const fullPath = path.join(current, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === '.lake' || entry.name === 'target' || entry.name === 'node_modules') {
          continue;
        }
        stack.push(fullPath);
      } else if (entry.isFile() && predicate(fullPath, entry.name)) {
        results.push(fullPath);
      }
    }
  }
  return results.sort();
}

/**
 * Pure helper: checks `cargo tree` output for `l2-server` root presence and
 * verifies none of the 13 bot crates appear as package identifiers.
 * Strips parenthesized path/feature annotations before matching so a worktree
 * directory name cannot cause false positives.
 */
export function checkBotCrateExclusion(treeOutput) {
  if (typeof treeOutput !== 'string') {
    return {
      ok: false,
      leakedCrates: [],
      checkedCrates: [...BOT_CRATES],
      error: 'treeOutput must be a string',
    };
  }
  const sanitized = treeOutput
    .split(/\r?\n/)
    .map((line) => line.replace(/\([^)]*\)/g, ''))
    .join('\n');

  if (!/(?<![A-Za-z0-9_-])l2-server(?![A-Za-z0-9_-])/.test(sanitized)) {
    return {
      ok: false,
      leakedCrates: [],
      checkedCrates: [...BOT_CRATES],
      error: 'cargo tree output did not contain l2-server',
    };
  }

  const leakedCrates = [];
  for (const crate of BOT_CRATES) {
    const re = new RegExp(`(?<![A-Za-z0-9_-])${escapeRegExp(crate)}(?![A-Za-z0-9_-])`);
    if (re.test(sanitized)) {
      leakedCrates.push(crate);
    }
  }
  return {
    ok: leakedCrates.length === 0,
    leakedCrates,
    checkedCrates: [...BOT_CRATES],
    error: leakedCrates.length === 0 ? null : `Bot crate(s) leaked: ${leakedCrates.join(', ')}`,
  };
}

/**
 * Pure helper: parses and strictly validates `verification/c4/conformance/conformance-report.json`.
 *
 * By default `ok` reflects structural integrity and the blocking conformance gate
 * (`summary.blocking`), matching `c4-conformance.yml` (advisory failures never fail CI).
 * Pass `{ failOnAdvisoryFailure: true }` to treat any `fail > 0` as `ok: false`.
 */
export function parseConformanceReport(reportJson, { failOnAdvisoryFailure = false } = {}) {
  const errors = [];
  if (!reportJson || typeof reportJson !== 'object' || Array.isArray(reportJson)) {
    return { ok: false, errors: ['conformance report must be an object'], blockingPass: false };
  }
  const summaryRules = reportJson.summary?.rules;
  if (!summaryRules || typeof summaryRules !== 'object' || !Number.isInteger(summaryRules.total)) {
    return {
      ok: false,
      errors: ['conformance report missing summary.rules.total integer'],
      blockingPass: false,
    };
  }
  if (!Array.isArray(reportJson.rules)) {
    return {
      ok: false,
      errors: ['conformance report missing rules array'],
      blockingPass: false,
    };
  }

  const total = summaryRules.total;
  const seenRuleIds = new Set();
  const duplicateRuleIds = [];
  const failedRules = [];
  const unsupportedRules = [];
  const notExecutedRules = [];
  let pass = 0;
  let fail = 0;
  let unsupportedCount = 0;
  let notExecutedCount = 0;

  for (const rule of reportJson.rules) {
    if (!rule || typeof rule !== 'object') {
      errors.push('rules array contains non-object entry');
      continue;
    }
    const id = typeof rule.ruleId === 'string' && rule.ruleId.length > 0
      ? rule.ruleId
      : (typeof rule.id === 'string' && rule.id.length > 0 ? rule.id : null);
    if (!id) {
      errors.push('rule entry missing ruleId');
      continue;
    }
    if (seenRuleIds.has(id)) {
      duplicateRuleIds.push(id);
      continue;
    }
    seenRuleIds.add(id);

    switch (rule.status) {
      case 'pass':
        pass += 1;
        break;
      case 'fail':
        fail += 1;
        failedRules.push(id);
        break;
      case 'unsupported':
        unsupportedCount += 1;
        unsupportedRules.push(id);
        break;
      case 'not-executed':
        notExecutedCount += 1;
        notExecutedRules.push(id);
        break;
      default:
        errors.push(`unexpected rule status for ${id}: ${String(rule.status)}`);
        break;
    }
  }

  if (duplicateRuleIds.length > 0) {
    errors.push(`duplicate ruleId(s): ${[...new Set(duplicateRuleIds)].sort().join(', ')}`);
  }

  failedRules.sort();
  unsupportedRules.sort();
  notExecutedRules.sort();

  if (total <= 0) {
    errors.push('summary.rules.total must be > 0');
  }
  if (reportJson.rules.length !== total) {
    errors.push(`rules.length (${reportJson.rules.length}) != summary.rules.total (${total})`);
  }
  if (pass + fail + unsupportedCount + notExecutedCount !== total) {
    errors.push(
      `status sum (${pass + fail + unsupportedCount + notExecutedCount}) != total (${total})`,
    );
  }

  const byStatus = summaryRules.byStatus;
  if (!byStatus || typeof byStatus !== 'object' || Array.isArray(byStatus)) {
    errors.push('conformance report missing summary.rules.byStatus object');
  } else {
    const checks = [
      ['pass', pass],
      ['fail', fail],
      ['unsupported', unsupportedCount],
      ['not-executed', notExecutedCount],
    ];
    for (const [key, actual] of checks) {
      if (!Number.isInteger(byStatus[key])) {
        errors.push(`summary.rules.byStatus.${key} must be an integer`);
      } else if (byStatus[key] !== actual) {
        errors.push(`summary.rules.byStatus.${key} (${byStatus[key]}) != counted (${actual})`);
      }
    }
  }

  if (failOnAdvisoryFailure && fail > 0) {
    errors.push(`conformance report has ${fail} failing rule(s)`);
  }

  const blocking = reportJson.summary?.blocking;
  let blockingPass = false;
  if (!blocking || typeof blocking !== 'object' || Array.isArray(blocking)) {
    errors.push('conformance report missing summary.blocking object');
  } else {
    const blockingErrors = [];
    if (blocking.configured !== true) {
      blockingErrors.push(`summary.blocking.configured must be true, got ${String(blocking.configured)}`);
    }
    if (typeof blocking.status !== 'string' || blocking.status.length === 0) {
      blockingErrors.push('summary.blocking.status must be a non-empty string');
    } else if (blocking.status !== 'pass') {
      blockingErrors.push(`summary.blocking.status must be "pass", got ${JSON.stringify(blocking.status)}`);
    }
    if (typeof blocking.existingTestsPass !== 'boolean') {
      blockingErrors.push('summary.blocking.existingTestsPass must be a boolean');
    } else if (blocking.existingTestsPass !== true) {
      blockingErrors.push('summary.blocking.existingTestsPass must be true');
    }
    if (!Number.isInteger(blocking.violations)) {
      blockingErrors.push('summary.blocking.violations must be an integer');
    } else if (blocking.violations !== 0) {
      blockingErrors.push(`summary.blocking.violations must be 0, got ${blocking.violations}`);
    }
    if (blockingErrors.length === 0) {
      blockingPass = true;
    } else {
      errors.push(...blockingErrors);
    }
  }

  const rw = blocking?.runtimeWiring ?? {};
  const runtimeWiring = {
    total: Number.isInteger(rw.total) ? rw.total : 0,
    runtimeWired: Number.isInteger(rw.runtimeWired) ? rw.runtimeWired : 0,
    coreOnly: Number.isInteger(rw.coreOnly) ? rw.coreOnly : 0,
    dataOnly: Number.isInteger(rw.dataOnly) ? rw.dataOnly : 0,
  };

  return {
    ok: errors.length === 0,
    errors,
    total,
    pass,
    fail,
    advisoryOk: fail === 0,
    advisoryFailures: fail,
    failedRules,
    unsupportedCount,
    notExecutedCount,
    unsupportedRules,
    notExecutedRules,
    blockingPass,
    blockingRules: Number.isInteger(blocking?.rules) ? blocking.rules : 0,
    runtimeWiring,
    unionCoveragePct: typeof reportJson.summary?.oracleVectors?.coverage?.combinedLowerBoundPct === 'number'
      ? reportJson.summary.oracleVectors.coverage.combinedLowerBoundPct
      : null,
  };
}

/**
 * Pure helper: normalizes external formal verifier status so missing tools,
 * disabled runs, or exit code 3 ALWAYS yield `SKIPPED/UNAVAILABLE` (never `PASS`).
 */
export function evaluateFormalStatus({
  name,
  skillDirExists = false,
  missingSkillReason = 'Set FORMAL_VERIFY_SKILL_DIR to run external Kani/TLA+ verification',
  scriptsPresent = false,
  skipFormal = false,
  targetFound = true,
  targetReason = null,
  runResult = null,
}) {
  const base = { name, summary: null, exitCode: null };
  if (skipFormal) {
    return { ...base, status: 'SKIPPED/UNAVAILABLE', reason: 'Skipped via --skip-formal' };
  }
  if (!skillDirExists) {
    return { ...base, status: 'SKIPPED/UNAVAILABLE', reason: missingSkillReason };
  }
  if (!scriptsPresent) {
    return { ...base, status: 'SKIPPED/UNAVAILABLE', reason: 'Required formal-verify runner script missing' };
  }
  if (!targetFound) {
    return {
      ...base,
      status: 'SKIPPED/UNAVAILABLE',
      reason: targetReason || 'No matching harnesses or matrices found',
    };
  }
  if (!runResult || typeof runResult.exitCode !== 'number') {
    return { ...base, status: 'SKIPPED/UNAVAILABLE', reason: 'Formal runner did not execute' };
  }

  if (runResult.exitCode === 3) {
    const reason = extractErrorSummary(runResult.stderr, runResult.stdout);
    return {
      name,
      status: 'SKIPPED/UNAVAILABLE',
      reason: reason || 'Tool unavailable (exit 3)',
      summary: reason,
      exitCode: 3,
    };
  }
  if (runResult.exitCode === 0) {
    const combined = [runResult.stdout || '', runResult.stderr || ''].filter(Boolean).join('\n');
    const summary = extractSummaryLine(combined);
    return {
      name,
      status: 'PASS',
      reason: summary || 'Passed',
      summary,
      exitCode: 0,
    };
  }
  const errorSummary = extractErrorSummary(runResult.stderr, runResult.stdout);
  return {
    name,
    status: 'FAIL',
    reason: errorSummary || `Runner exited with code ${runResult.exitCode}`,
    summary: errorSummary,
    exitCode: runResult.exitCode,
  };
}

/**
 * Pure helper: validates the 8-group Base C4 subsystem registry and asserts
 * every declared live oracle script exists on disk under `repoRoot`.
 */
export function validateSubsystemRegistry(registry, repoRoot) {
  const errors = [];
  if (!Array.isArray(registry)) {
    return {
      ok: false,
      errors: ['subsystem registry must be an array'],
      counts: { total: 0, verified: 0, partial: 0, unchecked: 0 },
    };
  }

  const seenIds = new Set();
  const counts = { total: registry.length, verified: 0, partial: 0, unchecked: 0 };

  for (const entry of registry) {
    if (!entry || typeof entry !== 'object') {
      errors.push('registry entry must be an object');
      continue;
    }
    if (typeof entry.id !== 'string' || entry.id.length === 0) {
      errors.push('registry entry missing id');
      continue;
    }
    if (seenIds.has(entry.id)) {
      errors.push(`duplicate subsystem group id: ${entry.id}`);
    }
    seenIds.add(entry.id);

    if (typeof entry.title !== 'string' || entry.title.trim().length === 0) {
      errors.push(`subsystem ${entry.id} missing title`);
    }
    if (!VALID_SUBSYSTEM_STATUSES.has(entry.status)) {
      errors.push(`subsystem ${entry.id} has invalid status: ${String(entry.status)}`);
    } else {
      counts[entry.status] += 1;
    }
    if (!Array.isArray(entry.gaps)) {
      errors.push(`subsystem ${entry.id} gaps must be an array`);
    }
    if (!Array.isArray(entry.openIssues)) {
      errors.push(`subsystem ${entry.id} openIssues must be an array`);
    }
    if (!Array.isArray(entry.liveOracles)) {
      errors.push(`subsystem ${entry.id} liveOracles must be an array`);
    } else {
      for (const scriptPath of entry.liveOracles) {
        if (typeof scriptPath !== 'string' || scriptPath.length === 0) {
          errors.push(`subsystem ${entry.id} contains empty liveOracles entry`);
          continue;
        }
        const resolved = path.join(repoRoot, scriptPath);
        if (!fs.existsSync(resolved)) {
          errors.push(`subsystem ${entry.id} references missing script: ${scriptPath}`);
        }
      }
    }
  }

  for (const reqId of REQUIRED_SUBSYSTEM_GROUP_IDS) {
    if (!seenIds.has(reqId)) {
      errors.push(`missing required subsystem group: ${reqId}`);
    }
  }

  return { ok: errors.length === 0, errors, counts };
}

/**
 * Pure helper: validates a live `/observer/api/perf` snapshot from a 0-bot server.
 */
export function validatePerfSnapshot(snapshot) {
  const errors = [];
  if (!snapshot || typeof snapshot !== 'object' || Array.isArray(snapshot)) {
    return { ok: false, errors: ['perf snapshot must be an object'], metrics: null };
  }
  const subsystems = snapshot.subsystems;
  if (!subsystems || typeof subsystems !== 'object' || Array.isArray(subsystems)) {
    return { ok: false, errors: ['perf snapshot missing subsystems object'], metrics: null };
  }

  if (typeof snapshot.botsEnabled !== 'boolean' || snapshot.botsEnabled !== false) {
    errors.push(`botsEnabled must be boolean false in Layer 1 probe, got ${String(snapshot.botsEnabled)}`);
  }

  const bots = subsystems.bots;
  if (!bots || typeof bots !== 'object' || !Number.isInteger(bots.count)) {
    errors.push('subsystems.bots.count must be an integer');
  } else if (bots.count !== 0) {
    errors.push(`subsystems.bots.count must be 0 in Layer 1 probe, got ${bots.count}`);
  }

  const tickTotal = subsystems.tick_total;
  if (!tickTotal || typeof tickTotal !== 'object' || !Number.isInteger(tickTotal.count)) {
    errors.push('subsystems.tick_total.count must be an integer');
  } else if (tickTotal.count <= 0) {
    errors.push(`subsystems.tick_total.count must be > 0, got ${tickTotal.count}`);
  }

  const latencyFields = ['avg_ms', 'p95_ms', 'max_ms'];
  for (const field of latencyFields) {
    const val = tickTotal?.[field];
    if (typeof val !== 'number' || !Number.isFinite(val) || val < 0) {
      errors.push(`subsystems.tick_total.${field} must be a finite non-negative number, got ${String(val)}`);
    }
  }

  const metrics = {
    tickCount: Number.isInteger(tickTotal?.count) ? tickTotal.count : null,
    avgMs: typeof tickTotal?.avg_ms === 'number' && Number.isFinite(tickTotal.avg_ms) ? tickTotal.avg_ms : null,
    p95Ms: typeof tickTotal?.p95_ms === 'number' && Number.isFinite(tickTotal.p95_ms) ? tickTotal.p95_ms : null,
    maxMs: typeof tickTotal?.max_ms === 'number' && Number.isFinite(tickTotal.max_ms) ? tickTotal.max_ms : null,
    botsCount: Number.isInteger(bots?.count) ? bots.count : null,
    slowTicks: Number.isInteger(snapshot.slowTicks) ? snapshot.slowTicks : null,
    tickHz: Number.isInteger(snapshot.tickHz) ? snapshot.tickHz : null,
    botsEnabled: typeof snapshot.botsEnabled === 'boolean' ? snapshot.botsEnabled : null,
  };

  return { ok: errors.length === 0, errors, metrics };
}

export function parseArgs(argv) {
  const opts = {
    mode: 'report',
    json: false,
    selftest: false,
    skipLive: false,
    skipFormal: false,
    out: null,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--report') {
      opts.mode = 'report';
    } else if (arg === '--json') {
      opts.json = true;
    } else if (arg === '--selftest') {
      opts.selftest = true;
    } else if (arg === '--skip-live') {
      opts.skipLive = true;
    } else if (arg === '--skip-formal') {
      opts.skipFormal = true;
    } else if (arg === '--out') {
      if (i + 1 >= argv.length) {
        throw new Error('Missing file path for --out');
      }
      i += 1;
      if (argv[i].trim().length === 0) {
        throw new Error('Empty file path for --out');
      }
      opts.out = path.resolve(argv[i]);
    } else if (arg === '-h' || arg === '--help') {
      opts.help = true;
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }
  return opts;
}

function runCommandSync(cmd, args, { cwd, env, timeoutMs = DEFAULT_CMD_TIMEOUT_MS } = {}) {
  const res = spawnSync(cmd, args, {
    cwd,
    env,
    encoding: 'utf8',
    timeout: timeoutMs,
    maxBuffer: 32 * 1024 * 1024,
  });
  const signalNote = res.signal ? `terminated by signal ${res.signal}` : '';
  const errorNote = res.error ? String(res.error.message || res.error) : '';
  const extraStderr = [signalNote, errorNote].filter(Boolean).join('; ');
  const stderr = [res.stderr || '', extraStderr].filter(Boolean).join('\n');
  let exitCode = 1;
  if (typeof res.status === 'number') {
    exitCode = res.status;
  } else if (res.error?.code === 'ENOENT') {
    exitCode = 127;
  }
  return {
    exitCode,
    signal: res.signal || null,
    stdout: res.stdout || '',
    stderr,
  };
}

function commandExists(cmd, env = process.env) {
  const res = spawnSync(cmd, ['--version'], {
    env,
    encoding: 'utf8',
    stdio: 'ignore',
  });
  return !res.error && res.status === 0;
}

function runBuildAndTree({ repoRoot, release }) {
  const targetDir = resolveCargoTargetDir(repoRoot, process.env);
  const profileDir = release ? 'release' : 'debug';
  const binaryPath = path.join(targetDir, profileDir, process.platform === 'win32' ? 'l2-server.exe' : 'l2-server');

  const buildArgs = ['build', '-p', 'l2-server', '--no-default-features', '--locked'];
  if (release) buildArgs.push('--release');

  const startMs = Date.now();
  const buildRes = runCommandSync('cargo', buildArgs, { cwd: repoRoot, env: process.env });
  const buildDurationMs = Date.now() - startMs;

  if (buildRes.exitCode !== 0) {
    return {
      status: 'FAIL',
      buildOk: false,
      buildArgs,
      buildDurationMs,
      binaryPath,
      botCrateCheck: { ok: false, leakedCrates: [], checkedCrates: [...BOT_CRATES] },
      error: extractErrorSummary(buildRes.stderr, buildRes.stdout) || `cargo build failed (${buildRes.exitCode})`,
    };
  }

  const treeArgs = ['tree', '-p', 'l2-server', '--no-default-features', '--locked'];
  const treeRes = runCommandSync('cargo', treeArgs, { cwd: repoRoot, env: process.env });
  if (treeRes.exitCode !== 0) {
    return {
      status: 'FAIL',
      buildOk: true,
      buildArgs,
      buildDurationMs,
      binaryPath,
      botCrateCheck: { ok: false, leakedCrates: [], checkedCrates: [...BOT_CRATES] },
      error: extractErrorSummary(treeRes.stderr, treeRes.stdout) || `cargo tree failed (${treeRes.exitCode})`,
    };
  }

  const botCrateCheck = checkBotCrateExclusion(treeRes.stdout);
  return {
    status: botCrateCheck.ok ? 'PASS' : 'FAIL',
    buildOk: true,
    buildArgs,
    buildDurationMs,
    binaryPath,
    botCrateCheck,
    error: botCrateCheck.ok ? null : (botCrateCheck.error || `Bot crate(s) leaked: ${botCrateCheck.leakedCrates.join(', ')}`),
  };
}

function runPillar1({ repoRoot, skipFormal }) {
  const reportPath = path.join(repoRoot, 'verification', 'c4', 'conformance', 'conformance-report.json');
  let conformance;
  try {
    const raw = JSON.parse(fs.readFileSync(reportPath, 'utf8'));
    conformance = parseConformanceReport(raw);
  } catch (err) {
    conformance = {
      ok: false,
      errors: [`Failed to read ${path.relative(repoRoot, reportPath)}: ${err.message}`],
      blockingPass: false,
    };
  }

  let lean;
  if (skipFormal) {
    lean = evaluateFormalStatus({ name: 'lean-c4-spec', skipFormal: true });
  } else {
    const leanEnv = { ...process.env, PATH: buildAugmentedElanPath(process.env) };
    const lakeBin = resolveLakeBin(process.env);
    leanEnv.LAKE_BIN = lakeBin;
    const hasLake = commandExists(lakeBin, leanEnv);
    const scriptPath = path.join(repoRoot, 'verification', 'check-proofs.sh');
    if (!hasLake) {
      lean = {
        name: 'lean-c4-spec',
        status: 'SKIPPED/UNAVAILABLE',
        reason: `${lakeBin} not found on PATH or ~/.elan/bin`,
        summary: null,
        exitCode: null,
      };
    } else if (!fs.existsSync(scriptPath)) {
      lean = {
        name: 'lean-c4-spec',
        status: 'SKIPPED/UNAVAILABLE',
        reason: 'verification/check-proofs.sh not found',
        summary: null,
        exitCode: null,
      };
    } else {
      const tmpDir = resolveDefaultTmpBase(process.env);
      try {
        ensureDir(tmpDir);
        leanEnv.TMPDIR = tmpDir;
        const res = runCommandSync('bash', ['verification/check-proofs.sh', 'c4-spec'], {
          cwd: repoRoot,
          env: leanEnv,
        });
        lean = evaluateFormalStatus({
          name: 'lean-c4-spec',
          skillDirExists: true,
          scriptsPresent: true,
          skipFormal: false,
          targetFound: true,
          runResult: res,
        });
      } catch (err) {
        lean = {
          name: 'lean-c4-spec',
          status: 'FAIL',
          reason: `Failed to prepare TMPDIR (${tmpDir}): ${err.message}`,
          summary: null,
          exitCode: null,
        };
      }
    }
  }

  const status = !conformance.ok || lean.status === 'FAIL' ? 'FAIL' : 'PASS';
  return { status, conformance, lean };
}

function runFormalChecks({ repoRoot, skipFormal }) {
  const skillDir = resolveFormalSkillDir(process.env);
  const skillDirExists = skillDir !== null && fs.existsSync(skillDir);
  const missingSkillReason = skillDir === null
    ? 'Set FORMAL_VERIFY_SKILL_DIR to run external Kani/TLA+ verification'
    : `FORMAL_VERIFY_SKILL_DIR does not exist: ${skillDir}`;
  const kaniScript = skillDir ? path.join(skillDir, 'scripts', 'kani-check.sh') : null;
  const tlcScript = skillDir ? path.join(skillDir, 'scripts', 'tlc-matrix.sh') : null;
  const mutateScript = skillDir ? path.join(skillDir, 'scripts', 'mutate.py') : null;
  const kaniScriptExists = kaniScript !== null && fs.existsSync(kaniScript);
  const tlcScriptExists = tlcScript !== null && fs.existsSync(tlcScript);
  const mutateScriptExists = mutateScript !== null && fs.existsSync(mutateScript);

  const protoSrcDir = path.join(repoRoot, 'crates', 'l2-c4-protocol', 'src');
  const protoRsFiles = listFilesRecursive(protoSrcDir, (_full, name) => name.endsWith('.rs'));
  const hasKaniHarness = protoRsFiles.some((filePath) => {
    try {
      const content = fs.readFileSync(filePath, 'utf8');
      return content.includes('#[cfg(kani)]') || content.includes('kani::proof');
    } catch {
      return false;
    }
  });
  const kaniMutations = listFilesRecursive(protoSrcDir, (_full, name) => name.endsWith('.mutations'));

  const tlaDir = path.join(repoRoot, 'formal', 'tla');
  const tlaMatrices = listFilesRecursive(tlaDir, (_full, name) => name.endsWith('.matrix'));
  const tlaMutations = listFilesRecursive(tlaDir, (_full, name) => name.endsWith('.mutations'));

  const tmpDir = resolveDefaultTmpBase(process.env);
  const runnerEnv = { ...process.env, TMPDIR: tmpDir };
  const hasPython3 = mutateScriptExists && commandExists('python3', runnerEnv);
  const willSpawn = !skipFormal && skillDirExists
    && ((kaniScriptExists && hasKaniHarness)
      || (hasPython3 && kaniMutations.length > 0)
      || (tlcScriptExists && tlaMatrices.length > 0)
      || (hasPython3 && tlaMutations.length > 0));
  if (willSpawn) {
    try {
      ensureDir(tmpDir);
    } catch (err) {
      const failItem = (name) => ({
        name,
        status: 'FAIL',
        reason: `Failed to prepare TMPDIR (${tmpDir}): ${err.message}`,
        summary: null,
        exitCode: null,
      });
      return {
        status: 'FAIL',
        runnerConfigured: skillDirExists,
        discovered: {
          hasKaniHarness,
          kaniMutations: kaniMutations.map((f) => path.relative(repoRoot, f)),
          tlaMatrices: tlaMatrices.map((f) => path.relative(repoRoot, f)),
          tlaMutations: tlaMutations.map((f) => path.relative(repoRoot, f)),
        },
        kani: [failItem('kani:crates/l2-c4-protocol')],
        tla: [failItem('tla:formal/tla')],
      };
    }
  }

  let kaniCheck;
  if (skipFormal || !skillDirExists || !kaniScriptExists || !hasKaniHarness) {
    kaniCheck = evaluateFormalStatus({
      name: 'kani:crates/l2-c4-protocol',
      skillDirExists,
      missingSkillReason,
      scriptsPresent: kaniScriptExists,
      skipFormal,
      targetFound: hasKaniHarness,
      targetReason: 'No #[cfg(kani)] harnesses found in crates/l2-c4-protocol/src',
    });
  } else {
    const res = runCommandSync('bash', [kaniScript, 'crates/l2-c4-protocol'], {
      cwd: repoRoot,
      env: runnerEnv,
    });
    kaniCheck = evaluateFormalStatus({
      name: 'kani:crates/l2-c4-protocol',
      skillDirExists,
      missingSkillReason,
      scriptsPresent: true,
      skipFormal: false,
      targetFound: true,
      runResult: res,
    });
  }

  const kaniMutationResults = [];
  if (kaniMutations.length === 0) {
    kaniMutationResults.push(evaluateFormalStatus({
      name: 'kani-mutations:crates/l2-c4-protocol',
      skillDirExists,
      missingSkillReason,
      scriptsPresent: mutateScriptExists,
      skipFormal,
      targetFound: false,
      targetReason: 'No *.mutations files found in crates/l2-c4-protocol/src',
    }));
  } else {
    for (const mutFile of kaniMutations) {
      const rel = path.relative(repoRoot, mutFile);
      if (skipFormal || !skillDirExists || !mutateScriptExists || !hasPython3) {
        kaniMutationResults.push(evaluateFormalStatus({
          name: `kani-mutations:${rel}`,
          skillDirExists,
          missingSkillReason,
          scriptsPresent: mutateScriptExists,
          skipFormal,
          targetFound: hasPython3,
          targetReason: 'python3 not available on PATH for mutate.py',
        }));
      } else {
        const res = runCommandSync('python3', [mutateScript, mutFile], {
          cwd: repoRoot,
          env: runnerEnv,
        });
        kaniMutationResults.push(evaluateFormalStatus({
          name: `kani-mutations:${rel}`,
          skillDirExists,
          missingSkillReason,
          scriptsPresent: true,
          skipFormal: false,
          targetFound: true,
          runResult: res,
        }));
      }
    }
  }

  const tlcResults = [];
  if (tlaMatrices.length === 0) {
    tlcResults.push(evaluateFormalStatus({
      name: 'tla:formal/tla',
      skillDirExists,
      missingSkillReason,
      scriptsPresent: tlcScriptExists,
      skipFormal,
      targetFound: false,
      targetReason: 'No *.matrix files found in formal/tla',
    }));
  } else {
    for (const matrixFile of tlaMatrices) {
      const rel = path.relative(repoRoot, matrixFile);
      if (skipFormal || !skillDirExists || !tlcScriptExists) {
        tlcResults.push(evaluateFormalStatus({
          name: `tla:${rel}`,
          skillDirExists,
          missingSkillReason,
          scriptsPresent: tlcScriptExists,
          skipFormal,
          targetFound: true,
        }));
      } else {
        const res = runCommandSync('bash', [tlcScript, matrixFile], {
          cwd: repoRoot,
          env: runnerEnv,
        });
        tlcResults.push(evaluateFormalStatus({
          name: `tla:${rel}`,
          skillDirExists,
          missingSkillReason,
          scriptsPresent: true,
          skipFormal: false,
          targetFound: true,
          runResult: res,
        }));
      }
    }
  }

  const tlaMutationResults = [];
  if (tlaMutations.length === 0) {
    tlaMutationResults.push(evaluateFormalStatus({
      name: 'tla-mutations:formal/tla',
      skillDirExists,
      missingSkillReason,
      scriptsPresent: mutateScriptExists,
      skipFormal,
      targetFound: false,
      targetReason: 'No *.mutations files found in formal/tla',
    }));
  } else {
    for (const mutFile of tlaMutations) {
      const rel = path.relative(repoRoot, mutFile);
      if (skipFormal || !skillDirExists || !mutateScriptExists || !hasPython3) {
        tlaMutationResults.push(evaluateFormalStatus({
          name: `tla-mutations:${rel}`,
          skillDirExists,
          missingSkillReason,
          scriptsPresent: mutateScriptExists,
          skipFormal,
          targetFound: hasPython3,
          targetReason: 'python3 not available on PATH for mutate.py',
        }));
      } else {
        const res = runCommandSync('python3', [mutateScript, mutFile], {
          cwd: repoRoot,
          env: runnerEnv,
        });
        tlaMutationResults.push(evaluateFormalStatus({
          name: `tla-mutations:${rel}`,
          skillDirExists,
          missingSkillReason,
          scriptsPresent: true,
          skipFormal: false,
          targetFound: true,
          runResult: res,
        }));
      }
    }
  }

  const allChecks = [kaniCheck, ...kaniMutationResults, ...tlcResults, ...tlaMutationResults];
  let status;
  if (allChecks.some((c) => c.status === 'FAIL')) {
    status = 'FAIL';
  } else if (allChecks.every((c) => c.status === 'PASS')) {
    status = 'PASS';
  } else {
    status = 'SKIPPED/UNAVAILABLE';
  }

  return {
    status,
    runnerConfigured: skillDirExists,
    discovered: {
      hasKaniHarness,
      kaniMutations: kaniMutations.map((f) => path.relative(repoRoot, f)),
      tlaMatrices: tlaMatrices.map((f) => path.relative(repoRoot, f)),
      tlaMutations: tlaMutations.map((f) => path.relative(repoRoot, f)),
    },
    kani: [kaniCheck, ...kaniMutationResults],
    tla: [...tlcResults, ...tlaMutationResults],
  };
}

async function waitForReadyFile(proc, readyFile, getState, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const state = getState();
    if (state.spawnError) {
      throw new Error(`Failed to spawn l2-server: ${state.spawnError.message || String(state.spawnError)}`);
    }
    if (proc.exitCode !== null || proc.signalCode !== null) {
      throw new Error(
        `l2-server exited early (code=${String(proc.exitCode)} signal=${String(proc.signalCode)}): ${state.logTail}`,
      );
    }
    let parsed = null;
    try {
      parsed = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
    } catch {
      // Server still booting and has not written ready.json yet.
    }
    if (parsed && typeof parsed === 'object') {
      if (Object.prototype.hasOwnProperty.call(parsed, 'observerPort') && parsed.observerPort === null) {
        throw new Error(`ready.json reported observerPort=null (observer disabled or bind failed): ${state.logTail}`);
      }
      if (
        Number.isInteger(parsed.authPort) && parsed.authPort > 0
        && Number.isInteger(parsed.gamePort) && parsed.gamePort > 0
        && Number.isInteger(parsed.observerPort) && parsed.observerPort > 0
      ) {
        return parsed;
      }
    }
    await sleep(100);
  }
  throw new Error(`Timed out waiting for ready.json after ${timeoutMs}ms: ${getState().logTail}`);
}

async function waitForChildExit(proc, timeoutMs) {
  if (!proc || proc.exitCode !== null || proc.signalCode !== null) return true;
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      proc.removeListener('exit', onExit);
      resolve(false);
    }, timeoutMs);
    function onExit() {
      clearTimeout(timer);
      resolve(true);
    }
    proc.once('exit', onExit);
  });
}

async function runIsolatedPerfProbe({ repoRoot, binaryPath, observeMs = 3500 }) {
  if (!fs.existsSync(binaryPath)) {
    return {
      status: 'FAIL',
      errors: [`l2-server binary not found at ${binaryPath}`],
      metrics: null,
    };
  }

  let tmpDir = null;
  let child = null;
  let spawnError = null;
  let cleanupPromise = null;
  let pendingSignalExitCode = null;
  let logBuf = '';

  const unregisterSignals = () => {
    process.off('SIGINT', onSigInt);
    process.off('SIGTERM', onSigTerm);
  };

  const cleanup = (reason) => {
    if (cleanupPromise) return cleanupPromise;
    cleanupPromise = (async () => {
      if (child && child.exitCode === null && child.signalCode === null) {
        try {
          child.stdin?.end();
        } catch {
          // Ignore broken pipe on already-exited child.
        }
        if (reason === 'signal') {
          try { child.kill('SIGTERM'); } catch { /* ignore */ }
        }
        let exited = await waitForChildExit(child, 5000);
        if (!exited && reason !== 'signal') {
          try { child.kill('SIGTERM'); } catch { /* ignore */ }
          exited = await waitForChildExit(child, 3000);
        }
        if (!exited) {
          try { child.kill('SIGKILL'); } catch { /* ignore */ }
          await waitForChildExit(child, 2000);
        }
      }
      safeRmDir(tmpDir);
      unregisterSignals();
    })();
    return cleanupPromise;
  };

  const onSignal = (sig) => {
    const exitCode = sig === 'SIGINT' ? 130 : 143;
    if (pendingSignalExitCode !== null) {
      try { child?.kill('SIGKILL'); } catch { /* ignore */ }
      safeRmDir(tmpDir);
      process.exit(exitCode);
    }
    pendingSignalExitCode = exitCode;
    if (child && child.exitCode === null && child.signalCode === null) {
      try { child.kill('SIGTERM'); } catch { /* ignore */ }
    }
    cleanup('signal').finally(() => {
      process.exit(exitCode);
    });
  };
  const onSigInt = () => onSignal('SIGINT');
  const onSigTerm = () => onSignal('SIGTERM');

  process.on('SIGINT', onSigInt);
  process.on('SIGTERM', onSigTerm);

  const appendLog = (chunk) => {
    logBuf += chunk.toString('utf8');
    if (logBuf.length > 8192) logBuf = logBuf.slice(-8192);
  };

  try {
    const tmpBase = ensureDir(resolveDefaultTmpBase(process.env));
    tmpDir = fs.mkdtempSync(path.join(tmpBase, 'l2-verify-base-c4-'));
    const iniPath = path.join(tmpDir, 'base-c4.ini');
    const dbPath = path.join(tmpDir, 'world.sqlite');
    const readyFile = path.join(tmpDir, 'ready.json');

    const iniContent = [
      '[WorldObserver]',
      'enabled = true',
      'hostname = 127.0.0.1',
      'port = 0',
      '',
      '[BotPopulation]',
      'enabled = false',
      'backgroundResolverEnabled = false',
      'backgroundPartyEnabled = false',
      'opportunisticRaidsEnabled = false',
      'starterBotsPerRace = 0',
      'maxPlayingPopulation = 0',
      'maxBots = 0',
      'generatedColdBatchSize = 0',
      'activationRadius = 0',
      '',
      '[ClanSimulation]',
      'enabled = false',
      '',
      '[ClanWars]',
      'enabled = false',
      '',
      '[Sieges]',
      'enabled = false',
      'botSieges = false',
      '',
      '[SevenSigns]',
      'botParticipation = false',
      '',
    ].join('\n');
    fs.writeFileSync(iniPath, iniContent, 'utf8');

    const childEnv = {
      ...process.env,
      L2NODE_CONFIG_FILE: iniPath,
      L2NODE_SHARED_CONFIG_FILE: '',
    };
    delete childEnv.L2NODE_WORLD_TIME_SCALE;

    child = spawn(
      binaryPath,
      [
        '--config', iniPath,
        '--data-dir', 'data',
        '--db-path', dbPath,
        '--auth-port', '0',
        '--game-port', '0',
        '--observer-port', '0',
        '--ready-file', readyFile,
        '--exit-on-stdin-eof',
      ],
      {
        cwd: repoRoot,
        stdio: ['pipe', 'pipe', 'pipe'],
        env: childEnv,
      },
    );
    child.on('error', (err) => {
      spawnError = err;
    });
    child.stdin?.on('error', () => {
      // Ignore EPIPE / broken pipe when child exits early.
    });
    child.stdout?.on('data', appendLog);
    child.stderr?.on('data', appendLog);

    const ready = await waitForReadyFile(
      child,
      readyFile,
      () => ({ spawnError, logTail: logBuf.slice(-1200) }),
    );
    await sleep(observeMs);

    const url = `http://127.0.0.1:${ready.observerPort}/observer/api/perf`;
    const response = await fetch(url, { signal: AbortSignal.timeout(5000) });
    if (!response.ok) {
      return {
        status: 'FAIL',
        errors: [`GET /observer/api/perf returned HTTP ${response.status}`],
        metrics: null,
      };
    }
    const payload = await response.json();
    const validation = validatePerfSnapshot(payload);
    return {
      status: validation.ok ? 'PASS' : 'FAIL',
      errors: validation.errors,
      metrics: validation.metrics,
      observeMs,
    };
  } catch (err) {
    return {
      status: 'FAIL',
      errors: [err.message || String(err)],
      metrics: null,
    };
  } finally {
    await cleanup('finally');
    if (pendingSignalExitCode !== null) {
      process.exit(pendingSignalExitCode);
    }
  }
}

export function runSelfTest(repoRoot = DEFAULT_REPO_ROOT) {
  const checks = [];
  const record = (name, fn) => {
    fn();
    checks.push(name);
  };

  // 1. checkBotCrateExclusion: positive + negative controls.
  record('checkBotCrateExclusion.clean_and_annotations', () => {
    const clean = [
      'l2-server v0.1.0 (/work/l2-wish-core-check/crates/l2-server)',
      '├── l2-c4-protocol v0.1.0',
      '├── l2-party-core v0.1.0',
      '├── l2-clan-core v0.1.0',
      '├── my-l2-wish-core-helper v0.1.0',
      '└── l2-hot-combat-core v0.1.0',
    ].join('\n');
    const res = checkBotCrateExclusion(clean);
    assert.equal(res.ok, true);
    assert.deepEqual(res.leakedCrates, []);
    assert.equal(res.checkedCrates.length, 13);
  });

  record('checkBotCrateExclusion.empty_and_leaked_crates', () => {
    assert.equal(checkBotCrateExclusion('').ok, false);
    assert.equal(checkBotCrateExclusion('no matching root here').ok, false);

    const dirty = [
      'l2-server v0.1.0',
      '├── l2-bot-party-core v0.1.0',
      '├── l2-bot-ai-planning-core v0.1.0',
      '├── l2-cold-resolver-core v0.1.0',
      '├── l2-wish-core v0.1.0',
      '└── l2-wish-verified v0.1.0',
    ].join('\n');
    const res = checkBotCrateExclusion(dirty);
    assert.equal(res.ok, false);
    assert.deepEqual(res.leakedCrates, [
      'l2-bot-ai-planning-core',
      'l2-bot-party-core',
      'l2-cold-resolver-core',
      'l2-wish-core',
      'l2-wish-verified',
    ]);
  });

  // 2. parseConformanceReport: synthetic positive + negative + real committed JSON.
  record('parseConformanceReport.synthetic_pass', () => {
    const sample = {
      summary: {
        rules: {
          total: 4,
          byStatus: { pass: 2, fail: 0, unsupported: 1, 'not-executed': 1 },
        },
        blocking: {
          configured: true,
          status: 'pass',
          violations: 0,
          existingTestsPass: true,
          rules: 2,
          runtimeWiring: { total: 2, runtimeWired: 2, coreOnly: 0, dataOnly: 0 },
        },
        oracleVectors: { coverage: { combinedLowerBoundPct: 90.5 } },
      },
      rules: [
        { ruleId: 'a.one', status: 'pass' },
        { ruleId: 'b.two', status: 'pass' },
        { ruleId: 'z.unsupported', status: 'unsupported' },
        { ruleId: 'c.not_exec', status: 'not-executed' },
      ],
    };
    const res = parseConformanceReport(sample);
    assert.equal(res.ok, true);
    assert.equal(res.total, 4);
    assert.equal(res.pass, 2);
    assert.equal(res.fail, 0);
    assert.equal(res.unsupportedCount, 1);
    assert.equal(res.notExecutedCount, 1);
    assert.deepEqual(res.unsupportedRules, ['z.unsupported']);
    assert.deepEqual(res.notExecutedRules, ['c.not_exec']);
    assert.equal(res.blockingPass, true);
    assert.equal(res.runtimeWiring.runtimeWired, 2);
  });

  record('parseConformanceReport.strict_negative_controls', () => {
    const baseValid = () => ({
      summary: {
        rules: {
          total: 2,
          byStatus: { pass: 2, fail: 0, unsupported: 0, 'not-executed': 0 },
        },
        blocking: {
          configured: true,
          status: 'pass',
          violations: 0,
          existingTestsPass: true,
          rules: 2,
        },
      },
      rules: [
        { ruleId: 'a.ok', status: 'pass' },
        { ruleId: 'b.ok', status: 'pass' },
      ],
    });

    // Missing summary.blocking
    const noBlocking = baseValid();
    delete noBlocking.summary.blocking;
    assert.equal(parseConformanceReport(noBlocking).ok, false);

    // Missing summary.blocking.configured
    const noConfigured = baseValid();
    delete noConfigured.summary.blocking.configured;
    assert.equal(parseConformanceReport(noConfigured).ok, false);

    // Non-boolean existingTestsPass
    const badExisting = baseValid();
    badExisting.summary.blocking.existingTestsPass = 'true';
    assert.equal(parseConformanceReport(badExisting).ok, false);

    // Duplicate ruleId
    const dupRule = baseValid();
    dupRule.rules[1].ruleId = 'a.ok';
    assert.equal(parseConformanceReport(dupRule).ok, false);

    // byStatus mismatch
    const mismatch = baseValid();
    mismatch.summary.rules.byStatus.pass = 1;
    assert.equal(parseConformanceReport(mismatch).ok, false);

    // total <= 0
    const zeroTotal = baseValid();
    zeroTotal.summary.rules.total = 0;
    zeroTotal.rules = [];
    zeroTotal.summary.rules.byStatus.pass = 0;
    assert.equal(parseConformanceReport(zeroTotal).ok, false);

    // Advisory failing rule with passing blocking gate stays ok=true (matches c4-conformance.yml).
    const advisoryFail = baseValid();
    advisoryFail.rules[1].status = 'fail';
    advisoryFail.summary.rules.byStatus.pass = 1;
    advisoryFail.summary.rules.byStatus.fail = 1;
    const resAdvFail = parseConformanceReport(advisoryFail);
    assert.equal(resAdvFail.ok, true);
    assert.equal(resAdvFail.fail, 1);
    assert.equal(resAdvFail.advisoryFailures, 1);
    assert.equal(resAdvFail.advisoryOk, false);
    assert.deepEqual(resAdvFail.failedRules, ['b.ok']);
    assert.equal(parseConformanceReport(advisoryFail, { failOnAdvisoryFailure: true }).ok, false);

    // Blocking gate failure must fail ok=false.
    const blockingFail = baseValid();
    blockingFail.summary.blocking.status = 'fail';
    const resBlockingFail = parseConformanceReport(blockingFail);
    assert.equal(resBlockingFail.ok, false);
    assert.equal(resBlockingFail.blockingPass, false);

    // Missing rules array
    assert.equal(parseConformanceReport({ summary: {} }).ok, false);
  });

  record('parseConformanceReport.real_report_sum', () => {
    const realPath = path.join(repoRoot, 'verification', 'c4', 'conformance', 'conformance-report.json');
    const real = JSON.parse(fs.readFileSync(realPath, 'utf8'));
    const res = parseConformanceReport(real);
    assert.equal(res.ok, true, `real conformance report failed: ${res.errors.join('; ')}`);
    assert.equal(res.blockingPass, true);
    assert.equal(
      res.pass + res.fail + res.unsupportedCount + res.notExecutedCount,
      res.total,
    );
    assert.equal(res.unsupportedRules.length, res.unsupportedCount);
    assert.equal(res.notExecutedRules.length, res.notExecutedCount);
  });

  // 3. evaluateFormalStatus & env resolvers: never default to plugin paths or false PASS.
  record('evaluateFormalStatus.matrix_and_env', () => {
    assert.equal(resolveFormalSkillDir({}), null);
    assert.equal(resolveFormalSkillDir({ FORMAL_VERIFY_SKILL_DIR: 'rel/skill' }), path.resolve('rel/skill'));
    assert.equal(resolveDefaultTmpBase({}), os.tmpdir());
    assert.equal(resolveDefaultTmpBase({ TMPDIR: 'rel/tmp' }), path.resolve('rel/tmp'));
    assert.equal(resolveLakeBin({}), 'lake');
    assert.equal(resolveLakeBin({ LAKE_BIN: 'custom-lake' }), 'custom-lake');
    assert.equal(resolveLakeBin({ LAKE_BIN: 'bin/lake' }), path.resolve('bin/lake'));

    const missing = evaluateFormalStatus({
      name: 'kani',
      skillDirExists: false,
      scriptsPresent: false,
      skipFormal: false,
    });
    assert.equal(missing.status, 'SKIPPED/UNAVAILABLE');
    assert.match(missing.reason, /FORMAL_VERIFY_SKILL_DIR/);

    const skipped = evaluateFormalStatus({
      name: 'tla',
      skillDirExists: true,
      scriptsPresent: true,
      skipFormal: true,
    });
    assert.equal(skipped.status, 'SKIPPED/UNAVAILABLE');

    const exit3 = evaluateFormalStatus({
      name: 'kani',
      skillDirExists: true,
      scriptsPresent: true,
      skipFormal: false,
      runResult: { exitCode: 3, stdout: '', stderr: 'kani binary missing' },
    });
    assert.equal(exit3.status, 'SKIPPED/UNAVAILABLE');

    const pass = evaluateFormalStatus({
      name: 'kani',
      skillDirExists: true,
      scriptsPresent: true,
      skipFormal: false,
      runResult: { exitCode: 0, stdout: 'SUMMARY 5 of 5 harnesses passed\n', stderr: '' },
    });
    assert.equal(pass.status, 'PASS');
    assert.equal(pass.summary, 'SUMMARY 5 of 5 harnesses passed');

    const fail = evaluateFormalStatus({
      name: 'tla',
      skillDirExists: true,
      scriptsPresent: true,
      skipFormal: false,
      runResult: { exitCode: 1, stdout: 'SUMMARY invariant violated\n', stderr: '' },
    });
    assert.equal(fail.status, 'FAIL');

    // Non-zero exit must surface stderr error rather than OK: lines from stdout.
    const maskedFail = evaluateFormalStatus({
      name: 'lean-c4-spec',
      skillDirExists: true,
      scriptsPresent: true,
      skipFormal: false,
      runResult: {
        exitCode: 1,
        stdout: 'OK: 0 Lean linter warnings\n',
        stderr: 'error: axiom audit failed\n',
      },
    });
    assert.equal(maskedFail.status, 'FAIL');
    assert.equal(maskedFail.reason, 'error: axiom audit failed');

    // Reject empty --out path.
    assert.throws(() => parseArgs(['--out', '']), /Empty file path for --out/);
    assert.throws(() => parseArgs(['--out', '   ']), /Empty file path for --out/);
  });

  // 4. validateSubsystemRegistry: real registry + negative controls.
  record('validateSubsystemRegistry.real_and_negative', () => {
    const okRes = validateSubsystemRegistry(BASE_C4_SUBSYSTEMS, repoRoot);
    assert.equal(okRes.ok, true, `real registry invalid: ${okRes.errors.join('; ')}`);
    assert.equal(okRes.counts.total, 8);

    const badStatus = BASE_C4_SUBSYSTEMS.map((entry, idx) => (
      idx === 0 ? { ...entry, status: 'maybe' } : entry
    ));
    assert.equal(validateSubsystemRegistry(badStatus, repoRoot).ok, false);

    const missingScript = BASE_C4_SUBSYSTEMS.map((entry, idx) => (
      idx === 0 ? { ...entry, liveOracles: ['scripts/does-not-exist-oracle.js'] } : entry
    ));
    assert.equal(validateSubsystemRegistry(missingScript, repoRoot).ok, false);

    const missingGroup = BASE_C4_SUBSYSTEMS.slice(1);
    assert.equal(validateSubsystemRegistry(missingGroup, repoRoot).ok, false);
  });

  // 5. validatePerfSnapshot: positive + strict negative controls.
  record('validatePerfSnapshot.positive_and_negative', () => {
    const valid = {
      botsEnabled: false,
      tickHz: 20,
      slowTicks: 0,
      subsystems: {
        bots: { count: 0, avg_ms: 0, p95_ms: 0, max_ms: 0 },
        tick_total: { count: 42, avg_ms: 0.45, p95_ms: 1.2, max_ms: 2.8 },
      },
    };
    const okRes = validatePerfSnapshot(valid);
    assert.equal(okRes.ok, true);
    assert.equal(okRes.metrics.botsCount, 0);
    assert.equal(okRes.metrics.tickCount, 42);
    assert.equal(okRes.metrics.p95Ms, 1.2);

    const botsTrue = { ...valid, botsEnabled: true };
    assert.equal(validatePerfSnapshot(botsTrue).ok, false);

    const noBotsFlag = { ...valid };
    delete noBotsFlag.botsEnabled;
    assert.equal(validatePerfSnapshot(noBotsFlag).ok, false);

    const withBots = {
      ...valid,
      subsystems: { ...valid.subsystems, bots: { count: 3 } },
    };
    assert.equal(validatePerfSnapshot(withBots).ok, false);

    const zeroTicks = {
      ...valid,
      subsystems: { ...valid.subsystems, tick_total: { count: 0, avg_ms: 0, p95_ms: 0, max_ms: 0 } },
    };
    assert.equal(validatePerfSnapshot(zeroTicks).ok, false);

    const nullLatency = {
      ...valid,
      subsystems: { ...valid.subsystems, tick_total: { count: 10, avg_ms: null, p95_ms: Infinity, max_ms: 1.0 } },
    };
    const nullRes = validatePerfSnapshot(nullLatency);
    assert.equal(nullRes.ok, false);
    assert.equal(nullRes.metrics.avgMs, null);
    assert.equal(nullRes.metrics.p95Ms, null);
  });

  // 6. formatHumanReport: never throws on null latencies and surfaces errors.
  record('formatHumanReport.null_latency_and_errors', () => {
    const fakeReport = {
      overallStatus: 'FAIL',
      pillars: {
        build: {
          status: 'FAIL',
          botCrateCheck: { ok: false, leakedCrates: [], checkedCrates: [...BOT_CRATES] },
          error: 'cargo tree output did not contain l2-server',
        },
        pillar1: {
          status: 'FAIL',
          conformance: {
            ok: false,
            total: 4,
            pass: 3,
            fail: 1,
            unsupportedCount: 0,
            notExecutedCount: 0,
            unsupportedRules: [],
            notExecutedRules: [],
            blockingPass: false,
            blockingRules: 2,
            runtimeWiring: { total: 2, runtimeWired: 2, coreOnly: 0, dataOnly: 0 },
            unionCoveragePct: null,
            errors: ['conformance report has 1 failing rule(s)'],
          },
          lean: { status: 'SKIPPED/UNAVAILABLE', reason: 'Skipped via --skip-formal' },
        },
        formal: {
          kani: [{ name: 'kani', status: 'SKIPPED/UNAVAILABLE' }],
          tla: [{ name: 'tla', status: 'SKIPPED/UNAVAILABLE' }],
        },
        pillar3: {
          registryValidation: { ok: true, counts: { total: 8, verified: 0, partial: 8, unchecked: 0 } },
          subsystems: BASE_C4_SUBSYSTEMS,
          livePerf: {
            status: 'FAIL',
            errors: ['subsystems.tick_total.p95_ms must be a finite non-negative number'],
            metrics: { botsCount: 0, tickCount: 10, avgMs: null, p95Ms: null, maxMs: null },
          },
        },
      },
    };
    const text = formatHumanReport(fakeReport);
    assert.match(text, /avg=n\/ams, p95=n\/ams, max=n\/ams/);
    assert.match(text, /subsystems\.tick_total\.p95_ms must be a finite non-negative number/);
    assert.match(text, /conformance report has 1 failing rule\(s\)/);
    assert.match(text, /Conformance Blocking: FAIL/);
    assert.match(text, /cargo tree output did not contain l2-server/);
  });

  return { ok: true, passed: checks.length, checks };
}

export function formatHumanReport(report) {
  const lines = [];
  lines.push('Layer 1 — Base C4 Game Verification Report (0 bots)');
  lines.push('====================================================');
  lines.push(`Overall: ${report.overallStatus}`);
  lines.push('');

  const buildDetails = report.pillars.build.botCrateCheck.ok
    ? `0/${BOT_CRATES.length} bot crates linked (--no-default-features)`
    : (report.pillars.build.botCrateCheck.leakedCrates.length > 0
      ? `LEAKED: ${report.pillars.build.botCrateCheck.leakedCrates.join(', ')}`
      : (report.pillars.build.error || 'build or dependency check failed'));

  const conf = report.pillars.pillar1.conformance;
  const confParts = [];
  if (conf.total != null) {
    confParts.push(`${conf.pass} pass / ${conf.fail} fail / ${conf.unsupportedCount} unsupported / ${conf.notExecutedCount} not-executed (of ${conf.total})`);
  }
  if (!conf.ok && Array.isArray(conf.errors) && conf.errors.length > 0) {
    confParts.push(`ERRORS: ${conf.errors.join('; ')}`);
  }

  const livePerf = report.pillars.pillar3.livePerf;
  const liveParts = [];
  if (livePerf.metrics) {
    liveParts.push(
      `bots=${livePerf.metrics.botsCount ?? 'n/a'}, ticks=${livePerf.metrics.tickCount ?? 'n/a'}, avg=${fmtMs(livePerf.metrics.avgMs)}ms, p95=${fmtMs(livePerf.metrics.p95Ms)}ms, max=${fmtMs(livePerf.metrics.maxMs)}ms`,
    );
  }
  if (livePerf.status === 'FAIL' && Array.isArray(livePerf.errors) && livePerf.errors.length > 0) {
    liveParts.push(`ERRORS: ${livePerf.errors.join('; ')}`);
  } else if (!livePerf.metrics) {
    liveParts.push(livePerf.reason || (livePerf.errors || []).join('; '));
  }

  const regVal = report.pillars.pillar3.registryValidation;
  const regParts = [
    `${regVal.counts.total} groups (verified=${regVal.counts.verified}, partial=${regVal.counts.partial}, unchecked=${regVal.counts.unchecked})`,
  ];
  if (!regVal.ok && Array.isArray(regVal.errors) && regVal.errors.length > 0) {
    regParts.push(`ERRORS: ${regVal.errors.join('; ')}`);
  }

  const rows = [
    ['Pillar 0 (Build & Deps)', report.pillars.build.status, buildDetails],
    ['Pillar 1 (Conformance)', conf.ok ? 'PASS' : 'FAIL', confParts.join('; ')],
    ['Pillar 1 (Lean c4-spec)', report.pillars.pillar1.lean.status,
      report.pillars.pillar1.lean.reason || ''],
    ['Pillar 2 (Kani Protocol)', summarizeFormalGroup(report.pillars.formal.kani),
      report.pillars.formal.kani.map((c) => `${c.name}=${c.status}`).join(', ')],
    ['Pillar 4 (TLA+ Races)', summarizeFormalGroup(report.pillars.formal.tla),
      report.pillars.formal.tla.map((c) => `${c.name}=${c.status}`).join(', ')],
    ['Pillar 3 (Registry)', regVal.ok ? 'PASS' : 'FAIL', regParts.join('; ')],
    ['Pillar 3 (Live Perf)', livePerf.status, liveParts.join('; ')],
  ];

  const col1 = Math.max(...rows.map((r) => r[0].length), 6);
  const col2 = Math.max(...rows.map((r) => r[1].length), 6);
  lines.push(`${'Check'.padEnd(col1)}  ${'Status'.padEnd(col2)}  Details`);
  lines.push(`${'-'.repeat(col1)}  ${'-'.repeat(col2)}  -------`);
  for (const [label, status, details] of rows) {
    lines.push(`${label.padEnd(col1)}  ${status.padEnd(col2)}  ${details}`);
  }

  lines.push('');
  const rw = conf.runtimeWiring || { runtimeWired: 0, coreOnly: 0, dataOnly: 0 };
  lines.push(`Conformance Blocking: ${conf.blockingPass ? 'PASS' : 'FAIL'} (${conf.blockingRules ?? 0} rules; runtimeWired=${rw.runtimeWired}, coreOnly=${rw.coreOnly}, dataOnly=${rw.dataOnly})`);
  if (conf.unionCoveragePct != null) {
    lines.push(`Oracle Vector Union Coverage: ${conf.unionCoveragePct}%`);
  }
  if (Array.isArray(conf.failedRules) && conf.failedRules.length > 0) {
    lines.push(`Advisory failed (${conf.fail}): ${conf.failedRules.join(', ')}`);
  }
  if (Array.isArray(conf.unsupportedRules)) {
    lines.push(`Remaining unsupported (${conf.unsupportedCount}): ${conf.unsupportedRules.join(', ')}`);
  }
  if (Array.isArray(conf.notExecutedRules)) {
    lines.push(`Remaining not-executed (${conf.notExecutedCount}): ${conf.notExecutedRules.join(', ')}`);
  }

  lines.push('');
  lines.push('Base C4 Subsystem Registry (8 groups):');
  for (const group of report.pillars.pillar3.subsystems) {
    const issueStr = group.openIssues.length > 0 ? ` [issues: ${group.openIssues.join(', ')}]` : '';
    lines.push(`  - [${group.status}] ${group.id}: ${group.title}${issueStr}`);
    lines.push(`      oracles: ${group.liveOracles.join(', ')}`);
    for (const gap of group.gaps) {
      lines.push(`      gap: ${gap}`);
    }
  }

  return `${lines.join('\n')}\n`;
}

function summarizeFormalGroup(items) {
  if (items.some((i) => i.status === 'FAIL')) return 'FAIL';
  if (items.length > 0 && items.every((i) => i.status === 'PASS')) return 'PASS';
  return 'SKIPPED/UNAVAILABLE';
}

function printHelp() {
  process.stdout.write([
    'Usage: node scripts/verify-base-c4.mjs [options]',
    '  --report       Human-readable summary report (default)',
    '  --json         Print machine-readable JSON report to stdout',
    '  --selftest     Run pure unit self-tests (positive + negative controls, no cargo/live server)',
    '  --skip-live    Skip isolated --no-default-features live /observer/api/perf probe',
    '  --skip-formal  Skip Lean, Kani, and TLA+ execution (reported as SKIPPED/UNAVAILABLE)',
    '  --out <file>   Write JSON report to <file>',
    '  -h, --help     Show this help',
  ].join('\n') + '\n');
}

async function main(argv) {
  let opts;
  try {
    opts = parseArgs(argv);
  } catch (err) {
    process.stderr.write(`Error: ${err.message}\n`);
    process.exit(2);
  }

  if (opts.help) {
    printHelp();
    process.exit(0);
  }

  if (opts.selftest) {
    const res = runSelfTest(DEFAULT_REPO_ROOT);
    if (opts.json) {
      process.stdout.write(`${JSON.stringify(res, null, 2)}\n`);
    } else {
      process.stdout.write(`PASS: verify-base-c4 selftest (${res.passed}/${res.passed} checks passed)\n`);
    }
    if (opts.out) {
      ensureDir(path.dirname(opts.out));
      fs.writeFileSync(opts.out, `${JSON.stringify(res, null, 2)}\n`, 'utf8');
    }
    process.exit(0);
  }

  const repoRoot = DEFAULT_REPO_ROOT;
  const build = runBuildAndTree({ repoRoot, release: !opts.skipLive });
  const pillar1 = runPillar1({ repoRoot, skipFormal: opts.skipFormal });
  const formal = runFormalChecks({ repoRoot, skipFormal: opts.skipFormal });
  const registryValidation = validateSubsystemRegistry(BASE_C4_SUBSYSTEMS, repoRoot);

  let livePerf;
  if (opts.skipLive) {
    livePerf = {
      status: 'SKIPPED/UNAVAILABLE',
      reason: 'Skipped via --skip-live',
      errors: [],
      metrics: null,
    };
  } else if (build.status !== 'PASS') {
    livePerf = {
      status: 'SKIPPED/UNAVAILABLE',
      reason: 'Skipped because --no-default-features build failed',
      errors: [],
      metrics: null,
    };
  } else {
    livePerf = await runIsolatedPerfProbe({ repoRoot, binaryPath: build.binaryPath });
  }

  const hasFail = (
    build.status === 'FAIL'
    || pillar1.status === 'FAIL'
    || formal.status === 'FAIL'
    || !registryValidation.ok
    || livePerf.status === 'FAIL'
  );

  const report = {
    schemaVersion: 1,
    generatedAt: new Date().toISOString(),
    overallStatus: hasFail ? 'FAIL' : 'PASS',
    options: {
      skipLive: opts.skipLive,
      skipFormal: opts.skipFormal,
    },
    pillars: {
      build,
      pillar1,
      formal,
      pillar3: {
        registryValidation,
        subsystems: BASE_C4_SUBSYSTEMS,
        livePerf,
      },
    },
  };

  if (opts.out) {
    ensureDir(path.dirname(opts.out));
    fs.writeFileSync(opts.out, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
  }

  if (opts.json) {
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  } else {
    process.stdout.write(formatHumanReport(report));
  }

  process.exit(hasFail ? 1 : 0);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(THIS_FILE);
if (isMain) {
  main(process.argv.slice(2)).catch((err) => {
    process.stderr.write(`Fatal error: ${err?.stack || err}\n`);
    process.exit(1);
  });
}
