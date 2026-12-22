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

/// Candidate repository roots (cwd and parent of `CARGO_MANIFEST_DIR`).
pub fn repo_roots() -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    roots.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    roots
}

/// First candidate root containing a `data/` directory.
pub fn repo_root() -> Option<std::path::PathBuf> {
    for root in repo_roots() {
        if root.join("data").is_dir() {
            return std::fs::canonicalize(&root).ok().or(Some(root));
        }
    }
    None
}

/// Read raw bytes from a repository-relative path without failing on cwd differences.
pub fn read_repo_bytes(rel: &str) -> Option<Vec<u8>> {
    for root in repo_roots() {
        let path = root.join(rel);
        if let Ok(bytes) = std::fs::read(&path) {
            return Some(bytes);
        }
    }
    None
}

/// Read UTF-8 text from a repository-relative path.
pub fn read_repo_text(rel: &str) -> Option<String> {
    for root in repo_roots() {
        let path = root.join(rel);
        if let Ok(text) = std::fs::read_to_string(&path) {
            return Some(text);
        }
    }
    None
}

/// Read and parse JSON from a repository-relative path.
pub fn read_repo_json(rel: &str) -> Option<Value> {
    let text = read_repo_text(rel)?;
    serde_json::from_str(&text).ok()
}

/// Pure safe-Rust FIPS 180-4 SHA-256 hex digest (zero external crates).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// Compare an expected JSON field against an actual JSON value with numeric tolerance.
pub fn check_json_field(expected: &Value, key: &str, actual: &Value, diffs: &mut Vec<String>) {
    match expected.get(key) {
        None => diffs.push(format!("{key}: missing in expected")),
        Some(exp) => check_json_value(key, exp, actual, diffs),
    }
}

/// Compare two JSON values (using `F64_REL_TOL` for numbers when integer equality differs).
pub fn check_json_value(label: &str, expected: &Value, actual: &Value, diffs: &mut Vec<String>) {
    if expected == actual {
        return;
    }
    match (expected, actual) {
        (Value::Number(en), Value::Number(an)) => {
            if let (Some(ef), Some(af)) = (en.as_f64(), an.as_f64()) {
                cmp_f(label, ef, af, diffs);
                return;
            }
            diffs.push(format!("{label}: expected {expected}, actual {actual}"));
        }
        (Value::Object(em), Value::Object(am)) => {
            for (k, ev) in em {
                match am.get(k) {
                    Some(av) => check_json_value(&format!("{label}.{k}"), ev, av, diffs),
                    None => diffs.push(format!("{label}.{k}: expected {ev}, actual missing")),
                }
            }
            for k in am.keys() {
                if !em.contains_key(k) {
                    diffs.push(format!("{label}.{k}: unexpected extra key {}", am[k]));
                }
            }
        }
        (Value::Array(ea), Value::Array(aa)) if ea.len() == aa.len() => {
            for (idx, (ev, av)) in ea.iter().zip(aa.iter()).enumerate() {
                check_json_value(&format!("{label}[{idx}]"), ev, av, diffs);
            }
        }
        _ => diffs.push(format!("{label}: expected {expected}, actual {actual}")),
    }
}
