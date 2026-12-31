import C4Spec.Combat
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Stats
import C4Spec.Proofs.Rounding

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Combat

open C4Spec.Combat C4Spec.Rewards C4Spec.Rounding C4Spec.Stats
open C4Spec.Proofs.Rewards C4Spec.Proofs.Stats C4Spec.Proofs.Rounding

/-! ## Hit chance (`hit.physical`, `hit.night`) -/

theorem hitZTerm_of_gt {z : Rat} (h : 50 < z) : hitZTerm z = 3 := by
  unfold hitZTerm; simp [h]

theorem hitZTerm_of_lt {z : Rat} (h : z < -50) : hitZTerm z = -3 := by
  unfold hitZTerm
  have h1 : ¬ (50 < z) := by grind
  simp [h1, h]

theorem hitZTerm_of_mid {z : Rat} (h1 : ¬ (50 < z)) (h2 : ¬ (z < -50)) :
    hitZTerm z = 0 := by
  unfold hitZTerm; simp [h1, h2]

theorem hitPositionTerm_behind : hitPositionTerm true false = 10 := by
  unfold hitPositionTerm; rfl

theorem hitPositionTerm_front : hitPositionTerm false true = 0 := by
  unfold hitPositionTerm; rfl

theorem hitPositionTerm_side : hitPositionTerm false false = 5 := by
  unfold hitPositionTerm; rfl

theorem hitPositionTerm_behind_front : hitPositionTerm true true = 10 := by
  unfold hitPositionTerm; rfl

theorem hitNightTerm_true : hitNightTerm true = -10 := by rfl
theorem hitNightTerm_false : hitNightTerm false = 0 := by rfl

theorem hitModifier_neutral : hitModifier 0 false true false = 100 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitModifier_behind : hitModifier 0 true false false = 110 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_behind, hitNightTerm_false]
  grind

theorem hitModifier_side : hitModifier 0 false false false = 105 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_side, hitNightTerm_false]
  grind

