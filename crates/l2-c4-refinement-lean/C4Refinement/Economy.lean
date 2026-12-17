import Aeneas
import C4Spec
import EconomyLean.L2EconomyVerified
import EconomyLean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.Economy

/-! ## Economy kernel Impl=Spec bridge (wallet transfer and stack split/merge)

Refines the extracted `l2_economy_verified` kernels to the clean-room
`C4Spec.BridgeKernels` definitions:

* `transfer_adena_wp` / `transfer_adena_refines`: wallet-to-wallet Adena transfer
  (admission guards, exact new balances, conservation and the `MAX_ADENA` cap)
  for all `u64` inputs;
* `split_stack_wp` / `split_stack_refines`: stack split (see also the exact
  `splitStack` model), all `u64` inputs;
* `merge_stacks_wp` / `merge_stacks_refines`: stack merge up to `max_stack`
  with exact moved amount and conservation, all `u64` inputs. -/

theorem maxAdena_val : l2_economy_verified.MAX_ADENA.val = C4Spec.Economy.MAX_ADENA := by
  unfold l2_economy_verified.MAX_ADENA C4Spec.Economy.MAX_ADENA
  rfl

theorem maxStack_val : l2_economy_verified.MAX_STACK.val = C4Spec.BridgeKernels.MAX_STACK := by
  unfold l2_economy_verified.MAX_STACK C4Spec.BridgeKernels.MAX_STACK
  rfl

theorem u64_gt_max_iff (x : Std.U64) :
    (x > l2_economy_verified.MAX_ADENA) ↔ C4Spec.Economy.MAX_ADENA < x.val := by
  rw [gt_iff_lt, UScalar.lt_equiv, maxAdena_val]

theorem u64_gt_maxStack_iff (x : Std.U64) :
    (x > l2_economy_verified.MAX_STACK) ↔ C4Spec.BridgeKernels.MAX_STACK < x.val := by
  rw [gt_iff_lt, UScalar.lt_equiv, maxStack_val]

