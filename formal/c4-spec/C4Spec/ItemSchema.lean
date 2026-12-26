import Init
import C4Spec.Progression

/-! # Chronicle 4 data schema and integrity predicates

Clean-room data-invariant models for the D2/D8 data rules (`item.data_bounds`,
`item.data_reference_integrity`, `craft.recipe_data`, `data.c4_table_schema`).
The Lean layer formalizes the schema, reference-closure and bound predicates and
proves structural theorems; the concrete row values, file manifests and census
counts are pinned by the committed data-audit baseline
(`verification/c4/data-audit/d2-baseline.json`), the table-schema inventory and
the oracle vectors (`item-rules.json`, `item-data-invariants.json`,
`c4-table-schema.json`). No row-by-row data table is formalized here. -/

namespace C4Spec.ItemSchema

-- ## Generic list predicates

/-- Count entries of a list that fail a Boolean predicate. -/
def countBad {α : Type} (p : α → Bool) (l : List α) : Nat := (l.filter p).length

-- ## `item.data_bounds`: item price/mass, reward and recipe numeric bounds

/-- One physical item row: finite non-negative price and mass. -/
structure ItemRow where
  selfId : Nat := 0
  price : Rat := 0
  mass : Rat := 0
  deriving Repr, DecidableEq

def itemRowBoundsValid (row : ItemRow) : Prop :=
  0 ≤ row.price ∧ 0 ≤ row.mass

/-- One reward/spoil item row: chance in `0..=100` and non-negative integers with
`min <= max`. -/
structure RewardItemRow where
  selfId : Nat := 0
  chance : Rat := 0
  minAmount : Nat := 0
  maxAmount : Nat := 0
  deriving Repr, DecidableEq

def rewardItemBoundsValid (item : RewardItemRow) : Prop :=
  0 ≤ item.chance ∧ item.chance ≤ 100 ∧ item.minAmount ≤ item.maxAmount

/-- One reward/spoil group: `overall >= 0` (values above 100 are valid yield
semantics) and every item row within bounds. -/
structure RewardGroupRow where
  overall : Rat := 0
  items : List RewardItemRow := []
  deriving Repr, DecidableEq

def rewardGroupBoundsValid (group : RewardGroupRow) : Prop :=
  0 ≤ group.overall ∧ ∀ item ∈ group.items, rewardItemBoundsValid item

-- ## `craft.recipe_data`: recipe schema, parse rules and first-match lookups

/-- One parsed recipe row. -/
structure RecipeRow where
  type : String := "common"
  recipeId : Nat := 0
  recipeItemId : Nat := 0
  level : Nat := 0
  materials : List (Nat × Nat) := []
  productId : Nat := 0
  productCount : Nat := 0
  npcFee : List (Nat × Nat) := []
  mpCost : Nat := 0
  successRate : Nat := 0
  deriving Repr, DecidableEq

/-- Numeric/structural bounds of one parsed recipe row (data census: levels
1..9, mpCost 10..900, productCount 1..650, successRate in 0..100, positive
recipe/scroll/product ids). -/
def recipeRowBoundsValid (r : RecipeRow) : Prop :=
  1 ≤ r.level ∧ r.level ≤ 9 ∧ 10 ≤ r.mpCost ∧ r.mpCost ≤ 900 ∧
  1 ≤ r.productCount ∧ r.productCount ≤ 650 ∧ r.successRate ≤ 100 ∧
  0 < r.recipeId ∧ 0 < r.recipeItemId ∧ 0 < r.productId

/-- `recipes.csv` field parser: keep the 11 parsed columns, skip lines with
fewer than 11 fields or an empty type, and normalize the type (`dwarven` kept,
any other type falls back to `common`). -/
def recipeTypeOf (rawType : String) : String :=
  if rawType = "dwarven" then "dwarven" else "common"

