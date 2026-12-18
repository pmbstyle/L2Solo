import C4Spec.Store

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Store

open C4Spec.Store C4Spec.Economy C4Spec.Items C4Spec.Warehouse

/-! Clean-room proofs for the D2 private-store limits, restrictions and
    settlement conservation. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

theorem storeSellLimit_known_values :
    storeSellLimit 0 0 = 3 ∧ storeSellLimit 4 0 = 4 ∧
      storeSellLimit 0 8 = 11 ∧ storeSellLimit 4 8 = 12 ∧
      storeSellLimit 0 20 = 11 := by decide

theorem storeBuyLimit_known_values :
    storeBuyLimit 0 0 = 4 ∧ storeBuyLimit 4 0 = 5 ∧
      storeBuyLimit 0 8 = 12 ∧ storeBuyLimit 4 8 = 13 ∧
      storeBuyLimit 0 20 = 12 := by decide

theorem storeSellLimit_le_twelve (race level : Nat) :
    storeSellLimit race level ≤ 12 := by
  unfold storeSellLimit expandTradeMaxLevel
  by_cases hd : race = dwarfRace <;> by_cases hl : level ≤ 8 <;>
    (first | rw [Nat.min_eq_left hl] | rw [Nat.min_eq_right (by omega : 8 ≤ level)]) <;>
    simp [hd] <;> omega

theorem storeBuyLimit_le_thirteen (race level : Nat) :
    storeBuyLimit race level ≤ 13 := by
  unfold storeBuyLimit expandTradeMaxLevel
  by_cases hd : race = dwarfRace <;> by_cases hl : level ≤ 8 <;>
    (first | rw [Nat.min_eq_left hl] | rw [Nat.min_eq_right (by omega : 8 ≤ level)]) <;>
    simp [hd] <;> omega

theorem storeTitleValid_known_values :
    storeTitleValid 0 = true ∧ storeTitleValid 52 = true ∧
      storeTitleValid 53 = false := by decide

theorem storeRowCountAllowed_known_values :
    storeRowCountAllowed 12 0 = false ∧
      storeRowCountAllowed 12 1 = true ∧
      storeRowCountAllowed 12 12 = true ∧
      storeRowCountAllowed 12 13 = false := by decide

theorem buyStorePriceValid_known_values :
    buyStorePriceValid 0 = false ∧ buyStorePriceValid 1 = true ∧
      buyStorePriceValid 1000000 = true := by decide

theorem isRestrictedStoreItem_known_values :
    isRestrictedStoreItem 0 false false 0 = true ∧
      isRestrictedStoreItem 57 false false 0 = true ∧
      isRestrictedStoreItem 3870 false false 0 = true ∧
      isRestrictedStoreItem 6834 false false 0 = true ∧
      isRestrictedStoreItem 6841 false false 0 = true ∧
      isRestrictedStoreItem 5789 false false 0 = true ∧
      isRestrictedStoreItem 5790 false false 0 = true ∧
      isRestrictedStoreItem 1000 true false 0 = true ∧
      isRestrictedStoreItem 1000 false true 0 = true ∧
      isRestrictedStoreItem 1000 false false 3 = true ∧
      isRestrictedStoreItem 1000 false false 0 = false := by decide

theorem settleStoreBuy_item_conserved {st : StoreState} {itemId amount price : Nat}
    (hheld : amount ≤ st.sellerItems.count itemId) (x : Nat) :
    (settleStoreBuy st itemId amount price).buyerItems.count x +
        (settleStoreBuy st itemId amount price).sellerItems.count x =
      st.buyerItems.count x + st.sellerItems.count x := by
  unfold settleStoreBuy
  dsimp only
  by_cases h : x = itemId
  · subst h
    have hsub : st.sellerItems.count x - amount + amount = st.sellerItems.count x :=
      Nat.sub_add_cancel hheld
    simp only [if_true]
    omega
  · simp [h]

theorem settleStoreBuy_adena_conserved {st : StoreState} {itemId amount price : Nat}
    (hprice : price ≤ st.buyerAdena) :
    (settleStoreBuy st itemId amount price).buyerAdena +
        (settleStoreBuy st itemId amount price).sellerAdena =
      st.buyerAdena + st.sellerAdena := by
  unfold settleStoreBuy
  dsimp only
  have hsub : st.buyerAdena - price + price = st.buyerAdena :=
    Nat.sub_add_cancel hprice
  omega

theorem settleStoreBuy_buyer_debit {st : StoreState} {itemId amount price : Nat}
    (hprice : price ≤ st.buyerAdena) :
    (settleStoreBuy st itemId amount price).buyerAdena = st.buyerAdena - price := rfl

theorem settleStoreBuy_seller_cap {st : StoreState} {itemId amount price : Nat}
    (hcap : st.sellerAdena + price ≤ MAX_ADENA) :
    (settleStoreBuy st itemId amount price).sellerAdena ≤ MAX_ADENA := by
  unfold settleStoreBuy
  dsimp only
  omega

theorem canSettleStoreBuy_underfunded (st : StoreState) (itemId amount price : Nat)
    (hprice : st.buyerAdena < price) :
    canSettleStoreBuy st itemId amount price = false := by
  unfold canSettleStoreBuy
  have hle : ¬ (price ≤ st.buyerAdena) := by omega
  simp [hle]

theorem canSettleStoreBuy_zero_price (st : StoreState) (itemId amount : Nat)
    (hamount : 0 < amount) (hheld : amount ≤ st.sellerItems.count itemId)
    (hcap : st.sellerAdena ≤ MAX_ADENA) :
    canSettleStoreBuy st itemId amount 0 = true := by
  unfold canSettleStoreBuy
  simp [hamount, hheld, hcap]

end C4Spec.Proofs.Store
