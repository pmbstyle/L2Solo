import C4Spec.Economy
import C4Spec.Proofs.Rewards

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Economy

open C4Spec.Economy C4Spec.Proofs.Rewards

/-! Clean-room proofs for the castle shop tax and treasury rules. Every theorem
    is audited in `C4Spec/CheckAxioms.lean`. -/

theorem taxLimitPct_known_values :
    taxLimitPct 0 = 15 ∧ taxLimitPct 1 = 5 ∧ taxLimitPct 2 = 25 := by decide

theorem effectiveTaxPct_le_limit (tax taxLimit : Nat) :
    effectiveTaxPct tax taxLimit ≤ taxLimit := by
  unfold effectiveTaxPct
  exact Nat.min_le_right _ _

theorem effectiveTaxPct_le_tax (tax taxLimit : Nat) :
    effectiveTaxPct tax taxLimit ≤ tax := by
  unfold effectiveTaxPct
  exact Nat.min_le_left _ _

theorem taxQuoteAtRate_le_price {price ratePct : Nat} (h : ratePct ≤ 100) :
    taxQuoteAtRate price ratePct ≤ price := by
  unfold taxQuoteAtRate
  have hdiv : price * ratePct / 100 ≤ price * 100 / 100 :=
    Nat.div_le_div_right (Nat.mul_le_mul_left price h)
  have hright : price * 100 / 100 = price :=
    Nat.mul_div_cancel price (by decide : 0 < 100)
  rw [hright] at hdiv
  exact hdiv

theorem taxQuote_le_price {price taxPct taxLimitPct : Nat}
    (hlimit : taxLimitPct ≤ 100) :
    taxQuote price taxPct taxLimitPct ≤ price := by
  unfold taxQuote
  apply taxQuoteAtRate_le_price
  exact Nat.le_trans (effectiveTaxPct_le_limit taxPct taxLimitPct) hlimit

theorem taxQuote_zero_tax (price taxLimitPct : Nat) :
    taxQuote price 0 taxLimitPct = 0 := by
  unfold taxQuote effectiveTaxPct taxQuoteAtRate
  simp

theorem taxQuote_known_values :
    taxQuote 0 15 15 = 0 ∧ taxQuote 1 15 15 = 0 ∧ taxQuote 33 15 15 = 4
      ∧ taxQuote 100 15 15 = 15 ∧ taxQuote 163202 15 15 = 24480
      ∧ taxQuote 100 20 15 = 15 ∧ taxQuote 100 20 5 = 5
      ∧ taxQuote 100 20 25 = 20 := by decide

theorem displayPrice_eq (base taxPct taxLimitPct : Nat) :
    displayPrice base taxPct taxLimitPct =
      base + taxQuote base taxPct taxLimitPct := rfl

theorem display_price_rounding_discrepancy :
    displayPrice 33 15 15 = 37 ∧
      displayPrice 33 15 15 * 2 = 74 ∧
      purchaseCharge 66 15 15 = 75 := by decide

theorem purchaseCharge_eq (subtotal taxPct taxLimitPct : Nat) :
    purchaseCharge subtotal taxPct taxLimitPct =
      subtotal + taxQuote subtotal taxPct taxLimitPct := rfl

theorem purchaseCharge_ge_subtotal (subtotal taxPct taxLimitPct : Nat) :
    subtotal ≤ purchaseCharge subtotal taxPct taxLimitPct := by
  unfold purchaseCharge purchaseTax
  exact Nat.le_add_right _ _

theorem purchaseCharge_ge_tax (subtotal taxPct taxLimitPct : Nat) :
    purchaseTax subtotal taxPct taxLimitPct ≤
      purchaseCharge subtotal taxPct taxLimitPct := by
  unfold purchaseCharge
  exact Nat.le_add_left _ _

theorem treasuryCredit_le_amount (current amount : Nat) :
    treasuryCredit current amount ≤ amount := by
  unfold treasuryCredit
  exact Nat.min_le_left _ _

theorem treasuryCredit_le_remaining (current amount : Nat) :
    treasuryCredit current amount ≤ MAX_ADENA - current := by
  unfold treasuryCredit
  exact Nat.min_le_right _ _

theorem creditTreasury_ge_current (current amount : Nat) :
    current ≤ creditTreasury current amount := by
  unfold creditTreasury
  exact Nat.le_add_right _ _

