//! Pure integer Chronicle 4 economy, inventory stack, warehouse, enchant, and siege timing rules.
//!
//! Designed with zero external dependencies and `#![forbid(unsafe_code)]` for formal extraction
//! and verification (zero panics, zero integer overflow/underflow, strict conservation invariants).

#![forbid(unsafe_code)]

/// Chronicle 4 signed 32-bit wire protocol Adena cap (`0x7fff_ffff`).
pub const MAX_ADENA: u64 = 2_147_483_647;
/// Chronicle 4 signed 32-bit wire protocol item stack cap (`0x7fff_ffff`).
pub const MAX_STACK: u64 = 2_147_483_647;
/// Canonical Chronicle 4 warehouse deposit fee per item line (30 Adena).
pub const WAREHOUSE_DEPOSIT_FEE_PER_SLOT: u64 = 30;
/// Hard ceiling for enchant levels matching `EnchantLimits.HARD_MAX`.
pub const MAX_ENCHANT_HARD_LIMIT: u16 = 32_767;
/// Chronicle 4 Castle Siege Mass Gatekeeper delay when at least one Life Control Tower stands (30s).
pub const SIEGE_MASS_DELAY_NORMAL_MS: u64 = 30_000;
/// Chronicle 4 Castle Siege Mass Gatekeeper delay when all Life Control Towers are destroyed (8m).
pub const SIEGE_MASS_DELAY_NO_TOWERS_MS: u64 = 480_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalletPair {
    pub from_adena: u64,
    pub to_adena: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackPair {
    pub first: u64,
    pub second: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WarehouseState {
    pub inv_adena: u64,
    pub wh_adena: u64,
    pub inv_item: u64,
    pub wh_item: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnchantOutcome {
    pub level: u16,
    pub broken: bool,
}

/// Transfers `amount` Adena from sender to receiver without overflow, underflow, or duplication.
#[inline]
pub fn transfer_adena(from_adena: u64, to_adena: u64, amount: u64) -> Option<WalletPair> {
    if amount == 0 || from_adena > MAX_ADENA || to_adena > MAX_ADENA {
        return None;
    }
    if amount > from_adena || amount > MAX_ADENA - to_adena {
        return None;
    }
    Some(WalletPair {
        from_adena: from_adena - amount,
        to_adena: to_adena + amount,
    })
}

/// Splits `take` items out of a stack of `current` items.
/// Returns `StackPair { first: remaining, second: taken }`.
#[inline]
pub fn split_stack(current: u64, take: u64) -> Option<StackPair> {
    if take == 0 || current > MAX_STACK || take > current {
        return None;
    }
    Some(StackPair {
        first: current - take,
        second: take,
    })
}

/// Merges as many items as fit from `src` into `dst` without exceeding `max_stack`.
/// Returns `StackPair { first: new_dst, second: leftover_src }`.
#[inline]
pub fn merge_stacks(dst: u64, src: u64, max_stack: u64) -> Option<StackPair> {
    if max_stack == 0 || max_stack > MAX_STACK || dst > max_stack || src > MAX_STACK {
        return None;
    }
    let room = max_stack - dst;
    let moved = if src <= room { src } else { room };
    Some(StackPair {
        first: dst + moved,
        second: src - moved,
    })
}

/// Computes the Chronicle 4 warehouse deposit fee (`30 Adena` per item line) with overflow checks.
#[inline]
pub fn warehouse_deposit_fee(slot_count: u64) -> Option<u64> {
    if slot_count > MAX_ADENA / WAREHOUSE_DEPOSIT_FEE_PER_SLOT {
        return None;
    }
    Some(slot_count * WAREHOUSE_DEPOSIT_FEE_PER_SLOT)
}

/// Atomic Chronicle 4 warehouse deposit: deducts `fee` Adena from inventory and moves `item_count`
/// items from inventory to warehouse, conserving total items and preventing Int32 stack overflow.
#[inline]
pub fn warehouse_deposit(st: WarehouseState, item_count: u64, fee: u64) -> Option<WarehouseState> {
    if item_count == 0
        || st.inv_adena > MAX_ADENA
        || st.wh_adena > MAX_ADENA
        || st.inv_item > MAX_STACK
        || st.wh_item > MAX_STACK
    {
        return None;
    }
    if fee > st.inv_adena || item_count > st.inv_item || item_count > MAX_STACK - st.wh_item {
        return None;
    }
    Some(WarehouseState {
        inv_adena: st.inv_adena - fee,
        wh_adena: st.wh_adena,
        inv_item: st.inv_item - item_count,
        wh_item: st.wh_item + item_count,
    })
}

/// Atomic Chronicle 4 warehouse withdrawal: moves `item_count` items from warehouse to inventory.
#[inline]
pub fn warehouse_withdraw(st: WarehouseState, item_count: u64) -> Option<WarehouseState> {
    if item_count == 0
        || st.inv_adena > MAX_ADENA
        || st.wh_adena > MAX_ADENA
        || st.inv_item > MAX_STACK
        || st.wh_item > MAX_STACK
    {
        return None;
    }
    if item_count > st.wh_item || item_count > MAX_STACK - st.inv_item {
        return None;
    }
    Some(WarehouseState {
        inv_adena: st.inv_adena,
        wh_adena: st.wh_adena,
        inv_item: st.inv_item + item_count,
        wh_item: st.wh_item - item_count,
    })
}

/// Applies one Chronicle 4 enchant scroll step:
/// - `max_level == 0` uses `MAX_ENCHANT_HARD_LIMIT` (`32_767`).
/// - Rejects `level >= effective_max` or `effective_max > MAX_ENCHANT_HARD_LIMIT`.
/// - `level < safe_level` guarantees success; otherwise `success` increments by 1,
///   `blessed` failure resets to `+0` without breaking, and normal/crystal failure breaks.
#[inline]
pub fn apply_enchant(
    level: u16,
    safe_level: u16,
    max_level: u16,
    success: bool,
    blessed: bool,
) -> Option<EnchantOutcome> {
    let effective_max = if max_level == 0 {
        MAX_ENCHANT_HARD_LIMIT
    } else {
        max_level
    };
    if effective_max > MAX_ENCHANT_HARD_LIMIT || level >= effective_max {
        return None;
    }
    if level < safe_level || success {
        Some(EnchantOutcome {
            level: level + 1,
            broken: false,
        })
    } else if blessed {
        Some(EnchantOutcome {
            level: 0,
            broken: false,
        })
    } else {
        Some(EnchantOutcome {
            level: 0,
            broken: true,
        })
    }
}

/// Canonical Chronicle 4 Castle Siege Mass Gatekeeper defender respawn delay.
#[inline]
pub const fn siege_mass_teleporter_delay_ms(all_life_towers_dead: bool) -> u64 {
    if all_life_towers_dead {
        SIEGE_MASS_DELAY_NO_TOWERS_MS
    } else {
        SIEGE_MASS_DELAY_NORMAL_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_adena_boundaries_and_conservation() {
        assert_eq!(transfer_adena(100, 50, 0), None);
        assert_eq!(transfer_adena(100, 50, 101), None);
        assert_eq!(transfer_adena(MAX_ADENA + 1, 0, 1), None);
        assert_eq!(transfer_adena(10, MAX_ADENA + 1, 1), None);
        assert_eq!(transfer_adena(10, MAX_ADENA, 1), None);
        let at_cap = transfer_adena(100, MAX_ADENA - 100, 100).unwrap();
        assert_eq!(at_cap.from_adena, 0);
        assert_eq!(at_cap.to_adena, MAX_ADENA);
        assert_eq!(at_cap.from_adena + at_cap.to_adena, MAX_ADENA);
        let mid = transfer_adena(500, 200, 150).unwrap();
        assert_eq!(mid, WalletPair { from_adena: 350, to_adena: 350 });
        assert_eq!(mid.from_adena + mid.to_adena, 700);
    }

    #[test]
    fn split_and_merge_stacks_boundaries() {
        assert_eq!(split_stack(100, 0), None);
        assert_eq!(split_stack(100, 101), None);
        assert_eq!(split_stack(MAX_STACK + 1, 1), None);
        assert_eq!(
            split_stack(MAX_STACK, 1),
            Some(StackPair { first: MAX_STACK - 1, second: 1 })
        );
        assert_eq!(
            split_stack(100, 30),
            Some(StackPair { first: 70, second: 30 })
        );

        assert_eq!(merge_stacks(10, 10, 0), None);
        assert_eq!(merge_stacks(10, 10, MAX_STACK + 1), None);
        assert_eq!(merge_stacks(101, 10, 100), None);
        assert_eq!(merge_stacks(10, MAX_STACK + 1, MAX_STACK), None);
        assert_eq!(
            merge_stacks(60, 75, 100),
            Some(StackPair { first: 100, second: 35 })
        );
        assert_eq!(
            merge_stacks(2_000_000_000, MAX_STACK - 2_000_000_000, MAX_STACK),
            Some(StackPair { first: MAX_STACK, second: 0 })
        );
    }

    #[test]
    fn warehouse_fee_deposit_and_withdraw() {
        assert_eq!(warehouse_deposit_fee(0), Some(0));
        assert_eq!(warehouse_deposit_fee(1), Some(30));
        assert_eq!(warehouse_deposit_fee(5), Some(150));
        assert_eq!(warehouse_deposit_fee(MAX_ADENA), None);

        let base = WarehouseState {
            inv_adena: 1000,
            wh_adena: 500,
            inv_item: 200,
            wh_item: 50,
        };
        assert_eq!(warehouse_deposit(base, 0, 30), None);
        assert_eq!(warehouse_deposit(base, 201, 30), None);
        assert_eq!(warehouse_deposit(base, 10, 1001), None);
        let dep = warehouse_deposit(base, 40, 30).unwrap();
        assert_eq!(
            dep,
            WarehouseState {
                inv_adena: 970,
                wh_adena: 500,
                inv_item: 160,
                wh_item: 90,
            }
        );
        assert_eq!(dep.inv_item + dep.wh_item, base.inv_item + base.wh_item);

        assert_eq!(warehouse_withdraw(dep, 0), None);
        assert_eq!(warehouse_withdraw(dep, 91), None);
        let wd = warehouse_withdraw(dep, 90).unwrap();
        assert_eq!(wd.inv_item, 250);
        assert_eq!(wd.wh_item, 0);
    }

    #[test]
    fn apply_enchant_and_siege_delay() {
        assert_eq!(
            apply_enchant(0, 3, 0, false, false),
            Some(EnchantOutcome { level: 1, broken: false })
        );
        assert_eq!(
            apply_enchant(2, 3, 0, false, false),
            Some(EnchantOutcome { level: 3, broken: false })
        );
        assert_eq!(
            apply_enchant(3, 3, 0, true, false),
            Some(EnchantOutcome { level: 4, broken: false })
        );
        assert_eq!(
            apply_enchant(3, 3, 0, false, true),
            Some(EnchantOutcome { level: 0, broken: false })
        );
        assert_eq!(
            apply_enchant(3, 3, 0, false, false),
            Some(EnchantOutcome { level: 0, broken: true })
        );
        assert_eq!(apply_enchant(16, 3, 16, true, false), None);
        assert_eq!(apply_enchant(MAX_ENCHANT_HARD_LIMIT, 3, 0, true, false), None);

        assert_eq!(siege_mass_teleporter_delay_ms(false), 30_000);
        assert_eq!(siege_mass_teleporter_delay_ms(true), 480_000);
    }
}
