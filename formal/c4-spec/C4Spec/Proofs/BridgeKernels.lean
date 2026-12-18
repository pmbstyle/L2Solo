import C4Spec.BridgeKernels

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.BridgeKernels

open C4Spec.BridgeKernels C4Spec.Economy C4Spec.Enchant C4Spec.Inventory C4Spec.Pet

/-! Clean-room proofs for the Aeneas bridge kernel definitions
    (`C4Spec.BridgeKernels`). Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

theorem maxEnchantHardLimit_eq : C4Spec.Enchant.maxEnchantHardLimit = 32767 := rfl

/-! ### Weight Penalty run-speed table -/

theorem weightPenaltyRunSpdPct_known_values :
    weightPenaltyRunSpdPct 0 = 100 ∧ weightPenaltyRunSpdPct 1 = 100 ∧
      weightPenaltyRunSpdPct 2 = 50 ∧ weightPenaltyRunSpdPct 3 = 50 ∧
      weightPenaltyRunSpdPct 4 = 0 := by decide

theorem weightPenaltyRunSpdPct_le_hundred (grade : Nat) :
    weightPenaltyRunSpdPct grade ≤ 100 := by
  unfold weightPenaltyRunSpdPct
  split
  · omega
  · split <;> omega

theorem weightPenaltyRunSpdPct_eq_wire_of_le_three {grade : Nat} (h : grade ≤ 3) :
    weightPenaltyRunSpdPct grade = weightPenaltyWireRunSpdPct grade := by
  unfold weightPenaltyRunSpdPct weightPenaltyWireRunSpdPct
  by_cases h1 : grade ≤ 1
  · have h2 : grade < 2 := by omega
    rw [if_pos h1, if_pos h2]
  · have h2 : ¬ grade < 2 := by omega
    rw [if_neg h1, if_pos h, if_neg h2]

theorem weightPenaltyRunSpdPct_at_four : weightPenaltyRunSpdPct 4 = 0 := by decide

/-! ### NPC liquidation price -/

theorem npcSellPrice_nonpos (base : Int) (h : base ≤ 0) : npcSellPrice base = 0 := by
  unfold npcSellPrice
  rw [if_pos h]

theorem npcSellPrice_pos_bounds (base : Int) (h : 0 < base) :
    1 ≤ npcSellPrice base ∧ npcSellPrice base ≤ base := by
  unfold npcSellPrice
  rw [if_neg (by omega : ¬ base ≤ 0)]
  constructor
  · exact Int.le_max_left 1 (base / 2)
  · rw [Int.max_le]
    exact ⟨by omega, Int.ediv_le_self (a := base) 2 (by omega)⟩

theorem npcSellPrice_known_values :
    npcSellPrice (-5) = 0 ∧ npcSellPrice 0 = 0 ∧ npcSellPrice 1 = 1 ∧
      npcSellPrice 2 = 1 ∧ npcSellPrice 3 = 1 ∧ npcSellPrice 4 = 2 ∧
      npcSellPrice 101 = 50 ∧ npcSellPrice 102 = 51 ∧
      npcSellPrice 2147483647 = 1073741823 := by decide

/-! ### Wallet transfer and stack split/merge -/

theorem transferAdena_some_spec (fromAdena toAdena amount f t : Nat)
    (h : transferAdena fromAdena toAdena amount = some (f, t)) :
    f = fromAdena - amount ∧ t = toAdena + amount ∧
      0 < amount ∧ fromAdena ≤ MAX_ADENA ∧ toAdena ≤ MAX_ADENA ∧
      amount ≤ fromAdena ∧ amount ≤ MAX_ADENA - toAdena := by
  unfold transferAdena at h
  by_cases h0 : amount = 0
  · rw [if_pos h0] at h; simp at h
  rw [if_neg h0] at h
  by_cases hf : MAX_ADENA < fromAdena
  · rw [if_pos hf] at h; simp at h
  rw [if_neg hf] at h
  by_cases ht : MAX_ADENA < toAdena
  · rw [if_pos ht] at h; simp at h
  rw [if_neg ht] at h
  by_cases hs : fromAdena < amount
  · rw [if_pos hs] at h; simp at h
  rw [if_neg hs] at h
  by_cases hr : MAX_ADENA - toAdena < amount
  · rw [if_pos hr] at h; simp at h
  rw [if_neg hr] at h
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨hfst, htst⟩ := h
  subst hfst; subst htst
  refine ⟨rfl, rfl, ?_, by omega, by omega, by omega, by omega⟩
  omega

