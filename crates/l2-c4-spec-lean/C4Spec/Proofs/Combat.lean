import C4Spec.Combat
import C4Spec.Proofs.Rewards
import C4Spec.Proofs.Stats
import C4Spec.Proofs.Rounding

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Combat

open C4Spec.Combat C4Spec.Rewards C4Spec.Rounding C4Spec.Stats
open C4Spec.Proofs.Rewards C4Spec.Proofs.Stats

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

theorem rollShield_eq_perfect_iff {sr d : Rat} {f b : Bool} {rp rb : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    rollShield sr d f b rp rb = .perfect ↔ 95 < rp * 100 := by
  unfold rollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hp : 95 < rp * 100
  · rw [if_pos hp]; simp [hp]
  · rw [if_neg hp]
    by_cases hr : rb * 100 < shieldBlockRate sr d f b
    · rw [if_pos hr]; simp [hp]
    · rw [if_neg hr]; simp [hp]

theorem rollShield_eq_succeed_iff {sr d : Rat} {f b : Bool} {rp rb : Rat}
    (h : 0 < shieldBlockRate sr d f b) (hp : ¬ (95 < rp * 100)) :
    rollShield sr d f b rp rb = .succeed ↔ rb * 100 < shieldBlockRate sr d f b := by
  unfold rollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h', if_neg hp]
  by_cases hr : rb * 100 < shieldBlockRate sr d f b
  · rw [if_pos hr]; simp [hr]
  · rw [if_neg hr]; simp [hr]

theorem rollShield_eq_failed_iff {sr d : Rat} {f b : Bool} {rp rb : Rat}
    (h : 0 < shieldBlockRate sr d f b) :
    rollShield sr d f b rp rb = .failed ↔
      rp * 100 ≤ 95 ∧ shieldBlockRate sr d f b ≤ rb * 100 := by
  unfold rollShield
  dsimp only
  have h' : ¬ (shieldBlockRate sr d f b ≤ 0) := by grind
  rw [if_neg h']
  by_cases hp : 95 < rp * 100
  · rw [if_pos hp]; constructor
    · intro heq; cases heq
    · intro hh; grind
  · rw [if_neg hp]
    by_cases hr : rb * 100 < shieldBlockRate sr d f b
    · rw [if_pos hr]; constructor
      · intro heq; cases heq
      · intro hh; grind
    · rw [if_neg hr]; simp; grind

theorem rollShield_failed_of_not_facing (sr d rp rb : Rat) (bow : Bool) :
    rollShield sr d false bow rp rb = .failed := by
  unfold rollShield
  rw [shieldBlockRate_not_facing]
  simp

theorem rollShield_failed_of_nonpos {sr d : Rat} (hs : sr ≤ 0) (f b : Bool)
    (rp rb : Rat) : rollShield sr d f b rp rb = .failed := by
  unfold rollShield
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

theorem rollShield_perfect_takes_precedence {sr d : Rat} {f b : Bool} {rp rb : Rat}
    (h : 0 < shieldBlockRate sr d f b) (hp : 95 < rp * 100) :
    rollShield sr d f b rp rb = .perfect :=
  (rollShield_eq_perfect_iff (sr := sr) (d := d) (f := f) (b := b) (rp := rp) (rb := rb) h).mpr hp

theorem rollShield_succeed_mono_rate {sr d : Rat} {f b : Bool} {rp rb : Rat}
    (h1 : 0 < shieldBlockRate sr d f b) (hs : rollShield sr d f b rp rb = .succeed)
    {sr2 : Rat} (hle : shieldBlockRate sr d f b ≤ shieldBlockRate sr2 d f b) :
    rollShield sr2 d f b rp rb = .perfect ∨
      rollShield sr2 d f b rp rb = .succeed := by
  have hnotperfect : ¬ (95 < rp * 100) := by
    intro hp
    have := (rollShield_eq_perfect_iff (sr := sr) (d := d) (f := f) (b := b) (rp := rp) (rb := rb) h1).mpr hp
    rw [hs] at this; cases this
  have hgt : rb * 100 < shieldBlockRate sr d f b :=
    (rollShield_eq_succeed_iff (sr := sr) (d := d) (f := f) (b := b) (rp := rp) (rb := rb) h1 hnotperfect).mp hs
  have h2 : 0 < shieldBlockRate sr2 d f b := by grind
  by_cases hp : 95 < rp * 100
  · left
    exact (rollShield_eq_perfect_iff (sr := sr2) (d := d) (f := f) (b := b) (rp := rp) (rb := rb) h2).mpr hp
  · right
    exact (rollShield_eq_succeed_iff (sr := sr2) (d := d) (f := f) (b := b) (rp := rp) (rb := rb) h2 hp).mpr (by grind)

theorem shieldChances_zero (d : Rat) (f b : Bool) :
    shieldChances 0 d f b = (0, 0) := by
  unfold shieldChances
  rw [shieldBlockRate_nonpos (show (0 : Rat) ≤ 0 by grind) f b]
  simp

theorem shieldChances_bounds (sr d : Rat) (f b : Bool) :
    0 ≤ (shieldChances sr d f b).1 ∧ (shieldChances sr d f b).1 ≤ 1 ∧
    0 ≤ (shieldChances sr d f b).2 ∧
    (shieldChances sr d f b).1 + (shieldChances sr d f b).2 ≤ 1 := by
  unfold shieldChances shieldPerfectBlockRate
  dsimp only
  by_cases h : shieldBlockRate sr d f b ≤ 0
  · rw [if_pos h]; refine ⟨?_, ?_, ?_, ?_⟩ <;> grind
  · rw [if_neg h]
    have hr : 0 < shieldBlockRate sr d f b := by grind
    refine ⟨?_, ?_, ?_, ?_⟩ <;> grind

theorem shieldChances_melee_rate (sr : Rat) (h : 0 < sr) :
    shieldChances sr (101 / 100) true false =
      (1 / 20, (19 / 20) * min (sr * (101 / 100) / 100) 1) := by
  unfold shieldChances shieldPerfectBlockRate
  dsimp only
  rw [shieldBlockRate_melee h]
  have hr : (sr * (101 / 100) : Rat) = 101 * sr / 100 := by grind
  rw [hr]
  have hpos : ¬ (101 * sr / 100 ≤ 0) := by grind
  rw [if_neg hpos]
  apply Prod.ext <;> grind

theorem shieldChances_known_values :
    shieldChances 0 (101 / 100) true true = (0, 0) ∧
    shieldChances 20 (101 / 100) true false = (1 / 20, 1919 / 10000) ∧
    shieldChances 20 (101 / 100) true true = (1 / 20, 24947 / 100000) ∧
    shieldChances 5 (101 / 100) true false = (1 / 20, 1919 / 40000) ∧
    shieldChances 5 (101 / 100) true true = (1 / 20, 24947 / 400000) ∧
    shieldChances 40 (101 / 100) true false = (1 / 20, 1919 / 5000) ∧
    shieldChances 40 (101 / 100) true true = (1 / 20, 24947 / 50000) := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact shieldChances_zero (101 / 100) true true
  · rw [shieldChances_melee_rate 20 (by grind : (0 : Rat) < 20)]
    have hmin : min ((20 * (101 / 100) : Rat) / 100) 1 = 101 / 500 := by grind
    rw [hmin]; apply Prod.ext <;> grind
  · unfold shieldChances
    dsimp only
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 20)]
    have hrate : ((20 * (101 / 100) * (13 / 10) : Rat)) = 1313 / 50 := by grind
    rw [hrate]
    have hpos : ¬ ((1313 / 50 : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((1313 / 50 : Rat)) / 100) 1 = 1313 / 5000 := by grind
    rw [hmin]; unfold shieldPerfectBlockRate; apply Prod.ext <;> grind
  · rw [shieldChances_melee_rate 5 (by grind : (0 : Rat) < 5)]
    have hmin : min ((5 * (101 / 100) : Rat) / 100) 1 = 101 / 2000 := by grind
    rw [hmin]; apply Prod.ext <;> grind
  · unfold shieldChances
    dsimp only
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 5)]
    have hrate : ((5 * (101 / 100) * (13 / 10) : Rat)) = 1313 / 200 := by grind
    rw [hrate]
    have hpos : ¬ ((1313 / 200 : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((1313 / 200 : Rat)) / 100) 1 = 1313 / 20000 := by grind
    rw [hmin]; unfold shieldPerfectBlockRate; apply Prod.ext <;> grind
  · rw [shieldChances_melee_rate 40 (by grind : (0 : Rat) < 40)]
    have hmin : min ((40 * (101 / 100) : Rat) / 100) 1 = 101 / 250 := by grind
    rw [hmin]; apply Prod.ext <;> grind
  · unfold shieldChances
    dsimp only
    rw [shieldBlockRate_bow (by grind : (0 : Rat) < 40)]
    have hrate : ((40 * (101 / 100) * (13 / 10) : Rat)) = 1313 / 25 := by grind
    rw [hrate]
    have hpos : ¬ ((1313 / 25 : Rat) ≤ 0) := by grind
    rw [if_neg hpos]
    have hmin : min (((1313 / 25 : Rat)) / 100) 1 = 1313 / 2500 := by grind
    rw [hmin]; unfold shieldPerfectBlockRate; apply Prod.ext <;> grind

theorem rollShield_known_outcomes :
    rollShield 20 (101 / 100) true false (96 / 100) 0 = .perfect ∧
    rollShield 20 (101 / 100) true false (94 / 100) (1 / 10) = .succeed ∧
    rollShield 20 (101 / 100) true false (94 / 100) (1 / 2) = .failed ∧
    rollShield 80 (11 / 10) false false (99 / 100) 0 = .failed ∧
    rollShield 20 (101 / 100) true true (94 / 100) (1 / 5) = .succeed ∧
    rollShield 20 (51 / 25) true false (94 / 100) (4 / 5) = .failed := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [rollShield_eq_perfect_iff (by rw [shieldBlockRate_melee (by grind)]; grind)]; grind
  · rw [rollShield_eq_succeed_iff (by rw [shieldBlockRate_melee (by grind)]; grind) (by grind)]
    rw [shieldBlockRate_melee (by grind)]; grind
  · rw [rollShield_eq_failed_iff (by rw [shieldBlockRate_melee (by grind)]; grind)]
    rw [shieldBlockRate_melee (by grind)]; constructor <;> grind
  · exact rollShield_failed_of_not_facing 80 (11 / 10) (99 / 100) 0 false
  · rw [rollShield_eq_succeed_iff (by rw [shieldBlockRate_bow (by grind)]; grind) (by grind)]
    rw [shieldBlockRate_bow (by grind)]; grind
  · rw [rollShield_eq_failed_iff (by rw [shieldBlockRate_melee (by grind)]; grind)]
    rw [shieldBlockRate_melee (by grind)]; constructor <;> grind

/-! ## Blow land (`hit.blow_land`) -/

theorem blowLandChance_cond0 (dex rateMul : Rat) (behind front : Bool) :
    blowLandChance 0 dex rateMul behind front = 100 := by
  unfold blowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((0 &&& 8) ≠ 0 ∧ !behind) := by
    have h0 : (0 &&& 8) = 0 := by decide
    simp [h0]
  have h2 : (0 &&& 16) = 0 := by decide
  rw [if_neg h1, if_pos h2]

theorem blowLandChance_cond8_behind (dex rateMul : Rat) (front : Bool) :
    blowLandChance 8 dex rateMul true front = 100 := by
  unfold blowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((8 &&& 8) ≠ 0 ∧ !true) := by decide
  have h2 : (8 &&& 16) = 0 := by decide
  rw [if_neg h1, if_pos h2]

theorem blowLandChance_cond8_front (dex rateMul : Rat) :
    blowLandChance 8 dex rateMul false false = 0 := by
  unfold blowLandChance blowCondBehind blowCondCrit
  have h1 : ((8 &&& 8) ≠ 0 ∧ !false) := by decide
  rw [if_pos h1]

theorem blowLandChance_cond16 (dex rateMul : Rat) (behind front : Bool) :
    blowLandChance 16 dex rateMul behind front =
      max 0 (blowBaseChance behind front * (1 + (dex - 20) / 100) * rateMul) := by
  unfold blowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((16 &&& 8) ≠ 0 ∧ !behind) := by
    have h0 : (16 &&& 8) = 0 := by decide
    simp [h0]
  have h2 : ¬ ((16 &&& 16) = 0) := by decide
  rw [if_neg h1, if_neg h2]

theorem blowLandChance_cond24_behind (dex rateMul : Rat) (front : Bool) :
    blowLandChance 24 dex rateMul true front =
      max 0 (blowBaseChance true front * (1 + (dex - 20) / 100) * rateMul) := by
  unfold blowLandChance blowCondBehind blowCondCrit
  have h1 : ¬ ((24 &&& 8) ≠ 0 ∧ !true) := by decide
  have h2 : ¬ ((24 &&& 16) = 0) := by decide
  rw [if_neg h1, if_neg h2]

theorem blowLandChance_cond24_side (dex rateMul : Rat) :
    blowLandChance 24 dex rateMul false false = 0 := by
  unfold blowLandChance blowCondBehind blowCondCrit
  have h1 : ((24 &&& 8) ≠ 0 ∧ !false) := by decide
  rw [if_pos h1]

theorem blowLandChance_nonneg (cond : Nat) (dex rateMul : Rat) (behind front : Bool) :
    0 ≤ blowLandChance cond dex rateMul behind front := by
  unfold blowLandChance
  by_cases h1 : (cond &&& blowCondBehind) ≠ 0 ∧ !behind
  · rw [if_pos h1]; grind
  · rw [if_neg h1]
    by_cases h2 : (cond &&& blowCondCrit) = 0
    · rw [if_pos h2]; grind
    · rw [if_neg h2]; grind

theorem blowBaseChance_nonneg (behind front : Bool) : 0 ≤ blowBaseChance behind front := by
  unfold blowBaseChance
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
    (h : r1 ≤ r2) (hbase : 0 ≤ blowBaseChance behind front * (1 + (dex - 20) / 100)) :
    blowLandChance cond dex r1 behind front ≤ blowLandChance cond dex r2 behind front := by
  unfold blowLandChance
  by_cases h1 : (cond &&& blowCondBehind) ≠ 0 ∧ !behind
  · rw [if_pos h1, if_pos h1]; grind
  · rw [if_neg h1, if_neg h1]
    by_cases h2 : (cond &&& blowCondCrit) = 0
    · rw [if_pos h2, if_pos h2]; grind
    · rw [if_neg h2, if_neg h2]
      have hm := max0_mul_mono (B := blowBaseChance behind front * (1 + (dex - 20) / 100)) hbase h
      have e1 : blowBaseChance behind front * (1 + (dex - 20) / 100) * r1 =
          (blowBaseChance behind front * (1 + (dex - 20) / 100)) * r1 := by grind
      have e2 : blowBaseChance behind front * (1 + (dex - 20) / 100) * r2 =
          (blowBaseChance behind front * (1 + (dex - 20) / 100)) * r2 := by grind
      rw [e1, e2]; exact hm

theorem blowLandChance_known_values :
    blowLandChance 0 20 1 true false = 100 ∧
    blowLandChance 8 20 1 true false = 100 ∧
    blowLandChance 8 20 1 false true = 0 ∧
    blowLandChance 16 20 1 true false = 70 ∧
    blowLandChance 16 20 1 false false = 60 ∧
    blowLandChance 16 20 1 false true = 50 ∧
    blowLandChance 24 20 1 true false = 70 ∧
    blowLandChance 24 20 1 false false = 0 ∧
    blowLandChance 16 30 1 true false = 77 ∧
    blowLandChance 16 30 1 false false = 66 ∧
    blowLandChance 16 30 1 false true = 55 ∧
    blowLandChance 16 10 1 true false = 63 ∧
    blowLandChance 16 30 (3 / 2) true false = 231 / 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact blowLandChance_cond0 20 1 true false
  · exact blowLandChance_cond8_behind 20 1 false
  · exact blowLandChance_cond8_front 20 1
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond24_behind]; unfold blowBaseChance; simp; grind
  · exact blowLandChance_cond24_side 20 1
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  · rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind

