import C4Spec
import ProgressionLean.L2ProgressionVerified
import C4Lean.L2C4RulesVerified
import EconomyLean.L2EconomyVerified
import GeodataLean.L2GeodataVerified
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

/-! # C4 implementation/refinement bridge

This library connects the clean-room `C4Spec` specification to the generated Lean
models that back the runtime rules:

* `ProgressionLean.L2ProgressionVerified` (effective level cap, level clamp,
  maximum allowed experience, award accounting, level resolution);
* `C4Lean.L2C4RulesVerified` (legacy frozen death EXP loss brackets and exact
  interval rounding kernels retained for driver/parity tests, Weight Penalty
  kernels, NPC liquidation price, servitor EXP penalty table,
  default weapon enchant chance, base-stat speed/crit/index hard caps and
  enchant scaling);
* `EconomyLean.L2EconomyVerified` (wallet transfer, stack split/merge, warehouse
  fee and deposit/withdraw transitions, enchant outcome, siege teleporter delay);
* `GeodataLean.L2GeodataVerified` (cell Z/NSWE decode, region/cell indexing,
  step rule, LOS clearance and vertical A* heuristic);
* `C4Spec.BridgeKernels` supplies clean-room models for the discrete kernels
  that did not yet have a C4Spec definition; existing C4Spec definitions
  (`C4Spec.Inventory`, `C4Spec.WorldRules`, `C4Spec.Progression`,
  `C4Spec.DeathPenalty`, `C4Spec.Siege`, `C4Spec.Enchant`) are reused where
  they match.

Proven refinement theorems (all audited in `C4Refinement/CheckAxioms.lean`):

* Progression: `effective_level_cap_refines`, `clamp_level_refines`,
  `maximum_allowed_experience_refines`, `apply_exp_award_refines`,
  `level_for_experience_refines`;
* (Death penalty refinement is retired: v2.1 replaces the 10/7/4 bracket model
  with the internal linear taper and the frozen Rust kernels still implement
  the legacy brackets; D-01 is therefore tested-only against canonical C4Spec
  and oracle vectors. Do NOT resurrect or add replacement bridge theorems
  against the frozen legacy kernels: death Aeneas refinement is deferred to
  Goal v15 one-pass clean-core runtime.)
* Geodata: `block_index_in_region_refines`, `cell_in_block_refines`,
  `decode_cell_z_refines`, `decode_cell_nswe_refines`,
  `cell_step_allowed_refines`, `see_over_clear_refines`,
  `vertical_heuristic_units_refines`, `vertical_heuristic_symmetric_refines`,
  `see_over_clear_refines_losSeeOver`, `see_over_clear_refines_losDecision_near2d`;
* Weight Penalty: `weight_penalty_grade_refines`,
  `weight_penalty_run_spd_pct_refines`, `weight_penalty_regen_pct_refines`,
  `weight_penalty_blocks_combat_refines`, `weight_penalty_blocks_move_refines`;
* Economy: `transfer_adena_refines`, `split_stack_refines`,
  `merge_stacks_refines`;
* Warehouse: `warehouse_deposit_fee_refines`, `warehouse_deposit_refines`,
  `warehouse_withdraw_refines`;
* Enchant: `default_weapon_enchant_chance_refines`,
  `armor_enchant_chance_refines`, `accessory_enchant_chance_refines`,
  `apply_enchant_refines`;
* Shop price: `npc_buy_price_refines`;
* Siege: `siege_mass_teleporter_delay_refines`;
* Servitor: `servitor_exp_penalty_refines` (exact skill-id table);
* Hard caps: `clamp_crit_rate_refines`, `clamp_patk_spd_refines`,
  `clamp_cast_spd_refines`, `clamp_run_spd_refines`,
  `clamp_base_stat_index_refines`;
* Vitals: `clamp_vital_index_refines`, `clamp_vital_index_lt` (class-vital
  row index `C4Spec.Stats.vitalIndex`);
* Reflection (effect side): `reflectionSplit_eq_effect`,
  `melee_reflection_split_refines_reflection` (extracted melee split = D3b
  `meleeKept`/`meleeReflected`, sharing the D3a split helper).

Remaining bridge scope: the reward/party/quest/resurrect specifications are
floating-point or runtime-pipeline rules with no Aeneas-extracted Lean model in
these crates (`f64` `powf`/rounding and WIT base-stat lookup are outside the
Aeneas subset), so they are characterized by the spec and exercised by oracle
vectors rather than by an impl-vs-spec Lean theorem. The v2.1 death linear
taper and party model also have no Aeneas bridge (the frozen Rust kernels keep
the legacy death brackets and 1.71/2500 model); death and party Aeneas
refinement are intentionally deferred to Goal v15 clean-core runtime — do not
add bridge theorems against frozen legacy kernels, and let their C4Spec proofs
and oracle vectors carry the reference truth until then. Goal v14 bridge
maximization adds component bridges for `geodata.los`, `prototype.geodata_model`,
`summon.servitor_lifecycle`, `stats.vitals_and_load` and `effect.damage_reflection`;
remaining unbridged rules (weight canonical vs frozen parity, settlement SQL
transactions, base-stat table data and runtime-only pet/shop/Noblesse/Olympiad
effect pipelines) are documented with exact reasons/RTOs in the Goal v14 bridge
analysis. Explicit refinement ceilings:
`enchant.chance_and_safe` bridges every extracted default-chance kernel (weapon
function plus armor/accessory constants) but its override/safe predicate/roll live
in unverified `l2-items-core`/server code; `siege.castle_services_and_recovery`
bridges the only extracted siege kernel (mass-teleporter delay) while service,
renewal and treasury state are absent from the frozen runtime (issue 334). Both
rules therefore keep their runtime-equivalence status and are documented in
`verification/c4/lean-assets.md` and `verification/c4/refinement-audit.md`. No
placeholder proofs and no non-standard axioms are used. -/
