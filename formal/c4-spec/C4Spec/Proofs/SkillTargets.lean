import C4Spec.SkillTargets

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.SkillTargets

open C4Spec.SkillTargets
open C4Spec.Rewards
open C4Spec.Rounding

/-! Clean-room proofs for skill targeting, aggro, recall, lethal, NPC-cast
    pipeline and item-skill rules. -/

/-! ### Skill targeting -/

theorem hitsArea_known :
    hitsArea "area" = true ∧ hitsArea "front_area" = true ∧ hitsArea "aura" = true ∧
      hitsArea "self" = false ∧ hitsArea "party" = false ∧ hitsArea "ally" = false ∧
      hitsArea "corpse_ally" = false ∧ hitsArea "target" = false ∧ hitsArea "enemy" = false := by
  decide

def actors6 : List Actor :=
  [ { id := 1, x := 0, y := 0, party := true, alive := true },
    { id := 2, x := 100, y := 0, party := true, alive := true },
    { id := 3, x := 900, y := 0, party := true, alive := true },
    { id := 4, x := 0, y := 0, party := true, alive := false },
    { id := 10, x := 50, y := 0, enemy := true, alive := true },
    { id := 11, x := 500, y := 0, enemy := true, alive := true } ]

def casterAt0 : Caster := { x := 0, y := 0 }
def casterBehind : Caster := { x := 0, y := 0, headingX := -1 }

theorem targets_known :
    resolveTargets "area" 100 casterAt0 actors6 = [10] ∧
      resolveTargets "area" 600 casterAt0 actors6 = [10, 11] ∧
      resolveTargets "front_area" 100 casterAt0 actors6 = [10] ∧
      resolveTargets "front_area" 100 casterBehind actors6 = [] ∧
      resolveTargets "party" 200 casterAt0 actors6 = [1, 2] ∧
      resolveTargets "party" 0 casterAt0 actors6 = [1, 2, 3] := by
  decide

theorem insertNat_mem (x : Nat) (l : List Nat) (y : Nat) :
    y ∈ insertNat x l ↔ y = x ∨ y ∈ l := by
  induction l with
  | nil => simp [insertNat]
  | cons z zs ih =>
      unfold insertNat
      by_cases h : x ≤ z
      · simp [h, ih, List.mem_cons, or_assoc, or_left_comm, or_comm]
      · simp [h, ih, List.mem_cons, or_assoc, or_left_comm, or_comm]

theorem sortNats_mem (l : List Nat) (y : Nat) : y ∈ sortNats l ↔ y ∈ l := by
  induction l with
  | nil => simp [sortNats]
  | cons x xs ih =>
      simp only [sortNats, insertNat_mem, ih, List.mem_cons]

theorem mem_resolveTargets (kind : String) (r : Nat) (c : Caster) (actors : List Actor)
    (id : Nat) :
    id ∈ resolveTargets kind r c actors ↔
      ∃ a ∈ actors, a.id = id ∧
        (targetKindOk kind a && withinRadius kind r c a && frontOk kind c a) = true := by
  unfold resolveTargets
  rw [sortNats_mem, List.mem_map]
  constructor
  · rintro ⟨a, ha, hida⟩
    exact ⟨a, (List.mem_filter.mp ha).1, hida, (List.mem_filter.mp ha).2⟩
  · rintro ⟨a, ha, hida, hp⟩
    exact ⟨a, (List.mem_filter.mpr ⟨ha, hp⟩), hida⟩

theorem resolveTargets_subset_actors (kind : String) (r : Nat) (c : Caster)
    (actors : List Actor) (id : Nat) (h : id ∈ resolveTargets kind r c actors) :
    ∃ a ∈ actors, a.id = id := by
  rcases (mem_resolveTargets kind r c actors id).mp h with ⟨a, ha, hid, _⟩
  exact ⟨a, ha, hid⟩

theorem withinRadius_mono (kind : String) (r1 r2 : Nat) (c : Caster) (a : Actor)
    (h0 : 0 < r1) (hle : r1 ≤ r2) (h : withinRadius kind r1 c a = true) :
    withinRadius kind r2 c a = true := by
  unfold withinRadius at h ⊢
  have hr1 : r1 ≠ 0 := by omega
  have hr2 : r2 ≠ 0 := by omega
  rw [if_neg hr1] at h
  rw [if_neg hr2]
  simp only [decide_eq_true_eq] at h ⊢
  exact Nat.le_trans h (Nat.mul_le_mul hle hle)