theorem transferAdena_none_iff (fromAdena toAdena amount : Nat) :
    transferAdena fromAdena toAdena amount = none ↔
      amount = 0 ∨ MAX_ADENA < fromAdena ∨ MAX_ADENA < toAdena ∨
        fromAdena < amount ∨ MAX_ADENA - toAdena < amount := by
  unfold transferAdena
  by_cases h0 : amount = 0
  · rw [if_pos h0]; simp [h0]
  rw [if_neg h0]
  by_cases h1 : MAX_ADENA < fromAdena
  · rw [if_pos h1]; simp [h1]
  rw [if_neg h1]
  by_cases h2 : MAX_ADENA < toAdena
  · rw [if_pos h2]; simp [h2]
  rw [if_neg h2]
  by_cases h3 : fromAdena < amount
  · rw [if_pos h3]; simp [h3]
  rw [if_neg h3]
  by_cases h4 : MAX_ADENA - toAdena < amount
  · rw [if_pos h4]; simp [h4]
  rw [if_neg h4]
  simp [h0, h1, h2, h3, h4]

theorem transferAdena_some_iff (fromAdena toAdena amount : Nat) :
    (∃ f t, transferAdena fromAdena toAdena amount = some (f, t)) ↔
      0 < amount ∧ fromAdena ≤ MAX_ADENA ∧ toAdena ≤ MAX_ADENA ∧
        amount ≤ fromAdena ∧ amount ≤ MAX_ADENA - toAdena := by
  constructor
  · rintro ⟨f, t, h⟩
    obtain ⟨_, _, hpos, hfcap, htcap, hle, hroom⟩ := transferAdena_some_spec fromAdena toAdena amount f t h
    exact ⟨hpos, hfcap, htcap, hle, hroom⟩
  · intro h
    unfold transferAdena
    rw [if_neg (by omega : ¬ amount = 0), if_neg (by omega : ¬ MAX_ADENA < fromAdena),
      if_neg (by omega : ¬ MAX_ADENA < toAdena), if_neg (by omega : ¬ fromAdena < amount),
      if_neg (by omega : ¬ MAX_ADENA - toAdena < amount)]
    exact ⟨_, _, rfl⟩

theorem transferAdena_some_conservation {fromAdena toAdena amount f t : Nat}
    (h : transferAdena fromAdena toAdena amount = some (f, t)) :
    f + t = fromAdena + toAdena ∧ f ≤ MAX_ADENA ∧ t ≤ MAX_ADENA ∧
      f < fromAdena ∧ toAdena < t := by
  obtain ⟨rfl, rfl, hpos, hfcap, htcap, hle, hroom⟩ := transferAdena_some_spec fromAdena toAdena amount f t h
  refine ⟨by omega, by omega, by omega, by omega, by omega⟩

theorem splitStack_some_spec (current take f s : Nat)
    (h : splitStack current take = some (f, s)) :
    f = current - take ∧ s = take ∧ 0 < take ∧ current ≤ MAX_STACK ∧ take ≤ current := by
  unfold splitStack at h
  by_cases h0 : take = 0
  · rw [if_pos h0] at h; simp at h
  rw [if_neg h0] at h
  by_cases h1 : MAX_STACK < current
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : current < take
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨hf, hs⟩ := h
  subst hf; subst hs
  exact ⟨rfl, rfl, by omega, by omega, by omega⟩

theorem splitStack_none_iff (current take : Nat) :
    splitStack current take = none ↔ take = 0 ∨ MAX_STACK < current ∨ current < take := by
  unfold splitStack
  by_cases h0 : take = 0
  · rw [if_pos h0]; simp [h0]
  rw [if_neg h0]
  by_cases h1 : MAX_STACK < current
  · rw [if_pos h1]; simp [h1]
  rw [if_neg h1]
  by_cases h2 : current < take
  · rw [if_pos h2]; simp [h2]
  rw [if_neg h2]
  simp [h0, h1, h2]

theorem splitStack_some_iff (current take : Nat) :
    (∃ f s, splitStack current take = some (f, s)) ↔
      0 < take ∧ current ≤ MAX_STACK ∧ take ≤ current := by
  constructor
  · rintro ⟨f, s, h⟩
    obtain ⟨_, _, hpos, hcur, hle⟩ := splitStack_some_spec current take f s h
    exact ⟨hpos, hcur, hle⟩
  · intro h
    unfold splitStack
    rw [if_neg (by omega : ¬ take = 0), if_neg (by omega : ¬ MAX_STACK < current),
      if_neg (by omega : ¬ current < take)]
    exact ⟨_, _, rfl⟩

