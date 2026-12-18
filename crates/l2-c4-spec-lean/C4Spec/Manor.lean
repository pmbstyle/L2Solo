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
* C4 manor accounting target: seed sales credit the castle treasury; at 06:00
  the projected manor cost (seed purchase + crop procurement) is reserved and
  debited from the treasury; at 20:00 turnover purchased mature crops transfer
  to the clan warehouse at 90% of bought count (10% reduction) and unspent
  reserved funds are credited back; crop procurement debits the treasury plus
  a 5% floor-rounded commission on cross-territory sales; configuration is
  limited to the 20:00-06:00 window; daily turnover is anchored at 20:00 with
  a 6-minute maintenance window (default boundary 20:06). Exact 20:00 deposit
  vs 20:06 maintenance ordering, config-window boundary enforcement and
  fee/reward rounding edges are explicit ceilings;
* `manorClaim` retains only the legacy L2Solo 100% claim policy fallback, not
  the C4 settlement target;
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

/-! ## Manor seed catalog, sow/harvest, orders/trades, fishing and diamond exchange -/

/-- One C4 manor seed row: seed/crop/mature/reward item ids, per-castle row limits, seed
level, alternative flag and owning castle id. -/
structure SeedRow where
  seedId : Nat
  cropId : Nat
  matureId : Nat
  primaryReward : Nat
  secondaryReward : Nat
  seedLimit : Nat
  cropLimit : Nat
  level : Int
  alternative : Bool
  castleId : Nat
  deriving DecidableEq, Repr

structure ManorCatalog where
  seeds : List SeedRow
  deriving DecidableEq, Repr

def seedRowValid (s : SeedRow) : Bool :=
  0 < s.seedId && 0 < s.cropId && 0 < s.matureId && 0 < s.primaryReward &&
  0 < s.secondaryReward && 0 < s.seedLimit && 0 < s.cropLimit &&
  1 ≤ s.castleId && s.castleId ≤ 7

def seedRowsDisjoint : List SeedRow → Bool
  | [] => true
  | row :: rest => rest.all (fun r => r.seedId ≠ row.seedId) && seedRowsDisjoint rest

def seedCountForCastle (catalog : ManorCatalog) (castleId : Nat) : Nat :=
  (catalog.seeds.filter (fun s => s.castleId = castleId)).length

/-- Data-integrity predicate for the C4 manor catalog: 190 seeds, per-castle counts
32/24/32/36/30/20/16, disjoint seed ids, non-C4 seeds 5045/5679 absent, and every row
with positive item ids and limits. -/
def manorCatalogValid (catalog : ManorCatalog) : Bool :=
  catalog.seeds.length = 190 && seedRowsDisjoint catalog.seeds &&
  catalog.seeds.all seedRowValid &&
  catalog.seeds.all (fun s => s.seedId ≠ 5045 && s.seedId ≠ 5679) &&
  seedCountForCastle catalog 1 = 32 && seedCountForCastle catalog 2 = 24 &&
  seedCountForCastle catalog 3 = 32 && seedCountForCastle catalog 4 = 36 &&
  seedCountForCastle catalog 5 = 30 && seedCountForCastle catalog 6 = 20 &&
  seedCountForCastle catalog 7 = 16

/-- First seed row with `seedId`. -/
def seedById (catalog : ManorCatalog) (seedId : Nat) : Option SeedRow :=
  catalog.seeds.find? (fun s => s.seedId == seedId)

/-- Canonical C4 sow chance for a catalog seed; unknown seeds return 0. -/
def sowChanceForSeed (catalog : ManorCatalog) (seedId : Nat) (playerLevel targetLevel : Int) : Int :=
  match seedById catalog seedId with
  | none => 0
  | some seed => sowChance seed.alternative seed.level playerLevel targetLevel

/-- Canonical C4 harvest result for a catalog seed: `(cropId, amount)` or `none` for an
unknown seed. `skillIds` are the target NPC's bound skill ids (Strong Type 4303..4311). -/
def harvestResultForSeed (catalog : ManorCatalog) (seedId : Nat) (targetLevel : Nat)
    (skillIds : List Nat) : Option (Nat × Nat) :=
  match seedById catalog seedId with
  | none => none
  | some seed => some (seed.cropId, harvestCount (strongMultiplier skillIds) seed.level.toNat targetLevel)

/-- Manor turnover boundary: 20:06 local time, anchored at 20:00 plus the default
6-minute maintenance window (`72,360,000` ms); daily
(`floor((now - 20:06) / DAY) * DAY + 20:06`).
The exact 20:00 deposit vs 20:06 maintenance ordering is an explicit ceiling. -/
def manorBoundaryMs : Int := 72360000
def manorDayMs : Int := 86400000
def manorTurnover (now : Int) : Int :=
  ((now - manorBoundaryMs).fdiv manorDayMs) * manorDayMs + manorBoundaryMs

