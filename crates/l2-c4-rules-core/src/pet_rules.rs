#![forbid(unsafe_code)]
//! Pure safe Rust Chronicle 4 pet reward, penalty, XP cap, and death-loss rules.
//!
//! Single source of truth shared by `crates/l2-server` and `crates/l2-c4-conformance`.

/// Maximum 2D distance for legacy L2Solo DEC-7 `pet.damage_share` conformance vectors.
pub const PET_DAMAGE_SHARE_MAX_DISTANCE: f64 = 2500.0;

/// Chronicle 4 strict 3D EXP-share radius between a pet and a slain monster.
pub const PET_EXP_SHARE_RADIUS_3D: f64 = 1500.0;

/// Chronicle 4 dead pet corpse vanish window in milliseconds (20 minutes = 1,200 s).
/// If not resurrected before expiry, the corpse and its control item disappear permanently.
pub const PET_CORPSE_VANISH_MS: u64 = 1_200_000;

/// Chronicle 4 pet starvation warning delay (240 s before the 300 s deletion threshold).
pub const PET_STARVATION_WARN_MS: u64 = 240_000;

/// Chronicle 4 pet starvation vanish delay (300 s at zero fullness).
pub const PET_STARVATION_DELETE_MS: u64 = 300_000;

/// Chronicle 4 pet recall delay when owner remains offline (60 s).
pub const PET_OFFLINE_OWNER_RECALL_MS: u64 = 60_000;

/// Chronicle 4 pet hunger stat-penalty multiplier below 50% fullness (`0.5`).
pub const PET_HUNGRY_STAT_MULTIPLIER: f64 = 0.5;

/// Chronicle 4 pet autofeed trigger percentage (`< 55%` of max fullness).
pub const PET_AUTOFEED_THRESHOLD_PCT: i64 = 55;

/// Chronicle 4 pet system message IDs for hunger and starvation transitions.
pub const SYSMSG_PET_STARVED_AWAY: i32 = 593;
pub const SYSMSG_PET_HUNGRY: i32 = 595;
pub const SYSMSG_PET_NOT_HUNGRY: i32 = 596;
pub const SYSMSG_PET_STARVING_WARNING: i32 = 597;
pub const SYSMSG_PET_ATE_FOOD: i32 = 1527;

/// Returns `true` when a pet's fullness is strictly below 50% (`hungry` stat penalty applies).
#[inline]
pub fn is_pet_hungry_fullness(fed: i64, max_fed: i64) -> bool {
    max_fed > 0 && fed.saturating_mul(2) < max_fed
}

/// Returns the combat stat multiplier for a pet given its fullness (`0.5` when hungry, `1.0` otherwise).
#[inline]
pub fn pet_hunger_stat_multiplier(fed: i64, max_fed: i64) -> f64 {
    if is_pet_hungry_fullness(fed, max_fed) {
        PET_HUNGRY_STAT_MULTIPLIER
    } else {
        1.0
    }
}

/// Returns `true` when a pet should attempt automatic feeding from its inventory (`< 55%`).
#[inline]
pub fn should_pet_autofeed_fullness(fed: i64, max_fed: i64) -> bool {
    max_fed > 0 && fed.saturating_mul(100) < max_fed.saturating_mul(PET_AUTOFEED_THRESHOLD_PCT)
}

/// Lifecycle action evaluated from a pet's starvation duration and owner presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetHungerAction {
    None,
    WarnStarving,
    DeleteStarved,
    RecallOfflineOwner,
}

/// Evaluates pet starvation / offline-owner recall transitions with explicit warn/delete delays.
#[inline]
pub fn evaluate_pet_hunger_lifecycle_with_delays(
    fed: i64,
    starving_elapsed_ms: Option<u64>,
    warning_sent: bool,
    owner_offline_elapsed_ms: Option<u64>,
    warn_delay_ms: u64,
    delete_delay_ms: u64,
) -> PetHungerAction {
    if owner_offline_elapsed_ms.is_some_and(|ms| ms >= PET_OFFLINE_OWNER_RECALL_MS) {
        return PetHungerAction::RecallOfflineOwner;
    }
    if fed <= 0
        && let Some(elapsed) = starving_elapsed_ms
    {
        if elapsed >= delete_delay_ms {
            return PetHungerAction::DeleteStarved;
        }
        if elapsed >= warn_delay_ms && !warning_sent {
            return PetHungerAction::WarnStarving;
        }
    }
    PetHungerAction::None
}

