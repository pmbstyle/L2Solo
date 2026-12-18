import C4Spec.Stats
import C4Spec.Proofs.Rewards
import C4Spec.Inventory

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Stats

open C4Spec.Stats C4Spec.Rewards C4Spec.Rounding C4Spec.Proofs.Rewards

/-! ## Clamp lemmas -/

theorem clampInt_spec (v lo hi : Int) :
    clampInt v lo hi = if v < lo then lo else if hi < v then hi else v := rfl

theorem clampInt_ge (v lo hi : Int) (h : lo ≤ hi) : lo ≤ clampInt v lo hi := by
  unfold clampInt
  by_cases h1 : v < lo
  · simp [h1]
  · by_cases h2 : hi < v
    · simp [h1, h2]; exact h
    · simp [h1, h2]; omega

theorem clampInt_le (v lo hi : Int) (h : lo ≤ hi) : clampInt v lo hi ≤ hi := by
  unfold clampInt
  by_cases h1 : v < lo
  · simp [h1]; exact h
  · by_cases h2 : hi < v
    · simp [h1, h2]
    · simp [h1, h2]; omega

theorem clampInt_bounds (v lo hi : Int) (h : lo ≤ hi) :
    lo ≤ clampInt v lo hi ∧ clampInt v lo hi ≤ hi :=
  ⟨clampInt_ge v lo hi h, clampInt_le v lo hi h⟩

theorem clampInt_eq_of_mem {v lo hi : Int} (h1 : lo ≤ v) (h2 : v ≤ hi) :
    clampInt v lo hi = v := by
  unfold clampInt
  by_cases h : v < lo
  · omega
  · by_cases h' : hi < v
    · omega
    · simp [h, h']

theorem clampInt_eq_low {v lo hi : Int} (hlo : lo ≤ hi) (h : v ≤ lo) :
    clampInt v lo hi = lo := by
  unfold clampInt
  by_cases h1 : v < lo
  · simp [h1]
  · by_cases h2 : hi < v
    · simp [h1, h2]; omega
    · simp [h1, h2]; omega

theorem clampInt_eq_high {v lo hi : Int} (hlo : lo ≤ hi) (h : hi ≤ v) :
    clampInt v lo hi = hi := by
  unfold clampInt
  by_cases h1 : v < lo
  · simp [h1]; omega
  · by_cases h2 : hi < v
    · simp [h1, h2]
    · simp [h1, h2]; omega

theorem clampInt_mono {v1 v2 lo hi : Int} (hlo : lo ≤ hi) (h : v1 ≤ v2) :
    clampInt v1 lo hi ≤ clampInt v2 lo hi := by
  by_cases ha : v1 < lo
  · have h1 : clampInt v1 lo hi = lo := clampInt_eq_low hlo (by omega)
    rw [h1]
    exact clampInt_ge v2 lo hi hlo
  · by_cases hb : hi < v2
    · have h2 : clampInt v2 lo hi = hi := clampInt_eq_high hlo (by omega)
      rw [h2]
      exact clampInt_le v1 lo hi hlo
    · have h1 : clampInt v1 lo hi = v1 := clampInt_eq_of_mem (by omega) (by omega)
      have h2 : clampInt v2 lo hi = v2 := clampInt_eq_of_mem (by omega) (by omega)
      rw [h1, h2]; exact h

theorem clampRat_spec (v lo hi : Rat) :
    clampRat v lo hi = if v < lo then lo else if hi < v then hi else v := rfl

theorem clampRat_ge (v lo hi : Rat) (h : lo ≤ hi) : lo ≤ clampRat v lo hi := by
  unfold clampRat
  by_cases h1 : v < lo
  · simp [h1]
  · by_cases h2 : hi < v
    · simp [h1, h2]; exact h
    · simp [h1, h2]; grind

theorem clampRat_le (v lo hi : Rat) (h : lo ≤ hi) : clampRat v lo hi ≤ hi := by
  unfold clampRat
  by_cases h1 : v < lo
  · simp [h1]; exact h
  · by_cases h2 : hi < v
    · simp [h1, h2]
    · simp [h1, h2]; grind

theorem clampRat_bounds (v lo hi : Rat) (h : lo ≤ hi) :
    lo ≤ clampRat v lo hi ∧ clampRat v lo hi ≤ hi :=
  ⟨clampRat_ge v lo hi h, clampRat_le v lo hi h⟩

theorem clampRat_eq_of_mem {v lo hi : Rat} (h1 : lo ≤ v) (h2 : v ≤ hi) :
    clampRat v lo hi = v := by
  unfold clampRat
  by_cases h : v < lo
  · grind
  · by_cases h' : hi < v
    · grind
    · simp [h, h']

theorem clampRat_eq_low {v lo hi : Rat} (hlo : lo ≤ hi) (h : v ≤ lo) :
    clampRat v lo hi = lo := by
  unfold clampRat
  by_cases h1 : v < lo
  · simp [h1]
  · by_cases h2 : hi < v
    · simp [h1, h2]; grind
    · simp [h1, h2]; grind

theorem clampRat_eq_high {v lo hi : Rat} (hlo : lo ≤ hi) (h : hi ≤ v) :
    clampRat v lo hi = hi := by
  unfold clampRat
  by_cases h1 : v < lo
  · simp [h1]; grind
  · by_cases h2 : hi < v
    · simp [h1, h2]
    · simp [h1, h2]; grind

theorem clampRat_mono {v1 v2 lo hi : Rat} (hlo : lo ≤ hi) (h : v1 ≤ v2) :
    clampRat v1 lo hi ≤ clampRat v2 lo hi := by
  by_cases ha : v1 < lo
  · have h1 : clampRat v1 lo hi = lo := clampRat_eq_low hlo (by grind)
    rw [h1]
    exact clampRat_ge v2 lo hi hlo
  · by_cases hb : hi < v2
    · have h2 : clampRat v2 lo hi = hi := clampRat_eq_high hlo (by grind)
      rw [h2]
      exact clampRat_le v1 lo hi hlo
    · have h1 : clampRat v1 lo hi = v1 := clampRat_eq_of_mem (by grind) (by grind)
      have h2 : clampRat v2 lo hi = v2 := clampRat_eq_of_mem (by grind) (by grind)
      rw [h1, h2]; exact h

/-! ## Hard cap theorem statements -/

theorem clampCritRate_spec (v : Int) : clampCritRate v = clampInt v 0 500 := rfl
theorem clampPatkSpd_spec (v : Int) : clampPatkSpd v = clampInt v 1 1500 := rfl
theorem clampCastSpd_spec (v : Int) : clampCastSpd v = clampInt v 1 1999 := rfl
theorem clampRunSpd_spec (v : Int) : clampRunSpd v = clampInt v 0 250 := rfl
theorem clampBaseStatIndex_spec (v : Int) : clampBaseStatIndex v = clampInt v 1 99 := rfl

theorem clampCritRate_bounds (v : Int) : 0 ≤ clampCritRate v ∧ clampCritRate v ≤ 500 :=
  clampInt_bounds v 0 500 (by decide)

theorem clampPatkSpd_bounds (v : Int) : 1 ≤ clampPatkSpd v ∧ clampPatkSpd v ≤ 1500 :=
  clampInt_bounds v 1 1500 (by decide)

theorem clampCastSpd_bounds (v : Int) : 1 ≤ clampCastSpd v ∧ clampCastSpd v ≤ 1999 :=
  clampInt_bounds v 1 1999 (by decide)

theorem clampRunSpd_bounds (v : Int) : 0 ≤ clampRunSpd v ∧ clampRunSpd v ≤ 250 :=
  clampInt_bounds v 0 250 (by decide)

theorem clampBaseStatIndex_bounds (v : Int) :
    1 ≤ clampBaseStatIndex v ∧ clampBaseStatIndex v ≤ 99 :=
  clampInt_bounds v 1 99 (by decide)

theorem clampCritRate_exact (v : Int) :
    clampCritRate v = if v < 0 then 0 else if 500 < v then 500 else v := rfl
theorem clampPatkSpd_exact (v : Int) :
    clampPatkSpd v = if v < 1 then 1 else if 1500 < v then 1500 else v := rfl
theorem clampCastSpd_exact (v : Int) :
    clampCastSpd v = if v < 1 then 1 else if 1999 < v then 1999 else v := rfl
theorem clampRunSpd_exact (v : Int) :
    clampRunSpd v = if v < 0 then 0 else if 250 < v then 250 else v := rfl
theorem clampBaseStatIndex_exact (v : Int) :
    clampBaseStatIndex v = if v < 1 then 1 else if 99 < v then 99 else v := rfl

theorem clampCritRate_mono : ∀ {a b : Int}, a ≤ b → clampCritRate a ≤ clampCritRate b :=
  fun h => clampInt_mono (by decide) h

theorem clampPatkSpd_mono : ∀ {a b : Int}, a ≤ b → clampPatkSpd a ≤ clampPatkSpd b :=
  fun h => clampInt_mono (by decide) h

theorem clampCastSpd_mono : ∀ {a b : Int}, a ≤ b → clampCastSpd a ≤ clampCastSpd b :=
  fun h => clampInt_mono (by decide) h

theorem clampRunSpd_mono : ∀ {a b : Int}, a ≤ b → clampRunSpd a ≤ clampRunSpd b :=
  fun h => clampInt_mono (by decide) h

theorem clampBaseStatIndex_mono : ∀ {a b : Int}, a ≤ b → clampBaseStatIndex a ≤ clampBaseStatIndex b :=
  fun h => clampInt_mono (by decide) h

theorem clampPatkSpd_known_values :
    clampPatkSpd (-5) = 1 ∧ clampPatkSpd 0 = 1 ∧ clampPatkSpd 1 = 1 ∧
      clampPatkSpd 2 = 2 ∧ clampPatkSpd 500 = 500 ∧ clampPatkSpd 1499 = 1499 ∧
      clampPatkSpd 1500 = 1500 ∧ clampPatkSpd 1501 = 1500 ∧ clampPatkSpd 9999 = 1500 := by
  decide

theorem clampCastSpd_known_values :
    clampCastSpd (-5) = 1 ∧ clampCastSpd 0 = 1 ∧ clampCastSpd 1 = 1 ∧
      clampCastSpd 500 = 500 ∧ clampCastSpd 1999 = 1999 ∧
      clampCastSpd 2000 = 1999 ∧ clampCastSpd 99999 = 1999 := by
  decide

theorem clampRunSpd_known_values :
    clampRunSpd (-5) = 0 ∧ clampRunSpd 0 = 0 ∧ clampRunSpd 1 = 1 ∧
      clampRunSpd 100 = 100 ∧ clampRunSpd 250 = 250 ∧ clampRunSpd 251 = 250 ∧
      clampRunSpd 999 = 250 := by
  decide

theorem clampBaseStatIndex_known_values :
    clampBaseStatIndex (-5) = 1 ∧ clampBaseStatIndex 0 = 1 ∧ clampBaseStatIndex 1 = 1 ∧
      clampBaseStatIndex 2 = 2 ∧ clampBaseStatIndex 50 = 50 ∧
      clampBaseStatIndex 98 = 98 ∧ clampBaseStatIndex 99 = 99 ∧
      clampBaseStatIndex 100 = 99 ∧ clampBaseStatIndex 999 = 99 := by
  decide

theorem clampCritRate_known_values :
    clampCritRate (-10) = 0 ∧ clampCritRate 0 = 0 ∧ clampCritRate 1 = 1 ∧
      clampCritRate 250 = 250 ∧ clampCritRate 499 = 499 ∧ clampCritRate 500 = 500 ∧
      clampCritRate 501 = 500 ∧ clampCritRate 9999 = 500 := by
  decide

theorem clampMagicCritPermille_bounds (v : Rat) :
    0 ≤ clampMagicCritPermille v ∧ clampMagicCritPermille v ≤ 300 :=
  clampRat_bounds v 0 300 (by grind)

theorem baseStatMod_spec (bonusPct : Int) :
    baseStatMod bonusPct = (100 + (bonusPct : Rat)) / 100 := rfl

theorem baseStatMod_known_values :
    baseStatMod 0 = 1 ∧ baseStatMod 10 = 11 / 10 ∧ baseStatMod (-10) = 9 / 10 := by
  unfold baseStatMod; simp; refine ⟨?_, ?_, ?_⟩ <;> grind

/-! ## Effective base stat composition -/

theorem effectiveBaseStat_spec (base add mul : Rat) :
    effectiveBaseStat base add mul = max 1 (roundHalfUpClamped ((base + add) * mul)) := rfl

theorem effectiveBaseStat_ge_one (base add mul : Rat) :
    1 ≤ effectiveBaseStat base add mul := by
  unfold effectiveBaseStat
  exact Nat.le_max_left 1 _

theorem effectiveBaseStat_eq_one_of_nonpos {base add mul : Rat}
    (h : (base + add) * mul ≤ 0) : effectiveBaseStat base add mul = 1 := by
  unfold effectiveBaseStat
  rw [roundHalfUpClamped_nonpos h]
  decide

theorem effectiveBaseStat_mono_base {base₁ base₂ add mul : Rat}
    (hmul : 0 ≤ mul) (h : base₁ ≤ base₂) :
    effectiveBaseStat base₁ add mul ≤ effectiveBaseStat base₂ add mul := by
  unfold effectiveBaseStat
  have hx : (base₁ + add) * mul ≤ (base₂ + add) * mul := by
    apply Rat.mul_le_mul_of_nonneg_right _ hmul; grind
  exact Nat.max_le.mpr
    ⟨Nat.le_max_left 1 _, Nat.le_trans (roundHalfUpClamped_monotone hx) (Nat.le_max_right 1 _)⟩

theorem effectiveBaseStat_mono_add {base add₁ add₂ mul : Rat}
    (hmul : 0 ≤ mul) (h : add₁ ≤ add₂) :
    effectiveBaseStat base add₁ mul ≤ effectiveBaseStat base add₂ mul := by
  unfold effectiveBaseStat
  have hx : (base + add₁) * mul ≤ (base + add₂) * mul := by
    apply Rat.mul_le_mul_of_nonneg_right _ hmul; grind
  exact Nat.max_le.mpr
    ⟨Nat.le_max_left 1 _, Nat.le_trans (roundHalfUpClamped_monotone hx) (Nat.le_max_right 1 _)⟩

theorem effectiveBaseStat_mono_mul {base add mul₁ mul₂ : Rat}
    (hbase : 0 ≤ base + add) (h : mul₁ ≤ mul₂) :
    effectiveBaseStat base add mul₁ ≤ effectiveBaseStat base add mul₂ := by
  unfold effectiveBaseStat
  have hx : (base + add) * mul₁ ≤ (base + add) * mul₂ := by
    apply Rat.mul_le_mul_of_nonneg_left _ hbase; exact h
  exact Nat.max_le.mpr
    ⟨Nat.le_max_left 1 _, Nat.le_trans (roundHalfUpClamped_monotone hx) (Nat.le_max_right 1 _)⟩

theorem roundHalfUpClamped_eq_nat_of_bounds (x : Rat) (n : Nat)
    (h1 : (n : Rat) - 1 / 2 ≤ x) (h2 : x < (n : Rat) + 1 / 2) :
    roundHalfUpClamped x = n := by
  unfold roundHalfUpClamped
  have h : roundHalfUp x = (n : Int) := by
    apply roundHalfUp_eq_of_bounds (n := (n : Int))
    · push_cast; exact h1
    · push_cast; exact h2
  rw [h]
  simp

theorem effectiveBaseStat_known_values :
    effectiveBaseStat 10 0 1 = 10 ∧ effectiveBaseStat 10 5 1 = 15 ∧
      effectiveBaseStat 10 0 (6 / 5) = 12 ∧ effectiveBaseStat 10 5 (6 / 5) = 18 ∧
      effectiveBaseStat 10 (-20) 1 = 1 ∧ effectiveBaseStat 10 (1 / 2) 1 = 11 ∧
      effectiveBaseStat 20 (-9 / 2) 1 = 16 ∧ effectiveBaseStat 20 0 (4 / 5) = 16 ∧
      effectiveBaseStat 1 0 5 = 5 ∧ effectiveBaseStat 99 100 2 = 398 ∧
      effectiveBaseStat 43 0 1 = 43 ∧ effectiveBaseStat 43 7 (11 / 10) = 55 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((10 + 0) * 1) = 10 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((10 + 5) * 1) = 15 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((10 + 0) * (6 / 5)) = 12 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((10 + 5) * (6 / 5)) = 18 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · exact effectiveBaseStat_eq_one_of_nonpos (by grind)
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((10 + 1 / 2) * 1) = 11 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((20 + (-9 / 2)) * 1) = 16 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((20 + 0) * (4 / 5)) = 16 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((1 + 0) * 5) = 5 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((99 + 100) * 2) = 398 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((43 + 0) * 1) = 43 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold effectiveBaseStat
    have h : roundHalfUpClamped ((43 + 7) * (11 / 10)) = 55 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide

/-! ## Derived P.Atk / M.Atk / P.Def / M.Def -/

theorem levelMod_spec (level : Rat) : levelMod level = (level + 89) / 100 := rfl

theorem levelMod_known_values :
    levelMod 1 = 9 / 10 ∧ levelMod 20 = 109 / 100 ∧ levelMod 40 = 129 / 100 ∧
      levelMod 78 = 167 / 100 ∧ levelMod 100 = 189 / 100 := by
  unfold levelMod; grind

theorem pAtkValue_spec (level strMod wpnPAtk mul add : Rat) :
    pAtkValue level strMod wpnPAtk mul add =
      ((roundHalfUp (roundHalfUp (levelMod level * strMod * wpnPAtk) * mul) : Int) : Rat) + add := rfl

theorem pAtkValue_step (level strMod wpnPAtk mul add : Rat) (n1 n2 : Int)
    (h1 : roundHalfUp (pAtkRaw level strMod wpnPAtk) = n1)
    (h2 : roundHalfUp (((n1 : Int) : Rat) * mul) = n2) :
    pAtkValue level strMod wpnPAtk mul add = ((n2 : Int) : Rat) + add := by
  unfold pAtkValue
  rw [h1, h2]

theorem pAtkValue_known_values :
    pAtkValue 1 (59 / 100) 10 1 0 = 5 ∧
      pAtkValue 20 (84 / 100) 60 (6 / 5) 5 = 71 ∧
      pAtkValue 40 (133 / 100) 100 (23 / 20) 20 = 218 ∧
      pAtkValue 78 (967 / 100) 250 (3 / 2) 0 = 6056 ∧
      pAtkValue 1 (3 / 10) 1 1 0 = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · have h := pAtkValue_step 1 (59 / 100) 10 1 0 5 5 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 5); all_goals unfold pAtkRaw levelMod; grind
    · rw [show ((5 : Int) : Rat) * 1 = (5 : Rat) by grind]; exact roundHalfUp_intCast 5
  · have h := pAtkValue_step 20 (84 / 100) 60 (6 / 5) 5 55 66 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 55); all_goals unfold pAtkRaw levelMod; grind
    · apply roundHalfUp_eq_of_bounds (n := 66); all_goals push_cast; grind
  · have h := pAtkValue_step 40 (133 / 100) 100 (23 / 20) 20 172 198 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 172); all_goals unfold pAtkRaw levelMod; grind
    · apply roundHalfUp_eq_of_bounds (n := 198); all_goals push_cast; grind
  · have h := pAtkValue_step 78 (967 / 100) 250 (3 / 2) 0 4037 6056 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 4037); all_goals unfold pAtkRaw levelMod; grind
    · apply roundHalfUp_eq_of_bounds (n := 6056); all_goals push_cast; grind
  · have h := pAtkValue_step 1 (3 / 10) 1 1 0 0 0 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 0); all_goals unfold pAtkRaw levelMod; grind
    · rw [show ((0 : Int) : Rat) * 1 = (0 : Rat) by grind]; exact roundHalfUp_intCast 0