def recipeFieldsValid : List String → Bool
  | [] => false
  | t :: rest => decide (11 ≤ (t :: rest).length) && decide (t ≠ "")

/-- Parse the first 11 semicolon-separated fields; `none` for skipped lines. -/
def parseRecipeFields : List String → Option (String × List String)
  | [] => none
  | t :: rest =>
      if recipeFieldsValid (t :: rest) then
        some (recipeTypeOf t, (t :: rest).take 11)
      else none

/-- First-match recipe lookup by scroll item id (`recipeItemId`). -/
def firstRecipeByScroll : List RecipeRow → Nat → Option RecipeRow
  | [], _ => none
  | r :: rest, key => if r.recipeItemId = key then some r else firstRecipeByScroll rest key

/-- Duplicate scroll mapping first-row-wins: scroll 5008 maps to recipes 138
and 436; the earlier row (recipe 138) is selected. -/
def recipe138 : RecipeRow := { type := "dwarven", recipeId := 138, recipeItemId := 5008, level := 6, productId := 264, productCount := 1, mpCost := 171, successRate := 60 }
def recipe436 : RecipeRow := { type := "dwarven", recipeId := 436, recipeItemId := 5008, level := 6, productId := 264, productCount := 1, mpCost := 171, successRate := 60 }

-- ## `item.data_reference_integrity`: catalog first-match and closure

/-- One item catalog row: `selfId`, `class2` and optional explicit stackable flag. -/
structure ItemCatalogEntry where
  selfId : Nat := 0
  class2 : Nat := 0
  stackable : Option Bool := none
  deriving Repr, DecidableEq

/-- First-match item lookup over the full catalog (`data/Items` in loader order
followed by the grand-boss overlay). -/
def firstMatchEntry : List ItemCatalogEntry → Nat → Option ItemCatalogEntry
  | [], _ => none
  | e :: rest, id => if e.selfId = id then some e else firstMatchEntry rest id

/-- Referenced ids that do not resolve to any catalog template. -/
def missingReferenceCount (catalog : List ItemCatalogEntry) (refs : List Nat) : Nat :=
  countBad (fun id => (firstMatchEntry catalog id).isNone) refs

/-- Stackable flag census over unique catalog templates: explicit true,
explicit false and missing; the three classes partition the table. -/
def stackableCensus : List (Option Bool) → Nat × Nat × Nat
  | [] => (0, 0, 0)
  | none :: rest =>
      let s := stackableCensus rest
      (s.1, s.2.1, s.2.2 + 1)
  | some true :: rest =>
      let s := stackableCensus rest
      (s.1 + 1, s.2.1, s.2.2)
  | some false :: rest =>
      let s := stackableCensus rest
      (s.1, s.2.1 + 1, s.2.2)

-- ## `data.c4_table_schema`: experience, pet, active-skill and skill-tree schema

/-- Experience table schema anchors: 80 entries (indices 0..79), index 0 = 0,
strictly increasing thresholds, `t 77 = 1511275834` (level 78 start),
`t 78 = 2099275834` (C4 cap threshold) and `t 79 = 4200000000` (unused sentinel). -/
def experienceSchema (t : Nat → Nat) : Prop :=
  t 0 = 0 ∧ t 77 = 1511275834 ∧ t 78 = 2099275834 ∧ t 79 = 4200000000 ∧
    ∀ n, n < 79 → t n < t (n + 1)

/-- One pet-stats row (`c4-stats.json`: npc id, level 1..81, cumulative EXP). -/
structure PetRow where
  npcId : Nat := 0
  level : Nat := 0
  exp : Nat := 0
  deriving Repr, DecidableEq

/-- Pet-stats table: 12 pet NPC ids and one 81-row block per NPC (levels 1..81;
level 81 EXP is the max-exp sentinel, so max EXP = `exp - 1`). -/
structure PetStatsTable where
  ids : List Nat := []
  blocks : List (List PetRow) := []
  deriving Repr, DecidableEq

