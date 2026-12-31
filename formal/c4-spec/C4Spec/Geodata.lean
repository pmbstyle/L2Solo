import C4Spec.WorldRules

/-! # Chronicle 4 geodata, barrier and zone-geometry math model

Exact-integer, boolean and rational model of the D4 geodata and world-geometry
rules:

* geodata cell codec dispatch (flat / complex / multilayer), nearest-layer
  selection (minimum distance, earliest layer on ties) and the missing /
  unknown / virtual-obstacle fallbacks;
* region, block and cell index mapping and the 64-unit climb step rule;
* the line-of-sight clearance / same-cell / near-2D / barrier branches and the
  A* vertical heuristic;
* Garden of Eva door planes and castle-siege barrier footprints, closed masks
  and the door-target bypass;
* rational polygon ray-casting containment, the Z-gate composition for town
  and peace zones, siege side / participant predicates, water zones and
  drowning, and the Giran Arena cuboid.

Runtime coordinates and Z values are `f64` (or `f32` snapshots); the model
below is the exact integer / ideal-real semantics, while the oracle vectors pin
the `f64` behaviour and the data tables. -/

namespace C4Spec.Geodata

open C4Spec.WorldRules

/-! ## Cell codec dispatch and nearest-layer selection -/

/-- Sign-extend a 16-bit little-endian flat-block Z word. -/
def signExtend16 (raw : Nat) : Int :=
  if 32768 ≤ raw then (raw : Int) - 65536 else (raw : Int)

/-- One decoded geodata layer: floor Z and NSWE mask. -/
structure Layer where
  z : Int
  nswe : Nat
  deriving DecidableEq, Repr

/-- Complex/multilayer 16-bit cell word → `(z, nswe)`: the sign-extended 12-bit
cell value times 8 and the low nibble. -/
def decodeWord (raw : Nat) : Layer :=
  { z := decodeCellZ raw, nswe := decodeCellNswe raw }

/-- Flat-block cell: int16 Z and open NSWE (`15`). -/
def decodeFlat (raw : Nat) : Layer :=
  { z := signExtend16 raw, nswe := 15 }

/-- Block kinds of the L2J region file. -/
inductive BlockKind
  | flat
  | complex
  | multilayer
  deriving DecidableEq, Repr

/-- Nearest-layer selection: minimum `|layer.z - queryZ|` (integer query Z),
earliest layer on ties. Returns the selected index, layer and distance. -/
def nearestFrom (q : Int) : List Layer → Option (Nat × Layer × Nat)
  | [] => none
  | l :: rest =>
    let d := Int.natAbs (l.z - q)
    match nearestFrom q rest with
    | none => some (0, l, d)
    | some (j, lj, dj) => if d ≤ dj then some (0, l, d) else some (j + 1, lj, dj)

/-- Selected nearest-layer index. -/
def nearestLayerIndex (layers : List Layer) (q : Int) : Option Nat :=
  (nearestFrom q layers).map (fun t => t.1)

/-- Selected nearest-layer Z. -/
def nearestZ (layers : List Layer) (q : Int) : Option Int :=
  (nearestFrom q layers).map (fun t => t.2.1.z)

/-- Decode the selected layer for a geodata block. `payload` is the list of
16-bit words read for the cell (one word for flat/complex, the layer words for
multilayer); `queryZ` is the actor Z used to select the nearest multilayer
layer; `inputZ` is the fallback Z for missing or unknown blocks. -/
def decodeBlock (kind : BlockKind) (payload : List Nat) (queryZ inputZ : Int) : Layer :=
  match kind with
  | .flat =>
    match payload with
    | r :: _ => decodeFlat r
    | [] => { z := inputZ, nswe := 15 }
  | .complex =>
    match payload with
    | r :: _ => decodeWord r
    | [] => { z := inputZ, nswe := 15 }
  | .multilayer =>
    let layers := payload.map decodeWord
    match nearestFrom queryZ layers with
    | some (_, l, _) => l
    | none => { z := inputZ, nswe := 15 }

/-- Missing region / unknown block fallback: input Z and NSWE 15. -/
def missingCell (inputZ : Int) : Layer := { z := inputZ, nswe := 15 }

