import C4Spec.Requirements

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Requirements

open C4Spec.Requirements

theorem weaponMask_known_values :
    weaponMask .sword = 4 ∧ weaponMask .blunt = 8 ∧ weaponMask .knife = 16 ∧
      weaponMask .bow = 32 ∧ weaponMask .pole = 64 ∧ weaponMask .fist = 256 ∧
      weaponMask .dual = 512 ∧ weaponMask .dualFist = 1024 ∧
      weaponMask .greatSword = 2048 ∧ weaponMask .bigBlunt = 16384 ∧
      weaponMask .other = 0 := by
  decide

theorem shieldMask_eq : shieldMask = 1048576 := rfl

theorem weaponType_blunt_slot14 : weaponType .blunt 14 = .bigBlunt := by
  decide

theorem weaponType_blunt_other_slot : weaponType .blunt 7 = .blunt := by
  decide

theorem weaponType_sword_slot14 : weaponType .sword 14 = .sword := by
  decide

theorem computeWeaponMask_known_values :
    computeWeaponMask .sword 7 false = 4 ∧
      computeWeaponMask .blunt 14 false = 16384 ∧
      computeWeaponMask .blunt 7 false = 8 ∧
      computeWeaponMask .sword 7 true = 1048580 ∧
      computeWeaponMask .other 7 true = 1048576 ∧
      computeWeaponMask .bow 7 false = 32 := by
  decide

theorem computeWeaponMask_shield_bit (kind : WeaponKind) (slot : Nat) :
    computeWeaponMask kind slot true = weaponMask (weaponType kind slot) ||| shieldMask := by
  unfold computeWeaponMask
  simp

theorem computeWeaponMask_no_shield (kind : WeaponKind) (slot : Nat) :
    computeWeaponMask kind slot false = weaponMask (weaponType kind slot) := by
  unfold computeWeaponMask
  simp

theorem bitmask_zero_true (req : ReqMask) (gear : GearMask) :
    bitmaskHolds { req with flags := 0 } gear = true := by
  simp [bitmaskHolds]

theorem bitmask_flagWeapon_iff (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagWeapon) :
    bitmaskHolds req gear = true ↔ (gear.weapon &&& req.weapon) != 0 := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_flagArmorAll_iff (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagArmorAll) :
    bitmaskHolds req gear = true ↔ (gear.armor &&& req.armorAll) == req.armorAll := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_flagArmorAny_iff (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagArmorAny) :
    bitmaskHolds req gear = true ↔ (gear.armor &&& req.armorAny) != 0 := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_flagExclArmor_iff (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagExclArmor) :
    bitmaskHolds req gear = true ↔ (gear.armor &&& req.exclArmor) == 0 := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_flagSet_iff (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagSet) :
    bitmaskHolds req gear = true ↔ (gear.set &&& req.set) != 0 := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_flagExclSet_iff (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagExclSet) :
    bitmaskHolds req gear = true ↔ (gear.set &&& req.exclSet) == 0 := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_shield_required (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagShield) :
    bitmaskHolds req gear = true ↔ gear.shield = true := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_weapon_and_shield (req : ReqMask) (gear : GearMask)
    (hflags : req.flags = flagWeapon + flagShield) :
    bitmaskHolds req gear = true ↔
      ((gear.weapon &&& req.weapon) != 0 ∧ gear.shield = true) := by
  unfold bitmaskHolds
  rw [hflags]
  simp [checkFlag, flagWeapon, flagArmorAll, flagArmorAny, flagExclArmor, flagSet, flagExclSet, flagShield]

