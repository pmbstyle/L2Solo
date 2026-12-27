import C4Spec.Rewards

/-! # Chronicle 4 siege, castle and clan-hall specification

Clean-room boolean/integer model of the C4 siege and castle rules from the pinned
pre-cutover L2Solo JS reference (`Siege/Rules.js`, `CastleSiege.js`, `Runtime.js`,
`CastleServices.js`, `CastleFinance.js`, `ClanHall/{Policy,Runtime,Services}.js`):

* `side`: owner defends; registered attacker/form former owner attacks; a
  registered defender is a defender until a battle changes ownership, then an
  attacker; zero/neutral clans have no side;
* registration eligibility (`MIN_CLAN_LEVEL = 4`, leader, registration window,
  not during an active siege, attacker must not own another castle);
* viewer-relative siege `RelationChanged` bits `0x200` participant, `0x400`
  attacker, `0x800` ally when both participate in the same active siege, `0x1000`
  enemy when the clans differ and at least one side is an attacker;
* artifact capture: every artifact must be sealed by the capturing clan (`seals`
  all equal the clan), at most one owner per castle;
* siege mass teleporter delay (30s while any life tower lives, 480s when all are
  dead), headquarters placement and siege-skill gates, castle service/regalia/
  mercenary permissions, and defender/attacker restart destination priority;
* clan-hall bid eligibility, `floor(amount * 0.9)` cancel refund, rent payment
  and repossession after a missed weekly rent, and function-service disable
  thresholds.

Timing/window arithmetic (`first_window`/`next_start_at`) and the full data
tables remain tested-only vectors; runtime capture/ownership is open (issue 334)
and clan-hall state is absent. -/

namespace C4Spec.Siege

inductive Side | none | defender | attacker deriving DecidableEq, Repr

/-- `Siege/Rules.side`: owner first, then attacker registration/former owner,
then defender registration (defender while no battle or ownership unchanged,
attacker after an ownership change), else none. -/
def side (owner actorClan : Nat) (registration : Side) (hasBattle formerOwner : Bool)
    (originalOwner : Nat) : Side :=
  if actorClan = 0 then .none
  else if actorClan = owner then .defender
  else if registration = .attacker || formerOwner then .attacker
  else if registration = .defender && (!hasBattle || originalOwner = owner) then .defender
  else if registration = .defender then .attacker
  else .none

def minClanLevel : Nat := 4

/-- Registration window: open only while no siege is active and
`now < startsAt - applicationLead` (encoded without subtraction as
`now + lead < startsAt`). -/
def registrationOpen (active : Bool) (now startsAt lead : Nat) : Bool :=
  !active && now + lead < startsAt

/-- Leader of a level-4+ clan may change registration before close; an attacker
must not already own another castle (defender registration is not blocked by
another castle ownership). -/
def canRegister (hasClan : Nat) (isLeader : Bool) (level : Nat) (active : Bool)
    (now startsAt lead : Nat) (ownsAnother attacker : Bool) : Bool :=
  0 < hasClan && isLeader && minClanLevel ≤ level &&
  registrationOpen active now startsAt lead && (!attacker || !ownsAnother)

def bitParticipant : Nat := 512
def bitAttacker : Nat := 1024
def bitAlly : Nat := 2048
def bitEnemy : Nat := 4096

/-- `Siege/Runtime.relation(actor, viewer)` contribution to `RelationChanged`:
actor must be an active participant; `0x400` is added for attackers; when the
viewer also participates in the same active siege, `0x1000` enemy is added for
different clans with at least one attacker, otherwise `0x800` ally. -/
def relationBits (active participant attacker : Bool) (viewerActive viewerParticipant
    viewerAttacker sameClan : Bool) : Nat :=
  if !active || !participant then 0
  else bitParticipant + (if attacker then bitAttacker else 0) +
    (if viewerActive && viewerParticipant then
       (if !sameClan && (attacker || viewerAttacker) then bitEnemy else bitAlly)
     else 0)

/-- Final capture requires at least one artifact and every sealed artifact owned
by the capturing clan (multi-artifact castles need all seals by the same clan). -/
def captureComplete (seals : List Nat) (clanId : Nat) : Bool :=
  !seals.isEmpty && seals.all (fun s => s = clanId)

/-- Siege mass teleporter delay from `l2_economy_verified::siege_mass_teleporter_delay_ms`:
30 seconds when any life tower is alive, 8 minutes when all are dead. -/
def massTeleporterDelay (allTowersDead : Bool) : Nat :=
  if allTowersDead then 480000 else 30000

inductive RestartDest | headquarters | massPlatform | defenderCastle | town deriving DecidableEq, Repr

/-- Restart destination priority: attacker's live headquarters flag, then the
defender mass platform (active siege) or defender restart (inactive), else town. -/
def restartDestination (attackerHqAlive defender : Bool) (activeSiege : Bool) : RestartDest :=
  if attackerHqAlive then .headquarters
  else if defender then (if activeSiege then .massPlatform else .defenderCastle)
  else .town

