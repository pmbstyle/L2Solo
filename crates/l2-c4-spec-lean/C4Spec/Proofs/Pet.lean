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

/-! ## General pet share, level-penalty and death-penalty characterizations (Goal v14 second wave) -/

theorem rat_div10_nonneg (a : Nat) : 0 ≤ (a : Rat) / 10 := by
  rw [Rat.div_def]
  exact Rat.mul_nonneg (Rat.natCast_nonneg (a := a))
    (Rat.le_of_lt (Rat.inv_pos.mpr (by decide : (0 : Rat) < 10)))

theorem rat_div10_mono {a b : Nat} (h : a ≤ b) :
    (a : Rat) / 10 ≤ (b : Rat) / 10 := by
  rw [Rat.div_def, Rat.div_def]
  exact Rat.mul_le_mul_of_nonneg_right (Rat.natCast_le_natCast.mpr h)
    (Rat.le_of_lt (Rat.inv_pos.mpr (by decide : (0 : Rat) < 10)))

theorem rat_div10_pos {a : Nat} (h : 0 < a) : 0 < (a : Rat) / 10 := by
  rw [Rat.div_def]
  exact Rat.mul_pos (Rat.natCast_pos.mpr h)
    (Rat.inv_pos.mpr (by decide : (0 : Rat) < 10))

theorem rat_div100_nonneg (a : Nat) : 0 ≤ (a : Rat) / 100 := by
  rw [Rat.div_def]
  exact Rat.mul_nonneg (Rat.natCast_nonneg (a := a))
    (Rat.le_of_lt (Rat.inv_pos.mpr (by decide : (0 : Rat) < 100)))

theorem rat_div100_le_one {p : Nat} (h : p ≤ 100) : (p : Rat) / 100 ≤ 1 := by
  rw [Rat.div_def]
  have hm : (p : Rat) ≤ 100 := Rat.natCast_le_natCast.mpr h
  have hle := Rat.mul_le_mul_of_nonneg_right hm
    (Rat.le_of_lt (Rat.inv_pos.mpr (by decide : (0 : Rat) < 100)))
  have hc : (100 : Rat) * 100⁻¹ = 1 := Rat.mul_inv_cancel 100 (by decide)
  rw [hc] at hle
  exact hle

theorem rat_div_nonneg_of_pos {a b : Rat} (ha : 0 < a) (hb : 0 ≤ b) : 0 ≤ b / a := by
  rw [Rat.div_def]
  exact Rat.mul_nonneg hb (Rat.le_of_lt (Rat.inv_pos.mpr ha))

theorem rat_one_le_div_of_le {a b : Rat} (ha : 0 < a) (h : a ≤ b) : 1 ≤ b / a := by
  rw [Rat.div_def]
  have hm := Rat.mul_le_mul_of_nonneg_right h (Rat.le_of_lt (Rat.inv_pos.mpr ha))
  rw [Rat.mul_inv_cancel a (by grind : a ≠ 0)] at hm
  exact hm

theorem rat_div_le_one_of_le {a b : Rat} (ha : 0 < a) (h : b ≤ a) : b / a ≤ 1 := by
  rw [Rat.div_def]
  have hm := Rat.mul_le_mul_of_nonneg_right h (Rat.le_of_lt (Rat.inv_pos.mpr ha))
  rw [Rat.mul_inv_cancel a (by grind : a ≠ 0)] at hm
  exact hm

theorem getExpTypePct_eq_some_iff (npcId level p : Nat) :
    getExpTypePct npcId level = some p ↔
      (npcId = 12564 ∧ p = 0) ∨
        ((npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781) ∧
          ((level ≤ 19 ∧ p = 70) ∨ (¬ level ≤ 19 ∧ p = 90))) := by
  unfold getExpTypePct
  by_cases h1 : npcId = 12564
  · subst h1; simp [eq_comm]
  · by_cases h2 : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781
    · rw [if_neg h1, if_pos h2]
      by_cases h3 : level ≤ 19 <;> simp [h1, h2, h3, eq_comm]
    · rw [if_neg h1, if_neg h2]
      simp [h1, h2]

