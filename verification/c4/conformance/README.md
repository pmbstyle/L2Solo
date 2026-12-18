# C4 Conformance Bridge (reference to Rust)

This directory is the read-only **conformance bridge** that executes the committed C4 oracle vectors against the existing Rust implementation and records, deterministically, what passes, what fails, what is unsupported and what still has no executor. It turns the 316-rule C4 reference model into a machine-checked dashboard plus a prioritized clean-core handoff.

It answers four questions:

1. Which of the 316 `rule-registry.json` rules have an executable executor today (existing C4 Rust tests and/or conformance adapters)?
2. How many of the 103 committed oracle-vector files / 7,428 vectors are actually executed, and with what outcome?
3. Where does Rust disagree with the oracle vectors, and which rules still need a clean-core executor or a runtime harness?
4. Which stable passing rule groups are enforced as blocking in CI, while everything else stays advisory?

## Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (2026-12-18; current truth; complete/maximal; ready for Goal v15 one-pass clean-core runtime)

The conformance bridge stays read-only. Goal v14 completes and maximizes the Lean reference model and the Aeneas bridge without changing Rust runtime, data, live/save or tests; the runtime goal is Goal v15 one-pass clean-core runtime. The Goal v13 reference-perfect baseline is retained: `status: reference-perfect`, 316/316 rules + A1–A11 final, all nine readiness zero fields 0 (`semanticUnresolved`, `referenceLimitations`, `dataGaps`, `openUnresolvedDivergences`, `referenceProofDebt`, `explicitCeiling`, `C4OutOfScope`, `mediumConfidenceOpen`, `modelSyncDebt`), `referenceProofDebt` 0, `readyForRuntime: true`, `readyForGoalV14: true` (Lean-completeness readiness) and `readyForGoalV15: true` (one-pass clean-core runtime readiness); lead-decided sign-off 3/3 `policy-boundary`/`A7`/`A10`, no user sign-off. Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. The Goal v13 target summary (A6/SA/pet final targets, shop tax, Noblesse/Olympiad/Hero, policy defaults, D2-11 data closure, divergence ledger v2) is in `verification/c4/README.md`; the Lean-completeness and handoff current truth is in `verification/c4/README.md` and `verification/COVERAGE.md` §8.10. The frozen conformance adapter is unchanged and read-only.

