#!/usr/bin/env python3
"""Static cross-crate theorem-audit closure check.

Every theorem/lemma declared in the audited Lean proof corpus must be listed in
its project's CheckAxioms.lean (#print axioms), and every theorem claimed by a
C4 rule (leanSpec.theorems / refinementTheorems) must be in the CheckAxioms of
the project that owns its namespace. This closes the gap where the C4 spec CI
job only builds C4Spec while rules also cite C4Lean, ProgressionLean,
EconomyLean, CombatLean, StatLean, GeodataLean, PlannerLean and WishLean
theorems: all cited claims are now statically required to be axiom-audited
somewhere, without building the heavy Aeneas projects in this job.
"""

import argparse
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REGISTRY_PATH = HERE / 'rule-registry.json'

PROJECTS = [
    {
        'name': 'C4Spec',
        'prefix': 'C4Spec.',
        'axioms': 'crates/l2-c4-spec-lean/C4Spec/CheckAxioms.lean',
        'files': ['crates/l2-c4-spec-lean/C4Spec/Proofs/*.lean', 'crates/l2-c4-spec-lean/C4Spec/*.lean'],
        'exclude': {'crates/l2-c4-spec-lean/C4Spec/CheckAxioms.lean'},
        'short_prefix': None,
    },
    {
        'name': 'C4Refinement',
        'prefix': 'C4Refinement.',
        'axioms': 'crates/l2-c4-refinement-lean/C4Refinement/CheckAxioms.lean',
        'files': ['crates/l2-c4-refinement-lean/C4Refinement/*.lean'],
        'exclude': {'crates/l2-c4-refinement-lean/C4Refinement/CheckAxioms.lean'},
        'short_prefix': None,
    },
    {'name': 'C4Lean', 'prefix': 'C4Lean.', 'axioms': 'crates/l2-c4-rules-lean/C4Lean/CheckAxioms.lean', 'files': ['crates/l2-c4-rules-lean/C4Lean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'C4Lean.Proofs.'},
    {'name': 'ProgressionLean', 'prefix': 'ProgressionLean.', 'axioms': 'crates/l2-progression-lean/ProgressionLean/CheckAxioms.lean', 'files': ['crates/l2-progression-lean/ProgressionLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'ProgressionLean.Proofs.'},
    {'name': 'EconomyLean', 'prefix': 'EconomyLean.', 'axioms': 'crates/l2-economy-lean/EconomyLean/CheckAxioms.lean', 'files': ['crates/l2-economy-lean/EconomyLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'EconomyLean.Proofs.'},
    {'name': 'CombatLean', 'prefix': 'CombatLean.', 'axioms': 'crates/l2-combat-lean/CombatLean/CheckAxioms.lean', 'files': ['crates/l2-combat-lean/CombatLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'CombatLean.Proofs.'},
    {'name': 'StatLean', 'prefix': 'StatLean.', 'axioms': 'crates/l2-stat-lean/StatLean/CheckAxioms.lean', 'files': ['crates/l2-stat-lean/StatLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'StatLean.Proofs.'},
    {'name': 'GeodataLean', 'prefix': 'GeodataLean.', 'axioms': 'crates/l2-geodata-lean/GeodataLean/CheckAxioms.lean', 'files': ['crates/l2-geodata-lean/GeodataLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'GeodataLean.Proofs.'},
    {'name': 'PlannerLean', 'prefix': 'PlannerLean.', 'axioms': 'crates/l2-planner-lean/PlannerLean/CheckAxioms.lean', 'files': ['crates/l2-planner-lean/PlannerLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'PlannerLean.Proofs.'},
    {'name': 'WishLean', 'prefix': 'WishLean.', 'axioms': 'crates/l2-wish-lean/WishLean/CheckAxioms.lean', 'files': ['crates/l2-wish-lean/WishLean/Proofs.lean'], 'exclude': set(), 'short_prefix': 'WishLean.Proofs.'},
]

DECL_RE = re.compile(r"^(?:(?:private|protected|noncomputable|unsafe|partial)\s+)*(theorem|lemma)\s+([A-Za-z_][A-Za-z0-9_.'!?]*)")
NAMESPACE_RE = re.compile(r'^namespace\s+([A-Za-z_][A-Za-z0-9_.\']*)')
END_RE = re.compile(r'^end\b(?:\s+([A-Za-z_][A-Za-z0-9_.\']*))?')
OPEN_RE = re.compile(r'^open\s+(.+)$')
AXIOM_RE = re.compile(r'^#print axioms\s+([A-Za-z0-9_.\'!?]+)\s*$')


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


def parse_axioms(path):
    text = strip_lean(path.read_text(encoding='utf-8'))
    ns_stack = []
    opened = []
    names = []
    for raw in text.split('\n'):
        line = raw.strip()
        if not line:
            continue
        m = NAMESPACE_RE.match(line)
        if m:
            ns_stack.append(m.group(1))
            continue
        m = END_RE.match(line)
        if m and (line == 'end' or line.startswith('end ') or line.startswith('end\n')):
            if m.group(1):
                for idx in range(len(ns_stack) - 1, -1, -1):
                    if ns_stack[idx] == m.group(1) or ns_stack[idx].endswith('.' + m.group(1)):
                        del ns_stack[idx:]
                        break
            elif ns_stack:
                ns_stack.pop()
            continue
        m = OPEN_RE.match(line)
        if m:
            for part in m.group(1).split():
                if part not in ('in',):
                    opened.append(part)
            continue
        m = AXIOM_RE.match(line)
        if m:
            name = m.group(1)
            if '.' in name:
                names.append(name)
            elif opened:
                names.append(opened[0] + '.' + name)
            elif ns_stack:
                names.append('.'.join(ns_stack) + '.' + name)
            else:
                names.append(name)
    return names


def parse_declarations(project):
    decls = []
    for pattern in project['files']:
        for path in sorted(ROOT.glob(pattern)):
            rel = path.relative_to(ROOT).as_posix()
            if rel in project['exclude']:
                continue
            text = strip_lean(path.read_text(encoding='utf-8'))
            ns_stack = []
            for raw in text.split('\n'):
                line = raw.strip()
                if not line:
                    continue
                m = NAMESPACE_RE.match(line)
                if m:
                    ns_stack.append(m.group(1))
                    continue
                m = END_RE.match(line)
                if m and (line == 'end' or line.startswith('end ')):
                    if m.group(1):
                        for idx in range(len(ns_stack) - 1, -1, -1):
                            if ns_stack[idx] == m.group(1) or ns_stack[idx].endswith('.' + m.group(1)):
                                del ns_stack[idx:]
                                break
                    elif ns_stack:
                        ns_stack.pop()
                    continue
                m = DECL_RE.match(line)
                if m:
                    parts = []
                    for entry in ns_stack:
                        parts.extend(p for p in entry.split('.') if p)
                    parts.extend(p for p in m.group(2).split('.') if p)
                    decls.append(('.'.join(parts), m.group(1), rel, line.startswith('private ')))
    return decls


def project_for(name):
    best = None
    for proj in PROJECTS:
        if name.startswith(proj['prefix']) and (best is None or len(proj['prefix']) > len(best['prefix'])):
            best = proj
    return best


def main():
    parser = argparse.ArgumentParser(description='Verify every declared/claimed theorem is in an audited CheckAxioms list.')
    parser.add_argument('--check', action='store_true', help='validate without writing (default)')
    args = parser.parse_args()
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
        names = parse_axioms(axioms_path)
        audited[proj['name']] = set(names)
        decls = parse_declarations(proj)
        declared[proj['name']] = decls
        for full, kind, rel, is_private in decls:
            if is_private:
                errors.append(f'{proj["name"]}: private {kind} {full} ({rel}) cannot be axiom-audited; make it public and list it in {proj["axioms"]}')
            elif full not in audited[proj['name']]:
                errors.append(f'{proj["name"]}: declared {kind} {full} ({rel}) is not listed in {proj["axioms"]}')
        for name in names:
            if name not in {d[0] for d in decls}:
                errors.append(f'{proj["name"]}: {proj["axioms"]} audits undeclared theorem {name}')

    claims = 0
    by_project = {}
    for rule in rules:
        if not isinstance(rule, dict):
            continue
        rule_id = rule.get('id', '<missing>')
        lean_spec = rule.get('leanSpec') if isinstance(rule.get('leanSpec'), dict) else {}
        claimed = list(lean_spec.get('theorems') or []) + list(rule.get('refinementTheorems') or [])
        for name in claimed:
            if not isinstance(name, str):
                continue
            claims += 1
            proj = project_for(name)
            if proj is None:
                errors.append(f'rule {rule_id}: claimed theorem {name} has no known Lean project namespace')
                continue
            by_project[proj['name']] = by_project.get(proj['name'], 0) + 1
            if name not in audited[proj['name']]:
                errors.append(f'rule {rule_id}: claimed theorem {name} is not in {proj["axioms"]} (unaudited axiom dependency)')

    if errors:
        print(f'FAIL: {len(errors)} theorem-audit closure error(s):', file=sys.stderr)
        for error in errors[:80]:
            print(f'  - {error}', file=sys.stderr)
        if len(errors) > 80:
            print(f'  ... and {len(errors) - 80} more', file=sys.stderr)
        return 1
    counts = ', '.join(f"{p['name']} {len(audited[p['name']])}" for p in PROJECTS)
    print(f'OK: theorem-audit closure: {counts} audited; {claims} rule theorem claims across {len(by_project)} projects all in CheckAxioms; 0 unlisted declarations; 0 unaudited claims')
    return 0


if __name__ == '__main__':
    sys.exit(main())
