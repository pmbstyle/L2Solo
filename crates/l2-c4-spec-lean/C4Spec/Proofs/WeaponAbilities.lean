import C4Spec.WeaponAbilities

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.WeaponAbilities

open C4Spec.WeaponAbilities
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room proofs for the Cheap Shot / Miser cost modifiers and the weapon
    SA attack-angle fanout. RNG draws and f64 geometry stay oracle-pinned;
    the strict roll threshold, min clamps, expectation bounds, cone bounds and
    target cap are proved here. -/

/-! ### Cheap Shot bow MP cost -/

theorem bowMpCost_none (normalMp : Nat) (roll : Rat) :
    bowMpCost none normalMp roll = normalMp := rfl

theorem bowMpCost_hit (c : CheapShot) (normalMp : Nat) (roll : Rat)
    (h : roll * 100 < c.chance) :
    bowMpCost (some c) normalMp roll = min normalMp c.mp := by
  unfold bowMpCost; simp [h]

theorem bowMpCost_miss (c : CheapShot) (normalMp : Nat) (roll : Rat)
    (h : ¬ roll * 100 < c.chance) :
    bowMpCost (some c) normalMp roll = normalMp := by
  unfold bowMpCost; simp [h]

theorem bowMpCost_le_normal (c : CheapShot) (normalMp : Nat) (roll : Rat) :
    bowMpCost (some c) normalMp roll ≤ normalMp := by
  unfold bowMpCost
  by_cases h : roll * 100 < c.chance <;> simp [h] <;> exact Nat.min_le_left _ _

theorem bowMpCost_outcome (c : CheapShot) (normalMp : Nat) (roll : Rat) :
    bowMpCost (some c) normalMp roll = normalMp ∨
      bowMpCost (some c) normalMp roll = min normalMp c.mp := by
  unfold bowMpCost
  by_cases h : roll * 100 < c.chance <;> simp [h]

theorem bowMpCost_zero_chance (c : CheapShot) (normalMp : Nat) (roll : Rat)
    (hroll : 0 ≤ roll) (hch : c.chance ≤ 0) :
    bowMpCost (some c) normalMp roll = normalMp := by
  unfold bowMpCost
  have h : ¬ roll * 100 < c.chance := by
    have : 0 ≤ roll * 100 := Rat.mul_nonneg hroll (by decide)
    grind
  simp [h]

theorem bowMpCost_full_chance (c : CheapShot) (normalMp : Nat) (roll : Rat)
    (hroll : roll < 1) (hch : 100 ≤ c.chance) :
    bowMpCost (some c) normalMp roll = min normalMp c.mp := by
  unfold bowMpCost
  have h : roll * 100 < c.chance := by grind
  simp [h]

theorem bowMpCost_cap (c : CheapShot) (normalMp : Nat) (roll : Rat)
    (h : normalMp ≤ c.mp) :
    bowMpCost (some c) normalMp roll = normalMp := by
  unfold bowMpCost
  have hmin : min normalMp c.mp = normalMp := Nat.min_eq_left h
  by_cases hroll : roll * 100 < c.chance <;> simp [hroll, hmin]

theorem bowMpCost_known :
    bowMpCost (some { mp := 1, chance := 34 }) 10 0.5 = 10 ∧
      bowMpCost (some { mp := 1, chance := 34 }) 10 0.1 = 1 ∧
      bowMpCost (some { mp := 1, chance := 34 }) 10 0.3399 = 1 ∧
      bowMpCost (some { mp := 1, chance := 34 }) 10 0.3401 = 10 ∧
      bowMpCost (some { mp := 5, chance := 34 }) 2 0.1 = 2 ∧
      bowMpCost (some { mp := 1, chance := 0 }) 10 0 = 10 ∧
      bowMpCost (some { mp := 1, chance := 100 }) 10 0.9999 = 1 := by
  unfold bowMpCost; grind

/-! ### Expected Cheap Shot MP -/

