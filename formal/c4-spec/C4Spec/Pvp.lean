import C4Spec.Karma

/-! # Chronicle 4 PvP and PK kill-tally specification

Clean-room integer/boolean model of the pre-cutover `PvpRules` matrix:

* `flagsAttacker(targetKarma)`: attacking a karma-free target flags the
  attacker (`targetKarma = 0`);
* `killOutcome`: white killer + white flagged victim -> `pvp`; mutual clan
  war -> `pvp`; karma'd victim -> `pvp`; white unflagged victim -> `pk` for a
  character or `karma` for its summon/pet; flagged victim killed by a karma'd
  killer -> `none`. A `pvp` outcome only applies to a character victim; a
  summon/pet victim in a `pvp` branch yields `none`;
* `tallyAfterKill`: PK (and karma-only) outcomes award
  `min(10000, 240 * max(1, floor(pk/2)) * max(1, floor(max(1, killerLevel) / max(1, victimLevel))))`
  with both levels normalized with `max(1, level)` before the division;
  karma read from the PK count `before` the kill; `pvp` increments PvP only;
  `pk` increments PK only; `karma` leaves PK unchanged.

The runtime uses `i32` counters and saturating additions, and the caller
suppresses tallies inside arena/siege/PvP-zone contexts; those edge behaviours
are tested-only through oracle vectors. -/

namespace C4Spec.Pvp

open C4Spec.Karma

/-- `PvpRules.KILL_OUTCOMES`. -/
inductive KillOutcome
  | none
  | pvp
  | pk
  | karma
  deriving DecidableEq, Repr

/-- `PvpRules.flagsAttacker`: attacking a character flags the attacker only
when the target has no karma. -/
def flagsAttacker (targetKarma : Nat) : Bool :=
  targetKarma == 0

/-- `PvpRules.killOutcome` outcome matrix. -/
def killOutcome (killerKarma victimKarma : Nat)
    (victimFlagged mutualWar victimIsPlayer : Bool) : KillOutcome :=
  let onlyPlayer (outcome : KillOutcome) : KillOutcome :=
    if victimIsPlayer then outcome else KillOutcome.none
  if killerKarma = 0 ∧ victimKarma = 0 ∧ victimFlagged = true then
    onlyPlayer KillOutcome.pvp
  else if mutualWar = true then
    onlyPlayer KillOutcome.pvp
  else if victimKarma ≠ 0 then
    onlyPlayer KillOutcome.pvp
  else if victimFlagged = false then
    if victimIsPlayer then KillOutcome.pk else KillOutcome.karma
  else
    KillOutcome.none

/-- Killer PvP/PK/karma counters before a kill. -/
structure PvpTally where
  pvp : Nat
  pk : Nat
  karma : Nat
  deriving Repr, DecidableEq

/-- `PvpRules.tallyAfterKill`: applies `outcome` to the killer's counters. The
karma award reads the PK count before this kill. -/
def tallyAfterKill (killerPvp killerPk killerKarma killerLevel victimLevel : Nat)
    (outcome : KillOutcome) : PvpTally :=
  let award :=
    match outcome with
    | KillOutcome.pk | KillOutcome.karma => pkKillKarma killerPk killerLevel victimLevel
    | _ => 0
  { pvp := killerPvp + (match outcome with | KillOutcome.pvp => 1 | _ => 0),
    pk := killerPk + (match outcome with | KillOutcome.pk => 1 | _ => 0),
    karma := killerKarma + award }

end C4Spec.Pvp
