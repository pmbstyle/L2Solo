import C4Spec.SevenSigns
import C4Spec.Proofs.Economy

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.SevenSigns


open C4Spec.SevenSigns C4Spec.Economy C4Spec.Proofs.Economy

-- Test/helper player constructor for contribution/convert cases.
private abbrev pSide (side credit contribution : Nat) : SsPlayer :=
  { side := side, sealId := 1, credit := credit, bonus := 0, count := 0, contribution := contribution }

/-! Clean-room proofs for the Seven Signs rules. Every theorem is audited in
`C4Spec/CheckAxioms.lean`. -/

theorem stoneValue_blue : stoneValue 6360 = 3 := by decide
theorem stoneValue_green : stoneValue 6361 = 5 := by decide
theorem stoneValue_red : stoneValue 6362 = 10 := by decide
theorem stoneValue_unknown : stoneValue 6363 = 0 := by decide
theorem contributionReward_red5 : contributionReward 6362 5 = 50 := by decide
theorem contributionReward_zero : contributionReward 6360 0 = 0 := by decide
theorem contributionAllowed_iff (current reward limit : Nat) :
    contributionAllowed current reward limit = true ↔ current + reward ≤ limit := by
  unfold contributionAllowed; simp
theorem contributionAllowed_at_limit : contributionAllowed 400000 600000 1000000 = true := by decide
theorem contributionAllowed_over_limit : contributionAllowed 400000 600001 1000000 = false := by decide

theorem stonesForTeam_zero_total : stonesForTeam 0 0 = 0 := by decide
theorem stonesForTeam_raw_zero : stonesForTeam 0 5 = 0 := by decide
theorem stonesForTeam_equal : stonesForTeam 5 5 = 500 := by decide
theorem stonesForTeam_one_one : stonesForTeam 1 1 = 500 := by decide
theorem stonesForTeam_one_two : stonesForTeam 1 2 = 250 := by decide
theorem stonesForTeam_one_three : stonesForTeam 1 3 = 166 := by decide
theorem stonesForTeam_two_three : stonesForTeam 2 3 = 333 := by decide
theorem stonesForTeam_three_two : stonesForTeam 3 2 = 750 := by decide
theorem stonesForTeam_three_six : stonesForTeam 3 6 = 250 := by decide
theorem stonesForTeam_half_rounds_up : stonesForTeam 1 6 = 83 := by decide

theorem ownerThreshold_retain : ownerThreshold true = 10 := by decide
theorem ownerThreshold_change : ownerThreshold false = 35 := by decide
theorem ownerForSeal_draw : ownerForSeal 0 1 0 100 = 0 := by decide
theorem ownerForSeal_no_seal : ownerForSeal 2 0 0 100 = 0 := by decide
theorem ownerForSeal_retain_10 : ownerForSeal 2 1 2 10 = 2 := by decide
theorem ownerForSeal_retain_9 : ownerForSeal 2 1 2 9 = 0 := by decide
theorem ownerForSeal_change_35 : ownerForSeal 2 1 1 35 = 2 := by decide
theorem ownerForSeal_change_34 : ownerForSeal 2 1 1 34 = 0 := by decide

theorem controls_iff (period winner sealOwner : Nat) :
    controls period winner sealOwner = true ↔
      period = VALIDATE ∧ winner ≠ 0 ∧ sealOwner = winner := by
  unfold controls
  constructor
  · intro h
    simp only [Bool.and_eq_true, decide_eq_true_eq] at h
    rcases h with ⟨⟨h1, h2⟩, h3⟩
    exact ⟨h1, h2, h3⟩
  · intro h
    rcases h with ⟨h1, h2, h3⟩
    simp [h1, h2, h3]
theorem controls_true : controls VALIDATE 2 2 = true := by decide
theorem controls_wrong_period : controls RESULTS 2 2 = false := by decide
theorem controls_draw : controls VALIDATE 0 0 = false := by decide

theorem accessible_no_side (period winner sealOwner : Nat) :
    accessible period winner sealOwner 0 = false := by
  unfold accessible; simp
theorem accessible_compete (winner sealOwner side : Nat) (h : side ≠ 0) :
    accessible COMPETE winner sealOwner side = true := by
  unfold accessible
  simp [h, COMPETE, VALIDATE]
theorem accessible_draw (sealOwner side : Nat) (h : side ≠ 0) :
    accessible VALIDATE 0 sealOwner side = true := by
  unfold accessible; simp [h]
theorem accessible_winner_controls : accessible VALIDATE 2 2 2 = true := by decide
theorem accessible_winner_no_control : accessible VALIDATE 2 1 2 = false := by decide
theorem accessible_loser : accessible VALIDATE 2 2 1 = false := by decide

theorem joinSideAllowed_castle_dawn : joinSideAllowed DAWN 1 1 2 = true := by decide
theorem joinSideAllowed_castle_dusk : joinSideAllowed DUSK 1 1 2 = false := by decide
theorem joinSideAllowed_noncastle_dusk : joinSideAllowed DUSK 0 1 2 = true := by decide
theorem joinSideAllowed_rank_one : joinSideAllowed DUSK 1 1 1 = true := by decide
theorem joinSideAllowed_rules_off : joinSideAllowed DUSK 1 0 2 = true := by decide
theorem joinAllowed_valid : joinAllowed COMPETE 0 DAWN 1 2 1 1 = true := by decide
theorem joinAllowed_wrong_period : joinAllowed VALIDATE 0 DAWN 1 2 1 1 = false := by decide
theorem joinAllowed_already_joined : joinAllowed COMPETE 1 DAWN 1 2 1 1 = false := by decide
theorem joinAllowed_rank_zero : joinAllowed COMPETE 0 DAWN 1 0 1 1 = false := by decide
theorem joinAllowed_castle_dusk : joinAllowed COMPETE 0 DUSK 1 2 1 1 = false := by decide
theorem joinAllowed_bad_seal : joinAllowed COMPETE 0 DAWN 4 2 1 1 = false := by decide

theorem dawnFeeApplies_noncastle_dawn : dawnFeeApplies DAWN 0 1 2 50000 = true := by decide
theorem dawnFeeApplies_castle_dawn : dawnFeeApplies DAWN 1 1 2 50000 = false := by decide
theorem dawnFeeApplies_rank_one : dawnFeeApplies DAWN 0 1 1 50000 = false := by decide
theorem dawnFeeApplies_rules_off : dawnFeeApplies DAWN 0 0 2 50000 = false := by decide
theorem dawnFeeApplies_iff (side castleClan castleRules rank fee : Nat) :
    dawnFeeApplies side castleClan castleRules rank fee = true ↔
      side = DAWN ∧ castleClan = 0 ∧ castleRules = 1 ∧ 2 ≤ rank ∧ 0 < fee := by
  unfold dawnFeeApplies; simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem claimAllowed_iff (period winner side playerSide : Nat) :
    claimAllowed period winner side playerSide = true ↔
      period = VALIDATE ∧ winner ≠ 0 ∧ side = winner ∧ playerSide = side := by
  unfold claimAllowed; simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem claimAllowed_winner : claimAllowed VALIDATE 2 2 2 = true := by decide
theorem claimAllowed_loser : claimAllowed VALIDATE 2 1 1 = false := by decide
theorem claimAllowed_wrong_period : claimAllowed RESULTS 2 2 2 = false := by decide
theorem claimAllowed_draw : claimAllowed VALIDATE 0 0 0 = false := by decide
theorem claimAllowed_side_zero : claimAllowed VALIDATE 2 0 0 = false := by decide
theorem claimAllowed_player_side_mismatch : claimAllowed VALIDATE 2 2 1 = false := by decide
theorem claimAward_eq (credit bonus : Nat) : claimAward credit bonus = credit + bonus := rfl
theorem claimAward_zero_bonus (credit : Nat) : claimAward credit 0 = credit := by
  unfold claimAward; omega

theorem marketOpen_iff (period : Nat) :
    marketOpen period = true ↔ period = RESULTS ∨ period = VALIDATE := by
  unfold marketOpen; simp [Bool.or_eq_true]
theorem marketOpen_results : marketOpen RESULTS = true := by decide
theorem marketOpen_validate : marketOpen VALIDATE = true := by decide
theorem marketOpen_compete : marketOpen COMPETE = false := by decide
theorem marketOpen_prepare : marketOpen PREPARE = false := by decide
theorem cashAllowed_one : cashAllowed RESULTS 1 = true := by decide
theorem cashAllowed_zero : cashAllowed VALIDATE 0 = false := by decide
theorem cashAllowed_max : cashAllowed VALIDATE 2147483647 = true := by decide
theorem cashAllowed_over_max : cashAllowed VALIDATE 2147483648 = false := by decide
theorem cashAllowed_closed : cashAllowed COMPETE 5 = false := by decide

theorem strifeTaxLimit_known : strifeTaxLimit 0 = 15 ∧ strifeTaxLimit DUSK = 5 ∧ strifeTaxLimit DAWN = 25 := by decide
theorem strifeTaxLimit_matches_economy_known :
    strifeTaxLimit 0 = taxLimitPct 0 ∧ strifeTaxLimit 1 = taxLimitPct 1 ∧
    strifeTaxLimit 2 = taxLimitPct 2 := by decide
theorem taxLimitPct_known_from_seven_signs : taxLimitPct 0 = 15 ∧ taxLimitPct 1 = 5 ∧ taxLimitPct 2 = 25 := by
  exact taxLimitPct_known_values

