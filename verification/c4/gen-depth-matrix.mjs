#!/usr/bin/env node
// Generate and validate the C4 Lean formalization depth matrix (Reference Model v2.0).
//
// Inputs:
//   verification/c4/rule-registry.json   (authoritative current rule state)
//   verification/c4/depth/*.json         (per-shard depth annotations, schemaVersion 1)
// Outputs:
//   verification/c4/lean-depth-matrix.json
//   verification/c4/lean-depth-matrix.md
//
//   node verification/c4/gen-depth-matrix.mjs --write
//   node verification/c4/gen-depth-matrix.mjs --check

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REGISTRY = path.join(HERE, 'rule-registry.json');
const DEPTH_DIR = path.join(HERE, 'depth');
const OUT_JSON = path.join(HERE, 'lean-depth-matrix.json');
const OUT_MD = path.join(HERE, 'lean-depth-matrix.md');

const SHARDS = ['D1', 'D2', 'D3a', 'D3b', 'D4', 'D5', 'D6', 'D7', 'D8'];
const SHARD_DOMAIN = { D1: 'D1', D2: 'D2', D3a: 'D3', D3b: 'D3', D4: 'D4', D5: 'D5', D6: 'D6', D7: 'D7', D8: 'D8' };
const LEVELS = ['A', 'B', 'C', 'D', 'E'];
const PRIORITIES = ['P1', 'P2', 'P3'];
const FORMALIZABILITY = ['exact', 'f64-rational-rounding', 'rng-roll', 'data-schema', 'state-pipeline', 'external-out-of-scope'];
const ENTRY_KEYS = ['formalizability', 'targetLevel', 'currentLevel', 'priority', 'owner', 'justification', 'limit', 'approvalRef'];
const ISSUE_RE = /^https:\/\/github\.com\/TON14\/L2Solo\/issues\/[0-9]+$/;
const DEC_RE = /^DEC-[0-9]+$/;
const PLACEHOLDERS = new Set(['', 'unassigned', 'tbd', 'unknown', 'none', 'n/a', 'na', 'todo', '?']);

const TAXONOMY = {
  A: { name: 'proven-full', leanStatus: ['proven'], summary: 'Exact/deterministic semantics: Lean definition plus theorems establish full functional correspondence to the C4 rule (spec, identity, known value, rounding and edge cases) with an explicit scope.' },
  B: { name: 'proven-component', leanStatus: ['proven', 'proven-component', 'modeled-invariant'], summary: 'Only invariants, properties or part of the function are proven; the ceiling is stated explicitly in limit. Upgrade to A where tractable, otherwise record why B is the ceiling.' },
  C: { name: 'math-model', leanStatus: ['math-model'], summary: 'f64/continuous/RNG rule: exact-rational or abstract mathematical model with proven bounds, monotonicity, rounding, clamp and known-value properties. Bit-exact double/RNG behaviour stays tested-only under oracle vectors and is never claimed as proven; limit records what remains vector-pinned.' },
  D: { name: 'data-invariant', leanStatus: ['data-invariant'], summary: 'Data/record/content rule: Lean schema or integrity predicates with proven invariants plus data-audit evidence; individual data rows are not formalized (recorded in limit).' },
  E: { name: 'vector-only/out-of-scope', leanStatus: ['not-applicable'], summary: 'No Lean model by explicit approval (DEC or issue): external schedules/scripts, RNG stream, unpinned authority or another unformalizable boundary. Requires approvalRef.' },
};
const FORMALIZABILITY_DEFS = {
  exact: 'Deterministic integer/rational/state/predicate semantics; target A (full) or B (component with justification).',
  'f64-rational-rounding': 'Floating-point, continuous or rounding arithmetic; target C (rational/abstract math model + invariants; f64 pinned by vectors).',
  'rng-roll': 'RNG-driven selection/roll rules; model roll semantics, ranges, caps and tie conventions (never the PRNG stream); target C.',
  'data-schema': 'Reference data, record or content integrity rules; target D (Lean predicate/schema + data-audit evidence).',
  'state-pipeline': 'State-machine, context, interaction or pipeline semantics; target A (full) or B (component/parameterised model with explicit limit).',
  'external-out-of-scope': 'External scripts/schedules or unpinned authority boundary; target E with approvalRef, or B with an explicit limit when a meaningful parameterised abstract model exists.',
};

