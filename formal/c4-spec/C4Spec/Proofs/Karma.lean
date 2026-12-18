import C4Spec.Karma

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Karma

open C4Spec.Karma

theorem minKarma_eq : minKarma = 240 := rfl

theorem maxKarma_eq : maxKarma = 10000 := rfl

theorem xpDivider_eq : xpDivider = 260 := rfl

theorem minKarmaLost_eq : minKarmaLost = 0 := rfl

theorem pkKillKarma_le_max (actorPk actorLevel victimLevel : Nat) :
    pkKillKarma actorPk actorLevel victimLevel ≤ maxKarma := by
  unfold pkKillKarma normalizeLevel
  exact Nat.min_le_left _ _

theorem pkKillKarma_ge_min (actorPk actorLevel victimLevel : Nat) :
    minKarma ≤ pkKillKarma actorPk actorLevel victimLevel := by
  unfold pkKillKarma normalizeLevel
  have h1 : 1 ≤ max 1 (actorPk / 2) := Nat.le_max_left 1 _
  have h2 : 1 ≤ max 1 (max 1 actorLevel / max 1 victimLevel) := Nat.le_max_left 1 _
  have hprod :
      minKarma ≤
        minKarma * max 1 (actorPk / 2) *
          max 1 (max 1 actorLevel / max 1 victimLevel) := by
    have hm1 : minKarma ≤ minKarma * max 1 (actorPk / 2) := by
      simpa using Nat.mul_le_mul_left minKarma h1
    have hm2 :
        minKarma * max 1 (actorPk / 2) ≤
          (minKarma * max 1 (actorPk / 2)) *
            max 1 (max 1 actorLevel / max 1 victimLevel) := by
      simpa using Nat.mul_le_mul_left (minKarma * max 1 (actorPk / 2)) h2
    exact Nat.le_trans hm1 hm2
  rw [Nat.le_min]
  constructor
  · decide
  · exact hprod

theorem pkKillKarma_eq_min_of_low_pk {actorPk actorLevel victimLevel : Nat}
    (hpk : actorPk ≤ 3) (hlv : actorLevel ≤ victimLevel) :
    pkKillKarma actorPk actorLevel victimLevel = minKarma := by
  unfold pkKillKarma normalizeLevel
  have hpkdiv_le : actorPk / 2 ≤ 1 := by
    rw [Nat.div_le_iff_le_mul (by omega : 0 < 2)]
    omega
  have hmaxpk : max 1 (actorPk / 2) = 1 := by
    exact Nat.max_eq_left hpkdiv_le
  have hmaxlv : max 1 (max 1 actorLevel / max 1 victimLevel) = 1 := by
    have hdiv_le : max 1 actorLevel / max 1 victimLevel ≤ 1 := by
      rw [Nat.div_le_iff_le_mul (by omega : 0 < max 1 victimLevel)]
      omega
    exact Nat.max_eq_left hdiv_le
  rw [hmaxpk, hmaxlv]
  have hval : minKarma * 1 * 1 = minKarma := by
    rw [Nat.mul_one, Nat.mul_one]
  rw [hval]
  unfold minKarma maxKarma
  decide

theorem pkKillKarma_known_values :
    pkKillKarma 0 40 20 = 480 ∧
      pkKillKarma 4 10 10 = 480 ∧
      pkKillKarma 20 80 1 = 10000 ∧
      pkKillKarma 0 10 80 = 240 ∧
      pkKillKarma 0 0 0 = 240 ∧
      pkKillKarma 0 40 0 = 9600 := by
  decide

theorem karmaWashForExperience_zero :
    karmaWashForExperience 0 = 0 := rfl

theorem karmaWashForExperience_mono {m₁ m₂ : Nat} (h : m₁ ≤ m₂) :
    karmaWashForExperience m₁ ≤ karmaWashForExperience m₂ := by
  unfold karmaWashForExperience xpDivider
  exact Nat.div_le_div_right h

theorem karmaWashForExperience_spec (m : Nat) :
    xpDivider * karmaWashForExperience m ≤ m ∧
      m < xpDivider * karmaWashForExperience m + xpDivider := by
  unfold karmaWashForExperience xpDivider
  have hdm := Nat.div_add_mod m 260
  have hmod := Nat.mod_lt m (by omega : 0 < 260)
  constructor <;> omega

theorem karmaWashForExperience_known_values :
    karmaWashForExperience 0 = 0 ∧
      karmaWashForExperience 259 = 0 ∧
      karmaWashForExperience 260 = 1 ∧
      karmaWashForExperience 519 = 1 ∧
      karmaWashForExperience 977 = 3 ∧
      karmaWashForExperience 2297 = 8 := by
  decide

theorem karmaLostForExperience_le_held (karmaHeld expMagnitude : Nat) :
    karmaLostForExperience karmaHeld expMagnitude ≤ karmaHeld := by
  unfold karmaLostForExperience
  exact Nat.min_le_left _ _

theorem karmaLostForExperience_le_wash (karmaHeld expMagnitude : Nat) :
    karmaLostForExperience karmaHeld expMagnitude ≤
      karmaWashForExperience expMagnitude := by
  unfold karmaLostForExperience
  exact Nat.min_le_right _ _

theorem karmaLostForExperience_zero_held (expMagnitude : Nat) :
    karmaLostForExperience 0 expMagnitude = 0 := by
  simp [karmaLostForExperience]

theorem karmaLostForExperience_eq_held_of_wash_ge {held m : Nat}
    (h : held ≤ karmaWashForExperience m) :
    karmaLostForExperience held m = held := by
  unfold karmaLostForExperience
  exact Nat.min_eq_left h

theorem karmaLostForExperience_eq_wash_of_wash_le {held m : Nat}
    (h : karmaWashForExperience m ≤ held) :
    karmaLostForExperience held m = karmaWashForExperience m := by
  unfold karmaLostForExperience
  exact Nat.min_eq_right h

-- Karma suppression and karmaAfter (audit M5 A upgrade for karma.exp_wash)
theorem karmaApplied_pvpZone (wash : Nat) : karmaApplied true wash = 0 := rfl

theorem karmaApplied_expLoss (wash : Nat) : karmaApplied false wash = wash := rfl

theorem karmaAfter_le_held (held applied : Nat) : karmaAfter held applied ≤ held :=
  Nat.sub_le _ _

theorem karmaAfter_zero (held : Nat) : karmaAfter held 0 = held := by
  unfold karmaAfter; simp

theorem karmaAfter_eq_zero_of_ge (held applied : Nat) (h : held ≤ applied) :
    karmaAfter held applied = 0 :=
  Nat.sub_eq_zero_of_le h

theorem karmaAfter_loss_le_held (held expMagnitude : Nat) (pvpZone : Bool) :
    karmaAfter held (karmaApplied pvpZone (karmaLostForExperience held expMagnitude)) ≤ held :=
  karmaAfter_le_held held _

theorem karmaAfter_loss_of_pvpZone (held expMagnitude : Nat) :
    karmaAfter held (karmaApplied true (karmaLostForExperience held expMagnitude)) = held := by
  unfold karmaApplied karmaAfter; simp

end C4Spec.Proofs.Karma
