//! Pure-safe Chronicle 4 sonic/force charge lifecycle and cleanse matching helpers.
//!
//! All helpers in this module are shared directly by both `l2-server`
//! (`game_server::skill_requirements`, `game_server::skills`) and
//! `l2-c4-conformance`.

/// C4 sonic/force charge stack expiry duration (10 minutes in milliseconds).
pub const CHARGE_EXPIRY_MS: u64 = 600_000;

/// C4 skill id exempt from the strider-mounted cast restriction (Strider Assault).
pub const MOUNTED_EXEMPT_SKILL_ID: i32 = 325;

/// Resets charge count and expiry deadline on stack expiry or owner death.
#[inline]
pub const fn clear_charges_state() -> (i32, u64) {
    (0, 0)
}

/// Applies a C4 `giveSp` skill grant (`sp.give_sp_skill`): rounds finite
/// `power` with ECMAScript `Math.round` semantics (ties toward `+infinity`)
/// and saturates `current_sp + gained`. Returns `(gained_sp, sp_after)`.
#[inline]
pub fn apply_give_sp(current_sp: i64, power: f64) -> (i64, i64) {
    let gained = if power.is_finite() {
        let rounded = if power == 0.0 || (-0.5..0.0).contains(&power) {
            0.0
        } else {
            let f = power.floor();
            if power - f >= 0.5 {
                f + 1.0
            } else {
                f
            }
        };
        rounded as i64
    } else {
        0
    };
    (gained, current_sp.saturating_add(gained))
}

/// C4 `Attack.shouldConsumeSkillItems`: only `damage`, `effect`, `healPercent`,
/// `siegeFlag`, and `resurrect` casts consume generic reagents at landing.
#[inline]
pub fn should_consume_skill_items(skill_type: &str) -> bool {
    matches!(
        skill_type,
        "damage" | "effect" | "healPercent" | "siegeFlag" | "resurrect"
    )
}

/// Computes `(item_consumed, remaining)` for a generic skill reagent at landing.
#[inline]
pub fn resolve_skill_reagent_outcome(
    skill_type: &str,
    success: bool,
    item_count: i64,
    required: i64,
    should_consume: bool,
) -> (i64, i64) {
    let available = item_count.max(0);
    let needed = required.max(0);
    if success && should_consume && should_consume_skill_items(skill_type) && needed > 0 && available >= needed {
        (needed, available - needed)
    } else {
        (0, available)
    }
}

/// Computes `(allowed, material_consumed, products_created, item_consumed)` for a
/// `createItem` skill cast.
#[inline]
pub fn resolve_create_item_outcome(
    success: bool,
    material_count: i64,
    material_required: i64,
    product_count: i64,
) -> (bool, i64, i64, i64) {
    let available = material_count.max(0);
    let needed = material_required.max(0);
    if success && available >= needed {
        (true, needed, product_count.max(0), 0)
    } else {
        (false, 0, 0, 0)
    }
}

/// Actor state checked by [`evaluate_active_skill_requirements`].
#[derive(Clone, Debug, Default)]
pub struct SkillRequirementState {
    pub skill_id: Option<i32>,
    pub hp: f64,
    pub max_hp: f64,
    pub is_summon: bool,
    pub mounted: bool,
    pub summon_valid: bool,
    pub item_count: i64,
    pub material_count: i64,
    pub charges: i32,
    pub weapon_mask: i32,
    pub has_shield: bool,
    pub seated: bool,
    pub clan_leader: bool,
    pub elemental_seeds: bool,
    pub is_night: bool,
    pub siege_attacker: bool,
}

/// Active-skill requirements checked by [`evaluate_active_skill_requirements`].
#[derive(Clone, Debug, Default)]
pub struct SkillRequirementInput {
    pub hp_cost: Option<f64>,
    pub spell: bool,
    pub summon: bool,
    pub generic_reagent: bool,
    pub item_count: i64,
    pub create_item_material: bool,
    pub material_count: i64,
    pub charges: i32,
    pub weapons_allowed: Option<i32>,
    pub shield: bool,
    pub standing: bool,
    pub hp_percent_at_most: Option<f64>,
    pub clan_leader: bool,
    pub elemental_seeds: bool,
    pub night: bool,
    pub siege_attacker: bool,
}

