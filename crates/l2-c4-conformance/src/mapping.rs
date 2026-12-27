#![forbid(unsafe_code)]
//! C4 conformance mapping generator.
//! Port of `verification/c4/conformance/gen-conformance-mapping.mjs` to native Rust.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::json_util::{
    cmp_js_str, first_diff, format_js_json, format_js_json_compact, read_ordered_json, rel_display,
    OVal,
};

pub const REL_REGISTRY: &str = "verification/c4/rule-registry.json";
pub const REL_ORACLE_DIR: &str = "verification/c4/oracle-vectors";
pub const REL_COVERAGE: &str = "verification/c4/conformance/existing-test-coverage.json";
pub const REL_MODEL_CORRECTIONS: &str = "verification/c4/conformance/model-corrections.json";
pub const REL_MAPPING_JSON: &str = "verification/c4/conformance/mapping.json";
pub const REL_MAPPING_MD: &str = "verification/c4/conformance/mapping.md";
pub const REL_ADAPTER_RESULTS: &str = "verification/c4/conformance/adapter-results.json";
pub const REL_GENERATOR: &str = "crates/l2-c4-conformance (mapping)";
pub const ADAPTER_COMMAND: &str = "cargo run -q -p l2-c4-conformance -- --list-supported";

const CLASSES: &[&str] = &[
    "vector-executable",
    "known-divergence",
    "uncovered",
    "runtime-path",
    "data-only",
    "model-only",
];
const PRIORITIES: &[&str] = &["P0", "P1", "P2", "none"];

fn harness_for(domain: &str) -> &'static str {
    match domain {
        "D1" => "headless l2-server + temp SQLite DB (character progression/skill-state flow)",
        "D2" => "headless l2-server + TCP player client + temp SQLite DB (shop/trade session state)",
        "D3" => "headless l2-server + temp SQLite DB (combat/cast/toggle state)",
        "D4" => "headless l2-server + TCP player client (world-tick movement/spawn/NPC-AI state)",
        "D5" => "headless l2-server + TCP player client (karma/dialog/teleport flow)",
        "D6" => "headless l2-server + TCP player client + temp SQLite DB (clan/siege/event state)",
        "D7" => "headless l2-server + TCP player client + temp SQLite DB (quest state machine)",
        "D8" => "headless l2-server harness (runtime state)",
        _ => "headless l2-server harness",
    }
}

fn is_non_empty_str(v: Option<&OVal>) -> bool {
    v.and_then(OVal::as_str).is_some_and(|s| !s.trim().is_empty())
}

fn is_pending_status(status: &str) -> bool {
    status.to_ascii_lowercase().contains("pending model correction")
}

fn is_follow_up_status(status: &str) -> bool {
    let l = status.to_ascii_lowercase();
    l.contains("follow-up") || l.contains("parity") || l.contains("verify")
}

fn is_open_status(status: &str) -> bool {
    status.to_ascii_lowercase().contains("open")
}

fn sort_js(items: &mut [String]) {
    items.sort_by(|a, b| cmp_js_str(a, b));
}

fn normalise_oracle_path(p: &str) -> Option<String> {
    if p.trim().is_empty() {
        return None;
    }
    let base = Path::new(p).file_name()?.to_str()?;
    Some(format!("oracle-vectors/{base}"))
}

fn file_basename(p: &str) -> String {
    Path::new(p)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(p)
        .to_string()
}

fn md_cell(v: &str) -> String {
    v.replace('|', "\\|")
}

#[derive(Debug)]
struct Registry {
    rules: Vec<OVal>,
    by_id: BTreeMap<String, usize>,
}

fn load_registry(root: &Path) -> Result<Registry, String> {
    let (_, doc) = read_ordered_json(&root.join(REL_REGISTRY))?;
    if doc.as_obj().is_none() {
        return Err(format!("{REL_REGISTRY} is not a JSON object"));
    }
    let Some(rules_arr) = doc.get("rules").and_then(OVal::as_arr) else {
        return Err(format!("{REL_REGISTRY} has no rules[]"));
    };
    let mut by_id = BTreeMap::new();
    for (idx, r) in rules_arr.iter().enumerate() {
        let Some(id) = r.get("id").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) else {
            return Err(format!("{REL_REGISTRY} contains a rule without id"));
        };
        if by_id.contains_key(id) {
            return Err(format!("VAL:duplicate registry rule id: {id}"));
        }
        by_id.insert(id.to_string(), idx);
    }
    Ok(Registry {
        rules: rules_arr.to_vec(),
        by_id,
    })
}

struct OracleIndex {
    names: Vec<String>,
    name_set: BTreeSet<String>,
    file_rule_counts: BTreeMap<String, BTreeMap<String, u64>>,
    rule_disk_count: BTreeMap<String, u64>,
    rule_disk_files: BTreeMap<String, BTreeSet<String>>,
    total_vectors: u64,
}

fn load_oracle_index(root: &Path) -> Result<OracleIndex, String> {
    let dir = root.join(REL_ORACLE_DIR);
    let mut names = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|e| format!("cannot read {REL_ORACLE_DIR}: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {REL_ORACLE_DIR}: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json") {
            names.push(name);
        }
    }
    sort_js(&mut names);
    let name_set: BTreeSet<String> = names.iter().cloned().collect();
    let mut file_rule_counts = BTreeMap::new();
    let mut rule_disk_count = BTreeMap::new();
    let mut rule_disk_files: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut total_vectors = 0u64;
    for name in &names {
        let (_, doc) = read_ordered_json(&dir.join(name))?;
        let Some(vectors) = doc.get("vectors").and_then(OVal::as_arr) else {
            return Err(format!("oracle file {name} has no vectors[]"));
        };
        let mut counts = BTreeMap::new();
        for v in vectors {
            let Some(rule_id) = v.get("ruleId").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) else {
                return Err(format!("oracle file {name} has a vector without ruleId"));
            };
            *counts.entry(rule_id.to_string()).or_insert(0) += 1;
            *rule_disk_count.entry(rule_id.to_string()).or_insert(0) += 1;
            rule_disk_files
                .entry(rule_id.to_string())
                .or_default()
                .insert(name.clone());
        }
        total_vectors += vectors.len() as u64;
        file_rule_counts.insert(name.clone(), counts);
    }
    Ok(OracleIndex {
        names,
        name_set,
        file_rule_counts,
        rule_disk_count,
        rule_disk_files,
        total_vectors,
    })
}

struct RuleOracleInfo {
    files: Vec<String>,
    vectors: u64,
}

fn build_rule_oracle_info(
    registry: &Registry,
    oracle_index: &OracleIndex,
) -> (BTreeMap<String, RuleOracleInfo>, Vec<String>) {
    let mut rule_oracle = BTreeMap::new();
    let mut errors = Vec::new();
    for r in &registry.rules {
        let id = r.get("id").and_then(OVal::as_str).unwrap_or("");
        let mut files = Vec::new();
        if let Some(arr) = r.get("oracleVectors").and_then(OVal::as_arr) {
            for raw in arr {
                let Some(norm) = raw.as_str().and_then(normalise_oracle_path) else {
                    errors.push(format!("{id}: invalid oracleVectors entry {}", format_js_json_compact(raw)));
                    continue;
                };
                if !files.contains(&norm) {
                    files.push(norm);
                }
            }
        }
        sort_js(&mut files);
        let mut disk_files: Vec<String> = oracle_index
            .rule_disk_files
            .get(id)
            .map(|s| s.iter().map(|n| format!("oracle-vectors/{n}")).collect())
            .unwrap_or_default();
        sort_js(&mut disk_files);
        let declared_set: BTreeSet<&str> = files.iter().map(String::as_str).collect();
        let disk_set: BTreeSet<&str> = disk_files.iter().map(String::as_str).collect();
        for f in &files {
            if !oracle_index.name_set.contains(&file_basename(f)) {
                errors.push(format!("{id}: declared oracle file does not exist on disk: {f}"));
            }
        }
        for f in &disk_files {
            if !declared_set.contains(f.as_str()) {
                errors.push(format!("{id}: oracle file holds vectors for rule but is not listed in registry oracleVectors: {f}"));
            }
        }
        for f in &files {
            if !disk_set.contains(f.as_str()) {
                errors.push(format!("{id}: registry oracleVectors lists file with no vectors for this rule: {f}"));
            }
        }
        let mut from_declared = 0u64;
        for f in &files {
            let base = file_basename(f);
            from_declared += oracle_index
                .file_rule_counts
                .get(&base)
                .and_then(|m| m.get(id))
                .copied()
                .unwrap_or(0);
        }
        let disk_count = oracle_index.rule_disk_count.get(id).copied().unwrap_or(0);
        if from_declared != disk_count {
            errors.push(format!(
                "{id}: oracleVectors count mismatch (declared files={from_declared}, disk={disk_count})"
            ));
        }
        rule_oracle.insert(id.to_string(), RuleOracleInfo { files, vectors: disk_count });
    }
    for disk_rule in oracle_index.rule_disk_count.keys() {
        if !registry.by_id.contains_key(disk_rule) {
            errors.push(format!("oracle vector ruleId not in registry: {disk_rule}"));
        }
    }
    (rule_oracle, errors)
}

/// Scans Rust source for `#\[test\]\s*\n\s*fn\s+(\w+)\s*\(`.
fn extract_rust_test_fns(text: &str) -> BTreeSet<String> {
    let mut fns = BTreeSet::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    while let Some(rel) = text[i..].find("#[test]") {
        let mut j = i + rel + "#[test]".len();
        i = j;
        while j < n && matches!(bytes[j], b' ' | b'\t' | b'\r') {
            j += 1;
        }
        if bytes.get(j) != Some(&b'\n') {
            continue;
        }
        while j < n && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if !bytes[j..].starts_with(b"fn") {
            continue;
        }
        j += 2;
        let ws_start = j;
        while j < n && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j == ws_start {
            continue;
        }
        let name_start = j;
        while j < n && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
            j += 1;
        }
        if j == name_start {
            continue;
        }
        let name = &text[name_start..j];
        while j < n && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if bytes.get(j) == Some(&b'(') {
            fns.insert(name.to_string());
        }
    }
    fns
}

#[derive(Clone)]
struct CoverageTest {
    binary: String,
    test: String,
    corpus: String,
    vectors: u64,
    rules: Vec<String>,
    fixtures: Vec<String>,
    oracle_files: Vec<String>,
    vectors_by_rule: Option<BTreeMap<String, u64>>,
}

struct CoverageData {
    tests: Vec<CoverageTest>,
    errors: Vec<String>,
}

