import C4Spec.Resurrect
import C4Spec.Proofs.Rewards
import C4Spec.Pet

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false
set_option maxHeartbeats 1000000

namespace C4Spec.Proofs.Resurrect

open C4Spec.Resurrect C4Spec.Rewards C4Spec.Proofs.Rewards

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

theorem resurrectRestorePct_of_ge_hundred {base witMod : Rat} (h : 100 ≤ base)
    (hw : 1 ≤ witMod) :
    resurrectRestorePct base witMod = 100 := by
  unfold resurrectRestorePct
  have h0 : ¬ base ≤ 0 := by grind
  have hwl : ¬ witMod < 1 := by grind
  simp [h0, hwl, h]

theorem resurrectRestorePct_bounds {base witMod : Rat} (hb : 0 ≤ base) :
    0 ≤ resurrectRestorePct base witMod ∧
      resurrectRestorePct base witMod ≤ 100 := by
  unfold resurrectRestorePct
  by_cases h0 : base ≤ 0
  · simp [h0]; grind
  · by_cases hw : witMod < 1
    · simp only [h0, hw, if_false, if_true]
      have h0100 : (0 : Rat) ≤ 100 := by decide
      exact ⟨clampBetween_ge_lo h0100, clampBetween_le_hi h0100⟩
    · by_cases h100 : 100 ≤ base
      · simp [h0, hw, h100]; grind
      · have hble : base ≤ 100 := by grind
        have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
        simp only [h0, hw, h100, if_false]
        constructor
        · have hge := clampBetween_ge_lo (x := base * witMod) hcap
          grind
        · exact Rat.le_trans (clampBetween_le_hi hcap) (resurrectCap_le_hundred base)

theorem resurrectRestorePct_zero_base (witMod : Rat) :
    resurrectRestorePct 0 witMod = 0 := by
  apply resurrectRestorePct_of_nonpos
  exact Rat.le_refl

theorem resurrectRestorePct_hundred_base {witMod : Rat} (hw : 1 ≤ witMod) :
    resurrectRestorePct 100 witMod = 100 := by
  apply resurrectRestorePct_of_ge_hundred Rat.le_refl hw

theorem resurrectRestorePct_between {base witMod : Rat} (hpos : 0 < base)
    (hlt : base < 100) (hw : 1 ≤ witMod) :
    base ≤ resurrectRestorePct base witMod ∧
      resurrectRestorePct base witMod ≤ resurrectCap base := by
  have h0 : ¬ base ≤ 0 := by grind
  have hwl : ¬ witMod < 1 := by grind
  have h100 : ¬ 100 ≤ base := by grind
  have hble : base ≤ 100 := by grind
  have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
  unfold resurrectRestorePct
  simp [h0, hwl, h100]
  constructor
  · exact clampBetween_ge_lo (x := base * witMod) hcap
  · exact clampBetween_le_hi hcap

theorem resurrectRestorePct_le_base_add_twenty {base witMod : Rat}
    (hpos : 0 < base) (hlt : base < 100) (hw : 1 ≤ witMod) :
    resurrectRestorePct base witMod ≤ base + 20 := by
  have h := (resurrectRestorePct_between (witMod := witMod) hpos hlt hw).2
  exact Rat.le_trans h (resurrectCap_le_base_add_twenty base)

