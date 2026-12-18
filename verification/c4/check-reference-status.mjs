#!/usr/bin/env node
// Stale-reference guard for C4 reference/conformance current-truth artifacts.
//
// Generic invariants (future-proof for reference PRs that flip more decisions or
// add new documented runtime-lag crosswalk entries):
//   1. No stale PR-B/PR-C / pending-until-conformance / pending-PR wording in
//      current-truth reference docs, DEC register entries and generated conformance
//      artifacts. Public issue links are allowed.
//   2. DEC-12/13/18/25/26 statuses are final/current and keep Goal v14
//      clean-core runtime handoff wording (models/vectors final in conformance;
//      Goal v13 is reference-perfect; runtime work is a Goal v14 handoff); no
//      stale "tracked in PR-C"/Goal v13 clean-core/readyForGoalV13 text remains.
//   3. model-corrections.json and conformance-report.json agree: data-driven
//      status buckets (pending/follow-up/open) match and are all empty
//      (pending/follow-up/open none), final decisions carry no pending wording,
//      D-01/D-08 are final, ruleIndex matches decisions.
//   4. blocking-rules.json and conformance-report.json agree on the same blocking
//      set (source-derived; exact final count pinned by runtime-target-matrix
//      baselineCounts, Goal v13 final 75), report blocking.status=pass,
//      existingTestsPass=true, zero violations.
//   5. divergence-crosswalk.json <-> report consistency: every crosswalk entry has
//      a valid verdict, is applied in the report, and matches mismatch/unsupported
//      classification; every explained runtime-lag entry with a public issue link
//      stays explained and documented (the set is derived from crosswalk/report,
//      never a hardcoded rule list/count).
//
// Usage:
//   node verification/c4/check-reference-status.mjs --check
//   node verification/c4/check-reference-status.mjs --selftest
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = path.resolve(HERE, '../..');

const STALE_PATTERNS = [
  { name: 'PR-B/PR-C reference', re: /\bPR-[BC]\b/ },
  { name: 'tracked in PR', re: /\btracked in PR-[A-Z]\b/i },
  { name: 'pending until conformance refresh', re: /pending until conformance refresh/i },
  { name: 'conformance refresh tracked in PR', re: /conformance refresh tracked in PR/i },
  { name: 'pending in/for/until PR', re: /pending (?:in|for|until) PR-[A-Z]\b/i },
  { name: 'model-corrections remain pending', re: /model-corrections entries remain pending/i },
  { name: 'stale readyForGoalV13', re: /\breadyForGoalV13\b/ },
  { name: 'stale Goal v13 clean-core runtime handoff', re: /Goal v13 clean-core/i }
];

// Goal v14 is the Lean Reference Completeness & Aeneas Bridge Maximization goal;
// Goal v15 is the one-pass clean-core runtime goal. Goal v14 clean-core/runtime
// wording is stale in current-truth fields; historical docs may keep it only when
// explicitly marked historical.
const GOAL_V14_RUNTIME_STALE_PATTERNS = [
  { name: 'stale Goal v14 clean-core runtime', re: /\bGoal v14\s+clean-core/i },
  { name: 'stale Goal v14 runtime-equivalence', re: /\bGoal v14\s+runtime-equivalence/i },
  { name: 'stale Goal v14 runtime handoff', re: /\bGoal v14\s+runtime[- ]handoff/i },
  { name: 'stale Goal v14 runtime', re: /\bGoal v14\s+runtime\b/i },
  { name: 'stale Goal 14 clean-core/runtime', re: /\bGoal 14\s+(?:clean-core|runtime)/i }
];
const HISTORICAL_MARKER_RE = /\b(?:historical|history|superseded|retained historical|previous(?:ly)?|former(?:ly)?|earlier|legacy baseline|prior goal|original goal|before Goal v14)\b/i;

const CORE_FILES = [
  'verification/c4/gen-crosscutting-catalog.mjs',
  'verification/c4/reference-divergences.json',
  'verification/c4/conformance/model-corrections.json',
  'verification/c4/conformance/conformance-report.json',
  'verification/c4/conformance/blocking-rules.json',
  'verification/c4/conformance/divergence-crosswalk.json',
  'verification/c4/conformance/handoff-notes.md'
];

// Current-truth docs/artifacts scanned for stale wording (absent optional files are skipped).
const SCAN_FILES = [
  ...CORE_FILES,
  'README.md',
  'docs/testing/c4-regression-matrix.md',
  'verification/README.md',
  'verification/COVERAGE.md',
  'verification/c4/README.md',
  'verification/c4/gap-report.md',
  'verification/c4/reference-arbitration.md',
  'verification/c4/lean-assets.md',
  'verification/c4/refinement-audit.md',
  'verification/c4/refinement-rule-updates.json',
  'verification/c4/conformance/README.md',
  'verification/c4/conformance/handoff.md',
  'verification/c4/conformance/conformance-report.md',
  'verification/c4/conformance/mapping.md',
  'verification/c4/conformance/mapping.json'
];

// Only the DEC ids owned by PR-1 are pinned here; other DEC entries may be
// updated by later reference PRs (legitimate open/policy/follow-up wording is
// allowed as long as it has no stale PR/pending-until-conformance wording).
const OWNED_DECISIONS = {
  'DEC-12': 'D-08',
  'DEC-13': 'D-08',
  'DEC-18': 'D-01',
  'DEC-25': 'D-08',
  'DEC-26': 'D-01'
};

const FINAL_CORRECTION_IDS = ['D-01', 'D-08'];
// Fixture size only; the real run verifies blocking-rules.json <-> conformance-report
// consistency and PASS status, while the exact final count is pinned by the matrix
// baselineCounts drift guard (Goal v13 final: 75 rules after four blocking demotions (and fixture uses 75)).
const FIXTURE_BLOCKING_RULE_COUNT = 75;
const VALID_CROSSWALK_VERDICTS = new Set(['explained', 'new-finding', 'unsupported']);
const FORK_ISSUE_URL_RE = /^https:\/\/github\.com\/TON14\/L2Solo\/issues\/\d+$/;
const PENDING_STATUS_RE = /pending model correction/i;
const FOLLOW_UP_STATUS_RE = /follow-up|parity|verify/i;
const OPEN_STATUS_RE = /open/i;
const FINAL_STATUS_RE = /\bfinal\b/i;
const GOAL_V15_RE = /\bGoal v15\b/i;
const GOAL_V14_LEAN_RE = /\bGoal v14\b[^.;]{0,140}(?:Lean|lean|completeness)/;
const REFERENCE_PERFECT_RE = /reference-perfect/i;

function classifyDecisions(decisions) {
  const pending = decisions.filter((d) => d.doNotTreatAsFinal === true || PENDING_STATUS_RE.test(d.status || ''));
  const pendingIds = new Set(pending.map((d) => d.id));
  const followUp = decisions.filter((d) => !pendingIds.has(d.id) && FOLLOW_UP_STATUS_RE.test(d.status || ''));
  const followUpIds = new Set(followUp.map((d) => d.id));
  const open = decisions.filter((d) => !pendingIds.has(d.id) && !followUpIds.has(d.id) && OPEN_STATUS_RE.test(d.status || ''));
  return { pending, followUp, open };
}

function readJson(root, rel, errors) {
  const full = path.join(root, rel);
  if (!fs.existsSync(full)) {
    errors.push('missing required file: ' + rel);
    return null;
  }
  try {
    return JSON.parse(fs.readFileSync(full, 'utf8'));
  } catch (err) {
    errors.push(rel + ' is not valid JSON: ' + err.message);
    return null;
  }
}

function scanStaleText(root, rel, text, errors) {
  const lines = text.split(/\r?\n/);
  const headingStack = [];
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^#{1,6}\s+/.test(line)) { const m = line.match(/^(#{1,6})/); headingStack.length = m[1].length - 1; headingStack[m[1].length - 1] = line; }
    for (const pat of STALE_PATTERNS) {
      if (pat.re.test(line)) {
        errors.push(rel + ':' + (i + 1) + ' stale wording (' + pat.name + '): ' + line.trim().slice(0, 140));
      }
    }
    const historical = HISTORICAL_MARKER_RE.test(line) || headingStack.some((h) => h && HISTORICAL_MARKER_RE.test(h));
    if (!historical) {
      for (const pat of GOAL_V14_RUNTIME_STALE_PATTERNS) {
        if (pat.re.test(line)) {
          errors.push(rel + ':' + (i + 1) + ' stale wording (' + pat.name + '; Goal v15 is the runtime goal; Goal v14 wording allowed only in explicitly historical context): ' + line.trim().slice(0, 140));
        }
      }
    }
  }
}

function hasStalePattern(value) {
  return STALE_PATTERNS.some((pat) => pat.re.test(String(value || ''))) || GOAL_V14_RUNTIME_STALE_PATTERNS.some((pat) => pat.re.test(String(value || '')));
}

function sameSorted(a, b) {
  return JSON.stringify([...a].sort()) === JSON.stringify([...b].sort());
}

const ZERO_FIELDS = ['semanticUnresolved', 'referenceLimitations', 'dataGaps', 'openUnresolvedDivergences', 'referenceProofDebt', 'explicitCeiling', 'C4OutOfScope', 'mediumConfidenceOpen', 'modelSyncDebt'];
const LEAN_CLASSIFICATIONS = ['lean-model-complete', 'bridgeable-now', 'runtime-dependent-bridge', 'policy'];
const RTO_GROUP_COUNT = 10;
const RTO_RULE_ID_COUNT = 273;

