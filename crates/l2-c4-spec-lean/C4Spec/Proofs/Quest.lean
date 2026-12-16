import C4Spec.Quest
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Quest

open C4Spec.Quest
open C4Spec.Proofs.Rewards

theorem scaledReward_zero_step (rate : Rat) : scaledReward 0 rate = 0 := by
  unfold scaledReward
  have h0 : ((0 : Nat) : Rat) * rate = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem scaledReward_zero_rate (step : Nat) : scaledReward step 0 = 0 := by
  unfold scaledReward
  have h0 : (step : Rat) * 0 = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem scaledReward_one_rate (step : Nat) : scaledReward step 1 = step := by
  unfold scaledReward
  have h1 : (step : Rat) * 1 = (step : Rat) := by grind
  rw [h1]
  exact roundHalfUpClamped_natCast step

theorem scaledReward_mono_step {step₁ step₂ : Nat} {rate : Rat}
    (hs : step₁ ≤ step₂) (hr : 0 ≤ rate) :
    scaledReward step₁ rate ≤ scaledReward step₂ rate := by
  unfold scaledReward
  apply roundHalfUpClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_right (Rat.natCast_le_natCast.mpr hs) hr

theorem scaledReward_mono_rate {step : Nat} {r₁ r₂ : Rat} (hr : r₁ ≤ r₂) :
    scaledReward step r₁ ≤ scaledReward step r₂ := by
  unfold scaledReward
  apply roundHalfUpClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_left hr Rat.natCast_nonneg

theorem scaledReward_spec_of_nonneg {step : Nat} {rate : Rat}
    (hx : 0 ≤ (step : Rat) * rate) :
    (step : Rat) * rate - 1 / 2 < (scaledReward step rate : Rat) ∧
      (scaledReward step rate : Rat) ≤ (step : Rat) * rate + 1 / 2 := by
  unfold scaledReward
  have hs := roundHalfUpClamped_spec_of_nonneg hx
  constructor <;> grind

theorem scaledReward_bounds_of_nonneg_rate {step : Nat} {rate : Rat}
    (hr : 0 ≤ rate) :
    (step : Rat) * rate - 1 / 2 < (scaledReward step rate : Rat) ∧
      (scaledReward step rate : Rat) ≤ (step : Rat) * rate + 1 / 2 := by
  apply scaledReward_spec_of_nonneg
  exact Rat.mul_nonneg Rat.natCast_nonneg hr

theorem questRewardExp_eq_scaledReward (stepExp : Nat) (expRate expMul : Rat) :
    questRewardExp stepExp expRate expMul = scaledReward stepExp (expRate * expMul) := by
  unfold questRewardExp scaledReward
  rw [Rat.mul_assoc]

theorem questRewardSp_eq_scaledReward (stepSp : Nat) (spRate : Rat) :
    questRewardSp stepSp spRate = scaledReward stepSp spRate := rfl

theorem questRewardExp_nonneg (stepExp : Nat) (expRate expMul : Rat) :
    0 ≤ questRewardExp stepExp expRate expMul :=
  Nat.zero_le _

theorem questRewardSp_nonneg (stepSp : Nat) (spRate : Rat) :
    0 ≤ questRewardSp stepSp spRate :=
  Nat.zero_le _

theorem questRewardExp_zero_step (expRate expMul : Rat) :
    questRewardExp 0 expRate expMul = 0 := by
  rw [questRewardExp_eq_scaledReward]
  have h0 : expRate * expMul * 0 = expRate * expMul * 0 := rfl
  have h := scaledReward_zero_step (expRate * expMul)
  simpa using h

theorem questRewardExp_zero_rate (stepExp : Nat) (expMul : Rat) :
    questRewardExp stepExp 0 expMul = 0 := by
  unfold questRewardExp
  have h0 : ((stepExp : Rat) * 0) * expMul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem questRewardExp_zero_mul (stepExp : Nat) (expRate : Rat) :
    questRewardExp stepExp expRate 0 = 0 := by
  unfold questRewardExp
  have h0 : ((stepExp : Rat) * expRate) * 0 = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem questRewardSp_zero_step (spRate : Rat) :
    questRewardSp 0 spRate = 0 := by
  unfold questRewardSp
  have h0 : ((0 : Nat) : Rat) * spRate = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem questRewardSp_zero_rate (stepSp : Nat) :
    questRewardSp stepSp 0 = 0 :=
  scaledReward_zero_rate stepSp

