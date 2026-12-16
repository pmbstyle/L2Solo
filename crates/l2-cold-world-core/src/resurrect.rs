#![forbid(unsafe_code)]

//! Chronicle 4 resurrection rules (D1 resurrection batch).
//!
//! Pure reference rules transcribed from the pinned pre-cutover JS and public
//! C4/Lisvus data:
//!
//! * `resurrect_skill_uses_wit`, `resurrect_base_power` and
//!   `resurrect_recovery_percent` model the skill recovery table (Resurrection
//!   1016 levels 1..9, Mass Resurrection 1254 levels 1..6, scrolls
//!   2014/2049/2062 and pet 2179) and the WIT-scaling scope (only 1016/1254 are
//!   WIT-scaled; scrolls and pet resurrection use raw base power);
//! * `mass_resurrect_targets` models Mass Resurrection (1254) corpse-ally target
//!   selection: dead clan/alliance members inside the caster-centered radius;
//! * `death_restoration` models `DeathExperience.calculateRestoration` and
//!   `Database.restoreCharacterDeathExperience`;
//! * `pet_revive_restored_exp` models `PetRuntime.revive`;
//! * `DeathEntitlement` models the single-use restore, clear and duplicate-death
//!   rules of `character_death_experience`.
//!
//! Runtime f64 rounding, hot-world positions and DB transactions remain
//! oracle-tested; the exact rational/integer model lives in
//! `crates/l2-c4-spec-lean/C4Spec/Resurrect.lean`.

use crate::rng::js_round;
use l2_c4_rules_core::calc_resurrect_restore_pct;

/// Resurrection (1016) base recovery percent by skill level 1..9
/// (Lisvus `1000-1099.xml`; pre-cutover `data/Skills/Active/active.json`).
pub const RESURRECTION_BASE_POWERS: [f64; 9] =
    [0.0, 20.0, 30.0, 40.0, 50.0, 55.0, 60.0, 65.0, 70.0];
/// Mass Resurrection (1254) base recovery percent by skill level 1..6.
pub const MASS_RESURRECTION_BASE_POWERS: [f64; 6] = [0.0, 20.0, 30.0, 40.0, 50.0, 55.0];
/// `Scroll of resurrection` (2014) raw power: 0 (no EXP restore).
pub const SCROLL_OF_RESURRECTION_POWER: f64 = 0.0;
/// `Blessed scroll of resurrection` (2049) raw power: 100.
pub const BLESSED_SCROLL_POWER: f64 = 100.0;
/// `L2Day - Blessed Scroll of Resurrection` (2062) raw power: 100.
pub const L2DAY_SCROLL_POWER: f64 = 100.0;
/// `Blessed Scroll of Resurrection: For Pets` (2179) raw power: 100.
pub const PET_RESURRECT_SCROLL_POWER: f64 = 100.0;
/// Mass Resurrection (1254) caster-centered radius (Lisvus `skillRadius` 900).
pub const MASS_RESURRECTION_RADIUS: f64 = 900.0;

/// `C4SkillEffects`/`Backpack`: only Resurrection (1016) and Mass Resurrection
/// (1254) apply caster WIT scaling; scrolls 2014/2049/2062 and pet 2179 use raw
/// base power.
#[inline]
pub fn resurrect_skill_uses_wit(skill_id: u32) -> bool {
    matches!(skill_id, 1016 | 1254)
}

/// Base recovery percent from the skill level table; `None` for unknown skill
/// ids or out-of-range levels.
pub fn resurrect_base_power(skill_id: u32, skill_level: u32) -> Option<f64> {
    let idx = usize::try_from(skill_level.checked_sub(1)?).ok()?;
    match skill_id {
        1016 => RESURRECTION_BASE_POWERS.get(idx).copied(),
        1254 => MASS_RESURRECTION_BASE_POWERS.get(idx).copied(),
        2014 if skill_level == 1 => Some(SCROLL_OF_RESURRECTION_POWER),
        2049 if skill_level == 1 => Some(BLESSED_SCROLL_POWER),
        2062 if skill_level == 1 => Some(L2DAY_SCROLL_POWER),
        2179 if skill_level == 1 => Some(PET_RESURRECT_SCROLL_POWER),
        _ => None,
    }
}

