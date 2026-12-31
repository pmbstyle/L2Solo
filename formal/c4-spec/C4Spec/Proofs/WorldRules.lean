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

theorem giranArena_corner_inside :
    aabbContains 72493 142263 (-3850) giranArena = true ∧
      giranArenaContains 72494 142264 (-3850) = true := by decide

theorem giranArena_upper_corner_inside :
    aabbContains 73493 143261 (-3350) giranArena = true ∧
      giranArenaContains 73492 143260 (-3350) = true := by decide

theorem giranArena_outside_x :
    aabbContains 73494 142400 (-3700) giranArena = false ∧
      giranArenaContains 73494 142400 (-3700) = false ∧
      giranArenaContains 72493 143261 (-3700) = false := by decide

theorem giranArena_outside_z : aabbContains 73000 142400 (-3349) giranArena = false := by decide

theorem giranArena_below_z : aabbContains 73000 142400 (-3851) giranArena = false := by decide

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

theorem spawnAggroDelayMs_bounds (roll : Nat) :
    3000 ≤ spawnAggroDelayMs roll ∧ spawnAggroDelayMs roll ≤ 7000 := by
  unfold spawnAggroDelayMs
  omega

theorem spawnGrace_min_2999 : spawnGraceEligible 0 2999 0 = false := by decide

theorem spawnGrace_min_3000 : spawnGraceEligible 0 3000 0 = true := by decide

theorem spawnGrace_max_6999 : spawnGraceEligible 0 6999 4 = false := by decide

theorem spawnGrace_max_7000 : spawnGraceEligible 0 7000 4 = true := by decide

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

/-! ### Depth-round general predicate and boundary specs -/

theorem rat_floor_eq_of_bounds_w {q : Rat} {k : Int}
    (hlo : (k : Rat) ≤ q) (hhi : q < ((k + 1 : Int) : Rat)) : Rat.floor q = k := by
  have h1 := Rat.le_floor_iff.mpr hlo
  have h2 := Rat.floor_lt_iff.mpr hhi
  omega

theorem peaceRefusalPacket_none_iff (a t : Bool) :
    peaceRefusalPacket a t = none ↔ peaceAttackRefused a t = false := by
  unfold peaceRefusalPacket
  by_cases h : peaceAttackRefused a t = true
  · simp [h]
  · have hf : peaceAttackRefused a t = false := by
      cases hv : peaceAttackRefused a t with
      | false => rfl
      | true => exact absurd hv h
    simp [hf]

theorem peaceRefusalPacket_some (a t : Bool) (h : peaceAttackRefused a t = true) :
    peaceRefusalPacket a t = some { sayKind := 0, text := peaceRefusalText } := by
  unfold peaceRefusalPacket
  simp [h]

theorem peaceRefusalPacket_known :
    peaceRefusalPacket false false = none ∧
      peaceRefusalPacket true false = some { sayKind := 0, text := "You cannot attack players in a peace zone." } ∧
      peaceRefusalPacket false true = some { sayKind := 0, text := "You cannot attack players in a peace zone." } ∧
      peaceRefusalPacket true true = some { sayKind := 0, text := "You cannot attack players in a peace zone." } := by
  unfold peaceRefusalPacket peaceAttackRefused peaceRefusalText
  decide

theorem spawnGraceEligible_iff (spawnAt now roll : Nat) :
    spawnGraceEligible spawnAt now roll = true ↔ spawnAt + spawnAggroDelayMs roll ≤ now := by
  unfold spawnGraceEligible spawnGraceEligibleWithDelay
  simp

theorem spawnGraceEligible_boot :
    spawnGraceEligible 0 2999 0 = false ∧
      spawnGraceEligible 0 3000 0 = true ∧
      spawnGraceEligible 0 6999 4 = false ∧
      spawnGraceEligible 0 7000 4 = true := by
  decide

theorem spawnGraceEligible_never_before_min (spawnAt now roll : Nat)
    (h : now < spawnAt + 3000) : spawnGraceEligible spawnAt now roll = false := by
  unfold spawnGraceEligible spawnGraceEligibleWithDelay spawnAggroDelayMs
  simp only [decide_eq_false_iff_not]
  omega