theorem splitStack_conservation {current take f s : Nat}
    (h : splitStack current take = some (f, s)) :
    f + s = current ∧ 0 < s ∧ f < current ∧ s ≤ MAX_STACK ∧ f ≤ MAX_STACK := by
  obtain ⟨rfl, rfl, hpos, hcur, hle⟩ := splitStack_some_spec current take f s h
  refine ⟨by omega, hpos, by omega, by omega, by omega⟩

theorem splitStack_known_values :
    splitStack 100 30 = some (70, 30) ∧ splitStack 100 100 = some (0, 100) ∧
      splitStack 5 0 = none ∧ splitStack 5 6 = none := by decide

theorem mergeStacks_some_spec (dst src maxStack f s : Nat)
    (h : mergeStacks dst src maxStack = some (f, s)) :
    f = dst + min src (maxStack - dst) ∧ s = src - min src (maxStack - dst) ∧
      0 < maxStack ∧ maxStack ≤ MAX_STACK ∧ dst ≤ maxStack ∧ src ≤ MAX_STACK := by
  unfold mergeStacks at h
  by_cases h0 : maxStack = 0
  · rw [if_pos h0] at h; simp at h
  rw [if_neg h0] at h
  by_cases h1 : MAX_STACK < maxStack
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : maxStack < dst
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  by_cases h3 : MAX_STACK < src
  · rw [if_pos h3] at h; simp at h
  rw [if_neg h3] at h
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨hf, hs⟩ := h
  subst hf; subst hs
  exact ⟨rfl, rfl, by omega, by omega, by omega, by omega⟩

theorem mergeStacks_none_iff (dst src maxStack : Nat) :
    mergeStacks dst src maxStack = none ↔
      maxStack = 0 ∨ MAX_STACK < maxStack ∨ maxStack < dst ∨ MAX_STACK < src := by
  unfold mergeStacks
  by_cases h0 : maxStack = 0
  · rw [if_pos h0]; simp [h0]
  rw [if_neg h0]
  by_cases h1 : MAX_STACK < maxStack
  · rw [if_pos h1]; simp [h1]
  rw [if_neg h1]
  by_cases h2 : maxStack < dst
  · rw [if_pos h2]; simp [h2]
  rw [if_neg h2]
  by_cases h3 : MAX_STACK < src
  · rw [if_pos h3]; simp [h3]
  rw [if_neg h3]
  simp [h0, h1, h2, h3]

theorem mergeStacks_some_iff (dst src maxStack : Nat) :
    (∃ f s, mergeStacks dst src maxStack = some (f, s)) ↔
      0 < maxStack ∧ maxStack ≤ MAX_STACK ∧ dst ≤ maxStack ∧ src ≤ MAX_STACK := by
  constructor
  · rintro ⟨f, s, h⟩
    obtain ⟨_, _, hpos, hcap, hdst, hsrc⟩ := mergeStacks_some_spec dst src maxStack f s h
    exact ⟨hpos, hcap, hdst, hsrc⟩
  · intro ⟨hpos, hcap, hdst, hsrc⟩
    unfold mergeStacks
    rw [if_neg (by omega : ¬ maxStack = 0), if_neg (by omega : ¬ MAX_STACK < maxStack),
      if_neg (by omega : ¬ maxStack < dst), if_neg (by omega : ¬ MAX_STACK < src)]
    exact ⟨_, _, rfl⟩

theorem mergeStacks_conservation {dst src maxStack f s : Nat}
    (h : mergeStacks dst src maxStack = some (f, s)) :
    f + s = dst + src ∧ dst ≤ f ∧ f ≤ maxStack ∧ f ≤ MAX_STACK ∧ s ≤ src := by
  obtain ⟨rfl, rfl, hpos, hcap, hdst, hsrc⟩ := mergeStacks_some_spec dst src maxStack f s h
  have hmoved_src : min src (maxStack - dst) ≤ src := Nat.min_le_left _ _
  have hmoved_room : min src (maxStack - dst) ≤ maxStack - dst := Nat.min_le_right _ _
  refine ⟨by omega, by omega, by omega, by omega, by omega⟩

theorem mergeStacks_known_values :
    mergeStacks 40 30 100 = some (70, 0) ∧
      mergeStacks 40 100 100 = some (100, 40) ∧
      mergeStacks 10 5 10 = some (10, 5) ∧
      mergeStacks 0 5 0 = none ∧
      mergeStacks 100 5 50 = none := by decide

/-! ### Warehouse fee and deposit/withdraw transitions -/