/-- Region-file block dispatch by block type byte: `0` flat, `1` complex,
`2` multilayer, anything else unknown (missing-cell fallback). -/
def decodeRegionBlock (btype : Nat) (payload : List Nat) (queryZ inputZ : Int) : Layer :=
  match btype with
  | 0 => decodeBlock .flat payload queryZ inputZ
  | 1 => decodeBlock .complex payload queryZ inputZ
  | 2 => decodeBlock .multilayer payload queryZ inputZ
  | _ => missingCell inputZ

/-- Virtual-obstacle fallback: input Z and NSWE 0 (blocked). -/
def blockedCell (inputZ : Int) : Layer := { z := inputZ, nswe := 0 }

/-! ## Region, block and cell indexing -/

/-- Cell index inside a region: `(localX >> 4 & 255) * 256 + (localY >> 4 & 255)`. -/
def regionCellIndex (x y : Int) : Nat :=
  ((localX x).toNat / 16 % 256) * 256 + ((localY y).toNat / 16 % 256)

/-- Region-local coordinate from the region index and the region offset. -/
def localXFromRegion (x : Int) : Int := x - (regionX x - 20) * 32768

def localYFromRegion (y : Int) : Int := y - (regionY y - 18) * 32768

/-- The step rule's maximum climb. -/
def maxLayerStep : Nat := 64

/-! ## Line-of-sight branches -/

/-- Near-2D shortcut condition: squared 2-D distance strictly under `4096`
(i.e. under 64 units). -/
def losNear2d (dx dy : Int) : Bool := decide (dx * dx + dy * dy < 4096)

/-- Vertical clearance over a reference layer: `curZ - refZ ≤ 64`. -/
def losSeeOver (curZ refZ : Int) : Bool := decide (curZ - refZ ≤ 64)

/-- LOS decision for the branches that do not need the major-axis cell walk.
`walkClear` is the outcome of the walk loop (modelled as an abstract input;
the walk itself is pinned by oracle vectors). -/
def losDecision (siegeBarrier gardenBarrier closedStart closedEnd : Bool)
    (sameCell near2d bothData : Bool) (sameCellHasData : Bool) (z tz : Int)
    (walkClear : Bool) : Bool :=
  if siegeBarrier || gardenBarrier || closedStart || closedEnd then false
  else if sameCell then (!sameCellHasData || z = tz)
  else if near2d && bothData then decide (Int.natAbs (z - tz) ≤ 64)
  else walkClear

/-! ## Rational geometry primitives -/

/-- Axis-aligned rational box; the zone/barrier data uses integer coordinates,
but the measured segment endpoints are `f64` (rational in the model). -/
structure Box3 where
  minX : Rat
  maxX : Rat
  minY : Rat
  maxY : Rat
  minZ : Rat
  maxZ : Rat
  deriving DecidableEq, Repr

structure Point3 where
  x : Rat
  y : Rat
  z : Rat
  deriving DecidableEq, Repr

/-- Segment AABB overlap proposition: `max(x,tx) >= minX && min(x,tx) <= maxX && ...`. -/
@[reducible] def overlapsProp (b : Box3) (p q : Point3) : Prop :=
  max p.x q.x ≥ b.minX ∧ min p.x q.x ≤ b.maxX ∧
    max p.y q.y ≥ b.minY ∧ min p.y q.y ≤ b.maxY ∧
    max p.z q.z ≥ b.minZ ∧ min p.z q.z ≤ b.maxZ

/-- Segment AABB overlap (decidable wrapper). -/
def overlaps (b : Box3) (p q : Point3) : Bool := decide (overlapsProp b p q)

/-! ## Garden of Eva door barriers -/

structure GardenDoor where
  bounds : Box3
  deriving DecidableEq, Repr

