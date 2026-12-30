#![forbid(unsafe_code)]

//! Chronicle 4 karma rules matching the pre-cutover `Karma.js` reference:
//! PK-kill karma growth and the EXP-driven karma wash shared by death
//! penalties and EXP gains.

/// Re-exported from the shared PvP rule source (`l2_c4_rules_core::pvp`).
pub const PK_KILL_MIN_KARMA: i32 = l2_c4_rules_core::pvp::PK_KILL_MIN_KARMA;
/// Re-exported from the shared PvP rule source (`l2_c4_rules_core::pvp`).
pub const PK_KILL_MAX_KARMA: i32 = l2_c4_rules_core::pvp::PK_KILL_MAX_KARMA;
/// Legacy flat divider constant retained for config-default compatibility;
/// Chronicle 4 karma wash scales by level using [`KARMA_INCREASE_BY_LEVEL`].
pub const KARMA_XP_DIVIDER: i64 = 260;

/// Chronicle 4 karma-per-EXP factor by character level (levels 1..=80;
/// index 0 mirrors level 1).
pub const KARMA_INCREASE_BY_LEVEL: [f64; 81] = [
    0.772184315,
    0.772184315,
    2.069377971,
    2.315085083,
    2.467800843,
    2.514219611,
    2.510075822,
    2.532083418,
    2.473028945,
    2.377178509,
    2.285526643,
    2.654635163,
    2.963434737,
    3.266100461,
    3.561112664,
    3.847320291,
    4.123878064,
    4.390194136,
    4.645886341,
    4.890745518,
    5.124704707,
    6.97914069,
    7.270620642,
    7.548951721,
    7.81438302,
    8.067235867,
    8.307889422,
    8.536768399,
    8.754332624,
    8.961068152,
    9.157479758,
    11.41901707,
    11.64989746,
    11.87007991,
    12.08015809,
    12.28072687,
    12.47237891,
    12.65570177,
    12.83127553,
    12.99967093,
    13.16144786,
    15.6563607,
    15.84513182,
    16.02782135,
    16.20501182,
    16.37727218,
    16.54515749,
    16.70920885,
    16.86995336,
    17.02790439,
    17.18356182,
    19.85792061,
    20.04235517,
    20.22556446,
    20.40806338,
    20.59035551,
    20.77293378,
    20.95628115,
    21.1408714,
    21.3271699,
    21.51563446,
    24.3895427,
    24.61486587,
    24.84389213,
    25.07711247,
    25.31501442,
    25.55808296,
    25.80680152,
    26.06165297,
    26.32312062,
    26.59168923,
    26.86784604,
    27.15208178,
    27.44489172,
    27.74677676,
    28.05824444,
    28.37981005,
    28.71199773,
    29.05534154,
    29.41038662,
    29.77769028,
];

/// Returns the Chronicle 4 karma-per-EXP factor for `level` clamped to `1..=80`.
#[inline]
pub fn karma_increase_for_level(level: i32) -> f64 {
    KARMA_INCREASE_BY_LEVEL[level.clamp(1, 80) as usize]
}

/// `Karma.pkKillKarma`: delegates to the single shared PvP rule source
/// (`l2_c4_rules_core::pvp::pk_kill_karma`), which owns the PK-kill formula.
#[inline]
pub fn pk_kill_karma(actor_pk: i32, actor_level: i32, victim_level: i32) -> i32 {
    l2_c4_rules_core::pvp::pk_kill_karma(actor_pk, actor_level, victim_level)
}

/// Chronicle 4 karma wash for an EXP amount at `level` before capping by held karma:
/// `max(0, floor((|exp| / KARMA_INCREASE_BY_LEVEL[clamp(level, 1, 80)]) / 15.0))`.
#[inline]
pub fn karma_wash_for_experience(exp: i64, level: i32) -> i32 {
    let magnitude = exp.unsigned_abs() as f64;
    let divisor = karma_increase_for_level(level);
    let wash = ((magnitude / divisor) / 15.0).floor();
    if !wash.is_finite() || wash <= 0.0 {
        0
    } else {
        wash.min(f64::from(i32::MAX)) as i32
    }
}

/// Canonical Chronicle 4 EXP karma wash without `i32::MAX` truncation.
#[inline]
pub fn c4_karma_wash_for_experience(exp: i64, level: i32) -> i64 {
    let magnitude = exp.unsigned_abs() as f64;
    let divisor = karma_increase_for_level(level);
    let wash = ((magnitude / divisor) / 15.0).floor();
    if !wash.is_finite() || wash <= 0.0 {
        0
    } else if wash >= (i64::MAX as f64) {
        i64::MAX
    } else {
        wash as i64
    }
}

