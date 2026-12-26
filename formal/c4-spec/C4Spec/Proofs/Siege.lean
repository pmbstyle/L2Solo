import C4Spec.Siege
import C4Spec.Clan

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
theorem hqPlacement_inactive : hqPlacementAllowed false true true true true false false true false = false := by decide
theorem hqPlacement_not_leader : hqPlacementAllowed true true false true true false false true false = false := by decide
theorem hqPlacement_level3 : hqPlacementAllowed true true true false true false false true false = false := by decide
theorem hqPlacement_not_in_hq_field : hqPlacementAllowed true true true true false false false true false = false := by decide
theorem hqPlacementAllowed_iff (active attacker attackerLeader leaderLevel4 inHqField inNoHqArea
    inCastleGrounds onDryGround existingHq : Bool) :
    hqPlacementAllowed active attacker attackerLeader leaderLevel4 inHqField inNoHqArea
      inCastleGrounds onDryGround existingHq = true ↔
      active = true ∧ attacker = true ∧ attackerLeader = true ∧ leaderLevel4 = true ∧
      inHqField = true ∧ inNoHqArea = false ∧ inCastleGrounds = false ∧
      onDryGround = true ∧ existingHq = false := by
  unfold hqPlacementAllowed
  simp [Bool.and_eq_true, and_assoc]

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

/-! ## Siege zones, structures, registration and capture proofs -/

theorem inBounds_iff (p : Point3) (b : Bounds3) :
    inBounds p b = true ↔ b.minX ≤ p.x ∧ p.x ≤ b.maxX ∧ b.minY ≤ p.y ∧
      p.y ≤ b.maxY ∧ b.minZ ≤ p.z ∧ p.z ≤ b.maxZ := by
  unfold inBounds
  constructor
  · intro h
    simp only [Bool.and_eq_true, decide_eq_true_eq] at h
    rcases h with ⟨⟨⟨⟨⟨h1, h2⟩, h3⟩, h4⟩, h5⟩, h6⟩
    exact ⟨h1, h2, h3, h4, h5, h6⟩
  · intro h
    rcases h with ⟨h1, h2, h3, h4, h5, h6⟩
    simp [h1, h2, h3, h4, h5, h6]

def unitBox : Bounds3 :=
  { minX := 0, minY := 0, minZ := 0, maxX := 100, maxY := 100, maxZ := 100 }

theorem inBounds_inside : inBounds { x := 50, y := 50, z := 50 } unitBox = true := by decide
theorem inBounds_min_edge : inBounds { x := 0, y := 0, z := 0 } unitBox = true := by decide
theorem inBounds_max_edge : inBounds { x := 100, y := 100, z := 100 } unitBox = true := by decide
theorem inBounds_out_x : inBounds { x := 101, y := 50, z := 50 } unitBox = false := by decide
theorem inBounds_out_z : inBounds { x := 50, y := 50, z := -1 } unitBox = false := by decide

def squareArea : ZoneArea :=
  { bounds := unitBox, points := [(0, 0), (100, 0), (100, 100), (0, 100)] }

theorem containsArea_no_points (p : Point3) (a : ZoneArea) (h : a.points = []) :
    containsArea p a = inBounds p a.bounds := by
  simp [containsArea, h]
theorem containsArea_requires_bounds (p : Point3) (a : ZoneArea)
    (h : containsArea p a = true) : inBounds p a.bounds = true := by
  unfold containsArea at h
  simp only [Bool.and_eq_true] at h
  exact h.1
theorem containsArea_polygon_inside :
    containsArea { x := 50, y := 50, z := 10 } squareArea = true := by decide
theorem containsArea_polygon_outside_bounds :
    containsArea { x := 150, y := 50, z := 10 } squareArea = false := by decide
theorem containsArea_polygon_outside_z :
    containsArea { x := 50, y := 50, z := 110 } squareArea = false := by decide

def areaA : ZoneArea := { bounds := { minX := 0, minY := 0, minZ := 0, maxX := 10, maxY := 10, maxZ := 10 }, points := [] }
def areaB : ZoneArea := { bounds := { minX := 20, minY := 20, minZ := 0, maxX := 30, maxY := 30, maxZ := 10 }, points := [] }

theorem containsZone_single (p : Point3) (a : ZoneArea) :
    containsZone p [a] = containsArea p a := by simp [containsZone]
theorem containsZone_union_first :
    containsZone { x := 5, y := 5, z := 5 } [areaA, areaB] = true := by decide
theorem containsZone_union_second :
    containsZone { x := 25, y := 25, z := 5 } [areaA, areaB] = true := by decide
theorem containsZone_union_outside :
    containsZone { x := 15, y := 15, z := 5 } [areaA, areaB] = false := by decide
theorem containsZone_iff (p : Point3) (areas : List ZoneArea) :
    containsZone p areas = true ↔ ∃ a ∈ areas, containsArea p a = true := by
  unfold containsZone
  rw [List.any_eq_true]

theorem cellX_100 : cellX 100 = 20 := by decide
theorem cellY_100 : cellY 100 = 18 := by decide
theorem cellX_neg1 : cellX (-1) = 19 := by decide
theorem cellX_neg32768 : cellX (-32768) = 19 := by decide
theorem cellX_neg32769 : cellX (-32769) = 18 := by decide
theorem cellX_min_cell : cellX (-655260) = 0 := by decide
theorem cellY_min_cell : cellY (-589724) = 0 := by decide
theorem cellX_196708 : cellX 196708 = 26 := by decide
theorem cellY_229476 : cellY 229476 = 25 := by decide
theorem cellX_819300 : cellX 819300 = 45 := by decide
theorem cellY_458852 : cellY 458852 = 32 := by decide

theorem territoryTable_length : territoryTable.length = 87 := by decide
theorem territoryTable_castles_in_range :
    territoryTable.all (fun row => 1 ≤ row.2.2 && row.2.2 ≤ 7) = true := by decide
theorem lookupTerritory_empty (rx ry : Int) : lookupTerritory [] rx ry = none := rfl
theorem lookupTerritory_some_mem (table : List (Int × Int × Nat)) (rx ry : Int) {c : Nat}
    (h : lookupTerritory table rx ry = some c) :
    ∃ row ∈ table, row.1 = rx ∧ row.2.1 = ry ∧ row.2.2 = c := by
  unfold lookupTerritory at h
  split at h
  · rename_i row hfind
    simp only [Option.some.injEq] at h
    subst h
    have hmem : row ∈ table := List.mem_of_find?_eq_some (p := fun r : Int × Int × Nat => r.1 == rx && r.2.1 == ry) hfind
    have hp : (row.1 == rx && row.2.1 == ry) = true := List.find?_some (p := fun r : Int × Int × Nat => r.1 == rx && r.2.1 == ry) hfind
    simp only [Bool.and_eq_true, beq_iff_eq] at hp
    exact ⟨row, hmem, hp.1, hp.2, rfl⟩
  · simp at h
theorem lookupTerritory_none_of_absent (table : List (Int × Int × Nat)) (rx ry : Int)
    (h : ∀ row ∈ table, ¬ (row.1 = rx ∧ row.2.1 = ry)) :
    lookupTerritory table rx ry = none := by
  unfold lookupTerritory
  cases hfind : table.find? (fun row => row.1 == rx && row.2.1 == ry) with
  | none => rfl
  | some row =>
    exfalso
    have hp : (row.1 == rx && row.2.1 == ry) = true :=
      List.find?_some (p := fun r : Int × Int × Nat => r.1 == rx && r.2.1 == ry) hfind
    simp only [Bool.and_eq_true, beq_iff_eq] at hp
    exact h row (List.mem_of_find?_eq_some (p := fun r : Int × Int × Nat => r.1 == rx && r.2.1 == ry) hfind) ⟨hp.1, hp.2⟩
