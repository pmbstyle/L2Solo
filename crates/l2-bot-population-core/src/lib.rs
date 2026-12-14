#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot population, background party
//! resolution, cold economy planning, routing, raid search, and clan-party
//! policies.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use std::cmp::Ordering;

pub mod clan_brains_policy;
pub mod clan_party_rules;
pub mod cold_economy_ops;
pub mod cold_rewards_utils;
pub mod party_resolver;
pub mod pop_activation_occ;
pub mod pop_metrics_assembly;
pub mod pop_party_support;
pub mod raid_search_est;
pub mod route_spots_errands;

/// Exact JavaScript `Math.round(x)` semantics: rounds half towards +infinity,
/// preserves `NaN`, `-0.0`, and infinities, and avoids `(x + 0.5).floor()`
/// drift at `0.5 - 2^-54` and odd integers `>= 2^52`.
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    if x >= -0.5 && x < 0.0 {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// Strict total order for `f64` ascending (`NaN` sorts last).
#[inline]
pub fn f64_cmp_asc(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            let a = if a == 0.0 { 0.0 } else { a };
            let b = if b == 0.0 { 0.0 } else { b };
            a.total_cmp(&b)
        }
    }
}

/// Strict total order for `f64` descending (`NaN` sorts last).
#[inline]
pub fn f64_cmp_desc(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            let a = if a == 0.0 { 0.0 } else { a };
            let b = if b == 0.0 { 0.0 } else { b };
            b.total_cmp(&a)
        }
    }
}

/// Exact JS `Math.max` / `Math.min` (propagates NaN).
#[inline]
pub fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a >= b {
        a
    } else {
        b
    }
}

#[inline]
pub fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a <= b {
        a
    } else {
        b
    }
}

#[inline]
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    if x.is_nan() {
        f64::NAN
    } else if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}
