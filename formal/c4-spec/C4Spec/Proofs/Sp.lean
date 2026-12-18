import C4Spec.Sp
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Quest

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Sp

open C4Spec.Sp
open C4Spec.Rewards
open C4Spec.Proofs.Rewards
open C4Spec.Proofs.Quest

theorem petSpCap_eq : petSpCap = 2147483647 := rfl

theorem giveSpAmount_natCast (power : Nat) : giveSpAmount (power : Rat) = (power : Int) := by
  unfold giveSpAmount
  apply roundHalfUp_eq_of_bounds (n := (power : Int))
  · push_cast; grind
  · push_cast; grind

theorem giveSpAmount_zero : giveSpAmount 0 = 0 := by
  simpa using giveSpAmount_natCast 0

theorem giveSpAmount_500 : giveSpAmount 500 = 500 := by
  simpa using giveSpAmount_natCast 500

theorem giveSpAmount_5000 : giveSpAmount 5000 = 5000 := by
  simpa using giveSpAmount_natCast 5000

theorem giveSpAmount_100000 : giveSpAmount 100000 = 100000 := by
  simpa using giveSpAmount_natCast 100000

theorem giveSp_ge_sp (sp : Nat) {power : Rat} (h : 0 ≤ power) :
    (sp : Int) ≤ giveSp sp power := by
  have h0 : roundHalfUp 0 ≤ roundHalfUp power := roundHalfUp_mono h
  rw [roundHalfUp_zero] at h0
  unfold giveSp giveSpAmount
  omega

theorem giveSp_known (sp : Nat) :
    giveSp sp 500 = (sp : Int) + 500 ∧ giveSp sp 5000 = (sp : Int) + 5000 ∧
      giveSp sp 100000 = (sp : Int) + 100000 := by
  simp [giveSp, giveSpAmount_500, giveSpAmount_5000, giveSpAmount_100000]

theorem giveSp_zero_power (sp : Nat) : giveSp sp 0 = (sp : Int) := by
  simp [giveSp, giveSpAmount_zero]

theorem giveSp_half_rounds_up (sp : Nat) : giveSp sp (1 / 2) = (sp : Int) + 1 := by
  unfold giveSp giveSpAmount
  have hr : roundHalfUp (1 / 2) = 1 := by
    apply roundHalfUp_eq_of_bounds (n := 1) <;> grind
  rw [hr]

theorem giveSp_negative_subtracts (sp : Nat) : giveSp sp (-5) = (sp : Int) - 5 := by
  unfold giveSp giveSpAmount
  have hr : roundHalfUp (-5 : Rat) = -5 := by
    apply roundHalfUp_eq_of_bounds (n := -5) <;> grind
  rw [hr]
  omega

theorem clampPetSp_le (sp : Nat) : clampPetSp sp ≤ petSpCap := by
  unfold clampPetSp
  exact Nat.min_le_right sp petSpCap

theorem clampPetSp_eq_of_le {sp : Nat} (h : sp ≤ petSpCap) : clampPetSp sp = sp := by
  unfold clampPetSp
  exact Nat.min_eq_left h

theorem clampPetSp_cap : clampPetSp (petSpCap + 100) = petSpCap := by
  unfold clampPetSp petSpCap
  rw [Nat.min_eq_right (by decide)]

theorem allianceSpReward_eq : allianceSpReward = 120000 := rfl

theorem ambitionSpReward_eq : ambitionSpReward = 250000 := rfl

theorem clanAllianceSpReward_one : clanAllianceSpReward 1 = 120000 := by
  unfold clanAllianceSpReward
  have h : ((allianceSpReward : Nat) : Rat) * 1 = ((120000 : Nat) : Rat) := by
    simp [allianceSpReward]
  rw [h]
  exact floorClamped_natCast 120000

theorem clanAmbitionSpReward_one : clanAmbitionSpReward 1 = 250000 := by
  unfold clanAmbitionSpReward
  have h : ((ambitionSpReward : Nat) : Rat) * 1 = ((250000 : Nat) : Rat) := by
    simp [ambitionSpReward]
  rw [h]
  exact floorClamped_natCast 250000

