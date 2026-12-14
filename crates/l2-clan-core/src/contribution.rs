//! Pure clan dues, generosity, voluntary top-ups, and target investment math.

use crate::{clamp01, finite_or};

#[inline]
fn trait_val(v: Option<f64>) -> f64 {
    match v {
        Some(raw) => clamp01(raw),
        None => 0.5,
    }
}

/// Scaled Adena requirement for clan level-up (levels 0 -> 1 and 1 -> 2).
pub fn scaled_adena_requirement(
    level: f64,
    level_one_base: f64,
    level_two_base: f64,
    adena_rate: f64,
    exponent: f64,
) -> f64 {
    let base = if level <= 0.0 {
        level_one_base
    } else {
        level_two_base
    };
    let rate = finite_or(adena_rate, 1.0).max(0.01);
    let exp = finite_or(exponent, 0.0).max(0.0);
    let scaled = (finite_or(base, 0.0).max(0.0) * rate.powf(exp)).ceil();
    scaled.max(1.0)
}

/// Generosity-driven give factor: `0` at mean `<= 0.4`, `1` at `>= 0.7`.
pub fn give_factor(empathy: Option<f64>, commitment: Option<f64>, sociability: Option<f64>) -> f64 {
    let generosity = (trait_val(empathy) + trait_val(commitment) + trait_val(sociability)) / 3.0;
    clamp01((generosity - 0.4) / 0.3)
}

/// Share of market price a member asks from the clan for a spare item (`0` = gift).
pub fn asked_share(empathy: Option<f64>, commitment: Option<f64>, sociability: Option<f64>) -> f64 {
    1.0 - give_factor(empathy, commitment, sociability)
}

/// Clan dues rate on new earnings: `10%` base + up to `20%` by members' mean ambition.
pub fn dues_rate(ambitions: &[Option<f64>]) -> f64 {
    let ambition = if ambitions.is_empty() {
        0.5
    } else {
        let sum: f64 = ambitions.iter().map(|&a| trait_val(a)).sum();
        sum / (ambitions.len() as f64)
    };
    0.10 + 0.20 * clamp01((ambition - 0.55) / 0.30)
}

/// Effective member contribution rate: clan dues + voluntary top-up (paused while buying own gear),
/// capped at `max_fraction`.
pub fn member_rate(
    clan_rate: f64,
    empathy: Option<f64>,
    commitment: Option<f64>,
    sociability: Option<f64>,
    buying_own_gear: bool,
    max_fraction: f64,
) -> f64 {
    let cap = finite_or(max_fraction, 0.35);
    let top_up = if buying_own_gear {
        0.0
    } else {
        0.15 * give_factor(empathy, commitment, sociability)
    };
    crate::js_min(cap, clan_rate + top_up)
}

/// One-off savings investment fraction toward the clan's active target.
pub fn invest_fraction(
    commitment: Option<f64>,
    ambition: Option<f64>,
    buying_own_gear: bool,
    max_fraction: f64,
) -> f64 {
    if buying_own_gear {
        return 0.0;
    }
    let cap = finite_or(max_fraction, 0.35);
    cap * (trait_val(commitment) + trait_val(ambition)) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contribution_rates_match_policy() {
        assert_eq!(scaled_adena_requirement(0.0, 650_000.0, 2_500_000.0, 10.0, 0.0), 650_000.0);
        let scaled = scaled_adena_requirement(0.0, 650_000.0, 2_500_000.0, 10.0, 0.59);
        assert!(scaled > 650_000.0 && scaled < 6_500_000.0);

        assert!((dues_rate(&[Some(0.85), Some(0.85)]) - 0.30).abs() < 1e-12);
        assert!((dues_rate(&[Some(0.5)]) - 0.10).abs() < 1e-12);
        assert!((member_rate(0.30, Some(0.9), Some(0.9), Some(0.9), false, 0.35) - 0.35).abs() < 1e-12);
        assert!((member_rate(0.10, Some(0.9), Some(0.9), Some(0.9), true, 0.35) - 0.10).abs() < 1e-12);
        assert!((invest_fraction(Some(0.6), Some(0.8), false, 0.35) - 0.245).abs() < 1e-12);
        assert_eq!(invest_fraction(Some(0.6), Some(0.8), true, 0.35), 0.0);
    }
}
