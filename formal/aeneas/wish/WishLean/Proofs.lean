import Aeneas
import WishLean.L2WishVerified

open Aeneas Aeneas.Std Result l2_wish_verified

namespace WishLean.Proofs

/--
Theorem 1 (Conservation & Panic-Freedom of `remaining_quantity`):
For ALL 64-bit unsigned inputs `(required, free_physical, accepted_incoming)`:
1. Never panics/overflows.
2. `used_physical ≤ free_physical` and `used_incoming ≤ accepted_incoming`.
3. `used_physical + used_incoming + to_order = required` (exact conservation).
4. `to_execute = used_incoming + to_order` and `to_order ≤ to_execute`.
-/
@[step]
theorem remaining_quantity_spec
    (required free_physical accepted_incoming : Std.U64) :
    remaining_quantity required free_physical accepted_incoming ⦃ r =>
      r.used_physical.val ≤ free_physical.val ∧
      r.used_incoming.val ≤ accepted_incoming.val ∧
      r.used_physical.val + r.used_incoming.val + r.to_order.val = required.val ∧
      r.to_execute.val = r.used_incoming.val + r.to_order.val ∧
      r.to_order.val ≤ r.to_execute.val ⦄ := by
  unfold remaining_quantity
  split_ifs <;> step* <;> split_ifs <;> step* <;> scalar_tac

/--
Theorem 2 (Non-negativity & Exactness of `cash_charge`):
For ALL `(price, reserved)`, `cash_charge` never panics and returns `price - reserved`.
-/
@[step]
theorem cash_charge_spec (price reserved : Std.U64) :
    cash_charge price reserved ⦃ c =>
      c.val = price.val - reserved.val ∧
      c.val ≤ price.val ⦄ := by
  unfold cash_charge
  step*; scalar_tac

/--
Theorem 3 (No Double-Spending & Inventory Conservation in `allocate_item_stock`):
Provided total inventory fits in `u64` and prior claims do not exceed inventory,
`allocate_item_stock` NEVER panics/overflows, NEVER double-spends inventory,
is monotonic (`prior_used ≤ new_used`), and conserves the requested quantity.
-/
@[step]
theorem allocate_item_stock_spec
    (stock_owned stock_incoming prior_used requested : Std.U64)
    (h_fit : stock_owned.val + stock_incoming.val ≤ Std.U64.max)
    (h_prior : prior_used.val ≤ stock_owned.val + stock_incoming.val) :
    allocate_item_stock stock_owned stock_incoming prior_used requested ⦃ res =>
      let (step, new_used) := res
      prior_used.val ≤ new_used.val ∧
      new_used.val ≤ stock_owned.val + stock_incoming.val ∧
      step.owned_claimed.val + step.incoming_claimed.val + step.to_order.val = requested.val ∧
      new_used.val = prior_used.val + step.owned_claimed.val + step.incoming_claimed.val ⦄ := by
  unfold allocate_item_stock
  split_ifs <;> step* <;> split_ifs <;> step* <;> scalar_tac

/--
Theorem 4 (Alternative-Path Stock Merge Preserves Inventory Cap):
Merging `local_used` into `alt_used` across competing craft/buy paths never panics,
is monotonic (`alt_used ≤ merged`, `local_used ≤ merged`), and preserves any inventory cap `cap`.
-/
@[step]
theorem merge_used_bound_spec (alt_used local_used : Std.U64) (cap : Nat)
    (h1 : alt_used.val ≤ cap) (h2 : local_used.val ≤ cap) :
    merge_used_bound alt_used local_used ⦃ m =>
      alt_used.val ≤ m.val ∧ local_used.val ≤ m.val ∧ m.val ≤ cap ⦄ := by
  unfold merge_used_bound
  step*

