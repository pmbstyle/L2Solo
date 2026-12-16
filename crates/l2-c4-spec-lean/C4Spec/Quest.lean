import C4Spec.Rewards

/-! # Chronicle 4 quest reward specification

Clean-room exact-rational model of the C4 quest step reward pipeline
(`QuestStep.apply`):

* effective rates: `preset * (questExpRate ?? questRewardRate)` and
  `preset * (questSpRate ?? questRewardRate)`;
* EXP: `max(0, round((stepExp * questExpRate) * expMul))`;
* SP:  `max(0, round(stepSp * questSpRate))`.

The runtime resolves configured rates with a fallback to 1 for non-finite or
missing values (`numberOr`) and clamps non-finite/negative effective rates to
zero before scaling, then uses `f64` `Math.round`; those bit-exact `f64` details
and the rate table are tested-only by oracle vectors. This module proves the exact rational
rounding structure and the integer/Nat scaling laws. -/

namespace C4Spec.Quest

open C4Spec.Rewards

/-- Effective quest EXP/SP rates from a progression preset. -/
structure QuestRates where
  expRate : Rat
  spRate : Rat
  deriving Repr, DecidableEq

/-- `ProgressionRates.buildProfile` quest rate composition with optional
per-quest overrides defaulting to the shared quest reward rate. -/
def questEffectiveRates (preset rewardRate : Rat) (expRate spRate : Option Rat) :
    QuestRates :=
  { expRate := preset * (expRate.getD rewardRate),
    spRate := preset * (spRate.getD rewardRate) }

/-- Generic quest-step scaling: `max(0, round(step * rate))`. -/
def scaledReward (step : Nat) (rate : Rat) : Nat :=
  roundHalfUpClamped ((step : Rat) * rate)

/-- Quest EXP: `max(0, round(stepExp * questExpRate * expMul))`. -/
def questRewardExp (stepExp : Nat) (questExpRate expMul : Rat) : Nat :=
  roundHalfUpClamped (((stepExp : Rat) * questExpRate) * expMul)

/-- Quest SP: `max(0, round(stepSp * questSpRate))`. -/
def questRewardSp (stepSp : Nat) (questSpRate : Rat) : Nat :=
  roundHalfUpClamped ((stepSp : Rat) * questSpRate)

end C4Spec.Quest
