import Aeneas
import StatLean.L2StatVerified

open Aeneas Aeneas.Std Result l2_stat_verified

namespace StatLean.Proofs

/-- Theorem 1 (`clamp_effective_base_stat`): Always returns `≥ 1` and preserves values `≥ 1`. -/
@[step]
theorem clamp_effective_base_stat_spec (raw : Std.I64) :
    clamp_effective_base_stat raw ⦃ r =>
      1 ≤ r.val ∧ (1 ≤ raw.val → (r.val : Int) = raw.val) ⦄ := by
  unfold clamp_effective_base_stat
  split_ifs <;> step*; scalar_tac

/-- Theorem 2 (`clamp_vital_index`): For any non-empty table (`1 ≤ table_len`), returns an in-bounds index `< table_len` (panic-freedom). -/
@[step]
theorem clamp_vital_index_spec (level : Std.I64) (table_len : Std.U64)
    (hne : 1 ≤ table_len.val) :
    clamp_vital_index level table_len ⦃ idx =>
      idx.val < table_len.val ⦄ := by
  unfold clamp_vital_index
  split_ifs
  · scalar_tac
  · simp only [bind_ok]; split_ifs <;> (simp only [bind_ok]; step*)
  · simp only [bind_ok]; split_ifs
    · simp only [bind_ok]; step*
    · simp only [bind_ok]; step*; scalar_tac

/-- Theorem 3 (`clamp_magic_crit_permille`): Always bounded in `[0, 300]`. -/
@[step]
theorem clamp_magic_crit_permille_spec (raw : Std.I64) :
    clamp_magic_crit_permille raw ⦃ r =>
      r.val ≤ 300 ⦄ := by
  unfold clamp_magic_crit_permille MAX_MAGIC_CRIT_PERMILLE
  split_ifs <;> step*

/-- Theorem 4 (`clamp_positive_stat`): Always returns `≥ 1` and preserves values `≥ 1`. -/
@[step]
theorem clamp_positive_stat_spec (raw : Std.I64) :
    clamp_positive_stat raw ⦃ r =>
      1 ≤ r.val ∧ (1 ≤ raw.val → (r.val : Int) = raw.val) ⦄ := by
  unfold clamp_positive_stat
  split_ifs <;> step*; scalar_tac

/-- Theorem 5 (`clamp_nonneg_stat`): Returns `0` for non-positive values and preserves non-negative values. -/
@[step]
theorem clamp_nonneg_stat_spec (raw : Std.I64) :
    clamp_nonneg_stat raw ⦃ r =>
      (raw.val ≤ 0 → r.val = 0) ∧ (0 ≤ raw.val → (r.val : Int) = raw.val) ⦄ := by
  unfold clamp_nonneg_stat
  split_ifs <;> step*; scalar_tac

/-- Theorem 6 (`requirements_bitmask_holds` unconditional): Zero requirement flags always pass. -/
@[step]
theorem requirements_bitmask_unconditional
    (req_weapon req_armor_all req_armor_any excl_armor req_set excl_set
     gear_weapon gear_armor gear_set : Std.U32) (gear_shield : Bool) :
    requirements_bitmask_holds 0#u32 req_weapon req_armor_all req_armor_any excl_armor
      req_set excl_set gear_weapon gear_armor gear_set gear_shield ⦃ b =>
      b = true ⦄ := by
  unfold requirements_bitmask_holds
  simp

/-- Theorem 7 (`requirements_bitmask_holds` shield necessity): When `REQ_FLAG_SHIELD` is set and no shield is worn, returns `false`. -/
@[step]
theorem requirements_bitmask_shield_required
    (req_flags req_weapon req_armor_all req_armor_any excl_armor req_set excl_set
     gear_weapon gear_armor gear_set : Std.U32)
    (hshield : (req_flags &&& REQ_FLAG_SHIELD) ≠ 0#u32) :
    requirements_bitmask_holds req_flags req_weapon req_armor_all req_armor_any excl_armor
      req_set excl_set gear_weapon gear_armor gear_set false ⦃ b =>
      b = false ⦄ := by
  unfold requirements_bitmask_holds
  have hnz : req_flags ≠ 0#u32 := by
    intro h0
    subst h0
    apply hshield
    simp [REQ_FLAG_SHIELD]
  have hstep : ∀ (x : Result Bool) (f : Bool → Result Bool),
      (∃ b, x = ok b) → (∀ b, f b ⦃ r => r = false ⦄) → (do let v ← x; f v) ⦃ r => r = false ⦄ := by
    rintro x f ⟨b, rfl⟩ hf
    simp [hf b]
  simp only [hnz, ↓reduceIte, lift, bind_ok]
  apply hstep; · (split_ifs <;> exact ⟨_, rfl⟩)
  intro w_ok
  apply hstep; · (split_ifs <;> exact ⟨_, rfl⟩)
  intro a_all_ok
  apply hstep; · (split_ifs <;> exact ⟨_, rfl⟩)
  intro a_any_ok
  apply hstep; · (split_ifs <;> exact ⟨_, rfl⟩)
  intro a_excl_ok
  apply hstep; · (split_ifs <;> exact ⟨_, rfl⟩)
  intro s_ok
  apply hstep; · (split_ifs <;> exact ⟨_, rfl⟩)
  intro s_excl_ok
  simp only [hshield, ↓reduceIte, bind_ok, Bool.and_false]
  simp

end StatLean.Proofs
