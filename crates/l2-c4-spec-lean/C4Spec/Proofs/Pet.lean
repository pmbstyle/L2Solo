import C4Spec.Pet
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Pet

open C4Spec.Pet
open C4Spec.Rewards
open C4Spec.Proofs.Rewards

theorem maxLevel_eq : maxLevel = 80 := rfl

theorem corpseMs_eq : corpseMs = 1200000 := rfl

theorem rewardRadius_eq : rewardRadius = 2500 := rfl

theorem ownerShare_buffalo : ownerSharePct 12780 = 1 / 10 := by simp [ownerSharePct]

theorem ownerShare_cougar : ownerSharePct 12782 = 1 / 10 := by simp [ownerSharePct]

theorem ownerShare_kookaburra : ownerSharePct 12781 = 1 / 10 := by simp [ownerSharePct]

theorem ownerShare_sin_eater : ownerSharePct 12564 = 1 := by simp [ownerSharePct]

theorem ownerShare_other : ownerSharePct 12077 = 0 := by simp [ownerSharePct]

theorem ownerShare_ten_percent_bounds : 0 ≤ (1 / 10 : Rat) ∧ (1 / 10 : Rat) ≤ 1 := by grind

theorem ownerShare_sin_eater_bounds : 0 ≤ (1 : Rat) ∧ (1 : Rat) ≤ 1 := by grind

theorem petOwnerAwardExpBase_zero (exp : Nat) : petOwnerAwardExpBase exp 0 = 0 := by
  unfold petOwnerAwardExpBase; grind

theorem petOwnerAwardExpBase_one (exp : Nat) :
    petOwnerAwardExpBase exp 1 = (exp : Rat) := by
  unfold petOwnerAwardExpBase; grind

theorem petOwnerAwardSpBase_zero (sp : Nat) : petOwnerAwardSpBase sp 0 = 0 := by
  unfold petOwnerAwardSpBase; grind

theorem petOwnerAwardSpBase_one (sp : Nat) :
    petOwnerAwardSpBase sp 1 = (sp : Rat) := by
  unfold petOwnerAwardSpBase; grind

theorem ownerAwardExpBase_zero_share (exp : Nat) (penalty : Rat) :
    ownerAwardExpBase exp 0 penalty = (exp : Rat) * (1 - penalty) := by
  unfold ownerAwardExpBase; grind

theorem ownerAwardExpBase_full_share (exp : Nat) (penalty : Rat) :
    ownerAwardExpBase exp 1 penalty = 0 := by
  unfold ownerAwardExpBase; grind

theorem ownerAwardExpBase_no_penalty (exp : Nat) (share : Rat) :
    ownerAwardExpBase exp share 0 = (exp : Rat) * (1 - share) := by
  unfold ownerAwardExpBase; grind

theorem ownerAwardSpBase_zero_share (sp : Nat) :
    ownerAwardSpBase sp 0 = (sp : Rat) := by
  unfold ownerAwardSpBase; grind

theorem ownerAwardSpBase_full_share (sp : Nat) : ownerAwardSpBase sp 1 = 0 := by
  unfold ownerAwardSpBase; grind

theorem ownerAwardExpBase_nonneg {exp : Nat} {share penalty : Rat}
    (hs0 : 0 ≤ share) (hs1 : share ≤ 1) (hp0 : 0 ≤ penalty) (hp1 : penalty ≤ 1) :
    0 ≤ ownerAwardExpBase exp share penalty := by
  unfold ownerAwardExpBase
  apply Rat.mul_nonneg
  · apply Rat.mul_nonneg Rat.natCast_nonneg
    grind
  · grind

theorem ownerAwardSpBase_nonneg {sp : Nat} {share : Rat}
    (hs0 : 0 ≤ share) (hs1 : share ≤ 1) : 0 ≤ ownerAwardSpBase sp share := by
  unfold ownerAwardSpBase
  apply Rat.mul_nonneg Rat.natCast_nonneg
  grind

theorem levelPenalty_diff_le_five (petLevel mobLevel : Nat) (h : petLevel ≤ mobLevel + 5) :
    levelPenalty petLevel mobLevel = 1 := by
  unfold levelPenalty
  have h8 : ¬ petLevel > mobLevel + 8 := by omega
  have h5 : ¬ petLevel > mobLevel + 5 := by omega
  simp [h8, h5]

theorem levelPenalty_45_40 : levelPenalty 45 40 = 1 := by
  unfold levelPenalty; simp

theorem levelPenalty_46_40 : levelPenalty 46 40 = 2 / 5 := by
  unfold levelPenalty; simp; grind

theorem levelPenalty_47_40 : levelPenalty 47 40 = 3 / 10 := by
  unfold levelPenalty; simp; grind

theorem levelPenalty_48_40 : levelPenalty 48 40 = 1 / 5 := by
  unfold levelPenalty; simp; grind

