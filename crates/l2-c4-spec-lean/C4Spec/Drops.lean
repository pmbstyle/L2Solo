import C4Spec.Rewards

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

end C4Spec.Drops
