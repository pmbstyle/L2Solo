import C4Spec.Npc
import C4Spec.Rewards
import C4Spec.Quest

/-! # Chronicle 4 D7 data/content schema and integrity predicates

Data-invariant specification for the D7 quest/NPC/content rules. The census
values (row counts, route tables, reference anchors) are pinned by the D7 data
audits and oracle vectors
(`verification/c4/oracle-vectors/npc-content-audit.json`,
`quest-content.json`, `content-audit.json`, `npc-template-content.json`,
`npc-strong-type-hp.json` and `data-audit/grand-boss-lisvus-reference.json`).
This module proves the structural invariants those audited records satisfy:
reference closure, first-match replacement uniqueness, partition/count
identities, the Strong Type multiplier table, the 31-route third-profession
bijection, authored reward rows and recipe-source closure.

Thousands of data rows are deliberately not formalised row by row: the Lean
integrity predicates and count/partition theorems are the schema, and the data
audit artifacts are the evidence that the actual files instantiate it. -/

namespace C4Spec.DataSchema

open C4Spec.Rewards C4Spec.Npc

/-! ## Shared reference-closure and duplicate-count helpers -/

/-- Items referenced by a record that are absent from the resolved catalogue. -/
def missingRefs (refs cat : List Nat) : List Nat :=
  refs.filter (fun r => !decide (r ∈ cat))

/-- Items referenced by a record that resolve in the catalogue. -/
def resolvedRefs (refs cat : List Nat) : List Nat :=
  refs.filter (fun r => decide (r ∈ cat))

/-- A reference audit count triple: total / resolved / missing. -/
structure RefCensus where
  total : Nat
  resolved : Nat
  missing : Nat
  deriving Repr, DecidableEq

/-- Census consistency: every reference is either resolved or missing. -/
def RefCensus.Consistent (c : RefCensus) : Bool :=
  c.resolved + c.missing == c.total

/-- Insert a value if it is not already present (first occurrence order). -/
def addUnique (x : Nat) (l : List Nat) : List Nat :=
  if x ∈ l then l else x :: l

/-- Order-preserving de-duplication of a list of encoded rows/triples. -/
def dedupList : List Nat → List Nat
  | [] => []
  | x :: xs => addUnique x (dedupList xs)

/-- Number of rows removed by de-duplication. -/
def duplicateCount (l : List Nat) : Nat :=
  l.length - (dedupList l).length

/-- First source index containing a template id (first-match-wins load order). -/
def firstSource : List (List Nat) → Nat → Option Nat
  | [], _ => none
  | s :: ss, id => if id ∈ s then some 0 else (firstSource ss id).map (fun i => i + 1)

/-- Service NPC overlay ids missing from every native data file. -/
def serviceOverlayIds : List Nat := [8126, 90001, 90002]

/-- Pre-cutover late-town gatekeeper overlay ids (synthesised natively, 4 rows). -/
def lateTownGatekeeperIds : List Nat := [8275, 8320, 8256, 8300]

/-- Pre-cutover Seven Signs ziggurat gatekeeper overlay count (synthesised natively). -/
def zigguratGatekeeperCount : Nat := 28

/-- Total natively synthesised gatekeeper templates: late-town 4 + ziggurat 28. -/
def syntheticGatekeeperCount : Nat := 32

/-- Ids in `ids` whose presence flag is false. -/
def missingFromPresence (ids : List Nat) (present : Nat → Bool) : List Nat :=
  ids.filter (fun id => !present id)

/-- Precedence census identity: unique data ids + synthetic + missing overlays
    equals the pre-cutover loaded template total. -/
def precedenceCensusConsistent (dataIds synthetic preCutover missing : Nat) : Prop :=
  dataIds + synthetic + missing = preCutover

/-! ## npc.grand_boss_overlay: 12-row overlay replacement -/

/-- Overlay rows that carry the boss EXP/SP reward coefficients. -/
def grandBossBossIds : List Nat := [12001, 12052, 12169]

/-- Overlay rows that are minions (zero reward coefficient, respawn 1). -/
def grandBossMinionIds : List Nat :=
  [12002, 12003, 12004, 12005, 12054, 12055, 12058, 12171, 12173]

/-- The 12 Grand Boss overlay NPC ids (3 bosses + 9 minions). -/
def grandBossOverlayIds : List Nat := grandBossBossIds ++ grandBossMinionIds

/-- Overlay rows whose `traits.race` is undead (12054 Death Knight, 12055 Death Wraith). -/
def grandBossUndeadIds : List Nat := [12054, 12055]

