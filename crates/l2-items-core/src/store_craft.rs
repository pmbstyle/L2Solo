//! Pure-safe Chronicle 4 private store limits/restrictions and craft planning rules.
//!
//! Extracted from `l2-server` (`warehouse_limits`, `game_server::private_store`,
//! `game_server::enter_world`, and `game_server::craft`) so both the live
//! GameServer and the C4 conformance harness execute the exact same pure-core
//! implementation with zero duplication.

use std::collections::{BTreeMap, HashMap, HashSet};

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
    is_restricted_store_item_with_pet(self_id, amount, equipped, class2, kind, false)
}

/// Returns `true` when an item cannot be traded via a private store, including
/// pet-collar lock state (`item.pet_locked_guards`).
#[inline]
pub fn is_restricted_store_item_with_pet(
    self_id: u32,
    amount: i64,
    equipped: bool,
    class2: i32,
    kind: Option<&str>,
    pet_locked: bool,
) -> bool {
    if amount <= 0
        || equipped
        || pet_locked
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

/// Outcome of attempting to learn a recipe from a recipe scroll (`craft.craft_level_and_learning`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeScrollLearnOutcome {
    pub learnable: bool,
    pub consumed: bool,
    pub learned: bool,
    pub scroll_after: i64,
}

/// Evaluates whether a recipe scroll can be learned and consumed.
/// Returns `None` if `scroll_count` is negative.
#[inline]
pub fn evaluate_recipe_scroll_learn(
    known: bool,
    craft_level: i32,
    recipe_level: i32,
    scroll_count: i64,
) -> Option<RecipeScrollLearnOutcome> {
    if scroll_count < 0 {
        return None;
    }
    let learnable = !known && craft_level >= recipe_level && scroll_count > 0;
    Some(RecipeScrollLearnOutcome {
        learnable,
        consumed: learnable,
        learned: learnable,
        scroll_after: if learnable {
            scroll_count - 1
        } else {
            scroll_count
        },
    })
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

/// Outcome of evaluating craft capacity/stack/weight limits (`craft.material_and_limits`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CraftLimitBreakdown {
    pub allowed: bool,
    pub reason: Option<&'static str>,
    pub needed_slots: i64,
    pub net_added_slots: i64,
    pub delta_load: f64,
}

/// Evaluates stack overflow, inventory slot capacity, and weight delta limits
/// returning the structured breakdown used by both `check_craft_limits` and
/// conformance adapters.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_craft_limits(
    existing_amount: i64,
    product_count: i64,
    has_existing_stack: bool,
    product_stackable: bool,
    freed_slots: i64,
    active_items: i64,
    inv_limit: i64,
    consumed_load: f64,
    product_mass: f64,
    current_load: f64,
    max_load: f64,
) -> CraftLimitBreakdown {
    let needed_slots = if has_existing_stack && product_stackable {
        0
    } else if product_stackable {
        1
    } else {
        product_count.max(0)
    };
    let net_added_slots = needed_slots.saturating_sub(freed_slots.max(0));
    let safe_mass = if product_mass.is_finite() && product_mass > 0.0 {
        product_mass
    } else {
        0.0
    };
    let safe_consumed = if consumed_load.is_finite() && consumed_load > 0.0 {
        consumed_load
    } else {
        0.0
    };
    let delta_load = (safe_mass * (product_count as f64)) - safe_consumed;

    if product_count <= 0 || product_count > i64::from(i32::MAX) {
        return CraftLimitBreakdown {
            allowed: false,
            reason: Some("stack"),
            needed_slots,
            net_added_slots,
            delta_load,
        };
    }
    if !product_stackable && product_count > MAX_NON_STACKABLE_CRAFT_PRODUCT {
        return CraftLimitBreakdown {
            allowed: false,
            reason: Some("slots"),
            needed_slots,
            net_added_slots,
            delta_load,
        };
    }
    if existing_amount < 0 {
        return CraftLimitBreakdown {
            allowed: false,
            reason: Some("stack"),
            needed_slots,
            net_added_slots,
            delta_load,
        };
    }
    if product_stackable {
        let projected = existing_amount.checked_add(product_count);
        if !projected.is_some_and(|p| p > 0 && p <= i64::from(i32::MAX)) {
            return CraftLimitBreakdown {
                allowed: false,
                reason: Some("stack"),
                needed_slots,
                net_added_slots,
                delta_load,
            };
        }
    }
    if net_added_slots > 0 && active_items.saturating_add(net_added_slots) > inv_limit {
        return CraftLimitBreakdown {
            allowed: false,
            reason: Some("slots"),
            needed_slots,
            net_added_slots,
            delta_load,
        };
    }
    if max_load.is_finite()
        && max_load > 0.0
        && (!current_load.is_finite() || (delta_load > 0.0 && current_load + delta_load > max_load))
    {
        return CraftLimitBreakdown {
            allowed: false,
            reason: Some("weight"),
            needed_slots,
            net_added_slots,
            delta_load,
        };
    }
    CraftLimitBreakdown {
        allowed: true,
        reason: None,
        needed_slots,
        net_added_slots,
        delta_load,
    }
}