/// Recovery percent applied when a resurrection skill or scroll lands:
/// WIT-scaled for 1016/1254, raw base power for scrolls and pet 2179. `None`
/// for unknown skill ids or levels.
pub fn resurrect_recovery_percent(
    skill_id: u32,
    skill_level: u32,
    caster_wit: i32,
) -> Option<f64> {
    let base = resurrect_base_power(skill_id, skill_level)?;
    Some(if resurrect_skill_uses_wit(skill_id) {
        calc_resurrect_restore_pct(base, caster_wit)
    } else {
        base
    })
}

/// `Formulas.respawnHp` (Lisvus `RespawnRestoreHPMultiplier` 0.7): revive at 70%
/// of max HP, rounded half up, minimum 1. MP/CP stay as death left them.
#[inline]
pub fn respawn_hp(max_hp: f64) -> f64 {
    (max_hp * 0.7).round().max(1.0)
}

/// Clamp a restore/recovery percentage like JS
/// `Math.max(0, Math.min(100, Number(value) || 0))`: NaN maps to 0, positive
/// infinity to 100, negative values to 0.
#[inline]
pub fn clamp_resurrection_percent(percent: f64) -> f64 {
    if percent.is_nan() {
        0.0
    } else {
        percent.clamp(0.0, 100.0)
    }
}

/// `PetRules.clamp(n, 0, 100)`: finite values clamp into `[0, 100]`, while
/// non-finite values fall back to the minimum `0` (`Number.isFinite(n) ? n : 0`).
/// This differs from the death-restoration clamp above: JS
/// `Math.max(0, Math.min(100, Number(value) || 0))` maps `+Infinity` to 100.
#[inline]
pub fn clamp_pet_recovery_percent(percent: f64) -> f64 {
    if percent.is_finite() {
        percent.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Caster view for Mass Resurrection (1254) target selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MassResurrectCaster {
    pub id: u32,
    pub clan_id: i64,
    pub ally_id: i64,
    pub x: f64,
    pub y: f64,
}

/// Candidate dead/alive player view for Mass Resurrection target selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MassResurrectCandidate {
    pub id: u32,
    pub clan_id: i64,
    pub ally_id: i64,
    pub dead: bool,
    pub x: f64,
    pub y: f64,
}

/// `Attack.resolveSkillTargets` corpse_ally selection for one candidate: dead,
/// not the caster, same clan (clan id > 0) or same alliance (alliance id > 0),
/// and within the caster-centered 2-D radius when `radius > 0` (JS skips the
/// radius check when radius <= 0).
pub fn is_mass_resurrect_target(
    radius: f64,
    caster: MassResurrectCaster,
    candidate: MassResurrectCandidate,
) -> bool {
    if candidate.id == caster.id || !candidate.dead {
        return false;
    }
    let same_clan = caster.clan_id > 0 && candidate.clan_id == caster.clan_id;
    let same_ally = caster.ally_id > 0 && candidate.ally_id == caster.ally_id;
    if !(same_clan || same_ally) {
        return false;
    }
    if radius > 0.0 {
        let dx = caster.x - candidate.x;
        let dy = caster.y - candidate.y;
        if (dx * dx + dy * dy).sqrt() > radius {
            return false;
        }
    }
    true
}

/// `Attack.resolveSkillTargets` corpse_ally target list, preserving the input
/// (world session) order and de-duplicating ids like `uniqueSkillTargets`.
pub fn mass_resurrect_targets(
    caster: MassResurrectCaster,
    candidates: &[MassResurrectCandidate],
    radius: f64,
) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for candidate in candidates {
        if is_mass_resurrect_target(radius, caster, *candidate) && !out.contains(&candidate.id) {
            out.push(candidate.id);
        }
    }
    out
}

/// Result of `DeathExperience.calculateRestoration` /
/// `Database.restoreCharacterDeathExperience` for one pending death.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeathRestoration {
    pub restore_percent: f64,
    /// `min(expLost, round(expLost * percent / 100))`: the Database
    /// `restoredExp` field (the uncapped credit).
    pub credited_exp: i64,
    /// Applied delta `max(0, totalExp - currentExp)` from
    /// `DeathExperience.calculateRestoration`.
    pub restored_exp: i64,
    pub total_exp: i64,
}