theorem hitModifier_high_z : hitModifier 60 false true false = 103 := by
  unfold hitModifier
  rw [hitZTerm_of_gt (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitModifier_low_z : hitModifier (-60) false true false = 97 := by
  unfold hitModifier
  rw [hitZTerm_of_lt (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitModifier_behind_high_z : hitModifier 60 true false false = 113 := by
  unfold hitModifier
  rw [hitZTerm_of_gt (by grind), hitPositionTerm_behind, hitNightTerm_false]
  grind

theorem hitModifier_night_front : hitModifier 0 false true true = 90 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_front, hitNightTerm_true]
  grind

theorem hitModifier_night_side : hitModifier 0 false false true = 95 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_side, hitNightTerm_true]
  grind

theorem hitModifier_night_behind_high_z : hitModifier 60 true false true = 103 := by
  unfold hitModifier
  rw [hitZTerm_of_gt (by grind), hitPositionTerm_behind, hitNightTerm_true]
  grind

theorem hitModifier_night_behind_low_z : hitModifier (-60) true false true = 97 := by
  unfold hitModifier
  rw [hitZTerm_of_lt (by grind), hitPositionTerm_behind, hitNightTerm_true]
  grind

theorem hitModifier_z50 : hitModifier 50 false true false = 100 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitModifier_z51 : hitModifier 51 false true false = 103 := by
  unfold hitModifier
  rw [hitZTerm_of_gt (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitModifier_zm50 : hitModifier (-50) false true false = 100 := by
  unfold hitModifier
  rw [hitZTerm_of_mid (by grind) (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitModifier_zm51 : hitModifier (-51) false true false = 97 := by
  unfold hitModifier
  rw [hitZTerm_of_lt (by grind), hitPositionTerm_front, hitNightTerm_false]
  grind

theorem hitZTerm_bounds (z : Rat) : -3 ≤ hitZTerm z ∧ hitZTerm z ≤ 3 := by
  unfold hitZTerm
  by_cases h1 : 50 < z
  · simp [h1]; grind
  · by_cases h2 : z < -50
    · simp [h1, h2]; grind
    · simp [h1, h2]; grind

theorem hitModifier_bounds (z : Rat) (b f n : Bool) :
    87 ≤ hitModifier z b f n ∧ hitModifier z b f n ≤ 113 := by
  have hz := hitZTerm_bounds z
  unfold hitModifier hitPositionTerm hitNightTerm
  by_cases hb : b = true <;> by_cases hf : f = true <;> by_cases hn : n = true
  all_goals simp [hb, hf, hn] <;> grind

theorem div1000_mono {a b : Rat} (h : a ≤ b) : a / 1000 ≤ b / 1000 := by
  have hc : (0 : Rat) ≤ 1 / 1000 := by grind
  have hm := Rat.mul_le_mul_of_nonneg_right h hc
  have e1 : a / 1000 = a * (1 / 1000) := by grind
  have e2 : b / 1000 = b * (1 / 1000) := by grind
  rw [e1, e2]; exact hm

theorem hitModifier_night_eq (z : Rat) (b f : Bool) :
    hitModifier z b f true = hitModifier z b f false - 10 := by
  unfold hitModifier hitNightTerm
  simp
  grind

theorem hitChance_neutral : hitChance 20 20 0 false true false = 4 / 5 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_neutral, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_behind : hitChance 20 20 0 true false false = 22 / 25 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_behind, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_side : hitChance 20 20 0 false false false = 21 / 25 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_side, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_low_z : hitChance 20 20 (-60) false true false = 97 / 125 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_low_z, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_high_z : hitChance 20 20 60 false true false = 103 / 125 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_high_z, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_night_neutral : hitChance 20 20 0 false true true = 18 / 25 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_night_front, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_night_behind_high_z :
    hitChance 20 20 60 true false true = 103 / 125 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_night_behind_high_z, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_night_behind_low_z :
    hitChance 20 20 (-60) true false true = 97 / 125 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_night_behind_low_z, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_night_side : hitChance 20 20 0 false false true = 19 / 25 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_night_side, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_night_upper_clamp :
    hitChance 200 0 0 false true true = 49 / 50 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_night_front]
  rw [clampRat_eq_high (by grind) (by grind)]
  grind

theorem hitChance_night_lower_clamp :
    hitChance 0 500 0 false true true = 1 / 5 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_night_front]
  rw [clampRat_eq_low (by grind) (by grind)]
  grind

theorem hitChance_bounds (accuracy evasion : Rat) (zDiff : Rat) (b f n : Bool) :
    1 / 5 ≤ hitChance accuracy evasion zDiff b f n ∧
      hitChance accuracy evasion zDiff b f n ≤ 49 / 50 := by
  unfold hitChance hitChancePermille
  have h := clampRat_bounds
    (hitRawPermille accuracy evasion (hitModifier zDiff b f n)) 200 980 (by grind)
  constructor
  · have := div1000_mono h.1
    have e1 : (200 : Rat) / 1000 = 1 / 5 := by grind
    rw [e1] at this; exact this
  · have := div1000_mono h.2
    have e2 : (980 : Rat) / 1000 = 49 / 50 := by grind
    rw [e2] at this; exact this

theorem hitChance_z_boundary_50 : hitChance 20 20 50 false true false = 4 / 5 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_z50, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_z_boundary_51 : hitChance 20 20 51 false true false = 103 / 125 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_z51, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_z_boundary_neg50 : hitChance 20 20 (-50) false true false = 4 / 5 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_zm50, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_z_boundary_neg51 :
    hitChance 20 20 (-51) false true false = 97 / 125 := by
  unfold hitChance hitChancePermille hitRawPermille
  rw [hitModifier_zm51, clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem hitChance_night_le_day (accuracy evasion : Rat) (zDiff : Rat)
    (b f : Bool) (hbase : 0 ≤ 80 + 2 * (accuracy - evasion)) :
    hitChance accuracy evasion zDiff b f true ≤ hitChance accuracy evasion zDiff b f false := by
  unfold hitChance
  apply div1000_mono
  unfold hitChancePermille
  apply clampRat_mono (by grind)
  unfold hitRawPermille
  rw [hitModifier_night_eq]
  have hc : (0 : Rat) ≤ (80 + 2 * (accuracy - evasion)) * 10 / 100 := by
    have : (0 : Rat) ≤ (80 + 2 * (accuracy - evasion)) * 10 := by
      apply Rat.mul_nonneg hbase (by grind)
    grind
  have hle : hitModifier zDiff b f false - 10 ≤ hitModifier zDiff b f false := by grind
  have hm := Rat.mul_le_mul_of_nonneg_left hle hc
  have e1 : (80 + 2 * (accuracy - evasion)) * 10 * (hitModifier zDiff b f false - 10) / 100 =
      (80 + 2 * (accuracy - evasion)) * 10 / 100 * (hitModifier zDiff b f false - 10) := by grind
  have e2 : (80 + 2 * (accuracy - evasion)) * 10 * hitModifier zDiff b f false / 100 =
      (80 + 2 * (accuracy - evasion)) * 10 / 100 * hitModifier zDiff b f false := by grind
  rw [e1, e2]
  exact hm

theorem hitChance_mono_accuracy {a1 a2 : Rat} (eva : Rat) (zDiff : Rat)
    (b f n : Bool) (h : a1 ≤ a2) :
    hitChance a1 eva zDiff b f n ≤ hitChance a2 eva zDiff b f n := by
  unfold hitChance
  apply div1000_mono
  unfold hitChancePermille
  apply clampRat_mono (by grind)
  unfold hitRawPermille
  have hm := hitModifier_bounds zDiff b f n
  have hc : (0 : Rat) ≤ hitModifier zDiff b f n * 10 / 100 := by grind
  have hA : (80 + 2 * (a1 - eva)) ≤ (80 + 2 * (a2 - eva)) := by grind
  have hmul := Rat.mul_le_mul_of_nonneg_right hA hc
  have e1 : (80 + 2 * (a1 - eva)) * 10 * hitModifier zDiff b f n / 100 =
      (80 + 2 * (a1 - eva)) * (hitModifier zDiff b f n * 10 / 100) := by grind
  have e2 : (80 + 2 * (a2 - eva)) * 10 * hitModifier zDiff b f n / 100 =
      (80 + 2 * (a2 - eva)) * (hitModifier zDiff b f n * 10 / 100) := by grind
  rw [e1, e2]; exact hmul

theorem hitChance_antitone_evasion {e1 e2 : Rat} (acc : Rat) (zDiff : Rat)
    (b f n : Bool) (h : e1 ≤ e2) :
    hitChance acc e2 zDiff b f n ≤ hitChance acc e1 zDiff b f n := by
  unfold hitChance
  apply div1000_mono
  unfold hitChancePermille
  apply clampRat_mono (by grind)
  unfold hitRawPermille
  have hm := hitModifier_bounds zDiff b f n
  have hA : (80 + 2 * (acc - e2)) ≤ (80 + 2 * (acc - e1)) := by grind
  have hc : (0 : Rat) ≤ hitModifier zDiff b f n * 10 / 100 := by grind
  have hmul := Rat.mul_le_mul_of_nonneg_right hA hc
  have e1' : (80 + 2 * (acc - e2)) * 10 * hitModifier zDiff b f n / 100 =
      (80 + 2 * (acc - e2)) * (hitModifier zDiff b f n * 10 / 100) := by grind
  have e2' : (80 + 2 * (acc - e1)) * 10 * hitModifier zDiff b f n / 100 =
      (80 + 2 * (acc - e1)) * (hitModifier zDiff b f n * 10 / 100) := by grind
  rw [e1', e2']; exact hmul

theorem hitLands_iff (acc eva : Rat) (zDiff : Rat) (b f n : Bool) (roll : Rat) :
    hitLands acc eva zDiff b f n roll = true ↔
      hitChance acc eva zDiff b f n ≥ roll := by
  unfold hitLands; rw [decide_eq_true_iff]

theorem hitLands_inclusive_boundary :
    hitLands 20 20 0 false true true (18 / 25) = true ∧
    hitLands 20 20 0 false true true (721 / 1000) = false := by
  unfold hitLands
  rw [show hitChance 20 20 0 false true true = 18 / 25 from hitChance_night_neutral]
  constructor
  · rw [decide_eq_true_iff]; grind
  · rw [decide_eq_false_iff_not]; grind

theorem hitLands_neutral_boundary :
    hitLands 20 20 0 false true false (719 / 1000) = true ∧
    hitLands 20 20 0 false true false (801 / 1000) = false := by
  unfold hitLands
  rw [show hitChance 20 20 0 false true false = 4 / 5 from hitChance_neutral]
  constructor
  · rw [decide_eq_true_iff]; grind
  · rw [decide_eq_false_iff_not]; grind

/-! ## C4 hit curve, positional and height bonuses (no global night penalty) -/

theorem hitLocBonus_values :
    hitLocBonus false true = 1 ∧
    hitLocBonus false false = 6 / 5 ∧
    hitLocBonus true false = 13 / 10 := by
  unfold hitLocBonus
  refine ⟨?_, ?_, ?_⟩ <;> simp

theorem hitHeightBonus_values :
    hitHeightBonus (-1100) = 0 ∧
    hitHeightBonus (-700) = 1 / 2 ∧
    hitHeightBonus (-300) = 1 ∧
    hitHeightBonus 0 = 1 ∧
    hitHeightBonus 100 = 1 ∧
    hitHeightBonus 300 = 1 / 2 ∧
    hitHeightBonus 500 = 0 ∧
    hitHeightBonus 501 = 0 := by
  unfold hitHeightBonus
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [if_pos (by grind)]
  · rw [if_neg (by grind), if_pos (by grind)]; grind
  · rw [if_neg (by grind), if_pos (by grind)]; grind
  · rw [if_neg (by grind), if_neg (by grind), if_pos (by grind)]
  · rw [if_neg (by grind), if_neg (by grind), if_pos (by grind)]
  · rw [if_neg (by grind), if_neg (by grind), if_neg (by grind), if_pos (by grind)]; grind
  · rw [if_neg (by grind), if_neg (by grind), if_neg (by grind), if_pos (by grind)]; grind
  · rw [if_neg (by grind), if_neg (by grind), if_neg (by grind), if_neg (by grind)]

theorem hitChanceC4_bounds (cbrtArg dz : Rat) (behind front : Bool) :
    3 / 10 ≤ hitChanceC4 cbrtArg dz behind front ∧
      hitChanceC4 cbrtArg dz behind front ≤ 49 / 50 := by
  unfold hitChanceC4
  have h := clampRat_bounds
    (hitHeightBonus dz * hitLocBonus behind front * (cbrtArg + 5)) 30 98 (by grind)
  constructor <;> grind

/-! ## Shield block (`hit.shield_block`) -/

theorem shieldBlockRate_melee {s d : Rat} (h : 0 < s) :
    shieldBlockRate s d true false = s * d := by
  unfold shieldBlockRate
  simp [show ¬ (s ≤ 0) by grind]

theorem shieldBlockRate_bow {s d : Rat} (h : 0 < s) :
    shieldBlockRate s d true true = s * d * (13 / 10) := by
  unfold shieldBlockRate
  simp [show ¬ (s ≤ 0) by grind]

theorem shieldBlockRate_not_facing (s d : Rat) (bow : Bool) :
    shieldBlockRate s d false bow = 0 := by
  unfold shieldBlockRate; simp

theorem shieldBlockRate_nonpos {s d : Rat} (h : s ≤ 0) (facing bow : Bool) :
    shieldBlockRate s d facing bow = 0 := by
  unfold shieldBlockRate; simp [h]

theorem rollShield_eq_perfect_iff {sr d : Rat} {f b : Bool} {rb rp : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    legacyRollShield sr d f b rb rp = .perfect ↔
      rb * 100 < shieldBlockRate sr d f b ∧ rp < legacyShieldConditionalPerfectRate := by
  unfold legacyRollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hb : rb * 100 < shieldBlockRate sr d f b
  · rw [if_pos hb]
    by_cases hp : rp < legacyShieldConditionalPerfectRate
    · rw [if_pos hp]; simp [hb, hp]
    · rw [if_neg hp]; simp [hb, hp]
  · rw [if_neg hb]; simp [hb]

theorem rollShield_eq_succeed_iff {sr d : Rat} {f b : Bool} {rb rp : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    legacyRollShield sr d f b rb rp = .succeed ↔
      rb * 100 < shieldBlockRate sr d f b ∧
        ¬ (rp < legacyShieldConditionalPerfectRate) := by
  unfold legacyRollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hb : rb * 100 < shieldBlockRate sr d f b
  · rw [if_pos hb]
    by_cases hp : rp < legacyShieldConditionalPerfectRate
    · rw [if_pos hp]; simp [hb, hp]
    · rw [if_neg hp]; simp [hb, hp]
  · rw [if_neg hb]; simp [hb]

theorem rollShield_eq_failed_iff {sr d : Rat} {f b : Bool} {rb rp : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    legacyRollShield sr d f b rb rp = .failed ↔ shieldBlockRate sr d f b ≤ rb * 100 := by
  unfold legacyRollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hb : rb * 100 < shieldBlockRate sr d f b
  · rw [if_pos hb]
    have hle : ¬ (shieldBlockRate sr d f b ≤ rb * 100) := by grind
    simp only [hle, iff_false]
    intro heq
    by_cases hp : rp < legacyShieldConditionalPerfectRate
    · rw [if_pos hp] at heq; cases heq
    · rw [if_neg hp] at heq; cases heq
  · rw [if_neg hb]
    have hle : shieldBlockRate sr d f b ≤ rb * 100 := by grind
    simp [hle]

theorem rollShield_failed_of_not_facing (sr d rb rp : Rat) (bow : Bool) :
    legacyRollShield sr d false bow rb rp = .failed := by
  unfold legacyRollShield
  rw [shieldBlockRate_not_facing]
  simp

theorem rollShield_failed_of_nonpos {sr d : Rat} (hs : sr ≤ 0) (f b : Bool)
    (rb rp : Rat) : legacyRollShield sr d f b rb rp = .failed := by
  unfold legacyRollShield
  rw [shieldBlockRate_nonpos hs f b]
  simp

theorem rollShield_perfect_damage : shieldPerfectBlockDamage = 1 := rfl

theorem shieldEffectivePDef_succeed (pDef sp : Rat) :
    shieldEffectivePDef pDef sp .succeed = pDef + sp := by
  unfold shieldEffectivePDef; simp

theorem shieldEffectivePDef_perfect (pDef sp : Rat) :
    shieldEffectivePDef pDef sp .perfect = pDef := by
  unfold shieldEffectivePDef; simp; grind

theorem shieldEffectivePDef_failed (pDef sp : Rat) :
    shieldEffectivePDef pDef sp .failed = pDef := by
  unfold shieldEffectivePDef; simp; grind

theorem rollShield_block_required_for_perfect {sr d : Rat} {f b : Bool} {rb rp : Rat}
    (hp : legacyRollShield sr d f b rb rp = .perfect) :
    rb * 100 < shieldBlockRate sr d f b ∧ rp < legacyShieldConditionalPerfectRate := by
  unfold legacyRollShield at hp
  dsimp only at hp
  by_cases h0 : shieldBlockRate sr d f b ≤ 0
  · rw [if_pos h0] at hp; cases hp
  · rw [if_neg h0] at hp
    by_cases hb : rb * 100 < shieldBlockRate sr d f b
    · rw [if_pos hb] at hp
      by_cases hp' : rp < legacyShieldConditionalPerfectRate
      · rw [if_pos hp'] at hp
        exact ⟨hb, hp'⟩
      · rw [if_neg hp'] at hp; cases hp
    · rw [if_neg hb] at hp; cases hp

theorem rollShield_succeed_mono_rate {sr d : Rat} {f b : Bool} {rb rp : Rat}
    (h1 : 0 < shieldBlockRate sr d f b) (hs : legacyRollShield sr d f b rb rp = .succeed)
    {sr2 : Rat} (hle : shieldBlockRate sr d f b ≤ shieldBlockRate sr2 d f b) :
    legacyRollShield sr2 d f b rb rp = .perfect ∨
      legacyRollShield sr2 d f b rb rp = .succeed := by
  have hs' := (rollShield_eq_succeed_iff (sr := sr) (d := d) (f := f) (b := b)
    (rb := rb) (rp := rp) h1).mp hs
  have h2 : 0 < shieldBlockRate sr2 d f b := by grind
  right
  exact (rollShield_eq_succeed_iff (sr := sr2) (d := d) (f := f) (b := b)
    (rb := rb) (rp := rp) h2).mpr ⟨by grind, hs'.2⟩

theorem shieldChances_zero (d : Rat) (f b : Bool) :
    legacyShieldChances 0 d f b = (0, 0) := by
  unfold legacyShieldChances shieldChancesWith
  rw [shieldBlockRate_nonpos (show (0 : Rat) ≤ 0 by grind) f b]
  simp

theorem shieldChances_bounds (sr d : Rat) (f b : Bool) :
    0 ≤ (legacyShieldChances sr d f b).1 ∧ (legacyShieldChances sr d f b).1 ≤ 1 ∧
    0 ≤ (legacyShieldChances sr d f b).2 ∧
    (legacyShieldChances sr d f b).1 + (legacyShieldChances sr d f b).2 ≤ 1 := by
  unfold legacyShieldChances shieldChancesWith legacyShieldConditionalPerfectRate
  dsimp only
  by_cases h : shieldBlockRate sr d f b ≤ 0
  · rw [if_pos h]; refine ⟨?_, ?_, ?_, ?_⟩ <;> grind
  · rw [if_neg h]
    refine ⟨?_, ?_, ?_, ?_⟩ <;> grind

theorem shieldChances_melee_rate (sr : Rat) (h : 0 < sr) :
    legacyShieldChances sr (101 / 100) true false =
      (min (sr * (101 / 100) / 100) 1 * legacyShieldConditionalPerfectRate,
        min (sr * (101 / 100) / 100) 1 * (1 - legacyShieldConditionalPerfectRate)) := by
  unfold legacyShieldChances shieldChancesWith
  dsimp only
  rw [shieldBlockRate_melee h]
  have hpos : ¬ (sr * (101 / 100) ≤ 0) := by grind
  rw [if_neg hpos]

theorem shieldChances_known_values :
    legacyShieldChances 0 (101 / 100) true true = (0, 0) ∧
    legacyShieldChances 20 (101 / 100) true false = (101 / 12500, 606 / 3125) ∧
    legacyShieldChances 20 (101 / 100) true true = (1313 / 125000, 3939 / 15625) ∧
    legacyShieldChances 5 (101 / 100) true false = (101 / 50000, 303 / 6250) ∧
    legacyShieldChances 5 (101 / 100) true true = (1313 / 500000, 3939 / 62500) ∧
    legacyShieldChances 40 (101 / 100) true false = (101 / 6250, 1212 / 3125) ∧
    legacyShieldChances 40 (101 / 100) true true = (1313 / 62500, 7878 / 15625) ∧
    legacyShieldChances 200 (101 / 100) true false = (1 / 25, 24 / 25) ∧
    shieldChancesWith 0 20 (101 / 100) true false = (0, 101 / 500) ∧
    shieldChancesWith 1 20 (101 / 100) true false = (101 / 500, 0) ∧
    shieldChancesWith (8 / 100) 20 (101 / 100) true false = (101 / 6250, 2323 / 12500) ∧
    shieldChancesWith (10 / 100) 20 (101 / 100) true false = (101 / 5000, 909 / 5000) := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact shieldChances_zero (101 / 100) true true
  · rw [shieldChances_melee_rate 20 (by grind : (0 : Rat) < 20)]
    have hmin : min ((20 * (101 / 100) : Rat) / 100) 1 = 101 / 500 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · unfold legacyShieldChances shieldChancesWith
    dsimp only
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 20)]
    have hpos : ¬ ((20 * (101 / 100) * (13 / 10) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((20 * (101 / 100) * (13 / 10) : Rat)) / 100) 1 = 1313 / 5000 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · rw [shieldChances_melee_rate 5 (by grind : (0 : Rat) < 5)]
    have hmin : min ((5 * (101 / 100) : Rat) / 100) 1 = 101 / 2000 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · unfold legacyShieldChances shieldChancesWith
    dsimp only
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 5)]
    have hpos : ¬ ((5 * (101 / 100) * (13 / 10) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((5 * (101 / 100) * (13 / 10) : Rat)) / 100) 1 = 1313 / 20000 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · rw [shieldChances_melee_rate 40 (by grind : (0 : Rat) < 40)]
    have hmin : min ((40 * (101 / 100) : Rat) / 100) 1 = 101 / 250 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · unfold legacyShieldChances shieldChancesWith
    dsimp only
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 40)]
    have hpos : ¬ ((40 * (101 / 100) * (13 / 10) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((40 * (101 / 100) * (13 / 10) : Rat)) / 100) 1 = 1313 / 2500 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · unfold legacyShieldChances shieldChancesWith
    dsimp only
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 200)]
    have hpos : ¬ ((200 * (101 / 100) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((200 * (101 / 100) : Rat)) / 100) 1 = 1 := by grind
    rw [hmin]; unfold legacyShieldConditionalPerfectRate; apply Prod.ext <;> grind
  · unfold shieldChancesWith
    dsimp only
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]
    have hpos : ¬ ((20 * (101 / 100) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((20 * (101 / 100) : Rat)) / 100) 1 = 101 / 500 := by grind
    rw [hmin]; apply Prod.ext <;> grind
  · unfold shieldChancesWith
    dsimp only
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]
    have hpos : ¬ ((20 * (101 / 100) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((20 * (101 / 100) : Rat)) / 100) 1 = 101 / 500 := by grind
    rw [hmin]; apply Prod.ext <;> grind
  · unfold shieldChancesWith
    dsimp only
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]
    have hpos : ¬ ((20 * (101 / 100) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((20 * (101 / 100) : Rat)) / 100) 1 = 101 / 500 := by grind
    rw [hmin]; apply Prod.ext <;> grind
  · unfold shieldChancesWith
    dsimp only
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]
    have hpos : ¬ ((20 * (101 / 100) : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((20 * (101 / 100) : Rat)) / 100) 1 = 101 / 500 := by grind
    rw [hmin]; apply Prod.ext <;> grind

theorem rollShield_known_outcomes :
    legacyRollShield 20 (101 / 100) true false (1 / 2) 0 = .failed ∧
    legacyRollShield 20 (101 / 100) true false (1 / 10) (3 / 100) = .perfect ∧
    legacyRollShield 20 (101 / 100) true false (1 / 10) (4 / 100) = .succeed ∧
    legacyRollShield 20 (101 / 100) true false (1 / 10) (96 / 100) = .succeed ∧
    legacyRollShield 20 (101 / 100) true false (101 / 500) 0 = .failed ∧
    legacyRollShield 20 (101 / 100) true false (1 / 10) (1 / 25) = .succeed ∧
    legacyRollShield 80 (11 / 10) false false 0 0 = .failed ∧
    legacyRollShield 20 (101 / 100) true true (1 / 5) (3 / 100) = .perfect ∧
    legacyRollShield 20 (51 / 25) true false (4 / 5) 0 = .failed := by
  have hmelee : shieldBlockRate 20 (101 / 100) true false = 101 / 5 := by
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; grind
  have hmelee' : 0 < shieldBlockRate 20 (101 / 100) true false := by rw [hmelee]; grind
  have hbow : shieldBlockRate 20 (101 / 100) true true = 1313 / 50 := by
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 20)]; grind
  have hbow' : 0 < shieldBlockRate 20 (101 / 100) true true := by rw [hbow]; grind
  have hslow : shieldBlockRate 20 (51 / 25) true false = 204 / 5 := by
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; grind
  have hslow' : 0 < shieldBlockRate 20 (51 / 25) true false := by rw [hslow]; grind
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [rollShield_eq_failed_iff hmelee']; rw [hmelee]; grind
  · rw [rollShield_eq_perfect_iff hmelee']; rw [hmelee]; unfold legacyShieldConditionalPerfectRate; grind
  · rw [rollShield_eq_succeed_iff hmelee']; rw [hmelee]; unfold legacyShieldConditionalPerfectRate; grind
  · rw [rollShield_eq_succeed_iff hmelee']; rw [hmelee]; unfold legacyShieldConditionalPerfectRate; grind
  · rw [rollShield_eq_failed_iff hmelee']; rw [hmelee]; grind
  · rw [rollShield_eq_succeed_iff hmelee']; rw [hmelee]; unfold legacyShieldConditionalPerfectRate; grind
  · exact rollShield_failed_of_not_facing 80 (11 / 10) 0 0 false
  · rw [rollShield_eq_perfect_iff hbow']; rw [hbow]; unfold legacyShieldConditionalPerfectRate; grind
  · rw [rollShield_eq_failed_iff hslow']; rw [hslow]; grind

/-! ## Blow land (`hit.blow_land`) -/

theorem blowLandChance_cond0 (dex rateMul : Rat) (behind front : Bool) :
    legacyBlowLandChance 0 dex rateMul behind front = 100 := by
  unfold legacyBlowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((0 &&& 8) ≠ 0 ∧ !behind) := by
    have h0 : (0 &&& 8) = 0 := by decide
    simp [h0]
  have h2 : (0 &&& 16) = 0 := by decide
  rw [if_neg h1, if_pos h2]

theorem blowLandChance_cond8_behind (dex rateMul : Rat) (front : Bool) :
    legacyBlowLandChance 8 dex rateMul true front = 100 := by
  unfold legacyBlowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((8 &&& 8) ≠ 0 ∧ !true) := by decide
  have h2 : (8 &&& 16) = 0 := by decide
  rw [if_neg h1, if_pos h2]

theorem blowLandChance_cond8_front (dex rateMul : Rat) :
    legacyBlowLandChance 8 dex rateMul false false = 0 := by
  unfold legacyBlowLandChance blowCondBehind blowCondCrit
  have h1 : ((8 &&& 8) ≠ 0 ∧ !false) := by decide
  rw [if_pos h1]

theorem blowLandChance_cond16 (dex rateMul : Rat) (behind front : Bool) :
    legacyBlowLandChance 16 dex rateMul behind front =
      max 0 (legacyBlowBaseChance behind front * (1 + (dex - 20) / 100) * rateMul) := by
  unfold legacyBlowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((16 &&& 8) ≠ 0 ∧ !behind) := by
    have h0 : (16 &&& 8) = 0 := by decide
    simp [h0]
  have h2 : ¬ ((16 &&& 16) = 0) := by decide
  rw [if_neg h1, if_neg h2]

theorem blowLandChance_cond24_behind (dex rateMul : Rat) (front : Bool) :
    legacyBlowLandChance 24 dex rateMul true front =
      max 0 (legacyBlowBaseChance true front * (1 + (dex - 20) / 100) * rateMul) := by
  unfold legacyBlowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((24 &&& 8) ≠ 0 ∧ !true) := by decide
  have h2 : ¬ ((24 &&& 16) = 0) := by decide
  rw [if_neg h1, if_neg h2]

theorem blowLandChance_cond24_side (dex rateMul : Rat) :
    legacyBlowLandChance 24 dex rateMul false false = 0 := by
  unfold legacyBlowLandChance blowCondBehind blowCondCrit
  have h1 : ((24 &&& 8) ≠ 0 ∧ !false) := by decide
  rw [if_pos h1]

theorem blowLandChance_nonneg (cond : Nat) (dex rateMul : Rat) (behind front : Bool) :
    0 ≤ legacyBlowLandChance cond dex rateMul behind front := by
  unfold legacyBlowLandChance
  by_cases h1 : (cond &&& blowCondBehind) ≠ 0 ∧ !behind
  · rw [if_pos h1]; grind
  · rw [if_neg h1]
    by_cases h2 : (cond &&& blowCondCrit) = 0
    · rw [if_pos h2]; grind
    · rw [if_neg h2]; grind

theorem blowBaseChance_nonneg (behind front : Bool) : 0 ≤ legacyBlowBaseChance behind front := by
  unfold legacyBlowBaseChance
  by_cases hb : behind = true <;> by_cases hf : front = true <;> simp [hb, hf] <;> grind

theorem max0_mul_mono {B r1 r2 : Rat} (hB : 0 ≤ B) (h : r1 ≤ r2) :
    max 0 (B * r1) ≤ max 0 (B * r2) := by
  by_cases h1 : 0 ≤ B * r1
  · have h2 : 0 ≤ B * r2 := by
      have hm := Rat.mul_le_mul_of_nonneg_left h hB
      grind
    have e1 : max 0 (B * r1) = B * r1 := by grind
    have e2 : max 0 (B * r2) = B * r2 := by grind
    rw [e1, e2]; exact Rat.mul_le_mul_of_nonneg_left h hB
  · have e1 : max 0 (B * r1) = 0 := by grind
    rw [e1]
    exact (show (0 : Rat) ≤ max 0 (B * r2) by grind)

theorem blowLandChance_mono_rateMul {cond : Nat} {dex r1 r2 : Rat} {behind front : Bool}
    (h : r1 ≤ r2) (hbase : 0 ≤ legacyBlowBaseChance behind front * (1 + (dex - 20) / 100)) :
    legacyBlowLandChance cond dex r1 behind front ≤ legacyBlowLandChance cond dex r2 behind front := by
  unfold legacyBlowLandChance
  by_cases h1 : (cond &&& blowCondBehind) ≠ 0 ∧ !behind
  · rw [if_pos h1, if_pos h1]; grind
  · rw [if_neg h1, if_neg h1]
    by_cases h2 : (cond &&& blowCondCrit) = 0
    · rw [if_pos h2, if_pos h2]; grind
    · rw [if_neg h2, if_neg h2]
      have hm := max0_mul_mono (B := legacyBlowBaseChance behind front * (1 + (dex - 20) / 100)) hbase h
      have e1 : legacyBlowBaseChance behind front * (1 + (dex - 20) / 100) * r1 =
          (legacyBlowBaseChance behind front * (1 + (dex - 20) / 100)) * r1 := by grind
      have e2 : legacyBlowBaseChance behind front * (1 + (dex - 20) / 100) * r2 =
          (legacyBlowBaseChance behind front * (1 + (dex - 20) / 100)) * r2 := by grind
      rw [e1, e2]; exact hm

theorem blowLandChance_known_values :
    legacyBlowLandChance 0 20 1 true false = 100 ∧
    legacyBlowLandChance 8 20 1 true false = 100 ∧
    legacyBlowLandChance 8 20 1 false true = 0 ∧
    legacyBlowLandChance 16 20 1 true false = 70 ∧
    legacyBlowLandChance 16 20 1 false false = 60 ∧
    legacyBlowLandChance 16 20 1 false true = 50 ∧
    legacyBlowLandChance 24 20 1 true false = 70 ∧
    legacyBlowLandChance 24 20 1 false false = 0 ∧
    legacyBlowLandChance 16 30 1 true false = 77 ∧
    legacyBlowLandChance 16 30 1 false false = 66 ∧
    legacyBlowLandChance 16 30 1 false true = 55 ∧
    legacyBlowLandChance 16 10 1 true false = 63 ∧
    legacyBlowLandChance 16 30 (3 / 2) true false = 231 / 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact blowLandChance_cond0 20 1 true false
  · exact blowLandChance_cond8_behind 20 1 false
  · exact blowLandChance_cond8_front 20 1
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond24_behind]; unfold legacyBlowBaseChance; simp; grind
  · exact blowLandChance_cond24_side 20 1
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind

theorem blowLands_eq_true_iff (cond : Nat) (dex rateMul : Rat) (behind front : Bool)
    (roll : Rat) :
    legacyBlowLands cond dex rateMul behind front roll = true ↔
      legacyBlowLandChance cond dex rateMul behind front > 0 ∧
        ((cond &&& blowCondCrit) = 0 ∨
          legacyBlowLandChance cond dex rateMul behind front ≥ roll * 100) := by
  unfold legacyBlowLands
  by_cases h : legacyBlowLandChance cond dex rateMul behind front ≤ 0
  · rw [if_pos h]; constructor
    · intro hf; cases hf
    · intro hh; have := hh.1; grind
  · rw [if_neg h]
    have hpos : 0 < legacyBlowLandChance cond dex rateMul behind front := by grind
    by_cases hc : (cond &&& blowCondCrit) = 0
    · rw [if_pos hc]; simp [hpos, hc]
    · rw [if_neg hc, decide_eq_true_iff]
      constructor
      · intro hge; exact ⟨hpos, Or.inr hge⟩
      · rintro ⟨_, hge | hge⟩
        · exact absurd hge hc
        · exact hge

theorem blowLands_none_auto (dex rateMul roll : Rat) (behind front : Bool) :
    legacyBlowLands 0 dex rateMul behind front roll = true := by
  rw [blowLands_eq_true_iff, blowLandChance_cond0]
  constructor <;> grind

theorem blowLands_behind_only_front_fails (dex rateMul roll : Rat) :
    legacyBlowLands 8 dex rateMul false false roll = false := by
  unfold legacyBlowLands
  rw [blowLandChance_cond8_front]
  simp

theorem blowLands_crit_roll_known :
    legacyBlowLands 16 30 1 true false (769 / 1000) = true ∧
    legacyBlowLands 16 30 1 true false (771 / 1000) = false ∧
    legacyBlowLands 16 30 1 true false (77 / 100) = true := by
  have hc : legacyBlowLandChance 16 30 1 true false = 77 := by
    rw [blowLandChance_cond16]; unfold legacyBlowBaseChance; simp; grind
  refine ⟨?_, ?_, ?_⟩
  · rw [blowLands_eq_true_iff, hc]; constructor <;> grind
  · cases h : legacyBlowLands 16 30 1 true false (771 / 1000) with
    | false => rfl
    | true =>
      rw [blowLands_eq_true_iff, hc] at h
      rcases h with ⟨_, hh | hh⟩
      · unfold blowCondCrit at hh; exact absurd hh (by decide)
      · grind
  · rw [blowLands_eq_true_iff, hc]; constructor <;> grind

/-! ## Damage rounding and minimum damage (`damage.rounding_and_minimum`) -/

theorem jsRound_eq_of_bounds {x : Rat} {n : Int}
    (h1 : (n : Rat) - 1 / 2 ≤ x) (h2 : x < (n : Rat) + 1 / 2) : jsRound x = n := by
  rw [jsRound_eq_roundHalfUp]; exact roundHalfUp_eq_of_bounds h1 h2

theorem jsRound_known_values :
    jsRound (2 / 5) = 0 ∧ jsRound (49 / 100) = 0 ∧ jsRound (1 / 2) = 1 ∧
    jsRound (51 / 100) = 1 ∧ jsRound (3 / 5) = 1 ∧ jsRound (3 / 2) = 2 ∧
    jsRound (5 / 2) = 3 ∧ jsRound (-3 / 5) = -1 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> apply jsRound_eq_of_bounds <;> grind

theorem nativeDamage_known_values :
    nativeDamage (2 / 5) = 0 ∧ nativeDamage (1 / 2) = 1 ∧
    nativeDamage (3 / 2) = 2 ∧ nativeDamage (-3 / 5) = 0 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · unfold nativeDamage roundDamage; rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; decide
  · unfold nativeDamage roundDamage; rw [jsRound_eq_of_bounds (n := 1) (by grind) (by grind)]; decide
  · unfold nativeDamage roundDamage; rw [jsRound_eq_of_bounds (n := 2) (by grind) (by grind)]; decide
  · unfold nativeDamage roundDamage; rw [jsRound_eq_of_bounds (n := -1) (by grind) (by grind)]; decide

theorem c4MinDamage_known_values :
    c4MinDamage (2 / 5) = 1 ∧ c4MinDamage (49 / 100) = 1 ∧
    c4MinDamage (1 / 2) = 1 ∧ c4MinDamage 0 = 0 ∧ c4MinDamage (-3 / 5) = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · unfold c4MinDamage roundDamage; rw [if_pos (by grind)]
    rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; decide
  · unfold c4MinDamage roundDamage; rw [if_pos (by grind)]
    rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; decide
  · unfold c4MinDamage roundDamage; rw [if_pos (by grind)]
    rw [jsRound_eq_of_bounds (n := 1) (by grind) (by grind)]; decide
  · unfold c4MinDamage; rw [if_neg (by grind)]
  · unfold c4MinDamage; rw [if_neg (by grind)]

theorem nativeDamage_le_c4MinDamage (raw : Rat) :
    nativeDamage raw ≤ c4MinDamage raw := by
  unfold nativeDamage c4MinDamage roundDamage
  by_cases h : 0 < raw
  · rw [if_pos h]
    exact (show max 0 (jsRound raw) ≤ max 1 (jsRound raw) by grind)
  · rw [if_neg h]
    unfold jsRound
    have hlt : Rat.floor (raw + 1 / 2) < 1 := by
      rw [Rat.floor_lt_iff]; grind
    have hle : Rat.floor (raw + 1 / 2) ≤ 0 := by omega
    grind

theorem magicHalfDamage_ge_one (raw : Rat) : 1 ≤ magicHalfDamage raw := by
  unfold magicHalfDamage; grind

theorem magicHalfDamage_known_values :
    magicHalfDamage 0 = 1 ∧ magicHalfDamage (1 / 2) = 1 ∧
    magicHalfDamage (3 / 2) = 1 ∧ magicHalfDamage (12 / 5) = 1 ∧
    magicHalfDamage 101 = 51 ∧ magicHalfDamage 103 = 52 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold magicHalfDamage; rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; decide
  · unfold magicHalfDamage; rw [jsRound_eq_of_bounds (n := 0) (by grind) (by grind)]; decide
  · unfold magicHalfDamage; rw [jsRound_eq_of_bounds (n := 1) (by grind) (by grind)]; decide
  · unfold magicHalfDamage; rw [jsRound_eq_of_bounds (n := 1) (by grind) (by grind)]; decide
  · unfold magicHalfDamage; rw [jsRound_eq_of_bounds (n := 51) (by grind) (by grind)]; decide
  · unfold magicHalfDamage; rw [jsRound_eq_of_bounds (n := 52) (by grind) (by grind)]; decide

theorem magicResistedDamage_one : magicResistedDamage = 1 := rfl
theorem magicFailureDamageC4_one : magicFailureDamageC4 = 1 := rfl

theorem reflectionRedirect_le (damage percent : Nat) :
    reflectionRedirect damage percent ≤ damage := by
  unfold reflectionRedirect; grind

theorem reflectionRedirect_known_values :
    reflectionRedirect 99 9 = 8 ∧ reflectionRedirect 100 20 = 20 ∧
    reflectionRedirect 100 100 = 100 ∧ reflectionRedirect 10 200 = 10 ∧
    reflectionRedirect 0 50 = 0 := by decide

/-! ## Spread and melee raw damage (`damage.physical_formula`) -/

theorem ratFloor_eq_of_bounds {x : Rat} {n : Int}
    (h1 : (n : Rat) ≤ x) (h2 : x < (n : Rat) + 1) : Rat.floor x = n := by
  have hlt : Rat.floor x < n + 1 := by rw [Rat.floor_lt_iff]; push_cast; exact h2
  have hge : n ≤ Rat.floor x := by rw [Rat.le_floor_iff]; push_cast; exact h1
  omega

theorem spreadMultiplier_half (n : Nat) : spreadMultiplier n (1 / 2) = 1 := by
  unfold spreadMultiplier
  rw [clampRat_eq_of_mem (by grind : (0 : Rat) ≤ 1 / 2) (by grind : (1 / 2 : Rat) ≤ 1)]
  push_cast; grind

theorem spreadMultiplier_0 (n : Nat) : spreadMultiplier n 0 = 1 - (n : Rat) / 100 := by
  unfold spreadMultiplier
  rw [clampRat_eq_of_mem (by grind : (0 : Rat) ≤ 0) (by grind : (0 : Rat) ≤ 1)]
  push_cast; grind

theorem spreadMultiplier_quarter_20 : spreadMultiplier 20 (1 / 4) = 9 / 10 := by
  unfold spreadMultiplier
  rw [clampRat_eq_of_mem (by grind : (0 : Rat) ≤ 1 / 4) (by grind : (1 / 4 : Rat) ≤ 1)]
  push_cast; grind

theorem spreadMultiplier_threequarter_20 : spreadMultiplier 20 (3 / 4) = 11 / 10 := by
  unfold spreadMultiplier
  rw [clampRat_eq_of_mem (by grind : (0 : Rat) ≤ 3 / 4) (by grind : (3 / 4 : Rat) ≤ 1)]
  push_cast; grind

theorem meleeRawDamage_half (pAtk : Rat) (pAtkRnd : Nat) (pDef : Rat) (critical : Bool)
    (soulshot : Bool) (skillPower critMul critAdd : Rat) :
    meleeRawDamage pAtk pAtkRnd pDef critical soulshot skillPower critMul critAdd (1 / 2) =
      (let base := meleeBase pAtk skillPower soulshot
       let defence := safePDef pDef
       if critical then 2 * max 0 critMul * (70 * base / defence) + (critAdd * 70) / defence
       else 70 * base / defence) := by
  unfold meleeRawDamage
  rw [spreadMultiplier_half]
  simp

theorem meleeRawDamage_known_values :
    meleeRawDamage 100 10 50 false false 0 1 0 (1 / 2) = 140 ∧
    meleeRawDamage 100 10 50 true false 0 1 0 (1 / 2) = 280 ∧
    meleeRawDamage 100 10 50 true false 0 (3 / 2) 609 (1 / 2) = 6363 / 5 ∧
    meleeRawDamage 100 10 50 false true 0 1 0 (1 / 2) = 280 ∧
    meleeRawDamage 100 10 50 true true 0 1 0 (1 / 2) = 560 ∧
    meleeRawDamage 100 10 0 false false 0 1 0 (1 / 2) = 7000 ∧
    meleeRawDamage 100 10 (-20) false false 0 1 0 (1 / 2) = 7000 ∧
    meleeRawDamage 100 10 50 false false (-50) 1 0 (1 / 2) = 140 ∧
    meleeRawDamage 100 10 50 false false 80 1 0 (1 / 2) = 252 ∧
    meleeRawDamage 4 30 39 false false 0 1 0 (1 / 2) = 280 / 39 ∧
    meleeRawDamage 100 20 80 false false 0 1 0 0 = 70 ∧
    meleeRawDamage 100 20 80 false false 0 1 0 (1 / 4) = 315 / 4 ∧
    meleeRawDamage 100 20 80 false false 0 1 0 (1 / 2) = 175 / 2 ∧
    meleeRawDamage 100 20 80 false false 0 1 0 (3 / 4) = 385 / 4 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals first
    | (unfold meleeRawDamage; rw [spreadMultiplier_half]; unfold meleeBase safePDef; simp; grind)
    | (unfold meleeRawDamage; rw [spreadMultiplier_0 20]; unfold meleeBase safePDef; simp; grind)
    | (unfold meleeRawDamage; rw [spreadMultiplier_quarter_20]; unfold meleeBase safePDef; simp; grind)
    | (unfold meleeRawDamage; rw [spreadMultiplier_threequarter_20]; unfold meleeBase safePDef; simp; grind)

theorem meleeCrit_double (pAtk : Rat) (pAtkRnd : Nat) (pDef : Rat) (soulshot : Bool)
    (skillPower spreadRoll : Rat) :
    meleeRawDamage pAtk pAtkRnd pDef true soulshot skillPower 1 0 spreadRoll =
      2 * meleeRawDamage pAtk pAtkRnd pDef false soulshot skillPower 1 0 spreadRoll := by
  unfold meleeRawDamage
  simp
  grind

theorem melee_anger_irrelevant_when_nocrit (pAtk : Rat) (pAtkRnd : Nat) (pDef : Rat)
    (soulshot : Bool) (skillPower critMul critAdd anger spreadRoll : Rat) :
    meleeRawDamage pAtk pAtkRnd pDef false soulshot skillPower critMul (critAdd + anger) spreadRoll =
      meleeRawDamage pAtk pAtkRnd pDef false soulshot skillPower critMul critAdd spreadRoll := by
  unfold meleeRawDamage; simp

theorem safePDef_guard (p : Rat) : safePDef p = if p ≤ 0 then 1 else p := rfl
theorem safePDef_nonpos {p : Rat} (h : p ≤ 0) : safePDef p = 1 := by
  unfold safePDef; rw [if_pos h]
theorem safePDef_pos {p : Rat} (h : 0 < p) : safePDef p = p := by
  unfold safePDef; rw [if_neg (by grind)]

/-! ## Blow raw damage (`damage.blow_formula`) -/

theorem clamp01_eq {r : Rat} (h0 : 0 ≤ r) (h1 : r ≤ 1) : clampRat r 0 1 = r :=
  clampRat_eq_of_mem h0 h1

theorem blowRawDamage_known_values :
    legacyBlowRawDamage 100 10 50 50 false 1 0 (1 / 2) = 215 ∧
    legacyBlowRawDamage 100 10 50 50 false (3 / 2) 100 (1 / 2) = 1230 ∧
    legacyBlowRawDamage 100 10 50 50 false (23 / 20) 857 (1 / 2) = 40226 / 5 ∧
    legacyBlowRawDamage 100 10 50 50 true 1 0 (1 / 2) = 355 ∧
    legacyBlowRawDamage 100 10 50 50 true (3 / 2) 100 (1 / 2) = 1440 ∧
    legacyBlowRawDamage 100 10 50 50 false 1 0 0 = 210 ∧
    legacyBlowRawDamage 100 10 50 50 false 1 0 1 = 220 ∧
    legacyBlowRawDamage 100 10 0 50 false 1 0 (1 / 2) = 10505 ∧
    legacyBlowRawDamage 100 10 50 0 false 1 0 (1 / 2) = 145 ∧
    legacyBlowRawDamage 100 10 50 200 false 1 0 (1 / 2) = 425 ∧
    legacyBlowRawDamage 100 20 80 40 false (3 / 2) 10 (1 / 4) = 393 / 160 * 100 ∧
    legacyBlowRawDamage 100 20 80 0 false 1 0 (1 / 2) = 195 / 2 ∧
    legacyBlowRawDamage 100 20 80 40 true (3 / 2) 10 (99 / 100) = 15667 / 40 ∧
    legacyBlowRawDamage 50 0 40 10 false 1 0 0 = 105 ∧
    legacyBlowRawDamage 100 20 80 0 false 1 0 (3 / 4) = 205 / 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals first
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; simp; grind)
    | (unfold legacyBlowRawDamage; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold legacyBlowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)

theorem blowRawDamage_nonneg {pAtk pDef power : Rat} {pAtkRnd : Nat} {soulshot : Bool}
    {critMul critAdd rngRoll : Rat}
    (hAtk : 0 ≤ pAtk) (hPower : 0 ≤ power) (hCritAdd : 0 ≤ critAdd) :
    0 ≤ legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul critAdd rngRoll := by
  unfold legacyBlowRawDamage
  dsimp only
  have hbase : 0 ≤ pAtk * (if soulshot = true then 2 else 1) + power := by
    have h2 : (0 : Rat) ≤ (if soulshot = true then 2 else 1) := by split <;> grind
    have h3 := Rat.mul_nonneg hAtk h2
    grind
  have hcrit : 0 ≤ max 0 critMul := by grind
  have hdmg : 0 ≤ max 0 critMul * (pAtk * (if soulshot = true then 2 else 1) + power) +
      critAdd * (13 / 2) := by
    have h3 := Rat.mul_nonneg hcrit hbase
    have h4 := Rat.mul_nonneg hCritAdd (show (0 : Rat) ≤ 13 / 2 by grind)
    grind
  have hden : 0 < max 1 pDef := by grind
  have h70 : 0 ≤ 70 * (max 0 critMul * (pAtk * (if soulshot = true then 2 else 1) + power) +
      critAdd * (13 / 2)) := by
    have h5 := Rat.mul_nonneg (show (0 : Rat) ≤ 70 by grind) hdmg
    grind
  have hinv : 0 < (max 1 pDef)⁻¹ := Rat.inv_pos.mpr hden
  have hterm1 : 0 ≤ 70 * (max 0 critMul * (pAtk * (if soulshot = true then 2 else 1) + power) +
      critAdd * (13 / 2)) / max 1 pDef := by
    have hm := Rat.mul_nonneg h70 (show (0 : Rat) ≤ (max 1 pDef)⁻¹ from by grind)
    grind
  have hclamp : 0 ≤ clampRat rngRoll 0 1 := (clampRat_bounds rngRoll 0 1 (by grind)).1
  have hnat : (0 : Rat) ≤ (pAtkRnd : Rat) := by exact_mod_cast Nat.zero_le pAtkRnd
  have hterm2 : 0 ≤ (pAtkRnd : Rat) * clampRat rngRoll 0 1 := Rat.mul_nonneg hnat hclamp
  grind

theorem blowRawDamage_mono_pAtk {pAtk1 pAtk2 pDef power : Rat} (pAtkRnd : Nat) (soulshot : Bool) {critMul critAdd rngRoll : Rat} (h : pAtk1 ≤ pAtk2) :
    legacyBlowRawDamage pAtk1 pAtkRnd pDef power soulshot critMul critAdd rngRoll ≤
    legacyBlowRawDamage pAtk2 pAtkRnd pDef power soulshot critMul critAdd rngRoll := by
  unfold legacyBlowRawDamage
  dsimp only
  have h2 : (0 : Rat) ≤ (if soulshot = true then 2 else 1) := by split <;> grind
  have hbase : pAtk1 * (if soulshot = true then 2 else 1) + power ≤
      pAtk2 * (if soulshot = true then 2 else 1) + power := by
    have hb := Rat.mul_le_mul_of_nonneg_right h h2
    grind
  have hcrit : (0 : Rat) ≤ max 0 critMul := by grind
  have hdmg : max 0 critMul * (pAtk1 * (if soulshot = true then 2 else 1) + power) +
      critAdd * (13 / 2) ≤ max 0 critMul *
        (pAtk2 * (if soulshot = true then 2 else 1) + power) + critAdd * (13 / 2) := by
    have hm := Rat.mul_le_mul_of_nonneg_left hbase hcrit
    grind
  have hden : 0 < max 1 pDef := by grind
  have hinv : 0 < (max 1 pDef)⁻¹ := Rat.inv_pos.mpr hden
  have h70 := Rat.mul_le_mul_of_nonneg_left hdmg (show (0 : Rat) ≤ 70 by grind)
  have hdiv := Rat.mul_le_mul_of_nonneg_right h70
    (show (0 : Rat) ≤ (max 1 pDef)⁻¹ from by grind)
  grind

theorem blowRawDamage_mono_power {pAtk pDef power1 power2 : Rat} (pAtkRnd : Nat)
    (soulshot : Bool) {critMul critAdd rngRoll : Rat} (h : power1 ≤ power2) :
    legacyBlowRawDamage pAtk pAtkRnd pDef power1 soulshot critMul critAdd rngRoll ≤
    legacyBlowRawDamage pAtk pAtkRnd pDef power2 soulshot critMul critAdd rngRoll := by
  unfold legacyBlowRawDamage
  dsimp only
  have hbase : pAtk * (if soulshot = true then 2 else 1) + power1 ≤
      pAtk * (if soulshot = true then 2 else 1) + power2 := by grind
  have hcrit : (0 : Rat) ≤ max 0 critMul := by grind
  have hdmg : max 0 critMul * (pAtk * (if soulshot = true then 2 else 1) + power1) +
      critAdd * (13 / 2) ≤ max 0 critMul *
        (pAtk * (if soulshot = true then 2 else 1) + power2) + critAdd * (13 / 2) := by
    have hm := Rat.mul_le_mul_of_nonneg_left hbase hcrit
    grind
  have hden : 0 < max 1 pDef := by grind
  have hinv : 0 < (max 1 pDef)⁻¹ := Rat.inv_pos.mpr hden
  have h70 := Rat.mul_le_mul_of_nonneg_left hdmg (show (0 : Rat) ≤ 70 by grind)
  have hdiv := Rat.mul_le_mul_of_nonneg_right h70
    (show (0 : Rat) ≤ (max 1 pDef)⁻¹ from by grind)
  grind

theorem blowRawDamage_mono_critMul {pAtk pDef power : Rat} (pAtkRnd : Nat)
    (soulshot : Bool) {critAdd rngRoll critMul1 critMul2 : Rat}
    (hbase : 0 ≤ pAtk * (if soulshot = true then 2 else 1) + power)
    (h : critMul1 ≤ critMul2) :
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul1 critAdd rngRoll ≤
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul2 critAdd rngRoll := by
  unfold legacyBlowRawDamage
  dsimp only
  have hmax : max 0 critMul1 ≤ max 0 critMul2 := by grind
  have hdmg : max 0 critMul1 * (pAtk * (if soulshot = true then 2 else 1) + power) +
      critAdd * (13 / 2) ≤ max 0 critMul2 *
        (pAtk * (if soulshot = true then 2 else 1) + power) + critAdd * (13 / 2) := by
    have hm := Rat.mul_le_mul_of_nonneg_right hmax hbase
    grind
  have hden : 0 < max 1 pDef := by grind
  have hinv : 0 < (max 1 pDef)⁻¹ := Rat.inv_pos.mpr hden
  have h70 := Rat.mul_le_mul_of_nonneg_left hdmg (show (0 : Rat) ≤ 70 by grind)
  have hdiv := Rat.mul_le_mul_of_nonneg_right h70
    (show (0 : Rat) ≤ (max 1 pDef)⁻¹ from by grind)
  grind

theorem blowRawDamage_mono_critAdd {pAtk pDef power : Rat} (pAtkRnd : Nat)
    (soulshot : Bool) {critMul rngRoll critAdd1 critAdd2 : Rat} (h : critAdd1 ≤ critAdd2) :
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul critAdd1 rngRoll ≤
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul critAdd2 rngRoll := by
  unfold legacyBlowRawDamage
  dsimp only
  have hadd : critAdd1 * (13 / 2) ≤ critAdd2 * (13 / 2) := by
    have := Rat.mul_le_mul_of_nonneg_right h (show (0 : Rat) ≤ 13 / 2 by grind)
    grind
  have hdmg : max 0 critMul * (pAtk * (if soulshot = true then 2 else 1) + power) +
      critAdd1 * (13 / 2) ≤ max 0 critMul *
        (pAtk * (if soulshot = true then 2 else 1) + power) + critAdd2 * (13 / 2) := by
    grind
  have hden : 0 < max 1 pDef := by grind
  have hinv : 0 < (max 1 pDef)⁻¹ := Rat.inv_pos.mpr hden
  have h70 := Rat.mul_le_mul_of_nonneg_left hdmg (show (0 : Rat) ≤ 70 by grind)
  have hdiv := Rat.mul_le_mul_of_nonneg_right h70
    (show (0 : Rat) ≤ (max 1 pDef)⁻¹ from by grind)
  grind

theorem blowRawDamage_mono_rng {pAtk pDef power : Rat} (pAtkRnd : Nat) (soulshot : Bool)
    {critMul critAdd r1 r2 : Rat} (h : r1 ≤ r2) :
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul critAdd r1 ≤
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul critAdd r2 := by
  unfold legacyBlowRawDamage
  dsimp only
  have hc : clampRat r1 0 1 ≤ clampRat r2 0 1 := clampRat_mono (by grind) h
  have hnat : (0 : Rat) ≤ (pAtkRnd : Rat) := by exact_mod_cast Nat.zero_le pAtkRnd
  have hm := Rat.mul_le_mul_of_nonneg_left hc hnat
  grind

theorem blowRawDamage_rng_bounds (pAtkRnd : Nat) (rngRoll : Rat) :
    0 ≤ (pAtkRnd : Rat) * clampRat rngRoll 0 1 ∧
      (pAtkRnd : Rat) * clampRat rngRoll 0 1 ≤ (pAtkRnd : Rat) := by
  have hb := clampRat_bounds rngRoll 0 1 (by grind)
  have hnat : (0 : Rat) ≤ (pAtkRnd : Rat) := by exact_mod_cast Nat.zero_le pAtkRnd
  constructor
  · exact Rat.mul_nonneg hnat hb.1
  · have hle := Rat.mul_le_mul_of_nonneg_left hb.2 hnat
    simpa using hle

theorem blowRawDamage_pdef_guard (pAtk : Rat) (pAtkRnd : Nat) (pDef power : Rat)
    (soulshot : Bool) (critMul critAdd rngRoll : Rat) (h : pDef ≤ 1) :
    legacyBlowRawDamage pAtk pAtkRnd pDef power soulshot critMul critAdd rngRoll =
    legacyBlowRawDamage pAtk pAtkRnd 1 power soulshot critMul critAdd rngRoll := by
  unfold legacyBlowRawDamage
  rw [show max 1 pDef = 1 by grind, show max (1 : Rat) 1 = 1 by grind]

/-! ## Magic raw damage (`damage.magic_formula`) -/

theorem magicShotMul_known_values :
    magicShotMul false false = 1 ∧ magicShotMul true false = 2 ∧
    magicShotMul false true = 4 ∧ magicShotMul true true = 4 := by
  unfold magicShotMul; decide

theorem boostedMAtk_known_values :
    boostedMAtk 100 false false = 100 ∧ boostedMAtk 100 true false = 200 ∧
    boostedMAtk 100 false true = 400 ∧ boostedMAtk 0 true true = 0 := by
  unfold boostedMAtk magicShotMul; simp; grind

theorem magicRawDamage_known_values :
    magicRawDamage 10 10 50 false = 182 ∧
    magicRawDamage 10 10 50 true = 728 ∧
    magicRawDamage 20 10 50 false = 364 ∧
    magicRawDamage 20 10 50 true = 1456 ∧
    magicRawDamage 10 10 0 false = 9100 ∧
    magicRawDamage 10 10 (-10) false = 9100 ∧
    magicRawDamage 10 0 50 false = 0 ∧
    magicRawDamage 0 10 50 false = 0 := by
  unfold magicRawDamage safeMDef; simp; grind

theorem magicRawDamage_crit_eq (sqrtBoosted power mDef : Rat) :
    magicRawDamage sqrtBoosted power mDef true =
      4 * magicRawDamage sqrtBoosted power mDef false := by
  unfold magicRawDamage; simp; grind

theorem magicRawDamage_zero_power (sqrtBoosted mDef : Rat) (c : Bool) :
    magicRawDamage sqrtBoosted 0 mDef c = 0 := by
  unfold magicRawDamage
  rw [show max (0 : Rat) 0 = 0 by grind]
  grind

theorem safeMDef_guard (m : Rat) : safeMDef m = if m ≤ 0 then 1 else m := rfl

theorem safeMDef_nonpos {m : Rat} (h : m ≤ 0) : safeMDef m = 1 := by
  unfold safeMDef; rw [if_pos h]

theorem safeMDef_pos {m : Rat} (h : 0 < m) : safeMDef m = m := by
  unfold safeMDef; rw [if_neg (show ¬ m ≤ 0 by grind)]

theorem safeMDef_pos' (m : Rat) : 0 < safeMDef m := by
  unfold safeMDef
  by_cases h : m ≤ 0
  · rw [if_pos h]; grind
  · rw [if_neg h]; grind

theorem magicRawDamage_nonneg (sqrtBoosted power mDef : Rat) (c : Bool)
    (hsqrt : 0 ≤ sqrtBoosted) :
    0 ≤ magicRawDamage sqrtBoosted power mDef c := by
  unfold magicRawDamage
  have hden : 0 < safeMDef mDef := safeMDef_pos' mDef
  have hinv : 0 < (safeMDef mDef)⁻¹ := Rat.inv_pos.mpr hden
  have hp : 0 ≤ max 0 power := by grind
  have hmul : 0 ≤ sqrtBoosted * max 0 power := Rat.mul_nonneg hsqrt hp
  have h91 : 0 ≤ 91 * (sqrtBoosted * max 0 power) := Rat.mul_nonneg (show (0 : Rat) ≤ 91 by grind) hmul
  have hdiv : 0 ≤ 91 * sqrtBoosted * max 0 power / safeMDef mDef := by
    have hh := Rat.mul_nonneg h91 (show (0 : Rat) ≤ (safeMDef mDef)⁻¹ from by grind)
    grind
  have hc : (0 : Rat) ≤ (if c = true then 4 else 1) := by split <;> grind
  have := Rat.mul_nonneg hdiv hc
  grind

theorem magicRawDamage_mono_sqrt {s1 s2 power mDef : Rat} (c : Bool) (h : s1 ≤ s2) :
    magicRawDamage s1 power mDef c ≤ magicRawDamage s2 power mDef c := by
  unfold magicRawDamage
  have hden : 0 < safeMDef mDef := safeMDef_pos' mDef
  have hinv : 0 < (safeMDef mDef)⁻¹ := Rat.inv_pos.mpr hden
  have hp : 0 ≤ max 0 power := by grind
  have hc : (0 : Rat) ≤ (if c = true then 4 else 1) := by split <;> grind
  have hK : 0 ≤ 91 * max 0 power * (safeMDef mDef)⁻¹ * (if c = true then 4 else 1) := by
    have h1 := Rat.mul_nonneg (show (0 : Rat) ≤ 91 by grind) hp
    have h2 := Rat.mul_nonneg h1 (show (0 : Rat) ≤ (safeMDef mDef)⁻¹ from by grind)
    have h3 := Rat.mul_nonneg h2 hc
    grind
  have hm := Rat.mul_le_mul_of_nonneg_left h hK
  grind

theorem magicRawDamage_mono_power {sqrtBoosted p1 p2 mDef : Rat} (c : Bool)
    (hs : 0 ≤ sqrtBoosted) (h : p1 ≤ p2) :
    magicRawDamage sqrtBoosted p1 mDef c ≤ magicRawDamage sqrtBoosted p2 mDef c := by
  unfold magicRawDamage
  have hden : 0 < safeMDef mDef := safeMDef_pos' mDef
  have hinv : 0 < (safeMDef mDef)⁻¹ := Rat.inv_pos.mpr hden
  have hc : (0 : Rat) ≤ (if c = true then 4 else 1) := by split <;> grind
  have hK : 0 ≤ 91 * sqrtBoosted * (safeMDef mDef)⁻¹ * (if c = true then 4 else 1) := by
    have h1 := Rat.mul_nonneg (show (0 : Rat) ≤ 91 by grind) hs
    have h2 := Rat.mul_nonneg h1 (show (0 : Rat) ≤ (safeMDef mDef)⁻¹ from by grind)
    have h3 := Rat.mul_nonneg h2 hc
    grind
  have hmax : max 0 p1 ≤ max 0 p2 := by grind
  have hm := Rat.mul_le_mul_of_nonneg_left hmax hK
  grind

theorem magicRawDamage_mdef_guard (sqrtBoosted power : Rat) (c : Bool) {mDef : Rat}
    (h : mDef ≤ 0) :
    magicRawDamage sqrtBoosted power mDef c = magicRawDamage sqrtBoosted power 1 c := by
  unfold magicRawDamage safeMDef
  rw [if_pos h, if_neg (show ¬ (1 : Rat) ≤ 0 by grind)]

theorem magicRawDamage_crit_mono (sqrtBoosted power mDef : Rat) (hsqrt : 0 ≤ sqrtBoosted) :
    magicRawDamage sqrtBoosted power mDef false ≤ magicRawDamage sqrtBoosted power mDef true := by
  rw [magicRawDamage_crit_eq]
  have hn := magicRawDamage_nonneg sqrtBoosted power mDef false hsqrt
  grind

/-! ## Critical branches (`crit.physical`, `crit.physical_skill`, `crit.magic`) -/

theorem critRolls_eq_true_iff (rate roll : Rat) :
    critRolls rate roll = true ↔ rate > roll * 1000 := by
  unfold critRolls; rw [decide_eq_true_iff]

theorem critRolls_mono_rate {r1 r2 roll : Rat} (h : r1 ≤ r2)
    (hr : critRolls r1 roll = true) : critRolls r2 roll = true := by
  rw [critRolls_eq_true_iff] at hr ⊢; grind

theorem critRolls_zero {roll : Rat} (h : roll ≥ 0) : critRolls 0 roll = false := by
  unfold critRolls; rw [decide_eq_false_iff_not]; grind

theorem critRolls_known_values :
    critRolls (177 / 2) (11 / 125) = true ∧
    critRolls (177 / 2) (89 / 1000) = false ∧
    critRolls 500 (499 / 1000) = true ∧
    critRolls 500 (1 / 2) = false ∧
    critRolls 0 0 = false := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · rw [critRolls_eq_true_iff]; grind
  · unfold critRolls; rw [decide_eq_false_iff_not]; grind
  · rw [critRolls_eq_true_iff]; grind
  · unfold critRolls; rw [decide_eq_false_iff_not]; grind
  · unfold critRolls; rw [decide_eq_false_iff_not]; grind

theorem criticalAnger_4681_of_gt {hp : Rat} (h : 12 < hp) :
    criticalAnger 4681 hp = 248 := by
  unfold criticalAnger
  have hc : (4681 = 4681 ∧ (12 : Rat) < hp) := ⟨rfl, h⟩
  rw [if_pos hc]

theorem criticalAnger_4681_of_le {hp : Rat} (h : hp ≤ 12) :
    criticalAnger 4681 hp = 0 := by
  unfold criticalAnger
  have hc : ¬ (4681 = 4681 ∧ (12 : Rat) < hp) := by rintro ⟨_, hlt⟩; grind
  rw [if_neg hc]

theorem criticalAnger_of_ne {w : Nat} (h : w ≠ 4681) (hp : Rat) :
    criticalAnger w hp = 0 := by
  unfold criticalAnger
  have hc : ¬ (w = 4681 ∧ (12 : Rat) < hp) := by rintro ⟨heq, _⟩; exact h heq
  rw [if_neg hc]

theorem criticalAnger_known_values :
    criticalAnger 4681 13 = 248 ∧ criticalAnger 4681 12 = 0 ∧
    criticalAnger 4682 500 = 0 ∧ criticalAnger 2369 500 = 0 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · exact criticalAnger_4681_of_gt (by grind)
  · exact criticalAnger_4681_of_le (by grind)
  · exact criticalAnger_of_ne (by decide) 500
  · exact criticalAnger_of_ne (by decide) 500

theorem criticalAnger_nonneg (w : Nat) (hp : Rat) : 0 ≤ criticalAnger w hp := by
  unfold criticalAnger
  by_cases h : (w = 4681 ∧ (12 : Rat) < hp)
  · rw [if_pos h]; grind
  · rw [if_neg h]; grind

theorem strIndex_known_values :
    strIndex 0 = 1 ∧ strIndex (-5) = 1 ∧ strIndex 1 = 1 ∧ strIndex 20 = 20 ∧
    strIndex (103 / 5) = 21 ∧ strIndex 99 = 99 ∧ strIndex 120 = 99 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold strIndex; rw [roundHalfUpClamped_zero]; decide
  · unfold strIndex; rw [roundHalfUpClamped_nonpos (by grind : (-5 : Rat) ≤ 0)]; decide
  · unfold strIndex
    have h : roundHalfUpClamped (1 : Rat) = 1 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold strIndex
    have h : roundHalfUpClamped (20 : Rat) = 20 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold strIndex
    have h : roundHalfUpClamped (103 / 5) = 21 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold strIndex
    have h : roundHalfUpClamped (99 : Rat) = 99 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold strIndex
    have h : roundHalfUpClamped (120 : Rat) = 120 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide

theorem physicalSkillCritRate_pos {b m : Rat} (h : 0 < b) :
    physicalSkillCritRate b m = b * 10 * m := by
  unfold physicalSkillCritRate; rw [if_pos h]

theorem physicalSkillCritRate_nonpos {b m : Rat} (h : ¬ 0 < b) :
    physicalSkillCritRate b m = 0 := by
  unfold physicalSkillCritRate; rw [if_neg h]

theorem physicalSkillCritRate_known_values :
    physicalSkillCritRate 15 (59 / 100) = 177 / 2 ∧
    physicalSkillCritRate 15 (6 / 5) = 180 ∧
    physicalSkillCritRate 15 (84 / 100) = 126 ∧
    physicalSkillCritRate 15 (243 / 100) = 729 / 2 ∧
    physicalSkillCritRate 15 (967 / 100) = 2901 / 2 ∧
    physicalSkillCritRate 15 (3 / 10) = 45 ∧
    physicalSkillCritRate 0 (6 / 5) = 0 ∧
    physicalSkillCritRate (-5) (6 / 5) = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [physicalSkillCritRate_pos (by grind)]; grind
  · rw [physicalSkillCritRate_pos (by grind)]; grind
  · rw [physicalSkillCritRate_pos (by grind)]; grind
  · rw [physicalSkillCritRate_pos (by grind)]; grind
  · rw [physicalSkillCritRate_pos (by grind)]; grind
  · rw [physicalSkillCritRate_pos (by grind)]; grind
  · rw [physicalSkillCritRate_nonpos (by grind)]
  · rw [physicalSkillCritRate_nonpos (by grind)]

theorem physicalSkillCritRateAt_fallback (m : Nat → Rat) (h1 : m 1 = 3 / 10) :
    physicalSkillCritRateAt 15 0 m = 45 ∧
      physicalSkillCritRateAt 15 (-5) m = 45 := by
  have e0 : strIndex 0 = 1 := strIndex_known_values.1
  have e1 : strIndex (-5) = 1 := strIndex_known_values.2.1
  constructor
  · unfold physicalSkillCritRateAt; rw [e0, if_pos (by grind : (0 : Rat) < 15), h1]; grind
  · unfold physicalSkillCritRateAt; rw [e1, if_pos (by grind : (0 : Rat) < 15), h1]; grind

theorem skillCritRolls_eq_true_iff (rate roll : Rat) :
    skillCritRolls rate roll = true ↔ 0 < rate ∧ rate > roll * 1000 := by
  unfold skillCritRolls; rw [decide_eq_true_iff]

theorem skillCritRolls_known_values :
    skillCritRolls 180 (1799 / 10000) = true ∧
    skillCritRolls 180 (18 / 100) = false ∧
    skillCritRolls 0 0 = false ∧
    skillCritRolls (177 / 2) (1 / 2000) = true := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [skillCritRolls_eq_true_iff]; grind
  · unfold skillCritRolls; rw [decide_eq_false_iff_not]; grind
  · unfold skillCritRolls; rw [decide_eq_false_iff_not]; grind
  · rw [skillCritRolls_eq_true_iff]; grind

theorem skillCritDamage_known_values :
    skillCritDamage 210 false = 210 ∧ skillCritDamage 210 true = 420 ∧
    skillCritDamage 215 false = 215 ∧ skillCritDamage 215 true = 430 ∧
    skillCritDamage 0 true = 0 ∧ skillCritDamage (-5) true = 0 := by
  unfold skillCritDamage; decide

theorem skillCritDamage_nonneg (rounded : Int) (critical : Bool) :
    0 ≤ skillCritDamage rounded critical := by
  unfold skillCritDamage; by_cases h : critical = true <;> simp [h] <;> grind

theorem skillCritDamage_crit_double (rounded : Int) :
    skillCritDamage rounded true = 2 * max 0 rounded := by
  unfold skillCritDamage
  simp only [if_true]
  by_cases h : 0 ≤ rounded
  · have h2 : 0 ≤ rounded * 2 := by omega
    rw [show max 0 (rounded * 2) = rounded * 2 by grind]
    have e : max 0 rounded = rounded := by grind
    rw [e]; omega
  · have h2 : rounded * 2 < 0 := by omega
    rw [show max 0 (rounded * 2) = 0 by grind]
    have e : max 0 rounded = 0 := by grind
    rw [e]; omega

theorem magicCritRate_eq_of_mem {wit mul add : Rat} {w : Bool}
    (h1 : 0 ≤ 8 * (if w then wit else 1) * mul + add)
    (h2 : 8 * (if w then wit else 1) * mul + add ≤ 300) :
    legacyMagicCritRate wit mul add w = 8 * (if w then wit else 1) * mul + add := by
  unfold legacyMagicCritRate; exact clampRat_eq_of_mem h1 h2

theorem magicCritRate_eq_zero {wit mul add : Rat} {w : Bool}
    (h : 8 * (if w then wit else 1) * mul + add ≤ 0) :
    legacyMagicCritRate wit mul add w = 0 := by
  unfold legacyMagicCritRate; exact clampRat_eq_low (by grind) h

theorem magicCritRate_eq_cap {wit mul add : Rat} {w : Bool}
    (h : 300 ≤ 8 * (if w then wit else 1) * mul + add) :
    legacyMagicCritRate wit mul add w = 300 := by
  unfold legacyMagicCritRate; exact clampRat_eq_high (by grind) h

theorem magicCritRate_bounds (wit mul add : Rat) (w : Bool) :
    0 ≤ legacyMagicCritRate wit mul add w ∧ legacyMagicCritRate wit mul add w ≤ 300 :=
  clampRat_bounds _ 0 300 (by grind)

theorem magicCritRate_known_values :
    legacyMagicCritRate 20 1 0 false = 8 ∧
    legacyMagicCritRate 20 4 0 false = 32 ∧
    legacyMagicCritRate 20 1 10 false = 18 ∧
    legacyMagicCritRate 1 1 0 true = 8 ∧
    legacyMagicCritRate (163 / 100) 1 0 true = 326 / 25 ∧
    legacyMagicCritRate (163 / 100) 4 0 true = 1304 / 25 ∧
    legacyMagicCritRate (163 / 100) 4 10 true = 1554 / 25 ∧
    legacyMagicCritRate (265 / 100) 1 0 true = 106 / 5 ∧
    legacyMagicCritRate 1 (7 / 10) 0 true = 28 / 5 ∧
    legacyMagicCritRate (236 / 5) 1 0 true = 300 ∧
    legacyMagicCritRate (163 / 100) 100 0 true = 300 ∧
    legacyMagicCritRate 20 1 (-100) false = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_of_mem (by simp <;> grind) (by simp <;> grind)]; simp; grind
  · rw [magicCritRate_eq_cap (by simp <;> grind)]
  · rw [magicCritRate_eq_cap (by simp <;> grind)]
  · rw [magicCritRate_eq_zero (by simp <;> grind)]

theorem magicCritRolls_known_values :
    critRolls 32 (31 / 1000) = true ∧ critRolls 32 (32 / 1000) = false ∧
    critRolls 8 (7 / 1000) = true ∧ critRolls 8 (8 / 1000) = false := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [critRolls_eq_true_iff]; grind
  · unfold critRolls; rw [decide_eq_false_iff_not]; grind
  · rw [critRolls_eq_true_iff]; grind
  · unfold critRolls; rw [decide_eq_false_iff_not]; grind

theorem magicCritRaw_known_values :
    magicCritRaw 273 false = 273 ∧ magicCritRaw 273 true = 1092 := by
  unfold magicCritRaw; simp; grind

theorem magicCritRaw_crit_eq (raw : Rat) :
    magicCritRaw raw true = 4 * magicCritRaw raw false := by
  unfold magicCritRaw; simp

theorem critPhysical_known_values :
    meleeRawDamage 100 10 50 true false 0 1 (0 + criticalAnger 2369 500) (1 / 2) = 280 ∧
    meleeRawDamage 100 10 50 true false 0 1 (609 + criticalAnger 2369 500) (1 / 2) = 5663 / 5 ∧
    meleeRawDamage 100 10 50 true false 0 (23 / 20) (0 + criticalAnger 2369 500) (1 / 2) = 322 ∧
    meleeRawDamage 100 10 50 true false 0 1 (1941 / 10 + criticalAnger 2369 500) (1 / 2) = 27587 / 50 ∧
    meleeRawDamage 100 10 50 true false 0 1 (0 + criticalAnger 4681 13) (1 / 2) = 3136 / 5 ∧
    meleeRawDamage 100 10 50 true false 0 1 (0 + criticalAnger 4681 12) (1 / 2) = 280 ∧
    meleeRawDamage 100 10 50 true false 0 (23 / 20) (609 + criticalAnger 4681 100) (1 / 2) = 7609 / 5 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals first
    | (rw [meleeRawDamage_half, criticalAnger_of_ne (by decide) 500]; unfold meleeBase safePDef; simp; grind)
    | (rw [meleeRawDamage_half, criticalAnger_4681_of_gt (by grind : (12 : Rat) < 13)]; unfold meleeBase safePDef; simp; grind)
    | (rw [meleeRawDamage_half, criticalAnger_4681_of_le (by grind : (12 : Rat) ≤ 12)]; unfold meleeBase safePDef; simp; grind)
    | (rw [meleeRawDamage_half, criticalAnger_4681_of_gt (by grind : (12 : Rat) < 100)]; unfold meleeBase safePDef; simp; grind)


/-! ## Magic success rate and resist outcome (`magic.success_rate`, `magic.resist_outcome`) -/

theorem pow13_succ (n : Nat) : pow13 (n + 1) = pow13 n * (13 / 10) := rfl

theorem pow13_pos : ∀ n, 0 < pow13 n := by
  intro n
  induction n with
  | zero => unfold pow13; grind
  | succ n ih =>
    rw [pow13_succ]
    exact Rat.mul_pos ih (by grind)

theorem pow13_ge_one : ∀ n, 1 ≤ pow13 n := by
  intro n
  induction n with
  | zero => unfold pow13; grind
  | succ n ih =>
    rw [pow13_succ]
    have h := Rat.mul_le_mul_of_nonneg_right ih (by grind : (0 : Rat) ≤ 13 / 10)
    have h1 : (1 : Rat) ≤ 1 * (13 / 10) := by grind
    exact Rat.le_trans h1 h

theorem pow13_1 : pow13 1 = 13 / 10 := by
  rw [pow13_succ 0]; unfold pow13; grind
theorem pow13_2 : pow13 2 = 169 / 100 := by
  rw [pow13_succ 1, pow13_1]; grind
theorem pow13_3 : pow13 3 = 2197 / 1000 := by
  rw [pow13_succ 2, pow13_2]; grind
theorem pow13_4 : pow13 4 = 28561 / 10000 := by
  rw [pow13_succ 3, pow13_3]; grind
theorem pow13_5 : pow13 5 = 371293 / 100000 := by
  rw [pow13_succ 4, pow13_4]; grind
theorem pow13_9 : pow13 9 = 10604499373 / 1000000000 := by
  rw [pow13_succ 8]; rw [pow13_succ 7]; rw [pow13_succ 6]; rw [pow13_succ 5, pow13_5]; grind
theorem pow13_10 : pow13 10 = 137858491849 / 10000000000 := by
  rw [pow13_succ 9, pow13_9]; grind

theorem magicSuccessChance_bounds (d : Int) :
    1 ≤ magicSuccessChance d ∧ magicSuccessChance d ≤ 99 := by
  unfold magicSuccessChance
  exact clampRat_bounds _ 1 99 (by grind)

theorem magicSuccessChance_of_nonpos {d : Int} (h : ¬ 0 < d) :
    magicSuccessChance d = 99 := by
  unfold magicSuccessChance
  have h0 : (if 0 < d then d.toNat else 0) = 0 := by simp [h]
  rw [h0]
  have hp : pow13 0 = 1 := rfl
  rw [hp]
  rw [show min (1 : Rat) 99 = 1 by grind]
  rw [clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem magicSuccessChance_of_pos_val {d : Int} {n : Nat} (hd : 0 < d) (hn : d.toNat = n)
    (hp : pow13 n < 99) : magicSuccessChance d = 100 - pow13 n := by
  unfold magicSuccessChance
  rw [if_pos hd, hn]
  have hmin : min (pow13 n) 99 = pow13 n := by grind
  rw [hmin]
  have h1 : pow13 n ≤ 99 := by grind
  have h2 : 1 ≤ pow13 n := pow13_ge_one n
  rw [clampRat_eq_of_mem (by grind) (by grind)]

theorem magicSuccessChance_known_values :
    magicSuccessChance 0 = 99 ∧ magicSuccessChance (-3) = 99 ∧
    magicSuccessChance 1 = 987 / 10 ∧ magicSuccessChance 2 = 9831 / 100 ∧
    magicSuccessChance 5 = 9628707 / 100000 ∧
    magicSuccessChance 9 = 89395500627 / 1000000000 ∧
    magicSuccessChance 10 = 862141508151 / 10000000000 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact magicSuccessChance_of_nonpos (by omega)
  · exact magicSuccessChance_of_nonpos (by omega)
  · rw [magicSuccessChance_of_pos_val (d := 1) (n := 1) (by omega) (by decide) (by rw [pow13_1]; grind)]
    rw [pow13_1]; grind
  · rw [magicSuccessChance_of_pos_val (d := 2) (n := 2) (by omega) (by decide) (by rw [pow13_2]; grind)]
    rw [pow13_2]; grind
  · rw [magicSuccessChance_of_pos_val (d := 5) (n := 5) (by omega) (by decide) (by rw [pow13_5]; grind)]
    rw [pow13_5]; grind
  · rw [magicSuccessChance_of_pos_val (d := 9) (n := 9) (by omega) (by decide) (by rw [pow13_9]; grind)]
    rw [pow13_9]; grind
  · rw [magicSuccessChance_of_pos_val (d := 10) (n := 10) (by omega) (by decide) (by rw [pow13_10]; grind)]
    rw [pow13_10]; grind

theorem magicChance_50_50 : legacyMagicSuccessChanceFromLevels 50 50 0 0 = 99 := by
  unfold legacyMagicSuccessChanceFromLevels; dsimp only
  change magicSuccessChance ((50 : Int) - (50 + 0)) = 99
  have hd : ((50 : Int) - (50 + 0)) = 0 := by decide
  rw [hd]
  exact magicSuccessChance_of_nonpos (by omega)

theorem magicChance_50_55 : legacyMagicSuccessChanceFromLevels 50 55 0 0 = 9628707 / 100000 := by
  unfold legacyMagicSuccessChanceFromLevels; dsimp only
  change magicSuccessChance ((55 : Int) - (50 + 0)) = 9628707 / 100000
  have hd : ((55 : Int) - (50 + 0)) = 5 := by decide
  rw [hd]
  exact magicSuccessChance_known_values.2.2.2.2.1

theorem magicChance_50_59 : legacyMagicSuccessChanceFromLevels 50 59 0 0 = 89395500627 / 1000000000 := by
  unfold legacyMagicSuccessChanceFromLevels; dsimp only
  change magicSuccessChance ((59 : Int) - (50 + 0)) = 89395500627 / 1000000000
  have hd : ((59 : Int) - (50 + 0)) = 9 := by decide
  rw [hd]
  exact magicSuccessChance_known_values.2.2.2.2.2.1

theorem magicChance_50_60 : legacyMagicSuccessChanceFromLevels 50 60 0 0 = 862141508151 / 10000000000 := by
  unfold legacyMagicSuccessChanceFromLevels; dsimp only
  change magicSuccessChance ((60 : Int) - (50 + 0)) = 862141508151 / 10000000000
  have hd : ((60 : Int) - (50 + 0)) = 10 := by decide
  rw [hd]
  exact magicSuccessChance_known_values.2.2.2.2.2.2

theorem magicChance_50_52_dep2 : legacyMagicSuccessChanceFromLevels 50 52 0 2 = 99 := by
  unfold legacyMagicSuccessChanceFromLevels; dsimp only
  change magicSuccessChance ((52 : Int) - (50 + 2)) = 99
  have hd : ((52 : Int) - (50 + 2)) = 0 := by decide
  rw [hd]
  exact magicSuccessChance_of_nonpos (by omega)

theorem magicChance_60_magic60 : legacyMagicSuccessChanceFromLevels 50 60 60 0 = 99 := by
  unfold legacyMagicSuccessChanceFromLevels; dsimp only
  change magicSuccessChance ((60 : Int) - (60 + 0)) = 99
  have hd : ((60 : Int) - (60 + 0)) = 0 := by decide
  rw [hd]
  exact magicSuccessChance_of_nonpos (by omega)

theorem magicOutcome_full_iff (attackerLevel targetLevel magicLevel levelDepend : Nat)
    (roll1 roll2 : Rat) :
    legacyMagicOutcome attackerLevel targetLevel magicLevel levelDepend roll1 roll2 = .full ↔
      legacyMagicSuccessChanceFromLevels attackerLevel targetLevel magicLevel levelDepend ≥ roll1 * 100 := by
  unfold legacyMagicOutcome
  by_cases h : legacyMagicSuccessChanceFromLevels attackerLevel targetLevel magicLevel levelDepend ≥ roll1 * 100
  · rw [if_pos h]; simp [h]
  · rw [if_neg h]
    by_cases h2 : targetLevel ≤ attackerLevel + 9
    · rw [if_pos h2]
      by_cases h3 : legacyMagicSuccessChanceFromLevels attackerLevel targetLevel magicLevel levelDepend ≥ roll2 * 100
      · rw [if_pos h3]; simp [h]
      · rw [if_neg h3]; simp [h]
    · rw [if_neg h2]; simp [h]

theorem magicOutcome_known_values :
    legacyMagicOutcome 50 50 0 0 (1 / 10) (9 / 10) = .full ∧
    legacyMagicOutcome 50 55 0 0 (99 / 100) (1 / 10) = .half ∧
    legacyMagicOutcome 50 55 0 0 (99 / 100) (99 / 100) = .resisted ∧
    legacyMagicOutcome 50 60 0 0 (99 / 100) (1 / 100) = .resisted ∧
    legacyMagicOutcome 50 59 0 0 (99 / 100) (1 / 100) = .half ∧
    legacyMagicOutcome 50 60 60 0 (1 / 10) (9 / 10) = .full ∧
    legacyMagicOutcome 50 52 0 2 (99 / 100) (1 / 10) = .full := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [magicOutcome_full_iff, magicChance_50_50]; grind
  · unfold legacyMagicOutcome; rw [magicChance_50_55]
    rw [if_neg (by grind), if_pos (by grind), if_pos (by grind)]
  · unfold legacyMagicOutcome; rw [magicChance_50_55]
    rw [if_neg (by grind), if_pos (by grind), if_neg (by grind)]
  · unfold legacyMagicOutcome; rw [magicChance_50_60]
    rw [if_neg (by grind), if_neg (by grind)]
  · unfold legacyMagicOutcome; rw [magicChance_50_59]
    rw [if_neg (by grind), if_pos (by grind), if_pos (by grind)]
  · rw [magicOutcome_full_iff, magicChance_60_magic60]; grind
  · rw [magicOutcome_full_iff, magicChance_50_52_dep2]; grind

theorem magicOutcome_gap_auto_resist (attackerLevel targetLevel magicLevel levelDepend : Nat)
    (roll1 roll2 : Rat) (hgap : attackerLevel + 9 < targetLevel)
    (hfail : ¬ (legacyMagicSuccessChanceFromLevels attackerLevel targetLevel magicLevel levelDepend ≥ roll1 * 100)) :
    legacyMagicOutcome attackerLevel targetLevel magicLevel levelDepend roll1 roll2 = .resisted := by
  have hfull : legacyMagicOutcome attackerLevel targetLevel magicLevel levelDepend roll1 roll2 ≠ .full := by
    intro heq
    have := (magicOutcome_full_iff attackerLevel targetLevel magicLevel levelDepend roll1 roll2).mp heq
    exact hfail this
  unfold legacyMagicOutcome at hfull ⊢
  rw [if_neg hfail]
  have hle : ¬ (targetLevel ≤ attackerLevel + 9) := by omega
  rw [if_neg hle]

theorem magicOutcomeDamage_full (base : Rat) (c : Bool) :
    legacyMagicOutcomeDamage base .full c = jsRound (if c then 4 * base else base) := rfl

theorem magicOutcomeDamage_half (base : Rat) (c : Bool) :
    legacyMagicOutcomeDamage base .half c =
      max 1 (jsRound (if c then 2 * base else base / 2)) := by
  unfold legacyMagicOutcomeDamage legacyMagicOutcomeBaseRaw
  cases c
  · simp
  · simp
    rw [show (4 : Rat) * (base / 2) = 2 * base by grind]

theorem magicOutcomeDamage_resisted (base : Rat) (c : Bool) :
    legacyMagicOutcomeDamage base .resisted c = if c then 4 else 1 := by
  unfold legacyMagicOutcomeDamage legacyMagicOutcomeBaseRaw
  cases c
  · simp [magicFailureDamageC4]
    exact jsRound_intCast 1
  · simp [magicFailureDamageC4]
    exact jsRound_intCast 4

theorem magicOutcomeDamage_half_ge_one (base : Rat) (c : Bool) :
    1 ≤ legacyMagicOutcomeDamage base .half c := by
  unfold legacyMagicOutcomeDamage legacyMagicOutcomeBaseRaw
  cases c <;> simp <;> grind

theorem magicOutcomeDamage_crit_full (base : Rat) :
    legacyMagicOutcomeDamage base .full true = jsRound (4 * base) := by
  rw [magicOutcomeDamage_full]; simp

theorem magicOutcomeDamage_crit_half (base : Rat) :
    legacyMagicOutcomeDamage base .half true = max 1 (jsRound (2 * base)) := by
  rw [magicOutcomeDamage_half]; simp

theorem magicOutcomeDamage_crit_resisted (base : Rat) :
    legacyMagicOutcomeDamage base .resisted true = 4 := by
  rw [magicOutcomeDamage_resisted]; simp

theorem magicOutcomeDamage_crit_known_values :
    legacyMagicOutcomeDamage 100 .full true = 400 ∧
    legacyMagicOutcomeDamage 101 .half true = 202 ∧
    legacyMagicOutcomeDamage 100 .half true = 200 ∧
    legacyMagicOutcomeDamage 100 .resisted true = 4 ∧
    legacyMagicOutcomeDamage 100 .full false = 100 ∧
    legacyMagicOutcomeDamage 100 .half false = 50 ∧
    legacyMagicOutcomeDamage 100 .resisted false = 1 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [magicOutcomeDamage_crit_full]
    rw [jsRound_eq_of_bounds (n := 400) (by grind) (by grind)]
  · rw [magicOutcomeDamage_crit_half]
    rw [show (2 : Rat) * 101 = 202 by grind]
    rw [jsRound_eq_of_bounds (n := 202) (by grind) (by grind)]
    decide
  · rw [magicOutcomeDamage_crit_half]
    rw [show (2 : Rat) * 100 = 200 by grind]
    rw [jsRound_eq_of_bounds (n := 200) (by grind) (by grind)]
    decide
  · rw [magicOutcomeDamage_crit_resisted]
  · rw [magicOutcomeDamage_full]
    simp
    rw [jsRound_eq_of_bounds (n := 100) (by grind) (by grind)]
  · rw [magicOutcomeDamage_half]
    simp
    rw [jsRound_eq_of_bounds (n := 50) (by grind) (by grind)]
    decide
  · rw [magicOutcomeDamage_resisted]
    simp

/-! ## Physical skill resolution (`damage.physical_skill_resolution`) -/

theorem resolvePhysicalSkill_perfect (pAtk : Rat) (pAtkRnd : Nat) (pDef shieldPDef : Rat)
    (power critMul critAdd modifier : Rat) (soulshot bow facing : Bool)
    (shieldRate dexMod baseCritRate strMod : Rat) (blow : Bool)
    (rb rp rsp rc : Rat)
    (h : legacyRollShield shieldRate dexMod facing bow rb rp = .perfect) :
    legacyResolvePhysicalSkill pAtk pAtkRnd pDef shieldPDef power critMul critAdd modifier
      soulshot bow facing shieldRate dexMod baseCritRate strMod blow rb rp rsp rc =
      (1, false, .perfect) := by
  unfold legacyResolvePhysicalSkill
  dsimp only
  rw [h]; simp

theorem resolvePhysicalSkill_nonneg (pAtk : Rat) (pAtkRnd : Nat) (pDef shieldPDef : Rat)
    (power critMul critAdd modifier : Rat) (soulshot bow facing : Bool)
    (shieldRate dexMod baseCritRate strMod : Rat) (blow : Bool)
    (rb rp rsp rc : Rat) :
    0 ≤ (legacyResolvePhysicalSkill pAtk pAtkRnd pDef shieldPDef power critMul critAdd modifier
      soulshot bow facing shieldRate dexMod baseCritRate strMod blow rb rp rsp rc).1 := by
  unfold legacyResolvePhysicalSkill
  dsimp only
  by_cases h : legacyRollShield shieldRate dexMod facing bow rb rp = .perfect
  · rw [if_pos h]; grind
  · rw [if_neg h]
    exact skillCritDamage_nonneg _ _

theorem resolvePhysicalSkill_blow_branch (pAtk : Rat) (pAtkRnd : Nat) (pDef shieldPDef : Rat)
    (power critMul critAdd modifier : Rat) (soulshot bow facing : Bool)
    (shieldRate dexMod baseCritRate strMod : Rat) (rb rp rsp rc : Rat)
    (h : legacyRollShield shieldRate dexMod facing bow rb rp ≠ .perfect) :
    legacyResolvePhysicalSkill pAtk pAtkRnd pDef shieldPDef power critMul critAdd modifier
      soulshot bow facing shieldRate dexMod baseCritRate strMod true rb rp rsp rc =
      (let outcome := legacyRollShield shieldRate dexMod facing bow rb rp
       let effPDef := shieldEffectivePDef pDef shieldPDef outcome
       let raw := legacyBlowRawDamage pAtk pAtkRnd effPDef power soulshot critMul critAdd rsp * modifier
       let rounded := jsRound raw
       let critical := skillCritRolls (physicalSkillCritRate baseCritRate strMod) rc
       (skillCritDamage rounded critical, critical, outcome)) := by
  unfold legacyResolvePhysicalSkill
  dsimp only
  rw [if_neg h]
  simp

theorem resolvePhysicalSkill_melee_branch (pAtk : Rat) (pAtkRnd : Nat) (pDef shieldPDef : Rat)
    (power critMul critAdd modifier : Rat) (soulshot bow facing : Bool)
    (shieldRate dexMod baseCritRate strMod : Rat) (rb rp rsp rc : Rat)
    (h : legacyRollShield shieldRate dexMod facing bow rb rp ≠ .perfect) :
    legacyResolvePhysicalSkill pAtk pAtkRnd pDef shieldPDef power critMul critAdd modifier
      soulshot bow facing shieldRate dexMod baseCritRate strMod false rb rp rsp rc =
      (let outcome := legacyRollShield shieldRate dexMod facing bow rb rp
       let effPDef := shieldEffectivePDef pDef shieldPDef outcome
       let raw := meleeRawDamage pAtk pAtkRnd effPDef false soulshot power critMul critAdd rsp * modifier
       let rounded := jsRound raw
       let critical := skillCritRolls (physicalSkillCritRate baseCritRate strMod) rc
       (skillCritDamage rounded critical, critical, outcome)) := by
  unfold legacyResolvePhysicalSkill
  dsimp only
  rw [if_neg h]
  simp

theorem physicalSkill_perfect_block_known :
    legacyResolvePhysicalSkill 100 10 80 40 50 1 0 1 false false true 20 (101 / 100) 15 (59 / 100)
      false 0 (3 / 100) (1 / 2) (1 / 2) = (1, false, .perfect) := by
  apply resolvePhysicalSkill_perfect
  rw [rollShield_eq_perfect_iff (by rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; grind)]
  unfold legacyShieldConditionalPerfectRate
  rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]
  grind

/-! ## Melee reflection (`damage.reflection`) -/

theorem reflectPctInt_known_values :
    reflectPctInt 9 = 9 ∧ reflectPctInt (-5) = 0 ∧
    reflectPctInt (19 / 2) = 10 ∧ reflectPctInt (9 / 4) = 2 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · unfold reflectPctInt; rw [show jsRound (9 : Rat) = 9 from jsRound_intCast 9]; decide
  · unfold reflectPctInt; rw [show jsRound (-5 : Rat) = -5 from jsRound_intCast (-5)]; decide
  · unfold reflectPctInt; rw [jsRound_eq_of_bounds (n := 10) (by grind) (by grind)]; decide
  · unfold reflectPctInt; rw [jsRound_eq_of_bounds (n := 2) (by grind) (by grind)]; decide

theorem reflectionSplit_spec (damage percent maxHp : Nat) (bow : Bool) :
    reflectionSplit damage percent maxHp bow =
      if bow ∨ percent = 0 ∨ damage = 0 then (damage, 0)
      else let redirected := reflectionRedirect damage percent
           let reflected := min redirected maxHp
           (damage, reflected) := rfl

theorem reflectionSplit_bow (damage percent maxHp : Nat) :
    reflectionSplit damage percent maxHp true = (damage, 0) := by
  unfold reflectionSplit; simp

theorem reflectionSplit_percent_zero (damage maxHp : Nat) :
    reflectionSplit damage 0 maxHp false = (damage, 0) := by
  unfold reflectionSplit; simp

theorem reflectionSplit_damage_zero (percent maxHp : Nat) :
    reflectionSplit 0 percent maxHp false = (0, 0) := by
  unfold reflectionSplit; simp

/-- Additive Damage Shield invariant: target always takes full `damage`,
    and `reflected` never exceeds `min damage maxHp`. -/
theorem reflectionSplit_conservation (damage percent maxHp : Nat) (bow : Bool) :
    (reflectionSplit damage percent maxHp bow).1 = damage ∧
      (reflectionSplit damage percent maxHp bow).2 ≤ min damage maxHp := by
  unfold reflectionSplit
  by_cases h : bow ∨ percent = 0 ∨ damage = 0
  · rw [if_pos h]; simp
  · rw [if_neg h]; dsimp only
    have hr : reflectionRedirect damage percent ≤ damage := reflectionRedirect_le damage percent
    exact ⟨rfl, by omega⟩

theorem reflectionSplit_reflected_le_damage (damage percent maxHp : Nat) (bow : Bool) :
    (reflectionSplit damage percent maxHp bow).2 ≤ damage := by
  have h := (reflectionSplit_conservation damage percent maxHp bow).2
  omega

theorem reflectionSplit_reflected_le_maxhp (damage percent maxHp : Nat) (bow : Bool) :
    (reflectionSplit damage percent maxHp bow).2 ≤ maxHp := by
  have h := (reflectionSplit_conservation damage percent maxHp bow).2
  omega

theorem reflectionSplit_out_le_damage (damage percent maxHp : Nat) (bow : Bool) :
    (reflectionSplit damage percent maxHp bow).1 ≤ damage := by
  have h := (reflectionSplit_conservation damage percent maxHp bow).1
  omega

theorem reflectionSplit_known_values :
    reflectionSplit 100 20 1000 false = (100, 20) ∧
    reflectionSplit 100 20 1000 true = (100, 0) ∧
    reflectionSplit 100 0 1000 false = (100, 0) ∧
    reflectionSplit 0 20 1000 false = (0, 0) ∧
    reflectionSplit 100 100 30 false = (100, 30) ∧
    reflectionSplit 99 9 1000 false = (99, 8) ∧
    reflectionSplit 100 20 0 false = (100, 0) := by
  decide

/-! ## Overhit capture state machine (`damage.overhit_capture`) -/

theorem captureOverhit_of_eligible (damage hpBefore maxHp attackerId targetId : Nat)
    (h : hpBefore < damage) :
    captureOverhit true damage hpBefore maxHp attackerId targetId =
      some { attackerId := attackerId, targetId := targetId,
             overhitDamage := damage - hpBefore, targetMaxHp := max 1 maxHp } := by
  unfold captureOverhit
  rw [if_pos (by simp [h])]

theorem captureOverhit_none_of_nonoverhit (damage hpBefore maxHp attackerId targetId : Nat) :
    captureOverhit false damage hpBefore maxHp attackerId targetId = none := by
  unfold captureOverhit; simp

theorem captureOverhit_none_of_no_overkill (hpBefore maxHp attackerId targetId : Nat)
    (h : ¬ hpBefore < damage) :
    captureOverhit true damage hpBefore maxHp attackerId targetId = none := by
  unfold captureOverhit
  have hc : ¬ (true = true ∧ hpBefore < damage) := by simp [h]
  rw [if_neg hc]

theorem captureOverhit_known_values :
    captureOverhit true 1500 1000 1000 2000001 794 =
      some { attackerId := 2000001, targetId := 794, overhitDamage := 500, targetMaxHp := 1000 } ∧
    captureOverhit true 1000 1000 1000 2000001 794 = none ∧
    captureOverhit false 1500 1000 1000 2000001 794 = none ∧
    captureOverhit true 4000 3000 3186 2000001 794 =
      some { attackerId := 2000001, targetId := 794, overhitDamage := 1000, targetMaxHp := 3186 } ∧
    captureOverhit true 700 600 640 2000001 784 =
      some { attackerId := 2000001, targetId := 784, overhitDamage := 100, targetMaxHp := 640 } ∧
    captureOverhit true 1001 1000 1 2000001 100 =
      some { attackerId := 2000001, targetId := 100, overhitDamage := 1, targetMaxHp := 1 } := by
  decide

theorem captureOverhit_invariants (overHit : Bool) (damage hpBefore maxHp attackerId targetId : Nat)
    {ctx : OverhitContext}
    (h : captureOverhit overHit damage hpBefore maxHp attackerId targetId = some ctx) :
    0 < ctx.overhitDamage ∧ 1 ≤ ctx.targetMaxHp ∧ ctx.attackerId = attackerId ∧
      ctx.targetId = targetId ∧ ctx.overhitDamage = damage - hpBefore ∧
      ctx.targetMaxHp = max 1 maxHp := by
  unfold captureOverhit at h
  by_cases hc : overHit ∧ hpBefore < damage
  · rw [if_pos hc] at h
    simp only [Option.some.injEq] at h
    subst h
    refine ⟨?_, ?_, rfl, rfl, rfl, rfl⟩
    · have hlt : hpBefore < damage := hc.2
      exact Nat.sub_pos_of_lt hlt
    · grind
  · rw [if_neg hc] at h; cases h

theorem captureOverhit_bonus_bounded (overHit : Bool) (damage hpBefore maxHp : Nat)
    (attackerId targetId : Nat) {ctx : OverhitContext}
    (h : captureOverhit overHit damage hpBefore maxHp attackerId targetId = some ctx)
    (hd : 0 ≤ (ctx.overhitDamage : Rat)) (hm : 0 < (ctx.targetMaxHp : Rat)) :
    overhitRatio (ctx.overhitDamage : Rat) (ctx.targetMaxHp : Rat) ≤ 1 / 4 :=
  C4Spec.Proofs.Rewards.overhitRatio_le_quarter _ _

theorem recordOverhitHit_target (state : OverhitState) (target attacker : Nat)
    (overHit : Bool) (damage hpBefore maxHp : Nat) :
    recordOverhitHit state target attacker overHit damage hpBefore maxHp target =
      match captureOverhit overHit damage hpBefore maxHp attacker target with
      | some ctx => some (attacker, ctx)
      | none => none := by
  unfold recordOverhitHit
  rw [if_pos rfl]
  cases captureOverhit overHit damage hpBefore maxHp attacker target <;> rfl

theorem recordOverhitHit_other (state : OverhitState) (target attacker : Nat)
    (overHit : Bool) (damage hpBefore maxHp t : Nat) (ht : t ≠ target) :
    recordOverhitHit state target attacker overHit damage hpBefore maxHp t = state t := by
  unfold recordOverhitHit; simp [ht]

theorem recordOverhitHit_capture_known (state : OverhitState) (target attacker : Nat)
    (damage hpBefore maxHp : Nat) (h : hpBefore < damage) :
    recordOverhitHit state target attacker true damage hpBefore maxHp target =
      some (attacker, { attackerId := attacker, targetId := target,
                        overhitDamage := damage - hpBefore, targetMaxHp := max 1 maxHp }) := by
  rw [recordOverhitHit_target, captureOverhit_of_eligible damage hpBefore maxHp attacker target h]

theorem recordOverhitHit_clears (state : OverhitState) (target attacker : Nat)
    (damage hpBefore maxHp : Nat) :
    recordOverhitHit state target attacker false damage hpBefore maxHp target = none := by
  rw [recordOverhitHit_target, captureOverhit_none_of_nonoverhit]

theorem consumeOverhit_matching (state : OverhitState) (attacker target : Nat)
    (ctx : OverhitContext) (h : state target = some (attacker, ctx)) :
    (consumeOverhit state attacker target).1 = some ctx ∧
      (consumeOverhit state attacker target).2 target = none := by
  unfold consumeOverhit
  rw [h]
  simp

theorem consumeOverhit_mismatch (state : OverhitState) (a attacker target : Nat)
    (ctx : OverhitContext) (h : state target = some (a, ctx)) (hne : a ≠ attacker) :
    (consumeOverhit state attacker target).1 = none ∧
      (consumeOverhit state attacker target).2 target = none := by
  unfold consumeOverhit
  rw [h]
  have hne' : ¬ (a = attacker) := hne
  simp [hne']

theorem consumeOverhit_none (state : OverhitState) (attacker target : Nat)
    (h : state target = none) :
    (consumeOverhit state attacker target).1 = none ∧
      (consumeOverhit state attacker target).2 target = none := by
  unfold consumeOverhit
  rw [h]
  simp

theorem consumeOverhit_other (state : OverhitState) (attacker target t : Nat)
    (ht : t ≠ target) :
    (consumeOverhit state attacker target).2 t = state t := by
  unfold consumeOverhit
  dsimp only
  cases h : state target <;> simp [ht]

theorem record_then_consume_matching (state : OverhitState) (attacker target : Nat)
    (damage hpBefore maxHp : Nat) (h : hpBefore < damage) :
    (consumeOverhit (recordOverhitHit state target attacker true damage hpBefore maxHp)
        attacker target).1 =
      some { attackerId := attacker, targetId := target,
             overhitDamage := damage - hpBefore, targetMaxHp := max 1 maxHp } ∧
    (consumeOverhit (recordOverhitHit state target attacker true damage hpBefore maxHp)
        attacker target).2 target = none := by
  have hrec := recordOverhitHit_capture_known state target attacker damage hpBefore maxHp h
  exact consumeOverhit_matching _ attacker target _ hrec

theorem record_then_consume_mismatch (state : OverhitState) (a attacker target : Nat)
    (damage hpBefore maxHp : Nat) (h : hpBefore < damage) (hne : a ≠ attacker) :
    (consumeOverhit (recordOverhitHit state target a true damage hpBefore maxHp)
        attacker target).1 = none := by
  have hrec := recordOverhitHit_capture_known state target a damage hpBefore maxHp h
  exact (consumeOverhit_mismatch _ a attacker target _ hrec hne).1

theorem consume_twice_second_none (state : OverhitState) (attacker target : Nat)
    {ctx : OverhitContext} (h : state target = some (attacker, ctx)) :
    (consumeOverhit (consumeOverhit state attacker target).2 attacker target).1 = none := by
  have h1 := (consumeOverhit_matching state attacker target ctx h).2
  exact (consumeOverhit_none _ attacker target h1).1

/-! ## Goal v13 final four-build combat proofs -/

theorem shieldConditionalPerfectRate_eq (df : Rat) :
    shieldConditionalPerfectRate df = 2 * df / 100 := rfl

theorem shieldConditionalPerfectRate_known_values :
    shieldConditionalPerfectRate 1 = 1 / 50 ∧
    shieldConditionalPerfectRate (101 / 100) = 101 / 5000 ∧
    shieldConditionalPerfectRate 2 = 1 / 25 := by
  unfold shieldConditionalPerfectRate; refine ⟨?_, ?_, ?_⟩ <;> grind

theorem rollShield_pts_eq_perfect_iff {df sr d : Rat} {f b : Bool} {rb rp : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    rollShield df sr d f b rb rp = .perfect ↔
      rb * 100 < shieldBlockRate sr d f b ∧ rp * 100 ≤ 2 * df := by
  unfold rollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hb : rb * 100 < shieldBlockRate sr d f b
  · rw [if_pos hb]
    by_cases hp : rp * 100 ≤ 2 * df
    · rw [if_pos hp]; simp [hb, hp]
    · rw [if_neg hp]; simp [hb, hp]
  · rw [if_neg hb]; simp [hb]

theorem rollShield_pts_eq_failed_iff {df sr d : Rat} {f b : Bool} {rb rp : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    rollShield df sr d f b rb rp = .failed ↔ shieldBlockRate sr d f b ≤ rb * 100 := by
  unfold rollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hb : rb * 100 < shieldBlockRate sr d f b
  · rw [if_pos hb]
    have hle : ¬ (shieldBlockRate sr d f b ≤ rb * 100) := by grind
    simp only [hle, iff_false]
    intro heq
    by_cases hp : rp * 100 ≤ 2 * df
    · rw [if_pos hp] at heq; cases heq
    · rw [if_neg hp] at heq; cases heq
  · rw [if_neg hb]
    have hle : shieldBlockRate sr d f b ≤ rb * 100 := by grind
    simp [hle]

theorem rollShield_pts_failed_of_not_facing (df sr d rb rp : Rat) (bow : Bool) :
    rollShield df sr d false bow rb rp = .failed := by
  unfold rollShield
  rw [shieldBlockRate_not_facing]
  simp

theorem rollShield_pts_known_outcomes :
    rollShield 1 20 (101 / 100) true false (1 / 10) (2 / 100) = .perfect ∧
    rollShield 1 20 (101 / 100) true false (1 / 10) (201 / 10000) = .succeed ∧
    rollShield (101 / 100) 20 (101 / 100) true false (1 / 10) (202 / 10000) = .perfect := by
  have hb : 0 < shieldBlockRate 20 (101 / 100) true false := by
    rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; grind
  refine ⟨?_, ?_, ?_⟩
  · rw [rollShield_pts_eq_perfect_iff hb]; rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; grind
  · unfold rollShield; rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; simp; grind
  · rw [rollShield_pts_eq_perfect_iff hb]; rw [shieldBlockRate_melee (by grind : (0 : Rat) < 20)]; grind

theorem shieldChances_pts_known_values :
    shieldChances 1 0 (101 / 100) true true = (0, 0) ∧
    shieldChances 1 20 (101 / 100) true false = (101 / 25000, 4949 / 25000) ∧
    shieldChances 2 20 (101 / 100) true false = (101 / 12500, 2424 / 12500) := by
  unfold shieldChances shieldChancesWith shieldConditionalPerfectRate shieldBlockRate
  refine ⟨?_, ?_, ?_⟩ <;> grind

theorem blowLocBonus_known_values :
    blowLocBonus true false = 13 / 10 ∧ blowLocBonus false false = 11 / 10 ∧
    blowLocBonus false true = 1 := by
  unfold blowLocBonus; simp

theorem blowHeightBonus_known_values :
    blowHeightBonus 0 = 11 / 10 ∧ blowHeightBonus (-25) = 9 / 10 ∧
    blowHeightBonus 25 = 13 / 10 ∧ blowHeightBonus (-100) = 9 / 10 ∧
    blowHeightBonus 100 = 13 / 10 := by
  unfold blowHeightBonus clampRat; refine ⟨?_, ?_, ?_, ?_, ?_⟩ <;> grind

theorem blowHeightBonus_bounds (z : Rat) :
    9 / 10 ≤ blowHeightBonus z ∧ blowHeightBonus z ≤ 13 / 10 := by
  have hb := clampRat_bounds z (-25) 25 (by grind)
  unfold blowHeightBonus; grind

theorem blowLandChance_le_80 (df brf bcp cbm : Rat) (z : Rat) (behind front : Bool) :
    blowLandChance df brf bcp cbm z behind front ≤ 80 := by
  unfold blowLandChance
  rw [Rat.min_def]
  split <;> grind

theorem blowLandChance_pts_known_values :
    blowLandChance (101 / 100) 1 73 1 0 true false = 2498639 / 1000000 ∧
    blowLandChance (101 / 100) 1 73 1 0 false true = 192203 / 100000 ∧
    blowLandChance (101 / 100) 1 7300 1 0 true false = 80 := by
  unfold blowLandChance blowLocBonus blowHeightBonus clampRat; refine ⟨?_, ?_, ?_⟩ <;> grind

theorem blowLands_pts_iff (df brf bcp cbm z roll : Rat) (behind front : Bool) :
    blowLands df brf bcp cbm z behind front roll = true ↔
      roll * 100 < blowLandChance df brf bcp cbm z behind front := by
  unfold blowLands; simp [decide_eq_true_eq]

theorem blowLands_pts_boundary :
    blowLands (101 / 100) 1 73 1 0 true false (2498639 / 100000000) = false := by
  have hch := (blowLandChance_pts_known_values).1
  unfold blowLands
  rw [decide_eq_false_iff_not, hch]
  grind

theorem blowCritAddConstant_eq : blowCritAddConstant = 6 := rfl

theorem blowCritRolls_pts_iff (df c roll : Rat) :
    blowCritRolls df c roll = true ↔ roll * 100 < df * c / 100 := by
  unfold blowCritRolls blowCritChancePct; simp [decide_eq_true_eq]

theorem applyBlowCrit_known_values :
    applyBlowCrit 100 (101 / 100) 45 0 = 200 ∧
    applyBlowCrit 100 (101 / 100) 45 (1 / 200) = 100 := by
  unfold applyBlowCrit blowCritRolls blowCritChancePct; simp; constructor <;> grind

theorem blowRawDamage_pts_known_values :
    blowRawDamage 100 50 1 1 1 1 0 0 1 1 1 0 50 false false = 210 ∧
    blowRawDamage 100 50 1 1 1 1 0 0 1 1 1 0 50 false true = 420 ∧
    blowRawDamage 100 50 1 1 1 1 0 0 1 1 (1 / 2) 0 50 true false = 105 ∧
    blowRawDamage 100 50 1 1 1 1 0 10 1 1 1 0 50 false false = 294 ∧
    blowRawDamage 100 50 1 1 1 2 0 0 1 1 1 0 50 false false = 420 ∧
    blowRawDamage 100 50 1 1 1 1 0 0 1 1 1 10 40 false false = 210 ∧
    blowRawDamage 100 50 1 1 1 1 0 0 1 1 1 0 (1 / 2) false false = 21000 ∧
    blowRawDamage 100 50 2 (1 / 2) 1 1 0 0 1 1 1 0 50 false false = 175 := by
  unfold blowRawDamage blowCritAddConstant
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> grind

theorem blowRawDamage_pts_pvp (pAtk power burst spread critDamage posMul posAdd critAdd
    targetMod attributeMod pvpMod shieldPDef pDef : Rat) :
    blowRawDamage pAtk power burst spread critDamage posMul posAdd critAdd
      targetMod attributeMod pvpMod shieldPDef pDef true false =
    pvpMod * blowRawDamage pAtk power burst spread critDamage posMul posAdd critAdd
      targetMod attributeMod pvpMod shieldPDef pDef false false := by
  unfold blowRawDamage; simp; grind

theorem magicCritRate_pts_eq (w mul add : Rat) :
    magicCritRate w mul add = w * (1 / 2) * mul + add := rfl

theorem magicCritRate_pts_known_values :
    magicCritRate 1 1 0 = 1 / 2 ∧
    magicCritRate (163 / 100) 4 0 = 163 / 50 ∧
    magicCritRate (163 / 100) 4 10 = 663 / 50 ∧
    magicCritRate 1 0 5 = 5 := by
  unfold magicCritRate; refine ⟨?_, ?_, ?_, ?_⟩ <;> grind

theorem magicCritRolls_pts_iff (w mul add roll : Rat) :
    magicCritRolls w mul add roll = true ↔
      roll * 100 < magicCritRate w mul add := by
  unfold magicCritRolls; simp [decide_eq_true_eq]

theorem magicCritRolls_pts_known_values :
    magicCritRolls 1 64 0 (319 / 1000) = true ∧
    magicCritRolls 1 64 0 (32 / 100) = false ∧
    magicCritRolls (163 / 100) 4 10 (1325 / 10000) = true ∧
    magicCritRolls (163 / 100) 4 10 (1326 / 10000) = false := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [magicCritRolls_pts_iff]; unfold magicCritRate; grind
  · unfold magicCritRolls magicCritRate; rw [decide_eq_false_iff_not]; grind
  · rw [magicCritRolls_pts_iff]; unfold magicCritRate; grind
  · unfold magicCritRolls magicCritRate; rw [decide_eq_false_iff_not]; grind

theorem magicCasterStateAdjust_known_values :
    magicCasterStateAdjust 0 = 0 ∧ magicCasterStateAdjust 1 = 0 ∧
    magicCasterStateAdjust 2 = 160 ∧ magicCasterStateAdjust 5 = 160 := by
  unfold magicCasterStateAdjust; refine ⟨?_, ?_, ?_, ?_⟩ <;> decide

theorem magicFullFailChance_bounds (tl ml : Int) (tw cw : Rat) (st : Int) :
    0 ≤ magicFullFailChance tl ml tw cw st ∧
      magicFullFailChance tl ml tw cw st ≤ 95 := by
  unfold magicFullFailChance magicResistChance
  exact clampRat_bounds _ 0 95 (by grind)

theorem magicHalfResistChance_bounds (tl ml : Int) (tw cw : Rat) (st : Int) :
    1 ≤ magicHalfResistChance tl ml tw cw st ∧
      magicHalfResistChance tl ml tw cw st ≤ 95 := by
  unfold magicHalfResistChance magicResistChance
  exact clampRat_bounds _ 1 95 (by grind)

theorem magicResistChance_known_values :
    magicFullFailChance 70 50 1 1 0 = 10 ∧
    magicHalfResistChance 70 50 1 1 0 = 40 ∧
    magicFullFailChance 50 50 1 1 0 = 0 ∧
    magicHalfResistChance 50 50 1 1 0 = 1 ∧
    magicFullFailChance 90 50 1 1 0 = 95 ∧
    magicHalfResistChance 90 50 1 1 0 = 95 ∧
    magicFullFailChance 70 50 2 1 0 = 40 ∧
    magicFullFailChance 50 50 1 1 2 = 30 ∧
    magicHalfResistChance 50 50 1 1 2 = 60 := by
  unfold magicFullFailChance magicHalfResistChance magicResistChance magicCasterStateAdjust clampRat
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> grind

theorem magicOutcome_pts_full_iff (tl ml : Int) (tw cw : Rat) (st : Int) (r1 r2 : Rat)
    (h1 : ¬ magicResistRolls (magicFullFailChance tl ml tw cw st) r1)
    (h2 : ¬ magicResistRolls (magicHalfResistChance tl ml tw cw st) r2) :
    magicOutcome tl ml tw cw st r1 r2 = .full := by
  unfold magicOutcome; rw [if_neg h1, if_neg h2]

theorem magicOutcome_pts_resisted (tl ml : Int) (tw cw : Rat) (st : Int) (r1 r2 : Rat)
    (h : magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true) :
    magicOutcome tl ml tw cw st r1 r2 = .resisted := by
  unfold magicOutcome; rw [if_pos h]

theorem magicOutcome_pts_not_resisted (tl ml : Int) (tw cw : Rat) (st : Int) (r1 r2 : Rat)
    (h : ¬ magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true) :
    magicOutcome tl ml tw cw st r1 r2 ≠ .resisted := by
  unfold magicOutcome; rw [if_neg h]; split <;> decide

theorem magicOutcome_pts_known_values :
    magicOutcome 70 50 1 1 0 (9 / 100) (1 / 10) = .resisted ∧
    magicOutcome 70 50 1 1 0 (1 / 10) (39 / 100) = .half ∧
    magicOutcome 70 50 1 1 0 (1 / 10) (40 / 100) = .full ∧
    magicOutcome 50 50 1 1 2 (29 / 100) (1 / 10) = .resisted ∧
    magicOutcome 50 50 1 1 2 (3 / 10) (59 / 100) = .half := by
  unfold magicOutcome magicResistRolls magicFullFailChance magicHalfResistChance
    magicResistChance magicCasterStateAdjust clampRat
  refine ⟨?_, ?_, ?_, ?_, ?_⟩ <;> grind

theorem truncTowardZero_of_nonneg_eq_floor {x : Rat} (hx : 0 ≤ x) :
    truncTowardZero x = Rat.floor x := by
  unfold truncTowardZero; rw [if_pos hx]

theorem truncTowardZero_known_values :
    truncTowardZero 0 = 0 ∧ truncTowardZero (5 / 2) = 2 ∧
    truncTowardZero (1 / 2) = 0 ∧ truncTowardZero 100 = 100 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [truncTowardZero_of_nonneg_eq_floor (by grind)]; apply ratFloor_eq_of_bounds <;> grind
  · rw [truncTowardZero_of_nonneg_eq_floor (by grind)]; apply ratFloor_eq_of_bounds <;> grind
  · rw [truncTowardZero_of_nonneg_eq_floor (by grind)]; apply ratFloor_eq_of_bounds <;> grind
  · rw [truncTowardZero_of_nonneg_eq_floor (by grind)]; apply ratFloor_eq_of_bounds <;> grind

theorem magicOutcomeDamage_pts_known_values :
    magicOutcomeDamage 100 .full false = 100 ∧
    magicOutcomeDamage 100 .full true = 400 ∧
    magicOutcomeDamage 100 .half false = 50 ∧
    magicOutcomeDamage 101 .half true = 202 ∧
    magicOutcomeDamage 1 .half false = 0 ∧
    magicOutcomeDamage 100 .resisted false = 1 ∧
    magicOutcomeDamage 100 .resisted true = 4 ∧
    magicOutcomeDamage (1009 / 10) .full false = 100 := by
  unfold magicOutcomeDamage magicOutcomeBaseRaw
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    (rw [truncTowardZero_of_nonneg_eq_floor (by grind)]; apply ratFloor_eq_of_bounds <;> grind)

theorem resolvePhysicalSkillPts_perfect (df sr d : Rat) (f b : Bool) (rb rp : Rat)
    (blow : Bool) (rawBlow rawMelee bdf bcp rbc : Rat)
    (h : rollShield df sr d f b rb rp = .perfect) :
    resolvePhysicalSkillPts df sr d f b rb rp blow rawBlow rawMelee bdf bcp rbc =
      (1, false, .perfect) := by
  unfold resolvePhysicalSkillPts; rw [h]; simp

theorem resolvePhysicalSkillPts_blocks_before_damage (df sr d : Rat) (f b : Bool)
    (rb rp : Rat) (blow : Bool) (rawBlow rawMelee bdf bcp rbc : Rat)
    (h : rollShield df sr d f b rb rp = .failed) :
    resolvePhysicalSkillPts df sr d f b rb rp blow rawBlow rawMelee bdf bcp rbc =
      (truncTowardZero (if blow then applyBlowCrit rawBlow bdf bcp rbc else rawMelee),
        false, .failed) := by
  unfold resolvePhysicalSkillPts; rw [h]; simp

/-! ## General two-stage magic resist, status and positional blow characterizations
(Goal v14 second wave) -/

theorem magicCasterStateAdjust_eq_zero_iff (state : Int) :
    magicCasterStateAdjust state = 0 ↔ state = 0 ∨ state = 1 := by
  unfold magicCasterStateAdjust
  by_cases h : state = 0 ∨ state = 1 <;> simp [h]

theorem magicCasterStateAdjust_eq_160_iff (state : Int) :
    magicCasterStateAdjust state = 160 ↔ state ≠ 0 ∧ state ≠ 1 := by
  unfold magicCasterStateAdjust
  by_cases h : state = 0 ∨ state = 1
  · rw [if_pos h]
    constructor
    · intro h0; exact absurd h0 (by decide)
    · intro hh; rcases hh with ⟨h1, h2⟩
      rcases h with h | h
      · exact absurd h h1
      · exact absurd h h2
  · rw [if_neg h]
    constructor
    · intro _; simp only [not_or] at h; exact h
    · intro _; rfl

theorem magicResistChance_bounds (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int) (hlo : lower ≤ upper) :
    lower ≤ magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state ∧
      magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state ≤ upper := by
  unfold magicResistChance
  exact clampRat_bounds _ lower upper hlo

theorem magicResistChance_eq_of_mem (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int)
    (hlo : lower ≤
      (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)))
    (hhi : (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)) ≤ upper) :
    magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state =
      (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)) := by
  unfold magicResistChance
  exact clampRat_eq_of_mem hlo hhi

theorem magicResistChance_eq_low (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int) (hlo : lower ≤ upper)
    (h : (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)) ≤ lower) :
    magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state = lower := by
  unfold magicResistChance
  exact clampRat_eq_low hlo h

theorem magicResistChance_eq_high (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int) (hlo : lower ≤ upper)
    (h : upper ≤ (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit))) :
    magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state = upper := by
  unfold magicResistChance
  exact clampRat_eq_high hlo h

theorem magicResistChance_eq_mid_iff (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int) (hlo : lower ≤ upper) :
    magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state =
      (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)) ↔
      lower ≤
        (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
          targetWit * targetWit) / (casterWit * casterWit)) ∧
        (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
          targetWit * targetWit) / (casterWit * casterWit)) ≤ upper := by
  unfold magicResistChance clampRat
  dsimp only
  by_cases h1 : (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
      targetWit * targetWit) / (casterWit * casterWit)) < lower
  · rw [if_pos h1]
    constructor
    · intro heq; exfalso; grind
    · rintro ⟨h2, _⟩; grind
  · by_cases h2 : upper < (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit))
    · rw [if_neg h1, if_pos h2]
      constructor
      · intro heq; exfalso; grind
      · rintro ⟨_, h3⟩; grind
    · rw [if_neg h1, if_neg h2]
      constructor
      · intro _; grind
      · intro _; rfl

theorem magicResistChance_eq_low_iff (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int) (hlo : lower ≤ upper) :
    magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state = lower ↔
      (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)) ≤ lower ∨ lower = upper := by
  unfold magicResistChance
  dsimp only
  by_cases h1 : (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
      targetWit * targetWit) / (casterWit * casterWit)) ≤ lower
  · rw [clampRat_eq_low hlo h1]
    constructor
    · intro _; exact Or.inl h1
    · intro _; rfl
  · by_cases h2 : upper ≤ (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit))
    · rw [clampRat_eq_high hlo h2]
      constructor
      · intro heq; right; exact heq.symm
      · intro hh; rcases hh with hlt | heq
        · exact absurd hlt h1
        · exact heq.symm
    · rw [clampRat_eq_of_mem (by grind) (by grind)]
      constructor
      · intro heq
        exfalso
        have : lower ≠ (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
          targetWit * targetWit) / (casterWit * casterWit)) := by grind
        exact this heq.symm
      · intro hh; rcases hh with hlt | heq
        · exact absurd hlt h1
        · exfalso; grind