/// Evaluates a craft success roll (`roll_percent < success_rate`, C4 integer 0..99).
/// Materials and MP are always consumed on an admitted craft attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CraftRollOutcome {
    pub success: bool,
    pub consumes_materials: bool,
    pub consumes_mp: bool,
}

#[inline]
pub fn evaluate_craft_success_roll(success_rate: i64, roll_percent: i64) -> CraftRollOutcome {
    let success = success_rate >= 100
        || (success_rate > 0 && (0..100).contains(&roll_percent) && roll_percent < success_rate);
    CraftRollOutcome {
        success,
        consumes_materials: true,
        consumes_mp: true,
    }
}

/// Evaluates MP admission and resulting MP for a craft attempt.
#[inline]
pub fn check_craft_mp(mp: f64, mp_cost: f64) -> (bool, f64) {
    if !mp.is_finite() || !mp_cost.is_finite() {
        return (false, if mp.is_finite() { mp } else { 0.0 });
    }
    let cost = mp_cost.max(0.0);
    if mp < cost {
        (false, mp)
    } else {
        (true, (mp - cost).max(0.0))
    }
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

    let mut active_items = 0i64;
    let mut freed_slots = 0i64;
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

    evaluate_craft_limits(
        existing_product_amount,
        product_count,
        has_remaining_product_stack,
        product_stackable,
        freed_slots,
        active_items,
        i64::from(inv_limit),
        consumed_load,
        product_mass,
        current_load,
        max_load,
    )
    .allowed
}

/// Maximum manufacture batches allowed in one C4 station order.
pub const MAX_MANUFACTURE_BATCHES: i64 = 64;

/// Evaluates manufacture batch count and total price (`craft.manufacture_station`).
#[inline]
pub fn check_manufacture_batch(unit_price: i64, batches: i64) -> (bool, i64) {
    if batches <= 0 || unit_price < 0 {
        return (false, 0);
    }
    let Some(price) = unit_price.checked_mul(batches) else {
        return (false, 0);
    };
    let allowed = batches <= MAX_MANUFACTURE_BATCHES;
    (allowed, price)
}

/// Removes the recipe scroll item itself from a material list (`craft.manufacture_station`).
pub fn strip_recipe_scroll_material(
    recipe_item_id: u32,
    materials: &[(u32, i64)],
) -> Vec<(u32, i64)> {
    materials
        .iter()
        .copied()
        .filter(|&(self_id, _)| self_id != recipe_item_id)
        .collect()
}

/// Outcome of checking a manufacture station order (`craft.manufacture_station`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationOrderOutcome {
    pub allowed: bool,
    pub always_succeeds: bool,
    pub crafter_mp_cost: Option<i64>,
}

/// Evaluates manufacture station policy for human vs bot crafters.
#[inline]
pub fn check_station_order(
    success_rate: i64,
    batches: i64,
    is_bot: bool,
    station: bool,
    allowed_in: bool,
) -> StationOrderOutcome {
    if is_bot && station {
        let allowed = allowed_in && (batches == 1 || success_rate >= 100);
        StationOrderOutcome {
            allowed,
            always_succeeds: true,
            crafter_mp_cost: Some(0),
        }
    } else {
        StationOrderOutcome {
            allowed: allowed_in,
            always_succeeds: false,
            crafter_mp_cost: None,
        }
    }
}

/// Item row used by pure settlement conservation helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettlementItem {
    pub self_id: u32,
    pub enchant: i32,
    pub amount: i64,
}

/// Private store sale line for `settle_private_store_pure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreSaleLine {
    pub object_id: i64,
    pub self_id: u32,
    pub enchant: i32,
    pub amount: i64,
    pub price: i64,
}

