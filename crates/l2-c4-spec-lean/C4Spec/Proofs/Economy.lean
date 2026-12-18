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

theorem shopPriceFromNat_eq_zero_iff (base : Nat) :
    shopPriceFromNat base = 0 ↔ base = 0 := by
  by_cases h : base = 0
  · simp [shopPriceFromNat, h]
  · have hpos : 0 < base := by omega
    rw [shopPriceFromNat_positive hpos]

theorem lineAllowed_iff (amount unitPrice : Nat) :
    lineAllowed amount unitPrice = true ↔
      1 ≤ amount ∧ 1 ≤ unitPrice ∧ unitPrice ≤ MAX_ADENA ∧
        amount * unitPrice ≤ MAX_ADENA := by
  unfold lineAllowed lineCost
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem stackWithinCap_iff (current added : Nat) :
    stackWithinCap current added = true ↔ current + added ≤ MAX_ADENA := by
  unfold stackWithinCap
  exact decide_eq_true_iff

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

/-! ## Exact floor quotient and quote-change characterization -/

theorem effectiveTaxPct_mono_tax {tax1 tax2 limit : Nat} (h : tax1 ≤ tax2) :
    effectiveTaxPct tax1 limit ≤ effectiveTaxPct tax2 limit :=
  Nat.le_min_of_le_of_le (Nat.le_trans (Nat.min_le_left _ _) h) (Nat.min_le_right _ _)

theorem effectiveTaxPct_mono_limit {tax limit1 limit2 : Nat} (h : limit1 ≤ limit2) :
    effectiveTaxPct tax limit1 ≤ effectiveTaxPct tax limit2 :=
  Nat.le_min_of_le_of_le (Nat.min_le_left _ _) (Nat.le_trans (Nat.min_le_right _ _) h)

theorem taxQuoteAtRate_eq_iff (price ratePct q : Nat) :
    taxQuoteAtRate price ratePct = q ↔
      q * 100 ≤ price * ratePct ∧ price * ratePct ≤ q * 100 + 99 := by
  unfold taxQuoteAtRate
  exact Nat.div_eq_iff (by decide : 0 < 100)

theorem taxQuote_eq_iff (price taxPct taxLimitPct q : Nat) :
    taxQuote price taxPct taxLimitPct = q ↔
      q * 100 ≤ price * min taxPct taxLimitPct ∧
        price * min taxPct taxLimitPct ≤ q * 100 + 99 := by
  unfold taxQuote taxQuoteAtRate effectiveTaxPct
  exact Nat.div_eq_iff (by decide : 0 < 100)

theorem taxQuoteAtRate_eq_zero_iff (price ratePct : Nat) :
    taxQuoteAtRate price ratePct = 0 ↔ price * ratePct ≤ 99 := by
  unfold taxQuoteAtRate
  rw [Nat.div_eq_zero_iff_lt (by decide : 0 < 100)]
  omega

theorem taxQuote_eq_zero_iff (price taxPct taxLimitPct : Nat) :
    taxQuote price taxPct taxLimitPct = 0 ↔
      price * min taxPct taxLimitPct ≤ 99 := by
  unfold taxQuote taxQuoteAtRate effectiveTaxPct
  rw [Nat.div_eq_zero_iff_lt (by decide : 0 < 100)]
  omega

theorem taxQuoteAtRate_mono_price {price1 price2 ratePct : Nat}
    (h : price1 ≤ price2) :
    taxQuoteAtRate price1 ratePct ≤ taxQuoteAtRate price2 ratePct := by
  unfold taxQuoteAtRate
  exact Nat.div_le_div_right (Nat.mul_le_mul_right ratePct h)

theorem taxQuoteAtRate_mono_rate {price rate1 rate2 : Nat}
    (h : rate1 ≤ rate2) :
    taxQuoteAtRate price rate1 ≤ taxQuoteAtRate price rate2 := by
  unfold taxQuoteAtRate
  exact Nat.div_le_div_right (Nat.mul_le_mul_left price h)

theorem taxQuote_mono_price {price1 price2 taxPct taxLimitPct : Nat}
    (h : price1 ≤ price2) :
    taxQuote price1 taxPct taxLimitPct ≤ taxQuote price2 taxPct taxLimitPct :=
  taxQuoteAtRate_mono_price h

theorem taxQuote_mono_tax {taxPct1 taxPct2 taxLimitPct price : Nat}
    (h : taxPct1 ≤ taxPct2) :
    taxQuote price taxPct1 taxLimitPct ≤ taxQuote price taxPct2 taxLimitPct := by
  unfold taxQuote
  exact taxQuoteAtRate_mono_rate (effectiveTaxPct_mono_tax h)

theorem taxQuote_mono_limit {taxPct taxLimitPct1 taxLimitPct2 price : Nat}
    (h : taxLimitPct1 ≤ taxLimitPct2) :
    taxQuote price taxPct taxLimitPct1 ≤ taxQuote price taxPct taxLimitPct2 := by
  unfold taxQuote
  exact taxQuoteAtRate_mono_rate (effectiveTaxPct_mono_limit h)