theorem territoryCastleId_100_100 : territoryCastleId territoryTable 100 100 = some 4 := by decide
theorem territoryCastleId_neg18408_113250 :
    territoryCastleId territoryTable (-18408) 113250 = some 1 := by decide
theorem territoryCastleId_147456_5834 :
    territoryCastleId territoryTable 147456 5834 = some 5 := by decide
theorem territoryCastleId_min_cell :
    territoryCastleId territoryTable (-655260) (-589724) = none := by decide
theorem territoryCastleId_196708_229476 :
    territoryCastleId territoryTable 196708 229476 = none := by decide
theorem territoryCastleId_819300_458852 :
    territoryCastleId territoryTable 819300 458852 = none := by decide
theorem territoryCastleId_163940_229476 :
    territoryCastleId territoryTable 163940 229476 = none := by decide
theorem territoryCastleId_outside :
    territoryCastleId territoryTable (-200000) (-200000) = none := by decide
theorem territoryCastleId_some_iff (locX locY : Int) :
    (∃ c, territoryCastleId territoryTable locX locY = some c) ↔
      ∃ row ∈ territoryTable, row.1 = cellX locX ∧ row.2.1 = cellY locY := by
  unfold territoryCastleId lookupTerritory
  constructor
  · intro h; rcases h with ⟨c, hc⟩
    split at hc
    · rename_i found hfind
      simp only [Option.some.injEq] at hc
      subst hc
      have hmem := List.mem_of_find?_eq_some (p := fun r : Int × Int × Nat => r.1 == cellX locX && r.2.1 == cellY locY) hfind
      have hp : (found.1 == cellX locX && found.2.1 == cellY locY) = true := List.find?_some (p := fun r : Int × Int × Nat => r.1 == cellX locX && r.2.1 == cellY locY) hfind
      simp only [Bool.and_eq_true, beq_iff_eq] at hp
      exact ⟨found, hmem, hp.1, hp.2⟩
    · simp at hc
  · intro h; rcases h with ⟨row, hmem, h1, h2⟩
    have hp : (row.1 == cellX locX && row.2.1 == cellY locY) = true := by simp [h1, h2]
    cases hfind : territoryTable.find? (fun r => r.1 == cellX locX && r.2.1 == cellY locY) with
    | some found => exact ⟨found.2.2, rfl⟩
    | none =>
      exfalso
      have hnone := (List.find?_eq_none).mp hfind row hmem
      simp [hp] at hnone

theorem towerRebuildHp_eq : towerRebuildHp = 5000 := rfl
theorem guardLeashRange_eq : guardLeashRange = 1800 := rfl
theorem guardHealThresholdPct_eq : guardHealThresholdPct = 60 := rfl
theorem guardSkillId_eq : guardSkillId = 4027 := rfl
theorem doorRowValid_iff (d : DoorRow) : doorRowValid d = true ↔ 0 < d.hp := by
  unfold doorRowValid; simp
theorem towerRowValid_iff (t : TowerRow) :
    towerRowValid t = true ↔ 0 < t.id ∧ 0 < t.hp := by
  unfold towerRowValid; simp
theorem guardRowValid_iff (g : GuardRow) :
    guardRowValid g = true ↔ 0 < g.id ∧ 0 < g.npcId := by
  unfold guardRowValid; simp
theorem structureDataValid_iff (s : SiegeStructureData) :
    structureDataValid s = true ↔
      s.doors.length = 80 ∧ s.towers.length = 35 ∧ s.npcTemplates = 37 ∧
      s.guardSkills = 4 ∧ (∀ d ∈ s.doors, doorRowValid d = true) ∧
      (∀ t ∈ s.towers, towerRowValid t = true) ∧
      (∀ g ∈ s.guards, guardRowValid g = true) := by
  unfold structureDataValid
  simp only [Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true]
  constructor
  · intro h
    rcases h with ⟨⟨⟨⟨⟨⟨ha, hb⟩, hc⟩, hd⟩, he⟩, hf⟩, hg⟩
    exact ⟨ha, hb, hc, hd, he, hf, hg⟩
  · intro h
    rcases h with ⟨ha, hb, hc, hd, he, hf, hg⟩
    exact ⟨⟨⟨⟨⟨⟨ha, hb⟩, hc⟩, hd⟩, he⟩, hf⟩, hg⟩
theorem structureDataValid_implies_counts {s : SiegeStructureData}
    (h : structureDataValid s = true) :
    s.doors.length = 80 ∧ s.towers.length = 35 ∧ s.npcTemplates = 37 ∧
      s.guardSkills = 4 := by
  rcases (structureDataValid_iff s).mp h with ⟨h1, h2, h3, h4, _⟩
  exact ⟨h1, h2, h3, h4⟩

theorem applyDoorDamage_nonattackable (d : DoorRow) (n : Nat) (h : d.attackable = false) :
    applyDoorDamage d n = d := by unfold applyDoorDamage; simp [h]
theorem applyDoorDamage_hp_le (d : DoorRow) (n : Nat) : (applyDoorDamage d n).hp ≤ d.hp := by
  unfold applyDoorDamage
  split
  · exact Nat.sub_le _ _
  · exact Nat.le_refl _
theorem applyDoorDamage_hp_attackable (d : DoorRow) (n : Nat) (h : d.attackable = true) :
    (applyDoorDamage d n).hp = d.hp - min d.hp n := by unfold applyDoorDamage; simp [h]
theorem applyDoorDamage_open_of_hp_le (d : DoorRow) (n : Nat)
    (ha : d.attackable = true) (h : d.hp ≤ n) :
    doorOpen (applyDoorDamage d n) = true := by
  unfold doorOpen applyDoorDamage
  have hsub : d.hp - min d.hp n = 0 := by omega
  simp [ha, hsub]
theorem applyDoorDamage_not_open_below (d : DoorRow) (n : Nat)
    (ha : d.attackable = true) (h : n < d.hp) :
    doorOpen (applyDoorDamage d n) = false := by
  unfold doorOpen applyDoorDamage
  have hmin : min d.hp n = n := by omega
  have hsub : d.hp - min d.hp n ≠ 0 := by omega
  simp [ha, hsub]
theorem doorOpen_iff (d : DoorRow) : doorOpen d = true ↔ d.hp = 0 := by
  unfold doorOpen; simp