/// Failure descriptor returned by [`evaluate_active_skill_requirements`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRequirementFailure {
    pub reason: &'static str,
    pub message: String,
}

/// Evaluates active-skill cast requirements in C4 `Attack.skillUseConditionFailure` order
/// (reagent/material checks run before weapon/shield/standing/HP% checks).
pub fn evaluate_active_skill_requirements(
    state: &SkillRequirementState,
    req: &SkillRequirementInput,
) -> Option<SkillRequirementFailure> {
    if let Some(hp_cost) = req.hp_cost {
        if hp_cost > 0.0 && state.is_summon && state.hp <= hp_cost {
            return Some(SkillRequirementFailure {
                reason: "hp_cost",
                message: "Not enough HP.".to_string(),
            });
        }
    }
    if state.mounted && !req.spell && state.skill_id != Some(MOUNTED_EXEMPT_SKILL_ID) {
        return Some(SkillRequirementFailure {
            reason: "mounted",
            message: "Physical skills cannot be used while riding a strider.".to_string(),
        });
    }
    if req.summon && !state.summon_valid {
        return Some(SkillRequirementFailure {
            reason: "summon",
            message: "Cannot use summon skill.".to_string(),
        });
    }
    if req.generic_reagent && req.item_count > 0 && state.item_count < req.item_count {
        return Some(SkillRequirementFailure {
            reason: "items",
            message: "Not enough required items.".to_string(),
        });
    }
    if req.create_item_material && req.material_count > 0 && state.material_count < req.material_count {
        return Some(SkillRequirementFailure {
            reason: "material",
            message: "Not enough required items.".to_string(),
        });
    }
    let required_charges = req.charges.max(0);
    if required_charges > state.charges.max(0) {
        return Some(SkillRequirementFailure {
            reason: "charges",
            message: "Not enough charges.".to_string(),
        });
    }
    if let Some(mask) = req.weapons_allowed {
        if mask != 0 && (mask & state.weapon_mask) == 0 {
            return Some(SkillRequirementFailure {
                reason: "weapon",
                message: "Incorrect weapon.".to_string(),
            });
        }
    }
    if req.shield && !state.has_shield {
        return Some(SkillRequirementFailure {
            reason: "shield",
            message: "A shield must be equipped.".to_string(),
        });
    }
    if req.standing && state.seated {
        return Some(SkillRequirementFailure {
            reason: "standing",
            message: "Cannot use while sitting.".to_string(),
        });
    }
    if let Some(at_most) = req.hp_percent_at_most {
        if state.max_hp > 0.0 && state.hp / state.max_hp * 100.0 > at_most {
            return Some(SkillRequirementFailure {
                reason: "hp_percent",
                message: format!(
                    "Can only be used when one's own remaining HP is {at_most}% or less."
                ),
            });
        }
    }
    if req.clan_leader && !state.clan_leader {
        return Some(SkillRequirementFailure {
            reason: "clan_leader",
            message: "Only a clan leader can use this skill.".to_string(),
        });
    }
    if req.elemental_seeds && !state.elemental_seeds {
        return Some(SkillRequirementFailure {
            reason: "elemental_seeds",
            message: "Proper elemental seeds required.".to_string(),
        });
    }
    if req.night && !state.is_night {
        return Some(SkillRequirementFailure {
            reason: "night",
            message: "Can only be used at night.".to_string(),
        });
    }
    if req.siege_attacker && !state.siege_attacker {
        return Some(SkillRequirementFailure {
            reason: "siege_attacker",
            message: "Can only be used by siege attackers.".to_string(),
        });
    }
    None
}

