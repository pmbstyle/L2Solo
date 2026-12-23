#!/usr/bin/env node
// C4 conformance mapping generator (task-14).
//
// Inputs (all repo-root relative):
//   verification/c4/rule-registry.json                 registry rules (id/domain/title/.../gapStatus/issue)
//   verification/c4/oracle-vectors/*.json              oracle vectors (counts derived from disk/registry; current baseline 102 files / 7,287 vectors)
//   verification/c4/conformance/existing-test-coverage.json   curated Rust test -> rule mapping
//   verification/c4/conformance/model-corrections.json       lead decisions D-01..D-11 + ruleIndex
//   adapter list (see resolution below; adapter-results shape carries per-rule counts used for
//     executable classification; --list-supported shape is registration-only and yields
//     countsAvailable=false, where adapters are treated as supported=0 and not executable)
//
// Outputs:
//   verification/c4/conformance/mapping.json
//   verification/c4/conformance/mapping.md
//
// Adapter list resolution (same for --write and --check):
//   1. explicit --adapters-file <path> (accepts either --list-supported shape
//      {rules:[ruleId,...]} or runner/adapter-results shape
//      {rules:[{ruleId, hasAdapter,...}],...}; adapter rules are hasAdapter===true,
//      falling back to executed>0 when hasAdapter is absent);
//   2. verification/c4/conformance/adapter-results.json if it exists
//      (so run-conformance.mjs --write/--check need no extra cargo run);
//   3. otherwise `cargo run -q -p l2-c4-conformance -- --list-supported`
//      (run from the repo root, inheriting CARGO_TARGET_DIR).
//
// Usage:
//   node verification/c4/conformance/gen-conformance-mapping.mjs --write [--adapters-file <json>]
//   node verification/c4/conformance/gen-conformance-mapping.mjs --check [--adapters-file <json>]
//
// Exit codes: 0 ok; 1 drift or validation mismatch; 2 missing/invalid input or cargo/infra error.
// Classification: vector-executable iff existing-test coverage OR adapter supported (pass+fail) > 0.
// An adapter registered with all vectors Unsupported is not executable coverage; the rule falls
// through (known-divergence > uncovered > runtime-path > data-only > model-only) with a reason note.
// Model-corrections validation: missing/malformed file exits 2; unknown rule ids,
// ruleIndex/decision mismatches, missing coverage, or inconsistent pending flags exit 1.
// Pending state is data-driven: a decision is pending iff its status says "pending model
// correction" AND doNotTreatAsFinal=true (both must agree; no hardcoded decision ids), so the
// a conformance refresh can flip decisions such as D-01/D-08 to final by editing model-corrections.json only.
// `modelCorrection` is emitted per rule and `totals.modelCorrections` carries
// pendingModelCorrection/open/followUp/noChange + counts.
//
// Determinism: no timestamps, commit SHAs or machine paths; rules sorted by domain+ruleId;
// lists sorted; stable 2-space JSON with trailing newline.

import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../../..');
const P = {
  registry: path.join(ROOT, 'verification/c4/rule-registry.json'),
  oracleDir: path.join(ROOT, 'verification/c4/oracle-vectors'),
  coverage: path.join(ROOT, 'verification/c4/conformance/existing-test-coverage.json'),
  modelCorrections: path.join(ROOT, 'verification/c4/conformance/model-corrections.json'),
  adapterResults: path.join(ROOT, 'verification/c4/conformance/adapter-results.json'),
  mappingJson: path.join(ROOT, 'verification/c4/conformance/mapping.json'),
  mappingMd: path.join(ROOT, 'verification/c4/conformance/mapping.md'),
};
const REL = {
  registry: 'verification/c4/rule-registry.json',
  oracleDir: 'verification/c4/oracle-vectors',
  coverage: 'verification/c4/conformance/existing-test-coverage.json',
  modelCorrections: 'verification/c4/conformance/model-corrections.json',
  mappingJson: 'verification/c4/conformance/mapping.json',
  mappingMd: 'verification/c4/conformance/mapping.md',
  generator: 'verification/c4/conformance/gen-conformance-mapping.mjs',
};
const CLASSES = ['vector-executable', 'known-divergence', 'uncovered', 'runtime-path', 'data-only', 'model-only'];
const CLASS_SET = new Set(CLASSES);
const PRIORITIES = ['P0', 'P1', 'P2', 'none'];
const PRIORITY_SET = new Set(PRIORITIES);
const ADAPTER_COMMAND = 'cargo run -q -p l2-c4-conformance -- --list-supported';
const PENDING_STATUS_RE = /pending model correction/i;
const FOLLOW_UP_STATUS_RE = /follow-up|parity|verify/i;
const OPEN_STATUS_RE = /open/i;
const HARNESS = {
  D1: 'headless l2-server + temp SQLite DB (character progression/skill-state flow)',
  D2: 'headless l2-server + TCP player client + temp SQLite DB (shop/trade session state)',
  D3: 'headless l2-server + temp SQLite DB (combat/cast/toggle state)',
  D4: 'headless l2-server + TCP player client (world-tick movement/spawn/NPC-AI state)',
  D5: 'headless l2-server + TCP player client (karma/dialog/teleport flow)',
  D6: 'headless l2-server + TCP player client + temp SQLite DB (clan/siege/event state)',
  D7: 'headless l2-server + TCP player client + temp SQLite DB (quest state machine)',
  D8: 'headless l2-server harness (runtime state)',
};

function fail(message, code) {
  console.error('ERROR: ' + message);
  process.exit(code);
}
function relFromRoot(file) { return path.relative(ROOT, file).split(path.sep).join('/'); }
function readJsonFile(file, label, missingCode = 2) {
  if (!fs.existsSync(file)) fail('missing ' + (label || relFromRoot(file)), missingCode);
  let text;
  try { text = fs.readFileSync(file, 'utf8'); } catch (err) { fail('cannot read ' + (label || relFromRoot(file)) + ': ' + err.message, missingCode); }
  try { return JSON.parse(text); } catch (err) { fail('cannot parse ' + (label || relFromRoot(file)) + ': ' + err.message, missingCode); }
}
function isNonEmptyString(v) { return typeof v === 'string' && v.trim().length > 0; }
function compareStr(a, b) { return a < b ? -1 : a > b ? 1 : 0; }
function parseArgs(argv) {
  const opts = { write: false, check: false, adaptersFile: null, help: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--write') opts.write = true;
    else if (arg === '--check') opts.check = true;
    else if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--adapters-file') {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) fail('--adapters-file needs a path', 2);
      opts.adaptersFile = value;
      i += 1;
    } else {
      fail('unknown argument: ' + arg + ' (expected --write, --check, --adapters-file <json> or --help)', 2);
    }
  }
  if (opts.help) return opts;
  if (opts.write && opts.check) fail('--write and --check are mutually exclusive', 2);
  if (!opts.write && !opts.check) fail('one of --write or --check is required', 2);
  return opts;
}
function printHelp() {
  console.log('Usage: node ' + REL.generator + ' --write|--check [--adapters-file <json>]');
  console.log('  --write   regenerate ' + REL.mappingJson + ' and ' + REL.mappingMd);
  console.log('  --check   validate inputs and verify mapping.json/mapping.md are in sync');
  console.log('            (validates model-corrections.json coverage: unknown/mismatched rule ids fail)');
  console.log('  --adapters-file <json>  adapter source: --list-supported shape {rules:[ruleId,...]} or');
  console.log('                          adapter-results shape {rules:[{ruleId,hasAdapter,vectors,executed,pass,fail,supported,unsupported}]};');
  console.log('                          list-only input has no counts -> adapters treated supported=0 (not executable);');
  console.log('                          default: conformance/adapter-results.json if present, else cargo --list-supported');
  console.log('Exit codes: 0 ok, 1 drift/validation mismatch, 2 missing/invalid input or cargo/infra failure.');
}

// ---------------------------------------------------------------------------
// Registry + oracle vector index
// ---------------------------------------------------------------------------
function loadRegistry() {
  const reg = readJsonFile(P.registry, REL.registry, 2);
  if (!reg || typeof reg !== 'object') fail(REL.registry + ' is not a JSON object', 2);
  if (!Array.isArray(reg.rules)) fail(REL.registry + ' has no rules[]', 2);
  const byId = new Map();
  for (const r of reg.rules) {
    if (!r || !isNonEmptyString(r.id)) fail(REL.registry + ' contains a rule without id', 2);
    if (byId.has(r.id)) fail('duplicate registry rule id: ' + r.id, 1);
    byId.set(r.id, r);
  }
  return { reg, byId };
}

function loadOracleIndex() {
  let names;
  try { names = fs.readdirSync(P.oracleDir).filter((f) => f.endsWith('.json')).sort(compareStr); }
  catch (err) { fail('cannot read ' + REL.oracleDir + ': ' + err.message, 2); }
  const fileRuleCounts = new Map();
  const ruleDiskCount = new Map();
  const ruleDiskFiles = new Map();
  let totalVectors = 0;
  for (const name of names) {
    const doc = readJsonFile(path.join(P.oracleDir, name), REL.oracleDir + '/' + name, 2);
    if (!doc || !Array.isArray(doc.vectors)) fail('oracle file ' + name + ' has no vectors[]', 2);
    const counts = {};
    for (const v of doc.vectors) {
      if (!v || !isNonEmptyString(v.ruleId)) fail('oracle file ' + name + ' has a vector without ruleId', 2);
      counts[v.ruleId] = (counts[v.ruleId] || 0) + 1;
      ruleDiskCount.set(v.ruleId, (ruleDiskCount.get(v.ruleId) || 0) + 1);
      if (!ruleDiskFiles.has(v.ruleId)) ruleDiskFiles.set(v.ruleId, new Set());
      ruleDiskFiles.get(v.ruleId).add(name);
    }
    fileRuleCounts.set(name, counts);
    totalVectors += doc.vectors.length;
  }
  return { names, fileRuleCounts, ruleDiskCount, ruleDiskFiles, totalVectors };
}

function normaliseOraclePath(p) {
  if (!isNonEmptyString(p)) return null;
  const base = path.basename(p);
  return 'oracle-vectors/' + base;
}

// Build per-rule oracle metadata from the registry and verify it against disk.
function buildRuleOracleInfo(registry, oracleIndex) {
  const ruleOracle = new Map();
  const errors = [];
  for (const r of registry.reg.rules) {
    const declaredRaw = Array.isArray(r.oracleVectors) ? r.oracleVectors : [];
    const files = [];
    for (const raw of declaredRaw) {
      const norm = normaliseOraclePath(raw);
      if (!norm) { errors.push(r.id + ': invalid oracleVectors entry ' + JSON.stringify(raw)); continue; }
      if (!files.includes(norm)) files.push(norm);
    }
    files.sort(compareStr);
    const diskFiles = [...(oracleIndex.ruleDiskFiles.get(r.id) || new Set())].map((n) => 'oracle-vectors/' + n).sort(compareStr);
    const declaredSet = new Set(files);
    const diskSet = new Set(diskFiles);
    for (const f of files) {
      if (!oracleIndex.names.includes(path.basename(f))) errors.push(r.id + ': declared oracle file does not exist on disk: ' + f);
    }
    for (const f of diskFiles) {
      if (!declaredSet.has(f)) errors.push(r.id + ': oracle file holds vectors for rule but is not listed in registry oracleVectors: ' + f);
    }
    for (const f of files) {
      if (!diskSet.has(f)) errors.push(r.id + ': registry oracleVectors lists file with no vectors for this rule: ' + f);
    }
    let fromDeclared = 0;
    for (const f of files) fromDeclared += ((oracleIndex.fileRuleCounts.get(path.basename(f)) || {})[r.id] || 0);
    const diskCount = oracleIndex.ruleDiskCount.get(r.id) || 0;
    if (fromDeclared !== diskCount) errors.push(r.id + ': oracleVectors count mismatch (declared files=' + fromDeclared + ', disk=' + diskCount + ')');
    ruleOracle.set(r.id, { files, vectors: diskCount });
  }
  for (const diskRule of oracleIndex.ruleDiskCount.keys()) {
    if (!registry.byId.has(diskRule)) errors.push('oracle vector ruleId not in registry: ' + diskRule);
  }
  return { ruleOracle, errors };
}

