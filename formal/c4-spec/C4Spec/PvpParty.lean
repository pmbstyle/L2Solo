import C4Spec.Pvp
import C4Spec.WorldRules

/-! # Chronicle 4 PvP, karma, arena, party and command-channel rule specification

Clean-room integer/boolean model of the D5 rules derived from the public
C4/Lisvus references and the pre-cutover L2Solo JS:

* PvP flag timing (15 s L2Solo parity plus the C4 40 s / 20 s blink variant),
  flag-trigger predicate, kill-credit/suppression decision and the
  `autoAttackable` relation table;
* karma thresholds (`karma > 0`, `karma > 0 && pk >= 5`), i32-saturating
  total-karma awards, guard engagement and karma access defaults;
* Giran Arena bounds, duel state machine, arena interaction/suppression and
  automatic arena-buff eligibility (L2Solo extension, no C4 formal duel);
* party roster transitions, distribution clamp, non-hostility, reward scope,
  loot recipient selection and command-channel limits.

The runtime keeps f64 distances, RNG draws, timers, packet payloads and data
tables in tested-only vectors; this module models the deterministic rule
predicates and the exact integer boundaries. -/

namespace C4Spec.PvpParty

open C4Spec.Pvp
open C4Spec.WorldRules

/-! ## PvP flag state and triggers -/

/-- L2Solo parity flag duration (`PvpRules.FLAG_MS = 15000`, ours, not C4). -/
def l2soloFlagMs : Nat := 15000

/-- C4/Lisvus `PvPVsNormalTime`. -/
def c4NormalFlagMs : Nat := 40000

/-- C4/Lisvus `PvPVsPvPTime`. -/
def c4PvpFlagMs : Nat := 20000

/-- C4/Lisvus blinking phase starts in the last five seconds. -/
def blinkWindowMs : Nat := 5000

inductive FlagPhase
  | inactive
  | active
  | blink
  deriving DecidableEq, Repr

/-- `PvpFlag` phase at time `now` for an expiry `expiry`. `blink` enables the
C4 last-5-second blinking phase; L2Solo parity uses `blink = false`. -/
def flagPhase (now expiry : Nat) (blink : Bool) : FlagPhase :=
  if expiry ≤ now then .inactive
  else if blink && expiry - now ≤ blinkWindowMs then .blink
  else .active

/-- Boolean flag state: flagged while `expiry > now`. -/
def flagActive (now expiry : Nat) : Bool := decide (expiry > now)

/-- A qualifying trigger sets the flag expiry to `now + duration`. -/
def flagMark (duration now : Nat) : Nat := now + duration

/-- The full C4/JS flag-trigger table: playable attacker and target, different
acting players, an allowed trigger (melee swing or offensive skill landing),
no suppressing context and a karma-free target. -/
def flagTrigger (attackerPlayable targetPlayable sameActingPlayer triggerAllowed suppression : Bool)
    (targetKarma : Nat) : Bool :=
  attackerPlayable && targetPlayable && !sameActingPlayer && triggerAllowed && !suppression &&
    flagsAttacker targetKarma

/-! ## Kill credit and relation -/

structure CreditDecision where
  outcome : KillOutcome
  applyTally : Bool
  clearVictimFlag : Bool
  deriving DecidableEq, Repr

/-- `ReceivedHit.creditKill` mapping: acting-player resolution, arena/siege
suppression, PvP-zone suppression, kill outcome (D1 `killOutcome`), victim
flag clear for a credited character kill. A summon/pet victim resolves to its
owner for the outcome and `victimIsPlayer = false` keeps only the karma branch. -/
def creditKill (killerPlayable victimPlayable sameActingPlayer arenaDuel siegeFieldDefeat pvpZone
    siegeBattlefield mutualWar victimFlagged victimIsPlayer : Bool)
    (killerKarma victimKarma : Nat) : CreditDecision :=
  if !killerPlayable || !victimPlayable || sameActingPlayer || arenaDuel || siegeFieldDefeat then
    { outcome := .none, applyTally := false, clearVictimFlag := false }
  else
    let base := killOutcome killerKarma victimKarma victimFlagged mutualWar victimIsPlayer
    let suppressed :=
      if pvpZone then .none
      else if siegeBattlefield then
        match base with
        | .pk => .none
        | .karma => .none
        | other => other
      else base
    { outcome := suppressed, applyTally := suppressed != .none, clearVictimFlag := victimIsPlayer }

