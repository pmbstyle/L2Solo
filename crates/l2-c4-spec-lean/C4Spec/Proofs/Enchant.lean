import C4Spec.Enchant

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Enchant

open C4Spec.Enchant C4Spec.Items

/-! Clean-room proofs for the D2 enchant target, chance, safe-zone and crystal
    rules. Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem enchantScrollCatalog_size : enchantScrolls.length = 30 := by decide

theorem resolveEnchantScroll_known_values :
    resolveEnchantScroll 729 = some { grade := .a, target := .weapon, scrollType := .normal } ∧
      resolveEnchantScroll 955 = some { grade := .d, target := .weapon, scrollType := .normal } ∧
      resolveEnchantScroll 6578 = some { grade := .s, target := .armor, scrollType := .blessed } ∧
      resolveEnchantScroll 962 = some { grade := .s, target := .armor, scrollType := .crystal } ∧
      resolveEnchantScroll 57 = none ∧ resolveEnchantScroll 728 = none := by decide

theorem scrollTargetMatches_known_values :
    scrollTargetMatches .weapon .weapon = true ∧
      scrollTargetMatches .weapon .armor = false ∧
      scrollTargetMatches .armor .armor = true ∧
      scrollTargetMatches .armor .weapon = false ∧
      scrollTargetMatches .accessory .armor = true ∧
      scrollTargetMatches .accessory .weapon = false := by decide

theorem validTarget_weapon_requires_weapon_scroll (grade : EnchantGrade) (selfId amount : Nat) :
    validTarget .weapon .armor grade grade selfId amount = false := by
  unfold validTarget scrollTargetMatches
  simp

theorem validTarget_armor_requires_armor_scroll (selfId amount : Nat) :
    validTarget .armor .weapon .a .a selfId amount = false := by
  unfold validTarget scrollTargetMatches
  simp

theorem validTarget_accepts_matching (selfId amount : Nat) (hrod : isFishingRod selfId = false)
    (hhero : isHeroWeapon selfId = false) (hamount : amount = 1) :
    validTarget .armor .armor .a .a selfId amount = true := by
  unfold validTarget scrollTargetMatches
  simp [hrod, hhero, hamount]

theorem validTarget_rejects_grade_mismatch (selfId amount : Nat) :
    validTarget .weapon .weapon .d .c selfId amount = false := by
  unfold validTarget
  simp

theorem validTarget_rejects_fishing_rod :
    validTarget .weapon .weapon .d .d 955 1 = true ∧
      validTarget .weapon .weapon .d .d 6529 1 = false ∧
      validTarget .weapon .weapon .d .d 6534 1 = false ∧
      validTarget .weapon .weapon .d .d 7560 1 = false := by decide

theorem validTarget_rejects_hero_weapon :
    validTarget .weapon .weapon .s .s 7816 1 = false ∧
      validTarget .weapon .weapon .s .s 7831 1 = false := by decide

theorem validTarget_rejects_stacked_target :
    validTarget .weapon .weapon .d .d 955 2 = false ∧
      validTarget .armor .armor .a .a 730 1 = true := by decide

theorem isSafeEnchant_default_below_three (cat : EnchantCategory) (slot : Nat) :
    isSafeEnchant cat slot 0 safeMaxDefault safeMaxFullDefault = true ∧
      isSafeEnchant cat slot 2 safeMaxDefault safeMaxFullDefault = true := by
  unfold isSafeEnchant safeMaxDefault safeMaxFullDefault
  cases cat <;> simp

theorem isSafeEnchant_full_body_armor :
    isSafeEnchant .armor 15 3 safeMaxDefault safeMaxFullDefault = true ∧
      isSafeEnchant .armor 15 4 safeMaxDefault safeMaxFullDefault = false ∧
      isSafeEnchant .armor 10 3 safeMaxDefault safeMaxFullDefault = false ∧
      isSafeEnchant .accessory 15 3 safeMaxDefault safeMaxFullDefault = false := by decide

theorem isSafeEnchant_full_body_disabled :
    isSafeEnchant .armor 15 3 safeMaxDefault 0 = false := by decide

theorem baseChance_known_values :
    baseChance .weapon false = 66 ∧
      baseChance .weapon true = 40 ∧
      baseChance .armor false = 52 ∧
      baseChance .armor true = 52 ∧
      baseChance .accessory false = 54 ∧
      baseChance .accessory true = 54 := by decide

