import C4Spec.Shots

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Shots

open C4Spec.Shots

/-! Clean-room proofs for the C4 soulshot/spiritshot stock, compatibility, load/consume,
    melee discharge, grade flag and multiplier rules. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

theorem shotIdFor_known_values :
    shotIdFor .soulshot .none = 1835 ∧
      shotIdFor .soulshot .d = 1463 ∧
      shotIdFor .soulshot .c = 1464 ∧
      shotIdFor .soulshot .b = 1465 ∧
      shotIdFor .soulshot .a = 1466 ∧
      shotIdFor .soulshot .s = 1467 ∧
      shotIdFor .spiritshot .none = 2509 ∧
      shotIdFor .spiritshot .d = 2510 ∧
      shotIdFor .spiritshot .c = 2511 ∧
      shotIdFor .spiritshot .b = 2512 ∧
      shotIdFor .spiritshot .a = 2513 ∧
      shotIdFor .spiritshot .s = 2514 ∧
      shotIdFor .blessedSpiritshot .none = 3947 ∧
      shotIdFor .blessedSpiritshot .d = 3948 ∧
      shotIdFor .blessedSpiritshot .c = 3949 ∧
      shotIdFor .blessedSpiritshot .b = 3950 ∧
      shotIdFor .blessedSpiritshot .a = 3951 ∧
      shotIdFor .blessedSpiritshot .s = 3952 := by
  decide

theorem parseRank_known_values :
    parseRank "none" = .none ∧
      parseRank "bogus" = .none ∧
      parseRank "d" = .d ∧
      parseRank "D" = .d ∧
      parseRank "c" = .c ∧
      parseRank "b" = .b ∧
      parseRank "a" = .a ∧
      parseRank "s" = .s := by
  decide

theorem weaponShotCost_known_values :
    weaponShotCost .soulshot 2 3 = 2 ∧
      weaponShotCost .spiritshot 2 3 = 3 ∧
      weaponShotCost .blessedSpiritshot 2 3 = 3 ∧
      weaponShotCost .soulshot 0 0 = 0 := by
  decide

theorem compatible_exact_grade (kind : ShotKind) (rank : WeaponRank) :
    isCompatible kind (shotIdFor kind rank) rank = true := by
  cases kind <;> cases rank <;> decide

theorem compatible_cases :
    isCompatible .soulshot 1835 .none = true ∧
      isCompatible .soulshot 1835 .d = false ∧
      isCompatible .soulshot 1463 .d = true ∧
      isCompatible .soulshot 1463 .c = false ∧
      isCompatible .spiritshot 2510 .d = true ∧
      isCompatible .blessedSpiritshot 3950 .b = true ∧
      isCompatible .soulshot 5789 .none = true ∧
      isCompatible .soulshot 5789 .d = false ∧
      isCompatible .spiritshot 5790 .none = true ∧
      isCompatible .spiritshot 5790 .c = false ∧
      isCompatible .blessedSpiritshot 5790 .none = false := by
  decide

theorem actionShotKind_known :
    actionShotKind true 0 = some .spiritshot ∧
      actionShotKind true 1 = some .spiritshot ∧
      actionShotKind false 1 = some .soulshot ∧
      actionShotKind false 0 = none ∧
      actionShotKind false (-1) = none := by
  decide

theorem soulshotAttackFlags_known :
    soulshotAttackFlags true .none = 16 ∧
      soulshotAttackFlags true .d = 17 ∧
      soulshotAttackFlags true .c = 18 ∧
      soulshotAttackFlags true .b = 19 ∧
      soulshotAttackFlags true .a = 20 ∧
      soulshotAttackFlags true .s = 21 ∧
      soulshotAttackFlags false .s = 0 := by
  decide

theorem tryCharge_first_charge :
    tryCharge .soulshot 10 2 emptyLoaded =
      { charged := true, consumed := 2,
        state := { soulshot := true, spiritshot := false, blessed := false } } := by
  decide

theorem tryCharge_already_loaded :
    tryCharge .soulshot 8 2
        { soulshot := true, spiritshot := false, blessed := false } =
      { charged := false, consumed := 0,
        state := { soulshot := true, spiritshot := false, blessed := false } } := by
  decide