theorem mAtkValue_spec (level intMod wpnMAtk mul add : Rat) :
    mAtkValue level intMod wpnMAtk mul add =
      ((roundHalfUp (levelMod level * levelMod level * intMod * intMod * wpnMAtk * mul) : Int) : Rat) + add := rfl

theorem mAtkValue_eq (level intMod wpnMAtk mul add : Rat) (n : Int)
    (h : roundHalfUp (levelMod level * levelMod level * intMod * intMod * wpnMAtk * mul) = n) :
    mAtkValue level intMod wpnMAtk mul add = ((n : Int) : Rat) + add := by
  unfold mAtkValue; rw [h]

theorem mAtkValue_known_values :
    mAtkValue 1 (4 / 5) 10 1 0 = 5 ∧
      mAtkValue 20 (97 / 100) 60 (6 / 5) 5 = 85 ∧
      mAtkValue 40 (126 / 100) 100 (23 / 20) 20 = 324 ∧
      mAtkValue 78 (382 / 100) 250 (3 / 2) 0 = 15261 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · have h := mAtkValue_eq 1 (4 / 5) 10 1 0 5 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 5); all_goals unfold levelMod; grind
  · have h := mAtkValue_eq 20 (97 / 100) 60 (6 / 5) 5 80 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 80); all_goals unfold levelMod; grind
  · have h := mAtkValue_eq 40 (126 / 100) 100 (23 / 20) 20 304 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 304); all_goals unfold levelMod; grind
  · have h := mAtkValue_eq 78 (382 / 100) 250 (3 / 2) 0 15261 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 15261); all_goals unfold levelMod; grind

theorem pDefValue_spec (level armorPDef mul add : Rat) :
    pDefValue level armorPDef mul add =
      ((roundHalfUp (roundHalfUp (levelMod level * (armorPDef + 4)) * mul) : Int) : Rat) + add := rfl

theorem pDefValue_step (level armorPDef mul add : Rat) (n1 n2 : Int)
    (h1 : roundHalfUp (pDefRaw level armorPDef) = n1)
    (h2 : roundHalfUp (((n1 : Int) : Rat) * mul) = n2) :
    pDefValue level armorPDef mul add = ((n2 : Int) : Rat) + add := by
  unfold pDefValue; rw [h1, h2]

theorem pDefValue_known_values :
    pDefValue 1 30 1 0 = 31 ∧ pDefValue 20 80 (6 / 5) 5 = 115 ∧
      pDefValue 40 150 (23 / 20) 20 = 249 ∧ pDefValue 78 300 (3 / 2) 0 = 762 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · have h := pDefValue_step 1 30 1 0 31 31 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 31); all_goals unfold pDefRaw levelMod; grind
    · rw [show ((31 : Int) : Rat) * 1 = (31 : Rat) by grind]; exact roundHalfUp_intCast 31
  · have h := pDefValue_step 20 80 (6 / 5) 5 92 110 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 92); all_goals unfold pDefRaw levelMod; grind
    · apply roundHalfUp_eq_of_bounds (n := 110); all_goals push_cast; grind
  · have h := pDefValue_step 40 150 (23 / 20) 20 199 229 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 199); all_goals unfold pDefRaw levelMod; grind
    · apply roundHalfUp_eq_of_bounds (n := 229); all_goals push_cast; grind
  · have h := pDefValue_step 78 300 (3 / 2) 0 508 762 ?_ ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 508); all_goals unfold pDefRaw levelMod; grind
    · apply roundHalfUp_eq_of_bounds (n := 762); all_goals push_cast; grind