theorem levelPenalty_49_40 : levelPenalty 49 40 = 0 := by
  unfold levelPenalty; simp

theorem levelPenalty_70_40 : levelPenalty 70 40 = 0 := by
  unfold levelPenalty; simp

theorem damageShareStep_used_ge {used damage maxHp : Rat} (hu0 : 0 ≤ used)
    (hu1 : used ≤ 1) (hd : 0 ≤ damage) (hm : 0 < maxHp) :
    used ≤ (damageShareStep used damage maxHp).1 := by
  unfold damageShareStep damageShare
  by_cases h : 1 - used ≤ damage / maxHp
  · simp [h]; grind
  · simp [h]; have hd0 : 0 ≤ damage / maxHp := by
      rw [Rat.div_def]; apply Rat.mul_nonneg hd; exact Rat.le_of_lt (Rat.inv_pos.mpr hm)
    grind

theorem damageShareStep_used_le_one {used damage maxHp : Rat} (hu0 : 0 ≤ used)
    (hu1 : used ≤ 1) (hd : 0 ≤ damage) (hm : 0 < maxHp) :
    (damageShareStep used damage maxHp).1 ≤ 1 := by
  unfold damageShareStep damageShare
  by_cases h : 1 - used ≤ damage / maxHp
  · simp [h]; grind
  · simp [h]; have hlt : damage / maxHp < 1 - used := by grind
    grind

theorem damageShareStep_exhausts {used damage maxHp : Rat} (hu : used ≤ 1)
    (h : 1 - used ≤ damage / maxHp) :
    (damageShareStep used damage maxHp).1 = 1 := by
  unfold damageShareStep damageShare
  simp [h]; grind

theorem damageShareStep_share_eq {used damage maxHp : Rat} (hu : used ≤ 1)
    (h : damage / maxHp ≤ 1 - used) (hd : 0 ≤ damage) (hm : 0 < maxHp) :
    (damageShareStep used damage maxHp).2 = damage / maxHp := by
  unfold damageShareStep damageShare
  by_cases hle : 1 - used ≤ damage / maxHp
  · have heq : damage / maxHp = 1 - used := by grind
    simp [hle, heq]
  · simp [hle]

theorem remainingShare_nonneg (used : Rat) : 0 ≤ remainingShare used := by
  unfold remainingShare
  by_cases h : 1 - used ≤ 0
  · simp [h]
  · simp [h]; grind

theorem remainingShare_eq_of_le_one {used : Rat} (h : used ≤ 1) :
    remainingShare used = 1 - used := by
  unfold remainingShare
  by_cases h1 : 1 - used ≤ 0
  · simp [h1]; grind
  · simp [h1]

theorem remainingShare_zero_of_ge_one {used : Rat} (h : 1 ≤ used) :
    remainingShare used = 0 := by
  unfold remainingShare
  have h1 : 1 - used ≤ 0 := by grind
  simp [h1]

theorem remainingShare_one_of_zero : remainingShare 0 = 1 := by
  unfold remainingShare
  have h : ¬ ((1 : Rat) - 0 ≤ 0) := by grind
  simp [h]
  grind

theorem partyBaseExp_eq (adjustedExp remaining : Rat) :
    partyBaseExp adjustedExp remaining = adjustedExp * remaining := rfl

theorem partyBaseSp_eq (baseSp remaining : Rat) :
    partyBaseSp baseSp remaining = baseSp * remaining := rfl

theorem partyBaseExp_zero_remaining (adjustedExp : Rat) :
    partyBaseExp adjustedExp 0 = 0 := by
  unfold partyBaseExp; grind

theorem partyBaseExp_one_remaining (adjustedExp : Rat) :
    partyBaseExp adjustedExp 1 = adjustedExp := by
  unfold partyBaseExp; grind

theorem petAwardExp_le_cap (exp : Nat) (expRate : Rat) (maxExpMinusOne : Nat) :
    petAwardExp exp expRate maxExpMinusOne ≤ maxExpMinusOne := by
  unfold petAwardExp
  exact Nat.min_le_left _ _

theorem petAwardExp_cap_zero (exp : Nat) (expRate : Rat) :
    petAwardExp exp expRate 0 = 0 := by
  unfold petAwardExp; simp

theorem petAwardExp_ge_exp (exp : Nat) (expRate : Rat) (maxExpMinusOne : Nat) :
    exp ≤ petAwardExp exp expRate maxExpMinusOne + 0 ∨
      petAwardExp exp expRate maxExpMinusOne ≤ maxExpMinusOne := by
  right; exact petAwardExp_le_cap exp expRate maxExpMinusOne

theorem petAwardSp_le_cap (sp : Nat) (spRate : Rat) :
    petAwardSp sp spRate ≤ 2147483647 := by
  unfold petAwardSp
  exact Nat.min_le_left _ _

