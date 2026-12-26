//! C4 party EXP/SP reward math aligned with `C4Spec.Party` (v2.1).
//!
//! * 10-entry bonus table indexed `0..=9`:
//!   `[1.0, 1.0, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.72]`;
//!   counts `0` or `> 9` fall back to exactly `1.0` (no `party_exprate` factor);
//! * low-level members (`maxLevel - normalizedLevel >= 20`) are excluded from
//!   the **bonus index** only (`bonusIndex = len - lowLevelCount`); they remain
//!   in `sum(level^2)` and still receive shares and remainder units;
//! * raw shares truncate toward zero (`floor` for nonnegative values);
//!   `remainder = max(0, trunc(pool) - sum(truncShares))` is distributed one
//!   unit at a time to `rolls[k] % len` (independently for EXP and SP).

use crate::js_round;

/// C4 party EXP/SP bonus table indexed by bonus count `0..=9`.
pub const PARTY_EXP_SP_BONUS: [f64; 10] = [
    1.0, 1.0, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.72,
];

/// C4 maximum party size (leader + 8 members).
pub const MAX_PARTY_MEMBERS: usize = 9;
/// Canonical C4 strict 3-D party EXP/SP reward radius (`distance^2 < 1500^2`).
pub const PARTY_REWARD_RADIUS: f64 = 1500.0;
/// `NpcDied.PARTY_REWARD_RADIUS`: party quest kill-credit radius (separate
/// from the 1500 3-D EXP/SP reward radius).
pub const PARTY_QUEST_RADIUS: f64 = 2500.0;
/// `NpcDied.PARTY_QUEST_MAX_HEIGHT_DIFFERENCE`: party kill credit requires the
/// member's Z to be within this distance of the corpse.
pub const PARTY_QUEST_MAX_HEIGHT_DIFFERENCE: f64 = 400.0;
/// Minimum level gap from the highest member that excludes a member from the
/// party bonus count (they still receive shares and remainder units).
pub const PARTY_LOW_LEVEL_GAP: f64 = 20.0;

/// Returns whether an offset `(dx, dy, dz)` is strictly inside the canonical
/// C4 3-D party reward radius (`dx^2 + dy^2 + dz^2 < PARTY_REWARD_RADIUS^2`).
/// Non-finite offsets always return `false`.
#[inline]
pub fn is_within_party_reward_radius(dx: f64, dy: f64, dz: f64) -> bool {
    let dist_sq = dx * dx + dy * dy + dz * dz;
    dist_sq.is_finite() && dist_sq < PARTY_REWARD_RADIUS * PARTY_REWARD_RADIUS
}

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

/// `partyBonus(memberCount)`: counts `1..=9` index the C4 bonus table
/// (`1.0..=1.72`); counts `0` or `> 9` fall back to `1.0`.
#[inline]
pub fn party_bonus(member_count: usize) -> f64 {
    if member_count == 0 || member_count > MAX_PARTY_MEMBERS {
        1.0
    } else {
        PARTY_EXP_SP_BONUS[member_count]
    }
}

/// `partyBonusWithRate(memberCount, partyExprate)`: only counts `1..=9` apply
/// `party_exprate * table[member_count]`; `0` or `> 9` fall back to `1.0`.
#[inline]
pub fn party_bonus_with_rate(member_count: usize, party_exprate: f64) -> f64 {
    if member_count == 0 || member_count > MAX_PARTY_MEMBERS {
        1.0
    } else {
        party_exprate * PARTY_EXP_SP_BONUS[member_count]
    }
}

/// Highest normalized level in `levels` (`0.0` for an empty slice).
#[inline]
pub fn max_level_in(levels: &[f64]) -> f64 {
    levels
        .iter()
        .copied()
        .map(normalized_level)
        .fold(0.0_f64, f64::max)
}

/// Number of members at least 20 levels below the highest normalized member.
/// These members are excluded from the bonus count only and still receive
/// shares and remainder units.
pub fn low_level_count(levels: &[f64]) -> usize {
    let max_lv = max_level_in(levels);
    levels
        .iter()
        .filter(|&&level| max_lv - normalized_level(level) >= PARTY_LOW_LEVEL_GAP)
        .count()
}

/// Bonus table index: `levels.len().saturating_sub(low_level_count(levels))`.
#[inline]
pub fn bonus_index(levels: &[f64]) -> usize {
    levels.len().saturating_sub(low_level_count(levels))
}

