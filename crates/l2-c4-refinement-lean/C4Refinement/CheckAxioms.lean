import C4Refinement.Progression
import C4Refinement.DeathPenalty

/-! Machine-checked axiom audit for every public refinement theorem. Each
    theorem must depend only on Lean's standard axioms (`propext`,
    `Classical.choice`, `Quot.sound`) or on no axioms at all. -/

#print axioms C4Refinement.Progression.thresholdsFn_eq_getElem
#print axioms C4Refinement.Progression.effective_level_cap_refines
#print axioms C4Refinement.Progression.clamp_level_wp
#print axioms C4Refinement.Progression.clamp_level_refines
#print axioms C4Refinement.Progression.maximum_allowed_experience_refines
#print axioms C4Refinement.Progression.apply_exp_award_refines
#print axioms C4Refinement.Progression.level_for_experience_refines
#print axioms C4Refinement.DeathPenalty.death_exp_loss_bps_refines
#print axioms C4Refinement.DeathPenalty.death_exp_loss_refines