theorem front_area_subset_area (r : Nat) (c : Caster) (actors : List Actor) (id : Nat)
    (h : id ∈ resolveTargets "front_area" r c actors) :
    id ∈ resolveTargets "area" r c actors := by
  rw [mem_resolveTargets] at h ⊢
  rcases h with ⟨a, ha, hid, hp⟩
  refine ⟨a, ha, hid, ?_⟩
  simp only [Bool.and_eq_true_iff] at hp ⊢
  rcases hp with ⟨⟨hk, hr⟩, hf⟩
  have hk' : targetKindOk "area" a = true := hk
  refine ⟨⟨hk', hr⟩, ?_⟩
  unfold frontOk
  rw [if_neg (by decide : ("area" : String) ≠ "front_area")]

theorem area_targets_enemy_only (kind : String) (r : Nat) (c : Caster)
    (actors : List Actor) (id : Nat) (hk : kind = "area" ∨ kind = "aura" ∨ kind = "front_area")
    (h : id ∈ resolveTargets kind r c actors) :
    ∃ a ∈ actors, a.id = id ∧ a.enemy = true ∧ a.alive = true := by
  rw [mem_resolveTargets] at h
  rcases h with ⟨a, ha, hid, hp⟩
  simp only [Bool.and_eq_true_iff] at hp
  have hk' : targetKindOk kind a = true := hp.1.1
  rcases hk with rfl | rfl | rfl
  · simp only [targetKindOk, Bool.and_eq_true_iff] at hk'
    exact ⟨a, ha, hid, hk'.2, hk'.1⟩
  · simp only [targetKindOk, Bool.and_eq_true_iff] at hk'
    exact ⟨a, ha, hid, hk'.2, hk'.1⟩
  · simp only [targetKindOk, Bool.and_eq_true_iff] at hk'
    exact ⟨a, ha, hid, hk'.2, hk'.1⟩

theorem party_targets_party_only (r : Nat) (c : Caster) (actors : List Actor) (id : Nat)
    (h : id ∈ resolveTargets "party" r c actors) :
    ∃ a ∈ actors, a.id = id ∧ a.party = true ∧ a.alive = true := by
  rw [mem_resolveTargets] at h
  rcases h with ⟨a, ha, hid, hp⟩
  simp only [Bool.and_eq_true_iff] at hp
  have hk' : targetKindOk "party" a = true := hp.1.1
  simp only [targetKindOk, Bool.and_eq_true_iff] at hk'
  exact ⟨a, ha, hid, hk'.2, hk'.1⟩

theorem party_zero_radius_all_alive (c : Caster) (actors : List Actor) :
    resolveTargets "party" 0 c actors =
      sortNats ((actors.filter (fun a => a.alive && a.party)).map (fun a => a.id)) := by
  unfold resolveTargets
  have hne : ("party" : String) ≠ "front_area" := by decide
  have hf : (fun a : Actor => targetKindOk "party" a && withinRadius "party" 0 c a &&
      frontOk "party" c a) = (fun a : Actor => a.alive && a.party) := by
    funext a
    have hfront : frontOk "party" c a = true := by unfold frontOk; rw [if_neg hne]
    have hwr : withinRadius "party" 0 c a = true := by unfold withinRadius; simp
    rw [hfront, hwr]
    unfold targetKindOk
    simp
  rw [hf]

/-! ### Aggro -/

theorem aggroHate_known :
    aggroHate 10 1 = 187 ∧ aggroHate 100 20 = 555 ∧ aggroHate 150 43 = 450 ∧
      aggroHate 500 78 = 882 ∧ aggroHate 0 20 = 0 := by
  decide

theorem aggroHate_zero_points (l : Nat) : aggroHate 0 l = 0 := by
  unfold aggroHate; simp

theorem aggroHate_mono_points (l p1 p2 : Nat) (h : p1 ≤ p2) :
    aggroHate p1 l ≤ aggroHate p2 l := by
  unfold aggroHate
  exact Nat.div_le_div_right (Nat.mul_le_mul_left 150 h)

theorem aggroHate_le_scaled (p l : Nat) : aggroHate p l ≤ 150 * p := by
  unfold aggroHate; exact Nat.div_le_self _ _

theorem aggroDamageHate_known :
    aggroDamageHate 100 = 100 ∧ aggroDamageHate (-5) = 0 ∧ aggroDamageHate 0 = 0 := by
  decide

theorem aggroDamageHate_nonneg (p : Int) : 0 ≤ aggroDamageHate p := by
  unfold aggroDamageHate; split <;> omega

