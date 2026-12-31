import C4Spec.Rewards

/-! # Chronicle 4 world and actor rule specifications

Clean-room integer/boolean model of the D4 world/actor rules derived from the
pinned public C4/Lisvus references and the pre-cutover L2Solo JS:

* geodata cell decode, region/block/cell indexing, step rule, LOS clearance
  and the A* vertical heuristic (the promoted `l2-geodata-lean` pair remains
  the canonical proof for the first compute-only primitives);
* zone containment predicates (Z range, underground Z requirement, NPoly vs
  Cuboid upper edges, Giran Arena cuboid, siege battlefield AABB);
* aggro range/Z/silent/raid/festival predicates, spawn grace, town-guard
  engagement and festival swarm range;
* spawn period matrix, corpse decay time, Orfen bucket roll, Grand Boss
  integer-hour respawn and the seal-managed spawn predicate;
* restarts (availability, destination priority, Die flags, arena destination,
  escape/recall route policy), NPC AI choice table and loop thresholds,
  wander/return-home thresholds and control-impairment predicates.

The runtime keeps f64 geometry, RNG draws, timers and data tables in
tested-only vectors; this module models the deterministic rule predicates and
the exact integer boundaries. -/

namespace C4Spec.WorldRules

/-! ## Geodata primitives -/

/-- Sign-extend the 12 high bits of a cell value. -/
def signExtend12 (v : Nat) : Int :=
  if 2048 ≤ v then (v : Int) - 4096 else (v : Int)

/-- L2J complex/multilayer cell Z decode: `((raw & 0xFFF0) << 16) >> 17`. -/
def decodeCellZ (raw : Nat) : Int :=
  signExtend12 ((raw % 65536) / 16) * 8

/-- L2J cell NSWE mask: `raw & 0x000F`. -/
def decodeCellNswe (raw : Nat) : Nat := raw % 16

/-- `GeodataEngine.getRegionX`: `(x >> 15) + 20` (arithmetic shift 15 = floor div). -/
def regionX (x : Int) : Int := Int.ediv x 32768 + 20

/-- `GeodataEngine.getRegionY`: `(y >> 15) + 18`. -/
def regionY (y : Int) : Int := Int.ediv y 32768 + 18

/-- Local X inside a region: `x - ((regionX - 20) << 15)` = floor mod 32768. -/
def localX (x : Int) : Int := Int.emod x 32768

/-- Local Y inside a region. -/
def localY (y : Int) : Int := Int.emod y 32768

/-- 256x256 block index inside a region: `(((localX >> 7) & 255) * 256) + ((localY >> 7) & 255)`. -/
def blockIndex (x y : Int) : Nat :=
  ((localX x).toNat / 128 % 256) * 256 + ((localY y).toNat / 128 % 256)

/-- Cell index inside a block: `(((localX >> 4) & 7) * 8) + ((localY >> 4) & 7)`. -/
def cellInBlock (x y : Int) : Nat :=
  ((localX x).toNat / 16 % 8) * 8 + ((localY y).toNat / 16 % 8)

/-- NSWE direction bits: E=1, W=2, S=4, N=8. -/
def hasExitBit (nswe bit : Nat) : Bool := (nswe / bit) % 2 == 1

/-- Geodata step rule: the exit side is open, the destination has a floor and
the climb is at most 64; downward movement is always allowed. -/
def cellStepAllowed (fromNswe toNswe exitBit : Nat) (fromZ toZ : Int) : Bool :=
  hasExitBit fromNswe exitBit && (toNswe != 0) && decide (toZ - fromZ ≤ 64)

/-- `GeodataEngine` LOS clearance: the reference cell Z is at most 64 above
the current Z (`SEE_OVER_HEIGHT`). -/
def seeOverClear (curZ refZ : Int) : Bool := decide (curZ - refZ ≤ 64)

/-- A* vertical heuristic: `ceil(|endZ - cz| / 64) * 16`. -/
def verticalHeuristic (cz endZ : Int) : Nat :=
  ((Int.natAbs (endZ - cz) + 63) / 64) * 16