theorem resurrectRestorePct_mono_wit {base w₁ w₂ : Rat} (h : w₁ ≤ w₂) :
    resurrectRestorePct base w₁ ≤ resurrectRestorePct base w₂ := by
  unfold resurrectRestorePct
  by_cases h0 : base ≤ 0
  · simp [h0]
  · have hb0 : 0 ≤ base := by grind
    have hx : base * w₁ ≤ base * w₂ := Rat.mul_le_mul_of_nonneg_left h hb0
    have h0100 : (0 : Rat) ≤ 100 := by decide
    by_cases hw1 : w₁ < 1
    · by_cases hw2 : w₂ < 1
      · simp only [h0, hw1, hw2, if_false, if_true]
        exact clampBetween_mono h0100 hx
      · by_cases h100 : 100 ≤ base
        · simp only [h0, hw1, hw2, h100, if_false, if_true]
          exact clampBetween_le_hi h0100
        · have hble : base ≤ 100 := by grind
          have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
          simp only [h0, hw1, hw2, h100, if_false, if_true]
          have h1 : clampBetween (base * w₁) 0 100 ≤ base := by
            have hlt1 : base * w₁ ≤ base := by
              have := Rat.mul_le_mul_of_nonneg_left (show w₁ ≤ 1 by grind) hb0
              have : base * 1 = base := by grind
              grind
            unfold clampBetween
            by_cases ha : base * w₁ < 0
            · simp [ha, hb0]
            · by_cases hb' : 100 < base * w₁
              · simp [ha, hb']; grind
              · simp [ha, hb', hlt1]
          exact Rat.le_trans h1 (clampBetween_ge_lo hcap)
    · have hw2 : ¬ w₂ < 1 := by grind
      by_cases h100 : 100 ≤ base
      · simp [h0, hw1, hw2, h100]
      · have hble : base ≤ 100 := by grind
        have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hble
        simp only [h0, hw1, hw2, h100, if_false]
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
      rw [resurrectRestorePct_hundred_base Rat.le_refl]
    · have hwl : ¬ ((1 : Rat) < 1) := by decide
      have hcap : base ≤ resurrectCap base := resurrectCap_ge_base_of_le_hundred hb100
      unfold resurrectRestorePct
      simp only [h0, hwl, h100, if_false]
      have hprod : base * 1 = base := by grind
      rw [hprod]
      exact clampBetween_eq_of_between Rat.le_refl hcap


/-! ## D1 resurrection batch: WIT scope, restoration, mass target selection,
    pet revive and pending-entitlement lifecycle. -/

theorem clampRestorePercent_eq_of_between {p : Rat} (h1 : 0 ≤ p) (h2 : p ≤ 100) :
    clampRestorePercent p = p := by
  unfold clampRestorePercent
  by_cases hlt : p < 0
  · grind
  · by_cases hgt : 100 < p
    · grind
    · simp [hlt, hgt]

theorem clampRestorePercent_nonneg (p : Rat) : 0 ≤ clampRestorePercent p := by
  unfold clampRestorePercent
  by_cases hlt : p < 0
  · simp [hlt]
  · by_cases hgt : 100 < p
    · simp [hlt, hgt]; grind
    · simp [hlt, hgt]; grind

theorem clampRestorePercent_le_hundred (p : Rat) : clampRestorePercent p ≤ 100 := by
  unfold clampRestorePercent
  by_cases hlt : p < 0
  · simp [hlt]; grind
  · by_cases hgt : 100 < p
    · simp [hlt, hgt]
    · simp [hlt, hgt]; grind

theorem clampRestorePercent_of_le_zero {p : Rat} (h : p ≤ 0) :
    clampRestorePercent p = 0 := by
  unfold clampRestorePercent
  by_cases hlt : p < 0
  · simp [hlt]
  · have hp0 : p = 0 := by grind
    subst hp0
    simp; decide

theorem clampRestorePercent_of_ge_hundred {p : Rat} (h : 100 ≤ p) :
    clampRestorePercent p = 100 := by
  unfold clampRestorePercent
  by_cases hlt : p < 0
  · grind
  · by_cases hgt : 100 < p
    · simp [hlt, hgt]
    · have hp100 : p = 100 := by grind
      subst hp100
      simp; decide

theorem clampRestorePercent_mono {p q : Rat} (h : p ≤ q) :
    clampRestorePercent p ≤ clampRestorePercent q := by
  by_cases hp : p < 0
  · rw [clampRestorePercent_of_le_zero (Rat.le_of_lt hp)]
    exact clampRestorePercent_nonneg q
  · by_cases hq : 100 < q
    · rw [clampRestorePercent_of_ge_hundred (Rat.le_of_lt hq)]
      exact clampRestorePercent_le_hundred p
    · have hp0 : 0 ≤ p := by grind
      have hq100 : q ≤ 100 := by grind
      rw [clampRestorePercent_eq_of_between hp0 (by grind),
        clampRestorePercent_eq_of_between (by grind) hq100]
      exact h

theorem deathRestoreCredit_zero_percent (expLost : Nat) :
    deathRestoreCredit expLost 0 = 0 := by
  unfold deathRestoreCredit
  rw [clampRestorePercent_of_le_zero Rat.le_refl]
  have hx : (expLost : Rat) * 0 / 100 = 0 := by grind
  rw [hx, roundHalfUpClamped_zero]
  exact Nat.min_eq_right (Nat.zero_le expLost)

theorem deathRestoreCredit_of_ge_hundred {expLost : Nat} {percent : Rat}
    (h : 100 ≤ percent) : deathRestoreCredit expLost percent = expLost := by
  unfold deathRestoreCredit
  rw [clampRestorePercent_of_ge_hundred h]
  have hx : (expLost : Rat) * 100 / 100 = (expLost : Rat) := by grind
  rw [hx, roundHalfUpClamped_natCast]
  exact Nat.min_eq_left (Nat.le_refl expLost)

theorem deathRestoreCredit_le_expLost (expLost : Nat) (percent : Rat) :
    deathRestoreCredit expLost percent ≤ expLost := by
  unfold deathRestoreCredit
  exact Nat.min_le_left _ _

theorem deathRestoreCredit_mono_percent (expLost : Nat) {p q : Rat} (h : p ≤ q) :
    deathRestoreCredit expLost p ≤ deathRestoreCredit expLost q := by
  unfold deathRestoreCredit
  have hnn : (0 : Rat) ≤ (expLost : Rat) := by exact_mod_cast Nat.zero_le expLost
  have hclamp : clampRestorePercent p ≤ clampRestorePercent q := clampRestorePercent_mono h
  have hmul : (expLost : Rat) * clampRestorePercent p ≤
      (expLost : Rat) * clampRestorePercent q :=
    Rat.mul_le_mul_of_nonneg_left hclamp hnn
  have hdiv : (expLost : Rat) * clampRestorePercent p / 100 ≤
      (expLost : Rat) * clampRestorePercent q / 100 := by
    have hright := Rat.mul_le_mul_of_nonneg_right hmul (by grind : (0 : Rat) ≤ 1 / 100)
    have h1 : (expLost : Rat) * clampRestorePercent p / 100 =
        (expLost : Rat) * clampRestorePercent p * (1 / 100) := by grind
    have h2 : (expLost : Rat) * clampRestorePercent q / 100 =
        (expLost : Rat) * clampRestorePercent q * (1 / 100) := by grind
    rw [h1, h2]
    exact hright
  have hround := roundHalfUpClamped_monotone hdiv
  exact Nat.le_min.mpr
    ⟨Nat.min_le_left _ _, Nat.le_trans (Nat.min_le_right _ _) hround⟩

theorem deathRestoreTotal_le_expBefore (expLost currentExp expBefore : Nat) (percent : Rat) :
    deathRestoreTotal expLost currentExp expBefore percent ≤ expBefore := by
  unfold deathRestoreTotal
  exact Nat.min_le_left _ _

theorem deathRestoredExp_le_expLost (expLost currentExp expBefore : Nat) (percent : Rat) :
    deathRestoredExp expLost currentExp expBefore percent ≤ expLost := by
  unfold deathRestoredExp deathRestoreTotal
  have htotal : min expBefore (currentExp + deathRestoreCredit expLost percent) ≤
      currentExp + deathRestoreCredit expLost percent := Nat.min_le_right _ _
  have hsub := Nat.sub_le_sub_right htotal currentExp
  rw [Nat.add_sub_cancel_left] at hsub
  exact Nat.le_trans hsub (deathRestoreCredit_le_expLost expLost percent)

theorem deathRestoredExp_le_room {expLost currentExp expBefore : Nat}
    (hcurrent : currentExp ≤ expBefore) (percent : Rat) :
    deathRestoredExp expLost currentExp expBefore percent ≤ expBefore - currentExp := by
  unfold deathRestoredExp
  exact Nat.sub_le_sub_right (deathRestoreTotal_le_expBefore expLost currentExp expBefore percent)
    currentExp

theorem deathRestoredExp_zero_percent (expLost currentExp expBefore : Nat) :
    deathRestoredExp expLost currentExp expBefore 0 = 0 := by
  unfold deathRestoredExp deathRestoreTotal
  rw [deathRestoreCredit_zero_percent]
  have hle : min expBefore (currentExp + 0) ≤ currentExp := by
    simpa using Nat.min_le_right expBefore currentExp
  exact Nat.sub_eq_zero_of_le hle

theorem deathRestoredExp_percent_le_zero (expLost currentExp expBefore : Nat)
    {percent : Rat} (h : percent ≤ 0) :
    deathRestoredExp expLost currentExp expBefore percent = 0 := by
  unfold deathRestoredExp deathRestoreTotal
  have hcredit : deathRestoreCredit expLost percent = 0 := by
    unfold deathRestoreCredit
    rw [clampRestorePercent_of_le_zero h]
    have hx : (expLost : Rat) * 0 / 100 = 0 := by grind
    rw [hx, roundHalfUpClamped_zero, Nat.min_eq_right (Nat.zero_le expLost)]
  rw [hcredit]
  have hle : min expBefore (currentExp + 0) ≤ currentExp := by
    simpa using Nat.min_le_right expBefore currentExp
  exact Nat.sub_eq_zero_of_le hle

theorem deathRestoredExp_ge_hundred {expLost currentExp expBefore : Nat}
    {percent : Rat} (h : 100 ≤ percent) :
    deathRestoredExp expLost currentExp expBefore percent =
      deathRestoredExp expLost currentExp expBefore 100 := by
  unfold deathRestoredExp deathRestoreTotal
  rw [deathRestoreCredit_of_ge_hundred h,
    deathRestoreCredit_of_ge_hundred Rat.le_refl]

theorem deathRestoredExp_full_percent {expLost currentExp expBefore : Nat}
    (hcurrent : currentExp ≤ expBefore) :
    deathRestoredExp expLost currentExp expBefore 100 =
      min expLost (expBefore - currentExp) := by
  unfold deathRestoredExp deathRestoreTotal deathRestoreCredit
  rw [clampRestorePercent_of_ge_hundred Rat.le_refl]
  have hx : (expLost : Rat) * 100 / 100 = (expLost : Rat) := by grind
  rw [hx, roundHalfUpClamped_natCast]
  rw [Nat.min_eq_left (Nat.le_refl expLost)]
  by_cases hle : currentExp + expLost ≤ expBefore
  · rw [Nat.min_eq_right hle, Nat.min_eq_left (by omega), Nat.add_sub_cancel_left]
  · have hlt : expBefore < currentExp + expLost := Nat.lt_of_not_ge hle
    rw [Nat.min_eq_left (Nat.le_of_lt hlt), Nat.min_eq_right (by omega)]

theorem deathRestoredExp_40_percent :
    deathRestoredExp 2297 52703 55000 40 = 919 := by
  have hc : clampRestorePercent (40 : Rat) = 40 :=
    clampRestorePercent_eq_of_between (by grind) (by grind)
  have hround : roundHalfUpClamped (((2297 : Nat) : Rat) * 40 / 100) = 919 := by
    have hr : roundHalfUp (((2297 : Nat) : Rat) * 40 / 100) = 919 := by
      apply roundHalfUp_eq_of_bounds (n := 919) <;> grind
    unfold roundHalfUpClamped
    rw [hr]
    decide
  unfold deathRestoredExp deathRestoreTotal deathRestoreCredit
  rw [hc, hround]
  decide

theorem deathRestoredExp_half_tie :
    deathRestoredExp 2297 0 10000 50 = 1149 := by
  have hc : clampRestorePercent (50 : Rat) = 50 :=
    clampRestorePercent_eq_of_between (by grind) (by grind)
  have hround : roundHalfUpClamped (((2297 : Nat) : Rat) * 50 / 100) = 1149 := by
    have hr : roundHalfUp (((2297 : Nat) : Rat) * 50 / 100) = 1149 := by
      apply roundHalfUp_eq_of_bounds (n := 1149) <;> grind
    unfold roundHalfUpClamped
    rw [hr]
    decide
  unfold deathRestoredExp deathRestoreTotal deathRestoreCredit
  rw [hc, hround]
  decide

theorem petReviveRestoredExp_of_le_zero {lost : Nat} {recovery : Rat}
    (h : recovery ≤ 0) : petReviveRestoredExp lost recovery = 0 := by
  unfold petReviveRestoredExp
  rw [clampRestorePercent_of_le_zero h]
  have hx : (lost : Rat) * 0 / 100 = 0 := by grind
  rw [hx, roundHalfUpClamped_zero]

theorem petReviveRestoredExp_of_ge_hundred {lost : Nat} {recovery : Rat}
    (h : 100 ≤ recovery) : petReviveRestoredExp lost recovery = lost := by
  unfold petReviveRestoredExp
  rw [clampRestorePercent_of_ge_hundred h]
  have hx : (lost : Rat) * 100 / 100 = (lost : Rat) := by grind
  rw [hx, roundHalfUpClamped_natCast]

theorem petReviveRestoredExp_le_lost (lost : Nat) (recovery : Rat) :
    petReviveRestoredExp lost recovery ≤ lost := by
  unfold petReviveRestoredExp
  have hclamp100 : clampRestorePercent recovery ≤ 100 :=
    clampRestorePercent_le_hundred recovery
  have hnn : (0 : Rat) ≤ (lost : Rat) := by exact_mod_cast Nat.zero_le lost
  have hmul : (lost : Rat) * clampRestorePercent recovery ≤ (lost : Rat) * 100 :=
    Rat.mul_le_mul_of_nonneg_left hclamp100 hnn
  have hdiv : (lost : Rat) * clampRestorePercent recovery / 100 ≤ (lost : Rat) := by
    have hright := Rat.mul_le_mul_of_nonneg_right hmul (by grind : (0 : Rat) ≤ 1 / 100)
    have h1 : (lost : Rat) * clampRestorePercent recovery / 100 =
        (lost : Rat) * clampRestorePercent recovery * (1 / 100) := by grind
    have h100' : (lost : Rat) * 100 * (1 / 100) = (lost : Rat) := by grind
    rw [h1]
    rw [h100'] at hright
    exact hright
  have hmono := roundHalfUpClamped_monotone hdiv
  rw [roundHalfUpClamped_natCast] at hmono
  exact hmono

theorem petReviveRestoredExp_half_tie : petReviveRestoredExp 2297 50 = 1149 := by
  have hc : clampRestorePercent (50 : Rat) = 50 :=
    clampRestorePercent_eq_of_between (by grind) (by grind)
  have hround : roundHalfUpClamped (((2297 : Nat) : Rat) * 50 / 100) = 1149 := by
    have hr : roundHalfUp (((2297 : Nat) : Rat) * 50 / 100) = 1149 := by
      apply roundHalfUp_eq_of_bounds (n := 1149) <;> grind
    unfold roundHalfUpClamped
    rw [hr]
    decide
  unfold petReviveRestoredExp
  rw [hc, hround]

theorem witScopedSkill_1016 : witScopedSkill 1016 = true := by decide
theorem witScopedSkill_1254 : witScopedSkill 1254 = true := by decide
theorem witScopedSkill_2014 : witScopedSkill 2014 = false := by decide
theorem witScopedSkill_2049 : witScopedSkill 2049 = false := by decide
theorem witScopedSkill_2062 : witScopedSkill 2062 = false := by decide
theorem witScopedSkill_2179 : witScopedSkill 2179 = false := by decide

theorem skillRecoveryPct_1016 (base witMod : Rat) :
    skillRecoveryPct 1016 base witMod = resurrectRestorePct base witMod := by
  unfold skillRecoveryPct
  rw [witScopedSkill_1016]
  simp

theorem skillRecoveryPct_1254 (base witMod : Rat) :
    skillRecoveryPct 1254 base witMod = resurrectRestorePct base witMod := by
  unfold skillRecoveryPct
  rw [witScopedSkill_1254]
  simp

theorem skillRecoveryPct_raw_scrolls (base witMod : Rat) :
    skillRecoveryPct 2014 base witMod = base ∧
      skillRecoveryPct 2049 base witMod = base ∧
      skillRecoveryPct 2062 base witMod = base ∧
      skillRecoveryPct 2179 base witMod = base := by
  unfold skillRecoveryPct
  rw [witScopedSkill_2014, witScopedSkill_2049, witScopedSkill_2062, witScopedSkill_2179]
  simp

theorem massResurrectEligible_not_self {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (h : massResurrectEligible radius c t) : t.id ≠ c.id := h.1

theorem massResurrectEligible_dead {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (h : massResurrectEligible radius c t) : t.dead = true := h.2.1

theorem massResurrectEligible_clan_or_ally {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (h : massResurrectEligible radius c t) :
    (0 < c.clanId ∧ t.clanId = c.clanId) ∨ (0 < c.allyId ∧ t.allyId = c.allyId) :=
  h.2.2.1

theorem massResurrectEligible_within_radius {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (h : massResurrectEligible radius c t) :
    radius ≤ 0 ∨ massSquaredDistance c t ≤ radius * radius := h.2.2.2

theorem massResurrectEligible_of_same_clan {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (hself : t.id ≠ c.id) (hdead : t.dead = true)
    (hclan : 0 < c.clanId) (hsame : t.clanId = c.clanId)
    (hrange : radius ≤ 0 ∨ massSquaredDistance c t ≤ radius * radius) :
    massResurrectEligible radius c t :=
  ⟨hself, hdead, Or.inl ⟨hclan, hsame⟩, hrange⟩

theorem massResurrectEligible_of_same_ally {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (hself : t.id ≠ c.id) (hdead : t.dead = true)
    (hally : 0 < c.allyId) (hsame : t.allyId = c.allyId)
    (hrange : radius ≤ 0 ∨ massSquaredDistance c t ≤ radius * radius) :
    massResurrectEligible radius c t :=
  ⟨hself, hdead, Or.inr ⟨hally, hsame⟩, hrange⟩

theorem massResurrectEligible_not_alive {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (halive : t.dead = false) :
    ¬ massResurrectEligible radius c t := by
  intro h
  have hdead := h.2.1
  rw [halive] at hdead
  exact Bool.false_ne_true hdead

theorem massResurrectEligible_out_of_range {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (hpos : 0 < radius)
    (hfar : radius * radius < massSquaredDistance c t) :
    ¬ massResurrectEligible radius c t := by
  intro h
  rcases h.2.2.2 with hle | hle
  · grind
  · grind

theorem massResurrectEligible_self_excluded (radius : Rat) (c : MassResurrectCaster)
    (t : MassResurrectCandidate) (hid : t.id = c.id) :
    ¬ massResurrectEligible radius c t := by
  intro h
  exact h.1 hid

theorem massResurrectEligible_no_clan_no_ally {radius : Rat} {c : MassResurrectCaster}
    {t : MassResurrectCandidate} (hclan : c.clanId = 0) (hally : c.allyId = 0) :
    ¬ massResurrectEligible radius c t := by
  intro h
  rcases h.2.2.1 with ⟨hgt, _⟩ | ⟨hgt, _⟩
  · rw [hclan] at hgt
    exact Nat.lt_irrefl 0 hgt
  · rw [hally] at hgt
    exact Nat.lt_irrefl 0 hgt

theorem entitlementRestore_pending {e : Entitlement} {currentExp : Nat} {percent : Rat}
    (h : e.pending = true) :
    entitlementRestore e currentExp percent =
      some (deathRestoredExp e.expLost currentExp e.expBefore percent,
        { e with pending := false }) := by
  unfold entitlementRestore
  simp [h]

theorem entitlementRestore_not_pending {e : Entitlement} {currentExp : Nat} {percent : Rat}
    (h : e.pending = false) : entitlementRestore e currentExp percent = none := by
  unfold entitlementRestore
  simp [h]

theorem entitlementRestore_result_not_pending {e : Entitlement} {currentExp : Nat}
    {percent : Rat} {restored : Nat} {next : Entitlement}
    (h : entitlementRestore e currentExp percent = some (restored, next)) :
    next.pending = false := by
  unfold entitlementRestore at h
  split at h
  · simp only [Option.some.injEq, Prod.mk.injEq] at h
    rw [← h.2]
  · simp at h

theorem entitlementRestore_once {e : Entitlement} {currentExp : Nat} {percent : Rat}
    {restored : Nat} {next : Entitlement}
    (h : entitlementRestore e currentExp percent = some (restored, next)) :
    entitlementRestore next currentExp percent = none :=
  entitlementRestore_not_pending (entitlementRestore_result_not_pending h)

theorem entitlementRestore_restored_le_lost {e : Entitlement} {currentExp : Nat}
    {percent : Rat} {restored : Nat} {next : Entitlement}
    (h : entitlementRestore e currentExp percent = some (restored, next)) :
    restored ≤ e.expLost := by
  unfold entitlementRestore at h
  split at h
  · simp only [Option.some.injEq, Prod.mk.injEq] at h
    rw [← h.1]
    exact deathRestoredExp_le_expLost e.expLost currentExp e.expBefore percent
  · simp at h

theorem entitlementClear_pending (e : Entitlement) : (entitlementClear e).pending = false := rfl

theorem entitlementRestore_after_clear (e : Entitlement) (currentExp : Nat) (percent : Rat) :
    entitlementRestore (entitlementClear e) currentExp percent = none := by
  apply entitlementRestore_not_pending
  rfl

theorem petReviveRestoredExp_mono_recovery (lost : Nat) {r1 r2 : Rat} (h : r1 ≤ r2) :
    petReviveRestoredExp lost r1 ≤ petReviveRestoredExp lost r2 := by
  unfold petReviveRestoredExp
  have hnn : (0 : Rat) ≤ (lost : Rat) := by exact_mod_cast Nat.zero_le lost
  have hc : clampRestorePercent r1 ≤ clampRestorePercent r2 := clampRestorePercent_mono h
  have hmul : (lost : Rat) * clampRestorePercent r1 ≤ (lost : Rat) * clampRestorePercent r2 :=
    Rat.mul_le_mul_of_nonneg_left hc hnn
  apply roundHalfUpClamped_monotone
  rw [Rat.div_def, Rat.div_def]
  exact Rat.mul_le_mul_of_nonneg_right hmul (by grind : (0 : Rat) ≤ (100 : Rat)⁻¹)

theorem reviveRestored_eq_petReviveRestoredExp (lost : Nat) (recovery : Rat) :
    C4Spec.Pet.reviveRestored lost recovery = C4Spec.Resurrect.petReviveRestoredExp lost recovery := by
  unfold C4Spec.Pet.reviveRestored C4Spec.Resurrect.petReviveRestoredExp C4Spec.Resurrect.clampRestorePercent
  rfl

/-! ## Goal v13 WIT-factor pet resurrection and final mass resurrection -/

theorem witAttributeBonus_known_values :
    witAttributeBonus 1 = -60 ∧ witAttributeBonus 6 = -49 ∧
    witAttributeBonus 20 = 0 ∧ witAttributeBonus 99 = 4620 := by
  unfold witAttributeBonus; refine ⟨?_, ?_, ?_, ?_⟩ <;> decide

theorem witFactor_known_values :
    witFactor 1 = 2 / 5 ∧ witFactor 2 = 21 / 50 ∧ witFactor 3 = 11 / 25 ∧
    witFactor 4 = 23 / 50 ∧ witFactor 5 = 12 / 25 ∧ witFactor 6 = 51 / 100 ∧
    witFactor 20 = 1 ∧ witFactor 99 = 236 / 5 := by
  have b1 : witAttributeBonus 1 = -60 := by unfold witAttributeBonus; decide
  have b2 : witAttributeBonus 2 = -58 := by unfold witAttributeBonus; decide
  have b3 : witAttributeBonus 3 = -56 := by unfold witAttributeBonus; decide
  have b4 : witAttributeBonus 4 = -54 := by unfold witAttributeBonus; decide
  have b5 : witAttributeBonus 5 = -52 := by unfold witAttributeBonus; decide
  have b6 : witAttributeBonus 6 = -49 := by unfold witAttributeBonus; decide
  have b20 : witAttributeBonus 20 = 0 := by unfold witAttributeBonus; decide
  have b99 : witAttributeBonus 99 = 4620 := by unfold witAttributeBonus; decide
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold witFactor; rw [b1]; grind
  · unfold witFactor; rw [b2]; grind
  · unfold witFactor; rw [b3]; grind
  · unfold witFactor; rw [b4]; grind
  · unfold witFactor; rw [b5]; grind
  · unfold witFactor; rw [b6]; grind
  · unfold witFactor; rw [b20]; grind
  · unfold witFactor; rw [b99]; grind

theorem resurrectRecoveryPct_power200_of_factor_ge_half {f : Rat}
    (h0 : 0 ≤ f) (h : 1 / 2 ≤ f) : resurrectRecoveryPct 200 f = 100 := by
  unfold resurrectRecoveryPct
  have h200 : ((200 : Int) : Rat) = 200 := by grind
  rw [h200]
  have hm1 : min (200 + 20 : Rat) 100 = 100 := by rw [Rat.min_def]; split <;> grind
  have hm2 : min (100 : Rat) (f * 200) = 100 := by
    rw [Rat.min_def]
    split
    · rfl
    · exfalso
      have hle : (100 : Rat) ≤ f * 200 := by
        have := Rat.mul_le_mul_of_nonneg_right h (by grind : (0 : Rat) ≤ 200)
        grind
      grind
  rw [hm1, hm2]
  exact clampRestorePercent_of_ge_hundred Rat.le_refl

theorem resurrectRecoveryPct_power200_of_factor_le_half {f : Rat}
    (h0 : 0 ≤ f) (h : f ≤ 1 / 2) : resurrectRecoveryPct 200 f = f * 200 := by
  unfold resurrectRecoveryPct
  have h200 : ((200 : Int) : Rat) = 200 := by grind
  rw [h200]
  have hm1 : min (200 + 20 : Rat) 100 = 100 := by rw [Rat.min_def]; split <;> grind
  have hm2 : min (100 : Rat) (f * 200) = f * 200 := by
    rw [Rat.min_def]
    have hle : f * 200 ≤ 100 := by
      have := Rat.mul_le_mul_of_nonneg_right h (by grind : (0 : Rat) ≤ 200)
      grind
    split
    · rename_i hx
      have heq : f * 200 = 100 := by grind
      rw [heq]
    · rfl
  rw [hm1, hm2]
  unfold clampRestorePercent
  rw [if_neg (by grind : ¬ f * 200 < 0), if_neg (by grind : ¬ (100 : Rat) < f * 200)]

theorem resurrectRecoveryPct_power100_of_factor_ge_one {f : Rat} (h : 1 ≤ f) :
    resurrectRecoveryPct 100 f = 100 := by
  unfold resurrectRecoveryPct
  have h100 : ((100 : Int) : Rat) = 100 := by grind
  rw [h100]
  have hm1 : min (100 + 20 : Rat) 100 = 100 := by rw [Rat.min_def]; split <;> grind
  have hm2 : min (100 : Rat) (f * 100) = 100 := by
    rw [Rat.min_def]
    split
    · rfl
    · exfalso
      have hle : (100 : Rat) ≤ f * 100 := by
        have := Rat.mul_le_mul_of_nonneg_right h (by grind : (0 : Rat) ≤ 100)
        grind
      grind
  rw [hm1, hm2]
  exact clampRestorePercent_of_ge_hundred Rat.le_refl

theorem petResurrectRecoveryPct_power200_known_values :
    petResurrectRecoveryPct 200 1 = 80 ∧
    petResurrectRecoveryPct 200 2 = 84 ∧
    petResurrectRecoveryPct 200 3 = 88 ∧
    petResurrectRecoveryPct 200 4 = 92 ∧
    petResurrectRecoveryPct 200 5 = 96 ∧
    petResurrectRecoveryPct 200 6 = 100 := by
  have h := witFactor_known_values
  rcases h with ⟨h1, h2, h3, h4, h5, h6, h20, h99⟩
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold petResurrectRecoveryPct; rw [h1]
    rw [resurrectRecoveryPct_power200_of_factor_le_half (by grind) (by grind : (2 / 5 : Rat) ≤ 1 / 2)]; grind
  · unfold petResurrectRecoveryPct; rw [h2]
    rw [resurrectRecoveryPct_power200_of_factor_le_half (by grind) (by grind : (21 / 50 : Rat) ≤ 1 / 2)]; grind
  · unfold petResurrectRecoveryPct; rw [h3]
    rw [resurrectRecoveryPct_power200_of_factor_le_half (by grind) (by grind : (11 / 25 : Rat) ≤ 1 / 2)]; grind
  · unfold petResurrectRecoveryPct; rw [h4]
    rw [resurrectRecoveryPct_power200_of_factor_le_half (by grind) (by grind : (23 / 50 : Rat) ≤ 1 / 2)]; grind
  · unfold petResurrectRecoveryPct; rw [h5]
    rw [resurrectRecoveryPct_power200_of_factor_le_half (by grind) (by grind : (12 / 25 : Rat) ≤ 1 / 2)]; grind
  · unfold petResurrectRecoveryPct; rw [h6]
    rw [resurrectRecoveryPct_power200_of_factor_ge_half (by grind) (by grind : (1 / 2 : Rat) ≤ 51 / 100)]

theorem petResurrectRecoveryPct_power100_known_values :
    petResurrectRecoveryPct 100 20 = 100 ∧
    petResurrectRecoveryPct 100 99 = 100 := by
  have h := witFactor_known_values
  rcases h with ⟨h1, h2, h3, h4, h5, h6, h20, h99⟩
  constructor
  · unfold petResurrectRecoveryPct; rw [h20]
    rw [resurrectRecoveryPct_power100_of_factor_ge_one (by grind)]
  · unfold petResurrectRecoveryPct; rw [h99]
    rw [resurrectRecoveryPct_power100_of_factor_ge_one (by grind)]

theorem petReviveRestoredExpWit_known_values :
    petReviveRestoredExpWit 1000 200 1 = 800 ∧
    petReviveRestoredExpWit 1000 200 5 = 960 ∧
    petReviveRestoredExpWit 1000 200 6 = 1000 := by
  have h := petResurrectRecoveryPct_power200_known_values
  rcases h with ⟨h1, h2, h3, h4, h5, h6⟩
  refine ⟨?_, ?_, ?_⟩
  · unfold petReviveRestoredExpWit petReviveRestoredExp; rw [h1]
    rw [clampRestorePercent_eq_of_between (by grind : (0 : Rat) ≤ 80) (by grind : (80 : Rat) ≤ 100)]
    have hx : ((1000 : Nat) : Rat) * 80 / 100 = ((800 : Nat) : Rat) := by grind
    rw [hx]; exact roundHalfUpClamped_natCast 800
  · unfold petReviveRestoredExpWit petReviveRestoredExp; rw [h5]
    rw [clampRestorePercent_eq_of_between (by grind : (0 : Rat) ≤ 96) (by grind : (96 : Rat) ≤ 100)]
    have hx : ((1000 : Nat) : Rat) * 96 / 100 = ((960 : Nat) : Rat) := by grind
    rw [hx]; exact roundHalfUpClamped_natCast 960
  · unfold petReviveRestoredExpWit petReviveRestoredExp; rw [h6]
    rw [clampRestorePercent_eq_of_between (by grind : (0 : Rat) ≤ 100) (by grind : (100 : Rat) ≤ 100)]
    have hx : ((1000 : Nat) : Rat) * 100 / 100 = ((1000 : Nat) : Rat) := by grind
    rw [hx]; exact roundHalfUpClamped_natCast 1000

theorem massResurrectAffectRange_eq : massResurrectAffectRange = 200 := rfl

theorem massResurrectPtsEligible_range {c : MassResurrectPtsCaster}
    {t : MassResurrectPtsCandidate} (h : massResurrectPtsEligible c t) :
    massPtsSquaredDistance c t ≤ 40000 := by
  have hle := h.2.2.2
  unfold massResurrectAffectRange at hle
  grind

theorem massResurrectPtsEligible_boundary_clan :
    massResurrectPtsEligible
      { id := 1, clanId := 7, partyId := 0, x := 0, y := 0 }
      { id := 2, clanId := 7, partyId := 0, dead := true, x := 200, y := 0 } := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · decide
  · rfl
  · left; constructor <;> decide
  · unfold massPtsSquaredDistance massResurrectAffectRange; grind

theorem massResurrectPtsEligible_boundary_out_of_range :
    ¬ massResurrectPtsEligible
      { id := 1, clanId := 7, partyId := 0, x := 0, y := 0 }
      { id := 2, clanId := 7, partyId := 0, dead := true, x := 201, y := 0 } := by
  intro h
  have hr := massResurrectPtsEligible_range h
  unfold massPtsSquaredDistance at hr
  grind

theorem massResurrectPtsEligible_of_same_party {c : MassResurrectPtsCaster}
    {t : MassResurrectPtsCandidate} (hself : t.id ≠ c.id) (hdead : t.dead = true)
    (hparty : 0 < c.partyId) (hsame : t.partyId = c.partyId)
    (hrange : massPtsSquaredDistance c t ≤ 40000) :
    massResurrectPtsEligible c t := by
  refine ⟨hself, hdead, Or.inr ⟨hparty, hsame⟩, ?_⟩
  unfold massResurrectAffectRange; grind

theorem massResurrectPtsEligible_not_alive {c : MassResurrectPtsCaster}
    {t : MassResurrectPtsCandidate} (halive : t.dead = false) :
    ¬ massResurrectPtsEligible c t := by
  intro h
  have hd := h.2.1
  rw [halive] at hd
  exact Bool.false_ne_true hd

theorem massResurrectPtsEligible_self_excluded (c : MassResurrectPtsCaster)
    (t : MassResurrectPtsCandidate) (hid : t.id = c.id) :
    ¬ massResurrectPtsEligible c t := by
  intro h; exact h.1 hid

end C4Spec.Proofs.Resurrect