theorem magicResistChance_eq_high_iff (targetLevel skillMagicLevel : Int) (targetWit casterWit offset
    lower upper : Rat) (state : Int) (hlo : lower ≤ upper) :
    magicResistChance targetLevel skillMagicLevel targetWit casterWit offset lower upper state = upper ↔
      upper ≤ (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit)) ∨ lower = upper := by
  unfold magicResistChance
  dsimp only
  by_cases h1 : (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
      targetWit * targetWit) / (casterWit * casterWit)) ≤ lower
  · rw [clampRat_eq_low hlo h1]
    constructor
    · intro heq; right; exact heq
    · intro hh; rcases hh with h2 | heq
      · have : lower = upper := by grind
        exact this
      · exact heq
  · by_cases h2 : upper ≤ (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
        targetWit * targetWit) / (casterWit * casterWit))
    · rw [clampRat_eq_high hlo h2]
      constructor
      · intro _; exact Or.inl h2
      · intro _; rfl
    · rw [clampRat_eq_of_mem (by grind) (by grind)]
      constructor
      · intro heq
        exfalso
        have : upper ≠ (((((targetLevel : Rat) - (skillMagicLevel : Rat)) * 7 + offset + magicCasterStateAdjust state) *
          targetWit * targetWit) / (casterWit * casterWit)) := by grind
        exact this heq.symm
      · intro hh; rcases hh with h2' | heq
        · exact absurd h2' h2
        · exfalso; grind