/// Exact ECMAScript `Math.round(x)` semantics (ties round toward `+infinity`).
#[inline]
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// `PetRules.clamp(n, 0, 100)`: finite values clamp into `[0, 100]`, while
/// non-finite values fall back to `0.0`.
#[inline]
pub fn clamp_pet_recovery_percent(percent: f64) -> f64 {
    if percent.is_finite() {
        percent.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Restored EXP when reviving a dead pet with `recovery_percent` (0..=100).
#[inline]
pub fn pet_revive_restored_exp(lost_exp: i64, recovery_percent: f64) -> i64 {
    let percent = clamp_pet_recovery_percent(recovery_percent);
    let lost = lost_exp.max(0);
    js_round(lost as f64 * percent / 100.0).max(0.0) as i64
}

/// Lookup pet level from a sorted `(level, exp)` stats table.
pub fn pet_level_for_exp(table: &[(i64, i64)], exp: i64) -> i64 {
    let mut lv = table.first().map(|&(l, _)| l).unwrap_or(1);
    for &(row_lv, row_exp) in table {
        if exp >= row_exp {
            lv = row_lv;
        } else {
            break;
        }
    }
    lv
}

/// Maximum accepted pet EXP for a sorted `(level, exp)` stats table (`last.exp - 1`).
#[inline]
pub fn pet_max_exp(table: &[(i64, i64)]) -> i64 {
    table.last().map(|&(_, e)| e.saturating_sub(1)).unwrap_or(0)
}

/// EXP interval for `level` in a sorted `(level, exp)` stats table (requires len >= 2).
pub fn pet_level_interval(table: &[(i64, i64)], level: i64) -> Option<u128> {
    if table.len() < 2 {
        return None;
    }
    let safe_level = level.max(1);
    let idx = table.iter().position(|&(l, _)| l == safe_level);
    let interval = match idx {
        Some(i) if i + 1 < table.len() => table[i + 1].1.saturating_sub(table[i].1),
        Some(i) => table[i].1.saturating_sub(table[i - 1].1),
        None if safe_level < table[0].0 => table[1].1.saturating_sub(table[0].1),
        None => {
            let last = table.len() - 1;
            table[last].1.saturating_sub(table[last - 1].1)
        }
    };
    Some(interval.max(0) as u128)
}

/// Fixed owner EXP share percentage (`getExpType`) for owner-share pets:
/// - Baby Buffalo / Cougar / Kookaburra (`12780..=12782`): 70% below Lv20, 90% at Lv20+.
/// - Sin Eater (`12564`): 0% (takes 100% of owner's EXP).
/// - Wolf, Hatchlings, Striders: `None` (damage-share pets).
#[inline]
pub fn pet_get_exp_type_pct(npc_id: i64, level: i64) -> Option<i64> {
    match npc_id {
        12780 | 12781 | 12782 => Some(if level < 20 { 70 } else { 90 }),
        12564 => Some(0),
        _ => None,
    }
}

/// Returns `(exp_type_pct, owner_share_pct, pet_share_pct)` for a pet `npc_id` and `level`.
#[inline]
pub fn pet_owner_share_pct(npc_id: i64, level: i64) -> (Option<i64>, f64, f64) {
    let exp_type_pct = pet_get_exp_type_pct(npc_id, level);
    let owner_share_pct = exp_type_pct.map_or(1.0, |p| p as f64 / 100.0);
    let pet_share_pct = 1.0 - owner_share_pct;
    (exp_type_pct, owner_share_pct, pet_share_pct)
}

/// Party-mode owner/pet share split when a member has a pet.
/// Uses explicit `get_exp_type_pct` when present, otherwise derives the split
/// from `pet_damage / avg_member_damage`.
#[inline]
pub fn pet_party_owner_share(
    get_exp_type_pct: Option<f64>,
    pet_damage: f64,
    avg_member_damage: f64,
) -> (f64, f64) {
    let owner_share = match get_exp_type_pct.filter(|v| v.is_finite()) {
        Some(pct) => (pct / 100.0).clamp(0.0, 1.0),
        None => {
            let pet_dmg = if pet_damage.is_finite() {
                pet_damage.max(0.0)
            } else {
                0.0
            };
            if avg_member_damage.is_finite() && avg_member_damage > 0.0 {
                (1.0 - pet_dmg / avg_member_damage).clamp(0.0, 1.0)
            } else {
                1.0
            }
        }
    };
    (owner_share, 1.0 - owner_share)
}

/// Pet level-gap penalty multiplier when `pet_level > mob_level`:
/// - `diff <= 5`: `1.0`
/// - `6..=8`: `1.0 - diff * 0.1`
/// - `diff >= 9`: `0.0`
#[inline]
pub fn pet_owner_share_level_penalty(pet_level: i64, mob_level: i64) -> f64 {
    let diff = pet_level.saturating_sub(mob_level);
    if diff <= 5 {
        1.0
    } else if diff >= 9 {
        0.0
    } else {
        1.0 - diff as f64 * 0.1
    }
}

/// Input parameters for splitting a player's EXP/SP reward between owner and pet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetOwnerSplitInput {
    pub exp: f64,
    pub sp: f64,
    pub pet_present: bool,
    pub owner_share: f64,
    pub servitor_penalty: f64,
    pub exp_rate: f64,
    pub sp_rate: f64,
    pub exp_mul: f64,
}

/// Result of splitting a player's EXP/SP reward between owner and pet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetOwnerSplitOutput {
    pub effective_owner_share: f64,
    pub effective_pet_share: f64,
    pub owner_exp_base: f64,
    pub owner_sp_base: f64,
    pub pet_exp_base: f64,
    pub pet_sp_base: f64,
    pub owner_exp: i64,
    pub pet_exp: i64,
    pub owner_sp: i64,
    pub pet_sp: i64,
}

