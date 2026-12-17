import C4Spec.Proofs.Combat
import C4Spec.Modifiers

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Modifiers

open C4Spec.Modifiers C4Spec.Combat C4Spec.Stats C4Spec.Rounding
open C4Spec.Proofs.Rewards C4Spec.Proofs.Stats C4Spec.Proofs.Combat C4Spec.Proofs.Rounding

theorem ratFloor_mono {a b : Rat} (h : a ≤ b) : Rat.floor a ≤ Rat.floor b := by
  have hb : b < (((Rat.floor b + 1 : Int) : Rat)) := (Rat.floor_lt_iff).mp (by omega)
  have ha : a < (((Rat.floor b + 1 : Int) : Rat)) := by grind
  have hlt : Rat.floor a < Rat.floor b + 1 := (Rat.floor_lt_iff).mpr ha
  omega

theorem ratFloor_of_int (n : Int) : ((n : Rat)).floor = n := by
  apply ratFloor_eq_of_bounds <;> grind

/-! ## Life steal -/

theorem lifeStealHeal_percent_nonpos {percent hpDamage : Rat} {hp maxHp : Nat}
    (h : percent ≤ 0) :
    lifeStealHeal percent hpDamage hp maxHp = 0 := by
  unfold lifeStealHeal; rw [if_pos h]

theorem lifeStealHeal_nonneg (percent hpDamage : Rat) (hp maxHp : Nat) :
    0 ≤ lifeStealHeal percent hpDamage hp maxHp := by
  unfold lifeStealHeal
  by_cases h : percent ≤ 0
  · rw [if_pos h]; grind
  · rw [if_neg h]; grind

theorem lifeStealHeal_le_missing (percent hpDamage : Rat) (hp maxHp : Nat) :
    lifeStealHeal percent hpDamage hp maxHp ≤ ((max 0 (maxHp - hp) : Nat) : Int) := by
  unfold lifeStealHeal
  by_cases h : percent ≤ 0
  · rw [if_pos h]; grind
  · rw [if_neg h]
    have hmiss : (0 : Int) ≤ ((max 0 (maxHp - hp) : Nat) : Int) := by
      exact_mod_cast Nat.zero_le _
    have hmin : min ((max 0 (maxHp - hp) : Nat) : Int)
        (Rat.floor (percent / 100 * max 0 hpDamage)) ≤ ((max 0 (maxHp - hp) : Nat) : Int) := by grind
    have hmax : max (0 : Int) (min ((max 0 (maxHp - hp) : Nat) : Int)
        (Rat.floor (percent / 100 * max 0 hpDamage))) ≤
        max (0 : Int) ((max 0 (maxHp - hp) : Nat) : Int) := by grind
    have heq : max (0 : Int) ((max 0 (maxHp - hp) : Nat) : Int) = ((max 0 (maxHp - hp) : Nat) : Int) := by grind
    rw [← heq]; exact hmax

theorem lifeStealHeal_full_hp {percent hpDamage : Rat} {hp maxHp : Nat} (h : maxHp ≤ hp) :
    lifeStealHeal percent hpDamage hp maxHp = 0 := by
  unfold lifeStealHeal
  by_cases hpct : percent ≤ 0
  · rw [if_pos hpct]
  · rw [if_neg hpct]
    have hm : (max 0 (maxHp - hp) : Nat) = 0 := by omega
    rw [hm]
    grind

theorem lifeStealHeal_zero_damage {percent : Rat} {hpDamage : Rat} {hp maxHp : Nat}
    (h : hpDamage ≤ 0) :
    lifeStealHeal percent hpDamage hp maxHp = 0 := by
  unfold lifeStealHeal
  by_cases hpct : percent ≤ 0
  · rw [if_pos hpct]
  · rw [if_neg hpct]
    have hmax : max 0 hpDamage = 0 := by grind
    rw [hmax]
    have hz : percent / 100 * (0 : Rat) = 0 := by grind
    have h0 : Rat.floor (0 : Rat) = 0 := by apply ratFloor_eq_of_bounds <;> grind
    rw [hz, h0]; grind