theorem expectedBowMp_known :
    expectedBowMp 10 { mp := 1, chance := 34 } = 6.94 ∧
      expectedBowMp 10 { mp := 20, chance := 50 } = 10 ∧
      expectedBowMp 5 { mp := 1, chance := 100 } = 1 ∧
      expectedBowMp 10 { mp := 1, chance := 0 } = 10 := by
  unfold expectedBowMp; grind

theorem expectedBowMp_zero_chance (normalMp : Nat) (c : CheapShot)
    (h : c.chance = 0) : expectedBowMp normalMp c = normalMp := by
  unfold expectedBowMp; rw [h]; grind

theorem expectedBowMp_full_chance (normalMp : Nat) (c : CheapShot)
    (h : c.chance = 100) :
    expectedBowMp normalMp c = min normalMp c.mp := by
  unfold expectedBowMp
  rw [h]
  by_cases hle : normalMp ≤ c.mp
  · have hmn : min normalMp c.mp = normalMp := Nat.min_eq_left hle
    have hrat : min (normalMp : Rat) (c.mp : Rat) = (normalMp : Rat) := by
      have : (normalMp : Rat) ≤ (c.mp : Rat) := Rat.natCast_le_natCast.mpr hle
      grind
    rw [hmn, hrat]; grind
  · have hlt : c.mp ≤ normalMp := Nat.le_of_lt (Nat.lt_of_not_le hle)
    have hmn : min normalMp c.mp = c.mp := Nat.min_eq_right hlt
    have hrat : min (normalMp : Rat) (c.mp : Rat) = (c.mp : Rat) := by
      have : (c.mp : Rat) ≤ (normalMp : Rat) := Rat.natCast_le_natCast.mpr hlt
      grind
    rw [hmn, hrat]; grind

theorem expectedBowMp_bounds (normalMp : Nat) (c : CheapShot)
    (hc0 : 0 ≤ c.chance) (hc1 : c.chance ≤ 100) :
    (min normalMp c.mp : Rat) ≤ expectedBowMp normalMp c ∧
      expectedBowMp normalMp c ≤ (normalMp : Rat) := by
  unfold expectedBowMp
  have hmin : min (normalMp : Rat) (c.mp : Rat) ≤ (normalMp : Rat) := by grind
  have hnm : 0 ≤ (normalMp : Rat) - min (normalMp : Rat) (c.mp : Rat) := by grind
  have hp0 : 0 ≤ c.chance / 100 := by
    rw [Rat.div_def]
    exact Rat.mul_nonneg hc0 (by grind : (0 : Rat) ≤ (100 : Rat)⁻¹)
  have hp1 : c.chance / 100 ≤ 1 := by
    rw [Rat.div_def]
    have h := Rat.mul_le_mul_of_nonneg_right hc1 (by grind : (0 : Rat) ≤ (100 : Rat)⁻¹)
    have h100 : (100 : Rat) * (100 : Rat)⁻¹ = 1 := Rat.mul_inv_cancel _ (by decide)
    simpa [h100] using h
  constructor
  · have hprod : c.chance / 100 * ((normalMp : Rat) - min (normalMp : Rat) (c.mp : Rat)) ≤
        (normalMp : Rat) - min (normalMp : Rat) (c.mp : Rat) := by
      have h := Rat.mul_le_mul_of_nonneg_right hp1 hnm
      simpa using h
    grind
  · have hprod : 0 ≤ c.chance / 100 * ((normalMp : Rat) - min (normalMp : Rat) (c.mp : Rat)) :=
      Rat.mul_nonneg hp0 hnm
    grind

/-! ### Miser soulshot count -/

theorem soulshotCost_none (normalShots : Nat) (roll : Rat) :
    soulshotCost none normalShots roll = normalShots := rfl

theorem soulshotCost_hit (m : Miser) (normalShots : Nat) (roll : Rat)
    (h : roll * 100 < m.chance) :
    soulshotCost (some m) normalShots roll = min normalShots m.count := by
  unfold soulshotCost; simp [h]

theorem soulshotCost_miss (m : Miser) (normalShots : Nat) (roll : Rat)
    (h : ¬ roll * 100 < m.chance) :
    soulshotCost (some m) normalShots roll = normalShots := by
  unfold soulshotCost; simp [h]