/-- Active/pending manor order row: quantity, unit price, start timestamp, remaining
quantity, period and crop reward type (1 primary / 2 secondary). -/
structure ManorOrderConfig where
  quantity : Nat
  price : Nat
  starts : Int
  left : Nat
  period : Int
  rewardType : Nat
  deriving DecidableEq, Repr

/-- Remaining sellable/buyable quantity: 0 before the order starts or when absent;
`left` in the current turnover period; otherwise the full configured quantity. -/
def manorRemaining (config : Option ManorOrderConfig) (now : Int) : Nat :=
  match config with
  | none => 0
  | some c => if c.starts > now then 0 else if c.period = manorTurnover now then c.left else c.quantity

/-- Configure validation: seed quota is row[5], crop quota row[6]; price 1..1,000,000;
positive quantity requires a positive price; crop reward type must be 1 or 2. -/
def manorConfigureAllowed (isCrop : Bool) (quantity price rewardType : Nat)
    (quota : Nat) : Bool :=
  decide (quantity ≤ quota ∧ price ≤ 1000000 ∧ (quantity = 0 ∨ price ≠ 0) ∧
    (isCrop = false ∨ rewardType = 1 ∨ rewardType = 2))

/-- C4 configuration window opens at 20:00 (`72,000,000` ms) and closes at 06:00
(`21,600,000` ms) local time; the window wraps across midnight. -/
def manorConfigWindowStartMs : Int := 72000000
def manorConfigWindowEndMs : Int := 21600000

/-- Configuration is allowed during the 20:00-06:00 window (`tod ≥ 20:00 ∨ tod < 06:00`)
using Euclidean time-of-day modulo one day. Exact boundary enforcement is an explicit
ceiling. -/
def manorConfigWindowAllowed (nowMs : Int) : Bool :=
  let tod := Int.emod nowMs manorDayMs
  decide (manorConfigWindowStartMs ≤ tod ∨ tod < manorConfigWindowEndMs)

/-- Configure validation gated by the 20:00-06:00 configuration window. -/
def manorConfigureAllowedAt (nowMs : Int) (isCrop : Bool) (quantity price rewardType quota : Nat) :
    Bool :=
  manorConfigureAllowed isCrop quantity price rewardType quota && manorConfigWindowAllowed nowMs

/-- Tick one pending order row at `now`: before `starts` it stays pending; from `starts`
an order with positive quantity becomes active and a zero-quantity order is deleted. -/
def manorTick (pending : Option ManorOrderConfig) (now : Int) : Option ManorOrderConfig :=
  match pending with
  | none => none
  | some c => if c.starts > now then some c else if 0 < c.quantity then some c else none

/-- Buy/sell amount bounds: positive amount <= 50,000 and <= remaining stock. -/
def manorTradeAmountAllowed (amount remaining : Nat) : Bool :=
  decide (0 < amount ∧ amount ≤ 50000 ∧ amount ≤ remaining)

/-- Manor buy outcome: cost `amount * price` Adena, `amount` seed items and treasury credit. -/
structure ManorBuyOutcome where
  adenaAfter : Nat
  itemGain : Nat
  treasuryAfter : Nat
  leftAfter : Nat
  periodAfter : Int
  deriving DecidableEq, Repr

def manorBuyAllowed (adena amount remaining price : Nat) : Bool :=
  decide (0 < amount ∧ amount ≤ 50000 ∧ amount ≤ remaining ∧
    amount * price ≤ adena ∧ amount * price ≤ 2147483647)

/-- Manor seed buy transition: take `amount * price` Adena, credit the treasury, give
`amount` seed items and advance the order's `left`/`period` for the current turnover. -/
def manorBuy (adena treasury : Nat) (order : ManorOrderConfig) (amount : Nat) (now : Int) :
    Option ManorBuyOutcome :=
  let remaining := manorRemaining (some order) now
  if manorBuyAllowed adena amount remaining order.price then
    let cost := amount * order.price
    some { adenaAfter := adena - cost, itemGain := amount, treasuryAfter := treasury + cost,
           leftAfter := remaining - amount, periodAfter := manorTurnover now }
  else none

/-- Projected manor cost reserved at 06:00: seed purchase plus crop procurement. -/
def manorProjectedCost (seedCost cropCost : Nat) : Nat :=
  seedCost + cropCost

