import Aeneas
import C4Lean.L2C4RulesVerified

open Aeneas Aeneas.Std Result l2_c4_rules_verified

namespace C4Lean.Proofs

/-! Chronicle 4 rules proofs. Every theorem below is about the Aeneas-extracted
    model `C4Lean.L2C4RulesVerified` (never a hand-written copy of the functions).
    The extracted model has no placeholder proofs and no non-standard axioms. -/

/-! ## Hard stat caps -/

/-- Hard crit-rate cap: always in `[0, 500]`. -/
@[step]
theorem clamp_crit_rate_spec (val : Std.I32) :
    clamp_crit_rate val ⦃ r => 0 ≤ r.val ∧ r.val ≤ 500 ⦄ := by
  unfold clamp_crit_rate MAX_CRIT_RATE
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp
  split_ifs <;> step*

/-- P.Atk speed cap: always in `[1, 1500]`. -/
@[step]
theorem clamp_patk_spd_spec (val : Std.I32) :
    clamp_patk_spd val ⦃ r => 1 ≤ r.val ∧ r.val ≤ 1500 ⦄ := by
  unfold clamp_patk_spd MAX_PATK_SPD
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp
  split_ifs <;> step*

/-- Cast speed cap: always in `[1, 1999]`. -/
@[step]
theorem clamp_cast_spd_spec (val : Std.I32) :
    clamp_cast_spd val ⦃ r => 1 ≤ r.val ∧ r.val ≤ 1999 ⦄ := by
  unfold clamp_cast_spd MAX_CAST_SPD
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp
  split_ifs <;> step*

/-- Run speed cap: always in `[0, 250]`. -/
@[step]
theorem clamp_run_spd_spec (val : Std.I32) :
    clamp_run_spd val ⦃ r => 0 ≤ r.val ∧ r.val ≤ 250 ⦄ := by
  unfold clamp_run_spd MAX_RUN_SPD
  unfold core.cmp.impls.OrdI32.clamp IScalar.clamp
  split_ifs <;> step*

/-! ## Base stat table index -/

/-- Base stat table index: always in `[1, 99]`, clamped at both ends. -/
@[step]
theorem clamp_base_stat_index_spec (stat_val : Std.I32) :
    clamp_base_stat_index stat_val ⦃ idx =>
      1 ≤ idx.val ∧ idx.val ≤ 99 ∧
      (stat_val.val ≤ 1 → idx.val = 1) ∧
      (99 ≤ stat_val.val → idx.val = 99) ∧
      (1 < stat_val.val → stat_val.val < 99 → idx.val = stat_val.val.toNat) ⦄ := by
  unfold clamp_base_stat_index
  split_ifs with h1 h2
  · step*
  · step*
  · step*
    have h := IScalar.hcast_inBounds_spec UScalarTy.Usize stat_val (by constructor <;> scalar_tac)
    simp only [lift, WP.spec_ok] at h
    have hval : (IScalar.hcast UScalarTy.Usize stat_val).val = stat_val.val.toNat := by omega
    rw [hval]
    scalar_tac

/-! ## Death EXP loss brackets -/

/-- Chronicle 4 death EXP loss brackets: exact values at the 19/39 boundaries,
    clan-war/festival quartering, and an upper bound of 1000 bps (10%). -/
@[step]
theorem death_exp_loss_bps_spec (level : Std.U32) (quarter_penalty : Bool) :
    death_exp_loss_bps level quarter_penalty ⦃ bps =>
      bps.val ≤ 1000 ∧
      (level.val ≤ 19 → bps.val = (if quarter_penalty then 250 else 1000)) ∧
      (20 ≤ level.val → level.val ≤ 39 → bps.val = (if quarter_penalty then 175 else 700)) ∧
      (40 ≤ level.val → bps.val = (if quarter_penalty then 100 else 400)) ⦄ := by
  unfold death_exp_loss_bps
  split_ifs <;> step*

/-! ## Death EXP loss interval/rounding model -/

/-- Exact C4 death EXP loss rounding: for all `interval` and `bps`, the helper
    returns `none` exactly when the rate is out of range or the interval is beyond the
    safe `u64` bound; otherwise `loss` is exactly `(2*interval*bps + 10000) / 20000`
    (which equals `floor((2*interval*bps + 10000)/20000)`, i.e.
    `Math.round(interval * bps / 10000)`, with exact half-up ties such as the
    level-2 interval 295 at 10% giving 30), and never exceeds the level interval. -/
