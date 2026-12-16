import Aeneas
import EconomyLean.L2EconomyVerified

open Aeneas Aeneas.Std Result l2_economy_verified

namespace EconomyLean.Proofs

/-! C4 economy/inventory/warehouse/enchant proofs. Every theorem below is about the
    Aeneas-extracted model `EconomyLean.L2EconomyVerified` (no hand-written copies).
    The extracted model has no placeholder proofs and no non-standard axioms. -/

/--
Theorem 1 (`transfer_adena_spec`): for all 64-bit unsigned inputs,
`transfer_adena` never panics/overflows; whenever it returns `some res`:
- exact conservation of total Adena (`res.from_adena + res.to_adena = from + to`);
- strict progress on both sides;
- the C4 signed-32-bit wire cap (`MAX_ADENA = 2^31 - 1`) is preserved.
-/
@[step]
theorem transfer_adena_spec (from_adena to_adena amount : Std.U64) :
    transfer_adena from_adena to_adena amount ⦃ opt =>
      match opt with
      | none => True
      | some res =>
        res.from_adena.val + res.to_adena.val = from_adena.val + to_adena.val ∧
        res.from_adena.val < from_adena.val ∧
        to_adena.val < res.to_adena.val ∧
        res.from_adena.val ≤ MAX_ADENA.val ∧
        res.to_adena.val ≤ MAX_ADENA.val ⦄ := by
  unfold transfer_adena
  split_ifs <;> step* <;> scalar_tac

/--
Theorem 2 (`split_stack_spec`): never underflows; when it returns `some res`:
exact item conservation, non-empty take, strict progress, and `MAX_STACK` preserved.
-/
@[step]
theorem split_stack_spec (current take : Std.U64) :
    split_stack current take ⦃ opt =>
      match opt with
      | none => True
      | some res =>
        res.first.val + res.second.val = current.val ∧
        0 < res.second.val ∧
        res.first.val < current.val ∧
        res.first.val ≤ MAX_STACK.val ∧
        res.second.val ≤ MAX_STACK.val ⦄ := by
  unfold split_stack
  split_ifs <;> step* <;> scalar_tac

/--
Theorem 3 (`merge_stacks_spec`): never overflows; when it returns `some res`:
exact item conservation, destination respects both `max_stack` and `MAX_STACK`,
monotonic fill and no item creation.
-/
@[step]
theorem merge_stacks_spec (dst src max_stack : Std.U64) :
    merge_stacks dst src max_stack ⦃ opt =>
      match opt with
      | none => True
      | some res =>
        res.first.val + res.second.val = dst.val + src.val ∧
        res.first.val ≤ max_stack.val ∧
        res.first.val ≤ MAX_STACK.val ∧
        dst.val ≤ res.first.val ∧
        res.second.val ≤ src.val ⦄ := by
  unfold merge_stacks
  split_ifs <;> step*
  · split_ifs <;> step* <;> scalar_tac

/--
Theorem 4 (`warehouse_deposit_fee_spec`): the C4 warehouse deposit fee is exactly
`slot_count * 30` Adena and never exceeds `MAX_ADENA`; overflow returns `none`.
-/
@[step]
theorem warehouse_deposit_fee_spec (slot_count : Std.U64) :
    warehouse_deposit_fee slot_count ⦃ opt =>
      match opt with
      | none => True
      | some fee => fee.val = slot_count.val * 30 ∧ fee.val ≤ MAX_ADENA.val ⦄ := by
  unfold warehouse_deposit_fee WAREHOUSE_DEPOSIT_FEE_PER_SLOT MAX_ADENA
  step* <;> scalar_tac

/--
Theorem 5 (`warehouse_deposit_spec`): never overflows/underflows; when it returns
`some res`: exact item conservation, exact Adena fee accounting, warehouse Adena
untouched, and both Adena balances plus both item stacks stay within the C4 caps
(`MAX_ADENA` / `MAX_STACK`).
-/
@[step]
theorem warehouse_deposit_spec (st : WarehouseState) (item_count fee : Std.U64) :
    warehouse_deposit st item_count fee ⦃ opt =>
      match opt with
      | none => True
      | some res =>
        res.inv_item.val + res.wh_item.val = st.inv_item.val + st.wh_item.val ∧
        res.inv_adena.val + fee.val = st.inv_adena.val ∧
        res.wh_adena = st.wh_adena ∧
        res.inv_adena.val ≤ MAX_ADENA.val ∧
        res.wh_adena.val ≤ MAX_ADENA.val ∧
        res.inv_item.val ≤ MAX_STACK.val ∧
        res.wh_item.val ≤ MAX_STACK.val ⦄ := by
  unfold warehouse_deposit
  split_ifs <;> step* <;> scalar_tac