/-- C4/Lisvus `L2PcInstance.isAutoAttackable`: false for null/self/own pet, same
party, same command channel, same clan/alliance, inside a peace zone or on the
same siege side; true for a monster attacker, same-event different-team
participants, both in a PvP zone, mutual clan war, positive karma or an active
PvP flag. There is no separate siege-enemy cause (siege relationships are
`RelationChanged` bits); a one-sided war is not a cause (mutual war only).

Model scope: this predicate covers the 16 modeled inputs. Two reference branches
are not modeled because native has no runtime inputs for them: the olympiad
branch (playable attacker inOlympiadMode -> target inOlympiadMode &&
olympiadStart && same gameId) and the non-playable `L2SiegeGuardInstance`
attacker branch (active siege && target ZONE_SIEGE && siegeState==1 &&
side==castleId). See the `pvp.relation_state` limit. -/
def autoAttackable (attackerNull attackerSelf attackerOwnPet attackerMonster sameParty
    sameCommandChannel sameEvent sameEventTeam peaceZone sameSiegeSide bothPvpZone
    sameClan sameAlly mutualWar karmaPos pvpFlag : Bool) : Bool :=
  if attackerNull || attackerSelf || attackerOwnPet then false
  else if attackerMonster then true
  else if sameParty || sameCommandChannel then false
  else if sameEvent then !sameEventTeam
  else if peaceZone then false
  else if sameSiegeSide then false
  else if bothPvpZone then true
  else if sameClan || sameAlly then false
  else mutualWar || karmaPos || pvpFlag

/-- Lisvus `RelationChanged` bit constants. PvP flag/karma use the separate
UserInfo/CharInfo fields in the L2Solo relation packet, so these constants are
recorded as the C4 reference bit table. -/
def relationBitPvpFlag : Nat := 2
def relationBitHasKarma : Nat := 4
def relationBitParty1 : Nat := 1
def relationBitParty2 : Nat := 2
def relationBitParty3 : Nat := 4
def relationBitParty4 : Nat := 8
def relationBitPartyLeader : Nat := 16
def relationBitHasParty : Nat := 32
def relationBitClanMember : Nat := 64
def relationBitClanLeader : Nat := 128
def relationBitInSiege : Nat := 512
def relationBitAttacker : Nat := 1024
def relationBitAlly : Nat := 2048
def relationBitEnemy : Nat := 4096
def relationBitMutualWar : Nat := 32768
def relationBitOneSidedWar : Nat := 65536

/-! ## PvP-zone suppression -/

structure Suppression where
  flagAllowed : Bool
  nonOffensiveCastFlagAllowed : Bool
  tallySuppressed : Bool
  pkDropSuppressed : Bool
  karmaWashSuppressed : Bool
  deathPenaltySuppressed : Bool
  deriving DecidableEq, Repr

/-- C4/Lisvus PvP-zone (`ZONE_PVP`) consequence mapping:

