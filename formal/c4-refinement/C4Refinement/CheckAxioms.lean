import C4Refinement.Progression
import C4Refinement.Geodata
import C4Refinement.WeightPenalty
import C4Refinement.Economy
import C4Refinement.Warehouse
import C4Refinement.Enchant
import C4Refinement.ShopPrice
import C4Refinement.Siege
import C4Refinement.Servitor
import C4Refinement.HardCaps
import C4Refinement.Combat
import C4Refinement.Reflection
import C4Refinement.EnchantScaling
import C4Refinement.Requirements
import C4Refinement.Vitals

/-! Machine-checked axiom audit for every public refinement theorem. Each
    theorem must depend only on Lean standard axioms (`propext`,
    `Classical.choice`, `Quot.sound`) or on no axioms at all. -/

#print axioms C4Refinement.Progression.thresholdsFn_eq_getElem
#print axioms C4Refinement.Progression.effective_level_cap_refines
#print axioms C4Refinement.Progression.clamp_level_wp
#print axioms C4Refinement.Progression.clamp_level_refines
#print axioms C4Refinement.Progression.maximum_allowed_experience_refines
#print axioms C4Refinement.Progression.apply_exp_award_refines
#print axioms C4Refinement.Progression.level_for_experience_refines
#print axioms C4Refinement.Geodata.localX_toNat
#print axioms C4Refinement.Geodata.localY_toNat
#print axioms C4Refinement.Geodata.mod_32768_div_128_mod_256
#print axioms C4Refinement.Geodata.mod_32768_div_16_mod_8
#print axioms C4Refinement.Geodata.nat_bne_eq_decide_ne
#print axioms C4Refinement.Geodata.hasExitBit_eq_bitwise
#print axioms C4Refinement.Geodata.block_index_in_region_wp
#print axioms C4Refinement.Geodata.block_index_in_region_refines
#print axioms C4Refinement.Geodata.cell_in_block_wp
#print axioms C4Refinement.Geodata.cell_in_block_refines
#print axioms C4Refinement.Geodata.see_over_clear_refines
#print axioms C4Refinement.Geodata.decode_cell_nswe_wp
#print axioms C4Refinement.Geodata.decode_cell_nswe_refines
#print axioms C4Refinement.Geodata.decode_cell_z_wp
#print axioms C4Refinement.Geodata.decode_cell_z_refines
#print axioms C4Refinement.Geodata.cell_step_allowed_refines
#print axioms C4Refinement.Geodata.natCast_ediv_mul_eq
#print axioms C4Refinement.Geodata.vertical_heuristic_units_refines
#print axioms C4Refinement.Geodata.vertical_heuristic_symmetric_refines
#print axioms C4Refinement.Geodata.seeOverClear_eq_losSeeOver
#print axioms C4Refinement.Geodata.see_over_clear_refines_losSeeOver
#print axioms C4Refinement.Geodata.see_over_clear_refines_losDecision_near2d
#print axioms C4Refinement.WeightPenalty.weight_penalty_grade_refines
#print axioms C4Refinement.WeightPenalty.weight_penalty_run_spd_pct_refines
#print axioms C4Refinement.WeightPenalty.weight_penalty_regen_pct_refines
#print axioms C4Refinement.WeightPenalty.weight_penalty_blocks_combat_refines
#print axioms C4Refinement.WeightPenalty.weight_penalty_blocks_move_refines
#print axioms C4Refinement.Economy.maxAdena_val
#print axioms C4Refinement.Economy.maxStack_val
#print axioms C4Refinement.Economy.u64_gt_max_iff
#print axioms C4Refinement.Economy.u64_gt_maxStack_iff
#print axioms C4Refinement.Economy.transfer_adena_wp
#print axioms C4Refinement.Economy.transfer_adena_refines
#print axioms C4Refinement.Economy.split_stack_wp
#print axioms C4Refinement.Economy.split_stack_refines
#print axioms C4Refinement.Economy.merge_stacks_wp
#print axioms C4Refinement.Economy.merge_stacks_refines
#print axioms C4Refinement.Warehouse.maxAdena_val
#print axioms C4Refinement.Warehouse.maxStack_val
#print axioms C4Refinement.Warehouse.feePerSlot_val
#print axioms C4Refinement.Warehouse.u64_gt_maxAdena_iff
#print axioms C4Refinement.Warehouse.u64_gt_maxStack_iff
#print axioms C4Refinement.Warehouse.warehouse_deposit_fee_wp
#print axioms C4Refinement.Warehouse.warehouse_deposit_fee_refines
#print axioms C4Refinement.Warehouse.warehouse_deposit_wp
#print axioms C4Refinement.Warehouse.warehouse_deposit_refines
#print axioms C4Refinement.Warehouse.warehouse_withdraw_wp
#print axioms C4Refinement.Warehouse.warehouse_withdraw_refines
#print axioms C4Refinement.Enchant.default_weapon_enchant_chance_refines
#print axioms C4Refinement.Enchant.armor_enchant_chance_refines
#print axioms C4Refinement.Enchant.accessory_enchant_chance_refines
#print axioms C4Refinement.Enchant.hardLimit_val
#print axioms C4Refinement.Enchant.hardLimit_c4
#print axioms C4Refinement.Enchant.apply_enchant_wp
#print axioms C4Refinement.Enchant.apply_enchant_refines
#print axioms C4Refinement.ShopPrice.npc_buy_price_wp
#print axioms C4Refinement.ShopPrice.npc_buy_price_refines
#print axioms C4Refinement.Siege.siege_mass_teleporter_delay_refines
#print axioms C4Refinement.Servitor.servitor_exp_penalty_refines
#print axioms C4Refinement.HardCaps.clamp_crit_rate_refines
#print axioms C4Refinement.HardCaps.clamp_patk_spd_refines
#print axioms C4Refinement.HardCaps.clamp_cast_spd_refines
#print axioms C4Refinement.HardCaps.clamp_run_spd_refines
#print axioms C4Refinement.HardCaps.clamp_base_stat_index_refines
#print axioms C4Refinement.Combat.u64_mul_ok_bound
#print axioms C4Refinement.Combat.melee_reflection_split_wp
#print axioms C4Refinement.Combat.melee_reflection_split_refines
#print axioms C4Refinement.EnchantScaling.i32max_val
#print axioms C4Refinement.EnchantScaling.cast_i32_i64_val
#print axioms C4Refinement.EnchantScaling.clamp_enchant_bonus_wp
#print axioms C4Refinement.EnchantScaling.enchant_bonus_steps_wp
#print axioms C4Refinement.EnchantScaling.mul_bounds_lt3
#print axioms C4Refinement.EnchantScaling.mul_bounds_ge3
#print axioms C4Refinement.EnchantScaling.enchant_bonus_mul_tail
#print axioms C4Refinement.EnchantScaling.weapon_enchant_matk_bonus_wp
#print axioms C4Refinement.EnchantScaling.weapon_enchant_matk_bonus_refines
#print axioms C4Refinement.EnchantScaling.armor_tail
#print axioms C4Refinement.EnchantScaling.armor_enchant_def_bonus_wp
#print axioms C4Refinement.EnchantScaling.armor_enchant_def_bonus_refines
#print axioms C4Refinement.EnchantScaling.enchant_bonus_cast_mul_tail
#print axioms C4Refinement.EnchantScaling.weapon_enchant_patk_bonus_wp
#print axioms C4Refinement.EnchantScaling.weapon_enchant_patk_bonus_refines
#print axioms C4Refinement.Requirements.and_pow_two_eq
#print axioms C4Refinement.Requirements.flag_weapon_eq
#print axioms C4Refinement.Requirements.flag_armor_any_eq
#print axioms C4Refinement.Requirements.flag_set_eq
#print axioms C4Refinement.Requirements.flag_excl_armor_eq
#print axioms C4Refinement.Requirements.flag_excl_set_eq
#print axioms C4Refinement.Requirements.flag_armor_all_eq
#print axioms C4Refinement.Requirements.requirements_bitmask_holds_eq
#print axioms C4Refinement.Requirements.requirements_bitmask_holds_wp
#print axioms C4Refinement.Requirements.requirements_bitmask_holds_refines
#print axioms C4Refinement.Reflection.reflectionSplit_eq_effect
#print axioms C4Refinement.Reflection.melee_reflection_split_refines_reflection
#print axioms C4Refinement.Vitals.i64_hcast_u64_val_eq
#print axioms C4Refinement.Vitals.clamp_vital_index_wp
#print axioms C4Refinement.Vitals.clamp_vital_index_refines
#print axioms C4Refinement.Vitals.clamp_vital_index_lt