theorem questRewardExp_of_integer_rates (stepExp k m : Nat) :
    questRewardExp stepExp (k : Rat) (m : Rat) = stepExp * k * m := by
  unfold questRewardExp
  have hcast : ((stepExp : Rat) * (k : Rat)) * (m : Rat) =
      ((stepExp * k * m : Nat) : Rat) := by
    rw [← Rat.natCast_mul stepExp k, ← Rat.natCast_mul (stepExp * k) m]
  rw [hcast]
  exact roundHalfUpClamped_natCast (stepExp * k * m)

theorem questRewardSp_of_integer_rate (stepSp k : Nat) :
    questRewardSp stepSp (k : Rat) = stepSp * k := by
  unfold questRewardSp
  have hcast : (stepSp : Rat) * (k : Rat) = ((stepSp * k : Nat) : Rat) := by
    rw [← Rat.natCast_mul stepSp k]
  rw [hcast]
  exact roundHalfUpClamped_natCast (stepSp * k)

theorem questRewardExp_mono_step {step₁ step₂ : Nat} {expRate expMul : Rat}
    (hs : step₁ ≤ step₂) (hr : 0 ≤ expRate * expMul) :
    questRewardExp step₁ expRate expMul ≤ questRewardExp step₂ expRate expMul := by
  rw [questRewardExp_eq_scaledReward, questRewardExp_eq_scaledReward]
  exact scaledReward_mono_step hs hr

theorem questRewardExp_mono_rate {stepExp : Nat} {r₁ r₂ expMul : Rat}
    (hr : r₁ ≤ r₂) (hmul : 0 ≤ expMul) :
    questRewardExp stepExp r₁ expMul ≤ questRewardExp stepExp r₂ expMul := by
  unfold questRewardExp
  apply roundHalfUpClamped_monotone
  have hstep : (0 : Rat) ≤ (stepExp : Rat) := Rat.natCast_nonneg
  have h1 : (stepExp : Rat) * r₁ ≤ (stepExp : Rat) * r₂ :=
    Rat.mul_le_mul_of_nonneg_left hr hstep
  exact Rat.mul_le_mul_of_nonneg_right h1 hmul

theorem questRewardExp_mono_mul {stepExp : Nat} {r m₁ m₂ : Rat}
    (hm : m₁ ≤ m₂) (hr : 0 ≤ r) :
    questRewardExp stepExp r m₁ ≤ questRewardExp stepExp r m₂ := by
  unfold questRewardExp
  apply roundHalfUpClamped_monotone
  have hstep : (0 : Rat) ≤ (stepExp : Rat) := Rat.natCast_nonneg
  have hnonneg : 0 ≤ (stepExp : Rat) * r := Rat.mul_nonneg hstep hr
  exact Rat.mul_le_mul_of_nonneg_left hm hnonneg

theorem questRewardSp_mono_step {step₁ step₂ : Nat} {spRate : Rat}
    (hs : step₁ ≤ step₂) (hr : 0 ≤ spRate) :
    questRewardSp step₁ spRate ≤ questRewardSp step₂ spRate :=
  scaledReward_mono_step hs hr

theorem questRewardSp_mono_rate {stepSp : Nat} {r₁ r₂ : Rat} (hr : r₁ ≤ r₂) :
    questRewardSp stepSp r₁ ≤ questRewardSp stepSp r₂ :=
  scaledReward_mono_rate hr