/// `Karma.karmaLostForExperience`: the karma an EXP amount actually washes at
/// `level`, capped by the current karma. Karma never goes negative.
#[inline]
pub fn karma_lost_for_experience(karma: i32, exp: i64, level: i32) -> i32 {
    let held = karma.max(0);
    if held == 0 {
        return 0;
    }
    held.min(karma_wash_for_experience(exp, level))
}

/// `DeathExperience.karmaLost`: the EXP a death takes washes karma exactly as
/// gained EXP does (`karma_lost_for_experience`), except inside a PvP zone where
/// the wash is suppressed.
#[inline]
pub fn death_karma_wash(karma: i32, exp_lost: i64, level: i32, pvp_zone: bool) -> i32 {
    if pvp_zone {
        0
    } else {
        karma_lost_for_experience(karma, exp_lost, level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pk_kill_karma_matches_js_rule() {
        assert_eq!(pk_kill_karma(0, 10, 10), 240);
        assert_eq!(pk_kill_karma(1, 10, 10), 360);
        assert_eq!(pk_kill_karma(2, 10, 10), 480);
        assert_eq!(pk_kill_karma(3, 10, 10), 600);
        assert_eq!(pk_kill_karma(4, 10, 10), 720);
        assert_eq!(pk_kill_karma(5, 10, 10), 840);
        // Level ratio does not alter C4 PK-kill karma.
        assert_eq!(pk_kill_karma(0, 50, 10), 240);
        assert_eq!(pk_kill_karma(0, 50, 60), 240);
        assert_eq!(pk_kill_karma(0, 1, 60), 240);
        // Curve inflection at post-kill PK 100 and cap at 14_400 from PK 179+.
        assert_eq!(pk_kill_karma(98, 40, 40), 12_000);
        assert_eq!(pk_kill_karma(99, 40, 40), 12_030);
        assert_eq!(pk_kill_karma(178, 40, 40), 14_400);
        assert_eq!(pk_kill_karma(179, 78, 1), 14_400);
        // Negative PK never earns less than the base minimum.
        assert_eq!(pk_kill_karma(-3, 10, 10), 240);
    }

    #[test]
    fn karma_wash_and_lost_match_js_rule() {
        assert_eq!(karma_wash_for_experience(0, 1), 0);
        // lv 1: floor(10_000 / 0.772184315 / 15) = 863
        assert_eq!(karma_wash_for_experience(10_000, 1), 863);
        // lv clamping below 1 and above 80.
        assert_eq!(karma_wash_for_experience(10_000, 0), 863);
        assert_eq!(
            karma_wash_for_experience(10_000, 99),
            karma_wash_for_experience(10_000, 80)
        );
        // lv 40: floor(10_000 / 13.16144786 / 15) = 50
        assert_eq!(karma_wash_for_experience(10_000, 40), 50);
        // lv 80: floor(10_000 / 29.77769028 / 15) = 22
        assert_eq!(karma_wash_for_experience(10_000, 80), 22);
        // Monotonic decrease as level increases for the same EXP.
        assert!(karma_wash_for_experience(10_000, 1) > karma_wash_for_experience(10_000, 40));
        assert!(karma_wash_for_experience(10_000, 40) > karma_wash_for_experience(10_000, 80));
        assert_eq!(karma_wash_for_experience(-10_000, 40), 50);
        assert_eq!(karma_wash_for_experience(i64::MIN, 1), i32::MAX);

        assert_eq!(karma_lost_for_experience(0, 10_000, 40), 0);
        assert_eq!(karma_lost_for_experience(-5, 10_000, 40), 0);
        assert_eq!(karma_lost_for_experience(500, 10_000, 40), 50);
        assert_eq!(karma_lost_for_experience(5, 10_000, 40), 5);
        assert_eq!(karma_lost_for_experience(500, 0, 40), 0);
    }

    #[test]
    fn death_karma_wash_suppresses_in_pvp_zone() {
        assert_eq!(death_karma_wash(500, 10_000, 40, false), 50);
        assert_eq!(death_karma_wash(5, 10_000, 40, false), 5);
        assert_eq!(death_karma_wash(0, 10_000, 40, false), 0);
        assert_eq!(death_karma_wash(500, 0, 40, false), 0);
        assert_eq!(death_karma_wash(500, 10_000, 40, true), 0);
    }

    #[test]
    fn c4_karma_wash_preserves_values_above_i32_max() {
        assert_eq!(c4_karma_wash_for_experience(1_000_000_000_000, 40), 5_065_298_846);
        assert_eq!(c4_karma_wash_for_experience(-1_000_000_000_000, 40), 5_065_298_846);
        assert_eq!(c4_karma_wash_for_experience(100, 80), 0);
        assert_eq!(
            c4_karma_wash_for_experience(i64::MIN, 1),
            (((i64::MIN.unsigned_abs() as f64) / KARMA_INCREASE_BY_LEVEL[1]) / 15.0).floor() as i64
        );
    }
}