* `updatePvPStatus(target)` (attack): flag allowed unless both attacker and
target are in a PvP zone (target karma is checked separately by `flagsAttacker`);
* `updatePvPStatus()` (non-offensive cast): flag disallowed when the actor is in
a PvP zone;
* `onKillUpdatePvPKarma`: no tally when either party is in a PvP zone (no GM
guard);
* `onDieDropItem`: skipped for a PvP-zone victim with a playable killer, when the
early no-karma either-direction clan-war guard matches, or for a GM unless
`GM_ON_DIE_DROP_ITEM` and access >= `GM_TRANSACTION` (`gmCanDrop`);
* `PcStat.addExp`: karma wash suppressed in a PvP zone for non-GMs only (a GM
bypasses the PvP-zone suppression);
* `deathPenalty`: no EXP loss in a PvP zone for a playable killer (non-siege),
or for a siege participant killed by a playable or siege NPC (no GM guard). -/
def zoneSuppression (attackerPvpZone victimPvpZone killerPlayable victimHasKarma
    bothClans eitherDirectionWar siegeZone victimSiegeParticipant killerSiegeNpc
    gm gmCanDrop : Bool) : Suppression :=
  { flagAllowed := !(attackerPvpZone && victimPvpZone),
    nonOffensiveCastFlagAllowed := !attackerPvpZone,
    tallySuppressed := attackerPvpZone || victimPvpZone,
    pkDropSuppressed := (victimPvpZone && killerPlayable) || (gm && !gmCanDrop) ||
      (!victimHasKarma && killerPlayable && bothClans && eitherDirectionWar),
    karmaWashSuppressed := victimPvpZone && !gm,
    deathPenaltySuppressed := victimPvpZone &&
      (if siegeZone then (victimSiegeParticipant && (killerPlayable || killerSiegeNpc))
        else killerPlayable) }

/-! ## Karma thresholds, guard engagement and access -/

/-- `karma > 0`: chaotic / red-name character. -/
def chaotic (karma : Nat) : Bool := decide (0 < karma)

/-- PK item drop requires `karma > 0 && pk >= 6` (`MinimumPKRequiredToDrop`). -/
def pkDropEligible (karma pk : Nat) : Bool := chaotic karma && decide (6 ≤ pk)

/-- Total karma after an award with i32-saturating addition. `MAX_KARMA = 10000`
caps one award, not the character total. -/
def karmaAfterAward (karma award : Nat) : Nat := min 2147483647 (karma + award)

/-- No passive decay and no decrement on death: the counter is preserved. -/
def karmaAfterDeath (karma : Nat) : Nat := karma

/-- Shared town-guard engagement predicate: identical to
`C4Spec.WorldRules.townGuardEngages` (the guard classification and engagement
model is owned by the `aggro.town_guard` rule; this rule reuses it for the
karma/gatekeeper guards). A town guard (not a siege guard) with positive karma,
alive, not in combat, within 1000 units (2-D) and with line of sight. -/
def guardEngages (isTownGuard siegeGuard karma alive inCombat los : Bool) (distSq : Int) : Bool :=
  townGuardEngages isTownGuard siegeGuard karma alive inCombat los distSq

/-- C4 default `AltKarmaPlayerCanUseGK = False`: gatekeepers refuse karma > 0. -/
def gatekeeperRefuses (karma : Nat) : Bool := chaotic karma

/-- C4 default `AltKarmaPlayerCanBeKilledInPeaceZone = False`. -/
def altKarmaCanBeKilledInPeaceZone : Bool := false

/-- C4 default `AltKarmaPlayerCanShop = True`. -/
def altKarmaCanShop : Bool := true

/-- C4 default `AltKarmaPlayerCanTeleport = True`. -/
def altKarmaCanTeleport : Bool := true

/-- C4 default `AltKarmaPlayerCanTrade = True`. -/
def altKarmaCanTrade : Bool := true

/-- C4 default `AltKarmaPlayerCanUseWareHouse = True`. -/
def altKarmaCanUseWareHouse : Bool := true

/-- Gatekeeper refusal text (`TeleporterKarmaRefusal`). -/
def gatekeeperRefusalText : String := "Go away, you're not welcome here."

/-- `Karma.closesTowns`: chaotic characters are kept out of normal towns. -/
def closesTowns (karma : Nat) : Bool := chaotic karma

/-- `Karma.townFor`: chaotic characters use Floran Village. -/
def townFor (karma : Nat) (town : String) : String :=
  if closesTowns karma then "Floran Village" else town

