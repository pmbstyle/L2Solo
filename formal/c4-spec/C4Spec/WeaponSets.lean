import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 weapon-SA passives/procs and armor-set bonus specification

Clean-room model of the D3b weapon-SA and armor-set rules from pre-cutover
C4WeaponSA.js, C4ArmorSets.js, HitRules.js and the weapon_sa / armor_sets data:

* SA passives: named catalog, PvP multipliers, HP_DRAIN/absorbDam correction
  (id 6584 adds absorbDam 3; 6591/6598 inline 3), passive skill passthrough,
  minEnchantLevel conditional stat gate and inline-over-passive stat merge;
* SA procs (rng-roll): strict proc chance roll, critical-drain capped heal,
  HP-drain 3% of actual damage, Critical Anger +248 / 12 HP cost above 12 HP,
  and Branch of Mother Tree magic proc (30% chance, extra magic damage);
* armor sets: 8 sampled sets with chest/legs/head parts and optional shield
  piece selecting the shield skill; activation predicate, monotonicity,
  shield-required/shield-skill selection, reflectDam/absorbDam set stats and
  the bow weapon-kind conditional marker.

The full weapon_sa catalog (443 rows), 36 procs, 45 armor sets and f64 stat
assembly are vector/runtime-pinned (issues 329/330); no native proc/collector
runs yet for the gap branches. -/

namespace C4Spec.WeaponSets

/-! ## Weapon SA passives -/

def saNames : List (Nat × String) :=
  [ (6584, "Basalt Battlehammer - HP Drain"),
    (6591, "Angel Slayer - HP Drain"),
    (6598, "Dragon Hunter Axe - HP Drain"),
    (4681, "Stormbringer - Critical Anger"),
    (4688, "Katana - Critical Damage"),
    (5606, "Branch of The Mother Tree - Magic Damage"),
    (4824, "Eminence Bow - Cheap Shot"),
    (2523, "Saber*Sword of Revolution"),
    (2554, "Crimson Sword*Elven Long Sword") ]

def saName (selfId : Nat) : Option String :=
  (saNames.find? (fun p => p.1 == selfId)).map (fun p => p.2)

def hpDrainIds : List Nat := [6584, 6591, 6598]

/-- JS HP_DRAIN correction: id 6584 adds absorbDam 3 (data row has no inline value). -/
def hpDrainCorrection (selfId : Nat) : Nat :=
  if selfId = 6584 then 3 else 0

def hpDrainCorrectionApplied (selfId : Nat) : Bool :=
  selfId == 6584

def saInlineAbsorbDam : Nat → Option Nat
  | 6591 => some 3
  | 6598 => some 3
  | _ => none

def effectiveAbsorbDam (selfId : Nat) : Nat :=
  match saInlineAbsorbDam selfId with
  | some v => v
  | none => hpDrainCorrection selfId

/-- PvP damage multipliers: HP Drain weapons and Branch of Mother Tree are +5%. -/
def saPvpMul (selfId : Nat) : Rat :=
  if selfId = 6584 ∨ selfId = 6591 ∨ selfId = 6598 ∨ selfId = 5606 then 21 / 20 else 1

/-- Passive equipment skill carried by the SA (skill id, level). -/
def saPassiveSkill : Nat → Option (Nat × Nat)
  | 4681 => some (3026, 1)
  | 4688 => some (3023, 2)
  | 5606 => some (3552, 1)
  | _ => none

/-- Conditional stat gate minEnchantLevel (only sampled id 2554). -/
def saConditionalMinEnchant : Nat → Option Nat
  | 2554 => some 4
  | _ => none

def saConditionalAdd (selfId enchantLevel : Nat) : Nat :=
  match saConditionalMinEnchant selfId with
  | some m => if m ≤ enchantLevel then 2 else 0
  | none => 0

/-- Inline-over-passive stat merge: passive entries whose key is overridden
    by an inline entry are dropped; inline entries are appended. -/
def mergeStats {α : Type} (passive inline : List (String × α)) : List (String × α) :=
  passive.filter (fun p => !(inline.any (fun q => q.1 == p.1))) ++ inline

/-! ## Weapon SA procs (RNG) -/

/-- Strict proc chance: roll * 100 < chance (equal does not proc). -/
def procTriggers (chance : Nat) (roll : Rat) : Bool :=
  decide (roll * 100 < chance)

/-- Critical Drain heal: min(damage, drain, missing HP). -/
def criticalDrainHeal (hp maxHp hpDamage critDrain : Nat) : Nat :=
  min (min hpDamage critDrain) (maxHp - hp)

/-- HP Drain: 3% of actual melee HP damage (CP excluded), floored. -/
def hpDrain3Pct (damage : Nat) : Nat :=
  damage * 3 / 100

/-- Critical Anger: Stormbringer adds 248 attack above 12 HP and costs 12 HP. -/
def criticalAngerAdd (weaponId hp : Nat) : Nat :=
  if weaponId = 4681 ∧ 12 < hp then 248 else 0

def criticalAngerCost (weaponId hp : Nat) : Nat :=
  if weaponId = 4681 ∧ 12 < hp then 12 else 0

