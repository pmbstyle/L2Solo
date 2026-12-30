import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs
open Aeneas Aeneas.Std Result
set_option linter.deprecated false
set_option linter.unusedVariables false
set_option linter.unusedSimpArgs false

namespace C4Refinement.EnchantScaling

theorem i32max_val : (core.num.I32.MAX).val = 2147483647 := by
  unfold core.num.I32.MAX
  decide

theorem cast_i32_i64_val (x : Std.I32) : (IScalar.cast IScalarTy.I64 x).val = x.val := by
  rw [IScalar.cast_val_eq]
  have hbits : IScalarTy.I64.numBits = 64 := rfl
  rw [hbits]
  norm_num

theorem clamp_enchant_bonus_wp (value : Std.I64) (hlo : 0 ≤ value.val) :
    l2_c4_rules_verified.clamp_enchant_bonus_i32 value ⦃ r =>
      r.val = min C4Spec.Enchant.i32Max value.val.toNat ⦄ := by
  unfold l2_c4_rules_verified.clamp_enchant_bonus_i32 C4Spec.Enchant.i32Max
  step as ⟨ i, hi ⟩
  have hi' : i.val = 2147483647 := by rw [hi]; exact i32max_val
  by_cases hgt : 2147483647 < value.val
  · have hgt' : value > i := by rw [gt_iff_lt, IScalar.lt_equiv, hi']; exact hgt
    rw [if_pos hgt']
    simp only [WP.spec_ok]
    have hto : 2147483647 ≤ value.val.toNat := by omega
    rw [min_eq_left hto]
    exact i32max_val
  · have hgt' : ¬ value > i := by
      intro h; apply hgt; rw [gt_iff_lt, IScalar.lt_equiv, hi'] at h; exact h
    rw [if_neg hgt']
    simp only [WP.spec_ok]
    have hcast : (IScalar.cast IScalarTy.I32 value).val = value.val := by
      rw [IScalar.cast_val_eq]
      have hbits : IScalarTy.I32.numBits = 32 := rfl
      rw [hbits]
      norm_num
      exact Aeneas.Arith.Int.bmod_pow2_eq_of_inBounds' 32 value.val (by norm_num) (by omega) (by omega)
    rw [hcast]
    have hto : min (2147483647 : Nat) value.val.toNat = value.val.toNat :=
      min_eq_right (by omega : value.val.toNat ≤ (2147483647 : Nat))
    simp [hto, Int.toNat_of_nonneg hlo]

theorem enchant_bonus_steps_wp (enchant_level : Std.I32) (over_multiplier : Std.I64)
    (hover : over_multiplier.val = 2 ∨ over_multiplier.val = 3) :
    l2_c4_rules_verified.enchant_bonus_steps enchant_level over_multiplier ⦃ r =>
      r.val = (C4Spec.Enchant.enchantSteps enchant_level.val.toNat over_multiplier.val.toNat : Int) ⦄ := by
  unfold l2_c4_rules_verified.enchant_bonus_steps C4Spec.Enchant.enchantSteps
  by_cases h0 : enchant_level.val ≤ 0
  · have h0' : enchant_level ≤ 0#i32 := (IScalar.le_equiv _ _).mpr (by simpa using h0)
    rw [if_pos h0']
    have hto : enchant_level.val.toNat = 0 := by omega
    simp [hto, C4Spec.Enchant.enchantSteps, WP.spec_ok]
  · have h0' : ¬ enchant_level ≤ 0#i32 := by
      intro h; apply h0; have := (IScalar.le_equiv _ _).mp h; simpa using this
    rw [if_neg h0']
    have hpos : 0 < enchant_level.val := by omega
    by_cases h1 : enchant_level.val < 3
    · have h1' : enchant_level < 3#i32 := (IScalar.lt_equiv _ _).mpr h1
      rw [if_pos h1']
      have hto : enchant_level.val.toNat < 3 := by omega
      rw [if_pos hto]
      simp only [WP.spec_ok]
      rw [cast_i32_i64_val]
      omega
    · have h1' : ¬ enchant_level < 3#i32 := by
        intro h; apply h1; exact (IScalar.lt_equiv _ _).mp h
      rw [if_neg h1']
      have hto : ¬ (enchant_level.val.toNat < 3) := by omega
      rw [if_neg hto]
      step as ⟨ i, hi ⟩
      have hi' : i.val = enchant_level.val := by rw [hi, cast_i32_i64_val]
      step as ⟨ i1, hi1 ⟩
      have hi1' : i1.val = enchant_level.val - 3 := by rw [hi1, hi']
      have hmin : I64.min ≤ i1.val * over_multiplier.val := by
        rcases hover with h2 | h3
        · rw [h2]; scalar_tac
        · rw [h3]; scalar_tac
      have hmax : i1.val * over_multiplier.val ≤ I64.max := by
        rcases hover with h2 | h3
        · rw [h2]; scalar_tac
        · rw [h3]; scalar_tac
      step as ⟨ i2, hi2 ⟩
      have hi2b : i2.val = (enchant_level.val - 3) * over_multiplier.val := by rw [hi2, hi1']
      have haddmin : I64.min ≤ 3 + i2.val := by
        rw [hi2b]; rcases hover with h2 | h3
        · rw [h2]; scalar_tac
        · rw [h3]; scalar_tac
      have haddmax : 3 + i2.val ≤ I64.max := by
        rw [hi2b]; rcases hover with h2 | h3
        · rw [h2]; scalar_tac
        · rw [h3]; scalar_tac
      step as ⟨ res, hres ⟩
      have hres' : res.val = 3 + i2.val := hres
      rw [hres', hi2b]
      have hsubNat : enchant_level.val.toNat - 3 = (enchant_level.val - 3).toNat := by omega
      rw [hsubNat]
      push_cast
      have hnn : 0 ≤ enchant_level.val - 3 := by omega
      rw [Int.toNat_of_nonneg hnn]
      rcases hover with h2 | h3
      · rw [h2]; norm_num
      · rw [h3]; norm_num

theorem mul_bounds_lt3 (e : Std.I32) (m : Nat) (hm10 : m ≤ 10)
    (hb : -2147483648 ≤ e.val ∧ e.val ≤ 2147483647) (h : e.val.toNat < 3) :
    I64.min ≤ (↑(e.val.toNat) : Int) * (↑m : Int) ∧
      (↑(e.val.toNat) : Int) * (↑m : Int) ≤ I64.max := by
  have h0 : (0:Int) ≤ ↑(e.val.toNat) := by exact_mod_cast Nat.zero_le _
  have h1 : (↑(e.val.toNat) : Int) ≤ 2147483647 := by omega
  have hm0 : (0:Int) ≤ (↑m : Int) := by omega
  have hm1 : (↑m : Int) ≤ 10 := by exact_mod_cast hm10
  have hprod : (↑(e.val.toNat) : Int) * (↑m : Int) ≤ 21474836470 := by
    calc (↑(e.val.toNat) : Int) * (↑m : Int) ≤ 2147483647 * (↑m : Int) :=
          mul_le_mul_of_nonneg_right h1 hm0
      _ ≤ 2147483647 * 10 := mul_le_mul_of_nonneg_left hm1 (by norm_num)
      _ = 21474836470 := by norm_num
  rw [I64.min_eq, I64.max_eq]
  constructor <;> nlinarith

theorem mul_bounds_ge3 (e : Std.I32) (m : Nat) (hm10 : m ≤ 10)
    (hb : -2147483648 ≤ e.val ∧ e.val ≤ 2147483647) (h : ¬ e.val.toNat < 3) :
    I64.min ≤ (↑(3 + (e.val.toNat - 3) * 2) : Int) * (↑m : Int) ∧
      (↑(3 + (e.val.toNat - 3) * 2) : Int) * (↑m : Int) ≤ I64.max := by
  have hto_le : e.val.toNat ≤ 2147483647 := by omega
  have h0 : (0:Int) ≤ ↑(3 + (e.val.toNat - 3) * 2) := by exact_mod_cast Nat.zero_le _
  have h1 : (↑(3 + (e.val.toNat - 3) * 2) : Int) ≤ 4294967296 := by omega
  have hm0 : (0:Int) ≤ (↑m : Int) := by omega
  have hm1 : (↑m : Int) ≤ 10 := by exact_mod_cast hm10
  have hprod : (↑(3 + (e.val.toNat - 3) * 2) : Int) * (↑m : Int) ≤ 42949672960 := by
    calc (↑(3 + (e.val.toNat - 3) * 2) : Int) * (↑m : Int) ≤ 4294967296 * (↑m : Int) :=
          mul_le_mul_of_nonneg_right h1 hm0
      _ ≤ 4294967296 * 10 := mul_le_mul_of_nonneg_left hm1 (by norm_num)
      _ = 42949672960 := by norm_num
  rw [I64.min_eq, I64.max_eq]
  constructor <;> nlinarith

theorem enchant_bonus_mul_tail (enchant_level : Std.I32) (k : Std.I64) (m : Nat)
    (hk : k.val = m) (hm10 : m ≤ 10) :
    (do let i ← l2_c4_rules_verified.enchant_bonus_steps enchant_level 2#i64
        let i1 ← i * k
        l2_c4_rules_verified.clamp_enchant_bonus_i32 i1) ⦃ r =>
      r.val = ((min C4Spec.Enchant.i32Max (C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 * m) : Nat) : Int) ⦄ := by
  have hsteps := enchant_bonus_steps_wp enchant_level 2#i64 (by left; decide)
  step as ⟨ i, hi ⟩
  have hb : -2147483648 ≤ enchant_level.val ∧ enchant_level.val ≤ 2147483647 := by
    have h := enchant_level.hBounds
    have hbits : IScalarTy.I32.numBits = 32 := rfl
    rw [hbits] at h
    norm_num at h
    omega
  step as ⟨ i1, hi1 ⟩
  · rw [hi]; unfold C4Spec.Enchant.enchantSteps; rw [hk]; split_ifs with hlt
    · exact (mul_bounds_lt3 enchant_level m hm10 hb hlt).1
    · exact (mul_bounds_ge3 enchant_level m hm10 hb hlt).1
  · rw [hi]; unfold C4Spec.Enchant.enchantSteps; rw [hk]; split_ifs with hlt
    · exact (mul_bounds_lt3 enchant_level m hm10 hb hlt).2
    · exact (mul_bounds_ge3 enchant_level m hm10 hb hlt).2
  · have hlo : 0 ≤ i1.val := by
      rw [hi1, hi, hk]
      have h1 : (0:Int) ≤ ((C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 : Nat) : Int) := by exact_mod_cast Nat.zero_le _
      have h2 : (0:Int) ≤ (↑m : Int) := by omega
      exact mul_nonneg h1 h2
    have hc := clamp_enchant_bonus_wp i1 hlo
    step as ⟨ res, hres ⟩
    rw [hres]
    have h1 : i1.val = ((C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 * m : Nat) : Int) := by
      rw [hi1, hi, hk]
      push_cast
      rfl
    have hval : i1.val.toNat = C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 * m := by
      omega
    rw [hval]

theorem weapon_enchant_matk_bonus_wp (grade_id : Std.U8) (enchant_level : Std.I32) :
    l2_c4_rules_verified.weapon_enchant_matk_bonus grade_id enchant_level ⦃ r =>
      r.val = (C4Spec.Enchant.weaponEnchantMatkBonus grade_id.val enchant_level.val.toNat : Int) ⦄ := by
  unfold l2_c4_rules_verified.weapon_enchant_matk_bonus C4Spec.Enchant.weaponEnchantMatkBonus C4Spec.Enchant.weaponMatkPerStep
  by_cases h0 : enchant_level.val ≤ 0
  · have h0' : enchant_level ≤ 0#i32 := (IScalar.le_equiv _ _).mpr (by simpa using h0)
    rw [if_pos h0']
    have hto : enchant_level.val.toNat = 0 := by omega
    have he0 : C4Spec.Enchant.enchantSteps 0 2 = 0 := by decide
    simp [hto, he0, WP.spec_ok]
  · have h0' : ¬ enchant_level ≤ 0#i32 := by
      intro h; apply h0; have := (IScalar.le_equiv _ _).mp h; simpa using this
    rw [if_neg h0']
    split
    · simp only [bind_ok]
      exact enchant_bonus_mul_tail enchant_level 4#i64 4 (by decide) (by decide)
    · simp only [bind_ok]
      exact enchant_bonus_mul_tail enchant_level 3#i64 3 (by decide) (by decide)
    · simp only [bind_ok]
      exact enchant_bonus_mul_tail enchant_level 3#i64 3 (by decide) (by decide)
    · simp only [bind_ok]
      exact enchant_bonus_mul_tail enchant_level 3#i64 3 (by decide) (by decide)
    · simp only [bind_ok]
      exact enchant_bonus_mul_tail enchant_level 2#i64 2 (by decide) (by decide)
    · rename_i h5 h4 h3 h2 h1
      simp only [bind_ok]
      have hv5 : grade_id.val ≠ 5 := fun h => h5 (UScalar.eq_of_val_eq (by rw [h]; decide))
      have hv4 : grade_id.val ≠ 4 := fun h => h4 (UScalar.eq_of_val_eq (by rw [h]; decide))
      have hv3 : grade_id.val ≠ 3 := fun h => h3 (UScalar.eq_of_val_eq (by rw [h]; decide))
      have hv2 : grade_id.val ≠ 2 := fun h => h2 (UScalar.eq_of_val_eq (by rw [h]; decide))
      have hv1 : grade_id.val ≠ 1 := fun h => h1 (UScalar.eq_of_val_eq (by rw [h]; decide))
      have hv234 : ¬ (grade_id.val = 2 ∨ grade_id.val = 3 ∨ grade_id.val = 4) := by omega
      simp only [if_neg hv5, if_neg hv234, if_neg hv1]
      exact enchant_bonus_mul_tail enchant_level 0#i64 0 (by decide) (by decide)

theorem weapon_enchant_matk_bonus_refines (grade_id : Std.U8) (enchant_level : Std.I32) :
    ∀ r, l2_c4_rules_verified.weapon_enchant_matk_bonus grade_id enchant_level = ok r →
      r.val = (C4Spec.Enchant.weaponEnchantMatkBonus grade_id.val enchant_level.val.toNat : Int) := by
  intro r hr
  have h := weapon_enchant_matk_bonus_wp grade_id enchant_level
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem armor_tail (enchant_level : Std.I32) :
    (do let i ← l2_c4_rules_verified.enchant_bonus_steps enchant_level 3#i64
        l2_c4_rules_verified.clamp_enchant_bonus_i32 i) ⦃ r =>
      r.val = ((min C4Spec.Enchant.i32Max (C4Spec.Enchant.enchantSteps enchant_level.val.toNat 3) : Nat) : Int) ⦄ := by
  have hsteps := enchant_bonus_steps_wp enchant_level 3#i64 (by right; decide)
  step as ⟨ i, hi ⟩
  have hlo : 0 ≤ i.val := by
    rw [hi]
    have h1 : (0:Int) ≤ ((C4Spec.Enchant.enchantSteps enchant_level.val.toNat 3 : Nat) : Int) := by exact_mod_cast Nat.zero_le _
    exact h1
  have hc := clamp_enchant_bonus_wp i hlo
  step as ⟨ res, hres ⟩
  rw [hres]
  have hval : i.val.toNat = C4Spec.Enchant.enchantSteps enchant_level.val.toNat 3 := by omega
  rw [hval]

theorem armor_enchant_def_bonus_wp (enchant_level : Std.I32) :
    l2_c4_rules_verified.armor_enchant_def_bonus enchant_level ⦃ r =>
      r.val = (C4Spec.Enchant.armorEnchantDefBonus enchant_level.val.toNat : Int) ⦄ := by
  unfold l2_c4_rules_verified.armor_enchant_def_bonus C4Spec.Enchant.armorEnchantDefBonus
  by_cases h0 : enchant_level.val ≤ 0
  · have h0' : enchant_level ≤ 0#i32 := (IScalar.le_equiv _ _).mpr (by simpa using h0)
    rw [if_pos h0']
    have hto : enchant_level.val.toNat = 0 := by omega
    simp [hto, C4Spec.Enchant.enchantSteps, WP.spec_ok]
  · have h0' : ¬ enchant_level ≤ 0#i32 := by
      intro h; apply h0; have := (IScalar.le_equiv _ _).mp h; simpa using this
    rw [if_neg h0']
    exact armor_tail enchant_level

theorem armor_enchant_def_bonus_refines (enchant_level : Std.I32) :
    ∀ r, l2_c4_rules_verified.armor_enchant_def_bonus enchant_level = ok r →
      r.val = (C4Spec.Enchant.armorEnchantDefBonus enchant_level.val.toNat : Int) := by
  intro r hr
  have h := armor_enchant_def_bonus_wp enchant_level
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem enchant_bonus_cast_mul_tail (enchant_level : Std.I32) (p : Std.I32) (m : Nat)
    (hp : p.val = (m : Int)) (hm : 2 ≤ m) (hm10 : m ≤ 10) :
    (do let i ← l2_c4_rules_verified.enchant_bonus_steps enchant_level 2#i64
        let i1 ← lift (IScalar.cast IScalarTy.I64 p)
        let i2 ← i * i1
        l2_c4_rules_verified.clamp_enchant_bonus_i32 i2) ⦃ r =>
      r.val = ((min C4Spec.Enchant.i32Max (C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 * m) : Nat) : Int) ⦄ := by
  have hsteps := enchant_bonus_steps_wp enchant_level 2#i64 (by left; decide)
  step as ⟨ i, hi ⟩
  have hb : -2147483648 ≤ enchant_level.val ∧ enchant_level.val ≤ 2147483647 := by
    have h := enchant_level.hBounds
    have hbits : IScalarTy.I32.numBits = 32 := rfl
    rw [hbits] at h
    norm_num at h
    omega
  step as ⟨ i1, hi1 ⟩
  have hi1v : i1.val = p.val := by rw [hi1, cast_i32_i64_val]
  have hk : i1.val = (m : Int) := by rw [hi1v, hp]
  have hmin : I64.min ≤ i.val * i1.val := by
    rw [hi, hk]; unfold C4Spec.Enchant.enchantSteps; split_ifs with hlt
    · exact (mul_bounds_lt3 enchant_level m hm10 hb hlt).1
    · exact (mul_bounds_ge3 enchant_level m hm10 hb hlt).1
  have hmax : i.val * i1.val ≤ I64.max := by
    rw [hi, hk]; unfold C4Spec.Enchant.enchantSteps; split_ifs with hlt
    · exact (mul_bounds_lt3 enchant_level m hm10 hb hlt).2
    · exact (mul_bounds_ge3 enchant_level m hm10 hb hlt).2
  step as ⟨ i2, hi2 ⟩
  have hlo : 0 ≤ i2.val := by
    rw [hi2, hi, hk]
    exact mul_nonneg (by exact_mod_cast Nat.zero_le _) (by omega)
  have hc := clamp_enchant_bonus_wp i2 hlo
  step as ⟨ res, hres ⟩
  rw [hres]
  have h1 : i2.val = ((C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 * m : Nat) : Int) := by
    rw [hi2, hi, hk]; push_cast; rfl
  have hval : i2.val.toNat = C4Spec.Enchant.enchantSteps enchant_level.val.toNat 2 * m := by omega
  rw [hval]

theorem weapon_enchant_patk_bonus_wp (grade_id weapon_class : Std.U8) (enchant_level : Std.I32) :
    l2_c4_rules_verified.weapon_enchant_patk_bonus grade_id weapon_class enchant_level ⦃ r =>
      r.val = (C4Spec.Enchant.weaponEnchantPatkBonus grade_id.val weapon_class.val enchant_level.val.toNat : Int) ⦄ := by
  unfold l2_c4_rules_verified.weapon_enchant_patk_bonus C4Spec.Enchant.weaponEnchantPatkBonus C4Spec.Enchant.weaponPatkPerStep
  by_cases h0 : enchant_level.val ≤ 0
  · have h0' : enchant_level ≤ 0#i32 := (IScalar.le_equiv _ _).mpr (by simpa using h0)
    rw [if_pos h0']
    have hto : enchant_level.val.toNat = 0 := by omega
    have he0 : C4Spec.Enchant.enchantSteps 0 2 = 0 := by decide
    simp [hto, he0, WP.spec_ok]
  · have h0' : ¬ enchant_level ≤ 0#i32 := by
      intro h; apply h0; have := (IScalar.le_equiv _ _).mp h; simpa using this
    rw [if_neg h0']
    split
    · have hc2 : ((2#8#uscalar : Std.U8).val) = 2 := by decide
      simp only [if_pos hc2]
      split
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 10#i64 10 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 8#i64 8 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 6#i64 6 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 6#i64 6 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 4#i64 4 (by decide) (by decide)
      · rename_i h5 h4 h3 h2 h1
        simp only [bind_ok]
        have hv5 : grade_id.val ≠ 5 := fun h => h5 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv4 : grade_id.val ≠ 4 := fun h => h4 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv3 : grade_id.val ≠ 3 := fun h => h3 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv2 : grade_id.val ≠ 2 := fun h => h2 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv1 : grade_id.val ≠ 1 := fun h => h1 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv23 : ¬ (grade_id.val = 2 ∨ grade_id.val = 3) := by omega
        simp only [if_neg hv5, if_neg hv4, if_neg hv23, if_neg hv1]
        exact enchant_bonus_mul_tail enchant_level 0#i64 0 (by decide) (by decide)
    · have hc2 : ¬ ((1#8#uscalar : Std.U8).val = 2) := by decide
      have hc1 : ((1#8#uscalar : Std.U8).val) = 1 := by decide
      simp only [if_neg hc2, if_pos hc1]
      split
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 6#i64 6 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 5#i64 5 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 4#i64 4 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 4#i64 4 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 2#i64 2 (by decide) (by decide)
      · rename_i h5 h4 h3 h2 h1
        simp only [bind_ok]
        have hv5 : grade_id.val ≠ 5 := fun h => h5 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv4 : grade_id.val ≠ 4 := fun h => h4 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv3 : grade_id.val ≠ 3 := fun h => h3 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv2 : grade_id.val ≠ 2 := fun h => h2 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv1 : grade_id.val ≠ 1 := fun h => h1 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv23 : ¬ (grade_id.val = 2 ∨ grade_id.val = 3) := by omega
        simp only [if_neg hv5, if_neg hv4, if_neg hv23, if_neg hv1]
        exact enchant_bonus_mul_tail enchant_level 0#i64 0 (by decide) (by decide)
    · rename_i wc2 wc1
      have hwc2 : weapon_class.val ≠ 2 := fun h => wc2 (UScalar.eq_of_val_eq (by rw [h]; decide))
      have hwc1 : weapon_class.val ≠ 1 := fun h => wc1 (UScalar.eq_of_val_eq (by rw [h]; decide))
      simp only [if_neg hwc2, if_neg hwc1]
      split
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 5#i64 5 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 4#i64 4 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 3#i64 3 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 3#i64 3 (by decide) (by decide)
      · simp only [bind_ok]; exact enchant_bonus_mul_tail enchant_level 2#i64 2 (by decide) (by decide)
      · rename_i h5 h4 h3 h2 h1
        simp only [bind_ok]
        have hv5 : grade_id.val ≠ 5 := fun h => h5 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv4 : grade_id.val ≠ 4 := fun h => h4 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv3 : grade_id.val ≠ 3 := fun h => h3 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv2 : grade_id.val ≠ 2 := fun h => h2 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv1 : grade_id.val ≠ 1 := fun h => h1 (UScalar.eq_of_val_eq (by rw [h]; decide))
        have hv23 : ¬ (grade_id.val = 2 ∨ grade_id.val = 3) := by omega
        simp only [if_neg hv5, if_neg hv4, if_neg hv23, if_neg hv1]
        exact enchant_bonus_mul_tail enchant_level 0#i64 0 (by decide) (by decide)

theorem weapon_enchant_patk_bonus_refines (grade_id weapon_class : Std.U8) (enchant_level : Std.I32) :
    ∀ r, l2_c4_rules_verified.weapon_enchant_patk_bonus grade_id weapon_class enchant_level = ok r →
      r.val = (C4Spec.Enchant.weaponEnchantPatkBonus grade_id.val weapon_class.val enchant_level.val.toNat : Int) := by
  intro r hr
  have h := weapon_enchant_patk_bonus_wp grade_id weapon_class enchant_level
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.EnchantScaling
