import C4Spec.Movement
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Movement

open C4Spec.Movement

/-! Clean-room proofs for the `ValidatePosition` movement gates and the C4
    fall-damage / underground-snap models. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

theorem rat_floor_eq_of_bounds {a : Rat} {k : Int}
    (hlo : (k : Rat) ≤ a) (hhi : a < ((k + 1 : Int) : Rat)) : Rat.floor a = k := by
  have h1 : k ≤ Rat.floor a := (Rat.le_floor_iff).mpr (by simpa using hlo)
  have h2 : Rat.floor a < k + 1 := (Rat.floor_lt_iff).mpr (by simpa using hhi)
  omega

theorem rat_floor_zero : Rat.floor (0 : Rat) = 0 := by
  apply rat_floor_eq_of_bounds (k := 0) <;> grind

theorem fallHeight_eq : fallHeight = 333 := rfl

theorem fallThroughTolerance_eq : fallThroughTolerance = 100 := rfl

theorem fallingValidationDelayMs_eq : fallingValidationDelayMs = 10000 := rfl

theorem immobileXyTolerance_eq : immobileXyTolerance = 16 := rfl

theorem immobileZTolerance_eq : immobileZTolerance = 64 := rfl

theorem fallApplies_iff (height : Nat) (hasGeodata : Bool) :
    fallApplies height hasGeodata = (hasGeodata && decide (333 < height)) := rfl

theorem fallApplies_height_le (height : Nat) (hasGeodata : Bool) (hle : height ≤ 333) :
    fallApplies height hasGeodata = false := by
  unfold fallApplies fallHeight
  rw [decide_eq_false (Nat.not_lt.mpr hle)]
  cases hasGeodata <;> rfl

theorem fallApplies_height_334 : fallApplies 334 true = true := by decide

theorem fallApplies_no_geodata (height : Nat) : fallApplies height false = false := by
  simp [fallApplies]

theorem fallDamage_eq_of_nonneg_mul {height maxHp fallAdd fallMul : Rat} (hmul : 0 ≤ fallMul) :
    fallDamage height maxHp fallAdd fallMul =
      (Rat.floor (max 0 (height * maxHp / 1000 + fallAdd) * fallMul)).toNat := by
  unfold fallDamage
  rw [if_neg (by grind)]

theorem fallDamage_of_negative_mul {height maxHp fallAdd fallMul : Rat} (hmul : fallMul < 0) :
    fallDamage height maxHp fallAdd fallMul = 0 := by
  unfold fallDamage
  rw [if_pos hmul]

theorem fallDamage_zero_of_nonpositive_base {height maxHp fallAdd fallMul : Rat}
    (hbase : height * maxHp / 1000 + fallAdd ≤ 0) (hmul : 0 ≤ fallMul) :
    fallDamage height maxHp fallAdd fallMul = 0 := by
  rw [fallDamage_eq_of_nonneg_mul hmul]
  have hmax : max (0 : Rat) (height * maxHp / 1000 + fallAdd) = 0 := by grind
  rw [hmax, Rat.zero_mul, rat_floor_zero]
  rfl

theorem fallDamage_known_values :
    fallDamage 334 1000 0 1 = 334 ∧
      fallDamage 1000 1000 0 1 = 1000 ∧
      fallDamage 334 100 0 1 = 33 ∧
      fallDamage 334 333 0 1 = 111 ∧
      fallDamage 334 1000 100 2 = 868 ∧
      fallDamage 1000 1000 0 (1 / 2) = 500 ∧
      fallDamage 334 1 0 1 = 0 ∧
      fallDamage 334 1000 (-5000) 1 = 0 ∧
      fallDamage 1000 1000 0 0 = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 1000 / 1000 + 0) = 334 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 1) = 334 := by
      apply rat_floor_eq_of_bounds (k := 334) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((1000 : Rat) * 1000 / 1000 + 0) = 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((1000 : Rat) * 1) = 1000 := by
      apply rat_floor_eq_of_bounds (k := 1000) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 100 / 1000 + 0) = 334 * 100 / 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 100 / 1000 * 1) = 33 := by
      apply rat_floor_eq_of_bounds (k := 33) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 333 / 1000 + 0) = 334 * 333 / 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 333 / 1000 * 1) = 111 := by
      apply rat_floor_eq_of_bounds (k := 111) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 1000 / 1000 + 100) = 434 := by grind
    rw [hmax]
    have hf : Rat.floor ((434 : Rat) * 2) = 868 := by
      apply rat_floor_eq_of_bounds (k := 868) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((1000 : Rat) * 1000 / 1000 + 0) = 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((1000 : Rat) * (1 / 2)) = 500 := by
      apply rat_floor_eq_of_bounds (k := 500) <;> grind
    rw [hf]
    rfl
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((334 : Rat) * 1 / 1000 + 0) = 334 * 1 / 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((334 : Rat) * 1 / 1000 * 1) = 0 := by
      apply rat_floor_eq_of_bounds (k := 0) <;> grind
    rw [hf]
    rfl
  · exact fallDamage_zero_of_nonpositive_base (by grind) (by grind)
  · rw [fallDamage_eq_of_nonneg_mul (by grind)]
    have hmax : max (0 : Rat) ((1000 : Rat) * 1000 / 1000 + 0) = 1000 := by grind
    rw [hmax]
    have hf : Rat.floor ((1000 : Rat) * 0) = 0 := by
      rw [Rat.mul_zero]
      exact rat_floor_zero
    rw [hf]
    rfl

