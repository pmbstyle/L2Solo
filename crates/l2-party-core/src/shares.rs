//! C4/L2J party EXP/SP reward math (`PartyRewardMath` in the pre-cutover
//! JS reference).
//!
//! Every formula mirrors the reference exactly:
//! * `partyBonus(memberCount)` -> [`party_bonus`] (clamped 1..=9, 1.0..=1.71);
//! * `validMemberIndexes(levels)` -> [`valid_member_indexes`] (squared-level
//!   sum cutoff derived from the marginal party bonus);
//! * `sharesForLevels(levels, exp, sp)` -> [`shares_for_levels`] (bonus based on
//!   the *valid* member count, weights `level^2 / sum(valid levels^2)`,
//!   `Math.round(exp * bonus * weight)` for EXP and SP).
//!
//! The runtime feeds gap-adjusted base EXP/SP (after `MobExperience.rewards`
//! with `rewardLevel = max(participant levels, killer level)`) into
//! [`shares_for_levels`], then scales each share by the member's own rates and
//! `expMul` via [`scale_share`].

use crate::js_round;

/// C4 party EXP/SP bonus table indexed by member count minus one.
pub const PARTY_EXP_SP_BONUS: [f64; 9] = [
    1.0, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.71,
];

/// C4 maximum party size (leader + 8 members).
pub const MAX_PARTY_MEMBERS: usize = 9;
/// `NpcDied.PARTY_REWARD_RADIUS`: living online party members within this 2-D
/// distance of the corpse share the kill's EXP/SP.
pub const PARTY_REWARD_RADIUS: f64 = 2500.0;
/// `NpcDied.PARTY_QUEST_MAX_HEIGHT_DIFFERENCE`: party kill credit requires the
/// member's Z to be within this distance of the corpse.
pub const PARTY_QUEST_MAX_HEIGHT_DIFFERENCE: f64 = 400.0;

/// `Math.max(1, Number(level || 1))`: `0`, `NaN`, negative and sub-1 values
/// normalize to `1`; positive values pass through.
#[inline]
pub fn normalized_level(level: f64) -> f64 {
    let n = if level.is_nan() || level == 0.0 { 1.0 } else { level };
    if n >= 1.0 {
        n
    } else {
        1.0
    }
}

/// `partyBonus(memberCount)`: clamp the count into `1..=9`, then index the
/// C4 bonus table. A count of 0 or 1 yields 1.0 and counts above 9 cap at 1.71.
#[inline]
pub fn party_bonus(member_count: usize) -> f64 {
    let index = member_count
        .saturating_sub(1)
        .min(PARTY_EXP_SP_BONUS.len() - 1);
    PARTY_EXP_SP_BONUS[index]
}

fn squared_sum(levels: &[f64]) -> f64 {
    levels
        .iter()
        .map(|&level| {
            let n = normalized_level(level);
            n * n
        })
        .sum()
}

/// Squared-level cutoff below which a member is excluded from EXP/SP sharing.
/// Members with `normalized_level(level)^2 < cutoff` receive no share.
fn cutoff(levels: &[f64]) -> f64 {
    let sum = squared_sum(levels);
    let previous_bonus = party_bonus(levels.len() - 1);
    let current_bonus = party_bonus(levels.len());
    sum * (1.0 - (1.0 / (1.0 + current_bonus - previous_bonus)))
}

/// `validMemberIndexes(levels)`: indexes of members whose squared level reaches
/// the party cutoff. Parties with fewer than two members keep every index.
pub fn valid_member_indexes(levels: &[f64]) -> Vec<usize> {
    if levels.len() < 2 {
        return (0..levels.len()).collect();
    }
    let cutoff = cutoff(levels);
    levels
        .iter()
        .enumerate()
        .filter_map(|(index, &level)| {
            let n = normalized_level(level);
            (n * n >= cutoff).then_some(index)
        })
        .collect()
}

/// True when every party member is level-eligible to share EXP/SP; used by the
/// bot party builders and the `exp.party.cutoff` parity vectors.
pub fn comp_shares_experience(levels: &[f64]) -> bool {
    if levels.len() < 2 {
        return true;
    }
    let cutoff = cutoff(levels);
    levels.iter().all(|&level| {
        let n = normalized_level(level);
        n * n >= cutoff
    })
}

/// One member's rounded EXP/SP share. `index` is the position in the input
/// `levels` slice (participant order), not the rank among valid members.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyShare {
    pub index: usize,
    pub exp: i64,
    pub sp: i64,
}

