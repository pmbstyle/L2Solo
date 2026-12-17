import C4Spec.Party

/-! # Chronicle 4 party reward proofs (reference model v2.1)

Proofs for the internal provisional canonical party model (DEC-25):
10-entry bonus table ending at 1.72 with empty/>9 fallback, >=20 low-level
bonus-count exclusion, pool-before-bonus + truncated shares + remainder,
channel independence, and nested-truncation post-share order. Runtime f64
parity and the frozen 1.71/2500/cutoff runtime remain tested-only/clean-core
follow-up. -/

namespace C4Spec.Proofs.Party

open C4Spec.Party

-- ## Truncation helper

theorem truncRat_natCast (n : Nat) : truncRat (n : Rat) = n := by
  unfold truncRat
  rw [← Rat.intCast_natCast n, Rat.floor_intCast]
  rfl

theorem truncRat_zero : truncRat 0 = 0 := by simpa using truncRat_natCast 0

theorem truncRat_nonneg (x : Rat) : 0 ≤ truncRat x := Nat.zero_le _

theorem truncRat_div_one (n : Nat) : truncRat (((n : Nat) : Rat) / 1) = n := by
  have h : (((n : Nat) : Rat) / 1) = (n : Rat) := by grind
  rw [h, truncRat_natCast]

theorem truncRat_mul_one (n : Nat) : truncRat ((n : Rat) * 1) = n := by
  rw [Rat.mul_one, truncRat_natCast]

theorem truncRat_of_bounds {x : Rat} {n : Nat} (h1 : (n : Rat) ≤ x)
    (h2 : x < (n : Rat) + 1) : truncRat x = n := by
  unfold truncRat
  have hl : (n : Int) ≤ x.floor := (Rat.le_floor_iff).mpr h1
  have hu : x.floor < (n : Int) + 1 := by
    rw [Rat.floor_lt_iff]
    push_cast
    exact h2
  have heq : x.floor = (n : Int) := by omega
  rw [heq]
  rfl

-- ## Bonus table

theorem partyBonusPct_known :
    partyBonusPct 0 = 100 ∧ partyBonusPct 1 = 100 ∧ partyBonusPct 2 = 130 ∧
      partyBonusPct 3 = 139 ∧ partyBonusPct 4 = 150 ∧ partyBonusPct 5 = 154 ∧
      partyBonusPct 6 = 158 ∧ partyBonusPct 7 = 163 ∧ partyBonusPct 8 = 167 ∧
      partyBonusPct 9 = 172 := by decide

theorem partyBonus_known :
    partyBonus 0 = 1 ∧ partyBonus 1 = 1 ∧ partyBonus 2 = 13 / 10 ∧
      partyBonus 3 = 139 / 100 ∧ partyBonus 4 = 3 / 2 ∧ partyBonus 5 = 77 / 50 ∧
      partyBonus 6 = 79 / 50 ∧ partyBonus 7 = 163 / 100 ∧ partyBonus 8 = 167 / 100 ∧
      partyBonus 9 = 43 / 25 := by
  unfold partyBonus partyBonusPct; grind

theorem partyBonus_of_gt_nine {count : Nat} (h : 9 < count) : partyBonus count = 1 := by
  unfold partyBonus
  have hc : count = 0 ∨ 9 < count := Or.inr h
  rw [ite_eq_left hc]

theorem partyBonusWithRate_empty (r : Rat) : partyBonusWithRate 0 r = 1 := by
  unfold partyBonusWithRate; simp

theorem partyBonusWithRate_of_gt_nine {count : Nat} (h : 9 < count) (r : Rat) :
    partyBonusWithRate count r = 1 := by
  unfold partyBonusWithRate
  have hc : count = 0 ∨ 9 < count := Or.inr h
  rw [ite_eq_left hc]

theorem partyBonusWithRate_of_valid {count : Nat} (h1 : 1 ≤ count) (h9 : count ≤ 9)
    (r : Rat) : partyBonusWithRate count r = r * ((partyBonusPct count : Rat) / 100) := by
  unfold partyBonusWithRate
  have hc : ¬ (count = 0 ∨ 9 < count) := by omega
  rw [ite_eq_right hc]

theorem partyBonusWithRate_two (r : Rat) : partyBonusWithRate 2 r = r * (13 / 10) := by
  rw [partyBonusWithRate_of_valid (by decide) (by decide)]
  unfold partyBonusPct; grind

