# C4 Conformance Report

> Generated deterministically by `verification/c4/conformance/gen-conformance-report.mjs --write` from `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json` and optional `handoff-notes.md`. Do not hand-edit; `--check` fails when this file, `conformance-report.json` or `handoff.md` is out of sync. No timestamps or machine paths; provenance is input content hashes only. Explicit baseline labels (e.g. develop baseline commit) appear only as prose in notes/model-corrections, never as provenance.

## Provenance

| Input | SHA-256 | Bytes |
| --- | --- | --- |
| mapping.json | `9142b547b802ece244387a59a9ea8442547f8389e0d23486607bf1928af72447` | 646,959 |
| adapter-results.json | `ae22ec8d5f766cd0b9ed974b493efe8e017eefdc70dfc5bde1170db67d1ee5de` | 368,734 |
| existing-test-results.json | `b6a711b45919a56f181b1fe799c62a3c189c63cfca15fa17b5079f36bb1193a6` | 6,341 |
| blocking-rules.json | `7dee3d19237ce58eb3f564f1373521a5d51194a9ce0fbd06e031f7e133b9357d` | 5,058 |
| handoff-notes.md | `fe861659ea4e87a75c44a74d4f30940d46028f0642e0963eba48bc81d8af410e` | 65,969 |
| verification/c4/reference-divergences.json | `35e489fa76b737c37f57cb5468a85e49372a3d8b3ccd15e2a988678094514627` | 738,814 |
| divergence-crosswalk.json | `6fec7912bd48ba7798d863b01caa6bf08395d44cd9293c18a4210e942bc55f90` | 5,297 |
| model-corrections.json | `4f4ab24a5b3211ee73312ff2201943743030e2814b432e58a1ac057689387b3a` | 26,456 |

## Overall summary

| Metric | Value |
| --- | --- |
| Rules mapped (`rule-registry.json`) | 316 |
| Rules with any mapped result (existing test and/or adapter-handled, incl. unsupported-only) | 211 |
| Rules with no mapped executor result (not executed) | 105 |
| Rule execution status | pass 119 / fail 5 / unsupported 87 / not-executed 105 |
| Oracle vectors: adapter-handled (incl. unsupported) | 6,002 / 7,428 (80.8%) |
| Oracle vectors: adapter supported (pass+fail) | 5,133 / 7,428 (69.1%) |
| Oracle vectors: existing oracle tests executed | 549 / 7,428 (7.39%); file-level vectors in linked oracle files: 626 |
| Oracle vectors: combined union lower..upper bound | 5,260..5,260 / 7,428 (70.81%..70.81%) - exact at rule level; overlap 10 rule(s) / 422..422 vector(s) |
| Oracle files / vectors | 103 files / 7,428 vectors |
| Existing C4 Rust tests | 6 binaries, 40 tests: 40 pass, 0 fail, 0 ignored |
| Adapter execution (handled vs supported) | 207 rules with adapter; 180 rules with supported verdict; 27 all-unsupported; 7,428 vectors, 6,002 adapter-handled (incl. unsupported), 5,133 adapter supported (pass+fail); 5,122 pass; 11 fail; 869 unsupported |
| Failures | 11 adapter vector failure(s); 0 existing test failure(s) |
| Mismatch candidates vs documented divergences | 11 vector(s) across 5 rule(s): 5 documented-divergence rule(s), 0 new finding rule(s) |
| New conformance findings | 0 vector(s) across 0 rule(s) -> new handoff/issue candidate |
| Unsupported vectors | 869 vector(s) across 88 rule(s); 27 all-unsupported adapter rule(s) (not executable) |
| Uncovered rules | 28 (class `uncovered`); 105 rule(s) with no mapped executor |
| Handoff priorities | P0 15, P1 42, P2 2, none 257 |
| Model correction status | 11 decision(s); pending model correction: 0 rule(s) (-); follow-up: 0; open: 0 |
| Pending model correction rules | none |
| Blocking gate | PASS - 75 blocking rule(s) configured; existing tests pass |

## Advisory vs blocking groups

**Advisory group (never fails CI).** All mapped rules that are not listed in blocking-rules.json, together with adapter vector mismatches, unsupported vectors, uncovered/handoff items and runtime-path rules, are advisory: reported in conformance-report.{json,md} and uploaded as a CI artifact, but never fail the workflow. Rules: 241 of 316.

**Blocking group (fails CI).** Blocking gate: the six existing C4 Rust conformance test binaries (always blocking and also exercised by pr-checks.yml) plus every rule id listed in blocking-rules.json. A blocking run fails when any existing test fails or the run is incomplete, or when any listed rule has a failing/unsupported vector or no passing executor result. Rules: 75; existing test binaries: 6.

Every rule starts advisory. A rule or cohesive group is promoted to `blocking-rules.json` only after its adapter and/or linked existing tests pass consistently; see `verification/c4/conformance/README.md` for the promotion policy.

### Blocking rule gate

| Rule | Status | Reasons |
| --- | --- | --- |
| `adena.wire_cap` | pass | - |
| `aggro.spawn_grace` | pass | - |
| `clan.member_limit` | pass | - |
| `clan.name_validation` | pass | - |
| `clan_war.direction_and_state` | pass | - |
| `craft.recipe_data` | pass | - |
| `damage.reflection` | pass | - |
| `data.c4_table_schema` | pass | - |
| `death.karma_item_drop` | pass | - |
| `drop.chance_roll` | pass | - |
| `drop.deep_blue` | pass | - |
| `drop.group_rate` | pass | - |
| `drop.item_selection` | pass | - |
| `effect.buff_slot_limits` | pass | - |
| `enchant.chance_and_safe` | pass | - |
| `enchant.crystal_yield` | pass | - |
| `enchant.outcome_and_break` | pass | - |
| `enchant.valid_target` | pass | - |
| `exp.acquired_exp` | pass | - |
| `exp.level_gap_factor` | pass | - |
| `fishing.extractable_catch` | pass | - |
| `geodata.astar_heuristic` | pass | - |
| `geodata.cell_step_rule` | pass | - |
| `geodata.region_cell_index` | pass | - |
| `hit.effect_land` | pass | - |
| `inventory.capacity` | pass | - |
| `inventory.pickup_capacity` | pass | - |
| `inventory.weight_limit_and_penalty` | pass | - |
| `item.data_reference_integrity` | pass | - |
| `karma.town_travel_bot` | pass | - |
| `manor.harvest_chance_and_yield` | pass | - |
| `manor.seed_catalog` | pass | - |
| `manor.sow_chance` | pass | - |
| `math.f64_rounding` | pass | - |
| `progression.exp_cap_award` | pass | - |
| `progression.level_resolution` | pass | - |
| `progression.max_level` | pass | - |
| `progression.overcap_policy` | pass | - |
| `pvp.flag_trigger` | pass | - |
| `pvp.kill_credit` | pass | - |
| `pvp.zone_suppression` | pass | - |
| `quest.adena_scaling` | pass | - |
| `quest.beginner_reward_policy` | pass | - |
| `quest.declarative_deliver_gather` | pass | - |
| `quest.declarative_requirements` | pass | - |
| `quest.declarative_reward_choice` | pass | - |
| `quest.definition_integrity` | pass | - |
| `quest.forest_watch_chain` | pass | - |
| `quest.kill_credit` | pass | - |
| `quest.reward_scaling` | pass | - |
| `regen.tick_formula` | pass | - |
| `req.bitmask_evaluator` | pass | - |
| `req.gear_requirements` | pass | - |
| `restart.escape_recall` | pass | - |
| `resurrect.death_restoration` | pass | - |
| `resurrect.entitlement_lifecycle` | pass | - |
| `resurrect.restore_percent` | pass | - |
| `resurrect.skill_recovery` | pass | - |
| `rng.roll_semantics` | pass | - |
| `servitor.exp_penalty` | pass | - |
| `shop.sell_price_and_guards` | pass | - |
| `shot.loading_consumption` | pass | - |
| `skill.item_skill_use` | pass | - |
| `skillreq.weapon_mask_and_weapons_allowed` | pass | - |
| `sp.give_sp_skill` | pass | - |
| `spoil.chance_and_amount` | pass | - |
| `stack.split_merge_cap` | pass | - |
| `stats.accuracy_evasion_crit_speed` | pass | - |
| `stats.attack_defense_formulas` | pass | - |
| `stats.base_stat_composition` | pass | - |
| `stats.conditional_stat_gating` | pass | - |
| `stats.vitals_and_load` | pass | - |
| `trade.capacity_guards` | pass | - |
| `warehouse.deposit_withdraw_conservation` | pass | - |
| `zone.peace_attack_refusal` | pass | - |

## Model correction status (lead decisions)

- **Pending model correction**: none — all recorded model decisions are final in this baseline.