/-! ## Zones and containment -/

/-- Inclusive Z range check. -/
def inZRange (z minZ maxZ : Int) : Bool := decide (minZ ≤ z ∧ z ≤ maxZ)

/-- Town/peace zone containment Z gate: an underground zone requires a known Z;
a known Z must be in the optional range; a missing Z on a non-underground zone
skips the range (`Global.js` zoneContains). (The f64 outline ray cast is
vector-tested.) -/
def zoneContainsZ (underground zKnown : Bool) (z minZ maxZ : Int) : Bool :=
  (!underground || zKnown) && (!zKnown || inZRange z minZ maxZ)

/-- Axis-aligned 3D box used by siege battlefield, water and arena zones. -/
structure Aabb where
  minX : Int
  maxX : Int
  minY : Int
  maxY : Int
  minZ : Int
  maxZ : Int
  deriving DecidableEq, Repr

/-- Inclusive AABB containment (`l2-siege-core::contains_area` bounds step). -/
def aabbContains (x y z : Int) (b : Aabb) : Bool :=
  decide (b.minX ≤ x ∧ x ≤ b.maxX ∧ b.minY ≤ y ∧ y ≤ b.maxY ∧ b.minZ ≤ z ∧ z ≤ b.maxZ)

/-- Water zone containment: Z range plus XY bounds; `cuboid = true` includes
the upper XY edges, `false` (NPoly) excludes them. -/
def waterContains (cuboid : Bool) (x y z : Int) (b : Aabb) : Bool :=
  decide (b.minZ ≤ z ∧ z ≤ b.maxZ ∧ b.minX ≤ x ∧ b.minY ≤ y) &&
    (if cuboid then decide (x ≤ b.maxX ∧ y ≤ b.maxY)
      else decide (x < b.maxX ∧ y < b.maxY))

/-- Giran Arena bounding envelope (canonical C4 `giran_pvp_battle` polygon
`[(72493, 142263), (73493, 142264), (73493, 143261), (72495, 143258)]`,
Z bounds `-3850..-3350`). -/
def giranArena : Aabb :=
  { minX := 72493, maxX := 73493, minY := 142263, maxY := 143261, minZ := -3850, maxZ := -3350 }

/-- Canonical C4 Giran Arena 4-vertex polygon (`giran_pvp_battle`). -/
def giranArenaPolygon : List (Int × Int) :=
  [(72493, 142263), (73493, 142264), (73493, 143261), (72495, 143258)]

/-- Exact integer cross-product ray-crossing test for horizontal ray toward `+x`
against edge `(a, b)`, equivalent over `ℚ` to
`x < a.1 + (b.1 - a.1) * (y - a.2) / (b.2 - a.2)`. -/
def edgeCrossesInt (x y : Int) (a b : Int × Int) : Bool :=
  if (decide (a.2 > y)) == (decide (b.2 > y)) then false
  else
    let lhs := (x - a.1) * (b.2 - a.2)
    let rhs := (b.1 - a.1) * (y - a.2)
    if b.2 > a.2 then decide (lhs < rhs) else decide (lhs > rhs)

/-- Directed boundary edges of `giranArenaPolygon`. -/
def giranArenaEdges : List ((Int × Int) × (Int × Int)) :=
  [ ((72495, 143258), (72493, 142263))
  , ((72493, 142263), (73493, 142264))
  , ((73493, 142264), (73493, 143261))
  , ((73493, 143261), (72495, 143258)) ]

/-- Exact polygon + Z-range containment for canonical C4 Giran Arena (`giran_pvp_battle`). -/
def giranArenaContains (x y z : Int) : Bool :=
  inZRange z (-3850) (-3350) &&
    ((giranArenaEdges.filter (fun e => edgeCrossesInt x y e.1 e.2)).length % 2 == 1)

/-- Giran Arena restart point (`GiranArena.RESTART`). -/
def giranArenaRestart : Int × Int × Int := (73890, 142656, -3778)

