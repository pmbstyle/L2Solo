//! Pure-safe Chronicle 4 private store limits/restrictions and craft planning rules.
//!
//! Extracted from `l2-server` (`warehouse_limits`, `game_server::private_store`,
//! `game_server::enter_world`, and `game_server::craft`) so both the live
//! GameServer and the C4 conformance harness execute the exact same pure-core
//! implementation with zero duplication.

use std::collections::HashMap;

use crate::paperdoll::is_drop_restricted;
use crate::recipe_items::RecipeItemAmount;

/// C4 dwarf race id (`Race.DWARF`).
pub const DWARF_RACE: i32 = 4;
/// C4 adena item id.
pub const ADENA_ITEM_ID: u32 = 57;
/// C4 Expand Trade (private sell/buy store limit) skill id.
pub const EXPAND_TRADE_SKILL_ID: i32 = 1370;
/// Maximum Expand Trade skill level used by the capacity clamp.
pub const EXPAND_TRADE_MAX_LEVEL: i32 = 8;
/// C4 Create Item (Dwarven) skill id.
pub const CREATE_ITEM_SKILL_ID: i32 = 172;
/// C4 Create Common Item skill id.
pub const CREATE_COMMON_ITEM_SKILL_ID: i32 = 1320;
/// C4 required character levels for automatic Create Common Item levels 1..=9.
pub const CREATE_COMMON_REQUIRED_LEVELS: [i32; 9] = [5, 20, 28, 36, 43, 49, 55, 62, 70];
/// Maximum non-stackable product count allowed in a single craft (`148` max inventory slots).
pub const MAX_NON_STACKABLE_CRAFT_PRODUCT: i64 = 148;
/// Maximum length (in Unicode scalar values) of a private store title message.
pub const MAX_STORE_TITLE_CHARS: usize = 52;

/// Clamp an Expand skill level to the C4 `0..=8` level range.
#[inline]
pub fn clamp_expand_level(level: i32) -> u32 {
    level.clamp(0, EXPAND_TRADE_MAX_LEVEL) as u32
}

/// C4 private sell store limit: `3 + (dwarf ? 1 : 0) + clamp(1370, 0, 8)`.
#[inline]
pub fn private_sell_limit(race: i32, expand_trade_level: i32) -> i32 {
    3 + i32::from(race == DWARF_RACE) + clamp_expand_level(expand_trade_level) as i32
}

/// C4 private buy store limit: `4 + (dwarf ? 1 : 0) + clamp(1370, 0, 8)`.
#[inline]
pub fn private_buy_limit(race: i32, expand_trade_level: i32) -> i32 {
    4 + i32::from(race == DWARF_RACE) + clamp_expand_level(expand_trade_level) as i32
}

/// Maximum C4 private sell store slot limit (Dwarf with Expand Trade 8).
#[inline]
pub fn max_private_sell_limit() -> i32 {
    private_sell_limit(DWARF_RACE, EXPAND_TRADE_MAX_LEVEL)
}

/// Maximum C4 private buy store slot limit (Dwarf with Expand Trade 8).
#[inline]
pub fn max_private_buy_limit() -> i32 {
    private_buy_limit(DWARF_RACE, EXPAND_TRADE_MAX_LEVEL)
}

/// Returns `true` when a private store title length is within C4 limits.
#[inline]
pub fn store_title_length_valid(length: i64) -> bool {
    length >= 0 && length <= MAX_STORE_TITLE_CHARS as i64
}

/// Returns `true` when a private store row count is within `1..=limit`.
#[inline]
pub fn store_row_count_allowed(limit: i64, count: i64) -> bool {
    limit >= 0 && count > 0 && count <= limit
}

/// Returns `true` when an item cannot be traded via a private store.
#[inline]
pub fn is_restricted_store_item(
    self_id: u32,
    amount: i64,
    equipped: bool,
    class2: i32,
    kind: Option<&str>,
) -> bool {
    if amount <= 0
        || equipped
        || self_id == ADENA_ITEM_ID
        || is_drop_restricted(self_id)
        || class2 == 3
    {
        return true;
    }
    matches!(kind, Some("Other.Quest" | "Other.PetCollar"))
}

