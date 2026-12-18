import C4Spec.ExpMul
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Party

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.ExpMul

open C4Spec.ExpMul
open C4Spec.Rewards
open C4Spec.Proofs.Rewards
open C4Spec.Proofs.Party

theorem killSp_expertise_penalty_100 :
    killSp 100 1 (22 / 100) = 22 := by
  unfold killSp
  have h : ((100 : Nat) : Rat) * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact roundHalfUpClamped_natCast 22

theorem questSp_expertise_penalty_100 :
    questSp 100 1 (22 / 100) = 22 := by
  unfold questSp
  have h : ((100 : Nat) : Rat) * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact roundHalfUpClamped_natCast 22

theorem killPipeline_sp_applies_expMul :
    (killPipeline 100 100 1 1 (22 / 100)).2 = 22 :=
  killSp_expertise_penalty_100

theorem questPipeline_sp_applies_expMul :
    (questPipeline 100 100 1 1 (22 / 100)).2 = 22 :=
  questSp_expertise_penalty_100

theorem killExp_zero_share (expRate expMul : Rat) : killExp 0 expRate expMul = 0 := by
  unfold killExp
  have h0 : ((0 : Nat) : Rat) * expRate * expMul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem killSp_zero_share (spRate expMul : Rat) : killSp 0 spRate expMul = 0 := by
  unfold killSp
  have h0 : ((0 : Nat) : Rat) * spRate * expMul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem questExp_zero_step (questExpRate expMul : Rat) :
    questExp 0 questExpRate expMul = 0 := by
  unfold questExp
  have h0 : (((0 : Nat) : Rat) * questExpRate) * expMul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem questSp_zero_step (questSpRate expMul : Rat) :
    questSp 0 questSpRate expMul = 0 := by
  unfold questSp
  have h0 : (((0 : Nat) : Rat) * questSpRate) * expMul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem killExp_zero_mul (shareExp : Nat) (expRate : Rat) :
    killExp shareExp expRate 0 = 0 := by
  unfold killExp
  have h0 : (shareExp : Rat) * expRate * 0 = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem killSp_zero_mul (shareSp : Nat) (spRate : Rat) :
    killSp shareSp spRate 0 = 0 := by
  unfold killSp
  have h0 : (shareSp : Rat) * spRate * 0 = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem killSp_zero_rate (shareSp : Nat) (expMul : Rat) : killSp shareSp 0 expMul = 0 := by
  unfold killSp
  have h0 : (shareSp : Rat) * 0 * expMul = 0 := by grind
  rw [h0]
  exact roundHalfUpClamped_zero

theorem killExp_one_mul (shareExp : Nat) (expRate : Rat) :
    killExp shareExp expRate 1 = killSp shareExp expRate 1 := rfl

theorem questExp_one_mul (stepExp : Nat) (questExpRate : Rat) :
    questExp stepExp questExpRate 1 = questSp stepExp questExpRate 1 := rfl

theorem killExp_mono_mul {m₁ m₂ : Rat} (h : m₁ ≤ m₂) (shareExp : Nat) {expRate : Rat}
    (hr : 0 ≤ expRate) : killExp shareExp expRate m₁ ≤ killExp shareExp expRate m₂ := by
  unfold killExp
  apply roundHalfUpClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_left h (Rat.mul_nonneg Rat.natCast_nonneg hr)

theorem killSp_mono_mul {m₁ m₂ : Rat} (h : m₁ ≤ m₂) (shareSp : Nat) {spRate : Rat}
    (hr : 0 ≤ spRate) : killSp shareSp spRate m₁ ≤ killSp shareSp spRate m₂ := by
  unfold killSp
  apply roundHalfUpClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_left h (Rat.mul_nonneg Rat.natCast_nonneg hr)

theorem killSp_one_mul (shareSp : Nat) (spRate : Rat) :
    killSp shareSp spRate 1 = roundHalfUpClamped ((shareSp : Rat) * spRate) := by
  unfold killSp
  have h : (shareSp : Rat) * spRate * 1 = (shareSp : Rat) * spRate := by grind
  rw [h]

theorem killExp_expertise_penalty (shareExp : Nat) (expRate : Rat) :
    killExp shareExp expRate (22 / 100) =
      roundHalfUpClamped ((shareExp : Rat) * expRate * (22 / 100)) := rfl

theorem killExp_expertise_penalty_100 : killExp 100 1 (22 / 100) = 22 := by
  unfold killExp
  have h : ((100 : Nat) : Rat) * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact roundHalfUpClamped_natCast 22

