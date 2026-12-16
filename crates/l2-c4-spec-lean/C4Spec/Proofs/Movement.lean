import C4Spec.Movement
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Movement

open C4Spec.Movement

/-! Clean-room proofs for the `ValidatePosition` movement gates and the C4
    fall-damage / underground-snap models. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

private theorem rat_floor_eq_of_bounds {a : Rat} {k : Int}
    (hlo : (k : Rat) ≤ a) (hhi : a < ((k + 1 : Int) : Rat)) : Rat.floor a = k := by
  have h1 : k ≤ Rat.floor a := (Rat.le_floor_iff).mpr (by simpa using hlo)
  have h2 : Rat.floor a < k + 1 := (Rat.floor_lt_iff).mpr (by simpa using hhi)
  omega

private theorem rat_floor_zero : Rat.floor (0 : Rat) = 0 := by
  apply rat_floor_eq_of_bounds (k := 0) <;> grind

theorem fallHeight_eq : fallHeight = 333 := rfl

theorem fallThroughTolerance_eq : fallThroughTolerance = 100 := rfl

theorem fallingValidationDelayMs_eq : fallingValidationDelayMs = 10000 := rfl

theorem immobileXyTolerance_eq : immobileXyTolerance = 16 := rfl

theorem immobileZTolerance_eq : immobileZTolerance = 64 := rfl

theorem fallApplies_iff (height : Nat) (hasGeodata : Bool) :
    fallApplies height hasGeodata = (hasGeodata && decide (333 < height)) := rfl

theorem fallApplies_height_le (height : Nat) (hasGeodata : Bool) (hle : height ≤ 333) :
    fallApplies height hasGeodata = false := by
  unfold fallApplies fallHeight
  rw [decide_eq_false (Nat.not_lt.mpr hle)]
  cases hasGeodata <;> rfl

theorem fallApplies_height_334 : fallApplies 334 true = true := by decide

theorem fallApplies_no_geodata (height : Nat) : fallApplies height false = false := by
  simp [fallApplies]

theorem fallDamage_eq_of_nonneg_mul {height maxHp fallAdd fallMul : Rat} (hmul : 0 ≤ fallMul) :
    fallDamage height maxHp fallAdd fallMul =
      (Rat.floor (max 0 (height * maxHp / 1000 + fallAdd) * fallMul)).toNat := by
  unfold fallDamage
  rw [if_neg (by grind)]

theorem fallDamage_of_negative_mul {height maxHp fallAdd fallMul : Rat} (hmul : fallMul < 0) :
    fallDamage height maxHp fallAdd fallMul = 0 := by
  unfold fallDamage
  rw [if_pos hmul]

theorem fallDamage_zero_of_nonpositive_base {height maxHp fallAdd fallMul : Rat}
    (hbase : height * maxHp / 1000 + fallAdd ≤ 0) (hmul : 0 ≤ fallMul) :
    fallDamage height maxHp fallAdd fallMul = 0 := by
  rw [fallDamage_eq_of_nonneg_mul hmul]
  have hmax : max (0 : Rat) (height * maxHp / 1000 + fallAdd) = 0 := by grind
  rw [hmax, Rat.zero_mul, rat_floor_zero]
  rfl

