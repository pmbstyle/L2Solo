import C4Spec.Manor

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Manor

open C4Spec.Manor

/-! Clean-room proofs for the manor, fishing and diamond-exchange rules. Every
each theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem bandPenalty_at_band : bandPenalty 10 10 = 0 := by decide
theorem bandPenalty_at_low_edge : bandPenalty 10 5 = 0 := by decide
theorem bandPenalty_at_high_edge : bandPenalty 10 15 = 0 := by decide
theorem bandPenalty_below_band : bandPenalty 10 0 = 25 := by decide
theorem bandPenalty_above_band : bandPenalty 10 20 = 25 := by decide
theorem bandPenalty_far_below : bandPenalty 10 (-10) = 75 := by decide

theorem levelDiffPenalty_within : levelDiffPenalty 10 15 = 0 := by decide
theorem levelDiffPenalty_at_five : levelDiffPenalty 10 5 = 0 := by decide
theorem levelDiffPenalty_at_six : levelDiffPenalty 10 4 = 5 := by decide
theorem levelDiffPenalty_ten : levelDiffPenalty 10 0 = 25 := by decide
theorem levelDiffPenalty_symmetric : levelDiffPenalty 0 10 = 25 := by decide

theorem sowChance_seed5016_target10 : sowChance false 10 10 10 = 90 := by decide
theorem sowChance_seed5016_player0_target0 : sowChance false 10 0 0 = 65 := by decide
theorem sowChance_seed5016_player10_target20 : sowChance false 10 10 20 = 40 := by decide
theorem sowChance_seed5016_player0_target4 : sowChance false 10 0 4 = 85 := by decide
theorem sowChance_seed5016_player4_target4 : sowChance false 10 4 4 = 85 := by decide
theorem sowChance_alternative_base : sowChance true 10 10 10 = 20 := by decide
theorem sowChance_clamped_to_one : sowChance false 10 100 (-100) = 1 := by decide
theorem sowChance_ge_one (alternative : Bool) (seedLevel playerLevel targetLevel : Int) :
    1 ≤ sowChance alternative seedLevel playerLevel targetLevel := by
  unfold sowChance; exact Int.le_max_left _ _

theorem harvestChance_diff5 : harvestChance 10 15 = 100 := by decide
theorem harvestChance_diff6 : harvestChance 10 4 = 95 := by decide
theorem harvestChance_diff10 : harvestChance 10 0 = 75 := by decide
theorem harvestChance_clamp : harvestChance 10 (-30) = 1 := by decide
theorem harvestChance_ge_one (playerLevel targetLevel : Int) :
    1 ≤ harvestChance playerLevel targetLevel := by
  unfold harvestChance; exact Int.le_max_left _ _

theorem isStrongType_4303 : isStrongType 4303 = true := by decide
theorem isStrongType_4311 : isStrongType 4311 = true := by decide
theorem isStrongType_4302 : isStrongType 4302 = false := by decide
theorem isStrongType_4312 : isStrongType 4312 = false := by decide

theorem strongMultiplier_empty : strongMultiplier [] = 1 := by decide
theorem strongMultiplier_4303 : strongMultiplier [4303] = 2 := by decide
theorem strongMultiplier_4304 : strongMultiplier [4304] = 3 := by decide
theorem strongMultiplier_4305 : strongMultiplier [4305] = 4 := by decide
theorem strongMultiplier_4311 : strongMultiplier [4311] = 10 := by decide
theorem strongMultiplier_4312 : strongMultiplier [4312] = 1 := by decide
theorem strongMultiplier_4302 : strongMultiplier [4302] = 1 := by decide
theorem strongMultiplier_combined : strongMultiplier [4303, 4304] = 6 := by decide
theorem strongMultiplier_order_independent : strongMultiplier [4304, 4303] = 6 := by decide
theorem strongMultiplier_high_combo : strongMultiplier [4305, 4311] = 40 := by decide
private theorem strongMultiplier_foldl_ge_one (ids : List Nat) (acc : Nat) (h : 1 ≤ acc) :
    1 ≤ ids.foldl (fun mult skillId =>
      if isStrongType skillId then mult * (skillId - 4301) else mult) acc := by
  induction ids generalizing acc with
  | nil => simpa using h
  | cons head tail ih =>
    simp only [List.foldl_cons]
    split
    · rename_i hs
      unfold isStrongType at hs
      simp at hs
      have hk : 1 ≤ head - 4301 := by omega
      have hmul : acc * 1 ≤ acc * (head - 4301) := Nat.mul_le_mul_left acc hk
      have hnext : 1 ≤ acc * (head - 4301) := Nat.le_trans h (by simpa using hmul)
      exact ih (acc * (head - 4301)) hnext
    · exact ih acc h

theorem strongMultiplier_ge_one (ids : List Nat) : 1 ≤ strongMultiplier ids := by
  unfold strongMultiplier
  exact strongMultiplier_foldl_ge_one ids 1 (by decide)

theorem harvestCount_5650_level10_target10 : harvestCount 4 10 10 = 9 := by decide
theorem harvestCount_base_level10_target10 : harvestCount 1 10 10 = 6 := by decide
theorem harvestCount_bonus_above : harvestCount 1 10 15 = 11 := by decide
theorem harvestCount_no_bonus_at_band : harvestCount 1 10 5 = 1 := by decide
theorem harvestCount_no_bonus_low : harvestCount 1 10 0 = 1 := by decide
theorem harvestCount_bonus_partial : harvestCount 1 10 9 = 5 := by decide
theorem harvestCount_mono_mult {m1 m2 : Nat} (h : m1 ≤ m2) (sl tl : Nat) :
    harvestCount m1 sl tl ≤ harvestCount m2 sl tl := by
  unfold harvestCount
  dsimp only
  split <;> omega

theorem diamondExchange_conserves_case :
    diamondExchangeConserves 10 5 0 1 5 = true := by decide
theorem diamondExchange_under_consumed :
    diamondExchangeConserves 10 6 0 1 5 = false := by decide
theorem diamondExchange_over_consumed :
    diamondExchangeConserves 10 4 0 1 5 = false := by decide
theorem diamondExchange_bad_scroll :
    diamondExchangeConserves 10 5 0 2 5 = false := by decide
theorem diamondExchange_no_scroll :
    diamondExchangeConserves 10 5 0 0 5 = false := by decide

theorem rodEnchantImmune_6529 : rodEnchantImmune 6529 = true := by decide
theorem rodEnchantImmune_6534 : rodEnchantImmune 6534 = true := by decide
theorem rodEnchantImmune_7560 : rodEnchantImmune 7560 = true := by decide
theorem rodEnchantImmune_7816 : rodEnchantImmune 7816 = true := by decide
theorem rodEnchantImmune_7831 : rodEnchantImmune 7831 = true := by decide
theorem rodEnchantImmune_6528 : rodEnchantImmune 6528 = false := by decide
theorem rodEnchantImmune_6535 : rodEnchantImmune 6535 = false := by decide
theorem rodEnchantImmune_7815 : rodEnchantImmune 7815 = false := by decide
theorem rodEnchantImmune_7832 : rodEnchantImmune 7832 = false := by decide
theorem rodEnchantImmune_1 : rodEnchantImmune 1 = false := by decide

end C4Spec.Proofs.Manor
