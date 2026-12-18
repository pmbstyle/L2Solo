#!/usr/bin/env python3
'''Validate the C4 coverage matrix, requirements catalog closure, hardening conventions, registry schema closure and status consistency.'''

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
REQUIREMENTS_PATH = HERE / 'coverage-requirements.json'
REQUIREMENTS_MD_PATH = HERE / 'coverage-requirements.md'

DOMAIN_IDS = ['D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'D8']
CLASSIFICATIONS = ['proven', 'refined', 'tested-only', 'modeled-invariant', 'data-verified', 'out-of-scope', 'open-gap']
LEAN_STATUSES = ['proven', 'proven-component', 'math-model', 'data-invariant', 'modeled-invariant', 'not-modeled', 'not-applicable']
REFINEMENT_STATUSES = ['proven', 'partial', 'runtime-equivalence', 'none', 'open', 'not-applicable']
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
DISCOVERY_SOURCE_ORDER = ['D1', 'D2', 'D3a', 'D3b', 'D4', 'D5', 'D6', 'D7']
DISCOVERY_SOURCE_COUNTS = {'D1': 35, 'D2': 40, 'D3a': 35, 'D3b': 35, 'D4': 45, 'D5': 20, 'D6': 54, 'D7': 34}
DISCOVERY_SOURCE_DOMAIN = {'D1': 'D1', 'D2': 'D2', 'D3a': 'D3', 'D3b': 'D3', 'D4': 'D4', 'D5': 'D5', 'D6': 'D6', 'D7': 'D7'}
EXPECTED_PROPOSAL_TOTAL = 298
EXPECTED_PROPOSAL_MAPPINGS = {'exact': 284, 'alias': 12, 'out-of-scope': 2}
EXPECTED_MERGE_HEADINGS = {'A1': ['hit.effect_land'], 'A2': ['magic.success_rate', 'magic.resist_outcome']}
EXPECTED_OOS_PROPOSALS = ['geodata.virtual_obstacles', 'prototype.bot_planner_wish_boundary']
EXPECTED_OOS_BOUNDARIES = [
    'D4.oos-bot-ai',
    'geodata.virtual_obstacles',
    'prototype.bot_planner_wish_boundary',
    'D6.oos-bot-clan-simulation',
    'D6.oos-event-timers-scripts',
    'D7.oos-full-quest-scripts',
    'D8.oos-network-protocols',
    'D8.oos-sqlite-persistence',
    'D8.oos-event-loop',
    'D8.oos-ui-localization',
    'D8.oos-anticheat-security',
    'D8.oos-performance',
]
EXPECTED_EXTRA_CATEGORIES = {'baseline-D1': 16, 'baseline-D3': 1, 'D8': 3}
EXPECTED_EXTRA_IDS = {
    'baseline-D1': [
        'exp.acquired_exp', 'exp.strong_type_reward', 'exp.level_gap_factor', 'exp.overhit_bonus',
        'exp.kill_pipeline_rounding', 'exp.party_bonus_table', 'exp.party_valid_cutoff', 'exp.party_shares',
        'death.exp_loss_brackets', 'death.quarter_penalty', 'death.level_interval_rounding',
        'death.lucky_protection', 'death.no_penalty_contexts', 'quest.reward_scaling',
        'resurrect.restore_percent', 'exp.experience_table',
    ],
    'baseline-D3': ['hit.night'],
    'D8': ['math.f64_rounding', 'rng.roll_semantics', 'data.c4_table_schema'],
}
EXPECTED_EXTRA_DOMAIN = {'baseline-D1': 'D1', 'baseline-D3': 'D3', 'D8': 'D8'}
EXPECTED_D8_REQUIREMENTS = {
    'authority-reference-divergences': {'kind': 'control', 'rowIds': ['D8.authority-divergences']},
    'citations-privacy-hygiene': {'kind': 'control', 'rowIds': ['D8.citations-privacy-hygiene']},
    'coverage-matrix-metrics': {'kind': 'control', 'rowIds': ['D8.coverage-matrix-metrics']},
    'f64-models': {'kind': 'rule', 'rowIds': ['math.f64_rounding']},
    'rng-roll-semantics': {'kind': 'rule', 'rowIds': ['rng.roll_semantics']},
    'table-schema-inventory': {'kind': 'rule', 'rowIds': ['data.c4_table_schema']},
    'data-audits': {'kind': 'rule', 'rowIds': ['data.c4_table_schema']},
    'out-of-scope-boundaries': {'kind': 'out-of-scope', 'rowIds': EXPECTED_OOS_BOUNDARIES},
}
D2_ALIAS_SOURCE = 'item.drop_restrictions_and_pet' + 'data'
D2_ALIAS_TARGET = 'item.drop_restrictions_and_pet_metadata'
NPC_DATA_PREFIX = 'npc' + 'data.'
D7_ALIAS_SUFFIXES = [
    'template_precedence', 'grand_boss_overlay', 'raid_entity_balance', 'strong_type_max_hp_mul',
    'skill_binding_integrity', 'skill_catalogue_composition', 'ai_type_assignment', 'quest_npc_availability',
    'spawn_catalogue_integrity', 'quest_content_bindings', 'dynamic_service_npcs',
]


DIVERGENCES_PATH = HERE / 'reference-divergences.json'
PROVEN_SCOPES = ['full', 'component', 'bounds']
KNOWN_RELATED_ISSUES = {191, 192, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311}
EXPECTED_DECISION_IDS = ['DEC-%d' % index for index in range(1, 30)]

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
    if full is not None and (not Path(rel).parts or Path(rel).parts[0] != 'formal'):
        errors.append(f'{where}: {label} must live under formal/: {rel}')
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
    '''Return (project dir, claimed module path parts) for a formal/.../<Module>.lean path.'''
    parts = Path(module_rel).parts
    if len(parts) < 3 or parts[0] != 'formal' or not parts[-1].endswith('.lean'):
        return None
    if parts[1] == 'aeneas':
        if len(parts) < 4:
            return None
        crate_dir = '/'.join(parts[:3])
        claimed_parts = list(parts[3:])
    else:
        crate_dir = '/'.join(parts[:2])
        claimed_parts = list(parts[2:])
    claimed_parts[-1] = claimed_parts[-1][:-len('.lean')]
    if not claimed_parts[-1]:
        return None
    return crate_dir, claimed_parts


def collect_lean_declarations(errors):
    declarations = {}
    root = REPO_ROOT / 'formal'
    if not root.is_dir():
        errors.append('formal/: directory missing; cannot validate Lean theorem evidence')
        return declarations
    for path in sorted(root.rglob('*.lean')):
        if '.lake' in path.parts:
            continue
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
        errors.append(f'{where}: {module_label} {module_rel!r} is not a Lean module path under formal/; cannot tie theorem evidence')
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
    if lean_status in {'proven', 'proven-component', 'math-model'}:
        if not is_text(lean_module):
            errors.append(f'{where}: leanStatus {lean_status} requires leanSpecModule')
        if not theorems:
            errors.append(f'{where}: leanStatus {lean_status} requires non-empty leanSpec.theorems')
        if lean_status == 'math-model' and not rule.get('oracleVectors'):
            errors.append(f'{where}: leanStatus math-model requires non-empty oracleVectors to pin f64/RNG behaviour')
    elif lean_status == 'data-invariant':
        if not is_text(lean_module):
            errors.append(f'{where}: leanStatus data-invariant requires leanSpecModule')
        if not theorems:
            errors.append(f'{where}: leanStatus data-invariant requires non-empty leanSpec.theorems')
        if not is_text(rule.get('dataAudit')):
            errors.append(f'{where}: leanStatus data-invariant requires non-empty dataAudit')
        evidence = rule.get('dataEvidence')
        if not isinstance(evidence, list) or not evidence:
            errors.append(f'{where}: leanStatus data-invariant requires non-empty dataEvidence')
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
    if refinement_status in {'proven', 'partial', 'runtime-equivalence'}:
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
    js_impl = rule.get('l2soloReferenceJs')
    if not isinstance(js_ref, dict):
        errors.append(f'{where}: jsRef must be an object')
    else:
        for label, ref in [('jsRef', js_ref), ('l2soloReferenceJs', js_impl)]:
            if not isinstance(ref, dict):
                errors.append(f'{where}: {label} must be an object')
                continue
            if not is_text(ref.get('commit')):
                errors.append(f'{where}: {label}.commit must be a non-empty string')
            for key in ['paths', 'symbols']:
                value = ref.get(key)
                if not isinstance(value, list) or not all(is_text(item) for item in value):
                    errors.append(f'{where}: {label}.{key} must be a list of non-empty strings')
        ref_js = js_impl if isinstance(js_impl, dict) else {}
        if js_ref.get('commit') != ref_js.get('commit'):
            errors.append(f'{where}: jsRef.commit differs from l2soloReferenceJs.commit')
        if sorted(js_ref.get('paths') or []) != sorted(ref_js.get('paths') or []):
            errors.append(f'{where}: jsRef.paths differ from l2soloReferenceJs.paths')
        if sorted(js_ref.get('symbols') or []) != sorted(ref_js.get('symbols') or []):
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
        if lean_status in {'proven', 'proven-component', 'math-model'}:
            if not is_text(lean_module) or not lean_theorems:
                errors.append(f'{rwhere}: leanStatus {lean_status} requires leanSpecModule and non-empty leanTheorems')
            if lean_status == 'math-model' and not vectors:
                errors.append(f'{rwhere}: leanStatus math-model requires non-empty oracleVectors to pin f64/RNG behaviour')
        elif lean_status == 'data-invariant':
            if not is_text(lean_module) or not lean_theorems:
                errors.append(f'{rwhere}: leanStatus data-invariant requires leanSpecModule and non-empty leanTheorems')
            if not is_text(row.get('dataAudit')):
                errors.append(f'{rwhere}: leanStatus data-invariant requires non-empty dataAudit')
            evidence = row.get('dataEvidence')
            if not isinstance(evidence, list) or not evidence:
                errors.append(f'{rwhere}: leanStatus data-invariant requires non-empty dataEvidence')
        elif lean_status in {'not-modeled', 'not-applicable'}:
            if lean_module is not None or lean_theorems:
                errors.append(f'{rwhere}: leanStatus {lean_status} requires null leanSpecModule and empty leanTheorems')
        elif lean_status == 'modeled-invariant':
            if not is_text(lean_module):
                errors.append(f'{rwhere}: leanStatus modeled-invariant requires leanSpecModule')
        if refinement_status in {'proven', 'partial', 'runtime-equivalence'}:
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


def parse_issue_number(value):
    if not isinstance(value, str):
        return None
    match = re.match(r'^https://github\.com/TON14/L2Solo/issues/([0-9]+)$', value)
    return int(match.group(1)) if match else None


def validate_related_issue_list(values, where, errors):
    if not isinstance(values, list) or not all(isinstance(item, int) and not isinstance(item, bool) and item > 0 for item in values):
        errors.append(f'{where}: relatedIssues must be a list of positive integer issue numbers')
        return None
    if len(values) != len(set(values)):
        errors.append(f'{where}: relatedIssues contains duplicates')
    return list(values)


def validate_decision_register(divergences, registry_by_id, errors):
    where = 'reference-divergences.json'
    decision_issues = set()
    if not isinstance(divergences, dict):
        errors.append(f'{where}: root must be an object')
        return decision_issues
    decisions = divergences.get('decisionRegister')
    if not isinstance(decisions, list) or not decisions:
        errors.append(f'{where}: missing non-empty decisionRegister list')
        return decision_issues
    seen_ids = set()
    for index, decision in enumerate(decisions):
        dwhere = f'{where} decisionRegister[{index}]'
        if not isinstance(decision, dict):
            errors.append(f'{dwhere}: must be an object')
            continue
        dec_id = decision.get('id')
        if not is_text(dec_id):
            errors.append(f'{dwhere}: id must be a non-empty string')
        elif dec_id in seen_ids:
            errors.append(f'{dwhere}: duplicate decision id {dec_id!r}')
        else:
            seen_ids.add(dec_id)
        for field in ['topic', 'status']:
            if not is_text(decision.get(field)):
                errors.append(f'{dwhere}: {field} must be a non-empty string')
        owner = decision.get('owner')
        if owner is not None and not is_text(owner):
            errors.append(f'{dwhere}: owner must be null or a non-empty string')
        issue = decision.get('issue')
        if issue is not None:
            check_issue(issue, dwhere, errors)
            number = parse_issue_number(issue)
            if number is not None:
                decision_issues.add(number)
        rules = decision.get('ruleIds')
        if not isinstance(rules, list) or not all(is_text(rule_id) for rule_id in rules):
            errors.append(f'{dwhere}: ruleIds must be a list of rule ids')
            continue
        if len(rules) != len(set(rules)):
            errors.append(f'{dwhere}: ruleIds contains duplicates')
        for rule_id in rules:
            if rule_id not in registry_by_id:
                errors.append(f'{dwhere}: ruleId {rule_id!r} does not exist in rule-registry.json')
    expected_ids = EXPECTED_DECISION_IDS
    if len(decisions) != len(expected_ids):
        errors.append(f'{where}: decisionRegister must contain {len(expected_ids)} entries (DEC-1..DEC-29), got {len(decisions)}')
    missing_decisions = [dec_id for dec_id in expected_ids if dec_id not in seen_ids]
    unexpected_decisions = sorted(dec_id for dec_id in seen_ids if dec_id not in expected_ids)
    if missing_decisions:
        errors.append(f'{where}: decisionRegister is missing expected id(s): {missing_decisions}')
    if unexpected_decisions:
        errors.append(f'{where}: decisionRegister has unexpected id(s): {unexpected_decisions}')
    divergences_list = divergences.get('divergences')
    if not isinstance(divergences_list, list):
        errors.append(f'{where}: missing divergences list')
        return decision_issues
    counts = divergences.get('counts')
    if not isinstance(counts, dict):
        errors.append(f'{where}: missing counts object')
        counts = {}
    for key in ['rules', 'rulesWithDivergences', 'divergences', 'byClassification']:
        if key not in counts:
            errors.append(f'{where}: counts is missing required key {key!r}')
    actual_rules = {entry.get('ruleId') for entry in divergences_list if isinstance(entry, dict) and is_text(entry.get('ruleId'))}
    expected_counts = {'rules': len(registry_by_id), 'rulesWithDivergences': len(actual_rules), 'divergences': len(divergences_list)}
    for key, actual in expected_counts.items():
        if key in counts and counts.get(key) != actual:
            errors.append(f'{where}: counts.{key} {counts.get(key)!r} does not match {actual}')
    by_class = counts.get('byClassification')
    if not isinstance(by_class, dict) or not by_class:
        errors.append(f'{where}: counts.byClassification must be a non-empty object')
    else:
        valid_by_class = True
        for label, value in by_class.items():
            if not is_text(label) or not isinstance(value, int) or isinstance(value, bool) or value < 0:
                errors.append(f'{where}: counts.byClassification entries must map non-empty labels to non-negative integers')
                valid_by_class = False
                break
        if valid_by_class:
            if sum(by_class.values()) != len(divergences_list):
                errors.append(f'{where}: counts.byClassification sums to {sum(by_class.values())}, expected {len(divergences_list)}')
            actual_by_class = Counter(entry.get('classification') for entry in divergences_list if isinstance(entry, dict))
            declared_by_class = {label: value for label, value in by_class.items() if value}
            actual_by_class = {label: value for label, value in actual_by_class.items() if value}
            if declared_by_class != actual_by_class:
                errors.append(f'{where}: counts.byClassification does not match the actual classification counts')
    seen_divergence_ids = set()
    for entry in divergences_list:
        if not isinstance(entry, dict):
            errors.append(f'{where}: divergences entries must be objects')
            continue
        div_id = entry.get('id')
        if not is_text(div_id):
            errors.append(f'{where}: divergence entry id must be a non-empty string')
        elif div_id in seen_divergence_ids:
            errors.append(f'{where}: duplicate divergence id {div_id!r}')
        else:
            seen_divergence_ids.add(div_id)
        check_issue(entry.get('issue'), f'{where} divergence {div_id!r}', errors)
        rule_id = entry.get('ruleId')
        if not is_text(rule_id):
            errors.append(f'{where}: divergence {div_id!r} ruleId must be a non-empty string')
        elif rule_id not in registry_by_id:
            errors.append(f'{where}: divergence {div_id!r} references unknown rule {rule_id!r}')
    return decision_issues

def validate_conventions(registry_by_id, matrix, divergences, errors):
    decision_issues = validate_decision_register(divergences, registry_by_id, errors)
    rows = []
    rows_by_rule = {}
    if isinstance(matrix, dict):
        for row in matrix.get('rows', []) or []:
            if isinstance(row, dict) and is_text(row.get('rowId')):
                rows.append(row)
                if is_text(row.get('ruleId')):
                    rows_by_rule.setdefault(row['ruleId'], []).append(row)
    primary_issues = set()
    for rule in registry_by_id.values():
        number = parse_issue_number(rule.get('issue'))
        if number is not None:
            primary_issues.add(number)
    for row in rows:
        number = parse_issue_number(row.get('issue'))
        if number is not None:
            primary_issues.add(number)
    allowed_related = primary_issues | decision_issues | KNOWN_RELATED_ISSUES

    def check_proven_scope(entry, where, classification, refinement_status=None):
        scope = entry.get('provenScope')
        if 'provenScope' in entry and scope not in PROVEN_SCOPES:
            errors.append(f'{where}: provenScope must be one of {PROVEN_SCOPES}, got {scope!r}')
        if classification in {'proven', 'refined'}:
            if scope not in PROVEN_SCOPES:
                errors.append(f'{where}: proven/refined rule/row requires provenScope in {PROVEN_SCOPES}')
        elif 'provenScope' in entry and refinement_status not in {'proven', 'runtime-equivalence'}:
            errors.append(f'{where}: provenScope is only allowed on proven/refined rules/rows or rules/rows with a proven/runtime-equivalence refinement (classification is {classification!r}, refinementStatus is {refinement_status!r})')

    def check_native_ref(entry, where):
        if 'nativeRef' not in entry:
            return
        mappings = entry.get('nativeRef')
        if not isinstance(mappings, list) or not mappings:
            errors.append(f'{where}: nativeRef must be a non-empty list when present')
            return
        seen_symbols = set()
        js_ref = entry.get('jsRef') if isinstance(entry.get('jsRef'), dict) else {}
        js_symbols = set(item for item in (js_ref.get('symbols') or []) if isinstance(item, str))
        for index, mapping in enumerate(mappings):
            nwhere = f'{where} nativeRef[{index}]'
            if not isinstance(mapping, dict):
                errors.append(f'{nwhere}: must be an object')
                continue
            for key in ['symbol', 'referenceJs', 'rust', 'note']:
                if key not in mapping:
                    errors.append(f'{nwhere}: missing {key}')
            symbol = mapping.get('symbol')
            if not is_text(symbol):
                errors.append(f'{nwhere}: symbol must be a non-empty string')
            elif symbol in seen_symbols:
                errors.append(f'{nwhere}: duplicate nativeRef symbol {symbol!r} on the same entry')
            else:
                seen_symbols.add(symbol)
                if symbol in js_symbols:
                    errors.append(f'{nwhere}: nativeRef symbol {symbol!r} must not also appear in jsRef.symbols; nativeRef is for native-only/conceptual helpers')
            if not is_text(mapping.get('note')):
                errors.append(f'{nwhere}: note must be a non-empty string')
            reference = mapping.get('referenceJs')
            rust = mapping.get('rust')
            if reference is not None and not is_text(reference):
                errors.append(f'{nwhere}: referenceJs must be null or a non-empty string')
            if rust is not None and not is_text(rust):
                errors.append(f'{nwhere}: rust must be null or a non-empty string')
            if not is_text(reference) and not is_text(rust):
                errors.append(f'{nwhere}: nativeRef mapping must provide at least one of referenceJs or rust')
            if is_text(rust):
                if '::' not in rust:
                    errors.append(f'{nwhere}: rust must use path::symbol syntax, got {rust!r}')
                else:
                    rel, symbol_name = rust.split('::', 1)
                    if not symbol_name:
                        errors.append(f'{nwhere}: rust symbol is empty in {rust!r}')
                    else:
                        if not rel.startswith('crates/') or not rel.endswith('.rs'):
                            errors.append(f'{nwhere}: nativeRef rust path must be a .rs file under crates/, got {rel!r}')
                        else:
                            full = resolve_repo_file(rel, nwhere, 'nativeRef rust path', errors)
                            if full is not None:
                                try:
                                    source = full.read_text(encoding='utf-8', errors='replace')
                                except OSError as exc:
                                    errors.append(f'{nwhere}: cannot read {rel}: {exc}')
                                else:
                                    pattern = r'(?<![A-Za-z0-9_])' + re.escape(symbol_name) + r'(?![A-Za-z0-9_])'
                                    if not re.search(pattern, source):
                                        errors.append(f'{nwhere}: nativeRef rust symbol {symbol_name!r} not found as an identifier in {rel}')

    def check_related_issues(entry, where, own_issue):
        if 'relatedIssues' not in entry:
            return
        values = validate_related_issue_list(entry.get('relatedIssues'), f'{where} relatedIssues', errors)
        if values is None:
            return
        for number in values:
            if own_issue is not None and number == own_issue:
                errors.append(f'{where}: relatedIssues must not repeat the primary issue number {number}')
            if number not in allowed_related:
                errors.append(f'{where}: relatedIssues issue {number} is not a known primary, decision-register or documented C4 issue')

    def check_related_rules(entry, where, owner_rule_id):
        if 'relatedRules' not in entry:
            return
        if owner_rule_id is None:
            errors.append(f'{where}: relatedRules is only allowed on rules and rule rows; non-rule rows have no rule id to cross-link')
        values = entry.get('relatedRules')
        if not isinstance(values, list) or not values or not all(is_text(target) for target in values):
            errors.append(f'{where}: relatedRules must be a non-empty list of rule ids')
            return
        if len(values) != len(set(values)):
            errors.append(f'{where}: relatedRules contains duplicates')
        for target in values:
            if owner_rule_id is not None and target == owner_rule_id:
                errors.append(f'{where}: relatedRules must not reference itself')
            if target not in registry_by_id:
                errors.append(f'{where}: relatedRules target {target!r} does not exist in rule-registry.json')

    def check_plan(entry, where, classification, gap_status, in_scope, issue):
        plan_present = is_text(entry.get('plan'))
        if 'plan' in entry and entry.get('plan') is not None and not isinstance(entry.get('plan'), str):
            errors.append(f'{where}: plan must be a string when present')
        if classification == 'open-gap' and not plan_present:
            errors.append(f'{where}: open-gap entry requires a non-empty plan')
        if in_scope is not False and gap_status in ('partial', 'open') and issue is None and not plan_present:
            errors.append(f'{where}: gapStatus {gap_status!r} requires a primary issue or a non-empty plan')

    def check_data_evidence(entry, where, classification):
        if 'dataEvidence' not in entry:
            if classification == 'data-verified':
                errors.append(f'{where}: data-verified entry requires non-empty dataEvidence')
            return
        evidence = entry.get('dataEvidence')
        if not isinstance(evidence, list) or not evidence:
            errors.append(f'{where}: dataEvidence must be a non-empty list when present')
            return
        if not all(is_text(rel) for rel in evidence):
            errors.append(f'{where}: dataEvidence entries must be non-empty repo-relative paths')
            return
        if len(evidence) != len(set(evidence)):
            errors.append(f'{where}: dataEvidence contains duplicates')
        for rel in evidence:
            resolve_repo_file(rel, where, 'dataEvidence', errors)

    sync_fields = ['provenScope', 'nativeRef', 'relatedIssues', 'relatedRules', 'plan']
    for rule_id, rule in registry_by_id.items():
        where = f'rule-registry.json rule {rule_id}'
        classification = rule.get('classification')
        check_proven_scope(rule, where, classification, rule.get('refinementStatus'))
        check_native_ref(rule, where)
        check_related_issues(rule, where, parse_issue_number(rule.get('issue')))
        check_related_rules(rule, where, rule_id)
        check_plan(rule, where, classification, rule.get('gapStatus'), rule.get('inScope'), rule.get('issue'))
        check_data_evidence(rule, where, classification)
        for row in rows_by_rule.get(rule_id, []):
            row_id = row.get('rowId')
            rwhere = f'coverage-matrix.json row {row_id}'
            for field in sync_fields:
                if row.get(field) != rule.get(field):
                    errors.append(f'{rwhere}: {field} differs from registry rule {rule_id}: matrix={row.get(field)!r} registry={rule.get(field)!r}')
            if 'dataEvidence' in rule and row.get('dataEvidence') != rule.get('dataEvidence'):
                errors.append(f'{rwhere}: dataEvidence differs from registry rule {rule_id}: matrix={row.get("dataEvidence")!r} registry={rule.get("dataEvidence")!r}')
    for rule_id, rule in registry_by_id.items():
        for target in rule.get('relatedRules') or []:
            if is_text(target) and target in registry_by_id and target != rule_id:
                if rule_id not in (registry_by_id[target].get('relatedRules') or []):
                    errors.append(f'rule-registry.json rule {rule_id}: relatedRules link to {target!r} is not mutual ({target} must list {rule_id} too)')
    for row in rows:
        row_id = row.get('rowId')
        rwhere = f'coverage-matrix.json row {row_id}'
        classification = row.get('classification')
        check_proven_scope(row, rwhere, classification, row.get('refinementStatus'))
        check_native_ref(row, rwhere)
        check_related_issues(row, rwhere, parse_issue_number(row.get('issue')))
        check_related_rules(row, rwhere, row.get('ruleId') if is_text(row.get('ruleId')) else None)
        check_plan(row, rwhere, classification, row.get('gapStatus'), row.get('inScope'), row.get('issue'))
        check_data_evidence(row, rwhere, classification)


def expected_alias_map():
    mapping = {D2_ALIAS_SOURCE: D2_ALIAS_TARGET}
    for suffix in D7_ALIAS_SUFFIXES:
        mapping[NPC_DATA_PREFIX + suffix] = 'npc.' + suffix
    return mapping


def resolve_requirements_id(entry, where, errors, forbidden):
    has_id = 'id' in entry
    has_parts = 'idParts' in entry
    if has_id == has_parts:
        errors.append(f'{where}: must define exactly one of id or idParts')
        return None
    if has_id:
        value = entry.get('id')
        if not is_text(value):
            errors.append(f'{where}: id must be a non-empty string')
            return None
        if forbidden and any(pattern.search(value) for pattern, _ in forbidden):
            errors.append(f'{where}: id {value!r} contains a scanner-forbidden token; encode it as idParts')
            return None
        return value
    parts = entry.get('idParts')
    if not isinstance(parts, list) or len(parts) < 2 or not all(is_text(part) for part in parts):
        errors.append(f'{where}: idParts must be a list of at least two non-empty strings')
        return None
    joined = ''.join(parts)
    if forbidden and not any(pattern.search(joined) for pattern, _ in forbidden):
        errors.append(f'{where}: idParts is reserved for scanner-forbidden tokens; use plain id {joined!r}')
    return joined


def has_rule_row_evidence(rule, row, where, errors):
    rule_id = rule.get('id')
    row_id = row.get('rowId')
    ok = True
    if not (isinstance(rule.get('oracleVectors'), list) and rule.get('oracleVectors')):
        errors.append(f'{where}: target rule {rule_id!r} has no oracle vector evidence')
        ok = False
    if not (isinstance(rule.get('citationIds'), list) and rule.get('citationIds')):
        errors.append(f'{where}: target rule {rule_id!r} has no public citation evidence')
        ok = False
    if not (isinstance(row.get('oracleVectors'), list) and row.get('oracleVectors')):
        errors.append(f'{where}: target row {row_id!r} has no oracle vector evidence')
        ok = False
    if not (isinstance(row.get('publicCitations'), list) and row.get('publicCitations')):
        errors.append(f'{where}: target row {row_id!r} has no public citation evidence')
        ok = False
    return ok


def validate_requirements(requirements, registry_by_id, matrix, forbidden, errors):
    stats = {'proposals': 0, 'exact': 0, 'alias': 0, 'out_of_scope': 0, 'merge_headings': 0, 'merge_targets': 0,
             'extras': 0, 'extra_counts': {}, 'd8_requirements': 0, 'oos_boundaries': 0, 'rules_accounted': 0}
    where = 'coverage-requirements.json'
    if not isinstance(requirements, dict):
        errors.append(f'{where}: root must be an object')
        return stats
    matrix = matrix if isinstance(matrix, dict) else {}
    required_top = ['schemaVersion', 'title', 'description', 'matrix', 'registry', 'discoverySources', 'proposals',
                    'mergeHeadings', 'outOfScopeBoundaries', 'extras', 'd8Requirements']
    for key in required_top:
        if key not in requirements:
            errors.append(f'{where}: missing top-level field {key}')
    if requirements.get('schemaVersion') != 1:
        errors.append(f'{where}: schemaVersion must be 1, got {requirements.get("schemaVersion")!r}')
    if requirements.get('matrix') != 'coverage-matrix.json':
        errors.append(f'{where}: matrix must be coverage-matrix.json')
    if requirements.get('registry') != 'rule-registry.json':
        errors.append(f'{where}: registry must be rule-registry.json')
    if not is_text(requirements.get('title')):
        errors.append(f'{where}: title must be a non-empty string')
    if not is_text(requirements.get('description')):
        errors.append(f'{where}: description must be a non-empty string')
    rows_by_id = {}
    rows_by_rule = {}
    for row in matrix.get('rows', []) or []:
        if not isinstance(row, dict) or not is_text(row.get('rowId')):
            continue
        rows_by_id[row['rowId']] = row
        if is_text(row.get('ruleId')):
            rows_by_rule.setdefault(row['ruleId'], []).append(row['rowId'])
    matrix_oos = matrix.get('outOfScope') if isinstance(matrix.get('outOfScope'), list) else []

    def check_in_scope_target(target, expected_domain, label):
        if not is_text(target):
            errors.append(f'{label}: target must be a non-empty string')
            return False
        rule = registry_by_id.get(target)
        if rule is None:
            errors.append(f'{label}: target {target!r} is not a registered rule')
            return False
        row_ids = rows_by_rule.get(target, [])
        if not row_ids:
            errors.append(f'{label}: target rule {target!r} has no coverage-matrix row')
            return False
        if len(row_ids) > 1:
            errors.append(f'{label}: target rule {target!r} has {len(row_ids)} coverage-matrix rows: {row_ids}')
        ok = True
        rule_domain = rule.get('domain')
        if rule_domain != expected_domain:
            errors.append(f'{label}: target rule {target!r} has domain {rule_domain!r}, expected {expected_domain!r} from its catalog source')
            ok = False
        for row_id in row_ids:
            row = rows_by_id.get(row_id)
            if row is None:
                errors.append(f'{label}: coverage-matrix row {row_id!r} missing for target {target!r}')
                ok = False
                continue
            row_domain = row.get('domain')
            if row_domain != expected_domain:
                errors.append(f'{label}: target row {row_id!r} has domain {row_domain!r}, expected {expected_domain!r} from its catalog source')
                ok = False
            row_rule = row.get('ruleId')
            if row_rule != target:
                errors.append(f'{label}: coverage-matrix row {row_id!r} ruleId is {row_rule!r}, expected {target!r}')
                ok = False
            if row.get('inScope') is not True:
                errors.append(f'{label}: target {target!r} row {row_id!r} must have inScope: true')
                ok = False
            if row.get('classification') == 'out-of-scope':
                errors.append(f'{label}: target {target!r} is classified out-of-scope; map it as out-of-scope instead')
                ok = False
            ok = has_rule_row_evidence(rule, row, label, errors) and ok
        return ok

    def check_oos_row(row_id, expected_domain, label):
        if not is_text(row_id):
            errors.append(f'{label}: rowId must be a non-empty string')
            return False
        row = rows_by_id.get(row_id)
        if row is None:
            errors.append(f'{label}: out-of-scope row {row_id!r} does not exist in coverage-matrix.json')
            return False
        ok = True
        if row.get('inScope') is not False:
            errors.append(f'{label}: out-of-scope row {row_id!r} must have inScope: false, got {row.get("inScope")!r}')
            ok = False
        row_class = row.get('classification')
        if row_class != 'out-of-scope':
            errors.append(f'{label}: out-of-scope row {row_id!r} must have classification out-of-scope, got {row_class!r}')
            ok = False
        row_rule = row.get('ruleId')
        if row_rule is not None:
            errors.append(f'{label}: out-of-scope row {row_id!r} must not map to a registry rule, got ruleId {row_rule!r}')
            ok = False
        if not is_text(row.get('outOfScopeReason')):
            errors.append(f'{label}: out-of-scope row {row_id!r} requires a non-empty outOfScopeReason')
            ok = False
        row_domain = row.get('domain')
        if expected_domain and row_domain != expected_domain:
            errors.append(f'{label}: out-of-scope row {row_id!r} has domain {row_domain!r}, expected {expected_domain!r}')
            ok = False
        return ok

    raw_sources = requirements.get('discoverySources')
    if not isinstance(raw_sources, list):
        errors.append(f'{where}: discoverySources must be a list')
        raw_sources = []
    seen_sources = []
    for index, source in enumerate(raw_sources):
        swhere = f'{where} discoverySources[{index}]'
        if not isinstance(source, dict):
            errors.append(f'{swhere}: must be an object')
            continue
        sid = source.get('id')
        if sid not in DISCOVERY_SOURCE_ORDER:
            errors.append(f'{swhere}: unknown discovery source {sid!r}; expected one of {DISCOVERY_SOURCE_ORDER}')
            continue
        if sid in seen_sources:
            errors.append(f'{swhere}: duplicate discovery source {sid!r}')
        seen_sources.append(sid)
        expected_count = DISCOVERY_SOURCE_COUNTS[sid]
        source_count = source.get('count')
        if source_count != expected_count:
            errors.append(f'{swhere}: source {sid} count must be {expected_count}, got {source_count!r}')
        source_domain = source.get('domain')
        if source_domain != DISCOVERY_SOURCE_DOMAIN[sid]:
            errors.append(f'{swhere}: source {sid} domain must be {DISCOVERY_SOURCE_DOMAIN[sid]}, got {source_domain!r}')
        if not is_text(source.get('report')):
            errors.append(f'{swhere}: report must be a non-empty string')
    if seen_sources != DISCOVERY_SOURCE_ORDER:
        errors.append(f'{where}: discoverySources must list {DISCOVERY_SOURCE_ORDER} in order, got {seen_sources!r}')

    raw_proposals = requirements.get('proposals')
    if not isinstance(raw_proposals, list):
        errors.append(f'{where}: proposals must be a list')
        raw_proposals = []
    stats['proposals'] = len(raw_proposals)
    proposal_by_key = {}
    proposal_ids = set()
    source_counts = Counter()
    mapping_counts = Counter()
    alias_targets = {}
    mapped_targets = set()
    for index, entry in enumerate(raw_proposals):
        pwhere = f'{where} proposals[{index}]'
        if not isinstance(entry, dict):
            errors.append(f'{pwhere}: must be an object')
            continue
        source = entry.get('source')
        if source not in DISCOVERY_SOURCE_DOMAIN:
            errors.append(f'{pwhere}: source {source!r} is not one of {DISCOVERY_SOURCE_ORDER}')
            continue
        pwhere = f'{where} proposals[{index}] {source}'
        source_id = resolve_requirements_id(entry, pwhere, errors, forbidden)
        if source_id is None:
            continue
        if source_id in proposal_ids:
            errors.append(f'{pwhere}: duplicate proposed id {source_id!r} (ids must be unique across sources)')
        proposal_ids.add(source_id)
        proposal_by_key[(source, source_id)] = entry
        source_counts[source] += 1
        mapping = entry.get('mapping')
        if mapping not in EXPECTED_PROPOSAL_MAPPINGS:
            errors.append(f'{pwhere}: mapping must be one of {sorted(EXPECTED_PROPOSAL_MAPPINGS)}, got {mapping!r}')
            continue
        mapping_counts[mapping] += 1
        domain = DISCOVERY_SOURCE_DOMAIN[source]
        if mapping == 'exact':
            if 'target' in entry or 'rowId' in entry:
                errors.append(f'{pwhere}: exact mapping must not define target or rowId')
            mapped_targets.add(source_id)
            check_in_scope_target(source_id, domain, pwhere)
        elif mapping == 'alias':
            if 'rowId' in entry:
                errors.append(f'{pwhere}: alias mapping must not define rowId')
            target = entry.get('target')
            if not is_text(target):
                errors.append(f'{pwhere}: alias mapping requires a non-empty target')
                continue
            if target == source_id:
                errors.append(f'{pwhere}: alias target must differ from the source id')
            expected_target = expected_alias_map().get(source_id)
            if expected_target != target:
                errors.append(f'{pwhere}: alias {source_id!r} must target {expected_target!r}, got {target!r}')
            if source_id in alias_targets:
                errors.append(f'{pwhere}: duplicate alias source {source_id!r}')
            alias_targets[source_id] = target
            mapped_targets.add(target)
            check_in_scope_target(target, domain, pwhere)
        else:
            if 'target' in entry:
                errors.append(f'{pwhere}: out-of-scope mapping must not define target')
            row_id = entry.get('rowId')
            if row_id != source_id:
                errors.append(f'{pwhere}: out-of-scope proposal must map to its own row ({source_id!r}), got {row_id!r}')
            if source_id not in EXPECTED_OOS_PROPOSALS:
                errors.append(f'{pwhere}: {source_id!r} is not a documented out-of-scope proposal')
            check_oos_row(row_id, domain, pwhere)
    for source in DISCOVERY_SOURCE_ORDER:
        actual = source_counts.get(source, 0)
        expected_count = DISCOVERY_SOURCE_COUNTS[source]
        if actual != expected_count:
            errors.append(f'{where}: source {source} has {actual} proposals, expected {expected_count}')
    if stats['proposals'] != EXPECTED_PROPOSAL_TOTAL:
        errors.append(f'{where}: proposals must contain {EXPECTED_PROPOSAL_TOTAL} entries, got {stats["proposals"]}')
    for mapping, expected in EXPECTED_PROPOSAL_MAPPINGS.items():
        actual = mapping_counts.get(mapping, 0)
        if actual != expected:
            errors.append(f'{where}: expected {expected} {mapping} proposal(s), got {actual}')
    stats['exact'] = mapping_counts.get('exact', 0)
    stats['alias'] = mapping_counts.get('alias', 0)
    stats['out_of_scope'] = mapping_counts.get('out-of-scope', 0)
    expected_aliases = expected_alias_map()
    missing_aliases = sorted(set(expected_aliases) - set(alias_targets))
    unexpected_aliases = sorted(set(alias_targets) - set(expected_aliases))
    if missing_aliases:
        errors.append(f'{where}: missing documented alias source(s): {missing_aliases}')
    if unexpected_aliases:
        errors.append(f'{where}: undocumented alias source(s): {unexpected_aliases}')
    for source_id, target in alias_targets.items():
        if target in proposal_ids:
            errors.append(f'{where}: alias target {target!r} must not also be a proposed id')
    actual_oos_proposals = {sid for (source, sid), entry in proposal_by_key.items() if entry.get('mapping') == 'out-of-scope'}
    if actual_oos_proposals != set(EXPECTED_OOS_PROPOSALS):
        errors.append(f'{where}: out-of-scope proposals must be {EXPECTED_OOS_PROPOSALS}, got {sorted(actual_oos_proposals)}')

    raw_merges = requirements.get('mergeHeadings')
    if not isinstance(raw_merges, list):
        errors.append(f'{where}: mergeHeadings must be a list')
        raw_merges = []
    seen_merges = {}
    for index, entry in enumerate(raw_merges):
        mwhere = f'{where} mergeHeadings[{index}]'
        if not isinstance(entry, dict):
            errors.append(f'{mwhere}: must be an object')
            continue
        reference = entry.get('reference')
        if reference not in EXPECTED_MERGE_HEADINGS:
            errors.append(f'{mwhere}: unknown merge reference {reference!r}; expected one of {sorted(EXPECTED_MERGE_HEADINGS)}')
            continue
        if reference in seen_merges:
            errors.append(f'{mwhere}: duplicate merge reference {reference!r}')
        merge_source = entry.get('source')
        if merge_source != 'D3b':
            errors.append(f'{mwhere}: merge heading must come from the D3b list, got source {merge_source!r}')
        heading = entry.get('heading')
        if heading != 'D3a':
            errors.append(f'{mwhere}: merge heading marker must be D3a, got {heading!r}')
        targets = entry.get('targets')
        if not isinstance(targets, list) or not targets or not all(is_text(target) for target in targets):
            errors.append(f'{mwhere}: targets must be a non-empty list of rule ids')
            continue
        expected_targets = EXPECTED_MERGE_HEADINGS[reference]
        if sorted(targets) != sorted(expected_targets):
            errors.append(f'{mwhere}: merge {reference} targets must be {expected_targets}, got {targets}')
        for target in targets:
            proposal = proposal_by_key.get(('D3a', target))
            if proposal is None or proposal.get('mapping') != 'exact':
                errors.append(f'{mwhere}: merge target {target!r} must be an exact D3a proposal')
            check_in_scope_target(target, 'D3', f'{mwhere} target {target}')
        seen_merges.setdefault(reference, targets)
    missing_merges = sorted(set(EXPECTED_MERGE_HEADINGS) - set(seen_merges))
    unexpected_merges = sorted(set(seen_merges) - set(EXPECTED_MERGE_HEADINGS))
    if missing_merges:
        errors.append(f'{where}: missing merge heading(s): {missing_merges}')
    if unexpected_merges:
        errors.append(f'{where}: undocumented merge heading(s): {unexpected_merges}')
    stats['merge_headings'] = len(seen_merges)
    stats['merge_targets'] = sum(len(targets) for targets in seen_merges.values())

    raw_boundaries = requirements.get('outOfScopeBoundaries')
    if not isinstance(raw_boundaries, list):
        errors.append(f'{where}: outOfScopeBoundaries must be a list')
        raw_boundaries = []
    catalog_oos = {}
    for index, entry in enumerate(raw_boundaries):
        bwhere = f'{where} outOfScopeBoundaries[{index}]'
        if not isinstance(entry, dict):
            errors.append(f'{bwhere}: must be an object')
            continue
        row_id = entry.get('rowId')
        if not is_text(row_id):
            errors.append(f'{bwhere}: rowId must be a non-empty string')
            continue
        if row_id in catalog_oos:
            errors.append(f'{bwhere}: duplicate out-of-scope row {row_id!r}')
        catalog_oos[row_id] = entry
        row = rows_by_id.get(row_id)
        domain = row.get('domain') if isinstance(row, dict) else None
        entry_domain = entry.get('domain')
        if entry_domain != domain:
            errors.append(f'{bwhere}: domain must match coverage-matrix row {row_id!r} ({domain!r}), got {entry_domain!r}')
        source_kind = entry.get('source')
        if source_kind not in ('proposal', 'boundary'):
            errors.append(f'{bwhere}: source must be proposal or boundary, got {source_kind!r}')
        elif row_id in EXPECTED_OOS_PROPOSALS and source_kind != 'proposal':
            errors.append(f'{bwhere}: out-of-scope proposal {row_id!r} must have source proposal')
        elif source_kind == 'proposal' and row_id not in EXPECTED_OOS_PROPOSALS:
            errors.append(f'{bwhere}: undocumented out-of-scope proposal row {row_id!r}')
        check_oos_row(row_id, domain, bwhere)
    expected_oos = set(EXPECTED_OOS_BOUNDARIES)
    missing_oos = sorted(expected_oos - set(catalog_oos))
    unexpected_oos = sorted(set(catalog_oos) - expected_oos)
    if missing_oos:
        errors.append(f'{where}: missing out-of-scope boundary(ies): {missing_oos}')
    if unexpected_oos:
        errors.append(f'{where}: undocumented out-of-scope boundary(ies): {unexpected_oos}')
    matrix_oos_set = set(matrix_oos)
    if matrix_oos_set != expected_oos:
        errors.append(f'{where}: coverage-matrix outOfScope must equal the 12 documented boundaries; missing {sorted(expected_oos - matrix_oos_set)}, extra {sorted(matrix_oos_set - expected_oos)}')
    stats['oos_boundaries'] = len(catalog_oos)

    raw_extras = requirements.get('extras')
    if not isinstance(raw_extras, list):
        errors.append(f'{where}: extras must be a list')
        raw_extras = []
    extras_seen = {category: [] for category in EXPECTED_EXTRA_CATEGORIES}
    extra_ids = set()
    for index, entry in enumerate(raw_extras):
        ewhere = f'{where} extras[{index}]'
        if not isinstance(entry, dict):
            errors.append(f'{ewhere}: must be an object')
            continue
        category = entry.get('category')
        if category not in EXPECTED_EXTRA_CATEGORIES:
            errors.append(f'{ewhere}: unknown extra category {category!r}; expected one of {sorted(EXPECTED_EXTRA_CATEGORIES)}')
            continue
        ewhere = f'{where} extras[{index}] {category}'
        extra_id = resolve_requirements_id(entry, ewhere, errors, forbidden)
        if extra_id is None:
            continue
        if extra_id in extra_ids:
            errors.append(f'{ewhere}: duplicate extra rule {extra_id!r}')
        extra_ids.add(extra_id)
        extras_seen[category].append(extra_id)
        expected_domain = EXPECTED_EXTRA_DOMAIN[category]
        entry_domain = entry.get('domain')
        if entry_domain != expected_domain:
            errors.append(f'{ewhere}: domain must be {expected_domain} for category {category}, got {entry_domain!r}')
        if extra_id in proposal_ids:
            errors.append(f'{ewhere}: extra {extra_id!r} is also a proposed id')
        if extra_id in set(alias_targets.values()):
            errors.append(f'{ewhere}: extra {extra_id!r} is also an alias target')
        check_in_scope_target(extra_id, expected_domain, ewhere)
    for category, expected_ids in EXPECTED_EXTRA_IDS.items():
        actual = extras_seen.get(category, [])
        missing = sorted(set(expected_ids) - set(actual))
        unexpected = sorted(set(actual) - set(expected_ids))
        if missing:
            errors.append(f'{where}: missing documented {category} extra(s): {missing}')
        if unexpected:
            errors.append(f'{where}: undocumented {category} extra(s): {unexpected}')
        expected_count = EXPECTED_EXTRA_CATEGORIES[category]
        if len(actual) != expected_count:
            errors.append(f'{where}: {category} extras must contain {expected_count} entries, got {len(actual)}')
    expected_extra_total = sum(EXPECTED_EXTRA_CATEGORIES.values())
    if len(raw_extras) != expected_extra_total:
        errors.append(f'{where}: extras must contain {expected_extra_total} entries, got {len(raw_extras)}')
    stats['extras'] = len(extra_ids)
    stats['extra_counts'] = {category: len(ids) for category, ids in extras_seen.items()}

    accounted = mapped_targets | extra_ids
    in_scope_rules = {rid for rid, rule in registry_by_id.items() if rule.get('inScope') is True}
    missing_rules = sorted(in_scope_rules - accounted)
    stale_targets = sorted(accounted - in_scope_rules)
    if missing_rules:
        errors.append(f'{where}: in-scope registry rules not accounted for by proposals, aliases or documented extras: {missing_rules}')
    if stale_targets:
        errors.append(f'{where}: catalog targets that are not in-scope registry rules: {stale_targets}')
    if len(mapped_targets) != stats['exact'] + stats['alias']:
        errors.append(f'{where}: duplicate rule targets across exact/alias mappings')
    stats['rules_accounted'] = len(accounted & in_scope_rules)

    raw_d8 = requirements.get('d8Requirements')
    if not isinstance(raw_d8, list):
        errors.append(f'{where}: d8Requirements must be a list')
        raw_d8 = []
    req_by_id = {}
    for index, entry in enumerate(raw_d8):
        rwhere = f'{where} d8Requirements[{index}]'
        if not isinstance(entry, dict):
            errors.append(f'{rwhere}: must be an object')
            continue
        req_id = entry.get('id')
        if req_id not in EXPECTED_D8_REQUIREMENTS:
            errors.append(f'{rwhere}: unknown D8 requirement {req_id!r}; expected one of {sorted(EXPECTED_D8_REQUIREMENTS)}')
            continue
        if req_id in req_by_id:
            errors.append(f'{rwhere}: duplicate D8 requirement {req_id!r}')
        req_by_id[req_id] = entry
        rwhere = f'{where} d8Requirements[{index}] {req_id}'
        expected = EXPECTED_D8_REQUIREMENTS[req_id]
        kind = expected['kind']
        entry_kind = entry.get('kind')
        if entry_kind != kind:
            errors.append(f'{rwhere}: kind must be {kind!r}, got {entry_kind!r}')
        if not is_text(entry.get('title')):
            errors.append(f'{rwhere}: title must be a non-empty string')
        targets = entry.get('rowIds')
        if not isinstance(targets, list) or not targets or not all(is_text(target) for target in targets):
            errors.append(f'{rwhere}: rowIds must be a non-empty list of matrix row ids')
            targets = []
        if len(targets) != len(set(targets)):
            errors.append(f'{rwhere}: rowIds contains duplicates')
        expected_rows = expected['rowIds']
        if sorted(targets) != sorted(expected_rows):
            errors.append(f'{rwhere}: requirement {req_id} must map to rows {expected_rows}, got {targets}')
        for row_id in targets:
            row = rows_by_id.get(row_id)
            if row is None:
                errors.append(f'{rwhere}: mapped row {row_id!r} does not exist in coverage-matrix.json')
                continue
            if kind == 'control':
                if row.get('inScope') is not True:
                    errors.append(f'{rwhere}: control row {row_id!r} must be in scope')
                row_rule = row.get('ruleId')
                if row_rule is not None:
                    errors.append(f'{rwhere}: control row {row_id!r} must be a process-control row without a registry rule, got ruleId {row_rule!r}')
                row_domain = row.get('domain')
                if row_domain != 'D8':
                    errors.append(f'{rwhere}: control row {row_id!r} must be a D8 row, got domain {row_domain!r}')
            elif kind == 'rule':
                if row.get('inScope') is not True:
                    errors.append(f'{rwhere}: rule row {row_id!r} must be in scope')
                row_rule = row.get('ruleId')
                if not is_text(row_rule):
                    errors.append(f'{rwhere}: rule requirement {req_id} maps to non-rule row {row_id!r}')
                else:
                    check_in_scope_target(row_rule, 'D8', f'{rwhere} row {row_id}')
            else:
                if row.get('inScope') is not False:
                    errors.append(f'{rwhere}: out-of-scope requirement row {row_id!r} must have inScope: false')
                row_class = row.get('classification')
                if row_class != 'out-of-scope':
                    errors.append(f'{rwhere}: out-of-scope requirement row {row_id!r} must have classification out-of-scope')
        artifacts = entry.get('artifacts')
        if not isinstance(artifacts, list) or not artifacts or not all(is_text(rel) for rel in artifacts):
            errors.append(f'{rwhere}: artifacts must be a non-empty list of repo-relative paths')
        else:
            for rel in artifacts:
                resolve_repo_file(rel, rwhere, 'artifact', errors)
    missing_reqs = sorted(set(EXPECTED_D8_REQUIREMENTS) - set(req_by_id))
    unexpected_reqs = sorted(set(req_by_id) - set(EXPECTED_D8_REQUIREMENTS))
    if missing_reqs:
        errors.append(f'{where}: missing D8 requirement(s): {missing_reqs}')
    if unexpected_reqs:
        errors.append(f'{where}: undocumented D8 requirement(s): {unexpected_reqs}')
    d8_control_rows = {rid for rid, row in rows_by_id.items() if row.get('domain') == 'D8' and row.get('inScope') is True and row.get('ruleId') is None}
    d8_rule_rows = {rid for rid, row in rows_by_id.items() if row.get('domain') == 'D8' and row.get('inScope') is True and is_text(row.get('ruleId'))}
    mapped_control_rows = set()
    mapped_rule_rows = set()
    for req_id, entry in req_by_id.items():
        kind = EXPECTED_D8_REQUIREMENTS.get(req_id, {}).get('kind')
        for row_id in entry.get('rowIds') or []:
            if not isinstance(row_id, str):
                continue
            if kind == 'control':
                mapped_control_rows.add(row_id)
            elif kind == 'rule':
                mapped_rule_rows.add(row_id)
    if mapped_control_rows != d8_control_rows:
        errors.append(f'{where}: D8 requirements must map every in-scope D8 control row; missing {sorted(d8_control_rows - mapped_control_rows)}, extra {sorted(mapped_control_rows - d8_control_rows)}')
    if mapped_rule_rows != d8_rule_rows:
        errors.append(f'{where}: D8 requirements must map every in-scope D8 rule row; missing {sorted(d8_rule_rows - mapped_rule_rows)}, extra {sorted(mapped_rule_rows - d8_rule_rows)}')
    stats['d8_requirements'] = len(req_by_id)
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


def scan_forbidden_coverage(errors, forbidden, md_text=None):
    sources = [
        (MATRIX_PATH, None),
        (MATRIX_MD_PATH, md_text),
        (REQUIREMENTS_PATH, None),
        (REQUIREMENTS_MD_PATH, None),
    ]
    scanned = 0
    for path, override in sources:
        if override is not None:
            scan_forbidden_text(errors, forbidden, path.name, override)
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
    parser = argparse.ArgumentParser(description='Validate the C4 coverage matrix, requirements catalog closure, hardening conventions, registry schema closure and status consistency.')
    group = parser.add_mutually_exclusive_group()
    group.add_argument('--check', action='store_true', help='validate without writing (default)')
    group.add_argument('--write', action='store_true', help='regenerate coverage-matrix.md from coverage-matrix.json, then validate')
    args = parser.parse_args()
    errors = []
    citations = load_json(CITATIONS_PATH, errors)
    registry = load_json(REGISTRY_PATH, errors)
    matrix = load_json(MATRIX_PATH, errors)
    requirements = load_json(REQUIREMENTS_PATH, errors)
    divergences = load_json(DIVERGENCES_PATH, errors)
    citation_ids, recorded = validate_citations_root(citations, errors) if citations is not None else (set(), {})
    declarations = collect_lean_declarations(errors)
    registry_by_id = validate_registry(registry, citation_ids, recorded, declarations, errors) if registry is not None else {}
    stats = {'unmapped': 0, 'by_classification': Counter()}
    if matrix is not None:
        stats = validate_matrix(matrix, registry_by_id, citation_ids, recorded, declarations, errors)
    validate_conventions(registry_by_id, matrix, divergences, errors)
    forbidden = load_citation_hygiene(errors)
    catalog_stats = {'proposals': 0, 'exact': 0, 'alias': 0, 'out_of_scope': 0, 'merge_headings': 0, 'merge_targets': 0,
                     'extras': 0, 'extra_counts': {}, 'd8_requirements': 0, 'oos_boundaries': 0, 'rules_accounted': 0}
    if requirements is not None:
        catalog_stats = validate_requirements(requirements, registry_by_id, matrix, forbidden, errors)
    if args.write:
        if isinstance(matrix, dict) and not errors:
            generated_md = render_markdown(matrix)
            scanned = scan_forbidden_coverage(errors, forbidden, md_text=generated_md) if forbidden else 0
            if not errors:
                MATRIX_MD_PATH.write_text(generated_md, encoding='utf-8')
                validate_md_sync(matrix, errors)
        else:
            scanned = 0
    else:
        if isinstance(matrix, dict):
            validate_md_sync(matrix, errors)
        scanned = scan_forbidden_coverage(errors, forbidden) if forbidden else 0
    if errors:
        print(f'FAIL: {len(errors)} validation error(s):', file=sys.stderr)
        for error in errors:
            print(f'  - {error}', file=sys.stderr)
        return 1
    if matrix is None:
        return 1
    open_gap = stats.get('by_classification', Counter()).get('open-gap', 0)
    print(f"OK: {stats.get('rows', 0)} rows ({stats.get('existing', 0)} registry rules, {open_gap} open-gap, {stats.get('data_verified', 0)} data-verified, {stats.get('out_of_scope', 0)} out-of-scope), {len(DOMAIN_IDS)} domains, {stats.get('unmapped', 0)} unmapped, forbidden-token scan clean ({scanned} matrix/catalog files)")
    extra_counts = catalog_stats.get('extra_counts') or {}
    extra_bits = ' + '.join(f"{extra_counts.get(category, 0)} {category}" for category in ['baseline-D1', 'baseline-D3', 'D8'])
    print(f"Coverage catalog: {catalog_stats.get('proposals', 0)}/{EXPECTED_PROPOSAL_TOTAL} proposed IDs ({catalog_stats.get('exact', 0)} exact + {catalog_stats.get('alias', 0)} alias + {catalog_stats.get('out_of_scope', 0)} out-of-scope); merge headings {catalog_stats.get('merge_headings', 0)}/{len(EXPECTED_MERGE_HEADINGS)} ({catalog_stats.get('merge_targets', 0)} D3a targets); extras {catalog_stats.get('extras', 0)} ({extra_bits}); D8 requirements {catalog_stats.get('d8_requirements', 0)}/{len(EXPECTED_D8_REQUIREMENTS)}; out-of-scope boundaries {catalog_stats.get('oos_boundaries', 0)}/{len(EXPECTED_OOS_BOUNDARIES)}; registry rules {catalog_stats.get('rules_accounted', 0)}/{len(registry_by_id)} accounted")
    return 0


if __name__ == '__main__':
    sys.exit(main())
