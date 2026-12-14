#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot policies.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! main and worker threads.

pub mod compact_bytes;
pub mod equip_compat;
pub mod gear_hints;
pub mod name_gen;
pub mod price_decision;
pub mod spot_risk;

/// JS-compatible `Math.max(a, b)` that propagates `NaN` and preserves `+0.0 > -0.0`.
#[inline]
pub(crate) fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() || b.is_sign_positive() {
            0.0
        } else {
            -0.0
        }
    } else if a > b {
        a
    } else {
        b
    }
}

/// JS-compatible `Math.min(a, b)` that propagates `NaN` and preserves `-0.0 < +0.0`.
#[inline]
pub(crate) fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else if a < b {
        a
    } else {
        b
    }
}

/// Strict total order descending for JS floats (`-0.0 == +0.0`, `NaN` ordered last).
#[inline]
pub(crate) fn f64_cmp_desc(a: f64, b: f64) -> std::cmp::Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        (false, false) => {
            let na = if a == 0.0 { 0.0 } else { a };
            let nb = if b == 0.0 { 0.0 } else { b };
            nb.total_cmp(&na)
        }
    }
}
