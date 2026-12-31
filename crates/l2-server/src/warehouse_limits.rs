//! Pure C4 personal warehouse and ExStorageMaxCount limits (D2-4).
//!
//! Chronicle 4 personal warehouse capacity comes from the race base plus the
//! Expand Storage (skill 1371) passive bonus:
//!
//! * base 100 slots for non-dwarfs, 120 for dwarfs (race 4);
//! * plus 6 slots per Expand Storage level, clamped to 0..=8, for a maximum of
//!   148 (non-dwarf) or 168 (dwarf);
//! * a warehouse row always occupies one slot; merging into an existing
//!   stackable row costs zero new slots, and withdrawal limits are governed by
//!   the receiver's inventory slot capacity and weight, not by warehouse
//!   capacity.
//!
//! The pre-cutover JS player path used a flat configurable
//! `[GameServer] playerWarehouseSlots` value defaulting to 300, while its bot
//! path and the C4 reference use the race/Expand Storage formula. L2Solo now
//! defaults to the C4 formula and keeps `playerWarehouseSlots` (1..=1000,
//! blank/unset = C4 formula) as an explicit legacy override.
//!
//! This module is zero-dependency and mirrors the clean-room
//! `C4Spec/Warehouse.lean` model pinned by `oracle-vectors/warehouse-capacity.json`.

/// C4 non-dwarf personal warehouse base slots.
pub const WAREHOUSE_BASE_SLOTS_NO_DWARF: u32 = 100;
/// C4 dwarf personal warehouse base slots.
pub const WAREHOUSE_BASE_SLOTS_DWARF: u32 = 120;
/// C4 slots granted per Expand Storage (skill 1371) level.
pub const WAREHOUSE_SLOTS_PER_EXPAND_LEVEL: u32 = 6;
/// Maximum Expand Storage (skill 1371) level used by the capacity clamp.
pub const EXPAND_STORAGE_MAX_LEVEL: u32 = 8;
/// C4 maximum non-dwarf personal warehouse slots (`100 + 8 * 6`).
pub const WAREHOUSE_MAX_SLOTS_NO_DWARF: u32 = 148;
/// C4 maximum dwarf personal warehouse slots (`120 + 8 * 6`).
pub const WAREHOUSE_MAX_SLOTS_DWARF: u32 = 168;
/// C4 dwarf race id (`Race.DWARF`).
pub const DWARF_RACE: i32 = 4;
/// C4 Extra Inventory skill id (`p_enlarge_storage;inventory_normal;1`).
pub const EXTRA_INVENTORY_SKILL_ID: i32 = 332;
/// C4 Extra Sales Slot skill id (`p_enlarge_storage;trade_sell/buy;1`).
pub const EXTRA_SALES_SLOT_SKILL_ID: i32 = 333;
/// C4 Expand Trade (private sell/buy store limit) skill id.
pub const EXPAND_TRADE_SKILL_ID: i32 = 1370;
/// C4 Expand Storage (personal warehouse `whLimit`) skill id.
pub const EXPAND_STORAGE_SKILL_ID: i32 = 1371;
/// C4 Expand Inventory skill id.
pub const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;
/// C4 Expand Dwarven Craft (recipe book) skill id.
pub const EXPAND_DWARVEN_CRAFT_SKILL_ID: i32 = 1368;
/// C4 Expand Common Craft (recipe book) skill id.
pub const EXPAND_COMMON_CRAFT_SKILL_ID: i32 = 1369;
/// C4 clan warehouse ExStorage base field (`20 + 6 * 1371 level`).
pub const CLAN_WAREHOUSE_BASE_SLOTS: u32 = 20;
/// Shared clan warehouse slot capacity used by the native runtime independent
/// of the depositing member's personal Expand Storage (1371) level.
pub const CLAN_WAREHOUSE_SHARED_CAPACITY: usize = 200;
/// Minimum accepted legacy `playerWarehouseSlots` override.
pub const LEGACY_PLAYER_WAREHOUSE_SLOTS_MIN: u16 = 1;
/// Maximum accepted legacy `playerWarehouseSlots` override.
pub const LEGACY_PLAYER_WAREHOUSE_SLOTS_MAX: u16 = 1000;

/// Clamp an Expand skill level to the C4 `0..=8` level range.
#[inline]
fn clamp_expand_level(level: i32) -> u32 {
    level.clamp(0, EXPAND_STORAGE_MAX_LEVEL as i32) as u32
}

