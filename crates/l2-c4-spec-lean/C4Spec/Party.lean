import C4Spec.Rewards

/-! # Chronicle 4 party reward specification

Clean-room exact-rational model of the C4 party EXP/SP rules: the 1..9 bonus
table (`1.00, 1.30, 1.39, 1.50, 1.54, 1.58, 1.63, 1.67, 1.71`) with counts above
9 clamped to 9 (and count 0 treated as 1), the squared-level eligibility cutoff,
and squared-level share weights. The JavaScript `f64` rounding of each share is
modeled with `roundHalfUpClamped`; bit-exact `f64` behaviour is oracle-tested only.
-/

namespace C4Spec.Party

open C4Spec.Rewards

/-- C4 party EXP/SP bonus in percent, indexed by member count. Counts above 9
clamp to 9 in `partyBonus`. -/
def partyBonusPct : Nat → Nat
  | 0 => 100
  | 1 => 100
  | 2 => 130
  | 3 => 139
  | 4 => 150
  | 5 => 154
  | 6 => 158
  | 7 => 163
  | 8 => 167
  | _ => 171

/-- Clamp a party member count to the table range: 0 behaves as 1 and counts
above 9 clamp to 9. -/
def clampPartyCount (count : Nat) : Nat :=
  if count = 0 then 1 else if count ≤ 9 then count else 9

/-- C4 party EXP/SP bonus as a rational factor. -/
def partyBonus (count : Nat) : Rat :=
  (partyBonusPct (clampPartyCount count) : Rat) / 100

/-- `normalizedLevel`: levels below 1 behave as 1. -/
def normalizedLevel (level : Nat) : Nat := Nat.max 1 level

/-- Squared-level share weight. -/
def levelWeight (level : Nat) : Nat :=
  normalizedLevel level * normalizedLevel level

/-- Level at a list index, defaulting to 0 (normalized to 1) past the end. -/
def levelAt (levels : List Nat) (index : Nat) : Nat := levels.getD index 0

def levelWeightAt (levels : List Nat) (index : Nat) : Nat :=
  levelWeight (levelAt levels index)

/-- Sum of squared-level weights over all participant positions. -/
def weightTotal (levels : List Nat) : Nat :=
  ((List.range levels.length).map (levelWeightAt levels)).sum

/-- Squared-level cutoff as a fraction of the total weight:
`1 - 1 / (1 + bonus(n) - bonus(n - 1))`. -/
def cutoffFactor (memberCount : Nat) : Rat :=
  1 - 1 / (1 + partyBonus memberCount - partyBonus (memberCount - 1))

/-- Absolute squared-level cutoff for a party. -/
def validCutoff (levels : List Nat) : Rat :=
  (weightTotal levels : Rat) * cutoffFactor levels.length

/-- Indexes of party members whose squared level reaches the cutoff. Parties
with fewer than two members keep every index. -/
def validMemberIndexes (levels : List Nat) : List Nat :=
  if levels.length < 2 then List.range levels.length
  else
    (List.range levels.length).filter
      (fun i => decide (validCutoff levels ≤ (levelWeightAt levels i : Rat)))

/-- Number of EXP/SP-eligible members. -/
def validCount (levels : List Nat) : Nat :=
  (validMemberIndexes levels).length

/-- Party bonus applied to the kill's base reward, using the valid member count. -/
def validBonus (levels : List Nat) : Rat := partyBonus (validCount levels)

/-- Sum of weights of the valid members. -/
def validWeightTotal (levels : List Nat) : Nat :=
  ((validMemberIndexes levels).map (levelWeightAt levels)).sum

/-- One member's rational share weight: `level^2 / sum(valid level^2)`. -/
def shareWeight (levels : List Nat) (index : Nat) : Rat :=
  (levelWeightAt levels index : Rat) / (validWeightTotal levels : Rat)

/-- Unrounded EXP/SP share: `base * bonus * weight`. -/
def rawShare (levels : List Nat) (baseExp : Rat) (index : Nat) : Rat :=
  baseExp * validBonus levels * shareWeight levels index

/-- Rounded member share: `max(0, round(base * bonus * weight))`. -/
def roundedShare (levels : List Nat) (baseExp : Rat) (index : Nat) : Nat :=
  roundHalfUpClamped (rawShare levels baseExp index)

end C4Spec.Party