/// `DeathExperience.calculateRestoration`: `percent = clamp(restorePercent, 0, 100)`;
/// `credit = min(expLost, round(expLost * percent / 100))`;
/// `total = min(expBeforeDeath, currentExp + credit)`;
/// `restored = max(0, total - currentExp)`. Inputs are the persisted
/// non-negative EXP values; level resolution is a separate progression step.
pub fn death_restoration(
    exp_lost: i64,
    exp_before_death: i64,
    current_exp: i64,
    restore_percent: f64,
) -> DeathRestoration {
    let percent = clamp_resurrection_percent(restore_percent);
    let lost = exp_lost.max(0);
    let current = current_exp.max(0);
    let before = exp_before_death.max(0);
    let credit = js_round(lost as f64 * percent / 100.0)
        .max(0.0)
        .min(lost as f64) as i64;
    let total = before.min(current.saturating_add(credit));
    let restored = total.saturating_sub(current).max(0);
    DeathRestoration {
        restore_percent: percent,
        credited_exp: credit,
        restored_exp: restored,
        total_exp: total,
    }
}

/// `PetRuntime.revive`: `Math.round(lostExp * PetRules.clamp(recovery, 0, 100) / 100)`.
/// `PetRules.clamp` maps non-finite recovery (NaN/Infinity) to `0`; a positive
/// infinite recovery therefore restores nothing, unlike the death-restoration
/// clamp where `+Infinity` means 100%. The revived pet's level is recomputed
/// from pet stats by the pet domain; this rule only models the restored EXP.
pub fn pet_revive_restored_exp(lost_exp: i64, recovery_percent: f64) -> i64 {
    let percent = clamp_pet_recovery_percent(recovery_percent);
    let lost = lost_exp.max(0);
    js_round(lost as f64 * percent / 100.0).max(0.0) as i64
}

/// Pure model of the `character_death_experience` entitlement row for the
/// lifecycle vectors: pending deaths can be restored once or cleared without
/// EXP, and a retried death whose pending row already records the current EXP
/// is a duplicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathEntitlement {
    pub exp_before_death: i64,
    pub exp_lost: i64,
    pub exp_after_death: i64,
    pub pending: bool,
}

impl DeathEntitlement {
    /// Creates a pending entitlement from a penalized death.
    pub fn pending(exp_before_death: i64, exp_lost: i64) -> Self {
        let before = exp_before_death.max(0);
        let lost = exp_lost.max(0);
        Self {
            exp_before_death: before,
            exp_lost: lost,
            exp_after_death: before.saturating_sub(lost),
            pending: true,
        }
    }

    /// `Database.applyCharacterDeathExperience` duplicate check: a retried death
    /// on a pending row that already records the current EXP must not apply the
    /// loss twice.
    pub fn is_duplicate(&self, current_exp: i64) -> bool {
        self.pending && self.exp_after_death == current_exp
    }

    /// `Database.clearCharacterDeathExperience`: resolve without restoring EXP.
    pub fn clear(&mut self) -> bool {
        let was_pending = self.pending;
        self.pending = false;
        was_pending
    }

