import ProgressionLean.Proofs

open ProgressionLean.Proofs

/-! Machine-checked axiom audit: every theorem below must depend only on Lean's
    standard axioms (`propext`, `Classical.choice`, `Quot.sound`) or none at all. -/

#print axioms effective_level_cap_spec
#print axioms effective_level_cap_c4
#print axioms clamp_level_spec
#print axioms maximum_allowed_experience_spec
#print axioms clamp_total_experience_spec
#print axioms apply_exp_award_spec
#print axioms level_for_experience_loop_spec
#print axioms level_for_experience_spec
#print axioms level_for_experience_monotone
#print axioms resolve_exp_progression_spec
#print axioms thresholds_getElem!_eq
#print axioms cast_u32_usize_val
#print axioms u32_le_usize_rMax
