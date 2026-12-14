#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot travel, persona, party dialogue,
//! spot contest, and hunting-ground policies.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! main and worker threads.

pub mod cold_trip_safety;
pub mod party_dialogue;
pub mod persona_pk;
pub mod spot_contest;
pub mod spot_index_ground;
pub mod travel_ways;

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

/// JS-compatible `Math.round(x)` (ties toward `+Infinity`).
#[inline]
pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    if x < 0.0 && x >= -0.5 {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// Canonical `u64` hash key matching JS SameValueZero (`-0.0 == +0.0`, canonical `NaN`).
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

#[cfg(test)]
mod tests {
    use super::js_round;

    #[test]
    fn js_round_ieee754_edge_cases() {
        assert_eq!(js_round(0.49999999999999994), 0.0);
        let neg_half = js_round(-0.5);
        assert_eq!(neg_half, 0.0);
        assert!(neg_half.is_sign_negative());
        assert_eq!(js_round(-0.5000000000000001), -1.0);
        assert_eq!(js_round(4_503_599_627_370_497.0), 4_503_599_627_370_497.0);
        assert_eq!(js_round(4_503_599_627_370_495.5), 4_503_599_627_370_496.0);
        assert_eq!(js_round(-1.5), -1.0);
        assert!(js_round(f64::NAN).is_nan());
    }
}