theorem warehouseDepositFee_some_spec (slotCount fee : Nat)
    (h : warehouseDepositFee slotCount = some fee) :
    fee = slotCount * 30 ∧ fee ≤ MAX_ADENA := by
  unfold warehouseDepositFee warehouseDepositFeePerSlot at h
  by_cases h0 : MAX_ADENA / 30 < slotCount
  · rw [if_pos h0] at h; simp at h
  rw [if_neg h0] at h
  simp only [Option.some.injEq] at h
  subst h
  refine ⟨rfl, ?_⟩
  have hbound : MAX_ADENA / 30 = 71582788 := by decide
  omega

theorem warehouseDepositFee_none_iff (slotCount : Nat) :
    warehouseDepositFee slotCount = none ↔ MAX_ADENA / 30 < slotCount := by
  unfold warehouseDepositFee warehouseDepositFeePerSlot
  by_cases h0 : MAX_ADENA / 30 < slotCount
  · rw [if_pos h0]; simp [h0]
  · rw [if_neg h0]; simp [h0]

theorem warehouseDepositFee_known_values :
    warehouseDepositFee 0 = some 0 ∧ warehouseDepositFee 1 = some 30 ∧
      warehouseDepositFee 10 = some 300 ∧
      warehouseDepositFee 71582788 = some 2147483640 ∧
      warehouseDepositFee 71582789 = none := by decide

theorem warehouseDeposit_some_spec (st : WarehouseLedger) (itemCount fee : Nat)
    (res : WarehouseLedger) (h : warehouseDeposit st itemCount fee = some res) :
    res.invAdena = st.invAdena - fee ∧ res.whAdena = st.whAdena ∧
      res.invItem = st.invItem - itemCount ∧ res.whItem = st.whItem + itemCount ∧
      0 < itemCount ∧ st.invAdena ≤ MAX_ADENA ∧ st.whAdena ≤ MAX_ADENA ∧
      st.invItem ≤ MAX_STACK ∧ st.whItem ≤ MAX_STACK ∧ fee ≤ st.invAdena ∧
      itemCount ≤ st.invItem ∧ itemCount ≤ MAX_STACK - st.whItem := by
  unfold warehouseDeposit at h
  by_cases h0 : itemCount = 0
  · rw [if_pos h0] at h; simp at h
  rw [if_neg h0] at h
  by_cases h1 : MAX_ADENA < st.invAdena
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : MAX_ADENA < st.whAdena
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  by_cases h3 : MAX_STACK < st.invItem
  · rw [if_pos h3] at h; simp at h
  rw [if_neg h3] at h
  by_cases h4 : MAX_STACK < st.whItem
  · rw [if_pos h4] at h; simp at h
  rw [if_neg h4] at h
  by_cases h5 : st.invAdena < fee
  · rw [if_pos h5] at h; simp at h
  rw [if_neg h5] at h
  by_cases h6 : st.invItem < itemCount
  · rw [if_pos h6] at h; simp at h
  rw [if_neg h6] at h
  by_cases h7 : MAX_STACK - st.whItem < itemCount
  · rw [if_pos h7] at h; simp at h
  rw [if_neg h7] at h
  simp only [Option.some.injEq] at h
  subst h
  exact ⟨rfl, rfl, rfl, rfl, by omega, by omega, by omega, by omega, by omega,
    by omega, by omega, by omega⟩

theorem warehouseDeposit_none_iff (st : WarehouseLedger) (itemCount fee : Nat) :
    warehouseDeposit st itemCount fee = none ↔
      itemCount = 0 ∨ MAX_ADENA < st.invAdena ∨ MAX_ADENA < st.whAdena ∨
        MAX_STACK < st.invItem ∨ MAX_STACK < st.whItem ∨
        st.invAdena < fee ∨ st.invItem < itemCount ∨
        MAX_STACK - st.whItem < itemCount := by
  unfold warehouseDeposit
  by_cases h0 : itemCount = 0
  · rw [if_pos h0]; simp [h0]
  rw [if_neg h0]
  by_cases h1 : MAX_ADENA < st.invAdena
  · rw [if_pos h1]; simp [h1]
  rw [if_neg h1]
  by_cases h2 : MAX_ADENA < st.whAdena
  · rw [if_pos h2]; simp [h2]
  rw [if_neg h2]
  by_cases h3 : MAX_STACK < st.invItem
  · rw [if_pos h3]; simp [h3]
  rw [if_neg h3]
  by_cases h4 : MAX_STACK < st.whItem
  · rw [if_pos h4]; simp [h4]
  rw [if_neg h4]
  by_cases h5 : st.invAdena < fee
  · rw [if_pos h5]; simp [h5]
  rw [if_neg h5]
  by_cases h6 : st.invItem < itemCount
  · rw [if_pos h6]; simp [h6]
  rw [if_neg h6]
  by_cases h7 : MAX_STACK - st.whItem < itemCount
  · rw [if_pos h7]; simp [h7]
  rw [if_neg h7]
  simp [h0, h1, h2, h3, h4, h5, h6, h7]

