import C4Spec.Rewards

/-! # Chronicle 4 manor, fishing and dimensional-exchange specification

Clean-room integer model of the C4 manor and item rules from the pinned
pre-cutover L2Solo JS reference (`Manor/ManorData.js`, `Siege/CastleManor.js`,
`Items/DimensionalDiamondCatalog.js`, `Items/DimensionalDiamondExchange`,
`Actor/Backpack.js`) and the pure Rust kernels in `l2-siege-core/src/manor.rs`
and `l2-items-core/src/enchant_rules.rs`:

* canonical sow success chance (Rust/C4 per-level band penalty, issue 211; the
  pre-cutover JS flat `-5` variant is a recorded stale reference divergence):
  base 90 (alternative 20), `-5` per target level outside `seedLevel ± 5`,
  `-5 * max(0, |playerLevel - targetLevel| - 5)`, floor `1`;
* harvest success chance `max(1, 100 - 5 * max(0, |player - target| - 5))`;
* Strong Type NPC yield multiplier: each skill 4303..=4311 multiplies by
  `skillId - 4301`, then target levels above `seedLevel - 5` add one each;
* Dimensional Diamond exchange conserves diamonds (cost consumed) and grants
  exactly one Scroll of Escape; fishing rods are enchant-immune for
  6529..=6534, 7560 and 7816..=7831.

The manor, fishing and diamond-exchange runtimes are absent natively (issue 348);
the formulas themselves are pinned by oracle vectors and these integer models. -/

namespace C4Spec.Manor

/-- Per-level penalty for a target level outside the seed `± 5` band. -/
def bandPenalty (seedLevel targetLevel : Int) : Int :=
  (if targetLevel < seedLevel - 5 then 5 * ((seedLevel - 5) - targetLevel) else 0) +
  (if targetLevel > seedLevel + 5 then 5 * (targetLevel - (seedLevel + 5)) else 0)

/-- Player/target level-difference penalty: free within 5 levels, then `-5` per
further level. -/
def levelDiffPenalty (playerLevel targetLevel : Int) : Int :=
  let diff := Int.natAbs (playerLevel - targetLevel)
  if 5 < diff then 5 * (diff - 5) else 0

/-- Canonical C4 sow success chance (`l2_siege_core::manor::sow_success_chance`). -/
def sowChance (alternative : Bool) (seedLevel playerLevel targetLevel : Int) : Int :=
  max 1 ((if alternative then 20 else 90) - bandPenalty seedLevel targetLevel -
    levelDiffPenalty playerLevel targetLevel)

/-- Harvest success chance (`max(1, 100 - penalty)`). -/
def harvestChance (playerLevel targetLevel : Int) : Int :=
  max 1 (100 - levelDiffPenalty playerLevel targetLevel)

/-- Strong Type skill id predicate: 4303..=4311. -/
def isStrongType (skillId : Nat) : Bool :=
  decide (4303 ≤ skillId) && decide (skillId ≤ 4311)

/-- Product of `skillId - 4301` over all Strong Type bindings; non-Strong-Type
ids contribute 1. -/
def strongMultiplier (skillIds : List Nat) : Nat :=
  skillIds.foldl (fun mult skillId =>
    if isStrongType skillId then mult * (skillId - 4301) else mult) 1

/-- Harvest amount: Strong Type multiplier plus the target-level bonus above
`seedLevel - 5`. -/
def harvestCount (mult : Nat) (seedLevel targetLevel : Nat) : Nat :=
  let bonus := if seedLevel ≤ targetLevel + 5 then targetLevel + 5 - seedLevel else 0
  mult + bonus

/-- Dimensional Diamond exchange conservation: `cost` diamonds consumed and one
scroll granted. -/
def diamondExchangeConserves (diamondBefore diamondAfter scrollBefore scrollAfter cost : Nat) : Bool :=
  diamondAfter + cost = diamondBefore && scrollAfter = scrollBefore + 1

/-- Fishing rods and restricted items cannot be enchanted (6529..=6534, 7560,
7816..=7831). -/
def rodEnchantImmune (itemId : Nat) : Bool :=
  (decide (6529 ≤ itemId) && decide (itemId ≤ 6534)) || itemId = 7560 ||
  (decide (7816 ≤ itemId) && decide (itemId ≤ 7831))

end C4Spec.Manor