theorem questRewardExp_spec_of_nonneg {stepExp : Nat} {expRate expMul : Rat}
    (hx : 0 ≤ ((stepExp : Rat) * expRate) * expMul) :
    ((stepExp : Rat) * expRate) * expMul - 1 / 2 <
        (questRewardExp stepExp expRate expMul : Rat) ∧
      (questRewardExp stepExp expRate expMul : Rat) ≤
        ((stepExp : Rat) * expRate) * expMul + 1 / 2 := by
  unfold questRewardExp
  have hs := roundHalfUpClamped_spec_of_nonneg hx
  constructor <;> grind

theorem questRewardSp_spec_of_nonneg {stepSp : Nat} {spRate : Rat}
    (hx : 0 ≤ (stepSp : Rat) * spRate) :
    (stepSp : Rat) * spRate - 1 / 2 < (questRewardSp stepSp spRate : Rat) ∧
      (questRewardSp stepSp spRate : Rat) ≤ (stepSp : Rat) * spRate + 1 / 2 := by
  unfold questRewardSp
  have hs := roundHalfUpClamped_spec_of_nonneg hx
  constructor <;> grind

theorem questEffectiveRates_exp_override {preset rewardRate r : Rat} (sp : Option Rat) :
    (questEffectiveRates preset rewardRate (some r) sp).expRate = preset * r := rfl

theorem questEffectiveRates_exp_fallback {preset rewardRate : Rat} (sp : Option Rat) :
    (questEffectiveRates preset rewardRate none sp).expRate = preset * rewardRate := rfl

theorem questEffectiveRates_sp_override {preset rewardRate r : Rat} (exp : Option Rat) :
    (questEffectiveRates preset rewardRate exp (some r)).spRate = preset * r := rfl

theorem questEffectiveRates_sp_fallback {preset rewardRate : Rat} (exp : Option Rat) :
    (questEffectiveRates preset rewardRate exp none).spRate = preset * rewardRate := rfl

/-! ## Quest Adena floor scaling -/

theorem floorClamped_cast_of_nonneg {x : Rat} (h : 0 ≤ x) :
    ((floorClamped x : Nat) : Rat) = ((Rat.floor x : Int) : Rat) := by
  unfold floorClamped
  have hnn : 0 ≤ Rat.floor x := by
    rw [Rat.le_floor_iff]
    simpa using h
  have hmax : max 0 (Rat.floor x) = Rat.floor x := by
    simp [Int.max_def, hnn]
  rw [hmax]
  have hcastInt : ((Rat.floor x).toNat : Int) = Rat.floor x :=
    Int.toNat_of_nonneg hnn
  have h1 : (((Rat.floor x).toNat : Int) : Rat) = ((Rat.floor x : Int) : Rat) := by
    rw [hcastInt]
  have h2 : (((Rat.floor x).toNat : Int) : Rat) =
      (((Rat.floor x).toNat : Nat) : Rat) :=
    Rat.intCast_natCast (Rat.floor x).toNat
  exact h2.symm.trans h1

theorem floorClamped_spec_of_nonneg {x : Rat} (h : 0 ≤ x) :
    ((floorClamped x : Nat) : Rat) ≤ x ∧
      x < ((floorClamped x : Nat) : Rat) + 1 := by
  have hc := floorClamped_cast_of_nonneg h
  have hle : ((Rat.floor x : Int) : Rat) ≤ x := Rat.floor_le x
  have hlt : x < ((Rat.floor x : Int) : Rat) + 1 := by
    have hstep := Rat.lt_floor_add_one x
    grind
  constructor
  · rw [hc]; exact hle
  · rw [hc]; exact hlt

theorem floorClamped_monotone {x y : Rat} (h : x ≤ y) :
    floorClamped x ≤ floorClamped y := by
  unfold floorClamped
  have hm : Rat.floor x ≤ Rat.floor y := Rat.floor_monotone h
  by_cases hx : 0 ≤ Rat.floor x
  · have hy : 0 ≤ Rat.floor y := by omega
    have hmaxx : max 0 (Rat.floor x) = Rat.floor x := by
      simp [Int.max_def, hx]
    have hmaxy : max 0 (Rat.floor y) = Rat.floor y := by
      simp [Int.max_def, hy]
    rw [hmaxx, hmaxy]
    have h1 := Int.toNat_of_nonneg hx
    have h2 := Int.toNat_of_nonneg hy
    omega
  · have hx' : Rat.floor x < 0 := by omega
    have hmaxx : max 0 (Rat.floor x) = 0 := by
      simp [Int.max_def, hx]
    rw [hmaxx]
    exact Nat.zero_le _

