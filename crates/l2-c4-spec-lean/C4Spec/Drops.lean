import C4Spec.Rewards
import C4Spec.Rates
import C4Spec.Rounding
import C4Spec.Rng
import C4Spec.Items

/-! # Chronicle 4 drop, spoil and Deep Blue specification

Clean-room exact-rational/integer model of the deterministic parts of the C4
drop and spoil pipeline (pre-cutover `ProgressionRates.js`):

* Deep Blue: a level gap of at least 9 activates a 9% per extra level penalty
  `(gap - 8) * 9` and a chance multiplier `max(0, (100 - penalty) / 100) / 3`
  with a `0.0001%` (`1 / 10000`) minimum chance; the highest positive level
  across the killer and every recorded attacker drives the gap;
* Adena normalization: when Deep Blue is active on an Adena (item 57) group,
  the rate is divided by the drop rate (`RateDropItems`, or 0 when that rate
  is 0) so a shared preset rate cannot cancel the retail penalty;
* group landing chance clamp `min(100, max(minimumChance, overall * rate))`;
* spoil: each item row is independent; its chance is rounded half-up to four
  decimals in 1e-4% units with the `0.0001%` floor, then split into guaranteed
  100% rolls and a fractional remainder.

The runtime computes f64 rates/chances and consumes RNG draws for hit, content
selection and amounts; those parts are tested-only through oracle vectors. A
negative JS level gap is represented as a saturated 0 gap here, which yields
the same inactive rule, penalty and multiplier. -/

namespace C4Spec.Drops

open C4Spec.Rewards

/-- `DEEP_BLUE_LEVEL_GAP`: first level gap that activates Deep Blue. -/
def deepBlueLevelGap : Nat := 9

/-- `DEEP_BLUE_PENALTY_PER_LEVEL`: penalty percentage points per extra level. -/
def deepBluePenaltyPerLevel : Nat := 9

/-- `DEEP_BLUE_CHANCE_DIVISOR`: C4 divisor applied after the penalty. -/
def deepBlueChanceDivisor : Nat := 3

/-- `MIN_DEEP_BLUE_CHANCE`: `0.0001%` = one 1e-4% unit (`L2DropData.MAX_CHANCE`
1,000,000 post-rounding floor). -/
def minDeepBlueChance : Rat := 1 / 10000

/-- JS `deepBlueRule` `highestLevel`: maximum over the killer and all recorded
attacker levels (the runtime feeds positive finite levels only). -/
def highestAttackerLevel (levels : List Nat) : Nat := levels.foldr max 0

/-- Level gap used by the rule. JS `deepBlueLevelGap` returns a negative gap
when the attacker is below the NPC; saturating at 0 keeps the same inactive
decision and penalty. -/
def deepBlueLevelGapOf (npcLevel highestLevel : Nat) : Nat :=
  if npcLevel = 0 then 0 else highestLevel - npcLevel

/-- `gap >= 9` (and a positive NPC level) activates the penalty. -/
def deepBlueActiveOn (npcLevel highestLevel : Nat) : Bool :=
  decide (deepBlueLevelGap ≤ deepBlueLevelGapOf npcLevel highestLevel)

/-- Penalty percent: `0` when inactive, otherwise `(gap - 8) * 9`. -/
def deepBluePenaltyPercent (npcLevel highestLevel : Nat) : Nat :=
  if deepBlueActiveOn npcLevel highestLevel then
    (deepBlueLevelGapOf npcLevel highestLevel - (deepBlueLevelGap - 1)) *
      deepBluePenaltyPerLevel
  else 0

/-- Chance multiplier: `1` when inactive, otherwise
`max(0, (100 - penalty) / 100) / 3`. For a natural penalty the JS clamp is
the saturating subtraction `100 - penalty`, and dividing by 100 then by 3 is
the same rational as dividing by 300. -/
def deepBlueChanceMultiplier (npcLevel highestLevel : Nat) : Rat :=
  if deepBlueActiveOn npcLevel highestLevel then
    (((100 - deepBluePenaltyPercent npcLevel highestLevel : Nat) : Rat) / 300)
  else 1

/-- Minimum group chance: `0.0001%` while Deep Blue is active, otherwise 0. -/
def deepBlueMinimumChanceOn (npcLevel highestLevel : Nat) : Rat :=
  if deepBlueActiveOn npcLevel highestLevel then minDeepBlueChance else 0