theorem blowLands_eq_true_iff (cond : Nat) (dex rateMul : Rat) (behind front : Bool)
    (roll : Rat) :
    blowLands cond dex rateMul behind front roll = true ↔
      blowLandChance cond dex rateMul behind front > 0 ∧
        ((cond &&& blowCondCrit) = 0 ∨
          blowLandChance cond dex rateMul behind front ≥ roll * 100) := by
  unfold blowLands
  by_cases h : blowLandChance cond dex rateMul behind front ≤ 0
  · rw [if_pos h]; constructor
    · intro hf; cases hf
    · intro hh; have := hh.1; grind
  · rw [if_neg h]
    have hpos : 0 < blowLandChance cond dex rateMul behind front := by grind
    by_cases hc : (cond &&& blowCondCrit) = 0
    · rw [if_pos hc]; simp [hpos, hc]
    · rw [if_neg hc, decide_eq_true_iff]
      constructor
      · intro hge; exact ⟨hpos, Or.inr hge⟩
      · rintro ⟨_, hge | hge⟩
        · exact absurd hge hc
        · exact hge

theorem blowLands_none_auto (dex rateMul roll : Rat) (behind front : Bool) :
    blowLands 0 dex rateMul behind front roll = true := by
  rw [blowLands_eq_true_iff, blowLandChance_cond0]
  constructor <;> grind

