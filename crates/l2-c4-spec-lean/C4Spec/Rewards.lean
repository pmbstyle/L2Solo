import Init

/-! # Chronicle 4 reward specification

Clean-room exact-rational model of the C4 reward pipeline:

* `calcAcquiredExp = level^2 * coefficient`;
* level-gap factor `(5/6)^(gap - 5)` for `gap > 5`, otherwise `1`;
* overhit bonus ratio `min(1/4, overhitDamage / targetMaxHp)` and
  `adjusted = base + floor(base * ratio)` (internal provisional canonical
  double+truncate rule; the stored double multiplier `1 + ratio` is applied
  to the double base and truncated toward zero);
* solo pipeline ordering: round the party/solo share first, then multiply by
  `expRate` (and `expMul`) and round again.

The exact round-half-up function models JavaScript `Math.round` for rational
inputs. Runtime `f64` arithmetic (including `powf` and the finest floating-point
rounding bits), the disabled-overhit/eligibility flag plumbing, and `u64` range
clamping are tested-only through the oracle vectors; no floating-point or `powf`
behaviour is claimed here. -/

namespace C4Spec.Rewards

/-- Exact round-half-up: `floor(x + 1/2)`. -/
def roundHalfUp (x : Rat) : Int := Rat.floor (x + 1 / 2)

/-- JavaScript-style `max(0, Math.round(x))` over exact rationals. -/
def roundHalfUpClamped (x : Rat) : Nat := (max 0 (roundHalfUp x)).toNat

/-- `Formulas.calcAcquiredExp`: acquired base EXP is `level^2 * coefficient`. -/
def calcAcquiredExpRat (level : Nat) (coefficient : Rat) : Rat :=
  ((level * level : Nat) : Rat) * coefficient

/-- Integer-coefficient version of `calcAcquiredExpRat`. -/
def calcAcquiredExpNat (level coefficient : Nat) : Nat :=
  level * level * coefficient

/-- C4 level-gap factor for a killer at `killerLevel` and a target at
`targetLevel`: `1` when the gap is at most 5, otherwise `(5/6)^(gap - 5)`. -/
def gapFactor (killerLevel targetLevel : Nat) : Rat :=
  if killerLevel ≤ targetLevel + 5 then 1
  else (5 / 6 : Rat) ^ (killerLevel - targetLevel - 5)

/-- Truncation toward zero for nonnegative rationals: `floor(x)` as a Nat. -/
def truncFloor (x : Rat) : Nat := Int.toNat (Rat.floor x)

/-- `OverhitReward` bonus ratio: `min(1/4, damage / maxHp)`. -/
def overhitRatio (overhitDamage targetMaxHp : Rat) : Rat :=
  if overhitDamage / targetMaxHp ≤ 1 / 4 then overhitDamage / targetMaxHp
  else 1 / 4

/-- Overhit bonus under the internal provisional canonical double+truncate rule:
`floor(baseExp * ratio)` (the double multiplier is applied to the double base
and truncated toward zero; no rounding). -/
def overhitBonus (baseExp overhitDamage targetMaxHp : Rat) : Rat :=
  ((truncFloor (baseExp * overhitRatio overhitDamage targetMaxHp) : Nat) : Rat)

/-- Adjusted EXP after overhit: `baseExp + floor(baseExp * ratio)`. -/
def adjustedExp (baseExp overhitDamage targetMaxHp : Rat) : Rat :=
  baseExp + overhitBonus baseExp overhitDamage targetMaxHp

/-- One local reward share after the round-before-rate pipeline:
`max(0, round(share * rate * expMul))` for an already-integral rounded share. -/
def soloPipelineFromShare (share : Nat) (expRate expMul : Rat) : Nat :=
  roundHalfUpClamped (((share : Nat) : Rat) * expRate * expMul)

/-- Solo EXP pipeline: round the share first, then apply rate and `expMul`. -/
def soloPipelineExp (adjusted : Rat) (expRate expMul : Rat) : Nat :=
  soloPipelineFromShare (roundHalfUpClamped adjusted) expRate expMul

/-- Solo SP pipeline: round the share first, then apply `spRate` and the shared
EXP/EXPSP `expMul`. -/
def soloPipelineSp (gapSp spRate expMul : Rat) : Nat :=
  soloPipelineFromShare (roundHalfUpClamped gapSp) spRate expMul

/-- Ordering comparator used only to show that rounding before rates matters:
multiply first and round once at the end. -/
def rateThenRoundExp (adjusted expRate expMul : Rat) : Nat :=
  roundHalfUpClamped (adjusted * expRate * expMul)

/-- Strong Type maxHpMul table (skills 4303/4304/4305/4306/4307/4310 = 2..6, 9;
Feeble Type 4311 = 1/2; default 1). -/
def strongTypeMul (skillId : Nat) : Rat :=
  match skillId with
  | 4303 => 2
  | 4304 => 3
  | 4305 => 4
  | 4306 => 5
  | 4307 => 6
  | 4310 => 9
  | 4311 => 1 / 2
  | _ => 1

/-- Strong Type NPC reward EXP: `level^2 * rewardExpCoefficient * maxHpMul`. -/
def strongTypeRewardExp (level coeff : Nat) (maxHpMul : Rat) : Rat :=
  calcAcquiredExpRat level (coeff : Rat) * maxHpMul

/-- Strong Type NPC reward SP: `rewardSp * maxHpMul`. -/
def strongTypeRewardSp (sp : Nat) (maxHpMul : Rat) : Rat :=
  (sp : Rat) * maxHpMul

/-- Overhit adjustment of a gap-adjusted EXP total: `base + floor(base * ratio)`. -/
def applyOverhitRatio (gapAdjustedExp bonusRatio : Rat) : Rat :=
  gapAdjustedExp + ((truncFloor (gapAdjustedExp * bonusRatio) : Nat) : Rat)

/-- Kill reward pipeline composition: gap-adjusted EXP -> overhit adjustment ->
round-before-rate final EXP (`round(share * expRate * expMul)`). -/
def killPipelineExp (gapAdjustedExp bonusRatio expRate expMul : Rat) : Nat :=
  soloPipelineExp (applyOverhitRatio gapAdjustedExp bonusRatio) expRate expMul

end C4Spec.Rewards