/-- One evaluated `ProgressionRates.deepBlueRule` outcome. -/
structure DeepBlueRule where
  active : Bool
  highestLevel : Nat
  levelGap : Nat
  penaltyPercent : Nat
  chanceMultiplier : Rat
  minimumChance : Rat
  deriving Repr, DecidableEq

/-- `ProgressionRates.deepBlueRule({ npcLevel, killerLevel, attackerLevels })`:
the highest positive level across the killer and every attacker drives the
level gap, penalty percent, chance multiplier and minimum chance. -/
def deepBlueRule (npcLevel : Nat) (attackerLevels : List Nat) : DeepBlueRule :=
  let highest := highestAttackerLevel attackerLevels
  { active := deepBlueActiveOn npcLevel highest,
    highestLevel := highest,
    levelGap := deepBlueLevelGapOf npcLevel highest,
    penaltyPercent := deepBluePenaltyPercent npcLevel highest,
    chanceMultiplier := deepBlueChanceMultiplier npcLevel highest,
    minimumChance := deepBlueMinimumChanceOn npcLevel highest }

/-- Rate used by one reward group after Deep Blue. Inactive rules leave the
categorized rate untouched. An active Adena (item 57) group multiplies by the
chance multiplier and divides by the drop rate (or becomes 0 when the drop
rate is 0); other groups only multiply by the chance multiplier. -/
def deepBlueRate (baseRate dropRate : Rat) (hasAdena : Bool)
    (rule : DeepBlueRule) : Rat :=
  if rule.active then
    if hasAdena then
      if 0 < dropRate then baseRate * rule.chanceMultiplier / dropRate else 0
    else
      baseRate * rule.chanceMultiplier
  else baseRate

/-- Landing chance in percent after the minimum-chance floor and the 100 cap
(overall and rate are non-negative; the runtime `max(0, overall)` guard is
tested-only). -/
def groupChance (overall rate minimumChance : Rat) : Rat :=
  min 100 (max minimumChance (overall * rate))

/-- Pre-round spoil chance in 1e-4% units from exact rational percent inputs
`baseChance = overall * itemChance / 100`. JS `spoilItemPlan`: when either
`baseRate` or `baseChance` is non-positive the row is 0, otherwise
`max(MIN_DEEP_BLUE_CHANCE, round(baseChance * rate * 10000) / 10000)` which is
`max 1 (roundHalfUp(baseChance * rate * 10000))` units. -/
def spoilChanceUnits (baseRate baseChance rate : Rat) : Nat :=
  if 0 < baseRate ∧ 0 < baseChance then
    max 1 (roundHalfUpClamped (baseChance * rate * 10000))
  else 0

/-- Spoil row chance in percent after 4-decimal round-half-up and the floor. -/
def spoilScaledChance (baseRate baseChance rate : Rat) : Rat :=
  (spoilChanceUnits baseRate baseChance rate : Nat) / 10000

/-- Guaranteed 100% spoil rolls: `floor(scaledChance / 100)`. -/
def spoilGuaranteed (scaledUnits : Nat) : Nat := scaledUnits / 1_000_000

/-- Fractional remainder in 1e-4% units (`0 .. 999999`). -/
def spoilRemainderUnits (scaledUnits : Nat) : Nat := scaledUnits % 1_000_000

/-- Fractional remainder in percent (`0 .. 99.9999`). -/
def spoilRemainderPercent (scaledUnits : Nat) : Rat :=
  (spoilRemainderUnits scaledUnits : Nat) / 10000

/-- Effective minimum per draw: `max(1, floor(item.min || 1))`. -/
def spoilMinAmount (itemMin : Nat) : Nat := max 1 itemMin

/-- Effective maximum per draw: `max(min, floor(item.max || min))`. -/
def spoilMaxAmount (itemMin itemMax : Nat) : Nat :=
  max (spoilMinAmount itemMin) itemMax

/-- Deterministic lower yield bound of one spoil row: guaranteed draws only
contribute when at least one 100% roll is guaranteed. RNG draws are tested-only. -/
def spoilYieldMin (itemMin scaledUnits : Nat) : Nat :=
  if 0 < spoilGuaranteed scaledUnits then
    spoilMinAmount itemMin * spoilGuaranteed scaledUnits
  else 0

/-- Deterministic upper yield bound of one spoil row: guaranteed combined
range plus one base draw when a fractional remainder exists. -/
def spoilYieldMax (itemMin itemMax scaledUnits : Nat) : Nat :=
  (spoilGuaranteed scaledUnits +
      (if 0 < spoilRemainderUnits scaledUnits then 1 else 0)) *
    spoilMaxAmount itemMin itemMax


