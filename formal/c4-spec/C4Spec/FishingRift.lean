import C4Spec.Events

/-! # Chronicle 4 Fishing and Dimensional Rift state machine specifications

Clean-room finite state machines modelling:

1. **Fishing FSM** (`startCast`, `fishBite`, `setFishStance`, `pump`, `reel`,
   `tickTimer`, `cancel`, `finish`):
   * reuses `C4Spec.Events.FishingActivityParams`, `fishingCastAllowed` (in
     `startCast`), and `fishingCatchAllowed` (in `finish`);
   * models Chronicle 4's resting/pulling phase-matching mechanic: `pump` deals
     damage while `.resting` and penalizes while `.pulling`; `reel` deals
     damage while `.pulling` and penalizes while `.resting`; wrong-phase
     actions heal the fish (capped at `maxHp`) and increment `wrongActions`,
     breaking the line (`.failed`) once `wrongActions ≥ cfg.maxWrongActions`
     (a caller-supplied parameter; no canonical numeric value is asserted);
   * bounded fish HP (`fishHp ≤ maxHp`), wrong-action count
     (`wrongActions ≤ maxWrongActions`), and rod timer (`timer ≤ maxTimer`)
     preserved by every transition;
   * winning via `finish` from `.fighting` holds iff `fishHp = 0`,
     `0 < timer`, and `fishingCatchAllowed` holds;
   * timeout and broken line move to `.failed`;
   * terminal states (`.won`, `.failed`, `.cancelled`) reject further actions
     and are absorbing under the total transition function.

2. **Dimensional Rift FSM** (`enterRift`, `jumpRoom`, `enterBossRoom`,
   `exitRift`, `timeout`):
   * entry validates party size bounds, minimum level, optional Quest 635 flag,
     room index range, and sufficient Dimensional Fragments;
   * fragment consumption is exact and non-negative (`after + fee = before`);
   * room hops are strictly bounded by `maxHops` (`hops ≤ maxHops` invariant,
     hops rejected once `hops = maxHops`);
   * `inBossRoom = true` requires an active session in `.inBossRoom`;
   * clean exit and timeout clear `active`, `inBossRoom`, `hops`,
     `remainingTime`, and `partySize`.

