# C4 Conformance Report

> Generated deterministically by `verification/c4/conformance/gen-conformance-report.mjs --write` from `mapping.json`, `adapter-results.json`, `existing-test-results.json`, `blocking-rules.json` and optional `handoff-notes.md`. Do not hand-edit; `--check` fails when this file, `conformance-report.json` or `handoff.md` is out of sync. No timestamps or machine paths; provenance is input content hashes only. Explicit baseline labels (e.g. develop baseline commit) appear only as prose in notes/model-corrections, never as provenance.

## Provenance

| Input | SHA-256 | Bytes |
| --- | --- | --- |
| mapping.json | `b5e41cc349b6840a24404bd6713a0cd756d7538cf3d486f866bdf37b8a17e3df` | 628,544 |
| adapter-results.json | `7662fb5b752548819a4199e74d39c8d51d4e198145c5c280f5d53a5f527ba253` | 246,871 |
| existing-test-results.json | `4ddca6eb170b10460dfcaf8834abf76e410b0fb48b1afb34737c2b7a084c276b` | 5,827 |
| blocking-rules.json | `d7fb9ce3c8f793a4e8a4ea5f443a90d17765471caa02c6faa30b752bca6e4fea` | 3,365 |
| handoff-notes.md | `60f4314070d77dd71a52583bf66e78170a0cb1cf8509ac49dcd5ee5aa1ee4b96` | 8,911 |
| verification/c4/reference-divergences.json | `252a88f4677834a11c0b3b7de162701f9cb2a4660084e10703ba69b977fcef7c` | 342,247 |
| divergence-crosswalk.json | `f9362c864ffd45292c1b7b040a9c8901c8b50361a56a463d599c404712754332` | 6,141 |
| model-corrections.json | `bd40aff3e29137c2aa983c43970d8836ec1eb0ebe5095e0b982645911d825cba` | 11,194 |

## Overall summary

| Metric | Value |
| --- | --- |
| Rules mapped (`rule-registry.json`) | 316 |
| Rules with any mapped result (existing test and/or adapter-handled, incl. unsupported-only) | 186 |
| Rules with no mapped executor result (not executed) | 130 |
| Rule execution status | pass 126 / fail 11 / unsupported 49 / not-executed 130 |
| Oracle vectors: adapter-handled (incl. unsupported) | 3,946 / 7,207 (54.75%) |
| Oracle vectors: adapter supported (pass+fail) | 3,423 / 7,207 (47.5%) |
| Oracle vectors: existing oracle tests executed | 494 / 7,207 (6.85%); file-level vectors in linked oracle files: 508 |
| Oracle vectors: combined union lower..upper bound | 3,797..3,797 / 7,207 (52.68%..52.68%) - exact at rule level; overlap 5 rule(s) / 120..120 vector(s) |
| Oracle files / vectors | 102 files / 7,207 vectors |
| Existing C4 Rust tests | 5 binaries, 38 tests: 38 pass, 0 fail, 0 ignored |
| Adapter execution (handled vs supported) | 156 rules with adapter; 144 rules with supported verdict; 12 all-unsupported; 7,207 vectors, 3,946 adapter-handled (incl. unsupported), 3,423 adapter supported (pass+fail); 3,380 pass; 43 fail; 523 unsupported |
| Failures | 43 adapter vector failure(s); 0 existing test failure(s) |
| Mismatch candidates vs documented divergences | 43 vector(s) across 11 rule(s): 4 documented-divergence rule(s), 7 new finding rule(s) |
| New conformance findings | 33 vector(s) across 7 rule(s) -> new handoff/issue candidate |
| Unsupported vectors | 523 vector(s) across 54 rule(s); 12 all-unsupported adapter rule(s) (not executable) |
| Uncovered rules | 38 (class `uncovered`); 130 rule(s) with no mapped executor |
| Handoff priorities | P0 18, P1 48, P2 3, none 247 |
| Model correction status | 11 decision(s); pending model correction: 12 rule(s) (D-01, D-08); follow-up: 2; open: 11 |
| Pending model correction rules | `death.exp_loss_brackets`, `death.karma_item_drop`, `death.level_interval_rounding`, `death.lucky_protection`, `death.no_penalty_contexts`, `death.penalty_context_derivation`, `death.quarter_penalty`, `exp.party_bonus_table`, `exp.party_shares`, `exp.party_valid_cutoff`, `party.group_scope`, `party.reward_scope` |
| Blocking gate | PASS - 79 blocking rule(s) configured; existing tests pass |

## Advisory vs blocking groups

**Advisory group (never fails CI).** All mapped rules that are not listed in blocking-rules.json, together with adapter vector mismatches, unsupported vectors, uncovered/handoff items and runtime-path rules, are advisory: reported in conformance-report.{json,md} and uploaded as a CI artifact, but never fail the workflow. Rules: 237 of 316.

**Blocking group (fails CI).** Blocking gate: the five existing C4 Rust conformance test binaries (always blocking and also exercised by pr-checks.yml) plus every rule id listed in blocking-rules.json. A blocking run fails when any existing test fails or the run is incomplete, or when any listed rule has a failing/unsupported vector or no passing executor result. Rules: 79; existing test binaries: 5.

Every rule starts advisory. A rule or cohesive group is promoted to `blocking-rules.json` only after its adapter and/or linked existing tests pass consistently; see `verification/c4/conformance/README.md` for the promotion policy.

### Blocking rule gate

| Rule | Status | Reasons |
| --- | --- | --- |
| `adena.wire_cap` | pass | - |
| `clan.member_limit` | pass | - |
| `clan.name_validation` | pass | - |
| `clan_war.direction_and_state` | pass | - |
| `clan_war.quartering_input` | pass | - |
| `craft.recipe_data` | pass | - |
| `damage.reflection` | pass | - |
| `data.c4_table_schema` | pass | - |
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
| `exp.kill_pipeline_rounding` | pass | - |
| `exp.kill_reward_eligibility` | pass | - |
| `exp.level_gap_factor` | pass | - |
| `fishing.extractable_catch` | pass | - |
| `geodata.astar_heuristic` | pass | - |
| `geodata.cell_step_rule` | pass | - |
| `geodata.region_cell_index` | pass | - |
| `hit.blow_land` | pass | - |
| `hit.effect_land` | pass | - |
| `inventory.capacity` | pass | - |
| `inventory.pickup_capacity` | pass | - |
| `inventory.weight_limit_and_penalty` | pass | - |
| `karma.town_travel_bot` | pass | - |
| `magic.resist_outcome` | pass | - |
| `magic.success_rate` | pass | - |
| `manor.harvest_chance_and_yield` | pass | - |
| `manor.seed_catalog` | pass | - |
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
| `resurrect.mass` | pass | - |
| `resurrect.pet` | pass | - |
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

> Rules marked pending model correction MUST NOT be treated as final canonical models in conformance/clean-core decisions until the model-correction PR lands.

- **Pending model correction — do not treat current model as final**: **12** rule(s) (D-01, D-08): `death.exp_loss_brackets`, `death.karma_item_drop`, `death.level_interval_rounding`, `death.lucky_protection`, `death.no_penalty_contexts`, `death.penalty_context_derivation`, `death.quarter_penalty`, `exp.party_bonus_table`, `exp.party_shares`, `exp.party_valid_cutoff`, `party.group_scope`, `party.reward_scope`.
- Follow-up / model wording check (D-07, D-09): `exp.exp_mul_application`, `exp.overhit_bonus`.
- Open limitation / question (D-03, D-04, D-10, D-11): `clan_hall.auction_and_rent`, `clan_war.period_and_cooldown`, `drop.amount_roll`, `exp.strong_type_reward`, `manor.sow_chance`, `npc.strong_type_max_hp`, `pet.death_loss`, `pet.owner_share`, `sa.weapon_procs`, `shop.castle_tax`, `warehouse.deposit_fee`.

