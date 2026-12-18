#!/usr/bin/env node
// C4 Runtime Target Matrix generator, drift guard and selftest.
//
// Public-safe reference-target freeze for all 316 C4 rules / 8 domains and
// semantic/scope items A1-A11. Consumes:
//   verification/c4/rule-registry.json
//   verification/c4/reference-divergences.json
//   verification/c4/citations.json
//   verification/c4/lean-depth-matrix.json
//   verification/c4/coverage-matrix.json
//   verification/c4/lean-assets.md
//   verification/c4/conformance/{mapping,model-corrections,conformance-report,adapter-results,divergence-crosswalk,blocking-rules,existing-test-results}.json
//   verification/c4/runtime-target-decisions.json
// and emits/validates:
//   verification/c4/runtime-target-matrix.json
//   verification/c4/runtime-target-matrix.md
//
// Usage:
//   node verification/c4/check-runtime-target-matrix.mjs --write
//   node verification/c4/check-runtime-target-matrix.mjs --check
//   node verification/c4/check-runtime-target-matrix.mjs --selftest
//   optional: --root=DIR
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = path.resolve(HERE, '../..');
const C4 = 'verification/c4';
const MATRIX_JSON = C4 + '/runtime-target-matrix.json';
const MATRIX_MD = C4 + '/runtime-target-matrix.md';
const DECISIONS_JSON = C4 + '/runtime-target-decisions.json';

const TARGET_CLASSES = ['C4-canonical-internal', 'C4-canonical-public', 'L2Solo-policy', 'configurable', 'out-of-scope', 'explicit-ceiling/default'];
const AUTHORITY_LABELS = ['C4-public', 'C4-internal-provisional', 'L2Solo-policy', 'out-of-scope', 'explicit-ceiling'];
const STATUSES = ['resolved', 'explicit-ceiling', 'runtime-handoff', 'out-of-scope'];
const CONFIDENCES = ['high', 'medium-high', 'medium', 'low', 'not-applicable'];
const AUTHORITY_BY_TARGET = {
  'C4-canonical-internal': 'C4-internal-provisional',
  'C4-canonical-public': 'C4-public',
  'L2Solo-policy': 'L2Solo-policy',
  'out-of-scope': 'out-of-scope',
  'explicit-ceiling/default': 'explicit-ceiling',
  configurable: 'L2Solo-policy'
};
const DOMAIN_ORDER = ['D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8'];
const ISSUE_URL_RE = /^https:\/\/github\.com\/TON14\/L2Solo\/issues\/\d+$/;
const DECISION_IDS = Array.from({ length: 29 }, (_, i) => 'DEC-' + (i + 1));
const SEMANTIC_IDS = Array.from({ length: 11 }, (_, i) => 'A' + (i + 1));
const SIGN_OFF_IDS = ['policy-boundary', 'A7', 'A10'];

const LABEL_MAPPING_NOTE = 'Public-safe label mapping: the internal working labels that used the private-source acronym (internal provisional / internal canonical) are published here as C4-internal-provisional / C4-canonical-internal; 1:1 mapping, no semantic change; internal working notes retain the acronym.';
const AUTHORITY_POLICY = {
  summary: 'Evidence hierarchy applied to the frozen target: (1) internal four-build cross-check agreement is the default internal provisional canonical for C4-family behavior, confidence medium-high, with public divergence recorded; (2) internal + public/emulator agreement raises confidence; (3) internal-only vs public conflict follows the internal target by default and records public divergence, or an explicit ceiling where the behavior looks config/repack-specific; (4) public/emulator-only evidence is secondary and cited; (5) web/guides are context/corroboration only, never the sole basis for constants.',
  noUnlabelledTargets: true,
  publicSafeArtifactsOnly: true
};

function _join() { return Array.prototype.slice.call(arguments).join(''); }
function _rx(pattern, label) { return [new RegExp(pattern, 'i'), label]; }
function buildForbidden() {
  return [
    _rx(_join('_', 'va', 'ult'), 'private archive path token'),
    _rx(_join('/', 'ho', 'me', '/'), 'local absolute home path'),
    _rx(_join('l2', 'of', 'f'), 'private client build token'),
    _rx('\\b' + _join('p', 'ts') + '\\b', 'private client edition token'),
    _rx(_join('c4_', 'p', 'ts'), 'private archive token'),
    _rx(_join('pre', 'm_c4'), 'private archive prefix token'),
    _rx(_join('post', 'pacific'), 'private archive token'),
    _rx(_join('script', '\\.7z'), 'private archive filename'),
    _rx(_join('item', 'data'), 'private script filename'),
    _rx(_join('skill', 'data'), 'private script filename'),
    _rx(_join('pc_', 'para', 'meter'), 'private script filename'),
    _rx(_join('npc', 'data'), 'private script filename'),
    _rx(_join('dye', 'data'), 'private script filename'),
    _rx(_join('pet', 'data'), 'private script filename'),
    _rx(_join('multi', 'sell'), 'private script filename'),
    _rx(_join('skill', 'acquire'), 'private script filename'),
    _rx(_join('setting', '\\.txt'), 'private script filename'),
    _rx(_join('castle', 'data'), 'private script filename'),
    _rx(_join('door', 'data'), 'private script filename'),
    _rx(_join('deco', 'data'), 'private script filename'),
    _rx(_join('npc', 'pos'), 'private script filename'),
    _rx(_join('manor', 'data\\.txt'), 'private script filename'),
    _rx(_join('ai', '\\.obj'), 'private compiled script filename'),
    _rx(_join('tax_', 'sysget_rate'), 'private reference script key'),
    _rx(_join('tribute_', 'rate'), 'private reference script key'),
    _rx('\\+0x' + '87c' + '\\b', 'private reference struct offset'),
    _rx(_join('hu', 'zaro'), 'forbidden reference token')
  ];
}
const FORBIDDEN = buildForbidden();
const TARGET_OPEN_PATTERNS = [
  /\bTBD\b/i,
  /\bTODO\b/i,
  /\bto be (?:decided|determined|confirmed|defined|resolved|announced)\b/i,
  /\bremains? (?:open|undecided|unresolved|pending|TBD)\b/i,
  /\b(?:target|decision|status|default|question|item|value|choice)\s+(?:is|remains?|still|currently)?\s*(?:open|TBD|unresolved|pending|undecided)\b/i,
  /\bopen\s+(?:target|question|item|decision|issue)\b/i,
  /\bopen\/tbd\b/i,
  /\bopen[- ]tbd\b/i,
  /^\s*(?:open|tbd|todo|pending|unresolved|unknown)\s*$/i,
  /\bcurrently open\b/i,
  /\bstill open\b/i,
  /\bnot (?:yet )?decided\b/i,
  /\bno (?:decision|target) yet\b/i,
  /\bpending\s+(?:decision|target|status)\b/i
];

function hasTargetOpenMarker(text) {
  return TARGET_OPEN_PATTERNS.some((re) => re.test(String(text || '')));
}
function scanForbiddenText(text, where, errors) {
  const lines = String(text).split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    for (const pair of FORBIDDEN) {
      const m = lines[i].match(pair[0]);
      if (m) errors.push(where + ':' + (i + 1) + ': forbidden ' + pair[1] + ' (' + JSON.stringify(m[0]) + ')');
    }
  }
}
function issueNum(url) {
  if (typeof url !== 'string') return null;
  const m = url.match(/\/issues\/(\d+)$/);
  return m ? Number(m[1]) : null;
}
function isIssueUrl(url) { return typeof url === 'string' && ISSUE_URL_RE.test(url); }
function sortedUniqueNums(nums) { return Array.from(new Set(nums.map(Number).filter(Number.isFinite))).sort((a, b) => a - b); }
function issueUrlsFromNums(nums) { return sortedUniqueNums(nums).map((n) => 'https://github.com/TON14/L2Solo/issues/' + n); }
function sortedUniqueStrings(arr) { return Array.from(new Set(arr.filter((x) => typeof x === 'string'))).sort(); }
function countBy(arr, fn) {
  const out = {};
  for (const item of arr) {
    const key = fn(item);
    out[key] = (out[key] || 0) + 1;
  }
  return out;
}
function sortedObject(obj) {
  const out = {};
  for (const key of Object.keys(obj).sort()) out[key] = obj[key];
  return out;
}
function readJson(root, rel, errors) {
  try { return JSON.parse(fs.readFileSync(path.join(root, rel), 'utf8')); }
  catch (e) { errors.push(rel + ': ' + e.message); return null; }
}
function readText(root, rel, errors) {
  try { return fs.readFileSync(path.join(root, rel), 'utf8'); }
  catch (e) { errors.push(rel + ': ' + e.message); return null; }
}
function loadSources(root, errors) {
  const s = {
    registry: readJson(root, C4 + '/rule-registry.json', errors),
    divergences: readJson(root, C4 + '/reference-divergences.json', errors),
    citations: readJson(root, C4 + '/citations.json', errors),
    depth: readJson(root, C4 + '/lean-depth-matrix.json', errors),
    coverage: readJson(root, C4 + '/coverage-matrix.json', errors),
    mapping: readJson(root, C4 + '/conformance/mapping.json', errors),
    modelCorrections: readJson(root, C4 + '/conformance/model-corrections.json', errors),
    report: readJson(root, C4 + '/conformance/conformance-report.json', errors),
    adapter: readJson(root, C4 + '/conformance/adapter-results.json', errors),
    crosswalk: readJson(root, C4 + '/conformance/divergence-crosswalk.json', errors),
    blocking: readJson(root, C4 + '/conformance/blocking-rules.json', errors),
    existingTests: readJson(root, C4 + '/conformance/existing-test-results.json', errors),
    leanAssets: readText(root, C4 + '/lean-assets.md', errors)
  };
  if (Object.values(s).some((v) => v === null)) return null;
  return s;
}

function computeCounts(s) {
  const R = s.registry.rules;
  const rep = s.report;
  const byStatus = rep && rep.summary && rep.summary.rules && rep.summary.rules.byStatus ? rep.summary.rules.byStatus : {};
  const lean = String(s.leanAssets || '').match(/C4Spec (\d+), C4Refinement (\d+)/);
  const c4SpecAudits = lean ? Number(lean[1]) : null;
  const c4RefinementAudits = lean ? Number(lean[2]) : null;
  const bridged = R.filter((r) => r.refinementStatus !== 'none');
  const xw = s.crosswalk && s.crosswalk.rules ? Object.entries(s.crosswalk.rules) : [];
  const xwExplained = xw.filter((pair) => pair[1].verdict === 'explained');
  const xwExplainedLag = xwExplained.filter((pair) => pair[1].issue);
  const failIds = rep.rules.filter((r) => r.status === 'fail').map((r) => r.ruleId);
  return {
    rules: R.length,
    domains: DOMAIN_ORDER.length,
    rulesByDomain: Object.fromEntries(DOMAIN_ORDER.map((d) => [d, R.filter((r) => r.domain === d).length])),
    classification: sortedObject(countBy(R, (r) => r.classification)),
    leanStatus: sortedObject(countBy(R, (r) => r.leanStatus)),
    refinementStatus: sortedObject(countBy(R, (r) => r.refinementStatus)),
    gapStatus: sortedObject(countBy(R, (r) => r.gapStatus)),
    conformanceClass: sortedObject(countBy(s.mapping.rules, (r) => r.conformanceClass)),
    conformanceStatus: sortedObject(countBy(rep.rules, (r) => r.status)),
    handoffPriority: sortedObject(countBy(s.mapping.rules, (r) => r.handoffPriority)),
    bridgedRules: bridged.length,
    bridgedProven: bridged.filter((r) => r.refinementStatus === 'proven').length,
    bridgedPartial: bridged.filter((r) => r.refinementStatus === 'partial').length,
    refinedRules: R.filter((r) => r.classification === 'refined').length,
    refinementModules: new Set(bridged.map((r) => r.refinementModule)).size,
    divergences: s.divergences.divergences.length,
    rulesWithDivergences: new Set(s.divergences.divergences.map((d) => d.ruleId)).size,
    decisions: s.divergences.decisionRegister.length,
    citations: Object.keys(s.citations.citations).length,
    citationKinds: sortedObject(countBy(Object.values(s.citations.citations), (c) => c.kind)),
    oracleVectorFiles: Object.keys(s.citations.oracleVectorFiles).length,
    oracleVectors: rep.summary.oracleVectors.total,
    coverageRows: s.coverage.rows.length,
    coverageOutOfScopeRows: s.coverage.rows.filter((r) => r.outOfScopeReason).length,
    depth: {
      byCurrentLevel: sortedObject(s.depth.summary.byCurrentLevel),
      byTargetLevel: sortedObject(s.depth.summary.byTargetLevel),
      rulesAtTarget: s.depth.completion && s.depth.completion.rulesBelowTarget === 0 && s.depth.completion.rulesNotModeled === 0 ? s.depth.completion.totalRules : 0
    },
    conformance: {
      pass: byStatus.pass || 0,
      fail: byStatus.fail || 0,
      unsupported: byStatus.unsupported || 0,
      notExecuted: byStatus['not-executed'] || 0
    },
    adapter: {
      handled: rep.adapters.executed,
      supported: rep.adapters.supported,
      pass: rep.adapters.pass,
      fail: rep.adapters.fail,
      unsupported: rep.adapters.unsupported,
      rulesWithAdapter: rep.adapters.rulesWithAdapter,
      rulesWithAdapterExecution: rep.adapters.rulesWithAdapterExecution,
      rulesAllUnsupported: rep.adapters.rulesAllUnsupported
    },
    existingOracle: {
      executed: rep.summary.oracleVectors.executedByExistingOracleTests,
      fileLevel: rep.summary.oracleVectors.fileLevelByExistingOracleTests,
      unionLower: rep.summary.oracleVectors.union.lowerBound,
      unionUpper: rep.summary.oracleVectors.union.upperBound,
      unionTotal: rep.summary.oracleVectors.total,
      unionPct: rep.summary.oracleVectors.coverage.combinedLowerBoundPct,
      adapterSupportedPct: rep.summary.oracleVectors.coverage.adapterVerdictPct,
      adapterHandledPct: rep.summary.oracleVectors.coverage.adapterHandledPct
    },
    existingTests: {
      binaries: rep.existingTests.totals.binaries,
      tests: rep.existingTests.totals.tests,
      pass: rep.existingTests.totals.pass,
      fail: rep.existingTests.totals.fail,
      ignored: rep.existingTests.totals.ignored,
      complete: rep.existingTests.complete
    },
    mismatch: {
      rules: rep.mismatchAnalysis.counts.rules,
      vectors: rep.mismatchAnalysis.counts.vectors,
      documentedRules: rep.mismatchAnalysis.counts.documentedRules,
      documentedVectors: rep.mismatchAnalysis.counts.documentedVectors,
      newFindingRules: rep.mismatchAnalysis.counts.newFindingRules,
      newFindingVectors: rep.mismatchAnalysis.counts.newFindingVectors
    },
    crosswalk: {
      entries: xw.length,
      explained: xwExplained.length,
      explainedRuntimeLag: xwExplainedLag.length,
      unsupported: xw.filter((pair) => pair[1].verdict === 'unsupported').length,
      unapplied: rep.divergenceCrosswalk.unappliedRuleIds.length
    },
    blocking: {
      rules: s.blocking.rules.length,
      status: rep.blocking.status,
      violations: rep.blocking.violations.length,
      existingTestsPass: rep.blocking.existingTestsPass
    },
    modelCorrections: {
      decisions: s.modelCorrections.decisions.length,
      rulesWithDecision: Object.keys(s.modelCorrections.ruleIndex).length,
      pending: rep.modelCorrections.pendingModelCorrectionRules,
      followUp: rep.modelCorrections.followUpRules,
      open: rep.modelCorrections.openRules
    },
    failRuleIds: failIds.sort(),
    formal: {
      c4SpecAudits,
      c4RefinementAudits,
      refinementModules: new Set(bridged.map((r) => r.refinementModule)).size,
      ruleTheoremClaims: R.reduce((sum, r) => sum + (((r.leanSpec && r.leanSpec.theorems) || []).length) + ((r.refinementTheorems || []).length), 0)
    }
  };
}