fn load_coverage(
    root: &Path,
    registry: &Registry,
    oracle_index: &OracleIndex,
) -> Result<CoverageData, String> {
    let (_, doc) = read_ordered_json(&root.join(REL_COVERAGE))?;
    if doc.as_obj().is_none() {
        return Err(format!("{REL_COVERAGE} is not a JSON object"));
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err(format!("{REL_COVERAGE} schemaVersion must be 1"));
    }
    let Some(raw_tests) = doc.get("tests").and_then(OVal::as_arr) else {
        return Err(format!("{REL_COVERAGE} missing tests[]"));
    };
    let Some(rule_coverage_entries) = doc.get("ruleCoverage").and_then(OVal::as_obj) else {
        return Err(format!("{REL_COVERAGE} missing ruleCoverage{{}}"));
    };

    let mut errors = Vec::new();
    let mut source_map = BTreeMap::new();
    if let Some(bins) = doc
        .get("source")
        .and_then(|s| s.get("testBinaries"))
        .and_then(OVal::as_arr)
    {
        for b in bins {
            let bin = b.get("binary").and_then(OVal::as_str).filter(|s| !s.trim().is_empty());
            let src = b.get("source").and_then(OVal::as_str).filter(|s| !s.trim().is_empty());
            if let (Some(bin), Some(src)) = (bin, src) {
                source_map.insert(bin.to_string(), src.to_string());
            } else {
                errors.push("coverage source.testBinaries entry invalid".to_string());
            }
        }
    }

    let mut test_fns_by_source = BTreeMap::new();
    for (binary, source) in &source_map {
        let full = root.join(source);
        if !full.exists() {
            errors.push(format!("{binary}: test source missing: {source}"));
            continue;
        }
        let text = fs::read_to_string(&full)
            .map_err(|e| format!("cannot read {source}: {e}"))?;
        test_fns_by_source.insert(binary.clone(), extract_rust_test_fns(&text));
    }

    let mut seen_tests = BTreeSet::new();
    let mut tests = Vec::new();
    for t in raw_tests {
        if t.as_obj().is_none() {
            errors.push("coverage tests[] contains a non-object".to_string());
            continue;
        }
        let Some(test_name) = t.get("test").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) else {
            errors.push("coverage test without name".to_string());
            continue;
        };
        if !seen_tests.insert(test_name.to_string()) {
            errors.push(format!("duplicate coverage test name: {test_name}"));
            continue;
        }
        let binary = t.get("binary").and_then(OVal::as_str).unwrap_or("").to_string();
        if binary.trim().is_empty() {
            errors.push(format!("{test_name}: missing binary"));
        }
        let corpus = t.get("corpus").and_then(OVal::as_str).unwrap_or("").to_string();
        if corpus != "fixture" && corpus != "oracle" {
            errors.push(format!("{test_name}: corpus must be fixture or oracle"));
        }
        let vectors = match t.get("vectors") {
            Some(v) if v.is_non_negative_int() => v.as_u64().unwrap_or(0),
            _ => {
                errors.push(format!("{test_name}: vectors must be a non-negative integer"));
                0
            }
        };
        let Some(raw_rules) = t.get("rules").and_then(OVal::as_arr) else {
            errors.push(format!("{test_name}: rules must be an array"));
            continue;
        };
        let mut rules = Vec::new();
        for rv in raw_rules {
            let r = rv.as_str().unwrap_or("");
            if !registry.by_id.contains_key(r) {
                errors.push(format!("{test_name}: unknown rule id {r}"));
            }
            if rules.iter().any(|x: &String| x == r) {
                errors.push(format!("{test_name}: duplicate rule id {r}"));
            }
            rules.push(r.to_string());
        }
        sort_js(&mut rules);

        let mut fixtures = Vec::new();
        let mut oracle_files = Vec::new();
        let mut vectors_by_rule = None;

        if corpus == "fixture" {
            match t.get("fixtures").and_then(OVal::as_arr) {
                Some(arr) if !arr.is_empty() => {
                    for fv in arr {
                        let f = fv.as_str().unwrap_or("");
                        if f.trim().is_empty() || !root.join(f).exists() {
                            errors.push(format!("{test_name}: fixture file missing: {f}"));
                        }
                        fixtures.push(f.to_string());
                    }
                    sort_js(&mut fixtures);
                }
                _ => errors.push(format!("{test_name}: fixture test needs non-empty fixtures[]")),
            }
        } else {
            match t.get("oracleFiles").and_then(OVal::as_arr) {
                None => errors.push(format!("{test_name}: oracle test needs oracleFiles[]")),
                Some(arr) => {
                    for fv in arr {
                        let f = fv.as_str().unwrap_or("");
                        if !oracle_index.name_set.contains(&file_basename(f)) {
                            errors.push(format!("{test_name}: oracle file missing: {f}"));
                        }
                        oracle_files.push(f.to_string());
                    }
                    sort_js(&mut oracle_files);
                    if oracle_files.is_empty() && vectors != 0 {
                        errors.push(format!("{test_name}: empty oracleFiles requires vectors=0"));
                    }
                    if !oracle_files.is_empty() {
                        for r in &rules {
                            let found = oracle_files.iter().any(|f| {
                                oracle_index
                                    .file_rule_counts
                                    .get(&file_basename(f))
                                    .and_then(|m| m.get(r))
                                    .copied()
                                    .unwrap_or(0)
                                    > 0
                            });
                            if !found {
                                errors.push(format!(
                                    "{test_name}: rule {r} does not appear in its listed oracleFiles"
                                ));
                            }
                        }
                    }
                    match t.get("vectorsByRule").and_then(OVal::as_obj) {
                        None => errors.push(format!(
                            "{test_name}: oracle test needs vectorsByRule{{}} (per-rule actually executed vector counts)"
                        )),
                        Some(vbr_entries) => {
                            let mut vbr_sum = 0u64;
                            let mut raw_map = BTreeMap::new();
                            for (r, nv) in vbr_entries {
                                if !rules.contains(r) {
                                    errors.push(format!("{test_name}: vectorsByRule unknown rule {r}"));
                                }
                                if !nv.is_non_negative_int() {
                                    errors.push(format!(
                                        "{test_name}: vectorsByRule[{r}] must be a non-negative integer"
                                    ));
                                } else {
                                    let n = nv.as_u64().unwrap_or(0);
                                    vbr_sum += n;
                                    raw_map.insert(r.clone(), n);
                                }
                            }
                            if vbr_sum != vectors {
                                errors.push(format!(
                                    "{test_name}: vectorsByRule sum {vbr_sum} != vectors {vectors}"
                                ));
                            }
                            let mut sorted_map = BTreeMap::new();
                            for r in &rules {
                                if let Some(&n) = raw_map.get(r) {
                                    sorted_map.insert(r.clone(), n);
                                }
                            }
                            vectors_by_rule = Some(sorted_map);
                        }
                    }
                }
            }
        }
        tests.push(CoverageTest {
            binary,
            test: test_name.to_string(),
            corpus,
            vectors,
            rules,
            fixtures,
            oracle_files,
            vectors_by_rule,
        });
    }

    for (binary, fns) in &test_fns_by_source {
        for fn_name in fns {
            if !seen_tests.contains(fn_name) {
                errors.push(format!(
                    "{binary}: test fn not mapped in existing-test-coverage.json: {fn_name}"
                ));
            }
        }
    }
    for t in &tests {
        if !source_map.contains_key(&t.binary) {
            errors.push(format!(
                "{}: binary not listed in coverage source.testBinaries: {}",
                t.test, t.binary
            ));
        } else if !test_fns_by_source
            .get(&t.binary)
            .is_some_and(|s| s.contains(&t.test))
        {
            errors.push(format!(
                "{}: test fn not found in {}",
                t.test,
                source_map[&t.binary]
            ));
        }
    }

    let mut expected_coverage: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in &tests {
        for r in &t.rules {
            expected_coverage.entry(r.clone()).or_default().push(t.test.clone());
        }
    }
    let mut declared_keys: Vec<String> = rule_coverage_entries.iter().map(|(k, _)| k.clone()).collect();
    sort_js(&mut declared_keys);
    let mut expected_keys: Vec<String> = expected_coverage.keys().cloned().collect();
    sort_js(&mut expected_keys);
    if declared_keys != expected_keys {
        errors.push("coverage ruleCoverage keys do not match tests[].rules inverse".to_string());
    }
    let decl_map: BTreeMap<&str, &OVal> = rule_coverage_entries
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    for r in &expected_keys {
        let mut expected = expected_coverage[r].clone();
        sort_js(&mut expected);
        match decl_map.get(r.as_str()).and_then(|v| v.as_arr()) {
            None => errors.push(format!("coverage ruleCoverage[{r}] is not an array")),
            Some(arr) => {
                let mut declared: Vec<String> = arr.iter().map(OVal::js_to_string).collect();
                sort_js(&mut declared);
                if declared != expected {
                    errors.push(format!("coverage ruleCoverage[{r}] does not match tests"));
                }
            }
        }
    }

    tests.sort_by(|a, b| cmp_js_str(&a.binary, &b.binary).then_with(|| cmp_js_str(&a.test, &b.test)));
    Ok(CoverageData { tests, errors })
}

#[derive(Clone)]
struct McDecision {
    id: String,
    topic: String,
    status: String,
    do_not_treat_as_final: bool,
    rules: Vec<String>,
    summary: String,
}

#[derive(Clone)]
struct McIndexEntry {
    id: String,
    status: String,
    do_not_treat_as_final: bool,
}

struct ModelCorrectionsData {
    decisions: Vec<McDecision>,
    decision_by_id: BTreeMap<String, McDecision>,
    rule_index: BTreeMap<String, Vec<McIndexEntry>>,
    totals: OVal,
    pending_model_correction: Vec<String>,
    errors: Vec<String>,
}

