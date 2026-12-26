#![forbid(unsafe_code)]
#![allow(unused_crate_dependencies)]
//! Shared framework for the C4 conformance harness.
//!
//! The harness is read-only with respect to the Rust runtime: it only calls
//! existing pure functions and compares their outputs with committed oracle
//! vectors. Every adapter has the signature `fn(&Value) -> Outcome`, receives
//! the full oracle vector (id, ruleId, inputs, expected, provenance) and must
//! never recompute expected values from Rust.

use serde_json::Value;

pub mod adapters;
pub mod json_util;
pub mod mapping;
pub mod report;
pub mod runner;
pub mod runtime_wiring;

/// Result of executing one oracle vector against Rust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
    Unsupported(String),
}

pub type AdapterFn = fn(&Value) -> Outcome;

/// Relative tolerance used for f64 comparisons (same 1e-9 convention as the
/// oracle-vector generator/semantic check).
pub const F64_REL_TOL: f64 = 1e-9;

/// Collect comparison differences and turn them into an Outcome.
pub fn finish(diffs: Vec<String>) -> Outcome {
    if diffs.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(diffs.join("; "))
    }
}

pub fn cmp_i(label: &str, expected: i64, actual: i64, diffs: &mut Vec<String>) {
    if expected != actual {
        diffs.push(format!("{label}: expected {expected}, actual {actual}"));
    }
}

pub fn cmp_u(label: &str, expected: u64, actual: u64, diffs: &mut Vec<String>) {
    if expected != actual {
        diffs.push(format!("{label}: expected {expected}, actual {actual}"));
    }
}

pub fn cmp_b(label: &str, expected: bool, actual: bool, diffs: &mut Vec<String>) {
    if expected != actual {
        diffs.push(format!("{label}: expected {expected}, actual {actual}"));
    }
}

pub fn cmp_s(label: &str, expected: &str, actual: &str, diffs: &mut Vec<String>) {
    if expected != actual {
        diffs.push(format!("{label}: expected {expected:?}, actual {actual:?}"));
    }
}

pub fn cmp_f(label: &str, expected: f64, actual: f64, diffs: &mut Vec<String>) {
    let scale = expected.abs().max(1.0);
    if (expected - actual).abs() > F64_REL_TOL * scale || expected.is_nan() != actual.is_nan() {
        diffs.push(format!("{label}: expected {expected}, actual {actual}"));
    }
}

/// Best-effort extractors: return None when a vector uses a shape the adapter
/// does not support, so callers can report `Unsupported` instead of panicking.
pub fn obj<'a>(v: &'a Value, key: &str) -> Option<&'a serde_json::Map<String, Value>> {
    v.get(key).and_then(Value::as_object)
}

pub fn arr<'a>(v: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    v.get(key).and_then(Value::as_array)
}

pub fn as_i64(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
}

pub fn as_u64(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| as_i64(v).filter(|i| *i >= 0).map(|i| i as u64))
}

pub fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_i64().map(|i| i as f64))
}

pub fn i(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(as_i64)
}

pub fn u(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(as_u64)
}

pub fn f(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(as_f64)
}

pub fn b(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

pub fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub fn opt_i(v: &Value, key: &str) -> Option<Option<i64>> {
    match v.get(key) {
        None => Some(None),
        Some(Value::Null) => Some(None),
        Some(x) => as_i64(x).map(Some),
    }
}

pub fn opt_s<'a>(v: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match v.get(key) {
        None => Some(None),
        Some(Value::Null) => Some(None),
        Some(x) => x.as_str().map(Some),
    }
}

/// Candidate repository roots, preferring `CARGO_MANIFEST_DIR/../..` before `cwd`.
pub fn repo_roots() -> Vec<std::path::PathBuf> {
    let mut roots = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")];
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    roots
}

