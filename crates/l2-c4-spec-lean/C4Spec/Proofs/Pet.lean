import C4Spec.Pet
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Party
import C4Spec.ExpMul

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Pet

open C4Spec.Pet
open C4Spec.Rewards
open C4Spec.Proofs.Rewards
open C4Spec.Proofs.Party

theorem maxLevel_eq : maxLevel = 80 := rfl

theorem corpseMs_eq : corpseMs = 1200000 := rfl

theorem rewardRadius_eq : rewardRadius = 2500 := rfl

theorem getExpType_buffalo_l1 : getExpTypePct 12780 1 = some 70 := by simp [getExpTypePct]

theorem getExpType_buffalo_l19 : getExpTypePct 12780 19 = some 70 := by simp [getExpTypePct]

theorem getExpType_buffalo_l20 : getExpTypePct 12780 20 = some 90 := by simp [getExpTypePct]

theorem getExpType_buffalo_l80 : getExpTypePct 12780 80 = some 90 := by simp [getExpTypePct]

theorem getExpType_cougar_l1 : getExpTypePct 12782 1 = some 70 := by simp [getExpTypePct]

theorem getExpType_kookaburra_l20 : getExpTypePct 12781 20 = some 90 := by simp [getExpTypePct]

theorem getExpType_sin_eater : getExpTypePct 12564 1 = some 0 := by simp [getExpTypePct]

theorem getExpType_normal : getExpTypePct 12077 1 = none := by simp [getExpTypePct]

theorem ownerShare_buffalo_l1 : ownerSharePct 12780 1 = 7 / 10 := by simp [ownerSharePct, getExpTypePct]; grind

theorem ownerShare_buffalo_l20 : ownerSharePct 12780 20 = 9 / 10 := by simp [ownerSharePct, getExpTypePct]; grind

theorem ownerShare_cougar_l1 : ownerSharePct 12782 1 = 7 / 10 := by simp [ownerSharePct, getExpTypePct]; grind

theorem ownerShare_kookaburra_l20 : ownerSharePct 12781 20 = 9 / 10 := by simp [ownerSharePct, getExpTypePct]; grind

theorem ownerShare_sin_eater : ownerSharePct 12564 1 = 0 := by simp [ownerSharePct, getExpTypePct]; grind

theorem ownerShare_normal_solo : ownerSharePct 12077 1 = 1 := by simp [ownerSharePct, getExpTypePct]

theorem petShare_buffalo_l1 : petSharePct 12780 1 = 3 / 10 := by simp [petSharePct, ownerSharePct, getExpTypePct]; grind

theorem petShare_sin_eater : petSharePct 12564 40 = 1 := by simp [petSharePct, ownerSharePct, getExpTypePct]; grind

theorem petShare_normal_solo : petSharePct 12077 40 = 0 := by simp [petSharePct, ownerSharePct, getExpTypePct]; grind

theorem partyOwnerShare_baby : partyOwnerShare (some 90) 0 100 = 9 / 10 := by
  unfold partyOwnerShare; simp; grind

theorem partyOwnerShare_normal : partyOwnerShare none 25 100 = 3 / 4 := by
  unfold partyOwnerShare; simp; grind

theorem partyOwnerShare_normal_cap : partyOwnerShare none 300 100 = 0 := by
  unfold partyOwnerShare; simp; grind

theorem ownerShare_bounds_known : 0 ≤ ownerSharePct 12780 1 ∧ ownerSharePct 12780 1 ≤ 1 ∧
    0 ≤ petSharePct 12780 1 ∧ petSharePct 12780 1 ≤ 1 := by
  simp [ownerSharePct, getExpTypePct, petSharePct]; grind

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
    ownerAwardExpBase exp 0 penalty = 0 := by
  unfold ownerAwardExpBase; grind

theorem ownerAwardExpBase_full_share (exp : Nat) (penalty : Rat) :
    ownerAwardExpBase exp 1 penalty = (exp : Rat) * (1 - penalty) := by
  unfold ownerAwardExpBase; grind