// Target-level mapping enforced for every rule: the intrinsic semantics decides the
// depth family, so an f64/RNG rule can never be presented as proven-full (A) and a
// data rule can never claim A/B/C without being reclassified as exact/state.
const TARGET_BY_FORMALIZABILITY = {
  exact: ['A', 'B'],
  'f64-rational-rounding': ['C'],
  'rng-roll': ['C'],
  'data-schema': ['D'],
  'state-pipeline': ['A', 'B'],
  'external-out-of-scope': ['E', 'B'],
};
const LIMIT_REQUIRED_LEVELS = ['B', 'C', 'D'];

const errors = [];
const fail = (msg) => errors.push(msg);
const isText = (v) => typeof v === 'string' && v.trim().length > 0;
const isPlaceholder = (v) => !isText(v) || PLACEHOLDERS.has(v.trim().toLowerCase()) || v.trim().toLowerCase().startsWith('tbd') || v.trim().toLowerCase().startsWith('unassigned');
const readJson = (file, label) => {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch (e) { fail(`${label}: cannot parse JSON (${e.message})`); return null; }
};

const registry = readJson(REGISTRY, 'rule-registry.json');
if (!registry || !Array.isArray(registry.rules)) {
  console.error('FAIL: rule-registry.json missing rules');
  process.exit(1);
}
const rules = registry.rules;
const byId = new Map(rules.map((r) => [r.id, r]));

