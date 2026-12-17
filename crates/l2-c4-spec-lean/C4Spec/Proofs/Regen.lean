import C4Spec.Regen

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Regen

open C4Spec.Regen
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room rational proofs for the C4 regeneration and posture rules.
    f64 evaluation order and last-bit rounding are pinned by oracle vectors
    (oracle-vectors/regen.json); the theorems here establish the exact
    mathematical model, clamps, monotonicity and known values. -/

/-! ### Revitalize, CON/MEN and level scaling -/

theorem levelMod_known :
    levelMod 1 = 9 / 10 ∧ levelMod 40 = 129 / 100 ∧ levelMod 78 = 167 / 100 := by
  unfold levelMod; grind

theorem levelMod_pos (level : Nat) : 0 < levelMod level := by
  unfold levelMod
  have h : (0 : Rat) ≤ (level : Rat) := Rat.natCast_nonneg
  grind

theorem normalizeLevel_zero : normalizeLevel 0 = 1 := by unfold normalizeLevel; decide

theorem normalizeLevel_pos (level : Nat) (h : level ≠ 0) : normalizeLevel level = level := by
  unfold normalizeLevel; simp [h]

theorem normalizeLevel_ge_one (level : Nat) : 1 ≤ normalizeLevel level := by
  unfold normalizeLevel
  by_cases h : level = 0
  · simp [h]
  · simp [h]; omega

theorem revHp_known :
    revHp 0 = 0 ∧ revHp 1 = 2 ∧ revHp 20 = 3.4 ∧ revHp 40 = 5.4 ∧
      revHp 78 = 9.2 ∧ revHp 99 = 0 ∧ revHp 999 = 0 := by
  unfold revHp; grind

theorem revMp_known :
    revMp 0 = 0 ∧ revMp 1 = 0.9 ∧ revMp 20 = 1.2 ∧ revMp 40 = 1.8 ∧
      revMp 78 = 3 ∧ revMp 99 = 0 := by
  unfold revMp; grind

theorem conMod_known :
    conMod 0 = 0.46 ∧ conMod 1 = 0.46 ∧ conMod 20 = 0.8 ∧
      conMod 40 = 1.44 ∧ conMod 43 = 1.58 ∧ conMod 99 = 8.24 := by
  unfold conMod conBonusPct; grind

theorem menMod_known :
    menMod 0 = 1.01 ∧ menMod 20 = 1.22 ∧ menMod 43 = 1.53 ∧ menMod 99 = 2.68 := by
  unfold menMod menBonusPct; grind

theorem conMod_pos (v : Nat) : 0 < conMod v := by
  unfold conMod conBonusPct
  -- every CON bonus entry is at least -54
  split <;> grind

theorem menMod_pos (v : Nat) : 0 < menMod v := by
  unfold menMod menBonusPct
  split <;> grind

/-! ### Tick rate formulas -/

theorem hpRate_nonneg (level effCon : Nat) (mul add : Rat) : 0 ≤ hpRate level effCon mul add := by
  unfold hpRate; grind

theorem mpRate_nonneg (level effMen : Nat) (mul add : Rat) : 0 ≤ mpRate level effMen mul add := by
  unfold mpRate; grind

theorem cpRate_nonneg (level effCon : Nat) (mul : Rat) : 0 ≤ cpRate level effCon mul := by
  unfold cpRate; grind

theorem hpRate_zero_mul_add (level effCon : Nat) :
    hpRate level effCon 0 0 = 0 := by
  unfold hpRate; grind

theorem cpRate_zero_mul (level effCon : Nat) : cpRate level effCon 0 = 0 := by
  unfold cpRate; grind

theorem mpRate_zero_mul_add (level effMen : Nat) :
    mpRate level effMen 0 0 = 0 := by
  unfold mpRate; grind

theorem hpRate_out_of_range (effCon : Nat) (mul add : Rat) (hadd : add ≤ 0) :
    hpRate 999 effCon mul add = 0 := by
  unfold hpRate normalizeLevel revHp levelMod conMod conBonusPct; grind

theorem mpRate_out_of_range (effMen : Nat) (mul add : Rat) (hadd : add ≤ 0) :
    mpRate 999 effMen mul add = 0 := by
  unfold mpRate normalizeLevel revMp levelMod menMod menBonusPct; grind

theorem cpRate_out_of_range (effCon : Nat) (mul : Rat) :
    cpRate 999 effCon mul = 0 := by
  unfold cpRate normalizeLevel revHp levelMod conMod conBonusPct; grind

theorem cpRate_eq_hpRate (level effCon : Nat) (mul : Rat) :
    cpRate level effCon mul = hpRate level effCon mul 0 := by
  unfold cpRate hpRate; grind

theorem hpRate_mono_mul (level effCon : Nat) (m1 m2 add : Rat)
    (hbase : 0 ≤ revHp (normalizeLevel level) * levelMod (normalizeLevel level) * conMod effCon)
    (hm : m1 ≤ m2) :
    hpRate level effCon m1 add ≤ hpRate level effCon m2 add := by
  unfold hpRate
  have h := Rat.mul_le_mul_of_nonneg_left hm hbase
  grind