theorem warehouseDeposit_conservation {st : WarehouseLedger} {itemCount fee : Nat}
    {res : WarehouseLedger} (h : warehouseDeposit st itemCount fee = some res) :
    res.invItem + res.whItem = st.invItem + st.whItem ∧
      res.invAdena + fee = st.invAdena ∧ res.whAdena = st.whAdena ∧
      res.invAdena ≤ MAX_ADENA ∧ res.whAdena ≤ MAX_ADENA ∧
      res.invItem ≤ MAX_STACK ∧ res.whItem ≤ MAX_STACK := by
  obtain ⟨h1, h2, h3, h4, hpos, hcap1, hcap2, hcap3, hcap4, hfee, hit, hroom⟩ :=
    warehouseDeposit_some_spec st itemCount fee res h
  refine ⟨?_, ?_, h2, ?_, ?_, ?_, ?_⟩ <;> omega

theorem warehouseDeposit_known_values :
    warehouseDeposit { invAdena := 1000, whAdena := 0, invItem := 10, whItem := 5 } 3 90 =
      some { invAdena := 910, whAdena := 0, invItem := 7, whItem := 8 } ∧
    warehouseDeposit { invAdena := 1000, whAdena := 0, invItem := 10, whItem := 5 } 0 90 = none ∧
    warehouseDeposit { invAdena := 50, whAdena := 0, invItem := 10, whItem := 5 } 3 90 = none := by decide

theorem warehouseWithdraw_some_spec (st : WarehouseLedger) (itemCount : Nat)
    (res : WarehouseLedger) (h : warehouseWithdraw st itemCount = some res) :
    res.invAdena = st.invAdena ∧ res.whAdena = st.whAdena ∧
      res.invItem = st.invItem + itemCount ∧ res.whItem = st.whItem - itemCount ∧
      0 < itemCount ∧ st.invAdena ≤ MAX_ADENA ∧ st.whAdena ≤ MAX_ADENA ∧
      st.invItem ≤ MAX_STACK ∧ st.whItem ≤ MAX_STACK ∧ itemCount ≤ st.whItem ∧
      itemCount ≤ MAX_STACK - st.invItem := by
  unfold warehouseWithdraw at h
  by_cases h0 : itemCount = 0
  · rw [if_pos h0] at h; simp at h
  rw [if_neg h0] at h
  by_cases h1 : MAX_ADENA < st.invAdena
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : MAX_ADENA < st.whAdena
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  by_cases h3 : MAX_STACK < st.invItem
  · rw [if_pos h3] at h; simp at h
  rw [if_neg h3] at h
  by_cases h4 : MAX_STACK < st.whItem
  · rw [if_pos h4] at h; simp at h
  rw [if_neg h4] at h
  by_cases h5 : st.whItem < itemCount
  · rw [if_pos h5] at h; simp at h
  rw [if_neg h5] at h
  by_cases h6 : MAX_STACK - st.invItem < itemCount
  · rw [if_pos h6] at h; simp at h
  rw [if_neg h6] at h
  simp only [Option.some.injEq] at h
  subst h
  exact ⟨rfl, rfl, rfl, rfl, by omega, by omega, by omega, by omega, by omega,
    by omega, by omega⟩

theorem warehouseWithdraw_none_iff (st : WarehouseLedger) (itemCount : Nat) :
    warehouseWithdraw st itemCount = none ↔
      itemCount = 0 ∨ MAX_ADENA < st.invAdena ∨ MAX_ADENA < st.whAdena ∨
        MAX_STACK < st.invItem ∨ MAX_STACK < st.whItem ∨
        st.whItem < itemCount ∨ MAX_STACK - st.invItem < itemCount := by
  unfold warehouseWithdraw
  by_cases h0 : itemCount = 0
  · rw [if_pos h0]; simp [h0]
  rw [if_neg h0]
  by_cases h1 : MAX_ADENA < st.invAdena
  · rw [if_pos h1]; simp [h1]
  rw [if_neg h1]
  by_cases h2 : MAX_ADENA < st.whAdena
  · rw [if_pos h2]; simp [h2]
  rw [if_neg h2]
  by_cases h3 : MAX_STACK < st.invItem
  · rw [if_pos h3]; simp [h3]
  rw [if_neg h3]
  by_cases h4 : MAX_STACK < st.whItem
  · rw [if_pos h4]; simp [h4]
  rw [if_neg h4]
  by_cases h5 : st.whItem < itemCount
  · rw [if_pos h5]; simp [h5]
  rw [if_neg h5]
  by_cases h6 : MAX_STACK - st.invItem < itemCount
  · rw [if_pos h6]; simp [h6]
  rw [if_neg h6]
  simp [h0, h1, h2, h3, h4, h5, h6]