theorem partyBonusWithRate_nine (r : Rat) : partyBonusWithRate 9 r = r * (43 / 25) := by
  rw [partyBonusWithRate_of_valid (by decide) (by decide)]
  unfold partyBonusPct; grind

-- ## Low-level bonus-count exclusion and bonus index

theorem lowLevelCount_known :
    lowLevelCount [] = 0 ∧ lowLevelCount [40, 40] = 0 ∧
      lowLevelCount [40, 20] = 1 ∧ lowLevelCount [40, 19] = 1 ∧
      lowLevelCount [30, 10, 10] = 2 ∧ lowLevelCount [40, 21] = 0 := by decide

theorem bonusIndex_known :
    bonusIndex [] = 0 ∧ bonusIndex [40, 40] = 2 ∧ bonusIndex [40, 20] = 1 ∧
      bonusIndex [40, 19] = 1 ∧ bonusIndex [30, 10, 10] = 1 := by decide

theorem lowLevelCount_single (level : Nat) : lowLevelCount [level] = 0 := by
  unfold lowLevelCount maxLevelIn normalizedLevel
  simp

theorem lowLevelCount_empty : lowLevelCount [] = 0 := by decide

theorem weightTotal_known :
    weightTotal [40, 20] = 2000 ∧ weightTotal [40, 40] = 3200 ∧
      weightTotal [30, 10, 10] = 1100 := by decide

theorem lowLevel_still_in_weightTotal :
    weightTotal [40, 20] = levelWeight 40 + levelWeight 20 := by decide

theorem partyBonusForLevels_empty (r : Rat) : partyBonusForLevels [] r = 1 := by
  unfold partyBonusForLevels; simp

theorem partyBonusForLevels_gt_nine {levels : List Nat} (h : 9 < levels.length) (r : Rat) :
    partyBonusForLevels levels r = 1 := by
  unfold partyBonusForLevels
  have hc : levels.length = 0 ∨ 9 < levels.length := Or.inr h
  rw [ite_eq_left hc]

theorem partyBonusForLevels_single (level : Nat) (r : Rat) :
    partyBonusForLevels [level] r = r := by
  have hll : lowLevelCount [level] = 0 := lowLevelCount_single level
  have hidx : bonusIndex [level] = 1 := by unfold bonusIndex; rw [hll]; rfl
  unfold partyBonusForLevels
  have hc : ¬ ([level].length = 0 ∨ 9 < [level].length) := by simp
  rw [ite_eq_right hc, hidx]
  unfold partyBonusPct; grind

theorem partyBonusForLevels_known (r : Rat) :
    partyBonusForLevels [40, 40] r = r * (13 / 10) ∧
      partyBonusForLevels [40, 20] r = r ∧
      partyBonusForLevels [40, 21] r = r * (13 / 10) ∧
      partyBonusForLevels [30, 10, 10] r = r ∧
      partyBonusForLevels [40, 40, 40, 40, 40, 40, 40, 40, 40] r = r * (43 / 25) ∧
      partyBonusForLevels [40, 40, 40, 40, 40, 40, 40, 40, 40, 40] r = 1 := by
  have h1 : lowLevelCount [40, 40] = 0 := by decide
  have h2 : lowLevelCount [40, 20] = 1 := by decide
  have h3 : lowLevelCount [40, 21] = 0 := by decide
  have h4 : lowLevelCount [30, 10, 10] = 2 := by decide
  have h5 : lowLevelCount [40, 40, 40, 40, 40, 40, 40, 40, 40] = 0 := by decide
  have i1 : bonusIndex [40, 40] = 2 := by unfold bonusIndex; rw [h1]; rfl
  have i2 : bonusIndex [40, 20] = 1 := by unfold bonusIndex; rw [h2]; rfl
  have i3 : bonusIndex [40, 21] = 2 := by unfold bonusIndex; rw [h3]; rfl
  have i4 : bonusIndex [30, 10, 10] = 1 := by unfold bonusIndex; rw [h4]; rfl
  have i5 : bonusIndex [40, 40, 40, 40, 40, 40, 40, 40, 40] = 9 := by unfold bonusIndex; rw [h5]; rfl
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold partyBonusForLevels; rw [ite_eq_right (by decide), i1]; unfold partyBonusPct; grind
  · unfold partyBonusForLevels; rw [ite_eq_right (by decide), i2]; unfold partyBonusPct; grind
  · unfold partyBonusForLevels; rw [ite_eq_right (by decide), i3]; unfold partyBonusPct; grind
  · unfold partyBonusForLevels; rw [ite_eq_right (by decide), i4]; unfold partyBonusPct; grind
  · unfold partyBonusForLevels; rw [ite_eq_right (by decide), i5]; unfold partyBonusPct; grind
  · unfold partyBonusForLevels; rw [ite_eq_left (by decide)]

