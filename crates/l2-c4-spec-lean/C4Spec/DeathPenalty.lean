import C4Spec.Rounding

/-! # Chronicle 4 death penalty specification (reference model v2.1)

Clean-room exact rational/integer model of the internal provisional C4 death EXP
penalty family established by the internal reference review (not a public citation; four-build cross-check) and the lead v2.1 decision:

* linear taper percent = max(4, 10 - (level - 1)/8) percent of the current-level
  EXP span; equivalent integer form halfBps = max(800, 2000 - 25*(level - 1)),
  with percent = halfBps/200, bps = halfBps/2 (fractional double allowed);
* normal loss magnitude = floor(span * halfBps / 20000) = trunc toward zero of
  -span * percent / 100;
* enemy/war relation quartering (either war direction, real-enemy relation, or
  victim flags) applies 25%: floor(span * halfBps / 80000) = trunc of
  -span * percent / 100 * 0.25; friendly/same-alliance kills do not quarter;
* gated peace-cell zero: zero loss is applied only when both enemy relation and
  an explicit peace-cell flag hold (the binary further gates this on victim
  flags and the geo-cell byte; victim-flag meaning remains open);
* special-zone branch: when the special-zone context flag holds, the penalty is
  scaled by an exact rational zone multiplier before truncation (f64 exactness
  open);
* skip flags: explicit reason, arena, event, [event] dontdecexp, duel, Lucky
  (level < 5 and knows the skill; second user-info counter remains open),
  PvP-zone suppression and siege-participant suppression are reference/public
  policy extensions; precedence is skip flags -> special zone -> enemy
  peace/quarter -> normal.

The earlier 10/7/4 bracket model is retired as canonical. Public C4 sources do
not confirm the exact coefficients or truncation (only the taper family, enemy
war quartering and Lucky <= 4); see the registry knownDivergences/gapNotes. -/

namespace C4Spec.DeathPenalty

/-- `atLeastOne`: level inputs are clamped to at least 1. -/
def atLeastOne (n : Nat) : Nat := if n = 0 then 1 else n

/-- Linear taper in half basis points: `max(800, 2000 - 25*(level-1))`.
100% = 20000 half-bps, so 10% = 2000 and 4% = 800 half-bps. -/
def deathHalfBps (level : Nat) : Nat :=
  let lv := atLeastOne level
  let raw := 2000 - 25 * (lv - 1)
  if raw ≤ 800 then 800 else raw

/-- Taper percent `max(4, 10 - (level-1)/8)` as an exact rational. -/
def deathPercent (level : Nat) : Rat := (deathHalfBps level : Rat) / 200

/-- Taper in basis points (100 = 1%), fractional where the half-bps is odd. -/
def deathBps (level : Nat) : Rat := (deathHalfBps level : Rat) / 2

/-- Quartered taper in basis points (25% of the base rate). -/
def deathQuarterBps (level : Nat) : Rat := (deathHalfBps level : Rat) / 8

/-- Quartered taper percent (25% of the base percent). -/
def deathQuarterPercent (level : Nat) : Rat := (deathHalfBps level : Rat) / 800

/-- Loss magnitude for an interval and half-bps rate: normal uses denominator
20000, quartered uses denominator 80000 (Nat floor = truncation toward zero of
the negative double). -/
def deathExpLossRate (interval halfBps : Nat) (quarter : Bool) : Nat :=
  (interval * halfBps) / (if quarter then 80000 else 20000)

/-- Largest interval accepted by the overflow guard. -/
def maxDeathExpInterval : Nat := 900000000000000

/-- Largest half-bps rate accepted by the guard (10% = 2000). -/
def maxDeathHalfBps : Nat := 2000

/-- Guarded loss value for an interval, half-bps rate and quartering flag. -/
def deathExpLoss (interval halfBps : Nat) (quarter : Bool) : Option Nat :=
  if halfBps > maxDeathHalfBps ∨ interval > maxDeathExpInterval then none
  else some (deathExpLossRate interval halfBps quarter)

