import C4Spec.Items

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Items

open C4Spec.Items

/-! Clean-room proofs for the shared D2 item predicates and stackable
    semantics. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem isDropRestricted_beginner_shots :
    isDropRestricted 5789 = true ∧ isDropRestricted 5790 = true := by decide

theorem isDropRestricted_seal_and_regalia :
    isDropRestricted 3870 = true ∧
      isDropRestricted 6834 = true ∧
      isDropRestricted 6841 = true := by decide

theorem isDropRestricted_known_allowed :
    isDropRestricted 57 = false ∧
      isDropRestricted 1000 = false ∧
      isDropRestricted 6842 = false ∧
      isDropRestricted 6833 = false ∧
      isDropRestricted 5788 = false ∧
      isDropRestricted 5791 = false := by decide

theorem isDropRestricted_iff (id : Nat) :
    isDropRestricted id = true ↔
      (id = 5789 ∨ id = 5790 ∨ id = 3870 ∨ (6834 ≤ id ∧ id ≤ 6841)) := by
  unfold isDropRestricted isBeginnerShot isCastleRegalia beginnerSoulshotId beginnerSpiritshotId clanAmbitionSealId
  by_cases h1 : id = 5789 <;> by_cases h2 : id = 5790 <;>
    by_cases h3 : id = 3870 <;> by_cases h4 : 6834 ≤ id ∧ id ≤ 6841 <;>
    simp [h1, h2, h3, h4]

theorem adena_not_drop_restricted : isDropRestricted adenaId = false := by decide

theorem isFishingRod_known_values :
    isFishingRod 6529 = true ∧
      isFishingRod 6534 = true ∧
      isFishingRod 7560 = true ∧
      isFishingRod 6528 = false ∧
      isFishingRod 6535 = false ∧
      isFishingRod 7561 = false := by decide

theorem isHeroWeapon_known_values :
    isHeroWeapon 7816 = true ∧
      isHeroWeapon 7831 = true ∧
      isHeroWeapon 7815 = false ∧
      isHeroWeapon 7832 = false := by decide

theorem petLocked_iff (inUse dead expired : Bool) :
    petLocked inUse dead expired = true ↔ inUse = true ∨ dead = true ∨ expired = true := by
  unfold petLocked
  cases inUse <;> cases dead <;> cases expired <;> decide

theorem petLocked_false_iff (inUse dead expired : Bool) :
    petLocked inUse dead expired = false ↔
      inUse = false ∧ dead = false ∧ expired = false := by
  unfold petLocked
  cases inUse <;> cases dead <;> cases expired <;> decide

theorem hotStackable_missing_false :
    hotStackable none = false ∧ hotStackable (some true) = true ∧
      hotStackable (some false) = false := by decide

theorem coldStackable_missing_false :
    coldStackable none = false ∧ coldStackable (some true) = true ∧
      coldStackable (some false) = false := by decide

theorem hotStackable_coldStackable_missing :
    hotStackable none = false ∧ coldStackable none = false := by decide

theorem rowAmountValid_known_values :
    rowAmountValid true 1 = true ∧
      rowAmountValid true 0 = false ∧
      rowAmountValid true 5 = true ∧
      rowAmountValid false 1 = true ∧
      rowAmountValid false 2 = false ∧
      rowAmountValid false 0 = false := by decide

theorem droppedEnchant_known_values :
    droppedEnchant true 7 = 0 ∧
      droppedEnchant false 7 = 7 ∧
      droppedEnchant true 0 = 0 := by decide

-- Pet-lock boundary guard and stackable-default semantics
theorem boundaryGuard_iff (boundary : PetLockBoundary) (otherwiseEligible inUse dead expired : Bool) :
    boundaryGuard boundary otherwiseEligible inUse dead expired = true ↔
      otherwiseEligible = true ∧ inUse = false ∧ dead = false ∧ expired = false := by
  unfold boundaryGuard petLocked
  cases otherwiseEligible <;> cases inUse <;> cases dead <;> cases expired <;> simp

theorem boundaryGuard_guards_pet_locked (boundary : PetLockBoundary)
    (otherwiseEligible : Bool) (inUse dead expired : Bool)
    (h : petLocked inUse dead expired = true) :
    boundaryGuard boundary otherwiseEligible inUse dead expired = false := by
  unfold boundaryGuard; simp [h]

theorem hotStackable_eq (explicit : Option Bool) :
    hotStackable explicit = effectiveStackable explicit false := rfl

theorem coldStackable_eq (explicit : Option Bool) :
    coldStackable explicit = effectiveStackable explicit false := rfl

theorem nonStrictStackable_eq (explicit : Option Bool) :
    nonStrictStackable explicit = effectiveStackable explicit true := rfl

theorem effectiveStackable_known_values :
    effectiveStackable (some true) false = true ∧
    effectiveStackable (some false) true = false ∧
    effectiveStackable none false = false ∧
    effectiveStackable none true = true := by decide

theorem nonStrictStackable_missing_true : nonStrictStackable none = true := rfl

end C4Spec.Proofs.Items
