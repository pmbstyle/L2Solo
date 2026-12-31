import C4Spec.Inventory
import C4Spec.Proofs.Warehouse

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Inventory

open C4Spec.Inventory C4Spec.Warehouse C4Spec.Proofs.Warehouse

/-! Clean-room proofs for the D2 inventory slot, pickup and weight-penalty
    rules. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem rowSlots_stackable (amount : Nat) : rowSlots true amount = 1 := rfl

theorem rowSlots_nonstackable (amount : Nat) : rowSlots false amount = amount := rfl

theorem pickupAddedSlots_held_stack (amount : Nat) :
    pickupAddedSlots true true amount = 0 := rfl

theorem pickupAddedSlots_new_stack (amount : Nat) :
    pickupAddedSlots false true amount = 1 := rfl

theorem pickupAddedSlots_nonstackable (heldStack : Bool) (amount : Nat) :
    pickupAddedSlots heldStack false amount = amount := rfl

theorem pickupSlots_held_stack (slots amount : Nat) :
    pickupSlots slots true true amount = slots := by
  simp [pickupSlots, pickupAddedSlots]

theorem pickupSlots_nonstackable (slots amount : Nat) :
    pickupSlots slots true false amount = slots + amount := by
  simp [pickupSlots, pickupAddedSlots]

theorem pickupRefusal_full_bag_new_stack (limit : Nat) (load maxLoad mass : Rat) :
    pickupRefusal limit load limit maxLoad false true mass 1 = some PickupRefusal.slots := by
  unfold pickupRefusal pickupSlots pickupAddedSlots
  have h : limit + (if true then 1 else 0) > limit := by simp
  simp [h]

theorem pickupRefusal_held_stack_weightless (slots : Nat) (load maxLoad : Rat) :
    pickupRefusal slots load slots maxLoad true true 0 1 = none := by
  unfold pickupRefusal pickupSlots pickupAddedSlots pickupLoad
  have hnot : ¬ (slots + 0 > slots) := by omega
  have hzero : ¬ (0 < (0 : Rat)) := by decide
  simp [hnot, hzero]

theorem pickupRefusal_weight (slots limit : Nat) (load maxLoad mass : Rat) (amount : Nat)
    (hslots : slots ≤ limit) (hmass : 0 < mass)
    (hweight : load + mass * (amount : Rat) > maxLoad) :
    pickupRefusal slots load limit maxLoad true true mass amount = some PickupRefusal.weight := by
  have hnot : ¬ (slots > limit) := by omega
  simp [pickupRefusal, pickupSlots, pickupAddedSlots, pickupLoad, hnot, hmass, hweight]

theorem pickupRefusal_weightless_allowed (slots limit : Nat) (load maxLoad : Rat)
    (hslots : slots ≤ limit) (hload : maxLoad < load) :
    pickupRefusal slots load limit maxLoad true true 0 1 = none := by
  unfold pickupRefusal pickupSlots pickupAddedSlots pickupLoad
  have hnot : ¬ (slots + 0 > limit) := by omega
  have hzero : ¬ (0 < (0 : Rat)) := by decide
  simp [hnot, hzero, hslots]

theorem pickupRefusal_slots_before_weight (limit : Nat) (load maxLoad mass : Rat)
    (hmass : 0 < mass) (hweight : load + mass * (2 : Rat) > maxLoad) :
    pickupRefusal limit load limit maxLoad false true mass 2 = some PickupRefusal.slots := by
  unfold pickupRefusal pickupSlots pickupAddedSlots pickupLoad
  have h : limit + (if true then 1 else 0) > limit := by simp
  simp [h]

theorem weightPenaltyGrade_zero_max (load : Nat) :
    weightPenaltyGrade load 0 = 0 := by
  unfold weightPenaltyGrade
  simp

theorem weightPenaltyGrade_zero_load (maxLoad : Nat) :
    weightPenaltyGrade 0 maxLoad = 0 := by
  unfold weightPenaltyGrade
  by_cases h : maxLoad = 0
  · simp [h]
  · simp [h]

theorem weightPenaltyGrade_at_least_four {load maxLoad : Nat}
    (hload : 0 < load) (hmax : maxLoad ≤ load) (hmaxpos : 0 < maxLoad) :
    weightPenaltyGrade load maxLoad = 4 := by
  unfold weightPenaltyGrade
  have h0 : maxLoad ≠ 0 := by omega
  have hl0 : load ≠ 0 := by omega
  simp [h0, hl0, hmax]

theorem weightPenaltyGrade_known_values :
    weightPenaltyGrade 0 100 = 0 ∧
      weightPenaltyGrade 49 100 = 0 ∧
      weightPenaltyGrade 50 100 = 1 ∧
      weightPenaltyGrade 665 1000 = 1 ∧
      weightPenaltyGrade 666 1000 = 2 ∧
      weightPenaltyGrade 45953 69000 = 1 ∧
      weightPenaltyGrade 45954 69000 = 2 ∧
      weightPenaltyGrade 67 100 = 2 ∧
      weightPenaltyGrade 79 100 = 2 ∧
      weightPenaltyGrade 80 100 = 3 ∧
      weightPenaltyGrade 99 100 = 3 ∧
      weightPenaltyGrade 100 100 = 4 ∧
      weightPenaltyGrade 1000 100 = 4 ∧
      weightPenaltyGrade 100 0 = 0 := by decide

