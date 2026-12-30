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
pub const SLOT_ALLDRESS: i32 = 17;

const BEGINNER_SOULSHOT_ID: u32 = 5789;
const BEGINNER_SPIRITSHOT_ID: u32 = 5790;
const CLAN_AMBITION_SEAL_ID: u32 = 3870;
const NOBLESSE_TIARA_ID: u32 = 7694;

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
        || self_id == NOBLESSE_TIARA_ID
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
    plan_equip_with_last_slot(equipped, item_id, canonical_slot, None)
}

/// Same as [`plan_equip`], except when both paired accessory slots (ears `1`/`2`
/// or rings `4`/`5`) are already occupied, it replaces the slot other than
/// `last_paired_slot` so equipping a 3rd ring/earring alternates instead of
/// overwriting the same slot forever.
pub fn plan_equip_with_last_slot(
    equipped: &[EquippedSlotItem],
    item_id: i64,
    canonical_slot: i32,
    last_paired_slot: Option<i32>,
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
            } else if slot_occupied_by_other(canonical_slot)
                && slot_occupied_by_other(other)
                && last_paired_slot == Some(canonical_slot)
            {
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
            } else if slot_occupied_by_other(canonical_slot)
                && slot_occupied_by_other(other)
                && last_paired_slot == Some(canonical_slot)
            {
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
                SLOT_WEAPON | SLOT_SHIELD => matches!(it.slot, SLOT_DUAL | SLOT_ALLDRESS),
                SLOT_DUAL => matches!(it.slot, SLOT_WEAPON | SLOT_SHIELD | SLOT_ALLDRESS),
                SLOT_HEAD | SLOT_HANDS | SLOT_FEET | SLOT_CLOAK => it.slot == SLOT_ALLDRESS,
                SLOT_CHEST | SLOT_PANTS => matches!(it.slot, SLOT_FULL_ARMOR | SLOT_ALLDRESS),
                SLOT_FULL_ARMOR => matches!(it.slot, SLOT_CHEST | SLOT_PANTS | SLOT_ALLDRESS),
                SLOT_ALLDRESS => (SLOT_HEAD..=SLOT_FULL_ARMOR).contains(&it.slot),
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

/// Maximum horizontal XY radius for dropping an item onto the ground (C4).
pub const MAX_DROP_DISTANCE_XY: f64 = 150.0;
/// Maximum vertical Z delta for dropping an item onto the ground (C4).
pub const MAX_DROP_Z_DELTA: f64 = 50.0;

/// Checks whether an inventory item row satisfies C4 stackable amount invariants.
#[inline]
pub fn is_valid_item_row_amount(stackable: bool, amount: i64) -> bool {
    if amount <= 0 {
        return false;
    }
    stackable || amount == 1
}

/// Checks whether two stackable inventory rows share a compatible merge key:
/// same `self_id`, same `enchant`, and neither carries pet metadata.
#[inline]
pub fn stacks_merge_compatible(
    a_self_id: u32,
    a_enchant: i32,
    a_has_pet_meta: bool,
    b_self_id: u32,
    b_enchant: i32,
    b_has_pet_meta: bool,
) -> bool {
    a_self_id == b_self_id
        && a_enchant == b_enchant
        && !a_has_pet_meta
        && !b_has_pet_meta
}

/// Evaluates whether a player `DropItem` request is allowed by C4 rules.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn check_drop_item_allowed(
    alive: bool,
    count: i64,
    owned: i64,
    stackable: bool,
    dx: f64,
    dy: f64,
    dz: f64,
    restricted: bool,
    blocked: bool,
) -> Result<(), &'static str> {
    if !alive {
        return Err("not-alive");
    }
    if count <= 0 {
        return Err("count");
    }
    if !stackable && count != 1 {
        return Err("non-stackable-count");
    }
    if count > owned {
        return Err("owned");
    }
    if !dx.is_finite()
        || !dy.is_finite()
        || !dz.is_finite()
        || dx * dx + dy * dy > MAX_DROP_DISTANCE_XY * MAX_DROP_DISTANCE_XY
        || dz.abs() > MAX_DROP_Z_DELTA
    {
        return Err("range");
    }
    if restricted {
        return Err("restricted");
    }
    if blocked {
        return Err("blocked");
    }
    Ok(())
}

