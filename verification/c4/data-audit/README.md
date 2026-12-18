# D2 item, recipe, reward, shop and full C4 reference reconciliation audit

This directory holds the read-only D2 data-invariant and D2-11 full C4 reference
reconciliation audits. It backs `item.data_reference_integrity` and
`craft.recipe_data` in `../rule-registry.json`, the `D2.item-data-invariants` /
`D2.crafting-recipes` rows in `../coverage-matrix.json`, and the other D2 data
rows. Local snapshot import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation;
reference closure is complete against the public-safe full C4 snapshot.

Neither audit writes data, snapshots or baseline files. Each computes the current
snapshot and compares it with its committed baseline; any difference exits
non-zero so that data fixes, new local reconciliation items and data edits are
reviewed and re-baselined explicitly. No missing item or recipe row is invented
and no data files are modified by this harness.

## Files

| Path | Purpose |
| --- | --- |
| `check_item_inventory_integrity.mjs` | Read-only D2 local-snapshot audit and baseline gate (`--check`, `--json`, `--emit-baseline`, `--help`). Also exports `collectD2Audit` and `parseRecipeCsv`, imported by `../gen-oracle-vectors.mjs` and `check_d2_reconciliation.mjs`. |
| `d2-baseline.json` | Baseline snapshot: metadata, SHA-256 manifest of the 195 local source files (74 item catalogs, `recipes.csv`, 51 reward files, quest-NPC rewards, grand-boss overlay, embedded buy-list module, 65 top-level `data/Npcs` JSON files and the loader source), `referenceFiles` hashes of the two full C4 snapshots, `fullC4Reference` closure/census and the 9 local audit sections. |
| `check_d2_reconciliation.mjs` | Read-only D2-11 full C4 reconciliation audit and baseline gate (`--check`, `--json`, `--emit-baseline`, `--help`). Exports `collectD2Reconciliation`, imported by `../gen-oracle-vectors.mjs`. |
| `d2-reconciliation-baseline.json` | Pinned full-reference reconciliation snapshot: public/four-build census, local snapshot gaps, reference closure, recipe/NPC-fee reconciliation, stackable/numeric/display-name audit, duplicate selfIds, shop list 71 / NPC 7420 facts, rewards, Seven Signs and issue data parts. |
| `c4-full-item-snapshot.json` | Public-safe full C4 reference item snapshot: 7,849 four-build canonical items (ids 1..7849) with id/type/name/price/weight/stackable/maxCount/trade/drop/destruct/consumeType/public flags. 7,838 ids carry public C4 data; 11 are internal four-build-only (7839-7849). Public display names are used for public ids. |
| `c4-full-recipe-snapshot.json` | Public-safe full C4 recipe snapshot: 782 canonical rows with materials/product/mp/success/level/catalyst, four-build canonical NPC fees and the public CSV fee column; pins the canonical duplicate scroll 5008 edge (recipes 138/436). |
| `../oracle-vectors/item-data-invariants.json` | Generated oracle vectors for the frozen-adapter local invariants: 16 vectors (8 `item.data_reference_integrity` + 8 `craft.recipe_data`; original 16 unchanged). The 14 full-C4 reconciliation vectors are in `../oracle-vectors/d2-reconciliation.json` under non-blocking `shop.price_resolution` (18 shop vectors + 14 reconciliation = 32). |
| `../oracle-vectors/quest-content.json` | Recipe-source vectors for 11 source quests / 7 contracts (Q1007-Q1013). |
| `grand-boss-lisvus-reference.json` | Read-only extract of the 12 public Lisvus C4 Grand Boss NPC rows and skill bindings for the `npc.grand_boss_overlay` rule (not part of the D2 baseline manifest). |

## Canonical source hierarchy for the full C4 snapshot

- **Four-build reference is primary** for the full 7,849-item catalog, recipe rows,
  stackable flags, numeric fields, maximum counts and trade/drop/destruct flags.