theorem blowLands_behind_only_front_fails (dex rateMul roll : Rat) :
    blowLands 8 dex rateMul false false roll = false := by
  unfold blowLands
  rw [blowLandChance_cond8_front]
  simp

theorem blowLands_crit_roll_known :
    blowLands 16 30 1 true false (769 / 1000) = true ∧
    blowLands 16 30 1 true false (771 / 1000) = false ∧
    blowLands 16 30 1 true false (77 / 100) = true := by
  have hc : blowLandChance 16 30 1 true false = 77 := by
    rw [blowLandChance_cond16]; unfold blowBaseChance; simp; grind
  refine ⟨?_, ?_, ?_⟩
  · rw [blowLands_eq_true_iff, hc]; constructor <;> grind
  · cases h : blowLands 16 30 1 true false (771 / 1000) with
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

theorem magicResistedDamage_zero : magicResistedDamage = 0 := rfl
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
  dsimp only
  have hr : clampRat (1 / 2) 0 (999999999999 / 1000000000000) = 1 / 2 :=
    clampRat_eq_of_mem (by grind) (by grind)
  rw [hr]
  have hf : Rat.floor ((1 / 2 : Rat) * (2 * ((n : Nat) : Rat) + 1)) = (n : Int) := by
    apply ratFloor_eq_of_bounds <;> push_cast <;> grind
  rw [hf]
  push_cast; grind

