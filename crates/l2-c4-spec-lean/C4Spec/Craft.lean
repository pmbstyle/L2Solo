import Init

/-! # Chronicle 4 crafting level, learning, limits and station spec

Clean-room integer/Boolean model of the D2 crafting rules from the pre-cutover
`Crafting/CommonCraftSkills.js`, `Crafting/RecipeCrafting.js`,
`Crafting/StationRecipe.js` and `Actor/Backpack.js`:

* auto common-craft level = number of character-level thresholds
  `[5,20,28,36,43,49,55,62,70]` that are `<= character level` (0..9), with
  automatic skills 1322 level 1 always and 1320 at the auto level when > 0;
* dwarven craft level = learned skill 172 level, or 1 for a crafter class
  without the learned skill, else 0; common craft level = learned skill 1320
  level, else the auto level;
* recipe learning consumes one scroll and records the recipe only when the
  character does not already know it and `craftLevel >= recipe.level`;
* craft limits: product stack projection `existing + productCount` must be
  positive and `<= MAX_STACK`; new product rows need one slot (stackable) or
  `productCount` slots (non-stackable), a remaining product stack needs zero;
  rows freed by consumed materials offset needed slots; positive product-load
  delta must fit under `maxLoad`; success is `successRate >= 100 || roll <
  successRate`; for an admitted craft, materials are consumed on both success and failure and MP is reduced to mp - mpCost (MP is checked before deduction, so a rejected craft leaves MP unchanged);
* manufacture station: batch count 1..=64, batch price = unitPrice * batches,
  and public stations strip the recipe scroll from required materials.

Runtime CSV parsing, Vec/HashMap material plans, RNG rolls and SQLite
persistence are tested-only; the deterministic contracts are proved here and
pinned by `oracle-vectors/craft.json`. -/

namespace C4Spec.Craft

/-- Signed 32-bit wire stack cap. -/
def maxStack : Nat := 2147483647

/-- Common craft character-level thresholds (index 0 -> level 1). -/
def requiredCommonCraftLevels : List Nat := [5, 20, 28, 36, 43, 49, 55, 62, 70]

/-- Automatic common craft level for a character level (count of reached
thresholds, 0..9). -/
def autoCommonCraftLevel (characterLevel : Nat) : Nat :=
  (requiredCommonCraftLevels.filter (fun required => decide (required ≤ characterLevel))).length

/-- Automatic common craft skills: 1322 level 1 always, 1320 at the auto level
when greater than zero. -/
def automaticCommonSkills (characterLevel : Nat) : List (Nat × Nat) :=
  [(1322, 1)] ++
    (if 0 < autoCommonCraftLevel characterLevel then
      [(1320, autoCommonCraftLevel characterLevel)]
    else [])

/-- Dwarven craft level: learned skill 172, else 1 for a crafter class, else 0. -/
def dwarvenCraftLevel (learnedSkill : Option Nat) (isCrafter : Bool) : Nat :=
  match learnedSkill with
  | some level => level
  | none => if isCrafter then 1 else 0

/-- Common craft level: learned skill 1320, else the character-level auto level. -/
def commonCraftLevel (learnedSkill : Option Nat) (characterLevel : Nat) : Nat :=
  match learnedSkill with
  | some level => level
  | none => autoCommonCraftLevel characterLevel

/-- A recipe is learnable when it is not known yet and the craft level meets
the recipe level. -/
def canLearnRecipe (known : Bool) (craftLevel recipeLevel : Nat) : Bool :=
  !known && decide (recipeLevel ≤ craftLevel)

/-- Recipe scroll use returns (consumed, learned): only a learnable recipe
consumes the scroll and records the recipe. Known or too-high-level recipes
consume nothing. -/
def useRecipeItem (known : Bool) (craftLevel recipeLevel : Nat) : Bool × Bool :=
  if canLearnRecipe known craftLevel recipeLevel then (true, true) else (false, false)

/-- Craft success from recipe success rate and a 0..99 percent roll:
`successRate >= 100 || roll < successRate`. -/
def craftSuccess (successRate rollPercent : Nat) : Bool :=
  decide (100 ≤ successRate) || decide (rollPercent < successRate)

/-- One craft outcome accounting: materials and MP are consumed on both
success and failure; the product is produced only on success. -/
structure CraftOutcome where
  consumedMaterials : Nat
  consumedMp : Nat
  produced : Bool
  deriving Repr, DecidableEq

/-- Craft outcome for consumed material count and MP cost. -/
def craftOutcome (successRate rollPercent consumedMaterials mpCost : Nat) : CraftOutcome :=
  { consumedMaterials := consumedMaterials
    consumedMp := mpCost
    produced := craftSuccess successRate rollPercent }

/-- Product stack projection takes the existing stack amount (0 when there is
no remaining product stack) plus the product count. -/
def productStackAllowed (existing productCount : Nat) : Bool :=
  decide (0 < existing + productCount) && decide (existing + productCount ≤ maxStack)

/-- Slots needed by the crafted product: zero when it merges into a remaining
stack, one for a new stackable row, `productCount` for non-stackable output. -/
def neededProductSlots (stackable hasExistingStack : Bool) (productCount : Nat) : Nat :=
  if hasExistingStack then 0
  else if stackable then 1
  else productCount

/-- Capacity check: rows freed by fully consumed materials offset the slots
needed by the product; only a positive net addition is checked against the
current row count and inventory capacity. -/
def craftCapacityFits (items freedSlots neededSlots capacity : Nat) : Bool :=
  if neededSlots ≤ freedSlots then true
  else decide (items + (neededSlots - freedSlots) ≤ capacity)

/-- Weight delta of a craft: product mass times count minus consumed material
load; only a positive delta must stay under the actor's max load. -/
def craftWeightDelta (consumedLoad productMass : Rat) (productCount : Nat) : Rat :=
  productMass * (productCount : Rat) - consumedLoad

/-- Craft load admission for an exact-rational actor load/max load. -/
def craftLoadFits (load consumedLoad productMass : Rat) (productCount : Nat)
    (maxLoad : Rat) : Bool :=
  let delta := craftWeightDelta consumedLoad productMass productCount
  if 0 < delta then decide (load + delta ≤ maxLoad) else true

/-- Manufacture/recipe-shop batch range 1..=64. -/
def stationBatchAllowed (batches : Nat) : Bool :=
  decide (1 ≤ batches ∧ batches ≤ 64)

/-- Manufacture/recipe-shop batch price: unitPrice * batches. -/
def stationBatchPrice (unitPrice batches : Nat) : Nat :=
  unitPrice * batches

/-- Public station material preparation: remove the recipe scroll row from the
required materials (the customer does not pay the crafter's learning scroll). -/
def stripRecipeScroll (scrollId : Nat) (materials : List (Nat × Nat)) : List (Nat × Nat) :=
  materials.filter (fun row => decide (row.1 ≠ scrollId))

end C4Spec.Craft