theorem creditTreasury_le_max {current amount : Nat} (h : current ≤ MAX_ADENA) :
    creditTreasury current amount ≤ MAX_ADENA := by
  unfold creditTreasury treasuryCredit
  have hle : current + min amount (MAX_ADENA - current) ≤
      current + (MAX_ADENA - current) :=
    Nat.add_le_add_left (Nat.min_le_right amount (MAX_ADENA - current)) current
  rwa [Nat.add_sub_of_le h] at hle

theorem adenCreditFor_le_tribute (initial tribute : Nat) :
    adenCreditFor initial tribute ≤ tribute := by
  unfold adenCreditFor
  by_cases h : tribute = 0
  · simp [h]
  · rw [if_neg h]
    unfold treasuryCredit
    exact Nat.min_le_left _ _

theorem adenTreasuryFor_le_max {initial tribute : Nat}
    (h : initial ≤ MAX_ADENA) :
    adenTreasuryFor initial tribute ≤ MAX_ADENA := by
  unfold adenTreasuryFor
  by_cases ht : tribute = 0
  · simpa [ht] using h
  · rw [if_neg ht]
    exact creditTreasury_le_max (amount := tribute) h

theorem shopTaxQuote_none_of_no_owner (castleId taxPct taxLimitPct : Nat) :
    shopTaxQuote castleId none taxPct taxLimitPct = none := rfl

theorem shopTaxQuote_known_values :
    shopTaxQuote 1 (some 10) 15 15 =
        some { castleId := 1, ownerClanId := 10, rate := 15 }
      ∧ shopTaxQuote 1 (some 10) 20 15 =
        some { castleId := 1, ownerClanId := 10, rate := 15 }
      ∧ shopTaxQuote 1 (some 10) 20 5 =
        some { castleId := 1, ownerClanId := 10, rate := 5 }
      ∧ shopTaxQuote 1 none 15 15 = none
      ∧ shopTaxQuote 1 (some 10) 0 15 = none := by decide

theorem quoteMatches_self (castleId owner taxPct taxLimitPct : Nat) :
    quoteMatches
        { castleId := castleId, ownerClanId := owner,
          rate := effectiveTaxPct taxPct taxLimitPct }
        castleId (some owner) taxPct taxLimitPct = true := by
  simp [quoteMatches]

theorem quoteChanged_self (quote : ShopTaxQuote) :
    quoteChanged (some quote) (some quote) = false := by
  simp [quoteChanged]

theorem distributeTax_tribute_le_tax (seller : CastleFinance)
    (aden : Option CastleFinance) (taxLimitPct tax : Nat)
    (hlimit : taxLimitPct ≤ 100) :
    (distributeTax seller aden taxLimitPct tax).tribute ≤ tax := by
  unfold distributeTax
  dsimp only
  unfold adenTribute
  cases aden with
  | none => simp
  | some a =>
      dsimp only
      by_cases h : (a.castleId != seller.castleId && a.ownerClanId.isSome) = true
      · rw [if_pos h]
        exact taxQuote_le_price hlimit
      · rw [if_neg h]
        simp

theorem distributeTax_sellerCredit_le_share (seller : CastleFinance)
    (aden : Option CastleFinance) (taxLimitPct tax : Nat) :
    (distributeTax seller aden taxLimitPct tax).sellerCredit ≤
      tax - (distributeTax seller aden taxLimitPct tax).tribute := by
  unfold distributeTax treasuryCredit
  dsimp only
  exact Nat.min_le_left _ _

theorem distributeTax_adenCredit_le_tribute (seller : CastleFinance)
    (aden : Option CastleFinance) (taxLimitPct tax : Nat) :
    (distributeTax seller aden taxLimitPct tax).adenCredit ≤
      (distributeTax seller aden taxLimitPct tax).tribute := by
  unfold distributeTax
  dsimp only
  exact adenCreditFor_le_tribute _ _

theorem distributeTax_totalCredit_le_tax (seller : CastleFinance)
    (aden : Option CastleFinance) (taxLimitPct tax : Nat)
    (hlimit : taxLimitPct ≤ 100) :
    (distributeTax seller aden taxLimitPct tax).sellerCredit +
      (distributeTax seller aden taxLimitPct tax).adenCredit ≤ tax := by
  have ht := distributeTax_tribute_le_tax seller aden taxLimitPct tax hlimit
  have hsc := distributeTax_sellerCredit_le_share seller aden taxLimitPct tax
  have hac := distributeTax_adenCredit_le_tribute seller aden taxLimitPct tax
  have hsum : tax - (distributeTax seller aden taxLimitPct tax).tribute +
      (distributeTax seller aden taxLimitPct tax).tribute = tax :=
    Nat.sub_add_cancel ht
  omega

