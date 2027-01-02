#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo bot party, raid, loot, PvP,
//! gear/potion, hunting efficiency, and tactics policies.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use std::cmp::Ordering;

pub mod bot_status_brain;
pub mod gear_potions;
pub mod hot_party_decision;
pub mod hot_tactics_pvp;
pub mod hunt_combat;
pub mod party_combat_pull;
pub mod party_loot_pvp;
pub mod party_rules;
pub mod pop_planning_ext;
pub mod stay;
pub mod pvp_threats;
pub mod raid_policy;
pub mod raid_safety_retreat;
pub mod support_revival;
pub mod tactics_utility;

/// Exact JavaScript `Math.round(x)` semantics: rounds half towards +infinity,
/// preserves `NaN` and infinities, avoids `(x + 0.5).floor()` drift at
/// `0.5 - ulp` and `|x| >= 2^52`.
#[inline]
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let t = x.trunc();
    let frac = x - t;
    if frac >= 0.5 {
        t + 1.0
    } else if frac < -0.5 {
        t - 1.0
    } else {
        t
    }
}

/// Strict total order for `f64` ascending (`NaN` sorts last).
#[inline]
pub fn f64_cmp_asc(a: f64, b: f64) -> Ordering {
    let a = if a == 0.0 { 0.0 } else { a };
    let b = if b == 0.0 { 0.0 } else { b };
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => a.total_cmp(&b),
    }
}

/// Strict total order for `f64` descending (`NaN` sorts last).
#[inline]
pub fn f64_cmp_desc(a: f64, b: f64) -> Ordering {
    let a = if a == 0.0 { 0.0 } else { a };
    let b = if b == 0.0 { 0.0 } else { b };
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => b.total_cmp(&a),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f64_cmp_normalizes_neg_zero_and_sorts_nan_last() {
        assert_eq!(f64_cmp_asc(-0.0, 0.0), Ordering::Equal);
        assert_eq!(f64_cmp_asc(0.0, -0.0), Ordering::Equal);
        assert_eq!(f64_cmp_desc(-0.0, 0.0), Ordering::Equal);
        assert_eq!(f64_cmp_desc(0.0, -0.0), Ordering::Equal);

        let mut asc = [(0.0, 2usize), (-0.0, 1usize), (f64::NAN, 0usize)];
        asc.sort_by(|a, b| f64_cmp_asc(a.0, b.0).then_with(|| a.1.cmp(&b.1)));
        assert_eq!(asc.iter().map(|x| x.1).collect::<Vec<_>>(), vec![1, 2, 0]);

        let mut desc = [(0.0, 2usize), (-0.0, 1usize), (f64::NAN, 0usize)];
        desc.sort_by(|a, b| f64_cmp_desc(a.0, b.0).then_with(|| a.1.cmp(&b.1)));
        assert_eq!(desc.iter().map(|x| x.1).collect::<Vec<_>>(), vec![1, 2, 0]);
    }
}