/// First candidate root containing a `data/` directory.
pub fn repo_root() -> Result<std::path::PathBuf, String> {
    for root in repo_roots() {
        if root.join("data").is_dir() {
            return Ok(std::fs::canonicalize(&root).unwrap_or(root));
        }
    }
    Err("repository root containing data/ not found".to_string())
}

/// Read UTF-8 text from a repository-relative path, reporting the underlying error.
pub fn read_repo_text(rel: &str) -> Result<String, String> {
    let root = repo_root()?;
    let path = root.join(rel);
    std::fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))
}

/// Read and parse JSON from a repository-relative path, reporting I/O and parse errors.
pub fn read_repo_json(rel: &str) -> Result<Value, String> {
    let text = read_repo_text(rel)?;
    serde_json::from_str(&text).map_err(|err| format!("parse {rel}: {err}"))
}

/// Summary counts returned by running oracle-vector adapters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdapterSummary {
    pub rules: u64,
    pub vectors: u64,
    pub executed: u64,
    pub supported: u64,
    pub pass: u64,
    pub fail: u64,
    pub unsupported: u64,
}

#[derive(Default)]
struct RuleStats {
    vectors: u64,
    executed: u64,
    pass: u64,
    fail: u64,
    unsupported: u64,
}

impl RuleStats {
    fn supported(&self) -> u64 {
        self.pass + self.fail
    }
}

fn collect_vector_files(vectors_dir: &std::path::Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(vectors_dir)
        .map_err(|err| format!("cannot read vectors dir {}: {err}", vectors_dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    Ok(files)
}

/// Returns the `--list-supported` JSON payload for all registered adapters matching `vectors_dir`.
pub fn list_supported_json(vectors_dir: &std::path::Path) -> Result<String, String> {
    let files = collect_vector_files(vectors_dir)?;
    let mut supported_rules: Vec<String> = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("read {}: {err}", path.display()))?;
        let doc: Value = serde_json::from_str(&text)
            .map_err(|err| format!("parse {}: {err}", path.display()))?;
        let Some(vectors) = doc.get("vectors").and_then(Value::as_array) else {
            continue;
        };
        for vector in vectors {
            let rule = vector
                .get("ruleId")
                .and_then(Value::as_str)
                .unwrap_or("<missing>")
                .to_string();
            if adapters::adapter_for(&rule).is_none() {
                continue;
            }
            if !supported_rules.contains(&rule) {
                supported_rules.push(rule);
            }
        }
    }
    let payload = serde_json::json!({
        "schemaVersion": 1,
        "tool": "l2-c4-conformance",
        "rules": supported_rules,
    });
    serde_json::to_string_pretty(&payload).map_err(|err| format!("serialize: {err}"))
}

