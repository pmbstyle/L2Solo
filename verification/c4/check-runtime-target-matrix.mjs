#!/usr/bin/env node
// C4 Runtime Target Matrix generator, drift guard and selftest (Goal v14 Lean
// Reference Completeness & Aeneas Bridge Maximization + Goal v15 one-pass
// clean-core runtime schema: status reference-perfect, all reference zero fields 0,
// readyForRuntime + readyForGoalV14 (Lean-completeness) + readyForGoalV15
// (one-pass clean-core runtime) true, lead-decided sign-off, separate Goal v15
// runtimeEquivalenceObligations, and leanCompleteness metadata gated on
// lean-completeness-matrix.json + lean-to-rust-handoff.json).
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
const LEAN_COMPLETENESS_MATRIX = C4 + '/lean-completeness-matrix.json';
const HANDOFF_PACK = C4 + '/lean-to-rust-handoff.json';

const SCHEMA_STATUS = 'reference-perfect';
const TARGET_CLASSES = ['C4-canonical-public', 'C4-canonical-internal', 'L2Solo-policy', 'configurable'];
const AUTHORITY_LABELS = ['C4-public', 'C4-internal-canonical', 'L2Solo-policy'];
// Goal v13 reference-perfect: data gaps are closed, so data-handoff is no longer
// a valid target status; runtime loading/DB remains runtime-handoff for Goal v14.
const STATUSES = ['resolved', 'runtime-handoff'];
const HANDOFF_STATUSES = ['runtime-handoff'];
const PUBLIC_DIVERGENCE_STATUSES = ['none-recorded', 'recorded-divergence', 'policy-boundary'];
const KNOWN_CONFIDENCES = ['high', 'medium-high', 'medium', 'low', 'not-applicable'];
const CONFIDENCES = ['high', 'medium-high'];
const REFERENCE_PERFECT_ZERO_FIELDS = ['semanticUnresolved', 'referenceLimitations', 'dataGaps', 'openUnresolvedDivergences', 'referenceProofDebt', 'explicitCeiling', 'C4OutOfScope', 'mediumConfidenceOpen', 'modelSyncDebt'];
const RUNTIME_OBLIGATION_SCOPES = ['runtime-equivalence'];
const UNRESOLVED_DIVERGENCE_CLASSIFICATIONS = ['data_gap', 'unresolved_authority', 'data_audit_pending'];
const AUTHORITY_BY_TARGET = {
  'C4-canonical-public': 'C4-public',
  'C4-canonical-internal': 'C4-internal-canonical',
  'L2Solo-policy': 'L2Solo-policy',
  configurable: 'L2Solo-policy'
};
const DOMAIN_ORDER = ['D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8'];
const ISSUE_URL_RE = /^https:\/\/github\.com\/TON14\/L2Solo\/issues\/\d+$/;
const DECISION_IDS = Array.from({ length: 29 }, (_, i) => 'DEC-' + (i + 1));
const SEMANTIC_IDS = Array.from({ length: 11 }, (_, i) => 'A' + (i + 1));
const SIGN_OFF_IDS = ['policy-boundary', 'A7', 'A10'];
const LEAN_COMPLETENESS_STATUSES = ['lean-complete', 'lean-maximal'];
const LEAN_CLASSIFICATIONS = ['lean-model-complete', 'bridgeable-now', 'runtime-dependent-bridge', 'policy'];
const RTO_GROUP_COUNT = 10;
const RTO_RULE_ID_COUNT = 278;
const RTO_RUNTIME_HANDOFF_COUNT = 270;
const RTO_RESOLVED_RESIDUAL_COUNT = 8;

