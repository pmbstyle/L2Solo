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
theorem strongMultiplier_foldl_ge_one (ids : List Nat) (acc : Nat) (h : 1 ≤ acc) :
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

/-! ## Manor seed catalog, sow/harvest and order/trade proofs -/

theorem seedRowsDisjoint_nil : seedRowsDisjoint [] = true := rfl
theorem seedRowsDisjoint_cons (row : SeedRow) (rest : List SeedRow) :
    seedRowsDisjoint (row :: rest) =
      (rest.all (fun r => r.seedId ≠ row.seedId) && seedRowsDisjoint rest) := rfl
theorem seedRowsDisjoint_unique {l : List SeedRow} (h : seedRowsDisjoint l = true)
    {r1 r2 : SeedRow} (h1 : r1 ∈ l) (h2 : r2 ∈ l) (hid : r1.seedId = r2.seedId) : r1 = r2 := by
  induction l with
  | nil => simp at h1
  | cons x xs ih =>
    rw [seedRowsDisjoint_cons, Bool.and_eq_true] at h
    rcases h with ⟨hdis, hrest⟩
    rcases List.mem_cons.mp h1 with h1x | h1'
    · rcases List.mem_cons.mp h2 with h2x | h2'
      · exact h1x.trans h2x.symm
      · exfalso
        have hb := List.all_eq_true.mp hdis r2 h2'
        have hb' : r2.seedId ≠ x.seedId := by simpa using hb
        have hx : r1.seedId = x.seedId := by rw [h1x]
        exact hb' (hid.symm.trans hx)
    · rcases List.mem_cons.mp h2 with h2x | h2'
      · exfalso
        have hb := List.all_eq_true.mp hdis r1 h1'
        have hb' : r1.seedId ≠ x.seedId := by simpa using hb
        exact hb' (by rw [hid, h2x])
      · exact ih hrest h1' h2'

theorem manorCatalogValid_parts (c : ManorCatalog) (h : manorCatalogValid c = true) :
    c.seeds.length = 190 ∧ seedRowsDisjoint c.seeds = true ∧
    (∀ s ∈ c.seeds, seedRowValid s = true) ∧
    (∀ s ∈ c.seeds, s.seedId ≠ 5045 ∧ s.seedId ≠ 5679) ∧
    seedCountForCastle c 1 = 32 ∧ seedCountForCastle c 2 = 24 ∧
    seedCountForCastle c 3 = 32 ∧ seedCountForCastle c 4 = 36 ∧
    seedCountForCastle c 5 = 30 ∧ seedCountForCastle c 6 = 20 ∧
    seedCountForCastle c 7 = 16 := by
  unfold manorCatalogValid at h
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true] at h
  rcases h with ⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨ha, hb⟩, hc⟩, hd⟩, he⟩, hf⟩, hg⟩, hh⟩, hi⟩, hj⟩, hk⟩
  refine ⟨ha, hb, hc, ?_, he, hf, hg, hh, hi, hj, hk⟩
  intro x hx
  exact hd x hx
theorem manorCatalogValid_counts (c : ManorCatalog) (h : manorCatalogValid c = true) :
    seedCountForCastle c 1 = 32 ∧ seedCountForCastle c 2 = 24 ∧
    seedCountForCastle c 3 = 32 ∧ seedCountForCastle c 4 = 36 ∧
    seedCountForCastle c 5 = 30 ∧ seedCountForCastle c 6 = 20 ∧
    seedCountForCastle c 7 = 16 := by
  rcases manorCatalogValid_parts c h with ⟨_, _, _, _, h1, h2, h3, h4, h5, h6, h7⟩
  exact ⟨h1, h2, h3, h4, h5, h6, h7⟩
theorem manorCatalogValid_length (c : ManorCatalog) (h : manorCatalogValid c = true) :
    c.seeds.length = 190 := (manorCatalogValid_parts c h).1

theorem seedById_some_mem (c : ManorCatalog) (seedId : Nat) {seed : SeedRow}
    (h : seedById c seedId = some seed) : seed ∈ c.seeds ∧ seed.seedId = seedId := by
  unfold seedById at h
  have hmem := List.mem_of_find?_eq_some (p := fun s : SeedRow => s.seedId == seedId) h
  have hp : (seed.seedId == seedId) = true :=
    List.find?_some (p := fun s : SeedRow => s.seedId == seedId) h
  exact ⟨hmem, beq_iff_eq.mp hp⟩
theorem seedById_none_of_absent (c : ManorCatalog) (seedId : Nat)
    (h : ∀ s ∈ c.seeds, s.seedId ≠ seedId) : seedById c seedId = none := by
  unfold seedById
  rw [List.find?_eq_none]
  intro row hrow hpred
  have hp : (row.seedId == seedId) = true := by simpa using hpred
  exact h row hrow (beq_iff_eq.mp hp)
theorem seedById_5045_absent (c : ManorCatalog) (h : manorCatalogValid c = true) :
    seedById c 5045 = none := by
  have hex := (manorCatalogValid_parts c h).2.2.2.1
  exact seedById_none_of_absent c 5045 (fun s hs => (hex s hs).1)
theorem seedById_5679_absent (c : ManorCatalog) (h : manorCatalogValid c = true) :
    seedById c 5679 = none := by
  have hex := (manorCatalogValid_parts c h).2.2.2.1
  exact seedById_none_of_absent c 5679 (fun s hs => (hex s hs).2)
theorem seedById_unique (c : ManorCatalog) (h : manorCatalogValid c = true) {seedId : Nat}
    {r1 r2 : SeedRow} (h1 : seedById c seedId = some r1) (h2 : seedById c seedId = some r2) :
    r1 = r2 := by
  rcases seedById_some_mem c seedId h1 with ⟨hm1, hid1⟩
  rcases seedById_some_mem c seedId h2 with ⟨hm2, hid2⟩
  exact seedRowsDisjoint_unique (manorCatalogValid_parts c h).2.1 hm1 hm2 (by omega)

theorem sowChanceForSeed_unknown (c : ManorCatalog) (seedId : Nat) (p t : Int)
    (h : seedById c seedId = none) : sowChanceForSeed c seedId p t = 0 := by
  unfold sowChanceForSeed; simp [h]
theorem sowChanceForSeed_known (c : ManorCatalog) (seedId : Nat) (seed : SeedRow) (p t : Int)
    (h : seedById c seedId = some seed) :
    sowChanceForSeed c seedId p t = sowChance seed.alternative seed.level p t := by
  unfold sowChanceForSeed; simp [h]