theorem mDefValue_spec (level menMod armorMDef mul add : Rat) :
    mDefValue level menMod armorMDef mul add =
      ((roundHalfUp (levelMod level * menMod * armorMDef * mul) : Int) : Rat) + add := rfl

theorem mDefValue_eq (level menMod armorMDef mul add : Rat) (n : Int)
    (h : roundHalfUp (levelMod level * menMod * armorMDef * mul) = n) :
    mDefValue level menMod armorMDef mul add = ((n : Int) : Rat) + add := by
  unfold mDefValue mDefRaw; rw [h]

theorem mDefValue_known_values :
    mDefValue 1 (61 / 50) 30 1 0 = 33 ∧
      mDefValue 20 (27 / 20) 80 (6 / 5) 5 = 146 ∧
      mDefValue 40 (153 / 100) 150 (23 / 20) 20 = 360 ∧
      mDefValue 78 (268 / 100) 300 (3 / 2) 0 = 2014 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · have h := mDefValue_eq 1 (61 / 50) 30 1 0 33 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 33); all_goals unfold levelMod; grind
  · have h := mDefValue_eq 20 (27 / 20) 80 (6 / 5) 5 141 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 141); all_goals unfold levelMod; grind
  · have h := mDefValue_eq 40 (153 / 100) 150 (23 / 20) 20 340 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 340); all_goals unfold levelMod; grind
  · have h := mDefValue_eq 78 (268 / 100) 300 (3 / 2) 0 2014 ?_
    · rw [h]; push_cast; grind
    · apply roundHalfUp_eq_of_bounds (n := 2014); all_goals unfold levelMod; grind

/-- Rounding-order witness: for pAtk the inner rounding before `pAtkMul`
differs from a single rounding of the product (55.5 * 1.1: 62 vs 61). -/
theorem pAtk_round_order_witness :
    roundHalfUp (roundHalfUp (111 / 2) * (11 / 10)) ≠
      roundHalfUp ((111 / 2) * (11 / 10)) := by
  have h1 : roundHalfUp ((111 : Rat) / 2) = 56 := by
    apply roundHalfUp_eq_of_bounds (n := 56) <;> grind
  have h2 : roundHalfUp (((56 : Int) : Rat) * (11 / 10)) = 62 := by
    apply roundHalfUp_eq_of_bounds (n := 62) <;> push_cast <;> grind
  have h3 : roundHalfUp (((111 : Rat) / 2) * (11 / 10)) = 61 := by
    apply roundHalfUp_eq_of_bounds (n := 61) <;> grind
  rw [h1, h2, h3]; decide

theorem pDef_armor_offset (level armorPDef : Rat) :
    pDefRaw level armorPDef = levelMod level * (armorPDef + 4) := rfl

theorem pDef_armor_offset_zero (level : Rat) :
    pDefRaw level 0 = 4 * levelMod level := by unfold pDefRaw; grind

/-! ## Accuracy, evasion, crit and speed -/

theorem accuracyValue_spec (sqrtDex level wpnAccur add : Rat) :
    accuracyValue sqrtDex level wpnAccur add = 6 * sqrtDex + level + wpnAccur + add := rfl

theorem accuracyValue_mono_sqrt {s1 s2 level wpnAccur add : Rat} (h : s1 ≤ s2) :
    accuracyValue s1 level wpnAccur add ≤ accuracyValue s2 level wpnAccur add := by
  unfold accuracyValue; grind

theorem accuracyValue_mono_level {s level1 level2 wpnAccur add : Rat} (h : level1 ≤ level2) :
    accuracyValue s level1 wpnAccur add ≤ accuracyValue s level2 wpnAccur add := by
  unfold accuracyValue; grind

theorem accuracyValue_nonneg {s level wpnAccur add : Rat}
    (hs : 0 ≤ s) (hl : 0 ≤ level) (hw : 0 ≤ wpnAccur) (ha : 0 ≤ add) :
    0 ≤ accuracyValue s level wpnAccur add := by
  unfold accuracyValue; grind

theorem accuracyValue_known_values :
    accuracyValue 1 1 0 0 = 7 ∧ accuracyValue 2 20 5 3 = 40 ∧
      accuracyValue 4 1 0 0 = 25 ∧ accuracyValue 0 0 0 0 = 0 := by
  unfold accuracyValue; grind

theorem evasionValue_spec (s level armorEvasion add mul : Rat) :
    evasionValue s level armorEvasion add mul =
      roundHalfUp ((6 * s + level + armorEvasion + add) * mul) := rfl

theorem evasionValue_mono_sqrt {s1 s2 level armorEvasion add mul : Rat}
    (hmul : 0 ≤ mul) (h : s1 ≤ s2) :
    evasionValue s1 level armorEvasion add mul ≤ evasionValue s2 level armorEvasion add mul := by
  unfold evasionValue
  apply roundHalfUp_mono
  have hx : 6 * s1 + level + armorEvasion + add ≤ 6 * s2 + level + armorEvasion + add := by grind
  exact Rat.mul_le_mul_of_nonneg_right hx hmul

theorem evasionValue_known_values :
    evasionValue 2 1 0 0 1 = 13 ∧ evasionValue 3 20 5 3 (6 / 5) = 55 :=
  by
  constructor
  · unfold evasionValue
    rw [show (6 * 2 + 1 + 0 + 0) * 1 = (13 : Rat) by grind]
    exact roundHalfUp_intCast 13
  · unfold evasionValue
    apply roundHalfUp_eq_of_bounds (n := 55) <;> grind

theorem collectiveCritRate_spec (dexMod wpnCrit mul add : Rat) :
    collectiveCritRate dexMod wpnCrit mul add =
      clampRat (dexMod * wpnCrit * mul + add) 0 500 := rfl

theorem collectiveCritRate_bounds (dexMod wpnCrit mul add : Rat) :
    0 ≤ collectiveCritRate dexMod wpnCrit mul add ∧
      collectiveCritRate dexMod wpnCrit mul add ≤ 500 :=
  clampRat_bounds _ 0 500 (by grind)

theorem collectiveCritRate_eq_of_bounds {dexMod wpnCrit mul add : Rat}
    (h1 : 0 ≤ dexMod * wpnCrit * mul + add) (h2 : dexMod * wpnCrit * mul + add ≤ 500) :
    collectiveCritRate dexMod wpnCrit mul add = dexMod * wpnCrit * mul + add := by
  unfold collectiveCritRate; exact clampRat_eq_of_mem h1 h2

theorem collectiveCritRate_eq_zero {dexMod wpnCrit mul add : Rat}
    (h : dexMod * wpnCrit * mul + add ≤ 0) :
    collectiveCritRate dexMod wpnCrit mul add = 0 := by
  unfold collectiveCritRate; exact clampRat_eq_low (by grind) h

theorem collectiveCritRate_eq_cap {dexMod wpnCrit mul add : Rat}
    (h : 500 ≤ dexMod * wpnCrit * mul + add) :
    collectiveCritRate dexMod wpnCrit mul add = 500 := by
  unfold collectiveCritRate; exact clampRat_eq_high (by grind) h

theorem collectiveCritRate_mono_dex {d1 d2 wpnCrit mul add : Rat}
    (hprod : 0 ≤ wpnCrit * mul) (h : d1 ≤ d2) :
    collectiveCritRate d1 wpnCrit mul add ≤ collectiveCritRate d2 wpnCrit mul add := by
  unfold collectiveCritRate
  apply clampRat_mono (by grind)
  have : d1 * wpnCrit * mul ≤ d2 * wpnCrit * mul := by
    have h' : d1 * (wpnCrit * mul) ≤ d2 * (wpnCrit * mul) := by
      exact Rat.mul_le_mul_of_nonneg_right h hprod
    grind
  grind

theorem collectiveCritRate_known_values :
    collectiveCritRate (101 / 100) 80 1 0 = 404 / 5 ∧
      collectiveCritRate (11 / 10) 80 (3 / 2) 50 = 182 ∧
      collectiveCritRate (51 / 25) 500 10 500 = 500 ∧
      collectiveCritRate (101 / 100) 80 1 (-500) = 0 ∧
      collectiveCritRate (17 / 20) 80 1 0 = 68 := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · rw [collectiveCritRate_eq_of_bounds (by grind) (by grind)]; grind
  · rw [collectiveCritRate_eq_of_bounds (by grind) (by grind)]; grind
  · rw [collectiveCritRate_eq_cap (by grind)]
  · rw [collectiveCritRate_eq_zero (by grind)]
  · rw [collectiveCritRate_eq_of_bounds (by grind) (by grind)]; grind

theorem atkSpdValue_spec (dexMod wpnAtkSpd mul : Rat) :
    atkSpdValue dexMod wpnAtkSpd mul =
      clampInt (roundHalfUp (((roundHalfUp (dexMod * wpnAtkSpd) : Int) : Rat) * mul)) 1 1500 := rfl

theorem atkSpdValue_bounds (dexMod wpnAtkSpd mul : Rat) :
    1 ≤ atkSpdValue dexMod wpnAtkSpd mul ∧ atkSpdValue dexMod wpnAtkSpd mul ≤ 1500 :=
  clampInt_bounds _ 1 1500 (by decide)

theorem castSpdValue_spec (witMod mul : Rat) :
    castSpdValue witMod mul = clampInt (roundHalfUp (333 * witMod * mul)) 1 1999 := rfl

theorem castSpdValue_bounds (witMod mul : Rat) :
    1 ≤ castSpdValue witMod mul ∧ castSpdValue witMod mul ≤ 1999 :=
  clampInt_bounds _ 1 1999 (by decide)

theorem runSpeedValue_spec (dexMod baseSpeed add mul : Rat) :
    runSpeedValue dexMod baseSpeed add mul =
      clampInt (roundHalfUp ((dexMod * baseSpeed + add) * mul)) 0 250 := rfl

theorem runSpeedValue_bounds (dexMod baseSpeed add mul : Rat) :
    0 ≤ runSpeedValue dexMod baseSpeed add mul ∧
      runSpeedValue dexMod baseSpeed add mul ≤ 250 :=
  clampInt_bounds _ 0 250 (by decide)

theorem atkSpdValue_known_values :
    atkSpdValue (101 / 100) 278 1 = 281 ∧
      atkSpdValue (11 / 10) 333 (6 / 5) = 439 ∧
      atkSpdValue (51 / 25) 1500 2 = 1500 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold atkSpdValue
    have h1 : roundHalfUp ((101 / 100) * 278) = 281 := by
      apply roundHalfUp_eq_of_bounds (n := 281) <;> grind
    have h2 : roundHalfUp (((281 : Int) : Rat) * 1) = 281 := by
      rw [show ((281 : Int) : Rat) * 1 = (281 : Rat) by grind]; exact roundHalfUp_intCast 281
    rw [h1, h2]; decide
  · unfold atkSpdValue
    have h1 : roundHalfUp ((11 / 10) * 333) = 366 := by
      apply roundHalfUp_eq_of_bounds (n := 366) <;> grind
    have h2 : roundHalfUp (((366 : Int) : Rat) * (6 / 5)) = 439 := by
      apply roundHalfUp_eq_of_bounds (n := 439) <;> push_cast <;> grind
    rw [h1, h2]; decide
  · unfold atkSpdValue
    have h1 : roundHalfUp ((51 / 25) * 1500) = 3060 := by
      apply roundHalfUp_eq_of_bounds (n := 3060) <;> grind
    have h2 : roundHalfUp (((3060 : Int) : Rat) * 2) = 6120 := by
      rw [show ((3060 : Int) : Rat) * 2 = (6120 : Rat) by push_cast; grind]; exact roundHalfUp_intCast 6120
    rw [h1, h2]; decide