theorem soulshotCost_le_normal (m : Miser) (normalShots : Nat) (roll : Rat) :
    soulshotCost (some m) normalShots roll ≤ normalShots := by
  unfold soulshotCost
  by_cases h : roll * 100 < m.chance <;> simp [h] <;> exact Nat.min_le_left _ _

theorem soulshotCost_zero_chance (m : Miser) (normalShots : Nat) (roll : Rat)
    (hroll : 0 ≤ roll) (hch : m.chance ≤ 0) :
    soulshotCost (some m) normalShots roll = normalShots := by
  unfold soulshotCost
  have h : ¬ roll * 100 < m.chance := by
    have : 0 ≤ roll * 100 := Rat.mul_nonneg hroll (by decide)
    grind
  simp [h]

theorem soulshotCost_full_chance (m : Miser) (normalShots : Nat) (roll : Rat)
    (hroll : roll < 1) (hch : 100 ≤ m.chance) :
    soulshotCost (some m) normalShots roll = min normalShots m.count := by
  unfold soulshotCost
  have h : roll * 100 < m.chance := by grind
  simp [h]

theorem soulshotCost_known :
    soulshotCost (some { count := 1, chance := 20 }) 3 0.5 = 3 ∧
      soulshotCost (some { count := 1, chance := 20 }) 3 0.1 = 1 ∧
      soulshotCost (some { count := 1, chance := 20 }) 3 0.1999 = 1 ∧
      soulshotCost (some { count := 1, chance := 20 }) 3 0.2001 = 3 ∧
      soulshotCost (some { count := 5, chance := 20 }) 2 0.1 = 2 ∧
      soulshotCost (some { count := 1, chance := 0 }) 3 0 = 3 ∧
      soulshotCost (some { count := 1, chance := 100 }) 3 0.9999 = 1 := by
  unfold soulshotCost; grind

theorem miser_roll_boundary (m : Miser) (normalShots : Nat) (roll : Rat)
    (h : roll * 100 < m.chance) :
    soulshotCost (some m) normalShots roll ≤ normalShots ∧
      soulshotCost (some m) normalShots roll ≤ m.count := by
  rw [soulshotCost_hit m normalShots roll h]
  exact ⟨Nat.min_le_left _ _, Nat.min_le_right _ _⟩

/-! ### Attack-angle fanout -/

theorem circDiff_le_180 (heading targetDeg : Int) : circDiff heading targetDeg ≤ 180 := by
  unfold circDiff
  have hlt : (Int.natAbs (targetDeg - heading)) % 360 < 360 := Nat.mod_lt _ (by decide)
  by_cases hle : (Int.natAbs (targetDeg - heading)) % 360 ≤ 180
  · have hmin : min ((Int.natAbs (targetDeg - heading)) % 360)
        (360 - (Int.natAbs (targetDeg - heading)) % 360) =
        (Int.natAbs (targetDeg - heading)) % 360 := Nat.min_eq_left (by omega)
    rw [hmin]; exact hle
  · have hmin : min ((Int.natAbs (targetDeg - heading)) % 360)
        (360 - (Int.natAbs (targetDeg - heading)) % 360) =
        360 - (Int.natAbs (targetDeg - heading)) % 360 := Nat.min_eq_right (by omega)
    rw [hmin]; omega

theorem circDiff_known :
    circDiff 0 0 = 0 ∧ circDiff 0 100 = 100 ∧ circDiff 0 180 = 180 ∧
      circDiff 0 260 = 100 ∧ circDiff 0 (-100) = 100 := by
  decide

theorem inCone_360 (angle : Nat) (heading targetDeg : Int) (h : 360 ≤ angle) :
    inCone angle heading targetDeg = true := by
  unfold inCone; simp [h]

theorem inCone_same_direction (angle : Nat) (heading : Int) :
    inCone angle heading heading = true := by
  unfold inCone circDiff
  by_cases h : 360 ≤ angle
  · simp [h]
  · simp [h]

