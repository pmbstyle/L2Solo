/-! # Chronicle 4 alliance, Olympiad, hero and Noblesse models

Alliance management: the DEC-16 final-fixed canonical C4 policy is modelled with explicit
constants and predicates — a 12-clan alliance cap including the leader (`c4AllianceParams`),
minimum clan level 5 for creation, a 10-day (864000 s) create-after-dissolution lockout
and a 24-hour (86400 s) oust/dismiss penalty — alongside the parameterized structural
formation/invite/leave/dissolve transitions (`AllianceParams`).

Goal v13 reference-perfect Olympiad, hero selection and Noblesse targets are pinned from
public C4 patch notes/data and the internal four-build reference cross-check (reference
client dialog, setting and server data):

* Olympiad (`olympiadDefaultParams`): level 76; Noblesse, third-class, main-class and
  positive-point gates; 18 initial points plus 3 weekly points at days 7/14/21/28; transfer
  divisor 3; 20:00-24:00 local window; 45 s preparation, 180 s match, 30 s pre-notice;
  22 arenas; one Hero per main class; one-month hero duration; at least 5 matches and
  1 win; exchange requires more than 40 points at 1000 Noblesse Gate Passes per point and
  is capped at 2000 points per exchange; optional limited-time Hero/stand-by bonus of
  100 points' worth of Gate Passes (default off); classless bonus 50 Gate Passes. Public
  C4 patch notes state `> 50` without a cap; the reference client dialog's `> 40` with the
  2000-point cap is the final target and the public wording is a recorded divergence.
* Hero selection/status: unique top candidate per main class (`olympiadHeroesForClass`,
  `olympiadHeroTop`), highest points then most matches, exact tie on both yields no hero;
  winner `hero_type = 1` with the hero win count incremented (`olympiadSeasonReset`); all
  rows set `previous_point = olympiad_point` and reset points, matches, match wins and
  match losses to 0; hero status lasts one month, clears at the next selection, starts on
  stand-by and activates abilities at the Monument of Heroes; Hero weapons 6611-6621 are
  PK-drop exempt. C4 has no active hero-skill grant: skill ids 395, 396, 1374, 1375 and
  1376 belong to a post-C4 extension and are excluded from the C4 model; hero numeric
  effects are the Infinity weapon passives (items 6611-6621, passive skills 3578-3598:
  +5% PvP physical attack, magical skill and physical skill damage bonus each).
* Noblesse (`noblesseDefaultParams`): subclass level 75 plus the Path to a Noblesse quest
  series, third-class transfer not required; status persists and grants are idempotent;
  skills 325, 326, 327, 1323, 1324, 1325, 1326, 1327, with Harmony of Noblesse 1326 power
  250 and Symphony of Noblesse 1327 power 400 as the final four-build values (public
  "twice/four times Elemental Assault" wording is a recorded divergence); Noblesse Tiara
  7694 and hero circlet 6842. Noblesse PvP attack is a qualitative entitlement; there is
  no flat Noblesse scalar in the reference data, and the numeric PvP anchor is the
  Infinity hero weapon passive set. Teleport entitlement structure: a Noblesse uses the
  Noblesse-only gatekeeper branch and either uses a Noblesse Gate Pass or pays the fee;
  non-Noblesse are refused; destinations are another town, a hunting ground and a Seven
  Signs dungeon; the fee/Gate-Pass price table is configurable runtime data.

Goal v15 one-pass clean-core runtime-equivalence obligations (runtime implementation, packets, visuals and
configurable price data) are tracked separately; this module is the reference target. -/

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

/-! ## Olympiad competition and hero selection (Goal v13 reference-perfect defaults) -/