/-- `Karma.meetingRouteAllowed`: a chaotic character may only walk or use a
zero-fee, non-scroll meeting route to Floran Village. -/
def meetingRouteAllowed (karma : Nat) (townIsFloran feeZero noScroll walkOrMeeting : Bool) : Bool :=
  !closesTowns karma || (townIsFloran && feeZero && noScroll && walkOrMeeting)

/-! ## Arena (L2Solo Giran extension; no C4 formal duel) -/

inductive DuelState
  | none
  | prepared
  | ready
  | fighting
  | finished
  deriving DecidableEq, Repr

inductive DuelAction
  | select
  | enter
  | go
  | botDeath
  | playerDeath
  | leave
  | timeout
  | release
  deriving DecidableEq, Repr

/-- Giran Arena duel state machine: NONE --select--> PREPARED --enter--> READY
--go--> FIGHTING; bot death returns READY, player death finishes; release
leaves any state; preparation timeout applies only before FIGHTING. -/
def duelTransition : DuelState → DuelAction → Option DuelState
  | .none, .select => some .prepared
  | .prepared, .enter => some .ready
  | .prepared, .leave => some .none
  | .prepared, .timeout => some .none
  | .ready, .go => some .fighting
  | .ready, .leave => some .none
  | .fighting, .botDeath => some .ready
  | .fighting, .playerDeath => some .finished
  | .fighting, .leave => some .none
  | .none, .release => none
  | _, .release => some .none
  | _, _ => none

/-- At most one active duel: selecting while a duel is active keeps it. -/
def selectDuel (active : Option Nat) (candidate : Nat) : Option Nat :=
  match active with
  | some id => some id
  | none => some candidate

/-- `ArenaCombatRules.canInteract` over abstract actor facts: `aEqB` means same
actor or same resolved participant; with no duel neither actor may be an arena
participant (`arenaDuelId || ephemeral || duelForActor`); an unentered PREPARED
duel checks raw `isEphemeral` only (so the ephemeral opponent clone is blocked
before entry); otherwise FIGHTING requires both actors to resolve through
`participantFor` to different participants. The ephemeral `duel.bot` clone
resolves by identity and is allowed in FIGHTING; an unresolved ephemeral
outsider is not. -/
def arenaCanInteract (duelActive : Bool) (state : DuelState) (entered : Bool)
    (aArenaParticipant bArenaParticipant aResolves bResolves aEphemeral bEphemeral
    aEqB : Bool) : Bool :=
  if aEqB then false
  else if !duelActive then !aArenaParticipant && !bArenaParticipant
  else if state = .prepared && !entered then !aEphemeral && !bEphemeral
  else state = .fighting && aResolves && bResolves

/-- `ArenaCombatRules.suppressConsequences`: different resolved participants of
an active duel. Neither state nor raw ephemerality is checked here, so the
ephemeral `duel.bot` clone suppresses consequences while an unresolved
ephemeral outsider does not. -/
def arenaSuppressConsequences (duelActive aResolves bResolves aEqB : Bool) : Bool :=
  duelActive && aResolves && bResolves && !aEqB

/-- `ArenaBuffEligibility.isAutomaticArenaBuff` over the semantic flags that
decide automatic arena self-buffs. -/
def automaticArenaBuff (passive notUsedInC4 selfTarget buffEffect effectOrHealPct toggle
    selfEffect condition possession daggerFocus badStat durationPositive hasBonus : Bool) : Bool :=
  !passive && !notUsedInC4 && selfTarget && buffEffect && effectOrHealPct && !toggle &&
    !selfEffect && !condition && !possession && !daggerFocus && !badStat &&
    durationPositive && hasBonus

/-! ## Party, loot and command channel -/

/-- C4 party member limit (leader plus eight members). -/
def maxPartyMembers : Nat := 9

