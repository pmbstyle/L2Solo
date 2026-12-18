import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.HardCaps

/-! ## Hard stat caps Impl=Spec bridge

Refines the extracted `l2_c4_rules_verified` hard-cap kernels to
`C4Spec.Stats` for every `i32` input:

* `clamp_crit_rate_refines`: exact `[0, 500]` crit-rate clamp.
* `clamp_patk_spd_refines`: exact `[1, 1500]` P.Atk speed clamp.
* `clamp_cast_spd_refines`: exact `[1, 1999]` cast speed clamp.
* `clamp_run_spd_refines`: exact `[0, 250]` run speed clamp.
* `clamp_base_stat_index_refines`: exact `[1, 99]` base-stat table index clamp
  (the extracted `u32` value is compared to the spec `Int` through
  `(r.val : Int)`).

These cover the five-clamp declared scope of `stats.hard_caps`; hot call sites
and inline crit clamping remain tested-only. `clampMagicCritPermille`/StatLean
is outside this bridge scope. -/

theorem clamp_crit_rate_refines (val : Std.I32) :
    ∀ r, l2_c4_rules_verified.clamp_crit_rate val = ok r →
      r.val = C4Spec.Stats.clampCritRate val.val := by
  intro r hr
  unfold l2_c4_rules_verified.clamp_crit_rate at hr
  unfold C4Spec.Stats.clampCritRate C4Spec.Stats.clampInt
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp at hr
  simp only [l2_c4_rules_verified.MAX_CRIT_RATE] at hr
  have hlo : (0#i32).val = 0 := by decide
  have hhi : (500#i32).val = 500 := by decide
  simp [massert, hlo, hhi] at hr
  by_cases hlt : val.val < 0
  · rw [if_pos hlt] at hr
    simp at hr
    rw [← hr]
    simp [hlt]
  · rw [if_neg hlt] at hr
    by_cases hgt : 500 < val.val
    · rw [if_pos hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]
    · rw [if_neg hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]

theorem clamp_patk_spd_refines (val : Std.I32) :
    ∀ r, l2_c4_rules_verified.clamp_patk_spd val = ok r →
      r.val = C4Spec.Stats.clampPatkSpd val.val := by
  intro r hr
  unfold l2_c4_rules_verified.clamp_patk_spd at hr
  unfold C4Spec.Stats.clampPatkSpd C4Spec.Stats.clampInt
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp at hr
  simp only [l2_c4_rules_verified.MAX_PATK_SPD] at hr
  have hlo : (1#i32).val = 1 := by decide
  have hhi : (1500#i32).val = 1500 := by decide
  simp [massert, hlo, hhi] at hr
  by_cases hlt : val.val < 1
  · rw [if_pos hlt] at hr
    simp at hr
    rw [← hr]
    simp [hlt]
  · rw [if_neg hlt] at hr
    by_cases hgt : 1500 < val.val
    · rw [if_pos hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]
    · rw [if_neg hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]

theorem clamp_cast_spd_refines (val : Std.I32) :
    ∀ r, l2_c4_rules_verified.clamp_cast_spd val = ok r →
      r.val = C4Spec.Stats.clampCastSpd val.val := by
  intro r hr
  unfold l2_c4_rules_verified.clamp_cast_spd at hr
  unfold C4Spec.Stats.clampCastSpd C4Spec.Stats.clampInt
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp at hr
  simp only [l2_c4_rules_verified.MAX_CAST_SPD] at hr
  have hlo : (1#i32).val = 1 := by decide
  have hhi : (1999#i32).val = 1999 := by decide
  simp [massert, hlo, hhi] at hr
  by_cases hlt : val.val < 1
  · rw [if_pos hlt] at hr
    simp at hr
    rw [← hr]
    simp [hlt]
  · rw [if_neg hlt] at hr
    by_cases hgt : 1999 < val.val
    · rw [if_pos hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]
    · rw [if_neg hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]

theorem clamp_run_spd_refines (val : Std.I32) :
    ∀ r, l2_c4_rules_verified.clamp_run_spd val = ok r →
      r.val = C4Spec.Stats.clampRunSpd val.val := by
  intro r hr
  unfold l2_c4_rules_verified.clamp_run_spd at hr
  unfold C4Spec.Stats.clampRunSpd C4Spec.Stats.clampInt
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp at hr
  simp only [l2_c4_rules_verified.MAX_RUN_SPD] at hr
  have hlo : (0#i32).val = 0 := by decide
  have hhi : (250#i32).val = 250 := by decide
  simp [massert, hlo, hhi] at hr
  by_cases hlt : val.val < 0
  · rw [if_pos hlt] at hr
    simp at hr
    rw [← hr]
    simp [hlt]
  · rw [if_neg hlt] at hr
    by_cases hgt : 250 < val.val
    · rw [if_pos hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]
    · rw [if_neg hgt] at hr
      simp at hr
      rw [← hr]
      simp [hlt, hgt]

theorem clamp_base_stat_index_refines (stat_val : Std.I32) :
    ∀ r, l2_c4_rules_verified.clamp_base_stat_index stat_val = ok r →
      (r.val : Int) = C4Spec.Stats.clampBaseStatIndex stat_val.val := by
  intro r hr
  unfold l2_c4_rules_verified.clamp_base_stat_index at hr
  unfold C4Spec.Stats.clampBaseStatIndex C4Spec.Stats.clampInt
  have h1 : (1#i32).val = 1 := by decide
  have h99 : (99#i32).val = 99 := by decide
  by_cases hle : stat_val.val ≤ 1
  · have hle' : stat_val ≤ 1#i32 := (IScalar.le_equiv _ _).mpr (by simpa [h1] using hle)
    rw [if_pos hle'] at hr
    simp at hr
    rw [← hr]
    by_cases hlt : stat_val.val < 1
    · simp [hlt]
    · have hv : stat_val.val = 1 := by omega
      simp [hlt, hv]
  · have hle' : ¬ stat_val ≤ 1#i32 := by
      intro h; apply hle; have := (IScalar.le_equiv _ _).mp h; simpa [h1] using this
    rw [if_neg hle'] at hr
    by_cases hge : 99 ≤ stat_val.val
    · have hge' : stat_val ≥ 99#i32 := (IScalar.le_equiv _ _).mpr (by simpa [h99] using hge)
      rw [if_pos hge'] at hr
      simp at hr
      rw [← hr]
      by_cases hgt : 99 < stat_val.val
      · have hlt1 : ¬ stat_val.val < 1 := by omega
        simp [hlt1, hgt]
      · have hlt1 : ¬ stat_val.val < 1 := by omega
        have hv : stat_val.val = 99 := by omega
        simp [hlt1, hgt, hv]
    · have hge' : ¬ stat_val ≥ 99#i32 := by
        intro h; apply hge; have := (IScalar.le_equiv _ _).mp h; simpa [h99] using this
      rw [if_neg hge'] at hr
      simp at hr
      rw [← hr]
      have hlt1 : ¬ stat_val.val < 1 := by omega
      have hgt : ¬ 99 < stat_val.val := by omega
      rw [if_neg hlt1, if_neg hgt]
      have h := IScalar.hcast_inBounds_spec UScalarTy.Usize stat_val (by constructor <;> scalar_tac)
      simp only [lift, WP.spec_ok] at h
      exact h

end C4Refinement.HardCaps
