import C4Spec.Stats
import C4Spec.Rounding
import C4Spec.Rewards

/-! # Chronicle 4 combat: hit, shield, crit, magic, damage and overhit

Clean-room exact rational/integer model of the D3a combat rules:

* hit chance with z-difference, behind/side/front and night modifiers and the
  [200, 980] per-mille clamp (`hit.physical`, `hit.night`);
* shield block rate (DEX bonus, bow x1.3, facing), block-first roll with a
  conditional perfect block after a successful block and the shield P.Def
  contribution (`hit.shield_block`);
* blow land table (`hit.blow_land`);
* damage rounding, minimum-damage and half-resist semantics
  (`damage.rounding_and_minimum`);
* melee, blow and magic raw damage formulas with pDef/mDef guards, spread,
  crit-damage stats and shots (`damage.physical_formula`, `damage.blow_formula`,
  `damage.magic_formula`);
* collective/skill/magic critical rate composition, strict >1000-per-mille roll,
  Critical Anger 4681 and x4 magic critical (`crit.physical`,
  `crit.physical_skill`, `crit.magic`);
* magic-level success rate (1.3^diff cap/clamp), the FULL/HALF/RESISTED
  outcome tree and x4 magic critical applied to the outcome-scaled base in
  every branch (`magic.success_rate`, `magic.resist_outcome`);
* physical skill resolution (shield roll, pDef guard, formula choice, modifier,
  skill crit and post-round doubling) (`damage.physical_skill_resolution`);
* melee reflection split (`damage.reflection`);
* overhit capture/clear/consume state machine (`damage.overhit_capture`).

The model is over exact rationals and integers. Runtime f64 inputs/last-bit
rounding, the RNG stream and non-finite guards remain pinned by the oracle
vectors; no floating-point exactness is claimed. -/

namespace C4Spec.Combat

open C4Spec.Rewards C4Spec.Rounding C4Spec.Stats

/-! ## Hit chance (`hit.physical`, `hit.night`) -/

def hitZTerm (zDiff : Rat) : Rat :=
  if 50 < zDiff then 3 else if zDiff < -50 then -3 else 0

def hitPositionTerm (behind front : Bool) : Rat :=
  if behind then 10 else if !front then 5 else 0

def hitNightTerm (night : Bool) : Rat := if night then -10 else 0

/-- `Attack.positionContext` modifier: base 100 plus z, position and night terms. -/
def hitModifier (zDiff : Rat) (behind front night : Bool) : Rat :=
  100 + hitZTerm zDiff + hitPositionTerm behind front + hitNightTerm night

/-- Raw hit chance in per mille before the [200,980] clamp. -/
def hitRawPermille (accuracy evasion modifier : Rat) : Rat :=
  (80 + 2 * (accuracy - evasion)) * 10 * modifier / 100

def hitChancePermille (accuracy evasion : Rat) (zDiff : Rat)
    (behind front night : Bool) : Rat :=
  clampRat (hitRawPermille accuracy evasion (hitModifier zDiff behind front night)) 200 980

/-- Hit probability in `[1/5, 49/50]`. -/
def hitChance (accuracy evasion : Rat) (zDiff : Rat)
    (behind front night : Bool) : Rat :=
  hitChancePermille accuracy evasion zDiff behind front night / 1000

/-- Inclusive hit roll: `hit = chance >= rng`. -/
def hitLands (accuracy evasion : Rat) (zDiff : Rat)
    (behind front night : Bool) (roll : Rat) : Bool :=
  decide (hitChance accuracy evasion zDiff behind front night ≥ roll)

/-! ## Shield block (`hit.shield_block`) -/

inductive ShieldOutcome where
  | failed | succeed | perfect
  deriving DecidableEq, Repr

/-- Conditional perfect-block rate applied only after a successful block
(default 4%). -/
def shieldConditionalPerfectRate : Rat := 4 / 100

/-- Shield block percentage: zero when no shield rate or not facing, otherwise
`shieldRate * DEX_mod`, multiplied by 1.3 for bow attacks. -/
def shieldBlockRate (shieldRate dexMod : Rat) (facing bow : Bool) : Rat :=
  if shieldRate ≤ 0 ∨ !facing then 0
  else shieldRate * dexMod * (if bow then 13 / 10 else 1)