#[inline]
fn finite_nonneg(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[inline]
fn bounded_nonneg_i64(value: f64) -> i64 {
    if !value.is_finite() || value <= 0.0 {
        0
    } else if value >= i64::MAX as f64 {
        i64::MAX
    } else {
        value as i64
    }
}

/// `sharesForLevels(levels, exp, sp)`.
///
/// `levels` are the participant levels in party/participant order. `exp` and
/// `sp` are the gap-adjusted base values from `MobExperience.rewards` (times
/// any solo reduction such as a pet owner share) before party bonus and
/// per-member rate/`expMul` scaling. The result only contains level-eligible
/// members and is ordered by their `index`.
pub fn shares_for_levels(levels: &[f64], exp: f64, sp: f64) -> Vec<PartyShare> {
    let valid = valid_member_indexes(levels);
    if valid.is_empty() {
        return Vec::new();
    }
    let total_weight: f64 = valid
        .iter()
        .map(|&index| {
            let n = normalized_level(levels[index]);
            n * n
        })
        .sum();
    let bonus = party_bonus(valid.len());
    // JS `Number(exp || 0)`: NaN and zero collapse to zero, other values pass.
    let exp_base = if exp.is_nan() || exp == 0.0 { 0.0 } else { exp };
    let sp_base = if sp.is_nan() || sp == 0.0 { 0.0 } else { sp };
    valid
        .into_iter()
        .map(|index| {
            let n = normalized_level(levels[index]);
            let weight = (n * n) / total_weight;
            let raw_exp = (exp_base * bonus) * weight;
            let raw_sp = (sp_base * bonus) * weight;
            let rounded_exp = js_round(raw_exp);
            let rounded_sp = js_round(raw_sp);
            PartyShare {
                index,
                exp: bounded_nonneg_i64(rounded_exp),
                sp: bounded_nonneg_i64(rounded_sp),
            }
        })
        .collect()
}

/// Per-member scaling of a rounded party share:
/// `exp = max(0, round(share_exp * exp_rate * exp_mul))`,
/// `sp = max(0, round(share_sp * sp_rate))`.
/// Non-finite or negative rates/`expMul` collapse to zero, matching the native
/// solo-kill pipeline (`solo_kill_experience`).
pub fn scale_share(
    share_exp: i64,
    share_sp: i64,
    exp_rate: f64,
    sp_rate: f64,
    exp_effect_mul: f64,
) -> (i64, i64) {
    let exp_rate = finite_nonneg(exp_rate);
    let sp_rate = finite_nonneg(sp_rate);
    let exp_mul = finite_nonneg(exp_effect_mul);
    let granted_exp = js_round((share_exp.max(0) as f64 * exp_rate) * exp_mul).max(0.0);
    let granted_sp = js_round(share_sp.max(0) as f64 * sp_rate).max(0.0);
    (
        bounded_nonneg_i64(granted_exp),
        bounded_nonneg_i64(granted_sp),
    )
}

/// One participant's full kill reward: rounded party share plus the granted
/// EXP/SP after that member's rates and `expMul`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyKillReward {
    pub index: usize,
    pub share_exp: i64,
    pub share_sp: i64,
    pub granted_exp: i64,
    pub granted_sp: i64,
}