| Decision | Topic | Status | Rules | Note |
| --- | --- | --- | --- | --- |
| D-01 | Death penalty loss model (death.exp_loss_brackets / quarter_penalty / interval rounding + death oracle vectors) | model correction applied - final (C4-internal-canonical; frozen runtime clean-core update tracked separately) (Goal v15 one-pass clean-core runtime handoff) | death.exp_loss_brackets, death.quarter_penalty, death.level_interval_rounding, death.penalty_context_derivation, death.lucky_protection, death.no_penalty_contexts, death.karma_item_drop | v2.1 death model finalized in C4Spec/vectors/registry (internal four-build reference review; not a public citation): linear taper percent=max(4,10-(level-1)/8) with integer truncation normal floor(span*halfBps/20000) and quarter floor(span*halfBps/80000); enemy/war relation in either direction or festival quarters to ... |
| D-02 | clan_war.declaration_requirements | model correction applied - final (C4-internal-canonical; frozen runtime clean-core handoff #364/#334) (Goal v15 one-pass clean-core runtime handoff) | clan_war.declaration_requirements | D-02/DEC-14 final: both declarer and target require clan level >= 3 and >= 15 members; target member minimum is waived only for a return declaration; declarer minimum is never waived; max 30 outgoing wars; admin switch can disable member-count check. C4Spec/Clan, proofs, clan-war vectors and rule are final. Frozen run... |
| D-03 | clan_war.period_and_cooldown | model correction applied - final (C4-internal-canonical: 24h timeout, no server-enforced 5-day check; public 5-day rule recorded divergence; runtime handoff #334/#364) (Goal v15 one-pass clean-core runtime handoff) | clan_war.period_and_cooldown | D-03/DEC-15 final: internal canonical = observed 24h default war timeout (warTimeoutSec 86400 s; reference DB timeout-end status) and no server-enforced 5-day re-declaration check. The public 5-day client/guide restriction is a recorded public divergence with unconfirmed enforcement layer; bot timers remain L2Solo sim... |
| D-04 | clan_hall.auction_and_rent | model correction applied - final (C4-internal-canonical: nDay pass-through default 7; 24h/8-fail payment; static per-hall table; L2Solo 1-day/round/2-week reserve policy; runtime handoff #349) (Goal v15 one-pass clean-core runtime handoff) | clan_hall.auction_and_rent | D-04 final: clan-hall auction/rent edges and rent/deposit schedule finalized (seller-chosen nDay pass-through default 7; auto-sale 7d/10% tax; deposit from warehouse at listing, returned on sale, forfeited cancel/no-bids; 10% bid-cancel/sale tax; no reserve floor; 7-day sale-cancel lockout; seller-set minimum bid; top... |
| D-05 | manor.order_and_trade | model correction applied - final (C4-public C4 accounting target; reference-perfect defaults; runtime handoff #348) (Goal v15 one-pass clean-core runtime handoff) | manor.order_and_trade | D-05 final: C4 accounting target = seed sales credit treasury; 06:00 projected seed+crop cost reserve/debit; 20:00 90% mature-crop transfer with 10% retained and unspent-reserve refund; crop procurement debit plus 5% floor cross-territory commission; 20:00-06:00 config window; 20:06 turnover boundary (72,360,000 ms). ... |
| D-06 | death.lucky_protection | no model change (Goal v15 one-pass clean-core runtime handoff) | death.lucky_protection | No model change; Lucky protection level<5 when skill 194 is known (second user-info counter semantics) is carried by the v2.1 D-01 wording; D-06 records no additional model change. Goal v15 one-pass clean-core runtime handoff. |
| D-07 | exp.exp_mul_application (EXP/EXPSP multiplier applies to EXP and SP) | model correction applied - final (C4-internal-canonical EXP+SP; frozen runtime clean-core handoff #322/#387) (Goal v15 one-pass clean-core runtime handoff) | exp.exp_mul_application | D-07 final: shared EXP/EXPSP multiplier applies to both EXP and SP in kill, party, quest and pet fixed-split pipelines (four-build reference review; public emulators align). C4Spec/ExpMul (kill/quest round-half-up; pet fixed split integer truncation via petTrunc/petOwnerAward/petShareAward), C4Spec/Party.postShareSp a... |
| D-08 | Party rewards (party.reward_scope, exp.party_bonus_table, exp.party_valid_cutoff, exp.party_shares) | model correction applied - final (C4-internal-canonical; frozen runtime clean-core update tracked separately) (Goal v15 one-pass clean-core runtime handoff) | exp.party_bonus_table, exp.party_valid_cutoff, exp.party_shares, party.reward_scope, party.group_scope | v2.1 party model finalized in C4Spec/vectors/registry (internal four-build reference review; not a public citation): 10-entry bonus table [1.0,1.0,1.3,1.39,1.5,1.54,1.58,1.63,1.67,1.72]; empty or eligibleCount>9 falls back to 1.0; lowLevelCount excludes maxLevel-level>=20 members from bonus count only; low-level membe... |
| D-09 | exp.overhit_bonus | model correction applied - final (C4-internal-canonical double+truncate; runtime handoff #361) (Goal v15 one-pass clean-core runtime handoff) | exp.overhit_bonus | D-09 final: EXP-only multiplier 1 + min(0.25, overkill/maxHP) (cap 1.25, hit type 7); rounding/order = double+truncate (four-build reference review). C4Spec/Rewards overhitBonus/adjustedExp/applyOverhitRatio truncate the double product; exp-overhit vectors pin truncation including a half-tie case; exp.kill_pipeline_ro... |
| D-10 | Strong Type | no change (publicly resolved; model retained) (Goal v15 one-pass clean-core runtime handoff) | exp.strong_type_reward, npc.strong_type_max_hp | Strong Type publicly resolved: lineage2wiki C4 skill pages document 4303 = 2x HP, 4304 = 3x HP and Feeble Type 4311 = 1/2 HP; l2hub covers the 4302-4311 family and the l2get 4303 page confirms 2x HP. The public/emulator-backed model already matches; the internal naming-scan question is closed. No C4Spec/vector change.... |
| D-11 | D-11 reference closure: pet, SA Magic Paralyze, weight penalty, shop-tax, drop/warehouse/death-drop/item provenance, servitor/overcap | resolved (reference/policy final; Goal v14 Lean Reference Completeness reference-perfect targets recorded in runtime-target-matrix; Goal v15 one-pass clean-core runtime handoff; reference proof obligations 0) | pet.owner_share, pet.death_loss, pet.damage_share, pet.level_penalty, pet.reward_pipeline, pet.xp_rates_and_caps, resurrect.pet, sa.weapon_procs, weight.penalty_grade_and_effects, inventory.weight_limit_and_penalty, regen.tick_formula, shop.castle_tax, drop.deep_blue, drop.amount_roll, spoil.chance_and_amount, inventory.pickup_capacity, warehouse.deposit_fee, death.npc_kill_item_drop, item.data_reference_integrity, servitor.exp_penalty, progression.overcap_policy, clan_hall.auction_and_rent | D-11 final reference-perfect targets: pet owner-retained split/death/2179 WIT-factor effective restore (WIT factor 1+bonus/100; power 200 WIT>=6 full; power100 WIT>=20; #295/#322); SA Magic Paralyze 120 s/20/wit/bindings 5% with 15 s compatibility policy (#329); weight canonical C4Spec.Stats with frozen-parity runtime... |

Baseline: Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization + Goal v15 one-pass clean-core runtime (2026-12-18; lead-decided; reference-perfect; Goal v13 reference-perfect baseline preserved): D-01..D-11 final/resolved/no-change with canonical model/vector updates and recorded Goal v15 one-pass clean-core runtime handoffs; pending count 0; modelSyncDebt 0; C4Spec 5437 declared theorem audits / 5152 rule theorem claims (5084 spec + 68 refinement; 9 helper lemmas unclaimed); C4Refinement 105 audits across 15 modules (27 bridged = 25 proven + 2 runtime-equivalence; 9 refined); pure-Lean gaps remaining 0; P3 closures 3; fake bridges 0; RTO 10 groups / 273 rule ids; leanCompleteness status lean-complete (43/5/252/16).

## Rules by conformance class

| Class | Rules | % rules | Executed | Passing | Failing | Unsupported | Not executed | Oracle vectors | Adapter handled (incl. unsupported) | Adapter supported (pass+fail) | Existing oracle executed | Union lower bound |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| vector-executable | 185 | 58.54% | 185 | 119 | 5 | 61 | 0 | 5,712 | 5,503 | 5,133 | 549 | 5,260 |
| known-divergence | 45 | 14.24% | 8 | 0 | 0 | 8 | 37 | 768 | 228 | 0 | 0 | 0 |
| uncovered | 28 | 8.86% | 17 | 0 | 0 | 17 | 11 | 462 | 249 | 0 | 0 | 0 |
| runtime-path | 31 | 9.81% | 1 | 0 | 0 | 1 | 30 | 287 | 22 | 0 | 0 | 0 |
| data-only | 17 | 5.38% | 0 | 0 | 0 | 0 | 17 | 64 | 0 | 0 | 0 | 0 |
| model-only | 10 | 3.16% | 0 | 0 | 0 | 0 | 10 | 135 | 0 | 0 | 0 | 0 |

## Rules and oracle vectors by domain

| Domain | Rules | Executed | Passing | Failing | Unsupported | Not executed | Oracle vectors | Adapter handled (incl. unsupported) | Adapter supported (pass+fail) | Existing oracle executed | Union lower bound |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| D1 | 51 | 51 | 31 | 2 | 18 | 0 | 2,021 | 2,021 | 1,653 | 54 | 1,653 |
| D2 | 40 | 30 | 23 | 0 | 7 | 10 | 1,064 | 669 | 596 | 121 | 717 |
| D3 | 71 | 60 | 30 | 1 | 29 | 11 | 2,244 | 2,103 | 1,919 | 78 | 1,925 |
| D4 | 43 | 24 | 12 | 1 | 11 | 19 | 864 | 613 | 539 | 296 | 539 |
| D5 | 20 | 10 | 4 | 1 | 5 | 10 | 289 | 132 | 94 | 0 | 94 |
| D6 | 54 | 22 | 9 | 0 | 13 | 32 | 611 | 235 | 123 | 0 | 123 |
| D7 | 34 | 11 | 7 | 0 | 4 | 23 | 218 | 112 | 92 | 0 | 92 |
| D8 | 3 | 3 | 3 | 0 | 0 | 0 | 117 | 117 | 117 | 0 | 117 |

## Oracle vector coverage

- Total: **7,428** oracle vectors in **103** files.
- Adapter-handled (incl. unsupported; runner `executed`): **6,002** (80.8%).
- Adapter supported (pass+fail, i.e. vectors with an adapter verdict): **5,133** (69.1%): 5,122 pass / 11 fail / 869 unsupported.
- Existing oracle-corpus tests execute **549** oracle vectors at vector level (7.39%); file-level vectors in linked oracle files: 626 (filtered/audit subsets execute fewer). Reported separately from adapters.
- Overlap: **10** rule(s) have both adapter-supported and existing-oracle-covered vectors (422..422 vector(s) overlap). Adapter supported + existing executed is therefore not additive.
- Combined per-rule union: **5,260..5,260** / 7,428 (70.81%..70.81%) - exact at rule level for this snapshot.

**Coverage statement:** at least 69.1% of oracle vectors have an adapter verdict (pass+fail); existing oracle-corpus tests additionally execute 549 oracle vectors at vector level (7.39%). See the union bounds and overlap above before combining them.

Oracle vectors are the committed vectors in verification/c4/oracle-vectors (103 files, 7428 vectors). adapterHandled = vectors handed to Rust adapters, including Unsupported outcomes (runner totals.executed). adapterSupported = vectors that received an adapter verdict (pass + fail); coverage percentages use adapterSupported / total, never adapterHandled. executedByExistingOracleTests = rule vectors actually executed by existing oracle-corpus tests that ran in existing-test-results.json (mapping executor.oracleVectorsExecutable = sum of existing-test-coverage vectorsByRule; filtered tests count only what they execute, e.g. karma-exp-wash.json 16 file vectors -> 2 executed); executableByExistingOracleTests/fileLevelByExistingOracleTests = rule vectors in the linked oracle files before filtering (mapping executor.oracleVectorsFileLevel). Reported separately from adapters. union lower/upper bounds are summed per rule as max(adapterSupported, existingOracleExecuted) and min(total, adapterSupported + existingOracleExecuted); they are exact when no rule mixes partial existing coverage with adapter verdicts. Overlap between adapter-supported and existing-oracle-covered vectors is bounded per rule by max(0, a+e-total)..min(a,e). adapterSupported + existingExecuted is never treated as additive when overlap rules exist.

## Existing C4 Rust test results

- Binaries: **6**; tests: **40**; pass: **40**; fail: **0**; ignored: **0**.
- Expected test binaries complete: **yes**.
- Mapping coverage: **40** mapped tests; oracle vectors file-level / executed by existing oracle-corpus tests: **626 / 549**.

| Binary | Target | Tests | Pass | Fail | Ignored |
| --- | --- | --- | --- | --- | --- |
| c4_conformance_server_pure | tests/c4_conformance_server_pure.rs | 2 | 2 | 0 | 0 |
| c4_damage_modifier_oracle_vectors | tests/c4_damage_modifier_oracle_vectors.rs | 4 | 4 | 0 | 0 |
| c4_death_oracle_vectors | tests/c4_death_oracle_vectors.rs | 4 | 4 | 0 | 0 |
| c4_parity_vectors | tests/c4_parity_vectors.rs | 19 | 19 | 0 | 0 |
| c4_reference_vectors | tests/c4_reference_vectors.rs | 5 | 5 | 0 | 0 |
| c4_world_oracle_vectors | tests/c4_world_oracle_vectors.rs | 6 | 6 | 0 | 0 |

Corpus mapping (`mapping.tests`, test assertions, not oracle-vector coverage):

| Corpus | Tests | Test assertions | Files |
| --- | --- | --- | --- |
| fixture | 26 | 1,958 | 4 |
| oracle | 14 | 549 | 7 |

Failed existing tests: none.

## Adapter results

- Rules with adapter: **207**; with supported verdict: **180**; fully passing: **115**; with failures: **5**; with unsupported: **88**; all-unsupported (not executable): **27**.
- Vectors: **7,428**; adapter-handled (incl. unsupported): **6,002**; adapter supported (pass+fail): **5,133**; pass: **5,122**; fail: **11**; unsupported: **869**; rules with adapter execution: **180**.

| Domain | Rules with adapter | Rules executed | Vectors executed | Pass | Fail | Unsupported |
| --- | --- | --- | --- | --- | --- | --- |
| D1 | 51 | 51 | 2,021 | 1,647 | 6 | 368 |
| D2 | 28 | 28 | 669 | 596 | 0 | 73 |
| D3 | 59 | 59 | 2,103 | 1,918 | 1 | 184 |
| D4 | 24 | 24 | 613 | 536 | 3 | 74 |
| D5 | 10 | 10 | 132 | 93 | 1 | 38 |
| D6 | 21 | 21 | 235 | 123 | 0 | 112 |
| D7 | 11 | 11 | 112 | 92 | 0 | 20 |
| D8 | 3 | 3 | 117 | 117 | 0 | 0 |

## Mismatch candidates and divergence cross-reference

Adapter mismatch candidates are cross-referenced read-only against Goal 5 `verification/c4/reference-divergences.json` and the hand-maintained `divergence-crosswalk.json`. Annotations: **documented divergence (confirm; not new)** when a recorded divergence explains the mismatches; **new handoff/issue candidate** when the mismatch is not in `reference-divergences.json` or an existing entry does not explain it. Unsupported vectors are adapter limitations, not mismatch candidates.

- Mismatch candidates: **11** vector(s) across **5** rule(s) (documented: **5** rule(s) / 11 vector(s); new findings: **0** rule(s) / 0 vector(s)).
- Unsupported vectors: **869** across **88** rule(s); with matching documented divergence ids: **68** rule(s).
- Divergence crosswalk entries: **10**.

### Documented divergences (confirm; not new) (5 rules)

| Rule | Domain | Vectors | Divergence IDs | Classifications | Assessment | Rust location | Issue | Model correction |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `rates.preset_normalization` | D1 | 5 | rates.preset_normalization#1 | documented_exception | rates.preset_normalization#1 (documented_exception, G-07 intentional: native accepts any positive finite xN while pre-cutover normalizePreset accepts only x1/x10/x50) is the documented divergence cov... | pureCore: crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier; runtime: crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile, crates/l2-server/src/game_server/progression.rs::grant_kill_experience, crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience, crates/l2-server/src/game_server/quests.rs::effective_quest_adena_rate | - | - |
| `rates.progression_profile` | D1 | 1 | rates.progression_profile#3 | f64_tested_only, documented_exception, documented_exception | rates.progression_profile#3 (documented_exception: L2NODE_PROGRESSION_RATE QA override read only by the pre-cutover JS profile) is the documented divergence covering this mismatch; confirm (not new). | pureCore: crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier, crates/l2-cold-world-core/src/rewards.rs::quest_rates, crates/l2-cold-world-core/src/rewards.rs::quest_adena_rate; runtime: crates/l2-server/src/config.rs::build_server_config, crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile, crates/l2-server/src/game_server/progression.rs::grant_kill_experience, crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience, crates/l2-server/src/game_server/quests.rs::apply_step_and_notify | - | - |
| `sa.weapon_passives` | D3 | 1 | sa.weapon_passives#1 | implementation_gap | sa.weapon_passives#1 (implementation_gap: HP Drain 6584 missing absorbDam correction; absorbDam/absorbDamMul and behind-target SA stats lost in hot stat pipeline) explains the new sa-weapon-6584 mism... | pureCore: crates/l2-items-core/src/equipment_skills.rs::situational_stats_for_items, crates/l2-items-core/src/equipment_skills.rs::condition_matches; runtime: crates/l2-server/src/data_loader.rs::load_weapon_sa, crates/l2-server/src/game_server/stat_sources.rs::apply_weapon_sa, crates/l2-server/src/game_server/stat_sources.rs::apply_equipment_item_skills, crates/l2-server/src/game_server/stat_sources.rs::hp_condition_thresholds_with_effects | https://github.com/TON14/L2Solo/issues/329 | - |
| `aggro.detection` | D4 | 3 | aggro.detection#1 | implementation_gap | aggro.detection#1 (implementation_gap: LOS treated clear, no festival-run state) explains the current out.engages mismatches (festival member/nonmember, no-los). | pureCore: crates/l2-hot-world-core/src/aosoa.rs::sweep_aggro; runtime: crates/l2-server/src/game_server/combat.rs::tick_npc_aggro, crates/l2-server/src/game_server/combat.rs::enter_npc_combat | https://github.com/TON14/L2Solo/issues/296 | - |
| `pvp.config_defaults` | D5 | 1 | pvp.config_defaults#1 | documented_exception | rule has matching divergence id(s): pvp.config_defaults#1; confirm they explain these mismatches (not new). | pureCore: crates/l2-c4-rules-core/src/pvp.rs::PVP_FLAG_MS, crates/l2-cold-world-core/src/pk_drop.rs::PK_DROP_MIN_PK; runtime: crates/l2-server/src/config.rs::pk_death_drop_chance | https://github.com/TON14/L2Solo/issues/332 | - |

### New conformance findings (new handoff/issue candidates) (0 rules)

None.


## Failures

### Adapter vector failures (11)

| Rule | Vector | File | Expected | Actual | Message | Assessment | Divergence IDs | Tracking issue | Model correction |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `aggro.detection` | festival-member-swarm-range-1200 | aggro-detection.json | {"engages":true} | (in message) | out.engages: expected true, actual false; note: pure sweep_aggro has no festival-run/member/swarm state (documented aggro.detection#1) | documented divergence (confirm; not new) | aggro.detection#1 | - | - |
| `aggro.detection` | festival-nonmember | aggro-detection.json | {"engages":false} | (in message) | out.engages: expected false, actual true; note: pure sweep_aggro has no festival-run/member/swarm state (documented aggro.detection#1) | documented divergence (confirm; not new) | aggro.detection#1 | - | - |
| `aggro.detection` | no-los | aggro-detection.json | {"engages":false} | (in message) | out.engages: expected false, actual true; note: pure sweep_aggro has no LOS input and treats LOS as clear (documented aggro.detection#1) | documented divergence (confirm; not new) | aggro.detection#1 | - | - |
| `pvp.config_defaults` | lisvus-and-native-config-audit | pvp-flags.json | {"altSettings":{"AltChannelActivationCount":5,"AltKarmaPlayerCanBeKilledInPeaceZone":false,"AltKarmaPlayerCanShop":true,"AltKarmaPlayerCanTeleport":true,"AltKarmaPlayerCanTrade":true,"AltKarmaPlayerCanUseGK":false,"AltKarmaPlayerCanUseWareHouse":true,"AltPartyRange":1600,"AltPartyRange2":1400},"nativeVsReference":{"exposedConfig":["[General] pkDeathDropChance=0.7"],"flagMs":{"native":15000,"note":"L2Solo parity value; C4 PvP-target 20000 + blink in last 5 s is a reference variant","reference":40000},"hardCoded":["flag 15000","MinKarma 240","MaxKarma 10000","PK threshold 5","party radii","invite timeout 15 s","channel activation 5"],"partyCutoffDefault":"auto (corrects earlier percentage wording; Config.java fallback is percentage)","partyRewardRadius":{"canonical":1500,"native":2500,"note":"v2.1 canonical strict 3-D 1500 kill/party reward range; frozen native runtime is 2500; AltPartyRange2 loot/quest range 1400; quest kill-credit 2500/400 kept separate","reference":1600,"strict3d":true}},"otherProperties":{"PartyXpCutoffLevel":30,"PartyXpCutoffMethod":"auto","PartyXpCutoffPercent":3},"pvpProperties":{"AwardPKKillPVPPoint":true,"BaseKarmaLost":0,"MaxKarma":10000,"MinKarma":240,"MinimumPKRequiredToDrop":5,"PvPVsNormalTime":40000,"PvPVsPvPTime":20000,"XPDivider":260},"ratesProperties":{"KarmaDropLimit":10,"KarmaRateDrop":70,"KarmaRateDropEquip":40,"KarmaRateDropEquipWeapon":10,"KarmaRateDropItem":50},"requestTimeoutSeconds":15} | (in message) | nativeVsReference.partyRewardRadius.native: expected 2500, actual 1500 | documented divergence (confirm; not new) | pvp.config_defaults#1 | - | - |
| `rates.preset_normalization` | preset-"x01" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x01" | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x10.0" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x10.0"; multiplier: expected 1, actual 10 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x1e1" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x1e1"; multiplier: expected 1, actual 10 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x2" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x2"; multiplier: expected 1, actual 2 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x5" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x5"; multiplier: expected 1, actual 5 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.progression_profile` | env-overrides-preset | rates-profile.json | {"adena":50,"drop":50,"epicDrop":1,"exp":50,"multiplier":50,"preset":"x50","questAdena":50,"questDrop":1,"questExp":50,"questReward":50,"questSp":50,"sp":50,"spoil":50} | (in message) | preset: expected "x50", actual "x10"; multiplier: expected 50, actual 10; exp: expected 50, actual 10; sp: expected 50, actual 10; adena: expected 50, actual 10; drop: expected 50... | documented divergence (confirm; not new) | rates.progression_profile#3 | - | - |
| `sa.weapon_passives` | sa-weapon-6584 | sa-sets-enchant.json | {"conditionalStats":[],"expectedAbsorbDam":3,"hpDrainCorrectionApplied":true,"name":"Basalt Battlehammer - HP Drain","passive":null,"stats":{"pvpMagicalDmg":1.05,"pvpPhysDmg":1.05,"pvpPhysSkillsDmg":1.05}} | (in message) | out.expectedAbsorbDam: expected 3, actual null; out.hpDrainCorrectionApplied: expected true, actual false; note: HP Drain 6584 absorbDam correction is absent in the Rust loader/pu... | documented divergence (confirm; not new) | sa.weapon_passives#1 | - | - |

### Existing C4 Rust test failures (0)

None.

## Unsupported vectors

Vectors: **869** across **88** rule(s); **68** rule(s) have matching documented divergence ids. Unsupported vectors are **adapter limitations, not mismatch candidates**: an adapter was selected for the rule but could not execute the vector shape; not-executed rules are not counted here.

- All-unsupported adapter rules (adapter-shape limitation, **not adapter-executable**; must remain visible for handoff): **27** rule(s) / **577** vector(s): `aggro.hate_table`, `clan.invite_conditions`, `clan.level_up_cost`, `clan_war.relation_bits`, `death.npc_kill_item_drop`, `event.seven_signs_festival_kill`, `exp.experience_table`, `exp.kill_reward_eligibility`, `item.pet_locked_guards`, `pet.damage_share`, `pet.death_loss`, `pet.level_penalty`, `pet.owner_share`, `pet.xp_rates_and_caps`, `progression.level_up_skills`, `prototype.geodata_model`, `pvp.flag_state`, `quest.state_machine`, `restart.location_flags`, `sa.weapon_procs`, `siege.headquarters_and_siege_skills`, `siege.registration_eligibility`, `siege.relation_bits`, `skill.cleanse_cancel_bane`, `skillreq.conditions_and_reagents`, `store.settlement_conservation`, `trade.settlement_conservation`.
- All-unsupported adapter rules still executable via existing test coverage: `exp.experience_table`; not executable by the current harness: `aggro.hate_table`, `clan.invite_conditions`, `clan.level_up_cost`, `clan_war.relation_bits`, `death.npc_kill_item_drop`, `event.seven_signs_festival_kill`, `exp.kill_reward_eligibility`, `item.pet_locked_guards`, `pet.damage_share`, `pet.death_loss`, `pet.level_penalty`, `pet.owner_share`, `pet.xp_rates_and_caps`, `progression.level_up_skills`, `prototype.geodata_model`, `pvp.flag_state`, `quest.state_machine`, `restart.location_flags`, `sa.weapon_procs`, `siege.headquarters_and_siege_skills`, `siege.registration_eligibility`, `siege.relation_bits`, `skill.cleanse_cancel_bane`, `skillreq.conditions_and_reagents`, `store.settlement_conservation`, `trade.settlement_conservation`.

| Rule | Vectors | Adapter state | Matching divergence IDs | Assessment | Model correction | Messages |
| --- | --- | --- | --- | --- | --- | --- |
| `pet.death_loss` | 103 | all vectors unsupported (not executable) | pet.death_loss#1, pet.death_loss#2 | all 103 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): ... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `exp.experience_table` | 78 | all vectors unsupported (not executable) | - | all 78 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule remains executable via existing test coverage only; no matching reference divergence | - | cross-reference experience-table data audit: Lisvus and Mobius threshold columns are not exposed by the Rust pure core (only l2solo data is available) |
| `pet.owner_share` | 48 | all vectors unsupported (not executable) | pet.owner_share#1, pet.owner_share#2 | all 48 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `skillreq.conditions_and_reagents` | 36 | all vectors unsupported (not executable) | skillreq.conditions_and_reagents#1 | all 36 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): s... | - | skillreq.conditions_and_reagents: charge lifecycle (add/consume/expire/death) lives in private l2-server skill runtime; l2-cold-world-core exposes CHARGE_EXPIRY_MS only and no public pure charge-stat... |
| `skill.cleanse_cancel_bane` | 27 | all vectors unsupported (not executable) | skill.cleanse_cancel_bane#1, skill.cleanse_cancel_bane#2 | all 27 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): s... | - | skill.cleanse_cancel_bane: bane selection/removal (family+level+roll) lives in private l2-server skills runtime; l2-skills-core::skill_rules::resolve_rule exposes only bane_stack_families config and ... |
| `aggro.hate_table` | 22 | all vectors unsupported (not executable) | aggro.hate_table#1 | all 22 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): a... | - | aggro.hate_table: add/engage hate transition has no public pure function; l2-cold-world-core::fight_loop::add_hate is private; aggro.hate_table: enter-combat/engage(skipAggro) transition has no publi... |
| `progression.level_up_skills` | 22 | all vectors unsupported (not executable) | progression.level_up_skills#1 | all 22 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | - | level-up skill selection is implemented only in l2-server progression.rs; no pure-core function in permitted crates (tree data audit covered separately) |
| `party.membership_invariants` | 20 | partial (some vectors supported) | party.membership_invariants#1, party.membership_invariants#2 | adapter limitation (not a mismatch); related documented divergence(s): party.membership_invariants#1, party.membership_invariants#2 | - | scenario "accept": invite/accept/decline/timeout/change_leader/chat/0x2d gating is server runtime, not in l2-party-core; scenario "change_leader": invite/accept/decline/timeout/change_leader/chat/0x2... |
| `death.npc_kill_item_drop` | 19 | all vectors unsupported (not executable) | death.npc_kill_item_drop#1, death.npc_kill_item_drop#2 | all 19 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): d... | - | runtime-only non-karma NPC-killer death drop branch (PlayerRateDrop config); no pure-core function in permitted crates |
| `item.pet_locked_guards` | 19 | all vectors unsupported (not executable) | item.pet_locked_guards#1 | all 19 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): i... | - | item.pet_locked_guards: per-boundary pet-locked guards (sell/trade/warehouse-deposit/warehouse-withdraw/private-store/drop/craft-material) live only in private l2-server runtime guards and pre-cutove... |
| `item.drop_restrictions_and_pet_metadata` | 17 | partial (some vectors supported) | item.drop_restrictions_and_pet_metadata#1, item.drop_restrictions_and_pet_metadata#2 | adapter limitation (not a mismatch); related documented divergence(s): item.drop_restrictions_and_pet_metadata#1, item.drop_restrictions_and_pet_metadata#2 | - | item.drop_restrictions_and_pet_metadata: guard/spawn shapes live in l2-server runtime (ground_items/kill_rewards); only is_drop_restricted is pure |
| `siege.headquarters_and_siege_skills` | 17 | all vectors unsupported (not executable) | - | all 17 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; no matching reference divergence | - | siege HQ placement gate (skillId=247): dependency crates expose only constants SEAL=246, HEADQUARTERS=247, SIEGE_SUMMONS=[13,299], MIN_CLAN_LEVEL=4 and catalog zone defs; inputs inHqField/inNoHqArea/... |
| `pvp.flag_state` | 15 | all vectors unsupported (not executable) | pvp.flag_state#1, pvp.flag_state#2 | all 15 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | - | C4 reference flag-state shape (durationMs=40000, blink=true): dependency crates expose only native PVP_FLAG_MS=15000 and no 40/20 s duration constants or blink phase state machine (C4 PvPVsNormalTime... |
| `restart.location_flags` | 15 | all vectors unsupported (not executable) | restart.location_flags#1 | all 15 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): r... | - | restart.location_flags: clan-hall restart selection (location 1) and Die clanHall flag live only in private l2-server interaction::on_restart_point (native currently accepts location 0 only; document... |
| `sa.weapon_procs` | 15 | all vectors unsupported (not executable) | sa.weapon_procs#1, sa.weapon_procs#2 | all 15 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): s... | - | sa.weapon_procs: audit/drain/proc-chance vector lives in l2-server or static catalog; sa.weapon_procs: pure critical_anger_add omits hpCost/hpAfter drain state |
| `quest.state_machine` | 14 | all vectors unsupported (not executable) | quest.state_machine#1 | all 14 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): q... | - | quest CAS transition (compare state/revision/variables, bump revision, allow/deny write) lives only in private l2-server persistence::apply_quest_step (SQLite transaction); l2-quest-core exposes Ques... |
| `siege.registration_eligibility` | 14 | all vectors unsupported (not executable) | - | all 14 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; no matching reference divergence | - | siege.registration_eligibility (action="attack"): registration/approval rules (hasClan, isLeader, level>=4, active, now+lead<startsAt, ownsAnotherCastle, no_player_owner, not_owner, pending/cancel, o... |
| `clan.invite_conditions` | 13 | all vectors unsupported (not executable) | - | all 13 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; no matching reference divergence | - | clan.invite_conditions (member_limit(0)=10, memberCount=10): dependency crates expose only member_limit(level) (capacity scalar). The ordered invite gate and rejection codes (no_clan, no_privilege, i... |
| `clan.level_up_cost` | 13 | all vectors unsupported (not executable) | - | all 13 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; no matching reference divergence | - | duplicate-serialization/atomic rollback for clan level-up is reference/modeled-invariant; dependency crates expose no clan level-up cost table or atomic apply function, and native persistence::set_cl... |
| `event.seven_signs_festival_kill` | 13 | all vectors unsupported (not executable) | event.seven_signs_festival_kill#1, event.seven_signs_festival_kill#2 | all 13 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): e... | - | Seven Signs festival kill override lives in l2-server SevenSignsState/kill_rewards; no pure-core function in permitted crates |
| `pet.xp_rates_and_caps` | 13 | all vectors unsupported (not executable) | pet.xp_rates_and_caps#1, pet.xp_rates_and_caps#2 | all 13 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `exp.kill_reward_eligibility` | 12 | all vectors unsupported (not executable) | exp.kill_reward_eligibility#1 | all 12 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): e... | - | expected gapExp missing |
| `geodata.los` | 12 | partial (some vectors supported) | geodata.los#1 | adapter limitation (not a mismatch); related documented divergence(s): geodata.los#1 | - | abstract LOS branch "closed_cell" encodes branch parameters without geodata cells/coordinates; only see_over_clear maps directly to a verified pure function; abstract LOS branch "barrier" encodes bra... |
| `item.stackable_semantics` | 11 | partial (some vectors supported) | item.stackable_semantics#1, item.stackable_semantics#2 | adapter limitation (not a mismatch); related documented divergence(s): item.stackable_semantics#1, item.stackable_semantics#2 | - | item.stackable_semantics: row-amount/merge-key semantics are not exposed as pure functions in dependency crates |
| `seven_signs.strife_effects` | 11 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | seven_signs strife state, door-damage scaling and mercenary rows are runtime/data-only; only tax_limit_pct exists in pure core |
| `siege.relation_bits` | 10 | all vectors unsupported (not executable) | - | all 10 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; no matching reference divergence | - | siege.relation_bits (active=true, participant=true): RelationChanged bits 0x200 participant / 0x400 attacker / 0x800 ally / 0x1000 enemy and autoAttackable are assembled in l2-server siege.rs::relati... |
| `clan.creation_requirements` | 9 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | name "Alpha01" passes pure validate_clan_name, but the creation verdict/initial state is split: native l2-server clan.rs::create_clan covers level>=10, already_in_clan and case-insensitive name_exist... |
| `damage.rounding_and_minimum` | 9 | partial (some vectors supported) | damage.rounding_and_minimum#1 | adapter limitation (not a mismatch); related documented divergence(s): damage.rounding_and_minimum#1 | - | damage.rounding_and_minimum: edge-case kind vector has no standalone pure helper |
| `pet.level_penalty` | 9 | all vectors unsupported (not executable) | pet.level_penalty#1, pet.level_penalty#2 | all 9 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): pe... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `shot.item_grade_compatibility` | 9 | partial (some vectors supported) | shot.item_grade_compatibility#1, shot.item_grade_compatibility#2, shot.item_grade_compatibility#3 | adapter limitation (not a mismatch); related documented divergence(s): shot.item_grade_compatibility#1, shot.item_grade_compatibility#2, shot.item_grade_compatibility#3 | - | shot.item_grade_compatibility: weapon template rank/cost requires data loader; shot.item_grade_compatibility: unknown vector shape |
| `skill.heal` | 9 | partial (some vectors supported) | skill.heal#1, skill.heal#2 | adapter limitation (not a mismatch); related documented divergence(s): skill.heal#1, skill.heal#2 | - | skill.heal: healPercent/healStatic/healCleanse/healClamp/gainHpMul require runtime heal pipeline |
| `store.settlement_conservation` | 9 | all vectors unsupported (not executable) | store.settlement_conservation#1, store.settlement_conservation#2, store.settlement_conservation#3 | all 9 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): st... | - | store.settlement_conservation: settlement rejection outcome/reason ordering (insufficient-adena, seller-cap, stock, duplicate-object-id, stack-overflow) is private l2-server settlement validation; pu... |
| `crit.physical` | 8 | partial (some vectors supported) | crit.physical#1, crit.physical#2, crit.physical#3, crit.physical#4 | adapter limitation (not a mismatch); related documented divergence(s): crit.physical#1, crit.physical#2, crit.physical#3, crit.physical#4 | - | crit.physical: combined blow crit+damage shape not handled by single melee helper; crit.physical: pure calc_critical omits pCritRateMul/pCritRateAdd |
| `death.quarter_penalty` | 8 | partial (some vectors supported) | death.quarter_penalty#1, death.quarter_penalty#2 | adapter limitation (not a mismatch); related documented divergence(s): death.quarter_penalty#1, death.quarter_penalty#2 | - | expected bps missing |
| `effect.periodic_ticks` | 8 | partial (some vectors supported) | effect.periodic_ticks#1, effect.periodic_ticks#2 | adapter limitation (not a mismatch); related documented divergence(s): effect.periodic_ticks#1, effect.periodic_ticks#2 | - | effect.periodic_ticks: tick scheduler / data audit have no pure-core helper |
| `pet.damage_share` | 8 | all vectors unsupported (not executable) | pet.damage_share#1, pet.damage_share#2 | all 8 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): pe... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `pet.reward_pipeline` | 8 | partial (some vectors supported) | pet.reward_pipeline#1, pet.reward_pipeline#2, pet.reward_pipeline#3 | adapter limitation (not a mismatch); related documented divergence(s): pet.reward_pipeline#1, pet.reward_pipeline#2, pet.reward_pipeline#3 | - | pet.reward_pipeline: ownerShare=0.1 / servitorPenalty=0 split is pre-cutover JS/model policy absent from dependency pure crates; verified native l2-server has no owner-share or servitor-penalty rewar... |
| `skill.aggro_effects` | 8 | partial (some vectors supported) | skill.aggro_effects#1 | adapter limitation (not a mismatch); related documented divergence(s): skill.aggro_effects#1 | - | skill.aggro_effects: hate/aggro-reduction formulas have no pure-core helper |
| `trade.settlement_conservation` | 8 | all vectors unsupported (not executable) | trade.settlement_conservation#1, trade.settlement_conservation#2 | all 8 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): tr... | - | trade.settlement_conservation: accepted trade settlement vectors need full escrow/swap orchestration (offer ownership, receiver capacity, simultaneous removal/delivery, after-maps, conservation flags... |
| `quest.declarative_drop_rules` | 7 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | cap-full short-circuit returns None before the RNG roll, so expected.hit=true is not observable from on_kill; cascade vectors share one held counter across specs; on_kill uses per-item counts and ret... |
| `quest.third_profession_routes` | 7 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | finish vectors use synthetic parent/target class ids and finalStage=10/count=10 not present in ROUTES/ASSIGNMENTS (real routes have 2 stages, count 6), so ready_to_finish cannot be exercised by these... |
| `zone.siege_battlefield` | 7 | partial (some vectors supported) | zone.siege_battlefield#1 | adapter limitation (not a mismatch); related documented divergence(s): zone.siege_battlefield#1 | - | data-invariant castle catalogue audit vector; participant branch: no public pure participant helper in l2-siege-core (its pureCore surface for this rule is side()/contains_area()) |
| `damage.overhit_capture` | 6 | partial (some vectors supported) | damage.overhit_capture#1 | adapter limitation (not a mismatch); related documented divergence(s): damage.overhit_capture#1 | - | damage.overhit_capture: overhit capture context lives in l2-server combat path |
| `fishing.rod_and_shot` | 6 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | rod grade table and item-template presence require the item catalog; no pure fn; fishing shot charge state machine is l2-server runtime (backpack/active skills); no pure fn; fishing shot skill catalo... |
| `geodata.cell_decode` | 6 | partial (some vectors supported) | geodata.cell_decode#1, geodata.cell_decode#2 | adapter limitation (not a mismatch); related documented divergence(s): geodata.cell_decode#1, geodata.cell_decode#2 | - | data-invariant manifest audit vector (scripts/geodata-release.json); multilayer vectors encode abstract decoded layer Z values ([-100,100]) that are not representable in the C4 cell encoding exposed ... |
| `shop.castle_tax` | 6 | partial (some vectors supported) | shop.castle_tax#1, shop.castle_tax#10, shop.castle_tax#2, shop.castle_tax#3, shop.castle_tax#4, shop.castle_tax#5, shop.castle_tax#6, shop.castle_tax#7, shop.castle_tax#8, shop.castle_tax#9 | adapter limitation (not a mismatch); related documented divergence(s): shop.castle_tax#1, shop.castle_tax#10, shop.castle_tax#2, shop.castle_tax#3, shop.castle_tax#4, shop.castle_tax#5, shop.castle_t... | - | shop.castle_tax: unrecognized vector shape |
| `siege.side_and_participant` | 6 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | siege participant/admitted derivation has no pure fn (l2-server Siege.Runtime); side() covers only the side truth table |
| `skill.area_and_party_targets` | 6 | partial (some vectors supported) | skill.area_and_party_targets#1, skill.area_and_party_targets#2 | adapter limitation (not a mismatch); related documented divergence(s): skill.area_and_party_targets#1, skill.area_and_party_targets#2 | - | skill.area_and_party_targets: target selection lives in l2-server skills.rs |
| `skill.cast_timeline` | 6 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | skill.cast_timeline: cool-time vector has no standalone pure-core helper |
| `effect.damage_reflection` | 5 | partial (some vectors supported) | effect.damage_reflection#1, effect.damage_reflection#2 | adapter limitation (not a mismatch); related documented divergence(s): effect.damage_reflection#1, effect.damage_reflection#2 | - | effect.damage_reflection: data-audit vector; effect.damage_reflection: reflectsSkill roll has no pure-core helper (runtime effects.rs) |
| `npc.ai.combat_skill_choice` | 5 | partial (some vectors supported) | npc.ai.combat_skill_choice#1 | adapter limitation (not a mismatch); related documented divergence(s): npc.ai.combat_skill_choice#1 | - | constant audit vector (DEBUFF_GAP_MS is exported; reuseFloorMs 1000 is not); reuseMs floor (1000 ms) is not exported as a pure function/constant; select_skill does not compute reuse times |
| `quest.abort_cleanup` | 5 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | CAS failure/actionFailed semantics are host transaction behavior; non-started abort (status/missing-quest guard, stateUnchanged) is host QuestService behavior; declarative::on_abort has no status gat... |
| `regen.posture_residence` | 5 | partial (some vectors supported) | regen.posture_residence#1 | adapter limitation (not a mismatch); related documented divergence(s): regen.posture_residence#1 | - | regen.posture_residence: data-audit vector; regen.posture_residence: residence rate formula has no pure-core helper |
| `skill.hot_mana_hot` | 5 | partial (some vectors supported) | skill.hot_mana_hot#1, skill.hot_mana_hot#2 | adapter limitation (not a mismatch); related documented divergence(s): skill.hot_mana_hot#1, skill.hot_mana_hot#2 | - | skill.hot_mana_hot: tick schedule has no pure-core helper (runtime effects ticker) |
| `clan_war.quartering_input` | 4 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | expected.bps missing |
| `clan_war.relation_bits` | 4 | all vectors unsupported (not executable) | - | all 4 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; no matching reference divergence | - | clan_war.relation_bits (outgoing=false, incoming=true): pure war_relation() returns outgoing/incoming/mutual/revision/status only; dependency crates expose no RelationChanged masks (0x10000 declarati... |
| `exp.strong_type_reward` | 4 | partial (some vectors supported) | exp.strong_type_reward#1, exp.strong_type_reward#2 | adapter limitation (not a mismatch); related documented divergence(s): exp.strong_type_reward#1, exp.strong_type_reward#2 | - | cross-reference NPC coefficient data audit; Lisvus/Mobius stored values are not in the permitted pure core |
| `quest.item_rewards` | 4 | partial (some vectors supported) | quest.item_rewards#1 | adapter limitation (not a mismatch); related documented divergence(s): quest.item_rewards#1 | - | quest.item_rewards give: row expansion (stackable -> 1 row x amount, non-stackable -> amount unit rows) is implemented only in private l2-server apply_step_and_notify/persistence; QuestStepSpec store... |
| `siege.death_and_restart` | 4 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | siege restart destination selection has no pure fn (runtime Siege restartOptions); death_no_penalty_reason covers only death vectors |
| `crit.magic` | 3 | partial (some vectors supported) | crit.magic#1, crit.magic#2, crit.magic#3, crit.magic#4 | adapter limitation (not a mismatch); related documented divergence(s): crit.magic#1, crit.magic#2, crit.magic#3, crit.magic#4 | - | crit.magic: static skill data-audit vector has no pure-core evaluator; crit.magic: combined crit+damage vector requires full magic crit pipeline |
| `damage.blow_formula` | 3 | partial (some vectors supported) | damage.blow_formula#1, damage.blow_formula#2 | adapter limitation (not a mismatch); related documented divergence(s): damage.blow_formula#1, damage.blow_formula#2 | - | damage.blow_formula: critical/roll blow inputs are not exposed by pure calc_blow_damage |
| `exp.exp_mul_application` | 3 | partial (some vectors supported) | exp.exp_mul_application#1 | adapter limitation (not a mismatch); related documented divergence(s): exp.exp_mul_application#1 | - | unknown exp_mul mode pet-split |
| `item.data_bounds` | 3 | partial (some vectors supported) | item.data_bounds#1 | adapter limitation (not a mismatch); related documented divergence(s): item.data_bounds#1 | - | item.data_bounds: only recipe_bounds has a pure parser (parse_recipes_csv); item catalog / reward-group / stackable-flag audits require the l2-server data loader |
| `shot.damage_heal_multipliers` | 3 | partial (some vectors supported) | shot.damage_heal_multipliers#1, shot.damage_heal_multipliers#2, shot.damage_heal_multipliers#3 | adapter limitation (not a mismatch); related documented divergence(s): shot.damage_heal_multipliers#1, shot.damage_heal_multipliers#2, shot.damage_heal_multipliers#3 | - | shot.damage_heal_multipliers: cool-time vector has no standalone pure-core helper |
| `damage.target_modifiers` | 2 | partial (some vectors supported) | damage.target_modifiers#1, damage.target_modifiers#2, damage.target_modifiers#3, damage.target_modifiers#4 | adapter limitation (not a mismatch); related documented divergence(s): damage.target_modifiers#1, damage.target_modifiers#2, damage.target_modifiers#3, damage.target_modifiers#4 | - | damage.target_modifiers: static NPC data-audit vector |
| `effect.impairment_gates` | 2 | partial (some vectors supported) | effect.impairment_gates#1, effect.impairment_gates#2 | adapter limitation (not a mismatch); related documented divergence(s): effect.impairment_gates#1, effect.impairment_gates#2 | - | effect.impairment_gates: fakeDeath gate lives in l2-server toggle_skills, not EffectImpairments |
| `npc.ai.control_suspend` | 2 | partial (some vectors supported) | npc.ai.control_suspend#1 | adapter limitation (not a mismatch); related documented divergence(s): npc.ai.control_suspend#1 | - | fight-end/chase-restart action vector: no pure function models the action string |
| `aggro.detection` | 1 | partial (some vectors supported) | aggro.detection#1 | adapter limitation (not a mismatch); related documented divergence(s): aggro.detection#1 | - | data-invariant aggro range table audit vector (data/Npcs/aggro-ranges.json) |
| `clan_war.declaration_requirements` | 1 | partial (some vectors supported) | clan_war.declaration_requirements#1 | adapter limitation (not a mismatch); related documented divergence(s): clan_war.declaration_requirements#1 | - | pure war_declaration has no war-privilege parameter (privilege gate is l2-server runtime) |
| `crit.physical_skill` | 1 | partial (some vectors supported) | crit.physical_skill#1, crit.physical_skill#2 | adapter limitation (not a mismatch); related documented divergence(s): crit.physical_skill#1, crit.physical_skill#2 | - | crit.physical_skill: data-audit vector (no baseCritRate) |
| `effect.stack_displacement` | 1 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | effect.stack_displacement: data-audit vector |
| `geodata.barrier_garden_of_eva` | 1 | partial (some vectors supported) | geodata.barrier_garden_of_eva#1 | adapter limitation (not a mismatch); related documented divergence(s): geodata.barrier_garden_of_eva#1 | - | data-invariant door table audit vector (data/World/garden_of_eva_doors.json) |
| `geodata.barrier_siege` | 1 | partial (some vectors supported) | geodata.barrier_siege#1 | adapter limitation (not a mismatch); related documented divergence(s): geodata.barrier_siege#1 | - | geodata.barrier_siege: data-invariant castle catalogue audit vector (data/World/c4_castle_services.json + l2-siege-core catalog); managedGroups/doorMasks are descriptive metadata, not pure-core output |
| `karma.pk_state` | 1 | partial (some vectors supported) | karma.pk_state#1 | adapter limitation (not a mismatch); related documented divergence(s): karma.pk_state#1 | - | persistence/behaviour audit vector (characters pvp/pk/karma columns; no pure function) |
| `npc.strong_type_max_hp` | 1 | partial (some vectors supported) | npc.strong_type_max_hp#1, npc.strong_type_max_hp#2, npc.strong_type_max_hp#3, npc.strong_type_max_hp#4, npc.strong_type_max_hp#5 | adapter limitation (not a mismatch); related documented divergence(s): npc.strong_type_max_hp#1, npc.strong_type_max_hp#2, npc.strong_type_max_hp#3, npc.strong_type_max_hp#4, npc.strong_type_max_hp#5 | - | npc.strong_type_max_hp: data-audit vector (no baseMaxHp) |
| `party.distribution_mode` | 1 | partial (some vectors supported) | party.distribution_mode#1 | adapter limitation (not a mismatch); negative-clamp vector unsupported: max(0, raw) clamp is not in l2-party-core (runtime clamps before the call); adapter returns Unsupported; related documented div... | - | clamp max(0,raw) is applied in l2-server caller party.rs:804/915; PartyRoster::new stores raw; pure-core coverage gap (handoff) |
| `party.reward_scope` | 1 | partial (some vectors supported) | party.reward_scope#1 | adapter limitation (not a mismatch); related documented divergence(s): party.reward_scope#1 | - | radius-constants audit vector: pure PARTY_REWARD_RADIUS/PARTY_QUEST_MAX_HEIGHT_DIFFERENCE are available, but lisvusAltPartyRange/AltPartyRange2 constants are not in l2-party-core |
| `prototype.geodata_model` | 1 | all vectors unsupported (not executable) | prototype.geodata_model#1 | all 1 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): pr... | - | prototype.geodata_model: proof-inventory audit vector over formal/aeneas/geodata/GeodataLean/Proofs.lean and the geodata manifest; no public pure Rust function produces theorem/rule/unproven inventor... |
| `pvp.damage_multiplier` | 1 | partial (some vectors supported) | pvp.damage_multiplier#1, pvp.damage_multiplier#2, pvp.damage_multiplier#3 | adapter limitation (not a mismatch); related documented divergence(s): pvp.damage_multiplier#1, pvp.damage_multiplier#2, pvp.damage_multiplier#3 | - | pvp.damage_multiplier: static weapon/equipment PvP data-audit vector |
| `pvp.kill_tally` | 1 | partial (some vectors supported) | pvp.kill_tally#1, pvp.kill_tally#2, pvp.kill_tally#3 | adapter limitation (not a mismatch); related documented divergence(s): pvp.kill_tally#1, pvp.kill_tally#2, pvp.kill_tally#3 | - | flag-duration vector also pins Lisvus PvP-vs-normal/PvP timers (40000/20000 ms) not exposed by l2-c4-rules-core; PVP_FLAG_MS matches |
| `quest.clan_sp_reward` | 1 | partial (some vectors supported) | quest.clan_sp_reward#2 | adapter limitation (not a mismatch); related documented divergence(s): quest.clan_sp_reward#2 | - | constants vector also pins reference metadata q501AppliesTo/q503AppliesTo (floor/round) not exposed by l2-clan-core; both SP constants match |
| `quest.recipe_field_contract` | 1 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | recipe content-closure census needs the item catalog and data/Recipes snapshot audit; no pure fn |
| `sets.armor_set_bonus` | 1 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | sets.armor_set_bonus: conditional/audit shape |
| `skill.lethal_strike` | 1 | partial (some vectors supported) | skill.lethal_strike#1 | adapter limitation (not a mismatch); skill.lethal_strike#1 (implementation_gap: hot blow/damage never applies lethal; only cold hit_rules/fight_loop implement it): pure-core CP gap; adapter returns U... | - | vector expects cpAfter=1 on sourceFormula lethal; pure hit_rules::lethal_strike models HP only; CP application lives in runtime/oracle; lethal#1 hot implementation gap |
| `stats.situational_stat_multipliers` | 1 | partial (some vectors supported) | stats.situational_stat_multipliers#1, stats.situational_stat_multipliers#2 | adapter limitation (not a mismatch); related documented divergence(s): stats.situational_stat_multipliers#1, stats.situational_stat_multipliers#2 | - | stats.situational_stat_multipliers: data-audit vector |
| `summon.servitor_lifecycle` | 1 | partial (some vectors supported) | summon.servitor_lifecycle#1 | adapter limitation (not a mismatch); related documented divergence(s): summon.servitor_lifecycle#1 | - | summon.servitor_lifecycle: summon action/protocol map (action ids, attackMode=not-portable, summon skill action range) lives in l2-server packet/runtime code; no public pure function exposes the acti... |
| `weight.penalty_grade_and_effects` | 1 | partial (some vectors supported) | weight.penalty_grade_and_effects#1, weight.penalty_grade_and_effects#2, weight.penalty_grade_and_effects#3 | adapter limitation (not a mismatch); related documented divergence(s): weight.penalty_grade_and_effects#1, weight.penalty_grade_and_effects#2, weight.penalty_grade_and_effects#3 | - | weight.penalty_grade_and_effects: static audit table vector has no single-pair evaluator |
| `zone.town_peace_containment` | 1 | partial (some vectors supported) | zone.town_peace_containment#1 | adapter limitation (not a mismatch); related documented divergence(s): zone.town_peace_containment#1 | - | data-invariant zone-table audit vector (data/World/c4_town_zones.json) |

## Uncovered and clean-core handoff

- Rules classified `uncovered`: **28** (mapping total: 28).
- Rules with no mapped executor (no existing test, no adapter): **105**.
- Handoff priorities: P0 **15**, P1 **42**, P2 **2**, none **257**.
- Full prioritized lists and the clean-core handoff draft are in `handoff.md`; the complete machine-readable handoff data is in `conformance-report.json`.

### Uncovered rules (28)

| Rule | Domain | Priority | Reason | Model correction |
| --- | --- | --- | --- | --- |
| `exp.kill_reward_eligibility` | D1 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 12 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `quest.state_machine` | D1 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 14 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.craft_level_and_learning` | D2 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 31 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.manufacture_station` | D2 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.material_and_limits` | D2 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 30 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `inventory.slot_accounting` | D2 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 6 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `item.pet_locked_guards` | D2 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 19 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `shop.price_resolution` | D2 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 32 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `store.settlement_conservation` | D2 | P1 | uncovered: pure-core implementation exists (3 symbol(s)) and 9 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `trade.settlement_conservation` | D2 | P1 | uncovered: pure-core implementation exists (3 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `skill.cleanse_cancel_bane` | D3 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 27 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `skillreq.conditions_and_reagents` | D3 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 36 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `aggro.hate_table` | D4 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 22 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `prototype.geodata_model` | D4 | P1 | uncovered: pure-core implementation exists (5 symbol(s)) and 1 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `restart.location_flags` | D4 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 15 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `spawn.day_night_period` | D4 | P0 | uncovered: pure-core implementation exists (2 symbol(s)) and 12 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `pvp.flag_state` | D5 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 15 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `pvp.relation_state` | D5 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 31 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `clan.invite_conditions` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `clan.level_up_cost` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `clan_war.relation_bits` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 4 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `seven_signs.contribution_exchange` | D6 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 19 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `seven_signs.cycle_periods` | D6 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 12 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `seven_signs.faction_join` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 14 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `seven_signs.standings_and_seals` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `siege.headquarters_and_siege_skills` | D6 | P0 | uncovered: pure-core implementation exists (2 symbol(s)) and 17 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `siege.registration_eligibility` | D6 | P1 | uncovered: pure-core implementation exists (3 symbol(s)) and 14 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `siege.relation_bits` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 10 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |

### Handoff P0 (15 rules)

| Rule | Domain | Class | Title | Reason | Model correction |
| --- | --- | --- | --- | --- | --- |
| `craft.manufacture_station` | D2 | uncovered | Manufacture/recipe shop and public station rules (feature gap) | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `item.pet_locked_guards` | D2 | uncovered | Pet-locked item predicate and per-boundary guards | uncovered: pure-core implementation exists (1 symbol(s)) and 19 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `aggro.hate_table` | D4 | uncovered | NPC hate table semantics: damage hate, engage point, most-hated, retarget/reduc... | uncovered: pure-core implementation exists (1 symbol(s)) and 22 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `restart.location_flags` | D4 | uncovered | RestartPoint locations 1/2/3 selection, Die flags and recovery reason | uncovered: pure-core implementation exists (1 symbol(s)) and 15 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `spawn.day_night_period` | D4 | uncovered | Spawn periods and day/night mode switch (periodRevision) | uncovered: pure-core implementation exists (2 symbol(s)) and 12 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `rift.diamond_exchange` | D6 | runtime-path | Dimensional Diamond exchange conservation and inventory rules | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `seven_signs.claim_and_cash` | D6 | runtime-path | Seven Signs claim and Mammon cash exchange | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `seven_signs.contribution_exchange` | D6 | uncovered | Seal-stone contribution, conversion and limits | uncovered: pure-core implementation exists (1 symbol(s)) and 19 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `seven_signs.dungeon_access` | D6 | runtime-path | Seven Signs dungeon, chamber and NPC access gating | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `seven_signs.festival_round` | D6 | runtime-path | Seven Signs festival brackets, window, admission, scoring and prizes | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `siege.artifacts_and_capture` | D6 | runtime-path | Artifact sealing and castle capture invariants | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `siege.headquarters_and_siege_skills` | D6 | uncovered | Headquarters placement and siege skill gates | uncovered: pure-core implementation exists (2 symbol(s)) and 17 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `quest.family_runtime_adapters` | D7 | runtime-path | Host adapters and action executors for non-declarative quest families | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `quest.first_profession_transfer` | D7 | runtime-path | First-profession quest transfer atomicity and eligibility | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `quest.quest_spawn_ownership` | D7 | runtime-path | Dynamic quest-spawn ownership and radar lifetime | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |

### Handoff P1 (42 rules)

| Rule | Domain | Class | Title | Reason | Model correction |
| --- | --- | --- | --- | --- | --- |
| `exp.kill_reward_eligibility` | D1 | uncovered | Kill reward participant eligibility: strict 3-D 1500 range, attackable/dead gua... | uncovered: pure-core implementation exists (2 symbol(s)) and 12 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `quest.state_machine` | D1 | uncovered | Quest state machine, compare-and-swap transitions and repeatable/abandon exits | uncovered: pure-core implementation exists (2 symbol(s)) and 14 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.craft_level_and_learning` | D2 | uncovered | Craft level resolution, automatic common craft level and recipe learning | uncovered: pure-core implementation exists (1 symbol(s)) and 31 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.material_and_limits` | D2 | uncovered | Craft material plan, inventory/stack/weight limits, success roll and consume-on... | uncovered: pure-core implementation exists (2 symbol(s)) and 30 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `inventory.slot_accounting` | D2 | uncovered | Inventory slot accounting conventions across pickup, warehouse, shop, craft and... | uncovered: pure-core implementation exists (1 symbol(s)) and 6 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `shop.buy_guards` | D2 | runtime-path | NPC purchase admission guards (list, amounts, price, overflow, stack, slots/wei... | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (4 symbol(s)) ... | - |
| `shop.price_resolution` | D2 | uncovered | NPC shop buy-list price resolution (rate=1, rounding, fallback and clamp) | uncovered: pure-core implementation exists (1 symbol(s)) and 32 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `store.settlement_conservation` | D2 | uncovered | Buy-from-sell-store settlement conservation and atomicity | uncovered: pure-core implementation exists (3 symbol(s)) and 9 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `trade.escrow_lifecycle` | D2 | runtime-path | Player trade escrow lifecycle and confirmation state machine | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (5 symbol(s)) ... | - |
| `trade.settlement_conservation` | D2 | uncovered | Player trade settlement conservation and atomicity | uncovered: pure-core implementation exists (3 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `req.condition_flags` | D3 | runtime-path | Situation and condition flags for HP%, night, seated, moving/walking gating | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (5 symbol(s)) ... | - |
| `skill.cleanse_cancel_bane` | D3 | uncovered | Cleanse, Cancel, Negate and Bane effect-removal rules | uncovered: pure-core implementation exists (1 symbol(s)) and 27 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `skill.toggle_lifecycle` | D3 | runtime-path | Toggle skill activation, upkeep drains, stop conditions and Fake Death/Relax st... | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (8 symbol(s)) ... | - |
| `skillreq.conditions_and_reagents` | D3 | uncovered | Active cast conditions, reagent/charge requirements, createItem and charge life... | uncovered: pure-core implementation exists (1 symbol(s)) and 36 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `movement.heading` | D4 | runtime-path | C4 16-bit movement heading convention and fallback | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (3 symbol(s)) ... | - |
| `movement.stop_move` | D4 | runtime-path | StopMove client notification semantics and native 512 tolerance | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |
| `prototype.geodata_model` | D4 | uncovered | Promoted geodata Lean pair: C4-derived components and implementation boundaries | uncovered: pure-core implementation exists (5 symbol(s)) and 1 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `spawn.corpse_decay` | D4 | runtime-path | NPC corpse decay time, retries and discard | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (3 symbol(s)) ... | - |
| `karma.access_restrictions` | D5 | runtime-path | Karma access restrictions: gatekeeper refusal and C4 AltKarma defaults | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (2 symbol(s)) ... | - |
| `pvp.flag_state` | D5 | uncovered | PvP flag state machine: 15 s L2Solo parity and C4 40/20 s blink reference | uncovered: pure-core implementation exists (1 symbol(s)) and 15 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |

_Showing first 20 of 42; full list in `handoff.md` / `conformance-report.json`._

### Handoff P2 (2 rules)

| Rule | Domain | Class | Title | Reason | Model correction |
| --- | --- | --- | --- | --- | --- |
| `progression.level_up_skills` | D1 | runtime-path | Level-up class skill award selection and non-downgrading upsert | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (2 symbol(s)) ... | - |
| `spawn.respawn_delay` | D4 | runtime-path | Ordinary NPC respawn delay formula and zero-delay guard | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (3 symbol(s)) ... | - |

## Blocking gate details

- Status: **PASS**; configured rules: **75**; existing tests pass: **yes**.
- Existing test run complete: **yes**; failed tests: **0**.

Violations: none.

## Limitations

- This bridge is read-only with respect to runtime, reference data, Lean and oracle vectors; it proves only that adapters/existing tests agree with the committed oracle vectors for executed cases.
- Advisory does not mean correct: `model-only`, `data-only`, `known-divergence`, `uncovered` and `runtime-path` rules are not executed by oracle vectors and remain handoff items.
- Existing oracle-test coverage uses mapping `executor.oracleVectorsExecutable` gated on linked oracle-corpus tests having run; fixture-corpus tests exercise fixtures and execute no oracle vectors.
- Oracle-vector coverage uses adapter **supported** (pass + fail), never adapter-handled (which includes unsupported). Existing oracle tests are reported separately. The combined union is bounded per rule as `max(adapter supported, existing oracle executed)..min(total, adapter supported + existing executed)`; it is exact when no rule mixes partial existing coverage with adapter verdicts, and adapter supported + existing executed is not assumed additive when overlap rules exist.
- Adapter-handled vectors include Unsupported outcomes; an all-unsupported adapter rule is a shape limitation (not executable), stays visible under Unsupported vectors, and is never proposed for blocking.
- Adapter `actual` values are populated only when the runner emits them; otherwise the difference is described in the failure message.
- Divergence cross-reference is advisory triage: rule-level matching against `reference-divergences.json` plus hand-maintained `divergence-crosswalk.json` verdicts. It never edits divergence entries, and a documented label still requires confirmation.
- Model-correction flags come from `model-corrections.json` (lead decisions D-01..D-11): rules whose decision status/flag marks them pending model correction must not be treated as final canonical models and are excluded from blocking while pending; follow-up/open decisions remain advisory limitations. Pending state is data-driven (no hardcoded decision ids): flipping a decision to final in `model-corrections.json` and regenerating resolves the pending state without code changes.
- `--blocking` enforces only the explicit blocking group; a green run is not a full formal-proof substitute for the Lean/refinement pipelines.