/-- One Garden door plane hit proposition: overlap, non-zero denominator,
segment ratio in `(0, 1]` (an endpoint on the plane is ignored so an actor
standing on a closing plane can step away), and the intersection point inside
the door box. -/
@[reducible] def gardenDoorHitProp (d : GardenDoor) (p q : Point3) : Prop :=
  let b := d.bounds
  let a := b.maxY - b.minY
  let bb := b.minX - b.maxX
  let den := a * (q.x - p.x) + bb * (q.y - p.y)
  let ratio := -(a * (p.x - b.minX) + bb * (p.y - b.minY)) / den
  let px := p.x + (q.x - p.x) * ratio
  let py := p.y + (q.y - p.y) * ratio
  let pz := p.z + (q.z - p.z) * ratio
  overlapsProp b p q ∧ den ≠ 0 ∧ 0 < ratio ∧ ratio ≤ 1 ∧
    b.minX ≤ px ∧ px ≤ b.maxX ∧ b.minY ≤ py ∧ py ≤ b.maxY ∧
      b.minZ ≤ pz ∧ pz ≤ b.maxZ

/-- One Garden door plane hit. -/
def gardenDoorHit (d : GardenDoor) (p q : Point3) : Bool := decide (gardenDoorHitProp d p q)

/-- Garden blocking proposition: only the closed state (`state = 1`) blocks and
some door plane is hit. -/
@[reducible] def gardenBlocksProp (state : Nat) (doors : List GardenDoor) (p q : Point3) : Prop :=
  state = 1 ∧ ∃ d ∈ doors, gardenDoorHitProp d p q

/-- Garden blocking: only the closed state (`state = 1`) blocks; inactive
(`0`) and open (`2`) never block. -/
def gardenBlocks (state : Nat) (doors : List GardenDoor) (p q : Point3) : Bool :=
  decide (gardenBlocksProp state doors p q)

/-! ## Castle siege door barriers -/

/-- One castle barrier plane footprint: segment-local frame `(tx, ty)` along the
door, normal `(nx, ny)`, plane offset across, Z bounds and padded along-range. -/
structure SiegeDoor where
  position : Point3
  tx : Rat
  ty : Rat
  nx : Rat
  ny : Rat
  plane : Rat
  minZ : Rat
  maxZ : Rat
  minAlong : Rat
  maxAlong : Rat
  deriving DecidableEq, Repr

/-- Footprint of an axis-aligned gate rectangle. The longest edge of the
default four-point footprint is chosen (ties keep edge `(0,1)`): a wide gate
uses the horizontal edge (normal along Y), a tall gate the vertical edge
(normal along X); `padding` is 0 for wall groups and 1 otherwise so the gate
leaves close the two-unit S4 data seam. -/
def siegeFootprintAxis (b : Box3) (widthGeHeight : Bool) (padding : Rat)
    (position : Point3) : SiegeDoor :=
  if widthGeHeight then
    { position := position, tx := 1, ty := 0, nx := 0, ny := 1,
      plane := (b.minY + b.maxY) / 2, minZ := b.minZ, maxZ := b.maxZ,
      minAlong := b.minX - padding, maxAlong := b.maxX + padding }
  else
    { position := position, tx := 0, ty := 1, nx := -1, ny := 0,
      plane := -(b.minX + b.maxX) / 2, minZ := b.minZ, maxZ := b.maxZ,
      minAlong := b.minY - padding, maxAlong := b.maxY + padding }

/-- A closed castle door plane hit proposition: closed bit set, not a
door-target bypass, non-zero normal advance, ratio in `[0, 1]` (inclusive),
height inside `[minZ, maxZ]` and along-range inside `[minAlong, maxAlong]`. -/
@[reducible] def siegeDoorBlocksProp (d : SiegeDoor) (closed : Bool) (p q : Point3)
    (allowDoorTarget : Bool) : Prop :=
  let dx := q.x - p.x
  let dy := q.y - p.y
  let dz := q.z - p.z
  let delta := dx * d.nx + dy * d.ny
  let ratio := (d.plane - (p.x * d.nx + p.y * d.ny)) / delta
  let height := p.z + ratio * dz
  let along := (p.x + ratio * dx) * d.tx + (p.y + ratio * dy) * d.ty
  closed = true ∧ ¬(allowDoorTarget = true ∧ (p = d.position ∨ q = d.position)) ∧
    delta ≠ 0 ∧ 0 ≤ ratio ∧ ratio ≤ 1 ∧
      d.minZ ≤ height ∧ height ≤ d.maxZ ∧ d.minAlong ≤ along ∧ along ≤ d.maxAlong