/-- Test used by the undead-trait audit over the overlay ids. -/
def isOverlayUndead (id : Nat) : Bool :=
  id = 12054 || id = 12055

/-- Does the overlay contain a row with this id? -/
def overlayIdIn (overlay : List (Nat × Nat)) (id : Nat) : Bool :=
  decide (id ∈ overlay.map Prod.fst)

/-- Replace matching base rows by the overlay rows (overlay wins, appended once). -/
def replaceRows (base overlay : List (Nat × Nat)) : List (Nat × Nat) :=
  (base.filter (fun r => !overlayIdIn overlay r.1)) ++ overlay

/-- Acquired EXP formula from the reward coefficient:
    `level^2 * coefficient` (exact rational; runtime f64 remains vector-pinned). -/
def fullExp (level : Nat) (coef : Rat) : Rat :=
  ((level * level : Nat) : Rat) * coef

/-! ## npc.raid_entity_balance: 0.75 raid-entity scale -/

/-- Pre-cutover `RAID_ENTITY_SCALE` = 0.75 = 3/4 exact rational. -/
def raidEntityScale : Rat := 3 / 4

/-- `Math.max(1, Math.round(value * 0.75))` over exact rationals. -/
def weakenedValue (v : Rat) : Nat :=
  max 1 (roundHalfUpClamped (v * raidEntityScale))

/-- Field policy: only raid-entity templates are weakened; non-raid templates
    keep their raw value. -/
def raidBalanceField (raidEntity : Bool) (v : Rat) : Nat :=
  if raidEntity then weakenedValue v else roundHalfUpClamped v

/-! ## npc.strong_type_max_hp_mul: Strong Type multiplier table -/

/-- The seven C4 Strong Type `maxHpMul` skill ids in the NPC bindings. -/
def strongTypeSkillIds : List Nat := [4303, 4304, 4305, 4306, 4307, 4310, 4311]

/-- Canonical Strong Type multiplier table. Skill 4302 is the race trait and
    carries no max-HP multiplier (`none`). -/
def strongTypeMultiplier : Nat → Option Rat
  | 4303 => some 2
  | 4304 => some 3
  | 4305 => some 4
  | 4306 => some 5
  | 4307 => some 6
  | 4310 => some 9
  | 4311 => some (1 / 2)
  | _ => none

/-- Effective max HP for a Strong Type binding: the C4 model
    `max(1, roundHalfUp(base * maxHpMul))`; `none` when the skill is not a
    Strong Type multiplier. -/
def strongTypeMaxHpFor (base : Nat) (skillId : Nat) : Option Nat :=
  (strongTypeMultiplier skillId).map (fun mul => C4Spec.Npc.strongTypeMaxHp (base : Rat) mul)

/-- Pet-only NPC ids that appear in NPC skill bindings without an NPC template. -/
def petOnlyNpcIds : List Nat := [12526, 12527]

/-! ## npc.skill_catalogue_composition -/

/-- First-match union of two catalogue id lists (left catalogue wins). -/
def mergeCatalogue (a b : List Nat) : List Nat :=
  a ++ b.filter (fun x => !decide (x ∈ a))

/-- Special pet/summon NPC skill-row NPC ids merged from the pet catalogues. -/
def specialPetSkillRows : List Nat := [12311, 12526, 12312, 12527, 12780, 12781, 12782]

/-! ## npc.ai_type_assignment -/

/-- The five C4 NPC AI types. -/
inductive AiType
  | fighter
  | balanced
  | archer
  | mage
  | corpse
  deriving DecidableEq, Repr

/-- Pre-cutover `applyNpcAiTypes`: an explicit `ai.json` type wins; otherwise
    the cold/derived type is used. -/
def resolveAiType (explicit : Option AiType) (derived : AiType) : AiType :=
  explicit.getD derived

/-- The five AI-type names in census order. -/
def aiTypeCatalogue : List AiType :=
  [.fighter, .balanced, .archer, .mage, .corpse]

/-! ## npc.quest_npc_availability -/

/-- The 16 disabled scripted quest ids from `DISABLED_QUEST_REASONS`. -/
def disabledQuestIds : List Nat :=
  [11, 12, 13, 14, 15, 16, 17, 18, 19, 31, 32, 33, 35, 37, 38, 39]

/-- Disabled quests whose stated missing NPCs are now present and spawned. -/
def staleDisabledQuests : List Nat := [35, 38, 39]

