import C4Spec.PvpParty
import C4Spec.Proofs.Pvp
import C4Spec.Proofs.WorldRules

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.PvpParty

open C4Spec.PvpParty
open C4Spec.Pvp
open C4Spec.Karma
open C4Spec.WorldRules

/-! Clean-room proofs for the D5 PvP/karma/arena/party/command-channel rule
models. Every public theorem is audited in `C4Spec/CheckAxioms.lean`. -/

/-! ### PvP flag state and trigger -/

theorem l2soloFlagMs_eq : l2soloFlagMs = 15000 := rfl

theorem c4FlagDurations_eq : c4NormalFlagMs = 40000 ∧ c4PvpFlagMs = 20000 := by decide

theorem flagMark_active_iff (duration now t : Nat) :
    flagActive t (flagMark duration now) = decide (t < now + duration) := by
  unfold flagActive flagMark
  rfl

theorem l2soloFlag_active_at_mark :
    flagPhase 1000 (flagMark l2soloFlagMs 1000) false = .active := by decide

theorem l2soloFlag_inactive_at_expiry :
    flagPhase 16000 (flagMark l2soloFlagMs 1000) false = .inactive := by decide

theorem l2soloFlag_renew_extends :
    flagPhase 10000 (flagMark l2soloFlagMs 10000) false = .active := by decide

theorem c4Flag_blink_last_5s :
    flagPhase 35000 40000 true = .blink ∧ flagPhase 34999 40000 true = .active ∧
      flagPhase 40000 40000 true = .inactive := by decide

theorem flagTrigger_false_of_karma :
    flagTrigger true true false true false 1 = false := by decide

theorem flagTrigger_true :
    flagTrigger true true false true false 0 = true := by decide

theorem flagTrigger_false_of_suppression :
    flagTrigger true true false true true 0 = false := by decide

theorem flagTrigger_false_of_same_player :
    flagTrigger true true true true false 0 = false := by decide

theorem flagTrigger_false_of_not_playable :
    flagTrigger false true false true false 0 = false := by decide

/-! ### Kill credit and relation -/

theorem creditKill_arena_none :
    creditKill true true false true false false false false true true 0 0 =
      { outcome := .none, applyTally := false, clearVictimFlag := false } := by decide

theorem creditKill_siege_battlefield_pk_none :
    (creditKill true true false false false false true false false true 0 0).outcome = .none := by decide

theorem creditKill_siege_battlefield_pvp_kept :
    (creditKill true true false false false false true true true true 0 0).outcome = .pvp := by decide

theorem creditKill_pvp_zone_none :
    (creditKill true true false false false true false false true true 0 0).outcome = .none := by decide

theorem creditKill_nonplayable_none :
    creditKill false true false false false false false false true true 0 0 =
      { outcome := .none, applyTally := false, clearVictimFlag := false } := by decide

theorem creditKill_clears_character_flag :
    (creditKill true true false false false false false false true true 0 0).clearVictimFlag = true := by decide

theorem creditKill_summon_victim_clears_no_flag :
    (creditKill true true false false false false false false true false 0 0).clearVictimFlag = false := by decide

theorem creditKill_same_actor_none :
    (creditKill true true true false false false false false true true 0 0).outcome = .none := by decide

theorem autoAttackable_false_of_null :
    autoAttackable true false false false false false false false false false false false false false false false = false := by decide

theorem autoAttackable_false_of_self :
    autoAttackable false true false false false false false false false false false false false false false false = false := by decide

theorem autoAttackable_false_of_own_pet :
    autoAttackable false false true false false false false false false false false false false false false false = false := by decide

theorem autoAttackable_true_of_monster_attacker :
    autoAttackable false false false true false false false false false false false false false false false false = true := by decide

theorem autoAttackable_false_of_same_party :
    autoAttackable false false false false true false false false false false false false false true false false = false := by decide

theorem autoAttackable_false_of_same_command_channel :
    autoAttackable false false false false false true false false false false false false false false true false = false := by decide

theorem autoAttackable_true_of_same_event_different_team :
    autoAttackable false false false false false false true false false false false false false false false false = true := by decide

