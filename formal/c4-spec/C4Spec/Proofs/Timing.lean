import C4Spec.Proofs.Combat
import C4Spec.Timing

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Timing

open C4Spec.Timing C4Spec.Combat C4Spec.Stats C4Spec.Rounding
open C4Spec.Proofs.Stats C4Spec.Proofs.Combat C4Spec.Proofs.Rounding

/-! ## Attack timing -/

theorem meleeCycleMs_low {atkSpd : Nat} (h : atkSpd < 2) : meleeCycleMs atkSpd = 2700 := by
  unfold meleeCycleMs; rw [if_pos h]

theorem meleeCycleMs_high {atkSpd : Nat} (h : 2 ≤ atkSpd) :
    meleeCycleMs atkSpd = 470000 / (atkSpd : Rat) := by
  unfold meleeCycleMs; rw [if_neg (by omega)]

theorem meleeDrawMs_eq (atkSpd : Nat) :
    meleeDrawMs atkSpd = meleeCycleMs atkSpd * (644 / 1000) := rfl

theorem bowDrawMs_low {atkSpd : Nat} (h : atkSpd < 2) : bowDrawMs atkSpd = 2700 := by
  unfold bowDrawMs; rw [if_pos h]

theorem bowDrawMs_high {atkSpd : Nat} (h : 2 ≤ atkSpd) :
    bowDrawMs atkSpd = (1500 * 345) / (atkSpd : Rat) := by
  unfold bowDrawMs; rw [if_neg (by omega)]

theorem bowReuseMs_low {atkSpd : Nat} (h : atkSpd < 2) (d m : Rat) :
    bowReuseMs atkSpd d m = 2700 := by
  unfold bowReuseMs; rw [if_pos h]

theorem bowReuseMs_high {atkSpd : Nat} (h : 2 ≤ atkSpd) (d m : Rat) :
    bowReuseMs atkSpd d m = (d * m * 345) / (atkSpd : Rat) := by
  unfold bowReuseMs; rw [if_neg (by omega)]

theorem bowCycleMs_eq (atkSpd : Nat) (d m : Rat) :
    bowCycleMs atkSpd d m = bowDrawMs atkSpd + bowReuseMs atkSpd d m := rfl

theorem melee_timing_known_values :
    meleeCycleMs 0 = 2700 ∧ meleeDrawMs 0 = 8694/5 ∧
    meleeCycleMs 1 = 2700 ∧ meleeDrawMs 1 = 8694/5 ∧
    meleeCycleMs 2 = 235000 ∧ meleeDrawMs 2 = 151340 ∧
    meleeCycleMs 100 = 4700 ∧ meleeDrawMs 100 = 15134/5 ∧
    meleeCycleMs 278 = 235000/139 ∧ meleeDrawMs 278 = 151340/139 ∧
    meleeCycleMs 333 = 470000/333 ∧ meleeDrawMs 333 = 302680/333 ∧
    meleeCycleMs 1000 = 470 ∧ meleeDrawMs 1000 = 7567/25 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (simp [meleeCycleMs, meleeDrawMs] <;> grind)

theorem bow_timing_known_values :
    bowDrawMs 0 = 2700 ∧ bowReuseMs 0 (1500) (1) = 2700 ∧ bowCycleMs 0 (1500) (1) = 5400 ∧
    bowDrawMs 1 = 2700 ∧ bowReuseMs 1 (1500) (1) = 2700 ∧ bowCycleMs 1 (1500) (1) = 5400 ∧
    bowDrawMs 2 = 258750 ∧ bowReuseMs 2 (1500) (1) = 258750 ∧ bowCycleMs 2 (1500) (1) = 517500 ∧
    bowDrawMs 278 = 258750/139 ∧ bowReuseMs 278 (1500) (1) = 258750/139 ∧ bowCycleMs 278 (1500) (1) = 517500/139 ∧
    bowDrawMs 333 = 57500/37 ∧ bowReuseMs 333 (1500) (1) = 57500/37 ∧ bowCycleMs 333 (1500) (1) = 115000/37 ∧
    bowDrawMs 500 = 1035 ∧ bowReuseMs 500 (1500) (1) = 1035 ∧ bowCycleMs 500 (1500) (1) = 2070 ∧
    bowDrawMs 345 = 1500 ∧ bowReuseMs 345 (1200) (3/2) = 1800 ∧ bowCycleMs 345 (1200) (3/2) = 3300 ∧
    bowDrawMs 345 = 1500 ∧ bowReuseMs 345 (1500) (1/2) = 750 ∧ bowCycleMs 345 (1500) (1/2) = 2250 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (simp [bowDrawMs, bowReuseMs, bowCycleMs] <;> grind)

