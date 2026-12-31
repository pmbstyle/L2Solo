//! Pure-safe Chronicle 4 warehouse, direct P2P trade, and pet-lock eligibility rules.
//!
//! Extracted from `l2-server` (`game_server::warehouse`, `game_server::trade`).
//! Currently wired into both `l2-server` and `l2-c4-conformance`:
//! - `WAREHOUSE_INTERACTION_RADIUS`, `is_warehouse_npc_talk`, `can_deposit_item` (`warehouse.rs`)
//! - `MAX_TRADE_LINES`, `is_tradeable_item` (`trade.rs`)
//!
//! Reference pure-core helpers ready for runtime cutover (called by `l2-c4-conformance`):
//! - `can_withdraw_item`, `is_warehouse_actor_blocked`, `is_warehouse_npc_allowed`
//! - `validate_trade_offer_line` (checks `duplicate_object_id` before `line-limit`/`amount`)
//! - `is_pet_locked`

use crate::paperdoll::{is_castle_regalia, is_drop_restricted};

/// C4 warehouse NPC interaction radius.
pub const WAREHOUSE_INTERACTION_RADIUS: f64 = 300.0;
/// Arena Manager NPC id (excluded from warehouse talk even if title matches).
pub const ARENA_MANAGER_NPC_ID: u32 = 8225;
/// Chronicle 4 castle warehouse keeper NPC ids whose template titles hold the castle name.
pub const CASTLE_WAREHOUSE_KEEPER_NPC_IDS: &[u32] = &[
    8068, // Gludio Castle Warehouse Keeper
    8069, // Dion Castle Warehouse Keeper
    8070, // Giran Castle Warehouse Keeper
    8071, // Oren Castle Warehouse Keeper
    8072, // Aden Castle Warehouse Keeper
    8073, // Innadril Castle Warehouse Keeper
    8754, // Goddard Castle Warehouse Keeper
];
/// Defensive upper bound on one side's offered lines in a direct P2P trade.
pub const MAX_TRADE_LINES: usize = 64;

/// Returns `true` when the NPC uses the generic warehouse greeting.
#[inline]
pub fn is_warehouse_npc_talk(npc_self_id: u32, title: &str) -> bool {
    if npc_self_id == ARENA_MANAGER_NPC_ID {
        return false;
    }
    if CASTLE_WAREHOUSE_KEEPER_NPC_IDS.contains(&npc_self_id) {
        return true;
    }
    title.eq_ignore_ascii_case("Warehouse Keeper")
        || title.eq_ignore_ascii_case("Warehouse Chief")
        || title.eq_ignore_ascii_case("Warehouse Freightman")
        || title.eq_ignore_ascii_case("Freightman")
}

/// Returns `true` when an inventory item may be deposited into a personal warehouse.
#[inline]
pub fn can_deposit_item(
    self_id: u32,
    amount: i64,
    equipped: bool,
    class2: i32,
    kind: Option<&str>,
    pet_locked: bool,
) -> bool {
    if amount <= 0 || equipped || pet_locked || is_castle_regalia(self_id) || class2 == 3 {
        return false;
    }
    !matches!(kind, Some("Other.Quest"))
}

/// Returns `true` when a personal warehouse withdrawal request is eligible.
#[inline]
pub fn can_withdraw_item(
    owned_by_account: bool,
    pet_locked: bool,
    stackable: bool,
    row_amount: i64,
    amount_requested: i64,
) -> bool {
    if !owned_by_account || pet_locked || row_amount <= 0 || amount_requested <= 0 {
        return false;
    }
    if stackable {
        amount_requested <= row_amount
    } else {
        amount_requested == 1 && row_amount >= 1
    }
}

/// Returns `true` when an actor's live state blocks warehouse operations.
#[inline]
pub fn is_warehouse_actor_blocked(
    dead: bool,
    leaving: bool,
    private_store: bool,
    active_enchant: bool,
    active_trade: bool,
) -> bool {
    dead || leaving || private_store || active_enchant || active_trade
}