theorem autoAttackable_false_of_same_event_same_team :
    autoAttackable false false false false false false true true false false false false false false false false = false := by decide

theorem autoAttackable_false_of_peace :
    autoAttackable false false false false false false false false true false false false false true false false = false := by decide

theorem autoAttackable_false_of_same_siege :
    autoAttackable false false false false false false false false false true false false false true false false = false := by decide

theorem autoAttackable_true_of_both_pvp_zone :
    autoAttackable false false false false false false false false false false true false false false false false = true := by decide

theorem autoAttackable_false_of_same_clan :
    autoAttackable false false false false false false false false false false false true false false true false = false := by decide

theorem autoAttackable_false_of_same_ally :
    autoAttackable false false false false false false false false false false false false true true false false = false := by decide

theorem autoAttackable_true_of_mutual_war :
    autoAttackable false false false false false false false false false false false false false true false false = true := by decide

theorem autoAttackable_true_of_karma :
    autoAttackable false false false false false false false false false false false false false false true false = true := by decide

theorem autoAttackable_true_of_pvp_flag :
    autoAttackable false false false false false false false false false false false false false false false true = true := by decide

theorem autoAttackable_false_no_cause :
    autoAttackable false false false false false false false false false false false false false false false false = false := by decide

theorem autoAttackable_party_dominates_mutual_war :
    autoAttackable false false false false true false false false false false false false false true true true = false := by decide

theorem relationBits_match_lisvus :
    relationBitPvpFlag = 2 ∧ relationBitHasKarma = 4 ∧ relationBitParty1 = 1 ∧
      relationBitParty2 = 2 ∧ relationBitParty3 = 4 ∧ relationBitParty4 = 8 ∧
      relationBitPartyLeader = 16 ∧ relationBitHasParty = 32 ∧ relationBitClanMember = 64 ∧
      relationBitClanLeader = 128 ∧ relationBitInSiege = 512 ∧ relationBitAttacker = 1024 ∧
      relationBitAlly = 2048 ∧ relationBitEnemy = 4096 ∧ relationBitMutualWar = 32768 ∧
      relationBitOneSidedWar = 65536 := by decide

/-! ### PvP-zone suppression -/

theorem zoneSuppression_clean :
    zoneSuppression false false false false false false false false false false false =
      { flagAllowed := true, nonOffensiveCastFlagAllowed := true, tallySuppressed := false,
        pkDropSuppressed := false, karmaWashSuppressed := false, deathPenaltySuppressed := false } := by decide

theorem zoneSuppression_both_in_pvp_zone_flag_false :
    (zoneSuppression true true false false false false false false false false false).flagAllowed = false ∧
      (zoneSuppression true true false false false false false false false false false).nonOffensiveCastFlagAllowed = false := by decide

theorem zoneSuppression_attacker_in_pvp_zone_target_outside :
    (zoneSuppression true false false false false false false false false false false).flagAllowed = true ∧
      (zoneSuppression true false false false false false false false false false false).nonOffensiveCastFlagAllowed = false ∧
      (zoneSuppression true false false false false false false false false false false).tallySuppressed = true := by decide

theorem zoneSuppression_pvp_tally_suppressed :
    (zoneSuppression true false false false false false false false false false false).tallySuppressed = true := by decide

theorem zoneSuppression_pvp_mob_killer_pkdrop_kept :
    (zoneSuppression false true false false false false false false false false false).pkDropSuppressed = false ∧
      (zoneSuppression false true false false false false false false false false false).deathPenaltySuppressed = false := by decide

theorem zoneSuppression_pvp_playable_killer :
    (zoneSuppression false true true false false false false false false false false).pkDropSuppressed = true ∧
      (zoneSuppression false true true false false false false false false false false).deathPenaltySuppressed = true := by decide

theorem zoneSuppression_siege_death_not_suppressed :
    (zoneSuppression false true true false false false true false false false false).deathPenaltySuppressed = false := by decide

theorem zoneSuppression_siege_participant_playable_killed :
    (zoneSuppression false true true false false false true true false false false).deathPenaltySuppressed = true := by decide