theorem quoteChanged_eq_true_iff (previous current : Option ShopTaxQuote) :
    quoteChanged previous current = true ↔ previous ≠ current := by
  unfold quoteChanged
  exact bne_iff_ne

theorem quoteChanged_eq_false_iff (previous current : Option ShopTaxQuote) :
    quoteChanged previous current = false ↔ previous = current := by
  unfold quoteChanged
  exact bne_eq_false_iff_eq

theorem quoteChanged_comm (previous current : Option ShopTaxQuote) :
    quoteChanged previous current = quoteChanged current previous := by
  by_cases h : previous = current
  · subst h
    rfl
  · have h' : current ≠ previous := fun hc => h hc.symm
    unfold quoteChanged
    have h1 : (previous != current) = true := bne_iff_ne.mpr h
    have h2 : (current != previous) = true := bne_iff_ne.mpr h'
    simp only [h1, h2]

theorem quoteChanged_none_none : quoteChanged none none = false := by
  simp [quoteChanged]

theorem quoteChanged_none_some (quote : ShopTaxQuote) :
    quoteChanged none (some quote) = true := by
  simp [quoteChanged]

theorem quoteChanged_some_none (quote : ShopTaxQuote) :
    quoteChanged (some quote) none = true := by
  simp [quoteChanged]

theorem quoteChanged_some_some_iff (previous current : ShopTaxQuote) :
    quoteChanged (some previous) (some current) = true ↔
      previous.castleId ≠ current.castleId ∨
        previous.ownerClanId ≠ current.ownerClanId ∨
          previous.rate ≠ current.rate := by
  rw [quoteChanged_eq_true_iff]
  constructor
  · intro hne
    by_cases h1 : previous.castleId = current.castleId
    · by_cases h2 : previous.ownerClanId = current.ownerClanId
      · by_cases h3 : previous.rate = current.rate
        · exfalso
          apply hne
          cases previous
          cases current
          simp_all
        · exact Or.inr (Or.inr h3)
      · exact Or.inr (Or.inl h2)
    · exact Or.inl h1
  · intro h heq
    have hpc : previous = current := Option.some.inj heq
    rcases h with h1 | h2 | h3
    · exact h1 (by rw [hpc])
    · exact h2 (by rw [hpc])
    · exact h3 (by rw [hpc])

theorem quoteChanged_some_some_false_iff (previous current : ShopTaxQuote) :
    quoteChanged (some previous) (some current) = false ↔ previous = current := by
  rw [quoteChanged_eq_false_iff]
  constructor
  · intro h
    exact Option.some.inj h
  · intro h
    rw [h]

theorem shopTaxQuote_eq_none_iff (castleId : Nat) (ownerClanId : Option Nat)
    (taxPct taxLimitPct : Nat) :
    shopTaxQuote castleId ownerClanId taxPct taxLimitPct = none ↔
      ownerClanId = none ∨ ownerClanId = some 0 ∨
        effectiveTaxPct taxPct taxLimitPct = 0 := by
  cases ownerClanId with
  | none => simp [shopTaxQuote]
  | some owner =>
      by_cases howner : owner = 0
      · simp [shopTaxQuote, howner]
      · by_cases hrate : effectiveTaxPct taxPct taxLimitPct = 0
        · simp [shopTaxQuote, howner, hrate]
        · simp [shopTaxQuote, howner, hrate]