theorem skillHitTime_known_values :
    skillHitTime 1000 333 false false false = 1000 ∧
    skillHitTime 1000 333 true false false = 1000 ∧
    skillHitTime 400 333 false false false = 400 ∧
    skillHitTime 400 333 true true false = 280 ∧
    skillHitTime 400 333 false false true = 400 ∧
    skillHitTime 500 500 true false false = 500 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · simp [skillHitTime] <;> grind
  · simp [skillHitTime] <;> grind
  · simp [skillHitTime] <;> grind
  · unfold skillHitTime
    rw [if_neg (by decide)]
    have hf : Rat.floor (((400 : Rat) / 333) * 333 * (7 / 10)) = 280 := by
      apply ratFloor_eq_of_bounds <;> grind
    simp [hf]
  · simp [skillHitTime] <;> grind
  · simp [skillHitTime] <;> grind

theorem skillHitTime_f64_floor_boundary :
    skillHitTime 1000 333 true true false = 700 := by
  unfold skillHitTime
  rw [if_neg (by decide)]
  have hf : Rat.floor (((1000 : Rat) / 333) * 333 * (7 / 10)) = 700 := by
    apply ratFloor_eq_of_bounds <;> grind
  simp [hf] <;> grind

theorem skillHitTime_static (b s : Nat) (magic spiritshot : Bool) :
    skillHitTime b s magic spiritshot true = (b : Rat) := by
  unfold skillHitTime; rw [if_pos (by decide)]

theorem skillHitTime_nonneg (b s : Nat) (magic spiritshot static : Bool) (hs : 0 < s) :
    0 ≤ skillHitTime b s magic spiritshot static := by
  unfold skillHitTime
  by_cases hst : static = true
  · rw [if_pos hst]; exact_mod_cast Nat.zero_le b
  · rw [if_neg hst]
    by_cases hb : 500 ≤ b
    · rw [if_pos hb]; grind
    · rw [if_neg hb]
      by_cases hf : magic = true ∧ spiritshot = true
      · rw [if_pos hf]
        have hfloor : (0 : Int) ≤ Rat.floor (((b : Rat) / (s : Rat)) * 333 * (7 / 10)) := by
          rw [Rat.le_floor_iff]
          have hb0 : (0 : Rat) ≤ (b : Rat) := by exact_mod_cast Nat.zero_le b
          have hs0 : (0 : Rat) < (s : Rat) := by exact_mod_cast hs
          have hinv : 0 ≤ ((s : Rat))⁻¹ := by have := Rat.inv_pos.mpr hs0; grind
          have h1 := Rat.mul_nonneg hb0 hinv
          have h2 := Rat.mul_nonneg h1 (show (0 : Rat) ≤ 333 by grind)
          have h3 := Rat.mul_nonneg h2 (show (0 : Rat) ≤ 7 / 10 by grind)
          grind
        exact_mod_cast hfloor
      · rw [if_neg hf]
        have hb0 : (0 : Rat) ≤ (b : Rat) := by exact_mod_cast Nat.zero_le b
        have hs0 : (0 : Rat) < (s : Rat) := by exact_mod_cast hs
        have hinv : 0 ≤ ((s : Rat))⁻¹ := by have := Rat.inv_pos.mpr hs0; grind
        have h1 := Rat.mul_nonneg hb0 hinv
        have h2 := Rat.mul_nonneg h1 (show (0 : Rat) ≤ 333 by grind)
        grind

