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

end C4Spec.Proofs.Quest
