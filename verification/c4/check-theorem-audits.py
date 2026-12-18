#!/usr/bin/env python3
"""Static cross-crate theorem-audit closure check + declared-theorem listing."""

import argparse
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REGISTRY_PATH = HERE / 'rule-registry.json'

NAMESPACE_RE = re.compile(r'^namespace\s+([A-Za-z_][A-Za-z0-9_.\']*)')
END_RE = re.compile(r'^end\b(?:\s+([A-Za-z_][A-Za-z0-9_.\']*))?')
OPEN_RE = re.compile(r'^open\s+(.+)$')
AXIOM_RE = re.compile(r'^#print axioms\s+([A-Za-z0-9_.\'!?]+)\s*$')
DECL_RE = re.compile(r'^((?:@\[[^\]]*\]\s*)*)((?:(?:private|protected|noncomputable|unsafe|partial|scoped)\s+)*)(theorem|lemma)\s+([A-Za-z_][A-Za-z0-9_.\'!?]*)')

def dir_files(crate, module):
    return [f'{crate}/{module}/*.lean']

PROJECTS = [
    {'name': 'C4Spec', 'prefix': 'C4Spec.', 'crate': 'formal/c4-spec', 'module': 'C4Spec', 'axioms': 'formal/c4-spec/C4Spec/CheckAxioms.lean'},
    {'name': 'C4Refinement', 'prefix': 'C4Refinement.', 'crate': 'formal/c4-refinement', 'module': 'C4Refinement', 'axioms': 'formal/c4-refinement/C4Refinement/CheckAxioms.lean'},
    {'name': 'C4Lean', 'prefix': 'C4Lean.', 'crate': 'formal/aeneas/c4-rules', 'module': 'C4Lean', 'axioms': 'formal/aeneas/c4-rules/C4Lean/CheckAxioms.lean'},
    {'name': 'ProgressionLean', 'prefix': 'ProgressionLean.', 'crate': 'formal/aeneas/progression', 'module': 'ProgressionLean', 'axioms': 'formal/aeneas/progression/ProgressionLean/CheckAxioms.lean'},
    {'name': 'EconomyLean', 'prefix': 'EconomyLean.', 'crate': 'formal/aeneas/economy', 'module': 'EconomyLean', 'axioms': 'formal/aeneas/economy/EconomyLean/CheckAxioms.lean'},
    {'name': 'CombatLean', 'prefix': 'CombatLean.', 'crate': 'formal/aeneas/combat', 'module': 'CombatLean', 'axioms': 'formal/aeneas/combat/CombatLean/CheckAxioms.lean'},
    {'name': 'StatLean', 'prefix': 'StatLean.', 'crate': 'formal/aeneas/stat', 'module': 'StatLean', 'axioms': 'formal/aeneas/stat/StatLean/CheckAxioms.lean'},
    {'name': 'GeodataLean', 'prefix': 'GeodataLean.', 'crate': 'formal/aeneas/geodata', 'module': 'GeodataLean', 'axioms': 'formal/aeneas/geodata/GeodataLean/CheckAxioms.lean'},
    {'name': 'PlannerLean', 'prefix': 'PlannerLean.', 'crate': 'formal/aeneas/planner', 'module': 'PlannerLean', 'axioms': 'formal/aeneas/planner/PlannerLean/CheckAxioms.lean'},
    {'name': 'WishLean', 'prefix': 'WishLean.', 'crate': 'formal/aeneas/wish', 'module': 'WishLean', 'axioms': 'formal/aeneas/wish/WishLean/CheckAxioms.lean'},
]
PROJECT_BY_NAME = {p['name']: p for p in PROJECTS}

def strip_lean(text):
    out = []
    i = 0
    n = len(text)
    block = 0
    in_str = False
    while i < n:
        if in_str:
            if text[i] == '\\':
                i += 2
                continue
            if text[i] == '"':
                in_str = False
            i += 1
            continue
        if text.startswith('/-', i):
            block += 1
            i += 2
            continue
        if block > 0:
            if text.startswith('-/', i):
                block -= 1
                i += 2
                continue
            i += 1
            continue
        if text[i] == '"':
            in_str = True
            out.append(' ')
            i += 1
            continue
        if text.startswith('--', i):
            nl = text.find('\n', i)
            i = n if nl == -1 else nl
            continue
        out.append(text[i])
        i += 1
    return ''.join(out)

def push_frame(stack, kind, name):
    stack.append((kind, name))

def pop_frame(stack, end_name):
    if end_name:
        for idx in range(len(stack) - 1, -1, -1):
            nm = stack[idx][1]
            if nm == end_name or nm.endswith('.' + end_name):
                del stack[idx:]
                return
        if stack:
            stack.pop()
    elif stack:
        stack.pop()

def ns_parts(stack):
    parts = []
    for kind, name in stack:
        if kind == 'ns' and name:
            parts.extend(p for p in name.split('.') if p)
    return parts