theorem lifeStealHeal_mono_damage {percent hpDamage1 hpDamage2 : Rat} {hp maxHp : Nat}
    (hpct : 0 < percent) (hd : hpDamage1 ≤ hpDamage2) :
    lifeStealHeal percent hpDamage1 hp maxHp ≤ lifeStealHeal percent hpDamage2 hp maxHp := by
  unfold lifeStealHeal
  rw [if_neg (by grind), if_neg (by grind)]
  have h1 : 0 ≤ percent / 100 := by grind
  have hm : max 0 hpDamage1 ≤ max 0 hpDamage2 := by grind
  have hf : Rat.floor (percent / 100 * max 0 hpDamage1) ≤
      Rat.floor (percent / 100 * max 0 hpDamage2) := by
    apply ratFloor_mono
    have := Rat.mul_le_mul_of_nonneg_left hm h1
    grind
  have hmis : min ((max 0 (maxHp - hp) : Nat) : Int)
      (Rat.floor (percent / 100 * max 0 hpDamage1)) ≤
      min ((max 0 (maxHp - hp) : Nat) : Int)
      (Rat.floor (percent / 100 * max 0 hpDamage2)) := by grind
  grind

theorem lifeStealHeal_known_values :
    lifeStealHeal 10 100 500 1000 = 10 ∧
    lifeStealHeal 10 100 950 1000 = 10 ∧
    lifeStealHeal 10 100 1000 1000 = 0 ∧
    lifeStealHeal 100 200 500 1000 = 200 ∧
    lifeStealHeal 0 100 500 1000 = 0 ∧
    lifeStealHeal (-5) 100 500 1000 = 0 ∧
    lifeStealHeal 10 0 500 1000 = 0 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · unfold lifeStealHeal
    rw [if_neg (show ¬ (10 : Rat) ≤ 0 by grind)]
    have hf : Rat.floor ((10 / 100 : Rat) * max 0 100) = 10 := by
      apply ratFloor_eq_of_bounds <;> grind
    rw [hf]; simp; grind
  · unfold lifeStealHeal
    rw [if_neg (show ¬ (10 : Rat) ≤ 0 by grind)]
    have hf : Rat.floor ((10 / 100 : Rat) * max 0 100) = 10 := by
      apply ratFloor_eq_of_bounds <;> grind
    rw [hf]; simp; grind
  · unfold lifeStealHeal
    rw [if_neg (show ¬ (10 : Rat) ≤ 0 by grind)]
    have hf : Rat.floor ((10 / 100 : Rat) * max 0 100) = 10 := by
      apply ratFloor_eq_of_bounds <;> grind
    rw [hf]; simp; grind
  · unfold lifeStealHeal
    rw [if_neg (show ¬ (100 : Rat) ≤ 0 by grind)]
    have hf : Rat.floor ((100 / 100 : Rat) * max 0 200) = 200 := by
      apply ratFloor_eq_of_bounds <;> grind
    rw [hf]; simp; grind
  · unfold lifeStealHeal; rw [if_pos (show (0 : Rat) ≤ 0 by grind)]
  · unfold lifeStealHeal; rw [if_pos (show (-5 : Rat) ≤ 0 by grind)]
  · unfold lifeStealHeal
    rw [if_neg (show ¬ (10 : Rat) ≤ 0 by grind)]
    have hz : (10 / 100 : Rat) * max 0 (0 : Rat) = 0 := by grind
    have h0 : Rat.floor (0 : Rat) = 0 := by apply ratFloor_eq_of_bounds <;> grind
    rw [hz, h0]; grind

/-! ## Target modifiers -/

def tBase : TargetStats :=
  { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5,
    waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 }

def aBase : AttackerStats :=
  { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2,
    pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 }

theorem targetModifier_magic (hit : TargetHit) (t : TargetStats) (a : AttackerStats)
    (h : hit.magic = true) :
    targetModifier hit t a = targetVuln t (elementVulnStat hit.trait) := by
  unfold targetModifier; rw [if_pos h]

theorem targetModifier_physical (hit : TargetHit) (t : TargetStats) (a : AttackerStats)
    (h : hit.magic = false) :
    targetModifier hit t a =
      targetVuln t (weaponVulnStat hit.weaponKind hit.trait hit.skill) *
        (if hit.undead then a.pAtkUndeadMul else 1) *
        attackerBonus a (raceStat hit.race) := by
  unfold targetModifier
  rw [if_neg (by simp [h])]

theorem targetVuln_default (s : Option String) : targetVuln {} s = 1 := by
  cases s with
  | none => rfl
  | some a => unfold targetVuln; split <;> rfl

