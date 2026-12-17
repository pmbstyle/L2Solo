import C4Spec.Craft

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Craft

open C4Spec.Craft

/-! Clean-room proofs for the D2 crafting level, learning, limit and station
    rules. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem autoCommonCraftLevel_known_values :
    autoCommonCraftLevel 0 = 0 ∧
      autoCommonCraftLevel 4 = 0 ∧
      autoCommonCraftLevel 5 = 1 ∧
      autoCommonCraftLevel 19 = 1 ∧
      autoCommonCraftLevel 20 = 2 ∧
      autoCommonCraftLevel 27 = 2 ∧
      autoCommonCraftLevel 28 = 3 ∧
      autoCommonCraftLevel 35 = 3 ∧
      autoCommonCraftLevel 36 = 4 ∧
      autoCommonCraftLevel 42 = 4 ∧
      autoCommonCraftLevel 43 = 5 ∧
      autoCommonCraftLevel 48 = 5 ∧
      autoCommonCraftLevel 49 = 6 ∧
      autoCommonCraftLevel 54 = 6 ∧
      autoCommonCraftLevel 55 = 7 ∧
      autoCommonCraftLevel 61 = 7 ∧
      autoCommonCraftLevel 62 = 8 ∧
      autoCommonCraftLevel 69 = 8 ∧
      autoCommonCraftLevel 70 = 9 ∧
      autoCommonCraftLevel 78 = 9 := by decide

theorem autoCommonCraftLevel_le_nine (characterLevel : Nat) :
    autoCommonCraftLevel characterLevel ≤ 9 := by
  unfold autoCommonCraftLevel requiredCommonCraftLevels
  have h := List.length_filter_le (fun required : Nat => decide (required ≤ characterLevel))
    [5, 20, 28, 36, 43, 49, 55, 62, 70]
  simp only [List.length_cons, List.length_nil] at h
  omega

theorem automaticCommonSkills_known_values :
    automaticCommonSkills 4 = [(1322, 1)] ∧
      automaticCommonSkills 5 = [(1322, 1), (1320, 1)] ∧
      automaticCommonSkills 28 = [(1322, 1), (1320, 3)] ∧
      automaticCommonSkills 70 = [(1322, 1), (1320, 9)] := by decide

theorem dwarvenCraftLevel_known_values :
    dwarvenCraftLevel (some 5) false = 5 ∧
      dwarvenCraftLevel (some 5) true = 5 ∧
      dwarvenCraftLevel none true = 1 ∧
      dwarvenCraftLevel none false = 0 := by decide

theorem commonCraftLevel_known_values :
    commonCraftLevel (some 4) 78 = 4 ∧
      commonCraftLevel none 4 = 0 ∧
      commonCraftLevel none 28 = 3 ∧
      commonCraftLevel none 70 = 9 := by decide

theorem canLearnRecipe_known_values :
    canLearnRecipe false 5 5 = true ∧
      canLearnRecipe false 8 5 = true ∧
      canLearnRecipe false 4 5 = false ∧
      canLearnRecipe true 9 1 = false := by decide

theorem useRecipeItem_known_values :
    useRecipeItem false 5 5 = (true, true) ∧
      useRecipeItem false 4 5 = (false, false) ∧
      useRecipeItem true 9 1 = (false, false) := by decide

theorem craftSuccess_known_values :
    craftSuccess 100 99 = true ∧
      craftSuccess 100 0 = true ∧
      craftSuccess 60 59 = true ∧
      craftSuccess 60 60 = false ∧
      craftSuccess 25 24 = true ∧
      craftSuccess 25 25 = false ∧
      craftSuccess 0 0 = false := by decide

theorem craftOutcome_failure_consumes (successRate rollPercent consumed mp : Nat)
    (hfail : craftSuccess successRate rollPercent = false) :
    (craftOutcome successRate rollPercent consumed mp).produced = false ∧
      (craftOutcome successRate rollPercent consumed mp).consumedMaterials = consumed ∧
      (craftOutcome successRate rollPercent consumed mp).consumedMp = mp := by
  simp [craftOutcome, hfail]