function leanMatrixCounts(lc, errors) {
  const rows = lc && (Array.isArray(lc.rules) ? lc.rules : (Array.isArray(lc.rows) ? lc.rows : null));
  if (!rows) { errors.push('lean-completeness-matrix.json: rules/rows array missing'); return null; }
  if (rows.length !== 316) errors.push('lean-completeness-matrix.json: expected 316 classified rules; found ' + rows.length);
  const ids = new Set();
  const counts = Object.fromEntries(LEAN_CLASSIFICATIONS.map((k) => [k, 0]));
  let unbridgedBridgeableNow = 0;
  for (const row of rows) {
    const rid = row && (row.ruleId || row.id);
    const w = 'lean-completeness-matrix.json[' + (rid || '?') + ']';
    if (!row || typeof row !== 'object') { errors.push(w + ': row must be an object'); continue; }
    if (typeof rid !== 'string' || !rid) errors.push(w + ': missing ruleId');
    else if (ids.has(rid)) errors.push(w + ': duplicate ruleId');
    else ids.add(rid);
    const cls = row.classification;
    if (!LEAN_CLASSIFICATIONS.includes(cls)) errors.push(w + ': invalid classification ' + JSON.stringify(cls));
    else counts[cls] += 1;
    const reason = row.reason || row.rationale || row.explanation || '';
    if (typeof reason !== 'string' || !reason.trim()) errors.push(w + ': missing reason/rationale');
    if (cls === 'runtime-dependent-bridge') {
      const rtoId = row.rtoId || (row.rto && row.rto.id) || (Array.isArray(row.rtoIds) ? row.rtoIds[0] : null);
      if (typeof rtoId !== 'string' || !/^RTO-\d\d$/.test(rtoId)) errors.push(w + ': runtime-dependent-bridge must cite an RTO group');
    }
    if (cls === 'bridgeable-now') {
      const ev = row.bridgedNow === true || (row.bridge && row.bridge.existingBridge === true) || (typeof row.bridgeModule === 'string' && row.bridgeModule.trim()) || row.bridgeStatus === 'proven' || row.bridgeStatus === 'runtime-equivalence' || row.refinementStatus === 'proven' || row.refinementStatus === 'runtime-equivalence';
      if (!ev) { unbridgedBridgeableNow += 1; errors.push(w + ': bridgeable-now has no bridge evidence (unbridged bridgeable-now)'); }
    }
    if (cls === 'policy') {
      const pt = String(reason) + ' ' + String(row.policyRationale || '') + ' ' + String(row.policyReference || '');
      if (!/policy|L2Solo|configurable|extension|non-C4|product|simulation/i.test(pt)) errors.push(w + ': policy classification must cite policy rationale');
    }
    if (row.leanLayerStatus !== undefined && ['none', 'partial', 'unsupported'].includes(row.leanLayerStatus)) {
      if (cls === 'lean-model-complete') errors.push(w + ': lean-model-complete contradicts ' + row.leanLayerStatus + ' Lean layer');
      if (typeof reason !== 'string' || !reason.trim()) errors.push(w + ': none/partial/unsupported Lean layer must be explained with reason/RTO');
    }
  }
  if (ids.size !== 316) errors.push('lean-completeness-matrix.json: expected 316 unique rule ids; found ' + ids.size);
  const sum = Object.values(counts).reduce((a, b) => a + b, 0);
  if (sum !== 316) errors.push('lean-completeness-matrix.json: classification counts sum to ' + sum + ' (must be 316)');
  const explicit = (lc.counts && (lc.counts.classification || (typeof lc.counts.policy === 'number' ? lc.counts : null))) || lc.classification || (lc.summary && lc.summary.classificationCounts);
  if (explicit && typeof explicit === 'object') for (const k of LEAN_CLASSIFICATIONS) if (explicit[k] !== undefined && explicit[k] !== counts[k]) errors.push('lean-completeness-matrix.json: declared classification.' + k + '=' + JSON.stringify(explicit[k]) + ' disagrees with derived ' + counts[k]);
  if (lc.pureLeanGapsRemaining !== 0) errors.push('lean-completeness-matrix.json: pureLeanGapsRemaining must be 0; got ' + JSON.stringify(lc.pureLeanGapsRemaining));
  if (Array.isArray(lc.pureLeanGaps)) for (const g of lc.pureLeanGaps) if (!g || (g.closed !== true && g.status !== 'closed')) errors.push('lean-completeness-matrix.json: pureLeanGap ' + JSON.stringify(g && g.id) + ' is not closed');
  if (lc.p3Closed !== 3) errors.push('lean-completeness-matrix.json: p3Closed must be 3; got ' + JSON.stringify(lc.p3Closed));
  if (lc.fakeBridges !== 0) errors.push('lean-completeness-matrix.json: fakeBridges must be 0; got ' + JSON.stringify(lc.fakeBridges));
  if (lc.rtoCoverage && typeof lc.rtoCoverage === 'object') {
    const g = lc.rtoCoverage.rtoGroups !== undefined ? lc.rtoCoverage.rtoGroups : lc.rtoCoverage.groupCount;
    if (g !== undefined && g !== RTO_GROUP_COUNT) errors.push('lean-completeness-matrix.json: rtoCoverage.rtoGroups must be 10');
    if (lc.rtoCoverage.ruleIds !== undefined && lc.rtoCoverage.ruleIds !== RTO_RULE_ID_COUNT) errors.push('lean-completeness-matrix.json: rtoCoverage.ruleIds must be 273');
  }
  return { counts, ids, unbridgedBridgeableNow };
}

function handoffRuleSets(handoff, errors) {
  if (!handoff || typeof handoff !== 'object') { errors.push('lean-to-rust-handoff.json: root must be an object'); return null; }
  if (handoff.schemaVersion !== 1) errors.push('lean-to-rust-handoff.json: schemaVersion must be 1');
  if (handoff.schema !== 'c4-lean-to-rust-handoff/v1') errors.push('lean-to-rust-handoff.json: schema must be c4-lean-to-rust-handoff/v1');
  if (handoff.readyForGoalV15 !== true) errors.push('lean-to-rust-handoff.json: readyForGoalV15 must be true');
  if (handoff.readyForRuntime !== undefined && handoff.readyForRuntime !== true) errors.push('lean-to-rust-handoff.json: readyForRuntime must be true when present');
  const groups = Array.isArray(handoff.rtoGroups) ? handoff.rtoGroups : [];
  if (groups.length !== RTO_GROUP_COUNT) errors.push('lean-to-rust-handoff.json: rtoGroups must contain 10 RTO groups; got ' + groups.length);
  const groupIds = new Set();
  const union = new Set();
  for (const g of groups) {
    if (!g || typeof g !== 'object') { errors.push('lean-to-rust-handoff.json: invalid rtoGroup entry'); continue; }
    if (typeof g.id !== 'string' || !/^RTO-\d\d$/.test(g.id)) errors.push('lean-to-rust-handoff.json: invalid RTO group id ' + JSON.stringify(g.id));
    else if (groupIds.has(g.id)) errors.push('lean-to-rust-handoff.json: duplicate RTO group ' + g.id);
    else groupIds.add(g.id);
    if (!Array.isArray(g.ruleIds) || g.ruleIds.length === 0) { errors.push('lean-to-rust-handoff.json: group ' + g.id + ' ruleIds must be non-empty'); continue; }
    for (const rid of g.ruleIds) union.add(rid);
  }
  if (union.size !== RTO_RULE_ID_COUNT) errors.push('lean-to-rust-handoff.json: rtoGroups ruleIds union must be 273 unique ids; got ' + union.size);
  const top = Array.isArray(handoff.ruleIds) ? handoff.ruleIds : null;
  if (!top) errors.push('lean-to-rust-handoff.json: ruleIds must be an array');
  else {
    const set = new Set(top);
    if (top.length !== RTO_RULE_ID_COUNT || set.size !== RTO_RULE_ID_COUNT) errors.push('lean-to-rust-handoff.json: top-level ruleIds must be 273 unique ids; got ' + top.length + '/' + set.size);
    if (union.size === RTO_RULE_ID_COUNT && set.size === RTO_RULE_ID_COUNT && JSON.stringify([...set].sort()) !== JSON.stringify([...union].sort())) errors.push('lean-to-rust-handoff.json: top-level ruleIds set differs from rtoGroups union');
  }
  const rules = Array.isArray(handoff.rules) ? handoff.rules : [];
  if (rules.length !== RTO_RULE_ID_COUNT) errors.push('lean-to-rust-handoff.json: rules must contain 273 entries; got ' + rules.length);
  const ruleSet = new Set(rules.map((r) => r && r.ruleId).filter(Boolean));
  if (ruleSet.size !== RTO_RULE_ID_COUNT) errors.push('lean-to-rust-handoff.json: rules must contain 273 unique ruleIds; got ' + ruleSet.size);
  if (ruleSet.size === RTO_RULE_ID_COUNT && union.size === RTO_RULE_ID_COUNT && JSON.stringify([...ruleSet].sort()) !== JSON.stringify([...union].sort())) errors.push('lean-to-rust-handoff.json: rules ruleId set differs from rtoGroups union');
  if (handoff.counts && typeof handoff.counts === 'object') {
    if (handoff.counts.rtoGroups !== undefined && handoff.counts.rtoGroups !== RTO_GROUP_COUNT) errors.push('lean-to-rust-handoff.json: counts.rtoGroups must be 10');
    if (handoff.counts.ruleIds !== undefined && handoff.counts.ruleIds !== RTO_RULE_ID_COUNT) errors.push('lean-to-rust-handoff.json: counts.ruleIds must be 273');
    if (handoff.counts.uniqueRuleIds !== undefined && handoff.counts.uniqueRuleIds !== RTO_RULE_ID_COUNT) errors.push('lean-to-rust-handoff.json: counts.uniqueRuleIds must be 273');
  }
  return { groupIds, union, ruleSet };
}

function validateLeanCompletenessAndHandoff(root, errors) {
  const decisionsRel = 'verification/c4/runtime-target-decisions.json';
  const matrixRel = 'verification/c4/runtime-target-matrix.json';
  const lcRel = 'verification/c4/lean-completeness-matrix.json';
  const handoffRel = 'verification/c4/lean-to-rust-handoff.json';
  const decisions = readJson(root, decisionsRel, errors);
  const matrix = readJson(root, matrixRel, errors);
  let lc = null, handoff = null;
  if (!fs.existsSync(path.join(root, lcRel))) errors.push('missing required file: ' + lcRel + ' (Goal v14 Lean completeness matrix)');
  else lc = readJson(root, lcRel, errors);
  if (!fs.existsSync(path.join(root, handoffRel))) errors.push('missing required file: ' + handoffRel + ' (Goal v15 Lean-to-Rust handoff pack)');
  else handoff = readJson(root, handoffRel, errors);
  const lcInfo = lc ? leanMatrixCounts(lc, errors) : null;
  const hInfo = handoff ? handoffRuleSets(handoff, errors) : null;
  const expRtoGroups = decisions && Array.isArray(decisions.runtimeEquivalenceObligations) ? decisions.runtimeEquivalenceObligations : [];
  const expRtoIds = new Set(expRtoGroups.flatMap((o) => (o && Array.isArray(o.ruleIds) ? o.ruleIds : [])));
  if (decisions) {
    if (decisions.readyForGoalV14 !== true) errors.push(decisionsRel + ': readyForGoalV14 must be true (Lean-completeness readiness)');
    if (decisions.readyForGoalV15 !== true) errors.push(decisionsRel + ': readyForGoalV15 must be true (Goal v15 runtime readiness)');
    if (!decisions.leanCompleteness || typeof decisions.leanCompleteness !== 'object') errors.push(decisionsRel + ': leanCompleteness must be present');
    else {
      const dlc = decisions.leanCompleteness;
      if (!['lean-complete', 'lean-maximal'].includes(dlc.status)) errors.push(decisionsRel + ': leanCompleteness.status must be lean-complete or lean-maximal; got ' + JSON.stringify(dlc.status));
      if (dlc.readyForGoalV15 !== true) errors.push(decisionsRel + ': leanCompleteness.readyForGoalV15 must be true');
      if (dlc.totalRules !== 316) errors.push(decisionsRel + ': leanCompleteness.totalRules must be 316');
      if (dlc.pureLeanGapsRemaining !== 0) errors.push(decisionsRel + ': leanCompleteness.pureLeanGapsRemaining must be 0');
      if (dlc.p3Closed !== 3) errors.push(decisionsRel + ': leanCompleteness.p3Closed must be 3');
      if (dlc.fakeBridges !== 0) errors.push(decisionsRel + ': leanCompleteness.fakeBridges must be 0');
      if (dlc.rtoGroups !== 10) errors.push(decisionsRel + ': leanCompleteness.rtoGroups must be 10');
      if (dlc.rtoRuleIds !== 273) errors.push(decisionsRel + ': leanCompleteness.rtoRuleIds must be 273');
      if (dlc.unbridgedBridgeableNow !== 0) errors.push(decisionsRel + ': leanCompleteness.unbridgedBridgeableNow must be 0');
      if (lcInfo && dlc.classification && typeof dlc.classification === 'object') {
        for (const k of LEAN_CLASSIFICATIONS) if (dlc.classification[k] !== lcInfo.counts[k]) errors.push(decisionsRel + ': leanCompleteness.classification.' + k + '=' + JSON.stringify(dlc.classification[k]) + ' disagrees with lean-completeness-matrix derived ' + lcInfo.counts[k]);
      }
      if (lcInfo && dlc.totalRules !== 316) errors.push(decisionsRel + ': leanCompleteness.totalRules drift');
    }
    if (expRtoGroups.length !== RTO_GROUP_COUNT) errors.push(decisionsRel + ': runtimeEquivalenceObligations must contain 10 RTO groups; found ' + expRtoGroups.length);
    if (expRtoIds.size !== RTO_RULE_ID_COUNT) errors.push(decisionsRel + ': runtimeEquivalenceObligations must cover 273 unique rule ids; found ' + expRtoIds.size);
    for (const f of ZERO_FIELDS) if (typeof decisions[f] !== 'number' || decisions[f] !== 0) errors.push(decisionsRel + ': ' + f + ' must be numeric 0; got ' + JSON.stringify(decisions[f]));
    if (decisions.status !== 'reference-perfect') errors.push(decisionsRel + ': status must be reference-perfect');
    if (decisions.readyForRuntime !== true) errors.push(decisionsRel + ': readyForRuntime must be true');
  }
  if (matrix) {
    if (matrix.readyForGoalV14 !== true) errors.push(matrixRel + ': readyForGoalV14 must be true');
    if (matrix.readyForGoalV15 !== true) errors.push(matrixRel + ': readyForGoalV15 must be true');
    if (matrix.status !== 'reference-perfect') errors.push(matrixRel + ': status must be reference-perfect');
    for (const f of ZERO_FIELDS) if (typeof matrix[f] !== 'number' || matrix[f] !== 0) errors.push(matrixRel + ': ' + f + ' must be numeric 0; got ' + JSON.stringify(matrix[f]));
    if (!matrix.leanCompleteness || typeof matrix.leanCompleteness !== 'object') errors.push(matrixRel + ': leanCompleteness must be present');
    else if (decisions && decisions.leanCompleteness && JSON.stringify(matrix.leanCompleteness) !== JSON.stringify(decisions.leanCompleteness)) errors.push(matrixRel + ': leanCompleteness differs from decisions.leanCompleteness');
    if (matrix.rules && Array.isArray(matrix.rules)) {
      const rh = matrix.rules.filter((r) => r && r.status === 'runtime-handoff').map((r) => r.ruleId);
      if (hInfo) for (const rid of rh) if (!hInfo.union.has(rid)) errors.push('lean-to-rust-handoff.json: runtime-handoff rule ' + rid + ' not covered by RTO groups');
    }
  }
  if (hInfo && expRtoIds.size === RTO_RULE_ID_COUNT) {
    for (const id of expRtoIds) if (!hInfo.union.has(id)) errors.push('lean-to-rust-handoff.json: missing RTO rule id ' + id + ' from decisions');
    for (const id of hInfo.union) if (!expRtoIds.has(id)) errors.push('lean-to-rust-handoff.json: extra RTO rule id ' + id + ' not in decisions');
    for (const o of expRtoGroups) if (o && o.id && !hInfo.groupIds.has(o.id)) errors.push('lean-to-rust-handoff.json: missing RTO group ' + o.id);
    for (const g of hInfo.groupIds) if (!expRtoGroups.some((o) => o && o.id === g)) errors.push('lean-to-rust-handoff.json: extra RTO group ' + g);
  }
  if (decisions && decisions.leanCompleteness && decisions.leanCompleteness.readyForGoalV15 !== true) errors.push('readyForGoalV15 gate: decisions.leanCompleteness.readyForGoalV15 must be true');
  if (lcInfo) {
    if (lcInfo.unbridgedBridgeableNow !== 0) errors.push('readyForGoalV15 gate: ' + lcInfo.unbridgedBridgeableNow + ' unbridged bridgeable-now rule(s) remain');
    if (decisions && decisions.leanCompleteness && decisions.leanCompleteness.unbridgedBridgeableNow !== undefined && decisions.leanCompleteness.unbridgedBridgeableNow !== lcInfo.unbridgedBridgeableNow) errors.push('readyForGoalV15 gate: decisions unbridgedBridgeableNow disagrees with lean-completeness-matrix');
  }
  if (decisions && decisions.readyForGoalV15 !== true) errors.push('readyForGoalV15 gate: not ready (decisions.readyForGoalV15 false)');
  if (matrix && matrix.readyForGoalV15 !== true) errors.push('readyForGoalV15 gate: not ready (matrix.readyForGoalV15 false)');
  if (!handoff) errors.push('readyForGoalV15 gate: handoff pack missing');
  if (!lc) errors.push('readyForGoalV15 gate: lean-completeness-matrix missing');
}