/// Computes ground-item spawn multiplicity, enchant preservation, and pet-metadata
/// preservation flag for a dropped or rewarded item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemSpawnPlan {
    pub instances: i64,
    pub instance_amount: i64,
    pub dropped_enchant: i32,
    pub preserves_pet_metadata: bool,
}

#[inline]
pub fn plan_item_spawn(stackable: bool, amount: i64, enchant: i32) -> ItemSpawnPlan {
    let amt = amount.max(0);
    if stackable {
        ItemSpawnPlan {
            instances: i64::from(amt > 0),
            instance_amount: amt,
            dropped_enchant: 0,
            preserves_pet_metadata: true,
        }
    } else {
        ItemSpawnPlan {
            instances: amt,
            instance_amount: i64::from(amt > 0),
            dropped_enchant: enchant.max(0),
            preserves_pet_metadata: true,
        }
    }
}

/// Checks whether a player can add `amount` to an existing stackable row
/// without overflowing `i32::MAX` (`MAX_STACK`).
#[inline]
pub fn can_pickup_merge_stack(existing_amount: i64, drop_amount: i64) -> bool {
    if drop_amount <= 0 || existing_amount < 0 {
        return false;
    }
    existing_amount
        .checked_add(drop_amount)
        .is_some_and(|sum| sum <= i64::from(i32::MAX))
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

    #[test]
    fn paired_accessory_swap_alternates_slots_when_both_occupied() {
        // Equip R1 -> SLOT_FINGER_R, R2 -> SLOT_FINGER_L, R3 -> alternates back to SLOT_FINGER_R,
        // R1 re-equip -> alternates to SLOT_FINGER_L (displacing R2, keeping R3!).
        let mut eq: Vec<EquippedSlotItem> = Vec::new();
        let p1 = plan_equip_with_last_slot(&eq, 101, SLOT_FINGER_R, None).unwrap();
        assert_eq!(p1.target_slot, SLOT_FINGER_R);
        assert!(p1.unequip_ids.is_empty());
        eq.push(EquippedSlotItem { item_id: 101, self_id: 116, slot: p1.target_slot, is_wearable: true });

        let p2 = plan_equip_with_last_slot(&eq, 102, SLOT_FINGER_R, Some(p1.target_slot)).unwrap();
        assert_eq!(p2.target_slot, SLOT_FINGER_L);
        assert!(p2.unequip_ids.is_empty());
        eq.push(EquippedSlotItem { item_id: 102, self_id: 875, slot: p2.target_slot, is_wearable: true });

        // Both occupied, last = L -> replaces R (101).
        let p3 = plan_equip_with_last_slot(&eq, 103, SLOT_FINGER_R, Some(p2.target_slot)).unwrap();
        assert_eq!(p3.target_slot, SLOT_FINGER_R);
        assert_eq!(p3.unequip_ids, vec![101]);
        eq.retain(|it| !p3.unequip_ids.contains(&it.item_id));
        eq.push(EquippedSlotItem { item_id: 103, self_id: 876, slot: p3.target_slot, is_wearable: true });

        // Both occupied, last = R -> replaces L (102), keeping R3 (103)!
        let p4 = plan_equip_with_last_slot(&eq, 101, SLOT_FINGER_R, Some(p3.target_slot)).unwrap();
        assert_eq!(p4.target_slot, SLOT_FINGER_L);
        assert_eq!(p4.unequip_ids, vec![102]);

        // Also test canonical SLOT_FINGER_L with last = SLOT_FINGER_L -> replaces R.
        let p4_alt = plan_equip_with_last_slot(&eq, 101, SLOT_FINGER_L, Some(SLOT_FINGER_L)).unwrap();
        assert_eq!(p4_alt.target_slot, SLOT_FINGER_R);
        assert_eq!(p4_alt.unequip_ids, vec![103]);

        // Earrings behave identically for canonical SLOT_EAR_R and SLOT_EAR_L.
        let ears = vec![
            EquippedSlotItem { item_id: 201, self_id: 112, slot: SLOT_EAR_R, is_wearable: true },
            EquippedSlotItem { item_id: 202, self_id: 113, slot: SLOT_EAR_L, is_wearable: true },
        ];
        let e_last_r = plan_equip_with_last_slot(&ears, 203, SLOT_EAR_R, Some(SLOT_EAR_R)).unwrap();
        assert_eq!(e_last_r.target_slot, SLOT_EAR_L);
        assert_eq!(e_last_r.unequip_ids, vec![202]);
        let e_last_l = plan_equip_with_last_slot(&ears, 203, SLOT_EAR_R, Some(SLOT_EAR_L)).unwrap();
        assert_eq!(e_last_l.target_slot, SLOT_EAR_R);
        assert_eq!(e_last_l.unequip_ids, vec![201]);
        let e_none = plan_equip_with_last_slot(&ears, 203, SLOT_EAR_R, None).unwrap();
        assert_eq!(e_none.target_slot, SLOT_EAR_R);
        assert_eq!(e_none.unequip_ids, vec![201]);
        let e_canon_l = plan_equip_with_last_slot(&ears, 203, SLOT_EAR_L, Some(SLOT_EAR_L)).unwrap();
        assert_eq!(e_canon_l.target_slot, SLOT_EAR_R);
        assert_eq!(e_canon_l.unequip_ids, vec![201]);

        // Out-of-range canonical slot stays rejected.
        assert!(plan_equip_with_last_slot(&ears, 203, 32, Some(SLOT_EAR_R)).is_none());
        assert!(plan_equip_with_last_slot(&ears, 203, -1, Some(SLOT_EAR_R)).is_none());
        // Single-slot armor ignores last_paired_slot.
        let chest = plan_equip_with_last_slot(&ears, 300, SLOT_CHEST, Some(SLOT_EAR_R)).unwrap();
        assert_eq!(chest.target_slot, SLOT_CHEST);
        assert!(chest.unequip_ids.is_empty());

        // Kill slot-occupancy & conflict-branch mutants:
        // 1) canonical free while `other` occupied -> must stay on canonical (not flip).
        let only_l_ear = vec![EquippedSlotItem { item_id: 202, self_id: 113, slot: SLOT_EAR_L, is_wearable: true }];
        assert_eq!(plan_equip_with_last_slot(&only_l_ear, 203, SLOT_EAR_R, Some(SLOT_EAR_R)).unwrap().target_slot, SLOT_EAR_R);
        let only_l_ring = vec![EquippedSlotItem { item_id: 102, self_id: 875, slot: SLOT_FINGER_L, is_wearable: true }];
        assert_eq!(plan_equip_with_last_slot(&only_l_ring, 103, SLOT_FINGER_R, Some(SLOT_FINGER_R)).unwrap().target_slot, SLOT_FINGER_R);
        // 2) non-wearable in canonical slot must not count as occupying it; re-equipping self in slot must not unequip self.
        let non_wearable = vec![EquippedSlotItem { item_id: 900, self_id: 57, slot: SLOT_FINGER_R, is_wearable: false }];
        let p_nw = plan_equip_with_last_slot(&non_wearable, 901, SLOT_FINGER_R, Some(SLOT_FINGER_R)).unwrap();
        assert_eq!(p_nw.target_slot, SLOT_FINGER_R);
        assert!(p_nw.unequip_ids.is_empty());
        let self_in_slot = vec![EquippedSlotItem { item_id: 901, self_id: 116, slot: SLOT_FINGER_R, is_wearable: true }];
        let p_self = plan_equip_with_last_slot(&self_in_slot, 901, SLOT_FINGER_R, Some(SLOT_FINGER_R)).unwrap();
        assert_eq!(p_self.target_slot, SLOT_FINGER_R);
        assert!(p_self.unequip_ids.is_empty());
        // 3) Equipping 1H weapon/shield unequips dual weapon; equipping chest/pants unequips full-body armor (ignoring non-weapon/non-full items).
        let dual_and_full = vec![
            EquippedSlotItem { item_id: 401, self_id: 2368, slot: SLOT_DUAL, is_wearable: true },
            EquippedSlotItem { item_id: 402, self_id: 396, slot: SLOT_FULL_ARMOR, is_wearable: true },
            EquippedSlotItem { item_id: 403, self_id: 116, slot: SLOT_FINGER_R, is_wearable: true },
        ];
        assert_eq!(plan_equip_with_last_slot(&dual_and_full, 500, SLOT_WEAPON, None).unwrap().unequip_ids, vec![401]);
        assert_eq!(plan_equip_with_last_slot(&dual_and_full, 501, SLOT_SHIELD, None).unwrap().unequip_ids, vec![401]);
        assert_eq!(plan_equip_with_last_slot(&dual_and_full, 502, SLOT_CHEST, None).unwrap().unequip_ids, vec![402]);
        assert_eq!(plan_equip_with_last_slot(&dual_and_full, 503, SLOT_PANTS, None).unwrap().unequip_ids, vec![402]);
    }

    #[test]
    fn noblesse_tiara_is_drop_restricted() {
        assert!(is_drop_restricted(NOBLESSE_TIARA_ID));
        assert!(!is_drop_restricted(6842));
    }

    #[test]
    fn alldress_conflicts_symmetrically_with_slots_6_through_15() {
        let eq = [
            EquippedSlotItem { item_id: 100, self_id: 21, slot: SLOT_UNDERWEAR, is_wearable: true },
            EquippedSlotItem { item_id: 101, self_id: 112, slot: SLOT_EAR_R, is_wearable: true },
            EquippedSlotItem { item_id: 102, self_id: 113, slot: SLOT_EAR_L, is_wearable: true },
            EquippedSlotItem { item_id: 103, self_id: 906, slot: SLOT_NECK, is_wearable: true },
            EquippedSlotItem { item_id: 104, self_id: 116, slot: SLOT_FINGER_R, is_wearable: true },
            EquippedSlotItem { item_id: 105, self_id: 875, slot: SLOT_FINGER_L, is_wearable: true },
            EquippedSlotItem { item_id: 6, self_id: 44, slot: SLOT_HEAD, is_wearable: true },
            EquippedSlotItem { item_id: 7, self_id: 2369, slot: SLOT_WEAPON, is_wearable: true },
            EquippedSlotItem { item_id: 8, self_id: 20, slot: SLOT_SHIELD, is_wearable: true },
            EquippedSlotItem { item_id: 9, self_id: 63, slot: SLOT_HANDS, is_wearable: true },
            EquippedSlotItem { item_id: 10, self_id: 1146, slot: SLOT_CHEST, is_wearable: true },
            EquippedSlotItem { item_id: 11, self_id: 1147, slot: SLOT_PANTS, is_wearable: true },
            EquippedSlotItem { item_id: 12, self_id: 64, slot: SLOT_FEET, is_wearable: true },
            EquippedSlotItem { item_id: 13, self_id: 50, slot: SLOT_CLOAK, is_wearable: true },
            EquippedSlotItem { item_id: 14, self_id: 2368, slot: SLOT_DUAL, is_wearable: true },
            EquippedSlotItem { item_id: 15, self_id: 396, slot: SLOT_FULL_ARMOR, is_wearable: true },
            EquippedSlotItem { item_id: 16, self_id: 5808, slot: SLOT_HAIR, is_wearable: true },
        ];
        // Positive control: equipping Formal Wear (slot 17) unequips all slots 6..=15 and keeps 0..=5 and 16.
        let dress_plan = plan_equip(&eq, 99, SLOT_ALLDRESS).unwrap();
        assert_eq!(dress_plan.target_slot, SLOT_ALLDRESS);
        assert_eq!(dress_plan.unequip_ids, vec![6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);

        // Symmetric check: equipping any slot in 6..=15 unequips Formal Wear (99).
        let wearing_dress = [
            EquippedSlotItem { item_id: 99, self_id: 6408, slot: SLOT_ALLDRESS, is_wearable: true },
            EquippedSlotItem { item_id: 100, self_id: 21, slot: SLOT_UNDERWEAR, is_wearable: true },
        ];
        for slot in SLOT_HEAD..=SLOT_FULL_ARMOR {
            let p = plan_equip(&wearing_dress, 200 + i64::from(slot), slot).unwrap();
            assert_eq!(p.unequip_ids, vec![99], "slot {slot} must unequip SLOT_ALLDRESS");
        }
        // Negative controls: underwear, jewelry (0..=5), and hair accessory (16) stay equipped.
        for slot in [SLOT_UNDERWEAR, SLOT_EAR_R, SLOT_EAR_L, SLOT_NECK, SLOT_FINGER_R, SLOT_FINGER_L, SLOT_HAIR] {
            let p = plan_equip(&wearing_dress, 300 + i64::from(slot), slot).unwrap();
            assert!(!p.unequip_ids.contains(&99), "slot {slot} must not unequip SLOT_ALLDRESS");
        }
    }
}
