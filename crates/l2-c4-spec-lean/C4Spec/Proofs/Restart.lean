import C4Spec.Restart
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Restart

open C4Spec.Restart

/-! Clean-room proofs for the `TownRespawn` restart-destination selection
    invariants. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

private theorem rat_floor_eq_of_bounds {a : Rat} {k : Int}
    (hlo : (k : Rat) ≤ a) (hhi : a < ((k + 1 : Int) : Rat)) : Rat.floor a = k := by
  have h1 : k ≤ Rat.floor a := (Rat.le_floor_iff).mpr (by simpa using hlo)
  have h2 : Rat.floor a < k + 1 := (Rat.floor_lt_iff).mpr (by simpa using hhi)
  omega

theorem closesTowns_known :
    closesTowns 0 = false ∧
      closesTowns 1 = true ∧
      closesTowns 240 = true ∧
      closesTowns (-5) = false := by
  unfold closesTowns
  decide

theorem usesChaotic_karma_zero (pointCount : Nat) :
    usesChaotic 0 pointCount = false := by
  simp [usesChaotic, closesTowns]

theorem usesChaotic_karma_one (pointCount : Nat) :
    usesChaotic 1 pointCount = decide (0 < pointCount) := by
  simp [usesChaotic, closesTowns]

theorem usesChaotic_karma_240 (pointCount : Nat) :
    usesChaotic 240 pointCount = decide (0 < pointCount) := by
  simp [usesChaotic, closesTowns]

theorem usesChaotic_karma_negative (karma : Int) (hk : karma < 0) (pointCount : Nat) :
    usesChaotic karma pointCount = false := by
  unfold usesChaotic closesTowns
  have h : ¬ (0 < karma) := by omega
  simp [h]

theorem usesChaotic_no_points (karma : Int) :
    usesChaotic karma 0 = false := by
  simp [usesChaotic]

theorem chaoticIndex_lt_count (count : Nat) (roll : Rat) (hc : 0 < count) :
    chaoticIndex count roll < count := by
  unfold chaoticIndex
  rw [if_neg (by omega)]
  change (if Rat.floor (roll * (count : Rat)) < 0 then 0
    else min (count - 1) (Rat.floor (roll * (count : Rat))).toNat) < count
  by_cases hraw : Rat.floor (roll * (count : Rat)) < 0
  · rw [if_pos hraw]
    omega
  · rw [if_neg hraw]
    have hle : min (count - 1) (Rat.floor (roll * (count : Rat))).toNat ≤ count - 1 :=
      Nat.min_le_left _ _
    omega

private theorem chaoticIndex_eq_of_floor_nat {count : Nat} {roll : Rat} {k : Nat}
    (hc : 0 < count) (hkcount : k < count)
    (hfloor : Rat.floor (roll * (count : Rat)) = (k : Int)) :
    chaoticIndex count roll = k := by
  unfold chaoticIndex
  rw [if_neg (by omega)]
  change (if Rat.floor (roll * (count : Rat)) < 0 then 0
    else min (count - 1) (Rat.floor (roll * (count : Rat))).toNat) = k
  rw [hfloor]
  have hnot : ¬ ((k : Int) < 0) := by omega
  rw [if_neg hnot]
  rw [Int.toNat_natCast]
  exact Nat.min_eq_right (by omega)

theorem chaoticIndex_known_values :
    chaoticIndex 12 (1 / 2) = 6 ∧
      chaoticIndex 12 (999999 / 1000000) = 11 ∧
      chaoticIndex 11 (1 / 2) = 5 ∧
      chaoticIndex 6 (999999 / 1000000) = 5 ∧
      chaoticIndex 12 0 = 0 ∧
      chaoticIndex 1 (1 / 2) = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · apply chaoticIndex_eq_of_floor_nat (k := 6) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 6) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 11) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 11) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 5) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 5) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 5) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 5) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 0) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 0) <;> grind
  · apply chaoticIndex_eq_of_floor_nat (k := 0) (by omega) (by omega)
    apply rat_floor_eq_of_bounds (k := 0) <;> grind

theorem gatekeeperOffset_known : gatekeeperOffsetX = 50 ∧ gatekeeperOffsetY = 0 := by
  decide

theorem gatekeeperDestination_spec (x y z : Int) :
    gatekeeperDestination x y z = (x + 50, y, z) := by
  simp [gatekeeperDestination, gatekeeperOffsetX, gatekeeperOffsetY]

theorem gatekeeperDestination_known :
    gatekeeperDestination (-84108) 244604 (-3728) = (-84058, 244604, -3728) := by
  decide

end C4Spec.Proofs.Restart