theorem bitmask_known_values :
    bitmaskHolds { flags := 0, weapon := 4, armorAll := 3, armorAny := 12, exclArmor := 8, set := 16, exclSet := 32 }
      { weapon := 4, armor := 3, set := 16, shield := true } = true ∧
    bitmaskHolds { flags := flagShield, weapon := 0, armorAll := 0, armorAny := 0, exclArmor := 0, set := 0, exclSet := 0 }
      { weapon := 0, armor := 0, set := 0, shield := false } = false ∧
    bitmaskHolds { flags := flagShield, weapon := 0, armorAll := 0, armorAny := 0, exclArmor := 0, set := 0, exclSet := 0 }
      { weapon := 0, armor := 0, set := 0, shield := true } = true ∧
    bitmaskHolds { flags := flagWeapon + flagShield, weapon := 4, armorAll := 0, armorAny := 0, exclArmor := 0, set := 0, exclSet := 0 }
      { weapon := 4, armor := 0, set := 0, shield := true } = true ∧
    bitmaskHolds { flags := flagWeapon + flagShield, weapon := 4, armorAll := 0, armorAny := 0, exclArmor := 0, set := 0, exclSet := 0 }
      { weapon := 8, armor := 0, set := 0, shield := true } = false := by
  decide

theorem condition_zero_true (threshold : Nat) (s : Situation) :
    conditionFlagsHold 0 threshold s = true := by
  simp [conditionFlagsHold]

theorem condition_always_false (threshold : Nat) (s : Situation) :
    conditionFlagsHold condAlwaysFalse threshold s = false := by
  simp [conditionFlagsHold, checkCond, condAlwaysFalse, condSeatedTrue, condSeatedFalse,
    condNightTrue, condNightFalse, condMovingTrue, condMovingFalse, condWalkingTrue,
    condWalkingFalse, condHpAtMost]

theorem condition_seated_true (threshold : Nat) (s : Situation) :
    conditionFlagsHold condSeatedTrue threshold s = s.seated := by
  simp [conditionFlagsHold, checkCond, condAlwaysFalse, condSeatedTrue, condSeatedFalse,
    condNightTrue, condNightFalse, condMovingTrue, condMovingFalse, condWalkingTrue,
    condWalkingFalse, condHpAtMost]

theorem condition_seated_false (threshold : Nat) (s : Situation) :
    conditionFlagsHold condSeatedFalse threshold s = (!s.seated) := by
  simp [conditionFlagsHold, checkCond, condAlwaysFalse, condSeatedTrue, condSeatedFalse,
    condNightTrue, condNightFalse, condMovingTrue, condMovingFalse, condWalkingTrue,
    condWalkingFalse, condHpAtMost]

theorem condition_night_true (threshold : Nat) (s : Situation) :
    conditionFlagsHold condNightTrue threshold s = s.isNight := by
  simp [conditionFlagsHold, checkCond, condAlwaysFalse, condSeatedTrue, condSeatedFalse,
    condNightTrue, condNightFalse, condMovingTrue, condMovingFalse, condWalkingTrue,
    condWalkingFalse, condHpAtMost]

theorem condition_moving_true (threshold : Nat) (s : Situation) :
    conditionFlagsHold condMovingTrue threshold s = s.moving := by
  simp [conditionFlagsHold, checkCond, condAlwaysFalse, condSeatedTrue, condSeatedFalse,
    condNightTrue, condNightFalse, condMovingTrue, condMovingFalse, condWalkingTrue,
    condWalkingFalse, condHpAtMost]

theorem condition_hp_at_most (threshold : Nat) (s : Situation) :
    conditionFlagsHold condHpAtMost threshold s =
      (s.maxHp > 0 && s.hp * 100 <= s.maxHp * threshold) := by
  simp [conditionFlagsHold, checkCond, condAlwaysFalse, condSeatedTrue, condSeatedFalse,
    condNightTrue, condNightFalse, condMovingTrue, condMovingFalse, condWalkingTrue,
    condWalkingFalse, condHpAtMost]

theorem condition_combined_known_values :
    conditionFlagsHold (condSeatedTrue + condNightTrue) 50
      { seated := true, isNight := true, moving := false, walking := false, hp := 50, maxHp := 100 } = true ∧
    conditionFlagsHold (condSeatedTrue + condNightTrue) 50
      { seated := true, isNight := false, moving := false, walking := false, hp := 50, maxHp := 100 } = false ∧
    conditionFlagsHold condHpAtMost 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 50, maxHp := 100 } = true ∧
    conditionFlagsHold condHpAtMost 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 51, maxHp := 100 } = false ∧
    conditionFlagsHold condHpAtMost 50
      { seated := false, isNight := false, moving := false, walking := false, hp := 0, maxHp := 0 } = false := by
  decide

end C4Spec.Proofs.Requirements