/-- A closed castle door plane hit. -/
def siegeDoorBlocks (d : SiegeDoor) (closed : Bool) (p q : Point3)
    (allowDoorTarget : Bool) : Bool :=
  decide (siegeDoorBlocksProp d closed p q allowDoorTarget)

/-- Slot blocking proposition: the segment overlaps the slot bounds and at
least one closed door blocks it. -/
@[reducible] def siegeBlocksProp (slotBounds : Box3) (doors : List (SiegeDoor × Bool)) (p q : Point3)
    (allowDoorTarget : Bool) : Prop :=
  overlapsProp slotBounds p q ∧
    ∃ d ∈ doors, d.2 = true ∧ siegeDoorBlocksProp d.1 true p q allowDoorTarget

/-- Slot blocking. -/
def siegeBlocks (slotBounds : Box3) (doors : List (SiegeDoor × Bool)) (p q : Point3)
    (allowDoorTarget : Bool) : Bool :=
  decide (siegeBlocksProp slotBounds doors p q allowDoorTarget)

/-! ## Rational polygon containment (zones) -/

structure Point2 where
  x : Rat
  y : Rat
  deriving DecidableEq, Repr

/-- A polygon edge from `a` to `b`. -/
structure Edge where
  a : Point2
  b : Point2
  deriving DecidableEq, Repr

/-- Does the horizontal ray from `p` toward `+x` cross edge `(a, b)`?
Horizontal edges never cross; crossing is strict on the endpoint convention
`(a.y > p.y) != (b.y > p.y)` and `p.x < x_int`. -/
def rayCrosses (p : Point2) (e : Edge) : Bool :=
  if (e.a.y > p.y) == (e.b.y > p.y) then false
  else
    let xint := e.a.x + (p.y - e.a.y) * (e.b.x - e.a.x) / (e.b.y - e.a.y)
    decide (p.x < xint)

/-- Number of ray crossings of a polygon edge list. -/
def crossings (edges : List Edge) (p : Point2) : Nat :=
  (edges.filter (fun e => rayCrosses p e)).length

/-- Odd-even polygon containment over an explicit edge list. -/
def polygonContains (edges : List Edge) (p : Point2) : Bool :=
  crossings edges p % 2 == 1

/-- Inclusive rational box prefilter for a polygon zone. -/
structure Box2 where
  minX : Rat
  maxX : Rat
  minY : Rat
  maxY : Rat
  deriving DecidableEq, Repr

def box2Contains (b : Box2) (p : Point2) : Bool :=
  decide (b.minX ≤ p.x ∧ p.x ≤ b.maxX ∧ b.minY ≤ p.y ∧ p.y ≤ b.maxY)

/-- Zone polygon containment: bbox prefilter then odd-even ray cast. -/
def zonePolyContains (b : Box2) (edges : List Edge) (p : Point2) : Bool :=
  box2Contains b p && polygonContains edges p

/-- In-memory zone record used by the peace/town containment predicates. -/
structure Zone where
  isTown : Bool
  isPeace : Bool
  underground : Bool
  minZ : Int
  maxZ : Int
  bbox : Box2
  edges : List Edge
  deriving DecidableEq, Repr

/-- Zone containment: XY polygon plus the Z gate (underground requires a known
Z; a known Z must be inside `[minZ, maxZ]`; a missing Z on a non-underground
zone skips the range check). -/
def zoneContains (zn : Zone) (zKnown : Bool) (z : Int) (p : Point2) : Bool :=
  zonePolyContains zn.bbox zn.edges p && zoneContainsZ zn.underground zKnown z zn.minZ zn.maxZ

/-- A point is in a peace zone when any peace zone contains it. -/
def inPeaceZone (zones : List Zone) (zKnown : Bool) (z : Int) (p : Point2) : Bool :=
  zones.any (fun zn => zn.isPeace && zoneContains zn zKnown z p)

/-- A point is in a town zone when any town outline contains it (Floran
included). -/
def inTownZone (zones : List Zone) (zKnown : Bool) (z : Int) (p : Point2) : Bool :=
  zones.any (fun zn => zn.isTown && zoneContains zn zKnown z p)

