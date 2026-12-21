# Lean/Aeneas asset inventory and baseline verification

Scope: audit of all verified Rust + Lean pairs in the Cargo workspace at `develop` commit `50cf7912b`, plus the baseline run of `verification/aeneas/verify.sh`. Analysis was read-only against `server/`; no prototype or verification source file was edited. Scratch artifacts are under workspace `tmp/lean-inventory/`.

> **Promotion status (current branch `feat/c4-promote-prototypes`):** all five prototype pairs in
> this inventory are promoted. Each now has a checked-in root module (`CombatLean.lean`,
> `StatLean.lean`, `GeodataLean.lean`, `PlannerLean.lean`, `WishLean.lean`), a `CheckAxioms.lean`
> auditing every theorem, an `extract-lean.sh` key, a `check-proofs.sh` key and a CI matrix job.
> The geodata generated model was regenerated from Aeneas so its namespace is `l2_geodata_verified`
> (matching fresh extraction) and `Proofs.lean` opens that namespace. `check-proofs.sh all` still
> means the original three canonical cores; `all-promoted` and `verify.sh` cover all eight. Sections
> 1–5 remain the pre-promotion baseline audit record at `50cf7912b` (their `verify.sh`/CI-gating
> columns and `prototype` classification describe that baseline); section 7 records the
> post-promotion state and validation evidence.


> **Post-Goal-v14 live delta (current `CheckAxioms.lean`):** (C4Spec 5452, C4Refinement 105; 5161 rule theorem claims = 5093 spec + 68 refinement). The Goal v14 snapshot equations below (`5437` / `5084` / `5152`) are preserved verbatim; since Goal v14, `CheckAxioms.lean` grew by `+6` pre-existing `FlagshipProperties` drift on `upstream/develop` (`5443`) and `+9` `quest.talk_selection` dialog-routing theorems (`5452` live audits; `250/250` lake build jobs, `0` warnings).

> **Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization update (2026-12-18; current truth):** this inventory covers the clean-room C4 spec (`formal/c4-spec`), the Aeneas refinement bridge (`formal/c4-refinement`) and the verified Rust/Lean kernel pairs at Goal v14 final counts. Section 8 records the current module inventory, theorem counts and audit note (C4Spec 5437, C4Refinement 105; C4Spec 5437 audits; 5152 rule theorem claims = 5084 spec + 68 refinement; C4Refinement 105 audits across 15 modules; 27 bridged rules = 25 `proven` + 2 `runtime-equivalence`; 9 `refined`; pure-Lean closures: Effects persist-all 84, Pvp 7, Shots 32, Economy 28, model-lean-2 Combat 30 / WeaponSets 60 / Pet 35 / Social 30 / Economy 5; 5 bridgeable-now rules closed with 20 rule-level bridge claim attachments (50 unique claimed refinement theorems; base 42 → +8 unique); RTO 10 groups / 273 rule ids remain Goal v15 one-pass clean-core runtime work). **Goal v13 reference-perfect history:** branch `feat/c4-reference-perfect` closed reference perfection with C4Spec 5117 / C4Refinement 96, 22 bridged rules and 9 refined; sections 1–7 remain the historical promotion record (their 10/19/9 kernel counts are superseded by the final 15/22/9 module/kernel counts in §8). **Goal v12 bridges (historical):** `C4Refinement/Servitor.lean` (1 theorem, `servitor.exp_penalty`, provenScope full) and `C4Refinement/HardCaps.lean` (5 theorems, `stats.hard_caps`, provenScope full). **Goal v13 bridges (historical):** `C4Refinement/Combat.lean` (`damage.reflection`, 2 theorems, provenScope component), `C4Refinement/EnchantScaling.lean` (`enchant.stat_scaling`, 3 theorems, provenScope component) and `C4Refinement/Requirements.lean` (`req.bitmask_evaluator`, 2 theorems, provenScope full). **Goal v14 Lean completeness (current):** `C4Refinement/Reflection.lean` (2 theorems, `effect.damage_reflection` component), `C4Refinement/Vitals.lean` (4 theorems incl. helpers, `stats.vitals_and_load` component), `C4Refinement/Geodata.lean` +3 (22 total; `geodata.los` and `prototype.geodata_model` component) and claim mappings for `summon.servitor_lifecycle`; C4Spec adds 84 persist-all Effects theorems, 67 Pvp/Shots/Economy general invariants and 169 model-lean-2 declared theorems = 160 rule-mapped + 9 helper lemmas (Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 rule-mapped; 8 Pet Rat-division + 1 Economy foldl_basket_eq helpers). Goal v15 one-pass clean-core runtime implements the final target and the separate RTO obligations; reference-perfect state is preserved.

Toolchain observed: Lean `4.36.0` (commit `611c117`), Charon `0.1.338` (`3f69bd9f4c823f77943875ae377a43b7e2c3117a`), Aeneas `nightly-2026.12.11-0a8562f`, Charon Rust `nightly-2026-11-25` (`rustc 1.102.0-nightly 739adecd4`).

## 1. Executive summary

| Pair | Lean crate | Audited theorems | `lake build` | Fresh Charon+Aeneas extraction vs checked-in model | Axiom audit | Runtime use of Rust verified crate | Proof verified by `verify.sh` / `lean-verification.yml` | Classification |
|---|---|---:|---|---|---|---|---|---|---|
| progression | `formal/aeneas/progression` | 10 | pass | byte-for-byte match | 10/10 standard axioms | yes | yes | canonical |
| c4-rules | `formal/aeneas/c4-rules` | 19 | pass | byte-for-byte match | 19/19 standard axioms | yes | yes | canonical |
| economy | `formal/aeneas/economy` | 9 | pass | byte-for-byte match | 9/9 standard axioms | yes | yes | canonical |
| combat | `formal/aeneas/combat` | 7 | **fail**: missing `CombatLean.lean` root module | byte-for-byte match | 7/7 standard axioms (temp root) | yes | no | prototype |
| stat | `formal/aeneas/stat` | 7 | **fail**: missing `StatLean.lean` root module | byte-for-byte match | 7/7 standard axioms (temp root) | yes | no | prototype |
| geodata | `formal/aeneas/geodata` | 9 | pass | **differs only in namespace** (`GeodataLean` vs generated `l2_geodata_verified`) | 9/9 standard axioms | yes | no | prototype |
| planner | `formal/aeneas/planner` | 9 | pass | byte-for-byte match | 9/9 standard axioms | yes | no | prototype |
| wish | `formal/aeneas/wish` | 11 | **fail**: missing `WishLean.lean` root module | byte-for-byte match | 11/11 standard axioms (temp root) | yes | no | prototype |

