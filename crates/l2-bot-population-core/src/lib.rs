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

/// Exact JS `Math.max` / `Math.min` (propagates NaN and preserves signed zero).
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
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else if a <= b {
        a
    } else {
        b
    }
}

/// Exact JS `Number(str)` parsing (`""` -> `0.0`, `"Infinity"`/`"+Infinity"`/`"-Infinity"`,
/// rejects Rust's lowercase `"inf"`/`"infinity"`/`"nan"`, invalid -> `NaN`).
pub fn js_str_to_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if t.eq_ignore_ascii_case("inf")
        || t.eq_ignore_ascii_case("+inf")
        || t.eq_ignore_ascii_case("-inf")
        || t.eq_ignore_ascii_case("infinity")
        || t.eq_ignore_ascii_case("+infinity")
        || t.eq_ignore_ascii_case("-infinity")
        || t.eq_ignore_ascii_case("nan")
    {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// Formats `f64` matching JS `String(n)` for integers, `-0`, `NaN`, and `±Infinity`.
#[inline]
pub fn format_js_number(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v == 0.0 {
        "0".to_string()
    } else if v == f64::INFINITY {
        "Infinity".to_string()
    } else if v == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if v.is_finite() && v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0 {
        format!("{}", v as i64)
    } else {
        v.to_string()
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
    fn js_max_min_preserve_signed_zero_and_nan() {
        let p0 = js_max(-0.0, 0.0);
        assert_eq!(p0, 0.0);
        assert!(p0.is_sign_positive());
        assert!(js_max(0.0, -0.0).is_sign_positive());
        assert!(js_max(-0.0, -0.0).is_sign_negative());
        assert!(js_max(f64::NAN, 1.0).is_nan());

        let n0 = js_min(0.0, -0.0);
        assert_eq!(n0, 0.0);
        assert!(n0.is_sign_negative());
        assert!(js_min(-0.0, 0.0).is_sign_negative());
        assert!(js_min(0.0, 0.0).is_sign_positive());
        assert!(js_min(1.0, f64::NAN).is_nan());
    }

    #[test]
    fn js_str_to_number_and_format_match_js_semantics() {
        assert_eq!(js_str_to_number(""), 0.0);
        assert_eq!(js_str_to_number("  "), 0.0);
        assert_eq!(js_str_to_number(" 42.5 "), 42.5);
        assert_eq!(js_str_to_number("Infinity"), f64::INFINITY);
        assert_eq!(js_str_to_number("+Infinity"), f64::INFINITY);
        assert_eq!(js_str_to_number("-Infinity"), f64::NEG_INFINITY);
        assert!(js_str_to_number("inf").is_nan());
        assert!(js_str_to_number("-inf").is_nan());
        assert!(js_str_to_number("infinity").is_nan());
        assert!(js_str_to_number("nan").is_nan());
        assert!(js_str_to_number("NaN").is_nan());

        assert_eq!(format_js_number(-0.0), "0");
        assert_eq!(format_js_number(f64::INFINITY), "Infinity");
        assert_eq!(format_js_number(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(format_js_number(f64::NAN), "NaN");
        assert_eq!(format_js_number(42.0), "42");
    }
}
