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

end C4Spec.Siege
