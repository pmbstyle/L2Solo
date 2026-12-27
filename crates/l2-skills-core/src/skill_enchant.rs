#![forbid(unsafe_code)]
//! Pure Chronicle 4 (Protocol 656) skill enchanting rules.
//!
//! Covers:
//! - C4 level/route encoding (`100 + step` for Power/Time/Chance, `140 + step` for Cost).
//! - Level 76+ eligibility, learn-tier success rates (76 / 77 / 78), and SP/EXP cost tiers.
//! - Secret Book of Giants (`6622`) consumption on initial `+0 -> +1` attempt only;
//!   continuation steps require SP/EXP only, and failure resets back to the base max level.
//! - Runtime scaling for enchanted power, duration, land rate, and MP consumption.

/// C4 Secret Book of Giants item ID consumed on initial `+0 -> +1` skill enchant.
pub const SECRET_BOOK_OF_GIANTS_ITEM_ID: u32 = 6622;
/// Minimum character level for C4 skill enchanting (with 3rd class transfer).
pub const MIN_SKILL_ENCHANT_PLAYER_LEVEL: i32 = 76;
/// Route 1 base offset (`101..=130` = Power / Time / Chance).
pub const SKILL_ENCHANT_ROUTE_POWER_BASE: i32 = 100;
/// Route 2 base offset (`141..=170` = Cost / MP reduction).
pub const SKILL_ENCHANT_ROUTE_COST_BASE: i32 = 140;
/// Maximum C4 enchant step per route.
pub const SKILL_ENCHANT_MAX_STEP: i32 = 30;

/// C4 skill enchant route (`+Power/+Time/+Chance` vs `+Cost`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillEnchantRoute {
    Power,
    Cost,
}

impl SkillEnchantRoute {
    #[inline]
    pub const fn level_base(self) -> i32 {
        match self {
            Self::Power => SKILL_ENCHANT_ROUTE_POWER_BASE,
            Self::Cost => SKILL_ENCHANT_ROUTE_COST_BASE,
        }
    }

    #[inline]
    pub const fn wire_level(self, step: i32) -> i32 {
        self.level_base() + step
    }
}

/// Complete C4 metadata for one next skill-enchant step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillEnchantStepInfo {
    pub skill_id: u32,
    pub target_level: i32,
    pub base_max_level: i32,
    pub route: SkillEnchantRoute,
    pub step: i32,
    pub sp_cost: i32,
    pub exp_cost: i64,
    pub success_rate_pct: i32,
    pub requires_book: bool,
}

/// Live runtime scaling multipliers/bonuses for an enchanted skill level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillEnchantScaling {
    pub power_mul: f64,
    pub mp_cost_mul: f64,
    pub duration_mul: f64,
    pub land_rate_add_pct: f64,
}

impl Default for SkillEnchantScaling {
    fn default() -> Self {
        Self {
            power_mul: 1.0,
            mp_cost_mul: 1.0,
            duration_mul: 1.0,
            land_rate_add_pct: 0.0,
        }
    }
}

/// Decodes a wire skill level into `(route, step)` when it lies in a C4 enchant range.
#[inline]
pub fn decode_enchant_level(skill_level: i32) -> Option<(SkillEnchantRoute, i32)> {
    if skill_level > SKILL_ENCHANT_ROUTE_POWER_BASE
        && skill_level <= SKILL_ENCHANT_ROUTE_POWER_BASE + SKILL_ENCHANT_MAX_STEP
    {
        return Some((
            SkillEnchantRoute::Power,
            skill_level - SKILL_ENCHANT_ROUTE_POWER_BASE,
        ));
    }
    if skill_level > SKILL_ENCHANT_ROUTE_COST_BASE
        && skill_level <= SKILL_ENCHANT_ROUTE_COST_BASE + SKILL_ENCHANT_MAX_STEP
    {
        return Some((
            SkillEnchantRoute::Cost,
            skill_level - SKILL_ENCHANT_ROUTE_COST_BASE,
        ));
    }
    None
}

/// Returns `true` when `skill_level` is an enchanted C4 level (`101..=130` or `141..=170`).
#[inline]
pub fn is_enchanted_skill_level(skill_level: i32) -> bool {
    decode_enchant_level(skill_level).is_some()
}

/// Maps any skill level (base or enchanted) back to its unenchanted base level.
#[inline]
pub fn enchant_base_level(skill_level: i32, base_max_level: i32) -> i32 {
    if is_enchanted_skill_level(skill_level) {
        base_max_level
    } else {
        skill_level
    }
}