// ---------------------------------------------------------------------------
// Existing test coverage (curated input) validation
// ---------------------------------------------------------------------------
function loadCoverage(registry, oracleIndex) {
  const doc = readJsonFile(P.coverage, REL.coverage, 2);
  if (!doc || typeof doc !== 'object') fail(REL.coverage + ' is not a JSON object', 2);
  if (doc.schemaVersion !== 1) fail(REL.coverage + ' schemaVersion must be 1', 2);
  if (!Array.isArray(doc.tests)) fail(REL.coverage + ' missing tests[]', 2);
  if (!doc.ruleCoverage || typeof doc.ruleCoverage !== 'object') fail(REL.coverage + ' missing ruleCoverage{}', 2);
  const errors = [];
  // Resolve binary -> test source file.
  const sourceMap = new Map();
  if (doc.source && Array.isArray(doc.source.testBinaries)) {
    for (const b of doc.source.testBinaries) {
      if (!b || !isNonEmptyString(b.binary) || !isNonEmptyString(b.source)) { errors.push('coverage source.testBinaries entry invalid'); continue; }
      sourceMap.set(b.binary, b.source);
    }
  }
  const testFnsBySource = new Map();
  for (const [binary, source] of sourceMap) {
    const full = path.join(ROOT, source);
    if (!fs.existsSync(full)) { errors.push(binary + ': test source missing: ' + source); continue; }
    const text = fs.readFileSync(full, 'utf8');
    const fns = new Set();
    for (const m of text.matchAll(/#\[test\]\s*\n\s*fn\s+(\w+)\s*\(/g)) fns.add(m[1]);
    testFnsBySource.set(binary, fns);
  }
  const expectedCorpusFiles = new Map();
  const seenTests = new Set();
  const tests = [];
  for (const t of doc.tests) {
    if (!t || typeof t !== 'object') { errors.push('coverage tests[] contains a non-object'); continue; }
    if (!isNonEmptyString(t.test)) { errors.push('coverage test without name'); continue; }
    if (seenTests.has(t.test)) { errors.push('duplicate coverage test name: ' + t.test); continue; }
    seenTests.add(t.test);
    if (!isNonEmptyString(t.binary)) errors.push(t.test + ': missing binary');
    if (t.corpus !== 'fixture' && t.corpus !== 'oracle') errors.push(t.test + ': corpus must be fixture or oracle');
    if (!Number.isInteger(t.vectors) || t.vectors < 0) errors.push(t.test + ': vectors must be a non-negative integer');
    if (!Array.isArray(t.rules)) { errors.push(t.test + ': rules must be an array'); continue; }
    const rules = [];
    for (const r of t.rules) {
      if (!registry.byId.has(r)) errors.push(t.test + ': unknown rule id ' + r);
      if (rules.includes(r)) errors.push(t.test + ': duplicate rule id ' + r);
      rules.push(r);
    }
    rules.sort(compareStr);
    const entry = { binary: t.binary, test: t.test, corpus: t.corpus, vectors: t.vectors, rules };
    if (t.corpus === 'fixture') {
      if (!Array.isArray(t.fixtures) || t.fixtures.length === 0) errors.push(t.test + ': fixture test needs non-empty fixtures[]');
      else {
        for (const f of t.fixtures) {
          if (!isNonEmptyString(f) || !fs.existsSync(path.join(ROOT, f))) errors.push(t.test + ': fixture file missing: ' + f);
        }
        entry.fixtures = [...t.fixtures].sort(compareStr);
      }
    } else {
      const files = Array.isArray(t.oracleFiles) ? t.oracleFiles : null;
      if (!files) errors.push(t.test + ': oracle test needs oracleFiles[]');
      else {
        for (const f of files) {
          const base = path.basename(f);
          if (!oracleIndex.names.includes(base)) errors.push(t.test + ': oracle file missing: ' + f);
        }
        entry.oracleFiles = [...files].sort(compareStr);
        if (files.length === 0 && t.vectors !== 0) errors.push(t.test + ': empty oracleFiles requires vectors=0');
        for (const r of rules) {
          if (files.length === 0) continue;
          const found = files.some((f) => (((oracleIndex.fileRuleCounts.get(path.basename(f)) || {})[r]) || 0) > 0);
          if (!found) errors.push(t.test + ': rule ' + r + ' does not appear in its listed oracleFiles');
        }
        if (!t.vectorsByRule || typeof t.vectorsByRule !== 'object' || Array.isArray(t.vectorsByRule)) {
          errors.push(t.test + ': oracle test needs vectorsByRule{} (per-rule actually executed vector counts)');
        } else {
          let vbrSum = 0;
          for (const [r, n] of Object.entries(t.vectorsByRule)) {
            if (!rules.includes(r)) errors.push(t.test + ': vectorsByRule unknown rule ' + r);
            if (!Number.isInteger(n) || n < 0) errors.push(t.test + ': vectorsByRule[' + r + '] must be a non-negative integer');
            else vbrSum += n;
          }
          if (vbrSum !== t.vectors) errors.push(t.test + ': vectorsByRule sum ' + vbrSum + ' != vectors ' + t.vectors);
          entry.vectorsByRule = {};
          for (const r of [...rules].sort(compareStr)) {
            if (Object.prototype.hasOwnProperty.call(t.vectorsByRule, r)) entry.vectorsByRule[r] = t.vectorsByRule[r];
          }
        }
      }
    }
    tests.push(entry);
  }
  // Every #[test] fn in the listed sources must be mapped.
  for (const [binary, fns] of testFnsBySource) {
    for (const fn of fns) {
      if (!seenTests.has(fn)) errors.push(binary + ': test fn not mapped in existing-test-coverage.json: ' + fn);
    }
  }
  for (const t of tests) {
    if (!sourceMap.has(t.binary)) errors.push(t.test + ': binary not listed in coverage source.testBinaries: ' + t.binary);
    else if (!(testFnsBySource.get(t.binary) || new Set()).has(t.test)) errors.push(t.test + ': test fn not found in ' + sourceMap.get(t.binary));
  }
  // ruleCoverage must be the exact inverse of tests[].rules.
  const expectedCoverage = new Map();
  for (const t of tests) {
    for (const r of t.rules) {
      if (!expectedCoverage.has(r)) expectedCoverage.set(r, []);
      expectedCoverage.get(r).push(t.test);
    }
  }
  const declaredKeys = Object.keys(doc.ruleCoverage).sort(compareStr);
  const expectedKeys = [...expectedCoverage.keys()].sort(compareStr);
  if (declaredKeys.join('\n') !== expectedKeys.join('\n')) errors.push('coverage ruleCoverage keys do not match tests[].rules inverse');
  for (const r of expectedKeys) {
    const declared = Array.isArray(doc.ruleCoverage[r]) ? [...doc.ruleCoverage[r]].sort(compareStr) : null;
    const expected = [...expectedCoverage.get(r)].sort(compareStr);
    if (!declared) errors.push('coverage ruleCoverage[' + r + '] is not an array');
    else if (declared.join('\n') !== expected.join('\n')) errors.push('coverage ruleCoverage[' + r + '] does not match tests');
  }
  tests.sort((a, b) => compareStr(a.binary, b.binary) || compareStr(a.test, b.test));
  return { doc, tests, errors };
}
// ---------------------------------------------------------------------------
// Lead model-correction decisions (verification/c4/conformance/model-corrections.json)
// ---------------------------------------------------------------------------
// Structural problems (missing file, parse/schema) exit 2 at load time; semantic
// coverage problems (unknown rule ids, ruleIndex/decision mismatches) are returned
// in errors[] and fail validation with exit 1.
function loadModelCorrections(registry) {
  const doc = readJsonFile(P.modelCorrections, REL.modelCorrections, 2);
  if (!doc || typeof doc !== 'object') fail(REL.modelCorrections + ' is not a JSON object', 2);
  if (doc.schemaVersion !== 1) fail(REL.modelCorrections + ' schemaVersion must be 1', 2);
  if (!Array.isArray(doc.decisions) || doc.decisions.length === 0) fail(REL.modelCorrections + ' missing non-empty decisions[]', 2);
  if (!doc.ruleIndex || typeof doc.ruleIndex !== 'object' || Array.isArray(doc.ruleIndex)) fail(REL.modelCorrections + ' missing ruleIndex{}', 2);
  const errors = [];
  const decisions = [];
  const decisionById = new Map();
  for (const raw of doc.decisions) {
    if (!raw || typeof raw !== 'object') { errors.push('model-corrections decisions[] contains a non-object entry'); continue; }
    if (!isNonEmptyString(raw.id)) { errors.push('model-corrections decision missing id'); continue; }
    const id = raw.id;
    if (decisionById.has(id)) { errors.push('model-corrections duplicate decision id: ' + id); continue; }
    if (!isNonEmptyString(raw.topic)) errors.push('model-corrections ' + id + ': missing topic');
    if (!isNonEmptyString(raw.status)) errors.push('model-corrections ' + id + ': missing status');
    if (!isNonEmptyString(raw.summary)) errors.push('model-corrections ' + id + ': missing summary');
    if (!Array.isArray(raw.rules) || raw.rules.length === 0) errors.push('model-corrections ' + id + ': rules[] must be non-empty');
    const rules = [];
    for (const r of Array.isArray(raw.rules) ? raw.rules : []) {
      if (!isNonEmptyString(r)) { errors.push('model-corrections ' + id + ': invalid rule id ' + JSON.stringify(r)); continue; }
      if (!registry.byId.has(r)) errors.push('model-corrections ' + id + ': unknown rule id ' + r);
      if (rules.includes(r)) errors.push('model-corrections ' + id + ': duplicate rule id ' + r);
      rules.push(r);
    }
    if (raw.doNotTreatAsFinal !== undefined && typeof raw.doNotTreatAsFinal !== 'boolean') errors.push('model-corrections ' + id + ': doNotTreatAsFinal must be boolean when present');
    const decision = {
      id,
      topic: String(raw.topic || ''),
      status: String(raw.status || ''),
      doNotTreatAsFinal: raw.doNotTreatAsFinal === true,
      rules: [...rules].sort(compareStr),
      summary: String(raw.summary || ''),
    };
    decisions.push(decision);
    decisionById.set(id, decision);
  }
  // Pending state is data-driven and must be internally consistent:
  // status "pending model correction" <=> doNotTreatAsFinal=true. No decision id is hardcoded,
  // so flipping a decision to final (status + flag + ruleIndex flags) is sufficient for v2.1.
  for (const d of decisions) {
    const pendingByStatus = PENDING_STATUS_RE.test(d.status);
    if (pendingByStatus && !d.doNotTreatAsFinal) errors.push('model-corrections ' + d.id + ': pending-model-correction status requires doNotTreatAsFinal=true');
    if (!pendingByStatus && d.doNotTreatAsFinal) errors.push('model-corrections ' + d.id + ': doNotTreatAsFinal=true requires a pending-model-correction status');
  }
  // ruleIndex validation + canonical entry ordering.
  const ruleIndex = new Map();
  for (const ruleId of Object.keys(doc.ruleIndex).sort(compareStr)) {
    if (!registry.byId.has(ruleId)) errors.push('model-corrections ruleIndex has unknown rule id ' + ruleId);
    const rawEntries = doc.ruleIndex[ruleId];
    if (!Array.isArray(rawEntries) || rawEntries.length === 0) { errors.push('model-corrections ruleIndex[' + ruleId + '] must be a non-empty array'); continue; }
    const entries = [];
    for (const raw of rawEntries) {
      if (!raw || typeof raw !== 'object') { errors.push('model-corrections ruleIndex[' + ruleId + '] contains a non-object entry'); continue; }
      if (!isNonEmptyString(raw.id)) { errors.push('model-corrections ruleIndex[' + ruleId + '] entry missing id'); continue; }
      const d = decisionById.get(raw.id);
      if (!d) { errors.push('model-corrections ruleIndex[' + ruleId + '] references unknown decision ' + raw.id); continue; }
      if (!isNonEmptyString(raw.status)) errors.push('model-corrections ruleIndex[' + ruleId + '][' + raw.id + '] missing status');
      if (raw.doNotTreatAsFinal !== undefined && typeof raw.doNotTreatAsFinal !== 'boolean') errors.push('model-corrections ruleIndex[' + ruleId + '][' + raw.id + '] doNotTreatAsFinal must be boolean when present');
      const status = String(raw.status || '');
      const doNotTreatAsFinal = raw.doNotTreatAsFinal === true;
      if (status !== d.status) errors.push('model-corrections ruleIndex[' + ruleId + '][' + raw.id + '] status does not match decision status');
      if (doNotTreatAsFinal !== d.doNotTreatAsFinal) errors.push('model-corrections ruleIndex[' + ruleId + '][' + raw.id + '] doNotTreatAsFinal does not match decision');
      if (!d.rules.includes(ruleId)) errors.push('model-corrections ruleIndex[' + ruleId + '][' + raw.id + '] rule is not listed in decision ' + d.id + '.rules');
      entries.push({ id: raw.id, status, doNotTreatAsFinal });
    }
    entries.sort((a, b) => compareStr(a.id, b.id));
    const seenIds = new Set();
    for (const e of entries) { if (seenIds.has(e.id)) errors.push('model-corrections ruleIndex[' + ruleId + '] duplicate decision ' + e.id); seenIds.add(e.id); }
    ruleIndex.set(ruleId, entries);
  }
  // Coverage: every decision rule must be present in ruleIndex and vice versa.
  for (const d of decisions) {
    for (const ruleId of d.rules) {
      const entries = ruleIndex.get(ruleId);
      if (!entries || !entries.some((e) => e.id === d.id)) errors.push('model-corrections coverage: decision ' + d.id + ' rule ' + ruleId + ' missing from ruleIndex');
    }
  }
  // Canonical per-rule status buckets (pending > follow-up > open > no-change; matches report semantics).
  const allRuleIds = [...ruleIndex.keys()].sort(compareStr);
  const pendingModelCorrection = [];
  const open = [];
  const followUp = [];
  const noChange = [];
  const byStatusMap = new Map();
  const byDecisionMap = new Map();
  for (const d of decisions) byDecisionMap.set(d.id, 0);
  for (const ruleId of allRuleIds) {
    const entries = ruleIndex.get(ruleId);
    const isPending = entries.some((e) => e.doNotTreatAsFinal || PENDING_STATUS_RE.test(e.status));
    const isFollowUp = !isPending && entries.some((e) => FOLLOW_UP_STATUS_RE.test(e.status));
    const isOpen = !isPending && !isFollowUp && entries.some((e) => OPEN_STATUS_RE.test(e.status));
    if (isPending) pendingModelCorrection.push(ruleId);
    else if (isFollowUp) followUp.push(ruleId);
    else if (isOpen) open.push(ruleId);
    else noChange.push(ruleId);
    for (const e of entries) {
      byStatusMap.set(e.status, (byStatusMap.get(e.status) || 0) + 1);
      byDecisionMap.set(e.id, (byDecisionMap.get(e.id) || 0) + 1);
    }
  }
  for (const d of decisions) {
    if (!d.doNotTreatAsFinal) continue;
    for (const ruleId of d.rules) {
      const entry = (ruleIndex.get(ruleId) || []).find((e) => e.id === d.id);
      if (entry && !entry.doNotTreatAsFinal) errors.push('model-corrections ' + d.id + ' ruleIndex entry for ' + ruleId + ' must be doNotTreatAsFinal=true');
    }
  }
  const byStatus = {};
  for (const key of [...byStatusMap.keys()].sort(compareStr)) byStatus[key] = byStatusMap.get(key);
  const byDecision = {};
  for (const d of [...decisions].sort((a, b) => compareStr(a.id, b.id))) byDecision[d.id] = byDecisionMap.get(d.id);
  const totals = {
    decisions: decisions.length,
    rulesWithDecision: allRuleIds.length,
    pendingModelCorrection,
    pendingModelCorrectionCount: pendingModelCorrection.length,
    open,
    openCount: open.length,
    followUp,
    followUpCount: followUp.length,
    noChange,
    noChangeCount: noChange.length,
    byStatus,
    byDecision,
  };
  return { doc, decisions: [...decisions].sort((a, b) => compareStr(a.id, b.id)), decisionById, ruleIndex, totals, errors };
}

// Per-rule modelCorrection summary derived from ruleIndex; short summary uses the
// public-safe decision topics (not full decision prose).
function modelCorrectionFor(ruleId, modelCorrections) {
  const entries = modelCorrections.ruleIndex.get(ruleId) || [];
  if (entries.length === 0) {
    return { decisionIds: [], statuses: [], doNotTreatAsFinal: false, summary: 'no lead decision recorded' };
  }
  const doNotTreatAsFinal = entries.some((e) => e.doNotTreatAsFinal || PENDING_STATUS_RE.test(e.status));
  const parts = entries.map((e) => {
    const d = modelCorrections.decisionById.get(e.id);
    return e.id + ': ' + String(d && d.topic ? d.topic : e.id);
  });
  let summary = parts.join('; ');
  if (doNotTreatAsFinal) summary = 'pending model correction - do not treat current model as final. ' + summary;
  return {
    decisionIds: entries.map((e) => e.id),
    statuses: entries.map((e) => e.status),
    doNotTreatAsFinal,
    summary,
  };
}

// ---------------------------------------------------------------------------
// Adapter list resolution
// ---------------------------------------------------------------------------
function resolveAdapterFile(opts) {
  if (opts.adaptersFile) {
    const raw = opts.adaptersFile;
    if (path.isAbsolute(raw)) {
      if (!fs.existsSync(raw)) fail('missing --adapters-file ' + raw, 2);
      return raw;
    }
    const fromCwd = path.resolve(process.cwd(), raw);
    if (fs.existsSync(fromCwd)) return fromCwd;
    const fromRoot = path.resolve(ROOT, raw);
    if (fs.existsSync(fromRoot)) return fromRoot;
    fail('missing --adapters-file ' + raw, 2);
  }
  if (fs.existsSync(P.adapterResults)) return P.adapterResults;
  return null;
}

// Parse an adapter source. Accepts:
//   - --list-supported shape {rules:[ruleId,...]} -> registration only (countsAvailable=false);
//   - runner / adapter-results shape {rules:[{ruleId, hasAdapter, vectors, executed, pass, fail,
//     supported, unsupported}, ...]} -> registration + per-rule execution counts.
// `supported` is pass+fail (computed when the runner predates the field). Registration alone never
// makes a rule executable; callers must use supported>0 for executable adapter coverage.
function parseAdapterDoc(doc, label) {
  if (!doc || typeof doc !== 'object') fail(label + ' is not a JSON object', 2);
  if (!Array.isArray(doc.rules)) fail(label + ' has no rules[]', 2);
  if (doc.rules.every((r) => typeof r === 'string')) {
    if (!doc.rules.every(isNonEmptyString)) fail(label + ' contains an invalid rule entry', 2);
    return { rules: [...new Set(doc.rules)].sort(compareStr), countsAvailable: false, counts: new Map(), errors: [] };
  }
  if (!doc.rules.every((r) => r && typeof r === 'object' && typeof r.ruleId === 'string')) {
    fail(label + ' rules[] is neither ruleId strings nor rule objects', 2);
  }
  const errors = [];
  const hasCounts = doc.rules.some((r) => typeof r.pass === 'number' && typeof r.fail === 'number');
  const hasHasAdapter = doc.rules.some((r) => typeof r.hasAdapter === 'boolean');
  const hasExecuted = doc.rules.some((r) => typeof r.executed === 'number');
  const registeredSet = new Set();
  const counts = new Map();
  const intField = (row, key, ruleId, required) => {
    if (row[key] === undefined) {
      if (required) errors.push(label + ' rule ' + ruleId + ': missing ' + key);
      return 0;
    }
    if (!Number.isInteger(row[key]) || row[key] < 0) { errors.push(label + ' rule ' + ruleId + ': ' + key + ' must be a non-negative integer'); return 0; }
    return row[key];
  };
  for (const r of doc.rules) {
    if (!isNonEmptyString(r.ruleId)) { errors.push(label + ' contains an invalid rule entry'); continue; }
    const ruleId = r.ruleId;
    let reg;
    if (hasHasAdapter) reg = r.hasAdapter === true;
    else if (hasExecuted) reg = (Number(r.executed) || 0) > 0;
    else reg = true;
    if (reg) registeredSet.add(ruleId);
    if (hasCounts) {
      const vectors = intField(r, 'vectors', ruleId, false);
      const executed = intField(r, 'executed', ruleId, false);
      const pass = intField(r, 'pass', ruleId, true);
      const fail = intField(r, 'fail', ruleId, true);
      const unsupported = intField(r, 'unsupported', ruleId, false);
      const supported = r.supported === undefined ? pass + fail : intField(r, 'supported', ruleId, false);
      if (supported !== pass + fail) errors.push(label + ' rule ' + ruleId + ': supported (' + supported + ') != pass+fail (' + (pass + fail) + ')');
      if (executed !== supported + unsupported) errors.push(label + ' rule ' + ruleId + ': executed (' + executed + ') != supported+unsupported (' + (supported + unsupported) + ')');
      if (!reg && (executed > 0 || supported > 0 || unsupported > 0)) errors.push(label + ' rule ' + ruleId + ': non-adapter row has execution counts');
      counts.set(ruleId, { vectors, executed, pass, fail, unsupported, supported });
    }
  }
  const rules = [...registeredSet].sort(compareStr);
  if (hasCounts) {
    for (const ruleId of rules) if (!counts.has(ruleId)) errors.push(label + ' missing counts row for registered adapter rule ' + ruleId);
  }
  return { rules, countsAvailable: hasCounts, counts, errors };
}

function resolveAdapterRules(opts) {
  const file = resolveAdapterFile(opts);
  if (file) {
    const label = relFromRoot(file);
    const doc = readJsonFile(file, label, 2);
    const parsed = parseAdapterDoc(doc, label);
    if (parsed.errors.length > 0) {
      console.error('VALIDATION FAILED (adapter input):');
      for (const e of parsed.errors) console.error('  - ' + e);
      process.exit(1);
    }
    return { rules: parsed.rules, countsAvailable: parsed.countsAvailable, counts: parsed.counts, origin: 'file', file: label };
  }
  const res = spawnSync('cargo', ['run', '-q', '-p', 'l2-c4-conformance', '--', '--list-supported'], {
    cwd: ROOT,
    env: process.env,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  if (res.error) fail('failed to run cargo --list-supported: ' + res.error.message, 2);
  if (res.status !== 0) fail('cargo --list-supported exited with status ' + res.status + ':\n' + String(res.stderr || '').trim(), 2);
  let doc;
  try { doc = JSON.parse(res.stdout); } catch (err) { fail('cargo --list-supported produced invalid JSON: ' + err.message + '\nstdout: ' + String(res.stdout).slice(0, 400), 2); }
  const parsed = parseAdapterDoc(doc, 'cargo --list-supported output');
  return { rules: parsed.rules, countsAvailable: parsed.countsAvailable, counts: parsed.counts, origin: 'cargo', file: null };
}

// ---------------------------------------------------------------------------
// Classification + reasons + mapping assembly
// ---------------------------------------------------------------------------
function classificationInputs(rule, existingTests, adapterInfo, oracleInfo) {
  const pureCore = Array.isArray(rule.rustImpl && rule.rustImpl.pureCore) ? rule.rustImpl.pureCore : [];
  const runtime = Array.isArray(rule.rustImpl && rule.rustImpl.runtime) ? rule.rustImpl.runtime : [];
  const divClasses = [...new Set((rule.knownDivergences || []).map((d) => d && d.classification).filter(isNonEmptyString))].sort(compareStr);
  // Documented gap classes: after PR #473 arbitration some entries moved from implementation_gap to
  // runtime_gap; both record a documented runtime gap with no executable pure-core path.
  const hasRefImplGap = divClasses.includes('reference_divergence') || divClasses.includes('implementation_gap') || divClasses.includes('runtime_gap');
  const isDataAudit = rule.classification === 'data-verified' || rule.leanStatus === 'data-invariant';
  const hasExisting = existingTests.length > 0;
  const adapterRegistered = adapterInfo.registered === true;
  const adapterSupported = adapterInfo.supported || 0;
  return { pureCore, runtime, divClasses, hasRefImplGap, isDataAudit, hasExisting, adapterRegistered, adapterSupported };
}

function classifyRule(rule, inputs) {
  // vector-executable requires an existing Rust test covering the rule OR an adapter that produced at
  // least one supported (pass+fail) vector. A registered adapter that returns Unsupported for every
  // vector is NOT executable coverage; the rule falls through to the classes below.
  // Precedence: executable > known-divergence > uncovered > runtime-path > data-only > model-only.
  // known-divergence requires no pure-core executor (rustImpl.pureCore empty).
  // Pure-core rules with no executor are uncovered (adapter pending), even when they carry
  // known divergences, because an executable pure path exists.
  if (inputs.hasExisting || inputs.adapterSupported > 0) return 'vector-executable';
  if (inputs.pureCore.length === 0 && inputs.hasRefImplGap) return 'known-divergence';
  if (inputs.pureCore.length > 0) return 'uncovered';
  // data-only before runtime-path: data-verified/data-invariant rules whose runtime references are
  // data-loader/wiring and whose vectors are data-audit snapshots do not need a headless/TCP/DB harness;
  // runtime-path applies only to genuine runtime behavior.
  if (inputs.isDataAudit) return 'data-only';
  if (inputs.runtime.length > 0) return 'runtime-path';
  return 'model-only';
}

function handoffPriorityFor(clazz, gapStatus) {
  if (clazz !== 'uncovered' && clazz !== 'runtime-path') return 'none';
  if (gapStatus === 'open') return 'P0';
  if (gapStatus === 'partial') return 'P1';
  if (gapStatus === 'closed') return 'P2';
  return 'P1';
}

function adapterReasonNote(adapterInfo) {
  if (!adapterInfo.registered) return null;
  if (!adapterInfo.countsAvailable) return 'adapter registered but adapter counts are unavailable (list-supported-only adapter input; adapter-results required for classification); treated as supported=0';
  if (adapterInfo.supported > 0) return 'l2-c4-conformance adapter supported ' + adapterInfo.supported + '/' + adapterInfo.vectors + ' vectors (pass ' + adapterInfo.pass + ', fail ' + adapterInfo.fail + ', unsupported ' + adapterInfo.unsupported + ')';
  return 'adapter registered but all ' + adapterInfo.vectors + ' vectors are Unsupported (shape/runtime limitation)';
}

function makeReason(rule, info, existingTests, oracleRun, fixtureRun, adapterInfo) {
  const { clazz, inputs, oracleVectors, oracleVectorsExecutable, oracleVectorsFileLevel } = info;
  const parts = [];
  const adapterNote = adapterReasonNote(adapterInfo);
  if (clazz === 'vector-executable') {
    if (oracleRun.length > 0) parts.push('existing oracle-corpus test(s) ' + oracleRun.join(', ') + ' execute ' + oracleVectorsExecutable + '/' + oracleVectors + ' oracle vectors' + (oracleVectorsFileLevel !== oracleVectorsExecutable ? ' (' + oracleVectorsFileLevel + ' vectors are in linked oracle files; the test filters or audits a subset)' : ''));
    if (fixtureRun.length > 0) parts.push('existing fixture-corpus test(s) ' + fixtureRun.join(', ') + ' exercise this rule; fixture coverage does not execute oracle vectors at vector level' + (oracleRun.length === 0 ? ' (0/' + oracleVectors + ' oracle vectors executed)' : ''));
    if (adapterNote) {
      if (adapterInfo.supported > 0) parts.push(adapterNote);
      else parts.push(adapterNote + '; executable only via existing test coverage');
    }
    return 'vector-executable: ' + parts.join('; ') + '.';
  }
  let reason;
  if (clazz === 'known-divergence') {
    reason = 'known-divergence: no executable pure-core path (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); documented known divergence(s) ' + (inputs.divClasses.join(', ') || 'none') + ' (reference_divergence/implementation_gap/runtime_gap present); gapStatus=' + rule.gapStatus + '; conformance is intentionally divergence-recorded rather than executable.';
  } else if (clazz === 'uncovered') {
    reason = 'uncovered: pure-core implementation exists (' + inputs.pureCore.length + ' symbol(s)) and ' + oracleVectors + ' oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution exists yet; adapter pending. gapStatus=' + rule.gapStatus + '.';
  } else if (clazz === 'runtime-path') {
    const harness = HARNESS[rule.domain] || 'headless l2-server harness';
    reason = 'runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (' + inputs.runtime.length + ' symbol(s)) and needs a ' + harness + ' harness. gapStatus=' + rule.gapStatus + '.';
  } else if (clazz === 'data-only') {
    reason = 'data-only: data-audit snapshot rule (classification=' + rule.classification + ', leanStatus=' + rule.leanStatus + ') with ' + oracleVectors + ' oracle vector(s) and no executable pure-core formula; verified by data audit rather than formula execution.';
  } else {
    reason = 'model-only: no Rust implementation (rustImpl.pureCore and runtime are empty) and not a data-audit rule; ' + oracleVectors + ' model/oracle vector(s) only (leanStatus=' + rule.leanStatus + ').';
  }
  if (adapterNote) reason = reason.replace(/\.$/, '') + '; ' + adapterNote + '; falls back to ' + clazz + '.';
  return reason;
}

function buildMapping(registry, oracleIndex, coverage, adapter, modelCorrections) {
  const adapterSet = new Set(adapter.rules);
  const testByName = new Map(coverage.tests.map((t) => [t.test, t]));
  const rules = [];
  for (const raw of registry.reg.rules) {
    const ruleId = raw.id;
    const oracleInfo = buildMapping.ruleOracle.get(ruleId);
    const existingTests = coverage.tests.filter((t) => t.rules.includes(ruleId)).map((t) => t.test).sort(compareStr);
    // Adapter registration vs executable coverage: registration alone (all vectors Unsupported) is not
    // executable; only supported (pass+fail) > 0 counts. Counts are zero when adapter-results are absent.
    const adapterInfo = { registered: adapterSet.has(ruleId), countsAvailable: adapter.countsAvailable, vectors: 0, handled: 0, supported: 0, pass: 0, fail: 0, unsupported: 0 };
    if (adapterInfo.registered && adapter.countsAvailable) {
      const row = adapter.counts.get(ruleId);
      if (row) {
        adapterInfo.vectors = row.vectors;
        adapterInfo.handled = row.executed;
        adapterInfo.supported = row.supported;
        adapterInfo.pass = row.pass;
        adapterInfo.fail = row.fail;
        adapterInfo.unsupported = row.unsupported;
      }
    }
    // Oracle vectors executed by existing oracle-corpus tests:
    // - oracleVectorsFileLevel = rule vectors in the linked oracle files (what the tests read)
    // - oracleVectorsExecutable = actually executed per-rule vectors from coverage vectorsByRule
    //   (a test may filter a file, e.g. karma-exp-wash.json 16 file vectors -> 2 executed).
    const testedFiles = new Set();
    for (const testName of existingTests) {
      const t = testByName.get(testName);
      if (!t || t.corpus !== 'oracle') continue;
      for (const f of t.oracleFiles || []) testedFiles.add(path.basename(f));
    }
    const oracleVectors = oracleInfo.vectors;
    let oracleVectorsFileLevel = 0;
    for (const base of testedFiles) oracleVectorsFileLevel += ((oracleIndex.fileRuleCounts.get(base) || {})[ruleId] || 0);
    if (oracleVectorsFileLevel > oracleVectors) oracleVectorsFileLevel = oracleVectors;
    let oracleVectorsExecutable = 0;
    for (const testName of existingTests) {
      const t = testByName.get(testName);
      if (!t || t.corpus !== 'oracle') continue;
      if (t.vectorsByRule && Object.prototype.hasOwnProperty.call(t.vectorsByRule, ruleId)) oracleVectorsExecutable += t.vectorsByRule[ruleId];
    }
    if (oracleVectorsExecutable > oracleVectors) oracleVectorsExecutable = oracleVectors;
    const inputs = classificationInputs(raw, existingTests, adapterInfo, oracleInfo);
    const clazz = classifyRule(raw, inputs);
    const oracleRun = existingTests.filter((n) => (testByName.get(n) || {}).corpus === 'oracle');
    const fixtureRun = existingTests.filter((n) => (testByName.get(n) || {}).corpus === 'fixture');
    const info = { clazz, inputs, oracleVectors, oracleVectorsExecutable, oracleVectorsFileLevel };
    const reason = makeReason(raw, info, existingTests, oracleRun, fixtureRun, adapterInfo);
    const handoffPriority = handoffPriorityFor(clazz, raw.gapStatus);
    const runtimeImpl = raw.rustImpl || {};
    rules.push({
      ruleId,
      domain: raw.domain,
      title: raw.title,
      classification: raw.classification,
      leanStatus: raw.leanStatus,
      gapStatus: raw.gapStatus,
      issue: typeof raw.issue === 'string' && raw.issue.length > 0 ? raw.issue : null,
      conformanceClass: clazz,
      reason,
      knownDivergences: Array.isArray(raw.knownDivergences) ? raw.knownDivergences.length : 0,
      handoffPriority,
      modelCorrection: modelCorrectionFor(ruleId, modelCorrections),
      rustImpl: {
        pureCore: Array.isArray(runtimeImpl.pureCore) ? [...runtimeImpl.pureCore] : [],
        runtime: Array.isArray(runtimeImpl.runtime) ? [...runtimeImpl.runtime] : [],
      },
      oracleFiles: [...oracleInfo.files],
      oracleVectors,
      oracleVectorsExecutable,
      oracleVectorsFileLevel,
      executor: {
        existingTests,
        adapter: adapterInfo.registered,
        adapterRegistered: adapterInfo.registered,
        adapterVectors: adapterInfo.vectors,
        adapterHandled: adapterInfo.handled,
        adapterSupported: adapterInfo.supported,
        adapterPass: adapterInfo.pass,
        adapterFail: adapterInfo.fail,
        adapterUnsupported: adapterInfo.unsupported,
        oracleVectors,
        oracleVectorsExecutable,
        oracleVectorsFileLevel,
        oracleFiles: [...oracleInfo.files],
      },
    });
  }
  rules.sort((a, b) => compareStr(a.domain, b.domain) || compareStr(a.ruleId, b.ruleId));
  const domains = [...new Set(rules.map((r) => r.domain))].sort(compareStr);
  const zeroByClass = () => { const o = {}; for (const c of CLASSES) o[c] = 0; return o; };
  const byClass = zeroByClass();
  const byDomain = {};
  for (const d of domains) byDomain[d] = { rules: 0, byClass: zeroByClass() };
  for (const r of rules) {
    byClass[r.conformanceClass] += 1;
    byDomain[r.domain].rules += 1;
    byDomain[r.domain].byClass[r.conformanceClass] += 1;
  }
  const tests = coverage.tests.map((t) => {
    const entry = { binary: t.binary, test: t.test, corpus: t.corpus, vectors: t.vectors, rules: [...t.rules] };
    if (t.corpus === 'fixture') entry.fixtures = [...(t.fixtures || [])];
    else {
      entry.oracleFiles = [...(t.oracleFiles || [])];
      if (t.vectorsByRule) entry.vectorsByRule = { ...t.vectorsByRule };
    }
    return entry;
  });
  const adapterRegisteredRules = rules.filter((r) => r.executor.adapterRegistered);
  const adapterExecutableRules = rules.filter((r) => r.executor.adapterSupported > 0);
  const adapterAllUnsupportedRules = rules.filter((r) => r.executor.adapterRegistered && r.executor.adapterSupported === 0);
  const totals = {
    rules: rules.length,
    byClass,
    byDomain,
    oracleFiles: oracleIndex.names.length,
    oracleVectors: oracleIndex.totalVectors,
    existingTestRules: rules.filter((r) => r.executor.existingTests.length > 0).length,
    adapterRules: adapterRegisteredRules.length,
    adapterRulesWithExecution: adapterExecutableRules.length,
    adapterRulesAllUnsupported: adapterAllUnsupportedRules.length,
    adapterSupportedVectors: rules.reduce((s, r) => s + r.executor.adapterSupported, 0),
    adapterUnsupportedVectors: rules.reduce((s, r) => s + r.executor.adapterUnsupported, 0),
    adapterPass: rules.reduce((s, r) => s + r.executor.adapterPass, 0),
    adapterFail: rules.reduce((s, r) => s + r.executor.adapterFail, 0),
    adapterHandledVectors: rules.reduce((s, r) => s + r.executor.adapterHandled, 0),
    uncovered: byClass['uncovered'],
    handoffP0: rules.filter((r) => r.handoffPriority === 'P0').length,
    handoffP1: rules.filter((r) => r.handoffPriority === 'P1').length,
    handoffP2: rules.filter((r) => r.handoffPriority === 'P2').length,
    existingOracleExecutedVectors: rules.reduce((s, r) => s + r.oracleVectorsExecutable, 0),
    existingOracleFileLevelVectors: rules.reduce((s, r) => s + r.oracleVectorsFileLevel, 0),
    modelCorrections: modelCorrections.totals,
  };
  return {
    schemaVersion: 1,
    source: {
      registry: REL.registry,
      oracleVectorsDir: REL.oracleDir,
      existingTestCoverage: REL.coverage,
      modelCorrections: REL.modelCorrections,
      generator: REL.generator,
      adapterList: { command: ADAPTER_COMMAND, rules: [...adapter.rules], count: adapter.rules.length, countsAvailable: adapter.countsAvailable },
      determinism: 'No timestamps, commit SHAs or machine paths; rules sorted by domain+ruleId; lists sorted; 2-space JSON with trailing newline.',
    },
    totals,
    rules,
    tests,
  };
}

// ---------------------------------------------------------------------------
// mapping.md rendering
// ---------------------------------------------------------------------------
function mdCell(v) { return String(v).replace(/\|/g, '\\|'); }
function renderMarkdown(mapping, modelCorrections) {
  const { totals, rules } = mapping;
  const domains = Object.keys(totals.byDomain);
  const out = [];
  out.push('# C4 Conformance Mapping');
  out.push('');
  out.push('Generated deterministically by `' + REL.generator + ' --write` from:');
  out.push('- `' + REL.registry + '` (' + totals.rules + ' rules)');
  out.push('- `' + REL.oracleDir + '/*.json` (' + totals.oracleFiles + ' files, ' + totals.oracleVectors + ' vectors)');
  out.push('- `' + REL.coverage + '` (' + mapping.tests.length + ' existing tests, ' + totals.existingTestRules + ' rules)');
  out.push('- `' + REL.modelCorrections + '` (' + modelCorrections.totals.decisions + ' lead decisions, ' + modelCorrections.totals.rulesWithDecision + ' rules)');
  out.push('- adapter list: `' + ADAPTER_COMMAND + '` (or `conformance/adapter-results.json` / `--adapters-file`; per-rule execution counts come from adapter-results when available)');
  out.push('');
  out.push('Do not edit this file by hand; change inputs and run `--write`, then verify with `--check`.');
  out.push('');
  out.push('## Totals by domain and conformance class');
  out.push('');
  out.push('| Domain | Rules | ' + CLASSES.join(' | ') + ' | Existing-test rules | Adapter reg. | Adapter exec. | Oracle vectors | Existing oracle executed |');
  out.push('| --- | ---: | ' + CLASSES.map(() => '---:').join(' | ') + ' | ---: | ---: | ---: | ---: | ---: |');
  for (const d of domains) {
    const dd = totals.byDomain[d];
    const rs = rules.filter((r) => r.domain === d);
    const existingOracle = rs.filter((r) => r.oracleVectorsExecutable > 0).length;
    out.push('| ' + d + ' | ' + dd.rules + ' | ' + CLASSES.map((c) => dd.byClass[c]).join(' | ') + ' | ' + rs.filter((r) => r.executor.existingTests.length > 0).length + ' | ' + rs.filter((r) => r.executor.adapterRegistered).length + ' | ' + rs.filter((r) => r.executor.adapterSupported > 0).length + ' | ' + rs.reduce((s, r) => s + r.oracleVectors, 0) + ' | ' + existingOracle + ' rules / ' + rs.reduce((s, r) => s + r.oracleVectorsExecutable, 0) + ' vectors |');
  }
  out.push('| **Total** | ' + totals.rules + ' | ' + CLASSES.map((c) => totals.byClass[c]).join(' | ') + ' | ' + totals.existingTestRules + ' | ' + totals.adapterRules + ' | ' + totals.adapterRulesWithExecution + ' | ' + totals.oracleVectors + ' | ' + rules.filter((r) => r.oracleVectorsExecutable > 0).length + ' rules / ' + rules.reduce((s, r) => s + r.oracleVectorsExecutable, 0) + ' vectors |');
  out.push('');
  out.push('`Adapter reg.` = registered adapters (`--list-supported` / `adapter-results.json` `hasAdapter=true`); `Adapter exec.` = registered adapters with supported (pass+fail) > 0. Registration alone with all vectors Unsupported is NOT executable coverage (see below).');
  out.push('');
  out.push('`Existing oracle executed` counts oracle vectors actually executed by existing oracle-corpus tests (`existing-test-coverage.json` `vectorsByRule`); file-level vectors in linked oracle files: **' + totals.existingOracleFileLevelVectors + '** (difference from executed: tests that filter or audit a subset, e.g. `karma-exp-wash.json` 16 file vectors -> 2 executed by `karma_death_wash_vectors_match_rust`).');
  out.push('');
  out.push('## Oracle vector execution coverage');
  out.push('');
  const oracleRules = rules.filter((r) => r.oracleVectorsExecutable > 0);
  const oracleExec = rules.reduce((s, r) => s + r.oracleVectorsExecutable, 0);
  const fixtureOnly = totals.existingTestRules - oracleRules.length;
  const adapterRegisteredRules = rules.filter((r) => r.executor.adapterRegistered);
  const adapterExecutableRules = rules.filter((r) => r.executor.adapterSupported > 0);
  const adapterAllUnsupportedRules = rules.filter((r) => r.executor.adapterRegistered && r.executor.adapterSupported === 0);
  const countsAvailable = mapping.source && mapping.source.adapterList && mapping.source.adapterList.countsAvailable === true;
  const pct = totals.oracleVectors > 0 ? ((oracleExec / totals.oracleVectors) * 100).toFixed(1) : '0.0';
  out.push('- Oracle corpus: **' + totals.oracleFiles + '** files, **' + totals.oracleVectors + '** vectors across **' + totals.rules + '** rules.');
  out.push('- Executed by existing oracle-corpus Rust tests: **' + oracleExec + '** vectors (' + pct + '%) across **' + oracleRules.length + '** rules (file-level vectors in linked oracle files: **' + totals.existingOracleFileLevelVectors + '**).');
  out.push('- Existing-test rules covered only at fixture level (oracle vectors not executed at vector level): **' + fixtureOnly + '** rules.');
  out.push('- Adapter registration vs execution: **' + totals.adapterRules + '** registered adapters; **' + totals.adapterRulesWithExecution + '** have adapter execution (at least one supported pass+fail vector); **' + totals.adapterRulesAllUnsupported + '** registered adapters return Unsupported for all their vectors (shape/runtime limitation; NOT executable adapter coverage).');
  if (countsAvailable) {
    out.push('- Adapter vector outcomes (registered adapters): **' + totals.adapterHandledVectors + '** vectors handled (including Unsupported); **' + totals.adapterSupportedVectors + '** supported (pass **' + totals.adapterPass + '**, fail **' + totals.adapterFail + '**); **' + totals.adapterUnsupportedVectors + '** Unsupported.');
    out.push('- **Registered is not executable**: `vector-executable` requires an existing Rust test covering the rule OR adapter `supported > 0`. A registered adapter whose vectors are all Unsupported falls through to its fallback class (or stays executable only via existing Rust test coverage); see the all-unsupported adapter table below.');
  } else {
    out.push('- Adapter execution counts are unavailable (list-supported-only input): all ' + totals.adapterRules + ' registered adapters are treated as `supported=0` (not executable) and fall through unless an existing Rust test covers the rule. Supply adapter-results (`--out` / `adapter-results.json`) for executable adapter classification.');
  }
  out.push('- Rules with any existing-test coverage: **' + totals.existingTestRules + '**; rules with adapter registration: **' + totals.adapterRules + '**; rules with adapter execution (supported > 0): **' + totals.adapterRulesWithExecution + '**.');
  out.push('');
  out.push('### Oracle execution by domain');
  out.push('');
  out.push('| Domain | Oracle vectors | Existing oracle executed | Existing oracle rules | Adapter reg. | Adapter exec. |');
  out.push('| --- | ---: | ---: | ---: | ---: | ---: |');
  for (const d of domains) {
    const rs = rules.filter((r) => r.domain === d);
    out.push('| ' + d + ' | ' + rs.reduce((s, r) => s + r.oracleVectors, 0) + ' | ' + rs.reduce((s, r) => s + r.oracleVectorsExecutable, 0) + ' | ' + rs.filter((r) => r.oracleVectorsExecutable > 0).length + ' | ' + rs.filter((r) => r.executor.adapterRegistered).length + ' | ' + rs.filter((r) => r.executor.adapterSupported > 0).length + ' |');
  }
  out.push('');
  if (countsAvailable) {
    out.push('### Registered adapters with all vectors Unsupported (' + adapterAllUnsupportedRules.length + ')');
    out.push('');
    out.push('These adapters are registered (`hasAdapter=true`) but every vector they handle is `Unsupported` (shape/runtime limitation). They are **not executable adapter coverage**; each rule falls through to its fallback class per the precedence (or remains executable only through existing Rust test coverage). Unsupported-shape / handoff items:');
    out.push('');
    out.push('| Rule | Domain | Vectors | Unsupported | Fallback class | Note |');
    out.push('| --- | --- | ---: | ---: | --- | --- |');
    for (const r of adapterAllUnsupportedRules) {
      let note;
      if (r.conformanceClass === 'vector-executable') note = 'adapter itself all Unsupported; executable only via existing Rust test coverage';
      else if (r.handoffPriority !== 'none') note = 'falls through to ' + r.conformanceClass + ' (' + r.handoffPriority + ' handoff)';
      else if (r.knownDivergences > 0) note = 'falls through to ' + r.conformanceClass + ' (known divergence; not executable)';
      else note = 'falls through to ' + r.conformanceClass + ' (not executable)';
      out.push('| `' + r.ruleId + '` | ' + r.domain + ' | ' + r.executor.adapterVectors + ' | ' + r.executor.adapterUnsupported + ' | ' + r.conformanceClass + ' | ' + mdCell(note) + ' |');
    }
    out.push('');
    out.push('Totals for these adapters: **' + adapterAllUnsupportedRules.length + '** registered adapters, **' + adapterAllUnsupportedRules.reduce((s, r) => s + r.executor.adapterVectors, 0) + '** vectors, all Unsupported; excluded from `adapterRulesWithExecution` and from adapter-executable coverage.');
    out.push('');
  }
  out.push('## Model correction status (lead decisions)');
  out.push('');
  out.push('Source: `' + REL.modelCorrections + '` (' + modelCorrections.totals.decisions + ' decisions, ' + modelCorrections.totals.rulesWithDecision + ' rules). Public-safe summaries; authoritative decision wording lives in the reference-arbitration/DEC register.');
  out.push('');
  const pendingDecisions = modelCorrections.decisions.filter((d) => d.doNotTreatAsFinal || PENDING_STATUS_RE.test(d.status));
  const pendingDecisionLabel = pendingDecisions.map((d) => d.id + ' ' + String(d.topic || '').split('(')[0].trim()).join(', ');
  if (pendingDecisions.length > 0) {
    out.push('> **Pending model correction (' + pendingDecisionLabel + '): do not treat the current model or oracle vectors as final for the rules listed below.** The current models and oracle vectors are provisional until pending status is flipped and the refresh is regenerated; pending state is data-driven from model-corrections.json.');
  } else {
    out.push('> **No pending model corrections:** every recorded model decision is final in this baseline.');
  }
  out.push('');
  out.push('Pending-model-correction rules (' + modelCorrections.totals.pendingModelCorrectionCount + '): ' + (modelCorrections.totals.pendingModelCorrection.length ? modelCorrections.totals.pendingModelCorrection.map((id) => '`' + id + '`').join(', ') : '_none_') + '.');
  out.push('');
  out.push('| ID | Status | Do not treat as final? | Rules | Summary (public-safe) |');
  out.push('| --- | --- | --- | --- | --- |');
  for (const d of modelCorrections.decisions) {
    const isPending = d.doNotTreatAsFinal || PENDING_STATUS_RE.test(d.status);
    out.push('| ' + d.id + ' | ' + mdCell(d.status) + ' | ' + (isPending ? '**yes - pending model correction; do not treat current model as final**' : 'no') + ' | ' + mdCell(d.rules.map((r) => '`' + r + '`').join(', ')) + ' | ' + mdCell(d.summary) + ' |');
  }
  out.push('');
  out.push('Coordination note: some coordination messages use the shorthand "party D-07"; in this table and in `' + REL.modelCorrections + '` the party rewards decision is **D-08** (D-07 is `exp.exp_mul_application`).');
  out.push('');
  const mcList = (ids) => (ids.length ? ids.map((id) => '`' + id + '`').join(', ') : 'none');
  out.push('Other model-correction counts: open=' + modelCorrections.totals.openCount + ' (' + mcList(modelCorrections.totals.open) + '); follow-up=' + modelCorrections.totals.followUpCount + ' (' + mcList(modelCorrections.totals.followUp) + '); no-change=' + modelCorrections.totals.noChangeCount + ' (' + mcList(modelCorrections.totals.noChange) + ').');
  out.push('');
  out.push('By status (rule assignments; a rule may appear under more than one decision status): ' + Object.entries(modelCorrections.totals.byStatus).map(([status, count]) => count + ' - ' + status).join('; ') + '.');
  out.push('');
  out.push('Status buckets: pending (doNotTreatAsFinal or pending-model-correction status; currently ' + (pendingDecisions.map((d) => d.id).join(', ') || 'none') + ') > follow-up (status mentions follow-up/parity/verify) > open (status mentions open) > no-change; each rule is counted in one bucket, while the by-status tally counts every rule-decision assignment.');
  out.push('');
  if (pendingDecisions.length > 0) out.push('After the reference-arbitration and model-correction changes land, regenerate mapping/report and reclassify the affected rules; pending model-correction mismatches and handoff entries (' + pendingDecisions.map((d) => d.id).join(', ') + ') remain provisional until then.');
  else out.push('No model-correction rules are pending in this baseline; after any future reference-arbitration or model-correction change, regenerate mapping/report and reclassify the affected rules.');
  out.push('');
  out.push('## Handoff lists');
  out.push('');
  out.push('`handoffPriority` is assigned only to `uncovered` (adapter pending) and `runtime-path` (runtime harness needed): P0 = gapStatus open, P1 = partial, P2 = closed. All other classes are `none`.');
  out.push('');
  const handoff = rules.filter((r) => r.handoffPriority !== 'none');
  out.push('Totals: P0=' + totals.handoffP0 + ', P1=' + totals.handoffP1 + ', P2=' + totals.handoffP2 + ' (uncovered=' + totals.uncovered + ').');
  out.push('');
  const pendingModelSet = new Set(modelCorrections.totals.pendingModelCorrection);
  if (modelCorrections.totals.pendingModelCorrectionCount > 0) out.push('Rules in `totals.modelCorrections.pendingModelCorrection` (' + modelCorrections.totals.pendingModelCorrection.map((id) => '`' + id + '`').join(', ') + ') are provisional: their conformance/handoff results are not final until pending status is flipped and the refresh is regenerated.');
  else out.push('No rules are pending model correction in this baseline (`totals.modelCorrections.pendingModelCorrection` is empty).');
  out.push('');
  for (const pr of ['P0', 'P1', 'P2']) {
    const list = handoff.filter((r) => r.handoffPriority === pr);
    out.push('### ' + pr + ' (' + list.length + ')');
    out.push('');
    if (list.length === 0) { out.push('_None._'); out.push(''); continue; }
    out.push('| Rule | Domain | Class | gapStatus | Oracle vectors | issue | Handoff note |');
    out.push('| --- | --- | --- | --- | ---: | --- | --- |');
    for (const r of list) {
      let note = r.conformanceClass === 'uncovered' ? 'pure-core exists; adapter pending' : 'no pure core; ' + (HARNESS[r.domain] || 'runtime harness') + ' needed';
      if (r.executor.adapterRegistered && r.executor.adapterSupported === 0) {
        note = (r.executor.adapterVectors > 0 ? 'adapter registered, all ' + r.executor.adapterVectors + ' vectors Unsupported; ' : 'adapter registered, counts unavailable; ') + note;
      }
      if (pendingModelSet.has(r.ruleId)) note = '**pending model correction - not final**; ' + note;
      out.push('| `' + r.ruleId + '` | ' + r.domain + ' | ' + r.conformanceClass + ' | ' + r.gapStatus + ' | ' + r.oracleVectors + ' | ' + (r.issue ? r.issue : '-') + ' | ' + mdCell(note) + ' |');
    }
    out.push('');
  }
  out.push('## Other non-executable classes');
  out.push('');
  const kd = rules.filter((r) => r.conformanceClass === 'known-divergence');
  out.push('### known-divergence (' + kd.length + ')');
  out.push('');
  out.push('No executable pure-core path; documented reference_divergence/implementation_gap/runtime_gap; intentionally divergence-recorded.');
  out.push('');
  out.push('| Rule | Domain | gapStatus | Known divergences | issue |');
  out.push('| --- | --- | --- | ---: | --- |');
  for (const r of kd) out.push('| `' + r.ruleId + '` | ' + r.domain + ' | ' + r.gapStatus + ' | ' + r.knownDivergences + ' | ' + (r.issue ? r.issue : '-') + ' |');
  out.push('');
  const dataOnly = rules.filter((r) => r.conformanceClass === 'data-only');
  out.push('### data-only (' + dataOnly.length + ')');
  out.push('');
  out.push('Data-verified/data-invariant rules whose vectors are data-audit snapshots and which have no executable pure-core formula: ' + (dataOnly.length ? dataOnly.map((r) => '`' + r.ruleId + '`').join(', ') : '_none_') + '.');
  out.push('');
  const modelOnly = rules.filter((r) => r.conformanceClass === 'model-only');
  out.push('### model-only (' + modelOnly.length + ')');
  out.push('');
  out.push('No Rust implementation at all (`rustImpl.pureCore` and `rustImpl.runtime` empty) and not a data-audit rule: ' + (modelOnly.length ? modelOnly.map((r) => '`' + r.ruleId + '`').join(', ') : '_none_') + '.');
  out.push('');
  out.push('## How to read');
  out.push('');
  out.push('- **conformanceClass** (exactly one per rule): `vector-executable` (an existing Rust test covers the rule and/or an adapter produced at least one supported pass+fail vector), `known-divergence` (no pure-core path; documented reference_divergence/implementation_gap/runtime_gap), `uncovered` (pureCore exists + oracle vectors exist; supported adapter execution pending), `runtime-path` (no pure-core executor; runtime impl needs a headless/TCP/temp-DB harness), `data-only` (data-audit snapshot rule, no executable formula), `model-only` (no Rust implementation and not data-audit).');
  out.push('- **Precedence**: executable > known-divergence > uncovered > runtime-path > data-only > model-only. `vector-executable` is true iff `existingTests` is non-empty or `adapterSupported > 0`; a registered adapter whose vectors are all Unsupported is NOT executable coverage and the rule falls through (reason records the fallback class). `known-divergence` requires an empty `rustImpl.pureCore`; a pure-core rule with no executor is `uncovered`. `data-only` applies before `runtime-path` for data-verified/data-invariant rules whose runtime references are data-loader/wiring and whose vectors are data-audit snapshots (they do not need a server/TCP/DB harness).');
  out.push('- **executor**: `existingTests` are test names from `tests[]` / `existing-test-coverage.json`; `adapterRegistered` = registered adapter membership (`--list-supported` / `adapter-results.json` `hasAdapter=true`); `adapter` is a legacy alias of `adapterRegistered`; `adapterVectors` = registered adapter vector count (0 when no adapter); `adapterHandled` = runner `executed` (all vectors handed to the adapter, including Unsupported); `adapterSupported` = pass+fail; `adapterPass`/`adapterFail`/`adapterUnsupported`; when only list-supported input is available, all adapter counts are 0 and `source.adapterList.countsAvailable=false` (adapters are not executable until adapter-results are supplied); `oracleVectors` is the rule vector count on disk; `oracleVectorsExecutable` is the subset actually executed by existing oracle-corpus tests per `existing-test-coverage.json` `vectorsByRule` (0 for fixture-only coverage); `oracleVectorsFileLevel` is the file-level rule vector count in the linked oracle files (before filtering/audit subsets); `oracleFiles` lists the rule vector files.');
  out.push('- **adapter totals**: `totals.adapterRules` = registered adapters; `adapterRulesWithExecution` = registered with supported > 0; `adapterRulesAllUnsupported` = registered with supported == 0 (all Unsupported); `adapterSupportedVectors` = pass+fail; `adapterUnsupportedVectors`; `adapterPass`; `adapterFail`; `adapterHandledVectors` = runner executed. Registered adapters with all vectors Unsupported are listed explicitly in the all-unsupported adapter table and are not counted as executable coverage.');
  out.push('- **flags**: `knownDivergences` is the count of registry divergence entries; `gapStatus` is `open`/`partial`/`closed`; `issue` is the registry issue URL or null; `handoffPriority` is `P0`/`P1`/`P2`/`none`; `rustImpl` lists repo-relative `path::symbol` entries.');
  out.push('- **modelCorrection**: per-rule lead-decision status from `' + REL.modelCorrections + '` (`{decisionIds, statuses, doNotTreatAsFinal, summary}`; empty arrays and summary `no lead decision recorded` when no decision applies). `totals.modelCorrections` lists `pendingModelCorrection` (currently pending decisions, if any - provisional; do not treat current model as final), `open`, `followUp`, `noChange`, counts and `byStatus`/`byDecision`. Pending rules are marked in the handoff tables.');
  out.push('- **tests[]** is the curated existing-test mapping copied from `' + REL.coverage + '` (fixture tests read `crates/l2-server/tests/fixtures/*.json`; oracle tests read `verification/c4/oracle-vectors/*.json` and are mapped by `vector.ruleId`).');
  out.push('- **Oracle vs fixture coverage**: fixture-corpus coverage means a rule is exercised by existing Rust tests but its oracle vectors are NOT executed at vector level; only oracle-corpus tests contribute to `oracleVectorsExecutable`. Fixture coverage still satisfies `existing-test-covers` for `vector-executable` classification.');
  out.push('- **Existing oracle coverage derivation**: each oracle test records `vectors` and `vectorsByRule` (actually executed vectors per rule; sums to `vectors`). `oracleVectorsExecutable` sums `vectorsByRule`; `oracleVectorsFileLevel` sums rule vectors in the linked oracle files. Baseline: executed **' + totals.existingOracleExecutedVectors + '**, file-level **' + totals.existingOracleFileLevelVectors + '** (unexecuted difference stays visible: e.g. `karma-exp-wash.json` 16 -> 2, `store.json` 136 -> 73 via `c4_conformance_server_pure`, which runs the integer limit/max table vectors and leaves JS-coercion/runtime store shapes unexecuted).');
  out.push('- **Regenerate/verify**: `node ' + REL.generator + ' --write` then `--check`. `--check` validates rule coverage/schema, class vocabulary, non-empty reasons, oracle counts vs disk, existing test names in sources, adapter set/counts vs the resolved adapter source (vector-executable iff existing test or adapterSupported > 0; all-unsupported adapters must not be vector-executable without existing-test coverage), model-corrections coverage (missing file or unknown/mismatched rules fail), and byte-exact `mapping.json`/`mapping.md` sync. Adapter source resolution: `--adapters-file`, else `conformance/adapter-results.json` if present, else `cargo run -q -p l2-c4-conformance -- --list-supported`.');
  out.push('');
  return out.join('\n');
}

// ---------------------------------------------------------------------------
// Validation of generated output (also used by --check)
// ---------------------------------------------------------------------------
function validateMapping(mapping, registry, oracleIndex, coverage, adapter, modelCorrections) {
  const errors = [];
  const { totals } = mapping;
  if (mapping.schemaVersion !== 1) errors.push('mapping schemaVersion must be 1');
  if (!Array.isArray(mapping.rules)) { errors.push('mapping rules[] missing'); return errors; }
  if (mapping.rules.length !== registry.reg.rules.length) errors.push('mapping rule count ' + mapping.rules.length + ' != registry ' + registry.reg.rules.length);
  const seen = new Set();
  const adapterSet = new Set(adapter.rules);
  for (const r of mapping.rules) {
    if (seen.has(r.ruleId)) errors.push('duplicate mapping rule: ' + r.ruleId);
    seen.add(r.ruleId);
    if (!registry.byId.has(r.ruleId)) errors.push('mapping contains unknown rule: ' + r.ruleId);
    if (!CLASS_SET.has(r.conformanceClass)) errors.push(r.ruleId + ': invalid conformanceClass ' + r.conformanceClass);
    if (!isNonEmptyString(r.reason)) errors.push(r.ruleId + ': empty reason');
    if (!PRIORITY_SET.has(r.handoffPriority)) errors.push(r.ruleId + ': invalid handoffPriority ' + r.handoffPriority);
    if (typeof r.knownDivergences !== 'number' || r.knownDivergences < 0) errors.push(r.ruleId + ': invalid knownDivergences count');
    if (!r.executor || typeof r.executor !== 'object') { errors.push(r.ruleId + ': missing executor'); continue; }
    if (!Array.isArray(r.executor.existingTests)) errors.push(r.ruleId + ': executor.existingTests missing');
    else {
      for (const t of r.executor.existingTests) {
        const match = coverage.tests.find((x) => x.test === t);
        if (!match) errors.push(r.ruleId + ': existingTests references unknown test ' + t);
        else if (!match.rules.includes(r.ruleId)) errors.push(r.ruleId + ': test ' + t + ' does not list this rule');
      }
      const expected = coverage.tests.filter((t) => t.rules.includes(r.ruleId)).map((t) => t.test).sort(compareStr);
      if ([...r.executor.existingTests].sort(compareStr).join('\n') !== expected.join('\n')) errors.push(r.ruleId + ': executor.existingTests does not match existing-test-coverage');
    }
    // Adapter registration vs execution counts (adapterVectors/handled/supported/pass/fail/unsupported).
    if (typeof r.executor.adapterRegistered !== 'boolean') errors.push(r.ruleId + ': executor.adapterRegistered must be boolean');
    if (typeof r.executor.adapter !== 'boolean') errors.push(r.ruleId + ': executor.adapter must be boolean');
    const adapterRegistered = r.executor.adapterRegistered === true;
    if (r.executor.adapter !== adapterRegistered) errors.push(r.ruleId + ': executor.adapter must equal adapterRegistered (legacy alias)');
    if (adapterRegistered !== adapterSet.has(r.ruleId)) errors.push(r.ruleId + ': executor.adapterRegistered does not match adapter list');
    const expectedAdapterCounts = { adapterVectors: 0, adapterHandled: 0, adapterSupported: 0, adapterPass: 0, adapterFail: 0, adapterUnsupported: 0 };
    if (adapterRegistered && adapter.countsAvailable) {
      const row = adapter.counts.get(r.ruleId);
      if (!row) errors.push(r.ruleId + ': adapter-results missing counts row for registered adapter');
      else {
        expectedAdapterCounts.adapterVectors = row.vectors;
        expectedAdapterCounts.adapterHandled = row.executed;
        expectedAdapterCounts.adapterSupported = row.supported;
        expectedAdapterCounts.adapterPass = row.pass;
        expectedAdapterCounts.adapterFail = row.fail;
        expectedAdapterCounts.adapterUnsupported = row.unsupported;
      }
    }
    for (const k of Object.keys(expectedAdapterCounts)) {
      if (r.executor[k] !== expectedAdapterCounts[k]) errors.push(r.ruleId + ': executor.' + k + ' mismatch (' + r.executor[k] + ' vs ' + expectedAdapterCounts[k] + ')');
    }
    const oracleInfo = buildMapping.ruleOracle.get(r.ruleId);
    if (!oracleInfo) { errors.push(r.ruleId + ': no oracle metadata'); continue; }
    if (r.oracleVectors !== oracleInfo.vectors) errors.push(r.ruleId + ': oracleVectors ' + r.oracleVectors + ' != disk ' + oracleInfo.vectors);
    if (r.oracleVectors !== (oracleIndex.ruleDiskCount.get(r.ruleId) || 0)) errors.push(r.ruleId + ': oracleVectors does not match disk vector count');
    if (r.executor.oracleVectors !== r.oracleVectors) errors.push(r.ruleId + ': executor.oracleVectors mismatch');
    if (r.executor.oracleVectorsExecutable !== r.oracleVectorsExecutable) errors.push(r.ruleId + ': executor.oracleVectorsExecutable mismatch');
    if (r.oracleVectorsExecutable < 0 || r.oracleVectorsExecutable > r.oracleVectors) errors.push(r.ruleId + ': oracleVectorsExecutable out of range');
    if (r.executor.oracleVectorsFileLevel !== r.oracleVectorsFileLevel) errors.push(r.ruleId + ': executor.oracleVectorsFileLevel mismatch');
    if (r.oracleVectorsFileLevel < 0 || r.oracleVectorsFileLevel > r.oracleVectors) errors.push(r.ruleId + ': oracleVectorsFileLevel out of range');
    if (r.oracleVectorsExecutable > r.oracleVectorsFileLevel) errors.push(r.ruleId + ': oracleVectorsExecutable exceeds oracleVectorsFileLevel');
    if (JSON.stringify(r.oracleFiles) !== JSON.stringify(oracleInfo.files)) errors.push(r.ruleId + ': oracleFiles mismatch');
    if (JSON.stringify(r.executor.oracleFiles) !== JSON.stringify(oracleInfo.files)) errors.push(r.ruleId + ': executor.oracleFiles mismatch');
    if (r.domain !== registry.byId.get(r.ruleId).domain) errors.push(r.ruleId + ': domain mismatch');
    if (!r.rustImpl || !Array.isArray(r.rustImpl.pureCore) || !Array.isArray(r.rustImpl.runtime)) errors.push(r.ruleId + ': rustImpl shape invalid');
    if (adapterRegistered && adapter.countsAvailable && r.executor.adapterVectors !== r.oracleVectors) errors.push(r.ruleId + ': adapterVectors != oracleVectors');
    // Class vs adapter execution: vector-executable iff existing test coverage OR adapterSupported > 0.
    const existingCovered = Array.isArray(r.executor.existingTests) && r.executor.existingTests.length > 0;
    const adapterSupported = r.executor.adapterSupported || 0;
    const shouldBeExecutable = existingCovered || adapterSupported > 0;
    if ((r.conformanceClass === 'vector-executable') !== shouldBeExecutable) errors.push(r.ruleId + ': conformanceClass must be vector-executable iff existing-test coverage OR adapterSupported>0 (got ' + r.conformanceClass + ')');
    if (adapterRegistered && adapterSupported === 0) {
      if (!existingCovered && r.conformanceClass === 'vector-executable') errors.push(r.ruleId + ': all-unsupported adapter must not be vector-executable');
      if (!r.reason.includes('adapter registered')) errors.push(r.ruleId + ': reason must note registered adapter with supported=0');
      if (adapter.countsAvailable) {
        if (!r.reason.includes('all ' + r.executor.adapterVectors + ' vectors are Unsupported')) errors.push(r.ruleId + ': reason must note all ' + r.executor.adapterVectors + ' vectors are Unsupported');
      } else if (!r.reason.includes('counts are unavailable')) errors.push(r.ruleId + ': reason must note unavailable adapter counts');
      if (!existingCovered && !r.reason.includes('falls back to ' + r.conformanceClass)) errors.push(r.ruleId + ': reason must note fallback to ' + r.conformanceClass);
    }
    if (adapterSupported > 0 && !r.reason.includes('adapter supported ' + adapterSupported + '/' + r.executor.adapterVectors)) errors.push(r.ruleId + ': reason must note adapter supported vector counts');
    const expectedMc = modelCorrectionFor(r.ruleId, modelCorrections);
    if (!r.modelCorrection || typeof r.modelCorrection !== 'object') errors.push(r.ruleId + ': missing modelCorrection');
    else if (JSON.stringify(r.modelCorrection) !== JSON.stringify(expectedMc)) errors.push(r.ruleId + ': modelCorrection does not match model-corrections.json');
  }
  for (const id of registry.byId.keys()) if (!seen.has(id)) errors.push('missing mapping rule: ' + id);
  // Sorting / totals consistency.
  for (let i = 1; i < mapping.rules.length; i += 1) {
    const a = mapping.rules[i - 1], b = mapping.rules[i];
    if (compareStr(a.domain, b.domain) > 0 || (a.domain === b.domain && compareStr(a.ruleId, b.ruleId) > 0)) { errors.push('mapping rules are not sorted by domain+ruleId'); break; }
  }
  const classCounts = {}; for (const c of CLASSES) classCounts[c] = 0;
  for (const r of mapping.rules) classCounts[r.conformanceClass] += 1;
  for (const c of CLASSES) if (totals.byClass[c] !== classCounts[c]) errors.push('totals.byClass.' + c + ' mismatch');
  if (totals.rules !== mapping.rules.length) errors.push('totals.rules mismatch');
  if (totals.oracleFiles !== oracleIndex.names.length) errors.push('totals.oracleFiles mismatch');
  if (totals.oracleVectors !== oracleIndex.totalVectors) errors.push('totals.oracleVectors mismatch');
  if (totals.existingTestRules !== mapping.rules.filter((r) => r.executor.existingTests.length > 0).length) errors.push('totals.existingTestRules mismatch');
  const registeredCount = mapping.rules.filter((r) => r.executor.adapterRegistered).length;
  const withExecCount = mapping.rules.filter((r) => r.executor.adapterSupported > 0).length;
  const allUnsupCount = mapping.rules.filter((r) => r.executor.adapterRegistered && r.executor.adapterSupported === 0).length;
  const sumExec = (key) => mapping.rules.reduce((s, r) => s + (r.executor[key] || 0), 0);
  if (totals.adapterRules !== registeredCount) errors.push('totals.adapterRules mismatch');
  if (totals.adapterRules !== adapter.rules.length) errors.push('totals.adapterRules != resolved adapter list length');
  if (totals.adapterRulesWithExecution !== withExecCount) errors.push('totals.adapterRulesWithExecution mismatch');
  if (totals.adapterRulesAllUnsupported !== allUnsupCount) errors.push('totals.adapterRulesAllUnsupported mismatch');
  if (totals.adapterRulesWithExecution + totals.adapterRulesAllUnsupported !== totals.adapterRules) errors.push('adapter rule partition mismatch');
  if (totals.adapterSupportedVectors !== sumExec('adapterSupported')) errors.push('totals.adapterSupportedVectors mismatch');
  if (totals.adapterUnsupportedVectors !== sumExec('adapterUnsupported')) errors.push('totals.adapterUnsupportedVectors mismatch');
  if (totals.adapterPass !== sumExec('adapterPass')) errors.push('totals.adapterPass mismatch');
  if (totals.adapterFail !== sumExec('adapterFail')) errors.push('totals.adapterFail mismatch');
  if (totals.adapterHandledVectors !== sumExec('adapterHandled')) errors.push('totals.adapterHandledVectors mismatch');
  if (totals.adapterSupportedVectors !== totals.adapterPass + totals.adapterFail) errors.push('adapterSupportedVectors != adapterPass + adapterFail');
  if (totals.existingOracleExecutedVectors !== mapping.rules.reduce((s, r) => s + r.oracleVectorsExecutable, 0)) errors.push('totals.existingOracleExecutedVectors mismatch');
  if (totals.existingOracleFileLevelVectors !== mapping.rules.reduce((s, r) => s + r.oracleVectorsFileLevel, 0)) errors.push('totals.existingOracleFileLevelVectors mismatch');
  if (totals.existingOracleExecutedVectors !== mapping.tests.filter((t) => t.corpus === 'oracle').reduce((s, t) => s + t.vectors, 0)) errors.push('totals.existingOracleExecutedVectors != sum of oracle test vectors');
  if (totals.adapterHandledVectors !== totals.adapterSupportedVectors + totals.adapterUnsupportedVectors) errors.push('adapterHandledVectors != adapterSupportedVectors + adapterUnsupportedVectors');
  if (!adapter.countsAvailable) {
    if (totals.adapterRulesWithExecution !== 0) errors.push('adapterRulesWithExecution must be 0 when adapter counts are unavailable');
    if (totals.adapterRulesAllUnsupported !== totals.adapterRules) errors.push('all registered adapters must be treated supported=0 when counts are unavailable');
    for (const key of ['adapterSupportedVectors', 'adapterUnsupportedVectors', 'adapterPass', 'adapterFail', 'adapterHandledVectors']) {
      if (totals[key] !== 0) errors.push('totals.' + key + ' must be 0 when adapter counts are unavailable');
    }
  }
  if (totals.uncovered !== classCounts['uncovered']) errors.push('totals.uncovered mismatch');
  for (const p of ['P0', 'P1', 'P2']) if (totals['handoff' + p] !== mapping.rules.filter((r) => r.handoffPriority === p).length) errors.push('totals.handoff' + p + ' mismatch');
  if (!mapping.source || !mapping.source.adapterList) errors.push('source.adapterList missing');
  else {
    if (JSON.stringify(mapping.source.adapterList.rules) !== JSON.stringify([...adapter.rules].sort(compareStr))) errors.push('source.adapterList.rules mismatch');
    if (mapping.source.adapterList.count !== adapter.rules.length) errors.push('source.adapterList.count mismatch');
    if (mapping.source.adapterList.countsAvailable !== adapter.countsAvailable) errors.push('source.adapterList.countsAvailable mismatch');
  }
  if (!mapping.source || mapping.source.modelCorrections !== REL.modelCorrections) errors.push('source.modelCorrections mismatch');
  if (!totals.modelCorrections || JSON.stringify(totals.modelCorrections) !== JSON.stringify(modelCorrections.totals)) errors.push('totals.modelCorrections mismatch');
  // model-corrections coverage: every rule referenced by a decision must carry the matching modelCorrection;
  // every pending (D-01/D-08) rule must be marked doNotTreatAsFinal, and per-rule flags must equal totals.
  const pendingFromRules = mapping.rules.filter((r) => r.modelCorrection && r.modelCorrection.doNotTreatAsFinal === true).map((r) => r.ruleId).sort(compareStr);
  if (JSON.stringify(pendingFromRules) !== JSON.stringify(modelCorrections.totals.pendingModelCorrection)) errors.push('pendingModelCorrection does not match per-rule doNotTreatAsFinal');
  for (const d of modelCorrections.decisions) {
    if (!d.doNotTreatAsFinal) continue;
    for (const ruleId of d.rules) {
      const r = mapping.rules.find((x) => x.ruleId === ruleId);
      if (!r || !r.modelCorrection || r.modelCorrection.doNotTreatAsFinal !== true) errors.push('model-corrections pending coverage: ' + d.id + ' rule ' + ruleId + ' is not marked doNotTreatAsFinal');
      else if (!r.modelCorrection.decisionIds.includes(d.id)) errors.push('model-corrections pending coverage: ' + d.id + ' missing from ' + ruleId + '.modelCorrection.decisionIds');
    }
  }
  for (const d of modelCorrections.decisions) {
    if (d.rules.length === 0) errors.push('model-corrections decision ' + d.id + ' has no rules');
    for (const ruleId of d.rules) {
      const r = mapping.rules.find((x) => x.ruleId === ruleId);
      if (!r || !r.modelCorrection || !r.modelCorrection.decisionIds.includes(d.id)) errors.push('model-corrections coverage: decision ' + d.id + ' rule ' + ruleId + ' not represented in mapping');
    }
  }
  if (!Array.isArray(mapping.tests) || mapping.tests.length !== coverage.tests.length) errors.push('tests[] mismatch with existing-test-coverage');
  else {
    for (let i = 0; i < mapping.tests.length; i += 1) {
      const a = mapping.tests[i], b = coverage.tests[i];
      if (a.test !== b.test || a.binary !== b.binary || a.corpus !== b.corpus || a.vectors !== b.vectors) { errors.push('tests[] entry mismatch at index ' + i); break; }
    }
  }
  return errors;
}

function validateMarkdown(mdText, modelCorrections, mapping) {
  const errors = [];
  const t = mapping.totals;
  if (t.adapterRules > 0 && !mdText.includes('Adapter registration vs execution')) errors.push('mapping.md missing adapter registration vs execution note');
  if (mapping.source && mapping.source.adapterList && mapping.source.adapterList.countsAvailable) {
    const allUnsupported = mapping.rules.filter((r) => r.executor.adapterRegistered && r.executor.adapterSupported === 0);
    if (!mdText.includes('### Registered adapters with all vectors Unsupported (' + allUnsupported.length + ')')) errors.push('mapping.md missing all-unsupported adapter section');
    for (const r of allUnsupported) if (!mdText.includes('`' + r.ruleId + '`')) errors.push('mapping.md missing all-unsupported adapter rule ' + r.ruleId);
    if (!mdText.includes('**' + t.adapterSupportedVectors + '** supported')) errors.push('mapping.md missing adapter supported vector count');
    if (!mdText.includes('Registered is not executable')) errors.push('mapping.md missing registered-not-executable explanation');
  } else if (t.adapterRules > 0 && !mdText.includes('counts are unavailable')) {
    errors.push('mapping.md missing counts-unavailable adapter note');
  }
  if (!mdText.includes('## Model correction status (lead decisions)')) errors.push('mapping.md missing model correction section');
  for (const d of modelCorrections.decisions) {
    if (!mdText.includes('| ' + d.id + ' |')) errors.push('mapping.md model correction table missing ' + d.id);
  }
  const pendingDecisions = modelCorrections.decisions.filter((d) => d.doNotTreatAsFinal || PENDING_STATUS_RE.test(d.status));
  if (pendingDecisions.length > 0) {
    if (!mdText.includes('**Pending model correction (')) errors.push('mapping.md missing pending model correction note');
    for (const d of pendingDecisions) if (!mdText.includes(d.id)) errors.push('mapping.md pending note missing decision ' + d.id);
    for (const ruleId of modelCorrections.totals.pendingModelCorrection) {
      if (!mdText.includes('`' + ruleId + '`')) errors.push('mapping.md missing pending-model-correction rule ' + ruleId);
    }
  } else {
    if (!mdText.includes('**No pending model corrections:**')) errors.push('mapping.md missing no-pending-model-corrections note');
    if (mdText.includes('**Pending model correction (')) errors.push('mapping.md still claims pending model correction');
  }
  if (modelCorrections.totals.pendingModelCorrectionCount > 0 && !mdText.includes('are provisional: their conformance/handoff results are not final')) errors.push('mapping.md missing provisional pending-rules note');
  if (!mdText.includes('party D-07') || !mdText.includes('**D-08**')) errors.push('mapping.md missing coordination shorthand note');
  return errors;
}

function firstDiff(expected, actual) {
  const e = expected.split('\n'); const a = actual.split('\n');
  const n = Math.max(e.length, a.length);
  for (let i = 0; i < n; i += 1) {
    if (e[i] !== a[i]) return { line: i + 1, expected: e[i] === undefined ? '<EOF>' : e[i], actual: a[i] === undefined ? '<EOF>' : a[i] };
  }
  return { line: -1, expected: '', actual: '' };
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) { printHelp(); process.exit(0); }
  const registry = loadRegistry();
  const oracleIndex = loadOracleIndex();
  const oracleInfo = buildRuleOracleInfo(registry, oracleIndex);
  const coverage = loadCoverage(registry, oracleIndex);
  const modelCorrections = loadModelCorrections(registry);
  const adapter = resolveAdapterRules(opts);
  const adapterRules = adapter.rules;
  // Adapter rules must be registry rules.
  const adapterUnknown = adapterRules.filter((id) => !registry.byId.has(id));
  if (adapterUnknown.length > 0) fail('adapter list contains unknown rule id(s): ' + adapterUnknown.join(', '), 1);
  const inputErrors = [...oracleInfo.errors, ...coverage.errors, ...modelCorrections.errors];
  if (inputErrors.length > 0) {
    console.error('VALIDATION FAILED (inputs):');
    for (const e of inputErrors) console.error('  - ' + e);
    process.exit(1);
  }
  // Attach per-rule oracle metadata for buildMapping/validateMapping.
  buildMapping.ruleOracle = oracleInfo.ruleOracle;
  const mapping = buildMapping(registry, oracleIndex, coverage, adapter, modelCorrections);
  const validationErrors = validateMapping(mapping, registry, oracleIndex, coverage, adapter, modelCorrections);
  if (validationErrors.length > 0) {
    console.error('VALIDATION FAILED (mapping):');
    for (const e of validationErrors) console.error('  - ' + e);
    process.exit(1);
  }
  const jsonText = JSON.stringify(mapping, null, 2) + '\n';
  const mdText = renderMarkdown(mapping, modelCorrections);
  const mdErrors = validateMarkdown(mdText, modelCorrections, mapping);
  if (mdErrors.length > 0) {
    console.error('VALIDATION FAILED (mapping.md):');
    for (const e of mdErrors) console.error('  - ' + e);
    process.exit(1);
  }
  if (opts.write) {
    fs.writeFileSync(P.mappingJson, jsonText);
    fs.writeFileSync(P.mappingMd, mdText);
    console.log('wrote ' + REL.mappingJson + ' (' + mapping.rules.length + ' rules) and ' + REL.mappingMd);
    console.log('totals: ' + CLASSES.map((c) => c + '=' + mapping.totals.byClass[c]).join(', ') + ', existingTestRules=' + mapping.totals.existingTestRules + ', handoff P0/P1/P2=' + mapping.totals.handoffP0 + '/' + mapping.totals.handoffP1 + '/' + mapping.totals.handoffP2);
    console.log('adapters: registered=' + mapping.totals.adapterRules + ', withExecution=' + mapping.totals.adapterRulesWithExecution + ', allUnsupported=' + mapping.totals.adapterRulesAllUnsupported + ', supportedVectors=' + mapping.totals.adapterSupportedVectors + ', unsupportedVectors=' + mapping.totals.adapterUnsupportedVectors + ', pass=' + mapping.totals.adapterPass + ', fail=' + mapping.totals.adapterFail + ', handledVectors=' + mapping.totals.adapterHandledVectors + ', countsAvailable=' + adapter.countsAvailable);
    console.log('model corrections: decisions=' + mapping.totals.modelCorrections.decisions + ', rulesWithDecision=' + mapping.totals.modelCorrections.rulesWithDecision + ', pendingModelCorrection=' + mapping.totals.modelCorrections.pendingModelCorrectionCount + ', open=' + mapping.totals.modelCorrections.openCount + ', followUp=' + mapping.totals.modelCorrections.followUpCount + ', noChange=' + mapping.totals.modelCorrections.noChangeCount);
    process.exit(0);
  }
  // --check: verify byte-exact sync and adapter set.
  if (!fs.existsSync(P.mappingJson)) fail('missing ' + REL.mappingJson + '; run --write first', 2);
  if (!fs.existsSync(P.mappingMd)) fail('missing ' + REL.mappingMd + '; run --write first', 2);
  const diskJson = fs.readFileSync(P.mappingJson, 'utf8');
  const diskMd = fs.readFileSync(P.mappingMd, 'utf8');
  let drift = false;
  if (diskJson !== jsonText) {
    drift = true;
    const d = firstDiff(jsonText, diskJson);
    console.error('DRIFT: ' + REL.mappingJson + ' differs from regenerated output at line ' + d.line);
    console.error('  expected: ' + d.expected);
    console.error('  actual:   ' + d.actual);
  }
  if (diskMd !== mdText) {
    drift = true;
    const d = firstDiff(mdText, diskMd);
    console.error('DRIFT: ' + REL.mappingMd + ' differs from regenerated output at line ' + d.line);
    console.error('  expected: ' + d.expected);
    console.error('  actual:   ' + d.actual);
  }
  if (drift) { console.error('run `node ' + REL.generator + ' --write` to regenerate'); process.exit(1); }
  // Adapter set/counts check against resolved adapter source (explicit file / adapter-results / cargo).
  if (JSON.stringify(mapping.source.adapterList.rules) !== JSON.stringify([...adapterRules].sort(compareStr)) || mapping.source.adapterList.countsAvailable !== adapter.countsAvailable) {
    console.error('VALIDATION FAILED: mapping adapter rules/counts do not match resolved adapter list');
    process.exit(1);
  }
  console.log('CHECK OK: ' + mapping.rules.length + ' rules, ' + mapping.totals.oracleFiles + ' oracle files, ' + mapping.totals.oracleVectors + ' oracle vectors; ' + CLASSES.map((c) => c + '=' + mapping.totals.byClass[c]).join(', ') + '; adapterRules=' + mapping.totals.adapterRules + ' registered / ' + mapping.totals.adapterRulesWithExecution + ' withExecution / ' + mapping.totals.adapterRulesAllUnsupported + ' allUnsupported; adapter vectors supported=' + mapping.totals.adapterSupportedVectors + ', unsupported=' + mapping.totals.adapterUnsupportedVectors + ', pass=' + mapping.totals.adapterPass + ', fail=' + mapping.totals.adapterFail + ' (' + adapter.origin + (adapter.file ? ' ' + adapter.file : '') + ', countsAvailable=' + adapter.countsAvailable + ')');
  console.log('model corrections OK: decisions=' + mapping.totals.modelCorrections.decisions + ', rulesWithDecision=' + mapping.totals.modelCorrections.rulesWithDecision + ', pendingModelCorrection=' + mapping.totals.modelCorrections.pendingModelCorrectionCount + ' [' + mapping.totals.modelCorrections.pendingModelCorrection.join(', ') + ']');
  process.exit(0);
}

main();
