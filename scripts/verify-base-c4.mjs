#!/usr/bin/env node
/**
 * verify-base-c4.mjs — Unified Layer 1 (Base C4 Game, 0 bots) verifier CLI.
 *
 * Aggregates all 4 pillars of Layer 1 verification without requiring external
 * npm packages or duplicating GPL-3.0 tooling:
 *   - Build & Dependency Graph: `l2-server --no-default-features` excludes all 11 bot crates
 *   - Pillar 1: Lean (`check-proofs.sh c4-spec`) & `l2-c4-conformance` report (316 rules)
 *   - Pillar 2 & 4 (Formal): External Kani (`crates/l2-c4-protocol`) & TLA+ (`formal/tla/`)
 *   - Pillar 3: Honest 8-group client-perspective subsystem registry + isolated live perf probe
 *
 * Usage:
 *   node scripts/verify-base-c4.mjs [--report] [--json] [--selftest]
 *                                   [--skip-live] [--skip-formal] [--out <file>]
 *
 * Environment overrides (no hardcoded personal paths):
 *   CARGO_TARGET_DIR         Cargo target directory (default: <repo>/target)
 *   FORMAL_VERIFY_SKILL_DIR  External formal-verify skill directory
 *   TMPDIR                   Temp directory for builds, probes, and formal runners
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

export const BOT_CRATES = Object.freeze([
  'l2-bot-ai-core',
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

function extractSummaryLine(text) {
  if (typeof text !== 'string' || text.length === 0) return null;
  const lines = text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    if (/\bSUMMARY\b/i.test(lines[i])) return lines[i];
  }
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    if (/^OK:/.test(lines[i])) return lines[i];
  }
  return lines.length > 0 ? lines[lines.length - 1] : null;
}

function resolveDefaultTmpBase() {
  return process.env.TMPDIR || path.join(os.homedir(), '.cache', 'agent-formal-verify', 'tmp');
}

function ensureDir(dirPath) {
  fs.mkdirSync(dirPath, { recursive: true });
  return dirPath;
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
 * Pure helper: checks `cargo tree` output for any of the 11 bot crates using
 * exact identifier boundaries so partial substrings cannot false-positive.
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
  const leakedCrates = [];
  for (const crate of BOT_CRATES) {
    const re = new RegExp(`(?<![A-Za-z0-9_-])${escapeRegExp(crate)}(?![A-Za-z0-9_-])`);
    if (re.test(treeOutput)) {
      leakedCrates.push(crate);
    }
  }
  return {
    ok: leakedCrates.length === 0,
    leakedCrates,
    checkedCrates: [...BOT_CRATES],
  };
}

/**
 * Pure helper: parses and validates `verification/c4/conformance/conformance-report.json`.
 */