function validateSources(s, errors) {
  const R = s.registry.rules;
  if (!Array.isArray(R) || R.length !== 316) { errors.push('rule-registry.json: expected 316 rules, found ' + (Array.isArray(R) ? R.length : 'n/a')); return null; }
  const ids = R.map((r) => r.id);
  if (new Set(ids).size !== ids.length) errors.push('rule-registry.json: duplicate rule id');
  const idSet = new Set(ids);
  const mapById = new Map(s.mapping.rules.map((r) => [r.ruleId, r]));
  const repById = new Map(s.report.rules.map((r) => [r.ruleId, r]));
  const depById = new Map(s.depth.rules.map((r) => [r.ruleId, r]));
  const covRuleRows = s.coverage.rows.filter((r) => r.ruleId);
  const covById = new Map(covRuleRows.map((r) => [r.ruleId, r]));
  for (const [label, list] of [['mapping', s.mapping.rules], ['conformance-report', s.report.rules], ['lean-depth-matrix', s.depth.rules], ['coverage rule rows', covRuleRows]]) {
    const set = new Set(list.map((r) => r.ruleId));
    if (set.size !== 316 || list.length !== 316) errors.push(label + ': expected 316 unique rule rows, found ' + list.length + ' / ' + set.size);
    for (const id of ids) if (!set.has(id)) errors.push(label + ': missing rule ' + id);
    for (const id of set) if (!idSet.has(id)) errors.push(label + ': extra rule ' + id);
  }
  for (const r of R) {
    const m = mapById.get(r.id), rp = repById.get(r.id), dp = depById.get(r.id), cv = covById.get(r.id);
    if (!m || !rp || !dp || !cv) continue;
    if (m.domain !== r.domain || rp.domain !== r.domain || dp.domain !== r.domain || cv.domain !== r.domain) errors.push('domain drift for ' + r.id);
    if (m.title !== r.title || rp.title !== r.title || dp.title !== r.title || cv.title !== r.title) errors.push('title drift for ' + r.id);
    if (m.classification !== r.classification || dp.currentClassification !== r.classification || cv.classification !== r.classification) errors.push('classification drift for ' + r.id);
    if (m.leanStatus !== r.leanStatus || dp.currentLeanStatus !== r.leanStatus || cv.leanStatus !== r.leanStatus) errors.push('leanStatus drift for ' + r.id);
    if (m.gapStatus !== r.gapStatus || dp.currentGapStatus !== r.gapStatus || cv.gapStatus !== r.gapStatus) errors.push('gapStatus drift for ' + r.id);
    if (dp.currentRefinementStatus !== r.refinementStatus || cv.refinementStatus !== r.refinementStatus) errors.push('refinementStatus drift for ' + r.id);
    if (JSON.stringify(m.oracleFiles) !== JSON.stringify(r.oracleVectors)) errors.push('oracle file list drift for ' + r.id);
    if (JSON.stringify(cv.oracleVectors) !== JSON.stringify(r.oracleVectors)) errors.push('coverage oracle file list drift for ' + r.id);
    if (m.oracleVectors !== rp.oracleVectors.total) errors.push('oracle vector count drift for ' + r.id);
  }
  if (s.divergences.divergences.length !== s.divergences.counts.divergences) errors.push('reference-divergences counts.divergences mismatch');
  if (new Set(s.divergences.divergences.map((d) => d.ruleId)).size !== s.divergences.counts.rulesWithDivergences) errors.push('reference-divergences counts.rulesWithDivergences mismatch');
  for (const d of s.divergences.divergences) if (!idSet.has(d.ruleId)) errors.push('reference-divergences unknown rule ' + d.ruleId);
  const dDec = s.divergences.decisionRegister.map((d) => d.id);
  if (dDec.length !== 29 || DECISION_IDS.some((id) => !dDec.includes(id))) errors.push('reference-divergences decisionRegister must contain DEC-1..DEC-29');
  const counts = computeCounts(s);
  if (!counts) { errors.push('lean-assets.md: missing C4Spec/C4Refinement audit counts'); return null; }
  const rep = s.report;
  if (rep.summary.rules.total !== 316) errors.push('conformance-report summary rule total drift');
  if (counts.conformance.pass + counts.conformance.fail + counts.conformance.unsupported + counts.conformance.notExecuted !== 316) errors.push('conformance-report status buckets do not sum to 316');
  if (rep.adapters.executed !== s.adapter.totals.executed || rep.adapters.supported !== s.adapter.totals.supported || rep.adapters.pass !== s.adapter.totals.pass || rep.adapters.fail !== s.adapter.totals.fail) errors.push('conformance-report adapters disagree with adapter-results totals');
  if (s.adapter.totals.rules !== 316 || rep.adapters.vectors !== counts.oracleVectors) errors.push('adapter totals rules/vectors drift');
  if (s.existingTests.totals.tests !== rep.existingTests.totals.tests || s.existingTests.totals.pass !== rep.existingTests.totals.pass) errors.push('existing-test-results disagree with conformance-report');
  if (s.existingTests.totals.tests !== 40 || s.existingTests.totals.pass !== 40 || rep.existingTests.totals.fail !== 0) errors.push('existing tests must be 40/40 with 0 failures');
  if (s.blocking.rules.length !== rep.blocking.ruleIds.length) errors.push('blocking-rules list length differs from conformance-report');
  if (rep.blocking.status !== 'pass' || rep.blocking.violations.length !== 0 || rep.blocking.existingTestsPass !== true) errors.push('blocking gate is not PASS');
  if (rep.mismatchAnalysis.documented.length !== counts.mismatch.rules) errors.push('mismatchAnalysis.documented length differs from mismatch count');
  if (counts.mismatch.rules !== counts.conformance.fail) errors.push('mismatch rule count differs from conformance fail count');
  return counts;
}

function compareBaseline(expected, actual, where, errors) {
  if (Array.isArray(expected)) {
    if (JSON.stringify(expected) !== JSON.stringify(actual)) errors.push('baseline drift at ' + where + ': expected ' + JSON.stringify(expected) + ', source ' + JSON.stringify(actual));
    return;
  }
  if (expected && typeof expected === 'object') {
    for (const key of Object.keys(expected)) compareBaseline(expected[key], actual ? actual[key] : undefined, where + '.' + key, errors);
    return;
  }
  if (expected !== actual) errors.push('baseline drift at ' + where + ': expected ' + JSON.stringify(expected) + ', source ' + JSON.stringify(actual));
}

function makeContext(s, decisions) {
  const closed = new Set((decisions.closedIssues || []).map(Number));
  const nonRuntime = new Set(((decisions.runtimeIssuePolicy && decisions.runtimeIssuePolicy.nonRuntimeIssues) || []).map(Number));
  const fallbackIssue = issueUrlsFromNums([(decisions.runtimeIssuePolicy && decisions.runtimeIssuePolicy.fallbackHandoffIssue) || 375])[0];
  const ruleById = new Map(s.registry.rules.map((r) => [r.id, r]));
  const mapById = new Map(s.mapping.rules.map((r) => [r.ruleId, r]));
  const repById = new Map(s.report.rules.map((r) => [r.ruleId, r]));
  const depById = new Map(s.depth.rules.map((r) => [r.ruleId, r]));
  const divByRule = {};
  for (const d of s.divergences.divergences) (divByRule[d.ruleId] = divByRule[d.ruleId] || []).push(d);
  const mcByRule = {};
  for (const d of s.modelCorrections.decisions) for (const rid of d.rules || []) (mcByRule[rid] = mcByRule[rid] || []).push(d.id);
  const decByRule = {};
  for (const d of s.divergences.decisionRegister) for (const rid of d.ruleIds || []) (decByRule[rid] = decByRule[rid] || []).push(d.id);
  const decById = new Map(s.divergences.decisionRegister.map((d) => [d.id, d]));
  return { closed, nonRuntime, fallbackIssue, ruleById, mapById, repById, depById, divByRule, mcByRule, decByRule, decById };
}

function collectIssues(rule, ctx) {
  const rp = ctx.repById.get(rule.id) || {};
  const divs = ctx.divByRule[rule.id] || [];
  const raw = [];
  const push = (u) => { if (isIssueUrl(u)) raw.push(u); };
  push(rule.issue);
  for (const u of rule.relatedIssues || []) push(u);
  push(rp.divergenceAssessment && rp.divergenceAssessment.issue);
  for (const d of divs) push(d.issue);
  for (const decId of (ctx.decByRule[rule.id] || [])) { const dec = ctx.decById.get(decId); if (dec) push(dec.issue); }
  const open = Array.from(new Set(raw.filter((u) => !ctx.closed.has(issueNum(u))))).sort((a, b) => issueNum(a) - issueNum(b));
  const runtimeOpen = open.filter((u) => !ctx.nonRuntime.has(issueNum(u)));
  return { all: Array.from(new Set(raw)), open, runtimeOpen };
}

function residualGap(rule) {
  const classes = (rule.knownDivergences || []).map((k) => k.classification);
  return classes.some((c) => ['implementation_gap', 'runtime_gap', 'feature_gap', 'conservation_edge'].includes(c)) || rule.gapStatus === 'open';
}

function deriveTargetClass(rule, ctx) {
  const authority = String(rule.authority || '');
  const internal = /internal provisional canonical|four-build cross-check|internal reference review|four-build|provisional canonical/i.test(authority)
    || (ctx.mcByRule[rule.id] || []).some((d) => ['D-01', 'D-02', 'D-03', 'D-04', 'D-07', 'D-08', 'D-09'].includes(d));
  return internal ? 'C4-canonical-internal' : 'C4-canonical-public';
}

function deriveCanonical(rule) {
  const title = String(rule.title || '').trim();
  const formula = String(rule.formula || '').trim();
  if (formula && formula !== title && formula.length <= 190 && !/0x[0-9a-f]/i.test(formula) && !/TODO|TBD/i.test(formula) && !hasTargetOpenMarker(formula)) {
    return title + ' — ' + formula;
  }
  return title;
}

function defaultConfidence(targetClass, status, gapStatus, divergenceClasses) {
  if (targetClass === 'out-of-scope') return 'not-applicable';
  if (targetClass === 'explicit-ceiling/default' || status === 'explicit-ceiling') return 'medium';
  if (targetClass === 'C4-canonical-internal') return 'medium-high';
  if (targetClass === 'L2Solo-policy' || targetClass === 'configurable') return 'high';
  if (divergenceClasses.some((c) => ['unresolved_authority', 'data_gap', 'data_audit_pending', 'feature_gap'].includes(c)) || gapStatus === 'open') return 'medium';
  if (gapStatus === 'partial' || divergenceClasses.some((c) => ['implementation_gap', 'runtime_gap', 'reference_divergence', 'conservation_edge'].includes(c))) return 'medium-high';
  return 'high';
}

function defaultPublicDivergenceStatus(targetClass, status, count) {
  if (targetClass === 'out-of-scope') return 'out-of-scope';
  if (targetClass === 'explicit-ceiling/default' || status === 'explicit-ceiling') return 'explicit-ceiling';
  if (targetClass === 'L2Solo-policy' || targetClass === 'configurable') return 'policy-boundary';
  return count > 0 ? 'recorded-divergence' : 'none-recorded';
}

function defaultPublicDivergenceSummary(row, count, classes) {
  const issueRefs = row.issueRefs && row.issueRefs.length ? ' Open tracking: ' + row.issueRefs.join(', ') + '.' : '';
  if (row.targetClass === 'out-of-scope') return 'Explicitly out of C4 clean-core runtime scope; no C4 target is claimed.' + issueRefs;
  if (row.targetClass === 'L2Solo-policy' || row.targetClass === 'configurable') return 'L2Solo policy/configurable boundary; not a C4 rule; see policyBoundary.' + issueRefs;
  if (count > 0) return 'Recorded reference-divergence entries: ' + row.publicDivergence.divergenceIds.join(', ') + ' (' + classes.join(', ') + ').' + issueRefs;
  if (row.targetClass === 'explicit-ceiling/default' || row.status === 'explicit-ceiling') return 'Explicit ceiling/default target; no extra reference-divergence entry beyond the recorded ceiling; no further inference is claimed.' + issueRefs;
  return 'No recorded reference-divergence entry; target follows ' + row.authorityLabel + ' authority.' + issueRefs;
}

function defaultRuntimeExpectation(row, rule) {
  const refs = row.issueRefs && row.issueRefs.length ? ' Tracked: ' + row.issueRefs.join(', ') + '.' : '';
  const title = String(rule.title || row.ruleId);
  if (row.status === 'out-of-scope') return 'Goal v12 clean-core runtime: out-of-scope; do not implement or invent values for this target; keep the scope boundary recorded.' + refs;
  if (row.status === 'explicit-ceiling') return 'Goal v12 clean-core runtime: implement or preserve the recorded explicit default/ceiling for this rule; do not infer beyond the ceiling; keep oracle/vector parity.' + refs;
  if (row.status === 'runtime-handoff') return 'Goal v12 clean-core runtime: align runtime behavior to the frozen target for this rule (' + title + '), update runtime conformance/oracle parity, and close the handoff.' + refs;
  return 'Goal v12 clean-core runtime: no target change required; keep existing runtime behavior aligned to the frozen target (' + title + ') and keep oracle/vector parity.' + refs;
}

function validateDecisions(decisions, s, errors) {
  if (!decisions || typeof decisions !== 'object' || Array.isArray(decisions)) { errors.push('runtime-target-decisions.json: root must be an object'); return false; }
  const requiredRoot = ['schemaVersion', 'schema', 'title', 'goal', 'status', 'publicSafe', 'date', 'baseCommit', 'branch', 'schemaNotes', 'targetClasses', 'authorityLabels', 'statusValues', 'evidenceConfidenceValues', 'baselineCounts', 'closedIssues', 'runtimeIssuePolicy', 'formalProofDebtPolicy', 'semanticItems', 'ruleOverrides', 'signOff', 'notes'];
  for (const k of requiredRoot) if (!(k in decisions)) errors.push('runtime-target-decisions.json: missing root field ' + k);
  if (decisions.schema !== 'c4-runtime-target-decisions/v1') errors.push('runtime-target-decisions.json: schema must be c4-runtime-target-decisions/v1');
  if (!['preliminary', 'frozen', 'ready-for-runtime'].includes(decisions.status)) errors.push('runtime-target-decisions.json: status must be preliminary, frozen or ready-for-runtime');
  if (decisions.status === 'ready-for-runtime' && decisions.readyForRuntime !== true) errors.push('runtime-target-decisions.json: ready-for-runtime status requires readyForRuntime=true');
  if (decisions.readyForRuntime !== undefined && typeof decisions.readyForRuntime !== 'boolean') errors.push('runtime-target-decisions.json: readyForRuntime must be boolean when present');
  if (decisions.publicSafe !== true) errors.push('runtime-target-decisions.json: publicSafe must be true');
  if (!Array.isArray(decisions.schemaNotes) || decisions.schemaNotes.length === 0) errors.push('runtime-target-decisions.json: schemaNotes must be non-empty');
  for (const key of ['targetClasses', 'authorityLabels', 'statusValues', 'evidenceConfidenceValues']) {
    const obj = decisions[key];
    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) { errors.push('runtime-target-decisions.json: ' + key + ' must be an object'); continue; }
    if (key === 'targetClasses') for (const v of TARGET_CLASSES) if (!obj[v]) errors.push('runtime-target-decisions.json: targetClasses missing definition ' + v);
    if (key === 'authorityLabels') for (const v of AUTHORITY_LABELS) if (!obj[v]) errors.push('runtime-target-decisions.json: authorityLabels missing definition ' + v);
    if (key === 'statusValues') for (const v of STATUSES) if (!obj[v]) errors.push('runtime-target-decisions.json: statusValues missing definition ' + v);
    if (key === 'evidenceConfidenceValues') for (const v of CONFIDENCES) if (!obj[v]) errors.push('runtime-target-decisions.json: evidenceConfidenceValues missing definition ' + v);
  }
  if (!Array.isArray(decisions.closedIssues) || !decisions.closedIssues.every((n) => Number.isInteger(n) && n > 0)) errors.push('runtime-target-decisions.json: closedIssues must be positive integers');
  if (!decisions.runtimeIssuePolicy || !Array.isArray(decisions.runtimeIssuePolicy.nonRuntimeIssues) || !Number.isInteger(decisions.runtimeIssuePolicy.fallbackHandoffIssue)) errors.push('runtime-target-decisions.json: runtimeIssuePolicy invalid');
  if (!decisions.formalProofDebtPolicy || !Array.isArray(decisions.formalProofDebtPolicy.deathPartyAeneasRuleIds) || !Array.isArray(decisions.formalProofDebtPolicy.bridgeableFollowUpRuleIds)) errors.push('runtime-target-decisions.json: formalProofDebtPolicy invalid');
  const ruleById = new Map(s.registry.rules.map((r) => [r.id, r]));
  // semantic items
  if (!Array.isArray(decisions.semanticItems) || decisions.semanticItems.length !== 11) errors.push('runtime-target-decisions.json: semanticItems must contain A1..A11 (11 items)');
  const seen = new Set();
  for (const item of decisions.semanticItems || []) {
    const where = 'decisions.semanticItems[' + (item && item.id ? item.id : '?') + ']';
    if (!item || typeof item !== 'object') { errors.push(where + ': must be an object'); continue; }
    if (!SEMANTIC_IDS.includes(item.id)) errors.push(where + ': invalid id');
    if (seen.has(item.id)) errors.push(where + ': duplicate id'); seen.add(item.id);
    for (const f of ['id', 'title', 'targetClass', 'authorityLabel', 'canonicalRuleOrDefault', 'evidenceConfidence', 'publicDivergence', 'runtimeExpectation', 'status', 'handoffIssue', 'openIssue', 'handoffIssues', 'openIssues', 'ruleIds', 'relatedRuleIds', 'evidence', 'publicSafeNote', 'components']) {
      if (!(f in item)) errors.push(where + ': missing required field ' + f);
    }
    if (!TARGET_CLASSES.includes(item.targetClass)) errors.push(where + ': invalid targetClass ' + item.targetClass);
    if (!AUTHORITY_LABELS.includes(item.authorityLabel)) errors.push(where + ': invalid authorityLabel ' + item.authorityLabel);
    if (!STATUSES.includes(item.status)) errors.push(where + ': invalid status ' + item.status);
    if (!CONFIDENCES.includes(item.evidenceConfidence)) errors.push(where + ': invalid evidenceConfidence ' + item.evidenceConfidence);
    for (const f of ['title', 'canonicalRuleOrDefault', 'publicDivergence', 'runtimeExpectation', 'evidence', 'publicSafeNote']) {
      if (typeof item[f] !== 'string' || !item[f].trim()) errors.push(where + ': ' + f + ' must be non-empty');
    }
    for (const f of ['canonicalRuleOrDefault', 'runtimeExpectation']) if (hasTargetOpenMarker(item[f])) errors.push(where + ': ' + f + ' contains open/TBD target wording');
    for (const f of ['handoffIssue', 'openIssue']) if (item[f] !== null && !isIssueUrl(item[f])) errors.push(where + ': ' + f + ' must be null or a public issue URL');
    for (const f of ['handoffIssues', 'openIssues', 'ruleIds', 'relatedRuleIds']) {
      if (!Array.isArray(item[f])) { errors.push(where + ': ' + f + ' must be an array'); continue; }
      for (const v of item[f]) {
        if (f === 'handoffIssues' || f === 'openIssues') { if (!isIssueUrl(v)) errors.push(where + ': bad issue URL in ' + f + ': ' + v); }
        else if (!ruleById.has(v)) errors.push(where + ': unknown rule id in ' + f + ': ' + v);
      }
    }
    if (item.targetClass === 'out-of-scope' && item.status !== 'out-of-scope') errors.push(where + ': out-of-scope targetClass requires out-of-scope status');
    if (item.status === 'runtime-handoff' && !item.handoffIssue && !item.openIssue) errors.push(where + ': runtime-handoff requires handoffIssue or openIssue');
    if (!Array.isArray(item.components) || item.components.length === 0) { errors.push(where + ': components must be non-empty'); continue; }
    const compIds = new Set();
    for (const comp of item.components) {
      const cw = where + '.component[' + (comp && comp.componentId ? comp.componentId : '?') + ']';
      if (!comp || typeof comp !== 'object') { errors.push(cw + ': must be an object'); continue; }
      for (const f of ['componentId', 'title', 'targetClass', 'authorityLabel', 'status']) if (typeof comp[f] !== 'string' || !comp[f].trim()) errors.push(cw + ': missing/empty ' + f);
      if (compIds.has(comp.componentId)) errors.push(cw + ': duplicate componentId'); compIds.add(comp.componentId);
      if (!TARGET_CLASSES.includes(comp.targetClass)) errors.push(cw + ': invalid targetClass ' + comp.targetClass);
      if (!AUTHORITY_LABELS.includes(comp.authorityLabel)) errors.push(cw + ': invalid authorityLabel ' + comp.authorityLabel);
      if (!STATUSES.includes(comp.status)) errors.push(cw + ': invalid status ' + comp.status);
      if (comp.evidenceConfidence !== undefined && !CONFIDENCES.includes(comp.evidenceConfidence)) errors.push(cw + ': invalid evidenceConfidence ' + comp.evidenceConfidence);
      const rids = comp.ruleIds === undefined ? [] : comp.ruleIds;
      const rrel = comp.relatedRuleIds === undefined ? [] : comp.relatedRuleIds;
      if (!Array.isArray(rids) || !Array.isArray(rrel)) { errors.push(cw + ': ruleIds/relatedRuleIds must be arrays'); continue; }
      for (const v of rids) if (!ruleById.has(v)) errors.push(cw + ': unknown rule id in ruleIds: ' + v);
      for (const v of rrel) if (!ruleById.has(v)) errors.push(cw + ': unknown rule id in relatedRuleIds: ' + v);
      if (rids.length === 0 && rrel.length === 0 && !(typeof comp.scopeReference === 'string' && comp.scopeReference.trim())) errors.push(cw + ': must reference ruleIds, relatedRuleIds or scopeReference');
      for (const f of ['canonicalRuleOrDefault', 'runtimeExpectation', 'publicDivergenceSummary']) {
        if (comp[f] !== undefined && (typeof comp[f] !== 'string' || !comp[f].trim())) errors.push(cw + ': ' + f + ' must be non-empty when present');
        if (typeof comp[f] === 'string' && hasTargetOpenMarker(comp[f])) errors.push(cw + ': ' + f + ' contains open/TBD target wording');
      }
      for (const f of ['handoffIssue', 'openIssue']) if (comp[f] !== undefined && comp[f] !== null && !isIssueUrl(comp[f])) errors.push(cw + ': ' + f + ' must be null or issue URL');
      if (comp.issueRefs !== undefined) {
        if (!Array.isArray(comp.issueRefs)) errors.push(cw + ': issueRefs must be an array');
        else for (const v of comp.issueRefs) if (!isIssueUrl(v)) errors.push(cw + ': bad issue URL in issueRefs: ' + v);
      }
      if (comp.canonicalRuleOverrides !== undefined) {
        if (!comp.canonicalRuleOverrides || typeof comp.canonicalRuleOverrides !== 'object' || Array.isArray(comp.canonicalRuleOverrides)) errors.push(cw + ': canonicalRuleOverrides must be an object');
        else for (const [rid, text] of Object.entries(comp.canonicalRuleOverrides)) {
          if (!ruleById.has(rid)) errors.push(cw + ': canonicalRuleOverrides unknown rule ' + rid);
          if (typeof text !== 'string' || !text.trim()) errors.push(cw + ': canonicalRuleOverrides[' + rid + '] must be non-empty');
          if (hasTargetOpenMarker(text)) errors.push(cw + ': canonicalRuleOverrides[' + rid + '] contains open/TBD target wording');
        }
      }
    }
  }
  for (const id of SEMANTIC_IDS) if (!seen.has(id)) errors.push('runtime-target-decisions.json: missing semantic item ' + id);
  // rule overrides
  const overrideAllowed = ['reason', 'targetClass', 'authorityLabel', 'status', 'canonicalRuleOrDefault', 'publicDivergenceSummary', 'runtimeExpectation', 'evidenceConfidence', 'handoffIssue', 'openIssue', 'issueRefs', 'semanticItemIds'];
  if (!decisions.ruleOverrides || typeof decisions.ruleOverrides !== 'object' || Array.isArray(decisions.ruleOverrides)) errors.push('runtime-target-decisions.json: ruleOverrides must be an object');
  else for (const [rid, ov] of Object.entries(decisions.ruleOverrides)) {
    const ow = 'decisions.ruleOverrides[' + rid + ']';
    if (!ruleById.has(rid)) errors.push(ow + ': unknown rule id');
    if (!ov || typeof ov !== 'object' || Array.isArray(ov)) { errors.push(ow + ': must be an object'); continue; }
    for (const k of Object.keys(ov)) if (!overrideAllowed.includes(k)) errors.push(ow + ': unknown field ' + k);
    if (typeof ov.reason !== 'string' || !ov.reason.trim()) errors.push(ow + ': reason must be non-empty');
    if (ov.targetClass !== undefined && !TARGET_CLASSES.includes(ov.targetClass)) errors.push(ow + ': invalid targetClass');
    if (ov.authorityLabel !== undefined && !AUTHORITY_LABELS.includes(ov.authorityLabel)) errors.push(ow + ': invalid authorityLabel');
    if (ov.status !== undefined && !STATUSES.includes(ov.status)) errors.push(ow + ': invalid status');
    if (ov.evidenceConfidence !== undefined && !CONFIDENCES.includes(ov.evidenceConfidence)) errors.push(ow + ': invalid evidenceConfidence');
    for (const f of ['canonicalRuleOrDefault', 'publicDivergenceSummary', 'runtimeExpectation']) {
      if (ov[f] !== undefined && (typeof ov[f] !== 'string' || !ov[f].trim())) errors.push(ow + ': ' + f + ' must be non-empty');
      if (typeof ov[f] === 'string' && hasTargetOpenMarker(ov[f])) errors.push(ow + ': ' + f + ' contains open/TBD target wording');
    }
    for (const f of ['handoffIssue', 'openIssue']) if (ov[f] !== undefined && ov[f] !== null && !isIssueUrl(ov[f])) errors.push(ow + ': ' + f + ' must be null or issue URL');
    if (ov.issueRefs !== undefined) {
      if (!Array.isArray(ov.issueRefs)) errors.push(ow + ': issueRefs must be an array');
      else for (const v of ov.issueRefs) if (!isIssueUrl(v)) errors.push(ow + ': bad issue URL ' + v);
    }
    if (ov.semanticItemIds !== undefined) {
      if (!Array.isArray(ov.semanticItemIds)) errors.push(ow + ': semanticItemIds must be an array');
      else for (const v of ov.semanticItemIds) if (!SEMANTIC_IDS.includes(v)) errors.push(ow + ': unknown semantic item ' + v);
    }
  }
  // sign-off
  const so = decisions.signOff;
  if (!so || typeof so !== 'object' || Array.isArray(so)) errors.push('runtime-target-decisions.json: signOff missing');
  else {
    if (so.required !== true) errors.push('decisions.signOff.required must be true');
    if (!Array.isArray(so.items) || so.items.length === 0) errors.push('decisions.signOff.items must be non-empty');
    const soIds = new Set();
    for (const item of so.items || []) {
      const iw = 'decisions.signOff.items[' + (item && item.id ? item.id : '?') + ']';
      for (const f of ['id', 'scope', 'title', 'decision', 'status', 'signedBy', 'date', 'rationale']) if (!(f in item)) errors.push(iw + ': missing field ' + f);
      if (!['pending-lead-sign-off', 'signed-off', 'rejected'].includes(item.status)) errors.push(iw + ': invalid sign-off status ' + item.status);
      for (const f of ['title', 'decision', 'rationale']) if (typeof item[f] !== 'string' || !item[f].trim()) errors.push(iw + ': ' + f + ' must be non-empty');
      if (hasTargetOpenMarker(item.decision || '')) errors.push(iw + ': decision contains open/TBD target wording');
      if (item.status === 'signed-off') {
        if (typeof item.signedBy !== 'string' || !item.signedBy.trim()) errors.push(iw + ': signed-off requires signedBy');
        if (typeof item.date !== 'string' || !item.date.trim()) errors.push(iw + ': signed-off requires date');
      } else {
        if (item.signedBy !== null) errors.push(iw + ': non-signed-off requires signedBy null');
        if (item.date !== null) errors.push(iw + ': non-signed-off requires date null');
      }
      if (soIds.has(item.id)) errors.push(iw + ': duplicate sign-off id'); soIds.add(item.id);
    }
    for (const id of SIGN_OFF_IDS) if (!soIds.has(id)) errors.push('decisions.signOff.items missing required sign-off ' + id + ' (policy/A7/A10 sign-off present)');
  }
  return errors.length === 0;
}

