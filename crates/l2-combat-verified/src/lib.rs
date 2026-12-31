#![forbid(unsafe_code)]
//! Pure safe integer & fixed-point C4 combat invariants for L2Solo
//! (`BotTargetMatchup` / `HitRules` / `Formulas` / `PetTankRule` / `BotPullEstimate`).
//!
//! Written in the Aeneas-supported Rust subset and translated directly via Charon + Aeneas
//! to Lean 4 (`formal/aeneas/combat`).
//!
//! Scope honesty:
//! - `whole_pull` and `clamp_hit_chance_permille` (on integer permille inputs) are called
//!   directly at runtime by `l2-matchup-core`.
//! - `clamp_magic_success_centipct`, `melee_reflection_split`, `owner_hate_cap`,
//!   `pack_factor_2000`, and `spot_penalty_score` are exact discrete/fixed-point Lean 4
//!   specifications of the corresponding C4 rules (whose continuous expected-hit `f64`
//!   counterparts live in `l2-matchup-core` to maintain bit-exact IEEE-754 JS parity).

pub const HIT_CHANCE_MIN_PERMILLE: u64 = 300;
pub const HIT_CHANCE_MAX_PERMILLE: u64 = 980;
pub const MAGIC_SUCCESS_MIN_CENTIPCT: u64 = 100;
pub const MAGIC_SUCCESS_MAX_CENTIPCT: u64 = 9900;
pub const MAX_SPOT_PENALTY: u64 = 500;

/// Normalizes a pull size to a positive whole count (`BotTargetMatchup.wholePull`).
/// Called directly by `l2-matchup-core`.
pub fn whole_pull(size: u64) -> u64 {
    if size < 1 {
        1
    } else {
        size
    }
}

/// Clamps raw C4 hit-chance permille into `[300, 980]` (`[30%, 98%]`).
/// Called directly by `l2-matchup-core` for non-negative integer permille inputs.
pub fn clamp_hit_chance_permille(raw_permille: u64) -> u64 {
    if raw_permille < HIT_CHANCE_MIN_PERMILLE {
        HIT_CHANCE_MIN_PERMILLE
    } else if raw_permille > HIT_CHANCE_MAX_PERMILLE {
        HIT_CHANCE_MAX_PERMILLE
    } else {
        raw_permille
    }
}

/// Fixed-point centi-percent (`100..=9900`, representing `1.00%..=99.00%`) specification of
/// `Formulas.calcMagicSuccessRate` clamping from `fail_rate_centipct` (`failRate` in `0..=9900`).
/// Preserves hundredths of a percent without premature integer truncation (`10000 - capped`).
pub fn clamp_magic_success_centipct(fail_rate_centipct: u64) -> u64 {
    let capped = if fail_rate_centipct > 9900 {
        9900
    } else {
        fail_rate_centipct
    };
    let success = 10000 - capped;
    if success < MAGIC_SUCCESS_MIN_CENTIPCT {
        MAGIC_SUCCESS_MIN_CENTIPCT
    } else if success > MAGIC_SUCCESS_MAX_CENTIPCT {
        MAGIC_SUCCESS_MAX_CENTIPCT
    } else {
        success
    }
}

/// Result of `HitRules.meleeReflection(damage, percent, maxHp, bow)` for integer rolled hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReflectionSplit {
    pub out_damage: u64,
    pub reflected: u64,
}

/// Discrete integer specification of C4 additive Damage Shield melee reflection:
/// the target always takes the full `damage`; bows, zero percent, and zero damage
/// reflect nothing; otherwise `floor(damage * percent / 100)` (capped at `damage`
/// and `max_hp`) is returned in `reflected`.
pub fn melee_reflection_split(
    damage: u64,
    percent: u64,
    max_hp: u64,
    bow: bool,
) -> ReflectionSplit {
    if bow || percent == 0 || damage == 0 {
        return ReflectionSplit {
            out_damage: damage,
            reflected: 0,
        };
    }
    let raw = (damage * percent) / 100;
    let redirected = if raw < damage { raw } else { damage };
    let reflected = if redirected < max_hp {
        redirected
    } else {
        max_hp
    };
    ReflectionSplit {
        out_damage: damage,
        reflected,
    }
}