theorem zoneSuppression_siege_participant_siege_npc_killed :
    (zoneSuppression false true false false false false true true true false false).deathPenaltySuppressed = true := by decide

theorem zoneSuppression_gm_no_tally_guard_and_wash_bypass :
    (zoneSuppression false true false false false false false false false true false).tallySuppressed = true ∧
      (zoneSuppression false true false false false false false false false true false).pkDropSuppressed = true ∧
      (zoneSuppression false true false false false false false false false true false).karmaWashSuppressed = false := by decide

theorem zoneSuppression_gm_drop_guard :
    (zoneSuppression false false false false false false false false false true false).pkDropSuppressed = true ∧
      (zoneSuppression false false false false false false false false false true true).pkDropSuppressed = false := by decide

theorem zoneSuppression_gm_death_penalty_no_guard :
    (zoneSuppression false true true false false false false false false true false).deathPenaltySuppressed = true := by decide

theorem zoneSuppression_gm_can_drop :
    (zoneSuppression false true false false false false false false false true true).pkDropSuppressed = false ∧
      (zoneSuppression false true false false false false false false false true true).karmaWashSuppressed = false := by decide

theorem zoneSuppression_clan_war_pkdrop_skipped :
    (zoneSuppression false false true false true true false false false false false).pkDropSuppressed = true ∧
      (zoneSuppression false false true true true true false false false false false).pkDropSuppressed = false := by decide

/-! ### Karma thresholds, guard engagement and access -/

theorem chaotic_iff (karma : Nat) : chaotic karma = true ↔ 0 < karma := by
  unfold chaotic
  simp

theorem pkDropEligible_boundaries :
    pkDropEligible 0 5 = false ∧ pkDropEligible 1 4 = false ∧
      pkDropEligible 1 5 = true ∧ pkDropEligible 1 6 = true ∧
      pkDropEligible 240 5 = true := by decide

theorem karmaAfterAward_total_can_exceed_max :
    karmaAfterAward 10000 10000 = 20000 := by decide

theorem karmaAfterAward_overflow_saturates :
    karmaAfterAward 2147483646 240 = 2147483647 := by decide

theorem karmaAfterAward_ge_karma (karma award : Nat) (hkarma : karma ≤ 2147483647) :
    karma ≤ karmaAfterAward karma award := by
  unfold karmaAfterAward
  exact Nat.le_min.mpr ⟨hkarma, Nat.le_add_right karma award⟩

theorem karmaAfterAward_le_i32max (karma award : Nat) : karmaAfterAward karma award ≤ 2147483647 := by
  unfold karmaAfterAward
  exact Nat.min_le_left _ _

theorem karmaAfterDeath_eq (karma : Nat) : karmaAfterDeath karma = karma := rfl

theorem guardEngages_boundary :
    guardEngages true false true true false true 1000000 = true ∧
      guardEngages true false true true false true 1000001 = false := by decide

theorem guardEngages_requires_karma :
    guardEngages true false false true false true 0 = false := by decide

theorem guardEngages_requires_los :
    guardEngages true false true true false false 0 = false := by decide

theorem guardEngages_excludes_siege_guard :
    guardEngages true true true true false true 0 = false := by decide

theorem gatekeeperRefuses_iff (karma : Nat) : gatekeeperRefuses karma = true ↔ 0 < karma := by
  unfold gatekeeperRefuses
  exact chaotic_iff karma

theorem altKarma_defaults :
    altKarmaCanBeKilledInPeaceZone = false ∧ altKarmaCanShop = true ∧
      altKarmaCanTeleport = true ∧ altKarmaCanTrade = true ∧ altKarmaCanUseWareHouse = true := by decide

theorem gatekeeperRefusalText_eq : gatekeeperRefusalText = "Go away, you're not welcome here." := rfl

theorem closesTowns_iff (karma : Nat) : closesTowns karma = true ↔ 0 < karma := by
  unfold closesTowns
  exact chaotic_iff karma

theorem townFor_chaotic : townFor 240 "Giran" = "Floran Village" := by decide

