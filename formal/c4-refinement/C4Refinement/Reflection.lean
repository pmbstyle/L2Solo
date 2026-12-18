import Aeneas
import C4Spec
import CombatLean.L2CombatVerified
import CombatLean.Proofs
import C4Refinement.Combat

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Reflection

/-! ## Effect-side melee reflection Impl=Spec bridge

Refines the extracted `l2_combat_verified.melee_reflection_split` kernel to the
`C4Spec.Reflection` effect model: for every non-overflowing `u64` multiply,
`out_damage` is `meleeKept` and `reflected` is `meleeReflected` (the same
split helper refines the D3a `C4Spec.Combat.reflectionSplit` model in
`C4Refinement.Combat`).

* `reflectionSplit_eq_effect`: the D3a reflection split and the D3b effect
  split agree on `out_damage` and `reflected` for every `Nat` input.
* `melee_reflection_split_refines_reflection`: extracted kernel = effect
  split (`meleeKept`, `meleeReflected`).

Component scope: the kernel is only the integer split. The f64 percentage
conversion (`reflectPctInt`), skill-reflection roll/gates, and reflected
damage application to the attacker remain runtime obligations.
`effect.damage_reflection` is therefore a component bridge, not a full rule
refinement. -/

theorem reflectionSplit_eq_effect (damage percent maxHp : Nat) (bow : Bool) :
    (C4Spec.Combat.reflectionSplit damage percent maxHp bow).1 =
        C4Spec.Reflection.meleeKept damage percent bow ∧
      (C4Spec.Combat.reflectionSplit damage percent maxHp bow).2 =
        C4Spec.Reflection.meleeReflected damage percent maxHp bow := by
  unfold C4Spec.Combat.reflectionSplit C4Spec.Combat.reflectionRedirect
    C4Spec.Reflection.meleeKept C4Spec.Reflection.meleeRedirected
    C4Spec.Reflection.meleeReflected
  by_cases hb : bow = true
  · simp [hb, C4Spec.Reflection.meleeRedirected]
  · have hbF : bow = false := by cases bow <;> simp_all
    by_cases hp : percent = 0
    · simp [hbF, hp, C4Spec.Reflection.meleeRedirected]
    · by_cases hd : damage = 0
      · simp [hbF, hp, hd, C4Spec.Reflection.meleeRedirected]
      · have hnot : ¬ (bow = true ∨ percent = 0 ∨ damage = 0) := by simp [hbF, hp, hd]
        simp [hnot, hbF, hp, hd, C4Spec.Reflection.meleeRedirected,
          C4Spec.Reflection.meleeKept, C4Spec.Reflection.meleeReflected,
          C4Spec.Combat.reflectionSplit, C4Spec.Combat.reflectionRedirect,
          min_assoc]

theorem melee_reflection_split_refines_reflection
    (damage percent max_hp : Std.U64) (bow : Bool)
    (hfit : damage.val * percent.val ≤ Std.U64.max) :
    ∀ r, l2_combat_verified.melee_reflection_split damage percent max_hp bow = ok r →
      r.out_damage.val = C4Spec.Reflection.meleeKept damage.val percent.val bow ∧
      r.reflected.val = C4Spec.Reflection.meleeReflected damage.val percent.val max_hp.val bow := by
  intro r hr
  have h := C4Refinement.Combat.melee_reflection_split_wp damage percent max_hp bow hfit
  rw [hr] at h
  simp only [WP.spec_ok] at h
  obtain ⟨h1, h2⟩ := h
  have hspec := reflectionSplit_eq_effect damage.val percent.val max_hp.val bow
  exact ⟨h1.trans hspec.1, h2.trans hspec.2⟩

end C4Refinement.Reflection