| Decision | Topic | Status | Rules | Note |
| --- | --- | --- | --- | --- |
| D-01 | Death penalty loss model (death.exp_loss_brackets / quarter_penalty / interval rounding + death oracle vectors) | pending model correction | death.exp_loss_brackets, death.quarter_penalty, death.level_interval_rounding, death.penalty_context_derivation, death.lucky_protection, death.no_penalty_contexts, death.karma_item_drop | Death penalty loss model is under correction: current 10/7/4 basis-point model and related death oracle vectors are provisional (replacement linear-taper family; same-clan/alliance 25% non-peace, peace cell 0, special-zone multiplier, event no-death-exp flag, Lucky<=4). PR #473 marks death.exp_loss_brackets and death.... |
| D-02 | clan_war.declaration_requirements | no model change (reference wording only) | clan_war.declaration_requirements | Accept level>=3 and >=15 members for normal/manual declarations; target threshold waived only when target already declared war on declarer; max 30 outgoing wars; admin switch can disable member check. No C4Spec/vector change. |
| D-03 | clan_war.period_and_cooldown | open question / no model change | clan_war.period_and_cooldown | 24h default war timeout accepted; no server-enforced 5-day re-declaration cooldown found; the 5-day client-string restriction stays an open client-vs-server question. No model change unless timeout is later modelled. |
| D-04 | clan_hall.auction_and_rent | no model change / rent open | clan_hall.auction_and_rent | Auction/rent policy accepted: 10% manual bid-cancel tax (auto-cancel 0), 10% sale tax, no system protected-reserve floor, 7-day sale-cancel lockout, seller-set min bid; rent/upkeep schedule remains open. No model change unless spec differs; keep open items explicit. |
| D-05 | manor.order_and_trade | no model change | manor.order_and_trade | Direction accepted: seed sales credit treasury, crop procurement debits treasury, unspent reserve credited back, 5% commission on crop sale, 10% crop-count reduction in valuation/transfer; policy differences recorded. No model change unless spec differs. |
| D-06 | death.lucky_protection | no model change | death.lucky_protection | Lucky protection at level<=4 (skill 194) accepted; keep current model; remove ambiguity. |
| D-07 | exp.exp_mul_application (EXP-rate applies to EXP and SP) | parity follow-up / model wording check | exp.exp_mul_application | Accepted that EXP-rate/EXPSP multiplier applies to both EXP and SP; L2Solo EXP-only is a parity divergence. Check model wording; runtime parity is a clean-core follow-up (not edited here). |
| D-08 | Party rewards (party.reward_scope, exp.party_bonus_table, exp.party_valid_cutoff, exp.party_shares) | pending model correction | exp.party_bonus_table, exp.party_valid_cutoff, exp.party_shares, party.reward_scope, party.group_scope | Party reward model is under correction: 9-member bonus table ending 1.72, range 1500 (3D strict), no marginal/sqLevel cutoff, members >=20 levels below top excluded from bonus count, level^2 shares; share truncation vs roundHalfUp remaining/rounding left as explicit open question. pending model correction - do not tre... |
| D-09 | exp.overhit_bonus | verify model/vector consistency (rounding/order open) | exp.overhit_bonus | Formula family accepted (EXP-only multiplier 1 + min(0.25, overkill/maxHP), cap 1.25); rounding/order remains open/tracked. Check C4Spec/vector rounding consistency. |
| D-10 | Strong Type | no change / open limitation | exp.strong_type_reward, npc.strong_type_max_hp | No change to current public/emulator-backed Strong Type model; internal negative scan inconclusive. Record as open limitation in handoff; do not overturn public evidence. |
| D-11 | Remaining explicitly open items | open (no silent resolution) | pet.death_loss, pet.owner_share, manor.sow_chance, sa.weapon_procs, clan_hall.auction_and_rent, shop.castle_tax, drop.amount_roll, warehouse.deposit_fee | Leave explicitly open, no silent resolution: pet.death_loss, pet.owner_share, manor.sow_chance, sa.weapon_procs, quest Q215/Q216/Q402-SP, clan-hall rent/upkeep schedule, shop-tax field mapping, drop-table cardinality, warehouse fee. Goal 5 follow-up issues/DEC; conformance marks untested/needs-evidence. |

Baseline conformance snapshot regenerated on post-PR #473 develop e19297e4f (PR #474 conformance bridge merged as e1864eb95; PR #473 reference arbitration merged as e19297e4f). A separate model-correction PR (v2.1) will update C4Spec/vectors/depth for D-01 and D-08; after it lands, rebase and regenerate mapping/report and reclassify affected rules.

## Rules by conformance class

| Class | Rules | % rules | Executed | Passing | Failing | Unsupported | Not executed | Oracle vectors | Adapter handled (incl. unsupported) | Adapter supported (pass+fail) | Existing oracle executed | Union lower bound |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| vector-executable | 175 | 55.38% | 175 | 126 | 11 | 38 | 0 | 5,403 | 3,704 | 3,423 | 494 | 3,797 |
| known-divergence | 39 | 12.34% | 7 | 0 | 0 | 7 | 32 | 624 | 183 | 0 | 0 | 0 |
| uncovered | 38 | 12.03% | 3 | 0 | 0 | 3 | 35 | 693 | 37 | 0 | 0 | 0 |
| runtime-path | 31 | 9.81% | 1 | 0 | 0 | 1 | 30 | 287 | 22 | 0 | 0 | 0 |
| data-only | 17 | 5.38% | 0 | 0 | 0 | 0 | 17 | 64 | 0 | 0 | 0 | 0 |
| model-only | 16 | 5.06% | 0 | 0 | 0 | 0 | 16 | 136 | 0 | 0 | 0 | 0 |

## Rules and oracle vectors by domain

| Domain | Rules | Executed | Passing | Failing | Unsupported | Not executed | Oracle vectors | Adapter handled (incl. unsupported) | Adapter supported (pass+fail) | Existing oracle executed | Union lower bound |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| D1 | 51 | 51 | 33 | 3 | 15 | 0 | 1,948 | 1,948 | 1,622 | 120 | 1,622 |
| D2 | 40 | 24 | 21 | 0 | 3 | 16 | 1,044 | 619 | 588 | 0 | 588 |
| D3 | 71 | 55 | 40 | 2 | 13 | 16 | 2,221 | 618 | 558 | 78 | 636 |
| D4 | 43 | 19 | 11 | 2 | 6 | 24 | 864 | 266 | 231 | 296 | 527 |
| D5 | 20 | 8 | 4 | 0 | 4 | 12 | 288 | 115 | 92 | 0 | 92 |
| D6 | 54 | 15 | 9 | 1 | 5 | 39 | 511 | 151 | 123 | 0 | 123 |
| D7 | 34 | 11 | 5 | 3 | 3 | 23 | 214 | 112 | 92 | 0 | 92 |
| D8 | 3 | 3 | 3 | 0 | 0 | 0 | 117 | 117 | 117 | 0 | 117 |

## Oracle vector coverage

- Total: **7,207** oracle vectors in **102** files.
- Adapter-handled (incl. unsupported; runner `executed`): **3,946** (54.75%).
- Adapter supported (pass+fail, i.e. vectors with an adapter verdict): **3,423** (47.5%): 3,380 pass / 43 fail / 523 unsupported.
- Existing oracle-corpus tests execute **494** oracle vectors at vector level (6.85%); file-level vectors in linked oracle files: 508 (filtered/audit subsets execute fewer). Reported separately from adapters.
- Overlap: **5** rule(s) have both adapter-supported and existing-oracle-covered vectors (120..120 vector(s) overlap). Adapter supported + existing executed is therefore not additive.
- Combined per-rule union: **3,797..3,797** / 7,207 (52.68%..52.68%) - exact at rule level for this snapshot.

**Coverage statement:** at least 47.5% of oracle vectors have an adapter verdict (pass+fail); existing oracle-corpus tests additionally execute 494 oracle vectors at vector level (6.85%). See the union bounds and overlap above before combining them.

Oracle vectors are the committed vectors in verification/c4/oracle-vectors (102 files, 7207 vectors). adapterHandled = vectors handed to Rust adapters, including Unsupported outcomes (runner totals.executed). adapterSupported = vectors that received an adapter verdict (pass + fail); coverage percentages use adapterSupported / total, never adapterHandled. executedByExistingOracleTests = rule vectors actually executed by existing oracle-corpus tests that ran in existing-test-results.json (mapping executor.oracleVectorsExecutable = sum of existing-test-coverage vectorsByRule; filtered tests count only what they execute, e.g. karma-exp-wash.json 16 file vectors -> 2 executed); executableByExistingOracleTests/fileLevelByExistingOracleTests = rule vectors in the linked oracle files before filtering (mapping executor.oracleVectorsFileLevel). Reported separately from adapters. union lower/upper bounds are summed per rule as max(adapterSupported, existingOracleExecuted) and min(total, adapterSupported + existingOracleExecuted); they are exact when no rule mixes partial existing coverage with adapter verdicts. Overlap between adapter-supported and existing-oracle-covered vectors is bounded per rule by max(0, a+e-total)..min(a,e). adapterSupported + existingExecuted is never treated as additive when overlap rules exist.

## Existing C4 Rust test results

- Binaries: **5**; tests: **38**; pass: **38**; fail: **0**; ignored: **0**.
- Expected test binaries complete: **yes**.
- Mapping coverage: **38** mapped tests; oracle vectors file-level / executed by existing oracle-corpus tests: **508 / 494**.

| Binary | Target | Tests | Pass | Fail | Ignored |
| --- | --- | --- | --- | --- | --- |
| c4_damage_modifier_oracle_vectors | tests/c4_damage_modifier_oracle_vectors.rs | 4 | 4 | 0 | 0 |
| c4_death_oracle_vectors | tests/c4_death_oracle_vectors.rs | 4 | 4 | 0 | 0 |
| c4_parity_vectors | tests/c4_parity_vectors.rs | 19 | 19 | 0 | 0 |
| c4_reference_vectors | tests/c4_reference_vectors.rs | 5 | 5 | 0 | 0 |
| c4_world_oracle_vectors | tests/c4_world_oracle_vectors.rs | 6 | 6 | 0 | 0 |

Corpus mapping (`mapping.tests`, test assertions, not oracle-vector coverage):

