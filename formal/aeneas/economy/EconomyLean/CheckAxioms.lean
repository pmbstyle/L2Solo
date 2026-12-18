import EconomyLean.Proofs

open EconomyLean.Proofs

/-! Machine-checked axiom audit: every theorem below must depend only on Lean's
    standard axioms (`propext`, `Classical.choice`, `Quot.sound`) or none at all. -/

#print axioms transfer_adena_spec
#print axioms split_stack_spec
#print axioms merge_stacks_spec
#print axioms warehouse_deposit_fee_spec
#print axioms warehouse_deposit_spec
#print axioms warehouse_withdraw_spec
#print axioms apply_enchant_spec
#print axioms deposit_then_withdraw_spec
#print axioms siege_mass_teleporter_delay_spec