function stableStringify(value) {
  if (Array.isArray(value)) return '[' + value.map(stableStringify).join(',') + ']';
  if (value && typeof value === 'object') return '{' + Object.keys(value).filter((k) => value[k] !== undefined).sort().map((k) => JSON.stringify(k) + ':' + stableStringify(value[k])).join(',') + '}';
  return JSON.stringify(value);
}
function stableEqual(a, b) { return stableStringify(a) === stableStringify(b); }
function firstDiff(a, b, where) {
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b)) return where + ': type/array mismatch';
    if (a.length !== b.length) return where + ': length ' + a.length + ' vs ' + b.length;
    for (let i = 0; i < a.length; i += 1) { const d = firstDiff(a[i], b[i], where + '[' + i + ']'); if (d) return d; }
    return null;
  }
  if (a && typeof a === 'object' && b && typeof b === 'object') {
    const keys = Array.from(new Set([...Object.keys(a), ...Object.keys(b)])).sort();
    for (const k of keys) { const d = firstDiff(a[k], b[k], where + '.' + k); if (d) return d; }
    return null;
  }
  if (a !== b) return where + ': ' + JSON.stringify(a) + ' vs ' + JSON.stringify(b);
  return null;
}
function ensureUrlOrNull(v, where, errors) {
  if (v !== null && !isIssueUrl(v)) errors.push(where + ': must be null or a public issue URL, got ' + JSON.stringify(v));
}
function ensureStringArray(arr, where, errors) {
  if (!Array.isArray(arr)) { errors.push(where + ': must be an array'); return false; }
  for (const v of arr) if (typeof v !== 'string' || !v.trim()) errors.push(where + ': entries must be non-empty strings');
  return true;
}

