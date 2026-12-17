import C4Spec.Economy
import C4Spec.Enchant
import C4Spec.Inventory
import C4Spec.Pet
import C4Spec.WorldRules

/-! # Bridge kernel specification (Aeneas Impl=Spec definitions)

Clean-room definitions for the discrete `l2-*-verified` kernels that are bridged
to the Aeneas-extracted Rust implementation in `l2-c4-refinement-lean`:

* Weight Penalty effective run-speed table (`weightPenaltyRunSpdPct`);
* NPC liquidation price (`npcSellPrice`);
* wallet transfer and stack split/merge kernels (`transferAdena`, `splitStack`,
  `mergeStacks`);
* warehouse deposit fee and deposit/withdraw state transitions
  (`warehouseDepositFee`, `warehouseDeposit`, `warehouseWithdraw`);
* enchant attempt outcome transition (`enchantOutcome`);
* servitor kill EXP penalty table (`servitorExpPenaltyPct`).

Existing definitions are reused wherever they already match the extracted
kernel: `C4Spec.Inventory.weightPenaltyGrade`, `weightPenaltyRegenPct`,
`weightPenaltyWireRunSpdPct`, `weightPenaltyBlocksCombat`,
`weightPenaltyBlocksMove`, `C4Spec.WorldRules.decodeCellZ`, `decodeCellNswe`,
`cellStepAllowed`, `blockIndex`, `cellInBlock`, `verticalHeuristic`,
`seeOverClear`, `C4Spec.Economy.MAX_ADENA` and
`C4Spec.Enchant.maxEnchantHardLimit`. -/

namespace C4Spec.BridgeKernels

open C4Spec.Economy

/-- Weight Penalty effective run-speed multiplier percentage (100/100/50/50/0
for grades 0..4; grades above 4 saturate to 0). The Lv4 immobilisation is both
this zero multiplier and the movement gate
(`C4Spec.Inventory.weightPenaltyBlocksMove`); the wire protocol multiplier
stays 0.5 for Lv2-4 (`C4Spec.Inventory.weightPenaltyWireRunSpdPct`). -/
def weightPenaltyRunSpdPct (grade : Nat) : Nat :=
  if grade ≤ 1 then 100 else if grade ≤ 3 then 50 else 0

/-- C4 NPC liquidation price: `0` for a non-positive base price, otherwise
`max 1 (base / 2)` (floor division on positive values). Mirrors the extracted
`l2_c4_rules_verified.npc_buy_price`. -/
def npcSellPrice (base : Int) : Int :=
  if base ≤ 0 then 0 else max 1 (base / 2)

/-- Stackable item cap (`2^31 - 1`), equal to the signed 32-bit wire cap. -/
def MAX_STACK : Nat := 2147483647

/-- Wallet-to-wallet Adena transfer kernel: rejects zero amounts, out-of-cap
balances, insufficient source and insufficient destination room; otherwise
returns the new `(fromAdena, toAdena)` pair. Mirrors `transfer_adena`. -/
def transferAdena (fromAdena toAdena amount : Nat) : Option (Nat × Nat) :=
  if amount = 0 then none
  else if MAX_ADENA < fromAdena then none
  else if MAX_ADENA < toAdena then none
  else if fromAdena < amount then none
  else if MAX_ADENA - toAdena < amount then none
  else some (fromAdena - amount, toAdena + amount)

/-- Split one stack into `(current - take, take)`; rejects zero take, a source
above `MAX_STACK` and an over-take. Mirrors `split_stack`. -/
def splitStack (current take : Nat) : Option (Nat × Nat) :=
  if take = 0 then none
  else if MAX_STACK < current then none
  else if current < take then none
  else some (current - take, take)

/-- Merge `src` into `dst` up to `maxStack`: moves `min src (maxStack - dst)`
and returns `(dst + moved, src - moved)`; rejects a zero, over-cap or
under-sized destination cap. Mirrors `merge_stacks`. -/
def mergeStacks (dst src maxStack : Nat) : Option (Nat × Nat) :=
  if maxStack = 0 then none
  else if MAX_STACK < maxStack then none
  else if maxStack < dst then none
  else if MAX_STACK < src then none
  else
    let moved := min src (maxStack - dst)
    some (dst + moved, src - moved)

/-- Pure inventory/warehouse ledger used by the warehouse deposit/withdraw
kernels: inventory and warehouse Adena plus stackable item counts. -/
structure WarehouseLedger where
  invAdena : Nat
  whAdena : Nat
  invItem : Nat
  whItem : Nat
  deriving DecidableEq, Repr

/-- C4 personal-warehouse deposit fee per slot (30 Adena). -/
def warehouseDepositFeePerSlot : Nat := 30

/-- Warehouse deposit fee: `slotCount * 30`, rejected when the product would
exceed `MAX_ADENA`. Mirrors `warehouse_deposit_fee`. -/
def warehouseDepositFee (slotCount : Nat) : Option Nat :=
  if MAX_ADENA / warehouseDepositFeePerSlot < slotCount then none
  else some (slotCount * warehouseDepositFeePerSlot)