theorem floorClamped_natCast (n : Nat) : floorClamped (n : Rat) = n := by
  unfold floorClamped
  have hge : (n : Int) ≤ Rat.floor (n : Rat) := by
    rw [Rat.le_floor_iff]
    exact Rat.le_refl
  have hlt : Rat.floor (n : Rat) < (n : Int) + 1 := by
    rw [Rat.floor_lt_iff]
    have hcast : (((n : Int) + 1 : Int) : Rat) = (n : Rat) + 1 := by
      simp [Rat.intCast_add, Rat.intCast_natCast]
    rw [hcast]
    grind
  have hfloor : Rat.floor (n : Rat) = (n : Int) := by omega
  rw [hfloor]
  simp [Int.max_def]

theorem floorClamped_zero : floorClamped (0 : Rat) = 0 := by
  simpa using floorClamped_natCast 0

theorem questAdenaReward_zero_adena (rate : Rat) :
    questAdenaReward 0 rate = 0 := by
  unfold questAdenaReward
  have h0 : ((0 : Nat) : Rat) * rate = 0 := by grind
  rw [h0]
  exact floorClamped_zero

theorem questAdenaReward_zero_rate (adena : Nat) :
    questAdenaReward adena 0 = 0 := by
  unfold questAdenaReward
  have h0 : (adena : Rat) * 0 = 0 := by grind
  rw [h0]
  exact floorClamped_zero

theorem questAdenaReward_one_rate (adena : Nat) :
    questAdenaReward adena 1 = adena := by
  unfold questAdenaReward
  have h1 : (adena : Rat) * 1 = (adena : Rat) := by grind
  rw [h1]
  exact floorClamped_natCast adena

theorem questAdenaReward_of_integer_rate (adena k : Nat) :
    questAdenaReward adena (k : Rat) = adena * k := by
  unfold questAdenaReward
  have hcast : (adena : Rat) * (k : Rat) = ((adena * k : Nat) : Rat) := by
    rw [← Rat.natCast_mul adena k]
  rw [hcast]
  exact floorClamped_natCast (adena * k)

theorem questAdenaReward_bounds_of_nonneg_rate {adena : Nat} {rate : Rat}
    (hr : 0 ≤ rate) :
    ((questAdenaReward adena rate : Nat) : Rat) ≤ (adena : Rat) * rate ∧
      (adena : Rat) * rate < ((questAdenaReward adena rate : Nat) : Rat) + 1 := by
  unfold questAdenaReward
  have hx : 0 ≤ (adena : Rat) * rate :=
    Rat.mul_nonneg Rat.natCast_nonneg hr
  simpa using floorClamped_spec_of_nonneg hx

theorem questAdenaReward_mono_adena {a₁ a₂ : Nat} {rate : Rat}
    (ha : a₁ ≤ a₂) (hr : 0 ≤ rate) :
    questAdenaReward a₁ rate ≤ questAdenaReward a₂ rate := by
  unfold questAdenaReward
  apply floorClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_right (Rat.natCast_le_natCast.mpr ha) hr

theorem questAdenaReward_mono_rate {adena : Nat} {r₁ r₂ : Rat} (hr : r₁ ≤ r₂) :
    questAdenaReward adena r₁ ≤ questAdenaReward adena r₂ := by
  unfold questAdenaReward
  apply floorClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_left hr Rat.natCast_nonneg

theorem questAdenaEffectiveRate_override {preset rewardRate r : Rat} :
    questAdenaEffectiveRate preset rewardRate (some r) = preset * r := rfl

theorem questAdenaEffectiveRate_fallback {preset rewardRate : Rat} :
    questAdenaEffectiveRate preset rewardRate none = preset * rewardRate := rfl

end C4Spec.Proofs.Quest
