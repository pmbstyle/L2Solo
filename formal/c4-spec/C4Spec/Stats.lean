import C4Spec.Rewards
import C4Spec.Rounding
import C4Spec.Requirements

/-! # Chronicle 4 stats: caps, composition, derived stats, vitals, weight, gating

Clean-room exact rational/integer/Boolean model of the D3a stats rules:

* hard caps and clamps for crit ([0,500]), P.AtkSpd ([1,1500]), CastSpd
  ([1,1999]), run speed ([0,250]), base-stat index ([1,99]) and magic crit
  ([0,300]);
* effective base stat composition max(1, round((base + add) * mul));
* derived P.Atk / M.Atk / P.Def / M.Def and accuracy / evasion / collective
  crit / attack speed / cast speed / run speed formulas with the JS
  round-half-up order;
* player max HP/MP/CP, carrying capacity and the class-vital table index;
* the Weight Penalty (4270) grade partition and per-grade effect tables;
* passive/conditional gear gating (stats.conditional_stat_gating), active
  gear requirement gating (req.gear_requirements), the seven-flag passive
  bitmask evaluator (req.bitmask_evaluator) and the condition-flag truth
  table (req.condition_flags);
* weapon mask / weaponsAllowed active and toggle gating
  (skillreq.weapon_mask_and_weapons_allowed).

The model is over exact rationals and integers. Runtime f64 inputs and
representations (and the 594 base-stat table entries and class-vital tables)
remain pinned by the oracle vectors; no floating-point exactness is claimed.
-/

namespace C4Spec.Stats

open C4Spec.Rewards C4Spec.Rounding

/-! ## Integer and rational clamps -/

/-- Integer clamp used by the C4 hard caps. -/
def clampInt (v lo hi : Int) : Int :=
  if v < lo then lo else if hi < v then hi else v

/-- Rational clamp used by the collective crit cap. -/
def clampRat (v lo hi : Rat) : Rat :=
  if v < lo then lo else if hi < v then hi else v

def clampCritRate (v : Int) : Int := clampInt v 0 500
def clampPatkSpd (v : Int) : Int := clampInt v 1 1500
def clampCastSpd (v : Int) : Int := clampInt v 1 1999
def clampRunSpd (v : Int) : Int := clampInt v 0 250
def clampBaseStatIndex (v : Int) : Int := clampInt v 1 99
def clampMagicCritPermille (v : Rat) : Rat := clampRat v 0 300

/-- C4 base stat table multiplier: signed percent offset -> (100 + pct) / 100. -/
def baseStatMod (bonusPct : Int) : Rat := (100 + (bonusPct : Rat)) / 100

/-! ## Effective base stat composition -/

/-- EffectStats.baseStat: max(1, Math.round((base + add) * mul)). -/
def effectiveBaseStat (base add mul : Rat) : Nat :=
  max 1 (roundHalfUpClamped ((base + add) * mul))

/-! ## Derived combat stats -/

/-- Formulas.calcLevelMod: (level + 89) / 100. -/
def levelMod (level : Rat) : Rat := (level + 89) / 100

def pAtkRaw (level strMod wpnPAtk : Rat) : Rat := levelMod level * strMod * wpnPAtk

/-- P.Atk = round(round(levelMod * STR_mod * weaponPAtk) * pAtkMul) + pAtkAdd. -/
def pAtkValue (level strMod wpnPAtk mul add : Rat) : Rat :=
  ((roundHalfUp (roundHalfUp (pAtkRaw level strMod wpnPAtk) * mul) : Int) : Rat) + add

/-- M.Atk = round(levelMod^2 * INT_mod^2 * weaponMAtk * mAtkMul) + mAtkAdd. -/
def mAtkValue (level intMod wpnMAtk mul add : Rat) : Rat :=
  ((roundHalfUp (levelMod level * levelMod level * intMod * intMod * wpnMAtk * mul) : Int) : Rat) + add

def pDefRaw (level armorPDef : Rat) : Rat := levelMod level * (armorPDef + 4)

