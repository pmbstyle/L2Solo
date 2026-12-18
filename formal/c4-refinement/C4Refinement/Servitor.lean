import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Servitor

/-! ## Servitor kill EXP penalty Impl=Spec bridge

Refines the extracted `l2_c4_rules_verified.servitor_exp_penalty_pct` to
`C4Spec.BridgeKernels.servitorExpPenaltyPct`: the exact Chronicle 4 skill-id
table (1331..1333 -> 5, 1276..1278 -> 10,
{25,283,1129,1334} -> 15, {301,1111,1128,1226} -> 30,
{1154,1225,1227,1228} -> 90, otherwise 0) for every `u32` skill id.

* `servitor_exp_penalty_refines`: full exact table for all `u32` inputs.
  The owner EXP multiplication/rounding and SP application pipeline (G-05)
  lives in runtime code and is not part of this table-level bridge. -/

theorem servitor_exp_penalty_refines (skill_id : Std.U32) :
    ∀ r, l2_c4_rules_verified.servitor_exp_penalty_pct skill_id = ok r →
      r.val = C4Spec.BridgeKernels.servitorExpPenaltyPct skill_id.val := by
  intro r hr
  have h1331 : (1331#u32).val = 1331 := by decide
  have h1333 : (1333#u32).val = 1333 := by decide
  have h1276 : (1276#u32).val = 1276 := by decide
  have h1278 : (1278#u32).val = 1278 := by decide
  rcases Classical.em (skill_id = (25#32#uscalar : Std.U32)) with h25 | h25
  · subst h25
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_1] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (25#32#uscalar : Std.U32).val = 25 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (283#32#uscalar : Std.U32)) with h283 | h283
  · subst h283
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_2] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (283#32#uscalar : Std.U32).val = 283 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1129#32#uscalar : Std.U32)) with h1129 | h1129
  · subst h1129
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_3] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1129#32#uscalar : Std.U32).val = 1129 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1334#32#uscalar : Std.U32)) with h1334 | h1334
  · subst h1334
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_4] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1334#32#uscalar : Std.U32).val = 1334 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (301#32#uscalar : Std.U32)) with h301 | h301
  · subst h301
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_5] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (301#32#uscalar : Std.U32).val = 301 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1111#32#uscalar : Std.U32)) with h1111 | h1111
  · subst h1111
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_6] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1111#32#uscalar : Std.U32).val = 1111 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1128#32#uscalar : Std.U32)) with h1128 | h1128
  · subst h1128
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_7] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1128#32#uscalar : Std.U32).val = 1128 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1226#32#uscalar : Std.U32)) with h1226 | h1226
  · subst h1226
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_8] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1226#32#uscalar : Std.U32).val = 1226 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1154#32#uscalar : Std.U32)) with h1154 | h1154
  · subst h1154
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_9] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1154#32#uscalar : Std.U32).val = 1154 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1225#32#uscalar : Std.U32)) with h1225 | h1225
  · subst h1225
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_10] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1225#32#uscalar : Std.U32).val = 1225 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1227#32#uscalar : Std.U32)) with h1227 | h1227
  · subst h1227
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_11] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1227#32#uscalar : Std.U32).val = 1227 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  rcases Classical.em (skill_id = (1228#32#uscalar : Std.U32)) with h1228 | h1228
  · subst h1228
    rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_12] at hr
    unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
    have hLv : (1228#32#uscalar : Std.U32).val = 1228 := by decide
    simp [hLv, h1331, h1333, h1276, h1278] at hr ⊢
    rw [← hr]
    decide
  have h25v : skill_id.val ≠ 25 := by
    intro hv; apply h25; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h283v : skill_id.val ≠ 283 := by
    intro hv; apply h283; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1129v : skill_id.val ≠ 1129 := by
    intro hv; apply h1129; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1334v : skill_id.val ≠ 1334 := by
    intro hv; apply h1334; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h301v : skill_id.val ≠ 301 := by
    intro hv; apply h301; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1111v : skill_id.val ≠ 1111 := by
    intro hv; apply h1111; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1128v : skill_id.val ≠ 1128 := by
    intro hv; apply h1128; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1226v : skill_id.val ≠ 1226 := by
    intro hv; apply h1226; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1154v : skill_id.val ≠ 1154 := by
    intro hv; apply h1154; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1225v : skill_id.val ≠ 1225 := by
    intro hv; apply h1225; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1227v : skill_id.val ≠ 1227 := by
    intro hv; apply h1227; apply UScalar.eq_of_val_eq; rw [hv]; decide
  have h1228v : skill_id.val ≠ 1228 := by
    intro hv; apply h1228; apply UScalar.eq_of_val_eq; rw [hv]; decide
  rw [l2_c4_rules_verified.servitor_exp_penalty_pct.eq_13 skill_id
    (fun h => h25 h) (fun h => h283 h) (fun h => h1129 h) (fun h => h1334 h)
    (fun h => h301 h) (fun h => h1111 h) (fun h => h1128 h) (fun h => h1226 h)
    (fun h => h1154 h) (fun h => h1225 h) (fun h => h1227 h) (fun h => h1228 h)] at hr
  unfold C4Spec.BridgeKernels.servitorExpPenaltyPct
  have hT15 : ¬ (skill_id.val = 25 ∨ skill_id.val = 283 ∨ skill_id.val = 1129 ∨ skill_id.val = 1334) := by
    omega
  have hT30 : ¬ (skill_id.val = 301 ∨ skill_id.val = 1111 ∨ skill_id.val = 1128 ∨ skill_id.val = 1226) := by
    omega
  have hT90 : ¬ (skill_id.val = 1154 ∨ skill_id.val = 1225 ∨ skill_id.val = 1227 ∨ skill_id.val = 1228) := by
    omega
  by_cases hA : 1331 ≤ skill_id.val
  · have hA' : (1331#u32) ≤ skill_id := (UScalar.le_equiv _ _).mpr (by simpa [h1331] using hA)
    rw [if_pos hA'] at hr
    by_cases hB : skill_id.val ≤ 1333
    · have hB' : skill_id ≤ (1333#u32) := (UScalar.le_equiv _ _).mpr (by simpa [h1333] using hB)
      rw [if_pos hB'] at hr
      simp at hr
      rw [← hr]
      simp [hA, hB]
    · have hB' : ¬ skill_id ≤ (1333#u32) := by
        intro h; apply hB; have := (UScalar.le_equiv _ _).mp h; simpa [h1333] using this
      rw [if_neg hB'] at hr
      have hC : 1276 ≤ skill_id.val := by omega
      have hC' : (1276#u32) ≤ skill_id := (UScalar.le_equiv _ _).mpr (by simpa [h1276] using hC)
      rw [if_pos hC'] at hr
      have hD : ¬ skill_id.val ≤ 1278 := by omega
      have hD' : ¬ skill_id ≤ (1278#u32) := by
        intro h; apply hD; have := (UScalar.le_equiv _ _).mp h; simpa [h1278] using this
      rw [if_neg hD'] at hr
      simp at hr
      rw [← hr]
      have hnot2 : ¬ (1276 ≤ skill_id.val ∧ skill_id.val ≤ 1278) := by omega
      simp [hA, hB, hnot2, hT15, hT30, hT90]
  · have hA' : ¬ (1331#u32) ≤ skill_id := by
      intro h; apply hA; have := (UScalar.le_equiv _ _).mp h; simpa [h1331] using this
    rw [if_neg hA'] at hr
    by_cases hC : 1276 ≤ skill_id.val
    · have hC' : (1276#u32) ≤ skill_id := (UScalar.le_equiv _ _).mpr (by simpa [h1276] using hC)
      rw [if_pos hC'] at hr
      by_cases hD : skill_id.val ≤ 1278
      · have hD' : skill_id ≤ (1278#u32) := (UScalar.le_equiv _ _).mpr (by simpa [h1278] using hD)
        rw [if_pos hD'] at hr
        simp at hr
        rw [← hr]
        simp [hA, hC, hD]
      · have hD' : ¬ skill_id ≤ (1278#u32) := by
          intro h; apply hD; have := (UScalar.le_equiv _ _).mp h; simpa [h1278] using this
        rw [if_neg hD'] at hr
        simp at hr
        rw [← hr]
        simp [hA, hC, hD, hT15, hT30, hT90]
    · have hC' : ¬ (1276#u32) ≤ skill_id := by
        intro h; apply hC; have := (UScalar.le_equiv _ _).mp h; simpa [h1276] using this
      rw [if_neg hC'] at hr
      simp at hr
      rw [← hr]
      simp [hA, hC, hT15, hT30, hT90]

end C4Refinement.Servitor