    /// `Database.restoreCharacterDeathExperience`: consumes a pending
    /// entitlement once; a missing or already-resolved row returns `None`.
    pub fn restore(&mut self, current_exp: i64, restore_percent: f64) -> Option<DeathRestoration> {
        if !self.pending {
            return None;
        }
        let restoration =
            death_restoration(self.exp_lost, self.exp_before_death, current_exp, restore_percent);
        self.pending = false;
        Some(restoration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn skill_base_powers_match_c4_tables_and_wit_scope() {
        assert_eq!(
            (1..=9)
                .map(|level| resurrect_base_power(1016, level).unwrap())
                .collect::<Vec<_>>(),
            RESURRECTION_BASE_POWERS.to_vec()
        );
        assert_eq!(
            (1..=6)
                .map(|level| resurrect_base_power(1254, level).unwrap())
                .collect::<Vec<_>>(),
            MASS_RESURRECTION_BASE_POWERS.to_vec()
        );
        assert_eq!(resurrect_base_power(1016, 10), None);
        assert_eq!(resurrect_base_power(1254, 7), None);
        assert_eq!(resurrect_base_power(1254, 0), None);
        assert_eq!(resurrect_base_power(2014, 1), Some(0.0));
        assert_eq!(resurrect_base_power(2049, 1), Some(100.0));
        assert_eq!(resurrect_base_power(2062, 1), Some(100.0));
        assert_eq!(resurrect_base_power(2179, 1), Some(100.0));
        assert_eq!(resurrect_base_power(2014, 2), None);
        assert_eq!(resurrect_base_power(9999, 1), None);

        assert!(resurrect_skill_uses_wit(1016));
        assert!(resurrect_skill_uses_wit(1254));
        for scroll in [2014, 2049, 2062, 2179] {
            assert!(!resurrect_skill_uses_wit(scroll));
        }

        // 1016 power 60 / WIT 23 (Elven Oracle) = 69.6%; WIT 19 floors at 60%.
        assert_close(resurrect_recovery_percent(1016, 7, 23).unwrap(), 69.6);
        assert_close(resurrect_recovery_percent(1016, 8, 19).unwrap(), 65.0);
        // 1254 power 40 / WIT 23 = 46.4%; WIT 10 floors at 40%.
        assert_close(resurrect_recovery_percent(1254, 4, 23).unwrap(), 46.4);
        assert_close(resurrect_recovery_percent(1254, 4, 10).unwrap(), 40.0);
        // Scrolls and pet 2179 are raw base power even at the highest WIT.
        assert_close(resurrect_recovery_percent(2014, 1, 99).unwrap(), 0.0);
        for scroll in [2049, 2062, 2179] {
            assert_close(resurrect_recovery_percent(scroll, 1, 99).unwrap(), 100.0);
        }
        assert_eq!(resurrect_recovery_percent(2179, 1, 10), Some(100.0));
        assert_eq!(resurrect_recovery_percent(1016, 99, 20), None);
    }

    #[test]
    fn respawn_hp_is_seventy_percent_half_up_with_one_floor() {
        assert_close(respawn_hp(1000.0), 700.0);
        assert_close(respawn_hp(3.0), 2.0); // 2.1 -> 2
        assert_close(respawn_hp(5.0), 4.0); // 3.5 -> 4 (half up)
        assert_close(respawn_hp(1.0), 1.0); // 0.7 -> 1
        assert_close(respawn_hp(0.0), 1.0);
        assert_close(respawn_hp(f64::NAN), 1.0);
    }

    #[test]
    fn mass_resurrection_selects_dead_clan_and_alliance_members_in_radius() {
        let caster = MassResurrectCaster {
            id: 1,
            clan_id: 7,
            ally_id: 11,
            x: 0.0,
            y: 0.0,
        };
        let candidate = |id, clan_id, ally_id, dead, x, y| MassResurrectCandidate {
            id,
            clan_id,
            ally_id,
            dead,
            x,
            y,
        };
        let candidates = vec![
            candidate(1, 7, 11, true, 0.0, 0.0), // caster, excluded
            candidate(2, 7, 0, true, 300.0, 0.0), // same clan, dead, in range
            candidate(3, 0, 11, true, 0.0, 900.0), // same ally, dead, boundary
            candidate(4, 7, 0, false, 10.0, 0.0), // alive, excluded
            candidate(5, 8, 0, true, 10.0, 0.0), // other clan, excluded
            candidate(6, 7, 0, true, 901.0, 0.0), // same clan, out of range
            candidate(7, 0, 11, true, 0.0, 899.5), // same ally, in range
            candidate(8, 7, 0, true, 400.0, 0.0), // same clan, in range
        ];
        assert_eq!(
            mass_resurrect_targets(caster, &candidates, MASS_RESURRECTION_RADIUS),
            vec![2, 3, 7, 8]
        );
        // radius <= 0 means no radius filter, matching JS `radius > 0 && ...`.
        assert_eq!(
            mass_resurrect_targets(caster, &candidates, 0.0),
            vec![2, 3, 6, 7, 8]
        );
        let far = vec![candidate(9, 7, 0, true, 5000.0, 0.0)];
        assert!(mass_resurrect_targets(caster, &far, MASS_RESURRECTION_RADIUS).is_empty());
        assert_eq!(mass_resurrect_targets(caster, &far, 0.0), vec![9]);
        // A caster without clan or alliance matches nobody.
        let lone = MassResurrectCaster {
            clan_id: 0,
            ally_id: 0,
            ..caster
        };
        assert!(mass_resurrect_targets(lone, &candidates, MASS_RESURRECTION_RADIUS).is_empty());
        // Dead same-clan candidate with duplicate id appears once.
        let dupes = vec![
            candidate(2, 7, 0, true, 300.0, 0.0),
            candidate(2, 7, 0, true, 300.0, 0.0),
        ];
        assert_eq!(mass_resurrect_targets(caster, &dupes, MASS_RESURRECTION_RADIUS), vec![2]);
    }

    #[test]
    fn death_restoration_matches_js_formula_and_caps() {
        // 40% of 2297 = 918.8 -> 919; total = 52703 + 919 = 53622.
        let r = death_restoration(2_297, 55_000, 52_703, 40.0);
        assert_eq!((r.credited_exp, r.restored_exp, r.total_exp), (919, 919, 53_622));
        assert_close(r.restore_percent, 40.0);
        // 50% of 2297 = 1148.5 -> 1149 (JS half-up tie).
        let tie = death_restoration(2_297, 55_000, 52_703, 50.0);
        assert_eq!((tie.credited_exp, tie.restored_exp, tie.total_exp), (1_149, 1_149, 53_852));
        // 100% restores the full loss but never exceeds expBeforeDeath.
        let full = death_restoration(2_297, 55_000, 52_703, 100.0);
        assert_eq!((full.credited_exp, full.restored_exp, full.total_exp), (2_297, 2_297, 55_000));
        let capped = death_restoration(2_297, 55_000, 54_900, 100.0);
        // Database reports the credit (2297); the applied delta is only 100.
        assert_eq!((capped.credited_exp, capped.restored_exp, capped.total_exp), (2_297, 100, 55_000));
        // 0%, negative, NaN and out-of-range percentages clamp like JS.
        assert_eq!(death_restoration(2_297, 55_000, 52_703, 0.0).restored_exp, 0);
        assert_eq!(death_restoration(2_297, 55_000, 52_703, -25.0).restored_exp, 0);
        assert_eq!(death_restoration(2_297, 55_000, 52_703, f64::NAN).restored_exp, 0);
        let over = death_restoration(2_297, 55_000, 52_703, 150.0);
        assert_eq!(over.restored_exp, 2_297);
        assert_close(over.restore_percent, 100.0);
        let inf = death_restoration(2_297, 55_000, 52_703, f64::INFINITY);
        assert_eq!(inf.restored_exp, 2_297);
        assert_close(inf.restore_percent, 100.0);
        // A current EXP above expBeforeDeath yields no restoration.
        let weird = death_restoration(2_297, 55_000, 56_000, 100.0);
        assert_eq!((weird.credited_exp, weird.restored_exp, weird.total_exp), (2_297, 0, 55_000));
    }

    #[test]
    fn pet_revive_restore_rounds_like_js_and_clamps_recovery() {
        assert_eq!(pet_revive_restored_exp(2_297, 0.0), 0);
        assert_eq!(pet_revive_restored_exp(2_297, 50.0), 1_149);
        assert_eq!(pet_revive_restored_exp(2_297, 100.0), 2_297);
        assert_eq!(pet_revive_restored_exp(2_297, 150.0), 2_297);
        assert_eq!(pet_revive_restored_exp(2_297, -10.0), 0);
        assert_eq!(pet_revive_restored_exp(2_297, f64::NAN), 0);
        // PetRules.clamp maps every non-finite value to the minimum 0, so
        // +Infinity restores nothing (contrast with death restoration +Inf -> 100%).
        assert_eq!(pet_revive_restored_exp(2_297, f64::INFINITY), 0);
        assert_eq!(pet_revive_restored_exp(2_297, f64::NEG_INFINITY), 0);
        assert_eq!(pet_revive_restored_exp(0, 100.0), 0);
        assert_eq!(pet_revive_restored_exp(1, 50.0), 1); // 0.5 -> 1
        assert_eq!(pet_revive_restored_exp(3, 50.0), 2); // 1.5 -> 2
    }

    #[test]
    fn death_entitlement_is_single_use_clearable_and_duplicate_aware() {
        let mut entitlement = DeathEntitlement::pending(55_000, 2_297);
        assert!(entitlement.pending);
        assert_eq!(entitlement.exp_after_death, 52_703);
        // A retried death on the pending row at the same current EXP is a duplicate.
        assert!(entitlement.is_duplicate(52_703));
        assert!(!entitlement.is_duplicate(50_000));
        // First resurrection consumes the entitlement; a second restore is a no-op.
        let restored = entitlement.restore(52_703, 40.0).expect("first restore");
        assert_eq!((restored.credited_exp, restored.restored_exp, restored.total_exp), (919, 919, 53_622));
        assert!(!entitlement.pending);
        assert!(entitlement.restore(53_622, 100.0).is_none());
        assert!(!entitlement.is_duplicate(53_622));
        // Clearing a pending row resolves it without restoring EXP.
        let mut cleared = DeathEntitlement::pending(55_000, 2_297);
        assert!(cleared.clear());
        assert!(!cleared.clear());
        assert!(cleared.restore(52_703, 100.0).is_none());
        // A non-pending row is not a duplicate and cannot be restored.
        let already_clear = DeathEntitlement {
            pending: false,
            ..DeathEntitlement::pending(55_000, 2_297)
        };
        assert!(!already_clear.is_duplicate(52_703));
    }
}