/-- Olympiad parameters (level threshold, Noblesse/third-class/main-class/positive-point
gates, period point schedule, transfer divisor, hero rule, local competition window,
match timings and exchange/hero-bonus/classless reward constants). The Goal v13
reference-perfect defaults are `olympiadDefaultParams`.
Public C4 patch notes: one calendar-month cycle anchored on the first day of the month;
Noblesse + third-class transfer + main-class eligibility with positive points; 18 initial
points and 3 per week for four weeks; one Hero per main class selected on the first day of
each month from contestants with at least 5 matches and at least 1 win (ties by most
matches; exact ties on points and matches yield no hero in the reference rule);
competition window 20:00-24:00 local server time; 45 s preparation and 180 s maximum
match. Reference point transfer is `min (floor p1/3) (floor p2/3)` (public emulator
min-1/cap-10 and non-classed divisor-5 clamps recorded as divergence). Exchange requires
more than 40 points at 1000 Gate Passes per point with a 2000-point cap (public patch
notes `> 50` without a cap recorded as divergence); the limited-time Hero/stand-by bonus
is 100 points' worth of Gate Passes and the classless bonus is 50 Gate Passes. -/
structure OlympiadParams where
  minLevel : Nat
  requiresNoblesse : Bool
  requiresThirdClass : Bool
  requiresMainClass : Bool
  requirePositivePoints : Bool
  initialPoints : Nat
  weeklyPoints : Nat
  weeklyBonusCount : Nat
  winTransferDivisor : Nat
  heroCountPerClass : Nat
  heroDurationMonths : Nat
  heroMinMatches : Nat
  heroMinWins : Nat
  windowStartHourLocal : Nat
  windowEndHourLocal : Nat
  prepSeconds : Nat
  matchSeconds : Nat
  exchangeThreshold : Nat
  exchangeCapPoints : Nat
  heroStandbyBonusPoints : Nat
  classlessBonusPasses : Nat
  deriving DecidableEq, Repr

/-- Goal v13 reference-perfect Olympiad defaults. -/
def olympiadDefaultParams : OlympiadParams :=
  { minLevel := 76,
    requiresNoblesse := true,
    requiresThirdClass := true,
    requiresMainClass := true,
    requirePositivePoints := true,
    initialPoints := 18,
    weeklyPoints := 3,
    weeklyBonusCount := 4,
    winTransferDivisor := 3,
    heroCountPerClass := 1,
    heroDurationMonths := 1,
    heroMinMatches := 5,
    heroMinWins := 1,
    windowStartHourLocal := 20,
    windowEndHourLocal := 24,
    prepSeconds := 45,
    matchSeconds := 180,
    exchangeThreshold := 40,
    exchangeCapPoints := 2000,
    heroStandbyBonusPoints := 100,
    classlessBonusPasses := 50 }

/-- Goal v13 reference-perfect Olympiad calendar/data defaults. -/
def olympiadPeriodMonths : Nat := 1
def olympiadNominationDayOfMonth : Nat := 1
def olympiadPreNoticeSeconds : Nat := 30
def olympiadArenaCount : Nat := 22
/-- Exchange threshold: strictly more than 40 points under the reference client dialog
(public patch notes `> 50` recorded as public divergence). -/
def olympiadExchangeThresholdPoints : Nat := olympiadDefaultParams.exchangeThreshold
/-- Exchange cap: at most 2000 points per exchange under the reference client dialog. -/
def olympiadExchangeCapPoints : Nat := olympiadDefaultParams.exchangeCapPoints
/-- Gate Pass exchange rate: 1000 Noblesse Gate Passes per exchanged Olympiad point. -/
def olympiadGatePassesPerPoint : Nat := 1000
/-- Limited-time Hero/stand-by bonus: 100 points' worth of Gate Passes. -/
def olympiadHeroStandbyBonusPoints : Nat := olympiadDefaultParams.heroStandbyBonusPoints
/-- Classless match-win bonus: 50 Noblesse Gate Passes from the reference setting. -/
def olympiadNonClassedBonusGatePasses : Nat := olympiadDefaultParams.classlessBonusPasses