theorem tryCharge_insufficient :
    tryCharge .soulshot 1 2 emptyLoaded =
      { charged := false, consumed := 0, state := emptyLoaded } := by
  decide

theorem tryCharge_zero_cost :
    tryCharge .soulshot 5 0 emptyLoaded =
      { charged := false, consumed := 0, state := emptyLoaded } := by
  decide

theorem tryCharge_blessed :
    tryCharge .blessedSpiritshot 3 1 emptyLoaded =
      { charged := true, consumed := 1,
        state := { soulshot := false, spiritshot := true, blessed := true } } := by
  decide

theorem tryCharge_soulshot_state :
    (tryCharge .soulshot 10 2 emptyLoaded).state.soulshot = true ∧
      (tryCharge .soulshot 10 2 emptyLoaded).state.spiritshot = false ∧
      (tryCharge .soulshot 10 2 emptyLoaded).state.blessed = false := by
  decide

theorem tryCharge_consumed_le_owned (kind : ShotKind) (owned cost : Nat)
    (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).consumed ≤ owned := by
  unfold tryCharge
  by_cases h1 : loaded.isLoaded kind
  · simp [h1]
  · by_cases h2 : cost = 0
    · simp [h1, h2]
    · by_cases h3 : owned < cost
      · simp [h1, h2, h3]
      · simp [h1, h2, h3]
        omega

theorem tryCharge_charged_implies_loaded (kind : ShotKind) (owned cost : Nat)
    (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).charged = true →
      (tryCharge kind owned cost loaded).state.isLoaded kind = true := by
  intro h
  unfold tryCharge at h ⊢
  by_cases h1 : loaded.isLoaded kind
  · simp [h1] at h
  · by_cases h2 : cost = 0
    · simp [h1, h2] at h
    · by_cases h3 : owned < cost
      · simp [h1, h2, h3] at h
      · simp [h1, h2, h3]
        cases kind <;> simp [LoadedShots.setLoaded, LoadedShots.isLoaded]

theorem tryCharge_not_charged_consumed_zero (kind : ShotKind) (owned cost : Nat)
    (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).charged = false →
      (tryCharge kind owned cost loaded).consumed = 0 := by
  intro h
  unfold tryCharge at h ⊢
  by_cases h1 : loaded.isLoaded kind
  · simp [h1] at h ⊢
  · by_cases h2 : cost = 0
    · simp [h1, h2] at h ⊢
    · by_cases h3 : owned < cost
      · simp [h1, h2, h3] at h ⊢
      · simp [h1, h2, h3] at h

theorem tryCharge_not_charged_preserves_state (kind : ShotKind) (owned cost : Nat)
    (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).charged = false →
      (tryCharge kind owned cost loaded).state = loaded := by
  intro h
  unfold tryCharge at h ⊢
  by_cases h1 : loaded.isLoaded kind
  · simp [h1] at h ⊢
  · by_cases h2 : cost = 0
    · simp [h1, h2] at h ⊢
    · by_cases h3 : owned < cost
      · simp [h1, h2, h3] at h ⊢
      · simp [h1, h2, h3] at h

theorem tryCharge_already_loaded_preserves (kind : ShotKind) (owned cost : Nat)
    (loaded : LoadedShots) (h : loaded.isLoaded kind = true) :
    tryCharge kind owned cost loaded =
      { charged := false, consumed := 0, state := loaded } := by
  unfold tryCharge
  simp [h]

theorem meleeSwing_miss_discharges (l : LoadedShots) (h : l.soulshot = true) :
    (meleeSwing l false).used = false ∧
      (meleeSwing l false).discharged = true ∧
      (meleeSwing l false).state.soulshot = false := by
  simp [meleeSwing, h]

theorem meleeSwing_hit_uses (l : LoadedShots) (h : l.soulshot = true) :
    (meleeSwing l true).used = true ∧
      (meleeSwing l true).discharged = true ∧
      (meleeSwing l true).state.soulshot = false := by
  simp [meleeSwing, h]

