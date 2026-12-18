import C4Spec.Rewards

/-! # RNG bounds and roll semantics

Rule-level model of the uniform roll semantics used by C4 drop, spoil, hit,
critical and PK-drop rules. The RNG implementations (`FastRng` / `CombatRng`
SplitMix64, pre-cutover JS `Math.random`) are implementation/scheduling details
and are not modelled; the invariants here are the unit-interval domain and the
boundary conventions that rule vectors depend on:

* `next_f64` values are uniform on the 53-bit grid `[0, 1)` (2^53 samples);
* strict rolls (`rng < chance`): PK drop, cold hit/crit, group chance
  `rng * 100 <= chance` is inclusive, weighted item selection `roll < prefix`
  is strict, amount remainder `rng * 100 < remainder` is strict, and hot melee
  hit uses the inclusive `chance >= rng`;
* boundary behavior is part of the rule (a roll exactly equal to a strict
  chance misses; exactly equal to an inclusive chance hits; weighted ties
  select the next positive-weight item; the JS fallback selects the last item);
* chance clamps and hit-chance normalization are deterministic before the roll.

RNG consumption order per pipeline is pinned by the per-rule oracle vectors
(drop/spoil/PK-drop/restart) and is not re-proved here; seeded replay is an
implementation concern outside the rule-level model. -/

namespace C4Spec.Rng

open C4Spec.Rewards

/-- `next_f64` samples a 53-bit integer divided by 2^53. -/
def gridSize : Nat := 9007199254740992

/-- Uniform grid value in `[0, 1)`. -/
def sampleUnit (s : Nat) : Rat := (s : Rat) / (gridSize : Rat)

/-- Strict roll `u < chance` (PK drop, cold hit, crit rate, group roll source). -/
def rollStrict (u chance : Rat) : Bool := decide (u < chance)

/-- Inclusive roll `u ≤ chance` (hot melee `chance >= rng`). -/
def rollInclusive (u chance : Rat) : Bool := decide (u ≤ chance)

/-- Group chance roll: `chance > 0 && rng * 100 <= chance` (`ProgressionRates.rollGroup`). -/
def rollGroup (u chancePercent : Rat) : Bool :=
  decide (0 < chancePercent ∧ u * 100 ≤ chancePercent)

/-- Critical roll: `rate > rng * 1000` (equivalent to `u < rate / 1000`). -/
def rollCritical (u ratePermille : Rat) : Bool := decide (u * 1000 < ratePermille)

/-- Clamp a chance to `[minimum, maximum]`; `c` when already in range. -/
def clampChance (minimum maximum c : Rat) : Rat :=
  if c < minimum then minimum else if maximum < c then maximum else c

/-- Normalized hit chance before clamping: `(80 + 2*(accuracy - evasion)) / 100`. -/
def rawHitChance (accuracy evasion : Rat) : Rat :=
  (80 + 2 * (accuracy - evasion)) / 100

/-- `HitRules.hitChance` grid: clamp raw hit chance to `[200, 980]` per mille. -/
def hitChance (accuracy evasion : Rat) : Rat :=
  clampChance (1 / 5) (49 / 50) (rawHitChance accuracy evasion)

/-- Weighted item selection: first positive-weight item whose cumulative weight
    strictly exceeds `roll`; a `roll` equal to a prefix selects the next
    positive-weight item; the fallback selects the last positive-weight item.
    `items` are `(index, weight)` pairs in original group order. -/
def weightedPickAux : List (Nat × Rat) → Rat → Rat → Option Nat
  | [], _, _ => none
  | (idx, w) :: rest, roll, acc =>
      if roll < acc + w then some idx else weightedPickAux rest roll (acc + w)

def lastPositiveIndex : List (Nat × Rat) → Option Nat
  | [] => none
  | (idx, w) :: rest =>
      match lastPositiveIndex rest with
      | some i => some i
      | none => if 0 < w then some idx else none

def weightedPick (items : List (Nat × Rat)) (roll : Rat) : Option Nat :=
  match weightedPickAux items roll 0 with
  | some idx => some idx
  | none => lastPositiveIndex items

end C4Spec.Rng
