# C4 Progression & Rewards Reference Registry

This directory holds the C4 reference registry for the D1 progression/rewards slice, the D2a economy/inventory/drop foundation and the D3a Strong Type NPC combat max HP slice, a public citation map, machine-checkable oracle vectors, a deterministic generator, a citation/confidentiality checker, a D1-D8 coverage matrix with its schema/status checker and a gap report against the current Rust implementation. The D1 slice adds quest Adena scaling, progression cap/award/level-resolution and over-cap rules, rate-profile and preset-normalization rules, karma/PvP pure rules and the servitor EXP penalty. The D2a slice adds the D2-2 normal-drop Deep Blue attacker-level fix for ordinary NPCs, Deep Blue/spoil/roll vectors, proven Adena/stack/warehouse/NPC-sale rules, inventory capacity vectors and C4Spec/Drops proofs for the deterministic Deep Blue and spoil-rounding parts; Grand Boss drop context (issue 336) and DoT attacker-level recording (issue 293) remain tracked gaps. The D3a slice fixes Strong Type NPC combat max HP at hot spawn/respawn, overhit and cold bot spots, adds the 588-NPC data audit and formula vectors, and adds C4Spec/Npc round-half-up/max(1) proofs; f64/RNG/runtime pipeline edges are pinned by vectors rather than proved. The M2-2 slice adds death-context derivation and PK-drop exemptions (#295): it extends `DeathPenaltyContext` with an explicit custom no-penalty reason (C4Spec/DeathPenalty proofs), adds the pure `derive_death_penalty_context` helper and `death-context-derivation.json`, wires summon-owner killer resolution, active-siege participant flags, outgoing clan-war quartering (SimClan bot-sim declarations; player clan-war requests are rejected) and Lucky at the death call site, skips PK drops for active-siege deaths, adds C4 either-direction clan-war/PvP-zone guard criteria and registers `death.penalty_context_derivation` and `death.karma_item_drop` with `pk-item-drop.json`; arena/duel, PvP-zone, event, festival, killer-siege-NPC and explicit no-penalty runtime callers remain unwired (G-03 partial, issue 295). The D2 data-audit slice adds the read-only item/recipe/reward/shop invariant baseline (`data-audit/check_item_inventory_integrity.mjs`, `data-audit/d2-baseline.json`), pins the D2-3 gaps (133 of 782 recipes reference 179 missing item ids, 5 duplicate item ids, 1,670 + 3 missing explicit stackable flags, 11 reward groups overall > 100, zero bad prices/masses and zero missing reward/shop item references) and registers `item.data_reference_integrity` and `craft.recipe_data` as open-gap rules with issue 318.

Analysis baseline snapshot: develop commit `60eedfdf1` (after PR #438) with the pre-cutover JS reference commit `b7df731ac2c00d773611f4e354ed4615398aa414`; the D1 and D2a slices are rebased onto that develop and record the PR #434 resolutions and D2a changes in the gap report/registry. The D3a slice (`feat/c4-npc-strong-type-hp`) is stacked on the D2a branch and records the #316 fix there. The M2-2 slice (`feat/c4-death-context`) is stacked on D3a and records the #295 death-context/PK-drop work and its remaining unwired flags. Reference data is pinned to public commits; the registry/vector workflow does not modify runtime code itself. The D2 data-audit slice (`feat/c4-d2-data-audit`) is rebased onto develop `dec73b0afa51eea8c43d5b890c39ec8a14f621fb` and pins the audited data snapshot (data citations at `669313fbd366a414fcf8b9cff51e94639d66c9f0`) with a SHA-256 manifest in `data-audit/d2-baseline.json`; the registry/vector/audit workflow does not modify data or runtime code itself.

## Authority order

1. Public C4 client data rendered at `https://l2hub.info/c4/...`.
2. Public C4 reference emulators at pinned commits: L2J Lisvus `fdc7e33af5d69067b41a6ee7cc7c07fe7aa35975` and L2J Mobius C4 `0da629c65fb3a7cf01487c176fcfedccb6255305`.
3. NodeL2 at commit `17b88fa8a5fc0e50ef5f8801976b42499abcd28c` only as the lineage reference for the `level^2 * mod` acquired-EXP formula.
4. L2Solo pre-cutover JS at commit `b7df731ac2c00d773611f4e354ed4615398aa414` as the parity reference for L2Solo.

Reference emulator disagreements are recorded rather than silently merged; the C4/Lisvus rule wins where a public emulator diverges from the canonical C4 rule set. See `gap-report.md` and the `knownDivergences` fields in `rule-registry.json`.

## File layout

| Path | Purpose |
| --- | --- |
| `rule-registry.json` | One entry per rule id (schema 2): description, formula, public sources, L2Solo JS reference, Rust pure-core and runtime locations, oracle vector files, Lean spec/refinement status and evidence, classification, known divergences, vector hashes and the schema-2 coverage fields (`domain`, `inScope`, `semanticOwner`, `c4Authority`, `model`, `rustImpl`, `jsRef`, `dataAudit`, `leanSpecModule`, `leanStatus`, `refinementStatus`, `refinementModule`, `refinementTheorems`, `gapStatus`, `gapNotes`, `owner`, `issue`). |
| `citations.json` | Public-only citation entries (https URLs, public commits, repository paths, symbols, SHA-256 content anchors) plus `oracleVectorFiles` hash metadata. |
| `coverage-matrix.json` | Machine-readable D1-D8 coverage matrix: domain area inventory, one row per registry rule plus planned/open-gap areas, data-verified process controls and out-of-scope boundaries, owners, authorities, citations/vectors/Lean/data fields, plans and issues. |
| `coverage-matrix.md` | Generated human-readable view of `coverage-matrix.json` (domain summaries, inventories, row tables and details). Never hand-edit; regenerate with `check-coverage.py --write`. |
| `oracle-vectors/*.json` | Generated machine-checkable vectors: inputs, expected outputs, arithmetic type and provenance. Never hand-edit; regenerate from the generator. |
| `gen-oracle-vectors.mjs` | Deterministic generator and self-check mode (`--check`). Uses independent reference formulas and cross-checks selected families against the real pre-cutover JS modules when git history is available (D2: drops/spoil, inventory capacity and shop sell; Adena/stack and warehouse are `reference_formula` only). For the D2 data audit it also cross-checks the generated audit vectors and source manifest against `data-audit/d2-baseline.json` and refuses to run while that baseline is stale. |
| `data-audit/` | Read-only D2 item/recipe/reward/shop data-invariant audit: `check_item_inventory_integrity.mjs` (`--check`, `--json`, `--emit-baseline`), `d2-baseline.json` (SHA-256 manifest of 195 source files, including the loader source and all read `data/Npcs` files, plus expected counts, known-gap id sets, duplicate details, bounds, shop census and NPC resolution counts) and `README.md` (scope, baseline policy, update workflow, next steps). |
| `check-citations.py` | Validator (`--check`) for JSON parsing, citation id closure, vector hashes recorded in both `citations.json` and `rule-registry.json`, vector/registry consistency and forbidden-token hygiene across this directory. |
| `check-coverage.py` | Validator (`--check`, default) and Markdown generator (`--write`) for the coverage matrix: JSON/MD sync, 0 unmapped rows, allowed classifications, D1-D8 domain/area coverage, registry/citation/vector/Lean/data closure, per-rule oracle-vector membership, declaration-aware Lean theorem evidence, status consistency and forbidden-token hygiene (run before any `--write`). |
| `README.md` | This document: authority order, update protocol, commands and f64 policy. |
| `gap-report.md` | Systematic comparison of C4/public references and pre-cutover JS against current Rust pure cores and runtime call sites, with severity and classification. |

`lean-assets.md` in this directory belongs to the separate Lean inventory audit and is not edited by this workflow, but it is included in the forbidden-token scan because it lives under `verification/c4/`.

## Oracle vector format

Every `oracle-vectors/*.json` file has `schemaVersion`, `rules`, `provenance`, optional fixtures (for example `deathTables`) and a `vectors` array. Each vector carries:

- `id`: unique within the file.
- `ruleId`: a rule id present in `rule-registry.json`.
- `arithmetic`: `f64`, `integer`, `f64+integer`, `boolean+integer`, etc.
- `inputs` and `expected`: pure data; no expected value is produced by calling Rust.
- `provenance`: method and citation ids.

Some vectors also carry `currentL2SoloBehavior` or `notes` where the current implementation is known to diverge from the canonical reference result. Those fields are annotations for the gap report; expected values always encode the canonical reference outcome.

Vector files cover:

- `exp-acquired.json`: `level^2 * coefficient` plus Strong Type reward scaling.
- `exp-level-gap.json`: level-gap boundaries (gap 5/6 and negative gaps).
- `exp-overhit.json`: overhit ratio cap, rounding ties and eligibility rounds-to-zero.
- `exp-party.json`: bonus table, cutoff cases and squared-level shares.
- `exp-kill-pipeline.json`: gap -> overhit -> shares -> per-member rates/expMul rounding and SystemMessage 361 eligibility.
- `death-exp-loss.json`: brackets, quartering, max-level interval handling and rounding ties.
- `death-no-penalty.json`: Lucky 194 and no-penalty context priorities (including custom explicit reasons, empty/ignored reasons and context combinations), plus clan-war/festival quartering.
- `death-context-derivation.json`: Die.js context derivation (source kinds incl. summon-owner/NPC/siege-guard, active siege, outgoing/incoming clan war, arena/duel, event/festival/PvP-zone, explicit flags, explicit no-penalty/custom reason), expected reason/EXP and the PK-drop skip bit; cross-checked against real `Die.js` and `DeathExperience.js`.
- `pk-item-drop.json`: karma PK item-drop enablement, configured drop chance and fallbacks, item chance classes, eligibility exclusions, RNG draw order/10-item limit and death-context exemptions (siege/arena, PvP-zone playable killer, either-direction clan war where the killer clan or victim clan has an active declaration); cross-checked against real `PkDropPolicy.js` and `Die.js` (PkDeathDrop is stubbed in the replay to record whether Die.js invokes it).
- `quest-reward-scaling.json`: preset/rate/expMul scaling, rounding ties and representative Q-table EXP/SP reward rows.
- `quest-adena-scaling.json`: quest Adena (item 57) rate `preset * numberOr(questAdenaRate ?? questRewardRate, 1)`, `floor(authoredAdena * rate)`, Q303/Q257 authored rows, override/fallback, floor ties, unscaled Adena takes, blank-rate JS/native annotation and the raw stage-gives exception (Q370 3600 unscaled).
- `progression-cap.json`: level cap/content-cap validation, maximum allowed EXP, award clamp/acceptance accounting, level resolution and over-cap policy (reference vs native `currentL2SoloBehavior`).
- `rates-profile.json`: full `ProgressionRates` profile composition (preset x per-path rates, sp/spoil/quest fallbacks, independent epicDrop, invalid-value fallbacks, JS-only `L2NODE_PROGRESSION_RATE` env override annotated with current native behaviour) and preset normalization including G-07 current native behaviour.
- `karma-exp-wash.json`: EXP-driven karma wash/lost/cap, negative EXP, overflow annotation and death-loss PvP-zone suppression (EXP-gain path unaffected).
- `pvp-kill-tally.json`: PvP/PK outcome matrix, flags, tally transitions, PK-kill karma (including caps/negative inputs), arena/siege suppression scenarios and the 15 s L2Solo flag constant vs Lisvus defaults.
- `servitor-exp-penalty.json`: all mapped servitor summon EXP penalty skill ids, boundary/unknown/fractional inputs, verified against pinned Lisvus skill XML expPenalty rows.
- `drops-deep-blue.json`: Deep Blue gap 8/9/10/18/19/20+ matrix, penalty/`/3` multiplier/0.0001% floor, multi-attacker highest-level selection, negative/missing/zero levels and Adena normalization at x1/x10/rate2/drop0; cross-checked against real `ProgressionRates.js`.
- `drops-roll.json`: group-rate precedence (epic/Adena/spoil/drop), chance clamp and RNG hit ties, weighted item selection (100 cap, zero filter, tie boundary, duplicates) and amount repeats (guaranteed/remainder, min==max draw skip, max(1, amount)); cross-checked against real `ProgressionRates.js`.
- `spoil.json`: independent spoil rows, 4-decimal round-half-up ties, 0.0001% floor, guaranteed/remainder splits, min/max clamps, Deep Blue and Adena normalization, and RNG draw counts; cross-checked against real `spoilItemPlan`/`rollSpoilGroup`.
- `economy-adena-stack.json`: Adena transfer conservation/caps and stack split/merge boundaries from the pre-cutover JS/verified-core rules.
- `warehouse.json`: per-line 30-Adena deposit fee boundaries, deposit/withdraw state transitions, caps and deposit-then-withdraw conservation.
- `inventory-capacity.json`: 80/100 base plus 6 per Expand Inventory level (clamp 0..8), races 0..7 and MAX_CAPACITY 148; cross-checked against real `InventoryLimits.js`.
- `shop-sell.json`: NPC liquidation price (0 for non-positive, else max(1, floor(base/2))) and `canSell` eligibility (Adena, beginner shots, castle regalia, quest kind, class2 3, pet-locked, equipped); cross-checked against real `NpcSellRules.js`.
- `resurrect-restore.json`: WIT 1..99 x base powers 0,30,40,50,60,70,100 from the Lisvus formula and exact rational arithmetic.
- `exp-table-comparison.json`: experience thresholds 1..78 against L2J Lisvus and L2J Mobius C4.
- `npc-coefficient-comparison.json`: NPC coefficient vs stored full-EXP data and Strong Type multipliers (for example Blade Stakato 794, Water Giant 798, Gremlin 5198 and 1).
- `npc-strong-type-hp.json`: Strong Type NPC combat max HP `max(1, Math.round(baseMaxHp * maxHpMul + 0))`: a full audit of all 588 Strong Type NPC rows (584 catalog + 4 quest NPCs; 7 maxHpMul skills and multiplier distribution; 0 permanent `maxHpAdd` bindings, audited from raw NPC bindings plus the raw skill-rule table; per-NPC base/multiplier/effective HP) plus 14 data examples (794/798/5165-5167/784/783/919/920/921/5189/5198 control/377/1657) and 6 formula boundaries (half-point ties, min-1 clamp, max scaled value, 1.0x control).
- `item-data-invariants.json`: D2 data-audit baseline for `item.data_reference_integrity` and `craft.recipe_data`: catalog census and duplicate selfIds (5550-5554), explicit stackable flag census (3,763 true / 651 false / 1,670 missing + 3 grand-boss), price/mass bounds, recipe reference closure (782 recipes, 133 affected, 179 distinct missing ids in 634 references), reward/spoil closure and bounds (3,368 rows, 8,178 groups, 11 overall > 100), quest rewards and epic drops, shop buy-list closure (87 lists, 100 NPCs, 8 fallback keys, 3,832 entries, 0 missing templates), recipe census, scroll-5008 lookup collision and six parsed recipe examples; all expected values come from repository data and pre-cutover JS semantics, never from Rust execution.

## Coverage matrix and registry schema 2

`coverage-matrix.json` and its generated companion `coverage-matrix.md` are the completeness artifact for the C4 reference model. They cover all eight domains from the goal domain definitions:

- **D1** progression and rewards; **D2** economy/inventory/trade/items; **D3** combat/stats/skills/effects/enchant; **D4** world/actor rules; **D5** PvP/karma/PK and party/raid; **D6** social/events; **D7** quests/NPC/content rules; **D8** data and cross-cutting concerns.
- Each domain lists its `areas` (the goal area inventory); every area must be covered by at least one row. Out-of-scope implementation/platform boundaries are recorded as rows with `inScope: false`, an `outOfScopeReason`, and membership in the top-level `outOfScope` row-id list.
- A row is one of four kinds: (1) a registry rule (`ruleId` non-null, exactly one row per rule in `rule-registry.json`); (2) a planned/open-gap C4 rule area (`ruleId: null`, classification `open-gap`); (3) a data-verified process control (`ruleId: null`, classification `data-verified`, currently citation hygiene and coverage metrics); or (4) an out-of-scope boundary (`ruleId: null`, `inScope: false`, classification `out-of-scope`). Every row has an `owner`, `semanticOwner`, `c4Authority`, `publicCitations` (or an explicit `citationRationale`), Lean/refinement evidence fields, `oracleVectors` (or `vectorRationale`), `rustImpl`, `jsRef`, `dataAudit`, `gapStatus` and `issue` (nullable); open-gap rows also carry a concrete `plan`.
- The current matrix has 103 rows: 43 registry rules (30 `tested-only`, 11 `proven`, 2 `open-gap` data baselines), 51 planned/residual `open-gap` areas plus the 2 open-gap rule rows = 53 `open-gap` rows (all carry a concrete plan; 30 cite known issues, for example issues 317, 318, 319, 320, 321, 322, 295, 287, 288, 296, 297, 293 and 292), 2 `data-verified` process-control rows (citation hygiene and coverage metrics), and 7 `out-of-scope` boundaries.
- Allowed `classification` statuses: `proven`, `refined`, `tested-only`, `modeled-invariant`, `data-verified`, `out-of-scope`, `open-gap`. Status consistency enforced by the checker: `proven`/`refined` require a Lean module and non-empty theorem evidence that resolves to a real `theorem`/`lemma` declaration outside Lean comments and string literals, with the full dotted name matching the declaration namespace and the claimed module crate/root; proof modules under a `Proofs` segment (for example `C4Spec/Proofs/*.lean`, `C4Lean/Proofs.lean`, `ProgressionLean/Proofs.lean`) resolve through the namespace path, and `C4Refinement/*.lean` matches directly. `refined` also requires a proven refinement module and theorems; `tested-only` requires oracle vectors or a documented `vectorRationale`; `modeled-invariant` requires a Lean module and model/theorem evidence; `data-verified` requires a data audit plus oracle vectors or `dataEvidence`; `open-gap` requires a plan or issue; `out-of-scope` requires `inScope: false` and a reason.
- `rule-registry.json` schema 2 is additive over schema 1: existing fields, vector file contents and `oracleVectorHashes` are unchanged. Each rule adds `domain`, `inScope`, `semanticOwner`, `c4Authority`, `model`, `rustImpl`, `jsRef`, `dataAudit`, `leanSpecModule`, `leanStatus`, `refinementStatus`, `refinementModule`, `refinementTheorems`, `gapStatus`, `gapNotes`, `owner` and `issue`; the top level adds `coverageMatrix` and `schemaNotes`. Per-rule `oracleVectors` lists were trimmed so every listed file contains vectors for that rule (no vector values or hashes changed). A narrow `outOfScopeReason` and `plan` may be added on future registry rules that are out-of-scope or open-gap.

`check-coverage.py` validates:

1. Coverage matrix JSON parsing, root fields, status vocabulary/definitions, the exact D1-D8 domain list, unique domain areas, non-empty area coverage, and the top-level `outOfScope` list matching the `inScope: false` rows.
2. 0 unmapped rows: every row has a valid domain/area, concrete owner/semanticOwner/c4Authority and an allowed classification; every domain area has at least one row.
3. Registry/matrix closure: every `ruleId` exists in `rule-registry.json`, every registry rule appears in exactly one matrix row, existing-rule rows match the registry fields, citation ids, vectors, Lean/refinement evidence, owner, issue and gap status, and every file listed in a rule oracleVectors list contains at least one vector for that ruleId.
4. Citation, oracle vector, Lean and data closure: citation ids resolve in `citations.json`; vector files exist on disk and are recorded in `citations.json`; Lean/refinement modules exist under `crates/`; theorem evidence is parsed from comment/string-stripped Lean sources with namespace/section tracking, and each full dotted theorem name must resolve to a `theorem`/`lemma` declaration inside the claimed crate whose namespace matches the claimed module path (with an optional `Proofs` segment, e.g. `C4Spec/Party.lean` resolves `C4Spec.Proofs.Party.*` in `C4Spec/Proofs/Party.lean`); `dataEvidence` files exist.
5. Status consistency rules listed above, plus `leanStatus`/`refinementStatus` vocabulary and evidence checks.
6. JSON/Markdown sync: `coverage-matrix.md` must equal the generator output; drift reports missing/extra row ids and tells you to run `--write`.
7. Forbidden-token hygiene for `coverage-matrix.json` and `coverage-matrix.md`, reusing the pattern list from `check-citations.py`; `--write` runs this scan on the input JSON and generated Markdown before touching the file.

Regenerate the Markdown companion after editing the JSON (never hand-edit the MD):

```bash
python3 verification/c4/check-coverage.py --write
python3 verification/c4/check-coverage.py --check
```

`--write` only rewrites `coverage-matrix.md`; it refuses to write while validation or forbidden-token errors exist, so a failing forbidden scan leaves the existing Markdown untouched.

## Commands

Run from the repository root. Committed vectors are pinned to the project runtime Node v22.23.0 (the launcher runtime used by `l2dev.sh`); regenerate with that runtime. Other Node majors (for example v24.18.0) can change the last floating bits of `Math.pow` in regenerated output, so `--check` compares generated and on-disk JSON semantically instead of requiring byte-identical text: it parses both documents, requires identical structure, ids, rules, provenance, strings, booleans and integer-valued numeric fields exactly, and allows only a 1e-9 relative tolerance for non-integer numeric fields. Committed file SHA-256 hashes are always verified against both `citations.json` and `rule-registry.json`. `--check` passes on both Node v22.23.0 and v24.18.0.

Regenerate vectors and update both hash registries (default behavior, equivalent to passing `--write`; use Node v22.23.0):

```bash
node verification/c4/gen-oracle-vectors.mjs
node verification/c4/gen-oracle-vectors.mjs --write
```

`--write` may be passed explicitly; it is the same as the default write mode and cannot be combined with `--check`.

Self-check without writing (fails on substantive semantic drift or committed-file hash mismatch):

```bash
node verification/c4/gen-oracle-vectors.mjs --check
python3 verification/c4/check-citations.py --check
python3 verification/c4/check-coverage.py --check
node verification/c4/data-audit/check_item_inventory_integrity.mjs --check
```

`check-citations.py` also runs without `--check`; the flag simply states the read-only intent explicitly. On failure it prints every actionable error (file, record and reason) and exits non-zero. `check-coverage.py` behaves the same way; its `--write` mode regenerates `coverage-matrix.md` from `coverage-matrix.json` and then validates, refusing to write while validation errors exist.

`check-citations.py --check` validates:

1. `citations.json` and `rule-registry.json` parse as JSON and have the required root structures.
2. Every `citationId`/`citationIds` referenced by the registry, vector provenance or nested divergence citations exists in `citations.json`, and every citation URL is public https.
3. Every rule id referenced by vectors exists in `rule-registry.json`, every vector has id/ruleId/arithmetic/inputs/expected/provenance, and ids are unique per file.
4. Every oracle vector file on disk is recorded in `citations.json` and `rule-registry.json`, with matching SHA-256, rules and citation-id metadata; stale or missing files fail.
5. No forbidden private tokens, local absolute paths, private client-build tokens, private archive names or private script filenames appear anywhere under `verification/c4/` (the checker builds its own patterns from fragments so its source does not self-trigger).

The generator cross-checks its internal formulas against the real pre-cutover JS modules (`MobExperience.js`, `PartyRewardMath.js`, `OverhitReward.js`, `DeathExperience.js`, `ProgressionCap.js`, `ProgressionRates.js`, `Karma.js`, `PvpRules.js`, and for M2-2 `Die.js` and `PkDropPolicy.js`, with `PkDeathDrop` stubbed in the Die.js replay to record whether the drop is invoked) loaded from git when commit `b7df731ac2c00d773611f4e354ed4615398aa414` is available; for D2 it also replays the real `ProgressionRates.js` drop/spoil/Deep Blue functions, `InventoryLimits.js` capacity and `NpcSellRules.js` (with stubbed C4RulesNative price and sell-eligibility helpers). If the commit is unavailable in a shallow checkout it warns and still generates from the embedded independent reference formulas; expected values are never computed by calling Rust. For karma, the Karma.js replay covers `karmaWashForExperience`/`karmaLostForExperience` only; the death-loss PvP-zone suppression is a reference-formula transcription of the unexported `DeathExperience.karmaLost` path and is not directly replayed.

## f64 policy (tested-only)

- Formal proofs cover integer or exact-rational models only. The existing `l2-c4-rules-lean` proofs cover the death bracket/basis-point function, the integer death-loss rounding function, the servitor EXP penalty table and `npc_buy_price_spec` (`C4Lean.Proofs.death_exp_loss_bps_spec`, `C4Lean.Proofs.death_exp_loss_spec`, `C4Lean.Proofs.servitor_exp_penalty_spec`, `C4Lean.Proofs.npc_buy_price_spec`); the `l2-economy-lean` proofs cover `transfer_adena_spec`, `split_stack_spec`, `merge_stacks_spec`, `warehouse_deposit_fee_spec`, `warehouse_deposit_spec`, `warehouse_withdraw_spec` and `deposit_then_withdraw_spec`. Rules backed by those theorems are marked `proven`. The clean-room C4Spec crate (`crates/l2-c4-spec-lean`, root `C4Spec.lean`, 351 theorem audits in `C4Spec/CheckAxioms.lean`) proves the rational/integer models for `C4Spec/Progression.lean`, `C4Spec/Rewards.lean`, `C4Spec/Party.lean`, `C4Spec/DeathPenalty.lean`, `C4Spec/Resurrect.lean`, `C4Spec/Quest.lean`, `C4Spec/Karma.lean`, `C4Spec/Pvp.lean`, `C4Spec/Drops.lean` (Deep Blue gap/penalty/Adena normalization and spoil 4-decimal round-half-up/guaranteed/remainder) and `C4Spec/Npc.lean` (Strong Type max HP round-half-up and max(1) clamp); `C4Spec/DeathPenalty.lean` also models the custom explicit no-penalty reason fallback; the C4Spec and refinement Lean crates are build/audit clean with only standard axioms and no `sorry`/`admit`. `crates/l2-c4-refinement-lean` (`C4Refinement/Progression.lean`, `C4Refinement/DeathPenalty.lean`, 9 theorem audits in `C4Refinement/CheckAxioms.lean`) refines the extracted Rust progression and death-penalty functions to C4Spec. Rewards, Party, Resurrect, Quest, Karma, Pvp, Drops and Npc have no generated Aeneas implementation and are documented as oracle-tested scope for runtime behavior. Runtime f64 and RNG classes remain `tested-only` in the registry's `classification` field even where the clean-room spec is proven.
- Every rule whose runtime path uses f64 (`calc_acquired_exp`, level-gap `powf`, overhit ratio/rounding, party weights/cutoff, per-member rate/expMul scaling, quest scaling, resurrection WIT scaling, `death_level_interval` selection, drop/spoil rates, Deep Blue level arithmetic and RNG draws) is classified `tested-only`. The oracle vectors pin expected values and rounding ties; they do not constitute a bit-level floating-point proof.
- Non-finite input handling and JS runtime-version last-digit differences are tested-only edge behavior. Vectors use exact expected values from the pinned reference runtime; consumers should compare with a small relative tolerance for f64 fields or use the same Node runtime.
- Oracle vectors must never be generated by invoking Rust. Expected values come from the reference formulas, reference data or the pinned pre-cutover JS modules.

## Update protocol

1. Add or change a rule first in `rule-registry.json` (description, formula, authority, public sources with commit/file/symbol, Rust pure-core and runtime locations, Lean module/status and refinement evidence, classification, known divergences, and the schema-2 coverage fields: `domain`, `inScope`, `semanticOwner`, `c4Authority`, `model`, `rustImpl`, `jsRef`, `dataAudit`, `leanSpecModule`, `leanStatus`, `refinementStatus`, `refinementModule`, `refinementTheorems`, `gapStatus`, `gapNotes`, `owner`, `issue`).
2. Add public citations to `citations.json` using https URLs, pinned public commits, repository-relative paths, symbols and a SHA-256 content anchor where a file exists.
3. Change `gen-oracle-vectors.mjs` (not the generated JSON) to add or update vectors and provenance; keep expectations independent of Rust.
4. Run the generator with the project Node v22.23.0 to rewrite `oracle-vectors/*.json` and update `oracleVectorFiles`/`oracleVectorHashes` in both metadata files. For D2 data changes, refresh `data-audit/d2-baseline.json` first with `node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline > verification/c4/data-audit/d2-baseline.json` (after reviewing the drift report); the generator cross-checks the baseline and refuses to run while it is stale.
5. Update `coverage-matrix.json` when a rule is added or changed, or when a planned area status, plan, owner or issue changes: keep every domain area covered by at least one row, add one row per registry rule, and keep `outOfScope` in sync with `inScope: false` rows. Never mark an area `proven` or `tested-only` without the required Lean theorem or oracle-vector evidence; not-yet-modelled areas stay `open-gap` with a concrete plan and, where known, an issue.
6. Run `python3 verification/c4/check-coverage.py --write` to regenerate `coverage-matrix.md`, then run `python3 verification/c4/check-coverage.py --check`, `node verification/c4/gen-oracle-vectors.mjs --check`, `python3 verification/c4/check-citations.py --check` and `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check`; all must pass. The D2 data-audit baseline is a reviewed `open-gap` snapshot: never re-baseline a real regression, and never edit data files from the audit workflow.
7. Update `gap-report.md` when an implementation discrepancy or reference divergence changes, and keep severity, evidence and classification in sync with the registry and matrix.
8. Never put private paths, private archive names, private client-build tokens or private script filenames into this directory. Do not edit `crates/**`, Rust code or verify scripts from this workflow; workflow changes are limited to invoking these checkers.

## Citation and confidentiality hygiene

Tracked files in this directory must contain only public URLs, public commits and public symbol names. The checker rejects local absolute paths, private archive path tokens, private client-build tokens, private client edition tokens, private archive/prefix names and private script filenames. When adding a citation, verify the public URL and recompute the SHA-256 anchor of the pinned file blob. The coverage matrix JSON and generated Markdown are scanned with the same pattern list by `check-coverage.py` and by `check-citations.py`.