/-- Unconditional perfect and succeed probabilities for a configurable
conditional perfect-block rate: with `b = min (rate / 100) 1` the perfect
probability is `b * conditionalRate` and the succeed probability is
`b * (1 - conditionalRate)`; both are `0` when the block rate is non-positive. -/
def shieldChancesWith (conditionalRate : Rat) (shieldRate dexMod : Rat)
    (facing bow : Bool) : Rat × Rat :=
  let rate := shieldBlockRate shieldRate dexMod facing bow
  if rate ≤ 0 then (0, 0)
  else
    let b := min (rate / 100) 1
    (b * conditionalRate, b * (1 - conditionalRate))

/-- Perfect and conditional succeed probabilities (`shieldChances`) using the
default conditional perfect-block rate. -/
def shieldChances (shieldRate dexMod : Rat) (facing bow : Bool) : Rat × Rat :=
  shieldChancesWith shieldConditionalPerfectRate shieldRate dexMod facing bow

/-- Block-first shield roll: the block-rate roll uses strict `rate > rollBlock * 100`;
only after a successful block does the conditional perfect roll
`rollPerfect < shieldConditionalPerfectRate` upgrade the result to perfect.
Perfect block deals exactly 1 damage and never crits. -/
def rollShield (shieldRate dexMod : Rat) (facing bow : Bool)
    (rollBlock rollPerfect : Rat) : ShieldOutcome :=
  let rate := shieldBlockRate shieldRate dexMod facing bow
  if rate ≤ 0 then .failed
  else if rate > rollBlock * 100 then
    (if rollPerfect < shieldConditionalPerfectRate then .perfect else .succeed)
  else .failed

def shieldPerfectBlockDamage : Int := 1

/-- Effective P.Def used by the damage formula: a successful block adds the
shield P.Def; failed/perfect leave P.Def unchanged. -/
def shieldEffectivePDef (pDef shieldPDef : Rat) (outcome : ShieldOutcome) : Rat :=
  pDef + (if outcome = .succeed then shieldPDef else 0)

/-! ## Blow land chance (`hit.blow_land`) -/

def blowCondBehind : Nat := 0x0008
def blowCondCrit : Nat := 0x0010

def blowBaseChance (behind front : Bool) : Rat :=
  if behind then 70 else if front then 50 else 60

/-- Blow land chance in percent: behind-only condition forces a behind hit; a
crit-flag blow lands by 70/60/50 base scaled by DEX and blowRateMul; other
blows land unconditionally. -/
def blowLandChance (cond : Nat) (dex rateMul : Rat) (behind front : Bool) : Rat :=
  if (cond &&& blowCondBehind) ≠ 0 ∧ !behind then 0
  else if (cond &&& blowCondCrit) = 0 then 100
  else max 0 (blowBaseChance behind front * (1 + (dex - 20) / 100) * rateMul)

/-- Blow land roll: non-crit-flag blows land automatically; crit-flag blows
land on `chance >= rng * 100`. -/
def blowLands (cond : Nat) (dex rateMul : Rat) (behind front : Bool) (roll : Rat) : Bool :=
  let chance := blowLandChance cond dex rateMul behind front
  if chance ≤ 0 then false
  else if (cond &&& blowCondCrit) = 0 then true
  else decide (chance ≥ roll * 100)

/-! ## Damage rounding and minimum damage (`damage.rounding_and_minimum`) -/

def roundDamage (raw : Rat) : Int := jsRound raw

/-- JS/native floor: `max(0, Math.round(raw))`. -/
def nativeDamage (raw : Rat) : Int := max 0 (roundDamage raw)

/-- C4/Lisvus physical/blow floor: at least 1 for positive raw, 0 otherwise. -/
def c4MinDamage (raw : Rat) : Int := if 0 < raw then max 1 (roundDamage raw) else 0

/-- Half-resist scaling: `max(1, round(raw * 0.5))` (0.5 inclusive and non-negative). -/
def magicHalfDamage (raw : Rat) : Int := max 1 (jsRound (raw / 2))