theorem spawnGraceEligible_always_after_max (spawnAt now roll : Nat)
    (h : spawnAt + 7000 ≤ now) : spawnGraceEligible spawnAt now roll = true := by
  unfold spawnGraceEligible spawnGraceEligibleWithDelay spawnAggroDelayMs
  simp only [decide_eq_true_eq]
  omega

theorem rangeAllowsNormal_iff (h dz range : Int) :
    rangeAllowsNormal h dz range = true ↔ h ≤ range * range ∧ -400 ≤ dz ∧ dz ≤ 400 := by
  unfold rangeAllowsNormal
  simp

theorem rangeAllowsSiegeGuard_iff (h dz range : Int) :
    rangeAllowsSiegeGuard h dz range = true ↔ h + dz * dz ≤ range * range := by
  unfold rangeAllowsSiegeGuard
  simp

theorem silentAllows_iff (silent raidBoss siegeGuard : Bool) (h : Int) :
    silentAllows silent raidBoss siegeGuard h = true ↔
      silent = false ∨ raidBoss = true ∨ (siegeGuard = true ∧ h ≤ 250 * 250) := by
  unfold silentAllows
  simp only [Bool.or_eq_true, Bool.not_eq_true', Bool.and_eq_true, decide_eq_true_eq]
  grind

theorem effectiveAggroRange_eq (fa fs : Bool) (base : Int) :
    effectiveAggroRange fa fs base = (if (fa && fs) = true then 1200 else base) := rfl

theorem effectiveAggroRange_festival (base : Int) :
    effectiveAggroRange true true base = 1200 := rfl

theorem effectiveAggroRange_member (fa fm fs : Bool) (base h dz : Int) (hfa : fa = true) (hfm : fm = true)
    (hfs : fs = true) (si rb : Bool) :
    aggroRangePass false true true true si rb base h dz = true ↔
      h ≤ 1200 * 1200 ∧ -400 ≤ dz ∧ dz ≤ 400 ∧ (si = false ∨ rb = true) := by
  unfold aggroRangePass rangeAllowsNormal silentAllows
  simp only [Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq,
    Bool.true_and, Bool.false_or, Bool.true_or, Bool.and_true, Bool.not_true]
  grind

theorem aggroRangePass_member_gate (sg fs si rb : Bool) (base h dz : Int) :
    aggroRangePass sg true false fs si rb base h dz = false := by
  unfold aggroRangePass
  simp

theorem aggroEngages_iff (hostile townGuard dead inCombat eligible los sg fa fm fs si rb : Bool)
    (base h dz : Int) :
    aggroEngages hostile townGuard dead inCombat eligible los sg fa fm fs si rb base h dz = true ↔
      hostile = true ∧ townGuard = false ∧ dead = false ∧ inCombat = false ∧ eligible = true ∧
        aggroRangePass sg fa fm fs si rb base h dz = true ∧ los = true := by
  unfold aggroEngages
  simp only [Bool.and_eq_true, Bool.not_eq_true']
  grind

theorem aggroEngagesAt_iff (eligibleAt now : Nat) (hostile townGuard dead inCombat : Bool)
    (sg fa fm fs si rb : Bool) (base h dz : Int) (los : Bool) :
    aggroEngagesAt eligibleAt now hostile townGuard dead inCombat sg fa fm fs si rb base h dz los = true ↔
      eligibleAt ≤ now ∧
        aggroEngages hostile townGuard dead inCombat true los sg fa fm fs si rb base h dz = true := by
  unfold aggroEngagesAt
  by_cases h : eligibleAt ≤ now
  · have hd : decide (eligibleAt ≤ now) = true := decide_eq_true h
    rw [hd, aggroEngages_iff]
    simp [h]
  · have hd : decide (eligibleAt ≤ now) = false := decide_eq_false h
    rw [hd, aggroEngages_iff]
    simp [h]

theorem guardNameNested_iff (city : Option GuardCity) (role : Option GuardRole) :
    guardNameNested city role = true ↔
      role = some .guard ∨ (∃ c r, city = some c ∧ role = some r) := by
  cases city with
  | none =>
    cases role with
    | none => simp [guardNameNested]
    | some r => cases r <;> simp [guardNameNested]
  | some c =>
    cases role with
    | none => simp [guardNameNested]
    | some r =>
      constructor
      · intro _; exact Or.inr ⟨c, r, rfl, rfl⟩
      · intro _; rfl

theorem isTownGuardModel_iff (kg : Bool) (city : Option GuardCity) (role : Option GuardRole) (sg : Bool) :
    isTownGuardModel kg city role sg = true ↔
      sg = false ∧ (kg = true ∨ guardNameNested city role = true) := by
  unfold isTownGuardModel
  simp only [Bool.and_eq_true, Bool.not_eq_true', Bool.or_eq_true]

theorem townGuardEngages_iff (itg sg k a ic los : Bool) (d : Int) :
    townGuardEngages itg sg k a ic los d = true ↔
      itg = true ∧ sg = false ∧ k = true ∧ a = true ∧ ic = false ∧ los = true ∧ d ≤ 1000 * 1000 := by
  unfold townGuardEngages
  simp only [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem townGuardCanEngage_iff (kg : Bool) (city : Option GuardCity) (role : Option GuardRole)
    (sg k a ic los : Bool) (d : Int) :
    townGuardCanEngage kg city role sg k a ic los d = true ↔
      sg = false ∧ (kg = true ∨ guardNameNested city role = true) ∧
        k = true ∧ a = true ∧ ic = false ∧ los = true ∧ d ≤ 1000 * 1000 := by
  unfold townGuardCanEngage
  rw [townGuardEngages_iff, isTownGuardModel_iff]
  grind

theorem isTownGuardModel_known :
    isTownGuardModel false (some .giran) (some .guard) false = true ∧
      isTownGuardModel false none (some .guard) false = true ∧
      isTownGuardModel false none (some .knight) false = false ∧
      isTownGuardModel true none none false = true ∧
      isTownGuardModel true none none true = false ∧
      isTownGuardModel false (some .giran) (some .guard) true = false := by
  decide

theorem townGuardCanEngage_known :
    townGuardCanEngage false (some .giran) (some .guard) false true true false true 1000000 = true ∧
      townGuardCanEngage false (some .giran) (some .guard) false true true false true 1000001 = false ∧
      townGuardCanEngage false (some .giran) (some .guard) true true true false true 0 = false ∧
      townGuardCanEngage false none (some .guard) false false true false true 0 = false := by
  decide

theorem orfenBucketRoll_partition (roll : Rat) :
    (orfenBucketRoll roll = 0 ↔ roll < 2 / 5) ∧
      (orfenBucketRoll roll = 1 ↔ 2 / 5 ≤ roll ∧ roll < 7 / 10) ∧
      (orfenBucketRoll roll = 2 ↔ 7 / 10 ≤ roll) := by
  unfold orfenBucketRoll
  by_cases h1 : roll < 2 / 5
  · have h4 : ¬ (7 / 10 : Rat) ≤ roll := by grind
    have h3 : ¬ (2 / 5 : Rat) ≤ roll := by grind
    have h2 : ¬ ((2 / 5 : Rat) ≤ roll ∧ roll < 7 / 10) := by grind
    simp [h1, h2, h3, h4]
  · have hge : (2 / 5 : Rat) ≤ roll := by grind
    by_cases h2 : roll < 7 / 10
    · have hlt : ¬ (7 / 10 : Rat) ≤ roll := by grind
      simp [h1, h2, hge, hlt]
    · have hge2 : (7 / 10 : Rat) ≤ roll := by grind
      simp [h1, h2, hge, hge2]

theorem orfenBucketRoll_known :
    orfenBucketRoll 0 = 0 ∧ orfenBucketRoll (39 / 100) = 0 ∧
      orfenBucketRoll (2 / 5) = 1 ∧ orfenBucketRoll (69 / 100) = 1 ∧
      orfenBucketRoll (7 / 10) = 2 ∧ orfenBucketRoll (99 / 100) = 2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact (orfenBucketRoll_partition 0).1.mpr (by grind)
  · exact (orfenBucketRoll_partition (39 / 100)).1.mpr (by grind)
  · exact (orfenBucketRoll_partition (2 / 5)).2.1.mpr ⟨by grind, by grind⟩
  · exact (orfenBucketRoll_partition (69 / 100)).2.1.mpr ⟨by grind, by grind⟩
  · exact (orfenBucketRoll_partition (7 / 10)).2.2.mpr (by grind)
  · exact (orfenBucketRoll_partition (99 / 100)).2.2.mpr (by grind)

theorem orfenCoords_piecewise (roll : Rat) (c0 c1 c2 : Int × Int × Int) :
    orfenCoords roll c0 c1 c2 =
      (if roll < 2 / 5 then c0 else if roll < 7 / 10 then c1 else c2) := rfl

theorem orfenCoords_known (c0 c1 c2 : Int × Int × Int) :
    orfenCoords 0 c0 c1 c2 = c0 ∧ orfenCoords (39 / 100) c0 c1 c2 = c0 ∧
      orfenCoords (2 / 5) c0 c1 c2 = c1 ∧ orfenCoords (69 / 100) c0 c1 c2 = c1 ∧
      orfenCoords (7 / 10) c0 c1 c2 = c2 ∧ orfenCoords (99 / 100) c0 c1 c2 = c2 := by
  unfold orfenCoords
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [if_pos (by grind : (0 : Rat) < 2 / 5)]
  · rw [if_pos (by grind : ((39 : Rat) / 100) < 2 / 5)]
  · rw [if_neg (by grind : ¬ ((2 : Rat) / 5) < 2 / 5), if_pos (by grind : ((2 : Rat) / 5) < 7 / 10)]
  · rw [if_neg (by grind : ¬ ((69 : Rat) / 100) < 2 / 5), if_pos (by grind : ((69 : Rat) / 100) < 7 / 10)]
  · rw [if_neg (by grind : ¬ ((7 : Rat) / 10) < 2 / 5), if_neg (by grind : ¬ ((7 : Rat) / 10) < 7 / 10)]
  · rw [if_neg (by grind : ¬ ((99 : Rat) / 100) < 2 / 5), if_neg (by grind : ¬ ((99 : Rat) / 100) < 7 / 10)]

theorem repeatCoords_length (total : Nat) (coords : List (Int × Int × Int)) :
    (repeatCoords total coords).length = coords.length * total := by
  induction coords with
  | nil => simp [repeatCoords]
  | cons c rest ih =>
    simp [repeatCoords, List.length_append, List.length_replicate, ih, Nat.add_mul,
      Nat.add_comm, Nat.add_left_comm, Nat.add_assoc]

theorem repeatCoords_mem (total : Nat) (coords : List (Int × Int × Int)) (c : Int × Int × Int) :
    c ∈ repeatCoords total coords ↔ total ≠ 0 ∧ c ∈ coords := by
  induction coords with
  | nil => simp [repeatCoords]
  | cons x rest ih =>
    simp only [repeatCoords, List.mem_append, List.mem_replicate, List.mem_cons, ih]
    constructor
    · rintro (⟨hn, hcx⟩ | ⟨hpos, hrest⟩)
      · exact ⟨hn, Or.inl hcx⟩
      · exact ⟨hpos, Or.inr hrest⟩
    · rintro ⟨hpos, rfl | hrest⟩
      · exact Or.inl ⟨hpos, rfl⟩
      · exact Or.inr ⟨hpos, hrest⟩

theorem spawnZ_hasGeo (geoZ maxZ : Int) : spawnZ true geoZ maxZ = geoZ := rfl

theorem spawnZ_noGeo (geoZ maxZ : Int) : spawnZ false geoZ maxZ = maxZ := rfl

theorem spawnHead_random_of (isMonster : Bool) (head randomHead : Nat)
    (h : isMonster = true ∧ head = 0) : spawnHead isMonster head randomHead = randomHead := by
  unfold spawnHead
  have hb : (isMonster && (head == 0)) = true := by simp [h.1, h.2]
  simp [hb]

theorem spawnHead_configured_of (isMonster : Bool) (head randomHead : Nat)
    (h : ¬ (isMonster = true ∧ head = 0)) : spawnHead isMonster head randomHead = head := by
  unfold spawnHead
  have hb : (isMonster && (head == 0)) = false := by
    cases hm : isMonster with
    | false => simp
    | true =>
      have hh : head ≠ 0 := by intro h0; exact h ⟨hm, h0⟩
      have hbeq : (head == 0) = false := by
        cases hbe : (head == 0) with
        | false => rfl
        | true => exact absurd (beq_iff_eq.mp hbe) hh
      simp [hm, hbeq]
  simp [hb]

theorem spawnHead_range {isMonster : Bool} {head randomHead : Nat} (hh : head < 65536)
    (hr : randomHead < 65536) : spawnHead isMonster head randomHead < 65536 := by
  unfold spawnHead
  by_cases h : (isMonster && (head == 0)) = true
  · rw [if_pos h]; exact hr
  · rw [if_neg h]; exact hh

theorem respawnDelayMs_def (respawn bias : Nat) (roll : Rat) :
    respawnDelayMs respawn bias roll =
      Rat.floor (((respawn : Rat) - (bias : Rat) + roll * (bias : Rat) * 2) * 1000 + 1 / 2) := rfl

theorem grandBossRollDelayMs_def (base bias : Nat) (roll : Rat) :
    grandBossRollDelayMs base bias roll =
      (base - bias + (Rat.floor (roll * ((2 * bias + 1 : Nat) : Rat))).toNat) * 3600000 := rfl

theorem gameMinuteAt_lt (t : Nat) : gameMinuteAt t < 1440 := by
  unfold gameMinuteAt
  exact Nat.mod_lt _ (by decide)

theorem gameMinuteAt_known :
    gameMinuteAt 0 = 0 ∧ gameMinuteAt 9 = 0 ∧ gameMinuteAt 10 = 1 ∧
      gameMinuteAt 14399 = 1439 ∧ gameMinuteAt 14400 = 0 ∧ gameMinuteAt 14410 = 1 := by
  decide

theorem isGameNight_iff (m : Nat) : isGameNight m = true ↔ m < 360 := by
  unfold isGameNight
  simp

theorem isGameNight_boundary :
    isGameNight 359 = true ∧ isGameNight 360 = false ∧ isGameNight 1439 = false := by
  decide

theorem periodActive_iff (p : SpawnPeriod) (m : DayMode) :
    periodActive p m = true ↔
      p = .always ∨ (p = .day ∧ m = .day) ∨ (p = .night ∧ m = .night) := by
  cases p <;> cases m <;> decide

theorem dayNightRevision_iff (r : Nat) (c : Bool) :
    dayNightRevision r c = (if c = true then r + 1 else r) := by
  unfold dayNightRevision
  by_cases h : c = true
  · simp [h]
  · have h' : c = false := by cases c <;> simp_all
    simp [h']

theorem corpseDecayMs_sweepable_iff (templateMs : Nat) :
    corpseDecayMs true templateMs = max templateMs 30000 := rfl

theorem corpseDecayMs_not_sweepable (templateMs : Nat) :
    corpseDecayMs false templateMs = templateMs := rfl

theorem corpseDiscard_iff (failures : Nat) : corpseDiscard failures = true ↔ 3 ≤ failures := by
  unfold corpseDiscard corpseDiscardAfterFailures
  simp

theorem corpseDiscard_known :
    corpseDiscard 0 = false ∧ corpseDiscard 2 = false ∧ corpseDiscard 3 = true ∧
      corpseDiscard 4 = true := by
  decide

theorem respawnApplies_iff (r : Nat) : respawnApplies r = true ↔ 0 < r := by
  unfold respawnApplies
  simp

theorem sealManagedSpawn_iff (selfId : Nat) :
    sealManagedSpawn selfId = true ↔
      selfId = 10283 ∨ selfId = 10286 ∨ selfId = 8092 ∨ selfId = 8126 := by
  unfold sealManagedSpawn
  simp [beq_iff_eq]
  grind

theorem sealManagedSpawnList_mem (id : Nat) :
    id ∈ sealManagedSpawnList ↔
      id = 10283 ∨ id = 10286 ∨ id = 8092 ∨ id = 8126 := by
  simp [sealManagedSpawnList]

theorem restartOutcome_loc0 (siegeActive hall castle hq arenaDeath siegeTown : Bool) :
    restartOutcome 0 siegeActive hall castle hq arenaDeath siegeTown =
      { failed := false,
        destination := (if arenaDeath then .arenaDeath else if siegeTown then .siegeTown else .town),
        recoveryReason := "restart_to_town",
        followCompanions := true } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc1_hall (castle hq arenaDeath siegeTown : Bool) :
    restartOutcome 1 false true castle hq arenaDeath siegeTown =
      { failed := false,
        destination := (if arenaDeath then .arenaDeath else .clanHall),
        recoveryReason := (if arenaDeath = false then "restart_to_clan_hall" else "restart_to_town"),
        followCompanions := true } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc1_fail_siege (hall castle hq arenaDeath siegeTown : Bool) :
    restartOutcome 1 true hall castle hq arenaDeath siegeTown =
      { failed := true, destination := .failed, recoveryReason := "", followCompanions := false } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc1_fail_no_hall (castle hq arenaDeath siegeTown : Bool) :
    restartOutcome 1 false false castle hq arenaDeath siegeTown =
      { failed := true, destination := .failed, recoveryReason := "", followCompanions := false } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc2_castle (siegeActive hall hq arenaDeath siegeTown : Bool) :
    restartOutcome 2 siegeActive hall true hq arenaDeath siegeTown =
      { failed := false,
        destination := (if arenaDeath then .arenaDeath else .castle),
        recoveryReason := "restart_to_town",
        followCompanions := false } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc2_fail (siegeActive hall hq arenaDeath siegeTown : Bool) :
    restartOutcome 2 siegeActive hall false hq arenaDeath siegeTown =
      { failed := true, destination := .failed, recoveryReason := "", followCompanions := false } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc3_hq (siegeActive hall castle arenaDeath siegeTown : Bool) :
    restartOutcome 3 siegeActive hall castle true arenaDeath siegeTown =
      { failed := false,
        destination := (if arenaDeath then .arenaDeath else .headquarters),
        recoveryReason := "restart_to_town",
        followCompanions := false } := by
  unfold restartOutcome
  simp

theorem restartOutcome_loc3_fail (siegeActive hall castle arenaDeath siegeTown : Bool) :
    restartOutcome 3 siegeActive hall castle false arenaDeath siegeTown =
      { failed := true, destination := .failed, recoveryReason := "", followCompanions := false } := by
  unfold restartOutcome
  simp

theorem escapeClosesTowns_iff (k : Nat) : escapeClosesTowns k = true ↔ 0 < k := by
  unfold escapeClosesTowns
  simp

theorem escapeTownFor_iff (k : Nat) (town : String) :
    escapeTownFor k town = (if escapeClosesTowns k then "Floran Village" else town) := by
  unfold escapeTownFor
  by_cases h : escapeClosesTowns k = true <;> simp [h]

theorem recallMethodAllowed_known :
    recallMethodAllowed .walk = true ∧
      recallMethodAllowed (.meeting 1) = true ∧
      recallMethodAllowed (.meeting 0) = false ∧
      recallMethodAllowed .other = false := by
  decide

theorem escapeRecallAllowedMethod_iff (karma : Nat) (town : String) (feeZero noScroll : Bool)
    (method : RecallMethod) :
    escapeRecallAllowedMethod karma town feeZero noScroll method = true ↔
      ¬ 0 < karma ∨
        (town = "Floran Village" ∧ feeZero = true ∧ noScroll = true ∧
          recallMethodAllowed method = true) := by
  unfold escapeRecallAllowedMethod escapeClosesTowns
  by_cases hk : 0 < karma
  · have hd : decide (0 < karma) = true := decide_eq_true hk
    rw [hd]
    simp only [Bool.not_true, Bool.false_or, decide_eq_true_eq, Bool.and_eq_true]
    constructor
    · rintro ⟨⟨⟨ht, hf⟩, hn⟩, hm⟩
      exact Or.inr ⟨ht, hf, hn, hm⟩
    · rintro (h0 | ⟨ht, hf, hn, hm⟩)
      · exact absurd hk h0
      · exact ⟨⟨⟨ht, hf⟩, hn⟩, hm⟩
  · have hd : decide (0 < karma) = false := decide_eq_false hk
    rw [hd]
    simp [hk]

theorem aabbContains_iff (x y z : Int) (b : Aabb) :
    aabbContains x y z b = true ↔
      b.minX ≤ x ∧ x ≤ b.maxX ∧ b.minY ≤ y ∧ y ≤ b.maxY ∧ b.minZ ≤ z ∧ z ≤ b.maxZ := by
  unfold aabbContains
  simp

theorem aabbContains_giranArena_iff (x y z : Int) :
    aabbContains x y z giranArena = true ↔
      72493 ≤ x ∧ x ≤ 73493 ∧ 142263 ≤ y ∧ y ≤ 143261 ∧ -3850 ≤ z ∧ z ≤ -3350 := by
  unfold giranArena
  rw [aabbContains_iff]

theorem skillChancePct_bounds (c : SkillCategory) (amb : Bool) (a b : AiType) :
    0 < skillChancePct c amb a b ∧ skillChancePct c amb a b ≤ 100 := by
  cases c <;> cases amb <;> cases a <;> cases b <;> decide

theorem skillChancePct_values :
    skillChancePct .hardControl true .fighter .mage = 10 ∧
      skillChancePct .hardControl false .fighter .mage = 7 ∧
      skillChancePct .sleep true .mage .fighter = 1 ∧
      skillChancePct .root false .archer .archer = 8 ∧
      skillChancePct .mute true .fighter .mage = 8 ∧
      skillChancePct .mute true .fighter .balanced = 8 ∧
      skillChancePct .debuff true .fighter .mage = 6 ∧
      skillChancePct .debuff true .fighter .archer = 6 ∧
      skillChancePct .debuff true .fighter .fighter = 8 ∧
      skillChancePct .damage true .mage .fighter = 35 ∧
      skillChancePct .damage true .balanced .mage = 12 ∧
      skillChancePct .damage false .fighter .mage = 1 := by
  decide

theorem selectSkillPick_selfBuff_of (sb hc sl rt mt db dm : Bool) (h : sb = true) :
    selectSkillPick sb hc sl rt mt db dm = .selfBuff := by
  unfold selectSkillPick
  simp [h]

theorem selectSkillPick_none_iff (sb hc sl rt mt db dm : Bool) :
    selectSkillPick sb hc sl rt mt db dm = .none ↔
      sb = false ∧ hc = false ∧ sl = false ∧ rt = false ∧ mt = false ∧ db = false ∧ dm = false := by
  unfold selectSkillPick
  by_cases h1 : sb = true
  · simp [h1]
  · have h1' : sb = false := by cases sb <;> simp_all
    by_cases h2 : hc = true
    · simp [h1, h2]
    · have h2' : hc = false := by cases hc <;> simp_all
      by_cases h3 : sl = true
      · simp [h1, h2, h3]
      · have h3' : sl = false := by cases sl <;> simp_all
        by_cases h4 : rt = true
        · simp [h1, h2, h3, h4]
        · have h4' : rt = false := by cases rt <;> simp_all
          by_cases h5 : mt = true
          · simp [h1, h2, h3, h4, h5]
          · have h5' : mt = false := by cases mt <;> simp_all
            by_cases h6 : db = true
            · simp [h1, h2, h3, h4, h5, h6]
            · have h6' : db = false := by cases db <;> simp_all
              by_cases h7 : dm = true
              · simp [h1, h2, h3, h4, h5, h6, h7]
              · have h7' : dm = false := by cases dm <;> simp_all
                simp [h1', h2', h3', h4', h5', h6', h7']

theorem skillRollHits_iff (chance : Nat) (roll : Rat) :
    skillRollHits chance roll = true ↔ roll * 100 ≤ (chance : Rat) := by
  unfold skillRollHits
  simp

theorem skillRollHits_known :
    skillRollHits 0 0 = true ∧ skillRollHits 0 1 = false ∧
      skillRollHits 100 1 = true ∧ skillRollHits 50 (1 / 2) = true := by
  unfold skillRollHits
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [decide_eq_true_eq]; simp
  · rw [decide_eq_false_iff_not]; grind
  · rw [decide_eq_true_eq]; simp
  · rw [decide_eq_true_eq]; grind

theorem aiTypeFor_explicit_eq (t : AiType) (hasLong : Bool) (radius : Nat) :
    aiTypeFor (some t) hasLong radius = t := rfl

theorem aiTypeFor_none_mage_iff (hasLong : Bool) (radius : Nat) :
    aiTypeFor none hasLong radius = .mage ↔ hasLong = true := by
  unfold aiTypeFor
  by_cases h : hasLong = true
  · simp [h]
  · have h' : hasLong = false := by cases hasLong <;> simp_all
    by_cases h2 : 200 ≤ radius <;> simp [h', h2]

theorem reuseMs_ge (r : Nat) : 1000 ≤ reuseMs r := by
  unfold reuseMs
  exact Nat.le_max_left 1000 r

theorem outOfReachForget_iff (d : Nat) : outOfReachForget d = true ↔ 1500 ≤ d := by
  unfold outOfReachForget
  simp

theorem combatTimeout_iff (e : Nat) : combatTimeout e = true ↔ 120000 ≤ e := by
  unfold combatTimeout
  simp

theorem targetInAttackRange_iff (d r : Nat) :
    targetInAttackRange d r = true ↔ d ≤ r + 1 := by
  unfold targetInAttackRange
  simp

theorem awayFromHomeFixed_iff (d : Nat) : awayFromHomeFixed d = true ↔ 400 < d := by
  unfold awayFromHomeFixed
  simp

theorem awayFromHomeTerritory_iff (d : Nat) (insideFrom homeInside : Bool) :
    awayFromHomeTerritory d insideFrom homeInside = true ↔
      homeInside = true ∧ (300 < d ∨ insideFrom = false) := by
  unfold awayFromHomeTerritory
  simp only [Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq]
  grind

theorem wanderKinds_iff (isMonster : Bool) : wanderKinds isMonster = true ↔ isMonster = true := by
  unfold wanderKinds
  simp

theorem walkRollAdvances_iff {roll : Rat} (h0 : 0 ≤ roll) :
    walkRollAdvances roll = true ↔ roll < 1 / 30 := by
  unfold walkRollAdvances
  rw [decide_eq_true_eq]
  constructor
  · intro hf
    have hlt : roll * 30 < (Rat.floor (roll * 30) : Rat) + 1 := by
      have h := Rat.lt_floor_add_one (roll * 30)
      rw [Rat.intCast_add] at h
      simpa using h
    rw [hf] at hlt
    simp at hlt
    grind
  · intro hlt
    apply rat_floor_eq_of_bounds_w (k := 0)
    · have hm : 0 ≤ roll * 30 := Rat.mul_nonneg h0 (by decide)
      grind
    · grind

theorem impairmentSuspendsLoop_iff (stun sleep paralyze fear : Bool) :
    impairmentSuspendsLoop stun sleep paralyze fear = true ↔
      stun = true ∨ sleep = true ∨ paralyze = true ∨ fear = true := by
  unfold impairmentSuspendsLoop
  simp only [Bool.or_eq_true, or_assoc]

theorem rootStopsTravelOnly_iff (root : Bool) :
    rootStopsTravelOnly root = true ↔ root = true := by
  unfold rootStopsTravelOnly
  simp

theorem physicalMuteBlocksAi_eq : physicalMuteBlocksAi = false := rfl

theorem canMoveUnderControl_iff (stun sleep paralyze fear root : Bool) :
    canMoveUnderControl stun sleep paralyze fear root = true ↔
      stun = false ∧ sleep = false ∧ paralyze = false ∧ fear = false ∧ root = false := by
  unfold canMoveUnderControl impairmentSuspendsLoop
  simp only [Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true']
  grind

theorem canAttackUnderControl_iff (stun sleep paralyze fear : Bool) :
    canAttackUnderControl stun sleep paralyze fear = true ↔
      stun = false ∧ sleep = false ∧ paralyze = false ∧ fear = false := by
  unfold canAttackUnderControl impairmentSuspendsLoop
  simp only [Bool.not_eq_true', Bool.or_eq_true]
  grind

theorem silenceBlocksCast_iff (silenced physicalMute : Bool) :
    silenceBlocksCast silenced physicalMute = true ↔
      silenced = true ∧ physicalMute = false := by
  unfold silenceBlocksCast
  simp only [Bool.and_eq_true, Bool.not_eq_true']

theorem fakeDeadEndsFight_iff (fakeDead : Bool) :
    fakeDeadEndsFight fakeDead = true ↔ fakeDead = true := by
  unfold fakeDeadEndsFight
  simp

theorem wanderReturnTeleports_iff (unseen blocked : Bool) :
    wanderReturnTeleports unseen blocked = true ↔ unseen = true ∨ blocked = true := by
  unfold wanderReturnTeleports
  simp

end C4Spec.Proofs.WorldRules