/-- Outcome of the 06:00 projected manor cost reservation/debit. -/
structure ManorReserveOutcome where
  treasuryAfter : Nat
  reserved : Nat
  deriving DecidableEq, Repr

/-- Reserve is allowed when the projected cost fits in the castle treasury. -/
def manorReserveAllowed (treasury projectedCost : Nat) : Bool :=
  decide (projectedCost ≤ treasury)

/-- At 06:00 reserve and debit the projected cost from the treasury; `none` when the
treasury cannot cover it. -/
def manorReserve (treasury seedCost cropCost : Nat) : Option ManorReserveOutcome :=
  let projected := manorProjectedCost seedCost cropCost
  if manorReserveAllowed treasury projected then
    some { treasuryAfter := treasury - projected, reserved := projected }
  else none

/-- 5% floor-rounded commission on cross-territory crop procurement; zero otherwise. -/
def manorSellCommission (cost : Nat) (crossTerritory : Bool) : Nat :=
  if crossTerritory then (cost * 5) / 100 else 0

/-- Crop procurement treasury debit: cost plus cross-territory commission. -/
def manorSellTreasuryDebit (cost : Nat) (crossTerritory : Bool) : Nat :=
  cost + manorSellCommission cost crossTerritory

/-- Crop sell reward selection: rewardType 2 uses the secondary reward item, otherwise primary. -/
def manorSellReward (order : ManorOrderConfig) (row : SeedRow) : Nat :=
  if order.rewardType = 2 then row.secondaryReward else row.primaryReward

/-- Crop sell reward count: `floor(cost / max(1, rewardItemPrice))`. -/
def manorSellRewardCount (cost itemPrice : Nat) : Nat :=
  cost / max 1 itemPrice

structure ManorSellOutcome where
  rewardItem : Nat
  rewardCount : Nat
  cropTaken : Nat
  harvestAfter : Nat
  treasuryAfter : Nat
  treasuryDebit : Nat
  commission : Nat
  deriving DecidableEq, Repr

/-- Manor crop procurement (players sell crops to the castle): take `amount` crops, give
the reward item count, add `amount` to the mature-crop harvest counter and debit
`cost + cross-territory commission` from the castle treasury. `none` when amount/stock
caps, the debit/Adena cap, treasury funds or the reward count fail. -/
def manorSell (treasury harvestBefore : Nat) (order : ManorOrderConfig) (row : SeedRow)
    (now : Int) (amount rewardItemPrice : Nat) (crossTerritory : Bool) :
    Option ManorSellOutcome :=
  let cost := amount * order.price
  let commission := manorSellCommission cost crossTerritory
  let debit := cost + commission
  let rewardCount := manorSellRewardCount cost rewardItemPrice
  if decide (0 < amount ∧ amount ≤ manorRemaining (some order) now ∧
      cost ≤ 2147483647 ∧ debit ≤ 2147483647 ∧ debit ≤ treasury ∧ 0 < rewardCount) then
    some { rewardItem := manorSellReward order row, rewardCount := rewardCount,
           cropTaken := amount, harvestAfter := harvestBefore + amount,
           treasuryAfter := treasury - debit, treasuryDebit := debit,
           commission := commission }
  else none

/-- Outcome of the 20:00 turnover settlement: mature-harvest transfer, retained crop
count, unspent-reserve refund and the post-settlement treasury/harvest state. -/
structure ManorSettlementOutcome where
  treasuryAfter : Nat
  transferred : Nat
  retained : Nat
  refund : Nat
  harvestAfter : Nat
  deriving DecidableEq, Repr

/-- At 20:00 turnover settlement: refund unspent reserve (`reserved - spent`, or 0 when
`spent > reserved` — explicit ceiling), transfer `floor(90% * matureHarvest)` mature
crops to the clan warehouse, retain the remaining 10% reduction and clear the harvest
counter. -/
def manorSettlement (treasury reserved spent matureHarvest : Nat) : ManorSettlementOutcome :=
  let refund := if reserved ≥ spent then reserved - spent else 0
  let transferred := (matureHarvest * 90) / 100
  let retained := matureHarvest - transferred
  { treasuryAfter := treasury + refund, transferred := transferred,
    retained := retained, refund := refund, harvestAfter := 0 }

/-- Legacy L2Solo 100% harvest-claim policy fallback only (not the C4 settlement target):
removes the entry and grants its full count when positive. C4 turnover settlement is
modelled by `manorSettlement`. -/
def manorClaim (harvest : List (Nat × Nat)) (itemId : Nat) :
    Option (Nat × List (Nat × Nat)) :=
  match harvest.find? (fun entry => entry.1 == itemId) with
  | none => none
  | some entry =>
    if 0 < entry.2 then some (entry.2, harvest.filter (fun e => e.1 ≠ itemId))
    else none

