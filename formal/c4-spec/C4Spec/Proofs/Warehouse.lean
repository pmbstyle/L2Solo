import C4Spec.Warehouse

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Warehouse

open C4Spec.Warehouse

/-! Clean-room proofs for the C4 personal warehouse capacity and
    `ExStorageMaxCount` rules. Every theorem is audited in
    `C4Spec/CheckAxioms.lean`. -/

theorem clampExpandLevel_le_eight (level : Int) : clampExpandLevel level ≤ 8 := by
  unfold clampExpandLevel
  by_cases hneg : level < 0
  · simp [hneg]
  · by_cases hhigh : 8 < level
    · simp [hneg, hhigh]
    · simp [hneg, hhigh]
      omega

theorem clampExpandLevel_known :
    clampExpandLevel (-1) = 0 ∧ clampExpandLevel 0 = 0 ∧
      clampExpandLevel 1 = 1 ∧ clampExpandLevel 8 = 8 ∧
      clampExpandLevel 9 = 8 := by decide

theorem clampExpandLevel_mono {l1 l2 : Int} (h : l1 ≤ l2) :
    clampExpandLevel l1 ≤ clampExpandLevel l2 := by
  unfold clampExpandLevel
  by_cases h1 : l1 < 0
  · simp [h1]
  · by_cases h2 : l2 < 0
    · omega
    · by_cases h8 : 8 < l2
      · by_cases h8l1 : 8 < l1
        · simp [h1, h2, h8, h8l1]
        · simp [h1, h2, h8, h8l1]
          omega
      · have h8l1 : ¬ 8 < l1 := by omega
        simp [h1, h2, h8, h8l1]
        omega

theorem warehouseCapacity_eq_at (race : Nat) (level : Int) :
    warehouseCapacity race level =
      warehouseCapacityAt (decide (race = dwarfRace)) (clampExpandLevel level) := rfl

theorem warehouseCapacity_def (race : Nat) (level : Int) :
    warehouseCapacity race level =
      (if race = dwarfRace then warehouseBaseDwarf else warehouseBaseNoDwarf)
        + clampExpandLevel level * slotsPerExpandLevel := by
  unfold warehouseCapacity warehouseCapacityAt expandStorageMaxLevel
  rw [Nat.min_eq_left (clampExpandLevel_le_eight level)]
  by_cases h : race = dwarfRace <;> simp [h]

theorem warehouseCapacityAt_nonDwarf_zero : warehouseCapacityAt false 0 = 100 := by decide

theorem warehouseCapacityAt_dwarf_zero : warehouseCapacityAt true 0 = 120 := by decide

theorem warehouseCapacityAt_nonDwarf_max : warehouseCapacityAt false 8 = 148 := by decide

theorem warehouseCapacityAt_dwarf_max : warehouseCapacityAt true 8 = 168 := by decide

theorem warehouseCapacityAt_nonDwarf_bounds (level : Nat) :
    100 ≤ warehouseCapacityAt false level ∧ warehouseCapacityAt false level ≤ 148 := by
  unfold warehouseCapacityAt warehouseBaseNoDwarf slotsPerExpandLevel expandStorageMaxLevel
  have hmin : min level 8 ≤ 8 := Nat.min_le_right _ _
  have hmul : min level 8 * 6 ≤ 48 := by
    have := Nat.mul_le_mul_right 6 hmin
    omega
  change 100 ≤ 100 + min level 8 * 6 ∧ 100 + min level 8 * 6 ≤ 148
  constructor <;> omega

theorem warehouseCapacityAt_dwarf_bounds (level : Nat) :
    120 ≤ warehouseCapacityAt true level ∧ warehouseCapacityAt true level ≤ 168 := by
  unfold warehouseCapacityAt warehouseBaseDwarf slotsPerExpandLevel expandStorageMaxLevel
  have hmin : min level 8 ≤ 8 := Nat.min_le_right _ _
  have hmul : min level 8 * 6 ≤ 48 := by
    have := Nat.mul_le_mul_right 6 hmin
    omega
  change 120 ≤ 120 + min level 8 * 6 ∧ 120 + min level 8 * 6 ≤ 168
  constructor <;> omega