/-- Siege headquarters placement: registered attacker on an active battlefield,
clan leader level 4+, inside the headquarters field, outside the no-headquarters
and castle-grounds zones, on dry ground, and no headquarters already placed. -/
def hqPlacementAllowed (active attacker attackerLeader leaderLevel4 inHqField : Bool)
    (inNoHqArea inCastleGrounds onDryGround existingHq : Bool) : Bool :=
  active && attacker && attackerLeader && leaderLevel4 && inHqField &&
  !inNoHqArea && !inCastleGrounds && onDryGround && !existingHq

/-- Castle service auto-renew: pay `periods * fee` when treasury spendable
covers it. -/
def autoRenewAllowed (spendable due : Nat) : Bool := due ≤ spendable

/-- Castle service renewal deletes the function when treasury spendable cannot
cover the due amount; unlike clan-hall functions, castle renewal has no weekly-rent
reserve. -/
def serviceDisable (spendable due : Nat) : Bool :=
  spendable < due

/-- Castle regalia: goods 6834-6840 are for owner-clan members; crown 6841 only
for the castle lord. -/
def regaliaAllowed (ownerMember lord itemIsCrown : Bool) : Bool :=
  if itemIsCrown then lord else ownerMember

/-- Mercenary ticket posting: lord only, inside the mercenary zone within 60,
not during an active siege. -/
def mercenaryPostAllowed (lord inZone within60 siegeActive : Bool) : Bool :=
  lord && inZone && within60 && !siegeActive

/-- Clan-hall auction bid eligibility (leader, level 2+, not dissolving, hall
open and unowned, clan does not own a hall, bid is a safe integer >= minimum and
strictly above the previous bid). -/
def hallBidAllowed (level : Nat) (hasClan isLeader dissolving alreadyOwns auctionOpen : Bool)
    (amount minimum previous : Nat) : Bool :=
  2 ≤ level && hasClan && isLeader && !dissolving && !alreadyOwns && auctionOpen &&
  minimum ≤ amount && previous < amount

/-- Cancelling a clan-hall bid refunds `floor(amount * 0.9)` (10% fee). -/
def hallCancelRefund (amount : Nat) : Nat := amount * 9 / 10

/-- Rent is payable when treasury spendable covers the due amount; missed rent
repossesses the hall once `rentDueAt + 1 week <= now`. -/
def hallRentPayable (spendable due : Nat) : Bool := due ≤ spendable

def hallRepossess (spendable due rentDueAt now week : Nat) : Bool :=
  spendable < due && rentDueAt + week ≤ now


/-! ## Siege zones, structures, registration, capture, services and clan halls -/

/-- A 3-D axis-aligned inclusive bounds box. -/
structure Bounds3 where
  minX : Int
  minY : Int
  minZ : Int
  maxX : Int
  maxY : Int
  maxZ : Int
  deriving DecidableEq, Repr

structure Point3 where
  x : Int
  y : Int
  z : Int
  deriving DecidableEq, Repr

/-- Inclusive bounds containment (`locX >= minX && locX <= maxX` and likewise for Y and Z). -/
def inBounds (p : Point3) (b : Bounds3) : Bool :=
  decide (b.minX ≤ p.x) && decide (p.x ≤ b.maxX) &&
  decide (b.minY ≤ p.y) && decide (p.y ≤ b.maxY) &&
  decide (b.minZ ≤ p.z) && decide (p.z ≤ b.maxZ)

/-- Edge-crossing predicate for the odd-even horizontal ray from `p` to +x: the edge
crosses the ray when the endpoints straddle `p.y` (`>` on both sides) and the
intersection x-coordinate is strictly right of `p.x`. Modelled in exact rationals;
the JS/Rust reference evaluates the same formula in f64 (pinned by oracle vectors). -/
def edgeCross (p : Point3) (a b : Int × Int) : Bool :=
  if (a.2 > p.y) = (b.2 > p.y) then false
  else
    let lhs := (p.x - a.1) * (b.2 - a.2)
    let rhs := (b.1 - a.1) * (p.y - a.2)
    if a.2 < b.2 then decide (lhs < rhs) else decide (lhs > rhs)

/-- Closed polygon edge list (previous vertex -> current vertex, wrapping to the first). -/
def polygonEdges : List (Int × Int) → List ((Int × Int) × (Int × Int))
  | [] => []
  | first :: rest =>
    let rec go (prev : Int × Int) : List (Int × Int) → List ((Int × Int) × (Int × Int))
      | [] => [(prev, first)]
      | cur :: tail => (prev, cur) :: go cur tail
    go first rest

/-- Odd-even point-in-polygon parity (ray casting along +x). -/
def inPolygon (p : Point3) (points : List (Int × Int)) : Bool :=
  (polygonEdges points).foldl
    (fun parity edge => if edgeCross p edge.1 edge.2 then !parity else parity) false

structure ZoneArea where
  bounds : Bounds3
  points : List (Int × Int)
  deriving DecidableEq, Repr

