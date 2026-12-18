#!/usr/bin/env node
// C4 Runtime Target Matrix generator, drift guard and selftest (Goal v13 final
// reference-perfect schema: status reference-perfect, all reference zero fields 0,
// readyForRuntime + readyForGoalV14 true, lead-decided sign-off, separate Goal v14
// runtimeEquivalenceObligations).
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
  if (GOAL_STALE_RE.test(String(row.runtimeExpectation || ''))) reasons.push('runtimeExpectation still targets Goal v12/Goal v13 (use Goal v14)');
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
  const chkRuntime=(o,p)=>{if(!o||typeof o!=='object')return;if(Array.isArray(o)){o.forEach((v,i)=>chkRuntime(v,p+'['+i+']'));return;}for(const [k,v] of Object.entries(o)){if(k==='runtimeExpectation'&&typeof v==='string'&&GOAL_STALE_RE.test(v))reasons.push((p?p+'.':'')+k+' still targets Goal v12/Goal v13 (use Goal v14)');else chkRuntime(v,p?p+'.'+k:k);}};chkRuntime(item,'');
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
  if (row.status === 'runtime-handoff') return 'Goal v14 clean-core runtime: align runtime behavior to the final reference target for this rule (' + title + '), update runtime conformance/oracle parity, and close the handoff.' + refs;
  return 'Goal v14 clean-core runtime: no target change required; keep existing runtime behavior aligned to the final reference target (' + title + ') and keep oracle/vector parity.' + refs;
}

function validateRuntimeEquivalenceObligations(obligations, s, errors, where) {
  const ruleById = new Map(s.registry.rules.map((r) => [r.id, r]));
  if (!Array.isArray(obligations) || obligations.length === 0) {
    errors.push(where + ': runtimeEquivalenceObligations must be a non-empty array (separate Goal v14 runtime-equivalence obligations)');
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
    if (typeof ob.goal !== 'string' || !/\bGoal v14\b/i.test(ob.goal)) errors.push(w + ': goal must name Goal v14 clean-core runtime; got ' + JSON.stringify(ob.goal));
    if (!Array.isArray(ob.ruleIds) || ob.ruleIds.length === 0) errors.push(w + ': ruleIds must be a non-empty array');
    else for (const rid of ob.ruleIds) if (!ruleById.has(rid)) errors.push(w + ': unknown rule ' + rid);
    for (const f of ['title', 'obligation', 'closure']) if (typeof ob[f] === 'string' && hasTargetOpenMarker(ob[f])) errors.push(w + ': ' + f + ' contains open/TBD target wording');
    if (!Array.isArray(ob.handoffIssues)) errors.push(w + ': handoffIssues must be an array');
    else for (const u of ob.handoffIssues) if (!isIssueUrl(u)) errors.push(w + ': bad handoff issue ' + u);
    if (!Array.isArray(ob.semanticItemIds)) errors.push(w + ': semanticItemIds must be an array');
    else for (const a of ob.semanticItemIds) if (!SEMANTIC_IDS.includes(a)) errors.push(w + ': unknown semantic item ' + a);
  }
}