theorem chanceFor_safe_is_100 (cat : EnchantCategory) (magic : Bool) :
    chanceFor cat magic true = 100 := rfl

theorem chanceFor_non_safe_known_values :
    chanceFor .weapon false false = 66 ∧
      chanceFor .weapon true false = 40 ∧
      chanceFor .armor false false = 52 ∧
      chanceFor .accessory false false = 54 := by decide

theorem baseChance_le_hundred (cat : EnchantCategory) (magic : Bool) :
    baseChance cat magic ≤ 100 := by
  cases cat <;> cases magic <;> decide

theorem chanceFor_le_hundred (cat : EnchantCategory) (magic safe : Bool) :
    chanceFor cat magic safe ≤ 100 := by
  unfold chanceFor
  by_cases h : safe = true
  · simp [h]
  · simp [h, baseChance_le_hundred]

theorem maxEnchantFor_known_values :
    maxEnchantFor 0 = 32767 ∧
      maxEnchantFor 20 = 20 ∧
      maxEnchantFor 32767 = 32767 ∧
      maxEnchantFor 40000 = 32767 := by decide

theorem maxEnchantFor_le_hard_limit (configured : Nat) :
    maxEnchantFor configured ≤ maxEnchantHardLimit := by
  unfold maxEnchantFor maxEnchantHardLimit
  split
  · omega
  · exact Nat.min_le_right _ _

theorem enchantLevelAllowed_known_values :
    enchantLevelAllowed 0 20 = true ∧
      enchantLevelAllowed 19 20 = true ∧
      enchantLevelAllowed 20 20 = false ∧
      enchantLevelAllowed 32767 32767 = false := by decide

theorem crystalIdForGrade_known_values :
    crystalIdForGrade .d = some 1458 ∧ crystalIdForGrade .c = some 1459 ∧
      crystalIdForGrade .b = some 1460 ∧ crystalIdForGrade .a = some 1461 ∧
      crystalIdForGrade .s = some 1462 ∧ crystalIdForGrade .none = none := by decide

theorem crystalCount_base_zero (grade : EnchantGrade) (isWeapon : Bool) (level : Nat) :
    crystalCount 0 grade isWeapon level = 0 := rfl

theorem crystalCount_known_values :
    crystalCount 100 .b true 4 = 435 ∧
      crystalCount 50 .a false 4 = 164 ∧
      crystalCount 100 .b true 0 = 100 ∧
      crystalCount 100 .b true 3 = 301 ∧
      crystalCount 100 .none true 5 = 100 ∧
      crystalCount 100 .s true 10 = 4350 ∧
      crystalCount 50 .a false 5 = 221 := by decide

theorem crystalCount_ge_base {base : Nat} (hbase : 0 < base) (grade : EnchantGrade)
    (isWeapon : Bool) (level : Nat) :
    base ≤ crystalCount base grade isWeapon level := by
  unfold crystalCount
  have hne : base ≠ 0 := by omega
  simp only [hne, if_false]
  split
  · exact Nat.le_refl base
  · rename_i armorBonus weaponBonus
    by_cases hl : level = 0
    · simp [hl]
    · simp only [hl, if_false]
      split <;> omega

theorem breakCrystalYield_ge_one (base : Nat) (grade : EnchantGrade) (isWeapon : Bool)
    (level : Nat) :
    1 ≤ breakCrystalYield base grade isWeapon level := by
  unfold breakCrystalYield
  exact Nat.le_max_left _ _

theorem breakCrystalYield_le_crystalCount {base : Nat} (hbase : 0 < base)
    (grade : EnchantGrade) (isWeapon : Bool) (level : Nat) :
    breakCrystalYield base grade isWeapon level ≤ crystalCount base grade isWeapon level := by
  unfold breakCrystalYield
  have hge := crystalCount_ge_base hbase grade isWeapon level
  have hpen : (base + 1) / 2 ≤ base := by omega
  have hdiff : crystalCount base grade isWeapon level - (base + 1) / 2 ≤
      crystalCount base grade isWeapon level := Nat.sub_le _ _
  exact Nat.max_le.mpr ⟨by omega, hdiff⟩

theorem breakCrystalYield_known_values :
    breakCrystalYield 100 .d true 3 = 320 ∧
      breakCrystalYield 0 .d true 0 = 1 ∧
      breakCrystalYield 100 .b true 4 = 385 := by decide

end C4Spec.Proofs.Enchant