/// Returns `true` when a warehouse NPC interaction is allowed for the given state/distance.
#[inline]
pub fn is_warehouse_npc_allowed(
    npc_self_id: u32,
    title: &str,
    living: bool,
    window_open: bool,
    distance: f64,
    arena_manager: bool,
) -> bool {
    if arena_manager || !living || !window_open || !distance.is_finite() || distance < 0.0 {
        return false;
    }
    distance <= WAREHOUSE_INTERACTION_RADIUS && is_warehouse_npc_talk(npc_self_id, title)
}

/// Returns `true` when an inventory item may be traded in a direct P2P trade.
#[inline]
pub fn is_tradeable_item(
    self_id: u32,
    amount: i64,
    equipped: bool,
    class2: i32,
    kind: Option<&str>,
    pet_locked: bool,
) -> bool {
    if amount <= 0 || equipped || pet_locked || is_drop_restricted(self_id) || class2 == 3 {
        return false;
    }
    !matches!(kind, Some("Other.Quest" | "Other.PetCollar"))
}

/// Validates a direct P2P trade offer line count/duplication/line-limit.
#[inline]
pub fn validate_trade_offer_line(
    lines: usize,
    duplicate_object_id: bool,
    stackable: bool,
    amount: i64,
    owned: i64,
) -> Option<&'static str> {
    if duplicate_object_id {
        return Some("duplicate-object");
    }
    if lines >= MAX_TRADE_LINES {
        return Some("line-limit");
    }
    if !stackable && amount != 1 {
        return Some("non-stackable-count");
    }
    if amount <= 0 || amount > owned {
        return Some("amount");
    }
    None
}

/// Returns `true` when an inventory item may be sold to an NPC shop.
#[inline]
pub fn is_npc_sellable_item(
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
        || self_id == 57
        || is_drop_restricted(self_id)
        || class2 == 3
    {
        return false;
    }
    !matches!(kind, Some("Other.Quest"))
}

/// Returns `true` when an item is eligible to be consumed as a craft material.
#[inline]
pub fn is_craft_material_allowed(pet_locked: bool, otherwise_eligible: bool) -> bool {
    otherwise_eligible && !pet_locked
}

/// Returns `true` when an item may be dropped onto the ground (pet-lock aware).
#[inline]
pub fn is_droppable_item(self_id: u32, pet_locked: bool, otherwise_eligible: bool) -> bool {
    otherwise_eligible && !pet_locked && !is_drop_restricted(self_id)
}

/// Returns `true` when an actor's live state blocks destroying an inventory item (`0x59`).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn is_destroy_actor_blocked(
    dead: bool,
    private_store: bool,
    active_enchant: bool,
    active_merchant_trade: bool,
    active_trade: bool,
    active_warehouse: bool,
    manufacture_shop: bool,
) -> bool {
    dead || private_store
        || active_enchant
        || active_merchant_trade
        || active_trade
        || active_warehouse
        || manufacture_shop
}

/// Returns `true` when an inventory item may be destroyed via `RequestDestroyItem` (`0x59`).
///
/// Quest items remain destroyable in C4 so players can clear stuck quests, while
/// equipped items, locked pet control items, hero weapons, and castle regalia
/// are refused.
#[inline]
pub fn is_destroyable_item(
    self_id: u32,
    amount: i64,
    equipped: bool,
    pet_locked: bool,
    hero_indestructible: bool,
) -> bool {
    amount > 0
        && !equipped
        && !pet_locked
        && !hero_indestructible
        && !is_castle_regalia(self_id)
}

