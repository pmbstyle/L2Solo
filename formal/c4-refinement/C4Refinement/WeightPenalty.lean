import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.WeightPenalty

/-! ## Weight Penalty (skill 4270) Impl=Spec bridge

Refines the extracted `l2_c4_rules_verified` Weight Penalty kernels to
`C4Spec.Inventory` (grade thresholds, wire/effective run speed, regeneration,
combat and movement gates) and the bridge kernel run-speed table.

* `weight_penalty_grade_refines`: exact grade for all `u64` loads (full).
* `weight_penalty_run_spd_pct_refines`: exact effective run-speed table for all
  `u8` grades (100/100/50/50/0).
* `weight_penalty_regen_pct_refines`: exact regen percentage on the reachable
  grade domain `0..4`; grades above 4 diverge (extracted default 10 vs spec
  default 100) and are unreachable from `weight_penalty_grade` (≤ 4).
* `weight_penalty_blocks_combat_refines` / `weight_penalty_blocks_move_refines`:
  exact gates for all `u8` grades. -/

theorem weight_penalty_grade_refines (load max_load : Std.U64) :
    ∀ r, l2_c4_rules_verified.weight_penalty_grade load max_load = ok r →
      r.val = C4Spec.Inventory.weightPenaltyGrade load.val max_load.val := by
  intro r hr
  by_cases hzero : max_load.val = 0 ∨ load.val = 0
  · have s := C4Lean.Proofs.weight_penalty_grade_spec load max_load
    rw [hr] at s
    simp only [WP.spec_ok] at s
    unfold C4Spec.Inventory.weightPenaltyGrade
    rcases hzero with hm | hl
    · rw [if_pos (Or.inl hm)]; exact s.2.1 hm
    · rw [if_pos (Or.inr hl)]; exact s.2.2.1 hl
  · have hne : ¬ (max_load.val = 0 ∨ load.val = 0) := hzero
    have hmax : 0 < max_load.val := by
      have := (not_or.mp hzero).1; omega
    have hload : 0 < load.val := by
      have := (not_or.mp hzero).2; omega
    have s := C4Lean.Proofs.weight_penalty_grade_thresholds load max_load hmax hload
    rw [hr] at s
    simp only [WP.spec_ok] at s
    obtain ⟨h0, h1, h2, h3, h4⟩ := s
    unfold C4Spec.Inventory.weightPenaltyGrade
    rw [if_neg hne]
    by_cases hle : max_load.val ≤ load.val
    · rw [if_pos hle]; exact h4.mpr hle
    rw [if_neg hle]
    have hlt0 : load.val < max_load.val := Nat.lt_of_not_le hle
    by_cases h80 : 4 * max_load.val ≤ 5 * load.val
    · rw [if_pos h80]; exact h3.mpr ⟨h80, hlt0⟩
    rw [if_neg h80]
    have hlt3 : 5 * load.val < 4 * max_load.val := Nat.lt_of_not_le h80
    by_cases h66 : 333 * max_load.val ≤ 500 * load.val
    · rw [if_pos h66]; exact h2.mpr ⟨h66, hlt3⟩
    rw [if_neg h66]
    have hlt2 : 500 * load.val < 333 * max_load.val := Nat.lt_of_not_le h66
    by_cases h50 : max_load.val ≤ 2 * load.val
    · rw [if_pos h50]; exact h1.mpr ⟨h50, hlt2⟩
    rw [if_neg h50]
    have hlt1 : 2 * load.val < max_load.val := Nat.lt_of_not_le h50
    exact h0.mpr hlt1

theorem weight_penalty_run_spd_pct_refines (grade : Std.U8) :
    ∀ r, l2_c4_rules_verified.weight_penalty_run_spd_pct grade = ok r →
      r.val = C4Spec.BridgeKernels.weightPenaltyRunSpdPct grade.val := by
  intro r hr
  unfold l2_c4_rules_verified.weight_penalty_run_spd_pct at hr
  unfold C4Spec.BridgeKernels.weightPenaltyRunSpdPct
  split at hr
  · simp at hr; subst r; decide
  · simp at hr; subst r; decide
  · simp at hr; subst r; decide
  · simp at hr; subst r; decide
  · rename_i h0 h1 h2 h3
    simp at hr; subst r
    have hge : 4 ≤ grade.val := by
      by_contra h
      have hcases : grade.val = 0 ∨ grade.val = 1 ∨ grade.val = 2 ∨ grade.val = 3 := by omega
      rcases hcases with hv | hv | hv | hv
      · exact h0 (UScalar.eq_of_val_eq (by rw [hv]; decide))
      · exact h1 (UScalar.eq_of_val_eq (by rw [hv]; decide))
      · exact h2 (UScalar.eq_of_val_eq (by rw [hv]; decide))
      · exact h3 (UScalar.eq_of_val_eq (by rw [hv]; decide))
    rw [if_neg (by omega : ¬ grade.val ≤ 1), if_neg (by omega : ¬ grade.val ≤ 3)]
    simp

theorem weight_penalty_regen_pct_refines (grade : Std.U8) (hle : grade.val ≤ 4) :
    ∀ r, l2_c4_rules_verified.weight_penalty_regen_pct grade = ok r →
      r.val = C4Spec.Inventory.weightPenaltyRegenPct grade.val := by
  intro r hr
  unfold l2_c4_rules_verified.weight_penalty_regen_pct at hr
  unfold C4Spec.Inventory.weightPenaltyRegenPct
  split at hr
  · simp at hr; subst r; decide
  · simp at hr; subst r; decide
  · simp at hr; subst r; decide
  · simp at hr; subst r; decide
  · rename_i h0 h1 h2 h3
    simp at hr; subst r
    have h4 : grade.val = 4 := by
      by_contra hne
      have hcases : grade.val = 0 ∨ grade.val = 1 ∨ grade.val = 2 ∨ grade.val = 3 := by omega
      rcases hcases with hv | hv | hv | hv
      · exact h0 (UScalar.eq_of_val_eq (by rw [hv]; decide))
      · exact h1 (UScalar.eq_of_val_eq (by rw [hv]; decide))
      · exact h2 (UScalar.eq_of_val_eq (by rw [hv]; decide))
      · exact h3 (UScalar.eq_of_val_eq (by rw [hv]; decide))
    rw [h4]; decide

theorem weight_penalty_blocks_combat_refines (grade : Std.U8) :
    ∀ r, l2_c4_rules_verified.weight_penalty_blocks_combat grade = ok r →
      r = C4Spec.Inventory.weightPenaltyBlocksCombat grade.val := by
  intro r hr
  unfold l2_c4_rules_verified.weight_penalty_blocks_combat at hr
  unfold C4Spec.Inventory.weightPenaltyBlocksCombat
  simp at hr
  subst r
  simp [UScalar.le_equiv]

theorem weight_penalty_blocks_move_refines (grade : Std.U8) :
    ∀ r, l2_c4_rules_verified.weight_penalty_blocks_move grade = ok r →
      r = C4Spec.Inventory.weightPenaltyBlocksMove grade.val := by
  intro r hr
  unfold l2_c4_rules_verified.weight_penalty_blocks_move at hr
  unfold C4Spec.Inventory.weightPenaltyBlocksMove
  simp at hr
  subst r
  simp [UScalar.le_equiv]

end C4Refinement.WeightPenalty