theorem shopTaxQuote_eq_some_iff (castleId : Nat) (ownerClanId : Option Nat)
    (taxPct taxLimitPct : Nat) (quote : ShopTaxQuote) :
    shopTaxQuote castleId ownerClanId taxPct taxLimitPct = some quote ↔
      ∃ owner, ownerClanId = some owner ∧ owner ≠ 0 ∧
        effectiveTaxPct taxPct taxLimitPct ≠ 0 ∧
          quote.castleId = castleId ∧ quote.ownerClanId = owner ∧
            quote.rate = effectiveTaxPct taxPct taxLimitPct := by
  cases ownerClanId with
  | none => simp [shopTaxQuote]
  | some owner =>
      by_cases howner : owner = 0
      · simp [shopTaxQuote, howner]
      · by_cases hrate : effectiveTaxPct taxPct taxLimitPct = 0
        · simp [shopTaxQuote, howner, hrate]
        · have hsome : shopTaxQuote castleId (some owner) taxPct taxLimitPct =
              some { castleId := castleId, ownerClanId := owner, rate := effectiveTaxPct taxPct taxLimitPct } := by
            simp [shopTaxQuote, howner, hrate]
          rw [hsome]
          constructor
          · intro h
            have hq : quote = { castleId := castleId, ownerClanId := owner, rate := effectiveTaxPct taxPct taxLimitPct } :=
              (Option.some.inj h).symm
            subst hq
            exact ⟨owner, rfl, howner, hrate, rfl, rfl, rfl⟩
          · rintro ⟨owner', hsome', howner', hrate', hc, ho, hr⟩
            have ho' : owner' = owner := (Option.some.inj hsome').symm
            subst ho'
            cases quote with
            | mk qc qo qr => simp_all

theorem shopTaxQuote_some_rate_ne_zero {castleId : Nat}
    {ownerClanId : Option Nat} {taxPct taxLimitPct : Nat}
    {quote : ShopTaxQuote}
    (h : shopTaxQuote castleId ownerClanId taxPct taxLimitPct = some quote) :
    effectiveTaxPct taxPct taxLimitPct ≠ 0 ∧
      quote.rate = effectiveTaxPct taxPct taxLimitPct ∧
        quote.castleId = castleId := by
  rw [shopTaxQuote_eq_some_iff] at h
  rcases h with ⟨_, _, _, hrate, hc, _, hr⟩
  exact ⟨hrate, hr, hc⟩

theorem quoteMatches_none (quote : ShopTaxQuote) (castleId : Nat)
    (taxPct taxLimitPct : Nat) :
    quoteMatches quote castleId none taxPct taxLimitPct = false := rfl

theorem quoteMatches_iff (quote : ShopTaxQuote) (castleId : Nat)
    (ownerClanId : Option Nat) (taxPct taxLimitPct : Nat) :
    quoteMatches quote castleId ownerClanId taxPct taxLimitPct = true ↔
      ∃ owner, ownerClanId = some owner ∧ quote.castleId = castleId ∧
        quote.ownerClanId = owner ∧
          quote.rate = effectiveTaxPct taxPct taxLimitPct := by
  cases ownerClanId with
  | none => simp [quoteMatches]
  | some owner =>
      simp [quoteMatches, beq_iff_eq, Bool.and_eq_true, and_assoc]

theorem quoteChanged_some_shopTaxQuote_eq_false_iff
    (quote : ShopTaxQuote) (castleId owner taxPct taxLimitPct : Nat)
    (howner : owner ≠ 0)
    (hrate : effectiveTaxPct taxPct taxLimitPct ≠ 0) :
    quoteChanged (some quote)
        (shopTaxQuote castleId (some owner) taxPct taxLimitPct) = false ↔
      quote = ({ castleId := castleId, ownerClanId := owner, rate := effectiveTaxPct taxPct taxLimitPct } : ShopTaxQuote) := by
  rw [quoteChanged_eq_false_iff]
  simp [shopTaxQuote, howner, hrate]

/-! ## General basketTotal fold/append/empty laws (Goal v14 second wave) -/

theorem foldl_basket_eq (acc : Nat) (lines : List (Nat × Nat)) :
    lines.foldl (fun acc line => acc + line.1 * line.2) acc = acc + basketTotal lines := by
  induction lines generalizing acc with
  | nil => rfl
  | cons line rest ih =>
      rw [List.foldl_cons, ih (acc + line.1 * line.2)]
      have hb : basketTotal (line :: rest) = line.1 * line.2 + basketTotal rest := by
        unfold basketTotal
        rw [List.foldl_cons]
        simp only [Nat.zero_add]
        exact ih (line.1 * line.2)
      rw [hb, Nat.add_assoc]

theorem basketTotal_nil : basketTotal [] = 0 := rfl

theorem basketTotal_singleton (line : Nat × Nat) :
    basketTotal [line] = line.1 * line.2 := by
  unfold basketTotal
  rw [List.foldl_cons]
  simp

theorem basketTotal_cons (line : Nat × Nat) (lines : List (Nat × Nat)) :
    basketTotal (line :: lines) = line.1 * line.2 + basketTotal lines := by
  unfold basketTotal
  rw [List.foldl_cons]
  simp only [Nat.zero_add]
  exact foldl_basket_eq (line.1 * line.2) lines

theorem basketTotal_append (l1 l2 : List (Nat × Nat)) :
    basketTotal (l1 ++ l2) = basketTotal l1 + basketTotal l2 := by
  induction l1 with
  | nil => simp [basketTotal]
  | cons line rest ih =>
      rw [List.cons_append, basketTotal_cons, basketTotal_cons, ih]
      exact (Nat.add_assoc _ _ _).symm

theorem basketTotal_eq_zero_iff (lines : List (Nat × Nat)) :
    basketTotal lines = 0 ↔ ∀ line ∈ lines, line.1 * line.2 = 0 := by
  induction lines with
  | nil => simp [basketTotal]
  | cons line rest ih =>
      rw [basketTotal_cons, Nat.add_eq_zero_iff, ih]
      constructor
      · rintro ⟨hc, hrest⟩ l hl
        rcases List.mem_cons.mp hl with rfl | hmem
        · exact hc
        · exact hrest l hmem
      · intro h
        exact ⟨h line (List.mem_cons_self ..),
          fun l hmem => h l (List.mem_cons_of_mem _ hmem)⟩

end C4Spec.Proofs.Economy
