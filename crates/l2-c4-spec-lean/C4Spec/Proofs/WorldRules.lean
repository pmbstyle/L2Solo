import C4Spec.WorldRules
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.WorldRules

open C4Spec.WorldRules

/-! Clean-room proofs for the D4 world/actor rule models: geodata primitives,
zone predicates, aggro/grace/guard checks, spawn timing, restart selection and
NPC AI boundaries. Every public theorem is audited in
`C4Spec/CheckAxioms.lean`. -/

/-! ### Geodata -/

theorem decodeCellZ_bounds (raw : Nat) :
    -16384 ≤ decodeCellZ raw ∧ decodeCellZ raw ≤ 16376 := by
  unfold decodeCellZ signExtend12
  have hmod : raw % 65536 / 16 < 4096 := by
    have h1 : raw % 65536 < 65536 := Nat.mod_lt raw (by decide)
    omega
  by_cases h : 2048 ≤ raw % 65536 / 16
  · rw [if_pos h]
    omega
  · rw [if_neg h]
    omega

theorem decodeCellZ_multiple_of_8 (raw : Nat) :
    ∃ k : Int, decodeCellZ raw = k * 8 := by
  refine ⟨signExtend12 ((raw % 65536) / 16), ?_⟩
  rfl

theorem decodeCellZ_known_neg8 : decodeCellZ 0xFFF8 = -8 := by decide

theorem decodeCellZ_known_min : decodeCellZ 0x8000 = -16384 := by decide

theorem decodeCellZ_known_max : decodeCellZ 0x7FF0 = 16376 := by decide

theorem decodeCellZ_zero : decodeCellZ 0 = 0 := by decide

theorem decodeCellNswe_bounds (raw : Nat) : decodeCellNswe raw ≤ 15 := by
  unfold decodeCellNswe
  exact Nat.le_of_lt_succ (Nat.mod_lt raw (by decide))

theorem regionX_zero : regionX 0 = 20 := by decide

theorem regionX_32768 : regionX 32768 = 21 := by decide

theorem regionX_neg1 : regionX (-1) = 19 := by decide

theorem regionY_zero : regionY 0 = 18 := by decide

theorem localX_bounds (x : Int) : 0 ≤ localX x ∧ localX x < 32768 := by
  unfold localX
  exact ⟨Int.emod_nonneg x (by decide), Int.emod_lt_of_pos x (by decide)⟩

theorem localY_bounds (y : Int) : 0 ≤ localY y ∧ localY y < 32768 := by
  unfold localY
  exact ⟨Int.emod_nonneg y (by decide), Int.emod_lt_of_pos y (by decide)⟩

theorem blockIndex_lt (x y : Int) : blockIndex x y < 65536 := by
  have hx : (localX x).toNat < 32768 := by
    have h := localX_bounds x
    omega
  have hy : (localY y).toNat < 32768 := by
    have h := localY_bounds y
    omega
  have hxa : ((localX x).toNat / 128 % 256) < 256 := Nat.mod_lt _ (by decide)
  have hya : ((localY y).toNat / 128 % 256) < 256 := Nat.mod_lt _ (by decide)
  unfold blockIndex
  omega

theorem cellInBlock_lt (x y : Int) : cellInBlock x y < 64 := by
  have hx : (localX x).toNat < 32768 := by
    have h := localX_bounds x
    omega
  have hy : (localY y).toNat < 32768 := by
    have h := localY_bounds y
    omega
  have hxa : ((localX x).toNat / 16 % 8) < 8 := Nat.mod_lt _ (by decide)
  have hya : ((localY y).toNat / 16 % 8) < 8 := Nat.mod_lt _ (by decide)
  unfold cellInBlock
  omega

theorem cellStepAllowed_closed_destination (fromNswe exitBit : Nat) (fromZ toZ : Int) :
    cellStepAllowed fromNswe 0 exitBit fromZ toZ = false := by
  unfold cellStepAllowed
  simp

theorem cellStepAllowed_exit_closed (toNswe exitBit : Nat) (fromZ toZ : Int) :
    cellStepAllowed 0 toNswe exitBit fromZ toZ = false := by
  unfold cellStepAllowed hasExitBit
  simp

theorem cellStepAllowed_steep_up_rejected (fromNswe exitBit : Nat) (fromZ : Int) :
    cellStepAllowed fromNswe 15 exitBit fromZ (fromZ + 65) = false := by
  unfold cellStepAllowed
  have h : ¬ (fromZ + 65 - fromZ ≤ 64) := by omega
  simp [h]

theorem cellStepAllowed_free_fall (fromNswe toNswe exitBit : Nat) :
    cellStepAllowed fromNswe toNswe exitBit 100 0 = true ↔
      hasExitBit fromNswe exitBit = true ∧ toNswe ≠ 0 := by
  unfold cellStepAllowed
  simp