theorem outerBreached_iff (doors : List DoorRow) :
    outerBreached doors = true ↔
      ∃ d ∈ doors, (d.group = DoorGroup.outer ∨ d.group = DoorGroup.wall) ∧ d.hp = 0 := by
  unfold outerBreached doorOpen
  rw [List.any_eq_true]
  constructor
  · intro h
    rcases h with ⟨d, hd, hp⟩
    simp only [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at hp
    exact ⟨d, hd, hp.1, hp.2⟩
  · intro h
    rcases h with ⟨d, hd, hg, hp⟩
    refine ⟨d, hd, ?_⟩
    rcases hg with hg | hg <;> simp [hg, hp]
def outerOpenDoor : DoorRow := { id := 1, group := DoorGroup.outer, hp := 0, interior := false, invulnerable := false, defaultOpen := false, attackable := true }
def serviceOpenDoor : DoorRow := { id := 1, group := DoorGroup.service, hp := 0, interior := false, invulnerable := false, defaultOpen := false, attackable := true }
def wallOpenDoor : DoorRow := { id := 1, group := DoorGroup.wall, hp := 0, interior := false, invulnerable := false, defaultOpen := false, attackable := true }
theorem outerBreached_outer_open : outerBreached [outerOpenDoor] = true := by decide
theorem outerBreached_service_open_ignored : outerBreached [serviceOpenDoor] = false := by decide
theorem outerBreached_wall_open : outerBreached [wallOpenDoor] = true := by decide

theorem guardRespawnAllowed_iff (towers : List TowerRow) :
    guardRespawnAllowed towers = true ↔ ∃ t ∈ towers, 0 < t.hp := by
  unfold guardRespawnAllowed
  rw [List.any_eq_true]
  constructor
  · intro h; rcases h with ⟨t, ht, hp⟩; exact ⟨t, ht, by simpa using hp⟩
  · intro h; rcases h with ⟨t, ht, hp⟩; exact ⟨t, ht, by simpa using hp⟩
theorem guardRespawnAllowed_dead :
    guardRespawnAllowed [{ id := 1, hp := 0 }, { id := 2, hp := 0 }] = false := by decide
theorem guardRespawnAllowed_alive :
    guardRespawnAllowed [{ id := 1, hp := 0 }, { id := 2, hp := 1 }] = true := by decide
theorem guardRespawnAllowed_some_dead_tower :
    guardRespawnAllowed [{ id := 1, hp := 5000 }] = true := by decide

theorem guardHealTarget_iff (hp maxHp : Nat) :
    guardHealTarget hp maxHp = true ↔ 100 * hp < 60 * maxHp := by
  unfold guardHealTarget guardHealThresholdPct; simp
theorem guardHealTarget_below : guardHealTarget 59 100 = true := by decide
theorem guardHealTarget_at : guardHealTarget 60 100 = false := by decide

theorem weaponSkillDoorOnly_door_4079 : weaponSkillDoorOnly 4079 true = true := by decide
theorem weaponSkillDoorOnly_nondoor_4079 : weaponSkillDoorOnly 4079 false = false := by decide
theorem weaponSkillDoorOnly_nondoor_4230 : weaponSkillDoorOnly 4230 false = false := by decide
theorem weaponSkillDoorOnly_other_nondoor : weaponSkillDoorOnly 246 false = true := by decide
theorem weaponSkillDoorOnly_iff (skillId : Nat) (targetIsDoor : Bool) :
    weaponSkillDoorOnly skillId targetIsDoor = false ↔
      (skillId = 4079 ∨ skillId = 4230) ∧ targetIsDoor = false := by
  unfold weaponSkillDoorOnly
  by_cases h1 : skillId = 4079
  · subst h1; simp
  · by_cases h2 : skillId = 4230
    · subst h2; simp
    · have hb : (skillId = 4079 || skillId = 4230) = false := by simp [h1, h2]
      simp [hb, h1, h2]

/-! ## Siege registration, participant and capture -/

theorem registrationCheck_ok_iff (hasClan : Nat) (isLeader : Bool) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (ownsAnother attacker : Bool) :
    registrationCheck hasClan isLeader level active now startsAt lead ownsAnother attacker = .ok ↔
      canRegister hasClan isLeader level active now startsAt lead ownsAnother attacker = true := by
  unfold registrationCheck canRegister
  by_cases h0 : hasClan = 0
  · have hz : ¬ (0 < hasClan) := by omega
    simp [h0, hz]
  · have hpos : 0 < hasClan := by omega
    cases isLeader
    · simp [h0, hpos]
    · by_cases hl : level < minClanLevel
      · have hge : ¬ (minClanLevel ≤ level) := by omega
        simp [h0, hpos, hl, hge]
      · have hge : minClanLevel ≤ level := by omega
        by_cases ho : registrationOpen active now startsAt lead = true
        · by_cases ha : attacker = true
          · cases hown : ownsAnother <;> simp [h0, hpos, hl, hge, ho, ha, hown]
          · simp [h0, hpos, hl, hge, ho, ha]
        · have ho' : registrationOpen active now startsAt lead = false := by
            cases h : registrationOpen active now startsAt lead <;> simp_all
          simp [h0, hpos, hl, hge, ho']
theorem registrationCheck_no_clan :
    registrationCheck 0 true 4 false 0 1000 100 true true = .noClan := by decide
theorem registrationCheck_not_leader :
    registrationCheck 1 false 4 false 0 1000 100 true true = .notLeader := by decide
theorem registrationCheck_level3 :
    registrationCheck 1 true 3 false 0 1000 100 true true = .levelTooLow := by decide
theorem registrationCheck_closed :
    registrationCheck 1 true 4 false 900 1000 100 true true = .closed := by decide
theorem registrationCheck_owns_another :
    registrationCheck 1 true 4 false 0 1000 100 true true = .ownsAnotherCastle := by decide
theorem registrationCheck_defender_owns_another_ok :
    registrationCheck 1 true 4 false 0 1000 100 true false = .ok := by decide
theorem registrationCheck_attack_ok :
    registrationCheck 1 true 4 false 0 1000 100 false true = .ok := by decide

theorem setReg_same (regs : Nat → RegSide) (clan : Nat) (s : RegSide) :
    setReg regs clan s clan = s := by simp [setReg]
theorem setReg_other (regs : Nat → RegSide) (clan c : Nat) (s : RegSide) (h : c ≠ clan) :
    setReg regs clan s c = regs c := by simp [setReg, h]

theorem applyRegistration_attack_sets (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true) (howner : actorClan ≠ owner)
    (hown : ownsAnother = false) :
    applyRegistration RegAction.attack actorClan isLeader level active now startsAt lead ownsAnother owner regs target =
      setReg regs actorClan RegSide.attacker := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, howner, hown]
theorem applyRegistration_attack_owns_another_unchanged (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true) (howner : actorClan ≠ owner)
    (hown : ownsAnother = true) :
    applyRegistration RegAction.attack actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, howner, hown]
theorem applyRegistration_defend_pending (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true) (howner : actorClan ≠ owner)
    (hown0 : owner ≠ 0) :
    applyRegistration RegAction.defend actorClan isLeader level active now startsAt lead ownsAnother owner regs target =
      setReg regs actorClan RegSide.pending := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, howner, hown0]
theorem applyRegistration_defend_no_owner_unchanged (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true) (howner : actorClan ≠ owner)
    (hown0 : owner = 0) :
    applyRegistration RegAction.defend actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, howner, hown0]
theorem applyRegistration_defend_ignores_owns_another (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true) (howner : actorClan ≠ owner)
    (hown0 : owner ≠ 0) :
    applyRegistration RegAction.defend actorClan isLeader level active now startsAt lead true owner regs target =
    applyRegistration RegAction.defend actorClan isLeader level active now startsAt lead false owner regs target := by
  rw [applyRegistration_defend_pending actorClan level active now startsAt lead owner regs target
    hclan hlead hlevel hopen howner hown0,
    applyRegistration_defend_pending actorClan level active now startsAt lead owner regs target
    hclan hlead hlevel hopen howner hown0]
theorem applyRegistration_approve_defender (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner target : Nat)
    (regs : Nat → RegSide)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true)
    (hown : owner = actorClan) (hpending : regs target = RegSide.pending) :
    applyRegistration RegAction.approve actorClan isLeader level active now startsAt lead ownsAnother owner regs target target = RegSide.defender := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, hown, hpending, setReg]
theorem applyRegistration_approve_non_owner_unchanged (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner target : Nat)
    (regs : Nat → RegSide)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true)
    (hown : actorClan ≠ owner) :
    applyRegistration RegAction.approve actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  have hown' : ¬ (owner = actorClan) := fun h => hown h.symm
  simp [hclan, hlead, hlv, hopen, hown']
theorem applyRegistration_cancel_removes (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner target : Nat)
    (regs : Nat → RegSide)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true)
    (hreg : regs actorClan ≠ RegSide.none) :
    applyRegistration RegAction.cancel actorClan isLeader level active now startsAt lead ownsAnother owner regs target actorClan = RegSide.none := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, hreg, setReg]
