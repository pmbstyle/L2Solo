import Aeneas
import CombatLean.L2CombatVerified

open Aeneas Aeneas.Std Result l2_combat_verified

namespace CombatLean.Proofs

/-- Theorem 1 (`whole_pull`): Always returns `≥ 1` and preserves sizes `≥ 1`. -/
@[step]
theorem whole_pull_spec (size : Std.U64) :
    whole_pull size ⦃ r =>
      1 ≤ r.val ∧ (1 ≤ size.val → r.val = size.val) ⦄ := by
  unfold whole_pull
  split_ifs <;> step*

/-- Theorem 2 (`clamp_hit_chance_permille`): Always bounded in `[200, 980]` (`0.2..0.98`). -/
@[step]
theorem clamp_hit_chance_spec (raw : Std.U64) :
    clamp_hit_chance_permille raw ⦃ r =>
      200 ≤ r.val ∧ r.val ≤ 980 ⦄ := by
  unfold clamp_hit_chance_permille HIT_CHANCE_MIN_PERMILLE HIT_CHANCE_MAX_PERMILLE
  split_ifs <;> step*

/-- Theorem 3 (`clamp_magic_success_centipct`): Always bounded in `[100, 9900]` (`1.00%..=99.00%`). -/
@[step]
theorem clamp_magic_success_spec (fail_rate : Std.U64) :
    clamp_magic_success_centipct fail_rate ⦃ r =>
      100 ≤ r.val ∧ r.val ≤ 9900 ⦄ := by
  unfold clamp_magic_success_centipct MAGIC_SUCCESS_MIN_CENTIPCT MAGIC_SUCCESS_MAX_CENTIPCT
  split_ifs <;> step*

/--
Theorem 4 (`melee_reflection_split` conservation & safety):
1. Bow hits redirect nothing (`out_damage = damage`, `reflected = 0`).
2. `out_damage ≤ damage`, `reflected ≤ damage`, and `reflected ≤ max_hp`.
3. `out_damage + reflected ≤ damage` (total reflected + remaining never exceeds original hit).
-/
@[step]
theorem melee_reflection_split_spec (damage percent max_hp : Std.U64) (bow : Bool)
    (hfit : damage.val * percent.val ≤ Std.U64.max) :
    melee_reflection_split damage percent max_hp bow ⦃ r =>
      r.out_damage.val ≤ damage.val ∧
      r.reflected.val ≤ damage.val ∧
      r.reflected.val ≤ max_hp.val ∧
      r.out_damage.val + r.reflected.val ≤ damage.val ∧
      (bow = true → r.out_damage.val = damage.val ∧ r.reflected.val = 0) ⦄ := by
  unfold melee_reflection_split
  split_ifs
  · step*
  · step*
  · step*
  · step*
    split_ifs <;> step* <;> split_ifs <;> step* <;> scalar_tac

/--
Theorem 5 (`owner_hate_cap` tightness & non-exceedance):
1. Never exceeds `pet_damage` (`cap ≤ pet_damage`).
2. When `owner_hit > 0`, `cap` is a tight whole-hit bound (`pet_damage < cap + owner_hit`).
-/
@[step]
theorem owner_hate_cap_spec (pet_damage owner_hit : Std.U64) :
    owner_hate_cap pet_damage owner_hit ⦃ cap =>
      cap.val ≤ pet_damage.val ∧
      (0 < owner_hit.val → pet_damage.val < cap.val + owner_hit.val) ⦄ := by
  unfold owner_hate_cap
  split_ifs with h0
  · step*
  · have hpos : 0 < owner_hit.val := by scalar_tac
    have hdiv := Nat.div_add_mod pet_damage.val owner_hit.val
    have hmod : pet_damage.val % owner_hit.val < owner_hit.val := Nat.mod_lt _ hpos
    have hmul_le : (pet_damage.val / owner_hit.val) * owner_hit.val ≤ pet_damage.val :=
      Nat.div_mul_le_self _ _
    step*
    have hcap : cap.val = (pet_damage.val / owner_hit.val) * owner_hit.val := by scalar_tac
    constructor
    · rw [hcap]; exact hmul_le
    · intro _; rw [hcap]; nlinarith

/--
Theorem 6 (`pack_factor_2000` C4 pull pack bounds):
For any pull `k ≥ 1` (`k ≤ 10^9`) and any `area_share_milli`, `packFactor * 2000`
stays bounded between single-target `(k + 1) * 1000` and full-AoE `2 * k * 1000`.
-/
@[step]
theorem pack_factor_2000_spec (k area_share_milli : Std.U64)
    (hk1 : 1 ≤ k.val) (hk_bound : k.val ≤ 1000000000) :
    pack_factor_2000 k area_share_milli ⦃ r =>
      (k.val + 1) * 1000 ≤ r.val ∧ r.val ≤ 2 * k.val * 1000 ⦄ := by
  unfold pack_factor_2000
  have hmax : 10000000000000 ≤ Std.U64.max := by scalar_tac
  step with whole_pull_spec as ⟨ eff_k, _, heqk ⟩
  have hkeq : eff_k.val = k.val := heqk hk1
  split_ifs with hgt
  · step*
    have : i1.val = 0 := by omega
    constructor <;> nlinarith
  · have hle : area_share_milli.val ≤ 1000 := by scalar_tac
    step*
    · have : i1.val + area_share_milli.val = 1000 := by omega
      nlinarith
    · nlinarith
    · have : i1.val + area_share_milli.val = 1000 := by omega
      nlinarith
    · have : i1.val + area_share_milli.val = 1000 := by omega
      constructor <;> nlinarith

/--
Theorem 7 (`spot_penalty_score` bounded in `[0, 500]` and `[0, 250]` when `!solo_safety`):
-/
@[step]
theorem spot_penalty_score_spec (eff_milli safe_milli : Std.U64) (solo_safety : Bool) :
    spot_penalty_score eff_milli safe_milli solo_safety ⦃ p =>
      p.val ≤ 500 ∧ (solo_safety = false → p.val ≤ 250) ⦄ := by
  unfold spot_penalty_score
  split_ifs <;> step* <;> omega

end CombatLean.Proofs