theorem warehouseWithdraw_conservation {st : WarehouseLedger} {itemCount : Nat}
    {res : WarehouseLedger} (h : warehouseWithdraw st itemCount = some res) :
    res.invItem + res.whItem = st.invItem + st.whItem ∧
      res.invAdena = st.invAdena ∧ res.whAdena = st.whAdena ∧
      res.invAdena ≤ MAX_ADENA ∧ res.whAdena ≤ MAX_ADENA ∧
      res.invItem ≤ MAX_STACK ∧ res.whItem ≤ MAX_STACK := by
  obtain ⟨h1, h2, h3, h4, hpos, hcap1, hcap2, hcap3, hcap4, hwh, hroom⟩ :=
    warehouseWithdraw_some_spec st itemCount res h
  refine ⟨?_, h1, h2, ?_, ?_, ?_, ?_⟩ <;> omega

theorem warehouseWithdraw_known_values :
    warehouseWithdraw { invAdena := 910, whAdena := 0, invItem := 7, whItem := 8 } 3 =
      some { invAdena := 910, whAdena := 0, invItem := 10, whItem := 5 } ∧
    warehouseWithdraw { invAdena := 910, whAdena := 0, invItem := 7, whItem := 8 } 0 = none ∧
    warehouseWithdraw { invAdena := 910, whAdena := 0, invItem := 7, whItem := 2 } 3 = none := by decide

theorem warehouseDepositThenWithdraw_deposit_spec (st : WarehouseLedger)
    (depCount wdCount fee : Nat) {st2 : WarehouseLedger}
    (h : warehouseDepositThenWithdraw st depCount wdCount fee = some st2) :
    ∃ st1, warehouseDeposit st depCount fee = some st1 ∧
      warehouseWithdraw st1 wdCount = some st2 := by
  unfold warehouseDepositThenWithdraw at h
  split at h
  · simp at h
  · rename_i st1 hdep
    exact ⟨st1, hdep, h⟩

theorem warehouseDepositThenWithdraw_conservation (st : WarehouseLedger)
    (depCount wdCount fee : Nat) {st2 : WarehouseLedger}
    (h : warehouseDepositThenWithdraw st depCount wdCount fee = some st2) :
    st2.invItem + st2.whItem = st.invItem + st.whItem ∧
      st2.invAdena + fee = st.invAdena ∧
      st2.invItem ≤ MAX_STACK ∧ st2.whItem ≤ MAX_STACK := by
  obtain ⟨st1, hd, hw⟩ := warehouseDepositThenWithdraw_deposit_spec st depCount wdCount fee h
  obtain ⟨d1, d2, d3, d4, dpos, dc1, dc2, dc3, dc4, dfee, dhit, droom⟩ :=
    warehouseDeposit_some_spec st depCount fee st1 hd
  obtain ⟨w1, w2, w3, w4, wpos, wc1, wc2, wc3, wc4, whit, wroom⟩ :=
    warehouseWithdraw_some_spec st1 wdCount st2 hw
  refine ⟨?_, ?_, ?_, ?_⟩ <;> omega

/-! ### Enchant outcome transition -/

theorem effectiveEnchantMax_le_hard_of_not_gt (maxLevel : Nat)
    (h : ¬ C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel) :
    effectiveEnchantMax maxLevel ≤ C4Spec.Enchant.maxEnchantHardLimit := by
  unfold effectiveEnchantMax at h ⊢
  by_cases hz : maxLevel = 0
  · rw [if_pos hz]; omega
  · rw [if_neg hz]; rw [if_neg hz] at h; omega

theorem enchantOutcome_none_iff (level safeLevel maxLevel : Nat) (success blessed : Bool) :
    enchantOutcome level safeLevel maxLevel success blessed = none ↔
      C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel ∨
        effectiveEnchantMax maxLevel ≤ level := by
  unfold enchantOutcome
  dsimp only
  by_cases h1 : C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel
  · rw [if_pos h1]; simp [h1]
  rw [if_neg h1]
  by_cases h2 : effectiveEnchantMax maxLevel ≤ level
  · rw [if_pos h2]; simp [h1, h2]
  rw [if_neg h2]
  by_cases h3 : level < safeLevel
  · rw [if_pos h3]; simp [h1, h2]
  rw [if_neg h3]
  by_cases h4 : success
  · rw [if_pos h4]; simp [h1, h2]
  rw [if_neg h4]
  by_cases h5 : blessed
  · rw [if_pos h5]; simp [h1, h2]
  rw [if_neg h5]
  simp [h1, h2]

