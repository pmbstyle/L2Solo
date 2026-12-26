# Verified pure cores: Aeneas + Lean 4 (8 promoted pairs: progression, C4 rules, economy, combat, stat, geodata, planner, wish)

Reproducible formal-verification pipeline for eight pure safe integer Rust cores: the three
original canonical cores and five promoted prototype pairs. All eight are gated by
`verification/aeneas/verify.sh` by default, by `verification/check-proofs.sh all-promoted`, and by the
path-filtered `lean-verification.yml` workflow.

| Verified crate | Lean crate | Theorems | Domain |
|---|---|---|---|
| `crates/l2-progression-verified` | `formal/aeneas/progression` | 13 | EXP cap/award/level progression |
| `crates/l2-c4-rules-verified` | `formal/aeneas/c4-rules` | 20 | hard stat caps, base-stat index, death EXP brackets + interval/rounding, weight penalty, enchant chances, servitor/henna/raid-curse, NPC sell floor |
| `crates/l2-economy-verified` | `formal/aeneas/economy` | 9 (8 functions + 1 composition) | Adena/stack/warehouse/enchant conservation, siege gatekeeper delay |
| `crates/l2-combat-verified` | `formal/aeneas/combat` | 7 | pull-size normalization, hit/magic chance bounds, melee reflection conservation, owner hate cap, pack factor, spot penalty |
| `crates/l2-stat-verified` | `formal/aeneas/stat` | 7 | effective base-stat / positive / non-negative clamps, vital table index, magic-crit cap, requirement bitmask claims |
| `crates/l2-geodata-verified` | `formal/aeneas/geodata` | 9 | cell Z/NSWE decode, step rule, region/cell index, vertical A* heuristic + symmetry, LOS clearance |
| `crates/l2-planner-verified` | `formal/aeneas/planner` | 9 | deep-blue penalty cap/monotonicity, hunt bands, solo/max-source level gates, spot density, FNV/Mulberry totality |
| `crates/l2-wish-verified` | `formal/aeneas/wish` | 11 | stock allocation conservation, merge bound, craft/draw batch ceilings, branch cap, rank order, expected-cost scaling |

The Lean 4 models are extracted from the real Rust crates by Charon + Aeneas (not hand-written
copies). Every theorem in the axiom-audit tables of [`COVERAGE.md`](COVERAGE.md) (§1, §6.1, §7.1,
§9) has a machine-checked Lean proof with no `sorry`, no `admit` and no non-standard axioms;
functions or behavior listed there as tested-only are covered by crate tests and C4
reference/parity vectors instead. Runtime call sites are described per core in `COVERAGE.md`; the
canonical cores are called by the EXP, C4-rule, persistence and enchant paths, and the five
promoted cores are called by the `l2-matchup-core`, `l2-hot-combat-core`, `l2-stat-core`,
`l2-geodata-core`, `l2-planner-core` and `l2-wish-core` runtime crates (exceptions and tested-only
counterparts are explicit in §9).

## Pinned toolchain

| Tool | Version | Notes |
|---|---|---|
| Charon | 0.1.338 (`3f69bd9f4c823f77943875ae377a43b7e2c3117a`) | bundled in the Aeneas tarball; matches Aeneas `charon-pin` |
| Aeneas | `nightly-2026.12.11-0a8562f` | Lean backend bundled in `backends/lean` |
| Rust for Charon | `nightly-2026-11-25` | from Charon `rust-toolchain` (needs `rustc-dev`, `llvm-tools`, `rust-src`) |
| Lean 4 / Lake | 4.36.0 (commit `611c117`) / Lake 5.0.0 | `formal/**/lean-toolchain` = `leanprover/lean4:v4.36.0` |
| Cargo / rustc (crate build) | 1.100.1 / 1.100.1 (`2026-11-25`) | stable toolchain; verified crates have zero dependencies |
| Node.js (JS parity vectors) | 22.x | only needed to regenerate/check `testdata/js_progression_vectors.tsv` |

The Aeneas release tarball bundles `aeneas`, `charon` (pinned commit), `charon-driver`,
`rust-toolchain` and `backends/lean` (with prebuilt `.lake/build`). `verification/install-toolchain.sh`
downloads that single pinned tarball and verifies the bundled Charon commit; nothing is a Cargo
dependency. Do not substitute the standalone Charon release from the same date: it is a newer
version and Aeneas rejects its LLBC with "Incompatible version of charon".

## Layout