theorem attackerBonus_default (s : Option String) : attackerBonus {} s = 1 := by
  cases s with
  | none => rfl
  | some a => unfold attackerBonus; split <;> rfl

theorem targetModifier_default_one (hit : TargetHit) :
    targetModifier hit {} {} = 1 := by
  unfold targetModifier
  by_cases h : hit.magic = true
  · rw [if_pos h]; exact targetVuln_default _
  · rw [if_neg h]
    rw [targetVuln_default, attackerBonus_default]
    split <;> simp

theorem elementVulnStat_known :
    elementVulnStat "fire" = some "fireVuln" ∧
    elementVulnStat "water" = some "waterVuln" ∧
    elementVulnStat "wind" = some "windVuln" ∧
    elementVulnStat "earth" = some "earthVuln" ∧
    elementVulnStat "holy" = some "holyVuln" ∧
    elementVulnStat "dark" = some "darkVuln" ∧
    elementVulnStat "buff" = none ∧ elementVulnStat "physical" = none ∧
    elementVulnStat "" = none := by
  unfold elementVulnStat; decide

theorem weaponVulnStat_known :
    weaponVulnStat "Weapon.Bow" "" false = some "bowWpnVuln" ∧
    weaponVulnStat "Weapon.Sword" "bow" true = some "bowWpnVuln" ∧
    weaponVulnStat "Weapon.Sword" "bow" false = some "bowWpnVuln" ∧
    weaponVulnStat "Weapon.Blunt" "bow" true = some "bowWpnVuln" ∧
    weaponVulnStat "Weapon.Blunt" "" false = some "bluntWpnVuln" ∧
    weaponVulnStat "Weapon.BigBlunt" "" false = some "bluntWpnVuln" ∧
    weaponVulnStat "Weapon.Knife" "" false = some "daggerWpnVuln" ∧
    weaponVulnStat "Weapon.Sword" "dagger" true = some "daggerWpnVuln" ∧
    weaponVulnStat "Weapon.Sword" "dagger" false = none ∧
    weaponVulnStat "Weapon.Dual" "" false = none ∧
    weaponVulnStat "Weapon.Pole" "" false = none ∧
    weaponVulnStat "Weapon.Unarmed" "" false = none ∧
    weaponVulnStat "" "" false = none := by
  unfold weaponVulnStat; decide

theorem raceStat_known :
    raceStat "animal" = some "pAtk-animals" ∧
    raceStat "beast" = some "pAtk-monsters" ∧
    raceStat "construct" = some "pAtk-mcreatures" ∧
    raceStat "dragon" = some "pAtk-dragons" ∧
    raceStat "giant" = some "pAtk-giants" ∧
    raceStat "insect" = some "pAtk-insects" ∧
    raceStat "plant" = some "pAtk-plants" ∧
    raceStat "Animal" = some "pAtk-animals" ∧
    raceStat "humanoid" = none ∧ raceStat "demonic" = none ∧
    raceStat "castle_guard" = none ∧ raceStat "human" = none ∧
    raceStat "" = none := by
  unfold raceStat; decide