theorem spreadMultiplier_0 (n : Nat) : spreadMultiplier n 0 = 1 - (n : Rat) / 100 := by
  unfold spreadMultiplier
  dsimp only
  rw [clampRat_eq_of_mem (by grind) (by grind)]
  have hf : Rat.floor ((0 : Rat) * (2 * ((n : Nat) : Rat) + 1)) = 0 := by
    apply ratFloor_eq_of_bounds <;> push_cast <;> grind
  rw [hf]
  push_cast; grind

theorem spreadMultiplier_quarter_20 : spreadMultiplier 20 (1 / 4) = 9 / 10 := by
  unfold spreadMultiplier
  dsimp only
  rw [clampRat_eq_of_mem (by grind) (by grind)]
  have hf : Rat.floor ((1 / 4 : Rat) * (2 * ((20 : Nat) : Rat) + 1)) = 10 := by
    apply ratFloor_eq_of_bounds <;> push_cast <;> grind
  rw [hf]
  push_cast; grind

theorem spreadMultiplier_threequarter_20 : spreadMultiplier 20 (3 / 4) = 11 / 10 := by
  unfold spreadMultiplier
  dsimp only
  rw [clampRat_eq_of_mem (by grind) (by grind)]
  have hf : Rat.floor ((3 / 4 : Rat) * (2 * ((20 : Nat) : Rat) + 1)) = 30 := by
    apply ratFloor_eq_of_bounds <;> push_cast <;> grind
  rw [hf]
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
    blowRawDamage 100 10 50 50 false 1 0 (1 / 2) = 215 ∧
    blowRawDamage 100 10 50 50 false (3 / 2) 100 (1 / 2) = 1230 ∧
    blowRawDamage 100 10 50 50 false (23 / 20) 857 (1 / 2) = 40226 / 5 ∧
    blowRawDamage 100 10 50 50 true 1 0 (1 / 2) = 355 ∧
    blowRawDamage 100 10 50 50 true (3 / 2) 100 (1 / 2) = 1440 ∧
    blowRawDamage 100 10 50 50 false 1 0 0 = 210 ∧
    blowRawDamage 100 10 50 50 false 1 0 1 = 220 ∧
    blowRawDamage 100 10 0 50 false 1 0 (1 / 2) = 10505 ∧
    blowRawDamage 100 10 50 0 false 1 0 (1 / 2) = 145 ∧
    blowRawDamage 100 10 50 200 false 1 0 (1 / 2) = 425 ∧
    blowRawDamage 100 20 80 40 false (3 / 2) 10 (1 / 4) = 393 / 160 * 100 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  all_goals first
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; simp; grind)
    | (unfold blowRawDamage; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)
    | (unfold blowRawDamage; rw [clamp01_eq (by grind) (by grind)]; simp; grind)

