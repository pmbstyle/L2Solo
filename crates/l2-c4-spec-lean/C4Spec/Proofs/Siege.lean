import C4Spec.Siege

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Siege

open C4Spec.Siege

/-! Clean-room proofs for the siege, castle and clan-hall rules. Every theorem
is audited in `C4Spec/CheckAxioms.lean`. -/

theorem side_zero_clan (owner : Nat) (reg : Side) (hb fo : Bool) (oo : Nat) :
    side owner 0 reg hb fo oo = .none := by
  unfold side; simp
theorem side_owner {owner : Nat} (h : owner ≠ 0) (reg : Side) (hb fo : Bool) (oo : Nat) :
    side owner owner reg hb fo oo = .defender := by
  unfold side; simp [h]
theorem side_registered_attacker {owner actor : Nat} (h1 : actor ≠ 0) (h2 : actor ≠ owner)
    (hb fo : Bool) (oo : Nat) :
    side owner actor .attacker hb fo oo = .attacker := by
  unfold side; simp [h1, h2]
theorem side_former_owner {owner actor : Nat} (h1 : actor ≠ 0) (h2 : actor ≠ owner)
    (hb : Bool) (oo : Nat) :
    side owner actor .none hb true oo = .attacker := by
  unfold side; simp [h1, h2]
theorem side_defender_no_battle {owner actor : Nat} (h1 : actor ≠ 0) (h2 : actor ≠ owner)
    (oo : Nat) :
    side owner actor .defender false false oo = .defender := by
  unfold side; simp [h1, h2]
theorem side_defender_original_owner {owner actor : Nat} (h1 : actor ≠ 0) (h2 : actor ≠ owner)
    : side owner actor .defender true false owner = .defender := by
  unfold side; simp [h1, h2]
theorem side_defender_after_change {owner actor oo : Nat} (h1 : actor ≠ 0) (h2 : actor ≠ owner)
    (h3 : oo ≠ owner) :
    side owner actor .defender true false oo = .attacker := by
  unfold side; simp [h1, h2, h3]
theorem side_neutral {owner actor : Nat} (h1 : actor ≠ 0) (h2 : actor ≠ owner)
    (hb : Bool) (oo : Nat) :
    side owner actor .none hb false oo = .none := by
  unfold side; simp [h1, h2]

theorem registrationOpen_before : registrationOpen false 100 1000 100 = true := by decide
theorem registrationOpen_at_close : registrationOpen false 900 1000 100 = false := by decide
theorem registrationOpen_after_close : registrationOpen false 1000 1000 100 = false := by decide
theorem registrationOpen_active : registrationOpen true 100 1000 100 = false := by decide
theorem registrationOpen_no_lead : registrationOpen false 999 1000 0 = true := by decide

theorem canRegister_leader_level4 : canRegister 1 true 4 false 100 1000 100 false true = true := by decide
theorem canRegister_level3 : canRegister 1 true 3 false 100 1000 100 false true = false := by decide
theorem canRegister_nonleader : canRegister 1 false 5 false 100 1000 100 false true = false := by decide
theorem canRegister_no_clan : canRegister 0 true 5 false 100 1000 100 false true = false := by decide
theorem canRegister_owns_another : canRegister 1 true 5 false 100 1000 100 true true = false := by decide
theorem canRegister_defender_owns_another : canRegister 1 true 5 false 100 1000 100 true false = true := by decide
theorem canRegister_after_close : canRegister 1 true 5 false 900 1000 100 false true = false := by decide

theorem relationBits_inactive : relationBits false true true true true false false = 0 := by decide
theorem relationBits_nonparticipant : relationBits true false true true true false false = 0 := by decide
theorem relationBits_defender_no_viewer : relationBits true true false false false false false = 512 := by decide
theorem relationBits_attacker_no_viewer : relationBits true true true false false false false = 1536 := by decide
theorem relationBits_defender_allied_viewer : relationBits true true false true true false true = 2560 := by decide
theorem relationBits_defender_enemy_viewer : relationBits true true false true true true false = 4608 := by decide
theorem relationBits_attacker_ally_viewer_defender : relationBits true true true true true false true = 3584 := by decide
theorem relationBits_attacker_enemy_viewer_attacker : relationBits true true true true true true false = 5632 := by decide
theorem relationBits_viewer_outside : relationBits true true true false false false false = 1536 := by decide