theorem mpRate_mono_mul (level effMen : Nat) (m1 m2 add : Rat)
    (hbase : 0 ≤ revMp (normalizeLevel level) * levelMod (normalizeLevel level) * menMod effMen)
    (hm : m1 ≤ m2) :
    mpRate level effMen m1 add ≤ mpRate level effMen m2 add := by
  unfold mpRate
  have h := Rat.mul_le_mul_of_nonneg_left hm hbase
  grind

theorem cpRate_mono_mul (level effCon : Nat) (m1 m2 : Rat)
    (hbase : 0 ≤ revHp (normalizeLevel level) * levelMod (normalizeLevel level) * conMod effCon)
    (hm : m1 ≤ m2) :
    cpRate level effCon m1 ≤ cpRate level effCon m2 := by
  unfold cpRate
  have h := Rat.mul_le_mul_of_nonneg_left hm hbase
  grind

theorem hpRate_mono_add (level effCon : Nat) (mul a1 a2 : Rat)
    (hbase : 0 ≤ revHp (normalizeLevel level) * levelMod (normalizeLevel level) * conMod effCon * mul)
    (ha : a1 ≤ a2) :
    hpRate level effCon mul a1 ≤ hpRate level effCon mul a2 := by
  unfold hpRate
  have h : revHp (normalizeLevel level) * levelMod (normalizeLevel level) * conMod effCon * mul + a1 ≤
      revHp (normalizeLevel level) * levelMod (normalizeLevel level) * conMod effCon * mul + a2 :=
    Rat.add_le_add_left.mpr ha
  grind

theorem mpRate_mono_add (level effMen : Nat) (mul a1 a2 : Rat)
    (hbase : 0 ≤ revMp (normalizeLevel level) * levelMod (normalizeLevel level) * menMod effMen * mul)
    (ha : a1 ≤ a2) :
    mpRate level effMen mul a1 ≤ mpRate level effMen mul a2 := by
  unfold mpRate
  have h : revMp (normalizeLevel level) * levelMod (normalizeLevel level) * menMod effMen * mul + a1 ≤
      revMp (normalizeLevel level) * levelMod (normalizeLevel level) * menMod effMen * mul + a2 :=
    Rat.add_le_add_left.mpr ha
  grind

theorem perSecond_known : perSecond (11.00628) = 3.66876 ∧ perSecond 0 = 0 := by
  unfold perSecond; grind

theorem perSecond_nonneg (x : Rat) (h : 0 ≤ x) : 0 ≤ perSecond x := by
  unfold perSecond; grind

/-! ### Known tick values (oracle-vectors/regen.json) -/

theorem regen_tick_level_1_known :
    hpRate 1 20 1 0 = 1.44 ∧ mpRate 1 20 1 0 = 0.9882 ∧ cpRate 1 20 1 = 1.44 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, cpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_level_20_known :
    hpRate 20 30 1 0 = 3.96542 ∧ mpRate 20 20 1 0 = 1.59576 ∧
      cpRate 20 30 1 = 3.96542 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, cpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_level_40_known :
    hpRate 40 43 1 0 = 11.00628 ∧ mpRate 40 20 1 0 = 2.83284 ∧
      cpRate 40 43 1 = 11.00628 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, cpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_level_78_known :
    hpRate 78 43 1 0 = 24.27512 ∧ mpRate 78 43 1 0 = 7.6653 ∧
      cpRate 78 43 1 = 24.27512 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, cpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_stat_known :
    hpRate 40 1 1 0 = 3.20436 ∧ hpRate 40 99 1 0 = 57.39984 ∧
      hpRate 40 20 1 0 = 5.5728 ∧ mpRate 40 99 1 0 = 6.22296 := by
  refine ⟨?_, ?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_multiplier_known :
    hpRate 40 43 2 5 = 27.01256 ∧ hpRate 40 43 0 0 = 0 ∧ cpRate 40 43 0 = 0 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, cpRate, normalizeLevel, revHp, levelMod, conMod, conBonusPct]; grind)

