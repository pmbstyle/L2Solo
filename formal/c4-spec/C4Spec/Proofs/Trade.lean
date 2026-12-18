import C4Spec.Trade

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Trade

open C4Spec.Trade

/-! Clean-room proofs for the D2-5 player trade receiver capacity rules. Every
    theorem is audited in `C4Spec/CheckAxioms.lean`. -/

theorem slotsAllowed_eq (currentRows projectedRows slotLimit : Nat) :
    slotsAllowed currentRows projectedRows slotLimit = true ↔
      projectedRows ≤ max slotLimit currentRows := by
  unfold slotsAllowed
  exact decide_eq_true_iff

theorem slotsAllowed_imp_le_max {currentRows projectedRows slotLimit : Nat}
    (h : slotsAllowed currentRows projectedRows slotLimit = true) :
    projectedRows ≤ max slotLimit currentRows :=
  (slotsAllowed_eq currentRows projectedRows slotLimit).mp h

theorem slotsAllowed_of_le_limit {currentRows projectedRows slotLimit : Nat}
    (h : projectedRows ≤ slotLimit) :
    slotsAllowed currentRows projectedRows slotLimit = true := by
  rw [slotsAllowed_eq]
  exact Nat.le_trans h (Nat.le_max_left slotLimit currentRows)

theorem slotsAllowed_under_limit_iff {currentRows projectedRows slotLimit : Nat}
    (h : currentRows ≤ slotLimit) :
    slotsAllowed currentRows projectedRows slotLimit = true ↔
      projectedRows ≤ slotLimit := by
  rw [slotsAllowed_eq, Nat.max_eq_left h]

theorem slotsAllowed_over_limit_iff {currentRows projectedRows slotLimit : Nat}
    (h : slotLimit ≤ currentRows) :
    slotsAllowed currentRows projectedRows slotLimit = true ↔
      projectedRows ≤ currentRows := by
  rw [slotsAllowed_eq, Nat.max_eq_right h]

theorem slotsAllowed_giveaway_over_limit {currentRows projectedRows slotLimit : Nat}
    (hlimit : slotLimit < currentRows) (hrows : projectedRows ≤ currentRows) :
    slotsAllowed currentRows projectedRows slotLimit = true := by
  rw [slotsAllowed_eq]
  have hle : slotLimit ≤ currentRows := by omega
  rw [Nat.max_eq_right hle]
  exact hrows

theorem slotsAllowed_freed_row {currentRows projectedRows slotLimit : Nat}
    (hrows : projectedRows ≤ currentRows) :
    slotsAllowed currentRows projectedRows slotLimit = true := by
  rw [slotsAllowed_eq]
  exact Nat.le_trans hrows (Nat.le_max_right slotLimit currentRows)

theorem slotsAllowed_full_bag_new_row {currentRows slotLimit : Nat}
    (hlimit : slotLimit ≤ currentRows) :
    slotsAllowed currentRows (currentRows + 1) slotLimit = false := by
  unfold slotsAllowed
  have hmax : max slotLimit currentRows = currentRows := Nat.max_eq_right hlimit
  rw [hmax, decide_eq_false_iff_not]
  omega

theorem remainingRowCount_full {rowAmount outgoingAmount : Nat}
    (h : rowAmount ≤ outgoingAmount) :
    remainingRowCount rowAmount outgoingAmount = 0 := by
  unfold remainingRowCount
  rw [if_neg (by omega)]

theorem remainingRowCount_partial {rowAmount outgoingAmount : Nat}
    (h : outgoingAmount < rowAmount) :
    remainingRowCount rowAmount outgoingAmount = 1 := by
  unfold remainingRowCount
  rw [if_pos h]

theorem remainingRowCount_le_one (rowAmount outgoingAmount : Nat) :
    remainingRowCount rowAmount outgoingAmount ≤ 1 := by
  unfold remainingRowCount
  split <;> omega

theorem weightAllowed_eq (currentLoad projectedLoad maxLoad : Rat) :
    weightAllowed currentLoad projectedLoad maxLoad = true ↔
      projectedLoad ≤ max maxLoad currentLoad := by
  unfold weightAllowed
  exact decide_eq_true_iff