/-- A zone area contains the point when the bounds pass and either no polygon exists or
the odd-even polygon test passes. -/
def containsArea (p : Point3) (area : ZoneArea) : Bool :=
  inBounds p area.bounds && (area.points.isEmpty || inPolygon p area.points)

/-- A zone is the union of its areas (`areas.some`). -/
def containsZone (p : Point3) (areas : List ZoneArea) : Bool :=
  areas.any (containsArea p)

/-- Tax-region cell X: arithmetic right shift `locX >> 15` = floor division by 32768, plus 20. -/
def cellX (locX : Int) : Int := locX.fdiv 32768 + 20

/-- Tax-region cell Y: `(locY >> 15) + 18`. -/
def cellY (locY : Int) : Int := locY.fdiv 32768 + 18

/-- First table row matching `(rx, ry)`. -/
def lookupTerritory (table : List (Int × Int × Nat)) (rx ry : Int) : Option Nat :=
  match table.find? (fun row => row.1 == rx && row.2.1 == ry) with
  | some row => some row.2.2
  | none => none

/-- `territoryCastleId(locX, locY)` over the sorted 87-cell tax table. -/
def territoryCastleId (table : List (Int × Int × Nat)) (locX locY : Int) : Option Nat :=
  lookupTerritory table (cellX locX) (cellY locY)

/-- The 87 sorted `(regionX, regionY, castleId)` cells from the C4 castle tax table
(`data/World/c4_castle_services.json` `taxRegions`). -/
def territoryTable : List (Int × Int × Nat) :=
  [
  (15, 23, 1), (15, 24, 1), (15, 25, 1), (16, 20, 1), (16, 21, 1), (16, 22, 1),
  (16, 23, 1), (16, 24, 1), (16, 25, 1), (17, 19, 4), (17, 20, 1), (17, 21, 1),
  (17, 22, 1), (17, 23, 1), (17, 24, 1), (17, 25, 1), (18, 10, 2), (18, 18, 4),
  (18, 19, 4), (18, 20, 4), (18, 21, 1), (18, 22, 1), (18, 23, 1), (18, 24, 1),
  (18, 25, 1), (19, 10, 4), (19, 18, 4), (19, 19, 4), (19, 21, 1), (19, 22, 1),
  (19, 23, 1), (19, 24, 1), (19, 26, 1), (20, 10, 5), (20, 18, 4), (20, 19, 4),
  (20, 20, 4), (20, 21, 2), (20, 22, 2), (20, 23, 2), (20, 24, 3), (20, 26, 1),
  (21, 18, 4), (21, 19, 4), (21, 20, 4), (21, 21, 2), (21, 22, 2), (21, 23, 3),
  (21, 24, 3), (21, 25, 3), (22, 17, 4), (22, 18, 4), (22, 19, 4), (22, 20, 4),
  (22, 21, 3), (22, 22, 3), (22, 23, 6), (22, 24, 6), (22, 25, 6), (23, 16, 7),
  (23, 17, 4), (23, 18, 5), (23, 19, 5), (23, 20, 5), (23, 21, 3), (23, 22, 3),
  (23, 23, 6), (23, 24, 6), (23, 25, 6), (24, 14, 7), (24, 15, 7), (24, 16, 7),
  (24, 17, 5), (24, 18, 5), (24, 19, 5), (24, 20, 5), (24, 21, 3), (24, 23, 6),
  (25, 14, 7), (25, 15, 7), (25, 16, 7), (25, 17, 5), (25, 18, 5), (25, 19, 5),
  (25, 20, 5), (25, 21, 3), (26, 14, 7)
  ]

/-- Siege door groups: outer, inner, wall and service doors. -/
inductive DoorGroup | outer | inner | wall | service deriving DecidableEq, Repr

/-- Door row: typed HP, group, interior/invulnerable/defaultOpen flags and attackable gate. -/
structure DoorRow where
  id : Nat
  group : DoorGroup
  hp : Nat
  interior : Bool
  invulnerable : Bool
  defaultOpen : Bool
  attackable : Bool
  deriving DecidableEq, Repr

structure TowerRow where
  id : Nat
  hp : Nat
  deriving DecidableEq, Repr

/-- Guard row: npc id, leash 1800, heal threshold under 60% and guard skill 4027. -/
structure GuardRow where
  id : Nat
  npcId : Nat
  leash : Nat
  healThreshold : Nat
  skillId : Nat
  deriving DecidableEq, Repr

structure SiegeStructureData where
  doors : List DoorRow
  towers : List TowerRow
  guards : List GuardRow
  npcTemplates : Nat
  guardSkills : Nat
  deriving DecidableEq, Repr

def towerRebuildHp : Nat := 5000
def guardLeashRange : Nat := 1800
def guardHealThresholdPct : Nat := 60
def guardSkillId : Nat := 4027

def doorRowValid (d : DoorRow) : Bool := decide (0 < d.hp)
def towerRowValid (t : TowerRow) : Bool := decide (0 < t.id) && decide (0 < t.hp)
def guardRowValid (g : GuardRow) : Bool := decide (0 < g.id) && decide (0 < g.npcId)