function runCheck(root) {
  const errors = [];
  const notes = [];

  // 1. Stale wording scan over current-truth files.
  for (const rel of SCAN_FILES) {
    const full = path.join(root, rel);
    if (!fs.existsSync(full)) {
      if (CORE_FILES.includes(rel)) errors.push('missing required file: ' + rel);
      continue;
    }
    scanStaleText(root, rel, fs.readFileSync(full, 'utf8'), errors);
  }

  // 2. DEC register current statuses (via generated reference-divergences.json).
  const divergences = readJson(root, 'verification/c4/reference-divergences.json', errors);
  if (divergences) {
    const decisions = Array.isArray(divergences.decisionRegister) ? divergences.decisionRegister : [];
    if (decisions.length !== 29) errors.push('reference-divergences.json decisionRegister must contain 29 decisions (DEC-1..DEC-29), found ' + decisions.length);
    const byId = new Map(decisions.map((d) => [d.id, d]));
    for (let n = 1; n <= 29; n += 1) {
      if (!byId.has('DEC-' + n)) errors.push('reference-divergences.json decisionRegister missing DEC-' + n);
    }
    for (const [decId, modelDec] of Object.entries(OWNED_DECISIONS)) {
      const entry = byId.get(decId);
      if (!entry) continue;
      if (hasStalePattern(entry.status) || hasStalePattern(entry.topic)) {
        errors.push(decId + ' status/topic still contains stale PR/pending wording');
      }
      if (!/final in conformance/i.test(entry.status || '')) {
        errors.push(decId + ' status must state final in conformance (' + modelDec + ' final; current truth)');
      }
      if (!/pending count 0/i.test(entry.status || '')) {
        errors.push(decId + ' status must state pending count 0 (model correction finalized)');
      }
      if (!/(?:frozen runtime|clean-core)/i.test(entry.status || '')) {
        errors.push(decId + ' status must record the frozen-runtime/clean-core handoff (current-vs-frozen consistency)');
      }
      if (!GOAL_V15_RE.test(entry.status || '')) {
        errors.push(decId + ' status must name the Goal v15 one-pass clean-core runtime handoff (Goal v14 Lean-complete reference-perfect)');
      }
    }
    const DEC_BAD = [/blocking 79|79-rule/i, /exchange > ?50|above 50 exchange/i, /Goal v13 runtime|Goal v13 data\/runtime|Goal v13 clean-core/i, /Goal v14\s+(?:clean-core|runtime)|Goal 14\s+(?:clean-core|runtime)/i, /\blimitations?\b|data-handoff|proof[- ]debt/i];
    for (const entry of decisions) {
      if (!GOAL_V15_RE.test(entry.status || '')) errors.push((entry.id || 'DEC') + ' status must name the Goal v15 one-pass clean-core runtime handoff');
      for (const re of DEC_BAD) { if (re.test((entry.status || '') + ' ' + (entry.topic || ''))) { errors.push((entry.id || 'DEC') + ' status/topic contains stale/forbidden current wording (' + re + ')'); break; } }
    }
    if (divergences.counts) {
      if (divergences.counts.decisions !== undefined && divergences.counts.decisions !== decisions.length) {
        errors.push('reference-divergences.json counts.decisions disagrees with decisionRegister length');
      }
      if (Array.isArray(divergences.divergences) && divergences.counts.divergences !== divergences.divergences.length) {
        errors.push('reference-divergences.json counts.divergences disagrees with divergences length');
      }
    }
    notes.push('DEC register: 29 decisions; DEC-12/13/18/25/26 final/current with Goal v15 one-pass clean-core runtime handoff');
  }

  // 3. model-corrections.json: data-driven final/pending/follow-up/open buckets + ruleIndex.
  const modelCorrections = readJson(root, 'verification/c4/conformance/model-corrections.json', errors);
  let mcDecisions = [];
  let mcClass = { pending: [], followUp: [], open: [] };
  if (modelCorrections) {
    if (hasStalePattern(modelCorrections.baselineNote || '')) errors.push('model-corrections.json baselineNote contains stale wording');
    if (!REFERENCE_PERFECT_RE.test(modelCorrections.baselineNote || '')) errors.push('model-corrections.json baselineNote must state reference-perfect');
    if (!GOAL_V14_LEAN_RE.test(modelCorrections.baselineNote || '')) errors.push('model-corrections.json baselineNote must state the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization baseline');
    if (!GOAL_V15_RE.test(modelCorrections.baselineNote || '')) errors.push('model-corrections.json baselineNote must state the Goal v15 one-pass clean-core runtime handoff');
    mcDecisions = Array.isArray(modelCorrections.decisions) ? modelCorrections.decisions : [];
    const byId = new Map(mcDecisions.map((d) => [d.id, d]));
    for (const id of FINAL_CORRECTION_IDS) {
      const d = byId.get(id);
      if (!d) { errors.push('model-corrections.json missing ' + id); continue; }
      if (d.doNotTreatAsFinal !== false) errors.push(id + ' must have doNotTreatAsFinal=false (final in conformance)');
      if (!/final/i.test(d.status || '')) errors.push(id + ' status must state final');
      if (PENDING_STATUS_RE.test(d.status || '') || hasStalePattern(d.status) || hasStalePattern(d.summary)) {
        errors.push(id + ' still contains stale pending/PR wording');
      }
      if (!/(?:frozen runtime|clean-core)/i.test(d.summary || '')) {
        errors.push(id + ' summary must keep frozen-runtime/clean-core follow-up wording');
      }
      if (!GOAL_V15_RE.test(d.summary || '')) {
        errors.push(id + ' summary must name the Goal v15 one-pass clean-core runtime handoff');
      }
    }
    mcClass = classifyDecisions(mcDecisions);
    for (const d of mcDecisions) {
      if (/\blimitations?\b|data-handoff|\bformal proof debt\b|\bproof[- ]debt\b|\bGoal v12\b/i.test((d.status || '') + ' ' + (d.summary || ''))) errors.push((d.id || 'model correction') + ' status/summary contains stale limitation/data-handoff/proof-debt/Goal v12 wording');
      if (!GOAL_V15_RE.test((d.status || '') + ' ' + (d.summary || ''))) errors.push((d.id || 'model correction') + ' status/summary must name the Goal v15 one-pass clean-core runtime handoff');
    }
    if (mcClass.pending.length > 0) errors.push('model-corrections.json pending model corrections must be none in reference-perfect; found ' + mcClass.pending.map((d) => d.id).join('/'));
    if (mcClass.followUp.length > 0) errors.push('model-corrections.json follow-up decisions must be none in reference-perfect; found ' + mcClass.followUp.map((d) => d.id).join('/'));
    if (mcClass.open.length > 0) errors.push('model-corrections.json open decisions must be none in reference-perfect; found ' + mcClass.open.map((d) => d.id).join('/'));
    for (const d of mcDecisions) {
      const isPendingFlag = d.doNotTreatAsFinal === true;
      const isPendingStatus = PENDING_STATUS_RE.test(d.status || '');
      if (isPendingFlag !== isPendingStatus) {
        errors.push(d.id + ' has doNotTreatAsFinal=' + isPendingFlag + ' but pending-model-correction status=' + isPendingStatus + ' (must agree)');
      }
      // Final decisions must not carry pending wording.
      if (FINAL_STATUS_RE.test(d.status || '') && (isPendingFlag || isPendingStatus)) {
        errors.push(d.id + ' is marked final but still carries pending-model-correction wording');
      }
      if (hasStalePattern(d.status) || hasStalePattern(d.summary)) {
      errors.push(d.id + ' status/summary contains stale PR/pending/Goal-v12/13/Goal-v14-runtime/readyForGoalV13 wording');
      }
    }
    // ruleIndex <-> decisions consistency.
    const ruleIndex = modelCorrections.ruleIndex && typeof modelCorrections.ruleIndex === 'object' ? modelCorrections.ruleIndex : {};
    for (const d of mcDecisions) {
      for (const ruleId of Array.isArray(d.rules) ? d.rules : []) {
        const entries = ruleIndex[ruleId] || [];
        const match = entries.find((e) => e.id === d.id);
        if (!match) {
          errors.push('model-corrections.json ruleIndex missing ' + ruleId + ' -> ' + d.id);
          continue;
        }
        if (match.status !== d.status || Boolean(match.doNotTreatAsFinal) !== Boolean(d.doNotTreatAsFinal)) {
          errors.push('model-corrections.json ruleIndex entry ' + ruleId + ' -> ' + d.id + ' disagrees with decision status/flags');
        }
      }
    }
    for (const [ruleId, entries] of Object.entries(ruleIndex)) {
      if (!Array.isArray(entries) || entries.length === 0) {
        errors.push('model-corrections.json ruleIndex entry ' + ruleId + ' must be a non-empty array');
        continue;
      }
      for (const e of entries) {
        const d = byId.get(e.id);
        if (!d) {
          errors.push('model-corrections.json ruleIndex references unknown decision ' + e.id + ' for rule ' + ruleId);
          continue;
        }
        if (!Array.isArray(d.rules) || !d.rules.includes(ruleId)) {
          errors.push('model-corrections.json ruleIndex lists rule ' + ruleId + ' under ' + e.id + ' but decision.rules does not include it');
        }
        if (e.status !== d.status || Boolean(e.doNotTreatAsFinal) !== Boolean(d.doNotTreatAsFinal)) {
          errors.push('model-corrections.json ruleIndex entry ' + ruleId + ' -> ' + e.id + ' disagrees with decision status/flags');
        }
      }
    }
    notes.push('model corrections: pending=' + (mcClass.pending.map((d) => d.id).join('/') || 'none') + ', follow-up=' + (mcClass.followUp.map((d) => d.id).join('/') || 'none') + ', open=' + (mcClass.open.map((d) => d.id).join('/') || 'none') + ' (all none), ruleIndex consistent');
  }

  // 4. blocking-rules.json + conformance-report.json consistency.
  const REG_BAD = [/\blimitations?\b/i, /\bdata[- ]gaps?\b/i, /\bproof[- ]debt\b/i, /\bformalProofDebt\b/i, /blocking 79|79-rule/i, /above 50 exchange|exchange > ?50/i, /not asserted as a documented divergence/i, /recorded (?:as a )?(?:provenance |metadata |implementation |retail )?limitation/i, /recorded limitations/i, /\bunconfirmed\b/i, /\bopen[- ]divergences?\b/i, /\bGoal (?:v)?1[23]\b/i, /Goal v13 runtime|Goal v13 data\/runtime/i, /Goal v14\s+(?:clean-core|runtime)|Goal 14\s+(?:clean-core|runtime)/i, /not part of[^.]{0,70}Goal v13|no Goal v13/i];
  const collectStrings = (value, prefix, out) => {
    if (typeof value === 'string') { out.push([prefix, value]); return; }
    if (Array.isArray(value)) { value.forEach((v, i) => collectStrings(v, prefix + '[' + i + ']', out)); return; }
    if (value && typeof value === 'object') for (const [k, v] of Object.entries(value)) collectStrings(v, prefix ? prefix + '.' + k : k, out);
  };
  const scanStrings = (label, strings, patterns) => {
    for (const [where, text] of strings) {
      for (const re of patterns) { if (re.test(text)) { errors.push(label + ' ' + where + ' contains stale/forbidden current wording (' + re + ')'); break; } }
    }
  };
  const registryPath = path.join(root, 'verification/c4/rule-registry.json');
  if (fs.existsSync(registryPath)) {
    const reg = readJson(root, 'verification/c4/rule-registry.json', errors);
    if (reg && Array.isArray(reg.rules)) {
      for (const rule of reg.rules) {
        const strings = [];
        collectStrings(rule, rule.id || 'rule', strings);
        scanStrings('rule-registry.json', strings, REG_BAD);
      }
    }
  }
  const coveragePath = path.join(root, 'verification/c4/coverage-matrix.json');
  if (fs.existsSync(coveragePath)) {
    const cov = readJson(root, 'verification/c4/coverage-matrix.json', errors);
    if (cov && Array.isArray(cov.rows)) {
      const COV_STALE = [/\b547 citations\b/i, /\b91 open-gap\b/i, /\b28 data-verified\b/i, /\b51 modeled-invariant\b/i, /\b7,385\b|\b7385\b/, /\b7,399\b|\b7399\b/, /\b5,045\b|\b5045 audits\b/, /\b68 audits\b/i];
      for (const row of cov.rows) {
        const strings = [];
        collectStrings(row, row.rowId || row.ruleId || 'row', strings);
        scanStrings('coverage-matrix.json', strings, REG_BAD.concat(COV_STALE));
      }
    }
  }

  const blockingRules = readJson(root, 'verification/c4/conformance/blocking-rules.json', errors);
  let blockingList = [];
  if (blockingRules) {
    blockingList = Array.isArray(blockingRules.rules) ? blockingRules.rules : [];
    if (blockingList.length === 0) errors.push('blocking-rules.json must contain at least one rule');
    const sortedUnique = [...new Set(blockingList)].sort();
    if (JSON.stringify(sortedUnique) !== JSON.stringify(blockingList)) {
      errors.push('blocking-rules.json rules must be sorted and unique');
    }
    if (hasStalePattern(blockingRules.note || '')) errors.push('blocking-rules.json note contains stale PR/pending wording');
  }

  const report = readJson(root, 'verification/c4/conformance/conformance-report.json', errors);
  const cw = readJson(root, 'verification/c4/conformance/divergence-crosswalk.json', errors);
  if (cw && cw.rules && typeof cw.rules === 'object') {
    const CW_BAD = [/blocking 79|79-rule/i, /exchange > ?50|above 50 exchange/i, /Goal v13 runtime|Goal v13 clean-core/i, /Goal v14\s+(?:clean-core|runtime)|Goal 14\s+(?:clean-core|runtime)/i, /\blimitations?\b|data-handoff|proof[- ]debt/i];
    for (const [rid, entry] of Object.entries(cw.rules)) {
      const strings = []; collectStrings(entry, rid, strings); scanStrings('divergence-crosswalk.json', strings, CW_BAD);
    }
  }
  if (report) {
    const REPORT_BAD = [/blocking 79|79-rule/i, /exchange > ?50|above 50 exchange/i, /Goal v13 runtime|Goal v13 clean-core/i, /Goal v14\s+(?:clean-core|runtime)|Goal 14\s+(?:clean-core|runtime)/i, /\b547 citations\b/i, /\b91 open-gap\b/i, /\b28 data-verified\b/i, /\b51 modeled-invariant\b/i];
    const raw = JSON.stringify(report);
    for (const re of REPORT_BAD) { if (re.test(raw)) errors.push('conformance-report.json contains stale/forbidden current wording (' + re + ')'); }
  }
  if (report) {
    const mc = report.modelCorrections || {};
    if (mc.present !== true) errors.push('conformance-report.json must embed model-corrections metadata');
    if (hasStalePattern(mc.baselineNote || '')) errors.push('conformance-report.json modelCorrections.baselineNote contains stale wording');
    if (!REFERENCE_PERFECT_RE.test(mc.baselineNote || '')) errors.push('conformance-report.json modelCorrections.baselineNote must state reference-perfect');
    if (!GOAL_V14_LEAN_RE.test(mc.baselineNote || '')) errors.push('conformance-report.json modelCorrections.baselineNote must state the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization baseline');
    if (!GOAL_V15_RE.test(mc.baselineNote || '')) errors.push('conformance-report.json modelCorrections.baselineNote must state the Goal v15 one-pass clean-core runtime handoff');
    if (Array.isArray(report.warnings) && report.warnings.length > 0) {
      errors.push('conformance-report.json has warnings: ' + JSON.stringify(report.warnings).slice(0, 200));
    }
    // Report decisions must mirror model-corrections.json exactly (status/flags).
    const reportDecisions = Array.isArray(mc.decisions) ? mc.decisions : [];
    if (reportDecisions.length !== mcDecisions.length) {
      errors.push('conformance-report.json modelCorrections decisions count (' + reportDecisions.length + ') != model-corrections.json (' + mcDecisions.length + ')');
    } else {
      const reportById = new Map(reportDecisions.map((d) => [d.id, d]));
      for (const d of mcDecisions) {
        const r = reportById.get(d.id);
        if (!r) { errors.push('conformance-report.json missing model-correction decision ' + d.id); continue; }
        if (r.status !== d.status || Boolean(r.doNotTreatAsFinal) !== Boolean(d.doNotTreatAsFinal)) {
          errors.push('conformance-report.json decision ' + d.id + ' status/flags drift from model-corrections.json');
        }
      }
    }
    // Pending/follow-up/open buckets are data-driven and must match derived classification.
    const pending = mc.pendingModelCorrection || {};
    const expectedPendingIds = mcClass.pending.map((d) => d.id);
    if (pending.count !== expectedPendingIds.length) {
      errors.push('conformance-report.json pendingModelCorrection.count (' + pending.count + ') != derived pending decisions (' + expectedPendingIds.length + ')');
    }
    if (!sameSorted(pending.decisionIds || [], expectedPendingIds)) {
      errors.push('conformance-report.json pendingModelCorrection.decisionIds drift from model-corrections.json: ' + JSON.stringify(pending.decisionIds || []));
    }
    const expectedFollowUp = mcClass.followUp.map((d) => d.id);
    if (!sameSorted(mc.followUp?.decisionIds || [], expectedFollowUp)) {
      errors.push('conformance-report.json followUp decision ids drift from derived classification: expected ' + JSON.stringify(expectedFollowUp) + ', found ' + JSON.stringify(mc.followUp?.decisionIds || []));
    }
    const expectedOpen = mcClass.open.map((d) => d.id);
    if (!sameSorted(mc.open?.decisionIds || [], expectedOpen)) {
      errors.push('conformance-report.json open decision ids drift from derived classification: expected ' + JSON.stringify(expectedOpen) + ', found ' + JSON.stringify(mc.open?.decisionIds || []));
    }
    for (const id of FINAL_CORRECTION_IDS) {
      const d = reportDecisions.find((x) => x.id === id);
      if (!d || d.doNotTreatAsFinal !== false || !/final/i.test(d.status || '')) {
        errors.push('conformance-report.json must carry ' + id + ' as final (doNotTreatAsFinal=false)');
      }
    }

    const blocking = report.blocking || {};
    if (blocking.status !== 'pass') errors.push('conformance-report.json blocking.status is not pass');
    if (blocking.existingTestsPass !== true) errors.push('conformance-report.json existingTestsPass is not true');
    if (Array.isArray(blocking.violations) && blocking.violations.length > 0) {
      errors.push('conformance-report.json has blocking violations: ' + blocking.violations.length);
    }
    const configuredIds = blocking.ruleIds || [];
    if (configuredIds.length !== blockingList.length || (blocking.rules || []).length !== blockingList.length) {
      errors.push('conformance-report.json blocking set must match blocking-rules.json (' + blockingList.length + ' rules; found ' + configuredIds.length + '/' + (blocking.rules || []).length + ')');
    }
    if (JSON.stringify(configuredIds) !== JSON.stringify(blockingList)) {
      errors.push('conformance-report.json blocking ruleIds do not match blocking-rules.json');
    }
    notes.push('blocking: ' + configuredIds.length + ' rules, status=' + blocking.status + ', existing tests=' + blocking.existingTestsPass);
  }

  // 5. Crosswalk <-> report consistency and current-vs-frozen runtime-lag explanation.
  if (cw && report) {
    const cwRules = cw.rules && typeof cw.rules === 'object' ? cw.rules : {};
    const reportEntries = Array.isArray(report.divergenceCrosswalk?.entries) ? report.divergenceCrosswalk.entries : [];
    const reportEntryByRule = new Map(reportEntries.map((e) => [e.ruleId, e]));
    if (report.divergenceCrosswalk?.present !== true) errors.push('conformance-report.json must embed divergence-crosswalk data');
    const unapplied = report.divergenceCrosswalk?.unappliedRuleIds || [];
    if (unapplied.length > 0) errors.push('conformance-report.json has unapplied divergence-crosswalk rules: ' + unapplied.join(', '));
    const reportRules = new Map((report.rules || []).map((r) => [r.ruleId, r]));
    const documentedIds = new Set((report.mismatchAnalysis?.documented || []).map((d) => d.ruleId || d.id));
    const newFindingIds = new Set((report.mismatchAnalysis?.newFindings || []).map((d) => d.ruleId || d.id));
    const cwKeys = Object.keys(cwRules);
    for (const ruleId of cwKeys) {
      const entry = cwRules[ruleId];
      if (!entry || !VALID_CROSSWALK_VERDICTS.has(entry.verdict)) {
        errors.push('divergence-crosswalk.json entry ' + ruleId + ' has invalid verdict: ' + JSON.stringify(entry?.verdict));
        continue;
      }
      if (!String(entry.note || '').trim()) errors.push('divergence-crosswalk.json entry ' + ruleId + ' is missing a note');
      if (entry.issue && !FORK_ISSUE_URL_RE.test(entry.issue)) {
        errors.push('divergence-crosswalk.json entry ' + ruleId + ' issue must be a public fork issue URL: ' + entry.issue);
      }
      const repEntry = reportEntryByRule.get(ruleId);
      if (!repEntry) {
        errors.push('conformance-report.json divergenceCrosswalk is missing crosswalk entry ' + ruleId);
        continue;
      }
      if (repEntry.verdict !== entry.verdict) errors.push('conformance-report.json crosswalk verdict drift for ' + ruleId);
      if (repEntry.applied !== true) errors.push('conformance-report.json crosswalk entry ' + ruleId + ' must be applied=true');
      const rule = reportRules.get(ruleId);
      if (!rule) { errors.push('conformance-report.json rules missing crosswalk rule ' + ruleId); continue; }
      if (rule.divergenceAssessment && rule.divergenceAssessment.crosswalkApplied !== true) {
        errors.push('report rule ' + ruleId + ' divergenceAssessment.crosswalkApplied must be true');
      }
      if (rule.status === 'fail') {
        if (entry.verdict === 'explained' && !documentedIds.has(ruleId)) {
          errors.push('crosswalk ' + ruleId + ' is explained but missing from mismatchAnalysis.documented');
        }
        if (entry.verdict === 'new-finding' && !newFindingIds.has(ruleId)) {
          errors.push('crosswalk ' + ruleId + ' is new-finding but missing from mismatchAnalysis.newFindings');
        }
        if (entry.verdict === 'unsupported') {
          errors.push('crosswalk ' + ruleId + ' is unsupported but report rule status is fail (adapter limitation mismatch)');
        }
      } else if (rule.status === 'unsupported') {
        // Adapter limitations are not mismatch findings: an explained/new-finding
        // crosswalk verdict on an unsupported rule does not require documented/newFinding
        // membership (documented limitation); the unsupported verdict remains standard.
      } else if (entry.verdict === 'explained' || entry.verdict === 'new-finding') {
        errors.push('crosswalk ' + ruleId + ' is ' + entry.verdict + ' but report rule status is ' + rule.status);
      }
    }
    for (const e of reportEntries) {
      if (!cwKeys.includes(e.ruleId)) errors.push('conformance-report.json crosswalk entry has no source in divergence-crosswalk.json: ' + e.ruleId);
    }
    // Runtime-lag rules are derived from the crosswalk (explained + public issue link),
    // never a hardcoded rule list/count: later reference PRs may add more explained entries.
    const runtimeLag = Object.entries(cwRules).filter(([, v]) => v.verdict === 'explained' && v.issue);
    if (runtimeLag.length === 0) {
      errors.push('divergence-crosswalk.json has no explained runtime-lag entries with a public issue link (frozen-runtime divergences must stay recorded)');
    }
    for (const [ruleId, entry] of runtimeLag) {
      if (!FORK_ISSUE_URL_RE.test(entry.issue)) {
        errors.push('runtime-lag crosswalk entry ' + ruleId + ' must keep a public fork issue link');
      }
      const repEntry = reportEntryByRule.get(ruleId);
      if (!repEntry || repEntry.applied !== true) {
        errors.push('runtime-lag crosswalk entry ' + ruleId + ' must be applied in the conformance report');
      }
      const rule = reportRules.get(ruleId);
      // Adapter-limited (unsupported) rules are not mismatch findings, so documented
      // membership is required only for failing mismatch rules.
      if (rule && rule.status === 'fail' && !documentedIds.has(ruleId)) {
        errors.push('runtime-lag crosswalk entry ' + ruleId + ' must stay in mismatchAnalysis.documented (current-vs-frozen consistency)');
      }
    }
    notes.push('crosswalk: ' + cwKeys.length + ' entries; ' + runtimeLag.length + ' explained runtime-lag rules derived from crosswalk; unapplied=0');
  }

  // 6. Current-truth handoff header must not regress to pending wording.
  const handoffNotesPath = path.join(root, 'verification/c4/conformance/handoff-notes.md');
  if (fs.existsSync(handoffNotesPath)) {
    const notesText = fs.readFileSync(handoffNotesPath, 'utf8');
    const header = notesText.split('## Conformance baseline notes')[0];
    const currentBlock = header.split(/\n>\s*\n/)[0];
    if (!/D-01\/D-08\s+(?:are\s+)?final in conformance/i.test(currentBlock)) {
      errors.push('handoff-notes.md current header must state D-01/D-08 final in conformance');
    }
    if (!/pending count 0/i.test(currentBlock)) {
      errors.push('handoff-notes.md current header must state pending count 0');
    }
    if (!REFERENCE_PERFECT_RE.test(currentBlock)) errors.push('handoff-notes.md current header must state status reference-perfect');
    if (!GOAL_V14_LEAN_RE.test(currentBlock)) errors.push('handoff-notes.md current header must state the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization baseline');
    if (!/\breadyForGoalV14:\s*true\b/i.test(currentBlock)) errors.push('handoff-notes.md current header must state readyForGoalV14: true');
    if (!/\breadyForGoalV15:\s*true\b/i.test(currentBlock)) errors.push('handoff-notes.md current header must state readyForGoalV15: true');
    if (!GOAL_V15_RE.test(currentBlock)) errors.push('handoff-notes.md current header must state the Goal v15 one-pass clean-core runtime handoff');
    if (hasStalePattern(header)) errors.push('handoff-notes.md current header contains stale PR/pending/Goal-v12-13/Goal-v14-runtime/readyForGoalV13 wording');
  }

  // 7. Goal v14 Lean completeness + Goal v15 handoff pack readiness.
  validateLeanCompletenessAndHandoff(root, errors);

  // 7. Current runtime wording must be Goal v15, not Goal v14 (Lean comments, data-audit, vectors, generated/current artifacts).
  const GOAL14_RUNTIME_STALE = /\bGoal v14\s+(?:clean-core|runtime|runtime-equivalence|data-import)/i;
  const staleRuntimeHits = [];
  const scanStaleFile = (rel) => {
    const full = path.join(root, rel);
    if (!fs.existsSync(full) || !fs.statSync(full).isFile()) return;
    if (GOAL14_RUNTIME_STALE.test(fs.readFileSync(full, 'utf8'))) staleRuntimeHits.push(rel);
  };
  const walkLean = (relDir) => {
    const full = path.join(root, relDir);
    if (!fs.existsSync(full)) return;
    for (const ent of fs.readdirSync(full, { withFileTypes: true })) {
      const rel = relDir + '/' + ent.name;
      if (ent.isDirectory()) walkLean(rel); else if (ent.name.endsWith('.lean')) scanStaleFile(rel);
    }
  };
  walkLean('crates/l2-c4-spec-lean/C4Spec');
  walkLean('crates/l2-c4-refinement-lean/C4Refinement');
  scanStaleFile('crates/l2-c4-refinement-lean/C4Refinement.lean');
  for (const rel of [
    'verification/c4/rule-registry.json', 'verification/c4/reference-divergences.json', 'verification/c4/coverage-matrix.json',
    'verification/c4/lean-depth-matrix.json', 'verification/c4/lean-assets.md', 'verification/c4/refinement-audit.md',
    'verification/c4/gap-report.md', 'verification/c4/reference-arbitration.md', 'verification/c4/citations.json',
    'verification/c4/gen-oracle-vectors.mjs', 'verification/c4/gen-d67-vectors.mjs', 'verification/c4/gen-crosscutting-catalog.mjs',
    'verification/c4/lean-completeness-matrix.json', 'verification/c4/lean-to-rust-handoff.json',
    'verification/c4/conformance/mapping.json', 'verification/c4/conformance/conformance-report.json',
    'verification/c4/conformance/handoff-notes.md', 'verification/c4/conformance/handoff.md',
    'verification/c4/conformance/model-corrections.json', 'verification/c4/conformance/divergence-crosswalk.json'
  ]) scanStaleFile(rel);
  for (const dir of ['verification/c4/data-audit', 'verification/c4/oracle-vectors']) {
    const full = path.join(root, dir);
    if (!fs.existsSync(full)) continue;
    for (const ent of fs.readdirSync(full, { withFileTypes: true })) {
      if (ent.isFile() && /\.(?:md|json|mjs)$/.test(ent.name)) scanStaleFile(dir + '/' + ent.name);
    }
  }
  if (staleRuntimeHits.length) errors.push('current runtime wording still says Goal v14 instead of Goal v15 one-pass clean-core runtime: ' + staleRuntimeHits.slice(0, 8).join(', '));

  return { errors, notes };
}