theorem cellStepAllowed_up_64 (fromNswe exitBit : Nat) :
    cellStepAllowed fromNswe 15 exitBit 0 64 = true ↔ hasExitBit fromNswe exitBit = true := by
  unfold cellStepAllowed
  simp

theorem seeOverClear_iff (curZ refZ : Int) : seeOverClear curZ refZ = true ↔ curZ - refZ ≤ 64 := by
  unfold seeOverClear
  simp

theorem seeOverClear_64 : seeOverClear 64 0 = true := by decide

theorem seeOverClear_65 : seeOverClear 65 0 = false := by decide

theorem verticalHeuristic_multiple_of_16 (cz endZ : Int) :
    ∃ k : Nat, verticalHeuristic cz endZ = k * 16 := by
  exact ⟨(Int.natAbs (endZ - cz) + 63) / 64, rfl⟩

theorem verticalHeuristic_symmetric (a b : Int) :
    verticalHeuristic a b = verticalHeuristic b a := by
  unfold verticalHeuristic
  have h : Int.natAbs (b - a) = Int.natAbs (a - b) := by
    rw [Int.natAbs_eq_natAbs_iff]
    right
    omega
  rw [h]

theorem verticalHeuristic_known :
    verticalHeuristic 0 0 = 0 ∧ verticalHeuristic 0 1 = 16 ∧
      verticalHeuristic 0 64 = 16 ∧ verticalHeuristic 0 65 = 32 := by
  decide

/-! ### Zones -/

theorem zoneContainsZ_underground_unknown_z :
    zoneContainsZ true false 0 (-1) 1 = false := by decide

theorem zoneContainsZ_outside_z :
    zoneContainsZ false true 5 0 4 = false := by decide

theorem zoneContainsZ_inside :
    zoneContainsZ false true 0 0 4 = true := by decide

theorem zoneContainsZ_non_underground_unknown_z :
    zoneContainsZ false false 999 0 4 = true := by decide

theorem zoneContainsZ_underground_known_z_inside :
    zoneContainsZ true true 2 0 4 = true := by decide

theorem giranArena_corner_inside : aabbContains 72496 142272 (-3800) giranArena = true := by decide

theorem giranArena_upper_corner_inside : aabbContains 73472 143248 (-3600) giranArena = true := by decide

theorem giranArena_outside_x : aabbContains 73473 142400 (-3700) giranArena = false := by decide

theorem giranArena_outside_z : aabbContains 73000 142400 (-3599) giranArena = false := by decide

theorem giranArena_restart_value : giranArenaRestart = (73890, 142656, -3778) := rfl

theorem giranArena_npc_value : giranArenaNpc = (73579, 142709, -3768) := rfl

theorem waterContains_npoly_upper_edge_excluded :
    waterContains false 20 20 0 { minX := 0, maxX := 20, minY := 0, maxY := 20, minZ := -10, maxZ := 10 } = false := by decide

theorem waterContains_cuboid_upper_edge_included :
    waterContains true 20 20 0 { minX := 0, maxX := 20, minY := 0, maxY := 20, minZ := -10, maxZ := 10 } = true := by decide

theorem waterContains_z_bounds :
    waterContains true 10 10 10 { minX := 0, maxX := 20, minY := 0, maxY := 20, minZ := -10, maxZ := 10 } = true ∧
      waterContains true 10 10 11 { minX := 0, maxX := 20, minY := 0, maxY := 20, minZ := -10, maxZ := 10 } = false := by decide

theorem peaceAttackRefused_iff (a b : Bool) :
    peaceAttackRefused a b = true ↔ a = true ∨ b = true := by
  cases a <;> cases b <;> decide

theorem peaceRefusalText_eq : peaceRefusalText = "You cannot attack players in a peace zone." := rfl

theorem siegeSide_owner_defender :
    siegeSide 1 1 1 false false false true = some .defender := by decide

theorem siegeSide_attacker_reg :
    siegeSide 1 2 1 true false false true = some .attacker := by decide

theorem siegeSide_nonparticipant_none :
    siegeSide 1 2 1 false false false true = none := by decide

theorem siegeSide_defender_registration_idle :
    siegeSide 1 2 2 false true false false = some .defender := by decide

theorem siegeSide_defender_registration_original_owner :
    siegeSide 1 2 1 false true false true = some .defender := by decide

theorem siegeSide_defender_registration_other_owner :
    siegeSide 1 2 2 false true false true = some .attacker := by decide

/-! ### Aggro, grace, guards and festival -/

theorem aggroRangePass_z_400 :
    aggroRangePass false false false false false false 500 0 400 = true := by decide

theorem aggroRangePass_z_401 :
    aggroRangePass false false false false false false 500 0 401 = false := by decide