/-- Data-integrity predicate for the siege structure catalog: 80 doors, 35 life towers,
37 NPC templates, 4 distinct guard skill ids (GUARD_SKILLS has 82 rows over 37
guard NPCs; skill ids 4026, 4027, 4045, 4290); every row has a positive id and
(for towers/doors) positive HP. Individual rows stay data-audited rather than
formalized. -/
def structureDataValid (s : SiegeStructureData) : Bool :=
  s.doors.length = 80 && s.towers.length = 35 && s.npcTemplates = 37 && s.guardSkills = 4 &&
  s.doors.all doorRowValid && s.towers.all towerRowValid && s.guards.all guardRowValid

/-- Attackers damage a door only when it is attackable; HP persists clamped at zero. -/
def applyDoorDamage (d : DoorRow) (damage : Nat) : DoorRow :=
  if d.attackable then { d with hp := d.hp - min d.hp damage } else d

def doorOpen (d : DoorRow) : Bool := decide (d.hp = 0)

/-- Outer breach: any outer or wall door is open (HP 0). -/
def outerBreached (doors : List DoorRow) : Bool :=
  doors.any (fun d => (d.group = DoorGroup.outer || d.group = DoorGroup.wall) && doorOpen d)

/-- Guards respawn only while at least one life tower is alive. -/
def guardRespawnAllowed (towers : List TowerRow) : Bool :=
  towers.any (fun t => decide (0 < t.hp))

/-- Guard heal target rule: under 60% HP. -/
def guardHealTarget (hp maxHp : Nat) : Bool := decide (100 * hp < guardHealThresholdPct * maxHp)

/-- Siege weapon skills 4079/4230 affect doors only; other skills are unaffected. -/
def weaponSkillDoorOnly (skillId : Nat) (targetIsDoor : Bool) : Bool :=
  if skillId = 4079 || skillId = 4230 then targetIsDoor else true

/-- Ordered registration result codes (`CastleSiege.apply`). -/
inductive RegCode
  | ok | noClan | notLeader | levelTooLow | closed | ownsAnotherCastle
  deriving DecidableEq, Repr

/-- Registration-change eligibility: clan leader of level >= 4, open window, and an
attacker must not already own another castle. -/
def registrationCheck (hasClan : Nat) (isLeader : Bool) (level : Nat) (active : Bool)
    (now startsAt lead : Nat) (ownsAnother attacker : Bool) : RegCode :=
  if hasClan = 0 then .noClan
  else if !isLeader then .notLeader
  else if level < minClanLevel then .levelTooLow
  else if !registrationOpen active now startsAt lead then .closed
  else if attacker && ownsAnother then .ownsAnotherCastle
  else .ok

/-- Registration entry side state: none, attacker, approved defender, pending defender. -/
inductive RegSide | none | attacker | defender | pending deriving DecidableEq, Repr

inductive RegAction | attack | defend | cancel | approve deriving DecidableEq, Repr

def setReg (regs : Nat → RegSide) (clan : Nat) (side : RegSide) : Nat → RegSide :=
  fun c => if c = clan then side else regs c

/-- Registration action transition: approval by the owner of a pending defender, cancel
of an own entry, owner auto-defender, attacker registration (refused when the clan owns
another castle), and defender request stored as pending. Refusals leave the map unchanged. -/
def applyRegistration (action : RegAction) (actorClan : Nat) (isLeader : Bool) (level : Nat)
    (active : Bool) (now startsAt lead : Nat) (ownsAnother : Bool) (owner : Nat)
    (regs : Nat → RegSide) (target : Nat) : Nat → RegSide :=
  if actorClan = 0 || !isLeader then regs
  else if level < minClanLevel then regs
  else if !registrationOpen active now startsAt lead then regs
  else if action = RegAction.approve then
    (if owner = actorClan && regs target = RegSide.pending then
      setReg regs target RegSide.defender else regs)
  else if action = RegAction.cancel then
    (if regs actorClan ≠ RegSide.none then setReg regs actorClan RegSide.none else regs)
  else if actorClan = owner then regs
  else if action = RegAction.attack then
    (if ownsAnother then regs else setReg regs actorClan RegSide.attacker)
  else if action = RegAction.defend then
    (if owner = 0 then regs else setReg regs actorClan RegSide.pending)
  else regs

/-- Siege participant predicate: active siege, inside the battlefield, a non-none side,
and an attacker must not own another castle. -/
def participant (active inBattlefield ownsAnother : Bool) (s : Side) : Bool :=
  decide (active = true ∧ inBattlefield = true ∧ s ≠ Side.none ∧
    (s ≠ Side.attacker ∨ ownsAnother = false))

