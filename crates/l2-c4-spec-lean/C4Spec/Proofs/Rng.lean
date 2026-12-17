import C4Spec.Rng
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Rng

open C4Spec.Rng
open C4Spec.Rewards
open C4Spec.Proofs.Rewards

theorem gridSize_eq : gridSize = 9007199254740992 := rfl

theorem gridSize_pos : (0 : Nat) < gridSize := by decide

theorem sampleUnit_nonneg (s : Nat) : 0 ≤ sampleUnit s := by
  unfold sampleUnit
  rw [Rat.div_def]
  apply Rat.mul_nonneg Rat.natCast_nonneg
  exact Rat.le_of_lt (Rat.inv_pos.mpr (Rat.natCast_pos.mpr gridSize_pos))

theorem sampleUnit_zero : sampleUnit 0 = 0 := by
  unfold sampleUnit
  rw [Rat.div_def]
  grind

theorem sampleUnit_lt_one {s : Nat} (h : s < gridSize) : sampleUnit s < 1 := by
  unfold sampleUnit
  have hgpos : (0 : Rat) < (gridSize : Rat) := Rat.natCast_pos.mpr gridSize_pos
  rw [Rat.div_lt_iff hgpos]
  have hs : (s : Rat) < (gridSize : Rat) := Rat.natCast_lt_natCast.mpr h
  grind

theorem rollStrict_tie (c : Rat) : rollStrict c c = false := by
  unfold rollStrict
  rw [decide_eq_false_iff_not]
  grind

theorem rollInclusive_tie (c : Rat) : rollInclusive c c = true := by
  unfold rollInclusive
  rw [decide_eq_true_iff]
  grind

theorem rollStrict_zero_chance {u : Rat} (hu : 0 ≤ u) : rollStrict u 0 = false := by
  unfold rollStrict
  rw [decide_eq_false_iff_not]
  grind

theorem rollStrict_one_chance {u : Rat} (hu : u < 1) : rollStrict u 1 = true := by
  unfold rollStrict
  rw [decide_eq_true_iff]
  grind

theorem rollInclusive_zero_chance {u : Rat} (hu : 0 < u) : rollInclusive u 0 = false := by
  unfold rollInclusive
  rw [decide_eq_false_iff_not]
  grind

theorem rollStrict_mono_chance {u c₁ c₂ : Rat} (h : c₁ ≤ c₂)
    (hroll : rollStrict u c₁ = true) : rollStrict u c₂ = true := by
  unfold rollStrict at *
  rw [decide_eq_true_iff] at hroll ⊢
  grind

theorem rollInclusive_mono_chance {u c₁ c₂ : Rat} (h : c₁ ≤ c₂)
    (hroll : rollInclusive u c₁ = true) : rollInclusive u c₂ = true := by
  unfold rollInclusive at *
  rw [decide_eq_true_iff] at hroll ⊢
  grind

theorem rollGroup_zero (u : Rat) : rollGroup u 0 = false := by
  unfold rollGroup
  rw [decide_eq_false_iff_not]
  grind

theorem rollGroup_100 {u : Rat} (hu : u ≤ 1) : rollGroup u 100 = true := by
  unfold rollGroup
  rw [decide_eq_true_iff]
  grind

theorem rollGroup_boundary_hit : rollGroup (1 / 2) 50 = true := by
  unfold rollGroup
  rw [decide_eq_true_iff]
  grind

theorem rollGroup_boundary_miss : rollGroup (51 / 100) 50 = false := by
  unfold rollGroup
  rw [decide_eq_false_iff_not]
  grind

theorem rollCritical_tie : rollCritical (1 / 2) 500 = false := by
  unfold rollCritical
  rw [decide_eq_false_iff_not]
  grind

theorem rollCritical_below : rollCritical (499 / 1000) 500 = true := by
  unfold rollCritical
  rw [decide_eq_true_iff]
  grind

theorem rollCritical_zero {u : Rat} (hu : 0 ≤ u) : rollCritical u 0 = false := by
  unfold rollCritical
  rw [decide_eq_false_iff_not]
  grind

theorem clampChance_bounds (minimum maximum c : Rat) (h : minimum ≤ maximum) :
    minimum ≤ clampChance minimum maximum c ∧ clampChance minimum maximum c ≤ maximum := by
  unfold clampChance
  by_cases h1 : c < minimum
  · simp [h1]
    exact h
  · by_cases h2 : maximum < c
    · simp [h1, h2]
      exact h
    · simp [h1, h2]
      constructor <;> grind

theorem clampChance_in_range {minimum maximum c : Rat} (hmin : minimum ≤ c)
    (hmax : c ≤ maximum) : clampChance minimum maximum c = c := by
  unfold clampChance
  by_cases h1 : c < minimum
  · grind
  · by_cases h2 : maximum < c
    · grind
    · simp [h1, h2]

theorem hitChance_bounds (accuracy evasion : Rat) :
    1 / 5 ≤ hitChance accuracy evasion ∧ hitChance accuracy evasion ≤ 49 / 50 := by
  unfold hitChance
  exact clampChance_bounds (1 / 5) (49 / 50) (rawHitChance accuracy evasion) (by grind)

theorem hitChance_mid : hitChance 50 50 = 4 / 5 := by
  unfold hitChance
  have hc : rawHitChance 50 50 = 4 / 5 := by unfold rawHitChance; grind
  rw [hc]
  exact clampChance_in_range (by grind) (by grind)

theorem hitChance_low_clamp : hitChance 0 100 = 1 / 5 := by
  unfold hitChance rawHitChance clampChance
  have h1 : ((80 + 2 * (0 - 100)) / 100 : Rat) < 1 / 5 := by grind
  rw [if_pos h1]

theorem hitChance_high_clamp : hitChance 100 0 = 49 / 50 := by
  unfold hitChance rawHitChance clampChance
  have h1 : ¬ ((80 + 2 * (100 - 0)) / 100 : Rat) < 1 / 5 := by grind
  have h2 : (49 / 50 : Rat) < (80 + 2 * (100 - 0)) / 100 := by grind
  rw [if_neg h1, if_pos h2]

theorem weightedPick_tie_next :
    weightedPick [(0, 1), (1, 1)] 1 = some 1 := by
  unfold weightedPick
  have h1 : ¬ ((1 : Rat) < (0 : Rat) + 1) := by grind
  have h2 : (1 : Rat) < ((0 : Rat) + 1) + 1 := by grind
  simp [weightedPickAux, h1, h2]

theorem weightedPick_first :
    weightedPick [(0, 1), (1, 1)] 0 = some 0 := by
  unfold weightedPick
  have h1 : (0 : Rat) < (0 : Rat) + 1 := by grind
  simp [weightedPickAux, h1]

theorem weightedPick_zero_weight_skipped :
    weightedPick [(0, 0), (1, 2)] (1 / 2) = some 1 := by
  unfold weightedPick
  have h1 : ¬ ((1 / 2 : Rat) < (0 : Rat) + 0) := by grind
  have h2 : (1 / 2 : Rat) < ((0 : Rat) + 0) + 2 := by grind
  simp [weightedPickAux, h1, h2]

theorem weightedPick_last_positive_fallback :
    weightedPick [(0, 1), (1, 1)] 5 = some 1 := by
  unfold weightedPick
  have h1 : ¬ ((5 : Rat) < (0 : Rat) + 1) := by grind
  have h2 : ¬ ((5 : Rat) < ((0 : Rat) + 1) + 1) := by grind
  have h3 : (0 : Rat) < 1 := by grind
  simp [weightedPickAux, lastPositiveIndex, h1, h2, h3]

end C4Spec.Proofs.Rng