theorem castSpdValue_known_values :
    castSpdValue 1 1 = 333 ∧ castSpdValue (163 / 100) (6 / 5) = 651 ∧
      castSpdValue (236 / 5) 2 = 1999 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold castSpdValue
    have h1 : roundHalfUp (333 * 1 * 1) = 333 := by
      rw [show 333 * (1 : Rat) * 1 = (333 : Rat) by grind]; exact roundHalfUp_intCast 333
    rw [h1]; decide
  · unfold castSpdValue
    have h1 : roundHalfUp (333 * (163 / 100) * (6 / 5)) = 651 := by
      apply roundHalfUp_eq_of_bounds (n := 651) <;> grind
    rw [h1]; decide
  · unfold castSpdValue
    have h1 : roundHalfUp (333 * (236 / 5) * 2) = 31435 := by
      apply roundHalfUp_eq_of_bounds (n := 31435) <;> grind
    rw [h1]; decide

theorem runSpeedValue_known_values :
    runSpeedValue (101 / 100) 115 0 1 = 116 ∧
      runSpeedValue (11 / 10) 120 10 (1 / 2) = 71 ∧
      runSpeedValue (51 / 25) 250 0 2 = 250 ∧
      runSpeedValue (101 / 100) 115 (-500) 1 = 0 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · unfold runSpeedValue
    have h1 : roundHalfUp (((101 / 100) * 115 + 0) * 1) = 116 := by
      apply roundHalfUp_eq_of_bounds (n := 116) <;> grind
    rw [h1]; decide
  · unfold runSpeedValue
    have h1 : roundHalfUp (((11 / 10) * 120 + 10) * (1 / 2)) = 71 := by
      apply roundHalfUp_eq_of_bounds (n := 71) <;> grind
    rw [h1]; decide
  · unfold runSpeedValue
    have h1 : roundHalfUp (((51 / 25) * 250 + 0) * 2) = 1020 := by
      apply roundHalfUp_eq_of_bounds (n := 1020) <;> grind
    rw [h1]; decide
  · unfold runSpeedValue
    have h1 : roundHalfUp (((101 / 100) * 115 + (-500)) * 1) = -384 := by
      apply roundHalfUp_eq_of_bounds (n := -384) <;> grind
    rw [h1]; decide

/-! ## Vitals and carrying capacity -/

theorem maxHpValue_spec (baseHp conMod mul add : Rat) :
    maxHpValue baseHp conMod mul add = max 1 (baseHp * conMod) * mul + add := rfl

theorem maxHpValue_known_values :
    maxHpValue 80 (4 / 5) 1 0 = 64 ∧
      maxHpValue (6377 / 10) (79 / 50) 1 0 = 503783 / 500 ∧
      maxHpValue (6377 / 10) (79 / 50) (6 / 5) 50 = 1573849 / 1250 := by
  unfold maxHpValue; grind

theorem maxHpValue_mono_base {b1 b2 con mul add : Rat}
    (hcon : 0 ≤ con) (hmul : 0 ≤ mul) (h : b1 ≤ b2) :
    maxHpValue b1 con mul add ≤ maxHpValue b2 con mul add := by
  unfold maxHpValue
  have h1 : max 1 (b1 * con) ≤ max 1 (b2 * con) := by
    by_cases hc : (1 : Rat) ≤ b1 * con
    · have hc2 : (1 : Rat) ≤ b2 * con :=
        Rat.le_trans hc (Rat.mul_le_mul_of_nonneg_right h hcon)
      have e1 : max 1 (b1 * con) = b1 * con := by rw [Rat.max_def]; simp [hc]
      have e2 : max 1 (b2 * con) = b2 * con := by rw [Rat.max_def]; simp [hc2]
      rw [e1, e2]; exact Rat.mul_le_mul_of_nonneg_right h hcon
    · have e1 : max 1 (b1 * con) = 1 := by rw [Rat.max_def]; simp [hc]
      rw [e1]
      rw [Rat.max_def]
      by_cases hc2 : (1 : Rat) ≤ b2 * con <;> simp [hc2]
  have h2 := Rat.mul_le_mul_of_nonneg_right h1 hmul
  grind

theorem maxHpValue_identity_ge_one (base con add : Rat) (hadd : 0 ≤ add) :
    1 ≤ maxHpValue base con 1 add := by
  unfold maxHpValue; grind

theorem maxMpValue_spec (baseMp menMod armorBonusMp mul add : Rat) :
    maxMpValue baseMp menMod armorBonusMp mul add =
      max 1 ((baseMp * menMod + armorBonusMp) * mul + add) := rfl

theorem maxMpValue_known_values :
    maxMpValue 30 (61 / 50) 0 1 0 = 183 / 5 ∧
      maxMpValue (1437 / 5) (61 / 50) 0 1 0 = 87657 / 250 ∧
      maxMpValue (1437 / 5) (61 / 50) 40 (11 / 10) 20 = 1124227 / 2500 := by
  unfold maxMpValue; grind

theorem maxCpValue_spec (baseCp conMod mul add : Rat) :
    maxCpValue baseCp conMod mul add = max 0 (baseCp * conMod) * mul + add := rfl

theorem maxCpValue_known_values :
    maxCpValue 32 (4 / 5) 1 0 = 128 / 5 ∧
      maxCpValue (6377 / 25) (79 / 50) 1 0 = 503783 / 1250 ∧
      maxCpValue (6377 / 25) (79 / 50) (13 / 10) 10 = 6674179 / 12500 := by
  unfold maxCpValue; grind

theorem maxLoadValue_spec (conMod mul add : Rat) :
    maxLoadValue conMod mul add = conMod * 69000 * mul + add := rfl

theorem maxLoadValue_known_values :
    maxLoadValue (4 / 5) 1 0 = 55200 ∧ maxLoadValue (79 / 50) 1 0 = 109020 ∧
      maxLoadValue (206 / 25) (3 / 2) 100 = 852940 ∧
      maxLoadValue (23 / 50) (1 / 2) 0 = 15870 := by
  unfold maxLoadValue; grind

theorem maxLoadValue_mono_con {c1 c2 mul add : Rat}
    (hmul : 0 ≤ mul) (h : c1 ≤ c2) :
    maxLoadValue c1 mul add ≤ maxLoadValue c2 mul add := by
  unfold maxLoadValue
  have h1 : c1 * 69000 ≤ c2 * 69000 := by
    apply Rat.mul_le_mul_of_nonneg_right h (by grind)
  have h2 := Rat.mul_le_mul_of_nonneg_right h1 hmul
  grind

theorem vitalIndex_spec (level tableLen : Nat) :
    vitalIndex level tableLen = if tableLen = 0 then 0 else min tableLen (max 1 level) - 1 := rfl

theorem vitalIndex_lt (level tableLen : Nat) (h : 0 < tableLen) :
    vitalIndex level tableLen < tableLen := by
  unfold vitalIndex
  have hne : ¬ tableLen = 0 := by omega
  rw [if_neg hne]
  have hmin : min tableLen (max 1 level) ≤ tableLen := Nat.min_le_left _ _
  have hpos : 0 < min tableLen (max 1 level) := by
    apply Nat.lt_min.mpr
    exact ⟨h, Nat.lt_of_lt_of_le (by decide) (Nat.le_max_left _ _)⟩
  omega

theorem vitalIndex_known_values :
    vitalIndex 0 80 = 0 ∧ vitalIndex 1 80 = 0 ∧ vitalIndex 40 80 = 39 ∧
      vitalIndex 78 80 = 77 ∧ vitalIndex 80 80 = 79 ∧ vitalIndex 999 80 = 79 ∧
      vitalIndex 5 0 = 0 := by
  decide

/-! ## Weight penalty (skill 4270) -/

theorem weightGrade_spec (load maxLoad : Rat) :
    weightGrade load maxLoad =
      if maxLoad = 0 ∨ load = 0 then 0
      else if maxLoad ≤ load then 4
      else if 4 * maxLoad ≤ 5 * load then 3
      else if 333 * maxLoad ≤ 500 * load then 2
      else if maxLoad ≤ 2 * load then 1
      else 0 := rfl

theorem weightGrade_zero_maxload (load : Rat) : weightGrade load 0 = 0 := by
  unfold weightGrade; simp

theorem weightGrade_zero_load (maxLoad : Rat) : weightGrade 0 maxLoad = 0 := by
  unfold weightGrade; simp

theorem weightGrade_le_four (load maxLoad : Rat) : weightGrade load maxLoad ≤ 4 := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · simp [hz]
  · by_cases h1 : maxLoad ≤ load
    · simp [hz, h1]
    · by_cases h2 : 4 * maxLoad ≤ 5 * load
      · simp [hz, h1, h2]
      · by_cases h3 : 333 * maxLoad ≤ 500 * load
        · simp [hz, h1, h2, h3]
        · by_cases h4 : maxLoad ≤ 2 * load
          · simp [hz, h1, h2, h3, h4]
          · simp [hz, h1, h2, h3, h4]

theorem weightGrade_eq_four_of {load maxLoad : Rat} (hm : 0 < maxLoad)
    (h : maxLoad ≤ load) : weightGrade load maxLoad = 4 := by
  unfold weightGrade
  have hz : ¬ (maxLoad = 0 ∨ load = 0) := by rintro (h0 | h0) <;> grind
  simp [hz, h]

theorem weightGrade_eq_three_of {load maxLoad : Rat} (hm : 0 < maxLoad)
    (h1 : 4 * maxLoad ≤ 5 * load) (h2 : load < maxLoad) :
    weightGrade load maxLoad = 3 := by
  unfold weightGrade
  have hz : ¬ (maxLoad = 0 ∨ load = 0) := by rintro (h0 | h0) <;> grind
  have hn4 : ¬ (maxLoad ≤ load) := by grind
  simp [hz, hn4, h1]

theorem weightGrade_eq_two_of {load maxLoad : Rat} (hm : 0 < maxLoad)
    (h1 : 333 * maxLoad ≤ 500 * load) (h2 : 5 * load < 4 * maxLoad) :
    weightGrade load maxLoad = 2 := by
  unfold weightGrade
  have hz : ¬ (maxLoad = 0 ∨ load = 0) := by rintro (h0 | h0) <;> grind
  have hn4 : ¬ (maxLoad ≤ load) := by grind
  have hn3 : ¬ (4 * maxLoad ≤ 5 * load) := by grind
  simp [hz, hn4, hn3, h1]