/// Effective `inventory_normal` enlarge level across Expand Inventory (`1372`)
/// and Extra Inventory (`332`). Both set the same storage slot parameter in C4.
#[inline]
pub fn effective_expand_inventory_level(expand_1372_level: i32, extra_332_level: i32) -> i32 {
    expand_1372_level.max(extra_332_level).clamp(0, EXPAND_STORAGE_MAX_LEVEL as i32)
}

/// Effective `trade_sell`/`trade_buy` enlarge level across Expand Trade (`1370`)
/// and Extra Sales Slot (`333`). Both set the same trade-slot parameters in C4.
#[inline]
pub fn effective_expand_trade_level(expand_1370_level: i32, extra_333_level: i32) -> i32 {
    expand_1370_level.max(extra_333_level).clamp(0, EXPAND_STORAGE_MAX_LEVEL as i32)
}

/// C4 personal warehouse capacity from race and Expand Storage (1371) level:
/// `(race == 4 ? 120 : 100) + clamp(level, 0, 8) * 6`.
#[inline]
pub fn personal_warehouse_capacity(race: i32, expand_storage_level: i32) -> usize {
    let base = if race == DWARF_RACE {
        WAREHOUSE_BASE_SLOTS_DWARF
    } else {
        WAREHOUSE_BASE_SLOTS_NO_DWARF
    };
    (base + clamp_expand_level(expand_storage_level) * WAREHOUSE_SLOTS_PER_EXPAND_LEVEL) as usize
}

/// Effective personal warehouse capacity: the explicit legacy
/// `playerWarehouseSlots` override when configured, otherwise the C4
/// race/Expand Storage formula.
#[inline]
pub fn effective_personal_warehouse_capacity(
    race: i32,
    expand_storage_level: i32,
    legacy_player_warehouse_slots: Option<u16>,
) -> usize {
    match legacy_player_warehouse_slots {
        Some(slots) => usize::from(slots),
        None => personal_warehouse_capacity(race, expand_storage_level),
    }
}

/// Whether an explicitly configured legacy `playerWarehouseSlots` value is in
/// the accepted `1..=1000` range (matching pre-cutover JS validation).
#[inline]
pub fn legacy_player_warehouse_slots_valid(slots: u16) -> bool {
    (LEGACY_PLAYER_WAREHOUSE_SLOTS_MIN..=LEGACY_PLAYER_WAREHOUSE_SLOTS_MAX).contains(&slots)
}

/// Personal warehouse deposit admission: a merge into an existing stackable row
/// (`new_slots == 0`) always fits, even for a legacy over-capacity warehouse;
/// adding new rows requires `occupied + new_slots <= capacity`. Mirrors the
/// runtime guard (capacity is checked only when no merge target exists).
#[inline]
pub fn warehouse_deposit_fits(capacity: usize, occupied: usize, new_slots: usize) -> bool {
    new_slots == 0 || occupied.saturating_add(new_slots) <= capacity
}

/// Withdrawal inventory admission with the same "zero new slots always fits"
/// rule: only when at least one inventory slot is added must the projected
/// slot count stay within the inventory capacity.
#[inline]
pub fn inventory_withdraw_fits(capacity: usize, occupied: usize, new_slots: usize) -> bool {
    new_slots == 0 || occupied.saturating_add(new_slots) <= capacity
}

/// C4 inventory slot capacity (`80/100 base + 6 per Expand Inventory 1372
/// level`, clamped to `0..=8`; max 128/148). Shared by item/craft/pickup
/// guards, warehouse withdrawal and `ExStorageMaxCount`.
#[inline]
pub fn inventory_capacity(race: i32, expand_inventory_level: i32) -> usize {
    let base = if race == DWARF_RACE { 100 } else { 80 };
    (base + clamp_expand_level(expand_inventory_level) * 6) as usize
}

/// C4 clan warehouse ExStorage packet field: `20 + 6 * clamp(1371, 0, 8)`.
#[inline]
pub fn clan_warehouse_limit(expand_storage_level: i32) -> usize {
    (CLAN_WAREHOUSE_BASE_SLOTS + clamp_expand_level(expand_storage_level) * 6) as usize
}

/// C4 private sell store limit: `3 + (dwarf ? 1 : 0) + clamp(1370, 0, 8)`.
#[inline]
pub fn private_sell_limit(race: i32, expand_trade_level: i32) -> i32 {
    l2_items_core::store_craft::private_sell_limit(race, expand_trade_level)
}