theorem sowChanceForSeed_known_formula (c : ManorCatalog) (seedId : Nat) (seed : SeedRow)
    (p t : Int) (h : seedById c seedId = some seed) :
    sowChanceForSeed c seedId p t =
      max 1 ((if seed.alternative then 20 else 90) - bandPenalty seed.level t -
        levelDiffPenalty p t) := by
  rw [sowChanceForSeed_known c seedId seed p t h]; rfl
theorem sowChanceForSeed_unknown_5045 (c : ManorCatalog) (h : manorCatalogValid c = true)
    (p t : Int) : sowChanceForSeed c 5045 p t = 0 := by
  exact sowChanceForSeed_unknown c 5045 p t (seedById_5045_absent c h)

theorem bandPenalty_nonneg (s t : Int) : 0 ≤ bandPenalty s t := by
  unfold bandPenalty
  by_cases h1 : t < s - 5 <;> by_cases h2 : s + 5 < t <;> simp [h1, h2] <;> omega
theorem levelDiffPenalty_nonneg (p t : Int) : 0 ≤ levelDiffPenalty p t := by
  unfold levelDiffPenalty
  dsimp only
  split <;> omega
theorem bandPenalty_eq_zero {s t : Int} (h1 : s - 5 ≤ t) (h2 : t ≤ s + 5) :
    bandPenalty s t = 0 := by
  unfold bandPenalty
  have hlt : ¬ (t < s - 5) := by omega
  have hgt : ¬ (s + 5 < t) := by omega
  simp [hlt, hgt]
