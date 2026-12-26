#![forbid(unsafe_code)]
//! Deterministic C4 conformance report & handoff generator.
//! Port of `verification/c4/conformance/gen-conformance-report.mjs` to native Rust.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::json_util::{
    cmp_js_str, fmt_num, format_js_json, format_js_json_compact, md_cell, pct_2dp,
    read_ordered_json, rel_display, sha256_hex, truncate_chars, OVal,
};

pub const GENERATOR_LABEL: &str = "crates/l2-c4-conformance (report)";
const CLASS_ORDER: &[&str] = &[
    "vector-executable",
    "known-divergence",
    "uncovered",
    "runtime-path",
    "data-only",
    "model-only",
];
const DOMAIN_ORDER: &[&str] = &["D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8"];
const PRIORITY_ORDER: &[&str] = &["P0", "P1", "P2", "none"];
const EXISTING_TEST_TARGETS: &[&str] = &[
    "tests/c4_parity_vectors.rs",
    "tests/c4_reference_vectors.rs",
    "tests/c4_death_oracle_vectors.rs",
    "tests/c4_damage_modifier_oracle_vectors.rs",
    "tests/c4_world_oracle_vectors.rs",
    "tests/c4_conformance_server_pure.rs",
];

pub struct ReportOpts {
    pub write: bool,
    pub mapping: PathBuf,
    pub adapter_results: PathBuf,
    pub existing_test_results: PathBuf,
    pub blocking_rules: PathBuf,
    pub runtime_wiring: PathBuf,
    pub out_json: PathBuf,
    pub out_md: PathBuf,
    pub handoff: PathBuf,
    pub handoff_notes: PathBuf,
    pub reference_divergences: PathBuf,
    pub divergence_crosswalk: PathBuf,
    pub model_corrections: PathBuf,
}

impl ReportOpts {
    pub fn defaults(repo_root: &Path, write: bool) -> Self {
        let here = repo_root.join("verification/c4/conformance");
        Self {
            write,
            mapping: here.join("mapping.json"),
            adapter_results: here.join("adapter-results.json"),
            existing_test_results: here.join("existing-test-results.json"),
            blocking_rules: here.join("blocking-rules.json"),
            runtime_wiring: here.join("runtime-wiring.json"),
            out_json: here.join("conformance-report.json"),
            out_md: here.join("conformance-report.md"),
            handoff: here.join("handoff.md"),
            handoff_notes: here.join("handoff-notes.md"),
            reference_divergences: repo_root.join("verification/c4/reference-divergences.json"),
            divergence_crosswalk: here.join("divergence-crosswalk.json"),
            model_corrections: here.join("model-corrections.json"),
        }
    }
}

fn sort_js(list: &mut [String]) {
    list.sort_by(|a, b| cmp_js_str(a, b));
}

fn unique_sorted(list: impl IntoIterator<Item = String>) -> Vec<String> {
    let set: BTreeSet<String> = list.into_iter().collect();
    let mut out: Vec<String> = set.into_iter().collect();
    sort_js(&mut out);
    out
}