theorem magicFullFailChance_eq_raw (tl ml : Int) (tw cw : Rat) (st : Int) :
    magicFullFailChance tl ml tw cw st =
      clampRat (((((tl : Rat) - (ml : Rat)) * 7 + (-130) + magicCasterStateAdjust st) *
        tw * tw) / (cw * cw)) 0 95 := by
  unfold magicFullFailChance magicResistChance
  dsimp only

theorem magicHalfResistChance_eq_raw (tl ml : Int) (tw cw : Rat) (st : Int) :
    magicHalfResistChance tl ml tw cw st =
      clampRat (((((tl : Rat) - (ml : Rat)) * 7 + (-100) + magicCasterStateAdjust st) *
        tw * tw) / (cw * cw)) 1 95 := by
  unfold magicHalfResistChance magicResistChance
  dsimp only

theorem magicResistRolls_eq_true_iff (chance roll : Rat) :
    magicResistRolls chance roll = true ↔ roll * 100 < chance := by
  unfold magicResistRolls; exact decide_eq_true_iff

theorem magicResistRolls_eq_false_iff (chance roll : Rat) :
    magicResistRolls chance roll = false ↔ chance ≤ roll * 100 := by
  unfold magicResistRolls
  rw [decide_eq_false_iff_not]
  grind