theorem enchantOutcome_safe (level safeLevel maxLevel : Nat) (success blessed : Bool)
    (hhard : ¬ C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel)
    (hlevel : ¬ effectiveEnchantMax maxLevel ≤ level) (hsafe : level < safeLevel) :
    enchantOutcome level safeLevel maxLevel success blessed = some (level + 1, false) := by
  unfold enchantOutcome
  dsimp only
  rw [if_neg hhard, if_neg hlevel, if_pos hsafe]

theorem enchantOutcome_success (level safeLevel maxLevel : Nat) (blessed : Bool)
    (hhard : ¬ C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel)
    (hlevel : ¬ effectiveEnchantMax maxLevel ≤ level) (hnotsafe : ¬ level < safeLevel) :
    enchantOutcome level safeLevel maxLevel true blessed = some (level + 1, false) := by
  unfold enchantOutcome
  dsimp only
  rw [if_neg hhard, if_neg hlevel, if_neg hnotsafe]
  simp

theorem enchantOutcome_level_le_hard (level safeLevel maxLevel : Nat) (success blessed : Bool)
    {newLevel : Nat} {broken : Bool}
    (h : enchantOutcome level safeLevel maxLevel success blessed = some (newLevel, broken)) :
    newLevel ≤ C4Spec.Enchant.maxEnchantHardLimit := by
  unfold enchantOutcome at h
  dsimp only at h
  by_cases h1 : C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : effectiveEnchantMax maxLevel ≤ level
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  have heff : effectiveEnchantMax maxLevel ≤ C4Spec.Enchant.maxEnchantHardLimit :=
    effectiveEnchantMax_le_hard_of_not_gt maxLevel h1
  by_cases h3 : level < safeLevel
  · rw [if_pos h3] at h
    simp only [Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, _⟩ := h; omega
  rw [if_neg h3] at h
  by_cases h4 : success
  · rw [if_pos h4] at h
    simp only [Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, _⟩ := h; omega
  rw [if_neg h4] at h
  by_cases h5 : blessed
  · rw [if_pos h5] at h
    simp only [Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, _⟩ := h; omega
  rw [if_neg h5] at h
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨rfl, _⟩ := h; omega

theorem enchantOutcome_blessed_never_breaks (level safeLevel maxLevel : Nat) (success : Bool)
    {newLevel : Nat} {broken : Bool}
    (h : enchantOutcome level safeLevel maxLevel success true = some (newLevel, broken)) :
    broken = false := by
  unfold enchantOutcome at h
  dsimp only at h
  by_cases h1 : C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : effectiveEnchantMax maxLevel ≤ level
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  by_cases h3 : level < safeLevel
  · rw [if_pos h3] at h
    simp only [Option.some.injEq, Prod.mk.injEq] at h; exact h.2.symm
  rw [if_neg h3] at h
  by_cases h4 : success
  · rw [if_pos h4] at h
    simp only [Option.some.injEq, Prod.mk.injEq] at h; exact h.2.symm
  rw [if_neg h4] at h
  simp only [if_true, Option.some.injEq, Prod.mk.injEq] at h; exact h.2.symm

theorem enchantOutcome_broken_resets (level safeLevel maxLevel : Nat) (success blessed : Bool)
    {newLevel : Nat} {broken : Bool}
    (h : enchantOutcome level safeLevel maxLevel success blessed = some (newLevel, broken))
    (hb : broken = true) : newLevel = 0 := by
  unfold enchantOutcome at h
  dsimp only at h
  by_cases h1 : C4Spec.Enchant.maxEnchantHardLimit < effectiveEnchantMax maxLevel
  · rw [if_pos h1] at h; simp at h
  rw [if_neg h1] at h
  by_cases h2 : effectiveEnchantMax maxLevel ≤ level
  · rw [if_pos h2] at h; simp at h
  rw [if_neg h2] at h
  by_cases h3 : level < safeLevel
  · rw [if_pos h3] at h; rw [hb] at h; simp at h
  rw [if_neg h3] at h
  by_cases h4 : success
  · rw [if_pos h4] at h; rw [hb] at h; simp at h
  rw [if_neg h4] at h
  by_cases h5 : blessed
  · rw [if_pos h5] at h; rw [hb] at h; simp at h
  rw [if_neg h5] at h
  simp only [Option.some.injEq, Prod.mk.injEq] at h; exact h.1.symm

theorem enchantOutcome_known_values :
    enchantOutcome 5 3 10 false true = some (0, false) ∧
      enchantOutcome 5 3 10 false false = some (0, true) ∧
      enchantOutcome 5 3 10 true false = some (6, false) ∧
      enchantOutcome 2 3 10 false false = some (3, false) ∧
      enchantOutcome 10 3 10 false false = none ∧
      enchantOutcome 10 3 0 false false = some (0, true) ∧
      enchantOutcome 32767 3 0 false false = none ∧
      enchantOutcome 32766 3 0 true false = some (32767, false) ∧
      enchantOutcome 10 3 32768 false false = none := by decide

/-! ### Servitor kill EXP penalty table -/

theorem servitorExpPenaltyPct_le_ninety (skillId : Nat) :
    servitorExpPenaltyPct skillId ≤ 90 := by
  unfold servitorExpPenaltyPct
  by_cases h1 : 1331 ≤ skillId ∧ skillId ≤ 1333
  · rw [if_pos h1]; omega
  rw [if_neg h1]
  by_cases h2 : 1276 ≤ skillId ∧ skillId ≤ 1278
  · rw [if_pos h2]; omega
  rw [if_neg h2]
  by_cases h3 : skillId = 25 ∨ skillId = 283 ∨ skillId = 1129 ∨ skillId = 1334
  · rw [if_pos h3]; omega
  rw [if_neg h3]
  by_cases h4 : skillId = 301 ∨ skillId = 1111 ∨ skillId = 1128 ∨ skillId = 1226
  · rw [if_pos h4]; omega
  rw [if_neg h4]
  by_cases h5 : skillId = 1154 ∨ skillId = 1225 ∨ skillId = 1227 ∨ skillId = 1228
  · rw [if_pos h5]; omega
  rw [if_neg h5]; omega

theorem servitorExpPenaltyPct_in_table (skillId : Nat) :
    servitorExpPenaltyPct skillId = 0 ∨ servitorExpPenaltyPct skillId = 5 ∨
      servitorExpPenaltyPct skillId = 10 ∨ servitorExpPenaltyPct skillId = 15 ∨
      servitorExpPenaltyPct skillId = 30 ∨ servitorExpPenaltyPct skillId = 90 := by
  unfold servitorExpPenaltyPct
  by_cases h1 : 1331 ≤ skillId ∧ skillId ≤ 1333
  · rw [if_pos h1]; simp
  rw [if_neg h1]
  by_cases h2 : 1276 ≤ skillId ∧ skillId ≤ 1278
  · rw [if_pos h2]; simp
  rw [if_neg h2]
  by_cases h3 : skillId = 25 ∨ skillId = 283 ∨ skillId = 1129 ∨ skillId = 1334
  · rw [if_pos h3]; simp
  rw [if_neg h3]
  by_cases h4 : skillId = 301 ∨ skillId = 1111 ∨ skillId = 1128 ∨ skillId = 1226
  · rw [if_pos h4]; simp
  rw [if_neg h4]
  by_cases h5 : skillId = 1154 ∨ skillId = 1225 ∨ skillId = 1227 ∨ skillId = 1228
  · rw [if_pos h5]; simp
  rw [if_neg h5]; simp

theorem servitorExpPenaltyPct_known_values :
    servitorExpPenaltyPct 1331 = 5 ∧ servitorExpPenaltyPct 1332 = 5 ∧
      servitorExpPenaltyPct 1333 = 5 ∧ servitorExpPenaltyPct 1276 = 10 ∧
      servitorExpPenaltyPct 1277 = 10 ∧ servitorExpPenaltyPct 1278 = 10 ∧
      servitorExpPenaltyPct 25 = 15 ∧ servitorExpPenaltyPct 283 = 15 ∧
      servitorExpPenaltyPct 1129 = 15 ∧ servitorExpPenaltyPct 1334 = 15 ∧
      servitorExpPenaltyPct 301 = 30 ∧ servitorExpPenaltyPct 1111 = 30 ∧
      servitorExpPenaltyPct 1128 = 30 ∧ servitorExpPenaltyPct 1226 = 30 ∧
      servitorExpPenaltyPct 1154 = 90 ∧ servitorExpPenaltyPct 1225 = 90 ∧
      servitorExpPenaltyPct 1227 = 90 ∧ servitorExpPenaltyPct 1228 = 90 ∧
      servitorExpPenaltyPct 0 = 0 ∧ servitorExpPenaltyPct 1 = 0 ∧
      servitorExpPenaltyPct 1330 = 0 ∧ servitorExpPenaltyPct 1335 = 0 ∧
      servitorExpPenaltyPct 1275 = 0 ∧ servitorExpPenaltyPct 1279 = 0 ∧
      servitorExpPenaltyPct 4294967295 = 0 := by decide

end C4Spec.Proofs.BridgeKernels