const shardRules = {};
const annotations = new Map();
for (const shard of SHARDS) {
  const file = path.join(DEPTH_DIR, `${shard}.json`);
  if (!fs.existsSync(file)) { fail(`depth/${shard}.json: missing shard fragment`); continue; }
  const frag = readJson(file, `depth/${shard}.json`);
  if (!frag || typeof frag !== 'object') continue;
  if (frag.schemaVersion !== 1) fail(`depth/${shard}.json: schemaVersion must be 1`);
  if (frag.shard !== shard) fail(`depth/${shard}.json: shard field must be ${shard}`);
  if (!isText(frag.notes)) fail(`depth/${shard}.json: notes must be a non-empty string`);
  if (!frag.rules || typeof frag.rules !== 'object' || Array.isArray(frag.rules)) { fail(`depth/${shard}.json: rules must be an object`); continue; }
  shardRules[shard] = new Set();
  for (const [ruleId, entry] of Object.entries(frag.rules)) {
    const where = `depth/${shard}.json rule ${ruleId}`;
    shardRules[shard].add(ruleId);
    if (!byId.has(ruleId)) { fail(`${where}: unknown rule id`); continue; }
    if (annotations.has(ruleId)) { fail(`${where}: duplicate rule id (also in another shard)`); continue; }
    const rule = byId.get(ruleId);
    if (rule.domain !== SHARD_DOMAIN[shard]) fail(`${where}: rule domain ${rule.domain} does not match shard ${shard} (${SHARD_DOMAIN[shard]})`);
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) { fail(`${where}: entry must be an object`); continue; }
    for (const key of Object.keys(entry)) if (!ENTRY_KEYS.includes(key)) fail(`${where}: unknown field ${key}`);
    if (!FORMALIZABILITY.includes(entry.formalizability)) fail(`${where}: formalizability ${entry.formalizability} not in ${FORMALIZABILITY.join('|')}`);
    if (!LEVELS.includes(entry.targetLevel)) fail(`${where}: targetLevel ${entry.targetLevel} not in A-E`);
    if (FORMALIZABILITY.includes(entry.formalizability) && LEVELS.includes(entry.targetLevel) && !TARGET_BY_FORMALIZABILITY[entry.formalizability].includes(entry.targetLevel)) {
      fail(`${where}: formalizability ${entry.formalizability} cannot target level ${entry.targetLevel} (allowed: ${TARGET_BY_FORMALIZABILITY[entry.formalizability].join('/')})`);
    }
    if (LIMIT_REQUIRED_LEVELS.includes(entry.targetLevel) && isPlaceholder(entry.limit)) {
      fail(`${where}: targetLevel ${entry.targetLevel} requires a non-empty limit recording the component/data/vector boundary`);
    }
    if (entry.limit !== undefined && isPlaceholder(entry.limit)) {
      fail(`${where}: limit must be a concrete non-placeholder string`);
    }
    if (!PRIORITIES.includes(entry.priority)) fail(`${where}: priority ${entry.priority} not in ${PRIORITIES.join('|')}`);
    if (isPlaceholder(entry.owner)) fail(`${where}: owner must be a concrete non-placeholder string`);
    if (isPlaceholder(entry.justification)) fail(`${where}: justification must be a concrete non-placeholder string`);
    if (entry.limit !== undefined && !isText(entry.limit)) fail(`${where}: limit must be a non-empty string when present`);
    if (entry.targetLevel === 'E' && !(isText(entry.approvalRef) && (ISSUE_RE.test(entry.approvalRef) || DEC_RE.test(entry.approvalRef)))) fail(`${where}: targetLevel E requires approvalRef (issue URL or DEC id)`);
    if (entry.approvalRef !== undefined && !(isText(entry.approvalRef) && (ISSUE_RE.test(entry.approvalRef) || DEC_RE.test(entry.approvalRef)))) fail(`${where}: approvalRef must be an issue URL or DEC id`);
    if (entry.currentLevel !== undefined && entry.currentLevel !== null && !LEVELS.includes(entry.currentLevel)) fail(`${where}: currentLevel must be A-E or null`);
    annotations.set(ruleId, { shard, entry });
  }
}
for (const r of rules) if (!annotations.has(r.id)) fail(`depth/*: rule ${r.id} is not annotated in any shard fragment`);

const deriveCurrentLevel = (rule, entry, where) => {
  const st = rule.leanStatus;
  let derived;
  const allowedProvenLike = ['proven', 'proven-component', 'modeled-invariant'];
  if (st === 'not-modeled') derived = null;
  else if (st === 'not-applicable') derived = 'E';
  else if (st === 'math-model') derived = 'C';
  else if (st === 'data-invariant') derived = 'D';
  else if (allowedProvenLike.includes(st)) derived = 'B';
  else derived = null;
  if (entry.currentLevel === undefined) return derived;
  const lvl = entry.currentLevel;
  if (lvl === 'A') { if (st !== 'proven') fail(`${where}: currentLevel A requires leanStatus proven (got ${st})`); return 'A'; }
  if (lvl === 'B') { if (!allowedProvenLike.includes(st)) fail(`${where}: currentLevel B requires leanStatus proven/proven-component/modeled-invariant (got ${st})`); return 'B'; }
  if (lvl === 'C') { if (st !== 'math-model') fail(`${where}: currentLevel C requires leanStatus math-model (got ${st})`); return 'C'; }
  if (lvl === 'D') { if (st !== 'data-invariant') fail(`${where}: currentLevel D requires leanStatus data-invariant (got ${st})`); return 'D'; }
  if (lvl === 'E') { if (st !== 'not-applicable') fail(`${where}: currentLevel E requires leanStatus not-applicable (got ${st})`); return 'E'; }
  if (lvl === null) { if (st !== 'not-modeled') fail(`${where}: currentLevel null requires leanStatus not-modeled (got ${st})`); return null; }
  return derived;
};

