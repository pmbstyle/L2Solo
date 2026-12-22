import C4Spec.Siege

/-! # Chronicle 4 Clan Hall lease and relogin session persistence FSMs

Clean-room finite state machines modelling:

1. **Clan Hall functions & lease FSM** (`activateFunction`, `deactivateFunction`,
   `renewLease`, `expireLease`, `advanceTime`):
   * reuses `C4Spec.Siege.HallFunctionKind`, `C4Spec.Siege.hallAllowedLevels`,
     and `C4Spec.Siege.hallFee` for grade-scoped tier bounds;
   * lease renewal deducts a non-negative fee capped by treasury balance
     (`treasury' + fee = treasury`);
   * active functions require a paid, unexpired lease
     (`f ∈ activeFunctions → leasePaid = true ∧ now < leaseExpiresAt`);
   * lease expiration clears all active functions and marks the lease unpaid.

2. **Relogin persistence contract FSM** (`enterWorld`, `mutateSession`,
   `cleanLogout`, `dirtyDisconnect`, `reEnterWorld`):
   * models a full character session snapshot: world coordinates `(x, y, z)`,
     vital stats `(hp, mp, cp)` bounded by `(maxHp, maxMp, maxCp)`, active
     buffs/DoTs, skill cooldowns, quest states, macros, and shortcut bar entries;
   * proves that `cleanLogout` followed by `reEnterWorld` preserves the exact
     session snapshot including all collections and vital bounds;
   * provides a negative control proving that an unflushed `dirtyDisconnect`
     followed by `reEnterWorld` violates snapshot preservation whenever a live
     mutation has not been flushed.

All theorems are proved in `C4Spec/Proofs/RelogSession.lean` and audited in
`C4Spec/CheckAxioms.lean`. -/

namespace C4Spec.RelogSession

open C4Spec.Siege

/-! ## Clan Hall functions & lease FSM -/

/-- One active clan hall function entry (kind and configured tier level). -/
structure ActiveHallFn where
  kind : HallFunctionKind
  level : Nat
  deriving DecidableEq, Repr

/-- Clan Hall lease and active-function state. -/
structure HallLeaseState where
  grade : Nat
  treasury : Nat
  now : Nat
  leasePaid : Bool
  leaseExpiresAt : Nat
  activeFunctions : List ActiveHallFn
  deriving DecidableEq, Repr

/-- Clan Hall lease/function FSM actions. -/
inductive HallLeaseAction where
  | activateFunction (kind : HallFunctionKind) (level : Nat)
  | deactivateFunction (kind : HallFunctionKind)
  | renewLease (fee duration : Nat)
  | expireLease
  | advanceTime (dt : Nat)
  deriving DecidableEq, Repr

/-- Helper checking whether a function entry respects grade tier bounds and has
a valid fee table entry in `C4Spec.Siege.hallFee`. -/
def fnTierValid (grade : Nat) (f : ActiveHallFn) : Bool :=
  decide (0 < f.level) &&
    (hallAllowedLevels f.kind grade).contains f.level &&
    (hallFee f.kind grade f.level).isSome

/-- Clan Hall lease invariant:
1. any active function implies the lease is paid and strictly unexpired;
2. every active function satisfies the grade-scoped tier bound in `C4Spec.Siege`. -/
def HallLeaseState.wellFormed (st : HallLeaseState) : Prop :=
  (∀ f ∈ st.activeFunctions, st.leasePaid = true ∧ st.now < st.leaseExpiresAt) ∧
    (∀ f ∈ st.activeFunctions, fnTierValid st.grade f = true)

/-- Remove any existing function entry of the given kind. -/
def removeHallFn (kind : HallFunctionKind) (fs : List ActiveHallFn) : List ActiveHallFn :=
  fs.filter (fun f => f.kind ≠ kind)

/-- Single transition step for the Clan Hall functions & lease FSM. -/
def hallLeaseStep (st : HallLeaseState) (act : HallLeaseAction) : Option HallLeaseState :=
  match act with
  | .activateFunction kind level =>
    if st.leasePaid && decide (st.now < st.leaseExpiresAt) &&
        fnTierValid st.grade { kind := kind, level := level } then
      some { st with
        activeFunctions := removeHallFn kind st.activeFunctions ++
          [{ kind := kind, level := level }] }
    else none
  | .deactivateFunction kind =>
    some { st with activeFunctions := removeHallFn kind st.activeFunctions }
  | .renewLease fee duration =>
    if decide (fee ≤ st.treasury ∧ 0 < duration) then
      let base := if st.leasePaid && decide (st.now < st.leaseExpiresAt)
                  then st.leaseExpiresAt else st.now
      some { st with
        treasury := st.treasury - fee,
        leasePaid := true,
        leaseExpiresAt := base + duration }
    else none
  | .expireLease =>
    if decide (st.leaseExpiresAt ≤ st.now) then
      some { st with
        leasePaid := false,
        activeFunctions := [] }
    else none
  | .advanceTime dt =>
    let nextNow := st.now + dt
    if st.leaseExpiresAt ≤ nextNow then
      some { st with
        now := nextNow,
        leasePaid := false,
        activeFunctions := [] }
    else
      some { st with now := nextNow }