theorem targetModifier_known_values :
    targetModifier { magic := true, skill := true, trait := "fire", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 6/5 ∧
    targetModifier { magic := true, skill := true, trait := "water", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 13/10 ∧
    targetModifier { magic := true, skill := true, trait := "wind", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 7/10 ∧
    targetModifier { magic := true, skill := true, trait := "earth", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 11/10 ∧
    targetModifier { magic := true, skill := true, trait := "holy", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 7/5 ∧
    targetModifier { magic := true, skill := true, trait := "dark", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 9/10 ∧
    targetModifier { magic := true, skill := true, trait := "buff", weaponKind := "Weapon.Sword", race := "", undead := false } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 1 ∧
    targetModifier { magic := true, skill := true, trait := "physical", weaponKind := "Weapon.Sword", race := "", undead := false } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 1 ∧
    targetModifier { magic := true, skill := true, trait := "", weaponKind := "Weapon.Sword", race := "", undead := false } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 1 ∧
    targetModifier { magic := true, skill := true, trait := "fire", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5, waterVuln := 13/10, windVuln := 7/10, earthVuln := 11/10, holyVuln := 7/5, darkVuln := 9/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 6/5 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Bow", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1/2 ∧
    targetModifier { magic := false, skill := true, trait := "bow", weaponKind := "Weapon.Sword", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1/2 ∧
    targetModifier { magic := false, skill := false, trait := "bow", weaponKind := "Weapon.Sword", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Blunt", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 11/10 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.BigBlunt", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 11/10 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Knife", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 7/10 ∧
    targetModifier { magic := false, skill := true, trait := "dagger", weaponKind := "Weapon.Sword", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 7/10 ∧
    targetModifier { magic := false, skill := false, trait := "dagger", weaponKind := "Weapon.Sword", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Dual", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Pole", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Unarmed", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1 ∧
    targetModifier { magic := false, skill := true, trait := "bow", weaponKind := "Weapon.Blunt", race := "", undead := false } { bowWpnVuln := 1/2, bluntWpnVuln := 11/10, daggerWpnVuln := 7/10, fireVuln := 6/5 } {} = 1/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "animal", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "beast", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "construct", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "dragon", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "giant", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "insect", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "plant", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "humanoid", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "demonic", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "castle_guard", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "human", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "Animal", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 3/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "animal", undead := true } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 39/20 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "undead", undead := true } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 13/10 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "undead", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2, pAtkMonsters := 3/2, pAtkMcreatures := 3/2, pAtkDragons := 3/2, pAtkGiants := 3/2, pAtkInsects := 3/2, pAtkPlants := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Knife", race := "animal", undead := true } { daggerWpnVuln := 7/10 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 273/200 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Bow", race := "animal", undead := true } { bowWpnVuln := 1/2 } { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 39/40 ∧
    targetModifier { magic := true, skill := true, trait := "fire", weaponKind := "Weapon.Sword", race := "animal", undead := true } { fireVuln := 6/5 } { pAtkUndeadMul := 13/10 } = 6/5 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Blunt", race := "undead", undead := true } { holyVuln := 6/5, bluntWpnVuln := 11/10 } { pAtkUndeadMul := 13/10 } = 143/100 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "undead", undead := true } { holyVuln := 6/5, bluntWpnVuln := 11/10 } { pAtkUndeadMul := 13/10 } = 13/10 ∧
    targetModifier { magic := true, skill := true, trait := "holy", weaponKind := "Weapon.Sword", race := "undead", undead := true } { holyVuln := 6/5, bluntWpnVuln := 11/10 } { pAtkUndeadMul := 13/10 } = 6/5 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Bow", race := "construct", undead := false } { windVuln := 23/20, bowWpnVuln := 11/10 } {} = 11/10 ∧
    targetModifier { magic := true, skill := true, trait := "wind", weaponKind := "Weapon.Sword", race := "construct", undead := false } { windVuln := 23/20, bowWpnVuln := 11/10 } {} = 23/20 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Bow", race := "beast", undead := false } { bowWpnVuln := 1/2 } { pAtkMonsters := 3/2 } = 3/4 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Bow", race := "humanoid", undead := false } { bowWpnVuln := 1/2 } {} = 1/2 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "undead", undead := true } { holyVuln := 6/5 } { pAtkUndeadMul := 13/10 } = 13/10 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "undead", undead := true } { holyVuln := 6/5 } { pAtkUndeadMul := 13/10 } = 13/10 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "fairy", undead := false } {} { pAtkUndeadMul := 13/10, pAtkAnimals := 3/2 } = 1 ∧
    targetModifier { magic := false, skill := false, trait := "", weaponKind := "Weapon.Sword", race := "insect", undead := false } { fireVuln := 23/20 } { pAtkInsects := 3/2 } = 3/2 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (simp [targetModifier, targetVuln, attackerBonus, elementVulnStat, weaponVulnStat, raceStat] <;> grind)

theorem targetAdjustedDamage_spec (base modifier : Rat) :
    targetAdjustedDamage base modifier = jsRound (base * modifier) := rfl

theorem targetAdjustedDamage_one (base : Rat) : targetAdjustedDamage base 1 = jsRound base := by
  unfold targetAdjustedDamage; rw [show base * 1 = base by grind]

theorem targetAdjustedDamage_round_after_reorder (base targetModifier multiplier : Rat) :
    pvpDamage base targetModifier multiplier = jsRound (base * (targetModifier * multiplier)) := by
  unfold pvpDamage; congr 1; grind

theorem pvpDamage_multiplier_one (base targetModifier : Rat) :
    pvpDamage base targetModifier 1 = targetAdjustedDamage base targetModifier := by
  unfold pvpDamage targetAdjustedDamage; rw [show base * targetModifier * 1 = base * targetModifier by grind]

/-! ## PvP damage multiplier -/

theorem pvpDamageMultiplier_not_playable {a t : Bool} {ch : PvpChannel} {stats : PvpStats}
    (h : ¬ (a = true ∧ t = true)) :
    pvpDamageMultiplier a t ch stats = 1 := by
  unfold pvpDamageMultiplier; rw [if_neg h]

theorem pvpDamageMultiplier_playable {ch : PvpChannel} {stats : PvpStats} :
    pvpDamageMultiplier true true ch stats = (pvpChannelStat stats ch).getD 1 := by
  unfold pvpDamageMultiplier; rw [if_pos (by decide)]

theorem pvpDamageMultiplier_default_one {a t : Bool} {ch : PvpChannel} {stats : PvpStats}
    (h : pvpChannelStat stats ch = none) :
    pvpDamageMultiplier a t ch stats = 1 := by
  unfold pvpDamageMultiplier
  by_cases hc : a = true ∧ t = true
  · rw [if_pos hc]; simp [h]
  · rw [if_neg hc]

theorem pvpDamageMultiplier_nonneg {a t : Bool} {ch : PvpChannel} {stats : PvpStats}
    (h : ∀ v, pvpChannelStat stats ch = some v → 0 ≤ v) :
    0 ≤ pvpDamageMultiplier a t ch stats := by
  unfold pvpDamageMultiplier
  by_cases hc : a = true ∧ t = true
  · rw [if_pos hc]
    cases hs : pvpChannelStat stats ch with
    | none => grind
    | some v => simp; exact h v hs
  · rw [if_neg hc]; grind

theorem isPlayableId_known :
    isPlayableId 1999999 = false ∧ isPlayableId 2000000 = true ∧
    isPlayableId 2100000 = true ∧ isPlayableId 2200000 = true := by
  unfold isPlayableId; decide

theorem pvpDamageMultiplierIds_known_values :
    pvpDamageMultiplierIds 2000000 2100000 .melee { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 21/20 ∧
    pvpDamageMultiplierIds 2000000 2100000 .skill { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 53/50 ∧
    pvpDamageMultiplierIds 2000000 2100000 .magic { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 107/100 ∧
    pvpDamageMultiplierIds 1000000 2100000 .melee { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 2000000 1000000 .melee { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 1000000 1000000 .melee { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 1000000 2100000 .skill { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 2000000 1000000 .skill { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 1000000 1000000 .skill { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 1000000 2100000 .magic { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 2000000 1000000 .magic { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 1000000 1000000 .magic { pvpPhysDmg := some (21/20), pvpPhysSkillsDmg := some (53/50), pvpMagicalDmg := some (107/100) } = 1 ∧
    pvpDamageMultiplierIds 2000000 2100000 .melee { pvpPhysDmg := some (1), pvpPhysSkillsDmg := some (1), pvpMagicalDmg := some (1) } = 1 ∧
    pvpDamageMultiplierIds 2000000 2100000 .melee { pvpPhysDmg := some (1071/1000), pvpPhysSkillsDmg := some (21/20), pvpMagicalDmg := some (21/20) } = 1071/1000 ∧
    pvpDamageMultiplierIds 2000000 2100000 .skill {} = 1 ∧
    pvpDamageMultiplierIds 1999999 2000000 .melee { pvpPhysDmg := some (21/20) } = 1 ∧
    pvpDamageMultiplierIds 2000000 2100000 .melee { pvpPhysDmg := some (21/20) } = 21/20 ∧
    pvpDamageMultiplierIds 2100000 2200000 .melee { pvpPhysDmg := some (21/20) } = 21/20 ∧
    pvpDamageMultiplierIds 2000000 1999999 .melee { pvpPhysDmg := some (21/20) } = 1 := by
  refine ⟨?_, ?_⟩ <;> (simp [pvpDamageMultiplierIds, pvpDamageMultiplier, pvpChannelStat, isPlayableId] <;> grind)

/-! ## Situational stat multipliers -/

theorem situationalCritRate_bounds (baseCrit : Rat) (position : String)
    (entries : List SituationalEntry) :
    0 ≤ situationalCritRate baseCrit position entries ∧
      situationalCritRate baseCrit position entries ≤ 500 := by
  unfold situationalCritRate
  exact clampRat_bounds _ 0 500 (by grind)

theorem situationalCritRate_mono_base {b1 b2 : Rat} {position : String}
    {entries : List SituationalEntry} (hb : b1 ≤ b2)
    (hm : 0 ≤ situationalMul position entries) :
    situationalCritRate b1 position entries ≤ situationalCritRate b2 position entries := by
  unfold situationalCritRate
  have hprod := Rat.mul_le_mul_of_nonneg_right hb hm
  have h : b1 * situationalMul position entries + situationalAdd position entries ≤
      b2 * situationalMul position entries + situationalAdd position entries := by grind
  exact clampRat_mono (by grind) h

theorem situationalCritRate_no_match (baseCrit : Rat) (position : String)
    (entries : List SituationalEntry) (h : situationalMatched position entries = []) :
    situationalCritRate baseCrit position entries = clampRat baseCrit 0 500 := by
  unfold situationalCritRate situationalMul situationalAdd
  rw [h]
  simp only [situationalMulList, situationalAddList]
  grind

theorem situationalCritRate_eq_of_mem {baseCrit : Rat} {position : String}
    {entries : List SituationalEntry}
    (h1 : 0 ≤ baseCrit * situationalMul position entries + situationalAdd position entries)
    (h2 : baseCrit * situationalMul position entries + situationalAdd position entries ≤ 500) :
    situationalCritRate baseCrit position entries =
      baseCrit * situationalMul position entries + situationalAdd position entries := by
  unfold situationalCritRate; exact clampRat_eq_of_mem h1 h2

theorem situationalCritRate_eq_high_of_ge {baseCrit : Rat} {position : String}
    {entries : List SituationalEntry}
    (h : 500 ≤ baseCrit * situationalMul position entries + situationalAdd position entries) :
    situationalCritRate baseCrit position entries = 500 := by
  unfold situationalCritRate; exact clampRat_eq_high (by grind) h

theorem situationalCritRate_mul_known_values :
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (171/100) }] = 171 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (167/100) }] = 167 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (163/100) }] = 163 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (8/5) }] = 160 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (39/25) }] = 156 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (153/100) }] = 153 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (3/2) }] = 150 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (147/100) }] = 147 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (29/20) }] = 145 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (71/50) }] = 142 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (7/5) }] = 140 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (137/100) }] = 137 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (137/100) }] = 137 ∧
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateMul := some (137/100) }] = 137 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    (unfold situationalCritRate
     rw [clampRat_eq_of_mem
       (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)
       (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)]
     simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)