theorem captureComplete_empty : captureComplete [] 3 = false := by decide
theorem captureComplete_single_own : captureComplete [3] 3 = true := by decide
theorem captureComplete_single_other : captureComplete [3] 4 = false := by decide
theorem captureComplete_multi_own : captureComplete [3, 3] 3 = true := by decide
theorem captureComplete_multi_mixed : captureComplete [3, 4] 3 = false := by decide
theorem captureComplete_multi_other : captureComplete [3, 3] 4 = false := by decide
theorem captureComplete_implies_all {seals : List Nat} {clanId : Nat}
    (h : captureComplete seals clanId = true) : ∀ s ∈ seals, s = clanId := by
  unfold captureComplete at h
  simp at h
  exact h.2

theorem massTeleporterDelay_towers_alive : massTeleporterDelay false = 30000 := by decide
theorem massTeleporterDelay_towers_dead : massTeleporterDelay true = 480000 := by decide

theorem restart_hq : restartDestination true true true = .headquarters := by decide
theorem restart_defender_active : restartDestination false true true = .massPlatform := by decide
theorem restart_defender_inactive : restartDestination false true false = .defenderCastle := by decide
theorem restart_attacker_town : restartDestination false false true = .town := by decide

theorem hqPlacement_allowed : hqPlacementAllowed true true true true true false false true false = true := by decide
theorem hqPlacement_not_attacker : hqPlacementAllowed true false true true true false false true false = false := by decide
theorem hqPlacement_no_hq_zone : hqPlacementAllowed true true true true true true false true false = false := by decide
theorem hqPlacement_castle_grounds : hqPlacementAllowed true true true true true false true true false = false := by decide
theorem hqPlacement_water : hqPlacementAllowed true true true true true false false false false = false := by decide
theorem hqPlacement_existing : hqPlacementAllowed true true true true true false false true true = false := by decide

theorem autoRenew_exact : autoRenewAllowed 50000 50000 = true := by decide
theorem autoRenew_short : autoRenewAllowed 49999 50000 = false := by decide
theorem serviceDisable_short : serviceDisable 49999 50000 = true := by decide
theorem serviceDisable_exact : serviceDisable 50000 50000 = false := by decide
theorem regalia_goods_member : regaliaAllowed true false false = true := by decide
theorem regalia_goods_nonmember : regaliaAllowed false false false = false := by decide
theorem regalia_crown_lord : regaliaAllowed true true true = true := by decide
theorem regalia_crown_member : regaliaAllowed true false true = false := by decide
theorem mercenary_lord_ok : mercenaryPostAllowed true true true false = true := by decide
theorem mercenary_nonlord : mercenaryPostAllowed false true true false = false := by decide
theorem mercenary_siege_active : mercenaryPostAllowed true true true true = false := by decide
theorem mercenary_far : mercenaryPostAllowed true true false false = false := by decide

theorem hallBid_allowed : hallBidAllowed 2 true true false false true 20000000 20000000 0 = true := by decide
theorem hallBid_level1 : hallBidAllowed 1 true true false false true 20000000 20000000 0 = false := by decide
theorem hallBid_not_leader : hallBidAllowed 3 false true false false true 20000000 20000000 0 = false := by decide
theorem hallBid_owned : hallBidAllowed 3 true true false true true 20000000 20000000 0 = false := by decide
theorem hallBid_below_min : hallBidAllowed 3 true true false false true 19999999 20000000 0 = false := by decide
theorem hallBid_not_increase : hallBidAllowed 3 true true false false true 20000000 20000000 20000000 = false := by decide
theorem hallBid_increase : hallBidAllowed 3 true true false false true 20000001 20000000 20000000 = true := by decide

theorem hallCancelRefund_100 : hallCancelRefund 100 = 90 := by decide
theorem hallCancelRefund_20000000 : hallCancelRefund 20000000 = 18000000 := by decide
theorem hallCancelRefund_99 : hallCancelRefund 99 = 89 := by decide
theorem hallCancelRefund_10 : hallCancelRefund 10 = 9 := by decide
theorem hallCancelRefund_zero : hallCancelRefund 0 = 0 := by decide
theorem hallRent_payable : hallRentPayable 500000 500000 = true := by decide
theorem hallRent_short : hallRentPayable 499999 500000 = false := by decide
theorem hallRepossess_after_week : hallRepossess 0 500000 1000000 1604800 604800 = true := by decide
theorem hallRepossess_before_week : hallRepossess 0 500000 1000000 1604799 604800 = false := by decide
theorem hallRepossess_paid : hallRepossess 500000 500000 1000000 9999999 604800 = false := by decide

end C4Spec.Proofs.Siege