theorem weightAllowed_under_limit_iff {currentLoad projectedLoad maxLoad : Rat}
    (h : currentLoad ≤ maxLoad) :
    weightAllowed currentLoad projectedLoad maxLoad = true ↔
      projectedLoad ≤ maxLoad := by
  rw [weightAllowed_eq, Rat.max_def]
  by_cases hle : maxLoad ≤ currentLoad
  · rw [if_pos hle]
    have heq : maxLoad = currentLoad := Rat.le_antisymm hle h
    rw [← heq]
  · rw [if_neg hle]

theorem weightAllowed_over_limit_iff {currentLoad projectedLoad maxLoad : Rat}
    (h : maxLoad ≤ currentLoad) :
    weightAllowed currentLoad projectedLoad maxLoad = true ↔
      projectedLoad ≤ currentLoad := by
  rw [weightAllowed_eq, Rat.max_def, if_pos h]

theorem weightAllowed_giveaway_over_limit {currentLoad projectedLoad maxLoad : Rat}
    (hlimit : maxLoad < currentLoad) (hload : projectedLoad ≤ currentLoad) :
    weightAllowed currentLoad projectedLoad maxLoad = true :=
  (weightAllowed_over_limit_iff (Rat.le_of_lt hlimit)).mpr hload

theorem weightAllowed_overweight_cannot_get_heavier {currentLoad projectedLoad maxLoad : Rat}
    (hlimit : maxLoad ≤ currentLoad) (hload : currentLoad < projectedLoad) :
    weightAllowed currentLoad projectedLoad maxLoad = false := by
  unfold weightAllowed
  rw [Rat.max_def, if_pos hlimit]
  exact decide_eq_false (Rat.not_le.mpr hload)

theorem weightAllowed_neutral_equal (currentLoad maxLoad : Rat) :
    weightAllowed currentLoad currentLoad maxLoad = true := by
  rw [weightAllowed_eq, Rat.max_def]
  by_cases h : maxLoad ≤ currentLoad
  · rw [if_pos h]
    exact Rat.le_refl
  · rw [if_neg h]
    exact Rat.le_of_lt (Rat.not_le.mp h)

theorem weightAllowed_mono_current {currentLoad1 currentLoad2 projectedLoad maxLoad : Rat}
    (h : weightAllowed currentLoad1 projectedLoad maxLoad = true)
    (hc : currentLoad1 ≤ currentLoad2) :
    weightAllowed currentLoad2 projectedLoad maxLoad = true := by
  rw [weightAllowed_eq] at h ⊢
  rw [Rat.max_def] at h ⊢
  by_cases hm1 : maxLoad ≤ currentLoad1
  · have hm2 : maxLoad ≤ currentLoad2 := Rat.le_trans hm1 hc
    rw [if_pos hm1] at h
    rw [if_pos hm2]
    exact Rat.le_trans h hc
  · by_cases hm2 : maxLoad ≤ currentLoad2
    · rw [if_neg hm1] at h
      rw [if_pos hm2]
      exact Rat.le_trans h hm2
    · rw [if_neg hm1] at h
      rw [if_neg hm2]
      exact h

theorem stackMergeAllowed_eq (targetAmount incomingAmount : Nat) :
    stackMergeAllowed targetAmount incomingAmount = true ↔
      targetAmount + incomingAmount ≤ maxStack := by
  unfold stackMergeAllowed
  exact decide_eq_true_iff

theorem stackMergeAllowed_overflow {targetAmount incomingAmount : Nat}
    (h : maxStack < targetAmount + incomingAmount) :
    stackMergeAllowed targetAmount incomingAmount = false := by
  unfold stackMergeAllowed
  rw [decide_eq_false_iff_not]
  omega

theorem stackMergeAllowed_known_values :
    stackMergeAllowed 0 maxStack = true ∧
      stackMergeAllowed (maxStack - 1) 1 = true ∧
      stackMergeAllowed maxStack 1 = false ∧
      stackMergeAllowed maxStack maxStack = false := by
  unfold stackMergeAllowed maxStack
  decide

theorem readyToSettle_iff (e : Escrow) :
    readyToSettle e = true ↔ e.aConfirmed = true ∧ e.bConfirmed = true := by
  unfold readyToSettle
  cases e.aConfirmed <;> cases e.bConfirmed <;> decide