-- ## Pool, truncated shares, remainder

theorem rewardPool_zero_den (base : Rat) (damage : Nat) : rewardPool base damage 0 = 0 := by
  unfold rewardPool; simp

theorem rewardPool_one (base : Rat) : rewardPool base 1 1 = base := by
  unfold rewardPool; grind

theorem truncShares_length (levels : List Nat) (pool : Rat) (r : Rat) :
    (truncShares levels pool r).length = levels.length := by
  simp [truncShares]

theorem remainderCount_eq_of_ge {pool : Rat} {shares : List Nat}
    (h : shares.sum ≥ truncRat pool) : remainderCount pool shares = 0 := by
  unfold remainderCount
  have hle : ¬ truncRat pool > shares.sum := by omega
  rw [ite_eq_right hle]

theorem remainderCount_eq_of_pos {pool : Rat} {shares : List Nat}
    (h : shares.sum < truncRat pool) : remainderCount pool shares = truncRat pool - shares.sum := by
  unfold remainderCount
  rw [ite_eq_left h]

theorem remainderCount_le_target (pool : Rat) (shares : List Nat) :
    remainderCount pool shares ≤ truncRat pool := by
  unfold remainderCount
  dsimp only
  split
  · omega
  · exact Nat.zero_le _

theorem addOneAt_length (idx : Nat) : ∀ xs : List Nat, (addOneAt idx xs).length = xs.length
  | [] => rfl
  | x :: xs => by
      unfold addOneAt
      by_cases h : idx = 0
      · simp [h]
      · simp [h, addOneAt_length (idx - 1) xs]

theorem applyPicks_length (picks : List Nat) (acc : List Nat) :
    (applyPicks picks acc).length = acc.length := by
  unfold applyPicks
  induction picks generalizing acc with
  | nil => rfl
  | cons p ps ih =>
      simp only [List.foldl_cons]
      rw [ih, addOneAt_length]

theorem distributeRemainder_length (members rem : Nat) (rolls base : List Nat) :
    (distributeRemainder members rem rolls base).length = base.length := by
  unfold distributeRemainder
  split
  · rfl
  · exact applyPicks_length _ base

theorem distributeRemainder_zero (members : Nat) (rolls base : List Nat) :
    distributeRemainder members 0 rolls base = base := by
  unfold distributeRemainder
  split
  · rfl
  · simp [applyPicks]

theorem allocateShares_length (levels : List Nat) (pool : Rat) (r : Rat) (rolls : List Nat) :
    (allocateShares levels pool r rolls).length = levels.length := by
  unfold allocateShares
  rw [distributeRemainder_length, truncShares_length]

-- ## Post-share nested-truncation pipeline

theorem gapDivisor_le_five {member killed : Nat} (h : member ≤ killed + 5) :
    gapDivisor member killed = 1 := by
  have hgap : Nat.min 78 (if killed ≤ member then member - killed else 0) ≤ 5 := by
    by_cases hk : killed ≤ member
    · rw [ite_eq_left hk]
      exact Nat.le_trans (Nat.min_le_right _ _) (by omega)
    · rw [ite_eq_right hk]
      exact Nat.le_trans (Nat.min_le_right _ _) (Nat.zero_le 5)
  unfold gapDivisor
  simp [hgap]

theorem gapDivisor_known :
    gapDivisor 46 40 = 6 / 5 ∧ gapDivisor 45 40 = 1 ∧
      gapDivisor 40 40 = 1 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold gapDivisor
    simp
  · exact gapDivisor_le_five (by omega)
  · exact gapDivisor_le_five (by omega)

theorem overhitMultiplier_false (ok maxHp : Rat) :
    overhitMultiplier false ok maxHp = 1 := by
  unfold overhitMultiplier; simp

theorem overhitMultiplier_known :
    overhitMultiplier true 10 100 = 11 / 10 ∧
      overhitMultiplier true 25 100 = 5 / 4 ∧
      overhitMultiplier true 100 100 = 5 / 4 ∧
      overhitMultiplier false 100 100 = 1 := by
  unfold overhitMultiplier
  refine ⟨?_, ?_, ?_, ?_⟩ <;> grind