theorem levelDiffPenalty_eq_zero {p t : Int} (h : Int.natAbs (p - t) ≤ 5) :
    levelDiffPenalty p t = 0 := by
  unfold levelDiffPenalty
  have h' : ¬ (5 < Int.natAbs (p - t)) := by omega
  simp [h']
theorem sowChance_le_base (alt : Bool) (sl p t : Int) :
    sowChance alt sl p t ≤ (if alt then 20 else 90) := by
  unfold sowChance
  rw [Int.max_def]
  have hb := bandPenalty_nonneg sl t
  have hd := levelDiffPenalty_nonneg p t
  have hbase : (1 : Int) ≤ (if alt then 20 else 90) := by cases alt <;> decide
  by_cases h : (1 : Int) ≤ (if alt then 20 else 90) - bandPenalty sl t - levelDiffPenalty p t
  · rw [if_pos h]; omega
  · rw [if_neg h]; exact hbase
theorem sowChance_within_band (alt : Bool) {sl p t : Int} (h1 : sl - 5 ≤ t)
    (h2 : t ≤ sl + 5) (h3 : Int.natAbs (p - t) ≤ 5) :
    sowChance alt sl p t = (if alt then 20 else 90) := by
  unfold sowChance
  rw [bandPenalty_eq_zero h1 h2, levelDiffPenalty_eq_zero h3]
  cases alt <;> decide

theorem harvestResultForSeed_unknown (c : ManorCatalog) (seedId : Nat) (targetLevel : Nat)
    (skillIds : List Nat) (h : seedById c seedId = none) :
    harvestResultForSeed c seedId targetLevel skillIds = none := by
  unfold harvestResultForSeed; simp [h]
theorem harvestResultForSeed_known (c : ManorCatalog) (seedId : Nat) (seed : SeedRow)
    (targetLevel : Nat) (skillIds : List Nat) (h : seedById c seedId = some seed) :
    harvestResultForSeed c seedId targetLevel skillIds =
      some (seed.cropId, harvestCount (strongMultiplier skillIds) seed.level.toNat targetLevel) := by
  unfold harvestResultForSeed; simp [h]
theorem harvestCount_no_bonus {mult sl tl : Nat} (h : tl + 5 < sl) :
    harvestCount mult sl tl = mult := by
  unfold harvestCount
  have hnot : ¬ (sl ≤ tl + 5) := by omega
  simp [hnot]
theorem harvestCount_with_bonus {mult sl tl : Nat} (h : sl ≤ tl + 5) :
    harvestCount mult sl tl = mult + (tl + 5 - sl) := by
  unfold harvestCount; simp [h]
theorem harvestChance_within_band {p t : Int} (h : Int.natAbs (p - t) ≤ 5) :
    harvestChance p t = 100 := by
  unfold harvestChance
  rw [levelDiffPenalty_eq_zero h]
  decide
theorem harvestChance_le_100 (p t : Int) : harvestChance p t ≤ 100 := by
  unfold harvestChance
  have hd := levelDiffPenalty_nonneg p t
  rw [Int.max_def]
  split <;> omega

/-! ## Manor order/trade proofs -/

theorem manorTurnover_known :
    manorTurnover 72001000 = -14040000 ∧
    manorTurnover 72359999 = -14040000 ∧
    manorTurnover 72360000 = 72360000 ∧
    manorTurnover 72361000 = 72360000 ∧
    manorTurnover 158760000 = 158760000 ∧
    manorTurnover 159366000 = 158760000 := by decide

theorem manorRemaining_none (now : Int) : manorRemaining none now = 0 := rfl
theorem manorRemaining_before {c : ManorOrderConfig} {now : Int} (h : c.starts > now) :
    manorRemaining (some c) now = 0 := by unfold manorRemaining; simp [h]
theorem manorRemaining_same {c : ManorOrderConfig} {now : Int} (h1 : ¬ c.starts > now)
    (h2 : c.period = manorTurnover now) :
    manorRemaining (some c) now = c.left := by unfold manorRemaining; simp [h1, h2]
theorem manorRemaining_other {c : ManorOrderConfig} {now : Int} (h1 : ¬ c.starts > now)
    (h2 : c.period ≠ manorTurnover now) :
    manorRemaining (some c) now = c.quantity := by unfold manorRemaining; simp [h1, h2]
theorem manorConfigureAllowed_iff (isCrop : Bool) (quantity price rewardType quota : Nat) :
    manorConfigureAllowed isCrop quantity price rewardType quota = true ↔
      quantity ≤ quota ∧ price ≤ 1000000 ∧ (quantity = 0 ∨ price ≠ 0) ∧
      (isCrop = false ∨ rewardType = 1 ∨ rewardType = 2) := by
  unfold manorConfigureAllowed
  simp [and_assoc]
theorem manorConfigureAllowed_known :
    manorConfigureAllowed false 10 100 0 10 = true ∧
    manorConfigureAllowed false 11 100 0 10 = false ∧
    manorConfigureAllowed false 10 1000001 0 10 = false ∧
    manorConfigureAllowed false 1 0 0 10 = false ∧
    manorConfigureAllowed false 0 0 0 10 = true ∧
    manorConfigureAllowed true 10 100 3 10 = false ∧
    manorConfigureAllowed true 10 100 2 10 = true := by decide

theorem manorConfigWindowAllowed_iff (nowMs : Int) :
    manorConfigWindowAllowed nowMs = true ↔
      manorConfigWindowStartMs ≤ Int.emod nowMs manorDayMs ∨
        Int.emod nowMs manorDayMs < manorConfigWindowEndMs := by
  unfold manorConfigWindowAllowed
  simp [decide_eq_true_eq]

theorem manorConfigWindowAllowed_known :
    manorConfigWindowAllowed 0 = true ∧
    manorConfigWindowAllowed 21540000 = true ∧
    manorConfigWindowAllowed 21600000 = false ∧
    manorConfigWindowAllowed 43200000 = false ∧
    manorConfigWindowAllowed 54000000 = false ∧
    manorConfigWindowAllowed 71940000 = false ∧
    manorConfigWindowAllowed 72000000 = true ∧
    manorConfigWindowAllowed 72360000 = true ∧
    manorConfigWindowAllowed 90000000 = true := by decide

theorem manorConfigureAllowedAt_iff (nowMs : Int) (isCrop : Bool)
    (quantity price rewardType quota : Nat) :
    manorConfigureAllowedAt nowMs isCrop quantity price rewardType quota = true ↔
      manorConfigureAllowed isCrop quantity price rewardType quota = true ∧
        manorConfigWindowAllowed nowMs = true := by
  unfold manorConfigureAllowedAt
  simp [Bool.and_eq_true]

theorem manorConfigureAllowedAt_known :
    manorConfigureAllowedAt 72000000 false 10 100 0 10 = true ∧
    manorConfigureAllowedAt 71940000 false 10 100 0 10 = false ∧
    manorConfigureAllowedAt 21540000 false 10 100 0 10 = true ∧
    manorConfigureAllowedAt 21600000 false 10 100 0 10 = false ∧
    manorConfigureAllowedAt 72360000 false 10 100 0 10 = true ∧
    manorConfigureAllowedAt 90000000 true 10 100 2 10 = true ∧
    manorConfigureAllowedAt 72000000 false 11 100 0 10 = false := by decide

theorem manorTick_none (now : Int) : manorTick none now = none := rfl
theorem manorTick_before {c : ManorOrderConfig} {now : Int} (h : c.starts > now) :
    manorTick (some c) now = some c := by unfold manorTick; simp [h]
theorem manorTick_active {c : ManorOrderConfig} {now : Int} (h1 : ¬ c.starts > now)
    (h2 : 0 < c.quantity) : manorTick (some c) now = some c := by
  unfold manorTick; simp [h1, h2]
theorem manorTick_deleted {c : ManorOrderConfig} {now : Int} (h1 : ¬ c.starts > now)
    (h2 : c.quantity = 0) : manorTick (some c) now = none := by
  unfold manorTick; simp [h1, h2]
theorem manorTick_known :
    manorTick (some { quantity := 10, price := 100, starts := 1001, left := 10, period := 0, rewardType := 0 }) 1000 =
      some { quantity := 10, price := 100, starts := 1001, left := 10, period := 0, rewardType := 0 } ∧
    manorTick (some { quantity := 10, price := 100, starts := 1001, left := 10, period := 0, rewardType := 0 }) 1001 =
      some { quantity := 10, price := 100, starts := 1001, left := 10, period := 0, rewardType := 0 } ∧
    manorTick (some { quantity := 0, price := 100, starts := 1001, left := 0, period := 0, rewardType := 0 }) 1001 = none := by decide
theorem manorTradeAmountAllowed_iff (amount remaining : Nat) :
    manorTradeAmountAllowed amount remaining = true ↔
      0 < amount ∧ amount ≤ 50000 ∧ amount ≤ remaining := by
  unfold manorTradeAmountAllowed; simp
theorem manorTradeAmountAllowed_known :
    manorTradeAmountAllowed 0 10 = false ∧ manorTradeAmountAllowed 1 10 = true ∧
    manorTradeAmountAllowed 10 10 = true ∧ manorTradeAmountAllowed 11 10 = false ∧
    manorTradeAmountAllowed 50000 60000 = true ∧ manorTradeAmountAllowed 50001 60000 = false := by decide
theorem manorBuyAllowed_iff (adena amount remaining price : Nat) :
    manorBuyAllowed adena amount remaining price = true ↔
      0 < amount ∧ amount ≤ 50000 ∧ amount ≤ remaining ∧
      amount * price ≤ adena ∧ amount * price ≤ 2147483647 := by
  unfold manorBuyAllowed; simp
theorem manorBuy_isSome_iff (adena treasury : Nat) (order : ManorOrderConfig) (amount : Nat)
    (now : Int) :
    (manorBuy adena treasury order amount now).isSome =
      manorBuyAllowed adena amount (manorRemaining (some order) now) order.price := by
  unfold manorBuy
  dsimp only
  split <;> simp_all
theorem manorBuy_fields {adena treasury amount : Nat} {order : ManorOrderConfig} {now : Int}
    {out : ManorBuyOutcome} (h : manorBuy adena treasury order amount now = some out) :
    out.adenaAfter = adena - amount * order.price ∧
    out.itemGain = amount ∧
    out.treasuryAfter = treasury + amount * order.price ∧
    out.leftAfter = manorRemaining (some order) now - amount ∧
    out.periodAfter = manorTurnover now := by
  unfold manorBuy at h
  dsimp only at h
  split at h
  · simp only [Option.some.injEq] at h
    subst h
    simp
  · simp at h
theorem manorBuy_adena_conservation (adena treasury : Nat) (order : ManorOrderConfig)
    (amount : Nat) (now : Int) {out : ManorBuyOutcome}
    (h : manorBuy adena treasury order amount now = some out) :
    out.adenaAfter + amount * order.price = adena := by
  have hf := manorBuy_fields h
  have hallow : manorBuyAllowed adena amount (manorRemaining (some order) now) order.price = true := by
    have hsome := manorBuy_isSome_iff adena treasury order amount now
    rw [h] at hsome
    simpa using hsome
  unfold manorBuyAllowed at hallow
  simp only [decide_eq_true_eq] at hallow
  rcases hallow with ⟨_, _, _, hle, _⟩
  rw [hf.1]
  omega
theorem manorBuy_treasury_conservation (adena treasury : Nat) (order : ManorOrderConfig)
    (amount : Nat) (now : Int) {out : ManorBuyOutcome}
    (h : manorBuy adena treasury order amount now = some out) :
    out.treasuryAfter = treasury + amount * order.price := (manorBuy_fields h).2.2.1
theorem manorBuy_left_conservation (adena treasury : Nat) (order : ManorOrderConfig)
    (amount : Nat) (now : Int) {out : ManorBuyOutcome}
    (h : manorBuy adena treasury order amount now = some out) :
    out.leftAfter + amount = manorRemaining (some order) now := by
  have hf := manorBuy_fields h
  have hallow : manorBuyAllowed adena amount (manorRemaining (some order) now) order.price = true := by
    have hsome := manorBuy_isSome_iff adena treasury order amount now
    rw [h] at hsome
    simpa using hsome
  unfold manorBuyAllowed at hallow
  simp only [decide_eq_true_eq] at hallow
  rcases hallow with ⟨_, _, hle, _, _⟩
  rw [hf.2.2.2.1]
  omega
theorem manorBuy_known :
    manorBuy 1000 0 { quantity := 10, price := 100, starts := 0, left := 10, period := 0, rewardType := 0 } 10 1000 =
      some { adenaAfter := 0, itemGain := 10, treasuryAfter := 1000, leftAfter := 0, periodAfter := -14040000 } := by decide
theorem manorBuy_over_stock_none :
    manorBuy 1000 0 { quantity := 10, price := 100, starts := 0, left := 10, period := 0, rewardType := 0 } 11 1000 = none := by decide
theorem manorBuy_over_50000_none :
    manorBuy 100000000 0 { quantity := 60000, price := 100, starts := 0, left := 60000, period := 0, rewardType := 0 } 50001 1000 = none := by decide
theorem manorBuy_insufficient_adena_none :
    manorBuy 999 0 { quantity := 10, price := 100, starts := 0, left := 10, period := 0, rewardType := 0 } 10 1000 = none := by decide

/-! ## Manor 06:00 reserve, crop procurement commission/debit and 20:00 settlement proofs -/

theorem manorProjectedCost_eq (seedCost cropCost : Nat) :
    manorProjectedCost seedCost cropCost = seedCost + cropCost := rfl

theorem manorReserveAllowed_iff (treasury projectedCost : Nat) :
    manorReserveAllowed treasury projectedCost = true ↔ projectedCost ≤ treasury := by
  unfold manorReserveAllowed; simp
theorem manorReserveAllowed_known :
    manorReserveAllowed 1000 300 = true ∧
    manorReserveAllowed 300 300 = true ∧
    manorReserveAllowed 299 300 = false := by decide
theorem manorReserve_isSome_iff (treasury seedCost cropCost : Nat) :
    (manorReserve treasury seedCost cropCost).isSome = true ↔
      manorProjectedCost seedCost cropCost ≤ treasury := by
  unfold manorReserve manorReserveAllowed manorProjectedCost
  by_cases h : seedCost + cropCost ≤ treasury <;> simp [h]
theorem manorReserve_fields {treasury seedCost cropCost : Nat} {out : ManorReserveOutcome}
    (h : manorReserve treasury seedCost cropCost = some out) :
    out.treasuryAfter = treasury - manorProjectedCost seedCost cropCost ∧
      out.reserved = manorProjectedCost seedCost cropCost := by
  unfold manorReserve at h
  dsimp only at h
  split at h
  · simp only [Option.some.injEq] at h
    subst h
    simp [manorProjectedCost]
  · simp at h
theorem manorReserve_conservation {treasury seedCost cropCost : Nat} {out : ManorReserveOutcome}
    (h : manorReserve treasury seedCost cropCost = some out) :
    out.treasuryAfter + out.reserved = treasury := by
  have hf := manorReserve_fields h
  have hsome : (manorReserve treasury seedCost cropCost).isSome = true := by rw [h]; rfl
  have hle := (manorReserve_isSome_iff treasury seedCost cropCost).mp hsome
  rw [hf.1, hf.2]
  omega
theorem manorReserve_known :
    manorReserve 1000 100 200 = some { treasuryAfter := 700, reserved := 300 } ∧
    manorReserve 300 100 200 = some { treasuryAfter := 0, reserved := 300 } ∧
    manorReserve 1000 0 0 = some { treasuryAfter := 1000, reserved := 0 } ∧
    manorReserve 100 200 0 = none ∧
    manorReserve 100 0 101 = none := by decide

theorem manorSellCommission_same (cost : Nat) : manorSellCommission cost false = 0 := rfl
theorem manorSellCommission_cross (cost : Nat) :
    manorSellCommission cost true = (cost * 5) / 100 := rfl
theorem manorSellCommission_known :
    manorSellCommission 0 true = 0 ∧
    manorSellCommission 99 true = 4 ∧
    manorSellCommission 100 false = 0 ∧
    manorSellCommission 100 true = 5 ∧
    manorSellCommission 101 true = 5 := by decide
theorem manorSellCommission_le_cost (cost : Nat) (crossTerritory : Bool) :
    manorSellCommission cost crossTerritory ≤ cost := by
  cases crossTerritory with
  | false => simp [manorSellCommission]
  | true =>
    simp only [manorSellCommission, if_true]
    have h : cost * 5 ≤ cost * 100 := Nat.mul_le_mul_left cost (by decide)
    calc (cost * 5) / 100 ≤ (cost * 100) / 100 := Nat.div_le_div_right h
      _ = cost := by simp
theorem manorSellTreasuryDebit_same (cost : Nat) :
    manorSellTreasuryDebit cost false = cost := by
  simp [manorSellTreasuryDebit, manorSellCommission]
theorem manorSellTreasuryDebit_cross (cost : Nat) :
    manorSellTreasuryDebit cost true = cost + (cost * 5) / 100 := rfl
theorem manorSellTreasuryDebit_known :
    manorSellTreasuryDebit 100 false = 100 ∧
    manorSellTreasuryDebit 99 true = 103 ∧
    manorSellTreasuryDebit 100 true = 105 ∧
    manorSellTreasuryDebit 101 true = 106 := by decide
theorem manorSellTreasuryDebit_bounds (cost : Nat) (crossTerritory : Bool) :
    cost ≤ manorSellTreasuryDebit cost crossTerritory ∧
      manorSellTreasuryDebit cost crossTerritory ≤ 2 * cost := by
  have hle := manorSellCommission_le_cost cost crossTerritory
  unfold manorSellTreasuryDebit
  constructor <;> omega

theorem manorSellReward_primary (order : ManorOrderConfig) (row : SeedRow) (h : order.rewardType ≠ 2) :
    manorSellReward order row = row.primaryReward := by
  unfold manorSellReward; simp [h]
theorem manorSellReward_secondary (order : ManorOrderConfig) (row : SeedRow) (h : order.rewardType = 2) :
    manorSellReward order row = row.secondaryReward := by
  unfold manorSellReward; simp [h]
theorem manorSellRewardCount_eq (cost itemPrice : Nat) :
    manorSellRewardCount cost itemPrice = cost / max 1 itemPrice := rfl
theorem manorSellRewardCount_zero_price (cost : Nat) :
    manorSellRewardCount cost 0 = cost := by unfold manorSellRewardCount; simp
theorem manorSellRewardCount_known :
    manorSellRewardCount 1000 100 = 10 ∧ manorSellRewardCount 100 100 = 1 ∧
    manorSellRewardCount 99 100 = 0 := by decide
theorem manorSell_isSome_iff (treasury harvestBefore : Nat) (order : ManorOrderConfig) (row : SeedRow)
    (now : Int) (amount rewardItemPrice : Nat) (crossTerritory : Bool) :
    (manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory).isSome ↔
      0 < amount ∧ amount ≤ manorRemaining (some order) now ∧
      amount * order.price ≤ 2147483647 ∧
      manorSellTreasuryDebit (amount * order.price) crossTerritory ≤ 2147483647 ∧
      manorSellTreasuryDebit (amount * order.price) crossTerritory ≤ treasury ∧
      0 < manorSellRewardCount (amount * order.price) rewardItemPrice := by
  unfold manorSell
  dsimp only
  simp only [manorSellTreasuryDebit, manorSellCommission]
  by_cases h : 0 < amount ∧ amount ≤ manorRemaining (some order) now ∧
      amount * order.price ≤ 2147483647 ∧
      (amount * order.price + (if crossTerritory then (amount * order.price * 5) / 100 else 0)) ≤ 2147483647 ∧
      (amount * order.price + (if crossTerritory then (amount * order.price * 5) / 100 else 0)) ≤ treasury ∧
      0 < manorSellRewardCount (amount * order.price) rewardItemPrice
  · simp [h]
  · simp [h]
theorem manorSell_fields {treasury harvestBefore amount : Nat} {order : ManorOrderConfig}
    {row : SeedRow} {now : Int} {rewardItemPrice : Nat} {crossTerritory : Bool}
    {out : ManorSellOutcome}
    (h : manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory = some out) :
    out.rewardItem = manorSellReward order row ∧
    out.rewardCount = manorSellRewardCount (amount * order.price) rewardItemPrice ∧
    out.cropTaken = amount ∧ out.harvestAfter = harvestBefore + amount ∧
    out.treasuryAfter = treasury - manorSellTreasuryDebit (amount * order.price) crossTerritory ∧
    out.treasuryDebit = manorSellTreasuryDebit (amount * order.price) crossTerritory ∧
    out.commission = manorSellCommission (amount * order.price) crossTerritory := by
  unfold manorSell at h
  dsimp only at h
  split at h
  · simp only [Option.some.injEq] at h
    subst h
    simp [manorSellTreasuryDebit, manorSellCommission]
  · simp at h
theorem manorSell_zero_reward_none (treasury harvestBefore : Nat) (order : ManorOrderConfig)
    (row : SeedRow) (now : Int) (amount rewardItemPrice : Nat) (crossTerritory : Bool)
    (h : manorSellRewardCount (amount * order.price) rewardItemPrice = 0) :
    manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory = none := by
  unfold manorSell
  dsimp only
  simp only [manorSellCommission]
  have hnot : ¬ (0 < manorSellRewardCount (amount * order.price) rewardItemPrice) := by omega
  have hcond : ¬ (0 < amount ∧ amount ≤ manorRemaining (some order) now ∧
      amount * order.price ≤ 2147483647 ∧
      (amount * order.price + (if crossTerritory then (amount * order.price * 5) / 100 else 0)) ≤ 2147483647 ∧
      (amount * order.price + (if crossTerritory then (amount * order.price * 5) / 100 else 0)) ≤ treasury ∧
      0 < manorSellRewardCount (amount * order.price) rewardItemPrice) := by
    rintro ⟨_, _, _, _, _, hpos⟩
    exact hnot hpos
  simp [hcond]
theorem manorSell_reward_source (treasury harvestBefore : Nat) (order : ManorOrderConfig)
    (row : SeedRow) (now : Int) (amount rewardItemPrice : Nat) (crossTerritory : Bool)
    {out : ManorSellOutcome}
    (h : manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory = some out) :
    out.rewardItem = (if order.rewardType = 2 then row.secondaryReward else row.primaryReward) := by
  rw [(manorSell_fields h).1]; rfl
theorem manorSell_treasury_conservation (treasury harvestBefore : Nat) (order : ManorOrderConfig)
    (row : SeedRow) (now : Int) (amount rewardItemPrice : Nat) (crossTerritory : Bool)
    {out : ManorSellOutcome}
    (h : manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory = some out) :
    out.treasuryAfter + out.treasuryDebit = treasury := by
  have hf := manorSell_fields h
  have hsome : (manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory).isSome := by
    rw [h]; rfl
  have hcond := (manorSell_isSome_iff treasury harvestBefore order row now amount rewardItemPrice crossTerritory).mp hsome
  have hle : out.treasuryDebit ≤ treasury := by
    rw [hf.2.2.2.2.2.1]; exact hcond.2.2.2.2.1
  rw [hf.2.2.2.2.1]
  omega
theorem manorSell_debit_bounds (treasury harvestBefore : Nat) (order : ManorOrderConfig)
    (row : SeedRow) (now : Int) (amount rewardItemPrice : Nat) (crossTerritory : Bool)
    {out : ManorSellOutcome}
    (h : manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory = some out) :
    out.treasuryDebit = amount * order.price + out.commission ∧
    amount * order.price ≤ out.treasuryDebit ∧
    out.treasuryDebit ≤ treasury := by
  have hf := manorSell_fields h
  have hsome : (manorSell treasury harvestBefore order row now amount rewardItemPrice crossTerritory).isSome := by
    rw [h]; rfl
  have hcond := (manorSell_isSome_iff treasury harvestBefore order row now amount rewardItemPrice crossTerritory).mp hsome
  have hle : out.treasuryDebit ≤ treasury := by
    rw [hf.2.2.2.2.2.1]; exact hcond.2.2.2.2.1
  refine ⟨?_, ?_, hle⟩
  · rw [hf.2.2.2.2.2.1, hf.2.2.2.2.2.2]; rfl
  · rw [hf.2.2.2.2.2.1]; exact Nat.le_add_right _ _

theorem manorSettlement_transfer_conservation (treasury reserved spent matureHarvest : Nat) :
    (manorSettlement treasury reserved spent matureHarvest).transferred +
      (manorSettlement treasury reserved spent matureHarvest).retained = matureHarvest := by
  unfold manorSettlement
  dsimp only
  have hle : (matureHarvest * 90) / 100 ≤ matureHarvest := by
    have h : matureHarvest * 90 ≤ matureHarvest * 100 :=
      Nat.mul_le_mul_left matureHarvest (by decide)
    calc (matureHarvest * 90) / 100 ≤ (matureHarvest * 100) / 100 := Nat.div_le_div_right h
      _ = matureHarvest := by simp
  omega
theorem manorSettlement_harvest_zero (treasury reserved spent matureHarvest : Nat) :
    (manorSettlement treasury reserved spent matureHarvest).harvestAfter = 0 := rfl
theorem manorSettlement_refund_eq {treasury reserved spent matureHarvest : Nat}
    (h : spent ≤ reserved) :
    (manorSettlement treasury reserved spent matureHarvest).refund = reserved - spent := by
  unfold manorSettlement
  dsimp only
  simp [h]
theorem manorSettlement_refund_zero_of_over {treasury reserved spent matureHarvest : Nat}
    (h : reserved < spent) :
    (manorSettlement treasury reserved spent matureHarvest).refund = 0 := by
  unfold manorSettlement
  dsimp only
  have hnot : ¬ (reserved ≥ spent) := by omega
  simp [hnot]
theorem manorSettlement_treasury_ge (treasury reserved spent matureHarvest : Nat) :
    treasury ≤ (manorSettlement treasury reserved spent matureHarvest).treasuryAfter := by
  unfold manorSettlement
  dsimp only
  split <;> omega
theorem manorSettlement_known :
    manorSettlement 0 0 0 0 =
      { treasuryAfter := 0, transferred := 0, retained := 0, refund := 0, harvestAfter := 0 } ∧
    manorSettlement 0 0 0 100 =
      { treasuryAfter := 0, transferred := 90, retained := 10, refund := 0, harvestAfter := 0 } ∧
    manorSettlement 0 0 0 101 =
      { treasuryAfter := 0, transferred := 90, retained := 11, refund := 0, harvestAfter := 0 } ∧
    manorSettlement 500 1000 600 0 =
      { treasuryAfter := 900, transferred := 0, retained := 0, refund := 400, harvestAfter := 0 } ∧
    manorSettlement 500 1000 1000 0 =
      { treasuryAfter := 500, transferred := 0, retained := 0, refund := 0, harvestAfter := 0 } ∧
    manorSettlement 500 600 1000 0 =
      { treasuryAfter := 500, transferred := 0, retained := 0, refund := 0, harvestAfter := 0 } := by decide

/-! `manorClaim` is retained as the legacy L2Solo 100% harvest-claim policy fallback,
not the C4 settlement target; its proofs are kept unchanged. -/

theorem manorClaim_none_of_absent (harvest : List (Nat × Nat)) (itemId : Nat)
    (h : ∀ e ∈ harvest, e.1 ≠ itemId) : manorClaim harvest itemId = none := by
  unfold manorClaim
  cases hfind : harvest.find? (fun entry => entry.1 == itemId) with
  | none => rfl
  | some entry =>
    exfalso
    have hmem := List.mem_of_find?_eq_some (p := fun e : Nat × Nat => e.1 == itemId) hfind
    have hp := List.find?_some (p := fun e : Nat × Nat => e.1 == itemId) hfind
    have heq : entry.1 = itemId := beq_iff_eq.mp (by simpa using hp)
    exact h entry hmem heq
theorem manorClaim_removes_entries (harvest : List (Nat × Nat)) (itemId : Nat) {count : Nat}
    {rest : List (Nat × Nat)} (h : manorClaim harvest itemId = some (count, rest)) :
    (∀ e ∈ rest, e.1 ≠ itemId) ∧ 0 < count := by
  unfold manorClaim at h
  cases hfind : harvest.find? (fun entry => entry.1 == itemId) with
  | none => simp [hfind] at h
  | some entry =>
    by_cases hpos : 0 < entry.2
    · simp only [hfind, hpos, if_true, Option.some.injEq, Prod.mk.injEq] at h
      rcases h with ⟨rfl, rfl⟩
      constructor
      · intro e he
        have hp := (List.mem_filter.mp he).2
        simpa using hp
      · exact hpos
    · simp [hfind, hpos] at h
theorem manorClaim_known :
    manorClaim [(1864, 5), (1878, 0), (5103, 2)] 1864 = some (5, [(1878, 0), (5103, 2)]) ∧
    manorClaim [(1864, 5)] 999 = none ∧
    manorClaim [(1864, 0)] 1864 = none := by decide

/-! ## Fishing rod grade and shot use proofs -/

theorem rodGradeOf_known :
    rodGradeOf 6529 = some .none ∧ rodGradeOf 6530 = some .gradeD ∧
    rodGradeOf 6531 = some .gradeC ∧ rodGradeOf 6532 = some .gradeB ∧
    rodGradeOf 6533 = some .gradeA ∧ rodGradeOf 6534 = some .gradeS ∧
    rodGradeOf 7560 = some .none ∧ rodGradeOf 6528 = none ∧ rodGradeOf 6535 = none := by decide
theorem isFishingRodId_known :
    isFishingRodId 6529 = true ∧ isFishingRodId 6534 = true ∧ isFishingRodId 7560 = true ∧
    isFishingRodId 6528 = false ∧ isFishingRodId 6535 = false := by decide
theorem rodEnchantImmune_all_rods :
    rodEnchantImmune 6529 = true ∧ rodEnchantImmune 6530 = true ∧
    rodEnchantImmune 6531 = true ∧ rodEnchantImmune 6532 = true ∧
    rodEnchantImmune 6533 = true ∧ rodEnchantImmune 6534 = true ∧
    rodEnchantImmune 7560 = true := by decide
theorem rodEnchantImmune_restricted_range :
    rodEnchantImmune 7816 = true ∧ rodEnchantImmune 7831 = true ∧ rodEnchantImmune 7815 = false := by decide
theorem isFishingShotSkill_iff (skillId : Nat) :
    isFishingShotSkill skillId = true ↔ 2181 ≤ skillId ∧ skillId ≤ 2186 := by
  unfold isFishingShotSkill; simp
theorem isFishingShotSkill_known :
    isFishingShotSkill 2180 = false ∧ isFishingShotSkill 2181 = true ∧
    isFishingShotSkill 2186 = true ∧ isFishingShotSkill 2187 = false := by decide
theorem rodShotGradesMatch_iff (rodGrade shotGrade : RodGrade) :
    rodShotGradesMatch rodGrade shotGrade = true ↔ rodGrade = shotGrade := by
  unfold rodShotGradesMatch; simp
theorem fishShotUseAllowed_iff (rodEquipped rodCharged : Bool) (rodGrade shotGrade : RodGrade) :
    fishShotUseAllowed rodEquipped rodCharged rodGrade shotGrade = true ↔
      rodEquipped = true ∧ rodCharged = false ∧ rodGrade = shotGrade := by
  unfold fishShotUseAllowed rodShotGradesMatch
  simp [Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true', and_assoc]
theorem fishShotUseAllowed_known :
    fishShotUseAllowed true false .gradeD .gradeD = true ∧
    fishShotUseAllowed true true .gradeD .gradeD = false ∧
    fishShotUseAllowed false false .gradeD .gradeD = false ∧
    fishShotUseAllowed true false .gradeD .gradeC = false ∧
    fishShotUseAllowed true false .none .none = true := by decide
theorem useFishShot_allowed_state (state : FishRodState) :
    useFishShot state true = { shots := state.shots - 1, charged := true } := by
  unfold useFishShot; simp
theorem useFishShot_denied_state (state : FishRodState) : useFishShot state false = state := by
  unfold useFishShot; simp
theorem useFishShot_denied_retains_item (state : FishRodState) :
    (useFishShot state false).shots = state.shots := by
  rw [useFishShot_denied_state]
theorem useFishShot_consumes_one (state : FishRodState) (h : 0 < state.shots) :
    (useFishShot state true).shots + 1 = state.shots := by
  rw [useFishShot_allowed_state]
  show state.shots - 1 + 1 = state.shots
  omega

/-! ## Dimensional Diamond exchange proofs -/

theorem diamondNpcs_length : diamondNpcs.length = 18 := by decide
theorem diamondNpcs_membership :
    7006 ∈ diamondNpcs ∧ 8320 ∈ diamondNpcs ∧ 7007 ∉ diamondNpcs := by decide
theorem diamondCost_known :
    diamondCost 7117 = some 5 ∧ diamondCost 7121 = some 5 ∧
    diamondCost 7122 = some 8 ∧ diamondCost 7134 = some 8 ∧
    diamondCost 7116 = none ∧ diamondCost 7135 = none := by decide
theorem diamondRecipeCensus :
    (List.range 18).all (fun i => diamondCost (7117 + i) = some (if i < 5 then 5 else 8)) = true := by decide
theorem diamondCostOk_iff (req : DiamondExchangeRequest) :
    diamondCostOk req = true ↔
      ∃ cost, diamondCost req.scrollItemId = some cost ∧ cost ≤ req.diamondCount := by
  unfold diamondCostOk
  cases h : diamondCost req.scrollItemId with
  | none => simp [h]
  | some cost => simp [h]
theorem diamondExchangeAllowed_iff (req : DiamondExchangeRequest) :
    diamondExchangeAllowed req = true ↔ diamondExchangeSpec req := by
  unfold diamondExchangeAllowed diamondCostOk diamondExchangeSpec
  cases h : diamondCost req.scrollItemId with
  | none => simp [h]
  | some cost =>
    simp only [h]
    have hex : (∃ c, some cost = some c ∧ c ≤ req.diamondCount) ↔ cost ≤ req.diamondCount := by
      constructor
      · intro hh
        rcases hh with ⟨c, hc, hle⟩
        have hceq : c = cost := (Option.some.inj hc).symm
        rw [hceq] at hle
        exact hle
      · intro hle; exact ⟨cost, rfl, hle⟩
    rw [hex]
    simp only [Bool.and_eq_true, decide_eq_true_eq]
    simp only [and_assoc]

def validDiamondRequest : DiamondExchangeRequest where
  npcId := 7006
  scrollItemId := 7117
  nearbyTalkingNpc := true
  actorBusy := false
  diamondCount := 5
  scrollStackExists := false
  currentScrollAmount := 0
  freeSlotAvailable := true
  currentLoad := 0
  maxLoad := 100
  scrollMass := 10
  diamondMass := 10

theorem diamondExchange_allowed_basic : diamondExchangeAllowed validDiamondRequest = true := by decide
theorem diamondExchange_missing_npc :
    diamondExchangeAllowed { validDiamondRequest with npcId := 7007 } = false := by decide
theorem diamondExchange_missing_recipe :
    diamondExchangeAllowed { validDiamondRequest with scrollItemId := 7116 } = false := by decide
theorem diamondExchange_too_few_diamonds :
    diamondExchangeAllowed { validDiamondRequest with diamondCount := 4 } = false := by decide
theorem diamondExchange_busy :
    diamondExchangeAllowed { validDiamondRequest with actorBusy := true } = false := by decide
theorem diamondExchange_not_nearby :
    diamondExchangeAllowed { validDiamondRequest with nearbyTalkingNpc := false } = false := by decide
theorem diamondExchange_no_slot :
    diamondExchangeAllowed { validDiamondRequest with freeSlotAvailable := false } = false := by decide
theorem diamondExchange_existing_stack_no_slot_needed :
    diamondExchangeAllowed { validDiamondRequest with scrollStackExists := true, freeSlotAvailable := false } = true := by decide
theorem diamondExchange_stack_overflow :
    diamondExchangeAllowed { validDiamondRequest with scrollStackExists := true, currentScrollAmount := 2147483647 } = false := by decide
theorem diamondExchange_weight_heavy :
    diamondExchangeAllowed { validDiamondRequest with currentLoad := 100, scrollMass := 50, diamondMass := 10 } = false := by decide
theorem diamondExchange_weight_boundary :
    diamondExchangeAllowed { validDiamondRequest with currentLoad := 60, maxLoad := 100, scrollMass := 50, diamondMass := 10 } = true := by decide
theorem diamondExchange_weight_nonpositive_delta :
    diamondExchangeAllowed { validDiamondRequest with currentLoad := 100, maxLoad := 100, scrollMass := 5, diamondMass := 10 } = true := by decide
theorem diamondExchange_cost8 :
    diamondExchangeAllowed { validDiamondRequest with scrollItemId := 7122, diamondCount := 8 } = true := by decide
theorem diamondExchange_cost8_too_few :
    diamondExchangeAllowed { validDiamondRequest with scrollItemId := 7122, diamondCount := 7 } = false := by decide

theorem diamondExchange_known :
    diamondExchange validDiamondRequest =
      { ok := true, diamondsAfter := 0, scrollStackAfter := 1, cost := 5 } := by decide
theorem diamondExchange_known_existing_stack :
    diamondExchange { validDiamondRequest with scrollStackExists := true, currentScrollAmount := 7 } =
      { ok := true, diamondsAfter := 0, scrollStackAfter := 8, cost := 5 } := by decide
theorem diamondExchange_rejected_unchanged :
    diamondExchange { validDiamondRequest with diamondCount := 4 } =
      { ok := false, diamondsAfter := 4, scrollStackAfter := 0, cost := 0 } := by decide
theorem diamondExchange_missing_recipe_unchanged :
    diamondExchange { validDiamondRequest with scrollItemId := 7116 } =
      { ok := false, diamondsAfter := 5, scrollStackAfter := 0, cost := 0 } := by decide
theorem diamondExchange_conserves {req : DiamondExchangeRequest} {out : DiamondExchangeOutcome}
    (h : diamondExchange req = out) (hok : out.ok = true) :
    diamondExchangeConserves req.diamondCount out.diamondsAfter
      (if req.scrollStackExists then req.currentScrollAmount else 0)
      out.scrollStackAfter out.cost = true := by
  unfold diamondExchange at h
  cases hc : diamondCost req.scrollItemId with
  | none =>
    simp only [hc] at h
    rw [← h] at hok
    simp at hok
  | some cost =>
    by_cases ha : diamondExchangeAllowed req = true
    · simp only [hc, ha, if_true] at h
      subst h
      have hallow := (diamondExchangeAllowed_iff req).mp ha
      rcases hallow with ⟨_, hcost, _, _, _, _, _⟩
      rcases hcost with ⟨c', hc', hle⟩
      rw [hc] at hc'
      have hceq : cost = c' := by simpa using hc'
      subst hceq
      unfold diamondExchangeConserves
      simp only [Bool.and_eq_true, decide_eq_true_eq]
      constructor
      · omega
      · simp
    · have ha' : diamondExchangeAllowed req = false := by
        cases h : diamondExchangeAllowed req <;> simp_all
      simp only [hc, ha', if_false] at h
      rw [← h] at hok
      simp at hok

/-! ## Extractable container schema and roll proofs -/

theorem extractableGroupValid_iff (g : ExtractableGroup) :
    extractableGroupValid g = true ↔
      g.chanceTenths ≤ 1000 ∧
      (match g.single with
       | some p => g.items = [] ∧ 0 < p.1 ∧ 0 < p.2
       | none => ∀ p ∈ g.items, 0 < p.1 ∧ 0 < p.2) := by
  unfold extractableGroupValid
  cases g.single with
  | none =>
    simp [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true]
  | some p =>
    simp [Bool.and_eq_true, decide_eq_true_eq]
theorem extractableEntryValid_iff (groups : List ExtractableGroup) :
    extractableEntryValid groups = true ↔
      (groups.map (fun g => g.chanceTenths)).sum ≤ 1000 ∧
      ∀ g ∈ groups, extractableGroupValid g = true := by
  unfold extractableEntryValid
  simp [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true]
theorem extractableEntryValid_sum_le_100 (groups : List ExtractableGroup)
    (h : extractableEntryValid groups = true) :
    (groups.map (fun g => g.chanceTenths)).sum ≤ 1000 := by
  exact (extractableEntryValid_iff groups).mp h |>.1
theorem extractableEntryValid_group (groups : List ExtractableGroup)
    (h : extractableEntryValid groups = true) {g : ExtractableGroup} (hg : g ∈ groups) :
    extractableGroupValid g = true := by
  exact (extractableEntryValid_iff groups).mp h |>.2 g hg
theorem rollOfMilli_known :
    rollOfMilli 0 = 0 ∧ rollOfMilli 100 = 10 ∧ rollOfMilli 110 = 11 ∧
    rollOfMilli 600 = 60 ∧ rollOfMilli 610 = 61 ∧ rollOfMilli 999 = 99 := by decide
theorem rollOfMilli_le_99 {rngMilli : Nat} (h : rngMilli ≤ 999) : rollOfMilli rngMilli ≤ 99 := by
  unfold rollOfMilli; omega

def extractSampleGroups : List ExtractableGroup :=
  [ { single := some (1000, 1), items := [], chanceTenths := 100 },
    { single := some (1001, 1), items := [], chanceTenths := 200 },
    { single := some (1002, 1), items := [], chanceTenths := 300 } ]

theorem extractSampleGroups_valid : extractableEntryValid extractSampleGroups = true := by decide
theorem rollProducts_sample_zero : rollProducts 0 extractSampleGroups = [(1000, 1)] := by decide
theorem rollProducts_sample_first_upper : rollProducts 10 extractSampleGroups = [(1000, 1)] := by decide
theorem rollProducts_sample_second_lower : rollProducts 11 extractSampleGroups = [(1001, 1)] := by decide
theorem rollProducts_sample_third_upper : rollProducts 60 extractSampleGroups = [(1002, 1)] := by decide
theorem rollProducts_sample_no_match : rollProducts 61 extractSampleGroups = [] := by decide
theorem rollProducts_sample_max : rollProducts 99 extractSampleGroups = [] := by decide
theorem rollProducts_nil (roll : Nat) : rollProducts roll [] = [] := rfl
theorem rollProducts_no_match_empty (roll : Nat) (groups : List ExtractableGroup)
    (h : rollProductsFrom 0 roll groups = []) : rollProducts roll groups = [] := h
theorem rollProducts_single_positive (g : ExtractableGroup) (roll : Nat)
    (hgate : rollInGroup 0 roll g = true) (p : Nat × Nat) (hp : g.single = some p)
    (hpos : 0 < p.1 ∧ 0 < p.2) :
    rollProducts roll (g :: []) = [p] := by
  unfold rollProducts rollProductsFrom
  simp [hgate, hp, hpos]

end C4Spec.Proofs.Manor
