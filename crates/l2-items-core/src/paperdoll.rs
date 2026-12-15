//! Pure-safe C4 paperdoll slot conflict rules, item drop restrictions, and pickup capacity checks.

pub const SLOT_UNDERWEAR: i32 = 0;
pub const SLOT_EAR_R: i32 = 1;
pub const SLOT_EAR_L: i32 = 2;
pub const SLOT_NECK: i32 = 3;
pub const SLOT_FINGER_R: i32 = 4;
pub const SLOT_FINGER_L: i32 = 5;
pub const SLOT_HEAD: i32 = 6;
pub const SLOT_WEAPON: i32 = 7;
pub const SLOT_SHIELD: i32 = 8;
pub const SLOT_HANDS: i32 = 9;
pub const SLOT_CHEST: i32 = 10;
pub const SLOT_PANTS: i32 = 11;
pub const SLOT_FEET: i32 = 12;
pub const SLOT_CLOAK: i32 = 13;
pub const SLOT_DUAL: i32 = 14;
pub const SLOT_FULL_ARMOR: i32 = 15;
pub const SLOT_HAIR: i32 = 16;

const BEGINNER_SOULSHOT_ID: u32 = 5789;
const BEGINNER_SPIRITSHOT_ID: u32 = 5790;
const CLAN_AMBITION_SEAL_ID: u32 = 3870;

/// Returns `true` for C4 wearable categories (`Weapon.*` and `Armor.*`, including jewelry).
#[inline]
pub fn is_wearable_kind(kind: &str) -> bool {
    matches!(kind.split('.').next(), Some("Armor" | "Weapon"))
}

/// Returns `true` for pet-only equipment items (`data/Pets/c4-gear.json`) that players cannot equip.
#[inline]
pub fn is_pet_gear(self_id: u32) -> bool {
    matches!(
        self_id,
        2505 | 2506 | 3439 | 3891..=3925 | 4234 | 4235 | 4237 | 4238 | 5170..=5191 | 5216 | 5217
    )
}

/// Returns `true` for castle lord/member regalia items (`CastleServices.isRegalia`).
#[inline]
pub fn is_castle_regalia(self_id: u32) -> bool {
    (6834..=6841).contains(&self_id)
}

/// Returns `true` when an item cannot be dropped onto the ground (`Backpack.dropItem`).
#[inline]
pub fn is_drop_restricted(self_id: u32) -> bool {
    self_id == BEGINNER_SOULSHOT_ID
        || self_id == BEGINNER_SPIRITSHOT_ID
        || self_id == CLAN_AMBITION_SEAL_ID
        || is_castle_regalia(self_id)
}

