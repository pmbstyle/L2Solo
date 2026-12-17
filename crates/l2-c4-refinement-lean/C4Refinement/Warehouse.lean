import Aeneas
import C4Spec
import EconomyLean.L2EconomyVerified
import EconomyLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Warehouse

/-! ## Warehouse kernel Impl=Spec bridge

Refines the extracted `l2_economy_verified` warehouse fee and
deposit/withdraw transitions to `C4Spec.BridgeKernels` (`WarehouseLedger`).
The extracted state fields map to the ledger fields: `inv_adena -> invAdena`,
`wh_adena -> whAdena`, `inv_item -> invItem`, `wh_item -> whItem`. -/

theorem maxAdena_val : l2_economy_verified.MAX_ADENA.val = C4Spec.Economy.MAX_ADENA := by
  unfold l2_economy_verified.MAX_ADENA C4Spec.Economy.MAX_ADENA
  rfl

theorem maxStack_val : l2_economy_verified.MAX_STACK.val = C4Spec.BridgeKernels.MAX_STACK := by
  unfold l2_economy_verified.MAX_STACK C4Spec.BridgeKernels.MAX_STACK
  rfl

theorem feePerSlot_val :
    l2_economy_verified.WAREHOUSE_DEPOSIT_FEE_PER_SLOT.val =
      C4Spec.BridgeKernels.warehouseDepositFeePerSlot := by
  unfold l2_economy_verified.WAREHOUSE_DEPOSIT_FEE_PER_SLOT
    C4Spec.BridgeKernels.warehouseDepositFeePerSlot
  rfl

theorem u64_gt_maxAdena_iff (x : Std.U64) :
    (x > l2_economy_verified.MAX_ADENA) ↔ C4Spec.Economy.MAX_ADENA < x.val := by
  rw [gt_iff_lt, UScalar.lt_equiv, maxAdena_val]

theorem u64_gt_maxStack_iff (x : Std.U64) :
    (x > l2_economy_verified.MAX_STACK) ↔ C4Spec.BridgeKernels.MAX_STACK < x.val := by
  rw [gt_iff_lt, UScalar.lt_equiv, maxStack_val]