/// Executes oracle vectors against registered adapters and returns `(json, summary)`.
pub fn run_adapters(
    vectors_dir: &std::path::Path,
    only_rule: Option<&str>,
) -> Result<(String, AdapterSummary), String> {
    let files = collect_vector_files(vectors_dir)?;
    let mut per_rule: std::collections::BTreeMap<String, RuleStats> =
        std::collections::BTreeMap::new();
    let mut failures: Vec<Value> = Vec::new();
    let mut unsupported: Vec<Value> = Vec::new();
    let mut file_count = 0u64;

    for path in &files {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("read {}: {err}", path.display()))?;
        let doc: Value = serde_json::from_str(&text)
            .map_err(|err| format!("parse {}: {err}", path.display()))?;
        let Some(vectors) = doc.get("vectors").and_then(Value::as_array) else {
            continue;
        };
        file_count += 1;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<unknown>")
            .to_string();
        for vector in vectors {
            let rule = vector
                .get("ruleId")
                .and_then(Value::as_str)
                .unwrap_or("<missing>")
                .to_string();
            let vector_id = vector
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("<missing>")
                .to_string();
            let stats = per_rule.entry(rule.clone()).or_default();
            stats.vectors += 1;
            if let Some(filter) = only_rule {
                if filter != rule {
                    continue;
                }
            }
            let Some(adapter) = adapters::adapter_for(&rule) else {
                continue;
            };
            stats.executed += 1;
            match adapter(vector) {
                Outcome::Pass => stats.pass += 1,
                Outcome::Fail(message) => {
                    stats.fail += 1;
                    failures.push(serde_json::json!({
                        "ruleId": rule,
                        "vectorId": vector_id,
                        "file": file_name,
                        "message": message,
                        "inputs": vector.get("inputs").cloned().unwrap_or(Value::Null),
                        "expected": vector.get("expected").cloned().unwrap_or(Value::Null),
                    }));
                }
                Outcome::Unsupported(message) => {
                    stats.unsupported += 1;
                    unsupported.push(serde_json::json!({
                        "ruleId": rule,
                        "vectorId": vector_id,
                        "file": file_name,
                        "message": message,
                    }));
                }
            }
        }
    }

    let mut rules_json: Vec<Value> = Vec::new();
    let mut totals = RuleStats::default();
    for (rule, stats) in &per_rule {
        let mut row = serde_json::Map::new();
        row.insert("ruleId".into(), serde_json::json!(rule));
        row.insert("vectors".into(), serde_json::json!(stats.vectors));
        row.insert("executed".into(), serde_json::json!(stats.executed));
        row.insert("supported".into(), serde_json::json!(stats.supported()));
        row.insert("pass".into(), serde_json::json!(stats.pass));
        row.insert("fail".into(), serde_json::json!(stats.fail));
        row.insert("unsupported".into(), serde_json::json!(stats.unsupported));
        row.insert("hasAdapter".into(), serde_json::json!(adapters::adapter_for(rule).is_some()));
        rules_json.push(Value::Object(row));
        totals.vectors += stats.vectors;
        totals.executed += stats.executed;
        totals.pass += stats.pass;
        totals.fail += stats.fail;
        totals.unsupported += stats.unsupported;
    }
    let rules_with_adapter = rules_json
        .iter()
        .filter(|r| r.get("hasAdapter").and_then(Value::as_bool) == Some(true))
        .count();
    let rules_with_adapter_execution = rules_json
        .iter()
        .filter(|r| {
            r.get("hasAdapter").and_then(Value::as_bool) == Some(true)
                && r.get("supported").and_then(Value::as_u64).unwrap_or(0) > 0
        })
        .count();
    let payload = serde_json::json!({
        "schemaVersion": 1,
        "tool": "l2-c4-conformance",
        "vectorsDir": "verification/c4/oracle-vectors",
        "files": file_count,
        "totals": {
            "rules": per_rule.len(),
            "rulesWithAdapter": rules_with_adapter,
            "rulesWithAdapterExecution": rules_with_adapter_execution,
            "vectors": totals.vectors,
            "executed": totals.executed,
            "supported": totals.supported(),
            "pass": totals.pass,
            "fail": totals.fail,
            "unsupported": totals.unsupported,
        },
        "rules": rules_json,
        "failures": failures,
        "unsupported": unsupported,
    });
    let serialized = serde_json::to_string_pretty(&payload).map_err(|err| format!("serialize: {err}"))?;
    let summary = AdapterSummary {
        rules: per_rule.len() as u64,
        vectors: totals.vectors,
        executed: totals.executed,
        supported: totals.supported(),
        pass: totals.pass,
        fail: totals.fail,
        unsupported: totals.unsupported,
    };
    Ok((serialized, summary))
}

/// Runs adapters and writes JSON output to `out_path`.
pub fn run_adapters_to_file(
    vectors_dir: &std::path::Path,
    out_path: &std::path::Path,
    only_rule: Option<&str>,
    _strict: bool,
) -> Result<AdapterSummary, String> {
    let (serialized, summary) = run_adapters(vectors_dir, only_rule)?;
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_path, &serialized)
        .map_err(|err| format!("write {}: {err}", out_path.display()))?;
    Ok(summary)
}
