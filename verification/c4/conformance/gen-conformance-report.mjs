#!/usr/bin/env node
// Deterministic C4 conformance report generator.
//
// Inputs (default: verification/c4/conformance/):
//   mapping.json                 gen-conformance-mapping.mjs output (316 rules)
//   adapter-results.json         l2-c4-conformance runner output
//   existing-test-results.json   run-conformance.mjs cargo test parse
//   blocking-rules.json          optional stable pass-group list
// Outputs:
//   conformance-report.json      machine-readable dashboard and rule results
//   conformance-report.md        human-readable dashboard, failures and handoff lists
//   handoff.md                   auto-populated clean-core handoff draft
//
// Usage:
//   node verification/c4/conformance/gen-conformance-report.mjs --write
//   node verification/c4/conformance/gen-conformance-report.mjs --check
//
// Determinism: no timestamps and no commit SHAs; provenance is the SHA-256 and
// byte size of each input. Output depends only on the inputs above.

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const DEFAULTS = {
  mapping: path.join(HERE, 'mapping.json'),
  adapterResults: path.join(HERE, 'adapter-results.json'),
  existingTestResults: path.join(HERE, 'existing-test-results.json'),
  blockingRules: path.join(HERE, 'blocking-rules.json'),
  runtimeWiring: path.join(HERE, 'runtime-wiring.json'),
  outJson: path.join(HERE, 'conformance-report.json'),
  outMd: path.join(HERE, 'conformance-report.md'),
  handoff: path.join(HERE, 'handoff.md'),
  handoffNotes: path.join(HERE, 'handoff-notes.md'),
  referenceDivergences: path.resolve(HERE, '../reference-divergences.json'),
  divergenceCrosswalk: path.join(HERE, 'divergence-crosswalk.json'),
  modelCorrections: path.join(HERE, 'model-corrections.json'),
};
const CLASS_ORDER = ['vector-executable', 'known-divergence', 'uncovered', 'runtime-path', 'data-only', 'model-only'];
const DOMAIN_ORDER = ['D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8'];
const PRIORITY_ORDER = ['P0', 'P1', 'P2', 'none'];
const STATUS_ORDER = ['pass', 'fail', 'unsupported', 'not-executed'];
const EXISTING_TEST_TARGETS = ['tests/c4_parity_vectors.rs', 'tests/c4_reference_vectors.rs', 'tests/c4_death_oracle_vectors.rs', 'tests/c4_damage_modifier_oracle_vectors.rs', 'tests/c4_world_oracle_vectors.rs', 'tests/c4_conformance_server_pure.rs'];

function die(message, code = 2) {
  console.error('ERROR: ' + message);
  process.exit(code);
}

function parseArgs(argv) {
  const opts = {
    write: false,
    check: false,
    help: false,
    mapping: DEFAULTS.mapping,
    adapterResults: DEFAULTS.adapterResults,
    existingTestResults: DEFAULTS.existingTestResults,
    blockingRules: DEFAULTS.blockingRules,
    runtimeWiring: DEFAULTS.runtimeWiring,
    outJson: DEFAULTS.outJson,
    outMd: DEFAULTS.outMd,
    handoff: DEFAULTS.handoff,
    handoffNotes: DEFAULTS.handoffNotes,
    referenceDivergences: DEFAULTS.referenceDivergences,
    divergenceCrosswalk: DEFAULTS.divergenceCrosswalk,
    modelCorrections: DEFAULTS.modelCorrections,
  };
  const pathOpts = {
    '--mapping': 'mapping',
    '--adapter-results': 'adapterResults',
    '--existing-test-results': 'existingTestResults',
    '--blocking-rules': 'blockingRules',
    '--runtime-wiring': 'runtimeWiring',
    '--out-json': 'outJson',
    '--out-md': 'outMd',
    '--handoff': 'handoff',
    '--handoff-notes': 'handoffNotes',
    '--reference-divergences': 'referenceDivergences',
    '--divergence-crosswalk': 'divergenceCrosswalk',
    '--model-corrections': 'modelCorrections',
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--write') opts.write = true;
    else if (arg === '--check') opts.check = true;
    else if (arg === '--help' || arg === '-h') opts.help = true;
    else if (Object.prototype.hasOwnProperty.call(pathOpts, arg)) {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) die(arg + ' needs a path');
      opts[pathOpts[arg]] = path.resolve(process.cwd(), value);
      i += 1;
    } else if (arg.startsWith('--')) {
      die('unknown argument: ' + arg);
    } else {
      die('unexpected positional argument: ' + arg);
    }
  }
  if (opts.write && opts.check) die('--write and --check are mutually exclusive');
  if (!opts.write && !opts.check) opts.check = true;
  return opts;
}

const opts = parseArgs(process.argv.slice(2));
if (opts.help) {
  console.log('Usage: node verification/c4/conformance/gen-conformance-report.mjs --write|--check [--mapping <file>] [--adapter-results <file>] [--existing-test-results <file>] [--blocking-rules <file>] [--runtime-wiring <file>] [--out-json <file>] [--out-md <file>] [--handoff <file>] [--handoff-notes <file>] [--reference-divergences <file>] [--divergence-crosswalk <file>] [--model-corrections <file>]');
  process.exit(0);
}

function displayPath(file) {
  const relative = path.relative(REPO_ROOT, file);
  return relative && !relative.startsWith('..') ? relative : file;
}

function readInput(file, label, optional = false) {
  if (!fs.existsSync(file)) {
    if (optional) return null;
    die('missing input ' + label + ' (' + displayPath(file) + '); run `node verification/c4/conformance/run-conformance.mjs --write` first', 2);
  }
  let raw;
  try {
    raw = fs.readFileSync(file);
  } catch (err) {
    die('cannot read ' + label + ': ' + err.message, 2);
  }
  let doc;
  try {
    doc = JSON.parse(raw.toString('utf8'));
  } catch (err) {
    die('cannot parse ' + label + ' (' + displayPath(file) + '): ' + err.message, 2);
  }
  return { raw, doc };
}

function sha256(buffer) {
  return crypto.createHash('sha256').update(buffer).digest('hex');
}

