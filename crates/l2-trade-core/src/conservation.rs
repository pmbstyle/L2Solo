//! Pure Chronicle 4 trade, private store, and warehouse validation and
//! conservation primitives (zero dependencies, zero unsafe).

/// Chronicle 4 signed 32-bit wire protocol Adena cap (`i32::MAX`).
pub const MAX_ADENA: i64 = i32::MAX as i64;
/// Chronicle 4 signed 32-bit wire protocol item stack cap (`i32::MAX`).
pub const MAX_STACK: i64 = i32::MAX as i64;
/// Wire `private_store_type` for a standard Private Store Sell.
pub const PRIVATE_STORE_TYPE_SELL: u8 = 1;
/// Wire `private_store_type` for a Package Sell store (`package_sale = true`).
pub const PRIVATE_STORE_TYPE_PACKAGE_SELL: u8 = 8;

/// Returns the C4 wire `private_store_type` for a sell store (`8` for package, `1` otherwise).
#[inline]
pub const fn sell_store_wire_type(package_sale: bool) -> u8 {
    if package_sale {
        PRIVATE_STORE_TYPE_PACKAGE_SELL
    } else {
        PRIVATE_STORE_TYPE_SELL
    }
}

/// Returns `true` when `store_type` represents an active sell or package-sell store.
#[inline]
pub const fn is_sell_store_wire_type(store_type: u8) -> bool {
    store_type == PRIVATE_STORE_TYPE_SELL || store_type == PRIVATE_STORE_TYPE_PACKAGE_SELL
}

/// Validates a buy request line against an active sell store line.
///
/// For Package Sell (`package_sale == true`), the buyer must purchase the full
/// bundle (`requested_len == offered_len`) and the exact full quantity of every
/// line (`requested_amount == line_count`).
#[inline]
pub const fn package_sell_request_valid(
    package_sale: bool,
    offered_len: usize,
    requested_len: usize,
    line_count: i64,
    requested_amount: i64,
) -> bool {
    if line_count <= 0 || requested_amount <= 0 || requested_amount > line_count {
        return false;
    }
    if package_sale {
        requested_len == offered_len && requested_amount == line_count
    } else {
        true
    }
}

/// Computes `amount * unit_price` enforcing positive `amount`, non-negative
/// `unit_price`, and signed 32-bit C4 wire bounds (`<= MAX_ADENA`).
#[inline]
pub fn checked_line_total(amount: i64, unit_price: i64) -> Option<i64> {
    if amount <= 0 || unit_price < 0 || amount > MAX_STACK {
        return None;
    }
    amount.checked_mul(unit_price).filter(|&v| v <= MAX_ADENA)
}

/// Computes `current + delta` enforcing non-negative operands and `<= MAX_ADENA`.
#[inline]
pub fn checked_adena_sum(current: i64, delta: i64) -> Option<i64> {
    if current < 0 || delta < 0 {
        return None;
    }
    current.checked_add(delta).filter(|&v| v <= MAX_ADENA)
}

/// Computes total warehouse deposit fee `line_count * fee_per_slot` enforcing
/// non-negative `fee_per_slot` and `<= MAX_ADENA`.
#[inline]
pub fn checked_warehouse_deposit_fee(line_count: usize, fee_per_slot: i64) -> Option<i64> {
    if fee_per_slot < 0 || fee_per_slot > MAX_ADENA {
        return None;
    }
    let count = i64::try_from(line_count).ok()?;
    count.checked_mul(fee_per_slot).filter(|&v| v <= MAX_ADENA)
}

/// Returns `true` when an actor in a clan may view/use/withdraw from the clan
/// warehouse (`clan_level >= 1` and either clan leader or granted `view_wh_bit`).
#[inline]
pub const fn clan_warehouse_access_allowed(
    clan_level: i32,
    is_leader: bool,
    privileges: i32,
    view_wh_bit: i32,
) -> bool {
    clan_level >= 1 && (is_leader || (privileges & view_wh_bit) == view_wh_bit)
}