/-! ## Drop group classification, roll, selection, amount and scatter

The second half of this module models the D2 drop-pipeline rules that the
first half left to oracle vectors:

* `groupRate` classifies a group to the epic-drop / Adena / spoil / drop rate
  (epic before Adena for drops, epic ignored for spoils);
* `rewardGroupRoll` applies the Deep Blue-adjusted group rate, the
  `[minimumChance, 100]` chance clamp and the inclusive `u * 100 <= chance`
  roll, returning chance, amount multiplier and base item rate;
* `selectDropItem` builds the `min(100, baseChance * itemRate)` weights, skips
  zero weights, consumes no draw when the total is non-positive, and selects
  the first cumulative partition strictly greater than `u * total` with the
  last positive-weight row as fallback;
* `dropAmountPlan` / `rollDropAmount` split the scaled chance into guaranteed
  repeats and a remainder draw, then draw each repeat's `[min, max]` amount
  and return `max(1, amount)`;
* `scatterDraws` models the native angle-then-radius and JS radius-then-angle
  draw orders (the same two independent uniform draws in swapped positions),
  `scatterOffset` bounds integer-rounded circle offsets to `|dx|,|dy| <= 50`
  given the abstract circle projection `|cos*radius|,|sin*radius| <= 50`, and
  `dropInstances` / `rollsRewards` model the stackable instance split and the
  attackable/fresh-corpse reward guard;
* the karma PK-death branch (`pkDeathDropAllowed`, `pkDropEligible`,
  `rollPkDropPlan`) and the deferred C4 non-karma NPC-killer branch
  (`deathDropBranch`, `rollNpcKillDrop`) are modeled as exact guards plus
  abstract-draw roll plans.

RNG streams and f64 rate/trigonometry arithmetic are implemented by the runtime
and pinned by `oracle-vectors/drops-roll.json`, `drop-instances.json`,
`pk-item-drop.json` and `npc-death-drop.json`; no floating-point bit-exactness
is claimed here. -/

open C4Spec.Rates C4Spec.Rounding C4Spec.Rng C4Spec.Items

/-- Group kind: normal drop or spoil. -/
inductive DropKind where
  | drop
  | spoil
  deriving Repr, DecidableEq

/-- Rate-relevant group shape: epic flag and whether any row is Adena (57). -/
structure DropGroupShape where
  epic : Bool := false
  hasAdena : Bool := false
  deriving Repr, DecidableEq

/-- `ProgressionRates.groupRate`: epic jewelry drops use the independent epic
rate (before Adena); otherwise an Adena group uses the Adena rate; otherwise
spoil groups use the spoil rate and drop groups the drop rate. Epic is ignored
for spoil groups. -/
def groupRate (kind : DropKind) (group : DropGroupShape) (profile : RateProfile) : Rat :=
  if kind = .drop ∧ group.epic then profile.epicDrop
  else if group.hasAdena then profile.adena
  else if kind = .spoil then profile.spoil
  else profile.drop

/-- Whether a list of item self ids contains Adena (item 57). -/
def hasAdenaId (ids : List Nat) : Bool := ids.any (fun id => id = 57)

/-- One item row of a drop group. `chance` absent is `Number(item.chance) || 0`
= 0; `minRaw`/`maxRaw` are floored by `dropItemMin`/`dropItemMax`. -/
structure DropItem where
  selfId : Nat := 0
  chance : Option Rat := none
  minRaw : Rat := 0
  maxRaw : Rat := 0
  deriving Repr, DecidableEq

/-- One drop group with its aggregate chance, epic flag and item rows. -/
structure DropGroup where
  overall : Rat := 0
  epic : Bool := false
  items : List DropItem := []
  deriving Repr, DecidableEq

/-- The rate-classification shape of a concrete group. -/
def DropGroup.shape (group : DropGroup) : DropGroupShape :=
  { epic := group.epic, hasAdena := hasAdenaId (group.items.map DropItem.selfId) }

/-- `groupRate` applied to a concrete group's rate-classification shape. -/
def groupRateOf (kind : DropKind) (group : DropGroup) (profile : RateProfile) : Rat :=
  groupRate kind group.shape profile

-- Group classification theorems.

theorem groupRate_drop_epic (group : DropGroupShape) (profile : RateProfile)
    (he : group.epic = true) :
    groupRate .drop group profile = profile.epicDrop := by
  simp [groupRate, he]