const matrixRules = [];
for (const rule of rules) {
  const ann = annotations.get(rule.id);
  if (!ann) continue;
  const { shard, entry } = ann;
  const where = `depth/${shard}.json rule ${rule.id}`;
  const leanSpec = rule.leanSpec && typeof rule.leanSpec === 'object' ? rule.leanSpec : {};
  const leanTheorems = Array.isArray(leanSpec.theorems) ? leanSpec.theorems : [];
  const refinementTheorems = Array.isArray(rule.refinementTheorems) ? rule.refinementTheorems : [];
  const currentLevel = deriveCurrentLevel(rule, entry, where);
  const out = {
    ruleId: rule.id,
    domain: rule.domain,
    shard,
    title: rule.title,
    currentLeanStatus: rule.leanStatus,
    currentClassification: rule.classification,
    currentRefinementStatus: rule.refinementStatus,
    currentGapStatus: rule.gapStatus,
    issue: rule.issue ?? null,
    formalizability: entry.formalizability,
    currentLevel,
    targetLevel: entry.targetLevel,
    priority: entry.priority,
    owner: entry.owner,
    justification: entry.justification,
    leanSpecModule: rule.leanSpecModule ?? null,
    leanTheoremCount: leanTheorems.length,
    refinementModule: rule.refinementModule ?? null,
    refinementTheoremCount: refinementTheorems.length,
  };
  if (entry.limit !== undefined) out.limit = entry.limit;
  if (entry.approvalRef !== undefined) out.approvalRef = entry.approvalRef;
  matrixRules.push(out);
}

const inc = (obj, key) => { obj[key] = (obj[key] || 0) + 1; };
const currentCounts = { none: 0, A: 0, B: 0, C: 0, D: 0, E: 0 };
const targetCounts = { A: 0, B: 0, C: 0, D: 0, E: 0 };
const byDomain = {};
const byFormalizability = {};
const byPriority = {};
for (const r of matrixRules) {
  inc(currentCounts, r.currentLevel === null ? 'none' : r.currentLevel);
  inc(targetCounts, r.targetLevel);
  byDomain[r.domain] = byDomain[r.domain] || { rules: 0, current: { none: 0, A: 0, B: 0, C: 0, D: 0, E: 0 }, target: { A: 0, B: 0, C: 0, D: 0, E: 0 } };
  byDomain[r.domain].rules += 1;
  inc(byDomain[r.domain].current, r.currentLevel === null ? 'none' : r.currentLevel);
  inc(byDomain[r.domain].target, r.targetLevel);
  inc(byFormalizability, r.formalizability);
  inc(byPriority, r.priority);
}
const notModeled = matrixRules.filter((r) => r.currentLevel === null);
const notModeledByFormalizability = {};
const notModeledByTarget = {};
for (const r of notModeled) { inc(notModeledByFormalizability, r.formalizability); inc(notModeledByTarget, r.targetLevel); }
const belowTarget = matrixRules.filter((r) => r.currentLevel !== r.targetLevel);
const missingEvidence = matrixRules.filter((r) => {
  const st = r.currentLeanStatus;
  if (['A', 'B'].includes(r.currentLevel)) return !['proven', 'proven-component', 'modeled-invariant'].includes(st) || r.leanTheoremCount === 0;
  if (r.currentLevel === 'C') return st !== 'math-model' || r.leanTheoremCount === 0;
  if (r.currentLevel === 'D') return st !== 'data-invariant' || r.leanTheoremCount === 0;
  if (r.currentLevel === 'E') return st !== 'not-applicable';
  return false;
});