/-- C4 full-failure magic damage base (`magicOutcomeDamage` resisted branch). -/
def magicResistedDamage : Int := 1
def magicFailureDamageC4 : Int := 1

/-- Reflection redirect: integer floor of `damage * percent / 100`, capped at
the damage itself. -/
def reflectionRedirect (damage percent : Nat) : Nat := min damage (damage * percent / 100)

/-! ## Physical, blow and magic raw damage formulas -/

def safePDef (pDef : Rat) : Rat := if pDef ≤ 0 then 1 else pDef
def safeMDef (mDef : Rat) : Rat := if mDef ≤ 0 then 1 else mDef

/-- Spread multiplier from `pAtkRnd` and a [0, 1) roll:
`variation = floor(r * (2*n + 1)) - n`, `spread = 1 + variation/100`.
`n = pAtkRnd` is an integer weapon random-damage span. -/
def spreadMultiplier (pAtkRnd : Nat) (spreadRoll : Rat) : Rat :=
  let r := clampRat spreadRoll 0 (999999999999 / 1000000000000)
  let variation : Int := Rat.floor (r * (2 * (pAtkRnd : Rat) + 1)) - (pAtkRnd : Int)
  1 + (variation : Rat) / 100

def meleeBase (pAtk skillPower : Rat) (soulshot : Bool) : Rat :=
  pAtk * (if soulshot then 2 else 1) + max 0 skillPower

/-- `Formulas.calcMeleeDamage` raw value (before `Math.round`). -/
def meleeRawDamage (pAtk : Rat) (pAtkRnd : Nat) (pDef : Rat) (critical : Bool)
    (soulshot : Bool) (skillPower critMul critAdd : Rat) (spreadRoll : Rat) : Rat :=
  let base := meleeBase pAtk skillPower soulshot
  let defence := safePDef pDef
  let dmg := if critical then
      2 * max 0 critMul * (70 * base / defence) + (critAdd * 70) / defence
    else 70 * base / defence
  dmg * spreadMultiplier pAtkRnd spreadRoll

/-- `Formulas.calcBlowDamage` raw value (before `Math.round`). -/
def blowRawDamage (pAtk : Rat) (pAtkRnd : Nat) (pDef power : Rat)
    (soulshot : Bool) (critMul critAdd : Rat) (rngRoll : Rat) : Rat :=
  let base := pAtk * (if soulshot then 2 else 1) + power
  let damage := max 0 critMul * base + critAdd * (13 / 2)
  (70 * damage / max 1 pDef) + (pAtkRnd : Rat) * clampRat rngRoll 0 1

def magicShotMul (spiritshot blessedSpiritshot : Bool) : Rat :=
  if blessedSpiritshot then 4 else if spiritshot then 2 else 1

def boostedMAtk (mAtk : Rat) (spiritshot blessedSpiritshot : Bool) : Rat :=
  max 0 mAtk * magicShotMul spiritshot blessedSpiritshot

/-- `Formulas.calcMagicDamage` raw value parameterized by `sqrtBoosted` =
sqrt(boosted M.Atk); the sqrt is abstract and pinned by the oracle vectors. -/
def magicRawDamage (sqrtBoosted power mDef : Rat) (magicCritical : Bool) : Rat :=
  91 * sqrtBoosted * max 0 power / safeMDef mDef * (if magicCritical then 4 else 1)

/-! ## Critical branches (`crit.physical`, `crit.physical_skill`, `crit.magic`) -/

/-- Strict critical roll: `rate > rng * 1000` (ties miss). -/
def critRolls (rate roll : Rat) : Bool := decide (rate > roll * 1000)

/-- Critical Anger (Stormbringer 4681): +248 critical-damage add while HP > 12. -/
def criticalAnger (weaponSelfId : Nat) (hp : Rat) : Rat :=
  if weaponSelfId = 4681 ∧ 12 < hp then 248 else 0

/-- Effective STR index for physical-skill crit: `clamp(max(1, round(str)), 1, 99)`. -/
def strIndex (str : Rat) : Nat :=
  max 1 (min 99 (roundHalfUpClamped str))