theorem meleeSwing_used_implies (l : LoadedShots) (landed : Bool) :
    (meleeSwing l landed).used = true →
      landed = true ∧ (meleeSwing l landed).swung = true := by
  intro h
  cases landed <;> cases hs : l.soulshot <;> simp [meleeSwing, hs] at h ⊢

theorem meleeSwing_no_soulshot (l : LoadedShots) (landed : Bool)
    (h : l.soulshot = false) :
    (meleeSwing l landed).swung = false ∧
      (meleeSwing l landed).used = false ∧
      (meleeSwing l landed).discharged = false ∧
      (meleeSwing l landed).state = l := by
  simp [meleeSwing, h]

theorem meleeSwing_preserves_spiritshot (l : LoadedShots) (landed : Bool) :
    (meleeSwing l landed).state.spiritshot = l.spiritshot ∧
      (meleeSwing l landed).state.blessed = l.blessed := by
  rcases l with ⟨soul, spirit, blessed⟩
  cases soul <;> cases landed <;> simp [meleeSwing]

theorem clearForCast_magic (l : LoadedShots) :
    (l.clearForCast true).spiritshot = false ∧
      (l.clearForCast true).blessed = false ∧
      (l.clearForCast true).soulshot = l.soulshot := by
  simp [LoadedShots.clearForCast]

theorem clearForCast_physical (l : LoadedShots) :
    (l.clearForCast false).soulshot = false ∧
      (l.clearForCast false).spiritshot = l.spiritshot ∧
      (l.clearForCast false).blessed = l.blessed := by
  simp [LoadedShots.clearForCast]

theorem meleePAtkMul_known :
    meleePAtkMul true = 2 ∧ meleePAtkMul false = 1 := by
  constructor <;> rfl

theorem magicMAtkMul_known :
    magicMAtkMul false false = 1 ∧
      magicMAtkMul true false = 2 ∧
      magicMAtkMul true true = 4 := by
  refine ⟨?_, ?_, ?_⟩ <;> rfl

theorem healPowerMul_known :
    healPowerMul false false = 1 ∧
      healPowerMul true false = (13 : Rat) / 10 ∧
      healPowerMul true true = (3 : Rat) / 2 := by
  refine ⟨?_, ?_, ?_⟩ <;> rfl

theorem effectLandModifier_known :
    effectLandModifier false false false = 100 ∧
      effectLandModifier true false false = 150 ∧
      effectLandModifier false true false = 150 ∧
      effectLandModifier true true true = 200 := by
  decide

theorem castTimeMul_known :
    castTimeMul false = 1 ∧ castTimeMul true = (7 : Rat) / 10 := by
  constructor <;> rfl

theorem tryCharge_charged_iff (kind : ShotKind) (owned cost : Nat) (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).charged = true ↔
      loaded.isLoaded kind = false ∧ cost ≠ 0 ∧ cost ≤ owned := by
  unfold tryCharge
  by_cases h1 : loaded.isLoaded kind <;> by_cases h2 : cost = 0 <;>
    by_cases h3 : owned < cost <;> simp [h1, h2, h3]; omega

theorem tryCharge_consumed_eq (kind : ShotKind) (owned cost : Nat) (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).consumed =
      if (tryCharge kind owned cost loaded).charged = true then cost else 0 := by
  unfold tryCharge
  by_cases h1 : loaded.isLoaded kind <;> by_cases h2 : cost = 0 <;>
    by_cases h3 : owned < cost <;> simp [h1, h2, h3]

theorem meleeSwing_used_iff (loaded : LoadedShots) (landed : Bool) :
    (meleeSwing loaded landed).used = true ↔ landed = true ∧ loaded.soulshot = true := by
  unfold meleeSwing
  cases loaded.soulshot <;> cases landed <;> simp

theorem meleeSwing_state_eq (loaded : LoadedShots) (landed : Bool) :
    (meleeSwing loaded landed).state = { loaded with soulshot := false } := by
  unfold meleeSwing
  cases loaded with
  | mk soul sp bl => cases soul <;> cases landed <;> simp

theorem meleeSwing_swung_eq (loaded : LoadedShots) (landed : Bool) :
    (meleeSwing loaded landed).swung = loaded.soulshot := rfl