/-! ## Relogin persistence contract FSM -/

/-- Persistent 3-D world coordinates. -/
structure WorldCoords where
  x : Int
  y : Int
  z : Int
  deriving DecidableEq, Repr

/-- Persistent active buff or periodic DoT/HoT entry. -/
structure EffectEntry where
  skillId : Nat
  level : Nat
  remainingMs : Nat
  isDot : Bool
  deriving DecidableEq, Repr

/-- Persistent skill cooldown entry. -/
structure CooldownEntry where
  skillId : Nat
  remainingMs : Nat
  deriving DecidableEq, Repr

/-- Persistent quest progress entry. -/
structure QuestEntry where
  questId : Nat
  cond : Nat
  completed : Bool
  deriving DecidableEq, Repr

/-- Persistent player macro entry. -/
structure MacroEntry where
  macroId : Nat
  slotCount : Nat
  deriving DecidableEq, Repr

/-- Persistent shortcut bar slot entry. -/
structure ShortcutEntry where
  page : Nat
  slot : Nat
  kind : Nat
  targetId : Nat
  deriving DecidableEq, Repr

/-- Full character state expected to roundtrip across clean logout/relogin. -/
structure SessionSnapshot where
  coords : WorldCoords
  hp : Nat
  maxHp : Nat
  mp : Nat
  maxMp : Nat
  cp : Nat
  maxCp : Nat
  effects : List EffectEntry
  cooldowns : List CooldownEntry
  quests : List QuestEntry
  macros : List MacroEntry
  shortcuts : List ShortcutEntry
  deriving DecidableEq, Repr

/-- Vital stat bound invariant on a session snapshot. -/
def SessionSnapshot.vitalsBounded (s : SessionSnapshot) : Prop :=
  s.hp ≤ s.maxHp ∧ s.mp ≤ s.maxMp ∧ s.cp ≤ s.maxCp

/-- Clamp vital stats to their respective maxima. -/
def clampSnapshotVitals (s : SessionSnapshot) : SessionSnapshot :=
  { s with
    hp := min s.hp s.maxHp,
    mp := min s.mp s.maxMp,
    cp := min s.cp s.maxCp }

/-- Online/offline phase of the relogin session FSM. -/
inductive SessionPhase where
  | offline
  | inWorld
  deriving DecidableEq, Repr

/-- Session state separating live in-memory state from persisted storage. -/
structure RelogState where
  phase : SessionPhase
  live : Option SessionSnapshot
  persisted : Option SessionSnapshot
  dirty : Bool
  deriving DecidableEq, Repr

/-- Actions for the relogin persistence contract FSM. -/
inductive RelogAction where
  | enterWorld (initial : SessionSnapshot)
  | mutateSession (updated : SessionSnapshot)
  | cleanLogout
  | dirtyDisconnect
  | reEnterWorld
  deriving DecidableEq, Repr

/-- Well-formedness invariant: online iff `live.isSome`, any live/persisted
snapshot has bounded vitals, and clean state implies `persisted = live` when
online. -/
def RelogState.wellFormed (st : RelogState) : Prop :=
  (st.phase = .inWorld ↔ st.live.isSome = true) ∧
    (∀ s, st.live = some s → s.vitalsBounded) ∧
    (∀ s, st.persisted = some s → s.vitalsBounded) ∧
    (st.phase = .inWorld → st.dirty = false → st.persisted = st.live)

/-- Single step for the relogin persistence contract FSM. -/
def relogStep (st : RelogState) (act : RelogAction) : Option RelogState :=
  match act with
  | .enterWorld initial =>
    match st.phase, st.persisted with
    | .offline, none =>
      let snap := clampSnapshotVitals initial
      some {
        phase := .inWorld,
        live := some snap,
        persisted := some snap,
        dirty := false }
    | _, _ => none
  | .mutateSession updated =>
    match st.phase, st.live with
    | .inWorld, some _ =>
      let snap := clampSnapshotVitals updated
      some { st with
        live := some snap,
        dirty := true }
    | _, _ => none
  | .cleanLogout =>
    match st.phase, st.live with
    | .inWorld, some snap =>
      some {
        phase := .offline,
        live := none,
        persisted := some snap,
        dirty := false }
    | _, _ => none
  | .dirtyDisconnect =>
    match st.phase with
    | .inWorld =>
      some {
        phase := .offline,
        live := none,
        persisted := st.persisted,
        dirty := st.dirty }
    | .offline => none
  | .reEnterWorld =>
    match st.phase, st.persisted with
    | .offline, some snap =>
      some {
        phase := .inWorld,
        live := some snap,
        persisted := some snap,
        dirty := false }
    | _, _ => none

end C4Spec.RelogSession