/// Compute the next charge count after adding `amount` charges with optional `max_charges` cap (`0` = uncapped).
#[inline]
pub fn next_charge_add(current: i32, amount: i32, max_charges: i32) -> i32 {
    let previous = current.max(0);
    let increment = amount.max(0);
    let cap = max_charges.max(0);
    if cap > 0 {
        previous.saturating_add(increment).min(cap)
    } else {
        previous.saturating_add(increment)
    }
}

/// Attempt to consume `amount` charges; returns `(allowed, next_charges)`.
#[inline]
pub fn next_charge_consume(current: i32, amount: i32) -> (bool, i32) {
    let previous = current.max(0);
    let required = amount.max(0);
    if previous < required {
        (false, previous)
    } else {
        (true, previous - required)
    }
}

/// Match one active effect against a C4 cleanse rule entry (`skillId` or `category`/`key`, plus optional inclusive `maxLevel`).
#[inline]
pub fn cleanse_matches(
    effect_key: &str,
    effect_category: &str,
    effect_skill_id: i32,
    effect_level: i32,
    rule_category: Option<&str>,
    rule_skill_id: Option<i32>,
    rule_max_level: Option<i32>,
) -> bool {
    if !rule_max_level.is_none_or(|max| effect_level <= max) {
        return false;
    }
    if let Some(skill_id) = rule_skill_id {
        return effect_skill_id == skill_id;
    }
    match rule_category {
        Some(category) => effect_key == category || effect_category == category,
        None => false,
    }
}

/// Selects the last entry in `levels` whose `p_level(item) <= target_level` (zero-allocation).
#[inline]
pub fn select_tree_skill_by<T>(
    levels: &[T],
    target_level: i32,
    p_level: impl Fn(&T) -> i32,
) -> Option<&T> {
    levels.iter().rfind(|item| p_level(item) <= target_level)
}

/// Selects the last `(p_level, requested_level)` entry whose `p_level <= target_level`.
#[inline]
pub fn select_tree_skill_level(levels: &[(i32, i32)], target_level: i32) -> Option<(i32, i32)> {
    select_tree_skill_by(levels, target_level, |&(p_lv, _)| p_lv).copied()
}