/// Shared internal split computation clamping negative `exp`/`sp` to `0.0`.
#[inline]
#[allow(clippy::too_many_arguments)]
fn pet_owner_split_impl(
    exp: f64,
    sp: f64,
    eff_owner: f64,
    eff_pet: f64,
    servitor_penalty: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_mul: f64,
) -> PetOwnerSplitOutput {
    let e = if exp.is_finite() { exp.max(0.0) } else { 0.0 };
    let s = if sp.is_finite() { sp.max(0.0) } else { 0.0 };
    let pen = if servitor_penalty.is_finite() {
        servitor_penalty.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let er = if exp_rate.is_finite() { exp_rate.max(0.0) } else { 0.0 };
    let sr = if sp_rate.is_finite() { sp_rate.max(0.0) } else { 0.0 };
    let em = if exp_mul.is_finite() { exp_mul.max(0.0) } else { 0.0 };
    let owner_exp_base = e * eff_owner * (1.0 - pen);
    let owner_sp_base = s * eff_owner;
    let pet_exp_base = e * eff_pet;
    let pet_sp_base = s * eff_pet;
    PetOwnerSplitOutput {
        effective_owner_share: eff_owner,
        effective_pet_share: eff_pet,
        owner_exp_base,
        owner_sp_base,
        pet_exp_base,
        pet_sp_base,
        owner_exp: (owner_exp_base * er * em).trunc() as i64,
        pet_exp: (pet_exp_base * er * em).trunc() as i64,
        owner_sp: (owner_sp_base * sr * em).trunc() as i64,
        pet_sp: (pet_sp_base * sr * em).trunc() as i64,
    }
}

/// Splits base EXP/SP between an owner and their pet, applying optional servitor
/// EXP penalty to the owner and scaling final integer awards by rate/multiplier.
#[inline]
pub fn pet_owner_split(input: PetOwnerSplitInput) -> PetOwnerSplitOutput {
    let eff_owner = if input.pet_present {
        if input.owner_share.is_finite() {
            input.owner_share.clamp(0.0, 1.0)
        } else {
            1.0
        }
    } else {
        1.0
    };
    let eff_pet = 1.0 - eff_owner;
    pet_owner_split_impl(
        input.exp,
        input.sp,
        eff_owner,
        eff_pet,
        input.servitor_penalty,
        input.exp_rate,
        input.sp_rate,
        input.exp_mul,
    )
}

/// Splits base EXP/SP using the pet's exact fraction `pet_share` directly,
/// avoiding IEEE-754 drift from `1.0 - (1.0 - pet_share)` when callers supply
/// an exact fraction (note `pet_owner_share_pct().2` still carries `1.0 - p/100.0`).
#[inline]
pub fn pet_owner_split_with_pet_share(
    exp: f64,
    sp: f64,
    pet_share: f64,
    servitor_penalty: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_mul: f64,
) -> PetOwnerSplitOutput {
    let eff_pet = if pet_share.is_finite() {
        pet_share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let eff_owner = 1.0 - eff_pet;
    pet_owner_split_impl(
        exp,
        sp,
        eff_owner,
        eff_pet,
        servitor_penalty,
        exp_rate,
        sp_rate,
        exp_mul,
    )
}

/// Damage-share entry for one pet that damaged a slain NPC.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetDamageShareEntry {
    pub npc_id: i64,
    pub pet_level: i64,
    pub damage: f64,
    pub recorded_hp: Option<f64>,
    pub distance: f64,
}

/// Computed damage-share award for a single pet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetDamageShareAward {
    pub npc_id: i64,
    pub share: f64,
    pub consumed: bool,
    pub awarded: bool,
    pub exp_base: f64,
    pub sp_base: f64,
    pub exp: i64,
    pub sp: i64,
}