const matrix = {
  schemaVersion: 1,
  title: 'C4 Lean Formalization Depth Matrix (Reference Model v2.0)',
  generated: registry.baseline && registry.baseline.generated ? registry.baseline.generated : '2026-12-17',
  registry: 'rule-registry.json',
  coverageMatrix: 'coverage-matrix.json',
  baseline: {
    worktreeCommit: registry.baseline ? registry.baseline.worktreeCommit : null,
    preCutoverJsCommit: registry.baseline ? registry.baseline.preCutoverJsCommit : null,
  },
  taxonomy: TAXONOMY,
  formalizability: FORMALIZABILITY_DEFS,
  targetMapping: TARGET_BY_FORMALIZABILITY,
  completion: {
    totalRules: matrixRules.length,
    rulesNotModeled: notModeled.length,
    rulesBelowTarget: belowTarget.length,
    rulesWithMissingEvidence: missingEvidence.length,
    fullClosure: notModeled.length === 0 && belowTarget.length === 0 && missingEvidence.length === 0,
  },
  summary: {
    byCurrentLevel: currentCounts,
    byTargetLevel: targetCounts,
    byDomain,
    byFormalizability,
    byPriority,
    notModeledByFormalizability,
    notModeledByTarget,
  },
  rules: matrixRules,
};

const mdEscape = (v) => String(v ?? '').replace(/\|/g, '\\|').replace(/\n/g, ' ');
const renderMd = (m) => {
  const L = [];
  L.push('# C4 Lean Formalization Depth Matrix (Reference Model v2.0)');
  L.push('');
  L.push('> Generated from `rule-registry.json` plus `verification/c4/depth/*.json` by `verification/c4/gen-depth-matrix.mjs --write`. Do not hand-edit; `--check` fails when this file or `lean-depth-matrix.json` is out of sync.');
  L.push('');
  L.push(`Schema version: ${m.schemaVersion} - Generated: ${m.generated} - Registry: \`${m.registry}\` - Coverage matrix: \`${m.coverageMatrix}\` - Baseline commit: \`${m.baseline.worktreeCommit}\``);
  L.push('');
  L.push('## Depth taxonomy (A-E)');
  L.push('');
  L.push('| Level | Name | leanStatus | Definition |');
  L.push('| --- | --- | --- | --- |');
  for (const lvl of LEVELS) {
    const t = m.taxonomy[lvl];
    L.push(`| ${lvl} | ${t.name} | ${t.leanStatus.map((s) => '\`' + s + '\`').join(', ')} | ${mdEscape(t.summary)} |`);
  }
  L.push('');
  L.push('Formalizability categories: ' + Object.entries(m.formalizability).map(([k, v]) => `\`${k}\` - ${v}`).join('; ') + '.');
  L.push('');
  L.push('## Summary');
  L.push('');
  L.push(`- Rules in depth matrix: **${m.completion.totalRules}** (of ${m.completion.totalRules} registry rules)`);
  L.push(`- Not modeled (current level none): **${m.completion.rulesNotModeled}**`);
  L.push(`- Rules below target level: **${m.completion.rulesBelowTarget}**`);
  L.push(`- Rules with missing evidence for the claimed level: **${m.completion.rulesWithMissingEvidence}**`);
  L.push(`- Full depth closure: **${m.completion.fullClosure ? 'yes' : 'no'}**`);
  L.push('');
  L.push('### Current level distribution');
  L.push('');
  L.push('| Level | Name | Rules |');
  L.push('| --- | --- | --- |');
  for (const lvl of ['none', ...LEVELS]) {
    const name = lvl === 'none' ? 'not-modeled' : m.taxonomy[lvl].name;
    L.push(`| ${lvl} | ${name} | ${m.summary.byCurrentLevel[lvl] || 0} |`);
  }
  L.push('');
  L.push('### Target level distribution');
  L.push('');
  L.push('| Level | Name | Rules |');
  L.push('| --- | --- | --- |');
  for (const lvl of LEVELS) L.push(`| ${lvl} | ${m.taxonomy[lvl].name} | ${m.summary.byTargetLevel[lvl] || 0} |`);
  L.push('');
  L.push('### Rules by domain and current level');
  L.push('');
  L.push('| Domain | Rules | A | B | C | D | E | none |');
  L.push('| --- | --- | --- | --- | --- | --- | --- | --- |');
  for (const d of Object.keys(m.summary.byDomain).sort()) {
    const row = m.summary.byDomain[d];
    L.push(`| ${d} | ${row.rules} | ${row.current.A} | ${row.current.B} | ${row.current.C} | ${row.current.D} | ${row.current.E} | ${row.current.none} |`);
  }
  L.push('');
  L.push('### Not-modeled rules by formalizability and target level');
  L.push('');
  L.push('| Formalizability | Rules |');
  L.push('| --- | --- |');
  for (const f of FORMALIZABILITY) L.push(`| \`${f}\` | ${m.summary.notModeledByFormalizability[f] || 0} |`);
  L.push('');
  L.push('| Target level | Rules |');
  L.push('| --- | --- |');
  for (const lvl of LEVELS) L.push(`| ${lvl} | ${m.summary.notModeledByTarget[lvl] || 0} |`);
  L.push('');
  L.push('### Priority distribution');
  L.push('');
  L.push('| Priority | Rules |');
  L.push('| --- | --- |');
  for (const p of PRIORITIES) L.push(`| ${p} | ${m.summary.byPriority[p] || 0} |`);
  L.push('');
  L.push('## Rules');
  L.push('');
  for (const d of Object.keys(m.summary.byDomain).sort()) {
    L.push(`### ${d} (${m.summary.byDomain[d].rules} rules)`);
    L.push('');
    L.push('| Rule | leanStatus | Current | Target | Formalizability | Priority | Owner | Justification / limit |');
    L.push('| --- | --- | --- | --- | --- | --- | --- | --- |');
    for (const r of m.rules.filter((x) => x.domain === d)) {
      let note = mdEscape(r.justification);
      if (r.limit) note += ` **Limit:** ${mdEscape(r.limit)}`;
      if (r.approvalRef) note += ` **Approval:** ${mdEscape(r.approvalRef)}`;
      L.push(`| \`${r.ruleId}\` | ${r.currentLeanStatus} | ${r.currentLevel === null ? 'none' : r.currentLevel} | ${r.targetLevel} | ${r.formalizability} | ${r.priority} | ${mdEscape(r.owner)} | ${note} |`);
    }
    L.push('');
  }
  return L.join('\n') + '\n';
};