theorem certificateAllowed_290 : certificateAllowed COMPETE 1 0 290 = true := by decide
theorem certificateAllowed_291 : certificateAllowed COMPETE 1 0 291 = false := by decide
theorem certificateAllowed_310 : certificateAllowed COMPETE 1 0 310 = false := by decide
theorem certificateAllowed_wrong_period : certificateAllowed RESULTS 1 0 0 = false := by decide
theorem certificateAllowed_siege_active : certificateAllowed COMPETE 1 1 0 = false := by decide
theorem certificateAllowed_rules_off : certificateAllowed COMPETE 0 0 0 = false := by decide

theorem festivalPoints_eq : festivalPoints = [60, 70, 100, 120, 150] := rfl
theorem festivalFees_eq : festivalFees = [2700, 4500, 9000, 13500, 18000] := rfl
theorem bracketMaxLevels_eq : bracketMaxLevels = [31, 42, 53, 64, 99] := rfl
theorem stoneCountForFee_2700_blue : stoneCountForFee 2700 3 = 900 := by decide
theorem stoneCountForFee_2700_green : stoneCountForFee 2700 5 = 540 := by decide
theorem stoneCountForFee_2700_red : stoneCountForFee 2700 10 = 270 := by decide
theorem stoneCountForFee_zero_value : stoneCountForFee 2700 0 = 0 := by decide

theorem pauseMs_normal : pauseMs 0 = 900000 := by decide
theorem pauseMs_accel_10 : pauseMs 10 = 30000 := by decide
theorem pauseMs_accel_100 : pauseMs 100 = 300000 := by decide
theorem pauseMs_clamped : pauseMs 1000 = 900000 := by decide

theorem nextPeriod_prepare : nextPeriod PREPARE = COMPETE := by decide
theorem nextPeriod_compete : nextPeriod COMPETE = RESULTS := by decide
theorem nextPeriod_results : nextPeriod RESULTS = VALIDATE := by decide
theorem nextPeriod_validate : nextPeriod VALIDATE = PREPARE := by decide

theorem potShare_eq (pot members : Nat) : potShare pot members = (if members = 0 then 0 else pot / members) := rfl
theorem potShare_zero_members (pot : Nat) : potShare pot 0 = 0 := by
  unfold potShare; simp
theorem potShare_remainder (pot members : Nat) :
    potShare pot members * members ≤ pot := by
  unfold potShare
  split
  · omega
  · exact Nat.div_mul_le_self pot members

/-! ## Seven Signs join, exchange, claim, carry-over and cycle proofs -/

theorem joinSideAllowed_iff (side castleClan castleRules rank : Nat) :
    joinSideAllowed side castleClan castleRules rank = true ↔
      (castleRules = 1 ∧ 2 ≤ rank → (castleClan = 1 → side = DAWN)) := by
  unfold joinSideAllowed
  by_cases h : castleRules = 1 ∧ 2 ≤ rank
  · have hb : (castleRules = 1 && 2 ≤ rank) = true := by
      have h1 : castleRules = 1 := h.1
      have h2 : 2 ≤ rank := h.2
      simp [h1, h2]
    rw [hb]
    simp only [if_true]
    by_cases hc : castleClan = 1
    · simp [hc, h, decide_eq_true_eq]
    · simp [hc, h]
  · have hb : (castleRules = 1 && 2 ≤ rank) = false := by
      by_cases h1 : castleRules = 1
      · have h2 : ¬ (2 ≤ rank) := fun h2 => h ⟨h1, h2⟩
        have h1d : decide (castleRules = 1) = true := by simp [h1]
        have h2d : decide (2 ≤ rank) = false := by simp [h2]
        simp [h1d, h2d]
      · have h1d : decide (castleRules = 1) = false := by simp [h1]
        simp [h1d]
    rw [hb]
    simp [h]
theorem ite_chain6_ok {C : Type} [DecidableEq C] {c1 c2 c3 c4 c5 c6 : Prop}
    [Decidable c1] [Decidable c2] [Decidable c3] [Decidable c4] [Decidable c5] [Decidable c6]
    {ok e1 e2 e3 e4 e5 e6 : C}
    (h1 : e1 ≠ ok) (h2 : e2 ≠ ok) (h3 : e3 ≠ ok) (h4 : e4 ≠ ok) (h5 : e5 ≠ ok) (h6 : e6 ≠ ok) :
    (if c1 then e1 else if c2 then e2 else if c3 then e3 else if c4 then e4 else
      if c5 then e5 else if c6 then e6 else ok) = ok ↔
      ¬ c1 ∧ ¬ c2 ∧ ¬ c3 ∧ ¬ c4 ∧ ¬ c5 ∧ ¬ c6 := by
  by_cases a1 : c1 <;> by_cases a2 : c2 <;> by_cases a3 : c3 <;> by_cases a4 : c4 <;>
    by_cases a5 : c5 <;> by_cases a6 : c6 <;> simp_all

theorem joinAllowed_iff (period existingSide side sealId rank castleClan castleRules : Nat) :
    joinAllowed period existingSide side sealId rank castleClan castleRules = true ↔
      period = COMPETE ∧ existingSide = 0 ∧ (side = DUSK ∨ side = DAWN) ∧
      (sealId = AVARICE ∨ sealId = GNOSIS ∨ sealId = STRIFE) ∧ 1 ≤ rank ∧
      joinSideAllowed side castleClan castleRules rank = true := by
  unfold joinAllowed; simp
theorem joinCheck_ok_iff (period existingSide side sealId rank castleClan castleRules : Nat) :
    joinCheck period existingSide side sealId rank castleClan castleRules = .ok ↔
      joinAllowed period existingSide side sealId rank castleClan castleRules = true := by
  unfold joinCheck
  rw [ite_chain6_ok (C := JoinCode)
    (c1 := period ≠ COMPETE) (c2 := existingSide ≠ 0)
    (c3 := side ≠ DUSK ∧ side ≠ DAWN)
    (c4 := sealId ≠ AVARICE ∧ sealId ≠ GNOSIS ∧ sealId ≠ STRIFE)
    (c5 := rank < 1)
    (c6 := castleRules = 1 ∧ 2 ≤ rank ∧ castleClan = 1 ∧ side ≠ DAWN)
    (e1 := .wrongPeriod) (e2 := .alreadyJoined) (e3 := .invalidSide)
    (e4 := .invalidSeal) (e5 := .rankTooLow) (e6 := .castleDawnRequired) (ok := .ok)
    (by decide) (by decide) (by decide) (by decide) (by decide) (by decide)]
  rw [joinAllowed_iff]
  constructor
  · intro h
    rcases h with ⟨a1, a2, a3, a4, a5, a6⟩
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
    · by_cases h : period = COMPETE
      · exact h
      · exact absurd h a1
    · by_cases h : existingSide = 0
      · exact h
      · exact absurd h a2
    · by_cases hd : side = DUSK
      · exact Or.inl hd
      · by_cases hw : side = DAWN
        · exact Or.inr hw
        · exact absurd ⟨hd, hw⟩ a3
    · by_cases ha : sealId = AVARICE
      · exact Or.inl ha
      · by_cases hg : sealId = GNOSIS
        · exact Or.inr (Or.inl hg)
        · by_cases hs : sealId = STRIFE
          · exact Or.inr (Or.inr hs)
          · exact absurd ⟨ha, hg, hs⟩ a4
    · omega
    · have h6' : castleRules = 1 ∧ 2 ≤ rank → (castleClan = 1 → side = DAWN) := by
        intro hh hcl
        by_cases hsd : side = DAWN
        · exact hsd
        · exact absurd ⟨hh.1, hh.2, hcl, hsd⟩ a6
      exact (joinSideAllowed_iff side castleClan castleRules rank).mpr h6'
  · intro h
    rcases h with ⟨hp, he, hs, hseal, hr, hjs⟩
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro hcon; exact hcon hp
    · intro hcon; exact hcon he
    · intro hcon; rcases hs with hs | hs
      · exact hcon.1 hs
      · exact hcon.2 hs
    · intro hcon; rcases hseal with hs | hs | hs
      · exact hcon.1 hs
      · exact hcon.2.1 hs
      · exact hcon.2.2 hs
    · omega
    · intro hcon
      have himp := (joinSideAllowed_iff side castleClan castleRules rank).mp hjs
      exact hcon.2.2.2 (himp ⟨hcon.1, hcon.2.1⟩ hcon.2.2.1)
theorem joinCheck_valid : joinCheck COMPETE 0 DAWN AVARICE 2 1 1 = .ok := by decide
theorem joinCheck_wrong_period : joinCheck VALIDATE 0 DAWN AVARICE 2 1 1 = .wrongPeriod := by decide
theorem joinCheck_already_joined : joinCheck COMPETE 1 DAWN AVARICE 2 1 1 = .alreadyJoined := by decide
theorem joinCheck_invalid_side : joinCheck COMPETE 0 0 AVARICE 2 1 1 = .invalidSide := by decide
theorem joinCheck_invalid_seal : joinCheck COMPETE 0 DAWN 4 2 1 1 = .invalidSeal := by decide
theorem joinCheck_rank_zero : joinCheck COMPETE 0 DAWN AVARICE 0 1 1 = .rankTooLow := by decide
theorem joinCheck_castle_dusk : joinCheck COMPETE 0 DUSK AVARICE 2 1 1 = .castleDawnRequired := by decide
theorem joinCheck_castle_dawn : joinCheck COMPETE 0 DAWN AVARICE 2 1 1 = .ok := by decide
theorem joinCheck_noncastle_dusk : joinCheck COMPETE 0 DUSK AVARICE 2 0 1 = .ok := by decide
theorem joinCheck_rank_one_castle_rules_off :
    joinCheck COMPETE 0 DUSK AVARICE 1 1 1 = .ok := by decide
