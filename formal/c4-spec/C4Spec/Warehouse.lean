import Init
import C4Spec.Items

/-! # Chronicle 4 personal warehouse and ExStorage limit specification

Clean-room exact-integer model of the C4 personal warehouse capacity and
`ExStorageMaxCount` composition (pre-cutover JS `PersonalWarehouseLimits.js`
and `Network/Response/index.js`; C4 Lisvus `L2PcInstance.getWareHouseLimit`,
`PcWarehouse.validateCapacity` and Expand Storage skill 1371):

* base 100 personal warehouse slots for non-dwarfs and 120 for dwarfs
  (race 4), plus 6 slots per Expand Storage (skill 1371) level clamped to
  `0..=8`, giving maxima of 148 (non-dwarf) and 168 (dwarf);
* a warehouse row counts as one occupied slot regardless of stackability;
  depositing into an existing stackable row needs zero new slots, while
  depositing a new row needs one; withdrawal is checked against the
  receiver's inventory capacity (80/100 base plus 6 per Expand Inventory
  1372 level), not the warehouse capacity;
* the legacy pre-cutover `[GameServer] playerWarehouseSlots` override
  (1..=1000, blank/unset by default) replaces the formula with a flat
  per-account capacity; L2Solo defaults to the C4 formula;
* `ExStorageMaxCount` composes inventory capacity, effective personal
  warehouse capacity, clan warehouse `20 + 6 * 1371`, private sell/buy
  limits (`3/4 + dwarf bonus + 1 per 1370 level`) and recipe limits
  (`50 + 6 * 1368/1369`).

Runtime `i32` skill-level reads, SQLite slot counts and the config parser
are tested-only; the arithmetic contracts and exact capacity boundaries are
proved here and pinned by `oracle-vectors/warehouse-capacity.json`. -/

namespace C4Spec.Warehouse

/-- C4 non-dwarf personal warehouse base slots. -/
def warehouseBaseNoDwarf : Nat := 100

/-- C4 dwarf personal warehouse base slots. -/
def warehouseBaseDwarf : Nat := 120

/-- Slots granted per Expand Storage (skill 1371) level. -/
def slotsPerExpandLevel : Nat := 6

/-- Maximum Expand skill level contributing to a capacity bonus. -/
def expandStorageMaxLevel : Nat := 8

/-- C4 dwarf race id. -/
def dwarfRace : Nat := 4

/-- C4 clan warehouse ExStorage base field. -/
def clanWarehouseBase : Nat := 20

/-- Largest accepted legacy `playerWarehouseSlots` override. -/
def legacyWarehouseSlotsMax : Nat := 1000

/-- Clamp an Expand skill level to `0..=8`; negative runtime levels contribute 0. -/
def clampExpandLevel (level : Int) : Nat :=
  if level < 0 then 0 else if 8 < level then 8 else level.toNat

/-- C4 personal warehouse capacity for already-clamped natural levels. -/
def warehouseCapacityAt (isDwarf : Bool) (level : Nat) : Nat :=
  (if isDwarf then warehouseBaseDwarf else warehouseBaseNoDwarf)
    + min level expandStorageMaxLevel * slotsPerExpandLevel

/-- C4 personal warehouse capacity from race and Expand Storage (1371) level. -/
def warehouseCapacity (race : Nat) (level : Int) : Nat :=
  warehouseCapacityAt (decide (race = dwarfRace)) (clampExpandLevel level)

/-- Effective personal warehouse capacity: explicit legacy override when
configured, otherwise the C4 race/Expand Storage formula. -/
def effectiveWarehouseCapacity (race : Nat) (level : Int) (legacy : Option Nat) : Nat :=
  match legacy with
  | some slots => slots
  | none => warehouseCapacity race level

/-- Accepted legacy override range `1..=1000` (pre-cutover JS accepted the
same range and fell back to 300 on invalid values; native rejects invalid
configuration at startup). -/
def legacyWarehouseSlotsValid (slots : Nat) : Bool :=
  decide (1 ≤ slots) && decide (slots ≤ legacyWarehouseSlotsMax)

/-- C4 inventory slot capacity (80/100 base plus 6 per Expand Inventory 1372
level, clamped to `0..=8`, maxima 128/148). -/
def inventoryCapacity (isDwarf : Bool) (level : Nat) : Nat :=
  (if isDwarf then 100 else 80) + min level expandStorageMaxLevel * 6

/-- C4 clan warehouse ExStorage field: `20 + 6 * clamp(1371, 0, 8)`. -/
def clanWarehouseLimit (level : Int) : Nat :=
  clanWarehouseBase + clampExpandLevel level * 6

/-- C4 private sell store limit: `3 + dwarf + clamp(1370, 0, 8)`. -/
def privateSellLimit (isDwarf : Bool) (level : Nat) : Nat :=
  3 + (if isDwarf then 1 else 0) + min level expandStorageMaxLevel

/-- C4 private buy store limit: `4 + dwarf + clamp(1370, 0, 8)`. -/
def privateBuyLimit (isDwarf : Bool) (level : Nat) : Nat :=
  4 + (if isDwarf then 1 else 0) + min level expandStorageMaxLevel

/-- C4 recipe book limit: `50 + 6 * clamp(1368/1369, 0, 8)`. -/
def recipeLimit (level : Nat) : Nat :=
  50 + min level expandStorageMaxLevel * 6