/// Outcome of `settle_private_store_pure` (`store.settlement_conservation`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreSettlementOutcome {
    pub allowed: bool,
    pub reason: Option<&'static str>,
    pub buyer_adena_after: i64,
    pub seller_adena_after: i64,
    pub buyer_items_after: BTreeMap<(u32, i32), i64>,
    pub seller_items_after: BTreeMap<(u32, i32), i64>,
    pub item_totals_before: BTreeMap<(u32, i32), i64>,
    pub item_totals_after: BTreeMap<(u32, i32), i64>,
    pub conserved: bool,
    pub adena_conserved: bool,
}

fn sum_item_map_checked(items: &[SettlementItem]) -> Result<BTreeMap<(u32, i32), i64>, &'static str> {
    let mut map = BTreeMap::new();
    for it in items {
        if it.amount < 0 {
            return Err("invalid-amount");
        }
        if it.amount == 0 {
            continue;
        }
        let entry = map.entry((it.self_id, it.enchant)).or_insert(0i64);
        *entry = entry.checked_add(it.amount).ok_or("stack-overflow")?;
    }
    Ok(map)
}

fn sum_non_adena_totals(
    a: &BTreeMap<(u32, i32), i64>,
    b: &BTreeMap<(u32, i32), i64>,
) -> Result<BTreeMap<(u32, i32), i64>, &'static str> {
    let mut t = BTreeMap::new();
    for (&k, &v) in a.iter().chain(b.iter()) {
        if k.0 != ADENA_ITEM_ID {
            let e = t.entry(k).or_insert(0i64);
            *e = e.checked_add(v).ok_or("stack-overflow")?;
        }
    }
    Ok(t)
}