theorem meleePAtkMul_bounds (soulshot : Bool) :
    1 ≤ meleePAtkMul soulshot ∧ meleePAtkMul soulshot ≤ 2 := by
  cases soulshot <;> unfold meleePAtkMul <;> grind

theorem meleePAtkMul_ordering : meleePAtkMul false ≤ meleePAtkMul true := by
  unfold meleePAtkMul; grind

theorem magicMAtkMul_bounds (spiritshot blessed : Bool) :
    1 ≤ magicMAtkMul spiritshot blessed ∧ magicMAtkMul spiritshot blessed ≤ 4 := by
  cases spiritshot <;> cases blessed <;> unfold magicMAtkMul <;> grind

theorem magicMAtkMul_ordering :
    magicMAtkMul false false ≤ magicMAtkMul true false ∧
      magicMAtkMul true false ≤ magicMAtkMul false true ∧
      magicMAtkMul false true = magicMAtkMul true true := by
  unfold magicMAtkMul; grind

theorem healPowerMul_bounds (spiritshot blessed : Bool) :
    1 ≤ healPowerMul spiritshot blessed ∧ healPowerMul spiritshot blessed ≤ 3 / 2 := by
  cases spiritshot <;> cases blessed <;> unfold healPowerMul <;> grind

theorem healPowerMul_ordering :
    healPowerMul false false ≤ healPowerMul true false ∧
      healPowerMul true false ≤ healPowerMul false true := by
  unfold healPowerMul; grind

theorem effectLandModifier_bounds (soulshot spiritshot blessed : Bool) :
    100 ≤ effectLandModifier soulshot spiritshot blessed ∧
      effectLandModifier soulshot spiritshot blessed ≤ 200 := by
  cases soulshot <;> cases spiritshot <;> cases blessed <;> decide

theorem castTimeMul_bounds (spiritshot : Bool) :
    7 / 10 ≤ castTimeMul spiritshot ∧ castTimeMul spiritshot ≤ 1 := by
  cases spiritshot <;> unfold castTimeMul <;> grind

theorem castTimeMul_ordering : castTimeMul true ≤ castTimeMul false := by
  unfold castTimeMul; grind

theorem shot_damage_heal_multipliers_all_cases :
    meleePAtkMul false = 1 ∧ meleePAtkMul true = 2 ∧
      magicMAtkMul false false = 1 ∧ magicMAtkMul true false = 2 ∧
      magicMAtkMul false true = 4 ∧ magicMAtkMul true true = 4 ∧
      healPowerMul false false = 1 ∧ healPowerMul true false = 13 / 10 ∧
      healPowerMul false true = 3 / 2 ∧ healPowerMul true true = 3 / 2 ∧
      castTimeMul true = 7 / 10 ∧ castTimeMul false = 1 := by
  unfold meleePAtkMul magicMAtkMul healPowerMul castTimeMul; grind

theorem effectLandModifier_all_cases :
    effectLandModifier false false false = 100 ∧
      effectLandModifier true false false = 150 ∧
      effectLandModifier false true false = 150 ∧
      effectLandModifier true true false = 150 ∧
      effectLandModifier false false true = 200 ∧
      effectLandModifier true false true = 200 ∧
      effectLandModifier false true true = 200 ∧
      effectLandModifier true true true = 200 := by
  decide

theorem setLoaded_isLoaded (l : LoadedShots) (kind : ShotKind) :
    (l.setLoaded kind).isLoaded kind = true := by
  cases kind <;> simp [LoadedShots.setLoaded, LoadedShots.isLoaded]

theorem setLoaded_soulshot_preserves_spiritshot (l : LoadedShots) :
    ((l.setLoaded .soulshot).spiritshot = l.spiritshot) ∧
      ((l.setLoaded .soulshot).blessed = l.blessed) := by
  simp [LoadedShots.setLoaded]

theorem setLoaded_spiritshot_preserves_soulshot (l : LoadedShots) :
    (l.setLoaded .spiritshot).soulshot = l.soulshot ∧
      (l.setLoaded .blessedSpiritshot).soulshot = l.soulshot := by
  simp [LoadedShots.setLoaded]