/// C4 automatic Create Common Item level for a character level.
#[inline]
pub fn common_craft_level(character_level: i32) -> i32 {
    CREATE_COMMON_REQUIRED_LEVELS
        .iter()
        .filter(|&&req| character_level >= req)
        .count() as i32
}

/// Resolve the effective Dwarven or Common craft level.
#[inline]
pub fn craft_level_for(
    dwarven: bool,
    known_create_skill_level: Option<i32>,
    is_crafter_class: bool,
    character_level: i32,
) -> i32 {
    if dwarven {
        if let Some(lv) = known_create_skill_level {
            return lv;
        }
        if is_crafter_class {
            return 1;
        }
        0
    } else {
        if let Some(lv) = known_create_skill_level {
            return lv;
        }
        common_craft_level(character_level)
    }
}

/// Minimal inventory row view used by craft material planning and limit checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CraftInventoryItem {
    pub id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub enchant: i32,
    pub equipped: bool,
}

/// Build a deterministic lowest-row-id material consumption plan and total consumed load.
///
/// Aggregates duplicate `self_id` entries preserving first-seen order. Returns `None`
/// if any material has non-positive `self_id` or `amount`, on `i64` overflow, or if
/// unequipped inventory rows cannot cover the required quantity.
pub fn build_material_plan<F>(
    items: &[CraftInventoryItem],
    materials: &[RecipeItemAmount],
    mut mass_for_item: F,
) -> Option<(Vec<(i64, u32, i64)>, f64)>
where
    F: FnMut(u32) -> f64,
{
    let mut required_order: Vec<u32> = Vec::new();
    let mut required: HashMap<u32, i64> = HashMap::new();
    for mat in materials {
        if mat.self_id <= 0 || mat.amount <= 0 {
            return None;
        }
        let sid = mat.self_id as u32;
        if !required.contains_key(&sid) {
            required_order.push(sid);
        }
        let entry = required.entry(sid).or_insert(0);
        *entry = entry.checked_add(i64::from(mat.amount))?;
    }

    let mut plan = Vec::new();
    let mut consumed_load = 0.0f64;
    for sid in required_order {
        let mut left = required[&sid];
        let raw_mass = mass_for_item(sid);
        let mass = if raw_mass.is_finite() && raw_mass > 0.0 {
            raw_mass
        } else {
            0.0
        };
        let mut candidates: Vec<&CraftInventoryItem> = items
            .iter()
            .filter(|it| it.self_id == sid && !it.equipped && it.amount > 0)
            .collect();
        candidates.sort_by_key(|it| it.id);
        for item in candidates {
            if left <= 0 {
                break;
            }
            let take = left.min(item.amount);
            if take > 0 {
                plan.push((item.id, sid, take));
                consumed_load += mass * (take as f64);
                left -= take;
            }
        }
        if left > 0 {
            return None;
        }
    }
    Some((plan, consumed_load))
}

