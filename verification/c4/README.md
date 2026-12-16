# C4 Progression & Rewards Reference Registry

This directory holds the first-batch C4 progression and rewards reference registry, public citation map, machine-checkable oracle vectors, a deterministic generator, a citation/confidentiality checker and a gap report against the current Rust implementation.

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
| `rule-registry.json` | One entry per rule id: description, formula, public sources, L2Solo JS reference, Rust pure-core and runtime locations, oracle vector files, Lean spec status, tested-only vs proven classification, known divergences and vector hashes. |
| `citations.json` | Public-only citation entries (https URLs, public commits, repository paths, symbols, SHA-256 content anchors) plus `oracleVectorFiles` hash metadata. |
| `oracle-vectors/*.json` | Generated machine-checkable vectors: inputs, expected outputs, arithmetic type and provenance. Never hand-edit; regenerate from the generator. |
| `gen-oracle-vectors.mjs` | Deterministic generator and self-check mode (`--check`). Uses independent reference formulas and cross-checks against the real pre-cutover JS modules when git history is available. |
| `check-citations.py` | Validator (`--check`) for JSON parsing, citation id closure, vector hashes recorded in both `citations.json` and `rule-registry.json`, vector/registry consistency and forbidden-token hygiene across this directory. |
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
- `quest-reward-scaling.json`: preset/rate/expMul scaling, rounding ties and representative Q-table reward rows.
- `resurrect-restore.json`: WIT 1..99 x base powers 0,30,40,50,60,70,100 from the Lisvus formula and exact rational arithmetic.
- `exp-table-comparison.json`: experience thresholds 1..78 against L2J Lisvus and L2J Mobius C4.
- `npc-coefficient-comparison.json`: NPC coefficient vs stored full-EXP data and Strong Type multipliers (for example Blade Stakato 794, Water Giant 798, Gremlin 5198 and 1).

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
```

`check-citations.py` also runs without `--check`; the flag simply states the read-only intent explicitly. On failure it prints every actionable error (file, record and reason) and exits non-zero.

`check-citations.py --check` validates:

1. `citations.json` and `rule-registry.json` parse as JSON and have the required root structures.
2. Every `citationId`/`citationIds` referenced by the registry, vector provenance or nested divergence citations exists in `citations.json`, and every citation URL is public https.
3. Every rule id referenced by vectors exists in `rule-registry.json`, every vector has id/ruleId/arithmetic/inputs/expected/provenance, and ids are unique per file.
4. Every oracle vector file on disk is recorded in `citations.json` and `rule-registry.json`, with matching SHA-256, rules and citation-id metadata; stale or missing files fail.
5. No forbidden private tokens, local absolute paths, private client-build tokens, private archive names or private script filenames appear anywhere under `verification/c4/` (the checker builds its own patterns from fragments so its source does not self-trigger).

The generator cross-checks its internal formulas against the real pre-cutover JS modules (`MobExperience.js`, `PartyRewardMath.js`, `OverhitReward.js`, `DeathExperience.js`) loaded from git when commit `b7df731ac2c00d773611f4e354ed4615398aa414` is available. If the commit is unavailable in a shallow checkout it warns and still generates from the embedded independent reference formulas; expected values are never computed by calling Rust.

## f64 policy (tested-only)

- Formal proofs cover integer or exact-rational models only. The existing `l2-c4-rules-lean` proofs cover the death bracket/basis-point function and the integer death-loss rounding function (`C4Lean.Proofs.death_exp_loss_bps_spec`, `C4Lean.Proofs.death_exp_loss_spec`); these rules are marked `proven`. The clean-room C4Spec crate (`crates/l2-c4-spec-lean`, root `C4Spec.lean`, 217 theorem audits in `C4Spec/CheckAxioms.lean`) proves the rational/integer models for `C4Spec/Progression.lean`, `C4Spec/Rewards.lean`, `C4Spec/Party.lean`, `C4Spec/DeathPenalty.lean`, `C4Spec/Resurrect.lean` and `C4Spec/Quest.lean`; both Lean crates are build/audit clean with only standard axioms and no `sorry`/`admit`. `crates/l2-c4-refinement-lean` (`C4Refinement/Progression.lean`, `C4Refinement/DeathPenalty.lean`, 9 theorem audits in `C4Refinement/CheckAxioms.lean`) refines the extracted Rust progression and death-penalty functions to C4Spec. Rewards, Party, Resurrect and Quest have no generated Aeneas implementation and are documented as oracle-tested scope for runtime behavior. Runtime f64 classes remain `tested-only` in the registry's `classification` field even where the clean-room spec is proven.
- Every rule whose runtime path uses f64 (`calc_acquired_exp`, level-gap `powf`, overhit ratio/rounding, party weights/cutoff, per-member rate/expMul scaling, quest scaling, resurrection WIT scaling, and `death_level_interval` selection) is classified `tested-only`. The oracle vectors pin expected values and rounding ties; they do not constitute a bit-level floating-point proof.
- Non-finite input handling and JS runtime-version last-digit differences are tested-only edge behavior. Vectors use exact expected values from the pinned reference runtime; consumers should compare with a small relative tolerance for f64 fields or use the same Node runtime.
- Oracle vectors must never be generated by invoking Rust. Expected values come from the reference formulas, reference data or the pinned pre-cutover JS modules.

## Update protocol

1. Add or change a rule first in `rule-registry.json` (description, formula, authority, public sources with commit/file/symbol, Rust pure-core and runtime locations, Lean module/status, classification, known divergences).
2. Add public citations to `citations.json` using https URLs, pinned public commits, repository-relative paths, symbols and a SHA-256 content anchor where a file exists.
3. Change `gen-oracle-vectors.mjs` (not the generated JSON) to add or update vectors and provenance; keep expectations independent of Rust.
4. Run the generator with the project Node v22.23.0 to rewrite `oracle-vectors/*.json` and update `oracleVectorFiles`/`oracleVectorHashes` in both metadata files.
5. Run `node verification/c4/gen-oracle-vectors.mjs --check` and `python3 verification/c4/check-citations.py --check`; both must pass.
6. Update `gap-report.md` when an implementation discrepancy or reference divergence changes, and keep severity, evidence and classification in sync with the registry.
7. Never put private paths, private archive names, private client-build tokens or private script filenames into this directory. Do not edit `crates/**`, workflows, verify scripts or any Rust code from this workflow.

## Citation and confidentiality hygiene

Tracked files in this directory must contain only public URLs, public commits and public symbol names. The checker rejects local absolute paths, private archive path tokens, private client-build tokens, private client edition tokens, private archive/prefix names and private script filenames. When adding a citation, verify the public URL and recompute the SHA-256 anchor of the pinned file blob.