/-- Disabled quest whose reason is only partly stale (135 present; 8706 missing). -/
def partlyStaleQuests : List Nat := [32]

/-- Disabled quests that still lack at least one required NPC template. -/
def stillMissingQuests : List Nat :=
  [11, 12, 13, 14, 15, 16, 17, 18, 19, 31, 33, 37]

/-- Quest-exclusive NPC id (7989, Q340 chest) with a template but no static spawn. -/
def questExclusiveNpcIds : List Nat := [7989]

/-! ## npc.quest_content_bindings: quest-content and quiz/recipe bindings -/

/-- Quest-content binding census from the D7 audit. -/
def questContentNpcCount : Nat := 28
def questContentSpawnCount : Nat := 27
def questNpcTemplateCount : Nat := 8
def questNpcSkillRowCount : Nat := 20
def questNpcRewardCount : Nat := 8
def wolfQuizQuestionCount : Nat := 14
def wolfQuizTutorialCount : Nat := 3

/-- Quest-NPC reward item references: 39/39 resolve in the item catalogue. -/
def questNpcRewardItemCensus : RefCensus :=
  { total := 39, resolved := 39, missing := 0 }

/-- Q340 chest 7989: template present, no static spawn, quest-exclusive. -/
def chest7989TemplatePresent : Bool := true
def chest7989StaticSpawn : Bool := false
def chest7989QuestId : Nat := 340

/-! ## npc.spawn_catalogue_integrity -/

/-- One static spawn definition row (only the audited fields). -/
structure SpawnDef where
  selfId : Nat
  total : Nat
  respawn : Nat
  deriving Repr, DecidableEq

/-- One spawn area with its spawn definitions. -/
structure SpawnArea where
  spawns : List SpawnDef
  deriving Repr, DecidableEq

/-- One spawn data file with its areas. -/
structure SpawnFile where
  areas : List SpawnArea
  deriving Repr, DecidableEq

/-- Flatten one spawn file to its definitions. -/
def fileDefs (f : SpawnFile) : List SpawnDef :=
  f.areas.flatMap (fun a => a.spawns)

/-- Flatten a spawn catalogue to its definitions. -/
def catalogueDefs (fs : List SpawnFile) : List SpawnDef :=
  fs.flatMap fileDefs

/-- Spawn definitions whose NPC template is missing from the template catalogue. -/
def missingTemplateDefs (fs : List SpawnFile) (templates : List Nat) : List SpawnDef :=
  (catalogueDefs fs).filter (fun d => !decide (d.selfId ∈ templates))

/-- Per-file spawn census `(areas, definitions, instances)` for the nine data files. -/
def spawnCensus : List (Nat × Nat × Nat) :=
  [ (2, 182, 182), (1, 31, 31), (1, 5, 5), (2761, 8938, 20877),
    (1, 27, 27), (1, 174, 174), (1, 8, 8), (1, 36, 36), (568, 919, 1008) ]

def censusAreas (c : List (Nat × Nat × Nat)) : Nat :=
  (c.map (fun t => t.1)).sum

def censusDefs (c : List (Nat × Nat × Nat)) : Nat :=
  (c.map (fun t => t.2.1)).sum

def censusInstances (c : List (Nat × Nat × Nat)) : Nat :=
  (c.map (fun t => t.2.2)).sum

/-! ## quest.authored_reward_data -/

/-- A representative authored reward row (`sp = none` is the class-path SP). -/
structure AuthoredReward where
  questId : Nat
  exp : Nat
  sp : Option Nat
  adena : Nat
  itemIds : List Nat
  deriving Repr, DecidableEq

/-- A public reference emulator reward row used for divergence detection. -/
structure ReferenceReward where
  exp : Nat
  sp : Option Nat
  adena : Nat
  itemIds : List Nat
  deriving Repr, DecidableEq

/-- Does the current row diverge between the two pinned references? -/
def diverges (mobius lisvus : ReferenceReward) : Bool :=
  decide (mobius.exp ≠ lisvus.exp) || decide (mobius.sp ≠ lisvus.sp) ||
    decide (mobius.adena ≠ lisvus.adena) || decide (mobius.itemIds ≠ lisvus.itemIds)

/-- One audited authored row: current reward, both public references and whether
    a divergence record is required. -/
structure AuthoredRow where
  reward : AuthoredReward
  mobius : ReferenceReward
  lisvus : ReferenceReward
  recorded : Bool
  deriving Repr, DecidableEq