theorem ownerAwardExpBase_no_penalty (exp : Nat) (share : Rat) :
    ownerAwardExpBase exp share 0 = (exp : Rat) * share := by
  unfold ownerAwardExpBase; grind

theorem ownerAwardSpBase_zero_share (sp : Nat) :
    ownerAwardSpBase sp 0 = 0 := by
  unfold ownerAwardSpBase; grind

theorem ownerAwardSpBase_full_share (sp : Nat) : ownerAwardSpBase sp 1 = (sp : Rat) := by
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
  unfold deathLoss; simp

theorem doubledDeathPercentBps_level1 : doubledDeathPercentBps 1 = 2000 := by decide

theorem doubledDeathPercentBps_level49 : doubledDeathPercentBps 49 = 800 := by decide

theorem doubledDeathPercentBps_level50 : doubledDeathPercentBps 50 = 800 := by decide

theorem deathLoss_level1_636 : deathLoss 1 636 = 127 := by decide

theorem deathLoss_level2_950 : deathLoss 2 950 = 187 := by decide

theorem deathLoss_level49_1000 : deathLoss 49 1000 = 80 := by decide

theorem deathLoss_quarter_level1_636 : deathLossQuartered 1 636 = 31 := by decide

theorem deathLossForZone_peace : deathLossForZone 1 636 true false false = 0 := by decide

theorem deathLossForZone_pvp : deathLossForZone 1 636 false true false = 31 := by decide

theorem deathLossForZone_pvp_safe : deathLossForZone 1 636 false true true = 0 := by decide

theorem deathLossForZone_normal : deathLossForZone 1 636 false false false = 127 := by decide

theorem reviveRestored_200 : reviveRestored 100 200 = 100 := by
  unfold reviveRestored
  have h1 : ¬ ((200 : Rat) < 0) := by grind
  have h2 : (100 : Rat) < 200 := by grind
  rw [if_neg h1, if_pos h2]
  have hx : ((100 : Nat) : Rat) * 100 / 100 = (100 : Rat) := by grind
  rw [hx]
  exact roundHalfUpClamped_natCast 100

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

/-- Any recovery at or above 100 clamps to 100% and restores the full lost EXP
(the C4 2179 effect param 200 shares this full-restore clamp). -/
theorem reviveRestored_of_ge_hundred (lostExp : Nat) {recovery : Rat}
    (h : 100 ≤ recovery) : reviveRestored lostExp recovery = lostExp := by
  unfold reviveRestored
  have h1 : ¬ (recovery < 0) := by grind
  have hclamp : (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) = 100 := by
    rw [if_neg h1]
    by_cases hgt : 100 < recovery
    · rw [if_pos hgt]
    · rw [if_neg hgt]; grind
  rw [hclamp]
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

theorem reviveRestored_le_lost (lostExp : Nat) (recovery : Rat) :
    reviveRestored lostExp recovery ≤ lostExp := by
  unfold reviveRestored
  have hnn : (0 : Rat) ≤ (lostExp : Rat) := by exact_mod_cast Nat.zero_le lostExp
  have hcle : (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) ≤ 100 := by
    by_cases h1 : recovery < 0
    · simp [h1]; grind
    · by_cases h2 : 100 < recovery
      · simp [h1, h2]
      · simp [h1, h2]; grind
  have hmul : (lostExp : Rat) * (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) ≤
      (lostExp : Rat) * 100 :=
    Rat.mul_le_mul_of_nonneg_left hcle hnn
  have h1 := Rat.mul_le_mul_of_nonneg_right hmul (by grind : (0 : Rat) ≤ 1 / 100)
  have hdiv : (lostExp : Rat) * (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) / 100 ≤
      (lostExp : Rat) := by
    calc
      (lostExp : Rat) * (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) / 100 =
          (lostExp : Rat) * (if recovery < 0 then (0 : Rat) else if 100 < recovery then 100 else recovery) * (1 / 100) := by grind
      _ ≤ (lostExp : Rat) * 100 * (1 / 100) := h1
      _ = (lostExp : Rat) := by grind
  have hmono := roundHalfUpClamped_monotone hdiv
  rw [roundHalfUpClamped_natCast] at hmono
  exact hmono