/// Discrete integer specification of `PetTankRule.ownerCap(petDamage, ownerHit)`:
/// the whole hits of `owner_hit` that stay under the hate `pet_damage` the pet built.
pub fn owner_hate_cap(pet_damage: u64, owner_hit: u64) -> u64 {
    if owner_hit == 0 {
        return pet_damage;
    }
    (pet_damage / owner_hit) * owner_hit
}

/// Fixed-point millesimal specification of `BotPullEstimate.packFactor(k, areaShare)` (`k >= 1`, `share_milli in 0..=1000`):
/// returns `packFactor * 2000 = (k + 1) * (1000 - share) + 2 * k * share`.
pub fn pack_factor_2000(k: u64, area_share_milli: u64) -> u64 {
    let eff_k = whole_pull(k);
    let share = if area_share_milli > 1000 {
        1000
    } else {
        area_share_milli
    };
    (eff_k + 1) * (1000 - share) + 2 * eff_k * share
}

/// Fixed-point millesimal specification of `BotTargetMatchup.spotMatchup` penalty in `[0, 500]`
/// from `(eff_milli, safe_milli)` in `0..=1000`, rounding the combined sum half-up
/// (`Math.round((1 - eff) * 250 + (soloSafety ? (1 - safe) * 250 : 0))`).
pub fn spot_penalty_score(eff_milli: u64, safe_milli: u64, solo_safety: bool) -> u64 {
    let eff = if eff_milli > 1000 { 1000 } else { eff_milli };
    let safe = if safe_milli > 1000 { 1000 } else { safe_milli };
    let eff_num = (1000 - eff) * 250;
    let total_num = if solo_safety {
        eff_num + (1000 - safe) * 250
    } else {
        eff_num
    };
    (total_num + 500) / 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bounds_and_conservation() {
        assert_eq!(whole_pull(0), 1);
        assert_eq!(whole_pull(4), 4);
        assert_eq!(clamp_hit_chance_permille(0), 300);
        assert_eq!(clamp_hit_chance_permille(250), 300);
        assert_eq!(clamp_hit_chance_permille(500), 500);
        assert_eq!(clamp_hit_chance_permille(1500), 980);
        assert_eq!(clamp_magic_success_centipct(0), 9900);
        assert_eq!(clamp_magic_success_centipct(169), 9831);
        assert_eq!(clamp_magic_success_centipct(5000), 5000);
        assert_eq!(clamp_magic_success_centipct(99999), 100);

        let r = melee_reflection_split(1000, 20, 150, false);
        assert_eq!(r.out_damage, 1000);
        assert_eq!(r.reflected, 150);
        let r2 = melee_reflection_split(50, 10, 5000, false);
        assert_eq!(r2.out_damage, 50);
        assert_eq!(r2.reflected, 5);
        let rb = melee_reflection_split(1000, 20, 150, true);
        assert_eq!(rb.out_damage, 1000);
        assert_eq!(rb.reflected, 0);

        assert_eq!(owner_hate_cap(105, 30), 90);
        assert_eq!(owner_hate_cap(105, 0), 105);

        assert_eq!(pack_factor_2000(3, 0), 4000); // 2.0 * 2000
        assert_eq!(pack_factor_2000(3, 1000), 6000); // 3.0 * 2000

        assert_eq!(spot_penalty_score(0, 0, true), 500);
        assert_eq!(spot_penalty_score(997, 997, true), 2);
        assert_eq!(spot_penalty_score(1000, 1000, true), 0);
        assert_eq!(spot_penalty_score(0, 0, false), 250);
    }
}