theorem killExp_half_tie_rounds_up :
    killExp 5 1 (1 / 10) = 1 := by
  unfold killExp
  have h : ((5 : Nat) : Rat) * 1 * (1 / 10) = (1 / 2 : Rat) := by grind
  rw [h]
  have hr : roundHalfUpClamped (1 / 2) = 1 := by
    unfold roundHalfUpClamped
    rw [roundHalfUp_eq_of_bounds (n := 1) (by grind) (by grind)]
    decide
  exact hr

theorem questExp_expertise_penalty_100 (questExpRate : Rat) :
    questExp 100 questExpRate (22 / 100) =
      roundHalfUpClamped ((100 : Rat) * questExpRate * (22 / 100)) := by
  unfold questExp
  have h : ((100 : Nat) : Rat) * questExpRate * (22 / 100) =
      (100 : Rat) * questExpRate * (22 / 100) := by grind
  rw [← h]

theorem petOwnerExp_expertise_penalty_100 : petOwnerExp 100 1 1 (22 / 100) = 22 := by
  unfold petOwnerExp petTrunc
  have h : ((100 : Nat) : Rat) * 1 * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact truncRat_natCast 22

theorem petOwnerSp_expertise_penalty_100 : petOwnerSp 100 1 1 (22 / 100) = 22 := by
  unfold petOwnerSp petTrunc
  have h : ((100 : Nat) : Rat) * 1 * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact truncRat_natCast 22

theorem petShareExp_expertise_penalty_100 : petShareExp 100 1 1 (22 / 100) = 22 := by
  unfold petShareExp petTrunc
  have h : ((100 : Nat) : Rat) * 1 * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact truncRat_natCast 22

theorem petShareSp_expertise_penalty_100 : petShareSp 100 1 1 (22 / 100) = 22 := by
  unfold petShareSp petTrunc
  have h : ((100 : Nat) : Rat) * 1 * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact truncRat_natCast 22

theorem petOwnerAward_sp_applies_expMul :
    (petOwnerAward 100 100 1 1 1 (22 / 100)).2 = 22 :=
  petOwnerSp_expertise_penalty_100

theorem petShareAward_sp_applies_expMul :
    (petShareAward 100 100 1 1 1 (22 / 100)).2 = 22 :=
  petShareSp_expertise_penalty_100

theorem petOwnerSp_zero_mul (sp : Nat) (ownerShare spRate : Rat) :
    petOwnerSp sp ownerShare spRate 0 = 0 := by
  unfold petOwnerSp petTrunc
  have h0 : (sp : Rat) * ownerShare * spRate * 0 = 0 := by grind
  rw [h0]
  exact truncRat_zero

theorem petShareSp_zero_mul (sp : Nat) (petShare spRate : Rat) :
    petShareSp sp petShare spRate 0 = 0 := by
  unfold petShareSp petTrunc
  have h0 : (sp : Rat) * petShare * spRate * 0 = 0 := by grind
  rw [h0]
  exact truncRat_zero

theorem petOwnerSp_mono_mul {m₁ m₂ : Rat} (h : m₁ ≤ m₂) (sp : Nat) {ownerShare spRate : Rat}
    (ho : 0 ≤ ownerShare) (hr : 0 ≤ spRate) :
    petOwnerSp sp ownerShare spRate m₁ ≤ petOwnerSp sp ownerShare spRate m₂ := by
  unfold petOwnerSp petTrunc C4Spec.Party.truncRat
  apply Int.toNat_le_toNat
  apply Rat.floor_monotone
  exact Rat.mul_le_mul_of_nonneg_left h (Rat.mul_nonneg (Rat.mul_nonneg Rat.natCast_nonneg ho) hr)

theorem petShareSp_mono_mul {m₁ m₂ : Rat} (h : m₁ ≤ m₂) (sp : Nat) {petShare spRate : Rat}
    (ho : 0 ≤ petShare) (hr : 0 ≤ spRate) :
    petShareSp sp petShare spRate m₁ ≤ petShareSp sp petShare spRate m₂ := by
  unfold petShareSp petTrunc C4Spec.Party.truncRat
  apply Int.toNat_le_toNat
  apply Rat.floor_monotone
  exact Rat.mul_le_mul_of_nonneg_left h (Rat.mul_nonneg (Rat.mul_nonneg Rat.natCast_nonneg ho) hr)

end C4Spec.Proofs.ExpMul