/// Canonical C4 learn-tier level for a 1-based enchant step (`1..=3` -> 76, `4..=6` -> 77, ...).
#[inline]
pub fn enchant_step_learn_level(step: i32) -> i32 {
    let clamped = step.clamp(1, SKILL_ENCHANT_MAX_STEP);
    MIN_SKILL_ENCHANT_PLAYER_LEVEL + (clamped - 1) / 3
}

/// Canonical C4 skill-enchant success rate percentage (`1..=97`) for `(step, player_level)`.
#[inline]
pub fn skill_enchant_success_rate_pct(step: i32, player_level: i32) -> i32 {
    let tier_level = enchant_step_learn_level(step);
    let eff_player = player_level.clamp(MIN_SKILL_ENCHANT_PLAYER_LEVEL, 78);
    match eff_player - tier_level {
        d if d >= 2 => 97,
        1 => 92,
        0 => 82,
        -1 => 40,
        -2 => 10,
        _ => 1,
    }
}

/// Canonical C4 SP cost for one enchant step (tier 76/77/78+ progression).
#[inline]
pub fn skill_enchant_sp_cost(step: i32) -> i32 {
    let tier = (step.clamp(1, SKILL_ENCHANT_MAX_STEP) - 1) / 3;
    match tier {
        0 => 250_000,
        1 => 350_000,
        2 => 500_000,
        3 => 700_000,
        4 => 950_000,
        5 => 1_250_000,
        6 => 1_600_000,
        7 => 1_950_000,
        8 => 2_250_000,
        _ => 2_500_000,
    }
}

/// Canonical C4 EXP cost for one enchant step (tier 76/77/78+ progression).
#[inline]
pub fn skill_enchant_exp_cost(step: i32) -> i64 {
    let tier = (step.clamp(1, SKILL_ENCHANT_MAX_STEP) - 1) / 3;
    match tier {
        0 => 3_060_000,
        1 => 4_500_000,
        2 => 6_120_000,
        3 => 8_000_000,
        4 => 10_200_000,
        5 => 12_800_000,
        6 => 15_600_000,
        7 => 18_500_000,
        8 => 21_600_000,
        _ => 25_000_000,
    }
}

/// Returns live runtime scaling for `skill_level` (identity for unenchanted levels).
#[inline]
pub fn enchant_scaling(skill_level: i32) -> SkillEnchantScaling {
    let Some((route, step)) = decode_enchant_level(skill_level) else {
        return SkillEnchantScaling::default();
    };
    let s = f64::from(step);
    match route {
        SkillEnchantRoute::Power => SkillEnchantScaling {
            power_mul: 1.0 + 0.02 * s,
            mp_cost_mul: 1.0,
            duration_mul: 1.0 + 0.10 * s,
            land_rate_add_pct: 2.0 * s,
        },
        SkillEnchantRoute::Cost => SkillEnchantScaling {
            power_mul: 1.0,
            mp_cost_mul: (1.0 - 0.02 * s).max(0.40),
            duration_mul: 1.0,
            land_rate_add_pct: 0.0,
        },
    }
}

/// Validates and builds the exact step metadata for a requested `(skill_id, target_level)`
/// given the character's `current_level`, the skill's `base_max_level`, `player_level`,
/// and whether the skill spends MP (gating the Cost route).
pub fn resolve_enchant_step(
    skill_id: u32,
    current_level: i32,
    target_level: i32,
    base_max_level: i32,
    player_level: i32,
    has_mp_cost: bool,
) -> Option<SkillEnchantStepInfo> {
    if player_level < MIN_SKILL_ENCHANT_PLAYER_LEVEL || base_max_level <= 0 {
        return None;
    }
    let (route, target_step) = decode_enchant_level(target_level)?;
    if route == SkillEnchantRoute::Cost && !has_mp_cost {
        return None;
    }
    let requires_book = if current_level == base_max_level {
        if target_step != 1 {
            return None;
        }
        true
    } else if let Some((cur_route, cur_step)) = decode_enchant_level(current_level) {
        if cur_route != route || target_step != cur_step + 1 {
            return None;
        }
        false
    } else {
        return None;
    };
    Some(SkillEnchantStepInfo {
        skill_id,
        target_level,
        base_max_level,
        route,
        step: target_step,
        sp_cost: skill_enchant_sp_cost(target_step),
        exp_cost: skill_enchant_exp_cost(target_step),
        success_rate_pct: skill_enchant_success_rate_pct(target_step, player_level),
        requires_book,
    })
}

