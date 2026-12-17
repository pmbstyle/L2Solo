/-! # Chronicle 4 alliance, Olympiad, hero and Noblesse parameterized models

Alliance management, Olympiad competition/hero rules and Noblesse effect entitlements are
authority-blocked (issues 334/349/350): no pinned C4 values exist for the alliance clan cap
(public sources disagree: 3/5/12), the Olympiad cycle/scoring/hero count/duration, or the
Noblesse entitlements. This module therefore models the structural gates and transitions
with caller-supplied parameters and proves only parameterized invariants — no canonical
numeric value is asserted as proven. The Noblesse eligibility condition (level 76 and
third-class transfer) is the C4-stated grant rule and is modelled explicitly. -/

namespace C4Spec.Social

/-! ## Alliance management (authority-blocked cap) -/

/-- Authority-blocked alliance policy parameter: a per-alliance clan cap supplied by the
caller (the canonical C4 cap is not pinned). -/
structure AllianceParams where
  maxClans : Nat
  deriving DecidableEq, Repr

/-- Alliance state: member clan ids, leader clan id, crest id and dissolved flag. -/
structure AllianceState where
  members : List Nat
  leaderClanId : Nat
  crestId : Nat
  dissolved : Bool
  deriving DecidableEq, Repr

def emptyAllianceState : AllianceState :=
  { members := [], leaderClanId := 0, crestId := 0, dissolved := false }

/-- Structural formation predicate: cap >= 2, 2..maxClans distinct non-zero members with
leader among them. -/
def allianceFormOk (p : AllianceParams) (leader : Nat) (members : List Nat) : Bool :=
  decide (2 ≤ p.maxClans ∧ 2 ≤ members.length ∧ members.length ≤ p.maxClans ∧
    leader ≠ 0 ∧ members.Nodup) && members.contains leader &&
  members.all (fun c => c ≠ 0)

/-- Form an alliance: at least two distinct non-zero clans, at most `maxClans`, with the
leader among the members. Returns `none` when any structural condition fails. -/
def allianceForm (p : AllianceParams) (leader : Nat) (members : List Nat) : Option AllianceState :=
  if allianceFormOk p leader members then
    some { members := members, leaderClanId := leader, crestId := 0, dissolved := false }
  else none

/-- Invite structural predicate: not dissolved, not already a member, non-zero id and below
the configured cap. -/
def allianceInviteOk (p : AllianceParams) (st : AllianceState) (clan : Nat) : Bool :=
  !st.dissolved && !st.members.contains clan && decide (clan ≠ 0) &&
  decide (st.members.length < p.maxClans)

/-- Invite a clan: refused when dissolved, already a member, zero id, or at the cap. -/
def allianceInvite (p : AllianceParams) (st : AllianceState) (clan : Nat) : Option AllianceState :=
  if allianceInviteOk p st clan then
    some { st with members := st.members ++ [clan] }
  else none

/-- Leave: filter the departing clan out of the member list. -/
def allianceLeave (st : AllianceState) (clan : Nat) : AllianceState :=
  { st with members := st.members.filter (fun c => c ≠ clan) }

/-- Dissolve: clear all members and mark dissolved. -/
def allianceDissolve (st : AllianceState) : AllianceState :=
  { st with members := [], dissolved := true }

/-! ## Olympiad competition and hero selection (authority-blocked parameters) -/

/-- Authority-blocked Olympiad parameters (level threshold, noblesse requirement, point
schedule, hero count and hero duration supplied by the caller; no canonical C4 numbers
are asserted). -/
structure OlympiadParams where
  minLevel : Nat
  requiresNoblesse : Bool
  winPoints : Nat
  drawPoints : Nat
  lossPoints : Nat
  heroCountPerClass : Nat
  heroDurationDays : Nat
  deriving DecidableEq, Repr

structure OlympiadEntry where
  noblesse : Bool
  level : Nat
  classId : Nat
  points : Nat
  matchCount : Nat
  deriving DecidableEq, Repr

/-- Olympiad eligibility: positive level at least the minimum and, when required, Noblesse. -/
def olympiadEligible (p : OlympiadParams) (e : OlympiadEntry) : Bool :=
  decide (0 < e.level ∧ p.minLevel ≤ e.level ∧ (p.requiresNoblesse → e.noblesse = true))

/-- Match point award: outcome 1 = win, 0 = draw, otherwise loss. -/
def olympiadPointsFor (p : OlympiadParams) (outcome : Nat) : Nat :=
  if outcome = 1 then p.winPoints else if outcome = 0 then p.drawPoints else p.lossPoints

/-- Hero selection for one class: eligible entries of that class, first `heroCountPerClass`.
(No ordering policy is claimed; callers rank entries before selection.) -/
def olympiadHeroesForClass (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) : List OlympiadEntry :=
  ((entries.filter (fun e => e.classId = classId && olympiadEligible p e)).take p.heroCountPerClass)

/-- Hero status: hero flag, class, selection cycle and hero-jewelry flag. -/
structure HeroStatus where
  isHero : Bool
  heroClassId : Nat
  heroCycle : Nat
  heroJewelry : Bool
  deriving DecidableEq, Repr

/-- Hero status clears at the next selection cycle; before it the status is unchanged. -/
def heroStatusAtSelection (cycle nextSelectionCycle : Nat) (st : HeroStatus) : HeroStatus :=
  if nextSelectionCycle ≤ cycle then
    { isHero := false, heroClassId := 0, heroCycle := cycle, heroJewelry := false }
  else st

/-- Hero jewelry item ids 6611..6621 (D1 excludes them from PK drops). -/
def heroJewelryIds : List Nat := (List.range 11).map (fun i => 6611 + i)
def heroJewelryExemptFromPkDrop (itemId : Nat) : Bool :=
  decide (itemId ∈ heroJewelryIds)

/-! ## Noblesse grant and status -/

/-- Noblesse policy parameters; the C4 default is level 76 + third-class transfer. -/
structure NoblesseParams where
  minLevel : Nat
  requiresThirdClass : Bool
  deriving DecidableEq, Repr

def noblesseDefaultParams : NoblesseParams :=
  { minLevel := 76, requiresThirdClass := true }

/-- Noblesse eligibility: level at least `minLevel` and (when required) third-class transfer. -/
def noblesseEligible (p : NoblesseParams) (level : Nat) (thirdClass : Bool) : Bool :=
  decide (p.minLevel ≤ level ∧ (p.requiresThirdClass → thirdClass = true))

/-- Grant Noblesse: an existing Noblesse status persists; otherwise eligibility grants it. -/
def grantNoblesse (p : NoblesseParams) (status : Bool) (level : Nat) (thirdClass : Bool) : Bool :=
  status || noblesseEligible p level thirdClass

end C4Spec.Social