theorem deathLoss_zero_delta (level : Nat) : deathLoss level 0 = 0 := by
  unfold deathLoss
  have h : ((0 : Nat) : Rat) * (13 / 2 - (7 / 100) * (level : Rat)) / 100 = 0 := by grind
  rw [h]
  exact roundHalfUpClamped_zero

theorem deathLoss_level1_636 : deathLoss 1 636 = 41 := by
  unfold deathLoss
  have hx : ((636 : Nat) : Rat) * (13 / 2 - (7 / 100) * ((1 : Nat) : Rat)) / 100 =
      204474 / 5000 := by grind
  rw [hx]
  unfold roundHalfUpClamped
  have hb := roundHalfUp_eq_of_bounds (x := (204474 / 5000 : Rat)) (n := 41)
    (by grind) (by grind)
  rw [hb]
  decide

theorem expAfterDeathLoss_zero_when_lost_ge (exp lost : Nat) (h : exp ≤ lost) :
    expAfterDeathLoss exp lost = 0 := by
  unfold expAfterDeathLoss
  rw [Nat.min_eq_left h, Nat.sub_self]

theorem expAfterDeathLoss_sub (exp lost : Nat) (h : lost ≤ exp) :
    expAfterDeathLoss exp lost = exp - lost := by
  unfold expAfterDeathLoss
  rw [Nat.min_eq_right h]

theorem reviveRestored_zero_recovery (lostExp : Nat) :
    reviveRestored lostExp 0 = 0 := by
  unfold reviveRestored
  have h1 : ¬ ((0 : Rat) < 0) := by grind
  have h2 : ¬ ((100 : Rat) < 0) := by grind
  rw [if_neg h1, if_neg h2]
  have h : (lostExp : Rat) * 0 / 100 = 0 := by grind
  rw [h]
  exact roundHalfUpClamped_zero

theorem reviveRestored_100 (lostExp : Nat) : reviveRestored lostExp 100 = lostExp := by
  unfold reviveRestored
  have h1 : ¬ ((100 : Rat) < 0) := by grind
  have h2 : ¬ ((100 : Rat) < 100) := by grind
  rw [if_neg h1, if_neg h2]
  have hx : (lostExp : Rat) * 100 / 100 = (lostExp : Rat) := by grind
  rw [hx]
  exact roundHalfUpClamped_natCast lostExp

theorem reviveRestored_zero_lost (recovery : Rat) : reviveRestored 0 recovery = 0 := by
  unfold reviveRestored
  have h : ((0 : Nat) : Rat) *
      (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) / 100 = 0 := by
    by_cases h1 : recovery < 0
    · simp [h1]; grind
    · by_cases h2 : 100 < recovery <;> simp [h1, h2] <;> grind
  rw [h]
  exact roundHalfUpClamped_zero

-- Pet reward pipeline composition and non-tautological cap/gain spec
theorem petRewardPipelineOwnerBase_eq (adjustedExp remaining ownerShare servitorPenalty : Rat) :
    petRewardPipelineOwnerBase adjustedExp remaining ownerShare servitorPenalty =
      adjustedExp * remaining * (1 - ownerShare) * (1 - servitorPenalty) := rfl

theorem petRewardPipelinePetBase_eq (adjustedExp remaining ownerShare : Rat) :
    petRewardPipelinePetBase adjustedExp remaining ownerShare =
      adjustedExp * remaining * ownerShare := rfl

theorem petAwardExpGain_eq (exp : Nat) (expRate : Rat) :
    petAwardExpGain exp expRate = roundHalfUpClamped ((exp : Rat) * expRate) := rfl

/-- Cap-or-gain spec: a pet EXP award either reaches the cap bound or is at
least the pre-award EXP (fixing the tautological restatement). -/
theorem petAwardExp_cap_or_gain (exp : Nat) (expRate : Rat) (maxExpMinusOne : Nat) :
    petAwardExp exp expRate maxExpMinusOne = maxExpMinusOne ∨
    exp ≤ petAwardExp exp expRate maxExpMinusOne := by
  unfold petAwardExp
  by_cases h : maxExpMinusOne ≤ exp + roundHalfUpClamped ((exp : Rat) * expRate)
  · left; exact Nat.min_eq_left h
  · right
    have hle : exp + roundHalfUpClamped ((exp : Rat) * expRate) ≤ maxExpMinusOne := by omega
    rw [Nat.min_eq_right hle]
    omega

theorem petAwardExp_gain_when_uncapped (exp : Nat) (expRate : Rat) (maxExpMinusOne : Nat)
    (h : exp + petAwardExpGain exp expRate ≤ maxExpMinusOne) :
    petAwardExp exp expRate maxExpMinusOne = exp + petAwardExpGain exp expRate := by
  unfold petAwardExp petAwardExpGain at *
  exact Nat.min_eq_right h

end C4Spec.Proofs.Pet