/-! ## Magic raw damage (`damage.magic_formula`) -/

theorem magicShotMul_known_values :
    magicShotMul false false = 1 ∧ magicShotMul true false = 2 ∧
    magicShotMul false true = 4 ∧ magicShotMul true true = 4 := by
  unfold magicShotMul; decide

theorem boostedMAtk_known_values :
    boostedMAtk 100 false false = 100 ∧ boostedMAtk 100 true false = 200 ∧
    boostedMAtk 100 false true = 400 ∧ boostedMAtk 0 true true = 0 := by
  unfold boostedMAtk magicShotMul; decide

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
  unfold magicRawDamage; simp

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
  · rw [if_neg h]

theorem strIndex_known_values :
    strIndex 0 = 1 ∧ strIndex (-5) = 1 ∧ strIndex 1 = 1 ∧ strIndex 20 = 20 ∧
    strIndex (103 / 5) = 21 ∧ strIndex 99 = 99 ∧ strIndex 120 = 99 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold strIndex; rw [roundHalfUpClamped_zero]; decide
  · unfold strIndex; rw [roundHalfUpClamped_nonpos (by grind : (-5 : Rat) ≤ 0)]; decide
  · unfold strIndex; rw [roundHalfUpClamped_natCast]; decide
  · unfold strIndex; rw [roundHalfUpClamped_natCast]; decide
  · unfold strIndex
    have h : roundHalfUpClamped (103 / 5) = 21 := by
      apply roundHalfUpClamped_eq_nat_of_bounds <;> grind
    rw [h]; decide
  · unfold strIndex; rw [roundHalfUpClamped_natCast]; decide
  · unfold strIndex; rw [roundHalfUpClamped_natCast]; decide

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
    physicalSkillCritRateAt 15 0 m = 9 / 2 ∧
      physicalSkillCritRateAt 15 (-5) m = 9 / 2 := by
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
    magicCritRate wit mul add w = 8 * (if w then wit else 1) * mul + add := by
  unfold magicCritRate; exact clampRat_eq_of_mem h1 h2

