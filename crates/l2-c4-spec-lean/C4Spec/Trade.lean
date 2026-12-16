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
`max maxLoad currentLoad` (JS `projectedLoad <= Math.max(maxLoad, load)`). -/
def weightAllowed (currentLoad projectedLoad maxLoad : Rat) : Bool :=
  decide (projectedLoad ≤ max maxLoad currentLoad)

/-- Stack merge cap: the delivery target amount plus the incoming amount must
stay within the signed 32-bit wire cap. -/
def stackMergeAllowed (targetAmount incomingAmount : Nat) : Bool :=
  decide (targetAmount + incomingAmount ≤ maxStack)

end C4Spec.Trade