theorem townFor_calm : townFor 0 "Giran" = "Giran" := by decide

theorem meetingRouteAllowed_orc_chaotic :
    meetingRouteAllowed 240 true true true true = true ∧
      meetingRouteAllowed 240 false true true true = false := by decide

theorem meetingRouteAllowed_calm (a b c d : Bool) : meetingRouteAllowed 0 a b c d = true := by
  unfold meetingRouteAllowed closesTowns chaotic
  simp

/-! ### Arena extension -/

theorem duel_prepared_enter_ready : duelTransition .prepared .enter = some .ready := rfl

theorem duel_ready_go_fighting : duelTransition .ready .go = some .fighting := rfl

theorem duel_fighting_botDeath_ready : duelTransition .fighting .botDeath = some .ready := rfl

theorem duel_fighting_playerDeath_finished : duelTransition .fighting .playerDeath = some .finished := rfl

theorem duel_finished_release : duelTransition .finished .release = some .none := rfl

theorem duel_none_release_none : duelTransition .none .release = none := rfl

theorem duel_finished_terminal :
    duelTransition .finished .select = none ∧ duelTransition .finished .enter = none ∧
      duelTransition .finished .go = none ∧ duelTransition .finished .botDeath = none ∧
      duelTransition .finished .playerDeath = none ∧ duelTransition .finished .leave = none ∧
      duelTransition .finished .timeout = none := by decide

theorem duel_timeout_only_before_fighting :
    duelTransition .prepared .timeout = some .none ∧
      duelTransition .ready .timeout = none ∧ duelTransition .fighting .timeout = none := by decide

theorem selectDuel_single_active :
    selectDuel (some 7) 9 = some 7 ∧ selectDuel none 9 = some 9 := by decide

theorem arenaCanInteract_self_false :
    arenaCanInteract true .fighting true true true true true false false true = false := by decide

theorem arenaCanInteract_no_duel_outsiders :
    arenaCanInteract false .none false false false false false false false false = true := by decide

theorem arenaCanInteract_prepared_unentered_ephemeral :
    arenaCanInteract true .prepared false true false false true true false false = false := by decide

theorem arenaCanInteract_fighting_participants :
    arenaCanInteract true .fighting true true true true true false false false = true := by decide

theorem arenaCanInteract_fighting_nonparticipant :
    arenaCanInteract true .fighting true true true false true true false false = false := by decide

theorem arenaCanInteract_fighting_ephemeral_bot_allowed :
    arenaCanInteract true .fighting true true true true true false true false = true := by decide

theorem arenaSuppress_implies_different :
    arenaSuppressConsequences true true true true = false ∧
      arenaSuppressConsequences true true true false = true := by decide

theorem arenaCanInteract_prepared_unentered_bot_clone_blocked :
    arenaCanInteract true .prepared false true true true true false true false = false ∧
      arenaSuppressConsequences true true true false = true := by decide

theorem automaticArenaBuff_positive :
    automaticArenaBuff false false true true true false false false false false false true true = true := by decide

theorem automaticArenaBuff_exclusions :
    automaticArenaBuff true false true true true false false false false false false true true = false ∧
      automaticArenaBuff false true true true true false false false false false false true true = false ∧
      automaticArenaBuff false false true true true true false false false false false true true = false ∧
      automaticArenaBuff false false true true true false true false false false false true true = false ∧
      automaticArenaBuff false false true true true false false false true false false true true = false ∧
      automaticArenaBuff false false true true true false false false false true false true true = false ∧
      automaticArenaBuff false false true true true false false false false false true true true = false ∧
      automaticArenaBuff false false true true true false false false false false false false true = false ∧
      automaticArenaBuff false false true true true false false false false false false true false = false := by decide

/-! ### Party, loot and command channel -/

theorem maxPartyMembers_eq : maxPartyMembers = 9 := rfl

theorem canInvite_full_false :
    canInvite true true false false false 9 = false := by decide

theorem canInvite_eight_true :
    canInvite true true false false false 8 = true := by decide

theorem canInvite_nonleader_false :
    canInvite false true false false false 8 = false := by decide