/// Non-downgrading skill-upsert check: returns `true` only when `resolved_level > stored_level`.
#[inline]
pub fn should_upsert_skill_level(stored_level: i32, resolved_level: i32) -> bool {
    resolved_level > stored_level
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_add_and_consume_match_c4_bounds() {
        assert_eq!(next_charge_add(0, 1, 0), 1);
        assert_eq!(next_charge_add(3, 1, 5), 4);
        assert_eq!(next_charge_add(5, 1, 5), 5);
        assert_eq!(next_charge_add(5, 1, 0), 6);
        assert_eq!(next_charge_add(-2, 1, 0), 1);

        assert_eq!(next_charge_consume(3, 2), (true, 1));
        assert_eq!(next_charge_consume(1, 2), (false, 1));
        assert_eq!(next_charge_consume(0, 0), (true, 0));
    }

    #[test]
    fn cleanse_matches_by_skill_id_category_and_max_level() {
        assert!(cleanse_matches("stun", "stun", 100, 1, Some("stun"), None, None));
        assert!(!cleanse_matches("poison", "poison", 101, 2, Some("stun"), None, None));
        assert!(cleanse_matches("x", "poison", 4082, 3, None, Some(4082), None));
        assert!(cleanse_matches("poison", "poison", 101, 3, Some("poison"), None, Some(3)));
        assert!(!cleanse_matches("poison", "poison", 101, 4, Some("poison"), None, Some(3)));
        assert!(!cleanse_matches("poison", "poison", 101, 1, None, None, None));
    }

    #[test]
    fn tree_skill_selection_and_non_downgrade_match_c4() {
        let levels = [(1, 1), (5, 3), (10, 6), (15, 9)];
        assert_eq!(select_tree_skill_level(&levels, 0), None);
        assert_eq!(select_tree_skill_level(&levels, 1), Some((1, 1)));
        assert_eq!(select_tree_skill_level(&levels, 7), Some((5, 3)));
        assert_eq!(select_tree_skill_level(&levels, 40), Some((15, 9)));
        assert!(!should_upsert_skill_level(9, 6));
        assert!(!should_upsert_skill_level(6, 6));
        assert!(should_upsert_skill_level(2, 6));
    }

    #[test]
    fn active_requirements_order_and_reagent_outcomes() {
        assert_eq!(clear_charges_state(), (0, 0));
        assert!(should_consume_skill_items("damage"));
        assert!(should_consume_skill_items("healPercent"));
        assert!(!should_consume_skill_items("heal"));
        assert_eq!(resolve_skill_reagent_outcome("damage", true, 7, 3, true), (3, 4));
        assert_eq!(resolve_skill_reagent_outcome("damage", false, 7, 3, true), (0, 7));
        assert_eq!(resolve_skill_reagent_outcome("heal", true, 7, 0, false), (0, 7));
        assert_eq!(resolve_create_item_outcome(true, 5, 3, 10), (true, 3, 10, 0));
        assert_eq!(resolve_create_item_outcome(false, 2, 3, 10), (false, 0, 0, 0));

        // Positive: items checked before weapon mask.
        let st = SkillRequirementState {
            hp: 500.0,
            item_count: 0,
            weapon_mask: 32,
            ..SkillRequirementState::default()
        };
        let req = SkillRequirementInput {
            generic_reagent: true,
            item_count: 1,
            weapons_allowed: Some(4),
            ..SkillRequirementInput::default()
        };
        let err = evaluate_active_skill_requirements(&st, &req).expect("items fail");
        assert_eq!(err.reason, "items");

        // Negative control: mounted exempt for spell and skill 325.
        let mounted_spell = SkillRequirementState {
            hp: 500.0,
            mounted: true,
            ..SkillRequirementState::default()
        };
        assert_eq!(
            evaluate_active_skill_requirements(
                &mounted_spell,
                &SkillRequirementInput {
                    spell: true,
                    ..SkillRequirementInput::default()
                }
            ),
            None
        );
        let mounted_325 = SkillRequirementState {
            hp: 500.0,
            mounted: true,
            skill_id: Some(325),
            ..SkillRequirementState::default()
        };
        assert_eq!(
            evaluate_active_skill_requirements(&mounted_325, &SkillRequirementInput::default()),
            None
        );
        assert_eq!(
            evaluate_active_skill_requirements(&mounted_spell, &SkillRequirementInput::default())
                .map(|e| e.reason),
            Some("mounted")
        );

        // Summon HP cost vs non-summon.
        assert_eq!(
            evaluate_active_skill_requirements(
                &SkillRequirementState {
                    hp: 100.0,
                    is_summon: true,
                    ..SkillRequirementState::default()
                },
                &SkillRequirementInput {
                    hp_cost: Some(100.0),
                    ..SkillRequirementInput::default()
                }
            )
            .map(|e| e.reason),
            Some("hp_cost")
        );
        assert_eq!(
            evaluate_active_skill_requirements(
                &SkillRequirementState {
                    hp: 50.0,
                    is_summon: false,
                    ..SkillRequirementState::default()
                },
                &SkillRequirementInput {
                    hp_cost: Some(100.0),
                    ..SkillRequirementInput::default()
                }
            ),
            None
        );
    }

    #[test]
    fn apply_give_sp_rounds_and_saturates() {
        assert_eq!(apply_give_sp(100, 500.0), (500, 600));
        assert_eq!(apply_give_sp(10, 2.5), (3, 13));
        assert_eq!(apply_give_sp(10, -0.5), (0, 10));
        assert_eq!(apply_give_sp(10, 0.49999999999999994), (0, 10));
        assert_eq!(apply_give_sp(10, f64::NAN), (0, 10));
        assert_eq!(apply_give_sp(10, f64::INFINITY), (0, 10));
        assert_eq!(apply_give_sp(i64::MAX - 5, 100.0), (100, i64::MAX));
    }
}