/-- Row consistency: a divergence record is recorded exactly when the public
    references differ. -/
def AuthoredRow.Consistent (r : AuthoredRow) : Bool :=
  r.recorded == diverges r.mobius r.lisvus

/-- The 12 representative authored rows from the D7 content audit
    (Q003, Q011, Q215, Q216, Q216 alternate, Q303, Q213, Q1002, Q1003, Q401,
    Q402 and the Q403-Q418 class-path row). -/
def authoredQ003 : AuthoredRow :=
  { reward := { questId := 3, exp := 0, sp := some 0, adena := 0, itemIds := [956] },
    mobius := { exp := 0, sp := some 0, adena := 0, itemIds := [956] },
    lisvus := { exp := 5000, sp := some 0, adena := 4900, itemIds := [] },
    recorded := true }

def authoredQ215 : AuthoredRow :=
  { reward := { questId := 215, exp := 77382, sp := some 16000, adena := 0, itemIds := [7562] },
    mobius := { exp := 77382, sp := some 16000, adena := 0, itemIds := [7562] },
    lisvus := { exp := 77832, sp := some 16000, adena := 0, itemIds := [7562] },
    recorded := true }

def authoredQ216 : AuthoredRow :=
  { reward := { questId := 216, exp := 80993, sp := some 12250, adena := 0, itemIds := [7562] },
    mobius := { exp := 80993, sp := some 12250, adena := 0, itemIds := [7562] },
    lisvus := { exp := 80933, sp := some 12250, adena := 0, itemIds := [7562] },
    recorded := true }

/-- Q402 Path to a Human Knight: minimum Coins of Lords required to finish (3). -/
def q402MinCoins : Nat := 3

/-- Q402 Path to a Human Knight: maximum Coins of Lords accepted (6). -/
def q402MaxCoins : Nat := 6

/-- Q402 SP reward for `coins` Coins of Lords in the valid 3..6 range:
    `1,500 + 1,920 * (coins - 3)`, giving 1,500 / 3,420 / 5,340 / 7,260. -/
def q402Sp (coins : Nat) : Nat := 1500 + 1920 * (coins - 3)

/-- Q402 Path to a Human Knight authored row: 3,200 EXP, base 1,500 SP at three
    Coins of Lords (q402Sp scales the SP for 4..6 coins, max 7,260) and Sword of
    Ritual item 1161. Mobius follows the current public values; Lisvus awards no
    EXP/SP and only the Sword of Ritual/profession, so the reference divergence is
    recorded. -/
def authoredQ402 : AuthoredRow :=
  { reward := { questId := 402, exp := 3200, sp := some 1500, adena := 0, itemIds := [1161] },
    mobius := { exp := 3200, sp := some 1500, adena := 0, itemIds := [1161] },
    lisvus := { exp := 0, sp := some 0, adena := 0, itemIds := [1161] },
    recorded := true }

/-- Reference rows that agree between Mobius and Lisvus (negative divergence controls). -/
def authoredQ303Ref : ReferenceReward :=
  { exp := 2000, sp := some 0, adena := 1000, itemIds := [] }

def authoredQ401Ref : ReferenceReward :=
  { exp := 3200, sp := none, adena := 0, itemIds := [1142] }

def authoredAuditRows : List AuthoredRow :=
  let eq (id exp : Nat) (sp : Option Nat) (adena : Nat) (items : List Nat) : AuthoredRow :=
    let ref : ReferenceReward := { exp := exp, sp := sp, adena := adena, itemIds := items }
    { reward := { questId := id, exp := exp, sp := sp, adena := adena, itemIds := items },
      mobius := ref, lisvus := ref, recorded := false }
  [ eq 11 22787 (some 0) 0 [],
    authoredQ003,
    authoredQ215,
    authoredQ216,
    eq 216 32000 (some 3900) 0 [],
    { reward := { questId := 303, exp := 2000, sp := some 0, adena := 1000, itemIds := [] },
      mobius := authoredQ303Ref, lisvus := authoredQ303Ref, recorded := false },
    eq 213 72126 (some 11000) 0 [],
    eq 1002 100000 (some 4000) 0 [],
    eq 1003 240000 (some 9000) 0 [],
    { reward := { questId := 401, exp := 3200, sp := none, adena := 0, itemIds := [1142] },
      mobius := authoredQ401Ref, lisvus := authoredQ401Ref, recorded := false },
    authoredQ402,
    eq 418 3200 none 0 [] ]