/-- `HitRules.physicalSkillCritRate`: `baseCritRate * 10 * STR_mod` when > 0. -/
def physicalSkillCritRate (baseCritRate strMod : Rat) : Rat :=
  if 0 < baseCritRate then baseCritRate * 10 * strMod else 0

def physicalSkillCritRateAt (baseCritRate : Rat) (str : Rat) (strModOf : Nat → Rat) : Rat :=
  if 0 < baseCritRate then baseCritRate * 10 * strModOf (strIndex str) else 0

/-- Physical-skill crit roll: only rolls for a positive rate, then strict >1000. -/
def skillCritRolls (rate roll : Rat) : Bool :=
  decide (0 < rate ∧ rate > roll * 1000)

/-- Post-round physical-skill damage doubling: `round(...) * 2` on a crit. -/
def skillCritDamage (rounded : Int) (critical : Bool) : Int :=
  max 0 (if critical then rounded * 2 else rounded)

/-- Magic critical rate (`Formulas.magicCriticalRate`): `clamp(8 * (weapon ?
WIT_mod : 1) * mCritRateMul + mCritRateAdd, 0, 300)` per mille. -/
def magicCritRate (witMod mul add : Rat) (weapon : Bool) : Rat :=
  clampRat (8 * (if weapon then witMod else 1) * mul + add) 0 300

/-- Magic critical damage: x4 on the raw magic damage. -/
def magicCritRaw (raw : Rat) (magicCritical : Bool) : Rat :=
  if magicCritical then 4 * raw else raw

/-! ## Magic success rate and resist outcome -/

/-- `1.3^diff` for positive integer diff, exact rational; recursive so
induction and reduction are available in proofs. -/
def pow13 : Nat → Rat
  | 0 => 1
  | n + 1 => pow13 n * (13 / 10)

/-- `Formulas.magicFailureThreshold`: 100 below/at equal level, `1.3^diff` above. -/
def magicFailRate (diff : Int) : Rat :=
  if 0 < diff then 100 * pow13 diff.toNat else 100

/-- `calcMagicSuccessRate`: `clamp(100 - failRate/100, 1, 99)` for integer diff. -/
def magicSuccessChance (diff : Int) : Rat :=
  clampRat (100 - min (pow13 (if 0 < diff then diff.toNat else 0)) 99) 1 99

def magicSuccessChanceFromLevels (attackerLevel targetLevel magicLevel levelDepend : Nat) : Rat :=
  let eff := if 0 < magicLevel then magicLevel else attackerLevel
  magicSuccessChance ((targetLevel : Int) - (eff + levelDepend : Int))

inductive MagicOutcome where
  | full | half | resisted
  deriving DecidableEq, Repr

/-- FULL/HALF/RESISTED decision tree: full on roll1; otherwise a target more
than 9 levels above the caster always resists; otherwise roll2 selects half
or resisted. -/
def magicOutcome (attackerLevel targetLevel magicLevel levelDepend : Nat)
    (roll1 roll2 : Rat) : MagicOutcome :=
  let chance := magicSuccessChanceFromLevels attackerLevel targetLevel magicLevel levelDepend
  if chance ≥ roll1 * 100 then .full
  else if targetLevel ≤ attackerLevel + 9 then
    (if chance ≥ roll2 * 100 then .half else .resisted)
  else .resisted

/-- Pre-crit magic outcome scaling: FULL keeps `base`, HALF uses `base / 2`,
RESISTED uses the full-failure base of 1. -/
def magicOutcomeBaseRaw (base : Rat) (outcome : MagicOutcome) : Rat :=
  match outcome with
  | .full => base
  | .half => base / 2
  | .resisted => (magicFailureDamageC4 : Rat)

/-- Magic critical x4 is applied to the outcome-scaled base in every branch
(full, half and resisted) before rounding; HALF keeps the minimum of 1, so
non-critical outcomes are `base`, `max(1, round(base / 2))` and 1, while
critical outcomes are `round(4 * base)`, `max(1, round(2 * base))` and 4. -/
def magicOutcomeDamage (base : Rat) (outcome : MagicOutcome)
    (magicCritical : Bool) : Int :=
  let scaled := magicOutcomeBaseRaw base outcome
  let raw := if magicCritical then 4 * scaled else scaled
  match outcome with
  | .half => max 1 (jsRound raw)
  | _ => jsRound raw

