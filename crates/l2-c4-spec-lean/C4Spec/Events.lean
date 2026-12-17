/-! # Chronicle 4 fishing activity and Dimensional Rift access parameterized models

C4 fishing skill/water/cast/catch rules and Dimensional Rift room/party/passage rules are
authority-blocked and content-bound (issues 348/327; Q635 content is owned by D7). No
canonical tables exist in the pre-cutover JS/data or native runtime. This module models the
structural gates with caller-supplied parameters and proves only parameterized invariants
— no canonical numeric value is asserted as proven. -/

namespace C4Spec.Events

/-- Authority-blocked fishing activity parameters supplied by the caller. -/
structure FishingActivityParams where
  minSkillLevel : Nat
  requiresWater : Bool
  requiresRod : Bool
  requiresNoChargedShot : Bool
  hasCatchTable : Bool
  deriving DecidableEq, Repr

/-- Cast gate: skill level, optional water/rod/no-charged-shot requirements, and a catch
table must exist for any catch to be possible. -/
def fishingCastAllowed (p : FishingActivityParams) (skillLevel : Nat) (inWater rodEquipped
    chargedShot : Bool) : Bool :=
  decide (p.minSkillLevel ≤ skillLevel ∧ (p.requiresWater → inWater = true) ∧
    (p.requiresRod → rodEquipped = true) ∧
    (p.requiresNoChargedShot → chargedShot = false) ∧ p.hasCatchTable = true)

/-- Catch gate: an active cast with a catch table; water required when configured. -/
def fishingCatchAllowed (p : FishingActivityParams) (castActive inWater : Bool) : Bool :=
  decide (p.hasCatchTable = true ∧ castActive = true ∧ (p.requiresWater → inWater = true))

/-- Authority-blocked Dimensional Rift parameters supplied by the caller (room count,
party size bounds, level threshold and Q635 prerequisite flag). -/
structure RiftParams where
  roomCount : Nat
  partyMin : Nat
  partyMax : Nat
  minLevel : Nat
  requiresQ635 : Bool
  deriving DecidableEq, Repr

/-- Rift passage gate: Q635 prerequisite when configured, level and party bounds, a room
index within `roomCount`, and an open room. -/
def riftPassageAllowed (p : RiftParams) (q635Active : Bool) (level : Nat) (partySize roomIndex : Nat)
    (roomOpen : Bool) : Bool :=
  decide ((p.requiresQ635 → q635Active = true) ∧ p.minLevel ≤ level ∧
    p.partyMin ≤ partySize ∧ partySize ≤ p.partyMax ∧
    roomIndex < p.roomCount ∧ roomOpen = true)

end C4Spec.Events
