import GeodataLean.Proofs

open GeodataLean.Proofs

/-! Machine-checked axiom audit: every theorem below must depend only on Lean's
    standard axioms (`propext`, `Classical.choice`, `Quot.sound`) or none at all. -/

#print axioms decode_cell_z_spec
#print axioms decode_cell_nswe_spec
#print axioms cell_step_allowed_spec
#print axioms cell_step_closed_or_steep_rejected
#print axioms block_index_in_region_spec
#print axioms cell_in_block_spec
#print axioms vertical_heuristic_units_spec
#print axioms vertical_heuristic_symmetric
#print axioms see_over_clear_spec