theorem warehouseCapacityAt_mono_level (isDwarf : Bool) {l1 l2 : Nat} (h : l1 ≤ l2) :
    warehouseCapacityAt isDwarf l1 ≤ warehouseCapacityAt isDwarf l2 := by
  have hmin : min l1 8 ≤ min l2 8 := by
    by_cases h1 : l1 ≤ 8
    · by_cases h2 : l2 ≤ 8
      · rw [Nat.min_eq_left h1, Nat.min_eq_left h2]
        exact h
      · rw [Nat.min_eq_left h1, Nat.min_eq_right (by omega : 8 ≤ l2)]
        omega
    · have hl1 : 8 ≤ l1 := by omega
      have hl2 : 8 ≤ l2 := by omega
      rw [Nat.min_eq_right hl1, Nat.min_eq_right hl2]
      omega
  have hmul : min l1 8 * 6 ≤ min l2 8 * 6 := Nat.mul_le_mul_right 6 hmin
  cases isDwarf <;>
    simp [warehouseCapacityAt, warehouseBaseNoDwarf, warehouseBaseDwarf,
      slotsPerExpandLevel, expandStorageMaxLevel] <;>
    omega

theorem warehouseCapacityAt_step (isDwarf : Bool) {level : Nat} (h : level < 8) :
    warehouseCapacityAt isDwarf (level + 1) = warehouseCapacityAt isDwarf level + 6 := by
  have h1 : min (level + 1) 8 = level + 1 := Nat.min_eq_left (by omega)
  have h2 : min level 8 = level := Nat.min_eq_left (by omega)
  cases isDwarf <;>
    simp [warehouseCapacityAt, warehouseBaseNoDwarf, warehouseBaseDwarf,
      slotsPerExpandLevel, expandStorageMaxLevel, h1, h2] <;>
    omega

theorem warehouseCapacity_nonDwarf_zero : warehouseCapacity 0 0 = 100 := by
  rw [warehouseCapacity_eq_at]
  decide

theorem warehouseCapacity_dwarf_zero : warehouseCapacity 4 0 = 120 := by
  rw [warehouseCapacity_eq_at]
  decide

theorem warehouseCapacity_nonDwarf_max : warehouseCapacity 0 8 = 148 := by
  rw [warehouseCapacity_eq_at]
  decide

theorem warehouseCapacity_dwarf_max : warehouseCapacity 4 8 = 168 := by
  rw [warehouseCapacity_eq_at]
  decide

theorem warehouseCapacity_clamped_high :
    warehouseCapacity 0 9 = 148 ∧ warehouseCapacity 4 9 = 168 := by
  constructor <;> (rw [warehouseCapacity_eq_at]; decide)

theorem warehouseCapacity_negative_level :
    warehouseCapacity 0 (-1) = 100 ∧ warehouseCapacity 4 (-1) = 120 := by
  constructor <;> (rw [warehouseCapacity_eq_at]; decide)

theorem warehouseCapacity_nonDwarf_bounds (race : Nat) (level : Int)
    (hrace : race ≠ dwarfRace) :
    100 ≤ warehouseCapacity race level ∧ warehouseCapacity race level ≤ 148 := by
  rw [warehouseCapacity_eq_at]
  have hb := warehouseCapacityAt_nonDwarf_bounds (clampExpandLevel level)
  simpa [hrace] using hb

theorem warehouseCapacity_dwarf_bounds (level : Int) :
    120 ≤ warehouseCapacity 4 level ∧ warehouseCapacity 4 level ≤ 168 := by
  rw [warehouseCapacity_eq_at]
  have hb := warehouseCapacityAt_dwarf_bounds (clampExpandLevel level)
  have htrue : decide (4 = dwarfRace) = true := by simp [dwarfRace]
  rw [htrue]
  exact hb

theorem warehouseCapacity_bounds (race : Nat) (level : Int) :
    100 ≤ warehouseCapacity race level ∧ warehouseCapacity race level ≤ 168 := by
  rw [warehouseCapacity_eq_at]
  by_cases h : race = dwarfRace
  · have hb := warehouseCapacityAt_dwarf_bounds (clampExpandLevel level)
    have htrue : decide (race = dwarfRace) = true := by simp [h]
    rw [htrue]
    exact ⟨Nat.le_trans (by decide : 100 ≤ 120) hb.1, hb.2⟩
  · have hb := warehouseCapacityAt_nonDwarf_bounds (clampExpandLevel level)
    have hfalse : decide (race = dwarfRace) = false := by simp [h]
    rw [hfalse]
    exact ⟨hb.1, Nat.le_trans hb.2 (by decide)⟩

