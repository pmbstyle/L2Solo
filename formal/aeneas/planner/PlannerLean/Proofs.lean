import Aeneas
import PlannerLean.L2PlannerVerified

open Aeneas Aeneas.Std Result l2_planner_verified

namespace PlannerLean.Proofs

/-- Theorem 1 (`deep_blue_penalty_capped`): Total panic-free evaluation across all `I32`,
    always bounded in `[0, 100]`, zero below gap 9 (or non-positive levels), and 100 at gap ≥ 20. -/
@[step]
theorem deep_blue_penalty_capped_spec (npc_level killer_level : Std.I32) :
    deep_blue_penalty_capped npc_level killer_level ⦃ r =>
      r.val ≤ 100 ∧
      ((npc_level.val ≤ 0 ∨ killer_level.val ≤ 0 ∨ killer_level.val - npc_level.val < 9) → r.val = 0) ∧
      ((0 < npc_level.val ∧ 20 ≤ killer_level.val - npc_level.val) → r.val = 100) ∧
      ((0 < npc_level.val ∧ 9 ≤ killer_level.val - npc_level.val ∧ killer_level.val - npc_level.val < 20) →
        (r.val : Int) = (killer_level.val - npc_level.val - 8) * 9) ⦄ := by
  unfold deep_blue_penalty_capped
  split_ifs
  · simp; scalar_tac
  · simp; scalar_tac
  · simp; scalar_tac
  · step* <;> scalar_tac

/-- Theorem 2 (`deep_blue_penalty_capped` monotonicity): Increasing killer level never decreases
    the deep-blue drop penalty for a fixed monster level. -/
theorem deep_blue_penalty_monotone (npc_level k1 k2 : Std.I32) (hk : k1.val ≤ k2.val) :
    (do
      let r1 ← deep_blue_penalty_capped npc_level k1
      let r2 ← deep_blue_penalty_capped npc_level k2
      ok (r1, r2)) ⦃ p => p.1.val ≤ p.2.val ⦄ := by
  step*

/-- Theorem 3 (`voluntary_hunt_band_ok`): Total panic-free evaluation across all `I32`,
    raids and unknown levels are always admitted, and the economic band (`-15`) is a superset
    of the ordinary band (`-7`). -/
@[step]
theorem voluntary_hunt_band_ok_spec (source_level bot_level : Std.I32)
    (economic_lower is_raid : Bool) :
    voluntary_hunt_band_ok source_level bot_level economic_lower is_raid ⦃ b =>
      (is_raid = true → b = true) ∧
      ((source_level.val ≤ 0 ∨ bot_level.val ≤ 0) → b = true) ∧
      ((is_raid = false ∧ 0 < source_level.val ∧ 0 < bot_level.val) →
        (b = true ↔ source_level.val - bot_level.val ≥ (if economic_lower then (-15 : Int) else -7))) ⦄ := by
  cases economic_lower <;> unfold voluntary_hunt_band_ok <;> step*

/-- Theorem 4 (`voluntary_hunt_band_ok` superset): Anything admitted under ordinary hunt band
    is also admitted under economic lower hunt band. -/
theorem voluntary_hunt_band_economic_superset (source_level bot_level : Std.I32) (is_raid : Bool) :
    (do
      let b_ord ← voluntary_hunt_band_ok source_level bot_level false is_raid
      let b_econ ← voluntary_hunt_band_ok source_level bot_level true is_raid
      ok (b_ord, b_econ)) ⦃ p => p.1 = true → p.2 = true ⦄ := by
  step*

/-- Theorem 5 (`solo_safe_level_ok`): Total panic-free evaluation; raids and hard-party states
    always return `false`, otherwise exact comparison `target_level ≤ solo_bound`. -/
@[step]
theorem solo_safe_level_ok_spec (target_level solo_bound : Std.I32)
    (hard_party is_raid : Bool) :
    solo_safe_level_ok target_level solo_bound hard_party is_raid ⦃ b =>
      ((is_raid = true ∨ hard_party = true) → b = false) ∧
      ((is_raid = false ∧ hard_party = false) → (b = true ↔ target_level.val ≤ solo_bound.val)) ⦄ := by
  unfold solo_safe_level_ok
  split_ifs <;> simp <;> scalar_tac

/-- Theorem 6 (`max_source_level_ok`): Total panic-free evaluation; uncapped searches and raid
    sources are always admitted, otherwise exact comparison `target_level ≤ max_source_level`. -/
@[step]
theorem max_source_level_ok_spec (target_level max_source_level : Std.I32)
    (has_cap is_raid : Bool) :
    max_source_level_ok target_level max_source_level has_cap is_raid ⦃ b =>
      ((has_cap = false ∨ is_raid = true) → b = true) ∧
      ((has_cap = true ∧ is_raid = false) → (b = true ↔ target_level.val ≤ max_source_level.val)) ⦄ := by
  unfold max_source_level_ok
  split_ifs <;> simp <;> scalar_tac

/-- Theorem 7 (`spot_suitable_density_ok`): Total panic-free evaluation across all `U32` inputs
    (proving `eligible * 4` never overflows `U64`), matching `eligible ≥ max(1, min_density)`
    and `4 * eligible ≥ max(1, total_density)`. -/
@[step]
theorem spot_suitable_density_ok_spec (eligible_density total_density min_density : Std.U32) :
    spot_suitable_density_ok eligible_density total_density min_density ⦃ b =>
      b = true ↔
        eligible_density.val ≥ max 1 min_density.val ∧
        eligible_density.val * 4 ≥ max 1 total_density.val ⦄ := by
  unfold spot_suitable_density_ok
  split_ifs <;> simp only [bind_ok, lift] <;> step* <;> scalar_tac

/-- Theorem 8 (`spot_habit_fnv_step` & `mulberry_mix`): Total panic-free evaluation of the
    `TendencyRoll` FNV-1a step and Mulberry32 finalizer across all `U32` inputs. -/
@[step]
theorem spot_habit_fnv_step_total (h unit : Std.U32) :
    spot_habit_fnv_step h unit ⦃ _ => True ⦄ := by
  unfold spot_habit_fnv_step
  step*

@[step]
theorem mulberry_mix_total (h : Std.U32) :
    mulberry_mix h ⦃ _ => True ⦄ := by
  unfold mulberry_mix
  step*

end PlannerLean.Proofs
