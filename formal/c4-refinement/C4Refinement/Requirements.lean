import Aeneas
import C4Spec
import StatLean.L2StatVerified

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Requirements

/-! ## Requirements bitmask evaluator Impl=Spec bridge

Refines `l2_stat_verified.requirements_bitmask_holds` to
`C4Spec.Requirements.bitmaskHolds` for every u32 mask input and shield flag.
Each of the seven flag arms is bridged; hot-path wiring remains issue #346. -/

theorem and_pow_two_eq (x i : Nat) (h : x &&& 2^i ≠ 0) : x &&& 2^i = 2^i := by
  rw [Nat.and_two_pow] at h ⊢
  by_cases hb : x.testBit i <;> simp [hb] at h ⊢

theorem flag_weapon_eq (req_flags req_weapon gear_weapon : Std.U32) :
    (if (req_flags &&& 1#u32) = 0#u32 then ok true
     else if ((gear_weapon &&& req_weapon) != 0#u32) = true then ok true else ok false)
    = ok (C4Spec.Requirements.checkFlag req_flags.val 1 ((gear_weapon.val &&& req_weapon.val) != 0)) := by
  by_cases h : (req_flags &&& 1#u32) = 0#u32
  · rw [if_pos h]
    have hv : (req_flags.val &&& 1) = 0 := by
      have := congrArg UScalar.val h
      simpa [UScalar.val_and] using this
    simp [C4Spec.Requirements.checkFlag, hv]
  · rw [if_neg h]
    have hne : (req_flags.val &&& 1) ≠ 0 := by
      intro h0
      apply h
      apply UScalar.eq_of_val_eq
      simpa [UScalar.val_and] using h0
    have hv : (req_flags.val &&& 1) = 1 := by
      have h' := and_pow_two_eq req_flags.val 0 (by simpa using hne)
      simpa using h'
    by_cases h2 : (gear_weapon &&& req_weapon) = 0#u32
    · have h2v : (gear_weapon.val &&& req_weapon.val) = 0 := by
        have := congrArg UScalar.val h2
        simpa [UScalar.val_and] using this
      have h3 : ((gear_weapon &&& req_weapon) != 0#u32) = false := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2v, h3]
    · have h2v : (gear_weapon.val &&& req_weapon.val) ≠ 0 := by
        intro h0
        apply h2
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using h0
      have h2b : ((gear_weapon.val &&& req_weapon.val) != 0) = true := by simpa using h2v
      have h3 : ((gear_weapon &&& req_weapon) != 0#u32) = true := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2b, h3]

theorem flag_armor_any_eq (req_flags req_armor_any gear_armor : Std.U32) :
    (if (req_flags &&& 4#u32) = 0#u32 then ok true
     else if ((gear_armor &&& req_armor_any) != 0#u32) = true then ok true else ok false)
    = ok (C4Spec.Requirements.checkFlag req_flags.val 4 ((gear_armor.val &&& req_armor_any.val) != 0)) := by
  by_cases h : (req_flags &&& 4#u32) = 0#u32
  · rw [if_pos h]
    have hv : (req_flags.val &&& 4) = 0 := by
      have := congrArg UScalar.val h
      simpa [UScalar.val_and] using this
    simp [C4Spec.Requirements.checkFlag, hv]
  · rw [if_neg h]
    have hne : (req_flags.val &&& 4) ≠ 0 := by
      intro h0
      apply h
      apply UScalar.eq_of_val_eq
      simpa [UScalar.val_and] using h0
    have hv : (req_flags.val &&& 4) = 4 := by
      have h' := and_pow_two_eq req_flags.val 2 (by simpa using hne)
      simpa using h'
    by_cases h2 : (gear_armor &&& req_armor_any) = 0#u32
    · have h2v : (gear_armor.val &&& req_armor_any.val) = 0 := by
        have := congrArg UScalar.val h2
        simpa [UScalar.val_and] using this
      have h3 : ((gear_armor &&& req_armor_any) != 0#u32) = false := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2v, h3]
    · have h2v : (gear_armor.val &&& req_armor_any.val) ≠ 0 := by
        intro h0
        apply h2
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using h0
      have h2b : ((gear_armor.val &&& req_armor_any.val) != 0) = true := by simpa using h2v
      have h3 : ((gear_armor &&& req_armor_any) != 0#u32) = true := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2b, h3]

theorem flag_set_eq (req_flags req_set gear_set : Std.U32) :
    (if (req_flags &&& 16#u32) = 0#u32 then ok true
     else if ((gear_set &&& req_set) != 0#u32) = true then ok true else ok false)
    = ok (C4Spec.Requirements.checkFlag req_flags.val 16 ((gear_set.val &&& req_set.val) != 0)) := by
  by_cases h : (req_flags &&& 16#u32) = 0#u32
  · rw [if_pos h]
    have hv : (req_flags.val &&& 16) = 0 := by
      have := congrArg UScalar.val h
      simpa [UScalar.val_and] using this
    simp [C4Spec.Requirements.checkFlag, hv]
  · rw [if_neg h]
    have hne : (req_flags.val &&& 16) ≠ 0 := by
      intro h0
      apply h
      apply UScalar.eq_of_val_eq
      simpa [UScalar.val_and] using h0
    have hv : (req_flags.val &&& 16) = 16 := by
      have h' := and_pow_two_eq req_flags.val 4 (by simpa using hne)
      simpa using h'
    by_cases h2 : (gear_set &&& req_set) = 0#u32
    · have h2v : (gear_set.val &&& req_set.val) = 0 := by
        have := congrArg UScalar.val h2
        simpa [UScalar.val_and] using this
      have h3 : ((gear_set &&& req_set) != 0#u32) = false := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2v, h3]
    · have h2v : (gear_set.val &&& req_set.val) ≠ 0 := by
        intro h0
        apply h2
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using h0
      have h2b : ((gear_set.val &&& req_set.val) != 0) = true := by simpa using h2v
      have h3 : ((gear_set &&& req_set) != 0#u32) = true := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2b, h3]

theorem flag_excl_armor_eq (req_flags excl_armor gear_armor : Std.U32) :
    (if (req_flags &&& 8#u32) = 0#u32 then ok true
     else if (gear_armor &&& excl_armor) = 0#u32 then ok true else ok false)
    = ok (C4Spec.Requirements.checkFlag req_flags.val 8 ((gear_armor.val &&& excl_armor.val) == 0)) := by
  by_cases h : (req_flags &&& 8#u32) = 0#u32
  · rw [if_pos h]
    have hv : (req_flags.val &&& 8) = 0 := by
      have := congrArg UScalar.val h
      simpa [UScalar.val_and] using this
    simp [C4Spec.Requirements.checkFlag, hv]
  · rw [if_neg h]
    have hne : (req_flags.val &&& 8) ≠ 0 := by
      intro h0
      apply h
      apply UScalar.eq_of_val_eq
      simpa [UScalar.val_and] using h0
    have hv : (req_flags.val &&& 8) = 8 := by
      have h' := and_pow_two_eq req_flags.val 3 (by simpa using hne)
      simpa using h'
    by_cases h2 : (gear_armor &&& excl_armor) = 0#u32
    · have h2v : (gear_armor.val &&& excl_armor.val) = 0 := by
        have := congrArg UScalar.val h2
        simpa [UScalar.val_and] using this
      have h3 : ((gear_armor &&& excl_armor) == 0#u32) = true := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2v, h3]
    · have h2v : (gear_armor.val &&& excl_armor.val) ≠ 0 := by
        intro h0
        apply h2
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using h0
      have h2b : ((gear_armor.val &&& excl_armor.val) == 0) = false := by simp [h2v]
      have h3 : ((gear_armor &&& excl_armor) == 0#u32) = false := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2b, h3]
      exact h2v

theorem flag_excl_set_eq (req_flags excl_set gear_set : Std.U32) :
    (if (req_flags &&& 32#u32) = 0#u32 then ok true
     else if (gear_set &&& excl_set) = 0#u32 then ok true else ok false)
    = ok (C4Spec.Requirements.checkFlag req_flags.val 32 ((gear_set.val &&& excl_set.val) == 0)) := by
  by_cases h : (req_flags &&& 32#u32) = 0#u32
  · rw [if_pos h]
    have hv : (req_flags.val &&& 32) = 0 := by
      have := congrArg UScalar.val h
      simpa [UScalar.val_and] using this
    simp [C4Spec.Requirements.checkFlag, hv]
  · rw [if_neg h]
    have hne : (req_flags.val &&& 32) ≠ 0 := by
      intro h0
      apply h
      apply UScalar.eq_of_val_eq
      simpa [UScalar.val_and] using h0
    have hv : (req_flags.val &&& 32) = 32 := by
      have h' := and_pow_two_eq req_flags.val 5 (by simpa using hne)
      simpa using h'
    by_cases h2 : (gear_set &&& excl_set) = 0#u32
    · have h2v : (gear_set.val &&& excl_set.val) = 0 := by
        have := congrArg UScalar.val h2
        simpa [UScalar.val_and] using this
      have h3 : ((gear_set &&& excl_set) == 0#u32) = true := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2v, h3]
    · have h2v : (gear_set.val &&& excl_set.val) ≠ 0 := by
        intro h0
        apply h2
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using h0
      have h2b : ((gear_set.val &&& excl_set.val) == 0) = false := by simp [h2v]
      have h3 : ((gear_set &&& excl_set) == 0#u32) = false := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2b, h3]
      exact h2v

theorem flag_armor_all_eq (req_flags req_armor_all gear_armor : Std.U32) :
    (if (req_flags &&& 2#u32) = 0#u32 then ok true
     else if (gear_armor &&& req_armor_all) = req_armor_all then ok true else ok false)
    = ok (C4Spec.Requirements.checkFlag req_flags.val 2 ((gear_armor.val &&& req_armor_all.val) == req_armor_all.val)) := by
  by_cases h : (req_flags &&& 2#u32) = 0#u32
  · rw [if_pos h]
    have hv : (req_flags.val &&& 2) = 0 := by
      have := congrArg UScalar.val h
      simpa [UScalar.val_and] using this
    simp [C4Spec.Requirements.checkFlag, hv]
  · rw [if_neg h]
    have hne : (req_flags.val &&& 2) ≠ 0 := by
      intro h0
      apply h
      apply UScalar.eq_of_val_eq
      simpa [UScalar.val_and] using h0
    have hv : (req_flags.val &&& 2) = 2 := by
      have h' := and_pow_two_eq req_flags.val 1 (by simpa using hne)
      simpa using h'
    by_cases h2 : (gear_armor &&& req_armor_all) = req_armor_all
    · have h2v : (gear_armor.val &&& req_armor_all.val) = req_armor_all.val := by
        have := congrArg UScalar.val h2
        simpa [UScalar.val_and] using this
      have h3 : ((gear_armor &&& req_armor_all) == req_armor_all) = true := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2v, h3]
    · have h2v : (gear_armor.val &&& req_armor_all.val) ≠ req_armor_all.val := by
        intro h0
        apply h2
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using h0
      have h2b : ((gear_armor.val &&& req_armor_all.val) == req_armor_all.val) = false := by simp [h2v]
      have h3 : ((gear_armor &&& req_armor_all) == req_armor_all) = false := by simp [h2]
      simp [C4Spec.Requirements.checkFlag, hv, h2b, h3]
      exact h2v

theorem requirements_bitmask_holds_eq
    (req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set
     gear_weapon gear_armor gear_set : Std.U32) (gear_shield : Bool) :
    l2_stat_verified.requirements_bitmask_holds req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set gear_weapon gear_armor gear_set gear_shield
    = ok (C4Spec.Requirements.bitmaskHolds
        { flags := req_flags.val, weapon := req_weapon.val, armorAll := req_armor_all.val,
          armorAny := req_armor_any.val, exclArmor := excl_armor.val, set := req_set.val, exclSet := excl_set.val }
        { weapon := gear_weapon.val, armor := gear_armor.val, set := gear_set.val, shield := gear_shield }) := by
  unfold l2_stat_verified.requirements_bitmask_holds C4Spec.Requirements.bitmaskHolds
  simp only [l2_stat_verified.REQ_FLAG_WEAPON, l2_stat_verified.REQ_FLAG_ARMOR_ALL, l2_stat_verified.REQ_FLAG_ARMOR_ANY,
    l2_stat_verified.REQ_FLAG_EXCL_ARMOR, l2_stat_verified.REQ_FLAG_SET, l2_stat_verified.REQ_FLAG_EXCL_SET,
    l2_stat_verified.REQ_FLAG_SHIELD]
  by_cases h0 : req_flags.val = 0
  · have h0' : req_flags = 0#u32 := UScalar.eq_of_val_eq (by rw [h0]; decide)
    simp [h0', h0]
  · have h0' : ¬ req_flags = 0#u32 := by
      intro h; apply h0; have := UScalar.val_eq_of_eq h; rw [this]; decide
    rw [if_neg h0', if_neg h0]
    simp only [lift, bind_ok]
    simp only [C4Spec.Requirements.flagWeapon, C4Spec.Requirements.flagArmorAll, C4Spec.Requirements.flagArmorAny,
      C4Spec.Requirements.flagExclArmor, C4Spec.Requirements.flagSet, C4Spec.Requirements.flagExclSet,
      C4Spec.Requirements.flagShield]
    simp only [flag_weapon_eq, flag_armor_all_eq, flag_armor_any_eq, flag_excl_armor_eq, flag_set_eq, flag_excl_set_eq]
    simp only [bind_ok]
    by_cases h6 : (req_flags &&& 64#u32) = 0#u32
    · have h6v : (req_flags.val &&& 64) = 0 := by
        have := congrArg UScalar.val h6
        simpa [UScalar.val_and] using this
      simp [h6, h6v, C4Spec.Requirements.checkFlag]
    · have h6ne : (req_flags.val &&& 64) ≠ 0 := by
        intro hz
        apply h6
        apply UScalar.eq_of_val_eq
        simpa [UScalar.val_and] using hz
      have h6v : ((req_flags.val &&& 64) != 0) = true := by simpa using h6ne
      simp [h6, h6v, C4Spec.Requirements.checkFlag]

theorem requirements_bitmask_holds_wp
    (req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set
     gear_weapon gear_armor gear_set : Std.U32) (gear_shield : Bool) :
    l2_stat_verified.requirements_bitmask_holds req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set gear_weapon gear_armor gear_set gear_shield ⦃ r =>
      r = C4Spec.Requirements.bitmaskHolds
        { flags := req_flags.val, weapon := req_weapon.val, armorAll := req_armor_all.val,
          armorAny := req_armor_any.val, exclArmor := excl_armor.val, set := req_set.val, exclSet := excl_set.val }
        { weapon := gear_weapon.val, armor := gear_armor.val, set := gear_set.val, shield := gear_shield } ⦄ := by
  have h := requirements_bitmask_holds_eq req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set gear_weapon gear_armor gear_set gear_shield
  rw [h]
  simp [WP.spec_ok]

theorem requirements_bitmask_holds_refines
    (req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set
     gear_weapon gear_armor gear_set : Std.U32) (gear_shield : Bool) :
    ∀ r, l2_stat_verified.requirements_bitmask_holds req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set gear_weapon gear_armor gear_set gear_shield = ok r →
      r = C4Spec.Requirements.bitmaskHolds
        { flags := req_flags.val, weapon := req_weapon.val, armorAll := req_armor_all.val,
          armorAny := req_armor_any.val, exclArmor := excl_armor.val, set := req_set.val, exclSet := excl_set.val }
        { weapon := gear_weapon.val, armor := gear_armor.val, set := gear_set.val, shield := gear_shield } := by
  intro r hr
  have h := requirements_bitmask_holds_wp req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set gear_weapon gear_armor gear_set gear_shield
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.Requirements