/-- The seven `ExStorageMaxCount` packet fields in wire order. -/
structure ExStorageMaxCount where
  inventory : Nat
  warehouse : Nat
  clanWarehouse : Nat
  privateSell : Nat
  privateBuy : Nat
  dwarfRecipe : Nat
  commonRecipe : Nat
  deriving Repr, DecidableEq

/-- `ExStorageMaxCount` composition from race, the five Expand skill levels
and the optional legacy personal warehouse override. -/
def exStorageMaxCount (isDwarf : Bool) (inventoryLevel tradeLevel storageLevel
    dwarfCraftLevel commonCraftLevel : Nat) (legacy : Option Nat) :
    ExStorageMaxCount :=
  { inventory := inventoryCapacity isDwarf inventoryLevel,
    warehouse :=
      match legacy with
      | some slots => slots
      | none => warehouseCapacityAt isDwarf storageLevel,
    clanWarehouse := clanWarehouseBase + min storageLevel expandStorageMaxLevel * 6,
    privateSell := privateSellLimit isDwarf tradeLevel,
    privateBuy := privateBuyLimit isDwarf tradeLevel,
    dwarfRecipe := recipeLimit dwarfCraftLevel,
    commonRecipe := recipeLimit commonCraftLevel }

/-- Deposit capacity admission: merging into an existing stackable row
(`newSlots = 0`) always fits, even for a legacy over-capacity warehouse; a new
row (`newSlots > 0`) fits only when `occupied + newSlots ≤ capacity`. This
matches the runtime check `target.is_none() && slots >= capacity` (the target
lookup happens before the capacity guard). -/
def warehouseDepositFits (capacity occupied newSlots : Nat) : Prop :=
  newSlots = 0 ∨ occupied + newSlots ≤ capacity

/-- Withdrawal admission checks the receiver's inventory slot capacity with the
same "zero new slots always fits" rule (`added_slots > 0 && current + added >
limit`). -/
def inventoryWithdrawFits (capacity occupied newSlots : Nat) : Prop :=
  newSlots = 0 ∨ occupied + newSlots ≤ capacity

-- ## Personal warehouse item eligibility and NPC/window guards

/-- Inventory item metadata checked by `WarehouseItemRules.canDeposit` / `canWithdraw`. -/
structure WarehouseItem where
  selfId : Nat := 0
  amount : Nat := 0
  equipped : Bool := false
  petLocked : Bool := false
  class2 : Nat := 0
  isQuestKind : Bool := false
  deriving Repr, DecidableEq

/-- Deposit eligibility: positive amount, not equipped, not pet-locked, not
castle regalia (6834..=6841), `class2 != 3`, kind not `Other.Quest` (Adena is
depositable and beginner shots are not restricted for warehouse deposit). -/
def warehouseCanDeposit (item : WarehouseItem) : Bool :=
  decide (0 < item.amount) && !item.equipped && !item.petLocked &&
    !C4Spec.Items.isCastleRegalia item.selfId && decide (item.class2 ≠ 3) &&
    !item.isQuestKind

/-- One warehouse row as checked by withdraw: the account owns the row, the
row is not pet-locked, stackable rows may request `1..=rowAmount`, and
non-stackable rows may only request exactly 1. -/
structure WithdrawRow where
  ownedByAccount : Bool := true
  petLocked : Bool := false
  stackable : Bool := false
  rowAmount : Nat := 0
  requested : Nat := 0
  deriving Repr, DecidableEq

/-- Withdraw eligibility. -/
def warehouseCanWithdraw (row : WithdrawRow) : Bool :=
  row.ownedByAccount && !row.petLocked &&
    (if row.stackable then
      decide (1 ≤ row.requested ∧ row.requested ≤ row.rowAmount)
    else decide (row.requested = 1))

/-- Warehouse talk state blocked conditions (dead, leaving, private store,
active enchant or active trade). -/
def warehouseBlocked (dead leaving privateStore activeEnchant activeTrade : Bool) : Bool :=
  dead || leaving || privateStore || activeEnchant || activeTrade

/-- Warehouse NPC/window guard: living player, open warehouse window, NPC title
Warehouse Keeper / Warehouse Chief / Freightman, distance `<= 300`, and the
Arena Manager (8225) exclusion. -/
def warehouseNpcAllowed (living windowOpen arenaManager : Bool) (title : String)
    (distance : Nat) : Bool :=
  living && windowOpen &&
    (title = "Warehouse Keeper" || title = "Warehouse Chief" || title = "Freightman") &&
    decide (distance ≤ 300) && !arenaManager

/-- Full personal warehouse deposit admission: item eligibility, unblocked
state and NPC/window guard all hold. -/
def warehouseDepositAllowed (item : WarehouseItem) (dead leaving privateStore
    activeEnchant activeTrade : Bool) (living windowOpen arenaManager : Bool)
    (title : String) (distance : Nat) : Bool :=
  warehouseCanDeposit item &&
    !warehouseBlocked dead leaving privateStore activeEnchant activeTrade &&
    warehouseNpcAllowed living windowOpen arenaManager title distance

/-- Full personal warehouse withdraw admission: row eligibility, unblocked
state and NPC/window guard all hold. -/
def warehouseWithdrawAllowed (row : WithdrawRow) (dead leaving privateStore
    activeEnchant activeTrade : Bool) (living windowOpen arenaManager : Bool)
    (title : String) (distance : Nat) : Bool :=
  warehouseCanWithdraw row &&
    !warehouseBlocked dead leaving privateStore activeEnchant activeTrade &&
    warehouseNpcAllowed living windowOpen arenaManager title distance

end C4Spec.Warehouse
