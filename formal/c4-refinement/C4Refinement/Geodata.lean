import Aeneas
import C4Spec
import GeodataLean.L2GeodataVerified
import GeodataLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Geodata

/-! ## Geodata Impl=Spec bridge

The extracted `l2_geodata_verified` primitives refine the clean-room
`C4Spec.WorldRules` geodata model: block/cell indexing for all `u32` inputs,
the exact 12-bit Z and NSWE decoders for all `u16` cell words, the step rule
for the four C4 exit bits (E=1, W=2, S=4, N=8), the LOS clearance and the
vertical A* heuristic. -/

theorem localX_toNat (x : Std.U32) :
    (C4Spec.WorldRules.localX x.val).toNat = x.val % 32768 := by
  unfold C4Spec.WorldRules.localX
  change ((x.val : Int) % (32768 : Int)).toNat = x.val % 32768
  rw [Int.toNat_emod (by omega) (by decide : (0 : Int) ≤ 32768)]
  simp [Int.toNat_natCast]

theorem localY_toNat (x : Std.U32) :
    (C4Spec.WorldRules.localY x.val).toNat = x.val % 32768 := by
  unfold C4Spec.WorldRules.localY
  change ((x.val : Int) % (32768 : Int)).toNat = x.val % 32768
  rw [Int.toNat_emod (by omega) (by decide : (0 : Int) ≤ 32768)]
  simp [Int.toNat_natCast]

theorem mod_32768_div_128_mod_256 (x : Nat) :
    (x % 32768) / 128 % 256 = x / 128 % 256 := by
  have h32768 : (32768 : Nat) = 128 * 256 := by decide
  rw [h32768, Nat.mod_mul_right_div_self]
  exact Nat.mod_mod _ _

theorem mod_32768_div_16_mod_8 (x : Nat) :
    (x % 32768) / 16 % 8 = x / 16 % 8 := by
  have h32768 : (32768 : Nat) = 16 * 2048 := by decide
  rw [h32768, Nat.mod_mul_right_div_self]
  omega

theorem nat_bne_eq_decide_ne (a b : Nat) : (a != b) = decide (a ≠ b) := by
  by_cases h : a = b
  · subst h
    have : (a != a) = false := by
      cases hh : (a != a) with
      | false => rfl
      | true => exact absurd rfl (bne_iff_ne.mp hh)
    rw [this]; simp
  · have : (a != b) = true := bne_iff_ne.mpr h
    rw [this]; simp [h]

theorem hasExitBit_eq_bitwise (nswe : Nat) {bit : Nat}
    (h : bit = 1 ∨ bit = 2 ∨ bit = 4 ∨ bit = 8) :
    C4Spec.WorldRules.hasExitBit nswe bit = decide ((nswe &&& bit) ≠ 0) := by
  have hb_le : bit ≤ 8 := by rcases h with rfl | rfl | rfl | rfl <;> decide
  have hbit : bit < 16 := by omega
  have hand : (nswe &&& bit) = (nswe % 16) &&& bit := by
    have hmod : (nswe &&& bit) % 16 = (nswe % 16) &&& (bit % 16) := by
      have := Nat.and_mod_two_pow (a := nswe) (b := bit) (n := 4)
      simpa using this
    rw [Nat.mod_eq_of_lt hbit] at hmod
    have hle : nswe &&& bit ≤ 15 := by
      have := Nat.and_le_right (n := nswe) (m := bit); omega
    rw [← hmod, Nat.mod_eq_of_lt (by omega)]
  have hmod2 : (nswe / bit) % 2 = ((nswe % 16) / bit) % 2 := by
    rcases h with rfl | rfl | rfl | rfl <;> omega
  have hfin : ∀ r : Fin 16, C4Spec.WorldRules.hasExitBit r.val bit = decide ((r.val &&& bit) ≠ 0) := by
    rcases h with rfl | rfl | rfl | rfl <;> decide
  unfold C4Spec.WorldRules.hasExitBit
  rw [hmod2, hand]
  exact hfin ⟨nswe % 16, Nat.mod_lt _ (by decide)⟩

theorem block_index_in_region_wp (lx ly : Std.U32) :
    l2_geodata_verified.block_index_in_region lx ly ⦃ r =>
      r.val = C4Spec.WorldRules.blockIndex lx.val ly.val ⦄ := by
  unfold l2_geodata_verified.block_index_in_region C4Spec.WorldRules.blockIndex
  step*
  rw [localX_toNat lx, localY_toNat ly]
  rw [mod_32768_div_128_mod_256, mod_32768_div_128_mod_256]
  omega

