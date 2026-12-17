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
    canInvite true true true false false false 9 = false := by decide

theorem canInvite_eight_true :
    canInvite true true true false false false 8 = true := by decide

theorem canInvite_nonleader_false :
    canInvite true false true false false false 8 = false := by decide

theorem canInvite_solo_nonleader_true :
    canInvite false false true false false false 1 = true := by decide

theorem canInvite_target_in_party_false :
    canInvite true true true false true false 8 = false := by decide

theorem canInvite_target_pending_false :
    canInvite true true true false false true 8 = false := by decide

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


/-! ### D5 full predicate / transition specs (depth round) -/

theorem flagActive_iff (now expiry : Nat) : flagActive now expiry = true ↔ now < expiry := by
  unfold flagActive
  simp

theorem flagPhase_inactive_iff (now expiry : Nat) (blink : Bool) :
    flagPhase now expiry blink = .inactive ↔ expiry ≤ now := by
  unfold flagPhase
  by_cases h : expiry ≤ now
  · simp [h]
  · rw [if_neg h]
    split <;> simp [h]

theorem flagPhase_blink_iff (now expiry : Nat) (blink : Bool) :
    flagPhase now expiry blink = .blink ↔
      now < expiry ∧ blink = true ∧ expiry - now ≤ 5000 := by
  unfold flagPhase blinkWindowMs
  by_cases h : expiry ≤ now
  · have hn : ¬ now < expiry := by omega
    simp [h, hn]
  · have hn : now < expiry := by omega
    rw [if_neg h]
    by_cases hb : blink = true
    · by_cases h2 : expiry - now ≤ 5000
      · have hd : decide (expiry - now ≤ 5000) = true := decide_eq_true h2
        simp [hb, hd, h2, hn]
      · have hd : decide (expiry - now ≤ 5000) = false := decide_eq_false h2
        simp [hb, hd, h2, hn]
    · have hb' : blink = false := by cases blink <;> simp_all
      simp [hb', hn]

theorem flagPhase_active_iff (now expiry : Nat) (blink : Bool) :
    flagPhase now expiry blink = .active ↔
      now < expiry ∧ ¬ (blink = true ∧ expiry - now ≤ 5000) := by
  unfold flagPhase blinkWindowMs
  by_cases h : expiry ≤ now
  · have hn : ¬ now < expiry := by omega
    simp [h, hn]
  · have hn : now < expiry := by omega
    rw [if_neg h]
    by_cases hb : blink = true
    · by_cases h2 : expiry - now ≤ 5000
      · have hd : decide (expiry - now ≤ 5000) = true := decide_eq_true h2
        simp [hb, hd, h2, hn]
      · have hd : decide (expiry - now ≤ 5000) = false := decide_eq_false h2
        simp [hb, hd, h2, hn]
    · have hb' : blink = false := by cases blink <;> simp_all
      simp [hb', hn]

theorem flagActive_clear_at_expiry (expiry : Nat) : flagActive expiry expiry = false := by
  unfold flagActive
  simp

theorem flagMark_extends (duration a b : Nat) (h : a ≤ b) :
    flagMark duration a ≤ flagMark duration b := by
  unfold flagMark
  omega

theorem flagMark_active_at_mark {duration now : Nat} (h : 0 < duration) :
    flagActive now (flagMark duration now) = true := by
  unfold flagActive flagMark
  simp
  omega

theorem flagMark_renew_extends (duration a b : Nat) (h : a ≤ b) :
    flagMark duration a ≤ flagMark duration b := flagMark_extends duration a b h

theorem l2solo_c4_flag_relations :
    l2soloFlagMs = 15000 ∧ c4PvpFlagMs = 20000 ∧ c4NormalFlagMs = 40000 ∧
      blinkWindowMs = 5000 ∧ l2soloFlagMs < c4PvpFlagMs ∧ c4PvpFlagMs < c4NormalFlagMs := by
  decide

theorem flagTrigger_iff (ap tp sp ta sup : Bool) (k : Nat) :
    flagTrigger ap tp sp ta sup k = true ↔
      ap = true ∧ tp = true ∧ sp = false ∧ ta = true ∧ sup = false ∧ k = 0 := by
  unfold flagTrigger flagsAttacker
  simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq]
  grind

theorem flagTrigger_false_of_karma_pos {k : Nat} (hk : 0 < k) (ap tp sp ta sup : Bool) :
    flagTrigger ap tp sp ta sup k = false := by
  unfold flagTrigger flagsAttacker
  have hb : (k == 0) = false := by
    cases h : (k == 0) with
    | true => exact absurd (beq_iff_eq.mp h) (by omega)
    | false => rfl
  simp [hb]

theorem creditKill_applyTally_iff (kp vp sp ad sfd pz sb mw vf vip : Bool) (kk vk : Nat) :
    (creditKill kp vp sp ad sfd pz sb mw vf vip kk vk).applyTally = true ↔
      (creditKill kp vp sp ad sfd pz sb mw vf vip kk vk).outcome ≠ KillOutcome.none := by
  unfold creditKill
  split
  · simp
  · simp [bne_iff_ne]

theorem creditKill_clearVictimFlag_iff (kp vp sp ad sfd pz sb mw vf vip : Bool) (kk vk : Nat) :
    (creditKill kp vp sp ad sfd pz sb mw vf vip kk vk).clearVictimFlag = true ↔
      kp = true ∧ vp = true ∧ sp = false ∧ ad = false ∧ sfd = false ∧ vip = true := by
  unfold creditKill
  by_cases h : (!kp || !vp || sp || ad || sfd) = true
  · rw [if_pos h]
    simp only [Bool.or_eq_true, Bool.not_eq_true'] at h
    simp only [Bool.false_eq_true, false_iff]
    grind
  · rw [if_neg h]
    have hh : kp = true ∧ vp = true ∧ sp = false ∧ ad = false ∧ sfd = false := by
      simp only [Bool.or_eq_true, Bool.not_eq_true'] at h
      grind
    simp [hh.1, hh.2.1, hh.2.2.1, hh.2.2.2.1, hh.2.2.2.2]

theorem creditKill_clean_outcome (mw vf vip : Bool) (kk vk : Nat) :
    (creditKill true true false false false false false mw vf vip kk vk).outcome =
        killOutcome kk vk vf mw vip ∧
      (creditKill true true false false false false false mw vf vip kk vk).clearVictimFlag = vip := by
  unfold creditKill
  simp

theorem creditKill_clean_tally_iff (mw vf vip : Bool) (kk vk : Nat) :
    (creditKill true true false false false false false mw vf vip kk vk).applyTally = true ↔
      killOutcome kk vk vf mw vip ≠ KillOutcome.none := by
  rw [creditKill_applyTally_iff]
  rw [(creditKill_clean_outcome mw vf vip kk vk).1]

theorem creditKill_siege_field_none (pz sb mw vf vip kp vp sp : Bool) (kk vk : Nat) :
    (creditKill kp vp sp false true false false mw vf vip kk vk).outcome = .none := by
  unfold creditKill
  split <;> simp_all

theorem creditKill_pvp_zone_none_any (kp vp sp ad sfd sb mw vf vip : Bool) (kk vk : Nat) :
    (creditKill kp vp sp ad sfd true sb mw vf vip kk vk).outcome = .none := by
  unfold creditKill
  split <;> simp_all

theorem relationBits_collisions :
    relationBitParty2 = relationBitPvpFlag ∧ relationBitParty3 = relationBitHasKarma := by
  decide

theorem relationBits_known_values :
    relationBitPvpFlag = 2 ∧ relationBitHasKarma = 4 ∧ relationBitHasParty = 32 ∧
      relationBitClanMember = 64 ∧ relationBitInSiege = 512 ∧
      relationBitMutualWar = 32768 ∧ relationBitOneSidedWar = 65536 := by
  decide

theorem zoneSuppression_spec (a v kp vk bc w sZ vp ksn gm gcd : Bool) :
    (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).flagAllowed = !(a && v) ∧
      (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).nonOffensiveCastFlagAllowed = !a ∧
      (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).tallySuppressed = (a || v) ∧
      (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).pkDropSuppressed =
        ((v && kp) || (gm && !gcd) || (!vk && kp && bc && w)) ∧
      (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).karmaWashSuppressed = (v && !gm) ∧
      (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).deathPenaltySuppressed =
        (v && (if sZ then (vp && (kp || ksn)) else kp)) := by
  unfold zoneSuppression
  exact ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem zoneSuppression_flagAllowed_iff (a v kp vk bc w sZ vp ksn gm gcd : Bool) :
    (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).flagAllowed = true ↔
      a = false ∨ v = false := by
  unfold zoneSuppression
  simp [Bool.not_eq_true', Bool.and_eq_false_iff]

theorem zoneSuppression_karmaWash_iff (a v kp vk bc w sZ vp ksn gm gcd : Bool) :
    (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).karmaWashSuppressed = true ↔
      v = true ∧ gm = false := by
  unfold zoneSuppression
  simp [Bool.and_eq_true, Bool.not_eq_true']

theorem zoneSuppression_tally_iff (a v kp vk bc w sZ vp ksn gm gcd : Bool) :
    (zoneSuppression a v kp vk bc w sZ vp ksn gm gcd).tallySuppressed = true ↔
      a = true ∨ v = true := by
  unfold zoneSuppression
  simp

theorem zoneSuppression_deathPenalty_siege_iff (a v kp vk bc w vp ksn gm gcd : Bool) :
    (zoneSuppression a v kp vk bc w true vp ksn gm gcd).deathPenaltySuppressed = true ↔
      v = true ∧ vp = true ∧ (kp = true ∨ ksn = true) := by
  unfold zoneSuppression
  simp [Bool.and_eq_true, Bool.or_eq_true]

theorem zoneSuppression_deathPenalty_nonsiege_iff (a v kp vk bc w vp ksn gm gcd : Bool) :
    (zoneSuppression a v kp vk bc w false vp ksn gm gcd).deathPenaltySuppressed = true ↔
      v = true ∧ kp = true := by
  unfold zoneSuppression
  simp [Bool.and_eq_true]

theorem chaotic_iff' (karma : Nat) : chaotic karma = true ↔ 0 < karma := by
  unfold chaotic
  simp

theorem pkDropEligible_iff (karma pk : Nat) :
    pkDropEligible karma pk = true ↔ 0 < karma ∧ 5 ≤ pk := by
  unfold pkDropEligible chaotic
  simp

theorem karmaAfterAward_spec (karma award : Nat) :
    karmaAfterAward karma award = min 2147483647 (karma + award) := rfl

theorem karmaAfterAward_zero (karma : Nat) (h : karma ≤ 2147483647) :
    karmaAfterAward karma 0 = karma := by
  unfold karmaAfterAward
  rw [Nat.add_zero]
  exact Nat.min_eq_right h

theorem karmaAfterAward_mono_award (k a a' : Nat) (h : a ≤ a') :
    karmaAfterAward k a ≤ karmaAfterAward k a' := by
  unfold karmaAfterAward
  have h1 : k + a ≤ k + a' := by omega
  exact Nat.le_min.mpr ⟨Nat.min_le_left _ _, Nat.le_trans (Nat.min_le_right _ _) h1⟩

theorem guardEngages_iff (itg sg k a ic los : Bool) (d : Int) :
    guardEngages itg sg k a ic los d = true ↔
      itg = true ∧ sg = false ∧ k = true ∧ a = true ∧ ic = false ∧ los = true ∧
        d ≤ 1000 * 1000 := by
  unfold guardEngages townGuardEngages
  simp only [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem gatekeeperDecision_refused_iff (karma : Nat) :
    (gatekeeperDecision karma).refused = true ↔ 0 < karma := by
  unfold gatekeeperDecision gatekeeperRefuses chaotic
  by_cases h : 0 < karma <;> simp [h]

theorem gatekeeperDecision_text (karma : Nat) (h : 0 < karma) :
    (gatekeeperDecision karma).sayText = "Go away, you're not welcome here." := by
  unfold gatekeeperDecision gatekeeperRefuses chaotic
  simp [h, gatekeeperRefusalText]

theorem gatekeeperDecision_actionFailed_iff (karma : Nat) :
    (gatekeeperDecision karma).actionFailed = true ↔ 0 < karma := by
  unfold gatekeeperDecision gatekeeperRefuses chaotic
  by_cases h : 0 < karma <;> simp [h]

theorem gatekeeperDecision_no_adena_when_refused (karma : Nat) (h : 0 < karma) :
    (gatekeeperDecision karma).adenaCharged = false := by
  unfold gatekeeperDecision gatekeeperRefuses chaotic
  simp [h]

theorem gatekeeperDecision_calm_charges (karma : Nat) (h : ¬ 0 < karma) :
    (gatekeeperDecision karma).refused = false ∧
      (gatekeeperDecision karma).adenaCharged = true := by
  unfold gatekeeperDecision gatekeeperRefuses chaotic
  simp [h]

theorem townFor_iff (karma : Nat) (town : String) :
    townFor karma town = (if 0 < karma then "Floran Village" else town) := by
  unfold townFor closesTowns chaotic
  by_cases h : 0 < karma <;> simp [h]

theorem townFor_floran_iff (karma : Nat) (town : String) :
    townFor karma town = "Floran Village" ↔ 0 < karma ∨ town = "Floran Village" := by
  rw [townFor_iff]
  by_cases h : 0 < karma <;> simp [h]

theorem meetingRouteAllowed_iff (karma : Nat) (tf fz ns wm : Bool) :
    meetingRouteAllowed karma tf fz ns wm = true ↔
      karma = 0 ∨ (tf = true ∧ fz = true ∧ ns = true ∧ wm = true) := by
  unfold meetingRouteAllowed closesTowns chaotic
  simp only [Bool.or_eq_true, Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem meetingRouteAllowed_chaotic_iff (karma : Nat) (hk : 0 < karma)
    (tf fz ns wm : Bool) :
    meetingRouteAllowed karma tf fz ns wm = true ↔
      tf = true ∧ fz = true ∧ ns = true ∧ wm = true := by
  rw [meetingRouteAllowed_iff]
  constructor
  · intro h
    rcases h with h0 | h
    · omega
    · exact h
  · intro h; exact Or.inr h


/-! ### Arena, party, reward, loot and command-channel specs -/

theorem duel_release_from_active :
    duelTransition .prepared .release = some .none ∧
      duelTransition .ready .release = some .none ∧
      duelTransition .fighting .release = some .none := by
  decide

theorem duel_no_skip_preparation :
    duelTransition .none .enter = none ∧ duelTransition .none .go = none ∧
      duelTransition .prepared .go = none ∧ duelTransition .ready .enter = none := by
  decide

theorem duel_prepared_only_from_select (s : DuelState) (a : DuelAction) :
    duelTransition s a = some .prepared ↔ s = .none ∧ a = .select := by
  cases s <;> cases a <;> decide

theorem duel_ready_from_enter_or_botDeath (s : DuelState) (a : DuelAction) :
    duelTransition s a = some .ready ↔
      (s = .prepared ∧ a = .enter) ∨ (s = .fighting ∧ a = .botDeath) := by
  cases s <;> cases a <;> decide

theorem duel_fighting_only_from_ready_go (s : DuelState) (a : DuelAction) :
    duelTransition s a = some .fighting ↔ s = .ready ∧ a = .go := by
  cases s <;> cases a <;> decide

theorem duel_finished_only_by_playerDeath (s : DuelState) (a : DuelAction) :
    duelTransition s a = some .finished ↔ s = .fighting ∧ a = .playerDeath := by
  cases s <;> cases a <;> decide

theorem duel_botDeath_ready_to_fight_again :
    duelTransition .fighting .botDeath = some .ready ∧
      duelTransition .ready .go = some .fighting := by
  decide

theorem duelPrepareTimeoutMs_eq : duelPrepareTimeoutMs = 600000 := rfl

theorem arenaBuffModeAllowed_iff (state : DuelState) (entered : Bool) :
    arenaBuffModeAllowed state entered = true ↔ state = .prepared ∧ entered = false := by
  unfold arenaBuffModeAllowed
  simp only [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]

theorem arenaHealAllowed_iff (entered : Bool) :
    arenaHealAllowed entered = true ↔ entered = false := by
  unfold arenaHealAllowed
  simp

theorem arenaCanInteract_eqB_false (active : Bool) (state : DuelState) (entered aAP bAP aR bR aE bE : Bool) :
    arenaCanInteract active state entered aAP bAP aR bR aE bE true = false := by
  unfold arenaCanInteract
  simp

theorem arenaSuppressConsequences_iff (duelActive aResolves bResolves aEqB : Bool) :
    arenaSuppressConsequences duelActive aResolves bResolves aEqB = true ↔
      duelActive = true ∧ aResolves = true ∧ bResolves = true ∧ aEqB = false := by
  unfold arenaSuppressConsequences
  simp only [Bool.and_eq_true, Bool.not_eq_true']
  grind

theorem arenaCanInteract_no_duel_iff (state : DuelState) (entered aAP bAP aR bR aE bE aEqB : Bool) :
    arenaCanInteract false state entered aAP bAP aR bR aE bE aEqB = true ↔
      aEqB = false ∧ aAP = false ∧ bAP = false := by
  unfold arenaCanInteract
  by_cases h : aEqB = true
  · simp [h]
  · have h' : aEqB = false := by cases aEqB <;> simp_all
    simp [h', Bool.and_eq_true, Bool.not_eq_true']

theorem arenaCanInteract_iff (active : Bool) (state : DuelState) (entered aAP bAP aR bR aE bE aEqB : Bool) :
    arenaCanInteract active state entered aAP bAP aR bR aE bE aEqB = true ↔
      aEqB = false ∧
        ((active = false ∧ aAP = false ∧ bAP = false) ∨
          (active = true ∧
            ((state = .prepared ∧ entered = false ∧ aE = false ∧ bE = false) ∨
              (¬ (state = .prepared ∧ entered = false) ∧ state = .fighting ∧
                aR = true ∧ bR = true)))) := by
  unfold arenaCanInteract
  by_cases h1 : aEqB = true
  · simp [h1]
  · have h1' : aEqB = false := by cases aEqB <;> simp_all
    by_cases h2 : active = true
    · cases state <;> simp_all [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]
    · have h2' : active = false := by cases active <;> simp_all
      simp_all [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]

theorem arenaCanInteract_fighting_iff (entered aAP bAP aR bR aE bE aEqB : Bool) :
    arenaCanInteract true .fighting entered aAP bAP aR bR aE bE aEqB = true ↔
      aEqB = false ∧ aR = true ∧ bR = true := by
  rw [arenaCanInteract_iff]
  simp [Bool.and_eq_true]

theorem automaticArenaBuff_iff (p n st b eh t se c po df bad dur has : Bool) :
    automaticArenaBuff p n st b eh t se c po df bad dur has = true ↔
      p = false ∧ n = false ∧ st = true ∧ b = true ∧ eh = true ∧ t = false ∧
        se = false ∧ c = false ∧ po = false ∧ df = false ∧ bad = false ∧
        dur = true ∧ has = true := by
  unfold automaticArenaBuff
  simp only [Bool.and_eq_true, Bool.not_eq_true']
  grind

theorem canInvite_iff (ip il to ts tip tp : Bool) (n : Nat) :
    canInvite ip il to ts tip tp n = true ↔
      (ip = false ∨ il = true) ∧ to = true ∧ ts = false ∧ tip = false ∧ tp = false ∧
        n < 9 := by
  unfold canInvite maxPartyMembers
  simp only [Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem canInvite_bounded (ip il to ts tip tp : Bool) (n : Nat)
    (h : canInvite ip il to ts tip tp n = true) : n + 1 ≤ 9 := by
  rw [canInvite_iff] at h
  omega

theorem leaveDisbands_iff (n : Nat) : leaveDisbands n = true ↔ n ≤ 2 := by
  unfold leaveDisbands
  simp

theorem leaderPromotes_iff (il : Bool) (n : Nat) :
    leaderPromotes il n = true ↔ il = true ∧ 2 < n := by
  unfold leaderPromotes
  simp only [Bool.and_eq_true, decide_eq_true_eq]

theorem oustDisbands_iff (n : Nat) : oustDisbands n = true ↔ n ≤ 2 := by
  unfold oustDisbands
  simp

theorem changeLeaderAllowed_iff (il tm : Bool) :
    changeLeaderAllowed il tm = true ↔ il = true ∧ tm = true := by
  unfold changeLeaderAllowed
  simp only [Bool.and_eq_true]

theorem leaveOutcome_known :
    leaveOutcome true 1 = .disband ∧ leaveOutcome true 2 = .disband ∧
      leaveOutcome true 3 = .promoteLeader ∧ leaveOutcome false 3 = .removeMember ∧
      leaveOutcome false 2 = .disband := by
  decide

theorem leaveOutcome_disband_iff (il : Bool) (n : Nat) :
    leaveOutcome il n = .disband ↔ n ≤ 2 := by
  unfold leaveOutcome leaveDisbands
  by_cases h : n ≤ 2
  · have hd : decide (n ≤ 2) = true := decide_eq_true h
    simp [hd, h]
  · have hd : decide (n ≤ 2) = false := decide_eq_false h
    cases il <;> simp [hd, h]

theorem leaveOutcome_promotes_iff (il : Bool) (n : Nat) :
    leaveOutcome il n = .promoteLeader ↔ il = true ∧ 2 < n := by
  unfold leaveOutcome leaveDisbands
  by_cases h : n ≤ 2
  · have hd : decide (n ≤ 2) = true := decide_eq_true h
    simp [hd, h]
  · have hd : decide (n ≤ 2) = false := decide_eq_false h
    have hn : 2 < n := by omega
    cases il <;> simp [hd, h, hn]

theorem oustOutcome_known :
    oustOutcome true false true 2 = .disband ∧
      oustOutcome true false true 3 = .removeMember ∧
      oustOutcome false false true 3 = .refused ∧
      oustOutcome true true true 3 = .refused ∧
      oustOutcome true false false 3 = .refused := by
  decide

theorem oustOutcome_refused_iff (il ts tk : Bool) (n : Nat) :
    oustOutcome il ts tk n = .refused ↔ ¬ (il = true ∧ ts = false ∧ tk = true) := by
  unfold oustOutcome
  by_cases h : (il && !ts && tk) = true
  · rw [if_pos h]
    have hh : il = true ∧ ts = false ∧ tk = true := by
      simp [Bool.and_eq_true, Bool.not_eq_true'] at h
      exact ⟨h.1.1, h.1.2, h.2⟩
    by_cases hd : oustDisbands n <;> simp [hd, hh]
  · rw [if_neg h]
    have hh : ¬ (il = true ∧ ts = false ∧ tk = true) := by
      intro hc; apply h; simp [hc.1, hc.2.1, hc.2.2]
    simp [hh]

theorem dismissAllowed_iff (il : Bool) : dismissAllowed il = true ↔ il = true := by
  unfold dismissAllowed
  simp

theorem logoutClearsPending_eq (pending : List Nat) : logoutClearsPending pending = [] := rfl

theorem inviteTimeoutMs_eq : inviteTimeoutMs = 15000 := rfl

theorem inviteExpired_iff (createdAt now : Nat) :
    inviteExpired createdAt now = true ↔ createdAt + 15000 ≤ now := by
  unfold inviteExpired inviteTimeoutMs
  simp

theorem inviteExpired_boundary :
    inviteExpired 1000 15999 = false ∧ inviteExpired 1000 16000 = true := by
  decide

theorem nonHostility_iff (sp sc se scl sa ss : Bool) :
    nonHostility sp sc se scl sa ss = true ↔
      sp = true ∨ sc = true ∨ se = true ∨ scl = true ∨ sa = true ∨ ss = true := by
  unfold nonHostility
  simp only [Bool.or_eq_true]
  grind

theorem nonHostility_party_autoAttackable_false (sC sE sET pz sS bP sCl sA mW kP pF : Bool) :
    autoAttackable false false false false true sC sE sET pz sS bP sCl sA mW kP pF = false := by
  unfold autoAttackable
  simp

theorem nonHostility_cc_autoAttackable_false (sP sE sET pz sS bP sCl sA mW kP pF : Bool) :
    autoAttackable false false false false sP true sE sET pz sS bP sCl sA mW kP pF = false := by
  unfold autoAttackable
  by_cases h : (sP || true) = true
  · simp [h]
  · have hh : (sP || true) = true := by simp
    simp [hh]

theorem nonHostility_event_team_autoAttackable_false (sP sC sS bP sCl sA mW kP pF : Bool) :
    autoAttackable false false false false sP sC true true false sS bP sCl sA mW kP pF = false := by
  unfold autoAttackable
  simp

theorem nonHostility_siege_autoAttackable_false (sP sC sET pz bP sCl sA mW kP pF : Bool) :
    autoAttackable false false false false sP sC false sET pz true bP sCl sA mW kP pF = false := by
  unfold autoAttackable
  by_cases h1 : sP = true
  · simp [h1]
  · by_cases h2 : sC = true
    · simp [h2]
    · have hP : sP = false := by cases sP <;> simp_all
      have hC : sC = false := by cases sC <;> simp_all
      simp [hP, hC]

theorem rewardEligible_iff (a w r : Bool) :
    rewardEligible a w r = true ↔ a = true ∧ w = true ∧ r = true := by
  unfold rewardEligible
  simp only [Bool.and_eq_true]
  grind

theorem rewardParticipantIds_mem (members : List (Nat × Bool)) {x : Nat}
    (h : x ∈ rewardParticipantIds members) :
    ∃ m ∈ members, m.1 = x ∧ m.2 = true := by
  unfold rewardParticipantIds at h
  rw [List.mem_map] at h
  obtain ⟨m, hm, rfl⟩ := h
  rw [List.mem_filter] at hm
  exact ⟨m, hm.1, rfl, by simpa using hm.2⟩

theorem rewardParticipantIds_subset (members : List (Nat × Bool)) {x : Nat}
    (h : x ∈ rewardParticipantIds members) : ∃ m ∈ members, m.1 = x := by
  obtain ⟨m, hm, hx, _⟩ := rewardParticipantIds_mem members h
  exact ⟨m, hm, hx⟩

theorem rewardParticipantIds_none (members : List (Nat × Bool))
    (h : ∀ m ∈ members, m.2 = false) : rewardParticipantIds members = [] := by
  unfold rewardParticipantIds
  have hf : List.filter (fun m : Nat × Bool => m.2) members = [] := by
    rw [List.filter_eq_nil_iff]
    intro m hm
    simp [h m hm]
  rw [hf]
  rfl

theorem questRecipientEligible_iff (dz : Int) (k : Bool) :
    questRecipientEligible dz k = true ↔ Int.natAbs dz ≤ 400 ∧ k = false := by
  unfold questRecipientEligible partyQuestMaxHeightDiff
  simp [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]

theorem questRecipientEligible_boundary :
    questRecipientEligible 400 false = true ∧ questRecipientEligible 401 false = false ∧
      questRecipientEligible (-400) false = true ∧ questRecipientEligible 0 true = false := by
  unfold questRecipientEligible partyQuestMaxHeightDiff
  decide

theorem distributionClamp_nonneg (raw : Int) : 0 ≤ distributionClamp raw := by
  unfold distributionClamp
  by_cases h : raw < 0
  · rw [if_pos h]; omega
  · rw [if_neg h]; omega

theorem distributionClamp_eq_raw {raw : Int} (h : 0 ≤ raw) :
    distributionClamp raw = raw := by
  unfold distributionClamp
  rw [if_neg (by omega)]

theorem distributionClamp_zero_of_neg {raw : Int} (h : raw < 0) :
    distributionClamp raw = 0 := by
  unfold distributionClamp
  rw [if_pos h]

theorem distributionModeValid_iff (m : Nat) :
    distributionModeValid m = true ↔ m ≤ 4 := by
  unfold distributionModeValid
  simp

theorem newPartyDistribution_eq (raw : Int) :
    newPartyDistribution raw = distributionClamp raw := rfl

theorem newPartyDistribution_nonneg (raw : Int) : 0 ≤ newPartyDistribution raw := by
  rw [newPartyDistribution_eq]; exact distributionClamp_nonneg raw

theorem newPartyDistribution_eq_raw {raw : Int} (h : 0 ≤ raw) :
    newPartyDistribution raw = raw := by
  rw [newPartyDistribution_eq]; exact distributionClamp_eq_raw h

theorem newPartyDistribution_zero_of_neg {raw : Int} (h : raw < 0) :
    newPartyDistribution raw = 0 := by
  rw [newPartyDistribution_eq]; exact distributionClamp_zero_of_neg h

theorem existingPartyDistribution_ignores_invite (stored raw : Int) :
    existingPartyDistribution stored raw = stored := rfl

theorem lootRecipient_random_spec (isSpoil : Bool) (e : List Nat) (c r f : Nat) :
    lootRecipient .random isSpoil e c r f =
      (if isSpoil then f else e.getD (r % e.length) f) := rfl

theorem lootRecipient_randomSpoil_spec (isSpoil : Bool) (e : List Nat) (c r f : Nat) :
    lootRecipient .randomSpoil isSpoil e c r f = e.getD (r % e.length) f := rfl

theorem lootRecipient_order_spec (isSpoil : Bool) (e : List Nat) (c r f : Nat) :
    lootRecipient .order isSpoil e c r f =
      (if isSpoil then f else e.getD (c % e.length) f) := rfl

theorem lootRecipient_orderSpoil_spec (isSpoil : Bool) (e : List Nat) (c r f : Nat) :
    lootRecipient .orderSpoil isSpoil e c r f = e.getD (c % e.length) f := rfl

theorem lootRecipient_spoil_gates (e : List Nat) (c r f : Nat) :
    lootRecipient .random true e c r f = f ∧ lootRecipient .order true e c r f = f := by
  unfold lootRecipient
  simp

theorem getD_mod_mem (e : List Nat) (i f : Nat) (h : e ≠ []) :
    e.getD (i % e.length) f ∈ e := by
  have hpos : 0 < e.length := by cases e <;> simp_all
  have hlt : i % e.length < e.length := Nat.mod_lt _ hpos
  rw [List.getD_eq_getElem?_getD, List.getElem?_eq_getElem hlt]
  simpa using List.getElem_mem hlt

theorem lootRecipient_random_mem (e : List Nat) (h : e ≠ []) (c r f : Nat) :
    lootRecipient .randomSpoil false e c r f ∈ e := by
  rw [lootRecipient_randomSpoil_spec]
  exact getD_mod_mem e r f h

theorem lootRecipient_order_mem (e : List Nat) (h : e ≠ []) (c r f : Nat) :
    lootRecipient .orderSpoil false e c r f ∈ e := by
  rw [lootRecipient_orderSpoil_spec]
  exact getD_mod_mem e c f h

theorem lootRecipient_empty (isSpoil : Bool) (c r f : Nat) :
    lootRecipient .randomSpoil isSpoil [] c r f = f ∧
      lootRecipient .orderSpoil isSpoil [] c r f = f ∧
      lootRecipient .looter isSpoil [] c r f = f := by
  unfold lootRecipient
  simp

theorem nextLootCursor_spec (mode : LootMode) (cursor : Nat) :
    nextLootCursor mode cursor =
      (match mode with | .order | .orderSpoil => cursor + 1 | _ => cursor) := rfl

theorem nextLootCursor_known :
    nextLootCursor .looter 5 = 5 ∧ nextLootCursor .random 5 = 5 ∧
      nextLootCursor .randomSpoil 5 = 5 ∧ nextLootCursor .order 5 = 6 ∧
      nextLootCursor .orderSpoil 5 = 6 := by
  decide

theorem effectiveActivation_eq_max (c : Nat) : effectiveActivation c = max 2 c := rfl

theorem effectiveActivation_ge_two (c : Nat) : 2 ≤ effectiveActivation c := by
  unfold effectiveActivation minChannelActivation
  exact Nat.le_max_left 2 c

theorem effectiveActivation_of_ge {c : Nat} (h : 2 ≤ c) : effectiveActivation c = c := by
  unfold effectiveActivation minChannelActivation
  exact Nat.max_eq_right h

theorem channelActive_iff (p a : Nat) :
    channelActive p a = true ↔ max 2 a ≤ p := by
  unfold channelActive effectiveActivation minChannelActivation
  simp

theorem channelActive_ge_iff (p a : Nat) (h : 2 ≤ a) :
    channelActive p a = true ↔ a ≤ p := by
  rw [channelActive_iff]
  have hmax : max 2 a = a := effectiveActivation_of_ge h
  rw [hmax]

theorem canAddPartyToChannel_iff (rl tl tip tic sp : Bool) (n : Nat) :
    canAddPartyToChannel rl tl tip tic sp n = true ↔
      rl = true ∧ tl = true ∧ tip = true ∧ tic = false ∧ sp = false ∧ n < 50 := by
  unfold canAddPartyToChannel maxCommandChannelParties
  simp only [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem channelDisbands_iff (p : Nat) : channelDisbands p = true ↔ p < 2 := by
  unfold channelDisbands
  simp

theorem channelLeaderFollowsParty_iff (held changed : Bool) :
    channelLeaderFollowsParty held changed = true ↔ held = true ∧ changed = true := by
  unfold channelLeaderFollowsParty
  simp only [Bool.and_eq_true]

theorem channelCreate_iff (rcl clok inch : Bool) (party : Nat) :
    channelCreate rcl clok inch party =
      (if rcl && clok && !inch then
        some { active := true, parties := 1, leaderParty := some party } else none) := rfl

theorem channelCreate_created (party : Nat) :
    channelCreate true true false party =
      some { active := true, parties := 1, leaderParty := some party } := by
  simp [channelCreate]

theorem channelCreate_refused (rcl clok inch : Bool) (party : Nat)
    (h : ¬ (rcl = true ∧ clok = true ∧ inch = false)) :
    channelCreate rcl clok inch party = none := by
  unfold channelCreate
  rw [if_neg (by simp only [Bool.and_eq_true, Bool.not_eq_true']; grind)]

theorem channelAddParty_some_iff (st : ChannelState) (rl tl tip tic sp : Bool)
    (st' : ChannelState) :
    channelAddParty st rl tl tip tic sp = some st' ↔
      canAddPartyToChannel rl tl tip tic sp st.parties = true ∧
        st' = { st with parties := st.parties + 1 } := by
  unfold channelAddParty
  by_cases h : canAddPartyToChannel rl tl tip tic sp st.parties = true
  · rw [if_pos h]
    simp [h, eq_comm]
  · have h' : canAddPartyToChannel rl tl tip tic sp st.parties = false := by
      cases hv : canAddPartyToChannel rl tl tip tic sp st.parties with
      | false => rfl
      | true => exact absurd hv h
    have hne : ¬ (canAddPartyToChannel rl tl tip tic sp st.parties = true) := by
      intro hh
      rw [h'] at hh
      cases hh
    rw [if_neg hne]
    simp [h']

theorem channelAddParty_bounded (st : ChannelState) (rl tl tip tic sp : Bool)
    (st' : ChannelState) (h : channelAddParty st rl tl tip tic sp = some st') :
    st'.parties = st.parties + 1 ∧ st.parties < 50 ∧ st'.parties ≤ 50 := by
  rw [channelAddParty_some_iff] at h
  obtain ⟨hc, rfl⟩ := h
  rw [canAddPartyToChannel_iff] at hc
  refine ⟨rfl, hc.2.2.2.2.2, ?_⟩
  dsimp only
  omega

theorem channelRemoveParty_disbands_small (st : ChannelState) (removedHeldLeader : Bool)
    (h : st.parties ≤ 2) :
    channelRemoveParty st removedHeldLeader = { active := false, parties := 0, leaderParty := none } := by
  unfold channelRemoveParty
  split
  · rfl
  · rename_i hneg
    exact absurd (Or.inl (by omega : st.parties - 1 < 2)) hneg

theorem channelRemoveParty_disbands_leader (st : ChannelState) :
    channelRemoveParty st true = { active := false, parties := 0, leaderParty := none } := by
  unfold channelRemoveParty
  simp

theorem channelRemoveParty_keeps (st : ChannelState) (h : 2 < st.parties) :
    channelRemoveParty st false = { st with parties := st.parties - 1 } := by
  unfold channelRemoveParty
  split
  · rename_i hpos
    rcases hpos with hpos | hpos
    · omega
    · simp at hpos
  · rfl

theorem channelOustParty_some_iff (st : ChannelState) (rl : Bool) (st' : ChannelState) :
    channelOustParty st rl = some st' ↔
      rl = true ∧
        (st' = { active := false, parties := 0, leaderParty := none } ∧ st.parties - 1 < 2 ∨
          st' = { st with parties := st.parties - 1 } ∧ ¬ st.parties - 1 < 2) := by
  unfold channelOustParty
  by_cases h : rl = true
  · rw [if_pos h]
    by_cases h2 : st.parties - 1 < 2
    · rw [if_pos h2]
      simp [h, h2, eq_comm]
    · rw [if_neg h2]
      simp [h, h2, eq_comm]
  · rw [if_neg h]
    simp [h]

theorem channelOustParty_disbands_small (st : ChannelState) (h : st.parties ≤ 2) :
    channelOustParty st true = some { active := false, parties := 0, leaderParty := none } := by
  unfold channelOustParty
  have h2 : st.parties - 1 < 2 := by omega
  simp [h2]

theorem channelLeaderAfterChange_iff (st : ChannelState) (held changed : Bool)
    (newLeader : Nat) :
    channelLeaderAfterChange st held changed newLeader =
      (if held = true ∧ changed = true then { st with leaderParty := some newLeader } else st) := by
  unfold channelLeaderAfterChange channelLeaderFollowsParty
  by_cases h : (held && changed) = true
  · have hh : held = true ∧ changed = true := by
      simp [Bool.and_eq_true] at h; exact h
    simp [h, hh.1, hh.2]
  · have hh : ¬ (held = true ∧ changed = true) := by
      intro hc; apply h; simp [hc.1, hc.2]
    simp [h, hh]

theorem commandChannel_rewards_unaffected (party cc : List Nat) :
    rewardMembers party cc = party := rfl

/-! ### Arena-death restart -/

theorem arenaDeathActive_iff (s d : Bool) :
    arenaDeathActive s d = true ↔ s = true ∧ d = true := by
  unfold arenaDeathActive
  simp only [Bool.and_eq_true]

theorem arenaDeathDestination_eq :
    arenaDeathDestination = (73890, 142656, -3778) := rfl

theorem arenaDeathSameMap_eq : arenaDeathSameMap = true := rfl

theorem arenaDeathCanFail_eq : arenaDeathCanFail = false := rfl

theorem autoAttackable_iff (an aself apet amon sp scc se set pz ss bpz scl sal mw kp pf : Bool) :
    autoAttackable an aself apet amon sp scc se set pz ss bpz scl sal mw kp pf = true ↔
      (an || aself || apet) = false ∧
        (amon = true ∨
          ((sp || scc) = false ∧
            ((se = true ∧ set = false) ∨
              (se = false ∧ pz = false ∧ ss = false ∧
                (bpz = true ∨
                  (bpz = false ∧ (scl || sal) = false ∧ (mw || kp || pf) = true)))))) := by
  unfold autoAttackable
  by_cases h0 : (an || aself || apet) = true
  · simp [h0]
  · rw [if_neg h0]
    have h0f : (an || aself || apet) = false := by
      cases hv : (an || aself || apet) with
      | false => rfl
      | true => exact absurd hv h0
    by_cases h1 : amon = true
    · simp [h0f, h1]
    · rw [if_neg h1]
      have h1f : amon = false := by
        cases hv : amon with
        | false => rfl
        | true => exact absurd hv h1
      by_cases h2 : (sp || scc) = true
      · simp [h0f, h1f, h2]
      · rw [if_neg h2]
        have h2f : (sp || scc) = false := by
          cases hv : (sp || scc) with
          | false => rfl
          | true => exact absurd hv h2
        by_cases h3 : se = true
        · rw [if_pos h3]
          by_cases h4 : set = true
          · simp [h0f, h1f, h2f, h3, h4]
          · have h4f : set = false := by
              cases hv : set with
              | false => rfl
              | true => exact absurd hv h4
            simp [h0f, h1f, h2f, h3, h4f]
        · rw [if_neg h3]
          have h3f : se = false := by
            cases hv : se with
            | false => rfl
            | true => exact absurd hv h3
          by_cases h5 : pz = true
          · simp [h0f, h1f, h2f, h3f, h5]
          · rw [if_neg h5]
            have h5f : pz = false := by
                cases hv : pz with
                | false => rfl
                | true => exact absurd hv h5
            by_cases h6 : ss = true
            · simp [h0f, h1f, h2f, h3f, h5f, h6]
            · rw [if_neg h6]
              have h6f : ss = false := by
                    cases hv : ss with
                    | false => rfl
                    | true => exact absurd hv h6
              by_cases h7 : bpz = true
              · simp [h0f, h1f, h2f, h3f, h5f, h6f, h7]
              · rw [if_neg h7]
                have h7f : bpz = false := by
                      cases hv : bpz with
                      | false => rfl
                      | true => exact absurd hv h7
                by_cases h8 : (scl || sal) = true
                · simp [h0f, h1f, h2f, h3f, h5f, h6f, h7f, h8]
                · rw [if_neg h8]
                  have h8f : (scl || sal) = false := by
                        cases hv : (scl || sal) with
                        | false => rfl
                        | true => exact absurd hv h8
                  simp [h0f, h1f, h2f, h3f, h5f, h6f, h7f, h8f]

end C4Spec.Proofs.PvpParty