theorem weightPenaltyGrade_le_four (load maxLoad : Nat) :
    weightPenaltyGrade load maxLoad ≤ 4 := by
  unfold weightPenaltyGrade
  split
  · omega
  · split
    · omega
    · split
      · omega
      · split
        · omega
        · split <;> omega

theorem weightPenaltyRegenPct_known_values :
    weightPenaltyRegenPct 0 = 100 ∧
      weightPenaltyRegenPct 1 = 50 ∧
      weightPenaltyRegenPct 2 = 50 ∧
      weightPenaltyRegenPct 3 = 50 ∧
      weightPenaltyRegenPct 4 = 10 := by decide

theorem weightPenaltyRegenPct_le_hundred (grade : Nat) :
    weightPenaltyRegenPct grade ≤ 100 := by
  unfold weightPenaltyRegenPct
  split <;> omega

theorem weightPenaltyWireRunSpdPct_known_values :
    weightPenaltyWireRunSpdPct 0 = 100 ∧
      weightPenaltyWireRunSpdPct 1 = 100 ∧
      weightPenaltyWireRunSpdPct 2 = 50 ∧
      weightPenaltyWireRunSpdPct 3 = 50 ∧
      weightPenaltyWireRunSpdPct 4 = 50 := by decide

theorem weightPenaltyBlocks_known_values :
    weightPenaltyBlocksCombat 2 = false ∧
      weightPenaltyBlocksCombat 3 = true ∧
      weightPenaltyBlocksCombat 4 = true ∧
      weightPenaltyBlocksMove 3 = false ∧
      weightPenaltyBlocksMove 4 = true := by decide

-- ## Inventory capacity (`inventory.capacity`)

theorem inventoryCapacityAt_eq_warehouse (isDwarf : Bool) (level : Nat) :
    inventoryCapacityAt isDwarf level = inventoryCapacity isDwarf level := by
  unfold inventoryCapacityAt inventoryCapacity expandStorageMaxLevel
  rfl

theorem inventoryCapacityFor_eq_warehouse (race : Nat) (level : Int) :
    inventoryCapacityFor race level =
      inventoryCapacity (decide (race = 4)) (clampExpandLevel level) := by
  unfold inventoryCapacityFor
  rw [inventoryCapacityAt_eq_warehouse]

theorem inventoryCapacityFor_known_values :
    inventoryCapacityFor 0 0 = 80 ∧ inventoryCapacityFor 1 0 = 80 ∧
    inventoryCapacityFor 2 0 = 80 ∧ inventoryCapacityFor 3 0 = 80 ∧
    inventoryCapacityFor 4 0 = 100 ∧ inventoryCapacityFor 5 0 = 80 ∧
    inventoryCapacityFor 7 0 = 80 ∧ inventoryCapacityFor 0 (-1) = 80 ∧
    inventoryCapacityFor 0 1 = 86 ∧ inventoryCapacityFor 0 2 = 92 ∧
    inventoryCapacityFor 0 4 = 104 ∧ inventoryCapacityFor 0 8 = 128 ∧
    inventoryCapacityFor 0 9 = 128 ∧ inventoryCapacityFor 4 1 = 106 ∧
    inventoryCapacityFor 4 4 = 124 ∧ inventoryCapacityFor 4 8 = 148 ∧
    inventoryCapacityFor 4 9 = 148 ∧ inventoryMaxCapacity = 148 := by
  decide

theorem inventoryCapacityFor_nonDwarf_bounds (race : Nat) (level : Int)
    (h : race ≠ 4) :
    80 ≤ inventoryCapacityFor race level ∧ inventoryCapacityFor race level ≤ 128 := by
  rw [inventoryCapacityFor_eq_warehouse]
  have hd : decide (race = 4) = false := by
    simp [h]
  rw [hd]
  unfold inventoryCapacity expandStorageMaxLevel
  have hle := clampExpandLevel_le_eight level
  have hmul : clampExpandLevel level * 6 ≤ 48 := by
    have := Nat.mul_le_mul_right 6 hle
    omega
  simp <;> omega

theorem inventoryCapacityFor_dwarf_bounds (race : Nat) (level : Int)
    (h : race = 4) :
    100 ≤ inventoryCapacityFor race level ∧ inventoryCapacityFor race level ≤ 148 := by
  rw [inventoryCapacityFor_eq_warehouse]
  have hd : decide (race = 4) = true := by simp [h]
  rw [hd]
  unfold inventoryCapacity expandStorageMaxLevel
  have hle := clampExpandLevel_le_eight level
  have hmul : clampExpandLevel level * 6 ≤ 48 := by
    have := Nat.mul_le_mul_right 6 hle
    omega
  simp <;> omega