theorem weightGrade_eq_one_of {load maxLoad : Rat} (hm : 0 < maxLoad)
    (h1 : maxLoad ≤ 2 * load) (h2 : 500 * load < 333 * maxLoad) :
    weightGrade load maxLoad = 1 := by
  unfold weightGrade
  have hz : ¬ (maxLoad = 0 ∨ load = 0) := by rintro (h0 | h0) <;> grind
  have hn4 : ¬ (maxLoad ≤ load) := by grind
  have hn3 : ¬ (4 * maxLoad ≤ 5 * load) := by grind
  have hn2 : ¬ (333 * maxLoad ≤ 500 * load) := by grind
  simp [hz, hn4, hn3, hn2, h1]

theorem weightGrade_eq_zero_of_lt {load maxLoad : Rat} (hm : 0 < maxLoad)
    (h : 2 * load < maxLoad) : weightGrade load maxLoad = 0 := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · simp [hz]
  · have hn4 : ¬ (maxLoad ≤ load) := by grind
    have hn3 : ¬ (4 * maxLoad ≤ 5 * load) := by grind
    have hn2 : ¬ (333 * maxLoad ≤ 500 * load) := by grind
    have hn1 : ¬ (maxLoad ≤ 2 * load) := by grind
    simp [hz, hn4, hn3, hn2, hn1]

theorem weightGrade_eq_four_iff {load maxLoad : Rat} (hm : 0 < maxLoad) :
    weightGrade load maxLoad = 4 ↔ maxLoad ≤ load := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · have hno : ¬ (maxLoad ≤ load) := by rintro h; rcases hz with h0 | h0 <;> grind
    simp [hz, hno]
  · by_cases h1 : maxLoad ≤ load
    · simp [hz, h1]
    · by_cases h2 : 4 * maxLoad ≤ 5 * load
      · simp [hz, h1, h2]
      · by_cases h3 : 333 * maxLoad ≤ 500 * load
        · simp [hz, h1, h2, h3]
        · by_cases h4 : maxLoad ≤ 2 * load
          · simp [hz, h1, h2, h3, h4]
          · simp [hz, h1, h2, h3, h4]

theorem weightGrade_eq_three_iff {load maxLoad : Rat} (hm : 0 < maxLoad) :
    weightGrade load maxLoad = 3 ↔ 4 * maxLoad ≤ 5 * load ∧ load < maxLoad := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · have hzr : load = 0 := by rcases hz with h0 | h0 <;> grind
    have hno : ¬ (4 * maxLoad ≤ 5 * load ∧ load < maxLoad) := by grind
    simp [hz, hno]
  · by_cases h1 : maxLoad ≤ load
    · have hno : ¬ (load < maxLoad) := by grind
      simp [hz, h1, hno]
    · by_cases h2 : 4 * maxLoad ≤ 5 * load
      · have hlt : load < maxLoad := by grind
        simp [hz, h1, h2, hlt]
      · by_cases h3 : 333 * maxLoad ≤ 500 * load
        · simp [hz, h1, h2, h3]
        · by_cases h4 : maxLoad ≤ 2 * load
          · simp [hz, h1, h2, h3, h4]
          · simp [hz, h1, h2, h3, h4]

theorem weightGrade_eq_two_iff {load maxLoad : Rat} (hm : 0 < maxLoad) :
    weightGrade load maxLoad = 2 ↔ 333 * maxLoad ≤ 500 * load ∧ 5 * load < 4 * maxLoad := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · have hzr : load = 0 := by rcases hz with h0 | h0 <;> grind
    have hno : ¬ (333 * maxLoad ≤ 500 * load ∧ 5 * load < 4 * maxLoad) := by grind
    simp [hz, hno]
  · by_cases h1 : maxLoad ≤ load
    · have hno : ¬ (5 * load < 4 * maxLoad) := by grind
      simp [hz, h1, hno]
    · by_cases h2 : 4 * maxLoad ≤ 5 * load
      · have hno : ¬ (5 * load < 4 * maxLoad) := by grind
        simp [hz, h1, h2, hno]
      · by_cases h3 : 333 * maxLoad ≤ 500 * load
        · have hlt : 5 * load < 4 * maxLoad := by grind
          simp [hz, h1, h2, h3, hlt]
        · by_cases h4 : maxLoad ≤ 2 * load
          · simp [hz, h1, h2, h3, h4]
          · simp [hz, h1, h2, h3, h4]

theorem weightGrade_eq_one_iff {load maxLoad : Rat} (hm : 0 < maxLoad) :
    weightGrade load maxLoad = 1 ↔ maxLoad ≤ 2 * load ∧ 500 * load < 333 * maxLoad := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · have hzr : load = 0 := by rcases hz with h0 | h0 <;> grind
    have hno : ¬ (maxLoad ≤ 2 * load ∧ 500 * load < 333 * maxLoad) := by grind
    simp [hz, hno]
  · by_cases h1 : maxLoad ≤ load
    · have hno : ¬ (500 * load < 333 * maxLoad) := by grind
      simp [hz, h1, hno]
    · by_cases h2 : 4 * maxLoad ≤ 5 * load
      · have hno : ¬ (500 * load < 333 * maxLoad) := by grind
        simp [hz, h1, h2, hno]
      · by_cases h3 : 333 * maxLoad ≤ 500 * load
        · have hno : ¬ (500 * load < 333 * maxLoad) := by grind
          simp [hz, h1, h2, h3, hno]
        · by_cases h4 : maxLoad ≤ 2 * load
          · have hlt : 500 * load < 333 * maxLoad := by grind
            simp [hz, h1, h2, h3, h4, hlt]
          · simp [hz, h1, h2, h3, h4]

theorem weightGrade_eq_zero_iff {load maxLoad : Rat} (hm : 0 < maxLoad) :
    weightGrade load maxLoad = 0 ↔ 2 * load < maxLoad := by
  unfold weightGrade
  by_cases hz : maxLoad = 0 ∨ load = 0
  · have hzr : load = 0 := by rcases hz with h0 | h0 <;> grind
    simp [hz]; grind
  · by_cases h1 : maxLoad ≤ load
    · have hno : ¬ (2 * load < maxLoad) := by grind
      simp [hz, h1, hno]
    · by_cases h2 : 4 * maxLoad ≤ 5 * load
      · have hno : ¬ (2 * load < maxLoad) := by grind
        simp [hz, h1, h2, hno]
      · by_cases h3 : 333 * maxLoad ≤ 500 * load
        · have hno : ¬ (2 * load < maxLoad) := by grind
          simp [hz, h1, h2, h3, hno]
        · by_cases h4 : maxLoad ≤ 2 * load
          · have hno : ¬ (2 * load < maxLoad) := by grind
            simp [hz, h1, h2, h3, h4, hno]
          · have hlt : 2 * load < maxLoad := by grind
            simp [hz, h1, h2, h3, h4, hlt]

theorem weightGrade_mono_load {l1 l2 maxLoad : Rat} (hm : 0 < maxLoad)
    (h : l1 ≤ l2) : weightGrade l1 maxLoad ≤ weightGrade l2 maxLoad := by
  have hle1 := weightGrade_le_four l1 maxLoad
  have hle2 := weightGrade_le_four l2 maxLoad
  by_cases e0 : weightGrade l1 maxLoad = 0
  · rw [e0]; exact Nat.zero_le _
  · by_cases e1 : weightGrade l1 maxLoad = 1
    · rw [e1]
      have h1 := (weightGrade_eq_one_iff hm).mp e1
      have hg2 : weightGrade l2 maxLoad ≠ 0 := by
        intro z; have hz := (weightGrade_eq_zero_iff hm).mp z; grind
      omega
    · by_cases e2 : weightGrade l1 maxLoad = 2
      · rw [e2]
        have h2 := (weightGrade_eq_two_iff hm).mp e2
        have hg2a : weightGrade l2 maxLoad ≠ 0 := by
          intro z; have hz := (weightGrade_eq_zero_iff hm).mp z; grind
        have hg2b : weightGrade l2 maxLoad ≠ 1 := by
          intro z; have hz := (weightGrade_eq_one_iff hm).mp z; grind
        omega
      · by_cases e3 : weightGrade l1 maxLoad = 3
        · rw [e3]
          have h3 := (weightGrade_eq_three_iff hm).mp e3
          have hg2a : weightGrade l2 maxLoad ≠ 0 := by
            intro z; have hz := (weightGrade_eq_zero_iff hm).mp z; grind
          have hg2b : weightGrade l2 maxLoad ≠ 1 := by
            intro z; have hz := (weightGrade_eq_one_iff hm).mp z; grind
          have hg2c : weightGrade l2 maxLoad ≠ 2 := by
            intro z; have hz := (weightGrade_eq_two_iff hm).mp z; grind
          omega
        · have e4 : weightGrade l1 maxLoad = 4 := by omega
          rw [e4]
          have h4 := (weightGrade_eq_four_iff hm).mp e4
          have e42 : weightGrade l2 maxLoad = 4 := (weightGrade_eq_four_iff hm).mpr (by grind)
          rw [e42]
          decide

theorem weightRunSpdPct_known_values :
    weightRunSpdPct 0 = 100 ∧ weightRunSpdPct 1 = 100 ∧ weightRunSpdPct 2 = 50 ∧
      weightRunSpdPct 3 = 50 ∧ weightRunSpdPct 4 = 0 := by decide

theorem weightWireRunSpdPct_known_values :
    weightWireRunSpdPct 0 = 100 ∧ weightWireRunSpdPct 1 = 100 ∧
      weightWireRunSpdPct 2 = 50 ∧ weightWireRunSpdPct 3 = 50 ∧
      weightWireRunSpdPct 4 = 0 := by decide

theorem weightRegenPct_known_values :
    weightRegenPct 0 = 100 ∧ weightRegenPct 1 = 50 ∧ weightRegenPct 2 = 50 ∧
      weightRegenPct 3 = 50 ∧ weightRegenPct 4 = 10 := by decide

theorem weightBlocks_known_values :
    weightBlocksCombat 0 = false ∧ weightBlocksCombat 1 = false ∧
      weightBlocksCombat 2 = false ∧ weightBlocksCombat 3 = false ∧
      weightBlocksCombat 4 = false ∧ weightBlocksMove 0 = false ∧
      weightBlocksMove 1 = false ∧ weightBlocksMove 2 = false ∧
      weightBlocksMove 3 = false ∧ weightBlocksMove 4 = true := by decide

theorem weightGrade_666_boundary :
    weightGrade (333 / 5) 100 = 2 ∧ weightGrade (665 / 10) 100 = 1 := by
  constructor
  · exact weightGrade_eq_two_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_one_of (by grind) (by grind) (by grind)

theorem weightGrade_known_values :
    weightGrade 0 100 = 0 ∧ weightGrade 49 100 = 0 ∧ weightGrade 50 100 = 1 ∧
      weightGrade 66 100 = 1 ∧ weightGrade 67 100 = 2 ∧ weightGrade 79 100 = 2 ∧
      weightGrade 80 100 = 3 ∧ weightGrade 99 100 = 3 ∧ weightGrade 100 100 = 4 ∧
      weightGrade 150 100 = 4 ∧ weightGrade 10 0 = 0 ∧ weightGrade 0 0 = 0 ∧
      weightGrade (666667 / 10000) 100 = 2 ∧
      weightGrade 2180 5759 = 0 ∧ weightGrade (38394 / 10) 5759 = 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · have := weightGrade_zero_load 100; grind
  · exact weightGrade_eq_zero_of_lt (by grind) (by grind)
  · exact weightGrade_eq_one_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_one_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_two_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_two_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_three_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_three_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_four_of (by grind) (by grind)
  · exact weightGrade_eq_four_of (by grind) (by grind)
  · have := weightGrade_zero_maxload 10; grind
  · exact weightGrade_zero_maxload 0
  · exact weightGrade_eq_two_of (by grind) (by grind) (by grind)
  · exact weightGrade_eq_zero_of_lt (by grind) (by grind)
  · exact weightGrade_eq_two_of (by grind) (by grind) (by grind)