/-! ## Physical skill resolution (`damage.physical_skill_resolution`) -/

/-- Full physical skill resolution: shield roll (perfect block = 1, no crit),
guarded P.Def, blow vs melee raw formula and modifier, rounding, skill crit
roll and post-round doubling. -/
def resolvePhysicalSkill (pAtk : Rat) (pAtkRnd : Nat) (pDef shieldPDef : Rat)
    (power critMul critAdd modifier : Rat) (soulshot bow facing : Bool)
    (shieldRate dexMod : Rat) (baseCritRate strMod : Rat) (blow : Bool)
    (rollBlock rollPerfect rollSpread rollCrit : Rat) : Int × Bool × ShieldOutcome :=
  let outcome := rollShield shieldRate dexMod facing bow rollBlock rollPerfect
  if outcome = .perfect then (1, false, outcome)
  else
    let effPDef := shieldEffectivePDef pDef shieldPDef outcome
    let raw := (if blow then
        blowRawDamage pAtk pAtkRnd effPDef power soulshot critMul critAdd rollSpread
      else meleeRawDamage pAtk pAtkRnd effPDef false soulshot power critMul critAdd rollSpread)
      * modifier
    let rounded := jsRound raw
    let rate := physicalSkillCritRate baseCritRate strMod
    let critical := skillCritRolls rate rollCrit
    (skillCritDamage rounded critical, critical, outcome)

/-! ## Melee reflection (`damage.reflection`) -/

/-- Integer percent conversion for `reflectDam` (runtime `js_round_i32(pct).max(0)`). -/
def reflectPctInt (pct : Rat) : Nat := (max 0 (jsRound pct)).toNat

/-- Hot `melee_reflection_split(damage, percent, maxHp, bow)` over Nat. -/
def reflectionSplit (damage percent maxHp : Nat) (bow : Bool) : Nat × Nat :=
  if bow ∨ percent = 0 ∨ damage = 0 then (damage, 0)
  else
    let redirected := reflectionRedirect damage percent
    let reflected := min redirected maxHp
    (damage - redirected, reflected)

/-! ## Overhit capture state machine (`damage.overhit_capture`) -/

structure OverhitContext where
  attackerId : Nat
  targetId : Nat
  overhitDamage : Nat
  targetMaxHp : Nat
  deriving DecidableEq, Repr

/-- `OverhitReward.capture`: remember the hit when the skill has `overHit` and
the hit overkills the target's HP; everything else yields none (and clears). -/
def captureOverhit (overHit : Bool) (damage hpBefore maxHp : Nat)
    (attackerId targetId : Nat) : Option OverhitContext :=
  if overHit ∧ hpBefore < damage then
    some { attackerId := attackerId, targetId := targetId,
           overhitDamage := damage - hpBefore, targetMaxHp := max 1 maxHp }
  else none

/-- Per-target overhit context map (hot `npc_world.overhit_context`). -/
def OverhitState : Type := Nat → Option (Nat × OverhitContext)

def overhitStateEmpty : OverhitState := fun _ => none

/-- Record a hit on `targetId`: capture and insert when eligible, otherwise
clear the target's previous context. -/
def recordOverhitHit (state : OverhitState) (targetId : Nat) (attackerId : Nat)
    (overHit : Bool) (damage hpBefore maxHp : Nat) : OverhitState :=
  fun t => if t = targetId then
    match captureOverhit overHit damage hpBefore maxHp attackerId targetId with
    | some ctx => some (attackerId, ctx)
    | none => none
  else state t

/-- Kill-reward consume (`take_overhit_input`): remove the target context;
return it only when the consuming attacker matches, otherwise none. -/
def consumeOverhit (state : OverhitState) (attackerId targetId : Nat) :
    Option OverhitContext × OverhitState :=
  let cleared : OverhitState := fun t => if t = targetId then none else state t
  match state targetId with
  | some (a, ctx) => (if a = attackerId then some ctx else none, cleared)
  | none => (none, cleared)

end C4Spec.Combat
