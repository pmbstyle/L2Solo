# C4 Progression & Rewards Reference Registry

This directory holds the C4 progression and rewards reference registry, public citation map, machine-checkable oracle vectors, a deterministic generator, a citation/confidentiality checker, a D1-D8 coverage matrix with its schema/status checker and a gap report against the current Rust implementation. The D1 slice on top of the initial batch adds quest Adena scaling, progression cap/award/level-resolution and over-cap rules, rate-profile and preset-normalization rules, karma/PvP pure rules and the servitor EXP penalty, with matching C4Spec proofs and vectors.

Analysis baseline snapshot: worktree commit `50cf7912b2b93a9241e8b401ac3edeca1c50ea20` with the pre-cutover JS reference commit `b7df731ac2c00d773611f4e354ed4615398aa414`; the branch is rebased onto upstream develop after PRs #433/#434 and records the PR #434 resolutions in the gap report/registry. Reference data is pinned to public commits; nothing in this directory modifies Rust runtime code.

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
| `gen-oracle-vectors.mjs` | Deterministic generator and self-check mode (`--check`). Uses independent reference formulas and cross-checks against the real pre-cutover JS modules when git history is available. |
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
- `death-no-penalty.json`: Lucky 194 and no-penalty context priorities, plus clan-war/festival quartering.
- `quest-reward-scaling.json`: preset/rate/expMul scaling, rounding ties and representative Q-table EXP/SP reward rows.
- `quest-adena-scaling.json`: quest Adena (item 57) rate `preset * numberOr(questAdenaRate ?? questRewardRate, 1)`, `floor(authoredAdena * rate)`, Q303/Q257 authored rows, override/fallback, floor ties, unscaled Adena takes, blank-rate JS/native annotation and the raw stage-gives exception (Q370 3600 unscaled).
- `progression-cap.json`: level cap/content-cap validation, maximum allowed EXP, award clamp/acceptance accounting, level resolution and over-cap policy (reference vs native `currentL2SoloBehavior`).
- `rates-profile.json`: full `ProgressionRates` profile composition (preset x per-path rates, sp/spoil/quest fallbacks, independent epicDrop, invalid-value fallbacks, JS-only `L2NODE_PROGRESSION_RATE` env override annotated with current native behaviour) and preset normalization including G-07 current native behaviour.
- `karma-exp-wash.json`: EXP-driven karma wash/lost/cap, negative EXP, overflow annotation and death-loss PvP-zone suppression (EXP-gain path unaffected).
- `pvp-kill-tally.json`: PvP/PK outcome matrix, flags, tally transitions, PK-kill karma (including caps/negative inputs), arena/siege suppression scenarios and the 15 s L2Solo flag constant vs Lisvus defaults.
- `servitor-exp-penalty.json`: all mapped servitor summon EXP penalty skill ids, boundary/unknown/fractional inputs, verified against pinned Lisvus skill XML expPenalty rows.
- `resurrect-restore.json`: WIT 1..99 x base powers 0,30,40,50,60,70,100 from the Lisvus formula and exact rational arithmetic.
- `exp-table-comparison.json`: experience thresholds 1..78 against L2J Lisvus and L2J Mobius C4.
- `npc-coefficient-comparison.json`: NPC coefficient vs stored full-EXP data and Strong Type multipliers (for example Blade Stakato 794, Water Giant 798, Gremlin 5198 and 1).

## Coverage matrix and registry schema 2

`coverage-matrix.json` and its generated companion `coverage-matrix.md` are the completeness artifact for the C4 reference model. They cover all eight domains from the goal domain definitions:

- **D1** progression and rewards; **D2** economy/inventory/trade/items; **D3** combat/stats/skills/effects/enchant; **D4** world/actor rules; **D5** PvP/karma/PK and party/raid; **D6** social/events; **D7** quests/NPC/content rules; **D8** data and cross-cutting concerns.
- Each domain lists its `areas` (the goal area inventory); every area must be covered by at least one row. Out-of-scope implementation/platform boundaries are recorded as rows with `inScope: false`, an `outOfScopeReason`, and membership in the top-level `outOfScope` row-id list.
- A row is one of four kinds: (1) a registry rule (`ruleId` non-null, exactly one row per rule in `rule-registry.json`); (2) a planned/open-gap C4 rule area (`ruleId: null`, classification `open-gap`); (3) a data-verified process control (`ruleId: null`, classification `data-verified`, currently citation hygiene and coverage metrics); or (4) an out-of-scope boundary (`ruleId: null`, `inScope: false`, classification `out-of-scope`). Every row has an `owner`, `semanticOwner`, `c4Authority`, `publicCitations` (or an explicit `citationRationale`), Lean/refinement evidence fields, `oracleVectors` (or `vectorRationale`), `rustImpl`, `jsRef`, `dataAudit`, `gapStatus` and `issue` (nullable); open-gap rows also carry a concrete `plan`.
- The current matrix has 89 rows: 26 registry rules (20 `tested-only`, 6 `proven`), 54 `open-gap` planned/residual areas (all carry a concrete plan; 28 also cite known issues, for example issues 295, 316, 287, 288, 296, 297, 293 and 292), 2 `data-verified` process-control rows (citation hygiene and coverage metrics), and 7 `out-of-scope` boundaries.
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
```

`check-citations.py` also runs without `--check`; the flag simply states the read-only intent explicitly. On failure it prints every actionable error (file, record and reason) and exits non-zero. `check-coverage.py` behaves the same way; its `--write` mode regenerates `coverage-matrix.md` from `coverage-matrix.json` and then validates, refusing to write while validation errors exist.

`check-citations.py --check` validates:

1. `citations.json` and `rule-registry.json` parse as JSON and have the required root structures.
2. Every `citationId`/`citationIds` referenced by the registry, vector provenance or nested divergence citations exists in `citations.json`, and every citation URL is public https.
3. Every rule id referenced by vectors exists in `rule-registry.json`, every vector has id/ruleId/arithmetic/inputs/expected/provenance, and ids are unique per file.
4. Every oracle vector file on disk is recorded in `citations.json` and `rule-registry.json`, with matching SHA-256, rules and citation-id metadata; stale or missing files fail.
5. No forbidden private tokens, local absolute paths, private client-build tokens, private archive names or private script filenames appear anywhere under `verification/c4/` (the checker builds its own patterns from fragments so its source does not self-trigger).

The generator cross-checks its internal formulas against the real pre-cutover JS modules (`MobExperience.js`, `PartyRewardMath.js`, `OverhitReward.js`, `DeathExperience.js`, `ProgressionCap.js`, `ProgressionRates.js`, `Karma.js`, `PvpRules.js`) loaded from git when commit `b7df731ac2c00d773611f4e354ed4615398aa414` is available. If the commit is unavailable in a shallow checkout it warns and still generates from the embedded independent reference formulas; expected values are never computed by calling Rust.

## f64 policy (tested-only)

- Formal proofs cover integer or exact-rational models only. The existing `l2-c4-rules-lean` proofs cover the death bracket/basis-point function, the integer death-loss rounding function and the servitor EXP penalty table (`C4Lean.Proofs.death_exp_loss_bps_spec`, `C4Lean.Proofs.death_exp_loss_spec`, `C4Lean.Proofs.servitor_exp_penalty_spec`); these rules are marked `proven`. The clean-room C4Spec crate (`crates/l2-c4-spec-lean`, root `C4Spec.lean`, 266 theorem audits in `C4Spec/CheckAxioms.lean`) proves the rational/integer models for `C4Spec/Progression.lean`, `C4Spec/Rewards.lean`, `C4Spec/Party.lean`, `C4Spec/DeathPenalty.lean`, `C4Spec/Resurrect.lean`, `C4Spec/Quest.lean`, `C4Spec/Karma.lean` and `C4Spec/Pvp.lean`; both Lean crates are build/audit clean with only standard axioms and no `sorry`/`admit`. `crates/l2-c4-refinement-lean` (`C4Refinement/Progression.lean`, `C4Refinement/DeathPenalty.lean`, 9 theorem audits in `C4Refinement/CheckAxioms.lean`) refines the extracted Rust progression and death-penalty functions to C4Spec. Rewards, Party, Resurrect, Quest, Karma and Pvp have no generated Aeneas implementation and are documented as oracle-tested scope for runtime behavior. Runtime f64 classes remain `tested-only` in the registry's `classification` field even where the clean-room spec is proven.
- Every rule whose runtime path uses f64 (`calc_acquired_exp`, level-gap `powf`, overhit ratio/rounding, party weights/cutoff, per-member rate/expMul scaling, quest scaling, resurrection WIT scaling, and `death_level_interval` selection) is classified `tested-only`. The oracle vectors pin expected values and rounding ties; they do not constitute a bit-level floating-point proof.
- Non-finite input handling and JS runtime-version last-digit differences are tested-only edge behavior. Vectors use exact expected values from the pinned reference runtime; consumers should compare with a small relative tolerance for f64 fields or use the same Node runtime.
- Oracle vectors must never be generated by invoking Rust. Expected values come from the reference formulas, reference data or the pinned pre-cutover JS modules.

## Update protocol

1. Add or change a rule first in `rule-registry.json` (description, formula, authority, public sources with commit/file/symbol, Rust pure-core and runtime locations, Lean module/status and refinement evidence, classification, known divergences, and the schema-2 coverage fields: `domain`, `inScope`, `semanticOwner`, `c4Authority`, `model`, `rustImpl`, `jsRef`, `dataAudit`, `leanSpecModule`, `leanStatus`, `refinementStatus`, `refinementModule`, `refinementTheorems`, `gapStatus`, `gapNotes`, `owner`, `issue`).
2. Add public citations to `citations.json` using https URLs, pinned public commits, repository-relative paths, symbols and a SHA-256 content anchor where a file exists.
3. Change `gen-oracle-vectors.mjs` (not the generated JSON) to add or update vectors and provenance; keep expectations independent of Rust.
4. Run the generator with the project Node v22.23.0 to rewrite `oracle-vectors/*.json` and update `oracleVectorFiles`/`oracleVectorHashes` in both metadata files.
5. Update `coverage-matrix.json` when a rule is added or changed, or when a planned area status, plan, owner or issue changes: keep every domain area covered by at least one row, add one row per registry rule, and keep `outOfScope` in sync with `inScope: false` rows. Never mark an area `proven` or `tested-only` without the required Lean theorem or oracle-vector evidence; not-yet-modelled areas stay `open-gap` with a concrete plan and, where known, an issue.
6. Run `python3 verification/c4/check-coverage.py --write` to regenerate `coverage-matrix.md`, then run `python3 verification/c4/check-coverage.py --check`, `node verification/c4/gen-oracle-vectors.mjs --check` and `python3 verification/c4/check-citations.py --check`; all must pass.
7. Update `gap-report.md` when an implementation discrepancy or reference divergence changes, and keep severity, evidence and classification in sync with the registry and matrix.
8. Never put private paths, private archive names, private client-build tokens or private script filenames into this directory. Do not edit `crates/**`, Rust code or verify scripts from this workflow; workflow changes are limited to invoking these checkers.

## Citation and confidentiality hygiene

Tracked files in this directory must contain only public URLs, public commits and public symbol names. The checker rejects local absolute paths, private archive path tokens, private client-build tokens, private client edition tokens, private archive/prefix names and private script filenames. When adding a citation, verify the public URL and recompute the SHA-256 anchor of the pinned file blob. The coverage matrix JSON and generated Markdown are scanned with the same pattern list by `check-coverage.py` and by `check-citations.py`.