theorem warehouseCapacity_monotone (race : Nat) {l1 l2 : Int} (h : l1 ≤ l2) :
    warehouseCapacity race l1 ≤ warehouseCapacity race l2 := by
  rw [warehouseCapacity_eq_at, warehouseCapacity_eq_at]
  exact warehouseCapacityAt_mono_level (decide (race = dwarfRace))
    (clampExpandLevel_mono h)

theorem effectiveWarehouseCapacity_none (race : Nat) (level : Int) :
    effectiveWarehouseCapacity race level none = warehouseCapacity race level := rfl

theorem effectiveWarehouseCapacity_some (race : Nat) (level : Int) (slots : Nat) :
    effectiveWarehouseCapacity race level (some slots) = slots := rfl

theorem legacyWarehouseSlotsValid_known :
    legacyWarehouseSlotsValid 0 = false ∧ legacyWarehouseSlotsValid 1 = true ∧
      legacyWarehouseSlotsValid 300 = true ∧
      legacyWarehouseSlotsValid 1000 = true ∧
      legacyWarehouseSlotsValid 1001 = false := by decide

theorem warehouseDepositFits_iff (capacity occupied newSlots : Nat) :
    warehouseDepositFits capacity occupied newSlots ↔
      newSlots = 0 ∨ occupied + newSlots ≤ capacity := by
  rfl

theorem warehouseDepositFits_merge (capacity occupied : Nat) :
    warehouseDepositFits capacity occupied 0 := Or.inl rfl

theorem warehouseDepositFits_new_row_iff (capacity occupied : Nat) :
    warehouseDepositFits capacity occupied 1 ↔ occupied + 1 ≤ capacity := by
  unfold warehouseDepositFits
  constructor
  · intro h
    rcases h with h0 | h
    · omega
    · exact h
  · intro h
    exact Or.inr h

theorem warehouseDepositFits_new_row_at_capacity (capacity : Nat) :
    ¬ warehouseDepositFits capacity capacity 1 := by
  intro h
  rcases h with h0 | h
  · omega
  · omega

theorem warehouseDepositFits_mono_capacity {c1 c2 occupied newSlots : Nat}
    (hc : c1 ≤ c2) (h : warehouseDepositFits c1 occupied newSlots) :
    warehouseDepositFits c2 occupied newSlots := by
  unfold warehouseDepositFits at *
  rcases h with h0 | h
  · exact Or.inl h0
  · exact Or.inr (by omega)

theorem inventoryWithdrawFits_merge (capacity occupied : Nat) :
    inventoryWithdrawFits capacity occupied 0 := Or.inl rfl

theorem inventoryWithdrawFits_new_row_at_capacity (capacity : Nat) :
    ¬ inventoryWithdrawFits capacity capacity 1 := by
  intro h
  rcases h with h0 | h
  · omega
  · omega

theorem inventoryCapacity_bounds (isDwarf : Bool) (level : Nat) :
    80 ≤ inventoryCapacity isDwarf level ∧ inventoryCapacity isDwarf level ≤ 148 := by
  unfold inventoryCapacity expandStorageMaxLevel
  have hmin : min level 8 ≤ 8 := Nat.min_le_right _ _
  have hmul : min level 8 * 6 ≤ 48 := by
    have := Nat.mul_le_mul_right 6 hmin
    omega
  cases isDwarf <;> simp <;> omega

theorem inventoryCapacity_max : inventoryCapacity true 8 = 148 := by decide

theorem clanWarehouseLimit_bounds (level : Int) :
    20 ≤ clanWarehouseLimit level ∧ clanWarehouseLimit level ≤ 68 := by
  unfold clanWarehouseLimit clanWarehouseBase
  have hle := clampExpandLevel_le_eight level
  have hmul : clampExpandLevel level * 6 ≤ 48 := by
    have := Nat.mul_le_mul_right 6 hle
    omega
  omega

theorem clanWarehouseLimit_known :
    clanWarehouseLimit 0 = 20 ∧ clanWarehouseLimit 8 = 68 ∧
      clanWarehouseLimit 9 = 68 := by decide

theorem exStorageMaxCount_inventory (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).inventory =
      inventoryCapacity isDwarf inv := rfl

theorem exStorageMaxCount_warehouse (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).warehouse =
      (match legacy with
       | some slots => slots
       | none => warehouseCapacityAt isDwarf storage) := rfl

theorem exStorageMaxCount_clanWarehouse (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).clanWarehouse =
      clanWarehouseBase + min storage expandStorageMaxLevel * 6 := rfl

theorem exStorageMaxCount_privateSell (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).privateSell =
      privateSellLimit isDwarf trade := rfl

