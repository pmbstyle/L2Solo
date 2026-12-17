import C4Spec.Rewards

/-! # Chronicle 4 requirement bitmask, weapon-mask and condition-flag specification

Clean-room integer/boolean model of the D3a/D3b requirement rules:

* WeaponMask.MASK_BY_KIND / weaponType / computeWeaponMask: weapon kind masks
  (Sword 4, Blunt 8, Knife 16, Bow 32, Pole 64, Fist 256, Dual 512, DualFist 1024,
  GreatSword 2048, BigBlunt 16384), raw Blunt on slot 14 mapping to BigBlunt and the
  shield bit 1,048,576.
* requirements_bitmask_holds: the seven-flag passive gear-requirement evaluator
  (weapon overlap, armor-all, armor-any, exclude-armor, set, exclude-set, shield).
* Situation/condition flags: COND_ALWAYS_FALSE=1, seated 2/4, night 8/16,
  moving 32/64, walking 128/256 and HP%-at-most 512 (maxHp > 0 && hp*100 <=
  maxHp*pct).

The runtime bitmask evaluator is currently unwired (hot gating uses RequiresDef),
and the f64/runtime wiring stays tested-only through oracle vectors; this module is
the exact functional model for the integer/boolean parts. -/

namespace C4Spec.Requirements

inductive WeaponKind where
  | sword | blunt | knife | bow | pole | fist | dual | dualFist | greatSword | bigBlunt | other
  deriving DecidableEq, Repr

/-- L2WeaponType mask mapping used by WeaponMask.MASK_BY_KIND. -/
def weaponMask : WeaponKind → Nat
  | .sword => 4
  | .blunt => 8
  | .knife => 16
  | .bow => 32
  | .pole => 64
  | .fist => 256
  | .dual => 512
  | .dualFist => 1024
  | .greatSword => 2048
  | .bigBlunt => 16384
  | .other => 0

/-- Shield bit added to the active weapon mask (1 << 20). -/
def shieldMask : Nat := 1048576

/-- WeaponMask.weaponType: raw Blunt on two-hand slot 14 maps to BigBlunt. -/
def weaponType (kind : WeaponKind) (slot : Nat) : WeaponKind :=
  if kind = .blunt ∧ slot = 14 then .bigBlunt else kind

/-- WeaponMask.computeWeaponMask: kind/slot mask plus the shield bit. -/
def computeWeaponMask (kind : WeaponKind) (slot : Nat) (hasShield : Bool) : Nat :=
  weaponMask (weaponType kind slot) ||| (if hasShield then shieldMask else 0)

/-- Requirement flag bits (REQ_FLAG_*). -/
def flagWeapon : Nat := 1
def flagArmorAll : Nat := 2
def flagArmorAny : Nat := 4
def flagExclArmor : Nat := 8
def flagSet : Nat := 16
def flagExclSet : Nat := 32
def flagShield : Nat := 64

/-- Requirement bitmask fields of requirements_bitmask_holds. -/
structure ReqMask where
  flags : Nat
  weapon : Nat
  armorAll : Nat
  armorAny : Nat
  exclArmor : Nat
  set : Nat
  exclSet : Nat

/-- Gear bitmask inputs of requirements_bitmask_holds. -/
structure GearMask where
  weapon : Nat
  armor : Nat
  set : Nat
  shield : Bool

def checkFlag (flags flag : Nat) (ok : Bool) : Bool :=
  if (flags &&& flag) != 0 then ok else true

/-- requirements_bitmask_holds: zero flags pass; otherwise all active flag terms
    are ANDed (weapon overlap, armor-all, armor-any, exclude-armor, set, exclude-set). -/
def bitmaskHolds (req : ReqMask) (gear : GearMask) : Bool :=
  if req.flags = 0 then true
  else
    checkFlag req.flags flagWeapon ((gear.weapon &&& req.weapon) != 0) &&
    checkFlag req.flags flagArmorAll ((gear.armor &&& req.armorAll) == req.armorAll) &&
    checkFlag req.flags flagArmorAny ((gear.armor &&& req.armorAny) != 0) &&
    checkFlag req.flags flagExclArmor ((gear.armor &&& req.exclArmor) == 0) &&
    checkFlag req.flags flagSet ((gear.set &&& req.set) != 0) &&
    checkFlag req.flags flagExclSet ((gear.set &&& req.exclSet) == 0) &&
    checkFlag req.flags flagShield gear.shield

/-! ### Condition flags -/

def condAlwaysFalse : Nat := 1
def condSeatedTrue : Nat := 2
def condSeatedFalse : Nat := 4
def condNightTrue : Nat := 8
def condNightFalse : Nat := 16
def condMovingTrue : Nat := 32
def condMovingFalse : Nat := 64
def condWalkingTrue : Nat := 128
def condWalkingFalse : Nat := 256
def condHpAtMost : Nat := 512

structure Situation where
  seated : Bool
  isNight : Bool
  moving : Bool
  walking : Bool
  hp : Nat
  maxHp : Nat

def checkCond (flags flag : Nat) (ok : Bool) : Bool :=
  if (flags &&& flag) != 0 then ok else true

/-- Condition-flag truth table; HP%-at-most holds iff maxHp > 0 and
    hp * 100 <= maxHp * threshold (maxHp 0 fails). -/
def conditionFlagsHold (flags threshold : Nat) (s : Situation) : Bool :=
  if flags = 0 then true
  else
    checkCond flags condAlwaysFalse false &&
    checkCond flags condSeatedTrue s.seated &&
    checkCond flags condSeatedFalse (!s.seated) &&
    checkCond flags condNightTrue s.isNight &&
    checkCond flags condNightFalse (!s.isNight) &&
    checkCond flags condMovingTrue s.moving &&
    checkCond flags condMovingFalse (!s.moving) &&
    checkCond flags condWalkingTrue s.walking &&
    checkCond flags condWalkingFalse (!s.walking) &&
    checkCond flags condHpAtMost (s.maxHp > 0 && s.hp * 100 <= s.maxHp * threshold)

end C4Spec.Requirements
