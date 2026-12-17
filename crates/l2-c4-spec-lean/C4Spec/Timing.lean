import C4Spec.Combat
import C4Spec.Stats
import C4Spec.Rounding

namespace C4Spec.Timing

open C4Spec.Combat C4Spec.Stats C4Spec.Rounding

/-! # D3a round-3 timing, effect-land and lethal models

Clean-room exact-rational/abstract models for `hit.attack_timing`, `hit.effect_land`,
`hit.lethal_strike` and `hit.cast_break`. Attack rates, base hit times and speeds are
modeled as non-negative integers (data/vectors); f64 evaluation, RNG streams and runtime
wiring remain pinned by oracle vectors; no double-exactness is claimed. -/

/-! ## Attack timing (`hit.attack_timing`) -/

/-- `Formulas.calcMeleeAtkTime`: a rate below 2 swings every 2700 ms, else 470000/rate. -/
def meleeCycleMs (atkSpd : Nat) : Rat :=
  if atkSpd < 2 then 2700 else 470000 / (atkSpd : Rat)

/-- Melee draw time: 64.4% of the cycle. -/
def meleeDrawMs (atkSpd : Nat) : Rat :=
  meleeCycleMs atkSpd * (644 / 1000)

/-- Bow draw time: 2700 ms below rate 2, else (1500 * 345) / rate. -/
def bowDrawMs (atkSpd : Nat) : Rat :=
  if atkSpd < 2 then 2700 else (1500 * 345) / (atkSpd : Rat)

/-- Bow reuse time over non-negative reuseDelay/reuseModifier (reference clamps both
at 0; negative/non-finite inputs are outside the modeled domain): 2700 ms below
rate 2, else (reuseDelay * reuseModifier * 345) / rate. -/
def bowReuseMs (atkSpd : Nat) (reuseDelay reuseModifier : Rat) : Rat :=
  if atkSpd < 2 then 2700 else (reuseDelay * reuseModifier * 345) / (atkSpd : Rat)

def bowCycleMs (atkSpd : Nat) (reuseDelay reuseModifier : Rat) : Rat :=
  bowDrawMs atkSpd + bowReuseMs atkSpd reuseDelay reuseModifier

/-- `Formulas.calcSkillHitTime`: static keeps the base, otherwise base/speed*333;
magic+spiritshot floors the 70% cut; a base of at least 500 ms never casts below 500. -/
def skillHitTime (baseHitTime speed : Nat) (magic spiritshot staticHitTime : Bool) : Rat :=
  if staticHitTime = true then (baseHitTime : Rat)
  else
    let hit0 := ((baseHitTime : Rat) / (speed : Rat)) * 333
    let hit1 := if magic = true ∧ spiritshot = true then
      ((Rat.floor (hit0 * (7 / 10)) : Int) : Rat) else hit0
    if 500 ≤ baseHitTime then max 500 hit1 else hit1

/-- Skill reuse timing: floor((baseReuse * 333 / speed) * (magic&&spiritshot ? 0.70 : 1)). -/
def skillReuseMs (baseReuse : Rat) (speed : Nat) (magic spiritshot : Bool) : Rat :=
  ((Rat.floor ((baseReuse * 333 / (speed : Rat)) *
      (if magic = true ∧ spiritshot = true then (7 / 10) else 1)) : Int) : Rat)

/-- MP cost: floor(baseMp * mpMul * mpRate + 1e-9). -/
def mpCost (baseMp mpMul mpRate : Rat) : Rat :=
  ((Rat.floor (baseMp * mpMul * mpRate + (1 / 1000000000)) : Int) : Rat)

/-! ## Effect land (`hit.effect_land`) -/