/-- Invite eligibility: an in-party requester (`inParty = true`) must be the
leader, while a solo requester (`inParty = false`) may start a new party; the target
must be online, not self, not already in a party and not in a pending
transaction, and the party must have fewer than nine members. Matches native
`party.rs` (`inParty ? isLeader : true`); the pre-cutover reference exposes the
first argument as the partition function of the requester's party state. -/
def canInvite (inParty isLeader targetOnline targetSelf targetInParty targetPending : Bool)
    (partySize : Nat) : Bool :=
  (!inParty || isLeader) && targetOnline && !targetSelf && !targetInParty &&
    !targetPending && partySize < maxPartyMembers

/-- Leaving disbands when the party had at most two members (a non-leader
leaves a two-member party; a leader leaving one or two members ends it). -/
def leaveDisbands (beforeSize : Nat) : Bool := beforeSize ≤ 2

/-- A leader leaving a party with at least three members promotes the first
remaining member. -/
def leaderPromotes (isLeader : Bool) (beforeSize : Nat) : Bool :=
  isLeader && 2 < beforeSize

/-- Ousting the last other member of a two-member party disbands it. -/
def oustDisbands (beforeSize : Nat) : Bool := beforeSize ≤ 2

/-- Explicit leader change (0xEE): leader-only, target must be a member. -/
def changeLeaderAllowed (isLeader targetIsMember : Bool) : Bool :=
  isLeader && targetIsMember

/-- Client distribution value: negative values clamp to 0; values above the
C4 0..4 modes are not rejected by Lisvus/native (recorded divergence). -/
def distributionClamp (raw : Int) : Int := if raw < 0 then 0 else raw

/-- C4 loot modes 0..4. -/
def distributionModeValid (mode : Nat) : Bool := decide (mode ≤ 4)

/-- Same party / command channel / event team / clan / ally / siege side
blocks hostile targeting. -/
def nonHostility (sameParty sameCommandChannel sameEventTeam sameClan sameAlly
    sameSiegeSide : Bool) : Bool :=
  sameParty || sameCommandChannel || sameEventTeam || sameClan || sameAlly || sameSiegeSide

/-- Command-channel membership adds no reward participants: only the attacker
party contributes members and shares. -/
def rewardMembers (partyMembers _ccMembers : List Nat) : List Nat := partyMembers

/-- Reward participant eligibility: living, in-world party member within the
canonical strict 3-D 1500 reward range (see Eligibility.withinKillRange); the
frozen runtime still applies the 2-D 2500 radius. -/
def rewardEligible (alive inWorld inRadius : Bool) : Bool :=
  alive && inWorld && inRadius

/-- Canonical v2.1 party reward radius (strict 3-D 1500, used with
Eligibility.withinKillRange); the frozen runtime keeps 2500 (Config
nativePartyRewardRadius) and reference properties use 1600/1400. -/
def partyRewardRadius : Nat := 1500
def partyQuestMaxHeightDiff : Nat := 400

inductive LootMode
  | looter
  | random
  | randomSpoil
  | order
  | orderSpoil
  deriving DecidableEq, Repr

/-- C4 loot recipient selection: 0 looter keeps the drop; 1 random for non-spoil
drops only; 2 random for both; 3 round-robin for non-spoil only; 4 round-robin
for both. Eligible candidates are filtered before this call; empty eligibility
falls back to the looter/killer. -/
def lootRecipient (mode : LootMode) (isSpoil : Bool) (eligible : List Nat) (cursor roll : Nat)
    (fallback : Nat) : Nat :=
  match mode with
  | .looter => fallback
  | .random => if isSpoil then fallback else eligible.getD (roll % eligible.length) fallback
  | .randomSpoil => eligible.getD (roll % eligible.length) fallback
  | .order => if isSpoil then fallback else eligible.getD (cursor % eligible.length) fallback
  | .orderSpoil => eligible.getD (cursor % eligible.length) fallback

/-- Same command channel is non-hostile. -/
def ccNonHostility (sameCommandChannel : Bool) : Bool := sameCommandChannel