/// Aggregate result of distributing NPC damage-share rewards to pets.
#[derive(Debug, Clone, PartialEq)]
pub struct PetDamageShareOutcome {
    pub awards: Vec<PetDamageShareAward>,
    pub used: f64,
    pub remaining: f64,
    pub party_exp_base: f64,
    pub party_sp_base: f64,
}

/// Computes sequential pet damage-share awards and the remaining EXP/SP pool
/// for the player/party (`pet.damage_share`).
pub fn compute_pet_damage_shares(
    npc_max_hp: f64,
    mob_level: i64,
    adjusted_exp: f64,
    base_sp: f64,
    pets: &[PetDamageShareEntry],
) -> PetDamageShareOutcome {
    let mut remaining = 1.0_f64;
    let mut used = 0.0_f64;
    let mut awards = Vec::with_capacity(pets.len());
    for p in pets {
        let raw_dmg = p.damage.max(0.0);
        let capped_dmg = p
            .recorded_hp
            .map_or(raw_dmg, |rh| raw_dmg.min(rh.max(0.0)));
        let share = if npc_max_hp > 0.0 {
            (capped_dmg / npc_max_hp).min(remaining).max(0.0)
        } else {
            0.0
        };
        used += share;
        remaining = (remaining - share).max(0.0);
        let awarded = p.distance <= PET_DAMAGE_SHARE_MAX_DISTANCE
            && pet_get_exp_type_pct(p.npc_id, p.pet_level).is_none();
        let penalty = pet_owner_share_level_penalty(p.pet_level, mob_level);
        let exp_base = if awarded {
            adjusted_exp * share * penalty
        } else {
            0.0
        };
        let sp_base = if awarded {
            base_sp * share * penalty
        } else {
            0.0
        };
        awards.push(PetDamageShareAward {
            npc_id: p.npc_id,
            share,
            consumed: true,
            awarded,
            exp_base,
            sp_base,
            exp: js_round(exp_base) as i64,
            sp: js_round(sp_base) as i64,
        });
    }
    PetDamageShareOutcome {
        awards,
        used,
        remaining,
        party_exp_base: adjusted_exp * remaining,
        party_sp_base: base_sp * remaining,
    }
}