theorem mpCost_known_values :
    mpCost 9 1 1 = 9 ∧
    mpCost (21 / 2) 1 1 = 10 ∧
    mpCost 10 (6 / 5) 1 = 12 ∧
    mpCost 10 1 (1 / 2) = 5 ∧
    mpCost 0 1 1 = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · unfold mpCost; rw [ratFloor_eq_of_bounds (n := 9) (by grind) (by grind)]; simp
  · unfold mpCost; rw [ratFloor_eq_of_bounds (n := 10) (by grind) (by grind)]; simp
  · unfold mpCost; rw [ratFloor_eq_of_bounds (n := 12) (by grind) (by grind)]; simp
  · unfold mpCost; rw [ratFloor_eq_of_bounds (n := 5) (by grind) (by grind)]; simp
  · unfold mpCost; rw [ratFloor_eq_of_bounds (n := 0) (by grind) (by grind)]; simp

/-! ## Effect land -/

theorem debuffResistStatCode_known :
    debuffResistStatCode "shock" "stun" = 2 ∧
    debuffResistStatCode "bleed" "bleed" = 2 ∧
    debuffResistStatCode "poison" "poison" = 5 ∧
    debuffResistStatCode "fear" "fear" = 5 ∧
    debuffResistStatCode "sleep" "sleep" = 4 ∧
    debuffResistStatCode "root" "root" = 4 ∧
    debuffResistStatCode "confusion" "confusion" = 255 := by
  unfold debuffResistStatCode; decide

theorem defaultLevelDepend_known :
    defaultLevelDepend "paralyze" "paralyze" = 1 ∧
    defaultLevelDepend "fear" "fear" = 1 ∧
    defaultLevelDepend "stun" "shock" = 2 ∧
    defaultLevelDepend "confusion" "confusion" = 2 := by
  simp [defaultLevelDepend]

theorem shotModifier_known :
    shotModifier false false false = 100 ∧
    shotModifier true false false = 150 ∧
    shotModifier false true false = 150 ∧
    shotModifier false false true = 200 ∧
    shotModifier true true true = 200 := by
  unfold shotModifier; decide

theorem effectDelta_known :
    effectDelta 0 40 43 = -3 ∧
    effectDelta 0 40 44 = -4 ∧
    effectDelta 0 40 50 = -10 ∧
    effectDelta 0 40 60 = -20 ∧
    effectDelta 0 70 74 = -8 ∧
    effectDelta 0 1 1 = 0 ∧
    effectDelta 60 40 48 = 2 ∧
    effectDelta 60 50 55 = 0 := by
  unfold effectDelta; simp <;> grind

theorem effectLevelModifier_disabled {delta ld : Rat} (h : ld ≤ 0) :
    effectLevelModifier delta ld = 1 := by
  unfold effectLevelModifier; rw [if_pos h]

theorem effectLevelModifier_high {delta ld : Rat} (hld : 0 < ld) (h : -3 ≤ delta) :
    effectLevelModifier delta ld = 1 + (delta + 3) / 75 := by
  unfold effectLevelModifier
  rw [if_neg (by grind), if_neg (by grind)]

theorem effectLevelModifier_mid {delta ld : Rat} (hld : 0 < ld) (hlo : -20 < delta)
    (hhi : delta + 3 < 0) :
    effectLevelModifier delta ld = 1 + delta / 20 := by
  unfold effectLevelModifier
  rw [if_neg (by grind), if_pos (by grind), if_neg (by grind), if_neg (by grind)]

theorem effectLevelModifier_low {delta ld : Rat} (hld : 0 < ld) (h : delta ≤ -20) :
    effectLevelModifier delta ld = 1 / 20 := by
  unfold effectLevelModifier
  rw [if_neg (by grind), if_pos (by grind), if_pos (by grind)]

theorem effectLevelModifier_known :
    effectLevelModifier (-3) 2 = 1 ∧
    effectLevelModifier (-4) 2 = 4 / 5 ∧
    effectLevelModifier (-10) 2 = 1 / 2 ∧
    effectLevelModifier (-20) 2 = 1 / 20 ∧
    effectLevelModifier (-8) 2 = 3 / 5 ∧
    effectLevelModifier (-20) 0 = 1 ∧
    effectLevelModifier 0 2 = 26 / 25 ∧
    effectLevelModifier (-3) 1 = 1 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [effectLevelModifier_high (by grind) (by grind)]; grind
  · rw [effectLevelModifier_mid (by grind) (by grind) (by grind)]; grind
  · rw [effectLevelModifier_mid (by grind) (by grind) (by grind)]; grind
  · rw [effectLevelModifier_low (by grind) (by grind)]
  · rw [effectLevelModifier_mid (by grind) (by grind) (by grind)]; grind
  · rw [effectLevelModifier_disabled (by grind)]
  · rw [effectLevelModifier_high (by grind) (by grind)]; grind
  · rw [effectLevelModifier_high (by grind) (by grind)]; grind

