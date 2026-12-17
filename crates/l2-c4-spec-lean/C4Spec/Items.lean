import Init

/-! # Chronicle 4 item taxonomy and guard predicates

Clean-room Boolean model of the shared item rules used by D2 drops, NPC
sales, warehouse, trade, private stores, craft and enchant:

* restricted item id sets: beginner soulshots/spiritshots (5789/5790), clan
  ambition seal (3870), castle regalia (6834..=6841) and fishing rods
  (6529..=6534, 7560); hero weapons (7816..=7831) are excluded from enchant;
* pet-locked predicate from the pre-cutover JS `Item.fetchPetLocked`:
  `petInUse || petMeta.dead || petMeta.expired`;
* stackable flag semantics: explicit true/false wins. Strict paths (hot
  ItemWireMeta/Item, JS Item.fetchStackable and BackgroundDropResolver item
  snapshots, native is_stackable_strict) treat a missing flag as non-stackable;
  the native permissive fallback (ItemTemplate::is_stackable /
  StaticWorldData::is_item_stackable and the JSON loader flag) treats a missing
  or unknown flag as stackable;
* canonical row amount: stackable rows need a positive amount, non-stackable
  rows are amount 1.

Eligibility boundaries (NPC sell, trade, warehouse, store, drop, craft) apply
these predicates in their own modules. -/

namespace C4Spec.Items

/-- C4 Adena item id. -/
def adenaId : Nat := 57

/-- C4 beginner soulshot id. -/
def beginnerSoulshotId : Nat := 5789

/-- C4 beginner spiritshot id. -/
def beginnerSpiritshotId : Nat := 5790

/-- C4 clan ambition seal id. -/
def clanAmbitionSealId : Nat := 3870

/-- Pre-cutover `C4BeginnerShots.isRestricted`: beginner soulshots/spiritshots. -/
def isBeginnerShot (id : Nat) : Bool :=
  id = beginnerSoulshotId ∨ id = beginnerSpiritshotId

/-- Pre-cutover `CastleServices.isRegalia`: castle lord/member regalia ids. -/
def isCastleRegalia (id : Nat) : Bool :=
  decide (6834 ≤ id ∧ id ≤ 6841)

/-- Pre-cutover `Backpack.dropItem` restriction set: beginner shots, clan
ambition seal and castle regalia. -/
def isDropRestricted (id : Nat) : Bool :=
  isBeginnerShot id ∨ id = clanAmbitionSealId ∨ isCastleRegalia id

/-- Enchant-ineligible fishing rod ids (`is_fishing_rod`). -/
def isFishingRod (id : Nat) : Bool :=
  decide ((6529 ≤ id ∧ id ≤ 6534) ∨ id = 7560)

/-- Enchant-ineligible hero weapon ids (7816..=7831). -/
def isHeroWeapon (id : Nat) : Bool :=
  decide (7816 ≤ id ∧ id ≤ 7831)

/-- Pre-cutover `Item.fetchPetLocked`: in-use, dead or expired pet metadata. -/
def petLocked (inUse dead expired : Bool) : Bool :=
  inUse || dead || expired

/-- Explicit stackable flag with a mode-specific default for missing flags. -/
def effectiveStackable (explicit : Option Bool) (missingDefault : Bool) : Bool :=
  match explicit with
  | some value => value
  | none => missingDefault

/-- Strict stackable default: only explicit true is stackable; missing/false
means non-stackable (ItemWireMeta, JS Item.fetchStackable and BackgroundDropResolver
`etc.stackable === true`, native is_stackable_strict). -/
def hotStackable (explicit : Option Bool) : Bool :=
  effectiveStackable explicit false

/-- Cold background resolver item snapshot: the cited pre-cutover
BackgroundDropResolver uses `etc.stackable === true`, so a missing flag is
non-stackable (same as strict). -/
def coldStackable (explicit : Option Bool) : Bool :=
  effectiveStackable explicit false

/-- Permissive native fallback: only explicit false is non-stackable; missing or
unknown items default to stackable (ItemTemplate::is_stackable,
StaticWorldData::is_item_stackable and the JSON loader flag). -/
def nonStrictStackable (explicit : Option Bool) : Bool :=
  effectiveStackable explicit true

/-- Canonical row amount rule: stackable rows need a positive amount;
non-stackable rows carry amount 1. -/
def rowAmountValid (stackable : Bool) (amount : Nat) : Bool :=
  if stackable then decide (1 ≤ amount) else decide (amount = 1)

/-- Drop metadata rule: a stackable ground stack resets enchant to 0 while a
non-stackable stack preserves the item enchant. -/
def droppedEnchant (stackable : Bool) (enchant : Nat) : Nat :=
  if stackable then 0 else enchant

/-- Pet-lock boundary categories: sell, trade, warehouse deposit/withdraw,
private store, ground drop and craft material withdrawal. -/
inductive PetLockBoundary where
  | sell
  | trade
  | warehouseDeposit
  | warehouseWithdraw
  | privateStore
  | drop
  | craftMaterial
  deriving Repr, DecidableEq

/-- Boundary guard: a boundary's otherwise-eligible item is allowed only when
the pet is not locked (`petInUse || dead || expired`). -/
def boundaryGuard (_boundary : PetLockBoundary) (otherwiseEligible : Bool)
    (inUse dead expired : Bool) : Bool :=
  otherwiseEligible && !petLocked inUse dead expired

end C4Spec.Items