/// Result of applying pet XP/SP rates and caps (`pet.xp_rates_and_caps`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PetXpRatesOutcome {
    pub exp_gain: i64,
    pub sp_gain: i64,
    pub exp_after: i64,
    pub sp_after: i64,
    pub level: i64,
    pub max_exp: i64,
}

/// Applies EXP/SP rate multipliers and actor `exp_mul` to fractional base gains
/// *before* rounding to `i64` (preserving values such as `0.4 * 10.0 = 4`).
/// Returns `current_exp` unchanged when `table` is empty.
#[allow(clippy::too_many_arguments)]
pub fn apply_pet_xp_gain_f64(
    table: &[(i64, i64)],
    current_exp: i64,
    current_sp: i64,
    gain_exp_base: f64,
    gain_sp_base: f64,
    exp_rate: f64,
    sp_rate: f64,
    exp_mul: f64,
) -> PetXpRatesOutcome {
    let cur_exp = current_exp.max(0);
    let cur_sp = current_sp.max(0);
    if table.is_empty() {
        return PetXpRatesOutcome {
            exp_gain: 0,
            sp_gain: 0,
            exp_after: cur_exp,
            sp_after: cur_sp,
            level: 1,
            max_exp: cur_exp,
        };
    }
    let max_exp = pet_max_exp(table);
    let safe_base_exp = if gain_exp_base.is_finite() {
        gain_exp_base.max(0.0)
    } else {
        0.0
    };
    let safe_base_sp = if gain_sp_base.is_finite() {
        gain_sp_base.max(0.0)
    } else {
        0.0
    };
    let safe_exp_rate = if exp_rate.is_finite() {
        exp_rate.max(0.0)
    } else {
        0.0
    };
    let safe_sp_rate = if sp_rate.is_finite() {
        sp_rate.max(0.0)
    } else {
        0.0
    };
    let safe_exp_mul = if exp_mul.is_finite() {
        exp_mul.max(0.0)
    } else {
        0.0
    };
    let exp_gain = js_round(safe_base_exp * safe_exp_rate * safe_exp_mul).max(0.0) as i64;
    let sp_gain = js_round(safe_base_sp * safe_sp_rate * safe_exp_mul).max(0.0) as i64;
    let exp_after = cur_exp.saturating_add(exp_gain).min(max_exp);
    let sp_after = cur_sp
        .saturating_add(sp_gain)
        .min(i64::from(i32::MAX));
    let level = pet_level_for_exp(table, exp_after);
    PetXpRatesOutcome {
        exp_gain,
        sp_gain,
        exp_after,
        sp_after,
        level,
        max_exp,
    }
}

/// Half-basis-point factor for pet death EXP loss (linear ramp 2000 -> 800).
/// Divided by `10_000` (20% at Lv1 down to 8% at Lv49+, twice player death loss).
#[inline]
pub fn pet_death_exp_loss_half_bps(level: u32) -> u32 {
    let lv = level.max(1);
    2000u32.saturating_sub((lv - 1).saturating_mul(25)).max(800)
}

/// Returns `true` iff a pet death qualifies for the Chronicle 4 1/4 EXP-loss
/// reduction: active clan war or active siege battlefield only (never ordinary
/// PvP flag, peace zone, or safe cell).
#[inline]
pub fn pet_death_war_or_siege_applies(
    peace_zone: bool,
    safe_cell: bool,
    clan_war: bool,
    siege_battlefield: bool,
) -> bool {
    !peace_zone && !safe_cell && (clan_war || siege_battlefield)
}

/// Input parameters for computing a pet's death EXP loss (`pet.death_loss`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetDeathLossInput {
    pub level: i64,
    pub exp_before: i64,
    pub peace_zone: bool,
    /// True iff the 1/4 war-or-siege reduction applies (see `pet_death_war_or_siege_applies`).
    pub pvp_flag: bool,
    pub safe_cell: bool,
    pub recovery: f64,
}

