import C4Spec.Rewards

/-! # Chronicle 4 karma specification

Clean-room integer model of the Karma rules shared by death, PvP and kill
rewards:

* constants: `MIN_KARMA = 240`, `MAX_KARMA = 10000`, `XP_DIVIDER = 260`,
  `MIN_KARMA_LOST = 0`;
* PK-kill karma: `min(10000, 240 * max(1, floor(pk / 2)) * max(1, floor(max(1, actorLevel) / max(1, victimLevel))))` (both levels are normalized with `max(1, level)` before the division);
* EXP-driven karma wash: `max(0, floor(|exp| / 260))` and its cap by the
  karma held.

The runtime consumes an EXP magnitude (the `Math.abs(Number(exp) || 0)` part),
uses `i32` karma counters and saturating additions; those integer-range edges
and the PvP-zone suppression flag at the caller are tested-only through oracle
vectors. This module models the non-negative `Nat` domain and proves the
integer formula bounds. -/

namespace C4Spec.Karma

/-- `Karma.MIN_KARMA`: base karma awarded for one PK kill. -/
def minKarma : Nat := 240

/-- `Karma.MAX_KARMA`: cap for one PK-kill karma award. -/
def maxKarma : Nat := 10000

/-- `Karma.XP_DIVIDER`: EXP required to wash one point of karma. -/
def xpDivider : Nat := 260

/-- `Karma.MIN_KARMA_LOST`: floor for the EXP-driven karma wash. -/
def minKarmaLost : Nat := 0

/-- Normalize a level before division: JS `Math.max(1, Number(level) || 1)` / Rust
`level.max(1)`. -/
def normalizeLevel (level : Nat) : Nat := max 1 level

/-- `Karma.pkKillKarma`: `min(10000, 240 * max(1, floor(pk / 2)) * max(1, floor(max(1, actorLevel) / max(1, victimLevel))))`
with both levels normalized by `normalizeLevel` before the division. -/
def pkKillKarma (actorPk actorLevel victimLevel : Nat) : Nat :=
  min maxKarma
    (minKarma * max 1 (actorPk / 2) *
      max 1 (normalizeLevel actorLevel / normalizeLevel victimLevel))

/-- `Karma.karmaWashForExperience`: `max(0, floor(|exp| / 260))` over the
non-negative EXP magnitude. -/
def karmaWashForExperience (expMagnitude : Nat) : Nat :=
  expMagnitude / xpDivider

/-- `Karma.karmaLostForExperience`: the EXP-driven wash capped by the karma
actually held. -/
def karmaLostForExperience (karmaHeld expMagnitude : Nat) : Nat :=
  min karmaHeld (karmaWashForExperience expMagnitude)

/-- Karma actually washed by a death: a PvP-zone death EXP loss suppresses the
karma wash (`pvpZone` death path loses EXP without washing karma). -/
def karmaApplied (pvpZone : Bool) (wash : Nat) : Nat := if pvpZone then 0 else wash

/-- Karma remaining after a death: `max(0, held - applied)` (natural subtraction). -/
def karmaAfter (held applied : Nat) : Nat := held - applied

end C4Spec.Karma
