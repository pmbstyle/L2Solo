import C4Spec.Social

/-! # Chronicle 4 Olympiad arena state machine specification

Clean-room finite state machine modelling an Olympiad competition cycle
(`register`, `withdraw`, `matchStart`, `matchFinish`, `returnToIdle`,
`resetPeriod`, `grantPeriodPoints`) composed directly over `C4Spec.Social`'s
`OlympiadParams`, `OlympiadEntry`, `olympiadEligible`, `olympiadHeroTop`, and
`olympiadHeroesForClass`:

* **Registration & match guards**: entering the queue or starting a match
  requires an open competition window, eligibility under
  `C4Spec.Social.olympiadEligible` (respecting `p.requiresNoblesse`,
  third-class, main-class, positive-point, and minimum-level parameters), and
  valid phase transitions.
* **Points floor, stake cap & overflow safety**: point transfers reuse
  `min (winner / divisor) (loser / divisor)` (total when `divisor = 0`),
  clamp the loser at zero (`Nat` subtraction), cap the loser's loss at their
  own stake, cap the winner's balance at `maxPoints`, and never create points
  above the pre-match sum. In-match `withdraw` (forfeit/disconnect) settles via
  the exact same `settleMatch` helper as `matchFinish`, crediting the opponent
  with a win, `matchCount + 1`, and stake transfer while recording the
  forfeiter's loss and `matchCount + 1`.
* **Multi-match & season reset cycle**: `returnToIdle` returns a `.finished`
  contestant to `.idle` without altering points or match statistics, allowing
  contestants to complete multiple matches within a period (including reaching
  `heroMinMatches = 5`). `resetPeriod` delegates to
  `C4Spec.Social.olympiadSeasonReset` (`previousPoints := points`, resetting
  `points`, `matchCount`, `wins`, and `losses` to `0`). `grantPeriodPoints`
  seeds a freshly reset period's contestants with `min maxPoints initialPoints`
  so period 2+ registration passes `requirePositivePoints`.
* **Hero selection uniqueness**: delegated to `C4Spec.Social.olympiadHeroesForClass`,
  yielding at most one unique winner per main class who meets the minimum
  matches and wins thresholds (exact ties on points and matches yield none).