/-- Command-channel limits: at most 50 parties; activation at
`AltChannelActivationCount = 5` (Config clamps to at least 2). -/
def maxCommandChannelParties : Nat := 50
def defaultChannelActivation : Nat := 5
def minChannelActivation : Nat := 2

def effectiveActivation (configured : Nat) : Nat := max minChannelActivation configured

def channelActive (parties activation : Nat) : Bool :=
  decide (effectiveActivation activation ≤ parties)

/-- Adding a party to a channel: requester is the channel leader (or forming
leader), target is a party leader, target in a party, not already in a channel,
not the same party, and below 50 parties. -/
def canAddPartyToChannel (requesterLeader targetIsLeader targetInParty targetInChannel
    sameParty : Bool) (parties : Nat) : Bool :=
  requesterLeader && targetIsLeader && targetInParty && !targetInChannel && !sameParty &&
    parties < maxCommandChannelParties

/-- A command channel disbands when fewer than two parties remain. -/
def channelDisbands (parties : Nat) : Bool := parties < 2

/-- Party leader change propagates to the channel leader. -/
def channelLeaderFollowsParty (partyHeldChannelLeader changed : Bool) : Bool :=
  partyHeldChannelLeader && changed


/-! ## Additional D5 model components -/

/-- Pending party-invite timeout (`L2Request.REQUEST_TIMEOUT = 15 s`). -/
def inviteTimeoutMs : Nat := 15000

/-- Expiry timestamp of an invite created at `createdAt`. -/
def inviteExpiresAt (createdAt : Nat) : Nat := createdAt + inviteTimeoutMs

/-- An invite created at `createdAt` has expired at `now` when the 15 s window
has elapsed. -/
def inviteExpired (createdAt now : Nat) : Bool := decide (createdAt + inviteTimeoutMs ≤ now)

/-- Leave-transition outcome for a party of `beforeSize` members: disband,
promote the next member, or remove a non-leader. -/
inductive LeaveOutcome
  | disband
  | promoteLeader
  | removeMember
  deriving DecidableEq, Repr

def leaveOutcome (isLeader : Bool) (beforeSize : Nat) : LeaveOutcome :=
  if leaveDisbands beforeSize then .disband
  else if isLeader then .promoteLeader
  else .removeMember

/-- Oust-transition outcome: leader-only, non-self, known target; ousting the
last other member disbands the party. -/
inductive OustOutcome
  | refused
  | disband
  | removeMember
  deriving DecidableEq, Repr

def oustOutcome (isLeader targetIsSelf targetKnown : Bool) (beforeSize : Nat) : OustOutcome :=
  if isLeader && !targetIsSelf && targetKnown then
    if oustDisbands beforeSize then .disband else .removeMember
  else .refused

/-- Explicit party dismissal by the leader. -/
def dismissAllowed (isLeader : Bool) : Bool := isLeader

/-- Logout clears pending invitations. -/
def logoutClearsPending (_pending : List Nat) : List Nat := []

/-- Party reward participant ids: living, in-world, in-radius members of the
attacker party only (the command-channel list contributes nothing). -/
def rewardParticipantIds (members : List (Nat × Bool)) : List Nat :=
  (members.filter (fun m => m.2)).map (fun m => m.1)

/-- Quest kill-credit eligibility: within the 400-unit height difference and
not the killer. -/
def questRecipientEligible (dz : Int) (isKiller : Bool) : Bool :=
  decide (Int.natAbs dz ≤ partyQuestMaxHeightDiff) && !isKiller

/-- New-party distribution stores the clamped invite value; an existing party
keeps its stored value and ignores the invite value. -/
def newPartyDistribution (raw : Int) : Int := distributionClamp raw
def existingPartyDistribution (stored _raw : Int) : Int := stored

/-- Loot cursor advance: +1 in the two round-robin order modes, unchanged in
the looter/random modes. -/
def nextLootCursor (mode : LootMode) (cursor : Nat) : Nat :=
  match mode with
  | .order | .orderSpoil => cursor + 1
  | _ => cursor