theorem fallHpAfter_known_values :
    fallHpAfter 1000 334 = 666 ∧
      fallHpAfter 1000 1000 = 1 ∧
      fallHpAfter 1 111 = 1 ∧
      fallHpAfter 2 111 = 1 ∧
      fallHpAfter 0 111 = 0 ∧
      fallHpAfter 500 0 = 500 := by
  unfold fallHpAfter
  decide

theorem fallHpAfter_le_current (currentHp damage : Nat) :
    fallHpAfter currentHp damage ≤ currentHp := by
  unfold fallHpAfter
  by_cases h : 0 < damage ∧ 1 < currentHp
  · rw [if_pos h]
    have hmin : min damage (currentHp - 1) ≤ currentHp - 1 := Nat.min_le_right _ _
    have h1 : 1 ≤ currentHp - min damage (currentHp - 1) := by omega
    omega
  · rw [if_neg h]
    omega

theorem fallHpAfter_ge_one_of_positive (currentHp damage : Nat)
    (hdamage : 0 < damage) (hhp : 1 < currentHp) :
    1 ≤ fallHpAfter currentHp damage := by
  unfold fallHpAfter
  rw [if_pos ⟨hdamage, hhp⟩]
  exact Nat.le_max_left 1 _

theorem fallHpAfter_fixed_at_one (damage : Nat) : fallHpAfter 1 damage = 1 := by
  unfold fallHpAfter
  rw [if_neg (by omega)]

theorem immobileStopNeeded_boundaries :
    immobileStopNeeded 16 0 0 = false ∧
      immobileStopNeeded 16 1 0 = true ∧
      immobileStopNeeded 12 10 0 = false ∧
      immobileStopNeeded 12 11 0 = true ∧
      immobileStopNeeded 0 0 64 = false ∧
      immobileStopNeeded 0 0 65 = true ∧
      immobileStopNeeded 0 0 (-65) = true := by
  unfold immobileStopNeeded immobileXyTolerance immobileZTolerance
  simp only [decide_eq_true_eq, decide_eq_false_iff_not]
  grind

theorem undergroundSnapZ_known_values :
    undergroundSnapZ true 1000 700 800 = none ∧
      undergroundSnapZ true 1000 699 800 = some 800 ∧
      undergroundSnapZ true 1000 500 1101 = none ∧
      undergroundSnapZ true 1000 500 1100 = some 1100 ∧
      undergroundSnapZ true 1000 1100 1200 = none ∧
      undergroundSnapZ true 1000 500 600 = none ∧
      undergroundSnapZ false 1000 500 800 = none := by
  unfold undergroundSnapZ fallThroughTolerance
  decide


/-! ### ValidatePosition admission, StopMove and fall-message rules -/

theorem validatePositionAdmission_teleport (dead fakeDeath canMove seated privateStore w4
    falling flying : Bool) (dx dy dz : Rat) :
    validatePositionAdmission true dead fakeDeath canMove seated privateStore w4 falling
      flying dx dy dz = .ignored := rfl

