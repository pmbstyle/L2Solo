#![forbid(unsafe_code)]

//! Chronicle 4 karma rules matching the pre-cutover `Karma.js` reference:
//! PK-kill karma growth and the EXP-driven karma wash shared by death
//! penalties and EXP gains.

/// Re-exported from the shared PvP rule source (`l2_c4_rules_core::pvp`).
pub const PK_KILL_MIN_KARMA: i32 = l2_c4_rules_core::pvp::PK_KILL_MIN_KARMA;
/// Re-exported from the shared PvP rule source (`l2_c4_rules_core::pvp`).
pub const PK_KILL_MAX_KARMA: i32 = l2_c4_rules_core::pvp::PK_KILL_MAX_KARMA;
/// `Karma.XP_DIVIDER`: EXP washed per point of karma.
pub const KARMA_XP_DIVIDER: i64 = 260;

/// `Karma.pkKillKarma`: delegates to the single shared PvP rule source
/// (`l2_c4_rules_core::pvp::pk_kill_karma`), which owns the PK-kill formula.
#[inline]
pub fn pk_kill_karma(actor_pk: i32, actor_level: i32, victim_level: i32) -> i32 {
    l2_c4_rules_core::pvp::pk_kill_karma(actor_pk, actor_level, victim_level)
}

/// `Karma.karmaWashForExperience`: how much karma an EXP amount can wash,
/// before capping by the karma actually held: `max(0, floor(|exp| / 260))`.
#[inline]
pub fn karma_wash_for_experience(exp: i64) -> i32 {
    let magnitude = exp.unsigned_abs();
    let wash = magnitude / (KARMA_XP_DIVIDER as u64);
    wash.min(i32::MAX as u64) as i32
}

/// Canonical C4 v2.1 EXP karma wash without `i32::MAX` truncation.
#[inline]
pub fn c4_karma_wash_for_experience(exp: i64) -> i64 {
    let magnitude = exp.unsigned_abs();
    let wash = magnitude / (KARMA_XP_DIVIDER as u64);
    wash.min(i64::MAX as u64) as i64
}

/// `Karma.karmaLostForExperience`: the karma an EXP amount actually washes,
/// capped by the current karma. Karma never goes negative.
#[inline]
pub fn karma_lost_for_experience(karma: i32, exp: i64) -> i32 {
    let held = karma.max(0);
    if held == 0 {
        return 0;
    }
    held.min(karma_wash_for_experience(exp))
}

/// `DeathExperience.karmaLost`: the EXP a death takes washes karma exactly as
/// gained EXP does (`karma_lost_for_experience`), except inside a PvP zone where
/// the wash is suppressed (C4/Lisvus `PcStat.addExp` non-GM rule).
#[inline]
pub fn death_karma_wash(karma: i32, exp_lost: i64, pvp_zone: bool) -> i32 {
    if pvp_zone {
        0
    } else {
        karma_lost_for_experience(karma, exp_lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pk_kill_karma_matches_js_rule() {
        assert_eq!(pk_kill_karma(0, 10, 10), 240);
        assert_eq!(pk_kill_karma(1, 10, 10), 240);
        assert_eq!(pk_kill_karma(2, 10, 10), 240);
        assert_eq!(pk_kill_karma(3, 10, 10), 240);
        assert_eq!(pk_kill_karma(4, 10, 10), 480);
        assert_eq!(pk_kill_karma(5, 10, 10), 480);
        // floor(actorLevel / victimLevel), min 1.
        assert_eq!(pk_kill_karma(0, 50, 10), 1200);
        assert_eq!(pk_kill_karma(0, 50, 60), 240);
        assert_eq!(pk_kill_karma(0, 1, 60), 240);
        // Capped at MAX_KARMA.
        assert_eq!(pk_kill_karma(100, 78, 1), 10_000);
        // Negative PK never earns less than the base minimum.
        assert_eq!(pk_kill_karma(-3, 10, 10), 240);
    }

    #[test]
    fn karma_wash_and_lost_match_js_rule() {
        assert_eq!(karma_wash_for_experience(0), 0);
        assert_eq!(karma_wash_for_experience(259), 0);
        assert_eq!(karma_wash_for_experience(260), 1);
        assert_eq!(karma_wash_for_experience(977), 3);
        assert_eq!(karma_wash_for_experience(2297), 8);
        assert_eq!(karma_wash_for_experience(-260), 1);
        assert_eq!(karma_wash_for_experience(-519), 1);
        assert_eq!(karma_wash_for_experience(i64::MIN), i32::MAX);

        assert_eq!(karma_lost_for_experience(0, 2297), 0);
        assert_eq!(karma_lost_for_experience(-5, 2297), 0);
        assert_eq!(karma_lost_for_experience(500, 2297), 8);
        assert_eq!(karma_lost_for_experience(5, 2297), 5);
        assert_eq!(karma_lost_for_experience(500, 0), 0);
    }

    #[test]
    fn death_karma_wash_suppresses_in_pvp_zone() {
        assert_eq!(death_karma_wash(500, 2297, false), 8);
        assert_eq!(death_karma_wash(5, 2297, false), 5);
        assert_eq!(death_karma_wash(0, 2297, false), 0);
        assert_eq!(death_karma_wash(500, 0, false), 0);
        assert_eq!(death_karma_wash(500, 2297, true), 0);
    }

    #[test]
    fn c4_karma_wash_preserves_values_above_i32_max() {
        assert_eq!(c4_karma_wash_for_experience(1_000_000_000_000), 3_846_153_846);
        assert_eq!(c4_karma_wash_for_experience(-1_000_000_000_000), 3_846_153_846);
        assert_eq!(c4_karma_wash_for_experience(259), 0);
        assert_eq!(
            c4_karma_wash_for_experience(i64::MIN),
            ((i64::MIN.unsigned_abs()) / (KARMA_XP_DIVIDER as u64)) as i64
        );
    }
}