theorem confirmA_idempotent (e : Escrow) : confirmA (confirmA e) = confirmA e := by
  cases e with
  | mk a b => cases a <;> simp [confirmA]

theorem confirmB_idempotent (e : Escrow) : confirmB (confirmB e) = confirmB e := by
  cases e with
  | mk a b => cases b <;> simp [confirmB]

theorem confirmA_then_B_ready (e : Escrow) :
    readyToSettle (confirmB (confirmA e)) = true := by
  cases e with
  | mk a b => cases a <;> cases b <;> decide

theorem cancelEscrow_not_ready (e : Escrow) :
    readyToSettle (cancelEscrow e) = false := rfl

theorem settleIfReady_none_not_ready (e : Escrow) (payload : Nat)
    (h : readyToSettle e = false) : settleIfReady e payload = none := by
  unfold settleIfReady
  simp [h]

theorem settleIfReady_some_ready (e : Escrow) (payload : Nat)
    (h : readyToSettle e = true) : settleIfReady e payload = some payload := by
  unfold settleIfReady
  simp [h]

theorem settle_total_conserved (a b : TradeBag) (offerA offerB : Offer)
    (hA : offerHeldBy a offerA) (hB : offerHeldBy b offerB) (x : Nat) :
    (settleSideA a b offerA offerB).count x +
        (settleSideB a b offerA offerB).count x =
      a.count x + b.count x := by
  unfold settleSideA settleSideB
  dsimp only
  have ha : offerA x ≤ a.count x := hA x
  have hb : offerB x ≤ b.count x := hB x
  have h1 : a.count x - offerA x + offerA x = a.count x := Nat.sub_add_cancel ha
  have h2 : b.count x - offerB x + offerB x = b.count x := Nat.sub_add_cancel hb
  omega

theorem settle_adena_conserved (a b : TradeBag) (offerA offerB : Offer)
    (hA : offerHeldBy a offerA) (hB : offerHeldBy b offerB) :
    (settleSideA a b offerA offerB).count 57 +
        (settleSideB a b offerA offerB).count 57 =
      a.count 57 + b.count 57 :=
  settle_total_conserved a b offerA offerB hA hB 57

theorem settle_empty_identity (a b : TradeBag) :
    (settleSideA a b (fun _ => 0) (fun _ => 0)).count = a.count ∧
      (settleSideB a b (fun _ => 0) (fun _ => 0)).count = b.count := by
  constructor
  · funext x
    simp [settleSideA]
  · funext x
    simp [settleSideB]

theorem settle_no_item_creation (a b : TradeBag) (offerA offerB : Offer)
    (hA : offerHeldBy a offerA) (hB : offerHeldBy b offerB) (x : Nat) :
    (settleSideA a b offerA offerB).count x + (settleSideB a b offerA offerB).count x =
      a.count x + b.count x :=
  settle_total_conserved a b offerA offerB hA hB x

theorem settle_stack_cap {a b : TradeBag} {offerA offerB : Offer} {x : Nat}
    (hdeliver : a.count x + offerB x ≤ maxStack) :
    (settleSideA a b offerA offerB).count x ≤ maxStack := by
  unfold settleSideA
  dsimp only
  have hsub : a.count x - offerA x ≤ a.count x := Nat.sub_le _ _
  omega

-- ## Player trade item eligibility and offer admission