theorem groupRate_drop_epic_adena (profile : RateProfile) :
    groupRate .drop { epic := true, hasAdena := true } profile = profile.epicDrop := by
  simp [groupRate]

theorem groupRate_drop_adena (group : DropGroupShape) (profile : RateProfile)
    (he : group.epic = false) (ha : group.hasAdena = true) :
    groupRate .drop group profile = profile.adena := by
  simp [groupRate, he, ha]

theorem groupRate_drop_plain (group : DropGroupShape) (profile : RateProfile)
    (he : group.epic = false) (ha : group.hasAdena = false) :
    groupRate .drop group profile = profile.drop := by
  simp [groupRate, he, ha]

theorem groupRate_spoil_plain (group : DropGroupShape) (profile : RateProfile)
    (ha : group.hasAdena = false) :
    groupRate .spoil group profile = profile.spoil := by
  simp [groupRate, ha]

theorem groupRate_spoil_adena (group : DropGroupShape) (profile : RateProfile)
    (ha : group.hasAdena = true) :
    groupRate .spoil group profile = profile.adena := by
  simp [groupRate, ha]

theorem groupRate_spoil_epic_ignored (profile : RateProfile) :
    groupRate .spoil { epic := true, hasAdena := false } profile = profile.spoil := by
  simp [groupRate]

-- Non-negative rate fallback and group chance helpers.

/-- `nonNegOr(value, fallback)`: finite non-negative values pass through;
negative values fall back (the runtime also rejects NaN/Infinity, which the
exact-rational domain does not contain). -/
def nonNegOr (value fallback : Rat) : Rat := if 0 ≤ value then value else fallback

/-- Base item chance `overall * chance / 100` with missing/negative values as 0. -/
def itemBaseChance (overall : Rat) (chance : Option Rat) : Rat :=
  max 0 overall * (match chance with | none => 0 | some c => max 0 c) / 100

/-- Deep Blue-adjusted group rate: multiply by the Deep Blue chance multiplier
when active; an Adena group additionally divides by the drop rate (0 when the
drop rate is 0) so a shared preset cannot cancel the retail penalty. -/
def adjustedGroupRate (kind : DropKind) (group : DropGroup) (profile : RateProfile)
    (rule : DeepBlueRule) : Rat :=
  let baseRate := groupRate kind group.shape profile
  if rule.active then
    let rate := baseRate * rule.chanceMultiplier
    if group.shape.hasAdena then
      if 0 < profile.drop then rate / profile.drop else 0
    else rate
  else baseRate

/-- Amount multiplier `max(1, max(0, overall) * rate / 100)`. -/
def amountMultiplier (overall rate : Rat) : Rat := max 1 (max 0 overall * rate / 100)

/-- One evaluated `rewardGroupRoll` outcome. -/
structure GroupRollOutcome where
  hit : Bool
  chance : Rat
  amountMultiplier : Rat
  itemRate : Rat
  rule : DeepBlueRule
  deriving Repr, DecidableEq

/-- `ProgressionRates.rewardGroupRoll`: Deep Blue-adjusted chance, clamped landing
chance, inclusive `u * 100 <= chance` roll, `amountMultiplier` and base item rate.
The amount rate is the base group rate for active Deep Blue drop groups and the
adjusted rate otherwise. -/
def rewardGroupRoll (kind : DropKind) (group : DropGroup) (profile : RateProfile)
    (npcLevel killerLevel : Nat) (attackerLevels : List Nat) (u : Rat) :
    GroupRollOutcome :=
  let rule := deepBlueRule npcLevel (killerLevel :: attackerLevels)
  let baseRate := groupRate kind group.shape profile
  let rate := adjustedGroupRate kind group profile rule
  let chance := groupChance group.overall rate rule.minimumChance
  let hit := decide (0 < chance) && decide (u * 100 ≤ chance)
  let amountRate := if rule.active ∧ kind = .drop then baseRate else rate
  { hit := hit,
    chance := chance,
    amountMultiplier := amountMultiplier group.overall amountRate,
    itemRate := baseRate,
    rule := rule }

-- Weighted item selection.

/-- Selection weight: `min(100, baseChance * nonNegOr(itemRate, 1))`. -/
def selectionWeight (overall : Rat) (chance : Option Rat) (itemRate : Rat) : Rat :=
  min 100 (itemBaseChance overall chance * nonNegOr itemRate 1)

