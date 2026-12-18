/-! # Chronicle 4 alliance, Olympiad, hero and Noblesse models

Alliance management: the DEC-16 final-fixed canonical C4 policy is modelled with explicit
constants and predicates — a 12-clan alliance cap including the leader (`c4AllianceParams`),
minimum clan level 5 for creation, a 10-day (864000 s) create-after-dissolution lockout
and a 24-hour (86400 s) oust/dismiss penalty — alongside the parameterized structural
formation/invite/leave/dissolve transitions (`AllianceParams`). Olympiad competition/hero
rules and Noblesse effect entitlements remain authority-blocked (issue 350; alliance and
clan-war runtime gaps are tracked in issues 334/349): no pinned C4 values exist for the
Olympiad cycle/scoring/hero count/duration or the Noblesse entitlements, so those model
only structural gates with caller-supplied parameters. The
Noblesse eligibility condition (level 76 and third-class transfer) is the C4-stated grant
rule and is modelled explicitly. -/

namespace C4Spec.Social

/-! ## Alliance management (structural transitions + DEC-16 canonical policy) -/

/-- Alliance policy parameter: a per-alliance clan cap supplied by the caller. The
canonical C4 value is `c4AllianceParams` (`maxClans = 12`, including the leader); callers
may still instantiate other caps for structural proofs. -/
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

/-! ## DEC-16 canonical C4 alliance policy -/

/-- Canonical C4 alliance clan cap: 12 clans including the leader. -/
def c4AllianceMaxClans : Nat := 12

/-- Canonical C4 alliance formation parameters: 12-clan cap including the leader. -/
def c4AllianceParams : AllianceParams := { maxClans := c4AllianceMaxClans }

/-- Canonical C4 minimum clan level for alliance creation: 5. -/
def c4AllianceMinClanLevel : Nat := 5

/-- Canonical C4 create-after-dissolution lockout: 10 days. -/
def c4AllianceCreateAfterDissolveDays : Nat := 10

/-- Canonical C4 create-after-dissolution lockout in seconds: 10 days = 864000 s. -/
def c4AllianceCreateAfterDissolveSec : Nat := 864000

/-- Canonical C4 oust/dismiss penalty duration: 24 hours. -/
def c4AllianceOustDismissPenaltyHours : Nat := 24

/-- Canonical C4 oust/dismiss penalty duration in seconds: 24 h = 86400 s. -/
def c4AllianceOustDismissPenaltySec : Nat := 86400

/-- Alliance creation level gate: clan level at least 5. -/
def allianceCreationLevelOk (clanLevel : Nat) : Bool :=
  decide (c4AllianceMinClanLevel ≤ clanLevel)

/-- Create-after-dissolution gate: 10 days (864000 s) must have elapsed since the
clan's dissolution before a new alliance can be created. -/
def allianceCreateAfterDissolveOk (dissolvedAt now : Nat) : Bool :=
  decide (dissolvedAt + c4AllianceCreateAfterDissolveSec ≤ now)

/-- Oust/dismiss 24-hour penalty gate: active until 24 h (86400 s) have elapsed
since the oust/dismiss event. -/
def allianceOustDismissPenaltyActive (eventAt now : Nat) : Bool :=
  decide (now < eventAt + c4AllianceOustDismissPenaltySec)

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
