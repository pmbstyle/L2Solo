#![forbid(unsafe_code)]

//! Pure deterministic cold clan-war PvP skirmish resolver.
//!
//! Zero `napi-rs` or IO dependencies. Reuses canonical Chronicle 4 mutual
//! clan-war tally semantics from `l2_c4_rules_core::pvp` so legitimate mutual
//! clan-war kills award `+1` PvP with `0` PK and `0` karma.

use l2_c4_rules_core::pvp::{kill_outcome, tally_after_kill, KillOutcome};

use crate::rng::{ColdRng, FastRng};

/// Default maximum level difference allowed for cold clan-war skirmishes.
pub const DEFAULT_MAX_LEVEL_GAP: i32 = 10;

/// Baseline neutral combat power multiplier in basis points (`10_000 = 1.0x`).
pub const BASE_POWER_BPS: u32 = 10_000;

/// One eligible combatant snapshot for a cold clan-war skirmish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdWarCombatant {
    pub id: i64,
    pub clan_id: i64,
    pub level: i32,
    pub karma: i32,
    pub pvp: i32,
    pub pk: i32,
    /// Relative combat rating multiplier in basis points (`10_000 = 1.0x`).
    pub power_bps: u32,
}

/// Inputs for resolving a single cold mutual clan-war PvP skirmish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdWarSkirmishInput {
    pub a: ColdWarCombatant,
    pub b: ColdWarCombatant,
    pub a_at_war_with_b: bool,
    pub b_at_war_with_a: bool,
    pub max_level_gap: i32,
    pub seed: u64,
}

/// Reason a candidate cold clan-war skirmish pair is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColdWarSkirmishReject {
    SameCombatant,
    SameOrNoClan,
    NotMutualWar,
    LevelGapTooLarge,
    NotPvpOutcome,
}

/// Outcome of a resolved cold mutual clan-war PvP skirmish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdWarSkirmishOutcome {
    pub winner_id: i64,
    pub loser_id: i64,
    pub winner_clan_id: i64,
    pub loser_clan_id: i64,
    pub winner_level: i32,
    pub loser_level: i32,
    pub winner_win_chance_bps: u32,
    pub pvp_delta: i32,
    pub pk_delta: i32,
    pub karma_delta: i32,
    pub winner_pvp_after: i32,
    pub winner_pk_after: i32,
    pub winner_karma_after: i32,
}