/-- One Olympiad contestant entry. `classId` is the contestant's main class (hero
selection is one Hero per main class). -/
structure OlympiadEntry where
  noblesse : Bool
  thirdClass : Bool
  mainClass : Bool
  level : Nat
  classId : Nat
  points : Nat
  matchCount : Nat
  wins : Nat
  deriving DecidableEq, Repr

/-- Olympiad eligibility: required Noblesse, third-class, main-class and positive-point
gates plus positive level at least the minimum. -/
def olympiadEligible (p : OlympiadParams) (e : OlympiadEntry) : Bool :=
  decide ((p.requiresNoblesse → e.noblesse = true) ∧
    (p.requiresThirdClass → e.thirdClass = true) ∧
    (p.requiresMainClass → e.mainClass = true) ∧
    (p.requirePositivePoints → 0 < e.points) ∧
    0 < e.level ∧ p.minLevel ≤ e.level)

/-- Weekly bonus award days: 7, 14, 21, 28 under defaults. -/
def olympiadWeeklyBonusDays (p : OlympiadParams) : List Nat :=
  (List.range p.weeklyBonusCount).map (fun i => 7 * (i + 1))

/-- Points at a period day: initial points plus one weekly bonus per completed week,
capped at `weeklyBonusCount` bonuses. -/
def olympiadPointsAtDay (p : OlympiadParams) (day : Nat) : Nat :=
  p.initialPoints + p.weeklyPoints * min (day / 7) p.weeklyBonusCount

/-- Point transfer delta for a classed match: `min (floor p1/divisor) (floor p2/divisor)`.
The winner gains the delta and the loser loses it; non-classed/emulator clamp differences
are recorded as divergences. -/
def olympiadPointTransfer (p : OlympiadParams) (p1 p2 : Nat) : Nat :=
  min (p1 / p.winTransferDivisor) (p2 / p.winTransferDivisor)

/-- Applied point transfer: winner and loser points after a completed match. -/
def olympiadApplyPointTransfer (p : OlympiadParams) (winner loser : Nat) : Nat × Nat :=
  let d := olympiadPointTransfer p winner loser
  (winner + d, loser - d)

/-- Local competition window in minutes of day: inclusive start, exclusive end. -/
def olympiadWindowOpen (p : OlympiadParams) (minuteOfDay : Nat) : Bool :=
  decide (p.windowStartHourLocal * 60 ≤ minuteOfDay ∧
    minuteOfDay < p.windowEndHourLocal * 60)

/-- Gate Pass exchange eligibility: strictly more than 40 points under the reference
defaults (public patch notes `> 50` recorded as public divergence). -/
def olympiadCanExchange (points : Nat) : Bool :=
  decide (olympiadExchangeThresholdPoints < points)

/-- Exchange cap predicate: an exchange request of at most `olympiadExchangeCapPoints`
(2000) points is within the reference cap. -/
def olympiadExchangeCapOk (points : Nat) : Bool :=
  decide (points ≤ olympiadExchangeCapPoints)

/-- Points actually exchanged from a balance: capped at 2000 points per exchange. -/
def olympiadExchangeablePoints (points : Nat) : Nat :=
  min points olympiadExchangeCapPoints

/-- Gate Passes obtained for an Olympiad point exchange (1000 per point under defaults). -/
def olympiadGatePassesFor (points : Nat) : Nat :=
  points * olympiadGatePassesPerPoint

/-- Gate Passes obtained by exchanging from a point balance: the balance is capped at
2000 exchangeable points before applying the 1000 Gate Passes per point rate. -/
def olympiadExchangeGatePasses (points : Nat) : Nat :=
  olympiadGatePassesFor (olympiadExchangeablePoints points)

/-- Hero rule parameters: one Hero per main class, one-month duration and minimum matches
and wins. -/
structure HeroParams where
  heroCountPerClass : Nat
  heroDurationMonths : Nat
  heroMinMatches : Nat
  heroMinWins : Nat
  deriving DecidableEq, Repr