/-- Giran Arena manager point (`GiranArena.NPC`). -/
def giranArenaNpc : Int × Int × Int := (73579, 142709, -3768)

/-- Peace-zone attack refusal: refuse when the attacker or the target is in a
peace zone. -/
def peaceAttackRefused (attackerPeace targetPeace : Bool) : Bool :=
  attackerPeace || targetPeace

/-- C4 peace-zone refusal text. -/
def peaceRefusalText : String := "You cannot attack players in a peace zone."

/-- Siege side from owner/registration (`l2-siege-core::rules::side`): defender
when the clan owns the castle; attacker when registered as attacker or when it
is the former owner; a defender registration is defender while there is no
battle or while the original owner still owns the castle, and attacker once a
battle is active for a different owner. -/
inductive SiegeSide
  | defender
  | attacker
  deriving DecidableEq, Repr

def siegeSide (owner clan originalOwner : Nat)
    (isAttackerReg isDefenderReg isFormerOwner battleActive : Bool) : Option SiegeSide :=
  if clan = 0 then none
  else if clan = owner then some .defender
  else if isAttackerReg || isFormerOwner then some .attacker
  else if isDefenderReg then
    (if !battleActive || originalOwner = owner then some .defender else some .attacker)
  else none

/-! ## Aggro, grace, guards and festival swarm -/

/-- Normal NPC aggro: 2-D range and `|dz| <= 400`. -/
def rangeAllowsNormal (horizontalSq dz range : Int) : Bool :=
  decide (horizontalSq ≤ range * range ∧ -400 ≤ dz ∧ dz ≤ 400)

/-- Siege-guard aggro: 3-D physical attack range. -/
def rangeAllowsSiegeGuard (horizontalSq dz range : Int) : Bool :=
  decide (horizontalSq + dz * dz ≤ range * range)

/-- Silent Move rule: normal mobs ignore a silent actor; raid bosses see
through it; a siege guard only detects a silent actor inside 250 units. -/
def silentAllows (silent raidBoss siegeGuard : Bool) (horizontalSq : Int) : Bool :=
  !silent || raidBoss || (siegeGuard && decide (horizontalSq ≤ 250 * 250))

/-- The range/Z/silent/festival part of `NpcAggro.engages`. -/
def aggroRangePass (siegeGuard festivalActive festivalMember festivalSwarm silent raidBoss : Bool)
    (baseRange horizontalSq : Int) (dz : Int) : Bool :=
  let range := if festivalActive && festivalSwarm then 1200 else baseRange
  (!festivalActive || festivalMember) &&
    (if siegeGuard then rangeAllowsSiegeGuard horizontalSq dz range
      else rangeAllowsNormal horizontalSq dz range) &&
    silentAllows silent raidBoss siegeGuard horizontalSq

/-- The full `NpcAggro.engages` predicate. -/
def aggroEngages (hostile townGuard dead inCombat eligible los : Bool)
    (siegeGuard festivalActive festivalMember festivalSwarm silent raidBoss : Bool)
    (baseRange horizontalSq : Int) (dz : Int) : Bool :=
  hostile && !townGuard && !dead && !inCombat && eligible &&
    aggroRangePass siegeGuard festivalActive festivalMember festivalSwarm silent raidBoss
      baseRange horizontalSq dz && los

/-- Discrete C4 spawn aggro grace delay in ms (`3..=7 s`: `3000 + (roll % 5) * 1000`). -/
def spawnAggroDelayMs (roll : Nat) : Nat := 3000 + (roll % 5) * 1000

/-- Whether a newly spawned attackable with `delayMs` grace is eligible at `now`. -/
def spawnGraceEligibleWithDelay (spawnAt now delayMs : Nat) : Bool :=
  decide (spawnAt + delayMs ≤ now)

/-- C4 spawn aggro grace: a newly spawned attackable is eligible only after
its sampled `3..=7 s` delay (`spawnAggroDelayMs roll`). -/
def spawnGraceEligible (spawnAt now roll : Nat) : Bool :=
  spawnGraceEligibleWithDelay spawnAt now (spawnAggroDelayMs roll)