All theorems are proved in `C4Spec/Proofs/FishingRift.lean` and audited in
`C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.FishingRift

/-! ## Fishing finite state machine -/

/-- Phases of a single fishing attempt. -/
inductive FishPhase where
  | idle
  | casting
  | fighting
  | won
  | failed
  | cancelled
  deriving DecidableEq, Repr

/-- Terminal phases cannot transition further. -/
def FishPhase.isTerminal : FishPhase → Bool
  | .won => true
  | .failed => true
  | .cancelled => true
  | _ => false

/-- Fish movement stance during `.fighting`: `pump` is effective on `.resting`,
`reel` is effective on `.pulling`. -/
inductive FishStance where
  | resting
  | pulling
  deriving DecidableEq, Repr

/-- Bounded configuration for a fishing attempt, reusing
`C4Spec.Events.FishingActivityParams`. All numeric bounds (including
`maxWrongActions`) are caller-supplied parameters; no canonical numeric value
is asserted. -/
structure FishConfig where
  activity : C4Spec.Events.FishingActivityParams
  maxHp : Nat
  maxTimer : Nat
  maxWrongActions : Nat
  pumpDmg : Nat
  reelDmg : Nat
  wrongRegen : Nat
  deriving DecidableEq, Repr

/-- Runtime state of a fishing attempt. -/
structure FishState where
  phase : FishPhase
  stance : FishStance
  fishHp : Nat
  wrongActions : Nat
  timer : Nat
  skillLevel : Nat
  hasRod : Bool
  inWater : Bool
  hasLure : Bool
  chargedShot : Bool
  deriving DecidableEq, Repr

/-- Actions accepted by the fishing FSM. -/
inductive FishAction where
  | startCast (initialHp initialTimer : Nat)
  | fishBite (initialStance : FishStance)
  | setFishStance (stance : FishStance)
  | pump
  | reel
  | tickTimer (dt : Nat)
  | cancel
  | finish
  deriving DecidableEq, Repr

/-- Bound invariant for fishing state. -/
def FishState.wellFormed (cfg : FishConfig) (st : FishState) : Prop :=
  st.fishHp ≤ cfg.maxHp ∧
    st.wrongActions ≤ cfg.maxWrongActions ∧
    st.timer ≤ cfg.maxTimer

/-- Shared resting/pulling action handler used by `pump` (expected `.resting`)
and `reel` (expected `.pulling`). Matching stance reduces fish HP and eases
`wrongActions`; wrong stance heals fish HP (capped at `maxHp`) and increments
`wrongActions`, breaking the line (`.failed`) at `cfg.maxWrongActions`. -/
def applyFishAction (cfg : FishConfig) (st : FishState)
    (expected : FishStance) (dmg : Nat) : Option FishState :=
  if st.phase = .fighting && decide (0 < st.timer ∧ 0 < st.fishHp) then
    if st.stance = expected then
      some { st with
        fishHp := st.fishHp - dmg,
        wrongActions := st.wrongActions - 1 }
    else
      let newHp := min cfg.maxHp (st.fishHp + cfg.wrongRegen)
      let nextWrong := st.wrongActions + 1
      if cfg.maxWrongActions ≤ nextWrong then
        some { st with
          phase := .failed,
          fishHp := newHp,
          wrongActions := cfg.maxWrongActions }
      else
        some { st with
          fishHp := newHp,
          wrongActions := nextWrong }
  else none

/-- Single fishing FSM step. Returns `none` when an action is invalid or when
the session is already in a terminal phase. -/
def fishStep (cfg : FishConfig) (st : FishState) (act : FishAction) : Option FishState :=
  if st.phase.isTerminal then none
  else
    match act with
    | .startCast initialHp initialTimer =>
      if st.phase = .idle && st.hasLure &&
          C4Spec.Events.fishingCastAllowed cfg.activity st.skillLevel
            st.inWater st.hasRod st.chargedShot &&
          decide (0 < initialHp ∧ initialHp ≤ cfg.maxHp ∧
            0 < initialTimer ∧ initialTimer ≤ cfg.maxTimer) then
        some { st with
          phase := .casting,
          fishHp := initialHp,
          wrongActions := 0,
          timer := initialTimer }
      else none
    | .fishBite initialStance =>
      if st.phase = .casting && decide (0 < st.timer) then
        some { st with phase := .fighting, stance := initialStance }
      else none
    | .setFishStance stance =>
      if st.phase = .fighting && decide (0 < st.timer) then
        some { st with stance := stance }
      else none
    | .pump =>
      applyFishAction cfg st .resting cfg.pumpDmg
    | .reel =>
      applyFishAction cfg st .pulling cfg.reelDmg
    | .tickTimer dt =>
      match st.phase with
      | .casting =>
        if st.timer ≤ dt then
          some { st with timer := 0, phase := .failed }
        else
          some { st with timer := st.timer - dt }
      | .fighting =>
        if st.timer ≤ dt then
          some { st with timer := 0, phase := .failed }
        else
          some { st with timer := st.timer - dt }
      | _ => none
    | .cancel =>
      if st.phase = .casting || st.phase = .fighting then
        some { st with phase := .cancelled, timer := 0 }
      else none
    | .finish =>
      if st.phase = .fighting then
        if st.fishHp = 0 && decide (0 < st.timer) &&
            C4Spec.Events.fishingCatchAllowed cfg.activity true st.inWater then
          some { st with phase := .won }
        else if st.timer = 0 then
          some { st with phase := .failed }
        else none
      else none

/-- Total fishing step: rejected/terminal actions preserve the current state. -/
def fishStepTotal (cfg : FishConfig) (st : FishState) (act : FishAction) : FishState :=
  (fishStep cfg st act).getD st

/-! ## Dimensional Rift finite state machine -/

/-- Phases of a party's Dimensional Rift run. -/
inductive RiftPhase where
  | outside
  | inRoom
  | inBossRoom
  | exited
  | timedOut
  deriving DecidableEq, Repr

/-- Configuration bounds for a Dimensional Rift tier. -/
structure RiftConfig where
  base : C4Spec.Events.RiftParams
  fragmentFee : Nat
  maxHops : Nat
  maxDuration : Nat
  deriving DecidableEq, Repr

/-- Runtime state of a party inside (or outside) the Dimensional Rift. -/
structure RiftState where
  phase : RiftPhase
  active : Bool
  fragments : Nat
  hops : Nat
  roomIndex : Nat
  inBossRoom : Bool
  remainingTime : Nat
  partySize : Nat
  deriving DecidableEq, Repr

/-- Actions accepted by the Dimensional Rift FSM. -/
inductive RiftAction where
  | enterRift (partySize minMemberLevel : Nat) (q635Done : Bool) (startRoom : Nat)
  | jumpRoom (nextRoom : Nat)
  | enterBossRoom (bossRoom : Nat)
  | tickTime (dt : Nat)
  | exitRift
  | timeout
  deriving DecidableEq, Repr

/-- Structural invariant for the Dimensional Rift FSM. -/
def RiftState.wellFormed (cfg : RiftConfig) (st : RiftState) : Prop :=
  st.hops ≤ cfg.maxHops ∧
    (st.inBossRoom = true → st.active = true ∧ st.phase = .inBossRoom) ∧
    (st.active = false → st.inBossRoom = false ∧ st.hops = 0) ∧
    st.remainingTime ≤ cfg.maxDuration

/-- Single Dimensional Rift FSM step. -/
def riftStep (cfg : RiftConfig) (st : RiftState) (act : RiftAction) : Option RiftState :=
  match act with
  | .enterRift partySize minMemberLevel q635Done startRoom =>
    if st.phase = .outside && !st.active &&
        C4Spec.Events.riftPassageAllowed cfg.base q635Done minMemberLevel partySize startRoom true &&
        decide (cfg.fragmentFee ≤ st.fragments) then
      some {
        phase := .inRoom,
        active := true,
        fragments := st.fragments - cfg.fragmentFee,
        hops := 0,
        roomIndex := startRoom,
        inBossRoom := false,
        remainingTime := cfg.maxDuration,
        partySize := partySize }
    else none
  | .jumpRoom nextRoom =>
    if st.phase = .inRoom && st.active &&
        decide (st.hops < cfg.maxHops ∧
          nextRoom < cfg.base.roomCount ∧
          nextRoom ≠ st.roomIndex ∧
          0 < st.remainingTime) then
      some { st with
        hops := st.hops + 1,
        roomIndex := nextRoom }
    else none
  | .enterBossRoom bossRoom =>
    if st.phase = .inRoom && st.active &&
        decide (st.hops < cfg.maxHops ∧
          bossRoom < cfg.base.roomCount ∧
          0 < st.remainingTime) then
      some { st with
        phase := .inBossRoom,
        hops := st.hops + 1,
        roomIndex := bossRoom,
        inBossRoom := true }
    else none
  | .tickTime dt =>
    if st.active then
      if st.remainingTime ≤ dt then
        some { st with
          phase := .timedOut,
          active := false,
          hops := 0,
          inBossRoom := false,
          remainingTime := 0,
          partySize := 0 }
      else
        some { st with remainingTime := st.remainingTime - dt }
    else none
  | .exitRift =>
    if st.active && (st.phase = .inRoom || st.phase = .inBossRoom) then
      some { st with
        phase := .exited,
        active := false,
        hops := 0,
        inBossRoom := false,
        remainingTime := 0,
        partySize := 0 }
    else none
  | .timeout =>
    if st.active && (st.phase = .inRoom || st.phase = .inBossRoom) then
      some { st with
        phase := .timedOut,
        active := false,
        hops := 0,
        inBossRoom := false,
        remainingTime := 0,
        partySize := 0 }
    else none

/-- Total Dimensional Rift step helper. -/
def riftStepTotal (cfg : RiftConfig) (st : RiftState) (act : RiftAction) : RiftState :=
  (riftStep cfg st act).getD st

end C4Spec.FishingRift