theorem setLoaded_idempotent (l : LoadedShots) (kind : ShotKind) :
    (l.setLoaded kind).setLoaded kind = l.setLoaded kind := by
  cases kind <;> simp [LoadedShots.setLoaded]

theorem setLoaded_known :
    emptyLoaded.setLoaded .soulshot = { soulshot := true, spiritshot := false, blessed := false } ∧
      emptyLoaded.setLoaded .spiritshot = { soulshot := false, spiritshot := true, blessed := false } ∧
      emptyLoaded.setLoaded .blessedSpiritshot = { soulshot := false, spiritshot := true, blessed := true } ∧
      ({ soulshot := false, spiritshot := true, blessed := true } : LoadedShots).setLoaded .soulshot =
        { soulshot := true, spiritshot := true, blessed := true } := by
  decide

theorem tryCharge_not_charged_state_eq (kind : ShotKind) (owned cost : Nat) (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).charged = false →
      (tryCharge kind owned cost loaded).state = loaded := by
  unfold tryCharge
  by_cases h1 : loaded.isLoaded kind <;> by_cases h2 : cost = 0 <;>
    by_cases h3 : owned < cost <;> simp [h1, h2, h3]

theorem tryCharge_charged_state_eq (kind : ShotKind) (owned cost : Nat) (loaded : LoadedShots) :
    (tryCharge kind owned cost loaded).charged = true →
      (tryCharge kind owned cost loaded).state = loaded.setLoaded kind := by
  unfold tryCharge
  by_cases h1 : loaded.isLoaded kind <;> by_cases h2 : cost = 0 <;>
    by_cases h3 : owned < cost <;> simp [h1, h2, h3]

theorem tryCharge_state_known :
    (tryCharge .soulshot 10 1 emptyLoaded).state =
        { soulshot := true, spiritshot := false, blessed := false } ∧
      (tryCharge .soulshot 10 1 { soulshot := true, spiritshot := true, blessed := false }).state =
        { soulshot := true, spiritshot := true, blessed := false } ∧
      (tryCharge .spiritshot 10 1 emptyLoaded).state =
        { soulshot := false, spiritshot := true, blessed := false } ∧
      (tryCharge .blessedSpiritshot 10 1 emptyLoaded).state =
        { soulshot := false, spiritshot := true, blessed := true } := by
  decide

/-! ## General compatibility, action selection, weapon cost and flag characterization -/

theorem shotIdFor_eq_iff (kind1 kind2 : ShotKind) (rank1 rank2 : WeaponRank) :
    shotIdFor kind1 rank1 = shotIdFor kind2 rank2 ↔
      kind1 = kind2 ∧ rank1 = rank2 := by
  cases kind1 <;> cases rank1 <;> cases kind2 <;> cases rank2 <;> decide

theorem shotIdFor_injective {kind1 kind2 : ShotKind} {rank1 rank2 : WeaponRank}
    (h : shotIdFor kind1 rank1 = shotIdFor kind2 rank2) :
    kind1 = kind2 ∧ rank1 = rank2 :=
  (shotIdFor_eq_iff kind1 kind2 rank1 rank2).mp h

theorem shotIdFor_positive (kind : ShotKind) (rank : WeaponRank) :
    0 < shotIdFor kind rank := by
  cases kind <;> cases rank <;> decide

theorem beginnerId_eq_some_iff (kind : ShotKind) (id : Nat) :
    beginnerId kind = some id ↔
      (kind = .soulshot ∧ id = 5789) ∨ (kind = .spiritshot ∧ id = 5790) := by
  cases kind <;> simp [beginnerId, eq_comm]

theorem beginnerId_eq_none_iff (kind : ShotKind) :
    beginnerId kind = none ↔ kind = .blessedSpiritshot := by
  cases kind <;> decide

theorem beginnerId_positive {kind : ShotKind} {id : Nat}
    (h : beginnerId kind = some id) : 0 < id := by
  rw [beginnerId_eq_some_iff] at h
  rcases h with ⟨_, rfl⟩ | ⟨_, rfl⟩ <;> decide