Key findings:

- The three canonical pairs are green and fully wired into `verify.sh` and `lean-verification.yml`.
- All five prototype pairs are **runtime-wired** through workspace core crates (and therefore compiled/tested by `pr-checks.yml` via `cargo test --workspace --locked`), but they are absent from `verify.sh`, `check-proofs.sh`, `extract-lean.sh`, `COVERAGE.md` and the Lean CI path filters. None is stale relative to its Rust source, and none is purely R&D.
- All 43 prototype theorems (7+7+9+9+11) depend only on `propext`, `Classical.choice`, `Quot.sound` when checked with temporary `CheckAxioms` files, and no Lean crate contains `sorry` or `admit`.
- Three prototype Lean projects (`combat`, `stat`, `wish`) fail a plain `lake build` because their root module file is missing; their proofs compile once a two-line root module importing the generated model and `Proofs` is added in a scratch copy.
- The checked-in geodata generated model was manually namespace-renamed; fresh Aeneas output uses namespace `l2_geodata_verified`. A byte-for-byte drift gate therefore cannot pass for geodata without normalizing the generated namespace or updating the checked-in file and `Proofs.lean`.

> The table and findings above describe the pre-promotion baseline (`50cf7912b`); see section 7 for
> the current status after promotion.

## 2. Baseline `verification/aeneas/verify.sh` result (`develop` `50cf7912b`)

Command (workspace `server/`):

```bash
VERIFY_CARGO_TARGET_DIR=<scratch target dir> bash verification/aeneas/verify.sh
```

The baseline used workspace scratch target `tmp/verify-target-goal2`; log: workspace `tmp/verify-baseline-50cf7912b.log`.

- **Result: PASS, exit code 0**; final line `ALL VERIFICATION CHECKS PASSED`.
- **Duration: real 8m5.618s** (user 4m7.095s, sys 2m38.426s).
- Working tree of `server/` was clean before the run; `git status --short` was still empty after the run (generated `.lake` and `lake-manifest.json` are gitignored).

Stage details:

1. **Cargo tests** (`cargo test -p l2-progression-verified -p l2-c4-rules-verified -p l2-economy-verified --locked`): pass. `l2-progression-verified` 5 unit + 3 `js_parity` tests, `l2-c4-rules-verified` 8 tests, `l2-economy-verified` 4 tests (20 tests total); 0 failed.
2. **JS parity vector drift**: `JS progression vectors up to date (20471 rows)`.
3. **Aeneas extraction drift**: all three keys `progression`, `c4-rules`, `economy` reported `OK: checked-in ... Lean model matches Aeneas extraction byte-for-byte`.
4. **Lean proofs and axiom audit** (`verification/check-proofs.sh all`): all three static `sorry`/`admit` scans clean; each project built with Lean 4.36.0 (`Build completed successfully (3617 jobs)`); axiom reports: `all 10 progression theorems`, `all 19 c4-rules theorems`, `all 9 economy theorems` reported and only standard axioms used.

Warnings (non-fatal, 58 `warning:` lines total):

- 3x `cargo miri setup failed ... 'cargo-miri' is not installed for toolchain nightly-2026-11-25`; Charon fell back to rustc's default sysroot. Harmless in this environment.
- 55 Lean linter warnings in proof files: `ProgressionLean/Proofs.lean` 35 (deprecated `if_pos`/`if_neg`/`dif_pos`/`if_false` and unused/unreachable tactics), `C4Lean/Proofs.lean` 6 (unused tactic linter), `EconomyLean/Proofs.lean` 14 (unused tactic/unnecessary seq focus).
- Operational note: each of the three Lean projects materialized its own `.lake/packages` Mathlib tree (~7.3 GB each; ~22 GB total after the run). This is relevant to CI disk/time limits and to adding another Aeneas/Lean project.

## 3. Canonical verified pairs

### 3.1 Build / drift / axiom commands

```bash
lake -d formal/aeneas/progression -KaeneasDir="$HOME/.local/opt/aeneas-toolchain/aeneas/backends/lean" build
lake -d formal/aeneas/c4-rules  -KaeneasDir="$HOME/.local/opt/aeneas-toolchain/aeneas/backends/lean" build
lake -d formal/aeneas/economy   -KaeneasDir="$HOME/.local/opt/aeneas-toolchain/aeneas/backends/lean" build
bash verification/aeneas/extract-lean.sh progression --check
bash verification/aeneas/extract-lean.sh c4-rules --check
bash verification/aeneas/extract-lean.sh economy --check
bash verification/check-proofs.sh all
```

All three commands succeeded; details are in section 2's baseline log. At the audit baseline `extract-lean.sh` supported exactly the keys `progression`, `c4-rules`, `economy`, and `check-proofs.sh` supported those keys plus `all`; `verify.sh` loops over those three keys. This PR later extends `check-proofs.sh` with the separate `c4-spec`, `c4-refinement` and `c4` targets without changing `all`.

### 3.2 Audit coverage and note on helper lemmas

| Pair | Theorem declarations in `Proofs.lean` | Audited by `CheckAxioms.lean` / `REQUIRED` | Helper declarations not in axiom audit |
|---|---:|---:|---|
| progression | 13 | 10 | `thresholds_getElem!_eq`, `cast_u32_usize_val`, `u32_le_usize_rMax` |
| c4-rules | 20 | 19 | `i32_saturating_add_eq` |
| economy | 9 | 9 | none |

`COVERAGE.md` / `verification/README.md` say `l2-c4-rules-lean` has 19 theorems and 19 audited; the proof file has 20 declarations, with `i32_saturating_add_eq` being a helper referenced in COVERAGE but not included in `check-proofs.sh` `REQUIRED`. The four helper lemmas are proof infrastructure; all public required theorems are audited. For completeness, future integration can include helpers in the axiom printout too. **Superseded by the theorem-audit governance pass:** `i32_saturating_add_eq` (C4Lean 20/20), the three unlisted ProgressionLean theorems (13/13), the five formerly private C4Spec helper lemmas (Manor/Movement/Restart) and the `C4Spec/Rounding.jsRound_eq_roundHalfUp` model theorem are now audited in their CheckAxioms; C4Spec has 1,560 audits and `check-theorem-audits.py` enforces cross-crate closure. Sections 1-5 of this inventory remain the historical baseline at `50cf7912b`.