**Lean completeness, bridges and handoff.** `verification/c4/lean-completeness-matrix.json` classifies 316/316 rules: lean-model-complete 43 / bridgeable-now 5 (all 5 bridged in Goal v14) / runtime-dependent-bridge 252 / policy 16; `pureLeanGapsRemaining` 0; `fakeBridges` 0. Bridges move 22→27 (20→25 proven, 2 runtime-equivalence; 9 refined); all 5 `bridgeable-now` rules are bridged in Goal v14 — `geodata.los`, `prototype.geodata_model`, `summon.servitor_lifecycle`, `stats.vitals_and_load` and `effect.damage_reflection` (component scope where stated). New C4Refinement modules `Reflection.lean` and `Vitals.lean` plus extended `Geodata.lean` LOS theorems carry the bridge: 105 audits across 15 modules (up from 96 audits / 13 modules; 105/105 `#print axioms`, standard axioms only, no `sorry`/`admit`, 0 warnings). C4Spec starts from 5,117 audits and adds 84 persist-all Effects theorems (buff/debuff/toggle/periodic state, remaining expiry, phase, restore order), 67 Pvp/Shots/Economy general invariants (`pvp.kill_tally`, `shot.item_grade_compatibility`, `shop.castle_tax`), 169 declared model-lean-2 second-wave general invariants (160 rule-mapped — Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 — plus 9 helper lemmas): 5,437 C4Spec audits, 5,152 rule theorem claims (5,084 C4Spec + 68 C4Refinement), 61 modules / 61 proof modules; 3 P3 pure-Lean closures preserved. 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): `RTO-01..RTO-10` cover 265 runtime-handoff + 8 resolved residual for Goal v15 one-pass clean-core runtime; `enchant.stat_scaling#1` is a handoff note outside RTO. `verification/c4/lean-to-rust-handoff.json` + `.md` is the handoff pack (Lean spec/defs, canonical constants/defaults, expected vectors, edge/invariant list, acceptance criteria, implementation notes, pass order/dependencies, blocking re-promotion plan). Runtime pass order: data/loader → combat/A6 → SA/pet → death/party/Q402/expMul/overhit → weight/shop/clan/etc → Noblesse/Olympiad/Hero → conformance/blocking re-promotion + Aeneas closure. Blocking re-promotion (after runtime alignment, adapter/conformance parity and lead approval): `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules.

**Conformance under Goal v14 (final run).** Oracle vectors: 7,428 across 103 files (+43 vs 7,385; 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); the `effects.json` `restore-filter-expired` vector is now aligned to the persisted schema (clean model keeps `debuff1`, drops `dot1`; `buff2` expired; same 5 restored keys) after the generator fix. Citations 549; blocking 75 rules PASS (`hit.blow_land`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk entries; `magic.success_rate` demoted per blocking note (frozen adapter reports a vacuous legacy-field pass; divergence magic.success_rate#1) alongside advisory `magic.resist_outcome`; data reconciliation vectors split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing C4 tests 40/40. The updated target vectors fail the frozen adapter; no new semantic findings. 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): the 10 RTO groups cover 273 rule ids (all 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components).

**Handoff.** The frozen adapter/runtime still implements prior behavior; its mismatch set is runtime-only lag, not reference findings. Goal v15 one-pass clean-core runtime implements the final target, the R-D3a-2 magic branch and the RTO groups in the handoff pass order; Goal v14 makes no Rust runtime, data or live/save change.

## Goal v13 C4 Reference Perfection (2026-12-18; historical baseline; retained historical evidence; superseded by the Goal v14 current truth above)

The conformance bridge stays read-only. Goal v13 closes reference perfection for all 316 rules and A1–A11 (`status: reference-perfect`, `readyForRuntime: true`, `readyForGoalV14: true`; lead-decided sign-off 3/3 `policy-boundary`/`A7`/`A10`, no user sign-off; all nine readiness zero fields 0) and separates the final reference target from runtime-only lag. Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. The Goal v13 target summary (A6/SA/pet final targets, shop tax, Noblesse/Olympiad/Hero, policy defaults, D2-11 data closure, formal closure, divergence ledger v2) is in `verification/c4/README.md` and `verification/COVERAGE.md` §8.9; the frozen conformance adapter is unchanged and read-only.

**Conformance under Goal v13 (final run).** Oracle vectors: 7,428 across 103 files (+43 vs 7,385; 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); citations 549; blocking 75 rules PASS (`hit.blow_land`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk entries; `magic.success_rate` demoted per blocking note (frozen adapter reports a vacuous legacy-field pass; divergence magic.success_rate#1) alongside advisory `magic.resist_outcome`; data reconciliation vectors split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing C4 tests 40/40. The updated four-build target vectors fail the frozen adapter; no new semantic findings. The 10 RTO groups cover 273 rule ids (all 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components).

**Handoff.** The frozen adapter/runtime still implements prior behavior; its mismatch set is runtime-only lag, not reference findings. Goal v14 clean-core runtime implements the final target and the R-D3a-2 magic branch. Goal v13 makes no Rust runtime, data or live/save change.

> **Historical Goal v12 snapshot (2026-12-18).** The Goal v12 section below is a historical snapshot; its counts, labels and runtime-handoff wording are superseded by the Goal v14 current truth above.

## Goal v12 C4 Reference Certainty Closure (2026-12-18; historical snapshot — superseded by the Goal v14 current truth above)

The conformance bridge stays read-only. Goal v12 finalizes every reference target (all 316 rules and A1–A11; `status: reference-complete`, `semanticUnresolved: 0`, `modelSyncDebt: 0`, `readyForRuntime: true`, `readyForGoalV14: true`) and separates reference certainty from runtime-only lag. Authority labels: `C4-public` 261 / `C4-internal-canonical` 39 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 261 / `C4-canonical-internal` 39 / `L2Solo-policy` 15 / `configurable` 1; the 36 internal labels are finalized as `C4-internal-canonical`; A7 top-level is `C4-public` / `resolved`; A10 top-level is `L2Solo-policy` / `resolved`; the three sign-off items `policy-boundary`, `A7` and `A10` are lead-decided and signed off on 2026-12-18 (no user sign-off). Rule-status tallies (resolved / runtime-handoff / data-handoff) = resolved 51 / runtime-handoff 263 / data-handoff 2. Goal v12 finalizes the 11 former default rows (craft/item data-handoff #318/#359; enchant defaults 40/66/52/54, safe 3/full-body 4, #321/#347; geodata resolved; siege #212/#334; shop tax #317; clan hall `nDay` pass-through default 7, 24 h/8-fail, static table #349; manor accounting #348; SA #329; servitor EXP-only #322/#387; resurrect.pet full-restore/WIT limit #295/#322), closes A2–A6 to final defaults, brings Noblesse/Olympiad (all three rules) into C4 scope (`C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350): Noblesse = subclass 75 + Path to a Noblesse (third-class not required), skills 325/326/327/1323–1327, items 7694/6842, Hero weapons 6611–6621 (PK-drop exempt); Olympiad = monthly 18 initial + 3/week (days 7/14/21/28), 20:00–24:00, 22 arenas, 45 s/180 s, eligible Noblesse + third-class + main class + points > 0, `min(floor(p1/3), floor(p2/3))` transfer, non-classed bonus 50, exchange > 50 @ 1000 GP/point, 1 hero/main class (match_count ≥ 5, wins ≥ 1; points then matches; exact tie → no hero; one-month status), finalizes the six Giran Arena rules as an L2Solo-policy non-C4 extension (`runtime-handoff` #332), and finalizes the 9 L2Solo-policy + 1 configurable decisions (persist-all effect expiry as L2Solo-policy `runtime-handoff` #293; configurable raid balance defaulting to raw C4 overlay with optional 0.75 flag off; preserved pet damage-share/level-penalty/overcap/15 s PvP flag policies; resolved beginner reward/QA preset/A* heuristic/bot town-travel policies).

**Conformance under Goal v12.** Existing oracle-vector files stay at 102; the vector total is 7385 after the final Goal v12 run. Conformance status = 117 pass / 17 fail / 76 unsupported / 106 not-executed; adapter = 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported; union = 3,911 / 7,385 = 52.96%. Mismatch is 17 documented-divergence rules / 102 vectors with 0 new-finding; crosswalk is 19 entries / 12 explained runtime-lag / 2 unsupported; existing C4 Rust tests are 40/40; blocking is 79 rules PASS (`magic.resist_outcome` remains advisory with crosswalk explanation; re-promote only after the Goal v14 clean-core runtime/adapter passes 14/14 with zero fail/unsupported plus lead approval). Formal proof debt is separate: 19 bridged (17 proven, 2 partial), 9 refined, 13 post-runtime proof-debt items, 3 pure-Lean bridgeable follow-ups; `C4Refinement` 68 audits / 10 modules; `C4Spec` 5045 audits and 4742 rule claims. Reference-model counts (citations 547; divergences 417 across 224 rules and 29 decisions; coverage 377 rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316) are tracked in the the reference registry reference docs (`verification/c4/README.md`, `reference-arbitration.md`, `gap-report.md`).

**Handoff.** The frozen adapter/runtime still implements pre-v12 behavior; its 17 mismatch rules / 102 vectors are runtime-only lag, not reference findings. Goal v14 clean-core runtime implements the final target and the R-D3a-2 magic branch. Goal v12 makes no Rust runtime, data or live/save change.

## Non-overlap with the reference registry and frozen boundaries

- **The reference registry owns reference truth.** This bridge only *reads* `verification/c4/rule-registry.json`, `verification/c4/oracle-vectors/**`, `verification/c4/reference-divergences.json` and `verification/c4/citations.json`. It never edits oracle vectors, expected values, registry rows, citations, divergences, Lean specs or runtime/data code.
  - If an adapter fails a vector, that is a **handoff finding** for the reference registry / the owning implementation, not permission to change the expected value. Confirmed mismatches are listed in `handoff.md`; adjudication belongs to the reference ledger and the relevant Rust owner.
- **No runtime or data changes.** Adapters call existing pure Rust functions from dependency crates; they do not add behavior, SQLite queries, world state or new domain logic.
- **No edits to existing workflows.** CI lives in a new path-filtered `.github/workflows/c4-conformance.yml`; `c4-verification.yml`, `lean-verification.yml` and `pr-checks.yml` are untouched.
- **Mapping is curated separately** in `existing-test-coverage.json` + `gen-conformance-mapping.mjs`; this bridge consumes `mapping.json` rather than re-deriving rule classification.

## Architecture

```text
verification/c4/rule-registry.json  (316 rules)        verification/c4/oracle-vectors/*.json (103 files, 7,428 vectors)
        |                                                          |
        v                                                          v
gen-conformance-mapping.mjs                              crates/l2-c4-conformance (Rust adapters)
  + existing-test-coverage.json                            cargo run -q -p l2-c4-conformance -- --out adapter-results.json
  + adapter list / adapter-results.json                        |
        |                                                      v
        v                                             adapter-results.json   (tracked, deterministic)
   mapping.json / mapping.md  (tracked, deterministic)
        |                                                      |
        |      cargo test -p l2-server --test c4_*             v
        |      -> existing-test-results.json  (tracked, deterministic)
        |                      |                               |
        +----------------------+-------------------------------+
                               v
                  gen-conformance-report.mjs
                    inputs: mapping.json + adapter-results.json + existing-test-results.json
                            + blocking-rules.json + handoff-notes.md
                            + reference-divergences.json (read-only) + divergence-crosswalk.json
                            + model-corrections.json (lead decisions)
                    outputs: conformance-report.json, conformance-report.md, handoff.md
                               |
                               v
                  run-conformance.mjs (orchestrator)
                    --advisory (default) / --write / --check / --blocking
                    --skip-tests / --skip-adapters / --target-dir
```

### Components

| File | Role |
| --- | --- |
| `gen-conformance-mapping.mjs` | Builds `mapping.json`/`mapping.md` from the rule registry, oracle vectors, curated existing-test coverage and the adapter list. `--write` / `--check`; deterministic. |
| `existing-test-coverage.json` | Curated map of the six existing C4 Rust test binaries and their 40 tests to rule ids / corpus / fixtures / oracle files; oracle tests record `vectorsByRule` (actually executed vectors per rule, summing to `vectors`). |
| `crates/l2-c4-conformance/` | Rust harness: `--list-supported` and oracle-vector runner. Each adapter is `fn(&Value) -> Outcome` over one oracle vector. |
| `run-conformance.mjs` | Orchestrator: runs the existing C4 Rust tests, runs the adapter runner, invokes the mapping generator, invokes the report generator and enforces the blocking gate. |
| `gen-conformance-report.mjs` | Deterministic report/dashboard/handoff generator; `--write` / `--check`. |
| `blocking-rules.json` | Hand-maintained stable pass-group list (`rules` array) for the blocking gate. Ships with the 75-rule stable pass group (Goal v14 retains the Goal v13 75-rule list derived from the Goal v12 79-rule list: the Goal v12 79-rule list minus `hit.blow_land`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk entries, and `magic.success_rate` demoted per blocking note for a vacuous legacy-adapter pass; data reconciliation vectors are split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`; see policy below); promote only via the documented policy. |
| `divergence-crosswalk.json` | Hand-maintained triage crosswalk: maps a rule to `explained` (documented divergence explains current mismatches), `new-finding` (divergence does not explain them / not in reference-divergences) or `unsupported` (adapter limitation), with divergence ids, optional tracking `issue` URL and a note. Triage only; never edits reference entries. |
| `model-corrections.json` | Lead decisions D-01..D-11 status table + `ruleIndex` (pending model correction / follow-up / open state). Reports mark pending rules **pending model correction — do not treat current model as final** and block their promotion; in the current baseline no pending/follow-up/open decisions remain (D-01..D-10 final/resolved/no-change; D-11 resolved). Hashed in provenance. |
| `handoff-notes.md` | Hand-editable lead notes (present as baseline snapshot); embedded verbatim in `handoff.md` under Lead notes without breaking drift checks. Not auto-created by `--write`. |
| `mapping.json`, `mapping.md` | Generated mapping artifacts: per-rule `conformanceClass`, executor, vectors, files, handoff priority; class/domain totals. |
| `adapter-results.json` | Generated adapter execution result (from the Rust runner). Tracked, deterministic; do not hand-edit. |
| `existing-test-results.json` | Generated parse of the six existing C4 Rust test binaries. Tracked, deterministic; do not hand-edit. |
| `conformance-report.json`, `conformance-report.md` | Generated dashboard, failures, unsupported summary, coverage, blocking gate and machine-readable per-rule results. |
| `handoff.md` | Generated clean-core handoff draft: state at final regeneration, mismatch candidates split into documented divergences vs new findings, adapter limitations (unsupported), rules without executor by priority/class, known-divergence pointer, runtime-path harness needs, prioritized list and Lead notes. |
| `.github/workflows/c4-conformance.yml` | New path-filtered CI workflow: existing tests + advisory report + blocking gate + freshness check + artifact/summary. |

## Vocabulary

### Conformance class (`mapping.rules[].conformanceClass`)

| Class | Meaning |
| --- | --- |
| `vector-executable` | Rule has oracle vectors and an executable Rust path: existing fixture/oracle tests and/or a conformance adapter. |
| `known-divergence` | Rule is recorded as a known reference divergence; authoritative entries live in `verification/c4/reference-divergences.json` (do not duplicate them). |
| `uncovered` | Pure-core implementation and/or oracle vectors exist, but neither existing Rust tests nor an adapter cover the rule. |
| `runtime-path` | No pure-core executor; semantics live in runtime state (SQLite, world/actor/network, wall-clock/IO) and need a runtime harness or kernel extraction. |
| `data-only` | Data/content rule: reference tables, records or schema invariants, not executable from oracle vectors. |
| `model-only` | Lean/model evidence only; no executable Rust oracle-vector executor. |

### Handoff priority (`mapping.rules[].handoffPriority`)

`P0` (highest), `P1`, `P2`, `none`. Priority is assigned by the mapping generator and reviewed by the lead. `none` means no clean-core handoff is currently requested; it does not imply the rule is executed. Every rule starts advisory.

### Execution status (computed by the report, `rules[].status`)

| Status | Meaning |
| --- | --- |
| `pass` | At least one executor ran with no failures/unsupported vectors: adapter supported > 0 with fail = 0 and unsupported = 0, and/or linked existing tests passed. |
| `fail` | An adapter vector failed, or a linked existing C4 test failed. |
| `unsupported` | No failure, but the adapter reported one or more unsupported vectors for the rule. Rules where **all** adapter vectors are unsupported are marked all-unsupported (adapter-shape limitation; not executable). |
| `not-executed` | No executor result: neither adapter execution nor a linked existing-test result. |

`executed` in per-class/per-domain **rule** tables means a rule has an executor result (adapter handled > 0 or a linked existing test result was found). `notExecuted` is the complement. This is a rule count, not a vector count: rules can have unsupported adapter results while 3,416 oracle vectors have an adapter verdict.

### Oracle-vector coverage vocabulary

Oracle vectors are the 7,428 committed vectors in 103 files under `verification/c4/oracle-vectors/`. The runner distinguishes three different things; do not conflate them:

| Term | Runner field | Meaning |
| --- | --- | --- |
| adapter-handled (incl. unsupported) | `executed`, `totals.executed` | Vectors handed to Rust adapters. Includes Unsupported outcomes. **Never** call this a verdict or coverage count. |
| adapter supported (pass+fail) | `supported`, `totals.supported` | Vectors that received an adapter verdict: pass or fail. This is the adapter coverage numerator. |
| pass / fail / unsupported | `pass`, `fail`, `unsupported` | Adapter verdict breakdown. Handled = supported + unsupported; supported = pass + fail. |
| existing oracle tests executed | `existingTests`, `oracleVectorsExecutedByExistingOracleTests` | Rule vectors **actually executed** by existing oracle-corpus tests: `mapping.rules[].executor.oracleVectorsExecutable` (sum of `existing-test-coverage.json` `vectorsByRule`), gated on those oracle-corpus tests actually running in `existing-test-results.json`. File-level vectors in linked oracle files are `oracleVectorsFileLevel` (626 current baseline vs 549 executed after test filtering/audit subsets). Fixture-corpus tests execute fixtures and count 0 oracle vectors. Reported separately. |

- Coverage percentages use **adapter supported / total** (e.g. 3,392 / 7,428 = 45.67%) and **existing oracle executed / total** (e.g. 549 / 7,428 = 7.39%; file-level linked vectors 626) separately; percentages never use adapter-handled (4,306 / 7,428 = 57.97% handled, including Unsupported outcomes).
- **Overlap is explicit.** Rules can have both adapter-supported and existing-oracle-covered vectors (in the baseline: 2 rules / 54 vectors). Adapter supported + existing executed is therefore **not** treated as additive when overlap rules exist.
- **Combined union bounds.** Per rule: `lower = max(adapter supported, existing oracle executed)` and `upper = min(total, adapter supported + existing executed)`. Summing per rule gives `union.lowerBound` and `union.upperBound`; they are exact when no rule mixes partial existing coverage with adapter verdicts (baseline: 3,887..3,887 = 52.33%, exact at rule level; 3,392 + 549 - 54 overlap = 3,887). Report/search text states at least '>=45.67% of oracle vectors have an adapter verdict; existing tests additionally execute 549 oracle vectors at vector level (7.39%; 626 file-level)'.
- `notExecuted` rules and unsupported-only rules are not counted as adapter-supported coverage.
- **All-unsupported adapter rules** (33 in the current baseline; 643 vectors) produced no pass/fail verdict: they are adapter-shape limitations and are never adapter-executable or blocking candidates. Mapping reclassifies them away from `vector-executable` unless an existing Rust test covers the rule: in the current baseline 29 fall through to known-divergence/uncovered/runtime-path, while `exp.experience_table`, `exp.kill_pipeline_rounding`, `exp.party_shares` and `exp.party_valid_cutoff` stay `vector-executable` only through their existing fixture tests (their adapters are all-Unsupported). All 31 stay visible under Unsupported vectors in report/handoff, split into existing-test-executable vs not-executable-by-current-harness.

### Advisory vs blocking

- **Advisory** (default): every mapped rule not listed in `blocking-rules.json`, plus all adapter vector mismatches, unsupported vectors, uncovered/handoff/runtime-path/model-only/data-only/known-divergence items. Advisory results are reported in the dashboard and uploaded as a CI artifact but never fail the workflow.
- **Blocking**: the six existing C4 Rust conformance test binaries (also run by `pr-checks.yml`) and every rule id listed in `blocking-rules.json`. `--blocking` fails when an existing test fails, the existing-test run is incomplete, or a listed rule has a failing/unsupported vector or no passing executor result.

### Mismatch cross-reference and model-correction vocabulary

Adapter failures (mismatch candidates) and unsupported vectors are cross-referenced read-only against `verification/c4/reference-divergences.json` (reference registry) and `divergence-crosswalk.json`:

| Assessment | Meaning |
| --- | --- |
| `documented divergence (confirm; not new)` | A recorded divergence id matches the rule and is assessed (or defaults) as explaining the current mismatches. Confirm; not a new finding. |
| `not explained by documented divergence(s) -> new handoff/issue candidate` | The rule has recorded divergence id(s), but a crosswalk `new-finding` entry records that they do not explain the current mismatches. Treat as a new conformance finding. |
| `not in reference-divergences (new) -> handoff/issue candidate` | No divergence entry matches the rule id at all. Treat as a new finding against the reference registry reference truth. |
| `adapter limitation (not a mismatch)` | Unsupported vector: an adapter was selected but could not execute that vector shape against the pure kernel. Never counted as a mismatch candidate. |

New findings carry a `trackingIssue` (public issue URL from `divergence-crosswalk.json` `issue`; e.g. TON14/L2Solo#365..#371 in the findings baseline, resolved in Round 10) when the lead has filed one; otherwise the handoff says none yet. `divergence-crosswalk.json` entries are triage only: `verdict` is `explained`, `new-finding` or `unsupported`, plus `divergenceIds`, optional `issue` and a `note`. Rules absent from the crosswalk fall back to rule-level matching against `reference-divergences.json`; such matches are labelled documented (confirm) by default. Unapplied/stale crosswalk entries are listed in the report and warned about.

The `Model correction` flag comes from `model-corrections.json`: `pending model correction — do not treat current model as final` (none in the current baseline: pending count 0; D-01..D-11 are final/resolved/no-change after the Goal v8/v9 reference closures and the Goal v10 target freeze), `follow-up / model wording check` (none: D-07 exp_mul and D-09 overhit closed in Goal v8; Goal v9 closes the D-07 pet fixed-split EXP+SP expMul parity with frozen pre-cutover runtime EXP-only as parity divergence #322/#387), `open limitation / question` (none: D-03, D-04 and D-11 closed in Goal v8). Historical Goal v12 reference-certainty baseline (Goal v14 current baseline: see the Goal v14 section above and `verification/c4/README.md`): 102 files / 7385 vectors; status 117 pass / 17 fail / 76 unsupported / 106 not-executed; adapter 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported; union 3,911 / 7,385 = 52.96%; mismatch 17 documented-divergence rules / 102 vectors with 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag rules / 2 unsupported rules; blocking 79 PASS; existing tests 40/40; conformance classes and full breakdown are in `conformance-report.json`. Goal v11 synced the MSD-01..MSD-03 target models and vectors (manor C4 accounting; block-first conditional shield perfect block; magic crit-before-resist with full-failure base 1 and half x0.5) and the runtime-target matrix records the model-sync debt as resolved and runtime targets ready-for-runtime; the frozen adapter/runtime still implements the pre-v11 behavior, so the target-vector mismatches stay documented frozen-runtime handoffs (17 rules / 102 vectors; `magic.resist_outcome#1`, issues #293/#348). Reference-model counts (C4Spec audits/claims, citations, divergences) are tracked in the the reference registry reference docs (`verification/c4/README.md`, `reference-arbitration.md`). Pending rules (if a future decision sets one) are excluded from blocking; listing one in `blocking-rules.json` fails the gate.

## Running locally

Prerequisites: Node.js **22+** (no new npm dependencies; scripts use only `node:fs`, `node:path`, `node:crypto`, `node:child_process`, `node:url`), Rust stable with Cargo, Python 3 only for other C4 verification scripts (not needed here).

From the repository root:

```bash
# Full pipeline: run existing C4 Rust tests, run adapters, regenerate mapping + report + handoff
node verification/c4/conformance/run-conformance.mjs --advisory

# Enforce blocking group after writing artifacts (exit 1 on blocking violation)
node verification/c4/conformance/run-conformance.mjs --blocking

# Verify mapping/report/handoff are byte-exact with tracked inputs (no cargo, no writes)
node verification/c4/conformance/run-conformance.mjs --check
node verification/c4/conformance/run-conformance.mjs --check --blocking

# Fast local report refresh: reuse tracked test results (and optionally adapter results)
node verification/c4/conformance/run-conformance.mjs --skip-tests --advisory
node verification/c4/conformance/run-conformance.mjs --skip-tests --skip-adapters --advisory
```

Useful options:

| Flag | Effect |
| --- | --- |
| `--advisory` | Default mode. Run pipeline, write artifacts; exit 0 on vector mismatches/unsupported; non-zero only on infrastructure/parse errors. |
| `--write` | Explicit alias of the writing pipeline (no blocking enforcement). |
| `--blocking` | Run pipeline, write artifacts, then exit 1 on blocking violations (existing test failure/incomplete run, or a blocking rule failing/unsupported/missing executor result). |
| `--check` | Cargo-free verification that mapping/report/handoff match tracked inputs. Combine with `--blocking` to enforce the blocking group from the verified report. |
| `--skip-tests` | Reuse `existing-test-results.json` instead of running `cargo test`. |
| `--skip-adapters` | Reuse `adapter-results.json` instead of running the Rust adapter runner. |
| `--target-dir <dir>` | Set `CARGO_TARGET_DIR` for cargo commands. Default: `CARGO_TARGET_DIR` env; else the sibling main checkout's `server/target` when running from a linked worktree and present, or `<repo>/target` when present (local cache convenience); else cargo's `./target` (CI). |

Exit codes: `0` success/advisory, `1` drift or blocking violation, `2` infrastructure/parse/configuration error.

Direct generator invocations (useful for debugging):

```bash
node verification/c4/conformance/gen-conformance-mapping.mjs --write
node verification/c4/conformance/gen-conformance-mapping.mjs --check
node verification/c4/conformance/gen-conformance-report.mjs --write
node verification/c4/conformance/gen-conformance-report.mjs --check
```

`gen-conformance-mapping.mjs` accepts `--adapters-file <json>` (either the `--list-supported` shape or `adapter-results.json`); otherwise it uses `verification/c4/conformance/adapter-results.json` when present and falls back to `cargo run -q --locked -p l2-c4-conformance -- --list-supported` (inheriting `CARGO_TARGET_DIR`).

`gen-conformance-report.mjs` accepts `--mapping`, `--adapter-results`, `--existing-test-results`, `--blocking-rules`, `--out-json`, `--out-md`, `--handoff`, `--handoff-notes`, `--reference-divergences`, `--divergence-crosswalk` and `--model-corrections` overrides for isolated experiments.

## Tracked artifacts and exact `--check` semantics

Tracked generated artifacts (deterministic; do not hand-edit; regenerate with `run-conformance.mjs --write` and commit):

| Artifact | Generated by | Notes |
| --- | --- | --- |
| `mapping.json`, `mapping.md` | `gen-conformance-mapping.mjs --write` | 316-rule mapping, classes, executors, vectors/files, handoff priorities, class/domain totals |
| `adapter-results.json` | Rust `l2-c4-conformance` runner | Per-rule adapter outcomes (executed/supported/pass/fail/unsupported), failures[], unsupported[], totals; sorted/deterministic |
| `existing-test-results.json` | `run-conformance.mjs` (cargo test parse) | Six C4 Rust test binaries, sorted tests/statuses, totals, cargoExitCode |
| `conformance-report.json`, `conformance-report.md` | `gen-conformance-report.mjs --write` | Dashboard, mismatch analysis, failures, unsupported, coverage, handoff data, blocking gate, provenance |
| `handoff.md` | `gen-conformance-report.mjs --write` | Clean-core handoff draft + Lead notes embedded from `handoff-notes.md` |

Tracked hand-maintained inputs: `existing-test-coverage.json`, `blocking-rules.json`, `divergence-crosswalk.json`, `model-corrections.json`, `handoff-notes.md`, and the scripts/README in this directory. Read-only reference inputs owned by the reference registry: `verification/c4/rule-registry.json`, `verification/c4/oracle-vectors/**`, `verification/c4/reference-divergences.json`, `verification/c4/citations.json`.

Exact `--check` semantics (`run-conformance.mjs --check` and `gen-conformance-report.mjs --check`):

- **Cargo-free, read-only**: no cargo/test/adapter execution and no file writes. `run-conformance.mjs --check` runs `gen-conformance-mapping.mjs --check` then `gen-conformance-report.mjs --check`.
- `gen-conformance-mapping.mjs --check` validates 316 rules/class vocabulary/non-empty reasons/oracle counts against disk, resolves the adapter list from `adapter-results.json` (cargo-free when present) and verifies that tracked `mapping.json` and `mapping.md` are byte-identical to the regenerated output.
- `gen-conformance-report.mjs --check` requires `mapping.json`, `adapter-results.json`, `existing-test-results.json` (missing input -> exit 2), reads `blocking-rules.json`, `verification/c4/reference-divergences.json`, `divergence-crosswalk.json`, `model-corrections.json` and `handoff-notes.md` when present, recomputes `conformance-report.json`, `conformance-report.md` and `handoff.md` in memory and compares each with the tracked file byte-for-byte. Any missing or out-of-sync output -> DRIFT message and exit 1.
- **Input / cross-file validation**: report generation also fails with exit 2 on oracle file/vector count drift between `mapping.json` and `adapter-results.json`, missing/extra rule rows, or inconsistent totals in `adapter-results.json` / `existing-test-results.json`.
- **Does not require a clean git tree** and does not inspect git state; only the listed inputs and the three report outputs are compared. (The CI freshness step separately checks that artifacts regenerated by the advisory run match the committed files.)
- **`--check --blocking`** performs the drift check above and then enforces the blocking gate from the verified `conformance-report.json`: exit 1 if any existing C4 Rust test failed or the existing-test run is incomplete, or if any rule in `blocking-rules.json` has a failing/unsupported vector or no passing executor result. It never reruns cargo.
- **Exit codes**: `0` in sync (and blocking pass when requested), `1` drift or blocking violation, `2` missing/invalid input or infrastructure error.

## How results, dashboard and handoff are produced

1. **Existing C4 Rust tests (blocking group).** `run-conformance.mjs` runs:

   ```bash
   cargo test --locked -p l2-server --test c4_parity_vectors --test c4_reference_vectors --test c4_death_oracle_vectors --test c4_damage_modifier_oracle_vectors --test c4_world_oracle_vectors
   ```

   It parses the cargo `Running tests/<binary>.rs (...)` headers and the plain `test <name> ... ok|FAILED|ignored` lines, sorts binaries/tests deterministically and writes `existing-test-results.json` (`binaries[]`, `totals`, `cargoExitCode`). A failing test is recorded as data, not an infra error; missing/unparseable output is an infra error (exit 2).
2. **Adapters.** `cargo run -q --locked -p l2-c4-conformance -- --out verification/c4/conformance/adapter-results.json` executes every vector whose rule has a registered adapter and writes `{schemaVersion, tool, vectorsDir, files, totals, rules[], failures[], unsupported[]}`. Per-rule rows carry `executed` (adapter-handled, **including unsupported**), `supported` (= `pass + fail`, vectors with a verdict), `pass`, `fail`, `unsupported`, `hasAdapter`; `totals` carry `executed`, `supported`, `rulesWithAdapterExecution`, `rulesWithAdapter` and verdict sums. The runner exits 0 even with vector failures/unsupported (only `--strict` turns failures into exit 1); the orchestrator enforces the blocking gate separately.
3. **Mapping.** `gen-conformance-mapping.mjs --write` consumes the registry, oracle vectors, existing-test coverage and the supported adapter list (from `adapter-results.json`, validated against the runner), validates 316 rules and writes `mapping.json` + `mapping.md`.
4. **Report + dashboard + handoff.** `gen-conformance-report.mjs --write` joins `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json` and optional `handoff-notes.md`:
   - `conformance-report.json`: provenance hashes (including `reference-divergences.json`, `divergence-crosswalk.json`, `model-corrections.json`, `handoff-notes.md`), summary, advisory/blocking groups, model-corrections decisions/pending rules, mismatch analysis (documented divergences vs new findings, per-vector assessment, divergence ids and tracking issues), by-class and by-domain tables, oracle coverage (adapter-handled vs adapter-supported vs existing-oracle vs union bounds), existing-test results, adapter results, sorted mismatch candidates, unsupported summary with related divergence ids and all-unsupported visibility, uncovered/handoff data, blocking gate, warnings and per-rule results.
   - `conformance-report.md`: human-readable dashboard tables (provenance, overall summary, advisory vs blocking, model correction status with D-01..D-11 and pending/follow-up/open flags, by class, by domain, mismatch candidates and divergence cross-reference, oracle coverage, existing tests, adapter results, failure lists with assessment/tracking issue/model flag, unsupported summary, uncovered/handoff, blocking gate, limitations).
   - `handoff.md`: clean-core handoff draft with (0) snapshot + model correction status (D-01..D-11, pending/follow-up/open flags; no pending rules in the current baseline — D-01/D-08 final in conformance), (1) state at final regeneration and mismatch candidates split into documented divergences (confirm; not new), new conformance findings (new handoff/issue candidates with tracking issues), all per-vector mismatch details with divergence ids and model flags, existing test failures and unsupported adapter limitations, (2) rules without executor/test grouped by handoff priority and class with model flags, (3) known-divergence list by reference to `reference-divergences.json` without duplicating entries, (4) runtime-path rules and what the harness would need, (5) prioritized clean-core handoff list, and (6) Lead notes embedded from `handoff-notes.md`.

### Lead notes and handoff finalization

`handoff.md` is generated and covered by `--check`. To add manual analysis or finalize priorities without breaking drift checks, create `verification/c4/conformance/handoff-notes.md` (optional, tracked, hand-editable). Its contents are embedded verbatim under `## Lead notes`; the file is absent by default and `--write` never creates it. Regenerate with `run-conformance.mjs --write` (or `gen-conformance-report.mjs --write`) after editing notes. `handoff-notes.md` is hashed as a report input.

## How to add an adapter

Adapters live in `crates/l2-c4-conformance/src/adapters/d1.rs` ... `d8.rs`; `adapter_for(rule)` resolves the owning module. Add a function only when an existing pure Rust function can reproduce the vector outcome:

1. Pick an oracle vector in `verification/c4/oracle-vectors/` and confirm its `ruleId` and the pure Rust function(s) in the dependency crates (`mapping.json` -> `rustImpl.pureCore` is the map).
2. Implement/register the adapter in the matching domain module: return `Some(vector_fn)` from `adapter(rule)` for that `ruleId`. Signature: `fn(&serde_json::Value) -> Outcome` (`Outcome::Pass`, `Outcome::Fail(String)`, `Outcome::Unsupported(String)`).
   - Read `inputs` and compare against `expected`; **never recompute expected values from Rust**. Use the helpers in `src/lib.rs` (`cmp_i`, `cmp_f`, `finish`, ...).
   - Return `Outcome::Unsupported` when the vector shape is outside the pure function or dependency-crate boundary; do not panic.
   - No runtime, SQLite, world-state, reference or expected-value edits. No new dependencies outside the existing crate list.
3. Run the runner and inspect failures:

   ```bash
   cargo run -q -p l2-c4-conformance -- --list-supported
   cargo run -q -p l2-c4-conformance -- --out verification/c4/conformance/adapter-results.json
   ```

4. Regenerate all tracked artifacts with `node verification/c4/conformance/run-conformance.mjs --write` (or `cargo test` first, then `--skip-tests --advisory`). The mapping generator picks the rule up automatically from `adapter-results.json`; the report/handoff update.
5. Add/adjust regression coverage in the existing C4 Rust tests if a pure kernel is already covered there; do not weaken or delete assertions to make a rule pass.
6. If the adapter reveals a mismatch or unsupported vectors, check `handoff.md` section 1: the report already cross-references `reference-divergences.json`; record triage (explained vs new finding) in `divergence-crosswalk.json` if the rule has a recorded divergence that does not fit, and let the lead file any new issue. Do not edit `reference-divergences.json` or oracle vectors from this bridge.
7. Commit the adapter change together with regenerated `adapter-results.json`, `existing-test-results.json` (if test list changed), `mapping.json/md`, `conformance-report.json/md` and `handoff.md`.

Adapters that return `Unsupported` are not failures: the rule is reported under Unsupported vectors and stays advisory. Never promote such a rule to blocking.

## Blocking rule promotion policy

`blocking-rules.json` is hand-maintained:

```json
{
  "schemaVersion": 1,
  "note": "...",
  "rules": ["rule.id", "..."]
}
```

Policy:

1. **Advisory first.** Every rule starts advisory; adapter mismatches, unsupported vectors and uncovered/runtime-path/model-only/data-only/known-divergence rules are always advisory.
2. **Promote stable pass groups.** Conservative candidate filter: `hasAdapter && supported > 0 && fail == 0 && unsupported == 0`, excluding pending-model-correction rules (none; pending count 0), follow-up/open lead-decision rules (none remaining in the current baseline: D-01..D-11 are final/resolved/no-change; D-10 Strong Type is publicly resolved and its rules stay advisory only because their adapters still report unsupported vectors), and all-unsupported adapter rules (`supported == 0`). Pending/follow-up/open rules may pass now but their model/vectors or policy status can change; promote only after the lead closes those decisions. Add a rule id (or a cohesive sorted group) to `blocking-rules.json` only after it has passed consistently across conformance runs; the lead approves the final list.
3. **Regenerate.** After editing `blocking-rules.json`, run `node verification/c4/conformance/run-conformance.mjs --blocking` (or `--advisory` then `--check --blocking`) so `conformance-report.json/md` and `handoff.md` record the new blocking group and provenance hash. `--check` will fail until the report reflects the new list.
4. **Enforcement.** `--blocking` fails when any listed rule has a failing vector, an unsupported vector, or no passing executor result; or when any existing C4 Rust conformance test failed or the test run is incomplete; or when a listed rule is marked pending model correction. Unknown rule ids fail as configuration errors.
5. **Demotion.** If a blocking rule regresses or an adapter/vector is withdrawn, remove it from `blocking-rules.json` (or fix the implementation) and regenerate; keep the list minimal and auditable.

The Goal v14 shipped list retains the Goal v13 **75** rules: the Goal v12 79-rule list minus `hit.blow_land`, `resurrect.mass` and `resurrect.pet` demoted with crosswalk entries because the updated four-build target vectors fail the frozen adapter, and `magic.success_rate` demoted per blocking note because the frozen adapter reports a vacuous legacy-field pass (divergence magic.success_rate#1); `magic.resist_outcome` remains advisory; data reconciliation vectors are split to `d2-reconciliation.json` under non-blocking `shop.price_resolution`. The Goal v12 79-rule list was: **79** rules: the 82-rule Stage-0 list minus three rules.

## CI workflow (`c4-conformance.yml`)

One job `c4-conformance` on `ubuntu-latest` (timeout 30 min), triggered on `pull_request` for `crates/**`, `Cargo.toml`, `Cargo.lock`, `data/**`, `verification/c4/**`, `.github/workflows/c4-conformance.yml`; plus `workflow_dispatch`. Permissions: `contents: read`. Node 22, Rust stable, `Swatinem/rust-cache@v2`.

Steps:

1. **Setup** — checkout, Node 22, Rust stable, cargo cache.
2. **Build conformance harness** — `cargo build --locked -p l2-c4-conformance`.
3. **Run conformance report (advisory)** — `node verification/c4/conformance/run-conformance.mjs --advisory` with `continue-on-error: true`. This single pipeline runs the six existing C4 Rust test binaries once (`cargo test --locked -p l2-server --test c4_*`), runs the adapter runner, regenerates `existing-test-results.json`, `adapter-results.json`, `mapping.json/md`, `conformance-report.{json,md}` and `handoff.md`. Advisory mode exits 0 on vector mismatches/unsupported; an infrastructure/parse failure or cargo-test failure still fails the job via the next steps.
4. **Enforce stable pass groups (blocking)** — `node verification/c4/conformance/run-conformance.mjs --check --blocking`. Cargo-free: verifies the artifacts written by the advisory step are byte-exact with the tracked inputs and enforces the blocking gate from the verified report (79 rules + existing C4 test results).
5. **Verify advisory run and tracked conformance artifacts (blocking)** — fails if the advisory step outcome is not `success` (infrastructure/parse error, not mismatches), then checks `git status --porcelain -- verification/c4/conformance/`: fails if the freshly generated tracked artifacts differ from the committed ones (stale report/mapping/adapter/test results); the error prints the regenerate command.
6. **Write conformance report summary** (`if: always()`) — appends `conformance-report.md` to `$GITHUB_STEP_SUMMARY`.
7. **Upload conformance report artifact** (`if: always()`) — uploads `conformance-report.json`, `conformance-report.md`, `handoff.md`, `mapping.json/md`, `adapter-results.json`, `existing-test-results.json`, `divergence-crosswalk.json`, `model-corrections.json`, `blocking-rules.json`, `handoff-notes.md` as `c4-conformance-report`.

Existing C4 Rust tests run **once** inside the advisory pipeline; the blocking step enforces their recorded results from the verified report (failures make the job fail even though the advisory step is `continue-on-error`). Mismatches, unsupported vectors, uncovered/runtime-path items and all non-listed rules are advisory (shown in the dashboard/artifact, never red); only the existing C4 Rust tests, rules listed in `blocking-rules.json`, and artifact freshness are blocking.

## Determinism and provenance

- **No timestamps, no machine paths, no tool versions** in tracked artifacts; provenance is content hashes only. Explicit baseline labels (e.g. the develop baseline commit at snapshot time) appear only as prose in `handoff-notes.md` / `model-corrections.json` / baseline notes, never as provenance fields. Re-running with the same inputs produces byte-identical files; `--check` compares bytes for `mapping.json/md`, `conformance-report.json/md` and `handoff.md`.
- Provenance is content-addressed: `conformance-report.json.provenance.inputs` records the SHA-256 and byte size of `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json` (or `null` when absent), `handoff-notes.md`, `verification/c4/reference-divergences.json`, `divergence-crosswalk.json` and `model-corrections.json` (or `null` when absent). The same hashes appear in the report dashboard and `handoff.md`.
- Deterministic ordering: mapping rules by domain+ruleId; report arrays sorted (binaries, tests, failures, unsupported, handoff groups preserve mapping order, classes/domains fixed order); JSON is 2-space indented with a trailing newline; percentages rounded to 2 decimals without locale formatting.
- `existing-test-results.json` sorts binaries by target name and tests by name, so cargo's parallel test execution order and timings never leak in.
- Do not hand-edit generated artifacts (`adapter-results.json`, `existing-test-results.json`, `mapping.json/md`, `conformance-report.json/md`, `handoff.md`). Edit inputs/code, run `run-conformance.mjs --write`, and commit the result. Hand-editable inputs are `blocking-rules.json`, `divergence-crosswalk.json`, `model-corrections.json`, `handoff-notes.md` and `existing-test-coverage.json`.

## Limitations

- **Read-only bridge, not a proof.** Passing oracle vectors show agreement on committed cases only; formal guarantees remain in the Lean/refinement pipelines (`c4-verification.yml`, `lean-verification.yml`).
- **Advisory does not mean correct.** `model-only`, `data-only`, `known-divergence`, `uncovered` and `runtime-path` rules are not executed by oracle vectors and remain handoff items.
- **Divergence cross-reference is triage, not adjudication.** Matching uses rule ids from `reference-divergences.json` plus explicit `divergence-crosswalk.json` verdicts. The crosswalk is hand-maintained: a new mismatch on a rule with a recorded divergence defaults to documented (confirm; not new) until the lead records a `new-finding` verdict, and a `new-finding` mismatch still needs an issue filed by the lead. Crosswalk entries with no current mismatch/unsupported vectors are reported as unapplied/stale.
- **Model-corrections status is a baseline snapshot.** `model-corrections.json` records lead decisions D-01..D-11. Pending state is **data-driven**: a decision is pending iff its `status` contains `pending model correction` and `doNotTreatAsFinal` is `true` (the validator requires both to agree; no decision id is hardcoded). In the current Goal v14 baseline D-01..D-10 are final/resolved/no-change and D-11 is resolved; pending count is 0 and no advisory follow-up/open decisions remain. Baseline is the Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization state (reference-perfect, ready for Goal v15 one-pass clean-core runtime); the Goal v13/Goal v12 closures are historical baselines; the refresh runbook below is retained for future model corrections.
- **Documented-gap classifier.** `known-divergence` requires an empty `rustImpl.pureCore` and at least one documented reference/gap class (`reference_divergence`, `implementation_gap` or `runtime_gap`) in the rule's `knownDivergences`. PR #473 arbitration moved several entries to `runtime_gap`/`unresolved_authority`; rules with a documented `runtime_gap` (e.g. `pet.death_loss`, `pet.owner_share`, `event.seven_signs_festival_kill`) remain `known-divergence` rather than `runtime-path` because the gap is a missing/divergent runtime domain, not a headless-harness target.
- **Existing oracle coverage is a curated mapping.** Each oracle test records `vectorsByRule` in `existing-test-coverage.json` (actually executed vectors per rule; sums to the test's `vectors`). `oracleVectorsExecutable` sums `vectorsByRule`; `oracleVectorsFileLevel` is the rule vector count in the linked oracle files before filtering/audit subsets. Goal v14 run: 549 existing-oracle executed (7.39%; 626 file-level; overlap 54); e.g. `karma_death_wash_vectors_match_rust` reads `karma-exp-wash.json` (16 file vectors) but executes only the 2 `path=death_exp_loss` vectors; `data_audit_vectors_are_consistent_with_loaded_data` executes 4 audit vectors attributed per rule (1 stats / 2 target / 1 pvp); `warehouse_capacity_vectors_match_server_pure_limits` executes all 48 `warehouse.capacity` vectors via public `l2_server::warehouse_limits`; `store_limit_vectors_match_server_pure_limits` executes 73 of 136 `store.limits_and_restrictions` vectors (the 36 JavaScript input-coercion edge vectors and 27 private runtime store-item/title/row shapes remain unexecuted). Fixture-corpus tests execute fixtures and count 0 oracle vectors. Coverage is gated on linked oracle tests having run.
- **Coverage semantics.** Adapter-handled includes Unsupported outcomes and is never used as coverage; coverage uses adapter supported (pass+fail) and existing oracle executed separately. The combined union is bounded per rule as `max(adapter supported, existing oracle executed)..min(total, adapter supported + existing executed)`; it is exact when no rule mixes partial existing coverage with adapter verdicts (Goal v14 run: union 3,887 / 7,428 = 52.33%; exact bounds are in `conformance-report.json`). Adapter supported + existing executed is not assumed additive.
- **All-unsupported adapter rules are not adapter-executable.** Rules whose adapters only return Unsupported (counts in `conformance-report.json`) get no verdict, are excluded from blocking candidates, and stay visible under Unsupported vectors. Mapping falls 27 of them through to known-divergence/uncovered/runtime-path; `exp.experience_table`, `exp.kill_pipeline_rounding`, `exp.party_shares` and `exp.party_valid_cutoff` remain `vector-executable` only via their existing fixture tests (their adapters themselves are all-Unsupported).
- **Adapter assertions are expected-present-key comparisons.** Adapters compare keys present in each vector's `expected` object (some expected objects carry informational fields that are not pure-function outputs and are explicitly skipped); an empty or unknown `expected` object would produce zero assertions and pass silently. No baseline vector has an empty/unknown expected shape (current baseline reproduces 102 mismatch vectors across 17 documented-divergence rules with 0 new-finding; the 7 findings #365–#371 were resolved reference-side as reference/model/vector corrections), but future hardening should fail closed when an adapter compares zero fields.
- **`actual` may be absent.** The runner emits `expected` and a message; `actual` is populated only when an adapter/runner supplies it, otherwise the diff is in `failure.message`.
- **Existing-test scope.** `existing-test-results.json` covers the six `c4_*` Rust integration binaries (the blocking group, including the server-public pure-helper test `c4_conformance_server_pure`), not every Rust test in the workspace. Those remain under `pr-checks.yml`.
- **Partial existing oracle coverage stays visible.** A rule covered by an oracle test can execute fewer vectors than its oracle files contain (e.g. `store.limits_and_restrictions` 73/136; `karma.exp_wash` 2/16). The difference is reported as `oracleVectorsFileLevel` minus `oracleVectorsExecutable`, is not counted as executed/covered, and the unexecuted shapes are listed in `handoff-notes.md`. Only full adapter support or existing-test execution counts; no silent untested claim.
- **Runtime-path/IO rules** (SQLite, world/actor/network state, wall-clock) cannot be exercised by oracle vectors without a dedicated runtime harness or pure-kernel extraction; see `handoff.md` section 4.
- **CI path filtering.** The workflow runs when `crates/**`, `Cargo.toml`, `Cargo.lock`, `data/**`, `verification/c4/**` or the workflow itself change (adapters read pure-core crates and static data, so pure-core changes must trigger it); unrelated docs-only PRs keep using `pr-checks.yml` and `c4-verification.yml`.
- **Large artifacts.** `conformance-report.json` and `conformance-report.md` repeat per-rule details plus failure/handoff lists; use the dashboard tables and `handoff.md` sections for reading, or `jq`/node over the JSON for queries.

## Model-correction refresh runbook (executed after the v2.1 model correction; retained for future refreshes)

This runbook was executed by the conformance refresh after the v2.1 model correction (C4Spec/vectors/depth for death D-01 and party D-08 applied). For a future refresh:

1. **Branch** from updated develop after the v2.1 model correction; this refresh PR must not edit reference files (only `verification/c4/conformance/**`; reference truth is owned by the v2.1 model update/the reference registry).
2. **Flip model-correction data** in `model-corrections.json`: for D-01 and D-08 set `status` to a final label that contains none of `pending model correction`, `follow-up`, `parity`, `verify` or `open` (e.g. `model correction applied - final`; note `wording` alone no longer triggers follow-up since D-02 was reworded to `no model change (reference note only)`), set `doNotTreatAsFinal: false` on the decision **and** on every matching `ruleIndex` entry, and update `baselineNote`/summaries. The mapping validator enforces status ↔ flag consistency and pending-state coverage with no hardcoded decision ids; partial flags fail `--check`. Mapping and report use the same follow-up predicate (`follow-up|parity|verify`).
3. **Regenerate** with `node verification/c4/conformance/run-conformance.mjs --write` (re-runs existing tests/adapters if vectors changed and rewrites mapping/report/handoff); verify `--check --blocking` and `warnings: []`. If only model/vector refs changed, adapter `Unsupported` reasons or failure sets may change — inspect the diff rather than assuming.
4. **Re-triage mismatches**: compare new failures against `reference-divergences.json` / `divergence-crosswalk.json`; update crosswalk notes, divergence ids and issue links; file a new public issue for any mismatch not explained by a recorded divergence (with vector ids and expected/actual). Keep findings open unless the reference/model change actually resolves them (comment with evidence, do not silently close); the #365-#371 findings were resolved in Round 10 as reference/model/vector corrections.
5. **Re-evaluate blocking**: rules that were excluded only because they were pending (D-01/D-08) become eligible once clean (`hasAdapter && supported > 0 && fail == 0 && unsupported == 0`, no follow-up/open decision); promote per policy or leave advisory with rationale. Demote any blocking rule that now fails/unsupported.
6. **Docs + refresh**: update any current-pending wording in README (limitations and model-corrections bullets), `baselineNote`, and add a post-refresh note to `handoff-notes.md` (do not rewrite round history; the generated mapping/report/handoff sections update automatically, while embedded historical notes and README prose need this explicit step). Regenerate, run full deterministic `--write` + `--check --blocking`, independent review, PR/CI, land + audit. Then update the clean-core follow-up issue (#375) if any rule moved out of provisional status.

## Troubleshooting

- `ERROR: missing input ...` — run `node verification/c4/conformance/run-conformance.mjs --write` first (or check you are at the repository root).
- `DRIFT: ... out of sync` — regenerate tracked artifacts with `--write` and commit them; do not edit generated files by hand.
- `cargo test exited with status ... but no failed test was parsed` — compile/infrastructure error; inspect the printed stderr tail.
- `--blocking requires blocking-rules.json` — the blocking mode expects the tracked blocking list file to exist.
- `adapter-results.json` lacks a rule row or oracle vector count drift — regenerate `adapter-results.json` and `mapping.json` together (`run-conformance.mjs --write`).
- `divergence-crosswalk.json entry ... has no current adapter mismatch or unsupported vectors` — the mismatch was fixed or the crosswalk entry is stale; remove or update the triage entry and regenerate.
- `cannot align N cargo test binary header(s) with M test output block(s)` — cargo output was partial/truncated or mixed with another command; rerun the pipeline and inspect the stderr tail.

## Related files

- `verification/c4/rule-registry.json` — authoritative 316-rule registry (the reference registry).
- `verification/c4/oracle-vectors/` — 103 committed oracle-vector files (7,428 vectors in Goal v14; includes `d2-reconciliation.json` 14 vectors under non-blocking `shop.price_resolution`; the `effects.json` `restore-filter-expired` vector aligned to the persisted schema after the generator fix; the reference registry).
- `verification/c4/reference-divergences.json` — authoritative known-divergence entries and decision register (the reference registry; read-only here).
- `verification/c4/conformance/divergence-crosswalk.json` — hand-maintained triage mapping mismatches/unsupported rules to divergence ids, explained/new-finding/unsupported verdicts, tracking issues and notes.
- `verification/c4/conformance/model-corrections.json` — lead decisions D-01..D-11 + ruleIndex (pending model correction / follow-up / open limitation).
- `verification/c4/conformance/handoff-notes.md` — hand-editable lead notes embedded in `handoff.md`.
- `verification/c4/README.md` — C4 reference-model overview, registry taxonomy and verification commands.
- `crates/l2-c4-conformance/` — Rust harness and adapters.
- `.github/workflows/c4-conformance.yml` — CI for this directory.