/-- `TownGuard.canEngage`: karmic target, town guard (not a siege guard),
alive, idle, within 1000 units (2-D) and with LOS. -/
def townGuardEngages (isTownGuard siegeGuard karma alive inCombat los : Bool)
    (distSq : Int) : Bool :=
  isTownGuard && !siegeGuard && karma && alive && !inCombat && los &&
    decide (distSq ≤ 1000 * 1000)

/-! ## Spawn and respawn -/

/-- Spawn period normalization (`SpawnNpcs.normalizePeriod`). -/
inductive SpawnPeriod
  | always
  | day
  | night
  deriving DecidableEq, Repr

inductive DayMode
  | day
  | night
  deriving DecidableEq, Repr

def periodActive (p : SpawnPeriod) (m : DayMode) : Bool :=
  match p, m with
  | .always, _ => true
  | .day, .day => true
  | .night, .night => true
  | _, _ => false

/-- Corrupt/sweepable corpse decay time: `max(template, 30000)` when sweepable. -/
def corpseDecayMs (sweepable : Bool) (templateMs : Nat) : Nat :=
  if sweepable then max templateMs 30000 else templateMs

/-- `SpawnNpcs.shouldRespawn`: a positive respawn delay is required. -/
def respawnApplies (respawn : Nat) : Bool := decide (0 < respawn)

/-- Orfen (12169) three-coordinate bucket from a 0..99 roll. -/
def orfenBucket (roll : Nat) : Nat :=
  if roll < 40 then 0 else if roll < 70 then 1 else 2

/-- Grand Boss integer-hour delay: `(base - bias + bucket) * 3_600_000` ms. -/
def grandBossDelayMs (base bias bucket : Nat) : Nat :=
  (base - bias + bucket) * 3600000

/-- Day/night transition bumps `periodRevision` so stale respawn timers skip. -/
def dayNightRevision (oldRevision : Nat) (changed : Bool) : Nat :=
  if changed then oldRevision + 1 else oldRevision

/-- Seven Signs seal-managed spawn ids skipped from live spawn. -/
def sealManagedSpawn (selfId : Nat) : Bool :=
  selfId == 10283 || selfId == 10286 || selfId == 8092 || selfId == 8126

/-! ## Restart destinations, arena death and escape/recall -/

inductive RestartLocation
  | town
  | clanHall
  | castle
  | headquarters
  deriving DecidableEq, Repr

/-- `RestartPoint(location)` availability: location 1 needs an active clan-hall
destination outside a siege, 2 a castle destination, 3 siege headquarters. -/
def restartAvailable (loc : RestartLocation) (siegeActive hall castle hq : Bool) : Bool :=
  match loc with
  | .town => true
  | .clanHall => !siegeActive && hall
  | .castle => castle
  | .headquarters => hq

/-- Destination priority: arena death first, then clan hall, castle, siege
headquarters, siege town, then the C4 town/chaotic restart point. -/
def restartPriority (arenaDeath hall castle hq siegeTown : Bool) : Nat :=
  if arenaDeath then 0
  else if hall then 1
  else if castle then 2
  else if hq then 3
  else if siegeTown then 4
  else 5

/-- `Die.deathPacket` restart flags: clan hall (not in siege), castle, HQ. -/
def dieRestartFlags (siegeActive hall castle hq : Bool) : Bool × Bool × Bool :=
  (!siegeActive && hall, castle, hq)

/-- Recovery reason: `restart_to_clan_hall` only for a clan-hall restart that
is not an arena death; otherwise `restart_to_town`. -/
def restartRecoveryIsClanHall (usedClanHall arenaDeath : Bool) : Bool :=
  usedClanHall && !arenaDeath

/-- Escape/recall route policy: chaotic characters may only use a free walk or
meeting route to Floran Village. -/
def escapeRecallAllowed (karma : Nat) (townIsFloran feeZero noScroll walkOrMeeting : Bool) : Bool :=
  karma == 0 || (townIsFloran && feeZero && noScroll && walkOrMeeting)