/// Roster-level party bonus with `party_exprate`: empty or `> 9` rosters fall
/// back to `1.0` (no `party_exprate` factor); otherwise
/// `party_exprate * PARTY_EXP_SP_BONUS[bonus_index(levels)]`.
#[inline]
pub fn party_bonus_for_levels(levels: &[f64], party_exprate: f64) -> f64 {
    if levels.is_empty() || levels.len() > MAX_PARTY_MEMBERS {
        1.0
    } else {
        party_exprate * PARTY_EXP_SP_BONUS[bonus_index(levels)]
    }
}

/// Canonical C4 `validMemberIndexes(levels)`: every participant receives a
/// share (low-level members are excluded from `bonus_index` only, with no
/// retired squared-level cutoff).
pub fn valid_member_indexes(levels: &[f64]) -> Vec<usize> {
    (0..levels.len()).collect()
}

/// True when every party member has a finite level and no member is 20+ levels
/// below the highest member (so all members contribute to the bonus count).
pub fn comp_shares_experience(levels: &[f64]) -> bool {
    if levels.iter().any(|l| !l.is_finite()) {
        return false;
    }
    if levels.len() < 2 {
        return true;
    }
    low_level_count(levels) == 0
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

/// Canonical C4 share allocation with `party_exprate` and an arbitrary
/// remainder picker callback (`pick(member_count)` called once per EXP
/// remainder unit, then once per SP remainder unit; result taken modulo
/// `levels.len()`).
pub fn shares_for_levels_with_rate_and_rng(
    levels: &[f64],
    exp: f64,
    sp: f64,
    party_exprate: f64,
    mut pick: impl FnMut(usize) -> usize,
) -> Vec<PartyShare> {
    if levels.is_empty() {
        return Vec::new();
    }
    let total_weight: f64 = levels
        .iter()
        .map(|&level| {
            let n = normalized_level(level);
            n * n
        })
        .sum();
    let rate = finite_nonneg(party_exprate);
    let bonus = party_bonus_for_levels(levels, rate);
    let exp_base = finite_nonneg(exp);
    let sp_base = finite_nonneg(sp);
    let mut exp_vals: Vec<i64> = Vec::with_capacity(levels.len());
    let mut sp_vals: Vec<i64> = Vec::with_capacity(levels.len());
    for &level in levels {
        let n = normalized_level(level);
        let weight = (n * n) / total_weight;
        let raw_exp = (exp_base * bonus) * weight;
        let raw_sp = (sp_base * bonus) * weight;
        exp_vals.push(bounded_nonneg_i64(raw_exp.floor()));
        sp_vals.push(bounded_nonneg_i64(raw_sp.floor()));
    }
    let rem_exp = bounded_nonneg_i64(exp_base.floor())
        .saturating_sub(exp_vals.iter().copied().fold(0_i64, i64::saturating_add));
    let rem_sp = bounded_nonneg_i64(sp_base.floor())
        .saturating_sub(sp_vals.iter().copied().fold(0_i64, i64::saturating_add));
    let n = levels.len();
    for _ in 0..(rem_exp.max(0) as usize) {
        let chosen = pick(n) % n;
        exp_vals[chosen] = exp_vals[chosen].saturating_add(1);
    }
    for _ in 0..(rem_sp.max(0) as usize) {
        let chosen = pick(n) % n;
        sp_vals[chosen] = sp_vals[chosen].saturating_add(1);
    }
    (0..n)
        .map(|index| PartyShare {
            index,
            exp: exp_vals[index],
            sp: sp_vals[index],
        })
        .collect()
}

/// Canonical C4 share allocation with `party_exprate` and deterministic
/// remainder rolls (`rolls[k] % levels.len()`, defaulting to `0` when omitted).
pub fn shares_for_levels_with_rate_and_rolls(
    levels: &[f64],
    exp: f64,
    sp: f64,
    party_exprate: f64,
    rolls_exp: &[usize],
    rolls_sp: &[usize],
) -> Vec<PartyShare> {
    if levels.is_empty() {
        return Vec::new();
    }
    let total_weight: f64 = levels
        .iter()
        .map(|&level| {
            let n = normalized_level(level);
            n * n
        })
        .sum();
    let rate = finite_nonneg(party_exprate);
    let bonus = party_bonus_for_levels(levels, rate);
    let exp_base = finite_nonneg(exp);
    let mut exp_sum = 0_i64;
    for &level in levels {
        let n = normalized_level(level);
        let weight = (n * n) / total_weight;
        let raw_exp = (exp_base * bonus) * weight;
        exp_sum = exp_sum.saturating_add(bounded_nonneg_i64(raw_exp.floor()));
    }
    let rem_exp = bounded_nonneg_i64(exp_base.floor()).saturating_sub(exp_sum).max(0) as usize;
    let mut call_idx = 0_usize;
    shares_for_levels_with_rate_and_rng(levels, exp, sp, party_exprate, |_n| {
        let pick = if call_idx < rem_exp {
            rolls_exp.get(call_idx).copied().unwrap_or(0)
        } else {
            rolls_sp.get(call_idx - rem_exp).copied().unwrap_or(0)
        };
        call_idx = call_idx.saturating_add(1);
        pick
    })
}

/// Canonical C4 `sharesForLevels(levels, exp, sp)` with `party_exprate = 1.0`
/// and zeroed remainder rolls (delegates to
/// [`shares_for_levels_with_rate_and_rolls`]).
pub fn shares_for_levels(levels: &[f64], exp: f64, sp: f64) -> Vec<PartyShare> {
    shares_for_levels_with_rate_and_rolls(levels, exp, sp, 1.0, &[], &[])
}

/// Per-member scaling of a rounded party share:
/// `exp = max(0, round(share_exp * exp_rate * exp_mul))`,
/// `sp = max(0, round(share_sp * sp_rate * exp_mul))`.
/// Non-finite or negative rates/`expMul` collapse to zero, matching the native
/// solo-kill pipeline (`c4_scale_kill_reward`).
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
    let granted_sp = js_round((share_sp.max(0) as f64 * sp_rate) * exp_mul).max(0.0);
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

    // Golden values aligned with `C4Spec.Party` (v2.1).
    const BONUS_VECTORS: [(usize, f64); 10] = [
        (0, 1.0),
        (1, 1.0),
        (2, 1.3),
        (3, 1.39),
        (4, 1.5),
        (5, 1.54),
        (6, 1.58),
        (7, 1.63),
        (8, 1.67),
        (9, 1.72),
    ];

    const CUTOFF_VECTORS: [(&[f64], &[usize], bool); 10] = [
        (&[20.0, 20.0], &[0, 1], true),
        (&[20.0, 30.0], &[0, 1], true),
        (&[20.0, 1.0], &[0, 1], true),
        (&[1.0, 1.0, 1.0], &[0, 1, 2], true),
        (&[20.0, 20.0, 20.0], &[0, 1, 2], true),
        (
            &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0],
            &[0, 1, 2, 3, 4, 5, 6, 7],
            false,
        ),
        (&[78.0], &[0], true),
        (&[], &[], true),
        (&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0], &[0, 1, 2, 3, 4, 5, 6, 7, 8], true),
        (&[40.0, 40.0, 1.0, 40.0], &[0, 1, 2, 3], false),
    ];

    #[test]
    fn bonus_vectors_match_reference() {
        for (members, bonus) in BONUS_VECTORS {
            assert_eq!(party_bonus(members), bonus, "bonus for {members} members");
        }
        assert_eq!(party_bonus(10), 1.0);
        assert_eq!(party_bonus(100), 1.0);
        assert_eq!(party_bonus_with_rate(9, 2.0), 3.44);
        assert_eq!(party_bonus_with_rate(10, 2.0), 1.0);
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
        assert_eq!(low_level_count(&[40.0, 20.0]), 1);
        assert_eq!(bonus_index(&[40.0, 20.0]), 1);
        assert_eq!(low_level_count(&[40.0, 21.0]), 0);
        assert_eq!(bonus_index(&[40.0, 21.0]), 2);
    }

    #[test]
    fn share_vectors_match_reference() {
        let s1 = shares_for_levels_with_rate_and_rolls(&[40.0, 20.0], 101.0, 10.0, 1.0, &[1], &[0]);
        assert_eq!(s1, vec![PartyShare { index: 0, exp: 80, sp: 8 }, PartyShare { index: 1, exp: 21, sp: 2 }]);
        let s2 = shares_for_levels_with_rate_and_rolls(&[30.0, 10.0, 10.0], 900.0, 90.0, 2.0, &[0, 1], &[2, 0]);
        assert_eq!(
            s2,
            vec![
                PartyShare { index: 0, exp: 1472, sp: 147 },
                PartyShare { index: 1, exp: 163, sp: 16 },
                PartyShare { index: 2, exp: 163, sp: 16 },
            ]
        );
        let s3 = shares_for_levels(&[40.0, 40.0], 101.0, 20.0);
        assert_eq!(s3, vec![PartyShare { index: 0, exp: 65, sp: 13 }, PartyShare { index: 1, exp: 65, sp: 13 }]);
    }

    #[test]
    fn remainder_picker_distributes_exp_then_sp_independently() {
        let mut seq = [2usize, 1, 0, 2].into_iter();
        let out = shares_for_levels_with_rate_and_rng(
            &[20.0, 20.0, 20.0],
            101.0,
            10.0,
            1.0 / 1.39,
            |_n| seq.next().unwrap_or(0),
        );
        // 101 / 3 = 33 rem 2 (picks 2, 1); 10 / 3 = 3 rem 1 (pick 0).
        assert_eq!(
            out,
            vec![
                PartyShare { index: 0, exp: 33, sp: 4 },
                PartyShare { index: 1, exp: 34, sp: 3 },
                PartyShare { index: 2, exp: 34, sp: 3 },
            ]
        );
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
        assert_eq!(scale_share(65, 13, 1.0, 1.0, 1.5), (98, 20)); // 97.5 -> 98, 19.5 -> 20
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
                PartyKillReward { index: 1, share_exp: 117, share_sp: 23, granted_exp: 351, granted_sp: 104 },
            ]
        );
        // Missing exp_muls default to 1.0.
        let defaulted = party_kill_rewards(&[20.0, 20.0], 100.0, 20.0, 1.0, 1.0, &[]);
        assert_eq!(defaulted.iter().map(|r| (r.granted_exp, r.granted_sp)).collect::<Vec<_>>(), vec![(65, 13), (65, 13)]);
    }

    #[test]
    fn party_reward_radius_is_strict_3d_including_z_axis() {
        assert!(is_within_party_reward_radius(1499.0, 0.0, 0.0));
        assert!(!is_within_party_reward_radius(1500.0, 0.0, 0.0));
        // 2-D distance is 1200 (< 1500), but 3-D distance with dz=900 is exactly 1500 -> excluded.
        assert!(!is_within_party_reward_radius(1200.0, 0.0, 900.0));
        assert!(is_within_party_reward_radius(1200.0, 0.0, 899.0));
        // Pure Z offset.
        assert!(is_within_party_reward_radius(0.0, 0.0, 1499.0));
        assert!(!is_within_party_reward_radius(0.0, 0.0, 1500.0));
        assert!(!is_within_party_reward_radius(0.0, 0.0, f64::NAN));
        assert!(!is_within_party_reward_radius(f64::INFINITY, 0.0, 0.0));
    }

    #[test]
    fn property_valid_indexes_are_sorted_unique_and_cutoff_consistent() {
        let levels_pool = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0];
        for a in levels_pool {
            for b in levels_pool {
                let two = [a, b];
                let valid = valid_member_indexes(&two);
                assert!(valid.windows(2).all(|w| w[0] < w[1]), "sorted unique {two:?}");
                assert_eq!(valid.len(), two.len(), "all members share in C4 v2.1 {two:?}");
                assert_eq!(low_level_count(&two) == 0, comp_shares_experience(&two), "low-level bonus consistency {two:?}");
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
                    assert_eq!(valid.len(), three.len());
                    assert_eq!(low_level_count(&three) == 0, comp_shares_experience(&three));
                    let shares = shares_for_levels(&three, 1000.0, 100.0);
                    assert_eq!(shares.iter().map(|s| s.index).collect::<Vec<_>>(), valid);
                    assert!(shares.iter().all(|s| s.exp >= 0 && s.sp >= 0));
                }
            }
        }
    }

    #[test]
    fn property_bonus_is_bounded_and_falls_back_above_max_party_size() {
        let mut previous = party_bonus(0);
        for members in 1..=MAX_PARTY_MEMBERS {
            let bonus = party_bonus(members);
            assert!(bonus >= previous, "bonus must not decrease at {members}");
            assert!((1.0..=1.72).contains(&bonus));
            previous = bonus;
        }
        assert_eq!(party_bonus(0), 1.0);
        for members in (MAX_PARTY_MEMBERS + 1)..=20 {
            assert_eq!(party_bonus(members), 1.0);
        }
    }

    #[test]
    fn property_shares_are_bounded_by_bonus_scaled_base() {
        for levels in [
            vec![20.0, 20.0],
            vec![20.0, 30.0],
            vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 78.0],
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0],
        ] {
            for exp in [1.0, 29.0, 100.0, 2103.0, 1_000_000.0] {
                for sp in [0.0, 2.0, 26.0, 500.0] {
                    let shares = shares_for_levels(&levels, exp, sp);
                    let bonus = party_bonus_for_levels(&levels, 1.0);
                    let n = shares.len() as f64;
                    let exp_sum: i64 = shares.iter().map(|s| s.exp).sum();
                    let sp_sum: i64 = shares.iter().map(|s| s.sp).sum();
                    assert!((exp_sum as f64) <= (exp * bonus).floor() + n, "exp sum bound {levels:?} {exp}");
                    assert!((sp_sum as f64) <= (sp * bonus).floor() + n, "sp sum bound {levels:?} {sp}");
                    for share in &shares {
                        assert!(share.exp >= 0 && share.sp >= 0);
                    }
                }
            }
        }
    }
}