theorem situationalCritRate_add_known :
    situationalCritRate 100 "behind" [{ position := "behind", pCritRateAdd := some (220) }] = 320 := by
  unfold situationalCritRate
  rw [clampRat_eq_of_mem
    (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)
    (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)]
  simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList]
  grind

theorem situationalCritRate_no_match_known :
    situationalCritRate 100 "front" [{ position := "behind", pCritRateMul := some (171 / 100) }] = 100 := by
  unfold situationalCritRate
  rw [clampRat_eq_of_mem
    (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)
    (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)]
  simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList]
  grind

theorem situationalCritRate_clamp_known :
    situationalCritRate 400 "behind" [{ position := "behind", pCritRateMul := some (2) },
      { position := "behind", pCritRateAdd := some (220) }] = 500 := by
  unfold situationalCritRate
  rw [clampRat_eq_high (by grind)
    (by simp [situationalMul, situationalAdd, situationalMatched, situationalMulList, situationalAddList] <;> grind)]

/-! ## Effect stat keys -/

def entriesMul : List (String × Rat) := [("pAtkUndeadMul", 13/10), ("pAtkUndeadMul", 6/5), ("pAtk-animals", 3/2), ("pAtk-monsters", 3/2), ("pAtk-mcreatures", 3/2), ("pAtk-dragons", 3/2), ("pAtk-giants", 3/2), ("pAtk-insects", 3/2), ("pAtk-plants", 3/2), ("bowWpnVuln", 21/25), ("bowWpnVuln", 1/2), ("bluntWpnVuln", 11/10), ("daggerWpnVuln", 7/10), ("fireVuln", 6/5), ("waterVuln", 13/10), ("windVuln", 7/5), ("earthVuln", 3/2), ("holyVuln", 4/5), ("darkVuln", 9/10), ("pvpPhysDmg", 21/20), ("pvpPhysDmg", 51/50), ("pvpPhysSkillsDmg", 21/20), ("pvpMagicalDmg", 21/20)]