/-- Artifact-sealing gate: registered attacker participant, clan leader level >= 4,
artifact target, distance <= 120, LOS, breached outer/wall doors, required inner doors
open and the artifact not already sealed by the same clan. -/
def sealAllowed (registeredAttacker leaderLevel4 targetIsArtifact within120 hasLos
    outerDoorsOpen innerDoorsOpen alreadySealed : Bool) : Bool :=
  registeredAttacker && leaderLevel4 && targetIsArtifact && within120 && hasLos &&
  outerDoorsOpen && innerDoorsOpen && !alreadySealed

/-- Siege capture state cleared on capture (seals/doors/entrants), recording the former
owner and the takeover count. -/
structure CaptureState where
  owner : Nat
  captured : Bool
  seals : List Nat
  formerOwner : Nat
  takeover : Nat
  doorsCleared : Bool
  entrantsCleared : Bool
  deriving DecidableEq, Repr

def applyCapture (st : CaptureState) (clan : Nat) : CaptureState :=
  { owner := clan, captured := true, seals := [], formerOwner := st.owner,
    takeover := st.takeover + 1, doorsCleared := true, entrantsCleared := true }

/-- Final-seal predicate for a castle with `artifactCount` artifacts: the new seal makes
`held.length + 1` seals, which must equal the artifact count, and every held seal plus
the new one must belong to the capturing clan. -/
def sealCompletes (artifactCount : Nat) (held : List Nat) (clan : Nat) : Bool :=
  decide (held.length + 1 = artifactCount) && captureComplete (held ++ [clan]) clan

/-- Record a seal by `clan`: a completing seal clears the seal list and captures;
otherwise the new seal is appended. -/
def sealRecord (artifactCount : Nat) (held : List Nat) (clan : Nat) : List Nat × Bool :=
  if sealCompletes artifactCount held clan then ([], true) else (held ++ [clan], false)

/-- Capture step: applies the capture transition only when the new seal completes the
artifact set for the capturing clan. -/
def sealStep (artifactCount : Nat) (st : CaptureState) (held : List Nat) (clan : Nat) :
    Option CaptureState :=
  if sealCompletes artifactCount held clan then some (applyCapture st clan) else none

/-- Siege skills: 246 Seal of Ruler, 247 Headquarters, 13/299 siege summons. -/
def isSiegeSkill (skillId : Nat) : Bool :=
  decide (skillId = 246 ∨ skillId = 247 ∨ skillId = 13 ∨ skillId = 299)

/-- Only registered attackers on an active battlefield may use siege skills; 246/247 also
require a level-4+ clan leader. -/
def siegeSkillAllowed (skillId : Nat) (active attacker leader leaderLevel4 : Bool) : Bool :=
  decide (active = true ∧ attacker = true ∧ isSiegeSkill skillId = true ∧
    ((skillId = 246 ∨ skillId = 247) → leader = true ∧ leaderLevel4 = true))

/-- A live headquarters flag. -/
structure HqFlag where
  clanId : Nat
  hp : Nat
  posX : Int
  posY : Int
  deriving DecidableEq, Repr

/-- Rival headquarters flags: other clans' flags with positive HP. -/
def rivalHeadquarters (flags : List HqFlag) (clan : Nat) : List HqFlag :=
  flags.filter (fun f => decide (f.clanId ≠ clan) && decide (0 < f.hp))

/-- Destroying a headquarters flag (HP 0) records it as the last fallen flag. -/
def lastFallenFlagAfter (flagHp : Nat) (clan : Nat) (prev : Option Nat) : Option Nat :=
  if flagHp = 0 then some clan else prev

/-- Castle service kinds with C4 fee tables and periods (daily; teleport weekly). -/
inductive ServiceKind | hp | mp | exp | teleport | support deriving DecidableEq, Repr

def hpFeeTable : List (Nat × Nat) :=
  [(80, 1000), (120, 1500), (180, 2250), (240, 3270), (300, 5166)]
def mpFeeTable : List (Nat × Nat) :=
  [(5, 2000), (15, 6500), (30, 13750), (40, 20000)]
def expFeeTable : List (Nat × Nat) :=
  [(15, 9000), (25, 15000), (35, 21000), (50, 30000)]
def teleportFeeTable : List (Nat × Nat) :=
  [(1, 7000), (2, 14000)]
def supportFeeTable : List (Nat × Nat) :=
  [(1, 7000), (2, 21000), (3, 37000), (4, 52000)]

def tableFee (table : List (Nat × Nat)) (level : Nat) : Option Nat :=
  match table.find? (fun row => row.1 == level) with
  | some row => some row.2
  | none => none

def serviceFee (kind : ServiceKind) (level : Nat) : Option Nat :=
  match kind with
  | .hp => tableFee hpFeeTable level
  | .mp => tableFee mpFeeTable level
  | .exp => tableFee expFeeTable level
  | .teleport => tableFee teleportFeeTable level
  | .support => tableFee supportFeeTable level

/-- Period length: teleport is weekly (604800000 ms), other castle services are daily. -/
def servicePeriodMs (kind : ServiceKind) : Nat :=
  if kind = .teleport then 604800000 else 86400000