// ----------------------------- selftest fixtures -----------------------------

function buildFixture(dir, opts = {}) {
  const write = (rel, value) => {
    const full = path.join(dir, rel);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, typeof value === 'string' ? value : JSON.stringify(value, null, 2) + '\n');
  };
  const decStatus = (id) => (id === 'DEC-12' || id === 'DEC-25'
    ? 'internal reference review decision (not a public citation; four-build cross-check): v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff.'
    : id === 'DEC-13'
      ? 'resolved reference/internal decision (not a public citation; four-build cross-check): strict 3-D range 1500; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff.'
      : id === 'DEC-18' || id === 'DEC-26'
        ? 'internal reference review decision (not a public citation; four-build cross-check): linear taper; v2.1 model/vectors applied and final in conformance (D-01; pending count 0); frozen runtime/context wiring remains a Goal v15 one-pass clean-core runtime handoff.'
        : 'documented decision; Goal v15 one-pass clean-core runtime handoff.');
  const decisions = [];
  for (let n = 1; n <= 29; n += 1) {
    const id = 'DEC-' + n;
    decisions.push({ id, topic: 'topic ' + id, ruleIds: [], issue: OWNED_DECISIONS[id] ? 'https://github.com/TON14/L2Solo/issues/295' : null, owner: 'lead', status: decStatus(id) });
  }
  if (opts.dec12Status) decisions.find((d) => d.id === 'DEC-12').status = opts.dec12Status;
  if (opts.dec25Topic) decisions.find((d) => d.id === 'DEC-25').topic = opts.dec25Topic;
  write('verification/c4/reference-divergences.json', {
    schemaVersion: 1,
    decisionRegister: decisions,
    counts: { rules: 1, rulesWithDivergences: 1, divergences: 1, decisions: 29 },
    divergences: [{ id: 'x#1' }]
  });
  write('verification/c4/gen-crosscutting-catalog.mjs', '// fixture DEC register\nconst decisionRegister = [];\n' + (opts.catalogExtra || ''));

  const mcStatus = (id) => {
    if (FINAL_CORRECTION_IDS.includes(id)) return 'model correction applied - final (C4-internal-canonical; Goal v15 one-pass clean-core runtime update tracked separately)';
    if (['D-02', 'D-03', 'D-04', 'D-05', 'D-07', 'D-09'].includes(id)) return 'model correction applied - final (C4-internal-canonical; Goal v15 one-pass clean-core runtime handoff)';
    if (id === 'D-11') return 'resolved (reference/policy final; Goal v15 one-pass clean-core runtime handoff)';
    return 'no model change; Goal v15 one-pass clean-core runtime handoff.';
  };
  const mcSummary = (id) => (FINAL_CORRECTION_IDS.includes(id)
    ? 'v2.1 model applied; frozen runtime keeps the legacy model; Goal v15 one-pass clean-core runtime handoff tracked separately.'
    : 'summary ' + id + '; Goal v15 one-pass clean-core runtime handoff.');
  const mcDecisions = ['D-01', 'D-02', 'D-03', 'D-04', 'D-05', 'D-06', 'D-07', 'D-08', 'D-09', 'D-10', 'D-11'].map((id) => ({
    id,
    topic: 'topic ' + id,
    status: opts.mcStatus?.[id] || mcStatus(id),
    doNotTreatAsFinal: opts.mcPending?.[id] === true,
    rules: opts.mcRules?.[id] || [],
    summary: opts.mcSummary?.[id] || mcSummary(id)
  }));
  // Keep ruleIndex consistent with decisions unless a test mutates it.
  const ruleIndex = {};
  for (const d of mcDecisions) {
    for (const ruleId of d.rules) {
      if (!ruleIndex[ruleId]) ruleIndex[ruleId] = [];
      ruleIndex[ruleId].push({ id: d.id, status: d.status, doNotTreatAsFinal: d.doNotTreatAsFinal });
    }
  }
  const mcClass = classifyDecisions(mcDecisions);
  const mc = {
    schemaVersion: 1,
    source: 'fixture',
    baselineNote: opts.baselineNote || 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.',
    decisions: mcDecisions,
    ruleIndex
  };
  if (opts.ruleIndexMutator) opts.ruleIndexMutator(mc);
  write('verification/c4/conformance/model-corrections.json', mc);

  const blocking = Array.from({ length: FIXTURE_BLOCKING_RULE_COUNT }, (_, i) => 'rule.' + String(i).padStart(3, '0'));
  write('verification/c4/conformance/blocking-rules.json', {
    schemaVersion: 1,
    note: opts.blockingNote || ('Stable passing rule groups promoted to blocking; current promoted set (' + FIXTURE_BLOCKING_RULE_COUNT + ' rules).'),
    rules: opts.blockingRules || blocking
  });

  // Crosswalk + report: default includes two explained runtime-lag entries with
  // public issue links, one new-finding and one unsupported entry. Tests may add
  // extra explained entries (future reference PRs) or mutate verdicts/applied.
  const cwRules = opts.crosswalkRules || {
    'death.exp_loss_brackets': { verdict: 'explained', divergenceIds: ['death.exp_loss_brackets#1'], issue: 'https://github.com/TON14/L2Solo/issues/295', note: 'v2.1 runtime-lag entry; frozen runtime keeps legacy model.' },
    'party.reward_scope': { verdict: 'explained', divergenceIds: ['party.reward_scope#1'], issue: 'https://github.com/TON14/L2Solo/issues/291', note: 'v2.1 runtime-lag entry; frozen runtime keeps legacy model.' },
    'effect.impairment_gates': { verdict: 'new-finding', divergenceIds: [], issue: 'https://github.com/TON14/L2Solo/issues/366', note: 'new conformance finding.' },
    'skill.lethal_strike': { verdict: 'unsupported', divergenceIds: [], issue: null, note: 'adapter-shape constraint.' }
  };
  if (opts.mutateCrosswalk) opts.mutateCrosswalk(cwRules);
  write('verification/c4/conformance/divergence-crosswalk.json', { schemaVersion: 1, note: 'fixture', rules: cwRules });

  const cwRuleIds = Object.keys(cwRules);
  const reportRules = [];
  const documented = [];
  const newFindings = [];
  const reportEntries = [];
  for (const ruleId of cwRuleIds) {
    const entry = cwRules[ruleId];
    const status = opts.ruleStatus?.[ruleId] || (entry.verdict === 'unsupported' ? 'unsupported' : 'fail');
    const assessmentVerdict = entry.verdict === 'explained' ? 'documented' : entry.verdict;
    reportRules.push({ ruleId, status, divergenceAssessment: { crosswalkApplied: true, verdict: assessmentVerdict } });
    if (entry.verdict === 'explained' && status === 'fail') documented.push({ ruleId });
    else if (entry.verdict === 'new-finding' && status === 'fail') newFindings.push({ ruleId });
    reportEntries.push({ ruleId, verdict: entry.verdict, applied: opts.reportApplied === false ? false : true, issue: entry.issue, note: entry.note });
  }
  const report = {
    schemaVersion: 1,
    warnings: [],
    modelCorrections: {
      present: true,
      source: 'fixture',
      baselineNote: opts.reportBaselineNote || 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.',
      decisions: mcDecisions.map((d) => ({ id: d.id, status: d.status, doNotTreatAsFinal: d.doNotTreatAsFinal })),
      pendingModelCorrection: {
        decisionIds: opts.reportPendingIds ?? mcClass.pending.map((d) => d.id),
        ruleIds: [],
        count: opts.reportPendingCount ?? mcClass.pending.length,
        label: 'pending'
      },
      followUp: { decisionIds: opts.reportFollowUpIds ?? mcClass.followUp.map((d) => d.id), ruleIds: [], count: 0, label: 'follow-up' },
      open: { decisionIds: opts.reportOpenIds ?? mcClass.open.map((d) => d.id), ruleIds: [], count: 0, label: 'open' }
    },
    divergenceCrosswalk: { present: true, entries: reportEntries, unappliedRuleIds: opts.unappliedRuleIds || [] },
    mismatchAnalysis: { counts: {}, documented, newFindings },
    rules: reportRules,
    blocking: {
      configured: true,
      ruleIds: opts.reportBlockingRules || blocking,
      rules: (opts.reportBlockingRules || blocking).map((ruleId) => ({ ruleId })),
      existingTestsPass: true,
      existingTests: [],
      violations: opts.blockingViolations || [],
      status: opts.blockingStatus || 'pass'
    }
  };
  if (opts.mutateReport) opts.mutateReport(report);
  write('verification/c4/conformance/conformance-report.json', report);
  write('verification/c4/conformance/handoff-notes.md', opts.handoffNotes || [
    '# Lead notes',
    '',
    '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff; pending/follow-up/open decisions none.',
    '',
    '## Conformance baseline notes',
    '',
    '- fixture notes'
  ].join('\n'));
  // Goal v14 Lean completeness + Goal v15 handoff fixture (316 classified rules, 10 RTO groups / 273 ids).
  const rtoRuleIds = Array.from({ length: 273 }, (_, i) => 'rule.' + String(i).padStart(3, '0'));
  const rtoGroups = [];
  let rtoPos = 0;
  for (let g = 0; g < 10; g += 1) {
    const count = g === 9 ? 273 - rtoPos : 27;
    const ids = rtoRuleIds.slice(rtoPos, rtoPos + count);
    rtoPos += count;
    rtoGroups.push({ id: 'RTO-' + String(g + 1).padStart(2, '0'), title: 'RTO ' + (g + 1), group: 'group-' + (g + 1), scope: 'runtime-equivalence', goal: 'Goal v15 one-pass clean-core runtime', obligation: 'selftest obligation', closure: 'selftest closure', ruleIds: ids, ruleCount: ids.length });
  }
  const rtoObligations = rtoGroups.map((g) => ({ id: g.id, title: g.title, group: g.group, scope: 'runtime-equivalence', goal: g.goal, obligation: g.obligation, closure: g.closure, ruleIds: g.ruleIds, handoffIssues: ['https://github.com/TON14/L2Solo/issues/295'], semanticItemIds: ['A10'] }));
  const lcRows = [];
  for (let i = 0; i < 316; i += 1) {
    const rid = 'rule.' + String(i).padStart(3, '0');
    let cls = 'lean-model-complete', reason = 'complete Lean model proof (selftest fixture)';
    if (i >= 290 && i < 295) { cls = 'bridgeable-now'; reason = 'target-matching verified kernel bridged now (selftest fixture)'; }
    else if (i >= 295 && i < 315) { cls = 'runtime-dependent-bridge'; reason = 'runtime-dependent kernel (selftest fixture)'; }
    else if (i === 315) { cls = 'policy'; reason = 'L2Solo policy extension (selftest fixture)'; }
    const row = { ruleId: rid, domain: 'D1', title: 'Fixture rule ' + rid, classification: cls, reason };
    if (cls === 'bridgeable-now') Object.assign(row, { bridgedNow: true, bridgeStatus: 'proven', bridgeModule: 'Selftest/Bridge.lean', bridgeTheorems: ['selftest_bridge'], bridgeEvidence: 'selftest bridge evidence', refinementStatus: 'proven', bridge: { status: 'proven', existingBridge: true } });
    if (cls === 'runtime-dependent-bridge') { const rtoId = 'RTO-' + String(1 + (i % 10)).padStart(2, '0'); Object.assign(row, { rtoId, rtoGroup: 'group', rto: { id: rtoId } }); }
    if (cls === 'policy') Object.assign(row, { policyRationale: 'L2Solo policy extension' });
    lcRows.push(row);
  }
  const lcCounts = { 'lean-model-complete': 290, 'bridgeable-now': 5, 'runtime-dependent-bridge': 20, policy: 1 };
  const lcMatrix = { schemaVersion: 1, schema: 'lean-completeness-matrix/v1', status: 'reference-perfect', counts: lcCounts, classification: lcCounts, rules: lcRows, pureLeanGapsRemaining: 0, p3Closed: 3, fakeBridges: 0, rtoCoverage: { rtoGroups: 10, ruleIds: 273 } };
  const handoff = { schemaVersion: 1, schema: 'c4-lean-to-rust-handoff/v1', readyForGoalV15: true, readyForRuntime: true, publicSafe: true, counts: { rtoGroups: 10, ruleIds: 273, uniqueRuleIds: 273, runtimeHandoff: 265, resolvedResidual: 8 }, ruleIds: rtoRuleIds, rtoGroups, rules: rtoRuleIds.map((rid, i) => ({ ruleId: rid, rtoId: 'RTO-' + String(1 + Math.floor(i / 27)).padStart(2, '0') })) };
  const lcMeta = { status: 'lean-complete', totalRules: 316, classification: lcCounts, pureLeanGapsRemaining: 0, p3Closed: 3, fakeBridges: 0, rtoGroups: 10, rtoRuleIds: 273, unbridgedBridgeableNow: 0, readyForGoalV15: true };
  const zero = Object.fromEntries(ZERO_FIELDS.map((f) => [f, 0]));
  const decisionsFixture = { schemaVersion: 1, status: 'reference-perfect', readyForRuntime: true, readyForGoalV14: true, readyForGoalV15: true, leanCompleteness: lcMeta, ...zero, runtimeEquivalenceObligations: rtoObligations };
  const matrixFixture = { schemaVersion: 1, schema: 'c4-runtime-target-matrix/v1', status: 'reference-perfect', readyForRuntime: true, readyForGoalV14: true, readyForGoalV15: true, leanCompleteness: lcMeta, ...zero, rules: rtoRuleIds.map((rid, i) => ({ ruleId: rid, status: i < 265 ? 'runtime-handoff' : 'resolved' })) };
  write('verification/c4/lean-completeness-matrix.json', opts.lcMatrix || lcMatrix);
  write('verification/c4/lean-to-rust-handoff.json', opts.handoff || handoff);
  write('verification/c4/runtime-target-decisions.json', opts.decisionsFixture || decisionsFixture);
  write('verification/c4/runtime-target-matrix.json', opts.matrixFixture || matrixFixture);
  if (opts.extraFiles) {
    for (const [rel, text] of Object.entries(opts.extraFiles)) write(rel, text);
  }
}