function validateDecisions(decisions, s, errors) {
  if (!decisions || typeof decisions !== 'object' || Array.isArray(decisions)) { errors.push('runtime-target-decisions.json: root must be an object'); return false; }
  const requiredRoot = ['schemaVersion', 'schema', 'title', 'goal', 'status', 'readyForRuntime', 'readyForGoalV14', ...REFERENCE_PERFECT_ZERO_FIELDS, 'publicSafe', 'date', 'baseCommit', 'branch', 'schemaNotes', 'targetClasses', 'authorityLabels', 'statusValues', 'evidenceConfidenceValues', 'baselineCounts', 'closedIssues', 'runtimeIssuePolicy', 'runtimeEquivalenceObligations', 'semanticItems', 'ruleOverrides', 'signOff', 'notes'];
  for (const k of requiredRoot) if (!(k in decisions)) errors.push('runtime-target-decisions.json: missing root field ' + k);
  if (decisions.schema !== 'c4-runtime-target-decisions/v1') errors.push('runtime-target-decisions.json: schema must be c4-runtime-target-decisions/v1');
  if (decisions.status !== SCHEMA_STATUS) errors.push('runtime-target-decisions.json: status must be ' + SCHEMA_STATUS + ' in the Goal v13 reference-perfect schema; got ' + JSON.stringify(decisions.status));
  if (decisions.readyForRuntime !== true) errors.push('runtime-target-decisions.json: readyForRuntime must be true');
  if (decisions.readyForGoalV14 !== true) errors.push('runtime-target-decisions.json: readyForGoalV14 must be true');
  for (const stale of ['readyForGoalV13', 'readyForGoalV12']) if (Object.prototype.hasOwnProperty.call(decisions, stale)) errors.push('runtime-target-decisions.json: ' + stale + ' is stale; use readyForGoalV14 (Goal v13 is reference-perfect, runtime is Goal v14)');
  for (const field of REFERENCE_PERFECT_ZERO_FIELDS) {
    if (typeof decisions[field] !== 'number' || decisions[field] !== 0) errors.push('runtime-target-decisions.json: ' + field + ' must be numeric 0 in the reference-perfect schema; got ' + JSON.stringify(decisions[field]));
  }
  if (Object.prototype.hasOwnProperty.call(decisions, 'formalProofDebtPolicy')) errors.push('runtime-target-decisions.json: formalProofDebtPolicy is stale; use runtimeEquivalenceObligations (Goal v14 runtime-equivalence obligations, referenceProofDebt=0)');
  if (typeof decisions.goal !== 'string' || !/\bGoal v13\b/i.test(decisions.goal) || !/\bGoal v14\b/i.test(decisions.goal)) errors.push('runtime-target-decisions.json: goal must name Goal v13 reference perfection and the Goal v14 clean-core runtime handoff; got ' + JSON.stringify(decisions.goal));
  if (decisions.publicSafe !== true) errors.push('runtime-target-decisions.json: publicSafe must be true');
  if (!Array.isArray(decisions.schemaNotes) || decisions.schemaNotes.length === 0) errors.push('runtime-target-decisions.json: schemaNotes must be non-empty');
  for (const [label, text] of [['title', decisions.title], ...((decisions.schemaNotes || []).map((x, i) => ['schemaNotes[' + i + ']', x])), ['notes', decisions.notes]]) {
    if (typeof text === 'string' && GOAL_STALE_RE.test(text)) errors.push('runtime-target-decisions.json: ' + label + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
  const rr = decisions.runtimeReadiness;
  if (rr !== undefined) {
    if (!rr || typeof rr !== 'object' || Array.isArray(rr)) errors.push('runtime-target-decisions.json: runtimeReadiness must be an object when present');
    else {
      if (rr.status !== SCHEMA_STATUS) errors.push('runtime-target-decisions.json: runtimeReadiness.status must be ' + SCHEMA_STATUS + ' when runtimeReadiness is present; got ' + JSON.stringify(rr.status));
      if (rr.readyForRuntime !== true) errors.push('runtime-target-decisions.json: runtimeReadiness.readyForRuntime must be true when runtimeReadiness is present');
      if (rr.readyForGoalV14 !== true) errors.push('runtime-target-decisions.json: runtimeReadiness.readyForGoalV14 must be true when runtimeReadiness is present');
      for (const stale of ['readyForGoalV13', 'readyForGoalV12']) if (Object.prototype.hasOwnProperty.call(rr, stale)) errors.push('runtime-target-decisions.json: runtimeReadiness.' + stale + ' is stale; use readyForGoalV14');
      if (Object.prototype.hasOwnProperty.call(rr, 'formalProofDebt')) errors.push('runtime-target-decisions.json: runtimeReadiness.formalProofDebt is stale; use runtimeEquivalenceObligations/formalAudit');
      for (const field of REFERENCE_PERFECT_ZERO_FIELDS) if (rr[field] !== undefined && rr[field] !== 0) errors.push('runtime-target-decisions.json: runtimeReadiness.' + field + ' must be 0 when present');
    }
  }
  if (!Array.isArray(decisions.closedIssues) || !decisions.closedIssues.every((n) => Number.isInteger(n) && n > 0)) errors.push('runtime-target-decisions.json: closedIssues must be positive integers');
  if (!decisions.runtimeIssuePolicy || !Array.isArray(decisions.runtimeIssuePolicy.nonRuntimeIssues) || !Number.isInteger(decisions.runtimeIssuePolicy.fallbackHandoffIssue)) errors.push('runtime-target-decisions.json: runtimeIssuePolicy invalid');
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
    {
      const fields = [];
      collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
      for (const f of fields) {
        if (hasUnresolvedTextMarker(f.text)) errors.push(where + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
        if (GOAL_STALE_RE.test(f.text)) errors.push(where + '.' + f.path + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
        if (typeof comp[f] === 'string' && GOAL_STALE_RE.test(comp[f])) errors.push(cw + ': ' + f + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
          if (hasUnresolvedTextMarker(text)) errors.push(cw + ': canonicalRuleOverrides[' + rid + '] contains reference limitation/data-gap/open/TBD/legacy target wording');
          if (GOAL_STALE_RE.test(text)) errors.push(cw + ': canonicalRuleOverrides[' + rid + '] still targets Goal v12/Goal v13 (use Goal v14)');
        }
      }
      {
        const compSkip = new Set(['componentId', 'targetClass', 'authorityLabel', 'status', 'evidenceConfidence', 'handoffIssue', 'openIssue', 'issueRefs', 'ruleIds', 'relatedRuleIds', 'classification', 'signOffRef', 'canonicalRuleOrDefault', 'runtimeExpectation', 'publicDivergenceSummary', 'canonicalRuleOverrides']);
        const fields = [];
        collectTextFields(comp, '', fields, compSkip);
        for (const f of fields) {
          if (hasUnresolvedTextMarker(f.text)) errors.push(cw + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
          if (GOAL_STALE_RE.test(f.text)) errors.push(cw + '.' + f.path + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
      if (GOAL_STALE_RE.test(v)) errors.push(ow + ': ' + k + ' still targets Goal v12/Goal v13 (use Goal v14)');
    }
    for (const f of ['canonicalRuleOrDefault', 'publicDivergenceSummary', 'runtimeExpectation']) {
      if (ov[f] !== undefined && (typeof ov[f] !== 'string' || !ov[f].trim())) errors.push(ow + ': ' + f + ' must be non-empty');
      if (typeof ov[f] === 'string' && hasUnresolvedTextMarker(ov[f])) errors.push(ow + ': ' + f + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
      if (typeof ov[f] === 'string' && GOAL_STALE_RE.test(ov[f])) errors.push(ow + ': ' + f + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
    if (so.userSignOffRequired !== false) errors.push('decisions.signOff.userSignOffRequired must be false (Goal v13 is lead-decided; no user sign-off required)');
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
    if (GOAL_STALE_RE.test(row.runtimeExpectation)) errors.push('row ' + rid + ': runtimeExpectation still targets Goal v12/Goal v13 (use Goal v14)');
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
  // Goal v13 reference-perfect zero fields + separate Goal v14 runtime-equivalence obligations.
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
  // Separate Goal v14 runtime-equivalence obligations (not reference proof debt).
  const runtimeEquivalenceObligations = Array.isArray(decisions.runtimeEquivalenceObligations) ? JSON.parse(JSON.stringify(decisions.runtimeEquivalenceObligations)) : [];
  validateRuntimeEquivalenceObligations(runtimeEquivalenceObligations, s, errors, 'decisions.runtimeEquivalenceObligations');
  const bridgedIds = rows.filter((r) => r.formalStatus.refinementStatus !== 'none').map((r) => r.ruleId).sort();
  const partialIds = rows.filter((r) => r.formalStatus.refinementStatus === 'partial').map((r) => r.ruleId).sort();
  const refinedIds = rows.filter((r) => r.formalStatus.classification === 'refined').map((r) => r.ruleId).sort();
  const coveredByObligations = new Set(runtimeEquivalenceObligations.flatMap((o) => (o && Array.isArray(o.ruleIds) ? o.ruleIds : [])));
  const formalAudit = {
    status: 'reference proof obligations 0; formal gates pass; runtime-equivalence obligations tracked separately for Goal v14',
    counts: {
      bridgedRules: counts.bridgedRules, bridgedProven: counts.bridgedProven, bridgedPartial: counts.bridgedPartial,
      refinedRules: counts.refinedRules, refinementStatus: counts.refinementStatus, semanticBlockers: 0,
      c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits,
      refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims
    },
    bridgedRuleIds: bridgedIds,
    refinedRuleIds: refinedIds,
    partialRefinementRuleIds: partialIds,
    gates: { zeroWarnings: true, standardAxiomsOnly: true, noSorryAdmit: true, c4SpecAudits: counts.formal.c4SpecAudits, c4RefinementAudits: counts.formal.c4RefinementAudits, refinementModules: counts.formal.refinementModules, ruleTheoremClaims: counts.formal.ruleTheoremClaims },
    semanticBlockers: [],
    fakeBridgeAudit: { fakeBridges: 0, partialToProvenDrift: 0, note: 'All ' + counts.formal.c4RefinementAudits + ' refinement theorems are audited with standard axioms only; partial refinement rules are listed in runtimeEquivalenceObligations for Goal v14; no fake bridge.' },
    runtimeEquivalenceObligationCount: runtimeEquivalenceObligations.length,
    runtimeEquivalenceObligationRuleCount: coveredByObligations.size,
    note: 'Reference proof obligations are closed; formal gates remain as audit evidence. Proving the future clean-core runtime refines the reference model is a Goal v14 runtime-equivalence obligation, not a reference limitation.'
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
    status: 'runtime-only parity lag; separate from Goal v14 runtime-equivalence obligations and the final reference target',
    sources: {
      mismatch: 'verification/c4/conformance/conformance-report.json mismatchAnalysis + rules[].divergenceAssessment; verification/c4/conformance/adapter-results.json',
      note: 'verification/c4/conformance/vector-mismatches.json is absent in this tree; mismatch data is derived from conformance-report.json. No Rust runtime/data/live change is claimed in Goal v13.'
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
    zeroNewFindingStatement: '0 new-finding: all ' + counts.mismatch.rules + ' mismatch rules / ' + counts.mismatch.vectors + ' mismatch vectors are documented divergence or runtime parity lag; no new semantic target is introduced in Goal v13 reference-perfect (target-vector mismatches such as magic.resist_outcome remain explained by the crosswalk as frozen adapter/runtime lag).',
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
    title: 'C4 Runtime Target Matrix', goal: decisions.goal || 'GIGA GOAL v13 — C4 Reference Perfection: zero reference limitations; ready for Goal v14 clean-core runtime',
    status: decisions.status, readyForRuntime: decisions.readyForRuntime === true, readyForGoalV14: decisions.readyForGoalV14 === true, ...zeroFields, publicSafe: true, date: decisions.date, baseCommit: decisions.baseCommit, branch: decisions.branch,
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
      'Formal audit counts derive from rule-registry refinement/classification fields and lean-assets.md audit counts; runtime-equivalence obligations are validated from decisions.runtimeEquivalenceObligations and are separate from the reference target.',
      'All 316 rule rows and A1-A11 are drift-guarded against the listed sources; run --write after intentional source/decision updates.'
    ],
    labelMappingNote: LABEL_MAPPING_NOTE,
    authorityOrder: s.registry.authorityOrder || [],
    targetClasses: decisions.targetClasses, authorityLabels: decisions.authorityLabels, statusValues: decisions.statusValues, evidenceConfidenceValues: decisions.evidenceConfidenceValues,
    counts: matrixCounts
  };
  const matrix = {
    schemaVersion: 1, schema: 'c4-runtime-target-matrix/v1', title: 'C4 Runtime Target Matrix',
    goal: metadata.goal, status: metadata.status, readyForRuntime: metadata.readyForRuntime, readyForGoalV14: metadata.readyForGoalV14, ...zeroFields, metadata,
    runtimeReadiness: decisions.runtimeReadiness || null,
    authorityLedger, policyBoundary, semanticItems, runtimeEquivalenceObligations, formalAudit, runtimeOnly, domains, rules: rows, signOff
  };
  return { matrix, counts: matrixCounts, rowByRule, semanticItems };
}

function validateMatrixShape(matrix, s, decisions, counts, errors) {
  if (!matrix || typeof matrix !== 'object' || Array.isArray(matrix)) { errors.push('matrix: root must be an object'); return; }
  if (matrix.schema !== 'c4-runtime-target-matrix/v1') errors.push('matrix: schema must be c4-runtime-target-matrix/v1');
  if (!matrix.metadata || typeof matrix.metadata !== 'object') errors.push('matrix: missing metadata');
  const md = matrix.metadata || {};
  if (matrix.status !== SCHEMA_STATUS) errors.push('matrix: status must be ' + SCHEMA_STATUS + '; got ' + JSON.stringify(matrix.status));
  if (md.status !== undefined && md.status !== SCHEMA_STATUS) errors.push('matrix.metadata.status must be ' + SCHEMA_STATUS + '; got ' + JSON.stringify(md.status));
  if (matrix.readyForRuntime !== true || md.readyForRuntime !== true) errors.push('matrix: readyForRuntime and metadata.readyForRuntime must be true');
  if (matrix.readyForGoalV14 !== true || md.readyForGoalV14 !== true) errors.push('matrix: readyForGoalV14 and metadata.readyForGoalV14 must be true');
  for (const stale of ['readyForGoalV13', 'readyForGoalV12']) {
    if (Object.prototype.hasOwnProperty.call(matrix, stale)) errors.push('matrix: ' + stale + ' is stale; use readyForGoalV14');
    if (Object.prototype.hasOwnProperty.call(md, stale)) errors.push('matrix.metadata.' + stale + ' is stale; use readyForGoalV14');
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
    if (GOAL_STALE_RE.test(row.runtimeExpectation || '')) errors.push(w + ': runtimeExpectation still targets Goal v12/Goal v13 (use Goal v14)');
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
      {
        const fields = [];
        collectTextFields(item, '', fields, ZERO_SCAN_ITEM_SKIP);
        for (const f of fields) {
          if (hasUnresolvedTextMarker(f.text)) errors.push(iw + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
          if (GOAL_STALE_RE.test(f.text)) errors.push(iw + '.' + f.path + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
        {
          const fields = [];
          collectTextFields(comp, '', fields, ZERO_SCAN_ITEM_SKIP);
          for (const f of fields) {
            if (hasUnresolvedTextMarker(f.text)) errors.push(cw + '.' + f.path + ' contains reference limitation/data-gap/open/TBD/legacy target wording');
            if (GOAL_STALE_RE.test(f.text)) errors.push(cw + '.' + f.path + ' still targets Goal v12/Goal v13 (use Goal v14)');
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
    for (const [k, exp] of [['bridgedRules', counts.bridgedRules], ['bridgedProven', counts.bridgedProven], ['bridgedPartial', counts.bridgedPartial], ['refinedRules', counts.refinedRules]]) if (fc[k] !== exp) errors.push('matrix.formalAudit.counts.' + k + ' drift: expected ' + exp + ', got ' + fc[k]);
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
    if (!/\bGoal v14\b/i.test(String(fa.note || '') + ' ' + String(fa.status || ''))) errors.push('matrix.formalAudit must state the Goal v14 runtime-equivalence separation');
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
      for (const stale of ['readyForGoalV13', 'readyForGoalV12']) if (Object.prototype.hasOwnProperty.call(rrm, stale)) errors.push('matrix.runtimeReadiness.' + stale + ' is stale; use readyForGoalV14');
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
  p('> Status: **' + matrix.status + '** · readyForRuntime: **' + (matrix.readyForRuntime === true ? 'true' : 'false') + '** · readyForGoalV14: **' + (matrix.readyForGoalV14 === true ? 'true' : 'false') + '** · semanticUnresolved: **' + matrix.semanticUnresolved + '** · referenceLimitations: **' + matrix.referenceLimitations + '** · dataGaps: **' + matrix.dataGaps + '** · openUnresolvedDivergences: **' + matrix.openUnresolvedDivergences + '** · referenceProofDebt: **' + matrix.referenceProofDebt + '** · explicitCeiling: **' + matrix.explicitCeiling + '** · C4OutOfScope: **' + matrix.C4OutOfScope + '** · mediumConfidenceOpen: **' + matrix.mediumConfidenceOpen + '** · modelSyncDebt: **' + matrix.modelSyncDebt + '** · date: ' + matrix.metadata.date + ' · base: ' + matrix.metadata.baseCommit + ' · branch: ' + matrix.metadata.branch);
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
  p('| Reference-perfect zero fields | semanticUnresolved ' + matrix.semanticUnresolved + ' · referenceLimitations ' + matrix.referenceLimitations + ' · dataGaps ' + matrix.dataGaps + ' · openUnresolvedDivergences ' + matrix.openUnresolvedDivergences + ' · referenceProofDebt ' + matrix.referenceProofDebt + ' · explicitCeiling ' + matrix.explicitCeiling + ' · C4OutOfScope ' + matrix.C4OutOfScope + ' · mediumConfidenceOpen ' + matrix.mediumConfidenceOpen + ' · modelSyncDebt ' + matrix.modelSyncDebt + ' |');
  p('| Formal audit / runtime-equivalence obligations | formal gates pass: bridged ' + matrix.formalAudit.counts.bridgedRules + ' (' + matrix.formalAudit.counts.bridgedProven + ' proven / ' + matrix.formalAudit.counts.bridgedPartial + ' partial), refined ' + matrix.formalAudit.counts.refinedRules + '; refinement none ' + c.refinementStatus.none + ' / proven ' + c.refinementStatus.proven + ' / partial ' + (c.refinementStatus.partial || 0) + ' / runtime-equivalence ' + (c.refinementStatus['runtime-equivalence'] || 0) + '; semantic blockers 0; Goal v14 runtime-equivalence obligations ' + matrix.runtimeEquivalenceObligations.length + ' |');
  p('| Runtime-only mismatch | ' + matrix.runtimeOnly.counts.mismatch.rules + ' rules / ' + matrix.runtimeOnly.counts.mismatch.vectors + ' vectors / ' + matrix.runtimeOnly.counts.mismatch.newFindingRules + ' new-finding |');
  p('| Conformance status | pass ' + c.conformanceStatus.pass + ' / fail ' + c.conformanceStatus.fail + ' / unsupported ' + c.conformanceStatus.unsupported + ' / not-executed ' + c.conformanceStatus['not-executed'] + ' |');
  p('| Adapter | handled ' + c.adapter.handled + ' / supported ' + c.adapter.supported + ' / pass ' + c.adapter.pass + ' / fail ' + c.adapter.fail + ' / unsupported ' + c.adapter.unsupported + ' |');
  p('| Crosswalk | ' + matrix.runtimeOnly.crosswalk.entryCount + ' entries / ' + matrix.runtimeOnly.crosswalk.explainedRuntimeLagCount + ' explained runtime-lag / ' + matrix.runtimeOnly.crosswalk.unsupportedCount + ' unsupported |');
  p('| Blocking / existing tests | ' + matrix.runtimeOnly.blocking.rules + ' PASS / ' + matrix.runtimeOnly.existingTests.tests + '/' + matrix.runtimeOnly.existingTests.pass + ' tests |');
  p('| Sign-off | lead-decided (userSignOffRequired=' + matrix.signOff.userSignOffRequired + '); required ' + matrix.signOff.counts.total + '; pending ' + matrix.signOff.counts.pending + '; signed-off ' + matrix.signOff.counts.signedOff + '; rejected ' + matrix.signOff.counts.rejected + ' |');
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
    p('- **Runtime expectation (Goal v14)**: ' + item.runtimeExpectation);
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
  p('## 7. Formal audit and Goal v14 runtime-equivalence obligations (separate from the reference target)');
  p('');
  p('- ' + matrix.formalAudit.status + '; referenceProofDebt: **0**; semantic blockers: 0.');
  p('- Counts: bridged ' + matrix.formalAudit.counts.bridgedRules + ' (' + matrix.formalAudit.counts.bridgedProven + ' proven / ' + matrix.formalAudit.counts.bridgedPartial + ' partial); refined ' + matrix.formalAudit.counts.refinedRules + '; C4Spec audits ' + matrix.formalAudit.counts.c4SpecAudits + '; C4Refinement audits ' + matrix.formalAudit.counts.c4RefinementAudits + ' across ' + matrix.formalAudit.counts.refinementModules + ' modules; rule theorem claims ' + matrix.formalAudit.counts.ruleTheoremClaims + '.');
  p('- Gates: zero warnings; standard axioms only; no sorry/admit; no fake bridge; partial-to-proven drift 0.');
  p('- Runtime-equivalence obligations (' + matrix.runtimeEquivalenceObligations.length + ') are Goal v14 clean-core runtime proof obligations; they are not reference limitations or reference proof debt.');
  p('');
  p('### Runtime-equivalence obligations (' + matrix.runtimeEquivalenceObligations.length + ')');
  p('');
  p('| Id | Group | Scope | Goal | Rules | Obligation | Closure | Handoff issues | Semantic items |');
  p('|---|---|---|---|---|---|---|---|---|');
  for (const ob of matrix.runtimeEquivalenceObligations) p('| ' + escMd(ob.id) + ' | ' + escMd(ob.group) + ' | ' + escMd(ob.scope) + ' | ' + escMd(ob.goal) + ' | ' + (ob.ruleIds || []).map(escMd).join(', ') + ' | ' + escMd(ob.obligation) + ' | ' + escMd(ob.closure) + ' | ' + (ob.handoffIssues || []).map(escMd).join(', ') + ' | ' + (ob.semanticItemIds || []).map(escMd).join(', ') + ' |');
  p('');
  p('## 8. Runtime-only lag and conformance handoff (Goal v14)');
  p('');
  p('- ' + matrix.runtimeOnly.zeroNewFindingStatement);
  p('- Mismatch: ' + matrix.runtimeOnly.counts.mismatch.rules + ' rules / ' + matrix.runtimeOnly.counts.mismatch.vectors + ' vectors / ' + matrix.runtimeOnly.counts.mismatch.newFindingRules + ' new-finding; conformance: pass ' + matrix.runtimeOnly.counts.conformanceStatus.pass + ' / fail ' + matrix.runtimeOnly.counts.conformanceStatus.fail + ' / unsupported ' + matrix.runtimeOnly.counts.conformanceStatus.unsupported + ' / not-executed ' + matrix.runtimeOnly.counts.conformanceStatus['not-executed'] + '.');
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
  p('- Data-handoff is eliminated: dataGaps=0; runtime loading/DB work remains runtime-handoff for Goal v14.');
  p('');
  p('## 10. Rule matrix (all 316 rules, 8 domains)');
  p('');
  for (const dom of matrix.domains) {
    p('### ' + dom.id + ' — ' + dom.name + ' (' + dom.ruleCount + ' rules)');
    p('');
    p('Target class: ' + Object.entries(dom.byTargetClass).map(([k, v]) => k + ' ' + v).join('; ') + ' · Status: ' + Object.entries(dom.byStatus).map(([k, v]) => k + ' ' + v).join('; '));
    p('');
    p('| Rule | Target class | Authority | Status | Conf | Formal status | Canonical target or default | Public divergence | Runtime expectation (Goal v14) | Issues |');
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
    if (/\bundefined\b/.test(expectedMd)) errors.push('runtime-target-matrix.md rendered text contains undefined/NaN');
    if (mdText !== null && mdText !== expectedMd) errors.push('runtime-target-matrix.md is stale/drifted from authoritative sources; run --write');
    scanForbiddenText(committedText, MATRIX_JSON, errors);
    if (mdText !== null) scanForbiddenText(mdText, MATRIX_MD, errors);
    let decisionsText = '';
    try { decisionsText = fs.readFileSync(path.join(root, DECISIONS_JSON), 'utf8'); } catch (e) { /* handled */ }
    scanForbiddenText(decisionsText, DECISIONS_JSON, errors);
  }
  if (!quiet && errors.length === 0) notes.push('matrix drift guard OK: 316 rules / 8 domains / A1-A11 / reference-perfect / all zero fields 0 / readyForGoalV14 / runtimeEquivalenceObligations / formalAudit / runtimeOnly / lead-decided sign-off');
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
  const matMut = (fn) => (dir) => mutateJson(dir, MATRIX_JSON, fn);
  const obligationEntry = (over = {}) => Object.assign({
    id: 'RTO-SELFTEST', title: 'Selftest runtime-equivalence obligation', group: 'runtime-kernel-equivalence',
    scope: 'runtime-equivalence', goal: 'Goal v14 clean-core runtime', ruleIds: ['death.exp_loss_brackets'],
    obligation: 'Prove the Goal v14 clean-core runtime kernel refines the reference model.',
    closure: 'Goal v14 Aeneas/Lean runtime refinement proof over clean-core kernels/state.',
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
  runGeneratedCase('positive: extra Goal v14 runtime-equivalence obligation accepted (write+check)', (d) => {
    d.runtimeEquivalenceObligations = [...d.runtimeEquivalenceObligations, obligationEntry({ id: 'RTO-SELFTEST' })];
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
  runCase('negative: obligation goal not Goal v14', decMut((d) => { d.runtimeEquivalenceObligations[0].goal = 'Goal v13 clean-core runtime'; }));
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
  console.log('SELFTEST PASSED: ' + cases.length + ' cases (positive clean/runtime-handoff/obligation/negated-wording fixtures + negative missing/extra/invalid/legacy-label/non-zero zero fields/medium confidence/limitation-data-gap-open wording/data-handoff/obligations/referenceProofDebt/readyForGoalV13-stale/Goal-v13-handoff/sign-off/open-TBD/missing-A/missing-sign-off/forbidden-token/source-drift/crosswalk-blocking-tests gates)');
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
    console.log('OK: runtime target matrix written: 316 rules / 8 domains / A1-A11 / reference-perfect / all zero fields 0 / readyForRuntime / readyForGoalV14 / runtimeEquivalenceObligations / formalAudit / runtimeOnly / lead-decided sign-off');
    return;
  }
  if (args.includes('--check') || args.length === 0) {
    const res = runCheck(root);
    for (const n of res.notes) console.log('info: ' + n);
    if (!res.ok) { printErrors('FAIL: runtime target matrix drift guard', res.errors); process.exit(1); }
    console.log('OK: runtime target matrix fresh and drift-guarded (316 rules, 8 domains, A1-A11, reference-perfect, all zero fields 0, formalAudit, runtimeEquivalenceObligations, runtimeOnly, readyForRuntime, readyForGoalV14, lead-decided sign-off; forbidden-token scan clean)');
    return;
  }
  console.error('unknown arguments: ' + args.join(' '));
  process.exit(2);
}
main();