theorem aggroReduce_known :
    aggroReduce 120 50 = 70 ∧ aggroReduce 40 100 = 0 ∧ aggroReduce 40 0 = 0 := by
  decide

theorem aggroReduce_zero_clears (c : Nat) : aggroReduce c 0 = 0 := by
  unfold aggroReduce; simp

theorem aggroReduce_saturates (c r : Nat) (h : c ≤ r) : aggroReduce c r = 0 := by
  unfold aggroReduce
  by_cases hr : r = 0
  · simp [hr]
  · simp [hr]; omega

theorem aggroReduce_le (c r : Nat) : aggroReduce c r ≤ c := by
  unfold aggroReduce; split <;> omega

theorem provokesNpc_known :
    provokesNpc "enemy" "target" "effect" = true ∧
      provokesNpc "enemy" "target" "aggroRemove" = false ∧
      provokesNpc "enemy" "target" "aggroReduce" = false ∧
      provokesNpc "enemy" "target" "aggroReduceChar" = false ∧
      provokesNpc "enemy" "target" "blow" = false ∧
      provokesNpc "self" "self" "effect" = false ∧
      provokesNpc "ally" "party" "effect" = false := by
  decide

theorem provokesNpc_iff (t s k : String) :
    provokesNpc t s k = true ↔ t = "enemy" ∧ s = "target" ∧ k = "effect" := by
  unfold provokesNpc
  constructor
  · intro h
    simp only [Bool.and_eq_true_iff, beq_iff_eq] at h
    exact ⟨h.1.1, h.1.2, h.2⟩
  · rintro ⟨rfl, rfl, rfl⟩; decide

/-! ### Recall / escape -/

theorem recall_known :
    recallOutcome "Town" { hasSession := true, alive := true, karma := 0 } =
        { allowed := true, destination := some "town", reason := none } ∧
      recallOutcome "Town" { hasSession := true, alive := true, karma := 100 } =
        { allowed := true, destination := some "pk_point", reason := none } ∧
      recallOutcome "ClanHall" { hasSession := true, alive := true, hasClanHall := true } =
        { allowed := true, destination := some "clan_hall", reason := none } ∧
      recallOutcome "ClanHall" { hasSession := true, alive := true, hasClanHall := false } =
        { allowed := true, destination := some "town", reason := some "no_clan_hall_fallback" } ∧
      recallOutcome "Castle" { hasSession := true, alive := true, hasCastle := true } =
        { allowed := true, destination := some "castle", reason := none } ∧
      recallOutcome "Castle" { hasSession := true, alive := true, hasCastle := false } =
        { allowed := true, destination := some "town", reason := some "no_castle_fallback" } := by
  decide

theorem recall_gates_known :
    recallOutcome "Town" { hasSession := true, alive := false } =
        { allowed := false, destination := none, reason := some "dead" } ∧
      recallOutcome "Town" { hasSession := true, alive := true, privateStore := true } =
        { allowed := false, destination := none, reason := some "private_store" } ∧
      recallOutcome "Town" { hasSession := true, alive := true, olympiad := true } =
        { allowed := false, destination := none, reason := some "olympiad" } ∧
      recallOutcome "Town" { hasSession := false } =
        { allowed := false, destination := none, reason := some "no_session" } ∧
      recallOutcome "Dungeon" { hasSession := true, alive := true } =
        { allowed := false, destination := none, reason := some "teleport_where" } := by
  decide

theorem recall_no_session_first (w : String) (s : RecallState) :
    recallOutcome w { s with hasSession := false } =
      { allowed := false, destination := none, reason := some "no_session" } := by
  unfold recallOutcome; simp

theorem recall_dead_gate (w : String) (s : RecallState)
    (h1 : s.hasSession = true) (h : s.alive = false) :
    recallOutcome w s = { allowed := false, destination := none, reason := some "dead" } := by
  unfold recallOutcome; simp [h1, h]

theorem recall_private_store_gate (w : String) (s : RecallState)
    (h1 : s.hasSession = true) (h2 : s.alive = true) (h : s.privateStore = true) :
    recallOutcome w s = { allowed := false, destination := none, reason := some "private_store" } := by
  unfold recallOutcome; simp [h1, h2, h]

theorem recall_olympiad_gate (w : String) (s : RecallState)
    (h1 : s.hasSession = true) (h2 : s.alive = true) (h3 : s.privateStore = false)
    (h : s.olympiad = true) :
    recallOutcome w s = { allowed := false, destination := none, reason := some "olympiad" } := by
  unfold recallOutcome; simp [h1, h2, h3, h]

