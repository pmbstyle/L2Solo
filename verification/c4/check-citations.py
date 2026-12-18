#!/usr/bin/env python3
"""Validate verification/c4 citations, rule registry, oracle vector hashes and confidentiality."""

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
CITATIONS = HERE / "citations.json"
REGISTRY = HERE / "rule-registry.json"
ORACLE_DIR = HERE / "oracle-vectors"


def _join(*parts):
    return "".join(parts)


def _rx(pattern, label):
    return (re.compile(pattern, re.IGNORECASE), label)


# Built from fragments so this checker does not flag its own source.
FORBIDDEN = [
    _rx(_join("_", "va", "ult"), "private archive path token"),
    _rx(_join("/", "ho", "me", "/"), "local absolute home path"),
    _rx(_join("l2", "of", "f"), "private client build token"),
    _rx(_join(r"\b", "p", "ts", r"\b"), "private client edition token"),
    _rx(_join("c4_", "p", "ts"), "private archive token"),
    _rx(_join("pre", "m_c4"), "private archive prefix token"),
    _rx(_join("post", "pacific"), "private archive token"),
    _rx(_join("script", r"\.7z"), "private archive filename"),
    _rx(_join("item", "data"), "private script filename"),
    _rx(_join("skill", "data"), "private script filename"),
    _rx(_join("pc_", "para", "meter"), "private script filename"),
    _rx(_join("npc", "data"), "private script filename"),
    _rx(_join("dye", "data"), "private script filename"),
    _rx(_join("pet", "data"), "private script filename"),
    _rx(_join("multi", "sell"), "private script filename"),
    _rx(_join("skill", "acquire"), "private script filename"),
    _rx(_join("setting", r"\.txt"), "private script filename"),
    _rx(_join("castle", "data"), "private script filename"),
    _rx(_join("door", "data"), "private script filename"),
    _rx(_join("deco", "data"), "private script filename"),
    _rx(_join("npc", "pos"), "private script filename"),
    _rx(_join("manor", r"data\.txt"), "private script filename"),
    _rx(_join("ai", r"\.obj"), "private compiled script filename"),
    _rx(_join("tax_", "sysget_rate"), "private reference script key"),
    _rx(_join("tribute_", "rate"), "private reference script key"),
    _rx("\\+0x" + "87c" + r"\b", "private reference struct offset"),
    _rx(_join("hu", "zaro"), "forbidden reference token"),
]


