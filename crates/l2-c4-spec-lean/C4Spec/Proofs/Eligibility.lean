import C4Spec.Eligibility

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Eligibility

open C4Spec.Eligibility

theorem killRewardEligible_iff (attackable alive inWorld inRange : Bool) :
    killRewardEligible attackable alive inWorld inRange = true ↔
      attackable = true ∧ alive = true ∧ inWorld = true ∧ inRange = true := by
  cases attackable <;> cases alive <;> cases inWorld <;> cases inRange <;> simp [killRewardEligible]

theorem killRewardEligible_false_of_not_attackable (alive inWorld inRange : Bool) :
    killRewardEligible false alive inWorld inRange = false := rfl

theorem killRewardEligible_false_of_dead (attackable inWorld inRange : Bool) :
    killRewardEligible attackable false inWorld inRange = false := by
  simp [killRewardEligible]

theorem killRewardEligible_false_of_out_of_range (attackable alive inWorld : Bool) :
    killRewardEligible attackable alive inWorld false = false := by
  simp [killRewardEligible]

theorem withinKillRange_at_radius : withinKillRange 2500 0 = true := by
  unfold withinKillRange partyRewardRadius
  rw [decide_eq_true_iff]
  grind

theorem withinKillRange_beyond_radius : withinKillRange 2501 0 = false := by
  unfold withinKillRange partyRewardRadius
  rw [decide_eq_false_iff_not]
  grind

theorem withinKillRange_pythagorean_boundary : withinKillRange 1500 2000 = true := by
  unfold withinKillRange partyRewardRadius
  rw [decide_eq_true_iff]
  grind

theorem withinKillRange_pythagorean_beyond : withinKillRange 1501 2000 = false := by
  unfold withinKillRange partyRewardRadius
  rw [decide_eq_false_iff_not]
  grind

theorem withinKillRange_negative_symmetric : withinKillRange (-2500) 0 = true := by
  unfold withinKillRange partyRewardRadius
  rw [decide_eq_true_iff]
  grind

theorem rewardLevel_nil (killerLevel : Nat) : rewardLevel [] killerLevel = killerLevel := rfl

theorem rewardLevel_ge_killer (levels : List Nat) (killerLevel : Nat) :
    killerLevel ≤ rewardLevel levels killerLevel := by
  induction levels with
  | nil => simp [rewardLevel]
  | cons l ls ih =>
      simp only [rewardLevel, List.foldr_cons]
      exact Nat.le_trans ih (Nat.le_max_right l _)

theorem rewardLevel_ge_member {levels : List Nat} {killerLevel l : Nat}
    (hmem : l ∈ levels) : l ≤ rewardLevel levels killerLevel := by
  induction levels with
  | nil => simp at hmem
  | cons x xs ih =>
      simp only [rewardLevel, List.foldr_cons]
      rcases List.mem_cons.mp hmem with rfl | hmem'
      · exact Nat.le_max_left l _
      · exact Nat.le_trans (ih hmem') (Nat.le_max_right x _)

theorem rewardLevel_known_values :
    rewardLevel [10, 40, 25] 30 = 40 ∧ rewardLevel [] 30 = 30 ∧
      rewardLevel [10, 20] 78 = 78 := by decide

theorem withinQuestHeight_at_limit : withinQuestHeight 400 0 = true := by decide

theorem withinQuestHeight_beyond_limit : withinQuestHeight 401 0 = false := by decide

theorem withinQuestHeight_negative_at_limit : withinQuestHeight (-400) 0 = true := by decide

theorem withinQuestHeight_negative_beyond : withinQuestHeight (-401) 0 = false := by decide

theorem withinQuestHeight_nonzero_npc : withinQuestHeight (-3500) (-3800) = true := by decide

theorem partyQuestEligible_iff (inWorld alive notLeaving inRange inHeight isBot : Bool) :
    partyQuestEligible inWorld alive notLeaving inRange inHeight isBot = true ↔
      inWorld = true ∧ alive = true ∧ notLeaving = true ∧ inRange = true ∧
        inHeight = true ∧ isBot = false := by
  cases inWorld <;> cases alive <;> cases notLeaving <;> cases inRange <;> cases inHeight <;> cases isBot <;> simp [partyQuestEligible]

theorem partyQuestEligible_excludes_bot (inWorld alive notLeaving inRange inHeight : Bool) :
    partyQuestEligible inWorld alive notLeaving inRange inHeight true = false := by
  simp [partyQuestEligible]

theorem partyQuestEligible_excludes_out_of_height (inWorld alive notLeaving inRange isBot : Bool) :
    partyQuestEligible inWorld alive notLeaving inRange false isBot = false := by
  simp [partyQuestEligible]

theorem partyKillCreditRecipient_iff (rewarded questRequiresPartyCredit : Bool) :
    partyKillCreditRecipient rewarded questRequiresPartyCredit = true ↔
      rewarded = true ∨ questRequiresPartyCredit = false := by
  simp [partyKillCreditRecipient]

theorem partyKillCreditRecipient_rewarded (questRequiresPartyCredit : Bool) :
    partyKillCreditRecipient true questRequiresPartyCredit = true := by
  simp [partyKillCreditRecipient]

theorem partyKillCreditRecipient_unrewarded_non_party (rewarded : Bool) :
    partyKillCreditRecipient rewarded false = true := by
  simp [partyKillCreditRecipient]

theorem partyKillCreditRecipient_unrewarded_party :
    partyKillCreditRecipient false true = false := by
  simp [partyKillCreditRecipient]

theorem questSpawnRecipient_ordinary_kill (killerId : Nat) (ownerEligible killerIsOwner : Bool) :
    questSpawnRecipient 0 killerId ownerEligible killerIsOwner = some killerId := by
  simp [questSpawnRecipient]

theorem questSpawnRecipient_owner_participant (ownerId killerId : Nat) (killerIsOwner : Bool)
    (hne : ownerId ≠ 0) :
    questSpawnRecipient ownerId killerId true killerIsOwner = some ownerId := by
  simp [questSpawnRecipient, hne]

theorem questSpawnRecipient_killer_owner (ownerId : Nat) :
    questSpawnRecipient ownerId ownerId false true = some ownerId := by
  by_cases h : ownerId = 0
  · subst h
    simp [questSpawnRecipient]
  · simp [questSpawnRecipient, h]

theorem questSpawnRecipient_none_unowned_absent (ownerId killerId : Nat)
    (hne : ownerId ≠ 0) (hkiller : killerId ≠ ownerId) :
    questSpawnRecipient ownerId killerId false false = none := by
  simp [questSpawnRecipient, hne]

-- General kill-range characterization (audit M5 fix for exp.kill_reward_eligibility)
theorem withinKillRange_iff (dx dy : Rat) :
    withinKillRange dx dy = true ↔
      dx * dx + dy * dy ≤ partyRewardRadius * partyRewardRadius := by
  unfold withinKillRange
  simp [decide_eq_true_eq]

end C4Spec.Proofs.Eligibility