theorem recall_town_karma (s : RecallState) (h1 : s.hasSession = true) (h2 : s.alive = true)
    (h3 : s.privateStore = false) (h4 : s.olympiad = false) :
    recallOutcome "Town" s =
      (if 0 < s.karma then { allowed := true, destination := some "pk_point", reason := none }
       else { allowed := true, destination := some "town", reason := none }) := by
  unfold recallOutcome; simp [h1, h2, h3, h4]

/-! ### Lethal strike -/

theorem lethalChance_known :
    lethalChance 40 48 60 = 5 / 3 ∧ lethalChance 10 10 0 = 2 ∧
      lethalChance 40 40 0 = 2 ∧ lethalChance 40 80 0 = 1 := by
  unfold lethalChance; grind

def liLethal : LethalInput := { attackerLevel := 40, targetLevel := 48, magicLevel := 60, maxHp := 1000, hp := 500, cp := 200, roll := 0.01, sourceFormula := true }
def liMiss : LethalInput := { attackerLevel := 10, targetLevel := 10, magicLevel := 0, maxHp := 1000, hp := 500, cp := 200, roll := 0.99, sourceFormula := true }
def liGuarded : LethalInput := { attackerLevel := 40, targetLevel := 48, magicLevel := 60, maxHp := 1000, hp := 500, cp := 200, roll := 0.01, sourceFormula := true, guarded := true }
def liHp1 : LethalInput := { attackerLevel := 40, targetLevel := 48, magicLevel := 60, maxHp := 1000, hp := 1, cp := 200, roll := 0.01, sourceFormula := true }
def liKill : LethalInput := { attackerLevel := 40, targetLevel := 40, magicLevel := 0, maxHp := 1000, hp := 500, cp := 200, roll := 0.4, killChance := 50 }
def liHalfOdd : LethalInput := { attackerLevel := 40, targetLevel := 40, magicLevel := 0, maxHp := 1001, hp := 500, cp := 200, roll := 0.5, halfKillChance := 60 }
def liHalfEven : LethalInput := { attackerLevel := 40, targetLevel := 40, magicLevel := 0, maxHp := 1000, hp := 500, cp := 200, roll := 0.5, halfKillChance := 60 }

theorem lethal_strike_lethal_known :
    lethalStrike liLethal = { hpAfter := 1, cpAfter := 1, kind := some .lethal } := by
  unfold lethalStrike liLethal
  have hc : lethalChance 40 48 60 > (0.01 : Rat) * 100 := by
    rw [lethalChance_known.1]; grind
  simp [hc]

theorem lethal_strike_miss_known :
    lethalStrike liMiss = { hpAfter := 500, cpAfter := 200, kind := none } := by
  unfold lethalStrike liMiss
  have hc : ¬ lethalChance 10 10 0 > (0.99 : Rat) * 100 := by
    rw [lethalChance_known.2.1]; grind
  simp [hc]

theorem lethal_strike_guarded_known :
    lethalStrike liGuarded = { hpAfter := 500, cpAfter := 200, kind := none } := by
  unfold lethalStrike liGuarded; simp

theorem lethal_strike_hp1_known :
    lethalStrike liHp1 = { hpAfter := 1, cpAfter := 200, kind := none } := by
  unfold lethalStrike liHp1; simp

theorem lethal_strike_kill_known :
    lethalStrike liKill = { hpAfter := 1, cpAfter := 200, kind := some .kill } := by
  unfold lethalStrike liKill; simp; grind

theorem lethal_strike_half_known :
    lethalStrike liHalfOdd = { hpAfter := 500, cpAfter := 200, kind := some .half } ∧
      lethalStrike liHalfEven = { hpAfter := 500, cpAfter := 200, kind := some .half } := by
  constructor
  · unfold lethalStrike liHalfOdd; simp; grind
  · unfold lethalStrike liHalfEven; simp; grind

theorem lethal_no_proc_keeps_state (i : LethalInput) (h : i.maxHp ≤ 1 ∨ i.hp ≤ 1) :
    lethalStrike i = { hpAfter := i.hp, cpAfter := i.cp, kind := none } := by
  unfold lethalStrike; simp [h]

theorem lethal_guarded_no_proc (i : LethalInput) (hg : i.guarded = true) (hs : i.sourceFormula = true)
    (hgt : 1 < i.maxHp) (hht : 1 < i.hp) :
    lethalStrike i = { hpAfter := i.hp, cpAfter := i.cp, kind := none } := by
  unfold lethalStrike; simp [hg, hs]