theorem joinCheck_rank_one_castle_rules_on :
    joinCheck COMPETE 0 DUSK AVARICE 1 1 1 = .ok ∧
    joinCheck COMPETE 0 DAWN AVARICE 1 1 1 = .ok := by decide

theorem dawnFeeItems_known :
    dawnFeeItems false false 50000 = [(57, 50000)] ∧
    dawnFeeItems false true 50000 = [(6388, 1)] ∧
    dawnFeeItems false false 0 = [] ∧
    dawnFeeItems true false 50000 = [] := by decide
theorem dawnFeeItems_nil_iff (castleClan certificate : Bool) (fee : Nat) :
    dawnFeeItems castleClan certificate fee = [] ↔ castleClan = true ∨ fee = 0 := by
  unfold dawnFeeItems
  by_cases hc : castleClan = true
  · simp [hc]
  · have hc' : castleClan = false := by cases castleClan <;> simp_all
    by_cases hf : fee = 0
    · simp [hc', hf]
    · have hpos : 0 < fee := by omega
      cases certificate <;> simp [hc', hpos, hf]
theorem dawnFeeItems_certificate (fee : Nat) (h : 0 < fee) :
    dawnFeeItems false true fee = [(6388, 1)] := by
  unfold dawnFeeItems; simp [h]
theorem dawnFeeItems_adena (fee : Nat) (h : 0 < fee) :
    dawnFeeItems false false fee = [(57, fee)] := by
  unfold dawnFeeItems; simp [h]
theorem dawnFeeItems_castle (certificate : Bool) (fee : Nat) :
    dawnFeeItems true certificate fee = [] := by
  unfold dawnFeeItems; simp
theorem joinedPlayer_fields (side sealId : Nat) :
    (joinedPlayer emptyPlayer side sealId).side = side ∧
    (joinedPlayer emptyPlayer side sealId).sealId = sealId ∧
    (joinedPlayer emptyPlayer side sealId).credit = 0 ∧
    (joinedPlayer emptyPlayer side sealId).bonus = 0 ∧
    (joinedPlayer emptyPlayer side sealId).count = 0 ∧
    (joinedPlayer emptyPlayer side sealId).contribution = 0 := by
  simp [joinedPlayer, emptyPlayer]
theorem joinedPlayer_preserves_carry (p : SsPlayer) (side sealId : Nat) :
    (joinedPlayer p side sealId).credit = p.credit ∧
      (joinedPlayer p side sealId).bonus = p.bonus ∧
      (joinedPlayer p side sealId).count = p.count ∧
      (joinedPlayer p side sealId).side = side ∧
      (joinedPlayer p side sealId).sealId = sealId ∧
      (joinedPlayer p side sealId).contribution = 0 := by
  simp [joinedPlayer]
theorem joinedPlayer_second_join_rejected :
    joinCheck COMPETE DUSK DUSK AVARICE 2 0 1 = .alreadyJoined ∧
    joinCheck COMPETE DAWN DAWN AVARICE 2 0 1 = .alreadyJoined := by decide

theorem amountValid_iff (value : Nat) :
    amountValid value = true ↔ 0 < value ∧ value ≤ 2147483647 := by
  unfold amountValid; simp
theorem amountValid_known :
    amountValid 0 = false ∧ amountValid 1 = true ∧
    amountValid 2147483647 = true ∧ amountValid 2147483648 = false := by decide

theorem stoneValid_iff (itemId : Nat) :
    stoneValid itemId = true ↔ itemId = 6360 ∨ itemId = 6361 ∨ itemId = 6362 := by
  unfold stoneValid stoneValue
  by_cases h1 : itemId = 6360
  · subst h1; simp
  · by_cases h2 : itemId = 6361
    · subst h2; simp
    · by_cases h3 : itemId = 6362
      · subst h3; simp
      · simp [h1, h2, h3]
theorem stoneValid_known :
    stoneValid 6360 = true ∧ stoneValid 6361 = true ∧ stoneValid 6362 = true ∧
      stoneValid 6363 = false ∧ stoneValid 0 = false := by decide
theorem contributeAllowed_iff (period : Nat) (p : SsPlayer) (side itemId count limit : Nat) :
    contributeAllowed period p side itemId count limit = true ↔
      period = COMPETE ∧ p.side = side ∧ side ≠ 0 ∧ stoneValid itemId = true ∧
      0 < count ∧ count ≤ 2147483647 ∧
      0 < stoneValue itemId * count ∧ stoneValue itemId * count ≤ 2147483647 ∧
      p.contribution + stoneValue itemId * count ≤ limit ∧
      0 < p.credit + stoneValue itemId * count ∧
      p.credit + stoneValue itemId * count ≤ 2147483647 := by
  unfold contributeAllowed stoneValid contributionAllowed contributionReward amountValid
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem contributeAllowed_red5_ok :
    contributeAllowed COMPETE (pSide 1 0 0) 1 6362 5 1000000 = true := by decide
theorem contributeAllowed_at_limit :
    contributeAllowed COMPETE (pSide 1 999950 999950) 1 6362 5 1000000 = true := by decide
theorem contributeAllowed_over_limit :
    contributeAllowed COMPETE (pSide 1 999951 999951) 1 6362 5 1000000 = false := by decide
theorem contributeAllowed_wrong_period :
    contributeAllowed RESULTS (pSide 1 0 0) 1 6362 5 1000000 = false := by decide
theorem contributeAllowed_zero_count :
    contributeAllowed COMPETE (pSide 1 0 0) 1 6362 0 1000000 = false := by decide
theorem contributeAllowed_over_i32 :
    contributeAllowed COMPETE (pSide 1 0 0) 1 6362 2147483648 1000000 = false := by decide
theorem contributeAllowed_wrong_side :
    contributeAllowed COMPETE (pSide 1 0 0) 2 6362 5 1000000 = false := by decide
theorem contributeAllowed_missing_side :
    contributeAllowed COMPETE (pSide 1 0 0) 0 6362 5 1000000 = false := by decide
theorem contributeAllowed_unknown_item :
    contributeAllowed COMPETE (pSide 1 0 0) 1 6363 5 1000000 = false := by decide
theorem contributeAllowed_credit_overflow :
    contributeAllowed COMPETE (pSide 1 2147483647 0) 1 6362 5 1000000 = false := by decide
theorem applyContribute_fields (itemId count : Nat) (p : SsPlayer) :
    (applyContribute itemId count p).count = p.count + count ∧
    (applyContribute itemId count p).contribution = p.contribution + stoneValue itemId * count ∧
    (applyContribute itemId count p).credit = p.credit + stoneValue itemId * count ∧
    (applyContribute itemId count p).side = p.side ∧
    (applyContribute itemId count p).sealId = p.sealId := by
  unfold applyContribute contributionReward; simp

theorem convertReward_known :
    convertReward 6362 5 = 50 ∧ convertReward 6361 2 = 10 ∧
    convertReward 6360 3 = 9 ∧ convertReward 9999 3 = 0 := by decide
theorem convertAllowed_iff (period winner : Nat) (p : SsPlayer) (side itemId count : Nat) :
    convertAllowed period winner p side itemId count = true ↔
      p.side = side ∧ side ≠ 0 ∧ period = VALIDATE ∧ winner ≠ 0 ∧ side = winner ∧
      stoneValid itemId = true ∧ 0 < count ∧ count ≤ 2147483647 ∧
      0 < stoneValue itemId * count ∧ stoneValue itemId * count ≤ 2147483647 := by
  unfold convertAllowed claimAllowed convertReward contributionReward stoneValid amountValid
  simp only [Bool.and_eq_true, decide_eq_true_eq]
  constructor <;> intro h <;> simp_all [and_assoc, and_left_comm, and_comm]
theorem convertAllowed_winner :
    convertAllowed VALIDATE 1 (pSide 1 0 0) 1 6362 5 = true := by decide
theorem convertAllowed_loser :
    convertAllowed VALIDATE 2 (pSide 1 0 0) 1 6362 5 = false := by decide
theorem convertAllowed_wrong_period :
    convertAllowed RESULTS 1 (pSide 1 0 0) 1 6362 5 = false := by decide
theorem convertAllowed_draw :
    convertAllowed VALIDATE 0 (pSide 0 0 0) 0 6362 5 = false := by decide
theorem convertAllowed_unknown_item :
    convertAllowed VALIDATE 1 (pSide 1 0 0) 1 6363 5 = false := by decide
theorem convertAllowed_wrong_side :
    convertAllowed VALIDATE 1 (pSide 2 0 0) 1 6362 5 = false := by decide

theorem claimPayout_iff (credit bonus a : Nat) :
    claimPayout credit bonus = some a ↔
      a = credit + bonus ∧ 0 < credit + bonus ∧ credit + bonus ≤ 2147483647 := by
  unfold claimPayout
  by_cases h : 0 < credit + bonus ∧ credit + bonus ≤ 2147483647
  · have h' : (if 0 < credit + bonus ∧ credit + bonus ≤ 2147483647 then some (credit + bonus) else none) =
        some (credit + bonus) := by simp [h]
    rw [h']
    constructor
    · intro heq
      exact ⟨(Option.some.inj heq).symm, h.1, h.2⟩
    · intro hh; rw [hh.1]
  · have h' : (if 0 < credit + bonus ∧ credit + bonus ≤ 2147483647 then some (credit + bonus) else none) = none := by simp [h]
    rw [h']
    simp [h]
theorem claimPayout_known :
    claimPayout 100 50 = some 150 ∧ claimPayout 0 0 = none ∧
    claimPayout 2147483647 0 = some 2147483647 ∧
    claimPayout 2147483647 1 = none := by decide
theorem applyClaim_eq_some (p : SsPlayer) {award : Nat}
    (h : claimPayout p.credit p.bonus = some award) :
    applyClaim p = some ({ p with credit := 0, bonus := 0, count := 0 }, award) := by
  unfold applyClaim; simp [h]
theorem applyClaim_eq_none (p : SsPlayer) (h : claimPayout p.credit p.bonus = none) :
    applyClaim p = none := by
  unfold applyClaim; simp [h]
theorem applyClaim_known :
    applyClaim { side := 2, sealId := 1, credit := 100, bonus := 50, count := 3, contribution := 40 } =
      some ({ side := 2, sealId := 1, credit := 0, bonus := 0, count := 0, contribution := 40 }, 150) := by decide
theorem applyClaim_empty_award :
    applyClaim { side := 2, sealId := 1, credit := 0, bonus := 0, count := 3, contribution := 40 } = none := by decide

theorem cashTake_eq (n : Nat) : cashTake n = [(5575, n)] := rfl
theorem cashGive_eq (n : Nat) : cashGive n = [(57, n)] := rfl
theorem cash_conservation (n : Nat) :
    (cashTake n).map (fun p => p.2) = (cashGive n).map (fun p => p.2) := by
  simp [cashTake, cashGive]
theorem cashAllowed_iff (period count : Nat) :
    cashAllowed period count = true ↔
      (period = RESULTS ∨ period = VALIDATE) ∧ 0 < count ∧ count ≤ 2147483647 := by
  unfold cashAllowed marketOpen
  simp [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, and_assoc]
theorem cashAllowed_known :
    cashAllowed RESULTS 1 = true ∧ cashAllowed VALIDATE 2147483647 = true ∧
    cashAllowed RESULTS 0 = false ∧ cashAllowed COMPETE 5 = false := by decide

theorem carryPlayer_iff (p : SsPlayer) (q : SsPlayer) :
    carryPlayer p = some q ↔
      (0 < p.credit ∨ 0 < p.bonus) ∧ q =
        { side := 0, sealId := 0, credit := p.credit, bonus := p.bonus, count := p.count,
          contribution := 0 } := by
  unfold carryPlayer
  by_cases h : 0 < p.credit ∨ 0 < p.bonus
  · simp [h, Option.some.injEq, eq_comm]
  · simp [h]
theorem carryPlayer_dropped (p : SsPlayer) :
    carryPlayer p = none ↔ p.credit = 0 ∧ p.bonus = 0 := by
  unfold carryPlayer
  by_cases h : 0 < p.credit ∨ 0 < p.bonus
  · have h' : ¬ (p.credit = 0 ∧ p.bonus = 0) := by omega
    simp [h, h']
  · have h' : p.credit = 0 ∧ p.bonus = 0 := by omega
    simp [h, h']
theorem carryPlayer_fields (p q : SsPlayer) (h : carryPlayer p = some q) :
    q.side = 0 ∧ q.sealId = 0 ∧ q.credit = p.credit ∧ q.bonus = p.bonus ∧
    q.count = p.count ∧ q.contribution = 0 ∧ (0 < p.credit ∨ 0 < p.bonus) := by
  rw [carryPlayer_iff] at h
  rcases h with ⟨hp, rfl⟩
  exact ⟨rfl, rfl, rfl, rfl, rfl, rfl, hp⟩
theorem advanceToPrepare_cycle (cycle winner : Nat) (owners : List Nat) (players : List SsPlayer) :
    (advanceToPrepare cycle winner owners players).1 = cycle + 1 := rfl
theorem advanceToPrepare_winner (cycle winner : Nat) (owners : List Nat) (players : List SsPlayer) :
    (advanceToPrepare cycle winner owners players).2.1 = NONE := rfl
theorem advanceToPrepare_owners (cycle winner : Nat) (owners : List Nat) (players : List SsPlayer) :
    (advanceToPrepare cycle winner owners players).2.2.1 = owners.map (fun _ => 0) := rfl
theorem advanceToPrepare_players (cycle winner : Nat) (owners : List Nat) (players : List SsPlayer) :
    (advanceToPrepare cycle winner owners players).2.2.2 = players.filterMap carryPlayer := rfl

theorem advanceValidate_nonvalidate (st : CycleState) (h : st.period ≠ VALIDATE) :
    advanceValidate st = st := by
  unfold advanceValidate; simp [h]
theorem advanceValidate_cycle (st : CycleState) :
    (advanceValidate st).cycle = if st.period = VALIDATE then st.cycle + 1 else st.cycle := by
  unfold advanceValidate; split <;> simp_all
theorem advanceValidate_period (st : CycleState) :
    (advanceValidate st).period = if st.period = VALIDATE then PREPARE else st.period := by
  unfold advanceValidate; split <;> simp_all
theorem advanceValidate_winner (st : CycleState) :
    (advanceValidate st).winner = if st.period = VALIDATE then NONE else st.winner := by
  unfold advanceValidate; split <;> simp_all
theorem advanceValidate_owners (st : CycleState) :
    (advanceValidate st).owners = if st.period = VALIDATE then st.owners.map (fun _ => 0) else st.owners := by
  unfold advanceValidate; split <;> simp_all
theorem advanceValidate_records (st : CycleState) :
    (advanceValidate st).records = if st.period = VALIDATE then [] else st.records := by
  unfold advanceValidate; split <;> simp_all
theorem advanceValidate_certificates (st : CycleState) :
    (advanceValidate st).certificates = if st.period = VALIDATE then [] else st.certificates := by
  unfold advanceValidate; split <;> simp_all
theorem advanceValidate_players (st : CycleState) :
    (advanceValidate st).players = if st.period = VALIDATE then st.players.filterMap carryPlayer else st.players := by
  unfold advanceValidate; split <;> simp_all

theorem potDistributed_eq (pot members : Nat) :
    potDistributed pot members = potShare pot members * members := rfl
theorem potResidual_eq (pot members : Nat) :
    potResidual pot members = pot - potShare pot members * members := rfl
theorem potResidual_zero_members (pot : Nat) : potResidual pot 0 = pot := by
  simp [potResidual, potDistributed, potShare]
theorem pot_distribution_conservation (pot members : Nat) (hm : 0 < members) :
    potDistributed pot members + potResidual pot members = pot := by
  unfold potResidual potDistributed
  have hne : ¬ (members = 0) := by omega
  have hshare : potShare pot members = pot / members := by unfold potShare; simp [hne]
  rw [hshare]
  have hle : pot / members * members ≤ pot := Nat.div_mul_le_self pot members
  omega
theorem potResidual_lt_members (pot members : Nat) (hm : 0 < members) :
    potResidual pot members < members := by
  unfold potResidual potDistributed
  have hne : ¬ (members = 0) := by omega
  have hshare : potShare pot members = pot / members := by unfold potShare; simp [hne]
  rw [hshare]
  have hdm : pot / members * members + pot % members = pot := by
    rw [Nat.mul_comm]
    exact Nat.div_add_mod pot members
  have hmod := Nat.mod_lt pot hm
  omega

/-! ## Standings, seals and winner proofs -/

theorem teamMembersCount_nil (side : Nat) : teamMembersCount side [] = 0 := rfl
theorem teamRaw_nil (side : Nat) : teamRaw side [] = 0 := rfl
theorem teamRaw_cons (side : Nat) (p : SsPlayer) (ps : List SsPlayer) :
    teamRaw side (p :: ps) = (if p.side = side then p.contribution else 0) + teamRaw side ps := by
  unfold teamRaw teamMembers
  by_cases h : p.side = side
  · simp [List.filter_cons, h, List.map_cons, List.sum_cons]
  · simp [List.filter_cons, h, List.map_cons, List.sum_cons]
theorem teamRaw_ignores_count (side : Nat) (p : SsPlayer) (h : p.side = side) :
    teamRaw side [p] = p.contribution := by
  rw [teamRaw_cons]
  simp [h, teamRaw, teamMembers]
theorem teamMembers_count_known :
    teamMembersCount DAWN [{ side := DAWN, sealId := 1, credit := 0, bonus := 0, count := 0, contribution := 0 },
      { side := DUSK, sealId := 1, credit := 0, bonus := 0, count := 0, contribution := 0 }] = 1 := by decide
theorem teamVotes_known :
    teamVotes DAWN AVARICE [{ side := DAWN, sealId := AVARICE, credit := 0, bonus := 0, count := 0, contribution := 0 },
      { side := DAWN, sealId := GNOSIS, credit := 0, bonus := 0, count := 0, contribution := 0 }] = 1 := by decide
theorem festivalFor_nil (side : Nat) : festivalFor side [] = 0 := rfl
theorem festivalFor_known :
    festivalFor DAWN [some DAWN, none, some DAWN] = 160 ∧
    festivalFor DUSK [some DAWN, none, some DAWN] = 0 ∧
    festivalFor DUSK [some DUSK, some DAWN, none, some DUSK] = 180 := by decide
theorem percentForSeal_zero_members (votes : Nat) : percentForSeal votes 0 = 0 := by
  unfold percentForSeal; simp
theorem percentForSeal_known :
    percentForSeal 1 3 = 33 ∧ percentForSeal 2 3 = 66 ∧
    percentForSeal 1 2 = 50 ∧ percentForSeal 1 6 = 16 ∧
    percentForSeal 5 6 = 83 ∧ percentForSeal 0 5 = 0 := by decide
theorem percentForSeal_mono_votes {votes1 votes2 members : Nat} (h : votes1 ≤ votes2) :
    percentForSeal votes1 members ≤ percentForSeal votes2 members := by
  unfold percentForSeal
  by_cases hm : members = 0
  · simp [hm]
  · simp [hm]
    exact Nat.div_le_div_right (by omega)
theorem percentFor_known :
    percentFor DAWN AVARICE [{ side := DAWN, sealId := AVARICE, credit := 0, bonus := 0, count := 0, contribution := 0 },
      { side := DAWN, sealId := GNOSIS, credit := 0, bonus := 0, count := 0, contribution := 0 }] = 50 := by decide
theorem winnerOf_known :
    winnerOf 10 10 = NONE ∧ winnerOf 20 10 = DUSK ∧ winnerOf 10 20 = DAWN := by decide
theorem winnerOf_iff (duskTotal dawnTotal : Nat) :
    winnerOf duskTotal dawnTotal = NONE ↔ duskTotal = dawnTotal := by
  unfold winnerOf NONE DUSK DAWN
  by_cases h : duskTotal = dawnTotal
  · simp [h]
  · by_cases hlt : dawnTotal < duskTotal <;> simp [h, hlt]
theorem winnerOf_dusk_iff (duskTotal dawnTotal : Nat) :
    winnerOf duskTotal dawnTotal = DUSK ↔ dawnTotal < duskTotal := by
  unfold winnerOf NONE DUSK DAWN
  by_cases h : duskTotal = dawnTotal
  · have hlt : ¬ (dawnTotal < duskTotal) := by omega
    simp [h, hlt]
  · by_cases hlt : dawnTotal < duskTotal <;> simp [h, hlt]
theorem winnerOf_dawn_iff (duskTotal dawnTotal : Nat) :
    winnerOf duskTotal dawnTotal = DAWN ↔ duskTotal < dawnTotal := by
  unfold winnerOf NONE DUSK DAWN
  by_cases h : duskTotal = dawnTotal
  · have hlt : ¬ (dawnTotal < duskTotal) := by omega
    have hlt2 : ¬ (duskTotal < dawnTotal) := by omega
    simp [h, hlt, hlt2]
  · by_cases hlt : dawnTotal < duskTotal
    · have hlt2 : ¬ (duskTotal < dawnTotal) := by omega
      simp [h, hlt, hlt2]
    · have hlt2 : duskTotal < dawnTotal := by omega
      simp [h, hlt, hlt2]
theorem standingsFor_total (side : Nat) (players : List SsPlayer) (records : List (Option Nat)) :
    (standingsFor side players records).total =
      (standingsFor side players records).stones + (standingsFor side players records).festival := rfl
theorem standingsFor_members (side : Nat) (players : List SsPlayer) (records : List (Option Nat)) :
    (standingsFor side players records).members = teamMembersCount side players := rfl
theorem standingsFor_raw (side : Nat) (players : List SsPlayer) (records : List (Option Nat)) :
    (standingsFor side players records).raw = teamRaw side players := rfl
theorem standingsFor_festival (side : Nat) (players : List SsPlayer) (records : List (Option Nat)) :
    (standingsFor side players records).festival = festivalFor side records := rfl
theorem standingsFor_stones (side : Nat) (players : List SsPlayer) (records : List (Option Nat)) :
    (standingsFor side players records).stones =
      stonesForTeam (teamRaw side players) (teamRaw DUSK players + teamRaw DAWN players) := rfl
theorem winnerFrom_draw (players : List SsPlayer) (records : List (Option Nat))
    (h : (standingsFor DUSK players records).total = (standingsFor DAWN players records).total) :
    winnerFrom players records = NONE := by
  unfold winnerFrom; simp [winnerOf, h]
theorem winnerFrom_known : winnerFrom [] [] = NONE := by decide
theorem stonesForTeam_mono_raw {raw1 raw2 total : Nat} (h : raw1 ≤ raw2) :
    stonesForTeam raw1 total ≤ stonesForTeam raw2 total := by
  unfold stonesForTeam
  by_cases ht : total = 0
  · simp [ht]
  · simp [ht]
    exact Nat.div_le_div_right (by omega)

/-! ## Dungeon access and NPC gating -/

theorem dungeonNpcCanUse_known :
    dungeonNpcCanUse 8092 NONE 0 false false = true ∧
    dungeonNpcCanUse 8112 NONE 0 false false = true ∧
    dungeonNpcCanUse 8093 DAWN 0 false false = true ∧
    dungeonNpcCanUse 8111 DAWN DAWN true false = true ∧
    dungeonNpcCanUse 8111 DAWN DAWN false false = false ∧
    dungeonNpcCanUse 8113 DAWN DAWN true false = true ∧
    dungeonNpcCanUse 8126 DAWN DAWN false true = true ∧
    dungeonNpcCanUse 8126 DAWN DUSK false true = false ∧
    dungeonNpcCanUse 9999 DAWN DAWN true true = false := by decide
theorem dungeonAccess_bypass (period winner sealOwner side : Nat) :
    dungeonAccess false period winner sealOwner side = true := by
  unfold dungeonAccess; simp
theorem dungeonAccess_enforced (period winner sealOwner side : Nat) :
    dungeonAccess true period winner sealOwner side = accessible period winner sealOwner side := by
  unfold dungeonAccess; simp
theorem dungeonAccess_iff (restrictDungeons : Bool) (period winner sealOwner side : Nat) :
    dungeonAccess restrictDungeons period winner sealOwner side = true ↔
      restrictDungeons = false ∨ accessible period winner sealOwner side = true := by
  unfold dungeonAccess; cases restrictDungeons <;> simp
theorem accessible_iff (period winner sealOwner side : Nat) :
    accessible period winner sealOwner side = true ↔
      side ≠ 0 ∧ (period ≠ VALIDATE ∨ winner = 0 ∨
        (side = winner ∧ period = VALIDATE ∧ winner ≠ 0 ∧ sealOwner = winner)) := by
  unfold accessible controls
  by_cases hs : side = 0
  · simp [hs]
  · by_cases hp : period = VALIDATE
    · by_cases hw : winner = 0
      · simp [hs, hp, hw]
      · by_cases hsid : side = winner
        · by_cases hso : sealOwner = winner
          · simp [hs, hp, hw, hsid, hso]
          · simp [hs, hp, hw, hsid, hso]
        · simp [hs, hp, hw, hsid]
    · simp [hs, hp]

/-! ## Certificates, strife, record item and priest blessing proofs -/

theorem certificateAllowed_iff (period castleRules siegeActive issued : Nat) :
    certificateAllowed period castleRules siegeActive issued = true ↔
      period = COMPETE ∧ castleRules = 1 ∧ siegeActive = 0 ∧ issued + 10 ≤ 300 := by
  unfold certificateAllowed
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem certificateAllowed_known :
    certificateAllowed COMPETE 1 0 290 = true ∧ certificateAllowed COMPETE 1 0 291 = false ∧
    certificateAllowed COMPETE 1 0 310 = false ∧ certificateAllowed RESULTS 1 0 0 = false ∧
    certificateAllowed COMPETE 1 1 0 = false ∧ certificateAllowed COMPETE 0 0 0 = false := by decide
theorem applyCertificate_ok (period castleRules siegeActive : Nat) (st : CertState)
    (h : certificateAllowed period castleRules siegeActive st.issued = true) :
    applyCertificate period castleRules siegeActive st = { issued := st.issued + 10 } := by
  unfold applyCertificate; simp [h]
theorem applyCertificate_reject (period castleRules siegeActive : Nat) (st : CertState)
    (h : certificateAllowed period castleRules siegeActive st.issued = false) :
    applyCertificate period castleRules siegeActive st = st := by
  unfold applyCertificate; simp [h]
theorem applyCertificate_at_290 :
    applyCertificate COMPETE 1 0 { issued := 290 } = { issued := 300 } := by decide
theorem applyCertificate_cap :
    applyCertificate COMPETE 1 0 { issued := 300 } = { issued := 300 } := by decide
theorem applyCertificate_291 :
    applyCertificate COMPETE 1 0 { issued := 291 } = { issued := 291 } := by decide
theorem certificate_batch_constants :
    certificateTake = [(57, 10000)] ∧ certificateGive = [(6388, 10)] := by decide
theorem certificate_substitutes_dawn_fee :
    dawnFeeItems false true 50000 = [(6388, 1)] := by decide

theorem strifeActive_iff (period winner strifeOwner : Nat) :
    strifeActive period winner strifeOwner = true ↔
      period = VALIDATE ∧ winner ≠ 0 ∧ strifeOwner = winner := by
  unfold strifeActive; exact controls_iff period winner strifeOwner
theorem strifeTaxLimit_values :
    strifeTaxLimit NONE = 15 ∧ strifeTaxLimit DUSK = 5 ∧ strifeTaxLimit DAWN = 25 := by decide
theorem strifeDoorDamage_known :
    strifeDoorDamage 100 DAWN = 91 ∧ strifeDoorDamage 100 DUSK = 125 ∧
    strifeDoorDamage 100 NONE = 100 ∧ strifeDoorDamage 0 DAWN = 1 ∧
    strifeDoorDamage 0 DUSK = 1 ∧ strifeDoorDamage 0 NONE = 1 := by decide
theorem strifeDoorDamage_dawn_stronger :
    strifeDoorDamage 100 DAWN < strifeDoorDamage 100 DUSK := by decide
theorem strifeDoorDamage_min_one (damage strife : Nat) : 1 ≤ strifeDoorDamage damage strife := by
  unfold strifeDoorDamage
  split
  · exact Nat.le_max_left _ _
  · split <;> exact Nat.le_max_left _ _
theorem strifeDoorDamage_mono_damage (a b strife : Nat) (h : a ≤ b) :
    strifeDoorDamage a strife ≤ strifeDoorDamage b strife := by
  unfold strifeDoorDamage
  by_cases hD : strife = DAWN
  · simp only [if_pos hD]
    exact Nat.max_le.mpr ⟨Nat.le_max_left 1 ((20 * b + 11) / 22),
      Nat.le_trans (Nat.div_le_div_right (by omega)) (Nat.le_max_right 1 ((20 * b + 11) / 22))⟩
  · simp only [if_neg hD]
    by_cases hK : strife = DUSK
    · simp only [if_pos hK]
      exact Nat.max_le.mpr ⟨Nat.le_max_left 1 ((10 * b + 4) / 8),
        Nat.le_trans (Nat.div_le_div_right (by omega)) (Nat.le_max_right 1 ((10 * b + 4) / 8))⟩
    · simp only [if_neg hK]
      exact Nat.max_le.mpr ⟨Nat.le_max_left 1 b, Nat.le_trans h (Nat.le_max_right 1 b)⟩
theorem strifeMercenaryIds_dawn_length : (strifeMercenaryIds DAWN).length = 10 := by decide
theorem strifeMercenaryIds_dusk_length : (strifeMercenaryIds DUSK).length = 10 := by decide
theorem strifeMercenaryIds_none : strifeMercenaryIds NONE = [] := by decide
theorem strifeMercenaryIds_total :
    (strifeMercenaryIds DAWN).length + (strifeMercenaryIds DUSK).length = 20 := by decide
theorem strifeMercenaryIds_dawn_head : (strifeMercenaryIds DAWN).head? = some 12722 := by decide
theorem strifeMercenaryIds_dusk_head : (strifeMercenaryIds DUSK).head? = some 12752 := by decide
theorem strifeMercenaryIds_disjoint :
    (strifeMercenaryIds DAWN).all (fun id => !(strifeMercenaryIds DUSK).contains id) = true := by decide

theorem recordBuyCode_iff (inv : RecordInventory) :
    recordBuyCode inv = .ok ↔ 500 ≤ inv.adena ∧ inv.freeSlots ≠ 0 := by
  unfold recordBuyCode
  by_cases h : inv.adena < 500
  · have h' : ¬ (500 ≤ inv.adena) := by omega
    simp [h, h']
  · have h' : 500 ≤ inv.adena := by omega
    by_cases hs : inv.freeSlots = 0 <;> simp [h, h', hs]
theorem recordBuyCode_known :
    recordBuyCode { adena := 499, freeSlots := 1, items5707 := 0 } = .insufficientAdena ∧
    recordBuyCode { adena := 500, freeSlots := 0, items5707 := 0 } = .noInventorySlot ∧
    recordBuyCode { adena := 500, freeSlots := 1, items5707 := 0 } = .ok ∧
    recordBuyCode { adena := 499, freeSlots := 0, items5707 := 0 } = .insufficientAdena := by decide
theorem recordBuy_eq_some (inv : RecordInventory)
    (h : recordBuyCode inv = .ok) :
    recordBuy inv = some { adena := inv.adena - 500, freeSlots := inv.freeSlots - 1, items5707 := inv.items5707 + 1 } := by
  unfold recordBuy; simp [h]
theorem recordBuy_eq_none (inv : RecordInventory)
    (h : recordBuyCode inv ≠ .ok) : recordBuy inv = none := by
  unfold recordBuy; simp [h]
theorem recordBuy_known :
    recordBuy { adena := 500, freeSlots := 1, items5707 := 0 } =
      some { adena := 0, freeSlots := 0, items5707 := 1 } ∧
    recordBuy { adena := 499, freeSlots := 1, items5707 := 0 } = none ∧
    recordBuy { adena := 500, freeSlots := 0, items5707 := 0 } = none := by decide
theorem recordBuy_insufficient_none :
    recordBuy { adena := 499, freeSlots := 1, items5707 := 2 } = none := by decide
theorem recordBuy_no_slot_none :
    recordBuy { adena := 500, freeSlots := 0, items5707 := 2 } = none := by decide
theorem recordBuy_partial_adena :
    recordBuy { adena := 501, freeSlots := 1, items5707 := 0 } =
      some { adena := 1, freeSlots := 0, items5707 := 1 } := by decide
theorem recordUse_page (inv : RecordInventory) : (recordUse inv).2 = 1 := rfl
theorem recordUse_state_unchanged (inv : RecordInventory) : (recordUse inv).1 = inv := rfl

theorem priestEffectDurationMs_eq : priestEffectDurationMs = 1200000 := rfl
theorem priestEffectDurationMs_minutes :
    priestEffectDurationMs = 20 * 60 * 1000 := by decide
theorem priestEffect_known :
    priestEffect VALIDATE true true true false true 400 = some 4365 ∧
    priestEffect VALIDATE true true true false false 400 = some 4364 ∧
    priestEffect VALIDATE true true false false true 400 = some 4362 ∧
    priestEffect VALIDATE true true false false false 400 = some 4361 ∧
    priestEffect VALIDATE false true true false true 400 = none ∧
    priestEffect VALIDATE true true true true true 400 = none ∧
    priestEffect VALIDATE true true true false true 501 = none ∧
    priestEffect VALIDATE true true true false true 500 = some 4365 ∧
    priestEffect RESULTS true true true false true 400 = none ∧
    priestEffect VALIDATE true false true false true 400 = none := by decide
theorem priestEffect_isSome_iff (period : Nat) (controlsGnosis registered isWinnerSide
    alreadyHas mage : Bool) (distance : Nat) :
    (priestEffect period controlsGnosis registered isWinnerSide alreadyHas mage distance).isSome ↔
      period = VALIDATE ∧ controlsGnosis = true ∧ registered = true ∧ alreadyHas = false ∧
      distance ≤ 500 := by
  unfold priestEffect
  by_cases h1 : period = VALIDATE
  · by_cases h2 : controlsGnosis = true
    · by_cases h3 : registered = true
      · by_cases h4 : alreadyHas = false
        · by_cases h5 : distance ≤ 500
          · have h5' : ¬ (500 < distance) := by omega
            cases isWinnerSide <;> cases mage <;> simp [h1, h2, h3, h4, h5, h5']
          · have h5' : 500 < distance := by omega
            simp [h1, h2, h3, h4, h5, h5']
        · have h4' : alreadyHas = true := by cases alreadyHas <;> simp_all
          simp [h1, h2, h3, h4, h4']
      · have h3' : registered = false := by cases registered <;> simp_all
        simp [h1, h2, h3, h3']
    · have h2' : controlsGnosis = false := by cases controlsGnosis <;> simp_all
      simp [h1, h2, h2']
  · simp [h1]
theorem applyPriestEffect_keeps_existing (period : Nat) (controlsGnosis registered
    isWinnerSide mage : Bool) (distance : Nat) (active : Option Nat) (h : active.isSome) :
    applyPriestEffect period controlsGnosis registered isWinnerSide mage distance active = active := by
  cases active with
  | none => simp at h
  | some existing => rfl
theorem applyPriestEffect_none (period : Nat) (controlsGnosis registered isWinnerSide
    mage : Bool) (distance : Nat) :
    applyPriestEffect period controlsGnosis registered isWinnerSide mage distance none =
      priestEffect period controlsGnosis registered isWinnerSide false mage distance := rfl
theorem applyPriestEffect_applies (period : Nat) (controlsGnosis registered isWinnerSide
    mage : Bool) (distance : Nat) {effectId : Nat}
    (h : priestEffect period controlsGnosis registered isWinnerSide false mage distance = some effectId) :
    applyPriestEffect period controlsGnosis registered isWinnerSide mage distance none = some effectId := by
  unfold applyPriestEffect; simp [h]
theorem applyPriestEffect_at_most_one (period : Nat) (controlsGnosis registered isWinnerSide
    mage : Bool) (distance : Nat) (active : Option Nat) :
    (applyPriestEffect period controlsGnosis registered isWinnerSide mage distance active).isSome →
    active.isSome ∨
      (priestEffect period controlsGnosis registered isWinnerSide false mage distance).isSome := by
  intro h
  cases active with
  | none => exact Or.inr h
  | some existing => exact Or.inl rfl

/-! ## Mammon table schema, NPC gating and forge proofs -/

theorem storeRowValid_iff (r : MammonStoreRow) :
    storeRowValid r = true ↔ 0 < r.product ∧ r.currency = 5575 ∧ 0 < r.price := by
  unfold storeRowValid
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem smithRowValid_iff (r : SmithRow) :
    smithRowValid r = true ↔ 0 < r.to ∧ 0 < r.fromId ∧ r.to ≠ r.fromId ∧
      (r.hasPrice = true → r.currency = 5575 ∧ 0 < r.price) ∧
      (r.hasPrice = false → r.price = 0) := by
  unfold smithRowValid
  by_cases hp : r.hasPrice = true
  · simp [hp, Bool.and_eq_true, decide_eq_true_eq, and_assoc]
  · have hpf : r.hasPrice = false := by
      cases h : r.hasPrice
      · rfl
      · exact absurd h hp
    simp [hpf, Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem mammonTablesValid_implies (t : MammonTables) (h : mammonTablesValid t = true) :
    t.store.length = 28 ∧ t.merchantCount = 73 ∧ t.travel.length = 14 ∧
    t.unsealRows.length = 68 ∧ t.upgradeRows.length = 3033 ∧ t.mercenaryCount = 20 := by
  unfold mammonTablesValid at h
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true] at h
  rcases h with ⟨⟨⟨⟨⟨⟨⟨⟨⟨ha, hb⟩, hc⟩, hd⟩, he⟩, hf⟩, _⟩, _⟩, _⟩, _⟩
  exact ⟨ha, hb, hc, hd, he, hf⟩
theorem mammonNpcUsable_known :
    mammonNpcUsable 8092 NONE 0 false false = true ∧
    mammonNpcUsable 8112 NONE 0 false false = true ∧
    mammonNpcUsable 8111 DAWN DAWN true false = true ∧
    mammonNpcUsable 8111 DAWN DAWN false false = false ∧
    mammonNpcUsable 8126 DAWN DAWN false true = true ∧
    mammonNpcUsable 8126 DAWN DUSK false true = false ∧
    mammonNpcUsable 8093 DAWN 0 false false = true ∧
    mammonNpcUsable 9999 DAWN DAWN true true = false := by decide
theorem storePurchaseAllowed_iff (count : Nat) :
    storePurchaseAllowed count = true ↔ 0 < count ∧ count ≤ 1000 := by
  unfold storePurchaseAllowed; simp
theorem storePurchaseAllowed_known :
    storePurchaseAllowed 0 = false ∧ storePurchaseAllowed 1 = true ∧
    storePurchaseAllowed 1000 = true ∧ storePurchaseAllowed 1001 = false := by decide
theorem forgeLoadOk_none (currentLoad heldMass targetMass : Nat) :
    forgeLoadOk currentLoad heldMass targetMass none = true := rfl
theorem forgeLoadOk_some_iff (currentLoad heldMass targetMass limit : Nat) :
    forgeLoadOk currentLoad heldMass targetMass (some limit) = true ↔
      (currentLoad : Int) + (targetMass : Int) - (heldMass : Int) ≤ (limit : Int) := by
  unfold forgeLoadOk; simp
theorem forgeLoadOk_known :
    forgeLoadOk 100 50 40 (some 100) = true ∧
    forgeLoadOk 100 10 50 (some 100) = false ∧
    forgeLoadOk 10 50 10 (some 10) = true ∧
    forgeLoadOk 100 10 50 none = true := by decide
theorem forgeAllowed_iff (isUnseal : Bool) (currentLoad targetMass : Nat)
    (maxLoad : Option Nat) (held : ForgeHeld) (row : SmithRow) :
    forgeAllowed isUnseal currentLoad targetMass maxLoad held row = true ↔
      held.selfId = row.fromId ∧ held.equipped = false ∧ held.petLocked = false ∧
      (isUnseal = true ∨ held.enchantLevel = 0) ∧
      forgeLoadOk currentLoad held.mass targetMass maxLoad = true := by
  unfold forgeAllowed
  simp [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, Bool.not_eq_true', and_assoc]

def rowUnseal : SmithRow :=
  { to := 6373, fromId := 6674, hasPrice := true, currency := 5575, price := 1072500 }
def rowUpgrade : SmithRow :=
  { to := 86, fromId := 156, hasPrice := true, currency := 5575, price := 282000 }
def held6674 : ForgeHeld :=
  { selfId := 6674, enchantLevel := 5, equipped := false, petLocked := false, mass := 50 }
def held156Plus1 : ForgeHeld :=
  { selfId := 156, enchantLevel := 1, equipped := false, petLocked := false, mass := 10 }
def held156Zero : ForgeHeld :=
  { selfId := 156, enchantLevel := 0, equipped := false, petLocked := false, mass := 10 }
theorem smithRowValid_samples :
    smithRowValid rowUnseal = true ∧ smithRowValid rowUpgrade = true := by decide
theorem forge_unseal_ok :
    forgeAllowed true 100 40 (some 100) held6674 rowUnseal = true := by decide
theorem forge_unseal_keeps_enchant :
    (applyForge true held6674 rowUnseal).to = 6373 ∧
    (applyForge true held6674 rowUnseal).priceAA = 1072500 ∧
    (applyForge true held6674 rowUnseal).enchantAfter = 5 := by decide
theorem forge_upgrade_zero_ok :
    forgeAllowed false 70 40 (some 100) held156Zero rowUpgrade = true := by decide
theorem forge_upgrade_nonzero_refused :
    forgeAllowed false 70 40 (some 100) held156Plus1 rowUpgrade = false := by decide
theorem forge_wrong_item_refused :
    forgeAllowed false 70 40 (some 100) held6674 rowUpgrade = false := by decide
theorem forge_too_heavy_refused :
    forgeAllowed false 100 50 (some 100) held156Zero rowUpgrade = false := by decide
theorem forge_load_reject :
    forgeLoadOk 100 10 50 (some 100) = false := by decide
theorem forge_upgrade_yields_zero :
    (applyForge false held156Zero rowUpgrade).to = 86 ∧
    (applyForge false held156Zero rowUpgrade).priceAA = 282000 ∧
    (applyForge false held156Zero rowUpgrade).enchantAfter = 0 := by decide
theorem forge_free_upgrade_price :
    (applyForge false held156Zero { to := 167, fromId := 156, hasPrice := false, currency := 0, price := 0 }).priceAA = 0 := by decide

/-! ## Festival window, admission and prize proofs -/

theorem festivalUnitMs_normal : festivalUnitMs false 1000 = 60000 := by decide
theorem festivalUnitMs_accelerated : festivalUnitMs true 10 = 7500 := by decide
theorem festivalUnitMs_accelerated_clamp : festivalUnitMs true 1000 = 60000 := by decide
theorem festivalWindowEnd_eq (start unit : Nat) :
    festivalWindowEnd start unit = start + 18 * unit := rfl
theorem festivalWindowStart_aligned (opening unit now : Nat) (ho : opening ≤ now)
    (hu : 0 < unit) :
    festivalWindowStart opening unit now =
      opening + ((now - opening) / (38 * unit)) * (38 * unit) + 20 * unit := rfl
theorem festivalRegistrationAllowed_iff (period slotStart slotEnd stateNext now : Nat) :
    festivalRegistrationAllowed period slotStart slotEnd stateNext now = true ↔
      period = COMPETE ∧ now < slotStart ∧ slotEnd ≤ stateNext := by
  unfold festivalRegistrationAllowed; simp
theorem festivalRegistration_wrong_period (slotStart slotEnd stateNext now : Nat)
    (h : slotStart < now) :
    festivalRegistrationAllowed RESULTS slotStart slotEnd stateNext now = false := by
  unfold festivalRegistrationAllowed
  have h' : ¬ (now < slotStart) := by omega
  simp [h']
theorem festivalRegistration_after_open (slotStart slotEnd stateNext now : Nat)
    (h : slotStart ≤ now) :
    festivalRegistrationAllowed COMPETE slotStart slotEnd stateNext now = false := by
  unfold festivalRegistrationAllowed
  have h' : ¬ (now < slotStart) := by omega
  simp [h']
theorem festivalRegistration_past_cycle (slotStart slotEnd stateNext now : Nat)
    (h : stateNext < slotEnd) :
    festivalRegistrationAllowed COMPETE slotStart slotEnd stateNext now = false := by
  unfold festivalRegistrationAllowed
  have h' : ¬ (slotEnd ≤ stateNext) := by omega
  simp [h']
theorem festivalRegistration_ok (slotStart slotEnd stateNext now : Nat)
    (h1 : now < slotStart) (h2 : slotEnd ≤ stateNext) :
    festivalRegistrationAllowed COMPETE slotStart slotEnd stateNext now = true := by
  unfold festivalRegistrationAllowed; simp [h1, h2]
theorem festivalAdmit_subset (members : List Nat) (eligible : Nat → Bool) {x : Nat}
    (h : x ∈ festivalAdmit members eligible) :
    x ∈ members ∧ eligible x = true := by
  unfold festivalAdmit at h
  exact List.mem_filter.mp h
theorem festivalAdmit_length_le (members : List Nat) (eligible : Nat → Bool) :
    (festivalAdmit members eligible).length ≤ members.length := by
  unfold festivalAdmit
  exact List.length_filter_le eligible members
theorem festivalPrizeShare_eq (pot members : Nat) :
    festivalPrizeShare pot members = (if members = 0 then 0 else pot / members) := rfl
theorem festival_prize_conservation (pot members : Nat) (hm : 0 < members) :
    festivalPrizeShare pot members * members + potResidual pot members = pot := by
  unfold festivalPrizeShare
  have h := pot_distribution_conservation pot members hm
  unfold potDistributed at h
  exact h
theorem festival_prize_residual_lt (pot members : Nat) (hm : 0 < members) :
    potResidual pot members < members := potResidual_lt_members pot members hm
theorem festival_prize_known :
    festivalPrizeShare 1000 3 = 333 ∧ festivalPrizeShare 1000 0 = 0 ∧
    festivalPrizeShare 100 8 = 12 := by decide

theorem ownerForSeal_iff (winner sealOwner oldOwner percent : Nat) :
    ownerForSeal winner sealOwner oldOwner percent = winner ↔
      winner = 0 ∨ (winner ≠ 0 ∧ sealOwner ≠ 0 ∧ ownerThreshold (oldOwner = winner) ≤ percent) := by
  unfold ownerForSeal
  by_cases h1 : winner = 0
  · subst h1; simp
  · have h1' : ¬ (0 = winner) := fun h => h1 h.symm
    by_cases h2 : sealOwner = 0
    · simp [h1, h1', h2]
    · by_cases h3 : ownerThreshold (oldOwner = winner) ≤ percent
      · simp [h1, h1', h2, h3]
      · simp [h1, h1', h2, h3]
theorem ownerThreshold_known : ownerThreshold false = 35 ∧ ownerThreshold true = 10 := by decide


-- ## Seven Signs Festival kill override (`event.seven_signs_festival_kill`)

theorem festivalOffering_known_values :
    festivalOffering .primary = 1 ∧ festivalOffering .secondary = 2 ∧
    festivalOffering .chest = 5 := by decide

theorem festivalOffering_le_five (kind : FestivalNpcKind) :
    festivalOffering kind ≤ 5 := by
  cases kind <;> decide

theorem festivalOffering_pos (kind : FestivalNpcKind) :
    1 ≤ festivalOffering kind := by
  cases kind <;> decide

/-- Untagged NPCs keep normal rewards and are not handled by the Festival. -/
theorem festivalKill_untagged (round : Option FestivalRound) (actorPresent : Bool)
    (actorId now distance : Nat) :
    (festivalKill none round actorPresent actorId now distance).handledByFestival = false ∧
    (festivalKill none round actorPresent actorId now distance).normalRewards = true ∧
    (festivalKill none round actorPresent actorId now distance).offeringsAdded = 0 ∧
    (festivalKill none round actorPresent actorId now distance).counted = false ∧
    (festivalKill none round actorPresent actorId now distance).respawnMs = none ∧
    (festivalKill none round actorPresent actorId now distance).scoreAfter = none := by
  simp [festivalKill]

/-- Tagged NPCs are always handled by the Festival and never receive normal rewards. -/
theorem festivalKill_tagged_no_normal (t : FestivalTag) (round : Option FestivalRound)
    (actorPresent : Bool) (actorId now distance : Nat) :
    (festivalKill (some t) round actorPresent actorId now distance).handledByFestival = true ∧
    (festivalKill (some t) round actorPresent actorId now distance).normalRewards = false := by
  cases round with
  | none => simp [festivalKill]
  | some r =>
      unfold festivalKill
      dsimp only
      split
      · simp
      · split <;> simp

/-- No active run: handled by the Festival, but the tag and score are untouched. -/
theorem festivalKill_no_run (t : FestivalTag) (actorPresent : Bool) (actorId now distance : Nat) :
    (festivalKill (some t) none actorPresent actorId now distance) =
      { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
        counted := t.counted, respawnMs := t.respawn, scoreAfter := none } := rfl

/-- Already-counted tags never add offerings or score again. -/
theorem festivalKill_already_counted (t : FestivalTag) (r : FestivalRound)
    (actorPresent : Bool) (actorId now distance : Nat) (h : t.counted = true) :
    (festivalKill (some t) (some r) actorPresent actorId now distance).offeringsAdded = 0 ∧
    (festivalKill (some t) (some r) actorPresent actorId now distance).counted = true ∧
    (festivalKill (some t) (some r) actorPresent actorId now distance).respawnMs = t.respawn ∧
    (festivalKill (some t) (some r) actorPresent actorId now distance).scoreAfter = some r.score := by
  simp [festivalKill, h]

/-- A kill with no session actor leaves the tag and score unchanged. -/
theorem festivalKill_no_actor (t : FestivalTag) (r : FestivalRound) (actorId now distance : Nat)
    (hcounted : t.counted = false) :
    (festivalKill (some t) (some r) false actorId now distance).offeringsAdded = 0 ∧
    (festivalKill (some t) (some r) false actorId now distance).counted = false ∧
    (festivalKill (some t) (some r) false actorId now distance).respawnMs = t.respawn ∧
    (festivalKill (some t) (some r) false actorId now distance).scoreAfter = some r.score := by
  simp [festivalKill, hcounted]

theorem festivalEligible_iff (t : FestivalTag) (r : FestivalRound)
    (actorId now distance : Nat) :
    festivalEligible t r actorId now distance = true ↔
      r.admitted = true ∧ t.start = r.start ∧ now < r.endTime ∧
      actorId ∈ r.members ∧ distance ≤ 1300 := by
  unfold festivalEligible
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

/-- Uncounted tag with a live actor: the tag is consumed (counted, respawn
`now + delay`) and the offerings/score are added only when eligible. -/
theorem festivalKill_uncounted_eq (t : FestivalTag) (r : FestivalRound)
    (actorId now distance : Nat) (hcounted : t.counted = false) :
    festivalKill (some t) (some r) true actorId now distance =
      { handledByFestival := true, normalRewards := false,
        offeringsAdded := if festivalEligible t r actorId now distance then t.offerings else 0,
        counted := true, respawnMs := some (now + t.delay),
        scoreAfter := some (r.score +
          (if festivalEligible t r actorId now distance then t.offerings else 0)) } := by
  simp [festivalKill, hcounted]

theorem festivalKill_eligible_adds (t : FestivalTag) (r : FestivalRound)
    (actorId now distance : Nat) (hcounted : t.counted = false)
    (helig : r.admitted = true ∧ t.start = r.start ∧ now < r.endTime ∧
      actorId ∈ r.members ∧ distance ≤ 1300) :
    (festivalKill (some t) (some r) true actorId now distance).offeringsAdded = t.offerings ∧
    (festivalKill (some t) (some r) true actorId now distance).counted = true ∧
    (festivalKill (some t) (some r) true actorId now distance).respawnMs = some (now + t.delay) ∧
    (festivalKill (some t) (some r) true actorId now distance).scoreAfter =
      some (r.score + t.offerings) := by
  have he : festivalEligible t r actorId now distance = true :=
    (festivalEligible_iff t r actorId now distance).mpr helig
  rw [festivalKill_uncounted_eq t r actorId now distance hcounted, he]
  simp

/-- An ineligible tagged kill still consumes the tag: counted becomes true and
the respawn time is `now + delay`, but no offerings/score are added. -/
theorem festivalKill_ineligible_consumes_tag (t : FestivalTag) (r : FestivalRound)
    (actorId now distance : Nat) (hcounted : t.counted = false)
    (hinelig : ¬(r.admitted = true ∧ t.start = r.start ∧ now < r.endTime ∧
      actorId ∈ r.members ∧ distance ≤ 1300)) :
    (festivalKill (some t) (some r) true actorId now distance).offeringsAdded = 0 ∧
    (festivalKill (some t) (some r) true actorId now distance).counted = true ∧
    (festivalKill (some t) (some r) true actorId now distance).respawnMs = some (now + t.delay) ∧
    (festivalKill (some t) (some r) true actorId now distance).scoreAfter = some r.score := by
  have he : festivalEligible t r actorId now distance = false := by
    cases h : festivalEligible t r actorId now distance with
    | false => rfl
    | true => exact absurd ((festivalEligible_iff t r actorId now distance).mp h) hinelig
  rw [festivalKill_uncounted_eq t r actorId now distance hcounted, he]
  simp

/-- The Festival never double-counts a tag: an already-counted tag adds nothing. -/
theorem festivalKill_no_double_count (tag : Option FestivalTag) (round : Option FestivalRound)
    (actorPresent : Bool) (actorId now distance : Nat) (h : ∃ t, tag = some t ∧ t.counted = true) :
    (festivalKill tag round actorPresent actorId now distance).offeringsAdded = 0 := by
  rcases h with ⟨t, rfl, ht⟩
  cases round with
  | none => simp [festivalKill]
  | some r => simp [festivalKill, ht]

theorem festivalKill_score_mono (t : FestivalTag) (r : FestivalRound) (actorPresent : Bool)
    (actorId now distance : Nat) :
    (festivalKill (some t) (some r) actorPresent actorId now distance).scoreAfter = none ∨
    r.score ≤ (festivalKill (some t) (some r) actorPresent actorId now distance).scoreAfter.getD 0 := by
  by_cases hcounted : t.counted = true
  · right; simp [festivalKill, hcounted]
  · by_cases hact : actorPresent = true
    · have hfc : t.counted = false := by cases h : t.counted <;> simp_all
      rw [hact, festivalKill_uncounted_eq t r actorId now distance hfc]
      right
      split <;> simp
    · have hf : actorPresent = false := by cases actorPresent <;> simp_all
      right; simp [festivalKill, hcounted, hf]

-- Named Festival fixtures mirroring the oracle-vector cases.
def festTag (offerings : Nat) : FestivalTag :=
  { key := 1, start := 1000, delay := 60000, offerings := offerings, counted := false }
def festRound : FestivalRound :=
  { admitted := true, start := 1000, endTime := 2000, members := [7, 8], score := 3 }

/-- Known-value matrix of the Festival kill override (13 oracle-vector cases):
offerings 1/2/5, eligibility gates, counted/respawn timing, score updates and
distance 1300 allowed vs 1301 rejected. -/
theorem festivalKill_known_values :
    (festivalKill none none true 7 1500 10).normalRewards = true ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 1500 10).offeringsAdded = 1 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 1500 10).scoreAfter = some 4 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 1500 10).respawnMs = some 61500 ∧
    (festivalKill (some (festTag 2)) (some festRound) true 7 1500 10).offeringsAdded = 2 ∧
    (festivalKill (some (festTag 5)) (some festRound) true 7 1500 10).offeringsAdded = 5 ∧
    (festivalKill (some { festTag 1 with counted := true, respawn := some 5000 })
        (some festRound) true 7 1500 10).offeringsAdded = 0 ∧
    (festivalKill (some (festTag 1)) none true 7 1500 10).counted = false ∧
    (festivalKill (some (festTag 1)) (some festRound) false 7 1500 10).counted = false ∧
    (festivalKill (some (festTag 1)) (some { festRound with admitted := false }) true 7 1500 10).counted = true ∧
    (festivalKill (some (festTag 1)) (some { festRound with start := 999 }) true 7 1500 10).offeringsAdded = 0 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 2000 10).offeringsAdded = 0 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 2000 10).respawnMs = some 62000 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 9 1500 10).offeringsAdded = 0 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 9 1500 10).counted = true ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 1500 1300).offeringsAdded = 1 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 1500 1301).offeringsAdded = 0 ∧
    (festivalKill (some (festTag 1)) (some festRound) true 7 1500 1301).counted = true := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> decide

end C4Spec.Proofs.SevenSigns