fn u64_or_zero(v: Option<&OVal>) -> u64 {
    v.and_then(OVal::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map(|n| n as u64)
        .unwrap_or(0)
}

fn f64_or_zero(v: Option<&OVal>) -> f64 {
    v.and_then(OVal::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0)
}

fn is_pending(status: &str) -> bool {
    status.to_ascii_lowercase().contains("pending model correction")
}

fn is_follow_up(status: &str) -> bool {
    let l = status.to_ascii_lowercase();
    l.contains("follow-up") || l.contains("parity") || l.contains("verify")
}

fn is_open(status: &str) -> bool {
    status.to_ascii_lowercase().contains("open")
}

fn to_string_list(v: Option<&OVal>) -> Vec<String> {
    let Some(val) = v else {
        return Vec::new();
    };
    let items: Vec<&OVal> = match val {
        OVal::Null => return Vec::new(),
        OVal::Arr(arr) => arr.iter().collect(),
        other => vec![other],
    };
    let mut out = Vec::new();
    for item in items {
        if let Some(s) = item.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        } else if item.as_obj().is_some() {
            let text = item
                .get("test")
                .or_else(|| item.get("name"))
                .or_else(|| item.get("id"))
                .or_else(|| item.get("ruleId"))
                .and_then(OVal::as_str)
                .unwrap_or("");
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

fn normalize_binary(value: &str) -> String {
    let base = Path::new(value)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(value);
    base.strip_suffix(".rs").unwrap_or(base).to_string()
}

fn read_input(repo_root: &Path, file: &Path, label: &str, optional: bool) -> Result<Option<(Vec<u8>, OVal)>, String> {
    if !file.exists() {
        if optional {
            return Ok(None);
        }
        return Err(format!(
            "missing input {label} ({}); run `cargo run -q --locked -p l2-c4-conformance -- run --write` first",
            rel_display(repo_root, file)
        ));
    }
    let (raw, doc) = read_ordered_json(file).map_err(|e| {
        format!("cannot read/parse {label} ({}): {e}", rel_display(repo_root, file))
    })?;
    Ok(Some((raw, doc)))
}

fn prov_entry(raw: Option<&[u8]>) -> OVal {
    match raw {
        Some(bytes) => OVal::obj_from(vec![
            ("sha256", OVal::str(sha256_hex(bytes))),
            ("bytes", OVal::UInt(bytes.len() as u64)),
        ]),
        None => OVal::Null,
    }
}

fn format_pct(val: &OVal) -> String {
    format!("{}%", val.js_to_string())
}

fn md_table(headers: &[&str], rows: &[Vec<String>]) -> Vec<String> {
    let mut lines = Vec::with_capacity(rows.len() + 2);
    lines.push(format!("| {} |", headers.iter().map(|h| md_cell(h)).collect::<Vec<_>>().join(" | ")));
    lines.push(format!("| {} |", headers.iter().map(|_| "---").collect::<Vec<_>>().join(" | ")));
    for row in rows {
        lines.push(format!("| {} |", row.iter().map(|c| md_cell(c)).collect::<Vec<_>>().join(" | ")));
    }
    lines
}

#[derive(Clone)]
struct ResultTestEntry {
    binary: String,
    target: String,
    name: String,
    status: String,
}

#[derive(Clone)]
struct MappingTestEntry {
    binary: String,
    test: String,
    corpus: Option<String>,
    vectors: u64,
    rules: Vec<String>,
    oracle_files: Vec<String>,
    fixtures: Vec<String>,
}

fn test_keys(binary: &str, target: &str, name: &str) -> Vec<String> {
    let mut keys = vec![
        name.to_string(),
        format!("{binary}::{name}"),
        format!("{binary}.{name}"),
        format!("{binary}/{name}"),
    ];
    if !target.is_empty() {
        keys.push(format!("{target}::{name}"));
        let tname = normalize_binary(target);
        keys.push(format!("{tname}::{name}"));
    }
    keys
}

struct TestContext {
    by_key: BTreeMap<String, Vec<ResultTestEntry>>,
    by_name: BTreeMap<String, Vec<ResultTestEntry>>,
    result_entries: Vec<ResultTestEntry>,
    mapping_tests: Vec<MappingTestEntry>,
    mapping_test_by_key: BTreeMap<String, MappingTestEntry>,
    tests_for_rule: BTreeMap<String, Vec<MappingTestEntry>>,
    oracle_tests_for_rule: BTreeMap<String, Vec<MappingTestEntry>>,
}

impl TestContext {
    fn build(existing: &OVal, mapping: &OVal) -> Result<Self, String> {
        let mut by_key: BTreeMap<String, Vec<ResultTestEntry>> = BTreeMap::new();
        let mut by_name: BTreeMap<String, Vec<ResultTestEntry>> = BTreeMap::new();
        let mut result_entries = Vec::new();
        for bin in existing.get("binaries").and_then(OVal::as_arr).unwrap_or(&[]) {
            let Some(tests) = bin.get("tests").and_then(OVal::as_arr) else {
                return Err("existing-test-results.json binary entry missing tests[]".to_string());
            };
            let b_name = bin.get("binary").and_then(OVal::as_str).unwrap_or("").to_string();
            let target = bin.get("target").and_then(OVal::as_str).unwrap_or("").to_string();
            for t in tests {
                let name = t.get("name").and_then(OVal::as_str).unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let entry = ResultTestEntry {
                    binary: b_name.clone(),
                    target: target.clone(),
                    name,
                    status: t.get("status").and_then(OVal::as_str).unwrap_or("").to_string(),
                };
                for key in test_keys(&entry.binary, &entry.target, &entry.name) {
                    by_key.entry(key).or_default().push(entry.clone());
                }
                by_name.entry(entry.name.clone()).or_default().push(entry.clone());
                result_entries.push(entry);
            }
        }
        let mut mapping_tests = Vec::new();
        let mut mapping_test_by_key = BTreeMap::new();
        let mut tests_for_rule: BTreeMap<String, Vec<MappingTestEntry>> = BTreeMap::new();
        let mut oracle_tests_for_rule: BTreeMap<String, Vec<MappingTestEntry>> = BTreeMap::new();
        for raw in mapping.get("tests").and_then(OVal::as_arr).unwrap_or(&[]) {
            if raw.as_obj().is_none() {
                continue;
            }
            let test = raw.get("test").and_then(OVal::as_str).unwrap_or("").to_string();
            if test.is_empty() {
                continue;
            }
            let rules_v = raw.get("rules").or_else(|| raw.get("ruleIds"));
            let entry = MappingTestEntry {
                binary: normalize_binary(raw.get("binary").and_then(OVal::as_str).unwrap_or("")),
                test,
                corpus: raw.get("corpus").and_then(OVal::as_str).map(ToString::to_string),
                vectors: u64_or_zero(raw.get("vectors")),
                rules: to_string_list(rules_v),
                oracle_files: to_string_list(raw.get("oracleFiles")),
                fixtures: to_string_list(raw.get("fixtures")),
            };
            for key in test_keys(&entry.binary, "", &entry.test) {
                mapping_test_by_key.insert(key, entry.clone());
            }
            for rule_id in &entry.rules {
                tests_for_rule.entry(rule_id.clone()).or_default().push(entry.clone());
                if entry.corpus.as_deref() == Some("oracle") {
                    oracle_tests_for_rule
                        .entry(rule_id.clone())
                        .or_default()
                        .push(entry.clone());
                }
            }
            mapping_tests.push(entry);
        }
        Ok(Self {
            by_key,
            by_name,
            result_entries,
            mapping_tests,
            mapping_test_by_key,
            tests_for_rule,
            oracle_tests_for_rule,
        })
    }

    fn resolve_ref(&self, raw_ref: &str) -> Vec<ResultTestEntry> {
        let text = raw_ref.trim();
        if text.is_empty() {
            return Vec::new();
        }
        if let Some(found) = self.by_key.get(text) {
            if !found.is_empty() {
                return found.clone();
            }
        }
        if text.contains("::") {
            let parts: Vec<&str> = text.split("::").collect();
            let name = parts[parts.len() - 1];
            let bin = normalize_binary(&parts[..parts.len() - 1].join("::"));
            let all = self.by_name.get(name).cloned().unwrap_or_default();
            if !bin.is_empty() {
                let filtered: Vec<ResultTestEntry> = all.iter().filter(|e| e.binary == bin).cloned().collect();
                if !filtered.is_empty() {
                    return filtered;
                }
            }
            return all;
        }
        let entries = self.by_name.get(text).cloned().unwrap_or_default();
        if let Some(mt) = self.mapping_test_by_key.get(text) {
            if !mt.binary.is_empty() {
                let filtered: Vec<ResultTestEntry> = entries.iter().filter(|e| e.binary == mt.binary).cloned().collect();
                if !filtered.is_empty() {
                    return filtered;
                }
            }
        }
        entries
    }
}

fn validate_mapping_doc(doc: &OVal) -> Result<(), String> {
    if doc.as_obj().is_none() {
        return Err("mapping.json is not a JSON object".to_string());
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err("mapping.json schemaVersion must be 1".to_string());
    }
    let Some(rules) = doc.get("rules").and_then(OVal::as_arr).filter(|a| !a.is_empty()) else {
        return Err("mapping.json missing rules[]".to_string());
    };
    let Some(totals) = doc.get("totals").filter(|v| v.as_obj().is_some()) else {
        return Err("mapping.json missing totals".to_string());
    };
    let mut seen = BTreeSet::new();
    for rule in rules {
        if rule.as_obj().is_none() {
            return Err("mapping.json rules[] contains a non-object entry".to_string());
        }
        let Some(id) = rule.get("ruleId").and_then(OVal::as_str).filter(|s| !s.is_empty()) else {
            return Err("mapping.json rule missing ruleId".to_string());
        };
        if !seen.insert(id) {
            return Err(format!("mapping.json duplicate ruleId {id}"));
        }
        if rule.get("domain").and_then(OVal::as_str).unwrap_or("").is_empty() {
            return Err(format!("mapping.json rule {id} missing domain"));
        }
        if rule.get("conformanceClass").and_then(OVal::as_str).unwrap_or("").is_empty() {
            return Err(format!("mapping.json rule {id} missing conformanceClass"));
        }
    }
    if u64_or_zero(totals.get("rules")) != rules.len() as u64 {
        return Err(format!(
            "mapping.json totals.rules ({}) does not match rules.length ({})",
            u64_or_zero(totals.get("rules")),
            rules.len()
        ));
    }
    Ok(())
}

fn validate_adapter_doc(doc: &OVal) -> Result<(), String> {
    if doc.as_obj().is_none() {
        return Err("adapter-results.json is not a JSON object".to_string());
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err("adapter-results.json schemaVersion must be 1".to_string());
    }
    let Some(rules) = doc.get("rules").and_then(OVal::as_arr) else {
        return Err("adapter-results.json missing rules[]".to_string());
    };
    if doc.get("failures").and_then(OVal::as_arr).is_none() {
        return Err("adapter-results.json missing failures[]".to_string());
    }
    if doc.get("unsupported").and_then(OVal::as_arr).is_none() {
        return Err("adapter-results.json missing unsupported[]".to_string());
    }
    let Some(totals) = doc.get("totals").filter(|v| v.as_obj().is_some()) else {
        return Err("adapter-results.json missing totals".to_string());
    };
    let mut seen = BTreeSet::new();
    let mut sum = [0u64; 5];
    let keys = ["vectors", "executed", "pass", "fail", "unsupported"];
    for row in rules {
        let Some(id) = row.get("ruleId").and_then(OVal::as_str).filter(|s| !s.is_empty()) else {
            return Err("adapter-results.json rule missing ruleId".to_string());
        };
        if !seen.insert(id) {
            return Err(format!("adapter-results.json duplicate ruleId {id}"));
        }
        for (idx, k) in keys.iter().enumerate() {
            let Some(v) = row.get(k).and_then(OVal::as_f64).filter(|n| n.is_finite()) else {
                return Err(format!("adapter-results.json rule {id} missing numeric {k}"));
            };
            sum[idx] += v as u64;
        }
    }
    for (idx, k) in keys.iter().enumerate() {
        if u64_or_zero(totals.get(k)) != sum[idx] {
            return Err(format!(
                "adapter-results.json totals.{k} ({}) does not match sum of rules ({})",
                u64_or_zero(totals.get(k)),
                sum[idx]
            ));
        }
    }
    let with_adapter = rules
        .iter()
        .filter(|r| r.get("hasAdapter").and_then(OVal::as_bool) == Some(true))
        .count() as u64;
    if u64_or_zero(totals.get("rulesWithAdapter")) != with_adapter {
        return Err("adapter-results.json totals.rulesWithAdapter mismatch".to_string());
    }
    if let Some(sup_v) = totals.get("supported") {
        let sup_sum: u64 = rules
            .iter()
            .map(|r| u64_or_zero(r.get("pass")) + u64_or_zero(r.get("fail")))
            .sum();
        if u64_or_zero(Some(sup_v)) != sup_sum {
            return Err("adapter-results.json totals.supported mismatch".to_string());
        }
    }
    if let Some(we_v) = totals.get("rulesWithAdapterExecution") {
        let we_sum = rules
            .iter()
            .filter(|r| {
                r.get("hasAdapter").and_then(OVal::as_bool) == Some(true)
                    && u64_or_zero(r.get("pass")) + u64_or_zero(r.get("fail")) > 0
            })
            .count() as u64;
        if u64_or_zero(Some(we_v)) != we_sum {
            return Err("adapter-results.json totals.rulesWithAdapterExecution mismatch".to_string());
        }
    }
    if u64_or_zero(totals.get("rules")) != rules.len() as u64 {
        return Err("adapter-results.json totals.rules mismatch".to_string());
    }
    Ok(())
}

fn validate_existing_doc(doc: &OVal) -> Result<(), String> {
    if doc.as_obj().is_none() {
        return Err("existing-test-results.json is not a JSON object".to_string());
    }
    if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err("existing-test-results.json schemaVersion must be 1".to_string());
    }
    let Some(bins) = doc.get("binaries").and_then(OVal::as_arr) else {
        return Err("existing-test-results.json missing binaries[]".to_string());
    };
    let Some(totals) = doc.get("totals").filter(|v| v.as_obj().is_some()) else {
        return Err("existing-test-results.json missing totals".to_string());
    };
    let mut tests = 0u64;
    let mut pass = 0u64;
    let mut fail = 0u64;
    let mut ignored = 0u64;
    for b in bins {
        let Some(arr) = b.get("tests").and_then(OVal::as_arr) else {
            return Err("existing-test-results.json binary entry missing tests[]".to_string());
        };
        tests += arr.len() as u64;
        pass += arr.iter().filter(|t| t.get("status").and_then(OVal::as_str) == Some("ok")).count() as u64;
        fail += arr.iter().filter(|t| t.get("status").and_then(OVal::as_str) == Some("failed")).count() as u64;
        ignored += arr.iter().filter(|t| t.get("status").and_then(OVal::as_str) == Some("ignored")).count() as u64;
    }
    for (k, exp) in [
        ("binaries", bins.len() as u64),
        ("tests", tests),
        ("pass", pass),
        ("fail", fail),
        ("ignored", ignored),
    ] {
        if u64_or_zero(totals.get(k)) != exp {
            return Err(format!("existing-test-results.json totals.{k} mismatch"));
        }
    }
    Ok(())
}

#[derive(Clone)]
struct DivEntry {
    id: String,
    rule_id: String,
    classification: String,
    severity: OVal,
    summary: String,
    issue: OVal,
}

#[derive(Clone)]
struct CrosswalkRule {
    verdict: String,
    divergence_ids: Vec<String>,
    issue: Option<String>,
    note: String,
}

#[derive(Clone)]
struct McDec {
    id: String,
    topic: String,
    status: String,
    do_not_treat_as_final: bool,
    rules: Vec<String>,
    summary: String,
}

#[derive(Clone)]
struct McRuleEntry {
    id: String,
    status: String,
    do_not_treat_as_final: bool,
}

#[derive(Clone)]
struct DivAssessment {
    kind: String,
    verdict: String,
    label: String,
    matching_divergence_ids: Vec<String>,
    crosswalk_applied: bool,
    issue: Option<String>,
    note: String,
    divergences: Vec<DivEntry>,
}

impl DivAssessment {
    fn to_oval(&self) -> OVal {
        OVal::obj_from(vec![
            ("kind", OVal::str(&self.kind)),
            ("verdict", OVal::str(&self.verdict)),
            ("label", OVal::str(&self.label)),
            ("matchingDivergenceIds", OVal::Arr(self.matching_divergence_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
            ("crosswalkApplied", OVal::Bool(self.crosswalk_applied)),
            ("issue", OVal::opt_str(self.issue.as_deref())),
            ("note", OVal::str(&self.note)),
            (
                "divergences",
                OVal::Arr(
                    self.divergences
                        .iter()
                        .map(|d| {
                            OVal::obj_from(vec![
                                ("id", OVal::str(&d.id)),
                                ("classification", OVal::str(&d.classification)),
                                ("severity", d.severity.clone()),
                                ("summary", OVal::str(&d.summary)),
                                ("issue", d.issue.clone()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

#[derive(Clone)]
struct ModelStatus {
    level: Option<String>,
    label: Option<String>,
    decision_ids: Vec<String>,
    do_not_treat_as_final: bool,
}

impl ModelStatus {
    fn to_oval(&self) -> OVal {
        OVal::obj_from(vec![
            ("level", OVal::opt_str(self.level.as_deref())),
            ("label", OVal::opt_str(self.label.as_deref())),
            ("decisionIds", OVal::Arr(self.decision_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
            ("doNotTreatAsFinal", OVal::Bool(self.do_not_treat_as_final)),
        ])
    }

    fn short(&self) -> String {
        let Some(ref level) = self.level else {
            return "-".to_string();
        };
        if level == "pending" {
            format!(
                "pending model correction — do not treat current model as final ({})",
                self.decision_ids.join(", ")
            )
        } else {
            format!(
                "{} ({})",
                self.label.as_deref().unwrap_or(""),
                self.decision_ids.join(", ")
            )
        }
    }
}

fn model_status_for_entries(entries: &[McRuleEntry]) -> ModelStatus {
    let pending: Vec<String> = entries
        .iter()
        .filter(|e| e.do_not_treat_as_final || is_pending(&e.status))
        .map(|e| e.id.clone())
        .collect();
    if !pending.is_empty() {
        return ModelStatus {
            level: Some("pending".to_string()),
            label: Some("pending model correction — do not treat current model as final".to_string()),
            decision_ids: unique_sorted(pending),
            do_not_treat_as_final: true,
        };
    }
    let follow: Vec<String> = entries
        .iter()
        .filter(|e| is_follow_up(&e.status))
        .map(|e| e.id.clone())
        .collect();
    if !follow.is_empty() {
        return ModelStatus {
            level: Some("follow-up".to_string()),
            label: Some("follow-up / model wording check".to_string()),
            decision_ids: unique_sorted(follow),
            do_not_treat_as_final: false,
        };
    }
    let open: Vec<String> = entries
        .iter()
        .filter(|e| is_open(&e.status))
        .map(|e| e.id.clone())
        .collect();
    if !open.is_empty() {
        return ModelStatus {
            level: Some("open".to_string()),
            label: Some("open limitation / question".to_string()),
            decision_ids: unique_sorted(open),
            do_not_treat_as_final: false,
        };
    }
    ModelStatus {
        level: None,
        label: None,
        decision_ids: unique_sorted(entries.iter().map(|e| e.id.clone())),
        do_not_treat_as_final: false,
    }
}

#[derive(Clone)]
struct RuleRec {
    rule_id: String,
    domain: String,
    title: String,
    conformance_class: String,
    handoff_priority: String,
    issue: Option<String>,
    known_divergences: u64,
    reason: String,
    pure_core: Vec<String>,
    runtime: Vec<String>,
    executed: bool,
    status: String,
    ov_total: u64,
    ov_file_level: u64,
    ov_exec_existing: u64,
    ov_adapter_handled: u64,
    ov_adapter_supported: u64,
    ov_union_lower: u64,
    ov_union_upper: u64,
    oracle_files: Vec<String>,
    div_assessment: Option<DivAssessment>,
    model_correction: ModelStatus,
    ad_expected: bool,
    ad_has_adapter: bool,
    ad_executed: u64,
    ad_supported: u64,
    ad_pass: u64,
    ad_fail: u64,
    ad_unsupported: u64,
    ad_all_unsupported: bool,
    ex_referenced: Vec<String>,
    ex_resolved: Vec<ResultTestEntry>,
    ex_pass: u64,
    ex_fail: u64,
    ex_ignored: u64,
    ex_missing: Vec<String>,
    json: OVal,
}

impl RuleRec {
    fn rust_location(&self) -> String {
        let mut parts = Vec::new();
        if !self.pure_core.is_empty() {
            parts.push(format!("pureCore: {}", self.pure_core.join(", ")));
        }
        if !self.runtime.is_empty() {
            parts.push(format!("runtime: {}", self.runtime.join(", ")));
        }
        if parts.is_empty() {
            "not mapped in mapping.json".to_string()
        } else {
            parts.join("; ")
        }
    }

    fn handoff_oval(&self) -> OVal {
        OVal::obj_from(vec![
            ("ruleId", OVal::str(&self.rule_id)),
            ("domain", OVal::str(&self.domain)),
            ("title", OVal::str(&self.title)),
            ("conformanceClass", OVal::str(&self.conformance_class)),
            ("handoffPriority", OVal::str(&self.handoff_priority)),
            ("reason", OVal::str(&self.reason)),
            ("issue", OVal::opt_str(self.issue.as_deref())),
            ("status", OVal::str(&self.status)),
            ("executed", OVal::Bool(self.executed)),
            (
                "oracleVectors",
                OVal::obj_from(vec![
                    ("total", OVal::UInt(self.ov_total)),
                    ("executableByExistingOracleTests", OVal::UInt(self.ov_file_level)),
                    ("executedByExistingOracleTests", OVal::UInt(self.ov_exec_existing)),
                    ("adapterHandled", OVal::UInt(self.ov_adapter_handled)),
                    ("adapterSupported", OVal::UInt(self.ov_adapter_supported)),
                    ("unionLowerBound", OVal::UInt(self.ov_union_lower)),
                    ("unionUpperBound", OVal::UInt(self.ov_union_upper)),
                ]),
            ),
            ("oracleFiles", OVal::Arr(self.oracle_files.iter().map(|s| OVal::str(s.as_str())).collect())),
            (
                "existingTests",
                OVal::obj_from(vec![
                    ("referenced", OVal::Arr(self.ex_referenced.iter().map(|s| OVal::str(s.as_str())).collect())),
                    ("passed", OVal::UInt(self.ex_pass)),
                    ("failed", OVal::UInt(self.ex_fail)),
                    ("missing", OVal::Arr(self.ex_missing.iter().map(|s| OVal::str(s.as_str())).collect())),
                ]),
            ),
            (
                "adapter",
                OVal::obj_from(vec![
                    ("expected", OVal::Bool(self.ad_expected)),
                    ("hasAdapter", OVal::Bool(self.ad_has_adapter)),
                    ("executed", OVal::UInt(self.ad_executed)),
                    ("pass", OVal::UInt(self.ad_pass)),
                    ("fail", OVal::UInt(self.ad_fail)),
                    ("unsupported", OVal::UInt(self.ad_unsupported)),
                ]),
            ),
            (
                "rustImpl",
                OVal::obj_from(vec![
                    ("pureCore", OVal::Arr(self.pure_core.iter().map(|s| OVal::str(s.as_str())).collect())),
                    ("runtime", OVal::Arr(self.runtime.iter().map(|s| OVal::str(s.as_str())).collect())),
                ]),
            ),
            ("knownDivergences", OVal::UInt(self.known_divergences)),
            ("modelCorrection", self.model_correction.to_oval()),
        ])
    }
}

struct SummarizeTotals {
    rules: u64,
    executed: u64,
    not_executed: u64,
    pass: u64,
    fail: u64,
    unsupported: u64,
    not_exec_status: u64,
    ov_total: u64,
    ov_exec_by_existing: u64,
    ov_execd_by_existing: u64,
    ov_adapter_handled: u64,
    ov_adapter_supported: u64,
    ov_union_lower: u64,
    ov_union_upper: u64,
    ad_rules_with: u64,
    ad_rules_exec: u64,
    ad_supported: u64,
    ad_executed: u64,
    ad_pass: u64,
    ad_fail: u64,
    ad_unsupported: u64,
    ad_all_unsup: u64,
    ex_rules_with: u64,
    ex_rules_exec: u64,
    ex_linked: u64,
    ex_pass: u64,
    ex_fail: u64,
    ex_missing: u64,
}

fn summarize_rules(list: &[&RuleRec]) -> SummarizeTotals {
    let mut s = SummarizeTotals {
        rules: list.len() as u64,
        executed: 0,
        not_executed: 0,
        pass: 0,
        fail: 0,
        unsupported: 0,
        not_exec_status: 0,
        ov_total: 0,
        ov_exec_by_existing: 0,
        ov_execd_by_existing: 0,
        ov_adapter_handled: 0,
        ov_adapter_supported: 0,
        ov_union_lower: 0,
        ov_union_upper: 0,
        ad_rules_with: 0,
        ad_rules_exec: 0,
        ad_supported: 0,
        ad_executed: 0,
        ad_pass: 0,
        ad_fail: 0,
        ad_unsupported: 0,
        ad_all_unsup: 0,
        ex_rules_with: 0,
        ex_rules_exec: 0,
        ex_linked: 0,
        ex_pass: 0,
        ex_fail: 0,
        ex_missing: 0,
    };
    for r in list {
        if r.executed {
            s.executed += 1;
        } else {
            s.not_executed += 1;
        }
        match r.status.as_str() {
            "pass" => s.pass += 1,
            "fail" => s.fail += 1,
            "unsupported" => s.unsupported += 1,
            "not-executed" => s.not_exec_status += 1,
            _ => {}
        }
        s.ov_total += r.ov_total;
        s.ov_exec_by_existing += r.ov_file_level;
        s.ov_execd_by_existing += r.ov_exec_existing;
        s.ov_adapter_handled += r.ov_adapter_handled;
        s.ov_adapter_supported += r.ov_adapter_supported;
        s.ov_union_lower += r.ov_union_lower;
        s.ov_union_upper += r.ov_union_upper;
        if r.ad_has_adapter {
            s.ad_rules_with += 1;
        }
        if r.ad_executed > 0 {
            s.ad_rules_exec += 1;
        }
        s.ad_supported += r.ad_supported;
        s.ad_executed += r.ad_executed;
        if r.ad_all_unsupported {
            s.ad_all_unsup += 1;
        }
        s.ad_pass += r.ad_pass;
        s.ad_fail += r.ad_fail;
        s.ad_unsupported += r.ad_unsupported;
        if !r.ex_referenced.is_empty() {
            s.ex_rules_with += 1;
        }
        if !r.ex_resolved.is_empty() {
            s.ex_rules_exec += 1;
        }
        s.ex_linked += r.ex_resolved.len() as u64;
        s.ex_pass += r.ex_pass;
        s.ex_fail += r.ex_fail;
        s.ex_missing += r.ex_missing.len() as u64;
    }
    s
}

impl SummarizeTotals {
    fn to_entries(&self) -> Vec<(&'static str, OVal)> {
        vec![
            ("rules", OVal::UInt(self.rules)),
            ("executed", OVal::UInt(self.executed)),
            ("notExecuted", OVal::UInt(self.not_executed)),
            ("passing", OVal::UInt(self.pass)),
            ("failing", OVal::UInt(self.fail)),
            ("unsupported", OVal::UInt(self.unsupported)),
            (
                "byStatus",
                OVal::obj_from(vec![
                    ("pass", OVal::UInt(self.pass)),
                    ("fail", OVal::UInt(self.fail)),
                    ("unsupported", OVal::UInt(self.unsupported)),
                    ("not-executed", OVal::UInt(self.not_exec_status)),
                ]),
            ),
            (
                "oracleVectors",
                OVal::obj_from(vec![
                    ("total", OVal::UInt(self.ov_total)),
                    ("executableByExistingOracleTests", OVal::UInt(self.ov_exec_by_existing)),
                    ("executedByExistingOracleTests", OVal::UInt(self.ov_execd_by_existing)),
                    ("adapterHandled", OVal::UInt(self.ov_adapter_handled)),
                    ("adapterSupported", OVal::UInt(self.ov_adapter_supported)),
                    ("unionLowerBound", OVal::UInt(self.ov_union_lower)),
                    ("unionUpperBound", OVal::UInt(self.ov_union_upper)),
                ]),
            ),
            (
                "adapter",
                OVal::obj_from(vec![
                    ("rulesWithAdapter", OVal::UInt(self.ad_rules_with)),
                    ("rulesExecuted", OVal::UInt(self.ad_rules_exec)),
                    ("supported", OVal::UInt(self.ad_supported)),
                    ("executed", OVal::UInt(self.ad_executed)),
                    ("pass", OVal::UInt(self.ad_pass)),
                    ("fail", OVal::UInt(self.ad_fail)),
                    ("unsupported", OVal::UInt(self.ad_unsupported)),
                    ("allUnsupportedRules", OVal::UInt(self.ad_all_unsup)),
                ]),
            ),
            (
                "existingTests",
                OVal::obj_from(vec![
                    ("rulesWithExistingTests", OVal::UInt(self.ex_rules_with)),
                    ("rulesWithExecutedExistingTests", OVal::UInt(self.ex_rules_exec)),
                    ("linkedTests", OVal::UInt(self.ex_linked)),
                    ("passedTests", OVal::UInt(self.ex_pass)),
                    ("failedTests", OVal::UInt(self.ex_fail)),
                    ("missingTestRefs", OVal::UInt(self.ex_missing)),
                ]),
            ),
        ]
    }
}

pub fn build_and_render(repo_root: &Path, opts: &ReportOpts) -> Result<(OVal, String, String), String> {
    let (m_raw, m_doc) = read_input(repo_root, &opts.mapping, "mapping.json", false)?.ok_or_else(|| "missing mapping.json".to_string())?;
    let (a_raw, a_doc) = read_input(repo_root, &opts.adapter_results, "adapter-results.json", false)?.ok_or_else(|| "missing adapter-results.json".to_string())?;
    let (e_raw, e_doc) = read_input(repo_root, &opts.existing_test_results, "existing-test-results.json", false)?.ok_or_else(|| "missing existing-test-results.json".to_string())?;
    validate_mapping_doc(&m_doc)?;
    validate_adapter_doc(&a_doc)?;
    validate_existing_doc(&e_doc)?;

    // blocking-rules.json
    let blocking_opt = read_input(repo_root, &opts.blocking_rules, "blocking-rules.json", true)?;
    let (b_raw, blocking_ids, blocking_dups) = match blocking_opt {
        None => (None, Vec::new(), 0usize),
        Some((raw, doc)) => {
            if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
                return Err("blocking-rules.json schemaVersion must be 1".to_string());
            }
            let Some(arr) = doc.get("rules").and_then(OVal::as_arr) else {
                return Err("blocking-rules.json missing rules[]".to_string());
            };
            let mut ids = Vec::new();
            for item in arr {
                let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                    return Err("blocking-rules.json rules[] entries must be non-empty rule id strings".to_string());
                };
                ids.push(s.to_string());
            }
            let uniq = unique_sorted(ids.clone());
            let dups = ids.len() - uniq.len();
            (Some(raw), uniq, dups)
        }
    };

    // runtime-wiring.json
    let rw_opt = read_input(repo_root, &opts.runtime_wiring, "runtime-wiring.json", true)?;
    let (rw_raw, rw_counts, rw_by_rule) = match rw_opt {
        None => (None, [0u64; 4], BTreeMap::new()),
        Some((raw, doc)) => {
            if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
                return Err("runtime-wiring.json schemaVersion must be 1".to_string());
            }
            let Some(entries) = doc.get("rules").and_then(OVal::as_obj) else {
                return Err("runtime-wiring.json missing rules object".to_string());
            };
            let blocking_set: BTreeSet<&str> = blocking_ids.iter().map(String::as_str).collect();
            let mut by_rule = BTreeMap::new();
            let mut counts = [0u64; 4]; // total, runtimeWired, coreOnly, dataOnly
            for (id, entry) in entries {
                let status = entry.get("status").and_then(OVal::as_str).unwrap_or("");
                match status {
                    "runtime-wired" => counts[1] += 1,
                    "core-only" => counts[2] += 1,
                    "data-only" => counts[3] += 1,
                    _ => return Err(format!("runtime-wiring.json invalid status for {id}: {status}")),
                }
                if !blocking_set.is_empty() && !blocking_set.contains(id.as_str()) {
                    return Err(format!("runtime-wiring.json contains rule not in blocking-rules.json: {id}"));
                }
                counts[0] += 1;
                by_rule.insert(id.clone(), status.to_string());
            }
            if !blocking_set.is_empty() {
                for id in &blocking_set {
                    if !by_rule.contains_key(*id) {
                        return Err(format!("blocking rule missing from runtime-wiring.json: {id}"));
                    }
                }
            }
            (Some(raw), counts, by_rule)
        }
    };

    // handoff-notes.md
    let (notes_raw, notes_text) = if opts.handoff_notes.exists() {
        let bytes = fs::read(&opts.handoff_notes)
            .map_err(|e| format!("cannot read {}: {e}", rel_display(repo_root, &opts.handoff_notes)))?;
        let text = String::from_utf8(bytes.clone())
            .map_err(|e| format!("invalid UTF-8 in handoff-notes.md: {e}"))?;
        (Some(bytes), text)
    } else {
        (None, String::new())
    };

    // reference-divergences.json
    let ref_opt = read_input(
        repo_root,
        &opts.reference_divergences,
        "verification/c4/reference-divergences.json",
        true,
    )?;
    let (ref_raw, ref_entries, ref_by_rule, ref_missing) = match ref_opt {
        None => (None, Vec::new(), BTreeMap::new(), true),
        Some((raw, doc)) => {
            let Some(arr) = doc.get("divergences").and_then(OVal::as_arr) else {
                return Err("reference-divergences.json missing divergences[]".to_string());
            };
            let mut entries = Vec::new();
            let mut by_rule: BTreeMap<String, Vec<DivEntry>> = BTreeMap::new();
            for item in arr {
                if item.as_obj().is_none() {
                    continue;
                }
                let rule_id = item.get("ruleId").and_then(OVal::as_str).unwrap_or("");
                if rule_id.is_empty() {
                    continue;
                }
                let entry = DivEntry {
                    id: item.get("id").and_then(OVal::as_str).unwrap_or("").to_string(),
                    rule_id: rule_id.to_string(),
                    classification: item.get("classification").and_then(OVal::as_str).unwrap_or("unknown").to_string(),
                    severity: item.get("severity").cloned().unwrap_or(OVal::Null),
                    summary: item.get("summary").and_then(OVal::as_str).unwrap_or("").to_string(),
                    issue: item.get("issue").cloned().unwrap_or(OVal::Null),
                };
                by_rule.entry(rule_id.to_string()).or_default().push(entry.clone());
                entries.push(entry);
            }
            for list in by_rule.values_mut() {
                list.sort_by(|a, b| cmp_js_str(&a.id, &b.id));
            }
            entries.sort_by(|a, b| cmp_js_str(&a.rule_id, &b.rule_id).then_with(|| cmp_js_str(&a.id, &b.id)));
            (Some(raw), entries, by_rule, false)
        }
    };

    // divergence-crosswalk.json
    let cw_opt = read_input(repo_root, &opts.divergence_crosswalk, "divergence-crosswalk.json", true)?;
    let (cw_raw, cw_rules) = match cw_opt {
        None => (None, BTreeMap::new()),
        Some((raw, doc)) => {
            if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
                return Err("divergence-crosswalk.json schemaVersion must be 1".to_string());
            }
            let Some(entries) = doc.get("rules").and_then(OVal::as_obj) else {
                return Err("divergence-crosswalk.json missing rules object".to_string());
            };
            let mut rules = BTreeMap::new();
            for (rule_id, item) in entries {
                if item.as_obj().is_none() {
                    return Err(format!("divergence-crosswalk.json entry for {rule_id} must be an object"));
                }
                let verdict = item.get("verdict").and_then(OVal::as_str).unwrap_or("");
                if !matches!(verdict, "explained" | "new-finding" | "unsupported") {
                    return Err(format!(
                        "divergence-crosswalk.json entry {rule_id} has invalid verdict {verdict:?}"
                    ));
                }
                let issue = item
                    .get("issue")
                    .filter(|v| !v.is_null())
                    .map(OVal::js_to_string)
                    .filter(|s| !s.is_empty());
                rules.insert(
                    rule_id.clone(),
                    CrosswalkRule {
                        verdict: verdict.to_string(),
                        divergence_ids: to_string_list(item.get("divergenceIds")),
                        issue,
                        note: item.get("note").and_then(OVal::as_str).unwrap_or("").to_string(),
                    },
                );
            }
            (Some(raw), rules)
        }
    };

    // model-corrections.json
    let mc_opt = read_input(repo_root, &opts.model_corrections, "model-corrections.json", true)?;
    let (mc_raw, mc_present, mc_decisions, mc_rule_index, mc_pending_rules, mc_follow_rules, mc_open_rules, mc_pending_decs, mc_follow_decs, mc_open_decs, mc_baseline_note, mc_dnt_note) = match mc_opt {
        None => (None, false, Vec::new(), BTreeMap::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), String::new(), String::new()),
        Some((raw, doc)) => {
            if doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
                return Err("model-corrections.json schemaVersion must be 1".to_string());
            }
            let Some(raw_decs) = doc.get("decisions").and_then(OVal::as_arr) else {
                return Err("model-corrections.json missing decisions[]".to_string());
            };
            let mut seen = BTreeSet::new();
            let mut decisions = Vec::new();
            for item in raw_decs {
                let Some(id) = item.get("id").and_then(OVal::as_str).filter(|s| !s.is_empty()) else {
                    return Err("model-corrections.json decision missing id".to_string());
                };
                if !seen.insert(id.to_string()) {
                    return Err(format!("model-corrections.json duplicate decision id {id}"));
                }
                decisions.push(McDec {
                    id: id.to_string(),
                    topic: item.get("topic").and_then(OVal::as_str).unwrap_or("").to_string(),
                    status: item.get("status").and_then(OVal::as_str).unwrap_or("").to_string(),
                    do_not_treat_as_final: item.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true),
                    rules: to_string_list(item.get("rules")),
                    summary: item.get("summary").and_then(OVal::as_str).unwrap_or("").to_string(),
                });
            }
            let mut rule_index: BTreeMap<String, Vec<McRuleEntry>> = BTreeMap::new();
            if let Some(entries) = doc.get("ruleIndex").and_then(OVal::as_obj) {
                for (rid, val) in entries {
                    let Some(arr) = val.as_arr() else {
                        continue;
                    };
                    let list = arr
                        .iter()
                        .map(|e| McRuleEntry {
                            id: e.get("id").and_then(OVal::as_str).unwrap_or("").to_string(),
                            status: e.get("status").and_then(OVal::as_str).unwrap_or("").to_string(),
                            do_not_treat_as_final: e.get("doNotTreatAsFinal").and_then(OVal::as_bool) == Some(true),
                        })
                        .collect();
                    rule_index.insert(rid.clone(), list);
                }
            }
            for d in &decisions {
                for rid in &d.rules {
                    rule_index.entry(rid.clone()).or_insert_with(|| {
                        vec![McRuleEntry {
                            id: d.id.clone(),
                            status: d.status.clone(),
                            do_not_treat_as_final: d.do_not_treat_as_final,
                        }]
                    });
                }
            }
            let mut pending_r = Vec::new();
            let mut follow_r = Vec::new();
            let mut open_r = Vec::new();
            for (rid, entries) in &rule_index {
                let p = entries.iter().any(|e| e.do_not_treat_as_final || is_pending(&e.status));
                let f = entries.iter().any(|e| is_follow_up(&e.status));
                let o = entries.iter().any(|e| is_open(&e.status));
                if p {
                    pending_r.push(rid.clone());
                } else if f {
                    follow_r.push(rid.clone());
                } else if o {
                    open_r.push(rid.clone());
                }
            }
            sort_js(&mut pending_r);
            sort_js(&mut follow_r);
            sort_js(&mut open_r);
            let pending_d = unique_sorted(pending_r.iter().flat_map(|r| {
                rule_index.get(r).into_iter().flatten().filter(|e| e.do_not_treat_as_final || is_pending(&e.status)).map(|e| e.id.clone())
            }));
            let follow_d = unique_sorted(follow_r.iter().flat_map(|r| {
                rule_index.get(r).into_iter().flatten().filter(|e| is_follow_up(&e.status)).map(|e| e.id.clone())
            }));
            let open_d = unique_sorted(open_r.iter().flat_map(|r| {
                rule_index.get(r).into_iter().flatten().filter(|e| is_open(&e.status)).map(|e| e.id.clone())
            }));
            let base_note = doc.get("baselineNote").and_then(OVal::as_str).unwrap_or("").to_string();
            let dnt_note = doc.get("doNotTreatAsFinalNote").and_then(OVal::as_str).unwrap_or("").to_string();
            (Some(raw), true, decisions, rule_index, pending_r, follow_r, open_r, pending_d, follow_d, open_d, base_note, dnt_note)
        }
    };

    let m_totals = m_doc.get_or_null("totals");
    let a_totals = a_doc.get_or_null("totals");
    let e_totals = e_doc.get_or_null("totals");
    let m_rules = m_doc.get("rules").and_then(OVal::as_arr).ok_or_else(|| "mapping.json missing rules[]".to_string())?;
    let a_rules = a_doc.get("rules").and_then(OVal::as_arr).ok_or_else(|| "adapter-results.json missing rules[]".to_string())?;
    let e_bins = e_doc.get("binaries").and_then(OVal::as_arr).ok_or_else(|| "existing-test-results.json missing binaries[]".to_string())?;

    if let Some(m_of) = m_totals.get("oracleFiles") {
        if u64_or_zero(Some(m_of)) != u64_or_zero(a_doc.get("files")) {
            return Err("oracle file count drift between mapping.json and adapter-results.json".to_string());
        }
    }
    if let Some(m_ov) = m_totals.get("oracleVectors") {
        if u64_or_zero(Some(m_ov)) != u64_or_zero(a_totals.get("vectors")) {
            return Err("oracle vector total drift between mapping.json and adapter-results.json".to_string());
        }
    }
    if u64_or_zero(a_totals.get("rules")) != m_rules.len() as u64 {
        return Err("rule count drift between mapping.json and adapter-results.json".to_string());
    }

    let mut warnings = Vec::new();
    if blocking_dups > 0 {
        warnings.push(format!("blocking-rules.json contains {blocking_dups} duplicate rule id(s)"));
    }

    let ctx = TestContext::build(&e_doc, &m_doc)?;
    let adapter_rows: BTreeMap<&str, &OVal> = a_rules
        .iter()
        .map(|r| (r.get("ruleId").and_then(OVal::as_str).unwrap_or(""), r))
        .collect();
    let mapping_ids: BTreeSet<&str> = m_rules
        .iter()
        .map(|r| r.get("ruleId").and_then(OVal::as_str).unwrap_or(""))
        .collect();
    for rid in adapter_rows.keys() {
        if !mapping_ids.contains(rid) {
            return Err(format!("adapter-results.json contains rule {rid} that is not present in mapping.json"));
        }
    }

    let mut crosswalk_applied = BTreeSet::new();
    let assess = |rule_id: &str, kind: &str, cw_applied: Option<&mut BTreeSet<String>>| -> DivAssessment {
        let matching = ref_by_rule.get(rule_id).cloned().unwrap_or_default();
        let matching_ids: Vec<String> = matching.iter().map(|d| d.id.clone()).collect();
        let cw = cw_rules.get(rule_id);
        if cw.is_some() {
            if let Some(set) = cw_applied {
                set.insert(rule_id.to_string());
            }
        }
        let divergence_ids = cw
            .filter(|c| !c.divergence_ids.is_empty())
            .map(|c| c.divergence_ids.clone())
            .unwrap_or_else(|| matching_ids.clone());
        if kind == "unsupported" {
            let related = if divergence_ids.is_empty() {
                "no matching reference divergence".to_string()
            } else {
                format!("related documented divergence(s): {}", divergence_ids.join(", "))
            };
            let note = match cw.filter(|c| c.verdict == "unsupported" && !c.note.is_empty()) {
                Some(c) => format!("adapter limitation (not a mismatch); {}; {related}", c.note),
                None => format!("adapter limitation (not a mismatch); {related}"),
            };
            return DivAssessment {
                kind: kind.to_string(),
                verdict: "unsupported".to_string(),
                label: "adapter limitation (not a mismatch)".to_string(),
                matching_divergence_ids: divergence_ids,
                crosswalk_applied: cw.is_some(),
                issue: cw.and_then(|c| c.issue.clone()),
                note,
                divergences: matching,
            };
        }
        if let Some(c) = cw {
            if c.verdict == "new-finding" || c.verdict == "unsupported" {
                let label = if !divergence_ids.is_empty() {
                    "not explained by documented divergence(s) -> new handoff/issue candidate"
                } else {
                    "not in reference-divergences (new) -> handoff/issue candidate"
                };
                let note = if c.note.is_empty() {
                    "existing divergence entry does not explain the current mismatches; new conformance finding."
                } else {
                    &c.note
                };
                return DivAssessment {
                    kind: kind.to_string(),
                    verdict: "new-finding".to_string(),
                    label: label.to_string(),
                    matching_divergence_ids: divergence_ids,
                    crosswalk_applied: true,
                    issue: c.issue.clone(),
                    note: note.to_string(),
                    divergences: matching,
                };
            }
            let note = if c.note.is_empty() {
                "documented divergence explains the current mismatches; confirm and do not treat as new."
            } else {
                &c.note
            };
            return DivAssessment {
                kind: kind.to_string(),
                verdict: "documented".to_string(),
                label: "documented divergence (confirm; not new)".to_string(),
                matching_divergence_ids: divergence_ids,
                crosswalk_applied: true,
                issue: c.issue.clone(),
                note: note.to_string(),
                divergences: matching,
            };
        }
        if !divergence_ids.is_empty() {
            return DivAssessment {
                kind: kind.to_string(),
                verdict: "documented".to_string(),
                label: "documented divergence (confirm; not new)".to_string(),
                matching_divergence_ids: divergence_ids.clone(),
                crosswalk_applied: false,
                issue: None,
                note: format!("rule has matching divergence id(s): {}; confirm they explain these mismatches (not new).", divergence_ids.join(", ")),
                divergences: matching,
            };
        }
        DivAssessment {
            kind: kind.to_string(),
            verdict: "new-finding".to_string(),
            label: "not in reference-divergences (new) -> handoff/issue candidate".to_string(),
            matching_divergence_ids: Vec::new(),
            crosswalk_applied: false,
            issue: None,
            note: "no matching divergence entry found; evaluate as a new conformance finding against Goal 5 reference truth.".to_string(),
            divergences: matching,
        }
    };

    let blocking_set: BTreeSet<&str> = blocking_ids.iter().map(String::as_str).collect();
    let mut rules = Vec::new();
    let mut adapter_mismatches = Vec::new();

    for mr in m_rules {
        let rule_id = mr.get("ruleId").and_then(OVal::as_str).unwrap_or("");
        let domain = mr.get("domain").and_then(OVal::as_str).unwrap_or("unknown");
        let conf_class = mr.get("conformanceClass").and_then(OVal::as_str).unwrap_or("unknown");
        let raw_prio = mr.get("handoffPriority").and_then(OVal::as_str).unwrap_or("none");
        let handoff_priority = if PRIORITY_ORDER.contains(&raw_prio) { raw_prio } else { "none" };
        let exec = mr.get("executor").filter(|v| v.as_obj().is_some());
        let ov_total = u64_or_zero(exec.and_then(|e| e.get("oracleVectors")).or_else(|| mr.get("oracleVectors")));
        let ov_exec_cfg = u64_or_zero(exec.and_then(|e| e.get("oracleVectorsExecutable")).or_else(|| mr.get("oracleVectorsExecutable")));
        let ov_file_level = u64_or_zero(exec.and_then(|e| e.get("oracleVectorsFileLevel")).or_else(|| mr.get("oracleVectorsFileLevel")));
        let oracle_files = to_string_list(exec.and_then(|e| e.get("oracleFiles")).or_else(|| mr.get("oracleFiles")));
        let ad_expected = exec.and_then(|e| e.get("adapter")).and_then(OVal::as_bool) == Some(true);
        let Some(&row) = adapter_rows.get(rule_id) else {
            return Err(format!("adapter-results.json missing rule row for {rule_id}; regenerate adapter-results.json"));
        };
        if u64_or_zero(row.get("vectors")) != ov_total {
            return Err(format!("oracle vector count drift for {rule_id}"));
        }
        let ad_has = row.get("hasAdapter").and_then(OVal::as_bool) == Some(true);
        let ad_vecs = u64_or_zero(row.get("vectors"));
        let ad_exec = u64_or_zero(row.get("executed"));
        let ad_pass = u64_or_zero(row.get("pass"));
        let ad_fail = u64_or_zero(row.get("fail"));
        let ad_unsup = u64_or_zero(row.get("unsupported"));
        let ad_sup = ad_pass + ad_fail;
        let ad_all_unsup = ad_has && ad_exec > 0 && ad_sup == 0 && ad_unsup > 0;
        if ad_exec != ad_pass + ad_fail + ad_unsup {
            warnings.push(format!("adapter row {rule_id}: executed ({ad_exec}) != pass+fail+unsupported ({})", ad_pass + ad_fail + ad_unsup));
        }
        if ad_expected != ad_has {
            adapter_mismatches.push(rule_id.to_string());
        }

        let refs = to_string_list(exec.and_then(|e| e.get("existingTests")));
        let mut resolved_map: BTreeMap<String, ResultTestEntry> = BTreeMap::new();
        let mut unresolved_refs = Vec::new();
        for rref in &refs {
            let entries = ctx.resolve_ref(rref);
            if entries.is_empty() {
                unresolved_refs.push(rref.clone());
            } else {
                for entry in entries {
                    resolved_map.insert(format!("{}::{}", entry.binary, entry.name), entry);
                }
            }
        }
        if refs.is_empty() {
            if let Some(list) = ctx.tests_for_rule.get(rule_id) {
                for mt in list {
                    for entry in ctx.resolve_ref(&format!("{}::{}", mt.binary, mt.test)) {
                        resolved_map.insert(format!("{}::{}", entry.binary, entry.name), entry);
                    }
                }
            }
        }
        let mut resolved: Vec<ResultTestEntry> = resolved_map.into_values().collect();
        resolved.sort_by(|x, y| cmp_js_str(&x.binary, &y.binary).then_with(|| cmp_js_str(&x.name, &y.name)));
        let ex_pass = resolved.iter().filter(|e| e.status == "ok").count() as u64;
        let ex_fail = resolved.iter().filter(|e| e.status == "failed").count() as u64;
        let ex_ignored = resolved.iter().filter(|e| e.status == "ignored").count() as u64;

        let mut oracle_test_entries = ctx.oracle_tests_for_rule.get(rule_id).cloned().unwrap_or_default();
        oracle_test_entries.sort_by(|x, y| cmp_js_str(&x.binary, &y.binary).then_with(|| cmp_js_str(&x.test, &y.test)));
        let oracle_test_status: Vec<(String, String, bool, bool)> = oracle_test_entries
            .iter()
            .map(|mt| {
                let found = ctx.resolve_ref(&format!("{}::{}", mt.binary, mt.test));
                (mt.binary.clone(), mt.test.clone(), !found.is_empty(), found.iter().any(|e| e.status == "failed"))
            })
            .collect();
        let all_oracle_ran = !oracle_test_status.is_empty() && oracle_test_status.iter().all(|x| x.2);
        let mut ex_exec_vecs = 0u64;
        let mut oracle_note = None;
        if !oracle_test_entries.is_empty() {
            if all_oracle_ran {
                ex_exec_vecs = ov_exec_cfg;
            } else {
                oracle_note = Some("linked oracle-corpus existing test(s) did not run in existing-test-results.json");
            }
        } else if ov_exec_cfg > 0 {
            if !resolved.is_empty() && resolved.iter().all(|e| e.status != "missing") {
                ex_exec_vecs = ov_exec_cfg;
            } else {
                oracle_note = Some("mapping lists executable oracle vectors but no linked oracle-corpus test ran");
            }
        }
        if ov_exec_cfg > ov_total {
            warnings.push(format!("rule {rule_id}: oracleVectorsExecutable ({ov_exec_cfg}) exceeds oracleVectors ({ov_total})"));
        }

        let failed_existing: Vec<&ResultTestEntry> = resolved.iter().filter(|e| e.status == "failed").collect();
        let ok_existing: Vec<&ResultTestEntry> = resolved.iter().filter(|e| e.status == "ok").collect();
        let executed = ad_exec > 0 || !resolved.is_empty();
        let status = if ad_fail > 0 || !failed_existing.is_empty() {
            "fail"
        } else if ad_unsup > 0 {
            "unsupported"
        } else if ad_exec > 0 || !ok_existing.is_empty() {
            "pass"
        } else {
            "not-executed"
        };
        let mut reasons = Vec::new();
        if ad_fail > 0 {
            reasons.push(format!("adapter: {ad_fail} vector(s) failed"));
        }
        if ad_unsup > 0 {
            reasons.push(format!("adapter: {ad_unsup} vector(s) unsupported"));
        }
        if !failed_existing.is_empty() {
            reasons.push(format!(
                "existing test(s) failed: {}",
                failed_existing.iter().map(|e| format!("{}::{}", e.binary, e.name)).collect::<Vec<_>>().join(", ")
            ));
        }
        if ad_exec > 0 && ad_fail == 0 && ad_unsup == 0 {
            reasons.push(format!("adapter: {ad_pass}/{ad_exec} vector(s) passed"));
        }
        if !ok_existing.is_empty() {
            reasons.push(format!("existing tests: {} passed", ok_existing.len()));
        }
        if !resolved.is_empty() && ok_existing.is_empty() && failed_existing.is_empty() {
            reasons.push("existing tests: linked test(s) did not pass (ignored)".to_string());
        }
        if !unresolved_refs.is_empty() {
            reasons.push(format!(
                "existing test(s) not found in existing-test-results.json: {}",
                unresolved_refs.join(", ")
            ));
        }
        if let Some(n) = oracle_note {
            reasons.push(n.to_string());
        }
        if status == "not-executed" {
            if ad_expected {
                reasons.push("adapter expected but executed 0 vectors".to_string());
            }
            if !refs.is_empty() && resolved.is_empty() {
                reasons.push("existing test executor declared but no linked test result found".to_string());
            }
            if refs.is_empty() && !ad_expected {
                reasons.push("no executor mapped (no existing test and no adapter)".to_string());
            }
        }

        let pure_core = to_string_list(mr.get("rustImpl").and_then(|v| v.get("pureCore")));
        let runtime = to_string_list(mr.get("rustImpl").and_then(|v| v.get("runtime")));
        let union_lower = ad_sup.max(ex_exec_vecs);
        let union_upper = ov_total.min(ad_sup + ex_exec_vecs);
        let ref_div_ids: Vec<String> = ref_by_rule
            .get(rule_id)
            .map(|l| l.iter().map(|d| d.id.clone()).collect())
            .unwrap_or_default();
        let div_assessment = if ad_fail > 0 {
            Some(assess(rule_id, "mismatch", Some(&mut crosswalk_applied)))
        } else if ad_unsup > 0 {
            Some(assess(rule_id, "unsupported", Some(&mut crosswalk_applied)))
        } else {
            None
        };
        let mc_status = model_status_for_entries(mc_rule_index.get(rule_id).map(Vec::as_slice).unwrap_or(&[]));
        let issue = mr.get("issue").and_then(OVal::as_str).map(ToString::to_string);
        let known_divs = match mr.get("knownDivergences") {
            Some(OVal::Arr(arr)) => arr.len() as u64,
            other => u64_or_zero(other),
        };
        let is_blocking = blocking_set.contains(rule_id);
        let json = OVal::obj_from(vec![
            ("ruleId", OVal::str(rule_id)),
            ("domain", OVal::str(domain)),
            ("title", OVal::str(mr.get("title").and_then(OVal::as_str).unwrap_or(""))),
            ("conformanceClass", OVal::str(conf_class)),
            ("handoffPriority", OVal::str(handoff_priority)),
            ("classification", mr.get("classification").cloned().unwrap_or(OVal::Null)),
            ("leanStatus", mr.get("leanStatus").cloned().unwrap_or(OVal::Null)),
            ("issue", mr.get("issue").cloned().unwrap_or(OVal::Null)),
            ("knownDivergences", OVal::UInt(known_divs)),
            ("reason", OVal::str(mr.get("reason").and_then(OVal::as_str).unwrap_or(""))),
            (
                "rustImpl",
                OVal::obj_from(vec![
                    ("pureCore", OVal::Arr(pure_core.iter().map(|s| OVal::str(s.as_str())).collect())),
                    ("runtime", OVal::Arr(runtime.iter().map(|s| OVal::str(s.as_str())).collect())),
                ]),
            ),
            ("blocking", OVal::Bool(is_blocking)),
            ("executed", OVal::Bool(executed)),
            ("status", OVal::str(status)),
            ("reasons", OVal::Arr(reasons.iter().map(|s| OVal::str(s.as_str())).collect())),
            (
                "oracleVectors",
                OVal::obj_from(vec![
                    ("total", OVal::UInt(ov_total)),
                    ("executableByExistingOracleTests", OVal::UInt(ov_file_level)),
                    ("executedByExistingOracleTests", OVal::UInt(ex_exec_vecs)),
                    ("adapterHandled", OVal::UInt(ad_exec)),
                    ("adapterSupported", OVal::UInt(ad_sup)),
                    ("unionLowerBound", OVal::UInt(union_lower)),
                    ("unionUpperBound", OVal::UInt(union_upper)),
                ]),
            ),
            ("oracleFiles", OVal::Arr(oracle_files.iter().map(|s| OVal::str(s.as_str())).collect())),
            ("referenceDivergenceIds", OVal::Arr(ref_div_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
            ("divergenceAssessment", div_assessment.as_ref().map_or(OVal::Null, DivAssessment::to_oval)),
            ("modelCorrection", mc_status.to_oval()),
            (
                "adapter",
                OVal::obj_from(vec![
                    ("expected", OVal::Bool(ad_expected)),
                    ("hasAdapter", OVal::Bool(ad_has)),
                    ("vectors", OVal::UInt(ad_vecs)),
                    ("executed", OVal::UInt(ad_exec)),
                    ("supported", OVal::UInt(ad_sup)),
                    ("pass", OVal::UInt(ad_pass)),
                    ("fail", OVal::UInt(ad_fail)),
                    ("unsupported", OVal::UInt(ad_unsup)),
                    ("allUnsupported", OVal::Bool(ad_all_unsup)),
                ]),
            ),
            (
                "existingTests",
                OVal::obj_from(vec![
                    ("referenced", OVal::Arr(refs.iter().map(|s| OVal::str(s.as_str())).collect())),
                    (
                        "resolved",
                        OVal::Arr(
                            resolved
                                .iter()
                                .map(|e| {
                                    OVal::obj_from(vec![
                                        ("binary", OVal::str(&e.binary)),
                                        ("name", OVal::str(&e.name)),
                                        ("status", OVal::str(&e.status)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    ("pass", OVal::UInt(ex_pass)),
                    ("fail", OVal::UInt(ex_fail)),
                    ("ignored", OVal::UInt(ex_ignored)),
                    ("missing", OVal::Arr(unresolved_refs.iter().map(|s| OVal::str(s.as_str())).collect())),
                    (
                        "oracleTests",
                        OVal::Arr(
                            oracle_test_status
                                .iter()
                                .map(|(b, t, ran, failed)| {
                                    OVal::obj_from(vec![
                                        ("binary", OVal::str(b)),
                                        ("test", OVal::str(t)),
                                        ("ran", OVal::Bool(*ran)),
                                        ("failed", OVal::Bool(*failed)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    ("oracleVectorsExecuted", OVal::UInt(ex_exec_vecs)),
                ]),
            ),
        ]);

        rules.push(RuleRec {
            rule_id: rule_id.to_string(),
            domain: domain.to_string(),
            title: mr.get("title").and_then(OVal::as_str).unwrap_or("").to_string(),
            conformance_class: conf_class.to_string(),
            handoff_priority: handoff_priority.to_string(),
            issue,
            known_divergences: known_divs,
            reason: mr.get("reason").and_then(OVal::as_str).unwrap_or("").to_string(),
            pure_core,
            runtime,
            executed,
            status: status.to_string(),
            ov_total,
            ov_file_level,
            ov_exec_existing: ex_exec_vecs,
            ov_adapter_handled: ad_exec,
            ov_adapter_supported: ad_sup,
            ov_union_lower: union_lower,
            ov_union_upper: union_upper,
            oracle_files,
            div_assessment,
            model_correction: mc_status,
            ad_expected,
            ad_has_adapter: ad_has,
            ad_executed: ad_exec,
            ad_supported: ad_sup,
            ad_pass,
            ad_fail,
            ad_unsupported: ad_unsup,
            ad_all_unsupported: ad_all_unsup,
            ex_referenced: refs,
            ex_resolved: resolved,
            ex_pass,
            ex_fail,
            ex_ignored,
            ex_missing: unresolved_refs,
            json,
        });
    }

    if !adapter_mismatches.is_empty() {
        let mut sample = adapter_mismatches[..adapter_mismatches.len().min(20)].join(", ");
        if adapter_mismatches.len() > 20 {
            sample.push_str(", ...");
        }
        warnings.push(format!(
            "adapter mapping/result mismatch for {} rule(s): {sample}",
            adapter_mismatches.len()
        ));
    }
    let rule_by_id: BTreeMap<&str, &RuleRec> = rules.iter().map(|r| (r.rule_id.as_str(), r)).collect();
    for r in &rules {
        if r.ad_all_unsupported && r.conformance_class == "vector-executable" && r.ex_referenced.is_empty() {
            warnings.push(format!(
                "mapping classifies all-unsupported adapter rule {} as vector-executable with no existing test coverage (expected known-divergence/uncovered/runtime-path fall-through)",
                r.rule_id
            ));
        }
    }
    if ref_missing {
        warnings.push("reference-divergences.json not found; mismatch/unsupported divergence cross-reference disabled".to_string());
    }
    let ref_ids: BTreeSet<&str> = ref_entries.iter().map(|e| e.id.as_str()).collect();
    for (rid, cw) in &cw_rules {
        if !mapping_ids.contains(rid.as_str()) {
            warnings.push(format!("divergence-crosswalk.json references rule {rid} not present in mapping.json"));
        }
        for id in &cw.divergence_ids {
            if !ref_ids.contains(id.as_str()) {
                warnings.push(format!("divergence-crosswalk.json rule {rid} references divergence id {id} not present in reference-divergences.json"));
            }
        }
        if !crosswalk_applied.contains(rid.as_str()) {
            warnings.push(format!("divergence-crosswalk.json entry for {rid} has no current adapter mismatch or unsupported vectors (stale or already fixed)"));
        }
        if cw.verdict == "unsupported" {
            if let Some(rec) = rule_by_id.get(rid.as_str()) {
                if rec.ad_fail > 0 {
                    warnings.push(format!("divergence-crosswalk.json entry for {rid} is verdict unsupported but {} mismatch vector(s) remain", rec.ad_fail));
                }
            }
        }
    }
    if !mc_present {
        warnings.push("model-corrections.json not found; pending-model-correction flags and lead decisions are absent".to_string());
    }
    for rid in mc_rule_index.keys() {
        if !mapping_ids.contains(rid.as_str()) {
            warnings.push(format!("model-corrections.json ruleIndex references rule {rid} not present in mapping.json"));
        }
    }

    let total_oracle = u64_or_zero(a_totals.get("vectors"));
    let oracle_handled = u64_or_zero(a_totals.get("executed"));
    let oracle_supported: u64 = rules.iter().map(|r| r.ov_adapter_supported).sum();
    let oracle_exec_existing: u64 = rules.iter().map(|r| r.ov_file_level).sum();
    let oracle_execd_existing: u64 = rules.iter().map(|r| r.ov_exec_existing).sum();
    let oracle_union_lower: u64 = rules.iter().map(|r| r.ov_union_lower).sum();
    let oracle_union_upper: u64 = rules.iter().map(|r| r.ov_union_upper).sum();
    let overlap_rules: Vec<&RuleRec> = rules
        .iter()
        .filter(|r| r.ov_adapter_supported > 0 && r.ov_exec_existing > 0)
        .collect();
    let overlap_lower: u64 = overlap_rules
        .iter()
        .map(|r| (r.ov_adapter_supported + r.ov_exec_existing).saturating_sub(r.ov_total))
        .sum();
    let overlap_upper: u64 = overlap_rules
        .iter()
        .map(|r| r.ov_adapter_supported.min(r.ov_exec_existing))
        .sum();
    let mut overlap_ids: Vec<String> = overlap_rules.iter().map(|r| r.rule_id.clone()).collect();
    sort_js(&mut overlap_ids);
    if oracle_handled != oracle_supported + u64_or_zero(a_totals.get("unsupported")) {
        warnings.push(format!(
            "adapter handled ({oracle_handled}) != supported (pass+fail = {oracle_supported}) + unsupported ({})",
            u64_or_zero(a_totals.get("unsupported"))
        ));
    }
    let oracle_files_cnt = u64_or_zero(a_doc.get("files"));
    let oracle_def = format!("Oracle vectors are the committed vectors in verification/c4/oracle-vectors ({oracle_files_cnt} files, {total_oracle} vectors). adapterHandled = vectors handed to Rust adapters, including Unsupported outcomes (runner totals.executed). adapterSupported = vectors that received an adapter verdict (pass + fail); coverage percentages use adapterSupported / total, never adapterHandled. executedByExistingOracleTests = rule vectors actually executed by existing oracle-corpus tests that ran in existing-test-results.json (mapping executor.oracleVectorsExecutable = sum of existing-test-coverage vectorsByRule; filtered tests count only what they execute, e.g. karma-exp-wash.json 16 file vectors -> 2 executed); executableByExistingOracleTests/fileLevelByExistingOracleTests = rule vectors in the linked oracle files before filtering (mapping executor.oracleVectorsFileLevel). Reported separately from adapters. union lower/upper bounds are summed per rule as max(adapterSupported, existingOracleExecuted) and min(total, adapterSupported + existingOracleExecuted); they are exact when no rule mixes partial existing coverage with adapter verdicts. Overlap between adapter-supported and existing-oracle-covered vectors is bounded per rule by max(0, a+e-total)..min(a,e). adapterSupported + existingExecuted is never treated as additive when overlap rules exist.");
    let oracle_section = OVal::obj_from(vec![
        ("files", OVal::UInt(oracle_files_cnt)),
        ("total", OVal::UInt(total_oracle)),
        ("adapterHandled", OVal::UInt(oracle_handled)),
        ("adapterSupported", OVal::UInt(oracle_supported)),
        ("adapterPass", OVal::UInt(u64_or_zero(a_totals.get("pass")))),
        ("adapterFail", OVal::UInt(u64_or_zero(a_totals.get("fail")))),
        ("adapterUnsupported", OVal::UInt(u64_or_zero(a_totals.get("unsupported")))),
        ("executableByExistingOracleTests", OVal::UInt(oracle_exec_existing)),
        ("fileLevelByExistingOracleTests", OVal::UInt(oracle_exec_existing)),
        ("executedByExistingOracleTests", OVal::UInt(oracle_execd_existing)),
        (
            "overlap",
            OVal::obj_from(vec![
                ("rules", OVal::UInt(overlap_rules.len() as u64)),
                ("ruleIds", OVal::Arr(overlap_ids.into_iter().map(OVal::str).collect())),
                ("vectorsLowerBound", OVal::UInt(overlap_lower)),
                ("vectorsUpperBound", OVal::UInt(overlap_upper)),
            ]),
        ),
        (
            "union",
            OVal::obj_from(vec![
                ("lowerBound", OVal::UInt(oracle_union_lower)),
                ("upperBound", OVal::UInt(oracle_union_upper)),
                ("exact", OVal::Bool(oracle_union_lower == oracle_union_upper)),
            ]),
        ),
        (
            "coverage",
            OVal::obj_from(vec![
                ("adapterVerdictPct", pct_2dp(oracle_supported, total_oracle)),
                ("adapterHandledPct", pct_2dp(oracle_handled, total_oracle)),
                ("existingOracleTestsPct", pct_2dp(oracle_execd_existing, total_oracle)),
                ("combinedLowerBoundPct", pct_2dp(oracle_union_lower, total_oracle)),
                ("combinedUpperBoundPct", pct_2dp(oracle_union_upper, total_oracle)),
            ]),
        ),
        ("definition", OVal::str(oracle_def)),
    ]);

    let adapter_section = OVal::obj_from(vec![
        ("rules", OVal::UInt(u64_or_zero(a_totals.get("rules")))),
        ("rulesWithAdapter", OVal::UInt(u64_or_zero(a_totals.get("rulesWithAdapter")))),
        ("rulesExecuted", OVal::UInt(rules.iter().filter(|r| r.ad_executed > 0).count() as u64)),
        ("rulesSupported", OVal::UInt(rules.iter().filter(|r| r.ad_supported > 0).count() as u64)),
        ("rulesFullyPassing", OVal::UInt(rules.iter().filter(|r| r.ad_supported > 0 && r.ad_fail == 0 && r.ad_unsupported == 0).count() as u64)),
        ("rulesWithFailures", OVal::UInt(rules.iter().filter(|r| r.ad_fail > 0).count() as u64)),
        ("rulesWithUnsupported", OVal::UInt(rules.iter().filter(|r| r.ad_unsupported > 0).count() as u64)),
        ("rulesAllUnsupported", OVal::UInt(rules.iter().filter(|r| r.ad_all_unsupported).count() as u64)),
        ("vectors", OVal::UInt(u64_or_zero(a_totals.get("vectors")))),
        ("executed", OVal::UInt(u64_or_zero(a_totals.get("executed")))),
        ("supported", OVal::UInt(rules.iter().map(|r| r.ad_pass + r.ad_fail).sum())),
        ("rulesWithAdapterExecution", OVal::UInt(rules.iter().filter(|r| r.ad_has_adapter && r.ad_pass + r.ad_fail > 0).count() as u64)),
        ("pass", OVal::UInt(u64_or_zero(a_totals.get("pass")))),
        ("fail", OVal::UInt(u64_or_zero(a_totals.get("fail")))),
        ("unsupported", OVal::UInt(u64_or_zero(a_totals.get("unsupported")))),
    ]);

    let mut result_entries = ctx.result_entries.clone();
    result_entries.sort_by(|x, y| cmp_js_str(&x.binary, &y.binary).then_with(|| cmp_js_str(&x.name, &y.name)));
    let failed_tests: Vec<(String, String, Vec<String>)> = result_entries
        .iter()
        .filter(|e| e.status == "failed")
        .map(|e| {
            let rlist = ctx
                .mapping_test_by_key
                .get(&format!("{}::{}", e.binary, e.name))
                .or_else(|| ctx.mapping_test_by_key.get(&e.name))
                .map(|mt| mt.rules.clone())
                .unwrap_or_default();
            (e.binary.clone(), e.name.clone(), rlist)
        })
        .collect();
    let result_keys: BTreeSet<String> = result_entries.iter().map(|e| format!("{}::{}", e.binary, e.name)).collect();
    let mut missing_mapped = Vec::new();
    for mt in &ctx.mapping_tests {
        if !result_keys.contains(&format!("{}::{}", mt.binary, mt.test)) {
            missing_mapped.push(OVal::obj_from(vec![
                ("binary", OVal::str(&mt.binary)),
                ("test", OVal::str(&mt.test)),
                ("corpus", OVal::opt_str(mt.corpus.as_deref())),
                ("rules", OVal::Arr(mt.rules.iter().map(|s| OVal::str(s.as_str())).collect())),
            ]));
        }
    }
    let mapped_keys: BTreeSet<String> = ctx.mapping_tests.iter().map(|mt| format!("{}::{}", mt.binary, mt.test)).collect();
    let mut unmapped_results = Vec::new();
    for e in &result_entries {
        if !mapped_keys.contains(&format!("{}::{}", e.binary, e.name)) && !ctx.mapping_test_by_key.contains_key(&e.name) {
            unmapped_results.push(OVal::obj_from(vec![
                ("binary", OVal::str(&e.binary)),
                ("test", OVal::str(&e.name)),
            ]));
        }
    }
    let expected_targets: Vec<String> = match e_doc.get("targets").and_then(OVal::as_arr) {
        Some(arr) if !arr.is_empty() => arr.iter().map(OVal::js_to_string).collect(),
        _ => EXISTING_TEST_TARGETS.iter().map(|s| s.to_string()).collect(),
    };
    let ran_targets: Vec<String> = e_bins
        .iter()
        .filter_map(|b| b.get("target").and_then(OVal::as_str).filter(|s| !s.is_empty()).map(ToString::to_string))
        .collect();
    let missing_targets: Vec<String> = expected_targets.iter().filter(|t| !ran_targets.contains(t)).cloned().collect();
    let complete = missing_targets.is_empty() && !e_bins.is_empty();
    if !missing_mapped.is_empty() {
        warnings.push(format!("mapping.tests lists {} test(s) not present in existing-test-results.json", missing_mapped.len()));
    }
    if !unmapped_results.is_empty() {
        warnings.push(format!("existing-test-results.json has {} test(s) not listed in mapping.tests", unmapped_results.len()));
    }
    if !missing_targets.is_empty() {
        warnings.push(format!("existing-test-results.json is missing expected test binaries: {}", missing_targets.join(", ")));
    }
    let mut corpus_map: BTreeMap<String, (u64, u64, BTreeSet<String>)> = BTreeMap::new();
    for mt in &ctx.mapping_tests {
        let key = mt.corpus.clone().unwrap_or_else(|| "unknown".to_string());
        let entry = corpus_map.entry(key).or_insert_with(|| (0, 0, BTreeSet::new()));
        entry.0 += 1;
        entry.1 += mt.vectors;
        for f in mt.fixtures.iter().chain(mt.oracle_files.iter()) {
            entry.2.insert(f.clone());
        }
    }
    let mut corpus_keys: Vec<String> = corpus_map.keys().cloned().collect();
    sort_js(&mut corpus_keys);
    let corpus_oval = OVal::Obj(
        corpus_keys
            .into_iter()
            .map(|k| {
                let (t, v, fset) = &corpus_map[&k];
                (k, OVal::obj_from(vec![("tests", OVal::UInt(*t)), ("vectors", OVal::UInt(*v)), ("files", OVal::UInt(fset.len() as u64))]))
            })
            .collect(),
    );
    let mut bins_summary: Vec<OVal> = e_bins
        .iter()
        .map(|b| {
            let ts = b.get("tests").and_then(OVal::as_arr).unwrap_or(&[]);
            OVal::obj_from(vec![
                ("binary", OVal::str(b.get("binary").and_then(OVal::as_str).unwrap_or(""))),
                ("target", OVal::str(b.get("target").and_then(OVal::as_str).unwrap_or(""))),
                ("testCount", OVal::UInt(ts.len() as u64)),
                ("pass", OVal::UInt(ts.iter().filter(|t| t.get("status").and_then(OVal::as_str) == Some("ok")).count() as u64)),
                ("fail", OVal::UInt(ts.iter().filter(|t| t.get("status").and_then(OVal::as_str) == Some("failed")).count() as u64)),
                ("ignored", OVal::UInt(ts.iter().filter(|t| t.get("status").and_then(OVal::as_str) == Some("ignored")).count() as u64)),
            ])
        })
        .collect();
    bins_summary.sort_by(|x, y| cmp_js_str(x.get("binary").and_then(OVal::as_str).unwrap_or(""), y.get("binary").and_then(OVal::as_str).unwrap_or("")));
    let failed_oval = OVal::Arr(
        failed_tests
            .iter()
            .map(|(b, t, rs)| {
                OVal::obj_from(vec![
                    ("binary", OVal::str(b)),
                    ("test", OVal::str(t)),
                    ("rules", OVal::Arr(rs.iter().map(|s| OVal::str(s.as_str())).collect())),
                ])
            })
            .collect(),
    );
    let existing_section = OVal::obj_from(vec![
        ("binaries", OVal::Arr(bins_summary)),
        (
            "totals",
            OVal::obj_from(vec![
                ("binaries", OVal::UInt(u64_or_zero(e_totals.get("binaries")))),
                ("tests", OVal::UInt(u64_or_zero(e_totals.get("tests")))),
                ("pass", OVal::UInt(u64_or_zero(e_totals.get("pass")))),
                ("fail", OVal::UInt(u64_or_zero(e_totals.get("fail")))),
                ("ignored", OVal::UInt(u64_or_zero(e_totals.get("ignored")))),
            ]),
        ),
        ("complete", OVal::Bool(complete)),
        ("expectedTargets", OVal::Arr(expected_targets.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("missingTargets", OVal::Arr(missing_targets.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("failed", failed_oval.clone()),
        ("failedCount", OVal::UInt(failed_tests.len() as u64)),
        ("mappedTests", OVal::UInt(ctx.mapping_tests.len() as u64)),
        ("missingMappedTests", OVal::Arr(missing_mapped)),
        ("unmappedResultTests", OVal::Arr(unmapped_results)),
        ("corpus", corpus_oval),
        ("oracleVectorsExecutableByExistingOracleTests", OVal::UInt(oracle_exec_existing)),
        ("oracleVectorsExecutedByExistingOracleTests", OVal::UInt(oracle_execd_existing)),
    ]);

    // Failures
    let mut raw_failures: Vec<(String, String, String, String, OVal, OVal)> = a_doc
        .get("failures")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|f| {
            (
                f.get("ruleId").and_then(OVal::as_str).unwrap_or("").to_string(),
                f.get("vectorId").and_then(OVal::as_str).unwrap_or("").to_string(),
                f.get("file").and_then(OVal::as_str).unwrap_or("").to_string(),
                f.get("message").and_then(OVal::as_str).unwrap_or("").to_string(),
                f.get("expected").cloned().unwrap_or(OVal::Null),
                f.get("actual").cloned().unwrap_or(OVal::Null),
            )
        })
        .collect();
    raw_failures.sort_by(|x, y| {
        cmp_js_str(&x.0, &y.0)
            .then_with(|| cmp_js_str(&x.1, &y.1))
            .then_with(|| cmp_js_str(&x.2, &y.2))
            .then_with(|| cmp_js_str(&x.3, &y.3))
    });
    let failures_oval: Vec<OVal> = raw_failures
        .iter()
        .map(|(rid, vid, file, msg, exp, act)| {
            let assessment = rule_by_id
                .get(rid.as_str())
                .and_then(|r| r.div_assessment.as_ref())
                .filter(|a| a.kind == "mismatch");
            OVal::obj_from(vec![
                ("ruleId", OVal::str(rid)),
                ("vectorId", OVal::str(vid)),
                ("file", OVal::str(file)),
                ("message", OVal::str(msg)),
                ("expected", exp.clone()),
                ("actual", act.clone()),
                (
                    "matchingDivergenceIds",
                    OVal::Arr(
                        assessment
                            .map(|a| a.matching_divergence_ids.iter().map(|s| OVal::str(s.as_str())).collect())
                            .unwrap_or_default(),
                    ),
                ),
                ("trackingIssue", OVal::opt_str(assessment.and_then(|a| a.issue.as_deref()))),
                ("divergenceVerdict", OVal::str(assessment.map_or("new-finding", |a| a.verdict.as_str()))),
                ("divergenceLabel", OVal::str(assessment.map_or("not in reference-divergences (new) -> handoff/issue candidate", |a| a.label.as_str()))),
                ("divergenceNote", OVal::str(assessment.map_or("", |a| a.note.as_str()))),
            ])
        })
        .collect();
    if raw_failures.len() as u64 != u64_or_zero(a_totals.get("fail")) {
        warnings.push(format!("adapter-results.json failures[] length ({}) does not match totals.fail ({})", raw_failures.len(), u64_or_zero(a_totals.get("fail"))));
    }
    for (rid, _, _, _, _, _) in &raw_failures {
        if !rule_by_id.contains_key(rid.as_str()) {
            warnings.push(format!("adapter failure references unknown rule {rid}"));
        }
    }

    // Unsupported
    let mut unsup_entries: Vec<(String, String, String, String)> = a_doc
        .get("unsupported")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|u| {
            (
                u.get("ruleId").and_then(OVal::as_str).unwrap_or("").to_string(),
                u.get("vectorId").and_then(OVal::as_str).unwrap_or("").to_string(),
                u.get("file").and_then(OVal::as_str).unwrap_or("").to_string(),
                u.get("message").and_then(OVal::as_str).unwrap_or("").to_string(),
            )
        })
        .collect();
    unsup_entries.sort_by(|x, y| {
        cmp_js_str(&x.0, &y.0)
            .then_with(|| cmp_js_str(&x.1, &y.1))
            .then_with(|| cmp_js_str(&x.2, &y.2))
            .then_with(|| cmp_js_str(&x.3, &y.3))
    });
    if unsup_entries.len() as u64 != u64_or_zero(a_totals.get("unsupported")) {
        warnings.push(format!("adapter-results.json unsupported[] length ({}) does not match totals.unsupported ({})", unsup_entries.len(), u64_or_zero(a_totals.get("unsupported"))));
    }
    let mut unsup_buckets_map: BTreeMap<String, (u64, Vec<String>)> = BTreeMap::new();
    for (rid, _, _, msg) in &unsup_entries {
        let b = unsup_buckets_map.entry(rid.clone()).or_insert_with(|| (0, Vec::new()));
        b.0 += 1;
        if !b.1.contains(msg) {
            b.1.push(msg.clone());
        }
    }
    let mut unsup_buckets: Vec<(String, u64, Vec<String>)> = unsup_buckets_map
        .into_iter()
        .map(|(rid, (cnt, msgs))| (rid, cnt, msgs))
        .collect();
    unsup_buckets.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| cmp_js_str(&x.0, &y.0)));
    let mut unsup_by_rule_oval = Vec::new();
    let mut unsup_with_div = 0u64;
    let mut all_unsup_rule_ids = Vec::new();
    let mut all_unsup_vecs = 0u64;
    let mut all_unsup_ex_exec = Vec::new();
    let mut all_unsup_not_exec = Vec::new();
    for (rid, vecs, msgs) in &unsup_buckets {
        let assessment = assess(rid, "unsupported", None);
        let rec = rule_by_id.get(rid.as_str()).copied();
        let all_u = rec.is_some_and(|r| r.ad_all_unsupported);
        let ex_exec = rec.is_some_and(|r| !r.ex_resolved.is_empty());
        if !assessment.matching_divergence_ids.is_empty() {
            unsup_with_div += 1;
        }
        if all_u {
            all_unsup_rule_ids.push(rid.clone());
            all_unsup_vecs += *vecs;
            if ex_exec {
                all_unsup_ex_exec.push(rid.clone());
            } else {
                all_unsup_not_exec.push(rid.clone());
            }
        }
        let a_oval = if all_u {
            let related = if assessment.matching_divergence_ids.is_empty() {
                "no matching reference divergence".to_string()
            } else {
                format!("related documented divergence(s): {}", assessment.matching_divergence_ids.join(", "))
            };
            let existing_note = if ex_exec {
                "rule remains executable via existing test coverage only"
            } else {
                "rule has no existing-test coverage, so it is not executable by the current harness"
            };
            OVal::obj_from(vec![
                ("verdict", OVal::str("unsupported")),
                ("label", OVal::str("all vectors unsupported - adapter cannot execute this rule (unsupported-shape limitation; not adapter-executable)")),
                ("crosswalkApplied", OVal::Bool(assessment.crosswalk_applied)),
                ("note", OVal::str(format!("all {vecs} vector(s) unsupported: adapter-shape limitation, not adapter-executable; {existing_note}; {related}"))),
            ])
        } else {
            OVal::obj_from(vec![
                ("verdict", OVal::str(&assessment.verdict)),
                ("label", OVal::str(&assessment.label)),
                ("crosswalkApplied", OVal::Bool(assessment.crosswalk_applied)),
                ("note", OVal::str(&assessment.note)),
            ])
        };
        unsup_by_rule_oval.push(OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("vectors", OVal::UInt(*vecs)),
            ("messages", OVal::Arr(msgs.iter().map(|s| OVal::str(s.as_str())).collect())),
            ("matchingDivergenceIds", OVal::Arr(assessment.matching_divergence_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
            (
                "divergences",
                OVal::Arr(
                    assessment
                        .divergences
                        .iter()
                        .map(|d| {
                            OVal::obj_from(vec![
                                ("id", OVal::str(&d.id)),
                                ("classification", OVal::str(&d.classification)),
                                ("severity", d.severity.clone()),
                                ("summary", OVal::str(&d.summary)),
                                ("issue", d.issue.clone()),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("allUnsupported", OVal::Bool(all_u)),
            ("existingTestExecutable", OVal::Bool(ex_exec)),
            ("assessment", a_oval),
        ]));
    }
    sort_js(&mut all_unsup_rule_ids);
    sort_js(&mut all_unsup_ex_exec);
    sort_js(&mut all_unsup_not_exec);
    let unsup_entries_len = unsup_entries.len() as u64;
    let unsup_section = OVal::obj_from(vec![
        ("vectors", OVal::UInt(unsup_entries_len)),
        ("rules", OVal::UInt(unsup_buckets.len() as u64)),
        ("withMatchingDivergence", OVal::UInt(unsup_with_div)),
        (
            "allUnsupported",
            OVal::obj_from(vec![
                ("count", OVal::UInt(all_unsup_rule_ids.len() as u64)),
                ("vectors", OVal::UInt(all_unsup_vecs)),
                ("ruleIds", OVal::Arr(all_unsup_rule_ids.into_iter().map(OVal::str).collect())),
                ("adapterExecutableRuleIds", OVal::Arr(Vec::new())),
                ("existingTestExecutableRuleIds", OVal::Arr(all_unsup_ex_exec.into_iter().map(OVal::str).collect())),
                ("notExecutableRuleIds", OVal::Arr(all_unsup_not_exec.into_iter().map(OVal::str).collect())),
            ]),
        ),
        ("byRule", OVal::Arr(unsup_by_rule_oval)),
        (
            "entries",
            OVal::Arr(
                unsup_entries
                    .into_iter()
                    .map(|(rid, vid, file, msg)| {
                        OVal::obj_from(vec![
                            ("ruleId", OVal::str(rid)),
                            ("vectorId", OVal::str(vid)),
                            ("file", OVal::str(file)),
                            ("message", OVal::str(msg)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);

    // Mismatch analysis
    let mismatch_rules: Vec<&RuleRec> = rules.iter().filter(|r| r.ad_fail > 0).collect();
    let build_mismatch = |r: &RuleRec| -> OVal {
        let fallback = assess(&r.rule_id, "mismatch", None);
        let assessment = r.div_assessment.as_ref().unwrap_or(&fallback);
        let mut vids: Vec<String> = raw_failures
            .iter()
            .filter(|(rid, _, _, _, _, _)| rid == &r.rule_id)
            .map(|(_, vid, _, _, _, _)| vid.clone())
            .collect();
        sort_js(&mut vids);
        let iss = r.issue.as_deref().or(assessment.issue.as_deref());
        OVal::obj_from(vec![
            ("ruleId", OVal::str(&r.rule_id)),
            ("domain", OVal::str(&r.domain)),
            ("title", OVal::str(&r.title)),
            ("conformanceClass", OVal::str(&r.conformance_class)),
            ("vectors", OVal::UInt(r.ad_fail)),
            ("vectorIds", OVal::Arr(vids.into_iter().map(OVal::str).collect())),
            ("matchingDivergenceIds", OVal::Arr(assessment.matching_divergence_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
            (
                "divergences",
                OVal::Arr(
                    assessment
                        .divergences
                        .iter()
                        .map(|d| {
                            OVal::obj_from(vec![
                                ("id", OVal::str(&d.id)),
                                ("classification", OVal::str(&d.classification)),
                                ("severity", d.severity.clone()),
                                ("summary", OVal::str(&d.summary)),
                                ("issue", d.issue.clone()),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "assessment",
                OVal::obj_from(vec![
                    ("verdict", OVal::str(&assessment.verdict)),
                    ("label", OVal::str(&assessment.label)),
                    ("crosswalkApplied", OVal::Bool(assessment.crosswalk_applied)),
                    ("note", OVal::str(&assessment.note)),
                ]),
            ),
            ("trackingIssue", OVal::opt_str(assessment.issue.as_deref())),
            (
                "rustImpl",
                OVal::obj_from(vec![
                    ("pureCore", OVal::Arr(r.pure_core.iter().map(|s| OVal::str(s.as_str())).collect())),
                    ("runtime", OVal::Arr(r.runtime.iter().map(|s| OVal::str(s.as_str())).collect())),
                ]),
            ),
            ("issue", OVal::opt_str(iss)),
            ("knownDivergences", OVal::UInt(r.known_divergences)),
            ("modelCorrection", r.model_correction.to_oval()),
        ])
    };
    let doc_mm: Vec<&RuleRec> = mismatch_rules
        .iter()
        .copied()
        .filter(|r| r.div_assessment.as_ref().is_some_and(|a| a.verdict == "documented"))
        .collect();
    let new_mm: Vec<&RuleRec> = mismatch_rules
        .iter()
        .copied()
        .filter(|r| !r.div_assessment.as_ref().is_some_and(|a| a.verdict == "documented"))
        .collect();
    let doc_vecs: u64 = doc_mm.iter().map(|r| r.ad_fail).sum();
    let new_vecs: u64 = new_mm.iter().map(|r| r.ad_fail).sum();
    let mismatch_analysis = OVal::obj_from(vec![
        (
            "counts",
            OVal::obj_from(vec![
                ("rules", OVal::UInt(mismatch_rules.len() as u64)),
                ("vectors", OVal::UInt(raw_failures.len() as u64)),
                ("documentedRules", OVal::UInt(doc_mm.len() as u64)),
                ("documentedVectors", OVal::UInt(doc_vecs)),
                ("newFindingRules", OVal::UInt(new_mm.len() as u64)),
                ("newFindingVectors", OVal::UInt(new_vecs)),
            ]),
        ),
        ("documented", OVal::Arr(doc_mm.iter().map(|r| build_mismatch(r)).collect())),
        ("newFindings", OVal::Arr(new_mm.iter().map(|r| build_mismatch(r)).collect())),
    ]);

    let mut cw_keys: Vec<String> = cw_rules.keys().cloned().collect();
    sort_js(&mut cw_keys);
    let mut cw_unapplied = Vec::new();
    let cw_entries: Vec<OVal> = cw_keys
        .iter()
        .map(|rid| {
            let c = &cw_rules[rid];
            let applied = crosswalk_applied.contains(rid.as_str());
            if !applied {
                cw_unapplied.push(rid.clone());
            }
            OVal::obj_from(vec![
                ("ruleId", OVal::str(rid)),
                ("verdict", OVal::str(&c.verdict)),
                ("divergenceIds", OVal::Arr(c.divergence_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("applied", OVal::Bool(applied)),
                ("note", OVal::str(&c.note)),
            ])
        })
        .collect();
    let divergence_crosswalk = OVal::obj_from(vec![
        ("source", OVal::str("divergence-crosswalk.json")),
        ("present", OVal::Bool(cw_raw.is_some())),
        ("entries", OVal::Arr(cw_entries)),
        ("unappliedRuleIds", OVal::Arr(cw_unapplied.into_iter().map(OVal::str).collect())),
    ]);

    let mc_section = OVal::obj_from(vec![
        ("source", OVal::str("model-corrections.json")),
        ("present", OVal::Bool(mc_present)),
        ("baselineNote", OVal::str(&mc_baseline_note)),
        ("doNotTreatAsFinalNote", OVal::str(&mc_dnt_note)),
        (
            "decisions",
            OVal::Arr(
                mc_decisions
                    .iter()
                    .map(|d| {
                        OVal::obj_from(vec![
                            ("id", OVal::str(&d.id)),
                            ("topic", OVal::str(&d.topic)),
                            ("status", OVal::str(&d.status)),
                            ("doNotTreatAsFinal", OVal::Bool(d.do_not_treat_as_final)),
                            ("rules", OVal::Arr(d.rules.iter().map(|s| OVal::str(s.as_str())).collect())),
                            ("ruleCount", OVal::UInt(d.rules.len() as u64)),
                            ("summary", OVal::str(&d.summary)),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "pendingModelCorrection",
            OVal::obj_from(vec![
                ("decisionIds", OVal::Arr(mc_pending_decs.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("ruleIds", OVal::Arr(mc_pending_rules.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("count", OVal::UInt(mc_pending_rules.len() as u64)),
                ("label", OVal::str("pending model correction — do not treat current model as final")),
            ]),
        ),
        (
            "followUp",
            OVal::obj_from(vec![
                ("decisionIds", OVal::Arr(mc_follow_decs.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("ruleIds", OVal::Arr(mc_follow_rules.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("count", OVal::UInt(mc_follow_rules.len() as u64)),
                ("label", OVal::str("follow-up / model wording check")),
            ]),
        ),
        (
            "open",
            OVal::obj_from(vec![
                ("decisionIds", OVal::Arr(mc_open_decs.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("ruleIds", OVal::Arr(mc_open_rules.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("count", OVal::UInt(mc_open_rules.len() as u64)),
                ("label", OVal::str("open limitation / question")),
            ]),
        ),
    ]);

    // By class and domain
    let mut classes: Vec<String> = CLASS_ORDER.iter().map(|s| s.to_string()).collect();
    for extra in unique_sorted(rules.iter().map(|r| r.conformance_class.clone()).filter(|c| !CLASS_ORDER.contains(&c.as_str()))) {
        classes.push(extra);
    }
    let mut class_entries = Vec::new();
    let mut class_rule_counts = Vec::new();
    for cls in &classes {
        let list: Vec<&RuleRec> = rules.iter().filter(|r| &r.conformance_class == cls).collect();
        let mut ent = summarize_rules(&list).to_entries();
        ent.push(("percentOfRules", pct_2dp(list.len() as u64, rules.len() as u64)));
        class_rule_counts.push((cls.clone(), OVal::UInt(list.len() as u64)));
        class_entries.push((cls.clone(), OVal::obj_from(ent)));
    }
    let mut domains: Vec<String> = DOMAIN_ORDER.iter().map(|s| s.to_string()).collect();
    for extra in unique_sorted(rules.iter().map(|r| r.domain.clone()).filter(|d| !DOMAIN_ORDER.contains(&d.as_str()))) {
        domains.push(extra);
    }
    let mut domain_entries = Vec::new();
    let mut domain_rule_counts = Vec::new();
    for d in &domains {
        let list: Vec<&RuleRec> = rules.iter().filter(|r| &r.domain == d).collect();
        let mut ent = summarize_rules(&list).to_entries();
        let by_cls: Vec<(String, OVal)> = classes
            .iter()
            .filter_map(|cls| {
                let c = list.iter().filter(|r| &r.conformance_class == cls).count() as u64;
                if c > 0 { Some((cls.clone(), OVal::UInt(c))) } else { None }
            })
            .collect();
        ent.push(("byClass", OVal::Obj(by_cls)));
        domain_rule_counts.push((d.clone(), OVal::UInt(list.len() as u64)));
        domain_entries.push((d.clone(), OVal::obj_from(ent)));
    }

    // Handoff + uncovered
    let mut handoff_p0 = Vec::new();
    let mut handoff_p1 = Vec::new();
    let mut handoff_p2 = Vec::new();
    let mut handoff_none_cnt = 0u64;
    for r in &rules {
        match r.handoff_priority.as_str() {
            "P0" => handoff_p0.push(r.handoff_oval()),
            "P1" => handoff_p1.push(r.handoff_oval()),
            "P2" => handoff_p2.push(r.handoff_oval()),
            _ => handoff_none_cnt += 1,
        }
    }
    let handoff_counts = OVal::obj_from(vec![
        ("P0", OVal::UInt(handoff_p0.len() as u64)),
        ("P1", OVal::UInt(handoff_p1.len() as u64)),
        ("P2", OVal::UInt(handoff_p2.len() as u64)),
        ("none", OVal::UInt(handoff_none_cnt)),
        ("total", OVal::UInt(rules.len() as u64)),
    ]);
    let handoff_section = OVal::obj_from(vec![
        ("counts", handoff_counts.clone()),
        (
            "mappingTotals",
            OVal::obj_from(vec![
                ("handoffP0", m_totals.get("handoffP0").cloned().unwrap_or(OVal::Null)),
                ("handoffP1", m_totals.get("handoffP1").cloned().unwrap_or(OVal::Null)),
                ("handoffP2", m_totals.get("handoffP2").cloned().unwrap_or(OVal::Null)),
                ("uncovered", m_totals.get("uncovered").cloned().unwrap_or(OVal::Null)),
            ]),
        ),
        ("P0", OVal::Arr(handoff_p0)),
        ("P1", OVal::Arr(handoff_p1)),
        ("P2", OVal::Arr(handoff_p2)),
    ]);

    let uncovered_rules: Vec<&RuleRec> = rules.iter().filter(|r| r.conformance_class == "uncovered").collect();
    let mut no_exec_ids: Vec<String> = rules
        .iter()
        .filter(|r| r.ex_referenced.is_empty() && !r.ad_expected)
        .map(|r| r.rule_id.clone())
        .collect();
    sort_js(&mut no_exec_ids);
    let uncovered_section = OVal::obj_from(vec![
        ("count", OVal::UInt(uncovered_rules.len() as u64)),
        ("mappingTotal", m_totals.get("uncovered").cloned().unwrap_or(OVal::Null)),
        ("rules", OVal::Arr(uncovered_rules.iter().map(|r| r.handoff_oval()).collect())),
        ("noExecutorCount", OVal::UInt(no_exec_ids.len() as u64)),
        ("noExecutorRules", OVal::Arr(no_exec_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
    ]);

    // Check mapping consistency warnings
    if let Some(map_cls) = m_totals.get("byClass") {
        for (cls, cnt_v) in &class_rule_counts {
            if let Some(exp) = map_cls.get(cls) {
                if u64_or_zero(Some(exp)) != u64_or_zero(Some(cnt_v)) {
                    warnings.push(format!("mapping.json totals.byClass.{cls} ({}) does not match recomputed value ({})", u64_or_zero(Some(exp)), u64_or_zero(Some(cnt_v))));
                }
            }
        }
    }
    if let Some(map_dom) = m_totals.get("byDomain") {
        for (d, cnt_v) in &domain_rule_counts {
            if let Some(exp) = map_dom.get(d).and_then(|v| v.get("rules")) {
                if u64_or_zero(Some(exp)) != u64_or_zero(Some(cnt_v)) {
                    warnings.push(format!("mapping.json totals.byDomain.{d}.rules ({}) does not match recomputed value ({})", u64_or_zero(Some(exp)), u64_or_zero(Some(cnt_v))));
                }
            }
        }
    }
    for (label, got) in [
        ("handoffP0", handoff_section.get("P0").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64),
        ("handoffP1", handoff_section.get("P1").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64),
        ("handoffP2", handoff_section.get("P2").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64),
    ] {
        if let Some(exp) = m_totals.get(label) {
            if u64_or_zero(Some(exp)) != got {
                warnings.push(format!("mapping.json totals.{label} ({}) does not match recomputed value ({got})", u64_or_zero(Some(exp))));
            }
        }
    }
    if let Some(exp_u) = m_totals.get("uncovered") {
        let eu = u64_or_zero(Some(exp_u));
        if eu != uncovered_rules.len() as u64 && eu != no_exec_ids.len() as u64 {
            warnings.push(format!(
                "mapping.json totals.uncovered ({eu}) does not match uncovered class rules ({}) or no-executor rules ({})",
                uncovered_rules.len(),
                no_exec_ids.len()
            ));
        }
    }

    // Blocking gate evaluation
    let mut existing_reasons = Vec::new();
    if !failed_tests.is_empty() {
        existing_reasons.push(format!(
            "existing C4 Rust test(s) failed: {}",
            failed_tests.iter().map(|(b, t, _)| format!("{b}::{t}")).collect::<Vec<_>>().join(", ")
        ));
    }
    if !complete {
        let miss = if missing_targets.is_empty() { "none recorded".to_string() } else { missing_targets.join(", ") };
        existing_reasons.push(format!("existing C4 Rust test run incomplete: missing binaries {miss}"));
    }
    if u64_or_zero(e_totals.get("tests")) == 0 {
        existing_reasons.push("existing-test-results.json records no tests".to_string());
    }
    let mut blocking_rule_results = Vec::new();
    let mut violations = Vec::new();
    if !existing_reasons.is_empty() {
        violations.push(OVal::obj_from(vec![
            ("scope", OVal::str("existing-tests")),
            ("reasons", OVal::Arr(existing_reasons.iter().map(|s| OVal::str(s.as_str())).collect())),
        ]));
    }
    for rule_id in &blocking_ids {
        let Some(rec) = rule_by_id.get(rule_id.as_str()) else {
            let rs = vec!["rule id not found in mapping.json".to_string()];
            blocking_rule_results.push(OVal::obj_from(vec![
                ("ruleId", OVal::str(rule_id)),
                ("status", OVal::str("fail")),
                ("reasons", OVal::Arr(rs.iter().map(|s| OVal::str(s.as_str())).collect())),
            ]));
            violations.push(OVal::obj_from(vec![
                ("scope", OVal::str("rule")),
                ("ruleId", OVal::str(rule_id)),
                ("reasons", OVal::Arr(rs.iter().map(|s| OVal::str(s.as_str())).collect())),
            ]));
            continue;
        };
        let mut reasons = Vec::new();
        if rec.model_correction.do_not_treat_as_final {
            reasons.push(format!(
                "rule is marked pending model correction ({}) - exclude from blocking-rules.json while the decision is pending",
                rec.model_correction.decision_ids.join(", ")
            ));
        }
        let adapter_should_pass = rec.ad_expected || rec.ad_has_adapter || rec.ad_executed > 0;
        let mut adapter_present = false;
        if adapter_should_pass {
            if rec.ad_executed == 0 {
                reasons.push(if rec.ad_expected {
                    "missing executor result: adapter expected but executed 0 vectors".to_string()
                } else {
                    "adapter has no executed vectors".to_string()
                });
            } else {
                adapter_present = true;
                if rec.ad_fail > 0 {
                    reasons.push(format!("adapter vector failure(s): {}", rec.ad_fail));
                }
                if rec.ad_unsupported > 0 {
                    reasons.push(format!("adapter unsupported vector(s): {}", rec.ad_unsupported));
                }
                if rec.ad_pass == 0 {
                    reasons.push("adapter recorded no passing vector".to_string());
                }
            }
        }
        let mut existing_present = false;
        if !rec.ex_referenced.is_empty() || !rec.ex_resolved.is_empty() {
            if rec.ex_resolved.is_empty() {
                let extra = if rec.ex_missing.is_empty() {
                    String::new()
                } else {
                    format!(" (missing: {})", rec.ex_missing.join(", "))
                };
                reasons.push(format!(
                    "missing executor result: existing test executor has no result in existing-test-results.json{extra}"
                ));
            } else {
                existing_present = true;
                let failed: Vec<&ResultTestEntry> = rec.ex_resolved.iter().filter(|t| t.status == "failed").collect();
                if !failed.is_empty() || rec.ex_fail > 0 {
                    let lbl = if !failed.is_empty() {
                        failed.iter().map(|t| format!("{}::{}", t.binary, t.name)).collect::<Vec<_>>().join(", ")
                    } else {
                        rec.ex_fail.to_string()
                    };
                    reasons.push(format!("existing test failure(s): {lbl}"));
                }
                if rec.ex_pass == 0 {
                    let extra = if rec.ex_ignored > 0 {
                        format!(" (ignored: {})", rec.ex_ignored)
                    } else {
                        String::new()
                    };
                    reasons.push(format!("existing linked test(s) did not pass{extra}"));
                }
                if !rec.ex_missing.is_empty() {
                    reasons.push(format!(
                        "linked existing test(s) missing from results: {}",
                        rec.ex_missing.join(", ")
                    ));
                }
            }
        }
        if reasons.is_empty() && !adapter_present && !existing_present {
            reasons.push("missing executor result: no adapter execution and no existing test result".to_string());
        }
        let st = if reasons.is_empty() { "pass" } else { "fail" };
        let wiring = rw_by_rule.get(rule_id).map(String::as_str).unwrap_or("unclassified");
        blocking_rule_results.push(OVal::obj_from(vec![
            ("ruleId", OVal::str(rule_id)),
            ("status", OVal::str(st)),
            ("wiring", OVal::str(wiring)),
            ("reasons", OVal::Arr(reasons.iter().map(|s| OVal::str(s.as_str())).collect())),
        ]));
        if st != "pass" {
            violations.push(OVal::obj_from(vec![
                ("scope", OVal::str("rule")),
                ("ruleId", OVal::str(rule_id)),
                ("reasons", OVal::Arr(reasons.iter().map(|s| OVal::str(s.as_str())).collect())),
            ]));
        }
    }
    let mut ran_sorted = ran_targets;
    sort_js(&mut ran_sorted);
    let rw_counts_oval = OVal::obj_from(vec![
        ("total", OVal::UInt(rw_counts[0])),
        ("runtimeWired", OVal::UInt(rw_counts[1])),
        ("coreOnly", OVal::UInt(rw_counts[2])),
        ("dataOnly", OVal::UInt(rw_counts[3])),
    ]);
    let blocking_status = if violations.is_empty() { "pass" } else { "fail" };
    let blocking_section = OVal::obj_from(vec![
        ("configured", OVal::Bool(!blocking_ids.is_empty())),
        ("ruleIds", OVal::Arr(blocking_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("rules", OVal::Arr(blocking_rule_results)),
        ("runtimeWiring", rw_counts_oval.clone()),
        ("existingTestsPass", OVal::Bool(existing_reasons.is_empty())),
        (
            "existingTests",
            OVal::obj_from(vec![
                ("complete", OVal::Bool(complete)),
                ("expectedBinaries", OVal::Arr(expected_targets.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("ranBinaries", OVal::Arr(ran_sorted.into_iter().map(OVal::str).collect())),
                ("failed", failed_oval),
            ]),
        ),
        ("violations", OVal::Arr(violations.clone())),
        ("status", OVal::str(blocking_status)),
    ]);

    let known_blocking = blocking_ids.iter().filter(|id| rule_by_id.contains_key(id.as_str())).count();
    let groups = OVal::obj_from(vec![
        (
            "advisory",
            OVal::obj_from(vec![
                ("description", OVal::str("All mapped rules that are not listed in blocking-rules.json, together with adapter vector mismatches, unsupported vectors, uncovered/handoff items and runtime-path rules, are advisory: reported in conformance-report.{json,md} and uploaded as a CI artifact, but never fail the workflow.")),
                ("ruleCount", OVal::UInt((rules.len() - known_blocking) as u64)),
            ]),
        ),
        (
            "blocking",
            OVal::obj_from(vec![
                ("description", OVal::str("Blocking gate: the six existing C4 Rust conformance test binaries (always blocking and also exercised by pr-checks.yml) plus every rule id listed in blocking-rules.json. A blocking run fails when any existing test fails or the run is incomplete, or when any listed rule has a failing/unsupported vector or no passing executor result.")),
                ("ruleCount", OVal::UInt(blocking_ids.len() as u64)),
                ("rules", OVal::Arr(blocking_ids.iter().map(|s| OVal::str(s.as_str())).collect())),
                ("existingTestBinaries", OVal::Arr(expected_targets.iter().map(|s| OVal::str(s.as_str())).collect())),
            ]),
        ),
    ]);

    let mut status_counts = [0u64; 4];
    for r in &rules {
        match r.status.as_str() {
            "pass" => status_counts[0] += 1,
            "fail" => status_counts[1] += 1,
            "unsupported" => status_counts[2] += 1,
            "not-executed" => status_counts[3] += 1,
            _ => {}
        }
    }
    let summary = OVal::obj_from(vec![
        (
            "rules",
            OVal::obj_from(vec![
                ("total", OVal::UInt(rules.len() as u64)),
                ("executed", OVal::UInt(rules.iter().filter(|r| r.executed).count() as u64)),
                ("notExecuted", OVal::UInt(rules.iter().filter(|r| !r.executed).count() as u64)),
                (
                    "byStatus",
                    OVal::obj_from(vec![
                        ("pass", OVal::UInt(status_counts[0])),
                        ("fail", OVal::UInt(status_counts[1])),
                        ("unsupported", OVal::UInt(status_counts[2])),
                        ("not-executed", OVal::UInt(status_counts[3])),
                    ]),
                ),
                ("byConformanceClass", OVal::Obj(class_rule_counts)),
                ("byDomain", OVal::Obj(domain_rule_counts)),
            ]),
        ),
        ("oracleVectors", oracle_section.clone()),
        (
            "existingTests",
            OVal::obj_from(vec![
                ("binaries", OVal::UInt(u64_or_zero(e_totals.get("binaries")))),
                ("tests", OVal::UInt(u64_or_zero(e_totals.get("tests")))),
                ("pass", OVal::UInt(u64_or_zero(e_totals.get("pass")))),
                ("fail", OVal::UInt(u64_or_zero(e_totals.get("fail")))),
                ("ignored", OVal::UInt(u64_or_zero(e_totals.get("ignored")))),
                ("complete", OVal::Bool(complete)),
            ]),
        ),
        ("adapters", adapter_section.clone()),
        (
            "failures",
            OVal::obj_from(vec![
                ("adapter", OVal::UInt(raw_failures.len() as u64)),
                ("existingTests", OVal::UInt(failed_tests.len() as u64)),
            ]),
        ),
        (
            "mismatches",
            OVal::obj_from(vec![
                ("vectors", OVal::UInt(raw_failures.len() as u64)),
                ("rules", OVal::UInt(mismatch_rules.len() as u64)),
                ("documentedRules", OVal::UInt(doc_mm.len() as u64)),
                ("documentedVectors", OVal::UInt(doc_vecs)),
                ("newFindingRules", OVal::UInt(new_mm.len() as u64)),
                ("newFindingVectors", OVal::UInt(new_vecs)),
                ("existingTestFailures", OVal::UInt(failed_tests.len() as u64)),
            ]),
        ),
        (
            "modelCorrections",
            OVal::obj_from(vec![
                ("present", OVal::Bool(mc_present)),
                ("decisions", OVal::UInt(mc_decisions.len() as u64)),
                ("pendingModelCorrectionRules", OVal::UInt(mc_pending_rules.len() as u64)),
                ("followUpRules", OVal::UInt(mc_follow_rules.len() as u64)),
                ("openRules", OVal::UInt(mc_open_rules.len() as u64)),
            ]),
        ),
        (
            "unsupported",
            OVal::obj_from(vec![
                ("vectors", OVal::UInt(unsup_entries_len)),
                ("rules", OVal::UInt(unsup_buckets.len() as u64)),
                ("allUnsupportedRules", OVal::UInt(unsup_section.get("allUnsupported").and_then(|v| v.get("count")).map_or(0, |v| u64_or_zero(Some(v))))),
                ("allUnsupportedVectors", OVal::UInt(all_unsup_vecs)),
            ]),
        ),
        (
            "uncovered",
            OVal::obj_from(vec![
                ("rules", OVal::UInt(uncovered_rules.len() as u64)),
                ("noExecutorRules", OVal::UInt(no_exec_ids.len() as u64)),
                ("mappingTotal", m_totals.get("uncovered").cloned().unwrap_or(OVal::Null)),
            ]),
        ),
        ("handoff", handoff_counts),
        (
            "blocking",
            OVal::obj_from(vec![
                ("configured", OVal::Bool(!blocking_ids.is_empty())),
                ("rules", OVal::UInt(blocking_ids.len() as u64)),
                ("status", OVal::str(blocking_status)),
                ("existingTestsPass", OVal::Bool(existing_reasons.is_empty())),
                ("violations", OVal::UInt(violations.len() as u64)),
                ("runtimeWiring", rw_counts_oval),
            ]),
        ),
    ]);

    let provenance = OVal::obj_from(vec![
        ("deterministic", OVal::Bool(true)),
        ("timestamps", OVal::Bool(false)),
        (
            "inputs",
            OVal::obj_from(vec![
                ("mapping.json", prov_entry(Some(&m_raw))),
                ("adapter-results.json", prov_entry(Some(&a_raw))),
                ("existing-test-results.json", prov_entry(Some(&e_raw))),
                ("blocking-rules.json", prov_entry(b_raw.as_deref())),
                ("runtime-wiring.json", prov_entry(rw_raw.as_deref())),
                ("handoff-notes.md", prov_entry(notes_raw.as_deref())),
                ("verification/c4/reference-divergences.json", prov_entry(ref_raw.as_deref())),
                ("divergence-crosswalk.json", prov_entry(cw_raw.as_deref())),
                ("model-corrections.json", prov_entry(mc_raw.as_deref())),
            ]),
        ),
    ]);

    let warnings_sorted = unique_sorted(warnings);
    let report = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("generator", OVal::str(GENERATOR_LABEL)),
        ("policy", OVal::str("Read-only conformance bridge: Rust adapters call existing pure functions and compare against committed oracle vectors; the report never edits reference truth. Reference-model truth and known divergences are owned by the C4 reference workflow (Goal 5); confirmed mismatches are handed off for adjudication, never auto-reconciled. Advisory results never fail CI; only the blocking group (existing C4 Rust tests plus rules in blocking-rules.json) is enforced.")),
        ("provenance", provenance),
        ("summary", summary),
        ("groups", groups),
        ("byConformanceClass", OVal::Obj(class_entries)),
        ("byDomain", OVal::Obj(domain_entries)),
        ("oracleVectors", oracle_section),
        ("existingTests", existing_section),
        ("adapters", adapter_section),
        ("failures", OVal::Arr(failures_oval)),
        ("mismatchAnalysis", mismatch_analysis),
        ("divergenceCrosswalk", divergence_crosswalk),
        ("modelCorrections", mc_section),
        ("unsupported", unsup_section),
        ("uncovered", uncovered_section),
        ("handoff", handoff_section),
        ("blocking", blocking_section),
        ("warnings", OVal::Arr(warnings_sorted.iter().map(|s| OVal::str(s.as_str())).collect())),
        ("rules", OVal::Arr(rules.iter().map(|r| r.json.clone()).collect())),
    ]);

    let md = render_md(&report, &rules);
    let handoff = render_handoff(&report, &rules, &notes_text);
    Ok((report, md, handoff))
}

fn render_mc_section(l: &mut Vec<String>, mc: &OVal) {
    l.push("## Model correction status (lead decisions)".to_string());
    l.push(String::new());
    if mc.get("present").and_then(OVal::as_bool) != Some(true) {
        l.push("`model-corrections.json` is absent; pending-model-correction flags and lead decisions are unavailable.".to_string());
        l.push(String::new());
        return;
    }
    let dnt = mc.get("doNotTreatAsFinalNote").and_then(OVal::as_str).unwrap_or("");
    if !dnt.is_empty() {
        l.push(format!("> {dnt}"));
        l.push(String::new());
    }
    let pending = mc.get_or_null("pendingModelCorrection");
    let p_cnt = u64_or_zero(pending.get("count"));
    if p_cnt > 0 {
        let dids = to_string_list(pending.get("decisionIds")).join(", ");
        let rids = to_string_list(pending.get("ruleIds")).iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ");
        l.push(format!("- **Pending model correction — do not treat current model as final**: **{}** rule(s) ({dids}): {rids}.", fmt_num(p_cnt)));
    } else {
        l.push("- **Pending model correction**: none — all recorded model decisions are final in this baseline.".to_string());
    }
    let follow = mc.get_or_null("followUp");
    let f_cnt = u64_or_zero(follow.get("count"));
    if f_cnt > 0 {
        let dids = to_string_list(follow.get("decisionIds")).join(", ");
        let rids = to_string_list(follow.get("ruleIds")).iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ");
        l.push(format!("- Follow-up / model wording check ({dids}): {rids}."));
    }
    let open = mc.get_or_null("open");
    let o_cnt = u64_or_zero(open.get("count"));
    if o_cnt > 0 {
        let dids = to_string_list(open.get("decisionIds")).join(", ");
        let rids = to_string_list(open.get("ruleIds")).iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ");
        l.push(format!("- Open limitation / question ({dids}): {rids}."));
    }
    l.push(String::new());
    let rows: Vec<Vec<String>> = mc
        .get("decisions")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|d| {
            let rlist = to_string_list(d.get("rules")).join(", ");
            vec![
                d.get("id").and_then(OVal::as_str).unwrap_or("").to_string(),
                d.get("topic").and_then(OVal::as_str).unwrap_or("").to_string(),
                d.get("status").and_then(OVal::as_str).unwrap_or("").to_string(),
                if rlist.is_empty() { "-".to_string() } else { rlist },
                truncate_chars(d.get("summary").and_then(OVal::as_str).unwrap_or(""), 320),
            ]
        })
        .collect();
    l.extend(md_table(&["Decision", "Topic", "Status", "Rules", "Note"], &rows));
    l.push(String::new());
    let bnote = mc.get("baselineNote").and_then(OVal::as_str).unwrap_or("");
    if !bnote.is_empty() {
        l.push(bnote.to_string());
        l.push(String::new());
    }
}

fn model_short_from_oval(v: Option<&OVal>) -> String {
    let Some(mc) = v.and_then(|x| x.get("modelCorrection")) else {
        return "-".to_string();
    };
    let Some(level) = mc.get("level").and_then(OVal::as_str) else {
        return "-".to_string();
    };
    let ids = to_string_list(mc.get("decisionIds")).join(", ");
    if level == "pending" {
        format!("pending model correction — do not treat current model as final ({ids})")
    } else {
        format!("{} ({ids})", mc.get("label").and_then(OVal::as_str).unwrap_or(""))
    }
}

fn rust_loc_from_oval(v: &OVal) -> String {
    let mut parts = Vec::new();
    let pure = to_string_list(v.get("rustImpl").and_then(|x| x.get("pureCore")));
    let rt = to_string_list(v.get("rustImpl").and_then(|x| x.get("runtime")));
    if !pure.is_empty() {
        parts.push(format!("pureCore: {}", pure.join(", ")));
    }
    if !rt.is_empty() {
        parts.push(format!("runtime: {}", rt.join(", ")));
    }
    if parts.is_empty() {
        "not mapped in mapping.json".to_string()
    } else {
        parts.join("; ")
    }
}

fn mismatch_goal5_status(entry: &OVal) -> String {
    let iss = entry.get("issue").and_then(OVal::as_str).filter(|s| !s.is_empty());
    let ids = to_string_list(entry.get("matchingDivergenceIds"));
    let tracking = entry.get("trackingIssue").and_then(OVal::as_str).filter(|s| !s.is_empty());
    let mut parts = Vec::new();
    if entry.get("assessment").and_then(|a| a.get("verdict")).and_then(OVal::as_str) == Some("documented") {
        let joined = if ids.is_empty() { "none".to_string() } else { ids.join(", ") };
        parts.push(format!("documented divergence (confirm; not new): {joined}"));
        parts.push(iss.map_or_else(|| "no issue linked on the mapping rule".to_string(), |i| format!("existing issue {i}")));
    } else {
        parts.push(if ids.is_empty() {
            "not in reference-divergences.json".to_string()
        } else {
            format!("existing divergence(s) {} do not explain these mismatches", ids.join(", "))
        });
        parts.push(if let Some(tr) = tracking {
            format!("tracking issue {tr}")
        } else if let Some(i) = iss {
            format!("mapping issue {i} may be unrelated; file/track a new conformance issue")
        } else {
            "new handoff/issue candidate; file/track an issue".to_string()
        });
    }
    parts.join("; ")
}

fn render_md(report: &OVal, rules: &[RuleRec]) -> String {
    let mut l = Vec::new();
    let s = report.get_or_null("summary");
    let o = report.get_or_null("oracleVectors");
    let ex = report.get_or_null("existingTests");
    let ad = report.get_or_null("adapters");
    let bl = report.get_or_null("blocking");
    let mc = report.get_or_null("modelCorrections");
    let rule_by_id: BTreeMap<&str, &RuleRec> = rules.iter().map(|r| (r.rule_id.as_str(), r)).collect();

    l.push("# C4 Conformance Report".to_string());
    l.push(String::new());
    l.push(format!("> Generated deterministically by `{GENERATOR_LABEL} --write` from `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json` and optional `handoff-notes.md`. Do not hand-edit; `--check` fails when this file, `conformance-report.json` or `handoff.md` is out of sync. No timestamps or machine paths; provenance is input content hashes only. Explicit baseline labels (e.g. develop baseline commit) appear only as prose in notes/model-corrections, never as provenance."));
    l.push(String::new());
    l.push("## Provenance".to_string());
    l.push(String::new());
    let prov_rows: Vec<Vec<String>> = report
        .get("provenance")
        .and_then(|p| p.get("inputs"))
        .and_then(OVal::as_obj)
        .unwrap_or(&[])
        .iter()
        .map(|(name, info)| {
            if info.is_null() {
                vec![name.clone(), "absent (optional)".to_string(), "-".to_string()]
            } else {
                vec![
                    name.clone(),
                    format!("`{}`", info.get("sha256").and_then(OVal::as_str).unwrap_or("")),
                    fmt_num(u64_or_zero(info.get("bytes"))),
                ]
            }
        })
        .collect();
    l.extend(md_table(&["Input", "SHA-256", "Bytes"], &prov_rows));
    l.push(String::new());

    l.push("## Overall summary".to_string());
    l.push(String::new());
    let s_rules = s.get_or_null("rules");
    let s_by_st = s_rules.get_or_null("byStatus");
    let o_cov = o.get_or_null("coverage");
    let o_uni = o.get_or_null("union");
    let o_ov = o.get_or_null("overlap");
    let ex_tot = ex.get_or_null("totals");
    let s_fail = s.get_or_null("failures");
    let s_mm = s.get_or_null("mismatches");
    let s_unsup = s.get_or_null("unsupported");
    let s_uncov = s.get_or_null("uncovered");
    let s_ho = s.get_or_null("handoff");
    let mc_pending = mc.get_or_null("pendingModelCorrection");
    let mc_p_ids = to_string_list(mc_pending.get("decisionIds")).join(", ");
    let mc_p_rids = to_string_list(mc_pending.get("ruleIds")).iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ");
    let bl_rw = bl.get("runtimeWiring");
    let summary_rows = vec![
        vec!["Rules mapped (`rule-registry.json`)".into(), fmt_num(u64_or_zero(s_rules.get("total")))],
        vec!["Rules with any mapped result (existing test and/or adapter-handled, incl. unsupported-only)".into(), fmt_num(u64_or_zero(s_rules.get("executed")))],
        vec!["Rules with no mapped executor result (not executed)".into(), fmt_num(u64_or_zero(s_rules.get("notExecuted")))],
        vec!["Rule execution status".into(), format!("pass {} / fail {} / unsupported {} / not-executed {}", fmt_num(u64_or_zero(s_by_st.get("pass"))), fmt_num(u64_or_zero(s_by_st.get("fail"))), fmt_num(u64_or_zero(s_by_st.get("unsupported"))), fmt_num(u64_or_zero(s_by_st.get("not-executed"))))],
        vec!["Oracle vectors: adapter-handled (incl. unsupported)".into(), format!("{} / {} ({})", fmt_num(u64_or_zero(o.get("adapterHandled"))), fmt_num(u64_or_zero(o.get("total"))), format_pct(o_cov.get_or_null("adapterHandledPct")))],
        vec!["Oracle vectors: adapter supported (pass+fail)".into(), format!("{} / {} ({})", fmt_num(u64_or_zero(o.get("adapterSupported"))), fmt_num(u64_or_zero(o.get("total"))), format_pct(o_cov.get_or_null("adapterVerdictPct")))],
        vec!["Oracle vectors: existing oracle tests executed".into(), format!("{} / {} ({}); file-level vectors in linked oracle files: {}", fmt_num(u64_or_zero(o.get("executedByExistingOracleTests"))), fmt_num(u64_or_zero(o.get("total"))), format_pct(o_cov.get_or_null("existingOracleTestsPct")), fmt_num(u64_or_zero(o.get("fileLevelByExistingOracleTests"))))],
        vec!["Oracle vectors: combined union lower..upper bound".into(), format!("{}..{} / {} ({}..{}){}; overlap {} rule(s) / {}..{} vector(s)", fmt_num(u64_or_zero(o_uni.get("lowerBound"))), fmt_num(u64_or_zero(o_uni.get("upperBound"))), fmt_num(u64_or_zero(o.get("total"))), format_pct(o_cov.get_or_null("combinedLowerBoundPct")), format_pct(o_cov.get_or_null("combinedUpperBoundPct")), if o_uni.get("exact").and_then(OVal::as_bool) == Some(true) { " - exact at rule level" } else { "" }, fmt_num(u64_or_zero(o_ov.get("rules"))), fmt_num(u64_or_zero(o_ov.get("vectorsLowerBound"))), fmt_num(u64_or_zero(o_ov.get("vectorsUpperBound"))))],
        vec!["Oracle files / vectors".into(), format!("{} files / {} vectors", fmt_num(u64_or_zero(o.get("files"))), fmt_num(u64_or_zero(o.get("total"))))],
        vec!["Existing C4 Rust tests".into(), format!("{} binaries, {} tests: {} pass, {} fail, {} ignored", fmt_num(u64_or_zero(ex_tot.get("binaries"))), fmt_num(u64_or_zero(ex_tot.get("tests"))), fmt_num(u64_or_zero(ex_tot.get("pass"))), fmt_num(u64_or_zero(ex_tot.get("fail"))), fmt_num(u64_or_zero(ex_tot.get("ignored"))))],
        vec!["Adapter execution (handled vs supported)".into(), format!("{} rules with adapter; {} rules with supported verdict; {} all-unsupported; {} vectors, {} adapter-handled (incl. unsupported), {} adapter supported (pass+fail); {} pass; {} fail; {} unsupported", fmt_num(u64_or_zero(ad.get("rulesWithAdapter"))), fmt_num(u64_or_zero(ad.get("rulesSupported"))), fmt_num(u64_or_zero(ad.get("rulesAllUnsupported"))), fmt_num(u64_or_zero(ad.get("vectors"))), fmt_num(u64_or_zero(ad.get("executed"))), fmt_num(u64_or_zero(ad.get("supported"))), fmt_num(u64_or_zero(ad.get("pass"))), fmt_num(u64_or_zero(ad.get("fail"))), fmt_num(u64_or_zero(ad.get("unsupported"))))],
        vec!["Failures".into(), format!("{} adapter vector failure(s); {} existing test failure(s)", fmt_num(u64_or_zero(s_fail.get("adapter"))), fmt_num(u64_or_zero(s_fail.get("existingTests"))))],
        vec!["Mismatch candidates vs documented divergences".into(), format!("{} vector(s) across {} rule(s): {} documented-divergence rule(s), {} new finding rule(s)", fmt_num(u64_or_zero(s_mm.get("vectors"))), fmt_num(u64_or_zero(s_mm.get("rules"))), fmt_num(u64_or_zero(s_mm.get("documentedRules"))), fmt_num(u64_or_zero(s_mm.get("newFindingRules"))))],
        vec!["New conformance findings".into(), format!("{} vector(s) across {} rule(s) -> new handoff/issue candidate", fmt_num(u64_or_zero(s_mm.get("newFindingVectors"))), fmt_num(u64_or_zero(s_mm.get("newFindingRules"))))],
        vec!["Unsupported vectors".into(), format!("{} vector(s) across {} rule(s); {} all-unsupported adapter rule(s) (not executable)", fmt_num(u64_or_zero(s_unsup.get("vectors"))), fmt_num(u64_or_zero(s_unsup.get("rules"))), fmt_num(u64_or_zero(s_unsup.get("allUnsupportedRules"))))],
        vec!["Uncovered rules".into(), format!("{} (class `uncovered`); {} rule(s) with no mapped executor", fmt_num(u64_or_zero(s_uncov.get("rules"))), fmt_num(u64_or_zero(s_uncov.get("noExecutorRules"))))],
        vec!["Handoff priorities".into(), format!("P0 {}, P1 {}, P2 {}, none {}", fmt_num(u64_or_zero(s_ho.get("P0"))), fmt_num(u64_or_zero(s_ho.get("P1"))), fmt_num(u64_or_zero(s_ho.get("P2"))), fmt_num(u64_or_zero(s_ho.get("none"))))],
        vec!["Model correction status".into(), format!("{}pending model correction: {} rule(s) ({}); follow-up: {}; open: {}", if mc.get("present").and_then(OVal::as_bool) == Some(true) { format!("{} decision(s); ", fmt_num(mc.get("decisions").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64)) } else { "model-corrections.json absent; ".to_string() }, fmt_num(u64_or_zero(mc_pending.get("count"))), if mc_p_ids.is_empty() { "-" } else { &mc_p_ids }, fmt_num(u64_or_zero(mc.get("followUp").and_then(|v| v.get("count")))), fmt_num(u64_or_zero(mc.get("open").and_then(|v| v.get("count")))))],
        vec!["Pending model correction rules".into(), if mc_p_rids.is_empty() { "none".to_string() } else { mc_p_rids }],
        vec!["Blocking gate".into(), format!("{} - {} blocking rule(s) configured; existing tests {}", if bl.get("status").and_then(OVal::as_str) == Some("pass") { "PASS" } else { "FAIL" }, fmt_num(bl.get("rules").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64), if bl.get("existingTestsPass").and_then(OVal::as_bool) == Some(true) { "pass" } else { "FAIL" })],
        vec!["Runtime wiring breakdown".into(), match bl_rw { Some(rw) => format!("runtime-wired {} / core-only {} / data-only {} (total {})", fmt_num(u64_or_zero(rw.get("runtimeWired"))), fmt_num(u64_or_zero(rw.get("coreOnly"))), fmt_num(u64_or_zero(rw.get("dataOnly"))), fmt_num(u64_or_zero(rw.get("total")))), None => "unavailable".to_string() }],
    ];
    l.extend(md_table(&["Metric", "Value"], &summary_rows));
    l.push(String::new());

    let grp = report.get_or_null("groups");
    let g_adv = grp.get_or_null("advisory");
    let g_blk = grp.get_or_null("blocking");
    l.push("## Advisory vs blocking groups".to_string());
    l.push(String::new());
    l.push(format!("**Advisory group (never fails CI).** {} Rules: {} of {}.", g_adv.get("description").and_then(OVal::as_str).unwrap_or(""), fmt_num(u64_or_zero(g_adv.get("ruleCount"))), fmt_num(u64_or_zero(s_rules.get("total")))));
    l.push(String::new());
    l.push(format!("**Blocking group (fails CI).** {} Rules: {}; existing test binaries: {}.", g_blk.get("description").and_then(OVal::as_str).unwrap_or(""), fmt_num(u64_or_zero(g_blk.get("ruleCount"))), fmt_num(g_blk.get("existingTestBinaries").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64)));
    l.push(String::new());
    l.push("Every rule starts advisory. A rule or cohesive group is promoted to `blocking-rules.json` only after its adapter and/or linked existing tests pass consistently; see `verification/c4/conformance/README.md` for the promotion policy.".to_string());
    l.push(String::new());
    let bl_rules = bl.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    if bl_rules.is_empty() {
        l.push("No rule ids are configured in `blocking-rules.json` yet. Existing C4 Rust test binaries remain the only blocking gate; all mapped rules are currently advisory.".to_string());
    } else {
        l.push("### Blocking rule gate".to_string());
        l.push(String::new());
        let rows: Vec<Vec<String>> = bl_rules
            .iter()
            .map(|r| {
                let rs = to_string_list(r.get("reasons")).join("; ");
                vec![
                    format!("`{}`", r.get("ruleId").and_then(OVal::as_str).unwrap_or("")),
                    r.get("status").and_then(OVal::as_str).unwrap_or("").to_string(),
                    r.get("wiring").and_then(OVal::as_str).unwrap_or("unclassified").to_string(),
                    if rs.is_empty() { "-".to_string() } else { rs },
                ]
            })
            .collect();
        l.extend(md_table(&["Rule", "Status", "Wiring", "Reasons"], &rows));
    }
    l.push(String::new());
    render_mc_section(&mut l, mc);

    l.push("## Rules by conformance class".to_string());
    l.push(String::new());
    let class_rows: Vec<Vec<String>> = report
        .get("byConformanceClass")
        .and_then(OVal::as_obj)
        .unwrap_or(&[])
        .iter()
        .map(|(cls, c)| {
            let co = c.get_or_null("oracleVectors");
            vec![
                cls.clone(),
                fmt_num(u64_or_zero(c.get("rules"))),
                format_pct(c.get_or_null("percentOfRules")),
                fmt_num(u64_or_zero(c.get("executed"))),
                fmt_num(u64_or_zero(c.get("passing"))),
                fmt_num(u64_or_zero(c.get("failing"))),
                fmt_num(u64_or_zero(c.get("unsupported"))),
                fmt_num(u64_or_zero(c.get("notExecuted"))),
                fmt_num(u64_or_zero(co.get("total"))),
                fmt_num(u64_or_zero(co.get("adapterHandled"))),
                fmt_num(u64_or_zero(co.get("adapterSupported"))),
                fmt_num(u64_or_zero(co.get("executedByExistingOracleTests"))),
                fmt_num(u64_or_zero(co.get("unionLowerBound"))),
            ]
        })
        .collect();
    l.extend(md_table(&["Class", "Rules", "% rules", "Executed", "Passing", "Failing", "Unsupported", "Not executed", "Oracle vectors", "Adapter handled (incl. unsupported)", "Adapter supported (pass+fail)", "Existing oracle executed", "Union lower bound"], &class_rows));
    l.push(String::new());

    l.push("## Rules and oracle vectors by domain".to_string());
    l.push(String::new());
    let dom_objs = report.get("byDomain").and_then(OVal::as_obj).unwrap_or(&[]);
    let dom_rows: Vec<Vec<String>> = dom_objs
        .iter()
        .map(|(d, c)| {
            let co = c.get_or_null("oracleVectors");
            vec![
                d.clone(),
                fmt_num(u64_or_zero(c.get("rules"))),
                fmt_num(u64_or_zero(c.get("executed"))),
                fmt_num(u64_or_zero(c.get("passing"))),
                fmt_num(u64_or_zero(c.get("failing"))),
                fmt_num(u64_or_zero(c.get("unsupported"))),
                fmt_num(u64_or_zero(c.get("notExecuted"))),
                fmt_num(u64_or_zero(co.get("total"))),
                fmt_num(u64_or_zero(co.get("adapterHandled"))),
                fmt_num(u64_or_zero(co.get("adapterSupported"))),
                fmt_num(u64_or_zero(co.get("executedByExistingOracleTests"))),
                fmt_num(u64_or_zero(co.get("unionLowerBound"))),
            ]
        })
        .collect();
    l.extend(md_table(&["Domain", "Rules", "Executed", "Passing", "Failing", "Unsupported", "Not executed", "Oracle vectors", "Adapter handled (incl. unsupported)", "Adapter supported (pass+fail)", "Existing oracle executed", "Union lower bound"], &dom_rows));
    l.push(String::new());

    l.push("## Oracle vector coverage".to_string());
    l.push(String::new());
    l.push(format!("- Total: **{}** oracle vectors in **{}** files.", fmt_num(u64_or_zero(o.get("total"))), fmt_num(u64_or_zero(o.get("files")))));
    l.push(format!("- Adapter-handled (incl. unsupported; runner `executed`): **{}** ({}).", fmt_num(u64_or_zero(o.get("adapterHandled"))), format_pct(o_cov.get_or_null("adapterHandledPct"))));
    l.push(format!("- Adapter supported (pass+fail, i.e. vectors with an adapter verdict): **{}** ({}): {} pass / {} fail / {} unsupported.", fmt_num(u64_or_zero(o.get("adapterSupported"))), format_pct(o_cov.get_or_null("adapterVerdictPct")), fmt_num(u64_or_zero(o.get("adapterPass"))), fmt_num(u64_or_zero(o.get("adapterFail"))), fmt_num(u64_or_zero(o.get("adapterUnsupported")))));
    l.push(format!("- Existing oracle-corpus tests execute **{}** oracle vectors at vector level ({}); file-level vectors in linked oracle files: {} (filtered/audit subsets execute fewer). Reported separately from adapters.", fmt_num(u64_or_zero(o.get("executedByExistingOracleTests"))), format_pct(o_cov.get_or_null("existingOracleTestsPct")), fmt_num(u64_or_zero(o.get("fileLevelByExistingOracleTests")))));
    l.push(format!("- Overlap: **{}** rule(s) have both adapter-supported and existing-oracle-covered vectors ({}..{} vector(s) overlap). Adapter supported + existing executed is therefore not additive.", fmt_num(u64_or_zero(o_ov.get("rules"))), fmt_num(u64_or_zero(o_ov.get("vectorsLowerBound"))), fmt_num(u64_or_zero(o_ov.get("vectorsUpperBound")))));
    l.push(format!("- Combined per-rule union: **{}..{}** / {} ({}..{}){}.", fmt_num(u64_or_zero(o_uni.get("lowerBound"))), fmt_num(u64_or_zero(o_uni.get("upperBound"))), fmt_num(u64_or_zero(o.get("total"))), format_pct(o_cov.get_or_null("combinedLowerBoundPct")), format_pct(o_cov.get_or_null("combinedUpperBoundPct")), if o_uni.get("exact").and_then(OVal::as_bool) == Some(true) { " - exact at rule level for this snapshot" } else { " - lower/upper bounds" }));
    l.push(String::new());
    l.push(format!("**Coverage statement:** at least {} of oracle vectors have an adapter verdict (pass+fail); existing oracle-corpus tests additionally execute {} oracle vectors at vector level ({}). See the union bounds and overlap above before combining them.", format_pct(o_cov.get_or_null("adapterVerdictPct")), fmt_num(u64_or_zero(o.get("executedByExistingOracleTests"))), format_pct(o_cov.get_or_null("existingOracleTestsPct"))));
    l.push(String::new());
    l.push(o.get("definition").and_then(OVal::as_str).unwrap_or("").to_string());
    l.push(String::new());

    l.push("## Existing C4 Rust test results".to_string());
    l.push(String::new());
    l.push(format!("- Binaries: **{}**; tests: **{}**; pass: **{}**; fail: **{}**; ignored: **{}**.", fmt_num(u64_or_zero(ex_tot.get("binaries"))), fmt_num(u64_or_zero(ex_tot.get("tests"))), fmt_num(u64_or_zero(ex_tot.get("pass"))), fmt_num(u64_or_zero(ex_tot.get("fail"))), fmt_num(u64_or_zero(ex_tot.get("ignored")))));
    let ex_miss_targets = to_string_list(ex.get("missingTargets"));
    l.push(format!("- Expected test binaries complete: **{}**{}.", if ex.get("complete").and_then(OVal::as_bool) == Some(true) { "yes" } else { "no" }, if ex_miss_targets.is_empty() { String::new() } else { format!(" (missing: {})", ex_miss_targets.join(", ")) }));
    l.push(format!("- Mapping coverage: **{}** mapped tests; oracle vectors file-level / executed by existing oracle-corpus tests: **{} / {}**.", fmt_num(u64_or_zero(ex.get("mappedTests"))), fmt_num(u64_or_zero(ex.get("oracleVectorsExecutableByExistingOracleTests"))), fmt_num(u64_or_zero(ex.get("oracleVectorsExecutedByExistingOracleTests")))));
    let mm_tests = ex.get("missingMappedTests").and_then(OVal::as_arr).unwrap_or(&[]);
    if !mm_tests.is_empty() {
        l.push(format!("- Mapped tests absent from results: {}.", mm_tests.iter().map(|t| format!("`{}`", t.get("test").and_then(OVal::as_str).unwrap_or(""))).collect::<Vec<_>>().join(", ")));
    }
    let um_tests = ex.get("unmappedResultTests").and_then(OVal::as_arr).unwrap_or(&[]);
    if !um_tests.is_empty() {
        l.push(format!("- Result tests absent from mapping: {}.", um_tests.iter().map(|t| format!("`{}`", t.get("test").and_then(OVal::as_str).unwrap_or(""))).collect::<Vec<_>>().join(", ")));
    }
    l.push(String::new());
    let bin_rows: Vec<Vec<String>> = ex
        .get("binaries")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|b| vec![
            b.get("binary").and_then(OVal::as_str).unwrap_or("").to_string(),
            b.get("target").and_then(OVal::as_str).unwrap_or("").to_string(),
            fmt_num(u64_or_zero(b.get("testCount"))),
            fmt_num(u64_or_zero(b.get("pass"))),
            fmt_num(u64_or_zero(b.get("fail"))),
            fmt_num(u64_or_zero(b.get("ignored"))),
        ])
        .collect();
    l.extend(md_table(&["Binary", "Target", "Tests", "Pass", "Fail", "Ignored"], &bin_rows));
    l.push(String::new());
    let corpus_objs = ex.get("corpus").and_then(OVal::as_obj).unwrap_or(&[]);
    if !corpus_objs.is_empty() {
        l.push("Corpus mapping (`mapping.tests`, test assertions, not oracle-vector coverage):".to_string());
        l.push(String::new());
        let rows: Vec<Vec<String>> = corpus_objs
            .iter()
            .map(|(k, v)| vec![k.clone(), fmt_num(u64_or_zero(v.get("tests"))), fmt_num(u64_or_zero(v.get("vectors"))), fmt_num(u64_or_zero(v.get("files")))])
            .collect();
        l.extend(md_table(&["Corpus", "Tests", "Test assertions", "Files"], &rows));
        l.push(String::new());
    }
    let ex_failed = ex.get("failed").and_then(OVal::as_arr).unwrap_or(&[]);
    if ex_failed.is_empty() {
        l.push("Failed existing tests: none.".to_string());
    } else {
        l.push(format!("### Failed existing tests ({})", fmt_num(ex_failed.len() as u64)));
        l.push(String::new());
        let rows: Vec<Vec<String>> = ex_failed
            .iter()
            .map(|t| {
                let rs = to_string_list(t.get("rules")).join(", ");
                vec![t.get("binary").and_then(OVal::as_str).unwrap_or("").to_string(), format!("`{}`", t.get("test").and_then(OVal::as_str).unwrap_or("")), if rs.is_empty() { "-".to_string() } else { rs }]
            })
            .collect();
        l.extend(md_table(&["Binary", "Test", "Mapped rules"], &rows));
    }
    l.push(String::new());

    l.push("## Adapter results".to_string());
    l.push(String::new());
    l.push(format!("- Rules with adapter: **{}**; with supported verdict: **{}**; fully passing: **{}**; with failures: **{}**; with unsupported: **{}**; all-unsupported (not executable): **{}**.", fmt_num(u64_or_zero(ad.get("rulesWithAdapter"))), fmt_num(u64_or_zero(ad.get("rulesSupported"))), fmt_num(u64_or_zero(ad.get("rulesFullyPassing"))), fmt_num(u64_or_zero(ad.get("rulesWithFailures"))), fmt_num(u64_or_zero(ad.get("rulesWithUnsupported"))), fmt_num(u64_or_zero(ad.get("rulesAllUnsupported")))));
    l.push(format!("- Vectors: **{}**; adapter-handled (incl. unsupported): **{}**; adapter supported (pass+fail): **{}**; pass: **{}**; fail: **{}**; unsupported: **{}**; rules with adapter execution: **{}**.", fmt_num(u64_or_zero(ad.get("vectors"))), fmt_num(u64_or_zero(ad.get("executed"))), fmt_num(u64_or_zero(ad.get("supported"))), fmt_num(u64_or_zero(ad.get("pass"))), fmt_num(u64_or_zero(ad.get("fail"))), fmt_num(u64_or_zero(ad.get("unsupported"))), fmt_num(u64_or_zero(ad.get("rulesWithAdapterExecution")))));
    l.push(String::new());
    let ad_dom_rows: Vec<Vec<String>> = dom_objs
        .iter()
        .map(|(d, c)| {
            let a = c.get_or_null("adapter");
            vec![d.clone(), fmt_num(u64_or_zero(a.get("rulesWithAdapter"))), fmt_num(u64_or_zero(a.get("rulesExecuted"))), fmt_num(u64_or_zero(a.get("executed"))), fmt_num(u64_or_zero(a.get("pass"))), fmt_num(u64_or_zero(a.get("fail"))), fmt_num(u64_or_zero(a.get("unsupported")))]
        })
        .collect();
    l.extend(md_table(&["Domain", "Rules with adapter", "Rules executed", "Vectors executed", "Pass", "Fail", "Unsupported"], &ad_dom_rows));
    l.push(String::new());

    let ma = report.get_or_null("mismatchAnalysis");
    let unsup = report.get_or_null("unsupported");
    let cw = report.get_or_null("divergenceCrosswalk");
    l.push("## Mismatch candidates and divergence cross-reference".to_string());
    l.push(String::new());
    l.push("Adapter mismatch candidates are cross-referenced read-only against Goal 5 `verification/c4/reference-divergences.json` and the hand-maintained `divergence-crosswalk.json`. Annotations: **documented divergence (confirm; not new)** when a recorded divergence explains the mismatches; **new handoff/issue candidate** when the mismatch is not in `reference-divergences.json` or an existing entry does not explain it. Unsupported vectors are adapter limitations, not mismatch candidates.".to_string());
    l.push(String::new());
    l.push(format!("- Mismatch candidates: **{}** vector(s) across **{}** rule(s) (documented: **{}** rule(s) / {} vector(s); new findings: **{}** rule(s) / {} vector(s)).", fmt_num(u64_or_zero(s_mm.get("vectors"))), fmt_num(u64_or_zero(s_mm.get("rules"))), fmt_num(u64_or_zero(s_mm.get("documentedRules"))), fmt_num(u64_or_zero(s_mm.get("documentedVectors"))), fmt_num(u64_or_zero(s_mm.get("newFindingRules"))), fmt_num(u64_or_zero(s_mm.get("newFindingVectors")))));
    l.push(format!("- Unsupported vectors: **{}** across **{}** rule(s); with matching documented divergence ids: **{}** rule(s).", fmt_num(u64_or_zero(unsup.get("vectors"))), fmt_num(u64_or_zero(unsup.get("rules"))), fmt_num(u64_or_zero(unsup.get("withMatchingDivergence")))));
    if cw.get("present").and_then(OVal::as_bool) == Some(true) {
        let unapp = to_string_list(cw.get("unappliedRuleIds"));
        l.push(format!("- Divergence crosswalk entries: **{}**{}.", fmt_num(cw.get("entries").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64), if unapp.is_empty() { String::new() } else { format!(" (unapplied/stale: {})", unapp.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ")) }));
    } else {
        l.push("- Divergence crosswalk file absent: annotations use rule-level matching against `reference-divergences.json` only.".to_string());
    }
    l.push(String::new());

    let ma_doc = ma.get("documented").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push(format!("### Documented divergences (confirm; not new) ({} rules)", fmt_num(ma_doc.len() as u64)));
    l.push(String::new());
    if ma_doc.is_empty() {
        l.push("None.".to_string());
    } else {
        let rows: Vec<Vec<String>> = ma_doc
            .iter()
            .map(|m| {
                let dids = to_string_list(m.get("matchingDivergenceIds")).join(", ");
                let clss: Vec<String> = m.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|d| d.get("classification").and_then(OVal::as_str).unwrap_or("").to_string()).collect();
                let iss = m.get("issue").filter(|v| !v.is_null()).map(OVal::js_to_string).unwrap_or_else(|| "-".to_string());
                vec![format!("`{}`", m.get("ruleId").and_then(OVal::as_str).unwrap_or("")), m.get("domain").and_then(OVal::as_str).unwrap_or("").to_string(), fmt_num(u64_or_zero(m.get("vectors"))), if dids.is_empty() { "-".into() } else { dids }, if clss.is_empty() { "-".into() } else { clss.join(", ") }, truncate_chars(m.get("assessment").and_then(|a| a.get("note")).and_then(OVal::as_str).unwrap_or(""), 200), rust_loc_from_oval(m), iss, model_short_from_oval(Some(m))]
            })
            .collect();
        l.extend(md_table(&["Rule", "Domain", "Vectors", "Divergence IDs", "Classifications", "Assessment", "Rust location", "Issue", "Model correction"], &rows));
    }
    l.push(String::new());

    let ma_new = ma.get("newFindings").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push(format!("### New conformance findings (new handoff/issue candidates) ({} rules)", fmt_num(ma_new.len() as u64)));
    l.push(String::new());
    if ma_new.is_empty() {
        l.push("None.".to_string());
        l.push(String::new());
    } else {
        let rows: Vec<Vec<String>> = ma_new
            .iter()
            .map(|m| {
                let dids = to_string_list(m.get("matchingDivergenceIds")).join(", ");
                vec![format!("`{}`", m.get("ruleId").and_then(OVal::as_str).unwrap_or("")), m.get("domain").and_then(OVal::as_str).unwrap_or("").to_string(), fmt_num(u64_or_zero(m.get("vectors"))), to_string_list(m.get("vectorIds")).join(", "), if dids.is_empty() { "-".into() } else { dids }, truncate_chars(m.get("assessment").and_then(|a| a.get("note")).and_then(OVal::as_str).unwrap_or(""), 200), m.get("trackingIssue").and_then(OVal::as_str).unwrap_or("-").to_string(), model_short_from_oval(Some(m)), rust_loc_from_oval(m)]
            })
            .collect();
        l.extend(md_table(&["Rule", "Domain", "Vectors", "Vector IDs", "Matching divergence IDs", "Assessment", "Tracking issue", "Model correction", "Rust location"], &rows));
    }
    l.push(String::new());

    let failures = report.get("failures").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push("## Failures".to_string());
    l.push(String::new());
    l.push(format!("### Adapter vector failures ({})", fmt_num(failures.len() as u64)));
    l.push(String::new());
    if failures.is_empty() {
        l.push("None.".to_string());
    } else {
        let shown = &failures[..failures.len().min(100)];
        let rows: Vec<Vec<String>> = shown
            .iter()
            .map(|f| {
                let rid = f.get("ruleId").and_then(OVal::as_str).unwrap_or("");
                let exp = f.get("expected").filter(|v| !v.is_null()).map(format_js_json_compact).unwrap_or_else(|| "-".to_string());
                let act = f.get("actual").filter(|v| !v.is_null()).map(format_js_json_compact).unwrap_or_else(|| "(in message)".to_string());
                let dids = to_string_list(f.get("matchingDivergenceIds")).join(", ");
                vec![format!("`{rid}`"), f.get("vectorId").and_then(OVal::as_str).unwrap_or("").to_string(), f.get("file").and_then(OVal::as_str).unwrap_or("").to_string(), exp, act, truncate_chars(f.get("message").and_then(OVal::as_str).unwrap_or(""), 180), f.get("divergenceLabel").and_then(OVal::as_str).unwrap_or("-").to_string(), if dids.is_empty() { "-".into() } else { dids }, f.get("trackingIssue").and_then(OVal::as_str).unwrap_or("-").to_string(), rule_by_id.get(rid).map_or("-".to_string(), |r| r.model_correction.short())]
            })
            .collect();
        l.extend(md_table(&["Rule", "Vector", "File", "Expected", "Actual", "Message", "Assessment", "Divergence IDs", "Tracking issue", "Model correction"], &rows));
        if failures.len() > shown.len() {
            l.push(String::new());
            l.push(format!("_Showing first {} of {} failures; the full list is in `conformance-report.json`._", fmt_num(shown.len() as u64), fmt_num(failures.len() as u64)));
        }
    }
    l.push(String::new());
    l.push(format!("### Existing C4 Rust test failures ({})", fmt_num(ex_failed.len() as u64)));
    l.push(String::new());
    if ex_failed.is_empty() {
        l.push("None.".to_string());
    } else {
        let rows: Vec<Vec<String>> = ex_failed.iter().map(|t| {
            let rs = to_string_list(t.get("rules")).join(", ");
            vec![t.get("binary").and_then(OVal::as_str).unwrap_or("").to_string(), format!("`{}`", t.get("test").and_then(OVal::as_str).unwrap_or("")), if rs.is_empty() { "-".into() } else { rs }]
        }).collect();
        l.extend(md_table(&["Binary", "Test", "Mapped rules"], &rows));
    }
    l.push(String::new());

    l.push("## Unsupported vectors".to_string());
    l.push(String::new());
    l.push(format!("Vectors: **{}** across **{}** rule(s); **{}** rule(s) have matching documented divergence ids. Unsupported vectors are **adapter limitations, not mismatch candidates**: an adapter was selected for the rule but could not execute the vector shape; not-executed rules are not counted here.", fmt_num(u64_or_zero(unsup.get("vectors"))), fmt_num(u64_or_zero(unsup.get("rules"))), fmt_num(u64_or_zero(unsup.get("withMatchingDivergence")))));
    l.push(String::new());
    let au = unsup.get_or_null("allUnsupported");
    let au_ids = to_string_list(au.get("ruleIds"));
    l.push(format!("- All-unsupported adapter rules (adapter-shape limitation, **not adapter-executable**; must remain visible for handoff): **{}** rule(s) / **{}** vector(s){}.", fmt_num(u64_or_zero(au.get("count"))), fmt_num(u64_or_zero(au.get("vectors"))), if au_ids.is_empty() { String::new() } else { format!(": {}", au_ids.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ")) }));
    let au_ex = to_string_list(au.get("existingTestExecutableRuleIds"));
    let au_ne = to_string_list(au.get("notExecutableRuleIds"));
    if !au_ex.is_empty() {
        l.push(format!("- All-unsupported adapter rules still executable via existing test coverage: {}; not executable by the current harness: {}.", au_ex.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", "), if au_ne.is_empty() { "none".to_string() } else { au_ne.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ") }));
    }
    l.push(String::new());
    let unsup_br = unsup.get("byRule").and_then(OVal::as_arr).unwrap_or(&[]);
    if unsup_br.is_empty() {
        l.push("None.".to_string());
    } else {
        let rows: Vec<Vec<String>> = unsup_br.iter().map(|r| {
            let rid = r.get("ruleId").and_then(OVal::as_str).unwrap_or("");
            let dids = to_string_list(r.get("matchingDivergenceIds")).join(", ");
            vec![format!("`{rid}`"), fmt_num(u64_or_zero(r.get("vectors"))), if r.get("allUnsupported").and_then(OVal::as_bool) == Some(true) { "all vectors unsupported (not executable)".into() } else { "partial (some vectors supported)".into() }, if dids.is_empty() { "-".into() } else { dids }, truncate_chars(r.get("assessment").and_then(|a| a.get("note")).and_then(OVal::as_str).unwrap_or(""), 200), rule_by_id.get(rid).map_or("-".into(), |rec| rec.model_correction.short()), truncate_chars(&to_string_list(r.get("messages")).join("; "), 200)]
        }).collect();
        l.extend(md_table(&["Rule", "Vectors", "Adapter state", "Matching divergence IDs", "Assessment", "Model correction", "Messages"], &rows));
    }
    l.push(String::new());

    let uncov = report.get_or_null("uncovered");
    let ho = report.get_or_null("handoff");
    let ho_c = ho.get_or_null("counts");
    l.push("## Uncovered and clean-core handoff".to_string());
    l.push(String::new());
    let map_tot_str = uncov.get("mappingTotal").filter(|v| !v.is_null()).map(|v| format!(" (mapping total: {})", fmt_num(u64_or_zero(Some(v))))).unwrap_or_default();
    l.push(format!("- Rules classified `uncovered`: **{}**{map_tot_str}.", fmt_num(u64_or_zero(uncov.get("count")))));
    l.push(format!("- Rules with no mapped executor (no existing test, no adapter): **{}**.", fmt_num(u64_or_zero(uncov.get("noExecutorCount")))));
    l.push(format!("- Handoff priorities: P0 **{}**, P1 **{}**, P2 **{}**, none **{}**.", fmt_num(u64_or_zero(ho_c.get("P0"))), fmt_num(u64_or_zero(ho_c.get("P1"))), fmt_num(u64_or_zero(ho_c.get("P2"))), fmt_num(u64_or_zero(ho_c.get("none")))));
    l.push("- Full prioritized lists and the clean-core handoff draft are in `handoff.md`; the complete machine-readable handoff data is in `conformance-report.json`.".to_string());
    l.push(String::new());
    let uncov_list = uncov.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    if !uncov_list.is_empty() {
        l.push(format!("### Uncovered rules ({})", fmt_num(uncov_list.len() as u64)));
        l.push(String::new());
        let rows: Vec<Vec<String>> = uncov_list.iter().map(|r| vec![format!("`{}`", r.get("ruleId").and_then(OVal::as_str).unwrap_or("")), r.get("domain").and_then(OVal::as_str).unwrap_or("").into(), r.get("handoffPriority").and_then(OVal::as_str).unwrap_or("").into(), truncate_chars(r.get("reason").and_then(OVal::as_str).unwrap_or(""), 160), model_short_from_oval(Some(r))]).collect();
        l.extend(md_table(&["Rule", "Domain", "Priority", "Reason", "Model correction"], &rows));
        l.push(String::new());
    }
    for pr in ["P0", "P1", "P2"] {
        let list = ho.get(pr).and_then(OVal::as_arr).unwrap_or(&[]);
        if list.is_empty() {
            continue;
        }
        l.push(format!("### Handoff {pr} ({} rules)", fmt_num(list.len() as u64)));
        l.push(String::new());
        let top = &list[..list.len().min(20)];
        let rows: Vec<Vec<String>> = top.iter().map(|r| vec![format!("`{}`", r.get("ruleId").and_then(OVal::as_str).unwrap_or("")), r.get("domain").and_then(OVal::as_str).unwrap_or("").into(), r.get("conformanceClass").and_then(OVal::as_str).unwrap_or("").into(), truncate_chars(r.get("title").and_then(OVal::as_str).unwrap_or(""), 80), truncate_chars(r.get("reason").and_then(OVal::as_str).unwrap_or(""), 160), model_short_from_oval(Some(r))]).collect();
        l.extend(md_table(&["Rule", "Domain", "Class", "Title", "Reason", "Model correction"], &rows));
        if list.len() > top.len() {
            l.push(String::new());
            l.push(format!("_Showing first {} of {}; full list in `handoff.md` / `conformance-report.json`._", fmt_num(top.len() as u64), fmt_num(list.len() as u64)));
        }
        l.push(String::new());
    }

    l.push("## Blocking gate details".to_string());
    l.push(String::new());
    l.push(format!("- Status: **{}**; configured rules: **{}**; existing tests pass: **{}**.", if bl.get("status").and_then(OVal::as_str) == Some("pass") { "PASS" } else { "FAIL" }, fmt_num(bl_rules.len() as u64), if bl.get("existingTestsPass").and_then(OVal::as_bool) == Some(true) { "yes" } else { "no" }));
    l.push(format!("- Existing test run complete: **{}**; failed tests: **{}**.", if bl.get("existingTests").and_then(|v| v.get("complete")).and_then(OVal::as_bool) == Some(true) { "yes" } else { "no" }, fmt_num(ex_failed.len() as u64)));
    l.push(String::new());
    let vs = bl.get("violations").and_then(OVal::as_arr).unwrap_or(&[]);
    if vs.is_empty() {
        l.push("Violations: none.".to_string());
    } else {
        l.push(format!("### Violations ({})", fmt_num(vs.len() as u64)));
        l.push(String::new());
        for v in vs {
            let who = v.get("ruleId").and_then(OVal::as_str).map(|id| format!("`{id}`")).unwrap_or_else(|| v.get("scope").and_then(OVal::as_str).unwrap_or("").to_string());
            l.push(format!("- **{who}**: {}", to_string_list(v.get("reasons")).join("; ")));
        }
    }
    l.push(String::new());
    l.push("## Limitations".to_string());
    l.push(String::new());
    for line in [
        "- This bridge is read-only with respect to runtime, reference data, Lean and oracle vectors; it proves only that adapters/existing tests agree with the committed oracle vectors for executed cases.",
        "- Advisory does not mean correct: `model-only`, `data-only`, `known-divergence`, `uncovered` and `runtime-path` rules are not executed by oracle vectors and remain handoff items.",
        "- Existing oracle-test coverage uses mapping `executor.oracleVectorsExecutable` gated on linked oracle-corpus tests having run; fixture-corpus tests exercise fixtures and execute no oracle vectors.",
        "- Oracle-vector coverage uses adapter **supported** (pass + fail), never adapter-handled (which includes unsupported). Existing oracle tests are reported separately. The combined union is bounded per rule as `max(adapter supported, existing oracle executed)..min(total, adapter supported + existing executed)`; it is exact when no rule mixes partial existing coverage with adapter verdicts, and adapter supported + existing executed is not assumed additive when overlap rules exist.",
        "- Adapter-handled vectors include Unsupported outcomes; an all-unsupported adapter rule is a shape limitation (not executable), stays visible under Unsupported vectors, and is never proposed for blocking.",
        "- Adapter `actual` values are populated only when the runner emits them; otherwise the difference is described in the failure message.",
        "- Divergence cross-reference is advisory triage: rule-level matching against `reference-divergences.json` plus hand-maintained `divergence-crosswalk.json` verdicts. It never edits divergence entries, and a documented label still requires confirmation.",
        "- Model-correction flags come from `model-corrections.json` (lead decisions D-01..D-11): rules whose decision status/flag marks them pending model correction must not be treated as final canonical models and are excluded from blocking while pending; follow-up/open decisions remain advisory limitations. Pending state is data-driven (no hardcoded decision ids): flipping a decision to final in `model-corrections.json` and regenerating resolves the pending state without code changes.",
        "- `--blocking` enforces only the explicit blocking group; a green run is not a full formal-proof substitute for the Lean/refinement pipelines.",
    ] {
        l.push(line.to_string());
    }
    let warnings = to_string_list(report.get("warnings"));
    if !warnings.is_empty() {
        l.push(String::new());
        l.push(format!("### Warnings ({})", fmt_num(warnings.len() as u64)));
        l.push(String::new());
        for w in warnings {
            l.push(format!("- {w}"));
        }
    }
    l.push(String::new());
    l.join("\n")
}

fn render_handoff(report: &OVal, rules: &[RuleRec], notes_text: &str) -> String {
    let mut l = Vec::new();
    let s = report.get_or_null("summary");
    let s_rules = s.get_or_null("rules");
    let s_mm = s.get_or_null("mismatches");
    let o = report.get_or_null("oracleVectors");
    let o_cov = o.get_or_null("coverage");
    let o_uni = o.get_or_null("union");
    let o_ov = o.get_or_null("overlap");
    let ad = report.get_or_null("adapters");
    let ex = report.get_or_null("existingTests");
    let bl = report.get_or_null("blocking");
    let mc = report.get_or_null("modelCorrections");
    let unsup = report.get_or_null("unsupported");
    let prov = report.get_or_null("provenance").get_or_null("inputs");
    let rule_by_id: BTreeMap<&str, &RuleRec> = rules.iter().map(|r| (r.rule_id.as_str(), r)).collect();
    let prov_hash = |k: &str| -> String {
        match prov.get(k) {
            Some(v) if !v.is_null() => format!("`{}`", v.get("sha256").and_then(OVal::as_str).unwrap_or("")),
            _ => "absent".to_string(),
        }
    };

    l.push("# C4 Conformance - Clean-Core Handoff (auto-populated draft)".to_string());
    l.push(String::new());
    l.push(format!("> Generated deterministically by `{GENERATOR_LABEL} --write` from `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json`, `verification/c4/reference-divergences.json`, `divergence-crosswalk.json`, `model-corrections.json` and `handoff-notes.md`. No timestamps or machine paths; provenance hashes live in `conformance-report.json`; explicit baseline labels (e.g. develop baseline commit) appear only as prose in notes/model-corrections. Do not hand-edit generated sections: add manual analysis to `verification/c4/conformance/handoff-notes.md` (embedded under Lead notes) and regenerate. Reference truth is owned by Goal 5; this draft hands mismatches and unexecuted groups off, it does not change them."));
    l.push(String::new());
    l.push("## Snapshot".to_string());
    l.push(String::new());
    l.push(format!("- Rules mapped: **{}** (D1-D8); executed: **{}**; not executed: **{}**.", fmt_num(u64_or_zero(s_rules.get("total"))), fmt_num(u64_or_zero(s_rules.get("executed"))), fmt_num(u64_or_zero(s_rules.get("notExecuted")))));
    l.push(format!("- Oracle vectors: **{}** in **{}** files; adapter-handled (incl. unsupported) **{}** ({}), adapter supported (pass+fail, vectors with a verdict) **{}** ({}); existing oracle-corpus tests execute **{}** ({}; file-level linked vectors: **{}**); combined per-rule union **{}..{}** ({}..{}){}; overlap {} rule(s) / {}..{} vector(s).", fmt_num(u64_or_zero(o.get("total"))), fmt_num(u64_or_zero(o.get("files"))), fmt_num(u64_or_zero(o.get("adapterHandled"))), format_pct(o_cov.get_or_null("adapterHandledPct")), fmt_num(u64_or_zero(o.get("adapterSupported"))), format_pct(o_cov.get_or_null("adapterVerdictPct")), fmt_num(u64_or_zero(o.get("executedByExistingOracleTests"))), format_pct(o_cov.get_or_null("existingOracleTestsPct")), fmt_num(u64_or_zero(o.get("fileLevelByExistingOracleTests"))), fmt_num(u64_or_zero(o_uni.get("lowerBound"))), fmt_num(u64_or_zero(o_uni.get("upperBound"))), format_pct(o_cov.get_or_null("combinedLowerBoundPct")), format_pct(o_cov.get_or_null("combinedUpperBoundPct")), if o_uni.get("exact").and_then(OVal::as_bool) == Some(true) { " - exact at rule level" } else { "" }, fmt_num(u64_or_zero(o_ov.get("rules"))), fmt_num(u64_or_zero(o_ov.get("vectorsLowerBound"))), fmt_num(u64_or_zero(o_ov.get("vectorsUpperBound")))));
    l.push(format!("- Coverage statement: at least {} of oracle vectors have an adapter verdict (pass+fail); existing oracle tests additionally execute {} oracle vectors at vector level ({}; file-level linked vectors: {}). Adapter-handled ({}) includes unsupported outcomes and is not a verdict count.", format_pct(o_cov.get_or_null("adapterVerdictPct")), fmt_num(u64_or_zero(o.get("executedByExistingOracleTests"))), format_pct(o_cov.get_or_null("existingOracleTestsPct")), fmt_num(u64_or_zero(o.get("fileLevelByExistingOracleTests"))), fmt_num(u64_or_zero(o.get("adapterHandled")))));
    l.push(format!("- Adapters: **{}** rules with adapter ({} with supported verdict, {} all-unsupported/not executable); vectors: {} adapter-handled (incl. unsupported), {} supported (pass+fail): {} pass, {} fail, {} unsupported.", fmt_num(u64_or_zero(ad.get("rulesWithAdapter"))), fmt_num(u64_or_zero(ad.get("rulesSupported"))), fmt_num(u64_or_zero(ad.get("rulesAllUnsupported"))), fmt_num(u64_or_zero(ad.get("executed"))), fmt_num(u64_or_zero(ad.get("supported"))), fmt_num(u64_or_zero(ad.get("pass"))), fmt_num(u64_or_zero(ad.get("fail"))), fmt_num(u64_or_zero(ad.get("unsupported")))));
    let ex_tot = ex.get_or_null("totals");
    l.push(format!("- Existing C4 Rust tests: **{}/{}** passed across **{}** binaries; failed: **{}**.", fmt_num(u64_or_zero(ex_tot.get("pass"))), fmt_num(u64_or_zero(ex_tot.get("tests"))), fmt_num(u64_or_zero(ex_tot.get("binaries"))), fmt_num(u64_or_zero(ex_tot.get("fail")))));
    l.push(format!("- Blocking gate: **{}**; blocking rules configured: **{}**.", if bl.get("status").and_then(OVal::as_str) == Some("pass") { "PASS" } else { "FAIL" }, fmt_num(bl.get("ruleIds").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64)));
    l.push(format!("- Mismatch candidates: **{}** vector(s) across **{}** rule(s): documented divergences **{}** rule(s) / {} vector(s), new findings **{}** rule(s) / **{}** vector(s); unsupported (adapter limitations): **{}** across **{}** rule(s).", fmt_num(u64_or_zero(s_mm.get("vectors"))), fmt_num(u64_or_zero(s_mm.get("rules"))), fmt_num(u64_or_zero(s_mm.get("documentedRules"))), fmt_num(u64_or_zero(s_mm.get("documentedVectors"))), fmt_num(u64_or_zero(s_mm.get("newFindingRules"))), fmt_num(u64_or_zero(s_mm.get("newFindingVectors"))), fmt_num(u64_or_zero(unsup.get("vectors"))), fmt_num(u64_or_zero(unsup.get("rules")))));
    let mc_p_cnt = u64_or_zero(mc.get("pendingModelCorrection").and_then(|v| v.get("count")));
    let mc_p_extra = if mc.get("present").and_then(OVal::as_bool) == Some(true) && mc_p_cnt > 0 {
        format!(" ({}; **do not treat current model as final**)", to_string_list(mc.get("pendingModelCorrection").and_then(|v| v.get("decisionIds"))).join(", "))
    } else {
        String::new()
    };
    l.push(format!("- Model correction status: **{}** pending model correction rule(s){mc_p_extra}; follow-up **{}**; open **{}**.", fmt_num(mc_p_cnt), fmt_num(u64_or_zero(mc.get("followUp").and_then(|v| v.get("count")))), fmt_num(u64_or_zero(mc.get("open").and_then(|v| v.get("count"))))));
    l.push(format!("- Provenance: mapping.json {}; adapter-results.json {}; existing-test-results.json {}; blocking-rules.json {}; reference-divergences.json {}; divergence-crosswalk.json {}; model-corrections.json {}; handoff-notes.md {}.", prov_hash("mapping.json"), prov_hash("adapter-results.json"), prov_hash("existing-test-results.json"), prov_hash("blocking-rules.json"), prov_hash("verification/c4/reference-divergences.json"), prov_hash("divergence-crosswalk.json"), prov_hash("model-corrections.json"), prov_hash("handoff-notes.md")));
    l.push(String::new());
    render_mc_section(&mut l, mc);

    let ma = report.get_or_null("mismatchAnalysis");
    let cw = report.get_or_null("divergenceCrosswalk");
    let ex_failed = ex.get("failed").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push("## 1. State at final regeneration: mismatch candidates and adapter limitations".to_string());
    l.push(String::new());
    l.push("This draft reflects the state at the provenance hashes above (final regeneration). Adapter mismatch candidates are cross-referenced read-only against Goal 5 `verification/c4/reference-divergences.json` and the hand-maintained `divergence-crosswalk.json`: **documented divergence (confirm; not new)** when a recorded divergence explains the mismatches, **new handoff/issue candidate** when the mismatch is not in `reference-divergences.json` or an existing entry does not explain it. Unsupported vectors are adapter limitations, kept separate from mismatches.".to_string());
    l.push(String::new());
    l.push(format!("- Mismatch candidates: **{}** vector(s) across **{}** rule(s): **{}** documented-divergence rule(s) ({} vector(s)) and **{}** new finding rule(s) ({} vector(s)).", fmt_num(u64_or_zero(s_mm.get("vectors"))), fmt_num(u64_or_zero(s_mm.get("rules"))), fmt_num(u64_or_zero(s_mm.get("documentedRules"))), fmt_num(u64_or_zero(s_mm.get("documentedVectors"))), fmt_num(u64_or_zero(s_mm.get("newFindingRules"))), fmt_num(u64_or_zero(s_mm.get("newFindingVectors")))));
    l.push(format!("- Existing C4 Rust test failures: **{}** (separate from divergence cross-reference; runtime/test regressions).", fmt_num(ex_failed.len() as u64)));
    l.push(format!("- Unsupported vectors (adapter limitations, not mismatches): **{}** across **{}** rule(s); matching documented divergence ids on **{}** rule(s).", fmt_num(u64_or_zero(unsup.get("vectors"))), fmt_num(u64_or_zero(unsup.get("rules"))), fmt_num(u64_or_zero(unsup.get("withMatchingDivergence")))));
    if cw.get("present").and_then(OVal::as_bool) == Some(true) {
        let unapp = to_string_list(cw.get("unappliedRuleIds"));
        l.push(format!("- Divergence crosswalk entries: **{}**{}.", fmt_num(cw.get("entries").and_then(OVal::as_arr).map_or(0, <[OVal]>::len) as u64), if unapp.is_empty() { String::new() } else { format!(" (unapplied/stale: {})", unapp.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ")) }));
    } else {
        l.push("- Divergence crosswalk file absent: annotations use rule-level matching against `reference-divergences.json` only.".to_string());
    }
    l.push(String::new());
    l.push("### 1.1 Mismatch candidates by assessment".to_string());
    l.push(String::new());
    let ma_doc = ma.get("documented").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push(format!("#### 1.1.1 Documented divergences (confirm; not new) ({} rules)", fmt_num(ma_doc.len() as u64)));
    l.push(String::new());
    if ma_doc.is_empty() {
        l.push("None.".to_string());
    } else {
        let rows: Vec<Vec<String>> = ma_doc.iter().map(|m| {
            let dids = to_string_list(m.get("matchingDivergenceIds")).join(", ");
            let clss: Vec<String> = m.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]).iter().map(|d| d.get("classification").and_then(OVal::as_str).unwrap_or("").to_string()).collect();
            let iss = m.get("issue").filter(|v| !v.is_null()).map(OVal::js_to_string).unwrap_or_else(|| "-".to_string());
            vec![format!("`{}`", m.get("ruleId").and_then(OVal::as_str).unwrap_or("")), m.get("domain").and_then(OVal::as_str).unwrap_or("").into(), fmt_num(u64_or_zero(m.get("vectors"))), if dids.is_empty() { "-".into() } else { dids }, if clss.is_empty() { "-".into() } else { clss.join(", ") }, truncate_chars(m.get("assessment").and_then(|a| a.get("note")).and_then(OVal::as_str).unwrap_or(""), 220), rust_loc_from_oval(m), iss, model_short_from_oval(Some(m))]
        }).collect();
        l.extend(md_table(&["Rule", "Domain", "Vectors", "Divergence IDs", "Classifications", "Assessment", "Rust location", "Issue", "Model correction"], &rows));
    }
    l.push(String::new());
    let ma_new = ma.get("newFindings").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push(format!("#### 1.1.2 New conformance findings (new handoff/issue candidates) ({} rules)", fmt_num(ma_new.len() as u64)));
    l.push(String::new());
    if ma_new.is_empty() {
        l.push("None.".to_string());
    } else {
        for m in ma_new {
            let dids = to_string_list(m.get("matchingDivergenceIds")).join(", ");
            l.push(format!("**`{}`** ({}, {} vector(s)) - {}", m.get("ruleId").and_then(OVal::as_str).unwrap_or(""), m.get("domain").and_then(OVal::as_str).unwrap_or(""), fmt_num(u64_or_zero(m.get("vectors"))), m.get("assessment").and_then(|a| a.get("label")).and_then(OVal::as_str).unwrap_or("")));
            l.push(String::new());
            l.push(format!("- Matching divergence ids: {}", if dids.is_empty() { "none (not in reference-divergences.json)".into() } else { dids }));
            l.push(format!("- Assessment: {}", m.get("assessment").and_then(|a| a.get("note")).and_then(OVal::as_str).unwrap_or("")));
            l.push(format!("- Tracking issue: {}", m.get("trackingIssue").and_then(OVal::as_str).unwrap_or("none yet - lead to reference an issue")));
            l.push(format!("- Model correction: {}", model_short_from_oval(Some(m))));
            l.push(format!("- Vector IDs: {}", to_string_list(m.get("vectorIds")).join(", ")));
            l.push(format!("- Rust location: {}", rust_loc_from_oval(m)));
            l.push(format!("- Issue / Goal 5: {}", mismatch_goal5_status(m)));
            l.push(String::new());
        }
    }
    let failures = report.get("failures").and_then(OVal::as_arr).unwrap_or(&[]);
    l.push(format!("#### 1.1.3 All mismatch candidates (per-vector details, {} vectors)", fmt_num(failures.len() as u64)));
    l.push(String::new());
    if failures.is_empty() {
        l.push("No adapter vector mismatches in the current run.".to_string());
    } else {
        let rows: Vec<Vec<String>> = failures.iter().map(|f| {
            let rid = f.get("ruleId").and_then(OVal::as_str).unwrap_or("");
            let rec = rule_by_id.get(rid).copied();
            let exp = f.get("expected").filter(|v| !v.is_null()).map(format_js_json_compact).unwrap_or_else(|| "-".into());
            let act = f.get("actual").filter(|v| !v.is_null()).map(format_js_json_compact).unwrap_or_else(|| "(see message)".into());
            let dids = to_string_list(f.get("matchingDivergenceIds")).join(", ");
            vec![format!("`{rid}`"), f.get("vectorId").and_then(OVal::as_str).unwrap_or("").into(), f.get("file").and_then(OVal::as_str).unwrap_or("").into(), exp, act, truncate_chars(f.get("message").and_then(OVal::as_str).unwrap_or(""), 180), f.get("divergenceLabel").and_then(OVal::as_str).unwrap_or("-").into(), if dids.is_empty() { "-".into() } else { dids }, f.get("trackingIssue").and_then(OVal::as_str).unwrap_or("-").into(), rec.map_or("-".into(), |r| r.model_correction.short()), rec.map_or("rule not in mapping.json".into(), RuleRec::rust_location)]
        }).collect();
        l.extend(md_table(&["Rule", "Vector", "File", "Expected", "Actual", "Message", "Assessment", "Divergence IDs", "Tracking issue", "Model correction", "Rust location"], &rows));
    }
    l.push(String::new());
    l.push(format!("### 1.2 Existing C4 Rust test failures ({})", fmt_num(ex_failed.len() as u64)));
    l.push(String::new());
    if ex_failed.is_empty() {
        l.push("None.".to_string());
    } else {
        let rows: Vec<Vec<String>> = ex_failed.iter().map(|t| {
            let rs = to_string_list(t.get("rules")).join(", ");
            vec![t.get("binary").and_then(OVal::as_str).unwrap_or("").into(), format!("`{}`", t.get("test").and_then(OVal::as_str).unwrap_or("")), if rs.is_empty() { "-".into() } else { rs }]
        }).collect();
        l.extend(md_table(&["Binary", "Test", "Mapped rules"], &rows));
    }
    l.push(String::new());
    l.push(format!("### 1.3 Unsupported vectors - adapter limitations, not mismatches ({} across {} rules)", fmt_num(u64_or_zero(unsup.get("vectors"))), fmt_num(u64_or_zero(unsup.get("rules")))));
    l.push(String::new());
    l.push("An unsupported vector means an adapter was selected for the rule but could not execute that vector shape against the pure kernel; it is not a mismatch candidate. Matching documented divergence ids, when present, are informational only.".to_string());
    l.push(String::new());
    let au = unsup.get_or_null("allUnsupported");
    if u64_or_zero(au.get("count")) > 0 {
        let au_ids = to_string_list(au.get("ruleIds")).iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ");
        let au_ex = to_string_list(au.get("existingTestExecutableRuleIds"));
        let au_ne = to_string_list(au.get("notExecutableRuleIds"));
        l.push(format!("- **All-unsupported adapter rules (unsupported-shape limitations; adapter produces no verdict, so NOT adapter-executable)**: **{}** rule(s) / **{}** vector(s): {au_ids}.", fmt_num(u64_or_zero(au.get("count"))), fmt_num(u64_or_zero(au.get("vectors")))));
        l.push(format!("- Of these, existing test coverage keeps **{}** rule(s) executable via existing tests ({}); the remaining **{}** are not executable by the current harness and fall through to known-divergence/uncovered/runtime-path mapping classes. None are adapter/blocking candidates until the pure shape is exposed or the vector spec changes.", fmt_num(au_ex.len() as u64), if au_ex.is_empty() { "none".into() } else { au_ex.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ") }, fmt_num(au_ne.len() as u64)));
        l.push(String::new());
    }
    let unsup_br = unsup.get("byRule").and_then(OVal::as_arr).unwrap_or(&[]);
    if unsup_br.is_empty() {
        l.push("None.".to_string());
    } else {
        let rows: Vec<Vec<String>> = unsup_br.iter().map(|r| {
            let rid = r.get("ruleId").and_then(OVal::as_str).unwrap_or("");
            let dids = to_string_list(r.get("matchingDivergenceIds")).join(", ");
            vec![format!("`{rid}`"), fmt_num(u64_or_zero(r.get("vectors"))), if r.get("allUnsupported").and_then(OVal::as_bool) == Some(true) { "all vectors unsupported (not executable)".into() } else { "partial (some vectors supported)".into() }, if dids.is_empty() { "-".into() } else { dids }, truncate_chars(r.get("assessment").and_then(|a| a.get("note")).and_then(OVal::as_str).unwrap_or(""), 200), rule_by_id.get(rid).map_or("-".into(), |rec| rec.model_correction.short()), truncate_chars(&to_string_list(r.get("messages")).join("; "), 200)]
        }).collect();
        l.extend(md_table(&["Rule", "Vectors", "Adapter state", "Matching divergence IDs", "Assessment", "Model correction", "Messages"], &rows));
    }
    l.push(String::new());

    let no_exec: Vec<&RuleRec> = rules.iter().filter(|r| !r.executed || (r.ex_referenced.is_empty() && !r.ad_expected)).collect();
    let mut no_exec_by_class: BTreeMap<&str, u64> = BTreeMap::new();
    for r in &no_exec {
        *no_exec_by_class.entry(r.conformance_class.as_str()).or_insert(0) += 1;
    }
    let by_cls_str = if no_exec_by_class.is_empty() {
        "none".to_string()
    } else {
        no_exec_by_class.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")
    };
    let ho = report.get_or_null("handoff");
    let ho_c = ho.get_or_null("counts");
    l.push("## 2. Rules without executor or test (clean-core handoff priority)".to_string());
    l.push(String::new());
    l.push(format!("Rules with no passing executor result (not executed by an existing test or adapter): **{}**. Rules with no mapped executor (no existing test, no adapter): **{}**. Grouped by `handoffPriority` from `mapping.json`: P0 **{}**, P1 **{}**, P2 **{}**, none **{}** (counts cover all rules; this section lists rules without a passing executor result).", fmt_num(no_exec.len() as u64), fmt_num(u64_or_zero(report.get("uncovered").and_then(|v| v.get("noExecutorCount")))), fmt_num(u64_or_zero(ho_c.get("P0"))), fmt_num(u64_or_zero(ho_c.get("P1"))), fmt_num(u64_or_zero(ho_c.get("P2"))), fmt_num(u64_or_zero(ho_c.get("none")))));
    l.push(format!("- Rules without a passing executor result by conformance class: {by_cls_str}. `uncovered` rules have pure-core/vector material but no executor; `runtime-path` rules need a runtime harness or kernel extraction; `data-only` / `model-only` / `known-divergence` rules are not vector-executable by design."));
    l.push(String::new());
    for pr in ["P0", "P1", "P2", "none"] {
        let list: Vec<&&RuleRec> = no_exec.iter().filter(|r| (if PRIORITY_ORDER.contains(&r.handoff_priority.as_str()) { r.handoff_priority.as_str() } else { "none" }) == pr).collect();
        if list.is_empty() {
            continue;
        }
        l.push(format!("### {pr} ({} rules)", fmt_num(list.len() as u64)));
        l.push(String::new());
        let rows: Vec<Vec<String>> = list.iter().map(|r| vec![format!("`{}`", r.rule_id), r.domain.clone(), r.conformance_class.clone(), r.status.clone(), truncate_chars(&r.reason, 160), fmt_num(r.ov_total), if r.ex_referenced.is_empty() { "-".into() } else { r.ex_referenced.join(", ") }, if r.ad_expected { "expected".into() } else { "none".into() }, r.issue.as_deref().unwrap_or("-").into(), r.model_correction.short(), r.rust_location()]).collect();
        l.extend(md_table(&["Rule", "Domain", "Class", "Status", "Reason", "Oracle vectors", "Existing tests", "Adapter", "Issue", "Model correction", "Rust location"], &rows));
        l.push(String::new());
    }

    let div_rules: Vec<&RuleRec> = rules.iter().filter(|r| r.conformance_class == "known-divergence").collect();
    let other_div_cnt = rules.iter().filter(|r| r.conformance_class != "known-divergence" && r.known_divergences > 0).count() as u64;
    l.push("## 3. Known divergences (reference only)".to_string());
    l.push(String::new());
    l.push(format!("Rules classified `known-divergence`: **{}**; other rules that carry recorded divergence counts: **{}** (per-rule counts are in `mapping.json` / `conformance-report.json`; entries themselves are not duplicated here).", fmt_num(div_rules.len() as u64), fmt_num(other_div_cnt)));
    l.push(String::new());
    l.push("The authoritative divergence records (with expected/actual, decision register and classification) live in `verification/c4/reference-divergences.json`, owned by Goal 5. This section intentionally does not duplicate those entries: consult that file for the actual divergences and decisions. Divergence ids matched to current adapter mismatches/unsupported vectors are cross-referenced in section 1.".to_string());
    l.push(String::new());
    if !div_rules.is_empty() {
        let rows: Vec<Vec<String>> = div_rules.iter().map(|r| vec![format!("`{}`", r.rule_id), r.domain.clone(), truncate_chars(&r.title, 80), fmt_num(r.known_divergences), r.issue.as_deref().unwrap_or("-").into(), r.model_correction.short(), r.rust_location()]).collect();
        l.extend(md_table(&["Rule", "Domain", "Title", "Known divergences", "Issue", "Model correction", "Rust location"], &rows));
        l.push(String::new());
    }

    let rt_rules: Vec<&RuleRec> = rules.iter().filter(|r| r.conformance_class == "runtime-path").collect();
    l.push("## 4. Runtime-path rules and what the harness would need".to_string());
    l.push(String::new());
    l.push(format!("Rules classified `runtime-path`: **{}**. These are not executable by the current oracle-vector harness because they depend on runtime state (SQLite rows, world/actor/network state, wall-clock/IO) or lack a pure kernel callable from adapters. A future harness would need either a runtime-state harness that reconstructs those inputs deterministically, or extraction of a pure kernel plus vectors. The mapping reason and runtime locations below are the starting point.", fmt_num(rt_rules.len() as u64)));
    l.push(String::new());
    if rt_rules.is_empty() {
        l.push("No rules are classified `runtime-path` in the current mapping.".to_string());
    } else {
        let rows: Vec<Vec<String>> = rt_rules.iter().map(|r| vec![format!("`{}`", r.rule_id), r.domain.clone(), r.handoff_priority.clone(), truncate_chars(&r.reason, 200), if r.runtime.is_empty() { "-".into() } else { r.runtime.join(", ") }, if r.ex_referenced.is_empty() { "-".into() } else { r.ex_referenced.join(", ") }, fmt_num(r.ov_total), if r.oracle_files.is_empty() { "-".into() } else { r.oracle_files.join(", ") }, r.model_correction.short()]).collect();
        l.extend(md_table(&["Rule", "Domain", "Priority", "Reason / what harness would need", "Runtime location", "Existing tests", "Oracle vectors", "Oracle files", "Model correction"], &rows));
    }
    l.push(String::new());

    let mut prioritized = Vec::new();
    for pr in ["P0", "P1", "P2"] {
        for item in ho.get(pr).and_then(OVal::as_arr).unwrap_or(&[]) {
            prioritized.push(item);
        }
    }
    l.push("## 5. Prioritized clean-core handoff list".to_string());
    l.push(String::new());
    l.push(format!("Rules carrying an explicit handoff priority (P0 first): **{}** (P0 {}, P1 {}, P2 {}). Rules without priority are not repeated here; see `conformance-report.json`.", fmt_num(prioritized.len() as u64), fmt_num(u64_or_zero(ho_c.get("P0"))), fmt_num(u64_or_zero(ho_c.get("P1"))), fmt_num(u64_or_zero(ho_c.get("P2")))));
    l.push(String::new());
    if prioritized.is_empty() {
        l.push("No rules carry P0/P1/P2 handoff priority in `mapping.json`.".to_string());
    } else {
        let rows: Vec<Vec<String>> = prioritized.iter().map(|r| vec![r.get("handoffPriority").and_then(OVal::as_str).unwrap_or("").into(), format!("`{}`", r.get("ruleId").and_then(OVal::as_str).unwrap_or("")), r.get("domain").and_then(OVal::as_str).unwrap_or("").into(), r.get("conformanceClass").and_then(OVal::as_str).unwrap_or("").into(), truncate_chars(r.get("title").and_then(OVal::as_str).unwrap_or(""), 80), r.get("status").and_then(OVal::as_str).unwrap_or("").into(), truncate_chars(r.get("reason").and_then(OVal::as_str).unwrap_or(""), 160), fmt_num(u64_or_zero(r.get("oracleVectors").and_then(|v| v.get("total")))), { let of = to_string_list(r.get("oracleFiles")).join(", "); if of.is_empty() { "-".into() } else { of } }, rust_loc_from_oval(r), r.get("issue").filter(|v| !v.is_null()).map(OVal::js_to_string).unwrap_or_else(|| "-".into()), model_short_from_oval(Some(r))]).collect();
        l.extend(md_table(&["Priority", "Rule", "Domain", "Class", "Title", "Status", "Reason", "Oracle vectors", "Oracle files", "Rust location", "Issue", "Model correction"], &rows));
    }
    l.push(String::new());
    l.push("## Lead notes".to_string());
    l.push(String::new());
    let notes = notes_text.replace("\r\n", "\n");
    let notes_trimmed = notes.trim();
    if !notes_trimmed.is_empty() {
        l.push("<!-- begin handoff-notes.md -->".to_string());
        l.push(notes_trimmed.to_string());
        l.push("<!-- end handoff-notes.md -->".to_string());
    } else {
        l.push("_No lead notes yet. Create `verification/c4/conformance/handoff-notes.md` to add review notes, decisions and final priorities; `--write` embeds it here and `--check` verifies `handoff.md` matches regeneration._".to_string());
    }
    l.push(String::new());
    l.join("\n")
}

pub fn run_opts(repo_root: &Path, opts: &ReportOpts) -> u8 {
    let (report, md_text, handoff_text) = match build_and_render(repo_root, opts) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 2;
        }
    };
    let json_text = format!("{}\n", format_js_json(&report));
    let outputs = [
        (&opts.out_json, "conformance-report.json", &json_text),
        (&opts.out_md, "conformance-report.md", &md_text),
        (&opts.handoff, "handoff.md", &handoff_text),
    ];
    if opts.write {
        for (file, _, text) in &outputs {
            if let Some(parent) = file.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    eprintln!("ERROR: mkdir {}: {e}", parent.display());
                    return 2;
                }
            }
            if let Err(e) = fs::write(file, text) {
                eprintln!("ERROR: write {}: {e}", file.display());
                return 2;
            }
        }
        println!(
            "wrote {}",
            outputs.iter().map(|(f, _, _)| rel_display(repo_root, f)).collect::<Vec<_>>().join(", ")
        );
    } else {
        let mut drift = false;
        for (file, label, expected) in &outputs {
            if !file.exists() {
                drift = true;
                eprintln!("DRIFT: {label} missing; run `cargo run -q --locked -p l2-c4-conformance -- report --write`");
                continue;
            }
            match fs::read_to_string(file) {
                Ok(actual) => {
                    if &actual != *expected {
                        drift = true;
                        eprintln!("DRIFT: {label} is out of sync with mapping/adapter/existing/blocking/notes inputs; run `cargo run -q --locked -p l2-c4-conformance -- report --write`");
                    }
                }
                Err(e) => {
                    eprintln!("ERROR: cannot read {label}: {e}");
                    return 2;
                }
            }
        }
        if drift {
            return 1;
        }
    }
    let s = report.get_or_null("summary");
    let s_r = s.get_or_null("rules");
    let s_st = s_r.get_or_null("byStatus");
    let s_o = s.get_or_null("oracleVectors");
    let s_oc = s_o.get_or_null("coverage");
    let s_ou = s_o.get_or_null("union");
    let s_e = s.get_or_null("existingTests");
    let s_b = s.get_or_null("blocking");
    println!(
        "OK: conformance report: {} rules; {} with executor; status pass {} / fail {} / unsupported {} / not-executed {}; oracle vectors {} adapter-handled (incl. unsupported), {} adapter-supported ({}%) + {} existing-oracle ({}%); union {}..{}/{} ({}..{}%); existing tests {}/{} pass; blocking {}{}",
        u64_or_zero(s_r.get("total")),
        u64_or_zero(s_r.get("executed")),
        u64_or_zero(s_st.get("pass")),
        u64_or_zero(s_st.get("fail")),
        u64_or_zero(s_st.get("unsupported")),
        u64_or_zero(s_st.get("not-executed")),
        u64_or_zero(s_o.get("adapterHandled")),
        u64_or_zero(s_o.get("adapterSupported")),
        s_oc.get_or_null("adapterVerdictPct").js_to_string(),
        u64_or_zero(s_o.get("executedByExistingOracleTests")),
        s_oc.get_or_null("existingOracleTestsPct").js_to_string(),
        u64_or_zero(s_ou.get("lowerBound")),
        u64_or_zero(s_ou.get("upperBound")),
        u64_or_zero(s_o.get("total")),
        s_oc.get_or_null("combinedLowerBoundPct").js_to_string(),
        s_oc.get_or_null("combinedUpperBoundPct").js_to_string(),
        u64_or_zero(s_e.get("pass")),
        u64_or_zero(s_e.get("tests")),
        s_b.get("status").and_then(OVal::as_str).unwrap_or(""),
        if s_b.get("configured").and_then(OVal::as_bool) == Some(true) {
            format!(" ({} rules)", u64_or_zero(s_b.get("rules")))
        } else {
            " (no rules configured)".to_string()
        },
    );
    let warnings = to_string_list(report.get("warnings"));
    if !warnings.is_empty() {
        println!("WARNINGS ({}):", warnings.len());
        for w in warnings {
            println!("  - {w}");
        }
    }
    let _ = f64_or_zero;
    0
}

pub fn run_default(repo_root: &Path, write: bool) -> u8 {
    run_opts(repo_root, &ReportOpts::defaults(repo_root, write))
}

pub fn cli(repo_root: &Path, args: &[String]) -> u8 {
    let mut opts = ReportOpts::defaults(repo_root, false);
    let mut write_flag = false;
    let mut check_flag = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let next_path = |idx: &mut usize| -> Result<PathBuf, u8> {
            let Some(v) = args.get(*idx + 1).filter(|s| !s.starts_with("--")) else {
                eprintln!("ERROR: {arg} needs a path");
                return Err(2);
            };
            *idx += 1;
            let cwd = std::env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
            Ok(if Path::new(v).is_absolute() { PathBuf::from(v) } else { cwd.join(v) })
        };
        match arg {
            "--write" => write_flag = true,
            "--check" => check_flag = true,
            "--help" | "-h" => {
                println!("Usage: l2-c4-conformance report --write|--check [--mapping <file>] [--adapter-results <file>] [--existing-test-results <file>] [--blocking-rules <file>] [--runtime-wiring <file>] [--out-json <file>] [--out-md <file>] [--handoff <file>] [--handoff-notes <file>] [--reference-divergences <file>] [--divergence-crosswalk <file>] [--model-corrections <file>]");
                return 0;
            }
            "--mapping" => match next_path(&mut i) { Ok(p) => opts.mapping = p, Err(c) => return c },
            "--adapter-results" => match next_path(&mut i) { Ok(p) => opts.adapter_results = p, Err(c) => return c },
            "--existing-test-results" => match next_path(&mut i) { Ok(p) => opts.existing_test_results = p, Err(c) => return c },
            "--blocking-rules" => match next_path(&mut i) { Ok(p) => opts.blocking_rules = p, Err(c) => return c },
            "--runtime-wiring" => match next_path(&mut i) { Ok(p) => opts.runtime_wiring = p, Err(c) => return c },
            "--out-json" => match next_path(&mut i) { Ok(p) => opts.out_json = p, Err(c) => return c },
            "--out-md" => match next_path(&mut i) { Ok(p) => opts.out_md = p, Err(c) => return c },
            "--handoff" => match next_path(&mut i) { Ok(p) => opts.handoff = p, Err(c) => return c },
            "--handoff-notes" => match next_path(&mut i) { Ok(p) => opts.handoff_notes = p, Err(c) => return c },
            "--reference-divergences" => match next_path(&mut i) { Ok(p) => opts.reference_divergences = p, Err(c) => return c },
            "--divergence-crosswalk" => match next_path(&mut i) { Ok(p) => opts.divergence_crosswalk = p, Err(c) => return c },
            "--model-corrections" => match next_path(&mut i) { Ok(p) => opts.model_corrections = p, Err(c) => return c },
            other => {
                eprintln!("ERROR: unknown argument: {other}");
                return 2;
            }
        }
        i += 1;
    }
    if write_flag && check_flag {
        eprintln!("ERROR: --write and --check are mutually exclusive");
        return 2;
    }
    opts.write = write_flag;
    run_opts(repo_root, &opts)
}