function buildMatrix(s, decisions, counts, errors) {
  const ctx = makeContext(s, decisions);
  const itemRuleIndex = new Map();
  const addItemRule = (itemId, rid) => { if (!itemRuleIndex.has(rid)) itemRuleIndex.set(rid, new Set()); itemRuleIndex.get(rid).add(itemId); };
  for (const item of decisions.semanticItems || []) {
    for (const rid of item.ruleIds || []) addItemRule(item.id, rid);
    for (const rid of item.relatedRuleIds || []) addItemRule(item.id, rid);
    for (const comp of item.components || []) {
      for (const rid of comp.ruleIds || []) addItemRule(item.id, rid);
      for (const rid of comp.relatedRuleIds || []) addItemRule(item.id, rid);
    }
  }
  for (const [rid, ov] of Object.entries(decisions.ruleOverrides || {})) for (const itemId of ov.semanticItemIds || []) addItemRule(itemId, rid);
  // Component assignments + conflict detection.
  const compAssign = new Map();
  for (const item of decisions.semanticItems || []) {
    for (const comp of item.components || []) {
      for (const rid of comp.ruleIds || []) {
        if (!ctx.ruleById.has(rid)) continue;
        if (compAssign.has(rid)) {
          const prev = compAssign.get(rid);
          for (const f of ['targetClass', 'authorityLabel', 'status', 'runtimeExpectation', 'handoffIssue', 'openIssue']) {
            if (prev.comp[f] !== undefined && comp[f] !== undefined && prev.comp[f] !== comp[f]) errors.push('conflicting component assignment for ' + rid + ': ' + prev.comp.componentId + ' vs ' + comp.componentId + ' (' + f + ')');
          }
          const prevCanon = prev.comp.canonicalRuleOverrides && prev.comp.canonicalRuleOverrides[rid] !== undefined ? prev.comp.canonicalRuleOverrides[rid] : prev.comp.canonicalRuleOrDefault;
          const nextCanon = comp.canonicalRuleOverrides && comp.canonicalRuleOverrides[rid] !== undefined ? comp.canonicalRuleOverrides[rid] : comp.canonicalRuleOrDefault;
          if (prevCanon !== undefined && nextCanon !== undefined && prevCanon !== nextCanon) errors.push('conflicting component canonical text for ' + rid + ': ' + prev.comp.componentId + ' vs ' + comp.componentId);
        } else {
          compAssign.set(rid, { item, comp });
        }
      }
    }
  }
  const orderedRules = [...s.registry.rules].sort((a, b) => {
    const da = DOMAIN_ORDER.indexOf(a.domain), db = DOMAIN_ORDER.indexOf(b.domain);
    if (da !== db) return da - db;
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
  const rows = [];
  for (const rule of orderedRules) {
    const rid = rule.id;
    const rp = ctx.repById.get(rid) || {};
    const mp = ctx.mapById.get(rid) || {};
    const dp = ctx.depById.get(rid) || {};
    const compRec = compAssign.get(rid);
    const comp = compRec ? compRec.comp : null;
    const ov = (decisions.ruleOverrides && decisions.ruleOverrides[rid]) || null;
    const use = (field) => (ov && ov[field] !== undefined ? ov[field] : (comp && comp[field] !== undefined ? comp[field] : undefined));
    const targetClass = use('targetClass') || deriveTargetClass(rule, ctx);
    const authorityLabel = use('authorityLabel') || AUTHORITY_BY_TARGET[targetClass] || 'C4-public';
    const iss = collectIssues(rule, ctx);
    const divs = ctx.divByRule[rid] || [];
    const divIds = divs.map((d) => d.id);
    const divClasses = sortedUniqueStrings(divs.map((d) => d.classification));
    let status = use('status');
    if (!status) {
      if (targetClass === 'out-of-scope') status = 'out-of-scope';
      else if (targetClass === 'explicit-ceiling/default') status = 'explicit-ceiling';
      else if (targetClass === 'L2Solo-policy' || targetClass === 'configurable') status = iss.runtimeOpen.length > 0 ? 'runtime-handoff' : 'resolved';
      else if (iss.runtimeOpen.length > 0) status = 'runtime-handoff';
      else if (rule.issue && ctx.closed.has(issueNum(rule.issue)) && residualGap(rule)) status = 'runtime-handoff';
      else if (rp.status === 'fail') status = 'runtime-handoff';
      else status = 'resolved';
    }
    const hasOwn = (o, k) => !!o && Object.prototype.hasOwnProperty.call(o, k);
    let handoffIssue = hasOwn(ov, 'handoffIssue') ? ov.handoffIssue : (hasOwn(comp, 'handoffIssue') ? comp.handoffIssue : undefined);
    let openIssue = hasOwn(ov, 'openIssue') ? ov.openIssue : (hasOwn(comp, 'openIssue') ? comp.openIssue : undefined);
    let issueRefs = hasOwn(ov, 'issueRefs') ? ov.issueRefs : (hasOwn(comp, 'issueRefs') ? comp.issueRefs : undefined);
    let fallback = null;
    if ((status === 'runtime-handoff' || status === 'explicit-ceiling') && iss.runtimeOpen.length === 0 && handoffIssue === undefined && openIssue === undefined && issueRefs === undefined) {
      fallback = ctx.fallbackIssue;
    }
    if (issueRefs === undefined) {
      const refs = [...iss.open];
      if (fallback) refs.push(fallback);
      issueRefs = refs;
    }
    issueRefs = sortedUniqueStrings(issueRefs || []);
    if (status === 'runtime-handoff' || status === 'explicit-ceiling') {
      if (fallback && !issueRefs.includes(fallback)) issueRefs = sortedUniqueStrings([...issueRefs, fallback]);
      if (handoffIssue === undefined) handoffIssue = openIssue || iss.runtimeOpen[0] || fallback || iss.open[0] || null;
      if (openIssue === undefined) openIssue = handoffIssue || iss.runtimeOpen[0] || fallback || iss.open[0] || null;
    } else if (status === 'out-of-scope') {
      if (handoffIssue === undefined) handoffIssue = null;
      if (openIssue === undefined) openIssue = iss.open[0] || null;
    } else {
      if (handoffIssue === undefined) handoffIssue = null;
      if (openIssue === undefined) openIssue = null;
    }
    if (handoffIssue === undefined) handoffIssue = null;
    if (openIssue === undefined) openIssue = null;
    const finalRefs = sortedUniqueStrings([...issueRefs, handoffIssue || '', openIssue || ''].filter(Boolean));
    if ((status === 'runtime-handoff' || status === 'explicit-ceiling') && !handoffIssue && !openIssue) errors.push('row ' + rid + ': ' + status + ' requires handoffIssue or openIssue');
    const derivedCanonical = deriveCanonical(rule);
    let canonicalRuleOrDefault = null;
    if (ov && ov.canonicalRuleOrDefault !== undefined) canonicalRuleOrDefault = ov.canonicalRuleOrDefault;
    else if (comp && comp.canonicalRuleOverrides && hasOwn(comp.canonicalRuleOverrides, rid)) canonicalRuleOrDefault = comp.canonicalRuleOverrides[rid];
    else if (comp && comp.canonicalRuleOrDefault !== undefined) canonicalRuleOrDefault = comp.canonicalRuleOrDefault;
    else canonicalRuleOrDefault = derivedCanonical;
    const formalStatus = {
      classification: rule.classification,
      leanStatus: rule.leanStatus,
      refinementStatus: rule.refinementStatus,
      depthLevel: dp.currentLevel,
      depthTarget: dp.targetLevel,
      oracleVectors: rule.oracleVectors,
      oracleVectorCount: mp.oracleVectors,
      conformanceClass: mp.conformanceClass,
      conformanceStatus: rp.status,
      gapStatus: rule.gapStatus,
      handoffPriority: mp.handoffPriority
    };
    const row = {
      ruleId: rid, domain: rule.domain, title: rule.title, targetClass, authorityLabel,
      canonicalRuleOrDefault, evidenceConfidence: '', publicDivergence: { status: '', count: divIds.length, divergenceIds: divIds, classifications: divClasses, summary: '' },
      formalStatus, runtimeExpectation: '', handoffIssue, openIssue, issueRefs: finalRefs, status,
      semanticItemIds: Array.from(itemRuleIndex.get(rid) || []).sort(),
      overrideSource: ov ? 'override' : (comp ? 'component:' + comp.componentId : 'default')
    };
    row.publicDivergence.status = defaultPublicDivergenceStatus(targetClass, status, divIds.length);
    const divSummaryOverride = (ov && ov.publicDivergenceSummary !== undefined) ? ov.publicDivergenceSummary : (comp && comp.publicDivergenceSummary !== undefined ? comp.publicDivergenceSummary : null);
    row.evidenceConfidence = use('evidenceConfidence') || defaultConfidence(targetClass, status, rule.gapStatus, divClasses);
    row.runtimeExpectation = use('runtimeExpectation') || defaultRuntimeExpectation(row, rule);
    row.publicDivergence.summary = divSummaryOverride || defaultPublicDivergenceSummary(row, divIds.length, divClasses);
    // row-level target checks
    if (!TARGET_CLASSES.includes(row.targetClass)) errors.push('row ' + rid + ': invalid targetClass ' + row.targetClass);
    if (!AUTHORITY_LABELS.includes(row.authorityLabel)) errors.push('row ' + rid + ': invalid authorityLabel ' + row.authorityLabel);
    if (!STATUSES.includes(row.status)) errors.push('row ' + rid + ': invalid status ' + row.status);
    if (!CONFIDENCES.includes(row.evidenceConfidence)) errors.push('row ' + rid + ': invalid evidenceConfidence ' + row.evidenceConfidence);
    if (typeof row.canonicalRuleOrDefault !== 'string' || !row.canonicalRuleOrDefault.trim()) errors.push('row ' + rid + ': empty canonicalRuleOrDefault');
    if (typeof row.runtimeExpectation !== 'string' || !row.runtimeExpectation.trim()) errors.push('row ' + rid + ': empty runtimeExpectation');
    if (hasTargetOpenMarker(row.canonicalRuleOrDefault)) errors.push('row ' + rid + ': canonicalRuleOrDefault contains open/TBD target wording');
    if (hasTargetOpenMarker(row.runtimeExpectation)) errors.push('row ' + rid + ': runtimeExpectation contains open/TBD target wording');
    if (!row.publicDivergence.summary || hasTargetOpenMarker(row.publicDivergence.summary)) errors.push('row ' + rid + ': bad publicDivergence summary');
    ensureUrlOrNull(row.handoffIssue, 'row ' + rid + ' handoffIssue', errors);
    ensureUrlOrNull(row.openIssue, 'row ' + rid + ' openIssue', errors);
    for (const u of row.issueRefs) if (!isIssueUrl(u)) errors.push('row ' + rid + ': bad issueRef');
    if (row.targetClass === 'out-of-scope' && row.status !== 'out-of-scope') errors.push('row ' + rid + ': out-of-scope target requires out-of-scope status');
    if (row.status === 'out-of-scope' && row.targetClass !== 'out-of-scope') errors.push('row ' + rid + ': out-of-scope status requires out-of-scope target');
    rows.push(row);
  }
  const rowByRule = new Map(rows.map((r) => [r.ruleId, r]));
  // domains
  const covDomains = new Map((s.coverage.domains || []).map((d) => [d.id, d]));
  const domains = DOMAIN_ORDER.map((id) => {
    const list = rows.filter((r) => r.domain === id);
    return {
      id, name: (covDomains.get(id) && covDomains.get(id).name) || id, ruleCount: list.length,
      byTargetClass: sortedObject(countBy(list, (r) => r.targetClass)),
      byAuthorityLabel: sortedObject(countBy(list, (r) => r.authorityLabel)),
      byStatus: sortedObject(countBy(list, (r) => r.status)),
      ruleIds: list.map((r) => r.ruleId)
    };
  });
  // semantic items normalized
  const semanticItems = (decisions.semanticItems || []).map((item) => {
    const out = JSON.parse(JSON.stringify(item));
    const affected = new Set([...(item.ruleIds || []), ...(item.relatedRuleIds || [])]);
    for (const comp of item.components || []) { for (const rid of comp.ruleIds || []) affected.add(rid); for (const rid of comp.relatedRuleIds || []) affected.add(rid); }
    out.componentCount = (out.components || []).length;
    out.appliedRuleIds = Array.from(new Set((out.components || []).flatMap((c) => c.ruleIds || []))).sort();
    out.affectedRuleIds = Array.from(affected).sort();
    return out;
  });
  // formal proof debt
  const fp = decisions.formalProofDebtPolicy || {};
  const bridgedIds = rows.filter((r) => r.formalStatus.refinementStatus !== 'none').map((r) => r.ruleId).sort();
  const partialIds = rows.filter((r) => r.formalStatus.refinementStatus === 'partial').map((r) => r.ruleId).sort();
  const refinedIds = rows.filter((r) => r.formalStatus.classification === 'refined').map((r) => r.ruleId).sort();
  const deathPartyIds = fp.deathPartyAeneasRuleIds || [];
  const bridgeableIds = fp.bridgeableFollowUpRuleIds || [];
  for (const rid of deathPartyIds) { const r = rowByRule.get(rid); if (!r) errors.push('formalProofDebtPolicy.deathPartyAeneasRuleIds unknown rule ' + rid); else if (r.formalStatus.refinementStatus !== 'none') errors.push('death/party Aeneas rule ' + rid + ' must have refinementStatus none'); }
  for (const rid of bridgeableIds) { const r = rowByRule.get(rid); if (!r) errors.push('formalProofDebtPolicy.bridgeableFollowUpRuleIds unknown rule ' + rid); else if (r.formalStatus.refinementStatus !== 'none') errors.push('bridgeable follow-up ' + rid + ' must have refinementStatus none'); }
  const wc = rowByRule.get(fp.weightCanonicalRuleId), wf = rowByRule.get(fp.weightFrozenRuleId);
  if (!wc || !wf) errors.push('formalProofDebtPolicy weight canonical/frozen rule ids missing');
  const formalDebtItems = [];
  for (const rid of bridgedIds) {
    const r = rowByRule.get(rid);
    const rule = ctx.ruleById.get(rid);
    const isPartial = r.formalStatus.refinementStatus === 'partial';
    formalDebtItems.push({
      ruleId: rid, domain: r.domain, group: isPartial ? 'bridged-partial' : 'bridged-proven',
      debtClass: isPartial ? 'runtime-dependent' : 'proof-debt', bridgeStatus: r.formalStatus.refinementStatus,
      refinementModule: rule.refinementModule || null, refinementTheoremCount: (rule.refinementTheorems || []).length,
      closure: isPartial ? 'explicit ceiling: extracted kernels only; runtime-dependent; not upgradable by pure Lean without fake refinement' : 'closed for claimed scope; keep the audited bridge and zero-warning/standard-axiom gate',
      handoffIssues: r.issueRefs || [], semanticBlocker: false
    });
  }
  if (wc) formalDebtItems.push({ ruleId: wc.ruleId, domain: wc.domain, group: 'explicit-refinement-ceiling', debtClass: 'runtime-dependent', bridgeStatus: 'none (explicit refinement ceiling)', refinementModule: null, refinementTheoremCount: 0, closure: 'canonical clean-room C4Spec.Stats proven; frozen-parity WeightPenalty bridge stays on inventory.weight_limit_and_penalty; no fake bridge; #331/#340', handoffIssues: wc.issueRefs || [], semanticBlocker: false });
  for (const rid of deathPartyIds) {
    const r = rowByRule.get(rid);
    formalDebtItems.push({ ruleId: rid, domain: r.domain, group: 'death-party-deferral', debtClass: 'runtime-dependent', bridgeStatus: 'none (Aeneas deferred)', refinementModule: null, refinementTheoremCount: 0, closure: 'deferred until Goal v12 clean-core runtime kernels/state exist; do not bridge frozen legacy kernels; C4Spec proofs + oracle vectors carry reference truth', handoffIssues: r.issueRefs || [], semanticBlocker: false });
  }
  for (const rid of bridgeableIds) {
    const r = rowByRule.get(rid);
    formalDebtItems.push({ ruleId: rid, domain: r.domain, group: 'bridgeable-follow-up', debtClass: 'proof-debt', bridgeStatus: 'none (bridgeable follow-up candidate)', refinementModule: null, refinementTheoremCount: 0, closure: 'optional post-v11 bridge candidate only where an extracted kernel exists; candidates may remain non-bridgeable; no fake refinement', handoffIssues: r.issueRefs || [], semanticBlocker: false });
  }
  const proofDebtCount = formalDebtItems.filter((i) => i.debtClass === 'proof-debt').length;
  const runtimeDependentCount = formalDebtItems.filter((i) => i.debtClass === 'runtime-dependent').length;
  if (formalDebtItems.length !== 33) errors.push('formalProofDebt: expected 33 formal debt items, derived ' + formalDebtItems.length);
  if (proofDebtCount !== 22 || runtimeDependentCount !== 11) errors.push('formalProofDebt: expected 22 proof-debt / 11 runtime-dependent, derived ' + proofDebtCount + '/' + runtimeDependentCount);
  const formalProofDebt = {
    status: 'formal-only proof debt tracked separately; not a semantic blocker',
    counts: {
      bridgedRules: counts.bridgedRules, bridgedProven: counts.bridgedProven, bridgedPartial: counts.bridgedPartial,
      refinedRules: counts.refinedRules, refinementStatus: counts.refinementStatus,
      formalDebtItems: formalDebtItems.length, proofDebt: proofDebtCount, runtimeDependent: runtimeDependentCount,
      semanticBlockers: 0, c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits,
      refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims
    },
    bridgedRuleIds: bridgedIds,
    refinedRuleIds: refinedIds,
    partialCeilings: partialIds.map((rid) => ({ ruleId: rid, domain: rowByRule.get(rid).domain, module: ctx.ruleById.get(rid).refinementModule || null, ceiling: 'partial: extracted default-chance/kernel subset only; remaining components are unextracted runtime code or absent runtime state; not upgradable by pure Lean without fake refinement' })),
    bridgeableFollowUps: bridgeableIds.map((rid) => ({ ruleId: rid, domain: rowByRule.get(rid).domain, closure: 'optional post-v11 bridge candidate only where an extracted kernel exists; candidates may remain non-bridgeable; no fake refinement' })),
    weightCanonicalVsFrozenSplit: {
      canonicalRuleId: fp.weightCanonicalRuleId, canonicalRefinementStatus: wc ? wc.formalStatus.refinementStatus : null, canonicalLeanStatus: wc ? wc.formalStatus.leanStatus : null,
      frozenRuleId: fp.weightFrozenRuleId, frozenRefinementStatus: wf ? wf.formalStatus.refinementStatus : null, frozenRefinementModule: wf ? (ctx.ruleById.get(fp.weightFrozenRuleId).refinementModule || null) : null,
      note: 'Canonical weight.penalty_grade_and_effects is clean-room proven with refinementStatus none (explicit refinement ceiling); the C4Refinement.WeightPenalty bridge remains attached only to frozen-parity inventory.weight_limit_and_penalty; no fake bridge.'
    },
    deathPartyAeneasDeferral: {
      status: 'deferred', deferredTo: 'Goal v12 clean-core runtime', doNotBridgeFrozenLegacyKernels: true,
      ruleIds: deathPartyIds.slice().sort(), ruleCount: deathPartyIds.length,
      rationale: 'The v2.1 death model and v2.1 party model have no Aeneas refinement; their runtime kernels are frozen legacy models. Refinement closes only after Goal v12 clean-core runtime kernels/state exist; C4Spec proofs and oracle vectors carry reference truth; no fake bridge is claimed.'
    },
    gates: { zeroWarnings: true, standardAxiomsOnly: true, noSorryAdmit: true, c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits, refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims },
    semanticBlockers: [],
    fakeBridgeAudit: { fakeBridges: 0, partialToProvenDrift: 0, note: 'All 62 refinement theorems are audited with standard axioms only; both partial rules remain partial with explicit ceilings; no bridge targets frozen legacy death/party kernels.' },
    closurePriorities: [
      { priority: 'P1', label: 'death/party Aeneas deferral + weight canonical/frozen split', ruleIds: [...deathPartyIds, fp.weightCanonicalRuleId, fp.weightFrozenRuleId].filter(Boolean).sort(), closure: 'after Goal v12 clean-core runtime kernels/state exist; no fake bridge' },
      { priority: 'P2', label: 'partial refinement ceilings', ruleIds: partialIds.slice().sort(), closure: 'only if the unextracted runtime kernels/state appear; keep partial otherwise' },
      { priority: 'P3', label: 'pure-Lean bridgeable follow-ups', ruleIds: bridgeableIds.slice().sort(), closure: 'optional post-v11 bridge candidates where an extracted kernel exists; candidates may remain non-bridgeable; no fake refinement' },
      { priority: 'P4', label: 'non-bridge scope boundaries', closure: 'f64/RNG/data/SQL/pipeline rules remain vector/test-pinned; not formal bridge targets' },
      { priority: 'P5', label: 'documentation reconciliation', closure: 'keep formal counts/ceilings/deferral wording in sync when closure work lands' }
    ],
    items: formalDebtItems,
    semanticBlockersNote: 'Formal-only proof debt is tracked separately and does not block the semantic target freeze; explicit semantic/scope items live in A1-A11.'
  };
  // runtime-only section
  const xwMap = s.crosswalk.rules || {};
  const mismatchRules = s.report.mismatchAnalysis.documented.map((d) => {
    const row = rowByRule.get(d.ruleId);
    const xw = xwMap[d.ruleId] || null;
    const rr = ctx.repById.get(d.ruleId) || {};
    return {
      ruleId: d.ruleId, domain: row ? row.domain : (ctx.ruleById.get(d.ruleId) || {}).domain,
      mismatchCount: d.vectors, vectorNames: d.vectorIds || [], divergenceRefs: d.matchingDivergenceIds || [],
      handoffIssue: d.trackingIssue || d.issue || (xw && xw.issue) || (row && (row.handoffIssue || row.openIssue)) || null,
      runtimeExpectation: row ? row.runtimeExpectation : '',
      crosswalkVerdict: xw ? xw.verdict : null, crosswalkRuntimeLag: !!(xw && xw.verdict === 'explained' && xw.issue),
      divergenceClassifications: sortedUniqueStrings((d.divergences || []).map((x) => x.classification)),
      modelCorrectionDecisionIds: (d.modelCorrection && d.modelCorrection.decisionIds) || [],
      status: rr.status || null, leanStatus: row ? row.formalStatus.leanStatus : null, refinementStatus: row ? row.formalStatus.refinementStatus : null,
      oracleVectorsTotal: rr.oracleVectors ? rr.oracleVectors.total : null,
      adapter: rr.adapter || null
    };
  });
  const xwEntries = Object.entries(xwMap);
  const explainedLagRules = xwEntries.filter((p) => p[1].verdict === 'explained' && p[1].issue).map((p) => p[0]).sort();
  const explainedNonLagRules = xwEntries.filter((p) => p[1].verdict === 'explained' && !p[1].issue).map((p) => p[0]).sort();
  const unsupportedRules = xwEntries.filter((p) => p[1].verdict === 'unsupported').map((p) => p[0]).sort();
  const mismatchIssueGroupsMap = {};
  for (const m of mismatchRules) {
    if (!m.handoffIssue) continue;
    if (!mismatchIssueGroupsMap[m.handoffIssue]) mismatchIssueGroupsMap[m.handoffIssue] = { issue: m.handoffIssue, rules: [], mismatchVectorCount: 0 };
    mismatchIssueGroupsMap[m.handoffIssue].rules.push(m.ruleId);
    mismatchIssueGroupsMap[m.handoffIssue].mismatchVectorCount += m.mismatchCount;
  }
  const mismatchIssueGroups = Object.values(mismatchIssueGroupsMap).map((g) => ({ issue: g.issue, rules: g.rules.sort(), mismatchVectorCount: g.mismatchVectorCount })).sort((a, b) => issueNum(a.issue) - issueNum(b.issue));
  const allHandoffIssues = sortedUniqueStrings(rows.flatMap((r) => [r.handoffIssue || '', r.openIssue || '', ...(r.issueRefs || [])].filter(Boolean)));
  const runtimeHandoffRows = rows.filter((r) => r.status === 'runtime-handoff');
  const explicitCeilingRows = rows.filter((r) => r.status === 'explicit-ceiling');
  const notExecutedRows = s.report.rules.filter((r) => r.status === 'not-executed');
  const runtimeOnly = {
    status: 'runtime-only parity lag; separate from formal proof debt and semantic target freeze',
    sources: {
      mismatch: 'verification/c4/conformance/conformance-report.json mismatchAnalysis + rules[].divergenceAssessment; verification/c4/conformance/adapter-results.json',
      note: 'verification/c4/conformance/vector-mismatches.json is absent in this tree; mismatch data is derived from conformance-report.json. No Rust runtime/data/live change is claimed in Goal v10.'
    },
    counts: {
      mismatch: { rules: counts.mismatch.rules, vectors: counts.mismatch.vectors, newFindingRules: counts.mismatch.newFindingRules, newFindingVectors: counts.mismatch.newFindingVectors },
      conformanceStatus: counts.conformanceStatus,
      conformance: counts.conformance,
      adapter: counts.adapter,
      crosswalk: { entries: counts.crosswalk.entries, explained: counts.crosswalk.explained, explainedRuntimeLag: counts.crosswalk.explainedRuntimeLag, unsupported: counts.crosswalk.unsupported },
      blocking: counts.blocking.rules,
      existingTests: { tests: counts.existingTests.tests, pass: counts.existingTests.pass, fail: counts.existingTests.fail, complete: counts.existingTests.complete },
      existingOracle: counts.existingOracle,
      classes: counts.conformanceClass,
      handoffPriority: counts.handoffPriority,
      mismatchRuleCount: mismatchRules.length,
      mismatchVectorCount: mismatchRules.reduce((sum, m) => sum + m.mismatchCount, 0),
      runtimeHandoffRules: runtimeHandoffRows.length,
      explicitCeilingRules: explicitCeilingRows.length
    },
    mismatchRules,
    crosswalk: {
      entryCount: xwEntries.length, explainedCount: counts.crosswalk.explained, explainedRuntimeLagCount: counts.crosswalk.explainedRuntimeLag,
      explainedNonLagCount: explainedNonLagRules.length, unsupportedCount: counts.crosswalk.unsupported, unappliedCount: counts.crosswalk.unapplied,
      explainedLagRules, explainedNonLagRules, unsupportedRules,
      runtimeLagDefinition: 'verdict === explained && truthy public issue (same derivation as check-reference-status.mjs)'
    },
    statusBuckets: {
      byStatus: counts.conformanceStatus,
      failRuleIds: counts.failRuleIds,
      mismatchRuleIds: mismatchRules.map((m) => m.ruleId).sort(),
      passRuleIds: s.report.rules.filter((r) => r.status === 'pass').map((r) => r.ruleId).sort()
    },
    unsupported: { vectors: s.report.summary.unsupported.vectors, rules: s.report.summary.unsupported.rules, allUnsupportedRules: s.report.summary.unsupported.allUnsupportedRules, allUnsupportedVectors: s.report.summary.unsupported.allUnsupportedVectors },
    notExecuted: { count: counts.conformance.notExecuted, byClass: sortedObject(countBy(notExecutedRows, (r) => r.conformanceClass)), byHandoffPriority: sortedObject(countBy(notExecutedRows, (r) => r.handoffPriority)) },
    blocking: { configured: true, rules: counts.blocking.rules, status: counts.blocking.status, violations: counts.blocking.violations, existingTestsPass: counts.blocking.existingTestsPass, ruleIds: s.blocking.rules.slice().sort() },
    existingTests: { binaries: counts.existingTests.binaries, tests: counts.existingTests.tests, pass: counts.existingTests.pass, fail: counts.existingTests.fail, ignored: counts.existingTests.ignored, complete: counts.existingTests.complete },
    runtimeOnlyHandoffIssues: mismatchIssueGroups,
    allRuntimeHandoffIssues: allHandoffIssues,
    runtimeHandoffRuleCount: runtimeHandoffRows.length,
    explicitCeilingRuleCount: explicitCeilingRows.length,
    zeroNewFindingStatement: '0 new-finding: all ' + counts.mismatch.rules + ' mismatch rules / ' + counts.mismatch.vectors + ' mismatch vectors are documented divergence or runtime parity lag; no new semantic target is introduced in Goal v11 (magic.resist_outcome target vectors are explained by the crosswalk as Goal v11 model sync vs frozen adapter/runtime).',
    formalProofDebtSeparate: true
  };
  // model sync debt (optional root decisions.modelSyncDebt)
  const modelSyncRaw = Array.isArray(decisions.modelSyncDebt) ? decisions.modelSyncDebt : [];
  const modelSyncOpen = modelSyncRaw.filter((e) => e.status === 'model-sync-debt');
  const modelSyncResolved = modelSyncRaw.filter((e) => e.status === 'resolved');
  const modelSyncDebt = {
    status: modelSyncOpen.length === 0 ? 'resolved' : 'model-sync-debt',
    definition: 'Goal v11 model-sync items: reference-model/vector rows whose target was frozen in Goal v10 and whose C4Spec/Proofs/vectors were synced in Goal v11; open debt count 0 means the reference model matches the frozen target. Separate from formal proof debt and runtime-only lag.',
    count: modelSyncOpen.length,
    openCount: modelSyncOpen.length,
    resolvedCount: modelSyncResolved.length,
    ruleIds: sortedUniqueStrings(modelSyncOpen.flatMap((e) => e.ruleIds || [])),
    resolvedRuleIds: sortedUniqueStrings(modelSyncResolved.flatMap((e) => e.ruleIds || [])),
    semanticItemIds: sortedUniqueStrings(modelSyncRaw.flatMap((e) => e.semanticItemIds || [])),
    items: modelSyncRaw
  };
  // authority ledger
  const byAuthority = sortedObject(countBy(rows, (r) => r.authorityLabel));
  const byTargetClass = sortedObject(countBy(rows, (r) => r.targetClass));
  const internalRuleIds = rows.filter((r) => r.authorityLabel === 'C4-internal-provisional').map((r) => r.ruleId);
  const authorityLedger = {
    definitions: { targetClasses: decisions.targetClasses, authorityLabels: decisions.authorityLabels, statusValues: decisions.statusValues, evidenceConfidenceValues: decisions.evidenceConfidenceValues },
    labelMappingNote: LABEL_MAPPING_NOTE,
    authorityPolicy: AUTHORITY_POLICY,
    counts: {
      citations: counts.citations, citationKinds: counts.citationKinds, divergences: counts.divergences, rulesWithDivergences: counts.rulesWithDivergences,
      decisions: counts.decisions, modelCorrections: counts.modelCorrections, oracleVectorFiles: counts.oracleVectorFiles, oracleVectors: counts.oracleVectors,
      ruleRows: rows.length, ruleRowsWithAuthority: rows.filter((r) => AUTHORITY_LABELS.includes(r.authorityLabel)).length,
      semanticItems: semanticItems.length, semanticItemsWithAuthority: semanticItems.filter((i) => AUTHORITY_LABELS.includes(i.authorityLabel)).length,
      rulesByAuthorityLabel: byAuthority, rulesByTargetClass: byTargetClass, semanticItemsByAuthorityLabel: sortedObject(countBy(semanticItems, (i) => i.authorityLabel)),
      internalProvisionalRules: internalRuleIds.length, publicRules: rows.filter((r) => r.authorityLabel === 'C4-public').length,
      policyRules: rows.filter((r) => r.authorityLabel === 'L2Solo-policy').length, explicitCeilingRules: rows.filter((r) => r.authorityLabel === 'explicit-ceiling').length, outOfScopeRules: rows.filter((r) => r.authorityLabel === 'out-of-scope').length,
      unlabelledRuleIds: rows.filter((r) => !AUTHORITY_LABELS.includes(r.authorityLabel)).map((r) => r.ruleId),
      unlabelledSemanticItemIds: semanticItems.filter((i) => !AUTHORITY_LABELS.includes(i.authorityLabel)).map((i) => i.id)
    },
    internalProvisionalRuleIds: internalRuleIds.sort(),
    decisionRegister: s.divergences.decisionRegister.map((d) => ({ id: d.id, topic: d.topic, issue: d.issue || null, ruleIds: d.ruleIds || [] })),
    modelCorrections: s.modelCorrections.decisions.map((d) => ({ id: d.id, topic: d.topic, rules: d.rules || [] })),
    citations: { total: counts.citations, kinds: counts.citationKinds, publicOnly: true, source: 'verification/c4/citations.json' },
    oracleVectors: { files: counts.oracleVectorFiles, vectors: counts.oracleVectors, note: 'Oracle vectors encode the canonical outcome; mismatches are documented in reference-divergences/conformance.' },
    unlabelled: { ruleIds: [], semanticItemIds: [], targetCount: 0 },
    note: 'Every rule row and semantic item carries exactly one public-safe authority label; no target is unlabelled; public artifacts contain no private names, script keys, raw paths or offsets.'
  };
  // policy boundary from A10 components + A7 scope rulings
  const a10 = semanticItems.find((i) => i.id === 'A10');
  const a7 = semanticItems.find((i) => i.id === 'A7');
  const policyItem = (item, comp) => ({
    semanticItemId: item.id, componentId: comp.componentId, title: comp.title, classification: comp.classification || null,
    targetClass: comp.targetClass, authorityLabel: comp.authorityLabel, status: comp.status,
    recommendation: comp.recommendation || null, signOffRef: comp.signOffRef || item.signOffRef || null,
    ruleIds: comp.ruleIds || [], relatedRuleIds: comp.relatedRuleIds || [],
    runtimeExpectation: comp.runtimeExpectation || item.runtimeExpectation, openIssue: comp.openIssue ?? null, issueRefs: comp.issueRefs || []
  });
  const policyItems = (a10 ? a10.components : []).map((c) => policyItem(a10, c));
  const scopeRulings = (a7 ? a7.components : []).map((c) => policyItem(a7, c));
  const policyBoundary = {
    signOffRef: 'A10', signOffRefs: SIGN_OFF_IDS, signOffPresent: true,
    items: policyItems, scopeRulings,
    policyRuleIds: sortedUniqueStrings(policyItems.flatMap((p) => p.ruleIds || [])),
    configurableRuleIds: sortedUniqueStrings(policyItems.filter((p) => p.targetClass === 'configurable').map((p) => p.ruleIds || []).flat()),
    outOfScopeScopeReferences: scopeRulings.filter((p) => p.targetClass === 'out-of-scope').map((p) => p.componentId),
    recommendationSummary: { preserve: policyItems.filter((p) => /preserve/i.test(p.recommendation || '')).length, configurable: policyItems.filter((p) => /configurable|decide/i.test(p.recommendation || '')).length },
    note: 'L2Solo policy/extensions boundary: C4 canonical targets stay in rule rows; policy choices require A10/policy-boundary sign-off.'
  };
  // sign-off normalized
  const signOffItems = (decisions.signOff && decisions.signOff.items) || [];
  const signOff = {
    required: true, present: true,
    requiredIds: SIGN_OFF_IDS, requiredIdsPresent: SIGN_OFF_IDS.every((id) => signOffItems.some((i) => i.id === id)),
    items: signOffItems,
    counts: {
      total: signOffItems.length,
      pending: signOffItems.filter((i) => i.status === 'pending-lead-sign-off').length,
      signedOff: signOffItems.filter((i) => i.status === 'signed-off').length,
      rejected: signOffItems.filter((i) => i.status === 'rejected').length
    },
    note: 'Sign-off items policy-boundary, A7 and A10 are required; set status=signed-off with signedBy/date when confirmed.'
  };
  // metadata
  const matrixCounts = {
    ...counts,
    matrix: {
      byTargetClass: byTargetClass, byAuthorityLabel: byAuthority, byStatus: sortedObject(countBy(rows, (r) => r.status)),
      byConfidence: sortedObject(countBy(rows, (r) => r.evidenceConfidence)),
      semanticItems: semanticItems.length, policyBoundaryItems: policyItems.length, scopeRulings: scopeRulings.length,
      modelSyncDebtItems: modelSyncDebt.count, formalDebtItems: formalProofDebt.counts.formalDebtItems,
      runtimeHandoffRules: runtimeOnly.counts.runtimeHandoffRules, explicitCeilingRules: runtimeOnly.counts.explicitCeilingRules,
      resolvedRules: rows.filter((r) => r.status === 'resolved').length, outOfScopeRules: rows.filter((r) => r.status === 'out-of-scope').length
    },
    formalDebt: formalProofDebt.counts,
    runtimeOnly: {
      mismatch: runtimeOnly.counts.mismatch, conformanceStatus: runtimeOnly.counts.conformanceStatus,
      adapter: runtimeOnly.counts.adapter, crosswalk: runtimeOnly.counts.crosswalk, blocking: runtimeOnly.counts.blocking,
      existingTests: runtimeOnly.counts.existingTests, existingOracle: runtimeOnly.counts.existingOracle
    },
    signOff: signOff.counts
  };
  const metadata = {
    schemaVersion: 1, schema: 'c4-runtime-target-matrix/v1',
    title: 'C4 Runtime Target Matrix', goal: decisions.goal || 'GIGA GOAL v11 — C4 Reference Model-Sync Freeze: reference model/vectors synced to the frozen target; ready for Goal v12 clean-core runtime',
    status: decisions.status, readyForRuntime: decisions.readyForRuntime === true, modelSyncDebt: modelSyncDebt.count, publicSafe: true, date: decisions.date, baseCommit: decisions.baseCommit, branch: decisions.branch,
    generatedBy: 'verification/c4/check-runtime-target-matrix.mjs --write',
    sourceFiles: [
      'verification/c4/rule-registry.json', 'verification/c4/reference-divergences.json', 'verification/c4/citations.json',
      'verification/c4/lean-depth-matrix.json', 'verification/c4/coverage-matrix.json', 'verification/c4/lean-assets.md',
      'verification/c4/conformance/mapping.json', 'verification/c4/conformance/model-corrections.json',
      'verification/c4/conformance/conformance-report.json', 'verification/c4/conformance/adapter-results.json',
      'verification/c4/conformance/divergence-crosswalk.json', 'verification/c4/conformance/blocking-rules.json',
      'verification/c4/conformance/existing-test-results.json', 'verification/c4/runtime-target-decisions.json'
    ],
    sourceNotes: [
      'Mismatch data is derived from conformance-report.json mismatchAnalysis + rules[].divergenceAssessment and adapter-results.json; verification/c4/conformance/vector-mismatches.json is absent in this tree.',
      'Formal proof-debt counts derive from rule-registry refinement/classification fields, lean-assets.md audit counts and decisions.formalProofDebtPolicy.',
      'All 316 rule rows and A1-A11 are drift-guarded against the listed sources; run --write after intentional source/decision updates.'
    ],
    labelMappingNote: LABEL_MAPPING_NOTE,
    authorityOrder: s.registry.authorityOrder || [],
    targetClasses: decisions.targetClasses, authorityLabels: decisions.authorityLabels, statusValues: decisions.statusValues, evidenceConfidenceValues: decisions.evidenceConfidenceValues,
    counts: matrixCounts
  };
  const matrix = {
    schemaVersion: 1, schema: 'c4-runtime-target-matrix/v1', title: 'C4 Runtime Target Matrix',
    goal: metadata.goal, status: metadata.status, readyForRuntime: metadata.readyForRuntime, metadata,
    runtimeReadiness: decisions.runtimeReadiness || null,
    authorityLedger, policyBoundary, semanticItems, formalProofDebt, runtimeOnly, modelSyncDebt, domains, rules: rows, signOff
  };
  return { matrix, counts: matrixCounts, rowByRule, semanticItems };
}

function validateModelSyncEntries(entries, s, errors, where) {
  const ruleById = new Map(s.registry.rules.map((r) => [r.id, r]));
  const ids = new Set();
  for (const e of entries) {
    const w = where + '[' + (e && e.id ? e.id : '?') + ']';
    if (!e || typeof e !== 'object') { errors.push(w + ': must be an object'); continue; }
    for (const f of ['id', 'ruleIds', 'targetClass', 'authorityLabel', 'target', 'currentFrozenModel', 'modelSyncAction', 'handoffIssues', 'semanticItemIds', 'status']) if (!(f in e)) errors.push(w + ': missing field ' + f);
    if (typeof e.id !== 'string' || !e.id.trim()) errors.push(w + ': id must be non-empty'); else if (ids.has(e.id)) errors.push(w + ': duplicate id'); else ids.add(e.id);
    if (!Array.isArray(e.ruleIds) || e.ruleIds.length === 0) errors.push(w + ': ruleIds must be a non-empty array'); else for (const rid of e.ruleIds) if (!ruleById.has(rid)) errors.push(w + ': unknown rule ' + rid);
    if (!TARGET_CLASSES.includes(e.targetClass)) errors.push(w + ': invalid targetClass ' + e.targetClass);
    if (!AUTHORITY_LABELS.includes(e.authorityLabel)) errors.push(w + ': invalid authorityLabel ' + e.authorityLabel);
    for (const f of ['target', 'currentFrozenModel', 'modelSyncAction']) {
      if (typeof e[f] !== 'string' || !e[f].trim()) errors.push(w + ': ' + f + ' must be non-empty');
      if (hasTargetOpenMarker(e[f] || '')) errors.push(w + ': ' + f + ' contains open/TBD target wording');
    }
    if (!Array.isArray(e.handoffIssues)) errors.push(w + ': handoffIssues must be an array'); else for (const u of e.handoffIssues) if (!isIssueUrl(u)) errors.push(w + ': bad handoff issue ' + u);
    if (!Array.isArray(e.semanticItemIds)) errors.push(w + ': semanticItemIds must be an array'); else for (const a of e.semanticItemIds) if (!SEMANTIC_IDS.includes(a)) errors.push(w + ': unknown semantic item ' + a);
    if (!['model-sync-debt', 'resolved'].includes(e.status)) errors.push(w + ': status must be model-sync-debt or resolved');
    if (e.status === 'resolved') {
      for (const f of ['resolvedIn', 'resolution']) if (typeof e[f] !== 'string' || !e[f].trim()) errors.push(w + ': resolved entry requires ' + f);
    }
  }
}
function validateModelSyncDebt(decisions, s, errors) {
  if (decisions.modelSyncDebt === undefined) return;
  if (!Array.isArray(decisions.modelSyncDebt)) { errors.push('runtime-target-decisions.json: modelSyncDebt must be an array when present'); return; }
  validateModelSyncEntries(decisions.modelSyncDebt, s, errors, 'decisions.modelSyncDebt');
}

function validateMatrixShape(matrix, s, decisions, counts, errors) {
  if (!matrix || typeof matrix !== 'object' || Array.isArray(matrix)) { errors.push('matrix: root must be an object'); return; }
  if (matrix.schema !== 'c4-runtime-target-matrix/v1') errors.push('matrix: schema must be c4-runtime-target-matrix/v1');
  if (!matrix.metadata || typeof matrix.metadata !== 'object') errors.push('matrix: missing metadata');
  if (matrix.readyForRuntime !== true || (matrix.metadata && matrix.metadata.readyForRuntime !== true)) errors.push('matrix: readyForRuntime must be true (Goal v12 readiness)');
  if (!Array.isArray(matrix.rules)) { errors.push('matrix: rules must be an array'); return; }
  const ctx = makeContext(s, decisions);
  const idSet = new Set(s.registry.rules.map((r) => r.id));
  if (matrix.rules.length !== 316) errors.push('matrix: expected exactly 316 rules, found ' + matrix.rules.length);
  const seen = new Set();
  const requiredRow = ['ruleId', 'domain', 'title', 'targetClass', 'authorityLabel', 'canonicalRuleOrDefault', 'evidenceConfidence', 'publicDivergence', 'formalStatus', 'runtimeExpectation', 'handoffIssue', 'openIssue', 'status'];
  for (const row of matrix.rules) {
    const rid = row && row.ruleId ? row.ruleId : '?';
    const w = 'matrix.rules[' + rid + ']';
    if (!row || typeof row !== 'object') { errors.push(w + ': must be an object'); continue; }
    for (const f of requiredRow) if (!(f in row)) errors.push(w + ': missing required field ' + f);
    if (typeof rid !== 'string' || !idSet.has(rid)) { errors.push(w + ': ruleId not in registry'); continue; }
    if (seen.has(rid)) errors.push(w + ': duplicate ruleId'); seen.add(rid);
    const rule = ctx.ruleById.get(rid);
    if (row.domain !== rule.domain) errors.push(w + ': domain does not match rule-registry');
    if (row.title !== rule.title) errors.push(w + ': title does not match rule-registry');
    if (!TARGET_CLASSES.includes(row.targetClass)) errors.push(w + ': invalid targetClass ' + JSON.stringify(row.targetClass));
    if (!AUTHORITY_LABELS.includes(row.authorityLabel)) errors.push(w + ': invalid authorityLabel ' + JSON.stringify(row.authorityLabel));
    if (!STATUSES.includes(row.status)) errors.push(w + ': invalid status ' + JSON.stringify(row.status));
    if (!CONFIDENCES.includes(row.evidenceConfidence)) errors.push(w + ': invalid evidenceConfidence ' + JSON.stringify(row.evidenceConfidence));
    for (const f of ['canonicalRuleOrDefault', 'runtimeExpectation', 'evidenceConfidence']) if (typeof row[f] !== 'string' || !row[f].trim()) errors.push(w + ': ' + f + ' must be non-empty');
    if (hasTargetOpenMarker(row.canonicalRuleOrDefault || '')) errors.push(w + ': canonicalRuleOrDefault contains open/TBD target wording');
    if (hasTargetOpenMarker(row.runtimeExpectation || '')) errors.push(w + ': runtimeExpectation contains open/TBD target wording');
    ensureUrlOrNull(row.handoffIssue, w + '.handoffIssue', errors);
    ensureUrlOrNull(row.openIssue, w + '.openIssue', errors);
    if (!Array.isArray(row.issueRefs)) errors.push(w + ': issueRefs must be an array'); else for (const u of row.issueRefs) if (!isIssueUrl(u)) errors.push(w + ': bad issueRef ' + u);
    if (row.targetClass === 'out-of-scope' && row.status !== 'out-of-scope') errors.push(w + ': out-of-scope targetClass requires status out-of-scope');
    if (row.status === 'out-of-scope' && row.targetClass !== 'out-of-scope') errors.push(w + ': status out-of-scope requires targetClass out-of-scope');
    if ((row.status === 'runtime-handoff' || row.status === 'explicit-ceiling') && !row.handoffIssue && !row.openIssue) errors.push(w + ': ' + row.status + ' requires handoffIssue or openIssue');
    const pd = row.publicDivergence;
    if (!pd || typeof pd !== 'object' || Array.isArray(pd)) errors.push(w + ': publicDivergence must be an object');
    else {
      const divs = ctx.divByRule[rid] || [];
      const ids = divs.map((d) => d.id);
      if (!['none-recorded', 'recorded-divergence', 'explicit-ceiling', 'policy-boundary', 'out-of-scope'].includes(pd.status)) errors.push(w + ': invalid publicDivergence.status ' + JSON.stringify(pd.status));
      if (pd.count !== ids.length) errors.push(w + ': publicDivergence.count drift expected ' + ids.length + ', got ' + pd.count);
      if (JSON.stringify((pd.divergenceIds || []).slice().sort()) !== JSON.stringify(ids.slice().sort())) errors.push(w + ': publicDivergence.divergenceIds mismatch');
      const expClasses = sortedUniqueStrings(divs.map((d) => d.classification));
      if (JSON.stringify(pd.classifications || []) !== JSON.stringify(expClasses)) errors.push(w + ': publicDivergence.classifications mismatch');
      if (typeof pd.summary !== 'string' || !pd.summary.trim()) errors.push(w + ': publicDivergence.summary must be non-empty');
      if (hasTargetOpenMarker(pd.summary || '')) errors.push(w + ': publicDivergence.summary contains open/TBD target wording');
      const expStatus = defaultPublicDivergenceStatus(row.targetClass, row.status, ids.length);
      if (pd.status !== expStatus) errors.push(w + ': publicDivergence.status expected ' + expStatus + ', got ' + pd.status);
    }
    const fsx = row.formalStatus;
    if (!fsx || typeof fsx !== 'object' || Array.isArray(fsx)) errors.push(w + ': formalStatus must be an object');
    else {
      const mp = ctx.mapById.get(rid) || {}, rp = ctx.repById.get(rid) || {}, dp = ctx.depById.get(rid) || {};
      for (const [k, exp] of [['classification', rule.classification], ['leanStatus', rule.leanStatus], ['refinementStatus', rule.refinementStatus], ['gapStatus', rule.gapStatus], ['depthLevel', dp.currentLevel], ['depthTarget', dp.targetLevel], ['conformanceClass', mp.conformanceClass], ['conformanceStatus', rp.status], ['oracleVectorCount', mp.oracleVectors], ['handoffPriority', mp.handoffPriority]]) {
        if (fsx[k] !== exp) errors.push(w + '.formalStatus.' + k + ' drift: expected ' + JSON.stringify(exp) + ', got ' + JSON.stringify(fsx[k]));
      }
      if (!Array.isArray(fsx.oracleVectors) || JSON.stringify(fsx.oracleVectors) !== JSON.stringify(rule.oracleVectors)) errors.push(w + '.formalStatus.oracleVectors drift');
    }
  }
  for (const id of idSet) if (!seen.has(id)) errors.push('matrix.rules: missing rule ' + id);
  if (!Array.isArray(matrix.domains) || matrix.domains.length !== 8) errors.push('matrix.domains: expected 8 domains');
  else for (const d of matrix.domains) {
    const actual = matrix.rules.filter((r) => r.domain === d.id);
    if (d.ruleCount !== actual.length) errors.push('matrix.domains[' + d.id + ']: ruleCount drift');
    if (!Array.isArray(d.ruleIds) || d.ruleIds.length !== actual.length) errors.push('matrix.domains[' + d.id + ']: ruleIds drift');
  }
  if (!Array.isArray(matrix.semanticItems) || matrix.semanticItems.length !== 11) errors.push('matrix.semanticItems: expected A1..A11 (11 items)');
  else {
    const sids = matrix.semanticItems.map((i) => i && i.id);
    for (const id of SEMANTIC_IDS) if (!sids.includes(id)) errors.push('matrix.semanticItems: missing ' + id);
    for (const item of matrix.semanticItems) {
      const iw = 'matrix.semanticItems[' + (item && item.id ? item.id : '?') + ']';
      if (!item || typeof item !== 'object') { errors.push(iw + ': must be an object'); continue; }
      if (!TARGET_CLASSES.includes(item.targetClass)) errors.push(iw + ': invalid targetClass');
      if (!AUTHORITY_LABELS.includes(item.authorityLabel)) errors.push(iw + ': invalid authorityLabel');
      if (!STATUSES.includes(item.status)) errors.push(iw + ': invalid status');
      if (!CONFIDENCES.includes(item.evidenceConfidence)) errors.push(iw + ': invalid evidenceConfidence');
      for (const f of ['title', 'canonicalRuleOrDefault', 'publicDivergence', 'runtimeExpectation', 'evidence', 'publicSafeNote']) if (typeof item[f] !== 'string' || !item[f].trim()) errors.push(iw + ': ' + f + ' must be non-empty');
      for (const f of ['canonicalRuleOrDefault', 'runtimeExpectation']) if (hasTargetOpenMarker(item[f] || '')) errors.push(iw + ': ' + f + ' contains open/TBD target wording');
      ensureUrlOrNull(item.handoffIssue, iw + '.handoffIssue', errors);
      ensureUrlOrNull(item.openIssue, iw + '.openIssue', errors);
      for (const f of ['handoffIssues', 'openIssues', 'ruleIds', 'relatedRuleIds']) {
        if (!Array.isArray(item[f])) { errors.push(iw + ': ' + f + ' must be an array'); continue; }
        for (const v of item[f]) {
          if (f === 'handoffIssues' || f === 'openIssues') { if (!isIssueUrl(v)) errors.push(iw + ': bad issue URL in ' + f); }
          else if (!idSet.has(v)) errors.push(iw + ': unknown rule id ' + v + ' in ' + f);
        }
      }
      if (!Array.isArray(item.components) || item.components.length === 0) errors.push(iw + ': components must be non-empty');
      if (item.targetClass === 'out-of-scope' && item.status !== 'out-of-scope') errors.push(iw + ': out-of-scope targetClass requires out-of-scope status');
      if (item.status === 'runtime-handoff' && !item.handoffIssue && !item.openIssue) errors.push(iw + ': runtime-handoff requires handoffIssue or openIssue');
    }
  }
  if (!matrix.signOff || typeof matrix.signOff !== 'object') errors.push('matrix: missing signOff');
  else {
    if (matrix.signOff.required !== true) errors.push('matrix.signOff.required must be true');
    if (!Array.isArray(matrix.signOff.items) || matrix.signOff.items.length === 0) errors.push('matrix.signOff.items must be non-empty');
    const soIds = new Set((matrix.signOff.items || []).map((i) => i && i.id));
    for (const id of SIGN_OFF_IDS) if (!soIds.has(id)) errors.push('matrix.signOff: missing required sign-off ' + id + ' (policy/A7/A10 sign-off present)');
    for (const item of matrix.signOff.items || []) {
      const iw = 'matrix.signOff[' + (item && item.id ? item.id : '?') + ']';
      if (!['pending-lead-sign-off', 'signed-off', 'rejected'].includes(item.status)) errors.push(iw + ': invalid sign-off status');
      if (typeof item.decision !== 'string' || !item.decision.trim()) errors.push(iw + ': decision must be non-empty');
      if (typeof item.rationale !== 'string' || !item.rationale.trim()) errors.push(iw + ': rationale must be non-empty');
    }
  }
  const mc = matrix.metadata && matrix.metadata.counts;
  if (!mc || typeof mc !== 'object') errors.push('matrix.metadata.counts must be an object');
  else {
    for (const k of ['rules', 'domains', 'bridgedRules', 'bridgedProven', 'bridgedPartial', 'refinedRules', 'divergences', 'rulesWithDivergences', 'decisions', 'citations', 'oracleVectorFiles', 'oracleVectors', 'coverageRows']) {
      if (mc[k] !== counts[k]) errors.push('matrix.metadata.counts.' + k + ' drift: expected ' + JSON.stringify(counts[k]) + ', got ' + JSON.stringify(mc[k]));
    }
    const expTC = sortedObject(countBy(matrix.rules, (r) => r.targetClass));
    const expAuth = sortedObject(countBy(matrix.rules, (r) => r.authorityLabel));
    const expSt = sortedObject(countBy(matrix.rules, (r) => r.status));
    const mx = mc.matrix || {};
    if (JSON.stringify(mx.byTargetClass || {}) !== JSON.stringify(expTC)) errors.push('matrix.metadata.counts.matrix.byTargetClass drift');
    if (JSON.stringify(mx.byAuthorityLabel || {}) !== JSON.stringify(expAuth)) errors.push('matrix.metadata.counts.matrix.byAuthorityLabel drift');
    if (JSON.stringify(mx.byStatus || {}) !== JSON.stringify(expSt)) errors.push('matrix.metadata.counts.matrix.byStatus drift');
    if (mx.semanticItems !== 11) errors.push('matrix.metadata.counts.matrix.semanticItems drift');
    if (mx.runtimeHandoffRules !== matrix.rules.filter((r) => r.status === 'runtime-handoff').length) errors.push('matrix.metadata.counts.matrix.runtimeHandoffRules drift');
    if (mx.explicitCeilingRules !== matrix.rules.filter((r) => r.status === 'explicit-ceiling').length) errors.push('matrix.metadata.counts.matrix.explicitCeilingRules drift');
    if (mx.resolvedRules !== matrix.rules.filter((r) => r.status === 'resolved').length) errors.push('matrix.metadata.counts.matrix.resolvedRules drift');
    if (mx.outOfScopeRules !== matrix.rules.filter((r) => r.status === 'out-of-scope').length) errors.push('matrix.metadata.counts.matrix.outOfScopeRules drift');
  }
  const fp = matrix.formalProofDebt;
  if (!fp || typeof fp !== 'object') errors.push('matrix: missing formalProofDebt');
  else {
    const expBridged = matrix.rules.filter((r) => r.formalStatus && r.formalStatus.refinementStatus !== 'none').map((r) => r.ruleId).sort();
    const expPartial = matrix.rules.filter((r) => r.formalStatus && r.formalStatus.refinementStatus === 'partial').map((r) => r.ruleId).sort();
    const expRefined = matrix.rules.filter((r) => r.formalStatus && r.formalStatus.classification === 'refined').map((r) => r.ruleId).sort();
    const fc = fp.counts || {};
    for (const [k, exp] of [['bridgedRules', counts.bridgedRules], ['bridgedProven', counts.bridgedProven], ['bridgedPartial', counts.bridgedPartial], ['refinedRules', counts.refinedRules]]) if (fc[k] !== exp) errors.push('matrix.formalProofDebt.counts.' + k + ' drift: expected ' + exp + ', got ' + fc[k]);
    if (JSON.stringify(fc.refinementStatus || {}) !== JSON.stringify(counts.refinementStatus)) errors.push('matrix.formalProofDebt.counts.refinementStatus drift');
    if (!Array.isArray(fp.items) || fp.items.length !== 33) errors.push('matrix.formalProofDebt.items: expected 33 items, got ' + (fp.items ? fp.items.length : 'n/a'));
    if (fc.formalDebtItems !== (fp.items || []).length) errors.push('matrix.formalProofDebt.counts.formalDebtItems drift');
    const pdExp = (fp.items || []).filter((i) => i.debtClass === 'proof-debt').length;
    const rdExp = (fp.items || []).filter((i) => i.debtClass === 'runtime-dependent').length;
    if (fc.proofDebt !== pdExp || fc.runtimeDependent !== rdExp) errors.push('matrix.formalProofDebt.counts proof/runtime-dependent drift');
    if (pdExp !== 22 || rdExp !== 11) errors.push('matrix.formalProofDebt: expected 22 proof-debt / 11 runtime-dependent, got ' + pdExp + '/' + rdExp);
    if (fc.semanticBlockers !== 0 || (fp.semanticBlockers || []).length !== 0) errors.push('matrix.formalProofDebt.semanticBlockers must be 0');
    if (!fp.deathPartyAeneasDeferral || fp.deathPartyAeneasDeferral.doNotBridgeFrozenLegacyKernels !== true) errors.push('matrix.formalProofDebt.deathPartyAeneasDeferral missing deferral flag');
    if (JSON.stringify(fp.bridgedRuleIds || []) !== JSON.stringify(expBridged)) errors.push('matrix.formalProofDebt.bridgedRuleIds drift');
    if (JSON.stringify(fp.refinedRuleIds || []) !== JSON.stringify(expRefined)) errors.push('matrix.formalProofDebt.refinedRuleIds drift');
    if (JSON.stringify(fp.deathPartyAeneasDeferral ? fp.deathPartyAeneasDeferral.ruleIds || [] : []) !== JSON.stringify((decisions.formalProofDebtPolicy && decisions.formalProofDebtPolicy.deathPartyAeneasRuleIds || []).slice().sort())) errors.push('matrix.formalProofDebt.deathPartyAeneasDeferral.ruleIds drift');
    if ((fp.partialCeilings || []).length !== 2 || JSON.stringify((fp.partialCeilings || []).map((x) => x.ruleId).sort()) !== JSON.stringify(expPartial)) errors.push('matrix.formalProofDebt.partialCeilings drift');
  }
  const ro = matrix.runtimeOnly;
  if (!ro || typeof ro !== 'object') errors.push('matrix: missing runtimeOnly');
  else {
    const rc = ro.counts || {};
    const mm = rc.mismatch || {};
    for (const [k, exp] of [['rules', counts.mismatch.rules], ['vectors', counts.mismatch.vectors], ['newFindingRules', counts.mismatch.newFindingRules], ['newFindingVectors', counts.mismatch.newFindingVectors]]) if (mm[k] !== exp) errors.push('matrix.runtimeOnly.counts.mismatch.' + k + ' drift');
    if (JSON.stringify(rc.conformanceStatus || {}) !== JSON.stringify(counts.conformanceStatus)) errors.push('matrix.runtimeOnly.counts.conformanceStatus drift');
    if (JSON.stringify(rc.adapter || {}) !== JSON.stringify(counts.adapter)) errors.push('matrix.runtimeOnly.counts.adapter drift');
    for (const k of ['entries', 'explained', 'explainedRuntimeLag', 'unsupported']) if ((rc.crosswalk || {})[k] !== counts.crosswalk[k]) errors.push('matrix.runtimeOnly.counts.crosswalk.' + k + ' drift');
    if (rc.blocking !== counts.blocking.rules) errors.push('matrix.runtimeOnly.counts.blocking drift');
    if ((rc.existingTests || {}).tests !== counts.existingTests.tests || (rc.existingTests || {}).pass !== counts.existingTests.pass || (rc.existingTests || {}).fail !== counts.existingTests.fail) errors.push('matrix.runtimeOnly.counts.existingTests drift');
    if (!Array.isArray(ro.mismatchRules) || ro.mismatchRules.length !== counts.mismatch.rules) errors.push('matrix.runtimeOnly.mismatchRules: expected ' + counts.mismatch.rules + ' rules');
    const vectorSum = (ro.mismatchRules || []).reduce((sum, m) => sum + (m.mismatchCount || 0), 0);
    if (vectorSum !== counts.mismatch.vectors) errors.push('matrix.runtimeOnly.mismatchRules vector sum drift: expected ' + counts.mismatch.vectors + ', got ' + vectorSum);
    if ((ro.mismatchRules || []).some((m) => !m.runtimeExpectation)) errors.push('matrix.runtimeOnly.mismatchRules: each entry needs runtimeExpectation');
    if (JSON.stringify(ro.statusBuckets ? ro.statusBuckets.failRuleIds || [] : []) !== JSON.stringify(counts.failRuleIds)) errors.push('matrix.runtimeOnly.statusBuckets.failRuleIds drift');
    if (JSON.stringify((ro.crosswalk || {}).explainedLagRules || []) !== JSON.stringify(((s.crosswalk && s.crosswalk.rules) ? Object.entries(s.crosswalk.rules).filter((p) => p[1].verdict === 'explained' && p[1].issue).map((p) => p[0]).sort() : []))) errors.push('matrix.runtimeOnly.crosswalk.explainedLagRules drift');
    if (ro.counts && ro.counts.crosswalk && ro.counts.crosswalk.explainedRuntimeLag !== 12) errors.push('matrix.runtimeOnly.crosswalk explainedRuntimeLag must be 12');
    if (rc.blocking !== 79) errors.push('matrix.runtimeOnly.blocking count must be 79');
    if ((ro.blocking || {}).rules !== 79 || (ro.blocking || {}).status !== 'pass') errors.push('matrix.runtimeOnly.blocking drift');
    if (ro.existingTests && (ro.existingTests.tests !== 40 || ro.existingTests.pass !== 40 || ro.existingTests.fail !== 0)) errors.push('matrix.runtimeOnly.existingTests must be 40/40/0');
  }
  const al = matrix.authorityLedger;
  if (!al || typeof al !== 'object') errors.push('matrix: missing authorityLedger');
  else {
    if (!al.counts) errors.push('matrix.authorityLedger.counts missing');
    else {
      for (const [k, exp] of [['citations', counts.citations], ['divergences', counts.divergences], ['rulesWithDivergences', counts.rulesWithDivergences], ['decisions', counts.decisions], ['oracleVectorFiles', counts.oracleVectorFiles], ['oracleVectors', counts.oracleVectors]]) if (al.counts[k] !== exp) errors.push('matrix.authorityLedger.counts.' + k + ' drift');
      if ((al.counts.unlabelledRuleIds || []).length !== 0 || (al.counts.unlabelledSemanticItemIds || []).length !== 0) errors.push('matrix.authorityLedger: unlabelled targets present');
      if ((al.counts.ruleRowsWithAuthority || 0) !== 316) errors.push('matrix.authorityLedger: ruleRowsWithAuthority must be 316');
      if ((al.counts.semanticItemsWithAuthority || 0) !== 11) errors.push('matrix.authorityLedger: semanticItemsWithAuthority must be 11');
    }
    if (!Array.isArray(al.decisionRegister) || al.decisionRegister.length !== 29) errors.push('matrix.authorityLedger.decisionRegister must contain 29 decisions');
    if (!Array.isArray(al.modelCorrections) || al.modelCorrections.length !== 11) errors.push('matrix.authorityLedger.modelCorrections must contain 11 decisions');
    if (!Array.isArray(al.internalProvisionalRuleIds)) errors.push('matrix.authorityLedger.internalProvisionalRuleIds missing');
  }
  const pb = matrix.policyBoundary;
  if (!pb || typeof pb !== 'object') errors.push('matrix: missing policyBoundary');
  else {
    if (!Array.isArray(pb.items) || pb.items.length === 0) errors.push('matrix.policyBoundary.items must be non-empty');
    if (pb.signOffPresent !== true) errors.push('matrix.policyBoundary.signOffPresent must be true');
    for (const id of ['policy-boundary', 'A7', 'A10']) if (!(pb.signOffRefs || []).includes(id)) errors.push('matrix.policyBoundary.signOffRefs missing ' + id);
  }
  const msd = matrix.modelSyncDebt;
  if (!msd || typeof msd !== 'object' || !Array.isArray(msd.items)) errors.push('matrix: missing modelSyncDebt section');
  else {
    if (msd.status !== 'resolved' || msd.count !== 0 || msd.openCount !== 0) errors.push('matrix.modelSyncDebt must be resolved with count 0 in Goal v11');
    if (msd.count !== msd.items.filter((e) => e.status === 'model-sync-debt').length) errors.push('matrix.modelSyncDebt.count drift');
    if (msd.resolvedCount !== msd.items.filter((e) => e.status === 'resolved').length) errors.push('matrix.modelSyncDebt.resolvedCount drift');
    validateModelSyncEntries(msd.items, s, errors, 'matrix.modelSyncDebt.items');
  }
}

function escMd(v) { return String(v === null || v === undefined ? '' : v).replace(/\|/g, '\\|').replace(/\r?\n/g, ' '); }
function renderMarkdown(matrix) {
  const L = [];
  const p = (s) => L.push(s);
  p('# C4 Runtime Target Matrix');
  p('');
  p('> Goal: ' + matrix.goal);
  p('> Status: **' + matrix.status + '** · readyForRuntime: **' + (matrix.readyForRuntime === true ? 'true' : 'false') + '** · modelSyncDebt: **' + matrix.modelSyncDebt.count + '** · date: ' + matrix.metadata.date + ' · base: ' + matrix.metadata.baseCommit + ' · branch: ' + matrix.metadata.branch);
  p('> Generated by: ' + matrix.metadata.generatedBy + ' (do not edit by hand; edit verification/c4/runtime-target-decisions.json and run --write).');
  p('> Public-safe: ' + matrix.metadata.labelMappingNote);
  p('> Sources: verification/c4/rule-registry.json, reference-divergences.json, citations.json, lean-depth-matrix.json, coverage-matrix.json, lean-assets.md, conformance/*, runtime-target-decisions.json. ' + matrix.metadata.sourceNotes[0]);
  p('');
  p('## 1. Summary counts');
  p('');
  p('| Metric | Value |');
  p('|---|---|');
  const c = matrix.metadata.counts;
  p('| Rules / domains | ' + c.rules + ' / ' + c.domains + ' |');
  p('| Rule rows by target class | ' + Object.entries(c.matrix.byTargetClass).map(([k, v]) => k + ' ' + v).join('; ') + ' |');
  p('| Rule rows by authority label | ' + Object.entries(c.matrix.byAuthorityLabel).map(([k, v]) => k + ' ' + v).join('; ') + ' |');
  p('| Rule rows by status | ' + Object.entries(c.matrix.byStatus).map(([k, v]) => k + ' ' + v).join('; ') + ' |');
  p('| Rule rows by confidence | ' + Object.entries(c.matrix.byConfidence).map(([k, v]) => k + ' ' + v).join('; ') + ' |');
  p('| Semantic items | ' + matrix.semanticItems.length + ' (A1-A11) |');
  p('| Formal proof debt | ' + matrix.formalProofDebt.counts.formalDebtItems + ' items: bridged ' + matrix.formalProofDebt.counts.bridgedRules + ' (' + matrix.formalProofDebt.counts.bridgedProven + ' proven / ' + matrix.formalProofDebt.counts.bridgedPartial + ' partial), refined ' + matrix.formalProofDebt.counts.refinedRules + '; refinement none ' + c.refinementStatus.none + ' / proven ' + c.refinementStatus.proven + ' / partial ' + c.refinementStatus.partial + '; semantic blockers 0 |');
  p('| Runtime-only mismatch | ' + matrix.runtimeOnly.counts.mismatch.rules + ' rules / ' + matrix.runtimeOnly.counts.mismatch.vectors + ' vectors / ' + matrix.runtimeOnly.counts.mismatch.newFindingRules + ' new-finding |');
  p('| Conformance status | pass ' + c.conformanceStatus.pass + ' / fail ' + c.conformanceStatus.fail + ' / unsupported ' + c.conformanceStatus.unsupported + ' / not-executed ' + c.conformanceStatus['not-executed'] + ' |');
  p('| Adapter | handled ' + c.adapter.handled + ' / supported ' + c.adapter.supported + ' / pass ' + c.adapter.pass + ' / fail ' + c.adapter.fail + ' / unsupported ' + c.adapter.unsupported + ' |');
  p('| Crosswalk | ' + matrix.runtimeOnly.crosswalk.entryCount + ' entries / ' + matrix.runtimeOnly.crosswalk.explainedRuntimeLagCount + ' explained runtime-lag / ' + matrix.runtimeOnly.crosswalk.unsupportedCount + ' unsupported |');
  p('| Blocking / existing tests | ' + matrix.runtimeOnly.blocking.rules + ' PASS / ' + matrix.runtimeOnly.existingTests.tests + '/' + matrix.runtimeOnly.existingTests.pass + ' tests |');
  p('| Sign-off | required ' + matrix.signOff.counts.total + '; pending ' + matrix.signOff.counts.pending + '; signed-off ' + matrix.signOff.counts.signedOff + '; rejected ' + matrix.signOff.counts.rejected + ' |');
  p('');
  p('## 2. Target classes, authority labels, statuses');
  p('');
  for (const k of TARGET_CLASSES) p('- **' + k + '** — ' + matrix.metadata.targetClasses[k]);
  p('');
  for (const k of AUTHORITY_LABELS) p('- **' + k + '** — ' + matrix.metadata.authorityLabels[k]);
  p('');
  for (const k of STATUSES) p('- **' + k + '** — ' + matrix.metadata.statusValues[k]);
  p('');
  p('## 3. Sign-off');
  p('');
  p('| Id | Scope | Status | Decision | Rationale |');
  p('|---|---|---|---|---|');
  for (const i of matrix.signOff.items) p('| ' + escMd(i.id) + ' | ' + escMd(i.scope) + ' | ' + escMd(i.status) + ' | ' + escMd(i.decision) + ' | ' + escMd(i.rationale) + ' |');
  p('');
  p('## 4. Authority ledger (A11)');
  p('');
  p('- Citations: **' + matrix.authorityLedger.counts.citations + '** (all public https); kinds: ' + Object.entries(matrix.authorityLedger.counts.citationKinds).map(([k, v]) => k + ' ' + v).join(', ') + '.');
  p('- Reference divergences: **' + matrix.authorityLedger.counts.divergences + '** across ' + matrix.authorityLedger.counts.rulesWithDivergences + ' rules / ' + matrix.authorityLedger.counts.decisions + ' decisions; model corrections: ' + matrix.authorityLedger.counts.modelCorrections.decisions + ' decisions / ' + matrix.authorityLedger.counts.modelCorrections.rulesWithDecision + ' rules; oracle vectors: ' + matrix.authorityLedger.counts.oracleVectorFiles + ' files / ' + matrix.authorityLedger.counts.oracleVectors + ' vectors.');
  p('- Rules by authority: ' + Object.entries(matrix.authorityLedger.counts.rulesByAuthorityLabel).map(([k, v]) => k + ' ' + v).join('; ') + '; unlabelled: 0.');
  p('- Internal provisional rules (' + matrix.authorityLedger.internalProvisionalRuleIds.length + '): ' + matrix.authorityLedger.internalProvisionalRuleIds.join(', '));
  p('- Evidence hierarchy: ' + matrix.authorityLedger.authorityPolicy.summary);
  p('- Public-safe mapping: ' + matrix.authorityLedger.labelMappingNote);
  p('');
  p('### Decision register (29)');
  p('');
  p('| Decision | Topic | Issue | Rules |');
  p('|---|---|---|---|');
  for (const d of matrix.authorityLedger.decisionRegister) p('| ' + escMd(d.id) + ' | ' + escMd(d.topic) + ' | ' + escMd(d.issue || '—') + ' | ' + (d.ruleIds || []).map(escMd).join(', ') + ' |');
  p('');
  p('## 5. Policy boundary (A10) and scope rulings (A7)');
  p('');
  p('### A10 L2Solo policy/extensions boundary');
  p('');
  p('| Component | Classification | Target class | Status | Recommendation | Related rules / scope | Sign-off |');
  p('|---|---|---|---|---|---|---|');
  for (const it of matrix.policyBoundary.items) p('| ' + escMd(it.title) + ' | ' + escMd(it.classification || '—') + ' | ' + escMd(it.targetClass) + ' | ' + escMd(it.status) + ' | ' + escMd(it.recommendation || '—') + ' | ' + (it.ruleIds || []).concat(it.relatedRuleIds || []).map(escMd).join(', ') + ' | ' + escMd(it.signOffRef || 'A10') + ' |');
  p('');
  p('### A7 scope rulings');
  p('');
  p('| Component | Classification | Target class | Status | Recommendation | Related rules / scope | Sign-off |');
  p('|---|---|---|---|---|---|---|');
  for (const it of matrix.policyBoundary.scopeRulings) p('| ' + escMd(it.title) + ' | ' + escMd(it.classification || '—') + ' | ' + escMd(it.targetClass) + ' | ' + escMd(it.status) + ' | ' + escMd(it.recommendation || '—') + ' | ' + (it.ruleIds || []).concat(it.relatedRuleIds || []).map(escMd).join(', ') + ' | ' + escMd(it.signOffRef || 'A7') + ' |');
  p('');
  p('## 6. Semantic/scope items A1-A11');
  p('');
  for (const item of matrix.semanticItems) {
    p('### ' + item.id + ' — ' + item.title);
    p('');
    p('- **Target / authority / status / confidence**: ' + item.targetClass + ' / ' + item.authorityLabel + ' / ' + item.status + ' / ' + item.evidenceConfidence);
    p('- **Canonical rule or default**: ' + item.canonicalRuleOrDefault);
    p('- **Public divergence**: ' + item.publicDivergence);
    p('- **Runtime expectation (Goal v12)**: ' + item.runtimeExpectation);
    p('- **Handoff / open issue**: ' + (item.handoffIssue || '—') + ' / ' + (item.openIssue || '—') + (item.handoffIssues && item.handoffIssues.length ? '; handoff issues: ' + item.handoffIssues.join(', ') : ''));
    p('- **Rules**: ' + ((item.ruleIds || []).join(', ') || '—') + (item.relatedRuleIds && item.relatedRuleIds.length ? '; related: ' + item.relatedRuleIds.join(', ') : ''));
    p('- **Evidence**: ' + item.evidence);
    p('- **Public-safe note**: ' + item.publicSafeNote + (item.signOffRef ? ' · sign-off: ' + item.signOffRef : ''));
    p('');
    if (item.components && item.components.length) {
      p('| Component | Target class | Authority | Status | Rules | Related | Runtime expectation |');
      p('|---|---|---|---|---|---|---|');
      for (const comp of item.components) p('| ' + escMd(comp.componentId) + ' | ' + escMd(comp.targetClass) + ' | ' + escMd(comp.authorityLabel) + ' | ' + escMd(comp.status) + ' | ' + (comp.ruleIds || []).map(escMd).join(', ') + ' | ' + (comp.relatedRuleIds || []).map(escMd).join(', ') + ' | ' + escMd(comp.runtimeExpectation || item.runtimeExpectation) + ' |');
      p('');
    }
  }
  p('## 7. Formal proof debt (separate from semantic target freeze)');
  p('');
  p('- ' + matrix.formalProofDebt.status + '; semantic blockers: 0.');
  p('- Counts: bridged ' + matrix.formalProofDebt.counts.bridgedRules + ' (' + matrix.formalProofDebt.counts.bridgedProven + ' proven / ' + matrix.formalProofDebt.counts.bridgedPartial + ' partial); refined ' + matrix.formalProofDebt.counts.refinedRules + '; formal debt items ' + matrix.formalProofDebt.counts.formalDebtItems + ' (' + matrix.formalProofDebt.counts.proofDebt + ' proof-debt / ' + matrix.formalProofDebt.counts.runtimeDependent + ' runtime-dependent); C4Spec audits ' + matrix.formalProofDebt.counts.c4SpecAudits + '; C4Refinement audits ' + matrix.formalProofDebt.counts.c4RefinementAudits + ' across ' + matrix.formalProofDebt.counts.refinementModules + ' modules; rule theorem claims ' + matrix.formalProofDebt.counts.ruleTheoremClaims + '.');
  p('- Gates: zero warnings; standard axioms only; no sorry/admit; no fake bridge; partial-to-proven drift 0.');
  p('- Weight split: canonical ' + matrix.formalProofDebt.weightCanonicalVsFrozenSplit.canonicalRuleId + ' refinement ' + matrix.formalProofDebt.weightCanonicalVsFrozenSplit.canonicalRefinementStatus + '; frozen-parity ' + matrix.formalProofDebt.weightCanonicalVsFrozenSplit.frozenRuleId + ' refinement ' + matrix.formalProofDebt.weightCanonicalVsFrozenSplit.frozenRefinementStatus + ' (' + (matrix.formalProofDebt.weightCanonicalVsFrozenSplit.frozenRefinementModule || '—') + ').');
  p('- Death/party Aeneas deferral: ' + matrix.formalProofDebt.deathPartyAeneasDeferral.status + ' until ' + matrix.formalProofDebt.deathPartyAeneasDeferral.deferredTo + '; do not bridge frozen legacy kernels; rules: ' + matrix.formalProofDebt.deathPartyAeneasDeferral.ruleIds.join(', ') + '.');
  p('- Partial ceilings: ' + matrix.formalProofDebt.partialCeilings.map((x) => x.ruleId + ' (' + x.module + ')').join('; ') + '.');
  p('- Bridgeable follow-ups: ' + matrix.formalProofDebt.bridgeableFollowUps.map((x) => x.ruleId).join(', ') + '.');
  p('- Closure priorities: ' + matrix.formalProofDebt.closurePriorities.map((x) => x.priority + ' ' + x.label).join('; ') + '.');
  p('');
  p('### Formal debt items (' + matrix.formalProofDebt.items.length + ')');
  p('');
  p('| Rule | Domain | Group | Debt class | Bridge status | Closure |');
  p('|---|---|---|---|---|---|');
  for (const it of matrix.formalProofDebt.items) p('| ' + escMd(it.ruleId) + ' | ' + escMd(it.domain) + ' | ' + escMd(it.group) + ' | ' + escMd(it.debtClass) + ' | ' + escMd(it.bridgeStatus) + ' | ' + escMd(it.closure) + ' |');
  p('');
  p('## 8. Runtime-only lag and conformance handoff (Goal v12)');
  p('');
  p('- ' + matrix.runtimeOnly.zeroNewFindingStatement);
  p('- Mismatch: ' + matrix.runtimeOnly.counts.mismatch.rules + ' rules / ' + matrix.runtimeOnly.counts.mismatch.vectors + ' vectors / ' + matrix.runtimeOnly.counts.mismatch.newFindingRules + ' new-finding; conformance: pass ' + matrix.runtimeOnly.counts.conformanceStatus.pass + ' / fail ' + matrix.runtimeOnly.counts.conformanceStatus.fail + ' / unsupported ' + matrix.runtimeOnly.counts.conformanceStatus.unsupported + ' / not-executed ' + matrix.runtimeOnly.counts.conformanceStatus['not-executed'] + '.');
  p('- Adapter: handled ' + matrix.runtimeOnly.counts.adapter.handled + ' / supported ' + matrix.runtimeOnly.counts.adapter.supported + '; existing-oracle executed ' + matrix.runtimeOnly.counts.existingOracle.executed + ' / file-level ' + matrix.runtimeOnly.counts.existingOracle.fileLevel + '; union ' + matrix.runtimeOnly.counts.existingOracle.unionLower + '..' + matrix.runtimeOnly.counts.existingOracle.unionUpper + ' / ' + matrix.runtimeOnly.counts.existingOracle.unionTotal + ' (' + matrix.runtimeOnly.counts.existingOracle.unionPct + '%).');
  p('- Crosswalk: ' + matrix.runtimeOnly.crosswalk.entryCount + ' entries / ' + matrix.runtimeOnly.crosswalk.explainedRuntimeLagCount + ' explained runtime-lag / ' + matrix.runtimeOnly.crosswalk.unsupportedCount + ' unsupported; explained runtime-lag rules: ' + matrix.runtimeOnly.crosswalk.explainedLagRules.join(', ') + '.');
  p('- Blocking: ' + matrix.runtimeOnly.blocking.rules + ' ' + matrix.runtimeOnly.blocking.status + '; existing tests: ' + matrix.runtimeOnly.existingTests.tests + '/' + matrix.runtimeOnly.existingTests.pass + ' pass (fail ' + matrix.runtimeOnly.existingTests.fail + ').');
  p('- Sources: ' + matrix.runtimeOnly.sources.mismatch + '. ' + matrix.runtimeOnly.sources.note);
  p('');
  p('### Mismatch rules (' + matrix.runtimeOnly.mismatchRules.length + ')');
  p('');
  p('| Rule | Domain | Vectors | Vector names | Divergence refs | Handoff issue | Runtime expectation |');
  p('|---|---|---|---|---|---|---|');
  for (const m of matrix.runtimeOnly.mismatchRules) p('| ' + escMd(m.ruleId) + ' | ' + escMd(m.domain) + ' | ' + m.mismatchCount + ' | ' + escMd((m.vectorNames || []).join(', ')) + ' | ' + escMd((m.divergenceRefs || []).join(', ')) + ' | ' + escMd(m.handoffIssue || '—') + ' | ' + escMd(m.runtimeExpectation) + ' |');
  p('');
  p('### Runtime-only handoff issue groups (' + matrix.runtimeOnly.runtimeOnlyHandoffIssues.length + ')');
  p('');
  p('| Issue | Rules | Mismatch vectors |');
  p('|---|---|---|');
  for (const g of matrix.runtimeOnly.runtimeOnlyHandoffIssues) p('| ' + escMd(g.issue) + ' | ' + g.rules.map(escMd).join(', ') + ' | ' + g.mismatchVectorCount + ' |');
  p('');
  p('### Not-executed buckets');
  p('');
  p('- Not-executed: ' + matrix.runtimeOnly.notExecuted.count + '; by class: ' + Object.entries(matrix.runtimeOnly.notExecuted.byClass).map(([k, v]) => k + ' ' + v).join(', ') + '; by handoff priority: ' + Object.entries(matrix.runtimeOnly.notExecuted.byHandoffPriority).map(([k, v]) => k + ' ' + v).join(', ') + '.');
  p('- Handoff priority: ' + Object.entries(matrix.runtimeOnly.counts.handoffPriority).map(([k, v]) => k + ' ' + v).join(', ') + '.');
  p('');
  p('## 9. Model sync status (Goal v11; resolved items, separate from formal proof debt and runtime-only lag)');
  p('');
  p('- Definition: ' + matrix.modelSyncDebt.definition);
  p('- Status: **' + matrix.modelSyncDebt.status + '** · open debt: **' + matrix.modelSyncDebt.count + '** · resolved: **' + matrix.modelSyncDebt.resolvedCount + '**' + (matrix.modelSyncDebt.items.length === 0 ? ' (no model-sync debt items).' : ''));
  if (matrix.modelSyncDebt.items.length) {
    p('');
    p('| Id | Status | Rules | Target class | Authority | Target | Goal v10 frozen model (historical) | Goal v11 sync action/resolution | Handoff issues | Semantic items |');
    p('|---|---|---|---|---|---|---|---|---|---|');
    for (const e of matrix.modelSyncDebt.items) p('| ' + escMd(e.id) + ' | ' + escMd(e.status) + ' | ' + (e.ruleIds || []).map(escMd).join(', ') + ' | ' + escMd(e.targetClass) + ' | ' + escMd(e.authorityLabel) + ' | ' + escMd(e.target) + ' | ' + escMd(e.currentFrozenModel) + ' | ' + escMd((e.status === 'resolved' ? (e.resolution || '') : '') + ' / ' + (e.modelSyncAction || '')) + ' | ' + (e.handoffIssues || []).map(escMd).join(', ') + ' | ' + (e.semanticItemIds || []).map(escMd).join(', ') + ' |');
  }
  p('');
  p('## 10. Rule matrix (all 316 rules, 8 domains)');
  p('');
  for (const dom of matrix.domains) {
    p('### ' + dom.id + ' — ' + dom.name + ' (' + dom.ruleCount + ' rules)');
    p('');
    p('Target class: ' + Object.entries(dom.byTargetClass).map(([k, v]) => k + ' ' + v).join('; ') + ' · Status: ' + Object.entries(dom.byStatus).map(([k, v]) => k + ' ' + v).join('; '));
    p('');
    p('| Rule | Target class | Authority | Status | Conf | Formal status | Canonical target or default | Public divergence | Runtime expectation (Goal v12) | Issues |');
    p('|---|---|---|---|---|---|---|---|---|---|');
    for (const row of matrix.rules.filter((r) => r.domain === dom.id)) {
      const f = row.formalStatus;
      const formal = f.classification + ' / ' + f.leanStatus + ' / ref:' + f.refinementStatus + ' / depth ' + f.depthLevel + '→' + f.depthTarget + ' / oracle ' + f.oracleVectorCount + ' / ' + f.conformanceClass + ' / ' + f.conformanceStatus + ' / gap:' + f.gapStatus;
      const issues = (row.issueRefs && row.issueRefs.length ? row.issueRefs.map((u) => '#' + issueNum(u)).join(', ') : '—');
      const pd = row.publicDivergence;
      p('| ' + escMd(row.ruleId) + ' | ' + escMd(row.targetClass) + ' | ' + escMd(row.authorityLabel) + ' | ' + escMd(row.status) + ' | ' + escMd(row.evidenceConfidence) + ' | ' + escMd(formal) + ' | ' + escMd(row.canonicalRuleOrDefault) + ' | ' + escMd(pd.status + ' (' + pd.count + ')' + (pd.divergenceIds.length ? ': ' + pd.divergenceIds.join(', ') : '') + ' — ' + pd.summary) + ' | ' + escMd(row.runtimeExpectation) + ' | ' + escMd(issues) + (row.handoffIssue || row.openIssue ? '; handoff ' + escMd(row.handoffIssue || '—') + '; open ' + escMd(row.openIssue || '—') : '') + ' |');
    }
    p('');
  }
  p('---');
  p('Generated from verification/c4/runtime-target-decisions.json and authoritative reference sources. Do not hand-edit this file; run node verification/c4/check-runtime-target-matrix.mjs --write.');
  p('');
  return L.join('\n');
}

function printErrors(title, errors) {
  console.error(title + ' (' + errors.length + ' issue' + (errors.length === 1 ? '' : 's') + '):');
  for (const e of errors) console.error('  - ' + e);
}

function runWrite(root) {
  const errors = [], notes = [];
  const s = loadSources(root, errors);
  if (!s) return { ok: false, errors, notes };
  const counts = validateSources(s, errors);
  const decisions = readJson(root, DECISIONS_JSON, errors);
  if (decisions) {
    validateDecisions(decisions, s, errors);
    validateModelSyncDebt(decisions, s, errors);
    if (counts && decisions.baselineCounts) compareBaseline(decisions.baselineCounts, counts, 'baselineCounts', errors);
  }
  let built = null;
  if (counts && decisions) {
    try { built = buildMatrix(s, decisions, counts, errors); }
    catch (e) { errors.push('matrix generation failed: ' + e.message); }
  }
  if (built) {
    const jsonText = JSON.stringify(built.matrix, null, 2) + '\n';
    const mdText = renderMarkdown(built.matrix);
    let decisionsText = '';
    try { decisionsText = fs.readFileSync(path.join(root, DECISIONS_JSON), 'utf8'); } catch (e) { /* handled above */ }
    const jsonPath = path.join(root, MATRIX_JSON), mdPath = path.join(root, MATRIX_MD);
    scanForbiddenText(jsonText, MATRIX_JSON, errors);
    scanForbiddenText(mdText, MATRIX_MD, errors);
    scanForbiddenText(decisionsText, DECISIONS_JSON, errors);
    validateMatrixShape(built.matrix, s, decisions, counts, errors);
    if (errors.length === 0) {
      fs.mkdirSync(path.dirname(jsonPath), { recursive: true });
      fs.writeFileSync(jsonPath, jsonText);
      fs.writeFileSync(mdPath, mdText);
      notes.push('wrote ' + MATRIX_JSON + ' (' + Buffer.byteLength(jsonText) + ' bytes), ' + MATRIX_MD + ' (' + Buffer.byteLength(mdText) + ' bytes)');
    }
  }
  return { ok: errors.length === 0, errors, notes, built };
}

function runCheck(root, opts) {
  const quiet = !!(opts && opts.quiet);
  const errors = [], notes = [];
  const s = loadSources(root, errors);
  if (!s) return { ok: false, errors, notes };
  const counts = validateSources(s, errors);
  const decisions = readJson(root, DECISIONS_JSON, errors);
  if (decisions) {
    validateDecisions(decisions, s, errors);
    validateModelSyncDebt(decisions, s, errors);
    if (counts && decisions.baselineCounts) compareBaseline(decisions.baselineCounts, counts, 'baselineCounts', errors);
  }
  let expected = null;
  if (counts && decisions) {
    try { expected = buildMatrix(s, decisions, counts, errors); }
    catch (e) { errors.push('expected matrix generation failed: ' + e.message); }
  }
  const jsonPath = path.join(root, MATRIX_JSON), mdPath = path.join(root, MATRIX_MD);
  let committed = null, committedText = '', mdText = null;
  try { committedText = fs.readFileSync(jsonPath, 'utf8'); committed = JSON.parse(committedText); }
  catch (e) { errors.push(MATRIX_JSON + ': missing or invalid JSON: ' + e.message); }
  try { mdText = fs.readFileSync(mdPath, 'utf8'); } catch (e) { errors.push(MATRIX_MD + ': missing: ' + e.message); }
  if (committed && counts) {
    try { validateMatrixShape(committed, s, decisions, counts, errors); }
    catch (e) { errors.push('matrix validation failed: ' + e.message); }
  }
  if (expected && committed) {
    if (!stableEqual(expected.matrix, committed)) {
      const d = firstDiff(expected.matrix, committed, 'matrix');
      errors.push('runtime-target-matrix.json is stale/drifted from authoritative sources: ' + (d || 'content differs; run --write'));
    }
    const expectedMd = renderMarkdown(expected.matrix);
    if (mdText !== null && mdText !== expectedMd) errors.push('runtime-target-matrix.md is stale/drifted from authoritative sources; run --write');
    scanForbiddenText(committedText, MATRIX_JSON, errors);
    if (mdText !== null) scanForbiddenText(mdText, MATRIX_MD, errors);
    let decisionsText = '';
    try { decisionsText = fs.readFileSync(path.join(root, DECISIONS_JSON), 'utf8'); } catch (e) { /* handled */ }
    scanForbiddenText(decisionsText, DECISIONS_JSON, errors);
  }
  if (!quiet && errors.length === 0) notes.push('matrix drift guard OK: 316 rules / 8 domains / A1-A11 / formalProofDebt / runtimeOnly / modelSyncDebt / sign-off');
  return { ok: errors.length === 0, errors, notes };
}

function copyFileRel(srcRoot, destRoot, rel) {
  const src = path.join(srcRoot, rel), dest = path.join(destRoot, rel);
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.copyFileSync(src, dest);
}
function mutateJson(dir, rel, fn) {
  const p = path.join(dir, rel);
  const obj = JSON.parse(fs.readFileSync(p, 'utf8'));
  fn(obj);
  fs.writeFileSync(p, JSON.stringify(obj, null, 2) + '\n');
}
function runSelftest() {
  const srcRoot = process.env.C4_MATRIX_SELFTEST_SOURCE || DEFAULT_ROOT;
  const needed = [
    C4 + '/rule-registry.json', C4 + '/reference-divergences.json', C4 + '/citations.json', C4 + '/lean-depth-matrix.json',
    C4 + '/coverage-matrix.json', C4 + '/lean-assets.md', C4 + '/conformance/mapping.json', C4 + '/conformance/model-corrections.json',
    C4 + '/conformance/conformance-report.json', C4 + '/conformance/adapter-results.json', C4 + '/conformance/divergence-crosswalk.json',
    C4 + '/conformance/blocking-rules.json', C4 + '/conformance/existing-test-results.json', DECISIONS_JSON, MATRIX_JSON, MATRIX_MD
  ];
  const template = fs.mkdtempSync(path.join(os.tmpdir(), 'c4-runtime-target-template-'));
  for (const rel of needed) copyFileRel(srcRoot, template, rel);
  const writeRes = runWrite(template);
  if (!writeRes.ok) {
    printErrors('SELFTEST SETUP FAILED: cannot generate template matrix', writeRes.errors);
    fs.rmSync(template, { recursive: true, force: true });
    process.exit(1);
  }
  const cases = [];
  const runCase = (name, mutate) => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'c4-runtime-target-case-'));
    fs.cpSync(template, dir, { recursive: true });
    try {
      if (mutate) mutate(dir);
      const res = runCheck(dir, { quiet: true });
      cases.push({ name, errors: res.errors, ok: res.ok });
    } catch (e) {
      cases.push({ name, errors: ['selftest setup failed: ' + e.message], ok: false, setupError: true });
    } finally {
      try { fs.rmSync(dir, { recursive: true, force: true }); } catch (e) { /* ignore */ }
    }
  };
  const rowMut = (fn) => (dir) => mutateJson(dir, MATRIX_JSON, (m) => fn(m.rules[0], m));
  const decMut = (fn) => (dir) => mutateJson(dir, DECISIONS_JSON, (d) => fn(d));
  runCase('positive: clean generated fixture passes --check');
  runCase('negative: missing rule row', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.rules.splice(0, 1); }));
  runCase('negative: extra unknown rule row', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.rules.push({ ...m.rules[0], ruleId: 'extra.unknown.rule' }); }));
  runCase('negative: invalid targetClass', rowMut((row) => { row.targetClass = 'C4-canonical-unknown'; }));
  runCase('negative: invalid authorityLabel', rowMut((row) => { row.authorityLabel = 'C4-mystery'; }));
  runCase('negative: invalid status', rowMut((row) => { row.status = 'open'; }));
  runCase('negative: stale metadata count', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.metadata.counts.rules = 315; }));
  runCase('negative: stale formal proof debt count', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.formalProofDebt.counts.bridgedRules = 16; }));
  runCase('negative: stale runtime-only count', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.runtimeOnly.counts.mismatch.rules = 15; }));
  runCase('negative: empty evidenceConfidence', rowMut((row) => { row.evidenceConfidence = ''; }));
  runCase('negative: empty runtimeExpectation', rowMut((row) => { row.runtimeExpectation = ''; }));
  runCase('negative: open/TBD target wording', rowMut((row) => { row.canonicalRuleOrDefault = 'TBD — open target'; }));
  runCase('negative: missing A item', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.semanticItems = m.semanticItems.filter((i) => i.id !== 'A5'); }));
  runCase('negative: missing semantic required field', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { delete m.semanticItems.find((i) => i.id === 'A3').runtimeExpectation; }));
  runCase('negative: missing sign-off item (A7)', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.signOff.items = m.signOff.items.filter((i) => i.id !== 'A7'); }));
  runCase('negative: forbidden private token in matrix', rowMut((row) => { row.canonicalRuleOrDefault = row.canonicalRuleOrDefault + ' ' + _join('l2', 'of', 'f'); }));
  runCase('negative: rule formalStatus drift vs source', rowMut((row) => { row.formalStatus.classification = row.formalStatus.classification === 'proven' ? 'tested-only' : 'proven'; }));
  runCase('negative: domain drift vs source', rowMut((row) => { row.domain = row.domain === 'D8' ? 'D1' : 'D8'; }));
  runCase('negative: empty publicDivergence summary', rowMut((row) => { row.publicDivergence.summary = ''; }));
  runCase('negative: bad row issue URL', rowMut((row) => { row.handoffIssue = 'not-a-url'; }));
  runCase('negative: unknown rule override in decisions', decMut((d) => { d.ruleOverrides['ghost.rule'] = { reason: 'unknown rule override' }; }));
  runCase('negative: missing signOff in decisions', decMut((d) => { delete d.signOff; }));
  runCase('negative: missing A item in decisions', decMut((d) => { d.semanticItems = d.semanticItems.filter((i) => i.id !== 'A10'); }));
  runCase('negative: open/TBD in decisions canonical', decMut((d) => { d.semanticItems[0].canonicalRuleOrDefault = 'TBD'; }));
  runCase('negative: modelSyncDebt unknown rule', decMut((d) => { d.modelSyncDebt = [{ id: 'MSD-X', ruleIds: ['ghost.rule'], targetClass: 'C4-canonical-public', authorityLabel: 'C4-public', target: 'x', currentFrozenModel: 'y', modelSyncAction: 'z', handoffIssues: [], semanticItemIds: ['A5'], status: 'model-sync-debt' }]; }));
  runCase('negative: modelSyncDebt open debt remains', decMut((d) => { d.modelSyncDebt[0].status = 'model-sync-debt'; }));
  runCase('negative: resolved modelSyncDebt missing resolution', decMut((d) => { delete d.modelSyncDebt[0].resolution; }));
  runCase('negative: readyForRuntime false', decMut((d) => { d.readyForRuntime = false; }));
  runCase('negative: source drift (rule title changed)', (dir) => mutateJson(dir, C4 + '/rule-registry.json', (r) => { r.rules[0].title = r.rules[0].title + ' drift'; }));
  runCase('negative: source count drift changes baseline', (dir) => mutateJson(dir, C4 + '/conformance/mapping.json', (m) => { m.rules[0].conformanceClass = m.rules[0].conformanceClass === 'model-only' ? 'data-only' : 'model-only'; }));
  let failed = 0;
  for (const c of cases) {
    const shouldFail = c.name.startsWith('negative:');
    const pass = shouldFail ? (!c.ok && c.errors.length > 0) : c.ok;
    if (!pass) failed += 1;
    console.log((pass ? 'PASS' : 'FAIL') + ' [' + c.name + '] errors=' + c.errors.length);
    if (!pass) console.log('  expected ' + (shouldFail ? 'failure' : 'clean pass') + '; got: ' + (c.errors.slice(0, 4).join(' | ') || '(no errors)'));
    else if (shouldFail) console.log('  first error: ' + c.errors[0]);
  }
  try { fs.rmSync(template, { recursive: true, force: true }); } catch (e) { /* ignore */ }
  if (failed > 0) { console.error('SELFTEST FAILED: ' + failed + ' case(s)'); process.exit(1); }
  console.log('SELFTEST PASSED: ' + cases.length + ' cases (positive clean fixture + negative missing/extra/invalid/stale/empty/open-TBD/missing-A/missing-sign-off/forbidden-token/source-drift/modelSyncDebt-open/ready-for-runtime mutations)');
}