theorem getExpTypePct_eq_none_iff (npcId level : Nat) :
    getExpTypePct npcId level = none ↔
      npcId ≠ 12564 ∧ npcId ≠ 12780 ∧ npcId ≠ 12782 ∧ npcId ≠ 12781 := by
  unfold getExpTypePct
  by_cases h1 : npcId = 12564
  · subst h1; simp
  · by_cases h2 : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781
    · rw [if_neg h1, if_pos h2]
      constructor
      · intro h; cases h
      · intro h
        exfalso
        rcases h with ⟨_, h2a, h2b, h2c⟩
        rcases h2 with h | h | h
        · exact h2a h
        · exact h2b h
        · exact h2c h
    · rw [if_neg h1, if_neg h2]
      constructor
      · intro _
        refine ⟨h1, ?_, ?_, ?_⟩
        · intro h; exact h2 (Or.inl h)
        · intro h; exact h2 (Or.inr (Or.inl h))
        · intro h; exact h2 (Or.inr (Or.inr h))
      · intro _; rfl

theorem getExpTypePct_sin_eater (level : Nat) : getExpTypePct 12564 level = some 0 := by
  unfold getExpTypePct; simp

theorem getExpTypePct_baby (npcId level : Nat)
    (h : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781) :
    getExpTypePct npcId level = some (if level ≤ 19 then 70 else 90) := by
  unfold getExpTypePct
  have h1 : npcId ≠ 12564 := by rcases h with rfl | rfl | rfl <;> decide
  rw [if_neg h1, if_pos h]

theorem getExpTypePct_baby_low {npcId level : Nat}
    (h : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781) (hl : level ≤ 19) :
    getExpTypePct npcId level = some 70 := by
  rw [getExpTypePct_baby npcId level h]; simp [hl]

