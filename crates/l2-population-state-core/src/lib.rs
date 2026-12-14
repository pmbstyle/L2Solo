#![forbid(unsafe_code)]
//! Pure-safe domain kernels for Track 1 Clan Services (`src/GameServer/Clan/**`).
//! Zero external dependencies, zero `napi` dependencies, zero global mutable state.

pub mod bot_life_state_core;
pub mod clan_action_goal;
pub mod clan_equip_order;
pub mod clan_party_sim;
pub mod cold_occupation_cache;
pub mod party_status_retention;
pub mod population_service_core;

#[inline]
pub fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == 0.0 && b == 0.0 {
        return if a.is_sign_positive() || b.is_sign_positive() {
            0.0
        } else {
            -0.0
        };
    }
    if a > b { a } else { b }
}

#[inline]
pub fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a == 0.0 && b == 0.0 {
        return if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    if a < b { a } else { b }
}

#[inline]
pub fn num_or(v: f64, fallback: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        fallback
    } else {
        v
    }
}

#[inline]
pub fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
pub fn f64_cmp_asc(a: f64, b: f64) -> std::cmp::Ordering {
    match a.partial_cmp(&b) {
        Some(ord) => ord,
        None => std::cmp::Ordering::Equal,
    }
}

#[inline]
pub fn f64_cmp_desc(a: f64, b: f64) -> std::cmp::Ordering {
    match b.partial_cmp(&a) {
        Some(ord) => ord,
        None => std::cmp::Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_min_max_signed_zero_and_nan() {
        assert!(js_max(-0.0, 0.0).is_sign_positive());
        assert!(js_max(0.0, -0.0).is_sign_positive());
        assert!(js_max(-0.0, -0.0).is_sign_negative());
        assert!(js_min(0.0, -0.0).is_sign_negative());
        assert!(js_min(-0.0, 0.0).is_sign_negative());
        assert!(js_min(0.0, 0.0).is_sign_positive());
        assert!(js_max(f64::NAN, 1.0).is_nan());
        assert!(js_min(1.0, f64::NAN).is_nan());
    }
}