theorem validatePositionAdmission_accepted_iff (tp dead fd cm se ps w4 falling flying : Bool)
    (dx dy dz : Rat) :
    validatePositionAdmission tp dead fd cm se ps w4 falling flying dx dy dz = .accepted ↔
      tp = false ∧ (dead || fd || !cm || se || ps || w4) = false ∧
        (falling = false ∨ flying = true) := by
  unfold validatePositionAdmission
  by_cases htp : tp = true
  · simp [htp]
  · have htp' : tp = false := by cases tp <;> simp_all
    by_cases hg : (dead || fd || !cm || se || ps || w4) = true
    · simp [htp', hg]
    · have hg' : (dead || fd || !cm || se || ps || w4) = false := by
        cases (dead || fd || !cm || se || ps || w4) <;> simp_all
      by_cases hfall : (falling && !flying) = true
      · have hfall' : ¬ (falling = false ∨ flying = true) := by
          simp only [Bool.and_eq_true, Bool.not_eq_true'] at hfall
          constructor <;> intro h <;> simp_all
        simp [htp', hg', hfall, hfall']
      · have hfall' : falling = false ∨ flying = true := by
          cases falling <;> cases flying <;> simp_all
        simp [htp', hg', hfall]

theorem validatePositionAdmission_immobile_iff (tp dead fd cm se ps w4 falling flying : Bool)
    (dx dy dz : Rat)
    (htp : tp = false) (hg : (dead || fd || !cm || se || ps || w4) = true) :
    validatePositionAdmission tp dead fd cm se ps w4 falling flying dx dy dz = .ignoredStopMove ↔
      immobileStopNeeded dx dy dz = true := by
  unfold validatePositionAdmission
  have h1 : ¬ (tp = true) := by simp [htp]
  rw [if_neg h1, if_pos hg]
  by_cases hs : immobileStopNeeded dx dy dz = true <;> simp [hs]

theorem validatePositionAdmission_immobile_known :
    validatePositionAdmission false false false true false false false false false 0 0 0 = .accepted ∧
      validatePositionAdmission false true false true false false false false false 0 0 0 = .ignored ∧
      validatePositionAdmission false false false true false false false true false 0 0 0 = .ignored ∧
      validatePositionAdmission false false false true false false false true false 20 0 0 = .ignoredStopMove ∧
      validatePositionAdmission false false false true false false false true false 16 0 0 = .ignored ∧
      validatePositionAdmission false false false true false false false true true 20 0 0 = .ignored ∧
      validatePositionAdmission false false false false false false false false false 0 0 0 = .ignored ∧
      validatePositionAdmission true false false true false false false false false 0 0 0 = .ignored := by
  have h20 : immobileStopNeeded 20 0 0 = true := by
    unfold immobileStopNeeded immobileXyTolerance immobileZTolerance
    simp only [decide_eq_true_eq]; grind
  have h16 : immobileStopNeeded 16 0 0 = false := by
    unfold immobileStopNeeded immobileXyTolerance immobileZTolerance
    simp only [decide_eq_true_eq]; grind
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    (unfold validatePositionAdmission; simp [h20, h16])

theorem fallMessage296_iff (damage : Nat) : fallMessage296 damage = true ↔ 0 < damage := by
  unfold fallMessage296
  simp

theorem fallCooldownUntil_eq (now : Nat) : fallCooldownUntil now = now + 10000 := rfl

theorem undergroundSnapZ_iff (canCheck : Bool) (previousZ targetZ floorZ : Nat) :
    undergroundSnapZ canCheck previousZ targetZ floorZ = some floorZ ↔
      canCheck = true ∧ targetZ < previousZ ∧ 100 < floorZ - targetZ ∧
        floorZ - previousZ ≤ 100 := by
  unfold undergroundSnapZ fallThroughTolerance
  by_cases hc : canCheck = true
  · have hnc : (!canCheck) = false := by simp [hc]
    simp only [hnc, if_false]
    by_cases h1 : targetZ ≥ previousZ
    · simp [h1]
    · have h1' : targetZ < previousZ := by omega
      simp only [h1, if_false]
      by_cases h2 : floorZ - targetZ ≤ 100
      · simp [h2]
      · have h2' : 100 < floorZ - targetZ := by omega
        simp only [h2, if_false]
        by_cases h3 : floorZ - previousZ > 100
        · simp [h3]
        · have h3' : floorZ - previousZ ≤ 100 := by omega
          simp only [h3, if_false]
          constructor
          · intro _; exact ⟨hc, h1', h2', h3'⟩
          · intro _; rfl
  · have hc' : canCheck = false := by cases canCheck <;> simp_all
    have hnc : (!canCheck) = true := by simp [hc']
    simp [hnc]

/-! ### StopMove tolerance -/

theorem stopMoveNativeAccepts_iff (dx dy dz : Int) :
    stopMoveNativeAccepts dx dy dz = true ↔
      dx * dx + dy * dy + dz * dz ≤ 512 * 512 := by
  unfold stopMoveNativeAccepts
  simp

theorem stopMoveNativeAccepts_known :
    stopMoveNativeAccepts 100 0 0 = true ∧ stopMoveNativeAccepts 512 0 0 = true ∧
      stopMoveNativeAccepts 513 0 0 = false ∧ stopMoveNativeAccepts 0 0 512 = true ∧
      stopMoveNativeAccepts 0 0 513 = false ∧ stopMoveNativeAccepts 362 362 0 = true ∧
      stopMoveNativeAccepts 363 363 0 = false := by
  decide

theorem stopMoveJs_relay_only : stopMoveJsUpdatesPosition = false := rfl

/-! ### Destination normalization -/

private theorem rat_floor_int_cast_m (k : Int) : Rat.floor ((k : Int) : Rat) = k := by
  have h1 : (k : Rat) ≤ Rat.floor ((k : Int) : Rat) :=
    Rat.le_floor_iff.mpr (by grind)
  have h2 : Rat.floor ((k : Int) : Rat) < k + 1 := by
    apply Rat.floor_lt_iff.mpr
    have hadd := Rat.intCast_add k 1
    rw [hadd]
    grind
  omega

theorem truncRat_int (k : Int) : truncRat ((k : Int) : Rat) = k := by
  unfold truncRat
  by_cases h : (0 : Rat) ≤ ((k : Int) : Rat)
  · rw [if_pos h, rat_floor_int_cast_m]
  · rw [if_neg h]
    have hk : k < 0 := by
      have hlt : ((k : Int) : Rat) < 0 := Rat.not_le.mp h
      exact_mod_cast hlt
    have hneg : -((k : Int) : Rat) = ((-k : Int) : Rat) := by
      have h := Rat.intCast_neg k
      exact h.symm
    rw [hneg, rat_floor_int_cast_m]
    omega

theorem truncRat_known :
    truncRat 0 = 0 ∧ truncRat 1 = 1 ∧ truncRat (-1) = -1 ∧
      truncRat (0.9 : Rat) = 0 ∧ truncRat (1.9 : Rat) = 1 ∧
      truncRat (-0.9 : Rat) = 0 ∧ truncRat (-1.9 : Rat) = -1 := by
  refine ⟨truncRat_int 0, truncRat_int 1, truncRat_int (-1), ?_, ?_, ?_, ?_⟩
  · unfold truncRat; rw [if_pos (by grind)]
    exact rat_floor_eq_of_bounds (k := 0) (by grind) (by grind)
  · unfold truncRat; rw [if_pos (by grind)]
    exact rat_floor_eq_of_bounds (k := 1) (by grind) (by grind)
  · unfold truncRat; rw [if_neg (by grind)]
    have h : -((0.9 : Rat)) = (-9 / 10 : Rat) := by grind
    rw [h]; exact rat_floor_eq_of_bounds (k := 0) (by grind) (by grind)
  · unfold truncRat; rw [if_neg (by grind)]
    have h : -((-1.9 : Rat)) = (19 / 10 : Rat) := by grind
    rw [h]; exact rat_floor_eq_of_bounds (k := 1) (by grind) (by grind)

theorem destinationZ_eq (dstZ size : Int) : destinationZ dstZ size = dstZ + size := rfl

theorem destinationZ_eq_truncRat (dstZ size : Int) :
    destinationZ dstZ size = truncRat (((dstZ + size : Int) : Rat)) := by
  rw [destinationZ_eq, truncRat_int]

theorem destinationSnapAllowed_iff (fromX fromY fromZ toX toY dstZ size startCellZ endCellZ : Int)
    (flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight : Bool) :
    destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
        flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight = true ↔
      flying = false ∧ stateWater = false ∧ inWater = false ∧ boat = false ∧
        ¬ (9900 * 9900 < (toX - fromX) * (toX - fromX) + (toY - fromY) * (toY - fromY)) ∧
        hasGeoFrom = true ∧ hasGeoTo = true ∧
        ¬ (64 < Int.natAbs (startCellZ - fromZ)) ∧
        ¬ (64 < Int.natAbs (endCellZ - (dstZ + size))) ∧
        endCellZ ≠ dstZ + size ∧ canWalkStraight = true := by
  unfold destinationSnapAllowed destinationZ
  simp only [Bool.and_eq_true, decide_eq_true_eq, Bool.not_eq_true', Bool.or_eq_true]
  constructor
  · rintro ⟨⟨⟨⟨⟨⟨⟨⟨h1, h2⟩, h3⟩, h4⟩, h5⟩, h6⟩, h7⟩, h8⟩, h9⟩
    refine ⟨?_, ?_, ?_, ?_, h2, h3, h4, h5, h6, h7, h8, h9⟩
    · cases flying <;> cases stateWater <;> cases inWater <;> cases boat <;> simp_all
    · cases flying <;> cases stateWater <;> cases inWater <;> cases boat <;> simp_all
    · cases flying <;> cases stateWater <;> cases inWater <;> cases boat <;> simp_all
    · cases flying <;> cases stateWater <;> cases inWater <;> cases boat <;> simp_all
  · rintro ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12⟩
    refine ⟨⟨⟨⟨⟨⟨⟨⟨?_, h5⟩, h6⟩, h7⟩, h8⟩, h9⟩, h10⟩, h11⟩, h12⟩
    cases flying <;> cases stateWater <;> cases inWater <;> cases boat <;> simp_all

theorem playerMoveDestination_z (fromX fromY fromZ toX toY dstZ size startCellZ endCellZ : Int)
    (flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight : Bool) :
    (playerMoveDestination fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
        flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight).1 =
      (if destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
          flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight then endCellZ
        else dstZ + size) := rfl

theorem playerMoveDestination_snap_flag (fromX fromY fromZ toX toY dstZ size startCellZ endCellZ : Int)
    (flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight : Bool) :
    (playerMoveDestination fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
        flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight).2 =
      destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
        flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight := by
  unfold playerMoveDestination
  by_cases h : destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
      flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight = true
  · rw [if_pos h, if_pos h]
  · have h' : destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
        flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight = false := by
      cases destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
        flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight <;> simp_all
    rw [if_neg h, if_neg (by simp [h'])]

theorem playerMoveDestination_known :
    playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3200) false false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 23 (-3200) (-3177) false false false false true true true = (-3177, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3180) false false false false true true true = (-3180, true) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3180) true false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 9900 0 (-3200) 0 (-3200) (-3100) false false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 9901 0 (-3200) 0 (-3200) (-3100) false false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3100) false false false false false true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3136) (-3100) false false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3135) (-3100) false false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3136) false false false false true true true = (-3136, true) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3135) false false false false true true true = (-3200, false) ∧
      playerMoveDestination 0 0 (-3200) 100 0 (-3200) 0 (-3200) (-3100) false false false false true true false = (-3200, false) := by
  decide

/-! ### Movement heading -/

private theorem rat_floor_zero_m : Rat.floor (0 : Rat) = 0 := by
  apply rat_floor_eq_of_bounds (k := 0) <;> grind

theorem jsRound_int (k : Int) : jsRound ((k : Int) : Rat) = k := by
  unfold jsRound
  have h1 : (k : Rat) ≤ (k : Rat) + 1/2 := by grind
  have h2 : (k : Rat) + 1/2 < ((k + 1 : Int) : Rat) := by
    rw [Rat.intCast_add]
    grind
  have h3 : k ≤ Rat.floor ((k : Rat) + 1/2) := Rat.le_floor_iff.mpr h1
  have h4 : Rat.floor ((k : Rat) + 1/2) < k + 1 := Rat.floor_lt_iff.mpr h2
  omega

theorem jsRound_known :
    jsRound (-1/2) = 0 ∧ jsRound (1/2) = 1 ∧ jsRound (-3/2) = -1 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold jsRound
    have h : (-1/2 : Rat) + 1/2 = 0 := by grind
    rw [h, rat_floor_zero_m]
  · unfold jsRound
    have h : (1/2 : Rat) + 1/2 = 1 := by grind
    rw [h]
    exact rat_floor_eq_of_bounds (k := 1) (by grind) (by grind)
  · unfold jsRound
    have h : (-3/2 : Rat) + 1/2 = -1 := by grind
    rw [h]
    exact rat_floor_eq_of_bounds (k := -1) (by grind) (by grind)

theorem rustRound_known :
    rustRound (-1/2) = -1 ∧ rustRound (1/2) = 1 ∧ rustRound (-3/2) = -2 := by
  refine ⟨?_, ?_, ?_⟩
  · unfold rustRound
    have hn : ¬ (0 : Rat) ≤ -1/2 := by grind
    rw [if_neg hn]
    have h : -(-1/2 : Rat) + 1/2 = 1 := by grind
    rw [h]
    have hf : Rat.floor (1 : Rat) = 1 := rat_floor_eq_of_bounds (k := 1) (by grind) (by grind)
    rw [hf]; rfl
  · unfold rustRound
    have hp : (0 : Rat) ≤ 1/2 := by grind
    rw [if_pos hp]
    have h : (1/2 : Rat) + 1/2 = 1 := by grind
    rw [h]
    exact rat_floor_eq_of_bounds (k := 1) (by grind) (by grind)
  · unfold rustRound
    have hn : ¬ (0 : Rat) ≤ -3/2 := by grind
    rw [if_neg hn]
    have h : -(-3/2 : Rat) + 1/2 = 2 := by grind
    rw [h]
    have hf : Rat.floor (2 : Rat) = 2 := rat_floor_eq_of_bounds (k := 2) (by grind) (by grind)
    rw [hf]; rfl

theorem wrap16_range (raw : Int) : wrap16 raw < 65536 := by
  unfold wrap16
  have h1 : 0 ≤ Int.emod raw 65536 := Int.emod_nonneg raw (by decide)
  have h2 : Int.emod raw 65536 < 65536 := Int.emod_lt_of_pos raw (by decide)
  omega

theorem headingFromQ_int (k : Int) : headingFromQ ((k : Int) : Rat) = wrap16 k := by
  unfold headingFromQ
  rw [jsRound_int]

theorem headingFromQ_known :
    headingFromQ ((0 : Int) : Rat) = 0 ∧
      headingFromQ ((16384 : Int) : Rat) = 16384 ∧
      headingFromQ ((32768 : Int) : Rat) = 32768 ∧
      headingFromQ ((-16384 : Int) : Rat) = 49152 ∧
      headingFromQ ((8192 : Int) : Rat) = 8192 ∧
      headingFromQ ((-24576 : Int) : Rat) = 40960 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> rw [headingFromQ_int] <;> decide

theorem heading_tie_diff :
    headingFromQ (-1/2) = 0 ∧ headingFromQrust (-1/2) = 65535 ∧
      headingFromQ (1/2) = 1 ∧ headingFromQrust (1/2) = 1 := by
  unfold headingFromQ headingFromQrust wrap16
  rw [jsRound_known.1, jsRound_known.2.1, rustRound_known.1, rustRound_known.2.1]
  decide

theorem movementHeading_zero_fallback (q : Rat) (fallback : Nat) :
    movementHeading 0 0 q fallback = fallback := by
  unfold movementHeading
  simp

theorem movementHeading_nonzero (dx dy q : Rat) (fallback : Nat)
    (h : ¬ (dx = 0 ∧ dy = 0)) : movementHeading dx dy q fallback = headingFromQ q := by
  unfold movementHeading
  rw [if_neg h]

theorem movementHeading_known :
    movementHeading 1 0 ((0 : Int) : Rat) 0 = 0 ∧
      movementHeading 0 1 ((16384 : Int) : Rat) 0 = 16384 ∧
      movementHeading (-1) 0 ((32768 : Int) : Rat) 0 = 32768 ∧
      movementHeading 0 (-1) ((-16384 : Int) : Rat) 0 = 49152 ∧
      movementHeading 0 0 ((12345 : Int) : Rat) 1234 = 1234 := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · rw [movementHeading_nonzero] <;> [exact headingFromQ_known.1; decide]
  · rw [movementHeading_nonzero] <;> [exact headingFromQ_known.2.1; decide]
  · rw [movementHeading_nonzero] <;> [exact headingFromQ_known.2.2.1; decide]
  · rw [movementHeading_nonzero] <;> [exact headingFromQ_known.2.2.2.1; decide]
  · exact movementHeading_zero_fallback _ _

end C4Spec.Proofs.Movement