theorem isCompatible_iff (kind : ShotKind) (id : Nat) (rank : WeaponRank) :
    isCompatible kind id rank = true ↔
      id = shotIdFor kind rank ∨
        (rank = .none ∧ beginnerId kind = some id) := by
  unfold isCompatible
  by_cases h1 : shotIdFor kind rank = id
  · simp [h1]
  · have h1' : id ≠ shotIdFor kind rank := fun h => h1 h.symm
    by_cases h2 : rank = .none
    · subst h2
      simp [h1, h1']
    · simp [h1, h1', h2]

theorem isCompatible_rank_ne_none_iff (kind : ShotKind) (id : Nat)
    (rank : WeaponRank) (h : rank ≠ .none) :
    isCompatible kind id rank = true ↔ id = shotIdFor kind rank := by
  rw [isCompatible_iff]
  simp [h]

theorem isCompatible_beginner_iff (kind : ShotKind) (id : Nat) :
    isCompatible kind id .none = true ↔
      id = shotIdFor kind .none ∨ beginnerId kind = some id := by
  rw [isCompatible_iff]
  simp

theorem isCompatible_false_iff (kind : ShotKind) (id : Nat) (rank : WeaponRank) :
    isCompatible kind id rank = false ↔
      id ≠ shotIdFor kind rank ∧
        ¬(rank = .none ∧ beginnerId kind = some id) := by
  rw [Bool.eq_false_iff]
  simp [isCompatible_iff, not_or]

theorem isCompatible_id_positive {kind : ShotKind} {id : Nat}
    {rank : WeaponRank} (h : isCompatible kind id rank = true) : 0 < id := by
  rw [isCompatible_iff] at h
  rcases h with h1 | ⟨_, h2⟩
  · rw [h1]
    exact shotIdFor_positive kind rank
  · exact beginnerId_positive h2

theorem actionShotKind_eq_spiritshot_iff (magic : Bool) (ssBoost : Int) :
    actionShotKind magic ssBoost = some .spiritshot ↔ magic = true := by
  unfold actionShotKind
  cases magic
  · by_cases h : ssBoost ≤ 0 <;> simp [h]
  · simp

theorem actionShotKind_eq_soulshot_iff (magic : Bool) (ssBoost : Int) :
    actionShotKind magic ssBoost = some .soulshot ↔
      magic = false ∧ 0 < ssBoost := by
  unfold actionShotKind
  cases magic
  · by_cases h : ssBoost ≤ 0
    · simp [h]
    · simp [h]
      omega
  · simp

theorem actionShotKind_eq_none_iff (magic : Bool) (ssBoost : Int) :
    actionShotKind magic ssBoost = none ↔ magic = false ∧ ssBoost ≤ 0 := by
  unfold actionShotKind
  cases magic
  · by_cases h : ssBoost ≤ 0 <;> simp [h]
  · simp

theorem actionShotKind_ne_blessedSpiritshot (magic : Bool) (ssBoost : Int) :
    actionShotKind magic ssBoost ≠ some .blessedSpiritshot := by
  unfold actionShotKind
  cases magic
  · by_cases h : ssBoost ≤ 0 <;> simp [h]
  · simp

theorem actionShotKind_eq_some_iff (magic : Bool) (ssBoost : Int)
    (kind : ShotKind) :
    actionShotKind magic ssBoost = some kind ↔
      (magic = true ∧ kind = .spiritshot) ∨
        (magic = false ∧ 0 < ssBoost ∧ kind = .soulshot) := by
  cases kind
  · rw [actionShotKind_eq_soulshot_iff]
    cases magic <;> simp
  · rw [actionShotKind_eq_spiritshot_iff]
    cases magic <;> simp
  · constructor
    · intro h
      exact absurd h (actionShotKind_ne_blessedSpiritshot magic ssBoost)
    · rintro (⟨_, hk⟩ | ⟨_, _, hk⟩) <;> cases hk

theorem weaponShotCost_soulshot (soulshots spiritshots : Nat) :
    weaponShotCost .soulshot soulshots spiritshots = soulshots := rfl

theorem weaponShotCost_spiritshot (soulshots spiritshots : Nat) :
    weaponShotCost .spiritshot soulshots spiritshots = spiritshots := rfl

theorem weaponShotCost_blessedSpiritshot (soulshots spiritshots : Nat) :
    weaponShotCost .blessedSpiritshot soulshots spiritshots = spiritshots := rfl

theorem weaponShotCost_eq (kind : ShotKind) (soulshots spiritshots : Nat) :
    weaponShotCost kind soulshots spiritshots =
      if kind = .soulshot then soulshots else spiritshots := by
  cases kind <;> rfl

theorem weaponShotCost_eq_iff (kind : ShotKind) (soulshots spiritshots value : Nat) :
    weaponShotCost kind soulshots spiritshots = value ↔
      (kind = .soulshot ∧ value = soulshots) ∨
        (kind ≠ .soulshot ∧ value = spiritshots) := by
  cases kind <;> simp [weaponShotCost, eq_comm]

theorem weaponShotCost_positive_iff (kind : ShotKind)
    (soulshots spiritshots : Nat) :
    0 < weaponShotCost kind soulshots spiritshots ↔
      (kind = .soulshot ∧ 0 < soulshots) ∨
        (kind ≠ .soulshot ∧ 0 < spiritshots) := by
  cases kind <;> simp [weaponShotCost]

theorem weaponShotCost_zero_iff (kind : ShotKind)
    (soulshots spiritshots : Nat) :
    weaponShotCost kind soulshots spiritshots = 0 ↔
      (kind = .soulshot ∧ soulshots = 0) ∨
        (kind ≠ .soulshot ∧ spiritshots = 0) := by
  cases kind <;> simp [weaponShotCost]

theorem gradeFlag_eq_iff (rank1 rank2 : WeaponRank) :
    gradeFlag rank1 = gradeFlag rank2 ↔ rank1 = rank2 := by
  cases rank1 <;> cases rank2 <;> decide

theorem gradeFlag_injective {rank1 rank2 : WeaponRank}
    (h : gradeFlag rank1 = gradeFlag rank2) : rank1 = rank2 :=
  (gradeFlag_eq_iff rank1 rank2).mp h

theorem gradeFlag_le_five (rank : WeaponRank) : gradeFlag rank ≤ 5 := by
  cases rank <;> decide

theorem soulshotAttackFlags_true_eq (rank : WeaponRank) :
    soulshotAttackFlags true rank = 16 + gradeFlag rank := rfl

theorem soulshotAttackFlags_false_eq (rank : WeaponRank) :
    soulshotAttackFlags false rank = 0 := rfl

theorem soulshotAttackFlags_eq_zero_iff (used : Bool) (rank : WeaponRank) :
    soulshotAttackFlags used rank = 0 ↔ used = false := by
  cases used
  · simp [soulshotAttackFlags]
  · cases rank <;> simp [soulshotAttackFlags, gradeFlag]

theorem soulshotAttackFlags_eq_used_plus_grade_iff (used : Bool)
    (rank : WeaponRank) :
    soulshotAttackFlags used rank = 16 + gradeFlag rank ↔ used = true := by
  cases used
  · cases rank <;> simp [soulshotAttackFlags, gradeFlag]
  · simp [soulshotAttackFlags]

theorem soulshotAttackFlags_bounds (used : Bool) (rank : WeaponRank) :
    (used = true → 16 ≤ soulshotAttackFlags used rank ∧
        soulshotAttackFlags used rank ≤ 21) ∧
      (used = false → soulshotAttackFlags used rank = 0) := by
  cases used
  · simp [soulshotAttackFlags]
  · constructor
    · intro _
      have h := gradeFlag_le_five rank
      simp [soulshotAttackFlags]
      omega
    · intro h
      cases h

theorem soulshotAttackFlags_eq_iff (used1 used2 : Bool)
    (rank1 rank2 : WeaponRank) :
    soulshotAttackFlags used1 rank1 = soulshotAttackFlags used2 rank2 ↔
      (used1 = false ∧ used2 = false) ∨
        (used1 = true ∧ used2 = true ∧ rank1 = rank2) := by
  cases used1 <;> cases rank1 <;> cases used2 <;> cases rank2 <;> decide

end C4Spec.Proofs.Shots
