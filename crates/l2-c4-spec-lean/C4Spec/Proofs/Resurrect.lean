import C4Spec.Resurrect

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false
set_option maxHeartbeats 1000000

namespace C4Spec.Proofs.Resurrect

open C4Spec.Resurrect

theorem clampBetween_ge_lo {x lo hi : Rat} (hlo : lo ≤ hi) :
    lo ≤ clampBetween x lo hi := by
  unfold clampBetween
  by_cases h1 : x < lo
  · simp [h1]
  · by_cases h2 : hi < x
    · simp [h1, h2]; exact hlo
    · simp [h1, h2] <;> grind

theorem clampBetween_le_hi {x lo hi : Rat} (hlo : lo ≤ hi) :
    clampBetween x lo hi ≤ hi := by
  unfold clampBetween
  by_cases h1 : x < lo
  · simp [h1]; exact hlo
  · by_cases h2 : hi < x
    · simp [h1, h2]
    · simp [h1, h2] <;> grind

theorem clampBetween_eq_of_between {x lo hi : Rat} (h1 : lo ≤ x) (h2 : x ≤ hi) :
    clampBetween x lo hi = x := by
  unfold clampBetween
  by_cases hlt : x < lo
  · grind
  · by_cases hgt : hi < x
    · grind
    · simp [hlt, hgt]

theorem clampBetween_mono {x₁ x₂ lo hi : Rat} (hlo : lo ≤ hi) (hx : x₁ ≤ x₂) :
    clampBetween x₁ lo hi ≤ clampBetween x₂ lo hi := by
  by_cases h1 : x₁ < lo
  · have hl : clampBetween x₁ lo hi = lo := by
      unfold clampBetween
      simp [h1]
    rw [hl]
    exact clampBetween_ge_lo (x := x₂) hlo
  · by_cases h2 : hi < x₂
    · have hx2not : ¬ x₂ < lo := by grind
      have hr : clampBetween x₂ lo hi = hi := by
        unfold clampBetween
        simp [hx2not, h2]
      rw [hr]
      exact clampBetween_le_hi (x := x₁) hlo
    · have hx2ge : lo ≤ x₂ := by grind
      have hx2le : x₂ ≤ hi := by grind
      have hr : clampBetween x₂ lo hi = x₂ := clampBetween_eq_of_between hx2ge hx2le
      rw [hr]
      by_cases h2' : hi < x₁
      · have hl : clampBetween x₁ lo hi = hi := by
          unfold clampBetween
          simp [h1, h2']
        rw [hl]
        grind
      · have hx1ge : lo ≤ x₁ := by grind
        have hx1le : x₁ ≤ hi := by grind
        have hl : clampBetween x₁ lo hi = x₁ := clampBetween_eq_of_between hx1ge hx1le
        rw [hl]
        exact hx

theorem resurrectCap_le_hundred (base : Rat) : resurrectCap base ≤ 100 := by
  unfold resurrectCap
  by_cases h : base + 20 ≤ 100
  · simp [h]
  · simp [h]

theorem resurrectCap_ge_base_of_le_hundred {base : Rat} (h : base ≤ 100) :
    base ≤ resurrectCap base := by
  unfold resurrectCap
  by_cases h1 : base + 20 ≤ 100
  · simp [h1]; grind
  · simp [h1]; exact h

theorem resurrectCap_le_base_add_twenty (base : Rat) :
    resurrectCap base ≤ base + 20 := by
  unfold resurrectCap
  by_cases h : base + 20 ≤ 100
  · simp [h]
  · simp [h]; grind

theorem resurrectRestorePct_of_nonpos {base witMod : Rat} (h : base ≤ 0) :
    resurrectRestorePct base witMod = 0 := by
  unfold resurrectRestorePct
  simp [h]

theorem resurrectRestorePct_of_ge_hundred {base witMod : Rat} (h : 100 ≤ base) :
    resurrectRestorePct base witMod = 100 := by
  unfold resurrectRestorePct
  have h0 : ¬ base ≤ 0 := by grind
  simp [h0, h]

theorem resurrectRestorePct_bounds {base witMod : Rat} (hb : 0 ≤ base) :
    0 ≤ resurrectRestorePct base witMod ∧
      resurrectRestorePct base witMod ≤ 100 := by
  unfold resurrectRestorePct
  by_cases h0 : base ≤ 0
  · simp [h0]; grind
  · by_cases h100 : 100 ≤ base
    · simp [h0, h100]; grind
    · have hble : base ≤ 100 := by grind
      have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
      simp only [h0, h100, if_false]
      constructor
      · have hge := clampBetween_ge_lo (x := base * witMod) hcap
        grind
      · exact Rat.le_trans (clampBetween_le_hi hcap) (resurrectCap_le_hundred base)

theorem resurrectRestorePct_zero_base (witMod : Rat) :
    resurrectRestorePct 0 witMod = 0 := by
  apply resurrectRestorePct_of_nonpos
  exact Rat.le_refl

theorem resurrectRestorePct_hundred_base (witMod : Rat) :
    resurrectRestorePct 100 witMod = 100 := by
  apply resurrectRestorePct_of_ge_hundred
  exact Rat.le_refl

theorem resurrectRestorePct_between {base witMod : Rat} (hpos : 0 < base)
    (hlt : base < 100) :
    base ≤ resurrectRestorePct base witMod ∧
      resurrectRestorePct base witMod ≤ resurrectCap base := by
  have h0 : ¬ base ≤ 0 := by grind
  have h100 : ¬ 100 ≤ base := by grind
  have hble : base ≤ 100 := by grind
  have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
  unfold resurrectRestorePct
  simp [h0, h100]
  constructor
  · exact clampBetween_ge_lo (x := base * witMod) hcap
  · exact clampBetween_le_hi hcap

theorem resurrectRestorePct_le_base_add_twenty {base witMod : Rat}
    (hpos : 0 < base) (hlt : base < 100) :
    resurrectRestorePct base witMod ≤ base + 20 := by
  have h := (resurrectRestorePct_between (witMod := witMod) hpos hlt).2
  exact Rat.le_trans h (resurrectCap_le_base_add_twenty base)

theorem resurrectRestorePct_mono_wit {base w₁ w₂ : Rat} (h : w₁ ≤ w₂) :
    resurrectRestorePct base w₁ ≤ resurrectRestorePct base w₂ := by
  unfold resurrectRestorePct
  by_cases h0 : base ≤ 0
  · simp [h0]
  · by_cases h100 : 100 ≤ base
    · simp [h0, h100]
    · have hble : base ≤ 100 := by grind
      have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
      have hb0 : 0 ≤ base := by grind
      have hx : base * w₁ ≤ base * w₂ := Rat.mul_le_mul_of_nonneg_left h hb0
      simp only [h0, h100, if_false]
      exact clampBetween_mono hcap hx

theorem resurrectRestorePct_wit_one {base : Rat} (hb0 : 0 ≤ base)
    (hb100 : base ≤ 100) :
    resurrectRestorePct base 1 = base := by
  by_cases h0 : base ≤ 0
  · have hzero : base = 0 := by grind
    subst hzero
    rw [resurrectRestorePct_zero_base]
  · by_cases h100 : 100 ≤ base
    · have hbase : base = 100 := by grind
      subst hbase
      rw [resurrectRestorePct_hundred_base]
    · have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hb100
      unfold resurrectRestorePct
      simp only [h0, h100, if_false]
      have hprod : base * 1 = base := by grind
      rw [hprod]
      exact clampBetween_eq_of_between Rat.le_refl hcap

end C4Spec.Proofs.Resurrect
