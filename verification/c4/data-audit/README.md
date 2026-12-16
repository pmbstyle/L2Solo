# D2 item, recipe, reward and shop data-invariant audit

This directory holds the read-only D2 data-invariant audit for item, recipe,
reward and shop data integrity. It backs the two open-gap rules
`item.data_reference_integrity` and `craft.recipe_data` in
`../rule-registry.json` and the `D2.item-data-invariants` /
`D2.crafting-recipes` rows in `../coverage-matrix.json`, tracked by
[issue 318](https://github.com/TON14/L2Solo/issues/318).

The audit never writes data, vectors or baseline files. It computes the current
data snapshot and compares it with the committed baseline; any difference exits
non-zero so that data fixes, new gaps and data edits are reviewed and
re-baselined explicitly. No missing items or recipe rows are invented and no
data files are modified by this harness.

## Files

| Path | Purpose |
| --- | --- |
| `check_item_inventory_integrity.mjs` | Read-only audit and baseline gate (`--check`, `--json`, `--emit-baseline`, `--help`). Also exports `collectD2Audit` and `parseRecipeCsv`, imported by `../gen-oracle-vectors.mjs`. |
| `d2-baseline.json` | Baseline snapshot: metadata, SHA-256 manifest of the 195 audited source files (74 item catalogs, `recipes.csv`, 51 reward files, quest-NPC rewards, grand-boss overlay, embedded buy-list module, 65 top-level `data/Npcs` JSON files and the loader source) and the expected audit snapshot (counts, known-gap id sets, duplicate details, bounds, shop census, NPC resolution counts). |
| `../oracle-vectors/item-data-invariants.json` | Generated oracle vectors for both rules (16 vectors: catalog/stackable/price-mass, recipe reference closure, rewards, quest rewards and epic drops, shop buy lists, recipe census, lookup collision and six parsed recipe examples). |

## What the audit checks

- **Item catalog** (`data/Items/{Armors,Weapons,Others}/*.json` in native load
  order: base files before `c4_*` overrides, then alphabetical, plus
  `data/RaidBoss/c4_grand_bosses.json` `items[]`): 74 files, 6,089 raw rows ->
  6,084 unique ids; 3 grand-boss items (6660-6662) with no overlap -> 6,087
  full-catalog ids; 5 duplicate selfIds (5550-5554 in `data/Items/Others/others.json`
  and `data/Items/Others/c4_a_grade.json`; same name and stackable flag but
  `template.class2` 5 vs 0, first match wins and both native and pre-cutover
  load order select `others.json`).
- **Explicit stackable flags**: 3,763 `true`, 651 `false`, 1,670 missing across
  19 equipment kinds in unique `data/Items` templates, plus 3 grand-boss items
  missing = 1,673 in the full catalog; 0 invalid flag values. The missing count
  is load-bearing because the hot item path defaults an absent flag to
  non-stackable while other loaders default it to stackable.
- **Price and mass bounds**: 0 bad prices, 0 bad masses (finite number >= 0 on
  every physical row, including shadowed duplicate rows); max price 48,800,000
  (item 6365, `data/Items/Weapons/c4_raid_bosses.json`), max mass 10,980
  (item 60, `data/Items/Armors/armors.json`).
- **Recipe catalog** (`data/Recipes/recipes.csv`): 782 well-formed rows
  (681 dwarven, 101 common), 0 malformed rows, 0 invalid types, 0 bad numeric
  fields, 0 extra-field rows, 0 malformed item lists, 0 empty material or
  NPC-fee lists, 0 invalid levels/MP/product/rate/id values; levels 1..9,
  mpCost 10..900, product counts
  1..650, success rates {25: 1, 60: 139, 70: 15, 100: 627}; 782 unique
  `recipeId` values and 781 unique `recipeItemId` values; one duplicate scroll
  mapping (`recipeItemId` 5008 -> recipes 138 and 436, otherwise identical;
  first-match lookup keeps 138).
- **Recipe -> item reference closure**: every scroll, material, product and
  NPC-fee id must resolve in the full catalog. Current baseline: 133 of 782
  recipes reference 179 distinct missing ids in 634 references (101 recipe
  scrolls, 374 material refs / 108 distinct ids, 58 products, 101 NPC-fee
  refs; the scroll and NPC-fee missing sets are identical). The 179 missing ids
  and 133 affected recipe ids are pinned in the baseline and vectors; external
  presence in secondary C4 tables is not claimed or used as authority here.
- **NPC rewards and spoils** (`data/Npcs/Rewards/*.json`): all 51 files are in
  the loader manifest (`rewards.json` plus 50 zone files; `NPC_REWARD_ZONE_FILES`);
  3,368 rows, 8,178 groups (4,584 reward + 3,594 spoil), 19,764 item references,
  0 missing item references, 0 empty groups, 0 bound/structure violations
  (overall finite >= 0, chance 0..100, non-negative integer min <= max);
  11 groups have overall > 100 (max 200 at NPC 12211) and are valid yield
  semantics, not errors.
- **Quest-NPC rewards and epic drops**: `data/Pets/c4-quest-npcs.json` rewards[]
  has 8 rows, 18 groups (9 spoil), 35 item references and 0 missing references;
  `data/RaidBoss/c4_grand_bosses.json` epicDrops[] has 3 rows (12001/6660,
  12052/6662, 12169/6661, all min 1 max 1 chance 30) with 0 missing item refs.
- **NPC shop buy lists** (`crates/l2-items-core/src/npc_shop_buy_lists_data.rs`,
  parsed as data and never executed): 87 lists, 100 NPC shops, 8 fallback keys,
  3,832 entries, 544 unique item ids, 0 missing item templates, 3,799 explicit
  base prices + 33 fallback prices, 0 bad base prices, max base price 12,000,000
  (list 73, item 5175), 0 bad list indices, 0 empty NPC list refs, 0 duplicate
  or unsorted NPC ids, 0 unsorted fallback keys. 98 NPC shops resolve in the 65
  top-level `data/Npcs` files (all hashed in the source manifest) and the two
  remaining merchants (8256 Leon, 8300 Drumond) resolve through the inline
  late-town NPC table in the hashed `data_loader.rs` source, so 0 shop NPC
  references are unresolved. List 71 is declared but unreferenced (known
  cleanup item).

## Baseline policy

`d2-baseline.json` encodes the current known gaps, so the gate is green while
the baseline stays in sync and fails on any drift: new missing references, new
duplicate ids, changed stackable-flag counts, bound violations, changed shop or
reward census, or any edit to one of the 195 source files in the SHA-256
manifest (including the loader source, all read `data/Npcs` files, item
catalogs, recipes and reward files). Removing a known gap (for example
importing missing items) also fails
until the baseline and vectors are refreshed, so fixes are reviewed rather than
silently absorbed.

Expected values come only from repository data and the pre-cutover JS
load/lookup semantics; no expected value is produced by calling Rust. The audit
reads the loader source for the item/reward load order, the reward file manifest
(`NPC_REWARD_ZONE_FILES`) and the inline late-town NPC ids
(`LATE_TOWN_NPC_SPAWNS`), and hashes that source together with all 65 top-level
`data/Npcs` JSON files in the source manifest; the resolved NPC counts and
inline ids are recorded in the snapshot for transparency.

## Commands (project Node v22.23.0)

```bash
# Baseline gate: exits 0 when the data matches d2-baseline.json, 1 on drift, 2 on read/setup errors.
node verification/c4/data-audit/check_item_inventory_integrity.mjs --check
# Print the computed source manifest and snapshot as JSON without comparing the baseline.
node verification/c4/data-audit/check_item_inventory_integrity.mjs --json
# Print a refreshed baseline document to stdout (the command itself never writes files).
node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline
```

The gate runs in the `c4-spec` job of `.github/workflows/c4-verification.yml`
after the generator and registry/citation checks. It is intentionally not part
of the general JavaScript syntax/lint gate because it audits repository data
and is path-filtered with the C4 verification workflow.

## Update workflow after a reviewed data change

1. Inspect the audit drift report or data diff. Fix real regressions instead of
   re-baselining them.
2. If the change is intentional, refresh the baseline and review the diff:
   `node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline > verification/c4/data-audit/d2-baseline.json`
3. Regenerate vectors and hashes with Node v22.23.0:
   `node verification/c4/gen-oracle-vectors.mjs`. The generator refuses to run
   while the baseline is stale, so baseline and vectors always travel together.
4. Update the data citations in `../citations.json` if the pinned data snapshot
   commit changed, then run the three checkers:
   `node verification/c4/gen-oracle-vectors.mjs --check`,
   `python3 verification/c4/check-citations.py --check`,
   `python3 verification/c4/check-coverage.py --check`.
5. Update `../rule-registry.json`, `../coverage-matrix.json`, `../gap-report.md`
   and `../../COVERAGE.md` when counts, known gaps or next steps change.

## Grand Boss overlay public reference extract (D7, issue 328)

`grand-boss-lisvus-reference.json` is a read-only extract of the 12 public
Lisvus C4 NPC rows (`12001-12005`, `12052`, `12054`, `12055`, `12058`, `12169`,
`12171`, `12173`) and their NPC skill bindings, used by `../gen-oracle-vectors.mjs`
to cross-check `data/RaidBoss/c4_grand_bosses.json` for the `npc.grand_boss_overlay`
rule. It is not part of the D2 `d2-baseline.json` manifest.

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

- The 179 missing recipe item ids / 133 affected recipes, 5 duplicate item ids,
  1,670 (+3) missing explicit stackable flags, duplicate scroll 5008 and
  unreferenced buy list 71 are known gaps pinned only; no data file is changed
  here. Resolve them under issue 318 (import missing templates or prune/mark
  affected recipes; resolve duplicates; add explicit flags) and re-baseline.
- Canonical C4 numeric reconciliation of item price/mass/stackable values, shop
  lists and recipe rows (D2-11) remains open; this harness verifies internal
  invariants, reference closure and the baseline only.
- The buy-list data module provenance generator is still untracked; add
  provenance and regeneration evidence under issue 318.
- Other data relations (starter items, exchange/SA catalogs, PK/player-drop
  eligibility lists) are outside the current rule and audit scope:
  `item.data_reference_integrity` covers recipe, reward, epic-drop and shop
  references only. Extend the rule description and this audit when those
  catalogs are reconciled; D2-6 pet-metadata guards remain a separate follow-up.
- Recipe/craft runtime semantics (craft level and learning, material plan and
  limits, manufacture stations) remain open-gap work under `craft.recipe_data`
  and the D2 crafting row.
