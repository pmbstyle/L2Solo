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

end C4Spec.Restart