/-- P.Def = round(round(levelMod * (armorPDef + 4)) * pDefMul) + pDefAdd. -/
def pDefValue (level armorPDef mul add : Rat) : Rat :=
  ((roundHalfUp (roundHalfUp (pDefRaw level armorPDef) * mul) : Int) : Rat) + add

def mDefRaw (level menMod armorMDef : Rat) : Rat := levelMod level * menMod * armorMDef

/-- M.Def = round(levelMod * MEN_mod * armorMDef * mDefMul) + mDefAdd. -/
def mDefValue (level menMod armorMDef mul add : Rat) : Rat :=
  ((roundHalfUp (mDefRaw level menMod armorMDef * mul) : Int) : Rat) + add

/-- Accuracy = 6 * sqrt(DEX) + level + weaponAccur + pAccuracyCombatAdd.

The square root is passed explicitly as a rational parameter sqrtDex; the
runtime value is pinned by the oracle vectors. -/
def accuracyValue (sqrtDex level wpnAccur add : Rat) : Rat :=
  6 * sqrtDex + level + wpnAccur + add

/-- Evasion = Math.round((6 * sqrt(DEX) + level + armorEvasion + add) * mul). -/
def evasionValue (sqrtDex level armorEvasion add mul : Rat) : Int :=
  roundHalfUp ((6 * sqrtDex + level + armorEvasion + add) * mul)

/-- Collective crit rate: clamp(DEX_mod * weaponCrit * pCritRateMul + pCritRateAdd, 0, 500). -/
def collectiveCritRate (dexMod wpnCrit mul add : Rat) : Rat :=
  clampRat (dexMod * wpnCrit * mul + add) 0 500

/-- AtkSpd = clamp(Math.round(Math.round(DEX_mod * weaponAtkSpd) * pAtkSpdMul), 1, 1500). -/
def atkSpdValue (dexMod wpnAtkSpd mul : Rat) : Int :=
  clampInt (roundHalfUp (((roundHalfUp (dexMod * wpnAtkSpd) : Int) : Rat) * mul)) 1 1500

/-- CastSpd = clamp(Math.round(333 * WIT_mod * castSpdMul), 1, 1999). -/
def castSpdValue (witMod mul : Rat) : Int :=
  clampInt (roundHalfUp (333 * witMod * mul)) 1 1999

/-- Speed = clamp(Math.round((DEX_mod * baseSpeed + runSpdAdd) * runSpdMul), 0, 250). -/
def runSpeedValue (dexMod baseSpeed add mul : Rat) : Int :=
  clampInt (roundHalfUp ((dexMod * baseSpeed + add) * mul)) 0 250

/-! ## Vitals and carrying capacity -/

def maxHpValue (baseHp conMod mul add : Rat) : Rat :=
  max 1 (baseHp * conMod) * mul + add

def maxMpValue (baseMp menMod armorBonusMp mul add : Rat) : Rat :=
  max 1 ((baseMp * menMod + armorBonusMp) * mul + add)

def maxCpValue (baseCp conMod mul add : Rat) : Rat :=
  max 0 (baseCp * conMod) * mul + add

def maxLoadValue (conMod mul add : Rat) : Rat := conMod * 69000 * mul + add

/-- Class-vital table index: clamp(level, 1, tableLen) - 1; empty tables map to 0. -/
def vitalIndex (level tableLen : Nat) : Nat :=
  if tableLen = 0 then 0 else min tableLen (max 1 level) - 1

/-! ## Weight penalty (skill 4270) -/

/-- Grade from rational load and max load (all comparisons are the exact
cross-multiplied integer thresholds of the runtime helper). -/
def weightGrade (load maxLoad : Rat) : Nat :=
  if maxLoad = 0 ∨ load = 0 then 0
  else if maxLoad ≤ load then 4
  else if 4 * maxLoad ≤ 5 * load then 3
  else if 333 * maxLoad ≤ 500 * load then 2
  else if maxLoad ≤ 2 * load then 1
  else 0

/-- C4 run-speed percent by grade (grade 4 = immobile block). -/
def weightRunSpdPct (grade : Nat) : Nat :=
  match grade with
  | 0 => 100
  | 1 => 100
  | 2 => 50
  | 3 => 50
  | _ => 0