theorem craftOutcome_success_produces (successRate rollPercent consumed mp : Nat)
    (hsuccess : craftSuccess successRate rollPercent = true) :
    (craftOutcome successRate rollPercent consumed mp).produced = true ∧
      (craftOutcome successRate rollPercent consumed mp).consumedMaterials = consumed ∧
      (craftOutcome successRate rollPercent consumed mp).consumedMp = mp := by
  simp [craftOutcome, hsuccess]

theorem productStackAllowed_known_values :
    productStackAllowed 0 1 = true ∧
      productStackAllowed 2147483646 1 = true ∧
      productStackAllowed 2147483647 1 = false ∧
      productStackAllowed 0 0 = false ∧
      productStackAllowed 100 0 = true := by decide

theorem neededProductSlots_known_values :
    neededProductSlots true true 5 = 0 ∧
      neededProductSlots true false 5 = 1 ∧
      neededProductSlots false false 5 = 5 ∧
      neededProductSlots false true 5 = 0 := by decide

theorem craftCapacityFits_known_values :
    craftCapacityFits 80 0 1 80 = false ∧
      craftCapacityFits 80 1 1 80 = true ∧
      craftCapacityFits 100 0 0 80 = true ∧
      craftCapacityFits 80 1 2 80 = false ∧
      craftCapacityFits 79 1 2 80 = true := by decide

theorem craftLoadFits_consumed_offsets (load consumedLoad productMass : Rat)
    (productCount : Nat) (maxLoad : Rat)
    (h : craftWeightDelta consumedLoad productMass productCount ≤ 0) :
    craftLoadFits load consumedLoad productMass productCount maxLoad = true := by
  unfold craftLoadFits
  have hpos : ¬ (0 < craftWeightDelta consumedLoad productMass productCount) :=
    Rat.not_lt.mpr h
  rw [if_neg hpos]

theorem craftLoadFits_under_max (load consumedLoad productMass : Rat)
    (productCount : Nat) (maxLoad : Rat)
    (hpos : 0 < craftWeightDelta consumedLoad productMass productCount)
    (hle : load + craftWeightDelta consumedLoad productMass productCount ≤ maxLoad) :
    craftLoadFits load consumedLoad productMass productCount maxLoad = true := by
  unfold craftLoadFits
  rw [if_pos hpos]
  exact decide_eq_true hle

theorem craftLoadFits_over_max (load consumedLoad productMass : Rat)
    (productCount : Nat) (maxLoad : Rat)
    (hpos : 0 < craftWeightDelta consumedLoad productMass productCount)
    (hgt : maxLoad < load + craftWeightDelta consumedLoad productMass productCount) :
    craftLoadFits load consumedLoad productMass productCount maxLoad = false := by
  unfold craftLoadFits
  rw [if_pos hpos]
  exact decide_eq_false (Rat.not_le.mpr hgt)

theorem stationBatchAllowed_known_values :
    stationBatchAllowed 0 = false ∧
      stationBatchAllowed 1 = true ∧
      stationBatchAllowed 64 = true ∧
      stationBatchAllowed 65 = false := by decide

theorem stationBatchPrice_known_values :
    stationBatchPrice 100 3 = 300 ∧
      stationBatchPrice 0 64 = 0 ∧
      stationBatchPrice 1 1 = 1 := by decide

theorem stripRecipeScroll_known_values :
    stripRecipeScroll 5008 [(5008, 1), (1000, 2)] = [(1000, 2)] ∧
      stripRecipeScroll 5008 [(1000, 2)] = [(1000, 2)] ∧
      stripRecipeScroll 5008 [(5008, 1)] = [] := by decide

end C4Spec.Proofs.Craft
