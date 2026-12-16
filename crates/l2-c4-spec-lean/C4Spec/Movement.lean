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

end C4Spec.Movement