- **Public C4 data** (L2J Lisvus commit `fdc7e33af5d69067b41a6ee7cc7c07fe7aa35975`:
  `datapack/data/stats/items` 79 XML files / 7,838 ids and `datapack/data/recipes.csv`)
  corroborates display names, recipe rows and closure, and is recorded where it
  diverges.
- Canonical four-build stackable: 5,455 true / 2,394 false. Public C4 marks 5,465
  true; the only delta is 10 dummy quest items (6623-6632) that four-build marks
  non-stackable. Public weight diverges from four-build on 17 ids (e.g. 6316 30/10,
  3031 10/5, 2515/4038/5168 40/10); public price differs on 1,146 ids (775 public
  zero-price rows, mostly shop/recipe items where four-build carries the value).

## What the audits check

### D2 local-snapshot invariants

- **Item catalog** (`data/Items/{Armors,Weapons,Others}/*.json` in native load
  order: base files before `c4_*` overrides, then alphabetical, plus
  `data/RaidBoss/c4_grand_bosses.json` `items[]`): 74 files, 6,089 raw rows ->
  6,084 unique ids; 3 grand-boss items (6660-6662) with no overlap -> 6,087
  full-catalog ids; 5 duplicate selfIds (5550-5554 in `data/Items/Others/others.json`
  and `data/Items/Others/c4_a_grade.json`; same name and stackable flag but
  `template.class2` 5 vs 0, first match wins and both native and pre-cutover
  load order select `others.json`). Canonical full snapshot has 0 duplicates and
  one row per id; all 5 ids are referenced as recipe materials.
- **Explicit stackable flags**: 3,763 `true`, 651 `false`, 1,670 missing across
  19 equipment kinds in unique `data/Items` templates, plus 3 grand-boss items
  missing = 1,673 in the full catalog; 0 invalid flag values. All 1,673 missing
  rows are canonical non-stackable (armor 695 + accessary 113 + weapon 862 = 1,670
  data rows + 3 overlay), so absent-flag default non-stackable matches canonical;
  deviations are 200 local false that are canonical true (Other.None 87,
  Other.Quest 111, Other.Material 2) and 22 local true that are canonical false
  (6 compressed shot packages, 5 escape scrolls, 11 quest items 990-1000).
- **Price and mass bounds**: 0 bad prices, 0 bad masses (finite number >= 0 on
  every physical row, including shadowed duplicate rows); max price 48,800,000
  (item 6365, `data/Items/Weapons/c4_raid_bosses.json`), max mass 10,980
  (item 60, `data/Items/Armors/armors.json`).
- **Recipe catalog** (`data/Recipes/recipes.csv`): 782 well-formed rows
  (681 dwarven, 101 common), 0 malformed rows, 0 invalid types, 0 bad numeric
  fields, 0 extra-field rows, 0 malformed item lists, 0 empty material or
  NPC-fee lists, 0 invalid levels/MP/product/rate/id values; levels 1..9,
  mpCost 10..900, product counts 1..650, success rates {25: 1, 60: 139, 70: 15,
  100: 627}; 782 unique `recipeId` values and 781 unique `recipeItemId` values;
  one duplicate scroll mapping (`recipeItemId` 5008 -> recipes 138 and 436,
  otherwise identical; first-match lookup keeps 138).
- **Recipe -> item reference closure** against the local snapshot: 133 of 782
  recipes reference 179 distinct missing ids in 634 references (101 recipe
  scrolls, 374 material refs / 108 distinct ids, 58 products, 101 NPC-fee refs).
  All 179 ids resolve in the full C4 snapshot.
- **NPC rewards and spoils** (`data/Npcs/Rewards/*.json`): all 51 files are in
  the loader manifest; 3,368 rows, 8,178 groups (4,584 reward + 3,594 spoil),
  19,764 item references, 0 missing; 11 groups have overall > 100 (max 200 at
  NPC 12211) and are valid yield semantics, documented exceptions.