function num(value) {
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

function toStringList(value) {
  const list = Array.isArray(value) ? value : value === undefined || value === null ? [] : [value];
  const out = [];
  for (const item of list) {
    if (typeof item === 'string') { if (item.trim()) out.push(item.trim()); }
    else if (item && typeof item === 'object') {
      const text = item.test || item.name || item.id || item.ruleId || '';
      if (typeof text === 'string' && text.trim()) out.push(text.trim());
    }
  }
  return out;
}

function normalizeBinary(value) {
  return path.basename(String(value || '')).replace(/\.rs$/, '');
}

function sortStrings(list) {
  return list.slice().sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
}

function uniqueSorted(list) {
  return sortStrings([...new Set(list)]);
}

// Numeric percentage rounded to two decimals without locale dependence.
function pct(part, total) {
  if (!total) return 0;
  return Math.round((part / total) * 10000) / 100;
}

function formatPct(value) {
  return String(value) + '%';
}

function mdCell(value) {
  return String(value === undefined || value === null ? '' : value).replace(/\|/g, '\\|').replace(/\r?\n/g, ' ');
}

function compareText(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

function testKeys(entry) {
  const keys = [entry.name, entry.binary + '::' + entry.name, entry.binary + '.' + entry.name, entry.binary + '/' + entry.name];
  if (entry.target) {
    keys.push(entry.target + '::' + entry.name);
    const targetName = path.basename(entry.target).replace(/\.rs$/, '');
    keys.push(targetName + '::' + entry.name);
  }
  return keys;
}

function testEntrySort(a, b) {
  return compareText(a.binary, b.binary) || compareText(a.test, b.test);
}

function buildTestContext(existing, mapping) {
  const byKey = new Map();
  const byName = new Map();
  const resultEntries = [];
  for (const binary of existing.binaries) {
    if (!binary || !Array.isArray(binary.tests)) die('existing-test-results.json binary entry missing tests[]', 2);
    for (const test of binary.tests) {
      const entry = { binary: String(binary.binary || ''), target: String(binary.target || ''), name: String(test.name || ''), status: String(test.status || '') };
      if (!entry.name) continue;
      resultEntries.push(entry);
      for (const key of testKeys(entry)) {
        if (!byKey.has(key)) byKey.set(key, []);
        byKey.get(key).push(entry);
      }
      if (!byName.has(entry.name)) byName.set(entry.name, []);
      byName.get(entry.name).push(entry);
    }
  }
  const rawMappingTests = Array.isArray(mapping.tests) ? mapping.tests : [];
  const mappingTests = [];
  const mappingTestByKey = new Map();
  const testsForRule = new Map();
  const oracleTestsForRule = new Map();
  for (const raw of rawMappingTests) {
    if (!raw || typeof raw !== 'object') continue;
    const test = String(raw.test || '');
    if (!test) continue;
    const entry = {
      binary: normalizeBinary(raw.binary),
      test,
      corpus: typeof raw.corpus === 'string' ? raw.corpus : null,
      vectors: num(raw.vectors),
      rules: toStringList(raw.rules || raw.ruleIds),
      oracleFiles: toStringList(raw.oracleFiles),
      fixtures: toStringList(raw.fixtures),
    };
    mappingTests.push(entry);
    for (const key of testKeys(entry)) mappingTestByKey.set(key, entry);
    for (const ruleId of entry.rules) {
      if (!testsForRule.has(ruleId)) testsForRule.set(ruleId, []);
      testsForRule.get(ruleId).push(entry);
      if (entry.corpus === 'oracle') {
        if (!oracleTestsForRule.has(ruleId)) oracleTestsForRule.set(ruleId, []);
        oracleTestsForRule.get(ruleId).push(entry);
      }
    }
  }
  return { byKey, byName, resultEntries, mappingTests, mappingTestByKey, testsForRule, oracleTestsForRule };
}

function resolveTestRef(ctx, ref) {
  if (ref && typeof ref === 'object') {
    const binary = normalizeBinary(ref.binary || ref.target || '');
    const name = String(ref.test || ref.name || '');
    if (binary && name) {
      const direct = ctx.byKey.get(binary + '::' + name);
      if (direct && direct.length) return direct;
    }
    if (name) return ctx.byName.get(name) || [];
    return [];
  }
  const text = String(ref || '').trim();
  if (!text) return [];
  let entries = ctx.byKey.get(text) || [];
  if (entries.length === 0 && text.includes('::')) {
    const parts = text.split('::');
    const name = parts[parts.length - 1];
    const binary = normalizeBinary(parts.slice(0, -1).join('::') || '');
    const all = ctx.byName.get(name) || [];
    const filtered = binary ? all.filter((entry) => entry.binary === binary) : [];
    entries = filtered.length ? filtered : all;
  }
  if (entries.length === 0) {
    const mappingTest = ctx.mappingTestByKey.get(text);
    entries = ctx.byName.get(text) || [];
    if (mappingTest && mappingTest.binary) {
      const filtered = entries.filter((entry) => entry.binary === mappingTest.binary);
      if (filtered.length) entries = filtered;
    }
  }
  return entries;
}

function validateMapping(doc) {
  if (!doc || typeof doc !== 'object') die('mapping.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('mapping.json schemaVersion must be 1');
  if (!Array.isArray(doc.rules) || doc.rules.length === 0) die('mapping.json missing rules[]');
  if (!doc.totals || typeof doc.totals !== 'object') die('mapping.json missing totals');
  const seen = new Set();
  for (const rule of doc.rules) {
    if (!rule || typeof rule !== 'object') die('mapping.json rules[] contains a non-object entry');
    if (typeof rule.ruleId !== 'string' || !rule.ruleId) die('mapping.json rule missing ruleId');
    if (seen.has(rule.ruleId)) die('mapping.json duplicate ruleId ' + rule.ruleId);
    seen.add(rule.ruleId);
    if (typeof rule.domain !== 'string' || !rule.domain) die('mapping.json rule ' + rule.ruleId + ' missing domain');
    if (typeof rule.conformanceClass !== 'string' || !rule.conformanceClass) die('mapping.json rule ' + rule.ruleId + ' missing conformanceClass');
  }
  if (num(doc.totals.rules) !== doc.rules.length) die('mapping.json totals.rules (' + doc.totals.rules + ') does not match rules.length (' + doc.rules.length + ')');
}

function validateAdapter(doc) {
  if (!doc || typeof doc !== 'object') die('adapter-results.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('adapter-results.json schemaVersion must be 1');
  if (!Array.isArray(doc.rules)) die('adapter-results.json missing rules[]');
  if (!Array.isArray(doc.failures)) die('adapter-results.json missing failures[]');
  if (!Array.isArray(doc.unsupported)) die('adapter-results.json missing unsupported[]');
  if (!doc.totals || typeof doc.totals !== 'object') die('adapter-results.json missing totals');
  const seen = new Set();
  const sum = { vectors: 0, executed: 0, pass: 0, fail: 0, unsupported: 0 };
  for (const row of doc.rules) {
    if (!row || typeof row !== 'object') die('adapter-results.json rules[] contains a non-object entry');
    if (typeof row.ruleId !== 'string' || !row.ruleId) die('adapter-results.json rule missing ruleId');
    if (seen.has(row.ruleId)) die('adapter-results.json duplicate ruleId ' + row.ruleId);
    seen.add(row.ruleId);
    for (const key of Object.keys(sum)) {
      if (typeof row[key] !== 'number' || !Number.isFinite(row[key])) die('adapter-results.json rule ' + row.ruleId + ' missing numeric ' + key);
      sum[key] += row[key];
    }
  }
  for (const key of Object.keys(sum)) {
    if (num(doc.totals[key]) !== sum[key]) die('adapter-results.json totals.' + key + ' (' + doc.totals[key] + ') does not match sum of rules (' + sum[key] + ')');
  }
  const withAdapter = doc.rules.filter((row) => row.hasAdapter === true).length;
  if (num(doc.totals.rulesWithAdapter) !== withAdapter) die('adapter-results.json totals.rulesWithAdapter (' + doc.totals.rulesWithAdapter + ') does not match rules hasAdapter count (' + withAdapter + ')');
  if (doc.totals.supported !== undefined) {
    const supportedSum = doc.rules.reduce((total, row) => total + num(row.pass) + num(row.fail), 0);
    if (num(doc.totals.supported) !== supportedSum) die('adapter-results.json totals.supported (' + doc.totals.supported + ') does not match sum of pass+fail (' + supportedSum + ')');
  }
  if (doc.totals.rulesWithAdapterExecution !== undefined) {
    const withExecution = doc.rules.filter((row) => row.hasAdapter === true && (num(row.pass) + num(row.fail)) > 0).length;
    if (num(doc.totals.rulesWithAdapterExecution) !== withExecution) die('adapter-results.json totals.rulesWithAdapterExecution (' + doc.totals.rulesWithAdapterExecution + ') does not match rules with hasAdapter && pass+fail>0 (' + withExecution + ')');
  }
  if (num(doc.totals.rules) !== doc.rules.length) die('adapter-results.json totals.rules (' + doc.totals.rules + ') does not match rules.length (' + doc.rules.length + ')');
}

function validateExisting(doc) {
  if (!doc || typeof doc !== 'object') die('existing-test-results.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('existing-test-results.json schemaVersion must be 1');
  if (!Array.isArray(doc.binaries)) die('existing-test-results.json missing binaries[]');
  if (!doc.totals || typeof doc.totals !== 'object') die('existing-test-results.json missing totals');
  const sum = { binaries: doc.binaries.length, tests: 0, pass: 0, fail: 0, ignored: 0 };
  for (const binary of doc.binaries) {
    if (!binary || !Array.isArray(binary.tests)) die('existing-test-results.json binary entry missing tests[]');
    sum.tests += binary.tests.length;
    sum.pass += binary.tests.filter((t) => t.status === 'ok').length;
    sum.fail += binary.tests.filter((t) => t.status === 'failed').length;
    sum.ignored += binary.tests.filter((t) => t.status === 'ignored').length;
  }
  for (const key of Object.keys(sum)) {
    if (num(doc.totals[key]) !== sum[key]) die('existing-test-results.json totals.' + key + ' (' + doc.totals[key] + ') does not match binaries (' + sum[key] + ')');
  }
}

function loadBlockingRules() {
  const input = readInput(opts.blockingRules, 'blocking-rules.json', true);
  if (!input) return { raw: null, ruleIds: [], duplicates: 0 };
  const doc = input.doc;
  if (!doc || typeof doc !== 'object') die('blocking-rules.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('blocking-rules.json schemaVersion must be 1');
  if (!Array.isArray(doc.rules)) die('blocking-rules.json missing rules[]');
  const ids = [];
  for (const id of doc.rules) {
    if (typeof id !== 'string' || !id.trim()) die('blocking-rules.json rules[] entries must be non-empty rule id strings');
    ids.push(id.trim());
  }
  return { raw: input.raw, ruleIds: uniqueSorted(ids), duplicates: ids.length - new Set(ids).size };
}

function loadRuntimeWiring(blockingIds) {
  const input = readInput(opts.runtimeWiring, 'runtime-wiring.json', true);
  if (!input) {
    return {
      raw: null,
      present: false,
      counts: { total: 0, runtimeWired: 0, coreOnly: 0, dataOnly: 0 },
      byRule: new Map(),
    };
  }
  const doc = input.doc;
  if (!doc || typeof doc !== 'object' || Array.isArray(doc)) die('runtime-wiring.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('runtime-wiring.json schemaVersion must be 1');
  if (!doc.rules || typeof doc.rules !== 'object' || Array.isArray(doc.rules)) die('runtime-wiring.json missing rules object');
  const byRule = new Map();
  const counts = { total: 0, runtimeWired: 0, coreOnly: 0, dataOnly: 0 };
  const blockingSet = new Set(blockingIds || []);
  for (const [id, entry] of Object.entries(doc.rules)) {
    const status = entry && typeof entry === 'object' ? entry.status : null;
    if (status === 'runtime-wired') counts.runtimeWired += 1;
    else if (status === 'core-only') counts.coreOnly += 1;
    else if (status === 'data-only') counts.dataOnly += 1;
    else die('runtime-wiring.json invalid status for ' + id + ': ' + String(status));
    if (blockingSet.size > 0 && !blockingSet.has(id)) {
      die('runtime-wiring.json contains rule not in blocking-rules.json: ' + id);
    }
    counts.total += 1;
    byRule.set(id, status);
  }
  if (blockingSet.size > 0) {
    for (const id of blockingSet) {
      if (!byRule.has(id)) die('blocking rule missing from runtime-wiring.json: ' + id);
    }
  }
  return { raw: input.raw, present: true, counts, byRule };
}

function readOptionalText(file) {
  if (!fs.existsSync(file)) return { raw: null, text: '' };
  try {
    const raw = fs.readFileSync(file);
    return { raw, text: raw.toString('utf8') };
  } catch (err) {
    die('cannot read ' + displayPath(file) + ': ' + err.message);
  }
}

function loadReferenceDivergences() {
  const input = readInput(opts.referenceDivergences, 'verification/c4/reference-divergences.json', true);
  if (!input) return { raw: null, entries: [], byRule: new Map(), missing: true };
  const doc = input.doc;
  if (!doc || typeof doc !== 'object') die('reference-divergences.json is not a JSON object');
  if (!Array.isArray(doc.divergences)) die('reference-divergences.json missing divergences[]');
  const entries = [];
  const byRule = new Map();
  for (const raw of doc.divergences) {
    if (!raw || typeof raw !== 'object') continue;
    const ruleId = typeof raw.ruleId === 'string' ? raw.ruleId : '';
    if (!ruleId) continue;
    const entry = {
      id: String(raw.id || ''),
      ruleId,
      domain: raw.domain !== undefined ? raw.domain : null,
      classification: String(raw.classification || 'unknown'),
      severity: raw.severity !== undefined ? raw.severity : null,
      summary: String(raw.summary || ''),
      canonicalOutcome: toStringList(raw.canonicalOutcome),
      gapStatus: raw.gapStatus !== undefined ? raw.gapStatus : null,
      issue: raw.issue !== undefined ? raw.issue : null,
    };
    entries.push(entry);
    if (!byRule.has(ruleId)) byRule.set(ruleId, []);
    byRule.get(ruleId).push(entry);
  }
  for (const list of byRule.values()) list.sort((a, b) => compareText(a.id, b.id));
  entries.sort((a, b) => compareText(a.ruleId, b.ruleId) || compareText(a.id, b.id));
  return { raw: input.raw, entries, byRule, missing: false };
}

function loadDivergenceCrosswalk() {
  const input = readInput(opts.divergenceCrosswalk, 'divergence-crosswalk.json', true);
  if (!input) return { raw: null, rules: {} };
  const doc = input.doc;
  if (!doc || typeof doc !== 'object') die('divergence-crosswalk.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('divergence-crosswalk.json schemaVersion must be 1');
  if (!doc.rules || typeof doc.rules !== 'object' || Array.isArray(doc.rules)) die('divergence-crosswalk.json missing rules object');
  const allowed = ['explained', 'new-finding', 'unsupported'];
  const rules = {};
  for (const [ruleId, raw] of Object.entries(doc.rules)) {
    if (!raw || typeof raw !== 'object') die('divergence-crosswalk.json entry for ' + ruleId + ' must be an object');
    const verdict = String(raw.verdict || '');
    if (!allowed.includes(verdict)) die('divergence-crosswalk.json entry ' + ruleId + ' has invalid verdict ' + JSON.stringify(raw.verdict) + ' (expected explained|new-finding|unsupported)');
    rules[ruleId] = { verdict, divergenceIds: toStringList(raw.divergenceIds), issue: raw.issue !== undefined && raw.issue !== null && raw.issue !== '' ? String(raw.issue) : null, note: String(raw.note || '') };
  }
  return { raw: input.raw, rules };
}

function loadModelCorrections() {
  const input = readInput(opts.modelCorrections, 'model-corrections.json', true);
  if (!input) return { raw: null, present: false, decisions: [], ruleIndex: new Map(), pendingRuleIds: [], followUpRuleIds: [], openRuleIds: [], pendingDecisionIds: [], followUpDecisionIds: [], openDecisionIds: [], baselineNote: '', doNotTreatAsFinalNote: '' };
  const doc = input.doc;
  if (!doc || typeof doc !== 'object') die('model-corrections.json is not a JSON object');
  if (doc.schemaVersion !== 1) die('model-corrections.json schemaVersion must be 1');
  if (!Array.isArray(doc.decisions)) die('model-corrections.json missing decisions[]');
  const seenIds = new Set();
  const decisions = [];
  const decisionById = new Map();
  for (const raw of doc.decisions) {
    if (!raw || typeof raw !== 'object') die('model-corrections.json decisions[] contains a non-object entry');
    const id = String(raw.id || '');
    if (!id) die('model-corrections.json decision missing id');
    if (seenIds.has(id)) die('model-corrections.json duplicate decision id ' + id);
    seenIds.add(id);
    const decision = {
      id,
      topic: String(raw.topic || ''),
      status: String(raw.status || ''),
      doNotTreatAsFinal: raw.doNotTreatAsFinal === true,
      rules: toStringList(raw.rules),
      summary: String(raw.summary || ''),
    };
    decisions.push(decision);
    decisionById.set(id, decision);
  }
  const ruleIndex = new Map();
  const rawIndex = doc.ruleIndex && typeof doc.ruleIndex === 'object' && !Array.isArray(doc.ruleIndex) ? doc.ruleIndex : {};
  for (const [ruleId, entries] of Object.entries(rawIndex)) {
    if (!Array.isArray(entries)) continue;
    ruleIndex.set(ruleId, entries.map((entry) => ({ id: String(entry && entry.id || ''), status: String(entry && entry.status || ''), doNotTreatAsFinal: Boolean(entry && entry.doNotTreatAsFinal === true) })));
  }
  // Fall back to decision rule lists when the explicit ruleIndex omits a rule.
  for (const decision of decisions) {
    for (const ruleId of decision.rules) {
      if (!ruleIndex.has(ruleId)) ruleIndex.set(ruleId, [{ id: decision.id, status: decision.status, doNotTreatAsFinal: decision.doNotTreatAsFinal }]);
    }
  }
  const pendingRuleIds = [];
  const followUpRuleIds = [];
  const openRuleIds = [];
  for (const [ruleId, entries] of ruleIndex) {
    const pending = entries.some((entry) => entry.doNotTreatAsFinal || /pending model correction/i.test(entry.status));
    const followUp = entries.some((entry) => /follow-up|parity|verify/i.test(entry.status));
    const open = entries.some((entry) => /open/i.test(entry.status));
    if (pending) pendingRuleIds.push(ruleId);
    else if (followUp) followUpRuleIds.push(ruleId);
    else if (open) openRuleIds.push(ruleId);
  }
  pendingRuleIds.sort(compareText);
  followUpRuleIds.sort(compareText);
  openRuleIds.sort(compareText);
  const decisionIdsFor = (ruleIds, predicate) => uniqueSorted(ruleIds.flatMap((ruleId) => (ruleIndex.get(ruleId) || []).filter(predicate).map((entry) => entry.id)));
  return {
    raw: input.raw,
    present: true,
    decisions,
    decisionById,
    ruleIndex,
    pendingRuleIds,
    followUpRuleIds,
    openRuleIds,
    pendingDecisionIds: decisionIdsFor(pendingRuleIds, (entry) => entry.doNotTreatAsFinal || /pending model correction/i.test(entry.status)),
    followUpDecisionIds: decisionIdsFor(followUpRuleIds, (entry) => /follow-up|parity|verify/i.test(entry.status)),
    openDecisionIds: decisionIdsFor(openRuleIds, (entry) => /open/i.test(entry.status)),
    baselineNote: String(doc.baselineNote || ''),
    doNotTreatAsFinalNote: String(doc.doNotTreatAsFinalNote || ''),
  };
}

function modelStatusForEntries(entries) {
  const list = Array.isArray(entries) ? entries : [];
  const pending = list.filter((entry) => entry.doNotTreatAsFinal || /pending model correction/i.test(entry.status));
  if (pending.length > 0) {
    return { level: 'pending', label: 'pending model correction — do not treat current model as final', decisionIds: uniqueSorted(pending.map((entry) => entry.id)), doNotTreatAsFinal: true };
  }
  const followUp = list.filter((entry) => /follow-up|parity|verify/i.test(entry.status));
  if (followUp.length > 0) {
    return { level: 'follow-up', label: 'follow-up / model wording check', decisionIds: uniqueSorted(followUp.map((entry) => entry.id)), doNotTreatAsFinal: false };
  }
  const open = list.filter((entry) => /open/i.test(entry.status));
  if (open.length > 0) {
    return { level: 'open', label: 'open limitation / question', decisionIds: uniqueSorted(open.map((entry) => entry.id)), doNotTreatAsFinal: false };
  }
  return { level: null, label: null, decisionIds: uniqueSorted(list.map((entry) => entry.id)), doNotTreatAsFinal: false };
}

function summarizeRules(list) {
  const byStatus = { pass: 0, fail: 0, unsupported: 0, 'not-executed': 0 };
  const oracleVectors = { total: 0, executableByExistingOracleTests: 0, executedByExistingOracleTests: 0, adapterHandled: 0, adapterSupported: 0, unionLowerBound: 0, unionUpperBound: 0 };
  const adapter = { rulesWithAdapter: 0, rulesExecuted: 0, supported: 0, executed: 0, pass: 0, fail: 0, unsupported: 0, allUnsupportedRules: 0 };
  const existingTests = { rulesWithExistingTests: 0, rulesWithExecutedExistingTests: 0, linkedTests: 0, passedTests: 0, failedTests: 0, missingTestRefs: 0 };
  for (const rule of list) {
    if (Object.prototype.hasOwnProperty.call(byStatus, rule.status)) byStatus[rule.status] += 1;
    oracleVectors.total += rule.oracleVectors.total;
    oracleVectors.executableByExistingOracleTests += rule.oracleVectors.executableByExistingOracleTests;
    oracleVectors.executedByExistingOracleTests += rule.oracleVectors.executedByExistingOracleTests;
    oracleVectors.adapterHandled += rule.oracleVectors.adapterHandled;
    oracleVectors.adapterSupported += rule.oracleVectors.adapterSupported;
    oracleVectors.unionLowerBound += rule.oracleVectors.unionLowerBound;
    oracleVectors.unionUpperBound += rule.oracleVectors.unionUpperBound;
    if (rule.adapter.hasAdapter) adapter.rulesWithAdapter += 1;
    if (rule.adapter.executed > 0) adapter.rulesExecuted += 1;
    adapter.supported += rule.adapter.supported;
    adapter.executed += rule.adapter.executed;
    if (rule.adapter.allUnsupported) adapter.allUnsupportedRules += 1;
    adapter.pass += rule.adapter.pass;
    adapter.fail += rule.adapter.fail;
    adapter.unsupported += rule.adapter.unsupported;
    if (rule.existingTests.referenced.length > 0) existingTests.rulesWithExistingTests += 1;
    if (rule.existingTests.resolved.length > 0) existingTests.rulesWithExecutedExistingTests += 1;
    existingTests.linkedTests += rule.existingTests.resolved.length;
    existingTests.passedTests += rule.existingTests.pass;
    existingTests.failedTests += rule.existingTests.fail;
    existingTests.missingTestRefs += rule.existingTests.missing.length;
  }
  const executed = list.filter((rule) => rule.executed).length;
  const notExecuted = list.length - executed;
  return {
    rules: list.length,
    executed,
    notExecuted,
    passing: byStatus.pass,
    failing: byStatus.fail,
    unsupported: byStatus.unsupported,
    byStatus,
    oracleVectors,
    adapter,
    existingTests,
  };
}

function sumField(list, getter) {
  let total = 0;
  for (const item of list) total += num(getter(item));
  return total;
}

function handoffEntry(rule) {
  return {
    ruleId: rule.ruleId,
    domain: rule.domain,
    title: rule.title,
    conformanceClass: rule.conformanceClass,
    handoffPriority: rule.handoffPriority,
    reason: rule.reason,
    issue: rule.issue,
    status: rule.status,
    executed: rule.executed,
    oracleVectors: {
      total: rule.oracleVectors.total,
      executableByExistingOracleTests: rule.oracleVectors.executableByExistingOracleTests,
      executedByExistingOracleTests: rule.oracleVectors.executedByExistingOracleTests,
      adapterHandled: rule.oracleVectors.adapterHandled,
      adapterSupported: rule.oracleVectors.adapterSupported,
      unionLowerBound: rule.oracleVectors.unionLowerBound,
      unionUpperBound: rule.oracleVectors.unionUpperBound,
    },
    oracleFiles: rule.oracleFiles,
    existingTests: {
      referenced: rule.existingTests.referenced,
      passed: rule.existingTests.pass,
      failed: rule.existingTests.fail,
      missing: rule.existingTests.missing,
    },
    adapter: {
      expected: rule.adapter.expected,
      hasAdapter: rule.adapter.hasAdapter,
      executed: rule.adapter.executed,
      pass: rule.adapter.pass,
      fail: rule.adapter.fail,
      unsupported: rule.adapter.unsupported,
    },
    rustImpl: rule.rustImpl,
    knownDivergences: rule.knownDivergences,
    modelCorrection: rule.modelCorrection,
  };
}

function buildReport() {
  const mapping = readInput(opts.mapping, 'mapping.json');
  const adapter = readInput(opts.adapterResults, 'adapter-results.json');
  const existing = readInput(opts.existingTestResults, 'existing-test-results.json');
  validateMapping(mapping.doc);
  validateAdapter(adapter.doc);
  validateExisting(existing.doc);
  const blockingInput = loadBlockingRules();
  const runtimeWiring = loadRuntimeWiring(blockingInput.ruleIds);
  const notesInput = readOptionalText(opts.handoffNotes);
  const reference = loadReferenceDivergences();
  const crosswalk = loadDivergenceCrosswalk();
  const corrections = loadModelCorrections();
  const m = mapping.doc;
  const a = adapter.doc;
  const e = existing.doc;
  const warnings = [];
  if (m.totals.oracleFiles !== undefined && num(m.totals.oracleFiles) !== num(a.files)) {
    die('oracle file count drift: mapping.json totals.oracleFiles=' + m.totals.oracleFiles + ', adapter-results.json files=' + a.files + '; regenerate mapping and adapter artifacts', 2);
  }
  if (m.totals.oracleVectors !== undefined && num(m.totals.oracleVectors) !== num(a.totals.vectors)) {
    die('oracle vector total drift: mapping.json totals.oracleVectors=' + m.totals.oracleVectors + ', adapter-results.json totals.vectors=' + a.totals.vectors + '; regenerate mapping and adapter artifacts', 2);
  }
  if (num(a.totals.rules) !== m.rules.length) {
    die('rule count drift: mapping.json has ' + m.rules.length + ' rules, adapter-results.json has ' + a.totals.rules + '; regenerate artifacts', 2);
  }
  if (blockingInput.duplicates > 0) warnings.push('blocking-rules.json contains ' + blockingInput.duplicates + ' duplicate rule id(s)');
  const ctx = buildTestContext(e, m);
  const adapterRows = new Map();
  for (const row of a.rules) adapterRows.set(row.ruleId, row);
  const mappingIds = new Set(m.rules.map((rule) => rule.ruleId));
  for (const ruleId of adapterRows.keys()) {
    if (!mappingIds.has(ruleId)) die('adapter-results.json contains rule ' + ruleId + ' that is not present in mapping.json', 2);
  }
  const rules = [];
  const adapterMismatches = [];
  const divergenceFor = (ruleId) => reference.byRule.get(ruleId) || [];
  const crosswalkApplied = new Set();
  const assessmentFor = (ruleId, kind) => {
    const matching = divergenceFor(ruleId);
    const matchingIds = matching.map((entry) => entry.id);
    const cw = crosswalk.rules[ruleId] || null;
    if (cw) crosswalkApplied.add(ruleId);
    const divergences = matching.map((entry) => ({ id: entry.id, classification: entry.classification, severity: entry.severity, summary: entry.summary, issue: entry.issue }));
    const crosswalkIds = cw && cw.divergenceIds.length ? cw.divergenceIds : [];
    const divergenceIds = crosswalkIds.length ? crosswalkIds : matchingIds;
    if (kind === 'unsupported') {
      const related = divergenceIds.length ? 'related documented divergence(s): ' + divergenceIds.join(', ') : 'no matching reference divergence';
      const note = cw && cw.verdict === 'unsupported' && cw.note ? 'adapter limitation (not a mismatch); ' + cw.note + '; ' + related : 'adapter limitation (not a mismatch); ' + related;
      return { kind, verdict: 'unsupported', label: 'adapter limitation (not a mismatch)', matchingDivergenceIds: divergenceIds, crosswalkApplied: Boolean(cw), issue: cw ? cw.issue : null, note, divergences };
    }
    if (cw) {
      if (cw.verdict === 'new-finding' || cw.verdict === 'unsupported') {
        const newLabel = divergenceIds.length > 0 ? 'not explained by documented divergence(s) -> new handoff/issue candidate' : 'not in reference-divergences (new) -> handoff/issue candidate';
        return { kind, verdict: 'new-finding', label: newLabel, matchingDivergenceIds: divergenceIds, crosswalkApplied: true, issue: cw.issue, note: cw.note || 'existing divergence entry does not explain the current mismatches; new conformance finding.', divergences };
      }
      return { kind, verdict: 'documented', label: 'documented divergence (confirm; not new)', matchingDivergenceIds: divergenceIds, crosswalkApplied: true, issue: cw.issue || null, note: cw.note || 'documented divergence explains the current mismatches; confirm and do not treat as new.', divergences };
    }
    if (divergenceIds.length > 0) {
      return { kind, verdict: 'documented', label: 'documented divergence (confirm; not new)', matchingDivergenceIds: divergenceIds, crosswalkApplied: false, issue: null, note: 'rule has matching divergence id(s): ' + divergenceIds.join(', ') + '; confirm they explain these mismatches (not new).', divergences };
    }
    return { kind, verdict: 'new-finding', label: 'not in reference-divergences (new) -> handoff/issue candidate', matchingDivergenceIds: [], crosswalkApplied: false, issue: null, note: 'no matching divergence entry found; evaluate as a new conformance finding against Goal 5 reference truth.', divergences };
  };
  for (const mr of m.rules) {
    const ruleId = mr.ruleId;
    const domain = String(mr.domain || 'unknown');
    const conformanceClass = String(mr.conformanceClass || 'unknown');
    const handoffPriority = PRIORITY_ORDER.includes(mr.handoffPriority) ? mr.handoffPriority : 'none';
    const exec = mr.executor && typeof mr.executor === 'object' ? mr.executor : {};
    const oracleVectors = num(exec.oracleVectors !== undefined ? exec.oracleVectors : mr.oracleVectors);
    const oracleVectorsExecutable = num(exec.oracleVectorsExecutable !== undefined ? exec.oracleVectorsExecutable : mr.oracleVectorsExecutable);
    const oracleVectorsFileLevel = num(exec.oracleVectorsFileLevel !== undefined ? exec.oracleVectorsFileLevel : mr.oracleVectorsFileLevel);
    const oracleFiles = toStringList(exec.oracleFiles !== undefined ? exec.oracleFiles : mr.oracleFiles);
    const adapterExpected = exec.adapter === true;
    const row = adapterRows.get(ruleId);
    if (!row) die('adapter-results.json missing rule row for ' + ruleId + '; regenerate adapter-results.json', 2);
    if (num(row.vectors) !== oracleVectors) {
      die('oracle vector count drift for ' + ruleId + ': mapping.json=' + oracleVectors + ', adapter-results.json=' + num(row.vectors) + '; regenerate mapping and adapter artifacts', 2);
    }
    const adapterRow = {
      expected: adapterExpected,
      hasAdapter: row.hasAdapter === true,
      vectors: num(row.vectors),
      executed: num(row.executed),
      supported: num(row.pass) + num(row.fail),
      pass: num(row.pass),
      fail: num(row.fail),
      unsupported: num(row.unsupported),
      allUnsupported: row.hasAdapter === true && num(row.executed) > 0 && (num(row.pass) + num(row.fail)) === 0 && num(row.unsupported) > 0,
    };
    if (adapterRow.executed !== adapterRow.pass + adapterRow.fail + adapterRow.unsupported) {
      warnings.push('adapter row ' + ruleId + ': executed (' + adapterRow.executed + ') != pass+fail+unsupported (' + (adapterRow.pass + adapterRow.fail + adapterRow.unsupported) + ')');
    }
    if (adapterExpected !== adapterRow.hasAdapter) {
      adapterMismatches.push(ruleId);
    }
    const refs = toStringList(exec.existingTests);
    const resolvedMap = new Map();
    const unresolvedRefs = [];
    for (const ref of refs) {
      const entries = resolveTestRef(ctx, ref);
      if (entries.length === 0) { unresolvedRefs.push(ref); continue; }
      for (const entry of entries) resolvedMap.set(entry.binary + '::' + entry.name, entry);
    }
    if (refs.length === 0) {
      for (const mt of ctx.testsForRule.get(ruleId) || []) {
        const entries = resolveTestRef(ctx, mt.binary + '::' + mt.test);
        for (const entry of entries) resolvedMap.set(entry.binary + '::' + entry.name, entry);
      }
    }
    const resolved = [...resolvedMap.values()].sort((x, y) => compareText(x.binary, y.binary) || compareText(x.name, y.name));
    const existingPass = resolved.filter((entry) => entry.status === 'ok').length;
    const existingFail = resolved.filter((entry) => entry.status === 'failed').length;
    const existingIgnored = resolved.filter((entry) => entry.status === 'ignored').length;
    const oracleTestEntries = (ctx.oracleTestsForRule.get(ruleId) || []).slice().sort(testEntrySort);
    const oracleTestStatus = oracleTestEntries.map((mt) => {
      const found = resolveTestRef(ctx, mt.binary + '::' + mt.test);
      return { binary: mt.binary, test: mt.test, ran: found.length > 0, failed: found.some((entry) => entry.status === 'failed') };
    });
    const oracleTestsAllRan = oracleTestStatus.length > 0 && oracleTestStatus.every((entry) => entry.ran);
    let existingExecutedVectors = 0;
    let oracleExecutedNote = null;
    if (oracleTestEntries.length > 0) {
      if (oracleTestsAllRan) existingExecutedVectors = oracleVectorsExecutable;
      else oracleExecutedNote = 'linked oracle-corpus existing test(s) did not run in existing-test-results.json';
    } else if (oracleVectorsExecutable > 0) {
      const existingResolved = resolved.length > 0 && resolved.every((entry) => entry.status !== 'missing');
      if (existingResolved) existingExecutedVectors = oracleVectorsExecutable;
      else oracleExecutedNote = 'mapping lists executable oracle vectors but no linked oracle-corpus test ran';
    }
    if (oracleVectorsExecutable > oracleVectors) {
      warnings.push('rule ' + ruleId + ': oracleVectorsExecutable (' + oracleVectorsExecutable + ') exceeds oracleVectors (' + oracleVectors + ')');
    }
    const failedExisting = resolved.filter((entry) => entry.status === 'failed');
    const okExisting = resolved.filter((entry) => entry.status === 'ok');
    const executed = adapterRow.executed > 0 || resolved.length > 0;
    let status;
    if (adapterRow.fail > 0 || failedExisting.length > 0) status = 'fail';
    else if (adapterRow.unsupported > 0) status = 'unsupported';
    else if (adapterRow.executed > 0 || okExisting.length > 0) status = 'pass';
    else status = 'not-executed';
    const reasons = [];
    if (adapterRow.fail > 0) reasons.push('adapter: ' + adapterRow.fail + ' vector(s) failed');
    if (adapterRow.unsupported > 0) reasons.push('adapter: ' + adapterRow.unsupported + ' vector(s) unsupported');
    if (failedExisting.length > 0) reasons.push('existing test(s) failed: ' + failedExisting.map((entry) => entry.binary + '::' + entry.name).join(', '));
    if (adapterRow.executed > 0 && adapterRow.fail === 0 && adapterRow.unsupported === 0) reasons.push('adapter: ' + adapterRow.pass + '/' + adapterRow.executed + ' vector(s) passed');
    if (okExisting.length > 0) reasons.push('existing tests: ' + okExisting.length + ' passed');
    if (resolved.length > 0 && okExisting.length === 0 && failedExisting.length === 0) reasons.push('existing tests: linked test(s) did not pass (ignored)');
    if (unresolvedRefs.length > 0) reasons.push('existing test(s) not found in existing-test-results.json: ' + unresolvedRefs.join(', '));
    if (oracleExecutedNote) reasons.push(oracleExecutedNote);
    if (status === 'not-executed') {
      if (adapterExpected) reasons.push('adapter expected but executed 0 vectors');
      if (refs.length > 0 && resolved.length === 0) reasons.push('existing test executor declared but no linked test result found');
      if (refs.length === 0 && !adapterExpected) reasons.push('no executor mapped (no existing test and no adapter)');
    }
    rules.push({
      ruleId,
      domain,
      title: String(mr.title || ''),
      conformanceClass,
      handoffPriority,
      classification: mr.classification !== undefined ? mr.classification : null,
      leanStatus: mr.leanStatus !== undefined ? mr.leanStatus : null,
      issue: mr.issue !== undefined ? mr.issue : null,
      knownDivergences: Array.isArray(mr.knownDivergences) ? mr.knownDivergences.length : num(mr.knownDivergences),
      reason: String(mr.reason || ''),
      rustImpl: mr.rustImpl && typeof mr.rustImpl === 'object' ? { pureCore: toStringList(mr.rustImpl.pureCore), runtime: toStringList(mr.rustImpl.runtime) } : { pureCore: [], runtime: [] },
      blocking: false,
      executed,
      status,
      reasons,
      oracleVectors: {
        total: oracleVectors,
        executableByExistingOracleTests: oracleVectorsFileLevel,
        executedByExistingOracleTests: existingExecutedVectors,
        adapterHandled: adapterRow.executed,
        adapterSupported: adapterRow.supported,
        unionLowerBound: Math.max(adapterRow.supported, existingExecutedVectors),
        unionUpperBound: Math.min(oracleVectors, adapterRow.supported + existingExecutedVectors),
      },
      oracleFiles,
      referenceDivergenceIds: divergenceFor(ruleId).map((entry) => entry.id),
      divergenceAssessment: adapterRow.fail > 0 || adapterRow.unsupported > 0 ? assessmentFor(ruleId, adapterRow.fail > 0 ? 'mismatch' : 'unsupported') : null,
      modelCorrection: modelStatusForEntries(corrections.ruleIndex.get(ruleId) || []),
      adapter: adapterRow,
      existingTests: {
        referenced: refs,
        resolved: resolved.map((entry) => ({ binary: entry.binary, name: entry.name, status: entry.status })),
        pass: existingPass,
        fail: existingFail,
        ignored: existingIgnored,
        missing: unresolvedRefs,
        oracleTests: oracleTestStatus,
        oracleVectorsExecuted: existingExecutedVectors,
      },
    });
  }
  if (adapterMismatches.length > 0) {
    const sample = adapterMismatches.slice(0, 20).join(', ') + (adapterMismatches.length > 20 ? ', ...' : '');
    warnings.push('adapter mapping/result mismatch for ' + adapterMismatches.length + ' rule(s): ' + sample);
  }
  const ruleById = new Map(rules.map((rule) => [rule.ruleId, rule]));
  for (const rule of rules) {
    if (rule.adapter.allUnsupported && rule.conformanceClass === 'vector-executable' && rule.existingTests.referenced.length === 0) {
      warnings.push('mapping classifies all-unsupported adapter rule ' + rule.ruleId + ' as vector-executable with no existing test coverage (expected known-divergence/uncovered/runtime-path fall-through)');
    }
  }
  if (reference.missing) warnings.push('reference-divergences.json not found; mismatch/unsupported divergence cross-reference disabled');
  const referenceIds = new Set(reference.entries.map((entry) => entry.id));
  for (const ruleId of Object.keys(crosswalk.rules).sort(compareText)) {
    if (!mappingIds.has(ruleId)) warnings.push('divergence-crosswalk.json references rule ' + ruleId + ' not present in mapping.json');
    for (const id of crosswalk.rules[ruleId].divergenceIds) {
      if (!referenceIds.has(id)) warnings.push('divergence-crosswalk.json rule ' + ruleId + ' references divergence id ' + id + ' not present in reference-divergences.json');
    }
    if (!crosswalkApplied.has(ruleId)) warnings.push('divergence-crosswalk.json entry for ' + ruleId + ' has no current adapter mismatch or unsupported vectors (stale or already fixed)');
    const cwRule = crosswalk.rules[ruleId];
    const cwRuleRecord = ruleById.get(ruleId);
    if (cwRule && cwRule.verdict === 'unsupported' && cwRuleRecord && cwRuleRecord.adapter.fail > 0) {
      warnings.push('divergence-crosswalk.json entry for ' + ruleId + ' is verdict unsupported but ' + cwRuleRecord.adapter.fail + ' mismatch vector(s) remain');
    }
  }

  if (!corrections.present) warnings.push('model-corrections.json not found; pending-model-correction flags and lead decisions are absent');
  for (const ruleId of [...corrections.ruleIndex.keys()].sort(compareText)) {
    if (!mappingIds.has(ruleId)) warnings.push('model-corrections.json ruleIndex references rule ' + ruleId + ' not present in mapping.json');
  }
  const correctionDecisions = corrections.decisions.map((decision) => ({
    id: decision.id,
    topic: decision.topic,
    status: decision.status,
    doNotTreatAsFinal: decision.doNotTreatAsFinal,
    rules: decision.rules.slice(),
    ruleCount: decision.rules.length,
    summary: decision.summary,
  }));
  const modelCorrectionsSection = {
    source: 'model-corrections.json',
    present: corrections.present,
    baselineNote: corrections.baselineNote,
    doNotTreatAsFinalNote: corrections.doNotTreatAsFinalNote,
    decisions: correctionDecisions,
    pendingModelCorrection: {
      decisionIds: corrections.pendingDecisionIds,
      ruleIds: corrections.pendingRuleIds.slice(),
      count: corrections.pendingRuleIds.length,
      label: 'pending model correction — do not treat current model as final',
    },
    followUp: {
      decisionIds: corrections.followUpDecisionIds,
      ruleIds: corrections.followUpRuleIds.slice(),
      count: corrections.followUpRuleIds.length,
      label: 'follow-up / model wording check',
    },
    open: {
      decisionIds: corrections.openDecisionIds,
      ruleIds: corrections.openRuleIds.slice(),
      count: corrections.openRuleIds.length,
      label: 'open limitation / question',
    },
  };

  const totalOracle = num(a.totals.vectors);
  const oracleHandled = num(a.totals.executed);
  const oracleSupported = sumField(rules, (r) => r.oracleVectors.adapterSupported);
  const oracleExecutableExisting = sumField(rules, (r) => r.oracleVectors.executableByExistingOracleTests);
  const oracleExecutedExisting = sumField(rules, (r) => r.oracleVectors.executedByExistingOracleTests);
  const oracleUnionLower = sumField(rules, (r) => r.oracleVectors.unionLowerBound);
  const oracleUnionUpper = sumField(rules, (r) => r.oracleVectors.unionUpperBound);
  const overlapRules = rules.filter((r) => r.oracleVectors.adapterSupported > 0 && r.oracleVectors.executedByExistingOracleTests > 0);
  const overlapLower = sumField(overlapRules, (r) => Math.max(0, r.oracleVectors.adapterSupported + r.oracleVectors.executedByExistingOracleTests - r.oracleVectors.total));
  const overlapUpper = sumField(overlapRules, (r) => Math.min(r.oracleVectors.adapterSupported, r.oracleVectors.executedByExistingOracleTests));
  if (oracleHandled !== oracleSupported + num(a.totals.unsupported)) {
    warnings.push('adapter handled (' + oracleHandled + ') != supported (pass+fail = ' + oracleSupported + ') + unsupported (' + a.totals.unsupported + ')');
  }
  const oracleSection = {
    files: num(a.files),
    total: totalOracle,
    adapterHandled: oracleHandled,
    adapterSupported: oracleSupported,
    adapterPass: num(a.totals.pass),
    adapterFail: num(a.totals.fail),
    adapterUnsupported: num(a.totals.unsupported),
    executableByExistingOracleTests: oracleExecutableExisting,
    fileLevelByExistingOracleTests: oracleExecutableExisting,
    executedByExistingOracleTests: oracleExecutedExisting,
    overlap: {
      rules: overlapRules.length,
      ruleIds: overlapRules.map((r) => r.ruleId).sort(compareText),
      vectorsLowerBound: overlapLower,
      vectorsUpperBound: overlapUpper,
    },
    union: {
      lowerBound: oracleUnionLower,
      upperBound: oracleUnionUpper,
      exact: oracleUnionLower === oracleUnionUpper,
    },
    coverage: {
      adapterVerdictPct: pct(oracleSupported, totalOracle),
      adapterHandledPct: pct(oracleHandled, totalOracle),
      existingOracleTestsPct: pct(oracleExecutedExisting, totalOracle),
      combinedLowerBoundPct: pct(oracleUnionLower, totalOracle),
      combinedUpperBoundPct: pct(oracleUnionUpper, totalOracle),
    },
    definition: 'Oracle vectors are the committed vectors in verification/c4/oracle-vectors (' + num(a.files) + ' files, ' + totalOracle + ' vectors). adapterHandled = vectors handed to Rust adapters, including Unsupported outcomes (runner totals.executed). adapterSupported = vectors that received an adapter verdict (pass + fail); coverage percentages use adapterSupported / total, never adapterHandled. executedByExistingOracleTests = rule vectors actually executed by existing oracle-corpus tests that ran in existing-test-results.json (mapping executor.oracleVectorsExecutable = sum of existing-test-coverage vectorsByRule; filtered tests count only what they execute, e.g. karma-exp-wash.json 16 file vectors -> 2 executed); executableByExistingOracleTests/fileLevelByExistingOracleTests = rule vectors in the linked oracle files before filtering (mapping executor.oracleVectorsFileLevel). Reported separately from adapters. union lower/upper bounds are summed per rule as max(adapterSupported, existingOracleExecuted) and min(total, adapterSupported + existingOracleExecuted); they are exact when no rule mixes partial existing coverage with adapter verdicts. Overlap between adapter-supported and existing-oracle-covered vectors is bounded per rule by max(0, a+e-total)..min(a,e). adapterSupported + existingExecuted is never treated as additive when overlap rules exist.',
  };

  const adapterSection = {
    rules: num(a.totals.rules),
    rulesWithAdapter: num(a.totals.rulesWithAdapter),
    rulesExecuted: rules.filter((r) => r.adapter.executed > 0).length,
    rulesSupported: rules.filter((r) => r.adapter.supported > 0).length,
    rulesFullyPassing: rules.filter((r) => r.adapter.supported > 0 && r.adapter.fail === 0 && r.adapter.unsupported === 0).length,
    rulesWithFailures: rules.filter((r) => r.adapter.fail > 0).length,
    rulesWithUnsupported: rules.filter((r) => r.adapter.unsupported > 0).length,
    rulesAllUnsupported: rules.filter((r) => r.adapter.allUnsupported).length,
    vectors: num(a.totals.vectors),
    executed: num(a.totals.executed),
    supported: rules.reduce((total, rule) => total + rule.adapter.pass + rule.adapter.fail, 0),
    rulesWithAdapterExecution: rules.filter((rule) => rule.adapter.hasAdapter && (rule.adapter.pass + rule.adapter.fail) > 0).length,
    pass: num(a.totals.pass),
    fail: num(a.totals.fail),
    unsupported: num(a.totals.unsupported),
  };

  const resultEntries = ctx.resultEntries.slice().sort((x, y) => compareText(x.binary, y.binary) || compareText(x.name, y.name));
  const rulesForResultTest = (entry) => {
    const mt = ctx.mappingTestByKey.get(entry.binary + '::' + entry.name) || ctx.mappingTestByKey.get(entry.name);
    return mt ? mt.rules.slice() : [];
  };
  const failedTests = resultEntries.filter((entry) => entry.status === 'failed').map((entry) => ({ binary: entry.binary, test: entry.name, rules: rulesForResultTest(entry) }));
  const resultKeys = new Set(resultEntries.map((entry) => entry.binary + '::' + entry.name));
  const missingMappedTests = [];
  for (const mt of ctx.mappingTests) {
    if (!resultKeys.has(mt.binary + '::' + mt.test)) missingMappedTests.push({ binary: mt.binary, test: mt.test, corpus: mt.corpus, rules: mt.rules.slice() });
  }
  const mappedTestKeys = new Set(ctx.mappingTests.map((mt) => mt.binary + '::' + mt.test));
  const unmappedResultTests = resultEntries.filter((entry) => !mappedTestKeys.has(entry.binary + '::' + entry.name) && !ctx.mappingTestByKey.has(entry.name)).map((entry) => ({ binary: entry.binary, test: entry.name }));
  const expectedTargets = Array.isArray(e.targets) && e.targets.length > 0 ? e.targets.map(String) : EXISTING_TEST_TARGETS.slice();
  const ranTargets = e.binaries.map((b) => String(b.target || '')).filter(Boolean);
  const missingTargets = expectedTargets.filter((target) => !ranTargets.includes(target));
  const complete = missingTargets.length === 0 && e.binaries.length > 0;
  if (missingMappedTests.length > 0) warnings.push('mapping.tests lists ' + missingMappedTests.length + ' test(s) not present in existing-test-results.json');
  if (unmappedResultTests.length > 0) warnings.push('existing-test-results.json has ' + unmappedResultTests.length + ' test(s) not listed in mapping.tests');
  if (missingTargets.length > 0) warnings.push('existing-test-results.json is missing expected test binaries: ' + missingTargets.join(', '));
  const corpus = {};
  for (const mt of ctx.mappingTests) {
    const key = mt.corpus || 'unknown';
    if (!corpus[key]) corpus[key] = { tests: 0, vectors: 0, files: new Set() };
    corpus[key].tests += 1;
    corpus[key].vectors += mt.vectors;
    for (const file of [...mt.fixtures, ...mt.oracleFiles]) corpus[key].files.add(file);
  }
  const corpusSection = {};
  for (const key of sortStrings(Object.keys(corpus))) corpusSection[key] = { tests: corpus[key].tests, vectors: corpus[key].vectors, files: corpus[key].files.size };
  const existingSection = {
    binaries: e.binaries.map((b) => ({
      binary: String(b.binary || ''),
      target: String(b.target || ''),
      testCount: Array.isArray(b.tests) ? b.tests.length : 0,
      pass: Array.isArray(b.tests) ? b.tests.filter((t) => t.status === 'ok').length : 0,
      fail: Array.isArray(b.tests) ? b.tests.filter((t) => t.status === 'failed').length : 0,
      ignored: Array.isArray(b.tests) ? b.tests.filter((t) => t.status === 'ignored').length : 0,
    })).sort((x, y) => compareText(x.binary, y.binary)),
    totals: { binaries: num(e.totals.binaries), tests: num(e.totals.tests), pass: num(e.totals.pass), fail: num(e.totals.fail), ignored: num(e.totals.ignored) },
    complete,
    expectedTargets,
    missingTargets,
    failed: failedTests,
    failedCount: failedTests.length,
    mappedTests: ctx.mappingTests.length,
    missingMappedTests,
    unmappedResultTests,
    corpus: corpusSection,
    oracleVectorsExecutableByExistingOracleTests: oracleExecutableExisting,
    oracleVectorsExecutedByExistingOracleTests: oracleExecutedExisting,
  };

  const adapterFailures = a.failures.map((f) => ({
    ruleId: String(f.ruleId || ''),
    vectorId: String(f.vectorId || ''),
    file: String(f.file || ''),
    message: String(f.message || ''),
    expected: f.expected !== undefined ? f.expected : null,
    actual: f.actual !== undefined ? f.actual : null,
  })).sort((x, y) => compareText(x.ruleId, y.ruleId) || compareText(x.vectorId, y.vectorId) || compareText(x.file, y.file) || compareText(x.message, y.message));
  const failures = adapterFailures.map((failure) => {
    const rec = ruleById.get(failure.ruleId);
    const assessment = rec && rec.divergenceAssessment && rec.divergenceAssessment.kind === 'mismatch' ? rec.divergenceAssessment : null;
    return {
      ...failure,
      matchingDivergenceIds: assessment ? assessment.matchingDivergenceIds.slice() : [],
      trackingIssue: assessment && assessment.issue !== undefined && assessment.issue !== null ? assessment.issue : null,
      divergenceVerdict: assessment ? assessment.verdict : 'new-finding',
      divergenceLabel: assessment ? assessment.label : 'not in reference-divergences (new) -> handoff/issue candidate',
      divergenceNote: assessment ? assessment.note : '',
    };
  });
  if (adapterFailures.length !== adapterSection.fail) warnings.push('adapter-results.json failures[] length (' + adapterFailures.length + ') does not match totals.fail (' + adapterSection.fail + ')');
  for (const failure of adapterFailures) {
    if (!ruleById.has(failure.ruleId)) warnings.push('adapter failure references unknown rule ' + failure.ruleId);
  }
  const unsupportedEntries = a.unsupported.map((u) => ({
    ruleId: String(u.ruleId || ''),
    vectorId: String(u.vectorId || ''),
    file: String(u.file || ''),
    message: String(u.message || ''),
  })).sort((x, y) => compareText(x.ruleId, y.ruleId) || compareText(x.vectorId, y.vectorId) || compareText(x.file, y.file) || compareText(x.message, y.message));
  if (unsupportedEntries.length !== adapterSection.unsupported) warnings.push('adapter-results.json unsupported[] length (' + unsupportedEntries.length + ') does not match totals.unsupported (' + adapterSection.unsupported + ')');
  const unsupportedByRuleMap = new Map();
  for (const entry of unsupportedEntries) {
    if (!unsupportedByRuleMap.has(entry.ruleId)) unsupportedByRuleMap.set(entry.ruleId, { ruleId: entry.ruleId, vectors: 0, messages: [] });
    const bucket = unsupportedByRuleMap.get(entry.ruleId);
    bucket.vectors += 1;
    if (!bucket.messages.includes(entry.message)) bucket.messages.push(entry.message);
  }
  const unsupportedByRule = [...unsupportedByRuleMap.values()].sort((x, y) => y.vectors - x.vectors || compareText(x.ruleId, y.ruleId));
  for (const bucket of unsupportedByRule) {
    const assessment = assessmentFor(bucket.ruleId, 'unsupported');
    const rec = ruleById.get(bucket.ruleId);
    const allUnsupported = Boolean(rec && rec.adapter.allUnsupported);
    bucket.matchingDivergenceIds = assessment.matchingDivergenceIds.slice();
    bucket.divergences = assessment.divergences;
    bucket.allUnsupported = allUnsupported;
    bucket.existingTestExecutable = Boolean(rec && rec.existingTests.resolved.length > 0);
    if (allUnsupported) {
      const related = assessment.matchingDivergenceIds.length ? 'related documented divergence(s): ' + assessment.matchingDivergenceIds.join(', ') : 'no matching reference divergence';
      const existingNote = bucket.existingTestExecutable ? 'rule remains executable via existing test coverage only' : 'rule has no existing-test coverage, so it is not executable by the current harness';
      bucket.assessment = {
        verdict: 'unsupported',
        label: 'all vectors unsupported - adapter cannot execute this rule (unsupported-shape limitation; not adapter-executable)',
        crosswalkApplied: assessment.crosswalkApplied,
        note: 'all ' + bucket.vectors + ' vector(s) unsupported: adapter-shape limitation, not adapter-executable; ' + existingNote + '; ' + related,
      };
    } else {
      bucket.assessment = { verdict: assessment.verdict, label: assessment.label, crosswalkApplied: assessment.crosswalkApplied, note: assessment.note };
    }
  }
  const unsupportedWithDivergence = unsupportedByRule.filter((bucket) => bucket.matchingDivergenceIds.length > 0).length;
  const allUnsupportedBuckets = unsupportedByRule.filter((bucket) => bucket.allUnsupported);
  const allUnsupportedSection = {
    count: allUnsupportedBuckets.length,
    vectors: allUnsupportedBuckets.reduce((total, bucket) => total + bucket.vectors, 0),
    ruleIds: allUnsupportedBuckets.map((bucket) => bucket.ruleId).sort(compareText),
    adapterExecutableRuleIds: [],
    existingTestExecutableRuleIds: allUnsupportedBuckets.filter((bucket) => bucket.existingTestExecutable).map((bucket) => bucket.ruleId).sort(compareText),
    notExecutableRuleIds: allUnsupportedBuckets.filter((bucket) => !bucket.existingTestExecutable).map((bucket) => bucket.ruleId).sort(compareText),
  };
  const unsupportedSection = { vectors: unsupportedEntries.length, rules: unsupportedByRule.length, withMatchingDivergence: unsupportedWithDivergence, allUnsupported: allUnsupportedSection, byRule: unsupportedByRule, entries: unsupportedEntries };
  const mismatchRules = rules.filter((rule) => rule.adapter.fail > 0);
  const buildMismatchEntry = (rule) => {
    const assessment = rule.divergenceAssessment || assessmentFor(rule.ruleId, 'mismatch');
    const vectorIds = failures.filter((failure) => failure.ruleId === rule.ruleId).map((failure) => failure.vectorId).sort(compareText);
    return {
      ruleId: rule.ruleId,
      domain: rule.domain,
      title: rule.title,
      conformanceClass: rule.conformanceClass,
      vectors: rule.adapter.fail,
      vectorIds,
      matchingDivergenceIds: assessment.matchingDivergenceIds.slice(),
      divergences: assessment.divergences,
      assessment: { verdict: assessment.verdict, label: assessment.label, crosswalkApplied: assessment.crosswalkApplied, note: assessment.note },
      trackingIssue: assessment.issue !== undefined && assessment.issue !== null ? assessment.issue : null,
      rustImpl: rule.rustImpl,
      issue: rule.issue !== undefined && rule.issue !== null ? rule.issue : (assessment.issue !== undefined && assessment.issue !== null ? assessment.issue : null),
      knownDivergences: rule.knownDivergences,
      modelCorrection: rule.modelCorrection,
    };
  };
  const documentedMismatches = mismatchRules.filter((rule) => rule.divergenceAssessment && rule.divergenceAssessment.verdict === 'documented').map(buildMismatchEntry);
  const newFindings = mismatchRules.filter((rule) => !(rule.divergenceAssessment && rule.divergenceAssessment.verdict === 'documented')).map(buildMismatchEntry);
  const mismatchAnalysis = {
    counts: {
      rules: mismatchRules.length,
      vectors: failures.length,
      documentedRules: documentedMismatches.length,
      documentedVectors: documentedMismatches.reduce((total, entry) => total + entry.vectors, 0),
      newFindingRules: newFindings.length,
      newFindingVectors: newFindings.reduce((total, entry) => total + entry.vectors, 0),
    },
    documented: documentedMismatches,
    newFindings,
  };
  const crosswalkEntries = Object.keys(crosswalk.rules).sort(compareText).map((ruleId) => ({
    ruleId,
    verdict: crosswalk.rules[ruleId].verdict,
    divergenceIds: crosswalk.rules[ruleId].divergenceIds.slice(),
    applied: crosswalkApplied.has(ruleId),
    note: crosswalk.rules[ruleId].note,
  }));
  const divergenceCrosswalk = {
    source: 'divergence-crosswalk.json',
    present: crosswalk.raw !== null,
    entries: crosswalkEntries,
    unappliedRuleIds: crosswalkEntries.filter((entry) => !entry.applied).map((entry) => entry.ruleId),
  };

  const classes = [...CLASS_ORDER, ...uniqueSorted(rules.map((r) => r.conformanceClass).filter((c) => !CLASS_ORDER.includes(c)))];
  const classCounts = {};
  for (const cls of classes) {
    const list = rules.filter((r) => r.conformanceClass === cls);
    classCounts[cls] = { ...summarizeRules(list), percentOfRules: pct(list.length, rules.length) };
  }
  const domains = [...DOMAIN_ORDER, ...uniqueSorted(rules.map((r) => r.domain).filter((d) => !DOMAIN_ORDER.includes(d)))];
  const domainCounts = {};
  for (const d of domains) {
    const list = rules.filter((r) => r.domain === d);
    const agg = summarizeRules(list);
    const byClass = {};
    for (const cls of classes) {
      const count = list.filter((r) => r.conformanceClass === cls).length;
      if (count > 0) byClass[cls] = count;
    }
    domainCounts[d] = { ...agg, byClass };
  }
  const checkMapCount = (label, expected, actual) => {
    if (expected === undefined || expected === null) return;
    if (num(expected) !== actual) warnings.push('mapping.json ' + label + ' (' + expected + ') does not match recomputed value (' + actual + ')');
  };
  const mapClassTotals = m.totals.byClass && typeof m.totals.byClass === 'object' ? m.totals.byClass : {};
  for (const cls of classes) checkMapCount('totals.byClass.' + cls, mapClassTotals[cls], classCounts[cls].rules);
  const mapDomains = m.totals.byDomain && typeof m.totals.byDomain === 'object' ? m.totals.byDomain : {};
  for (const d of domains) {
    const exp = mapDomains[d];
    if (exp && typeof exp === 'object' && exp.rules !== undefined) checkMapCount('totals.byDomain.' + d + '.rules', exp.rules, domainCounts[d].rules);
  }
  const uncoveredRules = rules.filter((r) => r.conformanceClass === 'uncovered');
  const noExecutorRules = rules.filter((r) => r.existingTests.referenced.length === 0 && !r.adapter.expected);
  const handoffGroups = { P0: [], P1: [], P2: [], none: [] };
  for (const rule of rules) {
    const key = PRIORITY_ORDER.includes(rule.handoffPriority) ? rule.handoffPriority : 'none';
    handoffGroups[key].push(handoffEntry(rule));
  }
  const handoffCounts = { P0: handoffGroups.P0.length, P1: handoffGroups.P1.length, P2: handoffGroups.P2.length, none: handoffGroups.none.length, total: rules.length };
  checkMapCount('totals.handoffP0', m.totals.handoffP0, handoffCounts.P0);
  checkMapCount('totals.handoffP1', m.totals.handoffP1, handoffCounts.P1);
  checkMapCount('totals.handoffP2', m.totals.handoffP2, handoffCounts.P2);
  if (m.totals.uncovered !== undefined && num(m.totals.uncovered) !== uncoveredRules.length && num(m.totals.uncovered) !== noExecutorRules.length) {
    warnings.push('mapping.json totals.uncovered (' + m.totals.uncovered + ') does not match uncovered class rules (' + uncoveredRules.length + ') or no-executor rules (' + noExecutorRules.length + ')');
  }
  const handoffSection = {
    counts: handoffCounts,
    mappingTotals: {
      handoffP0: m.totals.handoffP0 !== undefined ? m.totals.handoffP0 : null,
      handoffP1: m.totals.handoffP1 !== undefined ? m.totals.handoffP1 : null,
      handoffP2: m.totals.handoffP2 !== undefined ? m.totals.handoffP2 : null,
      uncovered: m.totals.uncovered !== undefined ? m.totals.uncovered : null,
    },
    P0: handoffGroups.P0,
    P1: handoffGroups.P1,
    P2: handoffGroups.P2,
  };
  const uncoveredSection = {
    count: uncoveredRules.length,
    mappingTotal: m.totals.uncovered !== undefined ? m.totals.uncovered : null,
    rules: uncoveredRules.map(handoffEntry),
    noExecutorCount: noExecutorRules.length,
    noExecutorRules: noExecutorRules.map((rule) => rule.ruleId).sort(compareText),
  };

  const existingReasons = [];
  if (existingSection.failedCount > 0) existingReasons.push('existing C4 Rust test(s) failed: ' + failedTests.map((t) => t.binary + '::' + t.test).join(', '));
  if (!complete) existingReasons.push('existing C4 Rust test run incomplete: missing binaries ' + (missingTargets.length ? missingTargets.join(', ') : 'none recorded'));
  if (existingSection.totals.tests === 0) existingReasons.push('existing-test-results.json records no tests');
  const blockingSet = new Set(blockingInput.ruleIds);
  for (const rule of rules) rule.blocking = blockingSet.has(rule.ruleId);
  const blockingRuleResults = [];
  const violations = [];
  if (existingReasons.length > 0) violations.push({ scope: 'existing-tests', reasons: existingReasons });
  for (const ruleId of blockingInput.ruleIds) {
    const rec = ruleById.get(ruleId);
    if (!rec) {
      const result = { ruleId, status: 'fail', reasons: ['rule id not found in mapping.json'] };
      blockingRuleResults.push(result);
      violations.push({ scope: 'rule', ruleId, reasons: result.reasons });
      continue;
    }
    const reasons = [];
    if (rec.modelCorrection && rec.modelCorrection.doNotTreatAsFinal) {
      reasons.push('rule is marked pending model correction (' + rec.modelCorrection.decisionIds.join(', ') + ') - exclude from blocking-rules.json while the decision is pending');
    }
    const adapterShouldPass = rec.adapter.expected || rec.adapter.hasAdapter || rec.adapter.executed > 0;
    let adapterResultPresent = false;
    if (adapterShouldPass) {
      if (rec.adapter.executed <= 0) {
        reasons.push(rec.adapter.expected ? 'missing executor result: adapter expected but executed 0 vectors' : 'adapter has no executed vectors');
      } else {
        adapterResultPresent = true;
        if (rec.adapter.fail > 0) reasons.push('adapter vector failure(s): ' + rec.adapter.fail);
        if (rec.adapter.unsupported > 0) reasons.push('adapter unsupported vector(s): ' + rec.adapter.unsupported);
        if (rec.adapter.pass <= 0) reasons.push('adapter recorded no passing vector');
      }
    }
    let existingResultPresent = false;
    if (rec.existingTests.referenced.length > 0 || rec.existingTests.resolved.length > 0) {
      if (rec.existingTests.resolved.length === 0) {
        reasons.push('missing executor result: existing test executor has no result in existing-test-results.json' + (rec.existingTests.missing.length ? ' (missing: ' + rec.existingTests.missing.join(', ') + ')' : ''));
      } else {
        existingResultPresent = true;
        const failed = rec.existingTests.resolved.filter((t) => t.status === 'failed');
        if (failed.length > 0 || rec.existingTests.fail > 0) reasons.push('existing test failure(s): ' + (failed.length ? failed.map((t) => t.binary + '::' + t.name).join(', ') : String(rec.existingTests.fail)));
        if (rec.existingTests.pass <= 0) reasons.push('existing linked test(s) did not pass' + (rec.existingTests.ignored > 0 ? ' (ignored: ' + rec.existingTests.ignored + ')' : ''));
        if (rec.existingTests.missing.length > 0) reasons.push('linked existing test(s) missing from results: ' + rec.existingTests.missing.join(', '));
      }
    }
    if (reasons.length === 0 && !adapterResultPresent && !existingResultPresent) reasons.push('missing executor result: no adapter execution and no existing test result');
    const result = {
      ruleId,
      status: reasons.length === 0 ? 'pass' : 'fail',
      wiring: runtimeWiring.byRule.get(ruleId) || 'unclassified',
      reasons,
    };
    blockingRuleResults.push(result);
    if (result.status !== 'pass') violations.push({ scope: 'rule', ruleId, reasons });
  }
  const blockingSection = {
    configured: blockingInput.ruleIds.length > 0,
    ruleIds: blockingInput.ruleIds,
    rules: blockingRuleResults,
    runtimeWiring: runtimeWiring.counts,
    existingTestsPass: existingReasons.length === 0,
    existingTests: {
      complete,
      expectedBinaries: expectedTargets,
      ranBinaries: ranTargets.slice().sort(compareText),
      failed: failedTests,
    },
    violations,
    status: violations.length === 0 ? 'pass' : 'fail',
  };
  const knownBlocking = blockingInput.ruleIds.filter((id) => ruleById.has(id)).length;
  const groups = {
    advisory: {
      description: 'All mapped rules that are not listed in blocking-rules.json, together with adapter vector mismatches, unsupported vectors, uncovered/handoff items and runtime-path rules, are advisory: reported in conformance-report.{json,md} and uploaded as a CI artifact, but never fail the workflow.',
      ruleCount: rules.length - knownBlocking,
    },
    blocking: {
      description: 'Blocking gate: the six existing C4 Rust conformance test binaries (always blocking and also exercised by pr-checks.yml) plus every rule id listed in blocking-rules.json. A blocking run fails when any existing test fails or the run is incomplete, or when any listed rule has a failing/unsupported vector or no passing executor result.',
      ruleCount: blockingInput.ruleIds.length,
      rules: blockingInput.ruleIds,
      existingTestBinaries: expectedTargets,
    },
  };
  const statusCounts = { pass: 0, fail: 0, unsupported: 0, 'not-executed': 0 };
  for (const rule of rules) statusCounts[rule.status] += 1;
  const summary = {
    rules: {
      total: rules.length,
      executed: rules.filter((r) => r.executed).length,
      notExecuted: rules.filter((r) => !r.executed).length,
      byStatus: statusCounts,
      byConformanceClass: Object.fromEntries(classes.map((cls) => [cls, classCounts[cls].rules])),
      byDomain: Object.fromEntries(domains.map((d) => [d, domainCounts[d].rules])),
    },
    oracleVectors: oracleSection,
    existingTests: {
      binaries: existingSection.totals.binaries,
      tests: existingSection.totals.tests,
      pass: existingSection.totals.pass,
      fail: existingSection.totals.fail,
      ignored: existingSection.totals.ignored,
      complete,
    },
    adapters: adapterSection,
    failures: { adapter: failures.length, existingTests: failedTests.length },
    mismatches: {
      vectors: failures.length,
      rules: mismatchAnalysis.counts.rules,
      documentedRules: mismatchAnalysis.counts.documentedRules,
      documentedVectors: mismatchAnalysis.counts.documentedVectors,
      newFindingRules: mismatchAnalysis.counts.newFindingRules,
      newFindingVectors: mismatchAnalysis.counts.newFindingVectors,
      existingTestFailures: failedTests.length,
    },
    modelCorrections: {
      present: corrections.present,
      decisions: correctionDecisions.length,
      pendingModelCorrectionRules: corrections.pendingRuleIds.length,
      followUpRules: corrections.followUpRuleIds.length,
      openRules: corrections.openRuleIds.length,
    },
    unsupported: { vectors: unsupportedSection.vectors, rules: unsupportedSection.rules, allUnsupportedRules: allUnsupportedSection.count, allUnsupportedVectors: allUnsupportedSection.vectors },
    uncovered: { rules: uncoveredSection.count, noExecutorRules: uncoveredSection.noExecutorCount, mappingTotal: uncoveredSection.mappingTotal },
    handoff: handoffCounts,
    blocking: { configured: blockingSection.configured, rules: blockingSection.ruleIds.length, status: blockingSection.status, existingTestsPass: blockingSection.existingTestsPass, violations: violations.length, runtimeWiring: blockingSection.runtimeWiring },
  };
  const provenance = {
    deterministic: true,
    timestamps: false,
    inputs: {
      'mapping.json': { sha256: sha256(mapping.raw), bytes: mapping.raw.length },
      'adapter-results.json': { sha256: sha256(adapter.raw), bytes: adapter.raw.length },
      'existing-test-results.json': { sha256: sha256(existing.raw), bytes: existing.raw.length },
      'blocking-rules.json': blockingInput.raw ? { sha256: sha256(blockingInput.raw), bytes: blockingInput.raw.length } : null,
      'runtime-wiring.json': runtimeWiring.raw ? { sha256: sha256(runtimeWiring.raw), bytes: runtimeWiring.raw.length } : null,
      'handoff-notes.md': notesInput.raw ? { sha256: sha256(notesInput.raw), bytes: notesInput.raw.length } : null,
      'verification/c4/reference-divergences.json': reference.raw ? { sha256: sha256(reference.raw), bytes: reference.raw.length } : null,
      'divergence-crosswalk.json': crosswalk.raw ? { sha256: sha256(crosswalk.raw), bytes: crosswalk.raw.length } : null,
      'model-corrections.json': corrections.raw ? { sha256: sha256(corrections.raw), bytes: corrections.raw.length } : null,
    },
  };
  const report = {
    schemaVersion: 1,
    generator: 'verification/c4/conformance/gen-conformance-report.mjs',
    policy: 'Read-only conformance bridge: Rust adapters call existing pure functions and compare against committed oracle vectors; the report never edits reference truth. Reference-model truth and known divergences are owned by the C4 reference workflow (Goal 5); confirmed mismatches are handed off for adjudication, never auto-reconciled. Advisory results never fail CI; only the blocking group (existing C4 Rust tests plus rules in blocking-rules.json) is enforced.',
    provenance,
    summary,
    groups,
    byConformanceClass: classCounts,
    byDomain: domainCounts,
    oracleVectors: oracleSection,
    existingTests: existingSection,
    adapters: adapterSection,
    failures,
    mismatchAnalysis,
    divergenceCrosswalk,
    modelCorrections: modelCorrectionsSection,
    unsupported: unsupportedSection,
    uncovered: uncoveredSection,
    handoff: handoffSection,
    blocking: blockingSection,
    warnings: uniqueSorted(warnings),
    rules,
  };
  return { report, notesText: notesInput.text, warnings: uniqueSorted(warnings) };
}

function fmtNum(value) {
  return String(num(value)).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

function mdTable(headers, rows) {
  const lines = [];
  lines.push('| ' + headers.map(mdCell).join(' | ') + ' |');
  lines.push('| ' + headers.map(() => '---').join(' | ') + ' |');
  for (const row of rows) lines.push('| ' + row.map(mdCell).join(' | ') + ' |');
  return lines;
}

function truncate(text, max) {
  const value = String(text === undefined || text === null ? '' : text);
  return value.length <= max ? value : value.slice(0, max - 1) + '...';
}

function modelStatusShort(rec) {
  const mc = rec && rec.modelCorrection;
  if (!mc || !mc.level) return '-';
  if (mc.level === 'pending') return 'pending model correction — do not treat current model as final (' + mc.decisionIds.join(', ') + ')';
  return mc.label + ' (' + mc.decisionIds.join(', ') + ')';
}

function renderMd(report) {
  const L = [];
  const s = report.summary;
  const ruleById = new Map(report.rules.map((r) => [r.ruleId, r]));
  const o = report.oracleVectors;
  const ex = report.existingTests;
  const ad = report.adapters;
  const bl = report.blocking;
  L.push('# C4 Conformance Report');
  L.push('');
  L.push('> Generated deterministically by `verification/c4/conformance/gen-conformance-report.mjs --write` from `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json` and optional `handoff-notes.md`. Do not hand-edit; `--check` fails when this file, `conformance-report.json` or `handoff.md` is out of sync. No timestamps or machine paths; provenance is input content hashes only. Explicit baseline labels (e.g. develop baseline commit) appear only as prose in notes/model-corrections, never as provenance.');
  L.push('');
  L.push('## Provenance');
  L.push('');
  const provRows = [];
  for (const [name, info] of Object.entries(report.provenance.inputs)) {
    provRows.push([name, info ? '`' + info.sha256 + '`' : 'absent (optional)', info ? fmtNum(info.bytes) : '-']);
  }
  L.push(...mdTable(['Input', 'SHA-256', 'Bytes'], provRows));
  L.push('');
  L.push('## Overall summary');
  L.push('');
  const summaryRows = [
    ['Rules mapped (`rule-registry.json`)', fmtNum(s.rules.total)],
    ['Rules with any mapped result (existing test and/or adapter-handled, incl. unsupported-only)', fmtNum(s.rules.executed)],
    ['Rules with no mapped executor result (not executed)', fmtNum(s.rules.notExecuted)],
    ['Rule execution status', 'pass ' + fmtNum(s.rules.byStatus.pass) + ' / fail ' + fmtNum(s.rules.byStatus.fail) + ' / unsupported ' + fmtNum(s.rules.byStatus.unsupported) + ' / not-executed ' + fmtNum(s.rules.byStatus['not-executed'])],
    ['Oracle vectors: adapter-handled (incl. unsupported)', fmtNum(o.adapterHandled) + ' / ' + fmtNum(o.total) + ' (' + formatPct(o.coverage.adapterHandledPct) + ')'],
    ['Oracle vectors: adapter supported (pass+fail)', fmtNum(o.adapterSupported) + ' / ' + fmtNum(o.total) + ' (' + formatPct(o.coverage.adapterVerdictPct) + ')'],
    ['Oracle vectors: existing oracle tests executed', fmtNum(o.executedByExistingOracleTests) + ' / ' + fmtNum(o.total) + ' (' + formatPct(o.coverage.existingOracleTestsPct) + '); file-level vectors in linked oracle files: ' + fmtNum(o.fileLevelByExistingOracleTests)],
    ['Oracle vectors: combined union lower..upper bound', fmtNum(o.union.lowerBound) + '..' + fmtNum(o.union.upperBound) + ' / ' + fmtNum(o.total) + ' (' + formatPct(o.coverage.combinedLowerBoundPct) + '..' + formatPct(o.coverage.combinedUpperBoundPct) + ')' + (o.union.exact ? ' - exact at rule level' : '') + '; overlap ' + fmtNum(o.overlap.rules) + ' rule(s) / ' + fmtNum(o.overlap.vectorsLowerBound) + '..' + fmtNum(o.overlap.vectorsUpperBound) + ' vector(s)'],
    ['Oracle files / vectors', fmtNum(o.files) + ' files / ' + fmtNum(o.total) + ' vectors'],
    ['Existing C4 Rust tests', fmtNum(ex.totals.binaries) + ' binaries, ' + fmtNum(ex.totals.tests) + ' tests: ' + fmtNum(ex.totals.pass) + ' pass, ' + fmtNum(ex.totals.fail) + ' fail, ' + fmtNum(ex.totals.ignored) + ' ignored'],
    ['Adapter execution (handled vs supported)', fmtNum(ad.rulesWithAdapter) + ' rules with adapter; ' + fmtNum(ad.rulesSupported) + ' rules with supported verdict; ' + fmtNum(ad.rulesAllUnsupported) + ' all-unsupported; ' + fmtNum(ad.vectors) + ' vectors, ' + fmtNum(ad.executed) + ' adapter-handled (incl. unsupported), ' + fmtNum(ad.supported) + ' adapter supported (pass+fail); ' + fmtNum(ad.pass) + ' pass; ' + fmtNum(ad.fail) + ' fail; ' + fmtNum(ad.unsupported) + ' unsupported'],
    ['Failures', fmtNum(s.failures.adapter) + ' adapter vector failure(s); ' + fmtNum(s.failures.existingTests) + ' existing test failure(s)'],
    ['Mismatch candidates vs documented divergences', fmtNum(s.mismatches.vectors) + ' vector(s) across ' + fmtNum(s.mismatches.rules) + ' rule(s): ' + fmtNum(s.mismatches.documentedRules) + ' documented-divergence rule(s), ' + fmtNum(s.mismatches.newFindingRules) + ' new finding rule(s)'],
    ['New conformance findings', fmtNum(s.mismatches.newFindingVectors) + ' vector(s) across ' + fmtNum(s.mismatches.newFindingRules) + ' rule(s) -> new handoff/issue candidate'],
    ['Unsupported vectors', fmtNum(s.unsupported.vectors) + ' vector(s) across ' + fmtNum(s.unsupported.rules) + ' rule(s); ' + fmtNum(s.unsupported.allUnsupportedRules) + ' all-unsupported adapter rule(s) (not executable)'],
    ['Uncovered rules', fmtNum(s.uncovered.rules) + ' (class `uncovered`); ' + fmtNum(s.uncovered.noExecutorRules) + ' rule(s) with no mapped executor'],
    ['Handoff priorities', 'P0 ' + fmtNum(s.handoff.P0) + ', P1 ' + fmtNum(s.handoff.P1) + ', P2 ' + fmtNum(s.handoff.P2) + ', none ' + fmtNum(s.handoff.none)],
    ['Model correction status', (report.modelCorrections.present ? fmtNum(report.modelCorrections.decisions.length) + ' decision(s); ' : 'model-corrections.json absent; ') + 'pending model correction: ' + fmtNum(report.modelCorrections.pendingModelCorrection.count) + ' rule(s) (' + (report.modelCorrections.pendingModelCorrection.decisionIds.join(', ') || '-') + '); follow-up: ' + fmtNum(report.modelCorrections.followUp.count) + '; open: ' + fmtNum(report.modelCorrections.open.count)],
    ['Pending model correction rules', report.modelCorrections.pendingModelCorrection.ruleIds.map((id) => '`' + id + '`').join(', ') || 'none'],
    ['Blocking gate', (bl.status === 'pass' ? 'PASS' : 'FAIL') + ' - ' + fmtNum(bl.rules.length) + ' blocking rule(s) configured; existing tests ' + (bl.existingTestsPass ? 'pass' : 'FAIL')],
    ['Runtime wiring breakdown', bl.runtimeWiring ? ('runtime-wired ' + fmtNum(bl.runtimeWiring.runtimeWired) + ' / core-only ' + fmtNum(bl.runtimeWiring.coreOnly) + ' / data-only ' + fmtNum(bl.runtimeWiring.dataOnly) + ' (total ' + fmtNum(bl.runtimeWiring.total) + ')') : 'unavailable'],
  ];
  L.push(...mdTable(['Metric', 'Value'], summaryRows));
  L.push('');
  L.push('## Advisory vs blocking groups');
  L.push('');
  L.push('**Advisory group (never fails CI).** ' + report.groups.advisory.description + ' Rules: ' + fmtNum(report.groups.advisory.ruleCount) + ' of ' + fmtNum(s.rules.total) + '.');
  L.push('');
  L.push('**Blocking group (fails CI).** ' + report.groups.blocking.description + ' Rules: ' + fmtNum(report.groups.blocking.ruleCount) + '; existing test binaries: ' + fmtNum(report.groups.blocking.existingTestBinaries.length) + '.');
  L.push('');
  L.push('Every rule starts advisory. A rule or cohesive group is promoted to `blocking-rules.json` only after its adapter and/or linked existing tests pass consistently; see `verification/c4/conformance/README.md` for the promotion policy.');
  L.push('');
  if (bl.rules.length === 0) {
    L.push('No rule ids are configured in `blocking-rules.json` yet. Existing C4 Rust test binaries remain the only blocking gate; all mapped rules are currently advisory.');
  } else {
    L.push('### Blocking rule gate');
    L.push('');
    L.push(...mdTable(['Rule', 'Status', 'Wiring', 'Reasons'], bl.rules.map((r) => ['`' + r.ruleId + '`', r.status, r.wiring || 'unclassified', r.reasons.join('; ') || '-'])));
  }
  L.push('');
  L.push('## Model correction status (lead decisions)');
  L.push('');
  if (!report.modelCorrections.present) {
    L.push('`model-corrections.json` is absent; pending-model-correction flags and lead decisions are unavailable.');
    L.push('');
  } else {
    if (report.modelCorrections.doNotTreatAsFinalNote) { L.push('> ' + report.modelCorrections.doNotTreatAsFinalNote); L.push(''); }
    if (report.modelCorrections.pendingModelCorrection.count > 0) {
      L.push('- **Pending model correction — do not treat current model as final**: **' + fmtNum(report.modelCorrections.pendingModelCorrection.count) + '** rule(s) (' + report.modelCorrections.pendingModelCorrection.decisionIds.join(', ') + '): ' + report.modelCorrections.pendingModelCorrection.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    } else {
      L.push('- **Pending model correction**: none — all recorded model decisions are final in this baseline.');
    }
    if (report.modelCorrections.followUp.count > 0) L.push('- Follow-up / model wording check (' + report.modelCorrections.followUp.decisionIds.join(', ') + '): ' + report.modelCorrections.followUp.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    if (report.modelCorrections.open.count > 0) L.push('- Open limitation / question (' + report.modelCorrections.open.decisionIds.join(', ') + '): ' + report.modelCorrections.open.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    L.push('');
    L.push(...mdTable(['Decision', 'Topic', 'Status', 'Rules', 'Note'], report.modelCorrections.decisions.map((d) => [d.id, d.topic, d.status, d.rules.join(', ') || '-', truncate(d.summary, 320)])));
    L.push('');
    if (report.modelCorrections.baselineNote) { L.push(report.modelCorrections.baselineNote); L.push(''); }
  }
  L.push('## Rules by conformance class');
  L.push('');
  const classKeys = Object.keys(report.byConformanceClass);
  const classRows = classKeys.map((cls) => {
    const c = report.byConformanceClass[cls];
    return [cls, fmtNum(c.rules), formatPct(c.percentOfRules), fmtNum(c.executed), fmtNum(c.passing), fmtNum(c.failing), fmtNum(c.unsupported), fmtNum(c.notExecuted), fmtNum(c.oracleVectors.total), fmtNum(c.oracleVectors.adapterHandled), fmtNum(c.oracleVectors.adapterSupported), fmtNum(c.oracleVectors.executedByExistingOracleTests), fmtNum(c.oracleVectors.unionLowerBound)];
  });
  L.push(...mdTable(['Class', 'Rules', '% rules', 'Executed', 'Passing', 'Failing', 'Unsupported', 'Not executed', 'Oracle vectors', 'Adapter handled (incl. unsupported)', 'Adapter supported (pass+fail)', 'Existing oracle executed', 'Union lower bound'], classRows));
  L.push('');
  L.push('## Rules and oracle vectors by domain');
  L.push('');
  const domainKeys = Object.keys(report.byDomain);
  const domainRows = domainKeys.map((d) => {
    const c = report.byDomain[d];
    return [d, fmtNum(c.rules), fmtNum(c.executed), fmtNum(c.passing), fmtNum(c.failing), fmtNum(c.unsupported), fmtNum(c.notExecuted), fmtNum(c.oracleVectors.total), fmtNum(c.oracleVectors.adapterHandled), fmtNum(c.oracleVectors.adapterSupported), fmtNum(c.oracleVectors.executedByExistingOracleTests), fmtNum(c.oracleVectors.unionLowerBound)];
  });
  L.push(...mdTable(['Domain', 'Rules', 'Executed', 'Passing', 'Failing', 'Unsupported', 'Not executed', 'Oracle vectors', 'Adapter handled (incl. unsupported)', 'Adapter supported (pass+fail)', 'Existing oracle executed', 'Union lower bound'], domainRows));
  L.push('');
  L.push('## Oracle vector coverage');
  L.push('');
  L.push('- Total: **' + fmtNum(o.total) + '** oracle vectors in **' + fmtNum(o.files) + '** files.');
  L.push('- Adapter-handled (incl. unsupported; runner `executed`): **' + fmtNum(o.adapterHandled) + '** (' + formatPct(o.coverage.adapterHandledPct) + ').');
  L.push('- Adapter supported (pass+fail, i.e. vectors with an adapter verdict): **' + fmtNum(o.adapterSupported) + '** (' + formatPct(o.coverage.adapterVerdictPct) + '): ' + fmtNum(o.adapterPass) + ' pass / ' + fmtNum(o.adapterFail) + ' fail / ' + fmtNum(o.adapterUnsupported) + ' unsupported.');
  L.push('- Existing oracle-corpus tests execute **' + fmtNum(o.executedByExistingOracleTests) + '** oracle vectors at vector level (' + formatPct(o.coverage.existingOracleTestsPct) + '); file-level vectors in linked oracle files: ' + fmtNum(o.fileLevelByExistingOracleTests) + ' (filtered/audit subsets execute fewer). Reported separately from adapters.');
  L.push('- Overlap: **' + fmtNum(o.overlap.rules) + '** rule(s) have both adapter-supported and existing-oracle-covered vectors (' + fmtNum(o.overlap.vectorsLowerBound) + '..' + fmtNum(o.overlap.vectorsUpperBound) + ' vector(s) overlap). Adapter supported + existing executed is therefore not additive.');
  L.push('- Combined per-rule union: **' + fmtNum(o.union.lowerBound) + '..' + fmtNum(o.union.upperBound) + '** / ' + fmtNum(o.total) + ' (' + formatPct(o.coverage.combinedLowerBoundPct) + '..' + formatPct(o.coverage.combinedUpperBoundPct) + ')' + (o.union.exact ? ' - exact at rule level for this snapshot' : ' - lower/upper bounds') + '.');
  L.push('');
  L.push('**Coverage statement:** at least ' + formatPct(o.coverage.adapterVerdictPct) + ' of oracle vectors have an adapter verdict (pass+fail); existing oracle-corpus tests additionally execute ' + fmtNum(o.executedByExistingOracleTests) + ' oracle vectors at vector level (' + formatPct(o.coverage.existingOracleTestsPct) + '). See the union bounds and overlap above before combining them.');
  L.push('');
  L.push(o.definition);
  L.push('');
  L.push('## Existing C4 Rust test results');
  L.push('');
  L.push('- Binaries: **' + fmtNum(ex.totals.binaries) + '**; tests: **' + fmtNum(ex.totals.tests) + '**; pass: **' + fmtNum(ex.totals.pass) + '**; fail: **' + fmtNum(ex.totals.fail) + '**; ignored: **' + fmtNum(ex.totals.ignored) + '**.');
  L.push('- Expected test binaries complete: **' + (ex.complete ? 'yes' : 'no') + '**' + (ex.missingTargets.length ? ' (missing: ' + ex.missingTargets.join(', ') + ')' : '') + '.');
  L.push('- Mapping coverage: **' + fmtNum(ex.mappedTests) + '** mapped tests; oracle vectors file-level / executed by existing oracle-corpus tests: **' + fmtNum(ex.oracleVectorsExecutableByExistingOracleTests) + ' / ' + fmtNum(ex.oracleVectorsExecutedByExistingOracleTests) + '**.');
  if (ex.missingMappedTests.length) L.push('- Mapped tests absent from results: ' + ex.missingMappedTests.map((t) => '`' + t.test + '`').join(', ') + '.');
  if (ex.unmappedResultTests.length) L.push('- Result tests absent from mapping: ' + ex.unmappedResultTests.map((t) => '`' + t.test + '`').join(', ') + '.');
  L.push('');
  L.push(...mdTable(['Binary', 'Target', 'Tests', 'Pass', 'Fail', 'Ignored'], ex.binaries.map((b) => [b.binary, b.target, fmtNum(b.testCount), fmtNum(b.pass), fmtNum(b.fail), fmtNum(b.ignored)])));
  L.push('');
  const corpusKeys = Object.keys(ex.corpus);
  if (corpusKeys.length) {
    L.push('Corpus mapping (`mapping.tests`, test assertions, not oracle-vector coverage):');
    L.push('');
    L.push(...mdTable(['Corpus', 'Tests', 'Test assertions', 'Files'], corpusKeys.map((k) => [k, fmtNum(ex.corpus[k].tests), fmtNum(ex.corpus[k].vectors), fmtNum(ex.corpus[k].files)])));
    L.push('');
  }
  if (ex.failed.length === 0) {
    L.push('Failed existing tests: none.');
  } else {
    L.push('### Failed existing tests (' + fmtNum(ex.failed.length) + ')');
    L.push('');
    L.push(...mdTable(['Binary', 'Test', 'Mapped rules'], ex.failed.map((t) => [t.binary, '`' + t.test + '`', t.rules.join(', ') || '-'])));
  }
  L.push('');
  L.push('## Adapter results');
  L.push('');
  L.push('- Rules with adapter: **' + fmtNum(ad.rulesWithAdapter) + '**; with supported verdict: **' + fmtNum(ad.rulesSupported) + '**; fully passing: **' + fmtNum(ad.rulesFullyPassing) + '**; with failures: **' + fmtNum(ad.rulesWithFailures) + '**; with unsupported: **' + fmtNum(ad.rulesWithUnsupported) + '**; all-unsupported (not executable): **' + fmtNum(ad.rulesAllUnsupported) + '**.');
  L.push('- Vectors: **' + fmtNum(ad.vectors) + '**; adapter-handled (incl. unsupported): **' + fmtNum(ad.executed) + '**; adapter supported (pass+fail): **' + fmtNum(ad.supported) + '**; pass: **' + fmtNum(ad.pass) + '**; fail: **' + fmtNum(ad.fail) + '**; unsupported: **' + fmtNum(ad.unsupported) + '**; rules with adapter execution: **' + fmtNum(ad.rulesWithAdapterExecution) + '**.');
  L.push('');
  const adapterDomainRows = domainKeys.map((d) => {
    const a = report.byDomain[d].adapter;
    return [d, fmtNum(a.rulesWithAdapter), fmtNum(a.rulesExecuted), fmtNum(a.executed), fmtNum(a.pass), fmtNum(a.fail), fmtNum(a.unsupported)];
  });
  L.push(...mdTable(['Domain', 'Rules with adapter', 'Rules executed', 'Vectors executed', 'Pass', 'Fail', 'Unsupported'], adapterDomainRows));
  L.push('');
  L.push('## Mismatch candidates and divergence cross-reference');
  L.push('');
  L.push('Adapter mismatch candidates are cross-referenced read-only against Goal 5 `verification/c4/reference-divergences.json` and the hand-maintained `divergence-crosswalk.json`. Annotations: **documented divergence (confirm; not new)** when a recorded divergence explains the mismatches; **new handoff/issue candidate** when the mismatch is not in `reference-divergences.json` or an existing entry does not explain it. Unsupported vectors are adapter limitations, not mismatch candidates.');
  L.push('');
  L.push('- Mismatch candidates: **' + fmtNum(s.mismatches.vectors) + '** vector(s) across **' + fmtNum(s.mismatches.rules) + '** rule(s) (documented: **' + fmtNum(s.mismatches.documentedRules) + '** rule(s) / ' + fmtNum(s.mismatches.documentedVectors) + ' vector(s); new findings: **' + fmtNum(s.mismatches.newFindingRules) + '** rule(s) / ' + fmtNum(s.mismatches.newFindingVectors) + ' vector(s)).');
  L.push('- Unsupported vectors: **' + fmtNum(report.unsupported.vectors) + '** across **' + fmtNum(report.unsupported.rules) + '** rule(s); with matching documented divergence ids: **' + fmtNum(report.unsupported.withMatchingDivergence) + '** rule(s).');
  if (report.divergenceCrosswalk.present) {
    L.push('- Divergence crosswalk entries: **' + fmtNum(report.divergenceCrosswalk.entries.length) + '**' + (report.divergenceCrosswalk.unappliedRuleIds.length ? ' (unapplied/stale: ' + report.divergenceCrosswalk.unappliedRuleIds.map((id) => '`' + id + '`').join(', ') + ')' : '') + '.');
  } else {
    L.push('- Divergence crosswalk file absent: annotations use rule-level matching against `reference-divergences.json` only.');
  }
  L.push('');
  L.push('### Documented divergences (confirm; not new) (' + fmtNum(report.mismatchAnalysis.documented.length) + ' rules)');
  L.push('');
  if (report.mismatchAnalysis.documented.length === 0) {
    L.push('None.');
  } else {
    L.push(...mdTable(['Rule', 'Domain', 'Vectors', 'Divergence IDs', 'Classifications', 'Assessment', 'Rust location', 'Issue', 'Model correction'], report.mismatchAnalysis.documented.map((m) => ['`' + m.ruleId + '`', m.domain, fmtNum(m.vectors), m.matchingDivergenceIds.join(', ') || '-', m.divergences.map((d) => d.classification).join(', ') || '-', truncate(m.assessment.note, 200), rustLocation(m), m.issue === null || m.issue === undefined ? '-' : String(m.issue), modelStatusShort(m)])));
  }
  L.push('');
  L.push('### New conformance findings (new handoff/issue candidates) (' + fmtNum(report.mismatchAnalysis.newFindings.length) + ' rules)');
  L.push('');
  if (report.mismatchAnalysis.newFindings.length === 0) {
    L.push('None.');
    L.push('');
  } else {
    L.push(...mdTable(['Rule', 'Domain', 'Vectors', 'Vector IDs', 'Matching divergence IDs', 'Assessment', 'Tracking issue', 'Model correction', 'Rust location'], report.mismatchAnalysis.newFindings.map((m) => ['`' + m.ruleId + '`', m.domain, fmtNum(m.vectors), m.vectorIds.join(', '), m.matchingDivergenceIds.join(', ') || '-', truncate(m.assessment.note, 200), m.trackingIssue || '-', modelStatusShort(m), rustLocation(m)])));
  }
  L.push('');
  L.push('## Failures');
  L.push('');
  L.push('### Adapter vector failures (' + fmtNum(report.failures.length) + ')');
  L.push('');
  if (report.failures.length === 0) {
    L.push('None.');
  } else {
    const shown = report.failures.slice(0, 100);
    L.push(...mdTable(['Rule', 'Vector', 'File', 'Expected', 'Actual', 'Message', 'Assessment', 'Divergence IDs', 'Tracking issue', 'Model correction'], shown.map((f) => ['`' + f.ruleId + '`', f.vectorId, f.file, f.expected === null ? '-' : JSON.stringify(f.expected), f.actual === null ? '(in message)' : JSON.stringify(f.actual), truncate(f.message, 180), f.divergenceLabel || '-', (f.matchingDivergenceIds || []).join(', ') || '-', f.trackingIssue || '-', modelStatusShort(ruleById.get(f.ruleId))])));
    if (report.failures.length > shown.length) {
      L.push('');
      L.push('_Showing first ' + fmtNum(shown.length) + ' of ' + fmtNum(report.failures.length) + ' failures; the full list is in `conformance-report.json`._');
    }
  }
  L.push('');
  L.push('### Existing C4 Rust test failures (' + fmtNum(ex.failed.length) + ')');
  L.push('');
  if (ex.failed.length === 0) {
    L.push('None.');
  } else {
    L.push(...mdTable(['Binary', 'Test', 'Mapped rules'], ex.failed.map((t) => [t.binary, '`' + t.test + '`', t.rules.join(', ') || '-'])));
  }
  L.push('');
  L.push('## Unsupported vectors');
  L.push('');
  L.push('Vectors: **' + fmtNum(report.unsupported.vectors) + '** across **' + fmtNum(report.unsupported.rules) + '** rule(s); **' + fmtNum(report.unsupported.withMatchingDivergence) + '** rule(s) have matching documented divergence ids. Unsupported vectors are **adapter limitations, not mismatch candidates**: an adapter was selected for the rule but could not execute the vector shape; not-executed rules are not counted here.');
  L.push('');
  L.push('- All-unsupported adapter rules (adapter-shape limitation, **not adapter-executable**; must remain visible for handoff): **' + fmtNum(report.unsupported.allUnsupported.count) + '** rule(s) / **' + fmtNum(report.unsupported.allUnsupported.vectors) + '** vector(s)' + (report.unsupported.allUnsupported.ruleIds.length ? ': ' + report.unsupported.allUnsupported.ruleIds.map((id) => '`' + id + '`').join(', ') : '') + '.');
  if (report.unsupported.allUnsupported.existingTestExecutableRuleIds.length > 0) {
    L.push('- All-unsupported adapter rules still executable via existing test coverage: ' + report.unsupported.allUnsupported.existingTestExecutableRuleIds.map((id) => '`' + id + '`').join(', ') + '; not executable by the current harness: ' + (report.unsupported.allUnsupported.notExecutableRuleIds.map((id) => '`' + id + '`').join(', ') || 'none') + '.');
  }
  L.push('');
  if (report.unsupported.byRule.length === 0) {
    L.push('None.');
  } else {
    L.push(...mdTable(['Rule', 'Vectors', 'Adapter state', 'Matching divergence IDs', 'Assessment', 'Model correction', 'Messages'], report.unsupported.byRule.map((r) => ['`' + r.ruleId + '`', fmtNum(r.vectors), r.allUnsupported ? 'all vectors unsupported (not executable)' : 'partial (some vectors supported)', (r.matchingDivergenceIds || []).join(', ') || '-', truncate(r.assessment ? r.assessment.note : '', 200), modelStatusShort(ruleById.get(r.ruleId)), truncate(r.messages.join('; '), 200)])));
  }
  L.push('');
  L.push('## Uncovered and clean-core handoff');
  L.push('');
  L.push('- Rules classified `uncovered`: **' + fmtNum(report.uncovered.count) + '**' + (report.uncovered.mappingTotal !== null ? ' (mapping total: ' + fmtNum(report.uncovered.mappingTotal) + ')' : '') + '.');
  L.push('- Rules with no mapped executor (no existing test, no adapter): **' + fmtNum(report.uncovered.noExecutorCount) + '**.');
  L.push('- Handoff priorities: P0 **' + fmtNum(report.handoff.counts.P0) + '**, P1 **' + fmtNum(report.handoff.counts.P1) + '**, P2 **' + fmtNum(report.handoff.counts.P2) + '**, none **' + fmtNum(report.handoff.counts.none) + '**.');
  L.push('- Full prioritized lists and the clean-core handoff draft are in `handoff.md`; the complete machine-readable handoff data is in `conformance-report.json`.');
  L.push('');
  if (report.uncovered.rules.length > 0) {
    L.push('### Uncovered rules (' + fmtNum(report.uncovered.rules.length) + ')');
    L.push('');
    L.push(...mdTable(['Rule', 'Domain', 'Priority', 'Reason', 'Model correction'], report.uncovered.rules.map((r) => ['`' + r.ruleId + '`', r.domain, r.handoffPriority, truncate(r.reason, 160), modelStatusShort(r)])));
    L.push('');
  }
  for (const priority of ['P0', 'P1', 'P2']) {
    const list = report.handoff[priority];
    if (list.length === 0) continue;
    L.push('### Handoff ' + priority + ' (' + fmtNum(list.length) + ' rules)');
    L.push('');
    const top = list.slice(0, 20);
    L.push(...mdTable(['Rule', 'Domain', 'Class', 'Title', 'Reason', 'Model correction'], top.map((r) => ['`' + r.ruleId + '`', r.domain, r.conformanceClass, truncate(r.title, 80), truncate(r.reason, 160), modelStatusShort(r)])));
    if (list.length > top.length) {
      L.push('');
      L.push('_Showing first ' + fmtNum(top.length) + ' of ' + fmtNum(list.length) + '; full list in `handoff.md` / `conformance-report.json`._');
    }
    L.push('');
  }
  L.push('## Blocking gate details');
  L.push('');
  L.push('- Status: **' + (bl.status === 'pass' ? 'PASS' : 'FAIL') + '**; configured rules: **' + fmtNum(bl.rules.length) + '**; existing tests pass: **' + (bl.existingTestsPass ? 'yes' : 'no') + '**.');
  L.push('- Existing test run complete: **' + (bl.existingTests.complete ? 'yes' : 'no') + '**; failed tests: **' + fmtNum(bl.existingTests.failed.length) + '**.');
  L.push('');
  if (bl.violations.length === 0) {
    L.push('Violations: none.');
  } else {
    L.push('### Violations (' + fmtNum(bl.violations.length) + ')');
    L.push('');
    for (const v of bl.violations) {
      L.push('- **' + (v.ruleId ? '`' + v.ruleId + '`' : v.scope) + '**: ' + v.reasons.join('; '));
    }
  }
  L.push('');
  L.push('## Limitations');
  L.push('');
  L.push('- This bridge is read-only with respect to runtime, reference data, Lean and oracle vectors; it proves only that adapters/existing tests agree with the committed oracle vectors for executed cases.');
  L.push('- Advisory does not mean correct: `model-only`, `data-only`, `known-divergence`, `uncovered` and `runtime-path` rules are not executed by oracle vectors and remain handoff items.');
  L.push('- Existing oracle-test coverage uses mapping `executor.oracleVectorsExecutable` gated on linked oracle-corpus tests having run; fixture-corpus tests exercise fixtures and execute no oracle vectors.');
  L.push('- Oracle-vector coverage uses adapter **supported** (pass + fail), never adapter-handled (which includes unsupported). Existing oracle tests are reported separately. The combined union is bounded per rule as `max(adapter supported, existing oracle executed)..min(total, adapter supported + existing executed)`; it is exact when no rule mixes partial existing coverage with adapter verdicts, and adapter supported + existing executed is not assumed additive when overlap rules exist.');
  L.push('- Adapter-handled vectors include Unsupported outcomes; an all-unsupported adapter rule is a shape limitation (not executable), stays visible under Unsupported vectors, and is never proposed for blocking.');
  L.push('- Adapter `actual` values are populated only when the runner emits them; otherwise the difference is described in the failure message.');
  L.push('- Divergence cross-reference is advisory triage: rule-level matching against `reference-divergences.json` plus hand-maintained `divergence-crosswalk.json` verdicts. It never edits divergence entries, and a documented label still requires confirmation.');
  L.push('- Model-correction flags come from `model-corrections.json` (lead decisions D-01..D-11): rules whose decision status/flag marks them pending model correction must not be treated as final canonical models and are excluded from blocking while pending; follow-up/open decisions remain advisory limitations. Pending state is data-driven (no hardcoded decision ids): flipping a decision to final in `model-corrections.json` and regenerating resolves the pending state without code changes.');
  L.push('- `--blocking` enforces only the explicit blocking group; a green run is not a full formal-proof substitute for the Lean/refinement pipelines.');
  if (report.warnings.length > 0) {
    L.push('');
    L.push('### Warnings (' + fmtNum(report.warnings.length) + ')');
    L.push('');
    for (const warning of report.warnings) L.push('- ' + warning);
  }
  L.push('');
  return L.join('\n');
}

function rustLocation(rule) {
  const parts = [];
  const impl = rule.rustImpl && typeof rule.rustImpl === 'object' ? rule.rustImpl : { pureCore: [], runtime: [] };
  if (Array.isArray(impl.pureCore) && impl.pureCore.length) parts.push('pureCore: ' + impl.pureCore.join(', '));
  if (Array.isArray(impl.runtime) && impl.runtime.length) parts.push('runtime: ' + impl.runtime.join(', '));
  return parts.length ? parts.join('; ') : 'not mapped in mapping.json';
}

function goal5Status(rule) {
  const issue = rule.issue === null || rule.issue === undefined || rule.issue === '' ? null : String(rule.issue);
  if (num(rule.knownDivergences) > 0) return 'rule has ' + num(rule.knownDivergences) + ' recorded divergence(s) in verification/c4/reference-divergences.json - confirm whether this mismatch is one of them; Goal 5 owns adjudication';
  if (issue) return 'issue ' + issue + '; no recorded divergence count in mapping - Goal 5 adjudication required';
  return 'no recorded divergence or issue - Goal 5 adjudication required (Rust bug vs vector/reference truth)';
}

function mismatchGoal5Status(entry) {
  const issue = entry.issue === null || entry.issue === undefined || entry.issue === '' ? null : String(entry.issue);
  const ids = entry.matchingDivergenceIds || [];
  const parts = [];
  const tracking = entry.trackingIssue || null;
  if (entry.assessment && entry.assessment.verdict === 'documented') {
    parts.push('documented divergence (confirm; not new): ' + (ids.join(', ') || 'none'));
    parts.push(issue ? 'existing issue ' + issue : 'no issue linked on the mapping rule');
  } else {
    parts.push(ids.length ? 'existing divergence(s) ' + ids.join(', ') + ' do not explain these mismatches' : 'not in reference-divergences.json');
    parts.push(tracking ? 'tracking issue ' + tracking : (issue ? 'mapping issue ' + issue + ' may be unrelated; file/track a new conformance issue' : 'new handoff/issue candidate; file/track an issue'));
  }
  return parts.join('; ');
}

function rulesWithoutExecutor(report) {
  return report.rules.filter((r) => !r.executed || (r.existingTests.referenced.length === 0 && !r.adapter.expected));
}

function renderHandoff(report, notesText) {
  const L = [];
  const s = report.summary;
  const ruleById = new Map(report.rules.map((r) => [r.ruleId, r]));
  L.push('# C4 Conformance - Clean-Core Handoff (auto-populated draft)');
  L.push('');
  L.push('> Generated deterministically by `verification/c4/conformance/gen-conformance-report.mjs --write` from `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json`, `verification/c4/reference-divergences.json`, `divergence-crosswalk.json`, `model-corrections.json` and `handoff-notes.md`. No timestamps or machine paths; provenance hashes live in `conformance-report.json`; explicit baseline labels (e.g. develop baseline commit) appear only as prose in notes/model-corrections. Do not hand-edit generated sections: add manual analysis to `verification/c4/conformance/handoff-notes.md` (embedded under Lead notes) and regenerate. Reference truth is owned by Goal 5; this draft hands mismatches and unexecuted groups off, it does not change them.');
  L.push('');
  L.push('## Snapshot');
  L.push('');
  L.push('- Rules mapped: **' + fmtNum(s.rules.total) + '** (D1-D8); executed: **' + fmtNum(s.rules.executed) + '**; not executed: **' + fmtNum(s.rules.notExecuted) + '**.');
  L.push('- Oracle vectors: **' + fmtNum(report.oracleVectors.total) + '** in **' + fmtNum(report.oracleVectors.files) + '** files; adapter-handled (incl. unsupported) **' + fmtNum(report.oracleVectors.adapterHandled) + '** (' + formatPct(report.oracleVectors.coverage.adapterHandledPct) + '), adapter supported (pass+fail, vectors with a verdict) **' + fmtNum(report.oracleVectors.adapterSupported) + '** (' + formatPct(report.oracleVectors.coverage.adapterVerdictPct) + '); existing oracle-corpus tests execute **' + fmtNum(report.oracleVectors.executedByExistingOracleTests) + '** (' + formatPct(report.oracleVectors.coverage.existingOracleTestsPct) + '; file-level linked vectors: **' + fmtNum(report.oracleVectors.fileLevelByExistingOracleTests) + '**); combined per-rule union **' + fmtNum(report.oracleVectors.union.lowerBound) + '..' + fmtNum(report.oracleVectors.union.upperBound) + '** (' + formatPct(report.oracleVectors.coverage.combinedLowerBoundPct) + '..' + formatPct(report.oracleVectors.coverage.combinedUpperBoundPct) + ')' + (report.oracleVectors.union.exact ? ' - exact at rule level' : '') + '; overlap ' + fmtNum(report.oracleVectors.overlap.rules) + ' rule(s) / ' + fmtNum(report.oracleVectors.overlap.vectorsLowerBound) + '..' + fmtNum(report.oracleVectors.overlap.vectorsUpperBound) + ' vector(s).');
  L.push('- Coverage statement: at least ' + formatPct(report.oracleVectors.coverage.adapterVerdictPct) + ' of oracle vectors have an adapter verdict (pass+fail); existing oracle tests additionally execute ' + fmtNum(report.oracleVectors.executedByExistingOracleTests) + ' oracle vectors at vector level (' + formatPct(report.oracleVectors.coverage.existingOracleTestsPct) + '; file-level linked vectors: ' + fmtNum(report.oracleVectors.fileLevelByExistingOracleTests) + '). Adapter-handled (' + fmtNum(report.oracleVectors.adapterHandled) + ') includes unsupported outcomes and is not a verdict count.');
  L.push('- Adapters: **' + fmtNum(report.adapters.rulesWithAdapter) + '** rules with adapter (' + fmtNum(report.adapters.rulesSupported) + ' with supported verdict, ' + fmtNum(report.adapters.rulesAllUnsupported) + ' all-unsupported/not executable); vectors: ' + fmtNum(report.adapters.executed) + ' adapter-handled (incl. unsupported), ' + fmtNum(report.adapters.supported) + ' supported (pass+fail): ' + fmtNum(report.adapters.pass) + ' pass, ' + fmtNum(report.adapters.fail) + ' fail, ' + fmtNum(report.adapters.unsupported) + ' unsupported.');
  L.push('- Existing C4 Rust tests: **' + fmtNum(report.existingTests.totals.pass) + '/' + fmtNum(report.existingTests.totals.tests) + '** passed across **' + fmtNum(report.existingTests.totals.binaries) + '** binaries; failed: **' + fmtNum(report.existingTests.totals.fail) + '**.');
  L.push('- Blocking gate: **' + (report.blocking.status === 'pass' ? 'PASS' : 'FAIL') + '**; blocking rules configured: **' + fmtNum(report.blocking.ruleIds.length) + '**.');
  L.push('- Mismatch candidates: **' + fmtNum(s.mismatches.vectors) + '** vector(s) across **' + fmtNum(s.mismatches.rules) + '** rule(s): documented divergences **' + fmtNum(s.mismatches.documentedRules) + '** rule(s) / ' + fmtNum(s.mismatches.documentedVectors) + ' vector(s), new findings **' + fmtNum(s.mismatches.newFindingRules) + '** rule(s) / **' + fmtNum(s.mismatches.newFindingVectors) + '** vector(s); unsupported (adapter limitations): **' + fmtNum(report.unsupported.vectors) + '** across **' + fmtNum(report.unsupported.rules) + '** rule(s).');
  L.push('- Model correction status: **' + fmtNum(report.modelCorrections.pendingModelCorrection.count) + '** pending model correction rule(s)' + (report.modelCorrections.present && report.modelCorrections.pendingModelCorrection.count > 0 ? ' (' + report.modelCorrections.pendingModelCorrection.decisionIds.join(', ') + '; **do not treat current model as final**)' : '') + '; follow-up **' + fmtNum(report.modelCorrections.followUp.count) + '**; open **' + fmtNum(report.modelCorrections.open.count) + '**.');
  L.push('- Provenance: mapping.json `' + report.provenance.inputs['mapping.json'].sha256 + '`; adapter-results.json `' + report.provenance.inputs['adapter-results.json'].sha256 + '`; existing-test-results.json `' + report.provenance.inputs['existing-test-results.json'].sha256 + '`; blocking-rules.json ' + (report.provenance.inputs['blocking-rules.json'] ? '`' + report.provenance.inputs['blocking-rules.json'].sha256 + '`' : 'absent') + '; reference-divergences.json ' + (report.provenance.inputs['verification/c4/reference-divergences.json'] ? '`' + report.provenance.inputs['verification/c4/reference-divergences.json'].sha256 + '`' : 'absent') + '; divergence-crosswalk.json ' + (report.provenance.inputs['divergence-crosswalk.json'] ? '`' + report.provenance.inputs['divergence-crosswalk.json'].sha256 + '`' : 'absent') + '; model-corrections.json ' + (report.provenance.inputs['model-corrections.json'] ? '`' + report.provenance.inputs['model-corrections.json'].sha256 + '`' : 'absent') + '; handoff-notes.md ' + (report.provenance.inputs['handoff-notes.md'] ? '`' + report.provenance.inputs['handoff-notes.md'].sha256 + '`' : 'absent') + '.');
  L.push('');
  if (!report.modelCorrections.present) {
    L.push('## Model correction status (lead decisions)');
    L.push('');
    L.push('`model-corrections.json` is absent; pending-model-correction flags are unavailable.');
    L.push('');
  } else {
    L.push('## Model correction status (lead decisions)');
    L.push('');
    if (report.modelCorrections.doNotTreatAsFinalNote) { L.push('> ' + report.modelCorrections.doNotTreatAsFinalNote); L.push(''); }
    if (report.modelCorrections.pendingModelCorrection.count > 0) {
      L.push('- **Pending model correction — do not treat current model as final**: **' + fmtNum(report.modelCorrections.pendingModelCorrection.count) + '** rule(s) (' + report.modelCorrections.pendingModelCorrection.decisionIds.join(', ') + '): ' + report.modelCorrections.pendingModelCorrection.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    } else {
      L.push('- **Pending model correction**: none — all recorded model decisions are final in this baseline.');
    }
    if (report.modelCorrections.followUp.count > 0) L.push('- Follow-up / model wording check (' + report.modelCorrections.followUp.decisionIds.join(', ') + '): ' + report.modelCorrections.followUp.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    if (report.modelCorrections.open.count > 0) L.push('- Open limitation / question (' + report.modelCorrections.open.decisionIds.join(', ') + '): ' + report.modelCorrections.open.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    L.push('');
    L.push(...mdTable(['Decision', 'Topic', 'Status', 'Rules', 'Note'], report.modelCorrections.decisions.map((d) => [d.id, d.topic, d.status, d.rules.join(', ') || '-', truncate(d.summary, 320)])));
    L.push('');
    if (report.modelCorrections.baselineNote) { L.push(report.modelCorrections.baselineNote); L.push(''); }
  }
  L.push('## 1. State at final regeneration: mismatch candidates and adapter limitations');
  L.push('');
  L.push('This draft reflects the state at the provenance hashes above (final regeneration). Adapter mismatch candidates are cross-referenced read-only against Goal 5 `verification/c4/reference-divergences.json` and the hand-maintained `divergence-crosswalk.json`: **documented divergence (confirm; not new)** when a recorded divergence explains the mismatches, **new handoff/issue candidate** when the mismatch is not in `reference-divergences.json` or an existing entry does not explain it. Unsupported vectors are adapter limitations, kept separate from mismatches.');
  L.push('');
  L.push('- Mismatch candidates: **' + fmtNum(s.mismatches.vectors) + '** vector(s) across **' + fmtNum(s.mismatches.rules) + '** rule(s): **' + fmtNum(s.mismatches.documentedRules) + '** documented-divergence rule(s) (' + fmtNum(s.mismatches.documentedVectors) + ' vector(s)) and **' + fmtNum(s.mismatches.newFindingRules) + '** new finding rule(s) (' + fmtNum(s.mismatches.newFindingVectors) + ' vector(s)).');
  L.push('- Existing C4 Rust test failures: **' + fmtNum(report.existingTests.failed.length) + '** (separate from divergence cross-reference; runtime/test regressions).');
  L.push('- Unsupported vectors (adapter limitations, not mismatches): **' + fmtNum(report.unsupported.vectors) + '** across **' + fmtNum(report.unsupported.rules) + '** rule(s); matching documented divergence ids on **' + fmtNum(report.unsupported.withMatchingDivergence) + '** rule(s).');
  if (report.divergenceCrosswalk.present) {
    L.push('- Divergence crosswalk entries: **' + fmtNum(report.divergenceCrosswalk.entries.length) + '**' + (report.divergenceCrosswalk.unappliedRuleIds.length ? ' (unapplied/stale: ' + report.divergenceCrosswalk.unappliedRuleIds.map((id) => '`' + id + '`').join(', ') + ')' : '') + '.');
  } else {
    L.push('- Divergence crosswalk file absent: annotations use rule-level matching against `reference-divergences.json` only.');
  }
  L.push('');
  L.push('### 1.1 Mismatch candidates by assessment');
  L.push('');
  L.push('#### 1.1.1 Documented divergences (confirm; not new) (' + fmtNum(report.mismatchAnalysis.documented.length) + ' rules)');
  L.push('');
  if (report.mismatchAnalysis.documented.length === 0) {
    L.push('None.');
  } else {
    L.push(...mdTable(['Rule', 'Domain', 'Vectors', 'Divergence IDs', 'Classifications', 'Assessment', 'Rust location', 'Issue', 'Model correction'], report.mismatchAnalysis.documented.map((m) => ['`' + m.ruleId + '`', m.domain, fmtNum(m.vectors), m.matchingDivergenceIds.join(', ') || '-', m.divergences.map((d) => d.classification).join(', ') || '-', truncate(m.assessment.note, 220), rustLocation(m), m.issue === null || m.issue === undefined ? '-' : String(m.issue), modelStatusShort(m)])));
  }
  L.push('');
  L.push('#### 1.1.2 New conformance findings (new handoff/issue candidates) (' + fmtNum(report.mismatchAnalysis.newFindings.length) + ' rules)');
  L.push('');
  if (report.mismatchAnalysis.newFindings.length === 0) {
    L.push('None.');
  } else {
    for (const m of report.mismatchAnalysis.newFindings) {
      L.push('**`' + m.ruleId + '`** (' + m.domain + ', ' + fmtNum(m.vectors) + ' vector(s)) - ' + m.assessment.label);
      L.push('');
      L.push('- Matching divergence ids: ' + (m.matchingDivergenceIds.join(', ') || 'none (not in reference-divergences.json)'));
      L.push('- Assessment: ' + m.assessment.note);
      L.push('- Tracking issue: ' + (m.trackingIssue || 'none yet - lead to reference an issue'));
      L.push('- Model correction: ' + modelStatusShort(m));
      L.push('- Vector IDs: ' + m.vectorIds.join(', '));
      L.push('- Rust location: ' + rustLocation(m));
      L.push('- Issue / Goal 5: ' + mismatchGoal5Status(m));
      L.push('');
    }
  }
  L.push('#### 1.1.3 All mismatch candidates (per-vector details, ' + fmtNum(report.failures.length) + ' vectors)');
  L.push('');
  if (report.failures.length === 0) {
    L.push('No adapter vector mismatches in the current run.');
  } else {
    const rows = report.failures.map((f) => {
      const rule = ruleById.get(f.ruleId);
      return ['`' + f.ruleId + '`', f.vectorId, f.file, f.expected === null ? '-' : JSON.stringify(f.expected), f.actual === null ? '(see message)' : JSON.stringify(f.actual), truncate(f.message, 180), f.divergenceLabel || '-', (f.matchingDivergenceIds || []).join(', ') || '-', f.trackingIssue || '-', modelStatusShort(rule), rule ? rustLocation(rule) : 'rule not in mapping.json'];
    });
    L.push(...mdTable(['Rule', 'Vector', 'File', 'Expected', 'Actual', 'Message', 'Assessment', 'Divergence IDs', 'Tracking issue', 'Model correction', 'Rust location'], rows));
  }
  L.push('');
  L.push('### 1.2 Existing C4 Rust test failures (' + fmtNum(report.existingTests.failed.length) + ')');
  L.push('');
  if (report.existingTests.failed.length === 0) {
    L.push('None.');
  } else {
    L.push(...mdTable(['Binary', 'Test', 'Mapped rules'], report.existingTests.failed.map((t) => [t.binary, '`' + t.test + '`', t.rules.join(', ') || '-'])));
  }
  L.push('');
  L.push('### 1.3 Unsupported vectors - adapter limitations, not mismatches (' + fmtNum(report.unsupported.vectors) + ' across ' + fmtNum(report.unsupported.rules) + ' rules)');
  L.push('');
  L.push('An unsupported vector means an adapter was selected for the rule but could not execute that vector shape against the pure kernel; it is not a mismatch candidate. Matching documented divergence ids, when present, are informational only.');
  L.push('');
  if (report.unsupported.allUnsupported.count > 0) {
    L.push('- **All-unsupported adapter rules (unsupported-shape limitations; adapter produces no verdict, so NOT adapter-executable)**: **' + fmtNum(report.unsupported.allUnsupported.count) + '** rule(s) / **' + fmtNum(report.unsupported.allUnsupported.vectors) + '** vector(s): ' + report.unsupported.allUnsupported.ruleIds.map((id) => '`' + id + '`').join(', ') + '.');
    L.push('- Of these, existing test coverage keeps **' + fmtNum(report.unsupported.allUnsupported.existingTestExecutableRuleIds.length) + '** rule(s) executable via existing tests (' + (report.unsupported.allUnsupported.existingTestExecutableRuleIds.map((id) => '`' + id + '`').join(', ') || 'none') + '); the remaining **' + fmtNum(report.unsupported.allUnsupported.notExecutableRuleIds.length) + '** are not executable by the current harness and fall through to known-divergence/uncovered/runtime-path mapping classes. None are adapter/blocking candidates until the pure shape is exposed or the vector spec changes.');
    L.push('');
  }
  if (report.unsupported.byRule.length === 0) {
    L.push('None.');
  } else {
    L.push(...mdTable(['Rule', 'Vectors', 'Adapter state', 'Matching divergence IDs', 'Assessment', 'Model correction', 'Messages'], report.unsupported.byRule.map((r) => ['`' + r.ruleId + '`', fmtNum(r.vectors), r.allUnsupported ? 'all vectors unsupported (not executable)' : 'partial (some vectors supported)', (r.matchingDivergenceIds || []).join(', ') || '-', truncate(r.assessment ? r.assessment.note : '', 200), modelStatusShort(ruleById.get(r.ruleId)), truncate(r.messages.join('; '), 200)])));
  }
  L.push('');
  const noExec = rulesWithoutExecutor(report);
  const noExecByClass = {};
  for (const rule of noExec) noExecByClass[rule.conformanceClass] = (noExecByClass[rule.conformanceClass] || 0) + 1;
  L.push('## 2. Rules without executor or test (clean-core handoff priority)');
  L.push('');
  L.push('Rules with no passing executor result (not executed by an existing test or adapter): **' + fmtNum(noExec.length) + '**. Rules with no mapped executor (no existing test, no adapter): **' + fmtNum(report.uncovered.noExecutorCount) + '**. Grouped by `handoffPriority` from `mapping.json`: P0 **' + fmtNum(report.handoff.counts.P0) + '**, P1 **' + fmtNum(report.handoff.counts.P1) + '**, P2 **' + fmtNum(report.handoff.counts.P2) + '**, none **' + fmtNum(report.handoff.counts.none) + '** (counts cover all rules; this section lists rules without a passing executor result).');
  L.push('- Rules without a passing executor result by conformance class: ' + (Object.keys(noExecByClass).sort().map((key) => key + ' ' + noExecByClass[key]).join(', ') || 'none') + '. `uncovered` rules have pure-core/vector material but no executor; `runtime-path` rules need a runtime harness or kernel extraction; `data-only` / `model-only` / `known-divergence` rules are not vector-executable by design.');
  L.push('');
  for (const priority of ['P0', 'P1', 'P2', 'none']) {
    const list = noExec.filter((r) => (PRIORITY_ORDER.includes(r.handoffPriority) ? r.handoffPriority : 'none') === priority);
    if (list.length === 0) continue;
    L.push('### ' + priority + ' (' + fmtNum(list.length) + ' rules)');
    L.push('');
    L.push(...mdTable(['Rule', 'Domain', 'Class', 'Status', 'Reason', 'Oracle vectors', 'Existing tests', 'Adapter', 'Issue', 'Model correction', 'Rust location'], list.map((r) => ['`' + r.ruleId + '`', r.domain, r.conformanceClass, r.status, truncate(r.reason, 160), fmtNum(r.oracleVectors.total), r.existingTests.referenced.join(', ') || '-', r.adapter.expected ? 'expected' : 'none', r.issue === null || r.issue === undefined ? '-' : String(r.issue), modelStatusShort(r), rustLocation(r)])));
    L.push('');
  }
  L.push('## 3. Known divergences (reference only)');
  L.push('');
  const divergenceRules = report.rules.filter((r) => r.conformanceClass === 'known-divergence');
  const otherDivergenceRules = report.rules.filter((r) => r.conformanceClass !== 'known-divergence' && r.knownDivergences > 0);
  L.push('Rules classified `known-divergence`: **' + fmtNum(divergenceRules.length) + '**; other rules that carry recorded divergence counts: **' + fmtNum(otherDivergenceRules.length) + '** (per-rule counts are in `mapping.json` / `conformance-report.json`; entries themselves are not duplicated here).');
  L.push('');
  L.push('The authoritative divergence records (with expected/actual, decision register and classification) live in `verification/c4/reference-divergences.json`, owned by Goal 5. This section intentionally does not duplicate those entries: consult that file for the actual divergences and decisions. Divergence ids matched to current adapter mismatches/unsupported vectors are cross-referenced in section 1.');
  L.push('');
  if (divergenceRules.length > 0) {
    L.push(...mdTable(['Rule', 'Domain', 'Title', 'Known divergences', 'Issue', 'Model correction', 'Rust location'], divergenceRules.map((r) => ['`' + r.ruleId + '`', r.domain, truncate(r.title, 80), fmtNum(r.knownDivergences), r.issue === null || r.issue === undefined ? '-' : String(r.issue), modelStatusShort(r), rustLocation(r)])));
    L.push('');
  }
  L.push('## 4. Runtime-path rules and what the harness would need');
  L.push('');
  const runtimeRules = report.rules.filter((r) => r.conformanceClass === 'runtime-path');
  L.push('Rules classified `runtime-path`: **' + fmtNum(runtimeRules.length) + '**. These are not executable by the current oracle-vector harness because they depend on runtime state (SQLite rows, world/actor/network state, wall-clock/IO) or lack a pure kernel callable from adapters. A future harness would need either a runtime-state harness that reconstructs those inputs deterministically, or extraction of a pure kernel plus vectors. The mapping reason and runtime locations below are the starting point.');
  L.push('');
  if (runtimeRules.length === 0) {
    L.push('No rules are classified `runtime-path` in the current mapping.');
  } else {
    L.push(...mdTable(['Rule', 'Domain', 'Priority', 'Reason / what harness would need', 'Runtime location', 'Existing tests', 'Oracle vectors', 'Oracle files', 'Model correction'], runtimeRules.map((r) => ['`' + r.ruleId + '`', r.domain, r.handoffPriority, truncate(r.reason, 200), r.rustImpl.runtime.join(', ') || '-', r.existingTests.referenced.join(', ') || '-', fmtNum(r.oracleVectors.total), r.oracleFiles.join(', ') || '-', modelStatusShort(r)])));
  }
  L.push('');
  L.push('## 5. Prioritized clean-core handoff list');
  L.push('');
  const prioritized = [];
  for (const priority of ['P0', 'P1', 'P2']) {
    for (const entry of report.handoff[priority]) prioritized.push(entry);
  }
  L.push('Rules carrying an explicit handoff priority (P0 first): **' + fmtNum(prioritized.length) + '** (P0 ' + fmtNum(report.handoff.counts.P0) + ', P1 ' + fmtNum(report.handoff.counts.P1) + ', P2 ' + fmtNum(report.handoff.counts.P2) + '). Rules without priority are not repeated here; see `conformance-report.json`.');
  L.push('');
  if (prioritized.length === 0) {
    L.push('No rules carry P0/P1/P2 handoff priority in `mapping.json`.');
  } else {
    L.push(...mdTable(['Priority', 'Rule', 'Domain', 'Class', 'Title', 'Status', 'Reason', 'Oracle vectors', 'Oracle files', 'Rust location', 'Issue', 'Model correction'], prioritized.map((r) => [r.handoffPriority, '`' + r.ruleId + '`', r.domain, r.conformanceClass, truncate(r.title, 80), r.status, truncate(r.reason, 160), fmtNum(r.oracleVectors.total), r.oracleFiles.join(', ') || '-', rustLocation(r), r.issue === null || r.issue === undefined ? '-' : String(r.issue), modelStatusShort(r)])));
  }
  L.push('');
  L.push('## Lead notes');
  L.push('');
  const notes = String(notesText || '').replace(/\r\n/g, '\n').trim();
  if (notes) {
    L.push('<!-- begin handoff-notes.md -->');
    L.push(notes);
    L.push('<!-- end handoff-notes.md -->');
  } else {
    L.push('_No lead notes yet. Create `verification/c4/conformance/handoff-notes.md` to add review notes, decisions and final priorities; `--write` embeds it here and `--check` verifies `handoff.md` matches regeneration._');
  }
  L.push('');
  return L.join('\n');
}

function main() {
  const { report, notesText } = buildReport();
  const jsonText = JSON.stringify(report, null, 2) + '\n';
  const mdText = renderMd(report);
  const handoffText = renderHandoff(report, notesText);
  const outputs = [
    [opts.outJson, 'conformance-report.json', jsonText],
    [opts.outMd, 'conformance-report.md', mdText],
    [opts.handoff, 'handoff.md', handoffText],
  ];
  if (opts.write) {
    for (const [file, label, text] of outputs) {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, text);
    }
    console.log('wrote ' + outputs.map(([file]) => displayPath(file)).join(', '));
  } else {
    let drift = false;
    for (const [file, label, expected] of outputs) {
      if (!fs.existsSync(file)) {
        drift = true;
        console.error('DRIFT: ' + label + ' missing; run gen-conformance-report.mjs --write');
        continue;
      }
      const actual = fs.readFileSync(file, 'utf8');
      if (actual !== expected) {
        drift = true;
        console.error('DRIFT: ' + label + ' is out of sync with mapping/adapter/existing/blocking/notes inputs; run gen-conformance-report.mjs --write');
      }
    }
    if (drift) process.exit(1);
  }
  const s = report.summary;
  console.log('OK: conformance report: ' + s.rules.total + ' rules; ' + s.rules.executed + ' with executor; status pass ' + s.rules.byStatus.pass + ' / fail ' + s.rules.byStatus.fail + ' / unsupported ' + s.rules.byStatus.unsupported + ' / not-executed ' + s.rules.byStatus['not-executed'] + '; oracle vectors ' + s.oracleVectors.adapterHandled + ' adapter-handled (incl. unsupported), ' + s.oracleVectors.adapterSupported + ' adapter-supported (' + s.oracleVectors.coverage.adapterVerdictPct + '%) + ' + s.oracleVectors.executedByExistingOracleTests + ' existing-oracle (' + s.oracleVectors.coverage.existingOracleTestsPct + '%); union ' + s.oracleVectors.union.lowerBound + '..' + s.oracleVectors.union.upperBound + '/' + s.oracleVectors.total + ' (' + s.oracleVectors.coverage.combinedLowerBoundPct + '..' + s.oracleVectors.coverage.combinedUpperBoundPct + '%); existing tests ' + s.existingTests.pass + '/' + s.existingTests.tests + ' pass; blocking ' + s.blocking.status + (s.blocking.configured ? ' (' + s.blocking.rules + ' rules)' : ' (no rules configured)'));
  if (report.warnings.length > 0) {
    console.log('WARNINGS (' + report.warnings.length + '):');
    for (const warning of report.warnings) console.log('  - ' + warning);
  }
}

try {
  main();
} catch (err) {
  console.error('ERROR: ' + (process.env.C4_CONFORMANCE_DEBUG && err && err.stack ? err.stack : err && err.message ? err.message : String(err)));
  process.exit(2);
}