/// Converts a C4 `UnequipItem` bitmask (single power-of-two bit) into a paperdoll slot index.
#[inline]
pub fn unequip_mask_to_slot(mask: u32) -> Option<i32> {
    if mask != 0 && mask.is_power_of_two() {
        Some(mask.trailing_zeros() as i32)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquippedSlotItem {
    pub item_id: i64,
    pub self_id: u32,
    pub slot: i32,
    pub is_wearable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipPlan {
    pub target_slot: i32,
    pub unequip_ids: Vec<i64>,
}

/// Computes the target paperdoll slot and conflicting equipped item IDs to unequip,
/// mirroring `Backpack.equipGear` (earring/ring pair selection, two-hand vs weapon+shield,
/// full-body armor vs chest+pants, and slot replacement).
pub fn plan_equip(
    equipped: &[EquippedSlotItem],
    item_id: i64,
    canonical_slot: i32,
) -> Option<EquipPlan> {
    if !(0..=31).contains(&canonical_slot) {
        return None;
    }

    let slot_occupied_by_other = |slot: i32| -> bool {
        equipped
            .iter()
            .any(|it| it.is_wearable && it.slot == slot && it.item_id != item_id)
    };
    let slot_occupied_by_any = |slot: i32| -> bool {
        equipped.iter().any(|it| it.is_wearable && it.slot == slot)
    };

    let target_slot = match canonical_slot {
        SLOT_EAR_R | SLOT_EAR_L => {
            let other = if canonical_slot == SLOT_EAR_R {
                SLOT_EAR_L
            } else {
                SLOT_EAR_R
            };
            if slot_occupied_by_other(canonical_slot) && !slot_occupied_by_any(other) {
                other
            } else {
                canonical_slot
            }
        }
        SLOT_FINGER_R | SLOT_FINGER_L => {
            let other = if canonical_slot == SLOT_FINGER_R {
                SLOT_FINGER_L
            } else {
                SLOT_FINGER_R
            };
            if slot_occupied_by_other(canonical_slot) && !slot_occupied_by_any(other) {
                other
            } else {
                canonical_slot
            }
        }
        s => s,
    };

    let mut unequip_ids = Vec::new();
    for it in equipped {
        if !it.is_wearable || it.item_id == item_id {
            continue;
        }
        let conflicts = it.slot == target_slot
            || match target_slot {
                SLOT_WEAPON | SLOT_SHIELD => it.slot == SLOT_DUAL,
                SLOT_DUAL => it.slot == SLOT_WEAPON || it.slot == SLOT_SHIELD,
                SLOT_CHEST | SLOT_PANTS => it.slot == SLOT_FULL_ARMOR,
                SLOT_FULL_ARMOR => it.slot == SLOT_CHEST || it.slot == SLOT_PANTS,
                _ => false,
            };
        if conflicts && !unequip_ids.contains(&it.item_id) {
            unequip_ids.push(it.item_id);
        }
    }

    Some(EquipPlan {
        target_slot,
        unequip_ids,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickupRefusal {
    Slots,
    Weight,
}

/// Pure C4 inventory pickup capacity check (`PickupCapacity.refusal`).
pub fn pickup_capacity_refusal(
    slots: usize,
    load: f64,
    limit: usize,
    max_load: f64,
    held_stack: bool,
    drop_stackable: bool,
    drop_mass: f64,
    drop_amount: i64,
) -> Option<PickupRefusal> {
    if drop_amount <= 0 {
        return Some(PickupRefusal::Slots);
    }
    let added_slots = if drop_stackable {
        usize::from(!held_stack)
    } else {
        usize::try_from(drop_amount).unwrap_or(usize::MAX)
    };
    if slots.saturating_add(added_slots) > limit {
        return Some(PickupRefusal::Slots);
    }
    if drop_mass > 0.0 && max_load.is_finite() && load + drop_mass * (drop_amount as f64) > max_load {
        return Some(PickupRefusal::Weight);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equip_plan_resolves_two_hand_full_armor_and_paired_jewelry() {
        let eq = [
            EquippedSlotItem {
                item_id: 1,
                self_id: 2369,
                slot: SLOT_WEAPON,
                is_wearable: true,
            },
            EquippedSlotItem {
                item_id: 2,
                self_id: 20,
                slot: SLOT_SHIELD,
                is_wearable: true,
            },
            EquippedSlotItem {
                item_id: 3,
                self_id: 112,
                slot: SLOT_EAR_R,
                is_wearable: true,
            },
            EquippedSlotItem {
                item_id: 4,
                self_id: 1146,
                slot: SLOT_CHEST,
                is_wearable: true,
            },
            EquippedSlotItem {
                item_id: 5,
                self_id: 1147,
                slot: SLOT_PANTS,
                is_wearable: true,
            },
        ];

        // Equipping a two-hand weapon unequips both right-hand weapon and shield.
        let dual_plan = plan_equip(&eq, 10, SLOT_DUAL).unwrap();
        assert_eq!(dual_plan.target_slot, SLOT_DUAL);
        assert_eq!(dual_plan.unequip_ids, vec![1, 2]);

        // Equipping a second earring automatically selects the free left ear slot.
        let ear_plan = plan_equip(&eq, 11, SLOT_EAR_R).unwrap();
        assert_eq!(ear_plan.target_slot, SLOT_EAR_L);
        assert!(ear_plan.unequip_ids.is_empty());

        // Equipping full-body armor unequips both chest and pants.
        let full_plan = plan_equip(&eq, 12, SLOT_FULL_ARMOR).unwrap();
        assert_eq!(full_plan.target_slot, SLOT_FULL_ARMOR);
        assert_eq!(full_plan.unequip_ids, vec![4, 5]);

        // Positive & negative controls for unequip mask and pickup capacity.
        assert_eq!(unequip_mask_to_slot(1 << SLOT_WEAPON), Some(SLOT_WEAPON));
        assert_eq!(unequip_mask_to_slot(0), None);
        assert_eq!(unequip_mask_to_slot(3), None);
        assert_eq!(
            pickup_capacity_refusal(80, 100.0, 80, 1000.0, true, true, 0.0, 50),
            None
        );
        assert_eq!(
            pickup_capacity_refusal(80, 100.0, 80, 1000.0, false, true, 0.0, 50),
            Some(PickupRefusal::Slots)
        );
        assert_eq!(
            pickup_capacity_refusal(10, 990.0, 80, 1000.0, true, true, 5.0, 3),
            Some(PickupRefusal::Weight)
        );
    }
}