- **Quest-NPC rewards, epic drops and shops**: quest rewards 8 rows / 18 groups /
  35 refs / 0 missing; epic drops 3 rows (12001/6660, 12052/6662, 12169/6661) /
  0 missing; 87 buy lists / 100 NPC shops / 8 fallback keys / 3,832 entries /
  544 unique ids / 0 missing templates / 3,799 base + 33 fallback prices; 98 NPC
  refs in data + 2 inline, 0 unresolved.

### D2-11 full C4 reference reconciliation

- **Full snapshot census**: 7,849 items (ids 1..7849 contiguous), 7,838 public
  C4 ids + 11 four-build-only ids 7839-7849; types weapon 935 / etcitem 3,753 /
  armor 793 / asset 2 / accessary 120 / questitem 2,246; canonical stackable
  5,455/2,394; canonical max price 57,000,000 (6611), max weight 10,980 (60).
- **Local snapshot vs full C4**: local has 6,087 full ids (6,084 data + 3
  overlay) and lacks 1,762 ids (1,751 public + 11 four-build-only; all 1,762
  present in the full snapshot). Primary-reference breakdown: 179 recipe, 64
  quest (62 referenced + 2 requires), 7 fishing rods (6529-6534, 7560), 3 SP
  scrolls (5593-5595), 4 additional Seven Signs ids (5590, 5591, 5592, 5707),
  1,505 other. Types: etcitem 1,099 / questitem 500 / armor 87 / weapon 72 /
  accessary 4.
- **Reference closure against full C4**: public-CSV recipes 7,779 refs / 0
  missing; canonical recipes 6,865 refs / 0 missing; rewards 19,764 / 0; quest
  rewards 35 / 0; epic drops 3 / 0; shop entries 3,832 / 0; quest references
  123 / 0; Seven Signs 429 candidate item ids / 0; DDE 18 recipes / 0; fishing
  rods 7 / 0; SP scrolls 3 / 0.
- **Recipe canonical comparison**: 782/782 rows match on every non-fee field
  (type, name, recipeId, scroll id, level, materials, product, mpCost, success
  rate; all catalysts empty). Duplicate scroll 5008 -> 138/436 is identical
  except recipeId in both public and four-build data (first-match keeps 138).
- **NPC fee reconciliation**: public CSV carries `[scroll(1)],[57(5400000)]` for
  all 782 rows. Four-build canonical has 325 two-entry rows (`[scroll(1)],[57(adena)]`,
  adena 0..1,226,000, 134 distinct, none equal to 5,400,000) and 457 empty rows;
  the 101 missing-scroll rows all belong to the empty set; the 326 distinct
  canonical fee item ids all resolve locally. NPC fee is parsed/audited but
  unused by craft runtime; public-vs-canonical divergence is recorded.
- **Canonical local closure**: public-CSV recipe references 7,779 / 634 missing
  / 179 ids / 133 recipes; canonical four-build references 6,865 / 533 missing /
  179 ids / 133 recipes (101 scroll + 374 material + 58 product; 0 NPC-fee).
- **Recipe-source catalog** (`data/Recipes/c4_high_grade_recipe_quests.json`):
  11 source quests (358, 372, 375, 376, 377, 617, 619, 620, 621, 622, 623);
  7 contracts Q1007-Q1013 from sources 358, 372, 375, 617, 619, 376, 377;
  125 selfIds = 123 referenced + 2 requires (5887, 5892); 123 referenced ids /
  62 missing local; contracts 113 ids / 56 missing local; all 123 resolve in
  full C4; Q1007-Q1013 are not registered in the native quest runtime (Goal v15 one-pass clean-core runtime-equivalence obligation).