def parse_declarations(project, errors):
    decls = []
    sources = []
    for pattern in [f"{project['crate']}/{project['module']}/**/*.lean"]:
        sources.extend(sorted(ROOT.glob(pattern)))
    seen_files = set()
    for path in sources:
        rel = path.relative_to(ROOT).as_posix()
        if rel == project['axioms'] or rel in seen_files:
            continue
        seen_files.add(rel)
        text = strip_lean(path.read_text(encoding='utf-8'))
        stack = []
        for raw in text.split('\n'):
            line = raw.strip()
            if not line:
                continue
            m = NAMESPACE_RE.match(line)
            if m:
                push_frame(stack, 'ns', m.group(1))
                continue
            if line.startswith('section'):
                sm = re.match(r'^section(?:\s+([A-Za-z_][A-Za-z0-9_.\']*))?', line)
                push_frame(stack, 'sec', sm.group(1) if sm and sm.group(1) else '')
                continue
            if line == 'mutual' or line.startswith('mutual '):
                push_frame(stack, 'mut', '')
                continue
            m = END_RE.match(line)
            if m and (line == 'end' or line.startswith('end ')):
                pop_frame(stack, m.group(1))
                continue
            m = DECL_RE.match(line)
            if m:
                mods = m.group(2).split()
                name_parts = ns_parts(stack) + [p for p in m.group(4).split('.') if p]
                decls.append({
                    'full': '.'.join(name_parts),
                    'kind': m.group(3),
                    'file': rel,
                    'private': 'private' in mods,
                })
    return decls

def parse_axioms(project):
    """Return raw entries (dotted full name, or (name, opens, ns_parts))."""
    axioms_path = ROOT / project['axioms']
    text = strip_lean(axioms_path.read_text(encoding='utf-8'))
    raw = []
    stack = []
    opened = []
    for line in text.split('\n'):
        line = line.strip()
        if not line:
            continue
        m = NAMESPACE_RE.match(line)
        if m:
            push_frame(stack, 'ns', m.group(1))
            continue
        if line.startswith('section'):
            sm = re.match(r'^section(?:\s+([A-Za-z_][A-Za-z0-9_.\']*))?', line)
            push_frame(stack, 'sec', sm.group(1) if sm and sm.group(1) else '')
            continue
        m = END_RE.match(line)
        if m and (line == 'end' or line.startswith('end ')):
            pop_frame(stack, m.group(1))
            continue
        m = OPEN_RE.match(line)
        if m:
            opened.extend(part for part in m.group(1).split() if part != 'in')
            continue
        m = AXIOM_RE.match(line)
        if m:
            name = m.group(1)
            if '.' in name:
                raw.append(name)
            else:
                raw.append((name, list(opened), ns_parts(stack)))
    return raw

def resolve_audited(raw, declared_names):
    resolved = []
    unresolved = []
    for entry in raw:
        if isinstance(entry, str):
            resolved.append(entry)
            continue
        name, opened, ns = entry
        candidates = [o + '.' + name for o in opened] + ['.'.join(ns + [name])]
        match = next((c for c in candidates if c in declared_names), None)
        if match is not None:
            resolved.append(match)
        elif candidates:
            resolved.append(candidates[0])
            unresolved.append((entry, candidates))
        else:
            resolved.append(name)
            unresolved.append((entry, candidates))
    return resolved, unresolved

def list_declared(key):
    mapping = {'c4-spec': 'C4Spec', 'c4-refinement': 'C4Refinement'}
    project_name = mapping.get(key)
    if project_name is None:
        print(f'error: unknown project key {key!r} (expected c4-spec or c4-refinement)', file=sys.stderr)
        return 1
    project = PROJECT_BY_NAME[project_name]
    errors = []
    decls = parse_declarations(project, errors)
    priv = [d for d in decls if d['private']]
    if priv:
        for d in priv:
            print(f"error: private {d['kind']} {d['full']} ({d['file']}) cannot be axiom-audited; make it public and list it in {project['axioms']}", file=sys.stderr)
        return 1
    for d in decls:
        print(d['full'])
    return 0