/-- `HitRules.debuffResistStat` / native `debuff_resist_stat_code`: CON=2,
WIT=4, MEN=5, NONE=255; trait token wins over effect, with effect fallback.
Token matching is literal lowercase (reference trims/lowercases; data and vectors
are lowercase; whitespace/Unicode normalization is vector/data-pinned). -/
def debuffResistStatCode (trait effect : String) : Nat :=
  let t := trait
  let e := effect
  let token := if t = "" then e else t
  match token with
  | "shock" | "stun" | "bleed" => 2
  | "poison" | "mental" | "derangement" | "silence" | "mute" | "fear" | "cancel"
  | "warrior_bane" | "mage_bane" | "curse" => 5
  | "sleep" | "hold" | "root" | "paralyze" | "petrify" => 4
  | _ =>
    match e with
    | "shock" | "stun" | "bleed" => 2
    | "poison" | "mental" | "derangement" | "silence" | "mute" | "fear" | "cancel"
    | "warrior_bane" | "mage_bane" | "curse" => 5
    | "sleep" | "hold" | "root" | "paralyze" | "petrify" => 4
    | _ => 255

/-- Default levelDepend: 1 for paralyze/fear, 2 otherwise. -/
def defaultLevelDepend (effect trait : String) : Rat :=
  if effect = "paralyze" ∨ effect = "fear" ∨ trait = "paralyze" ∨ trait = "fear" then 1 else 2

/-- Effect level delta: levels >= 70 are doubled past 69; `(magicLevel+atk)/2 - tgt`
when magicLevel is non-zero else `atk - tgt`. -/
def effectDelta (magicLevel attackerLevel targetLevel : Nat) : Rat :=
  let atk0 := if attackerLevel = 0 then 1 else attackerLevel
  let tgt0 := if targetLevel = 0 then 1 else targetLevel
  let atk := if 70 ≤ atk0 then (atk0 - 69) * 2 + 70 else atk0
  let tgt := if 70 ≤ tgt0 then (tgt0 - 69) * 2 + 70 else tgt0
  if magicLevel = 0 then (atk : Rat) - (tgt : Rat)
  else ((magicLevel : Rat) + (atk : Rat)) / 2 - (tgt : Rat)

/-- Level-difference modifier: levelDepend <= 0 disables it; delta+3 < 0 uses
`max` of 0.05 floor and 1+delta/20 (with the native m>=1 -> 0.05 guard), else
1+(delta+3)/75. -/
def effectLevelModifier (delta levelDepend : Rat) : Rat :=
  if levelDepend ≤ 0 then 1
  else if delta + 3 < 0 then
    if delta ≤ -20 then 1 / 20
    else if 1 + delta / 20 ≥ 1 then 1 / 20 else 1 + delta / 20
  else 1 + (delta + 3) / 75

/-- Target base-stat resistance multiplier `max(0, 2 - sqrt(statBonus))` for
CON/WIT/MEN codes (2/4/5), else 1; `sqrtBonus` is the abstract sqrt of the
target base-stat bonus. -/
def debuffStatResistMultiplier (resistStatCode : Nat) (sqrtBonus : Rat) : Rat :=
  if resistStatCode = 2 ∨ resistStatCode = 4 ∨ resistStatCode = 5 then max 0 (2 - sqrtBonus)
  else 1

/-- Shot modifier: blessed 200, soulshot/spiritshot 150, none 100. -/
def shotModifier (soulshot spiritshot blessedSpiritshot : Bool) : Nat :=
  if blessedSpiritshot = true then 200 else if spiritshot = true ∨ soulshot = true then 150 else 100

/-- Shot-adjusted land rate: below the 10000/(100+shotMod) threshold it scales by
shotMod/100, above it approaches 100 by 100/shotMod. -/
def shotAdjustedRate (rate : Rat) (shotMod : Nat) : Rat :=
  if shotMod = 100 then rate
  else if rate > 10000 / (100 + shotMod) then 100 - (100 - rate) * 100 / shotMod
  else rate * shotMod / 100

/-- Full effect-land rate with abstract magic factor `(mAtk/mDef)^0.2` and the
stat-resist multiplier already resolved: resistModifier <= 0 is immunity (0),
otherwise the product is clamped to [1, 99]. -/
def effectLandChance (baseChance : Rat) (magic : Bool) (magicFactor : Rat)
    (shotMod : Nat) (levelMod : Rat) (statMult : Rat) (resistModifier : Rat) : Rat :=
  if resistModifier ≤ 0 then 0
  else
    clampRat (shotAdjustedRate (baseChance * (if magic = true then magicFactor else 1)) shotMod *
      levelMod * statMult * resistModifier) 1 99