### 3.3 Runtime usage (canonical)

- progression: `crates/l2-server/src/game_server/progression.rs:370`, `death.rs:92`, `living_world.rs:2396`, `party_rewards.rs:289`, and `crates/l2-server/src/persistence.rs:5859,6045` call `resolve_exp_progression` / `level_for_experience`.
- c4-rules: re-exported wholesale by `crates/l2-c4-rules-core/src/lib.rs:7` (`pub use l2_c4_rules_verified::{...}`); used by stat/enchant/price/weight rule paths and `l2-server`.
- economy: `crates/l2-persist-core/src/codec.rs:141` and `cow_store.rs:133` call `transfer_adena`; `crates/l2-server/src/game_server/enchant.rs:245` calls `apply_enchant`; `crates/l2-server/src/persistence.rs` calls `split_stack`, `merge_stacks`, `warehouse_deposit_fee`, `MAX_ADENA`, `MAX_STACK` (e.g. lines 3106, 3178, 3365, 4618, 4853, 5510, 5576).

Note: at the audit baseline `verification/COVERAGE.md` §1/§2 and `verification/README.md` still described the progression core as wired only to the player-kill path and listed quest/cold/admin as follow-ups. Current code now calls the verified progression functions from death, living-world, party-reward and persistence paths too; this PR updates the README/COVERAGE wiring wording to match.

### 3.4 CI coverage (canonical)

`.github/workflows/lean-verification.yml` has two path-filtered jobs: `progression-core` (cargo tests for the 3 canonical verified crates, JS parity drift, static sorry scan) and `lean-proofs` (installs pinned Aeneas tarball + Lean 4.36.0 + Rust nightly, runs `verification/aeneas/verify.sh`). Path filters include the three canonical `crates/l2-{progression,c4-rules,economy}-{verified,lean}/**` trees, selected runtime files and `verification/**`. `crates/l2-{progression,c4-rules,economy}-{verified,lean}/**` changes trigger it.

## 4. Prototype pairs (baseline: outside `verify.sh`; promoted — see §7)

> **Baseline snapshot at `50cf7912b`.** The statements in §4.1–§4.5 below ("outside
> `verify.sh`", missing root modules, no checked-in `CheckAxioms.lean`, not present in
> `verify.sh`/`check-proofs.sh`/`extract-lean.sh`/CI) describe the pre-promotion state recorded by
> this audit; they are superseded by the promotion recorded in section 7.

### 4.1 Lean build results

Each prototype lakefile is identical in shape to the canonical ones and requires `aeneas` from `-KaeneasDir` (default portable relative path `../aeneas/backends/lean`). Builds were run in scratch copies under workspace `tmp/lean-inventory/build/` using the same Lean 4.36.0 + Aeneas backend (package cache reused from a canonical project; no repo files changed).

| Pair | Proofs count | Plain `lake build` | Evidence / prerequisite |
|---|---:|---|---|
| combat | 7 | fails | `error: no such file or directory .../CombatLean.lean`; `lake build CombatLean.Proofs` succeeds; after adding a temp root importing `CombatLean.L2CombatVerified` and `CombatLean.Proofs`, full build passes (3.5s) |
| stat | 7 | fails | missing `StatLean.lean`; proofs target succeeds; temp root makes full build pass (4.3s) |
| geodata | 9 | passes | full build passes (11.6s) |
| planner | 9 | passes | full build passes (9.6s) |
| wish | 11 | fails | missing `WishLean.lean`; proofs target succeeds; temp root makes full build pass (5.4s) |

Root files present in the repo: `GeodataLean.lean`, `PlannerLean.lean` plus canonical roots. Missing roots: `CombatLean.lean`, `StatLean.lean`, `WishLean.lean`. No plain `lake build` was run inside the repository worktree; scratch copies were used to avoid adding ignored `.lake`/manifest artifacts to the workspace.

### 4.2 Extraction drift checks (fresh Charon + Aeneas, scratch only)

Fresh extractions were run from each `crates/l2-<name>-verified` with `RUSTUP_TOOLCHAIN=nightly-2026-11-25`, `charon cargo --preset=aeneas --dest-file ...`, then `aeneas -backend lean -dest ...`; generated files were diffed against the checked-in `L2*Verified.lean`. No checked-in file was overwritten. Evidence is under workspace `tmp/lean-inventory/extract-drift/` and script `tmp/lean-inventory/extract-prototypes.sh`.

| Pair | Generated LLBC | Diff vs checked-in |
|---|---|---|
| combat | `L2CombatVerified.llbc` | identical (MATCH) |
| stat | `L2StatVerified.llbc` | identical (MATCH) |
| geodata | `L2GeodataVerified.llbc` | 2 hunks / 17 diff lines: only `namespace GeodataLean` vs `namespace l2_geodata_verified` and matching `end` lines |
| planner | `L2PlannerVerified.llbc` | identical (MATCH) |
| wish | `L2WishVerified.llbc` | identical (MATCH) |

Thus four prototypes are extraction-reproducible byte-for-byte at current HEAD. Geodata's generated model was manually namespace-adjusted; fresh Aeneas output would otherwise use `l2_geodata_verified`. This is the only extraction blocker for adding a drift gate for geodata.

### 4.3 Sorry/admit and axiom audit

- `grep -rnE '\b(sorry|admit)\b' crates/*-lean --include='*.lean' --exclude-dir=.lake` returns none across all 8 Lean crates.
- For each prototype, a temporary `CheckAxioms.lean` was generated in the scratch copy with `#print axioms <namespace>.Proofs.<theorem>` for every theorem in `Proofs.lean`, then run with `lake env lean`. Results: all 7/7/9/9/11 prototype theorems reported `depends on axioms: [propext, Classical.choice, Quot.sound]`; exit 0; no `sorryAx`/unexpected axioms. Logs: workspace `tmp/lean-inventory/build/<name>/axioms.log`.
- No prototype Lean crate has a checked-in `CheckAxioms.lean` or `extract-*.sh` script today.

### 4.4 Runtime usage of prototype verified crates

