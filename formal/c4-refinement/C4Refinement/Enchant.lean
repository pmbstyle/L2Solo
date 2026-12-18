import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs
import EconomyLean.L2EconomyVerified
import EconomyLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Enchant

/-! ## Enchant kernel Impl=Spec bridge

Refines the extracted `l2_c4_rules_verified` enchant kernels to `C4Spec.Enchant`:

* `default_weapon_enchant_chance_refines`: default weapon base chance
  (40 magic / 66 fighter) for both `Bool` inputs, and the extracted armor (52) /
  accessory (54) default constants match `C4Spec.Enchant.baseChance` for both
  `Bool` inputs. The config/scroll-type override, safe predicate and RNG roll
  remain runtime-tested (`enchant_rules.rs` is not Aeneas-extracted). -/

theorem default_weapon_enchant_chance_refines (is_magic_weapon : Bool) :
    ∀ r, l2_c4_rules_verified.default_weapon_enchant_chance_pct is_magic_weapon = ok r →
      r.val = C4Spec.Enchant.baseChance C4Spec.Enchant.EnchantCategory.weapon
        is_magic_weapon := by
  intro r hr
  unfold l2_c4_rules_verified.default_weapon_enchant_chance_pct at hr
  unfold C4Spec.Enchant.baseChance
  cases is_magic_weapon with
  | true =>
      simp only [if_true] at hr
      unfold l2_c4_rules_verified.MAGE_WEAPON_ENCHANT_CHANCE_PCT at hr
      simp at hr; subst r; decide
  | false =>
      unfold l2_c4_rules_verified.FIGHTER_WEAPON_ENCHANT_CHANCE_PCT at hr
      simp at hr; subst r; decide

/-- Extracted default armor enchant chance (52) matches
`C4Spec.Enchant.baseChance .armor` for both magic flags. -/
theorem armor_enchant_chance_refines (magic : Bool) :
    l2_c4_rules_verified.ARMOR_ENCHANT_CHANCE_PCT.val =
      C4Spec.Enchant.baseChance C4Spec.Enchant.EnchantCategory.armor magic := by
  unfold l2_c4_rules_verified.ARMOR_ENCHANT_CHANCE_PCT C4Spec.Enchant.baseChance
  cases magic <;> decide

/-- Extracted default accessory enchant chance (54) matches
`C4Spec.Enchant.baseChance .accessory` for both magic flags. -/
theorem accessory_enchant_chance_refines (magic : Bool) :
    l2_c4_rules_verified.ACCESSORY_ENCHANT_CHANCE_PCT.val =
      C4Spec.Enchant.baseChance C4Spec.Enchant.EnchantCategory.accessory magic := by
  unfold l2_c4_rules_verified.ACCESSORY_ENCHANT_CHANCE_PCT C4Spec.Enchant.baseChance
  cases magic <;> decide

theorem hardLimit_val : l2_economy_verified.MAX_ENCHANT_HARD_LIMIT.val = 32767 := by
  unfold l2_economy_verified.MAX_ENCHANT_HARD_LIMIT
  decide

theorem hardLimit_c4 : C4Spec.Enchant.maxEnchantHardLimit = 32767 := rfl