theorem aggroRangePass_range_boundary :
    aggroRangePass false false false false false false 500 250000 0 = true ∧
      aggroRangePass false false false false false false 500 250001 0 = false := by decide

theorem aggroRangePass_silent_normal_false :
    aggroRangePass false false false false true false 500 0 0 = false := by decide

theorem aggroRangePass_silent_guard_outside_250_skipped :
    aggroRangePass true false false false true false 1000 62501 0 = false := by decide

theorem aggroRangePass_silent_guard_inside_250_seen :
    aggroRangePass true false false false true false 1000 62500 0 = true := by decide

theorem aggroRangePass_festival_nonmember_false :
    aggroRangePass false true false false false false 500 0 0 = false := by decide

theorem aggroRangePass_festival_swarm_1200 :
    aggroRangePass false true true true false false 500 1440000 0 = true ∧
      aggroRangePass false true true true false false 500 1440001 0 = false := by decide

theorem aggroRangePass_raid_boss_sees_silent :
    aggroRangePass false false false false true true 500 0 0 = true := by decide

theorem aggroEngages_requires_los :
    aggroEngages true false false false true false false false false false false false 500 0 0 = false := by decide

theorem aggroEngages_false_of_town_guard :
    aggroEngages true true false false true true false false false false false false 500 0 0 = false := by decide

theorem aggroEngages_false_of_ineligible :
    aggroEngages true false false false false true false false false false false false 500 0 0 = false := by decide

theorem aggroEngages_false_of_dead :
    aggroEngages true false true false true true false false false false false false 500 0 0 = false := by decide

theorem aggroEngages_false_of_combat :
    aggroEngages true false false true true true false false false false false false 500 0 0 = false := by decide

theorem spawnGrace_9999 : spawnGraceEligible 0 9999 = false := by decide

theorem spawnGrace_10000 : spawnGraceEligible 0 10000 = true := by decide

theorem townGuard_range_boundary :
    townGuardEngages true false true true false true 1000000 = true ∧
      townGuardEngages true false true true false true 1000001 = false := by decide

theorem townGuard_requires_karma :
    townGuardEngages true false false true false true 0 = false := by decide

theorem townGuard_requires_los :
    townGuardEngages true false true true false false 0 = false := by decide

theorem townGuard_excludes_siege_guard :
    townGuardEngages true true true true false true 0 = false := by decide

/-! ### Spawn and respawn -/

theorem periodActive_always (m : DayMode) : periodActive .always m = true := by
  cases m <;> rfl

theorem periodActive_day_night : periodActive .day .night = false := by decide

theorem periodActive_night_day : periodActive .night .day = false := by decide

theorem periodActive_night_night : periodActive .night .night = true := by decide

theorem corpseDecay_sweepable_ge_30000 (templateMs : Nat) :
    30000 ≤ corpseDecayMs true templateMs := by
  unfold corpseDecayMs
  simp only [if_true]
  exact Nat.le_max_right templateMs 30000

theorem corpseDecay_known :
    corpseDecayMs true 0 = 30000 ∧ corpseDecayMs true 500 = 30000 ∧
      corpseDecayMs true 30000 = 30000 ∧ corpseDecayMs true 60000 = 60000 ∧
      corpseDecayMs false 7000 = 7000 := by decide

theorem respawnApplies_zero : respawnApplies 0 = false := by decide

theorem respawnApplies_positive : respawnApplies 1 = true := by decide

theorem orfenBucket_known :
    orfenBucket 0 = 0 ∧ orfenBucket 39 = 0 ∧ orfenBucket 40 = 1 ∧
      orfenBucket 69 = 1 ∧ orfenBucket 70 = 2 ∧ orfenBucket 99 = 2 := by decide

theorem grandBossDelay_known :
    grandBossDelayMs 36 17 0 = 68400000 ∧
      grandBossDelayMs 36 17 34 = 190800000 ∧
      grandBossDelayMs 60 23 0 = 133200000 ∧
      grandBossDelayMs 48 20 0 = 100800000 := by decide

theorem grandBossDelay_hour_bounds (base bias bucket : Nat) (hbias : bias ≤ base) (hbucket : bucket ≤ 2 * bias) :
    (base - bias) * 3600000 ≤ grandBossDelayMs base bias bucket ∧
      grandBossDelayMs base bias bucket ≤ (base + bias) * 3600000 := by
  unfold grandBossDelayMs
  have h1 : base - bias ≤ base - bias + bucket := Nat.le_add_right _ _
  have h2 : base - bias + bucket ≤ base + bias := by omega
  constructor
  · exact Nat.mul_le_mul_right 3600000 h1
  · exact Nat.mul_le_mul_right 3600000 h2

theorem dayNightRevision_increments (rev : Nat) : dayNightRevision rev true = rev + 1 := rfl

theorem dayNightRevision_unchanged (rev : Nat) : dayNightRevision rev false = rev := rfl