/-! ## NPC AI boundaries -/

inductive SkillCategory
  | hardControl
  | sleep
  | root
  | mute
  | debuff
  | damage
  deriving DecidableEq, Repr

inductive AiType
  | fighter
  | mage
  | balanced
  | archer
  deriving DecidableEq, Repr

/-- `NpcCombatChoice.chance` in integer percent. -/
def skillChancePct : SkillCategory → Bool → AiType → AiType → Nat
  | .hardControl, true, _, _ => 10
  | .hardControl, false, _, _ => 7
  | .sleep, _, _, _ => 1
  | .root, _, _, _ => 8
  | .mute, _, _, .mage => 8
  | .mute, _, _, .balanced => 8
  | .mute, _, _, _ => 3
  | .debuff, true, .fighter, .mage => 6
  | .debuff, false, .fighter, .mage => 3
  | .debuff, true, .fighter, .archer => 6
  | .debuff, false, .fighter, .archer => 3
  | .debuff, true, .mage, .mage => 8
  | .debuff, false, .mage, .mage => 5
  | .debuff, true, .mage, _ => 7
  | .debuff, false, .mage, _ => 4
  | .debuff, true, _, _ => 8
  | .debuff, false, _, _ => 5
  | .damage, true, .mage, _ => 35
  | .damage, false, .mage, _ => 25
  | .damage, true, .balanced, .mage => 12
  | .damage, false, .balanced, .mage => 2
  | .damage, true, .balanced, _ => 12
  | .damage, false, .balanced, _ => 5
  | .damage, true, .archer, _ => 12
  | .damage, false, .archer, _ => 3
  | .damage, true, .fighter, .mage => 12
  | .damage, false, .fighter, .mage => 1
  | .damage, true, .fighter, _ => 12
  | .damage, false, .fighter, _ => 3

/-- `NpcCombatChoice.aiTypeFor`: explicit AI type, else long enemy spell ->
mage, attack radius >= 200 -> archer, else fighter. -/
def aiTypeFor (explicit : Option AiType) (hasLongEnemySpell : Bool) (attackRadius : Nat) : AiType :=
  match explicit with
  | some t => t
  | none => if hasLongEnemySpell then .mage else if 200 ≤ attackRadius then .archer else .fighter

/-- `NpcCombatChoice.reuseMs`: reuse is clamped to at least one second. -/
def reuseMs (reuse : Nat) : Nat := max 1000 reuse

/-- `Npc.js` out-of-reach forget distance (2-D). -/
def outOfReachForget (distance2d : Nat) : Bool := decide (1500 ≤ distance2d)

/-- `Npc.js` combat attack timeout. -/
def combatTimeout (elapsedMs : Nat) : Bool := decide (120000 ≤ elapsedMs)

/-- `Npc.isTargetInAttackRange`: 3-D distance <= attackRange + 1. -/
def targetInAttackRange (dist3d atkRange : Nat) : Bool := decide (dist3d ≤ atkRange + 1)

/-- `NpcWander` eligible kind gate: monsters only. -/
def wanderKinds (isMonster : Bool) : Bool := isMonster

/-- `NpcWander.awayFromHome` for a fixed coordinate: beyond 400 units. -/
def awayFromHomeFixed (distance2d : Nat) : Bool := decide (400 < distance2d)

/-- `NpcWander.awayFromHome` for a territory: beyond 300 units or outside
the polygon, and the home point must still be inside. -/
def awayFromHomeTerritory (distance2d : Nat) (insideFrom homeInside : Bool) : Bool :=
  (decide (300 < distance2d) || !insideFrom) && homeInside

/-- Control effects that suspend the NPC combat loop. -/
def impairmentSuspendsLoop (stun sleep paralyze fear : Bool) : Bool :=
  stun || sleep || paralyze || fear