theorem regen_tick_mp_multiplier_known :
    mpRate 40 20 1.5 3 = 7.24926 ∧ cpRate 40 43 0.5 = 5.50314 := by
  refine ⟨?_, ?_⟩ <;>
    (simp only [mpRate, cpRate, normalizeLevel, revMp, revHp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_weight_known :
    hpRate 40 43 (1 / 2) 0 = 5.50314 ∧ hpRate 40 43 (1 / 10) 0 = 1.100628 ∧
      cpRate 40 43 (1 / 2) = 5.50314 ∧ cpRate 40 43 (1 / 10) = 1.100628 := by
  refine ⟨?_, ?_, ?_, ?_⟩ <;>
    (simp only [hpRate, cpRate, normalizeLevel, revHp, levelMod, conMod, conBonusPct]; grind)

theorem regen_tick_weight_mp_known :
    mpRate 40 20 (1 / 2) 0 = 1.41642 ∧ mpRate 40 20 (1 / 10) 0 = 0.283284 := by
  refine ⟨?_, ?_⟩ <;>
    (simp only [mpRate, normalizeLevel, revMp, levelMod, menMod, menBonusPct]; grind)

theorem regen_tick_level_zero_known :
    hpRate 0 40 1 0 = 2.592 ∧ mpRate 0 20 1 0 = 0.9882 ∧ cpRate 0 40 1 = 2.592 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, cpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem regen_tick_level_999_known :
    hpRate 999 40 1 0 = 0 ∧ mpRate 999 20 1 0 = 0 ∧ cpRate 999 40 1 = 0 := by
  refine ⟨?_, ?_, ?_⟩ <;>
    (simp only [hpRate, mpRate, cpRate, normalizeLevel, revHp, revMp, levelMod,
      conMod, menMod, conBonusPct, menBonusPct]; grind)

theorem postureMul_known :
    postureMul .seated = 3 / 2 ∧ postureMul .moving = 7 / 10 ∧ postureMul .idle = 11 / 10 := by
  refine ⟨rfl, rfl, rfl⟩

theorem npcStateMul_eq : npcStateMul = 1 := rfl

theorem postureMul_pos (p : Posture) : 0 < postureMul p := by
  cases p <;> unfold postureMul <;> grind

theorem posture_order :
    postureMul .moving < postureMul .idle ∧ postureMul .idle < postureMul .seated := by
  unfold postureMul; grind

theorem posture_le_seated (p : Posture) : postureMul p ≤ postureMul .seated := by
  cases p <;> unfold postureMul <;> grind

theorem residenceFactor_known :
    residenceFactor 0 0 = 1 ∧ residenceFactor 20 0 = 1.2 ∧
      residenceFactor 0 30 = 1.3 ∧ residenceFactor 20 30 = 1.5 := by
  unfold residenceFactor; grind

theorem residenceFactor_ge_one (hallPct castlePct : Rat)
    (hh : 0 ≤ hallPct) (hc : 0 ≤ castlePct) :
    1 ≤ residenceFactor hallPct castlePct := by
  unfold residenceFactor; grind

theorem effectiveRate_npc (baseRate : Rat) (posture : Posture)
    (hallPct castlePct : Rat) :
    effectiveRate baseRate posture hallPct castlePct true =
      baseRate * residenceFactor hallPct castlePct := by
  unfold effectiveRate npcStateMul; grind

theorem effectiveRate_known :
    effectiveRate 10 .seated 0 0 = 15 ∧ effectiveRate 10 .moving 0 0 = 7 ∧
      effectiveRate 10 .idle 0 0 = 11 ∧ effectiveRate 10 .seated 20 30 = 22.5 ∧
      effectiveRate 10 .idle 20 30 = 16.5 ∧ effectiveRate 10 .seated 0 0 true = 10 := by
  unfold effectiveRate postureMul npcStateMul residenceFactor; grind

theorem effectiveRate_mono_posture (baseRate hallPct castlePct : Rat)
    (hb : 0 ≤ baseRate) (hh : 0 ≤ hallPct) (hc : 0 ≤ castlePct)
    (p : Posture) :
    effectiveRate baseRate p hallPct castlePct ≤
      effectiveRate baseRate .seated hallPct castlePct := by
  unfold effectiveRate
  have hres : 0 ≤ residenceFactor hallPct castlePct := by
    unfold residenceFactor; grind
  have hp := posture_le_seated p
  have h1 : baseRate * postureMul p ≤ baseRate * postureMul .seated :=
    Rat.mul_le_mul_of_nonneg_left hp hb
  have h2 := Rat.mul_le_mul_of_nonneg_right h1 hres
  grind

theorem applyTick_le_max (hp maxHp rate dt : Rat) :
    applyTick hp maxHp rate dt ≤ maxHp := by
  unfold applyTick; grind

theorem applyTick_ge_hp (hp maxHp rate dt : Rat) (hle : hp ≤ maxHp)
    (hr : 0 ≤ rate * dt) : hp ≤ applyTick hp maxHp rate dt := by
  unfold applyTick; grind

theorem applyTick_full (hp maxHp rate dt : Rat) (hfull : maxHp ≤ hp)
    (hr : 0 ≤ rate * dt) : applyTick hp maxHp rate dt = maxHp := by
  unfold applyTick; grind

theorem applyTick_mono_rate (hp maxHp r1 r2 dt : Rat) (hdt : 0 ≤ dt)
    (hr : r1 ≤ r2) :
    applyTick hp maxHp r1 dt ≤ applyTick hp maxHp r2 dt := by
  unfold applyTick
  have h := Rat.mul_le_mul_of_nonneg_right hr hdt
  grind

theorem applyTick_known :
    applyTick 990 1000 (effectiveRate 10 .seated 0 0) 1 = 1000 ∧
      applyTick 500 1000 (effectiveRate 10 .moving 0 0) 1 = 507 ∧
      applyTick 1000 1000 (effectiveRate 10 .idle 0 0) 1 = 1000 := by
  unfold applyTick effectiveRate postureMul npcStateMul residenceFactor; grind

end C4Spec.Proofs.Regen
