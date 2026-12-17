import C4Spec.Inventory

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Inventory

open C4Spec.Inventory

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
      weightPenaltyGrade 66 100 = 1 ∧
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
      weightPenaltyRegenPct 3 = 10 ∧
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

end C4Spec.Proofs.Inventory