/-- Wire run-speed percent actually applied by the canonical model: the
four-build cross-check applies the same [100,100,50,50,0] speed multiplier to
movement (Lv4 = 0). The frozen pre-cutover parity keeps 50 at Lv4 with a
separate movement block; that parity model lives in C4Spec.Inventory. -/
def weightWireRunSpdPct (grade : Nat) : Nat :=
  match grade with
  | 0 => 100
  | 1 => 100
  | 2 => 50
  | 3 => 50
  | _ => 0

/-- HP/MP regeneration percent by grade (four-build cross-check:
100/50/50/50/10; Lv4 is 10%, not the frozen 10% at Lv3-4). -/
def weightRegenPct (grade : Nat) : Nat :=
  match grade with
  | 0 => 100
  | 1 => 50
  | 2 => 50
  | 3 => 50
  | _ => 10

/-- No weight-grade-gated combat mute in the four-build cross-check
(the weight-penalty grade field is only consumed for speed/regen and ETC status). -/
def weightBlocksCombat (_grade : Nat) : Bool := false

/-- Lv4 speed is 0 in the canonical model, so movement is blocked at Lv4. -/
def weightBlocksMove (grade : Nat) : Bool := decide (4 ≤ grade)

/-! ## Gear, condition and active requirement gating -/

/-- Situation snapshot consumed by passive and conditional gating. -/
structure GatingSituation where
  weaponKind : String
  weaponSlot : Nat
  armorKind : String
  armorSetKind : String
  hasShield : Bool
  charges : Nat
  itemCount : Nat
  hp : Rat
  maxHp : Rat
  isNight : Bool
  seated : Bool
  moving : Bool
  walking : Bool

/-- Passive gear requirements (passive_requires_met / SkillRequirements). -/
structure PassiveGearRequirements where
  weaponKinds : List String
  armorKind : Option String
  armorSetKind : Option String
  excludedArmorSetKinds : List String
  shield : Bool

/-- Condition fields (HP% at most, night, posture). standing = true rejects a
seated actor (the JS SkillRequirements.conditionMet path). -/
structure GateCondition where
  hpPercentAtMost : Option Rat
  night : Option Bool
  seated : Option Bool
  moving : Option Bool
  walking : Option Bool
  standing : Bool

/-- Map a C4 weapon-kind string to the requirement mask enum. Unknown strings
(Weapon.Etc and unarmed empty string) map to other with mask 0. -/
def weaponKindOfString (kind : String) : C4Spec.Requirements.WeaponKind :=
  match kind with
  | "Weapon.Sword" => .sword
  | "Weapon.Blunt" => .blunt
  | "Weapon.Knife" => .knife
  | "Weapon.Bow" => .bow
  | "Weapon.Pole" => .pole
  | "Weapon.Fist" => .fist
  | "Weapon.Dual" => .dual
  | "Weapon.DualFist" => .dualFist
  | "Weapon.GreatSword" => .greatSword
  | "Weapon.BigBlunt" => .bigBlunt
  | _ => .other

/-- Equipment weapon mask with the C4 two-handed Blunt slot-14 mapping and the
shield bit 1 << 20. -/
def gearWeaponMask (sit : GatingSituation) : Nat :=
  C4Spec.Requirements.computeWeaponMask (weaponKindOfString sit.weaponKind)
    sit.weaponSlot sit.hasShield

/-- Active weaponsAllowed gate: mask 0 is unrestricted, otherwise the gear
mask must share a bit with the allowed mask. -/
def weaponsAllowedPass (weaponsAllowed gearMask : Nat) : Bool :=
  weaponsAllowed = 0 || (weaponsAllowed &&& gearMask) != 0

/-- The Incorrect weapon. failure condition as a positive predicate. -/
def weaponGateFailure (weaponsAllowed gearMask : Nat) : Bool :=
  weaponsAllowed != 0 && (weaponsAllowed &&& gearMask) == 0

/-- Toggle gating: weapon-mask plus shield requirements only. -/
def toggleRequirementsPass (weaponsAllowed gearMask : Nat)
    (requiresShield gearShield : Bool) : Bool :=
  weaponsAllowedPass weaponsAllowed gearMask && (!requiresShield || gearShield)

