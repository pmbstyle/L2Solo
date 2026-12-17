import C4Spec.SevenSigns
import C4Spec.Proofs.Economy

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.SevenSigns

open C4Spec.SevenSigns C4Spec.Economy C4Spec.Proofs.Economy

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
theorem stonesForTeam_one_three : stonesForTeam 1 3 = 167 := by decide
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

theorem claimAllowed_winner : claimAllowed VALIDATE 2 2 = true := by decide
theorem claimAllowed_loser : claimAllowed VALIDATE 2 1 = false := by decide
theorem claimAllowed_wrong_period : claimAllowed RESULTS 2 2 = false := by decide
theorem claimAllowed_draw : claimAllowed VALIDATE 0 0 = false := by decide
theorem claimAward_eq (credit bonus : Nat) : claimAward credit bonus = credit + bonus := rfl
theorem claimAward_zero_bonus (credit : Nat) : claimAward credit 0 = credit := by
  unfold claimAward; omega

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