| Pair | Runtime wiring evidence |
|---|---|
| combat | `crates/l2-matchup-core/src/lib.rs:18` imports/uses `clamp_hit_chance_permille`, `whole_pull`; `crates/l2-hot-combat-core/src/lib.rs:15` uses `clamp_hit_chance_permille`, `melee_reflection_split`. Both core crates are used by `l2-server` (e.g. `l2-hot-combat-core` is a direct `l2-server` dependency; `l2-matchup-core` is composed by bot/planning cores). |
| stat | `crates/l2-stat-core/src/lib.rs:18-20` imports all six verified functions; call sites include lines 275, 284, 293, 424, 771-773, 810, 1029. `l2-stat-core` is a direct `l2-server` dependency. |
| geodata | `crates/l2-geodata-core/src/lib.rs:16-18` imports `block_index_in_region`, `cell_in_block`, `cell_step_allowed`, `decode_cell_nswe`, `decode_cell_z`, `see_over_clear`, `vertical_heuristic_units`, `MAX_LAYER_STEP`; call sites lines 899, 919, 927-928, 953-954, 1054, 1515, 1594. `l2-geodata-core` is a direct `l2-server` dependency. |
| planner | `crates/l2-planner-core/src/lib.rs:20-22` imports all seven verified functions; call sites lines 99, 117, 121, 125, 363, 684, 699, 708, 719, 733, 747, 761, 822. `l2-planner-core` is composed into bot/planner runtime. |
| wish | `crates/l2-wish-core/src/lib.rs:11-13` imports `allocate_item_stock`, `ceil_batches`, `command_draws`, `merge_used_bound`, `merged_branches` (plus constants); call sites include 304, 719, 721, 761, 763, 945, 1246, 1292, 1294, 1311. `l2-wish-core` is a direct `l2-server` dependency. |

All five verified Rust crates are Cargo workspace members (`Cargo.toml` lines 9, 13, 15, 20, 23, 25, 27, 28 include all eight). `.github/workflows/pr-checks.yml` `rust-server` runs `cargo test --workspace --locked` and builds `l2-server`, so their Rust unit tests (each has inline `cfg(test)` tests) and runtime compilation are covered by normal PR CI; only the Lean proof/extraction layer is excluded from verification CI.

### 4.5 CI / COVERAGE status and staleness

- Not present in `verification/aeneas/verify.sh`, `verification/aeneas/extract-lean.sh`, `verification/check-proofs.sh`, or `verification/COVERAGE.md` (no matches for the five Lean/prototype crate names). `verification/README.md` and `COVERAGE.md` scope tables describe only the three canonical cores, while `crates/README.md` lists all eight and documents `lake build` commands for the five prototypes.
- `.github/workflows/lean-verification.yml` path filters include a few consumer files (`crates/l2-stat-core/src/lib.rs`, `crates/l2-matchup-core/src/lib.rs`, `crates/l2-hot-combat-core/src/lib.rs`) but not the prototype `*-verified/**` or `*-lean/**` paths, not `l2-geodata-core/**`/`l2-planner-core/**`/`l2-wish-core/**`, and the workflow has no build/drift/axiom steps for prototypes.
- Staleness: git history shows the prototype crates and Lean assets were introduced in `9128a880c` (2026-12-13 19:23, Waves 1-4: wish, combat, stat, planner) and `017272a34` (2026-12-13 20:22, Wave 5: geodata); no later commit modifies any of the five `crates/l2-*-verified` or `crates/l2-*-lean` trees. Fresh extraction at `50cf7912b` matches the checked-in models (geodata namespace exception), so the pairs are **not stale**. File mtimes are checkout artifacts and were not used as staleness evidence.

Classification (baseline): the three pairs in section 3 are **canonical**; all five pairs in this section are **prototype** (runtime-wired and proof-complete, but not gated by verification scripts/CI). None of the eight is **stale**; none is pure **R&D**. After promotion (section 7), all five are gated like the canonical pairs.

## 5. Integration plan

### 5.1 Promote the five prototype pairs (recommended: all five, because they are runtime-wired)

Prefer promoting all five rather than leaving them R&D: their verified crates are linked into shipping `l2-server` paths, so proof/extraction drift is a runtime-correctness risk. Recommended order and exact prerequisites:

1. **Fix the missing root modules** (small, mechanical): add `formal/aeneas/combat/CombatLean.lean`, `formal/aeneas/stat/StatLean.lean`, `formal/aeneas/wish/WishLean.lean`, each importing its generated model and `Proofs` (matching `GeodataLean.lean` / `PlannerLean.lean`). Verified in scratch copies: `lake build` succeeds and theorem axioms remain standard.
2. **Add prototype axiom audits**: add `CheckAxioms.lean` in each prototype Lean module directory (or generate them in a script) and extend `check-proofs.sh` with prototype keys and required theorem lists. Required names: combat 7 (`whole_pull_spec`, `clamp_hit_chance_spec`, `clamp_magic_success_spec`, `melee_reflection_split_spec`, `owner_hate_cap_spec`, `pack_factor_2000_spec`, `spot_penalty_score_spec`), stat 7, geodata 9, planner 9, wish 11. Keep the existing static sorry/admit scan and only-standard-axioms check.
3. **Fix geodata generated-model namespace**: regenerate/commit `formal/aeneas/geodata/GeodataLean/L2GeodataVerified.lean` from Aeneas so its namespace is `l2_geodata_verified`, then update `Proofs.lean` opens/references to match (or implement a tested post-processing normalization in `extract-lean.sh`; the pure-extraction approach is preferable so drift stays byte-for-byte). Current diff is only the two namespace lines.
4. **Extend `extract-lean.sh` key map** with `combat`, `stat`, `geodata`, `planner`, `wish` entries (LLBC names `L2CombatVerified`, `L2StatVerified`, `L2GeodataVerified`, `L2PlannerVerified`, `L2WishVerified`; output dirs `CombatLean`, `StatLean`, `GeodataLean`, `PlannerLean`, `WishLean`). Add keys to `verify.sh` stage 3 loop and stage 1 cargo test `-p` list; add them to `check-proofs.sh` target map (`all` should iterate all promoted keys).
5. **Use a data table in the scripts** rather than adding more case branches if all 8 pairs are promoted, and keep `--check`/`--help` output listing all supported keys.
6. **Update docs**: `verification/COVERAGE.md` scope table and `verification/README.md` should list all promoted pairs and their theorem counts/limits; fix the stale progression runtime-wiring statements in §1/§2/README (death, living-world, party-reward, persistence call sites). `crates/README.md` already lists all eight; keep it synchronized with verified theorem counts.