/-- Missed period count for an expired function: 0 while `until > now`, otherwise
`floor((now - until) / periodMs) + 1`. -/
def missedPeriods (periodMs now expiry : Nat) : Nat :=
  if now < expiry then 0 else (now - expiry) / periodMs + 1

/-- Auto-renewal due total: `fee * missedPeriods`. -/
def renewalDue (fee periodMs now expiry : Nat) : Nat :=
  fee * missedPeriods periodMs now expiry

/-- Castle recovery scope: EXP recovery works in the territory, HP/MP only inside the
castle grounds. -/
def recoveryAllowed (kind : ServiceKind) (inCastleGrounds inTerritory : Bool) : Bool :=
  if kind = .exp then inTerritory else inCastleGrounds

/-- Derived siege death-penalty context: zone/participant from the active battlefield and
a held side; killer-is-siege-NPC flag from the killer model (D1 owns the penalty formula). -/
structure SiegeDeathContext where
  siegeZone : Bool
  siegeParticipant : Bool
  killerSiegeNpc : Bool
  deriving DecidableEq, Repr

def deriveSiegeDeathContext (active inBattlefield holdsSide killerIsGuard : Bool) : SiegeDeathContext :=
  { siegeZone := active && inBattlefield,
    siegeParticipant := active && inBattlefield && holdsSide,
    killerSiegeNpc := killerIsGuard }

/-- D1-facing no-penalty condition: a siege participant killed by a playable character
or a siege-NPC guard. -/
def siegeNoPenaltyContext (ctx : SiegeDeathContext) (killerPlayable : Bool) : Bool :=
  ctx.siegeParticipant && (killerPlayable || ctx.killerSiegeNpc)

/-- `evictInside` moves characters whose side is not allowed (e.g. non-allowed on
start/capture) out of the battlefield. -/
def evictInside (allowed : Bool) : Bool := !allowed

/-- A clan-hall bid with amount, placement timestamp and clan id. -/
structure HallBid where
  amount : Nat
  placedAt : Nat
  clanId : Nat
  deriving DecidableEq, Repr

/-- Bid comparison: higher amount wins; ties break by earlier `placedAt`, then lower
`clanId`. -/
def hallBidBetter (a b : HallBid) : Bool :=
  b.amount < a.amount ||
  (a.amount = b.amount && (a.placedAt < b.placedAt ||
    (a.placedAt = b.placedAt && a.clanId < b.clanId)))

/-- Fold step for auction settlement: keep the better of the current best and a new bid. -/
def hallPick (best b : HallBid) : HallBid :=
  if hallBidBetter b best = true then b else best

/-- Settle an auction: the best bid by `hallBidBetter`, or none when there are no bids. -/
def hallSettle (bids : List HallBid) : Option HallBid :=
  match bids with
  | [] => none
  | first :: rest => some (rest.foldl hallPick first)

/-- Weekly-rent grace: repossess when spendable cannot cover the due amount and
`rentDueAt + week <= now`. -/
def hallRentDays : Nat := 86400000
def hallWeekMs : Nat := 604800000

/-- Clan-hall function service disable uses a two-week rent reserve:
`spendable < due + 2 * weeklyRent` (castle services have no weekly-rent reserve). -/
def hallServiceDisable (spendable due weeklyRent : Nat) : Bool :=
  spendable < due + 2 * weeklyRent

/-- Clan-hall ownership state for settle/repossess transitions. -/
structure HallState where
  owner : Nat
  round : Nat
  rentDueAt : Nat
  serviceDueAt : Nat
  functions : List Nat
  doorsOpen : Bool
  deriving DecidableEq, Repr

/-- Settle an auction round: a winner becomes owner with rent/service due; with no
eligible bidder the round advances and ownership is unchanged. -/
def hallSettleWinner (st : HallState) (winner : Option HallBid) (now : Nat) : HallState :=
  match winner with
  | some bid =>
    { owner := bid.clanId, round := st.round, rentDueAt := now,
      serviceDueAt := now + hallRentDays, functions := [], doorsOpen := false }
  | none => { st with round := st.round + 1 }

/-- Repossession clears the owner, advances the round, clears functions and closes doors. -/
def hallRepossessState (st : HallState) : HallState :=
  { st with owner := 0, round := st.round + 1, functions := [], doorsOpen := false }

/-! ## Clan-hall canonical reference auction/rent edge rules (DEC-20/D-04)

The canonical four-build cross-check rules below are added alongside the L2Solo simulation-policy
state machine above. Canonical: seller-chosen auction duration in days (auto-sale
uses 7 days at 10% tax); per-hall deposit from the clan warehouse at listing,
returned on a successful sale and forfeited on cancellation or no successful
bids; rent cost failures keep the next-cost deadline/fail count while fail < 8
and clear them into the auto-sale state at fail >= 8; no-bid settlement is no
sale with no round bump; unowned halls auto-sell when state 1 or when the state-4
auto-sell timer has elapsed. The L2Solo 1-day round, round bump, weekly
repossess and two-week service reserve remain simulation-policy helpers. -/