/-- Gatekeeper refusal decision: a chaotic character is refused with the exact
say text and ActionFailed before any Adena is charged. -/
structure GatekeeperDecision where
  refused : Bool
  sayText : String
  actionFailed : Bool
  adenaCharged : Bool
  deriving DecidableEq, Repr

def gatekeeperDecision (karma : Nat) : GatekeeperDecision :=
  if gatekeeperRefuses karma then
    { refused := true, sayText := gatekeeperRefusalText, actionFailed := true,
      adenaCharged := false }
  else
    { refused := false, sayText := "", actionFailed := false, adenaCharged := true }

/-- Arena preparation timeout: 10 minutes. -/
def duelPrepareTimeoutMs : Nat := 600000

/-- Automatic arena buff-mode eligibility: an entered preparation only. -/
def arenaBuffModeAllowed (state : DuelState) (entered : Bool) : Bool :=
  decide (state = .prepared) && !entered

/-- Arena healing is only allowed before the player enters the duel. -/
def arenaHealAllowed (entered : Bool) : Bool := !entered

/-- Command-channel state: active flag, party count and the party holding the
channel leadership. -/
structure ChannelState where
  active : Bool
  parties : Nat
  leaderParty : Option Nat
  deriving DecidableEq, Repr

/-- Create a command channel: clan leader, clan level above 4, not already in
a channel. The creating party holds the channel leadership. -/
def channelCreate (requesterClanLeader clanLevelOk inChannel : Bool) (party : Nat) :
    Option ChannelState :=
  if requesterClanLeader && clanLevelOk && !inChannel then
    some { active := true, parties := 1, leaderParty := some party }
  else none

/-- Add a party to a channel (requires the channel leader and an eligible
target party); increments the party count. -/
def channelAddParty (st : ChannelState) (requesterChannelLeader targetPartyLeader
    targetInParty targetInChannel sameParty : Bool) : Option ChannelState :=
  if canAddPartyToChannel requesterChannelLeader targetPartyLeader targetInParty
      targetInChannel sameParty st.parties then
    some { st with parties := st.parties + 1 }
  else none

/-- Remove a party from a channel: fewer than two remaining parties or removal
of the party that held the channel leadership disbands the channel. -/
def channelRemoveParty (st : ChannelState) (removedHeldLeader : Bool) : ChannelState :=
  if st.parties - 1 < 2 ∨ removedHeldLeader then
    { active := false, parties := 0, leaderParty := none }
  else { st with parties := st.parties - 1 }

/-- Oust a party from a channel: channel-leader only. -/
def channelOustParty (st : ChannelState) (requesterChannelLeader : Bool) :
    Option ChannelState :=
  if requesterChannelLeader = true then
    if st.parties - 1 < 2 then
      some { active := false, parties := 0, leaderParty := none }
    else some { st with parties := st.parties - 1 }
  else none

/-- Party-leader change propagates to the channel leader when the changed
party held the channel leadership. -/
def channelLeaderAfterChange (st : ChannelState) (partyHeldChannelLeader changed : Bool)
    (newLeader : Nat) : ChannelState :=
  if channelLeaderFollowsParty partyHeldChannelLeader changed then
    { st with leaderParty := some newLeader }
  else st

/-! ## Arena-death restart model -/

/-- An arena death restart fires only when the session is in an arena death and
the restarting actor is the duel participant. -/
def arenaDeathActive (sessionArenaDeath duelForActor : Bool) : Bool :=
  sessionArenaDeath && duelForActor

/-- Arena-death restart destination: the Giran Arena restart point. -/
def arenaDeathDestination : Int × Int × Int := (73890, 142656, -3778)

/-- Arena-death restart uses same-map restart (no town teleport) and never fails
with ActionFailed. -/
def arenaDeathSameMap : Bool := true
def arenaDeathCanFail : Bool := false


end C4Spec.PvpParty