**Status:** items 1–4 and 6 for the five prototype pairs are implemented on branch
`feat/c4-promote-prototypes`; item 5 is addressed by extending the explicit key maps and adding
`--help`/usage output (no data-table refactor, to keep the diff minimal). `check-proofs.sh all`
intentionally remains the original canonical three cores; `all-promoted` and the default `verify.sh`
run cover all eight pairs (with `VERIFY_KEYS` allowing CI to split them). Validation evidence is in
section 7. The §5.2/§5.3 notes below are outside this change's scope; the C4 reference model is
already wired through `.github/workflows/c4-verification.yml`.

### 5.2 Wire new `l2-c4-spec-lean` (no Mathlib/Aeneas)

- The in-progress `formal/c4-spec` lakefile has no `require aeneas` / Mathlib dependency and a root `C4Spec.lean`; it can be built with plain Lean 4.36.0. Do **not** put it through the Aeneas extraction path.
- Add a dedicated light verification path, e.g. `verification/check-spec-proofs.sh` (or a `spec` branch in `check-proofs.sh` that skips the Aeneas-backend existence check and does not pass `-KaeneasDir`): run `lake -d formal/c4-spec build`, static `sorry`/`admit` scan over `C4Spec` and `C4Spec.lean`, run `lake -d formal/c4-spec env lean C4Spec/CheckAxioms.lean` with `#print axioms` for its public theorems, and accept only standard Lean axioms (at most `propext`, `Classical.choice`, `Quot.sound`, depending on actual imports; no Mathlib import requirement).
- Add this to `verification/aeneas/verify.sh` as an early, fast stage (before Aeneas extraction) so local one-shot verification covers it, and add a separate lightweight CI job (for example `spec-lean`) that installs only Lean 4.36.0 via elan and runs the spec verification; it should not require Charon/Aeneas/Rust nightly/Mathlib. This gives fast feedback and avoids the ~7.3 GB Lake package tree for spec-only changes.
- Add path filters for `formal/c4-spec/**` (and `verification/**`) to `.github/workflows/lean-verification.yml`; if spec is a standalone Lean-only package, do not add it to `cargo test` lists. If it later gets a Cargo crate, add it to the workspace and test list explicitly.

### 5.3 Wire new `l2-c4-refinement-lean` (Aeneas bridge)

- Treat it as a heavy-toolchain key in the existing `lean-proofs` job: pass `-KaeneasDir="$HOME/.local/opt/aeneas-toolchain/aeneas/backends/lean"` to `lake -d formal/c4-refinement build` (or its lakefile requirement path) and include it in `check-proofs.sh` target map, sorry scan and `CheckAxioms.lean` axiom audit. It should not be in the lightweight spec job because the Aeneas backend pulls Mathlib.
- If the refinement Lean package imports `C4Spec` via a Lake path requirement (e.g. `require «l2-c4-spec-lean» from "../l2-c4-spec-lean"`) or imports canonical generated models / proof packages, add those packages' source paths to the workflow filters (`formal/c4-spec/**`, the relevant `crates/l2-*-lean/**` and `crates/l2-*-verified/**` trees) so changes to the bridge inputs retrigger the job. Keep the Lake manifest pinned/checked in and ensure dependency materialization order in CI.
- If the refinement bridge includes a Rust crate that is Charon/Aeneas-extracted, add an `extract-lean.sh` key for it (and a drift check) and include the Rust crate in `verify.sh` cargo tests/CI path filters. If it is a pure Lean bridge over already-extracted models, no extraction key is needed but its build + axioms audit still belongs in `check-proofs.sh all` and the heavy job.
- Path-filter additions for both new crates: `formal/c4-spec/**`, `formal/c4-refinement/**`, plus `verification/**` (already present). Keep `Cargo.toml`/`Cargo.lock` filters for the Rust workspace. Add prototype paths and runtime-consumer paths when promoting those pairs: `crates/l2-{combat,stat,geodata,planner,wish}-{verified,lean}/**`, `crates/l2-{geodata,planner,wish,stat,matchup,hot-combat}-core/**`, and runtime call-site files such as `crates/l2-server/src/game_server/{death,living_world,party_rewards,progression,enchant}.rs`, `crates/l2-server/src/persistence.rs`, `crates/l2-persist-core/src/**`.
- CI resource note: the current baseline run created three ~7.3 GB `.lake/packages` trees. Adding refinement (another Aeneas/Lean package) without cleanup or cache sharing risks runner disk pressure and slower jobs. In the heavy job, consider cleaning per-project `.lake`/package caches between Lean projects or sharing a single materialized Lake package directory, and keep the 60-minute timeout under review. The spec job avoids this entirely.

## 6. Reproduction notes / artifacts

- Baseline log: workspace `tmp/verify-baseline-50cf7912b.log` (exit 0, real 8m5.618s).
- Prototype extraction drift script/logs: workspace `tmp/lean-inventory/extract-prototypes.sh`, `tmp/lean-inventory/extract-prototypes.log`, and per-pair `tmp/lean-inventory/extract-drift/<pair>/diff.txt`.
- Prototype scratch Lean builds and axiom logs: workspace `tmp/lean-inventory/build/<pair>.build.log` and `tmp/lean-inventory/build/<pair>/axioms.log` (roots were added only inside scratch copies for combat/stat/wish).
- No tracked or untracked repo files were changed by this audit other than this report; `server/` `git status --short` remained empty.

## 7. Post-promotion status and validation

Promotion branch: `feat/c4-promote-prototypes`, based on `upstream/develop` `32078e574`.
Validation used the same pinned toolchain as the baseline audit: Lean 4.36.0 (`611c117`, Lake
5.0.0), Charon 0.1.338 (`3f69bd9f4c823f77943875ae377a43b7e2c3117a`), Aeneas
`nightly-2026.12.11-0a8562f`, Charon Rust `nightly-2026-11-25` (`rustc 1.102.0-nightly 739adecd4`).
Builds ran in a separate git worktree with a scratch Cargo target and the standard toolchain
overrides; the main `server/` checkout was not edited.

### 7.1 Changes

- Added root modules `formal/aeneas/combat/CombatLean.lean`, `formal/aeneas/stat/StatLean.lean`
  and `formal/aeneas/wish/WishLean.lean` importing the generated model and `Proofs`.