def entriesAdd : List (String × Rat) := [("bleedResist", 30), ("bleedResist", 10), ("poisonResist", 40), ("rootResist", 50), ("sleepResist", 60), ("mentalResist", 70), ("stunResist", 20), ("cancelResist", 5), ("fireResist", 15), ("waterResist", 16), ("windResist", 17), ("earthResist", 18), ("holyResist", 19), ("darkResist", 20)]

def critEntries1 : List (String × Rat) := [("pCritDamageMul", 23/20), ("pCritDamageAdd", 609)]
def critEntries2 : List (String × Rat) := [("mCritRateMul", 4), ("mCritRateMul", 2)]
def critEntries3 : List (String × Rat) := [("pCritDamageAdd", 609), ("pCritDamageAdd", 1941/10)]
def critEntries4 : List (String × Rat) := [("mCritRateMul", 4), ("mCritRateAdd", 10)]

theorem foldMulKey_nil (key : String) : foldMulKey key [] = 1 := rfl

theorem foldAddKey_nil (key : String) : foldAddKey key [] = 0 := rfl

theorem foldMulKey_nonneg (key : String) :
    ∀ (entries : List (String × Rat)), (∀ e ∈ entries, 0 ≤ e.2) → 0 ≤ foldMulKey key entries
  | [], _ => by simp [foldMulKey] <;> grind
  | e :: es, h => by
      change 0 ≤ (if e.1 = key then e.2 else 1) * foldMulKey key es
      by_cases hk : e.1 = key
      · rw [if_pos hk]
        exact Rat.mul_nonneg (h e (by simp)) (foldMulKey_nonneg key es (fun x hx => h x (by simp [hx])))
      · rw [if_neg hk]
        simpa using foldMulKey_nonneg key es (fun x hx => h x (by simp [hx]))