def olympiadHeroParams (p : OlympiadParams) : HeroParams :=
  { heroCountPerClass := p.heroCountPerClass,
    heroDurationMonths := p.heroDurationMonths,
    heroMinMatches := p.heroMinMatches,
    heroMinWins := p.heroMinWins }

def heroDefaultParams : HeroParams := olympiadHeroParams olympiadDefaultParams

/-- Hero candidate: an eligible Olympiad entry with at least `heroMinMatches` matches and
at least `heroMinWins` wins. -/
def olympiadHeroCandidate (p : OlympiadParams) (e : OlympiadEntry) : Bool :=
  olympiadEligible p e &&
    decide (p.heroMinMatches ≤ e.matchCount ∧ p.heroMinWins ≤ e.wins)

/-- `a` strictly outranks `b` for hero selection: more points, or equal points and more
matches. -/
def heroOutranks (a b : OlympiadEntry) : Bool :=
  decide (b.points < a.points ∨ (b.points = a.points ∧ b.matchCount < a.matchCount))

/-- `x` is the unique top hero candidate of `classId`: it is a candidate of that class,
occurs once in the entry list, and outranks every other candidate of that class. Two
candidates tied on both points and match count therefore yield no unique top. -/
def olympiadHeroTop (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) (x : OlympiadEntry) : Bool :=
  (decide (x.classId = classId) && olympiadHeroCandidate p x &&
    decide (entries.countP (fun e => decide (e = x)) = 1)) &&
  entries.all (fun e =>
    !(decide (e.classId = classId) && olympiadHeroCandidate p e) ||
      decide (e = x) || heroOutranks x e)

/-- Hero selection for one main class: the unique top candidate under the reference rule,
or no hero when there is no eligible candidate or an exact tie on points and matches. -/
def olympiadHeroesForClass (p : OlympiadParams) (entries : List OlympiadEntry)
    (classId : Nat) : List OlympiadEntry :=
  match entries.find? (fun e => olympiadHeroTop p entries classId e) with
  | some e => [e]
  | none => []

/-- Reference hero flag value for a nominated Hero (`hero_type = 1`). -/
def heroTypeValue : Nat := 1

/-- Season-end row state used by hero nomination and the season reset: hero flag and hero
win count, previous and current Olympiad points, match count and match wins/losses. -/
structure OlympiadSeasonRow where
  heroType : Nat
  heroWinCount : Nat
  previousPoint : Nat
  olympiadPoint : Nat
  matchCount : Nat
  olympiadWinCount : Nat
  olympiadLoseCount : Nat
  deriving DecidableEq, Repr

/-- Season-end nomination update for one row. A nominated winner has `hero_type = 1` and
its hero win count incremented; every other row has `hero_type = 0`. Every row copies
`previous_point = olympiad_point` and then resets Olympiad points, match count, match
wins and match losses to 0. -/
def olympiadSeasonReset (isWinner : Bool) (r : OlympiadSeasonRow) : OlympiadSeasonRow :=
  { heroType := if isWinner then heroTypeValue else 0,
    heroWinCount := if isWinner then r.heroWinCount + 1 else r.heroWinCount,
    previousPoint := r.olympiadPoint,
    olympiadPoint := 0,
    matchCount := 0,
    olympiadWinCount := 0,
    olympiadLoseCount := 0 }

/-! ### Hero status and abilities