- Added `CheckAxioms.lean` to all five prototype Lean projects (combat 7, stat 7, geodata 9,
  planner 9, wish 11) using the canonical namespace-open style, and registered the same theorem
  lists in `verification/check-proofs.sh`.
- Regenerated `formal/aeneas/geodata/GeodataLean/L2GeodataVerified.lean` from Aeneas via
  `verification/aeneas/extract-lean.sh geodata` (not hand-edited); only the two namespace lines changed
  (`GeodataLean` -> `l2_geodata_verified`). `GeodataLean/Proofs.lean` now opens
  `l2_geodata_verified` and keeps its proof namespace `GeodataLean.Proofs`.
- Extended `verification/aeneas/extract-lean.sh` with the 5 keys plus `--help`/usage, and
  `verification/check-proofs.sh` with the 5 keys, `all-promoted`, and updated usage. `all` still
  means `progression c4-rules economy`; the `c4`, `c4-spec` and `c4-refinement` branches are
  untouched.
- `verification/aeneas/verify.sh` now defaults to all 8 promoted pairs and accepts `VERIFY_KEYS="<keys>"`
  to restrict cargo tests, extraction drift and proof checks. `SKIP_JS` and the Cargo target-dir
  override are unchanged.
- `.github/workflows/lean-verification.yml`: path filters now include all five prototype
  `crates/l2-<name>-{verified,lean}/**` trees and their runtime consumers (`l2-stat-core`,
  `l2-matchup-core`, `l2-hot-combat-core`, `l2-geodata-core`, `l2-planner-core`, `l2-wish-core`,
  and selected `l2-server` call sites). `progression-core` runs Cargo tests for all 8 verified
  crates and scans all 8 Lean crates for sorry/admit; `lean-proofs` runs with
  `VERIFY_KEYS="progression c4-rules economy"` (unchanged three-project footprint and 60-minute
  timeout); `promoted-lean-proofs` is a `fail-fast: false` matrix over the 5 prototypes with a
  45-minute per-job timeout, shared cached Aeneas/Charon toolchain, and exactly one Lean
  project/runner.
- Updated `verification/README.md`, `verification/COVERAGE.md` (§0 and new §9), `crates/README.md`
  and this file.

### 7.2 Validation evidence (all commands exit 0)

Per-prototype `lake build` + axiom audit (`bash verification/check-proofs.sh <key>`):

| Key | `lake build` | Axiom audit | Wall time (cold `.lake`) |
|---|---|---|---:|
| combat | pass (3617 jobs) | 7/7 standard axioms | 1m43s |
| stat | pass (3617 jobs) | 7/7 standard axioms | 2m39s |
| geodata | pass (3617 jobs) | 9/9 standard axioms | 2m45s |
| planner | pass (3617 jobs) | 9/9 standard axioms | 2m46s |
| wish | pass (3617 jobs) | 11/11 standard axioms | 3m15s |

Every theorem report is `depends on axioms: [propext, Classical.choice, Quot.sound]`; static
sorry/admit scans are clean. Builds passed
`-KaeneasDir=$HOME/.local/opt/aeneas-toolchain/aeneas/backends/lean`.

- **Extraction drift** (`bash verification/aeneas/extract-lean.sh <key> --check`): `combat`, `stat`,
  `geodata`, `planner` and `wish` all report `OK: checked-in L2*Verified Lean model matches
  Aeneas extraction byte-for-byte`; a `progression` spot check also matched. The regenerated
  geodata model is now byte-for-byte identical to Aeneas output (the baseline namespace diff is
  gone). The default `verify.sh` run below repeated drift checks for all 8 keys; all matched.
- **Combined target** (`bash verification/check-proofs.sh all-promoted`): exit 0 in 10m7s
  (including first-time Lake materialization for the 3 canonical projects in this worktree); all
  8 keys passed static scans, builds (3617 jobs each) and axiom audits (10+19+9+7+7+9+9+11 = 81
  theorems).
- **Canonical `all` unchanged** (`bash verification/check-proofs.sh all`): exit 0 in 18s with warm
  `.lake` caches; 10 progression + 19 c4-rules + 9 economy theorems reported with only standard
  axioms.
- **Canonical CI path** (`VERIFY_KEYS="progression c4-rules economy" bash verification/aeneas/verify.sh`):
  exit 0 in 26s warm; 20 Cargo tests passed, JS vectors up to date (20,471 rows), 3 extraction
  checks matched, 3 proof/axiom audits passed.
- **Single-prototype CI path** (`VERIFY_KEYS="combat" bash verification/aeneas/verify.sh`): exit 0 in 10s
  warm; 1 Cargo test passed, JS vectors up to date, extraction matched, 7/7 combat axioms.
- **Default one-shot** (`bash verification/aeneas/verify.sh`, all 8 keys): exit 0 in 1m14s warm; 30 Cargo
  tests passed across the 8 verified crates (20 canonical + 10 prototype), JS vectors up to date
  (20,471 rows), extraction drift OK for all 8 models, proof/axiom audits OK for all 8 projects
  (81 theorems). The warm timing excludes first-time `.lake` materialization.
- **Script/YAML lint:** `bash -n` on `extract-lean.sh`, `check-proofs.sh` and `verify.sh`;
  workflow YAML parsed with PyYAML (`BaseLoader` and `safe_load`), including the 42 path filters,
  3 jobs and the 5-key matrix; `git diff --check` clean. Changed files were scanned for absolute
  home paths, private-reference tokens and credential patterns: none (the only absolute-home-path
  pattern is the pre-existing safety-check regex in `extract-lean.sh`, which inspects Aeneas
  output for local paths rather than naming one).

### 7.3 Disk, CI and residual notes

- Each Lean project materializes its own `.lake` Mathlib tree (~7.3 GB): the five prototype trees
  total ~36.5 GB and all eight worktree trees ~58.4 GB. The worktree's ignored `.lake` and
  `lake-manifest.json` artifacts were removed after capturing evidence; the main checkout's
  canonical `.lake` trees were not touched.
- Per-run time is dominated by first-time Lake dependency materialization (mathlib v4.36.0 cache
  fetch/decompress plus git dependencies) and the 3,617-job build; a warm `lake build` is
  near-instant. CI runs each matrix job on a fresh runner, so each prototype job pays its own
  single-project materialization (~10-12 GB free-disk budget) under a 45-minute timeout, while
  the canonical `lean-proofs` job keeps its three-project footprint and 60-minute timeout.
