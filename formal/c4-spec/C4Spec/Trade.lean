import C4Spec.Rewards
import C4Spec.Items

/-! # Chronicle 4 player trade receiver capacity specification

Clean-room integer/exact-rational model of the D2-5 receiver admission policy
from pre-cutover `BotTradeService.inventoryCapacity`:

* raw-row slot allowance: `projectedRows ≤ max slotLimit currentRows`, so an
  already over-capacity character may give items away without growing its row
  count;
* weight allowance: `projectedLoad ≤ max maxLoad currentLoad`, so an already
  overweight character may give weight away but cannot get heavier;
* stack merge cap: an incoming stackable amount added to its delivery target
  must stay within `MAX_STACK = 2^31 - 1`;
* a row is freed only when the outgoing amount consumes the whole row; a
  partial stack keeps its slot.

The runtime sums item masses as f64, reads race/skill slot limits from SQLite
and selects SQL delivery targets; those steps remain tested-only through oracle
vectors. The exact integer/rational allowance and stack-cap model is proved
here. -/

namespace C4Spec.Trade

/-- Signed 32-bit wire stack cap (`0x7fff_ffff`). -/
def maxStack : Nat := 2147483647

/-- Raw-row receiver slot allowance: projected rows must not exceed
`max slotLimit currentRows`. -/
def slotsAllowed (currentRows projectedRows slotLimit : Nat) : Bool :=
  decide (projectedRows ≤ max slotLimit currentRows)

/-- Rows kept by an outgoing offer: a partial stack keeps its one raw row, a
fully consumed row contributes zero. -/
def remainingRowCount (rowAmount outgoingAmount : Nat) : Nat :=
  if outgoingAmount < rowAmount then 1 else 0

/-- Exact-rational weight allowance: projected load must not exceed
`max maxLoad currentLoad` (JS `projectedLoad ≤ Math.max(maxLoad, load)`). -/
def weightAllowed (currentLoad projectedLoad maxLoad : Rat) : Bool :=
  decide (projectedLoad ≤ max maxLoad currentLoad)

/-- Stack merge cap: the delivery target amount plus the incoming amount must
stay within the signed 32-bit wire cap. -/
def stackMergeAllowed (targetAmount incomingAmount : Nat) : Bool :=
  decide (targetAmount + incomingAmount ≤ maxStack)

/-- Escrow confirmation state for a two-sided player trade. -/
structure Escrow where
  aConfirmed : Bool := false
  bConfirmed : Bool := false
  deriving Repr, DecidableEq

/-- Both sides have confirmed, so the trade may settle. -/
def readyToSettle (e : Escrow) : Bool := e.aConfirmed && e.bConfirmed

/-- Confirm from side A; confirming again is idempotent. -/
def confirmA (e : Escrow) : Escrow :=
  if e.aConfirmed then e else { e with aConfirmed := true }

/-- Confirm from side B; confirming again is idempotent. -/
def confirmB (e : Escrow) : Escrow :=
  if e.bConfirmed then e else { e with bConfirmed := true }

/-- Decline/cancel resets both confirmations. -/
def cancelEscrow (_ : Escrow) : Escrow := {}

/-- Settlement is admitted only when both sides confirmed; the admission
check carries a payload. -/
def settleIfReady (e : Escrow) (payload : Nat) : Option Nat :=
  if readyToSettle e then some payload else none

/-- Abstract inventory vector: count of each item self id (Adena is item 57,
so no separate Adena field is needed; trades charge no fee). -/
structure TradeBag where
  count : Nat → Nat

/-- Offer vector for one side, 0 for items not offered. -/
abbrev Offer := Nat → Nat

/-- An offer is held by a bag when every offered amount is available. -/
def offerHeldBy (bag : TradeBag) (offer : Offer) : Prop := forall x, offer x ≤ bag.count x

/-- Receiver A after settlement: keeps own unoffered items plus B's offer. -/
def settleSideA (a _b : TradeBag) (offerA offerB : Offer) : TradeBag :=
  { count := fun x => a.count x - offerA x + offerB x }

