//! Pure C4 NPC shop price resolution, buy admission guards, and inventory slot accounting (D2).
//!
//! Extracted from `crates/l2-server/src/game_server/shop.rs` as the single source of truth
//! for both runtime execution and `l2-c4-conformance`.

use std::collections::BTreeSet;

/// C4 `i32::MAX` wire cap for NPC prices, line costs, subtotals, and stack amounts.
pub const MAX_SHOP_WIRE_AMOUNT: i64 = i32::MAX as i64;
/// Fixed NPC shop price multiplier across all presets (`NpcShopPriceScale` x1).
pub const NPC_SHOP_PRICE_MULTIPLIER: i64 = 1;

/// Rounds and clamps an NPC base price (`NpcShopPriceScale.price(basePrice, 1)`).
/// Returns `(unclamped_price, native_clamped_i32_price)`.
/// For huge finite inputs exceeding `i64::MAX as f64`, `unclamped_price` saturates
/// cleanly to `i64::MAX` while `native_clamped_i32_price` remains clamped at `i32::MAX`.
#[inline]
pub fn resolve_npc_price(base_price: f64) -> (i64, i64) {
    if !base_price.is_finite() || base_price <= 0.0 {
        return (0, 0);
    }
    let rounded = base_price.round().max(1.0);
    let price = rounded as i64;
    let clamped = rounded.min(f64::from(i32::MAX)) as i64;
    (price, clamped)
}

/// Scales an NPC base price to the native `i32`-clamped wire value.
#[inline]
pub fn scale_npc_price(base_price: f64) -> i64 {
    resolve_npc_price(base_price).1
}

/// Resolves an NPC shop entry's base price, falling back to `item_price` only when
/// `entry_base_price` is absent (`None`). An explicit `Some(0.0)` stays `0.0`.
#[inline]
pub fn resolve_shop_base_price(entry_base_price: Option<f64>, item_price: f64) -> f64 {
    entry_base_price.unwrap_or(item_price)
}

/// Single requested line in an NPC shop buy basket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopBuyLine {
    pub amount: i64,
    pub unit_price: i64,
    pub known: bool,
    pub active_unit_price: Option<i64>,
}

/// Outcome of `check_shop_buy_admission`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopBuyAdmission {
    pub allowed: bool,
    pub reason: Option<&'static str>,
    pub total: Option<i64>,
}

impl ShopBuyAdmission {
    const fn reject(reason: &'static str, total: Option<i64>) -> Self {
        Self {
            allowed: false,
            reason: Some(reason),
            total,
        }
    }

    const fn allow(total: i64) -> Self {
        Self {
            allowed: true,
            reason: None,
            total: Some(total),
        }
    }
}

/// Checks whether adding `added` onto `current` stays within `MAX_SHOP_WIRE_AMOUNT` (`i32::MAX`).
#[inline]
pub fn stack_add_within_cap(current: i64, added: i64) -> bool {
    if current < 0 || added < 0 {
        return false;
    }
    current
        .checked_add(added)
        .is_some_and(|sum| sum <= MAX_SHOP_WIRE_AMOUNT)
}

/// Pure NPC shop purchase admission checks matching `shop.rs::on_purchase`.
pub fn check_shop_buy_admission(
    is_admin: bool,
    list_id: Option<i64>,
    active_list_id: Option<i64>,
    lines: &[ShopBuyLine],
    adena: i64,
) -> ShopBuyAdmission {
    if let (Some(req), Some(active)) = (list_id, active_list_id) {
        if req <= 0 || req != active {
            return ShopBuyAdmission::reject("list", None);
        }
    }
    if lines.is_empty() {
        return ShopBuyAdmission::reject("empty", None);
    }
    let min_price = if is_admin { 0 } else { 1 };
    let mut total: i64 = 0;
    for line in lines {
        if line.amount <= 0 {
            return ShopBuyAdmission::reject("amount", None);
        }
        if !line.known {
            return ShopBuyAdmission::reject("unknown-item", None);
        }
        if let Some(active_price) = line.active_unit_price {
            if line.unit_price != active_price {
                return ShopBuyAdmission::reject("price-mismatch", None);
            }
        }
        if line.unit_price < min_price || line.unit_price > MAX_SHOP_WIRE_AMOUNT {
            return ShopBuyAdmission::reject("unit-price", None);
        }
        let Some(line_cost) = line
            .unit_price
            .checked_mul(line.amount)
            .filter(|&v| v <= MAX_SHOP_WIRE_AMOUNT)
        else {
            return ShopBuyAdmission::reject("line-overflow", None);
        };
        let Some(next_total) = total
            .checked_add(line_cost)
            .filter(|&v| v <= MAX_SHOP_WIRE_AMOUNT)
        else {
            return ShopBuyAdmission::reject("line-overflow", None);
        };
        total = next_total;
    }
    if !is_admin && adena < total {
        return ShopBuyAdmission::reject("insufficient-adena", Some(total));
    }
    ShopBuyAdmission::allow(total)
}

/// Minimal item row for pure inventory slot accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InventorySlotItem {
    pub self_id: u32,
    pub stackable: bool,
    pub amount: i64,
    pub equipped: bool,
}

/// Summary produced by `account_inventory_slots`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InventorySlotSummary {
    pub rows: usize,
    pub slots: usize,
    pub non_stack_slots: usize,
    pub equipped_rows: usize,
    pub stack_kinds: usize,
    pub raw_rows: usize,
    pub distinct_self_ids: usize,
}