theorem clanAllianceSpReward_zero_rate : clanAllianceSpReward 0 = 0 := by
  unfold clanAllianceSpReward
  have h : ((allianceSpReward : Nat) : Rat) * 0 = 0 := by grind
  rw [h]
  exact floorClamped_zero

theorem clanAmbitionSpReward_zero_rate : clanAmbitionSpReward 0 = 0 := by
  unfold clanAmbitionSpReward
  have h : ((ambitionSpReward : Nat) : Rat) * 0 = 0 := by grind
  rw [h]
  exact floorClamped_zero

theorem clanAllianceSpReward_mono {r₁ r₂ : Rat} (h : r₁ ≤ r₂) :
    clanAllianceSpReward r₁ ≤ clanAllianceSpReward r₂ := by
  unfold clanAllianceSpReward
  apply floorClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_left h Rat.natCast_nonneg

theorem clanAmbitionSpReward_mono {r₁ r₂ : Rat} (h : r₁ ≤ r₂) :
    clanAmbitionSpReward r₁ ≤ clanAmbitionSpReward r₂ := by
  unfold clanAmbitionSpReward
  apply floorClamped_monotone
  exact Rat.mul_le_mul_of_nonneg_left h Rat.natCast_nonneg

theorem clanAllianceSpReward_half : clanAllianceSpReward (1 / 2) = 60000 := by
  unfold clanAllianceSpReward
  have h : ((allianceSpReward : Nat) : Rat) * (1 / 2) = ((60000 : Nat) : Rat) := by
    unfold allianceSpReward; grind
  rw [h]
  exact floorClamped_natCast 60000

theorem clanAmbitionSpReward_half : clanAmbitionSpReward (1 / 2) = 125000 := by
  unfold clanAmbitionSpReward
  have h : ((ambitionSpReward : Nat) : Rat) * (1 / 2) = ((125000 : Nat) : Rat) := by
    unfold ambitionSpReward; grind
  rw [h]
  exact floorClamped_natCast 125000

theorem clanAllianceSpReward_floor_half_tie : clanAllianceSpReward (1 / 240000) = 0 := by
  unfold clanAllianceSpReward
  have h : ((allianceSpReward : Nat) : Rat) * (1 / 240000) = (1 / 2 : Rat) := by
    unfold allianceSpReward; grind
  rw [h]
  have hlo : (0 : Int) ≤ Rat.floor (1 / 2 : Rat) := by rw [Rat.le_floor_iff]; grind
  have hhi : Rat.floor (1 / 2 : Rat) < 1 := by rw [Rat.floor_lt_iff]; grind
  have hf : Rat.floor (1 / 2 : Rat) = 0 := by omega
  unfold C4Spec.Quest.floorClamped
  rw [hf]
  decide

theorem clanAmbitionSpReward_fractional_truncation : clanAmbitionSpReward (6 / 1000000) = 1 := by
  unfold clanAmbitionSpReward
  have h : ((ambitionSpReward : Nat) : Rat) * (6 / 1000000) = (3 / 2 : Rat) := by
    unfold ambitionSpReward; grind
  rw [h]
  have hlo : (1 : Int) ≤ Rat.floor (3 / 2 : Rat) := by rw [Rat.le_floor_iff]; grind
  have hhi : Rat.floor (3 / 2 : Rat) < 2 := by rw [Rat.floor_lt_iff]; grind
  have hf : Rat.floor (3 / 2 : Rat) = 1 := by omega
  unfold C4Spec.Quest.floorClamped
  rw [hf]
  decide

theorem clanAllianceSpReward_le_clanAmbitionSpReward {r : Rat} (hr : 0 ≤ r) :
    clanAllianceSpReward r ≤ clanAmbitionSpReward r := by
  unfold clanAllianceSpReward clanAmbitionSpReward
  apply floorClamped_monotone
  unfold allianceSpReward ambitionSpReward
  apply Rat.mul_le_mul_of_nonneg_right _ hr
  decide

theorem addClanQuestSp_eq (sp reward : Nat) : addClanQuestSp sp reward = sp + reward := rfl

theorem addClanQuestSp_ge_sp (sp reward : Nat) : sp ≤ addClanQuestSp sp reward := by
  unfold addClanQuestSp
  exact Nat.le_add_right sp reward

end C4Spec.Proofs.Sp
