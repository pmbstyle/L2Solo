import C4Spec.Rewards

/-! # Chronicle 4 movement validation and fall-damage specification

Clean-room exact-rational/integer model of the pre-cutover
`Network/Request/ValidatePosition.js` guards:

* `fallApplies`: a drop is a fall when the actor's region has geodata and
  `height = previousZ - nextZ > 333` (`FALL_HEIGHT`);
* `fallDamage`: `floor(max(0, height * maxHp / 1000 + fallAdd) * fallMul)`
  (a negative multiplier never deals positive damage);
* `fallHpAfter`: `max(1, hp - min(damage, hp - 1))` when `damage > 0 && hp > 1`;
* `immobileStopNeeded`: an ignored immobile report sends `StopMove` when
  `hypot(dx, dy) > 16` (modelled as `dx^2 + dy^2 > 16^2`) or `|dz| > 64`;
* `undergroundSnapZ`: the geodata floor snap requires `floorZ - targetZ > 100`
  and `floorZ - previousZ <= 100`.

The runtime evaluates fall damage with `f64` stat values, `Math.floor` and the
hot-world `f32` HP snapshot; those steps, the geodata/water guards and the
`SystemMessage 296` wire path remain tested-only via oracle vectors. -/

namespace C4Spec.Movement

/-- `ValidatePosition.FALL_HEIGHT`: minimum Z drop that counts as a fall. -/
def fallHeight : Nat := 333

/-- `ValidatePosition.FALL_THROUGH_TOLERANCE`: geodata floor snap tolerance. -/
def fallThroughTolerance : Nat := 100

/-- `ValidatePosition.FALLING_VALIDATION_DELAY_MS`. -/
def fallingValidationDelayMs : Nat := 10000

/-- `ValidatePosition.IMMOBILE_XY_TOLERANCE`. -/
def immobileXyTolerance : Nat := 16

/-- `ValidatePosition.IMMOBILE_Z_TOLERANCE`. -/
def immobileZTolerance : Nat := 64

/-- A drop counts as a fall when the region has geodata and `height > 333`. -/
def fallApplies (height : Nat) (hasGeodata : Bool) : Bool :=
  hasGeodata && decide (fallHeight < height)

/-- Observable C4 fall damage: `floor(max(0, height * maxHp / 1000 + fallAdd) * fallMul)`.
A negative multiplier never deals positive damage. -/
def fallDamage (height maxHp fallAdd fallMul : Rat) : Nat :=
  if fallMul < 0 then 0
  else (Rat.floor (max 0 (height * maxHp / 1000 + fallAdd) * fallMul)).toNat

/-- C4 fall HP floor: `if damage > 0 && hp > 1 then max 1 (hp - min damage (hp - 1)) else hp`. -/
def fallHpAfter (currentHp damage : Nat) : Nat :=
  if 0 < damage ∧ 1 < currentHp then
    max 1 (currentHp - min damage (currentHp - 1))
  else currentHp

/-- An ignored immobile report sends `StopMove` when `hypot(dx, dy) > 16` or
`|dz| > 64` (`Math.hypot` is modelled via squared XY distance). -/
def immobileStopNeeded (dx dy dz : Rat) : Bool :=
  decide (dx * dx + dy * dy > (immobileXyTolerance : Rat) * (immobileXyTolerance : Rat) ∨
    dz > (immobileZTolerance : Rat) ∨ dz < -(immobileZTolerance : Rat))

/-- `ValidatePosition.snapUnderground` correction: `some floorZ` when the target
is more than `FALL_THROUGH_TOLERANCE` below the floor and the floor is not more
than `FALL_THROUGH_TOLERANCE` above the previous Z. -/
def undergroundSnapZ (canCheck : Bool) (previousZ targetZ floorZ : Nat) : Option Nat :=
  if !canCheck then none
  else if targetZ ≥ previousZ then none
  else if floorZ - targetZ ≤ fallThroughTolerance then none
  else if floorZ - previousZ > fallThroughTolerance then none
  else some floorZ


/-! ## ValidatePosition admission decision -/

/-- Outcome of `ValidatePosition` admission. -/
inductive Admission
  | accepted
  | ignored
  | ignoredStopMove
  deriving DecidableEq, Repr

/-- Immobile-state gate: dead, Fake Death, non-movable, seated, private-store
or weight-penalty-level-4 actors cannot move. -/
def immobileGate (dead fakeDeath canMove seated privateStore weightPenaltyLv4 : Bool) : Bool :=
  dead || fakeDeath || !canMove || seated || privateStore || weightPenaltyLv4