theorem block_index_in_region_refines (lx ly : Std.U32) :
    ∀ r, l2_geodata_verified.block_index_in_region lx ly = ok r →
      r.val = C4Spec.WorldRules.blockIndex lx.val ly.val := by
  intro r hr
  have h := block_index_in_region_wp lx ly
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem cell_in_block_wp (lx ly : Std.U32) :
    l2_geodata_verified.cell_in_block lx ly ⦃ r =>
      r.val = C4Spec.WorldRules.cellInBlock lx.val ly.val ⦄ := by
  unfold l2_geodata_verified.cell_in_block C4Spec.WorldRules.cellInBlock
  step*
  rw [localX_toNat lx, localY_toNat ly]
  rw [mod_32768_div_16_mod_8, mod_32768_div_16_mod_8]
  omega

theorem cell_in_block_refines (lx ly : Std.U32) :
    ∀ r, l2_geodata_verified.cell_in_block lx ly = ok r →
      r.val = C4Spec.WorldRules.cellInBlock lx.val ly.val := by
  intro r hr
  have h := cell_in_block_wp lx ly
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem see_over_clear_refines (cur ref : Std.I32) :
    ∀ r, l2_geodata_verified.see_over_clear cur ref = ok r →
      r = C4Spec.WorldRules.seeOverClear cur.val ref.val := by
  intro r hr
  have s := GeodataLean.Proofs.see_over_clear_spec cur ref
  rw [hr] at s
  simp only [WP.spec_ok] at s
  cases r with
  | false =>
      have hnp : ¬ (cur.val - ref.val ≤ 64) := by simpa using s
      simp [C4Spec.WorldRules.seeOverClear, hnp]
  | true =>
      have hp : cur.val - ref.val ≤ 64 := by simpa using s
      simp [C4Spec.WorldRules.seeOverClear, hp]

theorem decode_cell_nswe_wp (raw : Std.U16) :
    l2_geodata_verified.decode_cell_nswe raw ⦃ r =>
      r.val = C4Spec.WorldRules.decodeCellNswe raw.val ⦄ := by
  unfold l2_geodata_verified.decode_cell_nswe C4Spec.WorldRules.decodeCellNswe
  step*

theorem decode_cell_nswe_refines (raw : Std.U16) :
    ∀ r, l2_geodata_verified.decode_cell_nswe raw = ok r →
      r.val = C4Spec.WorldRules.decodeCellNswe raw.val := by
  intro r hr
  have h := decode_cell_nswe_wp raw
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem decode_cell_z_wp (raw : Std.U16) :
    l2_geodata_verified.decode_cell_z raw ⦃ r =>
      r.val = C4Spec.WorldRules.decodeCellZ raw.val ⦄ := by
  unfold l2_geodata_verified.decode_cell_z C4Spec.WorldRules.decodeCellZ C4Spec.WorldRules.signExtend12
  step as ⟨ i, hi0 ⟩
  step as ⟨ i1, hi1 ⟩
  step as ⟨ hi, hhi ⟩
  have hraw_lt : raw.val < 65536 := by
    have h := UScalar.hBounds raw
    simpa using h
  have hraw_mod : raw.val % 65536 = raw.val := Nat.mod_eq_of_lt hraw_lt
  have hi_val : i.val = raw.val := by
    rw [hi0, UScalar.cast_val_eq]
    rw [show (2 : Nat) ^ UScalarTy.U32.numBits = 4294967296 by decide]
    exact Nat.mod_eq_of_lt (by omega)
  have hhi_val : hi.val = raw.val / 16 * 8 := by
    rw [hhi, hi1, hi_val]
  have hmax : IScalar.max IScalarTy.I32 = 2147483647 := IScalar.max_I32_eq
  have hbound : hi.val ≤ IScalar.max IScalarTy.I32 := by rw [hmax]; omega
  have hcast : (UScalar.hcast IScalarTy.I32 hi).val = (hi.val : Int) := by
    have h := UScalar.hcast_inBounds_spec IScalarTy.I32 hi (by omega)
    simpa [lift] using h
  split
  · rename_i hge
    have hge' : 16384 ≤ hi.val := by simpa [UScalar.le_equiv] using hge
    have h2048 : 2048 ≤ raw.val % 65536 / 16 := by rw [hraw_mod]; omega
    simp only [if_pos h2048]
    step*
  · rename_i hge
    have hlt : hi.val < 16384 := by
      have h' : ¬ (16384 ≤ hi.val) := by simpa [UScalar.le_equiv] using hge
      omega
    have hnot : ¬ 2048 ≤ raw.val % 65536 / 16 := by rw [hraw_mod]; omega
    simp only [if_neg hnot]
    simp only [WP.spec_ok]
    rw [hcast, hraw_mod]
    omega