/-- Root stops travel only: an in-range swing still lands. -/
def rootStopsTravelOnly (root : Bool) : Bool := root

/-- Physical mute does not block NPC AI or auto-attack. -/
def physicalMuteBlocksAi : Bool := false

/-! ## Depth-round specification additions -/

/-! ### Peace-zone refusal packet -/

/-- Say2 refusal packet for a refused attack in a peace zone. -/
structure PeaceRefusal where
  sayKind : Nat
  text : String
  deriving DecidableEq, Repr

def peaceRefusalPacket (attackerPeace targetPeace : Bool) : Option PeaceRefusal :=
  if peaceAttackRefused attackerPeace targetPeace then
    some { sayKind := 0, text := peaceRefusalText }
  else none

/-! ### Aggro detection with time grace -/

/-- `NpcAggro.engages` with the spawn-grace time gate folded in: the target is
eligible only from `eligibleAt` onward. -/
def aggroEngagesAt (eligibleAt now : Nat) (hostile townGuard dead inCombat : Bool)
    (siegeGuard festivalActive festivalMember festivalSwarm silent raidBoss : Bool)
    (baseRange horizontalSq dz : Int) (los : Bool) : Bool :=
  aggroEngages hostile townGuard dead inCombat (decide (eligibleAt ≤ now)) los siegeGuard
    festivalActive festivalMember festivalSwarm silent raidBoss baseRange horizontalSq dz

def effectiveAggroRange (festivalActive festivalSwarm : Bool) (baseRange : Int) : Int :=
  if festivalActive && festivalSwarm then 1200 else baseRange

/-! ### Town-guard classification model -/

/-- City prefixes of the C4/Lisvus city-guard names. -/
inductive GuardCity
  | gludio | dion | giran | oren | aden | goddard | rune | innadril | heine
  deriving DecidableEq, Repr

/-- Guard roles of the C4/Lisvus city-guard names. -/
inductive GuardRole
  | guard | knight | wizard | cleric
  deriving DecidableEq, Repr

/-- Structured form of the guard-name regex
`^(Gludio|Dion|Giran|Oren|Aden|Goddard|Rune|Innadril|Heine)\b.*\b(Guard|Knight|Wizard|Cleric)\b|^Guard$`:
a bare `Guard` role or a city prefix with any guard role. -/
def guardNameNested (city : Option GuardCity) (role : Option GuardRole) : Bool :=
  match city, role with
  | none, some .guard => true
  | some _, some _ => true
  | _, _ => false

/-- Town-guard classification: a siege-guard type overrides the template;
otherwise the NPC kind `Guard`, the bare `Guard` name or a city-guard name
classifies it as a town guard. -/
def isTownGuardModel (kindGuard : Bool) (city : Option GuardCity) (role : Option GuardRole)
    (siegeGuard : Bool) : Bool :=
  !siegeGuard && (kindGuard || guardNameNested city role)

/-- Full town-guard engagement predicate using the structured classification. -/
def townGuardCanEngage (kindGuard : Bool) (city : Option GuardCity) (role : Option GuardRole)
    (siegeGuard karmaPos alive idle los : Bool) (distSq : Int) : Bool :=
  townGuardEngages (isTownGuardModel kindGuard city role siegeGuard) siegeGuard karmaPos alive idle
    los distSq

/-! ### Spawn rules -/

/-- Orfen bucket from an RNG roll in `[0, 1)`: 40% / 30% / 30% table. -/
def orfenBucketRoll (roll : Rat) : Nat :=
  if roll < 2 / 5 then 0 else if roll < 7 / 10 then 1 else 2

/-- Orfen coordinate selection from the roll (three ordered coordinates). -/
def orfenCoords (roll : Rat) (c0 c1 c2 : Int × Int × Int) : Int × Int × Int :=
  if roll < 2 / 5 then c0 else if roll < 7 / 10 then c1 else c2

/-- Explicit-coordinate spawns: each coordinate repeated `total` times. -/
def repeatCoords (total : Nat) : List (Int × Int × Int) → List (Int × Int × Int)
  | [] => []
  | c :: rest => List.replicate total c ++ repeatCoords total rest