- Residual limitations are recorded in `COVERAGE.md` §9: combat's continuous `f64` counterparts,
  the partial stat bitmask specification, high-level geodata/planner algorithms, and wish's
  unproven general `merged_branches` recursion plus separate `f64` runtime counterparts.
- The baseline `cargo miri setup` warning still appears once per Charon extraction; it is harmless
  (Charon falls back to the default sysroot).

## 8. Final C4 clean-room and refinement assets (Goal v14; M5 depth baseline `develop` `ec1b426e3`)

This section is the authoritative current inventory for the C4 model after the integrated M5 depth pass, the Goal v9 residual closure, the Goal v12 reference closure and the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization pass. Counts were verified on the merged tree and updated for Goal v14 (C4Refinement 105 audits / 15 modules; C4Spec 5437 audits; 5152 rule theorem claims); no runtime or data crate is included in the C4 model asset set.

### 8.1 Verified Rust kernel pairs

Final axiom-audit counts (Aeneas-extracted Rust cores; `check-proofs.sh <key>` / `lean-verification.yml`):

| Kernel | Audited theorems |
| --- | ---: |
| Progression | 13 |
| C4Lean | 20 |
| Economy | 9 |
| Combat | 7 |
| Stat | 7 |
| Geodata | 9 |
| Planner | 9 |
| Wish | 11 |

`check-theorem-audits.py --check` closes the declared/claimed theorem chain across all ten Lean projects (C4Spec 5437, C4Refinement 105, C4Lean 20, ProgressionLean 13, EconomyLean 9, CombatLean 7, StatLean 7, GeodataLean 9, PlannerLean 9, WishLean 11); 0 unlisted declarations and 0 unaudited claims; 5152 rule theorem claims across 6 projects are bound to their claimed module crate.

### 8.2 C4Spec clean-room specification

- **Theorems:** 5437 audited declarations in `formal/c4-spec/C4Spec/CheckAxioms.lean` (Goal v14 adds Effects persist-all +84, Pvp/Shots/Economy general invariants +67 and model-lean-2 general invariants +169 declared (160 rule-mapped + 9 helper lemmas)); only `propext`, `Classical.choice`, `Quot.sound` or no axioms; no `sorry`/`admit`; built by `check-proofs.sh c4-spec`.
- **Modules:** 61 model modules (`C4Spec/*.lean`, no `CheckAxioms`) and 61 proof/audit modules (`C4Spec/Proofs/*.lean`); no Aeneas or Mathlib dependency. `C4Spec/BridgeKernels.lean` contributes 46 bridge-kernel theorems.
- **Module inventory by integration pass:**

| Area / pass | C4Spec model (and matching proof) modules |
| --- | --- |
| D1 progression/rewards/death/resurrection | DeathPenalty, Drops, Eligibility, ExpMul, Karma, LevelUp, Party, Pet, Progression, Pvp, Quest, QuestState, Rates, Resurrect, Rewards, SevenSigns, Sp |
| D2 economy/inventory/drop/warehouse/trade/shop | Craft, Drops, Economy, Enchant, Inventory, ItemSchema, Items, Store, Trade, Warehouse |
| D3a combat/stats/timing/modifiers | Combat, Modifiers, Npc, Stats, Timing |
| D3b effects/skills/shots | Effects, Enchant, Reflection, Regen, Shots, SkillReq, SkillTargets, Skills, Summons, WeaponAbilities, WeaponSets |
| D4 world/actor | Aggro, Geodata, Movement, PvpParty, Restart, WorldRules |
| D5 PvP/party/command-channel | Config, PvpParty, WorldRules |
| D6 social/events | Clan, Events, Manor, SevenSigns, Siege, Social |
| D7 quests/NPC/content | Content, DataSchema, QuestFlow, QuestRuntime |
| D8 rounding/RNG/data | ItemSchema, Rng, Rounding |
| Shared/support modules (no direct rule model claims) | BridgeKernels, Requirements |
| Refinement bridge (Aeneas) | `C4Refinement/{Combat, Economy, Enchant, EnchantScaling, Geodata, HardCaps, Progression, Reflection, Requirements, Servitor, ShopPrice, Siege, Vitals, Warehouse, WeightPenalty}` (separate crate; see table below) |

### 8.3 Aeneas refinement bridge