/-- `ValidatePosition` admission: teleport-pending reports are ignored without
StopMove; immobile actors (`immobileGate`) are ignored and emit StopMove only
when the reported delta exceeds the immobile tolerance; the fall cooldown
ignores mobile actors; everything else is accepted. -/
def validatePositionAdmission (teleportPending dead fakeDeath canMove seated
    privateStore weightPenaltyLv4 falling flying : Bool) (dx dy dz : Rat) : Admission :=
  if teleportPending then .ignored
  else if immobileGate dead fakeDeath canMove seated privateStore weightPenaltyLv4 then
    if immobileStopNeeded dx dy dz then .ignoredStopMove else .ignored
  else if falling && !flying then .ignored
  else .accepted

/-! ## StopMove tolerance -/

/-- Native StopMove 3-D tolerance: accept the reported position within 512. -/
def stopMoveNativeAccepts (dx dy dz : Int) : Bool :=
  decide (dx * dx + dy * dy + dz * dz ≤ 512 * 512)

/-- JS StopMove is a relay-only notification: it never updates the actor
position (the next ValidatePosition commits). -/
def stopMoveJsUpdatesPosition : Bool := false

/-! ## MoveToLocation destination normalization -/

/-- Truncation toward zero of a rational (JS `Math.trunc`). -/
def truncRat (q : Rat) : Int :=
  if 0 ≤ q then Rat.floor q else -Rat.floor (-q)

/-- MoveToLocation destination Z: client floor Z plus actor size. The protocol
fields are integers, so the rational truncation is the identity; the identity
is recorded by `destinationZ_eq_truncRat`. -/
def destinationZ (dstZ size : Int) : Int := dstZ + size

/-- `PlayerMoveDestination` snap admission: not flying/in water/on a boat,
within the 9900 direct-distance bound, geodata present at both endpoints,
both height corrections within 64, the end cell differs from the destination
Z and the straight walk is clear. -/
def destinationSnapAllowed (fromX fromY fromZ toX toY dstZ size startCellZ endCellZ : Int)
    (flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight : Bool) : Bool :=
  let toZ := destinationZ dstZ size
  !(flying || stateWater || inWater || boat) &&
    decide (¬ (9900 * 9900 < (toX - fromX) * (toX - fromX) + (toY - fromY) * (toY - fromY))) &&
    hasGeoFrom && hasGeoTo &&
    decide (¬ (64 < Int.natAbs (startCellZ - fromZ))) &&
    decide (¬ (64 < Int.natAbs (endCellZ - toZ))) &&
    decide (endCellZ ≠ toZ) && canWalkStraight

/-- `PlayerMoveDestination`: resolve the destination Z to the end-cell floor
when the snap is admitted, otherwise keep the normalized destination Z. The
second component records whether the snap was applied. -/
def playerMoveDestination (fromX fromY fromZ toX toY dstZ size startCellZ endCellZ : Int)
    (flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight : Bool) : Int × Bool :=
  if destinationSnapAllowed fromX fromY fromZ toX toY dstZ size startCellZ endCellZ
      flying stateWater inWater boat hasGeoFrom hasGeoTo canWalkStraight = true then
    (endCellZ, true)
  else (destinationZ dstZ size, false)

/-! ## Movement heading -/

/-- JS `Math.round` on a rational (half toward +∞). -/
def jsRound (q : Rat) : Int := Rat.floor (q + 1 / 2)

/-- Rust `f64::round` on a rational (half away from zero). -/
def rustRound (q : Rat) : Int :=
  if 0 ≤ q then Rat.floor (q + 1 / 2) else -Rat.floor (-q + 1 / 2)

/-- C4 16-bit heading wrap: `raw & 0xFFFF` (two's-complement low 16 bits). -/
def wrap16 (raw : Int) : Nat := (Int.emod raw 65536).toNat

/-- Heading from the angle-scaled value `q = atan2(dy, dx) * 32768 / π`. -/
def headingFromQ (q : Rat) : Nat := wrap16 (jsRound q)

/-- Rust-round variant of the heading from the same angle-scaled value. -/
def headingFromQrust (q : Rat) : Nat := wrap16 (rustRound q)

/-- Heading of a movement delta with the zero-delta fallback: when
`dx = dy = 0` the previous heading is kept; otherwise the heading is
`headingFromQ` of the abstract angle-scaled value `q`. -/
def movementHeading (dx dy : Rat) (q : Rat) (fallback : Nat) : Nat :=
  if dx = 0 ∧ dy = 0 then fallback else headingFromQ q

/-- Fall damage emits SystemMessage 296 iff the damage is positive. -/
def fallMessage296 (damage : Nat) : Bool := decide (0 < damage)

/-- Fall cooldown deadline: `now + FALLING_VALIDATION_DELAY_MS`. -/
def fallCooldownUntil (now : Nat) : Nat := now + fallingValidationDelayMs

end C4Spec.Movement