theorem getExpTypePct_baby_high {npcId level : Nat}
    (h : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781) (hl : 20 ≤ level) :
    getExpTypePct npcId level = some 90 := by
  rw [getExpTypePct_baby npcId level h]
  have hl' : ¬ level ≤ 19 := by omega
  simp [hl']

theorem getExpTypePct_values {npcId level p : Nat}
    (h : getExpTypePct npcId level = some p) : p = 0 ∨ p = 70 ∨ p = 90 := by
  rcases (getExpTypePct_eq_some_iff npcId level p).mp h with hcase | hcase
  · left; exact hcase.2
  · rcases hcase.2 with hlow | hhigh
    · right; left; exact hlow.2
    · right; right; exact hhigh.2

theorem ownerSharePct_eq_of_some {npcId level p : Nat}
    (h : getExpTypePct npcId level = some p) : ownerSharePct npcId level = (p : Rat) / 100 := by
  unfold ownerSharePct; rw [h]

theorem ownerSharePct_eq_one_iff (npcId level : Nat) :
    ownerSharePct npcId level = 1 ↔ getExpTypePct npcId level = none := by
  constructor
  · intro h
    cases hg : getExpTypePct npcId level with
    | none => rfl
    | some p =>
        rw [ownerSharePct_eq_of_some hg] at h
        rcases getExpTypePct_values hg with hp | hp | hp <;> subst hp <;>
          exact absurd h (by grind)
  · intro hg
    unfold ownerSharePct; rw [hg]

theorem ownerSharePct_eq_zero_iff (npcId level : Nat) :
    ownerSharePct npcId level = 0 ↔ npcId = 12564 := by
  constructor
  · intro h
    cases hg : getExpTypePct npcId level with
    | none =>
        unfold ownerSharePct at h; rw [hg] at h; exact absurd h (by decide)
    | some p =>
        rw [ownerSharePct_eq_of_some hg] at h
        rcases (getExpTypePct_eq_some_iff npcId level p).mp hg with hcase | hcase
        · exact hcase.1
        · rcases hcase.2 with hlow | hhigh
          · rw [hlow.2] at h; exact absurd h (by grind)
          · rw [hhigh.2] at h; exact absurd h (by grind)
  · intro hn
    subst hn
    unfold ownerSharePct getExpTypePct
    simp [Rat.div_def]

theorem ownerSharePct_baby {npcId level : Nat}
    (h : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781) :
    ownerSharePct npcId level = if level ≤ 19 then 7 / 10 else 9 / 10 := by
  unfold ownerSharePct
  rw [getExpTypePct_baby npcId level h]
  by_cases hl : level ≤ 19 <;> simp [hl] <;> grind

theorem ownerSharePct_bounds (npcId level : Nat) :
    0 ≤ ownerSharePct npcId level ∧ ownerSharePct npcId level ≤ 1 := by
  cases hg : getExpTypePct npcId level with
  | none =>
      unfold ownerSharePct; rw [hg]
      constructor <;> decide
  | some p =>
      rw [ownerSharePct_eq_of_some hg]
      rcases getExpTypePct_values hg with hp | hp | hp <;> subst hp <;>
        constructor <;> grind

theorem petSharePct_eq_one_sub (npcId level : Nat) :
    petSharePct npcId level = 1 - ownerSharePct npcId level := rfl

theorem petSharePct_baby {npcId level : Nat}
    (h : npcId = 12780 ∨ npcId = 12782 ∨ npcId = 12781) :
    petSharePct npcId level = if level ≤ 19 then 3 / 10 else 1 / 10 := by
  unfold petSharePct
  rw [ownerSharePct_baby h]
  by_cases hl : level ≤ 19 <;> simp [hl] <;> grind

theorem petSharePct_eq_zero_iff (npcId level : Nat) :
    petSharePct npcId level = 0 ↔ getExpTypePct npcId level = none := by
  unfold petSharePct
  constructor
  · intro h
    apply (ownerSharePct_eq_one_iff npcId level).mp
    grind
  · intro hg
    rw [(ownerSharePct_eq_one_iff npcId level).mpr hg]
    grind

theorem petSharePct_eq_one_iff (npcId level : Nat) :
    petSharePct npcId level = 1 ↔ npcId = 12564 := by
  unfold petSharePct
  constructor
  · intro h
    apply (ownerSharePct_eq_zero_iff npcId level).mp
    grind
  · intro hn
    rw [(ownerSharePct_eq_zero_iff npcId level).mpr hn]
    grind

theorem petSharePct_bounds (npcId level : Nat) :
    0 ≤ petSharePct npcId level ∧ petSharePct npcId level ≤ 1 := by
  unfold petSharePct
  have hb := ownerSharePct_bounds npcId level
  constructor <;> grind

theorem ownerSharePct_add_petSharePct (npcId level : Nat) :
    ownerSharePct npcId level + petSharePct npcId level = 1 := by
  unfold petSharePct; grind

theorem partyOwnerShare_some (p : Nat) (petDamage avgMemberDamage : Rat) :
    partyOwnerShare (some p) petDamage avgMemberDamage = (p : Rat) / 100 := rfl

theorem partyOwnerShare_none_bounds (petDamage avgMemberDamage : Rat)
    (hpet : 0 ≤ petDamage) :
    0 ≤ partyOwnerShare none petDamage avgMemberDamage ∧
      partyOwnerShare none petDamage avgMemberDamage ≤ 1 := by
  unfold partyOwnerShare
  by_cases ha : avgMemberDamage ≤ 0
  · rw [if_pos ha]; constructor <;> grind
  · rw [if_neg ha]
    have hav : 0 < avgMemberDamage := by grind
    have hdiv0 : 0 ≤ petDamage / avgMemberDamage :=
      rat_div_nonneg_of_pos hav hpet
    by_cases hcap : 1 ≤ petDamage / avgMemberDamage
    · rw [if_pos hcap]; constructor <;> grind
    · rw [if_neg hcap]; constructor <;> grind

theorem partyOwnerShare_bounds {getExpType : Option Nat} {petDamage avgMemberDamage : Rat}
    (hp : ∀ p, getExpType = some p → p ≤ 100) (hpet : 0 ≤ petDamage) :
    0 ≤ partyOwnerShare getExpType petDamage avgMemberDamage ∧
      partyOwnerShare getExpType petDamage avgMemberDamage ≤ 1 := by
  cases getExpType with
  | none => exact partyOwnerShare_none_bounds petDamage avgMemberDamage hpet
  | some p =>
      have hp' : p ≤ 100 := hp p rfl
      unfold partyOwnerShare
      constructor
      · exact rat_div100_nonneg p
      · exact rat_div100_le_one hp'

theorem partyOwnerShare_none_zero {avgMemberDamage : Rat} (hav : 0 < avgMemberDamage) :
    partyOwnerShare none 0 avgMemberDamage = 1 := by
  unfold partyOwnerShare
  have h1 : ¬ avgMemberDamage ≤ 0 := by grind
  have h2 : ¬ (1 : Rat) ≤ 0 / avgMemberDamage := by
    have h0 : (0 : Rat) / avgMemberDamage = 0 := by simp [Rat.div_def]
    rw [h0]; decide
  rw [if_neg h1, if_neg h2]
  grind

theorem partyOwnerShare_none_cap {petDamage avgMemberDamage : Rat}
    (hav : 0 < avgMemberDamage) (h : avgMemberDamage ≤ petDamage) :
    partyOwnerShare none petDamage avgMemberDamage = 0 := by
  unfold partyOwnerShare
  have h1 : ¬ avgMemberDamage ≤ 0 := by grind
  have h2 : 1 ≤ petDamage / avgMemberDamage := rat_one_le_div_of_le hav h
  rw [if_neg h1, if_pos h2]
  grind

theorem levelPenalty_bounds (petLevel mobLevel : Nat) :
    0 ≤ levelPenalty petLevel mobLevel ∧ levelPenalty petLevel mobLevel ≤ 1 := by
  unfold levelPenalty
  by_cases h8 : petLevel > mobLevel + 8
  · rw [if_pos h8]; constructor <;> decide
  · by_cases h5 : petLevel > mobLevel + 5
    · rw [if_neg h8, if_pos h5]
      have hdpos : 0 < petLevel - mobLevel := by omega
      have hdleq : petLevel - mobLevel ≤ 8 := by omega
      have hle : ((petLevel - mobLevel : Nat) : Rat) / 10 ≤ 8 / 10 := by
        simpa using rat_div10_mono hdleq
      have hpos := rat_div10_pos hdpos
      constructor <;> grind
    · rw [if_neg h8, if_neg h5]; constructor <;> decide

theorem levelPenalty_eq_one_iff (petLevel mobLevel : Nat) :
    levelPenalty petLevel mobLevel = 1 ↔ petLevel ≤ mobLevel + 5 := by
  unfold levelPenalty
  by_cases h8 : petLevel > mobLevel + 8
  · rw [if_pos h8]
    constructor
    · intro h; exact absurd h (by decide)
    · intro h; omega
  · by_cases h5 : petLevel > mobLevel + 5
    · rw [if_neg h8, if_pos h5]
      have hpos : 0 < ((petLevel - mobLevel : Nat) : Rat) / 10 :=
        rat_div10_pos (by omega : 0 < petLevel - mobLevel)
      constructor
      · intro heq; exfalso; grind
      · intro h; omega
    · rw [if_neg h8, if_neg h5]
      constructor
      · intro _; omega
      · intro _; rfl

theorem levelPenalty_eq_zero_iff (petLevel mobLevel : Nat) :
    levelPenalty petLevel mobLevel = 0 ↔ mobLevel + 8 < petLevel := by
  unfold levelPenalty
  by_cases h8 : petLevel > mobLevel + 8
  · rw [if_pos h8]
    constructor
    · intro _; omega
    · intro _; rfl
  · by_cases h5 : petLevel > mobLevel + 5
    · rw [if_neg h8, if_pos h5]
      have hdleq : petLevel - mobLevel ≤ 8 := by omega
      have hle : ((petLevel - mobLevel : Nat) : Rat) / 10 ≤ 8 / 10 := by
        simpa using rat_div10_mono hdleq
      constructor
      · intro heq; exfalso; grind
      · intro h; omega
    · rw [if_neg h8, if_neg h5]
      constructor
      · intro heq; exact absurd heq (by decide)
      · intro h; omega

theorem levelPenalty_monotone {p1 p2 mobLevel : Nat} (h : p1 ≤ p2) :
    levelPenalty p2 mobLevel ≤ levelPenalty p1 mobLevel := by
  by_cases h8 : p2 > mobLevel + 8
  · have h2eq : levelPenalty p2 mobLevel = 0 :=
      (levelPenalty_eq_zero_iff p2 mobLevel).mpr h8
    rw [h2eq]
    exact (levelPenalty_bounds p1 mobLevel).1
  · by_cases h5 : p2 > mobLevel + 5
    · by_cases h5' : p1 > mobLevel + 5
      · have h1' : ¬ p1 > mobLevel + 8 := by omega
        have h1eq : levelPenalty p1 mobLevel =
            1 - ((p1 - mobLevel : Nat) : Rat) / 10 := by
          unfold levelPenalty; rw [if_neg h1', if_pos h5']
        have h2eq : levelPenalty p2 mobLevel =
            1 - ((p2 - mobLevel : Nat) : Rat) / 10 := by
          unfold levelPenalty; rw [if_neg h8, if_pos h5]
        rw [h1eq, h2eq]
        have hdleq : p1 - mobLevel ≤ p2 - mobLevel := by omega
        have hle := rat_div10_mono hdleq
        grind
      · have h1eq : levelPenalty p1 mobLevel = 1 :=
          (levelPenalty_eq_one_iff p1 mobLevel).mpr (by omega)
        rw [h1eq]
        exact (levelPenalty_bounds p2 mobLevel).2
    · have h1eq : levelPenalty p1 mobLevel = 1 :=
        (levelPenalty_eq_one_iff p1 mobLevel).mpr (by omega)
      have h2eq : levelPenalty p2 mobLevel = 1 :=
        (levelPenalty_eq_one_iff p2 mobLevel).mpr (by omega)
      rw [h1eq, h2eq]
      grind

theorem doubledDeathPercentBps_level0 : doubledDeathPercentBps 0 = 2000 := by
  unfold doubledDeathPercentBps; simp

theorem doubledDeathPercentBps_bounds (level : Nat) :
    800 ≤ doubledDeathPercentBps level ∧ doubledDeathPercentBps level ≤ 2000 := by
  unfold doubledDeathPercentBps
  by_cases h0 : level = 0
  · simp [h0]
  · simp only [h0, if_false]
    constructor
    · exact Nat.le_max_left 800 _
    · by_cases h : 800 ≤ 2000 - 25 * (level - 1)
      · rw [Nat.max_eq_right h]
        exact Nat.sub_le _ _
      · have h' : 2000 - 25 * (level - 1) ≤ 800 := by omega
        rw [Nat.max_eq_left h']
        decide

theorem doubledDeathPercentBps_eq_of_le {level : Nat} (h0 : level ≠ 0) (h : level ≤ 48) :
    doubledDeathPercentBps level = 2000 - 25 * (level - 1) := by
  unfold doubledDeathPercentBps
  simp only [h0, if_false]
  have hge : 800 ≤ 2000 - 25 * (level - 1) := by omega
  exact Nat.max_eq_right hge

theorem doubledDeathPercentBps_eq_high {level : Nat} (h : 49 ≤ level) :
    doubledDeathPercentBps level = 800 := by
  unfold doubledDeathPercentBps
  have h0 : level ≠ 0 := by omega
  simp only [h0, if_false]
  have hle : 2000 - 25 * (level - 1) ≤ 800 := by omega
  exact Nat.max_eq_left hle

theorem doubledDeathPercentBps_antitone {l1 l2 : Nat} (h : l1 ≤ l2) :
    doubledDeathPercentBps l2 ≤ doubledDeathPercentBps l1 := by
  by_cases h2 : l2 ≤ 48
  · have h1 : l1 ≤ 48 := by omega
    by_cases h10 : l1 = 0
    · subst h10
      rw [doubledDeathPercentBps_level0]
      exact (doubledDeathPercentBps_bounds l2).2
    · have h20 : l2 ≠ 0 := by omega
      rw [doubledDeathPercentBps_eq_of_le h10 h1,
        doubledDeathPercentBps_eq_of_le h20 h2]
      omega
  · have h2' : 49 ≤ l2 := by omega
    rw [doubledDeathPercentBps_eq_high h2']
    exact (doubledDeathPercentBps_bounds l1).1

theorem deathLoss_mono_delta (level : Nat) {d1 d2 : Nat} (h : d1 ≤ d2) :
    deathLoss level d1 ≤ deathLoss level d2 := by
  unfold deathLoss
  exact Nat.div_le_div_right (Nat.mul_le_mul_right _ h)

theorem deathLoss_antitone_level (delta : Nat) {l1 l2 : Nat} (h : l1 ≤ l2) :
    deathLoss l2 delta ≤ deathLoss l1 delta := by
  unfold deathLoss
  exact Nat.div_le_div_right (Nat.mul_le_mul_left delta (doubledDeathPercentBps_antitone h))

theorem deathLoss_le_delta (level delta : Nat) : deathLoss level delta ≤ delta := by
  unfold deathLoss
  have hb : doubledDeathPercentBps level ≤ 10000 := by
    have := (doubledDeathPercentBps_bounds level).2; omega
  apply Nat.div_le_of_le_mul
  calc delta * doubledDeathPercentBps level ≤ delta * 10000 := Nat.mul_le_mul_left delta hb
    _ = 10000 * delta := Nat.mul_comm _ _

end C4Spec.Proofs.Pet