def sha256_file(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_json(path, errors):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        errors.append(f"{path.name}: file missing")
    except json.JSONDecodeError as exc:
        errors.append(f"{path.name}: invalid JSON at line {exc.lineno}, column {exc.colno}: {exc.msg}")
    except OSError as exc:
        errors.append(f"{path.name}: cannot read: {exc}")
    return None


def collect_citation_refs(obj, where, errors, citation_ids):
    if isinstance(obj, dict):
        for key, value in obj.items():
            if key == "citationId":
                if not isinstance(value, str) or value not in citation_ids:
                    errors.append(f"{where}: unknown citationId {value!r}")
            elif key == "citationIds":
                if not isinstance(value, list):
                    errors.append(f"{where}: citationIds must be a list")
                else:
                    for cid in value:
                        if not isinstance(cid, str) or cid not in citation_ids:
                            errors.append(f"{where}: unknown citationId {cid!r}")
            else:
                collect_citation_refs(value, where, errors, citation_ids)
    elif isinstance(obj, list):
        for item in obj:
            collect_citation_refs(item, where, errors, citation_ids)


def validate_citations(citations, errors):
    if not isinstance(citations, dict):
        errors.append("citations.json: root must be an object")
        return set(), {}
    entries = citations.get("citations")
    if not isinstance(entries, dict):
        errors.append("citations.json: missing citations object")
        entries = {}
    ids = set(entries.keys())
    for cid, entry in entries.items():
        where = f"citations.json citations[{cid}]"
        if not isinstance(entry, dict):
            errors.append(f"{where}: must be an object")
            continue
        url = entry.get("url")
        if not isinstance(url, str) or not url.startswith("https://"):
            errors.append(f"{where}: url must be a public https URL")
        repo = entry.get("repository")
        if repo is not None and (not isinstance(repo, str) or not repo.startswith("https://")):
            errors.append(f"{where}: repository must be a public https URL")
    recorded = citations.get("oracleVectorFiles")
    if not isinstance(recorded, dict):
        errors.append("citations.json: missing oracleVectorFiles object")
        recorded = {}
    return ids, recorded


def validate_registry(registry, citation_ids, recorded, errors):
    if not isinstance(registry, dict):
        errors.append("rule-registry.json: root must be an object")
        return {}
    rules = registry.get("rules")
    if not isinstance(rules, list) or not rules:
        errors.append("rule-registry.json: missing non-empty rules list")
        return {}
    by_id = {}
    required = ["id", "title", "description", "referenceSources", "rustImplementation", "oracleVectors", "arithmetic", "classification", "leanSpec", "knownDivergences", "citationIds"]
    for index, rule in enumerate(rules):
        if not isinstance(rule, dict):
            errors.append(f"rule-registry.json rules[{index}]: must be an object")
            continue
        rule_id = rule.get("id")
        where = f"rule-registry.json rule {rule_id or index}"
        if not isinstance(rule_id, str) or not rule_id:
            errors.append(f"{where}: missing id")
            continue
        if rule_id in by_id:
            errors.append(f"{where}: duplicate rule id")
        by_id[rule_id] = rule
        for key in required:
            if key not in rule:
                errors.append(f"{where}: missing required field {key}")
        collect_citation_refs(rule, where, errors, citation_ids)
        vectors = rule.get("oracleVectors")
        if isinstance(vectors, list):
            if not vectors:
                errors.append(f"{where}: oracleVectors must not be empty")
            for rel in vectors:
                if not isinstance(rel, str):
                    errors.append(f"{where}: oracleVectors entries must be strings")
                    continue
                if rel not in recorded:
                    errors.append(f"{where}: oracle vector file {rel} is not recorded in citations.json oracleVectorFiles")
                path = (HERE / rel).resolve()
                try:
                    path.relative_to(HERE.resolve())
                except ValueError:
                    errors.append(f"{where}: oracle vector path escapes verification/c4: {rel}")
                    continue
                if not path.is_file():
                    errors.append(f"{where}: oracle vector file missing on disk: {rel}")
        else:
            errors.append(f"{where}: oracleVectors must be a list")
    reg_hashes = registry.get("oracleVectorHashes")
    if not isinstance(reg_hashes, dict):
        errors.append("rule-registry.json: missing oracleVectorHashes object")
    else:
        if set(reg_hashes.keys()) != set(recorded.keys()):
            errors.append("rule-registry.json oracleVectorHashes keys differ from citations.json oracleVectorFiles keys")
        for rel in sorted(set(reg_hashes.keys()) & set(recorded.keys())):
            if reg_hashes[rel] != recorded[rel]:
                errors.append(f"oracle vector hash metadata mismatch between rule-registry.json and citations.json for {rel}")
    return by_id


def validate_vectors(recorded, rules_by_id, citation_ids, errors):
    if not ORACLE_DIR.is_dir():
        errors.append("oracle-vectors directory missing")
        return 0
    on_disk = {f"oracle-vectors/{p.name}" for p in ORACLE_DIR.iterdir() if p.is_file() and p.suffix == ".json"}
    recorded_files = set(recorded.keys())
    for extra in sorted(on_disk - recorded_files):
        errors.append(f"{extra}: oracle vector file on disk is not recorded in citations.json")
    total_vectors = 0
    for rel in sorted(recorded_files):
        meta = recorded[rel]
        where = f"citations.json oracleVectorFiles[{rel}]"
        path = (HERE / rel).resolve()
        try:
            path.relative_to(HERE.resolve())
        except ValueError:
            errors.append(f"{where}: path escapes verification/c4")
            continue
        if not path.is_file():
            errors.append(f"{where}: referenced file missing on disk")
            continue
        if not isinstance(meta, dict) or not isinstance(meta.get("sha256"), str):
            errors.append(f"{where}: missing sha256")
        else:
            actual = sha256_file(path)
            if actual != meta["sha256"]:
                errors.append(f"{where}: sha256 mismatch (recorded {meta["sha256"][:12]}..., actual {actual[:12]}...)")
        data = load_json(path, errors)
        if data is None:
            continue
        if not isinstance(data, dict):
            errors.append(f"{rel}: root must be an object")
            continue
        file_rules = data.get("rules")
        if not isinstance(file_rules, list) or not file_rules:
            errors.append(f"{rel}: missing non-empty rules list")
            file_rules = []
        for rid in file_rules:
            if rid not in rules_by_id:
                errors.append(f"{rel}: unknown rule id {rid!r} in file rules")
        if isinstance(meta, dict):
            if meta.get("rules") != file_rules:
                errors.append(f"{where}: recorded rules differ from vector file rules")
        prov = data.get("provenance")
        if not isinstance(prov, dict):
            errors.append(f"{rel}: missing provenance object")
        else:
            collect_citation_refs(prov, f"{rel} provenance", errors, citation_ids)
            if isinstance(meta, dict) and meta.get("citationIds") != prov.get("citationIds"):
                errors.append(f"{where}: recorded citationIds differ from vector file provenance")
        vectors = data.get("vectors")
        if not isinstance(vectors, list) or not vectors:
            errors.append(f"{rel}: missing non-empty vectors list")
            continue
        seen_ids = set()
        for index, vector in enumerate(vectors):
            vwhere = f"{rel} vector {vector.get("id", index) if isinstance(vector, dict) else index}"
            if not isinstance(vector, dict):
                errors.append(f"{vwhere}: must be an object")
                continue
            for key in ["id", "ruleId", "arithmetic", "inputs", "expected", "provenance"]:
                if key not in vector:
                    errors.append(f"{vwhere}: missing required field {key}")
            vid = vector.get("id")
            if vid in seen_ids:
                errors.append(f"{vwhere}: duplicate vector id")
            seen_ids.add(vid)
            rid = vector.get("ruleId")
            if rid not in rules_by_id:
                errors.append(f"{vwhere}: unknown ruleId {rid!r}")
            elif rid not in file_rules:
                errors.append(f"{vwhere}: ruleId {rid!r} not listed in file rules")
            if not isinstance(vector.get("arithmetic"), str) or not vector.get("arithmetic"):
                errors.append(f"{vwhere}: arithmetic must be a non-empty string")
            collect_citation_refs(vector.get("provenance"), f"{vwhere} provenance", errors, citation_ids)
            total_vectors += 1
    return total_vectors


def scan_forbidden(errors):
    scanned = 0
    for path in sorted(HERE.rglob("*")):
        if not path.is_file():
            continue
        if "__pycache__" in path.parts:
            continue
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
        except OSError as exc:
            errors.append(f"{path}: cannot read for forbidden-token scan: {exc}")
            continue
        scanned += 1
        rel = path.relative_to(HERE)
        for lineno, line in enumerate(text.splitlines(), 1):
            for pattern, label in FORBIDDEN:
                match = pattern.search(line)
                if match:
                    errors.append(f"{rel}:{lineno}: forbidden {label} ({match.group(0)!r})")
    return scanned


def main():
    parser = argparse.ArgumentParser(description="Validate verification/c4 citations, registry, vectors and confidentiality.")
    parser.add_argument("--check", action="store_true", help="run all validation checks (the default behavior)")
    parser.parse_args()
    errors = []
    citations = load_json(CITATIONS, errors)
    registry = load_json(REGISTRY, errors)
    citation_ids = set()
    recorded = {}
    rules_by_id = {}
    if citations is not None:
        citation_ids, recorded = validate_citations(citations, errors)
    if citations is not None and registry is not None:
        rules_by_id = validate_registry(registry, citation_ids, recorded, errors)
    total_vectors = 0
    if citations is not None:
        total_vectors = validate_vectors(recorded, rules_by_id, citation_ids, errors)
    scanned = scan_forbidden(errors)
    if errors:
        print(f"FAIL: {len(errors)} validation error(s):", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print(f"OK: {len(rules_by_id)} rules, {len(citation_ids)} citations, {len(recorded)} oracle vector files, {total_vectors} vectors, hashes match, forbidden-token scan clean ({scanned} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
