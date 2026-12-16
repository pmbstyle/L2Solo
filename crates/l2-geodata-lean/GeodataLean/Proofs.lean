import Aeneas
import GeodataLean.L2GeodataVerified

open Aeneas Aeneas.Std Result l2_geodata_verified

namespace GeodataLean.Proofs

/-- Theorem 1 (`decode_cell_z`): Total panic-free L2J signed 15-bit Z decoding;
    output is always in `[-16384, 16376]` and aligned to an 8-unit multiple. -/
@[step]
theorem decode_cell_z_spec (raw : Std.U16) :
    decode_cell_z raw ⦃ z =>
      (-16384 : Int) ≤ z.val ∧ z.val ≤ 16376 ∧ z.val % 8 = 0 ⦄ := by
  unfold decode_cell_z
  step as ⟨ i, hi0 ⟩
  step as ⟨ i1, hi1 ⟩
  step as ⟨ hi, hhi ⟩
  have hcast : (UScalar.hcast IScalarTy.I32 hi).val = (hi.val : Int) := by
    have h := UScalar.hcast_inBounds_spec IScalarTy.I32 hi (by scalar_tac)
    simpa [lift] using h
  split_ifs
  · step as ⟨ i2, hi2 ⟩
    have hi2_val : i2.val = (hi.val : Int) := by rw [hi2]; exact hcast
    step as ⟨ z, hz ⟩
    scalar_tac
  · simp only [WP.spec_ok, hcast]
    scalar_tac

/-- Theorem 2 (`decode_cell_nswe`): Total panic-free 4-bit NSWE decoding;
    output is strictly bounded in `[0, 15]`. -/
@[step]
theorem decode_cell_nswe_spec (raw : Std.U16) :
    decode_cell_nswe raw ⦃ nswe => nswe.val ≤ 15 ⦄ := by
  unfold decode_cell_nswe
  step*

/-- Theorem 3 (`cell_step_allowed`): Total overflow-free C4 step-rule verdict across
    the entire `I32` elevation range; matches `(from_nswe & exit) ≠ 0 ∧ to_nswe ≠ 0 ∧ to_z - from_z ≤ 64`. -/
@[step]
theorem cell_step_allowed_spec
    (from_nswe exit_bit to_nswe : Std.U8) (from_z to_z : Std.I32) :
    cell_step_allowed from_nswe exit_bit to_nswe from_z to_z ⦃ ok =>
      (ok = true ↔
        ((from_nswe &&& exit_bit) ≠ 0#u8 ∧ to_nswe ≠ 0#u8 ∧ to_z.val - from_z.val ≤ 64)) ⦄ := by
  unfold cell_step_allowed MAX_LAYER_STEP
  step*
  simp_all

/-- Theorem 4 (`cell_step_allowed` safety corollary): A completely blocked destination
    (`to_nswe = 0`) or a climb strictly above `MAX_LAYER_STEP = 64` is always rejected.
    (Downward free-fall acceptance when NSWE flags open follows from Theorem 3.) -/
theorem cell_step_closed_or_steep_rejected
    (from_nswe exit_bit to_nswe : Std.U8) (from_z to_z : Std.I32)
    (h : to_nswe = 0#u8 ∨ to_z.val - from_z.val > 64) :
    cell_step_allowed from_nswe exit_bit to_nswe from_z to_z ⦃ ok => ok = false ⦄ := by
  step*

/-- Theorem 5 (`block_index_in_region`): Total panic-free L2J region block index;
    output is strictly `< 65536` (`256 * 256`) for every `U32` input pair. -/
@[step]
theorem block_index_in_region_spec (local_x local_y : Std.U32) :
    block_index_in_region local_x local_y ⦃ idx => idx.val < 65536 ⦄ := by
  unfold block_index_in_region
  step*

/-- Theorem 6 (`cell_in_block`): Total panic-free L2J cell-in-block index;
    output is strictly `< 64` (`8 * 8`) for every `U32` input pair. -/
@[step]
theorem cell_in_block_spec (local_x local_y : Std.U32) :
    cell_in_block local_x local_y ⦃ cid => cid.val < 64 ⦄ := by
  unfold cell_in_block
  step*

/-- Theorem 7 (`vertical_heuristic_units`): Total overflow-free vertical A* heuristic;
    equals `0` at goal (`cz = end_z`), always a multiple of 16, and exact ceiling steps. -/
@[step]
theorem vertical_heuristic_units_spec (cz end_z : Std.I32) :
    vertical_heuristic_units cz end_z ⦃ h =>
      h.val % 16 = 0 ∧
      (cz = end_z → h.val = 0) ∧
      (cz.val ≤ end_z.val → (h.val : Int) = ((end_z.val - cz.val + 63) / 64) * 16) ∧
      (end_z.val < cz.val → (h.val : Int) = ((cz.val - end_z.val + 63) / 64) * 16) ⦄ := by
  unfold vertical_heuristic_units
  split_ifs
  · step as ⟨ i, hi ⟩
    step as ⟨ i1, hi1 ⟩
    step as ⟨ i2, hi2 ⟩
    have hdiff : ((IScalar.hcast UScalarTy.U64 i2).val : Int) = i2.val := by
      have h := IScalar.hcast_inBounds_spec UScalarTy.U64 i2 (by scalar_tac)
      simpa [lift] using h
    step as ⟨ s1, hs1 ⟩
    step as ⟨ steps, hsteps ⟩
    step as ⟨ hres, hhres ⟩
    scalar_tac
  · step as ⟨ i, hi ⟩
    step as ⟨ i1, hi1 ⟩
    step as ⟨ i2, hi2 ⟩
    have hdiff : ((IScalar.hcast UScalarTy.U64 i2).val : Int) = i2.val := by
      have h := IScalar.hcast_inBounds_spec UScalarTy.U64 i2 (by scalar_tac)
      simpa [lift] using h
    step as ⟨ s1, hs1 ⟩
    step as ⟨ steps, hsteps ⟩
    step as ⟨ hres, hhres ⟩
    scalar_tac

/-- Theorem 8 (`vertical_heuristic_units` symmetry): Distance estimate from `a` to `b`
    equals distance estimate from `b` to `a` for all `I32` elevations. -/
theorem vertical_heuristic_symmetric (a b : Std.I32) :
    (do
      let h1 ← vertical_heuristic_units a b
      let h2 ← vertical_heuristic_units b a
      ok (h1, h2)) ⦃ p => p.1 = p.2 ⦄ := by
  step*

/-- Theorem 9 (`see_over_clear`): Total overflow-free line-of-sight vertical clearance
    across all `I32`; returns `true` iff `cur_z - ref_z ≤ 64`. -/
@[step]
theorem see_over_clear_spec (cur_z ref_z : Std.I32) :
    see_over_clear cur_z ref_z ⦃ ok => (ok = true ↔ cur_z.val - ref_z.val ≤ 64) ⦄ := by
  unfold see_over_clear SEE_OVER_HEIGHT
  step*

end GeodataLean.Proofs