/-- Passive gear gating: weapon-kind membership, armor kind, armor set kind,
excluded armor sets and the shield requirement. -/
def passiveGearHolds (req : PassiveGearRequirements) (sit : GatingSituation) : Bool :=
  (req.weaponKinds.isEmpty || req.weaponKinds.contains sit.weaponKind) &&
  (match req.armorKind with
   | none => true
   | some k => sit.armorKind = k) &&
  (match req.armorSetKind with
   | none => true
   | some k => sit.armorSetKind = k) &&
  (!req.excludedArmorSetKinds.contains sit.armorSetKind) &&
  (!req.shield || sit.hasShield)

/-- HP%-at-most condition: maxHp > 0 and hp * 100 ≤ maxHp * pct. -/
def hpAtMost (hp maxHp pct : Rat) : Bool :=
  decide (0 < maxHp) && decide (hp * 100 ≤ maxHp * pct)

/-- Condition evaluation: HP% at most (maxHp > 0 and hp * 100 ≤ maxHp * pct),
optional night/posture equalities and the standing (!seated) predicate, ANDed
over all present terms. -/
def conditionMet (cond : Option GateCondition) (sit : GatingSituation) : Bool :=
  match cond with
  | none => true
  | some c =>
      (match c.hpPercentAtMost with
       | none => true
       | some pct => hpAtMost sit.hp sit.maxHp pct) &&
      (match c.night with | none => true | some n => sit.isNight = n) &&
      (match c.seated with | none => true | some s => sit.seated = s) &&
      (match c.moving with | none => true | some m => sit.moving = m) &&
      (match c.walking with | none => true | some w => sit.walking = w) &&
      (!c.standing || !sit.seated)

/-- stats.conditional_stat_gating: passive gear requirements AND condition. -/
def statGatingHolds (req : Option PassiveGearRequirements) (cond : Option GateCondition)
    (sit : GatingSituation) : Bool :=
  (match req with | none => true | some r => passiveGearHolds r sit) && conditionMet cond sit

/-- Active command/toggle gear requirements: weapon mask, shield, charges, item
count, passive gear terms and conditions. -/
structure GearRequirements where
  weaponsAllowed : Nat
  passive : PassiveGearRequirements
  charges : Nat
  itemCount : Nat
  condition : Option GateCondition

/-- Ordered requirement checks in model order: weapon mask, shield, charges, item
count, passive gear terms, conditions. Reference check orders differ (JS Attack.js:
items -> charges -> weapon -> shield -> condition; native: charges -> weapon ->
shield -> condition -> items); this list fixes one canonical model order. -/
def gearChecks (req : GearRequirements) (sit : GatingSituation) : List (String × Bool) :=
  [ ("weapon", weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit)),
    ("shield", !req.passive.shield || sit.hasShield),
    ("charges", decide (req.charges ≤ sit.charges)),
    ("items", decide (req.itemCount ≤ sit.itemCount)),
    ("gear", passiveGearHolds req.passive sit),
    ("condition", conditionMet req.condition sit) ]

def gearRequirementsPass (req : GearRequirements) (sit : GatingSituation) : Bool :=
  (gearChecks req sit).all (fun c => c.2)

/-- First failing requirement in the model order weapon, shield, charges, items,
gear, condition; none exactly when every required term holds. The model order is
canonical, not reference-identical: JS Attack.js checks items -> charges -> weapon ->
shield -> condition, while native checks charges -> weapon -> shield -> condition ->
items. -/
def gearRequirementReason (req : GearRequirements) (sit : GatingSituation) : Option String :=
  if weaponsAllowedPass req.weaponsAllowed (gearWeaponMask sit) = false then some "weapon"
  else if (!req.passive.shield || sit.hasShield) = false then some "shield"
  else if decide (req.charges ≤ sit.charges) = false then some "charges"
  else if decide (req.itemCount ≤ sit.itemCount) = false then some "items"
  else if passiveGearHolds req.passive sit = false then some "gear"
  else if conditionMet req.condition sit = false then some "condition"
  else none

end C4Spec.Stats