def main():
    parser = argparse.ArgumentParser(description='Verify declared/claimed theorems are axiom-audited; list declared theorems for check-proofs.sh.')
    parser.add_argument('--check', action='store_true', help='validate without writing (default)')
    parser.add_argument('--list-declared', metavar='KEY', help="print fully-qualified theorem/lemma declarations for 'c4-spec' or 'c4-refinement'")
    args = parser.parse_args()
    if args.list_declared:
        return list_declared(args.list_declared)
    errors = []
    try:
        registry = json.loads(REGISTRY_PATH.read_text(encoding='utf-8'))
    except Exception as exc:
        print(f'FAIL: cannot read rule-registry.json: {exc}', file=sys.stderr)
        return 1
    rules = registry.get('rules') if isinstance(registry, dict) else None
    if not isinstance(rules, list) or not rules:
        print('FAIL: rule-registry.json has no rules', file=sys.stderr)
        return 1
    audited = {}
    declared = {}
    for proj in PROJECTS:
        axioms_path = ROOT / proj['axioms']
        if not axioms_path.is_file():
            errors.append(f"{proj['name']}: missing {proj['axioms']}")
            audited[proj['name']] = set()
            declared[proj['name']] = []
            continue
        decls = parse_declarations(proj, errors)
        declared[proj['name']] = decls
        declared_names = {d['full'] for d in decls}
        raw = parse_axioms(proj)
        names, unresolved = resolve_audited(raw, declared_names)
        audited[proj['name']] = set(names)
        unresolved_first = set()
        for entry, candidates in unresolved:
            errors.append(f"{proj['name']}: {proj['axioms']} has an unresolvable short #print axioms entry {entry[0]!r} (tried {', '.join(candidates) or 'no namespace'})")
            if candidates:
                unresolved_first.add(candidates[0])
        for d in decls:
            if d['private']:
                errors.append(f"{proj['name']}: private {d['kind']} {d['full']} ({d['file']}) cannot be axiom-audited; make it public and list it in {proj['axioms']}")
            elif d['full'] not in audited[proj['name']]:
                errors.append(f"{proj['name']}: declared {d['kind']} {d['full']} ({d['file']}) is not listed in {proj['axioms']}")
        for name in audited[proj['name']]:
            if name not in declared_names and name not in unresolved_first:
                errors.append(f"{proj['name']}: {proj['axioms']} audits undeclared theorem {name}")

    def project_for(name):
        best = None
        for proj in PROJECTS:
            if name.startswith(proj['prefix']) and (best is None or len(proj['prefix']) > len(best['prefix'])):
                best = proj
        return best

    def project_for_module(module_rel):
        if not isinstance(module_rel, str):
            return None
        for proj in PROJECTS:
            if module_rel.startswith(f"{proj['crate']}/"):
                return proj
        return None

    claims = 0
    by_project = {}
    for rule in rules:
        if not isinstance(rule, dict):
            continue
        rule_id = rule.get('id', '<missing>')
        lean_spec = rule.get('leanSpec') if isinstance(rule.get('leanSpec'), dict) else {}
        lean_claims = lean_spec.get('theorems') or []
        module_proj = project_for_module(rule.get('leanSpecModule'))
        if lean_claims and module_proj is None:
            errors.append(f'rule {rule_id}: non-empty leanSpec.theorems requires leanSpecModule under a known Lean project crate (got {rule.get("leanSpecModule")!r})')
        for name in lean_claims:
            if not isinstance(name, str):
                errors.append(f'rule {rule_id}: non-string theorem claim in leanSpec.theorems')
                continue
            claims += 1
            proj = project_for(name)
            if proj is None:
                errors.append(f'rule {rule_id}: claimed theorem {name} has no known Lean project namespace')
                continue
            by_project[proj['name']] = by_project.get(proj['name'], 0) + 1
            if name not in audited[proj['name']]:
                errors.append(f'rule {rule_id}: claimed theorem {name} is not in {proj["axioms"]} (unaudited axiom dependency)')
            if module_proj is not None and module_proj['name'] != proj['name']:
                errors.append(f'rule {rule_id}: claimed theorem {name} belongs to {proj["name"]} but leanSpecModule is in {module_proj["name"]}')
        ref_module_proj = project_for_module(rule.get('refinementModule'))
        ref_claims = rule.get('refinementTheorems') or []
        if ref_claims and ref_module_proj is None:
            errors.append(f'rule {rule_id}: non-empty refinementTheorems requires refinementModule under a known Lean project crate (got {rule.get("refinementModule")!r})')
        for name in ref_claims:
            if not isinstance(name, str):
                errors.append(f'rule {rule_id}: non-string theorem claim in refinementTheorems')
                continue
            claims += 1
            proj = project_for(name)
            if proj is None:
                errors.append(f'rule {rule_id}: refinement theorem {name} has no known Lean project namespace')
                continue
            if name not in audited[proj['name']]:
                errors.append(f'rule {rule_id}: refinement theorem {name} is not in {proj["axioms"]} (unaudited axiom dependency)')
            by_project[proj['name']] = by_project.get(proj['name'], 0) + 1
            if ref_module_proj is not None and ref_module_proj['name'] != proj['name']:
                errors.append(f'rule {rule_id}: refinement theorem {name} belongs to {proj["name"]} but refinementModule is in {ref_module_proj["name"]}')

    if errors:
        print(f'FAIL: {len(errors)} theorem-audit closure error(s):', file=sys.stderr)
        for error in errors[:80]:
            print(f'  - {error}', file=sys.stderr)
        if len(errors) > 80:
            print(f'  ... and {len(errors) - 80} more', file=sys.stderr)
        return 1
    counts = ', '.join(f"{p['name']} {len(audited[p['name']])}" for p in PROJECTS)
    print(f'OK: theorem-audit closure: {counts} audited; {claims} rule theorem claims across {len(by_project)} projects all in CheckAxioms and bound to their claimed module crate; 0 unlisted declarations; 0 unaudited claims')
    return 0

if __name__ == '__main__':
    sys.exit(main())