@[step]
theorem death_exp_loss_spec (interval : Std.U64) (bps : Std.U32) :
    death_exp_loss interval bps ⦃ opt =>
      match opt with
      | none => bps.val > 10000 ∨ interval.val > 900000000000000
      | some loss =>
        bps.val ≤ 10000 ∧ interval.val ≤ 900000000000000 ∧
        loss.val ≤ interval.val ∧
        loss.val = (interval.val * 2 * bps.val + 10000) / 20000 ∧
        20000 * loss.val ≤ 2 * (interval.val * bps.val) + 10000 ∧
        2 * (interval.val * bps.val) ≤ 20000 * loss.val + 10000 ⦄ := by
  unfold death_exp_loss
  split_ifs with hb hi
  · step*
  · step*
  · have hb_le : bps.val ≤ 10000 := by scalar_tac
    have hi_le : interval.val ≤ 900000000000000 := by scalar_tac
    have hprod : interval.val * bps.val ≤ 900000000000000 * 10000 := Nat.mul_le_mul hi_le hb_le
    have hP : 2 * (interval.val * bps.val) ≤ 20000 * interval.val := by
      have := Nat.mul_le_mul_left interval.val hb_le
      have h' : interval.val * bps.val ≤ interval.val * 10000 := by simpa [Nat.mul_comm] using this
      omega
    have hP2 : interval.val * 2 * bps.val ≤ 20000 * interval.val := by
      calc interval.val * 2 * bps.val = 2 * (interval.val * bps.val) := by ring
        _ ≤ 20000 * interval.val := hP
    have h2prod : interval.val * 2 * bps.val ≤ 18000000000000000000 := by
      calc interval.val * 2 * bps.val = 2 * (interval.val * bps.val) := by ring
        _ ≤ 2 * (900000000000000 * 10000) := by exact Nat.mul_le_mul_left 2 hprod
        _ = 18000000000000000000 := by norm_num
    simp only [lift, bind_ok]
    step*
    all_goals (simp_all only [core.convert.num.FromU64U32.from_val_eq, U64.max_eq])
    · omega
    · have h10000 : (10000#u64).val = 10000 := rfl
      omega
    · simp only [true_and]
      refine ⟨?_, ?_, ?_⟩
      · have hdm := Nat.div_add_mod (interval.val * 2 * bps.val + 10000) 20000
        have hmod := Nat.mod_lt (interval.val * 2 * bps.val + 10000) (by norm_num : 0 < 20000)
        omega
      · have hN : 2 * (interval.val * bps.val) = interval.val * 2 * bps.val := by ring
        rw [hN]
        have hdm := Nat.div_add_mod (interval.val * 2 * bps.val + 10000) 20000
        have hmod := Nat.mod_lt (interval.val * 2 * bps.val + 10000) (by norm_num : 0 < 20000)
        omega
      · have hN : 2 * (interval.val * bps.val) = interval.val * 2 * bps.val := by ring
        rw [hN]
        have hdm := Nat.div_add_mod (interval.val * 2 * bps.val + 10000) 20000
        have hmod := Nat.mod_lt (interval.val * 2 * bps.val + 10000) (by norm_num : 0 < 20000)
        omega

/-! ## Weight penalty (skill 4270) -/

/-- Weight penalty grade is bounded by `4`, zero for empty load or empty capacity,
    and saturates at `4` when `load ≥ max_load`. -/
@[step]
theorem weight_penalty_grade_spec (load max_load : Std.U64) :
    weight_penalty_grade load max_load ⦃ g =>
      g.val ≤ 4 ∧
      (max_load.val = 0 → g.val = 0) ∧
      (load.val = 0 → g.val = 0) ∧
      (max_load.val > 0 → max_load.val ≤ load.val → g.val = 4) ⦄ := by
  unfold weight_penalty_grade
  split_ifs <;> step* <;> scalar_tac

/-- Exact weight-penalty thresholds (50% / 66.6% [333/500] / 80% / 100% boundaries) using the
    cross-multiplied integer arithmetic of the extracted implementation. -/
@[step]
theorem weight_penalty_grade_thresholds (load max_load : Std.U64)
    (hmax : 0 < max_load.val) (hload : 0 < load.val) :
    weight_penalty_grade load max_load ⦃ g =>
      (g.val = 0 ↔ 2 * load.val < max_load.val) ∧
      (g.val = 1 ↔ max_load.val ≤ 2 * load.val ∧ 500 * load.val < 333 * max_load.val) ∧
      (g.val = 2 ↔ 333 * max_load.val ≤ 500 * load.val ∧ 5 * load.val < 4 * max_load.val) ∧
      (g.val = 3 ↔ 4 * max_load.val ≤ 5 * load.val ∧ load.val < max_load.val) ∧
      (g.val = 4 ↔ max_load.val ≤ load.val) ⦄ := by
  unfold weight_penalty_grade
  split_ifs <;> step* <;> simp_all <;> scalar_tac

/-- Weight penalty movement-speed multiplier: 100% / 50% / 0% by grade. -/
@[step]
theorem weight_penalty_run_spd_pct_spec (grade : Std.U8) :
    weight_penalty_run_spd_pct grade ⦃ pct =>
      pct.val ≤ 100 ∧ pct.val = 100 ∨ pct.val = 50 ∨ pct.val = 0 ⦄ := by
  unfold weight_penalty_run_spd_pct
  split <;> step*

/-- Weight penalty regeneration multiplier: 100% / 50% / 10% by grade. -/
@[step]
theorem weight_penalty_regen_pct_spec (grade : Std.U8) :
    weight_penalty_regen_pct grade ⦃ pct =>
      pct.val ≤ 100 ∧ pct.val = 100 ∨ pct.val = 50 ∨ pct.val = 10 ⦄ := by
  unfold weight_penalty_regen_pct
  split <;> step*

/-- Combat is blocked exactly from grade 3 onward. -/
@[step]
theorem weight_penalty_blocks_combat_spec (grade : Std.U8) :
    weight_penalty_blocks_combat grade ⦃ c => c = decide (3 ≤ grade.val) ⦄ := by
  unfold weight_penalty_blocks_combat
  step*

/-- Movement is blocked exactly from grade 4 onward. -/
@[step]
theorem weight_penalty_blocks_move_spec (grade : Std.U8) :
    weight_penalty_blocks_move grade ⦃ m => m = decide (4 ≤ grade.val) ⦄ := by
  unfold weight_penalty_blocks_move
  step*

/-! ## Enchant chances and scaling -/

/-- Weapon enchant base chances: 70% fighter, 40% C+ mage. -/
@[step]
theorem default_weapon_enchant_chance_spec (is_magic_weapon : Bool) :
    default_weapon_enchant_chance_pct is_magic_weapon ⦃ pct =>
      (is_magic_weapon = true → pct.val = 40) ∧
      (is_magic_weapon = false → pct.val = 70) ⦄ := by
  unfold default_weapon_enchant_chance_pct MAGE_WEAPON_ENCHANT_CHANCE_PCT FIGHTER_WEAPON_ENCHANT_CHANCE_PCT
  split_ifs <;> step*

/-! ## Servitor / henna / raid curse / NPC price rules -/

/-- Servitor kill EXP penalty is one of the canonical C4 values and never exceeds 90%. -/
@[step]
theorem servitor_exp_penalty_spec (skill_id : Std.U32) :
    servitor_exp_penalty_pct skill_id ⦃ pct =>
      pct.val ≤ 90 ∧
      (pct.val = 0 ∨ pct.val = 5 ∨ pct.val = 10 ∨ pct.val = 15 ∨ pct.val = 30 ∨ pct.val = 90) ⦄ := by
  unfold servitor_exp_penalty_pct
  split_ifs with h1 h2 h3 h4
  all_goals (try split) <;> step*

/-- Henna slot count by class lineage: 0 / 2 / 3. -/
@[step]
theorem henna_slots_spec (lineage_len : Std.U32) :
    henna_slots_for_lineage_len lineage_len ⦃ slots =>
      slots.val ≤ 3 ∧
      (lineage_len.val ≤ 1 → slots.val = 0) ∧
      (lineage_len.val = 2 → slots.val = 2) ∧
      (3 ≤ lineage_len.val → slots.val = 3) ⦄ := by
  unfold henna_slots_for_lineage_len
  split_ifs <;> step*

/-- Henna cancel fee is exactly `wear_fee / 5` and never exceeds the wear fee. -/
@[step]
theorem henna_cancel_fee_spec (wear_fee : Std.U64) :
    henna_cancel_fee wear_fee ⦃ fee =>
      fee.val = wear_fee.val / 5 ∧ fee.val ≤ wear_fee.val ⦄ := by
  unfold henna_cancel_fee
  step*

/-- Value lemma for the Aeneas standard-library `i32::saturating_add` when the sum does
    not clamp (used by the raid-curse proof). -/
theorem i32_saturating_add_eq (x y : Std.I32)
    (hlo : -2147483648 ≤ x.val + y.val) (hhi : x.val + y.val ≤ 2147483647) :
    (core.num.I32.saturating_add x y).val = x.val + y.val := by
  have hbits : IScalarTy.I32.numBits = 32 := rfl
  simp only [core.num.I32.saturating_add, IScalar.saturating_add, IScalar.val]
  simp only [IScalar.bv_toInt_eq]
  rw [BitVec.toInt_ofInt]
  simp only [IScalar.min, IScalar.max, hbits]
  norm_num
  rw [show max (-2147483648) (min 2147483647 (x.val + y.val)) = x.val + y.val by omega]
  change (x.val + y.val).bmod (2 ^ 32) = x.val + y.val
  apply Aeneas.Arith.Int.bmod_pow2_eq_of_inBounds' (n := 32)
  · norm_num
  · omega
  · omega

/-- Raid curse applies exactly when the attacker is more than 8 levels above the boss
    (for boss levels where the saturating add cannot clamp). -/
@[step]
theorem raid_curse_applies_spec (attacker_level boss_level : Std.I32)
    (hboss : boss_level.val ≤ 2147483639) :
    raid_curse_applies attacker_level boss_level ⦃ b =>
      b = decide (boss_level.val + 8 < attacker_level.val) ⦄ := by
  unfold raid_curse_applies RAID_CURSE_MAX_LEVEL_DIFF
  simp only [lift, bind_ok]
  have hsat : (core.num.I32.saturating_add boss_level 8#i32).val = boss_level.val + 8 := by
    apply i32_saturating_add_eq <;> scalar_tac
  rw [show decide (attacker_level > core.num.I32.saturating_add boss_level 8#i32) =
      decide ((core.num.I32.saturating_add boss_level 8#i32).val < attacker_level.val) from rfl]
  rw [hsat]
  simp only [WP.spec_ok]

/-- NPC liquidation price: 0 for non-positive prices, otherwise `max(1, base/2)`
    and never above the base price. -/
@[step]
theorem npc_buy_price_spec (base_price : Std.I64) :
    npc_buy_price base_price ⦃ price =>
      (base_price.val ≤ 0 → price.val = 0) ∧
      (0 < base_price.val → 1 ≤ price.val ∧ price.val ≤ base_price.val) ⦄ := by
  unfold npc_buy_price
  split_ifs <;> step*

/-- Exact NPC liquidation value (no-arbitrage bridge): `max(1, base/2)` for
    positive base prices, so round-tripping through an NPC shop can never gain
    Adena when `base ≥ 2` and breaks even at most when `base = 1`. -/
@[step]
theorem npc_buy_price_exact (base_price : Std.I64) (hpos : 0 < base_price.val) :
    npc_buy_price base_price ⦃ price =>
      price.val = max 1 (base_price.val / 2) ∧ price.val ≤ base_price.val ⦄ := by
  unfold npc_buy_price
  split_ifs with h0
  · exfalso; scalar_tac
  · step as ⟨half, hhalf⟩
    have hhalf_eq : half.val = base_price.val / 2 := by
      rw [hhalf, Int.tdiv_eq_ediv_of_nonneg (by omega)]
    split_ifs with hlt
    · step*
      have hlt' : base_price.val / 2 < 1 := by
        rw [← hhalf_eq]; exact hlt
      have h1 : (1#i64).val = 1 := rfl
      exact ⟨by simp [max_def, h1]; omega, by omega⟩
    · step*
      have hge' : 1 ≤ base_price.val / 2 := by
        rw [← hhalf_eq]; exact not_lt.mp hlt
      exact ⟨by simp [max_def]; omega, by omega⟩

end C4Lean.Proofs