/-- Per-row weights in original group order. -/
def groupWeights (group : DropGroup) (itemRate : Rat) : List Rat :=
  group.items.map (fun item => selectionWeight group.overall item.chance itemRate)

/-- `(index, weight)` pairs in original group order. -/
def weightedPairsAux (overall itemRate : Rat) : List DropItem → Nat → List (Nat × Rat)
  | [], _ => []
  | item :: rest, i =>
      (i, selectionWeight overall item.chance itemRate) :: weightedPairsAux overall itemRate rest (i + 1)

def weightedPairs (group : DropGroup) (itemRate : Rat) : List (Nat × Rat) :=
  weightedPairsAux group.overall itemRate group.items 0

/-- One `selectDropItem` outcome: selected group index (if any), weights, total
and the number of selection RNG draws consumed. -/
structure SelectionResult where
  selectedIndex : Option Nat
  weights : List Rat
  total : Rat
  rngDraws : Nat
  deriving Repr, DecidableEq

/-- `ProgressionRates.selectDropItem`: filter zero weights, consume no draw when
the total weight is non-positive, otherwise roll `u * total` and pick the first
cumulative partition strictly greater than the roll (last positive row as
fallback through `Rng.weightedPick`). -/
def selectDropItem (group : DropGroup) (itemRate : Rat) (u : Rat) : SelectionResult :=
  let pairs := weightedPairs group itemRate
  let total := (pairs.map Prod.snd).sum
  if 0 < total then
    { selectedIndex := weightedPick pairs (u * total),
      weights := groupWeights group itemRate, total := total, rngDraws := 1 }
  else
    { selectedIndex := none, weights := groupWeights group itemRate, total := total,
      rngDraws := 0 }

-- Drop amount roll.

/-- Non-negative floor of a raw item amount (`Math.max(0, Math.floor(raw || 0))`). -/
def dropAmountFloor (raw : Rat) : Nat := (max 0 (jsFloor raw)).toNat

/-- Effective draw minimum: `max(0, floor(item.min || 0))`. -/
def dropItemMin (rawMin : Rat) : Nat := dropAmountFloor rawMin

/-- Effective draw maximum: `max(min, floor(item.max || min))`. -/
def dropItemMax (rawMin rawMax : Rat) : Nat := max (dropItemMin rawMin) (dropAmountFloor rawMax)

/-- `dropAmountPlan`: scaled chance `max(100, baseChance * rate)`, guaranteed
repeats `floor(scaled / 100)`, remainder `scaled - guaranteed * 100`. -/
structure DropAmountPlan where
  min : Nat
  max : Nat
  guaranteed : Nat
  remainder : Rat
  deriving Repr, DecidableEq

def dropAmountPlan (overall : Rat) (chance : Option Rat) (itemRate : Rat)
    (rawMin rawMax : Rat) : DropAmountPlan :=
  let lo := dropItemMin rawMin
  let hi := dropItemMax rawMin rawMax
  let scaled := max 100 (itemBaseChance overall chance * nonNegOr itemRate 1)
  let guaranteed := (max 0 (jsFloor (scaled / 100))).toNat
  { min := lo, max := hi, guaranteed := guaranteed,
    remainder := scaled - (guaranteed : Rat) * 100 }

/-- Repeats for a plan: guaranteed repeats plus one when the remainder roll
`u * 100 < remainder` hits. -/
def dropRepeats (plan : DropAmountPlan) (remainderRoll : Rat) : Nat :=
  plan.guaranteed + (if remainderRoll * 100 < plan.remainder then 1 else 0)

/-- One range draw `min + floor(u * (max - min + 1))` for `min <= max`. -/
def rangeDraw (lo hi : Nat) (u : Rat) : Nat :=
  lo + (max 0 (jsFloor (u * ((hi - lo + 1 : Nat) : Rat)))).toNat

/-- Sum of the per-repeat amounts; `min == max` repeats add `min` without a
range draw. -/
def dropAmountBase (plan : DropAmountPlan) (remainderRoll : Rat)
    (repeatRoll : Nat → Rat) : Nat :=
  ((List.range (dropRepeats plan remainderRoll)).map
    (fun i =>
      if plan.min = plan.max then plan.min
      else rangeDraw plan.min plan.max (repeatRoll i))).sum

/-- `rollDropAmount` amount: `max(1, sum)` (at least one item even for min = max = 0). -/
def rollDropAmount (plan : DropAmountPlan) (remainderRoll : Rat)
    (repeatRoll : Nat → Rat) : Nat :=
  max 1 (dropAmountBase plan remainderRoll repeatRoll)