All theorems are proved in `C4Spec/Proofs/Olympiad.lean` and audited in
`C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.Olympiad

open C4Spec.Social

/-- Lifecycle phase of a contestant within an Olympiad period. -/
inductive OlyPhase where
  | idle
  | registered
  | inMatch
  | finished
  deriving DecidableEq, Repr

/-- Per-contestant state tracked by the Olympiad arena FSM. -/
structure OlyContestant where
  charId : Nat
  classId : Nat
  level : Nat
  noblesse : Bool
  thirdClass : Bool
  mainClass : Bool
  points : Nat
  previousPoints : Nat
  matchCount : Nat
  wins : Nat
  losses : Nat
  phase : OlyPhase
  deriving DecidableEq, Repr

/-- Project an arena contestant into `C4Spec.Social.OlympiadEntry`. -/
def OlyContestant.toEntry (c : OlyContestant) : OlympiadEntry :=
  { noblesse := c.noblesse,
    thirdClass := c.thirdClass,
    mainClass := c.mainClass,
    level := c.level,
    classId := c.classId,
    points := c.points,
    matchCount := c.matchCount,
    wins := c.wins }

/-- Two-contestant Olympiad arena and period state. -/
structure OlyState where
  period : Nat
  windowOpen : Bool
  maxPoints : Nat
  matchActive : Bool
  a : OlyContestant
  b : OlyContestant
  deriving DecidableEq, Repr

/-- Arena FSM actions. `isA = true` selects contestant `a`, `false` selects `b`. -/
inductive OlyAction where
  | register (isA : Bool)
  | withdraw (isA : Bool)
  | matchStart
  | matchFinish (aWon : Bool)
  | returnToIdle (isA : Bool)
  | resetPeriod
  | grantPeriodPoints
  deriving DecidableEq, Repr

/-- Total Olympiad stake transfer: canonical C4 `ceil(min(winnerPts, loserPts) / divisor)`,
returning `0` when `divisor = 0` or either balance is `0`. Matches
`C4Spec.Social.olympiadPointTransfer` for all divisors. -/
def stakeTransfer (divisor winnerPts loserPts : Nat) : Nat :=
  let m := min winnerPts loserPts
  if divisor = 0 ∨ m = 0 then 0 else (m - 1) / divisor + 1

/-- Apply a stake transfer symmetrically: cap the transferred delta at
`min raw (maxPoints - winnerPts)` so total points are strictly conserved even
at the `maxPoints` ceiling (whenever `winnerPts ≤ maxPoints`), and the loser
never drops below zero. -/
def applyStakeUpdate (divisor winnerPts loserPts maxPoints : Nat) : Nat × Nat :=
  let raw := stakeTransfer divisor winnerPts loserPts
  let delta := min raw (maxPoints - winnerPts)
  (winnerPts + delta, loserPts - delta)

/-- Registration guard: competition window open, contestant idle, and
`C4Spec.Social.olympiadEligible` (honors `p.requiresNoblesse`). -/
def canRegister (p : OlympiadParams) (windowOpen : Bool) (c : OlyContestant) : Bool :=
  windowOpen && decide (c.phase = .idle) && olympiadEligible p c.toEntry

/-- Match-start guard: competition window open, distinct contestants, both
registered, and both `olympiadEligible` (honors `p.requiresNoblesse`). -/
def canStartMatch (p : OlympiadParams) (windowOpen : Bool)
    (a b : OlyContestant) : Bool :=
  windowOpen &&
    decide (a.charId ≠ b.charId) &&
    decide (a.phase = .registered) &&
    decide (b.phase = .registered) &&
    olympiadEligible p a.toEntry &&
    olympiadEligible p b.toEntry

/-- Reset a single contestant for a new Olympiad period via
`C4Spec.Social.olympiadSeasonReset`: copies `previousPoints := c.points` and
resets `points`, `matchCount`, `wins`, and `losses` to `0`. -/
def resetContestant (c : OlyContestant) : OlyContestant :=
  let row : OlympiadSeasonRow :=
    { heroType := 0,
      heroWinCount := 0,
      previousPoint := c.previousPoints,
      olympiadPoint := c.points,
      matchCount := c.matchCount,
      olympiadWinCount := c.wins,
      olympiadLoseCount := c.losses }
  let r := olympiadSeasonReset false row
  { c with
    previousPoints := r.previousPoint,
    points := r.olympiadPoint,
    matchCount := r.matchCount,
    wins := r.olympiadWinCount,
    losses := r.olympiadLoseCount,
    phase := .idle }

/-- Arena well-formedness invariant: both balances respect `maxPoints`, and
`matchActive = true` iff both contestants are in `.inMatch`. -/
def OlyState.wellFormed (st : OlyState) : Prop :=
  st.a.points ≤ st.maxPoints ∧
    st.b.points ≤ st.maxPoints ∧
    (st.matchActive = true ↔ st.a.phase = .inMatch ∧ st.b.phase = .inMatch)

/-- Shared match settlement helper used by both `matchFinish` and in-match
`withdraw` (forfeit/disconnect). Requires an active match with both contestants
in `.inMatch`; settles via `applyStakeUpdate`, increments both `matchCount`
values, records the winner/loser, clears `matchActive`, and moves both
contestants to `.finished`. -/
def settleMatch (p : OlympiadParams) (st : OlyState) (aWon : Bool) : Option OlyState :=
  if st.matchActive &&
      decide (st.a.phase = .inMatch) && decide (st.b.phase = .inMatch) then
    if aWon then
      let (wa, lb) := applyStakeUpdate p.winTransferDivisor st.a.points st.b.points st.maxPoints
      some { st with
        matchActive := false,
        a := { st.a with
          points := wa,
          matchCount := st.a.matchCount + 1,
          wins := st.a.wins + 1,
          phase := .finished },
        b := { st.b with
          points := lb,
          matchCount := st.b.matchCount + 1,
          losses := st.b.losses + 1,
          phase := .finished } }
    else
      let (wb, la) := applyStakeUpdate p.winTransferDivisor st.b.points st.a.points st.maxPoints
      some { st with
        matchActive := false,
        a := { st.a with
          points := la,
          matchCount := st.a.matchCount + 1,
          losses := st.a.losses + 1,
          phase := .finished },
        b := { st.b with
          points := wb,
          matchCount := st.b.matchCount + 1,
          wins := st.b.wins + 1,
          phase := .finished } }
  else none

/-- Single transition step for the Olympiad arena FSM. Returns `none` when an
action violates a state or eligibility guard. -/
def olyStep (p : OlympiadParams) (st : OlyState) (act : OlyAction) : Option OlyState :=
  match act with
  | .register isA =>
    if isA then
      if canRegister p st.windowOpen st.a then
        some { st with a := { st.a with phase := .registered } }
      else none
    else
      if canRegister p st.windowOpen st.b then
        some { st with b := { st.b with phase := .registered } }
      else none
  | .withdraw isA =>
    if isA then
      match st.a.phase with
      | .registered =>
        some { st with a := { st.a with phase := .idle } }
      | .inMatch =>
        -- In-match forfeit settles identically to the opponent winning.
        settleMatch p st false
      | _ => none
    else
      match st.b.phase with
      | .registered =>
        some { st with b := { st.b with phase := .idle } }
      | .inMatch =>
        -- In-match forfeit settles identically to the opponent winning.
        settleMatch p st true
      | _ => none
  | .matchStart =>
    if !st.matchActive && canStartMatch p st.windowOpen st.a st.b then
      some { st with
        matchActive := true,
        a := { st.a with phase := .inMatch },
        b := { st.b with phase := .inMatch } }
    else none
  | .matchFinish aWon =>
    settleMatch p st aWon
  | .returnToIdle isA =>
    if !st.matchActive then
      if isA then
        if st.a.phase = .finished then
          some { st with a := { st.a with phase := .idle } }
        else none
      else
        if st.b.phase = .finished then
          some { st with b := { st.b with phase := .idle } }
        else none
    else none
  | .resetPeriod =>
    if !st.matchActive then
      some { st with
        period := st.period + 1,
        matchActive := false,
        a := resetContestant st.a,
        b := resetContestant st.b }
    else none
  | .grantPeriodPoints =>
    if !st.matchActive &&
        decide (st.a.phase = .idle) && decide (st.b.phase = .idle) &&
        decide (st.a.points = 0) && decide (st.b.points = 0) &&
        decide (st.a.matchCount = 0) && decide (st.b.matchCount = 0) then
      let initPts := min st.maxPoints p.initialPoints
      some { st with
        a := { st.a with points := initPts },
        b := { st.b with points := initPts } }
    else none

/-- Total step helper used for multi-step traces: rejected actions leave the
state unchanged. -/
def olyStepTotal (p : OlympiadParams) (st : OlyState) (act : OlyAction) : OlyState :=
  (olyStep p st act).getD st

/-- Class hero selection delegated to `C4Spec.Social.olympiadHeroesForClass`. -/
def selectClassHero (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) : List OlympiadEntry :=
  olympiadHeroesForClass p entries classId

end C4Spec.Olympiad