/-! ## Siege battlefield containment and participant sides -/

/-- Inclusive rational AABB containment. -/
def box3Contains (b : Box3) (p : Point3) : Bool :=
  decide (b.minX ≤ p.x ∧ p.x ≤ b.maxX ∧ b.minY ≤ p.y ∧ p.y ≤ b.maxY ∧
    b.minZ ≤ p.z ∧ p.z ≤ b.maxZ)

/-- Battlefield containment: inclusive AABB bounds, and when the area has
polygon points (non-empty edge list) also odd-even polygon containment. -/
def siegeAreaContains (b : Box3) (edges : List Edge) (hasPolygon : Bool)
    (p : Point3) : Bool :=
  box3Contains b p &&
    (if hasPolygon then polygonContains edges { x := p.x, y := p.y } else true)

/-- Siege participant: an active siege, a non-none side, containment in the
battlefield, and an attacker does not already own another castle. -/
def siegeParticipant (activeSiege : Bool) (side : Option SiegeSide)
    (insideBattlefield : Bool) (attackerOwnsOtherCastle : Bool) : Bool :=
  activeSiege && side.isSome && insideBattlefield &&
    !(side = some .attacker && attackerOwnsOtherCastle)

/-! ## Water zones and drowning -/

structure WaterZone where
  cuboid : Bool
  box : Aabb
  deriving DecidableEq, Repr

/-- Water-zone containment: global Z bounds plus per-zone Z/XY containment
(cuboid includes the upper XY edges, NPoly excludes them). -/
def inWaterZone (globalMinZ globalMaxZ : Int) (zones : List WaterZone)
    (x y z : Int) : Bool :=
  inZRange z globalMinZ globalMaxZ && zones.any (fun w => waterContains w.cuboid x y z w.box)

/-- Drowning breath duration: `max(0, floor(60000 * breathMul + breathAdd))` ms. -/
def breathDurationMs (breathMul breathAdd : Rat) : Nat :=
  let q := Rat.floor (60000 * breathMul + breathAdd)
  (if q ≤ 0 then (0 : Int) else q).toNat

/-- Drowning damage per tick: `max(1, maxHp / 100)`. -/
def drownDamage (maxHp : Rat) : Rat :=
  if maxHp / 100 ≤ 1 then 1 else maxHp / 100

/-- Console-visible drowning damage: `floor(max(1, maxHp / 100))`. -/
def drownConsole (maxHp : Rat) : Nat := (Rat.floor (drownDamage maxHp)).toNat

/-- Drowning tick interval. -/
def drownTickMs : Nat := 1000

/-! ## Giran Arena polygon and A* vertical heuristic -/

/-- Inclusive rational bounding envelope for the canonical C4 Giran Arena
polygon (`giran_pvp_battle`). -/
def giranArenaBox : Box3 :=
  { minX := 72493, maxX := 73493, minY := 142263, maxY := 143261,
    minZ := -3850, maxZ := -3350 }

/-- Canonical C4 Giran Arena 4-vertex polygon edges (`giran_pvp_battle`). -/
def giranArenaPolyEdges : List Edge :=
  [ { a := { x := 72495, y := 143258 }, b := { x := 72493, y := 142263 } }
  , { a := { x := 72493, y := 142263 }, b := { x := 73493, y := 142264 } }
  , { a := { x := 73493, y := 142264 }, b := { x := 73493, y := 143261 } }
  , { a := { x := 73493, y := 143261 }, b := { x := 72495, y := 143258 } } ]

/-- Giran Arena containment: finite rational coordinates inside the inclusive
envelope and the 4-vertex `giran_pvp_battle` polygon. -/
def giranArenaInside (x y z : Rat) : Bool :=
  siegeAreaContains giranArenaBox giranArenaPolyEdges true { x := x, y := y, z := z }

/-- Vertical A* heuristic closed form: `ceil(|endZ - cz| / 64) * 16`. -/
def astarHeuristic (cz endZ : Int) : Nat := verticalHeuristic cz endZ

end C4Spec.Geodata