theorem magicResistRolls_mono_chance {c1 c2 roll : Rat} (h : c1 ≤ c2)
    (h1 : magicResistRolls c1 roll = true) : magicResistRolls c2 roll = true := by
  rw [magicResistRolls_eq_true_iff] at h1 ⊢
  grind

theorem magicOutcome_eq_resisted_iff (tl ml : Int) (tw cw : Rat) (st : Int) (r1 r2 : Rat) :
    magicOutcome tl ml tw cw st r1 r2 = .resisted ↔
      magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true := by
  unfold magicOutcome
  by_cases h1 : magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true <;>
    by_cases h2 : magicResistRolls (magicHalfResistChance tl ml tw cw st) r2 = true <;>
    simp [h1, h2]

theorem magicOutcome_eq_half_iff (tl ml : Int) (tw cw : Rat) (st : Int) (r1 r2 : Rat) :
    magicOutcome tl ml tw cw st r1 r2 = .half ↔
      ¬ magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true ∧
        magicResistRolls (magicHalfResistChance tl ml tw cw st) r2 = true := by
  unfold magicOutcome
  by_cases h1 : magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true <;>
    by_cases h2 : magicResistRolls (magicHalfResistChance tl ml tw cw st) r2 = true <;>
    simp [h1, h2]