theorem debuffStatResistMultiplier_known :
    debuffStatResistMultiplier 255 1 = 1 ∧
    debuffStatResistMultiplier 2 1 = 1 ∧
    debuffStatResistMultiplier 4 1 = 1 ∧
    debuffStatResistMultiplier 5 1 = 1 ∧
    debuffStatResistMultiplier 2 (1 / 2) = 3 / 2 ∧
    debuffStatResistMultiplier 2 3 = 0 := by
  unfold debuffStatResistMultiplier
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> simp <;> grind

theorem debuffStatResistMultiplier_nonneg (code : Nat) (sqrtBonus : Rat) :
    0 ≤ debuffStatResistMultiplier code sqrtBonus := by
  unfold debuffStatResistMultiplier
  by_cases hc : code = 2 ∨ code = 4 ∨ code = 5
  · rw [if_pos hc]; grind
  · rw [if_neg hc]; grind

theorem effectLandChance_immune {baseChance : Rat} {magic : Bool} {magicFactor : Rat}
    {shotMod : Nat} {levelMod : Rat} {statMult : Rat} {resistModifier : Rat}
    (h : resistModifier ≤ 0) :
    effectLandChance baseChance magic magicFactor shotMod levelMod statMult resistModifier = 0 := by
  unfold effectLandChance; rw [if_pos h]

theorem effectLandChance_bounds {baseChance : Rat} {magic : Bool} {magicFactor : Rat}
    {shotMod : Nat} {levelMod : Rat} {statMult : Rat} {resistModifier : Rat}
    (h : 0 < resistModifier) :
    0 ≤ effectLandChance baseChance magic magicFactor shotMod levelMod statMult resistModifier ∧
      effectLandChance baseChance magic magicFactor shotMod levelMod statMult resistModifier ≤ 99 := by
  unfold effectLandChance
  rw [if_neg (by grind)]
  have hb := clampRat_bounds
    (shotAdjustedRate (baseChance * (if magic = true then magicFactor else 1)) shotMod *
      levelMod * statMult * resistModifier) 1 99 (by grind)
  exact ⟨by grind, hb.2⟩

theorem effectLandChanceAt_immune (baseChance : Rat) (magic : Bool) (magicFactor : Rat)
    (shotMod : Nat) (levelMod : Rat) (code : Nat) (sqrtBonus : Rat) :
    effectLandChanceAt baseChance magic magicFactor shotMod levelMod code sqrtBonus 0 = 0 := by
  unfold effectLandChanceAt; exact effectLandChance_immune (by grind)