- **Numeric/display-name audit**: canonical deviations are price 11 (990-1000:
  local Other.Quest projection 0/0 vs canonical raw armor, weight 60, price 37,
  matching public C4) and weight 18 (990-1000 0 vs 60; 7554-7558 30 vs 0; 6316
  10 vs canonical 30 / public 10; 3031 5 vs canonical 10 / public 5). Local vs
  public differs on 562 prices and 19 weights; public vs canonical weight
  diverges on 17 ids; 326 normalized display-name differences are recorded.
- **Shop list 71 / NPC 7420**: embedded list 71 equals list 72 entry-for-entry
  (39 entries); list 72 is referenced by 6 NPCs; list 71 is the only unreferenced
  list (lists 80/83 are fallback-only). Public C4 maps shop 71 to NPC 7420
  (25 items) while the local embedded table has no NPC 7420 mapping; local
  `npcs.json` has NPC 7420 merchant template and no other local NPC data file
  references it. Recorded divergence; no local binding is invented.
- **Data parts of adjacent issues**: fishing rods 6529-6534, 7560 (7 missing
  local); SP scroll items 5593-5595 (3 missing local; note item 2167 is not the
  SP scroll); DDE 18 recipes 7117-7134 (all present local); Grand Boss overlay
  12 NPCs / 3 items / 3 epicDrops / 39 skill rows; Seven Signs 429 candidate item
  ids, 23 missing local (all in full C4); rewards 11 overall>100 valid; local
  item bounds clean (max price 48,800,000 / 6365, max mass 10,980 / 60).

## Baseline policy

`d2-baseline.json` pins local snapshot invariants plus `referenceFiles` and
`fullC4Reference` (snapshot hashes, census and closure against full C4); the gate
fails on any drift. `d2-reconciliation-baseline.json` pins the complete D2-11
reconciliation snapshot. Reference closure is complete; the local snapshot
reconciliation list (1,762 missing items, 5 duplicate ids, 222 stackable
deviations, 11 price and 18 weight deviations, list 71 / NPC 7420 and recipe
NPC fee policy) is a Goal v15 one-pass clean-core data-import/runtime-equivalence obligation, not a
reference gap. Removing or fixing a local item fails the audits until baselines
and vectors are refreshed explicitly.

Expected values come only from repository data, the public-safe full C4 snapshots
and the pre-cutover JS load/lookup semantics; no expected value is produced by
calling Rust. The local audit reads the loader source for item/reward load order,
reward file manifest and inline late-town NPC ids and hashes those sources with
all 65 top-level `data/Npcs` JSON files in `sourceFiles`; the full snapshot
hashes are pinned in `referenceFiles`.

## Commands (project Node v22.23.0)

```bash
# Local-snapshot baseline gate (exits 0 match, 1 drift, 2 read/setup error).
node verification/c4/data-audit/check_item_inventory_integrity.mjs --check
# Full C4 reference reconciliation gate.
node verification/c4/data-audit/check_d2_reconciliation.mjs --check
# JSON snapshots or refreshed baselines to stdout (never writes files).
node verification/c4/data-audit/check_item_inventory_integrity.mjs --json
node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline
node verification/c4/data-audit/check_d2_reconciliation.mjs --json
node verification/c4/data-audit/check_d2_reconciliation.mjs --emit-baseline
```

The gates run in the `c4-spec` job of `.github/workflows/c4-verification.yml`.

## Update workflow after a reviewed data or snapshot change

1. Inspect audit drift. Fix real regressions instead of re-baselining them.
2. Refresh the affected baseline and review the diff:
   `node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline > verification/c4/data-audit/d2-baseline.json`
   `node verification/c4/data-audit/check_d2_reconciliation.mjs --emit-baseline > verification/c4/data-audit/d2-reconciliation-baseline.json`
3. Regenerate vectors with Node v22.23.0:
   `node verification/c4/gen-oracle-vectors.mjs` (or `--skip-registry` when
   another owner syncs `rule-registry.json`; the generator also updates
   `citations.json` vector hashes and `rule-registry.json` `oracleVectorHashes`).
