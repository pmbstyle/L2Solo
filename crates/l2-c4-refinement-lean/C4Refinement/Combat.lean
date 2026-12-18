import Aeneas
import C4Spec
import CombatLean.L2CombatVerified
import CombatLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Combat

/-! ## Melee reflection split Impl=Spec bridge

Refines the extracted `l2_combat_verified.melee_reflection_split` integer
split (`damage * percent / 100`, capped by damage and max HP) to
`C4Spec.Combat.reflectionSplit` for every non-overflowing `u64` multiply.
The float percentage conversion (`reflectPctInt`) and reflected-damage
application remain runtime obligations (issue 293). -/

theorem u64_mul_ok_bound (x y z : Std.U64) (h : x * y = ok z) :
    x.val * y.val ≤ UScalar.max UScalarTy.U64 := by
  have hm := UScalar.mul_equiv x y
  have hmul : x * y = UScalar.mul x y := rfl
  rw [hmul] at h
  have hm' : (UScalar.mul x y).match = .ok z := by rw [h]; simp
  rw [hm'] at hm
  exact hm.1

theorem melee_reflection_split_wp (damage percent max_hp : Std.U64) (bow : Bool)
    (hfit : damage.val * percent.val ≤ Std.U64.max) :
    l2_combat_verified.melee_reflection_split damage percent max_hp bow ⦃ r =>
      r.out_damage.val = (C4Spec.Combat.reflectionSplit damage.val percent.val max_hp.val bow).1 ∧
      r.reflected.val = (C4Spec.Combat.reflectionSplit damage.val percent.val max_hp.val bow).2 ⦄ := by
  unfold l2_combat_verified.melee_reflection_split C4Spec.Combat.reflectionSplit
  unfold C4Spec.Combat.reflectionRedirect
  by_cases hbow : bow = true
  · rw [if_pos hbow]
    simp [hbow]
  · have hbowF : bow = false := by cases bow <;> simp_all
    rw [if_neg hbow]
    by_cases hp : percent.val = 0
    · have hp' : percent = 0#u64 := UScalar.eq_of_val_eq (by rw [hp]; decide)
      rw [if_pos hp']
      simp [hbowF, hp]
    · have hp' : ¬ percent = 0#u64 := by
        intro h; apply hp; have := UScalar.val_eq_of_eq h; rw [this]; decide
      rw [if_neg hp']
      by_cases hd : damage.val = 0
      · have hd' : damage = 0#u64 := UScalar.eq_of_val_eq (by rw [hd]; decide)
        rw [if_pos hd']
        simp [hbowF, hp, hd]
      · have hd' : ¬ damage = 0#u64 := by
          intro h; apply hd; have := UScalar.val_eq_of_eq h; rw [this]; decide
        rw [if_neg hd']
        have hnot : ¬ (bow = true ∨ percent.val = 0 ∨ damage.val = 0) := by
          simp [hbowF, hp, hd]
        rw [if_neg hnot]
        step as ⟨ i, hi ⟩
        step as ⟨ raw, hraw ⟩
        have hi' : i.val = damage.val * percent.val := hi
        have hraw' : raw.val = damage.val * percent.val / 100 := by rw [hraw, hi']
        by_cases hlt : raw < damage
        · simp only [if_pos hlt, bind_ok]
          have hltv : raw.val < damage.val := (UScalar.lt_equiv raw damage).mp hlt
          have hred_eq : min damage.val (damage.val * percent.val / 100) = raw.val := by
            rw [← hraw']; exact min_eq_right (by omega)
          by_cases hlt2 : raw < max_hp
          · simp only [if_pos hlt2, bind_ok]
            have hltv2 : raw.val < max_hp.val := (UScalar.lt_equiv raw max_hp).mp hlt2
            step as ⟨ i1, hi1 ⟩
            constructor
            · simp only [hi1, C4Spec.Combat.reflectionRedirect, hred_eq]
            · rw [hred_eq]; exact (min_eq_left (by omega)).symm
          · simp only [if_neg hlt2, bind_ok]
            have hge2 : max_hp.val ≤ raw.val := by
              have h : ¬ raw.val < max_hp.val := by
                intro h; apply hlt2; exact (UScalar.lt_equiv raw max_hp).mpr h
              omega
            step as ⟨ i1, hi1 ⟩
            constructor
            · simp only [hi1, C4Spec.Combat.reflectionRedirect, hred_eq]
            · rw [hred_eq]; exact (min_eq_right (by omega)).symm
        · simp only [if_neg hlt, bind_ok]
          have hge : damage.val ≤ raw.val := by
            have h : ¬ raw.val < damage.val := by
              intro h; apply hlt; exact (UScalar.lt_equiv raw damage).mpr h
            omega
          have hred_eq : min damage.val (damage.val * percent.val / 100) = damage.val := by
            rw [← hraw']; exact min_eq_left (by omega)
          by_cases hlt2 : damage < max_hp
          · simp only [if_pos hlt2, bind_ok]
            have hltv2 : damage.val < max_hp.val := (UScalar.lt_equiv damage max_hp).mp hlt2
            step as ⟨ i1, hi1 ⟩
            constructor
            · simp only [hi1, C4Spec.Combat.reflectionRedirect, hred_eq]
            · rw [hred_eq]; exact (min_eq_left (by omega)).symm
          · simp only [if_neg hlt2, bind_ok]
            have hge2 : max_hp.val ≤ damage.val := by
              have h : ¬ damage.val < max_hp.val := by
                intro h; apply hlt2; exact (UScalar.lt_equiv damage max_hp).mpr h
              omega
            step as ⟨ i1, hi1 ⟩
            constructor
            · simp only [hi1, C4Spec.Combat.reflectionRedirect, hred_eq]
            · rw [hred_eq]; exact (min_eq_right (by omega)).symm

theorem melee_reflection_split_refines (damage percent max_hp : Std.U64) (bow : Bool)
    (hfit : damage.val * percent.val ≤ Std.U64.max) :
    ∀ r, l2_combat_verified.melee_reflection_split damage percent max_hp bow = ok r →
      r.out_damage.val = (C4Spec.Combat.reflectionSplit damage.val percent.val max_hp.val bow).1 ∧
      r.reflected.val = (C4Spec.Combat.reflectionSplit damage.val percent.val max_hp.val bow).2 := by
  intro r hr
  have h := melee_reflection_split_wp damage percent max_hp bow hfit
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.Combat
