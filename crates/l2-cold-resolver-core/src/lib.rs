#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo cold simulation resolution,
//! simulation kernel scheduling, cold seeding/governance, raid/party lifecycle,
//! and clan core service policies.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use std::cmp::Ordering;

pub mod bg_resolver_core;
pub mod clan_core_services;
pub mod cold_seeder_gov;
pub mod cold_sim_kernel;
pub mod hot_raid_lifecycle;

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

/// Strict total order for `f64` ascending (`-0.0 == +0.0`, `NaN` sorts last).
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

/// Strict total order for `f64` descending (`-0.0 == +0.0`, `NaN` sorts last).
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

/// Exact JS `Math.max` / `Math.min` (propagates NaN, `+0.0 > -0.0`).
#[inline]
pub fn js_max(a: f64, b: f64) -> f64 {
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

#[inline]
pub fn js_min(a: f64, b: f64) -> f64 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_js_min_max_signed_zero_and_nan() {
        let p_max = js_max(-0.0, 0.0);
        assert_eq!(p_max, 0.0);
        assert!(p_max.is_sign_positive());
        assert!(js_max(0.0, -0.0).is_sign_positive());
        assert!(js_max(-0.0, -0.0).is_sign_negative());

        let n_min = js_min(0.0, -0.0);
        assert_eq!(n_min, 0.0);
        assert!(n_min.is_sign_negative());
        assert!(js_min(-0.0, 0.0).is_sign_negative());
        assert!(js_min(0.0, 0.0).is_sign_positive());

        assert!(js_max(f64::NAN, 1.0).is_nan());
        assert!(js_min(1.0, f64::NAN).is_nan());
    }
}