/-- One auction day in seconds (canonical seller-chosen `nDay`). -/
def hallAuctionDaySec : Nat := 86400
/-- Canonical auto-sale duration in days (`RequestAgitAutoSell` nDay=7). -/
def hallAutoSellDay : Nat := 7
/-- Canonical sale tax percent (`agit_auction.auction_tax` = 10). -/
def hallSaleTaxPct : Nat := 10
/-- Canonical manual bid-cancel tax percent (server passes nTax=10; auto-cancel 0). -/
def hallBidCancelTaxPct : Nat := 10
/-- Canonical 7-day sale-cancel lockout (`InCancelPenalty` = 604800 s). -/
def hallCancelLockoutSec : Nat := 604800
/-- Canonical rent cost-failure limit: `SetNextCost` keeps the deadline/fail
count while fail < 8 and clears them + enters auto-sale state at fail >= 8. -/
def hallRentFailLimit : Nat := 8

/-- Canonical auction end preview: `now + nDay * 86400` seconds (seller chooses
`nDay` days). -/
def hallAuctionEnd (now nDay : Nat) : Nat := now + nDay * hallAuctionDaySec

/-- Canonical next-cost schedule state: true while `cost_fail < 8`. -/
def hallNextCostActive (costFail : Nat) : Bool := costFail < hallRentFailLimit

/-- Canonical auction deposit outcome: the per-hall deposit is returned on a
successful sale and forfeited on cancellation or when there are no successful
bids. -/
inductive HallDepositOutcome | returned | forfeited deriving DecidableEq, Repr

def hallDepositOutcome (sold cancelled : Bool) : HallDepositOutcome :=
  if sold && !cancelled then .returned else .forfeited

/-- Canonical no-bid settlement (reference auction-settlement DB procedure): no sale, owner and
round unchanged; the auction id is cleared and next_cost/cost_fail reset.
L2Solo's round-bump/no-bid re-auction is simulation policy (`hallSettleWinner`). -/
def hallSettleWinnerPts (st : HallState) (winner : Option HallBid) (now : Nat) : HallState :=
  match winner with
  | some bid =>
    { owner := bid.clanId, round := st.round, rentDueAt := now,
      serviceDueAt := now + hallRentDays, functions := [], doorsOpen := false }
  | none => st

/-- Canonical unowned-hall auto-sale trigger: state 1, or state 4 with the
auto-sell flag set and its timer elapsed. -/
def hallAutoSellTriggered (owner state : Nat) (autoSellFlag : Bool) (autoSellAt now : Nat) : Bool :=
  owner = 0 && (state = 1 || (autoSellFlag && state = 4 && autoSellAt ≤ now))

/-! ## Clan-hall function tables, gating and reserve -/

/-- Managed clan-hall function kinds. -/
inductive HallFunctionKind | hp | mp | exp | support deriving DecidableEq, Repr

def hallHpFees : List (Nat × Nat) :=
  [(20, 700), (40, 800), (80, 1000), (100, 1167), (120, 1500), (140, 1750), (160, 2000),
   (180, 2250), (200, 2500), (220, 3250), (240, 3750), (260, 4250), (300, 5167)]
def hallMpFees : List (Nat × Nat) :=
  [(5, 2000), (10, 3750), (15, 6500), (25, 11250), (30, 13750), (40, 20000)]
def hallExpFees : List (Nat × Nat) :=
  [(5, 3000), (10, 6000), (15, 9000), (25, 15000), (30, 18000), (35, 21000),
   (40, 23334), (50, 30000)]
def hallSupportFees : List (Nat × Nat) :=
  [(1, 2500), (2, 5000), (3, 7000), (4, 11000), (5, 21000), (6, 36000), (7, 37000),
   (8, 52000)]

/-- Allowed levels by function kind and hall grade (`ClanHall/Policy.js`). -/
def hallAllowedLevels (kind : HallFunctionKind) (grade : Nat) : List Nat :=
  match kind, grade with
  | HallFunctionKind.hp, 1 => [40, 100, 160]
  | HallFunctionKind.hp, 2 => [80, 140, 200, 260]
  | HallFunctionKind.hp, 3 => [80, 120, 180, 240, 300]
  | HallFunctionKind.mp, 1 => [5, 15, 25]
  | HallFunctionKind.mp, 2 => [5, 15, 30]
  | HallFunctionKind.mp, 3 => [5, 15, 30, 40]
  | HallFunctionKind.exp, 1 => [5, 15, 30]
  | HallFunctionKind.exp, 2 => [5, 15, 25, 40]
  | HallFunctionKind.exp, 3 => [15, 25, 35, 50]
  | HallFunctionKind.support, 1 => [1, 2, 4]
  | HallFunctionKind.support, 2 => [3, 4, 5]
  | HallFunctionKind.support, 3 => [3, 5, 7, 8]
  | _, _ => []