theorem magicCritRate_eq_zero {wit mul add : Rat} {w : Bool}
    (h : 8 * (if w then wit else 1) * mul + add ≤ 0) :
    magicCritRate wit mul add w = 0 := by
  unfold magicCritRate; exact clampRat_eq_low (by grind) h

theorem magicCritRate_eq_cap {wit mul add : Rat} {w : Bool}
    (h : 300 ≤ 8 * (if w then wit else 1) * mul + add) :
    magicCritRate wit mul add w = 300 := by
  unfold magicCritRate; exact clampRat_eq_high (by grind) h

theorem magicCritRate_bounds (wit mul add : Rat) (w : Bool) :
    0 ≤ magicCritRate wit mul add w ∧ magicCritRate wit mul add w ≤ 300 :=
  clampRat_bounds _ 0 300 (by grind)

theorem magicCritRate_known_values :
    magicCritRate 20 1 0 false = 8 ∧
    magicCritRate 20 4 0 false = 32 ∧
    magicCritRate 20 1 10 false = 18 ∧
    magicCritRate 20 1 0 true = 8 ∧
    magicCritRate (163 / 100) 1 0 true = 326 / 25 ∧
    magicCritRate (163 / 100) 4 0 true = 1304 / 25 ∧
    magicCritRate (163 / 100) 4 10 true = 1554 / 25 ∧
    magicCritRate (265 / 100) 1 0 true = 106 / 5 ∧
    magicCritRate 20 (7 / 10) 0 true = 28 / 5 ∧
    magicCritRate (236 / 5) 1 0 true = 300 ∧
    magicCritRate (163 / 100) 100 0 true = 300 ∧
    magicCritRate 20 1 (-100) true = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_of_mem (by grind) (by grind)]; grind
  · rw [magicCritRate_eq_cap (by grind)]
  · rw [magicCritRate_eq_cap (by grind)]
  · rw [magicCritRate_eq_zero (by grind)]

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
  unfold magicCritRaw; simp; grind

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

end C4Spec.Proofs.Combat