fn load_model_corrections(root: &Path, registry: &Registry) -> Result<ModelCorrectionsData, String> {
    let (_, doc) = read_ordered_json(&root.join(REL_MODEL_CORRECTIONS))?;
    if doc.as_obj().is_none() {
        return Err(format!("{REL_MODEL_CORRECTIONS} is not a JSON object"));
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err(format!("{REL_MODEL_CORRECTIONS} schemaVersion must be 1"));
    }
    let Some(raw_decisions) = doc.get("decisions").and_then(OVal::as_arr).filter(|a| !a.is_empty()) else {
        return Err(format!("{REL_MODEL_CORRECTIONS} missing non-empty decisions[]"));
    };
    let Some(raw_index) = doc.get("ruleIndex").and_then(OVal::as_obj) else {
        return Err(format!("{REL_MODEL_CORRECTIONS} missing ruleIndex{{}}"));
    };

    let mut errors = Vec::new();
    let mut decisions = Vec::new();
    let mut decision_by_id: BTreeMap<String, McDecision> = BTreeMap::new();
    for raw in raw_decisions {
        if raw.as_obj().is_none() {
            errors.push("model-corrections decisions[] contains a non-object entry".to_string());
            continue;
        }
        let Some(id) = raw.get("id").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) else {
            errors.push("model-corrections decision missing id".to_string());
            continue;
        };
        if decision_by_id.contains_key(id) {
            errors.push(format!("model-corrections duplicate decision id: {id}"));
            continue;
        }
        if !is_non_empty_str(raw.get("topic")) {
            errors.push(format!("model-corrections {id}: missing topic"));
        }
        if !is_non_empty_str(raw.get("status")) {
            errors.push(format!("model-corrections {id}: missing status"));
        }
        if !is_non_empty_str(raw.get("summary")) {
            errors.push(format!("model-corrections {id}: missing summary"));
        }
        let rules_arr = raw.get("rules").and_then(OVal::as_arr);
        if !rules_arr.is_some_and(|a| !a.is_empty()) {
            errors.push(format!("model-corrections {id}: rules[] must be non-empty"));
        }
        let mut rules = Vec::new();
        if let Some(arr) = rules_arr {
            for rv in arr {
                let Some(r) = rv.as_str().filter(|s| !s.trim().is_empty()) else {
                    errors.push(format!("model-corrections {id}: invalid rule id {}", format_js_json_compact(rv)));
                    continue;
                };
                if !registry.by_id.contains_key(r) {
                    errors.push(format!("model-corrections {id}: unknown rule id {r}"));
                }
                if rules.iter().any(|x: &String| x == r) {
                    errors.push(format!("model-corrections {id}: duplicate rule id {r}"));
                }
                rules.push(r.to_string());
            }
        }
        if let Some(flag) = raw.get("doNotTreatAsFinal") {
            if flag.as_bool().is_none() {
                errors.push(format!("model-corrections {id}: doNotTreatAsFinal must be boolean when present"));
            }
        }
        sort_js(&mut rules);
        let d = McDecision {
            id: id.to_string(),
            topic: raw.get("topic").and_then(OVal::as_str).unwrap_or("").to_string(),
            status: raw.get("status").and_then(OVal::as_str).unwrap_or("").to_string(),
            do_not_treat_as_final: raw.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true),
            rules,
            summary: raw.get("summary").and_then(OVal::as_str).unwrap_or("").to_string(),
        };
        decision_by_id.insert(id.to_string(), d.clone());
        decisions.push(d);
    }

    for d in &decisions {
        let pending_by_status = is_pending_status(&d.status);
        if pending_by_status && !d.do_not_treat_as_final {
            errors.push(format!(
                "model-corrections {}: pending-model-correction status requires doNotTreatAsFinal=true",
                d.id
            ));
        }
        if !pending_by_status && d.do_not_treat_as_final {
            errors.push(format!(
                "model-corrections {}: doNotTreatAsFinal=true requires a pending-model-correction status",
                d.id
            ));
        }
    }

    let mut rule_index = BTreeMap::new();
    let mut index_items: Vec<(&String, &OVal)> = raw_index.iter().map(|(k, v)| (k, v)).collect();
    index_items.sort_by(|a, b| cmp_js_str(a.0, b.0));
    for (rule_id, raw_val) in index_items {
        if !registry.by_id.contains_key(rule_id) {
            errors.push(format!("model-corrections ruleIndex has unknown rule id {rule_id}"));
        }
        let Some(raw_entries) = raw_val.as_arr().filter(|a| !a.is_empty()) else {
            errors.push(format!("model-corrections ruleIndex[{rule_id}] must be a non-empty array"));
            continue;
        };
        let mut entries = Vec::new();
        for raw in raw_entries {
            if raw.as_obj().is_none() {
                errors.push(format!("model-corrections ruleIndex[{rule_id}] contains a non-object entry"));
                continue;
            }
            let Some(eid) = raw.get("id").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) else {
                errors.push(format!("model-corrections ruleIndex[{rule_id}] entry missing id"));
                continue;
            };
            let Some(d) = decision_by_id.get(eid) else {
                errors.push(format!("model-corrections ruleIndex[{rule_id}] references unknown decision {eid}"));
                continue;
            };
            if !is_non_empty_str(raw.get("status")) {
                errors.push(format!("model-corrections ruleIndex[{rule_id}][{eid}] missing status"));
            }
            if let Some(flag) = raw.get("doNotTreatAsFinal") {
                if flag.as_bool().is_none() {
                    errors.push(format!(
                        "model-corrections ruleIndex[{rule_id}][{eid}] doNotTreatAsFinal must be boolean when present"
                    ));
                }
            }
            let status = raw.get("status").and_then(OVal::as_str).unwrap_or("").to_string();
            let do_not_treat_as_final = raw.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true);
            if status != d.status {
                errors.push(format!(
                    "model-corrections ruleIndex[{rule_id}][{eid}] status does not match decision status"
                ));
            }
            if do_not_treat_as_final != d.do_not_treat_as_final {
                errors.push(format!(
                    "model-corrections ruleIndex[{rule_id}][{eid}] doNotTreatAsFinal does not match decision"
                ));
            }
            if !d.rules.contains(rule_id) {
                errors.push(format!(
                    "model-corrections ruleIndex[{rule_id}][{eid}] rule is not listed in decision {}.rules",
                    d.id
                ));
            }
            entries.push(McIndexEntry {
                id: eid.to_string(),
                status,
                do_not_treat_as_final,
            });
        }
        entries.sort_by(|a, b| cmp_js_str(&a.id, &b.id));
        let mut seen_ids = BTreeSet::new();
        for e in &entries {
            if !seen_ids.insert(e.id.as_str()) {
                errors.push(format!(
                    "model-corrections ruleIndex[{rule_id}] duplicate decision {}",
                    e.id
                ));
            }
        }
        rule_index.insert(rule_id.clone(), entries);
    }

    for d in &decisions {
        for rule_id in &d.rules {
            let ok = rule_index
                .get(rule_id)
                .is_some_and(|entries| entries.iter().any(|e| e.id == d.id));
            if !ok {
                errors.push(format!(
                    "model-corrections coverage: decision {} rule {rule_id} missing from ruleIndex",
                    d.id
                ));
            }
        }
    }

    let mut all_rule_ids: Vec<String> = rule_index.keys().cloned().collect();
    sort_js(&mut all_rule_ids);
    let mut pending_model_correction = Vec::new();
    let mut open = Vec::new();
    let mut follow_up = Vec::new();
    let mut no_change = Vec::new();
    let mut by_status_map: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_decision_map: BTreeMap<String, u64> = BTreeMap::new();
    for d in &decisions {
        by_decision_map.insert(d.id.clone(), 0);
    }
    for rule_id in &all_rule_ids {
        let entries = &rule_index[rule_id];
        let is_pending = entries.iter().any(|e| e.do_not_treat_as_final || is_pending_status(&e.status));
        let is_follow = !is_pending && entries.iter().any(|e| is_follow_up_status(&e.status));
        let is_op = !is_pending && !is_follow && entries.iter().any(|e| is_open_status(&e.status));
        if is_pending {
            pending_model_correction.push(rule_id.clone());
        } else if is_follow {
            follow_up.push(rule_id.clone());
        } else if is_op {
            open.push(rule_id.clone());
        } else {
            no_change.push(rule_id.clone());
        }
        for e in entries {
            *by_status_map.entry(e.status.clone()).or_insert(0) += 1;
            *by_decision_map.entry(e.id.clone()).or_insert(0) += 1;
        }
    }
    for d in &decisions {
        if !d.do_not_treat_as_final {
            continue;
        }
        for rule_id in &d.rules {
            if let Some(entry) = rule_index.get(rule_id).and_then(|v| v.iter().find(|e| e.id == d.id)) {
                if !entry.do_not_treat_as_final {
                    errors.push(format!(
                        "model-corrections {} ruleIndex entry for {rule_id} must be doNotTreatAsFinal=true",
                        d.id
                    ));
                }
            }
        }
    }

    let mut status_keys: Vec<String> = by_status_map.keys().cloned().collect();
    sort_js(&mut status_keys);
    let by_status = OVal::Obj(
        status_keys
            .into_iter()
            .map(|k| {
                let v = by_status_map[&k];
                (k, OVal::UInt(v))
            })
            .collect(),
    );
    decisions.sort_by(|a, b| cmp_js_str(&a.id, &b.id));
    let by_decision = OVal::Obj(
        decisions
            .iter()
            .map(|d| (d.id.clone(), OVal::UInt(by_decision_map[&d.id])))
            .collect(),
    );

    let totals = OVal::obj_from(vec![
        ("decisions", OVal::UInt(decisions.len() as u64)),
        ("rulesWithDecision", OVal::UInt(all_rule_ids.len() as u64)),
        ("pendingModelCorrection", OVal::Arr(pending_model_correction.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("pendingModelCorrectionCount", OVal::UInt(pending_model_correction.len() as u64)),
        ("open", OVal::Arr(open.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("openCount", OVal::UInt(open.len() as u64)),
        ("followUp", OVal::Arr(follow_up.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("followUpCount", OVal::UInt(follow_up.len() as u64)),
        ("noChange", OVal::Arr(no_change.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("noChangeCount", OVal::UInt(no_change.len() as u64)),
        ("byStatus", by_status),
        ("byDecision", by_decision),
    ]);

    Ok(ModelCorrectionsData {
        decisions,
        decision_by_id,
        rule_index,
        totals,
        pending_model_correction,
        errors,
    })
}

fn model_correction_for(rule_id: &str, mc: &ModelCorrectionsData) -> OVal {
    let Some(entries) = mc.rule_index.get(rule_id).filter(|v| !v.is_empty()) else {
        return OVal::obj_from(vec![
            ("decisionIds", OVal::Arr(Vec::new())),
            ("statuses", OVal::Arr(Vec::new())),
            ("doNotTreatAsFinal", OVal::Bool(false)),
            ("summary", OVal::str("no lead decision recorded")),
        ]);
    };
    let do_not_treat = entries
        .iter()
        .any(|e| e.do_not_treat_as_final || is_pending_status(&e.status));
    let parts: Vec<String> = entries
        .iter()
        .map(|e| {
            let topic = mc
                .decision_by_id
                .get(&e.id)
                .map(|d| d.topic.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&e.id);
            format!("{}: {topic}", e.id)
        })
        .collect();
    let mut summary = parts.join("; ");
    if do_not_treat {
        summary = format!("pending model correction - do not treat current model as final. {summary}");
    }
    OVal::obj_from(vec![
        ("decisionIds", OVal::Arr(entries.iter().map(|e| OVal::str(e.id.as_str())).collect())),
        ("statuses", OVal::Arr(entries.iter().map(|e| OVal::str(e.status.as_str())).collect())),
        ("doNotTreatAsFinal", OVal::Bool(do_not_treat)),
        ("summary", OVal::str(summary)),
    ])
}

#[derive(Clone, Copy, Default)]
struct AdapterCounts {
    vectors: u64,
    executed: u64,
    pass: u64,
    fail: u64,
    unsupported: u64,
    supported: u64,
}

struct AdapterSource {
    rules: Vec<String>,
    counts_available: bool,
    counts: BTreeMap<String, AdapterCounts>,
    origin: String,
    file: Option<String>,
}

fn parse_adapter_doc(doc: &OVal, label: &str) -> Result<(Vec<String>, bool, BTreeMap<String, AdapterCounts>, Vec<String>), String> {
    if doc.as_obj().is_none() {
        return Err(format!("{label} is not a JSON object"));
    }
    let Some(rules_arr) = doc.get("rules").and_then(OVal::as_arr) else {
        return Err(format!("{label} has no rules[]"));
    };
    if rules_arr.iter().all(|r| r.as_str().is_some()) {
        if !rules_arr.iter().all(|r| is_non_empty_str(Some(r))) {
            return Err(format!("{label} contains an invalid rule entry"));
        }
        let mut set = BTreeSet::new();
        for r in rules_arr {
            if let Some(s) = r.as_str() {
                set.insert(s.to_string());
            }
        }
        let mut rules: Vec<String> = set.into_iter().collect();
        sort_js(&mut rules);
        return Ok((rules, false, BTreeMap::new(), Vec::new()));
    }
    if !rules_arr.iter().all(|r| r.as_obj().is_some() && r.get("ruleId").and_then(OVal::as_str).is_some()) {
        return Err(format!("{label} rules[] is neither ruleId strings nor rule objects"));
    }
    let mut errors = Vec::new();
    let has_counts = rules_arr
        .iter()
        .any(|r| r.get("pass").and_then(OVal::as_f64).is_some() && r.get("fail").and_then(OVal::as_f64).is_some());
    let has_has_adapter = rules_arr.iter().any(|r| r.get("hasAdapter").and_then(OVal::as_bool).is_some());
    let has_executed = rules_arr.iter().any(|r| r.get("executed").and_then(OVal::as_f64).is_some());
    let mut registered_set = BTreeSet::new();
    let mut counts = BTreeMap::new();

    let int_field = |row: &OVal, key: &str, rule_id: &str, required: bool, errors: &mut Vec<String>| -> u64 {
        match row.get(key) {
            None => {
                if required {
                    errors.push(format!("{label} rule {rule_id}: missing {key}"));
                }
                0
            }
            Some(v) if v.is_non_negative_int() => v.as_u64().unwrap_or(0),
            _ => {
                errors.push(format!("{label} rule {rule_id}: {key} must be a non-negative integer"));
                0
            }
        }
    };

    for r in rules_arr {
        let Some(rule_id) = r.get("ruleId").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) else {
            errors.push(format!("{label} contains an invalid rule entry"));
            continue;
        };
        let reg = if has_has_adapter {
            r.get("hasAdapter").and_then(OVal::as_bool) == Some(true)
        } else if has_executed {
            r.get("executed").and_then(OVal::as_f64).unwrap_or(0.0) > 0.0
        } else {
            true
        };
        if reg {
            registered_set.insert(rule_id.to_string());
        }
        if has_counts {
            let vectors = int_field(r, "vectors", rule_id, false, &mut errors);
            let executed = int_field(r, "executed", rule_id, false, &mut errors);
            let pass = int_field(r, "pass", rule_id, true, &mut errors);
            let fail = int_field(r, "fail", rule_id, true, &mut errors);
            let unsupported = int_field(r, "unsupported", rule_id, false, &mut errors);
            let supported = match r.get("supported") {
                None => pass + fail,
                Some(_) => int_field(r, "supported", rule_id, false, &mut errors),
            };
            if supported != pass + fail {
                errors.push(format!(
                    "{label} rule {rule_id}: supported ({supported}) != pass+fail ({})",
                    pass + fail
                ));
            }
            if executed != supported + unsupported {
                errors.push(format!(
                    "{label} rule {rule_id}: executed ({executed}) != supported+unsupported ({})",
                    supported + unsupported
                ));
            }
            if !reg && (executed > 0 || supported > 0 || unsupported > 0) {
                errors.push(format!("{label} rule {rule_id}: non-adapter row has execution counts"));
            }
            counts.insert(
                rule_id.to_string(),
                AdapterCounts {
                    vectors,
                    executed,
                    pass,
                    fail,
                    unsupported,
                    supported,
                },
            );
        }
    }
    let mut rules: Vec<String> = registered_set.into_iter().collect();
    sort_js(&mut rules);
    if has_counts {
        for rule_id in &rules {
            if !counts.contains_key(rule_id) {
                errors.push(format!("{label} missing counts row for registered adapter rule {rule_id}"));
            }
        }
    }
    Ok((rules, has_counts, counts, errors))
}

fn resolve_adapter_rules(root: &Path, adapters_file: Option<&str>) -> Result<(AdapterSource, Vec<String>), String> {
    let resolved = if let Some(raw) = adapters_file {
        let p = Path::new(raw);
        if p.is_absolute() {
            if !p.exists() {
                return Err(format!("missing --adapters-file {raw}"));
            }
            Some(p.to_path_buf())
        } else {
            let from_cwd = std::env::current_dir()
                .map_err(|e| e.to_string())?
                .join(raw);
            if from_cwd.exists() {
                Some(from_cwd)
            } else {
                let from_root = root.join(raw);
                if from_root.exists() {
                    Some(from_root)
                } else {
                    return Err(format!("missing --adapters-file {raw}"));
                }
            }
        }
    } else {
        let default_path = root.join(REL_ADAPTER_RESULTS);
        if default_path.exists() {
            Some(default_path)
        } else {
            None
        }
    };

    if let Some(file) = resolved {
        let label = rel_display(root, &file);
        let (_, doc) = read_ordered_json(&file)?;
        let (rules, counts_available, counts, errors) = parse_adapter_doc(&doc, &label)?;
        return Ok((
            AdapterSource {
                rules,
                counts_available,
                counts,
                origin: "file".to_string(),
                file: Some(label),
            },
            errors,
        ));
    }

    // In-process fallback matching `--list-supported` when no adapter-results.json exists.
    let list_json = crate::list_supported_json(&root.join(REL_ORACLE_DIR))?;
    let doc = crate::json_util::parse_ordered_json(&list_json)?;
    let (rules, counts_available, counts, errors) =
        parse_adapter_doc(&doc, "in-process --list-supported output")?;
    Ok((
        AdapterSource {
            rules,
            counts_available,
            counts,
            origin: "in-process".to_string(),
            file: None,
        },
        errors,
    ))
}

fn str_list(v: Option<&OVal>) -> Vec<String> {
    v.and_then(OVal::as_arr)
        .map(|arr| {
            arr.iter()
                .filter_map(OVal::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn classify_rule(
    pure_core_len: usize,
    runtime_len: usize,
    has_ref_impl_gap: bool,
    is_data_audit: bool,
    has_existing: bool,
    adapter_supported: u64,
) -> &'static str {
    if has_existing || adapter_supported > 0 {
        "vector-executable"
    } else if pure_core_len == 0 && has_ref_impl_gap {
        "known-divergence"
    } else if pure_core_len > 0 {
        "uncovered"
    } else if is_data_audit {
        "data-only"
    } else if runtime_len > 0 {
        "runtime-path"
    } else {
        "model-only"
    }
}

fn handoff_priority_for(clazz: &str, gap_status: &str) -> &'static str {
    if clazz != "uncovered" && clazz != "runtime-path" {
        return "none";
    }
    match gap_status {
        "open" => "P0",
        "partial" => "P1",
        "closed" => "P2",
        _ => "P1",
    }
}

fn adapter_reason_note(registered: bool, counts_available: bool, c: AdapterCounts) -> Option<String> {
    if !registered {
        return None;
    }
    if !counts_available {
        return Some(
            "adapter registered but adapter counts are unavailable (list-supported-only adapter input; adapter-results required for classification); treated as supported=0"
                .to_string(),
        );
    }
    if c.supported > 0 {
        Some(format!(
            "l2-c4-conformance adapter supported {}/{} vectors (pass {}, fail {}, unsupported {})",
            c.supported, c.vectors, c.pass, c.fail, c.unsupported
        ))
    } else {
        Some(format!(
            "adapter registered but all {} vectors are Unsupported (shape/runtime limitation)",
            c.vectors
        ))
    }
}

struct MappingRule {
    rule_id: String,
    domain: String,
    gap_status: String,
    issue: Option<String>,
    conformance_class: String,
    reason: String,
    known_divergences: usize,
    handoff_priority: String,
    model_correction: OVal,
    oracle_vectors: u64,
    oracle_vectors_executable: u64,
    oracle_vectors_file_level: u64,
    existing_tests: Vec<String>,
    adapter_registered: bool,
    adapter_counts: AdapterCounts,
    json: OVal,
}

fn build_mapping(
    registry: &Registry,
    oracle_index: &OracleIndex,
    rule_oracle: &BTreeMap<String, RuleOracleInfo>,
    coverage: &CoverageData,
    adapter: &AdapterSource,
    mc: &ModelCorrectionsData,
) -> (OVal, Vec<MappingRule>, BTreeMap<String, u64>, Vec<(String, u64, BTreeMap<String, u64>)>) {
    let adapter_set: BTreeSet<&str> = adapter.rules.iter().map(String::as_str).collect();
    let test_by_name: BTreeMap<&str, &CoverageTest> =
        coverage.tests.iter().map(|t| (t.test.as_str(), t)).collect();
    let mut rules = Vec::new();

    for raw in &registry.rules {
        let rule_id = raw.get("id").and_then(OVal::as_str).unwrap_or("");
        let domain = raw.get("domain").and_then(OVal::as_str).unwrap_or("");
        let title = raw.get("title").and_then(OVal::as_str).unwrap_or("");
        let classification = raw.get("classification").and_then(OVal::as_str).unwrap_or("");
        let lean_status = raw.get("leanStatus").and_then(OVal::as_str).unwrap_or("");
        let gap_status = raw.get("gapStatus").and_then(OVal::as_str).unwrap_or("");
        let issue = raw
            .get("issue")
            .and_then(OVal::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let oracle_info = &rule_oracle[rule_id];
        let mut existing_tests: Vec<String> = coverage
            .tests
            .iter()
            .filter(|t| t.rules.iter().any(|x| x == rule_id))
            .map(|t| t.test.clone())
            .collect();
        sort_js(&mut existing_tests);
        let adapter_registered = adapter_set.contains(rule_id);
        let adapter_counts = if adapter_registered && adapter.counts_available {
            adapter.counts.get(rule_id).copied().unwrap_or_default()
        } else {
            AdapterCounts::default()
        };

        let mut tested_files = BTreeSet::new();
        for name in &existing_tests {
            if let Some(t) = test_by_name.get(name.as_str()).filter(|t| t.corpus == "oracle") {
                for f in &t.oracle_files {
                    tested_files.insert(file_basename(f));
                }
            }
        }
        let oracle_vectors = oracle_info.vectors;
        let mut oracle_vectors_file_level: u64 = tested_files
            .iter()
            .map(|base| {
                oracle_index
                    .file_rule_counts
                    .get(base)
                    .and_then(|m| m.get(rule_id))
                    .copied()
                    .unwrap_or(0)
            })
            .sum();
        if oracle_vectors_file_level > oracle_vectors {
            oracle_vectors_file_level = oracle_vectors;
        }
        let mut oracle_vectors_executable: u64 = 0;
        for name in &existing_tests {
            if let Some(t) = test_by_name.get(name.as_str()).filter(|t| t.corpus == "oracle") {
                if let Some(vbr) = &t.vectors_by_rule {
                    oracle_vectors_executable += vbr.get(rule_id).copied().unwrap_or(0);
                }
            }
        }
        if oracle_vectors_executable > oracle_vectors {
            oracle_vectors_executable = oracle_vectors;
        }

        let pure_core = str_list(raw.get("rustImpl").and_then(|v| v.get("pureCore")));
        let runtime = str_list(raw.get("rustImpl").and_then(|v| v.get("runtime")));
        let mut div_class_set = BTreeSet::new();
        let known_divergences_len = raw
            .get("knownDivergences")
            .and_then(OVal::as_arr)
            .map(|arr| {
                for d in arr {
                    if let Some(c) = d.get("classification").and_then(OVal::as_str).filter(|s| !s.trim().is_empty()) {
                        div_class_set.insert(c.to_string());
                    }
                }
                arr.len()
            })
            .unwrap_or(0);
        let mut div_classes: Vec<String> = div_class_set.into_iter().collect();
        sort_js(&mut div_classes);
        let has_ref_impl_gap = div_classes
            .iter()
            .any(|c| matches!(c.as_str(), "reference_divergence" | "implementation_gap" | "runtime_gap"));
        let is_data_audit = classification == "data-verified" || lean_status == "data-invariant";
        let clazz = classify_rule(
            pure_core.len(),
            runtime.len(),
            has_ref_impl_gap,
            is_data_audit,
            !existing_tests.is_empty(),
            adapter_counts.supported,
        );
        let oracle_run: Vec<&str> = existing_tests
            .iter()
            .filter(|n| test_by_name.get(n.as_str()).is_some_and(|t| t.corpus == "oracle"))
            .map(String::as_str)
            .collect();
        let fixture_run: Vec<&str> = existing_tests
            .iter()
            .filter(|n| test_by_name.get(n.as_str()).is_some_and(|t| t.corpus == "fixture"))
            .map(String::as_str)
            .collect();
        let adapter_note = adapter_reason_note(adapter_registered, adapter.counts_available, adapter_counts);

        let reason = if clazz == "vector-executable" {
            let mut parts = Vec::new();
            if !oracle_run.is_empty() {
                let extra = if oracle_vectors_file_level != oracle_vectors_executable {
                    format!(
                        " ({oracle_vectors_file_level} vectors are in linked oracle files; the test filters or audits a subset)"
                    )
                } else {
                    String::new()
                };
                parts.push(format!(
                    "existing oracle-corpus test(s) {} execute {oracle_vectors_executable}/{oracle_vectors} oracle vectors{extra}",
                    oracle_run.join(", ")
                ));
            }
            if !fixture_run.is_empty() {
                let extra = if oracle_run.is_empty() {
                    format!(" (0/{oracle_vectors} oracle vectors executed)")
                } else {
                    String::new()
                };
                parts.push(format!(
                    "existing fixture-corpus test(s) {} exercise this rule; fixture coverage does not execute oracle vectors at vector level{extra}",
                    fixture_run.join(", ")
                ));
            }
            if let Some(ref note) = adapter_note {
                if adapter_counts.supported > 0 {
                    parts.push(note.clone());
                } else {
                    parts.push(format!("{note}; executable only via existing test coverage"));
                }
            }
            format!("vector-executable: {}.", parts.join("; "))
        } else {
            let mut r = match clazz {
                "known-divergence" => {
                    let divs = if div_classes.is_empty() {
                        "none".to_string()
                    } else {
                        div_classes.join(", ")
                    };
                    format!(
                        "known-divergence: no executable pure-core path (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); documented known divergence(s) {divs} (reference_divergence/implementation_gap/runtime_gap present); gapStatus={gap_status}; conformance is intentionally divergence-recorded rather than executable."
                    )
                }
                "uncovered" => format!(
                    "uncovered: pure-core implementation exists ({} symbol(s)) and {oracle_vectors} oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution exists yet; adapter pending. gapStatus={gap_status}.",
                    pure_core.len()
                ),
                "runtime-path" => format!(
                    "runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists ({} symbol(s)) and needs a {} harness. gapStatus={gap_status}.",
                    runtime.len(),
                    harness_for(domain)
                ),
                "data-only" => format!(
                    "data-only: data-audit snapshot rule (classification={classification}, leanStatus={lean_status}) with {oracle_vectors} oracle vector(s) and no executable pure-core formula; verified by data audit rather than formula execution."
                ),
                _ => format!(
                    "model-only: no Rust implementation (rustImpl.pureCore and runtime are empty) and not a data-audit rule; {oracle_vectors} model/oracle vector(s) only (leanStatus={lean_status})."
                ),
            };
            if let Some(ref note) = adapter_note {
                if let Some(stripped) = r.strip_suffix('.') {
                    r = format!("{stripped}; {note}; falls back to {clazz}.");
                } else {
                    r = format!("{r}; {note}; falls back to {clazz}.");
                }
            }
            r
        };

        let handoff_priority = handoff_priority_for(clazz, gap_status);
        let mc_val = model_correction_for(rule_id, mc);
        let oracle_files_oval = OVal::Arr(oracle_info.files.iter().map(|s| OVal::str(s.as_str())).collect());
        let json = OVal::obj_from(vec![
            ("ruleId", OVal::str(rule_id)),
            ("domain", OVal::str(domain)),
            ("title", OVal::str(title)),
            ("classification", OVal::str(classification)),
            ("leanStatus", OVal::str(lean_status)),
            ("gapStatus", OVal::str(gap_status)),
            ("issue", OVal::opt_str(issue.as_deref())),
            ("conformanceClass", OVal::str(clazz)),
            ("reason", OVal::str(reason.as_str())),
            ("knownDivergences", OVal::UInt(known_divergences_len as u64)),
            ("handoffPriority", OVal::str(handoff_priority)),
            ("modelCorrection", mc_val.clone()),
            (
                "rustImpl",
                OVal::obj_from(vec![
                    ("pureCore", OVal::Arr(pure_core.iter().map(|s| OVal::str(s.as_str())).collect())),
                    ("runtime", OVal::Arr(runtime.iter().map(|s| OVal::str(s.as_str())).collect())),
                ]),
            ),
            ("oracleFiles", oracle_files_oval.clone()),
            ("oracleVectors", OVal::UInt(oracle_vectors)),
            ("oracleVectorsExecutable", OVal::UInt(oracle_vectors_executable)),
            ("oracleVectorsFileLevel", OVal::UInt(oracle_vectors_file_level)),
            (
                "executor",
                OVal::obj_from(vec![
                    ("existingTests", OVal::Arr(existing_tests.iter().map(|s| OVal::str(s.as_str())).collect())),
                    ("adapter", OVal::Bool(adapter_registered)),
                    ("adapterRegistered", OVal::Bool(adapter_registered)),
                    ("adapterVectors", OVal::UInt(adapter_counts.vectors)),
                    ("adapterHandled", OVal::UInt(adapter_counts.executed)),
                    ("adapterSupported", OVal::UInt(adapter_counts.supported)),
                    ("adapterPass", OVal::UInt(adapter_counts.pass)),
                    ("adapterFail", OVal::UInt(adapter_counts.fail)),
                    ("adapterUnsupported", OVal::UInt(adapter_counts.unsupported)),
                    ("oracleVectors", OVal::UInt(oracle_vectors)),
                    ("oracleVectorsExecutable", OVal::UInt(oracle_vectors_executable)),
                    ("oracleVectorsFileLevel", OVal::UInt(oracle_vectors_file_level)),
                    ("oracleFiles", oracle_files_oval),
                ]),
            ),
        ]);

        rules.push(MappingRule {
            rule_id: rule_id.to_string(),
            domain: domain.to_string(),
            gap_status: gap_status.to_string(),
            issue,
            conformance_class: clazz.to_string(),
            reason,
            known_divergences: known_divergences_len,
            handoff_priority: handoff_priority.to_string(),
            model_correction: mc_val,
            oracle_vectors,
            oracle_vectors_executable,
            oracle_vectors_file_level,
            existing_tests,
            adapter_registered,
            adapter_counts,
            json,
        });
    }

    rules.sort_by(|a, b| cmp_js_str(&a.domain, &b.domain).then_with(|| cmp_js_str(&a.rule_id, &b.rule_id)));

    let mut domains_set = BTreeSet::new();
    for r in &rules {
        domains_set.insert(r.domain.clone());
    }
    let mut domains: Vec<String> = domains_set.into_iter().collect();
    sort_js(&mut domains);

    let mut by_class: BTreeMap<String, u64> = CLASSES.iter().map(|c| (c.to_string(), 0)).collect();
    let mut by_domain: BTreeMap<String, (u64, BTreeMap<String, u64>)> = domains
        .iter()
        .map(|d| (d.clone(), (0, CLASSES.iter().map(|c| (c.to_string(), 0)).collect())))
        .collect();
    for r in &rules {
        *by_class.entry(r.conformance_class.clone()).or_insert(0) += 1;
        let dd = by_domain.entry(r.domain.clone()).or_insert_with(|| (0, CLASSES.iter().map(|c| (c.to_string(), 0)).collect()));
        dd.0 += 1;
        *dd.1.entry(r.conformance_class.clone()).or_insert(0) += 1;
    }

    let by_class_oval = OVal::Obj(CLASSES.iter().map(|c| (c.to_string(), OVal::UInt(by_class[*c]))).collect());
    let domain_summary: Vec<(String, u64, BTreeMap<String, u64>)> = domains
        .iter()
        .map(|d| (d.clone(), by_domain[d].0, by_domain[d].1.clone()))
        .collect();
    let by_domain_oval = OVal::Obj(
        domain_summary
            .iter()
            .map(|(d, count, classes)| {
                (
                    d.clone(),
                    OVal::obj_from(vec![
                        ("rules", OVal::UInt(*count)),
                        (
                            "byClass",
                            OVal::Obj(CLASSES.iter().map(|c| (c.to_string(), OVal::UInt(classes[*c]))).collect()),
                        ),
                    ]),
                )
            })
            .collect(),
    );

    let tests_oval: Vec<OVal> = coverage
        .tests
        .iter()
        .map(|t| {
            let mut entries = vec![
                ("binary", OVal::str(t.binary.as_str())),
                ("test", OVal::str(t.test.as_str())),
                ("corpus", OVal::str(t.corpus.as_str())),
                ("vectors", OVal::UInt(t.vectors)),
                ("rules", OVal::Arr(t.rules.iter().map(|s| OVal::str(s.as_str())).collect())),
            ];
            if t.corpus == "fixture" {
                entries.push((
                    "fixtures",
                    OVal::Arr(t.fixtures.iter().map(|s| OVal::str(s.as_str())).collect()),
                ));
            } else {
                entries.push((
                    "oracleFiles",
                    OVal::Arr(t.oracle_files.iter().map(|s| OVal::str(s.as_str())).collect()),
                ));
                if let Some(ref vbr) = t.vectors_by_rule {
                    entries.push((
                        "vectorsByRule",
                        OVal::Obj(vbr.iter().map(|(k, v)| (k.clone(), OVal::UInt(*v))).collect()),
                    ));
                }
            }
            OVal::obj_from(entries)
        })
        .collect();

    let existing_test_rules = rules.iter().filter(|r| !r.existing_tests.is_empty()).count() as u64;
    let adapter_rules = rules.iter().filter(|r| r.adapter_registered).count() as u64;
    let adapter_with_exec = rules.iter().filter(|r| r.adapter_counts.supported > 0).count() as u64;
    let adapter_all_unsup = rules
        .iter()
        .filter(|r| r.adapter_registered && r.adapter_counts.supported == 0)
        .count() as u64;
    let adapter_supported_vectors: u64 = rules.iter().map(|r| r.adapter_counts.supported).sum();
    let adapter_unsupported_vectors: u64 = rules.iter().map(|r| r.adapter_counts.unsupported).sum();
    let adapter_pass: u64 = rules.iter().map(|r| r.adapter_counts.pass).sum();
    let adapter_fail: u64 = rules.iter().map(|r| r.adapter_counts.fail).sum();
    let adapter_handled_vectors: u64 = rules.iter().map(|r| r.adapter_counts.executed).sum();
    let handoff_p0 = rules.iter().filter(|r| r.handoff_priority == "P0").count() as u64;
    let handoff_p1 = rules.iter().filter(|r| r.handoff_priority == "P1").count() as u64;
    let handoff_p2 = rules.iter().filter(|r| r.handoff_priority == "P2").count() as u64;
    let existing_oracle_exec: u64 = rules.iter().map(|r| r.oracle_vectors_executable).sum();
    let existing_oracle_file: u64 = rules.iter().map(|r| r.oracle_vectors_file_level).sum();

    let totals = OVal::obj_from(vec![
        ("rules", OVal::UInt(rules.len() as u64)),
        ("byClass", by_class_oval),
        ("byDomain", by_domain_oval),
        ("oracleFiles", OVal::UInt(oracle_index.names.len() as u64)),
        ("oracleVectors", OVal::UInt(oracle_index.total_vectors)),
        ("existingTestRules", OVal::UInt(existing_test_rules)),
        ("adapterRules", OVal::UInt(adapter_rules)),
        ("adapterRulesWithExecution", OVal::UInt(adapter_with_exec)),
        ("adapterRulesAllUnsupported", OVal::UInt(adapter_all_unsup)),
        ("adapterSupportedVectors", OVal::UInt(adapter_supported_vectors)),
        ("adapterUnsupportedVectors", OVal::UInt(adapter_unsupported_vectors)),
        ("adapterPass", OVal::UInt(adapter_pass)),
        ("adapterFail", OVal::UInt(adapter_fail)),
        ("adapterHandledVectors", OVal::UInt(adapter_handled_vectors)),
        ("uncovered", OVal::UInt(by_class["uncovered"])),
        ("handoffP0", OVal::UInt(handoff_p0)),
        ("handoffP1", OVal::UInt(handoff_p1)),
        ("handoffP2", OVal::UInt(handoff_p2)),
        ("existingOracleExecutedVectors", OVal::UInt(existing_oracle_exec)),
        ("existingOracleFileLevelVectors", OVal::UInt(existing_oracle_file)),
        ("modelCorrections", mc.totals.clone()),
    ]);

    let mapping = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        (
            "source",
            OVal::obj_from(vec![
                ("registry", OVal::str(REL_REGISTRY)),
                ("oracleVectorsDir", OVal::str(REL_ORACLE_DIR)),
                ("existingTestCoverage", OVal::str(REL_COVERAGE)),
                ("modelCorrections", OVal::str(REL_MODEL_CORRECTIONS)),
                ("generator", OVal::str(REL_GENERATOR)),
                (
                    "adapterList",
                    OVal::obj_from(vec![
                        ("command", OVal::str(ADAPTER_COMMAND)),
                        ("rules", OVal::Arr(adapter.rules.iter().map(|s| OVal::str(s.as_str())).collect())),
                        ("count", OVal::UInt(adapter.rules.len() as u64)),
                        ("countsAvailable", OVal::Bool(adapter.counts_available)),
                    ]),
                ),
                (
                    "determinism",
                    OVal::str("No timestamps, commit SHAs or machine paths; rules sorted by domain+ruleId; lists sorted; 2-space JSON with trailing newline."),
                ),
            ]),
        ),
        ("totals", totals),
        ("rules", OVal::Arr(rules.iter().map(|r| r.json.clone()).collect())),
        ("tests", OVal::Arr(tests_oval)),
    ]);

    (mapping, rules, by_class, domain_summary)
}

fn render_markdown(
    mapping: &OVal,
    rules: &[MappingRule],
    by_class: &BTreeMap<String, u64>,
    domain_summary: &[(String, u64, BTreeMap<String, u64>)],
    mc: &ModelCorrectionsData,
    counts_available: bool,
) -> String {
    let t = mapping.get_or_null("totals");
    let total_rules = t.get("rules").and_then(OVal::as_u64).unwrap_or(0);
    let oracle_files = t.get("oracleFiles").and_then(OVal::as_u64).unwrap_or(0);
    let oracle_vectors = t.get("oracleVectors").and_then(OVal::as_u64).unwrap_or(0);
    let existing_test_rules = t.get("existingTestRules").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_rules = t.get("adapterRules").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_with_exec = t.get("adapterRulesWithExecution").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_all_unsup = t.get("adapterRulesAllUnsupported").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_handled = t.get("adapterHandledVectors").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_supported = t.get("adapterSupportedVectors").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_pass = t.get("adapterPass").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_fail = t.get("adapterFail").and_then(OVal::as_u64).unwrap_or(0);
    let adapter_unsup = t.get("adapterUnsupportedVectors").and_then(OVal::as_u64).unwrap_or(0);
    let existing_oracle_file = t.get("existingOracleFileLevelVectors").and_then(OVal::as_u64).unwrap_or(0);
    let existing_oracle_exec = t.get("existingOracleExecutedVectors").and_then(OVal::as_u64).unwrap_or(0);
    let tests_len = mapping.get("tests").and_then(OVal::as_arr).map_or(0, <[OVal]>::len);
    let mc_decisions_len = mc.decisions.len();
    let mc_rules_with_dec = mc.totals.get("rulesWithDecision").and_then(OVal::as_u64).unwrap_or(0);

    let mut out = Vec::new();
    out.push("# C4 Conformance Mapping".to_string());
    out.push(String::new());
    out.push(format!("Generated deterministically by `{REL_GENERATOR} --write` from:"));
    out.push(format!("- `{REL_REGISTRY}` ({total_rules} rules)"));
    out.push(format!("- `{REL_ORACLE_DIR}/*.json` ({oracle_files} files, {oracle_vectors} vectors)"));
    out.push(format!("- `{REL_COVERAGE}` ({tests_len} existing tests, {existing_test_rules} rules)"));
    out.push(format!("- `{REL_MODEL_CORRECTIONS}` ({mc_decisions_len} lead decisions, {mc_rules_with_dec} rules)"));
    out.push(format!("- adapter list: `{ADAPTER_COMMAND}` (or `conformance/adapter-results.json` / `--adapters-file`; per-rule execution counts come from adapter-results when available)"));
    out.push(String::new());
    out.push("Do not edit this file by hand; change inputs and run `--write`, then verify with `--check`.".to_string());
    out.push(String::new());
    out.push("## Totals by domain and conformance class".to_string());
    out.push(String::new());
    out.push(format!("| Domain | Rules | {} | Existing-test rules | Adapter reg. | Adapter exec. | Oracle vectors | Existing oracle executed |", CLASSES.join(" | ")));
    out.push(format!("| --- | ---: | {} | ---: | ---: | ---: | ---: | ---: |", CLASSES.iter().map(|_| "---:").collect::<Vec<_>>().join(" | ")));
    for (d, d_rules, d_classes) in domain_summary {
        let rs: Vec<&MappingRule> = rules.iter().filter(|r| r.domain == *d).collect();
        let ex_oracle_rules = rs.iter().filter(|r| r.oracle_vectors_executable > 0).count();
        let ex_oracle_vecs: u64 = rs.iter().map(|r| r.oracle_vectors_executable).sum();
        let ex_test_cnt = rs.iter().filter(|r| !r.existing_tests.is_empty()).count();
        let ad_reg_cnt = rs.iter().filter(|r| r.adapter_registered).count();
        let ad_exec_cnt = rs.iter().filter(|r| r.adapter_counts.supported > 0).count();
        let o_vecs: u64 = rs.iter().map(|r| r.oracle_vectors).sum();
        let class_cells = CLASSES.iter().map(|c| d_classes[*c].to_string()).collect::<Vec<_>>().join(" | ");
        out.push(format!("| {d} | {d_rules} | {class_cells} | {ex_test_cnt} | {ad_reg_cnt} | {ad_exec_cnt} | {o_vecs} | {ex_oracle_rules} rules / {ex_oracle_vecs} vectors |"));
    }
    let tot_oracle_rules = rules.iter().filter(|r| r.oracle_vectors_executable > 0).count();
    let tot_oracle_vecs: u64 = rules.iter().map(|r| r.oracle_vectors_executable).sum();
    let tot_class_cells = CLASSES.iter().map(|c| by_class[*c].to_string()).collect::<Vec<_>>().join(" | ");
    out.push(format!("| **Total** | {total_rules} | {tot_class_cells} | {existing_test_rules} | {adapter_rules} | {adapter_with_exec} | {oracle_vectors} | {tot_oracle_rules} rules / {tot_oracle_vecs} vectors |"));
    out.push(String::new());
    out.push("`Adapter reg.` = registered adapters (`--list-supported` / `adapter-results.json` `hasAdapter=true`); `Adapter exec.` = registered adapters with supported (pass+fail) > 0. Registration alone with all vectors Unsupported is NOT executable coverage (see below).".to_string());
    out.push(String::new());
    out.push(format!("`Existing oracle executed` counts oracle vectors actually executed by existing oracle-corpus tests (`existing-test-coverage.json` `vectorsByRule`); file-level vectors in linked oracle files: **{existing_oracle_file}** (difference from executed: tests that filter or audit a subset, e.g. `karma-exp-wash.json` 16 file vectors -> 2 executed by `karma_death_wash_vectors_match_rust`)."));
    out.push(String::new());
    out.push("## Oracle vector execution coverage".to_string());
    out.push(String::new());
    let fixture_only = existing_test_rules.saturating_sub(tot_oracle_rules as u64);
    let pct = if oracle_vectors > 0 {
        format!("{:.1}", (tot_oracle_vecs as f64 / oracle_vectors as f64) * 100.0)
    } else {
        "0.0".to_string()
    };
    out.push(format!("- Oracle corpus: **{oracle_files}** files, **{oracle_vectors}** vectors across **{total_rules}** rules."));
    out.push(format!("- Executed by existing oracle-corpus Rust tests: **{tot_oracle_vecs}** vectors ({pct}%) across **{tot_oracle_rules}** rules (file-level vectors in linked oracle files: **{existing_oracle_file}**)."));
    out.push(format!("- Existing-test rules covered only at fixture level (oracle vectors not executed at vector level): **{fixture_only}** rules."));
    out.push(format!("- Adapter registration vs execution: **{adapter_rules}** registered adapters; **{adapter_with_exec}** have adapter execution (at least one supported pass+fail vector); **{adapter_all_unsup}** registered adapters return Unsupported for all their vectors (shape/runtime limitation; NOT executable adapter coverage)."));
    if counts_available {
        out.push(format!("- Adapter vector outcomes (registered adapters): **{adapter_handled}** vectors handled (including Unsupported); **{adapter_supported}** supported (pass **{adapter_pass}**, fail **{adapter_fail}**); **{adapter_unsup}** Unsupported."));
        out.push("- **Registered is not executable**: `vector-executable` requires an existing Rust test covering the rule OR adapter `supported > 0`. A registered adapter whose vectors are all Unsupported falls through to its fallback class (or stays executable only via existing Rust test coverage); see the all-unsupported adapter table below.".to_string());
    } else {
        out.push(format!("- Adapter execution counts are unavailable (list-supported-only input): all {adapter_rules} registered adapters are treated as `supported=0` (not executable) and fall through unless an existing Rust test covers the rule. Supply adapter-results (`--out` / `adapter-results.json`) for executable adapter classification."));
    }
    out.push(format!("- Rules with any existing-test coverage: **{existing_test_rules}**; rules with adapter registration: **{adapter_rules}**; rules with adapter execution (supported > 0): **{adapter_with_exec}**."));
    out.push(String::new());
    out.push("### Oracle execution by domain".to_string());
    out.push(String::new());
    out.push("| Domain | Oracle vectors | Existing oracle executed | Existing oracle rules | Adapter reg. | Adapter exec. |".to_string());
    out.push("| --- | ---: | ---: | ---: | ---: | ---: |".to_string());
    for (d, _, _) in domain_summary {
        let rs: Vec<&MappingRule> = rules.iter().filter(|r| r.domain == *d).collect();
        let ov: u64 = rs.iter().map(|r| r.oracle_vectors).sum();
        let exv: u64 = rs.iter().map(|r| r.oracle_vectors_executable).sum();
        let exr = rs.iter().filter(|r| r.oracle_vectors_executable > 0).count();
        let adr = rs.iter().filter(|r| r.adapter_registered).count();
        let ade = rs.iter().filter(|r| r.adapter_counts.supported > 0).count();
        out.push(format!("| {d} | {ov} | {exv} | {exr} | {adr} | {ade} |"));
    }
    out.push(String::new());
    if counts_available {
        let all_unsup_rules: Vec<&MappingRule> = rules
            .iter()
            .filter(|r| r.adapter_registered && r.adapter_counts.supported == 0)
            .collect();
        out.push(format!("### Registered adapters with all vectors Unsupported ({})", all_unsup_rules.len()));
        out.push(String::new());
        out.push("These adapters are registered (`hasAdapter=true`) but every vector they handle is `Unsupported` (shape/runtime limitation). They are **not executable adapter coverage**; each rule falls through to its fallback class per the precedence (or remains executable only through existing Rust test coverage). Unsupported-shape / handoff items:".to_string());
        out.push(String::new());
        out.push("| Rule | Domain | Vectors | Unsupported | Fallback class | Note |".to_string());
        out.push("| --- | --- | ---: | ---: | --- | --- |".to_string());
        let mut tot_u_vecs = 0u64;
        for r in &all_unsup_rules {
            tot_u_vecs += r.adapter_counts.vectors;
            let note = if r.conformance_class == "vector-executable" {
                "adapter itself all Unsupported; executable only via existing Rust test coverage".to_string()
            } else if r.handoff_priority != "none" {
                format!("falls through to {} ({} handoff)", r.conformance_class, r.handoff_priority)
            } else if r.known_divergences > 0 {
                format!("falls through to {} (known divergence; not executable)", r.conformance_class)
            } else {
                format!("falls through to {} (not executable)", r.conformance_class)
            };
            out.push(format!("| `{}` | {} | {} | {} | {} | {} |", r.rule_id, r.domain, r.adapter_counts.vectors, r.adapter_counts.unsupported, r.conformance_class, md_cell(&note)));
        }
        out.push(String::new());
        out.push(format!("Totals for these adapters: **{}** registered adapters, **{tot_u_vecs}** vectors, all Unsupported; excluded from `adapterRulesWithExecution` and from adapter-executable coverage.", all_unsup_rules.len()));
        out.push(String::new());
    }

    out.push("## Model correction status (lead decisions)".to_string());
    out.push(String::new());
    out.push(format!("Source: `{REL_MODEL_CORRECTIONS}` ({mc_decisions_len} decisions, {mc_rules_with_dec} rules). Public-safe summaries; authoritative decision wording lives in the reference-arbitration/DEC register."));
    out.push(String::new());
    let pending_decisions: Vec<&McDecision> = mc
        .decisions
        .iter()
        .filter(|d| d.do_not_treat_as_final || is_pending_status(&d.status))
        .collect();
    if !pending_decisions.is_empty() {
        let label = pending_decisions
            .iter()
            .map(|d| format!("{} {}", d.id, d.topic.split('(').next().unwrap_or("").trim()))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!("> **Pending model correction ({label}): do not treat the current model or oracle vectors as final for the rules listed below.** The current models and oracle vectors are provisional until pending status is flipped and the refresh is regenerated; pending state is data-driven from model-corrections.json."));
    } else {
        out.push("> **No pending model corrections:** every recorded model decision is final in this baseline.".to_string());
    }
    out.push(String::new());
    let pending_list = if mc.pending_model_correction.is_empty() {
        "_none_".to_string()
    } else {
        mc.pending_model_correction.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ")
    };
    out.push(format!("Pending-model-correction rules ({}): {pending_list}.", mc.pending_model_correction.len()));
    out.push(String::new());
    out.push("| ID | Status | Do not treat as final? | Rules | Summary (public-safe) |".to_string());
    out.push("| --- | --- | --- | --- | --- |".to_string());
    for d in &mc.decisions {
        let is_p = d.do_not_treat_as_final || is_pending_status(&d.status);
        let flag = if is_p { "**yes - pending model correction; do not treat current model as final**" } else { "no" };
        let rlist = d.rules.iter().map(|r| format!("`{r}`")).collect::<Vec<_>>().join(", ");
        out.push(format!("| {} | {} | {flag} | {} | {} |", d.id, md_cell(&d.status), md_cell(&rlist), md_cell(&d.summary)));
    }
    out.push(String::new());
    out.push(format!("Coordination note: some coordination messages use the shorthand \"party D-07\"; in this table and in `{REL_MODEL_CORRECTIONS}` the party rewards decision is **D-08** (D-07 is `exp.exp_mul_application`)."));
    out.push(String::new());
    let fmt_list = |key: &str| -> String {
        let items = str_list(mc.totals.get(key));
        if items.is_empty() {
            "none".to_string()
        } else {
            items.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ")
        }
    };
    let open_cnt = mc.totals.get("openCount").and_then(OVal::as_u64).unwrap_or(0);
    let follow_cnt = mc.totals.get("followUpCount").and_then(OVal::as_u64).unwrap_or(0);
    let nc_cnt = mc.totals.get("noChangeCount").and_then(OVal::as_u64).unwrap_or(0);
    out.push(format!("Other model-correction counts: open={open_cnt} ({}); follow-up={follow_cnt} ({}); no-change={nc_cnt} ({}).", fmt_list("open"), fmt_list("followUp"), fmt_list("noChange")));
    out.push(String::new());
    let by_status_str = mc
        .totals
        .get("byStatus")
        .and_then(OVal::as_obj)
        .map(|entries| {
            entries
                .iter()
                .map(|(st, cnt)| format!("{} - {st}", cnt.as_u64().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    out.push(format!("By status (rule assignments; a rule may appear under more than one decision status): {by_status_str}."));
    out.push(String::new());
    let pending_ids_label = if pending_decisions.is_empty() {
        "none".to_string()
    } else {
        pending_decisions.iter().map(|d| d.id.as_str()).collect::<Vec<_>>().join(", ")
    };
    out.push(format!("Status buckets: pending (doNotTreatAsFinal or pending-model-correction status; currently {pending_ids_label}) > follow-up (status mentions follow-up/parity/verify) > open (status mentions open) > no-change; each rule is counted in one bucket, while the by-status tally counts every rule-decision assignment."));
    out.push(String::new());
    if !pending_decisions.is_empty() {
        out.push(format!("After the reference-arbitration and model-correction changes land, regenerate mapping/report and reclassify the affected rules; pending model-correction mismatches and handoff entries ({pending_ids_label}) remain provisional until then."));
    } else {
        out.push("No model-correction rules are pending in this baseline; after any future reference-arbitration or model-correction change, regenerate mapping/report and reclassify the affected rules.".to_string());
    }
    out.push(String::new());

    out.push("## Handoff lists".to_string());
    out.push(String::new());
    out.push("`handoffPriority` is assigned only to `uncovered` (adapter pending) and `runtime-path` (runtime harness needed): P0 = gapStatus open, P1 = partial, P2 = closed. All other classes are `none`.".to_string());
    out.push(String::new());
    let p0 = t.get("handoffP0").and_then(OVal::as_u64).unwrap_or(0);
    let p1 = t.get("handoffP1").and_then(OVal::as_u64).unwrap_or(0);
    let p2 = t.get("handoffP2").and_then(OVal::as_u64).unwrap_or(0);
    let uncov = t.get("uncovered").and_then(OVal::as_u64).unwrap_or(0);
    out.push(format!("Totals: P0={p0}, P1={p1}, P2={p2} (uncovered={uncov})."));
    out.push(String::new());
    let pending_set: BTreeSet<&str> = mc.pending_model_correction.iter().map(String::as_str).collect();
    if !mc.pending_model_correction.is_empty() {
        out.push(format!("Rules in `totals.modelCorrections.pendingModelCorrection` ({}) are provisional: their conformance/handoff results are not final until pending status is flipped and the refresh is regenerated.", pending_list));
    } else {
        out.push("No rules are pending model correction in this baseline (`totals.modelCorrections.pendingModelCorrection` is empty).".to_string());
    }
    out.push(String::new());
    for pr in ["P0", "P1", "P2"] {
        let list: Vec<&MappingRule> = rules.iter().filter(|r| r.handoff_priority == pr).collect();
        out.push(format!("### {pr} ({})", list.len()));
        out.push(String::new());
        if list.is_empty() {
            out.push("_None._".to_string());
            out.push(String::new());
            continue;
        }
        out.push("| Rule | Domain | Class | gapStatus | Oracle vectors | issue | Handoff note |".to_string());
        out.push("| --- | --- | --- | --- | ---: | --- | --- |".to_string());
        for r in list {
            let mut note = if r.conformance_class == "uncovered" {
                "pure-core exists; adapter pending".to_string()
            } else {
                format!("no pure core; {} needed", harness_for(&r.domain))
            };
            if r.adapter_registered && r.adapter_counts.supported == 0 {
                let prefix = if r.adapter_counts.vectors > 0 {
                    format!("adapter registered, all {} vectors Unsupported; ", r.adapter_counts.vectors)
                } else {
                    "adapter registered, counts unavailable; ".to_string()
                };
                note = format!("{prefix}{note}");
            }
            if pending_set.contains(r.rule_id.as_str()) {
                note = format!("**pending model correction - not final**; {note}");
            }
            let iss = r.issue.as_deref().unwrap_or("-");
            out.push(format!("| `{}` | {} | {} | {} | {} | {} | {} |", r.rule_id, r.domain, r.conformance_class, r.gap_status, r.oracle_vectors, iss, md_cell(&note)));
        }
        out.push(String::new());
    }

    out.push("## Other non-executable classes".to_string());
    out.push(String::new());
    let kd: Vec<&MappingRule> = rules.iter().filter(|r| r.conformance_class == "known-divergence").collect();
    out.push(format!("### known-divergence ({})", kd.len()));
    out.push(String::new());
    out.push("No executable pure-core path; documented reference_divergence/implementation_gap/runtime_gap; intentionally divergence-recorded.".to_string());
    out.push(String::new());
    out.push("| Rule | Domain | gapStatus | Known divergences | issue |".to_string());
    out.push("| --- | --- | --- | ---: | --- |".to_string());
    for r in kd {
        out.push(format!("| `{}` | {} | {} | {} | {} |", r.rule_id, r.domain, r.gap_status, r.known_divergences, r.issue.as_deref().unwrap_or("-")));
    }
    out.push(String::new());
    let data_only: Vec<&MappingRule> = rules.iter().filter(|r| r.conformance_class == "data-only").collect();
    out.push(format!("### data-only ({})", data_only.len()));
    out.push(String::new());
    let do_list = if data_only.is_empty() { "_none_".to_string() } else { data_only.iter().map(|r| format!("`{}`", r.rule_id)).collect::<Vec<_>>().join(", ") };
    out.push(format!("Data-verified/data-invariant rules whose vectors are data-audit snapshots and which have no executable pure-core formula: {do_list}."));
    out.push(String::new());
    let model_only: Vec<&MappingRule> = rules.iter().filter(|r| r.conformance_class == "model-only").collect();
    out.push(format!("### model-only ({})", model_only.len()));
    out.push(String::new());
    let mo_list = if model_only.is_empty() { "_none_".to_string() } else { model_only.iter().map(|r| format!("`{}`", r.rule_id)).collect::<Vec<_>>().join(", ") };
    out.push(format!("No Rust implementation at all (`rustImpl.pureCore` and `rustImpl.runtime` empty) and not a data-audit rule: {mo_list}."));
    out.push(String::new());

    out.push("## How to read".to_string());
    out.push(String::new());
    out.push("- **conformanceClass** (exactly one per rule): `vector-executable` (an existing Rust test covers the rule and/or an adapter produced at least one supported pass+fail vector), `known-divergence` (no pure-core path; documented reference_divergence/implementation_gap/runtime_gap), `uncovered` (pureCore exists + oracle vectors exist; supported adapter execution pending), `runtime-path` (no pure-core executor; runtime impl needs a headless/TCP/temp-DB harness), `data-only` (data-audit snapshot rule, no executable formula), `model-only` (no Rust implementation and not data-audit).".to_string());
    out.push("- **Precedence**: executable > known-divergence > uncovered > runtime-path > data-only > model-only. `vector-executable` is true iff `existingTests` is non-empty or `adapterSupported > 0`; a registered adapter whose vectors are all Unsupported is NOT executable coverage and the rule falls through (reason records the fallback class). `known-divergence` requires an empty `rustImpl.pureCore`; a pure-core rule with no executor is `uncovered`. `data-only` applies before `runtime-path` for data-verified/data-invariant rules whose runtime references are data-loader/wiring and whose vectors are data-audit snapshots (they do not need a server/TCP/DB harness).".to_string());
    out.push("- **executor**: `existingTests` are test names from `tests[]` / `existing-test-coverage.json`; `adapterRegistered` = registered adapter membership (`--list-supported` / `adapter-results.json` `hasAdapter=true`); `adapter` is a legacy alias of `adapterRegistered`; `adapterVectors` = registered adapter vector count (0 when no adapter); `adapterHandled` = runner `executed` (all vectors handed to the adapter, including Unsupported); `adapterSupported` = pass+fail; `adapterPass`/`adapterFail`/`adapterUnsupported`; when only list-supported input is available, all adapter counts are 0 and `source.adapterList.countsAvailable=false` (adapters are not executable until adapter-results are supplied); `oracleVectors` is the rule vector count on disk; `oracleVectorsExecutable` is the subset actually executed by existing oracle-corpus tests per `existing-test-coverage.json` `vectorsByRule` (0 for fixture-only coverage); `oracleVectorsFileLevel` is the file-level rule vector count in the linked oracle files (before filtering/audit subsets); `oracleFiles` lists the rule vector files.".to_string());
    out.push("- **adapter totals**: `totals.adapterRules` = registered adapters; `adapterRulesWithExecution` = registered with supported > 0; `adapterRulesAllUnsupported` = registered with supported == 0 (all Unsupported); `adapterSupportedVectors` = pass+fail; `adapterUnsupportedVectors`; `adapterPass`; `adapterFail`; `adapterHandledVectors` = runner executed. Registered adapters with all vectors Unsupported are listed explicitly in the all-unsupported adapter table and are not counted as executable coverage.".to_string());
    out.push("- **flags**: `knownDivergences` is the count of registry divergence entries; `gapStatus` is `open`/`partial`/`closed`; `issue` is the registry issue URL or null; `handoffPriority` is `P0`/`P1`/`P2`/`none`; `rustImpl` lists repo-relative `path::symbol` entries.".to_string());
    out.push(format!("- **modelCorrection**: per-rule lead-decision status from `{REL_MODEL_CORRECTIONS}` (`{{decisionIds, statuses, doNotTreatAsFinal, summary}}`; empty arrays and summary `no lead decision recorded` when no decision applies). `totals.modelCorrections` lists `pendingModelCorrection` (currently pending decisions, if any - provisional; do not treat current model as final), `open`, `followUp`, `noChange`, counts and `byStatus`/`byDecision`. Pending rules are marked in the handoff tables."));
    out.push(format!("- **tests[]** is the curated existing-test mapping copied from `{REL_COVERAGE}` (fixture tests read `crates/l2-server/tests/fixtures/*.json`; oracle tests read `verification/c4/oracle-vectors/*.json` and are mapped by `vector.ruleId`)."));
    out.push("- **Oracle vs fixture coverage**: fixture-corpus coverage means a rule is exercised by existing Rust tests but its oracle vectors are NOT executed at vector level; only oracle-corpus tests contribute to `oracleVectorsExecutable`. Fixture coverage still satisfies `existing-test-covers` for `vector-executable` classification.".to_string());
    out.push(format!("- **Existing oracle coverage derivation**: each oracle test records `vectors` and `vectorsByRule` (actually executed vectors per rule; sums to `vectors`). `oracleVectorsExecutable` sums `vectorsByRule`; `oracleVectorsFileLevel` sums rule vectors in the linked oracle files. Baseline: executed **{existing_oracle_exec}**, file-level **{existing_oracle_file}** (unexecuted difference stays visible: e.g. `karma-exp-wash.json` 16 -> 2, `store.json` 136 -> 73 via `c4_conformance_server_pure`, which runs the integer limit/max table vectors and leaves JS-coercion/runtime store shapes unexecuted)."));
    out.push(format!("- **Regenerate/verify**: `cargo run -q --locked -p l2-c4-conformance -- mapping --write` then `--check`. `--check` validates rule coverage/schema, class vocabulary, non-empty reasons, oracle counts vs disk, existing test names in sources, adapter set/counts vs the resolved adapter source (vector-executable iff existing test or adapterSupported > 0; all-unsupported adapters must not be vector-executable without existing-test coverage), model-corrections coverage (missing file or unknown/mismatched rules fail), and byte-exact `mapping.json`/`mapping.md` sync. Adapter source resolution: `--adapters-file`, else `conformance/adapter-results.json` if present, else `{ADAPTER_COMMAND}`."));
    out.push(String::new());
    out.join("\n")
}

fn validate_mapping(
    mapping: &OVal,
    rules: &[MappingRule],
    registry: &Registry,
    oracle_index: &OracleIndex,
    rule_oracle: &BTreeMap<String, RuleOracleInfo>,
    coverage: &CoverageData,
    adapter: &AdapterSource,
    mc: &ModelCorrectionsData,
) -> Vec<String> {
    let mut errors = Vec::new();
    let totals = mapping.get_or_null("totals");
    if mapping.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        errors.push("mapping schemaVersion must be 1".to_string());
    }
    if rules.len() != registry.rules.len() {
        errors.push(format!("mapping rule count {} != registry {}", rules.len(), registry.rules.len()));
    }
    let adapter_set: BTreeSet<&str> = adapter.rules.iter().map(String::as_str).collect();
    let mut seen = BTreeSet::new();
    for r in rules {
        if !seen.insert(r.rule_id.as_str()) {
            errors.push(format!("duplicate mapping rule: {}", r.rule_id));
        }
        if !registry.by_id.contains_key(&r.rule_id) {
            errors.push(format!("mapping contains unknown rule: {}", r.rule_id));
        }
        if !CLASSES.contains(&r.conformance_class.as_str()) {
            errors.push(format!("{}: invalid conformanceClass {}", r.rule_id, r.conformance_class));
        }
        if r.reason.trim().is_empty() {
            errors.push(format!("{}: empty reason", r.rule_id));
        }
        if !PRIORITIES.contains(&r.handoff_priority.as_str()) {
            errors.push(format!("{}: invalid handoffPriority {}", r.rule_id, r.handoff_priority));
        }
        let mut expected_tests: Vec<String> = coverage
            .tests
            .iter()
            .filter(|t| t.rules.iter().any(|x| x == &r.rule_id))
            .map(|t| t.test.clone())
            .collect();
        sort_js(&mut expected_tests);
        if r.existing_tests != expected_tests {
            errors.push(format!("{}: executor.existingTests does not match existing-test-coverage", r.rule_id));
        }
        if r.adapter_registered != adapter_set.contains(r.rule_id.as_str()) {
            errors.push(format!("{}: executor.adapterRegistered does not match adapter list", r.rule_id));
        }
        let oi = &rule_oracle[&r.rule_id];
        if r.oracle_vectors != oi.vectors {
            errors.push(format!("{}: oracleVectors {} != disk {}", r.rule_id, r.oracle_vectors, oi.vectors));
        }
        if r.oracle_vectors != oracle_index.rule_disk_count.get(&r.rule_id).copied().unwrap_or(0) {
            errors.push(format!("{}: oracleVectors does not match disk vector count", r.rule_id));
        }
        if r.oracle_vectors_executable > r.oracle_vectors_file_level {
            errors.push(format!("{}: oracleVectorsExecutable exceeds oracleVectorsFileLevel", r.rule_id));
        }
        if r.adapter_registered && adapter.counts_available && r.adapter_counts.vectors != r.oracle_vectors {
            errors.push(format!("{}: adapterVectors != oracleVectors", r.rule_id));
        }
        let should_be_exec = !r.existing_tests.is_empty() || r.adapter_counts.supported > 0;
        if (r.conformance_class == "vector-executable") != should_be_exec {
            errors.push(format!(
                "{}: conformanceClass must be vector-executable iff existing-test coverage OR adapterSupported>0 (got {})",
                r.rule_id, r.conformance_class
            ));
        }
        if r.adapter_registered && r.adapter_counts.supported == 0 {
            if r.existing_tests.is_empty() && r.conformance_class == "vector-executable" {
                errors.push(format!("{}: all-unsupported adapter must not be vector-executable", r.rule_id));
            }
            if !r.reason.contains("adapter registered") {
                errors.push(format!("{}: reason must note registered adapter with supported=0", r.rule_id));
            }
            if adapter.counts_available {
                let needle = format!("all {} vectors are Unsupported", r.adapter_counts.vectors);
                if !r.reason.contains(&needle) {
                    errors.push(format!("{}: reason must note {needle}", r.rule_id));
                }
            } else if !r.reason.contains("counts are unavailable") {
                errors.push(format!("{}: reason must note unavailable adapter counts", r.rule_id));
            }
            if r.existing_tests.is_empty() && !r.reason.contains(&format!("falls back to {}", r.conformance_class)) {
                errors.push(format!("{}: reason must note fallback to {}", r.rule_id, r.conformance_class));
            }
        }
        if r.adapter_counts.supported > 0 {
            let needle = format!(
                "adapter supported {}/{}",
                r.adapter_counts.supported, r.adapter_counts.vectors
            );
            if !r.reason.contains(&needle) {
                errors.push(format!("{}: reason must note adapter supported vector counts", r.rule_id));
            }
        }
        let expected_mc = model_correction_for(&r.rule_id, mc);
        if format_js_json_compact(&r.model_correction) != format_js_json_compact(&expected_mc) {
            errors.push(format!("{}: modelCorrection does not match model-corrections.json", r.rule_id));
        }
    }
    for id in registry.by_id.keys() {
        if !seen.contains(id.as_str()) {
            errors.push(format!("missing mapping rule: {id}"));
        }
    }
    let oracle_test_vec_sum: u64 = coverage
        .tests
        .iter()
        .filter(|t| t.corpus == "oracle")
        .map(|t| t.vectors)
        .sum();
    if totals.get("existingOracleExecutedVectors").and_then(OVal::as_u64).unwrap_or(0) != oracle_test_vec_sum {
        errors.push("totals.existingOracleExecutedVectors != sum of oracle test vectors".to_string());
    }
    let pending_from_rules: Vec<String> = rules
        .iter()
        .filter(|r| r.model_correction.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true))
        .map(|r| r.rule_id.clone())
        .collect();
    if pending_from_rules != mc.pending_model_correction {
        errors.push("pendingModelCorrection does not match per-rule doNotTreatAsFinal".to_string());
    }
    let _ = (oracle_index, totals);
    errors
}

fn validate_markdown(md_text: &str, mc: &ModelCorrectionsData, mapping: &OVal, rules: &[MappingRule], counts_available: bool) -> Vec<String> {
    let mut errors = Vec::new();
    let t = mapping.get_or_null("totals");
    let adapter_rules = t.get("adapterRules").and_then(OVal::as_u64).unwrap_or(0);
    if adapter_rules > 0 && !md_text.contains("Adapter registration vs execution") {
        errors.push("mapping.md missing adapter registration vs execution note".to_string());
    }
    if counts_available {
        let all_unsup: Vec<&MappingRule> = rules
            .iter()
            .filter(|r| r.adapter_registered && r.adapter_counts.supported == 0)
            .collect();
        if !md_text.contains(&format!("### Registered adapters with all vectors Unsupported ({})", all_unsup.len())) {
            errors.push("mapping.md missing all-unsupported adapter section".to_string());
        }
        for r in all_unsup {
            if !md_text.contains(&format!("`{}`", r.rule_id)) {
                errors.push(format!("mapping.md missing all-unsupported adapter rule {}", r.rule_id));
            }
        }
        let sup_v = t.get("adapterSupportedVectors").and_then(OVal::as_u64).unwrap_or(0);
        if !md_text.contains(&format!("**{sup_v}** supported")) {
            errors.push("mapping.md missing adapter supported vector count".to_string());
        }
        if !md_text.contains("Registered is not executable") {
            errors.push("mapping.md missing registered-not-executable explanation".to_string());
        }
    } else if adapter_rules > 0 && !md_text.contains("counts are unavailable") {
        errors.push("mapping.md missing counts-unavailable adapter note".to_string());
    }
    if !md_text.contains("## Model correction status (lead decisions)") {
        errors.push("mapping.md missing model correction section".to_string());
    }
    for d in &mc.decisions {
        if !md_text.contains(&format!("| {} |", d.id)) {
            errors.push(format!("mapping.md model correction table missing {}", d.id));
        }
    }
    let pending_decisions: Vec<&McDecision> = mc
        .decisions
        .iter()
        .filter(|d| d.do_not_treat_as_final || is_pending_status(&d.status))
        .collect();
    if !pending_decisions.is_empty() {
        if !md_text.contains("**Pending model correction (") {
            errors.push("mapping.md missing pending model correction note".to_string());
        }
        for d in &pending_decisions {
            if !md_text.contains(&d.id) {
                errors.push(format!("mapping.md pending note missing decision {}", d.id));
            }
        }
        for rule_id in &mc.pending_model_correction {
            if !md_text.contains(&format!("`{rule_id}`")) {
                errors.push(format!("mapping.md missing pending-model-correction rule {rule_id}"));
            }
        }
    } else {
        if !md_text.contains("**No pending model corrections:**") {
            errors.push("mapping.md missing no-pending-model-corrections note".to_string());
        }
        if md_text.contains("**Pending model correction (") {
            errors.push("mapping.md still claims pending model correction".to_string());
        }
    }
    if !mc.pending_model_correction.is_empty()
        && !md_text.contains("are provisional: their conformance/handoff results are not final")
    {
        errors.push("mapping.md missing provisional pending-rules note".to_string());
    }
    if !md_text.contains("party D-07") || !md_text.contains("**D-08**") {
        errors.push("mapping.md missing coordination shorthand note".to_string());
    }
    errors
}

/// Runs mapping generation (`write = true`) or byte-exact check (`write = false`).
/// Returns exit code: `0` ok, `1` validation/drift failure, `2` missing/invalid input.
pub fn run(root: &Path, write: bool, adapters_file: Option<&str>) -> u8 {
    let registry = match load_registry(root) {
        Ok(r) => r,
        Err(e) => {
            if let Some(msg) = e.strip_prefix("VAL:") {
                eprintln!("ERROR: {msg}");
                return 1;
            }
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    let oracle_index = match load_oracle_index(root) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    let (rule_oracle, oracle_errors) = build_rule_oracle_info(&registry, &oracle_index);
    let coverage = match load_coverage(root, &registry, &oracle_index) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    let mc = match load_model_corrections(root, &registry) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    let (adapter, adapter_errors) = match resolve_adapter_rules(root, adapters_file) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    if !adapter_errors.is_empty() {
        eprintln!("VALIDATION FAILED (adapter input):");
        for e in &adapter_errors {
            eprintln!("  - {e}");
        }
        return 1;
    }
    let unknown_adapter: Vec<&str> = adapter
        .rules
        .iter()
        .map(String::as_str)
        .filter(|id| !registry.by_id.contains_key(*id))
        .collect();
    if !unknown_adapter.is_empty() {
        eprintln!(
            "ERROR: adapter list contains unknown rule id(s): {}",
            unknown_adapter.join(", ")
        );
        return 1;
    }
    let mut input_errors = oracle_errors;
    input_errors.extend(coverage.errors.iter().cloned());
    input_errors.extend(mc.errors.iter().cloned());
    if !input_errors.is_empty() {
        eprintln!("VALIDATION FAILED (inputs):");
        for e in &input_errors {
            eprintln!("  - {e}");
        }
        return 1;
    }

    let (mapping, rules, by_class, domain_summary) =
        build_mapping(&registry, &oracle_index, &rule_oracle, &coverage, &adapter, &mc);
    let val_errors = validate_mapping(
        &mapping,
        &rules,
        &registry,
        &oracle_index,
        &rule_oracle,
        &coverage,
        &adapter,
        &mc,
    );
    if !val_errors.is_empty() {
        eprintln!("VALIDATION FAILED (mapping):");
        for e in &val_errors {
            eprintln!("  - {e}");
        }
        return 1;
    }
    let json_text = format!("{}\n", format_js_json(&mapping));
    let md_text = render_markdown(
        &mapping,
        &rules,
        &by_class,
        &domain_summary,
        &mc,
        adapter.counts_available,
    );
    let md_errors = validate_markdown(&md_text, &mc, &mapping, &rules, adapter.counts_available);
    if !md_errors.is_empty() {
        eprintln!("VALIDATION FAILED (mapping.md):");
        for e in &md_errors {
            eprintln!("  - {e}");
        }
        return 1;
    }

    let p_json = root.join(REL_MAPPING_JSON);
    let p_md = root.join(REL_MAPPING_MD);
    let t = mapping.get_or_null("totals");
    if write {
        if let Err(e) = fs::write(&p_json, &json_text) {
            eprintln!("ERROR: cannot write {REL_MAPPING_JSON}: {e}");
            return 2;
        }
        if let Err(e) = fs::write(&p_md, &md_text) {
            eprintln!("ERROR: cannot write {REL_MAPPING_MD}: {e}");
            return 2;
        }
        println!("wrote {REL_MAPPING_JSON} ({} rules) and {REL_MAPPING_MD}", rules.len());
        println!(
            "totals: {}, existingTestRules={}, handoff P0/P1/P2={}/{}/{}",
            CLASSES.iter().map(|c| format!("{c}={}", by_class[*c])).collect::<Vec<_>>().join(", "),
            t.get("existingTestRules").and_then(OVal::as_u64).unwrap_or(0),
            t.get("handoffP0").and_then(OVal::as_u64).unwrap_or(0),
            t.get("handoffP1").and_then(OVal::as_u64).unwrap_or(0),
            t.get("handoffP2").and_then(OVal::as_u64).unwrap_or(0),
        );
        println!(
            "adapters: registered={}, withExecution={}, allUnsupported={}, supportedVectors={}, unsupportedVectors={}, pass={}, fail={}, handledVectors={}, countsAvailable={}",
            t.get("adapterRules").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterRulesWithExecution").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterRulesAllUnsupported").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterSupportedVectors").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterUnsupportedVectors").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterPass").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterFail").and_then(OVal::as_u64).unwrap_or(0),
            t.get("adapterHandledVectors").and_then(OVal::as_u64).unwrap_or(0),
            adapter.counts_available,
        );
        return 0;
    }

    if !p_json.exists() {
        eprintln!("ERROR: missing {REL_MAPPING_JSON}; run --write first");
        return 2;
    }
    if !p_md.exists() {
        eprintln!("ERROR: missing {REL_MAPPING_MD}; run --write first");
        return 2;
    }
    let disk_json = match fs::read_to_string(&p_json) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: cannot read {REL_MAPPING_JSON}: {e}");
            return 2;
        }
    };
    let disk_md = match fs::read_to_string(&p_md) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERROR: cannot read {REL_MAPPING_MD}: {e}");
            return 2;
        }
    };
    let mut drift = false;
    if disk_json != json_text {
        drift = true;
        let (line, exp, act) = first_diff(&json_text, &disk_json);
        eprintln!("DRIFT: {REL_MAPPING_JSON} differs from regenerated output at line {line}");
        eprintln!("  expected: {exp}");
        eprintln!("  actual:   {act}");
    }
    if disk_md != md_text {
        drift = true;
        let (line, exp, act) = first_diff(&md_text, &disk_md);
        eprintln!("DRIFT: {REL_MAPPING_MD} differs from regenerated output at line {line}");
        eprintln!("  expected: {exp}");
        eprintln!("  actual:   {act}");
    }
    if drift {
        eprintln!("run `cargo run -q --locked -p l2-c4-conformance -- mapping --write` to regenerate");
        return 1;
    }
    let origin_extra = adapter
        .file
        .as_deref()
        .map(|f| format!(" {f}"))
        .unwrap_or_default();
    println!(
        "CHECK OK: {} rules, {} oracle files, {} oracle vectors; {}; adapterRules={} registered / {} withExecution / {} allUnsupported; adapter vectors supported={}, unsupported={}, pass={}, fail={} ({}{origin_extra}, countsAvailable={})",
        rules.len(),
        t.get("oracleFiles").and_then(OVal::as_u64).unwrap_or(0),
        t.get("oracleVectors").and_then(OVal::as_u64).unwrap_or(0),
        CLASSES.iter().map(|c| format!("{c}={}", by_class[*c])).collect::<Vec<_>>().join(", "),
        t.get("adapterRules").and_then(OVal::as_u64).unwrap_or(0),
        t.get("adapterRulesWithExecution").and_then(OVal::as_u64).unwrap_or(0),
        t.get("adapterRulesAllUnsupported").and_then(OVal::as_u64).unwrap_or(0),
        t.get("adapterSupportedVectors").and_then(OVal::as_u64).unwrap_or(0),
        t.get("adapterUnsupportedVectors").and_then(OVal::as_u64).unwrap_or(0),
        t.get("adapterPass").and_then(OVal::as_u64).unwrap_or(0),
        t.get("adapterFail").and_then(OVal::as_u64).unwrap_or(0),
        adapter.origin,
        adapter.counts_available,
    );
    println!(
        "model corrections OK: decisions={}, rulesWithDecision={}, pendingModelCorrection={} [{}]",
        mc.decisions.len(),
        mc.totals.get("rulesWithDecision").and_then(OVal::as_u64).unwrap_or(0),
        mc.pending_model_correction.len(),
        mc.pending_model_correction.join(", "),
    );
    0
}

pub fn cli(root: &Path, args: &[String]) -> u8 {
    let mut write = false;
    let mut check = false;
    let mut adapters_file: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--write" => write = true,
            "--check" => check = true,
            "--adapters-file" => {
                let Some(v) = args.get(i + 1).filter(|s| !s.starts_with("--")) else {
                    eprintln!("ERROR: --adapters-file needs a path");
                    return 2;
                };
                adapters_file = Some(v.clone());
                i += 1;
            }
            "--help" | "-h" => {
                println!("Usage: l2-c4-conformance mapping --write|--check [--adapters-file <json>]");
                return 0;
            }
            other => {
                eprintln!("ERROR: unknown argument: {other} (expected --write, --check, --adapters-file <json> or --help)");
                return 2;
            }
        }
        i += 1;
    }
    if write && check {
        eprintln!("ERROR: --write and --check are mutually exclusive");
        return 2;
    }
    if !write && !check {
        eprintln!("ERROR: one of --write or --check is required");
        return 2;
    }
    let _ = PathBuf::new();
    run(root, write, adapters_file.as_deref())
}
