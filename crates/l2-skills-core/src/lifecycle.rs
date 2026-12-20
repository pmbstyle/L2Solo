//! Pure-safe Chronicle 4 sonic/force charge lifecycle and cleanse matching helpers.
//!
//! All helpers in this module are shared directly by both `l2-server`
//! (`game_server::skill_requirements`, `game_server::skills`) and
//! `l2-c4-conformance`.

/// C4 sonic/force charge stack expiry duration (10 minutes in milliseconds).
pub const CHARGE_EXPIRY_MS: u64 = 600_000;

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
}