/-- RNG draws consumed: one always-consumed remainder draw plus one range draw
per repeat when `min != max`. -/
def dropAmountDraws (plan : DropAmountPlan) (remainderRoll : Rat) : Nat :=
  1 + (if plan.min = plan.max then 0 else dropRepeats plan remainderRoll)

/-- First draw of a vector RNG list (`0` when absent, matching the JS fallback). -/
def listHeadD0 : List Rat → Rat
  | [] => 0
  | r :: _ => r

/-- `i`-th draw of a vector RNG list (`0` when absent). -/
def listNthD0 (rngs : List Rat) (i : Nat) : Rat :=
  match rngs.drop i with
  | [] => 0
  | r :: _ => r

/-- List-based convenience wrapper matching the vector `rngs` input: `rngs[0]` is
the remainder draw and `rngs[i+1]` the i-th range draw. -/
def rollDropAmountWith (plan : DropAmountPlan) (rngs : List Rat) : Nat × Nat :=
  let remainderRoll := listHeadD0 rngs
  let repeatRoll := fun i => listNthD0 rngs (i + 1)
  (rollDropAmount plan remainderRoll repeatRoll, dropAmountDraws plan remainderRoll)

-- Scatter, instance split and reward-roll guards.

/-- Native scatter draws angle then radius; the JS reference draws radius then angle. -/
inductive ScatterOrder where
  | nativeAngleRadius
  | jsRadiusAngle
  deriving Repr, DecidableEq

/-- The `(angle, radius)` uniform draws consumed by one scatter call. -/
def scatterDraws (order : ScatterOrder) (u1 u2 : Rat) : Rat × Rat :=
  match order with
  | .nativeAngleRadius => (u1, u2)
  | .jsRadiusAngle => (u2, u1)

/-- Integer-rounded scatter offsets around the corpse (radius <= 50). -/
structure ScatterOffset where
  dx : Int
  dy : Int
  deriving Repr, DecidableEq

/-- Round a circle projection to integer offsets (f64 `Math.round`). -/
def scatterOffset (cosRadius sinRadius : Rat) : ScatterOffset :=
  { dx := jsRound cosRadius, dy := jsRound sinRadius }

/-- Both rounded offsets lie in `[-50, 50]` and the squared distance is at most 5000. -/
def scatterWithinBounds (s : ScatterOffset) : Prop :=
  -(50 : Int) ≤ s.dx ∧ s.dx ≤ 50 ∧ -(50 : Int) ≤ s.dy ∧ s.dy ≤ 50 ∧
    s.dx * s.dx + s.dy * s.dy ≤ 5000

/-- Stackable rewards spawn one ground stack of the full amount; non-stackable
rewards spawn `amount` stacks of 1. -/
def dropInstances (stackable : Bool) (amount : Nat) : Nat :=
  if stackable then 1 else amount

def dropInstanceAmount (stackable : Bool) (amount : Nat) : Nat :=
  if stackable then amount else 1

/-- Reward-roll guard: only attackable NPCs roll, and a corpse rolls once. The
killer's liveness is not a condition (a dead killer still receives ground drops). -/
def rollsRewards (attackable alreadyRolled _killerAlive : Bool) : Bool :=
  attackable && !alreadyRolled

-- Karma PK-death item drop (`death.karma_item_drop`).

/-- Death-context guards for the karma PK-drop branch. -/
structure PkDeathDropGuards where
  siegeOrArena : Bool := false
  pvpZoneWithPlayableKiller : Bool := false
  clanWarEitherDirection : Bool := false
  deriving Repr, DecidableEq

/-- `PkDropPolicy.MIN_PK`: minimum PK count before a death can drop items. -/
def pkDropMinPk : Int := 5

/-- `PkDropPolicy.DROP_CHANCE`: default `KarmaRateDrop` roll (70%). -/
def pkDropDefaultChance : Rat := 7 / 10

/-- `PkDropPolicy.MAX_DROPS`: maximum items dropped by one death. -/
def pkDropMaxDrops : Nat := 10

/-- C4 item ids excluded from PK drops (Adena, 5575). -/
def pkDropExcludedIds : List Nat := [57, 5575]

/-- C4 starter item ids excluded from PK drops (`PkDropPolicy` starter set). -/
def pkDropStarterIds : List Nat := [10, 6, 425, 461, 1146, 1147, 2368, 2369, 2370]