/-- Death penalty context. Existing explicit/arena/event/duel/pvpZone/siege/
festival/lucky flags are reference/public policy extensions; `dontDecexp`,
`clanWar` (enemy/war relation), `peaceCell`, `specialZone` and
`zoneMultiplier` model the build-consensus branch inputs. -/
structure DeathPenaltyContext where
  explicitNoPenalty : Bool := false
  /-- `context.reason`: custom reason used only when `explicitNoPenalty` is set. -/
  explicitReason : Option String := none
  arena : Bool := false
  event : Bool := false
  /-- Global `[event] dontdecexp` switch (0 = enabled): mandatory skip. -/
  dontDecexp : Bool := false
  duel : Bool := false
  pvpZone : Bool := false
  siegeZone : Bool := false
  siegeParticipant : Bool := false
  killerPlayable : Bool := false
  killerSiegeNpc : Bool := false
  /-- Enemy/war relation (either war direction, real-enemy relation, or the
  victim-flag override). Same pledge/alliance is friendly and does not quarter. -/
  clanWar : Bool := false
  /-- Explicit gated peace-cell flag; zero loss applies only with `clanWar`. -/
  peaceCell : Bool := false
  /-- Special-zone branch selector (zone lookup key 0xb). -/
  specialZone : Bool := false
  /-- Exact rational special-zone multiplier (f64 exactness open). -/
  zoneMultiplier : Rat := (1 : Rat)
  festival : Bool := false
  lucky : Bool := false
  luckySkill : Bool := false
  deriving Repr, DecidableEq

/-- Enemy/war relation or Seven Signs festival quarter the death EXP loss. -/
def DeathPenaltyContext.quarterPenalty (ctx : DeathPenaltyContext) : Bool :=
  ctx.clanWar || ctx.festival

/-- Zero-loss peace cell is gated by the enemy/war relation. -/
def DeathPenaltyContext.peaceZero (ctx : DeathPenaltyContext) : Bool :=
  ctx.clanWar && ctx.peaceCell

/-- `hasLuckyProtection`: level < 5 and knows the Lucky passive (skill 194).
The binary also requires a user-info counter to be zero; its exact meaning is
an open caveat and is not invented here. -/
def hasLuckyProtection (level : Nat) (knowsLuckySkill : Bool) : Bool :=
  decide (level < 5) && knowsLuckySkill

/-- `context.reason || 'explicit_no_penalty'`: a non-empty custom reason wins;
an absent or empty reason falls back to the fixed tag. -/
def explicitNoPenaltyReason (reason : Option String) : String :=
  match reason with
  | some r => if r = "" then "explicit_no_penalty" else r
  | none => "explicit_no_penalty"

/-- At or above the configured maximum level the final EXP interval is used. -/
def isMaxLevel (level maxLevel : Nat) : Prop := maxLevel ≤ level

/-- C4 EXP interval used by the death penalty: `thresholds[level] -
thresholds[level - 1]` below the cap, and the final interval at/above the cap. -/
def deathLevelInterval (level maxLevel : Nat) (thresholds : Nat → Nat) : Nat :=
  let lv := atLeastOne level
  let cap := atLeastOne maxLevel
  if cap ≤ lv then
    if cap < 2 then 0 else thresholds (cap - 1) - thresholds (cap - 2)
  else thresholds lv - thresholds (lv - 1)

/-- Skip/no-penalty reason tag. Precedence: explicit, arena, event, dontdecexp,
duel, lucky, pvp_zone, siege_participant. -/
def deathNoPenaltyReason (level : Nat) (ctx : DeathPenaltyContext) : Option String :=
  if ctx.explicitNoPenalty then some (explicitNoPenaltyReason ctx.explicitReason)
  else if ctx.arena then some "arena"
  else if ctx.event then some "event"
  else if ctx.dontDecexp then some "dont_decexp"
  else if ctx.duel then some "duel"
  else if ctx.lucky || hasLuckyProtection level ctx.luckySkill then some "lucky"
  else if ctx.pvpZone && ctx.killerPlayable && !ctx.siegeZone then some "pvp_zone"
  else if ctx.siegeZone && ctx.siegeParticipant &&
      (ctx.killerPlayable || ctx.killerSiegeNpc) then some "siege_participant"
  else none

