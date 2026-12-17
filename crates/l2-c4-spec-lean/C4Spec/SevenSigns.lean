import C4Spec.Rewards
import C4Spec.Economy

/-! # Chronicle 4 Seven Signs specification

Clean-room integer/boolean model of the C4 Seven Signs rules from the pinned
pre-cutover L2Solo JS reference (`Events/SevenSigns/Rules.js`, `Status.js`,
`Festival.js`, `Dialog.js`, `data/World/c4_seven_signs.json`):

* period order `PREPARE -> COMPETE -> RESULTS -> VALIDATE -> PREPARE`, with the
  15-minute (or accelerated `min(15min, phase/20)`) preparation/result pause;
* stone values 3/5/10, contribution limit `credit = contribution + bonus` and
  `contribution + reward <= maxContribution`;
* team stone split `Math.round(500 * raw / (total or 1))`, festival points
  `[60, 70, 100, 120, 150]`, and seal-owner thresholds 10% to retain / 35% to
  change;
* join gates (COMPETE only, first class transfer rank >= 1, castle clan/ally
  Dawn-only, Dawn fee/certificate), VALIDATE winner gates for claim/convert and
  dungeon access, and `results`/`validate` market-open window;
* Strife seal tax ceilings (no owner 15, Dusk 5, Dawn 25) shared with
  `C4Spec.Economy.taxLimitPct`, Strife door-damage rounding, and the 300
  certificate-per-castle competition cap.

Timing/scheduling and host timezone selection remain tested-only vectors; the
persisted native state currently implements only a subset (issue 333). -/

namespace C4Spec.SevenSigns

open C4Spec.Rewards C4Spec.Economy

def NONE : Nat := 0
def DUSK : Nat := 1
def DAWN : Nat := 2
def PREPARE : Nat := 0
def COMPETE : Nat := 1
def RESULTS : Nat := 2
def VALIDATE : Nat := 3
def AVARICE : Nat := 1
def GNOSIS : Nat := 2
def STRIFE : Nat := 3

/-- Seal-stone AA value by item id (6360 blue 3, 6361 green 5, 6362 red 10). -/
def stoneValue (itemId : Nat) : Nat :=
  if itemId = 6360 then 3 else if itemId = 6361 then 5 else if itemId = 6362 then 10 else 0

def contributionReward (itemId count : Nat) : Nat := stoneValue itemId * count

def contributionAllowed (current reward limit : Nat) : Bool := current + reward ≤ limit

/-- `Math.round(500 * raw / total)` for non-negative integers (`total = 0` falls
back to divisor 1, so the result is 0). Exact half-up via `(1000*raw + total)/(2*total)`. -/
def stonesForTeam (raw total : Nat) : Nat :=
  if total = 0 then 0 else (1000 * raw + total) / (2 * total)

def ownerThreshold (oldWasWinner : Bool) : Nat := if oldWasWinner then 10 else 35

/-- Seal owner projected at COMPETE -> RESULTS: the winner owns a seal when its
vote share reaches 10% for a retained seal or 35% for a newly won seal. -/
def ownerForSeal (winner sealOwner oldOwner percent : Nat) : Nat :=
  if winner = 0 then 0
  else if sealOwner = 0 then 0
  else if ownerThreshold (oldOwner = winner) ≤ percent then winner else 0

def controls (period winner sealOwner : Nat) : Bool :=
  period = VALIDATE && winner ≠ 0 && sealOwner = winner

/-- Dungeon/chamber access: registered players only; open outside VALIDATE; in
VALIDATE a draw lets both registered teams in, otherwise the winning side must
control the seal. -/
def accessible (period winner sealOwner side : Nat) : Bool :=
  if side = 0 then false
  else if period ≠ VALIDATE then true
  else if winner = 0 then true
  else side = winner && controls period winner sealOwner

/-- Castle clan (owner or ally containing an owner) restriction by class rank. -/
def joinSideAllowed (side castleClan castleRules rank : Nat) : Bool :=
  if castleRules = 1 && 2 ≤ rank then (if castleClan = 1 then side = DAWN else true) else true

def joinAllowed (period existingSide side sealId rank castleClan castleRules : Nat) : Bool :=
  period = COMPETE && existingSide = 0 && (side = DUSK || side = DAWN) &&
  (sealId = AVARICE || sealId = GNOSIS || sealId = STRIFE) && 1 ≤ rank &&
  joinSideAllowed side castleClan castleRules rank

/-- Non-castle players pay the Dawn fee (certificate 6388 or Adena x dawnFee) only
when the configured fee is positive. -/
def dawnFeeApplies (side castleClan castleRules rank fee : Nat) : Bool :=
  side = DAWN && castleClan = 0 && castleRules = 1 && 2 ≤ rank && 0 < fee

def claimAllowed (period winner side : Nat) : Bool :=
  period = VALIDATE && winner ≠ 0 && side = winner

def claimAward (credit bonus : Nat) : Nat := credit + bonus

def marketOpen (period : Nat) : Bool := period = RESULTS || period = VALIDATE

def cashAllowed (period count : Nat) : Bool :=
  marketOpen period && 0 < count && count ≤ 2147483647

/-- Strife seal ownership tax ceiling: no owner 15, Dusk 5, Dawn 25. -/
def strifeTaxLimit (ownerSide : Nat) : Nat :=
  if ownerSide = DAWN then 25 else if ownerSide = DUSK then 5 else 15