theorem exStorageMaxCount_privateBuy (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).privateBuy =
      privateBuyLimit isDwarf trade := rfl

theorem exStorageMaxCount_dwarfRecipe (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).dwarfRecipe =
      recipeLimit dwarf := rfl

theorem exStorageMaxCount_commonRecipe (isDwarf : Bool) (inv trade storage dwarf common : Nat)
    (legacy : Option Nat) :
    (exStorageMaxCount isDwarf inv trade storage dwarf common legacy).commonRecipe =
      recipeLimit common := rfl

theorem exStorageMaxCount_human_default :
    exStorageMaxCount false 0 0 0 0 0 none =
      { inventory := 80, warehouse := 100, clanWarehouse := 20, privateSell := 3,
        privateBuy := 4, dwarfRecipe := 50, commonRecipe := 50 } := by decide

theorem exStorageMaxCount_dwarf_expanded :
    exStorageMaxCount true 8 8 8 8 8 none =
      { inventory := 148, warehouse := 168, clanWarehouse := 68, privateSell := 12,
        privateBuy := 13, dwarfRecipe := 98, commonRecipe := 98 } := by decide

theorem exStorageMaxCount_legacy_override :
    (exStorageMaxCount false 0 0 8 0 0 (some 300)).warehouse = 300 := rfl

-- ## Personal warehouse item eligibility, blocked state and NPC guards

theorem warehouseCanDeposit_iff (item : WarehouseItem) :
    warehouseCanDeposit item = true ↔
      0 < item.amount ∧ item.equipped = false ∧ item.petLocked = false ∧
      ¬ C4Spec.Items.isCastleRegalia item.selfId ∧ item.class2 ≠ 3 ∧
      item.isQuestKind = false := by
  unfold warehouseCanDeposit
  simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem warehouseCanDeposit_known_values :
    warehouseCanDeposit { selfId := 1060, amount := 5, equipped := false, petLocked := false, class2 := 5 } = true ∧
    warehouseCanDeposit { selfId := 51, amount := 1, equipped := true, petLocked := false, class2 := 0 } = false ∧
    warehouseCanDeposit { selfId := 2375, amount := 1, equipped := false, petLocked := true, class2 := 5 } = false ∧
    warehouseCanDeposit { selfId := 6834, amount := 1, equipped := false, petLocked := false, class2 := 1 } = false ∧
    warehouseCanDeposit { selfId := 1000, amount := 1, equipped := false, petLocked := false, class2 := 3, isQuestKind := true } = false ∧
    warehouseCanDeposit { selfId := 1060, amount := 1, equipped := false, petLocked := false, class2 := 3 } = false ∧
    warehouseCanDeposit { selfId := 57, amount := 100, equipped := false, petLocked := false, class2 := 4 } = true ∧
    warehouseCanDeposit { selfId := 1060, amount := 0, equipped := false, petLocked := false, class2 := 5 } = false ∧
    warehouseCanDeposit { selfId := 5789, amount := 10, equipped := false, petLocked := false, class2 := 5 } = true := by
  decide

theorem warehouseCanWithdraw_iff (row : WithdrawRow) :
    warehouseCanWithdraw row = true ↔
      row.ownedByAccount = true ∧ row.petLocked = false ∧
      ((row.stackable = true ∧ 1 ≤ row.requested ∧ row.requested ≤ row.rowAmount) ∨
        (row.stackable = false ∧ row.requested = 1)) := by
  unfold warehouseCanWithdraw
  cases row.stackable <;>
    simp [Bool.and_eq_true, decide_eq_true_eq, and_assoc]

theorem warehouseCanWithdraw_known_values :
    warehouseCanWithdraw { ownedByAccount := true, petLocked := false, stackable := true, rowAmount := 10, requested := 4 } = true ∧
    warehouseCanWithdraw { ownedByAccount := true, petLocked := false, stackable := true, rowAmount := 10, requested := 10 } = true ∧
    warehouseCanWithdraw { ownedByAccount := true, petLocked := false, stackable := true, rowAmount := 10, requested := 11 } = false ∧
    warehouseCanWithdraw { ownedByAccount := true, petLocked := false, stackable := false, rowAmount := 1, requested := 1 } = true ∧
    warehouseCanWithdraw { ownedByAccount := true, petLocked := false, stackable := false, rowAmount := 1, requested := 0 } = false ∧
    warehouseCanWithdraw { ownedByAccount := true, petLocked := true, stackable := true, rowAmount := 10, requested := 1 } = false ∧
    warehouseCanWithdraw { ownedByAccount := false, petLocked := false, stackable := true, rowAmount := 10, requested := 1 } = false := by
  decide

