import Aeneas
import C4Spec
import C4Lean.L2C4RulesVerified
import C4Lean.Proofs

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Refinement.ShopPrice

/-! ## NPC liquidation price Impl=Spec bridge

Refines the extracted `l2_c4_rules_verified.npc_buy_price` to
`C4Spec.BridgeKernels.npcSellPrice`: `0` for non-positive base prices and
`max 1 (base / 2)` for positive bases, exactly for every `i64` input.

* `npc_buy_price_wp` / `npc_buy_price_refines`: full exact quotient for all
  `i64` base prices (the previous `C4Lean` spec only proved [1, base] bounds).
  The `canSell` guard chain (item kind/class/pet/equip restrictions) lives in
  `l2-server` runtime code and remains tested-only. -/

theorem npc_buy_price_wp (base_price : Std.I64) :
    l2_c4_rules_verified.npc_buy_price base_price ⦃ r =>
      r.val = C4Spec.BridgeKernels.npcSellPrice base_price.val ⦄ := by
  unfold l2_c4_rules_verified.npc_buy_price C4Spec.BridgeKernels.npcSellPrice
  by_cases h0 : base_price.val ≤ 0
  · have h0' : base_price ≤ 0#i64 :=
      (IScalar.le_equiv base_price 0#i64).mpr (by simpa using h0)
    rw [if_pos h0', if_pos h0]
    simp
  · have h0' : ¬ base_price ≤ 0#i64 := by
      intro h; apply h0; have := (IScalar.le_equiv base_price 0#i64).mp h; simpa using this
    rw [if_neg h0', if_neg h0]
    have hpos : 0 < base_price.val := by omega
    step as ⟨ half, hhalf ⟩
    have hhalf' : half.val = base_price.val / 2 := by
      have h : half.val = base_price.val.tdiv 2 := hhalf
      rw [Int.tdiv_eq_ediv_of_nonneg (by omega)] at h
      exact h
    by_cases hlt : base_price.val / 2 < 1
    · have hlt' : half < 1#i64 := by
        rw [IScalar.lt_equiv, hhalf']
        simpa using hlt
      rw [if_pos hlt']
      simp only [WP.spec_ok]
      rw [Int.max_eq_left (by omega : base_price.val / 2 ≤ 1)]
      decide
    · have hlt' : ¬ half < 1#i64 := by
        rw [IScalar.lt_equiv, hhalf']
        simpa using hlt
      rw [if_neg hlt']
      simp only [WP.spec_ok]
      rw [Int.max_eq_right (by omega : (1 : Int) ≤ base_price.val / 2)]
      exact hhalf'

theorem npc_buy_price_refines (base_price : Std.I64) :
    ∀ r, l2_c4_rules_verified.npc_buy_price base_price = ok r →
      r.val = C4Spec.BridgeKernels.npcSellPrice base_price.val := by
  intro r hr
  have h := npc_buy_price_wp base_price
  rw [hr] at h
  simpa [WP.spec_ok] using h

end C4Refinement.ShopPrice