/-! ### NPC cast pipeline -/

theorem npcSkillKind_known :
    npcSkillKind "attack" = .attack ∧ npcSkillKind "effect" = .effect ∧
      npcSkillKind "damageEffect" = .damageEffect ∧ npcSkillKind "heal" = .heal ∧
      npcSkillKind "passive" = .passive ∧ npcSkillKind "weird" = .other := by
  decide

theorem npcStage_index_bounds (s : NpcCastStage) : npcStageIndex s ≤ 7 := by
  cases s <;> decide

theorem npcStage_advance_order (cur next : NpcCastStage)
    (h : npcStageAdvance cur next = true) (hcur : cur ≠ .aborted) (hnext : next ≠ .aborted) :
    npcStageIndex cur < npcStageIndex next := by
  cases cur <;> cases next <;> simp_all [npcStageAdvance, npcStageIndex]

theorem npcStage_abort_before_land (cur : NpcCastStage) :
    npcStageAdvance cur .aborted = true ↔ npcStageIndex cur ≤ 4 := by
  cases cur <;> decide

theorem npcStage_applied_final (next : NpcCastStage) :
    npcStageAdvance .applied next = false := by
  cases next <;> rfl

/-! ### Item-skill catalog and consumption -/

theorem itemSkill_lookup_known :
    (lookupItemSkill 729).map (fun d => d.skillId) = some 2006 ∧
      (lookupItemSkill 1060).map (fun d => d.skillId) = some 2031 ∧
      (lookupItemSkill 5587).map (fun d => d.skillId) = some 2149 ∧
      lookupItemSkill 65 = none ∧
      lookupItemSkill 725 = none ∧
      lookupItemSkill 726 = none ∧
      lookupItemSkill 727 = none ∧
      lookupItemSkill 728 = none ∧
      lookupItemSkill 1062 = none ∧
      lookupItemSkill 9999 = none := by
  decide

theorem itemSkill_catalog_ids_unique :
    itemSkillCatalog.map (fun d => d.selfId) =
      [729, 736, 737, 1060, 1061, 1538, 1539, 1540, 5587] := by
  decide

theorem itemSkill_catalog_consume_all :
    itemSkillCatalog.all (fun d => d.consume && decide (0 < d.skillId)) = true := by
  decide

theorem itemConsume_known :
    itemConsume true 1 = { consumed := 1, remaining := 0 } ∧
      itemConsume false 1 = { consumed := 0, remaining := 1 } ∧
      itemConsume true 0 = { consumed := 0, remaining := 0 } := by
  decide

theorem itemConsume_conservation (success : Bool) (owned : Nat) :
    (itemConsume success owned).consumed + (itemConsume success owned).remaining = owned := by
  unfold itemConsume
  by_cases h : success = true ∧ 0 < owned
  · have hc : (success && decide (0 < owned)) = true := by simp [h.1, h.2]
    simp [hc]; omega
  · have hc : ¬ (success && decide (0 < owned)) = true := by
      intro hh; rw [Bool.and_eq_true_iff, decide_eq_true_eq] at hh; exact h ⟨hh.1, hh.2⟩
    simp [hc]

theorem itemConsume_fail_preserves (owned : Nat) :
    itemConsume false owned = { consumed := 0, remaining := owned } := by
  unfold itemConsume; simp

theorem itemConsume_at_most_one (success : Bool) (owned : Nat) :
    (itemConsume success owned).consumed ≤ 1 := by
  unfold itemConsume
  by_cases h : success = true ∧ 0 < owned
  · have hc : (success && decide (0 < owned)) = true := by simp [h.1, h.2]
    simp [hc]
  · have hc : ¬ (success && decide (0 < owned)) = true := by
      intro hh; rw [Bool.and_eq_true_iff, decide_eq_true_eq] at hh; exact h ⟨hh.1, hh.2⟩
    simp [hc]

theorem hotPotion_known :
    hotPotionTotal 5 = 40 ∧ hotPotionIntervalMs = 3000 ∧ hotPotionTickHeal = 8 ∧
      hotPotionTotal 0 = 0 := by
  decide

theorem hotPotionTotal_mono_ticks (t1 t2 : Nat) (h : t1 ≤ t2) :
    hotPotionTotal t1 ≤ hotPotionTotal t2 := by
  unfold hotPotionTotal; exact Nat.mul_le_mul_left 8 h

end C4Spec.Proofs.SkillTargets
