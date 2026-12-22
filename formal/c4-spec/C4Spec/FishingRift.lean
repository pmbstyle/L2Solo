import C4Spec.Events

/-! # Chronicle 4 Fishing and Dimensional Rift state machine specifications

Clean-room finite state machines modelling:

1. **Fishing FSM** (`startCast`, `fishBite`, `pump`, `reel`, `tickTimer`,
   `cancel`, `finish`):
   * bounded fish HP (`fishHp ≤ maxHp`), line tension (`tension ≤ maxTension`),
     and rod timer (`timer ≤ maxTimer`) preserved by every transition;
   * winning via `finish` from `.fighting` holds iff fish HP has reached `0`
     while the timer is strictly positive;
   * timeout and broken line (tension exceeding `maxTension` on `pump`) move
     to `.failed`;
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

/-- Bounded configuration for a fishing attempt. -/
structure FishConfig where
  maxHp : Nat
  maxTension : Nat
  maxTimer : Nat
  pumpDmg : Nat
  pumpTension : Nat
  reelDmg : Nat
  reelTensionRelief : Nat
  deriving DecidableEq, Repr

/-- Runtime state of a fishing attempt. -/
structure FishState where
  phase : FishPhase
  fishHp : Nat
  tension : Nat
  timer : Nat
  hasRod : Bool
  inWater : Bool
  hasLure : Bool
  deriving DecidableEq, Repr

/-- Actions accepted by the fishing FSM. -/
inductive FishAction where
  | startCast (initialHp initialTimer : Nat)
  | fishBite
  | pump
  | reel
  | tickTimer (dt : Nat)
  | cancel
  | finish
  deriving DecidableEq, Repr

/-- Bound invariant for fishing state. -/
def FishState.wellFormed (cfg : FishConfig) (st : FishState) : Prop :=
  st.fishHp ≤ cfg.maxHp ∧
    st.tension ≤ cfg.maxTension ∧
    st.timer ≤ cfg.maxTimer

/-- Single fishing FSM step. Returns `none` when an action is invalid or when
the session is already in a terminal phase. -/
def fishStep (cfg : FishConfig) (st : FishState) (act : FishAction) : Option FishState :=
  if st.phase.isTerminal then none
  else
    match act with
    | .startCast initialHp initialTimer =>
      if st.phase = .idle && st.hasRod && st.inWater && st.hasLure &&
          decide (0 < initialHp ∧ initialHp ≤ cfg.maxHp ∧
            0 < initialTimer ∧ initialTimer ≤ cfg.maxTimer) then
        some { st with
          phase := .casting,
          fishHp := initialHp,
          tension := 0,
          timer := initialTimer }
      else none
    | .fishBite =>
      if st.phase = .casting && decide (0 < st.timer) then
        some { st with phase := .fighting }
      else none
    | .pump =>
      if st.phase = .fighting && decide (0 < st.timer ∧ 0 < st.fishHp) then
        let newHp := st.fishHp - cfg.pumpDmg
        if cfg.maxTension < st.tension + cfg.pumpTension then
          -- Line broke: clamp tension to maxTension and fail.
          some { st with
            phase := .failed,
            fishHp := newHp,
            tension := cfg.maxTension }
        else
          some { st with
            fishHp := newHp,
            tension := st.tension + cfg.pumpTension }
      else none
    | .reel =>
      if st.phase = .fighting && decide (0 < st.timer ∧ 0 < st.fishHp) then
        some { st with
          fishHp := st.fishHp - cfg.reelDmg,
          tension := st.tension - cfg.reelTensionRelief }
      else none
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
        some { st with phase := .cancelled, tension := 0, timer := 0 }
      else none
    | .finish =>
      if st.phase = .fighting then
        if st.fishHp = 0 && decide (0 < st.timer) then
          some { st with phase := .won, tension := 0 }
        else if st.timer = 0 then
          some { st with phase := .failed, tension := 0 }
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
