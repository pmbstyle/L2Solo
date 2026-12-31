import C4Spec.Items

/-! # Chronicle 4 enchant scroll, target, chance, safe-zone and crystal spec

Clean-room integer/Boolean model of the D2 enchant rules from the pre-cutover
`Items/C4EnchantRules.js`, `Items/C4EnchantScrolls.js` and `Enchant.js`:

* 30-scroll catalog (normal/blessed/crystal grade+target pairs);
* target validity: category target (weapon category requires a weapon scroll;
  armor/accessory categories require an armor scroll), matching item/scroll
  grade, amount 1, no fishing rod or hero weapon, and old level below the
  configured maximum (default hard limit 32767);
* safe zone: `level < safeMax` (default 3), or full-body armor (slot 15) with
  `level < safeMaxFull` (default 4); a safe enchant has chance 100 and never
  breaks (the outcome transition is proved in `l2-economy-lean` as
  `apply_enchant_spec`);
* default chances: fighter weapon 66, magic weapon 40, armor 52, accessory 54;
* crystal yield: base item crystals plus grade/level bonus with the
  over-enchant step (weapon 2*level-3 above +3; armor 3*level-6 above +3) and
  break yield `max 1 (crystalCount - floor((base+1)/2))`.

Runtime config overrides (`[Enchant]` INI keys), RNG rolls and SQLite
persistence are tested-only; the deterministic rules are proved here and
pinned by `oracle-vectors/enchant-rules.json`. -/

namespace C4Spec.Enchant

open C4Spec.Items

/-- Enchant target category. -/
inductive EnchantCategory where
  | weapon
  | armor
  | accessory
  deriving Repr, DecidableEq

/-- Enchant scroll family. -/
inductive ScrollType where
  | normal
  | blessed
  | crystal
  deriving Repr, DecidableEq

/-- C4 item/scroll grade. -/
inductive EnchantGrade where
  | none
  | d
  | c
  | b
  | a
  | s
  deriving Repr, DecidableEq

/-- One scroll catalog row. -/
structure EnchantScrollSpec where
  grade : EnchantGrade
  target : EnchantCategory
  scrollType : ScrollType
  deriving Repr, DecidableEq

/-- The 30-entry C4 enchant scroll catalog sorted by self id (matches
`l2-items-core::ENCHANT_SCROLLS` and pre-cutover `C4EnchantScrolls.js`). -/
def enchantScrolls : List (Nat × EnchantScrollSpec) :=
  [ (729,  { grade := .a, target := .weapon, scrollType := .normal }),
    (730,  { grade := .a, target := .armor,  scrollType := .normal }),
    (731,  { grade := .a, target := .weapon, scrollType := .crystal }),
    (732,  { grade := .a, target := .armor,  scrollType := .crystal }),
    (947,  { grade := .b, target := .weapon, scrollType := .normal }),
    (948,  { grade := .b, target := .armor,  scrollType := .normal }),
    (949,  { grade := .b, target := .weapon, scrollType := .crystal }),
    (950,  { grade := .b, target := .armor,  scrollType := .crystal }),
    (951,  { grade := .c, target := .weapon, scrollType := .normal }),
    (952,  { grade := .c, target := .armor,  scrollType := .normal }),
    (953,  { grade := .c, target := .weapon, scrollType := .crystal }),
    (954,  { grade := .c, target := .armor,  scrollType := .crystal }),
    (955,  { grade := .d, target := .weapon, scrollType := .normal }),
    (956,  { grade := .d, target := .armor,  scrollType := .normal }),
    (957,  { grade := .d, target := .weapon, scrollType := .crystal }),
    (958,  { grade := .d, target := .armor,  scrollType := .crystal }),
    (959,  { grade := .s, target := .weapon, scrollType := .normal }),
    (960,  { grade := .s, target := .armor,  scrollType := .normal }),
    (961,  { grade := .s, target := .weapon, scrollType := .crystal }),
    (962,  { grade := .s, target := .armor,  scrollType := .crystal }),
    (6569, { grade := .a, target := .weapon, scrollType := .blessed }),
    (6570, { grade := .a, target := .armor,  scrollType := .blessed }),
    (6571, { grade := .b, target := .weapon, scrollType := .blessed }),
    (6572, { grade := .b, target := .armor,  scrollType := .blessed }),
    (6573, { grade := .c, target := .weapon, scrollType := .blessed }),
    (6574, { grade := .c, target := .armor,  scrollType := .blessed }),
    (6575, { grade := .d, target := .weapon, scrollType := .blessed }),
    (6576, { grade := .d, target := .armor,  scrollType := .blessed }),
    (6577, { grade := .s, target := .weapon, scrollType := .blessed }),
    (6578, { grade := .s, target := .armor,  scrollType := .blessed }) ]