/-! ## Weight Lv4 gating and canonical-vs-frozen-parity split -/

theorem weightRunSpdPct_eq_zero_iff {grade : Nat} (h : grade ≤ 4) :
    weightRunSpdPct grade = 0 ↔ grade = 4 := by
  have hc : grade = 0 ∨ grade = 1 ∨ grade = 2 ∨ grade = 3 ∨ grade = 4 := by omega
  rcases hc with rfl | rfl | rfl | rfl | rfl <;> decide

theorem weightBlocksMove_eq_true_iff {grade : Nat} (h : grade ≤ 4) :
    weightBlocksMove grade = true ↔ grade = 4 := by
  unfold weightBlocksMove
  rw [decide_eq_true_eq]
  omega

theorem weightGrade_lv4_gating {load maxLoad : Rat} (h : weightGrade load maxLoad = 4) :
    weightRunSpdPct (weightGrade load maxLoad) = 0 ∧
    weightBlocksMove (weightGrade load maxLoad) = true ∧
    weightBlocksCombat (weightGrade load maxLoad) = false ∧
    weightRegenPct (weightGrade load maxLoad) = 10 := by
  rw [h]; decide

theorem weightGrade_below_lv4_effects {load maxLoad : Rat} (h : weightGrade load maxLoad < 4) :
    0 < weightRunSpdPct (weightGrade load maxLoad) ∧
    weightBlocksMove (weightGrade load maxLoad) = false := by
  have hle := weightGrade_le_four load maxLoad
  have hc : weightGrade load maxLoad = 0 ∨ weightGrade load maxLoad = 1 ∨
      weightGrade load maxLoad = 2 ∨ weightGrade load maxLoad = 3 := by omega
  rcases hc with h' | h' | h' | h' <;> rw [h'] <;> decide

theorem weight_canonical_parity_divergence :
    weightRegenPct 3 ≠ C4Spec.Inventory.weightPenaltyRegenPct 3 ∧
    weightBlocksCombat 3 ≠ C4Spec.Inventory.weightPenaltyBlocksCombat 3 ∧
    weightWireRunSpdPct 4 ≠ C4Spec.Inventory.weightPenaltyWireRunSpdPct 4 := by decide

/-! ## Passive / conditional stat gating -/

theorem statGatingHolds_spec (req : Option PassiveGearRequirements) (cond : Option GateCondition)
    (sit : GatingSituation) :
    statGatingHolds req cond sit =
      ((match req with | none => true | some r => passiveGearHolds r sit) &&
        conditionMet cond sit) := rfl

theorem statGatingHolds_none_none (sit : GatingSituation) :
    statGatingHolds none none sit = true := by
  unfold statGatingHolds conditionMet; simp

theorem statGatingHolds_iff (req : Option PassiveGearRequirements)
    (cond : Option GateCondition) (sit : GatingSituation) :
    statGatingHolds req cond sit = true ↔
      (match req with | none => true | some r => passiveGearHolds r sit) = true ∧
        conditionMet cond sit = true := by
  unfold statGatingHolds
  rw [Bool.and_eq_true]
  rfl

theorem statGatingHolds_requires_condition {req : Option PassiveGearRequirements}
    {cond : Option GateCondition} {sit : GatingSituation}
    (h : conditionMet cond sit = false) :
    statGatingHolds req cond sit = false := by
  unfold statGatingHolds
  rw [Bool.and_eq_false_iff]
  right
  exact h

theorem statGatingHolds_requires_gear {req : Option PassiveGearRequirements}
    {cond : Option GateCondition} {sit : GatingSituation}
    (h : (match req with | none => true | some r => passiveGearHolds r sit) = false) :
    statGatingHolds req cond sit = false := by
  unfold statGatingHolds
  rw [Bool.and_eq_false_iff]
  left
  exact h

theorem passiveGearHolds_spec (r : PassiveGearRequirements) (sit : GatingSituation) :
    passiveGearHolds r sit =
      ((r.weaponKinds.isEmpty || r.weaponKinds.contains sit.weaponKind) &&
       (match r.armorKind with | none => true | some k => sit.armorKind = k) &&
       (match r.armorSetKind with | none => true | some k => sit.armorSetKind = k) &&
       (!r.excludedArmorSetKinds.contains sit.armorSetKind) &&
       (!r.shield || sit.hasShield)) := rfl

theorem passiveGearHolds_iff (r : PassiveGearRequirements) (sit : GatingSituation) :
    passiveGearHolds r sit = true ↔
      (r.weaponKinds = [] ∨ sit.weaponKind ∈ r.weaponKinds) ∧
      (match r.armorKind with | none => True | some k => sit.armorKind = k) ∧
      (match r.armorSetKind with | none => True | some k => sit.armorSetKind = k) ∧
      sit.armorSetKind ∉ r.excludedArmorSetKinds ∧
      (r.shield = false ∨ sit.hasShield = true) := by
  unfold passiveGearHolds
  cases ha : r.armorKind <;> cases hs : r.armorSetKind <;>
    simp [ha, hs, Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq,
      List.isEmpty_iff, List.contains_iff_mem] <;> grind

theorem passiveGearHolds_weapon_mismatch {r : PassiveGearRequirements} {sit : GatingSituation}
    (hne : r.weaponKinds ≠ []) (hk : sit.weaponKind ∉ r.weaponKinds) :
    passiveGearHolds r sit = false := by
  unfold passiveGearHolds
  have h1 : r.weaponKinds.isEmpty = false := by
    cases h : r.weaponKinds.isEmpty with
    | false => rfl
    | true => rw [List.isEmpty_iff] at h; exact absurd h hne
  have h2 : r.weaponKinds.contains sit.weaponKind = false := by
    cases h : r.weaponKinds.contains sit.weaponKind with
    | false => rfl
    | true => rw [List.contains_iff_mem] at h; exact absurd h hk
  have hw : (r.weaponKinds.isEmpty || r.weaponKinds.contains sit.weaponKind) = false := by
    rw [h1, h2]; rfl
  rw [hw]; rfl

theorem passiveGearHolds_armor_mismatch {r : PassiveGearRequirements} {sit : GatingSituation}
    {k : String} (h : r.armorKind = some k) (hk : sit.armorKind ≠ k) :
    passiveGearHolds r sit = false := by
  unfold passiveGearHolds
  rw [h]
  dsimp only
  have hk' : decide (sit.armorKind = k) = false := by simp [hk]
  rw [hk']
  simp

theorem passiveGearHolds_set_mismatch {r : PassiveGearRequirements} {sit : GatingSituation}
    {k : String} (h : r.armorSetKind = some k) (hk : sit.armorSetKind ≠ k) :
    passiveGearHolds r sit = false := by
  unfold passiveGearHolds
  rw [h]
  dsimp only
  have hk' : decide (sit.armorSetKind = k) = false := by simp [hk]
  rw [hk']
  simp

theorem passiveGearHolds_excluded_set {r : PassiveGearRequirements} {sit : GatingSituation}
    (h : sit.armorSetKind ∈ r.excludedArmorSetKinds) :
    passiveGearHolds r sit = false := by
  unfold passiveGearHolds
  have hc : r.excludedArmorSetKinds.contains sit.armorSetKind = true :=
    List.contains_iff_mem.mpr h
  rw [hc]
  simp

theorem passiveGearHolds_shield_missing {r : PassiveGearRequirements} {sit : GatingSituation}
    (h : r.shield = true) (hs : sit.hasShield = false) :
    passiveGearHolds r sit = false := by
  unfold passiveGearHolds
  have hh : (!r.shield || sit.hasShield) = false := by rw [h]; simp [hs]
  rw [hh]
  simp

theorem hp_at_most_true {hp mx pct : Rat} (h1 : 0 < mx) (h2 : hp * 100 ≤ mx * pct) :
    hpAtMost hp mx pct = true := by
  unfold hpAtMost
  rw [Bool.and_eq_true]
  constructor <;> (rw [decide_eq_true_iff]; first | exact h1 | exact h2)

theorem hp_at_most_false_of_gt {hp mx pct : Rat} (h : ¬ hp * 100 ≤ mx * pct) :
    hpAtMost hp mx pct = false := by
  unfold hpAtMost
  rw [Bool.and_eq_false_iff]
  right
  rw [decide_eq_false_iff_not]; exact h

theorem hp_at_most_false_of_max {hp mx pct : Rat} (h : ¬ 0 < mx) :
    hpAtMost hp mx pct = false := by
  unfold hpAtMost
  rw [Bool.and_eq_false_iff]
  left
  rw [decide_eq_false_iff_not]; exact h

/-! ### Concrete gating helpers and known values -/

def gSit (wk : String) (slot : Nat) (ak : String) (ask : String) (sh : Bool)
    (ch it : Nat) (hp mx : Rat) (night seated moving walking : Bool) : GatingSituation :=
  { weaponKind := wk, weaponSlot := slot, armorKind := ak, armorSetKind := ask,
    hasShield := sh, charges := ch, itemCount := it, hp := hp, maxHp := mx,
    isNight := night, seated := seated, moving := moving, walking := walking }

def sitPlain (wk : String) (ak : String) (ask : String) (sh : Bool) : GatingSituation :=
  gSit wk 7 ak ask sh 0 0 0 0 false false false false

def sitHP (hp mx : Rat) : GatingSituation :=
  gSit "Weapon.Sword" 7 "" "" false 0 0 hp mx false false false false

def noCond : Option GateCondition := none
def cHp (pct : Rat) : Option GateCondition :=
  some { hpPercentAtMost := some pct, night := none, seated := none, moving := none,
         walking := none, standing := false }
def cNight : Option GateCondition :=
  some { hpPercentAtMost := none, night := some true, seated := none, moving := none,
         walking := none, standing := false }
def cSeated : Option GateCondition :=
  some { hpPercentAtMost := none, night := none, seated := some true, moving := none,
         walking := none, standing := false }
def cMoving : Option GateCondition :=
  some { hpPercentAtMost := none, night := none, seated := none, moving := some true,
         walking := none, standing := false }
def cStanding : Option GateCondition :=
  some { hpPercentAtMost := none, night := none, seated := none, moving := none,
         walking := none, standing := true }

theorem condition_hp50_pass : conditionMet (cHp 50) (sitHP 50 100) = true := by
  simp only [cHp, conditionMet, sitHP, gSit]
  rw [hp_at_most_true (hp := 50) (mx := 100) (pct := 50) (by grind) (by grind)]
  simp

theorem condition_hp50_above : conditionMet (cHp 50) (sitHP (501 / 10) 100) = false := by
  simp only [cHp, conditionMet, sitHP, gSit]
  have hgt : ¬ (501 / 10 : Rat) * 100 ≤ 100 * 50 := by
    have h1 : (501 / 10 : Rat) * 100 = 5010 := by grind
    have h2 : (100 : Rat) * 50 = 5000 := by grind
    rw [h1, h2]; grind
  rw [hp_at_most_false_of_gt (hp := 501 / 10) (mx := 100) (pct := 50) hgt]
  simp

theorem condition_zero_max : conditionMet (cHp 50) (sitHP 50 0) = false := by
  simp only [cHp, conditionMet, sitHP, gSit]
  rw [hp_at_most_false_of_max (hp := 50) (mx := 0) (pct := 50) (by grind)]
  simp

theorem conditionMet_iff (cond : Option GateCondition) (sit : GatingSituation) :
    conditionMet cond sit = true ↔
      match cond with
      | none => True
      | some c =>
          (match c.hpPercentAtMost with
           | none => True
           | some pct => hpAtMost sit.hp sit.maxHp pct = true) ∧
          (match c.night with | none => True | some n => sit.isNight = n) ∧
          (match c.seated with | none => True | some s => sit.seated = s) ∧
          (match c.moving with | none => True | some m => sit.moving = m) ∧
          (match c.walking with | none => True | some w => sit.walking = w) ∧
          (c.standing = false ∨ sit.seated = false) := by
  cases cond with
  | none => unfold conditionMet; simp
  | some c =>
      unfold conditionMet
      repeat rw [Bool.and_eq_true]
      repeat rw [Bool.or_eq_true]
      repeat rw [Bool.not_eq_true']
      constructor
      · intro h
        rcases h with ⟨⟨⟨⟨⟨hhp, hnight⟩, hseated⟩, hmoving⟩, hwalking⟩, hstand⟩
        refine ⟨?_, ?_, ?_, ?_, ?_, hstand⟩
        · cases h : c.hpPercentAtMost with
          | none => exact trivial
          | some pct => simpa [h] using hhp
        · cases h : c.night with
          | none => exact trivial
          | some n => simpa [h] using hnight
        · cases h : c.seated with
          | none => exact trivial
          | some s => simpa [h] using hseated
        · cases h : c.moving with
          | none => exact trivial
          | some m => simpa [h] using hmoving
        · cases h : c.walking with
          | none => exact trivial
          | some w => simpa [h] using hwalking
      · intro h
        rcases h with ⟨hhp, hnight, hseated, hmoving, hwalking, hstand⟩
        refine ⟨⟨⟨⟨⟨?_, ?_⟩, ?_⟩, ?_⟩, ?_⟩, hstand⟩
        · cases h : c.hpPercentAtMost with
          | none => simp [h]
          | some pct => rw [h] at hhp; exact hhp
        · cases h : c.night with
          | none => simp [h]
          | some n => rw [h] at hnight; simp [hnight]
        · cases h : c.seated with
          | none => simp [h]
          | some s => rw [h] at hseated; simp [hseated]
        · cases h : c.moving with
          | none => simp [h]
          | some m => rw [h] at hmoving; simp [hmoving]
        · cases h : c.walking with
          | none => simp [h]
          | some w => rw [h] at hwalking; simp [hwalking]

theorem statGatingHolds_truth_iff (req : Option PassiveGearRequirements)
    (cond : Option GateCondition) (sit : GatingSituation) :
    statGatingHolds req cond sit = true ↔
      (match req with
       | none => True
       | some r =>
           (r.weaponKinds = [] ∨ sit.weaponKind ∈ r.weaponKinds) ∧
           (match r.armorKind with | none => True | some k => sit.armorKind = k) ∧
           (match r.armorSetKind with | none => True | some k => sit.armorSetKind = k) ∧
           sit.armorSetKind ∉ r.excludedArmorSetKinds ∧
           (r.shield = false ∨ sit.hasShield = true)) ∧
      (match cond with
       | none => True
       | some c =>
           (match c.hpPercentAtMost with
            | none => True
            | some pct => hpAtMost sit.hp sit.maxHp pct = true) ∧
           (match c.night with | none => True | some n => sit.isNight = n) ∧
           (match c.seated with | none => True | some s => sit.seated = s) ∧
           (match c.moving with | none => True | some m => sit.moving = m) ∧
           (match c.walking with | none => True | some w => sit.walking = w) ∧
           (c.standing = false ∨ sit.seated = false)) := by
  rw [statGatingHolds_iff]
  constructor
  · rintro ⟨h1, h2⟩
    refine ⟨?_, (conditionMet_iff cond sit).mp h2⟩
    cases req with
    | none => trivial
    | some r => exact (passiveGearHolds_iff r sit).mp h1
  · rintro ⟨h1, h2⟩
    refine ⟨?_, (conditionMet_iff cond sit).mpr h2⟩
    cases req with
    | none => rfl
    | some r => exact (passiveGearHolds_iff r sit).mpr h1

def noPassive : PassiveGearRequirements :=
  { weaponKinds := [], armorKind := none, armorSetKind := none,
    excludedArmorSetKinds := [], shield := false }

def pWeaponMatch : PassiveGearRequirements :=
  { weaponKinds := ["Weapon.Sword"], armorKind := some "Armor.Light",
    armorSetKind := none, excludedArmorSetKinds := [], shield := true }
def pWeaponSword : PassiveGearRequirements :=
  { noPassive with weaponKinds := ["Weapon.Sword"] }
def pArmorHeavy : PassiveGearRequirements :=
  { noPassive with armorKind := some "Armor.Heavy" }
def pSetLight : PassiveGearRequirements :=
  { noPassive with armorSetKind := some "Armor.Light" }
def pExclLight : PassiveGearRequirements :=
  { noPassive with excludedArmorSetKinds := ["Armor.Light"] }
def pShield : PassiveGearRequirements :=
  { noPassive with shield := true }

theorem statGating_known_values :
    statGatingHolds (some pWeaponMatch) none
      (gSit "Weapon.Sword" 7 "Armor.Light" "" true 0 0 0 0 false false false false) = true ∧
    statGatingHolds (some pWeaponSword) none
      (sitPlain "Weapon.Bow" "" "" false) = false ∧
    statGatingHolds (some pArmorHeavy) none
      (sitPlain "Weapon.Sword" "Armor.Light" "Armor.Light" false) = false ∧
    statGatingHolds (some pSetLight) none
      (sitPlain "Weapon.Sword" "Armor.Light" "Armor.Light" false) = true ∧
    statGatingHolds (some pExclLight) none
      (sitPlain "Weapon.Sword" "Armor.Light" "Armor.Light" false) = false ∧
    statGatingHolds (some pShield) none
      (sitPlain "Weapon.Sword" "Armor.Light" "" false) = false ∧
    statGatingHolds none (cHp 50) (sitHP 50 100) = true ∧
    statGatingHolds none (cHp 50) (sitHP (501 / 10) 100) = false ∧
    statGatingHolds none cNight (gSit "" 7 "" "" false 0 0 0 0 true false false false) = true ∧
    statGatingHolds none cNight (gSit "" 7 "" "" false 0 0 0 0 false false false false) = false ∧
    statGatingHolds none cSeated (gSit "" 7 "" "" false 0 0 0 0 false true false false) = true ∧
    statGatingHolds none cMoving (gSit "" 7 "" "" false 0 0 0 0 false false false false) = false ∧
    statGatingHolds none cStanding (gSit "" 7 "" "" false 0 0 0 0 false true false false) = false ∧
    statGatingHolds none (cHp 50) (sitHP 50 0) = false := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals first
    | decide
    | (unfold statGatingHolds; simp [condition_hp50_pass, condition_hp50_above, condition_zero_max])

/-! ## Active gear-requirement gating -/

theorem weaponsAllowedPass_true_iff (allowed mask : Nat) :
    weaponsAllowedPass allowed mask = true ↔ allowed = 0 ∨ (allowed &&& mask) ≠ 0 := by
  unfold weaponsAllowedPass
  rw [Bool.or_eq_true]
  simp only [decide_eq_true_eq, bne_iff_ne, ne_eq]

theorem weaponsAllowedPass_zero (mask : Nat) : weaponsAllowedPass 0 mask = true := rfl

theorem weaponGateFailure_iff (allowed mask : Nat) :
    weaponGateFailure allowed mask = true ↔ allowed ≠ 0 ∧ (allowed &&& mask) = 0 := by
  unfold weaponGateFailure
  rw [Bool.and_eq_true]
  constructor
  · rintro ⟨h1, h2⟩
    exact ⟨by simpa using h1, by simpa using h2⟩
  · rintro ⟨h1, h2⟩
    exact ⟨by simpa using h1, by simpa using h2⟩

theorem weaponsAllowedPass_not_failure (allowed mask : Nat) :
    weaponsAllowedPass allowed mask = !weaponGateFailure allowed mask := by
  unfold weaponsAllowedPass weaponGateFailure
  by_cases h : allowed = 0
  · have h1 : decide (allowed = 0) = true := by simp [h]
    have h2 : (allowed != 0) = false := by simp [h]
    simp [h1, h2]
  · have h1 : decide (allowed = 0) = false := by simp [h]
    have h2 : (allowed != 0) = true := by simp [h]
    have hbeq : ((allowed &&& mask) != 0) = !((allowed &&& mask) == 0) := by
      cases hx : ((allowed &&& mask) == 0) <;> simp_all
    simp only [h1, h2, Bool.false_or, Bool.true_and, hbeq]

theorem toggleRequirementsPass_iff (allowed mask : Nat) (rs gs : Bool) :
    toggleRequirementsPass allowed mask rs gs = true ↔
      (allowed = 0 ∨ (allowed &&& mask) ≠ 0) ∧ (rs = false ∨ gs = true) := by
  unfold toggleRequirementsPass
  rw [Bool.and_eq_true, weaponsAllowedPass_true_iff, Bool.or_eq_true, Bool.not_eq_true']

theorem gearRequirementsPass_iff (req : GearRequirements) (sit : GatingSituation) :
    gearRequirementsPass req sit = true ↔
      weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit) = true ∧
      (!req.passive.shield || sit.hasShield) = true ∧
      decide (req.charges ≤ sit.charges) = true ∧
      decide (req.itemCount ≤ sit.itemCount) = true ∧
      passiveGearHolds req.passive sit = true ∧
      conditionMet req.condition sit = true := by
  unfold gearRequirementsPass gearChecks
  simp [List.all_cons, Bool.and_eq_true]

theorem gearRequirementReason_iff (req : GearRequirements) (sit : GatingSituation) :
    gearRequirementReason req sit =
      if weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit) = false then some "weapon"
      else if (!req.passive.shield || sit.hasShield) = false then some "shield"
      else if decide (req.charges ≤ sit.charges) = false then some "charges"
      else if decide (req.itemCount ≤ sit.itemCount) = false then some "items"
      else if passiveGearHolds req.passive sit = false then some "gear"
      else if conditionMet req.condition sit = false then some "condition"
      else none := rfl

theorem gearRequirementReason_none_iff (req : GearRequirements) (sit : GatingSituation) :
    gearRequirementReason req sit = none ↔ gearRequirementsPass req sit = true := by
  unfold gearRequirementReason
  rw [gearRequirementsPass_iff]
  by_cases h1 : weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit) = false
  · simp [h1]
  · have h1t : weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit) = true := by
      cases h : weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit) <;> simp_all
    simp only [h1, if_false]
    by_cases h2 : (!req.passive.shield || sit.hasShield) = false
    · simp [h1t, h2]
    · have h2t : (!req.passive.shield || sit.hasShield) = true := by
        cases h : (!req.passive.shield || sit.hasShield) <;> simp_all
      simp only [h2, if_false]
      by_cases h3 : decide (req.charges ≤ sit.charges) = false
      · simp [h1t, h2t, h3]
      · have h3t : decide (req.charges ≤ sit.charges) = true := by
          cases h : decide (req.charges ≤ sit.charges) <;> simp_all
        simp only [h3, if_false]
        by_cases h4 : decide (req.itemCount ≤ sit.itemCount) = false
        · simp [h1t, h2t, h3t, h4]
        · have h4t : decide (req.itemCount ≤ sit.itemCount) = true := by
            cases h : decide (req.itemCount ≤ sit.itemCount) <;> simp_all
          simp only [h4, if_false]
          by_cases h5 : passiveGearHolds req.passive sit = false
          · simp [h1t, h2t, h3t, h4t, h5]
          · have h5t : passiveGearHolds req.passive sit = true := by
              cases h : passiveGearHolds req.passive sit <;> simp_all
            simp only [h5, if_false]
            by_cases h6 : conditionMet req.condition sit = false
            · simp [h1t, h2t, h3t, h4t, h5t, h6]
            · have h6t : conditionMet req.condition sit = true := by
                cases h : conditionMet req.condition sit <;> simp_all
              simp [h1t, h2t, h3t, h4t, h5t, h6t]