/-- Enchant attempt outcome: the extracted `apply_enchant` (effective-max
eligibility, safe/success increment, blessed reset, non-blessed break) refines
`C4Spec.BridgeKernels.enchantOutcome` for all `u16` levels and both `Bool`
flags. -/
theorem apply_enchant_wp (level safe_level max_level : Std.U16) (success blessed : Bool) :
    l2_economy_verified.apply_enchant level safe_level max_level success blessed ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.enchantOutcome level.val safe_level.val max_level.val success blessed = none
      | some res => ∃ l b, C4Spec.BridgeKernels.enchantOutcome level.val safe_level.val max_level.val success blessed = some (l, b) ∧
          res.level.val = l ∧ res.broken = b ⦄ := by
  unfold l2_economy_verified.apply_enchant C4Spec.BridgeKernels.enchantOutcome
  dsimp only
  by_cases hm : max_level.val = 0
  · have hm' : max_level = 0#u16 := UScalar.eq_of_val_eq (by rw [hm]; decide)
    have heffv : C4Spec.BridgeKernels.effectiveEnchantMax max_level.val =
        C4Spec.Enchant.maxEnchantHardLimit := by
      unfold C4Spec.BridgeKernels.effectiveEnchantMax
      rw [hm]; simp
    rw [heffv, if_pos hm']
    simp only [bind_ok]
    have hbig' : ¬ (l2_economy_verified.MAX_ENCHANT_HARD_LIMIT >
        l2_economy_verified.MAX_ENCHANT_HARD_LIMIT) := by
      rw [gt_iff_lt, UScalar.lt_equiv]; omega
    have hbigC : ¬ (C4Spec.Enchant.maxEnchantHardLimit <
        C4Spec.Enchant.maxEnchantHardLimit) := by
      rw [hardLimit_c4]; omega
    rw [if_neg hbig', if_neg hbigC]
    by_cases h2 : C4Spec.Enchant.maxEnchantHardLimit ≤ level.val
    · have h2' : l2_economy_verified.MAX_ENCHANT_HARD_LIMIT ≤ level := by
        simpa [UScalar.le_equiv, hardLimit_val, hardLimit_c4] using h2
      simp only [if_pos h2', if_pos h2, WP.spec_ok]
    · have h2' : ¬ l2_economy_verified.MAX_ENCHANT_HARD_LIMIT ≤ level := by
        intro h; apply h2; simpa [UScalar.le_equiv, hardLimit_val, hardLimit_c4] using h
      simp only [if_neg h2', if_neg h2]
      by_cases h3 : level.val < safe_level.val
      · have h3' : level < safe_level := (UScalar.lt_equiv level safe_level).mpr h3
        simp only [if_pos h3', if_pos h3]
        step as ⟨ i, hi ⟩
        refine ⟨level.val + 1, false, ?_, ?_, rfl⟩
        · rfl
        · exact hi
      · have h3' : ¬ level < safe_level := by
          intro h; apply h3; exact (UScalar.lt_equiv level safe_level).mp h
        simp only [if_neg h3', if_neg h3]
        by_cases h4 : success = true
        · simp only [if_pos h4]
          step as ⟨ i, hi ⟩
          refine ⟨level.val + 1, false, ?_, ?_, rfl⟩
          · rfl
          · exact hi
        · have h4' : ¬ success = true := h4
          simp only [if_neg h4']
          by_cases h5 : blessed = true
          · simp only [if_pos h5, WP.spec_ok]
            refine ⟨0, false, ?_, ?_, rfl⟩
            · rfl
            · decide
          · have h5' : ¬ blessed = true := h5
            simp only [if_neg h5', WP.spec_ok]
            refine ⟨0, true, ?_, ?_, rfl⟩
            · rfl
            · decide
  · have hm' : ¬ max_level = 0#u16 := by
      intro h; apply hm; have := UScalar.val_eq_of_eq h; rw [this]; decide
    have heffv : C4Spec.BridgeKernels.effectiveEnchantMax max_level.val = max_level.val := by
      unfold C4Spec.BridgeKernels.effectiveEnchantMax
      rw [if_neg hm]
    rw [heffv, if_neg hm']
    simp only [bind_ok]
    by_cases h1 : C4Spec.Enchant.maxEnchantHardLimit < max_level.val
    · have h1' : l2_economy_verified.MAX_ENCHANT_HARD_LIMIT < max_level := by
        simpa [UScalar.lt_equiv, hardLimit_val, hardLimit_c4] using h1
      simp only [if_pos h1', if_pos h1, WP.spec_ok]
    · have h1' : ¬ l2_economy_verified.MAX_ENCHANT_HARD_LIMIT < max_level := by
        intro h; apply h1; simpa [UScalar.lt_equiv, hardLimit_val, hardLimit_c4] using h
      simp only [if_neg h1', if_neg h1]
      by_cases h2 : max_level.val ≤ level.val
      · have h2' : max_level ≤ level := (UScalar.le_equiv max_level level).mpr h2
        simp only [if_pos h2', if_pos h2, WP.spec_ok]
      · have h2' : ¬ max_level ≤ level := by
          intro h; apply h2; exact (UScalar.le_equiv max_level level).mp h
        simp only [if_neg h2', if_neg h2]
        by_cases h3 : level.val < safe_level.val
        · have h3' : level < safe_level := (UScalar.lt_equiv level safe_level).mpr h3
          simp only [if_pos h3', if_pos h3]
          step as ⟨ i, hi ⟩
          refine ⟨level.val + 1, false, ?_, ?_, rfl⟩
          · rfl
          · exact hi
        · have h3' : ¬ level < safe_level := by
            intro h; apply h3; exact (UScalar.lt_equiv level safe_level).mp h
          simp only [if_neg h3', if_neg h3]
          by_cases h4 : success = true
          · simp only [if_pos h4]
            step as ⟨ i, hi ⟩
            refine ⟨level.val + 1, false, ?_, ?_, rfl⟩
            · rfl
            · exact hi
          · have h4' : ¬ success = true := h4
            simp only [if_neg h4']
            by_cases h5 : blessed = true
            · simp only [if_pos h5, WP.spec_ok]
              refine ⟨0, false, ?_, ?_, rfl⟩
              · rfl
              · decide
            · have h5' : ¬ blessed = true := h5
              simp only [if_neg h5', WP.spec_ok]
              refine ⟨0, true, ?_, ?_, rfl⟩
              · rfl
              · decide

theorem apply_enchant_refines (level safe_level max_level : Std.U16) (success blessed : Bool) :
    ∀ r, l2_economy_verified.apply_enchant level safe_level max_level success blessed = ok r →
      match r with
      | none => C4Spec.BridgeKernels.enchantOutcome level.val safe_level.val max_level.val success blessed = none
      | some res => ∃ l b, C4Spec.BridgeKernels.enchantOutcome level.val safe_level.val max_level.val success blessed = some (l, b) ∧
          res.level.val = l ∧ res.broken = b := by
  intro r hr
  have h := apply_enchant_wp level safe_level max_level success blessed
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.Enchant
