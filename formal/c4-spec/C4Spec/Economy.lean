import C4Spec.Rewards

/-! # Chronicle 4 castle shop tax and treasury specification

Clean-room integer model of the pre-cutover `Siege/CastleFinance.js` and
`Siege/CastleServices.js` tax path:

* `taxQuote price tax limit = floor(price * min(tax, limit) / 100)`, where the
  Seven Signs Strife ceiling is `[15, 5, 25][strife]` (none / Dusk / Dawn);
* the displayed buy-list price adds a per-item floor tax, while the purchase
  charge adds one aggregate floor tax (`display 33 + 33 = 74` but
  `charge 66 + floor(9.9) = 75` at 15%);
* a quote exists only for an owned castle with a non-zero effective rate and is
  invalidated by owner or effective-rate changes;
* `distributeTax` sends `tax - tribute` to the selling castle and
  `tribute = taxQuote(aden, tax)` to Aden when Aden is a different owned castle,
  capping each treasury at `MAX_ADENA` without redirecting a capped share.

Runtime persistence, SQL transactions and observer wiring are tested-only; the
pure arithmetic in `l2-siege-core/src/tax.rs` mirrors these definitions and is
pinned by oracle vectors cross-checked against the pre-cutover JS modules. -/

namespace C4Spec.Economy

/-- C4 signed 32-bit wire protocol Adena cap (`0x7fff_ffff`). -/
def MAX_ADENA : Nat := 2147483647

/-- `CastleFinance.STARTING_TAX` and the no-Strife ceiling. -/
def STARTING_TAX_PCT : Nat := 15

/-- `SevenSigns.taxLimit() = [15, 5, 25][strife()]`: none / Dusk / Dawn. -/
def taxLimitPct (strife : Nat) : Nat :=
  match strife with
  | 1 => 5
  | 2 => 25
  | _ => 15

/-- Effective residence tax percentage `min(tax, taxLimit)`. -/
def effectiveTaxPct (taxPct taxLimitPct : Nat) : Nat :=
  min taxPct taxLimitPct

/-- `taxQuote` for an already-effective percentage. -/
def taxQuoteAtRate (price ratePct : Nat) : Nat :=
  price * ratePct / 100

/-- `CastleFinance.taxQuote`: `floor(price * min(tax, taxLimit) / 100)`. -/
def taxQuote (price taxPct taxLimitPct : Nat) : Nat :=
  taxQuoteAtRate price (effectiveTaxPct taxPct taxLimitPct)

/-- Displayed buy-list price: base price plus the per-item floor tax. -/
def displayPrice (base taxPct taxLimitPct : Nat) : Nat :=
  base + taxQuote base taxPct taxLimitPct

/-- Aggregate purchase tax on the base subtotal. -/
def purchaseTax (subtotal taxPct taxLimitPct : Nat) : Nat :=
  taxQuote subtotal taxPct taxLimitPct

/-- Aggregate purchase charge: base subtotal plus one aggregate tax. -/
def purchaseCharge (subtotal taxPct taxLimitPct : Nat) : Nat :=
  subtotal + purchaseTax subtotal taxPct taxLimitPct

/-- Amount credited into a treasury at `current`, capped at `MAX_ADENA`. -/
def treasuryCredit (current amount : Nat) : Nat :=
  min amount (MAX_ADENA - current)

/-- New treasury after crediting `amount` (`CastleFinance.credit`). -/
def creditTreasury (current amount : Nat) : Nat :=
  current + treasuryCredit current amount

/-- Aden's credited share: nothing for zero tribute, otherwise the capped credit. -/
def adenCreditFor (initial tribute : Nat) : Nat :=
  if tribute = 0 then 0 else treasuryCredit initial tribute

/-- Aden's treasury after the tribute: unchanged for zero tribute, otherwise capped. -/
def adenTreasuryFor (initial tribute : Nat) : Nat :=
  if tribute = 0 then initial else creditTreasury initial tribute

/-- Snapshot of a castle shop tax quote taken when the buy list opens. -/
structure ShopTaxQuote where
  castleId : Nat
  ownerClanId : Nat
  rate : Nat
  deriving Repr, DecidableEq

/-- `CastleServices.shopTaxes`: a quote exists only for an owned castle with a
non-zero effective tax rate. -/
def shopTaxQuote (castleId : Nat) (ownerClanId : Option Nat)
    (taxPct taxLimitPct : Nat) : Option ShopTaxQuote :=
  match ownerClanId with
  | none => none
  | some owner =>
      if owner = 0 then none
      else
        let rate := effectiveTaxPct taxPct taxLimitPct
        if rate = 0 then none
        else some { castleId := castleId, ownerClanId := owner, rate := rate }