/-- Warehouse deposit transition: requires a positive item count, in-cap
balances, in-cap stacks, sufficient inventory Adena for the fee, sufficient
inventory items and warehouse room; debits the fee/items from the inventory and
credits the warehouse. Mirrors `warehouse_deposit`. -/
def warehouseDeposit (st : WarehouseLedger) (itemCount fee : Nat) : Option WarehouseLedger :=
  if itemCount = 0 then none
  else if MAX_ADENA < st.invAdena then none
  else if MAX_ADENA < st.whAdena then none
  else if MAX_STACK < st.invItem then none
  else if MAX_STACK < st.whItem then none
  else if st.invAdena < fee then none
  else if st.invItem < itemCount then none
  else if MAX_STACK - st.whItem < itemCount then none
  else some { st with
    invAdena := st.invAdena - fee
    invItem := st.invItem - itemCount
    whItem := st.whItem + itemCount }

/-- Warehouse withdrawal transition: requires a positive item count, in-cap
balances/stacks, sufficient warehouse items and inventory room; credits the
inventory and debits the warehouse. Mirrors `warehouse_withdraw`. -/
def warehouseWithdraw (st : WarehouseLedger) (itemCount : Nat) : Option WarehouseLedger :=
  if itemCount = 0 then none
  else if MAX_ADENA < st.invAdena then none
  else if MAX_ADENA < st.whAdena then none
  else if MAX_STACK < st.invItem then none
  else if MAX_STACK < st.whItem then none
  else if st.whItem < itemCount then none
  else if MAX_STACK - st.invItem < itemCount then none
  else some { st with
    invItem := st.invItem + itemCount
    whItem := st.whItem - itemCount }

/-- Composite warehouse round trip (deposit then withdraw), mirroring the
extracted `deposit_then_withdraw` wrapper. -/
def warehouseDepositThenWithdraw (st : WarehouseLedger) (depCount wdCount fee : Nat) :
    Option WarehouseLedger :=
  match warehouseDeposit st depCount fee with
  | none => none
  | some st1 => warehouseWithdraw st1 wdCount

/-- Effective enchant maximum: `0` selects the hard limit, otherwise the
configured value (which may exceed the hard limit and invalidate the attempt).
Caller bound: the hot path derives the maximum through `maxEnchantFor`
(`l2-items-core::max_enchant_for`, modeled by `C4Spec.Enchant.maxEnchantFor`),
which clamps configured values to `C4Spec.Enchant.maxEnchantHardLimit`; the
`max_level > 32767` rejection in `enchantOutcome` is therefore a defensive
raw-kernel guard and is unreachable from the hot caller. -/
def effectiveEnchantMax (maxLevel : Nat) : Nat :=
  if maxLevel = 0 then C4Spec.Enchant.maxEnchantHardLimit else maxLevel

/-- Enchant attempt outcome `(newLevel, broken)` with `none` when the attempt
is invalid (effective max above the hard limit or the item already at/above
the effective max). `maxLevel = 0` selects the hard limit 32767; safe attempts
(`level < safeLevel`) and successful attempts increment without breaking;
non-safe failures reset to `+0` and break unless a blessed scroll was used.
Mirrors `apply_enchant`. The `maxLevel > 32767` rejection is a defensive
raw-kernel guard: the hot caller passes `maxEnchantFor` output, which is at most
`maxEnchantHardLimit` (32767), so this branch is unreachable from the hot path
(see `C4Spec.Enchant.maxEnchantFor_le_hard_limit` and
`C4Refinement.Enchant.apply_enchant_refines`). -/
def enchantOutcome (level safeLevel maxLevel : Nat) (success blessed : Bool) :
    Option (Nat × Bool) :=
  let effectiveMax := effectiveEnchantMax maxLevel
  if C4Spec.Enchant.maxEnchantHardLimit < effectiveMax then none
  else if effectiveMax ≤ level then none
  else if level < safeLevel then some (level + 1, false)
  else if success then some (level + 1, false)
  else if blessed then some (0, false)
  else some (0, true)

/-- Servitor kill EXP penalty percentage by skill id (C4 table):
1331..1333 -> 5; 1276..1278 -> 10; {25,283,1129,1334} -> 15;
{301,1111,1128,1226} -> 30; {1154,1225,1227,1228} -> 90; otherwise 0.
Mirrors `servitor_exp_penalty_pct`. -/
def servitorExpPenaltyPct (skillId : Nat) : Nat :=
  if 1331 ≤ skillId ∧ skillId ≤ 1333 then 5
  else if 1276 ≤ skillId ∧ skillId ≤ 1278 then 10
  else if skillId = 25 ∨ skillId = 283 ∨ skillId = 1129 ∨ skillId = 1334 then 15
  else if skillId = 301 ∨ skillId = 1111 ∨ skillId = 1128 ∨ skillId = 1226 then 30
  else if skillId = 1154 ∨ skillId = 1225 ∨ skillId = 1227 ∨ skillId = 1228 then 90
  else 0

end C4Spec.BridgeKernels