theorem transfer_adena_wp (fa ta amt : Std.U64) :
    l2_economy_verified.transfer_adena fa ta amt ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.transferAdena fa.val ta.val amt.val = none
      | some res => ∃ f t, C4Spec.BridgeKernels.transferAdena fa.val ta.val amt.val = some (f, t) ∧
          res.from_adena.val = f ∧ res.to_adena.val = t ⦄ := by
  unfold l2_economy_verified.transfer_adena C4Spec.BridgeKernels.transferAdena
  by_cases h0 : amt.val = 0
  · have h0' : amt = 0#u64 := UScalar.eq_of_val_eq (by rw [h0]; decide)
    simp only [if_pos h0', if_pos h0, WP.spec_ok]
  · have h0' : ¬ amt = 0#u64 := by
      intro h; apply h0; have := UScalar.val_eq_of_eq h; rw [this]; decide
    simp only [if_neg h0', if_neg h0]
    by_cases hf : C4Spec.Economy.MAX_ADENA < fa.val
    · have hf' : fa > l2_economy_verified.MAX_ADENA := (u64_gt_max_iff fa).mpr hf
      simp only [if_pos hf, if_pos hf', WP.spec_ok]
    · have hf' : ¬ fa > l2_economy_verified.MAX_ADENA := by
        intro h; exact hf ((u64_gt_max_iff fa).mp h)
      simp only [if_neg hf, if_neg hf']
      by_cases ht : C4Spec.Economy.MAX_ADENA < ta.val
      · have ht' : ta > l2_economy_verified.MAX_ADENA := (u64_gt_max_iff ta).mpr ht
        simp only [if_pos ht, if_pos ht', WP.spec_ok]
      · have ht' : ¬ ta > l2_economy_verified.MAX_ADENA := by
          intro h; exact ht ((u64_gt_max_iff ta).mp h)
        simp only [if_neg ht, if_neg ht']
        by_cases hs : fa.val < amt.val
        · have hs' : amt > fa := (UScalar.lt_equiv fa amt).mpr hs
          simp only [if_pos hs, if_pos hs', WP.spec_ok]
        · have hs' : ¬ amt > fa := by
            intro h; exact hs ((UScalar.lt_equiv fa amt).mp h)
          simp only [if_neg hs, if_neg hs']
          have hta : ta.val ≤ C4Spec.Economy.MAX_ADENA := by omega
          step as ⟨ i, hi ⟩
          have hi' : i.val = C4Spec.Economy.MAX_ADENA - ta.val := by
            have h : (↑i : Nat) = (↑l2_economy_verified.MAX_ADENA : Nat) - (↑ta : Nat) := hi
            rw [maxAdena_val] at h
            exact h
          by_cases hr : C4Spec.Economy.MAX_ADENA - ta.val < amt.val
          · have hr' : amt > i := by
              rw [gt_iff_lt, UScalar.lt_equiv, hi']; exact hr
            simp only [if_pos hr, if_pos hr', WP.spec_ok]
          · have hr' : ¬ amt > i := by
              intro h; apply hr; rw [← hi']; exact (UScalar.lt_equiv i amt).mp h
            simp only [if_neg hr, if_neg hr']
            step as ⟨ i1, hi1 ⟩
            step as ⟨ i2, hi2 ⟩
            refine ⟨fa.val - amt.val, ta.val + amt.val, ?_, ?_, ?_⟩
            · rfl
            · exact hi1
            · exact hi2

theorem transfer_adena_refines (fa ta amt : Std.U64) :
    ∀ r, l2_economy_verified.transfer_adena fa ta amt = ok r →
      match r with
      | none => C4Spec.BridgeKernels.transferAdena fa.val ta.val amt.val = none
      | some res => ∃ f t, C4Spec.BridgeKernels.transferAdena fa.val ta.val amt.val = some (f, t) ∧
          res.from_adena.val = f ∧ res.to_adena.val = t := by
  intro r hr
  have h := transfer_adena_wp fa ta amt
  rw [hr] at h
  simpa [WP.spec_ok] using h

theorem split_stack_wp (cur take : Std.U64) :
    l2_economy_verified.split_stack cur take ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.splitStack cur.val take.val = none
      | some res => ∃ f s, C4Spec.BridgeKernels.splitStack cur.val take.val = some (f, s) ∧
          res.first.val = f ∧ res.second.val = s ⦄ := by
  unfold l2_economy_verified.split_stack C4Spec.BridgeKernels.splitStack
  by_cases h0 : take.val = 0
  · have h0' : take = 0#u64 := UScalar.eq_of_val_eq (by rw [h0]; decide)
    simp only [if_pos h0', if_pos h0, WP.spec_ok]
  · have h0' : ¬ take = 0#u64 := by
      intro h; apply h0; have := UScalar.val_eq_of_eq h; rw [this]; decide
    simp only [if_neg h0', if_neg h0]
    by_cases h1 : C4Spec.BridgeKernels.MAX_STACK < cur.val
    · have h1' : cur > l2_economy_verified.MAX_STACK := (u64_gt_maxStack_iff cur).mpr h1
      simp only [if_pos h1, if_pos h1', WP.spec_ok]
    · have h1' : ¬ cur > l2_economy_verified.MAX_STACK := by
        intro h; exact h1 ((u64_gt_maxStack_iff cur).mp h)
      simp only [if_neg h1, if_neg h1']
      by_cases h2 : cur.val < take.val
      · have h2' : take > cur := (UScalar.lt_equiv cur take).mpr h2
        simp only [if_pos h2, if_pos h2', WP.spec_ok]
      · have h2' : ¬ take > cur := by
          intro h; exact h2 ((UScalar.lt_equiv cur take).mp h)
        simp only [if_neg h2, if_neg h2']
        step as ⟨ i, hi ⟩
        refine ⟨cur.val - take.val, take.val, ?_, ?_, ?_⟩
        · rfl
        · exact hi
        · rfl

theorem split_stack_refines (cur take : Std.U64) :
    ∀ r, l2_economy_verified.split_stack cur take = ok r →
      match r with
      | none => C4Spec.BridgeKernels.splitStack cur.val take.val = none
      | some res => ∃ f s, C4Spec.BridgeKernels.splitStack cur.val take.val = some (f, s) ∧
          res.first.val = f ∧ res.second.val = s := by
  intro r hr
  have h := split_stack_wp cur take
  rw [hr] at h
  simpa [WP.spec_ok] using h


theorem merge_stacks_wp (dst src max_stack : Std.U64) :
    l2_economy_verified.merge_stacks dst src max_stack ⦃ r =>
      match r with
      | none => C4Spec.BridgeKernels.mergeStacks dst.val src.val max_stack.val = none
      | some res => ∃ f s, C4Spec.BridgeKernels.mergeStacks dst.val src.val max_stack.val = some (f, s) ∧
          res.first.val = f ∧ res.second.val = s ⦄ := by
  unfold l2_economy_verified.merge_stacks C4Spec.BridgeKernels.mergeStacks
  by_cases h0 : max_stack.val = 0
  · have h0' : max_stack = 0#u64 := UScalar.eq_of_val_eq (by rw [h0]; decide)
    simp only [if_pos h0', if_pos h0, WP.spec_ok]
  · have h0' : ¬ max_stack = 0#u64 := by
      intro h; apply h0; have := UScalar.val_eq_of_eq h; rw [this]; decide
    simp only [if_neg h0', if_neg h0]
    by_cases h1 : C4Spec.BridgeKernels.MAX_STACK < max_stack.val
    · have h1' : max_stack > l2_economy_verified.MAX_STACK := (u64_gt_maxStack_iff max_stack).mpr h1
      simp only [if_pos h1, if_pos h1', WP.spec_ok]
    · have h1' : ¬ max_stack > l2_economy_verified.MAX_STACK := by
        intro h; exact h1 ((u64_gt_maxStack_iff max_stack).mp h)
      simp only [if_neg h1, if_neg h1']
      by_cases h2 : max_stack.val < dst.val
      · have h2' : dst > max_stack := (UScalar.lt_equiv max_stack dst).mpr h2
        simp only [if_pos h2, if_pos h2', WP.spec_ok]
      · have h2' : ¬ dst > max_stack := by
          intro h; exact h2 ((UScalar.lt_equiv max_stack dst).mp h)
        simp only [if_neg h2, if_neg h2']
        by_cases h3 : C4Spec.BridgeKernels.MAX_STACK < src.val
        · have h3' : src > l2_economy_verified.MAX_STACK := (u64_gt_maxStack_iff src).mpr h3
          simp only [if_pos h3, if_pos h3', WP.spec_ok]
        · have h3' : ¬ src > l2_economy_verified.MAX_STACK := by
            intro h; exact h3 ((u64_gt_maxStack_iff src).mp h)
          simp only [if_neg h3, if_neg h3']
          step as ⟨ room, hroom ⟩
          have hroom' : room.val = max_stack.val - dst.val := hroom
          by_cases hle : src.val ≤ room.val
          · have hle' : src ≤ room := (UScalar.le_equiv src room).mpr hle
            rw [if_pos hle']
            step as ⟨ i, hi ⟩
            step as ⟨ i1, hi1 ⟩
            have hmin : min src.val (max_stack.val - dst.val) = src.val := by
              rw [← hroom']
              exact Nat.min_eq_left hle
            refine ⟨dst.val + min src.val (max_stack.val - dst.val),
              src.val - min src.val (max_stack.val - dst.val), ?_, ?_, ?_⟩
            · rfl
            · rw [hmin]; exact hi
            · rw [hmin]; exact hi1
          · have hle' : ¬ src ≤ room := by
              intro h; exact hle ((UScalar.le_equiv src room).mp h)
            rw [if_neg hle']
            step as ⟨ i, hi ⟩
            step as ⟨ i1, hi1 ⟩
            have hlt : room.val < src.val := Nat.lt_of_not_le hle
            have hmin : min src.val (max_stack.val - dst.val) = room.val := by
              rw [← hroom']
              exact Nat.min_eq_right (Nat.le_of_lt hlt)
            refine ⟨dst.val + min src.val (max_stack.val - dst.val),
              src.val - min src.val (max_stack.val - dst.val), ?_, ?_, ?_⟩
            · rfl
            · rw [hmin]; exact hi
            · rw [hmin]; exact hi1

theorem merge_stacks_refines (dst src max_stack : Std.U64) :
    ∀ r, l2_economy_verified.merge_stacks dst src max_stack = ok r →
      match r with
      | none => C4Spec.BridgeKernels.mergeStacks dst.val src.val max_stack.val = none
      | some res => ∃ f s, C4Spec.BridgeKernels.mergeStacks dst.val src.val max_stack.val = some (f, s) ∧
          res.first.val = f ∧ res.second.val = s := by
  intro r hr
  have h := merge_stacks_wp dst src max_stack
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.Economy