def criticalAngerHpAfter (weaponId hp : Nat) : Nat :=
  hp - criticalAngerCost weaponId hp

/-- Branch of Mother Tree (5606) on-cast chance and extra magic damage. -/
def magicProcChance (weaponId : Nat) : Nat :=
  if weaponId = 5606 then 30 else 0

/-- Extra magic proc damage 91 * sqrt(mAtk) * power / mDef; `root` is sqrt(mAtk)
    (pinned by vectors: root = 10 for mAtk = 100). -/
def magicProcExtra (root power mDef : Rat) : Rat :=
  91 * root * power / mDef

/-! ## Special Ability: Magic Paralyze (skills 3075 / 3079) -/

/- C4 skill data abnormal_time for 3075/3079: 120 seconds (unit-calibrated
   against 1068/1257 abnormal_time 1200 = 20 min and 1201 = 30 s). -/
def magicParalyzeAbnormalTimeMs : Nat := 120000

/- C4 skill data activate_rate for 3075/3079. -/
def magicParalyzeActivateRate : Nat := 20

/- C4 skill data lv_bonus_rate for 3075/3079. -/
def magicParalyzeLvBonusRate : Nat := 1

/- Skill levels and magic levels: 3075 L1-2 (ML 64/67); 3079 L1-6
   (ML 46/49/52/55/28/61). 4270 has no Magic Paralyze entry. -/
def magicParalyzeSkillLevels : Nat → Option (List (Nat × Nat))
  | 3075 => some [(1, 64), (2, 67)]
  | 3079 => some [(1, 46), (2, 49), (3, 52), (4, 55), (5, 28), (6, 61)]
  | _ => none

/- C4 item data (and public Mobius C4 item XML) proc bindings:
   itemId -> (skillId, level, chance%). Elemental Sword 5639 -> 3075-1 5%;
   Homunkulus's Sword 6315 and Inferno Staff 7718 -> 3079-3 5%. -/
def magicParalyzeItemBindings : Nat → Option (Nat × Nat × Nat)
  | 5639 => some (3075, 1, 5)
  | 6315 => some (3079, 3, 5)
  | 7718 => some (3079, 3, 5)
  | _ => none

/-! ## Armor set bonuses -/

structure ArmorSet where
  name : String
  chest : Nat
  legs : Nat
  head : Nat
  skillId : Nat
  shield : Nat := 0
  shieldSkillId : Nat := 0
  deriving DecidableEq, Repr

/-- Sampled armor sets (8 of the 45-row table; full catalog vector-pinned). -/
def armorSets : List ArmorSet :=
  [ { name := "Wooden Breastplate Set", chest := 23, legs := 2386, head := 43, skillId := 3500 },
    { name := "Devotion Robe Set", chest := 1101, legs := 1104, head := 44, skillId := 3501 },
    { name := "Mithril Breastplate Set", chest := 58, legs := 59, head := 47, skillId := 3502,
      shield := 628, shieldSkillId := 3543 },
    { name := "Reinforced Leather Set", chest := 394, legs := 416, head := 2422, skillId := 3503 },
    { name := "Knowledge Set", chest := 436, legs := 469, head := 2447, skillId := 3504 },
    { name := "Manticore Skin Set", chest := 395, legs := 417, head := 2424, skillId := 3505 },
    { name := "Brigandine Set", chest := 352, legs := 2378, head := 2411, skillId := 3506,
      shield := 2493, shieldSkillId := 3544 },
    { name := "Mithril Robe Set", chest := 437, legs := 470, head := 2450, skillId := 3507 } ]

def lookupSetByName (name : String) : Option ArmorSet :=
  armorSets.find? (fun s => s.name == name)

def requiredParts (s : ArmorSet) : List Nat :=
  [s.chest, s.legs, s.head]

/-- Set activation: every required body part is equipped (shield optional). -/
def setActive (s : ArmorSet) (equipped : List Nat) : Bool :=
  (requiredParts s).all (fun p => decide (p ∈ equipped))

def activeSets (equipped : List Nat) : List ArmorSet :=
  armorSets.filter (fun s => setActive s equipped)

/-- Shield piece required for the shield-skill variant (0 when absent). -/
def shieldRequired (s : ArmorSet) (equipped : List Nat) : Nat :=
  if s.shield ≠ 0 ∧ s.shield ∈ equipped then s.shield else 0

/-- Shield skill selected when the shield piece is equipped, else 0. -/
def shieldSkillSelected (s : ArmorSet) (equipped : List Nat) : Nat :=
  if s.shield ≠ 0 ∧ s.shield ∈ equipped then s.shieldSkillId else 0

def reflectDamOfSet : Nat → Nat
  | 3551 => 5 | _ => 0

def absorbDamOfSet : Nat → Nat
  | 3538 => 3 | _ => 0

/-- Conditional set blocks keyed by worn weapon kind (bow bonus example). -/
def setWeaponConditionalApplies (weaponKind : String) : Bool :=
  weaponKind == "Weapon.Bow"

end C4Spec.WeaponSets
