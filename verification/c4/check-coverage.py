#!/usr/bin/env python3
'''Validate the C4 coverage matrix, registry schema closure and status consistency.'''

import argparse
import importlib.util
import json
import re
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[1]
MATRIX_PATH = HERE / 'coverage-matrix.json'
MATRIX_MD_PATH = HERE / 'coverage-matrix.md'
REGISTRY_PATH = HERE / 'rule-registry.json'
CITATIONS_PATH = HERE / 'citations.json'

DOMAIN_IDS = ['D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8']
CLASSIFICATIONS = ['proven', 'refined', 'tested-only', 'modeled-invariant', 'data-verified', 'out-of-scope', 'open-gap']
LEAN_STATUSES = ['proven', 'proven-component', 'modeled-invariant', 'not-modeled', 'not-applicable']
REFINEMENT_STATUSES = ['proven', 'partial', 'none', 'open', 'not-applicable']
GAP_STATUSES = ['closed', 'partial', 'open', 'planned', 'not-applicable']
VOCABULARY = {
    'classification': CLASSIFICATIONS,
    'leanStatus': LEAN_STATUSES,
    'refinementStatus': REFINEMENT_STATUSES,
    'gapStatus': GAP_STATUSES,
}
REGISTRY_NEW_FIELDS = ['domain', 'inScope', 'semanticOwner', 'c4Authority', 'model', 'rustImpl', 'jsRef', 'dataAudit', 'leanSpecModule', 'leanStatus', 'refinementStatus', 'refinementModule', 'refinementTheorems', 'gapStatus', 'gapNotes', 'owner', 'issue']
REQUIRED_ROW_FIELDS = ['rowId', 'ruleId', 'domain', 'area', 'title', 'inScope', 'formula', 'model', 'c4Authority', 'semanticOwner', 'publicCitations', 'leanSpecModule', 'leanTheorems', 'refinementModule', 'refinementTheorems', 'leanStatus', 'refinementStatus', 'classification', 'oracleVectors', 'rustImpl', 'jsRef', 'dataAudit', 'gapStatus', 'owner', 'issue']
ISSUE_RE = re.compile(r'^https://github\.com/TON14/L2Solo/issues/[0-9]+$')
LEAN_TOKEN_RE = re.compile(
    r"\bnamespace[ \t]+([A-Za-z_][A-Za-z0-9_.']*)"
    r"|\bsection\b(?:[ \t]+([A-Za-z_][A-Za-z0-9_.']*))?"
    r"|\bmutual\b"
    r"|\bend\b(?:[ \t]+([A-Za-z_][A-Za-z0-9_.']*))?"
    r"|\b(?:(?:private|protected|noncomputable|unsafe|partial)[ \t]+)*(theorem|lemma|def|abbrev|axiom)[ \t]+([A-Za-z_][A-Za-z0-9_.']*)"
)
VECTOR_RULE_CACHE = {}
PLACEHOLDERS = {'', 'unassigned', 'tbd', 'unknown', 'none', 'n/a', 'na', 'todo', '?'}


def load_json(path, errors):
    try:
        return json.loads(path.read_text(encoding='utf-8'))
    except FileNotFoundError:
        errors.append(f'{path.name}: file missing')
    except json.JSONDecodeError as exc:
        errors.append(f'{path.name}: invalid JSON at line {exc.lineno}, column {exc.colno}: {exc.msg}')
    except OSError as exc:
        errors.append(f'{path.name}: cannot read: {exc}')
    return None


def is_text(value):
    return isinstance(value, str) and bool(value.strip())


def is_placeholder(value):
    if not isinstance(value, str):
        return True
    s = value.strip().lower()
    return s in PLACEHOLDERS or s.startswith('tbd') or s.startswith('unassigned') or s.startswith('to be mapped')


def is_string_list(value):
    return isinstance(value, list) and all(is_text(item) for item in value)


def check_issue(value, where, errors):
    if value is None:
        return
    if not isinstance(value, str) or not ISSUE_RE.match(value):
        errors.append(f'{where}: issue must be null or a TON14/L2Solo issue URL, got {value!r}')


def resolve_repo_file(rel, where, label, errors, suffix=None):
    if not is_text(rel):
        errors.append(f'{where}: {label} must be a non-empty repo-relative path')
        return None
    p = Path(rel)
    if p.is_absolute() or '..' in p.parts:
        errors.append(f'{where}: {label} must be repo-relative without .. : {rel}')
        return None
    if suffix and not rel.endswith(suffix):
        errors.append(f'{where}: {label} must end with {suffix}: {rel}')
        return None
    full = (REPO_ROOT / p).resolve()
    try:
        full.relative_to(REPO_ROOT.resolve())
    except ValueError:
        errors.append(f'{where}: {label} escapes repository root: {rel}')
        return None
    if not full.is_file():
        errors.append(f'{where}: {label} missing on disk: {rel}')
        return None
    return full


def resolve_lean_module(rel, where, label, errors):
    full = resolve_repo_file(rel, where, label, errors, suffix='.lean')
    if full is not None and 'crates' not in Path(rel).parts:
        errors.append(f'{where}: {label} must live under crates/: {rel}')
    return full


def strip_lean_comments_and_strings(text):
    '''Blank out Lean line comments (--), nested block comments (/- ... -/) and string literals, keeping newlines.'''
    out = []
    i = 0
    n = len(text)
    depth = 0
    while i < n:
        ch = text[i]
        if depth > 0:
            if text.startswith('/-', i):
                depth += 1
                out.append('  ')
                i += 2
            elif text.startswith('-/', i):
                depth -= 1
                out.append('  ')
                i += 2
            else:
                out.append('\n' if ch == '\n' else ' ')
                i += 1
            continue
        if text.startswith('--', i):
            while i < n and text[i] != '\n':
                i += 1
            continue
        if text.startswith('/-', i):
            depth = 1
            out.append('  ')
            i += 2
            continue
        if ch == '"':
            out.append(' ')
            i += 1
            while i < n:
                c = text[i]
                if c == '\\':
                    out.append(' ')
                    i += 1
                    if i < n:
                        out.append('\n' if text[i] == '\n' else ' ')
                        i += 1
                    continue
                if c == '"':
                    out.append(' ')
                    i += 1
                    break
                out.append('\n' if c == '\n' else ' ')
                i += 1
            continue
        out.append(ch)
        i += 1
    return ''.join(out)