-- Pet reward pipeline composition and non-tautological cap/gain spec
theorem petRewardPipelineOwnerBase_eq (adjustedExp remaining ownerShare servitorPenalty : Rat) :
    petRewardPipelineOwnerBase adjustedExp remaining ownerShare servitorPenalty =
      adjustedExp * remaining * ownerShare * (1 - servitorPenalty) := rfl

theorem petRewardPipelinePetBase_eq (adjustedExp remaining petShare : Rat) :
    petRewardPipelinePetBase adjustedExp remaining petShare =
      adjustedExp * remaining * petShare := rfl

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

/-- D-07 pet fixed-split parity: the owner's SP award takes the shared EXP/EXPSP
expMul (100 at 22% Expertise penalty -> 22). -/
theorem petOwnerAward_sp_applies_expMul :
    (C4Spec.ExpMul.petOwnerAward 100 100 1 1 1 (22 / 100)).2 = 22 := by
  unfold C4Spec.ExpMul.petOwnerAward C4Spec.ExpMul.petOwnerSp C4Spec.ExpMul.petTrunc
  have h : ((100 : Nat) : Rat) * 1 * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact truncRat_natCast 22

/-- D-07 pet fixed-split parity: the pet-side SP award takes the shared EXP/EXPSP
expMul as well. -/
theorem petShareAward_sp_applies_expMul :
    (C4Spec.ExpMul.petShareAward 100 100 1 1 1 (22 / 100)).2 = 22 := by
  unfold C4Spec.ExpMul.petShareAward C4Spec.ExpMul.petShareSp C4Spec.ExpMul.petTrunc
  have h : ((100 : Nat) : Rat) * 1 * 1 * (22 / 100) = ((22 : Nat) : Rat) := by grind
  rw [h]
  exact truncRat_natCast 22

/-! ## Goal v13 ineligible-pet reward edges -/

theorem petRewardEligible_of {s : PetRewardState} (h1 : s.isCurrentPet = true)
    (h2 : s.alive = true) (h3 : s.evolving = false) (h4 : s.expired = false)
    (h5 : s.ownerMounted = false) : petRewardEligible s := ⟨h1, h2, h3, h4, h5⟩

theorem petRewardEligible_dead_false {s : PetRewardState} (h : s.alive = false) :
    ¬ petRewardEligible s := by intro hs; unfold petRewardEligible at hs; rw [h] at hs; exact Bool.false_ne_true hs.2.1

theorem petRewardEligible_expired_false {s : PetRewardState} (h : s.expired = true) :
    ¬ petRewardEligible s := by intro hs; unfold petRewardEligible at hs; rw [h] at hs; cases hs.2.2.2.1

theorem petRewardEligible_ownerMounted_false {s : PetRewardState}
    (h : s.ownerMounted = true) : ¬ petRewardEligible s := by
  intro hs; unfold petRewardEligible at hs; rw [h] at hs; cases hs.2.2.2.2

theorem petRewardEligible_not_current {s : PetRewardState} (h : s.isCurrentPet = false) :
    ¬ petRewardEligible s := by intro hs; unfold petRewardEligible at hs; rw [h] at hs; exact Bool.false_ne_true hs.1

theorem fixedSplitOwnerAward_eligible_independent (exp : Nat) (ownerShare servitorPenalty : Rat) :
    fixedSplitOwnerAward exp ownerShare servitorPenalty true =
      fixedSplitOwnerAward exp ownerShare servitorPenalty false := rfl

theorem petAwardIfEligible_false (petBase : Rat) : petAwardIfEligible false petBase = 0 := rfl

theorem petAwardIfEligible_true (petBase : Rat) : petAwardIfEligible true petBase = petBase := rfl

end C4Spec.Proofs.Pet
