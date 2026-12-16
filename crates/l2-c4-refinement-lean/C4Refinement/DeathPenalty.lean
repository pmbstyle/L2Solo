import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.DeathPenalty

theorem death_exp_loss_bps_refines (level : Std.U32) (quarter : Bool) :
    ∀ r, l2_c4_rules_verified.death_exp_loss_bps level quarter = ok r →
      r.val = C4Spec.DeathPenalty.deathExpLossBps level.val quarter := by
  intro r hr
  have s := C4Lean.Proofs.death_exp_loss_bps_spec level quarter
  rw [hr] at s
  simp only [WP.spec_ok] at s
  unfold C4Spec.DeathPenalty.deathExpLossBps
  dsimp only
  by_cases h19 : level.val ≤ 19
  · have hbps := s.2.1 h19
    simp only [h19, if_true]
    rw [hbps]
  · by_cases h39 : level.val ≤ 39
    · have hbps := s.2.2.1 (by omega) h39
      simp only [h19, h39, if_false, if_true]
      rw [hbps]
    · have hbps := s.2.2.2 (by omega)
      simp only [h19, h39, if_false]
      rw [hbps]

theorem death_exp_loss_refines (interval : Std.U64) (bps : Std.U32)
    (opt : Option Std.U64)
    (h : l2_c4_rules_verified.death_exp_loss interval bps = ok opt) :
    match opt with
    | none => C4Spec.DeathPenalty.deathExpLoss interval.val bps.val = none
    | some loss =>
        ∃ v, C4Spec.DeathPenalty.deathExpLoss interval.val bps.val = some v ∧
          loss.val = v := by
  have s := C4Lean.Proofs.death_exp_loss_spec interval bps
  rw [h] at s
  simp only [WP.spec_ok] at s
  cases opt with
  | none =>
      unfold C4Spec.DeathPenalty.deathExpLoss C4Spec.DeathPenalty.maxDeathExpInterval
      rw [if_pos s]
  | some loss =>
      rcases s with ⟨hb, hi, hle, hrate, hlow, hhigh⟩
      refine ⟨C4Spec.DeathPenalty.deathExpLossRate interval.val bps.val, ?_, ?_⟩
      · unfold C4Spec.DeathPenalty.deathExpLoss C4Spec.DeathPenalty.maxDeathExpInterval
        have hcond : ¬ (bps.val > 10000 ∨ interval.val > 900000000000000) := by omega
        rw [if_neg hcond]
      · unfold C4Spec.DeathPenalty.deathExpLossRate
        have hcomm : 2 * interval.val * bps.val = interval.val * 2 * bps.val := by ring
        rw [hcomm]
        exact hrate

end C4Refinement.DeathPenalty
