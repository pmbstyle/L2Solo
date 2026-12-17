import C4Spec.Combat
import C4Spec.Stats
import C4Spec.Rounding

namespace C4Spec.Modifiers

open C4Spec.Combat C4Spec.Stats C4Spec.Rounding

/-! # D3a round-3 modifier models

Clean-room exact-rational/abstract models for the remaining D3a modifier rules:
`damage.life_steal`, `damage.target_modifiers`, `pvp.damage_multiplier`,
`stats.situational_stat_multipliers` and `stats.effect_stat_keys`. f64 evaluation,
RNG and runtime wiring remain pinned by oracle vectors; no double-exactness is claimed. -/

/-! ## Life steal (`damage.life_steal`) -/

/-- `HitRules.absorbedHp`: percent of the target HP actually lost, floored,
capped at the attacker's missing HP, non-negative; percent <= 0 steals nothing. -/
def lifeStealHeal (percent hpDamage : Rat) (hp maxHp : Nat) : Int :=
  if percent ≤ 0 then 0
  else max 0 (min ((max 0 (maxHp - hp) : Nat) : Int) (Rat.floor (percent / 100 * max 0 hpDamage)))

/-! ## Target modifiers (`damage.target_modifiers`) -/

structure TargetHit where
  magic : Bool
  skill : Bool
  trait : String
  weaponKind : String
  race : String
  undead : Bool

structure TargetStats where
  bowWpnVuln : Rat := 1
  bluntWpnVuln : Rat := 1
  daggerWpnVuln : Rat := 1
  fireVuln : Rat := 1
  waterVuln : Rat := 1
  windVuln : Rat := 1
  earthVuln : Rat := 1
  holyVuln : Rat := 1
  darkVuln : Rat := 1

structure AttackerStats where
  pAtkUndeadMul : Rat := 1
  pAtkAnimals : Rat := 1
  pAtkMonsters : Rat := 1
  pAtkMcreatures : Rat := 1
  pAtkDragons : Rat := 1
  pAtkGiants : Rat := 1
  pAtkInsects : Rat := 1
  pAtkPlants : Rat := 1

/-- Elemental weakness stat for a magic trait (six elements; others none). -/
def elementVulnStat (trait : String) : Option String :=
  match trait with
  | "fire" => some "fireVuln"
  | "water" => some "waterVuln"
  | "wind" => some "windVuln"
  | "earth" => some "earthVuln"
  | "holy" => some "holyVuln"
  | "dark" => some "darkVuln"
  | _ => none

/-- Weapon weakness stat: trait bow / Bow weapon, Blunt/BigBlunt, Knife or a
skill with a dagger trait (bow takes precedence). -/
def weaponVulnStat (weaponKind trait : String) (skill : Bool) : Option String :=
  if trait = "bow" ∨ weaponKind = "Weapon.Bow" then some "bowWpnVuln"
  else if weaponKind = "Weapon.Blunt" ∨ weaponKind = "Weapon.BigBlunt" then some "bluntWpnVuln"
  else if weaponKind = "Weapon.Knife" ∨ (skill = true ∧ trait = "dagger") then some "daggerWpnVuln"
  else none

/-- Race bonus stat (case-insensitive); only the seven mapped races apply. -/
def raceStat (race : String) : Option String :=
  match race with
  | "animal" | "Animal" => some "pAtk-animals"
  | "beast" => some "pAtk-monsters"
  | "construct" => some "pAtk-mcreatures"
  | "dragon" => some "pAtk-dragons"
  | "giant" => some "pAtk-giants"
  | "insect" => some "pAtk-insects"
  | "plant" => some "pAtk-plants"
  | _ => none