/-- Strife siege door damage `max(1, round(damage / 1.1))` for Dawn and
`max(1, round(damage / 0.8))` for Dusk; `strife = 0` leaves damage unchanged. -/
def strifeDoorDamage (damage strife : Nat) : Nat :=
  if strife = DAWN then max 1 (roundHalfUpClamped ((damage : Rat) * 10 / 11))
  else if strife = DUSK then max 1 (roundHalfUpClamped ((damage : Rat) * 5 / 4))
  else max 1 (roundHalfUpClamped (damage : Rat))

def certificateAllowed (period castleRules siegeActive issued : Nat) : Bool :=
  period = COMPETE && castleRules = 1 && siegeActive = 0 && issued + 10 ≤ 300

def festivalPoints : List Nat := [60, 70, 100, 120, 150]
def festivalFees : List Nat := [2700, 4500, 9000, 13500, 18000]
def bracketMaxLevels : List Nat := [31, 42, 53, 64, 99]

/-- Stone count for a festival fee paid in one stone colour (`fee / value`). -/
def stoneCountForFee (fee value : Nat) : Nat := if value = 0 then 0 else fee / value

/-- Phase pause: 15 minutes normally; in accelerated mode
`min(15min, phaseMinutes / 20)` (phaseMinutes = 0 means normal mode). -/
def pauseMs (phaseMinutes : Nat) : Nat :=
  if phaseMinutes = 0 then 900000 else min 900000 (phaseMinutes * 3000)

def nextPeriod (period : Nat) : Nat :=
  if period = PREPARE then COMPETE
  else if period = COMPETE then RESULTS
  else if period = RESULTS then VALIDATE
  else PREPARE

def potShare (pot members : Nat) : Nat := if members = 0 then 0 else pot / members

-- ## Seven Signs Festival kill override (`event.seven_signs_festival_kill`)

/-- Festival run NPC category and its offering value (Primary 1, Secondary 2,
Chest 5). -/
inductive FestivalNpcKind where
  | primary
  | secondary
  | chest
  deriving Repr, DecidableEq

def festivalOffering : FestivalNpcKind → Nat
  | .primary => 1
  | .secondary => 2
  | .chest => 5

/-- A festival-run NPC tag (`festivalRun`): one death is counted once, and the
respawn time is set before eligibility checks. -/
structure FestivalTag where
  key : Nat := 0
  start : Nat := 0
  delay : Nat := 0
  offerings : Nat := 0
  counted : Bool := false
  respawn : Option Nat := none
  deriving Repr, DecidableEq

/-- One festival round: admission flag, start/end window, member ids and score. -/
structure FestivalRound where
  admitted : Bool := false
  start : Nat := 0
  endTime : Nat := 0
  members : List Nat := []
  score : Nat := 0
  deriving Repr, DecidableEq

/-- Result of a kill: whether the Festival override handled it (no normal
EXP/SP/drops), whether normal rewards apply, offerings added, tag counted
state, respawn time and score afterwards. -/
structure FestivalOutcome where
  handledByFestival : Bool
  normalRewards : Bool
  offeringsAdded : Nat
  counted : Bool
  respawnMs : Option Nat
  scoreAfter : Option Nat
  deriving Repr, DecidableEq

/-- Eligibility of one tagged kill: round admitted, tag/round start match, `now`
before round end, actor is a round member, and 2-D distance at most 1300. -/
def festivalEligible (t : FestivalTag) (r : FestivalRound) (actorId now distance : Nat) :
    Bool :=
  r.admitted && decide (t.start = r.start) && decide (now < r.endTime) &&
    decide (actorId ∈ r.members) && decide (distance ≤ 1300)

/-- `Festival.kill` override: untagged NPCs use normal rewards. A tagged NPC is
handled by the festival (`normalRewards = false`); it early-returns without
mutation when there is no active run, the tag is already counted, or the
session has no actor. Otherwise the tag is marked counted and its respawn set
to `now + delay` BEFORE eligibility; the round is credited only when admitted,
the tag/round starts match, `now < round.end`, the actor is a round member and
the 2-D distance is at most 1300. Ineligible tagged kills still consume the tag. -/
def festivalKill (tag : Option FestivalTag) (round : Option FestivalRound)
    (actorPresent : Bool) (actorId now distance : Nat) : FestivalOutcome :=
  match tag with
  | none =>
      { handledByFestival := false, normalRewards := true, offeringsAdded := 0,
        counted := false, respawnMs := none, scoreAfter := none }
  | some t =>
      match round with
      | none =>
          { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
            counted := t.counted, respawnMs := t.respawn, scoreAfter := none }
      | some r =>
          if t.counted then
            { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
              counted := true, respawnMs := t.respawn, scoreAfter := some r.score }
          else if !actorPresent then
            { handledByFestival := true, normalRewards := false, offeringsAdded := 0,
              counted := false, respawnMs := t.respawn, scoreAfter := some r.score }
          else
            let added := if festivalEligible t r actorId now distance then t.offerings else 0
            { handledByFestival := true, normalRewards := false,
              offeringsAdded := added, counted := true,
              respawnMs := some (now + t.delay),
              scoreAfter := some (r.score + added) }

end C4Spec.SevenSigns