/// C4 private buy store limit: `4 + (dwarf ? 1 : 0) + clamp(1370, 0, 8)`.
#[inline]
pub fn private_buy_limit(race: i32, expand_trade_level: i32) -> i32 {
    l2_items_core::store_craft::private_buy_limit(race, expand_trade_level)
}

/// C4 recipe book limit: `50 + 6 * clamp(1368/1369, 0, 8)`.
#[inline]
pub fn recipe_limit(expand_craft_level: i32) -> i32 {
    50 + clamp_expand_level(expand_craft_level) as i32 * 6
}

/// Composed `ExStorageMaxCount` packet fields (C4 `0xfe` / JS
/// `Response.exStorageMaxCount`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExStorageMaxCount {
    pub inventory: i32,
    pub warehouse: i32,
    pub clan_warehouse: i32,
    pub private_sell: i32,
    pub private_buy: i32,
    pub dwarf_recipe: i32,
    pub common_recipe: i32,
}

/// C4 `ExStorageMaxCount` composition. The warehouse field is the effective
/// personal warehouse capacity (C4 formula by default, optional legacy
/// override); the clan warehouse field reports the C4 `20 + 6 * 1371` packet
/// value while the native clan warehouse runtime enforces
/// [`CLAN_WAREHOUSE_SHARED_CAPACITY`].
#[inline]
pub fn ex_storage_max_count(
    race: i32,
    expand_inventory_level: i32,
    expand_trade_level: i32,
    expand_storage_level: i32,
    expand_dwarven_craft_level: i32,
    expand_common_craft_level: i32,
    legacy_player_warehouse_slots: Option<u16>,
) -> ExStorageMaxCount {
    ExStorageMaxCount {
        inventory: inventory_capacity(race, expand_inventory_level) as i32,
        warehouse: effective_personal_warehouse_capacity(
            race,
            expand_storage_level,
            legacy_player_warehouse_slots,
        ) as i32,
        clan_warehouse: clan_warehouse_limit(expand_storage_level) as i32,
        private_sell: private_sell_limit(race, expand_trade_level),
        private_buy: private_buy_limit(race, expand_trade_level),
        dwarf_recipe: recipe_limit(expand_dwarven_craft_level),
        common_recipe: recipe_limit(expand_common_craft_level),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_warehouse_capacity_matches_c4_expand_storage_table() {
        // Non-dwarf: 100 base + 6 per level, max 148.
        assert_eq!(personal_warehouse_capacity(0, -1), 100);
        assert_eq!(personal_warehouse_capacity(0, 0), 100);
        assert_eq!(personal_warehouse_capacity(0, 1), 106);
        assert_eq!(personal_warehouse_capacity(0, 4), 124);
        assert_eq!(personal_warehouse_capacity(0, 8), 148);
        assert_eq!(personal_warehouse_capacity(0, 9), 148);
        // Dwarf: 120 base + 6 per level, max 168.
        assert_eq!(personal_warehouse_capacity(4, -3), 120);
        assert_eq!(personal_warehouse_capacity(4, 0), 120);
        assert_eq!(personal_warehouse_capacity(4, 1), 126);
        assert_eq!(personal_warehouse_capacity(4, 4), 144);
        assert_eq!(personal_warehouse_capacity(4, 8), 168);
        assert_eq!(personal_warehouse_capacity(4, 9), 168);
        assert_eq!(personal_warehouse_capacity(4, i32::MAX), 168);
        // Every other race uses the non-dwarf base.
        for race in [1, 2, 3, 5, 7, i32::MIN, i32::MAX] {
            assert_eq!(personal_warehouse_capacity(race, 8), 148, "race {race}");
        }
    }

    #[test]
    fn effective_capacity_honors_only_explicit_legacy_override() {
        assert_eq!(effective_personal_warehouse_capacity(0, 0, None), 100);
        assert_eq!(effective_personal_warehouse_capacity(4, 8, None), 168);
        assert_eq!(effective_personal_warehouse_capacity(0, 0, Some(300)), 300);
        assert_eq!(effective_personal_warehouse_capacity(4, 8, Some(1)), 1);
        assert_eq!(
            effective_personal_warehouse_capacity(0, 8, Some(1000)),
            1000
        );
        assert!(legacy_player_warehouse_slots_valid(1));
        assert!(legacy_player_warehouse_slots_valid(300));
        assert!(legacy_player_warehouse_slots_valid(1000));
        assert!(!legacy_player_warehouse_slots_valid(0));
        assert!(!legacy_player_warehouse_slots_valid(1001));
    }

    #[test]
    fn inventory_and_clan_limits_match_c4_tables() {
        assert_eq!(inventory_capacity(0, 0), 80);
        assert_eq!(inventory_capacity(0, 8), 128);
        assert_eq!(inventory_capacity(4, 0), 100);
        assert_eq!(inventory_capacity(4, 8), 148);
        assert_eq!(inventory_capacity(4, 9), 148);
        assert_eq!(inventory_capacity(0, -1), 80);
        assert_eq!(clan_warehouse_limit(0), 20);
        assert_eq!(clan_warehouse_limit(8), 68);
        assert_eq!(clan_warehouse_limit(9), 68);
        assert_eq!(clan_warehouse_limit(-1), 20);
    }

    #[test]
    fn ex_storage_max_count_composes_all_seven_fields() {
        let human = ex_storage_max_count(0, 0, 0, 0, 0, 0, None);
        assert_eq!(
            human,
            ExStorageMaxCount {
                inventory: 80,
                warehouse: 100,
                clan_warehouse: 20,
                private_sell: 3,
                private_buy: 4,
                dwarf_recipe: 50,
                common_recipe: 50,
            }
        );
        let dwarf = ex_storage_max_count(4, 8, 8, 8, 8, 8, None);
        assert_eq!(
            dwarf,
            ExStorageMaxCount {
                inventory: 148,
                warehouse: 168,
                clan_warehouse: 68,
                private_sell: 12,
                private_buy: 13,
                dwarf_recipe: 98,
                common_recipe: 98,
            }
        );
        let legacy = ex_storage_max_count(0, 0, 0, 8, 0, 0, Some(300));
        assert_eq!(legacy.warehouse, 300);
        assert_eq!(legacy.clan_warehouse, 68);
    }

    #[test]
    fn deposit_and_withdraw_capacity_admission_matches_exact_boundaries() {
        // New rows: exact capacity fits, one past fails.
        assert!(warehouse_deposit_fits(100, 99, 1));
        assert!(!warehouse_deposit_fits(100, 100, 1));
        assert!(warehouse_deposit_fits(148, 147, 1));
        assert!(!warehouse_deposit_fits(148, 148, 1));
        assert!(warehouse_deposit_fits(168, 167, 1));
        assert!(!warehouse_deposit_fits(168, 168, 1));
        // Merging into an existing stackable row needs zero new slots and is
        // still allowed at or above capacity (including legacy migrated rows).
        assert!(warehouse_deposit_fits(100, 100, 0));
        assert!(warehouse_deposit_fits(100, 300, 0));
        assert!(warehouse_deposit_fits(1, 999, 0));
        // Withdrawal checks the receiver inventory capacity with the same rule.
        assert!(inventory_withdraw_fits(80, 79, 1));
        assert!(!inventory_withdraw_fits(80, 80, 1));
        assert!(inventory_withdraw_fits(148, 147, 1));
        assert!(!inventory_withdraw_fits(148, 148, 1));
        assert!(inventory_withdraw_fits(80, 80, 0));
        assert!(inventory_withdraw_fits(80, 120, 0));
        assert!(!inventory_withdraw_fits(148, 147, 2));
        assert!(inventory_withdraw_fits(148, 146, 2));
    }

    #[test]
    fn extra_inventory_332_and_extra_sales_slot_333_integrate_with_expand_skills() {
        assert_eq!(EXTRA_INVENTORY_SKILL_ID, 332);
        assert_eq!(EXTRA_SALES_SLOT_SKILL_ID, 333);
        assert_eq!(effective_expand_inventory_level(0, 1), 1);
        assert_eq!(effective_expand_inventory_level(4, 1), 4);
        assert_eq!(effective_expand_inventory_level(0, 0), 0);
        assert_eq!(inventory_capacity(0, effective_expand_inventory_level(0, 1)), 86);
        assert_eq!(inventory_capacity(4, effective_expand_inventory_level(0, 1)), 106);
        assert_eq!(effective_expand_trade_level(0, 1), 1);
        assert_eq!(effective_expand_trade_level(5, 1), 5);
        assert_eq!(private_sell_limit(0, effective_expand_trade_level(0, 1)), 4);
        assert_eq!(private_buy_limit(0, effective_expand_trade_level(0, 1)), 5);
        assert_eq!(effective_expand_inventory_level(99, 1), 8);
    }
}