/-- Target weakness stat lookup; absent stat is 1. -/
def targetVuln (t : TargetStats) : Option String → Rat
  | none => 1
  | some "bowWpnVuln" => t.bowWpnVuln
  | some "bluntWpnVuln" => t.bluntWpnVuln
  | some "daggerWpnVuln" => t.daggerWpnVuln
  | some "fireVuln" => t.fireVuln
  | some "waterVuln" => t.waterVuln
  | some "windVuln" => t.windVuln
  | some "earthVuln" => t.earthVuln
  | some "holyVuln" => t.holyVuln
  | some "darkVuln" => t.darkVuln
  | some _ => 1

/-- Attacker bonus stat lookup; absent stat is 1. -/
def attackerBonus (a : AttackerStats) : Option String → Rat
  | none => 1
  | some "pAtkUndeadMul" => a.pAtkUndeadMul
  | some "pAtk-animals" => a.pAtkAnimals
  | some "pAtk-monsters" => a.pAtkMonsters
  | some "pAtk-mcreatures" => a.pAtkMcreatures
  | some "pAtk-dragons" => a.pAtkDragons
  | some "pAtk-giants" => a.pAtkGiants
  | some "pAtk-insects" => a.pAtkInsects
  | some "pAtk-plants" => a.pAtkPlants
  | some _ => 1

/-- `HitRules.targetModifier`: magic hits read only the element weakness;
physical hits multiply the weapon weakness, the undead bonus and the race bonus
(each absent term is 1). -/
def targetModifier (hit : TargetHit) (target : TargetStats) (attacker : AttackerStats) : Rat :=
  if hit.magic then
    targetVuln target (elementVulnStat hit.trait)
  else
    targetVuln target (weaponVulnStat hit.weaponKind hit.trait hit.skill) *
      (if hit.undead then attacker.pAtkUndeadMul else 1) *
      attackerBonus attacker (raceStat hit.race)

/-- Round-after-modifier ordering for a hit: the modifier multiplies the raw
formula before `Math.round` (JS `jsRound`). -/
def targetAdjustedDamage (base modifier : Rat) : Int := jsRound (base * modifier)

/-! ## PvP damage multiplier (`pvp.damage_multiplier`) -/

inductive PvpChannel where
  | melee | skill | magic
  deriving DecidableEq

structure PvpStats where
  pvpPhysDmg : Option Rat := none
  pvpPhysSkillsDmg : Option Rat := none
  pvpMagicalDmg : Option Rat := none

def pvpChannelStat (s : PvpStats) : PvpChannel → Option Rat
  | .melee => s.pvpPhysDmg
  | .skill => s.pvpPhysSkillsDmg
  | .magic => s.pvpMagicalDmg

/-- Playable-vs-playable PvP multiplier: the channel stat (default 1), or 1
unless both attacker and target are playable. -/
def pvpDamageMultiplier (attackerPlayable targetPlayable : Bool) (ch : PvpChannel)
    (stats : PvpStats) : Rat :=
  if attackerPlayable = true ∧ targetPlayable = true then
    (pvpChannelStat stats ch).getD 1
  else 1

/-- Playable id threshold used by the reference (`id >= 2_000_000`). -/
def isPlayableId (id : Nat) : Bool := decide (2000000 ≤ id)

def pvpDamageMultiplierIds (attackerId targetId : Nat) (ch : PvpChannel)
    (stats : PvpStats) : Rat :=
  pvpDamageMultiplier (isPlayableId attackerId) (isPlayableId targetId) ch stats

/-- PvP-adjusted damage: `round(base * targetModifier * pvpMultiplier)` (round after both modifiers). -/
def pvpDamage (base targetModifier multiplier : Rat) : Int :=
  jsRound (base * targetModifier * multiplier)

/-! ## Situational stat multipliers (`stats.situational_stat_multipliers`) -/

structure SituationalEntry where
  position : String
  pCritRateMul : Option Rat := none
  pCritRateAdd : Option Rat := none

/-- Entries whose position matches the hit position. -/
def situationalMatched (position : String) (entries : List SituationalEntry) :
    List SituationalEntry :=
  entries.filter (fun e => e.position = position)

