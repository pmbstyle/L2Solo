import C4Spec.Warehouse
import C4Spec.Items
import C4Spec.Economy

/-! # Chronicle 4 private store limits, listing restrictions and settlement spec

Clean-room integer model of the D2 private-store rules from the pre-cutover
`PrivateStoreLimits.js`, `PrivateStore.js` and native player sell-store
settlement:

* sell-store limit = `3 + (race == 4) + clamp(Expand Trade 1370, 0, 8)`
  (max 12); buy-store limit = `4 + (race == 4) + clamp(1370, 0, 8)` (max 13);
* store title at most 52 characters; row count 1..=limit;
* restricted templates: selfId 0, Adena 57, clan ambition seal 3870, castle
  regalia 6834..=6841, beginner soulshots/spiritshots 5789/5790, quest and
  pet-collar kinds, class2 = 3; sell listings additionally exclude equipped,
  pet-locked and zero/negative amounts; buy listings require price >= 1;
* atomic buy-from-sell-store settlement: buyer Adena decreases by
  `amount * price`, seller Adena increases by the same, items move from
  seller to buyer, per-item and Adena totals are conserved and the seller
  credit is capped at `MAX_ADENA`.

Buy-store creation/selling into buy stores, capacity edge policy and SQLite
transaction wiring are runtime gaps tracked in the coverage registers. -/

namespace C4Spec.Store

open C4Spec.Economy C4Spec.Items C4Spec.Warehouse

/-- Maximum private store title length in characters. -/
def maxStoreTitleChars : Nat := 52

/-- Expand Trade (skill 1370) level cap. -/
def expandTradeMaxLevel : Nat := 8

/-- Row-count limit for a sell store (type 1): 3/4 base + Expand Trade. -/
def storeSellLimit (race level : Nat) : Nat :=
  3 + (if race = dwarfRace then 1 else 0) + min level expandTradeMaxLevel

/-- Row-count limit for a buy store (type 3): 4/5 base + Expand Trade. -/
def storeBuyLimit (race level : Nat) : Nat :=
  4 + (if race = dwarfRace then 1 else 0) + min level expandTradeMaxLevel

/-- Private store title validity: at most 52 characters. -/
def storeTitleValid (length : Nat) : Bool :=
  decide (length ≤ maxStoreTitleChars)

/-- Row count validity for a store publish packet: 1..=limit. -/
def storeRowCountAllowed (limit count : Nat) : Bool :=
  decide (1 ≤ count ∧ count ≤ limit)

/-- Buy-store price validity: positive Adena price. -/
def buyStorePriceValid (price : Nat) : Bool :=
  decide (1 ≤ price)

/-- Shared restricted-template predicate for private stores. -/
def isRestrictedStoreItem (selfId : Nat) (kindQuest kindPetCollar : Bool)
    (class2 : Nat) : Bool :=
  decide (selfId = 0) ||
    (selfId = adenaId) ||
    (selfId = clanAmbitionSealId) ||
    isCastleRegalia selfId ||
    isBeginnerShot selfId ||
    kindQuest || kindPetCollar ||
    decide (class2 = 3)

/-- Item counts for one side of a store/trade settlement (Adena is item 57,
kept separately here for clarity). -/
structure ItemBag where
  count : Nat → Nat

/-- Store buy/sell settlement state: buyer and seller Adena plus item bags. -/
structure StoreState where
  buyerAdena : Nat
  sellerAdena : Nat
  buyerItems : ItemBag
  sellerItems : ItemBag

/-- Preconditions for a sell-store purchase: positive amount, seller owns the
items, buyer covers the price and the seller credit stays within `MAX_ADENA`. -/
def canSettleStoreBuy (st : StoreState) (itemId amount price : Nat) : Bool :=
  decide (0 < amount) &&
    decide (amount ≤ st.sellerItems.count itemId) &&
    decide (price ≤ st.buyerAdena) &&
    decide (st.sellerAdena + price ≤ MAX_ADENA)

/-- Atomic settlement of one sell-store line: buyer pays `price` Adena and
receives `amount` of `itemId`; seller receives the Adena and loses the items. -/
def settleStoreBuy (st : StoreState) (itemId amount price : Nat) : StoreState :=
  { buyerAdena := st.buyerAdena - price
    sellerAdena := st.sellerAdena + price
    buyerItems := { count := fun x =>
      st.buyerItems.count x + (if x = itemId then amount else 0) }
    sellerItems := { count := fun x =>
      st.sellerItems.count x - (if x = itemId then amount else 0) } }

end C4Spec.Store
