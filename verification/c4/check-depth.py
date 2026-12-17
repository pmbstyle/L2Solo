#!/usr/bin/env python3
"""Independent validation of the C4 Lean formalization depth taxonomy and matrix."""

import argparse
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REGISTRY_PATH = HERE / 'rule-registry.json'
DEPTH_DIR = HERE / 'depth'
MATRIX_PATH = HERE / 'lean-depth-matrix.json'
MATRIX_MD_PATH = HERE / 'lean-depth-matrix.md'

SHARDS = ['D1', 'D2', 'D3a', 'D3b', 'D4', 'D5', 'D6', 'D7', 'D8']
SHARD_DOMAIN = {'D1': 'D1', 'D2': 'D2', 'D3a': 'D3', 'D3b': 'D3', 'D4': 'D4', 'D5': 'D5', 'D6': 'D6', 'D7': 'D7', 'D8': 'D8'}
LEVELS = ['A', 'B', 'C', 'D', 'E']
PRIORITIES = ['P1', 'P2', 'P3']
FORMALIZABILITY = ['exact', 'f64-rational-rounding', 'rng-roll', 'data-schema', 'state-pipeline', 'external-out-of-scope']
ENTRY_KEYS = {'formalizability', 'targetLevel', 'currentLevel', 'priority', 'owner', 'justification', 'limit', 'approvalRef'}
ISSUE_RE = re.compile(r'^https://github\.com/TON14/L2Solo/issues/[0-9]+$')
DEC_RE = re.compile(r'^DEC-[0-9]+$')
PLACEHOLDERS = {'', 'unassigned', 'tbd', 'unknown', 'none', 'n/a', 'na', 'todo', '?'}
PROVEN_LIKE = {'proven', 'proven-component', 'modeled-invariant'}
TARGET_BY_FORMALIZABILITY = {
    'exact': ['A', 'B'],
    'f64-rational-rounding': ['C'],
    'rng-roll': ['C'],
    'data-schema': ['D'],
    'state-pipeline': ['A', 'B'],
    'external-out-of-scope': ['E', 'B'],
}
LIMIT_REQUIRED_LEVELS = {'B', 'C', 'D'}
EXPECTED_ROW_KEYS = {'ruleId', 'domain', 'shard', 'title', 'currentLeanStatus', 'currentClassification', 'currentRefinementStatus', 'currentGapStatus', 'issue', 'formalizability', 'currentLevel', 'targetLevel', 'priority', 'owner', 'justification', 'leanSpecModule', 'leanTheoremCount', 'refinementModule', 'refinementTheoremCount', 'limit', 'approvalRef'}


def is_text(value):
    return isinstance(value, str) and value.strip() != ''


def is_placeholder(value):
    if not isinstance(value, str):
        return True
    s = value.strip().lower()
    return s in PLACEHOLDERS or s.startswith('tbd') or s.startswith('unassigned')


def derive_current_level(rule, entry, where, errors):
    st = rule.get('leanStatus')
    if st == 'not-modeled':
        derived = None
    elif st == 'not-applicable':
        derived = 'E'
    elif st == 'math-model':
        derived = 'C'
    elif st == 'data-invariant':
        derived = 'D'
    elif st in PROVEN_LIKE:
        derived = 'B'
    else:
        derived = None
    if 'currentLevel' not in entry:
        return derived
    lvl = entry.get('currentLevel')
    if lvl == 'A':
        if st != 'proven':
            errors.append(f'{where}: currentLevel A requires leanStatus proven (got {st!r})')
        return 'A'
    if lvl == 'B':
        if st not in PROVEN_LIKE:
            errors.append(f'{where}: currentLevel B requires leanStatus proven/proven-component/modeled-invariant (got {st!r})')
        return 'B'
    if lvl == 'C':
        if st != 'math-model':
            errors.append(f'{where}: currentLevel C requires leanStatus math-model (got {st!r})')
        return 'C'
    if lvl == 'D':
        if st != 'data-invariant':
            errors.append(f'{where}: currentLevel D requires leanStatus data-invariant (got {st!r})')
        return 'D'
    if lvl == 'E':
        if st != 'not-applicable':
            errors.append(f'{where}: currentLevel E requires leanStatus not-applicable (got {st!r})')
        return 'E'
    if lvl is None:
        if st != 'not-modeled':
            errors.append(f'{where}: currentLevel null requires leanStatus not-modeled (got {st!r})')
        return None
    errors.append(f'{where}: currentLevel {lvl!r} not in A-E/null')
    return derived