function runSelftest() {
  const cases = [];
  const mk = (name, opts, mutate) => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'c4-ref-status-'));
    try {
      buildFixture(dir, opts || {});
      if (mutate) mutate(dir);
      const result = runCheck(dir);
      cases.push({ name, dir, result });
    } catch (err) {
      cases.push({ name, dir, result: { errors: ['selftest setup failed: ' + err.message], notes: [] }, setupError: true });
    }
  };
  const mutateJson = (dir, rel, fn) => {
    const full = path.join(dir, rel);
    const obj = JSON.parse(fs.readFileSync(full, 'utf8'));
    fn(obj);
    fs.writeFileSync(full, JSON.stringify(obj, null, 2) + '\n');
  };
  const ownedRules = {
    'D-01': ['death.exp_loss_brackets'],
    'D-08': ['party.reward_scope']
  };

  mk('positive: clean current-truth fixture', { mcRules: ownedRules });
  mk('positive: extra future explained runtime-lag crosswalk entry is tolerated', {
    mcRules: { ...ownedRules, 'D-08': ['party.reward_scope', 'exp.party_bonus_table'] },
    crosswalkRules: {
      'death.exp_loss_brackets': { verdict: 'explained', divergenceIds: ['death.exp_loss_brackets#1'], issue: 'https://github.com/TON14/L2Solo/issues/295', note: 'v2.1 runtime-lag.' },
      'party.reward_scope': { verdict: 'explained', divergenceIds: ['party.reward_scope#1'], issue: 'https://github.com/TON14/L2Solo/issues/291', note: 'v2.1 runtime-lag.' },
      'exp.party_bonus_table': { verdict: 'explained', divergenceIds: ['exp.party_bonus_table#1'], issue: 'https://github.com/TON14/L2Solo/issues/291', note: 'v2.1 runtime-lag.' },
      'clan_war.period_and_cooldown': { verdict: 'explained', divergenceIds: ['clan_war.period_and_cooldown#1'], issue: 'https://github.com/TON14/L2Solo/issues/364', note: 'future declaration runtime-lag entry.' }
    }
  });
  mk('positive: explained crosswalk entry for an unsupported rule does not require mismatch documented (adapter limitation)', {
    mcRules: ownedRules,
    crosswalkRules: {
      'death.exp_loss_brackets': { verdict: 'explained', divergenceIds: ['death.exp_loss_brackets#1'], issue: 'https://github.com/TON14/L2Solo/issues/295', note: 'v2.1 runtime-lag entry; frozen runtime keeps legacy model.' },
      'party.reward_scope': { verdict: 'explained', divergenceIds: ['party.reward_scope#1'], issue: 'https://github.com/TON14/L2Solo/issues/291', note: 'v2.1 runtime-lag entry; frozen runtime keeps legacy model.' },
      'skill.lethal_strike': { verdict: 'explained', divergenceIds: [], issue: 'https://github.com/TON14/L2Solo/issues/375', note: 'adapter-limited runtime-lag explanation; not a mismatch finding.' }
    },
    ruleStatus: { 'skill.lethal_strike': 'unsupported' }
  });
  mk('positive: Goal v14 Lean-completeness + Goal v15 runtime wording accepted in current doc', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': 'Current truth: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; Goal v15 one-pass clean-core runtime handoff.\n' } });
  mk('positive: historical Goal v14 clean-core wording in explicitly historical doc section accepted', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': '## Historical Goal v13 baseline (retained historical)\n\nGoal v14 clean-core runtime handoff was the previous plan.\n' } });
  mk('negative: stale DEC-12 PR-C status', { mcRules: ownedRules, dec12Status: 'model/vectors corrected in PR-B, conformance refresh tracked in PR-C.' });
  mk('negative: stale pending wording in DEC register', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 applied; pending until conformance refresh; frozen runtime remains a Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: DEC status missing Goal v15 handoff', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a clean-core handoff.' });
  mk('negative: DEC status stale Goal v13 clean-core handoff', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v13 clean-core handoff; Goal v15.' });
  mk('negative: DEC status stale readyForGoalV13 wording', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0; readyForGoalV13: true); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: DEC status stale Goal v14 clean-core handoff', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v14 clean-core handoff; Goal v15.' });
  mk('negative: DEC status stale Goal v14 runtime-equivalence', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); Goal v14 runtime-equivalence obligation; Goal v15.' });
  mk('negative: DEC-25 topic mentions merged PR', { mcRules: ownedRules, dec25Topic: 'Party model correction (D-08 applied in PR-B)' });
  mk('negative: D-01 marked pending in model-corrections', { mcRules: ownedRules, mcStatus: { 'D-01': 'pending model correction' }, mcPending: { 'D-01': true } });
  mk('negative: final decision carries pending wording', { mcRules: ownedRules, mcStatus: { 'D-08': 'model correction applied - final; pending until conformance refresh' } });
  mk('negative: model-corrections follow-up decision remains', { mcRules: ownedRules, mcStatus: { 'D-07': 'parity follow-up / model wording check' } });
  mk('negative: model-corrections open decision remains', { mcRules: ownedRules, mcStatus: { 'D-03': 'no model change (five-day public rule; enforcement open)' } });
  mk('negative: D-01 summary missing Goal v15 handoff', { mcRules: ownedRules, mcSummary: { 'D-01': 'v2.1 model applied; frozen runtime keeps the legacy model.' } });
  mk('negative: model-corrections baseline missing reference-perfect', { mcRules: ownedRules, baselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: model-corrections baseline missing Goal v14 Lean mention', { mcRules: ownedRules, baselineNote: 'Baseline: reference-perfect; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: model-corrections baseline missing Goal v15 handoff', { mcRules: ownedRules, baselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0.' });
  mk('negative: model-corrections baseline stale Goal v13 clean-core', { mcRules: ownedRules, baselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v13 clean-core runtime handoff.' });
  mk('negative: model-corrections baseline stale Goal v14 clean-core', { mcRules: ownedRules, baselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff.' });
  mk('negative: model-corrections summary stale Goal v14 clean-core', { mcRules: ownedRules, mcSummary: { 'D-01': 'v2.1 model applied; Goal v14 clean-core runtime handoff tracked separately.' } });
  mk('negative: report pending count drift', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/conformance/conformance-report.json', (r) => { r.modelCorrections.pendingModelCorrection.count = 1; }));
  mk('negative: report follow-up decision drift', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/conformance/conformance-report.json', (r) => { r.modelCorrections.followUp.decisionIds = ['D-03']; }));
  mk('negative: report open decision drift', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/conformance/conformance-report.json', (r) => { r.modelCorrections.open.decisionIds = ['D-11']; }));
  mk('negative: ruleIndex missing decision rule mapping', { mcRules: ownedRules, ruleIndexMutator: (mc) => { delete mc.ruleIndex['death.exp_loss_brackets']; } });
  mk('negative: ruleIndex references unknown decision', { mcRules: ownedRules, ruleIndexMutator: (mc) => { mc.ruleIndex['ghost.rule'] = [{ id: 'D-99', status: 'no model change', doNotTreatAsFinal: false }]; } });
  mk('negative: report decision status drift', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/conformance/conformance-report.json', (r) => { r.modelCorrections.decisions[0].status = 'no model change'; }));
  mk('negative: stale wording in reference doc', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': 'Status: conformance refresh tracked in PR-C; pending until conformance refresh.\n' } });
  mk('negative: stale Goal v14 clean-core in non-historical reference doc', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': 'Runtime handoff: Goal v14 clean-core runtime.\n' } });
  mk('negative: stale Goal v14 runtime-equivalence in non-historical reference doc', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': 'Tracked as a Goal v14 runtime-equivalence obligation.\n' } });
  mk('negative: PR-B mention in handoff header', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; PR-B v2.1 model/vectors; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: blocking rules count drift', { mcRules: ownedRules, blockingRules: Array.from({ length: FIXTURE_BLOCKING_RULE_COUNT - 1 }, (_, i) => 'rule.' + String(i).padStart(3, '0')) });
  mk('negative: report blocking list mismatches blocking-rules.json', { mcRules: ownedRules, reportBlockingRules: Array.from({ length: FIXTURE_BLOCKING_RULE_COUNT }, (_, i) => 'rule.' + String(i).padStart(3, '0')).map((x, i) => (i === 0 ? 'rule.renamed' : x)) });
  mk('negative: blocking status fail', { mcRules: ownedRules, blockingStatus: 'fail', blockingViolations: [{ ruleId: 'rule.000', reasons: ['fail'] }] });
  mk('negative: report crosswalk entry not applied', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/conformance/conformance-report.json', (r) => { r.divergenceCrosswalk.entries[0].applied = false; }));
  mk('negative: unapplied crosswalk rule', { mcRules: ownedRules, unappliedRuleIds: ['party.reward_scope'] });
  mk('negative: invalid crosswalk verdict', { mcRules: ownedRules, mutateCrosswalk: (cw) => { cw['party.reward_scope'].verdict = 'new'; } });
  mk('negative: explained crosswalk entry missing from documented', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/conformance/conformance-report.json', (r) => { r.mismatchAnalysis.documented = r.mismatchAnalysis.documented.filter((d) => d.ruleId !== 'party.reward_scope'); }));
  mk('negative: no explained runtime-lag entries with issue link', { mcRules: ownedRules, crosswalkRules: {
    'effect.impairment_gates': { verdict: 'new-finding', divergenceIds: [], issue: 'https://github.com/TON14/L2Solo/issues/366', note: 'new finding.' }
  } });
  mk('negative: report baseline mentions PR-B', { mcRules: ownedRules, reportBaselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); PR-B merge; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: report baseline missing reference-perfect', { mcRules: ownedRules, reportBaselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: report baseline missing Goal v14 Lean mention', { mcRules: ownedRules, reportBaselineNote: 'Baseline: reference-perfect; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.' });
  mk('negative: report baseline missing Goal v15 handoff', { mcRules: ownedRules, reportBaselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0.' });
  mk('negative: report baseline stale Goal v14 clean-core', { mcRules: ownedRules, reportBaselineNote: 'Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (reference-perfect); D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff.' });
  mk('negative: handoff header missing pending count 0', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header missing reference-perfect', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header missing Goal v14 Lean mention', { mcRules: ownedRules, handoffNotes: '> Baseline: status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header missing readyForGoalV15', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header missing Goal v15 handoff', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header stale readyForGoalV13', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV13: true; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v15 one-pass clean-core runtime handoff.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header stale Goal v13 clean-core', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v13 clean-core runtime handoff and Goal v15.\n\n## Conformance baseline notes\n' });
  mk('negative: handoff header stale Goal v14 clean-core', { mcRules: ownedRules, handoffNotes: '> Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization; status: reference-perfect; readyForGoalV14: true; readyForGoalV15: true; D-01/D-08 final in conformance; pending count 0; Goal v14 clean-core runtime handoff and Goal v15.\n\n## Conformance baseline notes\n' });
  mk('negative: stale readyForGoalV13 in reference doc', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': 'Status: readyForGoalV13: true.\n' } });
  mk('negative: stale Goal v13 clean-core in reference doc', { mcRules: ownedRules, extraFiles: { 'verification/c4/README.md': 'Runtime handoff: Goal v13 clean-core runtime.\n' } });
  mk('negative: model-corrections D-11 summary contains limitation wording', { mcRules: ownedRules, mcSummary: { 'D-11': 'D-11 final; recorded limitation; Goal v15.' } });
  mk('negative: model-corrections D-04 status lacks Goal v15 handoff', { mcRules: ownedRules, mcStatus: { 'D-04': 'model correction applied - final (runtime handoff #349)' }, mcSummary: { 'D-04': 'D-04 final (runtime handoff #349).' } });
  mk('negative: registry gapNotes contains limitation wording', { mcRules: ownedRules, extraFiles: { 'verification/c4/rule-registry.json': JSON.stringify({ rules: [{ id: 'test.rule', gapNotes: 'recorded limitation' }] }) } });
  mk('negative: registry description says blocking 79', { mcRules: ownedRules, extraFiles: { 'verification/c4/rule-registry.json': JSON.stringify({ rules: [{ id: 'test.rule', description: 'final target (blocking 79)' }] }) } });
  mk('negative: Lean comment current runtime says Goal v14', { mcRules: ownedRules, extraFiles: { 'crates/l2-c4-spec-lean/C4Spec/Test.lean': '/-! Goal v14 clean-core runtime handoff. -/\n' } });
  mk('negative: data-audit current runtime says Goal v14', { mcRules: ownedRules, extraFiles: { 'verification/c4/data-audit/README.md': 'Goal v14 runtime-equivalence obligation\n' } });
  mk('negative: oracle-vector note current runtime says Goal v14', { mcRules: ownedRules, extraFiles: { 'verification/c4/oracle-vectors/test.json': JSON.stringify({ note: 'Goal v14 runtime handoff' }) } });
  mk('negative: registry nested leanSpec.notes limitation wording', { mcRules: ownedRules, extraFiles: { 'verification/c4/rule-registry.json': JSON.stringify({ rules: [{ id: 'test.rule', leanSpec: { notes: 'Post-runtime formal proof debt remains' } }] }) } });
  mk('negative: registry Goal v14 clean-core runtime wording', { mcRules: ownedRules, extraFiles: { 'verification/c4/rule-registry.json': JSON.stringify({ rules: [{ id: 'test.rule', description: 'Goal v14 clean-core runtime alignment' }] }) } });
  mk('negative: coverage row stale 547 citations', { mcRules: ownedRules, extraFiles: { 'verification/c4/coverage-matrix.json': JSON.stringify({ rows: [{ rowId: 'D8.x', dataAudit: '547 citations' }] }) } });
  mk('negative: coverage row Goal v13 runtime wording', { mcRules: ownedRules, extraFiles: { 'verification/c4/coverage-matrix.json': JSON.stringify({ rows: [{ rowId: 'D5.x', plan: 'not part of Goal v13 runtime' }] }) } });
  mk('negative: coverage row Goal v14 clean-core runtime wording', { mcRules: ownedRules, extraFiles: { 'verification/c4/coverage-matrix.json': JSON.stringify({ rows: [{ rowId: 'D5.x', plan: 'Goal v14 clean-core runtime alignment' }] }) } });
  mk('negative: DEC status says blocking 79', { mcRules: ownedRules, dec12Status: 'internal reference review decision; v2.1 model/vectors applied and final in conformance (D-08; pending count 0); frozen runtime remains a Goal v15 one-pass clean-core runtime handoff; advisory in blocking 79.' });
  mk('negative: crosswalk note says blocking 79', { mcRules: ownedRules, mutateCrosswalk: (cwRules) => { cwRules['death.exp_loss_brackets'].note = 'blocking 79 unaffected.'; } });
  // Goal v14 Lean completeness + Goal v15 handoff pack gates.
  mk('negative: lean-completeness-matrix.json missing', { mcRules: ownedRules }, (dir) => fs.rmSync(path.join(dir, 'verification/c4/lean-completeness-matrix.json')));
  mk('negative: lean-completeness-matrix 315 rules', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { m.rules.pop(); }));
  mk('negative: lean-completeness-matrix invalid classification', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { m.rules[0].classification = 'mystery'; }));
  mk('negative: lean-completeness-matrix classification counts mismatch', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { m.counts.policy = 2; }));
  mk('negative: lean-completeness-matrix pureLeanGapsRemaining non-zero', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { m.pureLeanGapsRemaining = 1; }));
  mk('negative: lean-completeness-matrix p3Closed not 3', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { m.p3Closed = 2; }));
  mk('negative: lean-completeness-matrix fakeBridges non-zero', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { m.fakeBridges = 1; }));
  mk('negative: lean-completeness-matrix runtime-dependent missing RTO', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { const r = m.rules.find((x) => x.classification === 'runtime-dependent-bridge'); delete r.rtoId; delete r.rto; }));
  mk('negative: lean-completeness-matrix unbridged bridgeable-now', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { const r = m.rules.find((x) => x.classification === 'bridgeable-now'); Object.assign(r, { bridgedNow: false, bridgeStatus: 'runtime-dependent', bridgeModule: null, bridgeTheorems: [], bridge: { existingBridge: false, status: 'runtime-dependent' }, refinementStatus: 'none' }); }));
  mk('negative: lean-completeness-matrix policy missing rationale', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-completeness-matrix.json', (m) => { const r = m.rules.find((x) => x.classification === 'policy'); r.reason = 'some reason'; delete r.policyRationale; }));
  mk('negative: lean-to-rust-handoff.json missing', { mcRules: ownedRules }, (dir) => fs.rmSync(path.join(dir, 'verification/c4/lean-to-rust-handoff.json')));
  mk('negative: lean-to-rust-handoff wrong schema', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.schema = 'wrong'; }));
  mk('negative: lean-to-rust-handoff readyForGoalV15 false', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.readyForGoalV15 = false; }));
  mk('negative: lean-to-rust-handoff rtoGroups 9', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.rtoGroups.pop(); }));
  mk('negative: lean-to-rust-handoff duplicate RTO group', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.rtoGroups[1].id = h.rtoGroups[0].id; }));
  mk('negative: lean-to-rust-handoff ruleIds 272', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.ruleIds = h.ruleIds.slice(1); }));
  mk('negative: lean-to-rust-handoff duplicate ruleIds', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.ruleIds[1] = h.ruleIds[0]; }));
  mk('negative: lean-to-rust-handoff missing rule in rtoGroups', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.rtoGroups[0].ruleIds = h.rtoGroups[0].ruleIds.slice(1); h.rtoGroups[0].ruleCount = h.rtoGroups[0].ruleIds.length; }));
  mk('negative: lean-to-rust-handoff ruleIds differ from decisions RTO union', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.ruleIds[0] = 'ghost.rule'; h.rtoGroups[0].ruleIds[0] = 'ghost.rule'; h.rules[0].ruleId = 'ghost.rule'; }));
  mk('negative: lean-to-rust-handoff counts ruleIds mismatch', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.counts.ruleIds = 272; }));
  mk('negative: lean-to-rust-handoff extra RTO group not in decisions', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/lean-to-rust-handoff.json', (h) => { h.rtoGroups[9].id = 'RTO-11'; }));
  mk('negative: decisions readyForGoalV15 false', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-decisions.json', (d) => { d.readyForGoalV15 = false; }));
  mk('negative: decisions readyForGoalV14 false', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-decisions.json', (d) => { d.readyForGoalV14 = false; }));
  mk('negative: decisions leanCompleteness missing', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-decisions.json', (d) => { delete d.leanCompleteness; }));
  mk('negative: decisions leanCompleteness classification counts mismatch matrix', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-decisions.json', (d) => { d.leanCompleteness.classification.policy = 2; d.leanCompleteness.classification['lean-model-complete'] = 289; }));
  mk('negative: decisions leanCompleteness unbridgedBridgeableNow non-zero', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-decisions.json', (d) => { d.leanCompleteness.unbridgedBridgeableNow = 1; }));
  mk('negative: decisions zero field semanticUnresolved non-zero', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-decisions.json', (d) => { d.semanticUnresolved = 1; }));
  mk('negative: matrix readyForGoalV15 false', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-matrix.json', (m) => { m.readyForGoalV15 = false; }));
  mk('negative: matrix leanCompleteness missing', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-matrix.json', (m) => { delete m.leanCompleteness; }));
  mk('negative: matrix runtime-handoff rule not covered by handoff RTO groups', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-matrix.json', (m) => { m.rules.push({ ruleId: 'extra.rule', status: 'runtime-handoff' }); }));
  mk('negative: matrix zero field semanticUnresolved non-zero', { mcRules: ownedRules }, (dir) => mutateJson(dir, 'verification/c4/runtime-target-matrix.json', (m) => { m.semanticUnresolved = 1; }));
  let failed = 0;
  for (const c of cases) {
    const errors = c.result.errors || [];
    const shouldFail = c.name.startsWith('negative:');
    const ok = shouldFail ? errors.length > 0 : errors.length === 0;
    if (!ok) failed += 1;
    console.log((ok ? 'PASS' : 'FAIL') + ' [' + c.name + '] errors=' + errors.length + (shouldFail ? '' : notesSuffix(c.result.notes)));
    if (!ok) {
      console.log('  expected ' + (shouldFail ? 'at least one error' : 'no errors') + ', got: ' + (errors.slice(0, 5).join(' | ') || '(none)'));
    } else if (shouldFail) {
      console.log('  first error: ' + errors[0]);
    }
  }
  for (const c of cases) {
    try { fs.rmSync(c.dir, { recursive: true, force: true }); } catch { /* ignore */ }
  }
  if (failed > 0) {
    console.error('SELFTEST FAILED: ' + failed + ' case(s)');
    process.exit(1);
  }
  console.log('SELFTEST PASSED: ' + cases.length + ' cases (positive clean/future-proof/Goal-v14-Lean+Goal-v15-runtime/historical-Goal-v14 fixtures + negative stale PR/pending/Goal-v13-handoff/Goal-v14-runtime/readyForGoalV13/DEC/model-corrections/lean-completeness-matrix/lean-to-rust-handoff/readyForGoalV15/classification-mismatch/handoff/crosswalk/blocking/ruleIndex mutations)');
}

function notesSuffix(notes) {
  return notes && notes.length ? ' (' + notes.join('; ') + ')' : '';
}

function main() {
  const args = process.argv.slice(2);
  if (args.includes('--selftest')) {
    runSelftest();
    return;
  }
  if (args.includes('--help')) {
    console.log('usage: check-reference-status.mjs [--check|--selftest] [--root=DIR]');
    return;
  }
  const rootArg = args.find((a) => a.startsWith('--root='));
  const root = rootArg ? path.resolve(rootArg.slice('--root='.length)) : DEFAULT_ROOT;
  const { errors, notes } = runCheck(root);
  for (const note of notes) console.log('info: ' + note);
  if (errors.length > 0) {
    console.error('FAIL: reference status/stale-reference guard found ' + errors.length + ' issue(s):');
    for (const e of errors) console.error('  - ' + e);
    process.exit(1);
  }
  console.log('OK: reference status current (Goal v14 Lean-complete + Goal v15 one-pass clean-core runtime; no stale PR/pending/Goal-v12-13/Goal-v14-runtime/readyForGoalV13 wording; DEC final with Goal v15 handoff; model-corrections final with Goal v14 Lean + Goal v15; handoff current block reference-perfect + readyForGoalV14/V15; lean-completeness-matrix 316 classified; handoff 10 RTO / 273 ids; readyForGoalV15 true; D-01/D-08 final; pending/follow-up/open none; blocking consistent/pass; crosswalk/runtime-lag consistent)');
}

main();