theorem fallDamage_known_values :
    fallDamage 334 1000 0 1 = 334 ∧
      fallDamage 1000 1000 0 1 = 1000 ∧
      fallDamage 334 100 0 1 = 33 ∧
      fallDamage 334 333 0 1 = 111 ∧
      fallDamage 334 1000 100 2 = 868 ∧
      fallDamage 1000 1000 0 (1 / 2) = 500 ∧
      fallDamage 334 1 0 1 = 0 ∧
      fallDamage 334 1000 (-5000) 1 = 0 ∧
      fallDamage 1000 1000 0 0 = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 1000 / 1000 + 0) = 334 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 1) = 334 := by
      apply rat_floor_eq_of_bounds (k := 334) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((1000 : Rat) * 1000 / 1000 + 0) = 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((1000 : Rat) * 1) = 1000 := by
      apply rat_floor_eq_of_bounds (k := 1000) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 100 / 1000 + 0) = 334 * 100 / 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 100 / 1000 * 1) = 33 := by
      apply rat_floor_eq_of_bounds (k := 33) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 333 / 1000 + 0) = 334 * 333 / 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 333 / 1000 * 1) = 111 := by
      apply rat_floor_eq_of_bounds (k := 111) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 1000 / 1000 + 100) = 434 := by grind
    rw [hmax]
    have hf : Rat.floor ((434 : Rat) * 2) = 868 := by
      apply rat_floor_eq_of_bounds (k := 868) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((1000 : Rat) * 1000 / 1000 + 0) = 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((1000 : Rat) * (1 / 2)) = 500 := by
      apply rat_floor_eq_of_bounds (k := 500) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 1 / 1000 + 0) = 334 * 1 / 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 1 / 1000 * 1) = 0 := by
      apply rat_floor_eq_of_bounds (k := 0) <;> grind
    rw [hf]
    rfl
  · exact fallDamage_zero_of_nonpositive_base (by grind) (by grind)
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((1000 : Rat) * 1000 / 1000 + 0) = 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((1000 : Rat) * 0) = 0 := by
      rw [Rat.mul_zero]
      exact rat_floor_zero
    rw [hf]
    rfl

theorem fallHpAfter_known_values :
    fallHpAfter 1000 334 = 666 ∧
      fallHpAfter 1000 1000 = 1 ∧
      fallHpAfter 1 111 = 1 ∧
      fallHpAfter 2 111 = 1 ∧
      fallHpAfter 0 111 = 0 ∧
      fallHpAfter 500 0 = 500 := by
  unfold fallHpAfter
  decide

theorem fallHpAfter_le_current (currentHp damage : Nat) :
    fallHpAfter currentHp damage ≤ currentHp := by
  unfold fallHpAfter
  by_cases h : 0 < damage ∧ 1 < currentHp
  · rw [if_pos h]
    have hmin : min damage (currentHp - 1) ≤ currentHp - 1 := Nat.min_le_right _ _
    have h1 : 1 ≤ currentHp - min damage (currentHp - 1) := by omega
    omega
  · rw [if_neg h]
    omega

theorem fallHpAfter_ge_one_of_positive (currentHp damage : Nat)
    (hdamage : 0 < damage) (hhp : 1 < currentHp) :
    1 ≤ fallHpAfter currentHp damage := by
  unfold fallHpAfter
  rw [if_pos ⟨hdamage, hhp⟩]
  exact Nat.le_max_left 1 _

theorem fallHpAfter_fixed_at_one (damage : Nat) : fallHpAfter 1 damage = 1 := by
  unfold fallHpAfter
  rw [if_neg (by omega)]

theorem immobileStopNeeded_boundaries :
    immobileStopNeeded 16 0 0 = false ∧
      immobileStopNeeded 16 1 0 = true ∧
      immobileStopNeeded 12 10 0 = false ∧
      immobileStopNeeded 12 11 0 = true ∧
      immobileStopNeeded 0 0 64 = false ∧
      immobileStopNeeded 0 0 65 = true ∧
      immobileStopNeeded 0 0 (-65) = true := by
  unfold immobileStopNeeded immobileXyTolerance immobileZTolerance
  simp only [decide_eq_true_eq, decide_eq_false_iff_not]
  grind

theorem undergroundSnapZ_known_values :
    undergroundSnapZ true 1000 700 800 = none ∧
      undergroundSnapZ true 1000 699 800 = some 800 ∧
      undergroundSnapZ true 1000 500 1101 = none ∧
      undergroundSnapZ true 1000 500 1100 = some 1100 ∧
      undergroundSnapZ true 1000 1100 1200 = none ∧
      undergroundSnapZ true 1000 500 600 = none ∧
      undergroundSnapZ false 1000 500 800 = none := by
  unfold undergroundSnapZ fallThroughTolerance
  decide

end C4Spec.Proofs.Movement
