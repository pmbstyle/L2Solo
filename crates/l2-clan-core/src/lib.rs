#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for L2Solo clan systems.
//!
//! No default dependencies, optional snapshot serialization, deterministic across
//! main and worker threads.

pub mod alliance;
pub mod ambition;
pub mod clan_hall;
pub mod clan_rules_ext;
pub mod contracts_config;
pub mod contribution;
pub mod crest_dds;
pub mod equipment;
pub mod goal;
pub mod lifecycle;
pub mod player_orders;
pub mod raid_failure;
pub mod raid_ops;
pub mod raid_policy;
pub mod residence;
pub mod roster_demand;
pub mod rules;
pub mod simulation;
pub mod social;
pub mod strategy_equip;
pub mod war;

pub use clan_hall::{
    clan_hall_deco_by_id, clan_hall_deco_by_name, clan_hall_deco_for_function, ClanHallDecoDef,
    ClanHallDecoKind, CLAN_HALL_DECOS,
};
pub use crest_dds::bmp_to_dxt1_dds;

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

/// JS-compatible `Math.max(min, Math.min(max, n))`.
#[inline]
pub(crate) fn js_clamp(n: f64, min: f64, max: f64) -> f64 {
    js_max(min, js_min(max, n))
}

/// Normalizes a finite number or falls back to `fallback`.
#[inline]
pub(crate) fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// Clamps a finite number into `[0.0, 1.0]`, treating non-finite as `0.0`.
#[inline]
pub(crate) fn clamp01(v: f64) -> f64 {
    js_clamp(finite_or(v, 0.0), 0.0, 1.0)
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

/// Returns `true` iff `v` is an exact JS safe integer (`|v| <= 2^53 - 1`).
#[inline]
pub(crate) fn is_safe_integer(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0
}

/// Exact ECMAScript `Math.round(x)` (ties toward `+Infinity`, exact at `0.5 - ulp` and `|x| >= 2^52`).
#[inline]
pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let t = x.trunc();
    let frac = x - t;
    if x > 0.0 {
        if frac >= 0.5 {
            t + 1.0
        } else {
            t
        }
    } else if frac < -0.5 {
        t - 1.0
    } else if t == 0.0 {
        -0.0
    } else {
        t
    }
}