const mode = process.argv.includes('--write') ? 'write' : 'check';
if (errors.length) {
  console.error(`FAIL: ${errors.length} depth matrix error(s):`);
  for (const e of errors) console.error('  - ' + e);
  process.exit(1);
}
const jsonText = JSON.stringify(matrix, null, 2) + '\n';
const mdText = renderMd(matrix);
if (mode === 'write') {
  fs.writeFileSync(OUT_JSON, jsonText);
  fs.writeFileSync(OUT_MD, mdText);
  console.log('wrote verification/c4/lean-depth-matrix.json and lean-depth-matrix.md');
} else {
  let drift = false;
  for (const [file, expected] of [[OUT_JSON, jsonText], [OUT_MD, mdText]]) {
    if (!fs.existsSync(file)) { drift = true; console.error(`DRIFT: ${path.basename(file)} missing; run gen-depth-matrix.mjs --write`); continue; }
    if (fs.readFileSync(file, 'utf8') !== expected) { drift = true; console.error(`DRIFT: ${path.basename(file)} out of sync with registry+depth fragments; run gen-depth-matrix.mjs --write`); }
  }
  if (drift) process.exit(1);
}
const c = matrix.summary.byCurrentLevel;
console.log(`OK: depth matrix ${matrixRules.length}/${rules.length} rules; current levels A ${c.A} / B ${c.B} / C ${c.C} / D ${c.D} / E ${c.E} / none ${c.none}; targets A ${targetCounts.A} / B ${targetCounts.B} / C ${targetCounts.C} / D ${targetCounts.D} / E ${targetCounts.E}; below target ${belowTarget.length}; missing evidence ${missingEvidence.length}`);
