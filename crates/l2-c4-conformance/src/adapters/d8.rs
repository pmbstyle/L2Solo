#![forbid(unsafe_code)]
//! Conformance adapters for this domain slice.

use crate::{AdapterFn, Outcome};

/// Resolve an adapter for a rule id in this domain (return None when the
/// rule is handled by another domain module or has no executable adapter).
pub fn adapter(_rule: &str) -> Option<AdapterFn> {
    None
}

#[allow(dead_code)]
fn template(vector: &serde_json::Value) -> Outcome {
    let _ = vector;
    Outcome::Unsupported("not implemented".to_string())
}