4. Sync `rule-registry.json` data-rule counts/oracleVectorHashes, coverage rows,
   runtime-target data rows and docs, then run:
   `node verification/c4/gen-oracle-vectors.mjs --check`,
   `python3 verification/c4/check-citations.py --check`,
   `python3 verification/c4/check-coverage.py --check`.
5. Update data-rule invariants/vectors only when the reference target changes;
   keep the local import list separate from reference closure.

## Grand Boss overlay public reference extract (D7, issue 328)

`grand-boss-lisvus-reference.json` is a read-only extract of the 12 public
Lisvus C4 NPC rows (`12001-12005`, `12052`, `12054`, `12055`, `12058`, `12169`,
`12171`, `12173`) and their NPC skill bindings, used by `../gen-oracle-vectors.mjs`
to cross-check `data/RaidBoss/c4_grand_bosses.json` for the `npc.grand_boss_overlay`
rule. It is not part of the D2 baseline manifest.

- Public sources: L2J Lisvus commit `fdc7e33af5d69067b41a6ee7cc7c07fe7aa35975`
  (`datapack/sql/npc.sql`, SHA-256 `fa33458e...`; `datapack/sql/npcskills.sql`,
  SHA-256 `5d42d74a...`) and pre-cutover L2Solo `GrandBossRuntime.js` at
  `b7df731ac` (SHA-256 `475b5f8b...`). The SQL hashes match the overlay
  `sourceHashes` and the `lisvus-npc-sql`/`lisvus-npcskills-sql` citations.
- The extract keeps the raw SQL columns used by the audit: name, level, type,
  class, attack range, collision radius/height, base STR/CON/DEX/INT/WIT/MEN,
  hp/mp/hpreg/mpreg, exp/sp, patk/pdef/matk/mdef/atkspd/matkspd, rhand/lhand/armor,
  walkspd/runspd, faction_id/faction_range, isUndead and AI. `npcSkills` holds the
  36 `(npcid, skillid, level)` rows for the 12 ids; `scriptedSkillRows` records
  the 3 extra heal rows (12003/4020, 12003/4024, 12173/4516) cast by
  `GrandBossRuntime.js` and present in the overlay `skillRows`.
- `gen-oracle-vectors.mjs` asserts 420 direct field comparisons with 0 mismatches,
  EXP coefficient x level^2 == Lisvus fullExp, `traits.race == undead` iff
  `isUndead=1`, overlay `revHp` == Lisvus `hpreg` for all 12 rows, and records
  the MEN=80 `revMp` values as the pre-existing C4 MEN scaling (overlay 4.66 /
  3.33 / 4.66 vs raw mpreg 2.14 / 1.53 / 2.14). The vectors live in
  `../oracle-vectors/npc-template-content.json`; the rule and gap notes are in
  `../rule-registry.json` and `../gap-report.md`.

## Scope limits and next steps

- The 1,762 local item absences, 5 duplicate selfIds, 222 stackable deviations,
  11 price and 18 weight deviations, recipe NPC-fee divergence, list 71 and
  NPC 7420 shop divergence are pinned only; no `data/**` file is changed here.
  Local import/loading/DB reconciliation is a Goal v15 one-pass clean-core runtime-equivalence
  obligation under issues 318/359.
- Canonical four-build values are the reference target; public C4 divergences
  (10 dummy stackable items, 17 weight rows, 1,146 prices, 326 display names,
  782 recipe NPC fees) are recorded in the reconciliation baseline.
- Other item relations (starter items, exchange/SA catalogs, PK/player-drop
  eligibility lists) are outside the current D2 audit scope; extend the audit
  when those catalogs are reconciled.
- Recipe/craft runtime semantics (craft level and learning, material plan and
  limits, manufacture stations, Q1007-Q1013 registration) remain Goal v15 one-pass clean-core runtime work
  under `craft.recipe_data`, `quest.recipe_field_contract` and D2 crafting rows.