C4 has no active hero-skill grant: skill ids 395, 396, 1374, 1375 and 1376 belong to a
post-C4 extension and are excluded from the C4 model. C4 hero abilities are the exclusive
Infinity weapons (6611-6621), the hero aura, Hero Voice (10 s cooldown, chat-option toggle)
and Monument of Heroes activation; hero numeric effects are the Infinity weapon passives.
Hero lookup (`hero_type <> 0` for the hero's main class, ordered by hero win count),
hero words and hero diary/history persistence are Goal v15 one-pass clean-core runtime-equivalence data. -/

/-- Hero status: hero flag (`hero_type <> 0`), class, selection cycle, hero-weapon grant
and stand-by/ability activation state. -/
structure HeroStatus where
  isHero : Bool
  heroClassId : Nat
  heroCycle : Nat
  heroWeaponGranted : Bool
  standBy : Bool
  abilitiesActive : Bool
  deriving DecidableEq, Repr

/-- A newly awarded Hero starts on stand-by (abilities inactive) with the weapon grant
until Monument of Heroes activation. -/
def heroAwardedAtSelection (cycle classId : Nat) : HeroStatus :=
  { isHero := true, heroClassId := classId, heroCycle := cycle,
    heroWeaponGranted := true, standBy := true, abilitiesActive := false }

/-- Visiting the Monument of Heroes activates a current Hero's abilities and clears
stand-by; non-heroes are unchanged. -/
def activateHeroAtMonument (st : HeroStatus) : HeroStatus :=
  if st.isHero then { st with standBy := false, abilitiesActive := true } else st

/-- After the one-month period the hero weapon is returned/impounded, abilities stop and
the former Hero is placed on stand-by. -/
def impoundHeroWeapon (st : HeroStatus) : HeroStatus :=
  { st with heroWeaponGranted := false, abilitiesActive := false, standBy := true }

/-- Hero status clears at the next selection cycle (`nextSelectionCycle ≤ cycle`) and
enters stand-by; before it the status is unchanged. Hero duration is one calendar month. -/
def heroStatusAtSelection (cycle nextSelectionCycle : Nat) (st : HeroStatus) : HeroStatus :=
  if nextSelectionCycle ≤ cycle then
    { isHero := false, heroClassId := 0, heroCycle := cycle,
      heroWeaponGranted := false, standBy := true, abilitiesActive := false }
  else st

/-- Limited-time Hero/stand-by Gate Pass promotion: off by default (the 100-point bonus is
an event promotion, not a permanent baseline). -/
def olympiadHeroStandbyBonusDefaultEnabled : Bool := false

/-- Hero/stand-by bonus eligibility: a current Hero (`hero_type <> 0`) or a character on
hero stand-by. -/
def olympiadHeroStandbyBonusEligible (isHero standBy : Bool) : Bool :=
  decide (isHero = true ∨ standBy = true)

/-- Whether the limited-time Hero/stand-by bonus applies for a promotion activation flag. -/
def olympiadHeroStandbyBonusActive (promotionEnabled isHero standBy : Bool) : Bool :=
  promotionEnabled && olympiadHeroStandbyBonusEligible isHero standBy

/-- Gate Passes added by the limited-time Hero/stand-by bonus: 100 points at 1000 passes
per point when active, otherwise 0. -/
def olympiadHeroStandbyBonusGatePasses (promotionEnabled isHero standBy : Bool) : Nat :=
  if olympiadHeroStandbyBonusActive promotionEnabled isHero standBy then
    olympiadHeroStandbyBonusPoints * olympiadGatePassesPerPoint
  else 0

/-- Hero/stand-by eligibility on a `HeroStatus` value: current Hero or stand-by. -/
def heroStatusStandbyBonusEligible (st : HeroStatus) : Bool :=
  olympiadHeroStandbyBonusEligible st.isHero st.standBy

/-- Hero exclusive weapon item ids 6611..6621 (11 Infinity weapons; reference data calls
them hero weapons, not jewelry). The item data marks them trade/drop/destruct/enchant 0
and hero 1; they are PK-drop exempt by id, and their passive skills 3578-3598 carry the
numeric PvP anchor (+5% PvP physical attack, magical skill and physical skill damage bonus
each). -/
def heroWeaponIds : List Nat := (List.range 11).map (fun i => 6611 + i)
def heroWeaponExemptFromPkDrop (itemId : Nat) : Bool :=
  decide (itemId ∈ heroWeaponIds)

/-- Hero-only circlet item id. -/
def heroCircletId : Nat := 6842

/-! ## Noblesse grant and status -/

/-- Noblesse policy parameters. The Goal v13 reference-perfect grant gate is subclass
level 75 plus completing the Path to a Noblesse quest series (`noblesseDefaultParams`);
the third-class-transfer requirement is disabled by default and remains parameterized. -/
structure NoblesseParams where
  minLevel : Nat
  requiresPathToNoblesse : Bool
  requiresThirdClass : Bool
  deriving DecidableEq, Repr

/-- Goal v13 reference-perfect Noblesse grant defaults: subclass level 75, Path to a
Noblesse quest series required, third-class transfer not required. -/
def noblesseDefaultParams : NoblesseParams :=
  { minLevel := 75, requiresPathToNoblesse := true, requiresThirdClass := false }

/-- Reference Noblesse skill ids: Strider Siege Assault 325, Build Advanced HQ 326,
Wyvern Aegis 327, Blessing 1323, Summon CP Potion 1324, Fortune 1325, Harmony of Noblesse
1326 and Symphony of Noblesse 1327. The final four-build power values are Harmony 1326 =
250 and Symphony 1327 = 400 (Elemental Assault 1292-1294 uses 500); public
"twice/four times Elemental Assault" wording is a recorded public divergence. -/
def noblesseSkillIds : List Nat := [325, 326, 327, 1323, 1324, 1325, 1326, 1327]

/-- Noblesse eligibility: subclass level at least `minLevel`, plus the configured Path
to a Noblesse quest and third-class requirements. -/
def noblesseEligible (p : NoblesseParams) (subclassLevel : Nat) (thirdClass : Bool)
    (pathQuestDone : Bool) : Bool :=
  decide (p.minLevel ≤ subclassLevel ∧
    (p.requiresPathToNoblesse → pathQuestDone = true) ∧
    (p.requiresThirdClass → thirdClass = true))

/-- Grant Noblesse: an existing Noblesse status persists; otherwise eligibility grants it. -/
def grantNoblesse (p : NoblesseParams) (status : Bool) (subclassLevel : Nat)
    (thirdClass : Bool) (pathQuestDone : Bool) : Bool :=
  status || noblesseEligible p subclassLevel thirdClass pathQuestDone

/-- Qualitative Noblesse entitlements. Noblesse PvP attack is an entitlement predicate;
the reference data contains no flat Noblesse PvP scalar and the numeric PvP anchor is the
Infinity hero weapon passive set (+5% physical attack, magical skill and physical skill
damage bonus each, items 6611-6621). -/
inductive NoblesseEntitlement where
  | gatekeeperTeleport
  | selfTitle
  | monumentRecording
  | pvpAttackBonus
  deriving DecidableEq, Repr

/-- A Noblesse status confers every qualitative entitlement. -/
def noblesseEntitled (status : Bool) (_entitlement : NoblesseEntitlement) : Bool :=
  status

/-! ### Noblesse teleport entitlement structure

The reference client dialog defines the gate: a gatekeeper offers the Noblesse-only
teleport branch; non-Noblesse get "Only a Noblesse can use the Noblesse
Only Teleport"; a Noblesse chooses "Use the Noblesse Gate Pass" or "Do Not Use the
Noblesse Gate Pass"; destinations are another town, a hunting ground and a Seven Signs
dungeon; without a Gate Pass the player must pay a fee. `noblesseEntitled status
.gatekeeperTeleport` captures the Noblesse status and menu-branch entitlement; the exact
fee/Gate-Pass price table is configurable Goal v15 one-pass clean-core runtime-equivalence price data. -/

/-- Noblesse title and skills apply to both the main class and subclasses. -/
def noblesseAppliesToClasses (status isMainClass isSubclass : Bool) : Bool :=
  status && (isMainClass || isSubclass)

/-- Noblesse Tiara item id. -/
def noblesseTiaraId : Nat := 7694

end C4Spec.Social