def situationalMulList : List SituationalEntry → Rat
  | [] => 1
  | e :: es => e.pCritRateMul.getD 1 * situationalMulList es

def situationalAddList : List SituationalEntry → Rat
  | [] => 0
  | e :: es => e.pCritRateAdd.getD 0 + situationalAddList es

/-- Product of matching pCritRateMul terms (default 1). -/
def situationalMul (position : String) (entries : List SituationalEntry) : Rat :=
  situationalMulList (situationalMatched position entries)

/-- Sum of matching pCritRateAdd terms (default 0). -/
def situationalAdd (position : String) (entries : List SituationalEntry) : Rat :=
  situationalAddList (situationalMatched position entries)

/-- Situational crit rate: `clamp(baseCrit * product(pCritRateMul) + sum(pCritRateAdd), 0, 500)`
over matching position blocks. -/
def situationalCritRate (baseCrit : Rat) (position : String)
    (entries : List SituationalEntry) : Rat :=
  clampRat (baseCrit * situationalMul position entries + situationalAdd position entries) 0 500

/-! ## Effect stat keys (`stats.effect_stat_keys`) -/

/-- The 13 trait-resistance keys accumulate additively (default 0); every other
implemented modifier key accumulates multiplicatively (default 1). -/
def isResistKey (k : String) : Bool :=
  k = "bleedResist" ∨ k = "poisonResist" ∨ k = "rootResist" ∨
  k = "sleepResist" ∨ k = "mentalResist" ∨ k = "stunResist" ∨
  k = "cancelResist" ∨ k = "fireResist" ∨ k = "waterResist" ∨
  k = "windResist" ∨ k = "earthResist" ∨ k = "holyResist" ∨
  k = "darkResist"

def foldMulKey (key : String) : List (String × Rat) → Rat
  | [] => 1
  | e :: es => (if e.1 = key then e.2 else 1) * foldMulKey key es

def foldAddKey (key : String) : List (String × Rat) → Rat
  | [] => 0
  | e :: es => (if e.1 = key then e.2 else 0) + foldAddKey key es

/-- Accumulated value of one modifier key over a source list. -/
def statKeyValue (key : String) (entries : List (String × Rat)) : Rat :=
  if isResistKey key then foldAddKey key entries else foldMulKey key entries

/-- Crit-stat aggregates: additive keys default 0, multiplicative keys default 1. -/
def isCritAddKey (k : String) : Bool :=
  k = "pCritDamageAdd" ∨ k = "mCritRateAdd"

def critStatValue (key : String) (entries : List (String × Rat)) : Rat :=
  if isCritAddKey key then foldAddKey key entries else foldMulKey key entries

/-- 33 implemented modifier keys (13 resist + 20 multiplicative). -/
def implementedModifierKeys : List String :=
  ["bleedResist", "bluntWpnVuln", "bowWpnVuln", "cancelResist", "daggerWpnVuln",
   "darkResist", "darkVuln", "earthResist", "earthVuln", "fireResist", "fireVuln",
   "holyResist", "holyVuln", "mentalResist", "pAtk-animals", "pAtk-dragons",
   "pAtk-giants", "pAtk-insects", "pAtk-mcreatures", "pAtk-monsters", "pAtk-plants",
   "pAtkUndeadMul", "poisonResist", "pvpMagicalDmg", "pvpPhysDmg", "pvpPhysSkillsDmg",
   "rootResist", "sleepResist", "stunResist", "waterResist", "waterVuln", "windResist",
   "windVuln"]

def resistKeysWithDataSource : List String :=
  ["bleedResist", "poisonResist", "rootResist", "sleepResist", "mentalResist", "stunResist"]

def resistKeysWithoutDataSource : List String :=
  ["cancelResist", "fireResist", "waterResist", "windResist", "earthResist", "holyResist", "darkResist"]

end C4Spec.Modifiers