/// Result of computing a pet's death EXP loss and optional revive preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetDeathLossOutcome {
    pub peace_exempt: bool,
    pub quarter_applied: bool,
    pub base_loss: i64,
    pub death_loss: i64,
    pub lost_exp: i64,
    pub exp_after: i64,
    pub level_after: i64,
    pub recovery: f64,
    pub restored: i64,
    pub exp_after_revive: i64,
    pub level_after_revive: i64,
}

/// Computes C4 pet death EXP loss using the pet's sorted `(level, exp)` table.
/// Returns `None` if `table.len() < 2`.
pub fn compute_pet_death_loss(
    table: &[(i64, i64)],
    input: PetDeathLossInput,
) -> Option<PetDeathLossOutcome> {
    let interval = pet_level_interval(table, input.level)?;
    let safe_level = input.level.clamp(1, i64::from(u32::MAX));
    let half_bps = u128::from(pet_death_exp_loss_half_bps(safe_level as u32));
    let base_loss = ((interval * half_bps) / 10_000).min(i64::MAX as u128) as i64;
    let recovery = clamp_pet_recovery_percent(input.recovery);

    let peace_exempt = input.peace_zone;
    let quarter_applied = !input.peace_zone && !input.safe_cell && input.pvp_flag;
    let death_loss = if input.peace_zone || input.safe_cell {
        0
    } else if input.pvp_flag {
        base_loss / 4
    } else {
        base_loss
    };
    let safe_exp = input.exp_before.max(0);
    let lost_exp = death_loss.min(safe_exp);
    let exp_after = safe_exp - lost_exp;
    let level_after = pet_level_for_exp(table, exp_after);
    let restored = pet_revive_restored_exp(lost_exp, recovery);
    let exp_after_revive = exp_after.saturating_add(restored);
    let level_after_revive = pet_level_for_exp(table, exp_after_revive);

    Some(PetDeathLossOutcome {
        peace_exempt,
        quarter_applied,
        base_loss,
        death_loss,
        lost_exp,
        exp_after,
        level_after,
        recovery,
        restored,
        exp_after_revive,
        level_after_revive,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TABLE: &[(i64, i64)] = &[
        (1, 0),
        (2, 636),
        (3, 798),
        (4, 1236),
        (5, 2158),
        (6, 3836),
    ];

    #[test]
    fn owner_share_and_party_share_match_c4() {
        assert_eq!(pet_owner_share_pct(12077, 1), (None, 1.0, 0.0));
        assert_eq!(pet_owner_share_pct(12564, 55), (Some(0), 0.0, 1.0));
        assert_eq!(pet_owner_share_pct(12780, 19), (Some(70), 0.7, 0.30000000000000004));
        assert_eq!(pet_owner_share_pct(12781, 20), (Some(90), 0.9, 0.09999999999999998));
        assert_eq!(pet_party_owner_share(Some(70.0), 50.0, 100.0), (0.7, 0.30000000000000004));
        assert!((pet_party_owner_share(None, 25.0, 100.0).0 - 0.75).abs() < 1e-12);
        assert_eq!(pet_party_owner_share(None, 150.0, 100.0), (0.0, 1.0));
        assert_eq!(pet_party_owner_share(None, 50.0, 0.0), (1.0, 0.0));
        assert!((PET_EXP_SHARE_RADIUS_3D - 1500.0).abs() < 1e-12);
        assert!(!pet_death_war_or_siege_applies(false, false, false, false));
        assert!(pet_death_war_or_siege_applies(false, false, true, false));
        assert!(pet_death_war_or_siege_applies(false, false, false, true));
        assert!(!pet_death_war_or_siege_applies(true, false, true, true));
        assert!(!pet_death_war_or_siege_applies(false, true, true, true));
    }

    #[test]
    fn owner_split_applies_servitor_penalty_and_rates() {
        let out = pet_owner_split(PetOwnerSplitInput {
            exp: 100.0,
            sp: 10.0,
            pet_present: true,
            owner_share: 0.7,
            servitor_penalty: 0.0,
            exp_rate: 2.0,
            sp_rate: 3.0,
            exp_mul: 1.5,
        });
        assert!((out.owner_exp_base - 70.0).abs() < 1e-12);
        assert!((out.pet_exp_base - 30.0).abs() < 1e-12);
        assert_eq!(out.owner_exp, 210);
        assert_eq!(out.pet_exp, 90);
        assert_eq!(out.owner_sp, 31);
        assert_eq!(out.pet_sp, 13);
    }

    #[test]
    fn level_penalty_brackets() {
        assert_eq!(pet_owner_share_level_penalty(15, 10), 1.0);
        assert!((pet_owner_share_level_penalty(16, 10) - 0.4).abs() < 1e-12);
        assert!((pet_owner_share_level_penalty(17, 10) - 0.3).abs() < 1e-12);
        assert!((pet_owner_share_level_penalty(18, 10) - 0.2).abs() < 1e-12);
        assert_eq!(pet_owner_share_level_penalty(19, 10), 0.0);
    }

    #[test]
    fn damage_share_caps_overkill_and_excludes_owner_share_pets() {
        let out = compute_pet_damage_shares(
            100.0,
            10,
            200.0,
            20.0,
            &[
                PetDamageShareEntry {
                    npc_id: 12077,
                    pet_level: 10,
                    damage: 60.0,
                    recorded_hp: Some(40.0),
                    distance: 100.0,
                },
                PetDamageShareEntry {
                    npc_id: 12780,
                    pet_level: 10,
                    damage: 20.0,
                    recorded_hp: Some(20.0),
                    distance: 100.0,
                },
                PetDamageShareEntry {
                    npc_id: 12077,
                    pet_level: 10,
                    damage: 20.0,
                    recorded_hp: None,
                    distance: 3000.0,
                },
            ],
        );
        assert!((out.used - 0.8).abs() < 1e-12);
        assert!((out.remaining - 0.2).abs() < 1e-12);
        assert!(out.awards[0].awarded);
        assert_eq!(out.awards[0].exp, 80);
        assert_eq!(out.awards[0].sp, 8);
        assert!(!out.awards[1].awarded);
        assert_eq!(out.awards[1].exp, 0);
        assert!(!out.awards[2].awarded);
        assert_eq!(out.awards[2].exp, 0);
        assert!((out.party_exp_base - 40.0).abs() < 1e-12);
    }

    #[test]
    fn xp_rates_and_caps_clamp_to_max_exp() {
        let out = apply_pet_xp_gain_f64(SAMPLE_TABLE, 1000, 5, 5000.0, 10.0, 2.0, 3.0, 1.0);
        assert_eq!(out.max_exp, 3835);
        assert_eq!(out.exp_gain, 10000);
        assert_eq!(out.sp_gain, 30);
        assert_eq!(out.exp_after, 3835);
        assert_eq!(out.sp_after, 35);
        assert_eq!(out.level, 5);
    }

    #[test]
    fn death_loss_handles_normal_pvp_and_peace_zone() {
        let normal = compute_pet_death_loss(
            SAMPLE_TABLE,
            PetDeathLossInput {
                level: 1,
                exp_before: 500,
                peace_zone: false,
                pvp_flag: false,
                safe_cell: false,
                recovery: 100.0,
            },
        )
        .unwrap();
        // interval = 636, half_bps = 2000 -> (636 * 2000) / 10000 = 127
        assert_eq!(normal.base_loss, 127);
        assert_eq!(normal.death_loss, 127);
        assert_eq!(normal.exp_after, 373);
        assert_eq!(normal.restored, 127);
        assert_eq!(normal.exp_after_revive, 500);

        let pvp = compute_pet_death_loss(
            SAMPLE_TABLE,
            PetDeathLossInput {
                level: 1,
                exp_before: 500,
                peace_zone: false,
                pvp_flag: true,
                safe_cell: false,
                recovery: 0.0,
            },
        )
        .unwrap();
        assert!(pvp.quarter_applied);
        assert_eq!(pvp.death_loss, 31);

        let peace = compute_pet_death_loss(
            SAMPLE_TABLE,
            PetDeathLossInput {
                level: 1,
                exp_before: 500,
                peace_zone: true,
                pvp_flag: false,
                safe_cell: false,
                recovery: 0.0,
            },
        )
        .unwrap();
        assert!(peace.peace_exempt);
        assert_eq!(peace.death_loss, 0);
        assert_eq!(peace.exp_after, 500);
    }

    #[test]
    fn extreme_inputs_are_hardened_and_fractional_gain_is_preserved() {
        assert_eq!(pet_party_owner_share(Some(f64::NAN), 50.0, 100.0), (0.5, 0.5));
        assert_eq!(pet_party_owner_share(None, f64::NAN, 100.0), (1.0, 0.0));
        let split_nan = pet_owner_split(PetOwnerSplitInput {
            exp: f64::NAN,
            sp: f64::INFINITY,
            pet_present: true,
            owner_share: f64::NAN,
            servitor_penalty: f64::NAN,
            exp_rate: f64::NAN,
            sp_rate: f64::INFINITY,
            exp_mul: f64::NAN,
        });
        assert!(split_nan.effective_owner_share.is_finite());
        assert_eq!(split_nan.owner_exp, 0);
        assert_eq!(split_nan.pet_exp, 0);

        let empty_out = apply_pet_xp_gain_f64(&[], 420, 9, 100.0, 5.0, 2.0, 2.0, 1.0);
        assert_eq!(empty_out.exp_after, 420);
        assert_eq!(empty_out.sp_after, 9);

        let frac_out = apply_pet_xp_gain_f64(SAMPLE_TABLE, 100, 1, 0.4, 0.25, 10.0, 4.0, 2.0);
        assert_eq!(frac_out.exp_gain, 8);
        assert_eq!(frac_out.sp_gain, 2);
        assert_eq!(frac_out.exp_after, 108);

        let huge_lv = compute_pet_death_loss(
            SAMPLE_TABLE,
            PetDeathLossInput {
                level: i64::MAX,
                exp_before: 1000,
                peace_zone: false,
                pvp_flag: false,
                safe_cell: false,
                recovery: 0.0,
            },
        )
        .unwrap();
        assert!(huge_lv.base_loss > 0);

        let exact = pet_owner_split_with_pet_share(1300.0, 130.0, 0.1, 0.0, 1.0, 1.0, 1.0);
        assert_eq!((exact.pet_exp, exact.pet_sp, exact.owner_exp, exact.owner_sp), (130, 13, 1170, 117));
        let neg = pet_owner_split_with_pet_share(-50.0, -10.0, 2.0, -0.5, f64::NAN, 1.0, 1.0);
        assert_eq!((neg.owner_exp, neg.pet_exp, neg.owner_sp, neg.pet_sp), (0, 0, 0, 0));
    }

    #[test]
    fn pet_hunger_thresholds_autofeed_lifecycle_and_corpse_vanish() {
        assert!(is_pet_hungry_fullness(49, 100));
        assert!(!is_pet_hungry_fullness(50, 100));
        assert!(!is_pet_hungry_fullness(0, 0));
        assert_eq!(pet_hunger_stat_multiplier(49, 100), 0.5);
        assert_eq!(pet_hunger_stat_multiplier(50, 100), 1.0);

        assert!(should_pet_autofeed_fullness(54, 100));
        assert!(!should_pet_autofeed_fullness(55, 100));
        assert!(!should_pet_autofeed_fullness(0, 0));

        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(10, Some(300_000), false, None, PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::None);
        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(0, Some(239_999), false, None, PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::None);
        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(0, Some(240_000), false, None, PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::WarnStarving);
        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(0, Some(240_000), true, None, PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::None);
        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(0, Some(300_000), true, None, PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::DeleteStarved);
        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(0, Some(300_000), false, Some(59_999), PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::DeleteStarved);
        assert_eq!(evaluate_pet_hunger_lifecycle_with_delays(0, Some(300_000), false, Some(60_000), PET_STARVATION_WARN_MS, PET_STARVATION_DELETE_MS), PetHungerAction::RecallOfflineOwner);
    }
}