const LABEL_MAPPING_NOTE = 'Public-safe label mapping: the internal working labels that used the private-source acronym are published here as C4-internal-canonical (authority) / C4-canonical-internal (target class); 1:1 mapping, no semantic change; internal working notes retain the acronym.';
const AUTHORITY_POLICY = {
  summary: 'Evidence hierarchy applied to the final reference target: (1) internal four-build cross-check agreement is the final internal canonical for C4-family behavior, confidence medium-high, with public divergence recorded; (2) internal + public/emulator agreement raises confidence; (3) internal-only vs public conflict follows the internal canonical target and records public divergence; (4) public/emulator-only evidence is secondary and cited; (5) web/guides are context/corroboration only, never the sole basis for constants; (6) product/simulation policy choices are lead-decided and labelled L2Solo-policy/configurable.',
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

// Goal v13 reference-perfection scan: rows/items must not carry reference
// limitation, data-gap, open-divergence, unresolved, unknown-target, open/TBD or
// partial-reference-debt wording. Domain terms such as "level gap", "unknown
// statKind -> 0", "registration open" and "door state open" remain allowed.
const LIMITATION_TEXT_PATTERNS = [
  /\blimitations?\b/i,
  /\brecorded limitation\b/i,
  /\bdata[- ]gaps?\b/i,
  /\bdata[- ]snapshot gaps?\b/i,
  /\breference[- ]gaps?\b/i,
  /\bproof[- ]debt\b/i,
  /\bpartial[- ](?:reference[- ])?(?:refinement|bridge)\b/i,
  /\bneeds?[- ]evidence\b/i,
  /\bunresolved\b/i,
  /\bopen[- ]divergences?\b/i,
  /\bunresolved[- ]divergences?\b/i,
  /\bopen (?:question|reference|point)\b/i,
  /\bunknown (?:target|default|behaviou?r|authority|value|answer)\b/i,
  /\bretail[- ]unconfirmed\b/i,
  /\bunconfirmed\b/i,
  /\bformalProofDebt\b/i,
  /\bformal proof debt\b/i
];
const EXPLICIT_CEILING_TEXT_PATTERNS = [
  /\bexplicit[- ]ceilings?(?:\/default)?\b/i,
  /\bexplicit\s+(?:defaults?|ceilings?)(?:\s*\/\s*ceilings?)?\b/i
];
const OUT_OF_SCOPE_TEXT_PATTERNS = [
  /\bout[- ]of[- ]scope\b/i,
  /\bout[- ]of[- ]target\b/i
];
const DATA_GAP_TEXT_PATTERNS = [
  /\bdata[- ]gaps?\b/i,
  /\bdata[- ]snapshot gaps?\b/i,
  /\breference[- ]gaps?\b/i
];
const PARTIAL_REFERENCE_DEBT_PATTERNS = [
  /\bproof[- ]debt\b/i,
  /\bpartial[- ](?:reference[- ])?(?:refinement|bridge)\b/i,
  /\bpartial reference\b/i
];
const GOAL_STALE_RE = /\bGoal (?:v)?1[23]\b/;
const GOAL_V15_RE = /\bGoal v15\b/i;
const GOAL_V15_CANONICAL = 'Goal v15 one-pass clean-core runtime';
const GOAL_V15_CANONICAL_RE = /\bGoal v15 one-pass clean-core runtime\b/i;
const GOAL_V14_RE = /\bGoal v?14\b/g;
const GOAL_V14_LEAN_CONTEXT_RE = /\b(?:Lean|lean|completeness|Aeneas|bridge maximization|bridge-maximization|historical|history)\b/;

// Goal wording policy for current-truth runtime fields:
// - Goal v12/v13 runtime wording is stale everywhere.
// - Goal v14 is the Lean Reference Completeness & Aeneas Bridge Maximization goal;
//   Goal v14 wording is allowed only in Lean-completeness / Aeneas / historical
//   context. Goal v14 runtime / clean-core / runtime-equivalence / handoff wording
//   is stale (runtime work is Goal v15 one-pass clean-core runtime).
// - Current runtime-handoff fields must name Goal v15.
function goalWordingReasons(text) {
  const reasons = [];
  const s = String(text || '');
  if (GOAL_STALE_RE.test(s)) reasons.push('still targets Goal v12/Goal v13 (use Goal v14 Lean completeness + Goal v15 one-pass clean-core runtime)');
  GOAL_V14_RE.lastIndex = 0;
  let m;
  while ((m = GOAL_V14_RE.exec(s))) {
    const before = s.slice(Math.max(0, m.index - 70), m.index);
    const after = s.slice(m.index, m.index + 110);
    if (!GOAL_V14_LEAN_CONTEXT_RE.test(before + ' ' + after)) {
      reasons.push('mentions Goal v14 in runtime context (runtime work is Goal v15 one-pass clean-core runtime; Goal v14 is Lean completeness only)');
    }
  }
  return reasons;
}

function runtimeFieldGoalReasons(text, where) {
  const reasons = goalWordingReasons(text).map((r) => where + ' ' + r);
  if (!GOAL_V15_RE.test(String(text || ''))) reasons.push(where + ' must name Goal v15 one-pass clean-core runtime');
  return reasons;
}

function namesV14LeanAndV15Runtime(text) {
  const s = String(text || '');
  return /\bGoal v14\b/.test(s) && /\bLean\b/.test(s) && /\bAeneas\b/.test(s) && GOAL_V15_RE.test(s) && /one-pass clean-core runtime/i.test(s);
}

function hasTargetOpenMarker(text) {
  return TARGET_OPEN_PATTERNS.some((re) => re.test(String(text || '')));
}
// Goal v12 semantic-certainty marker scan. Final rows/items must not carry
// legacy explicit-ceiling/default, out-of-scope, provisional, open or TBD
// target wording. Negated phrases such as "no open/TBD target" are allowed.
const UNRESOLVED_TEXT_PATTERNS = [
  ...TARGET_OPEN_PATTERNS,
  ...EXPLICIT_CEILING_TEXT_PATTERNS,
  ...OUT_OF_SCOPE_TEXT_PATTERNS,
  ...LIMITATION_TEXT_PATTERNS,
  /\benforcement\s+open\b/i,
  /\bprovisional\b/i,
  /\b(?:target|status|decision|classification|authority)\s+(?:is|remains?|still|currently)?\s*(?:unknown|unresolved)\b/i,
  /^\s*unknown\s*$/i
];
const NEGATED_UNRESOLVED_RE = /\b(?:no|not|without|zero|none)\s+(?:(?:a|an|the)\s+)?(?:explicit[- ]ceilings?(?:\/default)?|out[- ]of[- ](?:scope|target)|provisional|limitations?|reference limitations?|data[- ]gaps?|data[- ]snapshot gaps?|reference[- ]gaps?|proof[- ]debt|reference proof debt|partial[- ](?:reference[- ])?(?:refinement|bridge)|needs?[- ]evidence|open(?:\s*(?:\/|,|\bor\b|\band\b)\s*TBD)?(?:\s+(?:targets?|divergences?|questions?))?|unresolved(?:\s+(?:divergences?|questions?|targets?))?|TBD|pending|unknown)\b/gi;
const ZERO_COUNT_RE = /\b(?:pending|open|unresolved|limitations?|data[- ]gaps?|reference[- ]gaps?|proof[- ]debt|reference proof debt)\s+(?:count|items?|entries?)\s*(?:is|=|:)?\s*0\b/gi;
const ZERO_LEADING_RE = /\b0\s+(?:unresolved|open divergences?|reference limitations?|data gaps?|proof debt)\b/gi;
function stripNegatedUnresolved(text) {
  return String(text || '').replace(NEGATED_UNRESOLVED_RE, ' ').replace(ZERO_COUNT_RE, ' ').replace(ZERO_LEADING_RE, ' ');
}
function hasUnresolvedTextMarker(text) {
  const cleaned = stripNegatedUnresolved(text);
  return UNRESOLVED_TEXT_PATTERNS.some((re) => re.test(cleaned));
}
function matchesAny(text, patterns) {
  const cleaned = stripNegatedUnresolved(text);
  return patterns.some((re) => re.test(cleaned));
}
const USER_SIGNOFF_REQUIRED_RE = /\b(?:user[- ]required|(?:requires?|needs?|pending|await(?:ing)?|subject\s+to)\s+user\s+(?:sign[- ]?off|approval|confirmation|consent)|user\s+(?:sign[- ]?off|approval|confirmation|consent)\s+(?:is\s+|are\s+)?(?:required|needed|pending))\b/i;
function sanitizeUserSignoffText(text) {
  return String(text || '')
    .replace(/\b(?:no|without|not)\s+user\s+(?:sign[- ]?off|approval|confirmation|consent)\s*(?:is\s+|are\s+)?(?:required|needed|pending)?\b/gi, ' ')
    .replace(/\b(?:does\s+not|doesn't|do\s+not|don't|not)\s+require\s+user\s+(?:sign[- ]?off|approval|confirmation|consent)\b/gi, ' ');
}
function hasUserSignoffRequirement(text) {
  return USER_SIGNOFF_REQUIRED_RE.test(sanitizeUserSignoffText(text));
}
const LEAD_DECIDED_RE = /\blead\b/i;

function rowUnresolvedReasons(row) {
  const reasons = [];
  if (!TARGET_CLASSES.includes(row.targetClass)) reasons.push('targetClass=' + JSON.stringify(row.targetClass) + ' is not final');
  if (!AUTHORITY_LABELS.includes(row.authorityLabel)) reasons.push('authorityLabel=' + JSON.stringify(row.authorityLabel) + ' is not final');
  if (!STATUSES.includes(row.status)) reasons.push('status=' + JSON.stringify(row.status) + ' is not final');
  for (const [label, text] of [
    ['title', row.title],
    ['canonicalRuleOrDefault', row.canonicalRuleOrDefault],
    ['runtimeExpectation', row.runtimeExpectation],
    ['publicDivergence.summary', row.publicDivergence && row.publicDivergence.summary]
  ]) {
    if (hasUnresolvedTextMarker(text)) reasons.push(label + ' contains unresolved/open/legacy wording');
  }
  if (row.status === 'runtime-handoff') for (const r of runtimeFieldGoalReasons(row.runtimeExpectation, 'runtimeExpectation')) reasons.push(r);
  else for (const r of goalWordingReasons(row.runtimeExpectation)) reasons.push('runtimeExpectation ' + r);
  return reasons;
}
const ITEM_TEXT_SKIP_KEYS = new Set(['id', 'componentId', 'targetClass', 'authorityLabel', 'status', 'evidenceConfidence', 'handoffIssue', 'openIssue', 'handoffIssues', 'openIssues', 'ruleIds', 'relatedRuleIds', 'semanticItemIds', 'signOffRef', 'issueRefs']);
function scanItemTextReasons(node, pathStr, reasons) {
  if (typeof node === 'string') {
    if (hasUnresolvedTextMarker(node)) reasons.push(pathStr + ' contains unresolved/open/legacy wording');
    return;
  }
  if (Array.isArray(node)) { node.forEach((v, i) => scanItemTextReasons(v, pathStr + '[' + i + ']', reasons)); return; }
  if (node && typeof node === 'object') {
    for (const [k, v] of Object.entries(node)) {
      if (ITEM_TEXT_SKIP_KEYS.has(k)) continue;
      scanItemTextReasons(v, pathStr ? pathStr + '.' + k : k, reasons);
    }
  }
}
function itemUnresolvedReasons(item) {
  const reasons = [];
  if (!TARGET_CLASSES.includes(item.targetClass)) reasons.push('targetClass=' + JSON.stringify(item.targetClass) + ' is not final');
  if (!AUTHORITY_LABELS.includes(item.authorityLabel)) reasons.push('authorityLabel=' + JSON.stringify(item.authorityLabel) + ' is not final');
  if (!STATUSES.includes(item.status)) reasons.push('status=' + JSON.stringify(item.status) + ' is not final');
  for (const comp of item.components || []) {
    const cw = 'component[' + (comp && comp.componentId ? comp.componentId : '?') + ']';
    if (!comp || typeof comp !== 'object') continue;
    if (!TARGET_CLASSES.includes(comp.targetClass)) reasons.push(cw + ' targetClass=' + JSON.stringify(comp.targetClass) + ' is not final');
    if (!AUTHORITY_LABELS.includes(comp.authorityLabel)) reasons.push(cw + ' authorityLabel=' + JSON.stringify(comp.authorityLabel) + ' is not final');
    if (!STATUSES.includes(comp.status)) reasons.push(cw + ' status=' + JSON.stringify(comp.status) + ' is not final');
  }
  scanItemTextReasons(item, '', reasons);
  const chkRuntime=(o,p)=>{if(!o||typeof o!=='object')return;if(Array.isArray(o)){o.forEach((v,i)=>chkRuntime(v,p+'['+i+']'));return;}for(const [k,v] of Object.entries(o)){if(k==='runtimeExpectation'&&typeof v==='string')for(const r of runtimeFieldGoalReasons(v,(p?p+'.':'')+k))reasons.push(r);else chkRuntime(v,p?p+'.'+k:k);}};chkRuntime(item,'');
  return reasons;
}
// semanticUnresolved = number of unresolved rule rows + unresolved semantic
// items (a semantic item with any unresolved component counts once).
function computeSemanticUnresolved(rows, semanticItems) {
  const rules = [];
  for (const row of rows || []) {
    const reasons = rowUnresolvedReasons(row || {});
    if (reasons.length) rules.push({ ruleId: row && row.ruleId ? row.ruleId : '?', reasons });
  }
  const items = [];
  for (const item of semanticItems || []) {
    const reasons = itemUnresolvedReasons(item || {});
    if (reasons.length) items.push({ id: item && item.id ? item.id : '?', reasons });
  }
  return { count: rules.length + items.length, rules, items };
}

// Collect every current-truth text field of a row or semantic item (same skip
// rules as scanItemTextReasons) for the reference-perfect zero-field scans.
function collectTextFields(node, pathStr, out, skipKeys) {
  if (typeof node === 'string') { out.push({ path: pathStr, text: node }); return; }
  if (Array.isArray(node)) { node.forEach((v, i) => collectTextFields(v, pathStr + '[' + i + ']', out, skipKeys)); return; }
  if (node && typeof node === 'object') {
    for (const [k, v] of Object.entries(node)) {
      if (skipKeys && skipKeys.has(k)) continue;
      collectTextFields(v, pathStr ? pathStr + '.' + k : k, out, skipKeys);
    }
  }
}
const ZERO_SCAN_ITEM_SKIP = new Set(['id', 'componentId', 'targetClass', 'authorityLabel', 'status', 'evidenceConfidence', 'handoffIssue', 'openIssue', 'handoffIssues', 'openIssues', 'ruleIds', 'relatedRuleIds', 'semanticItemIds', 'signOffRef', 'issueRefs', 'appliedRuleIds', 'affectedRuleIds', 'componentCount']);
const UNRESOLVED_DIVERGENCE_MARKERS = [
  /\bunresolved\b/i,
  /\bopen[- ]divergences?\b/i,
  /\bopen (?:question|reference|point)\b/i,
  /\bneeds?[- ]evidence\b/i,
  /\bTBD\b/i,
  /\bto be (?:decided|determined|confirmed|defined|resolved)\b/i,
  /\bremains? (?:open|undecided|unresolved|pending)\b/i,
  /\bcurrently open\b/i,
  /\bstill open\b/i
];
function hasUnresolvedDivergenceMarker(text) {
  return matchesAny(text, UNRESOLVED_DIVERGENCE_MARKERS);
}
function collectDivergenceUnresolved(divergences) {
  const details = [];
  for (const d of (divergences && divergences.divergences) || []) {
    if (UNRESOLVED_DIVERGENCE_CLASSIFICATIONS.includes(d.classification)) {
      details.push('divergence ' + d.id + ' classification=' + d.classification);
    } else if (hasUnresolvedDivergenceMarker(String(d.summary || '') + ' ' + String(d.canonicalOutcome || ''))) {
      details.push('divergence ' + d.id + ' carries unresolved/open wording');
    }
  }
  for (const dec of (divergences && divergences.decisionRegister) || []) {
    if (hasUnresolvedDivergenceMarker(String(dec.status || ''))) details.push('decision ' + dec.id + ' carries unresolved/open wording');
  }
  return details;
}
function collectReferencePerfectZeroInfo(rows, semanticItems, decisions, s) {
  const out = {
    semanticUnresolved: { count: 0, details: [] },
    referenceLimitations: { count: 0, details: [] },
    dataGaps: { count: 0, details: [] },
    openUnresolvedDivergences: { count: 0, details: [] },
    referenceProofDebt: { count: 0, details: [] },
    explicitCeiling: { count: 0, details: [] },
    C4OutOfScope: { count: 0, details: [] },
    mediumConfidenceOpen: { count: 0, details: [] },
    modelSyncDebt: { count: 0, details: [] }
  };
  const su = computeSemanticUnresolved(rows, semanticItems);
  out.semanticUnresolved = { count: su.count, details: [...su.rules.map((r) => 'rule ' + r.ruleId + ' (' + r.reasons.join('; ') + ')'), ...su.items.map((i) => 'item ' + i.id + ' (' + i.reasons.join('; ') + ')')] };
  const scanBucket = (field, patterns) => {
    const b = { count: 0, details: [], patterns };
    for (const row of rows || []) {
      const fields = [{ path: 'title', text: row.title }, { path: 'canonicalRuleOrDefault', text: row.canonicalRuleOrDefault }, { path: 'runtimeExpectation', text: row.runtimeExpectation }, { path: 'publicDivergence.summary', text: row.publicDivergence && row.publicDivergence.summary }];
      const bad = fields.filter((f) => matchesAny(f.text, patterns)).map((f) => f.path);
      if (bad.length) b.details.push('rule ' + row.ruleId + ' [' + bad.join(',') + ']');
    }
    for (const item of semanticItems || []) {
      const fields = [];
      collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
      const bad = fields.filter((f) => matchesAny(f.text, patterns)).map((f) => f.path);
      if (bad.length) b.details.push('item ' + item.id + ' [' + [...new Set(bad)].slice(0, 6).join(',') + ']');
    }
    b.count = b.details.length;
    out[field] = b;
  };
  scanBucket('referenceLimitations', LIMITATION_TEXT_PATTERNS);
  // dataGaps: data-gap wording + legacy data-handoff rows/items/components + data_gap divergences.
  {
    const b = { count: 0, details: [] };
    for (const row of rows || []) {
      const text = [row.title, row.canonicalRuleOrDefault, row.runtimeExpectation, row.publicDivergence && row.publicDivergence.summary].join(' ');
      if (row.status === 'data-handoff') b.details.push('rule ' + row.ruleId + ' status=data-handoff');
      else if (matchesAny(text, DATA_GAP_TEXT_PATTERNS)) b.details.push('rule ' + row.ruleId + ' data-gap wording');
    }
    for (const item of semanticItems || []) {
      const fields = [];
      collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
      if (item.status === 'data-handoff') b.details.push('item ' + item.id + ' status=data-handoff');
      else if (fields.some((f) => matchesAny(f.text, DATA_GAP_TEXT_PATTERNS))) b.details.push('item ' + item.id + ' data-gap wording');
      for (const comp of item.components || []) if (comp && comp.status === 'data-handoff') b.details.push('item ' + item.id + ' component ' + comp.componentId + ' status=data-handoff');
    }
    for (const d of (s && s.divergences && s.divergences.divergences) || []) {
      if (d.classification === 'data_gap' || d.classification === 'data_audit_pending') b.details.push('divergence ' + d.id + ' classification=' + d.classification);
    }
    b.count = b.details.length;
    out.dataGaps = b;
  }
  {
    const details = collectDivergenceUnresolved(s && s.divergences);
    out.openUnresolvedDivergences = { count: details.length, details };
  }
  {
    const b = { count: 0, details: [] };
    for (const row of rows || []) {
      if (EXPLICIT_CEILING_TEXT_PATTERNS.some((re) => re.test(String(row.title || '') + ' ' + String(row.canonicalRuleOrDefault || '') + ' ' + String(row.runtimeExpectation || '') + ' ' + String((row.publicDivergence && row.publicDivergence.summary) || ''))) || /explicit[- ]?ceiling|explicit\/default|explicit-default/i.test([row.targetClass, row.authorityLabel, row.status].join(' '))) b.details.push('rule ' + row.ruleId);
    }
    for (const item of semanticItems || []) {
      const fields = [];
      collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
      let bad = fields.some((f) => matchesAny(f.text, EXPLICIT_CEILING_TEXT_PATTERNS));
      for (const comp of item.components || []) if (comp && /explicit[- ]?ceiling|explicit\/default|explicit-default/i.test([comp.targetClass, comp.authorityLabel, comp.status].join(' '))) bad = true;
      if (bad || /explicit[- ]?ceiling|explicit\/default|explicit-default/i.test([item.targetClass, item.authorityLabel, item.status].join(' '))) b.details.push('item ' + item.id);
    }
    b.count = b.details.length;
    out.explicitCeiling = b;
  }
  {
    const b = { count: 0, details: [] };
    for (const row of rows || []) {
      if (OUT_OF_SCOPE_TEXT_PATTERNS.some((re) => re.test(String(row.title || '') + ' ' + String(row.canonicalRuleOrDefault || '') + ' ' + String(row.runtimeExpectation || '') + ' ' + String((row.publicDivergence && row.publicDivergence.summary) || ''))) || /out[- ]of[- ](?:scope|target)/i.test([row.targetClass, row.authorityLabel, row.status].join(' '))) b.details.push('rule ' + row.ruleId);
    }
    for (const item of semanticItems || []) {
      const fields = [];
      collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
      let bad = fields.some((f) => matchesAny(f.text, OUT_OF_SCOPE_TEXT_PATTERNS));
      for (const comp of item.components || []) if (comp && /out[- ]of[- ](?:scope|target)/i.test([comp.targetClass, comp.authorityLabel, comp.status].join(' '))) bad = true;
      if (bad || /out[- ]of[- ](?:scope|target)/i.test([item.targetClass, item.authorityLabel, item.status].join(' '))) b.details.push('item ' + item.id);
    }
    b.count = b.details.length;
    out.C4OutOfScope = b;
  }
  {
    const b = { count: 0, details: [] };
    for (const row of rows || []) if (!CONFIDENCES.includes(row.evidenceConfidence)) b.details.push('rule ' + row.ruleId + ' confidence=' + JSON.stringify(row.evidenceConfidence));
    for (const item of semanticItems || []) {
      if (!CONFIDENCES.includes(item.evidenceConfidence)) b.details.push('item ' + item.id + ' confidence=' + JSON.stringify(item.evidenceConfidence));
      for (const comp of item.components || []) if (comp && comp.evidenceConfidence !== undefined && !CONFIDENCES.includes(comp.evidenceConfidence)) b.details.push('item ' + item.id + ' component ' + comp.componentId + ' confidence=' + JSON.stringify(comp.evidenceConfidence));
    }
    b.count = b.details.length;
    out.mediumConfidenceOpen = b;
  }
  {
    const b = { count: 0, details: [] };
    const obligations = Array.isArray(decisions && decisions.runtimeEquivalenceObligations) ? decisions.runtimeEquivalenceObligations : [];
    const covered = new Set();
    for (const o of obligations) {
      if (!o || typeof o !== 'object') { b.details.push('invalid runtime-equivalence obligation entry'); continue; }
      for (const rid of Array.isArray(o.ruleIds) ? o.ruleIds : []) covered.add(rid);
      if (!RUNTIME_OBLIGATION_SCOPES.includes(o.scope)) b.details.push('obligation ' + (o.id || '?') + ' scope=' + JSON.stringify(o.scope) + ' (reference proof-debt item)');
    }
    const partialRules = ((s && s.registry && s.registry.rules) || []).filter((r) => r.refinementStatus === 'partial').map((r) => r.id);
    for (const rid of partialRules) if (!covered.has(rid)) b.details.push('rule ' + rid + ' partial refinement not covered by a runtime-equivalence obligation');
    for (const rid of (Array.isArray(decisions && decisions.referenceProofDebtRuleIds) ? decisions.referenceProofDebtRuleIds : [])) b.details.push('referenceProofDebtRuleIds contains ' + rid);
    b.count = b.details.length;
    out.referenceProofDebt = b;
  }
  {
    const b = { count: 0, details: [] };
    const raw = decisions && decisions.modelSyncDebt;
    if (typeof raw === 'number') { b.count = raw; if (raw !== 0) b.details.push('decisions.modelSyncDebt=' + raw); }
    else if (Array.isArray(raw)) { const open = raw.filter((e) => e && e.status === 'model-sync-debt').length; b.count = open; if (open) b.details.push('model-sync-debt items: ' + open); else b.details.push('modelSyncDebt must be numeric 0 (resolved MSD history belongs in notes/docs)'); }
    else if (raw !== undefined) { b.count = 1; b.details.push('modelSyncDebt must be numeric 0'); }
    out.modelSyncDebt = b;
  }
  return out;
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
    bridgedRuntimeEquivalence: bridged.filter((r) => r.refinementStatus === 'runtime-equivalence').length,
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
      bridgedRules: bridged.length,
      bridgedProven: bridged.filter((r) => r.refinementStatus === 'proven').length,
      bridgedRuntimeEquivalence: bridged.filter((r) => r.refinementStatus === 'runtime-equivalence').length,
      refinedRules: R.filter((r) => r.classification === 'refined').length,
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
  if (s.existingTests.totals.tests !== rep.existingTests.totals.tests || s.existingTests.totals.pass !== rep.existingTests.totals.pass || s.existingTests.totals.fail !== rep.existingTests.totals.fail) errors.push('existing-test-results disagree with conformance-report');
  if (s.existingTests.totals.tests <= 0 || s.existingTests.totals.fail !== 0 || s.existingTests.totals.pass !== s.existingTests.totals.tests || rep.existingTests.totals.fail !== 0 || rep.existingTests.totals.pass !== rep.existingTests.totals.tests || rep.existingTests.complete !== true || (s.existingTests.cargoExitCode !== undefined && s.existingTests.cargoExitCode !== 0)) errors.push('existing tests must all pass with 0 failures and complete=true');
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
  const internal = /internal (?:provisional )?canonical|four-build cross-check|internal reference review|four-build/i.test(authority)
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

function defaultConfidence(targetClass, gapStatus, divergenceClasses) {
  if (targetClass === 'C4-canonical-internal') return 'medium-high';
  if (targetClass === 'L2Solo-policy' || targetClass === 'configurable') return 'high';
  if (divergenceClasses.some((c) => ['unresolved_authority', 'data_gap', 'data_audit_pending', 'feature_gap'].includes(c)) || gapStatus === 'open') return 'medium';
  if (gapStatus === 'partial' || divergenceClasses.some((c) => ['implementation_gap', 'runtime_gap', 'reference_divergence', 'conservation_edge'].includes(c))) return 'medium-high';
  return 'high';
}

function defaultPublicDivergenceStatus(targetClass, count) {
  if (targetClass === 'L2Solo-policy' || targetClass === 'configurable') return 'policy-boundary';
  return count > 0 ? 'recorded-divergence' : 'none-recorded';
}

function defaultPublicDivergenceSummary(row, count, classes) {
  const issueRefs = row.issueRefs && row.issueRefs.length ? ' Tracking: ' + row.issueRefs.join(', ') + '.' : '';
  if (row.targetClass === 'L2Solo-policy' || row.targetClass === 'configurable') return 'L2Solo policy/configurable boundary; not a C4 rule; see policyBoundary.' + issueRefs;
  if (count > 0) return 'Recorded reference-divergence entries: ' + row.publicDivergence.divergenceIds.join(', ') + ' (' + classes.join(', ') + ').' + issueRefs;
  return 'No recorded reference-divergence entry; target follows ' + row.authorityLabel + ' authority.' + issueRefs;
}

function defaultRuntimeExpectation(row, rule) {
  const refs = row.issueRefs && row.issueRefs.length ? ' Tracked: ' + row.issueRefs.join(', ') + '.' : '';
  const title = String(rule.title || row.ruleId);
  if (row.status === 'runtime-handoff') return GOAL_V15_CANONICAL + ': align runtime behavior to the final reference target for this rule (' + title + '), update runtime conformance/oracle parity, and close the handoff.' + refs;
  return GOAL_V15_CANONICAL + ': no target change required; keep existing runtime behavior aligned to the final reference target (' + title + ') and keep oracle/vector parity.' + refs;
}

function validateRuntimeEquivalenceObligations(obligations, s, errors, where) {
  const ruleById = new Map(s.registry.rules.map((r) => [r.id, r]));
  if (!Array.isArray(obligations) || obligations.length === 0) {
    errors.push(where + ': runtimeEquivalenceObligations must be a non-empty array (separate Goal v15 one-pass clean-core runtime-equivalence obligations)');
    return;
  }
  const ids = new Set();
  for (const ob of obligations) {
    const w = where + '[' + (ob && ob.id ? ob.id : '?') + ']';
    if (!ob || typeof ob !== 'object' || Array.isArray(ob)) { errors.push(w + ': must be an object'); continue; }
    for (const f of ['id', 'title', 'group', 'scope', 'goal', 'ruleIds', 'obligation', 'closure', 'handoffIssues', 'semanticItemIds']) {
      if (!(f in ob)) errors.push(w + ': missing required field ' + f);
    }
    if (typeof ob.id !== 'string' || !ob.id.trim()) errors.push(w + ': id must be non-empty'); else if (ids.has(ob.id)) errors.push(w + ': duplicate id'); else ids.add(ob.id);
    for (const f of ['title', 'group', 'obligation', 'closure']) {
      if (typeof ob[f] !== 'string' || !ob[f].trim()) errors.push(w + ': ' + f + ' must be non-empty');
    }
    if (!RUNTIME_OBLIGATION_SCOPES.includes(ob.scope)) errors.push(w + ': scope must be one of ' + RUNTIME_OBLIGATION_SCOPES.join(', ') + ' (runtime-equivalence obligations only; reference proof-debt items are forbidden; got ' + JSON.stringify(ob.scope) + ')');
    if (typeof ob.goal !== 'string' || !GOAL_V15_RE.test(ob.goal)) errors.push(w + ': goal must name Goal v15 one-pass clean-core runtime; got ' + JSON.stringify(ob.goal));
    for (const r of goalWordingReasons(ob.goal)) errors.push(w + '.goal: ' + r);
    if (!Array.isArray(ob.ruleIds) || ob.ruleIds.length === 0) errors.push(w + ': ruleIds must be a non-empty array');
    else for (const rid of ob.ruleIds) if (!ruleById.has(rid)) errors.push(w + ': unknown rule ' + rid);
    for (const f of ['title', 'obligation', 'closure']) {
      if (typeof ob[f] === 'string' && hasTargetOpenMarker(ob[f])) errors.push(w + ': ' + f + ' contains open/TBD target wording');
      if (typeof ob[f] === 'string') for (const r of goalWordingReasons(ob[f])) errors.push(w + '.' + f + ': ' + r);
    }
    if (!Array.isArray(ob.handoffIssues)) errors.push(w + ': handoffIssues must be an array');
    else for (const u of ob.handoffIssues) if (!isIssueUrl(u)) errors.push(w + ': bad handoff issue ' + u);
    if (!Array.isArray(ob.semanticItemIds)) errors.push(w + ': semanticItemIds must be an array');
    else for (const a of ob.semanticItemIds) if (!SEMANTIC_IDS.includes(a)) errors.push(w + ': unknown semantic item ' + a);
  }
}

function readOptionalJson(root, rel) {
  const full = path.join(root, rel);
  if (!fs.existsSync(full)) return { present: false, value: null, error: null };
  try { return { present: true, value: JSON.parse(fs.readFileSync(full, 'utf8')), error: null }; }
  catch (e) { return { present: true, value: null, error: e.message }; }
}

function readLeanCompletenessInputs(root) {
  return {
    matrix: readOptionalJson(root, LEAN_COMPLETENESS_MATRIX),
    handoff: readOptionalJson(root, HANDOFF_PACK)
  };
}

function coverageCore(v) {
  if (typeof v === 'number' && Number.isFinite(v)) return v;
  if (!v || typeof v !== 'object' || Array.isArray(v)) return null;
  for (const k of ['rules', 'count', 'covered', 'bridged', 'ruleIds', 'rulesCovered']) {
    if (v[k] !== undefined) return Array.isArray(v[k]) ? v[k].length : (typeof v[k] === 'number' ? v[k] : null);
  }
  return null;
}

function compareCoverageObject(got, exp, where, errors) {
  if (got && typeof got === 'object' && !Array.isArray(got)) {
    if (exp && typeof exp === 'object' && !Array.isArray(exp)) {
      for (const [k, v] of Object.entries(got)) {
        if (exp[k] !== undefined && JSON.stringify(exp[k]) !== JSON.stringify(v)) errors.push(where + '.' + k + '=' + JSON.stringify(v) + ' disagrees with lean-completeness-matrix ' + JSON.stringify(exp[k]));
      }
      return;
    }
    const g = coverageCore(got), e = coverageCore(exp);
    if (g !== null && e !== null && g !== e) errors.push(where + '=' + g + ' disagrees with expected ' + e);
    return;
  }
  const g = coverageCore(got), e = coverageCore(exp);
  if (e !== null && g !== e) errors.push(where + '=' + JSON.stringify(got) + ' disagrees with expected ' + e);
}

function deriveRtoCoverage(decisions) {
  const obligations = Array.isArray(decisions.runtimeEquivalenceObligations) ? decisions.runtimeEquivalenceObligations : [];
  const ids = new Set();
  for (const ob of obligations) for (const rid of (ob && Array.isArray(ob.ruleIds) ? ob.ruleIds : [])) ids.add(rid);
  return { rtoGroups: obligations.length, ruleIds: ids.size, ruleIdSet: ids };
}

function summarizeLeanCompletenessMatrix(lcMatrix, s, decisions, counts, errors) {
  const where = 'lean-completeness-matrix.json';
  if (!lcMatrix || typeof lcMatrix !== 'object' || Array.isArray(lcMatrix)) { errors.push(where + ': root must be an object'); return null; }
  const rows = Array.isArray(lcMatrix.rules) ? lcMatrix.rules : (Array.isArray(lcMatrix.rows) ? lcMatrix.rows : null);
  if (!rows) { errors.push(where + ': rules/rows array missing'); return null; }
  const ruleById = new Map(s.registry.rules.map((r) => [r.id, r]));
  const rtoCoverage = deriveRtoCoverage(decisions);
  const rtoGroupIds = new Set((decisions.runtimeEquivalenceObligations || []).map((o) => o.id));
  const classification = Object.fromEntries(LEAN_CLASSIFICATIONS.map((k) => [k, 0]));
  const byId = new Map();
  let unbridgedBridgeableNow = 0;
  let unexplainedLeanGaps = 0;
  let pureLeanGapRows = 0;
  let p3ClosedRows = 0;
  let fakeBridgeRows = 0;
  for (const row of rows) {
    const rid = row && (row.ruleId || row.id);
    const w = where + '[' + (rid || '?') + ']';
    if (!row || typeof row !== 'object' || Array.isArray(row)) { errors.push(w + ': row must be an object'); continue; }
    if (typeof rid !== 'string' || !ruleById.has(rid)) { errors.push(w + ': unknown/missing ruleId'); continue; }
    if (byId.has(rid)) { errors.push(w + ': duplicate ruleId'); continue; }
    byId.set(rid, row);
    const cls = row.classification || row.completeness || row.leanCompletenessClass || row.leanCompleteness;
    if (!LEAN_CLASSIFICATIONS.includes(cls)) errors.push(w + ': invalid classification ' + JSON.stringify(cls) + ' (allowed ' + LEAN_CLASSIFICATIONS.join(', ') + ')');
    else classification[cls] += 1;
    const reason = row.reason !== undefined ? row.reason : (row.rationale !== undefined ? row.rationale : (row.explanation !== undefined ? row.explanation : (row.why !== undefined ? row.why : row.notes)));
    const reasonText = typeof reason === 'string' ? reason.trim() : '';
    if (!reasonText) errors.push(w + ': classification requires non-empty reason/rationale');
    const rtoList = [];
    for (const k of ['rtoId', 'rtoGroupId']) if (typeof row[k] === 'string') rtoList.push(row[k]);
    if (row.rto && typeof row.rto === 'object' && !Array.isArray(row.rto) && typeof row.rto.id === 'string') rtoList.push(row.rto.id);
    if (Array.isArray(row.rtoIds)) for (const v of row.rtoIds) if (typeof v === 'string') rtoList.push(v);
    for (const r of rtoList) if (!/^RTO-\d\d$/.test(r) || !rtoGroupIds.has(r)) errors.push(w + ': invalid/unknown RTO citation ' + JSON.stringify(r));
    if (cls === 'runtime-dependent-bridge' && rtoList.length === 0) errors.push(w + ': runtime-dependent-bridge must cite an RTO group');
    const policyText = reasonText + ' ' + String(row.policyRationale || '') + ' ' + String(row.policyReference || '') + ' ' + String(row.policy || '') + ' ' + String(row.boundary || '');
    if (cls === 'policy' && !/policy|L2Solo|configurable|extension|non-C4|product|simulation/i.test(policyText)) errors.push(w + ': policy classification must cite policy rationale');
    const rule = ruleById.get(rid) || {};
    const leanLayer = row.leanLayerStatus !== undefined ? row.leanLayerStatus : (row.leanStatus !== undefined ? row.leanStatus : (row.leanCoverageStatus !== undefined ? row.leanCoverageStatus : row.coverageStatus));
    const leanGap = ['none', 'partial', 'unsupported'].includes(leanLayer);
    if (leanGap) {
      if (cls === 'lean-model-complete') errors.push(w + ': lean-model-complete contradicts ' + JSON.stringify(leanLayer) + ' Lean-layer status');
      if (!reasonText) unexplainedLeanGaps += 1;
      if (cls === 'runtime-dependent-bridge' && rtoList.length === 0) unexplainedLeanGaps += 1;
    }
    if (cls === 'bridgeable-now') {
      const rowEvidence = row.bridgedNow === true || row.bridgeNow === true || row.bridged === true || (row.bridge && typeof row.bridge === 'object' && row.bridge.existingBridge === true) || (typeof row.bridgeModule === 'string' && row.bridgeModule.trim()) || (typeof row.refinementModule === 'string' && row.refinementModule.trim()) || row.bridgeStatus === 'proven' || row.bridgeStatus === 'runtime-equivalence' || row.refinementStatus === 'proven' || row.refinementStatus === 'runtime-equivalence' || (Array.isArray(row.bridgeTheorems) && row.bridgeTheorems.length > 0) || (Array.isArray(row.theorems) && row.theorems.length > 0);
      const registryBridged = !!(rule.refinementStatus && rule.refinementStatus !== 'none');
      if (!rowEvidence && !registryBridged) { unbridgedBridgeableNow += 1; errors.push(w + ': bridgeable-now has no bridge evidence (must be bridged now; no unbridged bridgeable-now)'); }
    }
    if (row.pureLeanGap === true || row.leanGap === true) pureLeanGapRows += 1;
    if (row.fakeBridge === true) fakeBridgeRows += 1;
    if (row.p3Closed === true) p3ClosedRows += 1;
  }
  for (const id of ruleById.keys()) if (!byId.has(id)) errors.push(where + ': missing rule ' + id);
  if (rows.length !== ruleById.size || byId.size !== ruleById.size) errors.push(where + ': expected ' + ruleById.size + ' unique classified rules, found ' + rows.length + ' rows / ' + byId.size + ' unique');
  const sum = Object.values(classification).reduce((a, b) => a + b, 0);
  if (sum !== ruleById.size) errors.push(where + ': classification counts sum to ' + sum + ' (must be ' + ruleById.size + ')');
  const explicit = (lcMatrix.counts && (lcMatrix.counts.classification || lcMatrix.counts.byClassification || (typeof lcMatrix.counts.policy === 'number' ? lcMatrix.counts : null))) || lcMatrix.classification || (lcMatrix.summary && lcMatrix.summary.classification);
  if (explicit && typeof explicit === 'object' && !Array.isArray(explicit)) {
    for (const k of LEAN_CLASSIFICATIONS) if (explicit[k] !== undefined && explicit[k] !== classification[k]) errors.push(where + ': declared classification.' + k + '=' + JSON.stringify(explicit[k]) + ' disagrees with derived ' + classification[k]);
    for (const k of Object.keys(explicit)) if (typeof explicit[k] === 'number' && !LEAN_CLASSIFICATIONS.includes(k)) errors.push(where + ': unknown classification key ' + JSON.stringify(k));
  }
  for (const k of ['c4SpecAudits', 'c4RefinementAudits', 'ruleTheoremClaims']) {
    if (lcMatrix[k] !== undefined && typeof lcMatrix[k] === 'number' && counts.formal && lcMatrix[k] !== counts.formal[k]) errors.push(where + ': ' + k + '=' + lcMatrix[k] + ' disagrees with computed ' + counts.formal[k]);
  }
  for (const k of ['c4RefinementModules', 'refinementModules']) {
    if (lcMatrix[k] !== undefined && typeof lcMatrix[k] === 'number' && counts.formal && lcMatrix[k] !== counts.formal.refinementModules) errors.push(where + ': ' + k + '=' + lcMatrix[k] + ' disagrees with computed ' + counts.formal.refinementModules);
  }
  const fakeBridgeVal = lcMatrix.fakeBridges !== undefined ? lcMatrix.fakeBridges : (lcMatrix.fakeBridgeAudit ? lcMatrix.fakeBridgeAudit.fakeBridges : undefined);
  if (fakeBridgeVal !== undefined) { const n = Array.isArray(fakeBridgeVal) ? fakeBridgeVal.length : fakeBridgeVal; if (n !== 0) errors.push(where + ': fakeBridges must be 0'); }
  if (lcMatrix.fakeBridgeCount !== undefined && lcMatrix.fakeBridgeCount !== 0) errors.push(where + ': fakeBridgeCount must be 0');
  if (fakeBridgeRows > 0) errors.push(where + ': ' + fakeBridgeRows + ' row(s) marked fakeBridge=true; fake bridges are forbidden');
  if (lcMatrix.pureLeanGapsRemaining !== undefined && lcMatrix.pureLeanGapsRemaining !== 0) errors.push(where + ': pureLeanGapsRemaining must be 0');
  if (lcMatrix.pureLeanGapCount !== undefined && lcMatrix.pureLeanGapCount !== 0) errors.push(where + ': pureLeanGapCount must be 0');
  if (lcMatrix.modelProofCoverage && typeof lcMatrix.modelProofCoverage === 'object') {
    for (const k of ['leanLayerGaps', 'rulesWithLeanModelGap', 'openLeanGaps']) if (lcMatrix.modelProofCoverage[k] !== undefined && lcMatrix.modelProofCoverage[k] !== 0) errors.push(where + ': modelProofCoverage.' + k + ' must be 0');
    const lls = lcMatrix.modelProofCoverage.leanLayerStatuses;
    if (lls && typeof lls === 'object') for (const k of ['none', 'partial', 'unsupported']) if (lls[k] !== undefined && lls[k] !== 0) errors.push(where + ': modelProofCoverage.leanLayerStatuses.' + k + ' must be 0 (every Lean-layer gap must be closed/classified)');
  }
  if (pureLeanGapRows > 0) errors.push(where + ': ' + pureLeanGapRows + ' row(s) flagged pureLeanGap=true; pureLeanGapsRemaining must be 0');
  const p3Val = lcMatrix.p3Closed !== undefined ? lcMatrix.p3Closed : (lcMatrix.p3Closures !== undefined ? lcMatrix.p3Closures : (lcMatrix.p3ClosedCount !== undefined ? lcMatrix.p3ClosedCount : undefined));
  if (p3Val !== undefined) { const n = Array.isArray(p3Val) ? p3Val.length : p3Val; if (n !== 3) errors.push(where + ': p3Closed must be 3'); }
  else if (p3ClosedRows !== 3) errors.push(where + ': p3Closed count is not recorded (expected 3); found ' + p3ClosedRows + ' p3Closed row(s)');
  if (lcMatrix.status !== undefined && !['reference-perfect', ...LEAN_COMPLETENESS_STATUSES].includes(lcMatrix.status)) errors.push(where + ': status must be reference-perfect, lean-complete or lean-maximal; got ' + JSON.stringify(lcMatrix.status));
  if (Array.isArray(lcMatrix.pureLeanGaps)) {
    for (const g of lcMatrix.pureLeanGaps) if (!g || (g.closed !== true && g.status !== 'closed')) errors.push(where + ': pureLeanGap ' + JSON.stringify(g && g.id ? g.id : '?') + ' is not closed; pureLeanGapsRemaining must be 0');
  }
  for (const [k, exp] of [['bridgedRules', counts.formal.bridgedRules], ['bridgedProven', counts.formal.bridgedProven], ['bridgedRuntimeEquivalence', counts.formal.bridgedRuntimeEquivalence], ['refinedRules', counts.formal.refinedRules]]) {
    if (Array.isArray(lcMatrix[k]) && lcMatrix[k].length !== exp) errors.push(where + ': ' + k + ' array length ' + lcMatrix[k].length + ' disagrees with computed ' + exp);
  }
  if (lcMatrix.rtoCoverage && typeof lcMatrix.rtoCoverage === 'object') {
    const rc = lcMatrix.rtoCoverage;
    const rtoGroupCount = rc.rtoGroups !== undefined ? rc.rtoGroups : rc.groupCount;
    if (rtoGroupCount !== undefined && rtoGroupCount !== RTO_GROUP_COUNT) errors.push(where + ': rtoCoverage.rtoGroups must be ' + RTO_GROUP_COUNT + '; got ' + JSON.stringify(rtoGroupCount));
    if (rc.ruleIds !== undefined && rc.ruleIds !== RTO_RULE_ID_COUNT) errors.push(where + ': rtoCoverage.ruleIds must be ' + RTO_RULE_ID_COUNT + '; got ' + JSON.stringify(rc.ruleIds));
    if (Array.isArray(rc.groupIds)) { const exp = (decisions.runtimeEquivalenceObligations || []).map((o) => o.id); if (JSON.stringify([...rc.groupIds].sort()) !== JSON.stringify([...exp].sort())) errors.push(where + ': rtoCoverage.groupIds disagree with decisions RTO groups'); }
  }
  return {
    matrix: lcMatrix, rowsById: byId, classification, totalRules: rows.length,
    unbridgedBridgeableNow, unexplainedLeanGaps, pureLeanGapRows, p3ClosedRows,
    modelProofCoverageDerived: classification['lean-model-complete'],
    bridgeCoverageDerived: classification['bridgeable-now']
  };
}

function validateHandoffPack(handoff, s, decisions, rtoCoverage, errors) {
  const w = 'lean-to-rust-handoff.json';
  if (!handoff || typeof handoff !== 'object' || Array.isArray(handoff)) { errors.push(w + ': root must be an object'); return false; }
  const ruleIds = new Set(s.registry.rules.map((r) => r.id));
  if (handoff.schemaVersion !== 1) errors.push(w + ': schemaVersion must be 1');
  if (handoff.schema !== 'c4-lean-to-rust-handoff/v1') errors.push(w + ': schema must be c4-lean-to-rust-handoff/v1');
  if (handoff.readyForGoalV15 !== true) errors.push(w + ': readyForGoalV15 must be true');
  if (handoff.readyForRuntime !== undefined && handoff.readyForRuntime !== true) errors.push(w + ': readyForRuntime must be true when present');
  if (handoff.publicSafe !== undefined && handoff.publicSafe !== true) errors.push(w + ': publicSafe must be true when present');
  if (handoff.readyForGoalV14 !== undefined && handoff.readyForGoalV14 !== true) errors.push(w + ': readyForGoalV14 must be true when present');
  const expectedIds = rtoCoverage.ruleIdSet;
  if (rtoCoverage.rtoGroups !== RTO_GROUP_COUNT) errors.push('decisions.runtimeEquivalenceObligations must contain 10 RTO groups for readyForGoalV15; found ' + rtoCoverage.rtoGroups);
  if (expectedIds.size !== RTO_RULE_ID_COUNT) errors.push('decisions.runtimeEquivalenceObligations must cover ' + RTO_RULE_ID_COUNT + ' unique rule ids for readyForGoalV15; found ' + expectedIds.size);
  const rtoGroups = handoff.rtoGroups;
  if (!Array.isArray(rtoGroups) || rtoGroups.length !== RTO_GROUP_COUNT) errors.push(w + ': rtoGroups must contain ' + RTO_GROUP_COUNT + ' RTO groups; got ' + (Array.isArray(rtoGroups) ? rtoGroups.length : 'non-array'));
  const groupIds = new Set();
  const groupRuleIds = new Set();
  for (const g of (Array.isArray(rtoGroups) ? rtoGroups : [])) {
    const gw = w + '.rtoGroups[' + (g && g.id ? g.id : '?') + ']';
    if (!g || typeof g !== 'object' || Array.isArray(g)) { errors.push(gw + ': must be an object'); continue; }
    if (typeof g.id !== 'string' || !/^RTO-\d\d$/.test(g.id)) errors.push(gw + ': invalid id');
    else if (groupIds.has(g.id)) errors.push(gw + ': duplicate group id');
    else groupIds.add(g.id);
    if (!Array.isArray(g.ruleIds) || g.ruleIds.length === 0) errors.push(gw + ': ruleIds must be non-empty');
    else {
      const uniq = new Set(g.ruleIds);
      if (uniq.size !== g.ruleIds.length) errors.push(gw + ': duplicate ruleIds');
      for (const rid of g.ruleIds) { groupRuleIds.add(rid); if (typeof rid !== 'string' || !ruleIds.has(rid)) errors.push(gw + ': unknown rule id ' + JSON.stringify(rid)); }
      if (g.ruleCount !== undefined && g.ruleCount !== g.ruleIds.length) errors.push(gw + ': ruleCount drift');
    }
    for (const f of ['title', 'group', 'scope', 'obligation', 'closure']) if (g[f] !== undefined && (typeof g[f] !== 'string' || !g[f].trim())) errors.push(gw + ': ' + f + ' must be non-empty when present');
    if (g.goal !== undefined && !GOAL_V15_RE.test(String(g.goal))) errors.push(gw + ': goal must name Goal v15 one-pass clean-core runtime when present');
  }
  const expectedGroups = (decisions.runtimeEquivalenceObligations || []).map((o) => o.id);
  for (const id of expectedGroups) if (!groupIds.has(id)) errors.push(w + ': missing RTO group ' + id + ' present in decisions.runtimeEquivalenceObligations');
  for (const id of groupIds) if (!expectedGroups.includes(id)) errors.push(w + ': extra RTO group ' + id + ' not present in decisions.runtimeEquivalenceObligations');
  if (groupRuleIds.size !== RTO_RULE_ID_COUNT) errors.push(w + ': rtoGroups ruleIds union must cover ' + RTO_RULE_ID_COUNT + ' unique ids; got ' + groupRuleIds.size);
  for (const rid of expectedIds) if (!groupRuleIds.has(rid)) errors.push(w + ': missing RTO rule id from rtoGroups: ' + rid);
  for (const rid of groupRuleIds) if (!expectedIds.has(rid)) errors.push(w + ': extra RTO rule id not in decisions.runtimeEquivalenceObligations: ' + rid);
  if (!Array.isArray(handoff.ruleIds)) errors.push(w + ': ruleIds must be an array');
  else {
    const set = new Set(handoff.ruleIds);
    if (set.size !== handoff.ruleIds.length) errors.push(w + ': top-level ruleIds contains duplicates');
    if (handoff.ruleIds.length !== RTO_RULE_ID_COUNT || set.size !== RTO_RULE_ID_COUNT) errors.push(w + ': top-level ruleIds must be ' + RTO_RULE_ID_COUNT + ' unique ids; got ' + handoff.ruleIds.length + '/' + set.size);
    if (JSON.stringify([...set].sort()) !== JSON.stringify([...expectedIds].sort())) errors.push(w + ': top-level ruleIds set differs from decisions RTO union');
  }
  if (!Array.isArray(handoff.rules) || handoff.rules.length !== RTO_RULE_ID_COUNT) errors.push(w + ': rules must contain ' + RTO_RULE_ID_COUNT + ' entries; got ' + (Array.isArray(handoff.rules) ? handoff.rules.length : 'non-array'));
  else {
    const rset = new Set();
    for (const rr of handoff.rules) {
      if (!rr || typeof rr !== 'object' || typeof rr.ruleId !== 'string') { errors.push(w + ': rules entry missing ruleId'); continue; }
      if (rset.has(rr.ruleId)) errors.push(w + ': duplicate rules entry ' + rr.ruleId); else rset.add(rr.ruleId);
      if (!expectedIds.has(rr.ruleId)) errors.push(w + ': rules entry not in RTO set ' + rr.ruleId);
      if (rr.rtoId !== undefined && (typeof rr.rtoId !== 'string' || !groupIds.has(rr.rtoId))) errors.push(w + ': rules[' + rr.ruleId + '] has invalid rtoId ' + JSON.stringify(rr.rtoId));
    }
    if (rset.size !== RTO_RULE_ID_COUNT || JSON.stringify([...rset].sort()) !== JSON.stringify([...expectedIds].sort())) errors.push(w + ': rules ruleId set differs from decisions RTO union');
  }
  if (handoff.counts && typeof handoff.counts === 'object') {
    for (const [k, exp] of [['rtoGroups', RTO_GROUP_COUNT], ['ruleIds', RTO_RULE_ID_COUNT], ['uniqueRuleIds', RTO_RULE_ID_COUNT]]) {
      if (handoff.counts[k] !== undefined && handoff.counts[k] !== exp) errors.push(w + ': counts.' + k + ' must be ' + exp + '; got ' + JSON.stringify(handoff.counts[k]));
    }
  }
  return true;
}

function validateLeanCompletenessInputs(lcInputs, s, decisions, counts, errors) {
  const rtoCoverage = deriveRtoCoverage(decisions);
  let lcSummary = null;
  if (!lcInputs.matrix.present) errors.push('lean-completeness-matrix.json: missing required file ' + LEAN_COMPLETENESS_MATRIX + ' (readyForGoalV15 gate)');
  else if (lcInputs.matrix.error) errors.push(LEAN_COMPLETENESS_MATRIX + ': invalid JSON: ' + lcInputs.matrix.error);
  else lcSummary = summarizeLeanCompletenessMatrix(lcInputs.matrix.value, s, decisions, counts, errors);
  if (!lcInputs.handoff.present) errors.push('lean-to-rust-handoff.json: missing required file ' + HANDOFF_PACK + ' (readyForGoalV15 gate)');
  else if (lcInputs.handoff.error) errors.push(HANDOFF_PACK + ': invalid JSON: ' + lcInputs.handoff.error);
  else validateHandoffPack(lcInputs.handoff.value, s, decisions, rtoCoverage, errors);
  return { lcSummary, rtoCoverage };
}

function validateLeanCompletenessMetadata(lc, s, decisions, counts, lcSummary, rtoCoverage, errors) {
  const w = 'runtime-target-decisions.json: leanCompleteness';
  if (!lc || typeof lc !== 'object' || Array.isArray(lc)) { errors.push(w + ' must be an object'); return; }
  const required = ['status', 'matrix', 'handoffPack', 'totalRules', 'leanModelComplete', 'bridgeableNow', 'bridgeableNowBridged', 'unbridgedBridgeableNow', 'runtimeDependentBridge', 'policy', 'classification', 'modelProofCoverage', 'bridgeCoverage', 'bridgedRules', 'bridgedProven', 'bridgedRuntimeEquivalence', 'refinedRules', 'c4SpecAudits', 'c4RefinementAudits', 'refinementModules', 'ruleTheoremClaims', 'pureLeanGapsRemaining', 'p3Closed', 'fakeBridges', 'rtoGroups', 'rtoRuleIds', 'rtoCoverage', 'nonRtoResiduals', 'readyForGoalV15'];
  for (const k of required) if (!(k in lc)) errors.push(w + ': missing field ' + k);
  if (!LEAN_COMPLETENESS_STATUSES.includes(lc.status)) errors.push(w + '.status must be lean-complete (or lean-maximal); got ' + JSON.stringify(lc.status));
  if (lc.matrix !== LEAN_COMPLETENESS_MATRIX) errors.push(w + '.matrix must be ' + LEAN_COMPLETENESS_MATRIX);
  if (lc.handoffPack !== HANDOFF_PACK) errors.push(w + '.handoffPack must be ' + HANDOFF_PACK);
  if (lc.totalRules !== counts.rules) errors.push(w + '.totalRules must be ' + counts.rules + '; got ' + JSON.stringify(lc.totalRules));
  if (lc.readyForGoalV15 !== true) errors.push(w + '.readyForGoalV15 must be true');
  if (!lc.classification || typeof lc.classification !== 'object' || Array.isArray(lc.classification)) errors.push(w + '.classification must be an object');
  else {
    for (const k of LEAN_CLASSIFICATIONS) if (typeof lc.classification[k] !== 'number' || lc.classification[k] < 0) errors.push(w + '.classification.' + k + ' must be a non-negative number');
    for (const k of Object.keys(lc.classification)) if (!LEAN_CLASSIFICATIONS.includes(k)) errors.push(w + '.classification contains unsupported key ' + JSON.stringify(k));
    const sum = LEAN_CLASSIFICATIONS.reduce((acc, k) => acc + (typeof lc.classification[k] === 'number' ? lc.classification[k] : 0), 0);
    if (sum !== counts.rules) errors.push(w + '.classification must sum to ' + counts.rules + '; got ' + sum);
    if (lcSummary) for (const k of LEAN_CLASSIFICATIONS) if (lc.classification[k] !== lcSummary.classification[k]) errors.push(w + '.classification.' + k + '=' + JSON.stringify(lc.classification[k]) + ' disagrees with lean-completeness-matrix derived ' + lcSummary.classification[k]);
  }
  if (lc.classification && typeof lc.classification === 'object') {
    for (const [f, k] of [['leanModelComplete', 'lean-model-complete'], ['bridgeableNow', 'bridgeable-now'], ['runtimeDependentBridge', 'runtime-dependent-bridge'], ['policy', 'policy']]) {
      if (lc[f] !== lc.classification[k]) errors.push(w + '.' + f + '=' + JSON.stringify(lc[f]) + ' disagrees with classification.' + k + '=' + JSON.stringify(lc.classification[k]));
    }
  }
  if (lc.bridgeableNowBridged !== undefined && lc.unbridgedBridgeableNow !== undefined && (lc.bridgeableNowBridged + lc.unbridgedBridgeableNow) !== lc.bridgeableNow) errors.push(w + '.bridgeableNowBridged + unbridgedBridgeableNow must equal bridgeableNow (' + lc.bridgeableNow + ')');
  if (lc.unbridgedBridgeableNow !== 0) errors.push(w + '.unbridgedBridgeableNow must be 0 for readyForGoalV15; got ' + JSON.stringify(lc.unbridgedBridgeableNow));
  if (lcSummary) {
    if (lc.unbridgedBridgeableNow !== lcSummary.unbridgedBridgeableNow) errors.push(w + '.unbridgedBridgeableNow=' + JSON.stringify(lc.unbridgedBridgeableNow) + ' disagrees with lean-completeness-matrix derived ' + lcSummary.unbridgedBridgeableNow);
    if (lcSummary.unbridgedBridgeableNow !== 0) errors.push(w + ': ' + lcSummary.unbridgedBridgeableNow + ' unbridged bridgeable-now rule(s) present in lean-completeness-matrix');
  }
  const expectedFormal = {
    bridgedRules: counts.bridgedRules, bridgedProven: counts.bridgedProven, bridgedRuntimeEquivalence: counts.formal.bridgedRuntimeEquivalence,
    refinedRules: counts.refinedRules, c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits,
    refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims
  };
  for (const [k, exp] of Object.entries(expectedFormal)) if (lc[k] !== exp) errors.push(w + '.' + k + '=' + JSON.stringify(lc[k]) + ' disagrees with computed ' + JSON.stringify(exp));
  if (lc.pureLeanGapsRemaining !== 0) errors.push(w + '.pureLeanGapsRemaining must be 0; got ' + JSON.stringify(lc.pureLeanGapsRemaining));
  if (lc.p3Closed !== 3) errors.push(w + '.p3Closed must be 3; got ' + JSON.stringify(lc.p3Closed));
  if (lc.fakeBridges !== 0) errors.push(w + '.fakeBridges must be 0; got ' + JSON.stringify(lc.fakeBridges));
  if (!lc.rtoCoverage || typeof lc.rtoCoverage !== 'object' || Array.isArray(lc.rtoCoverage)) errors.push(w + '.rtoCoverage must be an object');
  else {
    if (lc.rtoCoverage.rtoGroups !== RTO_GROUP_COUNT) errors.push(w + '.rtoCoverage.rtoGroups must be ' + RTO_GROUP_COUNT + '; got ' + JSON.stringify(lc.rtoCoverage.rtoGroups));
    if (lc.rtoCoverage.ruleIds !== RTO_RULE_ID_COUNT) errors.push(w + '.rtoCoverage.ruleIds must be ' + RTO_RULE_ID_COUNT + '; got ' + JSON.stringify(lc.rtoCoverage.ruleIds));
    if (lc.rtoCoverage.rtoGroups !== rtoCoverage.rtoGroups) errors.push(w + '.rtoCoverage.rtoGroups=' + JSON.stringify(lc.rtoCoverage.rtoGroups) + ' disagrees with decisions RTO groups ' + rtoCoverage.rtoGroups);
    if (lc.rtoCoverage.ruleIds !== rtoCoverage.ruleIds) errors.push(w + '.rtoCoverage.ruleIds=' + JSON.stringify(lc.rtoCoverage.ruleIds) + ' disagrees with decisions RTO union ' + rtoCoverage.ruleIds);
  }
  if (lc.rtoGroups !== RTO_GROUP_COUNT) errors.push(w + '.rtoGroups must be ' + RTO_GROUP_COUNT + '; got ' + JSON.stringify(lc.rtoGroups));
  if (lc.rtoRuleIds !== RTO_RULE_ID_COUNT) errors.push(w + '.rtoRuleIds must be ' + RTO_RULE_ID_COUNT + '; got ' + JSON.stringify(lc.rtoRuleIds));
  if (!Array.isArray(lc.nonRtoResiduals) || lc.nonRtoResiduals.length === 0) errors.push(w + '.nonRtoResiduals must be a non-empty array');
  else {
    for (const x of lc.nonRtoResiduals) if (typeof x !== 'string' || !x.trim()) errors.push(w + '.nonRtoResiduals entries must be non-empty strings');
    const matrix = (lcSummary && lcSummary.matrix) || {};
    const outside = Array.isArray(matrix.runtimeObligationsOutsideRto) ? matrix.runtimeObligationsOutsideRto : [];
    for (const o of outside) {
      const rid = o && typeof o === 'object' ? o.ruleId : o;
      if (typeof rid === 'string' && !lc.nonRtoResiduals.some((x) => x === rid || x.startsWith(rid + '#'))) errors.push(w + '.nonRtoResiduals missing non-RTO residual ' + rid + ' from lean-completeness-matrix');
    }
  }
  const matrix = (lcSummary && lcSummary.matrix) || {};
  const matrixModelCov = matrix.modelProofCoverage !== undefined ? matrix.modelProofCoverage : (matrix.modelCoverage !== undefined ? matrix.modelCoverage : (matrix.coverage && matrix.coverage.modelProofCoverage));
  if (lc.modelProofCoverage === undefined || lc.modelProofCoverage === null) errors.push(w + '.modelProofCoverage is required');
  else if (matrixModelCov !== undefined) compareCoverageObject(lc.modelProofCoverage, matrixModelCov, w + '.modelProofCoverage', errors);
  else {
    const gotModelCov = coverageCore(lc.modelProofCoverage);
    const expModelCov = lcSummary ? lcSummary.modelProofCoverageDerived : null;
    if (gotModelCov === null) errors.push(w + '.modelProofCoverage must be a number or object with rules/count when lean-completeness-matrix has no modelProofCoverage; got ' + JSON.stringify(lc.modelProofCoverage));
    else if (expModelCov !== null && gotModelCov !== expModelCov) errors.push(w + '.modelProofCoverage=' + gotModelCov + ' disagrees with expected ' + expModelCov);
  }
  const matrixBridgeCov = matrix.bridgeCoverage !== undefined ? matrix.bridgeCoverage : (matrix.coverage && matrix.coverage.bridgeCoverage);
  if (lc.bridgeCoverage === undefined || lc.bridgeCoverage === null) errors.push(w + '.bridgeCoverage is required');
  else if (matrixBridgeCov !== undefined) compareCoverageObject(lc.bridgeCoverage, matrixBridgeCov, w + '.bridgeCoverage', errors);
  else {
    const gotBridgeCov = coverageCore(lc.bridgeCoverage);
    const expBridgeCov = lcSummary ? lcSummary.bridgeCoverageDerived : null;
    if (gotBridgeCov === null) errors.push(w + '.bridgeCoverage must be a number or object with rules/count when lean-completeness-matrix has no bridgeCoverage; got ' + JSON.stringify(lc.bridgeCoverage));
    else if (expBridgeCov !== null && gotBridgeCov !== expBridgeCov) errors.push(w + '.bridgeCoverage=' + gotBridgeCov + ' disagrees with expected ' + expBridgeCov);
  }
}

function validateLeanCompletenessGate(matrix, s, decisions, counts, lcInputs, lcSummary, rtoCoverage, errors) {
  const where = 'readyForGoalV15 gate';
  if (decisions.readyForGoalV15 !== true) { errors.push(where + ': decisions.readyForGoalV15 must be true'); return; }
  if (!lcInputs.matrix.present) errors.push(where + ': ' + LEAN_COMPLETENESS_MATRIX + ' is missing (required)');
  else if (lcInputs.matrix.error) errors.push(where + ': ' + LEAN_COMPLETENESS_MATRIX + ' invalid JSON: ' + lcInputs.matrix.error);
  if (!lcInputs.handoff.present) errors.push(where + ': ' + HANDOFF_PACK + ' is missing (required)');
  else if (lcInputs.handoff.error) errors.push(where + ': ' + HANDOFF_PACK + ' invalid JSON: ' + lcInputs.handoff.error);
  if (lcSummary) {
    if (lcSummary.totalRules !== counts.rules) errors.push(where + ': lean-completeness-matrix classifies ' + lcSummary.totalRules + ' rules (must be ' + counts.rules + ')');
    if (lcSummary.unbridgedBridgeableNow !== 0) errors.push(where + ': ' + lcSummary.unbridgedBridgeableNow + ' unbridged bridgeable-now rule(s) remain');
    if (lcSummary.unexplainedLeanGaps !== 0) errors.push(where + ': ' + lcSummary.unexplainedLeanGaps + ' none/partial/unsupported Lean-layer gap(s) are unexplained');
    if (lcSummary.pureLeanGapRows !== 0) errors.push(where + ': ' + lcSummary.pureLeanGapRows + ' pure Lean gap(s) remain');
  }
  if (rtoCoverage.rtoGroups !== RTO_GROUP_COUNT) errors.push(where + ': expected ' + RTO_GROUP_COUNT + ' RTO groups; got ' + rtoCoverage.rtoGroups);
  if (rtoCoverage.ruleIds !== RTO_RULE_ID_COUNT) errors.push(where + ': expected ' + RTO_RULE_ID_COUNT + ' RTO rule ids; got ' + rtoCoverage.ruleIds);
  const lc = decisions.leanCompleteness || {};
  if (lc.readyForGoalV15 !== true) errors.push(where + ': leanCompleteness.readyForGoalV15 must be true');
  if (lc.pureLeanGapsRemaining !== 0) errors.push(where + ': leanCompleteness.pureLeanGapsRemaining must be 0');
  if (lc.p3Closed !== 3) errors.push(where + ': leanCompleteness.p3Closed must be 3');
  if (lc.fakeBridges !== 0) errors.push(where + ': leanCompleteness.fakeBridges must be 0');
  const handoff = lcInputs.handoff.value;
  if (handoff && typeof handoff === 'object') {
    const covered = new Set();
    for (const g of (Array.isArray(handoff.rtoGroups) ? handoff.rtoGroups : [])) for (const rid of (g && Array.isArray(g.ruleIds) ? g.ruleIds : [])) covered.add(rid);
    const matrixRuntimeHandoff = new Set();
    if (matrix && Array.isArray(matrix.rules)) for (const row of matrix.rules) if (row && row.status === 'runtime-handoff') matrixRuntimeHandoff.add(row.ruleId);
    else if (lcSummary) for (const [rid, row] of lcSummary.rowsById.entries()) if (row && (row.referenceStatus || row.status) === 'runtime-handoff') matrixRuntimeHandoff.add(rid);
    const rhCount = matrixRuntimeHandoff.size;
    const resolvedResidual = [...covered].filter((rid) => !matrixRuntimeHandoff.has(rid));
    if (handoff.counts && typeof handoff.counts === 'object') {
      for (const [k, exp] of [['runtimeHandoff', rhCount], ['resolvedResidual', resolvedResidual.length]]) {
        if (handoff.counts[k] !== undefined && handoff.counts[k] !== exp) errors.push(where + ': handoff counts.' + k + '=' + JSON.stringify(handoff.counts[k]) + ' disagrees with derived ' + exp);
      }
    }
    for (const rid of matrixRuntimeHandoff) if (!covered.has(rid)) errors.push(where + ': runtime-handoff rule ' + rid + ' is not covered by the handoff pack');
  }
}

function validateDecisions(decisions, s, errors) {
  if (!decisions || typeof decisions !== 'object' || Array.isArray(decisions)) { errors.push('runtime-target-decisions.json: root must be an object'); return false; }
  const requiredRoot = ['schemaVersion', 'schema', 'title', 'goal', 'status', 'readyForRuntime', 'readyForGoalV14', 'readyForGoalV15', 'leanCompleteness', ...REFERENCE_PERFECT_ZERO_FIELDS, 'publicSafe', 'date', 'baseCommit', 'branch', 'schemaNotes', 'targetClasses', 'authorityLabels', 'statusValues', 'evidenceConfidenceValues', 'baselineCounts', 'closedIssues', 'runtimeIssuePolicy', 'runtimeEquivalenceObligations', 'semanticItems', 'ruleOverrides', 'signOff', 'notes'];
  for (const k of requiredRoot) if (!(k in decisions)) errors.push('runtime-target-decisions.json: missing root field ' + k);
  if (decisions.schema !== 'c4-runtime-target-decisions/v1') errors.push('runtime-target-decisions.json: schema must be c4-runtime-target-decisions/v1');
  if (decisions.status !== SCHEMA_STATUS) errors.push('runtime-target-decisions.json: status must be ' + SCHEMA_STATUS + ' in the reference-perfect schema; got ' + JSON.stringify(decisions.status));
  if (decisions.readyForRuntime !== true) errors.push('runtime-target-decisions.json: readyForRuntime must be true');
  if (decisions.readyForGoalV14 !== true) errors.push('runtime-target-decisions.json: readyForGoalV14 must be true (Lean-completeness readiness)');
  if (decisions.readyForGoalV15 !== true) errors.push('runtime-target-decisions.json: readyForGoalV15 must be true (one-pass clean-core runtime readiness)');
  for (const stale of ['readyForGoalV13', 'readyForGoalV12']) if (Object.prototype.hasOwnProperty.call(decisions, stale)) errors.push('runtime-target-decisions.json: ' + stale + ' is stale; use readyForGoalV14 + readyForGoalV15');
  for (const field of REFERENCE_PERFECT_ZERO_FIELDS) {
    if (typeof decisions[field] !== 'number' || decisions[field] !== 0) errors.push('runtime-target-decisions.json: ' + field + ' must be numeric 0 in the reference-perfect schema; got ' + JSON.stringify(decisions[field]));
  }
  if (Object.prototype.hasOwnProperty.call(decisions, 'formalProofDebtPolicy')) errors.push('runtime-target-decisions.json: formalProofDebtPolicy is stale; use runtimeEquivalenceObligations (Goal v15 one-pass clean-core runtime-equivalence obligations, referenceProofDebt=0)');
  if (typeof decisions.goal !== 'string' || !namesV14LeanAndV15Runtime(decisions.goal)) errors.push('runtime-target-decisions.json: goal must name Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization and Goal v15 one-pass clean-core runtime; got ' + JSON.stringify(decisions.goal));
  if (typeof decisions.title !== 'string' || !namesV14LeanAndV15Runtime(decisions.title)) errors.push('runtime-target-decisions.json: title must name Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization and Goal v15 one-pass clean-core runtime; got ' + JSON.stringify(decisions.title));
  if (!namesV14LeanAndV15Runtime((decisions.schemaNotes || []).join(' '))) errors.push('runtime-target-decisions.json: schemaNotes must name Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization and Goal v15 one-pass clean-core runtime');
  if (typeof decisions.notes !== 'string' || !namesV14LeanAndV15Runtime(decisions.notes)) errors.push('runtime-target-decisions.json: notes must name Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization and Goal v15 one-pass clean-core runtime');
  if (!decisions.leanCompleteness || typeof decisions.leanCompleteness !== 'object' || Array.isArray(decisions.leanCompleteness)) errors.push('runtime-target-decisions.json: leanCompleteness must be an object');
  if (decisions.publicSafe !== true) errors.push('runtime-target-decisions.json: publicSafe must be true');
  if (!Array.isArray(decisions.schemaNotes) || decisions.schemaNotes.length === 0) errors.push('runtime-target-decisions.json: schemaNotes must be non-empty');
  for (const [label, text] of [['title', decisions.title], ['goal', decisions.goal], ...((decisions.schemaNotes || []).map((x, i) => ['schemaNotes[' + i + ']', x])), ['notes', decisions.notes]]) {
    if (typeof text === 'string') for (const r of goalWordingReasons(text)) errors.push('runtime-target-decisions.json: ' + label + ' ' + r);
  }
  for (const [label, text] of [...((decisions.schemaNotes || []).map((x, i) => ['schemaNotes[' + i + ']', x])), ['notes', decisions.notes]]) {
    if (typeof text === 'string' && (hasUnresolvedTextMarker(text) || /readyForGoalV13|formalProofDebt/i.test(text))) errors.push('runtime-target-decisions.json: ' + label + ' contains reference limitation/data-gap/open/TBD/proof-debt wording');
  }
  const definitionSets = { targetClasses: TARGET_CLASSES, authorityLabels: AUTHORITY_LABELS, statusValues: STATUSES };
  for (const key of ['targetClasses', 'authorityLabels', 'statusValues', 'evidenceConfidenceValues']) {
    const obj = decisions[key];
    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) { errors.push('runtime-target-decisions.json: ' + key + ' must be an object'); continue; }
    if (key === 'evidenceConfidenceValues') {
      for (const v of CONFIDENCES) if (!obj[v]) errors.push('runtime-target-decisions.json: evidenceConfidenceValues missing definition ' + v);
      for (const v of Object.keys(obj)) if (!KNOWN_CONFIDENCES.includes(v)) errors.push('runtime-target-decisions.json: evidenceConfidenceValues contains unsupported key ' + JSON.stringify(v));
    } else {
      for (const v of definitionSets[key]) if (!obj[v]) errors.push('runtime-target-decisions.json: ' + key + ' missing definition ' + v);
      for (const v of Object.keys(obj)) if (!definitionSets[key].includes(v)) errors.push('runtime-target-decisions.json: ' + key + ' contains unsupported/legacy key ' + JSON.stringify(v));
    }
  }
  for (const k of ['resolved', 'runtime-handoff']) {
    if (decisions.statusValues && typeof decisions.statusValues[k] === 'string') for (const r of runtimeFieldGoalReasons(decisions.statusValues[k], 'statusValues.' + k)) errors.push('runtime-target-decisions.json: ' + r);
  }
  const rr = decisions.runtimeReadiness;
  if (rr !== undefined) {
    if (!rr || typeof rr !== 'object' || Array.isArray(rr)) errors.push('runtime-target-decisions.json: runtimeReadiness must be an object when present');
    else {
      if (rr.status !== SCHEMA_STATUS) errors.push('runtime-target-decisions.json: runtimeReadiness.status must be ' + SCHEMA_STATUS + ' when runtimeReadiness is present; got ' + JSON.stringify(rr.status));
      if (rr.readyForRuntime !== true) errors.push('runtime-target-decisions.json: runtimeReadiness.readyForRuntime must be true when runtimeReadiness is present');
      if (rr.readyForGoalV14 !== true) errors.push('runtime-target-decisions.json: runtimeReadiness.readyForGoalV14 must be true when runtimeReadiness is present');
      if (rr.readyForGoalV15 !== true) errors.push('runtime-target-decisions.json: runtimeReadiness.readyForGoalV15 must be true when runtimeReadiness is present');
      if (!rr.leanCompleteness || typeof rr.leanCompleteness !== 'object') errors.push('runtime-target-decisions.json: runtimeReadiness.leanCompleteness must be present when runtimeReadiness is present');
      for (const stale of ['readyForGoalV13', 'readyForGoalV12']) if (Object.prototype.hasOwnProperty.call(rr, stale)) errors.push('runtime-target-decisions.json: runtimeReadiness.' + stale + ' is stale; use readyForGoalV14 + readyForGoalV15');
      if (Object.prototype.hasOwnProperty.call(rr, 'formalProofDebt')) errors.push('runtime-target-decisions.json: runtimeReadiness.formalProofDebt is stale; use runtimeEquivalenceObligations/formalAudit');
      for (const field of REFERENCE_PERFECT_ZERO_FIELDS) if (rr[field] !== undefined && rr[field] !== 0) errors.push('runtime-target-decisions.json: runtimeReadiness.' + field + ' must be 0 when present');
    }
  }
  if (!Array.isArray(decisions.closedIssues) || !decisions.closedIssues.every((n) => Number.isInteger(n) && n > 0)) errors.push('runtime-target-decisions.json: closedIssues must be positive integers');
  if (!decisions.runtimeIssuePolicy || !Array.isArray(decisions.runtimeIssuePolicy.nonRuntimeIssues) || !Number.isInteger(decisions.runtimeIssuePolicy.fallbackHandoffIssue)) errors.push('runtime-target-decisions.json: runtimeIssuePolicy invalid');
  else for (const r of runtimeFieldGoalReasons(String(decisions.runtimeIssuePolicy.note || ''), 'runtimeIssuePolicy.note')) errors.push('runtime-target-decisions.json: ' + r);
  validateRuntimeEquivalenceObligations(decisions.runtimeEquivalenceObligations, s, errors, 'decisions.runtimeEquivalenceObligations');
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
    if (!TARGET_CLASSES.includes(item.targetClass)) errors.push(where + ': invalid targetClass ' + JSON.stringify(item.targetClass) + ' (final allowed: ' + TARGET_CLASSES.join(', ') + ')');
    if (!AUTHORITY_LABELS.includes(item.authorityLabel)) errors.push(where + ': invalid authorityLabel ' + JSON.stringify(item.authorityLabel) + ' (final allowed: ' + AUTHORITY_LABELS.join(', ') + ')');
    if (!STATUSES.includes(item.status)) errors.push(where + ': invalid status ' + JSON.stringify(item.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (item.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
    if (!CONFIDENCES.includes(item.evidenceConfidence)) errors.push(where + (item.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(item.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
    for (const f of ['title', 'canonicalRuleOrDefault', 'publicDivergence', 'runtimeExpectation', 'evidence', 'publicSafeNote']) {
      if (typeof item[f] !== 'string' || !item[f].trim()) errors.push(where + ': ' + f + ' must be non-empty');
    }
    if (typeof item.runtimeExpectation === 'string') for (const r of runtimeFieldGoalReasons(item.runtimeExpectation, where + '.runtimeExpectation')) errors.push(r);
    {
      const fields = [];
      collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
      for (const f of fields) {
        if (hasUnresolvedTextMarker(f.text)) errors.push(where + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
        for (const r of goalWordingReasons(f.text)) errors.push(where + '.' + f.path + ' ' + r);
      }
    }
    for (const f of ['handoffIssue', 'openIssue']) if (item[f] !== null && !isIssueUrl(item[f])) errors.push(where + ': ' + f + ' must be null or a public issue URL');
    for (const f of ['handoffIssues', 'openIssues', 'ruleIds', 'relatedRuleIds']) {
      if (!Array.isArray(item[f])) { errors.push(where + ': ' + f + ' must be an array'); continue; }
      for (const v of item[f]) {
        if (f === 'handoffIssues' || f === 'openIssues') { if (!isIssueUrl(v)) errors.push(where + ': bad issue URL in ' + f + ': ' + v); }
        else if (!ruleById.has(v)) errors.push(where + ': unknown rule id in ' + f + ': ' + v);
      }
    }
    if (HANDOFF_STATUSES.includes(item.status) && !item.handoffIssue && !item.openIssue) errors.push(where + ': ' + item.status + ' requires handoffIssue or openIssue');
    if (!Array.isArray(item.components) || item.components.length === 0) { errors.push(where + ': components must be non-empty'); continue; }
    const compIds = new Set();
    for (const comp of item.components) {
      const cw = where + '.component[' + (comp && comp.componentId ? comp.componentId : '?') + ']';
      if (!comp || typeof comp !== 'object') { errors.push(cw + ': must be an object'); continue; }
      for (const f of ['componentId', 'title', 'targetClass', 'authorityLabel', 'status']) if (typeof comp[f] !== 'string' || !comp[f].trim()) errors.push(cw + ': missing/empty ' + f);
      if (compIds.has(comp.componentId)) errors.push(cw + ': duplicate componentId'); compIds.add(comp.componentId);
      if (!TARGET_CLASSES.includes(comp.targetClass)) errors.push(cw + ': invalid targetClass ' + JSON.stringify(comp.targetClass) + ' (final allowed: ' + TARGET_CLASSES.join(', ') + ')');
      if (!AUTHORITY_LABELS.includes(comp.authorityLabel)) errors.push(cw + ': invalid authorityLabel ' + JSON.stringify(comp.authorityLabel) + ' (final allowed: ' + AUTHORITY_LABELS.join(', ') + ')');
      if (!STATUSES.includes(comp.status)) errors.push(cw + ': invalid status ' + JSON.stringify(comp.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (comp.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
      if (HANDOFF_STATUSES.includes(comp.status) && !comp.handoffIssue && !comp.openIssue && !(Array.isArray(comp.issueRefs) && comp.issueRefs.length > 0)) errors.push(cw + ': ' + comp.status + ' requires handoffIssue, openIssue or issueRefs');
      if (comp.evidenceConfidence !== undefined && !CONFIDENCES.includes(comp.evidenceConfidence)) errors.push(cw + (comp.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(comp.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
      const rids = comp.ruleIds === undefined ? [] : comp.ruleIds;
      const rrel = comp.relatedRuleIds === undefined ? [] : comp.relatedRuleIds;
      if (!Array.isArray(rids) || !Array.isArray(rrel)) { errors.push(cw + ': ruleIds/relatedRuleIds must be arrays'); continue; }
      for (const v of rids) if (!ruleById.has(v)) errors.push(cw + ': unknown rule id in ruleIds: ' + v);
      for (const v of rrel) if (!ruleById.has(v)) errors.push(cw + ': unknown rule id in relatedRuleIds: ' + v);
      if (rids.length === 0 && rrel.length === 0 && !(typeof comp.scopeReference === 'string' && comp.scopeReference.trim())) errors.push(cw + ': must reference ruleIds, relatedRuleIds or scopeReference');
      for (const f of ['canonicalRuleOrDefault', 'runtimeExpectation', 'publicDivergenceSummary']) {
        if (comp[f] !== undefined && (typeof comp[f] !== 'string' || !comp[f].trim())) errors.push(cw + ': ' + f + ' must be non-empty when present');
        if (typeof comp[f] === 'string' && hasUnresolvedTextMarker(comp[f])) errors.push(cw + ': ' + f + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
        if (typeof comp[f] === 'string') for (const r of goalWordingReasons(comp[f])) errors.push(cw + '.' + f + ': ' + r);
      }
      if (typeof comp.runtimeExpectation === 'string') for (const r of runtimeFieldGoalReasons(comp.runtimeExpectation, cw + '.runtimeExpectation')) errors.push(r);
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
          if (hasUnresolvedTextMarker(text)) errors.push(cw + ': canonicalRuleOverrides[' + rid + '] contains reference limitation/data-gap/open/TBD/legacy target wording');
          for (const r of goalWordingReasons(text)) errors.push(cw + ': canonicalRuleOverrides[' + rid + '] ' + r);
        }
      }
      {
        const compSkip = new Set(['componentId', 'targetClass', 'authorityLabel', 'status', 'evidenceConfidence', 'handoffIssue', 'openIssue', 'issueRefs', 'ruleIds', 'relatedRuleIds', 'classification', 'signOffRef', 'canonicalRuleOrDefault', 'runtimeExpectation', 'publicDivergenceSummary', 'canonicalRuleOverrides']);
        const fields = [];
        collectTextFields(comp, '', fields, compSkip);
        for (const f of fields) {
          if (hasUnresolvedTextMarker(f.text)) errors.push(cw + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
          for (const r of goalWordingReasons(f.text)) errors.push(cw + '.' + f.path + ' ' + r);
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
    if (ov.status !== undefined && !STATUSES.includes(ov.status)) errors.push(ow + ': invalid status ' + JSON.stringify(ov.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (ov.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
    if (ov.evidenceConfidence !== undefined && !CONFIDENCES.includes(ov.evidenceConfidence)) errors.push(ow + (ov.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(ov.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
    for (const [k, v] of Object.entries(ov)) {
      if (typeof v !== 'string' || ['handoffIssue', 'openIssue'].includes(k)) continue;
      if (hasUnresolvedTextMarker(v)) errors.push(ow + ': ' + k + ' contains reference limitation/data-gap/open/TBD/proof-debt wording');
      for (const r of goalWordingReasons(v)) errors.push(ow + ': ' + k + ' ' + r);
    }
    for (const f of ['canonicalRuleOrDefault', 'publicDivergenceSummary', 'runtimeExpectation']) {
      if (ov[f] !== undefined && (typeof ov[f] !== 'string' || !ov[f].trim())) errors.push(ow + ': ' + f + ' must be non-empty');
      if (typeof ov[f] === 'string' && hasUnresolvedTextMarker(ov[f])) errors.push(ow + ': ' + f + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
      if (typeof ov[f] === 'string') for (const r of goalWordingReasons(ov[f])) errors.push(ow + ': ' + f + ' ' + r);
    }
    if (typeof ov.runtimeExpectation === 'string') {
      if (ov.status === 'runtime-handoff') for (const r of runtimeFieldGoalReasons(ov.runtimeExpectation, ow + '.runtimeExpectation')) errors.push(r);
      else for (const r of goalWordingReasons(ov.runtimeExpectation)) errors.push(ow + '.runtimeExpectation ' + r);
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
    if (so.userSignOffRequired !== false) errors.push('decisions.signOff.userSignOffRequired must be false (lead-decided; no user sign-off required)');
    if (Object.prototype.hasOwnProperty.call(so, 'userRequired') && so.userRequired !== false) errors.push('decisions.signOff.userRequired must be false');
    if (Object.prototype.hasOwnProperty.call(so, 'decidedBy') && !LEAD_DECIDED_RE.test(String(so.decidedBy || ''))) errors.push('decisions.signOff.decidedBy must name lead when present');
    for (const [k, v] of Object.entries(so)) {
      if (k === 'items' || k === 'userSignOffRequired' || k === 'required') continue;
      if (typeof v === 'string' && hasUserSignoffRequirement(v)) errors.push('decisions.signOff.' + k + ' contains user-required sign-off wording');
    }
    if (!Array.isArray(so.items) || so.items.length === 0) errors.push('decisions.signOff.items must be non-empty');
    const soIds = new Set();
    for (const item of so.items || []) {
      const iw = 'decisions.signOff.items[' + (item && item.id ? item.id : '?') + ']';
      for (const f of ['id', 'scope', 'title', 'decision', 'status', 'signedBy', 'date', 'rationale']) if (!(f in item)) errors.push(iw + ': missing field ' + f);
      if (item.status !== 'signed-off') errors.push(iw + ': reference-perfect requires every sign-off item to be signed-off; got ' + JSON.stringify(item.status));
      for (const f of ['title', 'decision', 'rationale']) if (typeof item[f] !== 'string' || !item[f].trim()) errors.push(iw + ': ' + f + ' must be non-empty');
      if (hasTargetOpenMarker(item.decision || '')) errors.push(iw + ': decision contains open/TBD target wording');
      for (const f of ['title', 'decision', 'rationale', 'scope']) if (typeof item[f] === 'string') for (const r of goalWordingReasons(item[f])) errors.push(iw + '.' + f + ': ' + r);
      if (typeof item.signedBy !== 'string' || !LEAD_DECIDED_RE.test(item.signedBy)) errors.push(iw + ': signed-off requires signedBy naming lead (lead-decided sign-off)');
      if (typeof item.date !== 'string' || !item.date.trim()) errors.push(iw + ': signed-off requires date');
      if (hasUserSignoffRequirement(String(item.decision || '') + ' ' + String(item.rationale || '') + ' ' + String(item.scope || '') + ' ' + String(item.title || ''))) errors.push(iw + ': contains user-required sign-off wording (no user sign-off required)');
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
      if (targetClass === 'L2Solo-policy' || targetClass === 'configurable') status = iss.runtimeOpen.length > 0 ? 'runtime-handoff' : 'resolved';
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
    if (HANDOFF_STATUSES.includes(status) && iss.runtimeOpen.length === 0 && handoffIssue === undefined && openIssue === undefined && issueRefs === undefined) {
      fallback = ctx.fallbackIssue;
    }
    if (issueRefs === undefined) {
      const refs = [...iss.open];
      if (fallback) refs.push(fallback);
      issueRefs = refs;
    }
    issueRefs = sortedUniqueStrings(issueRefs || []);
    if (HANDOFF_STATUSES.includes(status)) {
      if (fallback && !issueRefs.includes(fallback)) issueRefs = sortedUniqueStrings([...issueRefs, fallback]);
      if (handoffIssue === undefined) handoffIssue = openIssue || iss.runtimeOpen[0] || fallback || iss.open[0] || null;
      if (openIssue === undefined) openIssue = handoffIssue || iss.runtimeOpen[0] || fallback || iss.open[0] || null;
    } else {
      if (handoffIssue === undefined) handoffIssue = null;
      if (openIssue === undefined) openIssue = null;
    }
    if (handoffIssue === undefined) handoffIssue = null;
    if (openIssue === undefined) openIssue = null;
    const finalRefs = sortedUniqueStrings([...issueRefs, handoffIssue || '', openIssue || ''].filter(Boolean));
    if (HANDOFF_STATUSES.includes(status) && !handoffIssue && !openIssue) errors.push('row ' + rid + ': ' + status + ' requires handoffIssue or openIssue');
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
    row.publicDivergence.status = defaultPublicDivergenceStatus(targetClass, divIds.length);
    const divSummaryOverride = (ov && ov.publicDivergenceSummary !== undefined) ? ov.publicDivergenceSummary : (comp && comp.publicDivergenceSummary !== undefined ? comp.publicDivergenceSummary : null);
    row.evidenceConfidence = use('evidenceConfidence') || defaultConfidence(targetClass, rule.gapStatus, divClasses);
    row.runtimeExpectation = use('runtimeExpectation') || defaultRuntimeExpectation(row, rule);
    row.publicDivergence.summary = divSummaryOverride || defaultPublicDivergenceSummary(row, divIds.length, divClasses);
    // row-level target checks
    if (!TARGET_CLASSES.includes(row.targetClass)) errors.push('row ' + rid + ': invalid targetClass ' + JSON.stringify(row.targetClass) + ' (final allowed: ' + TARGET_CLASSES.join(', ') + ')');
    if (!AUTHORITY_LABELS.includes(row.authorityLabel)) errors.push('row ' + rid + ': invalid authorityLabel ' + JSON.stringify(row.authorityLabel) + ' (final allowed: ' + AUTHORITY_LABELS.join(', ') + ')');
    if (!STATUSES.includes(row.status)) errors.push('row ' + rid + ': invalid status ' + JSON.stringify(row.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (row.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
    if (!CONFIDENCES.includes(row.evidenceConfidence)) errors.push('row ' + rid + (row.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(row.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
    if (typeof row.canonicalRuleOrDefault !== 'string' || !row.canonicalRuleOrDefault.trim()) errors.push('row ' + rid + ': empty canonicalRuleOrDefault');
    if (typeof row.runtimeExpectation !== 'string' || !row.runtimeExpectation.trim()) errors.push('row ' + rid + ': empty runtimeExpectation');
    if (hasUnresolvedTextMarker(row.canonicalRuleOrDefault)) errors.push('row ' + rid + ': canonicalRuleOrDefault contains reference limitation/data-gap/open/TBD/legacy target wording');
    if (hasUnresolvedTextMarker(row.runtimeExpectation)) errors.push('row ' + rid + ': runtimeExpectation contains reference limitation/data-gap/open/TBD/legacy target wording');
    if (row.status === 'runtime-handoff') for (const r of runtimeFieldGoalReasons(row.runtimeExpectation, 'row ' + rid + ': runtimeExpectation')) errors.push(r);
    else for (const r of goalWordingReasons(row.runtimeExpectation)) errors.push('row ' + rid + ': runtimeExpectation ' + r);
    if (hasUnresolvedTextMarker(row.title || '')) errors.push('row ' + rid + ': title contains reference limitation/data-gap/open/TBD/legacy target wording');
    if (!row.publicDivergence.summary || hasUnresolvedTextMarker(row.publicDivergence.summary)) errors.push('row ' + rid + ': bad publicDivergence summary');
    ensureUrlOrNull(row.handoffIssue, 'row ' + rid + ' handoffIssue', errors);
    ensureUrlOrNull(row.openIssue, 'row ' + rid + ' openIssue', errors);
    for (const u of row.issueRefs) if (!isIssueUrl(u)) errors.push('row ' + rid + ': bad issueRef');
    if (HANDOFF_STATUSES.includes(row.status) && !row.handoffIssue && !row.openIssue) errors.push('row ' + rid + ': ' + row.status + ' requires handoffIssue or openIssue');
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
  const semanticUnresolvedInfo = computeSemanticUnresolved(rows, semanticItems);
  const semanticUnresolved = semanticUnresolvedInfo.count;
  if (semanticUnresolved !== 0) {
    const details = [
      ...semanticUnresolvedInfo.rules.map((r) => 'rule ' + r.ruleId + ' (' + r.reasons.join('; ') + ')'),
      ...semanticUnresolvedInfo.items.map((i) => 'item ' + i.id + ' (' + i.reasons.join('; ') + ')')
    ];
    errors.push('semanticUnresolved must be 0 in the reference-complete schema; computed ' + semanticUnresolved + ': ' + details.slice(0, 6).join(' | ') + (details.length > 6 ? ' | ...' : ''));
  }
  if (decisions.semanticUnresolved !== semanticUnresolved) errors.push('runtime-target-decisions.json: semanticUnresolved declares ' + JSON.stringify(decisions.semanticUnresolved) + ' but rows/items compute ' + semanticUnresolved);
  // Reference-perfect zero fields + separate Goal v15 one-pass clean-core runtime-equivalence obligations.
  const zeroInfo = collectReferencePerfectZeroInfo(rows, semanticItems, decisions, s);
  const zeroFields = {};
  for (const field of REFERENCE_PERFECT_ZERO_FIELDS) {
    const val = zeroInfo[field].count;
    zeroFields[field] = val;
    if (val !== 0) {
      const details = zeroInfo[field].details || [];
      errors.push('reference-perfect zero field ' + field + ' must be 0; computed ' + val + ': ' + details.slice(0, 8).join(' | ') + (details.length > 8 ? ' | ...' : ''));
    }
    if (decisions[field] !== val) errors.push('runtime-target-decisions.json: ' + field + ' declares ' + JSON.stringify(decisions[field]) + ' but sources/rows/items compute ' + val);
  }
  // Separate Goal v15 one-pass clean-core runtime-equivalence obligations (not reference proof debt).
  const runtimeEquivalenceObligations = Array.isArray(decisions.runtimeEquivalenceObligations) ? JSON.parse(JSON.stringify(decisions.runtimeEquivalenceObligations)) : [];
  validateRuntimeEquivalenceObligations(runtimeEquivalenceObligations, s, errors, 'decisions.runtimeEquivalenceObligations');
  const bridgedIds = rows.filter((r) => r.formalStatus.refinementStatus !== 'none').map((r) => r.ruleId).sort();
  const partialIds = rows.filter((r) => r.formalStatus.refinementStatus === 'partial').map((r) => r.ruleId).sort();
  const refinedIds = rows.filter((r) => r.formalStatus.classification === 'refined').map((r) => r.ruleId).sort();
  const coveredByObligations = new Set(runtimeEquivalenceObligations.flatMap((o) => (o && Array.isArray(o.ruleIds) ? o.ruleIds : [])));
  const formalAudit = {
    status: 'reference proof obligations 0; formal gates pass; runtime-equivalence obligations tracked separately for Goal v15 one-pass clean-core runtime',
    counts: {
      bridgedRules: counts.bridgedRules, bridgedProven: counts.bridgedProven, bridgedPartial: counts.bridgedPartial,
      bridgedRuntimeEquivalence: counts.formal.bridgedRuntimeEquivalence,
      refinedRules: counts.refinedRules, refinementStatus: counts.refinementStatus, semanticBlockers: 0,
      c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits,
      refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims
    },
    bridgedRuleIds: bridgedIds,
    refinedRuleIds: refinedIds,
    partialRefinementRuleIds: partialIds,
    gates: { zeroWarnings: true, standardAxiomsOnly: true, noSorryAdmit: true, c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits, refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims },
    semanticBlockers: [],
    fakeBridgeAudit: { fakeBridges: 0, partialToProvenDrift: 0, note: 'All ' + counts.formal.c4RefinementAudits + ' refinement theorems are audited with standard axioms only; partial refinement rules are listed in runtimeEquivalenceObligations for Goal v15 one-pass clean-core runtime; no fake bridge.' },
    runtimeEquivalenceObligationCount: runtimeEquivalenceObligations.length,
    runtimeEquivalenceObligationRuleCount: coveredByObligations.size,
    note: 'Reference proof obligations are closed; formal gates remain as audit evidence. Proving the Goal v15 one-pass clean-core runtime refines the reference model is a Goal v15 runtime-equivalence obligation, not a reference limitation.'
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
  const notExecutedRows = s.report.rules.filter((r) => r.status === 'not-executed');
  const runtimeOnly = {
    status: 'runtime-only parity lag; separate from Goal v15 one-pass clean-core runtime-equivalence obligations and the final reference target',
    sources: {
      mismatch: 'verification/c4/conformance/conformance-report.json mismatchAnalysis + rules[].divergenceAssessment; verification/c4/conformance/adapter-results.json',
      note: 'verification/c4/conformance/vector-mismatches.json is absent in this tree; mismatch data is derived from conformance-report.json. No Rust runtime/data/live change is claimed in Goal v14 Lean completeness or the Goal v15 runtime handoff.'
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
      runtimeHandoffRules: runtimeHandoffRows.length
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
    runtimeHandoffRuleIds: runtimeHandoffRows.map((r) => r.ruleId).sort(),
    zeroNewFindingStatement: '0 new-finding: all ' + counts.mismatch.rules + ' mismatch rules / ' + counts.mismatch.vectors + ' mismatch vectors are documented divergence or runtime parity lag; no new semantic target is introduced in the Goal v14 Lean-complete reference-perfect baseline (target-vector mismatches such as magic.resist_outcome remain explained by the crosswalk as frozen adapter/runtime lag).',
    runtimeEquivalenceObligationsSeparate: true
  };
  // authority ledger
  const byAuthority = sortedObject(countBy(rows, (r) => r.authorityLabel));
  const byTargetClass = sortedObject(countBy(rows, (r) => r.targetClass));
  const internalRuleIds = rows.filter((r) => r.authorityLabel === 'C4-internal-canonical').map((r) => r.ruleId);
  const unlabelledRuleIds = rows.filter((r) => !AUTHORITY_LABELS.includes(r.authorityLabel)).map((r) => r.ruleId).sort();
  const unlabelledSemanticItemIds = semanticItems.filter((i) => !AUTHORITY_LABELS.includes(i.authorityLabel)).map((i) => i.id).sort();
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
      internalCanonicalRules: internalRuleIds.length, publicRules: rows.filter((r) => r.authorityLabel === 'C4-public').length,
      policyRules: rows.filter((r) => r.authorityLabel === 'L2Solo-policy').length,
      semanticUnresolvedRules: semanticUnresolvedInfo.rules.length, semanticUnresolvedSemanticItems: semanticUnresolvedInfo.items.length,
      unlabelledRuleIds, unlabelledSemanticItemIds
    },
    internalCanonicalRuleIds: internalRuleIds.sort(),
    decisionRegister: s.divergences.decisionRegister.map((d) => ({ id: d.id, topic: d.topic, issue: d.issue || null, ruleIds: d.ruleIds || [] })),
    modelCorrections: s.modelCorrections.decisions.map((d) => ({ id: d.id, topic: d.topic, rules: d.rules || [] })),
    citations: { total: counts.citations, kinds: counts.citationKinds, publicOnly: true, source: 'verification/c4/citations.json' },
    oracleVectors: { files: counts.oracleVectorFiles, vectors: counts.oracleVectors, note: 'Oracle vectors encode the canonical outcome; mismatches are documented in reference-divergences/conformance.' },
    unlabelled: { ruleIds: unlabelledRuleIds, semanticItemIds: unlabelledSemanticItemIds, targetCount: unlabelledRuleIds.length + unlabelledSemanticItemIds.length },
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
    recommendationSummary: { preserve: policyItems.filter((p) => /preserve/i.test(p.recommendation || '')).length, configurable: policyItems.filter((p) => /configurable|decide/i.test(p.recommendation || '')).length },
    note: 'L2Solo policy/extensions boundary: C4 canonical targets stay in rule rows; policy/configurable choices require lead A10/policy-boundary sign-off (no user sign-off required).'
  };
  // sign-off normalized
  const signOffItems = (decisions.signOff && decisions.signOff.items) || [];
  const leadDecided = !!(decisions.signOff && decisions.signOff.userSignOffRequired === false && signOffItems.length > 0 && signOffItems.every((i) => i.status === 'signed-off' && LEAD_DECIDED_RE.test(String(i.signedBy || ''))));
  const signOff = {
    required: true, userSignOffRequired: decisions.signOff ? decisions.signOff.userSignOffRequired : undefined, leadDecided, present: true,
    requiredIds: SIGN_OFF_IDS, requiredIdsPresent: SIGN_OFF_IDS.every((id) => signOffItems.some((i) => i.id === id)),
    items: signOffItems,
    counts: {
      total: signOffItems.length,
      pending: signOffItems.filter((i) => i.status === 'pending-lead-sign-off').length,
      signedOff: signOffItems.filter((i) => i.status === 'signed-off').length,
      rejected: signOffItems.filter((i) => i.status === 'rejected').length
    },
    note: 'Lead-decided sign-off: policy-boundary, A7 and A10 are required; reference-perfect requires userSignOffRequired=false and every item signed-off by lead.'
  };
  // metadata
  const matrixCounts = {
    ...counts,
    matrix: {
      byTargetClass: byTargetClass, byAuthorityLabel: byAuthority, byStatus: sortedObject(countBy(rows, (r) => r.status)),
      byConfidence: sortedObject(countBy(rows, (r) => r.evidenceConfidence)),
      semanticItems: semanticItems.length, policyBoundaryItems: policyItems.length, scopeRulings: scopeRulings.length,
      runtimeHandoffRules: runtimeOnly.counts.runtimeHandoffRules,
      resolvedRules: rows.filter((r) => r.status === 'resolved').length,
      runtimeEquivalenceObligations: runtimeEquivalenceObligations.length,
      ...zeroFields
    },
    formalAudit: formalAudit.counts,
    runtimeOnly: {
      mismatch: runtimeOnly.counts.mismatch, conformanceStatus: runtimeOnly.counts.conformanceStatus,
      adapter: runtimeOnly.counts.adapter, crosswalk: runtimeOnly.counts.crosswalk, blocking: runtimeOnly.counts.blocking,
      existingTests: runtimeOnly.counts.existingTests, existingOracle: runtimeOnly.counts.existingOracle
    },
    signOff: signOff.counts
  };
  const metadata = {
    schemaVersion: 1, schema: 'c4-runtime-target-matrix/v1',
    title: 'C4 Runtime Target Matrix', goal: decisions.goal || 'GIGA GOAL v14 — Lean Reference Completeness & Aeneas Bridge Maximization; ready for Goal v15 one-pass clean-core runtime',
    status: decisions.status, readyForRuntime: decisions.readyForRuntime === true, readyForGoalV14: decisions.readyForGoalV14 === true, readyForGoalV15: decisions.readyForGoalV15 === true,
    leanCompleteness: decisions.leanCompleteness ? JSON.parse(JSON.stringify(decisions.leanCompleteness)) : null,
    ...zeroFields, publicSafe: true, date: decisions.date, baseCommit: decisions.baseCommit, branch: decisions.branch,
    generatedBy: 'verification/c4/check-runtime-target-matrix.mjs --write',
    sourceFiles: [
      'verification/c4/rule-registry.json', 'verification/c4/reference-divergences.json', 'verification/c4/citations.json',
      'verification/c4/lean-depth-matrix.json', 'verification/c4/coverage-matrix.json', 'verification/c4/lean-assets.md',
      'verification/c4/conformance/mapping.json', 'verification/c4/conformance/model-corrections.json',
      'verification/c4/conformance/conformance-report.json', 'verification/c4/conformance/adapter-results.json',
      'verification/c4/conformance/divergence-crosswalk.json', 'verification/c4/conformance/blocking-rules.json',
      'verification/c4/conformance/existing-test-results.json', 'verification/c4/runtime-target-decisions.json',
      'verification/c4/lean-completeness-matrix.json', 'verification/c4/lean-to-rust-handoff.json'
    ],
    sourceNotes: [
      'Mismatch data is derived from conformance-report.json mismatchAnalysis + rules[].divergenceAssessment and adapter-results.json; verification/c4/conformance/vector-mismatches.json is absent in this tree.',
      'Formal audit counts derive from rule-registry refinement/classification fields and lean-assets.md audit counts; runtime-equivalence obligations are validated from decisions.runtimeEquivalenceObligations and are separate from the reference target.',
      'Goal v14 Lean-completeness metadata (classification/model/bridge coverage, C4Spec/C4Refinement audits, pureLeanGapsRemaining 0, p3Closed 3, fakeBridges 0) is validated against lean-completeness-matrix.json; readyForGoalV15 additionally requires lean-to-rust-handoff.json with 10 RTO groups covering 273 rule ids.',
      'All 316 rule rows and A1-A11 are drift-guarded against the listed sources; run --write after intentional source/decision updates.'
    ],
    labelMappingNote: LABEL_MAPPING_NOTE,
    authorityOrder: s.registry.authorityOrder || [],
    targetClasses: decisions.targetClasses, authorityLabels: decisions.authorityLabels, statusValues: decisions.statusValues, evidenceConfidenceValues: decisions.evidenceConfidenceValues,
    counts: matrixCounts
  };
  const matrix = {
    schemaVersion: 1, schema: 'c4-runtime-target-matrix/v1', title: 'C4 Runtime Target Matrix',
    goal: metadata.goal, status: metadata.status, readyForRuntime: metadata.readyForRuntime, readyForGoalV14: metadata.readyForGoalV14, readyForGoalV15: metadata.readyForGoalV15,
    leanCompleteness: metadata.leanCompleteness, ...zeroFields, metadata,
    runtimeReadiness: decisions.runtimeReadiness || null,
    authorityLedger, policyBoundary, semanticItems, runtimeEquivalenceObligations, formalAudit, runtimeOnly, domains, rules: rows, signOff
  };
  return { matrix, counts: matrixCounts, rowByRule, semanticItems };
}

function validateMatrixShape(matrix, s, decisions, counts, errors, lcCtx) {
  if (!matrix || typeof matrix !== 'object' || Array.isArray(matrix)) { errors.push('matrix: root must be an object'); return; }
  if (matrix.schema !== 'c4-runtime-target-matrix/v1') errors.push('matrix: schema must be c4-runtime-target-matrix/v1');
  if (!matrix.metadata || typeof matrix.metadata !== 'object') errors.push('matrix: missing metadata');
  const md = matrix.metadata || {};
  if (matrix.status !== SCHEMA_STATUS) errors.push('matrix: status must be ' + SCHEMA_STATUS + '; got ' + JSON.stringify(matrix.status));
  if (md.status !== undefined && md.status !== SCHEMA_STATUS) errors.push('matrix.metadata.status must be ' + SCHEMA_STATUS + '; got ' + JSON.stringify(md.status));
  if (matrix.readyForRuntime !== true || md.readyForRuntime !== true) errors.push('matrix: readyForRuntime and metadata.readyForRuntime must be true');
  if (matrix.readyForGoalV14 !== true || md.readyForGoalV14 !== true) errors.push('matrix: readyForGoalV14 and metadata.readyForGoalV14 must be true');
  if (matrix.readyForGoalV15 !== true || md.readyForGoalV15 !== true) errors.push('matrix: readyForGoalV15 and metadata.readyForGoalV15 must be true');
  for (const stale of ['readyForGoalV13', 'readyForGoalV12']) {
    if (Object.prototype.hasOwnProperty.call(matrix, stale)) errors.push('matrix: ' + stale + ' is stale; use readyForGoalV14 + readyForGoalV15');
    if (Object.prototype.hasOwnProperty.call(md, stale)) errors.push('matrix.metadata.' + stale + ' is stale; use readyForGoalV14 + readyForGoalV15');
  }
  if (!matrix.leanCompleteness || typeof matrix.leanCompleteness !== 'object' || Array.isArray(matrix.leanCompleteness)) errors.push('matrix: leanCompleteness must be an object');
  else if (!stableEqual(matrix.leanCompleteness, decisions.leanCompleteness)) errors.push('matrix: leanCompleteness differs from decisions.leanCompleteness');
  if (!md.leanCompleteness || typeof md.leanCompleteness !== 'object' || Array.isArray(md.leanCompleteness)) errors.push('matrix.metadata: leanCompleteness must be an object');
  else if (!stableEqual(md.leanCompleteness, decisions.leanCompleteness)) errors.push('matrix.metadata.leanCompleteness differs from decisions.leanCompleteness');
  if (lcCtx && lcCtx.lcSummary) {
    const lc = decisions.leanCompleteness || {};
    for (const k of LEAN_CLASSIFICATIONS) if (!lc.classification || lc.classification[k] !== lcCtx.lcSummary.classification[k]) errors.push('matrix: leanCompleteness.classification.' + k + ' disagrees with lean-completeness-matrix derived ' + lcCtx.lcSummary.classification[k]);
    if (lcCtx.lcSummary.unbridgedBridgeableNow !== 0) errors.push('matrix: unbridged bridgeable-now rules present (' + lcCtx.lcSummary.unbridgedBridgeableNow + ')');
  }
  for (const field of REFERENCE_PERFECT_ZERO_FIELDS) {
    if (typeof matrix[field] !== 'number' || matrix[field] !== 0) errors.push('matrix: ' + field + ' must be numeric 0 in the reference-perfect schema; got ' + JSON.stringify(matrix[field]));
    if (typeof md[field] !== 'number' || md[field] !== 0) errors.push('matrix.metadata: ' + field + ' must be numeric 0 in the reference-perfect schema; got ' + JSON.stringify(md[field]));
  }
  if (Object.prototype.hasOwnProperty.call(matrix, 'formalProofDebt')) errors.push('matrix: formalProofDebt is stale; use runtimeEquivalenceObligations + formalAudit (referenceProofDebt=0)');
  if (typeof matrix.modelSyncDebt !== 'number') errors.push('matrix: modelSyncDebt must be numeric 0 (not a section object)');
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
    if (!TARGET_CLASSES.includes(row.targetClass)) errors.push(w + ': invalid targetClass ' + JSON.stringify(row.targetClass) + ' (final allowed: ' + TARGET_CLASSES.join(', ') + ')');
    if (!AUTHORITY_LABELS.includes(row.authorityLabel)) errors.push(w + ': invalid authorityLabel ' + JSON.stringify(row.authorityLabel) + ' (final allowed: ' + AUTHORITY_LABELS.join(', ') + ')');
    if (!STATUSES.includes(row.status)) errors.push(w + ': invalid status ' + JSON.stringify(row.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (row.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
    if (!CONFIDENCES.includes(row.evidenceConfidence)) errors.push(w + (row.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(row.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
    for (const f of ['canonicalRuleOrDefault', 'runtimeExpectation', 'evidenceConfidence']) if (typeof row[f] !== 'string' || !row[f].trim()) errors.push(w + ': ' + f + ' must be non-empty');
    if (hasUnresolvedTextMarker(row.canonicalRuleOrDefault || '')) errors.push(w + ': canonicalRuleOrDefault contains reference limitation/data-gap/open/TBD/legacy target wording');
    if (hasUnresolvedTextMarker(row.runtimeExpectation || '')) errors.push(w + ': runtimeExpectation contains reference limitation/data-gap/open/TBD/legacy target wording');
    if (row.status === 'runtime-handoff') for (const r of runtimeFieldGoalReasons(row.runtimeExpectation || '', w + ': runtimeExpectation')) errors.push(r);
    else for (const r of goalWordingReasons(row.runtimeExpectation || '')) errors.push(w + ': runtimeExpectation ' + r);
    if (hasUnresolvedTextMarker(row.title || '')) errors.push(w + ': title contains reference limitation/data-gap/open/TBD/legacy target wording');
    ensureUrlOrNull(row.handoffIssue, w + '.handoffIssue', errors);
    ensureUrlOrNull(row.openIssue, w + '.openIssue', errors);
    if (!Array.isArray(row.issueRefs)) errors.push(w + ': issueRefs must be an array'); else for (const u of row.issueRefs) if (!isIssueUrl(u)) errors.push(w + ': bad issueRef ' + u);
    if (HANDOFF_STATUSES.includes(row.status) && !row.handoffIssue && !row.openIssue) errors.push(w + ': ' + row.status + ' requires handoffIssue or openIssue');
    const pd = row.publicDivergence;
    if (!pd || typeof pd !== 'object' || Array.isArray(pd)) errors.push(w + ': publicDivergence must be an object');
    else {
      const divs = ctx.divByRule[rid] || [];
      const ids = divs.map((d) => d.id);
      if (!PUBLIC_DIVERGENCE_STATUSES.includes(pd.status)) errors.push(w + ': invalid publicDivergence.status ' + JSON.stringify(pd.status) + ' (final allowed: ' + PUBLIC_DIVERGENCE_STATUSES.join(', ') + ')');
      if (pd.count !== ids.length) errors.push(w + ': publicDivergence.count drift expected ' + ids.length + ', got ' + pd.count);
      if (JSON.stringify((pd.divergenceIds || []).slice().sort()) !== JSON.stringify(ids.slice().sort())) errors.push(w + ': publicDivergence.divergenceIds mismatch');
      const expClasses = sortedUniqueStrings(divs.map((d) => d.classification));
      if (JSON.stringify(pd.classifications || []) !== JSON.stringify(expClasses)) errors.push(w + ': publicDivergence.classifications mismatch');
      if (typeof pd.summary !== 'string' || !pd.summary.trim()) errors.push(w + ': publicDivergence.summary must be non-empty');
      if (hasUnresolvedTextMarker(pd.summary || '')) errors.push(w + ': publicDivergence.summary contains reference limitation/data-gap/open/TBD/legacy target wording');
      const expStatus = defaultPublicDivergenceStatus(row.targetClass, ids.length);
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
      if (!TARGET_CLASSES.includes(item.targetClass)) errors.push(iw + ': invalid targetClass ' + JSON.stringify(item.targetClass) + ' (final allowed: ' + TARGET_CLASSES.join(', ') + ')');
      if (!AUTHORITY_LABELS.includes(item.authorityLabel)) errors.push(iw + ': invalid authorityLabel ' + JSON.stringify(item.authorityLabel) + ' (final allowed: ' + AUTHORITY_LABELS.join(', ') + ')');
      if (!STATUSES.includes(item.status)) errors.push(iw + ': invalid status ' + JSON.stringify(item.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (item.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
      if (!CONFIDENCES.includes(item.evidenceConfidence)) errors.push(iw + (item.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(item.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
      for (const f of ['title', 'canonicalRuleOrDefault', 'publicDivergence', 'runtimeExpectation', 'evidence', 'publicSafeNote']) if (typeof item[f] !== 'string' || !item[f].trim()) errors.push(iw + ': ' + f + ' must be non-empty');
      if (typeof item.runtimeExpectation === 'string') for (const r of runtimeFieldGoalReasons(item.runtimeExpectation, iw + '.runtimeExpectation')) errors.push(r);
      {
        const fields = [];
        collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
        for (const f of fields) {
          if (hasUnresolvedTextMarker(f.text)) errors.push(iw + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
          for (const r of goalWordingReasons(f.text)) errors.push(iw + '.' + f.path + ' ' + r);
        }
      }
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
      else for (const comp of item.components) {
        const cw = iw + '.component[' + (comp && comp.componentId ? comp.componentId : '?') + ']';
        if (!comp || typeof comp !== 'object') { errors.push(cw + ': must be an object'); continue; }
        if (!TARGET_CLASSES.includes(comp.targetClass)) errors.push(cw + ': invalid targetClass ' + JSON.stringify(comp.targetClass) + ' (final allowed: ' + TARGET_CLASSES.join(', ') + ')');
        if (!AUTHORITY_LABELS.includes(comp.authorityLabel)) errors.push(cw + ': invalid authorityLabel ' + JSON.stringify(comp.authorityLabel) + ' (final allowed: ' + AUTHORITY_LABELS.join(', ') + ')');
        if (!STATUSES.includes(comp.status)) errors.push(cw + ': invalid status ' + JSON.stringify(comp.status) + ' (final allowed: ' + STATUSES.join(', ') + ')' + (comp.status === 'data-handoff' ? '; data-handoff is eliminated in reference-perfect (dataGaps=0)' : ''));
        if (comp.evidenceConfidence !== undefined && !CONFIDENCES.includes(comp.evidenceConfidence)) errors.push(cw + (comp.evidenceConfidence === 'medium' ? ': evidenceConfidence medium is rejected in reference-perfect (mediumConfidenceOpen must be 0)' : ': invalid evidenceConfidence ' + JSON.stringify(comp.evidenceConfidence) + ' (reference-perfect allowed: ' + CONFIDENCES.join(', ') + ')'));
        if (comp.runtimeExpectation !== undefined) {
          if (typeof comp.runtimeExpectation !== 'string' || !comp.runtimeExpectation.trim()) errors.push(cw + ': runtimeExpectation must be non-empty when present');
          else for (const r of runtimeFieldGoalReasons(comp.runtimeExpectation, cw + '.runtimeExpectation')) errors.push(r);
        }
        {
          const fields = [];
          collectTextFields(comp, '', fields, ZERO_SCAN_ITEM_SKIP);
          for (const f of fields) {
            if (hasUnresolvedTextMarker(f.text)) errors.push(cw + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
            for (const r of goalWordingReasons(f.text)) errors.push(cw + '.' + f.path + ' ' + r);
          }
        }
        if (HANDOFF_STATUSES.includes(comp.status) && !comp.handoffIssue && !comp.openIssue && !(Array.isArray(comp.issueRefs) && comp.issueRefs.length > 0)) errors.push(cw + ': ' + comp.status + ' requires handoffIssue, openIssue or issueRefs');
      }
      if (HANDOFF_STATUSES.includes(item.status) && !item.handoffIssue && !item.openIssue) errors.push(iw + ': ' + item.status + ' requires handoffIssue or openIssue');
    }
  }
  const recomputedSU = computeSemanticUnresolved(matrix.rules, Array.isArray(matrix.semanticItems) ? matrix.semanticItems : []);
  if (recomputedSU.count !== 0) {
    const details = [
      ...recomputedSU.rules.map((r) => 'rule ' + r.ruleId + ' (' + r.reasons.join('; ') + ')'),
      ...recomputedSU.items.map((i) => 'item ' + i.id + ' (' + i.reasons.join('; ') + ')')
    ];
    errors.push('matrix: computed semanticUnresolved from rows/items is ' + recomputedSU.count + ' (must be 0): ' + details.slice(0, 6).join(' | ') + (details.length > 6 ? ' | ...' : ''));
  }
  const zeroDecisions = Object.assign({}, decisions || {}, { runtimeEquivalenceObligations: matrix.runtimeEquivalenceObligations, modelSyncDebt: matrix.modelSyncDebt });
  const zeroInfo = collectReferencePerfectZeroInfo(matrix.rules, Array.isArray(matrix.semanticItems) ? matrix.semanticItems : [], zeroDecisions, s);
  for (const field of REFERENCE_PERFECT_ZERO_FIELDS) {
    const computed = zeroInfo[field].count;
    if (matrix[field] !== computed) errors.push('matrix: ' + field + ' (' + JSON.stringify(matrix[field]) + ') does not match computed count (' + computed + '); details: ' + (zeroInfo[field].details || []).slice(0, 6).join(' | '));
    if (md[field] !== computed) errors.push('matrix.metadata.' + field + ' (' + JSON.stringify(md[field]) + ') does not match computed count (' + computed + ')');
  }
  validateRuntimeEquivalenceObligations(matrix.runtimeEquivalenceObligations, s, errors, 'matrix.runtimeEquivalenceObligations');
  if (!matrix.signOff || typeof matrix.signOff !== 'object') errors.push('matrix: missing signOff');
  else {
    if (matrix.signOff.required !== true) errors.push('matrix.signOff.required must be true');
    if (matrix.signOff.userSignOffRequired !== false) errors.push('matrix.signOff.userSignOffRequired must be false (lead-decided; no user sign-off required)');
    if (matrix.signOff.leadDecided !== true) errors.push('matrix.signOff.leadDecided must be true');
    if (!Array.isArray(matrix.signOff.items) || matrix.signOff.items.length === 0) errors.push('matrix.signOff.items must be non-empty');
    const soIds = new Set((matrix.signOff.items || []).map((i) => i && i.id));
    for (const id of SIGN_OFF_IDS) if (!soIds.has(id)) errors.push('matrix.signOff: missing required sign-off ' + id + ' (policy/A7/A10 sign-off present)');
    for (const item of matrix.signOff.items || []) {
      const iw = 'matrix.signOff[' + (item && item.id ? item.id : '?') + ']';
      if (item.status !== 'signed-off') errors.push(iw + ': reference-perfect requires signed-off status; got ' + JSON.stringify(item.status));
      if (typeof item.signedBy !== 'string' || !LEAD_DECIDED_RE.test(item.signedBy)) errors.push(iw + ': signedBy must name lead (lead-decided sign-off)');
      if (typeof item.date !== 'string' || !item.date.trim()) errors.push(iw + ': date must be non-empty');
      if (typeof item.decision !== 'string' || !item.decision.trim()) errors.push(iw + ': decision must be non-empty');
      if (typeof item.rationale !== 'string' || !item.rationale.trim()) errors.push(iw + ': rationale must be non-empty');
      if (hasUserSignoffRequirement(String(item.decision || '') + ' ' + String(item.rationale || '') + ' ' + String(item.scope || '') + ' ' + String(item.title || ''))) errors.push(iw + ': contains user-required sign-off wording (no user sign-off required)');
    }
    const sc = matrix.signOff.counts || {};
    if (sc.pending !== 0 || sc.rejected !== 0 || sc.signedOff !== (matrix.signOff.items || []).length || sc.total !== (matrix.signOff.items || []).length) errors.push('matrix.signOff.counts must be all signed-off (pending 0, rejected 0)');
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
    if (mx.resolvedRules !== matrix.rules.filter((r) => r.status === 'resolved').length) errors.push('matrix.metadata.counts.matrix.resolvedRules drift');
    if (mx.runtimeEquivalenceObligations !== (matrix.runtimeEquivalenceObligations || []).length) errors.push('matrix.metadata.counts.matrix.runtimeEquivalenceObligations drift');
    for (const field of REFERENCE_PERFECT_ZERO_FIELDS) if (mx[field] !== zeroInfo[field].count) errors.push('matrix.metadata.counts.matrix.' + field + ' drift: expected ' + zeroInfo[field].count + ', got ' + JSON.stringify(mx[field]));
  }
  const fa = matrix.formalAudit;
  if (!fa || typeof fa !== 'object') errors.push('matrix: missing formalAudit');
  else {
    const expBridged = matrix.rules.filter((r) => r.formalStatus && r.formalStatus.refinementStatus !== 'none').map((r) => r.ruleId).sort();
    const expPartial = matrix.rules.filter((r) => r.formalStatus && r.formalStatus.refinementStatus === 'partial').map((r) => r.ruleId).sort();
    const expRefined = matrix.rules.filter((r) => r.formalStatus && r.formalStatus.classification === 'refined').map((r) => r.ruleId).sort();
    const fc = fa.counts || {};
    for (const [k, exp] of [['bridgedRules', counts.bridgedRules], ['bridgedProven', counts.bridgedProven], ['bridgedPartial', counts.bridgedPartial], ['bridgedRuntimeEquivalence', counts.formal.bridgedRuntimeEquivalence], ['refinedRules', counts.refinedRules]]) if (fc[k] !== exp) errors.push('matrix.formalAudit.counts.' + k + ' drift: expected ' + exp + ', got ' + fc[k]);
    if (JSON.stringify(fc.refinementStatus || {}) !== JSON.stringify(counts.refinementStatus)) errors.push('matrix.formalAudit.counts.refinementStatus drift');
    if (fc.semanticBlockers !== 0 || (fa.semanticBlockers || []).length !== 0) errors.push('matrix.formalAudit.semanticBlockers must be 0');
    if (JSON.stringify(fa.bridgedRuleIds || []) !== JSON.stringify(expBridged)) errors.push('matrix.formalAudit.bridgedRuleIds drift');
    if (JSON.stringify(fa.refinedRuleIds || []) !== JSON.stringify(expRefined)) errors.push('matrix.formalAudit.refinedRuleIds drift');
    if (JSON.stringify(fa.partialRefinementRuleIds || []) !== JSON.stringify(expPartial)) errors.push('matrix.formalAudit.partialRefinementRuleIds drift');
    const gates = fa.gates || {};
    if (gates.zeroWarnings !== true || gates.standardAxiomsOnly !== true || gates.noSorryAdmit !== true) errors.push('matrix.formalAudit.gates must keep zeroWarnings/standardAxiomsOnly/noSorryAdmit true');
    for (const [k, exp] of [['c4SpecAudits', counts.formal.c4SpecAudits], ['c4RefinementAudits', counts.formal.c4RefinementAudits], ['refinementModules', counts.formal.refinementModules], ['ruleTheoremClaims', counts.formal.ruleTheoremClaims]]) if (gates[k] !== exp) errors.push('matrix.formalAudit.gates.' + k + ' drift');
    if (!fa.fakeBridgeAudit || fa.fakeBridgeAudit.fakeBridges !== 0 || fa.fakeBridgeAudit.partialToProvenDrift !== 0) errors.push('matrix.formalAudit.fakeBridgeAudit must show fakeBridges 0 / partialToProvenDrift 0');
    if (fa.runtimeEquivalenceObligationCount !== (matrix.runtimeEquivalenceObligations || []).length) errors.push('matrix.formalAudit.runtimeEquivalenceObligationCount drift');
    if (!GOAL_V15_RE.test(String(fa.note || '') + ' ' + String(fa.status || ''))) errors.push('matrix.formalAudit must state the Goal v15 one-pass clean-core runtime-equivalence separation');
    for (const r of goalWordingReasons(String(fa.note || '') + ' ' + String(fa.status || ''))) errors.push('matrix.formalAudit: ' + r);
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
    if (counts.mismatch.newFindingRules !== 0 || counts.mismatch.newFindingVectors !== 0) errors.push('conformance mismatch must have 0 new-finding rules/vectors');
    if (counts.crosswalk.explainedRuntimeLag < 1) errors.push('crosswalk must contain at least one explained runtime-lag entry with a public issue link');
    const xwSummary = ro.crosswalk || {};
    if (xwSummary.entryCount !== counts.crosswalk.entries || xwSummary.explainedRuntimeLagCount !== counts.crosswalk.explainedRuntimeLag || xwSummary.unsupportedCount !== counts.crosswalk.unsupported || xwSummary.explainedCount !== counts.crosswalk.explained || xwSummary.unappliedCount !== counts.crosswalk.unapplied) errors.push('matrix.runtimeOnly.crosswalk summary drift from derived counts (' + counts.crosswalk.entries + '/' + counts.crosswalk.explainedRuntimeLag + '/' + counts.crosswalk.unsupported + ')');
    if (rc.blocking !== counts.blocking.rules) errors.push('matrix.runtimeOnly.blocking count drift from derived ' + counts.blocking.rules);
    if ((ro.blocking || {}).rules !== counts.blocking.rules || (ro.blocking || {}).status !== 'pass' || (ro.blocking || {}).violations !== 0 || (ro.blocking || {}).existingTestsPass !== true) errors.push('matrix.runtimeOnly.blocking drift from derived ' + counts.blocking.rules + ' PASS');
    if (ro.existingTests && (ro.existingTests.tests !== counts.existingTests.tests || ro.existingTests.pass !== counts.existingTests.pass || ro.existingTests.fail !== counts.existingTests.fail || ro.existingTests.complete !== counts.existingTests.complete)) errors.push('matrix.runtimeOnly.existingTests drift from derived ' + counts.existingTests.pass + '/' + counts.existingTests.tests + '/fail ' + counts.existingTests.fail);
    const expRH = matrix.rules.filter((r) => r.status === 'runtime-handoff').map((r) => r.ruleId).sort();
    if (rc.runtimeHandoffRules !== expRH.length) errors.push('matrix.runtimeOnly.counts.runtimeHandoffRules drift');
    if (ro.runtimeHandoffRuleCount !== expRH.length) errors.push('matrix.runtimeOnly.runtimeHandoffRuleCount drift');
    if (JSON.stringify(ro.runtimeHandoffRuleIds || []) !== JSON.stringify(expRH)) errors.push('matrix.runtimeOnly.runtimeHandoffRuleIds drift');
    if (Object.prototype.hasOwnProperty.call(ro, 'dataHandoffRuleCount') || Object.prototype.hasOwnProperty.call(ro, 'dataHandoffRuleIds') || Object.prototype.hasOwnProperty.call(rc, 'dataHandoffRules')) errors.push('matrix.runtimeOnly still carries stale data-handoff fields (dataGaps=0; use resolved/runtime-handoff only)');
  }
  const al = matrix.authorityLedger;
  if (!al || typeof al !== 'object') errors.push('matrix: missing authorityLedger');
  else {
    if (!al.counts) errors.push('matrix.authorityLedger.counts missing');
    else {
      for (const [k, exp] of [['citations', counts.citations], ['divergences', counts.divergences], ['rulesWithDivergences', counts.rulesWithDivergences], ['decisions', counts.decisions], ['oracleVectorFiles', counts.oracleVectorFiles], ['oracleVectors', counts.oracleVectors]]) if (al.counts[k] !== exp) errors.push('matrix.authorityLedger.counts.' + k + ' drift');
      if ((al.counts.unlabelledRuleIds || []).length !== 0 || (al.counts.unlabelledSemanticItemIds || []).length !== 0) errors.push('matrix.authorityLedger: unlabelled targets present');
      if ((al.counts.semanticUnresolvedRules || 0) !== recomputedSU.rules.length || (al.counts.semanticUnresolvedSemanticItems || 0) !== recomputedSU.items.length) errors.push('matrix.authorityLedger semanticUnresolved counts drift');
      if ((al.counts.ruleRowsWithAuthority || 0) !== 316) errors.push('matrix.authorityLedger: ruleRowsWithAuthority must be 316');
      if ((al.counts.semanticItemsWithAuthority || 0) !== 11) errors.push('matrix.authorityLedger: semanticItemsWithAuthority must be 11');
      if ((al.counts.internalCanonicalRules || 0) !== matrix.rules.filter((r) => r.authorityLabel === 'C4-internal-canonical').length) errors.push('matrix.authorityLedger.counts.internalCanonicalRules drift');
    }
    if (!Array.isArray(al.decisionRegister) || al.decisionRegister.length !== 29) errors.push('matrix.authorityLedger.decisionRegister must contain 29 decisions');
    if (!Array.isArray(al.modelCorrections) || al.modelCorrections.length !== 11) errors.push('matrix.authorityLedger.modelCorrections must contain 11 decisions');
    if (!Array.isArray(al.internalCanonicalRuleIds)) errors.push('matrix.authorityLedger.internalCanonicalRuleIds missing');
    if (!al.unlabelled || (al.unlabelled.targetCount || 0) !== 0) errors.push('matrix.authorityLedger.unlabelled.targetCount must be 0');
  }
  const pb = matrix.policyBoundary;
  if (!pb || typeof pb !== 'object') errors.push('matrix: missing policyBoundary');
  else {
    if (!Array.isArray(pb.items) || pb.items.length === 0) errors.push('matrix.policyBoundary.items must be non-empty');
    if (pb.signOffPresent !== true) errors.push('matrix.policyBoundary.signOffPresent must be true');
    for (const id of ['policy-boundary', 'A7', 'A10']) if (!(pb.signOffRefs || []).includes(id)) errors.push('matrix.policyBoundary.signOffRefs missing ' + id);
  }
  const rrm = matrix.runtimeReadiness;
  if (rrm !== null && rrm !== undefined) {
    if (typeof rrm !== 'object' || Array.isArray(rrm)) errors.push('matrix.runtimeReadiness must be an object or null');
    else {
      if (rrm.status !== SCHEMA_STATUS) errors.push('matrix.runtimeReadiness.status must be ' + SCHEMA_STATUS + '; got ' + JSON.stringify(rrm.status));
      if (rrm.readyForRuntime !== true) errors.push('matrix.runtimeReadiness.readyForRuntime must be true when runtimeReadiness is present');
      if (rrm.readyForGoalV14 !== true) errors.push('matrix.runtimeReadiness.readyForGoalV14 must be true when runtimeReadiness is present');
      if (rrm.readyForGoalV15 !== true) errors.push('matrix.runtimeReadiness.readyForGoalV15 must be true when runtimeReadiness is present');
      if (!rrm.leanCompleteness || typeof rrm.leanCompleteness !== 'object') errors.push('matrix.runtimeReadiness.leanCompleteness must be present when runtimeReadiness is present');
      else if (!stableEqual(rrm.leanCompleteness, decisions.leanCompleteness)) errors.push('matrix.runtimeReadiness.leanCompleteness differs from decisions.leanCompleteness');
      for (const stale of ['readyForGoalV13', 'readyForGoalV12']) if (Object.prototype.hasOwnProperty.call(rrm, stale)) errors.push('matrix.runtimeReadiness.' + stale + ' is stale; use readyForGoalV14 + readyForGoalV15');
      if (Object.prototype.hasOwnProperty.call(rrm, 'formalProofDebt')) errors.push('matrix.runtimeReadiness.formalProofDebt is stale; use runtimeEquivalenceObligations/formalAudit');
      for (const field of REFERENCE_PERFECT_ZERO_FIELDS) if (rrm[field] !== undefined && rrm[field] !== 0) errors.push('matrix.runtimeReadiness.' + field + ' must be 0 when present');
    }
  }
}

function escMd(v) { return String(v === null || v === undefined ? '' : v).replace(/\|/g, '\\|').replace(/\r?\n/g, ' '); }
function renderMarkdown(matrix) {
  const L = [];
  const p = (s) => L.push(s);
  p('# C4 Runtime Target Matrix');
  p('');
  p('> Goal: ' + matrix.goal);
  p('> Status: **' + matrix.status + '** · readyForRuntime: **' + (matrix.readyForRuntime === true ? 'true' : 'false') + '** · readyForGoalV14: **' + (matrix.readyForGoalV14 === true ? 'true' : 'false') + '** · readyForGoalV15: **' + (matrix.readyForGoalV15 === true ? 'true' : 'false') + '** · leanCompleteness: **' + (matrix.leanCompleteness ? matrix.leanCompleteness.status : 'missing') + '** · semanticUnresolved: **' + matrix.semanticUnresolved + '** · referenceLimitations: **' + matrix.referenceLimitations + '** · dataGaps: **' + matrix.dataGaps + '** · openUnresolvedDivergences: **' + matrix.openUnresolvedDivergences + '** · referenceProofDebt: **' + matrix.referenceProofDebt + '** · explicitCeiling: **' + matrix.explicitCeiling + '** · C4OutOfScope: **' + matrix.C4OutOfScope + '** · mediumConfidenceOpen: **' + matrix.mediumConfidenceOpen + '** · modelSyncDebt: **' + matrix.modelSyncDebt + '** · date: ' + matrix.metadata.date + ' · base: ' + matrix.metadata.baseCommit + ' · branch: ' + matrix.metadata.branch);
  p('> Generated by: ' + matrix.metadata.generatedBy + ' (do not edit by hand; edit verification/c4/runtime-target-decisions.json and run --write).');
  p('> Public-safe: ' + matrix.metadata.labelMappingNote);
  p('> Sources: verification/c4/rule-registry.json, reference-divergences.json, citations.json, lean-depth-matrix.json, coverage-matrix.json, lean-assets.md, conformance/*, runtime-target-decisions.json, lean-completeness-matrix.json, lean-to-rust-handoff.json. ' + matrix.metadata.sourceNotes[0]);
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
  p('| Reference-perfect zero fields | semanticUnresolved ' + matrix.semanticUnresolved + ' · referenceLimitations ' + matrix.referenceLimitations + ' · dataGaps ' + matrix.dataGaps + ' · openUnresolvedDivergences ' + matrix.openUnresolvedDivergences + ' · referenceProofDebt ' + matrix.referenceProofDebt + ' · explicitCeiling ' + matrix.explicitCeiling + ' · C4OutOfScope ' + matrix.C4OutOfScope + ' · mediumConfidenceOpen ' + matrix.mediumConfidenceOpen + ' · modelSyncDebt ' + matrix.modelSyncDebt + ' |');
  p('| Formal audit / runtime-equivalence obligations | formal gates pass: bridged ' + matrix.formalAudit.counts.bridgedRules + ' (' + matrix.formalAudit.counts.bridgedProven + ' proven / ' + matrix.formalAudit.counts.bridgedRuntimeEquivalence + ' runtime-equivalence / ' + matrix.formalAudit.counts.bridgedPartial + ' partial), refined ' + matrix.formalAudit.counts.refinedRules + '; refinement none ' + c.refinementStatus.none + ' / proven ' + c.refinementStatus.proven + ' / partial ' + (c.refinementStatus.partial || 0) + ' / runtime-equivalence ' + (c.refinementStatus['runtime-equivalence'] || 0) + '; semantic blockers 0; Goal v15 one-pass clean-core runtime-equivalence obligations ' + matrix.runtimeEquivalenceObligations.length + ' |');
  p('| Runtime-only mismatch | ' + matrix.runtimeOnly.counts.mismatch.rules + ' rules / ' + matrix.runtimeOnly.counts.mismatch.vectors + ' vectors / ' + matrix.runtimeOnly.counts.mismatch.newFindingRules + ' new-finding |');
  p('| Conformance status | pass ' + (c.conformanceStatus.pass || 0) + ' / fail ' + (c.conformanceStatus.fail || 0) + ' / unsupported ' + (c.conformanceStatus.unsupported || 0) + ' / not-executed ' + (c.conformanceStatus['not-executed'] || 0) + ' |');
  p('| Adapter | handled ' + c.adapter.handled + ' / supported ' + c.adapter.supported + ' / pass ' + c.adapter.pass + ' / fail ' + c.adapter.fail + ' / unsupported ' + c.adapter.unsupported + ' |');
  p('| Crosswalk | ' + matrix.runtimeOnly.crosswalk.entryCount + ' entries / ' + matrix.runtimeOnly.crosswalk.explainedRuntimeLagCount + ' explained runtime-lag / ' + matrix.runtimeOnly.crosswalk.unsupportedCount + ' unsupported |');
  p('| Blocking / existing tests | ' + matrix.runtimeOnly.blocking.rules + ' PASS / ' + matrix.runtimeOnly.existingTests.tests + '/' + matrix.runtimeOnly.existingTests.pass + ' tests |');
  p('| Sign-off | lead-decided (userSignOffRequired=' + matrix.signOff.userSignOffRequired + '); required ' + matrix.signOff.counts.total + '; pending ' + matrix.signOff.counts.pending + '; signed-off ' + matrix.signOff.counts.signedOff + '; rejected ' + matrix.signOff.counts.rejected + ' |');
  p('');
  const lc = matrix.leanCompleteness || {};
  p('## 1a. Lean completeness (Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization)');
  p('');
  p('- Status: **' + lc.status + '** (matrix `' + lc.matrix + '`); readyForGoalV15: **' + (lc.readyForGoalV15 === true ? 'true' : 'false') + '**; handoff pack `' + lc.handoffPack + '`; total rules ' + lc.totalRules + '.');
  p('- Classification: ' + Object.entries(lc.classification || {}).map(([k, v]) => k + ' ' + v).join(' · ') + ' (sum ' + Object.values(lc.classification || {}).reduce((a, b) => a + b, 0) + ' / 316).');
  p('- Model proof coverage: ' + JSON.stringify(lc.modelProofCoverage) + '; bridge coverage: ' + JSON.stringify(lc.bridgeCoverage) + '.');
  p('- Bridges: bridged ' + lc.bridgedRules + ' (' + lc.bridgedProven + ' proven + ' + lc.bridgedRuntimeEquivalence + ' runtime-equivalence); refined ' + lc.refinedRules + '; C4Spec audits ' + lc.c4SpecAudits + '; C4Refinement audits ' + lc.c4RefinementAudits + ' across ' + lc.refinementModules + ' modules; rule theorem claims ' + lc.ruleTheoremClaims + '.');
  p('- Gates: pureLeanGapsRemaining **' + lc.pureLeanGapsRemaining + '**; p3Closed **' + lc.p3Closed + '**; fakeBridges **' + lc.fakeBridges + '**; RTO coverage ' + (lc.rtoCoverage ? lc.rtoCoverage.rtoGroups + ' groups / ' + lc.rtoCoverage.ruleIds + ' rule ids' : 'missing') + '.');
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
  p('Lead-decided sign-off: userSignOffRequired=false; every sign-off item is signed-off by lead.');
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
  p('- Internal canonical rules (' + matrix.authorityLedger.internalCanonicalRuleIds.length + '): ' + matrix.authorityLedger.internalCanonicalRuleIds.join(', '));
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
    p('- **Runtime expectation (Goal v15)**: ' + item.runtimeExpectation);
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
  p('## 7. Formal audit and Goal v15 one-pass clean-core runtime-equivalence obligations (separate from the reference target)');
  p('');
  p('- ' + matrix.formalAudit.status + '; referenceProofDebt: **0**; semantic blockers: 0.');
  p('- Counts: bridged ' + matrix.formalAudit.counts.bridgedRules + ' (' + matrix.formalAudit.counts.bridgedProven + ' proven / ' + matrix.formalAudit.counts.bridgedPartial + ' partial); refined ' + matrix.formalAudit.counts.refinedRules + '; C4Spec audits ' + matrix.formalAudit.counts.c4SpecAudits + '; C4Refinement audits ' + matrix.formalAudit.counts.c4RefinementAudits + ' across ' + matrix.formalAudit.counts.refinementModules + ' modules; rule theorem claims ' + matrix.formalAudit.counts.ruleTheoremClaims + '.');
  p('- Gates: zero warnings; standard axioms only; no sorry/admit; no fake bridge; partial-to-proven drift 0.');
  p('- Runtime-equivalence obligations (' + matrix.runtimeEquivalenceObligations.length + ') are Goal v15 one-pass clean-core runtime proof obligations; they are not reference limitations or reference proof debt.');
  p('');
  p('### Runtime-equivalence obligations (' + matrix.runtimeEquivalenceObligations.length + ')');
  p('');
  p('| Id | Group | Scope | Goal | Rules | Obligation | Closure | Handoff issues | Semantic items |');
  p('|---|---|---|---|---|---|---|---|---|');
  for (const ob of matrix.runtimeEquivalenceObligations) p('| ' + escMd(ob.id) + ' | ' + escMd(ob.group) + ' | ' + escMd(ob.scope) + ' | ' + escMd(ob.goal) + ' | ' + (ob.ruleIds || []).map(escMd).join(', ') + ' | ' + escMd(ob.obligation) + ' | ' + escMd(ob.closure) + ' | ' + (ob.handoffIssues || []).map(escMd).join(', ') + ' | ' + (ob.semanticItemIds || []).map(escMd).join(', ') + ' |');
  p('');
  p('## 8. Runtime-only lag and conformance handoff (Goal v15)');
  p('');
  p('- ' + matrix.runtimeOnly.zeroNewFindingStatement);
  p('- Mismatch: ' + matrix.runtimeOnly.counts.mismatch.rules + ' rules / ' + matrix.runtimeOnly.counts.mismatch.vectors + ' vectors / ' + matrix.runtimeOnly.counts.mismatch.newFindingRules + ' new-finding; conformance: pass ' + (matrix.runtimeOnly.counts.conformanceStatus.pass || 0) + ' / fail ' + (matrix.runtimeOnly.counts.conformanceStatus.fail || 0) + ' / unsupported ' + (matrix.runtimeOnly.counts.conformanceStatus.unsupported || 0) + ' / not-executed ' + (matrix.runtimeOnly.counts.conformanceStatus['not-executed'] || 0) + '.');
  p('- Adapter: handled ' + matrix.runtimeOnly.counts.adapter.handled + ' / supported ' + matrix.runtimeOnly.counts.adapter.supported + '; existing-oracle executed ' + matrix.runtimeOnly.counts.existingOracle.executed + ' / file-level ' + matrix.runtimeOnly.counts.existingOracle.fileLevel + '; union ' + matrix.runtimeOnly.counts.existingOracle.unionLower + '..' + matrix.runtimeOnly.counts.existingOracle.unionUpper + ' / ' + matrix.runtimeOnly.counts.existingOracle.unionTotal + ' (' + matrix.runtimeOnly.counts.existingOracle.unionPct + '%).');
  p('- Crosswalk: ' + matrix.runtimeOnly.crosswalk.entryCount + ' entries / ' + matrix.runtimeOnly.crosswalk.explainedRuntimeLagCount + ' explained runtime-lag / ' + matrix.runtimeOnly.crosswalk.unsupportedCount + ' unsupported; explained runtime-lag rules: ' + matrix.runtimeOnly.crosswalk.explainedLagRules.join(', ') + '.');
  p('- Blocking: ' + matrix.runtimeOnly.blocking.rules + ' ' + matrix.runtimeOnly.blocking.status + '; existing tests: ' + matrix.runtimeOnly.existingTests.tests + '/' + matrix.runtimeOnly.existingTests.pass + ' pass (fail ' + matrix.runtimeOnly.existingTests.fail + ').');
  p('- Handoff status rows: runtime-handoff ' + matrix.runtimeOnly.runtimeHandoffRuleCount + '; data-handoff 0 (eliminated; dataGaps=0).');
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
  p('## 9. Reference-perfect zero fields and model-sync closure');
  p('');
  p('- Zero fields: ' + REFERENCE_PERFECT_ZERO_FIELDS.map((f) => f + ' ' + matrix[f]).join(' · ') + ' (all 0; rejected non-zero).');
  p('- Model-sync debt: **0** (MSD-01/02/03 resolved in Goal v11; history in verification docs, not an open target).');
  p('- Data-handoff is eliminated: dataGaps=0; runtime loading/DB work remains runtime-handoff for Goal v15 one-pass clean-core runtime.');
  p('');
  p('## 10. Rule matrix (all 316 rules, 8 domains)');
  p('');
  for (const dom of matrix.domains) {
    p('### ' + dom.id + ' — ' + dom.name + ' (' + dom.ruleCount + ' rules)');
    p('');
    p('Target class: ' + Object.entries(dom.byTargetClass).map(([k, v]) => k + ' ' + v).join('; ') + ' · Status: ' + Object.entries(dom.byStatus).map(([k, v]) => k + ' ' + v).join('; '));
    p('');
    p('| Rule | Target class | Authority | Status | Conf | Formal status | Canonical target or default | Public divergence | Runtime expectation (Goal v15) | Issues |');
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
  const lcInputs = readLeanCompletenessInputs(root);
  let lcCtx = { lcSummary: null, rtoCoverage: { rtoGroups: 0, ruleIds: 0, ruleIdSet: new Set() } };
  if (decisions) {
    validateDecisions(decisions, s, errors);
    lcCtx = validateLeanCompletenessInputs(lcInputs, s, decisions, counts, errors);
    if (counts) validateLeanCompletenessMetadata(decisions.leanCompleteness, s, decisions, counts, lcCtx.lcSummary, lcCtx.rtoCoverage, errors);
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
    validateMatrixShape(built.matrix, s, decisions, counts, errors, lcCtx);
    validateLeanCompletenessGate(built.matrix, s, decisions, counts, lcInputs, lcCtx.lcSummary, lcCtx.rtoCoverage, errors);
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
  const lcInputs = readLeanCompletenessInputs(root);
  let lcCtx = { lcSummary: null, rtoCoverage: { rtoGroups: 0, ruleIds: 0, ruleIdSet: new Set() } };
  if (decisions) {
    validateDecisions(decisions, s, errors);
    lcCtx = validateLeanCompletenessInputs(lcInputs, s, decisions, counts, errors);
    if (counts) validateLeanCompletenessMetadata(decisions.leanCompleteness, s, decisions, counts, lcCtx.lcSummary, lcCtx.rtoCoverage, errors);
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
    try { validateMatrixShape(committed, s, decisions, counts, errors, lcCtx); }
    catch (e) { errors.push('matrix validation failed: ' + e.message); }
  }
  if (counts && decisions) validateLeanCompletenessGate(expected && expected.matrix ? expected.matrix : committed, s, decisions, counts, lcInputs, lcCtx.lcSummary, lcCtx.rtoCoverage, errors);
  if (expected && committed) {
    if (!stableEqual(expected.matrix, committed)) {
      const d = firstDiff(expected.matrix, committed, 'matrix');
      errors.push('runtime-target-matrix.json is stale/drifted from authoritative sources: ' + (d || 'content differs; run --write'));
    }
    const expectedMd = renderMarkdown(expected.matrix);
    if (/\bundefined\b/.test(expectedMd)) errors.push('runtime-target-matrix.md rendered text contains undefined/NaN');
    if (mdText !== null && mdText !== expectedMd) errors.push('runtime-target-matrix.md is stale/drifted from authoritative sources; run --write');
    scanForbiddenText(committedText, MATRIX_JSON, errors);
    if (mdText !== null) scanForbiddenText(mdText, MATRIX_MD, errors);
    let decisionsText = '';
    try { decisionsText = fs.readFileSync(path.join(root, DECISIONS_JSON), 'utf8'); } catch (e) { /* handled */ }
    scanForbiddenText(decisionsText, DECISIONS_JSON, errors);
  }
  if (!quiet && errors.length === 0) notes.push('matrix drift guard OK: 316 rules / 8 domains / A1-A11 / reference-perfect / all zero fields 0 / readyForGoalV14 + readyForGoalV15 / leanCompleteness / 10 RTO groups / 273 rule ids / runtimeEquivalenceObligations / formalAudit / runtimeOnly / lead-decided sign-off');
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
function normalizeSelftestSources(template) {
  const read = (rel) => JSON.parse(fs.readFileSync(path.join(template, rel), 'utf8'));
  const write = (rel, obj) => fs.writeFileSync(path.join(template, rel), JSON.stringify(obj, null, 2) + '\n');
  const reg = read(C4 + '/rule-registry.json');
  const byId = new Map(reg.rules.map((r) => [r.id, r]));
  const syncRow = (row) => {
    const r = row && byId.get(row.ruleId);
    if (!r) return;
    if ('title' in row) row.title = r.title;
    if ('domain' in row) row.domain = r.domain;
    if ('classification' in row) row.classification = r.classification;
    if ('leanStatus' in row) row.leanStatus = r.leanStatus;
    if ('gapStatus' in row) row.gapStatus = r.gapStatus;
    if ('currentClassification' in row) row.currentClassification = r.classification;
    if ('currentLeanStatus' in row) row.currentLeanStatus = r.leanStatus;
    if ('currentGapStatus' in row) row.currentGapStatus = r.gapStatus;
    if ('currentRefinementStatus' in row) row.currentRefinementStatus = r.refinementStatus;
    if ('refinementStatus' in row) row.refinementStatus = r.refinementStatus;
    if ('oracleFiles' in row) row.oracleFiles = r.oracleVectors.slice();
    if (Array.isArray(row.oracleVectors)) row.oracleVectors = r.oracleVectors.slice();
    else if (typeof row.oracleVectors === 'number') row.oracleVectors = r.oracleVectors.length;
    else if (row.oracleVectors && typeof row.oracleVectors === 'object') row.oracleVectors = { files: r.oracleVectors.slice(), total: r.oracleVectors.length };
  };
  for (const [rel, key] of [[C4 + '/conformance/mapping.json', 'rules'], [C4 + '/conformance/conformance-report.json', 'rules'], [C4 + '/lean-depth-matrix.json', 'rules'], [C4 + '/coverage-matrix.json', 'rows']]) {
    const obj = read(rel);
    for (const row of obj[key] || []) syncRow(row);
    write(rel, obj);
  }
}

function writeLeanCompletenessFixtures(template) {
  normalizeSelftestSources(template);
  const decisions = JSON.parse(fs.readFileSync(path.join(template, DECISIONS_JSON), 'utf8'));
  const registry = JSON.parse(fs.readFileSync(path.join(template, C4 + '/rule-registry.json'), 'utf8'));
  const lc = decisions.leanCompleteness || {};
  const cls = lc.classification || {};
  const order = ['lean-model-complete', 'bridgeable-now', 'runtime-dependent-bridge', 'policy'];
  const s0 = loadSources(template, []);
  const statusById = new Map();
  let counts0 = null;
  if (s0) {
    counts0 = validateSources(s0, []);
    if (counts0) { try { const built0 = buildMatrix(s0, decisions, counts0, []); for (const r of built0.matrix.rules) statusById.set(r.ruleId, r.status); } catch (e) { /* ignore fixture status derivation */ } }
  }
  if (counts0) {
    // Keep the selftest template self-consistent even while real sources are mid-sync:
    // derive baselineCounts and leanCompleteness formal/coverage counts from the template sources.
    decisions.baselineCounts = JSON.parse(JSON.stringify(counts0));
    Object.assign(decisions.leanCompleteness, {
      bridgedRules: counts0.bridgedRules, bridgedProven: counts0.bridgedProven, bridgedRuntimeEquivalence: counts0.formal.bridgedRuntimeEquivalence, refinedRules: counts0.refinedRules,
      c4SpecAudits: counts0.formal.c4SpecAudits, c4RefinementAudits: counts0.formal.c4RefinementAudits, refinementModules: counts0.formal.refinementModules, ruleTheoremClaims: counts0.formal.ruleTheoremClaims,
      modelProofCoverage: { totalRules: 316, modeledRules: 316, rulesAtTarget: 316, rulesWithLeanModelGap: 0, c4SpecAudits: counts0.formal.c4SpecAudits, ruleTheoremClaims: counts0.formal.ruleTheoremClaims, leanLayerGaps: 0 },
      bridgeCoverage: { totalRules: 316, bridgedRules: counts0.bridgedRules, bridgedProven: counts0.bridgedProven, bridgedRuntimeEquivalence: counts0.formal.bridgedRuntimeEquivalence, refinedRules: counts0.refinedRules, bridgeableNowRules: decisions.leanCompleteness.bridgeableNow, runtimeDependentBridgeRules: decisions.leanCompleteness.runtimeDependentBridge, policyRules: decisions.leanCompleteness.policy, unbridgedRules: 316 - counts0.bridgedRules, refinementModules: counts0.formal.refinementModules, c4RefinementAudits: counts0.formal.c4RefinementAudits, fakeBridges: 0 }
    });
    fs.writeFileSync(path.join(template, DECISIONS_JSON), JSON.stringify(decisions, null, 2) + '\n');
  }
  const rtoIdsByRule = new Map();
  for (const ob of decisions.runtimeEquivalenceObligations || []) for (const rid of ob.ruleIds || []) if (!rtoIdsByRule.has(rid)) rtoIdsByRule.set(rid, ob.id);
  const sortedRules = [...registry.rules].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  const rows = [];
  let idx = 0;
  for (const k of order) {
    const n = typeof cls[k] === 'number' ? cls[k] : 0;
    for (let i = 0; i < n && idx < sortedRules.length; i += 1, idx += 1) {
      const rule = sortedRules[idx];
      const row = { ruleId: rule.id, domain: rule.domain, title: rule.title, classification: k, leanStatus: rule.leanStatus, refinementStatus: rule.refinementStatus };
      if (k === 'lean-model-complete') row.reason = 'complete Lean model proof (selftest fixture)';
      else if (k === 'bridgeable-now') { row.reason = 'target-matching verified kernel bridgeable now (selftest fixture)'; row.bridgeEvidence = 'selftest bridge evidence'; row.bridgedNow = true; row.bridgeStatus = 'proven'; row.refinementModule = 'Selftest'; row.theorems = ['selftest_bridge']; }
      else if (k === 'runtime-dependent-bridge') { row.rtoId = rtoIdsByRule.get(rule.id) || (decisions.runtimeEquivalenceObligations[0] || {}).id || 'RTO-01'; row.rtoGroup = row.rtoId; row.rtoIds = [row.rtoId]; row.reason = 'runtime-dependent kernel; tracked under ' + row.rtoId + ' (selftest fixture)'; }
      else { row.reason = 'L2Solo policy/configurable extension; not a C4 Lean model rule (selftest fixture)'; row.policyRationale = 'L2Solo policy/configurable extension'; }
      rows.push(row);
    }
  }
  while (idx < sortedRules.length) { const rule = sortedRules[idx]; idx += 1; rows.push({ ruleId: rule.id, domain: rule.domain, title: rule.title, classification: 'policy', reason: 'L2Solo policy/configurable extension (selftest fixture)', policyRationale: 'L2Solo policy/configurable extension' }); }
  const counts = Object.fromEntries(order.map((k) => [k, rows.filter((r) => r.classification === k).length]));
  const lcMatrix = {
    schemaVersion: 1, schema: 'lean-completeness-matrix/v1', status: lc.status || 'lean-complete', publicSafe: true,
    counts, classification: counts, rules: rows,
    modelProofCoverage: lc.modelProofCoverage !== undefined ? lc.modelProofCoverage : { rules: counts['lean-model-complete'], total: 316, pct: 0 },
    bridgeCoverage: lc.bridgeCoverage !== undefined ? lc.bridgeCoverage : { rules: counts['bridgeable-now'], total: 316, pct: 0 },
    c4SpecAudits: lc.c4SpecAudits, c4RefinementAudits: lc.c4RefinementAudits, refinementModules: lc.refinementModules, ruleTheoremClaims: lc.ruleTheoremClaims,
    pureLeanGapsRemaining: 0, p3Closed: 3, fakeBridges: 0,
    rtoCoverage: { rtoGroups: (decisions.runtimeEquivalenceObligations || []).length, ruleIds: new Set((decisions.runtimeEquivalenceObligations || []).flatMap((o) => o.ruleIds || [])).size }
  };
  fs.writeFileSync(path.join(template, LEAN_COMPLETENESS_MATRIX), JSON.stringify(lcMatrix, null, 2) + '\n');
  const obligations = decisions.runtimeEquivalenceObligations || [];
  const allRuleIds = Array.from(new Set(obligations.flatMap((o) => o.ruleIds || []))).sort();
  const rtoGroups = obligations.map((o) => ({ id: o.id, title: o.title, group: o.group, scope: o.scope, goal: o.goal, obligation: o.obligation, closure: o.closure, ruleIds: o.ruleIds.slice(), ruleCount: o.ruleIds.length }));
  const runtimeHandoffIds = allRuleIds.filter((rid) => statusById.get(rid) === 'runtime-handoff');
  const handoff = {
    schemaVersion: 1, schema: 'c4-lean-to-rust-handoff/v1', title: 'Selftest handoff', goal: GOAL_V15_CANONICAL, status: 'reference-perfect', publicSafe: true,
    readyForGoalV15: true, readyForRuntime: true,
    counts: { rtoGroups: rtoGroups.length, ruleIds: allRuleIds.length, uniqueRuleIds: allRuleIds.length, runtimeHandoff: runtimeHandoffIds.length, resolvedResidual: allRuleIds.length - runtimeHandoffIds.length },
    ruleIds: allRuleIds,
    rtoGroups,
    rules: allRuleIds.map((rid) => ({ ruleId: rid, rtoId: rtoIdsByRule.get(rid) || null, status: statusById.get(rid) || null }))
  };
  fs.writeFileSync(path.join(template, HANDOFF_PACK), JSON.stringify(handoff, null, 2) + '\n');
  return { lcMatrix, handoff };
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
  writeLeanCompletenessFixtures(template);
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
  const matMut = (fn) => (dir) => mutateJson(dir, MATRIX_JSON, fn);
  const lcMut = (fn) => (dir) => mutateJson(dir, LEAN_COMPLETENESS_MATRIX, fn);
  const handoffMut = (fn) => (dir) => mutateJson(dir, HANDOFF_PACK, fn);
  const obligationEntry = (over = {}) => Object.assign({
    id: 'RTO-SELFTEST', title: 'Selftest runtime-equivalence obligation', group: 'runtime-kernel-equivalence',
    scope: 'runtime-equivalence', goal: GOAL_V15_CANONICAL, ruleIds: ['death.exp_loss_brackets'],
    obligation: 'Prove the Goal v15 one-pass clean-core runtime kernel refines the reference model.',
    closure: 'Goal v15 Aeneas/Lean runtime refinement proof over clean-core kernels/state.',
    handoffIssues: ['https://github.com/TON14/L2Solo/issues/295'], semanticItemIds: ['A10']
  }, over);
  const runGeneratedCase = (name, mutateDecisions) => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'c4-runtime-target-gen-'));
    fs.cpSync(template, dir, { recursive: true });
    try {
      mutateJson(dir, DECISIONS_JSON, mutateDecisions);
      const wres = runWrite(dir);
      if (!wres.ok) { cases.push({ name, errors: wres.errors, ok: false }); return; }
      const res = runCheck(dir, { quiet: true });
      cases.push({ name, errors: res.errors, ok: res.ok });
    } catch (e) {
      cases.push({ name, errors: ['selftest setup failed: ' + e.message], ok: false, setupError: true });
    } finally {
      try { fs.rmSync(dir, { recursive: true, force: true }); } catch (e) { /* ignore */ }
    }
  };
  runCase('positive: clean generated fixture passes --check');
  runGeneratedCase('positive: runtime-handoff rule override accepted (write+check)', (d) => {
    const rid = 'death.exp_loss_brackets';
    d.ruleOverrides[rid] = Object.assign({}, d.ruleOverrides[rid] || { reason: 'selftest runtime-handoff override' }, {
      status: 'runtime-handoff',
      handoffIssue: 'https://github.com/TON14/L2Solo/issues/295',
      openIssue: 'https://github.com/TON14/L2Solo/issues/295'
    });
  });
  runGeneratedCase('positive: Goal v15 runtime-equivalence obligation wording accepted (write+check)', (d) => {
    d.runtimeEquivalenceObligations = d.runtimeEquivalenceObligations.map((o, i) => (i === 0 ? Object.assign({}, o, { obligation: o.obligation + ' Under Goal v15 one-pass clean-core runtime.', closure: o.closure + ' Goal v15 one-pass clean-core runtime closure.' }) : o));
  });
  runGeneratedCase('positive: shorter Goal v15 clean-core runtime wording accepted in row override (write+check)', (d) => {
    const rid = 'death.exp_loss_brackets';
    d.ruleOverrides[rid] = Object.assign({}, d.ruleOverrides[rid], { runtimeExpectation: 'Goal v15 clean-core runtime: align death penalty pipeline to the final target.' });
  });
  runGeneratedCase('positive: Goal v14 Lean-completeness wording allowed in semantic item evidence (write+check)', (d) => {
    d.semanticItems[0].evidence = d.semanticItems[0].evidence + ' Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization evidence.';
  });
  runGeneratedCase('positive: negated zero-field wording accepted (write+check)', (d) => {
    const rid = Object.keys(d.ruleOverrides)[0] || 'death.exp_loss_brackets';
    d.ruleOverrides[rid] = Object.assign({}, d.ruleOverrides[rid] || { reason: 'selftest negated wording' }, {
      canonicalRuleOrDefault: 'Selftest target: no reference limitations, zero data gaps, no open divergences, no open/TBD targets.'
    });
  });
  runGeneratedCase('positive: lead-decided sign-off with negated user-required wording accepted', (d) => {
    d.signOff.items[0].rationale = d.signOff.items[0].rationale + ' No user sign-off required.';
  });
  runCase('negative: missing rule row', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.rules.splice(0, 1); }));
  runCase('negative: extra unknown rule row', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.rules.push({ ...m.rules[0], ruleId: 'extra.unknown.rule' }); }));
  runCase('negative: invalid targetClass', rowMut((row) => { row.targetClass = 'C4-canonical-unknown'; }));
  runCase('negative: legacy explicit-ceiling targetClass in row', rowMut((row) => { row.targetClass = 'explicit-ceiling/default'; }));
  runCase('negative: legacy out-of-scope row', rowMut((row) => { row.targetClass = 'out-of-scope'; row.authorityLabel = 'out-of-scope'; row.status = 'out-of-scope'; }));
  runCase('negative: explicit defaults/ceilings wording in row', rowMut((row) => { row.canonicalRuleOrDefault = 'explicit defaults/ceilings frozen'; }));
  runCase('negative: out-of-target ceiling wording in row', rowMut((row) => { row.runtimeExpectation = 'out-of-target ceiling remains'; }));
  runCase('negative: runtimeExpectation still says Goal v12', rowMut((row) => { row.runtimeExpectation = 'Goal v12: do runtime work'; }));
  runCase('negative: runtimeExpectation still says Goal v13 clean-core runtime', rowMut((row) => { row.runtimeExpectation = 'Goal v13 clean-core runtime: do runtime work'; }));
  runCase('negative: override reason still says Goal 12', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].reason = 'Goal 12: do runtime work'; }));
  runCase('negative: override reason still says Goal 13', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].reason = 'Goal 13: do runtime work'; }));
  runCase('negative: override reason contains formalProofDebt', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].reason = 'tracked in formalProofDebt'; }));
  runCase('negative: override reason contains limitation wording', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].reason = 'recorded limitation'; }));
  runCase('negative: root notes still say Goal 13', decMut((d) => { d.notes = 'Goal 13: do runtime work'; }));
  runCase('negative: root notes contain readyForGoalV13', decMut((d) => { d.notes = 'readyForGoalV13 true'; }));
  runCase('negative: schemaNotes contain limitation wording', decMut((d) => { d.schemaNotes[0] = 'recorded limitation'; }));
  runCase('negative: legacy explicit-ceiling status in row', rowMut((row) => { row.status = 'explicit-ceiling'; }));
  runCase('negative: legacy provisional authorityLabel in row', rowMut((row) => { row.authorityLabel = 'C4-internal-provisional'; }));
  runCase('negative: invalid authorityLabel', rowMut((row) => { row.authorityLabel = 'C4-mystery'; }));
  runCase('negative: invalid status', rowMut((row) => { row.status = 'open'; }));
  runCase('negative: data-handoff status rejected in row', rowMut((row) => { row.status = 'data-handoff'; row.handoffIssue = null; row.openIssue = null; row.issueRefs = []; }));
  runCase('negative: matrix status not reference-perfect', matMut((m) => { m.status = 'ready-for-runtime'; m.metadata.status = 'ready-for-runtime'; }));
  runCase('negative: matrix readyForGoalV14 false', matMut((m) => { m.readyForGoalV14 = false; m.metadata.readyForGoalV14 = false; }));
  runCase('negative: stale matrix readyForGoalV13 property', matMut((m) => { m.readyForGoalV13 = true; }));
  runCase('negative: stale metadata readyForGoalV13 property', matMut((m) => { m.metadata.readyForGoalV13 = true; }));
  runCase('negative: matrix semanticUnresolved > 0', matMut((m) => { m.semanticUnresolved = 1; m.metadata.semanticUnresolved = 1; m.metadata.counts.matrix.semanticUnresolved = 1; }));
  runCase('negative: matrix signOff userSignOffRequired true', matMut((m) => { m.signOff.userSignOffRequired = true; }));
  runCase('negative: matrix signOff item pending', matMut((m) => { m.signOff.items[0].status = 'pending-lead-sign-off'; }));
  runCase('negative: stale metadata count', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.metadata.counts.rules = 315; }));
  runCase('negative: stale formal audit count', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.formalAudit.counts.bridgedRules = (m.formalAudit.counts.bridgedRules || 0) + 1; }));
  runCase('negative: stale formalProofDebt reference section present', matMut((m) => { m.formalProofDebt = { status: 'legacy' }; }));
  runCase('negative: stale runtime-only count', (dir) => mutateJson(dir, MATRIX_JSON, (m) => { m.runtimeOnly.counts.mismatch.rules = (m.runtimeOnly.counts.mismatch.rules || 0) + 1; }));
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
  runCase('negative: decisions modelSyncDebt non-zero number', decMut((d) => { d.modelSyncDebt = 3; }));
  runCase('negative: decisions modelSyncDebt legacy array rejected', decMut((d) => { d.modelSyncDebt = [{ id: 'MSD-X', status: 'resolved' }]; }));
  runCase('negative: readyForRuntime false', decMut((d) => { d.readyForRuntime = false; }));
  runCase('negative: readyForGoalV14 false in decisions', decMut((d) => { d.readyForGoalV14 = false; }));
  runCase('negative: stale readyForGoalV13 in decisions', decMut((d) => { d.readyForGoalV13 = true; }));
  runCase('negative: decisions status not reference-perfect', decMut((d) => { d.status = 'ready-for-runtime'; }));
  runCase('negative: decisions semanticUnresolved > 0', decMut((d) => { d.semanticUnresolved = 1; }));
  runCase('negative: decisions legacy targetClass definition key', decMut((d) => { d.targetClasses['explicit-ceiling/default'] = 'legacy key'; }));
  runCase('negative: decisions semantic item explicit-ceiling target', decMut((d) => { d.semanticItems[0].targetClass = 'explicit-ceiling/default'; }));
  runCase('negative: decisions component out-of-scope', decMut((d) => { d.semanticItems.find((i) => i.id === 'A10').components[0].targetClass = 'out-of-scope'; }));
  runCase('negative: decisions semantic item data-handoff status', decMut((d) => { const it = d.semanticItems[0]; it.status = 'data-handoff'; it.handoffIssue = null; it.openIssue = null; }));
  runCase('negative: decisions computed semanticUnresolved from item wording', decMut((d) => { d.semanticItems[0].evidence = 'target remains open for review'; }));
  runCase('negative: decisions signOff userSignOffRequired true', decMut((d) => { d.signOff.userSignOffRequired = true; }));
  runCase('negative: decisions signOff userSignOffRequired missing', decMut((d) => { delete d.signOff.userSignOffRequired; }));
  runCase('negative: decisions signOff item not signed-off', decMut((d) => { d.signOff.items[0].status = 'pending-lead-sign-off'; }));
  runCase('negative: decisions signOff user-required wording', decMut((d) => { d.signOff.items[0].rationale = d.signOff.items[0].rationale + ' User sign-off is required.'; }));
  runCase('negative: decisions runtimeReadiness stale readyForGoalV13', decMut((d) => { d.runtimeReadiness = Object.assign({ status: 'reference-perfect', readyForRuntime: true, readyForGoalV14: true }, d.runtimeReadiness || {}, { readyForGoalV13: true }); }));
  runCase('negative: source drift (rule title changed)', (dir) => mutateJson(dir, C4 + '/rule-registry.json', (r) => { r.rules[0].title = r.rules[0].title + ' drift'; }));
  runCase('negative: source count drift changes baseline', (dir) => mutateJson(dir, C4 + '/conformance/mapping.json', (m) => { m.rules[0].conformanceClass = m.rules[0].conformanceClass === 'model-only' ? 'data-only' : 'model-only'; }));
  // Goal v13 reference-perfect zero fields.
  for (const field of ['referenceLimitations', 'dataGaps', 'openUnresolvedDivergences', 'referenceProofDebt', 'explicitCeiling', 'C4OutOfScope', 'mediumConfidenceOpen', 'modelSyncDebt']) {
    runCase('negative: non-zero matrix zero field ' + field, matMut((m) => { m[field] = 1; m.metadata[field] = 1; m.metadata.counts.matrix[field] = 1; }));
  }
  for (const field of ['referenceLimitations', 'dataGaps', 'openUnresolvedDivergences', 'referenceProofDebt', 'explicitCeiling', 'C4OutOfScope', 'mediumConfidenceOpen']) {
    runCase('negative: non-zero decisions zero field ' + field, decMut((d) => { d[field] = 1; }));
  }
  // Medium confidence rejected (rows, items, components, overrides).
  runCase('negative: medium confidence row', rowMut((row) => { row.evidenceConfidence = 'medium'; }));
  runCase('negative: medium confidence decisions override', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].evidenceConfidence = 'medium'; }));
  runCase('negative: medium confidence semantic item', decMut((d) => { d.semanticItems[0].evidenceConfidence = 'medium'; }));
  runCase('negative: medium confidence semantic component', decMut((d) => { d.semanticItems.find((i) => i.id === 'A6').components[0].evidenceConfidence = 'medium'; }));
  runCase('negative: low confidence row', rowMut((row) => { row.evidenceConfidence = 'low'; }));
  // Reference limitation / data-gap / open-divergence wording rejected.
  runCase('negative: recorded limitation wording in row canonical', rowMut((row) => { row.canonicalRuleOrDefault = row.canonicalRuleOrDefault + ' (recorded limitation)'; }));
  runCase('negative: data gap wording in row runtimeExpectation', rowMut((row) => { row.runtimeExpectation = row.runtimeExpectation + '; data gap remains'; }));
  runCase('negative: open divergence wording in row summary', rowMut((row) => { row.publicDivergence.summary = row.publicDivergence.summary + '; open divergence'; }));
  runCase('negative: limitation wording in decisions semantic item', decMut((d) => { d.semanticItems[0].evidence = d.semanticItems[0].evidence + ' recorded limitations'; }));
  runCase('negative: reference proof debt wording in decisions override', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].canonicalRuleOrDefault = (d.ruleOverrides[rid].canonicalRuleOrDefault || 'x') + ' reference proof debt'; }));
  runCase('negative: needs-evidence wording in decisions component', decMut((d) => { const c = d.semanticItems.find((i) => i.id === 'A6').components[0]; c.scopeReference = (c.scopeReference || 'x') + ' needs evidence'; }));
  runCase('negative: unresolved wording in divergence input', (dir) => mutateJson(dir, C4 + '/reference-divergences.json', (r) => { r.divergences[0].summary = r.divergences[0].summary + ' unresolved question'; }));
  runCase('negative: data_gap divergence classification input', (dir) => mutateJson(dir, C4 + '/reference-divergences.json', (r) => { r.divergences[0].classification = 'data_gap'; }));
  runCase('negative: unresolved wording in DEC register input', (dir) => mutateJson(dir, C4 + '/reference-divergences.json', (r) => { r.decisionRegister[0].status = r.decisionRegister[0].status + ' unresolved divergence'; }));
  // data-handoff status eliminated.
  runCase('negative: data-handoff decisions override', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].status = 'data-handoff'; d.ruleOverrides[rid].handoffIssue = 'https://github.com/TON14/L2Solo/issues/295'; d.ruleOverrides[rid].openIssue = 'https://github.com/TON14/L2Solo/issues/295'; }));
  runCase('negative: data-handoff decisions component', decMut((d) => { d.semanticItems.find((i) => i.id === 'A10').components[0].status = 'data-handoff'; }));
  runCase('negative: data-handoff legacy statusValues definition', decMut((d) => { d.statusValues['data-handoff'] = 'legacy status'; }));
  // Goal v14 runtime-equivalence obligations and referenceProofDebt.
  runCase('negative: obligation reference scope counts as referenceProofDebt', decMut((d) => { d.runtimeEquivalenceObligations = [...d.runtimeEquivalenceObligations, obligationEntry({ id: 'RTO-REF', scope: 'reference' })]; }));
  runCase('negative: obligation goal not Goal v15', decMut((d) => { d.runtimeEquivalenceObligations[0].goal = 'Goal v13 clean-core runtime'; }));
  runCase('negative: obligation missing closure', decMut((d) => { delete d.runtimeEquivalenceObligations[0].closure; }));
  runCase('negative: obligation unknown rule', decMut((d) => { d.runtimeEquivalenceObligations = [...d.runtimeEquivalenceObligations, obligationEntry({ id: 'RTO-UNKNOWN', ruleIds: ['ghost.rule'] })]; }));
  runCase('negative: obligation duplicate id', decMut((d) => { d.runtimeEquivalenceObligations = [...d.runtimeEquivalenceObligations, obligationEntry({ id: d.runtimeEquivalenceObligations[0].id })]; }));
  runCase('negative: obligation bad handoff issue', decMut((d) => { d.runtimeEquivalenceObligations[0].handoffIssues = ['not-a-url']; }));
  runCase('negative: empty runtime-equivalence obligations', decMut((d) => { d.runtimeEquivalenceObligations = []; }));
  runCase('negative: referenceProofDebtRuleIds present', decMut((d) => { d.referenceProofDebtRuleIds = ['death.exp_loss_brackets']; }));
  {
    const regForSelftest = JSON.parse(fs.readFileSync(path.join(template, C4 + '/rule-registry.json'), 'utf8'));
    const templatePartial = (regForSelftest.rules || []).filter((r) => r.refinementStatus === 'partial').map((r) => r.id);
    if (templatePartial.length > 0) {
      runCase('negative: partial refinement not covered by runtime-equivalence obligation', decMut((d) => {
        d.runtimeEquivalenceObligations = (d.runtimeEquivalenceObligations || []).map((o) => Object.assign({}, o, { ruleIds: (o.ruleIds || []).filter((rid) => !templatePartial.includes(rid)) })).filter((o) => o.ruleIds.length > 0);
        d.runtimeEquivalenceObligations.push(obligationEntry({ id: 'RTO-COVER-OTHER', ruleIds: ['death.exp_loss_brackets'] }));
      }));
    }
  }
  runCase('negative: stale formalProofDebtPolicy in decisions', decMut((d) => { d.formalProofDebtPolicy = { deathPartyAeneasRuleIds: [], bridgeableFollowUpRuleIds: [] }; }));
  runCase('negative: matrix referenceProofDebt > 0', matMut((m) => { m.referenceProofDebt = 1; m.metadata.referenceProofDebt = 1; m.metadata.counts.matrix.referenceProofDebt = 1; }));
  // Stale Goal v13 / Goal v14 handoff wording.
  runCase('negative: Goal v13 wording in decisions override', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].runtimeExpectation = 'Goal v13 clean-core runtime: do runtime work'; }));
  runCase('negative: Goal v13 wording in decisions semantic item', decMut((d) => { d.semanticItems[0].runtimeExpectation = 'Goal v13 clean-core runtime: do runtime work'; }));
  runCase('negative: Goal v13 wording in decisions component', decMut((d) => { d.semanticItems.find((i) => i.id === 'A6').components[0].runtimeExpectation = 'Goal v13 clean-core runtime: do runtime work'; }));
  // Gate fidelity: derived crosswalk/mismatch/blocking/existing-tests counts (source totals are verified by baselineCounts + drift).
  runCase('negative: crosswalk entry count drift from source', matMut((m) => { m.runtimeOnly.crosswalk.entryCount = (m.runtimeOnly.crosswalk.entryCount || 0) + 1; m.runtimeOnly.counts.crosswalk.entries = (m.runtimeOnly.counts.crosswalk.entries || 0) + 1; }));
  runCase('negative: crosswalk unsupported count drift from source', matMut((m) => { m.runtimeOnly.crosswalk.unsupportedCount = (m.runtimeOnly.crosswalk.unsupportedCount || 0) + 1; m.runtimeOnly.counts.crosswalk.unsupported = (m.runtimeOnly.counts.crosswalk.unsupported || 0) + 1; }));
  runCase('negative: crosswalk explained runtime-lag count drift from source', matMut((m) => { m.runtimeOnly.crosswalk.explainedRuntimeLagCount = (m.runtimeOnly.crosswalk.explainedRuntimeLagCount || 0) - 1; m.runtimeOnly.counts.crosswalk.explainedRuntimeLag = (m.runtimeOnly.counts.crosswalk.explainedRuntimeLag || 0) - 1; }));
  runCase('negative: blocking count drift from source', matMut((m) => { m.runtimeOnly.blocking.rules = (m.runtimeOnly.blocking.rules || 0) + 1; m.runtimeOnly.counts.blocking = (m.runtimeOnly.counts.blocking || 0) + 1; }));
  runCase('negative: existing tests pass drift from source', matMut((m) => { m.runtimeOnly.existingTests.pass = (m.runtimeOnly.existingTests.pass || 0) - 1; }));
  runCase('negative: mismatch rule count drift from source', matMut((m) => { m.runtimeOnly.counts.mismatch.rules = (m.runtimeOnly.counts.mismatch.rules || 0) + 1; }));
  runCase('negative: new-finding mismatch', (dir) => mutateJson(dir, C4 + '/conformance/conformance-report.json', (r) => { r.mismatchAnalysis.counts.newFindingRules = 1; r.mismatchAnalysis.newFindings = [{ ruleId: 'selftest.new.finding' }]; }));
  runCase('negative: matrix readyForGoalV15 false', matMut((m) => { m.readyForGoalV15 = false; m.metadata.readyForGoalV15 = false; }));
  runCase('negative: stale matrix readyForGoalV13 property', matMut((m) => { m.readyForGoalV13 = true; }));
  runCase('negative: stale metadata readyForGoalV13 property', matMut((m) => { m.metadata.readyForGoalV13 = true; }));
  runCase('negative: matrix leanCompleteness missing', matMut((m) => { delete m.leanCompleteness; }));
  runCase('negative: metadata leanCompleteness missing', matMut((m) => { delete m.metadata.leanCompleteness; }));
  runCase('negative: matrix leanCompleteness classification drift', matMut((m) => { m.leanCompleteness.classification.policy += 1; }));
  runCase('negative: decisions leanCompleteness missing', decMut((d) => { delete d.leanCompleteness; }));
  runCase('negative: decisions readyForGoalV15 false', decMut((d) => { d.readyForGoalV15 = false; }));
  runCase('negative: decisions readyForGoalV15 non-boolean', decMut((d) => { d.readyForGoalV15 = 'yes'; }));
  runCase('negative: decisions leanCompleteness readyForGoalV15 false', decMut((d) => { d.leanCompleteness.readyForGoalV15 = false; }));
  runCase('negative: decisions leanCompleteness classification sum mismatch', decMut((d) => { d.leanCompleteness.classification.policy += 1; }));
  runCase('negative: decisions leanCompleteness classification disagree with matrix', decMut((d) => { d.leanCompleteness.classification['lean-model-complete'] -= 1; d.leanCompleteness.classification['runtime-dependent-bridge'] += 1; }));
  runCase('negative: decisions leanCompleteness matrix path wrong', decMut((d) => { d.leanCompleteness.matrix = 'verification/c4/other.json'; }));
  runCase('negative: decisions leanCompleteness handoffPack path wrong', decMut((d) => { d.leanCompleteness.handoffPack = 'verification/c4/other-handoff.json'; }));
  runCase('negative: decisions leanCompleteness status wrong', decMut((d) => { d.leanCompleteness.status = 'not-complete'; }));
  runCase('negative: decisions leanCompleteness bridgedRules mismatch', decMut((d) => { d.leanCompleteness.bridgedRules = (d.leanCompleteness.bridgedRules || 0) + 1; }));
  runCase('negative: decisions leanCompleteness pureLeanGapsRemaining non-zero', decMut((d) => { d.leanCompleteness.pureLeanGapsRemaining = 1; }));
  runCase('negative: decisions leanCompleteness p3Closed not 3', decMut((d) => { d.leanCompleteness.p3Closed = 2; }));
  runCase('negative: decisions leanCompleteness fakeBridges non-zero', decMut((d) => { d.leanCompleteness.fakeBridges = 1; }));
  runCase('negative: decisions leanCompleteness rtoCoverage wrong', decMut((d) => { d.leanCompleteness.rtoCoverage.ruleIds = 272; }));
  runCase('negative: decisions leanCompleteness modelProofCoverage mismatch', decMut((d) => { d.leanCompleteness.modelProofCoverage = { rules: 1, total: 316, pct: 0 }; }));
  runCase('negative: decisions leanCompleteness bridgeCoverage mismatch', decMut((d) => { d.leanCompleteness.bridgeCoverage = { rules: 999, total: 316, pct: 100 }; }));
  runCase('negative: root goal missing Goal v15 runtime', decMut((d) => { d.goal = 'GIGA GOAL v14 — Lean Reference Completeness & Aeneas Bridge Maximization'; }));
  runCase('negative: root title missing Goal v14 Lean completeness', decMut((d) => { d.title = 'C4 Runtime Target Decisions — Goal v15 one-pass clean-core runtime'; }));
  runCase('negative: root notes contain Goal v14 clean-core runtime', decMut((d) => { d.notes = d.notes + ' Goal v14 clean-core runtime.'; }));
  runCase('negative: root schemaNotes contain Goal v14 runtime-equivalence', decMut((d) => { d.schemaNotes[0] = 'Goal v14 runtime-equivalence obligations.'; }));
  runCase('negative: lean-completeness-matrix.json missing', (dir) => fs.rmSync(path.join(dir, LEAN_COMPLETENESS_MATRIX)));
  runCase('negative: lean-completeness-matrix.json invalid JSON', (dir) => fs.writeFileSync(path.join(dir, LEAN_COMPLETENESS_MATRIX), '{broken'));
  runCase('negative: lean-completeness-matrix missing rows', lcMut((m) => { delete m.rules; }));
  runCase('negative: lean-completeness-matrix missing rule row', lcMut((m) => { m.rules.splice(0, 1); }));
  runCase('negative: lean-completeness-matrix duplicate rule row', lcMut((m) => { m.rules.push(Object.assign({}, m.rules[0])); }));
  runCase('negative: lean-completeness-matrix invalid classification', lcMut((m) => { m.rules[0].classification = 'mystery-class'; }));
  runCase('negative: lean-completeness-matrix missing reason', lcMut((m) => { const r = m.rules.find((x) => x.classification === 'lean-model-complete'); delete r.reason; }));
  runCase('negative: lean-completeness-matrix runtime-dependent-bridge without RTO', lcMut((m) => { const r = m.rules.find((x) => x.classification === 'runtime-dependent-bridge'); delete r.rtoId; delete r.rtoGroup; delete r.rtoIds; }));
  runCase('negative: lean-completeness-matrix runtime-dependent-bridge unknown RTO', lcMut((m) => { const r = m.rules.find((x) => x.classification === 'runtime-dependent-bridge'); r.rtoId = 'RTO-99'; r.rtoGroup = 'RTO-99'; r.rtoIds = ['RTO-99']; }));
  runCase('negative: lean-completeness-matrix policy without policy rationale', lcMut((m) => { const r = m.rules.find((x) => x.classification === 'policy'); r.reason = 'some reason'; delete r.policyRationale; }));
  runCase('negative: lean-completeness-matrix unbridged bridgeable-now', lcMut((m) => { const r = m.rules.find((x) => x.refinementStatus === 'none') || m.rules[0]; Object.assign(r, { classification: 'bridgeable-now', reason: 'bridgeable now', refinementStatus: 'none' }); delete r.bridgeEvidence; delete r.bridgedNow; delete r.bridgeStatus; delete r.refinementModule; delete r.theorems; }));
  runCase('negative: lean-completeness-matrix lean-model-complete contradicts partial Lean layer', lcMut((m) => { const r = m.rules.find((x) => x.classification === 'lean-model-complete'); r.leanLayerStatus = 'partial'; }));
  runCase('negative: lean-completeness-matrix fakeBridges non-zero', lcMut((m) => { m.fakeBridges = 1; }));
  runCase('negative: lean-completeness-matrix pureLeanGapsRemaining non-zero', lcMut((m) => { m.pureLeanGapsRemaining = 1; }));
  runCase('negative: lean-completeness-matrix p3Closed not 3', lcMut((m) => { m.p3Closed = 2; }));
  runCase('negative: lean-completeness-matrix c4SpecAudits mismatch', lcMut((m) => { m.c4SpecAudits = (m.c4SpecAudits || 0) + 1; }));
  runCase('negative: lean-completeness-matrix classification count disagrees with derived', lcMut((m) => { m.counts.policy = (m.counts.policy || 0) + 1; }));
  runCase('negative: lean-to-rust-handoff.json missing', (dir) => fs.rmSync(path.join(dir, HANDOFF_PACK)));
  runCase('negative: lean-to-rust-handoff.json invalid JSON', (dir) => fs.writeFileSync(path.join(dir, HANDOFF_PACK), '{broken'));
  runCase('negative: handoff wrong schema', handoffMut((h) => { h.schema = 'c4-handoff/wrong'; }));
  runCase('negative: handoff readyForGoalV15 false', handoffMut((h) => { h.readyForGoalV15 = false; }));
  runCase('negative: handoff rtoGroups 9', handoffMut((h) => { h.rtoGroups.pop(); }));
  runCase('negative: handoff duplicate RTO group', handoffMut((h) => { h.rtoGroups[1].id = h.rtoGroups[0].id; }));
  runCase('negative: handoff ruleIds 272', handoffMut((h) => { h.ruleIds = h.ruleIds.slice(1); }));
  runCase('negative: handoff duplicate ruleIds', handoffMut((h) => { h.ruleIds[1] = h.ruleIds[0]; }));
  runCase('negative: handoff missing RTO rule id from rtoGroups', handoffMut((h) => { h.rtoGroups[0].ruleIds = h.rtoGroups[0].ruleIds.slice(1); h.rtoGroups[0].ruleCount = h.rtoGroups[0].ruleIds.length; }));
  runCase('negative: handoff rules missing entry', handoffMut((h) => { h.rules.pop(); }));
  runCase('negative: handoff rules duplicate ruleId', handoffMut((h) => { h.rules[1].ruleId = h.rules[0].ruleId; }));
  runCase('negative: handoff rules extra unknown ruleId', handoffMut((h) => { h.rules[0].ruleId = 'ghost.rule'; }));
  runCase('negative: handoff rules invalid rtoId', handoffMut((h) => { h.rules[0].rtoId = 'RTO-99'; }));
  runCase('negative: handoff counts rtoGroups mismatch', handoffMut((h) => { h.counts.rtoGroups = 9; }));
  runCase('negative: handoff counts ruleIds mismatch', handoffMut((h) => { h.counts.ruleIds = 272; }));
  runCase('negative: handoff counts runtimeHandoff mismatch', handoffMut((h) => { h.counts.runtimeHandoff = (h.counts.runtimeHandoff || 0) + 1; }));
  runCase('negative: handoff counts resolvedResidual mismatch', handoffMut((h) => { h.counts.resolvedResidual = (h.counts.resolvedResidual || 0) + 1; }));
  runCase('negative: handoff group goal not Goal v15', handoffMut((h) => { h.rtoGroups[0].goal = 'Goal v13 clean-core runtime'; }));
  runCase('negative: row runtimeExpectation Goal v15 missing', matMut((m) => { const r = m.rules.find((x) => x.status === 'runtime-handoff'); r.runtimeExpectation = 'align runtime behavior to the final reference target'; }));
  runCase('negative: row runtimeExpectation Goal v14 clean-core runtime stale', rowMut((row) => { row.runtimeExpectation = 'Goal v14 clean-core runtime: do runtime work'; }));
  runCase('negative: row runtimeExpectation Goal v14 runtime-equivalence stale', rowMut((row) => { row.runtimeExpectation = 'Goal v14 runtime-equivalence obligation: do runtime work'; }));
  runCase('negative: row runtimeExpectation Goal v14 runtime handoff stale', rowMut((row) => { row.runtimeExpectation = 'Goal v14 runtime handoff: do runtime work'; }));
  runCase('negative: semantic item runtimeExpectation Goal v14 clean-core runtime stale', decMut((d) => { d.semanticItems[0].runtimeExpectation = 'Goal v14 clean-core runtime: do runtime work'; }));
  runCase('negative: component runtimeExpectation Goal v14 clean-core runtime stale', decMut((d) => { d.semanticItems.find((i) => i.id === 'A6').components[0].runtimeExpectation = 'Goal v14 clean-core runtime: do runtime work'; }));
  runCase('negative: override runtimeExpectation Goal v14 runtime-equivalence stale', decMut((d) => { const rid = Object.keys(d.ruleOverrides)[0]; d.ruleOverrides[rid].runtimeExpectation = 'Goal v14 runtime-equivalence: do runtime work'; }));
  runCase('negative: obligation goal not Goal v15', decMut((d) => { d.runtimeEquivalenceObligations[0].goal = 'Goal v13 clean-core runtime'; }));
  runCase('negative: obligation obligation Goal v14 clean-core runtime stale', decMut((d) => { d.runtimeEquivalenceObligations[0].obligation = d.runtimeEquivalenceObligations[0].obligation + ' Goal v14 clean-core runtime.'; }));
  runCase('negative: obligation closure Goal v14 runtime handoff stale', decMut((d) => { d.runtimeEquivalenceObligations[0].closure = d.runtimeEquivalenceObligations[0].closure + ' Goal v14 runtime handoff.'; }));
  runCase('negative: statusValues runtime-handoff Goal v14 stale', decMut((d) => { d.statusValues['runtime-handoff'] = 'Final reference target; Goal v14 clean-core runtime implements/aligns; handoff issue recorded.'; }));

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
  console.log('SELFTEST PASSED: ' + cases.length + ' cases (positive clean/runtime-handoff/Goal-v15 obligation/Goal-v14-Lean-evidence/negated-wording fixtures + negative missing/extra/invalid/legacy-label/non-zero zero fields/medium confidence/limitation-data-gap-open wording/data-handoff/obligations/referenceProofDebt/readyForGoalV13-stale/Goal-v13-handoff/Goal-v14-runtime-stale/leanCompleteness/lean-completeness-matrix/handoff-pack/10-RTO-273-ids/sign-off/open-TBD/missing-A/missing-sign-off/forbidden-token/source-drift/crosswalk-blocking-tests gates)');
}

function main() {
  const args = process.argv.slice(2);
  if (args.includes('--help')) {
    console.log('usage: check-runtime-target-matrix.mjs [--write|--check|--selftest] [--root=DIR]');
    return;
  }
  if (args.includes('--selftest')) { runSelftest(); return; }
  if (args.includes('--dump-counts')) {
    const rootArgDump = args.find((a) => a.startsWith('--root='));
    const rootDump = rootArgDump ? path.resolve(rootArgDump.slice('--root='.length)) : DEFAULT_ROOT;
    const errs = [];
    const sDump = loadSources(rootDump, errs);
    if (!sDump) { printErrors('FAIL: cannot load sources for --dump-counts', errs); process.exit(1); }
    const countsDump = validateSources(sDump, errs);
    if (!countsDump) { printErrors('FAIL: cannot compute counts for --dump-counts', errs); process.exit(1); }
    process.stdout.write(JSON.stringify(countsDump, null, 2) + '\n');
    return;
  }
  const rootArg = args.find((a) => a.startsWith('--root='));
  const root = rootArg ? path.resolve(rootArg.slice('--root='.length)) : DEFAULT_ROOT;
  if (args.includes('--write')) {
    const res = runWrite(root);
    if (!res.ok) { printErrors('FAIL: runtime target matrix --write failed', res.errors); process.exit(1); }
    for (const n of res.notes) console.log('info: ' + n);
    console.log('OK: runtime target matrix written: 316 rules / 8 domains / A1-A11 / reference-perfect / all zero fields 0 / readyForRuntime / readyForGoalV14 + readyForGoalV15 / leanCompleteness / 10 RTO groups / 273 rule ids / runtimeEquivalenceObligations / formalAudit / runtimeOnly / lead-decided sign-off');
    return;
  }
  if (args.includes('--check') || args.length === 0) {
    const res = runCheck(root);
    for (const n of res.notes) console.log('info: ' + n);
    if (!res.ok) { printErrors('FAIL: runtime target matrix drift guard', res.errors); process.exit(1); }
    console.log('OK: runtime target matrix fresh and drift-guarded (316 rules, 8 domains, A1-A11, reference-perfect, all zero fields 0, formalAudit, runtimeEquivalenceObligations, runtimeOnly, readyForRuntime, readyForGoalV14 + readyForGoalV15, leanCompleteness, 10 RTO groups / 273 rule ids, lead-decided sign-off; forbidden-token scan clean)');
    return;
  }
  console.error('unknown arguments: ' + args.join(' '));
  process.exit(2);
}
main();