theorem inCone_mono_angle (angle1 angle2 : Nat) (heading targetDeg : Int)
    (hle : angle1 ≤ angle2) (h : inCone angle1 heading targetDeg = true) :
    inCone angle2 heading targetDeg = true := by
  unfold inCone at h ⊢
  by_cases h2 : 360 ≤ angle2
  · simp [h2]
  · have h1 : ¬ 360 ≤ angle1 := by omega
    simp only [h1, h2, ite_false, decide_eq_true_eq] at h ⊢
    omega

theorem inCone_known :
    inCone 180 0 0 = true ∧ inCone 180 0 100 = false ∧
      inCone 120 0 0 = true ∧ inCone 120 0 180 = false := by
  decide

theorem inCone_iff (angle : Nat) (heading targetDeg : Int) (h : angle < 360) :
    inCone angle heading targetDeg = true ↔ 2 * circDiff heading targetDeg ≤ angle := by
  unfold inCone
  have : ¬ 360 ≤ angle := by omega
  simp [this]

theorem attackAngleFor_known :
    attackAngleFor none = 120 ∧ attackAngleFor (some 0) = 120 ∧
      attackAngleFor (some 90) = 90 ∧ attackAngleFor (some 180) = 180 := by
  decide

theorem attackAngleFor_positive (a : Nat) (h : a ≠ 0) :
    attackAngleFor (some a) = a := by
  unfold attackAngleFor; simp [h]

theorem defaultAttackAngle_eq : defaultAttackAngle = 120 := rfl

theorem maxTargets_ge_one (add : Int) : 1 ≤ maxTargets add := by
  unfold maxTargets
  exact Nat.le_max_left _ _

theorem maxTargets_known :
    maxTargets 0 = 4 ∧ maxTargets 1 = 5 ∧ maxTargets (-2) = 2 ∧
      maxTargets (-10) = 1 ∧ maxTargets (-100) = 1 := by
  decide

theorem maxTargets_zero_add : maxTargets 0 = 4 := by decide

theorem maxTargets_nonneg (add : Int) (h : 0 ≤ add) : maxTargets add = (4 + add).toNat := by
  unfold maxTargets
  have hle : 1 ≤ Int.toNat (4 + add) := by omega
  exact Nat.max_eq_right hle

theorem fanoutEligible_eq (isPolearm hitMainTarget : Bool) :
    fanoutEligible isPolearm hitMainTarget = (isPolearm && !hitMainTarget) := rfl

theorem fanoutEligible_hitMainTarget (isPolearm : Bool) :
    fanoutEligible isPolearm true = false := by
  unfold fanoutEligible; simp

theorem fanoutEligible_nonPolearm (hitMainTarget : Bool) :
    fanoutEligible false hitMainTarget = false := by
  unfold fanoutEligible; simp

theorem fanoutEligible_polearm (hitMainTarget : Bool) :
    fanoutEligible true hitMainTarget = !hitMainTarget := by
  unfold fanoutEligible; simp

theorem inCone_true_implies_half (angle : Nat) (heading targetDeg : Int)
    (h : inCone angle heading targetDeg = true) :
    2 * circDiff heading targetDeg ≤ angle := by
  by_cases h360 : 360 ≤ angle
  · have hb := circDiff_le_180 heading targetDeg
    omega
  · exact (inCone_iff angle heading targetDeg (by omega)).mp h

theorem inCone_false_iff (angle : Nat) (heading targetDeg : Int) (h360 : angle < 360) :
    inCone angle heading targetDeg = false ↔ angle < 2 * circDiff heading targetDeg := by
  constructor
  · intro hf
    by_cases hle : 2 * circDiff heading targetDeg ≤ angle
    · have ht := (inCone_iff angle heading targetDeg h360).mpr hle
      rw [hf] at ht
      simp at ht
    · omega
  · intro hlt
    cases ht : inCone angle heading targetDeg with
    | false => rfl
    | true =>
        have := (inCone_iff angle heading targetDeg h360).mp ht
        omega