function main() {
  const args = process.argv.slice(2);
  if (args.includes('--help')) {
    console.log('usage: check-runtime-target-matrix.mjs [--write|--check|--selftest] [--root=DIR]');
    return;
  }
  if (args.includes('--selftest')) { runSelftest(); return; }
  const rootArg = args.find((a) => a.startsWith('--root='));
  const root = rootArg ? path.resolve(rootArg.slice('--root='.length)) : DEFAULT_ROOT;
  if (args.includes('--write')) {
    const res = runWrite(root);
    if (!res.ok) { printErrors('FAIL: runtime target matrix --write failed', res.errors); process.exit(1); }
    for (const n of res.notes) console.log('info: ' + n);
    console.log('OK: runtime target matrix written: 316 rules / 8 domains / A1-A11 / formalProofDebt / runtimeOnly / modelSyncDebt=0 / readyForRuntime / sign-off');
    return;
  }
  if (args.includes('--check') || args.length === 0) {
    const res = runCheck(root);
    for (const n of res.notes) console.log('info: ' + n);
    if (!res.ok) { printErrors('FAIL: runtime target matrix drift guard', res.errors); process.exit(1); }
    console.log('OK: runtime target matrix fresh and drift-guarded (316 rules, 8 domains, A1-A11, formalProofDebt, runtimeOnly, modelSyncDebt=0, readyForRuntime, sign-off; forbidden-token scan clean)');
    return;
  }
  console.error('unknown arguments: ' + args.join(' '));
  process.exit(2);
}
main();