theorem sealManagedSpawn_known :
    sealManagedSpawn 10283 = true ∧ sealManagedSpawn 10286 = true ∧
      sealManagedSpawn 8092 = true ∧ sealManagedSpawn 8126 = true ∧
      sealManagedSpawn 12001 = false := by decide

/-! ### Restart destinations, arena death and escape/recall -/

theorem restartAvailable_town (s h c q : Bool) : restartAvailable .town s h c q = true := rfl

theorem restartAvailable_clanhall_siege_false :
    restartAvailable .clanHall true true true true = false := by decide

theorem restartAvailable_castle : restartAvailable .castle false false true false = true := by decide

theorem restartAvailable_hq : restartAvailable .headquarters false false false true = true := by decide

theorem restartPriority_arena_first : restartPriority true true true true true = 0 := rfl

theorem restartPriority_hall_before_castle : restartPriority false true true true true = 1 := rfl

theorem restartPriority_town_last : restartPriority false false false false false = 5 := rfl

theorem dieRestartFlags_siege : dieRestartFlags true true true true = (false, true, true) := rfl

theorem dieRestartFlags_outside : dieRestartFlags false true true true = (true, true, true) := rfl

theorem restartRecoveryIsClanHall_arena_false :
    restartRecoveryIsClanHall true true = false := by decide

theorem escapeRecallAllowed_karma0 (a b c d : Bool) : escapeRecallAllowed 0 a b c d = true := rfl

theorem escapeRecallAllowed_chaotic_floran_walk :
    escapeRecallAllowed 240 true true true true = true := by decide

theorem escapeRecallAllowed_chaotic_nonfloran_false :
    escapeRecallAllowed 240 false true true true = false := by decide

/-! ### NPC AI boundaries -/

theorem skillChancePct_known :
    skillChancePct .hardControl true .fighter .fighter = 10 ∧
      skillChancePct .hardControl false .fighter .fighter = 7 ∧
      skillChancePct .sleep true .fighter .fighter = 1 ∧
      skillChancePct .root true .fighter .fighter = 8 ∧
      skillChancePct .mute true .fighter .mage = 8 ∧
      skillChancePct .mute true .fighter .fighter = 3 ∧
      skillChancePct .debuff true .fighter .mage = 6 ∧
      skillChancePct .debuff false .fighter .fighter = 5 ∧
      skillChancePct .debuff true .mage .fighter = 7 ∧
      skillChancePct .damage true .mage .fighter = 35 ∧
      skillChancePct .damage false .mage .fighter = 25 ∧
      skillChancePct .damage true .balanced .fighter = 12 ∧
      skillChancePct .damage false .balanced .mage = 2 ∧
      skillChancePct .damage true .archer .fighter = 12 ∧
      skillChancePct .damage false .archer .fighter = 3 ∧
      skillChancePct .damage false .fighter .mage = 1 ∧
      skillChancePct .damage false .fighter .fighter = 3 := by decide

theorem aiTypeFor_explicit : aiTypeFor (some .archer) false 0 = .archer := rfl

theorem aiTypeFor_caster : aiTypeFor none true 0 = .mage := rfl

theorem aiTypeFor_archer : aiTypeFor none false 200 = .archer := rfl

theorem aiTypeFor_fighter : aiTypeFor none false 199 = .fighter := rfl

theorem reuseMs_min (reuse : Nat) : 1000 ≤ reuseMs reuse := by
  unfold reuseMs
  exact Nat.le_max_left 1000 reuse

theorem outOfReachForget_boundary :
    outOfReachForget 1499 = false ∧ outOfReachForget 1500 = true := by decide

theorem combatTimeout_boundary :
    combatTimeout 119999 = false ∧ combatTimeout 120000 = true := by decide

theorem targetInAttackRange_boundary :
    targetInAttackRange 101 100 = true ∧ targetInAttackRange 102 100 = false := by decide

theorem awayFromHomeFixed_boundary :
    awayFromHomeFixed 400 = false ∧ awayFromHomeFixed 401 = true := by decide

theorem awayFromHomeTerritory_boundary :
    awayFromHomeTerritory 301 true true = true ∧
      awayFromHomeTerritory 300 true false = false ∧
      awayFromHomeTerritory 0 false true = true ∧
      awayFromHomeTerritory 0 false false = false := by decide

theorem impairmentSuspendsLoop_known :
    impairmentSuspendsLoop true false false false = true ∧
      impairmentSuspendsLoop false false false false = false ∧
      impairmentSuspendsLoop false false false true = true := by decide

theorem rootStopsTravelOnly_known : rootStopsTravelOnly true = true ∧ rootStopsTravelOnly false = false := by decide

theorem physicalMuteBlocksAi_false : physicalMuteBlocksAi = false := rfl

end C4Spec.Proofs.WorldRules
