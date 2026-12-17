import C4Spec.Rewards

/-! # Chronicle 4 restart destination specification

Clean-room integer/rational model of the pre-cutover `World/TownRespawn.js`
selection invariants used by `RestartPoint(0)`:

* `closesTowns`: any positive karma selects a chaotic PK point;
* `chaoticIndex`: `min(count - 1, floor(roll * count))` for a non-empty chaotic
  point table and an RNG roll in `[0, 1)`;
* `gatekeeperDestination`: the town coordinate plus the fixed gatekeeper offset
  `(50, 0)`;
* `usesChaotic`: chaotic selection applies only with positive karma and a
  non-empty chaotic table (otherwise the town gatekeeper is used).

The 16-town, 121-cell, three-polygon and 235-chaotic-point tables, f64 nearest
distance/polygon tests and the runtime RNG roll remain data-audited and
oracle-tested through `restart-destination.json`. -/

namespace C4Spec.Restart

/-- `Karma.closesTowns`: any positive karma keeps the character out of towns. -/
def closesTowns (karma : Int) : Bool := decide (0 < karma)

/-- `TownRespawn` gatekeeper respawn offset X (`GATEKEEPER_RESPAWN_OFFSET.locX`). -/
def gatekeeperOffsetX : Int := 50

/-- `TownRespawn` gatekeeper respawn offset Y (`GATEKEEPER_RESPAWN_OFFSET.locY`). -/
def gatekeeperOffsetY : Int := 0

/-- `TownRespawn` chaotic point index: `min(count - 1, floor(roll * count))`
for a point table of `count` entries and an RNG roll `roll ∈ [0, 1)`. -/
def chaoticIndex (count : Nat) (roll : Rat) : Nat :=
  if count = 0 then 0
  else
    let raw := Rat.floor (roll * (count : Rat))
    if raw < 0 then 0 else min (count - 1) raw.toNat

/-- Gatekeeper destination from a town coordinate and the fixed offset. -/
def gatekeeperDestination (townX townY townZ : Int) : Int × Int × Int :=
  (townX + gatekeeperOffsetX, townY + gatekeeperOffsetY, townZ)

/-- Chaotic selection condition: positive karma and a non-empty chaotic table. -/
def usesChaotic (karma : Int) (pointCount : Nat) : Bool :=
  closesTowns karma && decide (0 < pointCount)


/-! ## Town restart revive state (`RestartPoint(0)`) -/

/-- Exact-rational mathematical model of `Formulas.respawnHp`:
`max(1, round-half-up(maxHp * 7 / 10))`, i.e. `max(1, floor((maxHp * 7 + 5) / 10))`.
The runtime evaluates `Math.round(maxHp * 0.7)` in IEEE-754 f64; for 36 of
`maxHp = 1..2000` (e.g. 45, 85, 165, 175, 325) the binary product falls just
below the exact half and rounds down, so this rational half-up value is the
math model (target C; the f64 boundary is pinned by counterexample vectors and
the `restart.revive_state` limit). -/
def respawnHp (maxHp : Nat) : Nat := max 1 ((maxHp * 7 + 5) / 10)

/-- Delay-0 `SocialAction` id sent after Revive (stand-up). -/
def reviveSocialActionId : Nat := 9

/-- Town recovery reason recorded when clearing the pending restoration. -/
def townRecoveryReason : String := "restart_to_town"

/-- Town recovery does not restore EXP (`restoreExpPercent = null`). -/
def townRestoreExpPercent : Option Nat := none

/-- Revive state fields for town recovery. -/
structure ReviveState where
  hp : Nat
  socialAction : Nat
  recoveryReason : String
  restoreExpPercent : Option Nat
  deriving DecidableEq, Repr

/-- Revive state produced by `RestartPoint(0)`: 70% max HP, SocialAction 9,
`restart_to_town` recovery reason and no EXP restore. -/
def townReviveState (maxHp : Nat) : ReviveState :=
  { hp := respawnHp maxHp, socialAction := reviveSocialActionId,
    recoveryReason := townRecoveryReason, restoreExpPercent := townRestoreExpPercent }

/-! ## Nearest-town fallback -/

/-- Squared 2-D distance for the nearest-town fallback. -/
def townDistSq (tx ty x y : Int) : Int := (tx - x) * (tx - x) + (ty - y) * (ty - y)

/-- Nearest-town fallback: minimum squared distance, earliest table entry on
ties (`strict <` comparison in the reference loop; a tie keeps the earlier
entry). Returns the selected town index and its squared distance. -/
def nearestTownFrom (x y : Int) : List (Nat × Int × Int) → Option (Nat × Int)
  | [] => none
  | (idx, tx, ty) :: rest =>
    let d := townDistSq tx ty x y
    match nearestTownFrom x y rest with
    | none => some (idx, d)
    | some (j, dj) => if d ≤ dj then some (idx, d) else some (j, dj)

end C4Spec.Restart
