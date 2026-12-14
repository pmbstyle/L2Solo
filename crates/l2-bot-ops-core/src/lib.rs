#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot operational policies and static catalogs.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! main and worker threads.

pub mod bot_roles;
pub mod inference_budget;
pub mod leveling_routes;
pub mod merchant_stores;
pub mod shop_places;
pub mod speech_templates;
pub mod town_nav;

/// JS-compatible `Math.max(a, b)` that propagates `NaN` and preserves `+0.0 > -0.0`.
#[allow(dead_code)]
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
#[allow(dead_code)]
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

/// JS-compatible `Math.max(min, Math.min(max, n))`.
#[allow(dead_code)]
#[inline]
pub(crate) fn js_clamp(n: f64, min: f64, max: f64) -> f64 {
    js_max(min, js_min(max, n))
}

/// Normalizes a finite number or falls back to `fallback`.
#[allow(dead_code)]
#[inline]
pub(crate) fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Canonical `u64` hash key matching JS SameValueZero (`-0.0 == +0.0`, canonical `NaN`).
#[allow(dead_code)]
#[inline]
pub(crate) fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

/// Strict total order ascending for JS floats (`-0.0 == +0.0`, `NaN` ordered last).
#[allow(dead_code)]
#[inline]
pub(crate) fn f64_cmp_asc(a: f64, b: f64) -> std::cmp::Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        (false, false) => {
            let na = if a == 0.0 { 0.0 } else { a };
            let nb = if b == 0.0 { 0.0 } else { b };
            na.total_cmp(&nb)
        }
    }
}

/// Strict total order descending for JS floats (`-0.0 == +0.0`, `NaN` ordered last).
#[allow(dead_code)]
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