/// Validates and computes `(new_source, new_dest)` for transferring `transfer_amount`
/// items from a stack of `source_amount` into a stack of `dest_amount` while
/// preserving `source_amount + dest_amount == new_source + new_dest <= MAX_STACK`.
#[inline]
pub fn checked_stack_delta(
    source_amount: i64,
    transfer_amount: i64,
    dest_amount: i64,
) -> Option<(i64, i64)> {
    if transfer_amount <= 0
        || source_amount < transfer_amount
        || source_amount > MAX_STACK
        || dest_amount < 0
    {
        return None;
    }
    let new_source = source_amount - transfer_amount;
    let new_dest = dest_amount
        .checked_add(transfer_amount)
        .filter(|&v| v <= MAX_STACK)?;
    Some((new_source, new_dest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sell_store_wire_types_match_c4() {
        assert_eq!(sell_store_wire_type(false), 1);
        assert_eq!(sell_store_wire_type(true), 8);
        assert!(is_sell_store_wire_type(1));
        assert!(is_sell_store_wire_type(8));
        assert!(!is_sell_store_wire_type(0));
        assert!(!is_sell_store_wire_type(2));
        assert!(!is_sell_store_wire_type(3));
        assert!(!is_sell_store_wire_type(5));
        assert!(!is_sell_store_wire_type(7));
        assert!(!is_sell_store_wire_type(9));
    }

    #[test]
    fn package_sell_request_enforces_exact_bundle() {
        assert!(package_sell_request_valid(false, 2, 1, 5, 1));
        assert!(package_sell_request_valid(false, 2, 1, 5, 5));
        assert!(!package_sell_request_valid(false, 2, 1, 5, 0));
        assert!(!package_sell_request_valid(false, 2, 1, 5, 6));
        assert!(!package_sell_request_valid(false, 2, 1, 0, 0));
        assert!(!package_sell_request_valid(false, 2, 1, -1, 1));

        assert!(package_sell_request_valid(true, 2, 2, 5, 5));
        assert!(!package_sell_request_valid(true, 2, 1, 5, 5));
        assert!(!package_sell_request_valid(true, 2, 3, 5, 5));
        assert!(!package_sell_request_valid(true, 2, 2, 5, 4));
        assert!(!package_sell_request_valid(true, 2, 2, 5, 0));
        assert!(!package_sell_request_valid(true, 2, 2, 5, 6));
    }

    #[test]
    fn checked_line_total_and_adena_sum_enforce_bounds() {
        assert_eq!(checked_line_total(0, 10), None);
        assert_eq!(checked_line_total(-1, 10), None);
        assert_eq!(checked_line_total(1, -1), None);
        assert_eq!(checked_line_total(MAX_STACK + 1, 0), None);
        assert_eq!(checked_line_total(1, MAX_ADENA + 1), None);
        assert_eq!(checked_line_total(1, 0), Some(0));
        assert_eq!(checked_line_total(3, 150), Some(450));
        assert_eq!(checked_line_total(MAX_ADENA, 1), Some(MAX_ADENA));
        assert_eq!(checked_line_total(MAX_ADENA, 2), None);
        assert_eq!(checked_line_total(1_000_000, 3_000), None);

        assert_eq!(checked_adena_sum(-1, 1), None);
        assert_eq!(checked_adena_sum(1, -1), None);
        assert_eq!(checked_adena_sum(MAX_ADENA + 1, 0), None);
        assert_eq!(checked_adena_sum(0, MAX_ADENA + 1), None);
        assert_eq!(checked_adena_sum(0, 0), Some(0));
        assert_eq!(checked_adena_sum(MAX_ADENA - 1, 1), Some(MAX_ADENA));
        assert_eq!(checked_adena_sum(MAX_ADENA, 1), None);
    }

    #[test]
    fn checked_warehouse_deposit_fee_and_access() {
        assert_eq!(checked_warehouse_deposit_fee(0, 30), Some(0));
        assert_eq!(checked_warehouse_deposit_fee(0, MAX_ADENA), Some(0));
        assert_eq!(checked_warehouse_deposit_fee(0, MAX_ADENA + 1), None);
        assert_eq!(checked_warehouse_deposit_fee(1, 30), Some(30));
        assert_eq!(checked_warehouse_deposit_fee(2, 30), Some(60));
        assert_eq!(checked_warehouse_deposit_fee(2, 0), Some(0));
        assert_eq!(checked_warehouse_deposit_fee(1, -1), None);
        assert_eq!(checked_warehouse_deposit_fee(1, MAX_ADENA + 1), None);
        assert_eq!(checked_warehouse_deposit_fee(usize::MAX, 1), None);
        assert_eq!(checked_warehouse_deposit_fee(MAX_ADENA as usize, 1), Some(MAX_ADENA));
        assert_eq!(checked_warehouse_deposit_fee((MAX_ADENA / 30) as usize + 1, 30), None);

        const VIEW_WH: i32 = 0x04;
        assert!(!clan_warehouse_access_allowed(0, true, VIEW_WH, VIEW_WH));
        assert!(!clan_warehouse_access_allowed(0, false, VIEW_WH, VIEW_WH));
        assert!(!clan_warehouse_access_allowed(-1, true, VIEW_WH, VIEW_WH));
        assert!(clan_warehouse_access_allowed(1, true, 0, VIEW_WH));
        assert!(!clan_warehouse_access_allowed(1, false, 0, VIEW_WH));
        assert!(!clan_warehouse_access_allowed(1, false, 0x02, VIEW_WH));
        assert!(clan_warehouse_access_allowed(1, false, VIEW_WH, VIEW_WH));
        assert!(clan_warehouse_access_allowed(1, false, 0x06, VIEW_WH));
        assert!(clan_warehouse_access_allowed(5, false, VIEW_WH, VIEW_WH));
    }

    #[test]
    fn checked_stack_delta_conserves_items_and_rejects_overflow() {
        assert_eq!(checked_stack_delta(10, 0, 5), None);
        assert_eq!(checked_stack_delta(10, -1, 5), None);
        assert_eq!(checked_stack_delta(10, 11, 0), None);
        assert_eq!(checked_stack_delta(MAX_STACK + 1, 1, 0), None);
        assert_eq!(checked_stack_delta(10, 1, -1), None);
        assert_eq!(checked_stack_delta(10, 1, MAX_STACK + 1), None);
        assert_eq!(checked_stack_delta(10, 1, MAX_STACK), None);

        assert_eq!(checked_stack_delta(10, 10, 0), Some((0, 10)));
        assert_eq!(checked_stack_delta(MAX_STACK, 1, 0), Some((MAX_STACK - 1, 1)));
        assert_eq!(checked_stack_delta(10, 3, 7), Some((7, 10)));
        assert_eq!(checked_stack_delta(100, 1, MAX_STACK - 1), Some((99, MAX_STACK)));
    }
}