def main():
    parser = argparse.ArgumentParser(description='Validate C4 Lean depth taxonomy, fragment closure and matrix consistency.')
    parser.add_argument('--check', action='store_true', help='validate closure and consistency (default)')
    parser.add_argument('--strict', action='store_true', help='also require zero not-modeled rules and currentLevel == targetLevel for every rule')
    args = parser.parse_args()
    errors = []
    warnings = []

    try:
        registry = json.loads(REGISTRY_PATH.read_text(encoding='utf-8'))
    except Exception as exc:
        print(f'FAIL: cannot read rule-registry.json: {exc}', file=sys.stderr)
        return 1
    rules = registry.get('rules') if isinstance(registry, dict) else None
    if not isinstance(rules, list) or not rules:
        print('FAIL: rule-registry.json has no rules', file=sys.stderr)
        return 1
    by_id = {}
    for rule in rules:
        if isinstance(rule, dict) and is_text(rule.get('id')):
            by_id[rule['id']] = rule
    if len(by_id) != len(rules):
        errors.append(f'rule-registry.json: duplicate or missing rule ids ({len(by_id)}/{len(rules)})')

    annotations = {}
    for shard in SHARDS:
        path = DEPTH_DIR / f'{shard}.json'
        if not path.is_file():
            errors.append(f'depth/{shard}.json: missing shard fragment')
            continue
        try:
            frag = json.loads(path.read_text(encoding='utf-8'))
        except Exception as exc:
            errors.append(f'depth/{shard}.json: cannot parse JSON: {exc}')
            continue
        where = f'depth/{shard}.json'
        if not isinstance(frag, dict):
            errors.append(f'{where}: root must be an object')
            continue
        if frag.get('schemaVersion') != 1:
            errors.append(f'{where}: schemaVersion must be 1')
        if frag.get('shard') != shard:
            errors.append(f'{where}: shard field must be {shard!r}')
        if not is_text(frag.get('notes')):
            errors.append(f'{where}: notes must be a non-empty string')
        entries = frag.get('rules')
        if not isinstance(entries, dict):
            errors.append(f'{where}: rules must be an object')
            continue
        for rule_id, entry in entries.items():
            ewhere = f'{where} rule {rule_id}'
            if rule_id in annotations:
                errors.append(f'{ewhere}: duplicate rule id across shard fragments')
                continue
            rule = by_id.get(rule_id)
            if rule is None:
                errors.append(f'{ewhere}: unknown rule id (not in rule-registry.json)')
                continue
            if rule.get('domain') != SHARD_DOMAIN[shard]:
                errors.append(f'{ewhere}: rule domain {rule.get("domain")!r} does not match shard {shard} (expected {SHARD_DOMAIN[shard]!r})')
            if not isinstance(entry, dict):
                errors.append(f'{ewhere}: entry must be an object')
                continue
            for key in entry:
                if key not in ENTRY_KEYS:
                    errors.append(f'{ewhere}: unknown field {key!r}')
            if entry.get('formalizability') not in FORMALIZABILITY:
                errors.append(f'{ewhere}: invalid formalizability {entry.get("formalizability")!r}')
            if entry.get('targetLevel') not in LEVELS:
                errors.append(f'{ewhere}: invalid targetLevel {entry.get("targetLevel")!r}')
            if entry.get('formalizability') in TARGET_BY_FORMALIZABILITY and entry.get('targetLevel') in LEVELS and entry.get('targetLevel') not in TARGET_BY_FORMALIZABILITY[entry.get('formalizability')]:
                errors.append(f'{ewhere}: formalizability {entry.get("formalizability")!r} cannot target level {entry.get("targetLevel")!r} (allowed: {"/".join(TARGET_BY_FORMALIZABILITY[entry.get("formalizability")])})')
            if entry.get('targetLevel') in LIMIT_REQUIRED_LEVELS and is_placeholder(entry.get('limit')):
                errors.append(f'{ewhere}: targetLevel {entry.get("targetLevel")} requires a non-empty limit recording the component/data/vector boundary')
            elif 'limit' in entry and is_placeholder(entry.get('limit')):
                errors.append(f'{ewhere}: limit must be a concrete non-placeholder string')
            if entry.get('priority') not in PRIORITIES:
                errors.append(f'{ewhere}: invalid priority {entry.get("priority")!r}')
            if is_placeholder(entry.get('owner')):
                errors.append(f'{ewhere}: owner must be concrete')
            if is_placeholder(entry.get('justification')):
                errors.append(f'{ewhere}: justification must be a concrete non-placeholder string')
            if 'limit' in entry and not is_text(entry.get('limit')):
                errors.append(f'{ewhere}: limit must be non-empty when present')
            approval = entry.get('approvalRef')
            if approval is not None and not (is_text(approval) and (ISSUE_RE.match(approval) or DEC_RE.match(approval))):
                errors.append(f'{ewhere}: approvalRef must be an issue URL or DEC id, got {approval!r}')
            if entry.get('targetLevel') == 'E' and not is_text(approval):
                errors.append(f'{ewhere}: targetLevel E requires approvalRef')
            annotations[rule_id] = (shard, entry)

    for rule_id in by_id:
        if rule_id not in annotations:
            errors.append(f'depth/*: registry rule {rule_id} is not annotated in any shard fragment')

    # ---- derive expected matrix rows ----
    expected_rows = []
    missing_evidence = 0
    for rule in rules:
        rule_id = rule['id']
        if rule_id not in annotations:
            continue
        shard, entry = annotations[rule_id]
        where = f'depth/{shard}.json rule {rule_id}'
        lean_spec = rule.get('leanSpec') if isinstance(rule.get('leanSpec'), dict) else {}
        lean_theorems = lean_spec.get('theorems') if isinstance(lean_spec.get('theorems'), list) else []
        ref_theorems = rule.get('refinementTheorems') if isinstance(rule.get('refinementTheorems'), list) else []
        current_level = derive_current_level(rule, entry, where, errors)
        st = rule.get('leanStatus')
        level_ok = True
        if current_level in ('A', 'B'):
            if st not in PROVEN_LIKE or not lean_theorems:
                level_ok = False
        elif current_level == 'C':
            if st != 'math-model' or not lean_theorems or not rule.get('oracleVectors'):
                level_ok = False
        elif current_level == 'D':
            if st != 'data-invariant' or not lean_theorems or not rule.get('dataEvidence'):
                level_ok = False
        elif current_level == 'E':
            if st != 'not-applicable':
                level_ok = False
        elif current_level is None:
            if st != 'not-modeled':
                level_ok = False
        if not level_ok:
            missing_evidence += 1
            errors.append(f'{where}: currentLevel {current_level!r} lacks required evidence (leanStatus={st!r}, theorems={len(lean_theorems)}, vectors={len(rule.get("oracleVectors") or [])}, dataEvidence={len(rule.get("dataEvidence") or [])})')
        row = {
            'ruleId': rule_id,
            'domain': rule.get('domain'),
            'shard': shard,
            'title': rule.get('title'),
            'currentLeanStatus': st,
            'currentClassification': rule.get('classification'),
            'currentRefinementStatus': rule.get('refinementStatus'),
            'currentGapStatus': rule.get('gapStatus'),
            'issue': rule.get('issue'),
            'formalizability': entry.get('formalizability'),
            'currentLevel': current_level,
            'targetLevel': entry.get('targetLevel'),
            'priority': entry.get('priority'),
            'owner': entry.get('owner'),
            'justification': entry.get('justification'),
            'leanSpecModule': rule.get('leanSpecModule'),
            'leanTheoremCount': len(lean_theorems),
            'refinementModule': rule.get('refinementModule'),
            'refinementTheoremCount': len(ref_theorems),
        }
        if 'limit' in entry:
            row['limit'] = entry['limit']
        if 'approvalRef' in entry:
            row['approvalRef'] = entry['approvalRef']
        expected_rows.append(row)

    expected_by_id = {row['ruleId']: row for row in expected_rows}

    # ---- validate committed matrix JSON ----
    matrix = None
    if not MATRIX_PATH.is_file():
        errors.append('lean-depth-matrix.json: missing; run node verification/c4/gen-depth-matrix.mjs --write')
    else:
        try:
            matrix = json.loads(MATRIX_PATH.read_text(encoding='utf-8'))
        except Exception as exc:
            errors.append(f'lean-depth-matrix.json: cannot parse JSON: {exc}')
    if isinstance(matrix, dict):
        if matrix.get('schemaVersion') != 1:
            errors.append('lean-depth-matrix.json: schemaVersion must be 1')
        if matrix.get('targetMapping') != TARGET_BY_FORMALIZABILITY:
            errors.append('lean-depth-matrix.json: targetMapping differs from the enforced formalizability -> target-level mapping')
        taxonomy = matrix.get('taxonomy')
        if not isinstance(taxonomy, dict) or sorted(taxonomy.keys()) != sorted(LEVELS):
            errors.append('lean-depth-matrix.json: taxonomy must define levels A-E')
        elif any(not isinstance(taxonomy.get(lvl), dict) or not is_text(taxonomy.get(lvl, {}).get('name')) or not is_text(taxonomy.get(lvl, {}).get('summary')) for lvl in LEVELS):
            errors.append('lean-depth-matrix.json: every taxonomy level needs name and summary')
        form_defs = matrix.get('formalizability')
        if not isinstance(form_defs, dict) or sorted(form_defs.keys()) != sorted(FORMALIZABILITY):
            errors.append('lean-depth-matrix.json: formalizability must define all six categories')
        baseline = matrix.get('baseline')
        if not isinstance(baseline, dict) or not is_text(baseline.get('worktreeCommit')) or not is_text(baseline.get('preCutoverJsCommit')):
            errors.append('lean-depth-matrix.json: baseline.worktreeCommit and baseline.preCutoverJsCommit must be non-empty')
        if not is_text(matrix.get('title')) or not is_text(matrix.get('generated')):
            errors.append('lean-depth-matrix.json: title and generated must be non-empty strings')
        matrix_rules = matrix.get('rules')
        if not isinstance(matrix_rules, list):
            errors.append('lean-depth-matrix.json: rules must be a list')
            matrix_rules = []
        seen = set()
        for row in matrix_rules:
            if not isinstance(row, dict):
                errors.append('lean-depth-matrix.json: each rule row must be an object')
                continue
            rid = row.get('ruleId')
            if rid in seen:
                errors.append(f'lean-depth-matrix.json: duplicate ruleId {rid!r}')
            extra_keys = set(row.keys()) - EXPECTED_ROW_KEYS
            if extra_keys:
                errors.append(f'lean-depth-matrix.json rule {rid}: unexpected row keys {sorted(extra_keys)}')
            seen.add(rid)
            exp = expected_by_id.get(rid)
            if exp is None:
                errors.append(f'lean-depth-matrix.json: unexpected ruleId {rid!r}')
                continue
            for key, val in exp.items():
                if row.get(key) != val:
                    errors.append(f'lean-depth-matrix.json rule {rid}: field {key} is {row.get(key)!r}, expected {val!r} (update fragments/registry and run gen-depth-matrix.mjs --write)')
        for rid in expected_by_id:
            if rid not in seen:
                errors.append(f'lean-depth-matrix.json: missing ruleId {rid!r}')
        # summary recomputation
        counts = {'none': 0, 'A': 0, 'B': 0, 'C': 0, 'D': 0, 'E': 0}
        tcounts = {lvl: 0 for lvl in LEVELS}
        by_domain = {}
        by_form = {}
        by_prio = {}
        for row in expected_rows:
            cl = row['currentLevel'] if row['currentLevel'] is not None else 'none'
            counts[cl] += 1
            tcounts[row['targetLevel']] += 1
            d = by_domain.setdefault(row['domain'], {'rules': 0, 'current': {'none': 0, 'A': 0, 'B': 0, 'C': 0, 'D': 0, 'E': 0}, 'target': {lvl: 0 for lvl in LEVELS}})
            d['rules'] += 1
            d['current'][cl] += 1
            d['target'][row['targetLevel']] += 1
            by_form[row['formalizability']] = by_form.get(row['formalizability'], 0) + 1
            by_prio[row['priority']] = by_prio.get(row['priority'], 0) + 1
        summary = matrix.get('summary') if isinstance(matrix.get('summary'), dict) else {}
        if summary.get('byCurrentLevel') != counts:
            errors.append(f'lean-depth-matrix.json summary.byCurrentLevel mismatch: {summary.get("byCurrentLevel")!r} vs {counts!r}')
        if summary.get('byTargetLevel') != tcounts:
            errors.append(f'lean-depth-matrix.json summary.byTargetLevel mismatch: {summary.get("byTargetLevel")!r} vs {tcounts!r}')
        if summary.get('byDomain') != by_domain:
            errors.append('lean-depth-matrix.json summary.byDomain mismatch')
        if summary.get('byFormalizability') != by_form:
            errors.append('lean-depth-matrix.json summary.byFormalizability mismatch')
        if summary.get('byPriority') != by_prio:
            errors.append('lean-depth-matrix.json summary.byPriority mismatch')
        not_modeled = [r for r in expected_rows if r['currentLevel'] is None]
        below = [r for r in expected_rows if r['currentLevel'] != r['targetLevel']]
        completion = matrix.get('completion') if isinstance(matrix.get('completion'), dict) else {}
        expected_completion = {'totalRules': len(expected_rows), 'rulesNotModeled': len(not_modeled), 'rulesBelowTarget': len(below), 'rulesWithMissingEvidence': missing_evidence, 'fullClosure': len(not_modeled) == 0 and len(below) == 0 and missing_evidence == 0}
        for key, val in expected_completion.items():
            if completion.get(key) != val:
                errors.append(f'lean-depth-matrix.json completion.{key} is {completion.get(key)!r}, expected {val!r}')
    else:
        not_modeled = [r for r in expected_rows if r['currentLevel'] is None]
        below = [r for r in expected_rows if r['currentLevel'] != r['targetLevel']]
        counts = {'none': 0, 'A': 0, 'B': 0, 'C': 0, 'D': 0, 'E': 0}
        tcounts = {lvl: 0 for lvl in LEVELS}
        for row in expected_rows:
            counts[row['currentLevel'] if row['currentLevel'] is not None else 'none'] += 1
            tcounts[row['targetLevel']] += 1
        by_domain = {}

    # ---- markdown sanity (full drift is checked by gen-depth-matrix.mjs --check) ----
    if not MATRIX_MD_PATH.is_file():
        errors.append('lean-depth-matrix.md: missing; run node verification/c4/gen-depth-matrix.mjs --write')
    else:
        md_text = MATRIX_MD_PATH.read_text(encoding='utf-8')
        missing_md = [rid for rid in expected_by_id if f'`{rid}`' not in md_text]
        if missing_md:
            errors.append(f'lean-depth-matrix.md: missing rule ids: {missing_md[:8]}' + (' ...' if len(missing_md) > 8 else ''))

    # ---- strict completion gate ----
    if args.strict:
        if not_modeled:
            errors.append(f'strict: {len(not_modeled)} rule(s) are still not-modeled: {[r["ruleId"] for r in not_modeled[:12]]}' + (' ...' if len(not_modeled) > 12 else ''))
        if below:
            errors.append(f'strict: {len(below)} rule(s) are below target level: {[(r["ruleId"], r["currentLevel"], r["targetLevel"]) for r in below[:12]]}' + (' ...' if len(below) > 12 else ''))
        if missing_evidence:
            errors.append(f'strict: {missing_evidence} rule(s) lack evidence for their current level')
    if errors:
        print(f'FAIL: {len(errors)} depth validation error(s):', file=sys.stderr)
        for e in errors[:80]:
            print(f'  - {e}', file=sys.stderr)
        if len(errors) > 80:
            print(f'  ... and {len(errors) - 80} more', file=sys.stderr)
        return 1
    by_form_nm = {}
    for r in not_modeled:
        by_form_nm[r['formalizability']] = by_form_nm.get(r['formalizability'], 0) + 1
    print(f'OK: depth closure {len(expected_rows)}/{len(by_id)} rules; current A {counts["A"]} / B {counts["B"]} / C {counts["C"]} / D {counts["D"]} / E {counts["E"]} / none {counts["none"]}; targets A {tcounts["A"]} / B {tcounts["B"]} / C {tcounts["C"]} / D {tcounts["D"]} / E {tcounts["E"]}; below target {len(below)}; missing evidence {missing_evidence}')
    nm_bits = ', '.join(f'{k} {by_form_nm[k]}' for k in FORMALIZABILITY if by_form_nm.get(k))
    print(f'Not-modeled breakdown by formalizability: {nm_bits}')
    print(f'Rule id -> level coverage: {len(expected_rows)} rules mapped; shards {len(SHARDS)}/9; evidence-for-level errors 0; strict={args.strict}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