/-- Predicate used to compare an open quote with the current castle state. -/
def quoteMatches (quote : ShopTaxQuote) (castleId : Nat)
    (ownerClanId : Option Nat) (taxPct taxLimitPct : Nat) : Bool :=
  match ownerClanId with
  | none => false
  | some owner =>
      quote.castleId == castleId && quote.ownerClanId == owner
        && quote.rate == effectiveTaxPct taxPct taxLimitPct

/-- A quote is stale when the current quote differs from the open snapshot. -/
def quoteChanged (previous current : Option ShopTaxQuote) : Bool :=
  previous != current

/-- Castle finance snapshot needed for tax distribution. -/
structure CastleFinance where
  castleId : Nat
  ownerClanId : Option Nat
  taxPct : Nat
  treasury : Nat
  deriving Repr, DecidableEq

/-- Result of distributing a purchase tax. -/
structure TaxDistribution where
  tribute : Nat
  sellerCredit : Nat
  sellerTreasury : Nat
  adenCredit : Nat
  adenTreasury : Nat
  deriving Repr, DecidableEq

/-- Aden's tribute: `taxQuote(aden, tax)` when Aden is a different owned
castle, otherwise 0. -/
def adenTribute (sellerId : Nat) (aden : Option CastleFinance)
    (taxLimitPct tax : Nat) : Nat :=
  match aden with
  | none => 0
  | some a =>
      if a.castleId != sellerId && a.ownerClanId.isSome then
        taxQuote tax a.taxPct taxLimitPct
      else 0

/-- `CastleFinance.distributeTax`: seller keeps `tax - tribute` capped at
`MAX_ADENA`; Aden receives the tribute capped at `MAX_ADENA`. -/
def distributeTax (seller : CastleFinance) (aden : Option CastleFinance)
    (taxLimitPct tax : Nat) : TaxDistribution :=
  let tribute := adenTribute seller.castleId aden taxLimitPct tax
  let sellerCredit := treasuryCredit seller.treasury (tax - tribute)
  let adenInitial := match aden with | none => 0 | some a => a.treasury
  let adenCredit := adenCreditFor adenInitial tribute
  { tribute := tribute
    sellerCredit := sellerCredit
    sellerTreasury := creditTreasury seller.treasury (tax - tribute)
    adenCredit := adenCredit
    adenTreasury := adenTreasuryFor adenInitial tribute }

/-- NPC shop buy-list price for an integer base price and the always-1 shop
multiplier: 0 maps to 0, otherwise the positive base is kept (max 1 is a
no-op for integers). Non-integer base rounding and the i32 wire clamp are
runtime f64 paths pinned by vectors. -/
def shopPriceFromNat (base : Nat) : Nat :=
  if base = 0 then 0 else max 1 base

/-- One NPC purchase line cost (amount * unit price). -/
def lineCost (amount unitPrice : Nat) : Nat := amount * unitPrice

/-- Basket total over `(amount, unitPrice)` lines. -/
def basketTotal (lines : List (Nat × Nat)) : Nat :=
  lines.foldl (fun acc line => acc + line.1 * line.2) 0

/-- A line is admissible when amount and price are positive, the unit price
fits the wire cap and the line cost fits the wire cap. -/
def lineAllowed (amount unitPrice : Nat) : Bool :=
  decide (1 ≤ amount) && decide (1 ≤ unitPrice) &&
    decide (unitPrice ≤ MAX_ADENA) && decide (lineCost amount unitPrice ≤ MAX_ADENA)

/-- A basket total fits the signed 32-bit Adena wire cap. -/
def buyTotalFits (total : Nat) : Bool := decide (total ≤ MAX_ADENA)

/-- Buyer Adena covers the basket total. -/
def adenaCovers (adena total : Nat) : Bool := decide (total ≤ adena)

/-- Admin/free shop purchases bypass the Adena charge. -/
def chargeFor (isAdmin : Bool) (total : Nat) : Nat :=
  if isAdmin then 0 else total

/-- Admin/free shops are always admitted; normal shops require Adena
coverage. -/
def buyAdmitted (isAdmin : Bool) (adena total : Nat) : Bool :=
  if isAdmin then true else adenaCovers adena total

/-- Stackable total after a purchase must stay within the wire cap. -/
def stackWithinCap (current added : Nat) : Bool :=
  decide (current + added ≤ MAX_ADENA)

end C4Spec.Economy
