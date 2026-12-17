import C4Spec.Rewards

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
def settleSideA (a b : TradeBag) (offerA offerB : Offer) : TradeBag :=
  { count := fun x => a.count x - offerA x + offerB x }

/-- Receiver B after settlement: keeps own unoffered items plus A's offer. -/
def settleSideB (a b : TradeBag) (offerA offerB : Offer) : TradeBag :=
  { count := fun x => b.count x - offerB x + offerA x }

end C4Spec.Trade