theorem applyRegistration_owner_auto (action : RegAction) (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = true) (howner : actorClan = owner)
    (hact : action ≠ RegAction.approve) (hact2 : action ≠ RegAction.cancel) :
    applyRegistration action actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen, howner, hact, hact2]
theorem applyRegistration_refused_nonleader (action : RegAction) (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (ownsAnother : Bool) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat) (hlead : isLeader = false) :
    applyRegistration action actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration; simp [hlead]
theorem applyRegistration_refused_no_clan (action : RegAction) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (ownsAnother : Bool) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat) (hclan : actorClan = 0) :
    applyRegistration action actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration; simp [hclan]
theorem applyRegistration_refused_low_level (action : RegAction) (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (ownsAnother : Bool) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : level < minClanLevel) :
    applyRegistration action actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration; simp [hclan, hlead, hlevel]
theorem applyRegistration_refused_closed (action : RegAction) (actorClan : Nat) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (ownsAnother : Bool) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat)
    (hclan : actorClan ≠ 0) (hlead : isLeader = true) (hlevel : minClanLevel ≤ level)
    (hopen : registrationOpen active now startsAt lead = false) :
    applyRegistration action actorClan isLeader level active now startsAt lead ownsAnother owner regs target = regs := by
  unfold applyRegistration
  have hlv : ¬ (level < minClanLevel) := by omega
  simp [hclan, hlead, hlv, hopen]

theorem participant_iff (active inBattlefield ownsAnother : Bool) (s : Side) :
    participant active inBattlefield ownsAnother s = true ↔
      active = true ∧ inBattlefield = true ∧ s ≠ Side.none ∧
      (s ≠ Side.attacker ∨ ownsAnother = false) := by
  unfold participant; simp
theorem participant_attacker_owns_another :
    participant true true true Side.attacker = false := by decide
theorem participant_attacker_ok : participant true true false Side.attacker = true := by decide
theorem participant_defender_owns_another :
    participant true true true Side.defender = true := by decide
theorem participant_inactive : participant false true false Side.defender = false := by decide
theorem participant_outside : participant true false false Side.defender = false := by decide
theorem participant_none : participant true true false Side.none = false := by decide
theorem participant_implies_side (active inBattlefield ownsAnother : Bool) (s : Side)
    (h : participant active inBattlefield ownsAnother s = true) : s ≠ Side.none := by
  rcases (participant_iff active inBattlefield ownsAnother s).mp h with ⟨_, _, hs, _⟩
  exact hs
theorem participant_owner_defender :
    participant true true true Side.defender = true := by decide