theorem decode_cell_z_refines (raw : Std.U16) :
    ∀ r, l2_geodata_verified.decode_cell_z raw = ok r →
      r.val = C4Spec.WorldRules.decodeCellZ raw.val := by
  intro r hr
  have h := decode_cell_z_wp raw
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem cell_step_allowed_refines (from_nswe exit_bit to_nswe : Std.U8)
    (from_z to_z : Std.I32)
    (hexit : exit_bit.val = 1 ∨ exit_bit.val = 2 ∨ exit_bit.val = 4 ∨ exit_bit.val = 8) :
    ∀ r, l2_geodata_verified.cell_step_allowed from_nswe exit_bit to_nswe from_z to_z = ok r →
      r = C4Spec.WorldRules.cellStepAllowed from_nswe.val to_nswe.val exit_bit.val
        from_z.val to_z.val := by
  intro r hr
  have s := GeodataLean.Proofs.cell_step_allowed_spec from_nswe exit_bit to_nswe from_z to_z
  rw [hr] at s
  simp only [WP.spec_ok] at s
  have hA : ((from_nswe &&& exit_bit) ≠ 0#u8) ↔ (from_nswe.val &&& exit_bit.val) ≠ 0 := by
    constructor
    · intro h hv
      apply h
      apply UScalar.eq_of_val_eq
      simp [UScalar.val_and, hv]
    · intro h hv
      apply h
      have := congrArg UScalar.val hv
      simpa [UScalar.val_and] using this
  have hB : (to_nswe ≠ 0#u8) ↔ to_nswe.val ≠ 0 := by
    simp [Ne, UScalar.eq_equiv]
  have hs : r = true ↔
      ((from_nswe.val &&& exit_bit.val) ≠ 0 ∧ to_nswe.val ≠ 0 ∧ to_z.val - from_z.val ≤ 64) :=
    by simpa [hA, hB] using s
  unfold C4Spec.WorldRules.cellStepAllowed
  rw [hasExitBit_eq_bitwise from_nswe.val hexit]
  have hR : (decide ((from_nswe.val &&& exit_bit.val) ≠ 0) && (to_nswe.val != 0) &&
      decide (to_z.val - from_z.val ≤ 64)) =
      decide ((from_nswe.val &&& exit_bit.val) ≠ 0 ∧ to_nswe.val ≠ 0 ∧
        to_z.val - from_z.val ≤ 64) := by
    rw [nat_bne_eq_decide_ne, Bool.and_assoc]
    simp [Bool.and_eq_true, decide_eq_true_eq]
  rw [hR]
  cases r <;> simp_all [hs]

theorem natCast_ediv_mul_eq (D : Int) (hD : 0 ≤ D) :
    (((D.natAbs + 63) / 64) * 16 : Int) = ((D + 63) / 64) * 16 := by
  change ((((D.natAbs + 63) / 64) * 16 : Nat) : Int) = ((D + 63) / 64) * 16
  rw [Int.natCast_mul, Int.natCast_ediv, Int.natCast_add, Int.natAbs_of_nonneg hD]
  norm_num

theorem vertical_heuristic_units_refines (cz end_z : Std.I32) :
    ∀ r, l2_geodata_verified.vertical_heuristic_units cz end_z = ok r →
      r.val = C4Spec.WorldRules.verticalHeuristic cz.val end_z.val := by
  intro r hr
  have s := GeodataLean.Proofs.vertical_heuristic_units_spec cz end_z
  rw [hr] at s
  simp only [WP.spec_ok] at s
  obtain ⟨hmod, hzero, hle, hgt⟩ := s
  unfold C4Spec.WorldRules.verticalHeuristic
  by_cases h : cz.val ≤ end_z.val
  · have h1 := hle h
    have hD : 0 ≤ (end_z.val - cz.val : Int) := by omega
    have hDnat : (end_z.val - cz.val : Int).natAbs = (end_z.val - cz.val : Int).toNat := by
      have h1 := Int.natAbs_of_nonneg hD
      have h2 := Int.toNat_of_nonneg hD
      omega
    rw [hDnat]
    have hcast : (((end_z.val - cz.val : Int).toNat + 63) / 64 * 16 : Int) =
        (end_z.val - cz.val + 63) / 64 * 16 := by
      have := natCast_ediv_mul_eq (end_z.val - cz.val) hD
      rw [show (end_z.val - cz.val : Int).natAbs = (end_z.val - cz.val : Int).toNat from hDnat] at this
      exact this
    rw [← hcast] at h1
    exact_mod_cast h1
  · have h1 := hgt (by omega)
    have hD : 0 ≤ (cz.val - end_z.val : Int) := by omega
    have hnat : Int.natAbs (end_z.val - cz.val) = (cz.val - end_z.val).toNat := by
      have heq : end_z.val - cz.val = -(cz.val - end_z.val) := by omega
      rw [heq, Int.natAbs_neg]
      have h1 := Int.natAbs_of_nonneg hD
      have h2 := Int.toNat_of_nonneg hD
      omega
    rw [hnat]
    have hcast : (((cz.val - end_z.val : Int).toNat + 63) / 64 * 16 : Int) =
        (cz.val - end_z.val + 63) / 64 * 16 := by
      have hDnat : (cz.val - end_z.val : Int).natAbs = (cz.val - end_z.val : Int).toNat := by
        have h1 := Int.natAbs_of_nonneg hD
        have h2 := Int.toNat_of_nonneg hD
        omega
      have := natCast_ediv_mul_eq (cz.val - end_z.val) hD
      rw [hDnat] at this
      exact this
    rw [← hcast] at h1
    exact_mod_cast h1

theorem vertical_heuristic_symmetric_refines (a b : Std.I32) :
    ∀ p, (do
      let h1 ← l2_geodata_verified.vertical_heuristic_units a b
      let h2 ← l2_geodata_verified.vertical_heuristic_units b a
      ok (h1, h2)) = ok p → p.1 = p.2 := by
  intro p hp
  have s := GeodataLean.Proofs.vertical_heuristic_symmetric a b
  rw [hp] at s
  simp only [WP.spec_ok] at s
  exact s

/-! ### LOS clearance decision branch

The extracted `see_over_clear` kernel is the vertical clearance primitive of
the `C4Spec.Geodata` LOS decision model (`losSeeOver`); the near-2D branch
of `losDecision` applies it after the runtime endpoint swap (target Z higher
first), so under the post-swap invariant `ref.val ≤ cur.val` the decision
branch equals the kernel verdict. Full major-axis LOS sampling, barriers and
the walk loop remain runtime obligations. -/

theorem seeOverClear_eq_losSeeOver (cur ref : Int) :
    C4Spec.WorldRules.seeOverClear cur ref = C4Spec.Geodata.losSeeOver cur ref := rfl

theorem see_over_clear_refines_losSeeOver (cur ref : Std.I32) :
    ∀ r, l2_geodata_verified.see_over_clear cur ref = ok r →
      r = C4Spec.Geodata.losSeeOver cur.val ref.val := by
  intro r hr
  have h := see_over_clear_refines cur ref r hr
  rwa [seeOverClear_eq_losSeeOver] at h

theorem see_over_clear_refines_losDecision_near2d
    (cur ref : Std.I32) (r : Bool)
    (hr : l2_geodata_verified.see_over_clear cur ref = ok r)
    (sb gb cs ce sc n2 bd sch w : Bool)
    (hsb : sb = false) (hgb : gb = false) (hcs : cs = false) (hce : ce = false)
    (hsc : sc = false) (hn2 : n2 = true) (hbd : bd = true)
    (hle : ref.val ≤ cur.val) :
    C4Spec.Geodata.losDecision sb gb cs ce sc n2 bd sch cur.val ref.val w = r := by
  have hk : r = C4Spec.Geodata.losSeeOver cur.val ref.val :=
    see_over_clear_refines_losSeeOver cur ref r hr
  subst hsb; subst hgb; subst hcs; subst hce; subst hsc; subst hn2; subst hbd
  unfold C4Spec.Geodata.losDecision
  simp only [Bool.false_eq_true, Bool.or_false, if_false, if_true, Bool.true_and, Bool.and_true]
  rw [hk]
  unfold C4Spec.Geodata.losSeeOver
  have hnonneg : 0 ≤ cur.val - ref.val := by omega
  apply decide_eq_decide.mpr
  omega

end C4Refinement.Geodata