| Corpus | Tests | Test assertions | Files |
| --- | --- | --- | --- |
| fixture | 24 | 1,892 | 2 |
| oracle | 14 | 494 | 7 |

Failed existing tests: none.

## Adapter results

- Rules with adapter: **156**; with supported verdict: **144**; fully passing: **96**; with failures: **11**; with unsupported: **54**; all-unsupported (not executable): **12**.
- Vectors: **7,207**; adapter-handled (incl. unsupported): **3,946**; adapter supported (pass+fail): **3,423**; pass: **3,380**; fail: **43**; unsupported: **523**; rules with adapter execution: **144**.

| Domain | Rules with adapter | Rules executed | Vectors executed | Pass | Fail | Unsupported |
| --- | --- | --- | --- | --- | --- | --- |
| D1 | 51 | 51 | 1,948 | 1,615 | 7 | 326 |
| D2 | 24 | 24 | 619 | 588 | 0 | 31 |
| D3 | 32 | 32 | 618 | 553 | 5 | 60 |
| D4 | 13 | 13 | 266 | 214 | 17 | 35 |
| D5 | 8 | 8 | 115 | 92 | 0 | 23 |
| D6 | 14 | 14 | 151 | 122 | 1 | 28 |
| D7 | 11 | 11 | 112 | 79 | 13 | 20 |
| D8 | 3 | 3 | 117 | 117 | 0 | 0 |

## Mismatch candidates and divergence cross-reference

Adapter mismatch candidates are cross-referenced read-only against Goal 5 `verification/c4/reference-divergences.json` and the hand-maintained `divergence-crosswalk.json`. Annotations: **documented divergence (confirm; not new)** when a recorded divergence explains the mismatches; **new handoff/issue candidate** when the mismatch is not in `reference-divergences.json` or an existing entry does not explain it. Unsupported vectors are adapter limitations, not mismatch candidates.

- Mismatch candidates: **43** vector(s) across **11** rule(s) (documented: **4** rule(s) / 10 vector(s); new findings: **7** rule(s) / 33 vector(s)).
- Unsupported vectors: **523** across **54** rule(s); with matching documented divergence ids: **43** rule(s).
- Divergence crosswalk entries: **13**.

### Documented divergences (confirm; not new) (4 rules)

| Rule | Domain | Vectors | Divergence IDs | Classifications | Assessment | Rust location | Issue | Model correction |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `karma.exp_wash` | D1 | 1 | karma.exp_wash#2 | runtime_gap, tested_only, reference_divergence | karma.exp_wash#2 (tested_only: native i32 karma counter / i64 EXP magnitude capping vs pre-cutover JS \|exp\|/260 flooring) is the documented divergence covering this mismatch; confirm and do not treat... | pureCore: crates/l2-cold-world-core/src/karma.rs::karma_wash_for_experience, crates/l2-cold-world-core/src/karma.rs::karma_lost_for_experience, crates/l2-cold-world-core/src/karma.rs::death_karma_wash, crates/l2-cold-world-core/src/karma.rs::KARMA_XP_DIVIDER, crates/l2-c4-rules-core/src/pvp.rs::PK_KILL_MIN_KARMA, crates/l2-c4-rules-core/src/pvp.rs::PK_KILL_MAX_KARMA; runtime: crates/l2-server/src/game_server/progression.rs::apply_karma_wash_after_exp_gain, crates/l2-server/src/game_server/death.rs::on_player_died | https://github.com/TON14/L2Solo/issues/295 | - |
| `rates.preset_normalization` | D1 | 5 | rates.preset_normalization#1 | documented_exception | rates.preset_normalization#1 (documented_exception, G-07 intentional: native accepts any positive finite xN while pre-cutover normalizePreset accepts only x1/x10/x50) is the documented divergence cov... | pureCore: crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier; runtime: crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile, crates/l2-server/src/game_server/progression.rs::grant_kill_experience, crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience, crates/l2-server/src/game_server/quests.rs::effective_quest_adena_rate | - | - |
| `rates.progression_profile` | D1 | 1 | rates.progression_profile#3 | f64_tested_only, documented_exception, documented_exception | rates.progression_profile#3 (documented_exception: L2NODE_PROGRESSION_RATE QA override read only by the pre-cutover JS profile) is the documented divergence covering this mismatch; confirm (not new). | pureCore: crates/l2-cold-world-core/src/rewards.rs::progression_preset_multiplier, crates/l2-cold-world-core/src/rewards.rs::quest_rates, crates/l2-cold-world-core/src/rewards.rs::quest_adena_rate; runtime: crates/l2-server/src/config.rs::build_server_config, crates/l2-server/src/game_server/kill_rewards.rs::reward_rate_profile, crates/l2-server/src/game_server/progression.rs::grant_kill_experience, crates/l2-server/src/game_server/party_rewards.rs::grant_party_kill_experience, crates/l2-server/src/game_server/quests.rs::apply_step_and_notify | - | - |
| `aggro.detection` | D4 | 3 | aggro.detection#1 | implementation_gap | aggro.detection#1 (implementation_gap: LOS treated clear, no festival-run state) explains the current out.engages mismatches (festival member/nonmember, no-los). | pureCore: crates/l2-hot-world-core/src/aosoa.rs::sweep_aggro; runtime: crates/l2-server/src/game_server/combat.rs::tick_npc_aggro, crates/l2-server/src/game_server/combat.rs::enter_npc_combat | https://github.com/TON14/L2Solo/issues/296 | - |

### New conformance findings (new handoff/issue candidates) (7 rules)