theorem canInvite_target_in_party_false :
    canInvite true true false true false 8 = false := by decide

theorem canInvite_target_pending_false :
    canInvite true true false false true 8 = false := by decide

theorem leaveDisbands_boundary :
    leaveDisbands 1 = true ∧ leaveDisbands 2 = true ∧ leaveDisbands 3 = false := by decide

theorem leaderPromotes_boundary :
    leaderPromotes true 3 = true ∧ leaderPromotes true 2 = false ∧
      leaderPromotes false 3 = false := by decide

theorem oustDisbands_boundary :
    oustDisbands 2 = true ∧ oustDisbands 3 = false := by decide

theorem changeLeaderAllowed_leader_only :
    changeLeaderAllowed true true = true ∧ changeLeaderAllowed false true = false ∧
      changeLeaderAllowed true false = false := by decide

theorem distributionClamp_known :
    distributionClamp (-1) = 0 ∧ distributionClamp 0 = 0 ∧ distributionClamp 4 = 4 ∧
      distributionClamp 5 = 5 := by decide

theorem distributionModeValid_known :
    distributionModeValid 0 = true ∧ distributionModeValid 4 = true ∧
      distributionModeValid 5 = false := by decide

theorem nonHostility_same_party :
    nonHostility true false false false false false = true := by decide

theorem nonHostility_none :
    nonHostility false false false false false false = false := by decide

theorem nonHostility_same_cc :
    nonHostility false true false false false false = true := by decide

theorem rewardMembers_ignores_cc :
    rewardMembers [1, 2] [3, 4, 5] = [1, 2] := by decide

theorem rewardEligible_boundary :
    rewardEligible true true true = true ∧ rewardEligible false true true = false ∧
      rewardEligible true false true = false ∧ rewardEligible true true false = false := by decide

theorem partyRewardRadius_eq : partyRewardRadius = 2500 := rfl

theorem partyQuestMaxHeightDiff_eq : partyQuestMaxHeightDiff = 400 := rfl

theorem lootRecipient_looter_fallback :
    lootRecipient .looter false [10, 20, 30] 0 0 99 = 99 := by decide

theorem lootRecipient_empty_fallback :
    lootRecipient .randomSpoil true [] 0 0 99 = 99 := by decide

theorem lootRecipient_random_non_spoil :
    lootRecipient .random false [10, 20, 30] 0 4 99 = 20 := by decide

theorem lootRecipient_random_spoil_fallback :
    lootRecipient .random true [10, 20, 30] 0 4 99 = 99 := by decide

theorem lootRecipient_random_spoil_uses_eligible :
    lootRecipient .randomSpoil true [10, 20, 30] 0 4 99 = 20 := by decide

theorem lootRecipient_order_round_robin :
    lootRecipient .order false [10, 20, 30] 3 0 99 = 10 ∧
      lootRecipient .order false [10, 20, 30] 4 0 99 = 20 ∧
      lootRecipient .order true [10, 20, 30] 3 0 99 = 99 ∧
      lootRecipient .orderSpoil true [10, 20, 30] 4 0 99 = 20 := by decide

theorem ccNonHostility_iff (same : Bool) : ccNonHostility same = same := rfl

theorem effectiveActivation_min :
    effectiveActivation 1 = 2 ∧ effectiveActivation 5 = 5 := by decide

theorem channelActive_boundary :
    channelActive 4 5 = false ∧ channelActive 5 5 = true ∧
      channelActive 1 1 = false ∧ channelActive 2 1 = true := by decide

theorem canAddPartyToChannel_full_false :
    canAddPartyToChannel true true true false false 50 = false ∧
      canAddPartyToChannel true true true false false 49 = true := by decide

theorem channelDisbands_boundary :
    channelDisbands 1 = true ∧ channelDisbands 2 = false := by decide

theorem channelLeaderFollowsParty_known :
    channelLeaderFollowsParty true true = true ∧
      channelLeaderFollowsParty true false = false ∧
      channelLeaderFollowsParty false true = false := by decide

end C4Spec.Proofs.PvpParty