export function parseConformanceReport(reportJson) {
  const errors = [];
  if (!reportJson || typeof reportJson !== 'object' || Array.isArray(reportJson)) {
    return { ok: false, errors: ['conformance report must be an object'] };
  }
  const summaryRules = reportJson.summary?.rules;
  if (!summaryRules || typeof summaryRules !== 'object' || !Number.isInteger(summaryRules.total)) {
    return { ok: false, errors: ['conformance report missing summary.rules.total integer'] };
  }
  if (!Array.isArray(reportJson.rules)) {
    return { ok: false, errors: ['conformance report missing rules array'] };
  }

  const total = summaryRules.total;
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
    switch (rule.status) {
      case 'pass':
        pass += 1;
        break;
      case 'fail':
        fail += 1;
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

  unsupportedRules.sort();
  notExecutedRules.sort();

  if (reportJson.rules.length !== total) {
    errors.push(`rules.length (${reportJson.rules.length}) != summary.rules.total (${total})`);
  }
  if (pass + fail + unsupportedCount + notExecutedCount !== total) {
    errors.push(
      `status sum (${pass + fail + unsupportedCount + notExecutedCount}) != total (${total})`,
    );
  }
  const byStatus = summaryRules.byStatus;
  if (byStatus && typeof byStatus === 'object') {
    const checks = [
      ['pass', pass],
      ['fail', fail],
      ['unsupported', unsupportedCount],
      ['not-executed', notExecutedCount],
    ];
    for (const [key, actual] of checks) {
      if (Number.isInteger(byStatus[key]) && byStatus[key] !== actual) {
        errors.push(`summary.rules.byStatus.${key} (${byStatus[key]}) != counted (${actual})`);
      }
    }
  }
  if (total <= 0) {
    errors.push('summary.rules.total must be > 0');
  }
  if (fail > 0) {
    errors.push(`conformance report has ${fail} failing rule(s)`);
  }

  const blocking = reportJson.summary?.blocking;
  const blockingPass = Boolean(
    blocking
    && blocking.status === 'pass'
    && blocking.violations === 0
    && blocking.existingTestsPass !== false,
  );
  if (blocking && !blockingPass) {
    errors.push(
      `blocking conformance gate did not pass (status=${String(blocking.status)}, violations=${String(blocking.violations)})`,
    );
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
    return { ...base, status: 'SKIPPED/UNAVAILABLE', reason: 'External formal-verify runner not found' };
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

  const combined = [runResult.stdout || '', runResult.stderr || ''].filter(Boolean).join('\n');
  const summary = extractSummaryLine(combined);
  if (runResult.exitCode === 3) {
    return {
      name,
      status: 'SKIPPED/UNAVAILABLE',
      reason: summary || 'Tool unavailable (exit 3)',
      summary,
      exitCode: 3,
    };
  }
  if (runResult.exitCode === 0) {
    return {
      name,
      status: 'PASS',
      reason: summary || 'Passed',
      summary,
      exitCode: 0,
    };
  }
  return {
    name,
    status: 'FAIL',
    reason: summary || `Runner exited with code ${runResult.exitCode}`,
    summary,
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
    return { ok: false, errors: ['subsystem registry must be an array'], counts: { total: 0, verified: 0, partial: 0, unchecked: 0 } };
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

  if (typeof snapshot.botsEnabled === 'boolean' && snapshot.botsEnabled !== false) {
    errors.push(`botsEnabled must be false in Layer 1 probe, got ${String(snapshot.botsEnabled)}`);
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
    avgMs: typeof tickTotal?.avg_ms === 'number' ? tickTotal.avg_ms : null,
    p95Ms: typeof tickTotal?.p95_ms === 'number' ? tickTotal.p95_ms : null,
    maxMs: typeof tickTotal?.max_ms === 'number' ? tickTotal.max_ms : null,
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
      opts.out = path.resolve(argv[i]);
    } else if (arg === '-h' || arg === '--help') {
      opts.help = true;
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }
  return opts;
}

function runCommandSync(cmd, args, { cwd, env } = {}) {
  const res = spawnSync(cmd, args, {
    cwd,
    env,
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  });
  return {
    exitCode: typeof res.status === 'number' ? res.status : (res.error ? 127 : 1),
    stdout: res.stdout || '',
    stderr: res.stderr || (res.error ? String(res.error.message || res.error) : ''),
  };
}

function commandExists(cmd) {
  const res = spawnSync(cmd, ['--version'], {
    encoding: 'utf8',
    stdio: 'ignore',
  });
  return !res.error && res.status === 0;
}

function runBuildAndTree({ repoRoot, release }) {
  const targetDir = process.env.CARGO_TARGET_DIR || path.join(repoRoot, 'target');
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
      error: extractSummaryLine(buildRes.stderr || buildRes.stdout) || `cargo build failed (${buildRes.exitCode})`,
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
      error: extractSummaryLine(treeRes.stderr || treeRes.stdout) || `cargo tree failed (${treeRes.exitCode})`,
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
    error: botCrateCheck.ok ? null : `Bot crate(s) leaked: ${botCrateCheck.leakedCrates.join(', ')}`,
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
    };
  }

  let lean;
  if (skipFormal) {
    lean = evaluateFormalStatus({ name: 'lean-c4-spec', skipFormal: true });
  } else {
    const hasLake = commandExists('lake');
    const hasLean = commandExists('lean');
    const scriptPath = path.join(repoRoot, 'verification', 'check-proofs.sh');
    if (!hasLake && !hasLean) {
      lean = {
        name: 'lean-c4-spec',
        status: 'SKIPPED/UNAVAILABLE',
        reason: 'Neither lake nor lean is available on PATH',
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
      const res = runCommandSync('bash', ['verification/check-proofs.sh', 'c4-spec'], {
        cwd: repoRoot,
        env: process.env,
      });
      lean = evaluateFormalStatus({
        name: 'lean-c4-spec',
        skillDirExists: true,
        scriptsPresent: true,
        skipFormal: false,
        targetFound: true,
        runResult: res,
      });
    }
  }

  const status = !conformance.ok || lean.status === 'FAIL' ? 'FAIL' : 'PASS';
  return { status, conformance, lean };
}

function runFormalChecks({ repoRoot, skipFormal }) {
  const skillDir = process.env.FORMAL_VERIFY_SKILL_DIR
    || path.join(os.homedir(), '.gemini', 'config', 'plugins', 'agent-formal-verify', 'skills', 'formal-verify');
  const tmpDir = resolveDefaultTmpBase();
  const skillDirExists = fs.existsSync(skillDir);
  const kaniScript = path.join(skillDir, 'scripts', 'kani-check.sh');
  const tlcScript = path.join(skillDir, 'scripts', 'tlc-matrix.sh');
  const mutateScript = path.join(skillDir, 'scripts', 'mutate.py');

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

  const runnerEnv = { ...process.env, TMPDIR: tmpDir };
  const canSpawn = !skipFormal && skillDirExists;
  if (canSpawn && (hasKaniHarness || kaniMutations.length > 0 || tlaMatrices.length > 0 || tlaMutations.length > 0)) {
    ensureDir(tmpDir);
  }

  let kaniCheck;
  if (skipFormal || !skillDirExists || !fs.existsSync(kaniScript) || !hasKaniHarness) {
    kaniCheck = evaluateFormalStatus({
      name: 'kani:crates/l2-c4-protocol',
      skillDirExists,
      scriptsPresent: fs.existsSync(kaniScript),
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
      scriptsPresent: fs.existsSync(mutateScript),
      skipFormal,
      targetFound: false,
      targetReason: 'No *.mutations files found in crates/l2-c4-protocol/src',
    }));
  } else {
    for (const mutFile of kaniMutations) {
      const rel = path.relative(repoRoot, mutFile);
      if (skipFormal || !skillDirExists || !fs.existsSync(mutateScript)) {
        kaniMutationResults.push(evaluateFormalStatus({
          name: `kani-mutations:${rel}`,
          skillDirExists,
          scriptsPresent: fs.existsSync(mutateScript),
          skipFormal,
          targetFound: true,
        }));
      } else {
        const res = runCommandSync('python3', [mutateScript, mutFile], {
          cwd: repoRoot,
          env: runnerEnv,
        });
        kaniMutationResults.push(evaluateFormalStatus({
          name: `kani-mutations:${rel}`,
          skillDirExists,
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
      scriptsPresent: fs.existsSync(tlcScript),
      skipFormal,
      targetFound: false,
      targetReason: 'No *.matrix files found in formal/tla',
    }));
  } else {
    for (const matrixFile of tlaMatrices) {
      const rel = path.relative(repoRoot, matrixFile);
      if (skipFormal || !skillDirExists || !fs.existsSync(tlcScript)) {
        tlcResults.push(evaluateFormalStatus({
          name: `tla:${rel}`,
          skillDirExists,
          scriptsPresent: fs.existsSync(tlcScript),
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
      scriptsPresent: fs.existsSync(mutateScript),
      skipFormal,
      targetFound: false,
      targetReason: 'No *.mutations files found in formal/tla',
    }));
  } else {
    for (const mutFile of tlaMutations) {
      const rel = path.relative(repoRoot, mutFile);
      if (skipFormal || !skillDirExists || !fs.existsSync(mutateScript)) {
        tlaMutationResults.push(evaluateFormalStatus({
          name: `tla-mutations:${rel}`,
          skillDirExists,
          scriptsPresent: fs.existsSync(mutateScript),
          skipFormal,
          targetFound: true,
        }));
      } else {
        const res = runCommandSync('python3', [mutateScript, mutFile], {
          cwd: repoRoot,
          env: runnerEnv,
        });
        tlaMutationResults.push(evaluateFormalStatus({
          name: `tla-mutations:${rel}`,
          skillDirExists,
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

async function waitForReadyFile(proc, readyFile, getLogTail, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (proc.exitCode !== null || proc.signalCode !== null) {
      throw new Error(
        `l2-server exited early (code=${String(proc.exitCode)} signal=${String(proc.signalCode)}): ${getLogTail()}`,
      );
    }
    try {
      const parsed = JSON.parse(fs.readFileSync(readyFile, 'utf8'));
      if (
        Number.isInteger(parsed.authPort) && parsed.authPort > 0
        && Number.isInteger(parsed.gamePort) && parsed.gamePort > 0
        && Number.isInteger(parsed.observerPort) && parsed.observerPort > 0
      ) {
        return parsed;
      }
    } catch {
      // Server still booting and has not written ready.json yet.
    }
    await sleep(100);
  }
  throw new Error(`Timed out waiting for ready.json after ${timeoutMs}ms: ${getLogTail()}`);
}

async function waitForChildExit(proc, timeoutMs) {
  if (proc.exitCode !== null || proc.signalCode !== null) return true;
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

  const tmpBase = ensureDir(resolveDefaultTmpBase());
  const tmpDir = fs.mkdtempSync(path.join(tmpBase, 'l2-verify-base-c4-'));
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

  let logBuf = '';
  const appendLog = (chunk) => {
    logBuf += chunk.toString('utf8');
    if (logBuf.length > 8192) logBuf = logBuf.slice(-8192);
  };

  let child = null;
  try {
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
        env: {
          ...process.env,
          L2NODE_CONFIG_FILE: iniPath,
          L2NODE_SHARED_CONFIG_FILE: '',
        },
      },
    );
    child.stdout.on('data', appendLog);
    child.stderr.on('data', appendLog);

    const ready = await waitForReadyFile(child, readyFile, () => logBuf.slice(-1200));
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
    if (child) {
      try {
        child.stdin?.end();
      } catch {
        // Ignore broken pipe on already-exited child.
      }
      let exited = await waitForChildExit(child, 5000);
      if (!exited) {
        try { child.kill('SIGTERM'); } catch { /* ignore */ }
        exited = await waitForChildExit(child, 3000);
      }
      if (!exited) {
        try { child.kill('SIGKILL'); } catch { /* ignore */ }
        await waitForChildExit(child, 2000);
      }
    }
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

export function runSelfTest(repoRoot = DEFAULT_REPO_ROOT) {
  const checks = [];
  const record = (name, fn) => {
    fn();
    checks.push(name);
  };

  // 1. checkBotCrateExclusion: positive + negative controls.
  record('checkBotCrateExclusion.clean', () => {
    const clean = [
      'l2-server v0.1.0',
      '├── l2-c4-protocol v0.1.0',
      '├── l2-party-core v0.1.0',
      '├── l2-clan-core v0.1.0',
      '├── l2-c4-rules-core v0.1.0',
      '└── l2-hot-combat-core v0.1.0',
    ].join('\n');
    const res = checkBotCrateExclusion(clean);
    assert.equal(res.ok, true);
    assert.deepEqual(res.leakedCrates, []);
    assert.equal(res.checkedCrates.length, 11);
  });

  record('checkBotCrateExclusion.leaked_crates', () => {
    const dirty = [
      'l2-server v0.1.0',
      '├── l2-bot-party-core v0.1.0',
      '├── l2-cold-resolver-core v0.1.0',
      '└── l2-wish-core v0.1.0',
    ].join('\n');
    const res = checkBotCrateExclusion(dirty);
    assert.equal(res.ok, false);
    assert.deepEqual(res.leakedCrates, [
      'l2-bot-party-core',
      'l2-cold-resolver-core',
      'l2-wish-core',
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

  record('parseConformanceReport.fail_and_missing', () => {
    const failing = {
      summary: { rules: { total: 2 } },
      rules: [
        { ruleId: 'a.ok', status: 'pass' },
        { ruleId: 'b.bad', status: 'fail' },
      ],
    };
    const resFail = parseConformanceReport(failing);
    assert.equal(resFail.ok, false);
    assert.equal(resFail.fail, 1);

    const missing = { summary: {} };
    const resMissing = parseConformanceReport(missing);
    assert.equal(resMissing.ok, false);
  });

  record('parseConformanceReport.real_report_sum', () => {
    const realPath = path.join(repoRoot, 'verification', 'c4', 'conformance', 'conformance-report.json');
    const real = JSON.parse(fs.readFileSync(realPath, 'utf8'));
    const res = parseConformanceReport(real);
    assert.equal(res.ok, true, `real conformance report failed: ${res.errors.join('; ')}`);
    assert.equal(
      res.pass + res.fail + res.unsupportedCount + res.notExecutedCount,
      res.total,
    );
    assert.equal(res.unsupportedRules.length, res.unsupportedCount);
    assert.equal(res.notExecutedRules.length, res.notExecutedCount);
  });

  // 3. evaluateFormalStatus: never returns false PASS.
  record('evaluateFormalStatus.matrix', () => {
    const missing = evaluateFormalStatus({
      name: 'kani',
      skillDirExists: false,
      scriptsPresent: false,
      skipFormal: false,
    });
    assert.equal(missing.status, 'SKIPPED/UNAVAILABLE');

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

  // 5. validatePerfSnapshot: positive + negative controls.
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

    const missingP95 = {
      ...valid,
      subsystems: { ...valid.subsystems, tick_total: { count: 10, avg_ms: 0.5, max_ms: 1.0 } },
    };
    assert.equal(validatePerfSnapshot(missingP95).ok, false);
  });

  return { ok: true, passed: checks.length, checks };
}

function formatHumanReport(report) {
  const lines = [];
  lines.push('Layer 1 — Base C4 Game Verification Report (0 bots)');
  lines.push('====================================================');
  lines.push(`Overall: ${report.overallStatus}`);
  lines.push('');

  const rows = [
    ['Pillar 0 (Build & Deps)', report.pillars.build.status,
      report.pillars.build.botCrateCheck.ok
        ? '0/11 bot crates linked (--no-default-features)'
        : `LEAKED: ${report.pillars.build.botCrateCheck.leakedCrates.join(', ')}`],
    ['Pillar 1 (Conformance)', report.pillars.pillar1.conformance.ok ? 'PASS' : 'FAIL',
      report.pillars.pillar1.conformance.total != null
        ? `${report.pillars.pillar1.conformance.pass} pass / ${report.pillars.pillar1.conformance.fail} fail / ${report.pillars.pillar1.conformance.unsupportedCount} unsupported / ${report.pillars.pillar1.conformance.notExecutedCount} not-executed (of ${report.pillars.pillar1.conformance.total})`
        : (report.pillars.pillar1.conformance.errors || []).join('; ')],
    ['Pillar 1 (Lean c4-spec)', report.pillars.pillar1.lean.status,
      report.pillars.pillar1.lean.reason || ''],
    ['Pillar 2 (Kani Protocol)', summarizeFormalGroup(report.pillars.formal.kani),
      report.pillars.formal.kani.map((c) => `${c.name}=${c.status}`).join(', ')],
    ['Pillar 4 (TLA+ Races)', summarizeFormalGroup(report.pillars.formal.tla),
      report.pillars.formal.tla.map((c) => `${c.name}=${c.status}`).join(', ')],
    ['Pillar 3 (Registry)', report.pillars.pillar3.registryValidation.ok ? 'PASS' : 'FAIL',
      `${report.pillars.pillar3.registryValidation.counts.total} groups (verified=${report.pillars.pillar3.registryValidation.counts.verified}, partial=${report.pillars.pillar3.registryValidation.counts.partial}, unchecked=${report.pillars.pillar3.registryValidation.counts.unchecked})`],
    ['Pillar 3 (Live Perf)', report.pillars.pillar3.livePerf.status,
      report.pillars.pillar3.livePerf.metrics
        ? `bots=${report.pillars.pillar3.livePerf.metrics.botsCount}, ticks=${report.pillars.pillar3.livePerf.metrics.tickCount}, avg=${report.pillars.pillar3.livePerf.metrics.avgMs.toFixed(3)}ms, p95=${report.pillars.pillar3.livePerf.metrics.p95Ms.toFixed(3)}ms, max=${report.pillars.pillar3.livePerf.metrics.maxMs.toFixed(3)}ms`
        : (report.pillars.pillar3.livePerf.reason || (report.pillars.pillar3.livePerf.errors || []).join('; '))],
  ];

  const col1 = Math.max(...rows.map((r) => r[0].length), 6);
  const col2 = Math.max(...rows.map((r) => r[1].length), 6);
  lines.push(`${'Check'.padEnd(col1)}  ${'Status'.padEnd(col2)}  Details`);
  lines.push(`${'-'.repeat(col1)}  ${'-'.repeat(col2)}  -------`);
  for (const [label, status, details] of rows) {
    lines.push(`${label.padEnd(col1)}  ${status.padEnd(col2)}  ${details}`);
  }

  const conf = report.pillars.pillar1.conformance;
  if (conf.ok) {
    lines.push('');
    lines.push(`Conformance Blocking: ${conf.blockingPass ? 'PASS' : 'FAIL'} (${conf.blockingRules} rules; runtimeWired=${conf.runtimeWiring.runtimeWired}, coreOnly=${conf.runtimeWiring.coreOnly}, dataOnly=${conf.runtimeWiring.dataOnly})`);
    if (conf.unionCoveragePct !== null) {
      lines.push(`Oracle Vector Union Coverage: ${conf.unionCoveragePct}%`);
    }
    lines.push(`Remaining unsupported (${conf.unsupportedCount}): ${conf.unsupportedRules.join(', ')}`);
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