/-- `PkDropPolicy.enabled`: `karma > 0` and at least 5 PKs. -/
def pkDropEnabled (karma pk : Int) : Bool := decide (0 < karma) && decide (5 ≤ pk)

/-- `PkDropPolicy.enabled` combined with the death-context exemptions: an active
siege/arena or PvP-zone-with-playable-killer skips the drop; an either-direction
clan war only skips the non-karma branch (the karma branch still rolls). -/
def pkDeathDropAllowed (karma pk : Int) (guards : PkDeathDropGuards) : Bool :=
  if guards.siegeOrArena || guards.pvpZoneWithPlayableKiller then false
  else if guards.clanWarEitherDirection && decide (karma ≤ 0) then false
  else pkDropEnabled karma pk

/-- `PkDropPolicy.dropChance`: a configured chance in `[0, 1]` wins; anything
else (including absent) falls back to 70%. -/
def pkDropConfiguredChance (configured : Option Rat) : Rat :=
  match configured with
  | some c => if 0 ≤ c ∧ c ≤ 1 then c else pkDropDefaultChance
  | none => pkDropDefaultChance

/-- `PkDropPolicy.chance`: bag items 50%, worn weapon 10%, other worn gear 40%. -/
def pkDropItemChance (equipped isWeapon : Bool) : Rat :=
  if !equipped then 1 / 2 else if isWeapon then 1 / 10 else 2 / 5

/-- Item kind categories that are excluded from PK drops. -/
inductive PkDropItemKind where
  | normal
  | quest
  | shadow
  | hero
  deriving Repr, DecidableEq

def pkDropKindExcluded : PkDropItemKind → Bool
  | .normal => false
  | _ => true

/-- Inventory item metadata checked by `PkDropPolicy.eligible`. -/
structure PkDropItem where
  selfId : Nat := 0
  kind : PkDropItemKind := .normal
  amount : Nat := 0
  isQuest : Bool := false
  isShadow : Bool := false
  isHero : Bool := false
  isStarter : Bool := false
  isNewbie : Bool := false
  droppable : Bool := true
  petLocked : Bool := false
  deriving Repr, DecidableEq

/-- `PkDropPolicy.eligible`: positive id and amount, not Adena/5575/starter/hero
jewelry/beginner shot, not quest/shadow/hero kind or flag, not starter/newbie,
droppable and not pet-locked. -/
def pkDropEligible (item : PkDropItem) : Bool :=
  decide (item.selfId ≠ 0)
  && !(decide (item.selfId = 57) || decide (item.selfId = 5575))
  && !(pkDropStarterIds.contains item.selfId)
  && !isBeginnerShot item.selfId
  && !(decide (6611 ≤ item.selfId ∧ item.selfId ≤ 6621))
  && !pkDropKindExcluded item.kind
  && !item.isQuest && !item.isShadow && !item.isHero && !item.isStarter && !item.isNewbie
  && item.droppable && !item.petLocked && decide (0 < item.amount)

/-- One eligible PK-drop candidate: its worn state determines the chance class. -/
structure PkDropCandidate where
  equipped : Bool := false
  isWeapon : Bool := false
  deriving Repr, DecidableEq

/-- Candidate loop: each eligible candidate consumes one draw and drops when
`u < chance`; stop before drawing once `MAX_DROPS` items have dropped. -/
def pkDropAux (candidates : List PkDropCandidate) (index : Nat) (draws : List Rat)
    (picks : List Nat) (used : Nat) : List Nat × Nat :=
  match candidates with
  | [] => (picks.reverse, used)
  | c :: rest =>
      if pkDropMaxDrops ≤ picks.length then (picks.reverse, used)
      else
        let u := draws.headD 0
        let chance := pkDropItemChance c.equipped c.isWeapon
        let picks' := if decide (u < chance) then index :: picks else picks
        pkDropAux rest (index + 1) draws.tail picks' (used + 1)

/-- `PkDropPolicy.rollPlan`: an empty inventory consumes no draw; otherwise the
first draw decides whether anything drops (`u < dropChance`, strict), then
candidates roll in inventory order until `MAX_DROPS`. Returns picked candidate
indexes and the number of draws consumed. -/
def rollPkDropPlan (candidates : List PkDropCandidate) (dropChance : Rat)
    (draws : List Rat) : List Nat × Nat :=
  if candidates.isEmpty then ([], 0)
  else if decide (draws.headD 0 < dropChance) then
    pkDropAux candidates 0 draws.tail [] 1
  else ([], 1)

-- Deferred C4 non-karma NPC-killer item drop (`death.npc_kill_item_drop`).

