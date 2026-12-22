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