def parse_lean_source(rel, text):
    '''Parse declarations with their enclosing namespace stack after stripping comments and strings.'''
    cleaned = strip_lean_comments_and_strings(text)
    stack = []
    declarations = []
    last_pos = 0
    line = 1
    for match in LEAN_TOKEN_RE.finditer(cleaned):
        line += cleaned.count('\n', last_pos, match.start())
        last_pos = match.start()
        token = match.group(0)
        namespace_name = match.group(1)
        section_name = match.group(2)
        end_name = match.group(3)
        kind = match.group(4)
        declared_name = match.group(5)
        if namespace_name is not None:
            stack.append(('namespace', namespace_name))
        elif token.startswith('section'):
            stack.append(('section', section_name or ''))
        elif token == 'mutual':
            stack.append(('mutual', ''))
        elif token.startswith('end'):
            if end_name:
                for index in range(len(stack) - 1, -1, -1):
                    entry_name = stack[index][1]
                    if entry_name == end_name or entry_name.endswith('.' + end_name):
                        del stack[index:]
                        break
                else:
                    if stack:
                        stack.pop()
            elif stack:
                stack.pop()
        elif kind is not None:
            namespace_parts = []
            for entry_kind, entry_name in stack:
                if entry_kind == 'namespace' and entry_name:
                    namespace_parts.extend(part for part in entry_name.split('.') if part)
            full_parts = tuple(namespace_parts) + tuple(part for part in declared_name.split('.') if part)
            declarations.append({
                'name': '.'.join(full_parts),
                'namespace': tuple(full_parts[:-1]),
                'kind': kind,
                'file': rel,
                'line': line,
            })
    return declarations


def module_scope(module_rel):
    '''Return (crate dir, claimed module path parts) for a crates/<crate>/<Module>.lean path.'''
    parts = Path(module_rel).parts
    if len(parts) < 3 or parts[0] != 'crates' or not parts[-1].endswith('.lean'):
        return None
    crate_dir = '/'.join(parts[:2])
    claimed_parts = list(parts[2:])
    claimed_parts[-1] = claimed_parts[-1][:-len('.lean')]
    if not claimed_parts[-1]:
        return None
    return crate_dir, claimed_parts


def collect_lean_declarations(errors):
    declarations = {}
    root = REPO_ROOT / 'crates'
    if not root.is_dir():
        errors.append('crates/: directory missing; cannot validate Lean theorem evidence')
        return declarations
    for path in sorted(root.rglob('*.lean')):
        rel = path.relative_to(REPO_ROOT).as_posix()
        try:
            text = path.read_text(encoding='utf-8', errors='replace')
        except OSError as exc:
            errors.append(f'{path}: cannot read Lean file: {exc}')
            continue
        for record in parse_lean_source(rel, text):
            declarations.setdefault(record['name'], []).append(record)
    return declarations


def validate_theorem_evidence(theorems, module_rel, module_label, declarations, where, errors):
    '''Require each dotted theorem name to resolve to a real theorem/lemma in the claimed crate/module root.'''
    if not isinstance(theorems, list):
        errors.append(f'{where}: theorem evidence must be a list')
        return
    if not theorems:
        return
    if not is_text(module_rel):
        errors.append(f'{where}: theorem evidence requires a claimed {module_label}')
        return
    scope = module_scope(module_rel)
    if scope is None:
        errors.append(f'{where}: {module_label} {module_rel!r} is not a Lean module path under crates/; cannot tie theorem evidence')
        return
    crate_dir, claimed_parts = scope
    normalized_claimed = [part for part in claimed_parts if part != 'Proofs']
    expected_namespace = '.'.join(normalized_claimed)
    for name in theorems:
        if not is_text(name):
            errors.append(f'{where}: theorem evidence entries must be non-empty strings')
            continue
        if '.' not in name or any(ch.isspace() for ch in name):
            errors.append(f'{where}: Lean theorem {name!r} must be an explicit dotted full name')
            continue
        records = declarations.get(name, [])
        if not records:
            short = name.split('.')[-1]
            near = sorted(candidate for candidate in declarations if candidate.split('.')[-1] == short)
            hint = ''
            if near:
                hint = '; declarations with that short name: ' + ', '.join(near[:4])
            errors.append(f'{where}: Lean theorem {name} is not declared as a theorem/lemma outside comments and strings{hint}')
            continue
        theorem_records = [record for record in records if record['kind'] in ('theorem', 'lemma')]
        if not theorem_records:
            kinds = ', '.join(sorted({record['kind'] for record in records}))
            errors.append(f'{where}: {name} resolves only to non-theorem declarations ({kinds})')
            continue
        in_crate = [record for record in theorem_records if record['file'].startswith(crate_dir + '/')]
        if not in_crate:
            files = sorted({record['file'] for record in theorem_records})
            errors.append(f'{where}: Lean theorem {name} is declared only outside the claimed crate {crate_dir} (found in {", ".join(files)})')
            continue
        matching = [record for record in in_crate if [part for part in record['namespace'] if part != 'Proofs'] == normalized_claimed]
        if not matching:
            namespaces = sorted({'.'.join(record['namespace']) or '<root>' for record in in_crate})
            errors.append(f'{where}: Lean theorem {name} is in crate {crate_dir} but its namespace ({", ".join(namespaces)}) does not match claimed {module_label} {module_rel} (expected {expected_namespace} with an optional Proofs segment)')
            continue


def vector_rule_ids(rel, errors):
    if rel in VECTOR_RULE_CACHE:
        return VECTOR_RULE_CACHE[rel]
    path = (HERE / rel).resolve()
    try:
        path.relative_to(HERE.resolve())
    except ValueError:
        errors.append(f'{rel}: oracle vector path escapes verification/c4')
        VECTOR_RULE_CACHE[rel] = set()
        return set()
    data = None
    if path.is_file():
        try:
            data = json.loads(path.read_text(encoding='utf-8'))
        except (OSError, json.JSONDecodeError) as exc:
            errors.append(f'{rel}: cannot read oracle vector file for rule membership check: {exc}')
    ids = set()
    if isinstance(data, dict):
        for vector in data.get('vectors', []) or []:
            if isinstance(vector, dict) and is_text(vector.get('ruleId')):
                ids.add(vector['ruleId'])
    VECTOR_RULE_CACHE[rel] = ids
    return ids