/// Computes C4/native inventory slot accounting:
/// zero/negative amounts are ignored; `slots` counts one slot per positive stackable
/// row plus `amount` per non-stackable row (preserving legacy multi-amount non-stackable rows),
/// while `stack_kinds` + `non_stack_slots` gives the distinct-stack-kind slot count used by
/// `shop.rs::on_purchase`.
pub fn account_inventory_slots(items: &[InventorySlotItem]) -> InventorySlotSummary {
    let mut rows = 0usize;
    let mut slots = 0usize;
    let mut non_stack_slots = 0usize;
    let mut equipped_rows = 0usize;
    let mut stack_kinds = BTreeSet::new();
    let mut distinct_self_ids = BTreeSet::new();
    for item in items {
        if item.amount <= 0 {
            continue;
        }
        rows += 1;
        distinct_self_ids.insert(item.self_id);
        if item.equipped {
            equipped_rows += 1;
        }
        if item.stackable {
            stack_kinds.insert(item.self_id);
            slots += 1;
        } else {
            let amt = usize::try_from(item.amount).unwrap_or(usize::MAX);
            non_stack_slots = non_stack_slots.saturating_add(amt);
            slots = slots.saturating_add(amt);
        }
    }
    InventorySlotSummary {
        rows,
        slots,
        non_stack_slots,
        equipped_rows,
        stack_kinds: stack_kinds.len(),
        raw_rows: rows,
        distinct_self_ids: distinct_self_ids.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_and_scale_npc_price_handles_rounding_clamp_and_invalid() {
        assert_eq!(resolve_npc_price(0.0), (0, 0));
        assert_eq!(resolve_npc_price(-5.0), (0, 0));
        assert_eq!(resolve_npc_price(f64::NAN), (0, 0));
        assert_eq!(resolve_npc_price(0.4), (1, 1));
        assert_eq!(resolve_npc_price(1.5), (2, 2));
        assert_eq!(resolve_npc_price(163_202.5), (163_203, 163_203));
        assert_eq!(resolve_npc_price(2_147_483_650.0), (2_147_483_650, 2_147_483_647));
        assert_eq!(resolve_shop_base_price(None, 900.0), 900.0);
        assert_eq!(resolve_shop_base_price(Some(0.0), 900.0), 0.0);
        assert_eq!(resolve_shop_base_price(Some(1000.0), 900.0), 1000.0);
        assert_eq!(NPC_SHOP_PRICE_MULTIPLIER, 1);
        assert_eq!(resolve_npc_price(1e30), (i64::MAX, i32::MAX as i64));
    }

    #[test]
    fn shop_buy_admission_enforces_order_and_stack_cap() {
        let ok = check_shop_buy_admission(
            false,
            Some(3),
            Some(3),
            &[ShopBuyLine { amount: 2, unit_price: 50, known: true, active_unit_price: None }],
            100,
        );
        assert_eq!(ok, ShopBuyAdmission::allow(100));

        let bad_list = check_shop_buy_admission(
            false,
            Some(3),
            Some(4),
            &[ShopBuyLine { amount: 1, unit_price: 10, known: true, active_unit_price: None }],
            100,
        );
        assert_eq!(bad_list, ShopBuyAdmission::reject("list", None));

        let poor = check_shop_buy_admission(
            false,
            None,
            None,
            &[ShopBuyLine { amount: 1, unit_price: 100, known: true, active_unit_price: None }],
            99,
        );
        assert_eq!(poor, ShopBuyAdmission::reject("insufficient-adena", Some(100)));

        let admin_free = check_shop_buy_admission(
            true,
            None,
            None,
            &[ShopBuyLine { amount: 1, unit_price: 0, known: true, active_unit_price: None }],
            0,
        );
        assert_eq!(admin_free, ShopBuyAdmission::allow(0));

        assert!(stack_add_within_cap(2_147_483_646, 1));
        assert!(!stack_add_within_cap(2_147_483_647, 1));
    }

    #[test]
    fn account_inventory_slots_handles_stacks_legacy_nonstack_and_zero() {
        let s = account_inventory_slots(&[
            InventorySlotItem { self_id: 57, stackable: true, amount: 0, equipped: false },
            InventorySlotItem { self_id: 57, stackable: true, amount: 100, equipped: false },
            InventorySlotItem { self_id: 57, stackable: true, amount: 50, equipped: false },
            InventorySlotItem { self_id: 51, stackable: false, amount: 3, equipped: false },
            InventorySlotItem { self_id: 18, stackable: false, amount: 1, equipped: true },
        ]);
        assert_eq!(
            s,
            InventorySlotSummary {
                rows: 4,
                slots: 6,
                non_stack_slots: 4,
                equipped_rows: 1,
                stack_kinds: 1,
                raw_rows: 4,
                distinct_self_ids: 3,
            }
        );
        // Huge non-stackable amount saturates instead of wrapping on 32-bit targets.
        let huge = account_inventory_slots(&[InventorySlotItem {
            self_id: 51,
            stackable: false,
            amount: i64::MAX,
            equipped: false,
        }]);
        assert_eq!(huge.rows, 1);
        assert_eq!(huge.non_stack_slots, usize::try_from(i64::MAX).unwrap_or(usize::MAX));
    }
}