/// Check stack overflow, inventory slot capacity, and weight limits for a craft product.
#[allow(clippy::too_many_arguments)]
pub fn check_craft_limits(
    items: &[CraftInventoryItem],
    consumed: &[(i64, u32, i64)],
    consumed_load: f64,
    product_self_id: u32,
    product_count: i64,
    product_stackable: bool,
    product_mass: f64,
    inv_limit: i32,
    current_load: f64,
    max_load: f64,
) -> bool {
    if product_count <= 0 || product_count > i64::from(i32::MAX) {
        return false;
    }
    if !product_stackable && product_count > MAX_NON_STACKABLE_CRAFT_PRODUCT {
        return false;
    }

    let mut consumed_by_id: HashMap<i64, i64> = HashMap::with_capacity(consumed.len());
    for &(row_id, _, amt) in consumed {
        *consumed_by_id.entry(row_id).or_insert(0) += amt;
    }

    let mut active_items = 0isize;
    let mut freed_slots = 0isize;
    let mut lowest_product_id = i64::MAX;
    let mut existing_product_amount = 0i64;
    let mut has_remaining_product_stack = false;

    for entry in items {
        if entry.amount <= 0 {
            continue;
        }
        active_items += 1;
        let remaining = entry.amount - consumed_by_id.get(&entry.id).copied().unwrap_or(0);
        if remaining <= 0 {
            freed_slots += 1;
            continue;
        }
        if product_stackable
            && entry.self_id == product_self_id
            && entry.enchant == 0
            && entry.id < lowest_product_id
        {
            lowest_product_id = entry.id;
            existing_product_amount = remaining;
            has_remaining_product_stack = true;
        }
    }

    let Some(projected) = existing_product_amount.checked_add(product_count) else {
        return false;
    };
    if projected <= 0 || projected > i64::from(i32::MAX) {
        return false;
    }

    let needed_slots = if has_remaining_product_stack {
        0isize
    } else if product_stackable {
        1isize
    } else {
        product_count as isize
    };
    let net_added = needed_slots.saturating_sub(freed_slots);
    if net_added > 0 && active_items.saturating_add(net_added) > inv_limit as isize {
        return false;
    }

    if max_load.is_finite() && max_load > 0.0 {
        let safe_mass = if product_mass.is_finite() && product_mass > 0.0 {
            product_mass
        } else {
            0.0
        };
        let delta_load = (safe_mass * (product_count as f64)) - consumed_load;
        if delta_load > 0.0 && current_load + delta_load > max_load {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_store_limits_match_c4_table() {
        assert_eq!(private_sell_limit(0, -1), 3);
        assert_eq!(private_sell_limit(0, 8), 11);
        assert_eq!(private_sell_limit(4, 0), 4);
        assert_eq!(private_sell_limit(4, 8), 12);
        assert_eq!(private_sell_limit(4, 99), 12);
        assert_eq!(max_private_sell_limit(), 12);

        assert_eq!(private_buy_limit(0, 0), 4);
        assert_eq!(private_buy_limit(4, 8), 13);
        assert_eq!(max_private_buy_limit(), 13);
    }

    #[test]
    fn restricted_store_item_blocks_adena_regalia_quest_and_pet_collar() {
        assert!(is_restricted_store_item(57, 100, false, 5, Some("Other.Adena")));
        assert!(is_restricted_store_item(6834, 1, false, 5, Some("Other.EtcItem")));
        assert!(is_restricted_store_item(1060, 1, true, 5, Some("Other.Potion")));
        assert!(is_restricted_store_item(1060, 0, false, 5, Some("Other.Potion")));
        assert!(is_restricted_store_item(1060, 1, false, 3, Some("Other.Potion")));
        assert!(is_restricted_store_item(1060, 1, false, 5, Some("Other.Quest")));
        assert!(is_restricted_store_item(1060, 1, false, 5, Some("Other.PetCollar")));
        assert!(!is_restricted_store_item(1060, 5, false, 5, Some("Other.Potion")));
    }

    #[test]
    fn common_craft_level_thresholds() {
        assert_eq!(common_craft_level(4), 0);
        assert_eq!(common_craft_level(5), 1);
        assert_eq!(common_craft_level(19), 1);
        assert_eq!(common_craft_level(20), 2);
        assert_eq!(common_craft_level(70), 9);
        assert_eq!(common_craft_level(80), 9);
    }

    #[test]
    fn build_material_plan_rejects_non_positive_and_aggregates_duplicates() {
        let items = [
            CraftInventoryItem {
                id: 2,
                self_id: 1864,
                amount: 5,
                enchant: 0,
                equipped: false,
            },
            CraftInventoryItem {
                id: 1,
                self_id: 1864,
                amount: 3,
                enchant: 0,
                equipped: false,
            },
        ];
        let bad = [RecipeItemAmount {
            self_id: 1864,
            amount: 0,
        }];
        assert!(build_material_plan(&items, &bad, |_| 1.0).is_none());

        let dup = [
            RecipeItemAmount {
                self_id: 1864,
                amount: 2,
            },
            RecipeItemAmount {
                self_id: 1864,
                amount: 4,
            },
        ];
        let (plan, load) = build_material_plan(&items, &dup, |_| 2.0).unwrap();
        assert_eq!(plan, vec![(1, 1864, 3), (2, 1864, 3)]);
        assert_eq!(load, 12.0);
    }

    #[test]
    fn check_craft_limits_rejects_non_stackable_over_148() {
        assert!(!check_craft_limits(&[], &[], 0.0, 1, 149, false, 0.0, 200, 0.0, 0.0));
        assert!(check_craft_limits(&[], &[], 0.0, 1, 1, false, 0.0, 80, 0.0, 0.0));
    }
}