def load_citation_hygiene(errors):
    path = HERE / 'check-citations.py'
    previous_dont_write_bytecode = sys.dont_write_bytecode
    try:
        sys.dont_write_bytecode = True
        spec = importlib.util.spec_from_file_location('c4_check_citations', path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module.FORBIDDEN
    except Exception as exc:
        errors.append(f'check-citations.py: cannot load forbidden-token patterns: {exc}')
        return []
    finally:
        sys.dont_write_bytecode = previous_dont_write_bytecode


def validate_citations_root(citations, errors):
    if not isinstance(citations, dict):
        errors.append('citations.json: root must be an object')
        return set(), {}
    entries = citations.get('citations')
    ids = set(entries.keys()) if isinstance(entries, dict) else set()
    recorded = citations.get('oracleVectorFiles')
    if not isinstance(recorded, dict):
        errors.append('citations.json: missing oracleVectorFiles object')
        recorded = {}
    return ids, recorded


def validate_registry_rule(rule, rule_id, citation_ids, recorded, declarations, errors):
    where = f'rule-registry.json rule {rule_id}'
    for field in REGISTRY_NEW_FIELDS:
        if field not in rule:
            errors.append(f'{where}: missing schema-2 field {field}')
    domain = rule.get('domain')
    if domain not in DOMAIN_IDS:
        errors.append(f'{where}: domain must be one of {DOMAIN_IDS}, got {domain!r}')
    in_scope = rule.get('inScope')
    if not isinstance(in_scope, bool):
        errors.append(f'{where}: inScope must be boolean')
    for field in ['semanticOwner', 'c4Authority', 'owner']:
        if is_placeholder(rule.get(field)):
            errors.append(f'{where}: {field} must be a concrete non-placeholder assignment')
    for field in ['model', 'dataAudit', 'gapNotes', 'formula']:
        if not is_text(rule.get(field)):
            errors.append(f'{where}: {field} must be a non-empty string')
    check_issue(rule.get('issue'), where, errors)
    classification = rule.get('classification')
    if classification not in CLASSIFICATIONS:
        errors.append(f'{where}: classification {classification!r} not in allowed statuses {CLASSIFICATIONS}')
    lean_status = rule.get('leanStatus')
    if lean_status not in LEAN_STATUSES:
        errors.append(f'{where}: leanStatus {lean_status!r} not allowed')
    refinement_status = rule.get('refinementStatus')
    if refinement_status not in REFINEMENT_STATUSES:
        errors.append(f'{where}: refinementStatus {refinement_status!r} not allowed')
    gap_status = rule.get('gapStatus')
    if gap_status not in GAP_STATUSES:
        errors.append(f'{where}: gapStatus {gap_status!r} not allowed')
    lean_spec = rule.get('leanSpec') if isinstance(rule.get('leanSpec'), dict) else {}
    lean_status_spec = lean_spec.get('status')
    if lean_status_spec is not None and lean_status_spec != lean_status:
        errors.append(f'{where}: leanStatus {lean_status!r} differs from leanSpec.status {lean_status_spec!r}')
    lean_module = rule.get('leanSpecModule')
    if lean_module is not None:
        resolve_lean_module(lean_module, where, 'leanSpecModule', errors)
        if is_text(lean_spec.get('crate')) and is_text(lean_spec.get('module')):
            expected = f"{lean_spec['crate']}/{lean_spec['module']}"
            if lean_module != expected:
                errors.append(f'{where}: leanSpecModule {lean_module!r} does not match leanSpec crate/module {expected!r}')
    theorems = lean_spec.get('theorems') if isinstance(lean_spec.get('theorems'), list) else []
    if lean_status in {'proven', 'proven-component'}:
        if not is_text(lean_module):
            errors.append(f'{where}: leanStatus {lean_status} requires leanSpecModule')
        if not theorems:
            errors.append(f'{where}: leanStatus {lean_status} requires non-empty leanSpec.theorems')
    elif lean_status == 'modeled-invariant':
        if not is_text(lean_module):
            errors.append(f'{where}: leanStatus modeled-invariant requires leanSpecModule')
    elif lean_status in {'not-modeled', 'not-applicable'}:
        if lean_module is not None or theorems:
            errors.append(f'{where}: leanStatus {lean_status} requires null leanSpecModule and empty leanSpec.theorems')
    validate_theorem_evidence(theorems, lean_module, 'leanSpecModule', declarations, where + ' leanSpec.theorems', errors)
    ref_module = rule.get('refinementModule')
    if ref_module is not None:
        resolve_lean_module(ref_module, where, 'refinementModule', errors)
    ref_theorems = rule.get('refinementTheorems') if isinstance(rule.get('refinementTheorems'), list) else []
    validate_theorem_evidence(ref_theorems, ref_module, 'refinementModule', declarations, where + ' refinementTheorems', errors)
    ref_spec = lean_spec.get('refinement') if isinstance(lean_spec.get('refinement'), dict) else None
    if refinement_status in {'proven', 'partial'}:
        if not is_text(ref_module):
            errors.append(f'{where}: refinementStatus {refinement_status} requires refinementModule')
        if not ref_theorems:
            errors.append(f'{where}: refinementStatus {refinement_status} requires non-empty refinementTheorems')
    elif refinement_status in {'none', 'not-applicable'}:
        if ref_module is not None or ref_theorems:
            errors.append(f'{where}: refinementStatus {refinement_status} requires null refinementModule and empty refinementTheorems')
    if ref_spec is not None:
        if is_text(ref_spec.get('crate')) and is_text(ref_spec.get('module')):
            ref_expected = f"{ref_spec['crate']}/{ref_spec['module']}"
            if ref_module != ref_expected:
                errors.append(f'{where}: refinementModule {ref_module!r} does not match leanSpec.refinement crate/module {ref_expected!r}')
        if ref_spec.get('status') == 'proven' and refinement_status not in {'proven', 'partial'}:
            errors.append(f'{where}: leanSpec.refinement is proven but refinementStatus is {refinement_status!r}')
    if classification in {'proven', 'refined'}:
        if lean_status != 'proven':
            errors.append(f'{where}: classification {classification} requires leanStatus proven')
        if not is_text(lean_module) or not theorems:
            errors.append(f'{where}: classification {classification} requires Lean module and theorem evidence')
    if classification == 'refined':
        if refinement_status != 'proven' or not ref_module or not ref_theorems:
            errors.append(f'{where}: classification refined requires proven refinement module and theorem evidence')
    elif classification == 'tested-only':
        if not rule.get('oracleVectors'):
            errors.append(f'{where}: classification tested-only requires non-empty oracleVectors')
    elif classification == 'modeled-invariant':
        if not is_text(lean_module):
            errors.append(f'{where}: classification modeled-invariant requires leanSpecModule')
        if not theorems and lean_status != 'modeled-invariant':
            errors.append(f'{where}: classification modeled-invariant requires theorem evidence or leanStatus modeled-invariant')
    elif classification == 'data-verified':
        if not is_text(rule.get('dataAudit')):
            errors.append(f'{where}: classification data-verified requires non-empty dataAudit')
    elif classification == 'out-of-scope':
        if in_scope is not False:
            errors.append(f'{where}: classification out-of-scope requires inScope false')
        if not is_text(rule.get('outOfScopeReason')):
            errors.append(f'{where}: classification out-of-scope requires non-empty outOfScopeReason')
    elif classification == 'open-gap':
        if not (is_text(rule.get('plan')) or rule.get('issue') is not None):
            errors.append(f'{where}: classification open-gap requires a non-empty plan or an issue')
    if in_scope is False and classification != 'out-of-scope':
        errors.append(f'{where}: inScope false requires classification out-of-scope')
    if in_scope is True and classification == 'out-of-scope':
        errors.append(f'{where}: classification out-of-scope requires inScope false')
    vectors = rule.get('oracleVectors')
    if isinstance(vectors, list) and vectors:
        bad_files = [rel for rel in vectors if is_text(rel) and rule_id not in vector_rule_ids(rel, errors)]
        if bad_files:
            errors.append(f'{where}: oracleVectors entries without any vector for ruleId {rule_id!r}: {", ".join(bad_files)}')
    rust_impl = rule.get('rustImpl')
    if not isinstance(rust_impl, dict) or not isinstance(rust_impl.get('pureCore'), list) or not isinstance(rust_impl.get('runtime'), list):
        errors.append(f'{where}: rustImpl must be an object with pureCore and runtime lists')
    else:
        expected_pairs = set()
        implementation = rule.get('rustImplementation') if isinstance(rule.get('rustImplementation'), dict) else {}
        for key in ['pureCore', 'runtime']:
            for entry in implementation.get(key, []) or []:
                if isinstance(entry, dict):
                    expected_pairs.add(f"{entry.get('path')}::{entry.get('symbol')}")
        for key in ['pureCore', 'runtime']:
            for entry in rust_impl.get(key, []):
                if not is_text(entry) or '::' not in entry:
                    errors.append(f'{where}: rustImpl.{key} entries must be path::symbol strings')
                elif entry not in expected_pairs:
                    errors.append(f'{where}: rustImpl.{key} entry {entry!r} not found in rustImplementation')
    js_ref = rule.get('jsRef')
    js_impl = rule.get('l2soloReferenceJs') if isinstance(rule.get('l2soloReferenceJs'), dict) else {}
    if not isinstance(js_ref, dict):
        errors.append(f'{where}: jsRef must be an object')
    else:
        if js_ref.get('commit') != js_impl.get('commit'):
            errors.append(f'{where}: jsRef.commit differs from l2soloReferenceJs.commit')
        if sorted(js_ref.get('paths') or []) != sorted(js_impl.get('paths') or []):
            errors.append(f'{where}: jsRef.paths differ from l2soloReferenceJs.paths')
        if sorted(js_ref.get('symbols') or []) != sorted(js_impl.get('symbols') or []):
            errors.append(f'{where}: jsRef.symbols differ from l2soloReferenceJs.symbols')


def validate_registry(registry, citation_ids, recorded, declarations, errors):
    if not isinstance(registry, dict):
        errors.append('rule-registry.json: root must be an object')
        return {}
    rules = registry.get('rules')
    if not isinstance(rules, list) or not rules:
        errors.append('rule-registry.json: missing non-empty rules list')
        return {}
    by_id = {}
    for index, rule in enumerate(rules):
        if not isinstance(rule, dict):
            errors.append(f'rule-registry.json rules[{index}]: must be an object')
            continue
        rule_id = rule.get('id')
        if not is_text(rule_id):
            errors.append(f'rule-registry.json rules[{index}]: missing id')
            continue
        if rule_id in by_id:
            errors.append(f'rule-registry.json rule {rule_id}: duplicate rule id')
        by_id[rule_id] = rule
        validate_registry_rule(rule, rule_id, citation_ids, recorded, declarations, errors)
    return by_id


def validate_existing_row(row, rule, where, errors):
    rule_id = rule.get('id')
    for field in ['domain', 'inScope', 'title', 'formula', 'model', 'c4Authority', 'semanticOwner', 'classification', 'leanSpecModule', 'leanStatus', 'refinementStatus', 'refinementModule', 'gapStatus', 'owner', 'issue', 'dataAudit', 'gapNotes']:
        if row.get(field) != rule.get(field):
            errors.append(f'{where}: {field} differs from registry rule {rule_id}: matrix={row.get(field)!r} registry={rule.get(field)!r}')
    list_pairs = [
        ('publicCitations', [cid for cid in (rule.get('citationIds') or [])]),
        ('oracleVectors', [rel for rel in (rule.get('oracleVectors') or [])]),
        ('leanTheorems', [t for t in ((rule.get('leanSpec') or {}).get('theorems') or [])]),
        ('refinementTheorems', [t for t in (rule.get('refinementTheorems') or [])]),
    ]
    for field, expected in list_pairs:
        actual = row.get(field) if isinstance(row.get(field), list) else []
        if sorted(actual) != sorted(expected):
            errors.append(f'{where}: {field} differs from registry rule {rule_id}: matrix={actual!r} registry={expected!r}')
    for field in ['rustImpl', 'jsRef']:
        if row.get(field) != rule.get(field):
            errors.append(f'{where}: {field} differs from registry rule {rule_id}')


def validate_matrix(matrix, registry_by_id, citation_ids, recorded, declarations, errors):
    stats = {'rows': 0, 'existing': 0, 'planned': 0, 'data_verified': 0, 'out_of_scope': 0,
             'unmapped': 0, 'by_domain': Counter(), 'by_classification': Counter()}
    where = 'coverage-matrix.json'
    if not isinstance(matrix, dict):
        errors.append(f'{where}: root must be an object')
        return stats
    required_top = ['schemaVersion', 'title', 'generated', 'registry', 'citations', 'statusVocabulary', 'statusDefinitions', 'domains', 'outOfScope', 'rows']
    for key in required_top:
        if key not in matrix:
            errors.append(f'{where}: missing top-level field {key}')
    if matrix.get('registry') != 'rule-registry.json':
        errors.append(f'{where}: registry must be rule-registry.json')
    if matrix.get('citations') != 'citations.json':
        errors.append(f'{where}: citations must be citations.json')
    vocabulary = matrix.get('statusVocabulary')
    if not isinstance(vocabulary, dict):
        errors.append(f'{where}: statusVocabulary must be an object')
    else:
        for key, expected in VOCABULARY.items():
            actual = vocabulary.get(key)
            if not isinstance(actual, list) or sorted(actual) != sorted(expected):
                errors.append(f'{where}: statusVocabulary.{key} must equal {expected}, got {actual!r}')
    definitions = matrix.get('statusDefinitions')
    if not isinstance(definitions, dict):
        errors.append(f'{where}: statusDefinitions must be an object')
    else:
        for key, expected in VOCABULARY.items():
            section = definitions.get(key)
            if not isinstance(section, dict):
                errors.append(f'{where}: statusDefinitions.{key} must be an object')
                continue
            for status in expected:
                if not is_text(section.get(status)):
                    errors.append(f'{where}: statusDefinitions.{key}.{status} must be a non-empty definition')
            for status in section:
                if status not in expected:
                    errors.append(f'{where}: statusDefinitions.{key} has unknown status {status!r}')
    raw_domains = matrix.get('domains')
    if not isinstance(raw_domains, list):
        errors.append(f'{where}: domains must be a list')
        raw_domains = []
    domain_areas = {}
    domain_ids = []
    for index, domain in enumerate(raw_domains):
        dwhere = f'{where} domains[{index}]'
        if not isinstance(domain, dict):
            errors.append(f'{dwhere}: must be an object')
            continue
        did = domain.get('id')
        domain_ids.append(did)
        if did not in DOMAIN_IDS:
            errors.append(f'{dwhere}: id {did!r} not in {DOMAIN_IDS}')
        if did in domain_areas:
            errors.append(f'{dwhere}: duplicate domain id {did!r}')
        if not is_text(domain.get('name')):
            errors.append(f'{dwhere}: name must be a non-empty string')
        if not is_text(domain.get('goalScope')):
            errors.append(f'{dwhere}: goalScope must be a non-empty string')
        areas = domain.get('areas')
        if not is_string_list(areas) or not areas:
            errors.append(f'{dwhere}: areas must be a non-empty list of area names')
            areas = []
        if len(areas) != len(set(areas)):
            errors.append(f'{dwhere}: areas contain duplicates')
        if isinstance(did, str):
            domain_areas[did] = areas
    if domain_ids != DOMAIN_IDS:
        errors.append(f'{where}: domains must list exactly {DOMAIN_IDS} in order, got {domain_ids!r}')
    raw_rows = matrix.get('rows')
    if not isinstance(raw_rows, list) or not raw_rows:
        errors.append(f'{where}: rows must be a non-empty list')
        raw_rows = []
    stats['rows'] = len(raw_rows)
    row_by_id = {}
    seen_rule_ids = Counter()
    covered_areas = set()
    unmapped_rows = 0
    for index, row in enumerate(raw_rows):
        rwhere0 = f'{where} rows[{index}]'
        if not isinstance(row, dict):
            errors.append(f'{rwhere0}: must be an object')
            continue
        row_id = row.get('rowId')
        rwhere = f'{where} row {row_id}' if is_text(row_id) else rwhere0
        for field in REQUIRED_ROW_FIELDS:
            if field not in row:
                errors.append(f'{rwhere}: missing required field {field}')
        if not is_text(row_id):
            errors.append(f'{rwhere0}: rowId must be a non-empty string')
            continue
        if row_id in row_by_id:
            errors.append(f'{rwhere}: duplicate rowId')
        row_by_id[row_id] = row
        unmapped = False
        domain = row.get('domain')
        if domain not in DOMAIN_IDS:
            errors.append(f'{rwhere}: domain {domain!r} is not one of {DOMAIN_IDS}')
            unmapped = True
        area = row.get('area')
        if not is_text(area):
            errors.append(f'{rwhere}: area must be a non-empty string')
            unmapped = True
        elif domain in domain_areas and area not in domain_areas[domain]:
            errors.append(f'{rwhere}: area {area!r} is not listed in {domain} areas')
            unmapped = True
        elif domain in domain_areas:
            covered_areas.add((domain, area))
        if is_placeholder(row.get('owner')):
            errors.append(f'{rwhere}: owner must be a concrete non-placeholder assignment')
            unmapped = True
        if is_placeholder(row.get('c4Authority')):
            errors.append(f'{rwhere}: c4Authority must be a concrete non-placeholder assignment')
            unmapped = True
        if is_placeholder(row.get('semanticOwner')):
            errors.append(f'{rwhere}: semanticOwner must be a concrete non-placeholder assignment')
            unmapped = True
        classification = row.get('classification')
        if classification not in CLASSIFICATIONS:
            errors.append(f'{rwhere}: classification {classification!r} not in allowed statuses {CLASSIFICATIONS}')
            unmapped = True
        if unmapped:
            unmapped_rows += 1
        stats['by_domain'][domain if domain in DOMAIN_IDS else 'invalid'] += 1
        stats['by_classification'][classification if classification in CLASSIFICATIONS else 'invalid'] += 1
        in_scope = row.get('inScope')
        if not isinstance(in_scope, bool):
            errors.append(f'{rwhere}: inScope must be boolean')
        if in_scope is False:
            stats['out_of_scope'] += 1
            if classification != 'out-of-scope':
                errors.append(f'{rwhere}: inScope false requires classification out-of-scope, got {classification!r}')
            if not is_text(row.get('outOfScopeReason')):
                errors.append(f'{rwhere}: out-of-scope row requires non-empty outOfScopeReason')
            if row.get('oracleVectors'):
                errors.append(f'{rwhere}: out-of-scope row must not claim oracle vectors')
            if row.get('leanSpecModule') is not None or row.get('leanTheorems'):
                errors.append(f'{rwhere}: out-of-scope row must not claim a Lean module or theorems')
        elif in_scope is True:
            if classification == 'out-of-scope':
                errors.append(f'{rwhere}: classification out-of-scope requires inScope false')
        rule_id = row.get('ruleId')
        if rule_id is not None:
            if not is_text(rule_id):
                errors.append(f'{rwhere}: ruleId must be null or a non-empty string')
            elif rule_id not in registry_by_id:
                errors.append(f'{rwhere}: ruleId {rule_id!r} does not exist in rule-registry.json')
            else:
                seen_rule_ids[rule_id] += 1
                stats['existing'] += 1
                validate_existing_row(row, registry_by_id[rule_id], rwhere, errors)
        else:
            stats['planned'] += 1
        if classification == 'data-verified':
            stats['data_verified'] += 1
        issue = row.get('issue')
        check_issue(issue, rwhere, errors)
        citations = row.get('publicCitations')
        if not isinstance(citations, list):
            errors.append(f'{rwhere}: publicCitations must be a list')
            citations = []
        for cid in citations:
            if not is_text(cid) or cid not in citation_ids:
                errors.append(f'{rwhere}: unknown public citation {cid!r}')
        if len(citations) != len(set(citations)):
            errors.append(f'{rwhere}: publicCitations contains duplicates')
        if not citations and not is_text(row.get('citationRationale')):
            errors.append(f'{rwhere}: empty publicCitations requires a non-empty citationRationale')
        vectors = row.get('oracleVectors')
        if not isinstance(vectors, list):
            errors.append(f'{rwhere}: oracleVectors must be a list')
            vectors = []
        for rel in vectors:
            if not is_text(rel) or not rel.startswith('oracle-vectors/'):
                errors.append(f'{rwhere}: oracleVectors entry must be under oracle-vectors/: {rel!r}')
                continue
            if rel not in recorded:
                errors.append(f'{rwhere}: oracle vector {rel} is not recorded in citations.json oracleVectorFiles')
            path = (HERE / rel).resolve()
            try:
                path.relative_to(HERE.resolve())
            except ValueError:
                errors.append(f'{rwhere}: oracle vector path escapes verification/c4: {rel}')
                continue
            if not path.is_file():
                errors.append(f'{rwhere}: oracle vector file missing on disk: {rel}')
        if len(vectors) != len(set(vectors)):
            errors.append(f'{rwhere}: oracleVectors contains duplicates')
        if rule_id is not None and vectors:
            bad_files = [rel for rel in vectors if is_text(rel) and rule_id not in vector_rule_ids(rel, errors)]
            if bad_files:
                errors.append(f'{rwhere}: oracleVectors entries without any vector for ruleId {rule_id!r}: {", ".join(bad_files)}')
        lean_module = row.get('leanSpecModule')
        if lean_module is not None:
            resolve_lean_module(lean_module, rwhere, 'leanSpecModule', errors)
        lean_theorems = row.get('leanTheorems')
        if not isinstance(lean_theorems, list):
            errors.append(f'{rwhere}: leanTheorems must be a list')
            lean_theorems = []
        validate_theorem_evidence(lean_theorems, lean_module, 'leanSpecModule', declarations, rwhere + ' leanTheorems', errors)
        ref_module = row.get('refinementModule')
        if ref_module is not None:
            resolve_lean_module(ref_module, rwhere, 'refinementModule', errors)
        ref_theorems = row.get('refinementTheorems')
        if not isinstance(ref_theorems, list):
            errors.append(f'{rwhere}: refinementTheorems must be a list')
            ref_theorems = []
        validate_theorem_evidence(ref_theorems, ref_module, 'refinementModule', declarations, rwhere + ' refinementTheorems', errors)
        lean_status = row.get('leanStatus')
        refinement_status = row.get('refinementStatus')
        gap_status = row.get('gapStatus')
        if lean_status not in LEAN_STATUSES:
            errors.append(f'{rwhere}: leanStatus {lean_status!r} not allowed')
        if refinement_status not in REFINEMENT_STATUSES:
            errors.append(f'{rwhere}: refinementStatus {refinement_status!r} not allowed')
        if gap_status not in GAP_STATUSES:
            errors.append(f'{rwhere}: gapStatus {gap_status!r} not allowed')
        if lean_status in {'proven', 'proven-component'}:
            if not is_text(lean_module) or not lean_theorems:
                errors.append(f'{rwhere}: leanStatus {lean_status} requires leanSpecModule and non-empty leanTheorems')
        elif lean_status in {'not-modeled', 'not-applicable'}:
            if lean_module is not None or lean_theorems:
                errors.append(f'{rwhere}: leanStatus {lean_status} requires null leanSpecModule and empty leanTheorems')
        elif lean_status == 'modeled-invariant':
            if not is_text(lean_module):
                errors.append(f'{rwhere}: leanStatus modeled-invariant requires leanSpecModule')
        if refinement_status in {'proven', 'partial'}:
            if not is_text(ref_module) or not ref_theorems:
                errors.append(f'{rwhere}: refinementStatus {refinement_status} requires refinementModule and non-empty refinementTheorems')
        elif refinement_status in {'none', 'not-applicable'}:
            if ref_module is not None or ref_theorems:
                errors.append(f'{rwhere}: refinementStatus {refinement_status} requires null refinementModule and empty refinementTheorems')
        if classification == 'proven':
            if not is_text(lean_module) or not lean_theorems:
                errors.append(f'{rwhere}: proven requires leanSpecModule and non-empty leanTheorems')
            if lean_status != 'proven':
                errors.append(f'{rwhere}: proven requires leanStatus proven, got {lean_status!r}')
        elif classification == 'refined':
            if not is_text(lean_module) or not lean_theorems:
                errors.append(f'{rwhere}: refined requires leanSpecModule and non-empty leanTheorems')
            if lean_status != 'proven':
                errors.append(f'{rwhere}: refined requires leanStatus proven, got {lean_status!r}')
            if refinement_status != 'proven' or not is_text(ref_module) or not ref_theorems:
                errors.append(f'{rwhere}: refined requires refinementStatus proven with module and theorem evidence')
        elif classification == 'tested-only':
            documented = is_text(row.get('vectorRationale')) or bool(row.get('vectors'))
            if not vectors and not documented:
                errors.append(f'{rwhere}: tested-only requires non-empty oracleVectors or a documented vectorRationale')
        elif classification == 'modeled-invariant':
            if not is_text(lean_module):
                errors.append(f'{rwhere}: modeled-invariant requires leanSpecModule')
            if not lean_theorems and lean_status != 'modeled-invariant':
                errors.append(f'{rwhere}: modeled-invariant requires theorem evidence or leanStatus modeled-invariant')
        elif classification == 'data-verified':
            if not is_text(row.get('dataAudit')):
                errors.append(f'{rwhere}: data-verified requires non-empty dataAudit')
            evidence = row.get('dataEvidence')
            if evidence is not None and not isinstance(evidence, list):
                errors.append(f'{rwhere}: dataEvidence must be a list when present')
                evidence = None
            for rel in evidence or []:
                resolve_repo_file(rel, rwhere, 'dataEvidence', errors)
            if not vectors and not evidence:
                errors.append(f'{rwhere}: data-verified requires oracleVectors or dataEvidence')
        elif classification == 'open-gap':
            if not (is_text(row.get('plan')) or issue is not None):
                errors.append(f'{rwhere}: open-gap requires a non-empty plan or an issue')
        elif classification == 'out-of-scope':
            if in_scope is not False:
                errors.append(f'{rwhere}: out-of-scope requires inScope false')
            if not is_text(row.get('outOfScopeReason')):
                errors.append(f'{rwhere}: out-of-scope requires non-empty outOfScopeReason')
        for field in ['title', 'formula', 'model', 'dataAudit']:
            if not is_text(row.get(field)):
                errors.append(f'{rwhere}: {field} must be a non-empty string')
        if not row.get('rustImpl'):
            errors.append(f'{rwhere}: rustImpl must be populated')
        if not row.get('jsRef'):
            errors.append(f'{rwhere}: jsRef must be populated')
        cross = row.get('crossDomains')
        if cross is not None:
            if not is_string_list(cross):
                errors.append(f'{rwhere}: crossDomains must be a list of domain ids')
            else:
                for cross_id in cross:
                    if cross_id not in DOMAIN_IDS:
                        errors.append(f'{rwhere}: crossDomains entry {cross_id!r} is not a domain id')
                    elif cross_id == domain:
                        errors.append(f'{rwhere}: crossDomains must not repeat own domain {domain}')
                if len(cross) != len(set(cross)):
                    errors.append(f'{rwhere}: crossDomains contains duplicates')
    stats['unmapped'] = unmapped_rows
    for rule_id in registry_by_id:
        count = seen_rule_ids.get(rule_id, 0)
        if count == 0:
            errors.append(f'{where}: registry rule {rule_id} has no matrix row')
        elif count > 1:
            errors.append(f'{where}: registry rule {rule_id} appears in {count} matrix rows')
    for did in DOMAIN_IDS:
        if did not in domain_areas:
            errors.append(f'{where}: missing domain {did}')
            continue
        if not any(isinstance(row, dict) and row.get('domain') == did for row in raw_rows):
            errors.append(f'{where}: domain {did} has no rows')
        for area in domain_areas[did]:
            if (did, area) not in covered_areas:
                errors.append(f'{where}: domain {did} area {area!r} has no row')
    oos_list = matrix.get('outOfScope')
    row_oos = {rid for rid, row in row_by_id.items() if row.get('inScope') is False}
    if not isinstance(oos_list, list):
        errors.append(f'{where}: outOfScope must be a list of row ids')
    else:
        if not is_string_list(oos_list):
            errors.append(f'{where}: outOfScope entries must be non-empty row ids')
        if len(oos_list) != len(set(oos_list)):
            errors.append(f'{where}: outOfScope contains duplicates')
        for rid in oos_list:
            if rid not in row_by_id:
                errors.append(f'{where}: outOfScope references unknown row {rid!r}')
            elif row_by_id[rid].get('inScope') is not False:
                errors.append(f'{where}: outOfScope lists {rid}, but its inScope is not false')
        for rid in sorted(row_oos - set(oos_list)):
            errors.append(f'{where}: out-of-scope row {rid} is missing from top-level outOfScope')
    return stats


def md_cell(value):
    text = '' if value is None else str(value)
    return text.replace('|', '\\|').replace('\n', ' ')


def code_list(items):
    return ', '.join(f'`{item}`' for item in items) if items else 'none'


def fmt_rust(value):
    if isinstance(value, dict):
        parts = []
        for key in ['pureCore', 'runtime']:
            items = value.get(key) or []
            if items:
                parts.append(f'{key}: ' + ', '.join(f'`{item}`' for item in items))
        return '; '.join(parts) if parts else 'none'
    return str(value)


def fmt_js(value):
    if isinstance(value, dict):
        parts = []
        if value.get('commit'):
            parts.append(f"commit `{value['commit']}`")
        if value.get('paths'):
            parts.append('paths ' + ', '.join(f'`{item}`' for item in value['paths']))
        if value.get('symbols'):
            parts.append('symbols ' + ', '.join(f'`{item}`' for item in value['symbols']))
        return '; '.join(parts)
    return str(value)


def issue_link(value):
    if not value:
        return '-'
    match = re.search(r'/issues/([0-9]+)$', value)
    if match:
        return f'[#{match.group(1)}]({value})'
    return f'[issue]({value})'


def render_markdown(matrix):
    rows = [r for r in matrix.get('rows', []) if isinstance(r, dict)]
    domains = [d for d in matrix.get('domains', []) if isinstance(d, dict)]
    by_class = Counter(r.get('classification') for r in rows)
    lines = []
    def add(text=''):
        lines.append(text)
    add('# C4 Reference Model Coverage Matrix')
    add()
    add('> Generated from `coverage-matrix.json` by `verification/c4/check-coverage.py --write`. Do not hand-edit; `--check` fails when this file is out of sync.')
    add()
    add(f"Schema version: {matrix.get('schemaVersion')} - Generated: {matrix.get('generated')} - Registry: `{matrix.get('registry')}` - Matrix base commit: `{matrix.get('matrixCommitBase', 'n/a')}`")
    add()
    add(f"Scope: {matrix.get('scope', '')}")
    add()
    add('## Summary')
    add()
    oos_rows = [r for r in rows if r.get('inScope') is False]
    existing_count = sum(1 for r in rows if r.get('ruleId'))
    add(f'- Rows: **{len(rows)}**')
    add(f'- Registry rules mapped: **{existing_count}**')
    add(f"- Open-gap rows: **{by_class.get('open-gap', 0)}**")
    add(f"- Data-verified rows: **{by_class.get('data-verified', 0)}**")
    add(f'- Out-of-scope boundaries: **{len(oos_rows)}**')
    add(f"- Domains present: **{len([d for d in domains if d.get('id')])}/8**")
    add('- Unmapped rows: **0** (enforced by `check-coverage.py`)')
    add()
    add('### Rows by domain')
    add()
    add('| Domain | Name | Rows | Registry rules | Open-gap | Data-verified | Out-of-scope |')
    add('| --- | --- | --- | --- | --- | --- | --- |')
    for domain in domains:
        did = domain.get('id')
        drows = [r for r in rows if r.get('domain') == did]
        counts = Counter(r.get('classification') for r in drows)
        registry_count = sum(1 for r in drows if r.get('ruleId'))
        add(f"| {did} | {md_cell(domain.get('name'))} | {len(drows)} | {registry_count} | {counts.get('open-gap', 0)} | {counts.get('data-verified', 0)} | {counts.get('out-of-scope', 0)} |")
    add(f"| **Total** | | **{len(rows)}** | **{existing_count}** | **{by_class.get('open-gap', 0)}** | **{by_class.get('data-verified', 0)}** | **{by_class.get('out-of-scope', 0)}** |")
    add()
    add('### Rows by classification')
    add()
    add('| Classification | Rows | Definition |')
    add('| --- | --- | --- |')
    class_defs = matrix.get('statusDefinitions', {}).get('classification', {})
    for status in CLASSIFICATIONS:
        add(f"| `{status}` | {by_class.get(status, 0)} | {md_cell(class_defs.get(status, ''))} |")
    add()
    add('### Status vocabulary for Lean, refinement and gap fields')
    add()
    add('| Vocabulary | Status | Meaning |')
    add('| --- | --- | --- |')
    for key in ['leanStatus', 'refinementStatus', 'gapStatus']:
        section = matrix.get('statusDefinitions', {}).get(key, {})
        for status in VOCABULARY[key]:
            add(f"| {key} | `{status}` | {md_cell(section.get(status, ''))} |")
    add()
    add('## Out-of-scope boundaries')
    add()
    add('| Row | Domain | Area | Justification | Owner |')
    add('| --- | --- | --- | --- | --- |')
    for row in oos_rows:
        add(f"| `{row.get('rowId')}` | {row.get('domain')} | {md_cell(row.get('area'))} | {md_cell(row.get('outOfScopeReason'))} | {md_cell(row.get('owner'))} |")
    add()
    add('## Domains')
    add()
    for domain in domains:
        did = domain.get('id')
        drows = [r for r in rows if r.get('domain') == did]
        add()
        add(f"### {did} - {domain.get('name')}")
        add()
        add(f"Goal scope: {domain.get('goalScope')}")
        add()
        add('#### Area inventory')
        add()
        add('| Area | Rows |')
        add('| --- | --- |')
        for area in domain.get('areas', []):
            area_rows = [r for r in drows if r.get('area') == area]
            cells = ', '.join(f"`{r.get('rowId')}`" for r in area_rows) if area_rows else '**unmapped**'
            add(f'| {md_cell(area)} | {cells} |')
        add()
        add('#### Rows')
        add()
        add('| Row | Rule ID | Area | Classification | In scope | Lean | Refinement | Vectors | Gap | Owner | Issue |')
        add('| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |')
        for row in drows:
            rule_cell = f"`{row.get('ruleId')}`" if row.get('ruleId') else '-'
            vec_count = len(row.get('oracleVectors') or [])
            vec_cell = str(vec_count) if vec_count else '-'
            scope_cell = 'yes' if row.get('inScope') else 'no'
            add(f"| `{row.get('rowId')}` | {rule_cell} | {md_cell(row.get('area'))} | {row.get('classification')} | {scope_cell} | {row.get('leanStatus')} | {row.get('refinementStatus')} | {vec_cell} | {row.get('gapStatus')} | {md_cell(row.get('owner'))} | {issue_link(row.get('issue'))} |")
        add()
        add('#### Row details')
        add()
        for row in drows:
            add(f"##### `{row.get('rowId')}` - {row.get('title')}")
            add()
            if row.get('ruleId'):
                add(f"- Rule mapping: registry rule `{row.get('ruleId')}`")
            else:
                add('- Rule mapping: planned area or boundary (no registry rule yet)')
            add(f"- Area: {row.get('area')}")
            if row.get('inScope') is False:
                add(f"- In scope: no - {row.get('outOfScopeReason')}")
            else:
                add('- In scope: yes')
            add(f"- Formula: {row.get('formula')}")
            add(f"- Model: {row.get('model')}")
            add(f"- C4 authority: {row.get('c4Authority')}")
            add(f"- Semantic owner: {row.get('semanticOwner')}; row owner: {row.get('owner')}")
            citations = row.get('publicCitations') or []
            if citations:
                add(f'- Public citations: {code_list(citations)}')
            else:
                add(f"- Public citations: none - {row.get('citationRationale')}")
            lean_bits = []
            if row.get('leanSpecModule'):
                lean_bits.append(f"module `{row.get('leanSpecModule')}`")
            lean_bits.append(f"status `{row.get('leanStatus')}`")
            if row.get('leanTheorems'):
                lean_bits.append('theorems ' + code_list(row.get('leanTheorems')))
            add('- Lean: ' + '; '.join(lean_bits))
            ref_bits = [f"status `{row.get('refinementStatus')}`"]
            if row.get('refinementModule'):
                ref_bits.append(f"module `{row.get('refinementModule')}`")
            if row.get('refinementTheorems'):
                ref_bits.append('theorems ' + code_list(row.get('refinementTheorems')))
            add('- Refinement: ' + '; '.join(ref_bits))
            vectors = row.get('oracleVectors') or []
            if vectors:
                add(f'- Oracle vectors: {code_list(vectors)}')
            elif row.get('vectorRationale'):
                add(f"- Oracle vectors: none - {row.get('vectorRationale')}")
            else:
                add('- Oracle vectors: none')
            add(f"- Rust implementation: {fmt_rust(row.get('rustImpl'))}")
            add(f"- JS reference: {fmt_js(row.get('jsRef'))}")
            data_line = f"- Data audit: {row.get('dataAudit')}"
            evidence = row.get('dataEvidence')
            if evidence:
                data_line += ' Evidence: ' + code_list(evidence)
            add(data_line)
            gap_line = f"- Gap status: `{row.get('gapStatus')}`"
            if row.get('gapNotes'):
                gap_line += f" - {row.get('gapNotes')}"
            add(gap_line)
            if row.get('issue'):
                add(f'- Issue: {issue_link(row.get("issue"))}')
            else:
                add('- Issue: none')
            if row.get('crossDomains'):
                add(f"- Cross domains: {', '.join(row.get('crossDomains'))}")
            if row.get('plan'):
                add(f"- Plan: {row.get('plan')}")
            add()
    return '\n'.join(lines).rstrip() + '\n'


def validate_md_sync(matrix, errors):
    expected = render_markdown(matrix)
    if not MATRIX_MD_PATH.is_file():
        errors.append('coverage-matrix.md: file missing; run `python3 verification/c4/check-coverage.py --write` to regenerate')
        return
    actual = MATRIX_MD_PATH.read_text(encoding='utf-8')
    if actual == expected:
        return
    parsed_ids = set()
    in_row_table = False
    for line in actual.splitlines():
        if line.startswith('| Row | Rule ID |') or line.startswith('| Row | Domain |'):
            in_row_table = True
            continue
        if in_row_table:
            if line.startswith('| ---'):
                continue
            if not line.startswith('|'):
                in_row_table = False
                continue
            match = re.match(r'^\|\s*`([^`]+)`\s*\|', line)
            if match:
                parsed_ids.add(match.group(1))
    expected_ids = {row.get('rowId') for row in matrix.get('rows', []) if isinstance(row, dict) and is_text(row.get('rowId'))}
    detail = []
    missing = sorted(expected_ids - parsed_ids)
    extra = sorted(parsed_ids - expected_ids)
    if missing:
        detail.append(f'missing row ids in MD: {missing[:8]}' + (' ...' if len(missing) > 8 else ''))
    if extra:
        detail.append(f'extra row ids in MD: {extra[:8]}' + (' ...' if len(extra) > 8 else ''))
    if not detail:
        detail.append('tables, metrics or row details drifted')
    errors.append(f'coverage-matrix.md: out of sync with coverage-matrix.json ({"; ".join(detail)}); run `python3 verification/c4/check-coverage.py --write` to regenerate')


def scan_forbidden_text(errors, forbidden, path_label, text):
    for lineno, line in enumerate(text.splitlines(), 1):
        for pattern, label in forbidden:
            match = pattern.search(line)
            if match:
                errors.append(f'{path_label}:{lineno}: forbidden {label} ({match.group(0)!r})')


def scan_forbidden_matrix(errors, forbidden, md_text=None):
    scanned = 0
    for path in [MATRIX_PATH, MATRIX_MD_PATH]:
        if path == MATRIX_MD_PATH and md_text is not None:
            scan_forbidden_text(errors, forbidden, path.name, md_text)
            scanned += 1
            continue
        if not path.is_file():
            continue
        try:
            text = path.read_text(encoding='utf-8', errors='replace')
        except OSError as exc:
            errors.append(f'{path.name}: cannot read for forbidden-token scan: {exc}')
            continue
        scanned += 1
        scan_forbidden_text(errors, forbidden, path.name, text)
    return scanned


def main():
    parser = argparse.ArgumentParser(description='Validate the C4 coverage matrix, registry schema closure and status consistency.')
    group = parser.add_mutually_exclusive_group()
    group.add_argument('--check', action='store_true', help='validate without writing (default)')
    group.add_argument('--write', action='store_true', help='regenerate coverage-matrix.md from coverage-matrix.json, then validate')
    args = parser.parse_args()
    errors = []
    citations = load_json(CITATIONS_PATH, errors)
    registry = load_json(REGISTRY_PATH, errors)
    matrix = load_json(MATRIX_PATH, errors)
    citation_ids, recorded = validate_citations_root(citations, errors) if citations is not None else (set(), {})
    declarations = collect_lean_declarations(errors)
    registry_by_id = validate_registry(registry, citation_ids, recorded, declarations, errors) if registry is not None else {}
    stats = {'unmapped': 0, 'by_classification': Counter()}
    if matrix is not None:
        stats = validate_matrix(matrix, registry_by_id, citation_ids, recorded, declarations, errors)
    forbidden = load_citation_hygiene(errors)
    if args.write:
        scanned = 0
        if isinstance(matrix, dict) and not errors:
            generated_md = render_markdown(matrix)
            if forbidden:
                scanned = scan_forbidden_matrix(errors, forbidden, md_text=generated_md)
            if not errors:
                MATRIX_MD_PATH.write_text(generated_md, encoding='utf-8')
                validate_md_sync(matrix, errors)
    else:
        if isinstance(matrix, dict):
            validate_md_sync(matrix, errors)
        scanned = scan_forbidden_matrix(errors, forbidden) if forbidden else 0
    if errors:
        print(f'FAIL: {len(errors)} validation error(s):', file=sys.stderr)
        for error in errors:
            print(f'  - {error}', file=sys.stderr)
        return 1
    if matrix is None:
        return 1
    open_gap = stats.get('by_classification', Counter()).get('open-gap', 0)
    print(f"OK: {stats.get('rows', 0)} rows ({stats.get('existing', 0)} registry rules, {open_gap} open-gap, {stats.get('data_verified', 0)} data-verified, {stats.get('out_of_scope', 0)} out-of-scope), {len(DOMAIN_IDS)} domains, {stats.get('unmapped', 0)} unmapped, forbidden-token scan clean ({scanned} matrix files)")
    return 0


if __name__ == '__main__':
    sys.exit(main())