/// Pure conservation-checked private store buy settlement (`store.settlement_conservation`).
pub fn settle_private_store_pure(
    buyer_adena: i64,
    seller_adena: i64,
    buyer_items: &[SettlementItem],
    seller_items: &[SettlementItem],
    lines: &[StoreSaleLine],
) -> StoreSettlementOutcome {
    let reject = |reason: &'static str| StoreSettlementOutcome {
        allowed: false,
        reason: Some(reason),
        buyer_adena_after: buyer_adena,
        seller_adena_after: seller_adena,
        buyer_items_after: BTreeMap::new(),
        seller_items_after: BTreeMap::new(),
        item_totals_before: BTreeMap::new(),
        item_totals_after: BTreeMap::new(),
        conserved: false,
        adena_conserved: false,
    };
    if buyer_adena < 0 || seller_adena < 0 {
        return reject("invalid-adena");
    }
    let mut seen_ids = HashSet::with_capacity(lines.len());
    for line in lines {
        if !seen_ids.insert(line.object_id) {
            return reject("duplicate-object-id");
        }
    }
    let mut buyer_map = match sum_item_map_checked(buyer_items) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let mut seller_map = match sum_item_map_checked(seller_items) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let totals_before = match sum_non_adena_totals(&buyer_map, &seller_map) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };

    let mut total_cost = 0i64;
    for line in lines {
        if line.self_id == ADENA_ITEM_ID || line.amount <= 0 || line.price < 0 {
            return reject("invalid-line");
        }
        let Some(cost) = line.amount.checked_mul(line.price) else {
            return reject("price-overflow");
        };
        let Some(next_cost) = total_cost.checked_add(cost) else {
            return reject("price-overflow");
        };
        total_cost = next_cost;

        let key = (line.self_id, line.enchant);
        let have = seller_map.get(&key).copied().unwrap_or(0);
        if have < line.amount {
            return reject("stock");
        }
        let rem = have - line.amount;
        if rem == 0 {
            seller_map.remove(&key);
        } else {
            seller_map.insert(key, rem);
        }
        let buyer_have = buyer_map.get(&key).copied().unwrap_or(0);
        let Some(buyer_next) = buyer_have.checked_add(line.amount) else {
            return reject("stack-overflow");
        };
        if buyer_next > i64::from(i32::MAX) {
            return reject("stack-overflow");
        }
        buyer_map.insert(key, buyer_next);
    }

    if buyer_adena < total_cost {
        return reject("insufficient-adena");
    }
    let Some(seller_after) = seller_adena.checked_add(total_cost) else {
        return reject("seller-cap");
    };
    if seller_after > i64::from(i32::MAX) {
        return reject("seller-cap");
    }
    let buyer_after = buyer_adena - total_cost;

    let totals_after = match sum_non_adena_totals(&buyer_map, &seller_map) {
        Ok(m) => m,
        Err(r) => return reject(r),
    };
    let conserved = totals_before == totals_after;
    let adena_conserved = i128::from(buyer_adena) + i128::from(seller_adena)
        == i128::from(buyer_after) + i128::from(seller_after);

    StoreSettlementOutcome {
        allowed: true,
        reason: None,
        buyer_adena_after: buyer_after,
        seller_adena_after: seller_after,
        buyer_items_after: buyer_map,
        seller_items_after: seller_map,
        item_totals_before: totals_before,
        item_totals_after: totals_after,
        conserved,
        adena_conserved,
    }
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

    #[test]
    fn manufacture_station_and_store_settlement_match_c4() {
        assert_eq!(check_manufacture_batch(1000, 0), (false, 0));
        assert_eq!(check_manufacture_batch(1000, 64), (true, 64_000));
        assert_eq!(check_manufacture_batch(1000, 65), (false, 65_000));
        assert_eq!(
            strip_recipe_scroll_material(5008, &[(5008, 1), (1060, 2)]),
            vec![(1060, 2)]
        );
        let bot_multi = check_station_order(60, 2, true, true, true);
        assert!(!bot_multi.allowed && bot_multi.always_succeeds && bot_multi.crafter_mp_cost == Some(0));

        let ok = settle_private_store_pure(
            1000,
            100,
            &[SettlementItem { self_id: 57, enchant: 0, amount: 1000 }],
            &[SettlementItem { self_id: 1060, enchant: 0, amount: 10 }],
            &[StoreSaleLine { object_id: 10, self_id: 1060, enchant: 0, amount: 2, price: 100 }],
        );
        assert!(ok.allowed && ok.conserved && ok.adena_conserved);
        assert_eq!((ok.buyer_adena_after, ok.seller_adena_after), (800, 300));
        assert_eq!(
            settle_private_store_pure(
                1000,
                i64::from(i32::MAX),
                &[],
                &[SettlementItem { self_id: 1060, enchant: 0, amount: 1 }],
                &[StoreSaleLine { object_id: 1, self_id: 1060, enchant: 0, amount: 1, price: 1 }],
            )
            .reason,
            Some("seller-cap")
        );
        assert_eq!(
            settle_private_store_pure(
                i64::MAX,
                100,
                &[],
                &[SettlementItem { self_id: 1060, enchant: 0, amount: 1 }],
                &[StoreSaleLine { object_id: 1, self_id: 1060, enchant: 0, amount: 1, price: 50 }],
            )
            .adena_conserved,
            true
        );
        assert_eq!(
            settle_private_store_pure(
                100,
                -10,
                &[],
                &[SettlementItem { self_id: 1060, enchant: 0, amount: 1 }],
                &[StoreSaleLine { object_id: 1, self_id: 1060, enchant: 0, amount: 1, price: 10 }],
            )
            .reason,
            Some("invalid-adena")
        );
        assert_eq!(
            settle_private_store_pure(
                100,
                0,
                &[SettlementItem { self_id: 1060, enchant: 0, amount: i64::MAX - 5 }],
                &[SettlementItem { self_id: 1060, enchant: 0, amount: 10 }],
                &[],
            )
            .reason,
            Some("stack-overflow")
        );
        assert_eq!(
            settle_private_store_pure(
                100,
                0,
                &[],
                &[SettlementItem { self_id: 57, enchant: 0, amount: 10 }],
                &[StoreSaleLine { object_id: 1, self_id: 57, enchant: 0, amount: 1, price: 1 }],
            )
            .reason,
            Some("invalid-line")
        );
        assert_eq!(check_manufacture_batch(-10, 2), (false, 0));
        let ok = evaluate_recipe_scroll_learn(false, 5, 5, 1).unwrap();
        assert!(ok.learnable && ok.consumed && ok.learned && ok.scroll_after == 0);
        let low = evaluate_recipe_scroll_learn(false, 4, 5, 1).unwrap();
        assert!(!low.learnable && !low.consumed && !low.learned && low.scroll_after == 1);
        let known = evaluate_recipe_scroll_learn(true, 9, 1, 2).unwrap();
        assert!(!known.learnable && !known.consumed && !known.learned && known.scroll_after == 2);
        let no_scroll = evaluate_recipe_scroll_learn(false, 8, 6, 0).unwrap();
        assert!(!no_scroll.learnable && no_scroll.scroll_after == 0);
        assert!(evaluate_recipe_scroll_learn(false, 8, 6, -1).is_none());
    }
}