/-- Effect-land chance composing the trait/stat-code lookup and the abstract
base-stat sqrt: `statMult` is `debuffStatResistMultiplier` of the target's CON/WIT/MEN
bonus sqrt (pass 1 when the stat is absent or the target has no bonus). -/
def effectLandChanceAt (baseChance : Rat) (magic : Bool) (magicFactor : Rat)
    (shotMod : Nat) (levelMod : Rat) (resistStatCode : Nat) (sqrtBonus : Rat)
    (resistModifier : Rat) : Rat :=
  effectLandChance baseChance magic magicFactor shotMod levelMod
    (debuffStatResistMultiplier resistStatCode sqrtBonus) resistModifier

/-! ## Lethal strike (`hit.lethal_strike`) -/

/-- `Formulas.calcLethalStrikeChance` in percent: magicLevel 0 -> 2*atk/tgt;
otherwise delta = floor((magic+atk)/2) - 1 - tgt, with delta >= -3 -> 2*atk/tgt,
delta in [-9,-4] -> 0 (Java integer 2/delta truncates to 0), delta <= -10 -> 2/15. -/
def lethalChancePct (attackerLevel targetLevel magicLevel : Nat) : Rat :=
  let atk := max 1 attackerLevel
  let tgt := max 1 targetLevel
  if magicLevel = 0 then 2 * (atk : Rat) / (tgt : Rat)
  else
    let delta : Int := (((magicLevel + atk) / 2 : Nat) : Int) - 1 - (tgt : Int)
    if (-3 : Int) ≤ delta then 2 * (atk : Rat) / (tgt : Rat)
    else if (-9 : Int) ≤ delta then 0
    else 2 / 15

inductive LethalKind where
  | lethal | kill | half
  deriving DecidableEq

structure LethalResult where
  kind : LethalKind
  hp : Nat

/-- `HitRules.lethalStrike` outcome: no lethal on maxHp<=1/hp<=1 or when guarded;
sourceFormula rolls `chance > roll*100` for a 1-HP lethal; otherwise killChance
(to 1 HP) then halfKillChance (to max(1, floor(maxHp/2))) roll with `>=`. -/
def lethalOutcome (sourceFormula : Bool) (attackerLevel targetLevel magicLevel : Nat)
    (maxHp hp : Nat) (roll : Rat) (guarded : Bool) (killChance halfKillChance : Rat) :
    Option LethalResult :=
  if maxHp ≤ 1 ∨ hp ≤ 1 then none
  else if sourceFormula = true then
    if guarded = true then none
    else if lethalChancePct attackerLevel targetLevel magicLevel > roll * 100 then
      some { kind := .lethal, hp := 1 }
    else none
  else
    if 0 < killChance ∧ roll * 100 ≤ killChance then some { kind := .kill, hp := 1 }
    else if 0 < halfKillChance ∧ roll * 100 ≤ halfKillChance then
      some { kind := .half, hp := max 1 (maxHp / 2) }
    else none

/-! ## Cast break (`hit.cast_break`) -/

/-- `Formulas.calcCastBreakChance`: `clamp(15 + sqrt(13*max 0 damage) -
((MENmod*100)-100) + cancelAdd, 1, 99)`. `sqrtDamage` is the abstract non-negative
`sqrt(13*max 0 damage)` term; `menMod` is the MEN base-stat multiplier. -/
def castBreakChance (sqrtDamage menMod cancelAdd : Rat) : Rat :=
  clampRat (15 + sqrtDamage - (menMod * 100 - 100) + cancelAdd) 1 99

/-- Break iff `roll*100 < chance` (strict). -/
def castBreakLands (chance roll : Rat) : Bool :=
  decide (roll * 100 < chance)

end C4Spec.Timing