theorem magicOutcome_eq_full_iff (tl ml : Int) (tw cw : Rat) (st : Int) (r1 r2 : Rat) :
    magicOutcome tl ml tw cw st r1 r2 = .full ↔
      ¬ magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true ∧
        ¬ magicResistRolls (magicHalfResistChance tl ml tw cw st) r2 = true := by
  unfold magicOutcome
  by_cases h1 : magicResistRolls (magicFullFailChance tl ml tw cw st) r1 = true <;>
    by_cases h2 : magicResistRolls (magicHalfResistChance tl ml tw cw st) r2 = true <;>
    simp [h1, h2]

/-! ### Positional blow bonus characterizations -/

theorem blowLocBonus_behind_eq (front : Bool) : blowLocBonus true front = 13 / 10 := by
  unfold blowLocBonus; simp

theorem blowLocBonus_front_eq : blowLocBonus false true = 1 := by
  unfold blowLocBonus; simp

theorem blowLocBonus_side_eq : blowLocBonus false false = 11 / 10 := by
  unfold blowLocBonus; simp

theorem blowLocBonus_bounds (behind front : Bool) :
    1 ≤ blowLocBonus behind front ∧ blowLocBonus behind front ≤ 13 / 10 := by
  cases behind <;> cases front <;> simp [blowLocBonus] <;> grind