- **Theorems:** `C4Spec 5437, C4Refinement 105`; 105 audited theorems in 15 modules (Combat, Economy, Enchant, EnchantScaling, Geodata, HardCaps, Progression, Reflection, Requirements, Servitor, ShopPrice, Siege, Vitals, Warehouse, WeightPenalty); 27 bridged rules (25 `proven`, 2 `runtime-equivalence`); 9 rules classified `refined`. Goal v14 Lean completeness adds `C4Refinement/Reflection.lean` (2 theorems: `reflectionSplit_eq_effect`, `melee_reflection_split_refines_reflection`; `effect.damage_reflection` provenScope component), `C4Refinement/Vitals.lean` (4 theorems: `i64_hcast_u64_val_eq`, `clamp_vital_index_wp`, `clamp_vital_index_refines`, `clamp_vital_index_lt`; `stats.vitals_and_load` provenScope component) and 3 new `C4Refinement/Geodata.lean` theorems (`seeOverClear_eq_losSeeOver`, `see_over_clear_refines_losSeeOver`, `see_over_clear_refines_losDecision_near2d`; `geodata.los` and `prototype.geodata_model` provenScope component; 22 Geodata audits total); `summon.servitor_lifecycle` maps the existing `C4Refinement.Servitor.servitor_exp_penalty_refines` as component evidence. Goal v13 adds `C4Refinement/Combat.lean` (`damage.reflection`, 2 theorems, component), `C4Refinement/EnchantScaling.lean` (`enchant.stat_scaling`, 3 theorems, component) and `C4Refinement/Requirements.lean` (`req.bitmask_evaluator`, 2 theorems, full); Goal v12 adds `C4Refinement/Servitor.lean` (1 theorem, `servitor.exp_penalty`, full) and `C4Refinement/HardCaps.lean` (5 theorems, `stats.hard_caps`, full). `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none`, tracked as Goal v15 one-pass clean-core runtime-equivalence obligations; frozen-parity `C4Refinement.WeightPenalty` theorems remain attached to `inventory.weight_limit_and_penalty`. Complete server review found the weight grade consumed only for movement/regen multipliers and status reporting; no server-side grade-gated combat/quest/action check beyond the Lv4 zero-speed penalty (client/emulator gates are a documented public divergence; #331/#340). Both runtime-equivalence rules retain their extracted-kernel bridges and are Goal v15 one-pass clean-core runtime-equivalence obligations (not reference proof debt).
- **Runtime-equivalence rules (Goal v15 one-pass clean-core runtime):** both `partial` rules are fully bridged over every available Aeneas-extracted kernel and no fake refinement is claimed. `enchant.chance_and_safe` bridges the default weapon chance function (`default_weapon_enchant_chance_refines`) and the armor/accessory default constants (`armor_enchant_chance_refines`, `accessory_enchant_chance_refines`); its config/scroll-type override, safe predicate, `max_enchant_for`, safe=100 branch and RNG roll live in unverified `l2-items-core`/server code (no `l2-items-verified` crate; adding one is a frozen Rust change) and remain C4Spec-model + vector tested-only. `siege.castle_services_and_recovery` bridges the only extracted siege kernel (`siege_mass_teleporter_delay_refines`, 30000/480000); fee tables/periods, auto-renew/service-disable, recovery scope, regalia/mercenary gates, support-buff tiers and treasury state have no Aeneas-extracted Rust kernel (runtime castle-service state absent, issue 334) and remain C4Spec-only + oracle-vector tested. Death v2.1 and party Aeneas refinement are intentionally retired/deferred to Goal v15 one-pass clean-core runtime (runtime frozen); do not add bridge theorems against frozen legacy kernels — C4Spec proofs and oracle vectors carry reference truth (#295/#291/#363/#375). Goal v13 reference proof debt is 0; Goal v15 one-pass clean-core runtime-equivalence obligations are tracked separately in `verification/c4/runtime-target-matrix.json`.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`); no fake bridge or partial-to-proven drift; Goal v12 full-scope bridges `servitor.exp_penalty` and `stats.hard_caps`).
- **Build/audit:** `check-proofs.sh c4-refinement` (Aeneas bridge over C4Spec plus generated models); only standard axioms; no `sorry`/`admit`. CI job `c4-refinement`; local manifest is git-ignored and resolved from `lakefile.lean` on a fresh checkout.
- **Modules:**

| C4Refinement module | Audited theorems |
| --- | ---: |
| `C4Refinement/Combat.lean` | 3 |
| `C4Refinement/Economy.lean` | 10 |
| `C4Refinement/Enchant.lean` | 7 |
| `C4Refinement/EnchantScaling.lean` | 15 |
| `C4Refinement/Geodata.lean` | 22 |
| `C4Refinement/HardCaps.lean` | 5 |
| `C4Refinement/Progression.lean` | 7 |
| `C4Refinement/Reflection.lean` | 2 |
| `C4Refinement/Requirements.lean` | 10 |
| `C4Refinement/Servitor.lean` | 1 |
| `C4Refinement/ShopPrice.lean` | 2 |
| `C4Refinement/Siege.lean` | 1 |
| `C4Refinement/Vitals.lean` | 4 |
| `C4Refinement/Warehouse.lean` | 11 |
| `C4Refinement/WeightPenalty.lean` | 5 |
| **Total** | **105** |

### 8.4 Audit note and commands

`check-proofs.sh c4-spec` enumerates declared theorems through `check-theorem-audits.py --list-declared c4-spec` and fails on any missing audit or private theorem; `check-proofs.sh c4-refinement` does the same for the refinement crate. Governance closure (`check-theorem-audits.py --check`) audits all 10 Lean projects; C4Spec grew from 2,060 at the governance baseline (`b68725835`) to 5117 (0 unlisted, 0 unaudited; the Goal v8 reference closure added +61: 33 ref-core + 28 D-11; Goal v9 adds +48: D-07 pet EXP+SP expMul parity 12 [10 ExpMul + 2 Pet], restore-200 4 [2 Pet + 2 Resurrect], weight Lv4 5, DEC-11 Sp 5, DEC-16 Social 22; Goal v11 model-sync adds +31: Combat +4 magic-crit outcome [magicOutcomeDamage_crit_full/_crit_half/_crit_resisted/_crit_known_values], Manor +27 C4 accounting/reserve/commission/settlement); Goal v12 added the expanded C4Spec/Social Noblesse/Olympiad/hero model; Goal v13 adds +72: Combat +36 (A6 internal four-build reference shield/blow/magic/rounding/skill-resolution refinements), Resurrect +15 (WIT/pet restore and mass-resurrection range/party), Pet +8 (ineligible-pet reward eligibility and fixed-split owner award), Social +13 (exchange cap, hero season reset/stand-by bonus); total 5117 at Goal v13. Goal v14 adds +320 declared: Effects persist-all +84, Pvp/Shots/Economy general invariants +67 (Pvp 7, Shots 32, Economy 28), and model-lean-2 +169 declared = 160 rule-mapped + 9 helper lemmas (Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 rule-mapped; 8 Pet Rat-division + 1 Economy foldl_basket_eq helpers); total 5437; 5152 rule theorem claims across 6 projects (5084 spec + 68 refinement) are bound to their claimed module crate. M0 introduced the A–E depth taxonomy and target mapping; M5 audits: baseline `tmp/c4-depth-audit-baseline.md`, final `tmp/c4-depth-audit-final.md` (task-12). `check-theorem-audits.py --check` additionally binds every rule claim in `rule-registry.json` to its owning project's `CheckAxioms.lean`. The C4Spec spec has no Aeneas extraction step; only the eight kernel pairs above are extracted/refinement-drift checked. `verification/c4/lean-assets.md` is a manual inventory, not a generated artifact; regenerate/verify counts with the commands below. Lean linter warnings across all ten projects are currently zero; `check-proofs.sh` captures each `lake build` log and fails on any source-located `warning: <file>.lean:<line>:<col>:` line (non-source Lake package notices such as ignored missing manifests are excluded), so the gate covers every `verify.sh`/CI proof job without workflow changes. No new linter suppressions were added; the existing `set_option` lines in `C4Refinement` modules are unchanged.

```bash
bash verification/check-proofs.sh c4-spec        # 5437 theorem audits
bash verification/check-proofs.sh c4-refinement  # 105 theorem audits
python3 verification/c4/check-theorem-audits.py --check
python3 verification/c4/check-coverage.py --check
node verification/c4/gen-depth-matrix.mjs --check
python3 verification/c4/check-depth.py --check
```