theorem warehouse_deposit_fee_wp (slot_count : Std.U64) :
    l2_economy_verified.warehouse_deposit_fee slot_count ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.warehouseDepositFee slot_count.val = none
      | some fee => C4Spec.BridgeKernels.warehouseDepositFee slot_count.val = some fee.val ⦄ := by
  unfold l2_economy_verified.warehouse_deposit_fee C4Spec.BridgeKernels.warehouseDepositFee
  step as ⟨ i, hi ⟩
  · rw [feePerSlot_val]; decide
  · have hi' : i.val = C4Spec.Economy.MAX_ADENA / C4Spec.BridgeKernels.warehouseDepositFeePerSlot := by
      rw [← maxAdena_val, ← feePerSlot_val]
      exact hi
    by_cases hlt : C4Spec.Economy.MAX_ADENA / C4Spec.BridgeKernels.warehouseDepositFeePerSlot <
        slot_count.val
    · have hlt' : slot_count > i := by
        rw [gt_iff_lt, UScalar.lt_equiv, hi']; exact hlt
      simp only [if_pos hlt, if_pos hlt', WP.spec_ok]
    · have hlt' : ¬ slot_count > i := by
        intro h; apply hlt; rw [← hi']; exact (UScalar.lt_equiv i slot_count).mp h
      simp only [if_neg hlt, if_neg hlt']
      step as ⟨ i1, hi1 ⟩
      · have hf : C4Spec.BridgeKernels.warehouseDepositFeePerSlot = 30 := rfl
        rw [U64.max_eq, feePerSlot_val, hf]
        have ha : C4Spec.Economy.MAX_ADENA / C4Spec.BridgeKernels.warehouseDepositFeePerSlot = 71582788 := by decide
        have hle : slot_count.val ≤ 71582788 := by omega
        omega
      · rw [hi1, feePerSlot_val]

theorem warehouse_deposit_fee_refines (slot_count : Std.U64) :
    ∀ r, l2_economy_verified.warehouse_deposit_fee slot_count = ok r →
      match r with
      | none => C4Spec.BridgeKernels.warehouseDepositFee slot_count.val = none
      | some fee => C4Spec.BridgeKernels.warehouseDepositFee slot_count.val = some fee.val := by
  intro r hr
  have h := warehouse_deposit_fee_wp slot_count
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem warehouse_deposit_wp (st : l2_economy_verified.WarehouseState)
    (item_count fee : Std.U64) :
    l2_economy_verified.warehouse_deposit st item_count fee ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.warehouseDeposit
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val fee.val = none
      | some res => ∃ s, C4Spec.BridgeKernels.warehouseDeposit
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val fee.val = some s ∧
          s.invAdena = res.inv_adena.val ∧ s.whAdena = res.wh_adena.val ∧
          s.invItem = res.inv_item.val ∧ s.whItem = res.wh_item.val ⦄ := by
  unfold l2_economy_verified.warehouse_deposit C4Spec.BridgeKernels.warehouseDeposit
  by_cases h0 : item_count.val = 0
  · have h0' : item_count = 0#u64 := UScalar.eq_of_val_eq (by rw [h0]; decide)
    simp only [if_pos h0', if_pos h0, WP.spec_ok]
  · have h0' : ¬ item_count = 0#u64 := by
      intro h; apply h0; have := UScalar.val_eq_of_eq h; rw [this]; decide
    simp only [if_neg h0', if_neg h0]
    by_cases h1 : C4Spec.Economy.MAX_ADENA < st.inv_adena.val
    · have h1' : st.inv_adena > l2_economy_verified.MAX_ADENA := (u64_gt_maxAdena_iff st.inv_adena).mpr h1
      simp only [if_pos h1, if_pos h1', WP.spec_ok]
    · have h1' : ¬ st.inv_adena > l2_economy_verified.MAX_ADENA := by
        intro h; exact h1 ((u64_gt_maxAdena_iff st.inv_adena).mp h)
      simp only [if_neg h1, if_neg h1']
      by_cases h2 : C4Spec.Economy.MAX_ADENA < st.wh_adena.val
      · have h2' : st.wh_adena > l2_economy_verified.MAX_ADENA :=
          (u64_gt_maxAdena_iff st.wh_adena).mpr h2
        simp only [if_pos h2, if_pos h2', WP.spec_ok]
      · have h2' : ¬ st.wh_adena > l2_economy_verified.MAX_ADENA := by
          intro h; exact h2 ((u64_gt_maxAdena_iff st.wh_adena).mp h)
        simp only [if_neg h2, if_neg h2']
        by_cases h3 : C4Spec.BridgeKernels.MAX_STACK < st.inv_item.val
        · have h3' : st.inv_item > l2_economy_verified.MAX_STACK :=
            (u64_gt_maxStack_iff st.inv_item).mpr h3
          simp only [if_pos h3, if_pos h3', WP.spec_ok]
        · have h3' : ¬ st.inv_item > l2_economy_verified.MAX_STACK := by
            intro h; exact h3 ((u64_gt_maxStack_iff st.inv_item).mp h)
          simp only [if_neg h3, if_neg h3']
          by_cases h4 : C4Spec.BridgeKernels.MAX_STACK < st.wh_item.val
          · have h4' : st.wh_item > l2_economy_verified.MAX_STACK :=
              (u64_gt_maxStack_iff st.wh_item).mpr h4
            simp only [if_pos h4, if_pos h4', WP.spec_ok]
          · have h4' : ¬ st.wh_item > l2_economy_verified.MAX_STACK := by
              intro h; exact h4 ((u64_gt_maxStack_iff st.wh_item).mp h)
            simp only [if_neg h4, if_neg h4']
            by_cases h5 : st.inv_adena.val < fee.val
            · have h5' : fee > st.inv_adena := (UScalar.lt_equiv st.inv_adena fee).mpr h5
              simp only [if_pos h5, if_pos h5', WP.spec_ok]
            · have h5' : ¬ fee > st.inv_adena := by
                intro h; exact h5 ((UScalar.lt_equiv st.inv_adena fee).mp h)
              simp only [if_neg h5, if_neg h5']
              by_cases h6 : st.inv_item.val < item_count.val
              · have h6' : item_count > st.inv_item := (UScalar.lt_equiv st.inv_item item_count).mpr h6
                simp only [if_pos h6, if_pos h6', WP.spec_ok]
              · have h6' : ¬ item_count > st.inv_item := by
                  intro h; exact h6 ((UScalar.lt_equiv st.inv_item item_count).mp h)
                simp only [if_neg h6, if_neg h6']
                step as ⟨ i, hi ⟩
                have hi' : i.val = C4Spec.BridgeKernels.MAX_STACK - st.wh_item.val := by
                  have h : (↑i : Nat) = (↑l2_economy_verified.MAX_STACK : Nat) - (↑st.wh_item : Nat) := hi
                  rw [maxStack_val] at h
                  exact h
                by_cases h7 : C4Spec.BridgeKernels.MAX_STACK - st.wh_item.val < item_count.val
                · have h7' : item_count > i := by
                    rw [gt_iff_lt, UScalar.lt_equiv, hi']; exact h7
                  simp only [if_pos h7, if_pos h7', WP.spec_ok]
                · have h7' : ¬ item_count > i := by
                    intro h; apply h7; rw [← hi']; exact (UScalar.lt_equiv i item_count).mp h
                  simp only [if_neg h7, if_neg h7']
                  step as ⟨ i1, hi1 ⟩
                  step as ⟨ i2, hi2 ⟩
                  step as ⟨ i3, hi3 ⟩
                  let s : C4Spec.BridgeKernels.WarehouseLedger :=
                    { invAdena := st.inv_adena.val - fee.val,
                      whAdena := st.wh_adena.val,
                      invItem := st.inv_item.val - item_count.val,
                      whItem := st.wh_item.val + item_count.val }
                  refine ⟨s, ?_, ?_, ?_, ?_, ?_⟩
                  · rfl
                  · exact hi1.symm
                  · rfl
                  · exact hi2.symm
                  · exact hi3.symm

theorem warehouse_deposit_refines (st : l2_economy_verified.WarehouseState)
    (item_count fee : Std.U64) :
    ∀ r, l2_economy_verified.warehouse_deposit st item_count fee = ok r →
      match r with
      | none => C4Spec.BridgeKernels.warehouseDeposit
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val fee.val = none
      | some res => ∃ s, C4Spec.BridgeKernels.warehouseDeposit
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val fee.val = some s ∧
          s.invAdena = res.inv_adena.val ∧ s.whAdena = res.wh_adena.val ∧
          s.invItem = res.inv_item.val ∧ s.whItem = res.wh_item.val := by
  intro r hr
  have h := warehouse_deposit_wp st item_count fee
  rw [hr] at h
  simpa [WP.spec_ok] using h


theorem warehouse_withdraw_wp (st : l2_economy_verified.WarehouseState)
    (item_count : Std.U64) :
    l2_economy_verified.warehouse_withdraw st item_count ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.warehouseWithdraw
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val = none
      | some res => ∃ s, C4Spec.BridgeKernels.warehouseWithdraw
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val = some s ∧
          s.invAdena = res.inv_adena.val ∧ s.whAdena = res.wh_adena.val ∧
          s.invItem = res.inv_item.val ∧ s.whItem = res.wh_item.val ⦄ := by
  unfold l2_economy_verified.warehouse_withdraw C4Spec.BridgeKernels.warehouseWithdraw
  by_cases h0 : item_count.val = 0
  · have h0' : item_count = 0#u64 := UScalar.eq_of_val_eq (by rw [h0]; decide)
    simp only [if_pos h0', if_pos h0, WP.spec_ok]
  · have h0' : ¬ item_count = 0#u64 := by
      intro h; apply h0; have := UScalar.val_eq_of_eq h; rw [this]; decide
    simp only [if_neg h0', if_neg h0]
    by_cases h1 : C4Spec.Economy.MAX_ADENA < st.inv_adena.val
    · have h1' : st.inv_adena > l2_economy_verified.MAX_ADENA := (u64_gt_maxAdena_iff st.inv_adena).mpr h1
      simp only [if_pos h1, if_pos h1', WP.spec_ok]
    · have h1' : ¬ st.inv_adena > l2_economy_verified.MAX_ADENA := by
        intro h; exact h1 ((u64_gt_maxAdena_iff st.inv_adena).mp h)
      simp only [if_neg h1, if_neg h1']
      by_cases h2 : C4Spec.Economy.MAX_ADENA < st.wh_adena.val
      · have h2' : st.wh_adena > l2_economy_verified.MAX_ADENA :=
          (u64_gt_maxAdena_iff st.wh_adena).mpr h2
        simp only [if_pos h2, if_pos h2', WP.spec_ok]
      · have h2' : ¬ st.wh_adena > l2_economy_verified.MAX_ADENA := by
          intro h; exact h2 ((u64_gt_maxAdena_iff st.wh_adena).mp h)
        simp only [if_neg h2, if_neg h2']
        by_cases h3 : C4Spec.BridgeKernels.MAX_STACK < st.inv_item.val
        · have h3' : st.inv_item > l2_economy_verified.MAX_STACK :=
            (u64_gt_maxStack_iff st.inv_item).mpr h3
          simp only [if_pos h3, if_pos h3', WP.spec_ok]
        · have h3' : ¬ st.inv_item > l2_economy_verified.MAX_STACK := by
            intro h; exact h3 ((u64_gt_maxStack_iff st.inv_item).mp h)
          simp only [if_neg h3, if_neg h3']
          by_cases h4 : C4Spec.BridgeKernels.MAX_STACK < st.wh_item.val
          · have h4' : st.wh_item > l2_economy_verified.MAX_STACK :=
              (u64_gt_maxStack_iff st.wh_item).mpr h4
            simp only [if_pos h4, if_pos h4', WP.spec_ok]
          · have h4' : ¬ st.wh_item > l2_economy_verified.MAX_STACK := by
              intro h; exact h4 ((u64_gt_maxStack_iff st.wh_item).mp h)
            simp only [if_neg h4, if_neg h4']
            by_cases h5 : st.wh_item.val < item_count.val
            · have h5' : item_count > st.wh_item := (UScalar.lt_equiv st.wh_item item_count).mpr h5
              simp only [if_pos h5, if_pos h5', WP.spec_ok]
            · have h5' : ¬ item_count > st.wh_item := by
                intro h; exact h5 ((UScalar.lt_equiv st.wh_item item_count).mp h)
              simp only [if_neg h5, if_neg h5']
              step as ⟨ i, hi ⟩
              have hi' : i.val = C4Spec.BridgeKernels.MAX_STACK - st.inv_item.val := by
                have h : (↑i : Nat) = (↑l2_economy_verified.MAX_STACK : Nat) - (↑st.inv_item : Nat) := hi
                rw [maxStack_val] at h
                exact h
              by_cases h6 : C4Spec.BridgeKernels.MAX_STACK - st.inv_item.val < item_count.val
              · have h6' : item_count > i := by
                  rw [gt_iff_lt, UScalar.lt_equiv, hi']; exact h6
                simp only [if_pos h6, if_pos h6', WP.spec_ok]
              · have h6' : ¬ item_count > i := by
                  intro h; apply h6; rw [← hi']; exact (UScalar.lt_equiv i item_count).mp h
                simp only [if_neg h6, if_neg h6']
                step as ⟨ i1, hi1 ⟩
                have h5le : item_count.val ≤ st.wh_item.val := by omega
                step as ⟨ i2, hi2 ⟩
                let s : C4Spec.BridgeKernels.WarehouseLedger :=
                  { invAdena := st.inv_adena.val,
                    whAdena := st.wh_adena.val,
                    invItem := st.inv_item.val + item_count.val,
                    whItem := st.wh_item.val - item_count.val }
                refine ⟨s, ?_, ?_, ?_, ?_, ?_⟩
                · rfl
                · rfl
                · rfl
                · exact hi1.symm
                · exact hi2.symm

theorem warehouse_withdraw_refines (st : l2_economy_verified.WarehouseState)
    (item_count : Std.U64) :
    ∀ r, l2_economy_verified.warehouse_withdraw st item_count = ok r →
      match r with
      | none => C4Spec.BridgeKernels.warehouseWithdraw
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val = none
      | some res => ∃ s, C4Spec.BridgeKernels.warehouseWithdraw
          { invAdena := st.inv_adena.val, whAdena := st.wh_adena.val,
            invItem := st.inv_item.val, whItem := st.wh_item.val }
          item_count.val = some s ∧
          s.invAdena = res.inv_adena.val ∧ s.whAdena = res.wh_adena.val ∧
          s.invItem = res.inv_item.val ∧ s.whItem = res.wh_item.val := by
  intro r hr
  have h := warehouse_withdraw_wp st item_count
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.Warehouse