/// Returns `true` when a pet collar item is locked by active summon/death/expiry state.
#[inline]
pub fn is_pet_locked(in_use: bool, dead: bool, expired: bool) -> bool {
    in_use || dead || expired
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warehouse_deposit_matches_c4_rules() {
        assert!(can_deposit_item(1060, 5, false, 5, Some("Other.Potion"), false));
        assert!(can_deposit_item(57, 100, false, 4, Some("Other.None"), false));
        assert!(can_deposit_item(5789, 10, false, 5, Some("Other.Shot"), false));
        assert!(!can_deposit_item(51, 1, true, 0, Some("Weapon.Sword"), false));
        assert!(!can_deposit_item(2375, 1, false, 5, Some("Other.PetCollar"), true));
        assert!(!can_deposit_item(6834, 1, false, 1, Some("Armor.Wear"), false));
        assert!(!can_deposit_item(1000, 1, false, 3, Some("Other.Quest"), false));
        assert!(!can_deposit_item(1060, 0, false, 5, Some("Other.Potion"), false));
    }

    #[test]
    fn warehouse_npc_talk_handles_freightman_and_arena_manager() {
        assert!(is_warehouse_npc_talk(7005, "Warehouse Keeper"));
        assert!(is_warehouse_npc_talk(7005, "Warehouse Chief"));
        assert!(is_warehouse_npc_talk(7005, "Warehouse Freightman"));
        assert!(is_warehouse_npc_talk(7005, "Freightman"));
        for &castle_keeper_id in CASTLE_WAREHOUSE_KEEPER_NPC_IDS {
            assert!(
                is_warehouse_npc_talk(castle_keeper_id, ""),
                "castle keeper {castle_keeper_id} must expose warehouse access"
            );
        }
        assert!(is_warehouse_npc_talk(8068, "Gludio"));
        assert!(is_warehouse_npc_talk(8754, ""));
        assert!(!is_warehouse_npc_talk(ARENA_MANAGER_NPC_ID, "Warehouse Keeper"));
        assert!(!is_warehouse_npc_talk(8226, ""));
        assert!(!is_warehouse_npc_talk(7005, "Merchant"));
    }

    #[test]
    fn trade_eligibility_and_offer_validation() {
        assert!(is_tradeable_item(57, 100, false, 4, Some("Other.None"), false));
        assert!(is_tradeable_item(6842, 1, false, 1, Some("Armor.Wear"), false));
        assert!(!is_tradeable_item(6834, 1, false, 1, Some("Armor.Wear"), false));
        assert!(!is_tradeable_item(5789, 10, false, 5, Some("Other.Shot"), false));
        assert!(!is_tradeable_item(3870, 1, false, 3, Some("Other.Quest"), false));
        assert!(!is_tradeable_item(2375, 1, false, 5, Some("Other.PetCollar"), false));
        assert!(!is_tradeable_item(7694, 1, false, 1, Some("Armor.None"), false));
        assert!(!is_npc_sellable_item(7694, 1, false, 1, Some("Armor.None"), false));
        assert!(!is_droppable_item(7694, false, true));
        assert!(is_npc_sellable_item(6842, 1, false, 1, Some("Armor.Wear"), false));

        assert_eq!(validate_trade_offer_line(0, false, true, 5, 10), None);
        assert_eq!(validate_trade_offer_line(0, false, true, 11, 10), Some("amount"));
        assert_eq!(validate_trade_offer_line(0, false, false, 2, 2), Some("non-stackable-count"));
        assert_eq!(validate_trade_offer_line(1, true, false, 1, 1), Some("duplicate-object"));
        assert_eq!(validate_trade_offer_line(64, false, true, 1, 10), Some("line-limit"));
    }

    #[test]
    fn destroy_actor_and_item_guards() {
        assert!(!is_destroy_actor_blocked(false, false, false, false, false, false, false));
        assert!(is_destroy_actor_blocked(true, false, false, false, false, false, false));
        assert!(is_destroy_actor_blocked(false, true, false, false, false, false, false));
        assert!(is_destroy_actor_blocked(false, false, true, false, false, false, false));
        assert!(is_destroy_actor_blocked(false, false, false, true, false, false, false));
        assert!(is_destroy_actor_blocked(false, false, false, false, true, false, false));
        assert!(is_destroy_actor_blocked(false, false, false, false, false, true, false));
        assert!(is_destroy_actor_blocked(false, false, false, false, false, false, true));

        assert!(is_destroyable_item(1, 1, false, false, false));
        assert!(is_destroyable_item(17, 10, false, false, false));
        assert!(!is_destroyable_item(1, 0, false, false, false));
        assert!(!is_destroyable_item(1, -1, false, false, false));
        assert!(!is_destroyable_item(1, 1, true, false, false));
        assert!(!is_destroyable_item(2375, 1, false, true, false));
        assert!(!is_destroyable_item(6611, 1, false, false, true));
        assert!(!is_destroyable_item(6834, 1, false, false, false));
    }

    #[test]
    fn pet_lock_or_semantics() {
        assert!(!is_pet_locked(false, false, false));
        assert!(is_pet_locked(true, false, false));
        assert!(is_pet_locked(false, true, false));
        assert!(is_pet_locked(false, false, true));
    }
}
