import C4Spec.Rounding
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Rounding

open C4Spec.Rounding
open C4Spec.Rewards
open C4Spec.Proofs.Rewards

theorem cast_nat_add_one (n : Nat) :
    (((n : Int) + 1 : Int) : Rat) = (n : Rat) + 1 := by
  rw [Rat.intCast_add, Rat.intCast_natCast, Rat.intCast_one]

theorem cast_int_add_one (n : Int) :
    (((n + 1 : Int) : Int) : Rat) = (n : Rat) + 1 := by
  rw [Rat.intCast_add, Rat.intCast_one]

theorem cast_nat (n : Nat) : ((n : Int) : Rat) = (n : Rat) := Rat.intCast_natCast n

theorem cast_neg_nat (n : Nat) : ((-(n : Int) : Int) : Rat) = -(n : Rat) := by
  rw [Rat.intCast_neg, Rat.intCast_natCast]

theorem cast_neg_int (n : Int) : ((-n : Int) : Rat) = -(n : Rat) := Rat.intCast_neg n

theorem jsRound_half_tie_pos (n : Nat) :
    jsRound ((n : Rat) + 1 / 2) = (n : Int) + 1 := by
  change roundHalfUp ((n : Rat) + 1 / 2) = (n : Int) + 1
  apply roundHalfUp_eq_of_bounds (n := (n : Int) + 1)
  · push_cast; grind
  · push_cast; grind

theorem jsRound_half_tie_neg (n : Nat) :
    jsRound (-((n : Rat) + 1 / 2)) = -(n : Int) := by
  change roundHalfUp (-((n : Rat) + 1 / 2)) = -(n : Int)
  apply roundHalfUp_eq_of_bounds (n := -(n : Int))
  · push_cast; grind
  · push_cast; grind

theorem jsRound_below_half (n : Nat) :
    jsRound ((n : Rat) + 49 / 100) = (n : Int) := by
  change roundHalfUp ((n : Rat) + 49 / 100) = (n : Int)
  apply roundHalfUp_eq_of_bounds (n := (n : Int))
  · push_cast; grind
  · push_cast; grind

theorem jsRound_above_half (n : Nat) :
    jsRound ((n : Rat) + 51 / 100) = (n : Int) + 1 := by
  change roundHalfUp ((n : Rat) + 51 / 100) = (n : Int) + 1
  apply roundHalfUp_eq_of_bounds (n := (n : Int) + 1)
  · push_cast; grind
  · push_cast; grind

theorem jsRound_zero : jsRound 0 = 0 := by
  change roundHalfUp 0 = 0
  exact roundHalfUp_zero

theorem jsRound_neg_half : jsRound (-1 / 2) = 0 := by
  change roundHalfUp (-1 / 2) = 0
  apply roundHalfUp_eq_of_bounds (n := 0)
  · grind
  · grind

theorem jsRound_intCast (n : Int) : jsRound (n : Rat) = n := by
  change roundHalfUp (n : Rat) = n
  exact roundHalfUp_intCast n

theorem jsRound_spec (x : Rat) :
    ((jsRound x : Int) : Rat) - 1 / 2 ≤ x ∧ x < ((jsRound x : Int) : Rat) + 1 / 2 := by
  change ((roundHalfUp x : Int) : Rat) - 1 / 2 ≤ x ∧
    x < ((roundHalfUp x : Int) : Rat) + 1 / 2
  exact roundHalfUp_spec x

theorem jsRound_mono {x y : Rat} (h : x ≤ y) : jsRound x ≤ jsRound y := by
  change roundHalfUp x ≤ roundHalfUp y
  exact roundHalfUp_mono h

theorem jsFloor_intCast (n : Int) : jsFloor (n : Rat) = n := by
  unfold jsFloor
  have hge : n ≤ Rat.floor (n : Rat) := by
    rw [Rat.le_floor_iff]
    exact Rat.le_refl
  have hlt : Rat.floor (n : Rat) < n + 1 := by
    rw [Rat.floor_lt_iff]
    push_cast
    grind
  omega

theorem jsFloor_fractional (n : Nat) :
    jsFloor ((n : Rat) + 9 / 10) = (n : Int) := by
  unfold jsFloor
  have hge : (n : Int) ≤ Rat.floor ((n : Rat) + 9 / 10) := by
    rw [Rat.le_floor_iff]
    push_cast
    grind
  have hlt : Rat.floor ((n : Rat) + 9 / 10) < (n : Int) + 1 := by
    rw [Rat.floor_lt_iff]
    push_cast
    grind
  omega

theorem jsFloor_le (x : Rat) : ((jsFloor x : Int) : Rat) ≤ x := by
  unfold jsFloor
  exact Rat.floor_le x

theorem jsFloor_lt_add_one (x : Rat) :
    x < ((jsFloor x : Int) : Rat) + 1 := by
  unfold jsFloor
  have h := Rat.lt_floor_add_one x
  grind

theorem jsFloor_mono {x y : Rat} (h : x ≤ y) : jsFloor x ≤ jsFloor y := by
  unfold jsFloor
  exact Rat.floor_monotone h

theorem jsCeil_intCast (n : Int) : jsCeil (n : Rat) = n := by
  unfold jsCeil
  have h : Rat.floor (-(n : Rat)) = -n := by
    have hge : (-n : Int) ≤ Rat.floor (-(n : Rat)) := by
      rw [Rat.le_floor_iff]
      push_cast
      exact Rat.le_refl
    have hlt : Rat.floor (-(n : Rat)) < -n + 1 := by
      rw [Rat.floor_lt_iff]
      push_cast
      grind
    omega
  rw [h]
  omega

theorem jsCeil_ge (x : Rat) : x ≤ ((jsCeil x : Int) : Rat) := by
  unfold jsCeil
  have hle := Rat.floor_le (-x)
  have hcast : ((-Rat.floor (-x) : Int) : Rat) = -((Rat.floor (-x) : Int) : Rat) :=
    Rat.intCast_neg (Rat.floor (-x))
  rw [hcast]
  grind

theorem jsCeil_lt_add_one (x : Rat) :
    ((jsCeil x : Int) : Rat) < x + 1 := by
  unfold jsCeil
  have hlt := Rat.lt_floor_add_one (-x)
  have hcast : ((-Rat.floor (-x) : Int) : Rat) = -((Rat.floor (-x) : Int) : Rat) :=
    Rat.intCast_neg (Rat.floor (-x))
  rw [hcast]
  grind

theorem jsCeil_fractional (n : Nat) :
    jsCeil ((n : Rat) + 1 / 10) = (n : Int) + 1 := by
  unfold jsCeil
  have h : Rat.floor (-((n : Rat) + 1 / 10)) = -((n : Int) + 1) := by
    have hle : (-((n : Int) + 1) : Rat) ≤ -((n : Rat) + 1 / 10) := by
      push_cast
      grind
    have hlt : -((n : Rat) + 1 / 10) < (-((n : Int) + 1) : Rat) + 1 := by
      push_cast
      grind
    have hge : -((n : Int) + 1) ≤ Rat.floor (-((n : Rat) + 1 / 10)) := by
      rw [Rat.le_floor_iff]
      push_cast
      grind
    have hltf : Rat.floor (-((n : Rat) + 1 / 10)) < -((n : Int) + 1) + 1 := by
      rw [Rat.floor_lt_iff]
      push_cast
      grind
    omega
  rw [h]
  omega

end C4Spec.Proofs.Rounding