#[inline]
fn mix_pair_seed(seed: u64, first_id: i64, second_id: i64) -> u64 {
    let mut z = seed
        ^ first_id.cast_unsigned().wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ second_id
            .cast_unsigned()
            .rotate_left(23)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn combat_rating(combatant: ColdWarCombatant) -> f64 {
    let level = f64::from(combatant.level.max(1));
    let power = f64::from(combatant.power_bps.max(1)) / f64::from(BASE_POWER_BPS);
    level * level * power
}

/// Resolves one cold mutual clan-war PvP skirmish deterministically.
///
/// The result is invariant to swapping `input.a` and `input.b` for the same
/// `input.seed` (combatants are canonically ordered by `id` before rolling).
pub fn resolve_clan_war_skirmish(
    input: ColdWarSkirmishInput,
) -> Result<ColdWarSkirmishOutcome, ColdWarSkirmishReject> {
    if input.a.id == input.b.id {
        return Err(ColdWarSkirmishReject::SameCombatant);
    }
    if input.a.clan_id <= 0 || input.b.clan_id <= 0 || input.a.clan_id == input.b.clan_id {
        return Err(ColdWarSkirmishReject::SameOrNoClan);
    }
    if !(input.a_at_war_with_b && input.b_at_war_with_a) {
        return Err(ColdWarSkirmishReject::NotMutualWar);
    }
    let Ok(max_gap) = u32::try_from(input.max_level_gap) else {
        return Err(ColdWarSkirmishReject::LevelGapTooLarge);
    };
    if input.a.level.abs_diff(input.b.level) > max_gap {
        return Err(ColdWarSkirmishReject::LevelGapTooLarge);
    }

    let (first, second) = if input.a.id < input.b.id {
        (input.a, input.b)
    } else {
        (input.b, input.a)
    };
    let r_first = combat_rating(first);
    let r_second = combat_rating(second);
    let denom = r_first + r_second;
    let first_share = if denom.is_finite() && denom > 0.0 {
        (r_first / denom).clamp(0.05, 0.95)
    } else {
        0.5
    };

    let mut rng = FastRng::from_seed(mix_pair_seed(input.seed, first.id, second.id));
    let roll = rng.next_f64();
    let (winner, loser) = if roll < first_share {
        (first, second)
    } else {
        (second, first)
    };

    let rating_num = |c: ColdWarCombatant| -> u128 {
        let lvl = u128::from(u64::from(c.level.max(1).cast_unsigned()));
        lvl * lvl * u128::from(c.power_bps.max(1))
    };
    let r_w = rating_num(winner);
    let r_l = rating_num(loser);
    let total_r = r_w + r_l;
    let raw_bps = ((r_w * 10_000 + total_r / 2) / total_r).clamp(500, 9_500);
    let winner_win_chance_bps = u32::try_from(raw_bps).unwrap_or(5_000);

    let outcome = kill_outcome(winner.karma, loser.karma, false, true, true);
    if outcome != KillOutcome::Pvp {
        return Err(ColdWarSkirmishReject::NotPvpOutcome);
    }
    let winner_pvp = winner.pvp.max(0);
    let winner_pk = winner.pk.max(0);
    let winner_karma = winner.karma.max(0);
    let tally = tally_after_kill(
        winner_pvp,
        winner_pk,
        winner_karma,
        winner.level,
        outcome,
        loser.level,
    );
    Ok(ColdWarSkirmishOutcome {
        winner_id: winner.id,
        loser_id: loser.id,
        winner_clan_id: winner.clan_id,
        loser_clan_id: loser.clan_id,
        winner_level: winner.level,
        loser_level: loser.level,
        winner_win_chance_bps,
        pvp_delta: tally.pvp.saturating_sub(winner_pvp),
        pk_delta: tally.pk.saturating_sub(winner_pk),
        karma_delta: tally.karma.saturating_sub(winner_karma),
        winner_pvp_after: tally.pvp,
        winner_pk_after: tally.pk,
        winner_karma_after: tally.karma,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fighter(id: i64, clan_id: i64, level: i32, power_bps: u32) -> ColdWarCombatant {
        ColdWarCombatant {
            id,
            clan_id,
            level,
            karma: 0,
            pvp: 0,
            pk: 0,
            power_bps,
        }
    }

    #[test]
    fn deterministic_and_order_independent_with_mutual_war_zero_karma() {
        let a = fighter(101, 10, 42, BASE_POWER_BPS);
        let b = fighter(202, 20, 45, BASE_POWER_BPS);
        let ab = ColdWarSkirmishInput {
            a,
            b,
            a_at_war_with_b: true,
            b_at_war_with_a: true,
            max_level_gap: DEFAULT_MAX_LEVEL_GAP,
            seed: 42_007,
        };
        let ba = ColdWarSkirmishInput {
            a: b,
            b: a,
            a_at_war_with_b: true,
            b_at_war_with_a: true,
            max_level_gap: DEFAULT_MAX_LEVEL_GAP,
            seed: 42_007,
        };
        let r1 = resolve_clan_war_skirmish(ab).expect("valid mutual war skirmish");
        let r2 = resolve_clan_war_skirmish(ab).expect("repeat identical skirmish");
        let r3 = resolve_clan_war_skirmish(ba).expect("swapped combatants skirmish");
        assert_eq!(r1, r2);
        assert_eq!(r1, r3);
        assert_eq!(r1.pvp_delta, 1);
        assert_eq!(r1.pk_delta, 0);
        assert_eq!(r1.karma_delta, 0);
        assert_eq!(r1.winner_pvp_after, 1);
        assert_eq!(r1.winner_pk_after, 0);
        assert_eq!(r1.winner_karma_after, 0);
        assert_ne!(r1.winner_id, r1.loser_id);
        assert_ne!(r1.winner_clan_id, r1.loser_clan_id);
    }

    #[test]
    fn level_and_power_weighting_favors_stronger_combatant() {
        let low = fighter(1, 100, 30, BASE_POWER_BPS);
        let high = fighter(2, 200, 40, BASE_POWER_BPS);
        let mut high_wins = 0usize;
        for seed in 0..500u64 {
            let out = resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a: low,
                b: high,
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: DEFAULT_MAX_LEVEL_GAP,
                seed,
            })
            .expect("skirmish");
            if out.winner_id == high.id {
                high_wins += 1;
            }
        }
        // 40^2 / (30^2 + 40^2) = 1600 / 2500 = 64%.
        assert!(
            (270..=370).contains(&high_wins),
            "expected ~320/500 wins for Lv40 vs Lv30, got {high_wins}"
        );

        let weak_gear = fighter(1, 100, 40, 5_000);
        let strong_gear = fighter(2, 200, 40, 20_000);
        let mut strong_wins = 0usize;
        for seed in 0..500u64 {
            let out = resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a: weak_gear,
                b: strong_gear,
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: DEFAULT_MAX_LEVEL_GAP,
                seed,
            })
            .expect("power skirmish");
            if out.winner_id == strong_gear.id {
                strong_wins += 1;
            }
        }
        // 2.0 / (0.5 + 2.0) = 80%.
        assert!(
            (350..=450).contains(&strong_wins),
            "expected ~400/500 wins for 4x power rating, got {strong_wins}"
        );
    }

    #[test]
    fn rejects_invalid_pairs_and_allows_exact_level_gap_boundary() {
        let a = fighter(10, 1, 20, BASE_POWER_BPS);
        let b_edge = fighter(20, 2, 30, BASE_POWER_BPS);
        let b_far = fighter(21, 2, 31, BASE_POWER_BPS);

        assert!(resolve_clan_war_skirmish(ColdWarSkirmishInput {
            a,
            b: b_edge,
            a_at_war_with_b: true,
            b_at_war_with_a: true,
            max_level_gap: 10,
            seed: 7,
        })
        .is_ok());

        assert_eq!(
            resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a,
                b: b_far,
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: 10,
                seed: 7,
            }),
            Err(ColdWarSkirmishReject::LevelGapTooLarge)
        );

        assert_eq!(
            resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a: fighter(10, 1, i32::MIN, BASE_POWER_BPS),
                b: fighter(20, 2, i32::MAX, BASE_POWER_BPS),
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: 10,
                seed: 7,
            }),
            Err(ColdWarSkirmishReject::LevelGapTooLarge)
        );

        for (ab, ba) in [(false, false), (true, false), (false, true)] {
            assert_eq!(
                resolve_clan_war_skirmish(ColdWarSkirmishInput {
                    a,
                    b: b_edge,
                    a_at_war_with_b: ab,
                    b_at_war_with_a: ba,
                    max_level_gap: 10,
                    seed: 7,
                }),
                Err(ColdWarSkirmishReject::NotMutualWar)
            );
        }

        assert_eq!(
            resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a,
                b: a,
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: 10,
                seed: 7,
            }),
            Err(ColdWarSkirmishReject::SameCombatant)
        );

        assert_eq!(
            resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a,
                b: fighter(20, 1, 20, BASE_POWER_BPS),
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: 10,
                seed: 7,
            }),
            Err(ColdWarSkirmishReject::SameOrNoClan)
        );

        assert_eq!(
            resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a: fighter(10, 0, 20, BASE_POWER_BPS),
                b: b_edge,
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: 10,
                seed: 7,
            }),
            Err(ColdWarSkirmishReject::SameOrNoClan)
        );

        assert_eq!(
            resolve_clan_war_skirmish(ColdWarSkirmishInput {
                a,
                b: b_edge,
                a_at_war_with_b: true,
                b_at_war_with_a: true,
                max_level_gap: -1,
                seed: 7,
            }),
            Err(ColdWarSkirmishReject::LevelGapTooLarge)
        );
    }

    #[test]
    fn saturates_pvp_and_preserves_existing_pk_and_karma() {
        let mut a = fighter(1, 10, 50, BASE_POWER_BPS);
        a.pvp = i32::MAX;
        a.pk = 3;
        a.karma = 120;
        let mut b = fighter(2, 20, 50, BASE_POWER_BPS);
        b.pvp = i32::MAX;
        b.pk = 3;
        b.karma = 120;
        let out = resolve_clan_war_skirmish(ColdWarSkirmishInput {
            a,
            b,
            a_at_war_with_b: true,
            b_at_war_with_a: true,
            max_level_gap: 10,
            seed: 99,
        })
        .expect("skirmish");
        assert_eq!(out.winner_pvp_after, i32::MAX);
        assert_eq!(out.pvp_delta, 0);
        assert_eq!(out.pk_delta, 0);
        assert_eq!(out.karma_delta, 0);
        assert_eq!(out.winner_pk_after, 3);
        assert_eq!(out.winner_karma_after, 120);
    }
}