/-- Correct castle manor NPC within 250, alive, not busy and owner clan. -/
def manorPermission (correctManorNpc alive notBusy within250 ownerClan : Bool) : Bool :=
  correctManorNpc && alive && !notBusy && within250 && ownerClan

/-! ## Fishing rod grades and shot charge state -/

/-- Fishing rod grades: 6529 none, 6530 D, 6531 C, 6532 B, 6533 A, 6534 S, 7560 none. -/
inductive RodGrade | none | gradeD | gradeC | gradeB | gradeA | gradeS
  deriving DecidableEq, Repr

def rodGradeOf (itemId : Nat) : Option RodGrade :=
  if itemId = 6529 then some .none
  else if itemId = 6530 then some .gradeD
  else if itemId = 6531 then some .gradeC
  else if itemId = 6532 then some .gradeB
  else if itemId = 6533 then some .gradeA
  else if itemId = 6534 then some .gradeS
  else if itemId = 7560 then some .none
  else none

/-- A rod is any item in the C4 fishing-rod table (including the no-grade 6529/7560). -/
def isFishingRodId (itemId : Nat) : Bool :=
  match rodGradeOf itemId with
  | some _ => true
  | none => false

/-- Fishing shot skills are 2181..2186. -/
def isFishingShotSkill (skillId : Nat) : Bool := decide (2181 ≤ skillId ∧ skillId ≤ 2186)

/-- Shot grade must equal the equipped rod grade after normalization; `none` only matches
a no-grade rod. -/
def rodShotGradesMatch (rodGrade shotGrade : RodGrade) : Bool := decide (rodGrade = shotGrade)

/-- Using a fishing shot requires an equipped rod, no already charged shot and matching
rod/shot grades. -/
def fishShotUseAllowed (rodEquipped rodCharged : Bool) (rodGrade shotGrade : RodGrade) : Bool :=
  rodEquipped && !rodCharged && rodShotGradesMatch rodGrade shotGrade

structure FishRodState where
  shots : Nat
  charged : Bool
  deriving DecidableEq, Repr

/-- Successful shot use consumes one shot item and charges the rod (`false` = no-op
retaining the item and charge state). -/
def useFishShot (state : FishRodState) (allowed : Bool) : FishRodState :=
  if allowed then { shots := state.shots - 1, charged := true } else state

/-! ## Dimensional Diamond exchange catalog and gates -/

def diamondNpcs : List Nat :=
  [7006, 7059, 7080, 7134, 7146, 7177, 7233, 7237, 7256, 7320, 7540, 7576, 7836, 7848, 7878, 7899,
   8275, 8320]

/-- Scroll of Escape catalog: 7117-7134; 7117-7121 cost 5 diamonds, 7122-7134 cost 8. -/
def diamondCost (itemId : Nat) : Option Nat :=
  if 7117 ≤ itemId ∧ itemId ≤ 7134 then (if itemId ≤ 7121 then some 5 else some 8) else none

structure DiamondExchangeRequest where
  npcId : Nat
  scrollItemId : Nat
  nearbyTalkingNpc : Bool
  actorBusy : Bool
  diamondCount : Nat
  scrollStackExists : Bool
  currentScrollAmount : Nat
  freeSlotAvailable : Bool
  currentLoad : Nat
  maxLoad : Nat
  scrollMass : Nat
  diamondMass : Nat
  deriving DecidableEq, Repr

/-- Diamond exchange gate: catalog NPC, nearby talking NPC, not busy, recipe exists,
enough unequipped diamonds, reward-slot requirement, stack cap and weight gate
(`currentLoad + scrollMass - diamondMass <= maxLoad` when the delta is positive). -/
def diamondCostOk (req : DiamondExchangeRequest) : Bool :=
  match diamondCost req.scrollItemId with
  | some cost => decide (cost ≤ req.diamondCount)
  | none => false

/-- Propositional specification of the diamond exchange gate. -/
def diamondExchangeSpec (req : DiamondExchangeRequest) : Prop :=
  req.npcId ∈ diamondNpcs ∧
  (∃ cost, diamondCost req.scrollItemId = some cost ∧ cost ≤ req.diamondCount) ∧
  req.nearbyTalkingNpc = true ∧ req.actorBusy = false ∧
  (req.scrollStackExists = true ∨ req.freeSlotAvailable = true) ∧
  (req.scrollStackExists = true → req.currentScrollAmount + 1 ≤ 2147483647) ∧
  ((req.scrollMass : Int) - (req.diamondMass : Int) ≤ 0 ∨
    (req.currentLoad : Int) + ((req.scrollMass : Int) - (req.diamondMass : Int)) ≤ (req.maxLoad : Int))

