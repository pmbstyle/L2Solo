import C4Lean.Proofs

open C4Lean.Proofs

/-! Machine-checked axiom audit: every theorem below must depend only on Lean's
    standard axioms (`propext`, `Classical.choice`, `Quot.sound`) or none at all. -/

#print axioms clamp_crit_rate_spec
#print axioms clamp_patk_spd_spec
#print axioms clamp_cast_spd_spec
#print axioms clamp_run_spd_spec
#print axioms clamp_base_stat_index_spec
#print axioms death_exp_loss_bps_spec
#print axioms death_exp_loss_spec
#print axioms weight_penalty_grade_spec
#print axioms weight_penalty_grade_thresholds
#print axioms weight_penalty_run_spd_pct_spec
#print axioms weight_penalty_regen_pct_spec
#print axioms weight_penalty_blocks_combat_spec
#print axioms weight_penalty_blocks_move_spec
#print axioms default_weapon_enchant_chance_spec
#print axioms servitor_exp_penalty_spec
#print axioms henna_slots_spec
#print axioms henna_cancel_fee_spec
#print axioms raid_curse_applies_spec
#print axioms npc_buy_price_spec
#print axioms npc_buy_price_exact
#print axioms i32_saturating_add_eq