theorem inventoryCapacityFor_le_max (race : Nat) (level : Int) :
    inventoryCapacityFor race level ≤ inventoryMaxCapacity := by
  rw [inventoryCapacityFor_eq_warehouse]
  by_cases h : race = 4
  · have hd : decide (race = 4) = true := by simp [h]
    rw [hd]
    have := inventoryCapacity_bounds true (clampExpandLevel level)
    unfold inventoryMaxCapacity; omega
  · have hd : decide (race = 4) = false := by simp [h]
    rw [hd]
    have := inventoryCapacity_bounds false (clampExpandLevel level)
    unfold inventoryMaxCapacity; omega

theorem inventoryCapacityFor_mono_level (race : Nat) {a b : Int} (h : a ≤ b) :
    inventoryCapacityFor race a ≤ inventoryCapacityFor race b := by
  rw [inventoryCapacityFor_eq_warehouse, inventoryCapacityFor_eq_warehouse]
  unfold inventoryCapacity expandStorageMaxLevel
  have hc := clampExpandLevel_mono h
  have hmin : min (clampExpandLevel a) 8 ≤ min (clampExpandLevel b) 8 := by
    by_cases ha : clampExpandLevel a ≤ 8
    · by_cases hb : clampExpandLevel b ≤ 8
      · rw [Nat.min_eq_left ha, Nat.min_eq_left hb]; exact hc
      · rw [Nat.min_eq_left ha, Nat.min_eq_right (by omega : 8 ≤ clampExpandLevel b)]
        omega
    · have ha' : 8 < clampExpandLevel a := by omega
      have hb : 8 ≤ clampExpandLevel b := by omega
      rw [Nat.min_eq_right (by omega : 8 ≤ clampExpandLevel a), Nat.min_eq_right hb]
      omega
  have hmul : min (clampExpandLevel a) 8 * 6 ≤ min (clampExpandLevel b) 8 * 6 :=
    Nat.mul_le_mul_right 6 hmin
  cases decide (race = 4) <;> simp <;> omega

theorem inventoryCapacityFor_step (race : Nat) (level : Int)
    (h0 : 0 ≤ level) (h8 : level < 8) :
    inventoryCapacityFor race (level + 1) = inventoryCapacityFor race level + 6 := by
  rw [inventoryCapacityFor_eq_warehouse, inventoryCapacityFor_eq_warehouse]
  unfold inventoryCapacity expandStorageMaxLevel
  have hclamp : clampExpandLevel level = level.toNat := by
    unfold clampExpandLevel
    have h0' : ¬ level < 0 := by omega
    have h8' : ¬ 8 < level := by omega
    simp [h0', h8']
  have hclamp1 : clampExpandLevel (level + 1) = level.toNat + 1 := by
    unfold clampExpandLevel
    have hlt : ¬ (level + 1 < 0) := by omega
    have hle : ¬ 8 < level + 1 := by omega
    simp [hlt, hle]
    omega
  have hlt : level.toNat < 8 := by omega
  rw [hclamp, hclamp1]
  have hmin : min (level.toNat + 1) 8 = level.toNat + 1 := Nat.min_eq_left (by omega)
  rw [hmin, Nat.min_eq_left (by omega : level.toNat ≤ 8)]
  have : (level.toNat + 1) * 6 = level.toNat * 6 + 6 := by omega
  rw [this]
  cases decide (race = 4) <;> simp <;> omega

theorem inventoryCapacityFor_at_cap (race : Nat) {level : Int} (h : 8 ≤ level) :
    inventoryCapacityFor race level = inventoryCapacity (decide (race = 4)) 8 := by
  rw [inventoryCapacityFor_eq_warehouse]
  have hclamp : clampExpandLevel level = 8 := by
    unfold clampExpandLevel
    have h0 : ¬ level < 0 := by omega
    by_cases h8 : 8 < level
    · simp [h0, h8]
    · have hle : level = 8 := by omega
      rw [hle]; decide
  rw [hclamp]

theorem inventoryMaxCapacity_eq_capacity :
    inventoryMaxCapacity = inventoryCapacityAt true 8 := by decide

-- Aggregate bagSlots wrappers (claimable in the Inventory proof module)
theorem bagSlots_nil : bagSlots [] = 0 := rfl

theorem bagSlots_cons (row : Bool × Nat) (rows : List (Bool × Nat)) :
    bagSlots (row :: rows) = rowSlots row.1 row.2 + bagSlots rows := rfl

theorem bagSlots_append (rows₁ rows₂ : List (Bool × Nat)) :
    bagSlots (rows₁ ++ rows₂) = bagSlots rows₁ + bagSlots rows₂ := by
  unfold bagSlots
  simp [List.map_append, List.sum_append]

end C4Spec.Proofs.Inventory