/-- Fee for a hall function level: level 0 is the free disable; otherwise the level must
be allowed for the grade and present in the fee table. -/
def hallFee (kind : HallFunctionKind) (grade level : Nat) : Option Nat :=
  if level = 0 then some 0
  else if (hallAllowedLevels kind grade).contains level then
    tableFee (match kind with
      | HallFunctionKind.hp => hallHpFees
      | HallFunctionKind.mp => hallMpFees
      | HallFunctionKind.exp => hallExpFees
      | HallFunctionKind.support => hallSupportFees) level
  else none

/-- Data-integrity predicate for the hall function tables: every allowed level of every
grade has a positive fee, and the four tables carry their expected entry counts. -/
def hallFunctionTablesValid : Bool :=
  hallHpFees.length = 13 && hallMpFees.length = 6 && hallExpFees.length = 8 &&
  hallSupportFees.length = 8 &&
  [HallFunctionKind.hp, HallFunctionKind.mp, HallFunctionKind.exp, HallFunctionKind.support].all
    (fun kind => [1, 2, 3].all (fun grade =>
      (hallAllowedLevels kind grade).all (fun level =>
        match hallFee kind grade level with
        | some fee => 0 < fee
        | none => false)))

/-- Ordered configure/upgrade result codes (`not_authorized`, `service_not_due`,
`invalid_function`; `budget_reserved` is a separate reserve precondition). -/
inductive HallSetCode | ok | notAuthorized | serviceNotDue | invalidFunction
  deriving DecidableEq, Repr

/-- Hall function state: the manager/owner/leader flags are inputs to the gate, the
stored state is the function list and the payment due timestamp. -/
structure HallFunctionState where
  managerNpc : Bool
  ownerClan : Bool
  leader : Bool
  serviceDueAt : Nat
  functions : List (HallFunctionKind × Nat)
  deriving DecidableEq, Repr

/-- Configure/disable gate order: manager/owner/leader, paid service (`serviceDueAt > now`),
then a valid function/level (level 0 is the free disable). -/
def hallConfigureCode (managerNpc ownerClan leader : Bool) (now serviceDueAt : Nat)
    (grade : Nat) (kind : HallFunctionKind) (level : Nat) : HallSetCode :=
  if !managerNpc || !ownerClan || !leader then .notAuthorized
  else if serviceDueAt ≤ now then .serviceNotDue
  else match hallFee kind grade level with
    | none => .invalidFunction
    | some _ => .ok

/-- Apply a configure/disable decision: only `ok` writes the function list; a level-0
disable removes the function, a positive level replaces it for that kind. Rejections
leave the stored state unchanged, and `serviceDueAt` is never modified. -/
def applyHallFunction (code : HallSetCode) (kind : HallFunctionKind) (level : Nat)
    (st : HallFunctionState) : HallFunctionState :=
  if code = .ok then
    { st with functions :=
        (if level = 0 then st.functions.filter (fun f => f.1 ≠ kind)
         else (st.functions.filter (fun f => f.1 ≠ kind)) ++ [(kind, level)]) }
  else st

/-- Hall regen multiplier in permille for C4 managed functions:
`hp` and `mp` grant `1 + level / 100` (`1000 + 10 * level` permille);
`exp` (lost-EXP restoration on CH restart) and `support` leave regen at `1.0x` (`1000`). -/
def hallRegenPermille (kind : HallFunctionKind) (level : Nat) : Nat :=
  match kind with
  | .hp | .mp => 1000 + 10 * level
  | .exp | .support => 1000

/-- EXP restoration level for the exp function; other functions restore no EXP. -/
def hallExpRestore (kind : HallFunctionKind) (level : Nat) : Nat :=
  if kind = HallFunctionKind.exp then level else 0

/-- Canonical C4 clan-hall teleport function weekly fees (stages 1..2). -/
def hallTeleportFees : List (Nat × Nat) := [(1, 7000), (2, 14000)]

/-- Canonical C4 clan-hall item-creation function fees (stages 1..3). -/
def hallItemFees : List (Nat × Nat) := [(1, 3000), (2, 7000), (3, 14000)]

/-- Allowed teleport levels by clan-hall grade (1..3). -/
def hallTeleportAllowedLevels (grade : Nat) : List Nat :=
  match grade with
  | 1 | 2 | 3 => [1, 2]
  | _ => []

/-- Allowed item-creation levels by clan-hall grade (1..2 cap at stage 2; grade 3 unlocks stage 3). -/
def hallItemAllowedLevels (grade : Nat) : List Nat :=
  match grade with
  | 1 | 2 => [1, 2]
  | 3 => [1, 2, 3]
  | _ => []

/-- Data-integrity predicate for clan-hall teleport and item-creation function tables. -/
def hallExtraFunctionTablesValid : Bool :=
  hallTeleportFees.length = 2 && hallItemFees.length = 3 &&
  [1, 2, 3].all (fun grade =>
    (hallTeleportAllowedLevels grade).all (fun level =>
      match tableFee hallTeleportFees level with | some fee => 0 < fee | none => false) &&
    (hallItemAllowedLevels grade).all (fun level =>
      match tableFee hallItemFees level with | some fee => 0 < fee | none => false))

end C4Spec.Siege