theorem distributeTax_sellerTreasury_le_max {seller : CastleFinance}
    (aden : Option CastleFinance) (taxLimitPct tax : Nat)
    (h : seller.treasury ≤ MAX_ADENA) :
    (distributeTax seller aden taxLimitPct tax).sellerTreasury ≤ MAX_ADENA := by
  unfold distributeTax
  dsimp only
  exact creditTreasury_le_max
    (amount := tax - (distributeTax seller aden taxLimitPct tax).tribute) h

theorem distributeTax_adenTreasury_le_max_some (seller a : CastleFinance)
    (taxLimitPct tax : Nat) (ha : a.treasury ≤ MAX_ADENA) :
    (distributeTax seller (some a) taxLimitPct tax).adenTreasury ≤ MAX_ADENA := by
  unfold distributeTax
  dsimp only
  exact adenTreasuryFor_le_max
    (tribute := adenTribute seller.castleId (some a) taxLimitPct tax) ha

theorem distributeTax_no_tribute_for_none_aden (seller : CastleFinance)
    (taxLimitPct tax : Nat) :
    (distributeTax seller none taxLimitPct tax).tribute = 0 := by
  simp [distributeTax, adenTribute]

theorem shopPriceFromNat_zero : shopPriceFromNat 0 = 0 := rfl

theorem shopPriceFromNat_positive {base : Nat} (h : 0 < base) :
    shopPriceFromNat base = base := by
  unfold shopPriceFromNat
  have hne : base ≠ 0 := by omega
  have hge : 1 ≤ base := h
  rw [if_neg hne, Nat.max_eq_right hge]

theorem shopPriceFromNat_ge_one {base : Nat} (h : 0 < base) :
    1 ≤ shopPriceFromNat base := by
  rw [shopPriceFromNat_positive h]
  omega

theorem lineAllowed_cases :
    lineAllowed 1 1 = true ∧
      lineAllowed 0 1 = false ∧
      lineAllowed 1 0 = false ∧
      lineAllowed 2147483647 2147483647 = false ∧
      lineAllowed 2 2000000000 = false ∧
      lineAllowed 2 100 = true := by decide

theorem lineCost_le_cap {amount unitPrice : Nat}
    (h : lineAllowed amount unitPrice = true) :
    lineCost amount unitPrice ≤ MAX_ADENA := by
  unfold lineAllowed at h
  simp only [Bool.and_eq_true, decide_eq_true_eq] at h
  omega

theorem lineCost_positive {amount unitPrice : Nat}
    (hamount : 0 < amount) (hprice : 0 < unitPrice) :
    0 < lineCost amount unitPrice := by
  unfold lineCost
  exact Nat.mul_pos hamount hprice

theorem basketTotal_known_values :
    basketTotal [(1, 10), (2, 20)] = 50 ∧
      basketTotal [] = 0 ∧
      basketTotal [(3, 1000)] = 3000 := by decide

theorem buyTotalFits_iff (total : Nat) :
    buyTotalFits total = true ↔ total ≤ MAX_ADENA := by
  unfold buyTotalFits
  exact decide_eq_true_iff

theorem adenaCovers_iff (adena total : Nat) :
    adenaCovers adena total = true ↔ total ≤ adena := by
  unfold adenaCovers
  exact decide_eq_true_iff

theorem chargeFor_admin (total : Nat) : chargeFor true total = 0 := rfl

theorem chargeFor_normal (total : Nat) : chargeFor false total = total := rfl

theorem buyAdmitted_admin (adena total : Nat) :
    buyAdmitted true adena total = true := rfl

theorem buyAdmitted_normal_iff (adena total : Nat) :
    buyAdmitted false adena total = true ↔ total ≤ adena := by
  unfold buyAdmitted
  exact adenaCovers_iff adena total

theorem stackWithinCap_known_values :
    stackWithinCap 2147483646 1 = true ∧
      stackWithinCap 2147483647 1 = false ∧
      stackWithinCap 0 2147483647 = true := by decide

end C4Spec.Proofs.Economy