def diamondExchangeAllowed (req : DiamondExchangeRequest) : Bool :=
  decide (req.npcId ∈ diamondNpcs) && diamondCostOk req &&
  decide (req.nearbyTalkingNpc = true) && decide (req.actorBusy = false) &&
  decide (req.scrollStackExists = true ∨ req.freeSlotAvailable = true) &&
  decide (req.scrollStackExists = true → req.currentScrollAmount + 1 ≤ 2147483647) &&
  decide (((req.scrollMass : Int) - (req.diamondMass : Int) ≤ 0) ∨
    ((req.currentLoad : Int) + ((req.scrollMass : Int) - (req.diamondMass : Int)) ≤ (req.maxLoad : Int)))

structure DiamondExchangeOutcome where
  ok : Bool
  diamondsAfter : Nat
  scrollStackAfter : Nat
  cost : Nat
  deriving DecidableEq, Repr

/-- Apply the diamond exchange: on success consume `cost` diamonds, grant exactly one
scroll and keep the stack within the i32 cap; on failure report `ok = false` and
leave the counts unchanged. -/
def diamondExchange (req : DiamondExchangeRequest) : DiamondExchangeOutcome :=
  match diamondCost req.scrollItemId with
  | none => { ok := false, diamondsAfter := req.diamondCount,
              scrollStackAfter := if req.scrollStackExists then req.currentScrollAmount else 0, cost := 0 }
  | some cost =>
    if diamondExchangeAllowed req then
      { ok := true, diamondsAfter := req.diamondCount - cost,
        scrollStackAfter := (if req.scrollStackExists then req.currentScrollAmount else 0) + 1,
        cost := cost }
    else
      { ok := false, diamondsAfter := req.diamondCount,
        scrollStackAfter := if req.scrollStackExists then req.currentScrollAmount else 0, cost := 0 }

/-! ## Extractable container CSV schema and product roll -/

/-- One extractable container production group: either a single product `(itemId, amount)`
or a bracket list of products, with a roll chance in tenths of a percent (e.g. 85 = 8.5%). -/
structure ExtractableGroup where
  single : Option (Nat × Nat)
  items : List (Nat × Nat)
  chanceTenths : Nat
  deriving DecidableEq, Repr

/-- Product group schema: chance <= 1000 tenths; single groups hold exactly one positive
product, bracket groups hold only positive products. -/
def extractableGroupValid (g : ExtractableGroup) : Bool :=
  decide (g.chanceTenths ≤ 1000) &&
  (match g.single with
   | some p => g.items.isEmpty && decide (0 < p.1 ∧ 0 < p.2)
   | none => g.items.all (fun p => decide (0 < p.1 ∧ 0 < p.2)))

/-- Entry schema: the summed group chance must not exceed 100% (1000 tenths), and every
group must satisfy `extractableGroupValid`. Rows whose chance sum exceeds 100 are rejected
by the parser and not loaded. -/
def extractableEntryValid (groups : List ExtractableGroup) : Bool :=
  decide ((groups.map (fun g => g.chanceTenths)).sum ≤ 1000) &&
  groups.all extractableGroupValid

/-- Roll membership for a group starting at cumulative `fromTenths`: inclusive on both
ends (`from <= roll <= from + chance`). -/
def rollInGroup (fromTenths roll : Nat) (g : ExtractableGroup) : Bool :=
  decide (fromTenths ≤ roll * 10 ∧ roll * 10 ≤ fromTenths + g.chanceTenths)

/-- Walk groups in order; the first matching group's products are returned (single product
only when positive; bracket products filtered to positive entries); no match returns []. -/
def rollProductsFrom (fromTenths roll : Nat) : List ExtractableGroup → List (Nat × Nat)
  | [] => []
  | g :: rest =>
    if rollInGroup fromTenths roll g then
      (match g.single with
       | some p => if 0 < p.1 ∧ 0 < p.2 then [p] else []
       | none => g.items.filter (fun p => 0 < p.1 ∧ 0 < p.2))
    else rollProductsFrom (fromTenths + g.chanceTenths) roll rest

def rollProducts (roll : Nat) (groups : List ExtractableGroup) : List (Nat × Nat) :=
  rollProductsFrom 0 roll groups

/-- `floor(rng * 100)` from a fixed-point value `rngMilli = floor(rng * 1000)` in 0..1000. -/
def rollOfMilli (rngMilli : Nat) : Nat := rngMilli / 10

end C4Spec.Manor