/-- A death carries no EXP penalty exactly when a reason tag is present. -/
def noDeathPenalty (level : Nat) (ctx : DeathPenaltyContext) : Prop :=
  deathNoPenaltyReason level ctx ≠ none

/-- Floor of a rational magnitude as a natural (negative values clamp to 0). -/
def floorMag (x : Rat) : Nat := Int.toNat (Rat.floor x)

/-- EXP actually removed by a death, floored at the character's current EXP.
Precedence: skip flags -> special-zone multiplier -> enemy peace zero ->
quarter (enemy/war or festival) -> normal taper. -/
def deathPenaltyLoss (expBefore level maxLevel : Nat)
    (thresholds : Nat → Nat) (ctx : DeathPenaltyContext) : Nat :=
  if deathNoPenaltyReason level ctx ≠ none then 0
  else
    let interval := deathLevelInterval level maxLevel thresholds
    let hb := deathHalfBps level
    let raw : Nat :=
      if ctx.specialZone then
        floorMag ((interval : Rat) * (hb : Rat) * ctx.zoneMultiplier / 20000)
      else if ctx.peaceZero then 0
      else if ctx.quarterPenalty then (interval * hb) / 80000
      else (interval * hb) / 20000
    Nat.min expBefore raw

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

/-- Inputs to the death-penalty context derivation. `clanWarOutgoing` and
`clanWarIncoming` are the two directed war declarations; `realEnemy` models
`victim.IsRealEnemyTo(killer)`; `victimFlags` models the build-consensus
victim-flag override (exact flags open). -/
structure DeathContextInputs where
  source : DeathSourceKind := .none
  victimClanId : Nat := 0
  killerClanId : Nat := 0
  clanWarOutgoing : Bool := false
  clanWarIncoming : Bool := false
  realEnemy : Bool := false
  victimFlags : Bool := false
  activeSiegeParticipant : Bool := false
  arena : Bool := false
  explicitDuel : Bool := false
  event : Bool := false
  dontDecexp : Bool := false
  peaceCell : Bool := false
  specialZone : Bool := false
  zoneMultiplier : Rat := (1 : Rat)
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

/-- Derived `DeathPenaltyContext` plus the PK-drop suppression bit (active
siege or arena/duel participant). -/
structure DerivedDeathContext where
  context : DeathPenaltyContext
  pkDropSuppressed : Bool
  deriving Repr, DecidableEq

/-- Full death-context derivation. War relation is enemy/war relation in either
direction (outgoing || incoming || realEnemy) or the victim-flag override, not
same-clan/alliance friendship; `dontDecexp`, `peaceCell`, `specialZone` and
`zoneMultiplier` pass through; explicit flags and siege/arena state follow the
existing reference policy. -/
def deriveDeathPenaltyContext (i : DeathContextInputs) : DerivedDeathContext :=
  let killerPlayable := i.source.killerPlayable
  let killerSiegeNpc := i.source.killerSiegeNpc || i.explicitKillerSiegeNpc
  let clanWar := i.explicitClanWar || i.victimFlags ||
    (killerPlayable && (i.realEnemy ||
      (decide (0 < i.victimClanId) && decide (0 < i.killerClanId) &&
        (i.clanWarOutgoing || i.clanWarIncoming))))
  let siegeZone := i.activeSiegeParticipant || i.explicitSiegeZone
  let siegeParticipant := i.activeSiegeParticipant || i.explicitSiegeParticipant
  { context :=
      { explicitNoPenalty := i.explicitNoPenalty,
        explicitReason := if i.explicitNoPenalty then i.explicitReason else none,
        arena := i.arena,
        event := i.event,
        dontDecexp := i.dontDecexp,
        duel := i.explicitDuel,
        pvpZone := i.pvpZone,
        siegeZone := siegeZone,
        siegeParticipant := siegeParticipant,
        killerPlayable := killerPlayable,
        killerSiegeNpc := killerSiegeNpc,
        clanWar := clanWar,
        peaceCell := i.peaceCell,
        specialZone := i.specialZone,
        zoneMultiplier := i.zoneMultiplier,
        festival := i.festival,
        lucky := i.lucky,
        luckySkill := i.luckySkill },
    pkDropSuppressed := i.activeSiegeParticipant || i.arena }

end C4Spec.DeathPenalty