/// Pure reference for the runtime party split: [`shares_for_levels`] followed by
/// [`scale_share`] with `exp_muls[index]` (1.0 when missing).
pub fn party_kill_rewards(
    levels: &[f64],
    base_exp_after_gap: f64,
    base_sp_after_gap: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_muls: &[f64],
) -> Vec<PartyKillReward> {
    shares_for_levels(levels, base_exp_after_gap, base_sp_after_gap)
        .into_iter()
        .map(|share| {
            let exp_mul = exp_muls.get(share.index).copied().unwrap_or(1.0);
            let (granted_exp, granted_sp) =
                scale_share(share.exp, share.sp, exp_rate, sp_rate, exp_mul);
            PartyKillReward {
                index: share.index,
                share_exp: share.exp,
                share_sp: share.sp,
                granted_exp,
                granted_sp,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden values from the pre-cutover JS `PartyRewardMath` reference and the
    // `exp.party.*` fixture vectors (`c4_parity_vectors.json`).
    const BONUS_VECTORS: [(usize, f64); 9] = [
        (1, 1.0),
        (2, 1.3),
        (3, 1.39),
        (4, 1.5),
        (5, 1.54),
        (6, 1.58),
        (7, 1.63),
        (8, 1.67),
        (9, 1.71),
    ];

    const CUTOFF_VECTORS: [(&[f64], &[usize], bool); 10] = [
        (&[20.0, 20.0], &[0, 1], true),
        (&[20.0, 30.0], &[0, 1], true),
        (&[20.0, 1.0], &[0], false),
        (&[1.0, 1.0, 1.0], &[0, 1, 2], true),
        (&[20.0, 20.0, 20.0], &[0, 1, 2], true),
        (
            &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0],
            &[2, 3, 4, 5, 6, 7],
            false,
        ),
        (&[78.0], &[0], true),
        (&[], &[], true),
        (&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0], &[3, 4, 5, 6, 7, 8], false),
        (&[40.0, 40.0, 1.0, 40.0], &[0, 1, 3], false),
    ];

    type ShareVector = (&'static [f64], f64, f64, &'static [(usize, i64, i64)]);
    const SHARE_VECTORS: [ShareVector; 5] = [
        (&[20.0, 20.0], 100.0, 20.0, &[(0, 65, 13), (1, 65, 13)]),
        (&[20.0, 30.0], 130.0, 26.0, &[(0, 52, 10), (1, 117, 23)]),
        (&[20.0, 1.0], 100.0, 20.0, &[(0, 100, 20)]),
        (
            &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0],
            1000.0,
            100.0,
            &[(2, 73, 7), (3, 129, 13), (4, 202, 20), (5, 290, 29), (6, 395, 40), (7, 491, 49)],
        ),
        (
            &[40.0, 40.0, 1.0, 40.0],
            200.0,
            20.0,
            &[(0, 93, 9), (1, 93, 9), (3, 93, 9)],
        ),
    ];

    #[test]
    fn bonus_vectors_match_reference() {
        for (members, bonus) in BONUS_VECTORS {
            assert_eq!(party_bonus(members), bonus, "bonus for {members} members");
        }
        assert_eq!(party_bonus(0), 1.0);
        assert_eq!(party_bonus(10), 1.71);
        assert_eq!(party_bonus(100), 1.71);
    }

    #[test]
    fn cutoff_vectors_match_reference() {
        for (levels, expected_valid, shares_all) in CUTOFF_VECTORS {
            assert_eq!(
                valid_member_indexes(levels),
                expected_valid.to_vec(),
                "valid indexes for {levels:?}"
            );
            assert_eq!(
                comp_shares_experience(levels),
                shares_all,
                "sharesAll for {levels:?}"
            );
        }
    }

    #[test]
    fn share_vectors_match_reference() {
        for (levels, exp, sp, expected) in SHARE_VECTORS {
            let got: Vec<(usize, i64, i64)> = shares_for_levels(levels, exp, sp)
                .into_iter()
                .map(|s| (s.index, s.exp, s.sp))
                .collect();
            assert_eq!(got, expected, "shares for levels {levels:?} exp {exp} sp {sp}");
        }
    }

    #[test]
    fn single_member_share_equals_rounded_base_and_ignores_zero_level() {
        assert_eq!(
            shares_for_levels(&[20.0], 100.0, 20.0),
            vec![PartyShare { index: 0, exp: 100, sp: 20 }]
        );
        // `normalizedLevel(0)` is 1: a level-0 killer still shares as level 1.
        assert_eq!(
            shares_for_levels(&[0.0], 100.0, 20.0),
            vec![PartyShare { index: 0, exp: 100, sp: 20 }]
        );
        assert!(shares_for_levels(&[], 100.0, 20.0).is_empty());
    }

    #[test]
    fn empty_and_zero_inputs_are_safe() {
        assert!(shares_for_levels(&[20.0, 20.0], 0.0, 0.0).iter().all(|s| s.exp == 0 && s.sp == 0));
        assert!(shares_for_levels(&[20.0, 20.0], f64::NAN, f64::NAN).iter().all(|s| s.exp == 0 && s.sp == 0));
        assert_eq!(shares_for_levels(&[20.0, 20.0], -100.0, -20.0).iter().map(|s| (s.exp, s.sp)).collect::<Vec<_>>(), vec![(0, 0), (0, 0)]);
        // NaN levels normalize to level 1 (JS `level || 1`).
        assert_eq!(normalized_level(f64::NAN), 1.0);
        assert_eq!(normalized_level(0.0), 1.0);
        assert_eq!(normalized_level(-5.0), 1.0);
        assert_eq!(normalized_level(0.5), 1.0);
        assert_eq!(normalized_level(1.0), 1.0);
        assert_eq!(normalized_level(78.0), 78.0);
        assert_eq!(normalized_level(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn scale_share_matches_solo_pipeline_rounding_order() {
        // round(share * rate * expMul) with half-up JS rounding.
        assert_eq!(scale_share(65, 13, 1.0, 1.0, 1.0), (65, 13));
        assert_eq!(scale_share(65, 13, 2.0, 2.0, 1.0), (130, 26));
        assert_eq!(scale_share(65, 13, 1.0, 1.0, 1.5), (98, 13)); // 97.5 -> 98
        assert_eq!(scale_share(3, 1, 1.5, 1.5, 1.0), (5, 2)); // 4.5 -> 5, 1.5 -> 2
        assert_eq!(scale_share(65, 13, 0.0, 0.0, 1.0), (0, 0));
        assert_eq!(scale_share(65, 13, -1.0, -1.0, 1.0), (0, 0));
        assert_eq!(scale_share(65, 13, f64::NAN, f64::NAN, f64::NAN), (0, 0));
    }

    #[test]
    fn party_kill_rewards_applies_per_member_rates_and_exp_muls() {
        let out = party_kill_rewards(
            &[20.0, 30.0],
            130.0,
            26.0,
            2.0,
            3.0,
            &[1.0, 1.5],
        );
        assert_eq!(
            out,
            vec![
                PartyKillReward { index: 0, share_exp: 52, share_sp: 10, granted_exp: 104, granted_sp: 30 },
                PartyKillReward { index: 1, share_exp: 117, share_sp: 23, granted_exp: 351, granted_sp: 69 },
            ]
        );
        // Missing exp_muls default to 1.0.
        let defaulted = party_kill_rewards(&[20.0, 20.0], 100.0, 20.0, 1.0, 1.0, &[]);
        assert_eq!(defaulted.iter().map(|r| (r.granted_exp, r.granted_sp)).collect::<Vec<_>>(), vec![(65, 13), (65, 13)]);
    }

    #[test]
    fn property_valid_indexes_are_sorted_unique_and_cutoff_consistent() {
        let levels_pool = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0];
        for a in levels_pool {
            for b in levels_pool {
                let two = [a, b];
                let valid = valid_member_indexes(&two);
                assert!(valid.windows(2).all(|w| w[0] < w[1]), "sorted unique {two:?}");
                assert_eq!(valid.len() == two.len(), comp_shares_experience(&two), "cutoff consistency {two:?}");
                let shares = shares_for_levels(&two, 1000.0, 100.0);
                let indexes: Vec<usize> = shares.iter().map(|s| s.index).collect();
                assert_eq!(indexes, valid);
                assert!(shares.iter().all(|s| s.exp >= 0 && s.sp >= 0));
                if a >= b {
                    let high = shares.iter().find(|s| s.index == 0);
                    let low = shares.iter().find(|s| s.index == 1);
                    if let (Some(high), Some(low)) = (high, low) {
                        assert!(high.exp >= low.exp, "higher level gets at least as much EXP {two:?}");
                        assert!(high.sp >= low.sp, "higher level gets at least as much SP {two:?}");
                    }
                }
                for c in levels_pool {
                    let three = [a, b, c];
                    let valid = valid_member_indexes(&three);
                    assert!(valid.windows(2).all(|w| w[0] < w[1]));
                    assert_eq!(valid.len() == three.len(), comp_shares_experience(&three));
                    let shares = shares_for_levels(&three, 1000.0, 100.0);
                    assert_eq!(shares.iter().map(|s| s.index).collect::<Vec<_>>(), valid);
                    assert!(shares.iter().all(|s| s.exp >= 0 && s.sp >= 0));
                }
            }
        }
    }

    #[test]
    fn property_bonus_is_monotonic_and_bounded() {
        let mut previous = party_bonus(0);
        for members in 1..=20 {
            let bonus = party_bonus(members);
            assert!(bonus >= previous, "bonus must not decrease at {members}");
            assert!((1.0..=1.71).contains(&bonus));
            previous = bonus;
        }
    }

    #[test]
    fn property_shares_are_bounded_by_bonus_scaled_base() {
        // Every rounded share is within member-count rounding of its exact
        // weighted value; the sum never exceeds `round(base * bonus) + n`.
        for levels in [
            vec![20.0, 20.0],
            vec![20.0, 30.0],
            vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0],
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0],
        ] {
            for exp in [1.0, 29.0, 100.0, 2103.0, 1_000_000.0] {
                for sp in [0.0, 2.0, 26.0, 500.0] {
                    let shares = shares_for_levels(&levels, exp, sp);
                    let bonus = party_bonus(shares.len());
                    let n = shares.len() as f64;
                    let exp_sum: i64 = shares.iter().map(|s| s.exp).sum();
                    let sp_sum: i64 = shares.iter().map(|s| s.sp).sum();
                    assert!((exp_sum as f64) <= js_round(exp * bonus) + n, "exp sum bound {levels:?} {exp}");
                    assert!((sp_sum as f64) <= js_round(sp * bonus) + n, "sp sum bound {levels:?} {sp}");
                    for share in &shares {
                        assert!(share.exp >= 0 && share.sp >= 0);
                    }
                }
            }
        }
    }
}
