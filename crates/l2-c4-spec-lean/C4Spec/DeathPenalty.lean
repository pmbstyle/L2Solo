import Init

/-! # Chronicle 4 death penalty specification

Clean-room exact-integer model of the C4 death EXP penalty:

* level bracket basis points: L1..19 = 1000, L20..39 = 700, L40+ = 400,
  quartered with integer floor in clan war / Seven Signs festival;
* interval loss `floor((2 * interval * bps + 10000) / 20000)`, the exact
  integer form of `round(interval * bps / 10000)`;
* Lucky protection, max-level interval clamping, and the no-penalty context
  predicates mirroring `DeathExperience.noPenaltyReason`.

The loss is applied to the character's EXP interval for the current level (the
interval for the last level at or above the cap). The `u64` overflow guard
`bps > 10000 || interval > 900000000000000` is modeled with `Option`. -/

namespace C4Spec.DeathPenalty

/-- `atLeastOne`: the runtime clamps level inputs to at least 1. -/
def atLeastOne (n : Nat) : Nat := if n = 0 then 1 else n

/-- C4 death EXP loss in basis points (100 = 1.00%). -/
def deathExpLossBps (level : Nat) (quarterPenalty : Bool) : Nat :=
  let base := if level ≤ 19 then 1000 else if level ≤ 39 then 700 else 400
  if quarterPenalty then base / 4 else base

/-- Exact half-up integer rounding for death EXP loss:
`floor((2 * interval * bps + 10000) / 20000)`. -/
def deathExpLossRate (interval bps : Nat) : Nat :=
  (2 * interval * bps + 10000) / 20000

/-- Largest interval accepted by the overflow guard. -/
def maxDeathExpInterval : Nat := 900000000000000

/-- `C4RulesNative.deathExpLoss`: the guarded loss value. -/
def deathExpLoss (interval bps : Nat) : Option Nat :=
  if bps > 10000 ∨ interval > maxDeathExpInterval then none
  else some (deathExpLossRate interval bps)

/-- `DeathExperience.noPenaltyReason` context flags. -/
structure DeathPenaltyContext where
  explicitNoPenalty : Bool := false
  /-- `context.reason`: custom reason used only when `explicitNoPenalty` is set. -/
  explicitReason : Option String := none
  arena : Bool := false
  event : Bool := false
  duel : Bool := false
  pvpZone : Bool := false
  siegeZone : Bool := false
  siegeParticipant : Bool := false
  killerPlayable : Bool := false
  killerSiegeNpc : Bool := false
  clanWar : Bool := false
  festival : Bool := false
  lucky : Bool := false
  luckySkill : Bool := false
  deriving Repr, DecidableEq

/-- Clan war and Seven Signs festival quarter the death EXP loss. -/
def DeathPenaltyContext.quarterPenalty (ctx : DeathPenaltyContext) : Bool :=
  ctx.clanWar || ctx.festival

/-- `DeathExperience.hasLuckyProtection`: the Lucky passive (skill 194)
protects levels 1..4. -/
def hasLuckyProtection (level : Nat) (knowsLuckySkill : Bool) : Bool :=
  decide (level ≤ 4) && knowsLuckySkill

/-- `context.reason || 'explicit_no_penalty'`: a non-empty custom reason wins;
an absent or empty reason falls back to the fixed tag. -/
def explicitNoPenaltyReason (reason : Option String) : String :=
  match reason with
  | some r => if r = "" then "explicit_no_penalty" else r
  | none => "explicit_no_penalty"

/-- At or above the configured maximum level the final EXP interval is used. -/
def isMaxLevel (level maxLevel : Nat) : Prop := maxLevel ≤ level