/--
Theorem 5 (Craft Batch Coverage & Tightness — `ceil_batches`):
For any `amount` and `divisor ≥ 1` (with `amount < U64.max`),
`ceil_batches amount divisor` never panics and produces enough batches
to cover the full `amount`: `batches * divisor ≥ amount`, and is tight:
`(batches - 1) * divisor < amount` whenever `amount > 0`.
-/
@[step]
theorem ceil_batches_spec (amount divisor : Std.U64)
    (hpc : 1 ≤ divisor.val)
    (hfit : amount.val < Std.U64.max) :
    ceil_batches amount divisor ⦃ b =>
      amount.val ≤ b.val * divisor.val ∧
      (0 < amount.val → (b.val - 1) * divisor.val < amount.val) ⦄ := by
  unfold ceil_batches
  split_ifs with h1
  · have hpc1 : divisor.val = 1 := by scalar_tac
    step*; simp [hpc1]
  · have hdiv := Nat.div_add_mod amount.val divisor.val
    have hmod : amount.val % divisor.val < divisor.val :=
      Nat.mod_lt amount.val (by omega)
    have hq_le : amount.val / divisor.val ≤ amount.val :=
      Nat.div_le_self amount.val divisor.val
    step*
    · have hb : b.val = amount.val / divisor.val + 1 := by scalar_tac
      constructor
      · rw [hb]; nlinarith
      · intro _
        rw [hb]
        have hr_pos : 0 < amount.val % divisor.val := by scalar_tac
        have : (amount.val / divisor.val + 1 - 1) * divisor.val
            = amount.val / divisor.val * divisor.val := by simp
        nlinarith
    · have hr0 : amount.val % divisor.val = 0 := by scalar_tac
      have hq_eq : q.val = amount.val / divisor.val := by scalar_tac
      constructor
      · rw [hq_eq]; nlinarith
      · intro hpos
        rw [hq_eq]
        have hq_pos : 1 ≤ amount.val / divisor.val := by
          by_contra h0
          have : amount.val / divisor.val = 0 := by omega
          nlinarith
        have hsub : (amount.val / divisor.val - 1) * divisor.val + divisor.val
            = amount.val / divisor.val * divisor.val := by
          calc (amount.val / divisor.val - 1) * divisor.val + divisor.val
              = (amount.val / divisor.val - 1 + 1) * divisor.val := by ring
            _ = amount.val / divisor.val * divisor.val := by rw [Nat.sub_add_cancel hq_pos]
        nlinarith

/--
Theorem 6 (Command Draws Coverage & Tightness — `command_draws`):
Native command draws always cover all `batches` without panic.
-/
@[step]
theorem command_draws_spec (batches per_command : Std.U64)
    (hpc : 1 ≤ per_command.val)
    (hfit : batches.val < Std.U64.max) :
    command_draws batches per_command ⦃ d =>
      batches.val ≤ d.val * per_command.val ∧
      (0 < batches.val → (d.val - 1) * per_command.val < batches.val) ⦄ := by
  unfold command_draws
  step*

/--
Theorem 7a (Irreflexivity of `is_better_rank`):
No plan rank is strictly better than itself.
-/
@[step]
theorem is_better_rank_irrefl (p : PlanRankKey) :
    is_better_rank p p ⦃ b => b = false ⦄ := by
  unfold is_better_rank
  step*

/--
Theorem 7b (Asymmetry of `is_better_rank`):
If plan `a` is strictly better than `b`, then `b` is NOT strictly better than `a`.
-/
theorem is_better_rank_asymm (a b : PlanRankKey) :
    is_better_rank a b = ok true → is_better_rank b a = ok false := by
  intro h
  unfold is_better_rank at h ⊢
  split_ifs at h ⊢ <;> simp_all <;> scalar_tac

/--
Theorem 7c (Transitivity of `is_better_rank`):
Combined with Theorems 7a & 7b, this proves `is_better_rank` is a strict partial order
(irreflexive, asymmetric, transitive) for the lexicographic comparator.
-/
theorem is_better_rank_trans (a b c : PlanRankKey) :
    is_better_rank a b = ok true →
    is_better_rank b c = ok true →
    is_better_rank a c = ok true := by
  intro hab hbc
  unfold is_better_rank at hab hbc ⊢
  split_ifs at hab hbc ⊢ <;> simp_all <;> scalar_tac

/--
Theorem 9 (`merged_branches` base cases — panic-freedom & exact identity):
When `kinds ≤ 1` or `batches = 0`, `merged_branches` never panics and returns `1`.
-/
@[step]
theorem merged_branches_base_spec (kinds batches : Std.U64)
    (hbase : kinds.val ≤ 1 ∨ batches.val = 0) :
    merged_branches kinds batches ⦃ r => r.val = 1 ⦄ := by
  unfold merged_branches
  split_ifs <;> step*

/--
Theorem 8 (`scale_until_success` no-discount & identity guarantee):
Expected `untilSuccess` craft cost is ALWAYS `≥ cost` and equals `cost` at 100% (`10000` bps).
-/
@[step]
theorem scale_until_success_spec (cost prob_bps : Std.U64)
    (hfit : cost.val * 10000 ≤ Std.U64.max) :
    scale_until_success cost prob_bps ⦃ s =>
      cost.val ≤ s.val ∧ (prob_bps.val = 10000 → s.val = cost.val) ⦄ := by
  unfold scale_until_success
  split_ifs with h0 h100
  · step*
  · step*
  · have hpos : 0 < prob_bps.val := by scalar_tac
    have hlt : prob_bps.val < 10000 := by scalar_tac
    step*
    have hs : s.val = (cost.val * 10000) / prob_bps.val := by scalar_tac
    constructor
    · rw [hs]
      exact (Nat.le_div_iff_mul_le hpos).mpr (by nlinarith)
    · intro h100'; omega

end WishLean.Proofs