| Path | Purpose |
|---|---|
| `crates/l2-progression-verified/` | Pure safe Rust core (`#![forbid(unsafe_code)]`, zero deps): effective cap, clamp, max allowed EXP, award accounting, level resolution. |
| `crates/l2-progression-verified/testdata/js_progression_vectors.tsv` | 20,471 golden rows generated from the pinned pre-cutover `ProgressionCap.js` on the C4 experience table. |
| `crates/l2-progression-verified/tests/js_parity.rs` | Cargo integration tests: JS parity, C4 table invariants, award/level property sweep. |
| `formal/aeneas/progression/ProgressionLean/L2ProgressionVerified.lean` | Aeneas-generated Lean model (checked in, drift-checked). |
| `formal/aeneas/progression/ProgressionLean/Proofs.lean` | 13 Lean theorems and loop invariant proof. |
| `formal/aeneas/progression/ProgressionLean/CheckAxioms.lean` | `#print axioms` audit for all 13 theorems. |
| `crates/l2-c4-rules-verified/` | Pure safe Rust C4 integer rules (stat caps, base-stat index, enchant scaling/chances, death EXP bps, weight penalty, servitor/henna/raid-curse, NPC buy price). |
| `formal/aeneas/c4-rules/C4Lean/L2C4RulesVerified.lean` | Aeneas-generated Lean model (checked in, drift-checked). |
| `formal/aeneas/c4-rules/C4Lean/Proofs.lean` | 20 Lean theorems covering the C4 rule functions and death EXP interval/rounding (see `COVERAGE.md` §6). |
| `formal/aeneas/c4-rules/C4Lean/CheckAxioms.lean` | `#print axioms` audit for all 20 C4-rule theorems. |
| `crates/l2-economy-verified/` | Pure safe Rust C4 economy/inventory/warehouse/enchant/siege-delay conservation core. |
| `formal/aeneas/economy/EconomyLean/L2EconomyVerified.lean` | Aeneas-generated Lean model (checked in, drift-checked). |
| `formal/aeneas/economy/EconomyLean/Proofs.lean` | 9 Lean theorems: 8 for the public economy functions plus 1 deposit→withdraw composition theorem over a Lean-defined helper (not a Rust export); see `COVERAGE.md` §7. |
| `formal/aeneas/economy/EconomyLean/CheckAxioms.lean` | `#print axioms` audit for all 9 economy theorems. |
| `crates/l2-combat-verified/` | Pure safe Rust C4 combat invariant core (pull size, hit/magic chance bounds, melee reflection split, owner hate cap, pack factor, spot penalty). |
| `formal/aeneas/combat/` | Root `CombatLean.lean`, Aeneas-generated `CombatLean/L2CombatVerified.lean` (drift-checked), 7 Lean theorems in `CombatLean/Proofs.lean`, and `CombatLean/CheckAxioms.lean` auditing all 7. |
| `crates/l2-stat-verified/` | Pure safe Rust C4 stat clamping and requirement-bitmask primitives. |
| `formal/aeneas/stat/` | Root `StatLean.lean`, Aeneas-generated `StatLean/L2StatVerified.lean` (drift-checked), 7 Lean theorems in `StatLean/Proofs.lean`, and `StatLean/CheckAxioms.lean` auditing all 7. |
| `crates/l2-geodata-verified/` | Pure safe Rust geodata decoding, step rules, region/cell indexing, vertical A* heuristic and LOS clearance. |
| `formal/aeneas/geodata/` | Root `GeodataLean.lean`, Aeneas-generated `GeodataLean/L2GeodataVerified.lean` (namespace `l2_geodata_verified`, drift-checked), 9 Lean theorems in `GeodataLean/Proofs.lean`, and `GeodataLean/CheckAxioms.lean` auditing all 9. |
| `crates/l2-planner-verified/` | Pure safe Rust planner discrete invariants (deep-blue penalty, hunt bands, level gates, spot density, TendencyRoll mixing). |
| `formal/aeneas/planner/` | Root `PlannerLean.lean`, Aeneas-generated `PlannerLean/L2PlannerVerified.lean` (drift-checked), 9 Lean theorems in `PlannerLean/Proofs.lean`, and `PlannerLean/CheckAxioms.lean` auditing all 9. |
| `crates/l2-wish-verified/` | Pure safe Rust WishNetwork discrete invariants (stock allocation, merges, batch/draw ceilings, branch cap, rank ordering, expected-cost scaling). |
| `formal/aeneas/wish/` | Root `WishLean.lean`, Aeneas-generated `WishLean/L2WishVerified.lean` (drift-checked), 11 Lean theorems in `WishLean/Proofs.lean`, and `WishLean/CheckAxioms.lean` auditing all 11. |
| `formal/c4-spec/` | Hand-written clean-room C4 reference specification (Lean 4.36, no Aeneas, no Mathlib): progression cap/award/level, EXP base/gap/overhit/pipeline, party bonus/bonus-count exclusion/shares/remainder, death v2.1 linear taper/truncation/enemy-war quartering/peace-cell/special-zone/dontDecexp/contexts (including a custom explicit no-penalty reason), resurrection restore percent/WIT scope/mass selection/pet revive/death restoration/entitlement lifecycle, quest scaling and Adena floor scaling, karma wash/loss, PvP kill outcome/tally, Deep Blue gap/penalty/Adena normalization, spoil 4-decimal rounding/guaranteed/remainder, Strong Type NPC max HP round-half-up/max(1) scaling, player trade raw-row/weight give-away allowance plus MAX_STACK merge cap, D2-1 castle shop tax/treasury/quote rules, D3b shot grade/load/consume/multiplier rules, D3 requirement bitmask/condition/weapon-mask rules, D3 enchant stat-scaling rules, D4 movement/restart components, D2-4 personal warehouse capacity/Expand Storage/ExStorage/admission rules, D2 coverage items/inventory/enchant/craft/store/trade-escrow/economy-price models, and D6/D7 clan, Seven Signs, siege/manor and quest-runtime component models, D1 level-up/eligibility/expMul/SP/quest-state/items/kill-credit/beginner-policy/clan-SP/pet models and D8 JS rounding/RNG rule semantics, D4 world/actor (WorldRules) and D5 PvP/party (PvpParty) components; final M5 adds Stats/Combat/BridgeKernels, Social/Events, QuestRuntime/QuestFlow/Content/DataSchema, Movement/Restart/WorldRules/PvpParty, LevelUp/Eligibility/ExpMul/Sp/QuestState/Pet/Rounding/Rng; 5,437 audited C4Spec theorems in Goal v14 (baseline 5,117 + 84 persist-all Effects + 67 Pvp/Shots/Economy + 169 declared model-lean-2 (160 rule-mapped + 9 helper lemmas); 61 modules / 61 proof modules; `C4Spec/CheckAxioms.lean` audits them all; standard axioms only, no `sorry`/`admit`). |
| `formal/c4-refinement/` | Aeneas bridge importing `C4Spec` plus the generated `l2-progression-lean`, `l2-c4-rules-lean`, `l2-economy-lean`, `l2-geodata-lean` and other extracted models; proves 105 audits across 15 modules in Goal v14 (up from 96 audits / 13 modules: `Economy`, `Enchant`, `Geodata`, `Progression`, `ShopPrice`, `Siege`, `Warehouse`, `WeightPenalty`, `Servitor`, `HardCaps`, `Combat`, `EnchantScaling`, `Requirements`, `Reflection`, `Vitals`; Goal v14 adds `Reflection.lean` and `Vitals.lean` and extends `Geodata.lean` with LOS theorems); 27 bridged (25 proven + 2 runtime-equivalence), 9 refined; `referenceProofDebt` 0; the 3 P3 pure-Lean closures are preserved; `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` (`refinementStatus: none`) while frozen-parity `C4Refinement.WeightPenalty` theorems remain on `inventory.weight_limit_and_penalty`. Final modules: `C4Refinement/Economy.lean`, `C4Refinement/Enchant.lean`, `C4Refinement/Geodata.lean`, `C4Refinement/Progression.lean`, `C4Refinement/ShopPrice.lean`, `C4Refinement/Siege.lean`, `C4Refinement/Warehouse.lean`, `C4Refinement/WeightPenalty.lean`, `C4Refinement/Servitor.lean`, `C4Refinement/HardCaps.lean`. Post-runtime proof debt: Enchant/Siege partial rules remain partial refinement; weight refinement is none (canonical weight is clean-room `C4Spec.Stats`, frozen-parity `C4Refinement.WeightPenalty` remains only on `inventory.weight_limit_and_penalty`); death v2.1 and party Aeneas refinement are deferred to Goal v15 one-pass clean-core runtime (do not bridge frozen legacy kernels). |
| `verification/c4/` | C4 reference registry (D1 progression/rewards, M2-2 death-context/karma/PK-drop, D2a economy/inventory/drop foundation, D2-4 warehouse capacity/Expand Storage, D2-5 trade receiver capacity, D2 data-invariant baseline, D3a Strong Type NPC combat max HP, D3a combat crit/modifier, D3a target/PvP/race/undead damage modifiers, M2-3 resurrection batch, D2-1 castle shop tax/treasury, D3b hot shot load/consume/multipliers, D3 full-coverage pass (71 D3 rules incl. Requirements/Enchant scaling; 60 new rules and 11 new vector files), D4 restart destination/ValidatePosition/fall slice, D7 Grand Boss overlay templates, D6/D7 social/events and quests/NPC/content coverage, and D4 world/actor and D5 PvP/karma/arena/party/command-channel coverage), public citations, machine-checkable oracle vectors, deterministic generator, citation/vector drift checker, D1–D8 coverage matrix with schema/status checker, gap report and Lean asset inventory (`README.md`, `rule-registry.json`, `citations.json`, `oracle-vectors/`, `gen-oracle-vectors.mjs`, `check-citations.py`, `coverage-matrix.json`, `coverage-matrix.md`, `coverage-requirements.json`, `coverage-requirements.md`, `check-coverage.py`, `gap-report.md`, `lean-assets.md`, `data-audit/` with `check_item_inventory_integrity.mjs`, `d2-baseline.json`, `grand-boss-lisvus-reference.json` and `README.md`). The D8 cross-cutting catalog (`reference-divergences.json`, `table-schema-inventory.json`, `gen-crosscutting-catalog.mjs`) and the D1+D8 coverage-completion and review-fix pass add 18 D1 + 3 D8 rules on top of the 40 D2, 54 D6 and 34 D7 rules; the combined matrix has 377 rows, 316 rules, 102 vector files / 7,184 vectors, 434 citations and 1,554 C4Spec audits at the D3 pass (1,560 after the theorem-audit governance pass); the D4/D5 coverage pass adds 57 rules, 14 vector files / 856 vectors, 96 citations and C4Spec/WorldRules+PvpParty (231 theorems) to that D1+D8 stack, and the D3 coverage pass adds 71 D3 rules (60 new), 11 new vector files (1,867 vectors) plus 19 appended `shot.cost_modifiers` vectors (1,886 total), 16 new citation ids and C4Spec/Requirements (26) + D3 Enchant scaling (18) theorems; the coverage-hardening pass adds 9 targeted vectors (alliance 1->5, quest abort 3->8) for 7,184 vectors on 102 files, 17 decision entries, jsRef/nativeRef corrections (0 absent symbols); historical v2.2 reference-closure snapshot: 4,929 C4Spec audits, 4,618 rule theorem claims, 62 refinement audits (17 bridged rules: 15 proven, 2 partial; 9 classified refined), 102 files / 7,287 vectors, 524 citations, 409 divergences (29 decisions), 14 tables / 5 audits, catalog 298/298, `provenScope` on the 33 proven/refined rules/rows (30 full, 3 component), the `l2solo-js-pledge-helpers` alliance-provenance citation and the progression theorem claims; D8 catalog/inventory drift is checked by `gen-crosscutting-catalog.mjs --check`; the discovery-closure catalog (`coverage-requirements.json`/`.md`) closes 298/298 proposed IDs (284 exact + 12 alias + 2 non-rule boundary mappings; extras 20; D8 requirements 8/8; non-rule coverage-boundary rows 12/12; rules 316/316) and is checked by `check-coverage.py --check`, which also enforces the hardening conventions (`provenScope`, `nativeRef` 42 rust + 3 conceptual, `relatedIssues`, `relatedRules`, `plan`, `dataEvidence`, 17 decision entries). |
| `verification/c4/runtime-target-matrix.json` / `.md` | Goal v14 generated C4 Runtime Target Matrix: 316/316 final rules with target class, authority label, status/confidence, canonical target, formal status, divergence and Goal v15 one-pass clean-core runtime expectation, `readyForGoalV14: true`, `readyForGoalV15: true` and `leanCompleteness`; plus A1–A11, authority ledger, policy boundary, `runtimeEquivalenceObligations` (10 groups), `formalAudit`, runtime-only lag, all nine readiness zero fields 0 and lead-decided sign-off. Never hand-edit; regenerate with `node verification/c4/check-runtime-target-matrix.mjs --write`. |
| `verification/c4/runtime-target-decisions.json` | Hand-edited public-safe Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization source (reference-perfect baseline): final A1–A11, final 316-rule overrides, lead-decided sign-off (`policy-boundary`, `A7`, `A10`), 10 runtime-equivalence obligation groups, readiness flags (`status: reference-perfect` / `readyForRuntime` true / `readyForGoalV14` true / `readyForGoalV15` true), `leanCompleteness`, handoff-pack references and baseline counts. Drives the generated matrix; drift-guarded by the checker. |
| `verification/c4/check-runtime-target-matrix.mjs` | Runtime target matrix drift guard/selftest (`--check`, `--selftest`, `--write`): validates 316/316 final rules, A1–A11, authority/target-class counts, lead-decided sign-off, `semanticUnresolved` 0, formal/runtime/model-sync state separation (resolved/0), source drift and forbidden tokens; validates the `lean-completeness-matrix` 316/316 classification, bridge evidence, 5/5 bridgeable-now closure, zero pure-Lean gaps/fake bridges, the 10-RTO/273-id handoff pack and `readyForGoalV15`; 197-case selftest. Wired into `c4-verification.yml` `c4-spec`. |
| `verification/aeneas/extract-lean.sh` | Generic Charon + Aeneas re-extraction / drift check for all 8 keys: `extract-lean.sh <progression|c4-rules|economy|combat|stat|geodata|planner|wish> [--check]` (`--help` lists the keys). |
| `verification/aeneas/extract-progression.sh`, `extract-c4-rules.sh`, `extract-economy.sh` | Stable per-core wrapper entry points around `extract-lean.sh` for the original three cores; the five promoted keys are invoked through `extract-lean.sh` directly. |
| `verification/check-proofs.sh` | Lean build, static `sorry`/`admit` scan, `#print axioms` audit; optional arg `progression` (default), `c4-rules`, `economy`, `combat`, `stat`, `geodata`, `planner`, `wish`, `c4-spec`, `c4-refinement`, `c4` (both C4 targets), `all` (original canonical three cores), or `all-promoted` (all 8 promoted pairs). |
| `verification/aeneas/gen-js-vectors.mjs` | Regenerate/check JS parity vectors from commit `b7df731ac`. |
| `crates/l2-base-c4-verifier/src/f64_parity_probe.rs` | Reproducible probe for the f64 gap-factor rational/fixed-point discrepancy (why f64 stays runtime-tested-only). |
| `verification/aeneas/verify.sh` | One-shot pipeline for all 8 promoted pairs: crate tests, JS vector drift, extraction drift, Lean proofs + axioms. `VERIFY_KEYS="<keys>"` restricts every stage (used by CI to split the heavy Lean builds). |
| `verification/install-toolchain.sh` | Download the pinned Aeneas tarball (bundles matching Charon; Linux x86_64). |
| `.github/workflows/lean-verification.yml` | Independent path-filtered CI workflow (separate from `pr-checks.yml`); triggers on the verified/Lean/verification paths, `Cargo.toml`, `Cargo.lock` and selected runtime call sites of the verified cores (canonical cores plus `l2-stat-core`, `l2-matchup-core`, `l2-hot-combat-core`, `l2-geodata-core`, `l2-planner-core`, `l2-wish-core`, `l2-cold-world-core/src/{hit_rules,rewards}.rs`, `l2-persist-core/src/{codec,cow_store}.rs`, `l2-server/src/{persistence.rs,game_server/{progression,enchant,packets,shop,stat_sources,death,living_world,party_rewards,geodata}.rs}`). Runs a light all-8 crate-tests job, a canonical 3-core proof job, and a 5-way matrix that builds one promoted prototype per runner. |
| `.github/workflows/c4-verification.yml` | Separate path-filtered workflow for the C4 reference model: `c4-spec` job (spec build, no-sorry/axiom audit, oracle-vector and citation drift, coverage/registry closure, the runtime target matrix drift guard/selftest [`check-runtime-target-matrix.mjs --check`/`--selftest`], the reference-status guard [`check-reference-status.mjs --check`/`--selftest`] (including the Lean-completeness-matrix and handoff-pack gates), and the read-only D2 data-invariant baseline check; no Aeneas/Mathlib) and `c4-refinement` job (Aeneas bridge build + axiom audit). Path filters include the audited D2 data files (`data/Items/**`, `data/Recipes/**`, reward/NPC/quest/grand-boss data, the embedded buy-list table and loader/parser sources). |

## Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization (2026-12-18; current truth; complete/maximal; ready for Goal v15 one-pass clean-core runtime)

Goal v14 completes and maximizes the Lean reference model and the Aeneas bridge without changing Rust runtime, data, live/save or tests; the runtime goal is Goal v15 one-pass clean-core runtime. The Goal v13 reference-perfect baseline is retained: `status: reference-perfect`, 316/316 rules + A1–A11 final, all nine readiness zero fields 0 (`semanticUnresolved`, `referenceLimitations`, `dataGaps`, `openUnresolvedDivergences`, `referenceProofDebt`, `explicitCeiling`, `C4OutOfScope`, `mediumConfidenceOpen`, `modelSyncDebt`), `referenceProofDebt` 0, `readyForRuntime: true`, `readyForGoalV14: true` (Lean-completeness readiness) and `readyForGoalV15: true` (one-pass clean-core runtime readiness); lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. `runtime-target-decisions.json` and the generated `runtime-target-matrix.json`/`.md` record `leanCompleteness` and reference `verification/c4/lean-completeness-matrix.json`/`.md` plus the `verification/c4/lean-to-rust-handoff.json`/`.md` handoff pack.

**Lean completeness and bridge maximization.** `verification/c4/lean-completeness-matrix.json` classifies all 316/316 rules: lean-model-complete 43 / bridgeable-now 5 (all 5 bridged in Goal v14) / runtime-dependent-bridge 252 / policy 16. Every `none`/`partial`/`unsupported` Lean layer is classified and explained; `pureLeanGapsRemaining` 0; `fakeBridges` 0. Bridges move 22→27 (20→25 proven, 2 runtime-equivalence; 9 refined); all 5 `bridgeable-now` rules are bridged in Goal v14 — `geodata.los`, `prototype.geodata_model`, `summon.servitor_lifecycle`, `stats.vitals_and_load` and `effect.damage_reflection` (component scope where stated; full runtime pieces remain in RTO groups). New C4Refinement modules `Reflection.lean` (`reflectionSplit_eq_effect`, `melee_reflection_split_refines_reflection`) and `Vitals.lean` (`clamp_vital_index_refines`, `clamp_vital_index_lt`, helpers) plus extended `Geodata.lean` LOS theorems (`seeOverClear_eq_losSeeOver`, `see_over_clear_refines_losSeeOver`, `see_over_clear_refines_losDecision_near2d`) carry the bridge: 105 audits across 15 modules (up from 96 audits / 13 modules); C4Refinement axiom audit passed with 105/105 `#print axioms`, standard axioms only, no `sorry`/`admit`, 0 warnings. The 3 P3 pure-Lean closures are preserved (`damage.reflection`, `enchant.stat_scaling`, `req.bitmask_evaluator`).

**Pure-Lean model completions.** C4Spec starts from the 5,117-theorem baseline and adds 84 persist-all Effects theorems (buffs, debuffs, toggles, periodic DoT/HoT/mana state, remaining expiry, phase and restore order: `PersistAllEffect`, `PeriodicState`, `persistAllEffects`, `pruneAllEffects`, `serializeAllOne`, `deserializeAllOne` and their invariants), 67 Pvp/Shots/Economy general invariants (`pvp.kill_tally` complete kill-outcome partition, `shot.item_grade_compatibility` general iff/known tables, `shop.castle_tax` exact floor-quotient and general quoteChanged), and the model-lean-2 second-wave general invariants (169 declared: 160 rule-mapped — Combat 30, WeaponSets 60, Pet 35, Social 30, Economy 5 — plus 9 helper lemmas); final exact totals: 5,437 C4Spec audits and 5,152 rule theorem claims (5,084 C4Spec + 68 C4Refinement). C4Spec has 61 modules / 61 proof modules, standard axioms only, no `sorry`/`admit`, 0 warnings and 0 unlisted/unaudited declarations after final sync.