/-- Receiver B after settlement: keeps own unoffered items plus A's offer. -/
def settleSideB (_a b : TradeBag) (offerA offerB : Offer) : TradeBag :=
  { count := fun x => b.count x - offerB x + offerA x }

-- ## Player trade item eligibility and offer admission

/-- Inventory item metadata checked by player-trade offer eligibility. -/
structure TradeItem where
  selfId : Nat := 0
  amount : Nat := 0
  owned : Nat := 0
  equipped : Bool := false
  petLocked : Bool := false
  isQuestKind : Bool := false
  isPetCollarKind : Bool := false
  isReserved : Bool := false
  deriving Repr, DecidableEq

/-- Tradable item: owned, positive amount, not equipped, not a restricted
beginner shot/ambition seal/castle regalia, `class2 != 3`, not a quest or
pet-collar kind, not pet-locked and not reserved. Adena (57) is tradable. -/
def tradeTradable (item : TradeItem) (class2 : Nat) : Bool :=
  decide (0 < item.amount) && !item.equipped &&
    !(C4Spec.Items.isBeginnerShot item.selfId) &&
    !(decide (item.selfId = 3870)) &&
    !C4Spec.Items.isCastleRegalia item.selfId &&
    decide (class2 ≠ 3) && !item.isQuestKind && !item.isPetCollarKind &&
    !item.petLocked && !item.isReserved

/-- Rejection reason for one offered trade line. -/
inductive OfferRejection where
  | notTradable
  | amount
  | nonStackableCount
  | duplicateObject
  | lineLimit
  deriving Repr, DecidableEq

/-- One offer admission check: tradability, amount `1..=owned`, non-stackable
count exactly 1, duplicate object id rejection and line count below the limit. -/
def offerCheck (item : TradeItem) (class2 : Nat) (stackable : Bool)
    (duplicateObjectId : Bool) (lineLimit : Nat) : Option OfferRejection :=
  if !tradeTradable item class2 then some .notTradable
  else if !(decide (1 ≤ item.amount ∧ item.amount ≤ item.owned)) then some .amount
  else if !stackable && item.amount ≠ 1 then some .nonStackableCount
  else if duplicateObjectId then some .duplicateObject
  else if lineLimit ≤ (0 : Nat) then some .lineLimit
  else none

/-- Offer admission with an explicit current line count `lines` and line limit. -/
def offerCheckLines (item : TradeItem) (class2 : Nat) (stackable : Bool)
    (duplicateObjectId : Bool) (lines lineLimit : Nat) : Option OfferRejection :=
  if !tradeTradable item class2 then some .notTradable
  else if !(decide (1 ≤ item.amount ∧ item.amount ≤ item.owned)) then some .amount
  else if !stackable && item.amount ≠ 1 then some .nonStackableCount
  else if duplicateObjectId then some .duplicateObject
  else if lineLimit ≤ lines then some .lineLimit
  else none

/-- An offer line is allowed when the item is tradable, the amount is `1..=owned`,
non-stackable lines carry amount 1, the object id is not a duplicate and the
current line count is below the line limit. -/
def offerAllowed (item : TradeItem) (class2 : Nat) (stackable : Bool)
    (duplicateObjectId : Bool) (lines lineLimit : Nat) : Bool :=
  tradeTradable item class2 &&
    decide (1 ≤ item.amount ∧ item.amount ≤ item.owned) &&
    (stackable || decide (item.amount = 1)) &&
    !duplicateObjectId && decide (lines < lineLimit)

/-- Native player-trade defensive line limit (C4 `TradeList` semantics). -/
def nativeTradeLineLimit : Nat := 64

/-- Pre-cutover bot-trade line limit (D2-12 bot-vs-player policy delta). -/
def jsBotTradeLineLimit : Nat := 8

/-- Pre-cutover bot-trade Adena retain policy (D2-12 bot policy delta). -/
def botTradeMinAdenaRetain : Nat := 1000

/-- Pre-cutover bot-trade per-line amount cap (D2-12 bot policy delta). -/
def botTradeMaxItemAmount : Nat := 10000

end C4Spec.Trade