/--
Theorem 6 (`warehouse_withdraw_spec`): never overflows/underflows; when it returns
`some res`: exact item conservation, both Adena balances untouched and within
`MAX_ADENA`, and both item stacks within `MAX_STACK`.
-/
@[step]
theorem warehouse_withdraw_spec (st : WarehouseState) (item_count : Std.U64) :
    warehouse_withdraw st item_count ⦃ opt =>
      match opt with
      | none => True
      | some res =>
        res.inv_item.val + res.wh_item.val = st.inv_item.val + st.wh_item.val ∧
        res.inv_adena = st.inv_adena ∧
        res.wh_adena = st.wh_adena ∧
        res.inv_adena.val ≤ MAX_ADENA.val ∧
        res.wh_adena.val ≤ MAX_ADENA.val ∧
        res.inv_item.val ≤ MAX_STACK.val ∧
        res.wh_item.val ≤ MAX_STACK.val ⦄ := by
  unfold warehouse_withdraw
  split_ifs <;> step* <;> scalar_tac

/--
Theorem 7 (`apply_enchant_spec`): never overflows the `u16` enchant level; when it
returns `some res`:
- result level is within the C4 hard enchant limit;
- safe-zone success (`level < safe_level`) never breaks and increments by one;
- blessed scrolls never break the item;
- a broken item always resets to `+0`.
-/
@[step]
theorem apply_enchant_spec (level safe_level max_level : Std.U16)
    (success blessed : Bool) :
    apply_enchant level safe_level max_level success blessed ⦃ opt =>
      match opt with
      | none => True
      | some res =>
        res.level.val ≤ MAX_ENCHANT_HARD_LIMIT.val ∧
        (level.val < safe_level.val → res.broken = false ∧ res.level.val = level.val + 1) ∧
        (blessed = true → res.broken = false) ∧
        (res.broken = true → res.level.val = 0) ⦄ := by
  unfold apply_enchant
  split_ifs <;> step* <;> scalar_tac

/--
Two-step warehouse round trip (deposit then withdraw) never panics and conserves
total items and Adena fee accounting across both atomic transactions.
-/
def deposit_then_withdraw
    (st : WarehouseState) (dep_cnt wd_cnt fee : Std.U64) :
    Result (Option WarehouseState) := do
  let opt1 ← warehouse_deposit st dep_cnt fee
  match opt1 with
  | none => ok none
  | some st1 => warehouse_withdraw st1 wd_cnt

@[step]
theorem deposit_then_withdraw_spec
    (st : WarehouseState) (dep_cnt wd_cnt fee : Std.U64) :
    deposit_then_withdraw st dep_cnt wd_cnt fee ⦃ opt =>
      match opt with
      | none => True
      | some st2 =>
        st2.inv_item.val + st2.wh_item.val = st.inv_item.val + st.wh_item.val ∧
        st2.inv_adena.val + fee.val = st.inv_adena.val ∧
        st2.inv_item.val ≤ MAX_STACK.val ∧
        st2.wh_item.val ≤ MAX_STACK.val ⦄ := by
  unfold deposit_then_withdraw
  step*
  split
  · trivial
  · simp_all

/--
Theorem 8 (`siege_mass_teleporter_delay_spec`): the C4 Castle Siege Mass Gatekeeper
delay is 30 s normally and 8 min when every Life Control Tower is destroyed.
-/
@[step]
theorem siege_mass_teleporter_delay_spec (all_life_towers_dead : Bool) :
    siege_mass_teleporter_delay_ms all_life_towers_dead ⦃ ms =>
      (all_life_towers_dead = true → ms.val = 480000) ∧
      (all_life_towers_dead = false → ms.val = 30000) ⦄ := by
  unfold siege_mass_teleporter_delay_ms SIEGE_MASS_DELAY_NORMAL_MS SIEGE_MASS_DELAY_NO_TOWERS_MS
  split_ifs <;> step*

end EconomyLean.Proofs