**Runtime handoff (Goal v15 one-pass clean-core runtime).** 10 groups / 273 rule ids (+1 non-RTO residual enchant.stat_scaling#1): `RTO-01..RTO-10` cover 265 runtime-handoff rules + 8 resolved rules with residual runtime-equivalence components; `enchant.stat_scaling#1` stays outside RTO as a handoff note. `verification/c4/lean-to-rust-handoff.json` + `.md` is the per-RTO/rule handoff pack: Lean spec/defs, canonical constants/defaults, expected vectors, edge/invariant list, acceptance criteria, implementation notes, pass order/dependencies and the blocking re-promotion plan. Runtime pass order: data/loader → combat/A6 → SA/pet → death/party/Q402/expMul/overhit → weight/shop/clan/etc → Noblesse/Olympiad/Hero → conformance/blocking re-promotion + Aeneas closure. Blocking re-promotion (after runtime alignment, adapter/conformance parity and lead approval): `magic.resist_outcome`, `hit.blow_land`, `magic.success_rate`, `resurrect.mass`, `resurrect.pet` and the other advisory RTO-05/RTO-10 rules.


**Final targets and reference closure.** A6 combat: shield block-first with 2 × DEX conditional perfect (perfect damage 1, no crit); magic crit ×4 before two-stage resist in every branch with helper offsets −130/−100, clamps [0,95]/[1,95], WIT² ratio and caster-state adjust 0/+160; magic crit `casterWIT × 0.5 × mCritRateMul + mCritRateAdd` with no armed gate; blow landing `min(80, positional × height × DEX × blowRate × (blowChanceParam+100)/100 × casterBlowMult)`; blow damage with 6.0 crit-add, continuous spread, positional crit tables and no minimum-1 guard; double-precision with truncation at application; effect landing public/data target with explicit 80/50/40 defaults. SA Magic Paralyze 120 s / activate_rate 20 / lv_bonus_rate 1 / WIT / 5% bindings, no −50% speed, item proc then effect landing; the 15 s compatibility catalog is L2Solo policy. Pet 2179 WIT factor `1 + WIT bonus/100` (WIT 20 → 1.00, WIT 1 → 0.40, WIT 99 → 47.20; power 200: full at WIT ≥ 6, 80/84/88/92/96% at WIT 1–5); ineligible-pet eligibility defaults; mass resurrection 1254 range 200. Shop tax resolves the reference residence tax-complement keyword/fields and final formulas; Noblesse/Olympiad/Hero targets final (subclass 75 + Path; skills 1323–1327 and 325/326/327; Harmony 250 / Symphony 400; Hero weapons 6611–6621; Olympiad 18+3/week, 20:00–24:00, 22 arenas, 45/180 s, exchange >40 cap 2000 at 1000 GP/point, hero/standby +100, classless 50, transfer `min(floor(p1/3), floor(p2/3))`, match_count ≥ 5 / wins ≥ 1 / exact tie → no hero, season reset, post-C4 hero-skill script excluded, Hero weapon passives as PvP anchor); Giran Arena's 6 rules are a final L2Solo-policy non-C4 extension (#332). Policy/configurable defaults final: persist-all effect expiry (high), raid balance configurable default off (0.75 optional), 15 s PvP flag.

**Data, formal, divergence, vector, conformance and command state.** Full C4 snapshot 7,849 items = 7,838 public + 11 four-build-only; local 6,087; missing 1,762 (179 recipe + 64 quest); 782 recipes; 179 recipe ids and 64 quest ids all in the full snapshot; 123 quest refs / 113 contract refs / 56 missing local; public recipe refs 7,779/634 vs canonical 6,865/533; stackable 5,455/2,394; 11 price / 18 weight / NPC fee 325+457 / list 71 = 72 / NPC 7420; closure 0 against the full snapshot; D2-11 reconciliation audit pins `c4-full-item-snapshot.json`, `c4-full-recipe-snapshot.json`, `check_d2_reconciliation.mjs`, `d2-reconciliation-baseline.json`; local data import/loader/DB reconciliation is a Goal v15 one-pass clean-core runtime obligation (#318/#359/#327). `referenceProofDebt` 0; 5,437 C4Spec audits; 105 audits across 15 modules; 27 bridged (25 proven + 2 runtime-equivalence), 9 refined; three P3 pure-Lean closures; 10 RTO groups (273 rule ids = 265 runtime-handoff + 8 resolved residual) for Goal v15 one-pass clean-core runtime; non-RTO residual `enchant.stat_scaling#1` handled as a handoff note outside RTO. Divergence ledger v2: 417 divergences / 224 rules / 29 decisions (6 Noblesse/Olympiad folded; documented-final 193 / runtime-equivalence-obligation 186 / policy-final 24 / data-closed-by-c4-snapshot 14; `openUnresolvedDivergences` 0; all 29 decisions final with Goal v15 one-pass clean-core runtime wording). Vectors 7,428 across 103 files (+43 vs 7,385; includes 14 data reconciliation vectors in `d2-reconciliation.json` under non-blocking `shop.price_resolution`); the `effects.json` `restore-filter-expired` vector is now aligned to the persisted schema (clean model keeps `debuff1`, drops `dot1`; `buff2` expired; same 5 restored keys) after the generator fix. Citations 549. Blocking 75 PASS (`hit.blow_land`, `resurrect.mass`, `resurrect.pet` and `magic.success_rate` demoted with crosswalk; `magic.resist_outcome` advisory; re-promotion per the handoff plan after runtime alignment and lead approval); crosswalk 22 entries / 20 explained / 15 explained runtime-lag / 2 unsupported / 0 unapplied; mismatch 18 rules / 129 vectors / 0 new-finding; conformance pass 113 / fail 18 / unsupported 79 / not-executed 106; adapter 4,306 handled / 3,392 supported = 3,263 pass / 129 fail / 914 unsupported; union 3,887/7,428 (52.33%); existing C4 tests 40/40 unchanged; Rust tests read only non-A6 vectors.

**Commands (Goal v14).** `bash verification/check-proofs.sh c4-spec`, `bash verification/check-proofs.sh c4-refinement`, `python3 verification/c4/check-theorem-audits.py --check`, `python3 verification/c4/check-coverage.py --check`, `node verification/c4/gen-depth-matrix.mjs --check`, `python3 verification/c4/check-depth.py --check`, `node verification/c4/gen-oracle-vectors.mjs --check`, `python3 verification/c4/check-citations.py --check`, `node verification/c4/gen-crosscutting-catalog.mjs --check`, `python3 verification/c4/check-jsref-symbols.py --check`, `node verification/c4/data-audit/check_item_inventory_integrity.mjs --check`, `node verification/c4/data-audit/check_d2_reconciliation.mjs --check`, `node verification/c4/check-reference-status.mjs --check` / `--selftest`, `node verification/c4/check-runtime-target-matrix.mjs --check` / `--selftest`, `node verification/c4/conformance/run-conformance.mjs --blocking`, `git diff --check`.

## Historical snapshots (Goal v13/Goal v12/Goal v11/Goal v10/Goal v9; retained historical evidence; superseded by the Goal v14 current truth above)

**Goal v13 C4 reference perfection (2026-12-18; historical baseline; retained historical evidence; superseded by the Goal v14 current truth above).** Goal v13 closes reference perfection for all 316 rules and A1–A11: `verification/c4/runtime-target-matrix.json` / `.md` (generated from `runtime-target-decisions.json`) carries `status: reference-perfect`, `readyForRuntime: true`, `readyForGoalV14: true`, lead-decided sign-off 3/3 (`policy-boundary`, `A7`, `A10`; no user sign-off), and all nine readiness zero fields 0 (`semanticUnresolved`, `referenceLimitations`, `dataGaps`, `openUnresolvedDivergences`, `referenceProofDebt`, `explicitCeiling`, `C4OutOfScope`, `mediumConfidenceOpen`, `modelSyncDebt`). Authority labels: `C4-public` 257 / `C4-internal-canonical` 43 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 257 / `C4-canonical-internal` 43 / `L2Solo-policy` 15 / `configurable` 1; statuses resolved 51 / runtime-handoff 265 / data-handoff 0; confidence high 79 / medium-high 237 / medium 0. Goal v13 makes no Rust runtime, data or live/save change; the runtime goal is Goal v14 clean-core runtime and the 10 `runtimeEquivalenceObligations` groups cover that work separately. The Goal v12 paragraphs and earlier snapshots below are historical and superseded by this section.

**Goal v12 C4 reference certainty closure (2026-12-18; historical snapshot — superseded by the Goal v14 current truth above).** Goal v12 finalizes every reference target and closes reference certainty for all 316 rules and A1–A11 (`status: reference-complete`, `semanticUnresolved: 0`, `modelSyncDebt: 0`, `readyForRuntime: true`, `readyForGoalV14: true`); it is lead-decided (no user sign-off) and changes no Rust runtime, data or live/save file. The runtime handoff is Goal v14 clean-core runtime. The decisions source is `verification/c4/runtime-target-decisions.json`; `runtime-target-matrix.json`/`.md` are generated by `check-runtime-target-matrix.mjs` (`--check`/`--selftest`). The Goal v9, Goal v10 and Goal v11 paragraphs below are historical snapshots; their runtime-handoff wording is superseded by Goal v13.

**Final ledger and sign-off.** Authority labels: `C4-public` 261 / `C4-internal-canonical` 39 / `L2Solo-policy` 16; target classes: `C4-canonical-public` 261 / `C4-canonical-internal` 39 / `L2Solo-policy` 15 / `configurable` 1. The 36 internal labels are finalized as `C4-internal-canonical` (public-safe 1:1 internal four-build canonical). A7 top-level is `C4-public` / `resolved`; A10 top-level is `L2Solo-policy` / `resolved`; the three sign-off items `policy-boundary`, `A7` and `A10` are lead-decided and signed off on 2026-12-18 (no user sign-off). Rule-status tallies (resolved / runtime-handoff / data-handoff) = resolved 51 / runtime-handoff 263 / data-handoff 2.

**Finalized targets.** The 11 former default rows are final: `craft.recipe_data` + `item.data_reference_integrity` (`C4-public` / `C4-canonical-public` / `data-handoff` #318/#359; 782 recipes, 179 missing ids confirmed present in the full C4 item catalog of 7,848 items; local snapshot reconciliation only); `enchant.chance_and_safe` (defaults 40/66/52/54, safe max 3, full-body 4; `C4-public` / `runtime-handoff` #321/#347); `prototype.geodata_model` (`C4-public` / `resolved`); `siege.castle_services_and_recovery` (`C4-public` / `runtime-handoff` #212/#334); `shop.castle_tax` (`C4-internal-canonical` / #317); `clan_hall.auction_and_rent` (`C4-internal-canonical` / #349; `nDay` pass-through default 7, 24 h/8-fail, static table); `manor.order_and_trade` (`C4-public` / #348; final accounting); `sa.weapon_procs` (`C4-internal-canonical` / #329); `servitor.exp_penalty` (`C4-public` / #322/#387; final EXP-only, public EXP+SP party divergence recorded); `resurrect.pet` (`C4-internal-canonical` / #295/#322; full-restore default, WIT limitation). A2–A6 are closed to final defaults. Noblesse/Olympiad (all three rules) are `C4-internal-canonical` / `C4-canonical-internal` / `runtime-handoff` #350: Noblesse = subclass 75 + Path to a Noblesse (third-class not required), skills 325/326/327/1323–1327, items 7694/6842, Hero weapons 6611–6621 (PK-drop exempt); Olympiad = monthly 18 initial + 3/week (days 7/14/21/28), 20:00–24:00, 22 arenas, 45 s/180 s, eligible Noblesse + third-class + main class + points > 0, `min(floor(p1/3), floor(p2/3))` transfer, non-classed bonus 50, exchange > 50 @ 1000 GP/point, 1 hero/main class (match_count ≥ 5, wins ≥ 1; points then matches; exact tie → no hero; one-month status). Giran Arena's 6 rules are a final L2Solo-policy non-C4 extension (`runtime-handoff` #332). The 9 L2Solo-policy + 1 configurable decisions are final: persist-all effect expiry across logout/relogin (L2Solo-policy, `runtime-handoff` #293), configurable raid balance defaulting to the raw C4 Grand Boss overlay with optional 0.75 flag off, preserved pet damage-share/level-penalty and overcap policy, preserved 15 s PvP flag, and resolved beginner reward, QA preset, A* heuristic and bot town-travel policies.

**Formal proof debt and runtime-only lag (separate).** Formal proof debt is 33 formal-only items: 19 bridged (17 proven, 2 partial), 9 refined, 13 post-runtime proof-debt items and 3 optional P3 pure-Lean bridgeable follow-ups (`enchant.stat_scaling`, `req.bitmask_evaluator`, `damage.reflection`); `semanticUnresolved` 0; no fake bridge. `C4Refinement` reaches 68 audited theorems across 10 modules (new `C4Refinement/Servitor.lean` and `C4Refinement/HardCaps.lean` bridging `servitor.exp_penalty` and `stats.hard_caps`); `C4Spec` reaches 5045 theorem audits with 4742 rule theorem claims. Runtime-only lag is 17 mismatch rules / 102 vectors / 0 new-finding, crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported, blocking 79 PASS (`magic.resist_outcome` advisory with crosswalk explanation), existing tests 40/40; conformance status 117 pass / 17 fail / 76 unsupported / 106 not-executed, adapter 4,296 handled (58.17%) / 3,416 supported (46.26%) = 3,314 pass / 102 fail / 880 unsupported, union 3,911 / 7,385 = 52.96%; 102 oracle-vector files / 7385 vectors; 547 citations; 417 divergences across 224 rules and 29 decisions; 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298; depth 316/316 (A 83 / B 116 / C 89 / D 28 / E 0). Goal v14 clean-core runtime implements the final target; no runtime/data/live change in Goal v12.

**Final integrated state (Goal v11 historical snapshot; Goal v9 reference/residual closure counts + Goal v10 runtime-target freeze + Goal v11 model-sync freeze; M5 depth baseline `develop` `ec1b426e3`).** Goal v10 adds the runtime target freeze (316/316 rules labelled — C4-public 250, C4-internal-provisional 36, L2Solo-policy 10, explicit-ceiling 11, out-of-scope 9; 100 sparse overrides + 216 component/default rows; A1–A11; lead sign-off on policy-boundary/A7/A10 = 3/3; artifacts `verification/c4/runtime-target-matrix.json`/`.md`, `runtime-target-decisions.json`, `check-runtime-target-matrix.mjs` with `--check`/`--selftest` in CI `c4-verification.yml` `c4-spec`); Goal v11 resolves the three model-sync items and syncs C4Spec/Combat, C4Spec/Manor, proofs and oracle vectors to that target (`modelSyncDebt` 0; `readyForRuntime` true). All 316 registry rules are at target depth: A 83 / B 116 / C 89 / D 28 / E 0 (current = target), **0 not-modeled and 0 below-target**. 5,008 C4Spec theorem audits (Combat +4, Manor +27; 4,977 at Goal v9), 62 refinement theorem audits across 8 modules (17 bridged rules: 15 proven, 2 partial; 9 rules classified refined) and 4,699 rule theorem claims pass with standard axioms only; kernel counts are Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11. P2 closure: jsRef 2536/2536 claims resolve, 102 oracle-vector files / 7,343 vectors, 531 citations, 411 divergences across 221 rules and 29 decisions, 14 table schemas / 5 audits, coverage matrix 377 rows / 316 rules and catalog 298/298 proposed IDs, D2 baseline 195 files; classification 162 tested-only / 51 modeled-invariant / 45 open-gap / 25 data-verified / 24 proven / 9 refined; leanStatus proven 137 / math-model 89 / proven-component 62 / data-invariant 28; refinementStatus none 299 / proven 15 / partial 2. **v2.1 Q402 and death/party updates:** the DataSchema Q402 authored-reward model (+3 theorems, +4 vectors) and the v2.1 death linear-taper / party model are applied; frozen runtime/data remain on the legacy models; D-01/D-08 are final in conformance. **Goal v8 reference closure (v2.2):** D-02/DEC-14, D-03/DEC-15, D-04/DEC-20, D-07/DEC-19 (#387), D-09/DEC-27 (#361) and D-11 are final/resolved; D-01..D-10 are final/resolved/no-change and D-11 is resolved; conformance 17 documented-divergence mismatch rules / 102 vectors with 0 new-finding (adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 executed at 7.48%; union 3,911..3,911 / 7,343 at 53.26%; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied), blocking 79 PASS (magic.resist_outcome demoted with justification; 79-rule set), existing tests 40/40; findings #365–#371 reference-resolved (#369/#371 reclassified reference-corrected). **Goal v9 residual closure (2026-12-18):** DEC-11 final (Q501/Q503 both floor/truncation; pre-cutover JS Q503 round is a frozen-runtime/JS divergence, frozen adapter still rounds and is crosswalk-documented; #292); DEC-16 final-fixed (C4 alliance cap 12 incl leader, creation level 5, 10-day create-after-dissolution, 24h oust/dismiss; public C4 guide + pinned Mobius/Lisvus defaults + four-build cross-check; later chronicles differ C1 5 / C5+ 3; independent retail certification unavailable as explicit ceiling; #349/#364); party table unchanged and publicly corroborated (C3.06 2-8 plus public C4-era before-tables 2-9 incl 72%/1.72; Classic 1.1..2.0 and High Five 1.1..2.2 differ); D-07 pet fixed-split EXP+SP expMul parity closed (frozen pre-cutover runtime EXP-only is a parity divergence #322/#387; actor-Expertise-on-pets unconfirmed explicit limitation); restore-200 binary formula resolved (effective cap min(100%, (power+20)%, caster-stat factor x power%); exact caster-stat/WIT detail explicit ceiling; blocking vectors unchanged; #322/#295); weight Lv4 complete server review (grade consumed only for movement/regen multipliers and status reporting; no server-side grade-gated combat/quest/action check beyond Lv4 zero-speed penalty; client/emulator gates public divergence; refinement ceiling unchanged; #331/#340); shop tax-complement provenance final (system tax-take rate loaded from reference castle data script by the castle script parser, not builder/DB command; exact parser keyword/token name explicit ceiling; #317); servitor binary scope explicit ceiling (no servitor-skill-id penalty found in the observed reward distributor; canonical public-emulator policy EXP-only solo / EXP+SP party; frozen blocking vectors EXP-only; #322); #143 resolved by c6394b7de (66 unspawned legacy NPCs cleared; separate from valid reward-group overall>100, 11 groups max 200). Canonical `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none`; frozen-parity `C4Refinement.WeightPenalty` theorems remain attached to `inventory.weight_limit_and_penalty` (explicit refinement ceiling). Both partial rules (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`) remain explicit ceilings; death v2.1 and party Aeneas refinement are intentionally deferred to Goal v14 clean-core runtime (do not add bridge theorems against frozen legacy kernels). The final C4Spec/refinement/asset inventory, module lists and audit note are in `verification/c4/lean-assets.md` section 8; depth/P2 limits are in `verification/COVERAGE.md` section 8.5 and `verification/c4/gap-report.md` section 13. No runtime/data file changed in the reference closure. Governance closure: `check-theorem-audits.py --check` audits all 10 Lean projects; C4Spec grew from 2,060 at the governance baseline (`b68725835`) to 5,008 at Goal v11 (4,977 at Goal v9; +31 model-sync: Combat +4, Manor +27; 0 unlisted, 0 unaudited); 4,699 rule theorem claims across 6 projects are bound to their claimed module crate, and `C4Spec/BridgeKernels.lean` contributes 46 theorems. M0 introduced the A–E depth taxonomy/target mapping; M5 baseline audit `tmp/c4-depth-audit-baseline.md`, final independent audit `tmp/c4-depth-audit-final.md` (task-12). Recorded residuals: D4/D5 revive f64-vs-rational `respawn_hp` (36 mismatches in 1..2000; oracle vectors restricted to agreeing values, `restart.revive_state#4`), the weight penalties canonical-vs-frozen split (`weight.penalty_grade_and_effects#2`; `#3` is the refinement ceiling, not a regen edge), D3b modifier-family/abnormalMask/relogin gaps and the D7 legacy `validate-deliver-no-takes` outlier.

**Goal v11 C4 reference model-sync freeze (2026-12-18; historical snapshot — superseded by Goal v14 current truth above).** Goal v11 resolves MSD-01 (manor C4 accounting: seed sales credit treasury, 06:00 projected-cost reserve, 20:00 90% mature-crop transfer + unspent refund, 5% cross-territory commission floor, 20:00-06:00 config window, 20:06 turnover boundary 72,360,000 ms; explicit ceilings: 20:00 vs 20:06 ordering, config-window boundary, fee/reward rounding; JS per-sale/no-fee/100% is a labelled L2Solo-policy fallback only and manorClaim a legacy fallback), MSD-02 (shield block first then conditional perfect: default 4%, perfect damage 1 and never crits, rolls [blockRoll, perfectRoll]; factor/rate ceiling; JS 5% unconditional / Mobius 9% divergences; renamed rollShield_block_required_for_perfect, shieldConditionalPerfectRate, shieldChancesWith) and MSD-03 (magic crit x4 before resist in all branches: full-fail base 1, half x0.5, full base; crit+resisted 4, crit+half 2*base, crit+full 4*base; outcome tree unchanged; frozen adapter/runtime JS behavior is runtime handoff #293, target vectors 14 = 10 pass / 4 fail explained by crosswalk; magicResistedDamage 1, renamed magicResistedDamage_one, magicOutcomeBaseRaw, magicOutcomeDamage, four magicOutcomeDamage_crit_* theorems). It syncs C4Spec/Combat, C4Spec/Manor, proofs and oracle vectors to the Goal v10 target (`modelSyncDebt` 0; `readyForRuntime` true); Goal v14 clean-core runtime implements the synced target, while the frozen adapter/runtime remains JS/native parity lag (17 rules / 102 vectors, 0 new-finding). Counts: 5,008 C4Spec audits (Combat +4, Manor +27), 62 refinement audits, 4,699 claims, 102 files / 7,343 vectors (+42; per-rule: hit.shield_block 46, magic.resist_outcome 14, damage.physical_skill_resolution 9, damage.magic_formula 16, damage.rounding_and_minimum 13, manor.order_and_trade 38, manor.sow_chance 11), 531 citations, 411/221/29 divergences, 377 coverage rows (12 non-rule coverage-boundary rows) / catalog 298/298, depth 316/316; authority labels 250/36/10/11/9; policy boundary 22 items / 5 scope rulings (6 component rows); sign-off 3/3. Conformance: pass 117 / fail 17 / unsupported 76 / not-executed 106; adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 (7.48%; 626 file-level); union 3,911..3,911 / 7,343 (53.26%); mismatch 17 rules / 102 vectors / 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; blocking 79 PASS (magic.resist_outcome demoted with justification: 4/14 target vectors fail the frozen adapter as documented runtime lag magic.resist_outcome#1, #293; re-promote after Goal v13 passes 14/14 + lead approval); existing tests 40/40; formal proof debt 33 items (17 bridged = 15 proven + 2 partial; death/party Aeneas deferral to Goal v13); matrix checker selftest 30 cases (was 27); reference-status selftest 52 cases. No Rust runtime/data/live change.

## Reproduce

### A. Light checks (no Aeneas/Lean toolchain, same as normal Cargo)

```bash
cargo test -p l2-progression-verified -p l2-c4-rules-verified -p l2-economy-verified \
  -p l2-combat-verified -p l2-stat-verified -p l2-geodata-verified \
  -p l2-planner-verified -p l2-wish-verified --locked
```

This runs the progression unit tests, the C4 table invariants, the property sweep over caps
1..=78 and the 20,471-row JS parity matrix, the C4-rule and economy/enchant conservation unit
tests (and the enchant-equivalence regression test), plus the promoted prototype unit tests
(combat bounds/conservation, stat clamps/bitmask, geodata step bounds/heuristics, planner
deep-blue boundaries, wish stock allocation/merge/branch invariants). It requires no
verification toolchain and is what `cargo test --workspace` runs.
`verification/aeneas/gen-js-vectors.mjs --check` additionally verifies the committed vectors against the
pinned JS reference (needs Node 22 and a full git clone with `b7df731ac`; it skips regeneration in
the light Cargo test path). The D2 data-invariant baseline is a read-only Node check:
`node verification/c4/data-audit/check_item_inventory_integrity.mjs --check` compares the
computed item/recipe/reward/shop census and SHA-256 source manifest with
`verification/c4/data-audit/d2-baseline.json` and fails on any drift (see
`verification/c4/data-audit/README.md` for re-baselining and next steps under issue 318).

### B. Full pipeline

```bash
# One-time: install pinned Charon/Aeneas (Linux x86_64) and Rust nightly for Charon.
bash verification/install-toolchain.sh
rustup toolchain install nightly-2026-11-25 --profile minimal \
  --component rustc-dev,llvm-tools,rust-src

# One-shot: crate tests, JS vector drift, extraction drift, Lean proofs, axiom audit.
bash verification/aeneas/verify.sh
```

`verify.sh` uses `target/verify-aeneas` as its Cargo target dir, so the normal `target/` build
cache is untouched. All paths are repo-relative; override tool locations with environment
variables instead of editing scripts:

| Variable | Default |
|---|---|
| `AENEAS_TOOLCHAIN_DIR` | `$HOME/.local/opt/aeneas-toolchain/aeneas` |
| `AENEAS_LEAN_DIR` | `$AENEAS_TOOLCHAIN_DIR/backends/lean` |
| `CHARON`, `AENEAS` | `$AENEAS_TOOLCHAIN_DIR/charon`, `$AENEAS_TOOLCHAIN_DIR/aeneas` |
| `RUSTUP_TOOLCHAIN` | `nightly-2026-11-25` |
| `LEAN_BIN`, `LAKE_BIN` | `lean`, `lake` (elan shims on `PATH`) |
| `NODE_BIN` | `node` |
| `VERIFY_CARGO_TARGET_DIR` | `<repo>/target/verify-aeneas` |
| `VERIFY_KEYS` | unset defaults to `progression c4-rules economy combat stat geodata planner wish` (all 8); set a subset to restrict cargo tests, extraction drift and proof checks; an explicitly empty value is rejected |
| `SKIP_JS=1` | skip the optional JS vector regeneration check |

By default `verify.sh` runs the complete pipeline for all eight promoted pairs. CI splits the
heavy Lean builds into separate jobs with the override:

```bash
# Canonical three cores only (same footprint as the old verify.sh):
VERIFY_KEYS="progression c4-rules economy" bash verification/aeneas/verify.sh
# One promoted prototype (one ~7.3 GB Mathlib tree):
VERIFY_KEYS="geodata" bash verification/aeneas/verify.sh
```

### C. Individual stages

```bash
# Re-extract a Lean model from the Rust crate and overwrite the checked-in file.
bash verification/aeneas/extract-lean.sh c4-rules          # any promoted key; --help lists all 8
# Drift check only: fail if checked-in Lean differs from a fresh Aeneas extraction.
bash verification/aeneas/extract-lean.sh c4-rules --check
bash verification/aeneas/extract-lean.sh geodata --check
# Lean proofs + no-sorry/admit scan + #print axioms audit:
bash verification/check-proofs.sh all                # original canonical three cores
bash verification/check-proofs.sh all-promoted       # all 8 promoted pairs
bash verification/check-proofs.sh geodata            # one promoted key
# Regenerate or check the JS parity vectors (Node 22, pinned commit b7df731ac).
node verification/aeneas/gen-js-vectors.mjs
node verification/aeneas/gen-js-vectors.mjs --check
# Reproduce the f64 gap-factor rational/fixed-point discrepancy counts.
cargo run --locked -p l2-base-c4-verifier -- --f64-parity-probe
```

Extraction is deterministic: re-running Charon + Aeneas on the current crate source reproduces
all eight checked-in Lean models (`L2ProgressionVerified.lean`, `L2C4RulesVerified.lean`,
`L2EconomyVerified.lean`, `L2CombatVerified.lean`, `L2StatVerified.lean`,
`L2GeodataVerified.lean`, `L2PlannerVerified.lean`, `L2WishVerified.lean`) byte-for-byte. The
geodata model was regenerated from Aeneas (not hand-edited) so its namespace is
`l2_geodata_verified`, matching fresh extraction; its `Proofs.lean` opens that namespace. The
generated files contain only repository-relative source comments (for example
`crates/l2-c4-rules-verified/src/lib.rs`) and no local paths; `extract-lean.sh` fails if absolute
local paths appear.

## JavaScript reference semantics

The Rust core mirrors `src/GameServer/Progression/ProgressionCap.js` at the pre-cutover JS commit
`b7df731ac` (also `MobExperience.js` / `ExperienceReward.js` call sites), using the 0-indexed C4
`experience.json` table where `table[0] = 0` and `table[cap]` is the threshold for `cap + 1`:

| JS (`ProgressionCap.js`) | Rust (`l2-progression-verified`) | Semantics / notes |
|---|---|---|
| `effectiveLevelCap(config)` = `min(maxLevel, contentCap ?? maxLevel)` | `effective_level_cap(max_level, content_cap)` | Pass `content_cap = max_level` when `Progression.contentCap` is unset. |
| `clampLevel(level)` = `max(1, min(level, cap))` | `clamp_level(level, cap)` | `Number(level) || 1`: 0 maps to 1. |
| `maximumAllowedExperience` = `max(0, table[cap] - 1)` | `maximum_allowed_experience(cap_level, thresholds)` | Returns `None` if `cap >= len` (JS throws); JS callers validate `maxLevel <= 78` with an 80-entry table, so a valid cap always has an entry. |
| `clampTotalExperience(total)` = `max(0, min(total, maxAllowed))` | `clamp_total_experience(total_exp, max_allowed_exp)` | Total for all `u64`. |
| `applyAward(current, requested)` | `apply_exp_award(current_exp, requested_exp, max_allowed_exp)` | Exact for all C4 values (far below `2^53`); the checked saturating add extends the function to the whole `u64` range without overflow. |
| `levelForExperience(total, fallback)` | `level_for_experience(total_exp, fallback, cap_level, thresholds)` | Clamps total internally, scans for the highest matching level, treats a missing table index as threshold 0 (JS `experience[level - 1] || 0`), clamps fallback to `[1, cap]`. |
| `applyAward` then `levelForExperience` (kill/quest call sites) | `resolve_exp_progression(current_exp, requested_exp, current_level, cap_level, thresholds)` | One call for runtime award paths; `current_level` is the `levelForExperience` fallback, matching `actor.fetchLevel()`. |

Rust `ExperienceTable::exp_for_level(level)` returns `levels[level - 1]`; the cap bound needs the
0-indexed `levels[cap]` (equivalently `exp_for_level(cap + 1)`), which is why the core takes the
slice directly. For a valid C4 config (`1 <= cap <= 78`, 80-entry table), the verified core agrees
with every one of the 20,471 JS golden vectors.

## Runtime integration (EXP progression)

`crates/l2-progression-verified` is a workspace member and compiles with normal Cargo. A runtime
EXP award path should depend on it (path dependency) and call the verified functions rather than
duplicating cap/award/level logic:

```rust
use l2_progression_verified::{effective_level_cap, resolve_exp_progression};

let cap = effective_level_cap(config.general.max_level, config.general.max_level); // or Progression.contentCap
let thresholds = &world_data.static_world.experience().levels;
let p = resolve_exp_progression(
    current_exp as u64,
    requested_exp as u64,
    current_level,
    cap,
    thresholds,
);
// p.accepted: granted EXP to announce; p.discarded: cap overflow;
// p.total_exp / p.level: values to persist and apply on level-up.
```

The native player-kill EXP/SP grant in `crates/l2-server` calls these helpers
(`crates/l2-server/src/game_server/progression.rs`, merged in `pmbstyle/L2Solo#419` / commit
`67f4cf07f`), and the party-kill, death-penalty, quest-commit, persistence and living-world paths
now call the verified core's `resolve_exp_progression` / `level_for_experience` helpers as well;
`Progression.contentCap` is validated from config and passed through `effective_max_level()`. Base
EXP, the level-gap factor, rate multipliers and rounding stay `f64` in the runtime and are covered
by the JS parity / regression suites and `verification/c4` oracle vectors, not by this proof; see
[`COVERAGE.md`](COVERAGE.md).

## C4 clean-room reference model (progression & rewards)

`formal/c4-spec` is a hand-written Lean 4.36 specification of the C4 progression,
reward, D2 drop/spoil, D2 trade receiver capacity, D3a Strong Type NPC max HP, D2-1 castle
shop tax/treasury, D3b shot stock/load/multiplier, D4 movement/restart component and D2-4 personal
warehouse capacity/Expand Storage/ExStorage/admission rules, and the D2 coverage slice (inventory/items/enchant/craft/store, trade escrow/settlement and shop price/buy guards) that does **not** depend on Aeneas or
Mathlib. It models exact integers/rationals and proves 5,437 audited C4Spec properties of those models (baseline 5,117 + Goal v14 additions)
(`C4Spec/Progression.lean`,
`Rewards.lean`, `Party.lean`, `DeathPenalty.lean`, `Resurrect.lean`, `Quest.lean`,
`Karma.lean`, `Pvp.lean`, `Drops.lean`, `Npc.lean`, `Trade.lean`, `Economy.lean`, `Shots.lean`, `Movement.lean`, `Restart.lean`, `Warehouse.lean`, `Items.lean`, `Inventory.lean`, `Enchant.lean`, `Requirements.lean`, `Craft.lean`, `Store.lean`, `LevelUp.lean`, `Eligibility.lean`, `ExpMul.lean`, `Sp.lean`, `QuestState.lean`, `Pet.lean`, `Rounding.lean`, `Rng.lean`): award conservation and clamping, level
resolution/monotonicity, gap-factor bounds/antitonicity, overhit bounds, party bonus/cutoff/share
invariants, death v2.1 linear taper/truncation/interval, enemy/war either-direction quartering, gated peace cell, special-zone multiplier, dontDecexp and lucky/no-penalty predicates, resurrection bounds,
quest EXP/SP and Adena floor-scaling laws, karma wash/loss bounds, PvP/PK kill-outcome and tally
transitions, Deep Blue gap/penalty/Adena-normalization laws and spoil 4-decimal round-half-up,
guaranteed/remainder split and yield bounds, Strong Type NPC max HP `max(1, roundHalfUp(base *
maxHpMul))` half-point tie/min-1/monotonicity laws, player trade raw-row/weight give-away allowance,
row-freed and MAX_STACK merge-cap laws, and castle tax quote/display/charge, quote invalidation,
Aden tribute and per-treasury cap laws, and shot grade tables, compatibility, action selection,
weapon cost, grade flags, charge/discharge state machine and P.Atk/M.Atk/heal/effect-land/cast-time
multipliers, D4 fall threshold/damage/HP-floor, immobile-tolerance, underground-snap and restart karma/chaotic-index/gatekeeper-offset components, personal warehouse C4 capacity/Expand Storage/ExStorage/admission laws, strict/permissive stackable defaults, restricted/pet-locked item predicates, inventory slot/weight/pickup and Weight Penalty threshold/effect laws, enchant catalog/target/safe/chance/crystal and crystal/break-yield laws, craft level/learning/limit/success/station laws, private-store limit/restriction/buy-settlement laws and shop price/buy-guard integer admission laws, D1 level-up/eligibility/expMul/SP/quest-state/items/kill-credit/beginner-policy/clan-SP/pet models, D3 seven-flag requirement bitmask/condition/weapon-mask laws and enchant step/per-grade/saturation/monotonicity laws, and D8 JS round/floor/ceil plus RNG unit-interval/roll-boundary/weighted-selection laws. Goal v11 model-sync adds Combat shield block-first/conditional-perfect and magic crit-before-resist models (4 named crit-branch theorems; renamed/updated proof names) and Manor C4 accounting/reserve/settlement/config-window models (27 theorems). `formal/c4-refinement` bridges the extracted Lean models to `C4Spec` and proves 105 audits across 15 modules in Goal v14 (up from 96 audits / 13 modules: `Economy`, `Enchant`, `Geodata`, `Progression`, `ShopPrice`, `Siege`, `Warehouse`, `WeightPenalty`, `Servitor`, `HardCaps`, `Combat`, `EnchantScaling`, `Requirements`, `Reflection`, `Vitals`; Goal v14 adds `Reflection.lean` and `Vitals.lean` and extends `Geodata.lean` with LOS theorems; `referenceProofDebt` 0); 27 bridged (25 proven + 2 runtime-equivalence), 9 refined. The 3 P3 pure-Lean closures are preserved.

Runtime `f64` behavior (base EXP multiplication, `powf` gap factor, overhit/party/quest/resurrection
rounding, WIT stat lookup, drop/spoil rates, Deep Blue level gaps, Strong Type max HP base/mul
products, target/PvP/race/undead damage-modifier products and the loaded-NPC key-domain/trait/passive census, trade receiver load projection, restart polygon/nearest-distance selection, ValidatePosition hypot arithmetic, RNG draws, castle tax SQL/observer wiring and shot
formula/cast-time f64 evaluation, the D2 coverage f64/trigonometry/RNG/SQL paths (weight/pickup load sums, shop price rounding, craft RNG/load, enchant RNG, scatter trigonometry and store capacity/weight), and the D3 coverage pass f64/RNG rules (hit/attack timing, physical/blow/magic formulas, shield/perfect block, blow land, magic success/resist, effect land, lethal, cast-break, overhit capture, regen, weight arithmetic and SA/set/enchant-scaling runtime paths)) is deliberately
classified **tested-only** and pinned by independent
oracle vectors in `verification/c4/oracle-vectors/`, generated from public C4 references and the
pre-cutover JS reference (never from Rust). Reference divergences and fixed player-core gaps are
recorded in [`verification/c4/gap-report.md`](c4/gap-report.md) and
[`verification/c4/rule-registry.json`](c4/rule-registry.json). The D1–D8 coverage matrix
([`verification/c4/coverage-matrix.json`](c4/coverage-matrix.json) / `coverage-matrix.md`) and
`check-coverage.py --check` track rule closure, status honesty and plan/issue ownership for every
domain area.

The D3 coverage pass (`feat/c4-cov-d3`, model/verification only, stacked on the D4/D5 coverage head `3513a83b7` and baseline metadata refreshed to `3513a83b7f37917aa89710a9e68d69fa02c81992`) completes the D3 reference model without runtime changes: 71 D3 registry rules (49 tested-only, 2 proven, 2 modeled-invariant, 18 open-gap) plus 11 area roll-ups cover every D3a/D3b proposed rule; 11 new oracle-vector files and 19 added shot cost-modifier vectors add 1,886 vectors (2,203 D3 vectors; combined 102 files / 7,184 vectors and 434 citations); `C4Spec/Requirements.lean` (26 theorems) and D3 `C4Spec/Enchant.lean` stat-scaling proofs (18 theorems) bring the clean-room audit to 1,554 theorems at the D3 pass (1,560 after the theorem-audit governance pass). `req.bitmask_evaluator` and `enchant.stat_scaling` are `modeled-invariant` clean-room claims with no Aeneas refinement or Rust consumer; the runtime stays frozen. Parked/unmerged runtime slices (heal/item skills, shield, effects, NPC active skills, pet/cubic, cast-break) are recorded as open/partial gaps under issues 330/331/329/293/343/344/345/346/361 instead of being claimed as implemented; D3 review fixes pin JS/native cleanse/cancel/negate/bane semantics, weight tables, native pDef/mDef guards and the G-06 overhit tracking issue. The coverage hardening pass (`feat/c4-cov-harden`, model/evidence/status only, stacked on develop `529780d66`) adds 9 targeted vectors (`alliance.identity_and_relations` 1->5, `quest.abort_cleanup` 3->8) for 7,184 total, corrects all 2,536 `jsRef` symbol claims (0 absent; 27 rules with `nativeRef`), adds `provenScope` to the governance-pass 14 proven rules/rows (5 full, 8 component, 1 bounds; final M5 expands to 33: 30 full, 3 component) and records 17 decision-register entries plus `relatedIssues`/`relatedRules` links; see `verification/c4/README.md` proof-scope table and `verification/c4/gap-report.md` section 11. The reviewed delta adds the `l2solo-js-pledge-helpers` citation (434 citations), real ClanService/PledgeHelpers/response-index/ClanWarRules jsRef provenance for alliance display/refusal, and the audited `clampLevel_idempotent`/`clampLevel_monotone_level`/`applyAward_current_le_max` claims for the progression rules. The `feat/c4-cov-catalog` pass on top adds `coverage-requirements.json`/`.md` (298/298 proposed IDs: 284 exact + 12 alias + 2 out-of-scope; extras 20; D8 requirements 8/8; out-of-scope boundaries 12/12; rules 316/316) and extends `check-coverage.py` to enforce catalog closure plus `provenScope`, `nativeRef`, `relatedIssues`, `relatedRules`, `plan`, `dataEvidence` and decision-register rules; see `verification/c4/gap-report.md` section 12.

**Final integrated clean-room/refinement state (Goal v11 historical snapshot; Goal v9 reference/residual closure + Goal v10 runtime-target freeze + Goal v11 model-sync freeze; M5 depth baseline `develop` `ec1b426e3`).** Superseded by the Goal v14 current-truth section above; counts/labels here describe the Goal v11 model-sync freeze. Goal v11 model-sync resolves MSD-01..MSD-03 and syncs C4Spec/Combat, C4Spec/Manor, proofs and oracle vectors to the Goal v10 target (`modelSyncDebt` 0; `readyForRuntime` true); `formalProofDebt` in `verification/c4/runtime-target-matrix.json` remains 33 formal-only items (proof-debt 22 / runtime-dependent 11 / semantic-target 0; 17 bridged rules = 15 proven + 2 partial; 9 refined; no fake bridge or partial-to-proven drift; death/party Aeneas deferral to Goal v14 clean-core runtime). C4Spec: 5,008 audited theorems (Combat +4, Manor +27; 4,977 at Goal v9) across the proof modules listed in `verification/c4/lean-assets.md` section 8 and `COVERAGE.md` section 8.5; the depth modules are listed there and the Goal v8 closure adds the D-02/D-03/D-04/D-07/D-09 and D-11 model/vector updates. Refinement: 62 audited theorems in 8 modules (Economy, Enchant, Geodata, Progression, ShopPrice, Siege, Warehouse, WeightPenalty); 17 bridged rules (15 `proven`, 2 `partial`); 9 rules classified `refined`; both partial rules (`enchant.chance_and_safe`, `siege.castle_services_and_recovery`) are closed to explicit ceilings; `weight.penalty_grade_and_effects` is proven/full in `C4Spec.Stats` with `refinementStatus: none` while frozen-parity `C4Refinement.WeightPenalty` theorems remain on `inventory.weight_limit_and_penalty`. Kernel counts: Progression 13, C4Lean 20, Economy 9, Combat 7, Stat 7, Geodata 9, Planner 9, Wish 11. Current closure: jsRef 2536/2536, 102 files / 7,343 vectors, 531 citations, 411 divergences across 221 rules (all with public citations, 29 decisions), 14 tables / 5 audits, catalog 298/298, 4,699 rule theorem claims; conformance pass 117 / fail 17 / unsupported 76 / not-executed 106; adapter 4,296 handled / 3,416 supported = 3,314 pass / 102 fail / 880 unsupported; existing-oracle 549 (7.48%; 626 file-level); union 3,911..3,911 / 7,343 (53.26%); mismatch 17 rules / 102 vectors / 0 new-finding; crosswalk 19 entries / 12 explained runtime-lag / 2 unsupported / 0 unapplied; blocking 79 PASS; existing tests 40/40; `modelSyncDebt` 0 resolved. Goal v9 adds the DEC-11/DEC-16 final reference decisions, D-07 pet fixed-split EXP+SP expMul parity, party public corroboration, restore-200 binary formula with caster-stat/WIT ceiling, weight Lv4 complete-review disposition, shop tax-complement parser provenance with token-name ceiling, servitor binary scope ceiling, and #143 resolution; Enchant/Siege partials and weight refinement remain explicit ceilings, and death/party Aeneas refinement is intentionally deferred to Goal v14 clean-core runtime (no bridge against frozen legacy kernels). All historical `1,560`/`9` counts in this section are governance-pass snapshots; the final numbers above and in section 13 of the gap report are authoritative. The Goal v8 reference closure (D-01..D-10 final/resolved/no-change; D-11 resolved) and Goal v9 residual closure, with their frozen-runtime clean-core follow-ups, are recorded in the registry/DEC register; no runtime/data file changed.

```bash
# C4 spec build + no-sorry scan + axiom audit (Goal v14: 5,437 audits; baseline 5,117; Goal v12 was 5,045)
bash verification/check-proofs.sh c4-spec
# Aeneas bridge build + axiom audit (Goal v14: 105 audits across 15 modules; Goal v12 was 68)
bash verification/check-proofs.sh c4-refinement
# Oracle vectors / hash drift and public citation/confidentiality check
node verification/c4/gen-oracle-vectors.mjs --check
node verification/c4/gen-crosscutting-catalog.mjs --check
python3 verification/c4/check-citations.py --check
python3 verification/c4/check-jsref-symbols.py --check
# Lean formalization depth matrix (v2.0) drift and taxonomy/closure check
node verification/c4/gen-depth-matrix.mjs --check
python3 verification/c4/check-depth.py --check
# Cross-crate theorem-audit closure (declared/claimed theorems vs CheckAxioms)
python3 verification/c4/check-theorem-audits.py --check
```

The v2.0 reference model adds a per-rule **Lean formalization depth** layer on top of the v1.0
coverage closure: `verification/c4/lean-depth-matrix.{json,md}` classifies all 316 rules by
level A-E (`proven-full`, `proven-component`, `math-model`, `data-invariant`,
`vector-only/out-of-scope`), current `leanStatus`, formalizability, target level, priority,
owner and gap/issue, generated from the per-shard `verification/c4/depth/*.json` annotations.
The new additive `leanStatus` values `math-model` and `data-invariant` require Lean
modules/theorems plus oracle vectors (and `dataEvidence` for data invariants). See
`verification/c4/README.md` "Lean formalization depth (Reference Model v2.0)".

**Final M5 completion (`develop` `ec1b426e3`):** 316/316 rules at target; **0 not-modeled, 0 below-target**; current = targets A 83 / B 116 / C 89 / D 28 / E 0. Per-domain depth table, D-rule dataEvidence, module lists and the P2 closure matrix are in `COVERAGE.md` section 8.5 and `verification/c4/gap-report.md` section 13; `verification/c4/lean-assets.md` section 8 lists the final modules and audit counts.

`verification/check-proofs.sh all` still covers only the three original canonical Aeneas-verified
cores; `all-promoted` adds the five promoted prototypes, and `verification/check-proofs.sh c4` runs
both C4 targets. The C4 model is checked by its own path-filtered workflow
`.github/workflows/c4-verification.yml` and is not a Cargo dependency.

## CI

`.github/workflows/lean-verification.yml` is an independent, path-filtered workflow and is not part
of `pr-checks.yml`. It triggers on the verified/Lean/verification paths, `Cargo.toml`,
`Cargo.lock`, and the runtime call sites listed in the layout table (including the five promoted
prototype cores and their `l2-*-core` consumers). It has three jobs:

1. `progression-core` (light, <1 min): Cargo tests for all eight verified crates, JS parity vector
   drift, static sorry/admit scan across all eight Lean crates.
2. `lean-proofs` (heavy): installs the pinned Aeneas tarball (bundled matching Charon; 870 MB
   download) and Lean 4.36.0 via elan, installs Rust `nightly-2026-11-25` with `rustc-dev`,
   `llvm-tools` and `rust-src`, then runs
   `VERIFY_KEYS="progression c4-rules economy" verification/aeneas/verify.sh` (extraction drift, proofs and
   axiom audits for the three canonical cores). Keeping the canonical set here means this job's
   runtime and disk footprint do not grow.
3. `promoted-lean-proofs` (heavy matrix, `fail-fast: false`): one matrix job per promoted prototype
   (`combat`, `stat`, `geodata`, `planner`, `wish`) runs `VERIFY_KEYS="<key>"
   verification/aeneas/verify.sh` on its own runner. Each job builds exactly one Lean project, so a runner
   materializes at most one ~7.3 GB Mathlib `.lake/packages` tree; the matrix jobs share the cached
   Aeneas/Charon toolchain. Timeout: 45 minutes per prototype job.

The heavy jobs require **network access** (GitHub release tarball, elan/Lean toolchain, Rust
nightly components, and Lake fetching the Aeneas mathlib v4.36.0 dependency/cache) and roughly
**10-12 GB of free disk** per runner for the toolchain plus the unpacked Lake Mathlib cache
(~7.3 GB per Lean project). A cold canonical run on a GitHub-hosted runner measured ~5 minutes for
the three-project `lean-proofs` job (the mathlib cache decompresses in under a minute); each
single-prototype matrix job has the same footprint and a 45-minute timeout. If the team wants PR CI
to stay light, the heavy jobs can be gated to `workflow_dispatch`/label without affecting the
crate tests or the light job.

The C4 reference workflow `.github/workflows/c4-verification.yml` keeps its `c4-spec` job lean: besides spec/audit, oracle-vector/citation drift, coverage/registry closure and the read-only D2 data-invariant baseline check and the D2-11 full-snapshot reconciliation audit, it runs the runtime target matrix drift guard (`node verification/c4/check-runtime-target-matrix.mjs --check`) and its selftest (`--selftest`) before the Lean build; the `c4-refinement` job builds and audits the bridge; the matrix selftest runs 197 cases and the reference-status selftest 102 cases.

Normal `cargo build`/`cargo test` never depends on Charon, Aeneas or Lean.

## Limitations

See [`COVERAGE.md`](COVERAGE.md) for the full proven / tested-only / out-of-scope matrix for all
eight promoted pairs, the exact Aeneas f64 blocker, and the empirical evidence used to keep the
base-EXP and gap-factor formulas in `f64` rather than replacing them with an integer
approximation. §9 records per-pair limits for the five promoted prototypes (for example the
continuous `f64` counterparts of combat rules, the unproven general recursion of
`merged_branches`, and high-level geodata/planner algorithms that stay tested-only).

## Reference semantics note

The authoritative pre-cutover JS reference is the commit immediately before the native cutover
(`2dc729593^`, also present at `b7df731ac`); the older snapshot `559c85a0b` predates several C4
rule fixes. The pre-cutover JS `DeathExperience` delegates to `C4RulesNative.deathExpLossBps` (10% / 7% / 4%
by level bracket, quartered in clan war/festival) rather than the older linear `6.5 - 0.07 * level`
taper. Those 10/7/4 brackets are retained only as frozen pre-v2.1 runtime-parity semantics
(`l2-c4-rules-verified::death_exp_loss_bps`, frozen fixtures); the canonical v2.1 death model is the
linear taper with enemy/war either-direction quartering, gated peaceCell, special-zone multiplier
and dontDecexp in `C4Spec/Proofs/DeathPenalty.lean` (see `COVERAGE.md` §6 and the registry).
