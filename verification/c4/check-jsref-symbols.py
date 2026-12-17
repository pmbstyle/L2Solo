#!/usr/bin/env python3
"""Resolve every jsRef symbol claim against the pinned reference commit.

For each rule in verification/c4/rule-registry.json, jsRef lists a pinned commit,
reference paths and symbol claims. This checker resolves each claim as a whole
identifier occurrence inside the referenced files at that commit (directory paths
expand to all files below them), so jsRef closure is CI-enforced instead of a
manual audit.
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
REGISTRY_PATH = HERE / 'rule-registry.json'

IDENT_RE = re.compile(r'^[A-Za-z_$][A-Za-z0-9_$]*$')


def git(args, cwd=REPO):
    return subprocess.run(['git', '-C', str(cwd)] + args, capture_output=True, text=True)


def commit_exists(commit):
    return git(['cat-file', '-e', commit + '^{commit}']).returncode == 0


def resolve_paths(commit, paths, errors, rule_id):
    """Return sorted repo-relative files at commit for the listed paths."""
    files = set()
    for rel in paths:
        proc = git(['ls-tree', '-r', '--name-only', commit, '--', rel])
        if proc.returncode != 0:
            errors.append(f'rule {rule_id}: jsRef path {rel!r} cannot be listed at {commit[:12]}: {proc.stderr.strip()}')
            continue
        found = [line for line in proc.stdout.splitlines() if line.strip()]
        if not found:
            # A path may be a file or directory; ls-tree -r resolves both, so empty means absent.
            proc2 = git(['cat-file', '-e', f'{commit}:{rel}'])
            if proc2.returncode == 0:
                found = [rel]
            else:
                errors.append(f'rule {rule_id}: jsRef path {rel!r} does not exist at {commit[:12]}')
                continue
        files.update(found)
    return sorted(files)


def read_blobs(commit, files):
    """Read file contents at commit using one git cat-file --batch call."""
    if not files:
        return {}
    names = [f'{commit}:{rel}' for rel in files]
    proc = subprocess.run(['git', '-C', str(REPO), 'cat-file', '--batch'], input=''.join(n + '\n' for n in names).encode('utf-8'), capture_output=True)
    if proc.returncode != 0:
        raise RuntimeError('git cat-file --batch failed: ' + proc.stderr.decode('utf-8', 'replace'))
    out = proc.stdout
    contents = {}
    pos = 0
    for rel in files:
        nl = out.index(b'\n', pos)
        header = out[pos:nl].decode('utf-8', 'replace').split()
        pos = nl + 1
        if len(header) < 3 or header[1] == 'missing':
            contents[rel] = ''
            continue
        size = int(header[2])
        contents[rel] = out[pos:pos + size].decode('utf-8', 'replace')
        pos += size + 1
    return contents


def main():
    parser = argparse.ArgumentParser(description='Resolve jsRef symbol claims against the pinned reference commit.')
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

    commits = set()
    for rule in rules:
        if not isinstance(rule, dict):
            continue
        ref = rule.get('jsRef')
        if not isinstance(ref, dict):
            errors.append(f'rule {rule.get("id")}: jsRef must be an object')
            continue
        commit = ref.get('commit')
        if not isinstance(commit, str) or not commit:
            errors.append(f'rule {rule.get("id")}: jsRef.commit must be a non-empty string')
            continue
        commits.add(commit)
        paths = ref.get('paths')
        symbols = ref.get('symbols')
        if not isinstance(paths, list) or not all(isinstance(p, str) and p for p in paths):
            errors.append(f'rule {rule.get("id")}: jsRef.paths must be a list of non-empty strings')
        if not isinstance(symbols, list) or not all(isinstance(s, str) and s for s in symbols):
            errors.append(f'rule {rule.get("id")}: jsRef.symbols must be a list of non-empty strings')
        if isinstance(paths, list) and isinstance(symbols, list) and (bool(paths) != bool(symbols)):
            errors.append(f'rule {rule.get("id")}: jsRef must provide both paths and symbols, or neither (native-only/conceptual rule)')

    missing_commits = sorted(c for c in commits if not commit_exists(c))
    for commit in missing_commits:
        errors.append(f'jsRef commit {commit} is not available in git history (fetch-depth: 0 is required)')

    file_cache = {}
    contents_by_commit = {}
    claims_total = 0
    claims_ok = 0
    unresolved = []
    for rule in rules:
        if not isinstance(rule, dict):
            continue
        rule_id = rule.get('id', '<missing>')
        ref = rule.get('jsRef') if isinstance(rule.get('jsRef'), dict) else {}
        commit = ref.get('commit')
        if not isinstance(commit, str) or commit in missing_commits or not commit:
            continue
        paths = ref.get('paths') if isinstance(ref.get('paths'), list) else []
        symbols = ref.get('symbols') if isinstance(ref.get('symbols'), list) else []
        if not symbols:
            # Rules with neither paths nor symbols have no JS claim (native-only/conceptual); validated above.
            continue
        if (commit, tuple(paths)) not in file_cache:
            files = resolve_paths(commit, paths, errors, rule_id)
            file_cache[(commit, tuple(paths))] = files
            if commit not in contents_by_commit:
                contents_by_commit[commit] = {}
            need = [rel for rel in files if rel not in contents_by_commit[commit]]
            if need:
                contents_by_commit[commit].update(read_blobs(commit, need))
        files = file_cache[(commit, tuple(paths))]
        blob_map = {rel: contents_by_commit[commit].get(rel, '') for rel in files}
        for symbol in symbols:
            claims_total += 1
            if not IDENT_RE.match(symbol):
                unresolved.append((rule_id, symbol, 'not a simple identifier'))
                continue
            pattern = re.compile(r'(?<![A-Za-z0-9_$])' + re.escape(symbol) + r'(?![A-Za-z0-9_$])')
            if any(pattern.search(text) for text in blob_map.values()):
                claims_ok += 1
            else:
                unresolved.append((rule_id, symbol, ', '.join(paths)))

    for rule_id, symbol, detail in unresolved:
        errors.append(f'rule {rule_id}: jsRef symbol {symbol!r} not found as a whole identifier in the pinned reference paths ({detail})')

    if errors:
        print(f'FAIL: {len(errors)} jsRef resolution error(s):', file=sys.stderr)
        for error in errors[:80]:
            print(f'  - {error}', file=sys.stderr)
        if len(errors) > 80:
            print(f'  ... and {len(errors) - 80} more', file=sys.stderr)
        return 1
    files_total = sum(len(v) for v in file_cache.values())
    print(f'OK: jsRef resolution {claims_ok}/{claims_total} claims resolve in {len(file_cache)} path sets ({files_total} path-file pairs, {len(commits)} pinned commit(s), {len(contents_by_commit.get(next(iter(commits)), {}))} unique files)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