theorem foldAddKey_nonneg (key : String) :
    ∀ (entries : List (String × Rat)), (∀ e ∈ entries, 0 ≤ e.2) → 0 ≤ foldAddKey key entries
  | [], _ => by simp [foldAddKey] <;> grind
  | e :: es, h => by
      change 0 ≤ (if e.1 = key then e.2 else 0) + foldAddKey key es
      by_cases hk : e.1 = key
      · rw [if_pos hk]
        have h1 : 0 ≤ e.2 := h e (by simp)
        have h2 := foldAddKey_nonneg key es (fun x hx => h x (by simp [hx]))
        grind
      · rw [if_neg hk]
        have h2 := foldAddKey_nonneg key es (fun x hx => h x (by simp [hx]))
        grind

theorem statKeyValue_nil (key : String) :
    statKeyValue key [] = if isResistKey key then 0 else 1 := by
  unfold statKeyValue
  by_cases h : isResistKey key = true <;> simp [h, foldAddKey_nil, foldMulKey_nil]

theorem statKeyValue_nonneg (key : String) (entries : List (String × Rat))
    (h : ∀ e ∈ entries, 0 ≤ e.2) : 0 ≤ statKeyValue key entries := by
  unfold statKeyValue
  by_cases hr : isResistKey key = true
  · rw [if_pos hr]; exact foldAddKey_nonneg key entries h
  · rw [if_neg hr]; exact foldMulKey_nonneg key entries h

theorem critStatValue_nil (key : String) :
    critStatValue key [] = if isCritAddKey key then 0 else 1 := by
  unfold critStatValue
  by_cases h : isCritAddKey key = true <;> simp [h, foldAddKey_nil, foldMulKey_nil]

theorem implementedModifierKeys_count :
    implementedModifierKeys.length = 33 ∧
    (implementedModifierKeys.filter isResistKey).length = 13 ∧
    (implementedModifierKeys.filter (fun k => !isResistKey k)).length = 20 := by
  unfold implementedModifierKeys isResistKey; decide

theorem resistKeyLists_count :
    resistKeysWithDataSource.length = 6 ∧ resistKeysWithoutDataSource.length = 7 ∧
    (resistKeysWithDataSource ++ resistKeysWithoutDataSource).length = 13 := by
  unfold resistKeysWithDataSource resistKeysWithoutDataSource; decide