def petStatsSchema (t : PetStatsTable) : Prop :=
  t.ids.length = 12 ∧ t.blocks.length = 12 ∧
    ∀ block ∈ t.blocks, block.length = 81

/-- The level-81 sentinel gives `max EXP = sentinel - 1`; the three pinned
sentinel values are 639402879 (npc 12077), 44612271 (npc 12564) and 10000001
(npc 12780). -/
def petMaxExp (sentinel : Nat) : Nat := sentinel - 1

/-- One row of the active-skill table: skill id and per-level power values. -/
structure SkillRow where
  selfId : Nat := 0
  powers : List Nat := []
  deriving Repr, DecidableEq

/-- First-match skill lookup by id. -/
def lookupSkillPowers : List SkillRow → Nat → Option (List Nat)
  | [], _ => none
  | r :: rest, id => if r.selfId = id then some r.powers else lookupSkillPowers rest id

/-- Active-skill table schema: 1275 unique skill ids (incl. 326 Build Advanced Headquarters and 1325 Fortune of Noblesse), with the pinned
resurrection/SP roll power rows (1016, 1254, 2014, 2049, 2062, 2167, 2179). -/
def activeSkillsSchema (rows : List SkillRow) : Prop :=
  rows.length = 1275 ∧ (rows.map SkillRow.selfId).Nodup ∧
  lookupSkillPowers rows 1016 = some [0, 20, 30, 40, 50, 55, 60, 65, 70] ∧
  lookupSkillPowers rows 1254 = some [0, 20, 30, 40, 50, 55] ∧
  lookupSkillPowers rows 2014 = some [0] ∧
  lookupSkillPowers rows 2049 = some [100] ∧
  lookupSkillPowers rows 2062 = some [100] ∧
  lookupSkillPowers rows 2167 = some [500, 5000, 100000] ∧
  lookupSkillPowers rows 2179 = some [100]

/-- One skill-tree entry: class, skill id and required level (`level`/`pLevel`). -/
structure SkillTreeEntry where
  classId : Nat := 0
  skillId : Nat := 0
  level : Nat := 0
  pLevel : Nat := 0
  deriving Repr, DecidableEq

def treeSkillIds (entries : List SkillTreeEntry) : List Nat :=
  entries.map SkillTreeEntry.skillId

def distinctTreeSkillIds (entries : List SkillTreeEntry) : Nat :=
  (treeSkillIds entries).eraseDups.length

def missingTreeDefinitions (entries : List SkillTreeEntry) (defs : List Nat) : Nat :=
  countBad (fun id => decide (id ∉ defs)) (treeSkillIds entries)

/-- Skill-tree schema: 89 class trees, 510 distinct skill ids, 1,638 entries and
zero tree skill ids missing from the active/passive/switch definitions. -/
def skillTreeSchema (classes : Nat) (entries : List SkillTreeEntry) (defs : List Nat) : Prop :=
  classes = 89 ∧ entries.length = 1638 ∧ distinctTreeSkillIds entries = 510 ∧
    missingTreeDefinitions entries defs = 0

-- ## D2 audit manifest summary

/-- D2 audit manifest summary: `files` source paths across `sections` audit
sections, with `accounted` covered by the table/vector/oracle/audit/link
sections and `residual` working-tree paths. The invariant is the partition
`accounted + residual = files`; concrete counts are pinned by
`verification/c4/data-audit/d2-baseline.json`. -/
structure D2AuditManifest where
  files : Nat := 195
  sections : Nat := 9
  accounted : Nat := 192
  residual : Nat := 3
  deriving Repr, DecidableEq

def d2ManifestValid (m : D2AuditManifest) : Prop :=
  m.sections = 9 ∧ m.residual = 3 ∧ m.accounted + m.residual = m.files

def d2AuditManifestDefault : D2AuditManifest := {}

end C4Spec.ItemSchema