theorem tradeTradable_iff (item : TradeItem) (class2 : Nat) :
    tradeTradable item class2 = true ↔
      0 < item.amount ∧ item.equipped = false ∧
      ¬ C4Spec.Items.isBeginnerShot item.selfId ∧ item.selfId ≠ 3870 ∧
      ¬ C4Spec.Items.isCastleRegalia item.selfId ∧ class2 ≠ 3 ∧
      item.isQuestKind = false ∧ item.isPetCollarKind = false ∧
      item.petLocked = false ∧ item.isReserved = false := by
  unfold tradeTradable
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem tradeTradable_known_values :
    tradeTradable { selfId := 1060, amount := 5, owned := 5 } 5 = true ∧
    tradeTradable { selfId := 57, amount := 100, owned := 100 } 4 = true ∧
    tradeTradable { selfId := 51, amount := 1, owned := 1 } 0 = true ∧
    tradeTradable { selfId := 51, amount := 1, owned := 1, equipped := true } 0 = false ∧
    tradeTradable { selfId := 5789, amount := 10, owned := 10 } 5 = false ∧
    tradeTradable { selfId := 5790, amount := 10, owned := 10 } 5 = false ∧
    tradeTradable { selfId := 3870, amount := 1, owned := 1, isQuestKind := true } 3 = false ∧
    tradeTradable { selfId := 6834, amount := 1, owned := 1 } 1 = false ∧
    tradeTradable { selfId := 6842, amount := 1, owned := 1 } 1 = true ∧
    tradeTradable { selfId := 1000, amount := 1, owned := 1, isQuestKind := true } 3 = false ∧
    tradeTradable { selfId := 2375, amount := 1, owned := 1, isPetCollarKind := true } 5 = false ∧
    tradeTradable { selfId := 2375, amount := 1, owned := 1, petLocked := true } 5 = false ∧
    tradeTradable { selfId := 1060, amount := 1, owned := 1 } 3 = false ∧
    tradeTradable { selfId := 1060, amount := 0, owned := 0 } 5 = false := by
  decide

theorem offerAllowed_iff (item : TradeItem) (class2 : Nat) (stackable : Bool)
    (duplicateObjectId : Bool) (lines lineLimit : Nat) :
    offerAllowed item class2 stackable duplicateObjectId lines lineLimit = true ↔
      tradeTradable item class2 = true ∧ 1 ≤ item.amount ∧ item.amount ≤ item.owned ∧
      (stackable = true ∨ item.amount = 1) ∧ duplicateObjectId = false ∧
      lines < lineLimit := by
  unfold offerAllowed
  simp [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, and_assoc]

theorem offerAllowed_known_values :
    offerAllowed { selfId := 1060, amount := 5, owned := 10 } 5 true false 0 64 = true ∧
    offerAllowed { selfId := 1060, amount := 11, owned := 10 } 5 true false 0 64 = false ∧
    offerAllowed { selfId := 51, amount := 1, owned := 1 } 0 false false 0 64 = true ∧
    offerAllowed { selfId := 51, amount := 2, owned := 2 } 0 false false 0 64 = false ∧
    offerAllowed { selfId := 51, amount := 1, owned := 1 } 0 false true 1 64 = false ∧
    offerAllowed { selfId := 1060, amount := 1, owned := 10 } 5 true false 64 64 = false ∧
    offerAllowed { selfId := 1060, amount := 1, owned := 10 } 5 true false 63 64 = true := by
  decide

theorem offerCheckLines_known_values :
    offerCheckLines { selfId := 1060, amount := 5, owned := 10 } 5 true false 0 64 = none ∧
    offerCheckLines { selfId := 1060, amount := 11, owned := 10 } 5 true false 0 64 = some .amount ∧
    offerCheckLines { selfId := 51, amount := 2, owned := 2 } 0 false false 0 64 = some .nonStackableCount ∧
    offerCheckLines { selfId := 51, amount := 1, owned := 1 } 0 false true 1 64 = some .duplicateObject ∧
    offerCheckLines { selfId := 1060, amount := 1, owned := 10 } 5 true false 64 64 = some .lineLimit ∧
    offerCheckLines { selfId := 51, amount := 1, owned := 1, equipped := true } 0 false false 0 64 = some .notTradable := by
  decide

/-- The C4 player-trade line limit is 64; the pre-cutover bot-trade limit of 8
is a documented bot policy delta (D2-12), not a C4 player rule. -/
theorem tradeLineLimit_policy_delta :
    jsBotTradeLineLimit < nativeTradeLineLimit ∧
    nativeTradeLineLimit = 64 ∧ jsBotTradeLineLimit = 8 ∧
    botTradeMinAdenaRetain = 1000 ∧ botTradeMaxItemAmount = 10000 := by
  decide

theorem offerAllowed_line_limit_boundary (item : TradeItem) (class2 : Nat) :
    offerAllowed item class2 true false 64 nativeTradeLineLimit = false ∧
    offerAllowed item class2 true false 63 nativeTradeLineLimit =
      offerAllowed item class2 true false 0 nativeTradeLineLimit := by
  unfold offerAllowed nativeTradeLineLimit
  simp

end C4Spec.Proofs.Trade