theorem blowLocBonus_eq_13_10_iff (behind front : Bool) :
    blowLocBonus behind front = 13 / 10 ↔ behind = true := by
  cases behind <;> cases front <;> simp [blowLocBonus] <;> try grind

theorem blowLocBonus_eq_one_iff (behind front : Bool) :
    blowLocBonus behind front = 1 ↔ behind = false ∧ front = true := by
  cases behind <;> cases front <;> simp [blowLocBonus] <;> try grind

theorem blowLocBonus_eq_11_10_iff (behind front : Bool) :
    blowLocBonus behind front = 11 / 10 ↔ behind = false ∧ front = false := by
  cases behind <;> cases front <;> simp [blowLocBonus] <;> try grind

theorem blowHeightBonus_eq (z : Rat) :
    blowHeightBonus z = 1 + (clampRat z (-25) 25 * (8 / 10) + 10) / 100 := rfl

theorem blowHeightBonus_mono {z1 z2 : Rat} (h : z1 ≤ z2) :
    blowHeightBonus z1 ≤ blowHeightBonus z2 := by
  unfold blowHeightBonus
  have hc : clampRat z1 (-25) 25 ≤ clampRat z2 (-25) 25 :=
    clampRat_mono (by grind) h
  grind

theorem blowHeightBonus_of_le_neg25 {z : Rat} (h : z ≤ -25) :
    blowHeightBonus z = 9 / 10 := by
  unfold blowHeightBonus
  rw [clampRat_eq_low (by grind) h]
  grind

theorem blowHeightBonus_of_ge_25 {z : Rat} (h : 25 ≤ z) :
    blowHeightBonus z = 13 / 10 := by
  unfold blowHeightBonus
  rw [clampRat_eq_high (by grind) h]
  grind

theorem blowHeightBonus_of_mem {z : Rat} (h1 : -25 ≤ z) (h2 : z ≤ 25) :
    blowHeightBonus z = 1 + (z * (8 / 10) + 10) / 100 := by
  unfold blowHeightBonus
  rw [clampRat_eq_of_mem h1 h2]

theorem blowHeightBonus_mid {z : Rat} (h1 : -25 ≤ z) (h2 : z ≤ 25) :
    blowHeightBonus z = 11 / 10 + z / 125 := by
  rw [blowHeightBonus_of_mem h1 h2]
  grind

end C4Spec.Proofs.Combat