theorem effectLandChanceAt_unmapped :
    effectLandChanceAt 80 false 1 100 (26 / 25) 255 1 1 = 416 / 5 := by
  unfold effectLandChanceAt effectLandChance
  rw [if_neg (by grind)]
  simp [shotAdjustedRate, debuffStatResistMultiplier]
  rw [clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem effectLandChanceAt_paralyze :
    effectLandChanceAt 80 false 1 100 (1 : Rat) 4 1 1 = 80 := by
  unfold effectLandChanceAt effectLandChance
  rw [if_neg (by grind)]
  simp [shotAdjustedRate, debuffStatResistMultiplier]
  rw [clampRat_eq_of_mem (by grind) (by grind)]
  grind

theorem effectLandChanceAt_known_immune :
    effectLandChanceAt 80 false 1 100 1 4 1 0 = 0 := by
  unfold effectLandChanceAt effectLandChance; rw [if_pos (show (0 : Rat) ≤ 0 by grind)]

/-! ## Lethal strike -/

theorem lethalChancePct_known_values :
    lethalChancePct 10 10 0 = 2 ∧
    lethalChancePct 20 10 0 = 4 ∧
    lethalChancePct 10 20 0 = 1 ∧
    lethalChancePct 40 20 20 = 4 ∧
    lethalChancePct 40 20 0 = 4 ∧
    lethalChancePct 70 60 60 = 7/3 ∧
    lethalChancePct 70 60 50 = 7/3 ∧
    lethalChancePct 70 60 40 = 0 ∧
    lethalChancePct 40 48 60 = 5/3 ∧
    lethalChancePct 40 49 60 = 80/49 ∧
    lethalChancePct 40 54 60 = 0 ∧
    lethalChancePct 40 55 60 = 0 ∧
    lethalChancePct 10 10 0 = 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (simp [lethalChancePct] <;> grind)

theorem lethalOutcome_known_values :
    lethalOutcome true 40 48 60 1000 500 (1/100) false (0) (0) = some { kind := .lethal, hp := 1 } ∧
    lethalOutcome true 10 10 0 1000 500 (99/100) false (0) (0) = none ∧
    lethalOutcome true 40 48 60 1000 500 (1/100) true (0) (0) = none ∧
    lethalOutcome true 40 48 60 1000 1 (1/100) false (0) (0) = none ∧
    lethalOutcome true 40 48 60 1 1 (1/100) false (0) (0) = none ∧
    lethalOutcome false 40 40 0 1000 500 (2/5) false (50) (0) = some { kind := .kill, hp := 1 } ∧
    lethalOutcome false 40 40 0 1001 500 (1/2) false (0) (60) = some { kind := .half, hp := 500 } ∧
    lethalOutcome false 40 40 0 1000 500 (1/2) false (0) (60) = some { kind := .half, hp := 500 } := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (simp [lethalOutcome, lethalChancePct] <;> grind)

theorem lethal_two_max_div_nonneg (a t : Nat) :
    0 ≤ 2 * (((max 1 a : Nat) : Rat)) / (((max 1 t : Nat) : Rat)) := by
  have ha : (0 : Rat) ≤ ((max 1 a : Nat) : Rat) := by exact_mod_cast Nat.zero_le _
  have ht : (0 : Rat) < ((max 1 t : Nat) : Rat) := by
    exact_mod_cast (show 0 < max 1 t by omega)
  have hinv : 0 ≤ ((((max 1 t : Nat) : Rat)))⁻¹ := by have := Rat.inv_pos.mpr ht; grind
  have h2 : 0 ≤ 2 * (((max 1 a : Nat) : Rat)) := by grind
  have h3 := Rat.mul_nonneg h2 hinv
  grind

theorem lethalChancePct_nonneg (a t m : Nat) : 0 ≤ lethalChancePct a t m := by
  unfold lethalChancePct
  by_cases h : m = 0
  · rw [if_pos h]; exact lethal_two_max_div_nonneg a t
  · rw [if_neg h]
    dsimp only
    split
    · exact lethal_two_max_div_nonneg a t
    · split <;> grind

theorem lethalOutcome_guard_maxhp (sourceFormula : Bool) (a t m maxHp hp : Nat)
    (roll : Rat) (guarded : Bool) (kc hc : Rat) (h : maxHp ≤ 1) :
    lethalOutcome sourceFormula a t m maxHp hp roll guarded kc hc = none := by
  unfold lethalOutcome; rw [if_pos (by omega)]

theorem lethalOutcome_guard_hp (sourceFormula : Bool) (a t m maxHp hp : Nat)
    (roll : Rat) (guarded : Bool) (kc hc : Rat) (h : hp ≤ 1) :
    lethalOutcome sourceFormula a t m maxHp hp roll guarded kc hc = none := by
  unfold lethalOutcome; rw [if_pos (by omega)]

theorem lethalOutcome_guarded (a t m maxHp hp : Nat) (roll : Rat) (kc hc : Rat)
    (hmax : 2 ≤ maxHp) (hhp : 2 ≤ hp) :
    lethalOutcome true a t m maxHp hp roll true kc hc = none := by
  unfold lethalOutcome
  rw [if_neg (by omega), if_pos (by decide), if_pos (by decide)]

/-! ## Cast break -/

theorem castBreakChance_bounds (sqrtDamage menMod cancelAdd : Rat) :
    1 ≤ castBreakChance sqrtDamage menMod cancelAdd ∧
      castBreakChance sqrtDamage menMod cancelAdd ≤ 99 := by
  unfold castBreakChance; exact clampRat_bounds _ 1 99 (by grind)

theorem castBreakChance_eq_of_mem {sqrtDamage menMod cancelAdd : Rat}
    (hlo : 1 ≤ 15 + sqrtDamage - (menMod * 100 - 100) + cancelAdd)
    (hhi : 15 + sqrtDamage - (menMod * 100 - 100) + cancelAdd ≤ 99) :
    castBreakChance sqrtDamage menMod cancelAdd =
      15 + sqrtDamage - (menMod * 100 - 100) + cancelAdd := by
  unfold castBreakChance; exact clampRat_eq_of_mem hlo hhi

theorem castBreakChance_eq_low {sqrtDamage menMod cancelAdd : Rat}
    (h : 15 + sqrtDamage - (menMod * 100 - 100) + cancelAdd ≤ 1) :
    castBreakChance sqrtDamage menMod cancelAdd = 1 := by
  unfold castBreakChance; exact clampRat_eq_low (by grind) h

theorem castBreakChance_eq_high {sqrtDamage menMod cancelAdd : Rat}
    (h : 99 ≤ 15 + sqrtDamage - (menMod * 100 - 100) + cancelAdd) :
    castBreakChance sqrtDamage menMod cancelAdd = 99 := by
  unfold castBreakChance; exact clampRat_eq_high (by grind) h

theorem castBreakChance_mono_sqrt {s1 s2 menMod cancelAdd : Rat} (h : s1 ≤ s2) :
    castBreakChance s1 menMod cancelAdd ≤ castBreakChance s2 menMod cancelAdd := by
  unfold castBreakChance
  apply clampRat_mono (by grind); grind

theorem castBreakChance_mono_cancelAdd {s menMod c1 c2 : Rat} (h : c1 ≤ c2) :
    castBreakChance s menMod c1 ≤ castBreakChance s menMod c2 := by
  unfold castBreakChance
  apply clampRat_mono (by grind); grind

theorem castBreakChance_antitone_men {s m1 m2 c : Rat} (h : m1 ≤ m2) :
    castBreakChance s m2 c ≤ castBreakChance s m1 c := by
  unfold castBreakChance
  apply clampRat_mono (by grind); grind

theorem castBreakLands_iff (chance roll : Rat) :
    castBreakLands chance roll = true ↔ roll * 100 < chance := by
  unfold castBreakLands; rw [decide_eq_true_iff]

theorem castBreakLands_false_iff (chance roll : Rat) :
    castBreakLands chance roll = false ↔ ¬ roll * 100 < chance := by
  unfold castBreakLands; rw [decide_eq_false_iff_not]

theorem castBreakChance_known_clamps :
    castBreakChance 0 (61 / 50) 0 = 1 ∧
    castBreakChance 0 (61 / 50) 100 = 93 := by
  refine ⟨?_, ?_⟩
  · exact castBreakChance_eq_low (by grind)
  · rw [castBreakChance_eq_of_mem (by grind) (by grind)]; grind

theorem castBreakChance_men99_clamp {m : Rat} (h : 7 / 50 ≤ m) :
    castBreakChance 0 m (-100) = 1 := by
  apply castBreakChance_eq_low; grind

theorem castBreakChance_d1_men30_clamp {s : Rat} (h : s ≤ 18) :
    castBreakChance s (133 / 100) 0 = 1 := by
  apply castBreakChance_eq_low; grind

theorem castBreakChance_d1000_men20_clamp {s : Rat} (h : 106 ≤ s) :
    castBreakChance s (61 / 50) 0 = 99 := by
  apply castBreakChance_eq_high; grind

theorem castBreakChance_d10000_men1_clamp {s m : Rat} (hs : 0 ≤ s) (hm : m ≤ 29 / 25) :
    castBreakChance s m 100 = 99 := by
  apply castBreakChance_eq_high; grind

theorem castBreakLands_d100_men20_hit {s : Rat} (h1 : 17 < s) (h2 : s < 106) :
    castBreakLands (castBreakChance s (61 / 50) 0) (1 / 10) = true := by
  rw [castBreakLands_iff, castBreakChance_eq_of_mem (by grind) (by grind)]; grind

theorem castBreakLands_d100_men20_miss {s : Rat} (h1 : 17 < s) (h2 : s < 106) :
    castBreakLands (castBreakChance s (61 / 50) 0) (99 / 100) = false := by
  rw [castBreakLands_false_iff, castBreakChance_eq_of_mem (by grind) (by grind)]; grind

end C4Spec.Proofs.Timing