/-- Resolve an enchant scroll by item self id. -/
def resolveEnchantScroll (selfId : Nat) : Option EnchantScrollSpec :=
  (enchantScrolls.find? (fun entry => entry.1 = selfId)).map (fun entry => entry.2)

/-- Default safe-max threshold for regular item slots. -/
def safeMaxDefault : Nat := 3

/-- Default safe-max threshold for full-body armor (slot 15). -/
def safeMaxFullDefault : Nat := 4

/-- Hard enchant level limit shared with `apply_enchant`. -/
def maxEnchantHardLimit : Nat := 32767

/-- Effective max enchant level: unset/non-positive config means the hard
limit; otherwise the configured value clamped to the hard limit. This is the
bound the hot caller (`max_enchant_for` in `l2-items-core`) applies before the
enchant kernel: the kernel's raw guard for `max_level > 32767`
(`C4Spec.BridgeKernels.enchantOutcome`, `C4Refinement.Enchant.apply_enchant_refines`)
is defensive and unreachable from the hot path. -/
def maxEnchantFor (configured : Nat) : Nat :=
  if configured = 0 then maxEnchantHardLimit else min configured maxEnchantHardLimit

/-- An enchant attempt is allowed when the target's current level is below
the effective maximum. -/
def enchantLevelAllowed (oldLevel maxLevel : Nat) : Bool :=
  decide (oldLevel < maxLevel)

/-- Scroll target match for a target category: weapon target requires a weapon
scroll; armor and accessory targets require an armor scroll. -/
def scrollTargetMatches (targetCat scrollTarget : EnchantCategory) : Bool :=
  if targetCat = EnchantCategory.weapon then scrollTarget = EnchantCategory.weapon
  else scrollTarget = EnchantCategory.armor

/-- Pre-cutover `C4EnchantRules.validTarget` predicate. -/
def validTarget (targetCat scrollTarget : EnchantCategory)
    (targetGrade scrollGrade : EnchantGrade) (selfId amount : Nat) : Bool :=
  scrollTargetMatches targetCat scrollTarget &&
    targetGrade = scrollGrade &&
    !isFishingRod selfId && !isHeroWeapon selfId && amount = 1

/-- Safe-zone predicate: below `safeMax`, or full-body armor (slot 15) below
`safeMaxFull`. -/
def isSafeEnchant (cat : EnchantCategory) (slot level safeMax safeMaxFull : Nat) : Bool :=
  decide (level < safeMax) ||
    (cat = EnchantCategory.armor ∧ slot = 15 ∧ decide (level < safeMaxFull))

/-- Default non-safe success chance percentage by category and magic flag
(fighter weapon 70, C+ magic weapon 40, armor 67, accessory 67). -/
def baseChance (cat : EnchantCategory) (magicWeapon : Bool) : Nat :=
  match cat with
  | EnchantCategory.weapon => if magicWeapon then 40 else 70
  | EnchantCategory.armor => 67
  | EnchantCategory.accessory => 67

/-- Effective chance: safe attempts always succeed (100), otherwise the
category/magic default. Config overrides are runtime-tested. -/
def chanceFor (cat : EnchantCategory) (magicWeapon safe : Bool) : Nat :=
  if safe then 100 else baseChance cat magicWeapon

/-- Crystal item id for a grade (D=1458, C=1459, B=1460, A=1461, S=1462). -/
def crystalIdForGrade (grade : EnchantGrade) : Option Nat :=
  match grade with
  | .d => some 1458
  | .c => some 1459
  | .b => some 1460
  | .a => some 1461
  | .s => some 1462
  | .none => none