/-- Territory/spawn Z: geodata height when available, otherwise the area
upper bound `bounds[0].maxZ`. -/
def spawnZ (hasGeo : Bool) (geoZ maxZ : Int) : Int := if hasGeo then geoZ else maxZ

/-- Spawn heading: a Monster with `head == 0` gets a random 16-bit heading;
otherwise the configured heading is kept. -/
def spawnHead (isMonster : Bool) (head randomHead : Nat) : Nat :=
  if isMonster && head == 0 then randomHead else head

/-- `SpawnNpcs.respawnDelayMs`: `round((max(0,respawn) - max(0,bias) + roll * max(0,bias) * 2) * 1000)`
for an RNG roll in `[0, 1)`; the rounded result is an integer millisecond delay. -/
def respawnDelayMs (respawn bias : Nat) (roll : Rat) : Int :=
  Rat.floor (((respawn : Rat) - (bias : Rat) + roll * (bias : Rat) * 2) * 1000 + 1 / 2)

/-- Grand Boss integer-hour delay from an RNG roll clamped to `[0, 0.999999999]`:
`(base - bias + floor(roll * (2*bias + 1)))` hours. -/
def grandBossRollDelayMs (base bias : Nat) (roll : Rat) : Nat :=
  (base - bias + (Rat.floor (roll * ((2 * bias + 1 : Nat) : Rat))).toNat) * 3600000

/-- Game-time minute inside the 4-hour day/night cycle (10 real seconds per
game minute, 1,440 game minutes per cycle). -/
def gameMinuteAt (elapsedSeconds : Nat) : Nat := (elapsedSeconds / 10) % 1440

/-- Night is game minutes `0..359` (the first hour of the 4-hour cycle). -/
def isGameNight (gameMinute : Nat) : Bool := decide (gameMinute < 360)

/-- Corpse removal failure retry delay and discard threshold. -/
def corpseRetryDelayMs : Nat := 1000
def corpseDiscardAfterFailures : Nat := 3
def corpseDiscard (failures : Nat) : Bool := decide (corpseDiscardAfterFailures ≤ failures)

/-- Seven Signs seal-managed spawn ids. -/
def sealManagedSpawnList : List Nat := [10283, 10286, 8092, 8126]

/-! ### Restart outcomes and escape/recall policy -/

/-- Restart destination decision for `RestartPoint(location)`. -/
inductive RestartDecision
  | failed
  | arenaDeath
  | clanHall
  | castle
  | headquarters
  | siegeTown
  | town
  deriving DecidableEq, Repr

structure RestartOutcome where
  failed : Bool
  destination : RestartDecision
  recoveryReason : String
  followCompanions : Bool
  deriving DecidableEq, Repr

/-- Full `RestartPoint` destination/flags decision: locations 1/2/3 require a
clan-hall (outside a siege), castle or siege-headquarters destination and fail
with ActionFailed when missing; the destination priority is arena death, clan
hall, castle, headquarters, siege town, then the C4 town/chaotic restart point;
the recovery reason is `restart_to_clan_hall` only for a clan-hall restart that
is not an arena death; companions follow unless the restart is a castle or
headquarters restart. -/
def restartOutcome (location : Nat) (siegeActive hall castle hq arenaDeath siegeTown : Bool) :
    RestartOutcome :=
  let hallRestart := location = 1 && !siegeActive && hall
  let castleRestart := location = 2 && castle
  let flagRestart := location = 3 && hq
  if (location = 1 && !hallRestart) || (location = 2 && !castleRestart) ||
      (location = 3 && !flagRestart) then
    { failed := true, destination := .failed, recoveryReason := "",
      followCompanions := false }
  else
    { failed := false,
      destination :=
        if arenaDeath then .arenaDeath
        else if hallRestart then .clanHall
        else if castleRestart then .castle
        else if flagRestart then .headquarters
        else if siegeTown then .siegeTown
        else .town,
      recoveryReason :=
        if hallRestart && !arenaDeath then "restart_to_clan_hall" else "restart_to_town",
      followCompanions := !(castleRestart || flagRestart) }