| Rule | Domain | Vectors | Vector IDs | Matching divergence IDs | Assessment | Tracking issue | Model correction | Rust location |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `effect.impairment_gates` | D3 | 3 | impairment-magic-mute, impairment-physical-mute, impairment-slow | effect.impairment_gates#1 | effect.impairment_gates#1 (simplification: active-effect immobile in canMove) does not cover the current canAttack/canCast/slowed mismatches; new conformance finding tracked in issue TON14/L2Solo#366. | https://github.com/TON14/L2Solo/issues/366 | - | pureCore: crates/l2-hot-combat-core/src/effects.rs::abnormal_mask_for_key, crates/l2-hot-combat-core/src/effects.rs::can_attack, crates/l2-hot-combat-core/src/effects.rs::can_move, crates/l2-hot-combat-core/src/effects.rs::can_cast, crates/l2-hot-combat-core/src/effects.rs::can_use_basic_action; runtime: crates/l2-server/src/game_server/effects.rs::compute_abnormal_mask, crates/l2-server/src/game_server/effects.rs::compute_impairments, crates/l2-server/src/game_server/effects.rs::player_impairments, crates/l2-server/src/game_server/effects.rs::npc_impairments, crates/l2-server/src/game_server/effects.rs::basic_action_blocked, crates/l2-server/src/game_server/effects.rs::interrupt_player_on_effect, crates/l2-server/src/game_server/effects.rs::interrupt_npc_on_effect, crates/l2-server/src/game_server/skills.rs::handle_skill_use_request, crates/l2-server/src/game_server/combat.rs::tick_single_npc_combat |
| `effect.stack_displacement` | D3 | 2 | stack-no-family-level-zero-fallback, stack-no-family-multiple-same-key | - | No entry in reference-divergences.json; level-0/multi-key stack-displacement mismatch is a new conformance finding (issue TON14/L2Solo#367). | https://github.com/TON14/L2Solo/issues/367 | - | pureCore: crates/l2-hot-combat-core/src/effects.rs::resolve_effect_stack_order, crates/l2-hot-combat-core/src/effects.rs::check_effect_displacement; runtime: crates/l2-server/src/game_server/effects.rs::apply_to_store, crates/l2-server/src/game_server/effects.rs::build_effect_from_semantic |
| `zone.town_peace_containment` | D4 | 14 | peace-darkelf_start_peace_2, peace-dion_monster_race3, peace-dion_monster_race4, peace-elf_start_peace3, peace-fighter_start_peace_2, peace-fighter_start_peace_3, peace-giran_pvp_peace4, peace-gludin_pvp_peace_3, peace-gludin_pvp_peace_4, peace-mage_start_peace_3, peace-mage_start_peace_4, peace-mage_start_peace_5, peace-orc_town_peace2, peace-speaking_port_peace5 | zone.town_peace_containment#1 | zone.town_peace_containment#1 (documented_behavior: townZones.xml revision citations resolve to byte-identical content; #215 data coverage remains) does not cover the current overlap-selection (peace... | https://github.com/TON14/L2Solo/issues/365 | - | pureCore: crates/l2-world-data/src/zones.rs::ZoneIndex, crates/l2-world-data/src/zones.rs::TownZone, crates/l2-world-data/src/zones.rs::is_in_peace_zone; runtime: crates/l2-server/src/game_server/pvp.rs::in_peace_zone, crates/l2-server/src/data_loader.rs::load_world_zones |
| `siege.zone_and_territory` | D6 | 1 | castle-data-counts | - | No entry in reference-divergences.json; castle census mismatch is a new conformance finding (issue TON14/L2Solo#368). Pure catalog instance counts are 8 artifacts / 80 doors / 35 towers / 37 NPC temp... | https://github.com/TON14/L2Solo/issues/368 | - | pureCore: crates/l2-siege-core/src/rules.rs::contains_area, crates/l2-siege-core/src/rules.rs::contains_zone, crates/l2-siege-core/src/rules.rs::territory_castle_id; runtime: crates/l2-server/src/game_server/siege.rs::zone_contains, crates/l2-server/src/game_server/siege.rs::battlefield_for_castle |
| `quest.declarative_cashout_bonus` | D7 | 10 | cashout-cashout-adena-rate, cashout-cashout-basic, cashout-cashout-bonus-below, cashout-cashout-bonus-item, cashout-cashout-bonus-threshold, cashout-cashout-finish, cashout-cashout-hand-in-extra, cashout-cashout-only-if-missing, cashout-cashout-owned-bonus, cashout-cashout-quit-pays | - | No entry in reference-divergences.json; all 10 cashout vectors mismatch on state fields (cashouts increments per paid sale vs finish-only; cashout nextCond not represented in StageDef; finish returns... | https://github.com/TON14/L2Solo/issues/371 | - | pureCore: crates/l2-quest-core/src/declarative.rs::on_talk, crates/l2-quest-core/src/declarative.rs::on_event, crates/l2-quest-core/src/declarative.rs::on_abort; runtime: crates/l2-server/src/game_server/quests.rs::on_talk, crates/l2-server/src/game_server/quests.rs::on_quest_abort |
| `quest.declarative_exchange_convert` | D7 | 2 | convert-convert-all-max, convert-convert-all-min | - | No entry in reference-divergences.json; declarative convert-all amount semantics mismatch is a new conformance finding (issue TON14/L2Solo#369). | https://github.com/TON14/L2Solo/issues/369 | - | pureCore: crates/l2-quest-core/src/declarative.rs::on_event, crates/l2-quest-core/src/declarative.rs::on_talk; runtime: crates/l2-server/src/game_server/quests.rs::on_talk |
| `quest.recipe_field_contract` | D7 | 1 | capacity-messages | - | No entry in reference-divergences.json; recipe capacity/messages label mismatch is a new conformance finding (issue TON14/L2Solo#370). | https://github.com/TON14/L2Solo/issues/370 | - | pureCore: crates/l2-quest-core/src/recipe_contract.rs::can_start, crates/l2-quest-core/src/recipe_contract.rs::on_talk, crates/l2-quest-core/src/recipe_contract.rs::on_kill; runtime: crates/l2-server/src/game_server/quests.rs::build |

## Failures

### Adapter vector failures (43)

| Rule | Vector | File | Expected | Actual | Message | Assessment | Divergence IDs | Tracking issue | Model correction |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `aggro.detection` | festival-member-swarm-range-1200 | aggro-detection.json | {"engages":true} | (in message) | out.engages: expected true, actual false; note: pure sweep_aggro has no festival-run/member/swarm state (documented aggro.detection#1) | documented divergence (confirm; not new) | aggro.detection#1 | - | - |
| `aggro.detection` | festival-nonmember | aggro-detection.json | {"engages":false} | (in message) | out.engages: expected false, actual true; note: pure sweep_aggro has no festival-run/member/swarm state (documented aggro.detection#1) | documented divergence (confirm; not new) | aggro.detection#1 | - | - |
| `aggro.detection` | no-los | aggro-detection.json | {"engages":false} | (in message) | out.engages: expected false, actual true; note: pure sweep_aggro has no LOS input and treats LOS as clear (documented aggro.detection#1) | documented divergence (confirm; not new) | aggro.detection#1 | - | - |
| `effect.impairment_gates` | impairment-magic-mute | effects.json | {"canAttack":true,"canBasic":true,"canCastMagic":false,"canCastPhysical":false,"canMove":true,"impairments":{"afraid":false,"confused":false,"disabled":false,"magicMuted":true,"physicalMuted":false,"rooted":false,"silenced":false,"slowed":false}} | (in message) | canCastPhysical: expected false, actual true; note: runtime follows TON14/L2Solo#193 physical/magic mute split; model/oracle follow pre-cutover JS EffectRestrictions; physicalMute... | not explained by documented divergence(s) -> new handoff/issue candidate | effect.impairment_gates#1 | https://github.com/TON14/L2Solo/issues/366 | - |
| `effect.impairment_gates` | impairment-physical-mute | effects.json | {"canAttack":false,"canBasic":true,"canCastMagic":true,"canCastPhysical":true,"canMove":true,"impairments":{"afraid":false,"confused":false,"disabled":false,"magicMuted":false,"physicalMuted":true,"rooted":false,"silenced":false,"slowed":false}} | (in message) | canAttack: expected false, actual true; canCastPhysical: expected true, actual false; note: runtime follows TON14/L2Solo#193 physical/magic mute split; model/oracle follow pre-cut... | not explained by documented divergence(s) -> new handoff/issue candidate | effect.impairment_gates#1 | https://github.com/TON14/L2Solo/issues/366 | - |
| `effect.impairment_gates` | impairment-slow | effects.json | {"canAttack":true,"canBasic":true,"canCastMagic":true,"canCastPhysical":true,"canMove":true,"impairments":{"afraid":false,"confused":false,"disabled":false,"magicMuted":false,"physicalMuted":false,"rooted":false,"silenced":false,"slowed":true}} | (in message) | slowed: expected true, actual false (EffectImpairments has no slowed field); note: runtime follows TON14/L2Solo#193 physical/magic mute split; model/oracle follow pre-cutover JS E... | not explained by documented divergence(s) -> new handoff/issue candidate | effect.impairment_gates#1 | https://github.com/TON14/L2Solo/issues/366 | - |
| `effect.stack_displacement` | stack-no-family-level-zero-fallback | effects.json | {"blocked":false,"keptKeys":[],"removedKeys":["k"]} | (in message) | blocked: expected false, actual true; removedKeys: expected ["k"], actual []; keptKeys: expected [], actual ["k"]; note: reference/model expect replacement; check_effect_displacem... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/367 | - |
| `effect.stack_displacement` | stack-no-family-multiple-same-key | effects.json | {"blocked":true,"keptKeys":["k","k"],"removedKeys":[]} | (in message) | blocked: expected true, actual false; removedKeys: expected [], actual ["k"]; keptKeys: expected ["k", "k"], actual ["k"]; note: model generalizes to max-level over all same-key e... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/367 | - |
| `karma.exp_wash` | large-exp-wash | karma-exp-wash.json | {"appliedKarmaLost":500,"expMagnitude":1000000000000,"karmaAfter":0,"lost":500,"wash":3846153846} | (in message) | wash: expected 3846153846, actual 2147483647 | documented divergence (confirm; not new) | karma.exp_wash#2 | - | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-adena-rate | quest-declarative.json | {"adena":30,"bonusEligible":false,"cashouts":0,"cond":1,"held":{"100":0},"ok":true,"paid":true,"scaledAdena":15,"status":"started","takes":{"100":3}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-basic | quest-declarative.json | {"adena":40,"bonusEligible":false,"cashouts":0,"cond":2,"held":{"100":0,"200":0},"ok":true,"paid":true,"scaledAdena":40,"status":"started","takes":{"100":3,"200":2}} | (in message) | cond: expected 2, actual 1; cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sal... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-bonus-below | quest-declarative.json | {"adena":10,"bonusEligible":false,"cashouts":0,"cond":1,"held":{"100":0},"ok":true,"paid":true,"scaledAdena":10,"status":"started","takes":{"100":1}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-bonus-item | quest-declarative.json | {"adena":1060,"bonusEligible":false,"cashouts":0,"cond":1,"held":{"57":100,"100":0,"200":0},"ok":true,"paid":true,"scaledAdena":1060,"status":"started","takes":{"100":5,"200":2}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-bonus-threshold | quest-declarative.json | {"adena":530,"bonusEligible":true,"cashouts":0,"cond":1,"held":{"100":0},"ok":true,"paid":true,"scaledAdena":530,"status":"started","takes":{"100":3}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-finish | quest-declarative.json | {"adena":20,"bonusEligible":false,"cashouts":1,"cond":0,"held":{"100":0},"ok":true,"paid":true,"scaledAdena":20,"status":"completed","takes":{"100":2}} | (in message) | status: expected "completed", actual "created"; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vect... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-hand-in-extra | quest-declarative.json | {"adena":70,"bonusEligible":false,"cashouts":0,"cond":1,"held":{"100":0,"400":0},"ok":true,"paid":true,"scaledAdena":70,"status":"started","takes":{"100":2}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-only-if-missing | quest-declarative.json | {"adena":20,"bonusEligible":false,"cashouts":0,"cond":1,"held":{"100":0,"300":1},"ok":true,"paid":true,"scaledAdena":20,"status":"started","takes":{"100":2}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-owned-bonus | quest-declarative.json | {"adena":20,"bonusEligible":false,"cashouts":0,"cond":1,"held":{"100":0},"ok":true,"paid":true,"scaledAdena":20,"status":"started","takes":{"100":2}} | (in message) | cashouts: expected 0, actual 1; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_cashout_bonus` | cashout-cashout-quit-pays | quest-declarative.json | {"adena":20,"bonusEligible":false,"cashouts":1,"cond":0,"held":{"100":0,"999":0},"ok":true,"paid":true,"scaledAdena":20,"status":"completed","takes":{"100":2}} | (in message) | status: expected "completed", actual "created"; note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vect... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/371 | - |
| `quest.declarative_exchange_convert` | convert-convert-all-max | quest-declarative.json | {"code":null,"cond":2,"consumed":5,"factor":3,"held":{"100":0,"200":6},"ok":true} | (in message) | held.200: expected 6, actual 15; note: reference/vector expects to=amount(input=2)*factor (2 or 6) after consuming all held from=5; Rust l2-quest-core declarative::on_event uses a... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/369 | - |
| `quest.declarative_exchange_convert` | convert-convert-all-min | quest-declarative.json | {"code":null,"cond":2,"consumed":5,"factor":1,"held":{"100":0,"200":2},"ok":true} | (in message) | held.200: expected 2, actual 5; note: reference/vector expects to=amount(input=2)*factor (2 or 6) after consuming all held from=5; Rust l2-quest-core declarative::on_event uses am... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/369 | - |
| `quest.recipe_field_contract` | capacity-messages | quest-content.json | {"capacityChecked":true,"messages":{"quest_reward_slots":"inventory slots","quest_reward_stack":"stack limit","quest_reward_weight":"weight"}} | (in message) | quest_reward_slots: expected "inventory slots", actual "Make room in your inventory to collect the recipe."; quest_reward_weight: expected "weight", actual "Lighten your load to c... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/370 | - |
| `rates.preset_normalization` | preset-"x01" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x01" | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x10.0" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x10.0"; multiplier: expected 1, actual 10 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x1e1" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x1e1"; multiplier: expected 1, actual 10 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x2" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x2"; multiplier: expected 1, actual 2 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.preset_normalization` | preset-"x5" | rates-profile.json | {"multiplier":1,"normalizedPreset":"x1"} | (in message) | normalizedPreset: expected "x1", actual "x5"; multiplier: expected 1, actual 5 | documented divergence (confirm; not new) | rates.preset_normalization#1 | - | - |
| `rates.progression_profile` | env-overrides-preset | rates-profile.json | {"adena":50,"drop":50,"epicDrop":1,"exp":50,"multiplier":50,"preset":"x50","questAdena":50,"questDrop":1,"questExp":50,"questReward":50,"questSp":50,"sp":50,"spoil":50} | (in message) | preset: expected "x50", actual "x10"; multiplier: expected 50, actual 10; exp: expected 50, actual 10; sp: expected 50, actual 10; adena: expected 50, actual 10; drop: expected 50... | documented divergence (confirm; not new) | rates.progression_profile#3 | - | - |
| `siege.zone_and_territory` | castle-data-counts | siege-rules.json | {"artifacts":9,"castles":7,"doors":81,"guardSkills":7,"npcTemplates":38,"supportTiers":4,"taxRegions":87,"towers":36} | (in message) | artifacts: expected 9, actual 8; doors: expected 81, actual 80; towers: expected 36, actual 35; npcTemplates: expected 38, actual 37; guardSkills: expected 7, actual 4; note: arti... | not in reference-divergences (new) -> handoff/issue candidate | - | https://github.com/TON14/L2Solo/issues/368 | - |
| `zone.town_peace_containment` | peace-darkelf_start_peace_2 | zones-water.json | {"inPeaceZone":true,"peaceZone":"darkelf_start_peace_2","underground":false} | (in message) | out.peaceZone: expected sampled zone "darkelf_start_peace_2" vs first-match "darkelf_start_peace_1"; point lies in overlapping peace zones ["darkelf_start_peace_1", "darkelf_start... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-dion_monster_race3 | zones-water.json | {"inPeaceZone":true,"peaceZone":"dion_monster_race3","underground":false} | (in message) | out.peaceZone: expected sampled zone "dion_monster_race3" vs first-match "dion_monster_race1"; point lies in overlapping peace zones ["dion_monster_race1", "dion_monster_race3"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-dion_monster_race4 | zones-water.json | {"inPeaceZone":true,"peaceZone":"dion_monster_race4","underground":false} | (in message) | out.peaceZone: expected sampled zone "dion_monster_race4" vs first-match "dion_monster_race1"; point lies in overlapping peace zones ["dion_monster_race1", "dion_monster_race4"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-elf_start_peace3 | zones-water.json | {"inPeaceZone":true,"peaceZone":"elf_start_peace3","underground":false} | (in message) | out.peaceZone: expected sampled zone "elf_start_peace3" vs first-match "elf_start_peace1"; point lies in overlapping peace zones ["elf_start_peace1", "elf_start_peace3"]; vector o... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-fighter_start_peace_2 | zones-water.json | {"inPeaceZone":true,"peaceZone":"fighter_start_peace_2","underground":false} | (in message) | out.peaceZone: expected sampled zone "fighter_start_peace_2" vs first-match "fighter_start_peace_1"; point lies in overlapping peace zones ["fighter_start_peace_1", "fighter_start... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-fighter_start_peace_3 | zones-water.json | {"inPeaceZone":true,"peaceZone":"fighter_start_peace_3","underground":false} | (in message) | out.peaceZone: expected sampled zone "fighter_start_peace_3" vs first-match "fighter_start_peace_1"; point lies in overlapping peace zones ["fighter_start_peace_1", "fighter_start... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-giran_pvp_peace4 | zones-water.json | {"inPeaceZone":true,"peaceZone":"giran_pvp_peace4","underground":false} | (in message) | out.peaceZone: expected sampled zone "giran_pvp_peace4" vs first-match "giran_pvp_peace3"; point lies in overlapping peace zones ["giran_pvp_peace3", "giran_pvp_peace4"]; vector o... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-gludin_pvp_peace_3 | zones-water.json | {"inPeaceZone":true,"peaceZone":"gludin_pvp_peace_3","underground":false} | (in message) | out.peaceZone: expected sampled zone "gludin_pvp_peace_3" vs first-match "gludin_pvp_peace_2"; point lies in overlapping peace zones ["gludin_pvp_peace_2", "gludin_pvp_peace_3"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-gludin_pvp_peace_4 | zones-water.json | {"inPeaceZone":true,"peaceZone":"gludin_pvp_peace_4","underground":false} | (in message) | out.peaceZone: expected sampled zone "gludin_pvp_peace_4" vs first-match "gludin_pvp_peace_1"; point lies in overlapping peace zones ["gludin_pvp_peace_1", "gludin_pvp_peace_4"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-mage_start_peace_3 | zones-water.json | {"inPeaceZone":true,"peaceZone":"mage_start_peace_3","underground":false} | (in message) | out.peaceZone: expected sampled zone "mage_start_peace_3" vs first-match "mage_start_peace_2"; point lies in overlapping peace zones ["mage_start_peace_2", "mage_start_peace_3"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-mage_start_peace_4 | zones-water.json | {"inPeaceZone":true,"peaceZone":"mage_start_peace_4","underground":false} | (in message) | out.peaceZone: expected sampled zone "mage_start_peace_4" vs first-match "mage_start_peace_3"; point lies in overlapping peace zones ["mage_start_peace_3", "mage_start_peace_4"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-mage_start_peace_5 | zones-water.json | {"inPeaceZone":true,"peaceZone":"mage_start_peace_5","underground":false} | (in message) | out.peaceZone: expected sampled zone "mage_start_peace_5" vs first-match "mage_start_peace_3"; point lies in overlapping peace zones ["mage_start_peace_3", "mage_start_peace_5"]; ... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-orc_town_peace2 | zones-water.json | {"inPeaceZone":true,"peaceZone":"orc_town_peace2","underground":false} | (in message) | out.peaceZone: expected sampled zone "orc_town_peace2" vs first-match "orc_start_peace"; point lies in overlapping peace zones ["orc_start_peace", "orc_town_peace2"]; vector over-... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |
| `zone.town_peace_containment` | peace-speaking_port_peace5 | zones-water.json | {"inPeaceZone":true,"peaceZone":"speaking_port_peace5","underground":false} | (in message) | out.peaceZone: expected sampled zone "speaking_port_peace5" vs first-match "speaking_port_peace3"; point lies in overlapping peace zones ["speaking_port_peace3", "speaking_port_pe... | not explained by documented divergence(s) -> new handoff/issue candidate | zone.town_peace_containment#1 | https://github.com/TON14/L2Solo/issues/365 | - |

### Existing C4 Rust test failures (0)

None.

## Unsupported vectors

Vectors: **523** across **54** rule(s); **43** rule(s) have matching documented divergence ids. Unsupported vectors are **adapter limitations, not mismatch candidates**: an adapter was selected for the rule but could not execute the vector shape; not-executed rules are not counted here.

- All-unsupported adapter rules (adapter-shape limitation, **not adapter-executable**; must remain visible for handoff): **12** rule(s) / **320** vector(s): `death.npc_kill_item_drop`, `event.seven_signs_festival_kill`, `exp.experience_table`, `pet.damage_share`, `pet.death_loss`, `pet.level_penalty`, `pet.owner_share`, `pet.reward_pipeline`, `pet.xp_rates_and_caps`, `progression.level_up_skills`, `quest.item_rewards`, `quest.state_machine`.
- All-unsupported adapter rules still executable via existing test coverage: `exp.experience_table`; not executable by the current harness: `death.npc_kill_item_drop`, `event.seven_signs_festival_kill`, `pet.damage_share`, `pet.death_loss`, `pet.level_penalty`, `pet.owner_share`, `pet.reward_pipeline`, `pet.xp_rates_and_caps`, `progression.level_up_skills`, `quest.item_rewards`, `quest.state_machine`.

| Rule | Vectors | Adapter state | Matching divergence IDs | Assessment | Model correction | Messages |
| --- | --- | --- | --- | --- | --- | --- |
| `pet.death_loss` | 101 | all vectors unsupported (not executable) | pet.death_loss#1, pet.death_loss#2 | all 101 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): ... | open limitation / question (D-11) | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `exp.experience_table` | 78 | all vectors unsupported (not executable) | - | all 78 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule remains executable via existing test coverage only; no matching reference divergence | - | cross-reference experience-table data audit: Lisvus and Mobius threshold columns are not exposed by the Rust pure core (only l2solo data is available) |
| `progression.level_up_skills` | 22 | all vectors unsupported (not executable) | progression.level_up_skills#1 | all 22 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | - | level-up skill selection is implemented only in l2-server progression.rs; no pure-core function in permitted crates (tree data audit covered separately) |
| `party.membership_invariants` | 20 | partial (some vectors supported) | party.membership_invariants#1, party.membership_invariants#2 | adapter limitation (not a mismatch); related documented divergence(s): party.membership_invariants#1, party.membership_invariants#2 | - | scenario "accept": invite/accept/decline/timeout/change_leader/chat/0x2d gating is server runtime, not in l2-party-core; scenario "change_leader": invite/accept/decline/timeout/change_leader/chat/0x2... |
| `pet.owner_share` | 20 | all vectors unsupported (not executable) | pet.owner_share#1, pet.owner_share#2 | all 20 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | open limitation / question (D-11) | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `death.npc_kill_item_drop` | 19 | all vectors unsupported (not executable) | death.npc_kill_item_drop#1, death.npc_kill_item_drop#2 | all 19 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): d... | - | runtime-only non-karma NPC-killer death drop branch (PlayerRateDrop config); no pure-core function in permitted crates |
| `item.drop_restrictions_and_pet_metadata` | 17 | partial (some vectors supported) | item.drop_restrictions_and_pet_metadata#1, item.drop_restrictions_and_pet_metadata#2 | adapter limitation (not a mismatch); related documented divergence(s): item.drop_restrictions_and_pet_metadata#1, item.drop_restrictions_and_pet_metadata#2 | - | item.drop_restrictions_and_pet_metadata: guard/spawn shapes live in l2-server runtime (ground_items/kill_rewards); only is_drop_restricted is pure |
| `quest.item_rewards` | 16 | all vectors unsupported (not executable) | quest.item_rewards#1 | all 16 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): q... | - | quest item give/take/trial/capacity policy is implemented in l2-server quests; no pure-core function in permitted crates |
| `quest.state_machine` | 14 | all vectors unsupported (not executable) | quest.state_machine#1 | all 14 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): q... | - | quest CAS/exit state transitions are implemented only in l2-server persistence/quests; quest-core exposes QuestStatus/QuestStepSpec types but no transition function |
| `event.seven_signs_festival_kill` | 13 | all vectors unsupported (not executable) | event.seven_signs_festival_kill#1, event.seven_signs_festival_kill#2 | all 13 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): e... | - | Seven Signs festival kill override lives in l2-server SevenSignsState/kill_rewards; no pure-core function in permitted crates |
| `pet.xp_rates_and_caps` | 13 | all vectors unsupported (not executable) | pet.xp_rates_and_caps#1, pet.xp_rates_and_caps#2 | all 13 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): p... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `geodata.los` | 12 | partial (some vectors supported) | geodata.los#1 | adapter limitation (not a mismatch); related documented divergence(s): geodata.los#1 | - | abstract LOS branch "closed_cell" encodes branch parameters without geodata cells/coordinates; only see_over_clear maps directly to a verified pure function; abstract LOS branch "barrier" encodes bra... |
| `item.stackable_semantics` | 11 | partial (some vectors supported) | item.stackable_semantics#1, item.stackable_semantics#2 | adapter limitation (not a mismatch); related documented divergence(s): item.stackable_semantics#1, item.stackable_semantics#2 | - | item.stackable_semantics: row-amount/merge-key semantics are not exposed as pure functions in dependency crates |
| `seven_signs.strife_effects` | 11 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | seven_signs strife state, door-damage scaling and mercenary rows are runtime/data-only; only tax_limit_pct exists in pure core |
| `pet.level_penalty` | 9 | all vectors unsupported (not executable) | pet.level_penalty#1, pet.level_penalty#2 | all 9 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): pe... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `shot.item_grade_compatibility` | 9 | partial (some vectors supported) | shot.item_grade_compatibility#1, shot.item_grade_compatibility#2, shot.item_grade_compatibility#3 | adapter limitation (not a mismatch); related documented divergence(s): shot.item_grade_compatibility#1, shot.item_grade_compatibility#2, shot.item_grade_compatibility#3 | - | shot.item_grade_compatibility: weapon template rank/cost requires data loader; shot.item_grade_compatibility: unknown vector shape |
| `effect.periodic_ticks` | 8 | partial (some vectors supported) | effect.periodic_ticks#1, effect.periodic_ticks#2 | adapter limitation (not a mismatch); related documented divergence(s): effect.periodic_ticks#1, effect.periodic_ticks#2 | - | effect.periodic_ticks: tick scheduler / data audit have no pure-core helper |
| `pet.damage_share` | 8 | all vectors unsupported (not executable) | pet.damage_share#1, pet.damage_share#2 | all 8 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): pe... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `skill.aggro_effects` | 8 | partial (some vectors supported) | skill.aggro_effects#1 | adapter limitation (not a mismatch); related documented divergence(s): skill.aggro_effects#1 | - | skill.aggro_effects: hate/aggro-reduction formulas have no pure-core helper |
| `pet.reward_pipeline` | 7 | all vectors unsupported (not executable) | pet.reward_pipeline#1, pet.reward_pipeline#2 | all 7 vector(s) unsupported: adapter-shape limitation, not adapter-executable; rule has no existing-test coverage, so it is not executable by the current harness; related documented divergence(s): pe... | - | pet reward/damage/XP/death logic lives in l2-server SummonState (runtime); no pure-core function in permitted crates |
| `quest.declarative_drop_rules` | 7 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | cap-full short-circuit returns None before the RNG roll, so expected.hit=true is not observable from on_kill; cascade vectors share one held counter across specs; on_kill uses per-item counts and ret... |
| `quest.third_profession_routes` | 7 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | finish vectors use synthetic parent/target class ids and finalStage=10/count=10 not present in ROUTES/ASSIGNMENTS (real routes have 2 stages, count 6), so ready_to_finish cannot be exercised by these... |
| `zone.siege_battlefield` | 7 | partial (some vectors supported) | zone.siege_battlefield#1 | adapter limitation (not a mismatch); related documented divergence(s): zone.siege_battlefield#1 | - | data-invariant castle catalogue audit vector; participant branch: no public pure participant helper in l2-siege-core (its pureCore surface for this rule is side()/contains_area()) |
| `damage.overhit_capture` | 6 | partial (some vectors supported) | damage.overhit_capture#1 | adapter limitation (not a mismatch); related documented divergence(s): damage.overhit_capture#1 | - | damage.overhit_capture: overhit capture context lives in l2-server combat path |
| `fishing.rod_and_shot` | 6 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | rod grade table and item-template presence require the item catalog; no pure fn; fishing shot charge state machine is l2-server runtime (backpack/active skills); no pure fn; fishing shot skill catalo... |
| `geodata.cell_decode` | 6 | partial (some vectors supported) | geodata.cell_decode#1, geodata.cell_decode#2 | adapter limitation (not a mismatch); related documented divergence(s): geodata.cell_decode#1, geodata.cell_decode#2 | - | data-invariant manifest audit vector (scripts/geodata-release.json); multilayer vectors encode abstract decoded layer Z values ([-100,100]) that are not representable in the C4 cell encoding exposed ... |
| `siege.side_and_participant` | 6 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | siege participant/admitted derivation has no pure fn (l2-server Siege.Runtime); side() covers only the side truth table |
| `skill.area_and_party_targets` | 6 | partial (some vectors supported) | skill.area_and_party_targets#1, skill.area_and_party_targets#2 | adapter limitation (not a mismatch); related documented divergence(s): skill.area_and_party_targets#1, skill.area_and_party_targets#2 | - | skill.area_and_party_targets: target selection lives in l2-server skills.rs |
| `effect.damage_reflection` | 5 | partial (some vectors supported) | effect.damage_reflection#1, effect.damage_reflection#2 | adapter limitation (not a mismatch); related documented divergence(s): effect.damage_reflection#1, effect.damage_reflection#2 | - | effect.damage_reflection: data-audit vector; effect.damage_reflection: reflectsSkill roll has no pure-core helper (runtime effects.rs) |
| `npc.ai.combat_skill_choice` | 5 | partial (some vectors supported) | npc.ai.combat_skill_choice#1 | adapter limitation (not a mismatch); related documented divergence(s): npc.ai.combat_skill_choice#1 | - | constant audit vector (DEBUFF_GAP_MS is exported; reuseFloorMs 1000 is not); reuseMs floor (1000 ms) is not exported as a pure function/constant; select_skill does not compute reuse times |
| `quest.abort_cleanup` | 5 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | CAS failure/actionFailed semantics are host transaction behavior; non-started abort (status/missing-quest guard, stateUnchanged) is host QuestService behavior; declarative::on_abort has no status gat... |
| `regen.posture_residence` | 5 | partial (some vectors supported) | regen.posture_residence#1 | adapter limitation (not a mismatch); related documented divergence(s): regen.posture_residence#1 | - | regen.posture_residence: data-audit vector; regen.posture_residence: residence rate formula has no pure-core helper |
| `skill.hot_mana_hot` | 5 | partial (some vectors supported) | skill.hot_mana_hot#1, skill.hot_mana_hot#2 | adapter limitation (not a mismatch); related documented divergence(s): skill.hot_mana_hot#1, skill.hot_mana_hot#2 | - | skill.hot_mana_hot: tick schedule has no pure-core helper (runtime effects ticker) |
| `exp.strong_type_reward` | 4 | partial (some vectors supported) | exp.strong_type_reward#1, exp.strong_type_reward#2 | adapter limitation (not a mismatch); related documented divergence(s): exp.strong_type_reward#1, exp.strong_type_reward#2 | open limitation / question (D-10) | cross-reference NPC coefficient data audit; Lisvus/Mobius stored values are not in the permitted pure core |
| `siege.death_and_restart` | 4 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | siege restart destination selection has no pure fn (runtime Siege restartOptions); death_no_penalty_reason covers only death vectors |
| `item.data_bounds` | 3 | partial (some vectors supported) | item.data_bounds#1 | adapter limitation (not a mismatch); related documented divergence(s): item.data_bounds#1 | - | item.data_bounds: only recipe_bounds has a pure parser (parse_recipes_csv); item catalog / reward-group / stackable-flag audits require the l2-server data loader |
| `effect.impairment_gates` | 2 | partial (some vectors supported) | effect.impairment_gates#1 | adapter limitation (not a mismatch); related documented divergence(s): effect.impairment_gates#1 | - | effect.impairment_gates: fakeDeath gate lives in l2-server toggle_skills, not EffectImpairments |
| `npc.ai.control_suspend` | 2 | partial (some vectors supported) | npc.ai.control_suspend#1 | adapter limitation (not a mismatch); related documented divergence(s): npc.ai.control_suspend#1 | - | fight-end/chase-restart action vector: no pure function models the action string |
| `aggro.detection` | 1 | partial (some vectors supported) | aggro.detection#1 | adapter limitation (not a mismatch); related documented divergence(s): aggro.detection#1 | - | data-invariant aggro range table audit vector (data/Npcs/aggro-ranges.json) |
| `clan_war.declaration_requirements` | 1 | partial (some vectors supported) | clan_war.declaration_requirements#1 | adapter limitation (not a mismatch); related documented divergence(s): clan_war.declaration_requirements#1 | follow-up / model wording check (D-02) | pure war_declaration has no war-privilege parameter (privilege gate is l2-server runtime) |
| `crit.physical_skill` | 1 | partial (some vectors supported) | crit.physical_skill#1, crit.physical_skill#2 | adapter limitation (not a mismatch); related documented divergence(s): crit.physical_skill#1, crit.physical_skill#2 | - | crit.physical_skill: data-audit vector (no baseCritRate) |
| `effect.stack_displacement` | 1 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | effect.stack_displacement: data-audit vector |
| `geodata.barrier_garden_of_eva` | 1 | partial (some vectors supported) | geodata.barrier_garden_of_eva#1 | adapter limitation (not a mismatch); related documented divergence(s): geodata.barrier_garden_of_eva#1 | - | data-invariant door table audit vector (data/World/garden_of_eva_doors.json) |
| `karma.pk_state` | 1 | partial (some vectors supported) | karma.pk_state#1 | adapter limitation (not a mismatch); related documented divergence(s): karma.pk_state#1 | - | persistence/behaviour audit vector (characters pvp/pk/karma columns; no pure function) |
| `npc.strong_type_max_hp` | 1 | partial (some vectors supported) | npc.strong_type_max_hp#1, npc.strong_type_max_hp#2, npc.strong_type_max_hp#3, npc.strong_type_max_hp#4, npc.strong_type_max_hp#5 | adapter limitation (not a mismatch); related documented divergence(s): npc.strong_type_max_hp#1, npc.strong_type_max_hp#2, npc.strong_type_max_hp#3, npc.strong_type_max_hp#4, npc.strong_type_max_hp#5 | open limitation / question (D-10) | npc.strong_type_max_hp: data-audit vector (no baseMaxHp) |
| `party.distribution_mode` | 1 | partial (some vectors supported) | party.distribution_mode#1 | adapter limitation (not a mismatch); negative-clamp vector unsupported: max(0, raw) clamp is not in l2-party-core (runtime clamps before the call); adapter returns Unsupported; related documented div... | - | clamp max(0,raw) is applied in l2-server caller party.rs:804/915; PartyRoster::new stores raw; pure-core coverage gap (handoff) |
| `party.reward_scope` | 1 | partial (some vectors supported) | party.reward_scope#1 | adapter limitation (not a mismatch); related documented divergence(s): party.reward_scope#1 | pending model correction — do not treat current model as final (D-08) | radius-constants audit vector: pure PARTY_REWARD_RADIUS/PARTY_QUEST_MAX_HEIGHT_DIFFERENCE are available, but lisvusAltPartyRange/AltPartyRange2 constants are not in l2-party-core |
| `pvp.kill_tally` | 1 | partial (some vectors supported) | pvp.kill_tally#1, pvp.kill_tally#2, pvp.kill_tally#3 | adapter limitation (not a mismatch); related documented divergence(s): pvp.kill_tally#1, pvp.kill_tally#2, pvp.kill_tally#3 | - | flag-duration vector also pins Lisvus PvP-vs-normal/PvP timers (40000/20000 ms) not exposed by l2-c4-rules-core; PVP_FLAG_MS matches |
| `quest.clan_sp_reward` | 1 | partial (some vectors supported) | quest.clan_sp_reward#1, quest.clan_sp_reward#2 | adapter limitation (not a mismatch); related documented divergence(s): quest.clan_sp_reward#1, quest.clan_sp_reward#2 | - | constants vector also pins reference metadata q501AppliesTo/q503AppliesTo (floor/round) not exposed by l2-clan-core; both SP constants match |
| `quest.recipe_field_contract` | 1 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | recipe content-closure census needs the item catalog and data/Recipes snapshot audit; no pure fn |
| `sets.armor_set_bonus` | 1 | partial (some vectors supported) | - | adapter limitation (not a mismatch); no matching reference divergence | - | sets.armor_set_bonus: conditional/audit shape |
| `skill.lethal_strike` | 1 | partial (some vectors supported) | skill.lethal_strike#1 | adapter limitation (not a mismatch); skill.lethal_strike#1 (implementation_gap: hot blow/damage never applies lethal; only cold hit_rules/fight_loop implement it): pure-core CP gap; adapter returns U... | - | vector expects cpAfter=1 on sourceFormula lethal; pure hit_rules::lethal_strike models HP only; CP application lives in runtime/oracle; lethal#1 hot implementation gap |
| `stats.situational_stat_multipliers` | 1 | partial (some vectors supported) | stats.situational_stat_multipliers#1, stats.situational_stat_multipliers#2 | adapter limitation (not a mismatch); related documented divergence(s): stats.situational_stat_multipliers#1, stats.situational_stat_multipliers#2 | - | stats.situational_stat_multipliers: data-audit vector |
| `zone.town_peace_containment` | 1 | partial (some vectors supported) | zone.town_peace_containment#1 | adapter limitation (not a mismatch); related documented divergence(s): zone.town_peace_containment#1 | - | data-invariant zone-table audit vector (data/World/c4_town_zones.json) |

## Uncovered and clean-core handoff

- Rules classified `uncovered`: **38** (mapping total: 38).
- Rules with no mapped executor (no existing test, no adapter): **130**.
- Handoff priorities: P0 **18**, P1 **48**, P2 **3**, none **247**.
- Full prioritized lists and the clean-core handoff draft are in `handoff.md`; the complete machine-readable handoff data is in `conformance-report.json`.

### Uncovered rules (38)

| Rule | Domain | Priority | Reason | Model correction |
| --- | --- | --- | --- | --- |
| `pet.reward_pipeline` | D1 | P0 | uncovered: pure-core implementation exists (2 symbol(s)) and 7 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `quest.item_rewards` | D1 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 16 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `quest.state_machine` | D1 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 14 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.craft_level_and_learning` | D2 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 31 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.manufacture_station` | D2 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.material_and_limits` | D2 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 30 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `inventory.slot_accounting` | D2 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 6 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `item.data_reference_integrity` | D2 | P0 | uncovered: pure-core implementation exists (4 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `item.pet_locked_guards` | D2 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 19 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `shop.price_resolution` | D2 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 18 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `store.limits_and_restrictions` | D2 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 136 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executi... | - |
| `store.settlement_conservation` | D2 | P1 | uncovered: pure-core implementation exists (3 symbol(s)) and 9 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `trade.settlement_conservation` | D2 | P1 | uncovered: pure-core implementation exists (3 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `warehouse.capacity` | D2 | P1 | uncovered: pure-core implementation exists (11 symbol(s)) and 48 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executi... | - |
| `sa.weapon_passives` | D3 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 10 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `skill.cleanse_cancel_bane` | D3 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 27 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `skillreq.conditions_and_reagents` | D3 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 36 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `summon.servitor_lifecycle` | D3 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `aggro.hate_table` | D4 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 22 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `aggro.spawn_grace` | D4 | P2 | uncovered: pure-core implementation exists (1 symbol(s)) and 4 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `geodata.barrier_siege` | D4 | P0 | uncovered: pure-core implementation exists (2 symbol(s)) and 9 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `prototype.geodata_model` | D4 | P1 | uncovered: pure-core implementation exists (5 symbol(s)) and 1 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `restart.location_flags` | D4 | P0 | uncovered: pure-core implementation exists (1 symbol(s)) and 15 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `spawn.day_night_period` | D4 | P0 | uncovered: pure-core implementation exists (2 symbol(s)) and 12 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `pvp.config_defaults` | D5 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 1 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `pvp.flag_state` | D5 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 15 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `pvp.relation_state` | D5 | P1 | uncovered: pure-core implementation exists (2 symbol(s)) and 31 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `clan.creation_requirements` | D6 | P1 | uncovered: pure-core implementation exists (1 symbol(s)) and 10 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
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

### Handoff P0 (18 rules)

| Rule | Domain | Class | Title | Reason | Model correction |
| --- | --- | --- | --- | --- | --- |
| `pet.reward_pipeline` | D1 | uncovered | Kill reward ordering with pet damage shares, owner shares and servitor penalty | uncovered: pure-core implementation exists (2 symbol(s)) and 7 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `craft.manufacture_station` | D2 | uncovered | Manufacture/recipe shop and public station rules (feature gap) | uncovered: pure-core implementation exists (1 symbol(s)) and 13 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `item.data_reference_integrity` | D2 | uncovered | Item catalog, recipe, reward and shop reference integrity (baseline audit) | uncovered: pure-core implementation exists (4 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `item.pet_locked_guards` | D2 | uncovered | Pet-locked item predicate and per-boundary guards | uncovered: pure-core implementation exists (1 symbol(s)) and 19 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `aggro.hate_table` | D4 | uncovered | NPC hate table semantics: damage hate, engage point, most-hated, retarget/reduc... | uncovered: pure-core implementation exists (1 symbol(s)) and 22 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `geodata.barrier_siege` | D4 | uncovered | Castle siege door barrier planes and closed-mask blocking | uncovered: pure-core implementation exists (2 symbol(s)) and 9 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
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

### Handoff P1 (48 rules)

| Rule | Domain | Class | Title | Reason | Model correction |
| --- | --- | --- | --- | --- | --- |
| `quest.item_rewards` | D1 | uncovered | Quest item give/take exactness, trial-weapon exception, capacity check and ques... | uncovered: pure-core implementation exists (1 symbol(s)) and 16 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `quest.state_machine` | D1 | uncovered | Quest state machine, compare-and-swap transitions and repeatable/abandon exits | uncovered: pure-core implementation exists (2 symbol(s)) and 14 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.craft_level_and_learning` | D2 | uncovered | Craft level resolution, automatic common craft level and recipe learning | uncovered: pure-core implementation exists (1 symbol(s)) and 31 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `craft.material_and_limits` | D2 | uncovered | Craft material plan, inventory/stack/weight limits, success roll and consume-on... | uncovered: pure-core implementation exists (2 symbol(s)) and 30 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `inventory.slot_accounting` | D2 | uncovered | Inventory slot accounting conventions across pickup, warehouse, shop, craft and... | uncovered: pure-core implementation exists (1 symbol(s)) and 6 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `shop.buy_guards` | D2 | runtime-path | NPC purchase admission guards (list, amounts, price, overflow, stack, slots/wei... | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (4 symbol(s)) ... | - |
| `shop.price_resolution` | D2 | uncovered | NPC shop buy-list price resolution (rate=1, rounding, fallback and clamp) | uncovered: pure-core implementation exists (1 symbol(s)) and 18 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `store.limits_and_restrictions` | D2 | uncovered | Private store limits, title/row guards, listing restrictions and buy-store gap | uncovered: pure-core implementation exists (2 symbol(s)) and 136 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executi... | - |
| `store.settlement_conservation` | D2 | uncovered | Buy-from-sell-store settlement conservation and atomicity | uncovered: pure-core implementation exists (3 symbol(s)) and 9 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `trade.escrow_lifecycle` | D2 | runtime-path | Player trade escrow lifecycle and confirmation state machine | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (5 symbol(s)) ... | - |
| `trade.settlement_conservation` | D2 | uncovered | Player trade settlement conservation and atomicity | uncovered: pure-core implementation exists (3 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `warehouse.capacity` | D2 | uncovered | Personal warehouse capacity and ExStorageMaxCount (C4 race base + Expand Storag... | uncovered: pure-core implementation exists (11 symbol(s)) and 48 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executi... | - |
| `req.condition_flags` | D3 | runtime-path | Situation and condition flags for HP%, night, seated, moving/walking gating | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (5 symbol(s)) ... | - |
| `sa.weapon_passives` | D3 | uncovered | Weapon Special Ability passive stats, conditional blocks and HP-drain correctio... | uncovered: pure-core implementation exists (2 symbol(s)) and 10 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `skill.cleanse_cancel_bane` | D3 | uncovered | Cleanse, Cancel, Negate and Bane effect-removal rules | uncovered: pure-core implementation exists (1 symbol(s)) and 27 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `skill.toggle_lifecycle` | D3 | runtime-path | Toggle skill activation, upkeep drains, stop conditions and Fake Death/Relax st... | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (8 symbol(s)) ... | - |
| `skillreq.conditions_and_reagents` | D3 | uncovered | Active cast conditions, reagent/charge requirements, createItem and charge life... | uncovered: pure-core implementation exists (1 symbol(s)) and 36 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter executio... | - |
| `summon.servitor_lifecycle` | D3 | uncovered | Servitor summon lifecycle: validation, placement, control actions, lifetime and... | uncovered: pure-core implementation exists (1 symbol(s)) and 8 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `movement.heading` | D4 | runtime-path | C4 16-bit movement heading convention and fallback | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (3 symbol(s)) ... | - |
| `movement.stop_move` | D4 | runtime-path | StopMove client notification semantics and native 512 tolerance | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (1 symbol(s)) ... | - |

_Showing first 20 of 48; full list in `handoff.md` / `conformance-report.json`._

### Handoff P2 (3 rules)

| Rule | Domain | Class | Title | Reason | Model correction |
| --- | --- | --- | --- | --- | --- |
| `progression.level_up_skills` | D1 | runtime-path | Level-up class skill award selection and non-downgrading upsert | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (2 symbol(s)) ... | - |
| `aggro.spawn_grace` | D4 | uncovered | 10-second spawn aggro grace for attackable NPCs | uncovered: pure-core implementation exists (1 symbol(s)) and 4 oracle vectors exist, but existing Rust tests do not cover it and no supported adapter execution... | - |
| `spawn.respawn_delay` | D4 | runtime-path | Ordinary NPC respawn delay formula and zero-delay guard | runtime-path: no pure-core executor (rustImpl.pureCore is empty; no executable existing-test or adapter coverage); runtime implementation exists (3 symbol(s)) ... | - |

## Blocking gate details

- Status: **PASS**; configured rules: **79**; existing tests pass: **yes**.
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
- Model-correction flags come from `model-corrections.json` (lead decisions D-01..D-11): rules marked pending model correction (D-01 death, D-08 party) must not be treated as final canonical models and are excluded from blocking until the model-correction PR lands; D-07/D-09 are follow-ups and D-10/D-11 remain open limitations.
- `--blocking` enforces only the explicit blocking group; a green run is not a full formal-proof substitute for the Lean/refinement pipelines.