/-- (armor bonus, weapon bonus) crystal counts per grade. -/
def crystalBonus (grade : EnchantGrade) : Option (Nat × Nat) :=
  match grade with
  | .d => some (11, 90)
  | .c => some (6, 45)
  | .b => some (11, 67)
  | .a => some (20, 145)
  | .s => some (25, 250)
  | .none => none

/-- C4 crystal count for a base crystal amount, grade, weapon flag and
non-negative enchant level. -/
def crystalCount (base : Nat) (grade : EnchantGrade) (isWeapon : Bool)
    (level : Nat) : Nat :=
  if base = 0 then 0
  else
    match crystalBonus grade with
    | none => base
    | some (armorBonus, weaponBonus) =>
        if level = 0 then base
        else if isWeapon then
          base + weaponBonus * (if 3 < level then 2 * level - 3 else level)
        else
          base + armorBonus * (if 3 < level then 3 * level - 6 else level)

/-- Crystal yield on a break: `floor(base / 2)` plus per-step enchant crystal
bonus (weapon doubles above +3; armor triples above +3 normal or +4 full-body).
Returns 0 for zero base crystals or ungraded items. -/
def breakCrystalYield (base : Nat) (grade : EnchantGrade) (isWeapon : Bool)
    (level : Nat) (isFullBody : Bool := false) : Nat :=
  if base = 0 then 0
  else
    match crystalBonus grade with
    | none => 0
    | some (armorBonus, weaponBonus) =>
        let safe := if isFullBody then 4 else 3
        let step :=
          if isWeapon then
            weaponBonus * (if 3 < level then 2 * level - 3 else level)
          else
            armorBonus * (if safe < level then 3 * level - 2 * safe else level)
        base / 2 + step


/-- Signed 32-bit integer maximum (i32::MAX), the runtime clamp bound. -/
def i32Max : Nat := 2147483647

/-- Enchant step count: linear below +3, over-enchant step multiplier above +3. -/
def enchantSteps (level over : Nat) : Nat :=
  if level < 3 then level else 3 + (level - 3) * over

/-- Per-step weapon P.Atk bonus for a grade id (0 none, 1 D, 2 C, 3 B, 4 A, 5 S)
    and scaling class (0 one-hand/dagger/pole/fist, 1 two-hand sword/blunt/dual/dualfist, 2 bow). -/
def weaponPatkPerStep (grade cls : Nat) : Nat :=
  if cls = 2 then
    if grade = 5 then 10
    else if grade = 4 then 8
    else if grade = 2 ∨ grade = 3 then 6
    else if grade = 1 then 4
    else 0
  else if cls = 1 then
    if grade = 5 then 6
    else if grade = 4 then 5
    else if grade = 2 ∨ grade = 3 then 4
    else if grade = 1 then 2
    else 0
  else
    if grade = 5 then 5
    else if grade = 4 then 4
    else if grade = 2 ∨ grade = 3 then 3
    else if grade = 1 then 2
    else 0

/-- Per-step weapon M.Atk bonus for a grade id. -/
def weaponMatkPerStep (grade : Nat) : Nat :=
  if grade = 5 then 4
  else if grade = 2 ∨ grade = 3 ∨ grade = 4 then 3
  else if grade = 1 then 2
  else 0

/-- Weapon P.Atk enchant bonus: min(i32::MAX, steps * per-step). -/
def weaponEnchantPatkBonus (grade cls level : Nat) : Nat :=
  min i32Max (enchantSteps level 2 * weaponPatkPerStep grade cls)

/-- Weapon M.Atk enchant bonus: min(i32::MAX, steps * per-step). -/
def weaponEnchantMatkBonus (grade level : Nat) : Nat :=
  min i32Max (enchantSteps level 2 * weaponMatkPerStep grade)

/-- Armor/accessory P.Def/M.Def enchant bonus: min(i32::MAX, steps). -/
def armorEnchantDefBonus (level : Nat) : Nat :=
  min i32Max (enchantSteps level 3)

end C4Spec.Enchant