/// Enumerates all legal next enchant steps for one learned skill.
pub fn next_enchant_options(
    skill_id: u32,
    current_level: i32,
    base_max_level: i32,
    player_level: i32,
    has_mp_cost: bool,
) -> Vec<SkillEnchantStepInfo> {
    let mut out = Vec::with_capacity(2);
    if player_level < MIN_SKILL_ENCHANT_PLAYER_LEVEL || base_max_level <= 0 {
        return out;
    }
    if current_level == base_max_level {
        if let Some(p) = resolve_enchant_step(
            skill_id,
            current_level,
            SkillEnchantRoute::Power.wire_level(1),
            base_max_level,
            player_level,
            has_mp_cost,
        ) {
            out.push(p);
        }
        if has_mp_cost
            && let Some(c) = resolve_enchant_step(
                skill_id,
                current_level,
                SkillEnchantRoute::Cost.wire_level(1),
                base_max_level,
                player_level,
                has_mp_cost,
            )
        {
            out.push(c);
        }
    } else if let Some((route, cur_step)) = decode_enchant_level(current_level)
        && cur_step < SKILL_ENCHANT_MAX_STEP
        && let Some(next) = resolve_enchant_step(
            skill_id,
            current_level,
            route.wire_level(cur_step + 1),
            base_max_level,
            player_level,
            has_mp_cost,
        )
    {
        out.push(next);
    }
    out
}

/// Evaluates whether a skill-enchant attempt succeeds (`roll_0_1` in `[0, 1)`).
#[inline]
pub fn roll_skill_enchant(success_rate_pct: i32, roll_0_1: f64) -> bool {
    if success_rate_pct <= 0 || !roll_0_1.is_finite() || roll_0_1 < 0.0 {
        return false;
    }
    if success_rate_pct >= 100 {
        return true;
    }
    roll_0_1 * 100.0 < f64::from(success_rate_pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_encoding_progression_and_book_rules() {
        assert_eq!(decode_enchant_level(28), None);
        assert_eq!(decode_enchant_level(101), Some((SkillEnchantRoute::Power, 1)));
        assert_eq!(decode_enchant_level(130), Some((SkillEnchantRoute::Power, 30)));
        assert_eq!(decode_enchant_level(131), None);
        assert_eq!(decode_enchant_level(141), Some((SkillEnchantRoute::Cost, 1)));
        assert_eq!(decode_enchant_level(170), Some((SkillEnchantRoute::Cost, 30)));
        assert_eq!(decode_enchant_level(171), None);
        assert_eq!(enchant_base_level(101, 28), 28);
        assert_eq!(enchant_base_level(14, 28), 14);

        // Below 76 or below base max level offers no options.
        assert!(next_enchant_options(1230, 28, 28, 75, true).is_empty());
        assert!(next_enchant_options(1230, 27, 28, 76, true).is_empty());

        // At base max level: both Power (101) and Cost (141) require Secret Book of Giants.
        let opts = next_enchant_options(1230, 28, 28, 76, true);
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].target_level, 101);
        assert!(opts[0].requires_book);
        assert_eq!(opts[0].success_rate_pct, 82);
        assert_eq!(opts[1].target_level, 141);
        assert!(opts[1].requires_book);

        // At +1 Power (101): only 102 is legal, no book required, no route switch to 142.
        let cont = next_enchant_options(1230, 101, 28, 77, true);
        assert_eq!(cont.len(), 1);
        assert_eq!(cont[0].target_level, 102);
        assert!(!cont[0].requires_book);
        assert_eq!(cont[0].success_rate_pct, 92);
        assert!(resolve_enchant_step(1230, 101, 142, 28, 77, true).is_none());
        assert!(resolve_enchant_step(1230, 101, 103, 28, 77, true).is_none());

        // Scaling & rates.
        assert_eq!(skill_enchant_success_rate_pct(1, 78), 97);
        assert_eq!(skill_enchant_success_rate_pct(4, 76), 40);
        let ps = enchant_scaling(105);
        assert!((ps.power_mul - 1.10).abs() < 1e-12);
        assert!((ps.duration_mul - 1.50).abs() < 1e-12);
        assert!((ps.land_rate_add_pct - 10.0).abs() < 1e-12);
        let cs = enchant_scaling(145);
        assert!((cs.mp_cost_mul - 0.90).abs() < 1e-12);
        assert!((cs.power_mul - 1.0).abs() < 1e-12);

        // Roll boundaries.
        assert!(roll_skill_enchant(82, 0.8199));
        assert!(!roll_skill_enchant(82, 0.82));
        assert!(!roll_skill_enchant(0, 0.0));
        assert!(roll_skill_enchant(100, 0.9999));
    }
}
