import C4Spec.DataSchema

/-! # Chronicle 4 D7 content-audit specification

Data-invariant schema for the three D7 content-audit rules:
`content.cross_reference_integrity`, `content.hash_manifest` and
`content.audit_coverage`. Counts, SHA-256 anchors and the unchecked ledger are
pinned by `verification/c4/oracle-vectors/content-audit.json` and
`citations.json`; the Lean predicates prove reference closure, digest
well-formedness and coverage-record consistency over those audited records. -/

namespace C4Spec.Content

open C4Spec.DataSchema

/-- Cross-reference audit record: reference closures plus known-gap counts. -/
structure CrossReferenceAudit where
  questNpcRefs : RefCensus
  spawnDefs : RefCensus
  strongType : RefCensus
  questNpcRewardRefs : RefCensus
  recipeRefs : RefCensus
  skillIdsWithoutNpcTemplate : Nat
  petOnlyNpcBindings : List Nat
  disabledReasonMismatches : List Nat
  deriving Repr, DecidableEq

/-- The D7 cross-reference audit at the pinned data snapshot. -/
def crossReferenceAudit : CrossReferenceAudit :=
  { questNpcRefs := { total := 153, resolved := 153, missing := 0 },
    spawnDefs := { total := 10320, resolved := 10320, missing := 0 },
    strongType := { total := 588, resolved := 588, missing := 0 },
    questNpcRewardRefs := { total := 39, resolved := 39, missing := 0 },
    recipeRefs := { total := 123, resolved := 61, missing := 62 },
    skillIdsWithoutNpcTemplate := 48,
    petOnlyNpcBindings := [12526, 12527],
    disabledReasonMismatches := [32, 35, 38, 39] }

/-- Which lowercase hex character admits a SHA-256 digest character? -/
def isHexChar (c : Char) : Bool :=
  let n := c.toNat
  (48 ≤ n && n ≤ 57) || (97 ≤ n && n ≤ 102) || (65 ≤ n && n ≤ 70)

/-- A well-formed SHA-256 digest: exactly 64 hex characters. -/
def isSha256Hex (s : String) : Bool :=
  decide (s.length = 64) && s.toList.all isHexChar

/-- A well-formed 40-hex-char git commit anchor. -/
def isCommit40 (s : String) : Bool :=
  decide (s.length = 40) && s.toList.all isHexChar

/-- The 13-file content hash manifest (paths and SHA-256 digests from the
    content audit at data snapshot `669313fbd`). -/
def contentManifest : List (String × String) :=
  [ ("data/World/c4_castle_services.json", "bb49699f65b8ec3c5c83cb32cb7590f6d1c59c9cf2f04a829fa1ce2d87e501ce"),
    ("data/World/c4_seven_signs.json", "36050d960eec3473f95023f59bbc18143e99a4c9c410b4de4eac0ff7c4c7864a"),
    ("data/ClanHalls/catalog.json", "0b16e25db1a880e6e293e3118726ebb124a0c15c4ed71a5462fd5eda7bb9eb66"),
    ("data/ClanHalls/doors.json", "f4ee2ea02c79c9986902744a7430d1c55c90f2cfb6d5f9be6b090af5613d333e"),
    ("data/ClanHalls/support.json", "e6037d250ff54e786a2da9a83631ceca73b29ddbd018e259583f24586e578f02"),
    ("data/Items/dimensional_diamond_exchanges.json", "4c2c05a0a001a1e583785a2c282df57a42323b6be7a8c94d22b8fd5e414dfa3c"),
    ("data/ExtractableItems/extractable_items.csv", "c2ea3e3d4456e45f98e0787e53ec7235ae12582b69c34def1e6aecc83621bd12"),
    ("data/Npcs/c4_quest_content.json", "784211a3d69eb6cce7134538a9857742f7e982e5c627317125713224cd840f08"),
    ("data/Npcs/Spawns/c4_quest_content.json", "1ab1a82738df5b0b73e3eb5cce7491c9791502f9077d94974ffa1881aaa5a50b"),
    ("data/Pets/c4-wolf-quiz.json", "cbf84dc22e127b5fa4fadb94cc8838dddc909bc4898c3fc5bec63e86dc7e4044"),
    ("data/Recipes/c4_high_grade_recipe_quests.json", "0858f3ce593c6f8f598536734f8b5e9e0641f5cba5717bf4d6221f8e53d104ad"),
    ("data/Npcs/ai.json", "ed472450925d9095e65964e8f8d1d173b6c620da077a329d45a1235d852da4c4"),
    ("data/RaidBoss/c4_grand_bosses.json", "5cb195450d2c71f633804549444dec805f6596364950a687760eef095e9bf292") ]

/-- Data snapshot commit anchor for the manifest. -/
def snapshotCommit : String := "669313fbd366a414fcf8b9cff51e94639d66c9f0"

/-- Hash manifest schema: 13 distinct paths, SHA-256 digests and the commit anchor. -/
def hashManifestWellFormed : Bool :=
  contentManifest.all (fun e => isSha256Hex e.2) &&
    decide ((contentManifest.map Prod.fst).Nodup) &&
    decide (contentManifest.length = 13) &&
    isCommit40 snapshotCommit

/-- D7 audit coverage metrics and the unchecked-item ledger. -/
structure CoverageMetrics where
  liveCovered : Nat
  activeTotal : Nat
  unchecked : Nat
  strongTypeAudited : Nat
  spawnTemplateRowsAudited : Nat
  spawnDefsAudited : Nat
  skillBindingRowsAudited : Nat
  representativeRewardRows : Nat
  recipeSourceQuests : Nat
  disabledReasonsAudited : Nat
  grandBossIds : Nat
  raidBalanceIds : Nat
  missingServiceNpcs : Nat
  perQuestScriptsModeled : Nat
  uncheckedLedger : List String
  deriving Repr, DecidableEq

/-- Coverage record partition: covered + unchecked = active total. -/
def CoverageMetrics.Balanced (m : CoverageMetrics) : Bool :=
  decide (m.liveCovered + m.unchecked = m.activeTotal)

/-- An audit is complete only when the unchecked ledger is empty and every
    active quest's script/reward row has a Lean/data model. -/
def auditComplete (m : CoverageMetrics) : Bool :=
  decide (m.unchecked = 0) && decide (m.perQuestScriptsModeled = m.activeTotal)

/-- The D7 coverage metrics at the pinned snapshot. -/
def coverageMetrics : CoverageMetrics :=
  { liveCovered := 41,
    activeTotal := 164,
    unchecked := 123,
    strongTypeAudited := 588,
    spawnTemplateRowsAudited := 4614,
    spawnDefsAudited := 10320,
    skillBindingRowsAudited := 9781,
    representativeRewardRows := 7,
    recipeSourceQuests := 11,
    disabledReasonsAudited := 16,
    grandBossIds := 12,
    raidBalanceIds := 586,
    missingServiceNpcs := 3,
    perQuestScriptsModeled := 0,
    uncheckedLedger :=
      [ "full per-quest reward values for 164 active quests",
        "full 3,750 NPC row audit",
        "full item/recipe catalog audit (D2)",
        "public C4 per-quest script comparison for every quest" ] }

end C4Spec.Content