/-- Raw damage killer kind used by `onDieDropItem`. -/
inductive KillerKind where
  | none
  | player
  | npc
  deriving Repr, DecidableEq

/-- Which `L2PcInstance.onDieDropItem` branch handles a death. -/
inductive DeathDropBranch where
  | none
  | karma
  | npcNonKarma
  deriving Repr, DecidableEq

/-- Guards of the Lisvus non-karma NPC-killer drop branch. -/
structure NpcDropGuards where
  gm : Bool := false
  mutualClanWar : Bool := false
  pvpZonePlayableKiller : Bool := false
  festival : Bool := false
  luckyVsRaid : Bool := false
  deriving Repr, DecidableEq

/-- C4 `PlayerRateDrop` default (5%). -/
def npcDropRatePct : Rat := 5

/-- C4 `PlayerDropLimit` default (3 items). -/
def npcDropLimit : Nat := 3

/-- C4 `PlayerRateDropItem` / `PlayerRateDropEquip` / `PlayerRateDropEquipWeapon`
defaults as item-drop percentages: unequipped 70, other equipped 25, weapon 5. -/
def npcDropItemChancePct (equipped isWeapon : Bool) : Nat :=
  if !equipped then 70 else if isWeapon then 5 else 25

/-- Minimum level threshold: the NPC branch requires `level > 4`. -/
def npcDropMinLevelExclusive : Nat := 4

/-- Branch selection: player killers use the karma branch; NPC killers use the
non-karma branch only when no guard applies and `level > 4`; no killer has no
branch. -/
def deathDropBranch (killer : KillerKind) (level : Nat) (guards : NpcDropGuards) :
    DeathDropBranch :=
  match killer with
  | .none => .none
  | .player => .karma
  | .npc =>
      if guards.gm || guards.mutualClanWar || guards.pvpZonePlayableKiller ||
          guards.festival || guards.luckyVsRaid then .none
      else if level ≤ npcDropMinLevelExclusive then .none
      else .npcNonKarma

/-- One candidate inventory item: ineligible rows are skipped without a draw. -/
structure NpcDropCandidate where
  itemId : Nat := 0
  eligible : Bool := true
  equipped : Bool := false
  isWeapon : Bool := false
  deriving Repr, DecidableEq

/-- Candidate loop: ineligible rows skip the roll; each eligible row draws
`u * 100 < chancePct`; stop before drawing once `PlayerDropLimit` items dropped. -/
def npcDropAux (candidates : List NpcDropCandidate) (draws : List Rat)
    (drops : List Nat) (used : Nat) : List Nat × Nat :=
  match candidates with
  | [] => (drops.reverse, used)
  | c :: rest =>
      if npcDropLimit ≤ drops.length then (drops.reverse, used)
      else if !c.eligible then npcDropAux rest draws drops used
      else
        let u := draws.headD 0
        let chance := npcDropItemChancePct c.equipped c.isWeapon
        let hit := decide (u * 100 < (chance : Rat))
        npcDropAux rest draws.tail (if hit then c.itemId :: drops else drops) (used + 1)

/-- One evaluated NPC-killer drop plan. -/
structure NpcDropPlan where
  branch : DeathDropBranch
  dropRollHit : Bool
  dropped : List Nat
  rngDraws : Nat
  deriving Repr, DecidableEq

/-- `L2PcInstance.onDieDropItem` non-karma plan: the global `PlayerRateDrop` draw
is strict (`u * 100 < 5`), then eligible candidates roll in order until 3 drops.
`rngDraws` counts the drop roll plus one draw per eligible candidate processed. -/
def rollNpcKillDrop (killer : KillerKind) (level : Nat) (guards : NpcDropGuards)
    (candidates : List NpcDropCandidate) (draws : List Rat) : NpcDropPlan :=
  match deathDropBranch killer level guards with
  | .npcNonKarma =>
      let u := draws.headD 0
      if decide (u * 100 < npcDropRatePct) then
        let res := npcDropAux candidates draws.tail [] 0
        { branch := .npcNonKarma, dropRollHit := true, dropped := res.1,
          rngDraws := 1 + res.2 }
      else
        { branch := .npcNonKarma, dropRollHit := false, dropped := [], rngDraws := 1 }
  | .karma => { branch := .karma, dropRollHit := false, dropped := [], rngDraws := 0 }
  | .none => { branch := .none, dropRollHit := false, dropped := [], rngDraws := 0 }

end C4Spec.Drops