theorem sealAllowed_iff (registeredAttacker leaderLevel4 targetIsArtifact within120 hasLos
    outerDoorsOpen innerDoorsOpen alreadySealed : Bool) :
    sealAllowed registeredAttacker leaderLevel4 targetIsArtifact within120 hasLos
      outerDoorsOpen innerDoorsOpen alreadySealed = true ↔
      registeredAttacker = true ∧ leaderLevel4 = true ∧ targetIsArtifact = true ∧
      within120 = true ∧ hasLos = true ∧ outerDoorsOpen = true ∧
      innerDoorsOpen = true ∧ alreadySealed = false := by
  unfold sealAllowed
  simp only [Bool.and_eq_true, Bool.not_eq_true']
  constructor
  · intro h
    rcases h with ⟨⟨⟨⟨⟨⟨⟨ha, hb⟩, hc⟩, hd⟩, he⟩, hf⟩, hg⟩, hh⟩
    exact ⟨ha, hb, hc, hd, he, hf, hg, hh⟩
  · intro h
    rcases h with ⟨ha, hb, hc, hd, he, hf, hg, hh⟩
    exact ⟨⟨⟨⟨⟨⟨⟨ha, hb⟩, hc⟩, hd⟩, he⟩, hf⟩, hg⟩, hh⟩
theorem sealAllowed_ok :
    sealAllowed true true true true true true true false = true := by decide
theorem sealAllowed_already_sealed :
    sealAllowed true true true true true true true true = false := by decide
theorem sealAllowed_no_los :
    sealAllowed true true true true false true true false = false := by decide
theorem sealAllowed_inner_closed :
    sealAllowed true true true true true true false false = false := by decide

theorem captureComplete_append_singleton_iff (held : List Nat) (clan : Nat) :
    captureComplete (held ++ [clan]) clan = true ↔ ∀ s ∈ held, s = clan := by
  have h : captureComplete (held ++ [clan]) clan = held.all (fun s => s = clan) := by
    unfold captureComplete; simp
  rw [h, List.all_eq_true]
  simp
theorem sealCompletes_iff (artifactCount : Nat) (held : List Nat) (clan : Nat) :
    sealCompletes artifactCount held clan = true ↔
      held.length + 1 = artifactCount ∧ ∀ s ∈ held, s = clan := by
  unfold sealCompletes
  rw [Bool.and_eq_true, decide_eq_true_eq, captureComplete_append_singleton_iff]
theorem sealCompletes_single : sealCompletes 1 [] 3 = true := by decide
theorem sealCompletes_multi_first : sealCompletes 2 [] 3 = false := by decide
theorem sealCompletes_multi_second : sealCompletes 2 [3] 3 = true := by decide
theorem sealCompletes_multi_mixed : sealCompletes 2 [4] 3 = false := by decide
theorem sealRecord_single : sealRecord 1 [] 3 = ([], true) := by decide
theorem sealRecord_multi_not_final : sealRecord 2 [] 3 = ([3], false) := by decide
theorem sealRecord_multi_final : sealRecord 2 [3] 3 = ([], true) := by decide
theorem sealRecord_multi_mixed : sealRecord 2 [4] 3 = ([4, 3], false) := by decide
theorem sealStep_some_iff (artifactCount : Nat) (st : CaptureState) (held : List Nat)
    (clan : Nat) {st' : CaptureState} :
    sealStep artifactCount st held clan = some st' ↔
      sealCompletes artifactCount held clan = true ∧ st' = applyCapture st clan := by
  unfold sealStep
  constructor
  · intro h
    split at h
    · rename_i hc
      simp only [Option.some.injEq] at h
      exact ⟨hc, h.symm⟩
    · simp at h
  · intro h
    rcases h with ⟨hc, rfl⟩
    simp [hc]
theorem sealStep_none_of_not_complete (artifactCount : Nat) (st : CaptureState)
    (held : List Nat) (clan : Nat) (h : sealCompletes artifactCount held clan = false) :
    sealStep artifactCount st held clan = none := by
  unfold sealStep; simp [h]

theorem applyCapture_owner (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).owner = clan := rfl
theorem applyCapture_captured (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).captured = true := rfl
theorem applyCapture_seals_cleared (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).seals = [] := rfl
theorem applyCapture_formerOwner (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).formerOwner = st.owner := rfl
theorem applyCapture_takeover (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).takeover = st.takeover + 1 := rfl
theorem applyCapture_doors_cleared (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).doorsCleared = true := rfl
theorem applyCapture_entrants_cleared (st : CaptureState) (clan : Nat) :
    (applyCapture st clan).entrantsCleared = true := rfl
def emptyCaptureState : CaptureState where
  owner := 0
  captured := false
  seals := []
  formerOwner := 0
  takeover := 0
  doorsCleared := false
  entrantsCleared := false

def capturedBy3State : CaptureState where
  owner := 3
  captured := true
  seals := []
  formerOwner := 0
  takeover := 1
  doorsCleared := true
  entrantsCleared := true

theorem applyCapture_single_example : applyCapture emptyCaptureState 3 = capturedBy3State := by decide
theorem capture_single_artifact_completes : sealStep 1 emptyCaptureState [] 3 = some capturedBy3State := by decide
theorem capture_multi_artifact_waits : sealStep 2 emptyCaptureState [] 3 = none := by decide

/-! ## Siege skills, headquarters and death context -/

theorem isSiegeSkill_iff (skillId : Nat) :
    isSiegeSkill skillId = true ↔
      skillId = 246 ∨ skillId = 247 ∨ skillId = 13 ∨ skillId = 299 := by
  unfold isSiegeSkill; simp
theorem siegeSkill_246_allowed : siegeSkillAllowed 246 true true true true = true := by decide
theorem siegeSkill_247_allowed : siegeSkillAllowed 247 true true true true = true := by decide
theorem siegeSkill_246_nonleader : siegeSkillAllowed 246 true true false true = false := by decide
theorem siegeSkill_246_level3 : siegeSkillAllowed 246 true true true false = false := by decide
theorem siegeSkill_summon_ok : siegeSkillAllowed 13 true true false false = true := by decide
theorem siegeSkill_summon_299_ok : siegeSkillAllowed 299 true true false false = true := by decide
theorem siegeSkill_inactive : siegeSkillAllowed 246 false true true true = false := by decide
theorem siegeSkill_not_attacker : siegeSkillAllowed 246 true false true true = false := by decide
theorem siegeSkill_non_siege : siegeSkillAllowed 245 true true true true = false := by decide
theorem siegeSkillAllowed_iff (skillId : Nat) (active attacker leader leaderLevel4 : Bool) :
    siegeSkillAllowed skillId active attacker leader leaderLevel4 = true ↔
      active = true ∧ attacker = true ∧
      (skillId = 246 ∨ skillId = 247 ∨ skillId = 13 ∨ skillId = 299) ∧
      ((skillId = 246 ∨ skillId = 247) → leader = true ∧ leaderLevel4 = true) := by
  unfold siegeSkillAllowed isSiegeSkill
  simp only [decide_eq_true_eq]
theorem rivalHeadquarters_iff (flags : List HqFlag) (clan : Nat) (f : HqFlag) :
    f ∈ rivalHeadquarters flags clan ↔
      f ∈ flags ∧ f.clanId ≠ clan ∧ 0 < f.hp := by
  unfold rivalHeadquarters
  rw [List.mem_filter]
  constructor
  · intro h; rcases h with ⟨hm, hp⟩
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hp
    exact ⟨hm, hp.1, hp.2⟩
  · intro h; rcases h with ⟨hm, hc, hp⟩
    exact ⟨hm, by simp [hc, hp]⟩
theorem rivalHeadquarters_excludes_own :
    rivalHeadquarters [{ clanId := 1, hp := 100, posX := 0, posY := 0 }] 1 = [] := by decide
theorem rivalHeadquarters_excludes_dead :
    rivalHeadquarters [{ clanId := 2, hp := 0, posX := 0, posY := 0 }] 1 = [] := by decide
theorem rivalHeadquarters_includes_live_rival :
    rivalHeadquarters [{ clanId := 2, hp := 1, posX := 0, posY := 0 }] 1 =
      [{ clanId := 2, hp := 1, posX := 0, posY := 0 }] := by decide

theorem lastFallenFlagAfter_zero (clan : Nat) (prev : Option Nat) :
    lastFallenFlagAfter 0 clan prev = some clan := by simp [lastFallenFlagAfter]
theorem lastFallenFlagAfter_pos {hp : Nat} (h : 0 < hp) (clan : Nat) (prev : Option Nat) :
    lastFallenFlagAfter hp clan prev = prev := by
  unfold lastFallenFlagAfter
  have : hp ≠ 0 := by omega
  simp [this]

theorem deriveSiegeDeathContext_iff (active inBattlefield holdsSide killerIsGuard : Bool) :
    (deriveSiegeDeathContext active inBattlefield holdsSide killerIsGuard).siegeZone = true ↔
      active = true ∧ inBattlefield = true := by
  unfold deriveSiegeDeathContext; simp [Bool.and_eq_true]
theorem siegeParticipant_implies_siegeZone (active inBattlefield holdsSide killerIsGuard : Bool) :
    (deriveSiegeDeathContext active inBattlefield holdsSide killerIsGuard).siegeParticipant = true →
    (deriveSiegeDeathContext active inBattlefield holdsSide killerIsGuard).siegeZone = true := by
  unfold deriveSiegeDeathContext
  intro h
  simp only [Bool.and_eq_true] at h
  simp [h.1.1, h.1.2]
theorem deriveSiegeDeathContext_participant_iff (active inBattlefield holdsSide : Bool) :
    (deriveSiegeDeathContext active inBattlefield holdsSide false).siegeParticipant = true ↔
      active = true ∧ inBattlefield = true ∧ holdsSide = true := by
  unfold deriveSiegeDeathContext; simp [Bool.and_eq_true, and_assoc]
theorem deriveSiegeDeathContext_guard (killerIsGuard : Bool) :
    (deriveSiegeDeathContext true true true killerIsGuard).killerSiegeNpc = killerIsGuard := rfl
theorem siegeNoPenaltyContext_iff (ctx : SiegeDeathContext) (killerPlayable : Bool) :
    siegeNoPenaltyContext ctx killerPlayable = true ↔
      ctx.siegeParticipant = true ∧ (killerPlayable = true ∨ ctx.killerSiegeNpc = true) := by
  unfold siegeNoPenaltyContext; simp [Bool.and_eq_true, Bool.or_eq_true]
theorem siegeNoPenaltyContext_participant_guard :
    siegeNoPenaltyContext { siegeZone := true, siegeParticipant := true, killerSiegeNpc := true } false = true := by decide
theorem siegeNoPenaltyContext_non_participant :
    siegeNoPenaltyContext { siegeZone := true, siegeParticipant := false, killerSiegeNpc := true } true = false := by decide
theorem siegeNoPenaltyContext_playable_killer :
    siegeNoPenaltyContext { siegeZone := true, siegeParticipant := true, killerSiegeNpc := false } true = true := by decide
theorem siegeNoPenaltyContext_nonplayable_non_guard :
    siegeNoPenaltyContext { siegeZone := true, siegeParticipant := true, killerSiegeNpc := false } false = false := by decide
theorem evictInside_iff (allowed : Bool) : evictInside allowed = true ↔ allowed = false := by
  unfold evictInside; simp
theorem restartDestination_truth_table (d a : Bool) :
    restartDestination true d a = .headquarters ∧
    restartDestination false true true = .massPlatform ∧
    restartDestination false true false = .defenderCastle ∧
    restartDestination false false a = .town := by
  cases d <;> cases a <;> decide

/-! ## Castle service renewal math -/

theorem tableFee_known :
    tableFee hpFeeTable 80 = some 1000 ∧ tableFee hpFeeTable 180 = some 2250 ∧
    tableFee hpFeeTable 300 = some 5166 ∧ tableFee hpFeeTable 81 = none := by decide
theorem serviceFee_known :
    serviceFee ServiceKind.hp 180 = some 2250 ∧
    serviceFee ServiceKind.mp 30 = some 13750 ∧
    serviceFee ServiceKind.exp 50 = some 30000 ∧
    serviceFee ServiceKind.teleport 2 = some 14000 ∧
    serviceFee ServiceKind.support 4 = some 52000 := by decide
theorem servicePeriodMs_teleport : servicePeriodMs ServiceKind.teleport = 604800000 := by decide
theorem servicePeriodMs_hp : servicePeriodMs ServiceKind.hp = 86400000 := by decide
theorem missedPeriods_before : missedPeriods 100 999 1000 = 0 := by decide
theorem missedPeriods_exact : missedPeriods 100 1000 1000 = 1 := by decide
theorem missedPeriods_within : missedPeriods 100 1099 1000 = 1 := by decide
theorem missedPeriods_next : missedPeriods 100 1100 1000 = 2 := by decide
theorem missedPeriods_zero_iff (periodMs now expiry : Nat) :
    missedPeriods periodMs now expiry = 0 ↔ now < expiry := by
  unfold missedPeriods
  by_cases h : now < expiry
  · simp [h]
  · have hnot : ¬ (now < expiry) := h
    simp [hnot]
theorem missedPeriods_monotone (periodMs expiry now1 now2 : Nat) (h : now1 ≤ now2) :
    missedPeriods periodMs now1 expiry ≤ missedPeriods periodMs now2 expiry := by
  unfold missedPeriods
  by_cases h1 : now1 < expiry
  · simp [h1]
  · have hnot1 : ¬ (now1 < expiry) := h1
    have hnot2 : ¬ (now2 < expiry) := by omega
    simp [h1, hnot1, hnot2]
    exact Nat.div_le_div_right (by omega)
theorem renewalDue_known :
    renewalDue 1000 100 999 1000 = 0 ∧ renewalDue 1000 100 1000 1000 = 1000 ∧
    renewalDue 1000 100 1100 1000 = 2000 := by decide
theorem autoRenewAllowed_iff (spendable due : Nat) :
    autoRenewAllowed spendable due = true ↔ due ≤ spendable := by
  unfold autoRenewAllowed; simp
theorem serviceDisable_iff (spendable due : Nat) :
    serviceDisable spendable due = true ↔ spendable < due := by
  unfold serviceDisable; simp
theorem renewal_boundary_example :
    autoRenewAllowed (renewalDue 1000 100 1100 1000) 2000 = true ∧
    autoRenewAllowed 1999 (renewalDue 1000 100 1100 1000) = false ∧
    serviceDisable 1999 (renewalDue 1000 100 1100 1000) = true := by decide
theorem recoveryAllowed_exp_territory :
    recoveryAllowed ServiceKind.exp false true = true := by decide
theorem recoveryAllowed_exp_no_territory :
    recoveryAllowed ServiceKind.exp true false = false := by decide
theorem recoveryAllowed_hp_grounds :
    recoveryAllowed ServiceKind.hp true false = true := by decide
theorem recoveryAllowed_hp_outside :
    recoveryAllowed ServiceKind.hp false true = false := by decide
theorem recoveryAllowed_mp_grounds :
    recoveryAllowed ServiceKind.mp true false = true := by decide
theorem recoveryAllowed_support_grounds :
    recoveryAllowed ServiceKind.support true false = true := by decide
theorem supportFee_max : tableFee supportFeeTable 4 = some 52000 := by decide

/-! ## Clan-hall auction, rent, reserve and settle transitions -/

theorem hallBidAllowed_iff (level : Nat) (hasClan isLeader dissolving alreadyOwns auctionOpen : Bool)
    (amount minimum previous : Nat) :
    hallBidAllowed level hasClan isLeader dissolving alreadyOwns auctionOpen amount minimum previous = true ↔
      2 ≤ level ∧ hasClan = true ∧ isLeader = true ∧ dissolving = false ∧
      alreadyOwns = false ∧ auctionOpen = true ∧ minimum ≤ amount ∧ previous < amount := by
  unfold hallBidAllowed
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]
theorem hallBidAllowed_owned_refused :
    hallBidAllowed 3 true true false true true 20000001 20000000 0 = false := by decide
theorem hallBidAllowed_not_open :
    hallBidAllowed 3 true true false false false 20000001 20000000 0 = false := by decide
theorem hallBidAllowed_dissolving :
    hallBidAllowed 3 true true true false true 20000001 20000000 0 = false := by decide
theorem hallBidAllowed_level1 :
    hallBidAllowed 1 true true false false true 20000001 20000000 0 = false := by decide

def bidLow : HallBid := { amount := 10, placedAt := 1, clanId := 1 }
def bidHigh : HallBid := { amount := 20, placedAt := 5, clanId := 2 }
def bidHighLater : HallBid := { amount := 20, placedAt := 6, clanId := 1 }
def bidHighSameTimeLowerClan : HallBid := { amount := 20, placedAt := 5, clanId := 1 }

theorem hallBidBetter_higher : hallBidBetter bidHigh bidLow = true := by decide
theorem hallBidBetter_lower : hallBidBetter bidLow bidHigh = false := by decide
theorem hallBidBetter_tie_placedAt : hallBidBetter bidHigh bidHighLater = true := by decide
theorem hallBidBetter_tie_placedAt_reverse : hallBidBetter bidHighLater bidHigh = false := by decide
theorem hallBidBetter_tie_clanId : hallBidBetter bidHighSameTimeLowerClan bidHigh = true := by decide
theorem hallBidBetter_equal : hallBidBetter bidHigh bidHigh = false := by decide
theorem hallSettle_empty : hallSettle [] = none := rfl
theorem hallSettle_single : hallSettle [bidLow] = some bidLow := by decide
theorem hallSettle_higher : hallSettle [bidLow, bidHigh] = some bidHigh := by decide
theorem hallSettle_higher_order : hallSettle [bidHigh, bidLow] = some bidHigh := by decide
theorem hallSettle_tie_placedAt : hallSettle [bidHighLater, bidHigh] = some bidHigh := by decide
theorem hallSettle_tie_clanId : hallSettle [bidHigh, bidHighSameTimeLowerClan] = some bidHighSameTimeLowerClan := by decide

theorem hallPick_of_better {best b : HallBid} (h : hallBidBetter b best = true) :
    hallPick best b = b := by unfold hallPick; simp [h]
theorem hallPick_of_not_better {best b : HallBid} (h : hallBidBetter b best = false) :
    hallPick best b = best := by unfold hallPick; simp [h]
theorem foldl_bid_mem (rest : List HallBid) (acc : HallBid) :
    rest.foldl hallPick acc ∈ acc :: rest := by
  induction rest generalizing acc with
  | nil => simp
  | cons x xs ih =>
    simp only [List.foldl_cons]
    cases hb : hallBidBetter x acc with
    | true =>
      rw [hallPick_of_better hb]
      have h := ih x
      simp only [List.mem_cons] at h ⊢
      rcases h with h1 | h2
      · exact Or.inr (Or.inl h1)
      · exact Or.inr (Or.inr h2)
    | false =>
      rw [hallPick_of_not_better hb]
      have h := ih acc
      simp only [List.mem_cons] at h ⊢
      rcases h with h1 | h2
      · exact Or.inl h1
      · exact Or.inr (Or.inr h2)
theorem hallSettle_mem {bids : List HallBid} {w : HallBid} (h : hallSettle bids = some w) :
    w ∈ bids := by
  cases bids with
  | nil => simp [hallSettle] at h
  | cons first rest =>
    simp only [hallSettle, Option.some.injEq] at h
    subst h
    have hmem := foldl_bid_mem rest first
    simp only [List.mem_cons] at hmem ⊢
    rcases hmem with h1 | h2
    · exact Or.inl h1
    · exact Or.inr h2

theorem hallCancelRefund_le (amount : Nat) : hallCancelRefund amount ≤ amount := by
  unfold hallCancelRefund; omega
theorem hallCancelRefund_mono {a b : Nat} (h : a ≤ b) :
    hallCancelRefund a ≤ hallCancelRefund b := by
  unfold hallCancelRefund
  exact Nat.div_le_div_right (Nat.mul_le_mul_right 9 h)
theorem hallCancelRefund_fee_sum (amount : Nat) :
    hallCancelRefund amount + (amount - hallCancelRefund amount) = amount := by
  have h := hallCancelRefund_le amount
  omega

theorem hallServiceDisable_iff (spendable due weeklyRent : Nat) :
    hallServiceDisable spendable due weeklyRent = true ↔
      spendable < due + 2 * weeklyRent := by
  unfold hallServiceDisable; simp
theorem hallServiceDisable_known :
    hallServiceDisable 999999 100000 500000 = true ∧
    hallServiceDisable 1100000 100000 500000 = false := by decide
theorem hallServiceDisable_mono_rent (spendable due r1 r2 : Nat) (h : r1 ≤ r2)
    (hd : hallServiceDisable spendable due r1 = true) :
    hallServiceDisable spendable due r2 = true := by
  unfold hallServiceDisable at hd ⊢
  simp only [decide_eq_true_eq] at hd ⊢
  omega
theorem hallServiceDisable_no_rent (spendable due : Nat) :
    hallServiceDisable spendable due 0 = serviceDisable spendable due := by
  unfold hallServiceDisable serviceDisable; simp
theorem castle_vs_hall_reserve :
    serviceDisable 999999 100000 = false ∧
    hallServiceDisable 999999 100000 500000 = true ∧
    serviceDisable 1100000 100000 = false ∧
    hallServiceDisable 1100000 100000 500000 = false := by decide

theorem hallSettleWinner_some_owner (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinner st (some bid) now).owner = bid.clanId := rfl
theorem hallSettleWinner_some_round (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinner st (some bid) now).round = st.round := rfl
theorem hallSettleWinner_some_rentDueAt (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinner st (some bid) now).rentDueAt = now := rfl
theorem hallSettleWinner_some_serviceDueAt (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinner st (some bid) now).serviceDueAt = now + 86400000 := rfl
theorem hallSettleWinner_some_functions (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinner st (some bid) now).functions = [] := rfl
theorem hallSettleWinner_some_doors (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinner st (some bid) now).doorsOpen = false := rfl
theorem hallSettleWinner_none (st : HallState) (now : Nat) :
    hallSettleWinner st none now = { st with round := st.round + 1 } := rfl
theorem hallSettleWinner_none_owner (st : HallState) (now : Nat) :
    (hallSettleWinner st none now).owner = st.owner := rfl
theorem hallSettleWinner_none_round (st : HallState) (now : Nat) :
    (hallSettleWinner st none now).round = st.round + 1 := rfl

theorem hallRepossessState_owner (st : HallState) : (hallRepossessState st).owner = 0 := rfl
theorem hallRepossessState_round (st : HallState) :
    (hallRepossessState st).round = st.round + 1 := rfl
theorem hallRepossessState_functions (st : HallState) :
    (hallRepossessState st).functions = [] := rfl
theorem hallRepossessState_doors (st : HallState) :
    (hallRepossessState st).doorsOpen = false := rfl

-- Canonical reference auction/rent edge rules (DEC-20/D-04)

theorem hallAuctionEnd_eq (now nDay : Nat) :
    hallAuctionEnd now nDay = now + nDay * 86400 := rfl

theorem hallAutoSellDay_eq : hallAutoSellDay = 7 := rfl
theorem hallSaleTaxPct_eq : hallSaleTaxPct = 10 := rfl
theorem hallBidCancelTaxPct_eq : hallBidCancelTaxPct = 10 := rfl
theorem hallCancelLockoutSec_eq : hallCancelLockoutSec = 604800 := rfl
theorem hallRentFailLimit_eq : hallRentFailLimit = 8 := rfl

theorem hallNextCostActive_known :
    hallNextCostActive 0 = true ∧ hallNextCostActive 7 = true ∧
      hallNextCostActive 8 = false := by decide

theorem hallDepositOutcome_returned :
    hallDepositOutcome true false = .returned := rfl
theorem hallDepositOutcome_forfeited :
    hallDepositOutcome true true = .forfeited ∧
      hallDepositOutcome false false = .forfeited ∧
      hallDepositOutcome false true = .forfeited := by decide

theorem hallSettleWinnerPts_some_owner (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinnerPts st (some bid) now).owner = bid.clanId := rfl
theorem hallSettleWinnerPts_some_round (st : HallState) (bid : HallBid) (now : Nat) :
    (hallSettleWinnerPts st (some bid) now).round = st.round := rfl
theorem hallSettleWinnerPts_none (st : HallState) (now : Nat) :
    hallSettleWinnerPts st (none : Option HallBid) now = st := rfl
theorem hallSettleWinnerPts_none_owner (st : HallState) (now : Nat) :
    (hallSettleWinnerPts st (none : Option HallBid) now).owner = st.owner := rfl
theorem hallSettleWinnerPts_none_round (st : HallState) (now : Nat) :
    (hallSettleWinnerPts st (none : Option HallBid) now).round = st.round := rfl

theorem hallAutoSellTriggered_known :
    hallAutoSellTriggered 0 1 false 0 0 = true ∧
      hallAutoSellTriggered 0 4 true 1000 1000 = true ∧
      hallAutoSellTriggered 0 4 true 1000 999 = false ∧
      hallAutoSellTriggered 5 1 false 0 0 = false := by decide

/-! ## Clan-hall functions data, gating and reserve -/

theorem hallFunctionTablesValid_true : hallFunctionTablesValid = true := by decide

theorem hallExtraFunctionTablesValid_true : hallExtraFunctionTablesValid = true := by decide
theorem hallHpFees_length : hallHpFees.length = 13 := by decide
theorem hallMpFees_length : hallMpFees.length = 6 := by decide
theorem hallExpFees_length : hallExpFees.length = 8 := by decide
theorem hallSupportFees_length : hallSupportFees.length = 8 := by decide
theorem hallFee_known :
    hallFee HallFunctionKind.hp 3 180 = some 2250 ∧
    hallFee HallFunctionKind.hp 1 40 = some 800 ∧
    hallFee HallFunctionKind.hp 1 180 = none ∧
    hallFee HallFunctionKind.mp 3 40 = some 20000 ∧
    hallFee HallFunctionKind.exp 1 30 = some 18000 ∧
    hallFee HallFunctionKind.support 3 8 = some 52000 ∧
    hallFee HallFunctionKind.hp 2 120 = none := by decide
theorem hallFee_level0 (kind : HallFunctionKind) (grade : Nat) :
    hallFee kind grade 0 = some 0 := by unfold hallFee; simp
theorem hallFee_disallowed (kind : HallFunctionKind) (grade level : Nat)
    (hl : level ≠ 0) (h : (hallAllowedLevels kind grade).contains level = false) :
    hallFee kind grade level = none := by
  unfold hallFee
  rw [if_neg hl, h]
  rfl
theorem hallConfigureCode_not_authorized (managerNpc ownerClan leader : Bool)
    (now serviceDueAt grade : Nat) (kind : HallFunctionKind) (level : Nat)
    (h : (!managerNpc || !ownerClan || !leader) = true) :
    hallConfigureCode managerNpc ownerClan leader now serviceDueAt grade kind level = .notAuthorized := by
  unfold hallConfigureCode; simp [h]
theorem hallConfigureCode_service_not_due (now serviceDueAt grade : Nat)
    (kind : HallFunctionKind) (level : Nat) (hs : serviceDueAt ≤ now) :
    hallConfigureCode true true true now serviceDueAt grade kind level = .serviceNotDue := by
  unfold hallConfigureCode; simp [hs]
theorem hallConfigureCode_invalid (now serviceDueAt grade : Nat)
    (kind : HallFunctionKind) (level : Nat) (hs : now < serviceDueAt)
    (hf : hallFee kind grade level = none) :
    hallConfigureCode true true true now serviceDueAt grade kind level = .invalidFunction := by
  unfold hallConfigureCode
  have hsn : ¬ (serviceDueAt ≤ now) := by omega
  simp [hsn, hf]
theorem hallConfigureCode_ok (now serviceDueAt grade : Nat) (kind : HallFunctionKind)
    (level : Nat) (hs : now < serviceDueAt) (fee : Nat)
    (hf : hallFee kind grade level = some fee) :
    hallConfigureCode true true true now serviceDueAt grade kind level = .ok := by
  unfold hallConfigureCode
  have hsn : ¬ (serviceDueAt ≤ now) := by omega
  simp [hsn, hf]

theorem applyHallFunction_rejected (code : HallSetCode) (kind : HallFunctionKind)
    (level : Nat) (st : HallFunctionState) (h : code ≠ .ok) :
    applyHallFunction code kind level st = st := by
  unfold applyHallFunction; simp [h]
theorem applyHallFunction_ok_serviceDueAt (kind : HallFunctionKind) (level : Nat)
    (st : HallFunctionState) :
    (applyHallFunction .ok kind level st).serviceDueAt = st.serviceDueAt := by
  unfold applyHallFunction; simp
theorem applyHallFunction_ok_disable (kind : HallFunctionKind) (st : HallFunctionState) :
    (applyHallFunction .ok kind 0 st).functions =
      st.functions.filter (fun f => f.1 ≠ kind) := by
  unfold applyHallFunction; simp
theorem applyHallFunction_ok_set (kind : HallFunctionKind) (level : Nat)
    (st : HallFunctionState) (hl : level ≠ 0) :
    (applyHallFunction .ok kind level st).functions =
      st.functions.filter (fun f => f.1 ≠ kind) ++ [(kind, level)] := by
  unfold applyHallFunction; simp [hl]
theorem applyHallFunction_disable_removes (kind : HallFunctionKind) (st : HallFunctionState)
    (f : HallFunctionKind × Nat) (hf : f.1 = kind) :
    f ∉ (applyHallFunction .ok kind 0 st).functions := by
  rw [applyHallFunction_ok_disable]
  simp [List.mem_filter, hf]
theorem applyHallFunction_set_mem (kind : HallFunctionKind) (level : Nat)
    (st : HallFunctionState) (hl : level ≠ 0) :
    (kind, level) ∈ (applyHallFunction .ok kind level st).functions := by
  rw [applyHallFunction_ok_set kind level st hl]
  simp
theorem applyHallFunction_keeps_other (kind other : HallFunctionKind) (level : Nat)
    (st : HallFunctionState) (h : other ≠ kind) (lvl : Nat)
    (hmem : (other, lvl) ∈ st.functions) :
    (other, lvl) ∈ (applyHallFunction .ok kind level st).functions := by
  by_cases hl : level = 0
  · rw [hl, applyHallFunction_ok_disable]
    simp only [List.mem_filter]
    exact ⟨hmem, by simp [h]⟩
  · rw [applyHallFunction_ok_set kind level st hl]
    simp only [List.mem_append, List.mem_filter]
    exact Or.inl ⟨hmem, by simp [h]⟩

theorem hallRegenPermille_known :
    hallRegenPermille .hp 180 = 2800 ∧ hallRegenPermille .mp 30 = 1300 ∧
    hallRegenPermille .exp 50 = 1000 ∧ hallRegenPermille .support 8 = 1000 := by decide
theorem hallExpRestore_known :
    hallExpRestore HallFunctionKind.exp 50 = 50 ∧
    hallExpRestore HallFunctionKind.hp 180 = 0 ∧
    hallExpRestore HallFunctionKind.mp 30 = 0 := by decide

/-! ## General viewer-relative siege relation-bit characterization -/

theorem relationBits_active (attacker viewerActive viewerParticipant viewerAttacker sameClan : Bool) :
    relationBits true true attacker viewerActive viewerParticipant viewerAttacker sameClan =
      512 + (if attacker = true then 1024 else 0) +
      (if viewerActive = true ∧ viewerParticipant = true then
        (if sameClan = false ∧ (attacker = true ∨ viewerAttacker = true) then 4096 else 2048)
       else 0) := by
  unfold relationBits
  by_cases hatt : attacker = true <;> by_cases hva : viewerActive = true <;>
    by_cases hvp : viewerParticipant = true <;> by_cases hsc : sameClan = false <;>
    by_cases hvat : viewerAttacker = true <;>
    simp_all [bitParticipant, bitAttacker, bitAlly, bitEnemy]
theorem relationBits_active_positive (attacker viewerActive viewerParticipant viewerAttacker sameClan : Bool) :
    relationBits true true attacker viewerActive viewerParticipant viewerAttacker sameClan ≠ 0 := by
  intro h
  cases attacker <;> cases viewerActive <;> cases viewerParticipant <;> cases viewerAttacker <;>
    cases sameClan <;> simp_all [relationBits, bitParticipant, bitAttacker, bitAlly, bitEnemy]
theorem relationBits_zero_iff (active participant attacker viewerActive viewerParticipant
    viewerAttacker sameClan : Bool) :
    relationBits active participant attacker viewerActive viewerParticipant viewerAttacker sameClan = 0 ↔
      active = false ∨ participant = false := by
  by_cases ha : active = true
  · by_cases hp : participant = true
    · have hpos := relationBits_active_positive attacker viewerActive viewerParticipant viewerAttacker sameClan
      have hrel : relationBits active participant attacker viewerActive viewerParticipant viewerAttacker sameClan =
          relationBits true true attacker viewerActive viewerParticipant viewerAttacker sameClan := by
        rw [ha, hp]
      rw [hrel]
      simp [hpos, ha, hp]
    · have hp' : participant = false := by cases participant <;> simp_all
      unfold relationBits; simp [ha, hp']
  · have ha' : active = false := by cases active <;> simp_all
    unfold relationBits; simp [ha']
theorem relationBits_enemy_iff (active participant attacker viewerActive viewerParticipant
    viewerAttacker sameClan : Bool) :
    C4Spec.Clan.bitSet (relationBits active participant attacker viewerActive viewerParticipant
        viewerAttacker sameClan) bitEnemy = true ↔
      active = true ∧ participant = true ∧ viewerActive = true ∧ viewerParticipant = true ∧
        sameClan = false ∧ (attacker = true ∨ viewerAttacker = true) := by
  unfold relationBits
  by_cases ha : active = true <;> by_cases hp : participant = true <;>
    by_cases hva : viewerActive = true <;> by_cases hvp : viewerParticipant = true <;>
    by_cases hsc : sameClan = true <;> by_cases hatt : attacker = true <;>
    by_cases hvat : viewerAttacker = true <;>
    simp_all [C4Spec.Clan.bitSet, bitParticipant, bitAttacker, bitAlly, bitEnemy]
theorem relationBits_ally_iff (active participant attacker viewerActive viewerParticipant
    viewerAttacker sameClan : Bool) :
    C4Spec.Clan.bitSet (relationBits active participant attacker viewerActive viewerParticipant
        viewerAttacker sameClan) bitAlly = true ↔
      active = true ∧ participant = true ∧ viewerActive = true ∧ viewerParticipant = true ∧
        (sameClan = true ∨ (attacker = false ∧ viewerAttacker = false)) := by
  unfold relationBits
  by_cases ha : active = true <;> by_cases hp : participant = true <;>
    by_cases hva : viewerActive = true <;> by_cases hvp : viewerParticipant = true <;>
    by_cases hsc : sameClan = true <;> by_cases hatt : attacker = true <;>
    by_cases hvat : viewerAttacker = true <;>
    simp_all [C4Spec.Clan.bitSet, bitParticipant, bitAttacker, bitAlly, bitEnemy]

end C4Spec.Proofs.Siege