theorem statKeyValue_known_values :
    statKeyValue "pAtkUndeadMul" entriesMul = 39/25 ∧
    statKeyValue "pAtk-animals" entriesMul = 3/2 ∧
    statKeyValue "pAtk-monsters" entriesMul = 3/2 ∧
    statKeyValue "pAtk-mcreatures" entriesMul = 3/2 ∧
    statKeyValue "pAtk-dragons" entriesMul = 3/2 ∧
    statKeyValue "pAtk-giants" entriesMul = 3/2 ∧
    statKeyValue "pAtk-insects" entriesMul = 3/2 ∧
    statKeyValue "pAtk-plants" entriesMul = 3/2 ∧
    statKeyValue "bowWpnVuln" entriesMul = 21/50 ∧
    statKeyValue "bluntWpnVuln" entriesMul = 11/10 ∧
    statKeyValue "daggerWpnVuln" entriesMul = 7/10 ∧
    statKeyValue "fireVuln" entriesMul = 6/5 ∧
    statKeyValue "waterVuln" entriesMul = 13/10 ∧
    statKeyValue "windVuln" entriesMul = 7/5 ∧
    statKeyValue "earthVuln" entriesMul = 3/2 ∧
    statKeyValue "holyVuln" entriesMul = 4/5 ∧
    statKeyValue "darkVuln" entriesMul = 9/10 ∧
    statKeyValue "pvpPhysDmg" entriesMul = 1071/1000 ∧
    statKeyValue "pvpPhysSkillsDmg" entriesMul = 21/20 ∧
    statKeyValue "pvpMagicalDmg" entriesMul = 21/20 := by
  refine ⟨?_, ?_⟩ <;> (simp [statKeyValue, isResistKey, foldMulKey, foldAddKey, entriesMul] <;> grind)

theorem statKeyValue_add_known_values :
    statKeyValue "bleedResist" entriesAdd = 40 ∧
    statKeyValue "poisonResist" entriesAdd = 40 ∧
    statKeyValue "rootResist" entriesAdd = 50 ∧
    statKeyValue "sleepResist" entriesAdd = 60 ∧
    statKeyValue "mentalResist" entriesAdd = 70 ∧
    statKeyValue "stunResist" entriesAdd = 20 ∧
    statKeyValue "cancelResist" entriesAdd = 5 ∧
    statKeyValue "fireResist" entriesAdd = 15 ∧
    statKeyValue "waterResist" entriesAdd = 16 ∧
    statKeyValue "windResist" entriesAdd = 17 ∧
    statKeyValue "earthResist" entriesAdd = 18 ∧
    statKeyValue "holyResist" entriesAdd = 19 ∧
    statKeyValue "darkResist" entriesAdd = 20 := by
  refine ⟨?_, ?_⟩ <;> (simp [statKeyValue, isResistKey, foldMulKey, foldAddKey, entriesAdd] <;> grind)

theorem critStatValue_known_values :
    critStatValue "pCritDamageMul" critEntries1 = 23/20 ∧
    critStatValue "pCritDamageAdd" critEntries1 = 609 ∧
    critStatValue "mCritRateMul" critEntries1 = 1 ∧
    critStatValue "mCritRateAdd" critEntries1 = 0 ∧
    critStatValue "pCritDamageMul" critEntries2 = 1 ∧
    critStatValue "pCritDamageAdd" critEntries2 = 0 ∧
    critStatValue "mCritRateMul" critEntries2 = 8 ∧
    critStatValue "mCritRateAdd" critEntries2 = 0 ∧
    critStatValue "pCritDamageMul" critEntries3 = 1 ∧
    critStatValue "pCritDamageAdd" critEntries3 = 8031/10 ∧
    critStatValue "mCritRateMul" critEntries3 = 1 ∧
    critStatValue "mCritRateAdd" critEntries3 = 0 ∧
    critStatValue "pCritDamageMul" critEntries4 = 1 ∧
    critStatValue "pCritDamageAdd" critEntries4 = 0 ∧
    critStatValue "mCritRateMul" critEntries4 = 4 ∧
    critStatValue "mCritRateAdd" critEntries4 = 10 := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> (simp [critStatValue, isCritAddKey, foldMulKey, foldAddKey, critEntries1, critEntries2, critEntries3, critEntries4] <;> grind)

end C4Spec.Proofs.Modifiers
