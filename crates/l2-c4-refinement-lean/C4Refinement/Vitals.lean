import Aeneas
import C4Spec
import StatLean.L2StatVerified

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Vitals

/-! ## Class-vital table index Impl=Spec bridge

Refines the extracted `l2_stat_verified.clamp_vital_index` kernel to
`C4Spec.Stats.vitalIndex`: for every `i64` level and `u64` table length the
result is the exact 0-based class-vital row index
`if tableLen = 0 then 0 else min tableLen (max 1 level) - 1`.

* `clamp_vital_index_wp` / `clamp_vital_index_refines`: full equality for all
  `i64`/`u64` inputs. `level.val.toNat` maps negative levels to 0, matching the
  spec's `max 1 level` clamp (both yield row 0); the zero-length table branch
  returns 0.
* `clamp_vital_index_lt`: for a non-empty table the extracted index is strictly
  in bounds, matching `C4Spec.Proofs.Stats.vitalIndex_lt`.

The max-HP/MP/CP and max-load composition formulas and the class-vital table
data remain parameter/runtime-pinned; this bridge covers the only extracted
kernel listed for `stats.vitals_and_load`. -/

theorem i64_hcast_u64_val_eq (level : Std.I64) (h : 0 ≤ level.val) :
    (IScalar.hcast UScalarTy.U64 level).val = level.val.toNat := by
  have hb : 0 ≤ level.val ∧ level.val ≤ UScalar.max UScalarTy.U64 := by
    constructor <;> scalar_tac
  have hcast := IScalar.hcast_inBounds_spec UScalarTy.U64 level hb
  simp only [lift, WP.spec_ok] at hcast
  have h1 : ((IScalar.hcast UScalarTy.U64 level).val : Int) = level.val := hcast
  have h2 : ((IScalar.hcast UScalarTy.U64 level).val : Int) = (level.val.toNat : Int) := by
    rw [h1, Int.toNat_of_nonneg h]
  exact_mod_cast h2

theorem clamp_vital_index_wp (level : Std.I64) (table_len : Std.U64) :
    l2_stat_verified.clamp_vital_index level table_len ⦃ r =>
      r.val = C4Spec.Stats.vitalIndex level.val.toNat table_len.val ⦄ := by
  unfold l2_stat_verified.clamp_vital_index C4Spec.Stats.vitalIndex
  by_cases ht : table_len = 0#u64
  · have htv : table_len.val = 0 := by simpa using congrArg UScalar.val ht
    rw [if_pos ht]
    simp [htv, WP.spec_ok]
  · have htv : table_len.val ≠ 0 := by
      intro h0; apply ht; apply UScalar.eq_of_val_eq; simpa using h0
    rw [if_neg ht, if_neg htv]
    by_cases h1 : level < 1#i64
    · rw [if_pos h1]
      simp only [bind_ok]
      have h1v : level.val.toNat = 0 := by
        have : level.val < 1 := (IScalar.lt_equiv level 1#i64).mp (by simpa using h1)
        omega
      rw [h1v]
      have hpos : 1 ≤ table_len.val := by omega
      have hnot : ¬ ((1#u64) > table_len) := by
        intro hh
        rw [gt_iff_lt, UScalar.lt_equiv] at hh
        have hlv : (1#u64).val = 1 := by decide
        omega
      rw [if_neg hnot]
      simp only [bind_ok]
      have hmin : min table_len.val (max 1 0) = 1 := by omega
      rw [hmin]
      step*
    · rw [if_neg h1]
      simp only [bind_ok]
      have hge : 1 ≤ level.val := by
        have : ¬ level.val < 1 := by
          intro hx; apply h1; exact (IScalar.lt_equiv level 1#i64).mpr (by simpa using hx)
        omega
      have hcast := i64_hcast_u64_val_eq level (by omega)
      have hlev : 1 ≤ level.val.toNat := by omega
      by_cases hgt : IScalar.hcast UScalarTy.U64 level > table_len
      · rw [if_pos hgt]
        simp only [bind_ok]
        have hgt' : table_len.val < level.val.toNat := by
          rw [gt_iff_lt, UScalar.lt_equiv] at hgt
          rw [hcast] at hgt
          exact hgt
        have hmin : min table_len.val (max 1 level.val.toNat) = table_len.val := by
          apply min_eq_left; omega
        rw [hmin]
        step*
      · have hgt' : ¬ (table_len < IScalar.hcast UScalarTy.U64 level) := by
          intro h; exact hgt h
        rw [if_neg hgt']
        simp only [bind_ok]
        have hle : table_len.val ≥ (IScalar.hcast UScalarTy.U64 level).val := by
          have hnot_lt : ¬ table_len.val < (IScalar.hcast UScalarTy.U64 level).val := by
            intro h; exact hgt' ((UScalar.lt_equiv table_len _).mpr h)
          omega
        have hmin : min table_len.val (max 1 level.val.toNat) = level.val.toNat := by
          rw [← hcast]; omega
        rw [hmin]
        have hx : 1 ≤ (IScalar.hcast UScalarTy.U64 level).val := by rw [hcast]; omega
        have hone : (1#u64).val = 1 := by decide
        step*

theorem clamp_vital_index_refines (level : Std.I64) (table_len : Std.U64) :
    ∀ r, l2_stat_verified.clamp_vital_index level table_len = ok r →
      r.val = C4Spec.Stats.vitalIndex level.val.toNat table_len.val := by
  intro r hr
  have h := clamp_vital_index_wp level table_len
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem clamp_vital_index_lt (level : Std.I64) (table_len : Std.U64)
    (hne : 0 < table_len.val) :
    ∀ r, l2_stat_verified.clamp_vital_index level table_len = ok r →
      r.val < table_len.val := by
  intro r hr
  rw [clamp_vital_index_refines level table_len r hr]
  exact C4Spec.Proofs.Stats.vitalIndex_lt _ _ hne

end C4Refinement.Vitals