/-- C4 EXP interval used by the death penalty: `thresholds[level] -
`thresholds[level - 1]` below the cap, and the final interval at/above the cap. -/
def deathLevelInterval (level maxLevel : Nat) (thresholds : Nat → Nat) : Nat :=
  let lv := atLeastOne level
  let cap := atLeastOne maxLevel
  if cap ≤ lv then
    if cap < 2 then 0 else thresholds (cap - 1) - thresholds (cap - 2)
  else thresholds lv - thresholds (lv - 1)

/-- `DeathExperience.noPenaltyReason` as an exact reason tag. -/
def deathNoPenaltyReason (level : Nat) (ctx : DeathPenaltyContext) : Option String :=
  if ctx.explicitNoPenalty then some (explicitNoPenaltyReason ctx.explicitReason)
  else if ctx.arena then some "arena"
  else if ctx.event then some "event"
  else if ctx.duel then some "duel"
  else if ctx.lucky || hasLuckyProtection level ctx.luckySkill then some "lucky"
  else if ctx.pvpZone && ctx.killerPlayable && !ctx.siegeZone then some "pvp_zone"
  else if ctx.siegeZone && ctx.siegeParticipant &&
      (ctx.killerPlayable || ctx.killerSiegeNpc) then some "siege_participant"
  else none

/-- A death carries no EXP penalty exactly when a reason tag is present. -/
def noDeathPenalty (level : Nat) (ctx : DeathPenaltyContext) : Prop :=
  deathNoPenaltyReason level ctx ≠ none

/-- EXP actually removed by a death, floored at the character's current EXP. -/
def deathPenaltyLoss (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat) (ctx : DeathPenaltyContext) : Nat :=
  if deathNoPenaltyReason level ctx ≠ none then 0
  else
    let interval := deathLevelInterval level maxLevel thresholds
    let bps := deathExpLossBps level ctx.quarterPenalty
    Nat.min expBefore ((deathExpLoss interval bps).getD 0)

-- ## Death penalty context derivation (`death.penalty_context_derivation`)

/-- Raw damage source kind after summon/pet owner resolution. -/
inductive DeathSourceKind where
  | none
  | selfSource
  | playable
  | ownedSummon
  | npc
  | siegeGuard
  deriving Repr, DecidableEq

/-- A playable acting character other than the victim: an online player/bot or
an owned summon/pet resolved to its playable owner. -/
def DeathSourceKind.killerPlayable : DeathSourceKind → Bool
  | .playable => true
  | .ownedSummon => true
  | _ => false

/-- A siege guard NPC source (`killer.siegeType == 'guard'`). -/
def DeathSourceKind.killerSiegeNpc : DeathSourceKind → Bool
  | .siegeGuard => true
  | _ => false

/-- Inputs to the `Die.js`/`ReceivedHit.js`/`DeathExperience` no-penalty context
derivation. -/
structure DeathContextInputs where
  source : DeathSourceKind := .none
  victimClanId : Nat := 0
  killerClanId : Nat := 0
  clanWarOutgoing : Bool := false
  activeSiegeParticipant : Bool := false
  arena : Bool := false
  explicitDuel : Bool := false
  event : Bool := false
  festival : Bool := false
  pvpZone : Bool := false
  explicitClanWar : Bool := false
  explicitSiegeZone : Bool := false
  explicitSiegeParticipant : Bool := false
  explicitKillerSiegeNpc : Bool := false
  explicitNoPenalty : Bool := false
  explicitReason : Option String := none
  lucky : Bool := false
  luckySkill : Bool := false
  deriving Repr, DecidableEq

/-- Derived `DeathPenaltyContext` plus the `Die.js` PK-drop suppression bit
(active siege or arena/duel participant). -/
structure DerivedDeathContext where
  context : DeathPenaltyContext
  pkDropSuppressed : Bool
  deriving Repr, DecidableEq

/-- Full death-context derivation from source/clan/war/siege/arena state:
summon/pet sources resolve to a playable owner, outgoing clan war needs a
playable killer and both clan ids, active siege participation sets both siege
flags, explicit flags pass through, and the PK-drop skip follows the same
active-siege/arena state. -/
def deriveDeathPenaltyContext (i : DeathContextInputs) : DerivedDeathContext :=
  let killerPlayable := i.source.killerPlayable
  let killerSiegeNpc := i.source.killerSiegeNpc || i.explicitKillerSiegeNpc
  let clanWar := i.explicitClanWar ||
    (killerPlayable && decide (0 < i.victimClanId) && decide (0 < i.killerClanId) &&
      i.clanWarOutgoing)
  let siegeZone := i.activeSiegeParticipant || i.explicitSiegeZone
  let siegeParticipant := i.activeSiegeParticipant || i.explicitSiegeParticipant
  { context :=
      { explicitNoPenalty := i.explicitNoPenalty,
        explicitReason := if i.explicitNoPenalty then i.explicitReason else none,
        arena := i.arena,
        event := i.event,
        duel := i.explicitDuel,
        pvpZone := i.pvpZone,
        siegeZone := siegeZone,
        siegeParticipant := siegeParticipant,
        killerPlayable := killerPlayable,
        killerSiegeNpc := killerSiegeNpc,
        clanWar := clanWar,
        festival := i.festival,
        lucky := i.lucky,
        luckySkill := i.luckySkill },
    pkDropSuppressed := i.activeSiegeParticipant || i.arena }

end C4Spec.DeathPenalty