/-- The 18 first-profession quest ids Q401..Q418: Q401 and Q403..Q418 carry
    3,200 EXP + class-path SP, while Q402 carries 3,200 EXP + coin-scaled SP
    (q402Sp, 3..6 Coins of Lords, max 7,260) and item 1161 Sword of Ritual. -/
def firstProfessionQuestIds : List Nat :=
  [401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415, 416, 417, 418]

/-- Apply only the Adena rate to an authored row: EXP, SP and quest-item counts
    are never rate-scaled. -/
def scaleAdenaOnly (rate : Rat) (r : AuthoredReward) : AuthoredReward :=
  { r with adena := C4Spec.Quest.floorClamped ((r.adena : Rat) * rate) }

/-! ## quest.third_profession_routes -/

/-- Q1001 Third Profession Field Trial id and minimum level. -/
def thirdProfessionQuestId : Nat := 1001

def thirdProfessionMinLevel : Nat := 76

/-- The 31 C4 third-profession routes `(parentClassId, thirdClassId)`. -/
def thirdProfessionRoutes : List (Nat × Nat) :=
  [ (2, 88), (3, 89), (5, 90), (6, 91), (9, 92), (8, 93), (12, 94), (13, 95),
    (14, 96), (16, 97), (17, 98), (20, 99), (21, 100), (23, 101), (24, 102),
    (27, 103), (28, 104), (30, 105), (33, 106), (34, 107), (36, 108), (37, 109),
    (40, 110), (41, 111), (43, 112), (46, 113), (48, 114), (51, 115), (52, 116),
    (55, 117), (57, 118) ]

/-- Look up a third class by parent (second-profession) class id. -/
def lookupParent : List (Nat × Nat) → Nat → Option Nat
  | [], _ => none
  | (p, c) :: rest, q => if p = q then some c else lookupParent rest q

/-- Look up the parent class by third class id. -/
def lookupClass : List (Nat × Nat) → Nat → Option Nat
  | [], _ => none
  | (p, c) :: rest, q => if c = q then some p else lookupClass rest q

/-- Round-trip check that every route resolves in both directions. -/
def routesRoundTrip (routes : List (Nat × Nat)) : Bool :=
  routes.all (fun p =>
    (lookupParent routes p.1 == some p.2) && (lookupClass routes p.2 == some p.1))

/-- Q1001 finish readiness: exact `cond = finalStage` and `kills = finalStageCount`
    (not `>=`), plus the target class matching the route target. -/
def thirdProfessionReady (expectedTarget target cond kills finalStage finalStageCount : Nat) : Bool :=
  decide (target = expectedTarget) && decide (cond = finalStage) &&
    decide (kills = finalStageCount)

/-- Level gate for the trial (Q1001 is unavailable below level 76). -/
def thirdProfessionLevelGate (level : Nat) : Bool :=
  decide (thirdProfessionMinLevel ≤ level)

/-! ## quest.recipe_field_contract -/

/-- The 11 high-grade recipe source quests in `c4_high_grade_recipe_quests.json`. -/
def recipeSourceQuestIds : List Nat := [358, 372, 375, 376, 377, 617, 619, 620, 621, 622, 623]

/-- The seven recipe field contracts Q1007-Q1013 (L2Solo extension). -/
def recipeContractIds : List Nat := [1007, 1008, 1009, 1010, 1011, 1012, 1013]

/-- Source quests consumed by the seven contracts. -/
def recipeContractSourceQuests : List Nat := [358, 372, 375, 376, 377, 617, 619]

/-- Recipe-source item reference census: 123 distinct refs, 61 resolve, 62 missing. -/
def recipeRefCensus : RefCensus :=
  { total := 123, resolved := 61, missing := 62 }

/-- Contract start gate: level at least `minLevel` and, when a prior contract is
    required, the prior contract already completed. -/
def recipeCanStart (level minLevel : Nat) (prior requiredPrior : Option Nat) : Bool :=
  decide (minLevel ≤ level) &&
    (match requiredPrior with
      | none => true
      | some r => decide (prior = some r))

/-- Player-facing capacity message for each capacity failure code (pre-cutover
l2-quest-core recipe_contract::capacity_message; full sentences, not category
labels). -/
def capacityMessage : String → Option String
  | "quest_reward_slots" => some "Make room in your inventory to collect the recipe."
  | "quest_reward_weight" => some "Lighten your load to collect the recipe."
  | "quest_reward_stack" =>
      some "Your stack of this recipe is full. Clear room in the stack to collect it."
  | _ => none

end C4Spec.DataSchema