theorem warehouseBlocked_iff (dead leaving privateStore activeEnchant activeTrade : Bool) :
    warehouseBlocked dead leaving privateStore activeEnchant activeTrade = true ↔
      dead = true ∨ leaving = true ∨ privateStore = true ∨ activeEnchant = true ∨
      activeTrade = true := by
  cases dead <;> cases leaving <;> cases privateStore <;> cases activeEnchant <;>
    cases activeTrade <;> simp [warehouseBlocked]

theorem warehouseBlocked_known_values :
    warehouseBlocked false false false false false = false ∧
    warehouseBlocked true false false false false = true ∧
    warehouseBlocked false true false false false = true ∧
    warehouseBlocked false false true false false = true ∧
    warehouseBlocked false false false true false = true ∧
    warehouseBlocked false false false false true = true := by
  decide

theorem warehouseNpcAllowed_iff (living windowOpen arenaManager : Bool)
    (title : String) (distance : Nat) :
    warehouseNpcAllowed living windowOpen arenaManager title distance = true ↔
      living = true ∧ windowOpen = true ∧
      (title = "Warehouse Keeper" ∨ title = "Warehouse Chief" ∨ title = "Freightman") ∧
      distance ≤ 300 ∧ arenaManager = false := by
  unfold warehouseNpcAllowed
  simp [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, and_assoc]
  grind

theorem warehouseNpcAllowed_known_values :
    warehouseNpcAllowed true true false "Warehouse Keeper" 10 = true ∧
    warehouseNpcAllowed true true false "Warehouse Chief" 300 = true ∧
    warehouseNpcAllowed true true false "Freightman" 100 = true ∧
    warehouseNpcAllowed true true false "Warehouse Keeper" 301 = false ∧
    warehouseNpcAllowed true true false "Merchant" 10 = false ∧
    warehouseNpcAllowed false true false "Warehouse Keeper" 10 = false ∧
    warehouseNpcAllowed true false false "Warehouse Keeper" 10 = false ∧
    warehouseNpcAllowed true true true "Warehouse Keeper" 10 = false := by
  decide

theorem warehouseDepositAllowed_iff (item : WarehouseItem) (dead leaving privateStore
    activeEnchant activeTrade : Bool) (living windowOpen arenaManager : Bool)
    (title : String) (distance : Nat) :
    warehouseDepositAllowed item dead leaving privateStore activeEnchant activeTrade
      living windowOpen arenaManager title distance = true ↔
      warehouseCanDeposit item = true ∧
      warehouseBlocked dead leaving privateStore activeEnchant activeTrade = false ∧
      warehouseNpcAllowed living windowOpen arenaManager title distance = true := by
  unfold warehouseDepositAllowed
  cases warehouseCanDeposit item <;>
    cases warehouseBlocked dead leaving privateStore activeEnchant activeTrade <;>
    cases warehouseNpcAllowed living windowOpen arenaManager title distance <;>
    simp [Bool.and_eq_true]

theorem warehouseWithdrawAllowed_iff (row : WithdrawRow) (dead leaving privateStore
    activeEnchant activeTrade : Bool) (living windowOpen arenaManager : Bool)
    (title : String) (distance : Nat) :
    warehouseWithdrawAllowed row dead leaving privateStore activeEnchant activeTrade
      living windowOpen arenaManager title distance = true ↔
      warehouseCanWithdraw row = true ∧
      warehouseBlocked dead leaving privateStore activeEnchant activeTrade = false ∧
      warehouseNpcAllowed living windowOpen arenaManager title distance = true := by
  unfold warehouseWithdrawAllowed
  cases warehouseCanWithdraw row <;>
    cases warehouseBlocked dead leaving privateStore activeEnchant activeTrade <;>
    cases warehouseNpcAllowed living windowOpen arenaManager title distance <;>
    simp [Bool.and_eq_true]

theorem warehouseNpcAllowed_out_of_range (living windowOpen arenaManager : Bool)
    (title : String) {distance : Nat} (h : 301 ≤ distance) :
    warehouseNpcAllowed living windowOpen arenaManager title distance = false := by
  unfold warehouseNpcAllowed
  have hd : ¬ distance ≤ 300 := by omega
  simp [hd]

end C4Spec.Proofs.Warehouse
