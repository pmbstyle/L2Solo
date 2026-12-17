import C4Spec.Warehouse

/-! # Chronicle 4 inventory slot accounting, weight penalty and pickup capacity

Clean-room integer/exact-rational model of the D2 inventory rules from the
pre-cutover JS helpers and the C4 Weight Penalty (skill 4270) rules:

* an inventory row occupies one slot when stackable and `amount` slots when
  non-stackable; a pickup adds zero slots into an existing stack, one slot for
  a new stackable kind, and `amount` slots for a non-stackable drop;
* C4 pickup refusal checks slots first and carrying weight second; weightless
  drops (Adena) do not worsen an existing overload (invalid-amount and
  finite-maxLoad guards are runtime-only and not modeled here);
* Weight Penalty grade 0..4 uses cross-multiplied integer thresholds 50%,
  2/3, 80% and 100% (matching the proven `l2-c4-rules-verified` grade); the
  wire run-speed multiplier stays 0.5 for Lv2-4 while Lv4 movement is blocked
  separately for non-bot/player actors (pre-cutover C4WeightPenalty.effect omits
  immobile for bots; bot handling is runtime-tested), regen is 100/50/50/10/10%
  and combat is blocked at Lv3+.

Runtime f64 mass/load sums, SQLite row counts and skill reads are tested-only
through oracle vectors; the slot, threshold and effect contracts are proved
here. -/

namespace C4Spec.Inventory

/-- Why a pickup is refused. -/
inductive PickupRefusal where
  | slots
  | weight
  deriving Repr, DecidableEq

/-- Slots occupied by one inventory row: one slot for a stackable row,
`amount` slots for a non-stackable row (normally `amount = 1`). -/
def rowSlots (stackable : Bool) (amount : Nat) : Nat :=
  if stackable then 1 else amount

/-- Slots added to a bag by picking up one ground stack. A stackable drop into
an existing stack of the same item needs no new slot. -/
def pickupAddedSlots (heldStack dropStackable : Bool) (amount : Nat) : Nat :=
  if dropStackable then (if heldStack then 0 else 1) else amount

/-- Total bag slots after a pickup. -/
def pickupSlots (slots : Nat) (heldStack dropStackable : Bool) (amount : Nat) : Nat :=
  slots + pickupAddedSlots heldStack dropStackable amount

/-- Exact-rational pickup weight projection. -/
def pickupLoad (load mass : Rat) (amount : Nat) : Rat :=
  load + mass * (amount : Rat)

/-- C4 pickup refusal: slots first, then carrying weight. Weightless drops do
not worsen an existing overload. The pre-cutover `refusal` helper itself has no
amount guard (its `check` wrapper validates positive integer amounts); native
`pickup_capacity_refusal` returns slots for amount <= 0. Both the amount guard
and the finite-`maxLoad` f64 check are runtime/tested-only and are not modeled
here. -/
def pickupRefusal (slots : Nat) (load : Rat) (limit : Nat) (maxLoad : Rat)
    (heldStack dropStackable : Bool) (mass : Rat) (amount : Nat) : Option PickupRefusal :=
  if pickupSlots slots heldStack dropStackable amount > limit then
    some PickupRefusal.slots
  else if 0 < mass ∧ pickupLoad load mass amount > maxLoad then
    some PickupRefusal.weight
  else
    none

/-- C4 Weight Penalty grade 0..4 on integer load/max_load using the
cross-multiplied thresholds 50% / 2:3 / 80% / 100%. A zero load or a zero
(absent) max load yields grade 0. -/
def weightPenaltyGrade (load maxLoad : Nat) : Nat :=
  if maxLoad = 0 ∨ load = 0 then 0
  else if maxLoad ≤ load then 4
  else if 4 * maxLoad ≤ 5 * load then 3
  else if 2 * maxLoad ≤ 3 * load then 2
  else if maxLoad ≤ 2 * load then 1
  else 0

/-- Weight-penalty regeneration multiplier percentage (100/50/50/10/10). -/
def weightPenaltyRegenPct (grade : Nat) : Nat :=
  match grade with
  | 1 => 50
  | 2 => 50
  | 3 => 10
  | 4 => 10
  | _ => 100

/-- Wire run-speed multiplier percentage: 100 for grade 0-1, 50 for Lv2-4.
The Lv4 immobilisation is a movement gate (`weightPenaltyBlocksMove`), not a
different wire multiplier (pre-cutover `C4WeightPenalty.effect`). -/
def weightPenaltyWireRunSpdPct (grade : Nat) : Nat :=
  if grade < 2 then 100 else 50

/-- Combat is muted at Weight Penalty Lv3 and Lv4. -/
def weightPenaltyBlocksCombat (grade : Nat) : Bool :=
  decide (3 ≤ grade)

/-- Movement is blocked at Weight Penalty Lv4 (immobile) for the non-bot/player
rule. Pre-cutover `C4WeightPenalty.effect` only sets `immobile` for non-bot
actors at Lv4 (bots keep runSpdMul 0.5 and the mute without the immobile flag);
actor-specific bot handling is runtime-tested and not modeled here. -/
def weightPenaltyBlocksMove (grade : Nat) : Bool :=
  decide (4 ≤ grade)

-- ## Inventory slot capacity (`inventory.capacity`)

/-- C4 non-dwarf inventory base slots. -/
def inventoryBaseNoDwarf : Nat := 80

/-- C4 dwarf inventory base slots. -/
def inventoryBaseDwarf : Nat := 100

/-- Slots granted per Expand Inventory (skill 1372) level. -/
def inventorySlotsPerLevel : Nat := 6

/-- Maximum Expand Inventory level contributing to the capacity. -/
def inventoryExpandMaxLevel : Nat := 8

/-- C4 inventory slot capacity: base 80 (non-dwarf) / 100 (dwarf race 4) plus
6 per Expand Inventory level clamped to `0..=8` (maxima 128 / 148). -/
def inventoryCapacityAt (isDwarf : Bool) (level : Nat) : Nat :=
  (if isDwarf then inventoryBaseDwarf else inventoryBaseNoDwarf)
    + min level inventoryExpandMaxLevel * inventorySlotsPerLevel

/-- `InventoryLimits.capacity`: clamp the Expand Inventory level to `0..=8`
(negative levels contribute 0) and apply the race-4 dwarf base. -/
def inventoryCapacityFor (race : Nat) (level : Int) : Nat :=
  inventoryCapacityAt (decide (race = 4)) (C4Spec.Warehouse.clampExpandLevel level)

/-- `InventoryLimits.MAX_CAPACITY`: `capacity(4, 8) = 148`, also bounding item
request batches. -/
def inventoryMaxCapacity : Nat := 148

theorem inventoryMaxCapacity_eq_capacity :
    inventoryMaxCapacity = inventoryCapacityAt true 8 := by decide

/-- Aggregate bag slots for a list of `(stackable, amount)` inventory rows. -/
def bagSlots (rows : List (Bool × Nat)) : Nat :=
  (rows.map (fun row => rowSlots row.1 row.2)).sum

theorem bagSlots_nil : bagSlots [] = 0 := rfl

theorem bagSlots_cons (row : Bool × Nat) (rows : List (Bool × Nat)) :
    bagSlots (row :: rows) = rowSlots row.1 row.2 + bagSlots rows := rfl

theorem bagSlots_append (rows₁ rows₂ : List (Bool × Nat)) :
    bagSlots (rows₁ ++ rows₂) = bagSlots rows₁ + bagSlots rows₂ := by
  unfold bagSlots
  simp [List.map_append, List.sum_append]

end C4Spec.Inventory