theorem postShareExp_basic : postShareExp 100 40 40 false 0 1 1 1 = 100 := by
  unfold postShareExp
  dsimp only
  rw [gapDivisor_known.2.2, overhitMultiplier_false]
  simp only [truncRat_div_one, truncRat_mul_one]

theorem postShareSp_basic : postShareSp 100 40 40 1 1 = 100 := by
  unfold postShareSp
  dsimp only
  rw [gapDivisor_known.2.2]
  simp only [truncRat_div_one, truncRat_mul_one]

theorem postShareExp_gap_then_truncate : postShareExp 120 46 40 false 0 1 1 1 = 100 := by
  have hg : gapDivisor 46 40 = 6 / 5 := gapDivisor_known.1
  unfold postShareExp
  dsimp only
  rw [hg]
  rw [overhitMultiplier_false]
  have h1 : truncRat (((120 : Nat) : Rat) / (6 / 5)) = 100 := by
    have h : (((120 : Nat) : Rat) / (6 / 5)) = ((100 : Nat) : Rat) := by grind
    rw [h]
    exact truncRat_natCast 100
  simp only [h1, truncRat_mul_one]

theorem postShareExp_overhit_exp_only :
    postShareExp 100 40 40 true 10 100 1 1 = 110 ∧
      postShareSp 100 40 40 1 1 = 100 := by
  constructor
  · have hg : gapDivisor 40 40 = 1 := gapDivisor_known.2.2
    have hm : overhitMultiplier true 10 100 = 11 / 10 := overhitMultiplier_known.1
    unfold postShareExp
    dsimp only
    rw [hg, hm]
    have h2 : truncRat (((100 : Nat) : Rat) * (11 / 10)) = 110 := by
      have h : (((100 : Nat) : Rat) * (11 / 10)) = ((110 : Nat) : Rat) := by grind
      rw [h]
      exact truncRat_natCast 110
    simp only [truncRat_div_one, h2, truncRat_mul_one]
  · exact postShareSp_basic

theorem postShareSp_expMul_applies :
    postShareSp 100 40 40 1 (1 / 2) = 50 ∧
      postShareSp 100 40 40 1 1 = 100 := by
  constructor
  · unfold postShareSp
    dsimp only
    rw [gapDivisor_known.2.2]
    have h : ((100 : Nat) : Rat) * (1 / 2) = ((50 : Nat) : Rat) := by grind
    simp only [truncRat_div_one, truncRat_mul_one, h, truncRat_natCast]
  · exact postShareSp_basic

-- ## Party scope

theorem rewardScopeLevels_eq (partyLevels channelLevels : List Nat) :
    rewardScopeLevels partyLevels channelLevels = partyLevels := rfl

theorem scope_channel_independent (partyLevels channelLevels : List Nat) (r : Rat) :
    scopeBonus partyLevels channelLevels r = scopeBonus partyLevels [] r := rfl

theorem scope_lowLevel_channel_independent (partyLevels channelLevels : List Nat) :
    scopeLowLevelCount partyLevels channelLevels = scopeLowLevelCount partyLevels [] := rfl

theorem scope_weight_channel_independent (partyLevels channelLevels : List Nat) :
    scopeWeightTotal partyLevels channelLevels = scopeWeightTotal partyLevels [] := rfl

theorem commandChannelWeight_zero (channelLevels : List Nat) :
    commandChannelWeight channelLevels = 0 := by
  unfold commandChannelWeight
  induction channelLevels with
  | nil => rfl
  | cons c cs ih => simp [List.map, List.sum_cons, ih]

theorem rewardPipelineLevels_eq (kind : RewardNpcKind) (partyLevels channelLevels : List Nat) :
    rewardPipelineLevels kind partyLevels channelLevels = partyLevels := rfl

theorem raidBoss_uses_party_pipeline (partyLevels channelLevels : List Nat) :
    rewardPipelineLevels RewardNpcKind.raidBoss partyLevels channelLevels =
      rewardPipelineLevels RewardNpcKind.ordinary partyLevels channelLevels := rfl

theorem scope_allocateShares_length (partyLevels channelLevels : List Nat) (pool r : Rat)
    (rolls : List Nat) :
    (scopeAllocateShares partyLevels channelLevels pool r rolls).length = partyLevels.length := by
  unfold scopeAllocateShares
  rw [allocateShares_length, rewardScopeLevels_eq]

end C4Spec.Proofs.Party