/-! ### Requirement bitmask full specification -/

theorem checkFlag_true_iff (flags flag : Nat) (ok : Bool) :
    C4Spec.Requirements.checkFlag flags flag ok = true ↔
      ((flags &&& flag) = 0 ∨ ok = true) := by
  unfold C4Spec.Requirements.checkFlag
  by_cases h : (flags &&& flag) = 0
  · have h' : ((flags &&& flag) != 0) = false := by simp [h]
    simp [h, h']
  · have h' : ((flags &&& flag) != 0) = true := by simp [h]
    simp [h, h']

theorem bitmaskHolds_iff_full (req : C4Spec.Requirements.ReqMask)
    (gear : C4Spec.Requirements.GearMask) :
    C4Spec.Requirements.bitmaskHolds req gear = true ↔
      (req.flags = 0 ∨
        ((req.flags &&& C4Spec.Requirements.flagWeapon = 0 ∨ (gear.weapon &&& req.weapon) != 0) ∧
         (req.flags &&& C4Spec.Requirements.flagArmorAll = 0 ∨ (gear.armor &&& req.armorAll) == req.armorAll) ∧
         (req.flags &&& C4Spec.Requirements.flagArmorAny = 0 ∨ (gear.armor &&& req.armorAny) != 0) ∧
         (req.flags &&& C4Spec.Requirements.flagExclArmor = 0 ∨ (gear.armor &&& req.exclArmor) == 0) ∧
         (req.flags &&& C4Spec.Requirements.flagSet = 0 ∨ (gear.set &&& req.set) != 0) ∧
         (req.flags &&& C4Spec.Requirements.flagExclSet = 0 ∨ (gear.set &&& req.exclSet) == 0) ∧
         (req.flags &&& C4Spec.Requirements.flagShield = 0 ∨ gear.shield = true))) := by
  unfold C4Spec.Requirements.bitmaskHolds
  by_cases hz : req.flags = 0
  · simp [hz]
  · rw [if_neg hz]
    repeat rw [Bool.and_eq_true]
    simp only [checkFlag_true_iff]
    grind

theorem bitmask_known_values :
    C4Spec.Requirements.bitmaskHolds
      { flags := 0, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 1, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 1, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 8, armor := 3, set := 16, shield := true } = false ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 2, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 4, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = false ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 8, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 16, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 32, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 64, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 127, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = false ∧
    C4Spec.Requirements.bitmaskHolds
      { flags := 127, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 8, armor := 3, set := 16, shield := true } = false := by
  decide

/-! ### Condition-flag full specification -/

theorem checkCond_true_iff (flags flag : Nat) (ok : Bool) :
    C4Spec.Requirements.checkCond flags flag ok = true ↔
      ((flags &&& flag) = 0 ∨ ok = true) := by
  unfold C4Spec.Requirements.checkCond
  by_cases h : (flags &&& flag) = 0
  · have h' : ((flags &&& flag) != 0) = false := by simp [h]
    simp [h, h']
  · have h' : ((flags &&& flag) != 0) = true := by simp [h]
    simp [h, h']

theorem conditionFlagsHold_iff_full (flags threshold : Nat)
    (s : C4Spec.Requirements.Situation) :
    C4Spec.Requirements.conditionFlagsHold flags threshold s = true ↔
      (flags = 0 ∨
        ((flags &&& C4Spec.Requirements.condAlwaysFalse = 0) ∧
         (flags &&& C4Spec.Requirements.condSeatedTrue = 0 ∨ s.seated = true) ∧
         (flags &&& C4Spec.Requirements.condSeatedFalse = 0 ∨ s.seated = false) ∧
         (flags &&& C4Spec.Requirements.condNightTrue = 0 ∨ s.isNight = true) ∧
         (flags &&& C4Spec.Requirements.condNightFalse = 0 ∨ s.isNight = false) ∧
         (flags &&& C4Spec.Requirements.condMovingTrue = 0 ∨ s.moving = true) ∧
         (flags &&& C4Spec.Requirements.condMovingFalse = 0 ∨ s.moving = false) ∧
         (flags &&& C4Spec.Requirements.condWalkingTrue = 0 ∨ s.walking = true) ∧
         (flags &&& C4Spec.Requirements.condWalkingFalse = 0 ∨ s.walking = false) ∧
         (flags &&& C4Spec.Requirements.condHpAtMost = 0 ∨
           (s.maxHp > 0 ∧ s.hp * 100 ≤ s.maxHp * threshold)))) := by
  unfold C4Spec.Requirements.conditionFlagsHold
  by_cases hz : flags = 0
  · simp [hz]
  · rw [if_neg hz]
    repeat rw [Bool.and_eq_true]
    simp only [checkCond_true_iff]
    grind

theorem conditionFlags_known_values :
    C4Spec.Requirements.conditionFlagsHold 0 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 1 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 2 50
      { seated := true, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 2 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 4 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 8 50
      { seated := false, isNight := true, moving := false, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 8 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 16 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 32 50
      { seated := false, isNight := false, moving := true, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 32 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 128 50
      { seated := false, isNight := false, moving := false, walking := true, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 128 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 512 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 50, maxHp := 100 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 512 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 501, maxHp := 1000 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 512 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 50, maxHp := 0 } = false ∧
    C4Spec.Requirements.conditionFlagsHold 42 50
      { seated := true, isNight := true, moving := true, walking := false, hp := 0, maxHp := 0 } = true ∧
    C4Spec.Requirements.conditionFlagsHold 42 50
      { seated := true, isNight := false, moving := true, walking := false, hp := 0, maxHp := 0 } = false := by
  decide

/-! ## Weapon mask and active/toggle weaponsAllowed gating -/

theorem weaponMask_full_known_values :
    C4Spec.Requirements.weaponMask .sword = 4 ∧
    C4Spec.Requirements.weaponMask .blunt = 8 ∧
    C4Spec.Requirements.weaponMask .knife = 16 ∧
    C4Spec.Requirements.weaponMask .bow = 32 ∧
    C4Spec.Requirements.weaponMask .pole = 64 ∧
    C4Spec.Requirements.weaponMask .fist = 256 ∧
    C4Spec.Requirements.weaponMask .dual = 512 ∧
    C4Spec.Requirements.weaponMask .dualFist = 1024 ∧
    C4Spec.Requirements.weaponMask .greatSword = 2048 ∧
    C4Spec.Requirements.weaponMask .bigBlunt = 16384 ∧
    C4Spec.Requirements.weaponMask .other = 0 := by decide

theorem weaponType_known_values :
    C4Spec.Requirements.weaponType .blunt 14 = .bigBlunt ∧
    C4Spec.Requirements.weaponType .blunt 7 = .blunt ∧
    C4Spec.Requirements.weaponType .sword 14 = .sword ∧
    C4Spec.Requirements.weaponType .other 14 = .other := by decide

theorem weaponType_iff (kind : C4Spec.Requirements.WeaponKind) (slot : Nat) :
    C4Spec.Requirements.weaponType kind slot = .bigBlunt ↔
      kind = .bigBlunt ∨ (kind = .blunt ∧ slot = 14) := by
  unfold C4Spec.Requirements.weaponType
  by_cases h : kind = .blunt ∧ slot = 14 <;> simp [h]

theorem computeWeaponMask_known_values :
    C4Spec.Requirements.computeWeaponMask .sword 7 false = 4 ∧
    C4Spec.Requirements.computeWeaponMask .sword 7 true = 1048580 ∧
    C4Spec.Requirements.computeWeaponMask .sword 14 false = 4 ∧
    C4Spec.Requirements.computeWeaponMask .blunt 7 false = 8 ∧
    C4Spec.Requirements.computeWeaponMask .blunt 7 true = 1048584 ∧
    C4Spec.Requirements.computeWeaponMask .blunt 14 false = 16384 ∧
    C4Spec.Requirements.computeWeaponMask .blunt 14 true = 1064960 ∧
    C4Spec.Requirements.computeWeaponMask .knife 7 false = 16 ∧
    C4Spec.Requirements.computeWeaponMask .bow 7 false = 32 ∧
    C4Spec.Requirements.computeWeaponMask .pole 7 false = 64 ∧
    C4Spec.Requirements.computeWeaponMask .fist 7 false = 256 ∧
    C4Spec.Requirements.computeWeaponMask .dual 7 false = 512 ∧
    C4Spec.Requirements.computeWeaponMask .dualFist 7 false = 1024 ∧
    C4Spec.Requirements.computeWeaponMask .greatSword 7 false = 2048 ∧
    C4Spec.Requirements.computeWeaponMask .bigBlunt 7 false = 16384 ∧
    C4Spec.Requirements.computeWeaponMask .other 7 false = 0 ∧
    C4Spec.Requirements.computeWeaponMask .other 7 true = 1048576 := by decide

theorem computeWeaponMask_spec (kind : C4Spec.Requirements.WeaponKind) (slot : Nat)
    (hasShield : Bool) :
    C4Spec.Requirements.computeWeaponMask kind slot hasShield =
      C4Spec.Requirements.weaponMask (C4Spec.Requirements.weaponType kind slot) |||
        (if hasShield then C4Spec.Requirements.shieldMask else 0) := rfl

theorem gearWeaponMask_spec (sit : GatingSituation) :
    gearWeaponMask sit =
      C4Spec.Requirements.weaponMask
        (C4Spec.Requirements.weaponType (weaponKindOfString sit.weaponKind) sit.weaponSlot) |||
        (if sit.hasShield then C4Spec.Requirements.shieldMask else 0) := rfl

theorem weaponAllowed_known_values :
    weaponsAllowedPass 4 (C4Spec.Requirements.computeWeaponMask .sword 7 false) = true ∧
    weaponsAllowedPass 32 (C4Spec.Requirements.computeWeaponMask .sword 7 false) = false ∧
    weaponsAllowedPass 0 (C4Spec.Requirements.computeWeaponMask .bow 7 false) = true ∧
    weaponsAllowedPass 16384 (C4Spec.Requirements.computeWeaponMask .blunt 14 false) = true ∧
    weaponsAllowedPass 8 (C4Spec.Requirements.computeWeaponMask .blunt 14 false) = false ∧
    weaponsAllowedPass 1048576 (C4Spec.Requirements.computeWeaponMask .sword 7 true) = true ∧
    weaponsAllowedPass 1048576 (C4Spec.Requirements.computeWeaponMask .sword 7 false) = false := by
  decide

theorem weaponsAllowedPass_known_values :
    weaponsAllowedPass 0 4 = true ∧ weaponsAllowedPass 4 4 = true ∧
    weaponsAllowedPass 32 4 = false ∧ weaponsAllowedPass 4 0 = false := by decide

end C4Spec.Proofs.Stats