/-- Recall/escape route methods: walk, a numbered meeting route, or other. -/
inductive RecallMethod
  | walk
  | meeting (id : Nat)
  | other
  deriving DecidableEq, Repr

/-- `Karma.closesTowns`: any positive karma keeps the character out of towns. -/
def escapeClosesTowns (karma : Nat) : Bool := decide (0 < karma)

/-- `Karma.townFor`: chaotic characters are routed to Floran Village. -/
def escapeTownFor (karma : Nat) (town : String) : String :=
  if escapeClosesTowns karma then "Floran Village" else town

/-- A recall method is allowed when walking or when it is a numbered meeting
route (`meeting:<positive id>`). -/
def recallMethodAllowed : RecallMethod → Bool
  | .walk => true
  | .meeting id => decide (1 ≤ id)
  | .other => false

/-- Escape/recall route policy: calm characters may use any town/route;
chaotic characters may only use a free, non-scroll walk or meeting route to
Floran Village. -/
def escapeRecallAllowedMethod (karma : Nat) (town : String) (feeZero noScroll : Bool)
    (method : RecallMethod) : Bool :=
  !escapeClosesTowns karma ||
    (decide (town = "Floran Village") && feeZero && noScroll && recallMethodAllowed method)

/-! ### NPC AI boundaries (depth round) -/

def combatStartDelayMs : Nat := 1000
def jsCombatTickMs : Nat := 100
def nativeCombatTickHz : Nat := 32
def wanderWalkRateDenominator : Nat := 30
def wanderDriftRange : Nat := 200
def wanderTerritoryRadius : Nat := 300
def wanderStepCap : Nat := 400

/-- NPC combat skill selection priority result. -/
inductive SkillPick
  | none
  | selfBuff
  | hardControl
  | sleep
  | root
  | mute
  | debuff
  | damage
  deriving DecidableEq, Repr

/-- First eligible category in the C4/JS selection order: self-buff > hard
control > sleep > root > mute > debuff > damage. -/
def selectSkillPick (selfBuffAvail hardControlAvail sleepAvail rootAvail muteAvail
    debuffAvail damageAvail : Bool) : SkillPick :=
  if selfBuffAvail then .selfBuff
  else if hardControlAvail then .hardControl
  else if sleepAvail then .sleep
  else if rootAvail then .root
  else if muteAvail then .mute
  else if debuffAvail then .debuff
  else if damageAvail then .damage
  else .none

/-- Skill chance roll gate: `roll * 100 <= chance` for an RNG roll in `[0, 1)`
and a chance percentage. -/
def skillRollHits (chance : Nat) (roll : Rat) : Bool :=
  decide (roll * 100 ≤ (chance : Rat))

/-- Wander walk roll: `floor(roll * 30) == 0` for an RNG roll in `[0, 1)`. -/
def walkRollAdvances (roll : Rat) : Bool := decide (Rat.floor (roll * 30) = 0)

/-- Control-effect movement/attack gates. -/
def canMoveUnderControl (stun sleep paralyze fear root : Bool) : Bool :=
  !impairmentSuspendsLoop stun sleep paralyze fear && !root

def canAttackUnderControl (stun sleep paralyze fear : Bool) : Bool :=
  !impairmentSuspendsLoop stun sleep paralyze fear

/-- Silence blocks casting; physical mute does not block melee. -/
def silenceBlocksCast (silenced physicalMute : Bool) : Bool := silenced && !physicalMute

/-- A fake-dead target ends the fight (preserving the aggressive state). -/
def fakeDeadEndsFight (fakeDead : Bool) : Bool := fakeDead

/-- Return-home teleport when the NPC is unseen or its walk is blocked. -/
def wanderReturnTeleports (unseen blocked : Bool) : Bool := unseen || blocked

end C4Spec.WorldRules
